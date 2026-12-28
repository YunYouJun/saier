//! C-ABI bridge exposing [`StudioController`] and `wgpu` Metal presentation to native macOS shells.

pub mod protocol;

use std::ffi::{c_char, c_void, CStr, CString};
use std::slice;
use std::sync::{Arc, LazyLock};
use std::time::{Duration, Instant};

use saier_gpu::{
    AcrylicPrintMode, GpuEngine, PresentRenderer, PrintMockup3dFinish, PrintMockup3dParams,
    PrintMockup3dPreset, PrintMockup3dRenderer,
};
#[cfg(any(target_vendor = "apple", target_os = "windows"))]
use saier_gpu::{GpuConfig, SwapchainLatencyMode};
use saier_scene::NodeId;
use saier_studio::blender_runtime::BlenderMockupFoilSide;
use saier_studio::controller::{
    publish_staged_project_checked, ActiveTool, SaveConflictPolicy, StudioAction, StudioController,
    UntitledCanvasNumbers, NAV_SIZE, THUMB_SIZE,
};
use saier_studio::cursor::CanvasNavState;
use saier_studio::i18n::Locale;

use crate::protocol::{
    apply_mac_command, build_selection_overlay, build_snapshot, MacStudioCommand,
};

struct GpuSurfaceState {
    // Declare in drop order: render resources -> swapchain surface -> device/queue -> instance.
    present: PresentRenderer,
    surface: wgpu::Surface<'static>,
    gpu: Arc<GpuEngine>,
    _instance: wgpu::Instance,
    surface_config: wgpu::SurfaceConfiguration,
    pixel_w: u32,
    pixel_h: u32,
    needs_reconfigure: bool,
}

/// Lightweight C-ABI snapshot of the current canvas viewport transform and overlay presence.
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SaierViewportState {
    pub viewport_revision: u64,
    pub zoom: f32,
    pub rotation_deg: f32,
    pub pan_x: f32,
    pub pan_y: f32,
    pub flip_h: bool,
    pub has_viewport_overlays: bool,
}

/// Opaque engine handle owned by the native host shell.
///
/// # Threading & Lifetime Contract
///
/// - Each [`SaierStudioHandle`] is single-owner / externally serialized (for example, confined to the
///   macOS `MainActor`). Concurrent calls on the same handle, or overlapping calls with
///   [`saier_studio_destroy`], are undefined behavior.
/// - Any `ca_metal_layer` pointer passed to [`saier_studio_attach_metal_layer`] must remain valid
///   until [`saier_studio_detach_metal_layer`] or [`saier_studio_destroy`] completes.
pub struct SaierStudioHandle {
    ctrl: StudioController,
    gpu_state: Option<GpuSurfaceState>,
    logical_w: f32,
    logical_h: f32,
    state_revision: u64,
    viewport_revision: u64,
    selection_overlay_revision: u64,
    presented_frames: u64,
    viewport_dirty: bool,
    has_centered: bool,
    last_frame_instant: Instant,
    last_thumb_refresh: Instant,
    mockup_3d: Option<PrintMockup3dRenderer>,
    mockup_3d_upload_key: Option<(u64, PrintMockup3dPreset, bool)>,
    mockup_3d_buf: Vec<u8>,
}

impl SaierStudioHandle {
    fn new_internal() -> Self {
        saier_studio::diagnostics::install_panic_hook();
        static UNTITLED_NUMBERS: LazyLock<Arc<UntitledCanvasNumbers>> =
            LazyLock::new(|| Arc::new(UntitledCanvasNumbers::default()));
        let mut ctrl = StudioController::new_with_untitled_numbers(
            Locale::detect_system(),
            UNTITLED_NUMBERS.clone(),
        );
        ctrl.set_external_chrome_host(true);
        ctrl.set_prefer_macos_native_update_asset(cfg!(target_os = "macos"));
        #[cfg(not(target_os = "ios"))]
        ctrl.init_desktop_session_with_options(true);
        ctrl.refresh_layer_thumbnails();
        ctrl.refresh_navigator_thumbnail();
        let now = Instant::now();
        Self {
            ctrl,
            gpu_state: None,
            logical_w: 1200.0,
            logical_h: 800.0,
            state_revision: 1,
            viewport_revision: 1,
            selection_overlay_revision: 1,
            presented_frames: 0,
            viewport_dirty: false,
            has_centered: false,
            last_frame_instant: now,
            last_thumb_refresh: now,
            mockup_3d: None,
            mockup_3d_upload_key: None,
            mockup_3d_buf: Vec::new(),
        }
    }

    fn bump_selection_overlay_revision(&mut self) {
        self.selection_overlay_revision = self.selection_overlay_revision.wrapping_add(1);
    }

    fn bump_revision(&mut self) {
        self.state_revision = self.state_revision.wrapping_add(1);
        self.viewport_revision = self.viewport_revision.wrapping_add(1);
        self.selection_overlay_revision = self.selection_overlay_revision.wrapping_add(1);
    }

    fn bump_viewport_revision(&mut self) {
        self.viewport_revision = self.viewport_revision.wrapping_add(1);
        if self.ctrl.has_selection_overlay() {
            self.selection_overlay_revision = self.selection_overlay_revision.wrapping_add(1);
        }
        self.viewport_dirty = true;
    }

    #[cfg(any(target_vendor = "apple", target_os = "windows"))]
    fn attach_surface_with_instance(
        &mut self,
        instance: wgpu::Instance,
        surface: wgpu::Surface<'static>,
        pixel_w: u32,
        pixel_h: u32,
    ) -> bool {
        let gpu_cfg = GpuConfig {
            latency_mode: SwapchainLatencyMode::MailboxLowLatency,
            ..GpuConfig::default()
        };
        let Ok((gpu, surface_config)) =
            GpuEngine::new_for_surface(&instance, &surface, pixel_w, pixel_h, gpu_cfg)
        else {
            return false;
        };
        let gpu = Arc::new(gpu);
        let (cw, ch) = self.ctrl.canvas_size();
        let Ok(present) = gpu.create_present_renderer(surface_config.format, cw, ch) else {
            return false;
        };

        self.ctrl
            .set_output_color_space(saier_gpu::surface_output_color_space(&surface_config));
        self.ctrl.set_gpu_engine(gpu.clone());
        self.ctrl.set_gpu_live_stroke_enabled(true);
        self.ctrl.committed_dirty = true;
        if !self.has_centered {
            self.ctrl.center_canvas(self.logical_w, self.logical_h);
            self.has_centered = true;
        }
        Self::record_display(&gpu, pixel_w, pixel_h, self.logical_w, self.logical_h);
        self.gpu_state = Some(GpuSurfaceState {
            _instance: instance,
            surface,
            gpu,
            surface_config,
            present,
            pixel_w,
            pixel_h,
            needs_reconfigure: false,
        });
        self.viewport_dirty = true;
        self.bump_revision();
        true
    }

    #[cfg(target_vendor = "apple")]
    fn attach_metal_layer(
        &mut self,
        ca_metal_layer: *mut c_void,
        pixel_w: u32,
        pixel_h: u32,
        logical_w: f32,
        logical_h: f32,
    ) -> bool {
        if ca_metal_layer.is_null() || pixel_w == 0 || pixel_h == 0 {
            return false;
        }
        self.gpu_state = None;
        self.mockup_3d = None;
        self.mockup_3d_upload_key = None;
        self.logical_w = logical_w.max(1.0);
        self.logical_h = logical_h.max(1.0);

        let instance = wgpu::Instance::default();
        let surface_res = unsafe {
            instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::CoreAnimationLayer(
                ca_metal_layer,
            ))
        };
        let Ok(surface) = surface_res else {
            return false;
        };
        self.attach_surface_with_instance(instance, surface, pixel_w, pixel_h)
    }

    #[cfg(not(target_vendor = "apple"))]
    fn attach_metal_layer(
        &mut self,
        _ca_metal_layer: *mut c_void,
        _pixel_w: u32,
        _pixel_h: u32,
        _logical_w: f32,
        _logical_h: f32,
    ) -> bool {
        false
    }

    #[cfg(target_os = "windows")]
    fn attach_swapchain_panel(
        &mut self,
        swapchain_panel: *mut c_void,
        pixel_w: u32,
        pixel_h: u32,
        logical_w: f32,
        logical_h: f32,
    ) -> bool {
        if swapchain_panel.is_null() || pixel_w == 0 || pixel_h == 0 {
            return false;
        }
        self.gpu_state = None;
        self.mockup_3d = None;
        self.mockup_3d_upload_key = None;
        self.logical_w = logical_w.max(1.0);
        self.logical_h = logical_h.max(1.0);

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::DX12,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let surface_res = unsafe {
            instance
                .create_surface_unsafe(wgpu::SurfaceTargetUnsafe::SwapChainPanel(swapchain_panel))
        };
        let Ok(surface) = surface_res else {
            return false;
        };
        self.attach_surface_with_instance(instance, surface, pixel_w, pixel_h)
    }

    #[cfg(not(target_os = "windows"))]
    fn attach_swapchain_panel(
        &mut self,
        _swapchain_panel: *mut c_void,
        _pixel_w: u32,
        _pixel_h: u32,
        _logical_w: f32,
        _logical_h: f32,
    ) -> bool {
        false
    }

    fn detach_surface(&mut self) {
        self.ctrl.set_gpu_live_stroke_enabled(false);
        if let Some(gs) = self.gpu_state.take() {
            let _ = gs.gpu.device.poll(wgpu::PollType::Wait {
                submission_index: None,
                timeout: Some(Duration::from_secs(2)),
            });
            drop(gs);
        }
    }

    fn record_display(gpu: &GpuEngine, w: u32, h: u32, lw: f32, lh: f32) {
        saier_studio::diagnostics::record_display_info(
            saier_studio::diagnostics::RuntimeDisplayInfo {
                window_logical_size: [lw.round() as u32, lh.round() as u32],
                window_pixel_size: [w, h],
                scale_factor: w as f32 / lw.max(1.0),
                gpu_backend: gpu.backend_name.clone(),
                gpu_adapter: gpu.adapter_name.clone(),
            },
        );
    }

    fn resize_viewport(&mut self, pixel_w: u32, pixel_h: u32, logical_w: f32, logical_h: f32) {
        if !logical_w.is_finite() || !logical_h.is_finite() {
            return;
        }
        let next_lw = logical_w.max(1.0);
        let next_lh = logical_h.max(1.0);
        let old_lw = self.logical_w;
        let old_lh = self.logical_h;
        self.logical_w = next_lw;
        self.logical_h = next_lh;

        let mut changed = (next_lw - old_lw).abs() > 0.5 || (next_lh - old_lh).abs() > 0.5;
        if self.has_centered && changed {
            self.ctrl
                .pan_by((next_lw - old_lw) * 0.5, (next_lh - old_lh) * 0.5);
        }

        if let Some(gs) = &mut self.gpu_state {
            Self::record_display(&gs.gpu, pixel_w, pixel_h, next_lw, next_lh);
            let max_dim = gs.gpu.max_texture_dimension_2d().max(1);
            let clamped_w = pixel_w.min(max_dim);
            let clamped_h = pixel_h.min(max_dim);
            if clamped_w > 0
                && clamped_h > 0
                && (gs.pixel_w != clamped_w || gs.pixel_h != clamped_h)
            {
                gs.pixel_w = clamped_w;
                gs.pixel_h = clamped_h;
                gs.surface_config.width = clamped_w;
                gs.surface_config.height = clamped_h;
                gs.needs_reconfigure = true;
                changed = true;
            }
        }

        if changed {
            self.bump_viewport_revision();
        }
    }

    fn render_frame(&mut self) -> bool {
        let Some(gs) = &mut self.gpu_state else {
            return false;
        };
        if gs.pixel_w == 0 || gs.pixel_h == 0 {
            return false;
        }

        if gs.needs_reconfigure {
            gs.surface.configure(&gs.gpu.device, &gs.surface_config);
            gs.needs_reconfigure = false;
        }

        let surface_texture = match gs.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(tex) => tex,
            wgpu::CurrentSurfaceTexture::Suboptimal(tex) => {
                gs.needs_reconfigure = true;
                tex
            }
            wgpu::CurrentSurfaceTexture::Occluded => {
                let _ = gs.gpu.device.poll(wgpu::PollType::Poll);
                return false;
            }
            wgpu::CurrentSurfaceTexture::Timeout => {
                let _ = gs.gpu.device.poll(wgpu::PollType::Poll);
                return self.viewport_dirty
                    || self.ctrl.committed_dirty
                    || self.ctrl.has_live_dirty()
                    || self.ctrl.has_pending_gpu_live_dabs()
                    || self.ctrl.has_pending_gpu_wet_mix_dabs()
                    || self.ctrl.has_pending_gpu_preview()
                    || self.ctrl.needs_gpu_live_clear()
                    || self.ctrl.overlay_dirty
                    || self.ctrl.proposal_dirty
                    || self.ctrl.has_active_fill_spread()
                    || self.ctrl.is_replay_playing()
                    || self.ctrl.is_animation_playing()
                    || self.ctrl.ai_cleanup_running()
                    || self.ctrl.has_active_ai_animation()
                    || self.ctrl.tiled_streaming_pending;
            }
            wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Lost
            | wgpu::CurrentSurfaceTexture::Validation => {
                gs.surface.configure(&gs.gpu.device, &gs.surface_config);
                gs.needs_reconfigure = false;
                let _ = gs.gpu.device.poll(wgpu::PollType::Poll);
                return true;
            }
        };

        let mut frame = gs.present.begin_frame(surface_texture);

        let (cw, ch) = self.ctrl.canvas_size();
        let canvas_textures_ready = match frame.resize_canvas(&gs.gpu.device, &gs.gpu.queue, cw, ch)
        {
            Ok(recreated) => {
                if recreated {
                    self.ctrl.committed_dirty = true;
                }
                true
            }
            Err(_) => false,
        };

        let now = Instant::now();
        let dt_ms = (now - self.last_frame_instant).as_secs_f64() * 1000.0;
        self.last_frame_instant = now;
        if dt_ms > 0.0 && dt_ms < 250.0 {
            self.ctrl.telemetry.record_frame_ms(dt_ms);
        }
        let dt_secs = ((dt_ms / 1000.0) as f32).min(0.1);
        self.ctrl.tick_replay(dt_secs);
        self.ctrl.tick_fill_spread(dt_secs);

        let mut rev_bumped = self.ctrl.tick_animation(dt_secs);
        if self.ctrl.poll_background_jobs() {
            rev_bumped = true;
        }
        if self.ctrl.tick_inking_preview(dt_secs) {
            rev_bumped = true;
        }
        if canvas_textures_ready && frame.is_tiled_atlas_mode() {
            let was_committed_dirty = self.ctrl.committed_dirty;
            let pre_uniforms = self.ctrl.present_uniforms(self.logical_w, self.logical_h);
            let _remaining =
                self.ctrl
                    .sync_tiled_present_frame(&mut frame, &gs.gpu.queue, &pre_uniforms);
            if was_committed_dirty {
                self.ctrl.refresh_layer_thumbnails();
                self.ctrl.refresh_navigator_thumbnail();
                self.ctrl.thumbnails_dirty = false;
                self.last_thumb_refresh = now;
                rev_bumped = true;
            }
        } else if canvas_textures_ready && self.ctrl.committed_dirty {
            if let Some(rgba) = self.ctrl.sync_committed_cache_full() {
                frame.upload_committed(&gs.gpu.queue, rgba);
            }
            self.ctrl.refresh_layer_thumbnails();
            self.ctrl.refresh_navigator_thumbnail();
            self.ctrl.thumbnails_dirty = false;
            self.last_thumb_refresh = now;
            rev_bumped = true;
        } else if canvas_textures_ready && self.ctrl.has_live_dirty() {
            for (rect, roi_rgba) in self.ctrl.flush_live_dirty_rects() {
                frame.upload_committed_subrect(
                    &gs.gpu.queue,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &roi_rgba,
                );
            }
        }

        if self.ctrl.thumbnails_dirty
            && !self.ctrl.is_drawing()
            && self.last_thumb_refresh.elapsed() >= Duration::from_millis(120)
        {
            self.ctrl.refresh_active_layer_thumbnail();
            self.ctrl.refresh_navigator_thumbnail();
            self.ctrl.thumbnails_dirty = false;
            self.last_thumb_refresh = now;
            rev_bumped = true;
        }

        if canvas_textures_ready && self.ctrl.overlay_dirty {
            if let Some((rect, sub_rgba)) = self.ctrl.take_overlay_dirty_subrect() {
                frame.upload_overlay_subrect(
                    &gs.gpu.queue,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &sub_rgba,
                );
            } else {
                frame.upload_overlay(&gs.gpu.queue, self.ctrl.overlay_rgba());
            }
            self.ctrl.overlay_dirty = false;
        }
        if canvas_textures_ready && self.ctrl.proposal_dirty {
            let (pw, ph) = frame.overview_size();
            if let Some(rgba) = self.ctrl.composite_proposal_rgba_for_size(pw, ph) {
                frame.upload_proposal(&gs.gpu.queue, &rgba);
            }
            self.ctrl.proposal_dirty = false;
        }

        let uniforms = self.ctrl.present_uniforms(self.logical_w, self.logical_h);
        frame.set_color_management(self.ctrl.gpu_color_management());
        frame.update_uniforms(&gs.gpu.queue, &uniforms);

        let live_tip = self.ctrl.gpu_live_brush_tip();
        let (clear_live, live_dabs) = self.ctrl.take_gpu_live_frame_ops();
        let view = frame.create_view();
        let mut encoder = gs
            .gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-native-frame"),
            });

        if !live_dabs.is_empty() {
            let (pinned_tip, live_dual_tip) = self.ctrl.resolve_live_stroke_tips();
            let live_texture = self.ctrl.resolve_live_stroke_texture();
            let effective_live_tip = pinned_tip.or(live_tip);
            frame.set_live_brush_assets_with_dual_tip(
                &gs.gpu.device,
                &gs.gpu.queue,
                effective_live_tip.as_ref(),
                live_texture.as_ref(),
                live_dual_tip.as_ref(),
            );
            frame.stamp_live_dabs(
                &gs.gpu.device,
                &gs.gpu.queue,
                &mut encoder,
                &live_dabs,
                clear_live,
            );
        } else if clear_live {
            frame.clear_live_stroke(&mut encoder);
        }
        self.ctrl.record_gpu_wet_mix_frame(&mut encoder, &mut frame);
        self.ctrl
            .record_gpu_preview_frame(&mut encoder, &mut frame, &uniforms);

        frame.render(&gs.gpu.device, &gs.gpu.queue, &mut encoder, &view);
        gs.gpu.queue.submit(Some(encoder.finish()));
        frame.present(&gs.gpu.queue);
        self.presented_frames = self.presented_frames.saturating_add(1);
        self.viewport_dirty = false;

        let more_work = gs.needs_reconfigure;

        if rev_bumped {
            self.bump_revision();
        }

        self.ctrl.is_drawing()
            || self.ctrl.is_replay_playing()
            || self.ctrl.is_animation_playing()
            || self.ctrl.has_active_fill_spread()
            || self.ctrl.ai_cleanup_running()
            || self.ctrl.has_active_ai_animation()
            || self.ctrl.committed_dirty
            || self.ctrl.has_live_dirty()
            || self.ctrl.has_pending_gpu_live_dabs()
            || self.ctrl.has_pending_gpu_wet_mix_dabs()
            || self.ctrl.has_pending_gpu_preview()
            || self.ctrl.needs_gpu_live_clear()
            || self.ctrl.overlay_dirty
            || self.ctrl.proposal_dirty
            || self.ctrl.tiled_streaming_pending
            || more_work
    }
}

/// Allocates and initializes a new [`SaierStudioHandle`].
#[no_mangle]
pub extern "C" fn saier_studio_create() -> *mut SaierStudioHandle {
    let _ = saier_studio::cleanup_stale_cloud_staging(std::time::Duration::from_secs(6 * 3600));
    Box::into_raw(Box::new(SaierStudioHandle::new_internal()))
}

/// Destroys a [`SaierStudioHandle`] previously returned by [`saier_studio_create`].
///
/// # Safety
///
/// `handle` must either be null or a valid, unfreed pointer returned by [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_destroy(handle: *mut SaierStudioHandle) {
    if !handle.is_null() {
        drop(unsafe { Box::from_raw(handle) });
    }
}

/// Binds a macOS / iPadOS `CAMetalLayer` pointer to the handle's `wgpu` surface and `PresentRenderer`.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`], and `ca_metal_layer` must be
/// a valid retained `CAMetalLayer*` whose backing `NSView` / `UIView` outlives this attachment.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_attach_metal_layer(
    handle: *mut SaierStudioHandle,
    ca_metal_layer: *mut c_void,
    pixel_w: u32,
    pixel_h: u32,
    logical_w: f32,
    logical_h: f32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    studio.attach_metal_layer(ca_metal_layer, pixel_w, pixel_h, logical_w, logical_h)
}

/// Detaches any active `CAMetalLayer` and releases GPU surface resources before view teardown.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_detach_metal_layer(handle: *mut SaierStudioHandle) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.detach_surface();
    }
}

/// Attaches a WinUI 3 `ISwapChainPanelNative` COM pointer (`DX12`) to the studio engine.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`], and `swapchain_panel` must
/// be a valid `ISwapChainPanelNative` COM pointer that remains alive until
/// [`saier_studio_detach_surface`] or [`saier_studio_destroy`] returns.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_attach_swapchain_panel(
    handle: *mut SaierStudioHandle,
    swapchain_panel: *mut c_void,
    pixel_w: u32,
    pixel_h: u32,
    logical_w: f32,
    logical_h: f32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    studio.attach_swapchain_panel(swapchain_panel, pixel_w, pixel_h, logical_w, logical_h)
}

/// Detaches any active native surface (`CAMetalLayer` or DX12 `SwapChainPanel`).
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_detach_surface(handle: *mut SaierStudioHandle) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.detach_surface();
    }
}

/// Updates the canvas viewport pixel and logical sizes, flagging swapchain reconfiguration if needed.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_resize_viewport(
    handle: *mut SaierStudioHandle,
    pixel_w: u32,
    pixel_h: u32,
    logical_w: f32,
    logical_h: f32,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.resize_viewport(pixel_w, pixel_h, logical_w, logical_h);
        if studio.ctrl.has_selection_overlay() {
            studio.bump_selection_overlay_revision();
        }
    }
}

/// Renders one frame onto the attached `CAMetalLayer`. Returns `true` if another immediate frame
/// is needed (active stroke, dirty uploads, or pending swapchain reconfigure).
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_render_frame(handle: *mut SaierStudioHandle) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    studio.render_frame()
}

/// Begins a primary pointer/stylus stroke or gesture at view-local logical coordinates `(sx, sy)`.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_pointer_begin(
    handle: *mut SaierStudioHandle,
    sx: f32,
    sy: f32,
    pressure: f32,
    timestamp_ms: f64,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.set_cursor_pos(Some([sx, sy]));
        studio.ctrl.begin_pointer(sx, sy, pressure, timestamp_ms);
        if studio.ctrl.selection_drag_active() {
            studio.bump_selection_overlay_revision();
        } else {
            studio.bump_revision();
        }
    }
}

/// Continues an active pointer/stylus stroke at view-local logical coordinates `(sx, sy)`.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_pointer_move(
    handle: *mut SaierStudioHandle,
    sx: f32,
    sy: f32,
    pressure: f32,
    timestamp_ms: f64,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        let guide_before = studio.ctrl.stabilizer_guide_active();
        studio.ctrl.set_cursor_pos(Some([sx, sy]));
        studio.ctrl.move_pointer(sx, sy, pressure, timestamp_ms);
        if studio.ctrl.free_transform_active()
            || studio.ctrl.ruler_drag_active()
            || studio.ctrl.vector_edit_drag_active()
            || studio.ctrl.vector_freehand_active()
            || studio.ctrl.gradient_drag_active()
        {
            studio.bump_revision();
        }
        if studio.ctrl.selection_drag_active()
            || guide_before
            || studio.ctrl.stabilizer_guide_active()
            || matches!(
                studio.ctrl.active_tool(),
                ActiveTool::SelectionPen | ActiveTool::SelectionEraser
            )
        {
            // Advance ONLY the ultra-lightweight selection overlay revision so 120Hz drags do not
            // rebuild full studio snapshots, inspector views, or macOS menus.
            studio.bump_selection_overlay_revision();
        }
    }
}

/// Ends an active pointer/stylus stroke and refreshes UI thumbnails/revision.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_pointer_end(handle: *mut SaierStudioHandle) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.end_pointer();
        studio.ctrl.refresh_active_layer_thumbnail();
        studio.ctrl.refresh_navigator_thumbnail();
        studio.ctrl.thumbnails_dirty = false;
        studio.bump_selection_overlay_revision();
        studio.bump_revision();
    }
}

/// Updates hover cursor coordinates without initiating a stroke.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_pointer_hover(
    handle: *mut SaierStudioHandle,
    sx: f32,
    sy: f32,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        let prev_hover = studio.ctrl.hovered_ruler_handle();
        studio.ctrl.set_cursor_pos(Some([sx, sy]));
        if studio.ctrl.hovered_ruler_handle() != prev_hover || studio.ctrl.shift_held() {
            studio.bump_revision();
        }
    }
}

/// Returns `true` if logical screen coordinates `(sx, sy)` currently hit an interactive ruler handle.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_hit_test_ruler_handle(
    handle: *const SaierStudioHandle,
    sx: f32,
    sy: f32,
) -> bool {
    unsafe { handle.as_ref() }
        .is_some_and(|studio| studio.ctrl.hit_test_ruler_handle_screen(sx, sy).is_some())
}

/// Clears hover cursor coordinates when the pointer exits the canvas view.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_pointer_leave(handle: *mut SaierStudioHandle) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        let prev_hover = studio.ctrl.hovered_ruler_handle();
        let had_overlays = studio.ctrl.has_viewport_overlays();
        studio.ctrl.set_cursor_pos(None);
        if prev_hover.is_some() || had_overlays != studio.ctrl.has_viewport_overlays() {
            studio.bump_revision();
        }
    }
}

/// Records raw tablet pressure and returns the calibrated value for pointer events.
/// Mouse fallback pressure bypasses this function.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_map_pen_pressure(
    handle: *mut SaierStudioHandle,
    raw: f32,
) -> f32 {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return 0.0;
    };
    studio.ctrl.set_pen_pressure(raw);
    studio.ctrl.mapped_pen_pressure()
}

/// Feeds stylus tilt angles in degrees (`[-90, 90]`).
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_set_pen_tilt(
    handle: *mut SaierStudioHandle,
    tilt_x_deg: f32,
    tilt_y_deg: f32,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.set_pen_tilt(tilt_x_deg, tilt_y_deg);
    }
}

/// Synchronizes active keyboard modifier flags and spacebar state into the controller.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_set_modifiers(
    handle: *mut SaierStudioHandle,
    shift: bool,
    alt: bool,
    ctrl: bool,
    cmd: bool,
    space: bool,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.set_shift_held(shift);
        studio.ctrl.set_alt_held(alt);
        studio.ctrl.set_canvas_nav_state(CanvasNavState {
            space_held: space,
            alt_held: alt,
            ctrl_or_gui_held: ctrl || cmd,
            ..CanvasNavState::default()
        });
        if studio.ctrl.selection_drag_active() {
            studio.bump_selection_overlay_revision();
        }
    }
}

/// Pans the canvas viewport by `(dx, dy)` logical points.
///
/// Advances only the lightweight viewport revision (`viewport_revision`) so continuous trackpad
/// panning does not force a full JSON snapshot rebuild.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_pan_by(handle: *mut SaierStudioHandle, dx: f32, dy: f32) {
    if !dx.is_finite() || !dy.is_finite() {
        return;
    }
    if let Some(studio) = unsafe { handle.as_mut() } {
        let prev_pan = studio.ctrl.pan();
        studio.ctrl.pan_by(dx, dy);
        if studio.ctrl.pan() != prev_pan {
            studio.bump_viewport_revision();
        }
    }
}

/// Zooms the canvas around view-local logical point `(sx, sy)` by multiplicative `factor`.
///
/// Advances only the lightweight viewport revision (`viewport_revision`) so continuous pinch or
/// scroll zooming does not force a full JSON snapshot rebuild.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_zoom_at(
    handle: *mut SaierStudioHandle,
    sx: f32,
    sy: f32,
    factor: f32,
) {
    if !sx.is_finite() || !sy.is_finite() || !factor.is_finite() || factor <= 0.0 {
        return;
    }
    if let Some(studio) = unsafe { handle.as_mut() } {
        let prev = (studio.ctrl.zoom(), studio.ctrl.pan());
        studio.ctrl.zoom_at(sx, sy, factor);
        if (studio.ctrl.zoom(), studio.ctrl.pan()) != prev {
            studio.bump_viewport_revision();
        }
    }
}

/// Rotates the canvas viewport by `delta_rad` radians.
///
/// Advances only the lightweight viewport revision (`viewport_revision`) so continuous trackpad
/// rotation does not force a full JSON snapshot rebuild.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_rotate_by(handle: *mut SaierStudioHandle, delta_rad: f32) {
    if !delta_rad.is_finite() {
        return;
    }
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.apply_action(
            StudioAction::RotateBy(delta_rad),
            studio.logical_w,
            studio.logical_h,
        );
        studio.bump_viewport_revision();
    }
}

/// Sets the absolute canvas view rotation angle in radians around the viewport center.
///
/// Advances only the lightweight viewport revision (`viewport_revision`) so continuous drag
/// rotation does not force a full JSON snapshot rebuild.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_set_rotation(handle: *mut SaierStudioHandle, rad: f32) {
    if !rad.is_finite() {
        return;
    }
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.apply_action(
            StudioAction::SetRotation(rad),
            studio.logical_w,
            studio.logical_h,
        );
        studio.bump_viewport_revision();
    }
}

/// Resets canvas view rotation/flip and centers it within the current viewport.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_center_canvas(handle: *mut SaierStudioHandle) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio
            .ctrl
            .apply_action(StudioAction::ResetView, studio.logical_w, studio.logical_h);
        studio.has_centered = true;
        studio.viewport_dirty = true;
        studio.bump_revision();
    }
}

/// Samples the flattened sRGB `[r, g, b, a]` color (`0..1`) at view-local `(sx, sy)`.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`], and `out_rgba4` must point
/// to a writable buffer of at least 4 `f32` elements.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_sample_color_at(
    handle: *mut SaierStudioHandle,
    sx: f32,
    sy: f32,
    out_rgba4: *mut f32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    if out_rgba4.is_null() {
        return false;
    }
    let Some(rgba) = studio.ctrl.sample_color_at_screen(sx, sy) else {
        return false;
    };
    let out = unsafe { slice::from_raw_parts_mut(out_rgba4, 4) };
    out.copy_from_slice(&rgba);
    studio.ctrl.apply_action(
        StudioAction::PickColorAtScreen(sx, sy),
        studio.logical_w,
        studio.logical_h,
    );
    studio.bump_revision();
    true
}

/// Returns the monotonically increasing UI state revision counter.
///
/// Pure interactive viewport navigation (`saier_studio_pan_by`, `saier_studio_zoom_at`,
/// `saier_studio_rotate_by`) advances `viewport_revision` without incrementing `state_revision`.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_state_revision(handle: *const SaierStudioHandle) -> u64 {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    studio.state_revision
}

/// Returns the cumulative number of frames actually presented via `frame.present()` on this handle.
///
/// # Safety
///
/// `handle` must be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_presented_frames(
    handle: *const SaierStudioHandle,
) -> u64 {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    studio.presented_frames
}

/// Copies the lightweight canvas viewport transform and overlay presence flag into `out_state`.
///
/// Returns `false` if `handle` or `out_state` is null.
///
/// # Safety
///
/// - `handle` must either be null or a valid pointer from [`saier_studio_create`].
/// - `out_state` must either be null or point to writable memory for a [`SaierViewportState`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_viewport_state(
    handle: *const SaierStudioHandle,
    out_state: *mut SaierViewportState,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_state.is_null() {
        return false;
    }
    let zoom = studio.ctrl.zoom();
    let rotation_deg = studio.ctrl.rotation_rad().to_degrees();
    let [pan_x, pan_y] = studio.ctrl.pan();
    let state = SaierViewportState {
        viewport_revision: studio.viewport_revision,
        zoom: if zoom.is_finite() { zoom } else { 1.0 },
        rotation_deg: if rotation_deg.is_finite() {
            rotation_deg
        } else {
            0.0
        },
        pan_x: if pan_x.is_finite() { pan_x } else { 0.0 },
        pan_y: if pan_y.is_finite() { pan_y } else { 0.0 },
        flip_h: studio.ctrl.flip_h(),
        has_viewport_overlays: studio.ctrl.has_non_selection_viewport_overlays(),
    };
    unsafe {
        out_state.write(state);
    }
    true
}

/// Returns the active brush cursor screen radius in logical points (`>= 3.0`).
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_brush_cursor_radius_px(
    handle: *const SaierStudioHandle,
) -> f32 {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return 6.0;
    };
    f32::from(studio.ctrl.brush_cursor_spec().radius_px)
}

/// Returns the monotonically increasing revision counter for the lightweight selection overlay.
///
/// Advances during interactive selection drags, modifier changes, and viewport pan/zoom/rotate
/// without bumping `state_revision` so native shells can redraw selection overlays at 120Hz with
/// zero full-snapshot JSON overhead.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_selection_overlay_revision(
    handle: *const SaierStudioHandle,
) -> u64 {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return 0;
    };
    studio.selection_overlay_revision
}

/// Serializes ONLY the lightweight screen-space selection overlay ([`protocol::MacSelectionOverlay`])
/// as a NUL-terminated UTF-8 JSON string. Release with [`saier_studio_free_string`].
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_copy_selection_overlay_json(
    handle: *const SaierStudioHandle,
) -> *mut c_char {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return std::ptr::null_mut();
    };
    let overlay = build_selection_overlay(&studio.ctrl, studio.selection_overlay_revision);
    let Ok(json) = serde_json::to_string(&overlay) else {
        return std::ptr::null_mut();
    };
    CString::new(json)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

/// Serializes the current [`protocol::MacStudioSnapshot`] as a NUL-terminated UTF-8 JSON string.
/// The caller must release the returned pointer using [`saier_studio_free_string`].
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_copy_state_json(
    handle: *const SaierStudioHandle,
) -> *mut c_char {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return std::ptr::null_mut();
    };
    let snap = build_snapshot(&studio.ctrl, studio.state_revision);
    let Ok(json) = serde_json::to_string(&snap) else {
        return std::ptr::null_mut();
    };
    CString::new(json)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

/// Parses and applies a JSON-encoded [`MacStudioCommand`] onto the engine.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`], and `json` must be a valid
/// NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_dispatch_command_json(
    handle: *mut SaierStudioHandle,
    json: *const c_char,
) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    if json.is_null() {
        return false;
    }
    let Ok(raw) = (unsafe { CStr::from_ptr(json) }).to_str() else {
        return false;
    };
    let Ok(cmd) = serde_json::from_str::<MacStudioCommand>(raw) else {
        return false;
    };
    let ok = apply_mac_command(&mut studio.ctrl, cmd, studio.logical_w, studio.logical_h);
    if ok {
        studio.viewport_dirty = true;
    }
    studio.bump_revision();
    ok
}

/// Copies the `48x48` straight RGBA8 thumbnail of `layer_id` into `out_buf`.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`]; `out_buf` must point to at
/// least `buf_len` writable bytes; `out_w` and `out_h` may be null or valid writable `u32` pointers.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_copy_layer_thumbnail_rgba(
    handle: *const SaierStudioHandle,
    layer_id: u64,
    out_buf: *mut u8,
    buf_len: usize,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_buf.is_null() {
        return false;
    }
    let Some(rgba) = studio.ctrl.layer_thumbnail_rgba(NodeId(layer_id)) else {
        return false;
    };
    if rgba.len() > buf_len {
        return false;
    }
    let dst = unsafe { slice::from_raw_parts_mut(out_buf, rgba.len()) };
    dst.copy_from_slice(rgba);
    if let Some(w_ptr) = unsafe { out_w.as_mut() } {
        *w_ptr = THUMB_SIZE;
    }
    if let Some(h_ptr) = unsafe { out_h.as_mut() } {
        *h_ptr = THUMB_SIZE;
    }
    true
}

/// Copies the `256x256` straight RGBA8 navigator preview bitmap into `out_buf`.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`]; `out_buf` must point to at
/// least `buf_len` writable bytes; `out_w` and `out_h` may be null or valid writable `u32` pointers.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_copy_navigator_rgba(
    handle: *const SaierStudioHandle,
    out_buf: *mut u8,
    buf_len: usize,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_buf.is_null() {
        return false;
    }
    let rgba = studio.ctrl.navigator_rgba();
    let expected = (NAV_SIZE as usize) * (NAV_SIZE as usize) * 4;
    if rgba.len() != expected || rgba.len() > buf_len {
        return false;
    }
    let dst = unsafe { slice::from_raw_parts_mut(out_buf, rgba.len()) };
    dst.copy_from_slice(rgba);
    if let Some(w_ptr) = unsafe { out_w.as_mut() } {
        *w_ptr = NAV_SIZE;
    }
    if let Some(h_ptr) = unsafe { out_h.as_mut() } {
        *h_ptr = NAV_SIZE;
    }
    true
}

/// Polls async background jobs (MP4 export, Blender bridge) and returns `true` if UI state changed.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_poll_background(handle: *mut SaierStudioHandle) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    let bg_changed = studio.ctrl.poll_background_jobs();
    let bridge_changed = studio.ctrl.poll_bridge();
    if bg_changed || bridge_changed {
        studio.bump_revision();
        true
    } else {
        false
    }
}

/// Queries the loaded reference image dimensions `(width, height)` in pixels.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`]; `out_w` and `out_h` must be
/// non-null writable `u32` pointers.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_reference_image_size(
    handle: *const SaierStudioHandle,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_w.is_null() || out_h.is_null() {
        return false;
    }
    let (w, h, rgba, _) = studio.ctrl.reference_image_pixels();
    let expected = (w as usize) * (h as usize) * 4;
    if w == 0 || h == 0 || rgba.len() != expected {
        return false;
    }
    unsafe {
        *out_w = w;
        *out_h = h;
    }
    true
}

/// Copies the loaded reference image RGBA8 pixels (with active flip/grayscale applied) into `out_buf`.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`]; `out_buf` must point to at
/// least `buf_len` writable bytes; `out_w` and `out_h` may be null or valid writable `u32` pointers.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_copy_reference_image_rgba(
    handle: *const SaierStudioHandle,
    out_buf: *mut u8,
    buf_len: usize,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_buf.is_null() {
        return false;
    }
    let (w, h, rgba, _) = studio.ctrl.reference_image_pixels();
    let expected = (w as usize) * (h as usize) * 4;
    if w == 0 || h == 0 || rgba.len() != expected || expected > buf_len {
        return false;
    }
    let vm_ref = studio.ctrl.view_model_for_frame(false).ref_image;
    let dst = unsafe { slice::from_raw_parts_mut(out_buf, expected) };
    dst.copy_from_slice(rgba);
    if vm_ref.flip_h {
        let uw = w as usize;
        for y in 0..(h as usize) {
            let row = &mut dst[y * uw * 4..(y + 1) * uw * 4];
            for x in 0..(uw / 2) {
                let opp = uw - 1 - x;
                for c in 0..4 {
                    row.swap(x * 4 + c, opp * 4 + c);
                }
            }
        }
    }
    if vm_ref.grayscale {
        for px in dst.as_chunks_mut::<4>().0 {
            let luma =
                (0.299 * f32::from(px[0]) + 0.587 * f32::from(px[1]) + 0.114 * f32::from(px[2]))
                    .round()
                    .clamp(0.0, 255.0) as u8;
            px[0] = luma;
            px[1] = luma;
            px[2] = luma;
        }
    }
    if let Some(w_ptr) = unsafe { out_w.as_mut() } {
        *w_ptr = w;
    }
    if let Some(h_ptr) = unsafe { out_h.as_mut() } {
        *h_ptr = h;
    }
    true
}

/// Draws a straight line segment from the previous stroke endpoint to `(sx, sy)` (Shift+click).
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_draw_straight_line_to(
    handle: *mut SaierStudioHandle,
    sx: f32,
    sy: f32,
    pressure: f32,
    timestamp_ms: f64,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.set_cursor_pos(Some([sx, sy]));
        studio
            .ctrl
            .draw_straight_line_to(sx, sy, pressure, timestamp_ms);
        studio.ctrl.refresh_active_layer_thumbnail();
        studio.ctrl.refresh_navigator_thumbnail();
        studio.ctrl.thumbnails_dirty = false;
        studio.bump_selection_overlay_revision();
        studio.bump_revision();
    }
}

/// Install the process-wide crash reporter before creating the first workspace.
#[no_mangle]
pub extern "C" fn saier_studio_install_panic_hook() {
    saier_studio::diagnostics::install_panic_hook();
}

/// Records a redacted runtime log entry from a native shell (`info`, `warn`, `error`, `fatal`).
///
/// # Safety
///
/// Pointers must be null or valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_record_log(
    level: *const c_char,
    source: *const c_char,
    message: *const c_char,
) {
    let level_str = if level.is_null() {
        "info"
    } else {
        unsafe { CStr::from_ptr(level) }.to_str().unwrap_or("info")
    };
    let source_str = if source.is_null() {
        "shell"
    } else {
        unsafe { CStr::from_ptr(source) }
            .to_str()
            .unwrap_or("shell")
    };
    let Some(msg_ptr) = (!message.is_null()).then_some(message) else {
        return;
    };
    let msg_str = unsafe { CStr::from_ptr(msg_ptr) }.to_string_lossy();
    let parsed = saier_studio::diagnostics::AppLogLevel::from_label(level_str);
    saier_studio::diagnostics::record_app_log(parsed, source_str, &msg_str);
}

/// Persists a native shell crash report into `crashes/` and records a fatal log entry.
///
/// # Safety
///
/// Pointers must be null or valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_record_shell_crash(
    source: *const c_char,
    message: *const c_char,
    detail: *const c_char,
) {
    let source_str = if source.is_null() {
        "shell.crash"
    } else {
        unsafe { CStr::from_ptr(source) }
            .to_str()
            .unwrap_or("shell.crash")
    };
    let msg_str = if message.is_null() {
        "Unhandled shell exception".to_owned()
    } else {
        unsafe { CStr::from_ptr(message) }
            .to_string_lossy()
            .into_owned()
    };
    let detail_str = if detail.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(detail) }
            .to_string_lossy()
            .into_owned()
    };
    let _ = saier_studio::diagnostics::write_shell_crash_report(source_str, &msg_str, &detail_str);
}

/// Collects a redacted Support `schema: 2` diagnostics JSON string.
/// Caller must free the returned pointer with [`saier_studio_free_string`].
///
/// # Safety
///
/// `handle` must be null or a valid pointer from [`saier_studio_create`].
/// `platform` and `build` must be null or valid NUL-terminated UTF-8 strings.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_collect_diagnostics_v2_json(
    handle: *const SaierStudioHandle,
    platform: *const c_char,
    build: *const c_char,
) -> *mut c_char {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return std::ptr::null_mut();
    };
    let platform_str = if platform.is_null() {
        format!("{}-{}", std::env::consts::OS, std::env::consts::ARCH)
    } else {
        unsafe { CStr::from_ptr(platform) }
            .to_string_lossy()
            .into_owned()
    };
    let build_str = if build.is_null() {
        String::new()
    } else {
        unsafe { CStr::from_ptr(build) }
            .to_string_lossy()
            .into_owned()
    };
    let snapshot = studio.ctrl.build_diagnostic_snapshot();
    let crash_text = studio.ctrl.read_latest_crash_text();
    let json = saier_studio::diagnostics::build_support_diagnostics_v2_json(
        &snapshot,
        &platform_str,
        &build_str,
        crash_text.as_deref(),
    );
    CString::new(json)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

/// Exports the current diagnostic snapshot and latest crash log to `path` (`.json`, `.txt`, or `.md`).
///
/// # Safety
///
/// `handle` must be null or a valid pointer from [`saier_studio_create`].
/// `path` must be null or a valid NUL-terminated UTF-8 string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_export_diagnostics_file(
    handle: *const SaierStudioHandle,
    path: *const c_char,
) -> bool {
    let (Some(studio), false) = (unsafe { handle.as_ref() }, path.is_null()) else {
        return false;
    };
    let path_str = unsafe { CStr::from_ptr(path) }.to_string_lossy();
    let target = std::path::Path::new(path_str.as_ref());
    let snapshot = studio.ctrl.build_diagnostic_snapshot();
    let crash_text = studio.ctrl.read_latest_crash_text();
    match saier_studio::diagnostics::export_diagnostic_bundle(
        target,
        &snapshot,
        crash_text.as_deref(),
    ) {
        Ok(()) => true,
        Err(err) => {
            saier_studio::diagnostics::record_app_log(
                saier_studio::diagnostics::AppLogLevel::Error,
                "diagnostics.export",
                &err,
            );
            false
        }
    }
}

/// Queue dirty tabs for background persistence.
///
/// # Safety
/// The handle must be null or exclusively borrowed from a live workspace.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_request_autosave_if_dirty(
    handle: *mut SaierStudioHandle,
) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    let queued = studio.ctrl.request_autosave_if_dirty();
    if queued {
        studio.bump_revision();
    }
    queued
}

/// Persists dirty project state to the autosave recovery path if needed.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
pub unsafe extern "C" fn saier_studio_autosave_if_dirty(handle: *mut SaierStudioHandle) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        studio.ctrl.autosave_if_dirty();
        studio.bump_revision();
    }
}

/// Updates or clears the floating dual-color eyedropper loupe overlay state.
///
/// # Safety
///
/// `handle` must either be null or a valid pointer from [`saier_studio_create`].
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn saier_studio_set_eyedropper_loupe(
    handle: *mut SaierStudioHandle,
    active: bool,
    sx: f32,
    sy: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
) {
    if let Some(studio) = unsafe { handle.as_mut() } {
        if active {
            studio
                .ctrl
                .set_eyedropper_loupe(Some(([sx, sy], [r, g, b, a])));
        } else {
            studio.ctrl.set_eyedropper_loupe(None);
        }
        studio.bump_revision();
    }
}

/// Queries the split-preview bitmap dimensions `(width, height)` in pixels.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`]; `out_w` and `out_h` must be
/// non-null writable `u32` pointers.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_get_split_preview_size(
    handle: *const SaierStudioHandle,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_w.is_null() || out_h.is_null() {
        return false;
    }
    let (w, h, rgba, _) = studio.ctrl.split_preview_pixels();
    let expected = (w as usize) * (h as usize) * 4;
    if w == 0 || h == 0 || rgba.len() != expected {
        return false;
    }
    unsafe {
        *out_w = w;
        *out_h = h;
    }
    true
}

/// Copies the split-view preview/value-check RGBA8 pixels into `out_buf`.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`]; `out_buf` must point to at
/// least `buf_len` writable bytes; `out_w` and `out_h` may be null or valid writable `u32` pointers.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_copy_split_preview_rgba(
    handle: *const SaierStudioHandle,
    out_buf: *mut u8,
    buf_len: usize,
    out_w: *mut u32,
    out_h: *mut u32,
) -> bool {
    let Some(studio) = (unsafe { handle.as_ref() }) else {
        return false;
    };
    if out_buf.is_null() {
        return false;
    }
    let (w, h, rgba, _) = studio.ctrl.split_preview_pixels();
    let expected = (w as usize) * (h as usize) * 4;
    if w == 0 || h == 0 || rgba.len() != expected || expected > buf_len {
        return false;
    }
    let dst = unsafe { slice::from_raw_parts_mut(out_buf, expected) };
    dst.copy_from_slice(rgba);
    if let Some(w_ptr) = unsafe { out_w.as_mut() } {
        *w_ptr = w;
    }
    if let Some(h_ptr) = unsafe { out_h.as_mut() } {
        *h_ptr = h;
    }
    true
}

/// Returns the canonical built-in print & merchandise templates catalog as a UTF-8 JSON array.
/// Caller must free the returned pointer with [`saier_studio_free_string`].
#[no_mangle]
pub extern "C" fn saier_studio_print_templates_json() -> *mut c_char {
    let json = serde_json::to_string(saier_scene::builtin_print_templates())
        .unwrap_or_else(|_| "[]".to_owned());
    CString::new(json).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Returns the embedded curated open-source brush marketplace catalog as UTF-8 JSON.
/// Caller must free the returned pointer with [`saier_studio_free_string`].
#[no_mangle]
pub extern "C" fn saier_studio_brush_marketplace_curated_json() -> *mut c_char {
    let catalog = saier_studio::brush_marketplace::curated_marketplace_catalog();
    let json = serde_json::to_string(&catalog)
        .unwrap_or_else(|_| r#"{"entries":[],"offline":true,"needsLogin":false}"#.to_owned());
    CString::new(json).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Fetches the live brush marketplace catalog merged with the embedded curated catalog.
/// Caller must free the returned pointer with [`saier_studio_free_string`].
///
/// # Safety
///
/// `bearer_token` and `expected_uid` must each be null or a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_brush_marketplace_fetch_json(
    bearer_token: *const c_char,
    expected_uid: *const c_char,
) -> *mut c_char {
    let token = (!bearer_token.is_null())
        .then(|| unsafe { CStr::from_ptr(bearer_token) }.to_str().ok())
        .flatten();
    let uid = (!expected_uid.is_null())
        .then(|| unsafe { CStr::from_ptr(expected_uid) }.to_str().ok())
        .flatten();
    let catalog = saier_studio::brush_marketplace::fetch_marketplace_catalog(token, uid);
    let json = serde_json::to_string(&catalog)
        .unwrap_or_else(|_| r#"{"entries":[],"offline":true,"needsLogin":false}"#.to_owned());
    CString::new(json).map_or(std::ptr::null_mut(), CString::into_raw)
}

/// Renders an authentic canonical S-curve stroke preview for a `.saierbrush` JSON package
/// into straight RGBA8 pixels (`width * height * 4`).
///
/// # Safety
///
/// `package_json` must be a valid NUL-terminated UTF-8 C string and `out_buf` must point to
/// at least `buf_len` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_render_brush_package_preview_rgba(
    package_json: *const c_char,
    width: u32,
    height: u32,
    dark_mode: bool,
    out_buf: *mut u8,
    buf_len: usize,
) -> bool {
    if package_json.is_null() || out_buf.is_null() {
        return false;
    }
    let Ok(json_str) = unsafe { CStr::from_ptr(package_json) }.to_str() else {
        return false;
    };
    let Ok(decoded) = saier_brush::parse_brush_package_json(json_str) else {
        return false;
    };
    let (w, h, rgba) =
        saier_brush::render_brush_package_preview_rgba(&decoded, width, height, dark_mode);
    let expected = (w as usize) * (h as usize) * 4;
    if w != width || h != height || rgba.len() != expected || expected > buf_len {
        return false;
    }
    let dst = unsafe { slice::from_raw_parts_mut(out_buf, expected) };
    dst.copy_from_slice(&rgba);
    true
}

/// Renders a real-time native `wgpu` PBR 3D print mockup preview of the active document
/// into straight display-ready sRGB RGBA8 pixels (`width * height * 4`, top-left origin).
///
/// # Safety
///
/// `handle` must be a valid handle returned by [`saier_studio_create`]. `preset` and `finish`
/// may be null or valid NUL-terminated UTF-8 strings. `out_buf` must point to at least
/// `buf_len` writable bytes.
/// Backward-compatible v1 entry point using default acrylic die-cut, double-sided sandwich, and glare options.
///
/// # Safety
///
/// `handle` must be a valid handle returned by [`saier_studio_create`]. `preset` and `finish`
/// may be null or valid NUL-terminated UTF-8 strings. `out_buf` must point to at least
/// `buf_len` writable bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn saier_studio_render_print_mockup_3d_rgba(
    handle: *mut SaierStudioHandle,
    preset: *const c_char,
    finish: *const c_char,
    yaw: f32,
    pitch: f32,
    spine_mm: f32,
    soft_proof: bool,
    dark_mode: bool,
    time_sec: f32,
    width: u32,
    height: u32,
    out_buf: *mut u8,
    buf_len: usize,
) -> bool {
    unsafe {
        saier_studio_render_print_mockup_3d_rgba_v2(
            handle,
            preset,
            finish,
            yaw,
            pitch,
            spine_mm,
            soft_proof,
            dark_mode,
            time_sec,
            true,
            AcrylicPrintMode::DoubleSided as u32,
            true,
            3.5,
            width,
            height,
            out_buf,
            buf_len,
        )
    }
}

/// Extended v2 entry point exposing acrylic die-cut, print mode (`0` = double-sided, `1` = white-back, `2` = translucent),
/// prismatic glare toggle, and decorative margin width in millimeters.
///
/// # Safety
///
/// `handle` must be a valid handle returned by [`saier_studio_create`]. `preset` and `finish`
/// may be null or valid NUL-terminated UTF-8 strings. `out_buf` must point to at least
/// `buf_len` writable bytes.
#[no_mangle]
#[allow(clippy::too_many_arguments)]
pub unsafe extern "C" fn saier_studio_render_print_mockup_3d_rgba_v2(
    handle: *mut SaierStudioHandle,
    preset: *const c_char,
    finish: *const c_char,
    yaw: f32,
    pitch: f32,
    spine_mm: f32,
    soft_proof: bool,
    dark_mode: bool,
    time_sec: f32,
    acrylic_die_cut: bool,
    acrylic_print_mode: u32,
    acrylic_glare: bool,
    acrylic_margin_mm: f32,
    width: u32,
    height: u32,
    out_buf: *mut u8,
    buf_len: usize,
) -> bool {
    let (Some(h), false) = (unsafe { handle.as_mut() }, out_buf.is_null()) else {
        return false;
    };
    let expected = (width as usize)
        .checked_mul(height as usize)
        .and_then(|px| px.checked_mul(4));
    let Some(expected) = expected else {
        return false;
    };
    if width == 0 || height == 0 || expected > buf_len {
        return false;
    }
    let Some(gpu_state) = h.gpu_state.as_ref() else {
        return false;
    };
    let gpu = gpu_state.gpu.clone();

    let preset_val = if preset.is_null() {
        PrintMockup3dPreset::RoundBadge
    } else {
        let s = unsafe { CStr::from_ptr(preset) }.to_str().unwrap_or("");
        PrintMockup3dPreset::from_wire(s)
    };
    let finish_val = if finish.is_null() {
        PrintMockup3dFinish::Foil
    } else {
        let s = unsafe { CStr::from_ptr(finish) }.to_str().unwrap_or("");
        PrintMockup3dFinish::from_wire(s)
    };

    let renderer = h
        .mockup_3d
        .get_or_insert_with(|| PrintMockup3dRenderer::new(&gpu.device));

    let upload_key = (h.state_revision, preset_val, soft_proof);
    if h.mockup_3d_upload_key != Some(upload_key) {
        let Some(sources) = h
            .ctrl
            .composite_print_mockup_sources(BlenderMockupFoilSide::Auto)
        else {
            return false;
        };
        renderer.upload_artwork(
            &gpu.device,
            &gpu.queue,
            h.state_revision,
            sources.width,
            sources.height,
            &sources.front_rgba,
            sources.front_foil_rgba.as_deref(),
            preset_val,
            soft_proof,
        );
        h.mockup_3d_upload_key = Some(upload_key);
    }

    let params = PrintMockup3dParams {
        preset: preset_val,
        finish: finish_val,
        yaw,
        pitch,
        spine_mm,
        soft_proof,
        dark_mode,
        time_sec,
        acrylic_die_cut,
        acrylic_margin_mm,
        acrylic_print_mode: AcrylicPrintMode::from_code(acrylic_print_mode),
        acrylic_glare,
    };
    if renderer
        .render_to_rgba(
            &gpu.device,
            &gpu.queue,
            params,
            width,
            height,
            &mut h.mockup_3d_buf,
        )
        .is_err()
        || h.mockup_3d_buf.len() != expected
    {
        return false;
    }
    let dst = unsafe { slice::from_raw_parts_mut(out_buf, expected) };
    dst.copy_from_slice(&h.mockup_3d_buf);
    true
}

/// Frees a C string previously returned by [`saier_studio_copy_state_json`].
///
/// # Safety
///
/// `ptr` must either be null or a pointer previously returned by [`saier_studio_copy_state_json`]
/// that has not already been freed.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_free_string(ptr: *mut c_char) {
    if !ptr.is_null() {
        drop(unsafe { CString::from_raw(ptr) });
    }
}

#[derive(serde::Deserialize)]
struct PrepareCoordinatedSaveReq {
    path: Option<String>,
    tab_id: Option<u64>,
    expected_generation: Option<u64>,
    #[serde(default)]
    force_overwrite: bool,
    #[serde(default)]
    no_clobber: bool,
}

#[derive(serde::Deserialize)]
struct PublishStagedProjectReq {
    staging_path: String,
    dest_path: String,
    expected_fp_mode: String,
    expected_fp_len: Option<u64>,
    expected_fp_hash: Option<u64>,
}

#[derive(serde::Deserialize)]
struct FinalizeCoordinatedSaveReq {
    save_id: u64,
    outcome: String,
    new_fp_len: Option<u64>,
    new_fp_hash: Option<u64>,
    error_message: Option<String>,
}

#[derive(serde::Deserialize)]
struct ExportCloudSnapshotReq {
    tab_id: Option<u64>,
    expected_generation: Option<u64>,
    #[serde(default)]
    include_timelapse: bool,
}

/// Phase 1 of two-phase coordinated save: snapshots the document into an app-local staging file.
///
/// The returned JSON string must be freed via [`saier_studio_free_string`].
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`] and `req_json` must be a valid
/// NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_prepare_coordinated_save_json(
    handle: *mut SaierStudioHandle,
    req_json: *const c_char,
) -> *mut c_char {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return std::ptr::null_mut();
    };
    if req_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = (unsafe { CStr::from_ptr(req_json) }).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(req) = serde_json::from_str::<PrepareCoordinatedSaveReq>(raw) else {
        return std::ptr::null_mut();
    };
    let policy = if req.no_clobber {
        SaveConflictPolicy::NoClobber
    } else if req.force_overwrite {
        SaveConflictPolicy::ForceOverwrite
    } else {
        SaveConflictPolicy::Checked
    };
    let explicit = req.path.as_deref().map(std::path::Path::new);
    let prep =
        studio
            .ctrl
            .prepare_coordinated_save(explicit, req.tab_id, req.expected_generation, policy);
    studio.bump_revision();
    let Ok(json) = serde_json::to_string(&prep) else {
        return std::ptr::null_mut();
    };
    CString::new(json)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

/// Phase 2 of two-phase coordinated save (stateless & thread-safe): atomically publishes
/// `staging_path` to `dest_path` under lock & fingerprint checks. Safe to run inside a
/// background `NSFileCoordinator` writing accessor without touching any `SaierStudioHandle`.
///
/// The returned JSON string must be freed via [`saier_studio_free_string`].
///
/// # Safety
///
/// `req_json` must be a valid NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_publish_staged_project_json(
    req_json: *const c_char,
) -> *mut c_char {
    if req_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = (unsafe { CStr::from_ptr(req_json) }).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(req) = serde_json::from_str::<PublishStagedProjectReq>(raw) else {
        return std::ptr::null_mut();
    };
    let res = publish_staged_project_checked(
        std::path::Path::new(&req.staging_path),
        std::path::Path::new(&req.dest_path),
        &req.expected_fp_mode,
        req.expected_fp_len,
        req.expected_fp_hash,
    );
    let Ok(json) = serde_json::to_string(&res) else {
        return std::ptr::null_mut();
    };
    CString::new(json)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

/// Phase 3 of two-phase coordinated save: reconciles controller tab dirty state & recent artwork.
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`] and `req_json` must be a valid
/// NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_finalize_coordinated_save_json(
    handle: *mut SaierStudioHandle,
    req_json: *const c_char,
) -> bool {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return false;
    };
    if req_json.is_null() {
        return false;
    }
    let Ok(raw) = (unsafe { CStr::from_ptr(req_json) }).to_str() else {
        return false;
    };
    let Ok(req) = serde_json::from_str::<FinalizeCoordinatedSaveReq>(raw) else {
        return false;
    };
    let new_fp = match (req.new_fp_len, req.new_fp_hash) {
        (Some(len), Some(hash)) => Some((len, hash)),
        _ => None,
    };
    let ok = studio.ctrl.finalize_coordinated_save(
        req.save_id,
        &req.outcome,
        new_fp,
        req.error_message.as_deref(),
    );
    studio.bump_revision();
    ok
}

/// Exports a compacted, WAL-checkpointed single-file `.saier` snapshot for cloud upload.
///
/// The returned JSON string must be freed via [`saier_studio_free_string`].
///
/// # Safety
///
/// `handle` must be a valid pointer from [`saier_studio_create`] and `req_json` must be a valid
/// NUL-terminated UTF-8 C string.
#[no_mangle]
pub unsafe extern "C" fn saier_studio_export_cloud_snapshot_json(
    handle: *mut SaierStudioHandle,
    req_json: *const c_char,
) -> *mut c_char {
    let Some(studio) = (unsafe { handle.as_mut() }) else {
        return std::ptr::null_mut();
    };
    if req_json.is_null() {
        return std::ptr::null_mut();
    }
    let Ok(raw) = (unsafe { CStr::from_ptr(req_json) }).to_str() else {
        return std::ptr::null_mut();
    };
    let Ok(req) = serde_json::from_str::<ExportCloudSnapshotReq>(raw) else {
        return std::ptr::null_mut();
    };
    let export = studio.ctrl.export_cloud_snapshot(
        req.tab_id,
        req.expected_generation,
        req.include_timelapse,
    );
    let Ok(json) = serde_json::to_string(&export) else {
        return std::ptr::null_mut();
    };
    CString::new(json)
        .map(CString::into_raw)
        .unwrap_or(std::ptr::null_mut())
}

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) static FFI_ENV_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

    struct IsolatedAppDataDirGuard {
        dir: std::path::PathBuf,
        prev: Option<std::ffi::OsString>,
        prev_disable_blender: Option<std::ffi::OsString>,
    }

    impl IsolatedAppDataDirGuard {
        fn enter(name: &str) -> Self {
            let dir = std::env::temp_dir().join(format!("saier_ffi_{name}_{}", std::process::id()));
            let _ = std::fs::remove_dir_all(&dir);
            std::fs::create_dir_all(&dir).unwrap();
            let prev = std::env::var_os("SAIER_APP_DATA_DIR");
            let prev_disable_blender = std::env::var_os("SAIER_DISABLE_BLENDER_DETECT");
            std::env::set_var("SAIER_APP_DATA_DIR", &dir);
            std::env::set_var("SAIER_DISABLE_BLENDER_DETECT", "1");
            Self {
                dir,
                prev,
                prev_disable_blender,
            }
        }
    }

    impl Drop for IsolatedAppDataDirGuard {
        fn drop(&mut self) {
            if let Some(ref p) = self.prev {
                std::env::set_var("SAIER_APP_DATA_DIR", p);
            } else {
                std::env::remove_var("SAIER_APP_DATA_DIR");
            }
            if let Some(ref b) = self.prev_disable_blender {
                std::env::set_var("SAIER_DISABLE_BLENDER_DETECT", b);
            } else {
                std::env::remove_var("SAIER_DISABLE_BLENDER_DETECT");
            }
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }

    #[test]
    fn ffi_diagnostics_log_collect_v2_and_export_roundtrip() {
        let _lock = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let data = IsolatedAppDataDirGuard::enter("diag_v2");
        struct PrefsGuard(Option<std::ffi::OsString>);
        impl Drop for PrefsGuard {
            fn drop(&mut self) {
                if let Some(value) = self.0.take() {
                    std::env::set_var("SAIER_DISABLE_PREFS", value);
                } else {
                    std::env::remove_var("SAIER_DISABLE_PREFS");
                }
            }
        }
        let _prefs = PrefsGuard(std::env::var_os("SAIER_DISABLE_PREFS"));
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        saier_studio::diagnostics::clear_app_logs();
        let lvl = CString::new("error").unwrap();
        let src = CString::new("winui.test").unwrap();
        let msg = CString::new("Failed C:\\Users\\Alice\\secret.saier token=topsecret").unwrap();
        unsafe {
            saier_studio_record_log(lvl.as_ptr(), src.as_ptr(), msg.as_ptr());
        }

        let studio = SaierStudioHandle::new_internal();
        let plat = CString::new("windows-x86_64").unwrap();
        let build = CString::new("0.4.0").unwrap();
        let ptr = unsafe {
            saier_studio_collect_diagnostics_v2_json(&studio, plat.as_ptr(), build.as_ptr())
        };
        assert!(!ptr.is_null());
        let raw = unsafe { CStr::from_ptr(ptr) }
            .to_string_lossy()
            .into_owned();
        unsafe {
            saier_studio_free_string(ptr);
        }
        let parsed: serde_json::Value = serde_json::from_str(&raw).expect("valid v2 json");
        assert_eq!(parsed["schema"], 2);
        assert_eq!(parsed["platform"], "windows-x86_64");
        assert!(!raw.contains("Alice"));
        assert!(!raw.contains("topsecret"));
        let logs = parsed["logs"].as_array().expect("logs array");
        assert!(logs
            .iter()
            .any(|l| l["source"] == "winui.test" && l["level"] == "error"));

        let out_path = data.dir.join("diag-export.json");
        let c_out = CString::new(out_path.to_str().unwrap()).unwrap();
        assert!(unsafe { saier_studio_export_diagnostics_file(&studio, c_out.as_ptr()) });
        assert!(out_path.is_file());
    }

    #[test]
    fn ffi_m12_07_panic_hook_async_autosave_and_multi_tab_recovery() {
        let _lock = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let data = IsolatedAppDataDirGuard::enter("m12_07");
        struct PrefsGuard(Option<std::ffi::OsString>);
        impl Drop for PrefsGuard {
            fn drop(&mut self) {
                if let Some(value) = self.0.take() {
                    std::env::set_var("SAIER_DISABLE_PREFS", value);
                } else {
                    std::env::remove_var("SAIER_DISABLE_PREFS");
                }
            }
        }
        let _prefs = PrefsGuard(std::env::var_os("SAIER_DISABLE_PREFS"));
        std::env::remove_var("SAIER_DISABLE_PREFS");
        saier_studio_install_panic_hook();
        let dir = data.dir.join("autosaves");
        let command = |studio: &mut SaierStudioHandle, json: serde_json::Value| {
            let raw = std::ffi::CString::new(json.to_string()).unwrap();
            assert!(unsafe { saier_studio_dispatch_command_json(studio, raw.as_ptr()) });
        };
        {
            let mut studio = SaierStudioHandle::new_internal();
            command(&mut studio, serde_json::json!({"type":"add_raster_layer"}));
            unsafe {
                saier_studio_autosave_if_dirty(&mut studio);
            }
            for seq in 1..=2 {
                std::fs::copy(
                    studio.ctrl.autosave_session_path_for_test(),
                    dir.join(format!("session-0-{seq}.saier")),
                )
                .unwrap();
            }
            command(
                &mut studio,
                serde_json::json!({"type":"discard_owned_autosaves"}),
            );
        }
        assert!(std::panic::catch_unwind(|| panic!("M12-07 simulated crash")).is_err());
        let mut studio = SaierStudioHandle::new_internal();
        let snap = build_snapshot(&studio.ctrl, 1);
        assert!(snap.pending_crash_summary.is_some());
        assert_eq!(snap.recovery_items.len(), 2);
        command(
            &mut studio,
            serde_json::json!({"type":"restore_recovery_item","id":snap.recovery_items[0].id}),
        );
        assert!(studio.ctrl.has_unsaved_changes());
        command(
            &mut studio,
            serde_json::json!({"type":"discard_recovery_item","id":snap.recovery_items[1].id}),
        );
        assert!(build_snapshot(&studio.ctrl, 2).recovery_items.is_empty());
        command(&mut studio, serde_json::json!({"type":"add_raster_layer"}));
        assert!(unsafe { saier_studio_request_autosave_if_dirty(&mut studio) });
        assert!(build_snapshot(&studio.ctrl, 3).autosave_in_flight);
        let start = Instant::now();
        while studio.ctrl.has_pending_autosave() {
            unsafe {
                saier_studio_poll_background(&mut studio);
            }
            assert!(start.elapsed().as_secs() < 15);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(studio.ctrl.autosave_session_path_for_test().exists());
        command(
            &mut studio,
            serde_json::json!({"type":"discard_owned_autosaves"}),
        );
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 0);
    }

    #[test]
    fn ffi_untitled_numbers_are_unique_and_reusable_across_windows_and_tabs() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("untitled_numbers");
        let mut first = SaierStudioHandle::new_internal();
        let mut second = SaierStudioHandle::new_internal();
        let number_at = |studio: &SaierStudioHandle, index: usize| {
            build_snapshot(&studio.ctrl, studio.state_revision).tabs[index]
                .title
                .split_whitespace()
                .last()
                .unwrap()
                .parse::<u64>()
                .unwrap()
        };
        let initial = number_at(&first, 0);
        assert_eq!(number_at(&second, 0), initial + 1);

        for studio in [&mut first, &mut second] {
            assert!(apply_mac_command(
                &mut studio.ctrl,
                MacStudioCommand::NewDocumentTab {
                    width: 64,
                    height: 64,
                },
                studio.logical_w,
                studio.logical_h,
            ));
        }
        assert_eq!(number_at(&first, 0), initial);
        assert_eq!(number_at(&second, 0), initial + 1);
        assert_eq!(number_at(&first, 1), initial + 2);
        assert_eq!(number_at(&second, 1), initial + 3);

        assert!(apply_mac_command(
            &mut first.ctrl,
            MacStudioCommand::CloseDocumentTab { index: 1 },
            first.logical_w,
            first.logical_h,
        ));
        assert!(apply_mac_command(
            &mut second.ctrl,
            MacStudioCommand::NewDocumentTab {
                width: 64,
                height: 64,
            },
            second.logical_w,
            second.logical_h,
        ));
        assert_eq!(number_at(&second, 2), initial + 2);
        assert_eq!(number_at(&second, 1), initial + 3);

        drop(first);
        let reopened = SaierStudioHandle::new_internal();
        assert_eq!(number_at(&reopened, 0), initial);

        assert!(apply_mac_command(
            &mut second.ctrl,
            MacStudioCommand::ReleaseUntitledCanvasNumbers,
            second.logical_w,
            second.logical_h,
        ));
        let next = SaierStudioHandle::new_internal();
        assert_eq!(number_at(&next, 0), initial + 1);
    }

    #[test]
    fn ffi_lifecycle_commands_stroke_and_thumbnails_roundtrip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("lifecycle");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            saier_studio_resize_viewport(handle, 1600, 1000, 800.0, 500.0);
            saier_studio_center_canvas(handle);

            let rev_initial = saier_studio_get_state_revision(handle);
            assert!(rev_initial >= 1);

            let json_ptr = saier_studio_copy_state_json(handle);
            assert!(!json_ptr.is_null());
            let json_str = CStr::from_ptr(json_ptr).to_str().unwrap().to_owned();
            saier_studio_free_string(json_ptr);
            let val: serde_json::Value = serde_json::from_str(&json_str).unwrap();
            assert_eq!(val["canvas_width"], 1024);
            assert_eq!(val["canvas_height"], 1024);
            assert!(val["layers"].as_array().is_some_and(|l| !l.is_empty()));
            assert!(val["last_sai2_import_diagnostics"].is_array());

            let first_layer_id = val["layers"][0]["id"].as_u64().unwrap();
            let mut thumb_buf = vec![0u8; (THUMB_SIZE as usize) * (THUMB_SIZE as usize) * 4];
            let mut tw = 0u32;
            let mut th = 0u32;
            assert!(saier_studio_copy_layer_thumbnail_rgba(
                handle,
                first_layer_id,
                thumb_buf.as_mut_ptr(),
                thumb_buf.len(),
                &mut tw,
                &mut th,
            ));
            assert_eq!((tw, th), (THUMB_SIZE, THUMB_SIZE));

            let mut nav_buf = vec![0u8; (NAV_SIZE as usize) * (NAV_SIZE as usize) * 4];
            let mut nw = 0u32;
            let mut nh = 0u32;
            assert!(saier_studio_copy_navigator_rgba(
                handle,
                nav_buf.as_mut_ptr(),
                nav_buf.len(),
                &mut nw,
                &mut nh,
            ));
            assert_eq!((nw, nh), (NAV_SIZE, NAV_SIZE));

            for cmd_json in [
                r#"{"type":"select_tool","tool":"watercolor"}"#,
                r#"{"type":"set_brush_radius","value":18.5}"#,
                r#"{"type":"set_color","rgba":[0.9,0.2,0.1,1.0]}"#,
                r#"{"type":"add_raster_layer"}"#,
                r#"{"type":"toggle_theme"}"#,
            ] {
                let c_cmd = CString::new(cmd_json).unwrap();
                assert!(saier_studio_dispatch_command_json(handle, c_cmd.as_ptr()));
            }

            assert!(saier_studio_get_state_revision(handle) > rev_initial);

            saier_studio_pointer_begin(handle, 400.0, 250.0, 0.7, 10.0);
            saier_studio_pointer_move(handle, 430.0, 270.0, 0.85, 18.0);
            saier_studio_pointer_end(handle);

            let c_undo = CString::new(r#"{"type":"undo"}"#).unwrap();
            assert!(saier_studio_dispatch_command_json(handle, c_undo.as_ptr()));
            let c_redo = CString::new(r#"{"type":"redo"}"#).unwrap();
            assert!(saier_studio_dispatch_command_json(handle, c_redo.as_ptr()));

            let radius_px = saier_studio_get_brush_cursor_radius_px(handle);
            assert!(radius_px >= 3.0);

            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_m3_tabs_proposal_guides_masks_filters_and_3d_roundtrip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("m3");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            saier_studio_resize_viewport(handle, 1600, 1000, 800.0, 500.0);
            saier_studio_center_canvas(handle);

            let read_snapshot = || -> serde_json::Value {
                let ptr = saier_studio_copy_state_json(handle);
                assert!(!ptr.is_null());
                let s = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                saier_studio_free_string(ptr);
                serde_json::from_str(&s).unwrap()
            };

            let run_cmd = |json: &str| {
                let c = CString::new(json).unwrap();
                assert!(
                    saier_studio_dispatch_command_json(handle, c.as_ptr()),
                    "failed command: {json}"
                );
            };

            // 1. Document Tabs
            run_cmd(r#"{"type":"new_document_tab","width":512,"height":512}"#);
            let snap_tab = read_snapshot();
            assert_eq!(snap_tab["tabs"].as_array().map(Vec::len), Some(2));
            assert_eq!(snap_tab["canvas_width"], 512);
            run_cmd(r#"{"type":"switch_document_tab","index":0}"#);
            run_cmd(r#"{"type":"close_document_tab","index":1}"#);

            // 2. Symmetry, Ruler, Selection & Mask
            run_cmd(r#"{"type":"set_symmetry_mode","mode":"vertical"}"#);
            run_cmd(r#"{"type":"set_ruler_mode","mode":"straight"}"#);
            run_cmd(r#"{"type":"select_all"}"#);
            let snap_sel = read_snapshot();
            assert_eq!(snap_sel["has_selection"], true);
            assert_eq!(snap_sel["symmetry_mode"], "vertical");
            assert_eq!(snap_sel["ruler_mode"], "straight");
            run_cmd(r#"{"type":"deselect"}"#);

            let active_layer_id = snap_sel["active_layer_id"].as_u64().unwrap();
            run_cmd(&format!(
                r#"{{"type":"add_layer_mask","id":{active_layer_id}}}"#
            ));
            run_cmd(&format!(
                r#"{{"type":"toggle_layer_mask_enabled","id":{active_layer_id}}}"#
            ));
            run_cmd(&format!(
                r#"{{"type":"delete_layer_mask","id":{active_layer_id}}}"#
            ));

            // 3. Filters & AI Proposal
            run_cmd(
                r#"{"type":"apply_hue_saturation","hue_deg":15.0,"sat_delta":0.1,"light_delta":0.0}"#,
            );
            run_cmd(r#"{"type":"apply_brightness_contrast","brightness":0.05,"contrast":0.1}"#);
            run_cmd(r#"{"type":"apply_gaussian_blur","radius":1.5}"#);
            run_cmd(r#"{"type":"apply_invert_colors"}"#);

            run_cmd(r#"{"type":"trigger_demo_ai_proposal"}"#);
            let snap_prop = read_snapshot();
            assert!(snap_prop["active_proposal_id"].is_string());
            run_cmd(r#"{"type":"proposal_set_split_mode","enabled":true}"#);
            run_cmd(r#"{"type":"proposal_reject"}"#);
            let snap_after_reject = read_snapshot();
            assert!(snap_after_reject["active_proposal_id"].is_null());

            // 4. Timelapse & Replay
            run_cmd(r#"{"type":"toggle_timelapse_recording"}"#);
            run_cmd(r#"{"type":"toggle_replay_mode"}"#);
            run_cmd(r#"{"type":"toggle_replay_mode"}"#);

            // 5. Blender Bridge & Runtime Detection
            run_cmd(r#"{"type":"refresh_blender_detection"}"#);
            run_cmd(r#"{"type":"toggle_bridge_server"}"#);
            let snap_bridge = read_snapshot();
            assert!(snap_bridge["blender_bridge"]["running"].as_bool().is_some());

            let _ = saier_studio_poll_background(handle);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_p0_p1_transform_presets_curve_animation_and_split_preview() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let data_guard = IsolatedAppDataDirGuard::enter("p0p1");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            saier_studio_resize_viewport(handle, 1600, 1000, 800.0, 500.0);
            saier_studio_center_canvas(handle);

            let read_snapshot = || -> serde_json::Value {
                let ptr = saier_studio_copy_state_json(handle);
                assert!(!ptr.is_null());
                let s = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                saier_studio_free_string(ptr);
                serde_json::from_str(&s).unwrap()
            };

            let run_cmd = |json: &str| {
                let c = CString::new(json).unwrap();
                assert!(
                    saier_studio_dispatch_command_json(handle, c.as_ptr()),
                    "failed command: {json}"
                );
            };

            // Stroke + Shift straight line
            saier_studio_pointer_begin(handle, 300.0, 200.0, 0.8, 10.0);
            saier_studio_pointer_move(handle, 350.0, 240.0, 0.8, 20.0);
            saier_studio_pointer_end(handle);
            saier_studio_draw_straight_line_to(handle, 420.0, 260.0, 0.8, 30.0);

            // Free Transform
            run_cmd(r#"{"type":"begin_free_transform"}"#);
            let snap_ft = read_snapshot();
            assert_eq!(snap_ft["free_transform_active"], true);
            run_cmd(r#"{"type":"set_transform_mode","mode":"mesh_warp"}"#);
            let snap_mesh = read_snapshot();
            assert_eq!(snap_mesh["transform_mode"], "mesh_warp");
            assert!(!snap_mesh["transform_mesh_points_screen"]
                .as_array()
                .unwrap()
                .is_empty());
            run_cmd(r#"{"type":"commit_free_transform"}"#);

            // Advanced brush, presets, pressure curve & keymap
            run_cmd(r#"{"type":"set_brush_texture","texture":"watercolor_cold_press"}"#);
            run_cmd(r#"{"type":"set_brush_texture_strength","value":0.6}"#);
            run_cmd(r#"{"type":"set_watercolor_dilution","value":0.5}"#);
            run_cmd(r#"{"type":"save_custom_brush_preset"}"#);
            run_cmd(r#"{"type":"apply_pressure_curve_preset","preset":"fine_ink"}"#);
            run_cmd(r#"{"type":"set_keymap_preset","preset":"sai2"}"#);
            let snap_adv = read_snapshot();
            assert_eq!(snap_adv["brush_texture"], "watercolor_cold_press");
            assert_eq!(snap_adv["keymap_preset"], "sai2");
            assert!(!snap_adv["custom_presets"].as_array().unwrap().is_empty());

            // Animation timeline
            run_cmd(r#"{"type":"toggle_animation_timeline"}"#);
            run_cmd(r#"{"type":"add_animation_frame"}"#);
            run_cmd(r#"{"type":"toggle_onion_skin"}"#);
            let snap_anim = read_snapshot();
            assert_eq!(snap_anim["animation"]["enabled"], true);
            assert!(snap_anim["animation"]["frame_count"].as_u64().unwrap() >= 2);
            run_cmd(r#"{"type":"toggle_animation_timeline"}"#);

            // Split preview & advanced filters
            run_cmd(r#"{"type":"set_split_view_mode","mode":"canvas_mirror"}"#);
            run_cmd(r#"{"type":"toggle_split_grayscale"}"#);
            let mut sw = 0u32;
            let mut sh = 0u32;
            assert!(saier_studio_get_split_preview_size(
                handle, &mut sw, &mut sh
            ));
            assert!(sw > 0 && sh > 0);
            let mut sp_buf = vec![0u8; (sw as usize) * (sh as usize) * 4];
            assert!(saier_studio_copy_split_preview_rgba(
                handle,
                sp_buf.as_mut_ptr(),
                sp_buf.len(),
                &mut sw,
                &mut sh,
            ));

            run_cmd(r#"{"type":"apply_tone_curves","rgb":[[0.0,0.0],[0.5,0.6],[1.0,1.0]]}"#);
            run_cmd(r#"{"type":"apply_levels","black":0.05,"gamma":1.1,"white":0.95}"#);
            run_cmd(r#"{"type":"apply_outline_stroke","width_px":2.0,"color":[0.0,0.0,0.0,1.0]}"#);

            // Blender Bridge + Poster Filters FFI round-trip
            run_cmd(r#"{"type":"split_blender_by_depth","threshold":0.42}"#);
            let snap_b = read_snapshot();
            assert!(snap_b["blender_bridge"]["blender_detected"].is_boolean());
            assert!(snap_b["blender_bridge"]["extension_installed"].is_boolean());
            run_cmd(
                r#"{"type":"apply_poster_gradient_map_preset","preset":"gradient_map_cyber_blue"}"#,
            );
            run_cmd(r#"{"type":"add_raster_layer"}"#);
            run_cmd(
                r#"{"type":"apply_drop_shadow","offset_x":4.0,"offset_y":4.0,"blur_radius":2.0,"color":[0.0,0.0,0.0,0.8]}"#,
            );
            run_cmd(r#"{"type":"apply_film_grain","amount":0.1,"monochrome":true,"seed":1}"#);
            run_cmd(r#"{"type":"apply_chromatic_aberration","shift_px":2.0,"radial":false}"#);
            run_cmd(
                r#"{"type":"apply_halftone_dots","cell_size":6.0,"contrast":0.7,"angle_deg":30.0}"#,
            );
            run_cmd(r#"{"type":"freeze_blender_layers"}"#);
            run_cmd(r#"{"type":"clear_blender_layers"}"#);

            // Eyedropper loupe & isolated autosave verification + cleanup
            saier_studio_set_eyedropper_loupe(handle, true, 320.0, 220.0, 0.2, 0.4, 0.8, 1.0);
            let snap_loupe = read_snapshot();
            assert!(snap_loupe["eyedropper_loupe_pos"].is_array());
            saier_studio_set_eyedropper_loupe(handle, false, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0);
            saier_studio_autosave_if_dirty(handle);
            let autosave_dir = data_guard.dir.join("autosaves");
            let saved_bundles: Vec<std::path::PathBuf> = std::fs::read_dir(&autosave_dir)
                .unwrap()
                .filter_map(|e| e.ok())
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "saier"))
                .collect();
            assert_eq!(
                saved_bundles.len(),
                1,
                "expected 1 readable autosave snapshot in {}, got {saved_bundles:?}",
                autosave_dir.display()
            );
            let loaded_autosave = saier_storage::SaierProjectDb::open(&saved_bundles[0])
                .unwrap()
                .load_store()
                .unwrap();
            assert!(loaded_autosave.snapshot("main").is_ok());

            run_cmd(r#"{"type":"discard_owned_autosaves"}"#);
            assert!(
                !saved_bundles[0].exists(),
                "expected discard_owned_autosaves to remove {}",
                saved_bundles[0].display()
            );

            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_p2_native_hig_redo_theme_reorder_keymap_and_commands() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("p2");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            saier_studio_resize_viewport(handle, 1600, 1000, 800.0, 500.0);
            saier_studio_center_canvas(handle);

            let read_snapshot = || -> serde_json::Value {
                let ptr = saier_studio_copy_state_json(handle);
                assert!(!ptr.is_null());
                let s = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                saier_studio_free_string(ptr);
                serde_json::from_str(&s).unwrap()
            };

            let run_cmd = |json: &str| -> bool {
                let c = CString::new(json).unwrap();
                saier_studio_dispatch_command_json(handle, c.as_ptr())
            };

            // 1. can_redo lifecycle
            let snap0 = read_snapshot();
            assert_eq!(snap0["can_redo"], false);
            assert!(run_cmd(r#"{"type":"add_raster_layer"}"#));
            let snap1 = read_snapshot();
            assert_eq!(snap1["can_undo"], true);
            assert_eq!(snap1["can_redo"], false);
            assert!(run_cmd(r#"{"type":"undo"}"#));
            let snap2 = read_snapshot();
            assert_eq!(snap2["can_redo"], true);
            assert!(run_cmd(r#"{"type":"redo"}"#));
            let snap3 = read_snapshot();
            assert_eq!(snap3["can_redo"], false);

            // 2. 3-state theme mode (system / light / dark)
            assert!(run_cmd(r#"{"type":"set_theme_mode","mode":"dark"}"#));
            let snap_dark = read_snapshot();
            assert_eq!(snap_dark["theme_mode"], "dark");
            assert_eq!(snap_dark["dark_theme"], true);

            assert!(run_cmd(r#"{"type":"set_theme_mode","mode":"light"}"#));
            let snap_light = read_snapshot();
            assert_eq!(snap_light["theme_mode"], "light");
            assert_eq!(snap_light["dark_theme"], false);

            assert!(run_cmd(
                r#"{"type":"set_theme_mode","mode":"system","prefers_light":false}"#
            ));
            let snap_sys = read_snapshot();
            assert_eq!(snap_sys["theme_mode"], "system");
            assert_eq!(snap_sys["dark_theme"], true);

            // 3. Layer drag-reorder relative
            assert!(run_cmd(r#"{"type":"add_raster_layer"}"#));
            let snap_layers = read_snapshot();
            let layers = snap_layers["layers"].as_array().unwrap();
            assert!(layers.len() >= 2);
            let top_id = layers[0]["id"].as_u64().unwrap();
            let bottom_id = layers.last().unwrap()["id"].as_u64().unwrap();
            // Self-move should be rejected cleanly
            assert!(!run_cmd(&format!(
                r#"{{"type":"reorder_layer","dragged_id":{top_id},"target_id":{top_id},"place_above":false}}"#
            )));
            // Move top layer below bottom layer
            assert!(run_cmd(&format!(
                r#"{{"type":"reorder_layer","dragged_id":{top_id},"target_id":{bottom_id},"place_above":false}}"#
            )));
            let snap_reordered = read_snapshot();
            let reordered = snap_reordered["layers"].as_array().unwrap();
            assert_eq!(reordered.last().unwrap()["id"].as_u64(), Some(top_id));

            // 3b. Move layers into and out of groups (including collapsed auto-expand & cycle rejection)
            assert!(run_cmd(r#"{"type":"add_group_layer"}"#));
            let snap_grp = read_snapshot();
            let group_id = snap_grp["active_layer_id"].as_u64().unwrap();
            assert!(run_cmd(&format!(
                r#"{{"type":"move_layer_into_group","layer_id":{top_id},"group_id":{group_id}}}"#
            )));
            let snap_in_grp = read_snapshot();
            let in_grp_layers = snap_in_grp["layers"].as_array().unwrap();
            let moved_item = in_grp_layers
                .iter()
                .find(|l| l["id"].as_u64() == Some(top_id))
                .expect("moved layer should be visible in expanded group");
            assert_eq!(moved_item["parent_id"].as_u64(), Some(group_id));
            assert_eq!(moved_item["depth"].as_u64(), Some(1));
            // Repeating move on the topmost child of the same expanded group is a no-op
            assert!(!run_cmd(&format!(
                r#"{{"type":"move_layer_into_group","layer_id":{top_id},"group_id":{group_id}}}"#
            )));
            // Collapse group hides child; moving another layer in auto-expands and places it first
            assert!(run_cmd(&format!(
                r#"{{"type":"toggle_group_collapsed","id":{group_id}}}"#
            )));
            let snap_collapsed = read_snapshot();
            assert!(snap_collapsed["layers"]
                .as_array()
                .unwrap()
                .iter()
                .all(|l| l["id"].as_u64() != Some(top_id)));
            assert!(run_cmd(&format!(
                r#"{{"type":"move_layer_into_group","layer_id":{bottom_id},"group_id":{group_id}}}"#
            )));
            let snap_expanded = read_snapshot();
            let exp_layers = snap_expanded["layers"].as_array().unwrap();
            let grp_pos = exp_layers
                .iter()
                .position(|l| l["id"].as_u64() == Some(group_id))
                .unwrap();
            assert_eq!(exp_layers[grp_pos]["collapsed"].as_bool(), Some(false));
            assert_eq!(exp_layers[grp_pos + 1]["id"].as_u64(), Some(bottom_id));
            assert_eq!(
                exp_layers[grp_pos + 1]["parent_id"].as_u64(),
                Some(group_id)
            );
            // Creating a subgroup and trying to move outer group into subgroup must fail (cycle rejected)
            assert!(run_cmd(&format!(
                r#"{{"type":"select_layer","id":{group_id}}}"#
            )));
            assert!(run_cmd(r#"{"type":"add_group_layer"}"#));
            let snap_sub = read_snapshot();
            let sub_group_id = snap_sub["active_layer_id"].as_u64().unwrap();
            assert!(run_cmd(&format!(
                r#"{{"type":"move_layer_into_group","layer_id":{sub_group_id},"group_id":{group_id}}}"#
            )));
            assert!(!run_cmd(&format!(
                r#"{{"type":"move_layer_into_group","layer_id":{group_id},"group_id":{sub_group_id}}}"#
            )));
            // Move child back out of group restores depth 0
            assert!(run_cmd(&format!(
                r#"{{"type":"move_layer_out_of_group","id":{bottom_id}}}"#
            )));
            let snap_out = read_snapshot();
            let out_item = snap_out["layers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["id"].as_u64() == Some(bottom_id))
                .expect("unnested layer should remain visible");
            assert_eq!(out_item["depth"].as_u64(), Some(0));
            // Restore a raster layer as active for subsequent test assertions
            assert!(run_cmd(&format!(
                r#"{{"type":"select_layer","id":{bottom_id}}}"#
            )));

            // 4. Keymap-driven TriggerKeyChord & tool_shortcuts projection
            assert!(run_cmd(
                r#"{"type":"set_keymap_preset","preset":"photoshop"}"#
            ));
            let snap_ps = read_snapshot();
            assert!(snap_ps["tool_shortcuts"].is_object());
            // In Photoshop preset, 'e' selects Eraser
            assert!(run_cmd(
                r#"{"type":"trigger_key_chord","code":"e","cmd":false,"shift":false,"alt":false}"#
            ));
            let snap_eraser = read_snapshot();
            assert_eq!(snap_eraser["tool"], "eraser");

            // 5. Selection, clipboard & adjustment layers
            assert!(run_cmd(r#"{"type":"select_all"}"#));
            assert!(run_cmd(r#"{"type":"expand_selection","px":2}"#));
            assert!(run_cmd(r#"{"type":"contract_selection","px":1}"#));
            assert!(run_cmd(r#"{"type":"feather_selection","px":2}"#));
            assert!(run_cmd(r#"{"type":"copy_selection"}"#));
            assert!(run_cmd(r#"{"type":"paste_clipboard"}"#));
            assert!(run_cmd(
                r#"{"type":"add_adjustment_layer","kind":"hue_saturation"}"#
            ));
            let snap_adj = read_snapshot();
            assert!(snap_adj["layers"]
                .as_array()
                .unwrap()
                .iter()
                .any(|l| l["is_adjustment"] == true));

            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_filter_preview_is_non_committing_and_clears_cleanly() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("filter_preview");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(handle: *mut SaierStudioHandle, json: &str) -> bool {
                let c = CString::new(json).unwrap();
                unsafe { saier_studio_dispatch_command_json(handle, c.as_ptr()) }
            }
            unsafe fn read_snapshot(handle: *const SaierStudioHandle) -> serde_json::Value {
                let ptr = unsafe { saier_studio_copy_state_json(handle) };
                assert!(!ptr.is_null());
                let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
                unsafe { saier_studio_free_string(ptr) };
                serde_json::from_str(&s).unwrap()
            }

            // Paint a stroke on BaseColor so the active raster layer has pixels to filter.
            assert!(run_cmd(
                handle,
                r#"{"type":"set_color","rgba":[0.9,0.2,0.1,1.0]}"#,
            ));
            saier_studio_resize_viewport(handle, 1280, 800, 1280.0, 800.0);
            saier_studio_center_canvas(handle);
            let (before_rgba, head_before) = {
                let studio = &mut *handle;
                let [sx, sy] = studio.ctrl.doc_to_screen(200.0, 200.0);
                studio.ctrl.begin_pointer(sx, sy, 1.0, 0.0);
                studio.ctrl.move_pointer(sx + 20.0, sy, 1.0, 8.0);
                studio.ctrl.end_pointer();
                let before = studio.ctrl.sync_committed_cache_full().unwrap().to_vec();
                let head = studio.ctrl.store().head_commit_id("main").unwrap();
                (before, head)
            };
            let can_undo_before = read_snapshot(handle)["can_undo"].as_bool().unwrap();

            // Live filter preview changes rendered output WITHOUT adding a commit!
            assert!(run_cmd(
                handle,
                r#"{"type":"preview_hue_saturation","hue_deg":120.0,"sat_delta":0.0,"light_delta":0.0}"#,
            ));
            assert_eq!(
                read_snapshot(handle)["can_undo"].as_bool().unwrap(),
                can_undo_before
            );
            let preview_rgba = {
                let studio = &mut *handle;
                assert_eq!(
                    studio.ctrl.store().head_commit_id("main").unwrap(),
                    head_before
                );
                studio.ctrl.sync_committed_cache_full().unwrap().to_vec()
            };
            assert_ne!(preview_rgba, before_rgba);

            // Clearing filter preview restores exact pixels with zero undo/history impact.
            assert!(run_cmd(handle, r#"{"type":"clear_filter_preview"}"#));
            let restored_rgba = {
                let studio = &mut *handle;
                assert_eq!(
                    studio.ctrl.store().head_commit_id("main").unwrap(),
                    head_before
                );
                studio.ctrl.sync_committed_cache_full().unwrap().to_vec()
            };
            assert_eq!(restored_rgba, before_rgba);

            // Apply once commits cleanly and clears preview.
            assert!(run_cmd(handle, r#"{"type":"preview_invert_colors"}"#));
            assert!(run_cmd(handle, r#"{"type":"apply_invert_colors"}"#));
            {
                let studio = &*handle;
                assert_ne!(
                    studio.ctrl.store().head_commit_id("main").unwrap(),
                    head_before
                );
            }

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_save_project_as_with_explicit_tab_id_saves_target_tab_when_inactive() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("save_tab_id");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        let tmp_dir =
            std::env::temp_dir().join(format!("saier-ffi-save-tab-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let tab0_path = tmp_dir.join("tab0-by-id.saier");

        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(handle: *mut SaierStudioHandle, json: &str) -> bool {
                let c = CString::new(json).unwrap();
                unsafe { saier_studio_dispatch_command_json(handle, c.as_ptr()) }
            }
            unsafe fn read_snapshot(handle: *const SaierStudioHandle) -> serde_json::Value {
                let ptr = unsafe { saier_studio_copy_state_json(handle) };
                assert!(!ptr.is_null());
                let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
                unsafe { saier_studio_free_string(ptr) };
                serde_json::from_str(&s).unwrap()
            }

            // Dirty tab 0.
            assert!(run_cmd(handle, r#"{"type":"add_raster_layer"}"#));
            let snap0 = read_snapshot(handle);
            let tab0_id = snap0["tabs"][0]["id"].as_u64().unwrap();
            assert_eq!(snap0["tabs"][0]["dirty"], true);

            // Create and dirty tab 1 so tab 1 is active.
            assert!(run_cmd(
                handle,
                r#"{"type":"new_document_tab","width":256,"height":256}"#
            ));
            assert!(run_cmd(handle, r#"{"type":"add_raster_layer"}"#));
            let snap1 = read_snapshot(handle);
            let tab1_id = snap1["tabs"][1]["id"].as_u64().unwrap();
            assert_ne!(tab0_id, tab1_id);
            assert_eq!(snap1["tabs"][1]["active"], true);
            assert_eq!(snap1["tabs"][1]["dirty"], true);

            // Save tab 0 by explicit `tab_id` while tab 1 stays active.
            let cmd = serde_json::json!({
                "type": "save_project_as",
                "path": tab0_path.to_string_lossy(),
                "tab_id": tab0_id,
            })
            .to_string();
            assert!(run_cmd(handle, &cmd));

            assert!(tab0_path.is_file());
            let snap_after = read_snapshot(handle);
            let tab0_after = snap_after["tabs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"].as_u64() == Some(tab0_id))
                .unwrap();
            let tab1_after = snap_after["tabs"]
                .as_array()
                .unwrap()
                .iter()
                .find(|t| t["id"].as_u64() == Some(tab1_id))
                .unwrap();
            assert_eq!(tab0_after["dirty"], false);
            assert_eq!(tab1_after["dirty"], true);
            assert_eq!(tab1_after["active"], true);

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn ffi_ruler_handles_rays_hover_and_drag_undo_roundtrip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("ruler_handles");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(h: *mut SaierStudioHandle, json: &str) {
                let c = CString::new(json).unwrap();
                assert!(unsafe { saier_studio_dispatch_command_json(h, c.as_ptr()) });
            }
            unsafe fn read_snapshot(h: *const SaierStudioHandle) -> serde_json::Value {
                let ptr = unsafe { saier_studio_copy_state_json(h) };
                assert!(!ptr.is_null());
                let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
                unsafe { saier_studio_free_string(ptr) };
                serde_json::from_str(&s).unwrap()
            }

            run_cmd(
                handle,
                r#"{"type":"add_ruler_layer","kind":"perspective_2p"}"#,
            );
            let snap0 = read_snapshot(handle);
            let rulers0 = snap0["ruler_layers"].as_array().unwrap();
            assert_eq!(rulers0.len(), 1);
            let handles0 = rulers0[0]["handles"].as_array().unwrap();
            assert!(handles0.len() >= 4);
            assert!(rulers0[0]["horizon_screen"].is_array());
            assert!(!rulers0[0]["rays_screen"].as_array().unwrap().is_empty());

            let vp_a = handles0
                .iter()
                .find(|h| h["kind"] == "vp_a")
                .expect("vp_a handle");
            let ax = vp_a["pos_screen"][0].as_f64().unwrap() as f32;
            let ay = vp_a["pos_screen"][1].as_f64().unwrap() as f32;

            let rev_before_hover = saier_studio_get_state_revision(handle);
            saier_studio_pointer_hover(handle, ax, ay);
            assert!(saier_studio_get_state_revision(handle) > rev_before_hover);
            let snap_hover = read_snapshot(handle);
            assert_eq!(snap_hover["ruler_handle_hovered"], true);

            saier_studio_pointer_begin(handle, ax, ay, 1.0, 10.0);
            let rev_before_drag = saier_studio_get_state_revision(handle);
            saier_studio_pointer_move(handle, ax + 40.0, ay + 24.0, 1.0, 20.0);
            assert!(saier_studio_get_state_revision(handle) > rev_before_drag);
            let snap_drag = read_snapshot(handle);
            assert_eq!(snap_drag["ruler_drag_active"], true);
            saier_studio_pointer_end(handle);

            let snap_done = read_snapshot(handle);
            assert_eq!(snap_done["ruler_drag_active"], false);
            let new_ax = snap_done["ruler_layers"][0]["handles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|h| h["kind"] == "vp_a")
                .unwrap()["pos_screen"][0]
                .as_f64()
                .unwrap() as f32;
            assert!((new_ax - (ax + 40.0)).abs() < 1.5);

            run_cmd(handle, r#"{"type":"undo"}"#);
            let snap_undo = read_snapshot(handle);
            let restored_ax = snap_undo["ruler_layers"][0]["handles"]
                .as_array()
                .unwrap()
                .iter()
                .find(|h| h["kind"] == "vp_a")
                .unwrap()["pos_screen"][0]
                .as_f64()
                .unwrap() as f32;
            assert!((restored_ax - ax).abs() < 1.0);

            assert!(saier_studio_hit_test_ruler_handle(handle, ax, ay));
            saier_studio_pan_by(handle, 120.0, 0.0);
            assert!(!saier_studio_hit_test_ruler_handle(handle, ax, ay));

            saier_studio_set_modifiers(handle, true, false, false, false, false);
            let rev_before_shift_hover = saier_studio_get_state_revision(handle);
            saier_studio_pointer_hover(handle, 400.0, 300.0);
            assert!(saier_studio_get_state_revision(handle) > rev_before_shift_hover);

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_on_canvas_text_editing_ime_commands_and_overlay_roundtrip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("text_editing");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(h: *mut SaierStudioHandle, json: &str) -> bool {
                let c = CString::new(json).unwrap();
                unsafe { saier_studio_dispatch_command_json(h, c.as_ptr()) }
            }
            unsafe fn read_snapshot(h: *const SaierStudioHandle) -> serde_json::Value {
                let ptr = unsafe { saier_studio_copy_state_json(h) };
                assert!(!ptr.is_null());
                let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
                unsafe { saier_studio_free_string(ptr) };
                serde_json::from_str(&s).unwrap()
            }

            assert!(run_cmd(
                handle,
                r#"{"type":"add_text_layer","text":"Hello","font_size":36}"#
            ));
            let snap0 = read_snapshot(handle);
            let text_id = snap0["active_layer_id"].as_u64().unwrap();
            assert!(snap0["text_edit_overlay"].is_null());

            let begin_cmd = format!(r#"{{"type":"begin_text_edit","id":{text_id}}}"#);
            assert!(run_cmd(handle, &begin_cmd));

            assert!(run_cmd(
                handle,
                r#"{"type":"text_edit_preedit","text":"nihao","start":5,"length":0}"#
            ));
            let snap_pre = read_snapshot(handle);
            assert_eq!(snap_pre["text_edit_overlay"]["has_preedit"], true);
            assert!(!snap_pre["text_edit_overlay"]["preedit_quads_screen"]
                .as_array()
                .unwrap()
                .is_empty());

            assert!(run_cmd(
                handle,
                r#"{"type":"text_edit_insert","text":"世界"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"text_edit_key","key":"select_all"}"#
            ));
            let snap_sel = read_snapshot(handle);
            assert_eq!(snap_sel["text_edit_overlay"]["has_selection"], true);
            assert_eq!(snap_sel["text_edit_overlay"]["selected_text"], "Hello世界");

            assert!(run_cmd(
                handle,
                r#"{"type":"update_active_text_edit_spec","font_weight":700,"italic":true,"align":"center"}"#
            ));
            let snap_upd = read_snapshot(handle);
            assert_eq!(snap_upd["text_edit_overlay"]["font_weight"], 700);
            assert_eq!(snap_upd["text_edit_overlay"]["italic"], true);
            assert_eq!(snap_upd["text_edit_overlay"]["align"], "center");

            assert!(run_cmd(handle, r#"{"type":"commit_text_edit"}"#));
            let snap_done = read_snapshot(handle);
            assert!(snap_done["text_edit_overlay"].is_null());
            let active_layer = snap_done["layers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["id"].as_u64() == Some(text_id))
                .unwrap();
            assert_eq!(active_layer["text_content"], "Hello世界");

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_viewport_state_revision_split_and_overlays() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("viewport_revision_split");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(h: *mut SaierStudioHandle, json: &str) -> bool {
                let c = CString::new(json).unwrap();
                unsafe { saier_studio_dispatch_command_json(h, c.as_ptr()) }
            }

            // Null safety checks.
            let mut vp = SaierViewportState {
                viewport_revision: 0,
                zoom: 0.0,
                rotation_deg: 0.0,
                pan_x: 0.0,
                pan_y: 0.0,
                flip_h: false,
                has_viewport_overlays: false,
            };
            assert!(!saier_studio_get_viewport_state(std::ptr::null(), &mut vp));
            assert!(!saier_studio_get_viewport_state(
                handle,
                std::ptr::null_mut()
            ));

            saier_studio_resize_viewport(handle, 1600, 1000, 800.0, 500.0);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert!(!vp.has_viewport_overlays);

            let state_rev_0 = saier_studio_get_state_revision(handle);
            let vp_rev_0 = vp.viewport_revision;

            // Non-finite inputs and overflow must be rejected without poisoning stored transform.
            saier_studio_zoom_at(handle, f32::NAN, 250.0, 1.5);
            saier_studio_zoom_at(handle, 400.0, 250.0, -1.0);
            saier_studio_zoom_at(handle, 400.0, 250.0, f32::INFINITY);
            saier_studio_pan_by(handle, f32::NAN, 10.0);
            saier_studio_rotate_by(handle, f32::NEG_INFINITY);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert_eq!(vp.viewport_revision, vp_rev_0);
            assert_eq!(saier_studio_get_state_revision(handle), state_rev_0);

            // Repeated finite FLT_MAX pans must not overflow stored pan to infinity.
            saier_studio_pan_by(handle, f32::MAX, 0.0);
            saier_studio_pan_by(handle, f32::MAX, 0.0);
            assert!((*handle).ctrl.pan()[0].is_finite());
            saier_studio_center_canvas(handle);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            let state_rev_0 = saier_studio_get_state_revision(handle);
            let vp_rev_0 = vp.viewport_revision;
            let zoom_0 = vp.zoom;
            let pan_x_0 = vp.pan_x;

            // Interactive zoom/pan/rotate advance viewport_revision + viewport_dirty, NOT state_revision.
            saier_studio_zoom_at(handle, 400.0, 250.0, 1.5);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert_eq!(saier_studio_get_state_revision(handle), state_rev_0);
            assert!(vp.viewport_revision > vp_rev_0);
            assert!((vp.zoom - zoom_0 * 1.5).abs() < 1e-3);
            assert!((*handle).viewport_dirty);

            let vp_rev_1 = vp.viewport_revision;
            saier_studio_pan_by(handle, 42.0, -18.0);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert_eq!(saier_studio_get_state_revision(handle), state_rev_0);
            assert!(vp.viewport_revision > vp_rev_1);
            assert!((vp.pan_x - pan_x_0).abs() > 1.0);

            let vp_rev_2 = vp.viewport_revision;
            saier_studio_rotate_by(handle, 0.25);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert_eq!(saier_studio_get_state_revision(handle), state_rev_0);
            assert!(vp.viewport_revision > vp_rev_2);
            assert!(vp.rotation_deg.abs() > 10.0);

            // Structural commands / center_canvas bump both state_revision and viewport_revision.
            let vp_rev_3 = vp.viewport_revision;
            saier_studio_center_canvas(handle);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert!(saier_studio_get_state_revision(handle) > state_rev_0);
            assert!(vp.viewport_revision > vp_rev_3);

            // Overlay presence detection (symmetry on -> true, symmetry off -> false).
            assert!(run_cmd(
                handle,
                r#"{"type":"set_symmetry_mode","mode":"vertical"}"#
            ));
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert!(vp.has_viewport_overlays);

            assert!(run_cmd(
                handle,
                r#"{"type":"set_symmetry_mode","mode":"none"}"#
            ));
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert!(!vp.has_viewport_overlays);

            // Shift-line preview appearance under a stationary pointer after pan moves canvas underneath.
            saier_studio_pointer_begin(handle, 400.0, 250.0, 0.8, 10.0);
            saier_studio_pointer_end(handle);
            saier_studio_set_modifiers(handle, true, false, false, false, false);
            // Pan canvas far away while pointer stays stationary at (400, 250) -> no preview.
            saier_studio_pointer_hover(handle, 400.0, 250.0);
            saier_studio_pan_by(handle, 10_000.0, 0.0);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert!(!vp.has_viewport_overlays);
            // Pan canvas back under the same stationary pointer -> straight-line preview becomes active.
            saier_studio_pan_by(handle, -10_000.0, 0.0);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert!(vp.has_viewport_overlays);
            saier_studio_set_modifiers(handle, false, false, false, false, false);

            // Split preview cache invalidation after editing while split view is off.
            assert!(run_cmd(
                handle,
                r#"{"type":"set_split_view_mode","mode":"canvas_preview"}"#
            ));
            let mut sw0: u32 = 0;
            let mut sh0: u32 = 0;
            assert!(saier_studio_get_split_preview_size(
                handle, &mut sw0, &mut sh0
            ));
            assert!(sw0 > 0 && sh0 > 0);
            let mut buf0 = vec![0u8; (sw0 * sh0 * 4) as usize];
            let mut ow0: u32 = 0;
            let mut oh0: u32 = 0;
            assert!(saier_studio_copy_split_preview_rgba(
                handle,
                buf0.as_mut_ptr(),
                buf0.len(),
                &mut ow0,
                &mut oh0
            ));

            // Turn split preview off, paint a dark stroke (draining navigator_dirty_rects), then reopen.
            assert!(run_cmd(
                handle,
                r#"{"type":"set_split_view_mode","mode":"off"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_color","rgba":[0.0,0.0,0.0,1.0]}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_brush_radius","value":80.0}"#
            ));
            saier_studio_pointer_begin(handle, 400.0, 250.0, 1.0, 50.0);
            saier_studio_pointer_move(handle, 480.0, 320.0, 1.0, 66.0);
            saier_studio_pointer_end(handle);

            assert!(run_cmd(
                handle,
                r#"{"type":"set_split_view_mode","mode":"canvas_preview"}"#
            ));
            let mut sw1: u32 = 0;
            let mut sh1: u32 = 0;
            assert!(saier_studio_get_split_preview_size(
                handle, &mut sw1, &mut sh1
            ));
            let mut buf1 = vec![0u8; (sw1 * sh1 * 4) as usize];
            let mut ow1: u32 = 0;
            let mut oh1: u32 = 0;
            assert!(saier_studio_copy_split_preview_rgba(
                handle,
                buf1.as_mut_ptr(),
                buf1.len(),
                &mut ow1,
                &mut oh1
            ));
            assert_ne!(
                buf0, buf1,
                "reopened split preview must reflect edits made while off"
            );

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_selection_drag_bumps_revision_and_emits_live_previews_and_loops() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("selection_drag_live");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        unsafe {
            let handle = saier_studio_create();
            saier_studio_resize_viewport(handle, 1280, 800, 1280.0, 800.0);

            let run_cmd = |h: *mut SaierStudioHandle, json: &str| -> bool {
                let c = CString::new(json).unwrap();
                saier_studio_dispatch_command_json(h, c.as_ptr())
            };
            let snap_json = |h: *mut SaierStudioHandle| -> serde_json::Value {
                let ptr = saier_studio_copy_state_json(h);
                assert!(!ptr.is_null());
                let s = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                saier_studio_free_string(ptr);
                serde_json::from_str(&s).unwrap()
            };
            let overlay_json = |h: *mut SaierStudioHandle| -> serde_json::Value {
                let ptr = saier_studio_copy_selection_overlay_json(h);
                assert!(!ptr.is_null());
                let s = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
                saier_studio_free_string(ptr);
                serde_json::from_str(&s).unwrap()
            };

            // 1. Rect selection: pointer_move bumps ONLY lightweight selection_overlay_revision
            // (keeping full state_revision quiet so 120Hz drags don't rebuild menus/inspectors!).
            assert!(run_cmd(
                handle,
                r#"{"type":"select_tool","tool":"select_rect"}"#
            ));
            let state_rev_before_drag = saier_studio_get_state_revision(handle);
            saier_studio_pointer_begin(handle, 400.0, 260.0, 1.0, 10.0);
            assert_eq!(
                saier_studio_get_state_revision(handle),
                state_rev_before_drag,
                "marquee pointer_begin should not force a full snapshot rebuild"
            );
            let ov_rev_begin = saier_studio_get_selection_overlay_revision(handle);
            saier_studio_pointer_move(handle, 580.0, 350.0, 1.0, 26.0);
            let ov_rev_move = saier_studio_get_selection_overlay_revision(handle);
            assert!(
                ov_rev_move > ov_rev_begin,
                "pointer_move during selection drag must bump selection_overlay_revision"
            );
            assert_eq!(
                saier_studio_get_state_revision(handle),
                state_rev_before_drag,
                "pointer_move during selection drag must NOT bump full state_revision"
            );
            let drag_ov = overlay_json(handle);
            assert_eq!(drag_ov["selection_drag_active"], true);
            assert!(drag_ov["active_rect_preview_screen"].is_array());
            let rect_size = drag_ov["active_selection_size_doc"].as_array().unwrap();
            assert_ne!(rect_size[0], rect_size[1]);

            // Modifiers during selection drag bump selection_overlay_revision AND update geometry.
            saier_studio_set_modifiers(handle, true, false, false, false, false);
            assert!(saier_studio_get_selection_overlay_revision(handle) > ov_rev_move);
            assert_eq!(
                saier_studio_get_state_revision(handle),
                state_rev_before_drag
            );
            let sq_ov = overlay_json(handle);
            let sq_size = sq_ov["active_selection_size_doc"].as_array().unwrap();
            assert_eq!(
                sq_size[0], sq_size[1],
                "Shift mid-drag must update emitted active_selection_size_doc to 1:1"
            );
            saier_studio_set_modifiers(handle, false, false, false, false, false);

            saier_studio_pointer_end(handle);
            assert!(saier_studio_get_state_revision(handle) > state_rev_before_drag);
            let committed_snap = snap_json(handle);
            assert_eq!(committed_snap["has_selection"], true);
            assert_eq!(committed_snap["selection_drag_active"], false);
            let loops = committed_snap["selection_loops_screen"].as_array().unwrap();
            assert_eq!(loops.len(), 1);
            assert_eq!(loops[0].as_array().unwrap().len(), 4);

            // Panning with a committed selection advances selection_overlay_revision without
            // bumping state_revision or forcing has_viewport_overlays full snapshot rebuilds.
            let state_rev_after_commit = saier_studio_get_state_revision(handle);
            let ov_rev_before_pan = saier_studio_get_selection_overlay_revision(handle);
            saier_studio_pan_by(handle, 24.0, -12.0);
            assert_eq!(
                saier_studio_get_state_revision(handle),
                state_rev_after_commit
            );
            assert!(saier_studio_get_selection_overlay_revision(handle) > ov_rev_before_pan);

            // 2. Ellipse selection streams closed active_lasso_preview_screen while dragging.
            assert!(run_cmd(
                handle,
                r#"{"type":"select_tool","tool":"select_ellipse"}"#
            ));
            saier_studio_pointer_begin(handle, 420.0, 280.0, 1.0, 40.0);
            let ov_rev_eb = saier_studio_get_selection_overlay_revision(handle);
            saier_studio_pointer_move(handle, 540.0, 360.0, 1.0, 56.0);
            assert!(saier_studio_get_selection_overlay_revision(handle) > ov_rev_eb);
            let ellipse_ov = overlay_json(handle);
            assert_eq!(ellipse_ov["active_selection_preview_closed"], true);
            assert_eq!(
                ellipse_ov["active_lasso_preview_screen"]
                    .as_array()
                    .unwrap()
                    .len(),
                64
            );
            assert!(run_cmd(handle, r#"{"type":"cancel_selection_drag"}"#));
            let after_cancel = snap_json(handle);
            assert_eq!(after_cancel["selection_drag_active"], false);
            assert_eq!(after_cancel["has_selection"], true);

            // 3. Lasso selection streams open polyline preview while dragging.
            assert!(run_cmd(
                handle,
                r#"{"type":"select_tool","tool":"select_lasso"}"#
            ));
            saier_studio_pointer_begin(handle, 400.0, 260.0, 1.0, 70.0);
            saier_studio_pointer_move(handle, 480.0, 260.0, 1.0, 86.0);
            saier_studio_pointer_move(handle, 440.0, 340.0, 1.0, 102.0);
            let lasso_ov = overlay_json(handle);
            assert_eq!(lasso_ov["active_selection_preview_closed"], false);
            assert!(
                lasso_ov["active_lasso_preview_screen"]
                    .as_array()
                    .unwrap()
                    .len()
                    >= 3
            );
            saier_studio_pointer_end(handle);

            // 4. SelectionPen live painting bumps selection_overlay_revision on pointer_move.
            assert!(run_cmd(
                handle,
                r#"{"type":"select_tool","tool":"selection_pen"}"#
            ));
            saier_studio_pointer_begin(handle, 500.0, 300.0, 1.0, 120.0);
            let ov_rev_sp = saier_studio_get_selection_overlay_revision(handle);
            saier_studio_pointer_move(handle, 530.0, 310.0, 1.0, 136.0);
            assert!(saier_studio_get_selection_overlay_revision(handle) > ov_rev_sp);
            saier_studio_pointer_end(handle);

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_workspace_layout_floating_and_custom_workspaces_roundtrip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("workspace_layout");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(h: *mut SaierStudioHandle, json: &str) -> bool {
                let c = CString::new(json).unwrap();
                unsafe { saier_studio_dispatch_command_json(h, c.as_ptr()) }
            }
            unsafe fn read_snapshot(h: *const SaierStudioHandle) -> serde_json::Value {
                let ptr = unsafe { saier_studio_copy_state_json(h) };
                assert!(!ptr.is_null());
                let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
                unsafe { saier_studio_free_string(ptr) };
                serde_json::from_str(&s).unwrap()
            }

            let snap0 = read_snapshot(handle);
            assert_eq!(snap0["workspace_layout"]["preset"], "sai2_classic");
            assert_eq!(snap0["workspace_layout"]["show_left_dock"], true);
            assert_eq!(snap0["workspace_layout"]["show_right_dock"], true);
            assert_eq!(
                snap0["workspace_layout"]["panels"]
                    .as_array()
                    .unwrap()
                    .len(),
                4
            );

            // Preset & dock visibility toggles
            assert!(run_cmd(
                handle,
                r#"{"type":"set_workspace_preset","preset":"left_handed"}"#
            ));
            let snap1 = read_snapshot(handle);
            assert_eq!(snap1["workspace_layout"]["preset"], "left_handed");
            assert_eq!(snap1["workspace_layout"]["tool_strip_side"], "right");

            assert!(run_cmd(handle, r#"{"type":"toggle_left_dock"}"#));
            assert!(run_cmd(handle, r#"{"type":"toggle_right_dock"}"#));
            let snap2 = read_snapshot(handle);
            assert_eq!(snap2["workspace_layout"]["show_left_dock"], false);
            assert_eq!(snap2["workspace_layout"]["show_right_dock"], false);

            assert!(run_cmd(
                handle,
                r#"{"type":"set_dock_visibility","left":true,"right":false}"#
            ));
            let snap3 = read_snapshot(handle);
            assert_eq!(snap3["workspace_layout"]["show_left_dock"], true);
            assert_eq!(snap3["workspace_layout"]["show_right_dock"], false);

            // Panel floating, rect, hidden, dock_panel_to_side, collapsed, side toggle
            assert!(run_cmd(
                handle,
                r#"{"type":"set_panel_floating","panel":"layers","floating":true}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_floating_panel_rect","panel":"layers","x":140.0,"y":80.0,"width":280.0,"height":360.0}"#
            ));
            let snap4 = read_snapshot(handle);
            let layers_panel = snap4["workspace_layout"]["panels"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["id"] == "layers")
                .unwrap();
            assert_eq!(layers_panel["floating"], true);
            assert_eq!(layers_panel["floating_rect"]["x"], 140.0);
            assert_eq!(layers_panel["floating_rect"]["width"], 280.0);

            assert!(run_cmd(
                handle,
                r#"{"type":"toggle_panel_hidden","panel":"layers"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_panel_hidden","panel":"layers","hidden":false}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"toggle_panel_floating","panel":"layers"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"dock_panel_to_side","panel":"layers","side":"right"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"toggle_panel_side","panel":"navigator"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"toggle_panel_collapsed","panel":"navigator"}"#
            ));

            // Dock metrics & custom workspaces
            assert!(run_cmd(
                handle,
                r#"{"type":"set_dock_metrics","left_width":300.0,"right_width":320.0,"left_split_ratio":0.5,"right_split_ratio":0.35}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"save_custom_workspace","name":"My Inking"}"#
            ));
            let snap5 = read_snapshot(handle);
            assert_eq!(
                snap5["workspace_layout"]["active_custom_workspace"],
                "My Inking"
            );
            assert_eq!(
                snap5["workspace_layout"]["custom_workspaces"],
                serde_json::json!(["My Inking"])
            );
            assert_eq!(snap5["workspace_layout"]["left_dock_width"], 300.0);

            assert!(run_cmd(handle, r#"{"type":"reset_workspace_layout"}"#));
            let snap6 = read_snapshot(handle);
            assert!(snap6["workspace_layout"]["active_custom_workspace"].is_null());
            assert_eq!(snap6["workspace_layout"]["preset"], "sai2_classic");

            assert!(run_cmd(
                handle,
                r#"{"type":"apply_custom_workspace","name":"My Inking"}"#
            ));
            let snap7 = read_snapshot(handle);
            assert_eq!(
                snap7["workspace_layout"]["active_custom_workspace"],
                "My Inking"
            );
            assert_eq!(snap7["workspace_layout"]["left_dock_width"], 300.0);

            assert!(run_cmd(
                handle,
                r#"{"type":"delete_custom_workspace","name":"My Inking"}"#
            ));
            let snap8 = read_snapshot(handle);
            assert!(snap8["workspace_layout"]["active_custom_workspace"].is_null());
            assert_eq!(
                snap8["workspace_layout"]["custom_workspaces"],
                serde_json::json!([])
            );

            // Invalid panel/preset/side strings are rejected cleanly
            assert!(!run_cmd(
                handle,
                r#"{"type":"set_workspace_preset","preset":"unknown_preset"}"#
            ));
            assert!(!run_cmd(
                handle,
                r#"{"type":"dock_panel_to_side","panel":"invalid","side":"left"}"#
            ));

            // M12-01: watercolor fringe radius & paper texture scale preservation roundtrip
            let active_id = snap8["layers"]
                .as_array()
                .and_then(|arr| arr.iter().find(|l| l["is_active"] == true))
                .and_then(|l| l["id"].as_u64())
                .unwrap();
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"set_layer_watercolor_fringe","id":{active_id},"fringe":0.8}}"#
                )
            ));
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"set_layer_watercolor_fringe_radius","id":{active_id},"radius":9.5}}"#
                )
            ));
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"set_layer_paper_texture","id":{active_id},"kind":"watercolor","scale":2.25,"strength":0.6}}"#
                )
            ));
            // Omitting scale preserves existing 2.25 while updating strength/kind
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"set_layer_paper_texture","id":{active_id},"kind":"canvas","strength":0.45}}"#
                )
            ));
            let snap_m12 = read_snapshot(handle);
            let m12_layer = snap_m12["layers"]
                .as_array()
                .unwrap()
                .iter()
                .find(|l| l["id"] == active_id)
                .unwrap();
            assert!((m12_layer["watercolor_fringe"].as_f64().unwrap() - 0.8).abs() < 1e-4);
            assert!((m12_layer["watercolor_fringe_radius"].as_f64().unwrap() - 9.5).abs() < 1e-4);
            assert_eq!(m12_layer["paper_texture_kind"], "canvas");
            assert!((m12_layer["paper_texture_strength"].as_f64().unwrap() - 0.45).abs() < 1e-4);
            assert!((m12_layer["paper_texture_scale"].as_f64().unwrap() - 2.25).abs() < 1e-4);

            // Round-trip imported SAI2 min/max paper scales (0.1 = 10%, 10.0 = 1000%).
            for expected_scale in [0.1f64, 10.0f64] {
                assert!(run_cmd(
                    handle,
                    &format!(
                        r#"{{"type":"set_layer_paper_texture","id":{active_id},"kind":"canvas","scale":{expected_scale},"strength":0.45}}"#
                    )
                ));
                let snap_scale = read_snapshot(handle);
                let scale_layer = snap_scale["layers"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|l| l["id"] == active_id)
                    .unwrap();
                assert!(
                    (scale_layer["paper_texture_scale"].as_f64().unwrap() - expected_scale).abs()
                        < 1e-4
                );
            }

            // M12-02: saier_studio_set_rotation, new tool option commands, and pull-string overlay guide.
            let mut vp = SaierViewportState {
                viewport_revision: 0,
                zoom: 0.0,
                rotation_deg: 0.0,
                pan_x: 0.0,
                pan_y: 0.0,
                flip_h: false,
                has_viewport_overlays: false,
            };
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            let state_rev_before = saier_studio_get_state_revision(handle);
            let vp_rev_before = vp.viewport_revision;
            saier_studio_set_rotation(handle, f32::NAN);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert_eq!(vp.viewport_revision, vp_rev_before);

            saier_studio_set_rotation(handle, std::f32::consts::FRAC_PI_4);
            assert!(saier_studio_get_viewport_state(handle, &mut vp));
            assert_eq!(saier_studio_get_state_revision(handle), state_rev_before);
            assert!(vp.viewport_revision > vp_rev_before);
            assert!((vp.rotation_deg - 45.0).abs() < 0.25);

            assert!(run_cmd(
                handle,
                r#"{"type":"set_fill_tolerance","tolerance":0.33}"#
            ));
            assert!(run_cmd(handle, r#"{"type":"set_fill_close_gap","px":5}"#));
            assert!(run_cmd(handle, r#"{"type":"set_fill_expand","px":-2}"#));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_fill_sample_mode","mode":"all_visible"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_wand_tolerance","tolerance":0.28}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_wand_sample_mode","mode":"active_layer"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_liquify_mode","mode":"twirl_cw"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_liquify_strength","strength":0.82}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_gradient_radial","radial":true}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_gradient_to_transparent","to_transparent":true}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_vector_erase_mode","mode":"segment"}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"delete_selected_vector_strokes"}"#
            ));
            assert!(run_cmd(handle, r#"{"type":"set_fill_expand","px":3}"#));

            let snap_m12_02 = read_snapshot(handle);
            assert!((snap_m12_02["fill_tolerance"].as_f64().unwrap() - 0.33).abs() < 1e-4);
            assert_eq!(snap_m12_02["fill_close_gap_px"], 5);
            assert_eq!(snap_m12_02["fill_expand_px"], 3);
            assert_eq!(snap_m12_02["fill_sample_mode"], "all_visible");
            assert!((snap_m12_02["wand_tolerance"].as_f64().unwrap() - 0.28).abs() < 1e-4);
            assert_eq!(snap_m12_02["wand_sample_mode"], "active_layer");
            assert_eq!(snap_m12_02["liquify_mode"], "twirl_cw");
            assert!((snap_m12_02["liquify_strength"].as_f64().unwrap() - 0.82).abs() < 1e-4);
            assert_eq!(snap_m12_02["gradient_radial"], true);
            assert_eq!(snap_m12_02["gradient_to_transparent"], true);
            assert_eq!(snap_m12_02["vector_erase_mode"], "segment");

            // Pull-string S-5 (level 20) exposes stabilizer_guide_screen on the lightweight overlay JSON.
            assert!(run_cmd(handle, r#"{"type":"select_tool","tool":"pen"}"#));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_stabilizer_level","level":20}"#
            ));
            let snap_s5 = read_snapshot(handle);
            assert_eq!(snap_s5["stabilizer_label"], "S-5");
            saier_studio_pointer_begin(handle, 300.0, 250.0, 1.0, 10.0);
            saier_studio_pointer_move(handle, 420.0, 260.0, 1.0, 30.0);
            let ov_ptr = saier_studio_copy_selection_overlay_json(handle);
            assert!(!ov_ptr.is_null());
            let ov_json: serde_json::Value =
                serde_json::from_str(CStr::from_ptr(ov_ptr).to_str().unwrap()).unwrap();
            saier_studio_free_string(ov_ptr);
            assert_eq!(
                ov_json["stabilizer_guide_screen"]
                    .as_array()
                    .map(|a| a.len()),
                Some(2)
            );
            saier_studio_pointer_end(handle);
            let ov_end_ptr = saier_studio_copy_selection_overlay_json(handle);
            let ov_end_json: serde_json::Value =
                serde_json::from_str(CStr::from_ptr(ov_end_ptr).to_str().unwrap()).unwrap();
            saier_studio_free_string(ov_end_ptr);
            assert!(ov_end_json["stabilizer_guide_screen"].is_null());

            // When pointer moves back onto the ink anchor, the disappearing guide MUST still bump
            // `selection_overlay_revision` so macOS redraws to clear the tether, and vector freehand
            // with S-5 must also bump `selection_overlay_revision`.
            saier_studio_pointer_begin(handle, 300.0, 250.0, 1.0, 40.0);
            saier_studio_pointer_move(handle, 340.0, 250.0, 1.0, 50.0);
            let ov_guide_on = saier_studio_get_selection_overlay_revision(handle);
            let ov_on_ptr = saier_studio_copy_selection_overlay_json(handle);
            let ov_on_json: serde_json::Value =
                serde_json::from_str(CStr::from_ptr(ov_on_ptr).to_str().unwrap()).unwrap();
            saier_studio_free_string(ov_on_ptr);
            let ink_pt = ov_on_json["stabilizer_guide_screen"][0]
                .as_array()
                .expect("active guide segment before clearing");
            let ink_sx = ink_pt[0].as_f64().unwrap() as f32;
            let ink_sy = ink_pt[1].as_f64().unwrap() as f32;
            saier_studio_pointer_move(handle, ink_sx, ink_sy, 1.0, 60.0);
            let ov_guide_off = saier_studio_get_selection_overlay_revision(handle);
            assert!(
                ov_guide_off > ov_guide_on,
                "disappearing pull-string guide must bump selection_overlay_revision"
            );
            let ov_clear_ptr = saier_studio_copy_selection_overlay_json(handle);
            let ov_clear_json: serde_json::Value =
                serde_json::from_str(CStr::from_ptr(ov_clear_ptr).to_str().unwrap()).unwrap();
            saier_studio_free_string(ov_clear_ptr);
            assert!(ov_clear_json["stabilizer_guide_screen"].is_null());
            saier_studio_pointer_end(handle);

            assert!(run_cmd(handle, r#"{"type":"add_vector_layer"}"#));
            assert!(run_cmd(handle, r#"{"type":"select_tool","tool":"pen"}"#));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_stabilizer_level","level":20}"#
            ));
            saier_studio_pointer_begin(handle, 300.0, 250.0, 1.0, 70.0);
            let ov_vec_before = saier_studio_get_selection_overlay_revision(handle);
            saier_studio_pointer_move(handle, 420.0, 260.0, 1.0, 80.0);
            let ov_vec_after = saier_studio_get_selection_overlay_revision(handle);
            assert!(
                ov_vec_after > ov_vec_before,
                "vector freehand with S-5 pull-string must bump selection_overlay_revision"
            );
            saier_studio_pointer_end(handle);

            // Quick tap of temporary tool shortcut leaves the tool as Eraser (FFI returns false),
            // but still bumps state revision and clears `spring_loaded_label` / `spring_loaded_active`.
            assert!(run_cmd(handle, r#"{"type":"select_tool","tool":"pen"}"#));
            assert!(run_cmd(
                handle,
                r#"{"type":"trigger_key_chord","code":"e","timestamp_ms":1000}"#
            ));
            let snap_tap_down = read_snapshot(handle);
            assert_eq!(snap_tap_down["tool"], "eraser");
            assert_eq!(snap_tap_down["spring_loaded_active"], true);
            assert!(snap_tap_down["spring_loaded_label"].is_string());
            let rev_before = saier_studio_get_state_revision(handle);
            assert!(!run_cmd(
                handle,
                r#"{"type":"key_up_code","code":"e","timestamp_ms":1040}"#
            ));
            assert!(saier_studio_get_state_revision(handle) > rev_before);
            let snap_tap_up = read_snapshot(handle);
            assert_eq!(snap_tap_up["tool"], "eraser");
            assert_eq!(snap_tap_up["spring_loaded_active"], false);
            assert!(snap_tap_up["spring_loaded_label"].is_null());

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_m12_05_brush_assets_organization_and_compact_panel() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("m12_05");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let tmp_dir = std::env::temp_dir().join(format!("saier-ffi-m12-05-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();
        let pkg_path = tmp_dir.join("ffi_pack.saierbrush");
        let export_path = tmp_dir.join("ffi_exported.saierbrush");

        let tex = saier_brush::CustomBrushTexture::new("FFI Paper", 4, 4, vec![128u8; 16]).unwrap();
        let mut p1 = saier_brush::BrushPreset::default_binary_pen(2.0);
        p1.id = "ffi-bin-1".to_owned();
        p1.name = "FFI Binary".to_owned();
        p1.group = Some("Inking".to_owned());
        p1.sort_order = 0;
        p1.texture_id = Some("ffi-paper".to_owned());
        p1.texture_strength = 0.65;
        let json = saier_brush::export_single_preset_package_with_assets(
            &p1,
            None,
            None,
            Some(("ffi-paper", &tex)),
        )
        .unwrap();
        std::fs::write(&pkg_path, json).unwrap();

        let run_cmd = |handle: *mut SaierStudioHandle, json: &str| -> bool {
            let cstr = std::ffi::CString::new(json).unwrap();
            unsafe { saier_studio_dispatch_command_json(handle, cstr.as_ptr()) }
        };
        let read_snapshot = |handle: *mut SaierStudioHandle| -> serde_json::Value {
            unsafe {
                let ptr = saier_studio_copy_state_json(handle);
                let val = serde_json::from_str(CStr::from_ptr(ptr).to_str().unwrap()).unwrap();
                saier_studio_free_string(ptr);
                val
            }
        };

        unsafe {
            let handle = saier_studio_create();
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"import_brush_package_from_path","path":{}}}"#,
                    serde_json::to_string(&pkg_path.to_string_lossy().into_owned()).unwrap()
                )
            ));
            let s1 = read_snapshot(handle);
            assert_eq!(s1["tool"], "binary_pen");
            assert_eq!(s1["active_custom_texture_id"], "ffi-paper");
            assert_eq!(s1["custom_textures"].as_array().unwrap().len(), 1);
            assert_eq!(s1["custom_presets"][0]["binary_mode"], true);
            assert_eq!(s1["custom_presets"][0]["group"], "Inking");

            assert!(run_cmd(
                handle,
                r#"{"type":"duplicate_custom_brush_preset","id":"ffi-bin-1"}"#
            ));
            let s2 = read_snapshot(handle);
            assert_eq!(s2["custom_presets"].as_array().unwrap().len(), 2);
            let dup_id = s2["active_custom_preset_id"].as_str().unwrap().to_owned();

            assert!(run_cmd(
                handle,
                &format!(r#"{{"type":"reorder_custom_brush_preset","id":"{dup_id}","delta":-1}}"#)
            ));
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"set_custom_brush_preset_group","id":"{dup_id}","group":"Moved"}}"#
                )
            ));
            let s3 = read_snapshot(handle);
            assert_eq!(s3["custom_presets"][0]["id"], dup_id);
            assert_eq!(s3["custom_presets"][0]["sort_order"], 0);
            assert_eq!(s3["custom_presets"][0]["group"], "Moved");

            assert!(run_cmd(
                handle,
                r#"{"type":"set_sai2_compact_brush_panel","enabled":true}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"set_brush_radius","value":30.0}"#
            ));
            assert!(run_cmd(
                handle,
                r#"{"type":"reset_active_brush_to_default"}"#
            ));
            let s4 = read_snapshot(handle);
            assert_eq!(s4["sai2_compact_brush_panel"], true);
            assert!((s4["brush_radius"].as_f64().unwrap() - 2.0).abs() < 1e-4);
            assert_eq!(s4["color_wheel_style"], "sai2_square");

            assert!(run_cmd(
                handle,
                r#"{"type":"set_color_wheel_style","style":"procreate_disc"}"#
            ));
            assert_eq!(read_snapshot(handle)["color_wheel_style"], "procreate_disc");

            assert!(run_cmd(
                handle,
                r#"{"type":"set_color_wheel_style","style":"triangle"}"#
            ));
            assert_eq!(read_snapshot(handle)["color_wheel_style"], "triangle");

            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"export_brush_package_to_path","path":{}}}"#,
                    serde_json::to_string(&export_path.to_string_lossy().into_owned()).unwrap()
                )
            ));
            assert!(export_path.is_file());

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn brush_shelf_slots_and_height_roundtrip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("brush_shelf");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        let run_cmd = |handle: *mut SaierStudioHandle, json: &str| -> bool {
            let cstr = std::ffi::CString::new(json).unwrap();
            unsafe { saier_studio_dispatch_command_json(handle, cstr.as_ptr()) }
        };
        let read_snapshot = |handle: *mut SaierStudioHandle| -> serde_json::Value {
            unsafe {
                let ptr = saier_studio_copy_state_json(handle);
                let val = serde_json::from_str(CStr::from_ptr(ptr).to_str().unwrap()).unwrap();
                saier_studio_free_string(ptr);
                val
            }
        };

        unsafe {
            let handle = saier_studio_create();

            // 1. Height resize (clamped)
            assert!(run_cmd(
                handle,
                r#"{"type":"set_brush_shelf_height","height":214.0}"#
            ));
            let s1 = read_snapshot(handle);
            assert!(
                (s1["workspace_layout"]["brush_shelf_height"]
                    .as_f64()
                    .unwrap()
                    - 214.0)
                    .abs()
                    < 1e-3
            );

            assert!(run_cmd(
                handle,
                r#"{"type":"set_brush_shelf_height","height":999.0}"#
            ));
            let s1b = read_snapshot(handle);
            assert!(
                (s1b["workspace_layout"]["brush_shelf_height"]
                    .as_f64()
                    .unwrap()
                    - 420.0)
                    .abs()
                    < 1e-3
            );

            // 2. Move built-in slot to an empty slot -> leaves null gap
            let initial_classic = s1["brush_shelf_slots"]["classic"]
                .as_array()
                .unwrap()
                .clone();
            let first_id = initial_classic[0].as_str().unwrap().to_owned();
            let second_id = initial_classic[1].as_str().unwrap().to_owned();
            assert!(run_cmd(
                handle,
                r#"{"type":"move_brush_shelf_slot","tab":"classic","from_slot":0,"to_slot":10}"#
            ));
            let s2 = read_snapshot(handle);
            let slots2 = s2["brush_shelf_slots"]["classic"].as_array().unwrap();
            assert!(slots2[0].is_null());
            assert_eq!(slots2[10].as_str(), Some(first_id.as_str()));

            // 3. Swap two occupied slots
            assert!(run_cmd(
                handle,
                r#"{"type":"move_brush_shelf_slot","tab":"classic","from_slot":1,"to_slot":10}"#
            ));
            let s3 = read_snapshot(handle);
            let slots3 = s3["brush_shelf_slots"]["classic"].as_array().unwrap();
            assert_eq!(slots3[1].as_str(), Some(first_id.as_str()));
            assert_eq!(slots3[10].as_str(), Some(second_id.as_str()));

            // 4. Insert and remove blank slot
            assert!(run_cmd(
                handle,
                r#"{"type":"insert_brush_shelf_blank_slot","tab":"classic","slot":1}"#
            ));
            let s4 = read_snapshot(handle);
            let slots4 = s4["brush_shelf_slots"]["classic"].as_array().unwrap();
            assert!(slots4[1].is_null());
            assert_eq!(slots4[2].as_str(), Some(first_id.as_str()));

            assert!(run_cmd(
                handle,
                r#"{"type":"remove_brush_shelf_blank_slot","tab":"classic","slot":1}"#
            ));
            let s5 = read_snapshot(handle);
            let slots5 = s5["brush_shelf_slots"]["classic"].as_array().unwrap();
            assert_eq!(slots5[1].as_str(), Some(first_id.as_str()));

            // 5. Compact gaps and reset tab
            assert!(run_cmd(
                handle,
                r#"{"type":"compact_brush_shelf_tab","tab":"classic"}"#
            ));
            let s6 = read_snapshot(handle);
            let slots6 = s6["brush_shelf_slots"]["classic"].as_array().unwrap();
            assert!(slots6.iter().all(|v| !v.is_null()));

            assert!(run_cmd(
                handle,
                r#"{"type":"reset_brush_shelf_tab","tab":"classic"}"#
            ));
            let s7 = read_snapshot(handle);
            assert_eq!(
                s7["brush_shelf_slots"]["classic"].as_array().unwrap()[0].as_str(),
                Some(first_id.as_str())
            );

            // 6. Save custom brush directly into a specific sparse slot
            assert!(run_cmd(
                handle,
                r#"{"type":"save_custom_brush_preset_at_slot","slot":5}"#
            ));
            let s8 = read_snapshot(handle);
            let custom_id = s8["active_custom_preset_id"].as_str().unwrap().to_owned();
            let custom_slots = s8["brush_shelf_slots"]["custom"].as_array().unwrap();
            assert_eq!(custom_slots.len(), 6);
            assert!(custom_slots[0].is_null());
            assert_eq!(custom_slots[5].as_str(), Some(custom_id.as_str()));

            // 7. Create, rename, reorder custom tabs & quick-add built-in + custom brushes
            assert!(run_cmd(
                handle,
                r#"{"type":"create_brush_shelf_tab","name":"Binary"}"#
            ));
            let s9 = read_snapshot(handle);
            let tabs9 = s9["brush_shelf_tabs"].as_array().unwrap();
            assert_eq!(tabs9.len(), 7);
            let new_tab_id = tabs9.last().unwrap()["id"].as_str().unwrap().to_owned();
            assert_eq!(tabs9.last().unwrap()["name"].as_str(), Some("Binary"));

            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"rename_brush_shelf_tab","tab":"{new_tab_id}","name":"二值"}}"#
                )
            ));
            assert!(run_cmd(
                handle,
                &format!(r#"{{"type":"reorder_brush_shelf_tab","tab":"{new_tab_id}","delta":-1}}"#)
            ));
            let s10 = read_snapshot(handle);
            let tabs10 = s10["brush_shelf_tabs"].as_array().unwrap();
            assert_eq!(tabs10[5]["id"].as_str(), Some(new_tab_id.as_str()));
            assert_eq!(tabs10[5]["name"].as_str(), Some("二值"));

            // Quick-add built-in (append) and custom (explicit slot 3)
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"add_brush_to_shelf_tab","tab":"{new_tab_id}","brush_ref":"builtin:binary_pen"}}"#
                )
            ));
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"add_brush_to_shelf_tab","tab":"{new_tab_id}","brush_ref":"custom:{custom_id}","slot":3}}"#
                )
            ));
            let s11 = read_snapshot(handle);
            let mixed_slots = s11["brush_shelf_slots"][&new_tab_id].as_array().unwrap();
            assert_eq!(mixed_slots[0].as_str(), Some("builtin:binary_pen"));
            assert!(mixed_slots[1].is_null());
            assert_eq!(
                mixed_slots[3].as_str(),
                Some(format!("custom:{custom_id}").as_str())
            );

            // Remove from tab leaves blank gap without deleting preset
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"remove_brush_from_shelf_tab","tab":"{new_tab_id}","slot":0}}"#
                )
            ));
            let s12 = read_snapshot(handle);
            assert!(s12["brush_shelf_slots"][&new_tab_id][0].is_null());
            assert_eq!(s12["custom_presets"].as_array().unwrap().len(), 1);

            // Delete tab and reset all tabs back to defaults
            assert!(run_cmd(
                handle,
                &format!(r#"{{"type":"delete_brush_shelf_tab","tab":"{new_tab_id}"}}"#)
            ));
            assert_eq!(
                read_snapshot(handle)["brush_shelf_tabs"]
                    .as_array()
                    .unwrap()
                    .len(),
                6
            );
            assert!(run_cmd(
                handle,
                r#"{"type":"rename_brush_shelf_tab","tab":"classic","name":"基本"}"#
            ));
            assert_eq!(
                read_snapshot(handle)["brush_shelf_tabs"][0]["name"].as_str(),
                Some("基本")
            );
            assert!(run_cmd(handle, r#"{"type":"reset_all_brush_shelf_tabs"}"#));
            let s13 = read_snapshot(handle);
            assert_eq!(s13["brush_shelf_tabs"].as_array().unwrap().len(), 6);
            assert_eq!(s13["custom_presets"].as_array().unwrap().len(), 1);

            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_cloud_snapshot_export_and_open_round_trip() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _env = IsolatedAppDataDirGuard::enter("cloud_snapshot");
        let tmp_dir = std::env::temp_dir().join(format!("saier_ffi_cloud_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        std::fs::create_dir_all(&tmp_dir).unwrap();

        let run_cmd = |handle: *mut SaierStudioHandle, json: &str| -> bool {
            let cstr = std::ffi::CString::new(json).unwrap();
            unsafe { saier_studio_dispatch_command_json(handle, cstr.as_ptr()) }
        };
        let read_snapshot = |handle: *mut SaierStudioHandle| -> serde_json::Value {
            unsafe {
                let ptr = saier_studio_copy_state_json(handle);
                let val = serde_json::from_str(CStr::from_ptr(ptr).to_str().unwrap()).unwrap();
                saier_studio_free_string(ptr);
                val
            }
        };

        unsafe {
            let handle = saier_studio_create();
            assert!(run_cmd(
                handle,
                r#"{"type":"new_canvas","width":320,"height":240}"#
            ));
            assert!(run_cmd(handle, r#"{"type":"add_raster_layer"}"#));

            let req = CString::new(r#"{"include_timelapse":false}"#).unwrap();
            let export_ptr = saier_studio_export_cloud_snapshot_json(handle, req.as_ptr());
            assert!(!export_ptr.is_null());
            let export_val: serde_json::Value =
                serde_json::from_str(CStr::from_ptr(export_ptr).to_str().unwrap()).unwrap();
            saier_studio_free_string(export_ptr);

            assert_eq!(export_val["ok"], true);
            assert_eq!(export_val["canvas_width"], 320);
            assert_eq!(export_val["canvas_height"], 240);
            assert_eq!(export_val["included_timelapse"], false);
            let staging_path = export_val["staging_path"].as_str().unwrap().to_owned();
            let staging_dir = export_val["staging_dir"].as_str().unwrap().to_owned();
            assert!(std::path::Path::new(&staging_path).is_file());

            // Corrupt file fails without adding a tab.
            let bad_path = tmp_dir.join("invalid.saier");
            std::fs::write(&bad_path, b"bad").unwrap();
            assert!(!run_cmd(
                handle,
                &format!(
                    r#"{{"type":"open_cloud_project_snapshot","path":{},"title":"Invalid","open_in_new_tab":true}}"#,
                    serde_json::to_string(&bad_path.to_string_lossy().into_owned()).unwrap()
                )
            ));
            assert_eq!(read_snapshot(handle)["tabs"].as_array().unwrap().len(), 1);

            // Valid file opens in a second tab with no local path.
            assert!(run_cmd(
                handle,
                &format!(
                    r#"{{"type":"open_cloud_project_snapshot","path":{},"title":"Cloud Study.saier","open_in_new_tab":true}}"#,
                    serde_json::to_string(&staging_path).unwrap()
                )
            ));
            let after = read_snapshot(handle);
            assert_eq!(after["tabs"].as_array().unwrap().len(), 2);
            assert!(after["current_project_path"].is_null());
            assert_eq!(after["tabs"][1]["title"], "Cloud Study");

            let _ = std::fs::remove_dir_all(&staging_dir);
            run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#);
            saier_studio_destroy(handle);
        }
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn ffi_snapshot_exposes_memory_stats_and_tracks_stroke_tiles() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("memory_stats");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");

        let handle = saier_studio_create();
        assert!(!handle.is_null());

        unsafe {
            unsafe fn run_cmd(h: *mut SaierStudioHandle, json: &str) -> bool {
                let c = CString::new(json).unwrap();
                unsafe { saier_studio_dispatch_command_json(h, c.as_ptr()) }
            }
            unsafe fn read_snapshot(h: *const SaierStudioHandle) -> serde_json::Value {
                let ptr = unsafe { saier_studio_copy_state_json(h) };
                assert!(!ptr.is_null());
                let s = unsafe { CStr::from_ptr(ptr) }.to_str().unwrap().to_owned();
                unsafe { saier_studio_free_string(ptr) };
                serde_json::from_str(&s).unwrap()
            }

            let before = read_snapshot(handle);
            let m0 = before["memory_stats"]
                .as_object()
                .expect("snapshot must include memory_stats object");
            for key in [
                "active_canvas_cpu_bytes",
                "active_canvas_compressed_bytes",
                "active_canvas_disk_bytes",
                "active_canvas_tiles",
                "all_canvases_cpu_bytes",
                "all_canvases_compressed_bytes",
                "all_canvases_disk_bytes",
                "all_canvases_tiles",
            ] {
                assert!(m0.contains_key(key), "missing memory_stats.{key}");
            }
            let cpu_before = m0["active_canvas_cpu_bytes"].as_u64().unwrap();
            let all_cpu_before = m0["all_canvases_cpu_bytes"].as_u64().unwrap();

            saier_studio_pointer_begin(handle, 400.0, 250.0, 0.8, 10.0);
            saier_studio_pointer_move(handle, 480.0, 320.0, 0.8, 26.0);
            saier_studio_pointer_end(handle);

            let after = read_snapshot(handle);
            let m1 = after["memory_stats"].as_object().unwrap();
            let cpu_after = m1["active_canvas_cpu_bytes"].as_u64().unwrap();
            let all_cpu_after = m1["all_canvases_cpu_bytes"].as_u64().unwrap();
            let tiles_after = m1["active_canvas_tiles"].as_u64().unwrap();
            assert!(
                cpu_after > 0 && cpu_after >= cpu_before,
                "expected active_canvas_cpu_bytes > 0 after stroke, got before={cpu_before} after={cpu_after}"
            );
            assert!(
                all_cpu_after >= cpu_after && all_cpu_after >= all_cpu_before,
                "expected all_canvases_cpu_bytes >= active_canvas_cpu_bytes, got {all_cpu_after} vs {cpu_after}"
            );
            assert!(
                tiles_after > 0,
                "expected active_canvas_tiles > 0 after stroke"
            );

            assert!(run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#));
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn presented_frames_starts_at_zero_and_handles_null() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("presented_frames");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        unsafe {
            assert_eq!(saier_studio_get_presented_frames(std::ptr::null()), 0);
            let handle = saier_studio_create();
            assert!(!handle.is_null());
            assert_eq!(saier_studio_get_presented_frames(handle), 0);
            assert!(!saier_studio_render_frame(handle));
            assert_eq!(saier_studio_get_presented_frames(handle), 0);
            let discard = CString::new(r#"{"type":"discard_owned_autosaves"}"#).unwrap();
            assert!(saier_studio_dispatch_command_json(handle, discard.as_ptr()));
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn brush_marketplace_curated_preview_try_and_install_work_over_ffi() {
        let _env_guard = FFI_ENV_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let _data_guard = IsolatedAppDataDirGuard::enter("brush_marketplace_ffi");
        std::env::set_var("SAIER_DISABLE_PREFS", "1");
        unsafe {
            let ptr = saier_studio_brush_marketplace_curated_json();
            assert!(!ptr.is_null());
            let json = CStr::from_ptr(ptr).to_str().unwrap().to_owned();
            saier_studio_free_string(ptr);

            let parsed: serde_json::Value = serde_json::from_str(&json).unwrap();
            let entries = parsed["entries"].as_array().unwrap();
            assert_eq!(entries.len(), 10);
            let pkg_json = entries[0]["packageJson"].as_str().unwrap();
            let pkg_c = CString::new(pkg_json).unwrap();

            let mut buf = vec![0u8; 160 * 48 * 4];
            assert!(saier_studio_render_brush_package_preview_rgba(
                pkg_c.as_ptr(),
                160,
                48,
                true,
                buf.as_mut_ptr(),
                buf.len(),
            ));
            assert!(buf.as_chunks::<4>().0.iter().any(|px| px[3] > 0));

            let run_cmd = |handle: *mut SaierStudioHandle, raw: &str| {
                let c = CString::new(raw).unwrap();
                saier_studio_dispatch_command_json(handle, c.as_ptr())
            };
            let read_snapshot = |handle: *mut SaierStudioHandle| -> serde_json::Value {
                let sp = saier_studio_copy_state_json(handle);
                assert!(!sp.is_null());
                let s = CStr::from_ptr(sp).to_str().unwrap().to_owned();
                saier_studio_free_string(sp);
                serde_json::from_str(&s).unwrap()
            };

            let handle = saier_studio_create();
            assert!(!handle.is_null());
            let before = read_snapshot(handle);
            let before_count = before["custom_presets"].as_array().unwrap().len();

            let try_cmd = serde_json::json!({
                "type": "try_brush_package_json",
                "json": pkg_json,
            });
            assert!(run_cmd(handle, &try_cmd.to_string()));
            let after_try = read_snapshot(handle);
            assert_eq!(
                after_try["custom_presets"].as_array().unwrap().len(),
                before_count,
                "trying a brush must not mutate saved custom_presets"
            );

            let install_cmd = serde_json::json!({
                "type": "import_brush_package_json",
                "json": pkg_json,
            });
            assert!(run_cmd(handle, &install_cmd.to_string()));
            let after_install = read_snapshot(handle);
            assert_eq!(
                after_install["custom_presets"].as_array().unwrap().len(),
                before_count + 1,
                "installing a brush must add it to custom_presets"
            );

            assert!(run_cmd(handle, r#"{"type":"discard_owned_autosaves"}"#));
            saier_studio_destroy(handle);
        }
    }

    #[test]
    fn ffi_headers_are_in_sync_and_cover_all_exports() {
        use std::collections::BTreeSet;
        use std::path::Path;

        let manifest_dir = Path::new(env!("CARGO_MANIFEST_DIR"));
        let crate_header_path = manifest_dir.join("include/saier_studio_ffi.h");
        let mac_header_path = manifest_dir
            .join("../../apps/macos/Sources/CSaierStudioFFI/include/saier_studio_ffi.h");
        let crate_header =
            std::fs::read_to_string(&crate_header_path).expect("read crate saier_studio_ffi.h");
        let mac_header =
            std::fs::read_to_string(&mac_header_path).expect("read macOS saier_studio_ffi.h");
        assert_eq!(
            crate_header, mac_header,
            "crates/saier-studio-ffi/include/saier_studio_ffi.h and apps/macos/Sources/CSaierStudioFFI/include/saier_studio_ffi.h must be byte-for-byte identical"
        );

        let lib_src =
            std::fs::read_to_string(manifest_dir.join("src/lib.rs")).expect("read src/lib.rs");
        let prod_src = lib_src.split("\n#[cfg(test)]\n").next().unwrap_or(&lib_src);

        let mut rust_exports = BTreeSet::new();
        for line in prod_src.lines() {
            let trimmed = line.trim();
            if let Some(rest) = trimmed.strip_prefix("pub unsafe extern \"C\" fn ") {
                if let Some(name) = rest.split('(').next() {
                    let name = name.trim();
                    if name.starts_with("saier_studio_") {
                        rust_exports.insert(name.to_owned());
                    }
                }
            } else if let Some(rest) = trimmed.strip_prefix("pub extern \"C\" fn ") {
                if let Some(name) = rest.split('(').next() {
                    let name = name.trim();
                    if name.starts_with("saier_studio_") {
                        rust_exports.insert(name.to_owned());
                    }
                }
            }
        }

        // Strip C block comments before scanning declarations to avoid matching doc mentions.
        let mut clean_header = String::with_capacity(crate_header.len());
        let mut chars = crate_header.chars().peekable();
        while let Some(c) = chars.next() {
            if c == '/' && chars.peek() == Some(&'*') {
                chars.next();
                while let Some(inner) = chars.next() {
                    if inner == '*' && chars.peek() == Some(&'/') {
                        chars.next();
                        break;
                    }
                }
                clean_header.push(' ');
            } else {
                clean_header.push(c);
            }
        }

        let mut header_decls = BTreeSet::new();
        let needle = "saier_studio_";
        let mut search = clean_header.as_str();
        while let Some(pos) = search.find(needle) {
            let rest = &search[pos..];
            let end = rest
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(rest.len());
            let name = &rest[..end];
            if rest[end..].trim_start().starts_with('(') {
                header_decls.insert(name.to_owned());
            }
            search = &rest[end..];
        }

        assert_eq!(
            rust_exports, header_decls,
            "Rust extern \"C\" exports and saier_studio_ffi.h declarations differ.\nOnly in Rust: {:?}\nOnly in header: {:?}",
            rust_exports.difference(&header_decls).collect::<Vec<_>>(),
            header_decls.difference(&rust_exports).collect::<Vec<_>>(),
        );
    }
}
