//! Cross-platform `wgpu 31` unified stage renderer for YunMerch (云造).
//!
//! Combines two pipelines sharing one device, surface, and mipmapped texture set:
//! - A 2D SDF stage shader (`shader.wgsl`) for Flat, Showcase, Booth, Compare (minted ¥1 coins &
//!   ISO bank card), and Motion scenes.
//! - A true 3D 4× MSAA PBR pipeline (`mockup3d.wgsl` + `mesh3d.rs`) ported from
//!   `packages/print-web/src/printMockup3d.ts` for real-time 3D mockups.
//!
//! Works both attached to a native surface (`CAMetalLayer` on Apple, DX12 `SwapChainPanel` on
//! Windows) and headlessly for offscreen video frame rendering and automated GPU regression tests.

pub mod mask;
pub mod mesh3d;
pub mod mipmap;
pub mod reference;
pub mod state;

#[cfg(any(target_vendor = "apple", target_os = "windows"))]
use std::ffi::c_void;
use std::time::Duration;

use thiserror::Error;
use wgpu::util::DeviceExt;

pub use mask::{rasterize_contour_mask, CONTOUR_MASK_SIZE, CONTOUR_SDF_RANGE};
pub use mesh3d::{build_mockup_mesh, compute_frame_and_shadow, Mesh3DData, Mesh3DKey, Vertex3D};
pub use mipmap::{generate_rgba_mipmaps, mip_level_count};
pub use reference::{mint_bank_card_rgba, mint_coin_rgba};
pub use state::{
    CompareAngle, CompareReference, MerchFrameEvents, MerchStageParams, Mockup3dUniforms,
    StageTheme, StageUniforms, StageViewMode,
};

const MSAA_SAMPLE_COUNT: u32 = 4;
/// Cap retained offscreen readback staging buffer to 32 MiB (~2896×2896 RGBA8) so
/// one-off 8K MCP exports do not pin 256 MiB for the rest of the session.
const MAX_RETAINED_OFFSCREEN_READBACK_BYTES: u64 = 32 * 1024 * 1024;

// shader.wgsl uses 17 vec4s (including the cut kind in style_extra.w), then the bead array.
const _: () = assert!(std::mem::offset_of!(StageUniforms, shaker_beads) == 17 * 16);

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

struct CachedMesh3D {
    key: Mesh3DKey,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    data: Mesh3DData,
    wall_shadow: Option<[f32; 4]>,
}

struct MsaaTargets3D {
    width: u32,
    height: u32,
    _color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    _depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
}

/// Self-contained `wgpu 31` renderer driving all 6 merch stage view modes.
pub struct MerchGpuRenderer {
    device: wgpu::Device,
    queue: wgpu::Queue,
    adapter_info: wgpu::AdapterInfo,
    target_format: wgpu::TextureFormat,
    // 2D stage pipeline (Flat / Showcase / Booth / Compare / Motion)
    pipeline: wgpu::RenderPipeline,
    shaker_pipeline: wgpu::RenderPipeline,
    peel_pipeline: wgpu::RenderPipeline,
    open_pipeline: wgpu::RenderPipeline,
    bind_group_layout: wgpu::BindGroupLayout,
    uniform_buffer: wgpu::Buffer,
    sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    // 3D MSAA PBR pipeline (Mockup3d)
    m3d_bgl: wgpu::BindGroupLayout,
    m3d_bind_group: wgpu::BindGroup,
    m3d_uniform_buffer: wgpu::Buffer,
    m3d_studio_pipeline: wgpu::RenderPipeline,
    m3d_opaque_pipeline: wgpu::RenderPipeline,
    m3d_blend_back_pipeline: wgpu::RenderPipeline,
    m3d_art_blend_pipeline: wgpu::RenderPipeline,
    m3d_blend_front_pipeline: wgpu::RenderPipeline,
    m3d_targets: Option<MsaaTargets3D>,
    m3d_mesh: Option<CachedMesh3D>,
    // Shared mipmapped textures
    artwork_tex: wgpu::Texture,
    artwork_view: wgpu::TextureView,
    foil_tex: wgpu::Texture,
    foil_view: wgpu::TextureView,
    text_tex: wgpu::Texture,
    text_view: wgpu::TextureView,
    contour_tex: wgpu::Texture,
    contour_view: wgpu::TextureView,
    ref_tex: wgpu::Texture,
    ref_view: wgpu::TextureView,
    // Lazily minted CPU caches for reference coin/card textures
    ref_cache: [Option<(u32, u32, Vec<u8>)>; 3],
    active_ref_kind: Option<CompareReference>,
    // Surface & deferred staging uploads
    surface: Option<AttachedSurface>,
    presented_frames: u64,
    pending_artwork: Option<(u32, u32, Vec<u8>)>,
    pending_foil: Option<(u32, u32, Vec<u8>)>,
    pending_text: Option<(u32, u32, Vec<u8>)>,
    pending_contour: Option<(u32, u32, Vec<u8>)>,
    pending_ref: Option<(CompareReference, u32, u32, Vec<u8>)>,
    offscreen_tex: Option<(u32, u32, wgpu::Texture)>,
    offscreen_view: Option<wgpu::TextureView>,
    offscreen_readback: Option<(u64, wgpu::Buffer)>,
}

fn create_rgba_texture(
    device: &wgpu::Device,
    label: &str,
    width: u32,
    height: u32,
    is_srgb: bool,
) -> (wgpu::Texture, wgpu::TextureView) {
    let w = width.max(1);
    let h = height.max(1);
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: mip_level_count(w, h),
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: if is_srgb {
            wgpu::TextureFormat::Rgba8UnormSrgb
        } else {
            wgpu::TextureFormat::Rgba8Unorm
        },
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
        texture_binding_view_dimension: None,
    });
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    (tex, view)
}

fn write_texture_with_mipmaps(
    queue: &wgpu::Queue,
    tex: &wgpu::Texture,
    w: u32,
    h: u32,
    rgba: &[u8],
    is_srgb: bool,
) {
    let levels = generate_rgba_mipmaps(w, h, rgba, is_srgb);
    for (mip_idx, (mw, mh, data)) in levels.iter().enumerate() {
        queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: tex,
                mip_level: mip_idx as u32,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            data,
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(mw * 4),
                rows_per_image: Some(*mh),
            },
            wgpu::Extent3d {
                width: *mw,
                height: *mh,
                depth_or_array_layers: 1,
            },
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn build_stage_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    artwork_view: &wgpu::TextureView,
    foil_view: &wgpu::TextureView,
    text_view: &wgpu::TextureView,
    contour_view: &wgpu::TextureView,
    ref_view: &wgpu::TextureView,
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
            wgpu::BindGroupEntry {
                binding: 6,
                resource: wgpu::BindingResource::TextureView(ref_view),
            },
        ],
    })
}

fn build_m3d_bind_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform_buffer: &wgpu::Buffer,
    sampler: &wgpu::Sampler,
    artwork_view: &wgpu::TextureView,
    foil_view: &wgpu::TextureView,
) -> wgpu::BindGroup {
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("merch_m3d_bind_group"),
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
        ],
    })
}

fn vertex_3d_layout() -> wgpu::VertexBufferLayout<'static> {
    const ATTRS: [wgpu::VertexAttribute; 4] = wgpu::vertex_attr_array![
        0 => Float32x3,
        1 => Float32x3,
        2 => Float32x2,
        3 => Float32,
    ];
    wgpu::VertexBufferLayout {
        array_stride: std::mem::size_of::<Vertex3D>() as wgpu::BufferAddress,
        step_mode: wgpu::VertexStepMode::Vertex,
        attributes: &ATTRS,
    }
}

fn alpha_blend_separate() -> wgpu::BlendState {
    wgpu::BlendState {
        color: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::SrcAlpha,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
        alpha: wgpu::BlendComponent {
            src_factor: wgpu::BlendFactor::One,
            dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
            operation: wgpu::BlendOperation::Add,
        },
    }
}

#[allow(clippy::too_many_arguments)]
fn create_m3d_mesh_pipeline(
    device: &wgpu::Device,
    label: &str,
    layout: &wgpu::PipelineLayout,
    shader: &wgpu::ShaderModule,
    target_format: wgpu::TextureFormat,
    cull_mode: Option<wgpu::Face>,
    depth_write_enabled: bool,
    blend: Option<wgpu::BlendState>,
) -> wgpu::RenderPipeline {
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some(label),
        layout: Some(layout),
        vertex: wgpu::VertexState {
            module: shader,
            entry_point: Some("vs_mesh"),
            buffers: &[Some(vertex_3d_layout())],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: shader,
            entry_point: Some("fs_mesh"),
            targets: &[Some(wgpu::ColorTargetState {
                format: target_format,
                blend,
                write_mask: wgpu::ColorWrites::ALL,
            })],
            compilation_options: wgpu::PipelineCompilationOptions::default(),
        }),
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode,
            ..wgpu::PrimitiveState::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: wgpu::TextureFormat::Depth24Plus,
            depth_write_enabled: Some(depth_write_enabled),
            depth_compare: Some(wgpu::CompareFunction::Less),
            stencil: wgpu::StencilState::default(),
            bias: wgpu::DepthBiasState::default(),
        }),
        multisample: wgpu::MultisampleState {
            count: MSAA_SAMPLE_COUNT,
            mask: !0,
            alpha_to_coverage_enabled: false,
        },
        multiview_mask: None,
        cache: None,
    })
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

fn texture_entry(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::FRAGMENT,
        ty: wgpu::BindingType::Texture {
            multisampled: false,
            view_dimension: wgpu::TextureViewDimension::D2,
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
        },
        count: None,
    }
}

#[cfg(target_os = "windows")]
fn resolve_windows_dxc_path(
    allow_env_override: bool,
) -> Result<std::path::PathBuf, MerchRenderError> {
    let missing_err = |path: &std::path::Path| {
        MerchRenderError::Device(format!(
            "Required Windows DXC shader compiler (dxcompiler.dll) not found at {}; run scripts/ensure-merch-dxc.ps1 or place Microsoft dxcompiler.dll + dxil.dll beside the executable.",
            path.display()
        ))
    };

    if allow_env_override {
        if let Some(raw) = std::env::var_os("SAIER_MERCH_DXC_PATH") {
            if !raw.is_empty() {
                let path = std::path::PathBuf::from(raw);
                return if path.is_file() {
                    Ok(path)
                } else {
                    Err(missing_err(&path))
                };
            }
        }
        if let Some(raw) = std::env::var_os("WGPU_DX12_COMPILER") {
            if !raw.is_empty() {
                let lower = raw.to_string_lossy().to_ascii_lowercase();
                if !matches!(
                    lower.as_str(),
                    "fxc" | "auto" | "dxc" | "dynamicdxc" | "staticdxc"
                ) {
                    let path = std::path::PathBuf::from(raw);
                    return if path.is_file() {
                        Ok(path)
                    } else {
                        Err(missing_err(&path))
                    };
                }
            }
        }
    }

    let exe_path = std::env::current_exe().map_err(|e| {
        MerchRenderError::Device(format!(
            "Failed to locate current executable to resolve app-local dxcompiler.dll: {e}"
        ))
    })?;
    let exe_dir = exe_path.parent().ok_or_else(|| {
        MerchRenderError::Device(format!(
            "Failed to resolve parent directory of executable {} for app-local dxcompiler.dll",
            exe_path.display()
        ))
    })?;
    let app_local = exe_dir.join("dxcompiler.dll");
    if app_local.is_file() {
        Ok(app_local)
    } else {
        Err(missing_err(&app_local))
    }
}

#[cfg(target_os = "windows")]
fn windows_instance_descriptor(
    allow_env_override: bool,
    flags: wgpu::InstanceFlags,
) -> Result<wgpu::InstanceDescriptor, MerchRenderError> {
    let dxc_path = resolve_windows_dxc_path(allow_env_override)?;
    let mut desc = wgpu::InstanceDescriptor::new_without_display_handle();
    desc.backends = wgpu::Backends::DX12;
    desc.flags = flags;
    desc.backend_options.dx12.shader_compiler = wgpu::Dx12Compiler::DynamicDxc {
        dxc_path: dxc_path.to_string_lossy().into_owned(),
    };
    Ok(desc)
}

impl MerchGpuRenderer {
    fn from_instance_and_surface(
        instance: wgpu::Instance,
        surface: Option<(wgpu::Surface<'static>, u32, u32)>,
    ) -> Result<Self, MerchRenderError> {
        let adapter = acquire_adapter(&instance, surface.as_ref().map(|(s, _, _)| s))?;
        let adapter_info = adapter.get_info();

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

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("merch_stage_sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            anisotropy_clamp: 8,
            ..wgpu::SamplerDescriptor::default()
        });

        // ---------------------------------------------------------------------
        // 2D stage pipeline (`shader.wgsl`)
        // ---------------------------------------------------------------------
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
                texture_entry(2),
                texture_entry(3),
                texture_entry(4),
                texture_entry(5),
                texture_entry(6),
            ],
        });

        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("merch_stage_pipeline_layout"),
            bind_group_layouts: &[Some(&bind_group_layout)],
            immediate_size: 0,
        });

        let make_stage = |label, entry| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs_main"),
                    buffers: &[],
                    compilation_options: wgpu::PipelineCompilationOptions::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry),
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
            })
        };

        let pipeline = make_stage("merch_stage_pipeline", "fs_main");
        let shaker_pipeline = make_stage("merch_shaker_pipeline", "fs_shaker");
        let peel_pipeline = make_stage("merch_peel_pipeline", "fs_peel");
        let open_pipeline = make_stage("merch_open_pipeline", "fs_open");

        let default_spec = saier_merch_core::template::builtin_print_templates()[0]
            .spec
            .clone();
        let default_params = MerchStageParams::new(default_spec);
        let default_uniforms = StageUniforms::from_params_with_srgb(
            &default_params,
            1.0,
            1.0,
            target_format.has_srgb_suffix(),
        );
        let uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("merch_stage_uniforms"),
            contents: bytemuck::bytes_of(&default_uniforms),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        // ---------------------------------------------------------------------
        // 3D MSAA PBR pipeline (`mockup3d.wgsl`)
        // ---------------------------------------------------------------------
        let m3d_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("merch_m3d_shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("mockup3d.wgsl").into()),
        });

        let m3d_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("merch_m3d_bgl"),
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
                texture_entry(2),
                texture_entry(3),
            ],
        });

        let m3d_pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("merch_m3d_pipeline_layout"),
            bind_group_layouts: &[Some(&m3d_bgl)],
            immediate_size: 0,
        });

        let m3d_studio_pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("merch_m3d_studio_pipeline"),
            layout: Some(&m3d_pipeline_layout),
            vertex: wgpu::VertexState {
                module: &m3d_shader,
                entry_point: Some("vs_studio"),
                buffers: &[],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            },
            fragment: Some(wgpu::FragmentState {
                module: &m3d_shader,
                entry_point: Some("fs_studio"),
                targets: &[Some(wgpu::ColorTargetState {
                    format: target_format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
                compilation_options: wgpu::PipelineCompilationOptions::default(),
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: Some(wgpu::DepthStencilState {
                format: wgpu::TextureFormat::Depth24Plus,
                depth_write_enabled: Some(false),
                depth_compare: Some(wgpu::CompareFunction::Always),
                stencil: wgpu::StencilState::default(),
                bias: wgpu::DepthBiasState::default(),
            }),
            multisample: wgpu::MultisampleState {
                count: MSAA_SAMPLE_COUNT,
                mask: !0,
                alpha_to_coverage_enabled: false,
            },
            multiview_mask: None,
            cache: None,
        });

        let m3d_opaque_pipeline = create_m3d_mesh_pipeline(
            &device,
            "merch_m3d_opaque",
            &m3d_pipeline_layout,
            &m3d_shader,
            target_format,
            Some(wgpu::Face::Back),
            true,
            None,
        );
        let m3d_blend_back_pipeline = create_m3d_mesh_pipeline(
            &device,
            "merch_m3d_blend_back",
            &m3d_pipeline_layout,
            &m3d_shader,
            target_format,
            Some(wgpu::Face::Front),
            false,
            Some(alpha_blend_separate()),
        );
        let m3d_art_blend_pipeline = create_m3d_mesh_pipeline(
            &device,
            "merch_m3d_art_blend",
            &m3d_pipeline_layout,
            &m3d_shader,
            target_format,
            Some(wgpu::Face::Back),
            true,
            Some(alpha_blend_separate()),
        );
        let m3d_blend_front_pipeline = create_m3d_mesh_pipeline(
            &device,
            "merch_m3d_blend_front",
            &m3d_pipeline_layout,
            &m3d_shader,
            target_format,
            Some(wgpu::Face::Back),
            false,
            Some(alpha_blend_separate()),
        );

        let default_m3d_u = Mockup3dUniforms::from_params(
            &default_params,
            [
                [1.0, 0.0, 0.0, 0.0],
                [0.0, 1.0, 0.0, 0.0],
                [0.0, 0.0, 1.0, 0.0],
            ],
            [1.0, 1.0, 0.0, 0.0],
            [0.0, 0.0, 1.0, 0.1],
            false,
            0.0,
            0.0,
            true,
            false,
            target_format.has_srgb_suffix(),
        );
        let m3d_uniform_buffer = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("merch_m3d_uniforms"),
            contents: bytemuck::bytes_of(&default_m3d_u),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });

        // ---------------------------------------------------------------------
        // Shared mipmapped textures
        // ---------------------------------------------------------------------
        let (artwork_tex, artwork_view) = create_rgba_texture(&device, "merch_artwork", 1, 1, true);
        let (foil_tex, foil_view) = create_rgba_texture(&device, "merch_foil", 1, 1, false);
        let (text_tex, text_view) = create_rgba_texture(&device, "merch_text", 1, 1, true);
        let (contour_tex, contour_view) =
            create_rgba_texture(&device, "merch_contour", 1, 1, false);
        let (ref_tex, ref_view) = create_rgba_texture(&device, "merch_ref", 1, 1, true);

        let bind_group = build_stage_bind_group(
            &device,
            &bind_group_layout,
            &uniform_buffer,
            &sampler,
            &artwork_view,
            &foil_view,
            &text_view,
            &contour_view,
            &ref_view,
        );
        let m3d_bind_group = build_m3d_bind_group(
            &device,
            &m3d_bgl,
            &m3d_uniform_buffer,
            &sampler,
            &artwork_view,
            &foil_view,
        );

        Ok(Self {
            device,
            queue,
            adapter_info,
            target_format,
            pipeline,
            shaker_pipeline,
            peel_pipeline,
            open_pipeline,
            bind_group_layout,
            uniform_buffer,
            sampler,
            bind_group,
            m3d_bgl,
            m3d_bind_group,
            m3d_uniform_buffer,
            m3d_studio_pipeline,
            m3d_opaque_pipeline,
            m3d_blend_back_pipeline,
            m3d_art_blend_pipeline,
            m3d_blend_front_pipeline,
            m3d_targets: None,
            m3d_mesh: None,
            artwork_tex,
            artwork_view,
            foil_tex,
            foil_view,
            text_tex,
            text_view,
            contour_tex,
            contour_view,
            ref_tex,
            ref_view,
            ref_cache: [None, None, None],
            active_ref_kind: None,
            surface: attached_surface,
            presented_frames: 0,
            pending_artwork: None,
            pending_foil: None,
            pending_text: None,
            pending_contour: None,
            pending_ref: None,
            offscreen_tex: None,
            offscreen_view: None,
            offscreen_readback: None,
        })
    }

    /// Adapter metadata for diagnostics and backend/driver inspection.
    #[must_use]
    pub fn adapter_info(&self) -> &wgpu::AdapterInfo {
        &self.adapter_info
    }

    /// Create a headless renderer for offscreen MP4 frame rendering and automated GPU tests.
    pub fn new_headless() -> Result<Self, MerchRenderError> {
        #[cfg(target_os = "windows")]
        let instance = wgpu::Instance::new(windows_instance_descriptor(
            true,
            select_instance_flags().with_env(),
        )?);
        #[cfg(not(target_os = "windows"))]
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: select_backends(),
            flags: select_instance_flags().with_env(),
            ..wgpu::InstanceDescriptor::new_without_display_handle_from_env()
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
        let instance =
            wgpu::Instance::new(windows_instance_descriptor(false, select_instance_flags())?);
        let surface = instance
            .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::SwapChainPanel(swapchain_panel))
            .map_err(|e| MerchRenderError::Surface(e.to_string()))?;
        Self::from_instance_and_surface(instance, Some((surface, pixel_w, pixel_h)))
    }

    /// Number of frames successfully presented via `queue.present()`.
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

    /// Stage straight-alpha sRGB RGBA8 for upload inside the next active render frame.
    /// Preserve coverage for clear stock. Vinyl is composited over white in the shaders.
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

    /// Stage a contour SDF mask RGBA8 texture produced by [`rasterize_contour_mask`].
    pub fn set_contour_mask(&mut self, width: u32, height: u32, rgba: Vec<u8>) {
        if width > 0 && height > 0 && rgba.len() == (width as usize * height as usize * 4) {
            self.pending_contour = Some((width, height, rgba));
        }
    }

    fn ensure_reference_staged(&mut self, kind: CompareReference) {
        if self.active_ref_kind == Some(kind) && self.pending_ref.is_none() {
            return;
        }
        let idx = kind.as_u32() as usize;
        if self.ref_cache[idx].is_none() {
            let minted = match kind {
                CompareReference::Coin2019 => mint_coin_rgba(true),
                CompareReference::Coin1999 => mint_coin_rgba(false),
                CompareReference::BankCard => mint_bank_card_rgba(),
            };
            self.ref_cache[idx] = Some(minted);
        }
        if let Some((w, h, ref data)) = self.ref_cache[idx] {
            self.pending_ref = Some((kind, w, h, data.clone()));
        }
    }

    fn flush_pending_uploads(&mut self) {
        let mut stage_rebuilt = false;
        let mut m3d_rebuilt = false;
        let max_dim = self.device.limits().max_texture_dimension_2d.max(1);

        if let Some((w, h, rgba)) = self.pending_artwork.take() {
            if w <= max_dim && h <= max_dim {
                if self.artwork_tex.width() != w || self.artwork_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_artwork", w, h, true);
                    self.artwork_tex = t;
                    self.artwork_view = v;
                    stage_rebuilt = true;
                    m3d_rebuilt = true;
                }
                write_texture_with_mipmaps(&self.queue, &self.artwork_tex, w, h, &rgba, true);
            }
        }
        if let Some((w, h, rgba)) = self.pending_foil.take() {
            if w <= max_dim && h <= max_dim {
                if self.foil_tex.width() != w || self.foil_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_foil", w, h, false);
                    self.foil_tex = t;
                    self.foil_view = v;
                    stage_rebuilt = true;
                    m3d_rebuilt = true;
                }
                write_texture_with_mipmaps(&self.queue, &self.foil_tex, w, h, &rgba, false);
            }
        }
        if let Some((w, h, rgba)) = self.pending_text.take() {
            if w <= max_dim && h <= max_dim {
                if self.text_tex.width() != w || self.text_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_text", w, h, true);
                    self.text_tex = t;
                    self.text_view = v;
                    stage_rebuilt = true;
                }
                write_texture_with_mipmaps(&self.queue, &self.text_tex, w, h, &rgba, true);
            }
        }
        if let Some((w, h, rgba)) = self.pending_contour.take() {
            if w <= max_dim && h <= max_dim {
                if self.contour_tex.width() != w || self.contour_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_contour", w, h, false);
                    self.contour_tex = t;
                    self.contour_view = v;
                    stage_rebuilt = true;
                }
                write_texture_with_mipmaps(&self.queue, &self.contour_tex, w, h, &rgba, false);
            }
        }
        if let Some((kind, w, h, rgba)) = self.pending_ref.take() {
            if w <= max_dim && h <= max_dim {
                if self.ref_tex.width() != w || self.ref_tex.height() != h {
                    let (t, v) = create_rgba_texture(&self.device, "merch_ref", w, h, true);
                    self.ref_tex = t;
                    self.ref_view = v;
                    stage_rebuilt = true;
                }
                write_texture_with_mipmaps(&self.queue, &self.ref_tex, w, h, &rgba, true);
                self.active_ref_kind = Some(kind);
            }
        }

        if stage_rebuilt {
            self.bind_group = build_stage_bind_group(
                &self.device,
                &self.bind_group_layout,
                &self.uniform_buffer,
                &self.sampler,
                &self.artwork_view,
                &self.foil_view,
                &self.text_view,
                &self.contour_view,
                &self.ref_view,
            );
        }
        if m3d_rebuilt {
            self.m3d_bind_group = build_m3d_bind_group(
                &self.device,
                &self.m3d_bgl,
                &self.m3d_uniform_buffer,
                &self.sampler,
                &self.artwork_view,
                &self.foil_view,
            );
        }
    }

    fn ensure_m3d_targets(&mut self, width: u32, height: u32) {
        let reuse = self
            .m3d_targets
            .as_ref()
            .is_some_and(|t| t.width == width && t.height == height);
        if reuse {
            return;
        }
        let color_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("merch_m3d_msaa_color"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLE_COUNT,
            dimension: wgpu::TextureDimension::D2,
            format: self.target_format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("merch_m3d_msaa_depth"),
            size: wgpu::Extent3d {
                width,
                height,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: MSAA_SAMPLE_COUNT,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth24Plus,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
            texture_binding_view_dimension: None,
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        self.m3d_targets = Some(MsaaTargets3D {
            width,
            height,
            _color_tex: color_tex,
            color_view,
            _depth_tex: depth_tex,
            depth_view,
        });
    }

    fn ensure_m3d_mesh(&mut self, params: &MerchStageParams) {
        if self
            .m3d_mesh
            .as_ref()
            .is_some_and(|m| m.key.matches(params))
        {
            return;
        }
        let key = Mesh3DKey::from_params(params);
        let data = build_mockup_mesh(params);
        let vbuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("merch_m3d_vbuf"),
                contents: bytemuck::cast_slice(&data.vertices),
                usage: wgpu::BufferUsages::VERTEX,
            });
        let ibuf = self
            .device
            .create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("merch_m3d_ibuf"),
                contents: bytemuck::cast_slice(&data.indices),
                usage: wgpu::BufferUsages::INDEX,
            });
        // Suspended acrylic uses a projected wall shadow instead of the floor ellipse.
        let wall_shadow = (data.punch_radius > 0.0).then(|| {
            let longest = data.page_width.max(data.page_height);
            [
                data.page_width / longest,
                data.page_height / longest,
                data.bounds_points
                    .iter()
                    .map(|p| p[1])
                    .fold(f32::NEG_INFINITY, f32::max),
                f32::from(key.contour_sig.is_some()),
            ]
        });
        self.m3d_mesh = Some(CachedMesh3D {
            wall_shadow,
            key,
            vbuf,
            ibuf,
            data,
        });
    }

    fn prepare_and_encode(
        &mut self,
        params: &MerchStageParams,
        width: u32,
        height: u32,
        encoder: &mut wgpu::CommandEncoder,
        target_view: &wgpu::TextureView,
    ) {
        let output_is_srgb = self.target_format.has_srgb_suffix();
        if params.view_mode == StageViewMode::Mockup3d {
            self.ensure_m3d_targets(width, height);
            self.ensure_m3d_mesh(params);
            let cached = self.m3d_mesh.as_ref().unwrap();
            let mesh_ref = &cached.data;
            let aspect = width as f32 / height.max(1) as f32;
            let (rot, frame_slope, shadow) = compute_frame_and_shadow(
                mesh_ref,
                params.camera_yaw,
                params.camera_pitch,
                params.zoom,
                aspect,
            );
            let u3d = Mockup3dUniforms::from_params(
                params,
                rot,
                frame_slope,
                cached.wall_shadow.unwrap_or(shadow),
                mesh_ref.is_stand,
                mesh_ref.punch_y,
                mesh_ref.punch_radius,
                mesh_ref.is_badge_ring,
                mesh_ref.is_heart,
                output_is_srgb,
            );
            self.queue
                .write_buffer(&self.m3d_uniform_buffer, 0, bytemuck::bytes_of(&u3d));

            let targets = self.m3d_targets.as_ref().unwrap();
            let mut rpass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("merch_m3d_pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &targets.color_view,
                    depth_slice: None,
                    resolve_target: Some(target_view),
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Discard,
                    },
                })],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &targets.depth_view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.0),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                occlusion_query_set: None,
                timestamp_writes: None,
                multiview_mask: None,
            });

            // 1. Studio radial backdrop + perspective contact shadow
            rpass.set_pipeline(&self.m3d_studio_pipeline);
            rpass.set_bind_group(0, &self.m3d_bind_group, &[]);
            rpass.draw(0..3, 0..1);

            // 2. Real 3D mesh pass (5-layer glass/art sort for acrylic standees/keychains, single opaque pass otherwise)
            rpass.set_vertex_buffer(0, cached.vbuf.slice(..));
            rpass.set_index_buffer(cached.ibuf.slice(..), wgpu::IndexFormat::Uint32);
            let total_indices = cached.data.indices.len() as u32;
            if let (Some(base_start), Some(slab_start)) =
                (cached.data.glass_start, cached.data.slab_glass_start)
            {
                if slab_start >= base_start && total_indices >= slab_start {
                    // Back faces of oval base & die-cut slab
                    rpass.set_pipeline(&self.m3d_blend_back_pipeline);
                    rpass.set_bind_group(0, &self.m3d_bind_group, &[]);
                    if slab_start > base_start {
                        rpass.draw_indexed(base_start..slab_start, 0, 0..1);
                    }
                    if total_indices > slab_start {
                        rpass.draw_indexed(slab_start..total_indices, 0, 0..1);
                    }
                    // Registered artwork sandwich (front + mirrored back)
                    rpass.set_pipeline(&self.m3d_art_blend_pipeline);
                    rpass.set_bind_group(0, &self.m3d_bind_group, &[]);
                    if base_start > 0 {
                        rpass.draw_indexed(0..base_start, 0, 0..1);
                    }
                    // Front faces of die-cut slab & oval base
                    rpass.set_pipeline(&self.m3d_blend_front_pipeline);
                    rpass.set_bind_group(0, &self.m3d_bind_group, &[]);
                    if total_indices > slab_start {
                        rpass.draw_indexed(slab_start..total_indices, 0, 0..1);
                    }
                    if slab_start > base_start {
                        rpass.draw_indexed(base_start..slab_start, 0, 0..1);
                    }
                }
            } else if total_indices > 0 {
                rpass.set_pipeline(&self.m3d_opaque_pipeline);
                rpass.set_bind_group(0, &self.m3d_bind_group, &[]);
                rpass.draw_indexed(0..total_indices, 0, 0..1);
            }
            return;
        }

        // 2D SDF stage pass
        let uniforms = StageUniforms::from_params_with_srgb(
            params,
            width as f32,
            height as f32,
            output_is_srgb,
        );
        self.queue
            .write_buffer(&self.uniform_buffer, 0, bytemuck::bytes_of(&uniforms));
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
        let active_pipeline = if params.view_mode == StageViewMode::Motion {
            match params.motion.action {
                saier_merch_core::motion::MotionAction::Shaker => &self.shaker_pipeline,
                saier_merch_core::motion::MotionAction::Peel => &self.peel_pipeline,
                saier_merch_core::motion::MotionAction::Open => &self.open_pipeline,
                _ => &self.pipeline,
            }
        } else {
            &self.pipeline
        };
        rpass.set_pipeline(active_pipeline);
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
        if params.view_mode == StageViewMode::Compare {
            self.ensure_reference_staged(params.compare_ref);
        }
        self.flush_pending_uploads();

        let view = surface_texture
            .texture
            .create_view(&wgpu::TextureViewDescriptor::default());
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("merch_stage_surface_encoder"),
            });
        self.prepare_and_encode(params, pixel_w, pixel_h, &mut encoder, &view);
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
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            self.offscreen_tex = Some((width, height, tex));
            self.offscreen_view = Some(view);
        }

        if params.view_mode == StageViewMode::Compare {
            self.ensure_reference_staged(params.compare_ref);
        }
        self.flush_pending_uploads();

        let unpadded_bpr = width * 4;
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT;
        let padded_bpr = unpadded_bpr.div_ceil(align) * align;
        let buffer_size = u64::from(padded_bpr) * u64::from(height);

        let (readback_cap, readback) = match self.offscreen_readback.take() {
            Some((cap, buf))
                if cap >= buffer_size
                    && cap <= buffer_size.saturating_mul(4).max(16 * 1024 * 1024) =>
            {
                (cap, buf)
            }
            _ => (
                buffer_size,
                self.device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("merch_offscreen_readback"),
                    size: buffer_size,
                    usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                    mapped_at_creation: false,
                }),
            ),
        };

        let target_tex = self.offscreen_tex.as_ref().unwrap().2.clone();
        let view = self.offscreen_view.as_ref().unwrap().clone();
        let mut encoder = self
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("merch_offscreen_encoder"),
            });
        self.prepare_and_encode(params, width, height, &mut encoder, &view);
        encoder.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &target_tex,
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

        let slice = readback.slice(0..buffer_size);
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
        if readback_cap <= MAX_RETAINED_OFFSCREEN_READBACK_BYTES {
            self.offscreen_readback = Some((readback_cap, readback));
        }
        Ok(out)
    }
}

impl Drop for MerchGpuRenderer {
    fn drop(&mut self) {
        self.offscreen_view = None;
        self.offscreen_readback = None;
        self.detach_surface();
    }
}
