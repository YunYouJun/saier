use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

use saier_brush::{diffusion_step_count, MediaPhysicsParams};
use saier_scene::ImpastoLighting;

use crate::engine::GpuError;

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct WatercolorParamsGpu {
    width: u32,
    height: u32,
    water_diffusion: f32,
    granulation: f32,
    backrun_strength: f32,
    pigment_mix: f32,
    pigment_luminance_preserve: f32,
    lock_alpha: u32,
}

const _: () = assert!(std::mem::size_of::<WatercolorParamsGpu>() == 32);

#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
struct ImpastoShadeParamsGpu {
    width: u32,
    height: u32,
    padded_height: u32,
    padded_gloss: u32,
    light_dir: [f32; 3],
    ndotl_flat: f32,
    half_dir: [f32; 3],
    slope_scale: f32,
    specular: f32,
    _pad0: u32,
    _pad1: u32,
    _pad2: u32,
}

const _: () = assert!(std::mem::size_of::<ImpastoShadeParamsGpu>() == 64);

#[inline]
fn normalize3(v: [f32; 3]) -> [f32; 3] {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if len <= 1e-6 {
        [0.0, 0.0, 1.0]
    } else {
        let inv = 1.0 / len;
        [v[0] * inv, v[1] * inv, v[2] * inv]
    }
}

fn bgl_uniform(binding: u32) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility: wgpu::ShaderStages::COMPUTE,
        ty: wgpu::BindingType::Buffer {
            ty: wgpu::BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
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

fn check_compute_limits(
    device: &wgpu::Device,
    width: u32,
    height: u32,
    max_requested_bytes: u64,
) -> Result<(), GpuError> {
    let limits = device.limits();
    let max_storage_limit = limits
        .max_storage_buffer_binding_size
        .min(limits.max_buffer_size);
    if max_requested_bytes > max_storage_limit {
        let max_pixels = max_storage_limit / 16;
        let max_dim = (max_pixels as f64).sqrt().floor().min(f64::from(u32::MAX)) as u32;
        return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
            width,
            height,
            max_dim,
        });
    }
    let wg_x = width.div_ceil(16);
    let wg_y = height.div_ceil(16);
    let max_wg = limits.max_compute_workgroups_per_dimension;
    if wg_x > max_wg || wg_y > max_wg {
        return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
            width,
            height,
            max_dim: max_wg.saturating_mul(16),
        });
    }
    Ok(())
}

/// Compiled WGSL compute pipelines for M9-02 watercolor diffusion/granulation/backrun and impasto relief shading.
pub struct GpuMediaPhysicsPipelines {
    wc_diffuse_bgl: wgpu::BindGroupLayout,
    wc_gran_bgl: wgpu::BindGroupLayout,
    impasto_bgl: wgpu::BindGroupLayout,
    wc_diffuse_pipeline: wgpu::ComputePipeline,
    wc_gran_pipeline: wgpu::ComputePipeline,
    impasto_pipeline: wgpu::ComputePipeline,
}

impl GpuMediaPhysicsPipelines {
    /// Compiles and caches all media-physics WGSL compute pipelines on `device`.
    #[must_use]
    pub fn new(device: &wgpu::Device) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("saier-media-physics-wgsl"),
            source: wgpu::ShaderSource::Wgsl(
                concat!(
                    include_str!("shaders/color_common.wgsl"),
                    "\n",
                    include_str!("shaders/pigment_common.wgsl"),
                    "\n",
                    include_str!("shaders/media_physics.wgsl"),
                )
                .into(),
            ),
        });

        let wc_diffuse_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-wc-diffuse-bgl"),
            entries: &[
                bgl_uniform(0),
                bgl_storage(1, true),
                bgl_storage(2, true),
                bgl_storage(3, true),
                bgl_storage(4, false),
                bgl_storage(5, false),
            ],
        });

        let wc_gran_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-wc-gran-bgl"),
            entries: &[
                bgl_uniform(0),
                bgl_storage(1, true),
                bgl_storage(2, true),
                bgl_storage(3, true),
                bgl_storage(4, false),
            ],
        });

        let impasto_bgl = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("saier-impasto-shade-bgl"),
            entries: &[
                bgl_uniform(6),
                bgl_storage(7, true),
                bgl_storage(8, true),
                bgl_storage(9, true),
                bgl_storage(10, false),
            ],
        });

        let wc_diffuse_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-wc-diffuse-layout"),
            bind_group_layouts: &[Some(&wc_diffuse_bgl)],
            immediate_size: 0,
        });
        let wc_gran_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-wc-gran-layout"),
            bind_group_layouts: &[Some(&wc_gran_bgl)],
            immediate_size: 0,
        });
        let impasto_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("saier-impasto-shade-layout"),
            bind_group_layouts: &[Some(&impasto_bgl)],
            immediate_size: 0,
        });

        let wc_diffuse_pipeline =
            device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
                label: Some("saier-wc-diffuse-pipeline"),
                layout: Some(&wc_diffuse_layout),
                module: &shader,
                entry_point: Some("watercolor_diffuse_step"),
                compilation_options: wgpu::PipelineCompilationOptions::default(),
                cache: None,
            });
        let wc_gran_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("saier-wc-gran-pipeline"),
            layout: Some(&wc_gran_layout),
            module: &shader,
            entry_point: Some("watercolor_granulation_and_backrun"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });
        let impasto_pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("saier-impasto-shade-pipeline"),
            layout: Some(&impasto_layout),
            module: &shader,
            entry_point: Some("impasto_relief_shade"),
            compilation_options: wgpu::PipelineCompilationOptions::default(),
            cache: None,
        });

        Self {
            wc_diffuse_bgl,
            wc_gran_bgl,
            impasto_bgl,
            wc_diffuse_pipeline,
            wc_gran_pipeline,
            impasto_pipeline,
        }
    }

    /// Runs deterministic watercolor Jacobi ping-pong diffusion, paper-valley granulation,
    /// and coffee-ring backrun on premultiplied linear RGBA buffers via GPU compute.
    #[allow(clippy::too_many_arguments)]
    pub fn diffuse_watercolor_buffers(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &mut [[f32; 4]],
        wetness: &mut [f32],
        paper_height: &[f32],
        width: u32,
        height: u32,
        params: &MediaPhysicsParams,
        lock_alpha: bool,
    ) -> Result<(), GpuError> {
        let Some(len) = (width as usize).checked_mul(height as usize) else {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width,
                height,
                max_dim: device
                    .limits()
                    .max_compute_workgroups_per_dimension
                    .saturating_mul(16),
            });
        };
        if len == 0 {
            return Ok(());
        }
        let color_bytes = (len as u64).saturating_mul(16);
        let scalar_bytes = (len as u64).saturating_mul(4);
        check_compute_limits(device, width, height, color_bytes.max(scalar_bytes))?;
        if color.len() < len || wetness.len() < len || paper_height.len() < len {
            return Ok(());
        }

        let steps = diffusion_step_count(params.water_diffusion);
        let gran = params.granulation.clamp(0.0, 1.0);
        let backrun = params.backrun_strength.clamp(0.0, 1.0);
        if steps == 0 && gran <= 1e-4 && backrun <= 1e-4 {
            return Ok(());
        }

        let gpu_params = WatercolorParamsGpu {
            width,
            height,
            water_diffusion: params.water_diffusion.clamp(0.0, 1.0),
            granulation: gran,
            backrun_strength: backrun,
            pigment_mix: params.pigment_mix.clamp(0.0, 1.0),
            pigment_luminance_preserve: params.pigment_luminance_preserve.clamp(0.0, 1.0),
            lock_alpha: u32::from(lock_alpha),
        };

        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wc-params-buf"),
            contents: bytemuck::bytes_of(&gpu_params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let color_a = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wc-color-a"),
            contents: bytemuck::cast_slice(&color[..len]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let color_b = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wc-color-b"),
            size: color_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let wet_a = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wc-wet-a"),
            contents: bytemuck::cast_slice(&wetness[..len]),
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
        });
        let wet_b = (steps > 0).then(|| {
            device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wc-wet-b"),
                size: scalar_bytes,
                usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            })
        });
        let paper_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("wc-paper-height"),
            contents: bytemuck::cast_slice(&paper_height[..len]),
            usage: wgpu::BufferUsages::STORAGE,
        });

        let wg_x = width.div_ceil(16);
        let wg_y = height.div_ceil(16);
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("wc-media-physics-encoder"),
        });

        let mut color_in_is_a = true;
        let mut wet_in_is_a = true;

        if let Some(ref wet_b_buf) = wet_b {
            let bg_ab = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("wc-diffuse-ab-bg"),
                layout: &self.wc_diffuse_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: color_a.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wet_a.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: paper_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: color_b.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 5,
                        resource: wet_b_buf.as_entire_binding(),
                    },
                ],
            });
            let bg_ba = (steps > 1).then(|| {
                device.create_bind_group(&wgpu::BindGroupDescriptor {
                    label: Some("wc-diffuse-ba-bg"),
                    layout: &self.wc_diffuse_bgl,
                    entries: &[
                        wgpu::BindGroupEntry {
                            binding: 0,
                            resource: params_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 1,
                            resource: color_b.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 2,
                            resource: wet_b_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 3,
                            resource: paper_buf.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 4,
                            resource: color_a.as_entire_binding(),
                        },
                        wgpu::BindGroupEntry {
                            binding: 5,
                            resource: wet_a.as_entire_binding(),
                        },
                    ],
                })
            });

            for _ in 0..steps {
                let bg = if color_in_is_a {
                    &bg_ab
                } else {
                    bg_ba.as_ref().expect("steps > 1 creates bg_ba")
                };
                let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                    label: Some("wc-diffuse-step-pass"),
                    timestamp_writes: None,
                });
                pass.set_pipeline(&self.wc_diffuse_pipeline);
                pass.set_bind_group(0, bg, &[]);
                pass.dispatch_workgroups(wg_x, wg_y, 1);
                color_in_is_a = !color_in_is_a;
                wet_in_is_a = !wet_in_is_a;
            }
        }

        if gran > 1e-4 || backrun > 1e-4 {
            let (src_color, dst_color) = if color_in_is_a {
                (&color_a, &color_b)
            } else {
                (&color_b, &color_a)
            };
            let src_wet = if wet_in_is_a {
                &wet_a
            } else {
                wet_b
                    .as_ref()
                    .expect("wet_b exists when wet_in_is_a is false")
            };
            let bg_gran = device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("wc-gran-backrun-bg"),
                layout: &self.wc_gran_bgl,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: params_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: src_color.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: src_wet.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: paper_buf.as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 4,
                        resource: dst_color.as_entire_binding(),
                    },
                ],
            });
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("wc-gran-backrun-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.wc_gran_pipeline);
            pass.set_bind_group(0, &bg_gran, &[]);
            pass.dispatch_workgroups(wg_x, wg_y, 1);
            color_in_is_a = !color_in_is_a;
        }

        let final_color_buf = if color_in_is_a { &color_a } else { &color_b };
        let color_readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wc-color-readback"),
            size: color_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        encoder.copy_buffer_to_buffer(final_color_buf, 0, &color_readback, 0, color_bytes);

        let wet_readback = (steps > 0).then(|| {
            let final_wet_buf = if wet_in_is_a {
                &wet_a
            } else {
                wet_b.as_ref().expect("wet_b exists when steps > 0")
            };
            let buf = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("wc-wet-readback"),
                size: scalar_bytes,
                usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            encoder.copy_buffer_to_buffer(final_wet_buf, 0, &buf, 0, scalar_bytes);
            buf
        });

        queue.submit(Some(encoder.finish()));

        let color_slice = color_readback.slice(..);
        let (tx_c, rx_c) = std::sync::mpsc::channel();
        color_slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx_c.send(res);
        });

        let rx_w = wet_readback.as_ref().map(|buf| {
            let slice = buf.slice(..);
            let (tx_w, rx_w) = std::sync::mpsc::channel();
            slice.map_async(wgpu::MapMode::Read, move |res| {
                let _ = tx_w.send(res);
            });
            rx_w
        });

        let _ = device.poll(wgpu::PollType::Wait {
            submission_index: None,
            timeout: None,
        });

        rx_c.recv()
            .map_err(|e| GpuError::BufferMap(e.to_string()))?
            .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
        {
            let mapped = color_slice
                .get_mapped_range()
                .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
            let out_slice: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
            color[..len].copy_from_slice(out_slice);
        }
        color_readback.unmap();

        if let (Some(buf), Some(rx_w)) = (wet_readback, rx_w) {
            rx_w.recv()
                .map_err(|e| GpuError::BufferMap(e.to_string()))?
                .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
            let slice = buf.slice(..);
            {
                let mapped = slice
                    .get_mapped_range()
                    .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
                let out_slice: &[f32] = bytemuck::cast_slice(&mapped);
                wetness[..len].copy_from_slice(out_slice);
            }
            buf.unmap();
        }

        Ok(())
    }

    /// Applies directional Sobel-normal + Blinn-Phong impasto relief shading onto a premultiplied
    /// linear RGBA buffer via GPU compute.
    #[allow(clippy::too_many_arguments)]
    pub fn apply_impasto_relief_buffer(
        &self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        color: &mut [[f32; 4]],
        width: u32,
        height: u32,
        height_map: &[f32],
        gloss_map: &[f32],
        lighting: ImpastoLighting,
    ) -> Result<(), GpuError> {
        if width == 0 || height == 0 || !lighting.is_active() {
            return Ok(());
        }
        let Some(pixel_count) = (width as usize).checked_mul(height as usize) else {
            return Err(GpuError::CanvasDimensionsExceedDeviceLimit {
                width,
                height,
                max_dim: device
                    .limits()
                    .max_compute_workgroups_per_dimension
                    .saturating_mul(16),
            });
        };
        let color_bytes = (pixel_count as u64).saturating_mul(16);
        check_compute_limits(device, width, height, color_bytes)?;
        if color.len() < pixel_count {
            return Ok(());
        }

        let padded_w = (width as usize) + 2;
        let padded_h = (height as usize) + 2;
        let padded_count = padded_w.saturating_mul(padded_h);
        let height_is_padded = if height_map.len() >= padded_count {
            true
        } else if height_map.len() >= pixel_count {
            false
        } else {
            return Ok(());
        };
        let gloss_is_padded = if gloss_map.len() >= padded_count {
            true
        } else if gloss_map.len() >= pixel_count {
            false
        } else {
            return Ok(());
        };

        let lighting = lighting.sanitized();
        if !lighting.is_active() {
            return Ok(());
        }

        let slope_scale = 2.4 * lighting.strength;
        let light_dir = lighting.light_direction();
        let ndotl_flat = light_dir[2].max(0.15);
        let half_dir = normalize3([light_dir[0], light_dir[1], light_dir[2] + 1.0]);

        let gpu_params = ImpastoShadeParamsGpu {
            width,
            height,
            padded_height: u32::from(height_is_padded),
            padded_gloss: u32::from(gloss_is_padded),
            light_dir,
            ndotl_flat,
            half_dir,
            slope_scale,
            specular: lighting.specular,
            _pad0: 0,
            _pad1: 0,
            _pad2: 0,
        };

        let height_len = if height_is_padded {
            padded_count
        } else {
            pixel_count
        };
        let gloss_len = if gloss_is_padded {
            padded_count
        } else {
            pixel_count
        };
        let height_bytes = (height_len as u64).saturating_mul(4);
        let gloss_bytes = (gloss_len as u64).saturating_mul(4);
        check_compute_limits(
            device,
            width,
            height,
            color_bytes.max(height_bytes).max(gloss_bytes),
        )?;

        let params_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("impasto-params-buf"),
            contents: bytemuck::bytes_of(&gpu_params),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let color_in_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("impasto-color-in"),
            contents: bytemuck::cast_slice(&color[..pixel_count]),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let height_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("impasto-height-map"),
            contents: bytemuck::cast_slice(&height_map[..height_len]),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let gloss_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("impasto-gloss-map"),
            contents: bytemuck::cast_slice(&gloss_map[..gloss_len]),
            usage: wgpu::BufferUsages::STORAGE,
        });
        let color_out_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("impasto-color-out"),
            size: color_bytes,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("impasto-readback"),
            size: color_bytes,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("impasto-shade-bg"),
            layout: &self.impasto_bgl,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: params_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: color_in_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 8,
                    resource: height_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 9,
                    resource: gloss_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 10,
                    resource: color_out_buf.as_entire_binding(),
                },
            ],
        });

        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("impasto-shade-encoder"),
        });
        {
            let mut pass = encoder.begin_compute_pass(&wgpu::ComputePassDescriptor {
                label: Some("impasto-shade-pass"),
                timestamp_writes: None,
            });
            pass.set_pipeline(&self.impasto_pipeline);
            pass.set_bind_group(0, &bind_group, &[]);
            pass.dispatch_workgroups(width.div_ceil(16), height.div_ceil(16), 1);
        }
        encoder.copy_buffer_to_buffer(&color_out_buf, 0, &readback_buf, 0, color_bytes);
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
        rx.recv()
            .map_err(|e| GpuError::BufferMap(e.to_string()))?
            .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;

        {
            let mapped = slice
                .get_mapped_range()
                .map_err(|e| GpuError::BufferMap(format!("{e:?}")))?;
            let out_slice: &[[f32; 4]] = bytemuck::cast_slice(&mapped);
            color[..pixel_count].copy_from_slice(out_slice);
        }
        readback_buf.unmap();

        Ok(())
    }
}
