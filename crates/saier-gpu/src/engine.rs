use bytemuck::{Pod, Zeroable};
use thiserror::Error;
use wgpu::util::DeviceExt;

use saier_brush::{BrushDab, BrushTextureKind};
use saier_scene::{f32_to_u16, u16_to_f32, TileBuffer, TileCoord, TileId, TILE_SIZE};

use crate::pipeline::{GpuConfig, SwapchainLatencyMode};
use crate::tile_atlas::TileAtlasManager;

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

    #[error("canvas dimensions {width}x{height} exceed GPU max_texture_dimension_2d ({max_dim})")]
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
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct GpuBrushDab {
    x: f32,
    y: f32,
    radius: f32,
    opacity: f32,
    hardness: f32,
    r: f32,
    g: f32,
    b: f32,
}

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
}

impl GpuLiveDab {
    /// Packs a document-space [`BrushDab`] into a 32-byte GPU instance record.
    #[must_use]
    pub const fn from_brush_dab(dab: &BrushDab) -> Self {
        Self {
            x: dab.x,
            y: dab.y,
            radius: dab.radius,
            opacity: dab.opacity,
            hardness: dab.hardness,
            r: dab.color[0],
            g: dab.color[1],
            b: dab.color[2],
        }
    }
}

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct LiveDabUniforms {
    canvas_size: [f32; 2],
    _pad: [f32; 2],
}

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

/// Core `wgpu` device, queue, and WGSL compute brush pipeline.
pub struct GpuEngine {
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub adapter_name: String,
    pub backend_name: String,
    brush_bgl: wgpu::BindGroupLayout,
    brush_pipeline: wgpu::ComputePipeline,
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
            .find(|f| !f.is_srgb())
            .or_else(|| caps.formats.first().copied())
            .ok_or(GpuError::SurfaceConfig)?;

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
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        surface.configure(&engine.device, &surface_config);
        Ok((engine, surface_config))
    }

    fn from_adapter(adapter: wgpu::Adapter) -> Result<Self, GpuError> {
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
            experimental_features: wgpu::ExperimentalFeatures::disabled(),
            memory_hints: wgpu::MemoryHints::Performance,
            trace: wgpu::Trace::Off,
        }))
        .map_err(|e| GpuError::RequestDevice(e.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-brush-stamp-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/brush_stamp.wgsl").into()),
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

        Ok(Self {
            device,
            queue,
            adapter_name,
            backend_name,
            brush_bgl,
            brush_pipeline,
        })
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
        if dabs.is_empty() {
            return Ok(tile.clone());
        }

        let (origin_x, origin_y) = coord.pixel_origin();
        let flags = u32::from(erase) | (u32::from(lock_alpha) << 1);
        let params = TileDispatchParams {
            origin_x,
            origin_y,
            dab_count: dabs.len() as u32,
            flags,
        };

        let gpu_dabs: Vec<GpuBrushDab> = dabs
            .iter()
            .map(|d| GpuBrushDab {
                x: d.x,
                y: d.y,
                radius: d.radius,
                opacity: d.opacity,
                hardness: d.hardness,
                r: d.color[0],
                g: d.color[1],
                b: d.color[2],
            })
            .collect();

        let linear_pixels: Vec<[f32; 4]> = tile
            .as_pixels()
            .iter()
            .map(|p| {
                [
                    u16_to_f32(p[0]),
                    u16_to_f32(p[1]),
                    u16_to_f32(p[2]),
                    u16_to_f32(p[3]),
                ]
            })
            .collect();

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
                label: Some("tile-dispatch-dabs"),
                contents: bytemuck::cast_slice(&gpu_dabs),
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
            ],
        });

        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("tile-dispatch-encoder"),
            });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("tile-brush-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.brush_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            let wg = TILE_SIZE / 16;
            pass.dispatch_workgroups(wg, wg, 1);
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
        let u16_pixels: Vec<[u16; 4]> = float_pixels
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
        drop(mapped);
        readback_buf.unmap();

        Ok(TileBuffer::from_raw_pixels(u16_pixels).expect("tile pixel count matches"))
    }

    /// Dispatches round, untextured, non-binary brush dabs via GPU compute when eligible,
    /// returning `None` cleanly if the CPU rasterizer path is required.
    #[must_use]
    pub fn try_dispatch_brush_dabs_on_tile(
        &self,
        tile: &TileBuffer,
        coord: TileCoord,
        dabs: &[BrushDab],
        erase: bool,
        lock_alpha: bool,
    ) -> Option<TileBuffer> {
        let eligible = !dabs.is_empty()
            && dabs.iter().all(|d| {
                d.texture_kind == BrushTextureKind::None
                    && d.texture_strength <= 0.001
                    && !d.binary_mode
                    && d.roundness >= 0.99
                    && d.wet_edge <= 0.001
            });
        if !eligible {
            return None;
        }
        self.dispatch_brush_dabs_on_tile(tile, coord, dabs, erase, lock_alpha)
            .ok()
    }

    /// Creates a [`PresentRenderer`] targeting `surface_format` for the interactive viewport.
    pub fn create_present_renderer(
        &self,
        surface_format: wgpu::TextureFormat,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Result<PresentRenderer, GpuError> {
        let w = canvas_width.max(1);
        let h = canvas_height.max(1);
        let max_dim = self.max_texture_dimension_2d();
        if w > max_dim || h > max_dim {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width: w,
                height: h,
                max_dim,
            });
        }
        Ok(PresentRenderer::new(
            &self.device,
            &self.queue,
            surface_format,
            w,
            h,
        ))
    }
}

/// Interactive canvas viewport renderer compositing committed canvas + GPU live stroke + Active Overlay + AI Proposal.
pub struct PresentRenderer {
    pipeline: wgpu::RenderPipeline,
    uniform_buf: wgpu::Buffer,
    bgl: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    tex_format: wgpu::TextureFormat,
    surface_is_srgb: bool,
    bind_group: wgpu::BindGroup,
    committed_tex: wgpu::Texture,
    overlay_tex: wgpu::Texture,
    proposal_tex: wgpu::Texture,
    live_stroke_tex: wgpu::Texture,
    live_stroke_view: wgpu::TextureView,
    live_dab_pipeline: wgpu::RenderPipeline,
    live_dab_uniform_buf: wgpu::Buffer,
    live_dab_bg: wgpu::BindGroup,
    live_dab_instance_buf: wgpu::Buffer,
    live_dab_instance_cap: usize,
    live_stroke_has_content: bool,
    canvas_width: u32,
    canvas_height: u32,
    atlas: TileAtlasManager,
    dirty_tile_uploads: u64,
}

struct PresentLayerTextures {
    committed_tex: wgpu::Texture,
    overlay_tex: wgpu::Texture,
    proposal_tex: wgpu::Texture,
    live_stroke_tex: wgpu::Texture,
    live_stroke_view: wgpu::TextureView,
}

impl PresentRenderer {
    fn create_layer_textures(
        device: &wgpu::Device,
        tex_format: wgpu::TextureFormat,
        w: u32,
        h: u32,
    ) -> PresentLayerTextures {
        let create_layer_tex = |label: &str| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some(label),
                size: wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: tex_format,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            })
        };

        let committed_tex = create_layer_tex("saier-committed-tex");
        let overlay_tex = create_layer_tex("saier-overlay-tex");
        let proposal_tex = create_layer_tex("saier-proposal-tex");
        let live_stroke_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("saier-live-stroke-tex"),
            size: wgpu::Extent3d {
                width: w,
                height: h,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba16Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let live_stroke_view = live_stroke_tex.create_view(&wgpu::TextureViewDescriptor::default());
        PresentLayerTextures {
            committed_tex,
            overlay_tex,
            proposal_tex,
            live_stroke_tex,
            live_stroke_view,
        }
    }

    fn create_bind_group(
        device: &wgpu::Device,
        bgl: &wgpu::BindGroupLayout,
        uniform_buf: &wgpu::Buffer,
        sampler: &wgpu::Sampler,
        layers: &PresentLayerTextures,
    ) -> wgpu::BindGroup {
        let committed_view = layers
            .committed_tex
            .create_view(&wgpu::TextureViewDescriptor::default());
        let overlay_view = layers
            .overlay_tex
            .create_view(&wgpu::TextureViewDescriptor::default());
        let proposal_view = layers
            .proposal_tex
            .create_view(&wgpu::TextureViewDescriptor::default());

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
                    resource: wgpu::BindingResource::TextureView(&committed_view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&overlay_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&proposal_view),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&layers.live_stroke_view),
                },
            ],
        })
    }

    fn new(
        device: &wgpu::Device,
        _queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        canvas_width: u32,
        canvas_height: u32,
    ) -> Self {
        let w = canvas_width.max(1);
        let h = canvas_height.max(1);
        let surface_is_srgb = surface_format.is_srgb();

        let tex_format = if surface_is_srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        };
        // Newly created wgpu textures are zero-initialized; defer all `queue.write_*`
        // uploads until `PresentFrame::begin_frame()` acquires a swapchain drawable.
        let layers = Self::create_layer_textures(device, tex_format, w, h);

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("saier-canvas-sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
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
        let uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-present-uniforms"),
            contents: bytemuck::bytes_of(&uniforms),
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
            ],
        });

        let bind_group = Self::create_bind_group(device, &bgl, &uniform_buf, &sampler, &layers);

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-canvas-present-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/canvas_present.wgsl").into()),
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
            _pad: [0.0, 0.0],
        };
        let live_dab_uniform_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("saier-live-dab-uniforms"),
            contents: bytemuck::bytes_of(&live_dab_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let live_dab_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-live-dab-bgl"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let live_dab_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("saier-live-dab-bg"),
            layout: &live_dab_bgl,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: live_dab_uniform_buf.as_entire_binding(),
            }],
        });
        let live_dab_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-live-dab-wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/live_dab.wgsl").into()),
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
            pipeline,
            uniform_buf,
            bgl,
            sampler,
            tex_format,
            surface_is_srgb,
            bind_group,
            committed_tex: layers.committed_tex,
            overlay_tex: layers.overlay_tex,
            proposal_tex: layers.proposal_tex,
            live_stroke_tex: layers.live_stroke_tex,
            live_stroke_view: layers.live_stroke_view,
            live_dab_pipeline,
            live_dab_uniform_buf,
            live_dab_bg,
            live_dab_instance_buf,
            live_dab_instance_cap,
            live_stroke_has_content: false,
            canvas_width: w,
            canvas_height: h,
            atlas: TileAtlasManager::new(1024),
            dirty_tile_uploads: 0,
        }
    }

    #[must_use]
    pub const fn canvas_size(&self) -> (u32, u32) {
        (self.canvas_width, self.canvas_height)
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
        let max_dim = device.limits().max_texture_dimension_2d;
        if w > max_dim || h > max_dim {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width: w,
                height: h,
                max_dim,
            });
        }
        if self.canvas_width == w && self.canvas_height == h {
            return Ok(false);
        }
        let layers = Self::create_layer_textures(device, self.tex_format, w, h);
        let bind_group =
            Self::create_bind_group(device, &self.bgl, &self.uniform_buf, &self.sampler, &layers);
        let live_dab_uniforms = LiveDabUniforms {
            canvas_size: [w as f32, h as f32],
            _pad: [0.0, 0.0],
        };
        queue.write_buffer(
            &self.live_dab_uniform_buf,
            0,
            bytemuck::bytes_of(&live_dab_uniforms),
        );
        self.committed_tex = layers.committed_tex;
        self.overlay_tex = layers.overlay_tex;
        self.proposal_tex = layers.proposal_tex;
        self.live_stroke_tex = layers.live_stroke_tex;
        self.live_stroke_view = layers.live_stroke_view;
        self.live_stroke_has_content = false;
        self.bind_group = bind_group;
        self.canvas_width = w;
        self.canvas_height = h;
        Ok(true)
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
                        view: &self.live_stroke_view,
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
                    view: &self.live_stroke_view,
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
}

/// Active swapchain frame bound to a [`PresentRenderer`].
///
/// Enforces at compile time that per-frame GPU uploads (`upload_*`, `update_uniforms`) only
/// happen after a [`wgpu::SurfaceTexture`] has been successfully acquired.
pub struct PresentFrame<'a> {
    renderer: &'a mut PresentRenderer,
    surface_texture: wgpu::SurfaceTexture,
}

impl PresentFrame<'_> {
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

    pub fn upload_committed(&self, queue: &wgpu::Queue, rgba: &[u8]) {
        write_rgba_texture(
            queue,
            &self.renderer.committed_tex,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            rgba,
        );
    }

    pub fn upload_committed_subrect(
        &self,
        queue: &wgpu::Queue,
        x: u32,
        y: u32,
        width: u32,
        height: u32,
        rgba: &[u8],
    ) {
        write_rgba_subrect(
            queue,
            &self.renderer.committed_tex,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            x,
            y,
            width,
            height,
            rgba,
        );
    }

    pub fn upload_overlay(&self, queue: &wgpu::Queue, rgba: &[u8]) {
        write_rgba_texture(
            queue,
            &self.renderer.overlay_tex,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            rgba,
        );
    }

    pub fn upload_proposal(&self, queue: &wgpu::Queue, rgba: &[u8]) {
        write_rgba_texture(
            queue,
            &self.renderer.proposal_tex,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            rgba,
        );
    }

    pub fn clear_live_stroke(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.renderer.live_stroke_has_content {
            return;
        }
        let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("saier-live-stroke-clear-pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.renderer.live_stroke_view,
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
            wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT)
        } else {
            wgpu::LoadOp::Load
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("saier-live-dab-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.renderer.live_stroke_view,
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
        self.renderer.live_stroke_has_content = true;
    }

    pub fn update_uniforms(&self, queue: &wgpu::Queue, uniforms: &PresentUniforms) {
        let mut adjusted = *uniforms;
        adjusted.surface_is_srgb = u32::from(self.renderer.surface_is_srgb);
        queue.write_buffer(&self.renderer.uniform_buf, 0, bytemuck::bytes_of(&adjusted));
    }

    #[must_use]
    pub fn create_view(&self) -> wgpu::TextureView {
        self.surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default())
    }

    pub fn render(&self, encoder: &mut wgpu::CommandEncoder, target: &wgpu::TextureView) {
        self.render_clipped(encoder, target, None);
    }

    pub fn render_clipped(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        scissor_rect: Option<[u32; 4]>,
    ) {
        let tex_size = self.surface_texture.texture.size();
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
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: 0.09,
                        g: 0.10,
                        b: 0.12,
                        a: 1.0,
                    }),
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
