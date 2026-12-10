use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use saier_brush::{touched_tile_range_for_disk, LiquifyMode, LiquifyParams};
use saier_scene::{srgb_to_linear_f32, BlendMode, RectU32, TileBuffer, TileCoord, TILE_SIZE};

use crate::engine::GpuError;
use crate::tile_atlas::PAGE_TABLE_UNMAPPED;

/// Maximum buffer dimension (width or height) for GPU ROI filter preview.
pub const MAX_FILTER_PREVIEW_DIM: u32 = 2048;

const INITIAL_LIQUIFY_SLOTS: u32 = 32;
const MAX_LIQUIFY_SLOTS: u32 = 512;
const TILE_PIXELS: usize = (TILE_SIZE as usize) * (TILE_SIZE as usize);
const WORKING_TILE_BYTES: usize = TILE_PIXELS * 8;
const RGBA8_TILE_BYTES: usize = TILE_PIXELS * 4;
const SEL_TILE_BYTES: usize = TILE_PIXELS;

/// Returns the WGSL GPU blend-mode identifier if `mode` is supported by M6-03 preview shaders.
#[must_use]
pub const fn gpu_blend_mode_id(mode: BlendMode) -> Option<u32> {
    match mode {
        BlendMode::Normal => Some(0),
        BlendMode::Multiply => Some(1),
        BlendMode::Screen => Some(2),
        BlendMode::Overlay => Some(3),
        BlendMode::AddGlow => Some(4),
        BlendMode::Darken => Some(5),
        BlendMode::Lighten => Some(6),
        BlendMode::ColorDodge => Some(7),
        BlendMode::ColorBurn => Some(8),
        BlendMode::LinearBurn => Some(9),
        BlendMode::SoftLight => Some(10),
        BlendMode::HardLight => Some(11),
        BlendMode::Shade => Some(12),
        BlendMode::Shine => Some(13),
        BlendMode::ShadeShine => Some(14),
        _ => None,
    }
}

/// Filter operation variants supported by GPU compute preview.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
#[repr(u32)]
pub enum GpuFilterKind {
    HueSaturation = 0,
    BrightnessContrast = 1,
    Levels = 2,
    InvertColors = 3,
    ToneCurves = 4,
    GaussianBlur = 5,
    DropShadow = 6,
    OutlineStroke = 7,
    FilmGrain = 8,
    ChromaticAberration = 9,
    HalftoneDots = 10,
}

/// Parameters describing one live GPU filter preview pass.
#[derive(Clone, Debug, PartialEq)]
pub struct GpuFilterSpec {
    pub kind: GpuFilterKind,
    pub p0: [f32; 4],
    pub p1: [f32; 4],
    pub color_srgb: [f32; 4],
    pub tone_luts: Option<Vec<f32>>,
}

impl GpuFilterSpec {
    #[must_use]
    pub fn hue_saturation(hue_deg: f32, sat_delta: f32, light_delta: f32) -> Self {
        Self {
            kind: GpuFilterKind::HueSaturation,
            p0: [hue_deg, sat_delta, light_delta, 0.0],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn brightness_contrast(brightness: f32, contrast: f32) -> Self {
        Self {
            kind: GpuFilterKind::BrightnessContrast,
            p0: [brightness, contrast, 0.0, 0.0],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn levels(black: f32, gamma: f32, white: f32) -> Self {
        Self {
            kind: GpuFilterKind::Levels,
            p0: [black, gamma, white, 0.0],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn invert_colors() -> Self {
        Self {
            kind: GpuFilterKind::InvertColors,
            p0: [0.0; 4],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn tone_curves(luts_4x256: Vec<f32>) -> Self {
        Self {
            kind: GpuFilterKind::ToneCurves,
            p0: [0.0; 4],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: Some(luts_4x256),
        }
    }

    #[must_use]
    pub fn gaussian_blur(radius_px: f32) -> Self {
        Self {
            kind: GpuFilterKind::GaussianBlur,
            p0: [radius_px, 0.0, 0.0, 0.0],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn outline_stroke(width_px: f32, color_srgb: [f32; 4]) -> Self {
        Self {
            kind: GpuFilterKind::OutlineStroke,
            p0: [width_px, 0.0, 0.0, 0.0],
            p1: [0.0; 4],
            color_srgb,
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn drop_shadow(
        offset_x: f32,
        offset_y: f32,
        blur_radius: f32,
        color_srgb: [f32; 4],
    ) -> Self {
        Self {
            kind: GpuFilterKind::DropShadow,
            p0: [offset_x, offset_y, blur_radius, 0.0],
            p1: [0.0; 4],
            color_srgb,
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn film_grain(amount: f32, monochrome: bool, seed: u32) -> Self {
        Self {
            kind: GpuFilterKind::FilmGrain,
            p0: [
                amount,
                f32::from(u8::from(monochrome)),
                f32::from_bits(seed),
                0.0,
            ],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn chromatic_aberration(shift_px: f32, radial: bool) -> Self {
        Self {
            kind: GpuFilterKind::ChromaticAberration,
            p0: [shift_px, f32::from(u8::from(radial)), 0.0, 0.0],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }

    #[must_use]
    pub fn halftone_dots(cell_size: f32, contrast: f32, angle_deg: f32) -> Self {
        Self {
            kind: GpuFilterKind::HalftoneDots,
            p0: [cell_size, contrast, angle_deg, 0.0],
            p1: [0.0; 4],
            color_srgb: [0.0; 4],
            tone_luts: None,
        }
    }
}

/// Queued GPU Liquify stroke step.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct GpuLiquifyDab {
    pub center: [f32; 2],
    pub delta: [f32; 2],
    pub params: LiquifyParams,
}

/// Tile data staged for lazy upload into a [`GpuLiquifySession`].
#[derive(Clone, Debug)]
pub struct PendingLiquifyTile {
    pub coord: TileCoord,
    pub active_tile: Option<TileBuffer>,
    pub below_rgba8: Option<Vec<u8>>,
    pub above_rgba8: Option<Vec<u8>>,
    pub selection_tile: Option<Vec<u8>>,
}

/// Uniform payload for [`GpuTransformPreviewSession`].
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuTransformUniformData {
    pub mode: u32,
    pub mesh_cols: u32,
    pub mesh_rows: u32,
    pub _pad0: u32,
    pub orig_bounds: [u32; 4],
    pub canvas_size: [u32; 2],
    pub overlay_size: [u32; 2],
    pub dirty_rect: [u32; 4],
    pub center: [f32; 2],
    pub scale: [f32; 2],
    pub rot_sin_cos: [f32; 2],
    pub _pad1: [f32; 2],
    pub inv_h0: [f32; 4],
    pub inv_h1: [f32; 4],
    pub inv_h2: [f32; 4],
    pub has_inv_h: u32,
    pub _pad2a: u32,
    pub _pad2b: u32,
    pub _pad2c: u32,
    pub mesh_points: [[f32; 4]; 64],
    pub mesh_inv_h: [[f32; 4]; 147],
}

const _: () = assert!(std::mem::size_of::<GpuTransformUniformData>() == 3536);

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct FilterParamsGpu {
    kind: u32,
    buf_w: u32,
    buf_h: u32,
    has_selection: u32,
    roi_origin: [f32; 2],
    roi_size: [f32; 2],
    canvas_size: [f32; 2],
    out_size: [f32; 2],
    scale_x: f32,
    has_above: u32,
    blend_mode: u32,
    layer_opacity: f32,
    atlas_grid: [u32; 2],
    atlas_slot_count: u32,
    scale_y: f32,
    p0: [f32; 4],
    p1: [f32; 4],
    color_linear: [f32; 4],
}

const _: () = assert!(std::mem::size_of::<FilterParamsGpu>() == 128);

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct LiquifyParamsGpu {
    canvas_size: [u32; 2],
    grid_size: [u32; 2],
    overview_size: [u32; 2],
    has_selection: u32,
    lock_alpha: u32,
    has_above: u32,
    blend_mode: u32,
    layer_opacity: f32,
    atlas_slot_count: u32,
    dab_count: u32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

const _: () = assert!(std::mem::size_of::<LiquifyParamsGpu>() == 64);

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct LiquifyStepUniformGpu {
    center: [f32; 2],
    delta: [f32; 2],
    mode: u32,
    radius: f32,
    strength: f32,
    blit_count: u32,
    win_origin: [i32; 2],
    win_size: [u32; 2],
}

const _: () = assert!(std::mem::size_of::<LiquifyStepUniformGpu>() == 48);

/// Compiled WGSL compute pipelines for M6-03 live filter, liquify, and transform previews.
pub(crate) struct GpuPreviewPipelines {
    // Filter pipelines
    filter_bgl_common: wgpu::BindGroupLayout,
    filter_bgl_ops: wgpu::BindGroupLayout,
    filter_bgl_blit_2d: wgpu::BindGroupLayout,
    filter_bgl_blit_atlas: wgpu::BindGroupLayout,
    filter_point_pipeline: wgpu::ComputePipeline,
    filter_blur_h_pipeline: wgpu::ComputePipeline,
    filter_blur_v_pipeline: wgpu::ComputePipeline,
    filter_shadow_shift_h_pipeline: wgpu::ComputePipeline,
    filter_shadow_v_comp_pipeline: wgpu::ComputePipeline,
    filter_blit_2d_pipeline: wgpu::ComputePipeline,
    filter_blit_atlas_pipeline: wgpu::ComputePipeline,
    // Liquify pipelines
    liq_bgl_common: wgpu::BindGroupLayout,
    liq_bgl_work: wgpu::BindGroupLayout,
    liq_bgl_blit_2d: wgpu::BindGroupLayout,
    liq_bgl_blit_atlas: wgpu::BindGroupLayout,
    liq_dab_pipeline: wgpu::ComputePipeline,
    liq_copy_back_pipeline: wgpu::ComputePipeline,
    liq_blit_2d_pipeline: wgpu::ComputePipeline,
    liq_blit_atlas_pipeline: wgpu::ComputePipeline,
    liq_step_stride: usize,
    // Transform preview pipeline
    xfm_bgl: wgpu::BindGroupLayout,
    xfm_pipeline: wgpu::ComputePipeline,
}

fn bgl_uniform(binding: u32, dynamic: bool, min_size: Option<u64>) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: dynamic,
            min_binding_size: min_size.and_then(std::num::NonZeroU64::new),
        },
        count: None,
    }
}

fn bgl_storage(binding: u32, read_only: bool) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn bgl_storage_tex_2d(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba8Unorm,
            view_dimension: wgpu::TextureViewDimension::D2,
        },
        count: None,
    }
}

fn bgl_storage_tex_2d_array(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::StorageTexture {
            access: wgpu::StorageTextureAccess::WriteOnly,
            format: wgpu::TextureFormat::Rgba8Unorm,
            view_dimension: wgpu::TextureViewDimension::D2Array,
        },
        count: None,
    }
}

fn create_compute_pipeline(
    device: &wgpu::Device,
    label: &str,
    layouts: &[Option<&wgpu::BindGroupLayout>],
    module: &wgpu::ShaderModule,
    entry_point: &str,
) -> wgpu::ComputePipeline {
    let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
        label: Some(label),
        layout: Some(&layout),
        module,
        entry_point: Some(entry_point),
        compilation_options: Default::default(),
        cache: None,
    })
}

impl GpuPreviewPipelines {
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let filter_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-filter-preview-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/filter_preview.wgsl"),
                )
                .into(),
            ),
        });
        let liq_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-liquify-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/liquify.wgsl"),
                )
                .into(),
            ),
        });
        let xfm_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-transform-preview-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/transform_preview.wgsl"),
                )
                .into(),
            ),
        });

        let filter_bgl_common = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-filter-common-bgl"),
            entries: &[bgl_uniform(0, false, None), bgl_storage(1, true)],
        });
        let filter_bgl_ops = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-filter-ops-bgl"),
            entries: &[
                bgl_storage(0, true),
                bgl_storage(1, true),
                bgl_storage(2, false),
                bgl_storage(3, false),
            ],
        });
        let filter_bgl_blit_2d =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("saier-filter-blit2d-bgl"),
                entries: &[
                    bgl_storage(0, true),
                    bgl_storage(1, true),
                    bgl_storage(2, true),
                    bgl_storage_tex_2d(3),
                ],
            });
        let filter_bgl_blit_atlas =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("saier-filter-blitatlas-bgl"),
                entries: &[
                    bgl_storage(0, true),
                    bgl_storage(1, true),
                    bgl_storage(2, true),
                    bgl_storage(3, true),
                    bgl_storage_tex_2d_array(4),
                ],
            });

        let filter_point_pipeline = create_compute_pipeline(
            device,
            "saier-filter-point",
            &[Some(&filter_bgl_common), Some(&filter_bgl_ops)],
            &filter_shader,
            "cs_filter_point",
        );
        let filter_blur_h_pipeline = create_compute_pipeline(
            device,
            "saier-filter-blur-h",
            &[Some(&filter_bgl_common), Some(&filter_bgl_ops)],
            &filter_shader,
            "cs_blur_horiz",
        );
        let filter_blur_v_pipeline = create_compute_pipeline(
            device,
            "saier-filter-blur-v",
            &[Some(&filter_bgl_common), Some(&filter_bgl_ops)],
            &filter_shader,
            "cs_blur_vert",
        );
        let filter_shadow_shift_h_pipeline = create_compute_pipeline(
            device,
            "saier-filter-shadow-shift-h",
            &[Some(&filter_bgl_common), Some(&filter_bgl_ops)],
            &filter_shader,
            "cs_shadow_shift_horiz",
        );
        let filter_shadow_v_comp_pipeline = create_compute_pipeline(
            device,
            "saier-filter-shadow-v-comp",
            &[Some(&filter_bgl_common), Some(&filter_bgl_ops)],
            &filter_shader,
            "cs_shadow_vert_composite",
        );
        let filter_blit_2d_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("saier-filter-blit-2d"),
                bind_group_layouts: &[Some(&filter_bgl_common), None, Some(&filter_bgl_blit_2d)],
                immediate_size: 0,
            });
        let filter_blit_2d_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-filter-blit-2d"),
                layout: Some(&filter_blit_2d_layout),
                module: &filter_shader,
                entry_point: Some("cs_blit_preview_to_2d"),
                compilation_options: Default::default(),
                cache: None,
            });
        let filter_blit_atlas_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("saier-filter-blit-atlas"),
                bind_group_layouts: &[
                    Some(&filter_bgl_common),
                    None,
                    None,
                    Some(&filter_bgl_blit_atlas),
                ],
                immediate_size: 0,
            });
        let filter_blit_atlas_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-filter-blit-atlas"),
                layout: Some(&filter_blit_atlas_layout),
                module: &filter_shader,
                entry_point: Some("cs_blit_preview_to_atlas"),
                compilation_options: Default::default(),
                cache: None,
            });

        let step_align = device.limits().min_uniform_buffer_offset_alignment.max(1) as usize;
        let liq_step_size = std::mem::size_of::<LiquifyStepUniformGpu>();
        let liq_step_stride = liq_step_size.div_ceil(step_align) * step_align;

        let liq_bgl_common = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-liq-common-bgl"),
            entries: &[
                bgl_uniform(0, false, None),
                bgl_uniform(1, true, Some(liq_step_size as u64)),
                bgl_storage(2, true),
                bgl_storage(3, true),
            ],
        });
        let liq_bgl_work = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-liq-work-bgl"),
            entries: &[bgl_storage(0, false), bgl_storage(1, false)],
        });
        let liq_bgl_blit_2d = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-liq-blit2d-bgl"),
            entries: &[
                bgl_storage(0, true),
                bgl_storage(1, true),
                bgl_storage(2, true),
                bgl_storage(3, true),
                bgl_storage_tex_2d(4),
            ],
        });
        let liq_bgl_blit_atlas =
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some("saier-liq-blitatlas-bgl"),
                entries: &[
                    bgl_storage(0, true),
                    bgl_storage(1, true),
                    bgl_storage(2, true),
                    bgl_storage(3, true),
                    bgl_storage(4, true),
                    bgl_storage_tex_2d_array(5),
                ],
            });

        let liq_dab_pipeline = create_compute_pipeline(
            device,
            "saier-liq-dab",
            &[Some(&liq_bgl_common), Some(&liq_bgl_work)],
            &liq_shader,
            "cs_liquify_dab",
        );
        let liq_copy_back_pipeline = create_compute_pipeline(
            device,
            "saier-liq-copy-back",
            &[Some(&liq_bgl_common), Some(&liq_bgl_work)],
            &liq_shader,
            "cs_liquify_copy_back",
        );
        let liq_blit_2d_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-liq-blit-2d"),
            bind_group_layouts: &[Some(&liq_bgl_common), None, Some(&liq_bgl_blit_2d)],
            immediate_size: 0,
        });
        let liq_blit_2d_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-liq-blit-2d"),
                layout: Some(&liq_blit_2d_layout),
                module: &liq_shader,
                entry_point: Some("cs_liquify_blit_2d"),
                compilation_options: Default::default(),
                cache: None,
            });
        let liq_blit_atlas_layout =
            device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("saier-liq-blit-atlas"),
                bind_group_layouts: &[Some(&liq_bgl_common), None, None, Some(&liq_bgl_blit_atlas)],
                immediate_size: 0,
            });
        let liq_blit_atlas_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-liq-blit-atlas"),
                layout: Some(&liq_blit_atlas_layout),
                module: &liq_shader,
                entry_point: Some("cs_liquify_blit_atlas"),
                compilation_options: Default::default(),
                cache: None,
            });

        let xfm_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-xfm-bgl"),
            entries: &[
                bgl_uniform(0, false, None),
                bgl_storage(1, true),
                bgl_storage_tex_2d(2),
            ],
        });
        let xfm_pipeline = create_compute_pipeline(
            device,
            "saier-xfm-preview",
            &[Some(&xfm_bgl)],
            &xfm_shader,
            "cs_transform_preview",
        );

        Self {
            filter_bgl_common,
            filter_bgl_ops,
            filter_bgl_blit_2d,
            filter_bgl_blit_atlas,
            filter_point_pipeline,
            filter_blur_h_pipeline,
            filter_blur_v_pipeline,
            filter_shadow_shift_h_pipeline,
            filter_shadow_v_comp_pipeline,
            filter_blit_2d_pipeline,
            filter_blit_atlas_pipeline,
            liq_bgl_common,
            liq_bgl_work,
            liq_bgl_blit_2d,
            liq_bgl_blit_atlas,
            liq_dab_pipeline,
            liq_copy_back_pipeline,
            liq_blit_2d_pipeline,
            liq_blit_atlas_pipeline,
            liq_step_stride,
            xfm_bgl,
            xfm_pipeline,
        }
    }
}

/// GPU session holding ROI source/below/above buffers for interactive filter preview.
pub struct GpuFilterPreviewSession {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipelines: Arc<GpuPreviewPipelines>,
    roi_doc: RectU32,
    buf_w: u32,
    buf_h: u32,
    canvas_w: u32,
    canvas_h: u32,
    scale_x: f32,
    scale_y: f32,
    has_selection: bool,
    has_above: bool,
    blend_mode_id: u32,
    layer_opacity: f32,
    params_buf: wgpu::Buffer,
    lut_buf: wgpu::Buffer,
    dst_buf: wgpu::Buffer,
    below_buf: wgpu::Buffer,
    above_buf: wgpu::Buffer,
    bg_common: wgpu::BindGroup,
    bg_ops: wgpu::BindGroup,
}

impl GpuFilterPreviewSession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        pipelines: Arc<GpuPreviewPipelines>,
        roi_doc: RectU32,
        buf_size: (u32, u32),
        canvas_size: (u32, u32),
        src_roi_linear_u16: &[u16],
        below_rgba8: &[u8],
        above_rgba8: Option<&[u8]>,
        selection_alpha: Option<&[u8]>,
        blend_mode_id: u32,
        layer_opacity: f32,
    ) -> Self {
        let buf_w = buf_size.0.max(1);
        let buf_h = buf_size.1.max(1);
        let px_count = (buf_w as usize) * (buf_h as usize);
        let scale_x = (buf_w as f32) / (roi_doc.width.max(1) as f32);
        let scale_y = (buf_h as f32) / (roi_doc.height.max(1) as f32);

        let mut src_padded;
        let src_bytes: &[u8] = if src_roi_linear_u16.len() == px_count * 4 {
            bytemuck::cast_slice(src_roi_linear_u16)
        } else {
            src_padded = vec![0u16; px_count * 4];
            let copy_len = src_roi_linear_u16.len().min(src_padded.len());
            src_padded[..copy_len].copy_from_slice(&src_roi_linear_u16[..copy_len]);
            bytemuck::cast_slice(&src_padded)
        };

        let sel_words = px_count.div_ceil(4).max(1);
        let mut sel_u32 = vec![0u32; sel_words];
        if let Some(sel) = selection_alpha {
            let sel_u8: &mut [u8] = bytemuck::cast_slice_mut(&mut sel_u32);
            let copy_len = sel.len().min(sel_u8.len());
            sel_u8[..copy_len].copy_from_slice(&sel[..copy_len]);
        }

        let mut below_padded;
        let below_bytes: &[u8] = if below_rgba8.len() == px_count * 4 {
            below_rgba8
        } else {
            below_padded = vec![0u8; px_count * 4];
            let copy_len = below_rgba8.len().min(below_padded.len());
            below_padded[..copy_len].copy_from_slice(&below_rgba8[..copy_len]);
            &below_padded
        };

        let above_bytes_owned;
        let above_bytes: &[u8] = if let Some(above) = above_rgba8 {
            if above.len() == px_count * 4 {
                above
            } else {
                above_bytes_owned = {
                    let mut v = vec![0u8; px_count * 4];
                    let n = above.len().min(v.len());
                    v[..n].copy_from_slice(&above[..n]);
                    v
                };
                &above_bytes_owned
            }
        } else {
            &[0u8; 4]
        };

        let init_params = FilterParamsGpu {
            kind: 0,
            buf_w,
            buf_h,
            has_selection: u32::from(selection_alpha.is_some()),
            roi_origin: [roi_doc.x as f32, roi_doc.y as f32],
            roi_size: [roi_doc.width as f32, roi_doc.height as f32],
            canvas_size: [canvas_size.0 as f32, canvas_size.1 as f32],
            out_size: [canvas_size.0 as f32, canvas_size.1 as f32],
            scale_x,
            has_above: u32::from(above_rgba8.is_some()),
            blend_mode: blend_mode_id,
            layer_opacity,
            atlas_grid: [1, 1],
            atlas_slot_count: 1,
            scale_y,
            p0: [0.0; 4],
            p1: [0.0; 4],
            color_linear: [0.0; 4],
        };

        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-filter-params"),
            contents: bytemuck::bytes_of(&init_params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let lut_init = vec![0.0_f32; 1024];
        let lut_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-filter-lut"),
            contents: bytemuck::cast_slice(&lut_init),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        let src_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-filter-src"),
            contents: src_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let sel_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-filter-sel"),
            contents: bytemuck::cast_slice(&sel_u32),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let scratch_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-filter-scratch"),
            size: (px_count * 8) as u64,
            usage: wgpu::BufferUsages::STORAGE,
            mapped_at_creation: false,
        });
        let dst_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-filter-dst"),
            size: (px_count * 8) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let below_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-filter-below"),
            contents: below_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        let above_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-filter-above"),
            contents: above_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });

        let bg_common = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-filter-common-bg"),
            layout: &pipelines.filter_bgl_common,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: lut_buf.as_entire_binding(),
                },
            ],
        });
        let bg_ops = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-filter-ops-bg"),
            layout: &pipelines.filter_bgl_ops,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: src_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: sel_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: scratch_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: dst_buf.as_entire_binding(),
                },
            ],
        });

        Self {
            device,
            queue,
            pipelines,
            roi_doc,
            buf_w,
            buf_h,
            canvas_w: canvas_size.0,
            canvas_h: canvas_size.1,
            scale_x,
            scale_y,
            has_selection: selection_alpha.is_some(),
            has_above: above_rgba8.is_some(),
            blend_mode_id,
            layer_opacity,
            params_buf,
            lut_buf,
            dst_buf,
            below_buf,
            above_buf,
            bg_common,
            bg_ops,
        }
    }

    #[must_use]
    pub const fn roi_doc(&self) -> RectU32 {
        self.roi_doc
    }

    fn build_params(
        &self,
        spec: &GpuFilterSpec,
        out_size: (u32, u32),
        atlas_grid: [u32; 2],
        atlas_slots: u32,
    ) -> FilterParamsGpu {
        let color_linear = [
            srgb_to_linear_f32(spec.color_srgb[0]),
            srgb_to_linear_f32(spec.color_srgb[1]),
            srgb_to_linear_f32(spec.color_srgb[2]),
            spec.color_srgb[3].clamp(0.0, 1.0),
        ];
        FilterParamsGpu {
            kind: spec.kind as u32,
            buf_w: self.buf_w,
            buf_h: self.buf_h,
            has_selection: u32::from(self.has_selection),
            roi_origin: [self.roi_doc.x as f32, self.roi_doc.y as f32],
            roi_size: [self.roi_doc.width as f32, self.roi_doc.height as f32],
            canvas_size: [self.canvas_w as f32, self.canvas_h as f32],
            out_size: [out_size.0 as f32, out_size.1 as f32],
            scale_x: self.scale_x,
            has_above: u32::from(self.has_above),
            blend_mode: self.blend_mode_id,
            layer_opacity: self.layer_opacity,
            atlas_grid,
            atlas_slot_count: atlas_slots,
            scale_y: self.scale_y,
            p0: spec.p0,
            p1: spec.p1,
            color_linear,
        }
    }

    /// Dispatches the filter compute pass(es) on `encoder` and writes filtered linear pixels to `dst_buf`.
    pub fn dispatch_filter(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        spec: &GpuFilterSpec,
        out_size: (u32, u32),
        atlas_grid: [u32; 2],
        atlas_slots: u32,
    ) {
        let params = self.build_params(spec, out_size, atlas_grid, atlas_slots);
        queue.write_buffer(&self.params_buf, 0, bytemuck::bytes_of(&params));
        if let Some(luts) = &spec.tone_luts {
            if luts.len() >= 1024 {
                queue.write_buffer(&self.lut_buf, 0, bytemuck::cast_slice(&luts[..1024]));
            }
        }

        let wg_x = self.buf_w.div_ceil(16);
        let wg_y = self.buf_h.div_ceil(16);
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("saier-filter-preview-pass"),
            timestamp_writes: None,
        });
        cpass.set_bind_group(0, &self.bg_common, &[]);
        cpass.set_bind_group(1, &self.bg_ops, &[]);
        match spec.kind {
            GpuFilterKind::GaussianBlur => {
                cpass.set_pipeline(&self.pipelines.filter_blur_h_pipeline);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
                cpass.set_pipeline(&self.pipelines.filter_blur_v_pipeline);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
            GpuFilterKind::DropShadow => {
                cpass.set_pipeline(&self.pipelines.filter_shadow_shift_h_pipeline);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
                cpass.set_pipeline(&self.pipelines.filter_shadow_v_comp_pipeline);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
            _ => {
                cpass.set_pipeline(&self.pipelines.filter_point_pipeline);
                cpass.dispatch_workgroups(wg_x, wg_y, 1);
            }
        }
    }

    pub fn record_blit_to_2d(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        out_view: &wgpu::TextureView,
        out_size: (u32, u32),
    ) -> [u32; 4] {
        let bg_blit = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-filter-blit2d-bg"),
            layout: &self.pipelines.filter_bgl_blit_2d,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.dst_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.below_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.above_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(out_view),
                },
            ],
        });
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("saier-filter-blit2d-pass"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.pipelines.filter_blit_2d_pipeline);
        cpass.set_bind_group(0, &self.bg_common, &[]);
        cpass.set_bind_group(2, &bg_blit, &[]);
        cpass.dispatch_workgroups(out_size.0.div_ceil(16), out_size.1.div_ceil(16), 1);

        let rx0 = ((self.roi_doc.x as f32) * (out_size.0 as f32) / (self.canvas_w.max(1) as f32))
            .floor() as u32;
        let ry0 = ((self.roi_doc.y as f32) * (out_size.1 as f32) / (self.canvas_h.max(1) as f32))
            .floor() as u32;
        let rx1 = (((self.roi_doc.x + self.roi_doc.width) as f32) * (out_size.0 as f32)
            / (self.canvas_w.max(1) as f32))
            .ceil()
            .min(out_size.0 as f32) as u32;
        let ry1 = (((self.roi_doc.y + self.roi_doc.height) as f32) * (out_size.1 as f32)
            / (self.canvas_h.max(1) as f32))
            .ceil()
            .min(out_size.1 as f32) as u32;
        [
            rx0.min(out_size.0),
            ry0.min(out_size.1),
            rx1.saturating_sub(rx0).max(1),
            ry1.saturating_sub(ry0).max(1),
        ]
    }

    pub fn record_blit_to_atlas(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        resident_tiles: &[[u32; 4]],
        atlas_view: &wgpu::TextureView,
    ) {
        if resident_tiles.is_empty() {
            return;
        }
        let resident_buf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("saier-filter-blitatlas-resident"),
                contents: bytemuck::cast_slice(resident_tiles),
                usage: wgpu::BufferUsages::STORAGE,
            });
        let wg_z = (resident_tiles.len() as u32).clamp(1, 32_768);
        let bg_blit = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-filter-blitatlas-bg"),
            layout: &self.pipelines.filter_bgl_blit_atlas,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.dst_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.below_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.above_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: resident_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(atlas_view),
                },
            ],
        });
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("saier-filter-blitatlas-pass"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.pipelines.filter_blit_atlas_pipeline);
        cpass.set_bind_group(0, &self.bg_common, &[]);
        cpass.set_bind_group(3, &bg_blit, &[]);
        cpass.dispatch_workgroups(TILE_SIZE / 16, TILE_SIZE / 16, wg_z);
    }

    /// Headless helper executing `spec` and reading back filtered premultiplied linear RGBA16 pixels.
    #[doc(hidden)]
    pub fn run_and_readback_linear_u16_for_test(&self, spec: &GpuFilterSpec) -> Vec<u16> {
        let byte_len = (self.buf_w as usize) * (self.buf_h as usize) * 8;
        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-filter-test-rb"),
            size: byte_len as u64,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-filter-test-enc"),
            });
        self.dispatch_filter(
            &mut enc,
            &self.queue,
            spec,
            (self.canvas_w, self.canvas_h),
            [1, 1],
            1,
        );
        enc.copy_buffer_to_buffer(&self.dst_buf, 0, &readback, 0, byte_len as u64);
        self.queue.submit(Some(enc.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().unwrap().unwrap();
        let mapped = slice.get_mapped_range().unwrap();
        let out: Vec<u16> = bytemuck::cast_slice(&mapped).to_vec();
        drop(mapped);
        readback.unmap();
        out
    }
}

/// Persistent GPU compute session for interactive sparse-tile Liquify deformation & preview.
pub struct GpuLiquifySession {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipelines: Arc<GpuPreviewPipelines>,
    canvas_w: u32,
    canvas_h: u32,
    grid_w: u32,
    grid_h: u32,
    max_slots: u32,
    params: LiquifyParamsGpu,
    params_buf: wgpu::Buffer,
    step_buf: wgpu::Buffer,
    step_cap: usize,
    step_used: usize,
    page_table_cpu: Vec<u32>,
    page_table_buf: wgpu::Buffer,
    working_buf: wgpu::Buffer,
    scratch_buf: wgpu::Buffer,
    below_buf: wgpu::Buffer,
    above_buf: wgpu::Buffer,
    sel_buf: wgpu::Buffer,
    blit_list_buf: wgpu::Buffer,
    blit_list_cap: usize,
    slot_map: HashMap<TileCoord, u32>,
    slot_coords: Vec<TileCoord>,
    dirty_slots: HashSet<u32>,
    cap_slots: u32,
    capacity_exceeded: bool,
    bg_common: wgpu::BindGroup,
    bg_work: wgpu::BindGroup,
}

impl GpuLiquifySession {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        pipelines: Arc<GpuPreviewPipelines>,
        canvas_size: (u32, u32),
        overview_size: (u32, u32),
        has_selection: bool,
        lock_alpha: bool,
        has_above: bool,
        blend_mode_id: u32,
        layer_opacity: f32,
    ) -> Self {
        let cw = canvas_size.0.max(1);
        let ch = canvas_size.1.max(1);
        let grid_w = cw.div_ceil(TILE_SIZE).max(1);
        let grid_h = ch.div_ceil(TILE_SIZE).max(1);
        let pt_len = (grid_w as usize) * (grid_h as usize);

        let params = LiquifyParamsGpu {
            canvas_size: [cw, ch],
            grid_size: [grid_w, grid_h],
            overview_size: [overview_size.0.max(1), overview_size.1.max(1)],
            has_selection: u32::from(has_selection),
            lock_alpha: u32::from(lock_alpha),
            has_above: u32::from(has_above),
            blend_mode: blend_mode_id,
            layer_opacity,
            atlas_slot_count: 1,
            dab_count: 0,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        };
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-liq-params"),
            contents: bytemuck::bytes_of(&params),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let step_cap = 256usize;
        let step_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-steps"),
            size: (step_cap * pipelines.liq_step_stride) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let page_table_cpu = vec![PAGE_TABLE_UNMAPPED; pt_len];
        let page_table_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-liq-page-table"),
            contents: bytemuck::cast_slice(&page_table_cpu),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });

        let limits = device.limits();
        let limit_slots = ((limits
            .max_storage_buffer_binding_size
            .min(limits.max_buffer_size) as usize)
            / WORKING_TILE_BYTES) as u32;
        let max_slots = limit_slots.clamp(1, MAX_LIQUIFY_SLOTS);
        let cap_slots = INITIAL_LIQUIFY_SLOTS.min(max_slots);
        let working_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-working"),
            size: (cap_slots as usize * WORKING_TILE_BYTES) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let scratch_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-scratch"),
            size: (cap_slots as usize * WORKING_TILE_BYTES) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let below_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-below"),
            size: (cap_slots as usize * RGBA8_TILE_BYTES) as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let above_size = if has_above {
            cap_slots as usize * RGBA8_TILE_BYTES
        } else {
            4
        };
        let above_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-above"),
            size: above_size as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let sel_size = if has_selection {
            cap_slots as usize * SEL_TILE_BYTES
        } else {
            4
        };
        let sel_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-sel"),
            size: sel_size as u64,
            usage: wgpu::BufferUsages::STORAGE
                | wgpu::BufferUsages::COPY_DST
                | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });

        let blit_list_cap = max_slots as usize;
        let blit_list_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-blit-list"),
            size: (blit_list_cap * 16) as u64,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bg_common = Self::build_common_bg(
            &device,
            &pipelines,
            &params_buf,
            &step_buf,
            &page_table_buf,
            &sel_buf,
        );
        let bg_work = Self::build_work_bg(&device, &pipelines, &working_buf, &scratch_buf);

        Self {
            device,
            queue,
            pipelines,
            canvas_w: cw,
            canvas_h: ch,
            grid_w,
            grid_h,
            max_slots,
            params,
            params_buf,
            step_buf,
            step_cap,
            step_used: 0,
            page_table_cpu,
            page_table_buf,
            working_buf,
            scratch_buf,
            below_buf,
            above_buf,
            sel_buf,
            blit_list_buf,
            blit_list_cap,
            slot_map: HashMap::new(),
            slot_coords: Vec::new(),
            dirty_slots: HashSet::new(),
            cap_slots,
            capacity_exceeded: false,
            bg_common,
            bg_work,
        }
    }

    fn build_common_bg(
        device: &wgpu::Device,
        pipelines: &GpuPreviewPipelines,
        params_buf: &wgpu::Buffer,
        step_buf: &wgpu::Buffer,
        page_table_buf: &wgpu::Buffer,
        sel_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-liq-common-bg"),
            layout: &pipelines.liq_bgl_common,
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
                            std::mem::size_of::<LiquifyStepUniformGpu>() as u64,
                        ),
                    }),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: page_table_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: sel_buf.as_entire_binding(),
                },
            ],
        })
    }

    fn build_work_bg(
        device: &wgpu::Device,
        pipelines: &GpuPreviewPipelines,
        working_buf: &wgpu::Buffer,
        scratch_buf: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-liq-work-bg"),
            layout: &pipelines.liq_bgl_work,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: working_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: scratch_buf.as_entire_binding(),
                },
            ],
        })
    }

    #[must_use]
    pub fn has_tile(&self, coord: TileCoord) -> bool {
        self.slot_map.contains_key(&coord)
    }

    #[must_use]
    pub fn resident_coords(&self) -> &[TileCoord] {
        &self.slot_coords
    }

    #[must_use]
    pub const fn is_capacity_exceeded(&self) -> bool {
        self.capacity_exceeded
    }

    #[must_use]
    pub fn remaining_slot_capacity(&self) -> usize {
        (self.max_slots as usize).saturating_sub(self.slot_coords.len())
    }

    fn pad_rgba8_tile(&self, coord: TileCoord, src: Option<&[u8]>) -> Vec<u8> {
        let Some(data) = src else {
            return vec![0u8; RGBA8_TILE_BYTES];
        };
        let ox = (coord.x as u32) * TILE_SIZE;
        let oy = (coord.y as u32) * TILE_SIZE;
        let vw = self.canvas_w.saturating_sub(ox).min(TILE_SIZE) as usize;
        let vh = self.canvas_h.saturating_sub(oy).min(TILE_SIZE) as usize;
        if data.len() != vw * vh * 4 {
            return vec![0u8; RGBA8_TILE_BYTES];
        }
        if vw == TILE_SIZE as usize && vh == TILE_SIZE as usize {
            return data.to_vec();
        }
        let mut padded = vec![0u8; RGBA8_TILE_BYTES];
        for row in 0..vh {
            let s = &data[row * vw * 4..(row + 1) * vw * 4];
            let d = row * (TILE_SIZE as usize) * 4;
            padded[d..d + vw * 4].copy_from_slice(s);
        }
        padded
    }

    fn grow_tile_buffers(&mut self, new_cap: u32, encoder: Option<&mut wgpu::CommandEncoder>) {
        if new_cap <= self.cap_slots {
            return;
        }
        let copy_slots = self.slot_coords.len();
        let make_copy =
            |label: &str, stride: usize, old: &wgpu::Buffer, enc: &mut wgpu::CommandEncoder| {
                let new_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some(label),
                    size: (new_cap as usize * stride) as u64,
                    usage: wgpu::BufferUsages::STORAGE
                        | wgpu::BufferUsages::COPY_DST
                        | wgpu::BufferUsages::COPY_SRC,
                    mapped_at_creation: false,
                });
                if copy_slots > 0 {
                    enc.copy_buffer_to_buffer(old, 0, &new_buf, 0, (copy_slots * stride) as u64);
                }
                new_buf
            };
        if let Some(enc) = encoder {
            self.working_buf = make_copy(
                "saier-liq-working",
                WORKING_TILE_BYTES,
                &self.working_buf,
                enc,
            );
            self.scratch_buf = make_copy(
                "saier-liq-scratch",
                WORKING_TILE_BYTES,
                &self.scratch_buf,
                enc,
            );
            self.below_buf = make_copy("saier-liq-below", RGBA8_TILE_BYTES, &self.below_buf, enc);
            if self.params.has_above != 0 {
                self.above_buf =
                    make_copy("saier-liq-above", RGBA8_TILE_BYTES, &self.above_buf, enc);
            }
            if self.params.has_selection != 0 {
                self.sel_buf = make_copy("saier-liq-sel", SEL_TILE_BYTES, &self.sel_buf, enc);
            }
        } else {
            let mut local_enc =
                self.device
                    .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                        label: Some("saier-liq-grow"),
                    });
            self.working_buf = make_copy(
                "saier-liq-working",
                WORKING_TILE_BYTES,
                &self.working_buf,
                &mut local_enc,
            );
            self.scratch_buf = make_copy(
                "saier-liq-scratch",
                WORKING_TILE_BYTES,
                &self.scratch_buf,
                &mut local_enc,
            );
            self.below_buf = make_copy(
                "saier-liq-below",
                RGBA8_TILE_BYTES,
                &self.below_buf,
                &mut local_enc,
            );
            if self.params.has_above != 0 {
                self.above_buf = make_copy(
                    "saier-liq-above",
                    RGBA8_TILE_BYTES,
                    &self.above_buf,
                    &mut local_enc,
                );
            }
            if self.params.has_selection != 0 {
                self.sel_buf = make_copy(
                    "saier-liq-sel",
                    SEL_TILE_BYTES,
                    &self.sel_buf,
                    &mut local_enc,
                );
            }
            self.queue.submit(Some(local_enc.finish()));
        }
        self.cap_slots = new_cap;
        self.bg_common = Self::build_common_bg(
            &self.device,
            &self.pipelines,
            &self.params_buf,
            &self.step_buf,
            &self.page_table_buf,
            &self.sel_buf,
        );
        self.bg_work = Self::build_work_bg(
            &self.device,
            &self.pipelines,
            &self.working_buf,
            &self.scratch_buf,
        );
    }

    pub fn ensure_tile_uploaded_with_encoder(
        &mut self,
        mut encoder: Option<&mut wgpu::CommandEncoder>,
        tile: PendingLiquifyTile,
    ) -> bool {
        if self.slot_map.contains_key(&tile.coord) {
            return true;
        }
        if tile.coord.x < 0
            || tile.coord.y < 0
            || (tile.coord.x as u32) >= self.grid_w
            || (tile.coord.y as u32) >= self.grid_h
        {
            return false;
        }
        let next_slot = self.slot_coords.len() as u32;
        if next_slot >= self.max_slots {
            self.capacity_exceeded = true;
            return false;
        }
        if next_slot >= self.cap_slots {
            let new_cap = (self.cap_slots * 2).min(self.max_slots);
            self.grow_tile_buffers(new_cap, encoder.as_deref_mut());
        }
        self.slot_map.insert(tile.coord, next_slot);
        self.slot_coords.push(tile.coord);
        let pt_idx = (tile.coord.y as usize) * (self.grid_w as usize) + (tile.coord.x as usize);
        self.page_table_cpu[pt_idx] = next_slot;

        let empty_tile = TileBuffer::new_empty();
        let active_data = tile.active_tile.as_ref().unwrap_or(&empty_tile);
        let work_bytes: &[u8] = bytemuck::cast_slice(active_data.as_pixels());
        let below_padded = self.pad_rgba8_tile(tile.coord, tile.below_rgba8.as_deref());
        let work_off = (next_slot as u64) * (WORKING_TILE_BYTES as u64);
        let rgba8_off = (next_slot as u64) * (RGBA8_TILE_BYTES as u64);
        let sel_off = (next_slot as u64) * (SEL_TILE_BYTES as u64);

        if let Some(enc) = encoder {
            let ws = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("saier-liq-work-stg"),
                    contents: work_bytes,
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            enc.copy_buffer_to_buffer(
                &ws,
                0,
                &self.working_buf,
                work_off,
                WORKING_TILE_BYTES as u64,
            );
            let bs = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("saier-liq-below-stg"),
                    contents: &below_padded,
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            enc.copy_buffer_to_buffer(&bs, 0, &self.below_buf, rgba8_off, RGBA8_TILE_BYTES as u64);
            if self.params.has_above != 0 {
                let above_padded = self.pad_rgba8_tile(tile.coord, tile.above_rgba8.as_deref());
                let ab_s = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("saier-liq-above-stg"),
                        contents: &above_padded,
                        usage: wgpu::BufferUsages::COPY_SRC,
                    });
                enc.copy_buffer_to_buffer(
                    &ab_s,
                    0,
                    &self.above_buf,
                    rgba8_off,
                    RGBA8_TILE_BYTES as u64,
                );
            }
            if self.params.has_selection != 0 {
                let sel_bytes = tile
                    .selection_tile
                    .unwrap_or_else(|| vec![255u8; SEL_TILE_BYTES]);
                let ss = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("saier-liq-sel-stg"),
                        contents: &sel_bytes,
                        usage: wgpu::BufferUsages::COPY_SRC,
                    });
                enc.copy_buffer_to_buffer(&ss, 0, &self.sel_buf, sel_off, SEL_TILE_BYTES as u64);
            }
            let ps = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("saier-liq-pt-stg"),
                    contents: &next_slot.to_ne_bytes(),
                    usage: wgpu::BufferUsages::COPY_SRC,
                });
            enc.copy_buffer_to_buffer(&ps, 0, &self.page_table_buf, (pt_idx * 4) as u64, 4);
        } else {
            self.queue
                .write_buffer(&self.working_buf, work_off, work_bytes);
            self.queue
                .write_buffer(&self.below_buf, rgba8_off, &below_padded);
            if self.params.has_above != 0 {
                let above_padded = self.pad_rgba8_tile(tile.coord, tile.above_rgba8.as_deref());
                self.queue
                    .write_buffer(&self.above_buf, rgba8_off, &above_padded);
            }
            if self.params.has_selection != 0 {
                let sel_bytes = tile
                    .selection_tile
                    .unwrap_or_else(|| vec![255u8; SEL_TILE_BYTES]);
                self.queue.write_buffer(&self.sel_buf, sel_off, &sel_bytes);
            }
            self.queue.write_buffer(
                &self.page_table_buf,
                (pt_idx * 4) as u64,
                &next_slot.to_ne_bytes(),
            );
        }
        true
    }

    fn mode_id(mode: LiquifyMode) -> u32 {
        match mode {
            LiquifyMode::Push => 0,
            LiquifyMode::Bloat => 1,
            LiquifyMode::Pinch => 2,
            LiquifyMode::TwirlCw => 3,
            LiquifyMode::TwirlCcw => 4,
        }
    }

    /// Executes `dabs` sequentially in GPU compute and populates `touched` blit entries.
    pub fn record_dabs(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        dabs: &[GpuLiquifyDab],
    ) -> Vec<[u32; 4]> {
        self.record_dabs_impl(encoder, dabs, false)
    }

    /// Executes `dabs` using encoder-backed staging buffers without calling `queue.write_buffer`.
    pub fn record_dabs_staged(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        dabs: &[GpuLiquifyDab],
    ) -> Vec<[u32; 4]> {
        self.record_dabs_impl(encoder, dabs, true)
    }

    fn record_dabs_impl(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        dabs: &[GpuLiquifyDab],
        stage_via_encoder: bool,
    ) -> Vec<[u32; 4]> {
        if dabs.is_empty() {
            return Vec::new();
        }
        let needed_steps = self.step_used + dabs.len() + 1;
        if needed_steps > self.step_cap {
            let new_cap = needed_steps.next_power_of_two();
            let new_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-liq-steps"),
                size: (new_cap * self.pipelines.liq_step_stride) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.step_buf = new_buf;
            self.step_cap = new_cap;
            self.step_used = 0;
            self.bg_common = Self::build_common_bg(
                &self.device,
                &self.pipelines,
                &self.params_buf,
                &self.step_buf,
                &self.page_table_buf,
                &self.sel_buf,
            );
        }

        let mut blit_set: HashSet<TileCoord> = HashSet::new();
        let cw = self.canvas_w as i32;
        let ch = self.canvas_h as i32;
        let stride = self.pipelines.liq_step_stride;

        for dab in dabs {
            let radius = dab.params.radius.max(2.0);
            let x0 = ((dab.center[0] - radius - 2.0).floor() as i32).clamp(0, cw - 1);
            let y0 = ((dab.center[1] - radius - 2.0).floor() as i32).clamp(0, ch - 1);
            let x1 = ((dab.center[0] + radius + 2.0).ceil() as i32).clamp(0, cw - 1);
            let y1 = ((dab.center[1] + radius + 2.0).ceil() as i32).clamp(0, ch - 1);
            if x1 < x0 || y1 < y0 {
                continue;
            }
            let win_w = (x1 - x0 + 1) as u32;
            let win_h = (y1 - y0 + 1) as u32;
            let (min_tx, max_tx, min_ty, max_ty) =
                touched_tile_range_for_disk(dab.center[0], dab.center[1], radius + 2.0);
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    let c = TileCoord { x: tx, y: ty };
                    if let Some(&slot) = self.slot_map.get(&c) {
                        blit_set.insert(c);
                        self.dirty_slots.insert(slot);
                    }
                }
            }

            let step_idx = self.step_used;
            self.step_used += 1;
            let dyn_off = (step_idx * stride) as u32;
            let step_data = LiquifyStepUniformGpu {
                center: dab.center,
                delta: dab.delta,
                mode: Self::mode_id(dab.params.mode),
                radius,
                strength: dab.params.strength.clamp(0.01, 1.0),
                blit_count: 0,
                win_origin: [x0, y0],
                win_size: [win_w, win_h],
            };
            if stage_via_encoder {
                let stg = self
                    .device
                    .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("saier-liq-step-stg"),
                        contents: bytemuck::bytes_of(&step_data),
                        usage: wgpu::BufferUsages::COPY_SRC,
                    });
                encoder.copy_buffer_to_buffer(
                    &stg,
                    0,
                    &self.step_buf,
                    u64::from(dyn_off),
                    std::mem::size_of::<LiquifyStepUniformGpu>() as u64,
                );
            } else {
                self.queue.write_buffer(
                    &self.step_buf,
                    u64::from(dyn_off),
                    bytemuck::bytes_of(&step_data),
                );
            }

            let wg_x = win_w.div_ceil(16);
            let wg_y = win_h.div_ceil(16);
            let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("saier-liq-dab-pass"),
                timestamp_writes: None,
            });
            cpass.set_bind_group(0, &self.bg_common, &[dyn_off]);
            cpass.set_bind_group(1, &self.bg_work, &[]);
            cpass.set_pipeline(&self.pipelines.liq_dab_pipeline);
            cpass.dispatch_workgroups(wg_x, wg_y, 1);
            cpass.set_pipeline(&self.pipelines.liq_copy_back_pipeline);
            cpass.dispatch_workgroups(wg_x, wg_y, 1);
        }

        let mut blit_entries: Vec<[u32; 4]> = Vec::with_capacity(blit_set.len());
        for coord in blit_set {
            if let Some(&slot) = self.slot_map.get(&coord) {
                blit_entries.push([coord.x as u32, coord.y as u32, slot, 0]);
            }
        }
        blit_entries
    }

    /// Returns resident `[tx, ty, slot, 0]` blit descriptors for any `coords` in this session.
    #[must_use]
    pub fn blit_entries_for_coords(&self, coords: &[TileCoord]) -> Vec<[u32; 4]> {
        coords
            .iter()
            .filter_map(|&c| {
                if c.x < 0 || c.y < 0 {
                    return None;
                }
                self.slot_map
                    .get(&c)
                    .map(|&slot| [c.x as u32, c.y as u32, slot, 0])
            })
            .collect()
    }

    pub fn record_blit(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        blit_entries: &[[u32; 4]],
        overview_out: &wgpu::TextureView,
        atlas_target: Option<(&wgpu::Buffer, &wgpu::TextureView, u32)>,
    ) {
        if blit_entries.is_empty() {
            return;
        }
        if self.step_used >= self.step_cap {
            self.step_used = 0;
        }
        if blit_entries.len() > self.blit_list_cap {
            let new_cap = blit_entries.len().next_power_of_two();
            self.blit_list_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-liq-blit-list"),
                size: (new_cap * 16) as u64,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.blit_list_cap = new_cap;
        }
        self.queue
            .write_buffer(&self.blit_list_buf, 0, bytemuck::cast_slice(blit_entries));

        if let Some((_, _, slot_count)) = atlas_target {
            self.params.atlas_slot_count = slot_count;
        }
        self.queue
            .write_buffer(&self.params_buf, 0, bytemuck::bytes_of(&self.params));

        let step_idx = self.step_used;
        self.step_used += 1;
        let dyn_off = (step_idx * self.pipelines.liq_step_stride) as u32;
        let blit_step = LiquifyStepUniformGpu {
            center: [0.0; 2],
            delta: [0.0; 2],
            mode: 0,
            radius: 0.0,
            strength: 0.0,
            blit_count: blit_entries.len() as u32,
            win_origin: [0, 0],
            win_size: [0, 0],
        };
        self.queue.write_buffer(
            &self.step_buf,
            u64::from(dyn_off),
            bytemuck::bytes_of(&blit_step),
        );

        let bg_blit_2d = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-liq-blit2d-bg"),
            layout: &self.pipelines.liq_bgl_blit_2d,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.working_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.below_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: self.above_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: self.blit_list_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(overview_out),
                },
            ],
        });
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("saier-liq-blit-pass"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.pipelines.liq_blit_2d_pipeline);
        cpass.set_bind_group(0, &self.bg_common, &[dyn_off]);
        cpass.set_bind_group(2, &bg_blit_2d, &[]);
        cpass.dispatch_workgroups(TILE_SIZE / 16, TILE_SIZE / 16, blit_entries.len() as u32);
        drop(cpass);

        if let Some((pt_buf, atlas_view, _)) = atlas_target {
            let bg_atlas = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("saier-liq-blitatlas-bg"),
                layout: &self.pipelines.liq_bgl_blit_atlas,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.working_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: self.below_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: self.above_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: self.blit_list_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: pt_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wgpu::BindingResource::TextureView(atlas_view),
                    },
                ],
            });
            let mut apass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("saier-liq-blitatlas-pass"),
                timestamp_writes: None,
            });
            apass.set_pipeline(&self.pipelines.liq_blit_atlas_pipeline);
            apass.set_bind_group(0, &self.bg_common, &[dyn_off]);
            apass.set_bind_group(3, &bg_atlas, &[]);
            apass.dispatch_workgroups(TILE_SIZE / 16, TILE_SIZE / 16, blit_entries.len() as u32);
        }
    }

    pub fn reset_step_cursor(&mut self) {
        self.step_used = 0;
    }

    /// Reads back only the resident 16-bit linear tiles touched by Liquify dabs on GPU.
    pub fn finish_and_readback_tiles(self) -> Result<Vec<(TileCoord, TileBuffer)>, GpuError> {
        let mut dirty_slots: Vec<u32> = self.dirty_slots.into_iter().collect();
        dirty_slots.sort_unstable();
        if dirty_slots.is_empty() {
            return Ok(Vec::new());
        }
        let tile_count = dirty_slots.len();
        let total_bytes = (tile_count * WORKING_TILE_BYTES) as u64;
        let rb = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-liq-readback"),
            size: total_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut enc = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-liq-readback-enc"),
            });
        for (dst_idx, &slot) in dirty_slots.iter().enumerate() {
            enc.copy_buffer_to_buffer(
                &self.working_buf,
                (slot as usize * WORKING_TILE_BYTES) as u64,
                &rb,
                (dst_idx * WORKING_TILE_BYTES) as u64,
                WORKING_TILE_BYTES as u64,
            );
        }
        self.queue.submit(Some(enc.finish()));

        let slice = rb.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = self.device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv()
            .map_err(|e| GpuError::BufferMap(e.to_string()))?
            .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
        let mapped = slice
            .get_mapped_range()
            .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
        let all_px: &[[u16; 4]] = bytemuck::cast_slice(&mapped);

        let mut out = Vec::with_capacity(tile_count);
        for (dst_idx, &slot) in dirty_slots.iter().enumerate() {
            let coord = self.slot_coords[slot as usize];
            let start = dst_idx * TILE_PIXELS;
            let buf = TileBuffer::from_raw_pixels(all_px[start..start + TILE_PIXELS].to_vec())
                .unwrap_or_else(TileBuffer::new_empty);
            out.push((coord, buf));
        }
        drop(mapped);
        rb.unmap();
        Ok(out)
    }
}

/// Persistent GPU compute session for real-time Free Transform / Perspective / Mesh Warp preview.
pub struct GpuTransformPreviewSession {
    device: Arc<wgpu::Device>,
    queue: Arc<wgpu::Queue>,
    pipelines: Arc<GpuPreviewPipelines>,
    params_buf: wgpu::Buffer,
    src_buf: wgpu::Buffer,
    prev_overlay_rect: Option<[u32; 4]>,
}

impl GpuTransformPreviewSession {
    pub(crate) fn new(
        device: Arc<wgpu::Device>,
        queue: Arc<wgpu::Queue>,
        pipelines: Arc<GpuPreviewPipelines>,
        source_linear_u16: &[u16],
    ) -> Self {
        let init_u = GpuTransformUniformData::zeroed();
        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-xfm-params"),
            contents: bytemuck::bytes_of(&init_u),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let src_bytes: &[u8] = if source_linear_u16.is_empty() {
            &[0u8; 8]
        } else {
            bytemuck::cast_slice(source_linear_u16)
        };
        let src_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-xfm-src"),
            contents: src_bytes,
            usage: wgpu::BufferUsages::STORAGE,
        });
        Self {
            device,
            queue,
            pipelines,
            params_buf,
            src_buf,
            prev_overlay_rect: None,
        }
    }

    pub fn record_preview(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        mut uniforms: GpuTransformUniformData,
        overlay_view: &wgpu::TextureView,
    ) -> Option<[u32; 4]> {
        let ow = uniforms.overlay_size[0];
        let oh = uniforms.overlay_size[1];
        if ow == 0 || oh == 0 {
            return None;
        }
        let cur = uniforms.dirty_rect;
        let union = match (self.prev_overlay_rect, cur[2] > 0 && cur[3] > 0) {
            (Some(p), true) => {
                let x0 = p[0].min(cur[0]);
                let y0 = p[1].min(cur[1]);
                let x1 = (p[0] + p[2]).max(cur[0] + cur[2]).min(ow);
                let y1 = (p[1] + p[3]).max(cur[1] + cur[3]).min(oh);
                [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
            }
            (Some(p), false) => p,
            (None, true) => cur,
            (None, false) => return None,
        };
        self.prev_overlay_rect = (cur[2] > 0 && cur[3] > 0).then_some(cur);
        if union[2] == 0 || union[3] == 0 {
            return None;
        }
        uniforms.dirty_rect = union;
        self.dispatch_rect(encoder, &uniforms, overlay_view, union);
        Some(union)
    }

    pub fn record_clear(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        overlay_size: (u32, u32),
        overlay_view: &wgpu::TextureView,
    ) -> Option<[u32; 4]> {
        let rect = self.prev_overlay_rect.take()?;
        if rect[2] == 0 || rect[3] == 0 {
            return None;
        }
        let mut uniforms = GpuTransformUniformData::zeroed();
        uniforms.mode = 3;
        uniforms.overlay_size = [overlay_size.0.max(1), overlay_size.1.max(1)];
        uniforms.dirty_rect = rect;
        self.dispatch_rect(encoder, &uniforms, overlay_view, rect);
        Some(rect)
    }

    fn dispatch_rect(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        uniforms: &GpuTransformUniformData,
        overlay_view: &wgpu::TextureView,
        rect: [u32; 4],
    ) {
        self.queue
            .write_buffer(&self.params_buf, 0, bytemuck::bytes_of(uniforms));
        let bg = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-xfm-bg"),
            layout: &self.pipelines.xfm_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: self.src_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(overlay_view),
                },
            ],
        });
        let mut cpass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("saier-xfm-preview-pass"),
            timestamp_writes: None,
        });
        cpass.set_pipeline(&self.pipelines.xfm_pipeline);
        cpass.set_bind_group(0, &bg, &[]);
        cpass.dispatch_workgroups(rect[2].div_ceil(16), rect[3].div_ceil(16), 1);
    }
}
