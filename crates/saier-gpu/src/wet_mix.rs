use std::borrow::Cow;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex};

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use saier_brush::{
    touched_tile_range_for_dab, touched_tile_range_for_disk, BrushDab, ColorMixSpace,
    CustomBrushTexture, CustomBrushTip, SmudgeConfig, SmudgeState,
};
use saier_scene::{
    clamp_watercolor_fringe_radius, RectU32, TileBuffer, TileCoord,
    DEFAULT_WATERCOLOR_FRINGE_RADIUS, TILE_SIZE,
};

use crate::engine::{GpuError, GpuLiveDab};
use crate::tile_atlas::PAGE_TABLE_UNMAPPED;

// Most strokes start on a handful of pages. Four by four keeps the first
// dispatch to 12 MiB of working + below storage (20 MiB with all-layer sampling).
// Longer strokes grow geometrically as they cross tile boundaries.
const INITIAL_WET_MIX_SLOTS: u32 = 16;
const MAX_WET_MIX_SLOTS: u32 = 512;
const TILE_PIXELS: usize = (TILE_SIZE as usize) * (TILE_SIZE as usize);
const PIXEL_BYTES: usize = std::mem::size_of::<[u16; 4]>();
const WORKING_TILE_BYTES: usize = TILE_PIXELS * PIXEL_BYTES;
const BELOW_TILE_BYTES: usize = TILE_PIXELS * 4;

/// CPU tile data staged for lazy upload into a [`GpuWetMixSession`].
#[derive(Clone, Debug)]
pub struct PendingWetMixTile {
    pub coord: TileCoord,
    /// Hold the immutable source until upload without copying its 512 KiB pixels.
    pub active_tile: Option<Arc<TileBuffer>>,
    pub sample_tile: Option<TileBuffer>,
    pub below_rgba8: Option<Vec<u8>>,
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct WetMixParamsGpu {
    canvas_size: [u32; 2],
    grid_size: [u32; 2],
    tip_size: [u32; 2],
    paper_size: [u32; 2],
    has_tip: u32,
    has_paper: u32,
    lock_alpha: u32,
    keep_opacity: u32,
    sample_all: u32,
    persistence: f32,
    strength: f32,
    blending: f32,
    dilution: f32,
    pigment_mix: f32,
    pigment_luminance_preserve: f32,
    has_dual_tip: u32,
    paint_load: [f32; 4],
    dual_tip_size: [u32; 2],
    _pad3: u32,
    _pad4: u32,
    pressure_color_load: f32,
    pressure_blending: f32,
    pressure_dilution: f32,
    color_mix_space: u32,
}

const _: () = {
    assert!(std::mem::size_of::<WetMixParamsGpu>() == 128);
    assert!(std::mem::offset_of!(WetMixParamsGpu, pressure_color_load) == 112);
    assert!(std::mem::offset_of!(WetMixParamsGpu, pressure_blending) == 116);
    assert!(std::mem::offset_of!(WetMixParamsGpu, pressure_dilution) == 120);
};

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct WetMixStepUniform {
    dab_index: u32,
    sample_min_x: i32,
    sample_min_y: i32,
    sample_w: u32,
    sample_h: u32,
    stamp_x0: i32,
    stamp_y0: i32,
    stamp_x1: i32,
    stamp_y1: i32,
    blit_count: u32,
    blit_base: u32,
    watercolor_fringe: f32,
    watercolor_fringe_radius: f32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

const _: () = assert!(std::mem::size_of::<WetMixStepUniform>() == 64);

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct WetMixStateGpu {
    bucket_rgba: [f32; 4],
    mixed_dab_rgba: [f32; 4],
    initialized: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

const STATE_BYTES: u64 = std::mem::size_of::<WetMixStateGpu>() as u64;
const _: () = assert!(STATE_BYTES == 48);
// Keep at most one short stroke's staging buffer, even after large canvases.
const MAX_CACHED_READBACK_BYTES: u64 = STATE_BYTES + 4 * WORKING_TILE_BYTES as u64;

pub(crate) struct WetMixPipelines {
    bgl_common: wgpu::BindGroupLayout,
    bgl_sample: wgpu::BindGroupLayout,
    bgl_stamp: wgpu::BindGroupLayout,
    bgl_blit: wgpu::BindGroupLayout,
    sample_pipeline: wgpu::ComputePipeline,
    stamp_pipeline: wgpu::ComputePipeline,
    blit_pipeline: wgpu::ComputePipeline,
    step_stride: usize,
    dummy_tex_view: wgpu::TextureView,
    // At most one cleared pair per device (12 MiB). Concurrent strokes never wait.
    tile_cache: Mutex<Option<(wgpu::Buffer, wgpu::Buffer)>>,
    readback_cache: Mutex<Option<wgpu::Buffer>>,
}

impl WetMixPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-wet-mix-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/pigment_common.wgsl"),
                    "\n",
                    include_str!("shaders/brush_tex_common.wgsl"),
                    "\n",
                    include_str!("shaders/wet_mix.wgsl"),
                )
                .into(),
            ),
        });

        let step_align = device.limits().min_uniform_buffer_offset_alignment.max(1) as usize;
        let step_size = std::mem::size_of::<WetMixStepUniform>();
        let step_stride = step_size.div_ceil(step_align) * step_align;

        let bgl_common = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-wet-mix-common-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: true,
                        min_binding_size: std::num::NonZeroU64::new(step_size as u64),
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let bgl_sample = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-wet-mix-sample-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bgl_stamp = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-wet-mix-stamp-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bgl_blit = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-wet-mix-blit-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::StorageTexture {
                        access: wgpu::StorageTextureAccess::WriteOnly,
                        format: wgpu::TextureFormat::Rgba8Unorm,
                        view_dimension: wgpu::TextureViewDimension::D2,
                    },
                    count: None,
                },
            ],
        });

        let sample_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-wet-mix-sample-layout"),
            bind_group_layouts: &[Some(&bgl_common), Some(&bgl_sample)],
            immediate_size: 0,
        });
        let stamp_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-wet-mix-stamp-layout"),
            bind_group_layouts: &[Some(&bgl_common), Some(&bgl_stamp)],
            immediate_size: 0,
        });
        let blit_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-wet-mix-blit-layout"),
            bind_group_layouts: &[Some(&bgl_common), Some(&bgl_blit)],
            immediate_size: 0,
        });

        let sample_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("saier-wet-mix-sample-pipeline"),
            layout: Some(&sample_layout),
            module: &shader,
            entry_point: Some("sample_and_mix_bucket"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let stamp_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("saier-wet-mix-stamp-pipeline"),
            layout: Some(&stamp_layout),
            module: &shader,
            entry_point: Some("stamp_mixed_dab"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let blit_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("saier-wet-mix-blit-pipeline"),
            layout: Some(&blit_layout),
            module: &shader,
            entry_point: Some("blit_wet_mix_to_committed"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });

        let dummy_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("saier-wet-mix-dummy-r8"),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::R8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let dummy_tex_view = dummy_tex.create_view(&wgpu::TextureViewDescriptor::default());

        Self {
            bgl_common,
            bgl_sample,
            bgl_stamp,
            bgl_blit,
            sample_pipeline,
            stamp_pipeline,
            blit_pipeline,
            step_stride,
            dummy_tex_view,
            tile_cache: Mutex::new(None),
            readback_cache: Mutex::new(None),
        }
    }
}

pub(crate) fn create_r8_texture(
    device: &wgpu::Device,
    label: &str,
    w: u32,
    h: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

pub(crate) fn write_r8_texture(
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    w: u32,
    h: u32,
    alpha: &[u8],
) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        alpha,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

/// Uploads `alpha` (`w * h` bytes) into `tex` via a mapped staging buffer and `encoder.copy_buffer_to_texture`
/// so compute-only paths never emit unsubmitted `queue.write_*` transfers outside `PresentFrame::begin_frame()`.
pub(crate) fn stage_r8_texture_copy(
    device: &wgpu::Device,
    encoder: &mut wgpu::CommandEncoder,
    tex: &wgpu::Texture,
    w: u32,
    h: u32,
    alpha: &[u8],
) -> wgpu::Buffer {
    let w_usize = w.max(1) as usize;
    let h_usize = h.max(1) as usize;
    let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
    let padded_row = w_usize.div_ceil(align) * align;
    let mut padded = vec![0u8; padded_row * h_usize];
    for row in 0..h_usize {
        let src_start = row * w_usize;
        let src_end = (src_start + w_usize).min(alpha.len());
        if src_start < src_end {
            let len = src_end - src_start;
            padded[row * padded_row..row * padded_row + len]
                .copy_from_slice(&alpha[src_start..src_end]);
        }
    }
    let staging = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
        label: Some("saier-r8-staging"),
        contents: &padded,
        usage: wgpu::BufferUsages::COPY_SRC,
    });
    encoder.copy_buffer_to_texture(
        wgpu::TexelCopyBufferInfo {
            buffer: &staging,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(padded_row as u32),
                rows_per_image: Some(h.max(1)),
            },
        },
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        wgpu::Extent3d {
            width: w.max(1),
            height: h.max(1),
            depth_or_array_layers: 1,
        },
    );
    staging
}

fn device_max_wet_mix_slots(device: &wgpu::Device) -> u32 {
    let limits = device.limits();
    let max_binding = limits.max_storage_buffer_binding_size as usize;
    let max_buf = limits.max_buffer_size.saturating_sub(STATE_BYTES) as usize;
    let allowed = (max_binding / WORKING_TILE_BYTES)
        .min(max_buf / WORKING_TILE_BYTES)
        .min(MAX_WET_MIX_SLOTS as usize);
    (allowed as u32).max(1)
}

// Copy whole rows in one command per writable tile, regardless of brush height.
// Pixel ranges are tile-local. Source offsets refer to the resident GPU slot.
struct ReadbackBand {
    coord: TileCoord,
    pixels: std::ops::Range<usize>,
    source_offset: u64,
}

impl ReadbackBand {
    fn byte_len(&self) -> u64 {
        (self.pixels.len() * PIXEL_BYTES) as u64
    }
}

fn readback_bands(
    coords: &[TileCoord],
    canvas_h: u32,
    damage: Option<&HashMap<TileCoord, RectU32>>,
) -> Result<Vec<ReadbackBand>, GpuError> {
    let mut bands = Vec::with_capacity(coords.len());
    for (slot, &coord) in coords.iter().enumerate() {
        let pixels = if let Some(damage) = damage {
            let Some(rect) = damage.get(&coord) else {
                continue; // Read-only neighbour used for the fringe preview.
            };
            let top = coord.y as u32 * TILE_SIZE;
            let start = rect.y.saturating_sub(top);
            let bottom = rect.y.saturating_add(rect.height);
            // The stamp shader can also write padding on the last partial page.
            let end = if bottom >= canvas_h {
                TILE_SIZE
            } else {
                bottom.saturating_sub(top).min(TILE_SIZE)
            };
            if start >= end || rect.height == 0 {
                return Err(GpuError::BufferMap("invalid wet-mix damage".into()));
            }
            (start * TILE_SIZE) as usize..(end * TILE_SIZE) as usize
        } else {
            0..TILE_PIXELS
        };
        bands.push(ReadbackBand {
            coord,
            source_offset: (slot * WORKING_TILE_BYTES + pixels.start * PIXEL_BYTES) as u64,
            pixels,
        });
    }
    if damage.is_some_and(|d| d.len() != bands.len()) {
        return Err(GpuError::BufferMap("missing wet-mix working tile".into()));
    }
    Ok(bands)
}

/// Persistent GPU compute session for high-speed 200px+ smudge and watercolor mixing strokes.
///
/// Keeps touched working tiles resident in GPU storage buffers throughout the stroke without
/// intermediate CPU-GPU readback stalls, blitting dirty regions directly into `committed_tex`
/// per frame and reading modified tiles back once on pen-up.
pub struct GpuWetMixSession {
    device: wgpu::Device,
    queue: wgpu::Queue,
    pipelines: Arc<WetMixPipelines>,
    canvas_w: u32,
    canvas_h: u32,
    grid_w: u32,
    grid_h: u32,
    watercolor_fringe: f32,
    watercolor_fringe_radius: f32,
    max_slots: u32,
    sample_all: bool,
    config: SmudgeConfig,
    lock_alpha: bool,
    params: WetMixParamsGpu,
    params_buf: wgpu::Buffer,
    step_buf: wgpu::Buffer,
    step_cap: usize,
    step_used: usize,
    dab_buf: wgpu::Buffer,
    dab_cap: usize,
    dab_used: usize,
    page_table_cpu: Vec<u32>,
    page_table_buf: wgpu::Buffer,
    wet_state_buf: wgpu::Buffer,
    working_buf: wgpu::Buffer,
    below_buf: wgpu::Buffer,
    sample_buf: Option<wgpu::Buffer>,
    blit_list_buf: wgpu::Buffer,
    blit_list_cap: usize,
    blit_list_used: usize,
    slot_map: HashMap<TileCoord, u32>,
    stroke_damage: HashMap<TileCoord, RectU32>,
    preview_damage: HashMap<TileCoord, RectU32>,
    slot_coords: Vec<TileCoord>,
    cap_slots: u32,
    capacity_exceeded: bool,
    tip_tex: Option<(wgpu::Texture, wgpu::TextureView)>,
    paper_tex: Option<(wgpu::Texture, wgpu::TextureView)>,
    dual_tip_tex: Option<(wgpu::Texture, wgpu::TextureView)>,
    pending_tip_upload: Option<(u32, u32, Vec<u8>)>,
    pending_paper_upload: Option<(u32, u32, Vec<u8>)>,
    pending_dual_tip_upload: Option<(u32, u32, Vec<u8>)>,
    bg_common: wgpu::BindGroup,
    bg_sample: wgpu::BindGroup,
    bg_stamp: wgpu::BindGroup,
}

impl GpuWetMixSession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn begin(
        device: wgpu::Device,
        queue: wgpu::Queue,
        pipelines: Arc<WetMixPipelines>,
        canvas_w: u32,
        canvas_h: u32,
        config: SmudgeConfig,
        lock_alpha: bool,
        sample_all: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) -> Self {
        let cw = canvas_w.max(1);
        let ch = canvas_h.max(1);
        let grid_w = cw.div_ceil(TILE_SIZE).max(1);
        let grid_h = ch.div_ceil(TILE_SIZE).max(1);
        let pt_len = (grid_w as usize).saturating_mul(grid_h as usize).max(1);
        let max_slots = device_max_wet_mix_slots(&device).min(grid_w.saturating_mul(grid_h));

        let (tip_tex, pending_tip_upload, tip_size, has_tip) = if let Some(tip) = custom_tip {
            let pair = create_r8_texture(&device, "saier-wet-mix-tip", tip.width, tip.height);
            (
                Some(pair),
                Some((tip.width, tip.height, tip.alpha.clone())),
                [tip.width, tip.height],
                1u32,
            )
        } else {
            (None, None, [1, 1], 0u32)
        };

        let (paper_tex, pending_paper_upload, paper_size, has_paper) =
            if let Some(tex) = custom_texture {
                let pair = create_r8_texture(&device, "saier-wet-mix-paper", tex.width, tex.height);
                (
                    Some(pair),
                    Some((tex.width, tex.height, tex.alpha.clone())),
                    [tex.width, tex.height],
                    1u32,
                )
            } else {
                (None, None, [1, 1], 0u32)
            };

        let (dual_tip_tex, pending_dual_tip_upload, dual_tip_size, has_dual_tip) = if let Some(dt) =
            dual_tip
        {
            let pair = create_r8_texture(&device, "saier-wet-mix-dual-tip", dt.width, dt.height);
            (
                Some(pair),
                Some((dt.width, dt.height, dt.alpha.clone())),
                [dt.width, dt.height],
                1u32,
            )
        } else {
            (None, None, [1, 1], 0u32)
        };

        let params = WetMixParamsGpu {
            canvas_size: [cw, ch],
            grid_size: [grid_w, grid_h],
            tip_size,
            paper_size,
            has_tip,
            has_paper,
            lock_alpha: u32::from(lock_alpha),
            keep_opacity: u32::from(config.keep_opacity),
            sample_all: u32::from(sample_all),
            persistence: config.persistence,
            strength: config.strength,
            blending: config.blending,
            dilution: config.dilution,
            pigment_mix: config.pigment_mix.clamp(0.0, 1.0),
            pigment_luminance_preserve: config.pigment_luminance_preserve.clamp(0.0, 1.0),
            has_dual_tip,
            paint_load: config.paint_load,
            dual_tip_size,
            _pad3: 0,
            _pad4: 0,
            pressure_color_load: config.pressure_color_load.clamp(0.0, 1.0),
            pressure_blending: config.pressure_blending.clamp(0.0, 1.0),
            pressure_dilution: config.pressure_dilution.clamp(0.0, 1.0),
            color_mix_space: u32::from(config.color_mix_space == ColorMixSpace::Srgb),
        };
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-wet-mix-params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM,
        });

        let step_cap = 256usize;
        let step_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-wet-mix-steps"),
            size: (step_cap * pipelines.step_stride) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let dab_cap = 256usize;
        let dab_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-wet-mix-dabs"),
            size: (dab_cap * std::mem::size_of::<GpuLiveDab>()) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let page_table_cpu = vec![PAGE_TABLE_UNMAPPED; pt_len];
        let page_table_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-wet-mix-page-table"),
            contents: bytemuck::cast_slice(&page_table_cpu),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let init_state = WetMixStateGpu {
            bucket_rgba: [0.0; 4],
            mixed_dab_rgba: [0.0; 4],
            initialized: 0,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        };
        let wet_state_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-wet-mix-state"),
            contents: bytemuck::bytes_of(&init_state),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });

        let cap_slots = INITIAL_WET_MIX_SLOTS.min(max_slots);
        let make_buffer = |label, tile_bytes: usize| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: (cap_slots as usize * tile_bytes) as u64,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        };
        let cached = pipelines.tile_cache.try_lock().ok().and_then(|mut cache| {
            cache.take().filter(|(working, _)| {
                working.size() == (cap_slots as usize * WORKING_TILE_BYTES) as u64
            })
        });
        let (working_buf, below_buf) = cached.unwrap_or_else(|| {
            (
                make_buffer("saier-wet-mix-working-tiles", WORKING_TILE_BYTES),
                make_buffer("saier-wet-mix-below-tiles", BELOW_TILE_BYTES),
            )
        });
        let sample_buf =
            sample_all.then(|| make_buffer("saier-wet-mix-sample-tiles", WORKING_TILE_BYTES));

        let blit_list_cap = MAX_WET_MIX_SLOTS as usize;
        let blit_list_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-wet-mix-blit-list"),
            size: (blit_list_cap * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bg_common = Self::build_common_bg(
            &device,
            &pipelines,
            &params_buf,
            &step_buf,
            &dab_buf,
            &page_table_buf,
            tip_tex.as_ref().map(|(_, v)| v),
            paper_tex.as_ref().map(|(_, v)| v),
            dual_tip_tex.as_ref().map(|(_, v)| v),
        );
        let bg_sample = Self::build_sample_bg(
            &device,
            &pipelines,
            sample_buf.as_ref().unwrap_or(&working_buf),
            &wet_state_buf,
        );
        let bg_stamp = Self::build_stamp_bg(&device, &pipelines, &wet_state_buf, &working_buf);

        Self {
            device,
            queue,
            pipelines,
            canvas_w: cw,
            canvas_h: ch,
            grid_w,
            grid_h,
            watercolor_fringe: 0.0,
            watercolor_fringe_radius: DEFAULT_WATERCOLOR_FRINGE_RADIUS,
            max_slots,
            sample_all,
            config,
            lock_alpha,
            params,
            params_buf,
            step_buf,
            step_cap,
            step_used: 0,
            dab_buf,
            dab_cap,
            dab_used: 0,
            page_table_cpu,
            page_table_buf,
            wet_state_buf,
            working_buf,
            below_buf,
            sample_buf,
            blit_list_buf,
            blit_list_cap,
            blit_list_used: 0,
            slot_map: HashMap::new(),
            stroke_damage: HashMap::new(),
            preview_damage: HashMap::new(),
            slot_coords: Vec::new(),
            cap_slots,
            capacity_exceeded: false,
            tip_tex,
            paper_tex,
            dual_tip_tex,
            pending_tip_upload,
            pending_paper_upload,
            pending_dual_tip_upload,
            bg_common,
            bg_sample,
            bg_stamp,
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn build_common_bg(
        device: &wgpu::Device,
        pipelines: &WetMixPipelines,
        params_buf: &wgpu::Buffer,
        step_buf: &wgpu::Buffer,
        dab_buf: &wgpu::Buffer,
        page_table_buf: &wgpu::Buffer,
        tip_view: Option<&wgpu::TextureView>,
        paper_view: Option<&wgpu::TextureView>,
        dual_tip_view: Option<&wgpu::TextureView>,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-wet-mix-common-bg"),
            layout: &pipelines.bgl_common,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: step_buf,
                        offset: 0,
                        size: std::num::NonZeroU64::new(
                            std::mem::size_of::<WetMixStepUniform>() as u64
                        ),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: dab_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: page_table_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(
                        tip_view.unwrap_or(&pipelines.dummy_tex_view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(
                        paper_view.unwrap_or(&pipelines.dummy_tex_view),
                    ),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(
                        dual_tip_view.unwrap_or(&pipelines.dummy_tex_view),
                    ),
                },
            ],
        })
    }

    fn build_sample_bg(
        device: &wgpu::Device,
        pipelines: &WetMixPipelines,
        sample_src_buf: &wgpu::Buffer,
        wet_state_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-wet-mix-sample-bg"),
            layout: &pipelines.bgl_sample,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: sample_src_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wet_state_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn build_stamp_bg(
        device: &wgpu::Device,
        pipelines: &WetMixPipelines,
        wet_state_buf: &wgpu::Buffer,
        working_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-wet-mix-stamp-bg"),
            layout: &pipelines.bgl_stamp,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wet_state_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: working_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn rebuild_common_bg(&mut self) {
        self.bg_common = Self::build_common_bg(
            &self.device,
            &self.pipelines,
            &self.params_buf,
            &self.step_buf,
            &self.dab_buf,
            &self.page_table_buf,
            self.tip_tex.as_ref().map(|(_, v)| v),
            self.paper_tex.as_ref().map(|(_, v)| v),
            self.dual_tip_tex.as_ref().map(|(_, v)| v),
        );
    }

    /// Returns active brush smudge configuration for trajectory metadata.
    #[must_use]
    pub const fn config(&self) -> SmudgeConfig {
        self.config
    }

    #[must_use]
    pub const fn sample_all(&self) -> bool {
        self.sample_all
    }

    #[must_use]
    pub const fn lock_alpha(&self) -> bool {
        self.lock_alpha
    }

    /// Maximum number of resident GPU tile slots permitted by the active device limits.
    #[must_use]
    pub const fn max_slots(&self) -> u32 {
        self.max_slots
    }

    /// Apply a layer edge only to the preview. Brush sampling and readback stay unshaded.
    pub fn set_watercolor_fringe(&mut self, strength: f32) {
        self.watercolor_fringe = strength.clamp(0.0, 1.0);
    }

    /// Apply both layer edge strength and radial width `[1.0, 15.0]` to the preview.
    pub fn set_watercolor_fringe_params(&mut self, strength: f32, radius: f32) {
        self.watercolor_fringe = strength.clamp(0.0, 1.0);
        self.watercolor_fringe_radius = clamp_watercolor_fringe_radius(radius);
    }

    /// Whether preview pixels need a border ring of alpha samples.
    #[must_use]
    pub fn has_watercolor_fringe(&self) -> bool {
        self.watercolor_fringe > 0.001
    }

    /// Integer pixel halo margin needed for the active watercolor fringe width (`0` when disabled).
    #[must_use]
    pub fn watercolor_fringe_margin(&self) -> u32 {
        if self.has_watercolor_fringe() {
            clamp_watercolor_fringe_radius(self.watercolor_fringe_radius).ceil() as u32
        } else {
            0
        }
    }

    /// Inclusive tile coordinate bounds `(min_tx, max_tx, min_ty, max_ty)` whose writable damage
    /// rect (including watercolor fringe halo) overlaps `dab`.
    #[must_use]
    pub fn damage_tile_range_for_dab(&self, dab: &BrushDab) -> (i32, i32, i32, i32) {
        if dab.radius <= 0.0 {
            return (0, -1, 0, -1);
        }
        let margin = self.watercolor_fringe_margin();
        if margin == 0 {
            return touched_tile_range_for_dab(dab);
        }
        let clamped_r = dab.radius.max(0.5);
        let eff_r = if dab.rotation.abs() > 1e-4 {
            clamped_r * 1.45
        } else {
            clamped_r
        };
        touched_tile_range_for_disk(dab.x, dab.y, eff_r + margin as f32)
    }

    fn merge_dab_damage(
        map: &mut HashMap<TileCoord, RectU32>,
        canvas_w: u32,
        canvas_h: u32,
        coord: TileCoord,
        dab: &BrushDab,
        full_tile: bool,
        extra_margin: i32,
    ) -> bool {
        let (ox, oy) = coord.pixel_origin();
        let right = (ox + TILE_SIZE as i32).min(canvas_w as i32);
        let bottom = (oy + TILE_SIZE as i32).min(canvas_h as i32);
        let (x0, y0, x1, y1) = if full_tile {
            (ox, oy, right, bottom)
        } else {
            // Match the rotated tip envelope, plus antialiasing and any optional preview fringe.
            let clamped_r = dab.radius.max(0.5);
            let r = if dab.rotation.abs() > 1e-4 {
                clamped_r * 1.45
            } else {
                clamped_r
            };
            let pad = r.ceil() as i32 + 1 + extra_margin;
            (
                (dab.x.floor() as i32 - pad).max(ox),
                (dab.y.floor() as i32 - pad).max(oy),
                (dab.x.ceil() as i32 + pad + 1).min(right),
                (dab.y.ceil() as i32 + pad + 1).min(bottom),
            )
        };
        if x1 <= x0 || y1 <= y0 {
            return false;
        }
        let mut rect = RectU32::new(x0 as u32, y0 as u32, (x1 - x0) as u32, (y1 - y0) as u32);
        if let Some(prev) = map.get_mut(&coord) {
            let right = (prev.x + prev.width).max(rect.x + rect.width);
            let bottom = (prev.y + prev.height).max(rect.y + rect.height);
            rect.x = rect.x.min(prev.x);
            rect.y = rect.y.min(prev.y);
            rect.width = right - rect.x;
            rect.height = bottom - rect.y;
            *prev = rect;
            return false;
        }
        map.insert(coord, rect);
        true
    }

    /// Accumulate the writable part of a tile directly touched by `dab` (excluding fringe-only
    /// neighbors). Returns true on the first write to this tile.
    pub fn track_dab_damage(&mut self, coord: TileCoord, dab: &BrushDab, full_tile: bool) -> bool {
        Self::merge_dab_damage(
            &mut self.stroke_damage,
            self.canvas_w,
            self.canvas_h,
            coord,
            dab,
            full_tile,
            0,
        )
    }

    /// Accumulate preview blit damage for `dab`, including watercolor fringe halos across tile
    /// boundaries, without marking fringe-only neighbor tiles as committed stroke writes.
    pub fn track_preview_damage(&mut self, coord: TileCoord, dab: &BrushDab, full_tile: bool) {
        let fringe_pad = self.watercolor_fringe_margin().max(1) as i32;
        Self::merge_dab_damage(
            &mut self.preview_damage,
            self.canvas_w,
            self.canvas_h,
            coord,
            dab,
            full_tile,
            fringe_pad,
        );
    }

    /// Drain dirty regions at pen-up. Read-only fringe neighbours are excluded.
    pub fn take_stroke_damage(&mut self) -> HashMap<TileCoord, RectU32> {
        self.preview_damage.clear();
        std::mem::take(&mut self.stroke_damage)
    }

    /// Expands writable stroke damage rectangles by the active watercolor fringe halo
    /// (clamped to canvas bounds) for display / navigator invalidation without inflating
    /// GPU readback or commit bounds.
    #[must_use]
    pub fn expand_damage_for_display(&self, damage: &HashMap<TileCoord, RectU32>) -> Vec<RectU32> {
        let pad = if self.has_watercolor_fringe() {
            self.watercolor_fringe_margin().max(1)
        } else {
            0
        };
        damage
            .values()
            .filter_map(|&rect| {
                let x0 = rect.x.saturating_sub(pad);
                let y0 = rect.y.saturating_sub(pad);
                let x1 = rect
                    .x
                    .saturating_add(rect.width)
                    .saturating_add(pad)
                    .min(self.canvas_w);
                let y1 = rect
                    .y
                    .saturating_add(rect.height)
                    .saturating_add(pad)
                    .min(self.canvas_h);
                (x1 > x0 && y1 > y0).then_some(RectU32::new(x0, y0, x1 - x0, y1 - y0))
            })
            .collect()
    }

    /// Returns `true` if `coord` already resides in the GPU tile pool.
    #[must_use]
    pub fn has_tile(&self, coord: TileCoord) -> bool {
        self.slot_map.contains_key(&coord)
    }

    /// Returns every tile coordinate currently allocated in this session.
    #[must_use]
    pub fn resident_coords(&self) -> &[TileCoord] {
        &self.slot_coords
    }

    fn below_tile_bytes<'a>(&self, coord: TileCoord, below: &'a [u8]) -> Option<Cow<'a, [u8]>> {
        let ox = (coord.x as u32) * TILE_SIZE;
        let oy = (coord.y as u32) * TILE_SIZE;
        let vw = (self.canvas_w.saturating_sub(ox)).min(TILE_SIZE) as usize;
        let vh = (self.canvas_h.saturating_sub(oy)).min(TILE_SIZE) as usize;
        let expected = vw * vh * 4;
        if below.len() != expected {
            return None;
        }
        if vw == TILE_SIZE as usize && vh == TILE_SIZE as usize {
            return Some(Cow::Borrowed(below));
        }
        let mut padded = vec![0u8; BELOW_TILE_BYTES];
        for row in 0..vh {
            let src = &below[row * vw * 4..(row + 1) * vw * 4];
            let dst_off = row * (TILE_SIZE as usize) * 4;
            padded[dst_off..dst_off + vw * 4].copy_from_slice(src);
        }
        Some(Cow::Owned(padded))
    }

    fn allocate_slot_and_grow(
        &mut self,
        coord: TileCoord,
        encoder: Option<&mut wgpu::CommandEncoder>,
    ) -> Option<u32> {
        if coord.x < 0
            || coord.y < 0
            || (coord.x as u32) >= self.grid_w
            || (coord.y as u32) >= self.grid_h
        {
            return None;
        }
        if let Some(&slot) = self.slot_map.get(&coord) {
            return Some(slot);
        }
        let next_slot = self.slot_coords.len() as u32;
        if next_slot >= self.max_slots {
            self.capacity_exceeded = true;
            return None;
        }
        if next_slot >= self.cap_slots {
            let new_cap = (self.cap_slots * 2).min(self.max_slots);
            self.grow_tile_buffers(new_cap, encoder);
        }
        self.slot_map.insert(coord, next_slot);
        self.slot_coords.push(coord);
        let pt_idx = (coord.y as usize) * (self.grid_w as usize) + (coord.x as usize);
        self.page_table_cpu[pt_idx] = next_slot;
        Some(next_slot)
    }

    /// Ensures the tile at `coord` is uploaded to its GPU slot.
    ///
    /// Callers in desktop/macOS interactive loops MUST invoke this only after a
    /// swapchain frame is acquired via `begin_frame()`.
    pub fn ensure_tile_uploaded(
        &mut self,
        coord: TileCoord,
        active_tile: Option<&TileBuffer>,
        sample_tile: Option<&TileBuffer>,
        below_rgba8: Option<&[u8]>,
    ) -> bool {
        self.ensure_tile_uploaded_with_encoder(None, coord, active_tile, sample_tile, below_rgba8)
    }

    /// Ensures the tile at `coord` is uploaded, encoding any pool-growth copies directly into
    /// `encoder` so callers chaining multiple batches on a single encoder stay stream-ordered.
    pub fn ensure_tile_uploaded_with_encoder(
        &mut self,
        mut encoder: Option<&mut wgpu::CommandEncoder>,
        coord: TileCoord,
        active_tile: Option<&TileBuffer>,
        sample_tile: Option<&TileBuffer>,
        below_rgba8: Option<&[u8]>,
    ) -> bool {
        if self.slot_map.contains_key(&coord) {
            return true;
        }
        let Some(next_slot) = self.allocate_slot_and_grow(coord, encoder.as_deref_mut()) else {
            return false;
        };
        let work_offset = u64::from(next_slot) * WORKING_TILE_BYTES as u64;
        let below_offset = u64::from(next_slot) * BELOW_TILE_BYTES as u64;
        let pt_idx = (coord.y as usize) * (self.grid_w as usize) + (coord.x as usize);

        // Slots are append-only and growth copies only the occupied prefix.
        // New and recycled buffers both start clear. Empty inputs require no upload.
        if let Some(tile) = active_tile {
            self.write_or_stage(
                encoder.as_deref_mut(),
                &self.working_buf,
                work_offset,
                bytemuck::cast_slice(tile.as_pixels()),
            );
        }
        if let (Some(buf), Some(tile)) = (&self.sample_buf, sample_tile) {
            self.write_or_stage(
                encoder.as_deref_mut(),
                buf,
                work_offset,
                bytemuck::cast_slice(tile.as_pixels()),
            );
        }
        if let Some(bytes) = below_rgba8.and_then(|data| self.below_tile_bytes(coord, data)) {
            self.write_or_stage(
                encoder.as_deref_mut(),
                &self.below_buf,
                below_offset,
                &bytes,
            );
        }
        self.write_or_stage(
            encoder,
            &self.page_table_buf,
            (pt_idx * 4) as u64,
            bytemuck::bytes_of(&next_slot),
        );
        true
    }

    fn grow_tile_buffers(&mut self, new_cap: u32, encoder: Option<&mut wgpu::CommandEncoder>) {
        if new_cap <= self.cap_slots {
            return;
        }
        let old_work_bytes = (self.cap_slots as u64) * (WORKING_TILE_BYTES as u64);
        let new_work_bytes = (new_cap as u64) * (WORKING_TILE_BYTES as u64);
        let new_working = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-wet-mix-working-tiles"),
            size: new_work_bytes,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let old_below_bytes = (self.cap_slots as u64) * (BELOW_TILE_BYTES as u64);
        let new_below_bytes = (new_cap as u64) * (BELOW_TILE_BYTES as u64);
        let new_below = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-wet-mix-below-tiles"),
            size: new_below_bytes,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let new_sample = self.sample_all.then(|| {
            self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-wet-mix-sample-tiles"),
                size: new_work_bytes,
                usage: wgpu::BufferUsages::STORAGE
                    | wgpu::BufferUsages::COPY_DST
                    | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        });

        if let Some(ext_enc) = encoder {
            ext_enc.copy_buffer_to_buffer(&self.working_buf, 0, &new_working, 0, old_work_bytes);
            ext_enc.copy_buffer_to_buffer(&self.below_buf, 0, &new_below, 0, old_below_bytes);
            if let (Some(old_s), Some(new_s)) = (&self.sample_buf, &new_sample) {
                ext_enc.copy_buffer_to_buffer(old_s, 0, new_s, 0, old_work_bytes);
            }
        } else {
            let mut enc = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("saier-wet-mix-grow-tiles"),
                });
            enc.copy_buffer_to_buffer(&self.working_buf, 0, &new_working, 0, old_work_bytes);
            enc.copy_buffer_to_buffer(&self.below_buf, 0, &new_below, 0, old_below_bytes);
            if let (Some(old_s), Some(new_s)) = (&self.sample_buf, &new_sample) {
                enc.copy_buffer_to_buffer(old_s, 0, new_s, 0, old_work_bytes);
            }
            self.queue.submit(Some(enc.finish()));
        }

        self.working_buf = new_working;
        self.below_buf = new_below;
        self.sample_buf = new_sample;
        self.cap_slots = new_cap;
        self.bg_sample = Self::build_sample_bg(
            &self.device,
            &self.pipelines,
            self.sample_buf.as_ref().unwrap_or(&self.working_buf),
            &self.wet_state_buf,
        );
        self.bg_stamp = Self::build_stamp_bg(
            &self.device,
            &self.pipelines,
            &self.wet_state_buf,
            &self.working_buf,
        );
    }

    fn flush_asset_uploads(&mut self, encoder: &mut wgpu::CommandEncoder) -> Vec<wgpu::Buffer> {
        let mut staged = Vec::new();
        if let Some((w, h, alpha)) = self.pending_tip_upload.take() {
            if let Some((tex, _)) = &self.tip_tex {
                staged.push(stage_r8_texture_copy(
                    &self.device,
                    encoder,
                    tex,
                    w,
                    h,
                    &alpha,
                ));
            }
        }
        if let Some((w, h, alpha)) = self.pending_paper_upload.take() {
            if let Some((tex, _)) = &self.paper_tex {
                staged.push(stage_r8_texture_copy(
                    &self.device,
                    encoder,
                    tex,
                    w,
                    h,
                    &alpha,
                ));
            }
        }
        if let Some((w, h, alpha)) = self.pending_dual_tip_upload.take() {
            if let Some((tex, _)) = &self.dual_tip_tex {
                staged.push(stage_r8_texture_copy(
                    &self.device,
                    encoder,
                    tex,
                    w,
                    h,
                    &alpha,
                ));
            }
        }
        staged
    }

    /// Updates custom brush tip / paper texture assets by allocating versioned uniform/texture
    /// state so prior unsubmitted passes retain their bindings safely.
    pub fn set_assets(
        &mut self,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
    ) {
        self.set_assets_with_dual_tip(custom_texture, custom_tip, None);
    }

    /// Updates custom brush tip, paper texture, and optional secondary dual-brush tip assets.
    pub fn set_assets_with_dual_tip(
        &mut self,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) {
        let mut changed = false;
        match custom_tip {
            Some(tip) => {
                self.tip_tex = Some(create_r8_texture(
                    &self.device,
                    "saier-wet-mix-tip",
                    tip.width,
                    tip.height,
                ));
                self.pending_tip_upload = Some((tip.width, tip.height, tip.alpha.clone()));
                self.params.tip_size = [tip.width, tip.height];
                self.params.has_tip = 1;
                changed = true;
            }
            None if self.params.has_tip != 0 => {
                self.tip_tex = None;
                self.pending_tip_upload = None;
                self.params.tip_size = [1, 1];
                self.params.has_tip = 0;
                changed = true;
            }
            None => {}
        }
        match custom_texture {
            Some(tex) => {
                self.paper_tex = Some(create_r8_texture(
                    &self.device,
                    "saier-wet-mix-paper",
                    tex.width,
                    tex.height,
                ));
                self.pending_paper_upload = Some((tex.width, tex.height, tex.alpha.clone()));
                self.params.paper_size = [tex.width, tex.height];
                self.params.has_paper = 1;
                changed = true;
            }
            None if self.params.has_paper != 0 => {
                self.paper_tex = None;
                self.pending_paper_upload = None;
                self.params.paper_size = [1, 1];
                self.params.has_paper = 0;
                changed = true;
            }
            None => {}
        }
        match dual_tip {
            Some(dt) => {
                self.dual_tip_tex = Some(create_r8_texture(
                    &self.device,
                    "saier-wet-mix-dual-tip",
                    dt.width,
                    dt.height,
                ));
                self.pending_dual_tip_upload = Some((dt.width, dt.height, dt.alpha.clone()));
                self.params.dual_tip_size = [dt.width, dt.height];
                self.params.has_dual_tip = 1;
                changed = true;
            }
            None if self.params.has_dual_tip != 0 => {
                self.dual_tip_tex = None;
                self.pending_dual_tip_upload = None;
                self.params.dual_tip_size = [1, 1];
                self.params.has_dual_tip = 0;
                changed = true;
            }
            None => {}
        }
        if changed {
            self.params_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("saier-wet-mix-params"),
                    contents: bytemuck::bytes_of(&self.params),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            self.rebuild_common_bg();
        }
    }

    /// Records GPU wet-mixing passes for `dabs` into `encoder` without blitting to swapchain textures.
    ///
    /// Returns touched document-space dirty rects `[x, y, width, height]` or whole tiles if no damage was tracked.
    pub fn record_dabs(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        dabs: &[BrushDab],
    ) -> Vec<[u32; 4]> {
        self.record_dabs_internal(encoder, None, dabs, false)
    }

    /// Records GPU wet-mixing passes for `dabs` AND composites the dirty tiles into
    /// `committed_storage_view` (`Rgba8Unorm` `STORAGE_BINDING`) in the same encoder.
    ///
    /// Returns touched document-space dirty rects `[x, y, width, height]` for mipmap updates.
    pub fn record_dabs_and_blit(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        committed_storage_view: &wgpu::TextureView,
        dabs: &[BrushDab],
    ) -> Vec<[u32; 4]> {
        self.record_dabs_internal(encoder, Some(committed_storage_view), dabs, false)
    }

    fn write_or_stage(
        &self,
        encoder: Option<&mut wgpu::CommandEncoder>,
        target: &wgpu::Buffer,
        offset: u64,
        data: &[u8],
    ) {
        if let Some(encoder) = encoder {
            let staging = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("saier-wet-mix-copy-stage"),
                    contents: data,
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            encoder.copy_buffer_to_buffer(&staging, 0, target, offset, data.len() as u64);
        } else {
            self.queue.write_buffer(target, offset, data);
        }
    }

    fn record_dabs_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        committed_storage_view: Option<&wgpu::TextureView>,
        dabs: &[BrushDab],
        stage_on_encoder: bool,
    ) -> Vec<[u32; 4]> {
        if dabs.is_empty() {
            return Vec::new();
        }
        let _asset_staging = self.flush_asset_uploads(encoder);

        let needs_blit_step = committed_storage_view.is_some();
        let total_steps = dabs.len() + usize::from(needs_blit_step);

        let mut rebuild_common = false;
        if self.dab_used + dabs.len() > self.dab_cap {
            let new_cap = (self.dab_used + dabs.len()).next_power_of_two().max(256);
            self.dab_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-wet-mix-dabs"),
                size: (new_cap * std::mem::size_of::<GpuLiveDab>()) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.dab_cap = new_cap;
            self.dab_used = 0;
            rebuild_common = true;
        }
        if self.step_used + total_steps > self.step_cap {
            let new_cap = (self.step_used + total_steps).next_power_of_two().max(256);
            self.step_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-wet-mix-steps"),
                size: (new_cap * self.pipelines.step_stride) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.step_cap = new_cap;
            self.step_used = 0;
            rebuild_common = true;
        }
        if rebuild_common {
            self.rebuild_common_bg();
        }

        let dab_base = self.dab_used;
        let gpu_dabs: Vec<GpuLiveDab> = dabs.iter().map(GpuLiveDab::from_wet_mix_dab).collect();
        self.write_or_stage(
            stage_on_encoder.then_some(&mut *encoder),
            &self.dab_buf,
            (dab_base * std::mem::size_of::<GpuLiveDab>()) as u64,
            bytemuck::cast_slice(&gpu_dabs),
        );
        self.dab_used += dabs.len();

        let step_base = self.step_used;
        let mut step_bytes = vec![0u8; dabs.len() * self.pipelines.step_stride];
        let mut stamp_dispatches = Vec::with_capacity(dabs.len());
        let mut touched_coords: HashSet<TileCoord> = HashSet::new();
        let grid_max_x = (self.grid_w * TILE_SIZE) as i32 - 1;
        let grid_max_y = (self.grid_h * TILE_SIZE) as i32 - 1;

        for (i, dab) in dabs.iter().enumerate() {
            let sample_r = (dab.radius * 0.75).max(1.0);
            let smin_x = (dab.x - sample_r).floor() as i32;
            let smax_x = (dab.x + sample_r).ceil() as i32;
            let smin_y = (dab.y - sample_r).floor() as i32;
            let smax_y = (dab.y + sample_r).ceil() as i32;
            let sw = (smax_x - smin_x + 1).max(1) as u32;
            let sh = (smax_y - smin_y + 1).max(1) as u32;

            let pad_r = dab.radius.max(0.5);
            let rot_pad = if self.params.has_tip != 0 && dab.rotation.abs() > 1e-4 {
                (pad_r * 1.45).ceil() as i32 + 1
            } else {
                pad_r.ceil() as i32 + 1
            };
            let sx0 = (dab.x.floor() as i32 - rot_pad).clamp(0, grid_max_x);
            let sx1 = (dab.x.ceil() as i32 + rot_pad).clamp(0, grid_max_x);
            let sy0 = (dab.y.floor() as i32 - rot_pad).clamp(0, grid_max_y);
            let sy1 = (dab.y.ceil() as i32 + rot_pad).clamp(0, grid_max_y);

            let wg_x = if sx1 >= sx0 && dab.radius > 0.0 {
                ((sx1 - sx0 + 1) as u32).div_ceil(16)
            } else {
                0
            };
            let wg_y = if sy1 >= sy0 && dab.radius > 0.0 {
                ((sy1 - sy0 + 1) as u32).div_ceil(16)
            } else {
                0
            };
            stamp_dispatches.push((wg_x, wg_y));

            let u = WetMixStepUniform {
                dab_index: (dab_base + i) as u32,
                sample_min_x: smin_x,
                sample_min_y: smin_y,
                sample_w: sw,
                sample_h: sh,
                stamp_x0: sx0,
                stamp_y0: sy0,
                stamp_x1: sx1,
                stamp_y1: sy1,
                blit_count: 0,
                blit_base: 0,
                watercolor_fringe: 0.0,
                watercolor_fringe_radius: 0.0,
                _pad0: 0,
                _pad1: 0,
                _pad2: 0,
            };
            let off = i * self.pipelines.step_stride;
            step_bytes[off..off + std::mem::size_of::<WetMixStepUniform>()]
                .copy_from_slice(bytemuck::bytes_of(&u));

            let (min_tx, max_tx, min_ty, max_ty) = self.damage_tile_range_for_dab(dab);
            for ty in min_ty.max(0)..=max_ty.min(self.grid_h as i32 - 1) {
                for tx in min_tx.max(0)..=max_tx.min(self.grid_w as i32 - 1) {
                    let coord = TileCoord { x: tx, y: ty };
                    if self.slot_map.contains_key(&coord) {
                        touched_coords.insert(coord);
                    }
                }
            }
        }

        self.write_or_stage(
            stage_on_encoder.then_some(&mut *encoder),
            &self.step_buf,
            (step_base * self.pipelines.step_stride) as u64,
            &step_bytes,
        );
        self.step_used += dabs.len();

        // Each dispatch has its own wgpu usage scope. Keep sample → stamp → sample
        // ordered while sharing a single compute pass across the entire batch.
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("saier-wet-mix-dabs"),
                timestamp_writes: None,
            });
            for (i, &(wg_x, wg_y)) in stamp_dispatches.iter().enumerate() {
                let dyn_offset = ((step_base + i) * self.pipelines.step_stride) as u32;
                pass.set_pipeline(&self.pipelines.sample_pipeline);
                pass.set_bind_group(0, &self.bg_common, &[dyn_offset]);
                pass.set_bind_group(1, &self.bg_sample, &[]);
                pass.dispatch_workgroups(1, 1, 1);
                if wg_x > 0 && wg_y > 0 {
                    pass.set_pipeline(&self.pipelines.stamp_pipeline);
                    pass.set_bind_group(0, &self.bg_common, &[dyn_offset]);
                    pass.set_bind_group(1, &self.bg_stamp, &[]);
                    pass.dispatch_workgroups(wg_x, wg_y, 1);
                }
            }
        }

        let mut dirty_rects = Vec::with_capacity(touched_coords.len());
        let mut blit_entries = Vec::with_capacity(touched_coords.len());
        let mut sorted_coords: Vec<TileCoord> = touched_coords.into_iter().collect();
        sorted_coords.sort_unstable_by_key(|c| (c.y, c.x));
        let mut max_extent = [0u32; 2];
        for coord in sorted_coords {
            let ox = (coord.x as u32) * TILE_SIZE;
            let oy = (coord.y as u32) * TILE_SIZE;
            let vw = (self.canvas_w.saturating_sub(ox)).min(TILE_SIZE);
            let vh = (self.canvas_h.saturating_sub(oy)).min(TILE_SIZE);
            if vw > 0 && vh > 0 {
                let rect = self
                    .preview_damage
                    .get(&coord)
                    .or_else(|| self.stroke_damage.get(&coord))
                    .copied()
                    .unwrap_or(RectU32::new(ox, oy, vw, vh));
                dirty_rects.push([rect.x, rect.y, rect.width, rect.height]);
                if let Some(&slot) = self.slot_map.get(&coord) {
                    // The fourth word holds the local offset and inclusive extents.
                    const _: () = assert!(TILE_SIZE == 256);
                    let bounds = u32::from_le_bytes([
                        (rect.x - ox) as u8,
                        (rect.y - oy) as u8,
                        (rect.width - 1) as u8,
                        (rect.height - 1) as u8,
                    ]);
                    max_extent[0] = max_extent[0].max(rect.width);
                    max_extent[1] = max_extent[1].max(rect.height);
                    blit_entries.push([coord.x as u32, coord.y as u32, slot, bounds]);
                }
            }
        }

        if let Some(target_view) = committed_storage_view {
            if !blit_entries.is_empty() {
                if self.blit_list_used + blit_entries.len() > self.blit_list_cap {
                    let new_cap = (self.blit_list_used + blit_entries.len())
                        .next_power_of_two()
                        .max(512);
                    self.blit_list_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("saier-wet-mix-blit-list"),
                        size: (new_cap * 16) as u64,
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    });
                    self.blit_list_cap = new_cap;
                    self.blit_list_used = 0;
                }
                let blit_base = self.blit_list_used;
                self.write_or_stage(
                    stage_on_encoder.then_some(&mut *encoder),
                    &self.blit_list_buf,
                    (blit_base * 16) as u64,
                    bytemuck::cast_slice(&blit_entries),
                );
                self.blit_list_used += blit_entries.len();

                let blit_step_idx = self.step_used;
                self.step_used += 1;
                let blit_uniform = WetMixStepUniform {
                    dab_index: 0,
                    sample_min_x: 0,
                    sample_min_y: 0,
                    sample_w: 0,
                    sample_h: 0,
                    stamp_x0: 0,
                    stamp_y0: 0,
                    stamp_x1: 0,
                    stamp_y1: 0,
                    blit_count: blit_entries.len() as u32,
                    blit_base: blit_base as u32,
                    watercolor_fringe: self.watercolor_fringe,
                    watercolor_fringe_radius: clamp_watercolor_fringe_radius(
                        self.watercolor_fringe_radius,
                    ),
                    _pad0: 0,
                    _pad1: 0,
                    _pad2: 0,
                };
                self.write_or_stage(
                    stage_on_encoder.then_some(&mut *encoder),
                    &self.step_buf,
                    (blit_step_idx * self.pipelines.step_stride) as u64,
                    bytemuck::bytes_of(&blit_uniform),
                );
                let bg_blit = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("saier-wet-mix-blit-bg"),
                    layout: &self.pipelines.bgl_blit,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: self.blit_list_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: self.working_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 6,
                            resource: self.below_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 7,
                            resource: wgpu::BindingResource::TextureView(target_view),
                        },
                    ],
                });
                let dyn_offset = (blit_step_idx * self.pipelines.step_stride) as u32;
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("saier-wet-mix-blit-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.pipelines.blit_pipeline);
                pass.set_bind_group(0, &self.bg_common, &[dyn_offset]);
                pass.set_bind_group(1, &bg_blit, &[]);
                pass.dispatch_workgroups(
                    max_extent[0].div_ceil(16),
                    max_extent[1].div_ceil(16),
                    blit_entries.len() as u32,
                );
            }
        }

        dirty_rects
    }

    /// Submits `dabs` immediately on the GPU queue via mapped staging copies (zero `queue.write_*`).
    pub fn submit_dabs(&mut self, dabs: &[BrushDab]) {
        if dabs.is_empty() {
            return;
        }
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-wet-mix-submit-dabs"),
            });
        let _ = self.record_dabs_internal(&mut encoder, None, dabs, true);
        self.queue.submit(Some(encoder.finish()));
    }

    /// Stages any un-uploaded `pending_tiles`, executes trailing `dabs`, and reads back all
    /// modified tiles + final [`SmudgeState`] in a single standalone submission with zero `queue.write_*`.
    pub fn finish_with_tail_readback(
        self,
        pending_tiles: Vec<PendingWetMixTile>,
        tail_dabs: &[BrushDab],
    ) -> Result<(Vec<(TileCoord, TileBuffer)>, SmudgeState), GpuError> {
        self.finish_readback(pending_tiles, tail_dabs, None, |_| None)
    }

    /// Read back only the rows of writable tiles touched by a tracked stroke.
    /// Pass the result of [`Self::take_stroke_damage`] after tracking preview and tail dabs.
    /// `original` supplies an owned copy of the pen-down tile (empty for a new tile).
    /// A missing baseline aborts the stroke rather than losing untouched pixels.
    pub fn finish_tracked_with_tail_readback(
        self,
        pending_tiles: Vec<PendingWetMixTile>,
        tail_dabs: &[BrushDab],
        damage: &HashMap<TileCoord, RectU32>,
        original: impl Fn(TileCoord) -> Option<TileBuffer>,
    ) -> Result<(Vec<(TileCoord, TileBuffer)>, SmudgeState), GpuError> {
        self.finish_readback(pending_tiles, tail_dabs, Some(damage), original)
    }

    fn readback_buffer(&self, size: u64) -> wgpu::Buffer {
        let cached = if size <= MAX_CACHED_READBACK_BYTES {
            self.pipelines
                .readback_cache
                .try_lock()
                .ok()
                .and_then(|mut cache| cache.take())
        } else {
            None
        };
        cached
            .filter(|buffer| buffer.size() >= size)
            .unwrap_or_else(|| {
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("saier-wet-mix-readback"),
                    size,
                    usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            })
    }

    fn finish_readback(
        mut self,
        pending_tiles: Vec<PendingWetMixTile>,
        tail_dabs: &[BrushDab],
        damage: Option<&HashMap<TileCoord, RectU32>>,
        original: impl Fn(TileCoord) -> Option<TileBuffer>,
    ) -> Result<(Vec<(TileCoord, TileBuffer)>, SmudgeState), GpuError> {
        if self.capacity_exceeded {
            return Err(GpuError::BufferMap(format!(
                "GPU wet-mix tile capacity ({}) exceeded",
                self.max_slots
            )));
        }

        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-wet-mix-finish-readback"),
            });

        for pt in pending_tiles {
            let _ = self.ensure_tile_uploaded_with_encoder(
                Some(&mut enc),
                pt.coord,
                pt.active_tile.as_deref(),
                pt.sample_tile.as_ref(),
                pt.below_rgba8.as_deref(),
            );
        }

        if !tail_dabs.is_empty() {
            let _ = self.record_dabs_internal(&mut enc, None, tail_dabs, true);
        }

        if self.capacity_exceeded {
            drop(enc);
            return Err(GpuError::BufferMap(format!(
                "GPU wet-mix tile capacity ({}) exceeded",
                self.max_slots
            )));
        }

        let bands = readback_bands(&self.slot_coords, self.canvas_h, damage)?;
        let tile_count = self.slot_coords.len();
        let tiles_bytes = (tile_count * WORKING_TILE_BYTES) as u64;
        let pixel_bytes = bands.iter().map(ReadbackBand::byte_len).sum::<u64>();
        let size = STATE_BYTES + pixel_bytes;
        let readback = self.readback_buffer(size);
        enc.copy_buffer_to_buffer(&self.wet_state_buf, 0, &readback, 0, STATE_BYTES);
        if pixel_bytes == tiles_bytes && tiles_bytes > 0 {
            enc.copy_buffer_to_buffer(&self.working_buf, 0, &readback, STATE_BYTES, tiles_bytes);
        } else {
            let mut offset = STATE_BYTES;
            for band in &bands {
                enc.copy_buffer_to_buffer(
                    &self.working_buf,
                    band.source_offset,
                    &readback,
                    offset,
                    band.byte_len(),
                );
                offset += band.byte_len();
            }
        }
        let recycle = self.cap_slots <= INITIAL_WET_MIX_SLOTS && tile_count > 0;
        if recycle {
            // Clear the occupied prefix only after copying the finished paint.
            enc.clear_buffer(&self.working_buf, 0, Some(tiles_bytes));
            enc.clear_buffer(
                &self.below_buf,
                0,
                Some((tile_count * BELOW_TILE_BYTES) as u64),
            );
        }

        // State and pixels share one map. Wait for this stroke, even if another
        // consumer submits more work to the device while the callback is pending.
        let (tx, rx) = std::sync::mpsc::channel();
        enc.map_buffer_on_submit(&readback, wgpu::MapMode::Read, ..size, move |result| {
            let _ = tx.send(result);
        });
        let submission = self.queue.submit(Some(enc.finish()));
        // Restore untouched rows while the GPU is running the final stamps.
        let originals: Vec<_> = bands
            .iter()
            .map(|band| {
                if band.pixels.len() == TILE_PIXELS {
                    None
                } else {
                    original(band.coord)
                }
            })
            .collect();
        self.device
            .poll(wgpu::PollType::Wait {
                submission_index: submission,
                timeout: None,
            })
            .map_err(|e| GpuError::BufferMap(e.to_string()))?;
        rx.recv()
            .map_err(|e| GpuError::BufferMap(e.to_string()))?
            .map_err(|e| GpuError::BufferMap(e.to_string()))?;
        let mapped = readback
            .slice(..size)
            .get_mapped_range()
            .map_err(|e| GpuError::BufferMap(e.to_string()))?;
        let (state, pixels) = mapped.split_at(STATE_BYTES as usize);
        let gpu_state: &WetMixStateGpu = bytemuck::from_bytes(state);
        let final_state = SmudgeState {
            bucket_rgba: gpu_state.bucket_rgba,
            initialized: gpu_state.initialized != 0,
        };
        let mut remaining: &[[u16; 4]] = bytemuck::cast_slice(pixels);
        let out_tiles = bands
            .into_iter()
            .zip(originals)
            .map(|(band, seed)| {
                let (rows, rest) = remaining.split_at(band.pixels.len());
                remaining = rest;
                let tile = if rows.len() == TILE_PIXELS {
                    TileBuffer::from_raw_pixels(rows.to_vec()).expect("tile pixel count")
                } else {
                    let mut tile = seed.ok_or_else(|| {
                        GpuError::BufferMap(format!(
                            "missing original wet-mix tile {:?}",
                            band.coord
                        ))
                    })?;
                    tile.as_pixels_mut()[band.pixels].copy_from_slice(rows);
                    tile
                };
                Ok((band.coord, tile))
            })
            .collect::<Result<Vec<_>, GpuError>>();
        drop(mapped);
        readback.unmap();

        if size <= MAX_CACHED_READBACK_BYTES {
            if let Ok(mut cache) = self.pipelines.readback_cache.try_lock() {
                *cache = Some(readback);
            }
        }
        if recycle {
            if let Ok(mut cache) = self.pipelines.tile_cache.try_lock() {
                *cache = Some((self.working_buf, self.below_buf));
            }
        }
        Ok((out_tiles?, final_state))
    }

    /// Performs a single batched pen-up readback of all GPU working tiles and the final [`SmudgeState`].
    pub fn finish_and_readback(
        self,
    ) -> Result<(Vec<(TileCoord, TileBuffer)>, SmudgeState), GpuError> {
        self.finish_with_tail_readback(Vec::new(), &[])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wet_mix_readback_copies_only_dirty_rows_across_tile_boundaries() {
        // A 64x64 dirty rectangle centered on the four-tile intersection.
        let mut coords = Vec::new();
        let mut damage = HashMap::new();
        for y in 0..2 {
            for x in 0..2 {
                let coord = TileCoord { x, y };
                coords.push(coord);
                damage.insert(
                    coord,
                    RectU32::new(224 + x as u32 * 32, 224 + y as u32 * 32, 32, 32),
                );
            }
        }
        let bands = readback_bands(&coords, 512, Some(&damage)).unwrap();
        assert_eq!(bands.len(), 4);
        assert_eq!(
            bands.iter().map(ReadbackBand::byte_len).sum::<u64>(),
            256 * 1024
        );
        assert_eq!(bands[0].source_offset, (224 * 256 * PIXEL_BYTES) as u64);
        assert_eq!(bands[2].source_offset, (2 * WORKING_TILE_BYTES) as u64);
        assert!(readback_bands(&coords[..3], 512, Some(&damage)).is_err());
    }
}
