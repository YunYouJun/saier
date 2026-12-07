use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::Pos2;
use sdl3::event::{Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod};
use sdl3::mouse::MouseButton;
use sdl3::pen::PenAxis;

use saier_gpu::{GpuConfig, GpuEngine, SwapchainLatencyMode};

use crate::ui_egui::{install_system_fonts, render_ui, sync_ui_textures, UiRuntimeState};
use crate::ui_icons::decode_yunhui_dock_icon_rgba;
use saier_studio::controller::{ActivePopover, StudioAction, StudioController, CANVAS_H, CANVAS_W};
use saier_studio::frame_pacing::{
    DesktopFramePacer, SurfaceAcquireStatus, SurfaceFailureDirective,
};
use saier_studio::i18n::Locale;
use saier_studio::keymap::{KeyChord, KeyCodeName, KeyCommand};
use saier_studio::APP_IDENTIFIER;

struct DesktopInputState {
    space_held: bool,
    alt_held: bool,
    shift_held: bool,
    ctrl_held: bool,
    gui_held: bool,
    panning: bool,
    rotating: bool,
    eyedropper_active: bool,
    resizing_brush: bool,
    scrub_zooming: bool,
    gesture_anchor: [f32; 2],
    gesture_start_value: f32,
    last_pan_pos: [f32; 2],
    pen_tilt_x: f32,
    pen_tilt_y: f32,
    running: bool,
    raw_egui_events: Vec<egui::Event>,
}

impl Default for DesktopInputState {
    fn default() -> Self {
        Self {
            space_held: false,
            alt_held: false,
            shift_held: false,
            ctrl_held: false,
            gui_held: false,
            panning: false,
            rotating: false,
            eyedropper_active: false,
            resizing_brush: false,
            scrub_zooming: false,
            gesture_anchor: [0.0, 0.0],
            gesture_start_value: 6.0,
            last_pan_pos: [0.0, 0.0],
            pen_tilt_x: 0.0,
            pen_tilt_y: 0.0,
            running: true,
            raw_egui_events: Vec::new(),
        }
    }
}

fn current_egui_modifiers(alt: bool, shift: bool, ctrl: bool, gui: bool) -> egui::Modifiers {
    egui::Modifiers {
        alt,
        ctrl,
        shift,
        mac_cmd: gui,
        command: if cfg!(target_os = "macos") { gui } else { ctrl },
    }
}

fn handle_sdl_event(
    event: Event,
    window: &sdl3::video::Window,
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    pacer: &mut DesktopFramePacer,
    input: &mut DesktopInputState,
) {
    let (win_pts_w, win_pts_h) = window.size();
    let vw = win_pts_w.max(1) as f32;
    let vh = win_pts_h.max(1) as f32;

    match event {
        Event::Quit { .. }
        | Event::Window {
            win_event: WindowEvent::CloseRequested,
            ..
        } => {
            ctrl.apply_action(StudioAction::RequestQuit, vw, vh);
            if ctrl.should_quit() {
                input.running = false;
            }
            pacer.request_redraw();
        }
        Event::Window {
            win_event: WindowEvent::Minimized,
            ..
        } => {
            pacer.on_minimized();
        }
        Event::Window {
            win_event: WindowEvent::Hidden | WindowEvent::Occluded,
            ..
        } => {
            pacer.on_occluded();
        }
        Event::Window {
            win_event:
                WindowEvent::Shown
                | WindowEvent::Exposed
                | WindowEvent::Restored
                | WindowEvent::Maximized,
            ..
        } => {
            pacer.on_visible();
        }
        Event::Window {
            win_event: WindowEvent::Resized(_, _) | WindowEvent::PixelSizeChanged(_, _),
            ..
        } => {
            pacer.mark_surface_needs_reconfigure();
        }
        Event::Window {
            win_event: WindowEvent::FocusLost,
            ..
        } => {
            input.space_held = false;
            input.alt_held = false;
            input.shift_held = false;
            input.ctrl_held = false;
            input.gui_held = false;
            input.panning = false;
            input.rotating = false;
            input.eyedropper_active = false;
            input.resizing_brush = false;
            input.scrub_zooming = false;
            ctrl.set_shift_held(false);
            ctrl.set_alt_held(false);
            ctrl.set_brush_resize_preview(None);
            ctrl.set_eyedropper_loupe(None);
            ctrl.end_pointer();
            input
                .raw_egui_events
                .push(egui::Event::WindowFocused(false));
        }
        Event::Window {
            win_event: WindowEvent::FocusGained,
            ..
        } => {
            input.raw_egui_events.push(egui::Event::WindowFocused(true));
        }
        Event::Window {
            win_event: WindowEvent::MouseLeave,
            ..
        } => {
            ctrl.set_cursor_pos(None);
            input.raw_egui_events.push(egui::Event::PointerGone);
        }
        Event::KeyDown {
            keycode: Some(kc),
            keymod,
            repeat,
            ..
        } => {
            if kc == Keycode::Space {
                input.space_held = true;
            }
            input.alt_held = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD)
                || matches!(kc, Keycode::LAlt | Keycode::RAlt);
            input.shift_held = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD)
                || matches!(kc, Keycode::LShift | Keycode::RShift);
            input.ctrl_held = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD)
                || matches!(kc, Keycode::LCtrl | Keycode::RCtrl);
            input.gui_held = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD)
                || matches!(kc, Keycode::LGui | Keycode::RGui);
            ctrl.set_shift_held(input.shift_held);
            ctrl.set_alt_held(input.alt_held);

            let modifiers = current_egui_modifiers(
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            if let Some(egui_key) = sdl_keycode_to_egui_key(kc) {
                input.raw_egui_events.push(egui::Event::Key {
                    key: egui_key,
                    physical_key: None,
                    pressed: true,
                    repeat,
                    modifiers,
                });
            }

            let cmd_or_ctrl =
                keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LGUIMOD | Mod::RGUIMOD);
            let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
            let alt = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD);

            if !egui_ctx.egui_wants_keyboard_input() {
                if let Some(code) = sdl_keycode_to_name(kc) {
                    let chord = KeyChord {
                        code,
                        cmd_or_ctrl,
                        shift,
                        alt,
                    };
                    if let Some(cmd) = ctrl.keymap().resolve(chord) {
                        let allow_repeat = matches!(
                            cmd,
                            KeyCommand::BrushSizeDown
                                | KeyCommand::BrushSizeUp
                                | KeyCommand::Undo
                                | KeyCommand::Redo
                        );
                        if !repeat || allow_repeat {
                            ctrl.apply_action(StudioAction::ExecuteKeyCommand(cmd), vw, vh);
                        }
                    }
                }
            }
        }
        Event::KeyUp {
            keycode: Some(kc),
            keymod,
            ..
        } => {
            if kc == Keycode::Space {
                input.space_held = false;
                input.panning = false;
                input.rotating = false;
            }
            input.alt_held = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD)
                && !matches!(kc, Keycode::LAlt | Keycode::RAlt);
            if !input.alt_held {
                input.rotating = false;
            }
            input.shift_held = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD)
                && !matches!(kc, Keycode::LShift | Keycode::RShift);
            input.ctrl_held = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD)
                && !matches!(kc, Keycode::LCtrl | Keycode::RCtrl);
            input.gui_held = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD)
                && !matches!(kc, Keycode::LGui | Keycode::RGui);
            ctrl.set_shift_held(input.shift_held);
            ctrl.set_alt_held(input.alt_held);

            let modifiers = current_egui_modifiers(
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            if let Some(egui_key) = sdl_keycode_to_egui_key(kc) {
                input.raw_egui_events.push(egui::Event::Key {
                    key: egui_key,
                    physical_key: None,
                    pressed: false,
                    repeat: false,
                    modifiers,
                });
            }
        }
        Event::TextInput { text, .. } => {
            if !text.is_empty() {
                input.raw_egui_events.push(egui::Event::Text(text));
            }
        }
        Event::PenAxis {
            axis: PenAxis::Pressure,
            value,
            ..
        } => {
            ctrl.set_pen_pressure(value);
        }
        Event::PenAxis {
            axis: PenAxis::XTilt,
            value,
            ..
        } => {
            input.pen_tilt_x = value;
            ctrl.set_pen_tilt(input.pen_tilt_x, input.pen_tilt_y);
        }
        Event::PenAxis {
            axis: PenAxis::YTilt,
            value,
            ..
        } => {
            input.pen_tilt_y = value;
            ctrl.set_pen_tilt(input.pen_tilt_x, input.pen_tilt_y);
        }
        Event::PenDown {
            timestamp, x, y, ..
        } => {
            ctrl.set_cursor_pos(Some([x, y]));
            if !egui_ctx.egui_wants_pointer_input() && !egui_ctx.is_pointer_over_egui() {
                ctrl.begin_pointer(x, y, ctrl.pen_pressure(), (timestamp as f64) / 1_000_000.0);
            }
        }
        Event::PenMotion {
            timestamp, x, y, ..
        } => {
            ctrl.set_cursor_pos(Some([x, y]));
            if ctrl.is_drawing() {
                ctrl.move_pointer(x, y, ctrl.pen_pressure(), (timestamp as f64) / 1_000_000.0);
            }
        }
        Event::PenUp { .. } => {
            ctrl.end_pointer();
        }
        Event::MouseMotion {
            timestamp, x, y, ..
        } => {
            ctrl.set_cursor_pos(Some([x, y]));
            input
                .raw_egui_events
                .push(egui::Event::PointerMoved(Pos2::new(x, y)));
            if input.resizing_brush {
                let new_radius = (input.gesture_start_value + (x - input.gesture_anchor[0]) * 0.35)
                    .clamp(1.0, 120.0);
                ctrl.apply_action(StudioAction::SetRadius(new_radius), vw, vh);
                ctrl.set_brush_resize_preview(Some((input.gesture_anchor, new_radius)));
            } else if input.scrub_zooming {
                let dx = x - input.last_pan_pos[0];
                input.last_pan_pos = [x, y];
                let factor = (1.0 + dx * 0.008).clamp(0.85, 1.18);
                ctrl.zoom_at(input.gesture_anchor[0], input.gesture_anchor[1], factor);
            } else if input.eyedropper_active {
                ctrl.apply_action(StudioAction::PickColorAtScreen(x, y), vw, vh);
            } else if input.rotating {
                let dx = x - input.last_pan_pos[0];
                input.last_pan_pos = [x, y];
                ctrl.apply_action(StudioAction::RotateBy(dx * 0.006), vw, vh);
            } else if input.panning {
                ctrl.pan_by(x - input.last_pan_pos[0], y - input.last_pan_pos[1]);
                input.last_pan_pos = [x, y];
            } else if ctrl.is_drawing() {
                ctrl.move_pointer(x, y, ctrl.pen_pressure(), (timestamp as f64) / 1_000_000.0);
            }
        }
        Event::MouseButtonDown {
            timestamp,
            mouse_btn,
            x,
            y,
            ..
        } => {
            let btn = match mouse_btn {
                MouseButton::Left => Some(egui::PointerButton::Primary),
                MouseButton::Right => Some(egui::PointerButton::Secondary),
                MouseButton::Middle => Some(egui::PointerButton::Middle),
                _ => None,
            };
            let modifiers = current_egui_modifiers(
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            if let Some(b) = btn {
                input.raw_egui_events.push(egui::Event::PointerButton {
                    pos: Pos2::new(x, y),
                    button: b,
                    pressed: true,
                    modifiers,
                });
            }
            if !egui_ctx.egui_wants_pointer_input() && !egui_ctx.is_pointer_over_egui() {
                if ctrl.active_popover() != ActivePopover::None {
                    ctrl.apply_action(StudioAction::ClosePopovers, vw, vh);
                } else if (input.ctrl_held || input.gui_held)
                    && input.alt_held
                    && mouse_btn == MouseButton::Left
                {
                    let start_radius = ctrl.view_model().brush_radius;
                    input.resizing_brush = true;
                    input.gesture_anchor = [x, y];
                    input.gesture_start_value = start_radius;
                    ctrl.set_brush_resize_preview(Some(([x, y], start_radius)));
                } else if (input.ctrl_held || input.gui_held)
                    && input.space_held
                    && mouse_btn == MouseButton::Left
                {
                    input.scrub_zooming = true;
                    input.gesture_anchor = [x, y];
                    input.last_pan_pos = [x, y];
                } else if input.alt_held && input.space_held {
                    input.rotating = true;
                    input.last_pan_pos = [x, y];
                } else if input.space_held || mouse_btn == MouseButton::Middle {
                    input.panning = true;
                    input.last_pan_pos = [x, y];
                } else if mouse_btn == MouseButton::Right
                    || (input.alt_held && mouse_btn == MouseButton::Left)
                {
                    input.eyedropper_active = true;
                    ctrl.apply_action(StudioAction::PickColorAtScreen(x, y), vw, vh);
                } else if mouse_btn == MouseButton::Left {
                    let ts = (timestamp as f64) / 1_000_000.0;
                    if input.shift_held {
                        ctrl.draw_straight_line_to(x, y, 0.9, ts);
                    } else {
                        ctrl.begin_pointer(x, y, 0.85, ts);
                    }
                }
            }
        }
        Event::MouseButtonUp {
            mouse_btn, x, y, ..
        } => {
            let btn = match mouse_btn {
                MouseButton::Left => Some(egui::PointerButton::Primary),
                MouseButton::Right => Some(egui::PointerButton::Secondary),
                MouseButton::Middle => Some(egui::PointerButton::Middle),
                _ => None,
            };
            let modifiers = current_egui_modifiers(
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            if let Some(b) = btn {
                input.raw_egui_events.push(egui::Event::PointerButton {
                    pos: Pos2::new(x, y),
                    button: b,
                    pressed: false,
                    modifiers,
                });
            }
            if input.resizing_brush && mouse_btn == MouseButton::Left {
                input.resizing_brush = false;
                ctrl.set_brush_resize_preview(None);
            }
            if input.scrub_zooming && mouse_btn == MouseButton::Left {
                input.scrub_zooming = false;
            }
            if input.eyedropper_active
                && matches!(mouse_btn, MouseButton::Left | MouseButton::Right)
            {
                input.eyedropper_active = false;
                ctrl.set_eyedropper_loupe(None);
            }
            if mouse_btn == MouseButton::Middle || input.panning {
                input.panning = false;
            }
            if input.rotating {
                input.rotating = false;
            }
            if mouse_btn == MouseButton::Left {
                ctrl.end_pointer();
            }
        }
        Event::MouseWheel {
            x,
            y,
            mouse_x,
            mouse_y,
            ..
        } => {
            if egui_ctx.is_pointer_over_egui() || egui_ctx.egui_wants_pointer_input() {
                input.raw_egui_events.push(egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Line,
                    delta: egui::vec2(x, y),
                    phase: egui::TouchPhase::Move,
                    source: egui::MouseWheelSource::Unknown,
                    modifiers: current_egui_modifiers(
                        input.alt_held,
                        input.shift_held,
                        input.ctrl_held,
                        input.gui_held,
                    ),
                });
            } else if input.shift_held && (x.abs() > 0.0 || y.abs() > 0.0) {
                ctrl.pan_by(-(x + y) * 24.0, 0.0);
            } else if y.abs() > 0.0 {
                let factor = 1.12_f32.powf(y.clamp(-4.0, 4.0));
                ctrl.zoom_at(mouse_x, mouse_y, factor);
            }
        }
        Event::DropFile { filename, .. } => {
            ctrl.apply_action(StudioAction::DropFile(PathBuf::from(filename)), vw, vh);
            pacer.request_redraw();
        }
        _ => {}
    }
}

pub fn run() -> Result<(), Box<dyn std::error::Error>> {
    let running_in_bundle = std::env::current_exe()
        .ok()
        .is_some_and(|p| saier_studio::is_macos_app_bundle_exe(&p));
    if cfg!(target_os = "macos")
        && running_in_bundle
        && std::env::current_dir().is_ok_and(|d| d == std::path::Path::new("/"))
    {
        if let Some(home) = std::env::var_os("HOME").map(std::path::PathBuf::from) {
            let docs = home.join("Documents").join("Saier");
            if std::fs::create_dir_all(&docs).is_ok() {
                let _ = std::env::set_current_dir(&docs);
            } else {
                let _ = std::env::set_current_dir(&home);
            }
        }
    }

    let init_locale = Locale::detect_system();
    let _ = sdl3::set_app_metadata(
        Some(init_locale.app_name()),
        Some(env!("CARGO_PKG_VERSION")),
        Some(APP_IDENTIFIER),
    );
    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let mut window = video
        .window(init_locale.app_name(), 1440, 900)
        .resizable()
        .high_pixel_density()
        .build()?;

    if !(cfg!(target_os = "macos") && running_in_bundle) {
        if let Some((iw, ih, mut rgba)) = decode_yunhui_dock_icon_rgba() {
            if let Ok(surf) = sdl3::surface::Surface::from_data(
                &mut rgba,
                iw,
                ih,
                iw * 4,
                sdl3::pixels::PixelFormat::RGBA32,
            ) {
                let _ = window.set_icon(&surf);
            }
        }
    }

    let (init_w, init_h) = window.size_in_pixels();
    let (init_pts_w, init_pts_h) = window.size();
    let instance = wgpu::Instance::default();
    let surface = unsafe {
        instance.create_surface_unsafe(wgpu::SurfaceTargetUnsafe::from_display_and_window(
            &window, &window,
        )?)?
    };

    let gpu_cfg = GpuConfig {
        latency_mode: SwapchainLatencyMode::MailboxLowLatency,
        ..GpuConfig::default()
    };
    let (gpu, mut surface_config) =
        GpuEngine::new_for_surface(&instance, &surface, init_w, init_h, gpu_cfg)?;
    let gpu = Arc::new(gpu);
    let mut present = gpu.create_present_renderer(surface_config.format, CANVAS_W, CANVAS_H);

    let egui_ctx = egui::Context::default();
    install_system_fonts(&egui_ctx);

    let mut egui_renderer = egui_wgpu::Renderer::new(
        &gpu.device,
        surface_config.format,
        egui_wgpu::RendererOptions::default(),
    );

    let mut ctrl = StudioController::new_with_locale(init_locale);
    ctrl.set_gpu_engine(gpu.clone());
    ctrl.init_desktop_session();
    ctrl.start_bridge_default();
    let mut last_locale = ctrl.locale();
    ctrl.center_canvas(init_pts_w as f32, init_pts_h as f32);
    ctrl.refresh_layer_thumbnails();
    ctrl.refresh_navigator_thumbnail();
    ctrl.refresh_bridge_export_cache();

    let mut ui_state = UiRuntimeState::default();
    sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);

    let mut event_pump = sdl.event_pump()?;
    let mut input = DesktopInputState::default();
    let mut pacer = DesktopFramePacer::new();
    let mut last_replay_playing = false;
    let mut last_anim_playing = false;
    let mut prev_frame_was_continuous = false;
    let start_instant = Instant::now();
    let mut prev_frame_instant = start_instant;
    let mut last_thumb_refresh = start_instant;
    let mut last_autosave = start_instant;
    let mut bridge_poll_counter = 0u32;

    while input.running && !ctrl.should_quit() {
        let thumb_ready = ctrl.thumbnails_dirty
            && !ctrl.is_drawing()
            && last_thumb_refresh.elapsed() >= Duration::from_millis(120);
        let continuously_active = ctrl.is_drawing()
            || input.panning
            || input.rotating
            || input.eyedropper_active
            || input.resizing_brush
            || input.scrub_zooming
            || last_replay_playing
            || last_anim_playing
            || ctrl.has_pending_background_job()
            || ctrl.committed_dirty
            || ctrl.has_live_dirty()
            || thumb_ready
            || ctrl.overlay_dirty
            || ctrl.proposal_dirty;

        let mut had_events = false;
        let mut waited_for_idle = false;
        if let Some(mut wait) = pacer.event_wait_timeout(Instant::now(), continuously_active) {
            if ctrl.is_bridge_running() && !pacer.is_occluded() && !pacer.is_minimized() {
                wait = wait.min(Duration::from_millis(80));
            }
            waited_for_idle = true;
            if let Some(event) = event_pump.wait_event_timeout(wait) {
                had_events = true;
                handle_sdl_event(event, &window, &egui_ctx, &mut ctrl, &mut pacer, &mut input);
            }
        }
        for event in event_pump.poll_iter() {
            had_events = true;
            handle_sdl_event(event, &window, &egui_ctx, &mut ctrl, &mut pacer, &mut input);
        }
        bridge_poll_counter = bridge_poll_counter.wrapping_add(1);
        if (!ctrl.is_drawing() || bridge_poll_counter.is_multiple_of(16))
            && (ctrl.poll_bridge() || ctrl.poll_background_jobs())
        {
            had_events = true;
            pacer.request_redraw();
        }
        if !ctrl.is_drawing() && last_autosave.elapsed() >= Duration::from_secs(60) {
            ctrl.autosave_if_dirty();
            last_autosave = Instant::now();
        }
        if !input.running || ctrl.should_quit() {
            break;
        }

        let thumb_ready = ctrl.thumbnails_dirty
            && !ctrl.is_drawing()
            && last_thumb_refresh.elapsed() >= Duration::from_millis(120);
        let continuously_active = ctrl.is_drawing()
            || input.panning
            || input.rotating
            || input.eyedropper_active
            || input.resizing_brush
            || input.scrub_zooming
            || last_replay_playing
            || last_anim_playing
            || ctrl.has_pending_background_job()
            || ctrl.committed_dirty
            || ctrl.has_live_dirty()
            || thumb_ready
            || ctrl.overlay_dirty
            || ctrl.proposal_dirty;

        let (win_pts_w, win_pts_h) = window.size();
        let (pix_w, pix_h) = window.size_in_pixels();
        let vw = win_pts_w.max(1) as f32;
        let vh = win_pts_h.max(1) as f32;
        let scale_factor = if win_pts_w > 0 {
            (pix_w as f32) / vw
        } else {
            1.0
        };

        if window.is_minimized() || pix_w == 0 || pix_h == 0 {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            prev_frame_was_continuous = false;
            continue;
        }

        if !pacer.should_render(
            Instant::now(),
            had_events,
            continuously_active,
            (pix_w, pix_h),
        ) {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            prev_frame_was_continuous = false;
            continue;
        }

        if (pacer.take_surface_needs_reconfigure()
            || pix_w != surface_config.width
            || pix_h != surface_config.height)
            && pix_w > 0
            && pix_h > 0
        {
            surface_config.width = pix_w;
            surface_config.height = pix_h;
            surface.configure(&gpu.device, &surface_config);
        }

        let (cw, ch) = ctrl.canvas_size();
        if present.canvas_size() != (cw, ch) {
            present.resize_canvas(&gpu.device, &gpu.queue, cw, ch);
            ctrl.committed_dirty = true;
            ctrl.overlay_dirty = true;
        }

        // CRITICAL: Acquire the swapchain frame BEFORE any gpu.queue.write_* calls so
        // Occluded/Timeout/Lost skips never accumulate unsubmitted Metal staging buffers.
        let (surface_texture, suboptimal) = match surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) => (f, false),
            wgpu::CurrentSurfaceTexture::Suboptimal(f) => (f, true),
            other => {
                let status = match other {
                    wgpu::CurrentSurfaceTexture::Occluded => SurfaceAcquireStatus::Occluded,
                    wgpu::CurrentSurfaceTexture::Timeout => SurfaceAcquireStatus::Timeout,
                    wgpu::CurrentSurfaceTexture::Outdated => SurfaceAcquireStatus::Outdated,
                    wgpu::CurrentSurfaceTexture::Lost => SurfaceAcquireStatus::Lost,
                    wgpu::CurrentSurfaceTexture::Validation => SurfaceAcquireStatus::Validation,
                    wgpu::CurrentSurfaceTexture::Success(_)
                    | wgpu::CurrentSurfaceTexture::Suboptimal(_) => unreachable!(),
                };
                if matches!(
                    pacer.on_surface_failure(status, Instant::now()),
                    SurfaceFailureDirective::ReconfigureThenWait
                ) {
                    let (nw, nh) = window.size_in_pixels();
                    if nw > 0 && nh > 0 {
                        surface_config.width = nw;
                        surface_config.height = nh;
                        surface.configure(&gpu.device, &surface_config);
                    }
                }
                let _ = gpu.device.poll(wgpu::PollType::Poll);
                prev_frame_was_continuous = false;
                continue;
            }
        };
        let frame = present.begin_frame(surface_texture);

        let frame_start = Instant::now();
        let dt_ms = (frame_start - prev_frame_instant).as_secs_f64() * 1000.0;
        prev_frame_instant = frame_start;
        if prev_frame_was_continuous && !waited_for_idle && dt_ms < 250.0 {
            ctrl.telemetry.record_frame_ms(dt_ms);
        }
        let dt_secs = ((dt_ms / 1000.0) as f32).min(0.1);
        ctrl.tick_replay(dt_secs);
        if ctrl.tick_animation(dt_secs) {
            pacer.request_redraw();
        }

        let mut dirty_rects_uploaded: Vec<(u32, u32, u32, u32)> = Vec::new();
        let committed_flushed = ctrl.committed_dirty || ctrl.has_live_dirty();
        if ctrl.committed_dirty {
            if let Some(rgba) = ctrl.sync_committed_cache_full() {
                frame.upload_committed(&gpu.queue, rgba);
                dirty_rects_uploaded.push((0, 0, cw, ch));
            }
            ctrl.refresh_layer_thumbnails();
            ctrl.refresh_navigator_thumbnail();
            ctrl.refresh_bridge_export_cache_if_needed();
            sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
            ctrl.thumbnails_dirty = false;
            last_thumb_refresh = Instant::now();
        } else if ctrl.has_live_dirty() {
            for (rect, roi_rgba) in ctrl.flush_live_dirty_rects() {
                frame.upload_committed_subrect(
                    &gpu.queue,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &roi_rgba,
                );
                dirty_rects_uploaded.push((rect.x, rect.y, rect.width, rect.height));
            }
        }
        if ctrl.thumbnails_dirty
            && !ctrl.is_drawing()
            && last_thumb_refresh.elapsed() >= Duration::from_millis(120)
        {
            ctrl.refresh_active_layer_thumbnail();
            ctrl.refresh_navigator_thumbnail();
            ctrl.refresh_bridge_export_cache_if_needed();
            sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
            ctrl.thumbnails_dirty = false;
            last_thumb_refresh = Instant::now();
        } else if ctrl.ref3d_preview_revision() != ui_state.ref3d_preview_rev
            || ctrl.brush_icons_revision() != ui_state.brush_icons_rev
            || ctrl.reference_image_pixels().3 != ui_state.ref_img_rev
        {
            sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
        }
        if ctrl.overlay_dirty {
            frame.upload_overlay(&gpu.queue, ctrl.overlay_rgba());
            ctrl.overlay_dirty = false;
        }
        if ctrl.proposal_dirty {
            if let Some(rgba) = ctrl.composite_proposal_rgba() {
                frame.upload_proposal(&gpu.queue, &rgba);
            }
            ctrl.proposal_dirty = false;
        }

        let include_settings_lists = matches!(
            ctrl.active_popover(),
            ActivePopover::PluginsAndKeys | ActivePopover::Actions
        );
        let vm = ctrl.view_model_for_frame(include_settings_lists);
        if vm.locale != last_locale {
            last_locale = vm.locale;
            let _ = window.set_title(vm.locale.app_name());
        }
        let mut raw_input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(Pos2::ZERO, egui::vec2(vw, vh))),
            time: Some(start_instant.elapsed().as_secs_f64()),
            events: std::mem::take(&mut input.raw_egui_events),
            ..Default::default()
        };
        raw_input
            .viewports
            .entry(egui::ViewportId::ROOT)
            .or_default()
            .native_pixels_per_point = Some(scale_factor);

        let mut pending_actions = Vec::new();
        let mut full_output = egui_ctx.run_ui(raw_input, |ui| {
            pending_actions = render_ui(ui, &vm, &mut ui_state);
        });
        let had_pending_actions = !pending_actions.is_empty();
        for act in pending_actions {
            ctrl.apply_action(act, vw, vh);
        }
        if ctrl.should_quit() {
            input.running = false;
        }

        frame.update_uniforms(&gpu.queue, &ctrl.present_uniforms(vw, vh));

        let view = frame.create_view();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-studio-frame"),
            });

        frame.render(&mut encoder, &view);

        let ppp = full_output.pixels_per_point;
        let paint_jobs = egui_ctx.tessellate(full_output.shapes, ppp);
        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [surface_config.width, surface_config.height],
            pixels_per_point: ppp,
        };
        for (id, deltas) in &full_output.textures_delta.set {
            for delta in deltas {
                egui_renderer.update_texture(&gpu.device, &gpu.queue, *id, delta);
            }
        }
        let user_cmds = egui_renderer.update_buffers(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &paint_jobs,
            &screen_desc,
        );

        {
            let pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("saier-egui-pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            let mut pass_static = pass.forget_lifetime();
            egui_renderer.render(&mut pass_static, &paint_jobs, &screen_desc);
        }

        let mut cmd_bufs = user_cmds;
        cmd_bufs.push(encoder.finish());
        gpu.queue.submit(cmd_bufs);

        for id in &full_output.textures_delta.free {
            egui_renderer.free_texture(id);
        }
        full_output.textures_delta.clear();

        frame.present(&gpu.queue);
        if !dirty_rects_uploaded.is_empty() {
            present.record_dirty_tiles(&dirty_rects_uploaded);
        }
        pacer.on_surface_acquired(suboptimal);
        let _ = gpu.device.poll(wgpu::PollType::Poll);

        if had_pending_actions
            || ctrl.committed_dirty
            || ctrl.has_live_dirty()
            || ctrl.overlay_dirty
            || ctrl.proposal_dirty
        {
            pacer.request_redraw();
        }
        let egui_repaint_delay = full_output
            .viewport_output
            .get(&egui::ViewportId::ROOT)
            .map_or(Duration::MAX, |v| v.repaint_delay);
        last_replay_playing = vm.replay_mode && vm.replay_playing;
        last_anim_playing = vm.animation.enabled && vm.animation.playing;
        prev_frame_was_continuous = continuously_active || egui_repaint_delay.is_zero();
        pacer.on_frame_presented(
            Instant::now(),
            egui_repaint_delay,
            vm.has_selection,
            committed_flushed || ctrl.thumbnails_dirty,
        );
    }

    Ok(())
}

const fn sdl_keycode_to_name(kc: Keycode) -> Option<KeyCodeName> {
    match kc {
        Keycode::A => Some(KeyCodeName::A),
        Keycode::B => Some(KeyCodeName::B),
        Keycode::C => Some(KeyCodeName::C),
        Keycode::D => Some(KeyCodeName::D),
        Keycode::E => Some(KeyCodeName::E),
        Keycode::F => Some(KeyCodeName::F),
        Keycode::G => Some(KeyCodeName::G),
        Keycode::H => Some(KeyCodeName::H),
        Keycode::I => Some(KeyCodeName::I),
        Keycode::J => Some(KeyCodeName::J),
        Keycode::K => Some(KeyCodeName::K),
        Keycode::L => Some(KeyCodeName::L),
        Keycode::M => Some(KeyCodeName::M),
        Keycode::N => Some(KeyCodeName::N),
        Keycode::O => Some(KeyCodeName::O),
        Keycode::P => Some(KeyCodeName::P),
        Keycode::Q => Some(KeyCodeName::Q),
        Keycode::R => Some(KeyCodeName::R),
        Keycode::S => Some(KeyCodeName::S),
        Keycode::T => Some(KeyCodeName::T),
        Keycode::U => Some(KeyCodeName::U),
        Keycode::V => Some(KeyCodeName::V),
        Keycode::W => Some(KeyCodeName::W),
        Keycode::X => Some(KeyCodeName::X),
        Keycode::Y => Some(KeyCodeName::Y),
        Keycode::Z => Some(KeyCodeName::Z),
        Keycode::_0 => Some(KeyCodeName::Num0),
        Keycode::_1 => Some(KeyCodeName::Num1),
        Keycode::_2 => Some(KeyCodeName::Num2),
        Keycode::_3 => Some(KeyCodeName::Num3),
        Keycode::_4 => Some(KeyCodeName::Num4),
        Keycode::_5 => Some(KeyCodeName::Num5),
        Keycode::_6 => Some(KeyCodeName::Num6),
        Keycode::_7 => Some(KeyCodeName::Num7),
        Keycode::_8 => Some(KeyCodeName::Num8),
        Keycode::_9 => Some(KeyCodeName::Num9),
        Keycode::F5 => Some(KeyCodeName::F5),
        Keycode::F6 => Some(KeyCodeName::F6),
        Keycode::LeftBracket => Some(KeyCodeName::LeftBracket),
        Keycode::RightBracket => Some(KeyCodeName::RightBracket),
        Keycode::Tab => Some(KeyCodeName::Tab),
        Keycode::Return => Some(KeyCodeName::Enter),
        Keycode::Escape => Some(KeyCodeName::Escape),
        Keycode::Backspace => Some(KeyCodeName::Backspace),
        Keycode::Delete => Some(KeyCodeName::Delete),
        _ => None,
    }
}

const fn sdl_keycode_to_egui_key(kc: Keycode) -> Option<egui::Key> {
    match kc {
        Keycode::Down => Some(egui::Key::ArrowDown),
        Keycode::Left => Some(egui::Key::ArrowLeft),
        Keycode::Right => Some(egui::Key::ArrowRight),
        Keycode::Up => Some(egui::Key::ArrowUp),
        Keycode::Escape => Some(egui::Key::Escape),
        Keycode::Tab => Some(egui::Key::Tab),
        Keycode::Backspace => Some(egui::Key::Backspace),
        Keycode::Return => Some(egui::Key::Enter),
        Keycode::Space => Some(egui::Key::Space),
        Keycode::Delete => Some(egui::Key::Delete),
        Keycode::Home => Some(egui::Key::Home),
        Keycode::End => Some(egui::Key::End),
        Keycode::PageUp => Some(egui::Key::PageUp),
        Keycode::PageDown => Some(egui::Key::PageDown),
        Keycode::A => Some(egui::Key::A),
        Keycode::B => Some(egui::Key::B),
        Keycode::C => Some(egui::Key::C),
        Keycode::D => Some(egui::Key::D),
        Keycode::E => Some(egui::Key::E),
        Keycode::F => Some(egui::Key::F),
        Keycode::G => Some(egui::Key::G),
        Keycode::H => Some(egui::Key::H),
        Keycode::I => Some(egui::Key::I),
        Keycode::J => Some(egui::Key::J),
        Keycode::K => Some(egui::Key::K),
        Keycode::L => Some(egui::Key::L),
        Keycode::M => Some(egui::Key::M),
        Keycode::N => Some(egui::Key::N),
        Keycode::O => Some(egui::Key::O),
        Keycode::P => Some(egui::Key::P),
        Keycode::Q => Some(egui::Key::Q),
        Keycode::R => Some(egui::Key::R),
        Keycode::S => Some(egui::Key::S),
        Keycode::T => Some(egui::Key::T),
        Keycode::U => Some(egui::Key::U),
        Keycode::V => Some(egui::Key::V),
        Keycode::W => Some(egui::Key::W),
        Keycode::X => Some(egui::Key::X),
        Keycode::Y => Some(egui::Key::Y),
        Keycode::Z => Some(egui::Key::Z),
        Keycode::_0 => Some(egui::Key::Num0),
        Keycode::_1 => Some(egui::Key::Num1),
        Keycode::_2 => Some(egui::Key::Num2),
        Keycode::_3 => Some(egui::Key::Num3),
        Keycode::_4 => Some(egui::Key::Num4),
        Keycode::_5 => Some(egui::Key::Num5),
        Keycode::_6 => Some(egui::Key::Num6),
        Keycode::_7 => Some(egui::Key::Num7),
        Keycode::_8 => Some(egui::Key::Num8),
        Keycode::_9 => Some(egui::Key::Num9),
        _ => None,
    }
}
