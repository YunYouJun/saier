use bytemuck::{Pod, Zeroable};
use thiserror::Error;
use wgpu::util::DeviceExt;

use saier_brush::{BrushDab, BrushTextureKind};
use saier_scene::{
    f32_to_u16, linear_to_srgb_u8, srgb_u8_to_linear, u16_to_f32, TileBuffer, TileCoord, TileId,
    TILE_SIZE,
};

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
    uniforms.zoom.max(0.05) * dpr_x.min(dpr_y).max(1e-4)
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
        let ext = d.radius.max(0.5) + 2.0;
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

fn premultiply_srgb_rgba8(rgba: &[u8], out: &mut Vec<u8>) {
    out.clear();
    out.resize(rgba.len(), 0);
    for (src, dst) in rgba.chunks_exact(4).zip(out.chunks_exact_mut(4)) {
        let a = src[3];
        if a == 255 {
            dst.copy_from_slice(src);
        } else if a == 0 {
            dst.copy_from_slice(&[0, 0, 0, 0]);
        } else {
            let af = f32::from(a) / 255.0;
            dst[0] = linear_to_srgb_u8(srgb_u8_to_linear(src[0]) * af);
            dst[1] = linear_to_srgb_u8(srgb_u8_to_linear(src[1]) * af);
            dst[2] = linear_to_srgb_u8(srgb_u8_to_linear(src[2]) * af);
            dst[3] = a;
        }
    }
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

/// Interactive canvas viewport renderer compositing committed canvas + GPU live stroke + Active Overlay + AI Proposal.
pub struct PresentRenderer {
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
    live_dab_bg: wgpu::BindGroup,
    live_dab_instance_buf: wgpu::Buffer,
    live_dab_instance_cap: usize,
    live_stroke_has_content: bool,
    canvas_width: u32,
    canvas_height: u32,
    upload_scratch: Vec<u8>,
    atlas: TileAtlasManager,
    dirty_tile_uploads: u64,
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
            w,
            h,
        );
        let proposal_tex = MipmappedLayerTexture::new(
            device,
            "saier-proposal-tex",
            true,
            mipmap_tex_bgl_srgb,
            w,
            h,
        );
        let live_stroke = MipmappedLayerTexture::new(
            device,
            "saier-live-stroke-tex",
            false,
            mipmap_tex_bgl_f16,
            w,
            h,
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
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/mipmap_downsample.wgsl").into()),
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
        let layers =
            Self::create_layer_textures(device, &mipmap_tex_bgl_srgb, &mipmap_tex_bgl_f16, w, h);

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
            live_dab_bg,
            live_dab_instance_buf,
            live_dab_instance_cap,
            live_stroke_has_content: false,
            canvas_width: w,
            canvas_height: h,
            upload_scratch: Vec::new(),
            atlas: TileAtlasManager::new(1024),
            dirty_tile_uploads: 0,
        }
    }

    #[must_use]
    pub const fn canvas_size(&self) -> (u32, u32) {
        (self.canvas_width, self.canvas_height)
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
            self.canvas_width,
            self.canvas_height,
            &mut c_dispatches,
        );
        self.overlay_tex.collect_dirty_dispatches(
            self.canvas_width,
            self.canvas_height,
            &mut o_dispatches,
        );
        self.proposal_tex.collect_dirty_dispatches(
            self.canvas_width,
            self.canvas_height,
            &mut p_dispatches,
        );
        self.live_stroke.collect_dirty_dispatches(
            self.canvas_width,
            self.canvas_height,
            &mut l_dispatches,
        );

        let total =
            c_dispatches.len() + o_dispatches.len() + p_dispatches.len() + l_dispatches.len();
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
        if !c_dispatches.is_empty() || !o_dispatches.is_empty() || !p_dispatches.is_empty() {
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
        let layers = Self::create_layer_textures(
            device,
            &self.mipmap_tex_bgl_srgb,
            &self.mipmap_tex_bgl_f16,
            w,
            h,
        );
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
        self.live_stroke = layers.live_stroke;
        self.live_stroke_bounds = None;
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
                self.live_stroke.mark_dirty_rect(
                    x0,
                    y0,
                    x1 - x0,
                    y1 - y0,
                    self.canvas_width,
                    self.canvas_height,
                );
                self.live_stroke_bounds = Some([x0, y0, x1, y1]);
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
        queue.write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&adjusted));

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
                for px in row_slice.chunks_exact(4) {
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

    pub fn upload_committed(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        premultiply_srgb_rgba8(rgba, &mut self.renderer.upload_scratch);
        write_rgba_texture(
            queue,
            &self.renderer.committed_tex.texture,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            &self.renderer.upload_scratch,
        );
        self.renderer
            .committed_tex
            .mark_full_dirty(self.renderer.canvas_width, self.renderer.canvas_height);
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
        premultiply_srgb_rgba8(rgba, &mut self.renderer.upload_scratch);
        write_rgba_subrect(
            queue,
            &self.renderer.committed_tex.texture,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            x,
            y,
            width,
            height,
            &self.renderer.upload_scratch,
        );
        self.renderer.committed_tex.mark_dirty_rect(
            x,
            y,
            width,
            height,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
        );
    }

    pub fn upload_overlay(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        premultiply_srgb_rgba8(rgba, &mut self.renderer.upload_scratch);
        write_rgba_texture(
            queue,
            &self.renderer.overlay_tex.texture,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            &self.renderer.upload_scratch,
        );
        self.renderer
            .overlay_tex
            .mark_full_dirty(self.renderer.canvas_width, self.renderer.canvas_height);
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
        premultiply_srgb_rgba8(rgba, &mut self.renderer.upload_scratch);
        write_rgba_subrect(
            queue,
            &self.renderer.overlay_tex.texture,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            x,
            y,
            width,
            height,
            &self.renderer.upload_scratch,
        );
        self.renderer.overlay_tex.mark_dirty_rect(
            x,
            y,
            width,
            height,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
        );
    }

    pub fn upload_proposal(&mut self, queue: &wgpu::Queue, rgba: &[u8]) {
        premultiply_srgb_rgba8(rgba, &mut self.renderer.upload_scratch);
        write_rgba_texture(
            queue,
            &self.renderer.proposal_tex.texture,
            self.renderer.canvas_width,
            self.renderer.canvas_height,
            &self.renderer.upload_scratch,
        );
        self.renderer
            .proposal_tex
            .mark_full_dirty(self.renderer.canvas_width, self.renderer.canvas_height);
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
                self.renderer.canvas_width,
                self.renderer.canvas_height,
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
                    self.renderer.canvas_width,
                    self.renderer.canvas_height,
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
            self.renderer.live_stroke.mark_dirty_rect(
                x0,
                y0,
                x1.saturating_sub(x0),
                y1.saturating_sub(y0),
                self.renderer.canvas_width,
                self.renderer.canvas_height,
            );
            self.renderer.live_stroke_bounds = Some(match self.renderer.live_stroke_bounds {
                Some([px0, py0, px1, py1]) => [px0.min(x0), py0.min(y0), px1.max(x1), py1.max(y1)],
                None => [x0, y0, x1, y1],
            });
        }
        self.renderer.live_stroke_has_content = true;
    }

    pub fn update_uniforms(&mut self, queue: &wgpu::Queue, uniforms: &PresentUniforms) {
        let mut adjusted = *uniforms;
        adjusted.surface_is_srgb = u32::from(self.renderer.surface_is_srgb);
        self.renderer.last_uniforms = adjusted;
        queue.write_buffer(&self.renderer.uniform_buf, 0, bytemuck::bytes_of(&adjusted));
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
