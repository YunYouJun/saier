use std::sync::Arc;

use bytemuck::{Pod, Zeroable};
use thiserror::Error;
use wgpu::util::DeviceExt;

use saier_brush::{
    touched_tile_range_for_dab, BrushDab, BrushTextureKind, ColorMixSpace, CustomBrushTexture,
    CustomBrushTip, SmudgeConfig,
};
use saier_scene::{
    downsample_rgba8_area, f32_to_u16, gamut_to_gamut_matrix, linear_to_srgb_u8,
    srgb_to_linear_f32, srgb_u8_to_linear, u16_to_f32, working_to_output_matrix, ColorGamut,
    OutputColorSpace, RenderingIntent, SoftProofConfig, SoftProofProfile, TileBuffer, TileCoord,
    TileId, TILE_SIZE,
};

use crate::media::GpuMediaPhysicsPipelines;
use crate::pipeline::{GpuConfig, SwapchainLatencyMode};
use crate::preview::{
    GpuFilterPreviewSession, GpuFilterSpec, GpuLiquifyDab, GpuLiquifySession, GpuPreviewPipelines,
    GpuTransformPreviewSession, GpuTransformUniformData,
};
use crate::tile_atlas::{
    compute_overview_dimensions, compute_visible_tile_range, PhysicalTileAtlas,
    PhysicalTileAtlasStats, TileAtlasBudget, TileAtlasManager, ATLAS_TILE_SIZE,
    MAX_TILED_CANVAS_DIM, PAGE_TABLE_UNMAPPED, TILED_CANVAS_THRESHOLD,
};
use crate::wet_mix::{
    create_r8_texture, stage_r8_texture_copy, write_r8_texture, GpuWetMixSession, WetMixPipelines,
};

/// Errors produced by [`GpuEngine`] and [`PresentRenderer`].
#[derive(Debug, Error)]
pub enum GpuError {
    #[error("no compatible wgpu adapter found")]
    NoAdapter,

    #[error("failed to request wgpu device: {0}")]
    RequestDevice(String),

    #[error("surface has no supported format or configuration")]
    SurfaceConfig,

    #[error("failed to map GPU readback buffer: {0}")]
    BufferMap(String),

    #[error("canvas dimensions {width}x{height} exceed GPU max limit ({max_dim})")]
    CanvasDimensionsExceedDeviceLimit {
        width: u32,
        height: u32,
        max_dim: u32,
    },
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct TileDispatchParams {
    origin_x: i32,
    origin_y: i32,
    dab_count: u32,
    flags: u32,
    tip_size: [u32; 2],
    paper_size: [u32; 2],
    has_tip: u32,
    has_paper: u32,
    tile_count: u32,
    _pad: u32,
    dual_tip_size: [u32; 2],
    has_dual_tip: u32,
    _pad2: u32,
}

const _: () = assert!(std::mem::size_of::<TileDispatchParams>() == 64);

#[inline]
const fn texture_kind_code(kind: BrushTextureKind) -> u32 {
    match kind {
        BrushTextureKind::None => 0,
        BrushTextureKind::PaperGrain => 1,
        BrushTextureKind::WatercolorColdPress => 2,
        BrushTextureKind::CanvasWeave => 3,
        BrushTextureKind::CharcoalGrain => 4,
    }
}

fn hash_r8_asset(w: u32, h: u32, alpha: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for b in w.to_le_bytes().into_iter().chain(h.to_le_bytes()) {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    for &b in alpha {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

/// Unified 80-byte GPU brush dab record shared by tile compute, live overlay, and wet-mixing shaders.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct GpuLiveDab {
    pub x: f32,
    pub y: f32,
    pub radius: f32,
    pub opacity: f32,
    pub hardness: f32,
    pub r: f32,
    pub g: f32,
    pub b: f32,
    pub roundness: f32,
    pub rotation: f32,
    pub wet_edge: f32,
    pub dilution: f32,
    pub texture_strength: f32,
    pub texture_scale: f32,
    pub texture_edge_only: f32,
    pub flags: u32,
    pub dual_scale: f32,
    pub dual_rotation: f32,
    pub dual_offset_x: f32,
    pub dual_offset_y: f32,
}

const _: () = assert!(std::mem::size_of::<GpuLiveDab>() == 80);

impl Default for GpuLiveDab {
    fn default() -> Self {
        Self::from_brush_dab(&BrushDab::default())
    }
}

#[inline]
const fn quantize_unorm8(v: f32) -> u32 {
    let clamped = if v >= 0.0 && v <= 1.0 {
        v
    } else if v > 1.0 {
        1.0
    } else {
        0.0
    };
    let q = (clamped * 255.0 + 0.5) as u32;
    if q > 255 {
        255
    } else {
        q
    }
}

#[inline]
const fn quantize_active_unorm8(v: f32) -> u32 {
    if v > 1e-4 {
        let clamped = if v > 1.0 { 1.0 } else { v };
        let q = (clamped * 255.0 + 0.5) as u32;
        if q < 1 {
            1
        } else if q > 255 {
            255
        } else {
            q
        }
    } else {
        0
    }
}

const _: () = assert!(std::mem::offset_of!(GpuLiveDab, dilution) == 44);

impl GpuLiveDab {
    /// Wet mixing dilutes the bucket once, so its stamp can carry pressure in this slot.
    pub(crate) fn from_wet_mix_dab(dab: &BrushDab) -> Self {
        Self {
            dilution: dab.pressure.clamp(0.0, 1.0),
            ..Self::from_brush_dab(dab)
        }
    }

    /// Packs a document-space [`BrushDab`] into an 80-byte GPU instance record.
    #[must_use]
    pub const fn from_brush_dab(dab: &BrushDab) -> Self {
        let pm_q = quantize_active_unorm8(dab.pigment_mix);
        let lp_q = quantize_unorm8(dab.pigment_luminance_preserve);
        let dual_blend_bits = (dab.dual_tip_blend.to_u32() & 0x3) << 5;
        let dual_str_q = quantize_active_unorm8(dab.dual_tip_strength) << 24;
        let flags = texture_kind_code(dab.texture_kind)
            | ((dab.binary_mode as u32) << 4)
            | dual_blend_bits
            | ((matches!(dab.color_mix_space, ColorMixSpace::Srgb) as u32) << 7)
            | (pm_q << 8)
            | (lp_q << 16)
            | dual_str_q;
        Self {
            x: dab.x,
            y: dab.y,
            radius: dab.radius,
            opacity: dab.opacity,
            hardness: dab.hardness,
            r: dab.color[0],
            g: dab.color[1],
            b: dab.color[2],
            roundness: dab.roundness,
            rotation: dab.rotation,
            wet_edge: dab.wet_edge,
            dilution: dab.dilution,
            texture_strength: dab.texture_strength,
            texture_scale: dab.texture_scale,
            texture_edge_only: dab.texture_edge_only,
            flags,
            dual_scale: dab.dual_tip_scale,
            dual_rotation: dab.dual_tip_rotation,
            dual_offset_x: dab.dual_tip_offset[0],
            dual_offset_y: dab.dual_tip_offset[1],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct LiveDabUniforms {
    canvas_size: [f32; 2],
    tip_size: [u32; 2],
    paper_size: [u32; 2],
    has_tip: u32,
    has_paper: u32,
    dual_tip_size: [u32; 2],
    has_dual_tip: u32,
    _pad: u32,
}

const _: () = assert!(std::mem::size_of::<LiveDabUniforms>() == 48);

/// Proposal presentation mode: proposal layer hidden.
pub const PROPOSAL_MODE_OFF: u32 = 0;
/// Proposal presentation mode: normal alpha-blended / split-curtain proposal overlay.
pub const PROPOSAL_MODE_NORMAL: u32 = 1;
/// Proposal presentation mode: Red/Blue lineart comparison (cyan-blue draft vs vermilion-magenta proposal).
pub const PROPOSAL_MODE_RED_BLUE: u32 = 2;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct PresentUniforms {
    pub viewport_size: [f32; 2],
    pub canvas_size: [f32; 2],
    pub pan: [f32; 2],
    pub zoom: f32,
    pub proposal_opacity: f32,
    pub split_x: f32,
    pub show_proposal: u32,
    pub dark_theme: u32,
    pub rotation_rad: f32,
    pub flip_h: u32,
    pub show_grid: u32,
    pub surface_is_srgb: u32,
    pub _pad1: u32,
}

/// Per-frame GPU color-management state (working gamut -> display output + CMYK soft proof).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct GpuColorManagement {
    pub doc_gamut: ColorGamut,
    pub output_space: OutputColorSpace,
    pub soft_proof: SoftProofConfig,
}

impl Default for GpuColorManagement {
    fn default() -> Self {
        Self {
            doc_gamut: ColorGamut::Srgb,
            output_space: OutputColorSpace::Srgb,
            soft_proof: SoftProofConfig::default(),
        }
    }
}

/// Maps a configured `wgpu` surface format + color space into the active [`OutputColorSpace`].
#[must_use]
pub const fn surface_output_color_space(config: &wgpu::SurfaceConfiguration) -> OutputColorSpace {
    match config.color_space {
        wgpu::SurfaceColorSpace::DisplayP3 | wgpu::SurfaceColorSpace::ExtendedDisplayP3 => {
            OutputColorSpace::DisplayP3
        }
        wgpu::SurfaceColorSpace::ExtendedSrgbLinear => OutputColorSpace::ExtendedSrgbLinear,
        wgpu::SurfaceColorSpace::Auto
            if matches!(config.format, wgpu::TextureFormat::Rgba16Float) =>
        {
            OutputColorSpace::ExtendedSrgbLinear
        }
        _ => OutputColorSpace::Srgb,
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct PresentUniformsGpu {
    viewport_size: [f32; 2],
    canvas_size: [f32; 2],
    pan: [f32; 2],
    zoom: f32,
    proposal_opacity: f32,
    split_x: f32,
    show_proposal: u32,
    dark_theme: u32,
    rotation_rad: f32,
    flip_h: u32,
    show_grid: u32,
    surface_is_srgb: u32,
    _pad1: u32,
    tile_atlas_meta: [u32; 4],
    overview_size: [f32; 2],
    atlas_lod_switch: f32,
    _pad2: f32,
    work_to_output_row0: [f32; 4],
    work_to_output_row1: [f32; 4],
    work_to_output_row2: [f32; 4],
    work_to_srgb_row0: [f32; 4],
    work_to_srgb_row1: [f32; 4],
    work_to_srgb_row2: [f32; 4],
    srgb_to_work_row0: [f32; 4],
    srgb_to_work_row1: [f32; 4],
    srgb_to_work_row2: [f32; 4],
    color_meta: [u32; 4],
}

const _: () = assert!(std::mem::size_of::<PresentUniformsGpu>() == 256);

/// Core `wgpu` device, queue, and WGSL compute brush pipeline.
pub struct GpuEngine {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    pub backend_name: String,
    brush_bgl: wgpu::BindGroupLayout,
    brush_pipeline: wgpu::ComputePipeline,
    brush_dummy_view: wgpu::TextureView,
    wet_mix_pipelines: Arc<WetMixPipelines>,
    preview_pipelines: Arc<GpuPreviewPipelines>,
    media_pipelines: Arc<GpuMediaPhysicsPipelines>,
}

impl GpuEngine {
    /// Initializes a headless `wgpu` engine (used for GPU compute verification & tests).
    pub fn new_headless(config: GpuConfig) -> Result<Self, GpuError> {
        let _ = config;
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: None,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|_| GpuError::NoAdapter)?;

        Self::from_adapter(adapter)
    }

    /// Maximum 2D texture side length supported by the active GPU device.
    #[must_use]
    pub fn max_texture_dimension_2d(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }

    /// Initializes a `wgpu` engine and surface configuration for an interactive window.
    pub fn new_for_surface(
        instance: &wgpu::Instance,
        surface: &wgpu::Surface<'_>,
        width: u32,
        height: u32,
        config: GpuConfig,
    ) -> Result<(Self, wgpu::SurfaceConfiguration), GpuError> {
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface: Some(surface),
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
        .map_err(|_| GpuError::NoAdapter)?;

        let caps = surface.get_capabilities(&adapter);
        let format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.has_srgb_suffix())
            .or_else(|| caps.formats.first().copied())
            .ok_or(GpuError::SurfaceConfig)?;

        let color_space = caps
            .format_capabilities
            .iter()
            .find(|fc| fc.format == format)
            .filter(|fc| {
                fc.color_spaces
                    .contains(wgpu::SurfaceColorSpaces::DISPLAY_P3)
            })
            .map_or(wgpu::SurfaceColorSpace::Auto, |_| {
                wgpu::SurfaceColorSpace::DisplayP3
            });

        let desired_mode = match config.latency_mode {
            SwapchainLatencyMode::MailboxLowLatency => wgpu::PresentMode::Mailbox,
            SwapchainLatencyMode::FifoVsync => wgpu::PresentMode::Fifo,
            SwapchainLatencyMode::Immediate => wgpu::PresentMode::Immediate,
        };
        let present_mode = if caps.present_modes.contains(&desired_mode) {
            desired_mode
        } else {
            match config.latency_mode {
                SwapchainLatencyMode::MailboxLowLatency => {
                    if caps.present_modes.contains(&wgpu::PresentMode::FifoRelaxed) {
                        wgpu::PresentMode::FifoRelaxed
                    } else if caps.present_modes.contains(&wgpu::PresentMode::Fifo) {
                        wgpu::PresentMode::Fifo
                    } else {
                        caps.present_modes
                            .first()
                            .copied()
                            .unwrap_or(wgpu::PresentMode::Fifo)
                    }
                }
                SwapchainLatencyMode::FifoVsync => wgpu::PresentMode::Fifo,
                SwapchainLatencyMode::Immediate => {
                    if caps.present_modes.contains(&wgpu::PresentMode::Mailbox) {
                        wgpu::PresentMode::Mailbox
                    } else {
                        caps.present_modes
                            .first()
                            .copied()
                            .unwrap_or(wgpu::PresentMode::Fifo)
                    }
                }
            }
        };

        let alpha_mode = caps
            .alpha_modes
            .first()
            .copied()
            .unwrap_or(wgpu::CompositeAlphaMode::Auto);

        let engine = Self::from_adapter(adapter)?;
        let max_tex_dim = engine.max_texture_dimension_2d().max(1);
        let surface_config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            format,
            width: width.clamp(1, max_tex_dim),
            height: height.clamp(1, max_tex_dim),
            present_mode,
            alpha_mode,
            view_formats: vec![],
            desired_maximum_frame_latency: 1,
            color_space,
        };
        surface.configure(&engine.device, &surface_config);
        Ok((engine, surface_config))
    }

    /// Builds the engine on a caller-selected adapter, using the normal device and pipeline setup.
    pub fn from_adapter(adapter: wgpu::Adapter) -> Result<Self, GpuError> {
        let info = adapter.get_info();
        let adapter_name = info.name;
        let backend_name = format!("{:?}", info.backend);
        let default_limits = wgpu::Limits::default();
        let adapter_limits = adapter.limits();
        let required_limits = wgpu::Limits {
            max_texture_dimension_2d: adapter_limits
                .max_texture_dimension_2d
                .clamp(default_limits.max_texture_dimension_2d, 16_384),
            ..default_limits
        };

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("saier-gpu-device"),
            required_features: wgpu::Features::empty(),
            required_limits,
            default_queue: wgpu::QueueDescriptor::default(),
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| GpuError::RequestDevice(e.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-brush-stamp-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/pigment_common.wgsl"),
                    "\n",
                    include_str!("shaders/brush_tex_common.wgsl"),
                    "\n",
                    include_str!("shaders/brush_stamp.wgsl"),
                )
                .into(),
            ),
        });

        let brush_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-brush-bgl"),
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
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: false },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::COMPUTE,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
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
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-brush-pipeline-layout"),
            bind_group_layouts: &[Some(&brush_bgl)],
            immediate_size: 0,
        });

        let brush_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("saier-brush-compute-pipeline"),
            layout: Some(&pipeline_layout),
            module: &shader,
            entry_point: Some("main"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });

        let (_dummy_tex, brush_dummy_view) =
            create_r8_texture(&device, "saier-brush-dummy-r8", 1, 1);
        let wet_mix_pipelines = Arc::new(WetMixPipelines::new(&device));
        let preview_pipelines = Arc::new(GpuPreviewPipelines::new(&device));
        let media_pipelines = Arc::new(GpuMediaPhysicsPipelines::new(&device));

        Ok(Self {
            device,
            queue,
            adapter_name,
            backend_name,
            brush_bgl,
            brush_pipeline,
            brush_dummy_view,
            wet_mix_pipelines,
            preview_pipelines,
            media_pipelines,
        })
    }

    /// Starts a live GPU compute filter preview session for the supplied ROI and layer stack.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn begin_filter_preview_session(
        &self,
        roi_doc: saier_scene::RectU32,
        buf_size: (u32, u32),
        canvas_size: (u32, u32),
        src_roi_linear_u16: &[u16],
        below_rgba8: &[u8],
        above_rgba8: Option<&[u8]>,
        selection_alpha: Option<&[u8]>,
        blend_mode_id: u32,
        layer_opacity: f32,
    ) -> GpuFilterPreviewSession {
        GpuFilterPreviewSession::new(
            Arc::new(self.device.clone()),
            Arc::new(self.queue.clone()),
            Arc::clone(&self.preview_pipelines),
            roi_doc,
            buf_size,
            canvas_size,
            src_roi_linear_u16,
            below_rgba8,
            above_rgba8,
            selection_alpha,
            blend_mode_id,
            layer_opacity,
        )
    }

    /// Starts a persistent GPU compute Liquify deformation session for smooth drag & undo readback.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn begin_liquify_session(
        &self,
        canvas_size: (u32, u32),
        overview_size: (u32, u32),
        has_selection: bool,
        lock_alpha: bool,
        has_above: bool,
        blend_mode_id: u32,
        layer_opacity: f32,
    ) -> GpuLiquifySession {
        GpuLiquifySession::new(
            Arc::new(self.device.clone()),
            Arc::new(self.queue.clone()),
            Arc::clone(&self.preview_pipelines),
            canvas_size,
            overview_size,
            has_selection,
            lock_alpha,
            has_above,
            blend_mode_id,
            layer_opacity,
        )
    }

    /// Starts a GPU compute Free Transform / Perspective / Mesh Warp preview session.
    #[must_use]
    pub fn begin_transform_preview_session(
        &self,
        source_linear_u16: &[u16],
    ) -> GpuTransformPreviewSession {
        GpuTransformPreviewSession::new(
            Arc::new(self.device.clone()),
            Arc::new(self.queue.clone()),
            Arc::clone(&self.preview_pipelines),
            source_linear_u16,
        )
    }

    /// Starts a persistent GPU wet-mixing session for high-speed smudge / watercolor strokes.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn begin_wet_mix_session(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        config: SmudgeConfig,
        lock_alpha: bool,
        sample_all: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
    ) -> GpuWetMixSession {
        self.begin_wet_mix_session_with_dual_tip(
            canvas_w,
            canvas_h,
            config,
            lock_alpha,
            sample_all,
            custom_texture,
            custom_tip,
            None,
        )
    }

    /// Starts a persistent GPU wet-mixing session with an optional secondary dual-brush bitmap tip.
    #[allow(clippy::too_many_arguments)]
    #[must_use]
    pub fn begin_wet_mix_session_with_dual_tip(
        &self,
        canvas_w: u32,
        canvas_h: u32,
        config: SmudgeConfig,
        lock_alpha: bool,
        sample_all: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) -> GpuWetMixSession {
        GpuWetMixSession::begin(
            self.device.clone(),
            self.queue.clone(),
            Arc::clone(&self.wet_mix_pipelines),
            canvas_w,
            canvas_h,
            config,
            lock_alpha,
            sample_all,
            custom_texture,
            custom_tip,
            dual_tip,
        )
    }

    /// Dispatches the WGSL compute brush shader across a single `256x256` tile.
    pub fn dispatch_brush_dabs_on_tile(
        &self,
        tile: &TileBuffer,
        coord: TileCoord,
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
    ) -> Result<TileBuffer, GpuError> {
        self.dispatch_brush_dabs_on_tile_with_assets(
            tile, coord, dabs, erase, lock_alpha, None, None,
        )
    }

    /// Dispatches the WGSL compute brush shader across a single `256x256` tile with optional
    /// custom paper grain and custom bitmap tip assets.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_brush_dabs_on_tile_with_assets(
        &self,
        tile: &TileBuffer,
        coord: TileCoord,
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
    ) -> Result<TileBuffer, GpuError> {
        self.dispatch_brush_dabs_on_tile_with_dual_tip(
            tile,
            coord,
            dabs,
            erase,
            lock_alpha,
            custom_texture,
            custom_tip,
            None,
        )
    }

    /// Dispatches the WGSL compute brush shader across a single `256x256` tile with optional
    /// custom paper grain, primary bitmap tip, and secondary dual-brush bitmap tip assets.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_brush_dabs_on_tile_with_dual_tip(
        &self,
        tile: &TileBuffer,
        coord: TileCoord,
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) -> Result<TileBuffer, GpuError> {
        if dabs.is_empty() {
            return Ok(tile.clone());
        }
        let mut results = self.dispatch_brush_dabs_on_tiles_batch_with_dual_tip(
            &[(coord, tile.clone())],
            dabs,
            erase,
            lock_alpha,
            custom_texture,
            custom_tip,
            dual_tip,
        )?;
        Ok(results
            .pop()
            .map(|(_, buf)| buf)
            .unwrap_or_else(|| tile.clone()))
    }

    /// Dispatches all touched tiles in batched GPU compute submissions (1 readback per <=64 tiles),
    /// eliminating per-tile `map_async` synchronization stalls on large commits.
    pub fn dispatch_brush_dabs_on_tiles_batch(
        &self,
        tiles: &[(TileCoord, TileBuffer)],
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
    ) -> Result<Vec<(TileCoord, TileBuffer)>, GpuError> {
        self.dispatch_brush_dabs_on_tiles_batch_with_dual_tip(
            tiles,
            dabs,
            erase,
            lock_alpha,
            custom_texture,
            custom_tip,
            None,
        )
    }

    /// Dispatches all touched tiles in batched GPU compute submissions with optional secondary
    /// dual-brush bitmap tip.
    #[allow(clippy::too_many_arguments)]
    pub fn dispatch_brush_dabs_on_tiles_batch_with_dual_tip(
        &self,
        tiles: &[(TileCoord, TileBuffer)],
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
        custom_texture: Option<&CustomBrushTexture>,
        custom_tip: Option<&CustomBrushTip>,
        dual_tip: Option<&CustomBrushTip>,
    ) -> Result<Vec<(TileCoord, TileBuffer)>, GpuError> {
        const MAX_BATCH_TILES: usize = 64;
        if tiles.is_empty() || dabs.is_empty() {
            return Ok(tiles.to_vec());
        }

        let gpu_dabs: Vec<GpuLiveDab> = dabs.iter().map(GpuLiveDab::from_brush_dab).collect();
        let dab_ranges: Vec<(i32, i32, i32, i32)> =
            dabs.iter().map(touched_tile_range_for_dab).collect();

        let tip_tex_holder = custom_tip.map(|tip| {
            let (tex, view) =
                create_r8_texture(&self.device, "tile-brush-tip", tip.width, tip.height);
            (tex, view, [tip.width, tip.height], &tip.alpha)
        });
        let paper_tex_holder = custom_texture.map(|paper| {
            let (tex, view) =
                create_r8_texture(&self.device, "tile-brush-paper", paper.width, paper.height);
            (tex, view, [paper.width, paper.height], &paper.alpha)
        });
        let dual_tip_tex_holder = dual_tip.map(|dt| {
            let (tex, view) =
                create_r8_texture(&self.device, "tile-brush-dual-tip", dt.width, dt.height);
            (tex, view, [dt.width, dt.height], &dt.alpha)
        });

        let (has_tip, tip_size, tip_view) = match &tip_tex_holder {
            Some((_, view, sz, _)) => (1u32, *sz, view),
            None => (0u32, [1, 1], &self.brush_dummy_view),
        };
        let (has_paper, paper_size, paper_view) = match &paper_tex_holder {
            Some((_, view, sz, _)) => (1u32, *sz, view),
            None => (0u32, [1, 1], &self.brush_dummy_view),
        };
        let (has_dual_tip, dual_tip_size, dual_tip_view) = match &dual_tip_tex_holder {
            Some((_, view, sz, _)) => (1u32, *sz, view),
            None => (0u32, [1, 1], &self.brush_dummy_view),
        };

        let flags = u32::from(erase) | (u32::from(lock_alpha) << 1);
        let tile_pixels = (TILE_SIZE as usize) * (TILE_SIZE as usize);
        let mut out_tiles = Vec::with_capacity(tiles.len());
        let mut assets_staged = false;

        for chunk in tiles.chunks(MAX_BATCH_TILES) {
            let chunk_len = chunk.len();
            let first_origin = chunk[0].0.pixel_origin();

            // Per-tile dab binning preserving chronological dab order without redundant global scans.
            let mut binned_dabs: Vec<GpuLiveDab> = Vec::new();
            let mut tile_ranges: Vec<[i32; 4]> = Vec::with_capacity(chunk_len);
            for &(coord, _) in chunk {
                let (ox, oy) = coord.pixel_origin();
                let start = binned_dabs.len() as i32;
                for (i, &(min_tx, max_tx, min_ty, max_ty)) in dab_ranges.iter().enumerate() {
                    if coord.x >= min_tx
                        && coord.x <= max_tx
                        && coord.y >= min_ty
                        && coord.y <= max_ty
                    {
                        binned_dabs.push(gpu_dabs[i]);
                    }
                }
                let count = binned_dabs.len() as i32 - start;
                tile_ranges.push([ox, oy, start, count]);
            }

            if binned_dabs.is_empty() {
                out_tiles.extend(chunk.iter().cloned());
                continue;
            }

            let params = TileDispatchParams {
                origin_x: first_origin.0,
                origin_y: first_origin.1,
                dab_count: binned_dabs.len() as u32,
                flags,
                tip_size,
                paper_size,
                has_tip,
                has_paper,
                tile_count: chunk_len as u32,
                _pad: 0,
                dual_tip_size,
                has_dual_tip,
                _pad2: 0,
            };

            let mut linear_pixels = Vec::with_capacity(chunk_len * tile_pixels);
            for (_, tile) in chunk {
                for p in tile.as_pixels() {
                    linear_pixels.push([
                        u16_to_f32(p[0]),
                        u16_to_f32(p[1]),
                        u16_to_f32(p[2]),
                        u16_to_f32(p[3]),
                    ]);
                }
            }

            let byte_size = std::mem::size_of_val(linear_pixels.as_slice()) as u64;
            let params_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tile-dispatch-params"),
                    contents: bytemuck::bytes_of(&params),
                    usage: wgpu::BufferUsages::UNIFORM,
                });
            let dabs_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tile-dispatch-binned-dabs"),
                    contents: bytemuck::cast_slice(&binned_dabs),
                    usage: wgpu::BufferUsages::STORAGE,
                });
            let origins_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tile-dispatch-origins"),
                    contents: bytemuck::cast_slice(&tile_ranges),
                    usage: wgpu::BufferUsages::STORAGE,
                });
            let pixels_buf = self
                .device
                .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some("tile-dispatch-pixels"),
                    contents: bytemuck::cast_slice(&linear_pixels),
                    usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                });
            let readback_buf = self.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("tile-dispatch-readback"),
                size: byte_size,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });

            let bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("tile-dispatch-bg"),
                layout: &self.brush_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: dabs_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: pixels_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(tip_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: wgpu::BindingResource::TextureView(paper_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: origins_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 6,
                        resource: wgpu::BindingResource::TextureView(dual_tip_view),
                    },
                ],
            });

            let mut encoder = self
                .device
                .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                    label: Some("tile-dispatch-encoder"),
                });
            let mut _asset_staging: Vec<wgpu::Buffer> = Vec::new();
            if !assets_staged {
                if let Some((tex, _, sz, alpha)) = &tip_tex_holder {
                    _asset_staging.push(stage_r8_texture_copy(
                        &self.device,
                        &mut encoder,
                        tex,
                        sz[0],
                        sz[1],
                        alpha,
                    ));
                }
                if let Some((tex, _, sz, alpha)) = &paper_tex_holder {
                    _asset_staging.push(stage_r8_texture_copy(
                        &self.device,
                        &mut encoder,
                        tex,
                        sz[0],
                        sz[1],
                        alpha,
                    ));
                }
                if let Some((tex, _, sz, alpha)) = &dual_tip_tex_holder {
                    _asset_staging.push(stage_r8_texture_copy(
                        &self.device,
                        &mut encoder,
                        tex,
                        sz[0],
                        sz[1],
                        alpha,
                    ));
                }
                assets_staged = true;
            }
            {
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("tile-brush-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.brush_pipeline);
                pass.set_bind_group(0, &bind_group, &[]);
                let wg = TILE_SIZE / 16;
                pass.dispatch_workgroups(wg, wg, chunk_len as u32);
            }
            encoder.copy_buffer_to_buffer(&pixels_buf, 0, &readback_buf, 0, byte_size);
            self.queue.submit(Some(encoder.finish()));

            let slice = readback_buf.slice(..);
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
            let float_pixels: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
            for (i, (coord, _)) in chunk.iter().enumerate() {
                let slice_px = &float_pixels[i * tile_pixels..(i + 1) * tile_pixels];
                let u16_pixels: Vec<[u16; 4]> = slice_px
                    .iter()
                    .map(|px| {
                        [
                            f32_to_u16(px[0]),
                            f32_to_u16(px[1]),
                            f32_to_u16(px[2]),
                            f32_to_u16(px[3]),
                        ]
                    })
                    .collect();
                out_tiles.push((
                    *coord,
                    TileBuffer::from_raw_pixels(u16_pixels).expect("tile pixel count matches"),
                ));
            }
            drop(mapped);
            readback_buf.unmap();
        }

        Ok(out_tiles)
    }

    /// Dispatches brush dabs via GPU compute when non-empty (now supporting textures,
    /// elliptical roundness/rotation, wet edge, dilution, and binary mode).
    #[must_use]
    pub fn try_dispatch_brush_dabs_on_tile(
        &self,
        tile: &TileBuffer,
        coord: TileCoord,
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
    ) -> Option<TileBuffer> {
        if dabs.is_empty() {
            return None;
        }
        self.dispatch_brush_dabs_on_tile(tile, coord, dabs, erase, lock_alpha)
            .ok()
    }

    /// Runs watercolor Jacobi diffusion, paper-valley granulation, and coffee-ring backrun
    /// on premultiplied linear RGBA buffers via GPU compute.
    #[allow(clippy::too_many_arguments)]
    pub fn diffuse_watercolor_buffers(
        &self,
        color: &mut [[f32; 4]],
        wetness: &mut [f32],
        paper_height: &[f32],
        width: u32,
        height: u32,
        params: &saier_brush::MediaPhysicsParams,
        lock_alpha: bool,
    ) -> Result<(), GpuError> {
        self.media_pipelines.diffuse_watercolor_buffers(
            &self.device,
            &self.queue,
            color,
            wetness,
            paper_height,
            width,
            height,
            params,
            lock_alpha,
        )
    }

    /// Applies directional Sobel-normal + Blinn-Phong impasto relief shading onto a premultiplied
    /// linear RGBA buffer via GPU compute.
    pub fn apply_impasto_relief_buffer(
        &self,
        color: &mut [[f32; 4]],
        width: u32,
        height: u32,
        height_map: &[f32],
        gloss_map: &[f32],
        lighting: saier_scene::ImpastoLighting,
    ) -> Result<(), GpuError> {
        self.media_pipelines.apply_impasto_relief_buffer(
            &self.device,
            &self.queue,
            color,
            width,
            height,
            height_map,
            gloss_map,
            lighting,
        )
    }

    /// Creates a [`PresentRenderer`] targeting `surface_format` for the interactive viewport.
    ///
    /// Canvases exceeding [`TILED_CANVAS_THRESHOLD`] or `max_texture_dimension_2d` automatically use
    /// the bounded physical GPU [`TileAtlas`] + page-table pipeline up to [`MAX_TILED_CANVAS_DIM`].
    pub fn create_present_renderer(
        &self,
        surface_format: wgpu::TextureFormat,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<PresentRenderer, GpuError> {
        let w = canvas_width.max(1);
        let h = canvas_height.max(1);
        let max_dim = self.max_texture_dimension_2d();
        let tiled =
            w > TILED_CANVAS_THRESHOLD || h > TILED_CANVAS_THRESHOLD || w > max_dim || h > max_dim;
        if w > MAX_TILED_CANVAS_DIM || h > MAX_TILED_CANVAS_DIM {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width: w,
                height: h,
                max_dim: MAX_TILED_CANVAS_DIM,
            });
        }
        Ok(PresentRenderer::new_with_options(
            &self.device,
            &self.queue,
            surface_format,
            w,
            h,
            tiled,
            false,
            TileAtlasBudget::default(),
        ))
    }

    /// Creates a [`PresentRenderer`] explicitly running in tiled physical-atlas mode with `budget`.
    pub fn create_tiled_present_renderer(
        &self,
        surface_format: wgpu::TextureFormat,
        canvas_width: u32,
        canvas_height: u32,
        budget: TileAtlasBudget,
    ) -> Result<PresentRenderer, GpuError> {
        let w = canvas_width.max(1);
        let h = canvas_height.max(1);
        if w > MAX_TILED_CANVAS_DIM || h > MAX_TILED_CANVAS_DIM {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width: w,
                height: h,
                max_dim: MAX_TILED_CANVAS_DIM,
            });
        }
        Ok(PresentRenderer::new_with_options(
            &self.device,
            &self.queue,
            surface_format,
            w,
            h,
            true,
            true,
            budget,
        ))
    }
}

/// Returns the full mip chain level count for a `width x height` texture (`>= 1`).
#[must_use]
pub fn mip_level_count_for_size(width: u32, height: u32) -> u32 {
    (32 - width.max(height).max(1).leading_zeros()).max(1)
}

/// Returns the dimensions of mip `level` for a `width x height` base texture.
#[must_use]
pub fn mip_dimensions(width: u32, height: u32, level: u32) -> (u32, u32) {
    ((width >> level).max(1), (height >> level).max(1))
}

fn propagate_axis_range(a0: u32, a1: u32, src_n: u32, dst_n: u32) -> (u32, u32) {
    if src_n <= 1 || dst_n <= 1 {
        return (0, dst_n.max(1));
    }
    if src_n == dst_n * 2 {
        let n0 = a0 / 2;
        let n1 = a1.div_ceil(2).min(dst_n).max(n0 + 1);
        (n0, n1)
    } else {
        let n0 = a0.saturating_sub(2) / 2;
        let n1 = ((a1.saturating_sub(1)) / 2 + 1).min(dst_n).max(n0 + 1);
        (n0, n1)
    }
}

/// Propagates an exclusive `[x0, y0, x1, y1]` dirty texel rect from `src_w x src_h` to `dst_w x dst_h`.
#[must_use]
pub fn propagate_dirty_mip_rect(
    rect: [u32; 4],
    src_w: u32,
    src_h: u32,
    dst_w: u32,
    dst_h: u32,
) -> [u32; 4] {
    let [x0, y0, x1, y1] = rect;
    let (nx0, nx1) = propagate_axis_range(x0, x1, src_w, dst_w);
    let (ny0, ny1) = propagate_axis_range(y0, y1, src_h, dst_h);
    [nx0, ny0, nx1, ny1]
}

/// Coalesces overlapping or edge-touching `[x0, y0, x1, y1]` rects while keeping disjoint rects separate.
pub fn coalesce_overlapping_rects(rects: &mut Vec<[u32; 4]>) {
    let mut changed = true;
    while changed {
        changed = false;
        let mut i = 0;
        while i < rects.len() {
            let mut j = i + 1;
            while j < rects.len() {
                let [ax0, ay0, ax1, ay1] = rects[i];
                let [bx0, by0, bx1, by1] = rects[j];
                if ax0 <= bx1 && bx0 <= ax1 && ay0 <= by1 && by0 <= ay1 {
                    rects[i] = [ax0.min(bx0), ay0.min(by0), ax1.max(bx1), ay1.max(by1)];
                    rects.swap_remove(j);
                    changed = true;
                } else {
                    j += 1;
                }
            }
            i += 1;
        }
    }
}

/// LOD bias applied in `canvas_present.wgsl` before sampling mipmaps.
pub const MIP_LOD_BIAS: f32 = 0.65;

/// Computes the physical pixel zoom factor from logical `uniforms` and render-target dimensions.
#[must_use]
pub fn effective_physical_zoom(uniforms: &PresentUniforms, target_w: u32, target_h: u32) -> f32 {
    let dpr_x = (target_w.max(1) as f32) / uniforms.viewport_size[0].max(1.0);
    let dpr_y = (target_h.max(1) as f32) / uniforms.viewport_size[1].max(1.0);
    uniforms.zoom.max(0.01) * dpr_x.min(dpr_y).max(1e-4)
}

/// Returns the inclusive visible document tile range `(min_tx, min_ty, max_tx, max_ty)`
/// for `uniforms` over a `canvas_w x canvas_h` canvas.
#[must_use]
pub fn visible_tile_range(
    uniforms: &PresentUniforms,
    canvas_w: u32,
    canvas_h: u32,
    pad_tiles: u32,
) -> Option<(u32, u32, u32, u32)> {
    compute_visible_tile_range(
        uniforms.viewport_size,
        canvas_w,
        canvas_h,
        uniforms.pan,
        uniforms.zoom,
        uniforms.rotation_rad,
        uniforms.flip_h != 0,
        pad_tiles,
    )
}

/// Returns `true` when the active viewport scale samples mip level `> 0` in `canvas_present.wgsl`.
#[must_use]
pub fn viewport_samples_nonzero_mip(
    uniforms: &PresentUniforms,
    target_w: u32,
    target_h: u32,
) -> bool {
    let phys_zoom = effective_physical_zoom(uniforms, target_w, target_h);
    (1.0 / phys_zoom.max(1e-4)).log2() > MIP_LOD_BIAS
}

fn dabs_dirty_bounds(dabs: &[GpuLiveDab], canvas_w: u32, canvas_h: u32) -> Option<[u32; 4]> {
    if dabs.is_empty() || canvas_w == 0 || canvas_h == 0 {
        return None;
    }
    let mut min_x = f32::INFINITY;
    let mut min_y = f32::INFINITY;
    let mut max_x = f32::NEG_INFINITY;
    let mut max_y = f32::NEG_INFINITY;
    for d in dabs {
        let mul = if d.rotation.abs() > 1e-4 { 1.45 } else { 1.0 };
        let ext = d.radius.max(0.5) * mul + 2.0;
        min_x = min_x.min(d.x - ext);
        min_y = min_y.min(d.y - ext);
        max_x = max_x.max(d.x + ext);
        max_y = max_y.max(d.y + ext);
    }
    let x0 = (min_x.floor() as i32).clamp(0, canvas_w as i32) as u32;
    let y0 = (min_y.floor() as i32).clamp(0, canvas_h as i32) as u32;
    let x1 = (max_x.ceil() as i32).clamp(0, canvas_w as i32) as u32;
    let y1 = (max_y.ceil() as i32).clamp(0, canvas_h as i32) as u32;
    (x1 > x0 && y1 > y0).then_some([x0, y0, x1, y1])
}

static PREMUL_SRGB_LUT: std::sync::OnceLock<Box<[u8; 65536]>> = std::sync::OnceLock::new();

#[inline]
fn premultiply_srgb_lut() -> &'static [u8; 65536] {
    PREMUL_SRGB_LUT.get_or_init(|| {
        let mut lut = vec![0u8; 65536].into_boxed_slice();
        for a in 0..=255usize {
            let af = (a as f32) / 255.0;
            let row = a << 8;
            for c in 0..=255usize {
                lut[row | c] = if a == 255 {
                    c as u8
                } else if a == 0 {
                    0
                } else {
                    linear_to_srgb_u8(srgb_u8_to_linear(c as u8) * af)
                };
            }
        }
        lut.try_into().expect("LUT length matches 65536")
    })
}

fn premultiply_srgb_rgba8(rgba: &[u8], out: &mut Vec<u8>) {
    out.clear();
    out.resize(rgba.len(), 0);
    let lut = premultiply_srgb_lut();
    let convert_slice = |src_bytes: &[u8], dst_bytes: &mut [u8]| {
        for (src, dst) in src_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dst_bytes.as_chunks_mut::<4>().0.iter_mut())
        {
            let a = src[3];
            if a == 255 {
                *dst = *src;
            } else if a == 0 {
                *dst = [0, 0, 0, 0];
            } else {
                let row = usize::from(a) << 8;
                *dst = [
                    lut[row | usize::from(src[0])],
                    lut[row | usize::from(src[1])],
                    lut[row | usize::from(src[2])],
                    a,
                ];
            }
        }
    };
    if rgba.len() >= 1_048_576 {
        let threads = std::thread::available_parallelism()
            .map_or(1, |n| n.get())
            .min(8);
        if threads > 1 {
            let pixels = rgba.len() / 4;
            let chunk_bytes = pixels.div_ceil(threads) * 4;
            std::thread::scope(|s| {
                for (src_chunk, dst_chunk) in
                    rgba.chunks(chunk_bytes).zip(out.chunks_mut(chunk_bytes))
                {
                    s.spawn(move || convert_slice(src_chunk, dst_chunk));
                }
            });
            return;
        }
    }
    convert_slice(rgba, out);
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct MipDispatchParams {
    src_size: [u32; 2],
    dst_size: [u32; 2],
    dirty_origin: [u32; 2],
    dirty_size: [u32; 2],
}

struct MipmappedLayerTexture {
    texture: wgpu::Texture,
    full_view: wgpu::TextureView,
    mip_read_views: Vec<wgpu::TextureView>,
    #[allow(dead_code)]
    mip_write_views: Vec<wgpu::TextureView>,
    downsample_bgs: Vec<wgpu::BindGroup>,
    dirty_mip0_rects: Vec<[u32; 4]>,
}

impl MipmappedLayerTexture {
    fn new(
        device: &wgpu::Device,
        label: &str,
        is_srgb_layer: bool,
        mipmap_tex_bgl: &wgpu::BindGroupLayout,
        w: u32,
        h: u32,
    ) -> Self {
        let mip_count = mip_level_count_for_size(w, h);
        let (base_format, read_view_format, usage, view_formats): (
            wgpu::TextureFormat,
            Option<wgpu::TextureFormat>,
            wgpu::TextureUsages,
            &[wgpu::TextureFormat],
        ) = if is_srgb_layer {
            (
                wgpu::TextureFormat::Rgba8Unorm,
                Some(wgpu::TextureFormat::Rgba8UnormSrgb),
                wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::STORAGE_BINDING,
                &[wgpu::TextureFormat::Rgba8UnormSrgb],
            )
        } else {
            (
                wgpu::TextureFormat::Rgba16Float,
                None,
                wgpu::TextureUsages::TEXTURE_BINDING
                    | wgpu::TextureUsages::COPY_DST
                    | wgpu::TextureUsages::RENDER_ATTACHMENT
                    | wgpu::TextureUsages::STORAGE_BINDING,
                &[],
            )
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: base_format,
            usage,
            view_formats,
            texture_binding_view_dimension: None,
        });
        let (read_usage, write_usage) = if is_srgb_layer {
            (
                Some(wgpu::TextureUsages::TEXTURE_BINDING),
                Some(wgpu::TextureUsages::STORAGE_BINDING),
            )
        } else {
            (None, Some(wgpu::TextureUsages::STORAGE_BINDING))
        };
        let full_view = texture.create_view(&wgpu::TextureViewDescriptor {
            format: read_view_format,
            usage: read_usage,
            ..Default::default()
        });
        let mut mip_read_views = Vec::with_capacity(mip_count as usize);
        let mut mip_write_views = Vec::with_capacity(mip_count as usize);
        for level in 0..mip_count {
            mip_read_views.push(texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some(&format!("{label}-mip-read-{level}")),
                format: read_view_format,
                usage: read_usage,
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            }));
            mip_write_views.push(texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some(&format!("{label}-mip-write-{level}")),
                format: Some(base_format),
                usage: write_usage,
                base_mip_level: level,
                mip_level_count: Some(1),
                ..Default::default()
            }));
        }
        let mut downsample_bgs = Vec::with_capacity(mip_count.saturating_sub(1) as usize);
        for level in 0..mip_count.saturating_sub(1) as usize {
            let bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&format!("{label}-mip-bg-{level}")),
                layout: mipmap_tex_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&mip_read_views[level]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&mip_write_views[level + 1]),
                    },
                ],
            });
            downsample_bgs.push(bg);
        }
        Self {
            texture,
            full_view,
            mip_read_views,
            mip_write_views,
            downsample_bgs,
            dirty_mip0_rects: Vec::new(),
        }
    }

    fn mark_full_dirty(&mut self, w: u32, h: u32) {
        self.dirty_mip0_rects.clear();
        self.dirty_mip0_rects.push([0, 0, w.max(1), h.max(1)]);
    }

    fn mark_dirty_rect(
        &mut self,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        canvas_w: u32,
        canvas_h: u32,
    ) {
        if width == 0 || height == 0 || x >= canvas_w || y >= canvas_h {
            return;
        }
        let x0 = x;
        let y0 = y;
        let x1 = x.saturating_add(width).min(canvas_w);
        let y1 = y.saturating_add(height).min(canvas_h);
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.dirty_mip0_rects.push([x0, y0, x1, y1]);
        coalesce_overlapping_rects(&mut self.dirty_mip0_rects);
        if self.dirty_mip0_rects.len() > 64 {
            let mut merged = self.dirty_mip0_rects[0];
            for &[rx0, ry0, rx1, ry1] in &self.dirty_mip0_rects[1..] {
                merged = [
                    merged[0].min(rx0),
                    merged[1].min(ry0),
                    merged[2].max(rx1),
                    merged[3].max(ry1),
                ];
            }
            self.dirty_mip0_rects.clear();
            self.dirty_mip0_rects.push(merged);
        }
    }

    fn has_dirty_mips(&self) -> bool {
        !self.dirty_mip0_rects.is_empty() && !self.downsample_bgs.is_empty()
    }

    fn collect_dirty_dispatches(
        &mut self,
        canvas_w: u32,
        canvas_h: u32,
        out: &mut Vec<(usize, MipDispatchParams)>,
    ) {
        let mut rects = std::mem::take(&mut self.dirty_mip0_rects);
        if rects.is_empty() || self.downsample_bgs.is_empty() {
            return;
        }
        for level in 0..self.downsample_bgs.len() {
            let (sw, sh) = mip_dimensions(canvas_w, canvas_h, level as u32);
            let (dw, dh) = mip_dimensions(canvas_w, canvas_h, (level + 1) as u32);
            for r in &mut rects {
                *r = propagate_dirty_mip_rect(*r, sw, sh, dw, dh);
            }
            coalesce_overlapping_rects(&mut rects);
            for &[x0, y0, x1, y1] in &rects {
                let rw = x1.saturating_sub(x0);
                let rh = y1.saturating_sub(y0);
                if rw > 0 && rh > 0 {
                    out.push((
                        level,
                        MipDispatchParams {
                            src_size: [sw, sh],
                            dst_size: [dw, dh],
                            dirty_origin: [x0, y0],
                            dirty_size: [rw, rh],
                        },
                    ));
                }
            }
        }
    }
}

struct PhysicalAtlasGpu {
    enabled: bool,
    slot_count: u32,
    texture: wgpu::Texture,
    array_view: wgpu::TextureView,
    mip0_array_write_view: wgpu::TextureView,
    mip_read_views: Vec<Vec<wgpu::TextureView>>,
    mip_write_views: Vec<Vec<wgpu::TextureView>>,
    slot_mip_bgs: Vec<Option<Vec<wgpu::BindGroup>>>,
    dirty_slots: Vec<u32>,
    page_table_buf: wgpu::Buffer,
    page_table_cap: usize,
    manager: PhysicalTileAtlas,
    mip_count: u32,
    tile_pad_scratch: Vec<u8>,
}

impl PhysicalAtlasGpu {
    fn new(
        device: &wgpu::Device,
        enabled: bool,
        canvas_w: u32,
        canvas_h: u32,
        budget: TileAtlasBudget,
    ) -> Self {
        let max_layers = device.limits().max_texture_array_layers.max(1);
        let slot_count = if enabled {
            budget.max_slots.clamp(1, max_layers)
        } else {
            1
        };
        let tex_dim = if enabled { ATLAS_TILE_SIZE } else { 1 };
        let mip_count = if enabled {
            mip_level_count_for_size(ATLAS_TILE_SIZE, ATLAS_TILE_SIZE)
        } else {
            1
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("saier-physical-tile-atlas"),
            size: wgpu::Extent3d {
                width: tex_dim,
                height: tex_dim,
                depth_or_array_layers: slot_count,
            },
            mip_level_count: mip_count,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba8Unorm,
            usage: wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST
                | wgpu::TextureUsages::STORAGE_BINDING,
            view_formats: &[wgpu::TextureFormat::Rgba8UnormSrgb],
            texture_binding_view_dimension: None,
        });
        let array_view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("saier-physical-tile-atlas-view"),
            format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
            base_array_layer: 0,
            array_layer_count: Some(slot_count),
            ..Default::default()
        });
        let mip0_array_write_view = texture.create_view(&wgpu::TextureViewDescriptor {
            label: Some("saier-physical-tile-atlas-mip0-write"),
            format: Some(wgpu::TextureFormat::Rgba8Unorm),
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
            base_mip_level: 0,
            mip_level_count: Some(1),
            base_array_layer: 0,
            array_layer_count: Some(slot_count),
            ..Default::default()
        });
        let manager = if enabled {
            PhysicalTileAtlas::new(slot_count, canvas_w, canvas_h)
        } else {
            PhysicalTileAtlas::new(1, 1, 1)
        };
        let (gx, gy) = manager.grid_size();
        let entries = ((gx as usize) * (gy as usize)).max(1);
        let init_pt = vec![PAGE_TABLE_UNMAPPED; entries];
        let page_table_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-tile-page-table"),
            contents: bytemuck::cast_slice(&init_pt),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        });
        Self {
            enabled,
            slot_count,
            texture,
            array_view,
            mip0_array_write_view,
            mip_read_views: vec![Vec::new(); slot_count as usize],
            mip_write_views: vec![Vec::new(); slot_count as usize],
            slot_mip_bgs: vec![None; slot_count as usize],
            dirty_slots: Vec::new(),
            page_table_buf,
            page_table_cap: entries,
            manager,
            mip_count,
            tile_pad_scratch: if enabled {
                vec![0u8; (ATLAS_TILE_SIZE as usize) * (ATLAS_TILE_SIZE as usize) * 4]
            } else {
                Vec::new()
            },
        }
    }

    fn ensure_slot_mip_bgs(
        &mut self,
        device: &wgpu::Device,
        mipmap_tex_bgl_srgb: &wgpu::BindGroupLayout,
        slot: u32,
    ) {
        let s = slot as usize;
        if s >= self.slot_mip_bgs.len() || self.slot_mip_bgs[s].is_some() || self.mip_count <= 1 {
            return;
        }
        let mut read_views = Vec::with_capacity(self.mip_count as usize);
        let mut write_views = Vec::with_capacity(self.mip_count as usize);
        for level in 0..self.mip_count {
            read_views.push(self.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some(&format!("saier-atlas-s{slot}-mip-read-{level}")),
                format: Some(wgpu::TextureFormat::Rgba8UnormSrgb),
                dimension: Some(wgpu::TextureViewDimension::D2),
                usage: Some(wgpu::TextureUsages::TEXTURE_BINDING),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: slot,
                array_layer_count: Some(1),
                aspect: wgpu::TextureAspect::All,
                swizzle: wgpu::TextureComponentSwizzle::default(),
            }));
            write_views.push(self.texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some(&format!("saier-atlas-s{slot}-mip-write-{level}")),
                format: Some(wgpu::TextureFormat::Rgba8Unorm),
                dimension: Some(wgpu::TextureViewDimension::D2),
                usage: Some(wgpu::TextureUsages::STORAGE_BINDING),
                base_mip_level: level,
                mip_level_count: Some(1),
                base_array_layer: slot,
                array_layer_count: Some(1),
                aspect: wgpu::TextureAspect::All,
                swizzle: wgpu::TextureComponentSwizzle::default(),
            }));
        }
        let mut bgs = Vec::with_capacity((self.mip_count - 1) as usize);
        for level in 0..(self.mip_count - 1) as usize {
            bgs.push(device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some(&format!("saier-atlas-s{slot}-mip-bg-{level}")),
                layout: mipmap_tex_bgl_srgb,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: wgpu::BindingResource::TextureView(&read_views[level]),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&write_views[level + 1]),
                    },
                ],
            }));
        }
        self.mip_read_views[s] = read_views;
        self.mip_write_views[s] = write_views;
        self.slot_mip_bgs[s] = Some(bgs);
    }

    fn flush_page_table(&mut self, queue: &wgpu::Queue) {
        if let Some(pt) = self.manager.take_page_table_if_dirty() {
            queue.write_buffer(&self.page_table_buf, 0, bytemuck::cast_slice(pt));
        }
    }
}

/// Interactive canvas viewport renderer compositing committed canvas + GPU live stroke + Active Overlay + AI Proposal.
pub struct PresentRenderer {
    device: wgpu::Device,
    pipeline: wgpu::RenderPipeline,
    mipmap_tex_bgl_srgb: wgpu::BindGroupLayout,
    mipmap_tex_bgl_f16: wgpu::BindGroupLayout,
    mipmap_params_bgl: wgpu::BindGroupLayout,
    mipmap_srgb_pipeline: wgpu::ComputePipeline,
    mipmap_f16_pipeline: wgpu::ComputePipeline,
    mip_dispatch_buf: wgpu::Buffer,
    mip_dispatch_bg: wgpu::BindGroup,
    mip_dispatch_stride: usize,
    mip_dispatch_cap: usize,
    mip_dispatch_staging: Vec<u8>,
    uniform_buf: wgpu::Buffer,
    last_uniforms: PresentUniforms,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    surface_format: wgpu::TextureFormat,
    surface_is_srgb: bool,
    bind_group: wgpu::BindGroup,
    committed_tex: MipmappedLayerTexture,
    overlay_tex: MipmappedLayerTexture,
    proposal_tex: MipmappedLayerTexture,
    live_stroke: MipmappedLayerTexture,
    live_stroke_bounds: Option<[u32; 4]>,
    live_dab_pipeline: wgpu::RenderPipeline,
    live_dab_uniform_buf: wgpu::Buffer,
    live_dab_bgl: wgpu::BindGroupLayout,
    live_dab_bg: wgpu::BindGroup,
    live_dab_instance_buf: wgpu::Buffer,
    live_dab_instance_cap: usize,
    live_dummy_view: wgpu::TextureView,
    live_tip_tex: Option<(wgpu::Texture, wgpu::TextureView, u32, u32, u64)>,
    live_paper_tex: Option<(wgpu::Texture, wgpu::TextureView, u32, u32, u64)>,
    live_dual_tip_tex: Option<(wgpu::Texture, wgpu::TextureView, u32, u32, u64)>,
    live_has_tip: u32,
    live_has_paper: u32,
    live_has_dual_tip: u32,
    live_tip_size: [u32; 2],
    live_paper_size: [u32; 2],
    live_dual_tip_size: [u32; 2],
    live_stroke_has_content: bool,
    canvas_width: u32,
    canvas_height: u32,
    layer_width: u32,
    layer_height: u32,
    forced_tiled: bool,
    atlas_budget: TileAtlasBudget,
    physical_atlas: PhysicalAtlasGpu,
    upload_scratch: Vec<u8>,
    atlas: TileAtlasManager,
    dirty_tile_uploads: u64,
    color_mgmt: GpuColorManagement,
    clear_color_srgb: [f32; 4],
}

struct PresentLayerTextures {
    committed_tex: MipmappedLayerTexture,
    overlay_tex: MipmappedLayerTexture,
    proposal_tex: MipmappedLayerTexture,
    live_stroke: MipmappedLayerTexture,
}

impl PresentRenderer {
    fn create_layer_textures(
        device: &wgpu::Device,
        mipmap_tex_bgl_srgb: &wgpu::BindGroupLayout,
        mipmap_tex_bgl_f16: &wgpu::BindGroupLayout,
        w: u32,
        h: u32,
    ) -> PresentLayerTextures {
        let committed_tex = MipmappedLayerTexture::new(
            device,
            "saier-committed-tex",
            true,
            mipmap_tex_bgl_srgb,
            w,
            h,
        );
        let overlay_tex = MipmappedLayerTexture::new(
            device,
            "saier-overlay-tex",
            true,
            mipmap_tex_bgl_srgb,
            1,
            1,
        );
        let proposal_tex = MipmappedLayerTexture::new(
            device,
            "saier-proposal-tex",
            true,
            mipmap_tex_bgl_srgb,
            1,
            1,
        );
        let live_stroke = MipmappedLayerTexture::new(
            device,
            "saier-live-stroke-tex",
            false,
            mipmap_tex_bgl_f16,
            1,
            1,
        );
        PresentLayerTextures {
            committed_tex,
            overlay_tex,
            proposal_tex,
            live_stroke,
        }
    }

    fn create_bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        layers: &PresentLayerTextures,
        physical_atlas: &PhysicalAtlasGpu,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-present-bg"),
            layout: bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&layers.committed_tex.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&layers.overlay_tex.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&layers.proposal_tex.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&layers.live_stroke.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&physical_atlas.array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: physical_atlas.page_table_buf.as_entire_binding(),
                },
            ],
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn new_with_options(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        canvas_width: u32,
        canvas_height: u32,
        tiled: bool,
        forced_tiled: bool,
        atlas_budget: TileAtlasBudget,
    ) -> Self {
        let w = canvas_width.max(1);
        let h = canvas_height.max(1);
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        let tiled = tiled || w > max_dim || h > max_dim;
        let (layer_w, layer_h) = if tiled {
            compute_overview_dimensions(w, h, max_dim)
        } else {
            (w, h)
        };
        let surface_is_srgb = surface_format.has_srgb_suffix();

        // Layer textures store premultiplied sRGB bytes under Rgba8Unorm + Rgba8UnormSrgb view
        // so hardware textureLoad/sampling decodes to linear while compute writes via Rgba8Unorm storage view.
        let create_mipmap_tex_bgl = |label: &str, storage_format: wgpu::TextureFormat| {
            device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
                label: Some(label),
                entries: &[
                    wgpu::BindGroupLayoutEntry {
                        binding: 0,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::Texture {
                            sample_type: wgpu::TextureSampleType::Float { filterable: false },
                            view_dimension: wgpu::TextureViewDimension::D2,
                            multisampled: false,
                        },
                        count: None,
                    },
                    wgpu::BindGroupLayoutEntry {
                        binding: 1,
                        visibility: wgpu::ShaderStages::COMPUTE,
                        ty: wgpu::BindingType::StorageTexture {
                            access: wgpu::StorageTextureAccess::WriteOnly,
                            format: storage_format,
                            view_dimension: wgpu::TextureViewDimension::D2,
                        },
                        count: None,
                    },
                ],
            })
        };
        let mipmap_tex_bgl_srgb =
            create_mipmap_tex_bgl("saier-mipmap-tex-bgl-srgb", wgpu::TextureFormat::Rgba8Unorm);
        let mipmap_tex_bgl_f16 =
            create_mipmap_tex_bgl("saier-mipmap-tex-bgl-f16", wgpu::TextureFormat::Rgba16Float);
        let mipmap_params_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-mipmap-params-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::COMPUTE,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: std::num::NonZeroU64::new(
                        std::mem::size_of::<MipDispatchParams>() as u64,
                    ),
                },
                count: None,
            }],
        });

        let mipmap_srgb_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-mipmap-downsample-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/mipmap_downsample.wgsl"),
                )
                .into(),
            ),
        });
        let mipmap_srgb_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-mipmap-srgb-pipeline-layout"),
            bind_group_layouts: &[Some(&mipmap_tex_bgl_srgb), Some(&mipmap_params_bgl)],
            immediate_size: 0,
        });
        let mipmap_srgb_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-mipmap-srgb-compute-pipeline"),
                layout: Some(&mipmap_srgb_layout),
                module: &mipmap_srgb_shader,
                entry_point: Some("cs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });

        let mipmap_f16_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-mipmap-downsample-f16-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                include_str!("shaders/mipmap_downsample_f16.wgsl").into(),
            ),
        });
        let mipmap_f16_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-mipmap-f16-pipeline-layout"),
            bind_group_layouts: &[Some(&mipmap_tex_bgl_f16), Some(&mipmap_params_bgl)],
            immediate_size: 0,
        });
        let mipmap_f16_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-mipmap-f16-compute-pipeline"),
                layout: Some(&mipmap_f16_layout),
                module: &mipmap_f16_shader,
                entry_point: Some("cs_main"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });

        let mip_dispatch_stride =
            (device.limits().min_uniform_buffer_offset_alignment as usize).max(256);
        let mip_dispatch_cap = 128usize;
        let mip_dispatch_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-mipmap-dispatch-params"),
            size: (mip_dispatch_stride * mip_dispatch_cap) as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mip_dispatch_bg =
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("saier-mipmap-dispatch-bg"),
                layout: &mipmap_params_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &mip_dispatch_buf,
                        offset: 0,
                        size: std::num::NonZeroU64::new(
                            std::mem::size_of::<MipDispatchParams>() as u64
                        ),
                    }),
                }],
            });

        // Newly created wgpu textures are zero-initialized; defer all `queue.write_*`
        // uploads until `PresentFrame::begin_frame()` acquires a swapchain drawable.
        let layers = Self::create_layer_textures(
            device,
            &mipmap_tex_bgl_srgb,
            &mipmap_tex_bgl_f16,
            layer_w,
            layer_h,
        );
        let physical_atlas = PhysicalAtlasGpu::new(device, tiled, w, h, atlas_budget);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("saier-canvas-sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            address_mode_w: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            ..Default::default()
        });

        let uniforms = PresentUniforms {
            viewport_size: [w as f32, h as f32],
            canvas_size: [w as f32, h as f32],
            pan: [0.0, 0.0],
            zoom: 1.0,
            proposal_opacity: 0.65,
            split_x: -1.0,
            show_proposal: 0,
            dark_theme: 1,
            rotation_rad: 0.0,
            flip_h: 0,
            show_grid: 0,
            surface_is_srgb: u32::from(surface_is_srgb),
            _pad1: 0,
        };
        let gpu_uniforms = Self::pack_gpu_uniforms(
            &uniforms,
            tiled,
            physical_atlas.manager.grid_size(),
            physical_atlas.mip_count,
            w,
            h,
            layer_w,
            layer_h,
            surface_is_srgb,
            &GpuColorManagement::default(),
        );
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-present-uniforms"),
            contents: bytemuck::bytes_of(&gpu_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-present-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 7,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });

        let bind_group = Self::create_bind_group(
            device,
            &bgl,
            &uniform_buf,
            &sampler,
            &layers,
            &physical_atlas,
        );

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-canvas-present-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/canvas_present.wgsl"),
                )
                .into(),
            ),
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-present-pipeline-layout"),
            bind_group_layouts: &[Some(&bgl)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("saier-present-pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let live_dab_uniforms = LiveDabUniforms {
            canvas_size: [w as f32, h as f32],
            tip_size: [1, 1],
            paper_size: [1, 1],
            has_tip: 0,
            has_paper: 0,
            dual_tip_size: [1, 1],
            has_dual_tip: 0,
            _pad: 0,
        };
        let live_dab_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-live-dab-uniforms"),
            contents: bytemuck::bytes_of(&live_dab_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let live_dab_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-live-dab-bgl"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let (_live_dummy_tex, live_dummy_view) =
            create_r8_texture(device, "saier-live-dab-dummy-r8", 1, 1);
        let live_dab_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-live-dab-bg"),
            layout: &live_dab_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: live_dab_uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&live_dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&live_dummy_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&live_dummy_view),
                },
            ],
        });
        let live_dab_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-live-dab-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/brush_tex_common.wgsl"),
                    "\n",
                    include_str!("shaders/live_dab.wgsl"),
                )
                .into(),
            ),
        });
        let live_dab_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-live-dab-pipeline-layout"),
            bind_group_layouts: &[Some(&live_dab_bgl)],
            immediate_size: 0,
        });
        let live_dab_instance_layout = wgpu::VertexBufferLayout {
            array_stride: std::mem::size_of::<GpuLiveDab>() as wgpu::BufferAddress,
            step_mode: wgpu::VertexStepMode::Instance,
            attributes: &[
                wgpu::VertexAttribute {
                    offset: 0,
                    shader_location: 0,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 16,
                    shader_location: 1,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 32,
                    shader_location: 2,
                    format: wgpu::VertexFormat::Float32x4,
                },
                wgpu::VertexAttribute {
                    offset: 48,
                    shader_location: 3,
                    format: wgpu::VertexFormat::Float32x3,
                },
                wgpu::VertexAttribute {
                    offset: 60,
                    shader_location: 4,
                    format: wgpu::VertexFormat::Uint32,
                },
                wgpu::VertexAttribute {
                    offset: 64,
                    shader_location: 5,
                    format: wgpu::VertexFormat::Float32x4,
                },
            ],
        };
        let live_dab_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("saier-live-dab-pipeline"),
            layout: Some(&live_dab_layout),
            vertex: wgpu::VertexState {
                module: &live_dab_shader,
                entry_point: Some("vs_main"),
                buffers: &[Some(live_dab_instance_layout)],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &live_dab_shader,
                entry_point: Some("fs_main"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: wgpu::TextureFormat::Rgba16Float,
                    blend: Some(wgpu::BlendState::PREMULTIPLIED_ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let live_dab_instance_cap = 1024usize;
        let live_dab_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-live-dab-instances"),
            size: (live_dab_instance_cap * std::mem::size_of::<GpuLiveDab>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            device: device.clone(),
            pipeline,
            mipmap_tex_bgl_srgb,
            mipmap_tex_bgl_f16,
            mipmap_params_bgl,
            mipmap_srgb_pipeline,
            mipmap_f16_pipeline,
            mip_dispatch_buf,
            mip_dispatch_bg,
            mip_dispatch_stride,
            mip_dispatch_cap,
            mip_dispatch_staging: Vec::new(),
            uniform_buf,
            last_uniforms: uniforms,
            bgl,
            sampler,
            surface_format,
            surface_is_srgb,
            bind_group,
            committed_tex: layers.committed_tex,
            overlay_tex: layers.overlay_tex,
            proposal_tex: layers.proposal_tex,
            live_stroke: layers.live_stroke,
            live_stroke_bounds: None,
            live_dab_pipeline,
            live_dab_uniform_buf,
            live_dab_bgl,
            live_dab_bg,
            live_dab_instance_buf,
            live_dab_instance_cap,
            live_dummy_view,
            live_tip_tex: None,
            live_paper_tex: None,
            live_dual_tip_tex: None,
            live_has_tip: 0,
            live_has_paper: 0,
            live_has_dual_tip: 0,
            live_tip_size: [1, 1],
            live_paper_size: [1, 1],
            live_dual_tip_size: [1, 1],
            live_stroke_has_content: false,
            canvas_width: w,
            canvas_height: h,
            layer_width: layer_w,
            layer_height: layer_h,
            forced_tiled,
            atlas_budget,
            physical_atlas,
            upload_scratch: Vec::new(),
            atlas: TileAtlasManager::new(1024),
            dirty_tile_uploads: 0,
            color_mgmt: GpuColorManagement::default(),
            clear_color_srgb: [0.09, 0.10, 0.12, 1.0],
        }
    }

    /// Updates color management configuration for this renderer.
    pub fn set_color_management(&mut self, cfg: GpuColorManagement) {
        self.color_mgmt = cfg;
    }

    #[allow(clippy::too_many_arguments)]
    fn pack_gpu_uniforms(
        uniforms: &PresentUniforms,
        tiled: bool,
        grid: (u32, u32),
        atlas_mip_count: u32,
        canvas_w: u32,
        canvas_h: u32,
        layer_w: u32,
        layer_h: u32,
        surface_is_srgb: bool,
        color_mgmt: &GpuColorManagement,
    ) -> PresentUniformsGpu {
        let ov_ratio = ((canvas_w.max(1) as f32) / (layer_w.max(1) as f32))
            .max((canvas_h.max(1) as f32) / (layer_h.max(1) as f32))
            .max(1.0);
        let atlas_lod_switch = if tiled && ov_ratio > 1.001 {
            ov_ratio.log2()
        } else {
            0.0
        };
        let work_to_output =
            working_to_output_matrix(color_mgmt.doc_gamut, color_mgmt.output_space);
        let work_to_srgb = gamut_to_gamut_matrix(color_mgmt.doc_gamut, ColorGamut::Srgb);
        let srgb_to_work = gamut_to_gamut_matrix(ColorGamut::Srgb, color_mgmt.doc_gamut);
        let proof_id = match color_mgmt.soft_proof.profile {
            SoftProofProfile::Off => 0u32,
            SoftProofProfile::JapanColor2001Coated => 1u32,
            SoftProofProfile::Fogra39Coated => 2u32,
            SoftProofProfile::SwopV2Coated => 3u32,
            SoftProofProfile::UncoatedNewsprint => 4u32,
        };
        let mut proof_flags = 0u32;
        if color_mgmt.soft_proof.gamut_warning {
            proof_flags |= 1;
        }
        if color_mgmt.soft_proof.simulate_paper_white {
            proof_flags |= 2;
        }
        if color_mgmt.soft_proof.rendering_intent == RenderingIntent::Perceptual {
            proof_flags |= 4;
        }
        let output_space_id = match color_mgmt.output_space {
            OutputColorSpace::Srgb => 0u32,
            OutputColorSpace::DisplayP3 => 1u32,
            OutputColorSpace::ExtendedSrgbLinear => 2u32,
        };
        let needs_xform = proof_id != 0
            || color_mgmt.soft_proof.gamut_warning
            || color_mgmt.output_space == OutputColorSpace::ExtendedSrgbLinear
            || !matches!(
                (color_mgmt.doc_gamut, color_mgmt.output_space),
                (ColorGamut::Srgb, OutputColorSpace::Srgb)
                    | (ColorGamut::DisplayP3, OutputColorSpace::DisplayP3)
            );
        PresentUniformsGpu {
            viewport_size: uniforms.viewport_size,
            canvas_size: uniforms.canvas_size,
            pan: uniforms.pan,
            zoom: uniforms.zoom,
            proposal_opacity: uniforms.proposal_opacity,
            split_x: uniforms.split_x,
            show_proposal: uniforms.show_proposal,
            dark_theme: uniforms.dark_theme,
            rotation_rad: uniforms.rotation_rad,
            flip_h: uniforms.flip_h,
            show_grid: uniforms.show_grid,
            surface_is_srgb: u32::from(surface_is_srgb),
            _pad1: 0,
            tile_atlas_meta: [
                u32::from(tiled),
                grid.0.max(1),
                grid.1.max(1),
                atlas_mip_count.max(1),
            ],
            overview_size: [layer_w.max(1) as f32, layer_h.max(1) as f32],
            atlas_lod_switch,
            _pad2: 0.0,
            work_to_output_row0: [
                work_to_output[0][0],
                work_to_output[0][1],
                work_to_output[0][2],
                0.0,
            ],
            work_to_output_row1: [
                work_to_output[1][0],
                work_to_output[1][1],
                work_to_output[1][2],
                0.0,
            ],
            work_to_output_row2: [
                work_to_output[2][0],
                work_to_output[2][1],
                work_to_output[2][2],
                0.0,
            ],
            work_to_srgb_row0: [
                work_to_srgb[0][0],
                work_to_srgb[0][1],
                work_to_srgb[0][2],
                0.0,
            ],
            work_to_srgb_row1: [
                work_to_srgb[1][0],
                work_to_srgb[1][1],
                work_to_srgb[1][2],
                0.0,
            ],
            work_to_srgb_row2: [
                work_to_srgb[2][0],
                work_to_srgb[2][1],
                work_to_srgb[2][2],
                0.0,
            ],
            srgb_to_work_row0: [
                srgb_to_work[0][0],
                srgb_to_work[0][1],
                srgb_to_work[0][2],
                0.0,
            ],
            srgb_to_work_row1: [
                srgb_to_work[1][0],
                srgb_to_work[1][1],
                srgb_to_work[1][2],
                0.0,
            ],
            srgb_to_work_row2: [
                srgb_to_work[2][0],
                srgb_to_work[2][1],
                srgb_to_work[2][2],
                0.0,
            ],
            color_meta: [
                proof_id,
                proof_flags,
                output_space_id,
                u32::from(needs_xform),
            ],
        }
    }

    #[must_use]
    pub const fn canvas_size(&self) -> (u32, u32) {
        (self.canvas_width, self.canvas_height)
    }

    #[must_use]
    pub const fn overview_size(&self) -> (u32, u32) {
        (self.layer_width, self.layer_height)
    }

    #[must_use]
    pub const fn is_tiled_atlas_mode(&self) -> bool {
        self.physical_atlas.enabled
    }

    #[must_use]
    pub fn physical_atlas_stats(&self) -> PhysicalTileAtlasStats {
        let mut ov_texels = 0u64;
        let mips = mip_level_count_for_size(self.layer_width, self.layer_height);
        for level in 0..mips {
            let (mw, mh) = mip_dimensions(self.layer_width, self.layer_height, level);
            ov_texels += u64::from(mw) * u64::from(mh);
        }
        self.physical_atlas.manager.stats(ov_texels * 4)
    }

    #[must_use]
    pub fn mip_level_count(&self) -> u32 {
        mip_level_count_for_size(self.canvas_width, self.canvas_height)
    }

    #[must_use]
    pub fn has_pending_dirty_mips(&self) -> bool {
        self.committed_tex.has_dirty_mips()
            || self.overlay_tex.has_dirty_mips()
            || self.proposal_tex.has_dirty_mips()
            || self.live_stroke.has_dirty_mips()
            || !self.physical_atlas.dirty_slots.is_empty()
    }

    fn flush_dirty_mipmaps(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
    ) {
        let mut c_dispatches = Vec::new();
        let mut o_dispatches = Vec::new();
        let mut p_dispatches = Vec::new();
        let mut l_dispatches = Vec::new();
        self.committed_tex.collect_dirty_dispatches(
            self.layer_width,
            self.layer_height,
            &mut c_dispatches,
        );
        self.overlay_tex.collect_dirty_dispatches(
            self.layer_width,
            self.layer_height,
            &mut o_dispatches,
        );
        self.proposal_tex.collect_dirty_dispatches(
            self.layer_width,
            self.layer_height,
            &mut p_dispatches,
        );
        self.live_stroke.collect_dirty_dispatches(
            self.layer_width,
            self.layer_height,
            &mut l_dispatches,
        );

        let dirty_slots = std::mem::take(&mut self.physical_atlas.dirty_slots);
        let mut atlas_slot_dispatches: Vec<(u32, usize, MipDispatchParams)> = Vec::new();
        if self.physical_atlas.enabled
            && !dirty_slots.is_empty()
            && self.physical_atlas.mip_count > 1
        {
            for &slot in &dirty_slots {
                self.physical_atlas
                    .ensure_slot_mip_bgs(device, &self.mipmap_tex_bgl_srgb, slot);
                for level in 0..(self.physical_atlas.mip_count - 1) as usize {
                    let (sw, sh) = mip_dimensions(ATLAS_TILE_SIZE, ATLAS_TILE_SIZE, level as u32);
                    let (dw, dh) =
                        mip_dimensions(ATLAS_TILE_SIZE, ATLAS_TILE_SIZE, (level + 1) as u32);
                    atlas_slot_dispatches.push((
                        slot,
                        level,
                        MipDispatchParams {
                            src_size: [sw, sh],
                            dst_size: [dw, dh],
                            dirty_origin: [0, 0],
                            dirty_size: [dw, dh],
                        },
                    ));
                }
            }
        }

        let total = c_dispatches.len()
            + o_dispatches.len()
            + p_dispatches.len()
            + l_dispatches.len()
            + atlas_slot_dispatches.len();
        if total == 0 {
            return;
        }

        if total > self.mip_dispatch_cap {
            let next_cap = total.next_power_of_two().max(128);
            self.mip_dispatch_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-mipmap-dispatch-params"),
                size: (self.mip_dispatch_stride * next_cap) as u64,
                usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.mip_dispatch_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("saier-mipmap-dispatch-bg"),
                layout: &self.mipmap_params_bgl,
                entries: &[wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                        buffer: &self.mip_dispatch_buf,
                        offset: 0,
                        size: std::num::NonZeroU64::new(
                            std::mem::size_of::<MipDispatchParams>() as u64
                        ),
                    }),
                }],
            });
            self.mip_dispatch_cap = next_cap;
        }

        let needed_bytes = total * self.mip_dispatch_stride;
        if self.mip_dispatch_staging.len() < needed_bytes {
            self.mip_dispatch_staging.resize(needed_bytes, 0);
        }
        let mut cursor = 0usize;
        for dispatches in [&c_dispatches, &o_dispatches, &p_dispatches, &l_dispatches] {
            for (_, params) in dispatches {
                let offset = cursor * self.mip_dispatch_stride;
                let src_bytes = bytemuck::bytes_of(params);
                self.mip_dispatch_staging[offset..offset + src_bytes.len()]
                    .copy_from_slice(src_bytes);
                cursor += 1;
            }
        }
        for (_, _, params) in &atlas_slot_dispatches {
            let offset = cursor * self.mip_dispatch_stride;
            let src_bytes = bytemuck::bytes_of(params);
            self.mip_dispatch_staging[offset..offset + src_bytes.len()].copy_from_slice(src_bytes);
            cursor += 1;
        }
        queue.write_buffer(
            &self.mip_dispatch_buf,
            0,
            &self.mip_dispatch_staging[..needed_bytes],
        );

        let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
            label: Some("saier-mipmap-downsample-compute"),
            timestamp_writes: None,
        });
        let mut dispatch_idx = 0usize;
        let stride = self.mip_dispatch_stride;
        if !c_dispatches.is_empty()
            || !o_dispatches.is_empty()
            || !p_dispatches.is_empty()
            || !atlas_slot_dispatches.is_empty()
        {
            pass.set_pipeline(&self.mipmap_srgb_pipeline);
            for (tex, dispatches) in [
                (&self.committed_tex, &c_dispatches),
                (&self.overlay_tex, &o_dispatches),
                (&self.proposal_tex, &p_dispatches),
            ] {
                for &(level, params) in dispatches {
                    let dyn_offset = (dispatch_idx * stride) as u32;
                    pass.set_bind_group(0, &tex.downsample_bgs[level], &[]);
                    pass.set_bind_group(1, &self.mip_dispatch_bg, &[dyn_offset]);
                    pass.dispatch_workgroups(
                        params.dirty_size[0].div_ceil(8),
                        params.dirty_size[1].div_ceil(8),
                        1,
                    );
                    dispatch_idx += 1;
                }
            }
            for &(slot, level, params) in &atlas_slot_dispatches {
                let dyn_offset = (dispatch_idx * stride) as u32;
                if let Some(Some(bgs)) = self.physical_atlas.slot_mip_bgs.get(slot as usize) {
                    pass.set_bind_group(0, &bgs[level], &[]);
                    pass.set_bind_group(1, &self.mip_dispatch_bg, &[dyn_offset]);
                    pass.dispatch_workgroups(
                        params.dirty_size[0].div_ceil(8),
                        params.dirty_size[1].div_ceil(8),
                        1,
                    );
                }
                dispatch_idx += 1;
            }
        }
        if !l_dispatches.is_empty() {
            pass.set_pipeline(&self.mipmap_f16_pipeline);
            for &(level, params) in &l_dispatches {
                let dyn_offset = (dispatch_idx * stride) as u32;
                pass.set_bind_group(0, &self.live_stroke.downsample_bgs[level], &[]);
                pass.set_bind_group(1, &self.mip_dispatch_bg, &[dyn_offset]);
                pass.dispatch_workgroups(
                    params.dirty_size[0].div_ceil(8),
                    params.dirty_size[1].div_ceil(8),
                    1,
                );
                dispatch_idx += 1;
            }
        }
    }

    /// Records dirty document sub-rects against the GPU [`TileAtlasManager`] for LRU telemetry.
    pub fn record_dirty_tiles(&mut self, dirty_rects: &[(u32, u32, u32, u32)]) {
        for &(x, y, width, height) in dirty_rects {
            if width == 0 || height == 0 {
                continue;
            }
            let min_tx = (x / TILE_SIZE) as i32;
            let max_tx = ((x + width - 1) / TILE_SIZE) as i32;
            let min_ty = (y / TILE_SIZE) as i32;
            let max_ty = ((y + height - 1) / TILE_SIZE) as i32;
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    self.dirty_tile_uploads = self.dirty_tile_uploads.saturating_add(1);
                    let _ = self.atlas.touch(
                        0,
                        TileCoord { x: tx, y: ty },
                        TileId(self.dirty_tile_uploads),
                    );
                }
            }
        }
    }

    #[must_use]
    pub fn atlas_resident_tiles(&self) -> usize {
        self.atlas.resident_count()
    }

    #[must_use]
    pub const fn dirty_tile_uploads(&self) -> u64 {
        self.dirty_tile_uploads
    }

    #[must_use]
    pub const fn live_stroke_has_content(&self) -> bool {
        self.live_stroke_has_content
    }

    #[doc(hidden)]
    #[must_use]
    pub fn allocated_layer_dimensions_for_test(&self) -> [(u32, u32); 4] {
        [
            (
                self.committed_tex.texture.width(),
                self.committed_tex.texture.height(),
            ),
            (
                self.overlay_tex.texture.width(),
                self.overlay_tex.texture.height(),
            ),
            (
                self.proposal_tex.texture.width(),
                self.proposal_tex.texture.height(),
            ),
            (
                self.live_stroke.texture.width(),
                self.live_stroke.texture.height(),
            ),
        ]
    }

    fn rebuild_present_bind_group(&mut self) {
        self.bind_group = self.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-present-bg"),
            layout: &self.bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&self.committed_tex.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&self.overlay_tex.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&self.proposal_tex.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&self.live_stroke.full_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::TextureView(&self.physical_atlas.array_view),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: self.physical_atlas.page_table_buf.as_entire_binding(),
                },
            ],
        });
    }

    fn ensure_overlay_allocated(&mut self) {
        if self.overlay_tex.texture.width() != self.layer_width
            || self.overlay_tex.texture.height() != self.layer_height
        {
            self.overlay_tex = MipmappedLayerTexture::new(
                &self.device,
                "saier-overlay-tex",
                true,
                &self.mipmap_tex_bgl_srgb,
                self.layer_width,
                self.layer_height,
            );
            self.rebuild_present_bind_group();
        }
    }

    fn ensure_proposal_allocated(&mut self) {
        if self.proposal_tex.texture.width() != self.layer_width
            || self.proposal_tex.texture.height() != self.layer_height
        {
            self.proposal_tex = MipmappedLayerTexture::new(
                &self.device,
                "saier-proposal-tex",
                true,
                &self.mipmap_tex_bgl_srgb,
                self.layer_width,
                self.layer_height,
            );
            self.rebuild_present_bind_group();
        }
    }

    fn shrink_proposal_placeholder(&mut self) {
        if (self.layer_width > 1 || self.layer_height > 1)
            && (self.proposal_tex.texture.width() > 1 || self.proposal_tex.texture.height() > 1)
        {
            self.proposal_tex = MipmappedLayerTexture::new(
                &self.device,
                "saier-proposal-tex",
                true,
                &self.mipmap_tex_bgl_srgb,
                1,
                1,
            );
            self.rebuild_present_bind_group();
        }
    }

    fn ensure_live_stroke_allocated(&mut self) {
        if self.live_stroke.texture.width() != self.layer_width
            || self.live_stroke.texture.height() != self.layer_height
        {
            self.live_stroke = MipmappedLayerTexture::new(
                &self.device,
                "saier-live-stroke-tex",
                false,
                &self.mipmap_tex_bgl_f16,
                self.layer_width,
                self.layer_height,
            );
            self.live_stroke_bounds = None;
            self.live_stroke_has_content = false;
            self.rebuild_present_bind_group();
        }
    }

    /// Recreates internal canvas textures and bind group when the document dimensions change.
    /// Returns `Ok(true)` if textures were recreated, `Ok(false)` if unchanged, or `Err` if bounds exceed device limits.
    fn resize_canvas_inner(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<bool, GpuError> {
        let w = canvas_width.max(1);
        let h = canvas_height.max(1);
        if w > MAX_TILED_CANVAS_DIM || h > MAX_TILED_CANVAS_DIM {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width: w,
                height: h,
                max_dim: MAX_TILED_CANVAS_DIM,
            });
        }
        if self.canvas_width == w && self.canvas_height == h {
            return Ok(false);
        }
        let max_dim = device.limits().max_texture_dimension_2d.max(1);
        let tiled = self.forced_tiled
            || w > TILED_CANVAS_THRESHOLD
            || h > TILED_CANVAS_THRESHOLD
            || w > max_dim
            || h > max_dim;
        let (layer_w, layer_h) = if tiled {
            compute_overview_dimensions(w, h, max_dim)
        } else {
            (w, h)
        };
        let layers = Self::create_layer_textures(
            device,
            &self.mipmap_tex_bgl_srgb,
            &self.mipmap_tex_bgl_f16,
            layer_w,
            layer_h,
        );
        if self.physical_atlas.enabled != tiled {
            self.physical_atlas = PhysicalAtlasGpu::new(device, tiled, w, h, self.atlas_budget);
        } else if tiled {
            self.physical_atlas.manager.resize_grid(w, h);
            self.physical_atlas.dirty_slots.clear();
            let (gx, gy) = self.physical_atlas.manager.grid_size();
            let needed = ((gx as usize) * (gy as usize)).max(1);
            if needed > self.physical_atlas.page_table_cap {
                let init_pt = vec![PAGE_TABLE_UNMAPPED; needed];
                self.physical_atlas.page_table_buf =
                    device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                        label: Some("saier-tile-page-table"),
                        contents: bytemuck::cast_slice(&init_pt),
                        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
                    });
                self.physical_atlas.page_table_cap = needed;
            }
        }
        let bind_group = Self::create_bind_group(
            device,
            &self.bgl,
            &self.uniform_buf,
            &self.sampler,
            &layers,
            &self.physical_atlas,
        );
        let live_dab_uniforms = LiveDabUniforms {
            canvas_size: [w as f32, h as f32],
            tip_size: self.live_tip_size,
            paper_size: self.live_paper_size,
            has_tip: self.live_has_tip,
            has_paper: self.live_has_paper,
            dual_tip_size: self.live_dual_tip_size,
            has_dual_tip: self.live_has_dual_tip,
            _pad: 0,
        };
        queue.write_buffer(
            &self.live_dab_uniform_buf,
            0,
            bytemuck::bytes_of(&live_dab_uniforms),
        );
        self.committed_tex = layers.committed_tex;
        self.overlay_tex = layers.overlay_tex;
        self.proposal_tex = layers.proposal_tex;
        self.live_stroke = layers.live_stroke;
        self.live_stroke_bounds = None;
        self.live_stroke_has_content = false;
        self.bind_group = bind_group;
        self.canvas_width = w;
        self.canvas_height = h;
        self.layer_width = layer_w;
        self.layer_height = layer_h;
        Ok(true)
    }

    fn upload_committed_tile_inner(
        &mut self,
        queue: &wgpu::Queue,
        tx: u32,
        ty: u32,
        valid_w: u32,
        valid_h: u32,
        rgba: &[u8],
    ) {
        if !self.physical_atlas.enabled
            || valid_w == 0
            || valid_h == 0
            || valid_w > ATLAS_TILE_SIZE
            || valid_h > ATLAS_TILE_SIZE
        {
            return;
        }
        let expected = (valid_w as usize) * (valid_h as usize) * 4;
        if rgba.len() != expected {
            return;
        }
        let Some((slot, _)) = self.physical_atlas.manager.allocate_slot(tx, ty) else {
            return;
        };

        let tile_w = ATLAS_TILE_SIZE as usize;
        let vw = valid_w as usize;
        let vh = valid_h as usize;
        let scratch = &mut self.physical_atlas.tile_pad_scratch;
        for row in 0..vh {
            let src_row = &rgba[row * vw * 4..(row + 1) * vw * 4];
            let dst_base = row * tile_w * 4;
            scratch[dst_base..dst_base + vw * 4].copy_from_slice(src_row);
            let edge_px = &src_row[(vw - 1) * 4..vw * 4];
            for col in vw..tile_w {
                let dst = dst_base + col * 4;
                scratch[dst..dst + 4].copy_from_slice(edge_px);
            }
        }
        let last_src_start = (vh - 1) * tile_w * 4;
        for row in vh..tile_w {
            let dst_start = row * tile_w * 4;
            scratch.copy_within(last_src_start..last_src_start + tile_w * 4, dst_start);
        }

        premultiply_srgb_rgba8(scratch, &mut self.upload_scratch);
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.physical_atlas.texture,
                mip_level: 0,
                origin: wgpu::Origin3d {
                    x: 0,
                    y: 0,
                    z: slot,
                },
                aspect: wgpu::TextureAspect::All,
            },
            &self.upload_scratch,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(ATLAS_TILE_SIZE * 4),
                rows_per_image: Some(ATLAS_TILE_SIZE),
            },
            wgpu::Extent3d {
                width: ATLAS_TILE_SIZE,
                height: ATLAS_TILE_SIZE,
                depth_or_array_layers: 1,
            },
        );
        if !self.physical_atlas.dirty_slots.contains(&slot) {
            self.physical_atlas.dirty_slots.push(slot);
        }

        self.upload_committed_tile_overview_only_inner(queue, tx, ty, valid_w, valid_h, rgba);
        self.dirty_tile_uploads = self.dirty_tile_uploads.saturating_add(1);
    }

    fn upload_committed_tile_overview_only_inner(
        &mut self,
        queue: &wgpu::Queue,
        tx: u32,
        ty: u32,
        valid_w: u32,
        valid_h: u32,
        rgba: &[u8],
    ) {
        if valid_w == 0 || valid_h == 0 || rgba.len() != (valid_w as usize) * (valid_h as usize) * 4
        {
            return;
        }
        let doc_x0 = u64::from(tx * ATLAS_TILE_SIZE);
        let doc_y0 = u64::from(ty * ATLAS_TILE_SIZE);
        let doc_x1 = (doc_x0 + u64::from(valid_w)).min(u64::from(self.canvas_width));
        let doc_y1 = (doc_y0 + u64::from(valid_h)).min(u64::from(self.canvas_height));
        if doc_x1 > doc_x0 && doc_y1 > doc_y0 {
            let cw = u64::from(self.canvas_width.max(1));
            let ch = u64::from(self.canvas_height.max(1));
            let lw = u64::from(self.layer_width.max(1));
            let lh = u64::from(self.layer_height.max(1));
            let ox0 = ((doc_x0 * lw) / cw) as u32;
            let oy0 = ((doc_y0 * lh) / ch) as u32;
            let ox1 = ((doc_x1 * lw).div_ceil(cw) as u32).clamp(ox0 + 1, self.layer_width);
            let oy1 = ((doc_y1 * lh).div_ceil(ch) as u32).clamp(oy0 + 1, self.layer_height);
            let ow = ox1 - ox0;
            let oh = oy1 - oy0;
            let ov_sub = downsample_rgba8_area(rgba, valid_w, valid_h, ow, oh);
            premultiply_srgb_rgba8(&ov_sub, &mut self.upload_scratch);
            write_rgba_subrect(
                queue,
                &self.committed_tex.texture,
                self.layer_width,
                self.layer_height,
                ox0,
                oy0,
                ow,
                oh,
                &self.upload_scratch,
            );
            self.committed_tex.mark_dirty_rect(
                ox0,
                oy0,
                ow,
                oh,
                self.layer_width,
                self.layer_height,
            );
        }
    }

    #[doc(hidden)]
    pub fn begin_tile_frame_for_test(
        &mut self,
        min_tx: u32,
        min_ty: u32,
        max_tx: u32,
        max_ty: u32,
    ) {
        self.physical_atlas.manager.begin_frame();
        self.physical_atlas
            .manager
            .touch_visible_rect(min_tx, min_ty, max_tx, max_ty);
    }

    #[doc(hidden)]
    pub fn upload_committed_tile_for_test(
        &mut self,
        queue: &wgpu::Queue,
        tx: u32,
        ty: u32,
        valid_w: u32,
        valid_h: u32,
        rgba: &[u8],
    ) {
        self.upload_committed_tile_inner(queue, tx, ty, valid_w, valid_h, rgba);
    }

    #[doc(hidden)]
    pub fn invalidate_tile_for_test(&mut self, tx: u32, ty: u32) {
        self.physical_atlas.manager.invalidate_tile(tx, ty);
    }

    #[doc(hidden)]
    pub fn is_tile_resident_for_test(&self, tx: u32, ty: u32) -> bool {
        self.physical_atlas.manager.is_resident(tx, ty)
    }

    #[doc(hidden)]
    pub fn resize_canvas_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<bool, GpuError> {
        self.resize_canvas_inner(device, queue, canvas_width, canvas_height)
    }

    /// Headless smoke helper verifying GPU instanced live-dab stamping and clearing against an offscreen target.
    pub fn exercise_live_stroke_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        dabs: &[GpuLiveDab],
    ) -> bool {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-live-stroke-test"),
        });
        if !dabs.is_empty() {
            self.ensure_live_stroke_allocated();
            if dabs.len() > self.live_dab_instance_cap {
                let next_cap = dabs.len().next_power_of_two().max(1024);
                self.live_dab_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("saier-live-dab-instances"),
                    size: (next_cap * std::mem::size_of::<GpuLiveDab>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.live_dab_instance_cap = next_cap;
            }
            queue.write_buffer(&self.live_dab_instance_buf, 0, bytemuck::cast_slice(dabs));
            {
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("saier-live-dab-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.live_stroke.mip_read_views[0],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.live_dab_pipeline);
                pass.set_bind_group(0, &self.live_dab_bg, &[]);
                pass.set_vertex_buffer(0, self.live_dab_instance_buf.slice(..));
                pass.draw(0..6, 0..dabs.len() as u32);
            }
            self.live_stroke_has_content = true;
        }
        queue.submit(Some(encoder.finish()));
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        let had_content = self.live_stroke_has_content;
        let mut clear_encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-live-stroke-test-clear"),
        });
        {
            let _pass = clear_encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("saier-live-stroke-clear-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.live_stroke.mip_read_views[0],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
        }
        queue.submit(Some(clear_encoder.finish()));
        self.live_stroke_has_content = false;
        had_content
    }

    /// Binds an acquired swapchain [`wgpu::SurfaceTexture`] to this renderer for one frame.
    ///
    /// All `queue.write_*` uploads live on [`PresentFrame`] so callers cannot enqueue Metal/GPU
    /// staging buffers when surface acquisition fails (e.g. `Occluded` or `Timeout`).
    #[must_use]
    pub fn begin_frame(&mut self, surface_texture: wgpu::SurfaceTexture) -> PresentFrame<'_> {
        PresentFrame {
            renderer: self,
            surface_texture,
        }
    }

    fn set_live_brush_assets_internal(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        custom_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
        dual_tip: Option<&CustomBrushTip>,
    ) {
        let mut changed = false;

        match custom_tip {
            Some(tip) => {
                let hash = hash_r8_asset(tip.width, tip.height, &tip.alpha);
                let needs_update = !matches!(
                    &self.live_tip_tex,
                    Some((_, _, w, h, h0)) if *w == tip.width && *h == tip.height && *h0 == hash
                );
                if needs_update {
                    let (tex, view) =
                        create_r8_texture(device, "saier-live-dab-tip", tip.width, tip.height);
                    write_r8_texture(queue, &tex, tip.width, tip.height, &tip.alpha);
                    self.live_tip_tex = Some((tex, view, tip.width, tip.height, hash));
                    self.live_tip_size = [tip.width, tip.height];
                    self.live_has_tip = 1;
                    changed = true;
                }
            }
            None if self.live_has_tip != 0 => {
                self.live_tip_tex = None;
                self.live_tip_size = [1, 1];
                self.live_has_tip = 0;
                changed = true;
            }
            None => {}
        }

        match custom_texture {
            Some(paper) => {
                let hash = hash_r8_asset(paper.width, paper.height, &paper.alpha);
                let needs_update = !matches!(
                    &self.live_paper_tex,
                    Some((_, _, w, h, h0))
                        if *w == paper.width && *h == paper.height && *h0 == hash
                );
                if needs_update {
                    let (tex, view) = create_r8_texture(
                        device,
                        "saier-live-dab-paper",
                        paper.width,
                        paper.height,
                    );
                    write_r8_texture(queue, &tex, paper.width, paper.height, &paper.alpha);
                    self.live_paper_tex = Some((tex, view, paper.width, paper.height, hash));
                    self.live_paper_size = [paper.width, paper.height];
                    self.live_has_paper = 1;
                    changed = true;
                }
            }
            None if self.live_has_paper != 0 => {
                self.live_paper_tex = None;
                self.live_paper_size = [1, 1];
                self.live_has_paper = 0;
                changed = true;
            }
            None => {}
        }

        match dual_tip {
            Some(dt) => {
                let hash = hash_r8_asset(dt.width, dt.height, &dt.alpha);
                let needs_update = !matches!(
                    &self.live_dual_tip_tex,
                    Some((_, _, w, h, h0)) if *w == dt.width && *h == dt.height && *h0 == hash
                );
                if needs_update {
                    let (tex, view) =
                        create_r8_texture(device, "saier-live-dab-dual-tip", dt.width, dt.height);
                    write_r8_texture(queue, &tex, dt.width, dt.height, &dt.alpha);
                    self.live_dual_tip_tex = Some((tex, view, dt.width, dt.height, hash));
                    self.live_dual_tip_size = [dt.width, dt.height];
                    self.live_has_dual_tip = 1;
                    changed = true;
                }
            }
            None if self.live_has_dual_tip != 0 => {
                self.live_dual_tip_tex = None;
                self.live_dual_tip_size = [1, 1];
                self.live_has_dual_tip = 0;
                changed = true;
            }
            None => {}
        }

        if changed {
            let live_dab_uniforms = LiveDabUniforms {
                canvas_size: [self.canvas_width as f32, self.canvas_height as f32],
                tip_size: self.live_tip_size,
                paper_size: self.live_paper_size,
                has_tip: self.live_has_tip,
                has_paper: self.live_has_paper,
                dual_tip_size: self.live_dual_tip_size,
                has_dual_tip: self.live_has_dual_tip,
                _pad: 0,
            };
            queue.write_buffer(
                &self.live_dab_uniform_buf,
                0,
                bytemuck::bytes_of(&live_dab_uniforms),
            );
            let tip_view = self
                .live_tip_tex
                .as_ref()
                .map_or(&self.live_dummy_view, |(_, v, ..)| v);
            let paper_view = self
                .live_paper_tex
                .as_ref()
                .map_or(&self.live_dummy_view, |(_, v, ..)| v);
            let dual_tip_view = self
                .live_dual_tip_tex
                .as_ref()
                .map_or(&self.live_dummy_view, |(_, v, ..)| v);
            self.live_dab_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("saier-live-dab-bg"),
                layout: &self.live_dab_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.live_dab_uniform_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(tip_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(paper_view),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::TextureView(dual_tip_view),
                    },
                ],
            });
        }
    }

    fn apply_gpu_wet_mix_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuWetMixSession,
        dabs: &[BrushDab],
    ) {
        if self.physical_atlas.enabled || dabs.is_empty() {
            return;
        }
        let dirty_rects =
            session.record_dabs_and_blit(encoder, &self.committed_tex.mip_write_views[0], dabs);
        for [x, y, rw, rh] in dirty_rects {
            self.committed_tex
                .mark_dirty_rect(x, y, rw, rh, self.layer_width, self.layer_height);
        }
    }

    /// Headless test helper binding custom live brush assets onto the live overlay pipeline.
    #[doc(hidden)]
    pub fn set_live_brush_assets_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        custom_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
    ) {
        self.set_live_brush_assets_internal(device, queue, custom_tip, custom_texture, None);
    }

    /// Headless test helper binding custom live brush assets including secondary dual-brush tip.
    #[doc(hidden)]
    pub fn set_live_brush_assets_with_dual_tip_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        custom_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
        dual_tip: Option<&CustomBrushTip>,
    ) {
        self.set_live_brush_assets_internal(device, queue, custom_tip, custom_texture, dual_tip);
    }

    /// Headless test helper executing GPU wet-mixing and blitting into `committed_tex`.
    #[doc(hidden)]
    pub fn apply_wet_mix_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        session: &mut GpuWetMixSession,
        dabs: &[BrushDab],
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-wet-mix-blit"),
        });
        self.apply_gpu_wet_mix_internal(&mut encoder, session, dabs);
        queue.submit(Some(encoder.finish()));
    }

    fn apply_gpu_filter_preview_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        session: &GpuFilterPreviewSession,
        spec: &GpuFilterSpec,
    ) {
        let (gx, gy) = self.physical_atlas.manager.grid_size();
        let atlas_slots = self.physical_atlas.slot_count;
        let out_size = (self.layer_width, self.layer_height);
        session.dispatch_filter(encoder, queue, spec, out_size, [gx, gy], atlas_slots);
        let dirty =
            session.record_blit_to_2d(encoder, &self.committed_tex.mip_write_views[0], out_size);
        self.committed_tex.mark_dirty_rect(
            dirty[0],
            dirty[1],
            dirty[2],
            dirty[3],
            self.layer_width,
            self.layer_height,
        );
        if self.physical_atlas.enabled && gx > 0 && gy > 0 {
            let roi = session.roi_doc();
            let min_tx = (roi.x / TILE_SIZE).min(gx - 1);
            let max_tx =
                (roi.x.saturating_add(roi.width.saturating_sub(1)) / TILE_SIZE).min(gx - 1);
            let min_ty = (roi.y / TILE_SIZE).min(gy - 1);
            let max_ty =
                (roi.y.saturating_add(roi.height.saturating_sub(1)) / TILE_SIZE).min(gy - 1);
            let mut resident_tiles = Vec::new();
            for ty in min_ty..=max_ty {
                for tx in min_tx..=max_tx {
                    if let Some(slot) = self.physical_atlas.manager.slot_for(tx, ty) {
                        resident_tiles.push([tx, ty, slot, 0]);
                        if !self.physical_atlas.dirty_slots.contains(&slot) {
                            self.physical_atlas.dirty_slots.push(slot);
                        }
                    }
                }
            }
            if !resident_tiles.is_empty() {
                session.record_blit_to_atlas(
                    encoder,
                    &resident_tiles,
                    &self.physical_atlas.mip0_array_write_view,
                );
            }
        }
    }

    fn mark_liquify_blit_dirty_regions(&mut self, blit_entries: &[[u32; 4]]) {
        for &[tx, ty, _, _] in blit_entries {
            let doc_x0 = tx.saturating_mul(TILE_SIZE);
            let doc_y0 = ty.saturating_mul(TILE_SIZE);
            let ox0 = ((doc_x0 as f64) * f64::from(self.layer_width)
                / f64::from(self.canvas_width.max(1)))
            .floor() as u32;
            let oy0 = ((doc_y0 as f64) * f64::from(self.layer_height)
                / f64::from(self.canvas_height.max(1)))
            .floor() as u32;
            let ox1 = (((doc_x0 + TILE_SIZE) as f64) * f64::from(self.layer_width)
                / f64::from(self.canvas_width.max(1)))
            .ceil() as u32;
            let oy1 = (((doc_y0 + TILE_SIZE) as f64) * f64::from(self.layer_height)
                / f64::from(self.canvas_height.max(1)))
            .ceil() as u32;
            self.committed_tex.mark_dirty_rect(
                ox0.min(self.layer_width.saturating_sub(1)),
                oy0.min(self.layer_height.saturating_sub(1)),
                ox1.saturating_sub(ox0).max(1),
                oy1.saturating_sub(oy0).max(1),
                self.layer_width,
                self.layer_height,
            );
            if self.physical_atlas.enabled {
                if let Some(slot) = self.physical_atlas.manager.slot_for(tx, ty) {
                    if !self.physical_atlas.dirty_slots.contains(&slot) {
                        self.physical_atlas.dirty_slots.push(slot);
                    }
                }
            }
        }
    }

    fn apply_gpu_liquify_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuLiquifySession,
        dabs: &[GpuLiquifyDab],
    ) {
        if dabs.is_empty() {
            return;
        }
        let blit_entries = session.record_dabs(encoder, dabs);
        if blit_entries.is_empty() {
            return;
        }
        let atlas_target = self.physical_atlas.enabled.then_some((
            &self.physical_atlas.page_table_buf,
            &self.physical_atlas.mip0_array_write_view,
            self.physical_atlas.slot_count,
        ));
        session.record_blit(
            encoder,
            &blit_entries,
            &self.committed_tex.mip_write_views[0],
            atlas_target,
        );
        self.mark_liquify_blit_dirty_regions(&blit_entries);
    }

    fn reblit_gpu_liquify_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuLiquifySession,
        coords: &[TileCoord],
    ) {
        let blit_entries = session.blit_entries_for_coords(coords);
        if blit_entries.is_empty() {
            return;
        }
        let atlas_target = self.physical_atlas.enabled.then_some((
            &self.physical_atlas.page_table_buf,
            &self.physical_atlas.mip0_array_write_view,
            self.physical_atlas.slot_count,
        ));
        session.record_blit(
            encoder,
            &blit_entries,
            &self.committed_tex.mip_write_views[0],
            atlas_target,
        );
        self.mark_liquify_blit_dirty_regions(&blit_entries);
    }

    fn apply_gpu_transform_preview_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuTransformPreviewSession,
        uniforms: GpuTransformUniformData,
    ) {
        self.ensure_overlay_allocated();
        if let Some(rect) =
            session.record_preview(encoder, uniforms, &self.overlay_tex.mip_write_views[0])
        {
            self.overlay_tex.mark_dirty_rect(
                rect[0],
                rect[1],
                rect[2],
                rect[3],
                self.layer_width,
                self.layer_height,
            );
        }
    }

    fn clear_gpu_transform_preview_internal(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuTransformPreviewSession,
    ) {
        if self.overlay_tex.texture.width() != self.layer_width
            || self.overlay_tex.texture.height() != self.layer_height
        {
            return;
        }
        if let Some(rect) = session.record_clear(
            encoder,
            (self.layer_width, self.layer_height),
            &self.overlay_tex.mip_write_views[0],
        ) {
            self.overlay_tex.mark_dirty_rect(
                rect[0],
                rect[1],
                rect[2],
                rect[3],
                self.layer_width,
                self.layer_height,
            );
        }
    }

    #[doc(hidden)]
    pub fn apply_filter_preview_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        session: &GpuFilterPreviewSession,
        spec: &GpuFilterSpec,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-filter-preview"),
        });
        self.apply_gpu_filter_preview_internal(&mut encoder, queue, session, spec);
        queue.submit(Some(encoder.finish()));
    }

    #[doc(hidden)]
    pub fn apply_liquify_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        session: &mut GpuLiquifySession,
        dabs: &[GpuLiquifyDab],
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-liquify-preview"),
        });
        self.apply_gpu_liquify_internal(&mut encoder, session, dabs);
        queue.submit(Some(encoder.finish()));
    }

    #[doc(hidden)]
    pub fn reblit_liquify_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        session: &mut GpuLiquifySession,
        coords: &[TileCoord],
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-liquify-reblit"),
        });
        self.reblit_gpu_liquify_internal(&mut encoder, session, coords);
        queue.submit(Some(encoder.finish()));
    }

    #[doc(hidden)]
    pub fn apply_transform_preview_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        session: &mut GpuTransformPreviewSession,
        uniforms: GpuTransformUniformData,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-transform-preview"),
        });
        self.apply_gpu_transform_preview_internal(&mut encoder, session, uniforms);
        queue.submit(Some(encoder.finish()));
    }

    #[doc(hidden)]
    pub fn clear_transform_preview_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        session: &mut GpuTransformPreviewSession,
    ) {
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-transform-clear"),
        });
        self.clear_gpu_transform_preview_internal(&mut encoder, session);
        queue.submit(Some(encoder.finish()));
    }

    /// Headless helper rendering `committed_rgba` (plus optional incremental `dirty_subrect`)
    /// through the mipmap + present pipeline into an offscreen RGBA8 readback buffer.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn render_committed_offscreen_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        committed_rgba: &[u8],
        dirty_subrect: Option<(u32, u32, u32, u32, &[u8])>,
        uniforms: &PresentUniforms,
        out_width: u32,
        out_height: u32,
    ) -> (Vec<u8>, f64) {
        let out_w = out_width.max(1);
        let out_h = out_height.max(1);

        premultiply_srgb_rgba8(committed_rgba, &mut self.upload_scratch);
        write_rgba_texture(
            queue,
            &self.committed_tex.texture,
            self.canvas_width,
            self.canvas_height,
            &self.upload_scratch,
        );
        self.committed_tex
            .mark_full_dirty(self.canvas_width, self.canvas_height);

        if let Some((sx, sy, sw, sh, sub_rgba)) = dirty_subrect {
            let mut base_enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-test-base-mipmap"),
            });
            self.flush_dirty_mipmaps(device, queue, &mut base_enc);
            queue.submit(Some(base_enc.finish()));
            let _ = device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: None,
            });

            premultiply_srgb_rgba8(sub_rgba, &mut self.upload_scratch);
            write_rgba_subrect(
                queue,
                &self.committed_tex.texture,
                self.canvas_width,
                self.canvas_height,
                sx,
                sy,
                sw,
                sh,
                &self.upload_scratch,
            );
            self.committed_tex.mark_dirty_rect(
                sx,
                sy,
                sw,
                sh,
                self.canvas_width,
                self.canvas_height,
            );
        }

        self.render_current_state_offscreen_for_test(device, queue, uniforms, out_w, out_h)
    }

    /// Headless helper rendering the current GPU textures (including `live_stroke_tex`) into an offscreen buffer.
    #[doc(hidden)]
    #[allow(clippy::too_many_arguments)]
    pub fn render_live_dab_offscreen_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        committed_rgba: &[u8],
        dabs: &[GpuLiveDab],
        uniforms: &PresentUniforms,
        out_width: u32,
        out_height: u32,
    ) -> Vec<u8> {
        premultiply_srgb_rgba8(committed_rgba, &mut self.upload_scratch);
        write_rgba_texture(
            queue,
            &self.committed_tex.texture,
            self.canvas_width,
            self.canvas_height,
            &self.upload_scratch,
        );
        self.committed_tex
            .mark_full_dirty(self.canvas_width, self.canvas_height);

        if !dabs.is_empty() {
            self.ensure_live_stroke_allocated();
            if dabs.len() > self.live_dab_instance_cap {
                let next_cap = dabs.len().next_power_of_two().max(1024);
                self.live_dab_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("saier-live-dab-instances"),
                    size: (next_cap * std::mem::size_of::<GpuLiveDab>()) as u64,
                    usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                });
                self.live_dab_instance_cap = next_cap;
            }
            queue.write_buffer(&self.live_dab_instance_buf, 0, bytemuck::cast_slice(dabs));
            let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-test-live-dab"),
            });
            {
                let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("saier-test-live-dab-pass"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.live_stroke.mip_read_views[0],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: None,
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                pass.set_pipeline(&self.live_dab_pipeline);
                pass.set_bind_group(0, &self.live_dab_bg, &[]);
                pass.set_vertex_buffer(0, self.live_dab_instance_buf.slice(..));
                pass.draw(0..6, 0..dabs.len() as u32);
            }
            queue.submit(Some(enc.finish()));
            if let Some([x0, y0, x1, y1]) =
                dabs_dirty_bounds(dabs, self.canvas_width, self.canvas_height)
            {
                let [lx0, ly0, lx1, ly1] = scale_doc_bounds_to_layer(
                    [x0, y0, x1, y1],
                    self.canvas_width,
                    self.canvas_height,
                    self.layer_width,
                    self.layer_height,
                );
                self.live_stroke.mark_dirty_rect(
                    lx0,
                    ly0,
                    lx1 - lx0,
                    ly1 - ly0,
                    self.layer_width,
                    self.layer_height,
                );
                self.live_stroke_bounds = Some([lx0, ly0, lx1, ly1]);
            }
            self.live_stroke_has_content = true;
        }

        let (rgba, _) = self.render_current_state_offscreen_for_test(
            device,
            queue,
            uniforms,
            out_width.max(1),
            out_height.max(1),
        );
        rgba
    }

    /// Headless helper uploading straight-alpha sRGB RGBA8 bytes to `proposal_tex` for testing.
    #[doc(hidden)]
    pub fn upload_proposal_for_test(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        self.upload_layer_full(queue, LayerSlot::Proposal, rgba);
    }

    /// Headless helper presenting the existing GPU textures without overwriting `committed_tex`.
    #[doc(hidden)]
    pub fn render_existing_offscreen_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uniforms: &PresentUniforms,
        out_width: u32,
        out_height: u32,
    ) -> (Vec<u8>, f64) {
        self.render_current_state_offscreen_for_test(
            device,
            queue,
            uniforms,
            out_width.max(1),
            out_height.max(1),
        )
    }

    /// Measures amortized GPU mipmap downsample latency (ms per incremental `sub_w x sub_h` update).
    #[doc(hidden)]
    pub fn benchmark_incremental_mipmap_ms_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        sub_w: u32,
        sub_h: u32,
        iterations: usize,
    ) -> f64 {
        let base = vec![255u8; (self.canvas_width * self.canvas_height * 4) as usize];
        write_rgba_texture(
            queue,
            &self.committed_tex.texture,
            self.canvas_width,
            self.canvas_height,
            &base,
        );
        self.committed_tex
            .mark_full_dirty(self.canvas_width, self.canvas_height);
        let mut warm = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-bench-warmup"),
        });
        self.flush_dirty_mipmaps(device, queue, &mut warm);
        queue.submit(Some(warm.finish()));
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });

        let iters = iterations.max(1);
        let sx = (self.canvas_width / 4).min(self.canvas_width.saturating_sub(sub_w));
        let sy = (self.canvas_height / 4).min(self.canvas_height.saturating_sub(sub_h));
        let t0 = std::time::Instant::now();
        let mut enc = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-bench-mip-batch"),
        });
        for _ in 0..iters {
            self.committed_tex.mark_dirty_rect(
                sx,
                sy,
                sub_w,
                sub_h,
                self.canvas_width,
                self.canvas_height,
            );
            self.flush_dirty_mipmaps(device, queue, &mut enc);
        }
        queue.submit(Some(enc.finish()));
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        (t0.elapsed().as_secs_f64() * 1000.0) / (iters as f64)
    }

    fn render_current_state_offscreen_for_test(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        uniforms: &PresentUniforms,
        out_w: u32,
        out_h: u32,
    ) -> (Vec<u8>, f64) {
        let target_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("saier-test-present-target"),
            size: wgpu::Extent3d {
                width: out_w,
                height: out_h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: self.surface_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let target_view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());

        let unpadded_bpr = out_w * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("saier-test-present-readback"),
            size: u64::from(padded_bpr) * u64::from(out_h),
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let mut adjusted = *uniforms;
        adjusted.surface_is_srgb = u32::from(self.surface_is_srgb);
        self.last_uniforms = adjusted;
        let gpu_uniforms = Self::pack_gpu_uniforms(
            &adjusted,
            self.physical_atlas.enabled,
            self.physical_atlas.manager.grid_size(),
            self.physical_atlas.mip_count,
            self.canvas_width,
            self.canvas_height,
            self.layer_width,
            self.layer_height,
            self.surface_is_srgb,
            &self.color_mgmt,
        );
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&gpu_uniforms));
        if self.physical_atlas.enabled {
            self.physical_atlas.flush_page_table(queue);
        }

        let t0 = std::time::Instant::now();
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("saier-test-present-render"),
        });
        if viewport_samples_nonzero_mip(&self.last_uniforms, out_w, out_h) {
            self.flush_dirty_mipmaps(device, queue, &mut encoder);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("saier-test-present-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &target_view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(clear_color_for_surface(
                            self.clear_color_srgb,
                            self.surface_is_srgb,
                        )),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.bind_group, &[]);
            pass.draw(0..3, 0..1);
        }
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback_buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(out_h),
                },
            },
            wgpu::Extent3d {
                width: out_w,
                height: out_h,
                depth_or_array_layers: 1,
            },
        );
        queue.submit(Some(encoder.finish()));
        let slice = readback_buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });
        rx.recv().unwrap().unwrap();
        let elapsed_ms = t0.elapsed().as_secs_f64() * 1000.0;

        let mapped = slice.get_mapped_range().unwrap();
        let is_bgra = matches!(
            self.surface_format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        let mut rgba = Vec::with_capacity((out_w * out_h * 4) as usize);
        for row in 0..out_h as usize {
            let start = row * padded_bpr as usize;
            let row_slice = &mapped[start..start + unpadded_bpr as usize];
            if is_bgra {
                for px in row_slice.as_chunks::<4>().0 {
                    rgba.extend_from_slice(&[px[2], px[1], px[0], px[3]]);
                }
            } else {
                rgba.extend_from_slice(row_slice);
            }
        }
        drop(mapped);
        readback_buf.unmap();
        (rgba, elapsed_ms)
    }
}

/// Active swapchain frame bound to a [`PresentRenderer`].
///
/// Enforces at compile time that per-frame GPU uploads (`upload_*`, `update_uniforms`) only
/// happen after a [`wgpu::SurfaceTexture`] has been successfully acquired.
pub struct PresentFrame<'a> {
    renderer: &'a mut PresentRenderer,
    surface_texture: wgpu::SurfaceTexture,
}

enum LayerSlot {
    Committed,
    Overlay,
    Proposal,
}

fn is_all_zero_rgba(bytes: &[u8]) -> bool {
    let (prefix, aligned, suffix) = bytemuck::pod_align_to::<u8, u64>(bytes);
    prefix.iter().all(|&b| b == 0)
        && aligned.iter().all(|&w| w == 0)
        && suffix.iter().all(|&b| b == 0)
}

impl PresentRenderer {
    fn upload_layer_full(&mut self, queue: &wgpu::Queue, slot: LayerSlot, rgba: &[u8]) {
        let lw = self.layer_width;
        let lh = self.layer_height;
        let cw = self.canvas_width;
        let ch = self.canvas_height;
        let layer_bytes = (lw as usize) * (lh as usize) * 4;
        let canvas_bytes = (cw as usize) * (ch as usize) * 4;
        if rgba.len() != layer_bytes && rgba.len() != canvas_bytes {
            return;
        }
        match slot {
            LayerSlot::Committed => {}
            LayerSlot::Overlay => {
                if is_all_zero_rgba(rgba)
                    && (self.overlay_tex.texture.width() != lw
                        || self.overlay_tex.texture.height() != lh)
                {
                    return;
                }
                self.ensure_overlay_allocated();
            }
            LayerSlot::Proposal => {
                if is_all_zero_rgba(rgba) {
                    self.shrink_proposal_placeholder();
                    return;
                }
                self.ensure_proposal_allocated();
            }
        }
        let downsampled;
        let src: &[u8] = if rgba.len() == layer_bytes {
            rgba
        } else {
            downsampled = downsample_rgba8_area(rgba, cw, ch, lw, lh);
            &downsampled
        };
        premultiply_srgb_rgba8(src, &mut self.upload_scratch);
        let tex = match slot {
            LayerSlot::Committed => &mut self.committed_tex,
            LayerSlot::Overlay => &mut self.overlay_tex,
            LayerSlot::Proposal => &mut self.proposal_tex,
        };
        write_rgba_texture(queue, &tex.texture, lw, lh, &self.upload_scratch);
        tex.mark_full_dirty(lw, lh);
    }

    #[allow(clippy::too_many_arguments)]
    fn upload_layer_subrect(
        &mut self,
        queue: &wgpu::Queue,
        slot: LayerSlot,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        let lw = self.layer_width;
        let lh = self.layer_height;
        let cw = self.canvas_width;
        let ch = self.canvas_height;
        match slot {
            LayerSlot::Committed => {}
            LayerSlot::Overlay => {
                if is_all_zero_rgba(rgba)
                    && (self.overlay_tex.texture.width() != lw
                        || self.overlay_tex.texture.height() != lh)
                {
                    return;
                }
                self.ensure_overlay_allocated();
            }
            LayerSlot::Proposal => {
                if is_all_zero_rgba(rgba)
                    && (self.proposal_tex.texture.width() != lw
                        || self.proposal_tex.texture.height() != lh)
                {
                    return;
                }
                self.ensure_proposal_allocated();
            }
        }
        if lw == cw && lh == ch {
            premultiply_srgb_rgba8(rgba, &mut self.upload_scratch);
            let tex = match slot {
                LayerSlot::Committed => &mut self.committed_tex,
                LayerSlot::Overlay => &mut self.overlay_tex,
                LayerSlot::Proposal => &mut self.proposal_tex,
            };
            write_rgba_subrect(
                queue,
                &tex.texture,
                lw,
                lh,
                x,
                y,
                width,
                height,
                &self.upload_scratch,
            );
            tex.mark_dirty_rect(x, y, width, height, lw, lh);
            return;
        }
        // Tiled mode: accept either overview-space subrects or doc-space subrects safely.
        let expected = (width as usize) * (height as usize) * 4;
        if rgba.len() != expected || width == 0 || height == 0 {
            return;
        }
        let doc_x0 = u64::from(x.min(cw));
        let doc_y0 = u64::from(y.min(ch));
        let doc_x1 = doc_x0.saturating_add(u64::from(width)).min(u64::from(cw));
        let doc_y1 = doc_y0.saturating_add(u64::from(height)).min(u64::from(ch));
        if doc_x1 <= doc_x0 || doc_y1 <= doc_y0 {
            return;
        }
        let ox0 = ((doc_x0 * u64::from(lw)) / u64::from(cw.max(1))) as u32;
        let oy0 = ((doc_y0 * u64::from(lh)) / u64::from(ch.max(1))) as u32;
        let ox1 =
            ((doc_x1 * u64::from(lw)).div_ceil(u64::from(cw.max(1))) as u32).clamp(ox0 + 1, lw);
        let oy1 =
            ((doc_y1 * u64::from(lh)).div_ceil(u64::from(ch.max(1))) as u32).clamp(oy0 + 1, lh);
        let ow = ox1 - ox0;
        let oh = oy1 - oy0;
        let scaled = downsample_rgba8_area(rgba, width, height, ow, oh);
        premultiply_srgb_rgba8(&scaled, &mut self.upload_scratch);
        let tex = match slot {
            LayerSlot::Committed => &mut self.committed_tex,
            LayerSlot::Overlay => &mut self.overlay_tex,
            LayerSlot::Proposal => &mut self.proposal_tex,
        };
        write_rgba_subrect(
            queue,
            &tex.texture,
            lw,
            lh,
            ox0,
            oy0,
            ow,
            oh,
            &self.upload_scratch,
        );
        tex.mark_dirty_rect(ox0, oy0, ow, oh, lw, lh);
    }
}

impl PresentFrame<'_> {
    #[must_use]
    pub const fn is_tiled_atlas_mode(&self) -> bool {
        self.renderer.physical_atlas.enabled
    }

    #[must_use]
    pub const fn overview_size(&self) -> (u32, u32) {
        (self.renderer.layer_width, self.renderer.layer_height)
    }

    pub fn begin_tile_frame(&mut self, min_tx: u32, min_ty: u32, max_tx: u32, max_ty: u32) {
        self.renderer.physical_atlas.manager.begin_frame();
        self.renderer
            .physical_atlas
            .manager
            .touch_visible_rect(min_tx, min_ty, max_tx, max_ty);
    }

    pub fn begin_tile_frame_coords(&mut self, coords: &[(u32, u32)]) {
        self.renderer.physical_atlas.manager.begin_frame();
        self.renderer.physical_atlas.manager.touch_coords(coords);
    }

    pub fn upload_committed_tile_overview_only(
        &mut self,
        queue: &wgpu::Queue,
        tx: u32,
        ty: u32,
        valid_w: u32,
        valid_h: u32,
        rgba: &[u8],
    ) {
        self.renderer
            .upload_committed_tile_overview_only_inner(queue, tx, ty, valid_w, valid_h, rgba);
    }

    #[must_use]
    pub fn is_tile_resident(&self, tx: u32, ty: u32) -> bool {
        self.renderer.physical_atlas.manager.is_resident(tx, ty)
    }

    pub fn invalidate_tile(&mut self, tx: u32, ty: u32) {
        self.renderer.physical_atlas.manager.invalidate_tile(tx, ty);
    }

    pub fn invalidate_all_tiles(&mut self, queue: &wgpu::Queue) {
        self.renderer.physical_atlas.manager.invalidate_all();
        let lw = self.renderer.layer_width;
        let lh = self.renderer.layer_height;
        self.renderer.upload_scratch.clear();
        self.renderer
            .upload_scratch
            .resize((lw as usize) * (lh as usize) * 4, 0);
        write_rgba_texture(
            queue,
            &self.renderer.committed_tex.texture,
            lw,
            lh,
            &self.renderer.upload_scratch,
        );
        self.renderer.committed_tex.mark_full_dirty(lw, lh);
    }

    /// Uploads a coarse `width x height` full-canvas preview into the fallback overview texture,
    /// scaling cleanly into `(layer_width, layer_height)` without dense full-canvas buffers.
    pub fn upload_committed_overview_coarse(
        &mut self,
        queue: &wgpu::Queue,
        src_w: u32,
        src_h: u32,
        rgba: &[u8],
    ) {
        if src_w == 0 || src_h == 0 || rgba.len() != (src_w as usize) * (src_h as usize) * 4 {
            return;
        }
        let lw = self.renderer.layer_width;
        let lh = self.renderer.layer_height;
        if src_w == lw && src_h == lh {
            self.renderer
                .upload_layer_full(queue, LayerSlot::Committed, rgba);
            return;
        }
        let mut scaled = vec![0u8; (lw as usize) * (lh as usize) * 4];
        for dy in 0..lh {
            let fy = (((dy as f32 + 0.5) / (lh as f32)) * (src_h as f32) - 0.5)
                .clamp(0.0, (src_h - 1) as f32);
            let y0 = fy.floor() as u32;
            let y1 = (y0 + 1).min(src_h - 1);
            let ty = fy - (y0 as f32);
            for dx in 0..lw {
                let fx = (((dx as f32 + 0.5) / (lw as f32)) * (src_w as f32) - 0.5)
                    .clamp(0.0, (src_w - 1) as f32);
                let x0 = fx.floor() as u32;
                let x1 = (x0 + 1).min(src_w - 1);
                let tx = fx - (x0 as f32);

                let i00 = ((y0 * src_w + x0) as usize) * 4;
                let i10 = ((y0 * src_w + x1) as usize) * 4;
                let i01 = ((y1 * src_w + x0) as usize) * 4;
                let i11 = ((y1 * src_w + x1) as usize) * 4;
                let dst = ((dy * lw + dx) as usize) * 4;
                for c in 0..4 {
                    let top = f32::from(rgba[i00 + c]) * (1.0 - tx) + f32::from(rgba[i10 + c]) * tx;
                    let bot = f32::from(rgba[i01 + c]) * (1.0 - tx) + f32::from(rgba[i11 + c]) * tx;
                    scaled[dst + c] = (top * (1.0 - ty) + bot * ty).round().clamp(0.0, 255.0) as u8;
                }
            }
        }
        self.renderer
            .upload_layer_full(queue, LayerSlot::Committed, &scaled);
    }

    pub fn upload_committed_tile(
        &mut self,
        queue: &wgpu::Queue,
        tx: u32,
        ty: u32,
        valid_w: u32,
        valid_h: u32,
        rgba: &[u8],
    ) {
        self.renderer
            .upload_committed_tile_inner(queue, tx, ty, valid_w, valid_h, rgba);
    }

    #[must_use]
    pub fn physical_atlas_stats(&self) -> PhysicalTileAtlasStats {
        self.renderer.physical_atlas_stats()
    }

    pub fn resize_canvas(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<bool, GpuError> {
        self.renderer
            .resize_canvas_inner(device, queue, canvas_width, canvas_height)
    }

    pub fn upload_committed(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        self.renderer
            .upload_layer_full(queue, LayerSlot::Committed, rgba);
    }

    pub fn upload_committed_subrect(
        &mut self,
        queue: &wgpu::Queue,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        self.renderer
            .upload_layer_subrect(queue, LayerSlot::Committed, x, y, width, height, rgba);
    }

    pub fn upload_overlay(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        self.renderer
            .upload_layer_full(queue, LayerSlot::Overlay, rgba);
    }

    pub fn upload_overlay_subrect(
        &mut self,
        queue: &wgpu::Queue,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        self.renderer
            .upload_layer_subrect(queue, LayerSlot::Overlay, x, y, width, height, rgba);
    }

    pub fn upload_proposal(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        self.renderer
            .upload_layer_full(queue, LayerSlot::Proposal, rgba);
    }

    pub fn clear_live_stroke(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.renderer.live_stroke_has_content {
            return;
        }
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("saier-live-stroke-clear-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.renderer.live_stroke.mip_read_views[0],
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some([x0, y0, x1, y1]) = self.renderer.live_stroke_bounds.take() {
            self.renderer.live_stroke.mark_dirty_rect(
                x0,
                y0,
                x1.saturating_sub(x0),
                y1.saturating_sub(y0),
                self.renderer.layer_width,
                self.renderer.layer_height,
            );
        }
        self.renderer.live_stroke_has_content = false;
    }

    pub fn stamp_live_dabs(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        dabs: &[GpuLiveDab],
        clear_first: bool,
    ) {
        if dabs.is_empty() {
            if clear_first {
                self.clear_live_stroke(encoder);
            }
            return;
        }
        self.renderer.ensure_live_stroke_allocated();
        if dabs.len() > self.renderer.live_dab_instance_cap {
            let next_cap = dabs.len().next_power_of_two().max(1024);
            self.renderer.live_dab_instance_buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("saier-live-dab-instances"),
                size: (next_cap * std::mem::size_of::<GpuLiveDab>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            self.renderer.live_dab_instance_cap = next_cap;
        }
        queue.write_buffer(
            &self.renderer.live_dab_instance_buf,
            0,
            bytemuck::cast_slice(dabs),
        );
        let load = if clear_first {
            if let Some([x0, y0, x1, y1]) = self.renderer.live_stroke_bounds.take() {
                self.renderer.live_stroke.mark_dirty_rect(
                    x0,
                    y0,
                    x1.saturating_sub(x0),
                    y1.saturating_sub(y0),
                    self.renderer.layer_width,
                    self.renderer.layer_height,
                );
            }
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else {
            wgpu::LoadOp::Load
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("saier-live-dab-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.renderer.live_stroke.mip_read_views[0],
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.renderer.live_dab_pipeline);
            pass.set_bind_group(0, &self.renderer.live_dab_bg, &[]);
            pass.set_vertex_buffer(0, self.renderer.live_dab_instance_buf.slice(..));
            pass.draw(0..6, 0..dabs.len() as u32);
        }
        if let Some([x0, y0, x1, y1]) = dabs_dirty_bounds(
            dabs,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
        ) {
            let [lx0, ly0, lx1, ly1] = scale_doc_bounds_to_layer(
                [x0, y0, x1, y1],
                self.renderer.canvas_width,
                self.renderer.canvas_height,
                self.renderer.layer_width,
                self.renderer.layer_height,
            );
            self.renderer.live_stroke.mark_dirty_rect(
                lx0,
                ly0,
                lx1.saturating_sub(lx0),
                ly1.saturating_sub(ly0),
                self.renderer.layer_width,
                self.renderer.layer_height,
            );
            self.renderer.live_stroke_bounds = Some(match self.renderer.live_stroke_bounds {
                Some([px0, py0, px1, py1]) => {
                    [px0.min(lx0), py0.min(ly0), px1.max(lx1), py1.max(ly1)]
                }
                None => [lx0, ly0, lx1, ly1],
            });
        }
        self.renderer.live_stroke_has_content = true;
    }

    /// Uploads or clears optional custom bitmap brush tip / paper texture for GPU live strokes.
    pub fn set_live_brush_assets(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        custom_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
    ) {
        self.renderer.set_live_brush_assets_internal(
            device,
            queue,
            custom_tip,
            custom_texture,
            None,
        );
    }

    /// Uploads or clears optional custom bitmap brush tip, paper texture, and secondary dual-brush
    /// tip for GPU live strokes.
    pub fn set_live_brush_assets_with_dual_tip(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        custom_tip: Option<&CustomBrushTip>,
        custom_texture: Option<&CustomBrushTexture>,
        dual_tip: Option<&CustomBrushTip>,
    ) {
        self.renderer.set_live_brush_assets_internal(
            device,
            queue,
            custom_tip,
            custom_texture,
            dual_tip,
        );
    }

    /// Dispatches persistent GPU wet-mixing passes and blits updated tiles directly to `committed_tex`.
    pub fn apply_gpu_wet_mix(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuWetMixSession,
        dabs: &[BrushDab],
    ) {
        self.renderer
            .apply_gpu_wet_mix_internal(encoder, session, dabs);
    }

    /// Dispatches GPU filter preview compute passes and composites directly to `committed_tex` / `tile_atlas_tex`.
    pub fn apply_gpu_filter_preview(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        queue: &wgpu::Queue,
        session: &GpuFilterPreviewSession,
        spec: &GpuFilterSpec,
    ) {
        self.renderer
            .apply_gpu_filter_preview_internal(encoder, queue, session, spec);
    }

    /// Dispatches GPU Liquify warps and composites touched tiles directly to `committed_tex` / `tile_atlas_tex`.
    pub fn apply_gpu_liquify(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuLiquifySession,
        dabs: &[GpuLiquifyDab],
    ) {
        self.renderer
            .apply_gpu_liquify_internal(encoder, session, dabs);
    }

    /// Re-blits resident GPU Liquify tiles after atlas tiles stream back in mid-stroke.
    pub fn reblit_gpu_liquify_tiles(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuLiquifySession,
        coords: &[TileCoord],
    ) {
        self.renderer
            .reblit_gpu_liquify_internal(encoder, session, coords);
    }

    /// Dispatches GPU Free Transform / Perspective / Mesh Warp preview directly into `overlay_tex`.
    pub fn apply_gpu_transform_preview(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuTransformPreviewSession,
        uniforms: GpuTransformUniformData,
    ) {
        self.renderer
            .apply_gpu_transform_preview_internal(encoder, session, uniforms);
    }

    /// Clears the GPU Free Transform preview region inside `overlay_tex`.
    pub fn clear_gpu_transform_preview(
        &mut self,
        encoder: &mut wgpu::CommandEncoder,
        session: &mut GpuTransformPreviewSession,
    ) {
        self.renderer
            .clear_gpu_transform_preview_internal(encoder, session);
    }

    pub fn set_color_management(&mut self, cfg: GpuColorManagement) {
        self.renderer.set_color_management(cfg);
    }

    /// Sets the sRGB `[0..=1; 4]` swapchain clear color used outside the clipped canvas viewport.
    pub fn set_clear_color_srgb(&mut self, rgba_srgb: [f32; 4]) {
        self.renderer.clear_color_srgb = rgba_srgb;
    }

    pub fn update_uniforms(&mut self, queue: &wgpu::Queue, uniforms: &PresentUniforms) {
        let mut adjusted = *uniforms;
        adjusted.surface_is_srgb = u32::from(self.renderer.surface_is_srgb);
        self.renderer.last_uniforms = adjusted;
        let gpu_uniforms = PresentRenderer::pack_gpu_uniforms(
            &adjusted,
            self.renderer.physical_atlas.enabled,
            self.renderer.physical_atlas.manager.grid_size(),
            self.renderer.physical_atlas.mip_count,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            self.renderer.layer_width,
            self.renderer.layer_height,
            self.renderer.surface_is_srgb,
            &self.renderer.color_mgmt,
        );
        queue.write_buffer(
            &self.renderer.uniform_buf,
            0,
            bytemuck::bytes_of(&gpu_uniforms),
        );
    }

    #[must_use]
    pub fn create_view(&self) -> wgpu::TextureView {
        self.surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
    ) {
        self.render_clipped(device, queue, encoder, target, None);
    }

    pub fn render_clipped(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scissor_rect: Option<[u32; 4]>,
    ) {
        if self.renderer.physical_atlas.enabled {
            self.renderer.physical_atlas.flush_page_table(queue);
        }
        let tex_size = self.surface_texture.texture.size();
        if viewport_samples_nonzero_mip(
            &self.renderer.last_uniforms,
            tex_size.width,
            tex_size.height,
        ) {
            self.renderer.flush_dirty_mipmaps(device, queue, encoder);
        }
        let clamped_scissor = scissor_rect.map(|[x, y, w, h]| {
            let x0 = x.min(tex_size.width);
            let y0 = y.min(tex_size.height);
            let x1 = x.saturating_add(w).min(tex_size.width);
            let y1 = y.saturating_add(h).min(tex_size.height);
            [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("saier-canvas-present-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(clear_color_for_surface(
                        self.renderer.clear_color_srgb,
                        self.renderer.surface_is_srgb,
                    )),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        if let Some([sx, sy, sw, sh]) = clamped_scissor {
            if sw == 0 || sh == 0 {
                return;
            }
            pass.set_scissor_rect(sx, sy, sw, sh);
        }
        pass.set_pipeline(&self.renderer.pipeline);
        pass.set_bind_group(0, &self.renderer.bind_group, &[]);
        pass.draw(0..3, 0..1);
    }

    pub fn present(self, queue: &wgpu::Queue) {
        queue.present(self.surface_texture);
    }
}

fn scale_doc_bounds_to_layer(
    bounds: [u32; 4],
    canvas_w: u32,
    canvas_h: u32,
    layer_w: u32,
    layer_h: u32,
) -> [u32; 4] {
    if canvas_w == layer_w && canvas_h == layer_h {
        return bounds;
    }
    let cw = u64::from(canvas_w.max(1));
    let ch = u64::from(canvas_h.max(1));
    let lw = u64::from(layer_w.max(1));
    let lh = u64::from(layer_h.max(1));
    let x0 = ((u64::from(bounds[0]) * lw) / cw) as u32;
    let y0 = ((u64::from(bounds[1]) * lh) / ch) as u32;
    let x1 = ((u64::from(bounds[2]) * lw).div_ceil(cw) as u32).clamp(x0 + 1, layer_w);
    let y1 = ((u64::from(bounds[3]) * lh).div_ceil(ch) as u32).clamp(y0 + 1, layer_h);
    [x0, y0, x1, y1]
}

fn write_rgba_texture(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    width: u32,
    height: u32,
    rgba: &[u8],
) {
    write_rgba_subrect(queue, texture, width, height, 0, 0, width, height, rgba);
}

#[allow(clippy::too_many_arguments)]
fn write_rgba_subrect(
    queue: &wgpu::Queue,
    texture: &wgpu::Texture,
    canvas_width: u32,
    canvas_height: u32,
    x: u32,
    y: u32,
    width: u32,
    height: u32,
    rgba: &[u8],
) {
    if width == 0 || height == 0 || x + width > canvas_width || y + height > canvas_height {
        return;
    }
    let expected = (width as usize) * (height as usize) * 4;
    if rgba.len() != expected {
        return;
    }
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d { x, y, z: 0 },
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(width * 4),
            rows_per_image: Some(height),
        },
        wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
    );
}

/// Converts a normalized sRGB `[r, g, b, a]` clear color into a [`wgpu::Color`]
/// matching the swapchain format's color encoding (`sRGB` vs `Unorm`).
#[must_use]
pub fn clear_color_for_surface(rgba_srgb: [f32; 4], surface_is_srgb: bool) -> wgpu::Color {
    let map = |c: f32| {
        let clamped = c.clamp(0.0, 1.0);
        if surface_is_srgb {
            f64::from(srgb_to_linear_f32(clamped))
        } else {
            f64::from(clamped)
        }
    };
    wgpu::Color {
        r: map(rgba_srgb[0]),
        g: map(rgba_srgb[1]),
        b: map(rgba_srgb[2]),
        a: f64::from(rgba_srgb[3].clamp(0.0, 1.0)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    #[test]
    fn dx12_fxc_compiles_wet_mix_pipelines() {
        // The default adapter can be Vulkan even on Windows, hiding FXC errors.
        let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
        desc.backends = wgpu::Backends::DX12;
        desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::Fxc;
        let instance = wgpu::Instance::new(desc);
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            return;
        };
        GpuEngine::from_adapter(adapter).expect("DX12 pipeline creation");
    }

    #[test]
    fn clear_color_for_surface_respects_srgb_and_unorm_surfaces() {
        let srgb = [
            0xf2 as f32 / 255.0,
            0xf3 as f32 / 255.0,
            0xf5 as f32 / 255.0,
            1.0,
        ];
        let unorm_col = clear_color_for_surface(srgb, false);
        assert!((unorm_col.r - f64::from(srgb[0])).abs() < 1e-6);
        assert!((unorm_col.g - f64::from(srgb[1])).abs() < 1e-6);
        assert!((unorm_col.b - f64::from(srgb[2])).abs() < 1e-6);
        assert_eq!(unorm_col.a, 1.0);

        let srgb_col = clear_color_for_surface(srgb, true);
        assert!((srgb_col.r - f64::from(srgb_to_linear_f32(srgb[0]))).abs() < 1e-6);
        assert!(srgb_col.r < unorm_col.r);
        assert_eq!(srgb_col.a, 1.0);
    }

    #[test]
    fn premultiply_srgb_lut_matches_exact_formula_for_all_pairs() {
        let mut rgba = Vec::with_capacity(256 * 256 * 4);
        let mut expected = Vec::with_capacity(256 * 256 * 4);
        for a in 0..=255u8 {
            let af = f32::from(a) / 255.0;
            for c in 0..=255u8 {
                rgba.extend_from_slice(&[c, c.wrapping_add(17), c ^ 0x55, a]);
                if a == 255 {
                    expected.extend_from_slice(&[c, c.wrapping_add(17), c ^ 0x55, a]);
                } else if a == 0 {
                    expected.extend_from_slice(&[0, 0, 0, 0]);
                } else {
                    expected.push(linear_to_srgb_u8(srgb_u8_to_linear(c) * af));
                    expected.push(linear_to_srgb_u8(
                        srgb_u8_to_linear(c.wrapping_add(17)) * af,
                    ));
                    expected.push(linear_to_srgb_u8(srgb_u8_to_linear(c ^ 0x55) * af));
                    expected.push(a);
                }
            }
        }
        let mut actual = Vec::new();
        premultiply_srgb_rgba8(&rgba, &mut actual);
        assert_eq!(actual, expected);

        // Also exercise the parallel path (> 1_048_576 bytes) with an uneven pixel count.
        let big_pixels = 262_147usize;
        let mut big_rgba = Vec::with_capacity(big_pixels * 4);
        let mut big_expected = Vec::with_capacity(big_pixels * 4);
        for i in 0..big_pixels {
            let r = (i.wrapping_mul(37) & 0xff) as u8;
            let g = (i.wrapping_mul(73) & 0xff) as u8;
            let b = (i.wrapping_mul(19) & 0xff) as u8;
            let a = (i % 256) as u8;
            big_rgba.extend_from_slice(&[r, g, b, a]);
            if a == 255 {
                big_expected.extend_from_slice(&[r, g, b, a]);
            } else if a == 0 {
                big_expected.extend_from_slice(&[0, 0, 0, 0]);
            } else {
                let af = f32::from(a) / 255.0;
                big_expected.push(linear_to_srgb_u8(srgb_u8_to_linear(r) * af));
                big_expected.push(linear_to_srgb_u8(srgb_u8_to_linear(g) * af));
                big_expected.push(linear_to_srgb_u8(srgb_u8_to_linear(b) * af));
                big_expected.push(a);
            }
        }
        assert!(big_rgba.len() > 1_048_576);
        let mut big_actual = Vec::new();
        premultiply_srgb_rgba8(&big_rgba, &mut big_actual);
        assert_eq!(big_actual, big_expected);
    }
}
