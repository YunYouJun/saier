use std::borrow::Cow;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use egui::Pos2;
use sdl3::event::{DisplayEvent, Event, WindowEvent};
use sdl3::keyboard::{Keycode, Mod};
use sdl3::mouse::MouseButton;
use sdl3::pen::PenAxis;

use saier_gpu::{GpuConfig, GpuEngine, SwapchainLatencyMode};

use crate::desktop_chrome::{detect_system_prefers_light, sync_native_window_chrome};
use crate::desktop_cursor::{egui_cursor_to_studio, DesktopCursorManager};
use crate::macos_menu::{resolve_menu_command, NativeMenuBar};
use crate::ui_egui::{
    build_live_stroke_overlay_shapes, install_system_fonts, render_ui, sync_ui_textures,
    theme_accent_color, UiRuntimeState,
};
use crate::ui_icons::decode_yunhui_dock_icon_rgba;
use saier_studio::controller::{
    ActivePopover, ActiveTool, StudioAction, StudioController, CANVAS_H, CANVAS_W,
};
use saier_studio::cursor::{
    resolve_canvas_cursor, should_draw_brush_ring, snap_rotation_rad, CanvasCursorInput,
    CanvasNavState, StudioCursor,
};
use saier_studio::diagnostics::{
    record_display_info, record_input_event, InputTraceEntry, RuntimeDisplayInfo,
};
use saier_studio::display_metrics::{
    canvas_rect_to_scissor_px, compute_initial_window_size, validate_restored_window_rect,
    DisplayMetrics,
};
use saier_studio::frame_pacing::{
    DesktopFramePacer, SurfaceAcquireStatus, SurfaceFailureDirective,
};
use saier_studio::i18n::Locale;
use saier_studio::keymap::{KeyChord, KeyCodeName, KeyCommand};
use saier_studio::platform_ux::TopMenuMnemonic;
use saier_studio::pointer_filter::{PenMotionAction, PointerGuard, RectBounds};
use saier_studio::prefs::{PenButtonAction, StudioPreferences, WindowGeometryPrefs};
use saier_studio::APP_IDENTIFIER;

#[cfg(target_os = "windows")]
#[link(name = "user32")]
extern "system" {
    fn GetAsyncKeyState(vkey: i32) -> i16;
}

#[cfg(target_os = "windows")]
fn win_key_down(vk: i32) -> bool {
    (unsafe { GetAsyncKeyState(vk) } as u16 & 0x8000) != 0
}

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
    pen_eraser_override_prev_tool: Option<ActiveTool>,
    pen_button_eraser_prev_tool: Option<ActiveTool>,
    active_pen_button: Option<(u8, PenButtonAction)>,
    pointer_guard: PointerGuard,
    last_hover_trace_ms: u64,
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
            pen_eraser_override_prev_tool: None,
            pen_button_eraser_prev_tool: None,
            active_pen_button: None,
            pointer_guard: PointerGuard::default(),
            last_hover_trace_ms: 0,
            running: true,
            raw_egui_events: Vec::new(),
        }
    }
}

fn is_pos_over_egui(egui_ctx: &egui::Context, pos: Pos2, canvas_rect: egui::Rect) -> bool {
    if !canvas_rect.is_positive() {
        return egui_ctx.is_pointer_over_egui();
    }
    match egui_ctx.layer_id_at(pos) {
        None => false,
        Some(layer) if layer.order == egui::Order::Background => !canvas_rect.contains(pos),
        Some(_) => true,
    }
}

fn restore_pen_eraser_override(
    input: &mut DesktopInputState,
    ctrl: &mut StudioController,
    vw: f32,
    vh: f32,
) {
    if let Some(prev) = input.pen_eraser_override_prev_tool.take() {
        ctrl.apply_action(StudioAction::SelectTool(prev), vw, vh);
    }
}

fn release_pen_button_override(
    input: &mut DesktopInputState,
    ctrl: &mut StudioController,
    vw: f32,
    vh: f32,
) {
    if let Some((_, action)) = input.active_pen_button.take() {
        match action {
            PenButtonAction::Eyedropper => {
                input.eyedropper_active = false;
                ctrl.set_eyedropper_loupe(None);
            }
            PenButtonAction::PanCanvas => {
                input.panning = false;
            }
            PenButtonAction::BrushResize => {
                input.resizing_brush = false;
                ctrl.set_brush_resize_preview(None);
            }
            PenButtonAction::ToggleEraser => {
                if let Some(prev) = input.pen_button_eraser_prev_tool.take() {
                    ctrl.apply_action(StudioAction::SelectTool(prev), vw, vh);
                }
            }
            PenButtonAction::Undo | PenButtonAction::None => {}
        }
        sync_nav_state(input, ctrl);
    } else if let Some(prev) = input.pen_button_eraser_prev_tool.take() {
        ctrl.apply_action(StudioAction::SelectTool(prev), vw, vh);
    }
}

fn to_rect_bounds(rect: egui::Rect) -> Option<RectBounds> {
    if rect.is_positive() {
        Some(RectBounds {
            min_x: rect.min.x,
            min_y: rect.min.y,
            max_x: rect.max.x,
            max_y: rect.max.y,
        })
    } else {
        None
    }
}

fn reconcile_live_modifiers(
    sdl: &sdl3::Sdl,
    input: &mut DesktopInputState,
    ctrl: &mut StudioController,
    now_ms: u64,
) -> bool {
    let prev = (
        input.space_held,
        input.alt_held,
        input.shift_held,
        input.ctrl_held,
        input.gui_held,
    );

    #[cfg(target_os = "windows")]
    {
        let _ = sdl;
        input.shift_held &= win_key_down(0x10);
        input.ctrl_held &= win_key_down(0x11);
        input.alt_held &= win_key_down(0x12);
        input.gui_held &= win_key_down(0x5B) || win_key_down(0x5C);
        input.space_held &= win_key_down(0x20);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let mods = sdl.keyboard().mod_state();
        input.shift_held &= mods.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
        input.ctrl_held &= mods.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
        input.alt_held &= mods.intersects(Mod::LALTMOD | Mod::RALTMOD);
        input.gui_held &= mods.intersects(Mod::LGUIMOD | Mod::RGUIMOD);
    }

    if !input.alt_held {
        input.rotating = false;
        if input.resizing_brush {
            input.resizing_brush = false;
            ctrl.set_brush_resize_preview(None);
        }
    }
    if !input.space_held {
        input.panning = false;
        input.rotating = false;
        input.scrub_zooming = false;
    }

    let next = (
        input.space_held,
        input.alt_held,
        input.shift_held,
        input.ctrl_held,
        input.gui_held,
    );
    if prev != next {
        ctrl.set_shift_held(input.shift_held);
        sync_nav_state(input, ctrl);
        record_input_event(InputTraceEntry {
            t_ms: now_ms,
            kind: Cow::Borrowed("ModReconcile"),
            x: 0.0,
            y: 0.0,
            pressure: 0.0,
            flags: Cow::Owned(format!(
                "shift:{}->{} ctrl:{}->{} alt:{}->{}",
                prev.2, next.2, prev.3, next.3, prev.1, next.1
            )),
            outcome: Cow::Borrowed("cleared_stuck_mod"),
        });
        true
    } else {
        false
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

fn sync_nav_state(input: &DesktopInputState, ctrl: &mut StudioController) {
    ctrl.set_canvas_nav_state(CanvasNavState {
        space_held: input.space_held,
        alt_held: input.alt_held,
        ctrl_or_gui_held: input.ctrl_held || input.gui_held,
        panning: input.panning,
        rotating: input.rotating,
        scrub_zooming: input.scrub_zooming,
        resizing_brush: input.resizing_brush,
        eyedropper_active: input.eyedropper_active,
    });
}

#[allow(clippy::too_many_arguments)]
fn begin_primary_canvas_gesture(
    px: f32,
    py: f32,
    ts: f64,
    pressure: f32,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) {
    if ctrl.has_blocking_modal() {
        return;
    }
    if ctrl.active_popover() != ActivePopover::None {
        ctrl.apply_action(StudioAction::ClosePopovers, vw, vh);
        return;
    }
    if (input.ctrl_held || input.gui_held) && input.alt_held {
        let start_radius = ctrl.view_model().brush_radius;
        input.resizing_brush = true;
        input.gesture_anchor = [px, py];
        input.gesture_start_value = start_radius;
        ctrl.set_brush_resize_preview(Some(([px, py], start_radius)));
    } else if (input.ctrl_held || input.gui_held) && input.space_held {
        input.scrub_zooming = true;
        input.gesture_anchor = [px, py];
        input.last_pan_pos = [px, py];
    } else if input.alt_held && input.space_held {
        input.rotating = true;
        input.gesture_anchor = [px, py];
        input.last_pan_pos = [px, py];
        input.gesture_start_value = ctrl.view_model().rotation_rad;
    } else if input.space_held {
        input.panning = true;
        input.last_pan_pos = [px, py];
    } else if input.alt_held {
        input.eyedropper_active = true;
        ctrl.apply_action(StudioAction::PickColorAtScreen(px, py), vw, vh);
    } else if input.shift_held
        && !ctrl.free_transform_active()
        && ctrl.hit_test_ruler_handle_screen(px, py).is_none()
    {
        ctrl.draw_straight_line_to(px, py, pressure, ts);
    } else {
        ctrl.begin_pointer(px, py, pressure, ts);
    }
    sync_nav_state(input, ctrl);
}

#[allow(clippy::too_many_arguments)]
fn handle_canvas_motion(
    px: f32,
    py: f32,
    ts: f64,
    pressure: f32,
    allow_draw: bool,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) {
    if input.resizing_brush {
        let new_radius =
            (input.gesture_start_value + (px - input.gesture_anchor[0]) * 0.35).clamp(1.0, 256.0);
        ctrl.apply_action(StudioAction::SetRadius(new_radius), vw, vh);
        ctrl.set_brush_resize_preview(Some((input.gesture_anchor, new_radius)));
    } else if input.scrub_zooming {
        let dx = px - input.last_pan_pos[0];
        input.last_pan_pos = [px, py];
        let factor = (1.0 + dx * 0.008).clamp(0.85, 1.18);
        ctrl.zoom_at(input.gesture_anchor[0], input.gesture_anchor[1], factor);
    } else if input.eyedropper_active {
        ctrl.apply_action(StudioAction::PickColorAtScreen(px, py), vw, vh);
    } else if input.rotating {
        input.last_pan_pos = [px, py];
        let raw = input.gesture_start_value + (px - input.gesture_anchor[0]) * 0.006;
        let snapped = snap_rotation_rad(raw, input.shift_held);
        ctrl.apply_action(StudioAction::SetRotation(snapped), vw, vh);
    } else if input.panning {
        ctrl.pan_by(px - input.last_pan_pos[0], py - input.last_pan_pos[1]);
        input.last_pan_pos = [px, py];
    } else if allow_draw && ctrl.is_drawing() {
        ctrl.move_pointer(px, py, pressure, ts);
    }
}

fn end_primary_canvas_gesture(ctrl: &mut StudioController, input: &mut DesktopInputState) {
    if input.resizing_brush {
        input.resizing_brush = false;
        ctrl.set_brush_resize_preview(None);
    }
    if input.scrub_zooming {
        input.scrub_zooming = false;
    }
    if input.eyedropper_active {
        input.eyedropper_active = false;
        ctrl.set_eyedropper_loupe(None);
    }
    input.panning = false;
    input.rotating = false;
    ctrl.end_pointer();
    sync_nav_state(input, ctrl);
}

fn query_window_metrics(window: &sdl3::video::Window) -> DisplayMetrics {
    DisplayMetrics::from_sdl(
        window.size(),
        window.size_in_pixels(),
        window.display_scale(),
        window.pixel_density(),
    )
}

#[allow(clippy::too_many_arguments)]
fn handle_sdl_event(
    event: Event,
    sdl: &sdl3::Sdl,
    window: &sdl3::video::Window,
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    pacer: &mut DesktopFramePacer,
    input: &mut DesktopInputState,
    capturing_shortcut: &mut Option<KeyCommand>,
    open_menu_mnemonic: &mut Option<TopMenuMnemonic>,
    canvas_rect: egui::Rect,
    now_ms: u64,
) {
    let metrics = query_window_metrics(window);
    let vw = metrics.logical_w;
    let vh = metrics.logical_h;
    let canvas_bounds = to_rect_bounds(canvas_rect);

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
            win_event:
                WindowEvent::Resized(_, _)
                | WindowEvent::PixelSizeChanged(_, _)
                | WindowEvent::DisplayChanged(_),
            ..
        }
        | Event::Display {
            display_event: DisplayEvent::ContentScaleChanged,
            ..
        } => {
            pacer.mark_surface_needs_reconfigure();
        }
        Event::Unknown { type_, .. }
            if type_ == sdl3::sys::events::SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED.0 =>
        {
            pacer.mark_surface_needs_reconfigure();
        }
        Event::Unknown { type_, .. }
            if type_ == sdl3::sys::events::SDL_EVENT_SYSTEM_THEME_CHANGED.0 =>
        {
            if let Some(prefers_light) = detect_system_prefers_light() {
                if ctrl.apply_system_theme_if_auto(prefers_light) {
                    pacer.request_redraw();
                }
            }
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
            input.pointer_guard.on_focus_lost();
            ctrl.set_shift_held(false);
            ctrl.set_brush_resize_preview(None);
            ctrl.set_eyedropper_loupe(None);
            ctrl.end_pointer();
            release_pen_button_override(input, ctrl, vw, vh);
            restore_pen_eraser_override(input, ctrl, vw, vh);
            sync_nav_state(input, ctrl);
            pacer.request_redraw();
            input
                .raw_egui_events
                .push(egui::Event::WindowFocused(false));
        }
        Event::Window {
            win_event: WindowEvent::FocusGained,
            ..
        } => {
            if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                pacer.request_redraw();
            }
            if ctrl.check_external_project_change() {
                pacer.request_redraw();
            }
            if ctrl.refresh_sync_library_if_changed(false) {
                pacer.request_redraw();
            }
            input.raw_egui_events.push(egui::Event::WindowFocused(true));
        }
        Event::Window {
            win_event: WindowEvent::MouseLeave,
            ..
        } => {
            ctrl.set_cursor_pos(None);
            pacer.request_redraw();
            input.raw_egui_events.push(egui::Event::PointerGone);
        }
        Event::KeyDown {
            keycode: Some(kc),
            keymod,
            repeat,
            ..
        } => {
            let prev_nav = (
                input.space_held,
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            let wants_kb = egui_ctx.egui_wants_keyboard_input();
            if kc == Keycode::Space && !wants_kb {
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
            sync_nav_state(input, ctrl);

            if input.rotating && prev_nav.2 != input.shift_held {
                let raw = input.gesture_start_value
                    + (input.last_pan_pos[0] - input.gesture_anchor[0]) * 0.006;
                let snapped = snap_rotation_rad(raw, input.shift_held);
                ctrl.apply_action(StudioAction::SetRotation(snapped), vw, vh);
            }
            if prev_nav
                != (
                    input.space_held,
                    input.alt_held,
                    input.shift_held,
                    input.ctrl_held,
                    input.gui_held,
                )
            {
                pacer.request_redraw();
            }

            let cmd_or_ctrl =
                keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD | Mod::LGUIMOD | Mod::RGUIMOD);
            let shift = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
            let alt = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD);

            if let Some(target_cmd) = *capturing_shortcut {
                let is_pure_modifier = matches!(
                    kc,
                    Keycode::LShift
                        | Keycode::RShift
                        | Keycode::LCtrl
                        | Keycode::RCtrl
                        | Keycode::LAlt
                        | Keycode::RAlt
                        | Keycode::LGui
                        | Keycode::RGui
                );
                if !repeat && !is_pure_modifier {
                    if kc == Keycode::Escape && !cmd_or_ctrl && !shift && !alt {
                        *capturing_shortcut = None;
                        pacer.request_redraw();
                        return;
                    }
                    if matches!(kc, Keycode::Backspace | Keycode::Delete)
                        && !cmd_or_ctrl
                        && !shift
                        && !alt
                    {
                        ctrl.apply_action(StudioAction::UnbindKeyCommand(target_cmd), vw, vh);
                        *capturing_shortcut = None;
                        pacer.request_redraw();
                        return;
                    }
                    if let Some(code) = sdl_keycode_to_name(kc) {
                        let chord = KeyChord {
                            code,
                            cmd_or_ctrl,
                            shift,
                            alt,
                        };
                        ctrl.apply_action(
                            StudioAction::RebindKeyCommand {
                                command: target_cmd,
                                chord,
                            },
                            vw,
                            vh,
                        );
                        *capturing_shortcut = None;
                        pacer.request_redraw();
                        return;
                    }
                }
            }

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

            if ctrl.has_blocking_modal() {
                if kc == Keycode::Escape && !cmd_or_ctrl && !shift && !alt && !repeat {
                    ctrl.apply_action(StudioAction::CancelQuit, vw, vh);
                    ctrl.apply_action(StudioAction::CancelCloseTab, vw, vh);
                    pacer.request_redraw();
                }
            } else if !wants_kb {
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
                                | KeyCommand::ZoomIn
                                | KeyCommand::ZoomOut
                                | KeyCommand::Undo
                                | KeyCommand::Redo
                        );
                        if !repeat || allow_repeat {
                            ctrl.apply_action(StudioAction::ExecuteKeyCommand(cmd), vw, vh);
                        }
                    } else if !repeat && alt && !cmd_or_ctrl && !shift && !ctrl.is_drawing() {
                        #[cfg(not(target_os = "macos"))]
                        if let Some(mnemonic) = TopMenuMnemonic::from_key_code(code) {
                            *open_menu_mnemonic = Some(mnemonic);
                            pacer.request_redraw();
                        }
                        #[cfg(target_os = "macos")]
                        let _ = open_menu_mnemonic;
                    }
                }
            }
        }
        Event::KeyUp {
            keycode: Some(kc),
            keymod,
            ..
        } => {
            let prev_nav = (
                input.space_held,
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            if kc == Keycode::Space {
                input.space_held = false;
                input.panning = false;
                input.rotating = false;
                input.scrub_zooming = false;
            }
            input.alt_held = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD)
                && !matches!(kc, Keycode::LAlt | Keycode::RAlt);
            if !input.alt_held {
                input.rotating = false;
                if input.resizing_brush {
                    input.resizing_brush = false;
                    ctrl.set_brush_resize_preview(None);
                }
            }
            input.shift_held = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD)
                && !matches!(kc, Keycode::LShift | Keycode::RShift);
            input.ctrl_held = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD)
                && !matches!(kc, Keycode::LCtrl | Keycode::RCtrl);
            input.gui_held = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD)
                && !matches!(kc, Keycode::LGui | Keycode::RGui);
            ctrl.set_shift_held(input.shift_held);
            sync_nav_state(input, ctrl);

            if input.rotating && prev_nav.2 != input.shift_held {
                let raw = input.gesture_start_value
                    + (input.last_pan_pos[0] - input.gesture_anchor[0]) * 0.006;
                let snapped = snap_rotation_rad(raw, input.shift_held);
                ctrl.apply_action(StudioAction::SetRotation(snapped), vw, vh);
            }
            if prev_nav
                != (
                    input.space_held,
                    input.alt_held,
                    input.shift_held,
                    input.ctrl_held,
                    input.gui_held,
                )
            {
                pacer.request_redraw();
            }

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
        Event::KeyUp {
            keycode: None,
            keymod,
            ..
        } => {
            let prev_nav = (
                input.space_held,
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            input.alt_held = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD);
            if !input.alt_held {
                input.rotating = false;
                if input.resizing_brush {
                    input.resizing_brush = false;
                    ctrl.set_brush_resize_preview(None);
                }
            }
            input.shift_held = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD);
            input.ctrl_held = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD);
            input.gui_held = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD);
            ctrl.set_shift_held(input.shift_held);
            sync_nav_state(input, ctrl);
            if prev_nav
                != (
                    input.space_held,
                    input.alt_held,
                    input.shift_held,
                    input.ctrl_held,
                    input.gui_held,
                )
            {
                pacer.request_redraw();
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
            if let Some((px, py, ts)) = input.pointer_guard.on_pen_pressure_axis(now_ms) {
                if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                    pacer.request_redraw();
                }
                begin_primary_canvas_gesture(
                    px,
                    py,
                    ts,
                    ctrl.mapped_pen_pressure(),
                    vw,
                    vh,
                    ctrl,
                    input,
                );
            }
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
            timestamp,
            x,
            y,
            eraser,
            ..
        } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let allow_canvas_start = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            if eraser && allow_canvas_start {
                if input.pen_eraser_override_prev_tool.is_none() {
                    let current_tool = ctrl.view_model().tool;
                    if current_tool != ActiveTool::Eraser {
                        input.pen_eraser_override_prev_tool = Some(current_tool);
                        ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), vw, vh);
                    }
                }
            } else if !eraser {
                restore_pen_eraser_override(input, ctrl, vw, vh);
            }
            let ts = (timestamp as f64) / 1_000_000.0;
            let action = input.pointer_guard.on_pen_down(
                x,
                y,
                ts,
                now_ms,
                vw,
                vh,
                canvas_bounds,
                allow_canvas_start,
            );
            let outcome = if !allow_canvas_start {
                "ui_hit"
            } else if action.accept_cursor_pos {
                "accepted"
            } else {
                "rejected_spike"
            };
            record_input_event(InputTraceEntry {
                t_ms: now_ms,
                kind: Cow::Borrowed("PenDown"),
                x,
                y,
                pressure: ctrl.pen_pressure(),
                flags: Cow::Borrowed(if eraser { "eraser" } else { "tip" }),
                outcome: Cow::Borrowed(outcome),
            });
            if action.end_mouse_first {
                end_primary_canvas_gesture(ctrl, input);
            }
            if action.accept_cursor_pos {
                ctrl.set_cursor_pos(Some([x, y]));
                input
                    .raw_egui_events
                    .push(egui::Event::PointerMoved(Pos2::new(x, y)));
            }
        }
        Event::PenMotion {
            timestamp, x, y, ..
        } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let allow_canvas_start = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            let ts = (timestamp as f64) / 1_000_000.0;
            match input.pointer_guard.on_pen_motion(
                x,
                y,
                ts,
                now_ms,
                vw,
                vh,
                canvas_bounds,
                allow_canvas_start,
            ) {
                PenMotionAction::IgnoreSpike => {
                    record_input_event(InputTraceEntry {
                        t_ms: now_ms,
                        kind: Cow::Borrowed("PenMotion"),
                        x,
                        y,
                        pressure: ctrl.pen_pressure(),
                        flags: Cow::Borrowed(if input.pointer_guard.pen_in_contact() {
                            "contact"
                        } else {
                            "hover"
                        }),
                        outcome: Cow::Borrowed("spike_ignored"),
                    });
                }
                PenMotionAction::Accept {
                    begin_pos,
                    move_pos,
                    allow_draw,
                } => {
                    if allow_draw
                        || begin_pos.is_some()
                        || now_ms.saturating_sub(input.last_hover_trace_ms) >= 16
                    {
                        if !allow_draw && begin_pos.is_none() {
                            input.last_hover_trace_ms = now_ms;
                        }
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("PenMotion"),
                            x,
                            y,
                            pressure: ctrl.pen_pressure(),
                            flags: Cow::Borrowed(if allow_draw { "draw" } else { "hover" }),
                            outcome: Cow::Borrowed(if begin_pos.is_some() {
                                "flushed_start"
                            } else {
                                "accepted"
                            }),
                        });
                    }
                    if let Some((bx, by, bts)) = begin_pos {
                        if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                            pacer.request_redraw();
                        }
                        begin_primary_canvas_gesture(
                            bx,
                            by,
                            bts,
                            ctrl.mapped_pen_pressure(),
                            vw,
                            vh,
                            ctrl,
                            input,
                        );
                    }
                    ctrl.set_cursor_pos(Some([x, y]));
                    input
                        .raw_egui_events
                        .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                    if let Some((mx, my, mts)) = move_pos {
                        handle_canvas_motion(
                            mx,
                            my,
                            mts,
                            ctrl.mapped_pen_pressure(),
                            allow_draw,
                            vw,
                            vh,
                            ctrl,
                            input,
                        );
                    }
                }
            }
        }
        Event::PenUp { x, y, .. } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let up_action = input.pointer_guard.on_pen_up(now_ms);
            record_input_event(InputTraceEntry {
                t_ms: now_ms,
                kind: Cow::Borrowed("PenUp"),
                x,
                y,
                pressure: ctrl.pen_pressure(),
                flags: Cow::Borrowed(""),
                outcome: Cow::Borrowed(if up_action.end_gesture {
                    "end_gesture"
                } else {
                    "no_gesture"
                }),
            });
            if let Some((bx, by, bts)) = up_action.flush_begin_pos {
                if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                    pacer.request_redraw();
                }
                begin_primary_canvas_gesture(
                    bx,
                    by,
                    bts,
                    ctrl.mapped_pen_pressure(),
                    vw,
                    vh,
                    ctrl,
                    input,
                );
            }
            if up_action.end_gesture {
                end_primary_canvas_gesture(ctrl, input);
            }
            restore_pen_eraser_override(input, ctrl, vw, vh);
        }
        Event::PenButtonDown { button, x, y, .. } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let allow_canvas_start = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            if allow_canvas_start {
                release_pen_button_override(input, ctrl, vw, vh);
                let action = ctrl.pen_button_action(button);
                match action {
                    PenButtonAction::Eyedropper => {
                        input.active_pen_button = Some((button, action));
                        input.eyedropper_active = true;
                        sync_nav_state(input, ctrl);
                        ctrl.apply_action(StudioAction::PickColorAtScreen(x, y), vw, vh);
                    }
                    PenButtonAction::PanCanvas => {
                        input.active_pen_button = Some((button, action));
                        input.panning = true;
                        input.last_pan_pos = [x, y];
                        sync_nav_state(input, ctrl);
                    }
                    PenButtonAction::BrushResize => {
                        input.active_pen_button = Some((button, action));
                        let start_r = ctrl.view_model().brush_radius;
                        input.resizing_brush = true;
                        input.gesture_anchor = [x, y];
                        input.gesture_start_value = start_r;
                        ctrl.set_brush_resize_preview(Some(([x, y], start_r)));
                        sync_nav_state(input, ctrl);
                    }
                    PenButtonAction::ToggleEraser => {
                        input.active_pen_button = Some((button, action));
                        let current_tool = ctrl.view_model().tool;
                        if current_tool != ActiveTool::Eraser {
                            input.pen_button_eraser_prev_tool = Some(current_tool);
                            ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), vw, vh);
                        }
                    }
                    PenButtonAction::Undo => {
                        input.active_pen_button = Some((button, action));
                        ctrl.apply_action(StudioAction::Undo, vw, vh);
                    }
                    PenButtonAction::None => {}
                }
                pacer.request_redraw();
            }
        }
        Event::PenButtonUp { button, .. } => {
            if input.active_pen_button.is_some_and(|(b, _)| b == button) {
                release_pen_button_override(input, ctrl, vw, vh);
                pacer.request_redraw();
            }
        }
        Event::PenProximityOut { .. } => {
            let ended = input.pointer_guard.on_pen_proximity_out(now_ms);
            record_input_event(InputTraceEntry {
                t_ms: now_ms,
                kind: Cow::Borrowed("PenProxOut"),
                x: 0.0,
                y: 0.0,
                pressure: 0.0,
                flags: Cow::Borrowed(""),
                outcome: Cow::Borrowed(if ended { "ended_stroke" } else { "cleared" }),
            });
            if ended {
                end_primary_canvas_gesture(ctrl, input);
            }
            release_pen_button_override(input, ctrl, vw, vh);
            restore_pen_eraser_override(input, ctrl, vw, vh);
            input.pen_tilt_x = 0.0;
            input.pen_tilt_y = 0.0;
            ctrl.set_pen_tilt(0.0, 0.0);
        }
        Event::MouseMotion {
            timestamp,
            which,
            x,
            y,
            ..
        } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let from_pen = which == sdl3::sys::pen::SDL_PEN_MOUSEID.0;
            let (accept_cursor_and_nav, allow_draw) =
                input.pointer_guard.on_mouse_motion(from_pen, now_ms);
            if !accept_cursor_and_nav {
                if ctrl.is_drawing() {
                    record_input_event(InputTraceEntry {
                        t_ms: now_ms,
                        kind: Cow::Borrowed("MouseMotion"),
                        x,
                        y,
                        pressure: 0.85,
                        flags: Cow::Borrowed(if from_pen { "from_pen" } else { "legacy" }),
                        outcome: Cow::Borrowed("pen_shadowed"),
                    });
                }
                if egui_ctx.is_pointer_over_egui() {
                    input
                        .raw_egui_events
                        .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                }
            } else {
                if allow_draw && ctrl.is_drawing() {
                    record_input_event(InputTraceEntry {
                        t_ms: now_ms,
                        kind: Cow::Borrowed("MouseMotion"),
                        x,
                        y,
                        pressure: 0.85,
                        flags: Cow::Borrowed("draw"),
                        outcome: Cow::Borrowed("accepted"),
                    });
                }
                ctrl.set_cursor_pos(Some([x, y]));
                if !from_pen {
                    input.pen_tilt_x = 0.0;
                    input.pen_tilt_y = 0.0;
                    ctrl.set_pen_tilt(0.0, 0.0);
                }
                input
                    .raw_egui_events
                    .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                let ts = (timestamp as f64) / 1_000_000.0;
                handle_canvas_motion(x, y, ts, 0.85, allow_draw, vw, vh, ctrl, input);
            }
        }
        Event::MouseButtonDown {
            timestamp,
            which,
            mouse_btn,
            x,
            y,
            ..
        } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let from_pen = which == sdl3::sys::pen::SDL_PEN_MOUSEID.0;
            if !from_pen {
                input.pen_tilt_x = 0.0;
                input.pen_tilt_y = 0.0;
                ctrl.set_pen_tilt(0.0, 0.0);
            }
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
            if !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect)
            {
                if ctrl.active_popover() != ActivePopover::None {
                    ctrl.apply_action(StudioAction::ClosePopovers, vw, vh);
                } else if from_pen
                    && input.active_pen_button.is_some()
                    && matches!(mouse_btn, MouseButton::Right | MouseButton::Middle)
                {
                    // Synthesized pen-mouse button events are handled via Event::PenButtonDown.
                } else if mouse_btn == MouseButton::Middle {
                    input.panning = true;
                    input.last_pan_pos = [x, y];
                    sync_nav_state(input, ctrl);
                } else if mouse_btn == MouseButton::Right {
                    input.eyedropper_active = true;
                    sync_nav_state(input, ctrl);
                    ctrl.apply_action(StudioAction::PickColorAtScreen(x, y), vw, vh);
                } else if mouse_btn == MouseButton::Left {
                    if input.pointer_guard.on_mouse_down(from_pen, now_ms) {
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("MouseDown"),
                            x,
                            y,
                            pressure: 0.85,
                            flags: Cow::Borrowed(if from_pen { "from_pen" } else { "left" }),
                            outcome: Cow::Borrowed("accepted"),
                        });
                        if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                            pacer.request_redraw();
                        }
                        let ts = (timestamp as f64) / 1_000_000.0;
                        begin_primary_canvas_gesture(x, y, ts, 0.85, vw, vh, ctrl, input);
                    } else {
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("MouseDown"),
                            x,
                            y,
                            pressure: 0.85,
                            flags: Cow::Borrowed(if from_pen { "from_pen" } else { "left" }),
                            outcome: Cow::Borrowed("pen_shadowed"),
                        });
                    }
                }
            }
        }
        Event::MouseButtonUp {
            which,
            mouse_btn,
            x,
            y,
            ..
        } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let from_pen = which == sdl3::sys::pen::SDL_PEN_MOUSEID.0;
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
            if from_pen
                && input.active_pen_button.is_some()
                && matches!(mouse_btn, MouseButton::Right | MouseButton::Middle)
            {
                // Synthesized pen-mouse release handled via Event::PenButtonUp.
            } else if mouse_btn == MouseButton::Middle {
                input.panning = false;
                sync_nav_state(input, ctrl);
            } else if mouse_btn == MouseButton::Right && input.eyedropper_active {
                input.eyedropper_active = false;
                ctrl.set_eyedropper_loupe(None);
                sync_nav_state(input, ctrl);
            } else if mouse_btn == MouseButton::Left {
                let accepted = input.pointer_guard.on_mouse_up(from_pen, now_ms);
                record_input_event(InputTraceEntry {
                    t_ms: now_ms,
                    kind: Cow::Borrowed("MouseUp"),
                    x,
                    y,
                    pressure: 0.85,
                    flags: Cow::Borrowed(if from_pen { "from_pen" } else { "left" }),
                    outcome: Cow::Borrowed(if accepted { "accepted" } else { "pen_shadowed" }),
                });
                if accepted {
                    end_primary_canvas_gesture(ctrl, input);
                }
            }
        }
        Event::MouseWheel {
            x,
            y,
            mouse_x,
            mouse_y,
            ..
        } => {
            let (mouse_x, mouse_y) = metrics.window_to_logical(mouse_x, mouse_y);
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

pub fn run(initial_file: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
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
        Some(saier_studio::app_version()),
        Some(APP_IDENTIFIER),
    );
    let startup_prefs = StudioPreferences::load();
    saier_studio::stylus_backend::apply_sdl_stylus_hints(startup_prefs.stylus_backend);
    let sdl = sdl3::init()?;
    let video = sdl.video()?;
    let all_usable_bounds: Vec<(i32, i32, u32, u32)> = video
        .displays()
        .ok()
        .map(|displays| {
            displays
                .into_iter()
                .filter_map(|d| {
                    d.get_usable_bounds()
                        .ok()
                        .map(|r| (r.x(), r.y(), r.width(), r.height()))
                })
                .collect()
        })
        .unwrap_or_default();
    let restored_geom = startup_prefs.window_geometry.as_ref().and_then(|g| {
        validate_restored_window_rect((g.x, g.y, g.width, g.height), &all_usable_bounds)
            .map(|rect| (rect, g.maximized))
    });
    let mut window = if let Some(((rx, ry, rw, rh), maximized)) = restored_geom {
        let mut builder = video.window(init_locale.app_name(), rw, rh);
        builder.position(rx, ry).resizable().high_pixel_density();
        if maximized {
            builder.maximized();
        }
        builder.build()?
    } else {
        let (primary_content_scale, primary_usable_bounds) = video
            .get_primary_display()
            .ok()
            .map_or((1.0, None), |display| {
                let scale = display.get_content_scale().unwrap_or(1.0);
                let bounds = display
                    .get_usable_bounds()
                    .ok()
                    .map(|r| (r.width(), r.height()));
                (scale, bounds)
            });
        let (init_req_w, init_req_h) =
            compute_initial_window_size(1440, 900, primary_content_scale, primary_usable_bounds);
        video
            .window(init_locale.app_name(), init_req_w, init_req_h)
            .position_centered()
            .resizable()
            .high_pixel_density()
            .build()?
    };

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

    let init_metrics = query_window_metrics(&window);
    let (init_w, init_h) = init_metrics.pixel_size;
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
    let mut last_display_key = init_metrics.display_key();
    record_display_info(RuntimeDisplayInfo {
        window_logical_size: init_metrics.logical_size_u32(),
        window_pixel_size: [init_w, init_h],
        scale_factor: init_metrics.scale_factor,
        gpu_backend: gpu.backend_name.clone(),
        gpu_adapter: gpu.adapter_name.clone(),
    });
    let mut present = gpu.create_present_renderer(surface_config.format, CANVAS_W, CANVAS_H)?;

    let egui_ctx = egui::Context::default();
    install_system_fonts(&egui_ctx);

    let mut egui_renderer = egui_wgpu::Renderer::new(
        &gpu.device,
        surface_config.format,
        egui_wgpu::RendererOptions::default(),
    );

    let mut ctrl = StudioController::new_with_locale(init_locale);
    ctrl.set_gpu_engine(gpu.clone());
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.init_desktop_session_with_options(initial_file.is_some());
    if let Some(prefers_light) = detect_system_prefers_light() {
        ctrl.apply_system_theme_if_auto(prefers_light);
    }
    let mut last_chrome_theme_id = Some(ctrl.themes().active().id.clone());
    sync_native_window_chrome(&window, ctrl.themes().active());
    let mut native_menu = NativeMenuBar::new();
    native_menu.sync_if_needed(&ctrl.view_model_for_frame(false));
    ctrl.maybe_start_startup_update_check();
    ctrl.start_bridge_default();
    let mut last_locale = ctrl.locale();
    ctrl.center_canvas(init_metrics.logical_w, init_metrics.logical_h);
    if let Some(path) = initial_file {
        ctrl.apply_action(
            StudioAction::DropFile(path),
            init_metrics.logical_w,
            init_metrics.logical_h,
        );
    }
    ctrl.refresh_layer_thumbnails();
    ctrl.refresh_navigator_thumbnail();
    ctrl.refresh_bridge_export_cache();

    let mut ui_state = UiRuntimeState {
        left_dock_width: ctrl.left_dock_width_pref(),
        right_dock_width: ctrl.right_dock_width_pref(),
        ..UiRuntimeState::default()
    };
    sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
    let mut last_normal_window_rect: Option<(i32, i32, u32, u32)> = startup_prefs
        .window_geometry
        .as_ref()
        .map(|g| (g.x, g.y, g.width, g.height));

    let mut event_pump = sdl.event_pump()?;
    let mut input = DesktopInputState::default();
    let mut pacer = DesktopFramePacer::new();
    let mut cursor_mgr = DesktopCursorManager::default();
    let mut cached_static_ui_jobs: Vec<egui::ClippedPrimitive> = Vec::new();
    let mut cached_ui_screen_key: (u32, u32, u32) = (0, 0, 0);
    let mut cached_ui_accent = egui::Color32::from_rgb(0x25, 0x63, 0xeb);
    let mut last_has_selection = false;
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
            || ctrl.has_active_fill_spread()
            || ctrl.has_pending_background_job()
            || ctrl.committed_dirty
            || ctrl.has_live_dirty()
            || ctrl.has_pending_gpu_live_dabs()
            || ctrl.has_pending_gpu_wet_mix_dabs()
            || ctrl.has_pending_gpu_preview()
            || ctrl.needs_gpu_live_clear()
            || thumb_ready
            || ctrl.overlay_dirty
            || ctrl.proposal_dirty;

        let mut had_events = false;
        let mut waited_for_idle = false;
        if let Some(mut wait) = pacer.event_wait_timeout(Instant::now(), continuously_active) {
            if (ctrl.is_bridge_running() || ctrl.has_pending_update_job())
                && !pacer.is_occluded()
                && !pacer.is_minimized()
            {
                wait = wait.min(Duration::from_millis(80));
            }
            waited_for_idle = true;
            if let Some(event) = event_pump.wait_event_timeout(wait) {
                had_events = true;
                let now_ms = start_instant.elapsed().as_millis() as u64;
                handle_sdl_event(
                    event,
                    &sdl,
                    &window,
                    &egui_ctx,
                    &mut ctrl,
                    &mut pacer,
                    &mut input,
                    &mut ui_state.capturing_shortcut,
                    &mut ui_state.open_menu_mnemonic,
                    ui_state.last_canvas_rect,
                    now_ms,
                );
            }
        }
        for event in event_pump.poll_iter() {
            had_events = true;
            let now_ms = start_instant.elapsed().as_millis() as u64;
            handle_sdl_event(
                event,
                &sdl,
                &window,
                &egui_ctx,
                &mut ctrl,
                &mut pacer,
                &mut input,
                &mut ui_state.capturing_shortcut,
                &mut ui_state.open_menu_mnemonic,
                ui_state.last_canvas_rect,
                now_ms,
            );
        }
        let pending_menu_cmds = native_menu.drain_commands();
        if !pending_menu_cmds.is_empty() && !ctrl.has_blocking_modal() {
            let m = query_window_metrics(&window);
            let menu_vm = ctrl.view_model_for_frame(false);
            for cmd in pending_menu_cmds {
                if let Some(act) = resolve_menu_command(cmd, &menu_vm, &ui_state) {
                    ctrl.apply_action(act, m.logical_w, m.logical_h);
                }
            }
            if ctrl.should_quit() {
                input.running = false;
            }
            had_events = true;
            cached_static_ui_jobs.clear();
            pacer.request_redraw();
        }
        let loop_now_ms = start_instant.elapsed().as_millis() as u64;
        if reconcile_live_modifiers(&sdl, &mut input, &mut ctrl, loop_now_ms) {
            pacer.request_redraw();
        }
        if let Some((px, py, pts)) = input.pointer_guard.take_pending_pen_down() {
            let m = query_window_metrics(&window);
            begin_primary_canvas_gesture(
                px,
                py,
                pts,
                ctrl.mapped_pen_pressure(),
                m.logical_w,
                m.logical_h,
                &mut ctrl,
                &mut input,
            );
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
            || ctrl.has_active_fill_spread()
            || ctrl.has_pending_background_job()
            || ctrl.committed_dirty
            || ctrl.has_live_dirty()
            || ctrl.has_pending_gpu_live_dabs()
            || ctrl.has_pending_gpu_wet_mix_dabs()
            || ctrl.has_pending_gpu_preview()
            || ctrl.needs_gpu_live_clear()
            || thumb_ready
            || ctrl.overlay_dirty
            || ctrl.proposal_dirty;

        let metrics = query_window_metrics(&window);
        let (pix_w, pix_h) = metrics.pixel_size;
        let vw = metrics.logical_w;
        let vh = metrics.logical_h;
        let scale_factor = metrics.scale_factor;
        let display_key = metrics.display_key();
        if display_key != last_display_key {
            last_display_key = display_key;
            cached_static_ui_jobs.clear();
            pacer.request_redraw();
            record_display_info(RuntimeDisplayInfo {
                window_logical_size: metrics.logical_size_u32(),
                window_pixel_size: [pix_w, pix_h],
                scale_factor,
                gpu_backend: gpu.backend_name.clone(),
                gpu_adapter: gpu.adapter_name.clone(),
            });
        }

        if window.is_minimized() || pix_w == 0 || pix_h == 0 {
            let _ = gpu.device.poll(wgpu::PollType::Poll);
            prev_frame_was_continuous = false;
            continue;
        }
        if !window.is_maximized() {
            let (wx, wy) = window.position();
            let (ww, wh) = window.size();
            if ww >= 480 && wh >= 360 {
                last_normal_window_rect = Some((wx, wy, ww, wh));
            }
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
            let max_tex_dim = gpu.max_texture_dimension_2d().max(1);
            surface_config.width = pix_w.clamp(1, max_tex_dim);
            surface_config.height = pix_h.clamp(1, max_tex_dim);
            surface.configure(&gpu.device, &surface_config);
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
                        let max_tex_dim = gpu.max_texture_dimension_2d().max(1);
                        surface_config.width = nw.clamp(1, max_tex_dim);
                        surface_config.height = nh.clamp(1, max_tex_dim);
                        surface.configure(&gpu.device, &surface_config);
                    }
                }
                let _ = gpu.device.poll(wgpu::PollType::Poll);
                prev_frame_was_continuous = false;
                continue;
            }
        };
        let mut frame = present.begin_frame(surface_texture);

        let (cw, ch) = ctrl.canvas_size();
        let canvas_textures_ready = match frame.resize_canvas(&gpu.device, &gpu.queue, cw, ch) {
            Ok(recreated) => {
                if recreated {
                    ctrl.committed_dirty = true;
                    ctrl.overlay_dirty = true;
                }
                true
            }
            Err(err) => {
                eprintln!("GPU canvas resize rejected ({cw}x{ch}): {err}");
                false
            }
        };

        let frame_start = Instant::now();
        let dt_ms = (frame_start - prev_frame_instant).as_secs_f64() * 1000.0;
        prev_frame_instant = frame_start;
        if prev_frame_was_continuous && !waited_for_idle && dt_ms < 250.0 {
            ctrl.telemetry.record_frame_ms(dt_ms);
        }
        let dt_secs = ((dt_ms / 1000.0) as f32).min(0.1);
        ctrl.tick_replay(dt_secs);
        if ctrl.tick_fill_spread(dt_secs) {
            pacer.request_redraw();
        }
        if ctrl.tick_animation(dt_secs) {
            pacer.request_redraw();
        }

        let mut dirty_rects_uploaded: Vec<(u32, u32, u32, u32)> = Vec::new();
        let committed_flushed =
            canvas_textures_ready && (ctrl.committed_dirty || ctrl.has_live_dirty());
        if canvas_textures_ready && frame.is_tiled_atlas_mode() {
            let was_committed_dirty = ctrl.committed_dirty;
            let pre_uniforms = ctrl.present_uniforms(vw, vh);
            let remaining = ctrl.sync_tiled_present_frame(&mut frame, &gpu.queue, &pre_uniforms);
            if remaining > 0 {
                pacer.request_redraw();
            }
            if was_committed_dirty {
                ctrl.refresh_layer_thumbnails();
                ctrl.refresh_navigator_thumbnail();
                ctrl.refresh_bridge_export_cache_if_needed();
                sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
                ctrl.thumbnails_dirty = false;
                last_thumb_refresh = Instant::now();
            }
        } else if canvas_textures_ready && ctrl.committed_dirty {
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
        } else if canvas_textures_ready && ctrl.has_live_dirty() {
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
        } else if ctrl.brush_icons_revision() != ui_state.brush_icons_rev
            || ctrl.reference_image_pixels().3 != ui_state.ref_img_rev
            || ctrl.split_preview_pixels().3 != ui_state.split_preview_rev
        {
            sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
        }
        if canvas_textures_ready && ctrl.overlay_dirty {
            if let Some((rect, sub_rgba)) = ctrl.take_overlay_dirty_subrect() {
                frame.upload_overlay_subrect(
                    &gpu.queue,
                    rect.x,
                    rect.y,
                    rect.width,
                    rect.height,
                    &sub_rgba,
                );
            } else {
                frame.upload_overlay(&gpu.queue, ctrl.overlay_rgba());
            }
            ctrl.overlay_dirty = false;
        }
        if canvas_textures_ready && ctrl.proposal_dirty {
            if let Some(rgba) = ctrl.composite_proposal_rgba() {
                frame.upload_proposal(&gpu.queue, &rgba);
            }
            ctrl.proposal_dirty = false;
        }

        let cursor_pos = ctrl.cursor_screen_pos();
        let pointer_over_canvas = cursor_pos
            .is_some_and(|[sx, sy]| ui_state.last_canvas_rect.contains(Pos2::new(sx, sy)));
        let pointer_over_ui =
            egui_ctx.is_pointer_over_egui() || egui_ctx.egui_wants_pointer_input();
        let cursor_input = CanvasCursorInput {
            pointer_over_canvas,
            pointer_over_ui,
            nav: CanvasNavState {
                space_held: input.space_held,
                alt_held: input.alt_held,
                ctrl_or_gui_held: input.ctrl_held || input.gui_held,
                panning: input.panning,
                rotating: input.rotating,
                scrub_zooming: input.scrub_zooming,
                resizing_brush: input.resizing_brush,
                eyedropper_active: input.eyedropper_active,
            },
            tool: ctrl.tool(),
            active_layer_editable: ctrl.active_layer_editable(),
            free_transform_active: ctrl.free_transform_active(),
            transform_hover: cursor_pos.and_then(|[sx, sy]| ctrl.hover_transform_zone(sx, sy)),
        };
        let resolved_cursor = if pointer_over_canvas && ctrl.ruler_drag_active() {
            Some(StudioCursor::Grabbing)
        } else if pointer_over_canvas
            && !ctrl.free_transform_active()
            && !input.space_held
            && !input.alt_held
            && ctrl.hovered_ruler_handle().is_some()
        {
            Some(StudioCursor::Grab)
        } else {
            resolve_canvas_cursor(&cursor_input)
        };
        let want_hw_ring = resolved_cursor == Some(StudioCursor::BrushPrecision)
            && should_draw_brush_ring(&cursor_input)
            && !input.resizing_brush;
        if want_hw_ring {
            let mut spec = ctrl.brush_cursor_spec();
            if cfg!(target_os = "windows") && scale_factor > 1.01 {
                spec.radius_px = (f32::from(spec.radius_px) * scale_factor)
                    .round()
                    .clamp(3.0, f32::from(u16::MAX)) as u16;
            }
            ui_state.hw_brush_ring_active = cursor_mgr.set_brush_ring(spec);
            if !ui_state.hw_brush_ring_active {
                cursor_mgr.set(StudioCursor::BrushPrecision);
            }
        } else {
            ui_state.hw_brush_ring_active = false;
        }

        let screen_key = (
            surface_config.width,
            surface_config.height,
            scale_factor.to_bits(),
        );
        let has_non_pointer_egui_events = input
            .raw_egui_events
            .iter()
            .any(|ev| !matches!(ev, egui::Event::PointerMoved(_)));
        let fast_draw_frame = ctrl.is_in_raster_stroke()
            && ui_state.hw_brush_ring_active
            && !cached_static_ui_jobs.is_empty()
            && cached_ui_screen_key == screen_key
            && !has_non_pointer_egui_events
            && !ctrl.committed_dirty
            && !ctrl.overlay_dirty
            && !ctrl.proposal_dirty
            && !last_replay_playing
            && !last_anim_playing
            && !ctrl.has_active_fill_spread()
            && !last_has_selection
            && ctrl.active_popover() == ActivePopover::None;

        let frame_uniforms = ctrl.present_uniforms(vw, vh);
        let live_tip = ctrl.gpu_live_brush_tip();
        let (clear_live, live_dabs) = ctrl.take_gpu_live_frame_ops();

        let (
            paint_jobs,
            ppp,
            textures_delta_set,
            textures_delta_free,
            egui_repaint_delay,
            had_pending_actions,
        ) = if fast_draw_frame {
            input.raw_egui_events.clear();
            let overlay_shapes = build_live_stroke_overlay_shapes(
                &ctrl.live_stroke_overlay_data(),
                ui_state.last_canvas_rect,
                cached_ui_accent,
            );
            let mut jobs = cached_static_ui_jobs.clone();
            if !overlay_shapes.is_empty() {
                jobs.extend(egui_ctx.tessellate(overlay_shapes, scale_factor));
            }
            (
                jobs,
                scale_factor,
                Default::default(),
                Default::default(),
                Duration::ZERO,
                false,
            )
        } else {
            let include_settings_lists = matches!(
                ctrl.active_popover(),
                ActivePopover::PluginsAndKeys
                    | ActivePopover::Actions
                    | ActivePopover::Shortcuts
                    | ActivePopover::Onboarding
                    | ActivePopover::Welcome
            );
            let vm = ctrl.view_model_for_frame(include_settings_lists);
            native_menu.sync_if_needed(&vm);
            if last_chrome_theme_id.as_deref() != Some(vm.active_theme.id.as_str()) {
                sync_native_window_chrome(&window, &vm.active_theme);
                last_chrome_theme_id = Some(vm.active_theme.id.clone());
                cached_static_ui_jobs.clear();
            }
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

            #[cfg(not(target_os = "macos"))]
            {
                ui_state.show_menu_mnemonics = input.alt_held
                    && !ctrl.is_drawing()
                    && !input.resizing_brush
                    && !input.rotating;
            }
            let mut pending_actions = Vec::new();
            let mut full_output = egui_ctx.run_ui(raw_input, |ui| {
                pending_actions = render_ui(ui, &vm, &mut ui_state);
            });
            if !ui_state.hw_brush_ring_active {
                let desired_cursor = resolved_cursor.unwrap_or_else(|| {
                    egui_cursor_to_studio(full_output.platform_output.cursor_icon)
                });
                cursor_mgr.set(desired_cursor);
            }

            let had_pending = !pending_actions.is_empty();
            for act in pending_actions {
                ctrl.apply_action(act, vw, vh);
            }
            native_menu.set_shortcut_suppression(
                egui_ctx.egui_wants_keyboard_input(),
                ui_state.capturing_shortcut.is_some(),
            );
            if ctrl.should_quit() {
                input.running = false;
            }

            let ppp = full_output.pixels_per_point;
            let jobs = egui_ctx.tessellate(full_output.shapes, ppp);
            let can_cache_ui = (ui_state.hw_brush_ring_active || !pointer_over_canvas)
                && !ctrl.is_drawing()
                && !input.shift_held
                && vm.straight_line_preview_screen.is_none()
                && !vm.has_selection
                && !vm.free_transform_active
                && !vm.replay_mode
                && vm.active_popover == ActivePopover::None;
            if can_cache_ui {
                cached_static_ui_jobs = jobs.clone();
                cached_ui_screen_key = screen_key;
                cached_ui_accent = theme_accent_color(&vm.active_theme);
            }
            let repaint_delay = full_output
                .viewport_output
                .get(&egui::ViewportId::ROOT)
                .map_or(Duration::MAX, |v| v.repaint_delay);
            last_has_selection = vm.has_selection;
            last_replay_playing = vm.replay_mode && vm.replay_playing;
            last_anim_playing = vm.animation.enabled && vm.animation.playing;
            let tex_set = std::mem::take(&mut full_output.textures_delta.set);
            let tex_free = std::mem::take(&mut full_output.textures_delta.free);
            full_output.textures_delta.clear();
            (jobs, ppp, tex_set, tex_free, repaint_delay, had_pending)
        };

        frame.update_uniforms(&gpu.queue, &frame_uniforms);
        let canvas_scissor = canvas_rect_to_scissor_px(
            [
                ui_state.last_canvas_rect.min.x,
                ui_state.last_canvas_rect.min.y,
            ],
            [
                ui_state.last_canvas_rect.max.x,
                ui_state.last_canvas_rect.max.y,
            ],
            ppp,
            (surface_config.width, surface_config.height),
        );

        let view = frame.create_view();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-studio-frame"),
            });

        if !live_dabs.is_empty() {
            frame.set_live_brush_assets(&gpu.device, &gpu.queue, live_tip.as_ref(), None);
            frame.stamp_live_dabs(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                &live_dabs,
                clear_live,
            );
        } else if clear_live {
            frame.clear_live_stroke(&mut encoder);
        }
        ctrl.record_gpu_wet_mix_frame(&mut encoder, &mut frame);
        ctrl.record_gpu_preview_frame(&mut encoder, &mut frame, &frame_uniforms);
        frame.render_clipped(
            &gpu.device,
            &gpu.queue,
            &mut encoder,
            &view,
            Some(canvas_scissor),
        );

        let screen_desc = egui_wgpu::ScreenDescriptor {
            size_in_pixels: [surface_config.width, surface_config.height],
            pixels_per_point: ppp,
        };
        for (id, deltas) in &textures_delta_set {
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

        for id in &textures_delta_free {
            egui_renderer.free_texture(id);
        }

        frame.present(&gpu.queue);
        if !dirty_rects_uploaded.is_empty() {
            present.record_dirty_tiles(&dirty_rects_uploaded);
        }
        pacer.on_surface_acquired(suboptimal);
        let _ = gpu.device.poll(wgpu::PollType::Poll);

        if had_pending_actions
            || ctrl.committed_dirty
            || ctrl.has_live_dirty()
            || ctrl.has_pending_gpu_live_dabs()
            || ctrl.has_pending_gpu_wet_mix_dabs()
            || ctrl.has_pending_gpu_preview()
            || ctrl.needs_gpu_live_clear()
            || ctrl.overlay_dirty
            || ctrl.proposal_dirty
            || ctrl.tiled_streaming_pending
        {
            pacer.request_redraw();
        }
        prev_frame_was_continuous = continuously_active || egui_repaint_delay.is_zero();
        pacer.on_frame_presented(
            Instant::now(),
            egui_repaint_delay,
            last_has_selection,
            committed_flushed || ctrl.thumbnails_dirty,
        );
    }

    ctrl.update_dock_widths(ui_state.left_dock_width, ui_state.right_dock_width);
    let (cur_x, cur_y) = window.position();
    let (cur_w, cur_h) = window.size();
    let (save_x, save_y, save_w, save_h) =
        last_normal_window_rect.unwrap_or((cur_x, cur_y, cur_w.max(480), cur_h.max(360)));
    ctrl.set_window_geometry_pref(WindowGeometryPrefs {
        x: save_x,
        y: save_y,
        width: save_w,
        height: save_h,
        maximized: window.is_maximized(),
    });
    ctrl.save_user_preferences();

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
        Keycode::F1 => Some(KeyCodeName::F1),
        Keycode::F2 => Some(KeyCodeName::F2),
        Keycode::F3 => Some(KeyCodeName::F3),
        Keycode::F4 => Some(KeyCodeName::F4),
        Keycode::F5 => Some(KeyCodeName::F5),
        Keycode::F6 => Some(KeyCodeName::F6),
        Keycode::F7 => Some(KeyCodeName::F7),
        Keycode::F8 => Some(KeyCodeName::F8),
        Keycode::F9 => Some(KeyCodeName::F9),
        Keycode::F10 => Some(KeyCodeName::F10),
        Keycode::F11 => Some(KeyCodeName::F11),
        Keycode::F12 => Some(KeyCodeName::F12),
        Keycode::LeftBracket => Some(KeyCodeName::LeftBracket),
        Keycode::RightBracket => Some(KeyCodeName::RightBracket),
        Keycode::Comma => Some(KeyCodeName::Comma),
        Keycode::Equals | Keycode::Plus | Keycode::KpPlus => Some(KeyCodeName::Equals),
        Keycode::Minus | Keycode::KpMinus => Some(KeyCodeName::Minus),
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
