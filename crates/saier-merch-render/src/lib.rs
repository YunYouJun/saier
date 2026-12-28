//! Cross-platform `wgpu 31` unified stage renderer for Saier Merch Studio.
//!
//! Works both attached to a native surface (`CAMetalLayer` on Apple, DX12 `SwapChainPanel` on
//! Windows) and headlessly for offscreen video frame rendering and automated GPU regression tests.

pub mod mask;
pub mod state;

#[cfg(any(target_vendor = "apple", target_os = "windows"))]
use std::ffi::c_void;
use std::time::Duration;

use thiserror::Error;
use wgpu::util::DeviceExt;

pub use mask::{rasterize_contour_mask, CONTOUR_MASK_SIZE};
pub use state::{
    CompareAngle, CompareReference, MerchFrameEvents, MerchStageParams, StageTheme, StageUniforms,
    StageViewMode,
};

/// Errors produced by [`MerchGpuRenderer`].
#[derive(Debug, Error)]
pub enum MerchRenderError {
    #[error("No compatible GPU adapter found")]
    NoAdapter,
    #[error("Failed to create GPU device: {0}")]
    Device(String),
    #[error("Surface creation failed: {0}")]
    Surface(String),
    #[error("Invalid texture dimensions or buffer size: {0}")]
    InvalidBuffer(String),
    #[error("GPU readback failed: {0}")]
    Readback(String),
}

struct AttachedSurface {
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    needs_reconfigure: bool,
    pixel_w: u32,
    pixel_h: u32,
}

/// Self-contained `wgpu 31` renderer driving all 6 merch stage view modes.
pub struct MerchGpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    target_format: wgpu::TextureFormat,
    pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    sampler: wgpu::Sampler,
    artwork_tex: wgpu::Texture,
    artwork_view: wgpu::TextureView,
    foil_tex: wgpu::Texture,
    foil_view: wgpu::TextureView,
    text_tex: wgpu::Texture,
    text_view: wgpu::TextureView,
    contour_tex: wgpu::Texture,
    contour_view: wgpu::TextureView,
    bind_group: wgpu::BindGroup,
    surface: Option<AttachedSurface>,
    presented_frames: u64,
    pending_artwork: Option<(u32, u32, Vec<u8>)>,
    pending_foil: Option<(u32, u32, Vec<u8>)>,
    pending_text: Option<(u32, u32, Vec<u8>)>,
    pending_contour: Option<(u32, u32, Vec<u8>)>,
    offscreen_tex: Option<(u32, u32, wgpu::Texture)>,
}

fn create_rgba_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn create_linear_rgba_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
) -> (wgpu::Texture, wgpu::TextureView) {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: width.max(1),
            height: height.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

#[allow(clippy::too_many_arguments)]
fn build_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    artwork_view: &wgpu::TextureView,
    foil_view: &wgpu::TextureView,
    text_view: &wgpu::TextureView,
    contour_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("merch_stage_bind_group"),
        layout,
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform_buffer.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(artwork_view),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::TextureView(foil_view),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(text_view),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: wgpu::BindingResource::TextureView(contour_view),
            },
        ],
    })
}

fn write_rgba_texture(queue: &wgpu::Queue, tex: &wgpu::Texture, w: u32, h: u32, rgba: &[u8]) {
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(w * 4),
            rows_per_image: Some(h),
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
}

fn select_backends() -> wgpu::Backends {
    #[cfg(target_vendor = "apple")]
    {
        wgpu::Backends::METAL
    }
    #[cfg(target_os = "windows")]
    {
        wgpu::Backends::DX12
    }
    #[cfg(all(unix, not(target_vendor = "apple")))]
    {
        wgpu::Backends::VULKAN | wgpu::Backends::GL
    }
}

fn select_instance_flags() -> wgpu::InstanceFlags {
    // Avoid `wgpu-hal 31` running its Metal render ICB probe against iOS Simulator's `MTLSimDevice`,
    // which aborts with SIGABRT in `newIndirectCommandBufferWithDescriptor:maxCommandCount:options:`.
    // `saier-merch-render` only draws a single fullscreen triangle, so ICB lowering is unused.
    #[cfg(target_os = "ios")]
    {
        wgpu::InstanceFlags::from_build_config() | wgpu::InstanceFlags::STRICT_WEBGPU_COMPLIANCE
    }
    #[cfg(not(target_os = "ios"))]
    {
        wgpu::InstanceFlags::from_build_config()
    }
}

fn acquire_adapter(
    instance: &wgpu::Instance,
    compatible_surface: Option<&wgpu::Surface<'_>>,
) -> Result<wgpu::Adapter, MerchRenderError> {
    if let Ok(adapter) =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::HighPerformance,
            compatible_surface,
            force_fallback_adapter: false,
            apply_limit_buckets: false,
        }))
    {
        return Ok(adapter);
    }

    if let Ok(adapter) =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference: wgpu::PowerPreference::LowPower,
            compatible_surface,
            force_fallback_adapter: true,
            apply_limit_buckets: false,
        }))
    {
        return Ok(adapter);
    }

    // On iOS Simulator (`MTLSimDevice`), `STRICT_WEBGPU_COMPLIANCE` avoids the crashing render
    // ICB probe during `Adapter::open`, but causes `wgpu-core`'s `request_adapter` to filter out
    // `MTLSimDevice` for lacking `CORE_FEATURES_AND_LIMITS`. Enumerating via Metal HAL bypasses
    // only that `request_adapter` filter while keeping `STRICT_WEBGPU_COMPLIANCE` active.
    #[cfg(target_os = "ios")]
    {
        use wgpu::hal::Instance as _;
        let exposed = unsafe {
            instance
                .as_hal::<wgpu::hal::api::Metal>()
                .and_then(|hal_inst| hal_inst.enumerate_adapters(None).into_iter().next())
        }
        .ok_or(MerchRenderError::NoAdapter)?;
        return Ok(unsafe { instance.create_adapter_from_hal::<wgpu::hal::api::Metal>(exposed) });
    }

    #[cfg(not(target_os = "ios"))]
    Err(MerchRenderError::NoAdapter)
}

impl MerchGpuRenderer {
    fn from_instance_and_surface(
        instance: wgpu::Instance,
        surface: Option<(wgpu::Surface<'static>, u32, u32)>,
    ) -> Result<Self, MerchRenderError> {
        let adapter = acquire_adapter(&instance, surface.as_ref().map(|(s, _, _)| s))?;

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("saier_merch_device"),
            required_limits: wgpu::Limits::downlevel_defaults().using_resolution(adapter.limits()),
            ..wgpu::DeviceDescriptor::default()
        }))
        .map_err(|e| MerchRenderError::Device(e.to_string()))?;

        let (target_format, attached_surface) = if let Some((surf, pw, ph)) = surface {
            let caps = surf.get_capabilities(&adapter);
            let format = caps
                .formats
                .iter()
                .copied()
                .find(|f| f.has_srgb_suffix())
                .or_else(|| caps.formats.first().copied())
                .unwrap_or(wgpu::TextureFormat::Bgra8UnormSrgb);
            let alpha_mode = caps
                .alpha_modes
                .first()
                .copied()
                .unwrap_or(wgpu::CompositeAlphaMode::Opaque);
            let max_dim = device.limits().max_texture_dimension_2d.max(1);
            let config = wgpu::SurfaceConfiguration {
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                format,
                width: pw.clamp(1, max_dim),
                height: ph.clamp(1, max_dim),
                present_mode: wgpu::PresentMode::Fifo,
                alpha_mode,
                view_formats: vec![],
                desired_maximum_frame_latency: 2,
                color_space: wgpu::SurfaceColorSpace::Auto,
            };
            surf.configure(&device, &config);
            (
                format,
                Some(AttachedSurface {
                    surface: surf,
                    pixel_w: config.width,
                    pixel_h: config.height,
                    config,
                    needs_reconfigure: false,
                }),
            )
        } else {
            (wgpu::TextureFormat::Rgba8UnormSrgb, None)
        };

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("merch_stage_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });

        let bind_group_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("merch_stage_bgl"),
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
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        multisampled: false,
                        view_dimension: wgpu::TextureViewDimension::D2,
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    },
                    count: None,
                },
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("merch_stage_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("merch_stage_pipeline"),
            layout: Some(&pipeline_layout),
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
                    format: target_format,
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

        let default_uniforms = StageUniforms::from_params(
            &MerchStageParams::new(
                saier_merch_core::template::builtin_print_templates()[0]
                    .spec
                    .clone(),
            ),
            1.0,
            1.0,
        );
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("merch_stage_uniforms"),
            contents: bytemuck::bytes_of(&default_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("merch_stage_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..wgpu::SamplerDescriptor::default()
        });

        let (artwork_tex, artwork_view) = create_rgba_texture(&device, "merch_artwork", 1, 1);
        let (foil_tex, foil_view) = create_linear_rgba_texture(&device, "merch_foil", 1, 1);
        let (text_tex, text_view) = create_rgba_texture(&device, "merch_text", 1, 1);
        let (contour_tex, contour_view) =
            create_linear_rgba_texture(&device, "merch_contour", 1, 1);

        let bind_group = build_bind_group(
            &device,
            &bind_group_layout,
            &uniform_buffer,
            &sampler,
            &artwork_view,
            &foil_view,
            &text_view,
            &contour_view,
        );

        Ok(Self {
            device,
            queue,
            target_format,
            pipeline,
            bind_group_layout,
            uniform_buffer,
            sampler,
            artwork_tex,
            artwork_view,
            foil_tex,
            foil_view,
            text_tex,
            text_view,
            contour_tex,
            contour_view,
            bind_group,
            surface: attached_surface,
            presented_frames: 0,
            pending_artwork: None,
            pending_foil: None,
            pending_text: None,
            pending_contour: None,
            offscreen_tex: None,
        })
    }

    /// Create a headless renderer for offscreen MP4 frame rendering and automated GPU tests.
    pub fn new_headless() -> Result<Self, MerchRenderError> {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: select_backends(),
            flags: select_instance_flags(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        Self::from_instance_and_surface(instance, None)
    }

    /// Attach a `CAMetalLayer` pointer on Apple platforms (macOS / iOS / iPadOS).
    ///
    /// # Safety
    /// `ca_metal_layer` must be a valid `CAMetalLayer*` that remains alive until
    /// [`Self::detach_surface`] or drop completes.
    #[cfg(target_vendor = "apple")]
    pub unsafe fn new_for_metal_layer(
        ca_metal_layer: *mut c_void,
        pixel_w: u32,
        pixel_h: u32,
    ) -> Result<Self, MerchRenderError> {
        if ca_metal_layer.is_null() || pixel_w == 0 || pixel_h == 0 {
            return Err(MerchRenderError::Surface(
                "Invalid CAMetalLayer or dimensions".to_owned(),
            ));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::METAL,
            flags: select_instance_flags(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                ca_metal_layer,
            ))
            .map_err(|e| MerchRenderError::Surface(e.to_string()))?;
        Self::from_instance_and_surface(instance, Some((surface, pixel_w, pixel_h)))
    }

    /// Attach a WinUI 3 `ISwapChainPanelNative` COM pointer on Windows (`DX12`).
    ///
    /// # Safety
    /// `swapchain_panel` must be a valid `ISwapChainPanelNative*` COM pointer that remains alive
    /// until [`Self::detach_surface`] or drop completes.
    #[cfg(target_os = "windows")]
    pub unsafe fn new_for_swapchain_panel(
        swapchain_panel: *mut c_void,
        pixel_w: u32,
        pixel_h: u32,
    ) -> Result<Self, MerchRenderError> {
        if swapchain_panel.is_null() || pixel_w == 0 || pixel_h == 0 {
            return Err(MerchRenderError::Surface(
                "Invalid SwapChainPanel or dimensions".to_owned(),
            ));
        }
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            flags: select_instance_flags(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface = instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::SwapChainPanel(swapchain_panel))
            .map_err(|e| MerchRenderError::Surface(e.to_string()))?;
        Self::from_instance_and_surface(instance, Some((surface, pixel_w, pixel_h)))
    }

    /// Number of frames successfully presented via `surface_texture.present()`.
    #[must_use]
    pub const fn presented_frames(&self) -> u64 {
        self.presented_frames
    }

    /// Wait for pending GPU work to finish before releasing the attached native surface.
    pub fn detach_surface(&mut self) {
        if let Some(surface) = self.surface.take() {
            let _ = self.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(2)),
            });
            drop(surface);
        }
    }

    /// Update the desired surface pixel dimensions; reconfiguration happens safely on next frame.
    pub fn resize(&mut self, pixel_w: u32, pixel_h: u32) {
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);
        let clamped_w = pixel_w.min(max_dim);
        let clamped_h = pixel_h.min(max_dim);
        if clamped_w == 0 || clamped_h == 0 {
            return;
        }
        if let Some(surf) = &mut self.surface {
            if surf.pixel_w != clamped_w || surf.pixel_h != clamped_h {
                surf.pixel_w = clamped_w;
                surf.pixel_h = clamped_h;
                surf.config.width = clamped_w;
                surf.config.height = clamped_h;
                surf.needs_reconfigure = true;
            }
        }
    }

    /// Stage artwork RGBA8 pixels for upload inside the next active render frame.
    pub fn set_artwork(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        if width > 0 && height > 0 && rgba.len() == (width as usize * height as usize * 4) {
            self.pending_artwork = Some((width, height, rgba));
        }
    }

    /// Stage custom foil mask RGBA8 pixels for upload inside the next active render frame.
    pub fn set_foil_mask(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        if width > 0 && height > 0 && rgba.len() == (width as usize * height as usize * 4) {
            self.pending_foil = Some((width, height, rgba));
        }
    }

    /// Clear any uploaded foil mask back to a 1×1 transparent texture.
    pub fn clear_foil_mask(&mut self) {
        self.pending_foil = Some((1, 1, vec![0, 0, 0, 0]));
    }

    /// Stage natively rasterized poster title/signature RGBA8 pixels (`CoreText` / `DirectWrite`).
    pub fn set_text_overlay(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        if width > 0 && height > 0 && rgba.len() == (width as usize * height as usize * 4) {
            self.pending_text = Some((width, height, rgba));
        }
    }

    /// Clear any uploaded text overlay texture.
    pub fn clear_text_overlay(&mut self) {
        self.pending_text = Some((1, 1, vec![0, 0, 0, 0]));
    }

    /// Stage a contour mask RGBA8 texture produced by [`rasterize_contour_mask`].
    pub fn set_contour_mask(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        if width > 0 && height > 0 && rgba.len() == (width as usize * height as usize * 4) {
            self.pending_contour = Some((width, height, rgba));
        }
    }

    fn flush_pending_uploads(&mut self) {
        let mut rebuilt = false;
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);

        if let Some((w, h, rgba)) = self.pending_artwork.take() {
            if w <= max_dim && h <= max_dim {
                if self.artwork_tex.width() != w || self.artwork_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_artwork", w, h);
                    self.artwork_tex = t;
                    self.artwork_view = v;
                    rebuilt = true;
                }
                write_rgba_texture(&self.queue, &self.artwork_tex, w, h, &rgba);
            }
        }
        if let Some((w, h, rgba)) = self.pending_foil.take() {
            if w <= max_dim && h <= max_dim {
                if self.foil_tex.width() != w || self.foil_tex.height() != h {
                    let (t, v) = create_linear_rgba_texture(&self.device, "merch_foil", w, h);
                    self.foil_tex = t;
                    self.foil_view = v;
                    rebuilt = true;
                }
                write_rgba_texture(&self.queue, &self.foil_tex, w, h, &rgba);
            }
        }
        if let Some((w, h, rgba)) = self.pending_text.take() {
            if w <= max_dim && h <= max_dim {
                if self.text_tex.width() != w || self.text_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_text", w, h);
                    self.text_tex = t;
                    self.text_view = v;
                    rebuilt = true;
                }
                write_rgba_texture(&self.queue, &self.text_tex, w, h, &rgba);
            }
        }
        if let Some((w, h, rgba)) = self.pending_contour.take() {
            if w <= max_dim && h <= max_dim {
                if self.contour_tex.width() != w || self.contour_tex.height() != h {
                    let (t, v) = create_linear_rgba_texture(&self.device, "merch_contour", w, h);
                    self.contour_tex = t;
                    self.contour_view = v;
                    rebuilt = true;
                }
                write_rgba_texture(&self.queue, &self.contour_tex, w, h, &rgba);
            }
        }

        if rebuilt {
            self.bind_group = build_bind_group(
                &self.device,
                &self.bind_group_layout,
                &self.uniform_buffer,
                &self.sampler,
                &self.artwork_view,
                &self.foil_view,
                &self.text_view,
                &self.contour_view,
            );
        }
    }

    fn encode_pass(&self, encoder: &mut wgpu::CommandEncoder, target_view: &wgpu::TextureView) {
        let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("merch_stage_pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: target_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            occlusion_query_set: None,
            timestamp_writes: None,
            multiview_mask: None,
        });
        rpass.set_pipeline(&self.pipeline);
        rpass.set_bind_group(0, &self.bind_group, &[]);
        rpass.draw(0..3, 0..1);
    }

    /// Render a single frame to the attached native surface.
    ///
    /// Strictly acquires the `wgpu::SurfaceTexture` before any `queue.write_*` upload and handles
    /// every `CurrentSurfaceTexture` variant without configuring on `Occluded` or `Timeout`.
    pub fn render_to_surface(&mut self, params: &MerchStageParams) -> bool {
        let (pixel_w, pixel_h) = {
            let Some(surf) = &mut self.surface else {
                return false;
            };
            if surf.needs_reconfigure {
                surf.surface.configure(&self.device, &surf.config);
                surf.needs_reconfigure = false;
            }
            (surf.pixel_w, surf.pixel_h)
        };

        let surface_texture = match self.surface.as_ref().unwrap().surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex) => tex,
            wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                if let Some(surf) = &mut self.surface {
                    surf.needs_reconfigure = true;
                }
                tex
            }
            wgpu::CurrentSurfaceTexture::Occluded | wgpu::CurrentSurfaceTexture::Timeout => {
                return false;
            }
            wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Lost
            | wgpu::CurrentSurfaceTexture::Validation => {
                if let Some(surf) = &mut self.surface {
                    surf.needs_reconfigure = true;
                }
                return false;
            }
        };

        // Uploads strictly happen after acquiring the surface drawable.
        self.flush_pending_uploads();
        let uniforms = StageUniforms::from_params(params, pixel_w as f32, pixel_h as f32);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("merch_stage_surface_encoder"),
            });
        self.encode_pass(&mut encoder, &view);
        self.queue.submit(Some(encoder.finish()));
        self.queue.present(surface_texture);
        self.presented_frames += 1;
        true
    }

    /// Render the stage offscreen at `width × height` and read back straight RGBA8 pixels.
    pub fn render_offscreen_rgba(
        &mut self,
        params: &MerchStageParams,
        width: u32,
        height: u32,
    ) -> Result<Vec<u8>, MerchRenderError> {
        if width == 0 || height == 0 {
            return Err(MerchRenderError::InvalidBuffer(
                "Offscreen dimensions must be non-zero".to_owned(),
            ));
        }

        let reuse = self
            .offscreen_tex
            .as_ref()
            .is_some_and(|(tw, th, _)| *tw == width && *th == height);
        if !reuse {
            let tex = self.device.create_texture(&wgpu::TextureDescriptor {
                label: Some("merch_offscreen_target"),
                size: wgpu::Extent3d {
                    width,
                    height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: self.target_format,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
                view_formats: &[],
                texture_binding_view_dimension: None,
            });
            self.offscreen_tex = Some((width, height, tex));
        }

        self.flush_pending_uploads();
        let uniforms = StageUniforms::from_params(params, width as f32, height as f32);
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));

        let unpadded_bpr = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buffer_size = u64::from(padded_bpr) * u64::from(height);

        let readback = self.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("merch_offscreen_readback"),
            size: buffer_size,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });

        let target_tex = &self.offscreen_tex.as_ref().unwrap().2;
        let view = target_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("merch_offscreen_encoder"),
            });
        self.encode_pass(&mut encoder, &view);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: target_tex,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded_bpr),
                    rows_per_image: Some(height),
                },
            },
            wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
        );
        self.queue.submit(Some(encoder.finish()));

        let slice = readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        let deadline = std::time::Instant::now() + Duration::from_secs(30);
        loop {
            match rx.try_recv() {
                Ok(res) => {
                    res.map_err(|e| MerchRenderError::Readback(e.to_string()))?;
                    break;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => {
                    return Err(MerchRenderError::Readback(
                        "GPU readback channel disconnected".to_owned(),
                    ));
                }
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    if std::time::Instant::now() >= deadline {
                        return Err(MerchRenderError::Readback(
                            "GPU readback timed out after 30s".to_owned(),
                        ));
                    }
                    let _ = self.device.poll(wgpu::PollType::Wait {
                        submission_index: None,
                        timeout: Some(Duration::from_secs(1)),
                    });
                }
            }
        }

        let mapped = slice
            .get_mapped_range()
            .map_err(|e| MerchRenderError::Readback(e.to_string()))?;
        let mut out = vec![0u8; (unpadded_bpr * height) as usize];
        let is_bgra = matches!(
            self.target_format,
            wgpu::TextureFormat::Bgra8Unorm | wgpu::TextureFormat::Bgra8UnormSrgb
        );
        for row in 0..height as usize {
            let src = &mapped
                [row * padded_bpr as usize..row * padded_bpr as usize + unpadded_bpr as usize];
            let dst = &mut out[row * unpadded_bpr as usize..(row + 1) * unpadded_bpr as usize];
            dst.copy_from_slice(src);
            if is_bgra {
                for px in dst.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
            }
        }
        drop(mapped);
        readback.unmap();
        Ok(out)
    }
}

impl Drop for MerchGpuRenderer {
    fn drop(&mut self) {
        self.detach_surface();
    }
}
