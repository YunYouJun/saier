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
#[cfg(target_os = "windows")]
use crate::windows_tablet::WindowsTabletHost;
use saier_studio::controller::{
    ActivePopover, ActiveTool, StudioAction, StudioController, CANVAS_H, CANVAS_W,
};
use saier_studio::cursor::{
    resolve_canvas_cursor, should_draw_brush_ring, snap_rotation_rad, CanvasCursorInput,
    CanvasNavState, StudioCursor,
};
use saier_studio::diagnostics::{
    record_display_info, record_input_event, record_stylus_info, InputTraceEntry,
    RuntimeDisplayInfo,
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
#[cfg(target_os = "windows")]
use saier_studio::pointer_filter::ActivePointerSource;
use saier_studio::pointer_filter::{PenMotionAction, PointerGuard, RectBounds};
use saier_studio::prefs::{PenButtonAction, StudioPreferences, WindowGeometryPrefs};
#[cfg(not(target_os = "windows"))]
use saier_studio::stylus_backend::StylusRuntimeInfo;
use saier_studio::stylus_backend::{
    mouse_press_matches_recent_wintab_barrel, resolve_post_barrel_contact, DeferredMouseKeyUp,
    DeferredMouseModifiers, PendingWintabMouseDown, TabletButtonTracker, TipSuppressionMode,
    WintabMouseButton,
};
#[cfg(target_os = "windows")]
use saier_studio::stylus_backend::{
    sample_screen_px_to_logical, step_driver_switch_tip_suppression,
    wintab_sample_matches_pending_mouse, ActiveStylusDriver, WindowsTabletEvent,
};
use saier_studio::text_edit::TextEditKeyAction;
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

enum DeferredCanvasKey {
    Down(KeyChord, u64),
    Up(KeyCodeName, u64),
    Repeat(KeyCommand),
}

impl DeferredCanvasKey {
    fn apply(
        self,
        ctrl: &mut StudioController,
        vw: f32,
        vh: f32,
        pending_psd_export_confirm: Option<&mut bool>,
    ) -> bool {
        match self {
            Self::Down(chord, time_ms) => {
                if ctrl.keymap().resolve(chord) == Some(KeyCommand::ExportPsd) {
                    if !ctrl.psd_export_warnings().is_empty() {
                        ctrl.set_psd_export_confirm_open(true);
                        if let Some(flag) = pending_psd_export_confirm {
                            *flag = true;
                        }
                        return true;
                    }
                    let loc = ctrl.locale();
                    if let Some(path) = saier_studio::native_dialog::pick_save_file(
                        loc.pick("导出 Adobe PSD", "Export Adobe PSD"),
                        "artwork.psd",
                        &["psd"],
                    ) {
                        ctrl.apply_action(StudioAction::ExportPsdTo(path), vw, vh);
                    }
                    return true;
                }
                ctrl.handle_key_down_chord(chord, time_ms, vw, vh)
            }
            Self::Up(code, time_ms) => {
                let had_spring = ctrl.spring_loaded_badge_active();
                let reverted = ctrl.handle_key_up_code(code, time_ms);
                reverted || (had_spring != ctrl.spring_loaded_badge_active())
            }
            Self::Repeat(command) => {
                if command == KeyCommand::ExportPsd {
                    return false;
                }
                ctrl.apply_action(StudioAction::ExecuteKeyCommand(command), vw, vh);
                true
            }
        }
    }
}

struct DesktopInputState {
    space_held: bool,
    alt_held: bool,
    shift_held: bool,
    ctrl_held: bool,
    gui_held: bool,
    panning: bool,
    mouse_pan_active: bool,
    rotating: bool,
    eyedropper_active: bool,
    mouse_eyedropper_active: bool,
    resizing_brush: bool,
    scrub_zooming: bool,
    gesture_anchor: [f32; 2],
    gesture_start_value: f32,
    last_pan_pos: [f32; 2],
    pen_tilt_x: f32,
    pen_tilt_y: f32,
    pending_pen_down_sample: Option<(f32, f32, f32)>,
    pending_wintab_mouse_downs: [Option<PendingWintabMouseDown>; 3],
    last_wintab_tip_press: Option<(f32, f32, u64)>,
    last_wintab_barrel_press: Option<(f32, f32, u64)>,
    pending_wintab_key_commands: Vec<DeferredCanvasKey>,
    pen_eraser_override_prev_tool: Option<ActiveTool>,
    pen_button_eraser_prev_tool: Option<ActiveTool>,
    active_pen_button: Option<(u8, PenButtonAction)>,
    sdl_barrel_interrupted_pos: Option<[f32; 2]>,
    native_barrel_interrupted_pos: Option<[f32; 2]>,
    raw_tip_in_contact: bool,
    tip_suppression: TipSuppressionMode,
    pen_ui_button_down: bool,
    mouse_left_pushed_to_egui: bool,
    mouse_right_pushed_to_egui: bool,
    mouse_middle_pushed_to_egui: bool,
    window_focused: bool,
    tablet_buttons: TabletButtonTracker,
    pointer_guard: PointerGuard,
    last_native_hover_pos: Option<[f32; 2]>,
    last_hover_trace_ms: u64,
    pending_psd_export_confirm: bool,
    dismiss_psd_export_confirm: bool,
    running: bool,
    composing: bool,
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
            mouse_pan_active: false,
            rotating: false,
            eyedropper_active: false,
            mouse_eyedropper_active: false,
            resizing_brush: false,
            scrub_zooming: false,
            gesture_anchor: [0.0, 0.0],
            gesture_start_value: 6.0,
            last_pan_pos: [0.0, 0.0],
            pen_tilt_x: 0.0,
            pen_tilt_y: 0.0,
            pending_pen_down_sample: None,
            pending_wintab_mouse_downs: [None, None, None],
            last_wintab_tip_press: None,
            last_wintab_barrel_press: None,
            pending_wintab_key_commands: Vec::new(),
            pen_eraser_override_prev_tool: None,
            pen_button_eraser_prev_tool: None,
            active_pen_button: None,
            sdl_barrel_interrupted_pos: None,
            native_barrel_interrupted_pos: None,
            raw_tip_in_contact: false,
            tip_suppression: TipSuppressionMode::None,
            pen_ui_button_down: false,
            mouse_left_pushed_to_egui: false,
            mouse_right_pushed_to_egui: false,
            mouse_middle_pushed_to_egui: false,
            window_focused: true,
            tablet_buttons: TabletButtonTracker::default(),
            pointer_guard: PointerGuard::default(),
            last_native_hover_pos: None,
            last_hover_trace_ms: 0,
            pending_psd_export_confirm: false,
            dismiss_psd_export_confirm: false,
            running: true,
            composing: false,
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

fn barrel_button_owns_gesture(input: &DesktopInputState) -> bool {
    matches!(
        input.active_pen_button,
        Some((
            _,
            PenButtonAction::PanCanvas
                | PenButtonAction::BrushResize
                | PenButtonAction::Eyedropper
                | PenButtonAction::Undo
        ))
    )
}

#[allow(clippy::too_many_arguments)]
fn apply_pen_button_down(
    button: u8,
    x: f32,
    y: f32,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
    pacer: &mut DesktopFramePacer,
) {
    release_pen_button_override(input, ctrl, vw, vh);
    let action = ctrl.pen_button_action(button);
    if matches!(
        action,
        PenButtonAction::Eyedropper | PenButtonAction::PanCanvas | PenButtonAction::BrushResize
    ) {
        input.panning = false;
        input.mouse_pan_active = false;
        input.rotating = false;
        input.scrub_zooming = false;
        input.eyedropper_active = false;
        input.mouse_eyedropper_active = false;
        ctrl.set_eyedropper_loupe(None);
        input.resizing_brush = false;
        ctrl.set_brush_resize_preview(None);
    }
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
            let current_tool = ctrl.tool();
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

fn apply_pen_button_up(
    button: u8,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
    pacer: &mut DesktopFramePacer,
) {
    if input.active_pen_button.is_some_and(|(b, _)| b == button) {
        release_pen_button_override(input, ctrl, vw, vh);
        pacer.request_redraw();
    }
}

fn finish_pen_ui_press(input: &mut DesktopInputState, pos: Pos2) {
    if input.pen_ui_button_down {
        input.pen_ui_button_down = false;
        let modifiers = current_egui_modifiers(
            input.alt_held,
            input.shift_held,
            input.ctrl_held,
            input.gui_held,
        );
        input.raw_egui_events.push(egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers,
        });
    }
}

fn cancel_egui_buttons(
    egui_ctx: &egui::Context,
    input: &mut DesktopInputState,
    buttons: &[egui::PointerButton],
) {
    if buttons.is_empty() {
        return;
    }
    egui_ctx.stop_dragging();
    let offscreen = Pos2::new(-100_000.0, -100_000.0);
    let release_pos = egui_ctx.pointer_latest_pos().unwrap_or(offscreen);
    let modifiers = current_egui_modifiers(
        input.alt_held,
        input.shift_held,
        input.ctrl_held,
        input.gui_held,
    );
    input
        .raw_egui_events
        .push(egui::Event::PointerMoved(offscreen));
    for &button in buttons {
        input.raw_egui_events.push(egui::Event::PointerButton {
            pos: release_pos,
            button,
            pressed: false,
            modifiers,
        });
    }
    input.raw_egui_events.push(egui::Event::PointerGone);
}

fn cancel_pen_ui_press(egui_ctx: &egui::Context, input: &mut DesktopInputState) {
    if input.pen_ui_button_down {
        input.pen_ui_button_down = false;
        cancel_egui_buttons(egui_ctx, input, &[egui::PointerButton::Primary]);
    }
}

fn cancel_egui_mouse_presses(egui_ctx: &egui::Context, input: &mut DesktopInputState) {
    let mut held = Vec::with_capacity(3);
    if core::mem::take(&mut input.mouse_left_pushed_to_egui) {
        held.push(egui::PointerButton::Primary);
    }
    if core::mem::take(&mut input.mouse_right_pushed_to_egui) {
        held.push(egui::PointerButton::Secondary);
    }
    if core::mem::take(&mut input.mouse_middle_pushed_to_egui) {
        held.push(egui::PointerButton::Middle);
    }
    cancel_egui_buttons(egui_ctx, input, &held);
}

#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
#[allow(clippy::too_many_arguments)]
fn reset_active_pen_state(
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
    vw: f32,
    vh: f32,
    now_ms: u64,
    preserve_held_buttons: bool,
    from_deactivation: bool,
) -> bool {
    let had_held_tip = input.raw_tip_in_contact
        || input.pointer_guard.pen_in_contact()
        || input.native_barrel_interrupted_pos.is_some()
        || input.sdl_barrel_interrupted_pos.is_some();
    cancel_pen_ui_press(egui_ctx, input);
    if preserve_held_buttons {
        input.tablet_buttons.suppress_held_until_release();
    } else {
        input.tablet_buttons.reset();
    }
    let ended = if from_deactivation {
        input.pointer_guard.on_pen_deactivated(now_ms)
    } else {
        input.pointer_guard.on_pen_proximity_out(now_ms)
    };
    if ended {
        end_primary_canvas_gesture(ctrl, input);
    }
    release_pen_button_override(input, ctrl, vw, vh);
    restore_pen_eraser_override(input, ctrl, vw, vh);
    input.pen_tilt_x = 0.0;
    input.pen_tilt_y = 0.0;
    input.pending_pen_down_sample = None;
    if from_deactivation {
        input.pending_wintab_mouse_downs = [None, None, None];
        input.last_wintab_tip_press = None;
        input.last_wintab_barrel_press = None;
    }
    input.last_native_hover_pos = None;
    input.sdl_barrel_interrupted_pos = None;
    input.native_barrel_interrupted_pos = None;
    input.raw_tip_in_contact = false;
    if preserve_held_buttons
        && from_deactivation
        && had_held_tip
        && input.tip_suppression == TipSuppressionMode::None
    {
        input.tip_suppression = TipSuppressionMode::UntilReleaseOrFreshContact;
    }
    ctrl.set_pen_tilt(0.0, 0.0);
    let _ = flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input);
    ended
}

#[cfg(target_os = "windows")]
fn reset_pen_for_driver_switch(
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
    vw: f32,
    vh: f32,
    now_ms: u64,
) {
    let had_held_tip = input.raw_tip_in_contact
        || input.pointer_guard.pen_in_contact()
        || input.native_barrel_interrupted_pos.is_some()
        || input.sdl_barrel_interrupted_pos.is_some();
    let _ = reset_active_pen_state(egui_ctx, ctrl, input, vw, vh, now_ms, true, true);
    input.tablet_buttons.suppress_held_on_driver_switch();
    if had_held_tip || input.tip_suppression != TipSuppressionMode::None {
        input.tip_suppression = TipSuppressionMode::UntilReleaseOrFreshContact;
    }
}

#[cfg(any(target_os = "windows", test))]
fn should_process_native_hover(
    last_hover: Option<[f32; 2]>,
    x: f32,
    y: f32,
    has_button_transitions: bool,
) -> bool {
    has_button_transitions || last_hover.is_none_or(|[lx, ly]| (x - lx).hypot(y - ly) >= 0.05)
}

fn clear_nav_gestures_on_key_up(
    input: &mut DesktopInputState,
    ctrl: &mut StudioController,
    released_space: bool,
) {
    let pen_panning = matches!(
        input.active_pen_button,
        Some((_, PenButtonAction::PanCanvas))
    );
    let pen_resizing = matches!(
        input.active_pen_button,
        Some((_, PenButtonAction::BrushResize))
    );
    if released_space {
        input.space_held = false;
        if !pen_panning && !input.mouse_pan_active {
            input.panning = false;
        }
        input.rotating = false;
        input.scrub_zooming = false;
    }
    if !input.alt_held {
        input.rotating = false;
        if input.resizing_brush && !pen_resizing {
            input.resizing_brush = false;
            ctrl.set_brush_resize_preview(None);
        }
    }
}

#[cfg(target_os = "windows")]
fn sync_wintab_barrel_suppression(
    windows_tablet: &WindowsTabletHost,
    ctrl: &StudioController,
    egui_ctx: &egui::Context,
    scale_factor: f32,
    canvas_rect: egui::Rect,
) {
    // Suppress identified Wintab barrel mouse emulation on canvas even when both side buttons are
    // mapped to Disabled (`PenButtonAction::None`) so emulated right/middle clicks cannot trigger
    // eyedropper or pan unexpectedly.
    let suppress = !ctrl.has_blocking_modal() && !egui_ctx.egui_is_using_pointer();
    let canvas_client_px = if canvas_rect.is_positive() {
        Some((
            (canvas_rect.min.x * scale_factor).round() as i32,
            (canvas_rect.min.y * scale_factor).round() as i32,
            (canvas_rect.max.x * scale_factor).round() as i32,
            (canvas_rect.max.y * scale_factor).round() as i32,
        ))
    } else {
        None
    };
    windows_tablet.set_wintab_barrel_suppression(suppress, canvas_client_px);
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

    let pen_panning = matches!(
        input.active_pen_button,
        Some((_, PenButtonAction::PanCanvas))
    );
    let pen_resizing = matches!(
        input.active_pen_button,
        Some((_, PenButtonAction::BrushResize))
    );

    if !input.alt_held && !pen_resizing {
        input.rotating = false;
        if input.resizing_brush {
            input.resizing_brush = false;
            ctrl.set_brush_resize_preview(None);
        }
    } else if !input.alt_held {
        input.rotating = false;
    }
    if !input.space_held && !pen_panning {
        input.panning = false;
        input.rotating = false;
        input.scrub_zooming = false;
    } else if !input.space_held {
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
        let released_space = prev.0 && !next.0;
        let mods = captured_mouse_modifiers(input);
        for slot in input.pending_wintab_mouse_downs.iter_mut().flatten() {
            slot.record_key_up(released_space, mods);
        }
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

fn captured_mouse_modifiers(input: &DesktopInputState) -> DeferredMouseModifiers {
    DeferredMouseModifiers {
        alt: input.alt_held,
        shift: input.shift_held,
        ctrl: input.ctrl_held,
        gui: input.gui_held,
        space: input.space_held,
    }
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
    let mods = captured_mouse_modifiers(input);
    begin_primary_canvas_gesture_with_modifiers(px, py, ts, pressure, vw, vh, mods, ctrl, input);
}

#[allow(clippy::too_many_arguments)]
fn begin_primary_canvas_gesture_with_modifiers(
    px: f32,
    py: f32,
    ts: f64,
    pressure: f32,
    vw: f32,
    vh: f32,
    mods: DeferredMouseModifiers,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) {
    if barrel_button_owns_gesture(input) {
        return;
    }
    if ctrl.has_blocking_modal() {
        return;
    }
    if ctrl.active_popover() != ActivePopover::None {
        ctrl.apply_action(StudioAction::ClosePopovers, vw, vh);
        return;
    }
    let tool = ctrl.active_tool();
    let marquee_selection = tool.is_marquee_selection_tool();
    if (mods.ctrl || mods.gui) && mods.alt {
        let start_radius = ctrl.view_model().brush_radius;
        input.resizing_brush = true;
        input.gesture_anchor = [px, py];
        input.gesture_start_value = start_radius;
        ctrl.set_brush_resize_preview(Some(([px, py], start_radius)));
    } else if (mods.ctrl || mods.gui) && mods.space {
        input.scrub_zooming = true;
        input.gesture_anchor = [px, py];
        input.last_pan_pos = [px, py];
    } else if mods.alt && mods.space {
        input.rotating = true;
        input.gesture_anchor = [px, py];
        input.last_pan_pos = [px, py];
        input.gesture_start_value = ctrl.view_model().rotation_rad;
    } else if mods.space {
        input.panning = true;
        input.last_pan_pos = [px, py];
    } else if mods.alt && !marquee_selection && tool != ActiveTool::VectorEdit {
        input.eyedropper_active = true;
        ctrl.apply_action(StudioAction::PickColorAtScreen(px, py), vw, vh);
    } else if mods.shift
        && matches!(
            tool,
            ActiveTool::Pen
                | ActiveTool::BinaryPen
                | ActiveTool::Pencil
                | ActiveTool::Marker
                | ActiveTool::Watercolor
                | ActiveTool::Airbrush
                | ActiveTool::Smudge
                | ActiveTool::Blur
                | ActiveTool::Eraser
        )
        && !ctrl.free_transform_active()
        && ctrl.hit_test_ruler_handle_screen(px, py).is_none()
    {
        ctrl.draw_straight_line_to(px, py, pressure, ts);
    } else {
        ctrl.begin_pointer(px, py, pressure, ts);
    }
    sync_nav_state(input, ctrl);
}

fn flush_pending_pen_start(
    start_pos: (f32, f32, f64),
    saved_sample: Option<(f32, f32, f32)>,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) {
    let (bx, by, bts) = start_pos;
    let start_pressure = if let Some((p, tx, ty)) = saved_sample {
        ctrl.set_pen_tilt(tx, ty);
        p
    } else {
        ctrl.mapped_pen_pressure()
    };
    begin_primary_canvas_gesture(bx, by, bts, start_pressure, vw, vh, ctrl, input);
    ctrl.set_pen_tilt(input.pen_tilt_x, input.pen_tilt_y);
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
            (input.gesture_start_value + (px - input.gesture_anchor[0]) * 0.35).clamp(0.5, 256.0);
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
    input.mouse_pan_active = false;
    input.mouse_eyedropper_active = false;
    input.rotating = false;
    ctrl.end_pointer();
    sync_nav_state(input, ctrl);
}

fn apply_deferred_mouse_key_up(
    ku: DeferredMouseKeyUp,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) {
    let prev_shift = input.shift_held;
    input.alt_held = ku.modifiers.alt;
    input.shift_held = ku.modifiers.shift;
    input.space_held = ku.modifiers.space;
    clear_nav_gestures_on_key_up(input, ctrl, ku.released_space);
    ctrl.set_shift_held(input.shift_held);
    if input.rotating && prev_shift != input.shift_held {
        let raw =
            input.gesture_start_value + (input.last_pan_pos[0] - input.gesture_anchor[0]) * 0.006;
        let snapped = snap_rotation_rad(raw, input.shift_held);
        ctrl.apply_action(StudioAction::SetRotation(snapped), vw, vh);
    }
    sync_nav_state(input, ctrl);
}

fn replay_deferred_left_canvas_gesture(
    pending: &PendingWintabMouseDown,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) {
    let saved_nav = (input.shift_held, input.alt_held, input.space_held);
    input.shift_held = pending.modifiers.shift;
    input.alt_held = pending.modifiers.alt;
    input.space_held = pending.modifiers.space;
    ctrl.set_shift_held(input.shift_held);
    ctrl.set_alt_held(input.alt_held);
    sync_nav_state(input, ctrl);
    begin_primary_canvas_gesture_with_modifiers(
        pending.x,
        pending.y,
        pending.ts_ms,
        0.85,
        vw,
        vh,
        pending.modifiers,
        ctrl,
        input,
    );
    let mut key_up_idx = 0usize;
    while key_up_idx < pending.buffered_key_ups.len()
        && pending.buffered_key_ups[key_up_idx].before_move_index == 0
    {
        apply_deferred_mouse_key_up(pending.buffered_key_ups[key_up_idx], vw, vh, ctrl, input);
        key_up_idx += 1;
    }
    for (move_idx, &(mx, my, mts)) in pending.buffered_moves.iter().enumerate() {
        handle_canvas_motion(mx, my, mts, 0.85, true, vw, vh, ctrl, input);
        while key_up_idx < pending.buffered_key_ups.len()
            && pending.buffered_key_ups[key_up_idx].before_move_index <= move_idx + 1
        {
            apply_deferred_mouse_key_up(pending.buffered_key_ups[key_up_idx], vw, vh, ctrl, input);
            key_up_idx += 1;
        }
    }
    while key_up_idx < pending.buffered_key_ups.len() {
        apply_deferred_mouse_key_up(pending.buffered_key_ups[key_up_idx], vw, vh, ctrl, input);
        key_up_idx += 1;
    }
    input.shift_held = saved_nav.0;
    input.alt_held = saved_nav.1;
    input.space_held = saved_nav.2;
    ctrl.set_shift_held(input.shift_held);
    ctrl.set_alt_held(input.alt_held);
    clear_nav_gestures_on_key_up(input, ctrl, !input.space_held);
    sync_nav_state(input, ctrl);
}

fn flush_pending_wintab_key_commands_if_ready(
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
) -> bool {
    if input.pending_wintab_key_commands.is_empty()
        || input.pending_wintab_mouse_downs.iter().any(Option::is_some)
    {
        return false;
    }
    let cmds = core::mem::take(&mut input.pending_wintab_key_commands);
    let mut ran = false;
    for key in cmds {
        if !ctrl.has_blocking_modal() || matches!(key, DeferredCanvasKey::Up(..)) {
            ran |= key.apply(ctrl, vw, vh, Some(&mut input.pending_psd_export_confirm));
        }
    }
    ran
}

#[allow(clippy::too_many_arguments)]
fn commit_pending_wintab_mouse_down(
    pending: PendingWintabMouseDown,
    sdl: &sdl3::Sdl,
    vw: f32,
    vh: f32,
    ctrl: &mut StudioController,
    pacer: &mut DesktopFramePacer,
    input: &mut DesktopInputState,
    now_ms: u64,
) {
    if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
        pacer.request_redraw();
    }
    let (egui_btn, pushed_flag) = match pending.button {
        WintabMouseButton::Left => (
            egui::PointerButton::Primary,
            &mut input.mouse_left_pushed_to_egui,
        ),
        WintabMouseButton::Right => (
            egui::PointerButton::Secondary,
            &mut input.mouse_right_pushed_to_egui,
        ),
        WintabMouseButton::Middle => (
            egui::PointerButton::Middle,
            &mut input.mouse_middle_pushed_to_egui,
        ),
    };
    *pushed_flag = true;
    let modifiers = current_egui_modifiers(
        pending.modifiers.alt,
        pending.modifiers.shift,
        pending.modifiers.ctrl,
        pending.modifiers.gui,
    );
    input.raw_egui_events.push(egui::Event::PointerButton {
        pos: Pos2::new(pending.x, pending.y),
        button: egui_btn,
        pressed: true,
        modifiers,
    });
    if !pending.canvas_eligible {
        for &(mx, my, _) in &pending.buffered_moves {
            input
                .raw_egui_events
                .push(egui::Event::PointerMoved(Pos2::new(mx, my)));
        }
    } else if ctrl.has_blocking_modal() {
        // Still forward the matching quick-release to egui below if buffered.
    } else if ctrl.active_popover() != ActivePopover::None {
        ctrl.apply_action(StudioAction::ClosePopovers, vw, vh);
    } else {
        let mut started_left_canvas = false;
        match pending.button {
            WintabMouseButton::Left => {
                input.pen_tilt_x = 0.0;
                input.pen_tilt_y = 0.0;
                ctrl.set_pen_tilt(0.0, 0.0);
                if input.pointer_guard.on_mouse_down(false, now_ms) {
                    started_left_canvas = true;
                    replay_deferred_left_canvas_gesture(&pending, vw, vh, ctrl, input);
                }
            }
            WintabMouseButton::Middle => {
                input.panning = true;
                input.mouse_pan_active = true;
                input.last_pan_pos = [pending.x, pending.y];
                sync_nav_state(input, ctrl);
                for &(mx, my, mts) in &pending.buffered_moves {
                    handle_canvas_motion(mx, my, mts, 0.85, false, vw, vh, ctrl, input);
                }
            }
            WintabMouseButton::Right => {
                input.eyedropper_active = true;
                input.mouse_eyedropper_active = true;
                sync_nav_state(input, ctrl);
                ctrl.apply_action(
                    StudioAction::PickColorAtScreen(pending.x, pending.y),
                    vw,
                    vh,
                );
                for &(mx, my, mts) in &pending.buffered_moves {
                    handle_canvas_motion(mx, my, mts, 0.85, false, vw, vh, ctrl, input);
                }
            }
        }
        if let Some((rx, ry, rel_mods)) = pending.pending_release {
            let rel_egui_mods =
                current_egui_modifiers(rel_mods.alt, rel_mods.shift, rel_mods.ctrl, rel_mods.gui);
            *match pending.button {
                WintabMouseButton::Left => &mut input.mouse_left_pushed_to_egui,
                WintabMouseButton::Right => &mut input.mouse_right_pushed_to_egui,
                WintabMouseButton::Middle => &mut input.mouse_middle_pushed_to_egui,
            } = false;
            input.raw_egui_events.push(egui::Event::PointerButton {
                pos: Pos2::new(rx, ry),
                button: egui_btn,
                pressed: false,
                modifiers: rel_egui_mods,
            });
            match pending.button {
                WintabMouseButton::Left if started_left_canvas => {
                    let _ = input.pointer_guard.on_mouse_up(false, now_ms);
                    end_primary_canvas_gesture(ctrl, input);
                }
                WintabMouseButton::Middle => {
                    input.mouse_pan_active = false;
                    input.panning = false;
                    sync_nav_state(input, ctrl);
                }
                WintabMouseButton::Right => {
                    input.mouse_eyedropper_active = false;
                    input.eyedropper_active = false;
                    ctrl.set_eyedropper_loupe(None);
                    sync_nav_state(input, ctrl);
                }
                _ => {}
            }
            return;
        }
    }
    if let Some((rx, ry, rel_mods)) = pending.pending_release {
        let rel_egui_mods =
            current_egui_modifiers(rel_mods.alt, rel_mods.shift, rel_mods.ctrl, rel_mods.gui);
        *match pending.button {
            WintabMouseButton::Left => &mut input.mouse_left_pushed_to_egui,
            WintabMouseButton::Right => &mut input.mouse_right_pushed_to_egui,
            WintabMouseButton::Middle => &mut input.mouse_middle_pushed_to_egui,
        } = false;
        input.raw_egui_events.push(egui::Event::PointerButton {
            pos: Pos2::new(rx, ry),
            button: egui_btn,
            pressed: false,
            modifiers: rel_egui_mods,
        });
    }
}

// TextEdit writes preedit directly into its buffer. Keep the displaced selection
// until commit so cancelling a composition cannot delete the user's original text.
#[derive(Default)]
struct ImeSelection {
    owner: Option<egui::Id>,
    selected: Option<String>,
    composing: bool,
}

impl ImeSelection {
    fn prepare(&mut self, ctx: &egui::Context, events: &mut [egui::Event]) {
        if self.owner != ctx.memory(|m| m.focused()) {
            *self = Self::default();
        }
        for event in events {
            match event {
                egui::Event::Ime(egui::ImeEvent::Preedit { text, .. }) if text.is_empty() => {
                    if self.composing {
                        if let Some(original) = self.selected.take() {
                            *event = egui::Event::Ime(egui::ImeEvent::Commit(original));
                        }
                    }
                    self.composing = false;
                }
                egui::Event::Ime(egui::ImeEvent::Preedit { .. }) => self.composing = true,
                egui::Event::Ime(egui::ImeEvent::Commit(_)) => *self = Self::default(),
                _ => {}
            }
        }
    }

    fn observe(&mut self, ctx: &egui::Context, out: &egui::PlatformOutput) {
        let Some(id) = ctx.memory(|m| m.focused()) else {
            *self = Self::default();
            return;
        };
        if self.owner != Some(id) {
            *self = Self {
                owner: Some(id),
                ..Default::default()
            };
        }
        if self.composing {
            return;
        }
        let selection = egui::TextEdit::load_state(ctx, id)
            .and_then(|state| state.cursor.char_range())
            .filter(|range| !range.is_empty());
        if selection.is_none() || out.ime.is_none() {
            self.selected = None;
        } else if let Some(text) = out.commands.iter().rev().find_map(|cmd| match cmd {
            egui::OutputCommand::TextSelectionSettled(text) => Some(text),
            _ => None,
        }) {
            self.selected = Some(text.clone());
        }
    }
}

fn push_egui_text(events: &mut Vec<egui::Event>, composing: bool, text: String) {
    // SDL Win32 sends an empty preedit immediately before GCS_RESULTSTR.
    let cleared = matches!(events.last(),Some(egui::Event::Ime(egui::ImeEvent::Preedit{text,..})) if text.is_empty());
    if cleared {
        events.pop();
    }
    events.push(if composing || cleared {
        egui::Event::Ime(egui::ImeEvent::Commit(text))
    } else {
        egui::Event::Text(text)
    });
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
    metrics: DisplayMetrics,
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    pacer: &mut DesktopFramePacer,
    input: &mut DesktopInputState,
    capturing_shortcut: &mut Option<KeyCommand>,
    open_menu_mnemonic: &mut Option<TopMenuMnemonic>,
    canvas_rect: egui::Rect,
    now_ms: u64,
    suppress_sdl_pen: bool,
    defer_wintab_mouse_down: bool,
) {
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
            } else {
                ctrl.request_autosave_if_dirty();
            }
            pacer.request_redraw();
        }
        Event::Window {
            win_event: WindowEvent::Minimized,
            ..
        } => {
            ctrl.request_autosave_if_dirty();
            pacer.on_minimized();
        }
        Event::Window {
            win_event: visibility @ (WindowEvent::Hidden | WindowEvent::Occluded),
            ..
        } => {
            if matches!(visibility, WindowEvent::Hidden) {
                ctrl.request_autosave_if_dirty();
            }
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
            if std::mem::take(&mut input.composing) {
                if egui_ctx.egui_wants_keyboard_input() {
                    input
                        .raw_egui_events
                        .push(egui::Event::Ime(egui::ImeEvent::Preedit {
                            text: String::new(),
                            active_range_chars: None,
                        }));
                } else if ctrl.is_text_editing() {
                    ctrl.apply_action(
                        StudioAction::TextEditPreedit {
                            text: String::new(),
                            start: 0,
                            length: 0,
                        },
                        vw,
                        vh,
                    );
                }
            }
            input.space_held = false;
            input.alt_held = false;
            input.shift_held = false;
            input.ctrl_held = false;
            input.gui_held = false;
            input.panning = false;
            input.mouse_pan_active = false;
            input.rotating = false;
            input.eyedropper_active = false;
            input.mouse_eyedropper_active = false;
            input.resizing_brush = false;
            input.scrub_zooming = false;
            input.window_focused = false;
            let had_held_tip = input.raw_tip_in_contact
                || input.pointer_guard.pen_in_contact()
                || input.native_barrel_interrupted_pos.is_some()
                || input.sdl_barrel_interrupted_pos.is_some();
            input.sdl_barrel_interrupted_pos = None;
            input.native_barrel_interrupted_pos = None;
            input.raw_tip_in_contact = false;
            if had_held_tip && input.tip_suppression == TipSuppressionMode::None {
                input.tip_suppression = TipSuppressionMode::UntilReleaseOrFreshContact;
            }
            input.pending_wintab_mouse_downs = [None, None, None];
            input.last_wintab_tip_press = None;
            input.last_wintab_barrel_press = None;
            input.pointer_guard.on_focus_lost();
            input.tablet_buttons.suppress_held_until_release();
            cancel_pen_ui_press(egui_ctx, input);
            cancel_egui_mouse_presses(egui_ctx, input);
            ctrl.set_shift_held(false);
            ctrl.set_brush_resize_preview(None);
            ctrl.set_eyedropper_loupe(None);
            if ctrl.active_tool() == ActiveTool::LassoFill {
                ctrl.cancel_selection_drag();
            }
            ctrl.end_pointer();
            ctrl.request_autosave_if_dirty();
            release_pen_button_override(input, ctrl, vw, vh);
            restore_pen_eraser_override(input, ctrl, vw, vh);
            input.pen_tilt_x = 0.0;
            input.pen_tilt_y = 0.0;
            input.pending_pen_down_sample = None;
            ctrl.set_pen_tilt(0.0, 0.0);
            let _ = flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input);
            ctrl.release_spring_tool();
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
            input.window_focused = true;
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
            timestamp,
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
            if kc == Keycode::Space && !wants_kb && !ctrl.is_text_editing() {
                if !repeat && ctrl.has_active_ai_animation() {
                    ctrl.apply_action(StudioAction::ProposalSkipInkingAnimation, vw, vh);
                    pacer.request_redraw();
                }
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

            if input.composing && (wants_kb || ctrl.is_text_editing()) {
                return;
            }
            if wants_kb && cmd_or_ctrl && !alt && matches!(kc, Keycode::C | Keycode::X | Keycode::V)
            {
                if !repeat {
                    let event = match kc {
                        Keycode::C => Some(egui::Event::Copy),
                        Keycode::X => Some(egui::Event::Cut),
                        _ => sdl
                            .video()
                            .ok()
                            .and_then(|v| v.clipboard().clipboard_text().ok())
                            .filter(|t| !t.is_empty())
                            .map(|t| {
                                egui::Event::Paste(
                                    saier_studio::os_clipboard::normalize_clipboard_text(&t),
                                )
                            }),
                    };
                    input.raw_egui_events.extend(event);
                    pacer.request_redraw();
                }
                return;
            }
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
            if !ctrl.is_text_editing() || wants_kb {
                if let Some(egui_key) = sdl_keycode_to_egui_key(kc) {
                    input.raw_egui_events.push(egui::Event::Key {
                        key: egui_key,
                        physical_key: None,
                        pressed: true,
                        repeat,
                        modifiers,
                    });
                }
            }

            if ctrl.has_blocking_modal() {
                if kc == Keycode::Escape && !cmd_or_ctrl && !shift && !alt && !repeat {
                    ctrl.apply_action(StudioAction::CancelQuit, vw, vh);
                    ctrl.apply_action(StudioAction::CancelCloseTab, vw, vh);
                    if ctrl.is_psd_export_confirm_open() {
                        ctrl.set_psd_export_confirm_open(false);
                        input.pending_psd_export_confirm = false;
                        input.dismiss_psd_export_confirm = true;
                    }
                    pacer.request_redraw();
                }
            } else if ctrl.is_text_editing() && !wants_kb {
                let mut handled = false;
                if kc == Keycode::Escape && !cmd_or_ctrl && !shift && !alt && !repeat {
                    ctrl.apply_action(StudioAction::CommitTextEdit, vw, vh);
                    handled = true;
                } else if matches!(kc, Keycode::Return | Keycode::KpEnter) && !alt {
                    if cmd_or_ctrl {
                        if !repeat {
                            ctrl.apply_action(StudioAction::CommitTextEdit, vw, vh);
                        }
                    } else {
                        ctrl.apply_action(
                            StudioAction::TextEditKey(TextEditKeyAction::Enter),
                            vw,
                            vh,
                        );
                    }
                    handled = true;
                } else if kc == Keycode::Backspace && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::Backspace),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if kc == Keycode::Delete && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(StudioAction::TextEditKey(TextEditKeyAction::Delete), vw, vh);
                    handled = true;
                } else if kc == Keycode::Left && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::Left { extend: shift }),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if kc == Keycode::Right && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::Right { extend: shift }),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if kc == Keycode::Up && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::Up { extend: shift }),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if kc == Keycode::Down && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::Down { extend: shift }),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if kc == Keycode::Home && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::Home { extend: shift }),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if kc == Keycode::End && !cmd_or_ctrl && !alt {
                    ctrl.apply_action(
                        StudioAction::TextEditKey(TextEditKeyAction::End { extend: shift }),
                        vw,
                        vh,
                    );
                    handled = true;
                } else if cmd_or_ctrl && !alt {
                    match kc {
                        Keycode::A => {
                            ctrl.apply_action(
                                StudioAction::TextEditKey(TextEditKeyAction::SelectAll),
                                vw,
                                vh,
                            );
                            handled = true;
                        }
                        Keycode::C => {
                            if let Some(sel) = ctrl.text_edit_selected_text() {
                                if let Ok(video) = sdl.video() {
                                    let _ = video.clipboard().set_clipboard_text(&sel);
                                }
                            }
                            handled = true;
                        }
                        Keycode::X => {
                            if let Some(sel) = ctrl.text_edit_selected_text() {
                                if sdl
                                    .video()
                                    .is_ok_and(|v| v.clipboard().set_clipboard_text(&sel).is_ok())
                                {
                                    let _ = ctrl.text_edit_cut_selected_text();
                                }
                            }
                            handled = true;
                        }
                        Keycode::V => {
                            if let Ok(video) = sdl.video() {
                                if let Ok(clip) = video.clipboard().clipboard_text() {
                                    if !clip.is_empty() {
                                        ctrl.apply_action(
                                            StudioAction::TextEditInsert(clip),
                                            vw,
                                            vh,
                                        );
                                    }
                                }
                            }
                            handled = true;
                        }
                        Keycode::Z => {
                            if !repeat {
                                ctrl.apply_action(StudioAction::CommitTextEdit, vw, vh);
                                let act = if shift {
                                    StudioAction::Redo
                                } else {
                                    StudioAction::Undo
                                };
                                ctrl.apply_action(act, vw, vh);
                            }
                            handled = true;
                        }
                        Keycode::Y => {
                            if !repeat {
                                ctrl.apply_action(StudioAction::CommitTextEdit, vw, vh);
                                ctrl.apply_action(StudioAction::Redo, vw, vh);
                            }
                            handled = true;
                        }
                        _ => {}
                    }
                }
                if handled {
                    pacer.request_redraw();
                }
            } else if !wants_kb {
                if !repeat && kc == Keycode::Escape && ctrl.selection_drag_active() {
                    ctrl.apply_action(StudioAction::CancelSelectionDrag, vw, vh);
                    pacer.request_redraw();
                } else if let Some(code) = sdl_keycode_to_name(kc) {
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
                            let key = if repeat {
                                DeferredCanvasKey::Repeat(cmd)
                            } else {
                                DeferredCanvasKey::Down(chord, timestamp / 1_000_000)
                            };
                            if input.pending_wintab_mouse_downs.iter().any(Option::is_some) {
                                if input.pending_wintab_key_commands.len() < 64 {
                                    input.pending_wintab_key_commands.push(key);
                                }
                            } else if key.apply(
                                ctrl,
                                vw,
                                vh,
                                Some(&mut input.pending_psd_export_confirm),
                            ) {
                                pacer.request_redraw();
                            }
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
            timestamp,
            ..
        } => {
            let prev_nav = (
                input.space_held,
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            input.alt_held = keymod.intersects(Mod::LALTMOD | Mod::RALTMOD)
                && !matches!(kc, Keycode::LAlt | Keycode::RAlt);
            clear_nav_gestures_on_key_up(input, ctrl, kc == Keycode::Space);
            input.shift_held = keymod.intersects(Mod::LSHIFTMOD | Mod::RSHIFTMOD)
                && !matches!(kc, Keycode::LShift | Keycode::RShift);
            input.ctrl_held = keymod.intersects(Mod::LCTRLMOD | Mod::RCTRLMOD)
                && !matches!(kc, Keycode::LCtrl | Keycode::RCtrl);
            input.gui_held = keymod.intersects(Mod::LGUIMOD | Mod::RGUIMOD)
                && !matches!(kc, Keycode::LGui | Keycode::RGui);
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
                || kc == Keycode::Space
            {
                let mods = captured_mouse_modifiers(input);
                for slot in input.pending_wintab_mouse_downs.iter_mut().flatten() {
                    slot.record_key_up(kc == Keycode::Space, mods);
                }
            }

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

            if let Some(code) = sdl_keycode_to_name(kc) {
                let key = DeferredCanvasKey::Up(code, timestamp / 1_000_000);
                if input.pending_wintab_mouse_downs.iter().any(Option::is_some) {
                    // Releases belong after the deferred pointer gesture and any queued key-down.
                    input.pending_wintab_key_commands.push(key);
                } else if key.apply(ctrl, vw, vh, Some(&mut input.pending_psd_export_confirm)) {
                    pacer.request_redraw();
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
            clear_nav_gestures_on_key_up(input, ctrl, false);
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
                let mods = captured_mouse_modifiers(input);
                for slot in input.pending_wintab_mouse_downs.iter_mut().flatten() {
                    slot.record_key_up(false, mods);
                }
                pacer.request_redraw();
            }
        }
        Event::TextEditing {
            text,
            start,
            length,
            ..
        } => {
            input.composing = !text.is_empty();
            if egui_ctx.egui_wants_keyboard_input() {
                let n = text.chars().count();
                let active_range_chars = (start >= 0).then(|| {
                    let a = (start as usize).min(n);
                    a..(a + length.max(0) as usize).min(n)
                });
                input
                    .raw_egui_events
                    .push(egui::Event::Ime(egui::ImeEvent::Preedit {
                        text,
                        active_range_chars,
                    }));
            } else if ctrl.is_text_editing() {
                ctrl.apply_action(
                    StudioAction::TextEditPreedit {
                        text,
                        start,
                        length,
                    },
                    vw,
                    vh,
                );
            }
            pacer.request_redraw();
        }
        Event::TextInput { text, .. } => {
            let composing = std::mem::take(&mut input.composing);
            if !text.is_empty() {
                if ctrl.is_text_editing() && !egui_ctx.egui_wants_keyboard_input() {
                    ctrl.apply_action(StudioAction::TextEditInsert(text), vw, vh);
                } else {
                    push_egui_text(&mut input.raw_egui_events, composing, text);
                }
                pacer.request_redraw();
            }
        }
        Event::PenAxis { .. }
        | Event::PenDown { .. }
        | Event::PenMotion { .. }
        | Event::PenUp { .. }
        | Event::PenButtonDown { .. }
        | Event::PenButtonUp { .. }
        | Event::PenProximityOut { .. }
            if suppress_sdl_pen => {}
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
            input.raw_tip_in_contact = true;
            input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()] = None;
            if flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input) {
                pacer.request_redraw();
            }
            input.tip_suppression = TipSuppressionMode::None;
            let allow_canvas_start = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            if barrel_button_owns_gesture(input) {
                let ts = (timestamp as f64) / 1_000_000.0;
                let action =
                    input
                        .pointer_guard
                        .on_pen_down(x, y, ts, now_ms, vw, vh, canvas_bounds, false);
                if action.end_mouse_first {
                    end_primary_canvas_gesture(ctrl, input);
                }
                input.sdl_barrel_interrupted_pos = Some([x, y]);
                cancel_pen_ui_press(egui_ctx, input);
                if action.accept_cursor_pos {
                    ctrl.set_cursor_pos(Some([x, y]));
                    input
                        .raw_egui_events
                        .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                }
            } else {
                if eraser && allow_canvas_start {
                    if input.pen_eraser_override_prev_tool.is_none() {
                        let current_tool = ctrl.tool();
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
                    if !allow_canvas_start {
                        let modifiers = current_egui_modifiers(
                            input.alt_held,
                            input.shift_held,
                            input.ctrl_held,
                            input.gui_held,
                        );
                        input.raw_egui_events.push(egui::Event::PointerButton {
                            pos: Pos2::new(x, y),
                            button: egui::PointerButton::Primary,
                            pressed: true,
                            modifiers,
                        });
                        input.pen_ui_button_down = true;
                    }
                }
            }
        }
        Event::PenMotion {
            timestamp, x, y, ..
        } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let barrel_owns = barrel_button_owns_gesture(input);
            let allow_canvas_start = !barrel_owns
                && !ctrl.has_blocking_modal()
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
                    let effective_allow_draw = allow_draw && !barrel_owns;
                    if effective_allow_draw
                        || (!barrel_owns && begin_pos.is_some())
                        || now_ms.saturating_sub(input.last_hover_trace_ms) >= 16
                    {
                        if !effective_allow_draw && (barrel_owns || begin_pos.is_none()) {
                            input.last_hover_trace_ms = now_ms;
                        }
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("PenMotion"),
                            x,
                            y,
                            pressure: ctrl.pen_pressure(),
                            flags: Cow::Borrowed(if effective_allow_draw {
                                "draw"
                            } else {
                                "hover"
                            }),
                            outcome: Cow::Borrowed(if !barrel_owns && begin_pos.is_some() {
                                "flushed_start"
                            } else {
                                "accepted"
                            }),
                        });
                    }
                    let mut suppress_post_barrel_resume = false;
                    if barrel_owns {
                        input.sdl_barrel_interrupted_pos = if input.pointer_guard.pen_in_contact() {
                            Some([x, y])
                        } else {
                            None
                        };
                    } else if let Some((bx, by, bts)) = begin_pos {
                        input.sdl_barrel_interrupted_pos = None;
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
                    } else if let Some(anchor) = input.sdl_barrel_interrupted_pos {
                        let in_canvas =
                            canvas_rect.is_positive() && canvas_rect.contains(Pos2::new(x, y));
                        if !input.pointer_guard.pen_in_contact() || ctrl.is_drawing() {
                            input.sdl_barrel_interrupted_pos = None;
                        } else {
                            let (next_pos, suppress) = resolve_post_barrel_contact(
                                Some(anchor),
                                x,
                                y,
                                true,
                                allow_canvas_start && in_canvas,
                            );
                            input.sdl_barrel_interrupted_pos = next_pos;
                            suppress_post_barrel_resume = suppress;
                            if !suppress && allow_canvas_start && in_canvas {
                                if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                                    pacer.request_redraw();
                                }
                                begin_primary_canvas_gesture(
                                    x,
                                    y,
                                    ts,
                                    ctrl.mapped_pen_pressure(),
                                    vw,
                                    vh,
                                    ctrl,
                                    input,
                                );
                            }
                        }
                    }
                    let effective_allow_draw = effective_allow_draw && !suppress_post_barrel_resume;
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
                            effective_allow_draw,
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
            input.sdl_barrel_interrupted_pos = None;
            input.raw_tip_in_contact = false;
            input.tip_suppression = TipSuppressionMode::None;
            if barrel_button_owns_gesture(input) {
                if input.pointer_guard.pen_in_contact() {
                    let _ = input.pointer_guard.on_pen_up(now_ms);
                } else {
                    input.pointer_guard.note_pen_activity(now_ms);
                }
                cancel_pen_ui_press(egui_ctx, input);
            } else {
                finish_pen_ui_press(input, Pos2::new(x, y));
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
            }
            restore_pen_eraser_override(input, ctrl, vw, vh);
        }
        Event::PenButtonDown { button, x, y, .. } => {
            let (x, y) = metrics.window_to_logical(x, y);
            let allow_canvas_start = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            let in_canvas = canvas_rect.is_positive() && canvas_rect.contains(Pos2::new(x, y));
            let action = ctrl.pen_button_action(button);
            if input.pointer_guard.pen_in_contact()
                || (allow_canvas_start && in_canvas && action != PenButtonAction::None)
            {
                input.pointer_guard.note_pen_activity(now_ms);
            }
            if allow_canvas_start && in_canvas {
                if input.pointer_guard.pen_in_contact()
                    && matches!(
                        action,
                        PenButtonAction::PanCanvas
                            | PenButtonAction::BrushResize
                            | PenButtonAction::Eyedropper
                            | PenButtonAction::Undo
                    )
                {
                    cancel_pen_ui_press(egui_ctx, input);
                    let _ = input.pointer_guard.take_pending_pen_down();
                    end_primary_canvas_gesture(ctrl, input);
                    input.sdl_barrel_interrupted_pos = Some([x, y]);
                }
                apply_pen_button_down(button, x, y, vw, vh, ctrl, input, pacer);
            }
        }
        Event::PenButtonUp { button, .. } => {
            if input.active_pen_button.is_some() || input.pointer_guard.pen_in_contact() {
                input.pointer_guard.note_pen_activity(now_ms);
            }
            apply_pen_button_up(button, vw, vh, ctrl, input, pacer);
        }
        Event::PenProximityOut { .. } => {
            cancel_pen_ui_press(egui_ctx, input);
            input.sdl_barrel_interrupted_pos = None;
            input.raw_tip_in_contact = false;
            input.tip_suppression = TipSuppressionMode::None;
            input.tablet_buttons.reset();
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
            input.pending_pen_down_sample = None;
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
            let ts = (timestamp as f64) / 1_000_000.0;
            let (accept_cursor_and_nav, allow_draw) =
                input.pointer_guard.on_mouse_motion(from_pen, now_ms);
            if !accept_cursor_and_nav {
                if (from_pen || input.pointer_guard.pen_in_contact())
                    && input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()]
                        .as_ref()
                        .is_some_and(|p| p.canvas_eligible)
                {
                    input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()] = None;
                }
                if !from_pen {
                    for slot in 0..3 {
                        if input.pending_wintab_mouse_downs[slot]
                            .as_ref()
                            .is_some_and(|p| !p.canvas_eligible)
                        {
                            if input.pending_wintab_mouse_downs[slot]
                                .as_ref()
                                .is_some_and(|p| p.should_flush_on_motion(x, y, now_ms))
                            {
                                if let Some(pending) = input.pending_wintab_mouse_downs[slot].take()
                                {
                                    commit_pending_wintab_mouse_down(
                                        pending, sdl, vw, vh, ctrl, pacer, input, now_ms,
                                    );
                                }
                            } else if let Some(pending) =
                                input.pending_wintab_mouse_downs[slot].as_mut()
                            {
                                pending.push_motion(x, y, ts);
                            }
                        }
                    }
                }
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
                if egui_ctx.is_pointer_over_egui()
                    || input.mouse_left_pushed_to_egui
                    || input.mouse_right_pushed_to_egui
                    || input.mouse_middle_pushed_to_egui
                {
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
                let mut committed_left_pending = false;
                for slot in 0..3 {
                    if input.pending_wintab_mouse_downs[slot].is_some() && !from_pen {
                        if input.pending_wintab_mouse_downs[slot]
                            .as_ref()
                            .is_some_and(|p| p.should_flush_on_motion(x, y, now_ms))
                        {
                            if let Some(pending) = input.pending_wintab_mouse_downs[slot].take() {
                                if pending.button == WintabMouseButton::Left {
                                    committed_left_pending = true;
                                }
                                commit_pending_wintab_mouse_down(
                                    pending, sdl, vw, vh, ctrl, pacer, input, now_ms,
                                );
                            }
                        } else if let Some(pending) =
                            input.pending_wintab_mouse_downs[slot].as_mut()
                        {
                            pending.push_motion(x, y, ts);
                        }
                    }
                }
                input
                    .raw_egui_events
                    .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                let motion_allow_draw = (allow_draw
                    || (committed_left_pending
                        && input.pointer_guard.on_mouse_motion(from_pen, now_ms).1))
                    && input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()].is_none();
                handle_canvas_motion(x, y, ts, 0.85, motion_allow_draw, vw, vh, ctrl, input);
            }
            if flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input) {
                pacer.request_redraw();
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
            let over_canvas = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            let wbtn = match mouse_btn {
                MouseButton::Left => Some(WintabMouseButton::Left),
                MouseButton::Right => Some(WintabMouseButton::Right),
                MouseButton::Middle => Some(WintabMouseButton::Middle),
                _ => None,
            };
            if defer_wintab_mouse_down && !from_pen {
                if let Some(wb) = wbtn {
                    if input.pending_wintab_mouse_downs[wb.index()]
                        .as_ref()
                        .is_some_and(|p| p.pending_release.is_some())
                    {
                        if let Some(prev) = input.pending_wintab_mouse_downs[wb.index()].take() {
                            if !(prev.button == WintabMouseButton::Left
                                && prev.canvas_eligible
                                && (input.pointer_guard.is_mouse_shadowed(false, now_ms)
                                    || barrel_button_owns_gesture(input)))
                            {
                                commit_pending_wintab_mouse_down(
                                    prev, sdl, vw, vh, ctrl, pacer, input, now_ms,
                                );
                            }
                            if flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input) {
                                pacer.request_redraw();
                            }
                        }
                    }
                    let ts = (timestamp as f64) / 1_000_000.0;
                    if wb == WintabMouseButton::Left
                        && mouse_press_matches_recent_wintab_barrel(
                            input.last_wintab_tip_press,
                            x,
                            y,
                            now_ms,
                        )
                    {
                        input.last_wintab_tip_press = None;
                        return;
                    }
                    if wb == WintabMouseButton::Left
                        && over_canvas
                        && ctrl.active_popover() == ActivePopover::None
                        && (input.pointer_guard.is_mouse_shadowed(false, now_ms)
                            || barrel_button_owns_gesture(input))
                    {
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("MouseDown"),
                            x,
                            y,
                            pressure: 0.85,
                            flags: Cow::Borrowed("left"),
                            outcome: Cow::Borrowed("pen_shadowed"),
                        });
                        return;
                    }
                    if matches!(wb, WintabMouseButton::Right | WintabMouseButton::Middle)
                        && over_canvas
                        && ctrl.active_popover() == ActivePopover::None
                        && mouse_press_matches_recent_wintab_barrel(
                            input.last_wintab_barrel_press,
                            x,
                            y,
                            now_ms,
                        )
                    {
                        input.last_wintab_barrel_press = None;
                        return;
                    }
                    if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                        pacer.request_redraw();
                    }
                    let mods = captured_mouse_modifiers(input);
                    input.pending_wintab_mouse_downs[wb.index()] = Some(
                        PendingWintabMouseDown::new(wb, x, y, ts, now_ms, over_canvas)
                            .with_modifiers(mods),
                    );
                    if wb == WintabMouseButton::Left && over_canvas {
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("MouseDown"),
                            x,
                            y,
                            pressure: 0.85,
                            flags: Cow::Borrowed("left"),
                            outcome: Cow::Borrowed("deferred_wintab"),
                        });
                    }
                    return;
                }
            }
            let btn = match mouse_btn {
                MouseButton::Left => Some(egui::PointerButton::Primary),
                MouseButton::Right => Some(egui::PointerButton::Secondary),
                MouseButton::Middle => Some(egui::PointerButton::Middle),
                _ => None,
            };
            let suppress_egui_primary = from_pen;
            let suppress_pen_mouse_buttons = from_pen && input.active_pen_button.is_some();
            let modifiers = current_egui_modifiers(
                input.alt_held,
                input.shift_held,
                input.ctrl_held,
                input.gui_held,
            );
            if let Some(b) = btn {
                let forward_to_egui = match b {
                    egui::PointerButton::Primary => !suppress_egui_primary,
                    egui::PointerButton::Secondary | egui::PointerButton::Middle => {
                        !suppress_pen_mouse_buttons
                    }
                    _ => true,
                };
                if forward_to_egui {
                    match b {
                        egui::PointerButton::Primary => input.mouse_left_pushed_to_egui = true,
                        egui::PointerButton::Secondary => input.mouse_right_pushed_to_egui = true,
                        egui::PointerButton::Middle => input.mouse_middle_pushed_to_egui = true,
                        _ => {}
                    }
                    input.raw_egui_events.push(egui::Event::PointerButton {
                        pos: Pos2::new(x, y),
                        button: b,
                        pressed: true,
                        modifiers,
                    });
                }
            }
            if over_canvas {
                if ctrl.active_popover() != ActivePopover::None {
                    ctrl.apply_action(StudioAction::ClosePopovers, vw, vh);
                } else if suppress_pen_mouse_buttons
                    && matches!(mouse_btn, MouseButton::Right | MouseButton::Middle)
                {
                    // Suppress synthesized or Wintab-emulated mouse buttons for handled pen switches.
                } else if mouse_btn == MouseButton::Middle {
                    input.panning = true;
                    input.mouse_pan_active = true;
                    input.last_pan_pos = [x, y];
                    sync_nav_state(input, ctrl);
                } else if mouse_btn == MouseButton::Right {
                    input.eyedropper_active = true;
                    input.mouse_eyedropper_active = true;
                    sync_nav_state(input, ctrl);
                    ctrl.apply_action(StudioAction::PickColorAtScreen(x, y), vw, vh);
                } else if mouse_btn == MouseButton::Left {
                    if input.pointer_guard.on_mouse_down(from_pen, now_ms) {
                        let ts = (timestamp as f64) / 1_000_000.0;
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
            let suppress_pen_mouse_buttons = from_pen && input.active_pen_button.is_some();
            let wbtn = match mouse_btn {
                MouseButton::Left => Some(WintabMouseButton::Left),
                MouseButton::Right => Some(WintabMouseButton::Right),
                MouseButton::Middle => Some(WintabMouseButton::Middle),
                _ => None,
            };
            let mut left_accepted: Option<bool> = None;
            if let Some(wb) = wbtn {
                if defer_wintab_mouse_down
                    && !from_pen
                    && input.pending_wintab_mouse_downs[wb.index()]
                        .as_ref()
                        .is_some_and(|p| !p.is_expired(now_ms))
                {
                    if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                        pacer.request_redraw();
                    }
                    let rel_mods = captured_mouse_modifiers(input);
                    if let Some(pending) = input.pending_wintab_mouse_downs[wb.index()].as_mut() {
                        pending.record_release(x, y, rel_mods);
                    }
                    return;
                }
                if let Some(pending) = input.pending_wintab_mouse_downs[wb.index()].take() {
                    match wb {
                        WintabMouseButton::Left => {
                            if !pending.canvas_eligible
                                || !input.pointer_guard.is_mouse_shadowed(from_pen, now_ms)
                                || ctrl.active_popover() != ActivePopover::None
                            {
                                commit_pending_wintab_mouse_down(
                                    pending, sdl, vw, vh, ctrl, pacer, input, now_ms,
                                );
                            }
                            left_accepted = Some(input.pointer_guard.on_mouse_up(from_pen, now_ms));
                        }
                        WintabMouseButton::Right | WintabMouseButton::Middle => {
                            if !suppress_pen_mouse_buttons {
                                commit_pending_wintab_mouse_down(
                                    pending, sdl, vw, vh, ctrl, pacer, input, now_ms,
                                );
                            }
                        }
                    }
                }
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
                let forward_release_to_egui = match b {
                    egui::PointerButton::Primary => {
                        core::mem::take(&mut input.mouse_left_pushed_to_egui)
                    }
                    egui::PointerButton::Secondary => {
                        core::mem::take(&mut input.mouse_right_pushed_to_egui)
                    }
                    egui::PointerButton::Middle => {
                        core::mem::take(&mut input.mouse_middle_pushed_to_egui)
                    }
                    _ => true,
                };
                if forward_release_to_egui {
                    input.raw_egui_events.push(egui::Event::PointerButton {
                        pos: Pos2::new(x, y),
                        button: b,
                        pressed: false,
                        modifiers,
                    });
                }
            }
            if mouse_btn == MouseButton::Middle && input.mouse_pan_active {
                input.mouse_pan_active = false;
                input.panning = false;
                sync_nav_state(input, ctrl);
            } else if mouse_btn == MouseButton::Right && input.mouse_eyedropper_active {
                input.mouse_eyedropper_active = false;
                input.eyedropper_active = false;
                ctrl.set_eyedropper_loupe(None);
                sync_nav_state(input, ctrl);
            } else if suppress_pen_mouse_buttons
                && matches!(mouse_btn, MouseButton::Right | MouseButton::Middle)
            {
                // Suppress synthesized or Wintab-emulated mouse releases for handled pen switches.
            } else if mouse_btn == MouseButton::Middle && !barrel_button_owns_gesture(input) {
                input.panning = false;
                sync_nav_state(input, ctrl);
            } else if mouse_btn == MouseButton::Right
                && input.eyedropper_active
                && !barrel_button_owns_gesture(input)
            {
                input.eyedropper_active = false;
                ctrl.set_eyedropper_loupe(None);
                sync_nav_state(input, ctrl);
            } else if mouse_btn == MouseButton::Left {
                let accepted = left_accepted
                    .unwrap_or_else(|| input.pointer_guard.on_mouse_up(from_pen, now_ms));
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
            if flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input) {
                pacer.request_redraw();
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

struct NativeDialogOwnerGuard;

impl Drop for NativeDialogOwnerGuard {
    fn drop(&mut self) {
        saier_studio::native_dialog::set_native_dialog_owner_hwnd(0);
        saier_studio::os_clipboard::set_clipboard_owner_hwnd(0);
    }
}

pub fn run(initial_file: Option<PathBuf>) -> Result<(), Box<dyn std::error::Error>> {
    let single_instance_host = if cfg!(target_os = "windows")
        && std::env::var_os("SAIER_ALLOW_MULTI_INSTANCE").is_none()
    {
        match saier_studio::single_instance::SingleInstanceHost::try_acquire_or_forward_default(
            initial_file.as_deref(),
        ) {
            saier_studio::single_instance::SingleInstanceAcquire::Primary(host) => Some(host),
            saier_studio::single_instance::SingleInstanceAcquire::ForwardedToPrimary => {
                return Ok(());
            }
        }
    } else {
        None
    };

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
    #[cfg(windows)]
    {
        // SDL owns IMM/TSF candidate UI. We render only inline composition.
        sdl3::hint::set("SDL_IME_IMPLEMENTED_UI", "composition");
        sdl3::hint::set("SDL_MOUSE_DPI_SCALE_CURSORS", "0");
    }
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
    let hwnd_usize: usize = {
        use wgpu::rwh::{HasWindowHandle, RawWindowHandle};
        window
            .window_handle()
            .ok()
            .and_then(|h| match h.as_raw() {
                RawWindowHandle::Win32(win32) => Some(win32.hwnd.get() as usize),
                _ => None,
            })
            .unwrap_or(0)
    };
    saier_studio::native_dialog::set_native_dialog_owner_hwnd(hwnd_usize);
    saier_studio::os_clipboard::set_clipboard_owner_hwnd(hwnd_usize);
    let _native_dialog_owner_guard = NativeDialogOwnerGuard;
    let single_instance_wake_type: u32 = if let Some(ref host) = single_instance_host {
        let wake_type = unsafe { sdl3::sys::events::SDL_RegisterEvents(1) };
        if wake_type != 0 {
            host.set_wake_callback(move || unsafe {
                let mut sdl_ev: sdl3::sys::events::SDL_Event = core::mem::zeroed();
                sdl_ev.r#type = wake_type;
                sdl_ev.user.r#type = wake_type;
                let _ = sdl3::sys::events::SDL_PushEvent(&raw mut sdl_ev);
            });
        }
        wake_type
    } else {
        0
    };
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
    ctrl.set_os_clipboard_enabled(cfg!(target_os = "windows"));
    ctrl.set_output_color_space(saier_gpu::surface_output_color_space(&surface_config));
    ctrl.set_gpu_engine(gpu.clone());
    ctrl.set_gpu_live_stroke_enabled(true);
    ctrl.init_desktop_session_with_options(initial_file.is_some());
    #[cfg(target_os = "windows")]
    let mut windows_tablet = WindowsTabletHost::attach(&window, ctrl.stylus_backend());
    #[cfg(target_os = "windows")]
    {
        let info = windows_tablet.runtime_info();
        ctrl.set_stylus_runtime_info(info.clone());
        record_stylus_info(info);
    }
    #[cfg(not(target_os = "windows"))]
    {
        let info = StylusRuntimeInfo::for_current_platform(ctrl.stylus_backend());
        ctrl.set_stylus_runtime_info(info.clone());
        record_stylus_info(info);
    }
    #[cfg(target_os = "windows")]
    let mut last_stylus_pref = ctrl.stylus_backend();
    #[cfg(target_os = "windows")]
    let mut last_stylus_info_sync = Instant::now();
    #[cfg(target_os = "windows")]
    let mut last_synced_stylus_info = windows_tablet.runtime_info();
    #[cfg(target_os = "windows")]
    let mut tablet_events: Vec<WindowsTabletEvent> = Vec::with_capacity(64);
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
            StudioAction::OpenExternalFile(path),
            init_metrics.logical_w,
            init_metrics.logical_h,
        );
    }
    ctrl.refresh_layer_thumbnails();
    ctrl.refresh_navigator_thumbnail();
    ctrl.refresh_bridge_export_cache();

    let mut ui_state = UiRuntimeState::default();
    ui_state.left_dock_width = ctrl.left_dock_width_pref();
    ui_state.right_dock_width = ctrl.right_dock_width_pref();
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
    let mut sdl_text_input_active = false;
    let mut ime_selection = ImeSelection::default();
    let mut last_ime_rect: Option<[i32; 4]> = None;
    let mut prev_frame_was_continuous = false;
    let start_instant = Instant::now();
    let mut prev_frame_instant = start_instant;
    let mut last_thumb_refresh = start_instant;
    let mut last_autosave = start_instant;
    let mut bridge_poll_counter = 0u32;

    while input.running && !ctrl.should_quit() {
        #[cfg(target_os = "windows")]
        if sync_windows_stylus_preference(
            &window,
            &mut windows_tablet,
            &mut tablet_events,
            &mut last_stylus_pref,
            &mut last_synced_stylus_info,
            &mut last_stylus_info_sync,
            &egui_ctx,
            &mut ctrl,
            &mut input,
            start_instant.elapsed().as_millis() as u64,
        ) {
            pacer.request_redraw();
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
            || ctrl.ai_cleanup_running()
            || ctrl.has_active_ai_animation()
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

        let want_text_input = egui_ctx.egui_wants_keyboard_input() || ctrl.is_text_editing();
        if want_text_input != sdl_text_input_active {
            sdl_text_input_active = want_text_input;
            unsafe {
                if want_text_input {
                    let _ = sdl3::sys::keyboard::SDL_StartTextInput(window.raw());
                } else {
                    let _ = sdl3::sys::keyboard::SDL_StopTextInput(window.raw());
                }
            }
            if !want_text_input {
                input.composing = false;
                last_ime_rect = None;
            }
        }
        let mut had_events = false;
        let mut waited_for_idle = false;
        let first_event =
            if let Some(mut wait) = pacer.event_wait_timeout(Instant::now(), continuously_active) {
                if (ctrl.is_bridge_running() || ctrl.has_pending_update_job())
                    && !pacer.is_occluded()
                    && !pacer.is_minimized()
                {
                    wait = wait.min(Duration::from_millis(80));
                }
                if let Some(rem_ms) = input
                    .pending_wintab_mouse_downs
                    .iter()
                    .flatten()
                    .map(|p| {
                        p.remaining_wait_ms(start_instant.elapsed().as_millis() as u64)
                            .max(1)
                    })
                    .min()
                {
                    wait = wait.min(Duration::from_millis(rem_ms));
                }
                waited_for_idle = true;
                event_pump.wait_event_timeout(wait)
            } else {
                None
            };
        const EVENT_DRAIN_BUDGET: Duration = Duration::from_millis(12);
        let mut cached_metrics = query_window_metrics(&window);
        let drain_start = Instant::now();
        let mut drained_events = 0u32;
        let mut drain_truncated = false;
        for event in first_event.into_iter().chain(event_pump.poll_iter()) {
            let now_ms = start_instant.elapsed().as_millis() as u64;
            drained_events = drained_events.saturating_add(1);
            if single_instance_wake_type != 0 {
                if let Event::User { type_, .. } = event {
                    if type_ == single_instance_wake_type {
                        had_events = true;
                        continue;
                    }
                }
            }
            #[cfg(target_os = "windows")]
            if let Event::User {
                type_, code, data1, ..
            } = event
            {
                let wake_type = windows_tablet.wake_event_type();
                if wake_type != 0 && type_ == wake_type {
                    let seq =
                        crate::windows_tablet::WindowsTabletHost::decode_wake_seq(code, data1);
                    if dispatch_windows_tablet_events(
                        Some(seq),
                        &mut windows_tablet,
                        &mut tablet_events,
                        &mut last_synced_stylus_info,
                        &sdl,
                        cached_metrics,
                        &egui_ctx,
                        &mut ctrl,
                        &mut pacer,
                        &mut input,
                        ui_state.last_canvas_rect,
                        now_ms,
                    ) {
                        had_events = true;
                    }
                    let drain_active = ctrl.is_drawing()
                        || continuously_active
                        || input.panning
                        || input.rotating
                        || input.scrub_zooming
                        || input.resizing_brush;
                    if drained_events >= 8
                        && drain_active
                        && drain_start.elapsed() >= EVENT_DRAIN_BUDGET
                    {
                        drain_truncated = true;
                        pacer.request_redraw();
                        break;
                    }
                    continue;
                }
            }
            let refreshes_metrics = matches!(
                event,
                Event::Window {
                    win_event: WindowEvent::Resized(_, _)
                        | WindowEvent::PixelSizeChanged(_, _)
                        | WindowEvent::DisplayChanged(_)
                        | WindowEvent::Moved(_, _)
                        | WindowEvent::Restored
                        | WindowEvent::Maximized
                        | WindowEvent::Shown,
                    ..
                } | Event::Display {
                    display_event: DisplayEvent::ContentScaleChanged,
                    ..
                }
            ) || matches!(
                event,
                Event::Unknown { type_, .. }
                    if type_ == sdl3::sys::events::SDL_EVENT_WINDOW_DISPLAY_SCALE_CHANGED.0
            );
            if refreshes_metrics {
                cached_metrics = query_window_metrics(&window);
            }
            #[cfg(target_os = "windows")]
            let (suppress_sdl_pen, defer_wintab_mouse_down) = {
                sync_wintab_barrel_suppression(
                    &windows_tablet,
                    &ctrl,
                    &egui_ctx,
                    cached_metrics.scale_factor,
                    ui_state.last_canvas_rect,
                );
                (
                    windows_tablet.is_consuming_pen_input(),
                    windows_tablet.active_driver() == ActiveStylusDriver::Wintab,
                )
            };
            #[cfg(not(target_os = "windows"))]
            let (suppress_sdl_pen, defer_wintab_mouse_down) = (false, false);
            if suppress_sdl_pen
                && matches!(
                    event,
                    Event::PenAxis { .. }
                        | Event::PenDown { .. }
                        | Event::PenMotion { .. }
                        | Event::PenUp { .. }
                        | Event::PenButtonDown { .. }
                        | Event::PenButtonUp { .. }
                        | Event::PenProximityOut { .. }
                )
            {
                let drain_active = ctrl.is_drawing()
                    || continuously_active
                    || input.panning
                    || input.rotating
                    || input.scrub_zooming
                    || input.resizing_brush;
                if drained_events >= 8
                    && drain_active
                    && drain_start.elapsed() >= EVENT_DRAIN_BUDGET
                {
                    drain_truncated = true;
                    pacer.request_redraw();
                    break;
                }
                continue;
            }
            had_events = true;
            handle_sdl_event(
                event,
                &sdl,
                cached_metrics,
                &egui_ctx,
                &mut ctrl,
                &mut pacer,
                &mut input,
                &mut ui_state.capturing_shortcut,
                &mut ui_state.open_menu_mnemonic,
                ui_state.last_canvas_rect,
                now_ms,
                suppress_sdl_pen,
                defer_wintab_mouse_down,
            );
            let drain_active = ctrl.is_drawing()
                || continuously_active
                || input.panning
                || input.rotating
                || input.scrub_zooming
                || input.resizing_brush;
            if drained_events >= 8 && drain_active && drain_start.elapsed() >= EVENT_DRAIN_BUDGET {
                drain_truncated = true;
                pacer.request_redraw();
                break;
            }
        }
        if let Some(ref host) = single_instance_host {
            let metrics = query_window_metrics(&window);
            while let Some(msg) = host.try_recv() {
                for path in msg.paths {
                    ctrl.apply_action(
                        StudioAction::OpenExternalFile(path),
                        metrics.logical_w,
                        metrics.logical_h,
                    );
                }
                if msg.activate {
                    let _ = window.restore();
                    let _ = window.raise();
                    if hwnd_usize != 0 {
                        saier_studio::single_instance::bring_hwnd_to_foreground(hwnd_usize);
                    }
                }
                pacer.request_redraw();
                had_events = true;
            }
        }
        #[cfg(target_os = "windows")]
        {
            let metrics = query_window_metrics(&window);
            let now_ms = start_instant.elapsed().as_millis() as u64;
            if !drain_truncated
                && dispatch_windows_tablet_events(
                    None,
                    &mut windows_tablet,
                    &mut tablet_events,
                    &mut last_synced_stylus_info,
                    &sdl,
                    metrics,
                    &egui_ctx,
                    &mut ctrl,
                    &mut pacer,
                    &mut input,
                    ui_state.last_canvas_rect,
                    now_ms,
                )
            {
                had_events = true;
            }
            let current_pref = ctrl.stylus_backend();
            if current_pref != last_stylus_pref {
                if sync_windows_stylus_preference(
                    &window,
                    &mut windows_tablet,
                    &mut tablet_events,
                    &mut last_stylus_pref,
                    &mut last_synced_stylus_info,
                    &mut last_stylus_info_sync,
                    &egui_ctx,
                    &mut ctrl,
                    &mut input,
                    now_ms,
                ) {
                    pacer.request_redraw();
                }
            } else if last_stylus_info_sync.elapsed() >= Duration::from_millis(250) {
                let _ = windows_tablet.poll_wintab_recovery();
                let info = windows_tablet.runtime_info();
                if info.active_driver != last_synced_stylus_info.active_driver
                    || info.wintab_dll_loaded != last_synced_stylus_info.wintab_dll_loaded
                    || info.device_name != last_synced_stylus_info.device_name
                    || info.max_pressure != last_synced_stylus_info.max_pressure
                    || info.supports_tilt != last_synced_stylus_info.supports_tilt
                    || info.supports_rotation != last_synced_stylus_info.supports_rotation
                    || info.reported_rate_hz != last_synced_stylus_info.reported_rate_hz
                    || info.ink_feedback_suppressed
                        != last_synced_stylus_info.ink_feedback_suppressed
                    || info.fallback_reason != last_synced_stylus_info.fallback_reason
                    || (info.measured_rate_hz - last_synced_stylus_info.measured_rate_hz).abs()
                        >= 5.0
                {
                    if info.active_driver != last_synced_stylus_info.active_driver {
                        reset_pen_for_driver_switch(
                            &egui_ctx,
                            &mut ctrl,
                            &mut input,
                            metrics.logical_w,
                            metrics.logical_h,
                            now_ms,
                        );
                        windows_tablet.discard_events_not_from_driver(info.active_driver);
                    }
                    last_synced_stylus_info = info.clone();
                    ctrl.set_stylus_runtime_info(info.clone());
                    record_stylus_info(info);
                    pacer.request_redraw();
                }
                last_stylus_info_sync = Instant::now();
            }
        }
        let pending_menu_cmds = native_menu.drain_commands();
        if !pending_menu_cmds.is_empty() && !ctrl.has_blocking_modal() {
            let m = query_window_metrics(&window);
            let menu_vm = ctrl.view_model_for_frame(false);
            for cmd in pending_menu_cmds {
                if let Some(act) = resolve_menu_command(cmd, &menu_vm, &mut ui_state) {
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
        if !drain_truncated {
            if reconcile_live_modifiers(&sdl, &mut input, &mut ctrl, loop_now_ms) {
                pacer.request_redraw();
            }
            if let Some((px, py, pts)) = input.pointer_guard.take_pending_pen_down() {
                let m = query_window_metrics(&window);
                let saved = input.pending_pen_down_sample.take();
                flush_pending_pen_start(
                    (px, py, pts),
                    saved,
                    m.logical_w,
                    m.logical_h,
                    &mut ctrl,
                    &mut input,
                );
                pacer.request_redraw();
            } else {
                input.pending_pen_down_sample = None;
            }
            for slot in 0..3 {
                if input.pending_wintab_mouse_downs[slot]
                    .as_ref()
                    .is_some_and(|p| p.is_expired(loop_now_ms))
                {
                    if let Some(pending) = input.pending_wintab_mouse_downs[slot].take() {
                        if !(pending.button == WintabMouseButton::Left
                            && pending.canvas_eligible
                            && input.pointer_guard.pen_in_contact())
                        {
                            let m = query_window_metrics(&window);
                            commit_pending_wintab_mouse_down(
                                pending,
                                &sdl,
                                m.logical_w,
                                m.logical_h,
                                &mut ctrl,
                                &mut pacer,
                                &mut input,
                                loop_now_ms,
                            );
                            pacer.request_redraw();
                        }
                    }
                }
            }
        }
        if !input.pending_wintab_key_commands.is_empty()
            && !input.pending_wintab_mouse_downs.iter().any(Option::is_some)
        {
            let m = query_window_metrics(&window);
            if flush_pending_wintab_key_commands_if_ready(
                m.logical_w,
                m.logical_h,
                &mut ctrl,
                &mut input,
            ) {
                had_events = true;
                pacer.request_redraw();
            }
        }
        bridge_poll_counter = bridge_poll_counter.wrapping_add(1);
        if (!ctrl.is_drawing() || bridge_poll_counter.is_multiple_of(16))
            && (ctrl.poll_bridge() || ctrl.poll_background_jobs())
        {
            had_events = true;
            pacer.request_redraw();
        }
        if last_autosave.elapsed() >= Duration::from_secs(30) {
            ctrl.request_autosave_if_dirty();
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
            || ctrl.ai_cleanup_running()
            || ctrl.has_active_ai_animation()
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
        if ctrl.tick_inking_preview(dt_secs) {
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
            if ctrl.is_replay_mode() {
                // Layers do not change during replay; avoid rebuilding layer thumbnails and bridge
                // export caches on every frame and throttle navigator/UI sync.
                if last_thumb_refresh.elapsed() >= Duration::from_millis(250) {
                    ctrl.refresh_navigator_thumbnail();
                    sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
                    ctrl.thumbnails_dirty = false;
                    last_thumb_refresh = Instant::now();
                }
            } else {
                ctrl.refresh_layer_thumbnails();
                ctrl.refresh_navigator_thumbnail();
                ctrl.refresh_bridge_export_cache_if_needed();
                sync_ui_textures(&egui_ctx, &mut ui_state, &ctrl);
                ctrl.thumbnails_dirty = false;
                last_thumb_refresh = Instant::now();
            }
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
            let (pw, ph) = frame.overview_size();
            if let Some(rgba) = ctrl.composite_proposal_rgba_for_size(pw, ph) {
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
        let cursor_scale = if cfg!(windows) { scale_factor } else { 1. };
        if want_hw_ring {
            let spec = ctrl.brush_cursor_spec_at_scale(cursor_scale);
            ui_state.hw_brush_ring_active = cursor_mgr.set_brush_ring(spec);
            if !ui_state.hw_brush_ring_active {
                cursor_mgr.set(StudioCursor::BrushPrecision, cursor_scale);
            }
        } else {
            ui_state.hw_brush_ring_active = false;
        }

        ctrl.flush_selection_contours_if_dirty();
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
            && !ctrl.has_active_ai_animation()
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
            ime_selection.prepare(&egui_ctx, &mut input.raw_egui_events);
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
            if core::mem::take(&mut input.dismiss_psd_export_confirm) {
                ui_state.pending_psd_export_confirm = false;
            }
            if core::mem::take(&mut input.pending_psd_export_confirm) {
                ui_state.pending_psd_export_confirm = true;
            }
            let mut pending_actions = Vec::new();
            let mut full_output = egui_ctx.run_ui(raw_input, |ui| {
                pending_actions = render_ui(ui, &vm, &mut ui_state);
            });
            ctrl.set_psd_export_confirm_open(ui_state.pending_psd_export_confirm);
            if !ui_state.hw_brush_ring_active {
                let desired_cursor = resolved_cursor.unwrap_or_else(|| {
                    egui_cursor_to_studio(full_output.platform_output.cursor_icon)
                });
                cursor_mgr.set(desired_cursor, cursor_scale);
            }

            let had_pending = !pending_actions.is_empty();
            for act in pending_actions {
                ctrl.apply_action(act, vw, vh);
            }
            native_menu.set_shortcut_suppression(
                egui_ctx.egui_wants_keyboard_input()
                    || ctrl.is_text_editing()
                    || ctrl.has_blocking_modal(),
                ui_state.capturing_shortcut.is_some(),
            );
            if ctrl.should_quit() {
                input.running = false;
            }

            ime_selection.observe(&egui_ctx, &full_output.platform_output);
            for command in &full_output.platform_output.commands {
                if let egui::OutputCommand::CopyText(text) = command {
                    let _ = video.clipboard().set_clipboard_text(text);
                }
            }
            let ppp = full_output.pixels_per_point;
            let area = if let Some(ime) = &full_output.platform_output.ime {
                if ime.should_interrupt_composition && input.composing {
                    unsafe {
                        sdl3::sys::keyboard::SDL_ClearComposition(window.raw());
                    }
                    input.composing = false;
                    ime_selection = ImeSelection::default();
                }
                let r = ime.cursor_rect;
                Some([r.min.x, r.min.y, r.width(), r.height()].map(|v| v * ppp / scale_factor))
            } else if !egui_ctx.egui_wants_keyboard_input() {
                ctrl.text_edit_ime_rect_screen()
            } else {
                None
            };
            if let Some(rect) = area.map(|r| metrics.ime_area(r)) {
                if last_ime_rect != Some(rect) {
                    let [x, y, w, h] = rect;
                    let r = sdl3::sys::rect::SDL_Rect { x, y, w, h };
                    if unsafe { sdl3::sys::keyboard::SDL_SetTextInputArea(window.raw(), &r, 0) } {
                        last_ime_rect = Some(rect);
                    }
                }
            } else {
                last_ime_rect = None;
            }

            let jobs = egui_ctx.tessellate(full_output.shapes, ppp);
            let can_cache_ui = (ui_state.hw_brush_ring_active || !pointer_over_canvas)
                && !ctrl.is_drawing()
                && !input.shift_held
                && vm.straight_line_preview_screen.is_none()
                && !vm.has_selection
                && !vm.free_transform_active
                && vm.text_edit_overlay.is_none()
                && !vm.replay_mode
                && !ui_state.pending_psd_export_confirm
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

        frame.set_color_management(ctrl.gpu_color_management());
        frame.set_clear_color_srgb(ctrl.themes().active().clear_color_srgb_f32());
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
        #[cfg(target_os = "windows")]
        sync_wintab_barrel_suppression(
            &windows_tablet,
            &ctrl,
            &egui_ctx,
            ppp,
            ui_state.last_canvas_rect,
        );

        let view = frame.create_view();
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("saier-studio-frame"),
            });

        if !live_dabs.is_empty() {
            let (pinned_tip, live_dual_tip) = ctrl.resolve_live_stroke_tips();
            let live_texture = ctrl.resolve_live_stroke_texture();
            let effective_live_tip = pinned_tip.or(live_tip);
            frame.set_live_brush_assets_with_dual_tip(
                &gpu.device,
                &gpu.queue,
                effective_live_tip.as_ref(),
                live_texture.as_ref(),
                live_dual_tip.as_ref(),
            );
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
            || ctrl.ai_cleanup_running()
            || ctrl.has_active_ai_animation()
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
    let pending_installer = ctrl.take_pending_update_installer();

    drop(egui_renderer);
    drop(present);
    drop(ctrl);
    drop(gpu);
    drop(surface);
    drop(window);
    drop(single_instance_host);

    if let Some(installer_path) = pending_installer {
        let _ = saier_studio::updater::launch_downloaded_update(&installer_path);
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
        Keycode::Return | Keycode::KpEnter => Some(egui::Key::Enter),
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

#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
fn sync_windows_stylus_preference(
    window: &sdl3::video::Window,
    windows_tablet: &mut crate::windows_tablet::WindowsTabletHost,
    tablet_events: &mut Vec<WindowsTabletEvent>,
    last_stylus_pref: &mut saier_studio::prefs::StylusBackendPref,
    last_synced_stylus_info: &mut saier_studio::stylus_backend::StylusRuntimeInfo,
    last_stylus_info_sync: &mut Instant,
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    input: &mut DesktopInputState,
    now_ms: u64,
) -> bool {
    let current_pref = ctrl.stylus_backend();
    if current_pref == *last_stylus_pref {
        return false;
    }
    *last_stylus_pref = current_pref;
    let prev_driver = last_synced_stylus_info.active_driver;
    windows_tablet.set_preference(current_pref);
    let info = windows_tablet.runtime_info();
    let driver_changed = info.active_driver != prev_driver;
    if driver_changed {
        let metrics = query_window_metrics(window);
        reset_pen_for_driver_switch(
            egui_ctx,
            ctrl,
            input,
            metrics.logical_w,
            metrics.logical_h,
            now_ms,
        );
        tablet_events.clear();
        windows_tablet.discard_events_not_from_driver(info.active_driver);
    }
    *last_synced_stylus_info = info.clone();
    ctrl.set_stylus_runtime_info(info.clone());
    record_stylus_info(info);
    *last_stylus_info_sync = Instant::now();
    driver_changed
}

#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
fn dispatch_windows_tablet_events(
    max_seq: Option<u64>,
    windows_tablet: &mut crate::windows_tablet::WindowsTabletHost,
    tablet_events: &mut Vec<WindowsTabletEvent>,
    last_synced_stylus_info: &mut saier_studio::stylus_backend::StylusRuntimeInfo,
    sdl: &sdl3::Sdl,
    metrics: DisplayMetrics,
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    pacer: &mut DesktopFramePacer,
    input: &mut DesktopInputState,
    canvas_rect: egui::Rect,
    now_ms: u64,
) -> bool {
    tablet_events.clear();
    let drained_count = windows_tablet.drain_events_up_to(max_seq, tablet_events);
    if !input.window_focused {
        if drained_count > 0
            && tablet_events
                .drain(..)
                .any(|ev| matches!(ev, WindowsTabletEvent::DeviceChanged))
        {
            windows_tablet.handle_device_or_display_change();
            let info = windows_tablet.runtime_info();
            if info.active_driver != last_synced_stylus_info.active_driver {
                reset_pen_for_driver_switch(
                    egui_ctx,
                    ctrl,
                    input,
                    metrics.logical_w,
                    metrics.logical_h,
                    now_ms,
                );
                windows_tablet.discard_events_not_from_driver(info.active_driver);
            }
            *last_synced_stylus_info = info.clone();
            ctrl.set_stylus_runtime_info(info.clone());
            record_stylus_info(info);
            pacer.request_redraw();
        }
        tablet_events.clear();
        return false;
    }
    let expected_driver = windows_tablet.active_driver();
    let mut any_changed = false;
    if expected_driver != last_synced_stylus_info.active_driver {
        reset_pen_for_driver_switch(
            egui_ctx,
            ctrl,
            input,
            metrics.logical_w,
            metrics.logical_h,
            now_ms,
        );
        windows_tablet.discard_events_not_from_driver(expected_driver);
        tablet_events.retain(|ev| ev.keep_for_driver(expected_driver));
        let info = windows_tablet.runtime_info();
        *last_synced_stylus_info = info.clone();
        ctrl.set_stylus_runtime_info(info.clone());
        record_stylus_info(info);
        pacer.request_redraw();
        any_changed = true;
    }
    if drained_count == 0 && !any_changed {
        return false;
    }

    let client_origin = windows_tablet.client_origin_px();
    let mut device_changed = false;
    for tev in tablet_events.drain(..) {
        match tev {
            WindowsTabletEvent::DeviceChanged => {
                device_changed = true;
            }
            WindowsTabletEvent::Sample { driver, .. }
            | WindowsTabletEvent::Proximity { driver, .. }
                if driver != expected_driver => {}
            WindowsTabletEvent::Deactivated { driver: Some(d) }
            | WindowsTabletEvent::QueueOverflowed { driver: Some(d) }
                if d != expected_driver => {}
            other => {
                if handle_windows_tablet_event(
                    other,
                    sdl,
                    metrics,
                    client_origin,
                    egui_ctx,
                    ctrl,
                    pacer,
                    input,
                    canvas_rect,
                    now_ms,
                ) {
                    any_changed = true;
                }
            }
        }
    }
    if device_changed {
        windows_tablet.handle_device_or_display_change();
        let info = windows_tablet.runtime_info();
        if info.active_driver != last_synced_stylus_info.active_driver {
            reset_pen_for_driver_switch(
                egui_ctx,
                ctrl,
                input,
                metrics.logical_w,
                metrics.logical_h,
                now_ms,
            );
            windows_tablet.discard_events_not_from_driver(info.active_driver);
        }
        *last_synced_stylus_info = info.clone();
        ctrl.set_stylus_runtime_info(info.clone());
        record_stylus_info(info);
        any_changed = true;
    }
    if any_changed {
        pacer.request_redraw();
    }
    if flush_pending_wintab_key_commands_if_ready(metrics.logical_w, metrics.logical_h, ctrl, input)
    {
        any_changed = true;
        pacer.request_redraw();
    }
    any_changed
}

#[cfg(target_os = "windows")]
#[allow(clippy::too_many_arguments)]
fn handle_windows_tablet_event(
    event: WindowsTabletEvent,
    sdl: &sdl3::Sdl,
    metrics: DisplayMetrics,
    client_origin: (i32, i32),
    egui_ctx: &egui::Context,
    ctrl: &mut StudioController,
    pacer: &mut DesktopFramePacer,
    input: &mut DesktopInputState,
    canvas_rect: egui::Rect,
    now_ms: u64,
) -> bool {
    let vw = metrics.logical_w;
    let vh = metrics.logical_h;
    let canvas_bounds = to_rect_bounds(canvas_rect);

    match event {
        WindowsTabletEvent::DeviceChanged => false,
        WindowsTabletEvent::Deactivated { .. } => {
            let had_stylus = input.active_pen_button.is_some()
                || input.pen_eraser_override_prev_tool.is_some()
                || input.pen_button_eraser_prev_tool.is_some()
                || input.last_native_hover_pos.is_some()
                || input.pen_ui_button_down
                || input.pending_pen_down_sample.is_some()
                || input.pointer_guard.pen_in_contact();
            let ended = reset_active_pen_state(egui_ctx, ctrl, input, vw, vh, now_ms, true, true);
            if had_stylus || ended {
                record_input_event(InputTraceEntry {
                    t_ms: now_ms,
                    kind: Cow::Borrowed("WinPenDeactivated"),
                    x: 0.0,
                    y: 0.0,
                    pressure: 0.0,
                    flags: Cow::Borrowed(""),
                    outcome: Cow::Borrowed(if ended {
                        "deactivated_reset_stroke"
                    } else {
                        "deactivated_reset"
                    }),
                });
                true
            } else {
                false
            }
        }
        WindowsTabletEvent::QueueOverflowed { .. } => {
            let ended = reset_active_pen_state(egui_ctx, ctrl, input, vw, vh, now_ms, true, true);
            input.tablet_buttons.suppress_held_on_driver_switch();
            // Even if the last delivered sample before overflow was hover, the pen-down edge could
            // have been dropped inside the overflowed batch; require a release or fresh contact.
            input.tip_suppression = TipSuppressionMode::UntilReleaseOrFreshContact;
            record_input_event(InputTraceEntry {
                t_ms: now_ms,
                kind: Cow::Borrowed("WinPenOverflow"),
                x: 0.0,
                y: 0.0,
                pressure: 0.0,
                flags: Cow::Borrowed(""),
                outcome: Cow::Borrowed(if ended {
                    "queue_overflow_reset_stroke"
                } else {
                    "queue_overflow_reset"
                }),
            });
            true
        }
        WindowsTabletEvent::Proximity { in_range, .. } => {
            if in_range {
                if input.pointer_guard.active_source() != ActivePointerSource::Mouse
                    && !input.pending_wintab_mouse_downs.iter().any(Option::is_some)
                {
                    input.pointer_guard.note_pen_activity(now_ms);
                }
            } else {
                input.tip_suppression = TipSuppressionMode::None;
                let ended =
                    reset_active_pen_state(egui_ctx, ctrl, input, vw, vh, now_ms, false, false);
                record_input_event(InputTraceEntry {
                    t_ms: now_ms,
                    kind: Cow::Borrowed("WinPenProxOut"),
                    x: 0.0,
                    y: 0.0,
                    pressure: 0.0,
                    flags: Cow::Borrowed(""),
                    outcome: Cow::Borrowed(if ended { "ended_stroke" } else { "cleared" }),
                });
            }
            true
        }
        WindowsTabletEvent::Sample {
            screen_x,
            screen_y,
            client_origin_px,
            scale_factor,
            pressure,
            tilt_x_deg,
            tilt_y_deg,
            in_contact,
            fresh_contact_start,
            eraser,
            buttons,
            timestamp_ms,
            driver,
            ..
        } => {
            let (x, y) = sample_screen_px_to_logical(
                screen_x,
                screen_y,
                client_origin_px,
                scale_factor,
                client_origin,
                metrics.scale_factor,
            );
            let prev_raw_tip = input.raw_tip_in_contact;
            input.raw_tip_in_contact = in_contact;
            if driver == ActiveStylusDriver::Wintab
                && in_contact
                && (!prev_raw_tip || fresh_contact_start)
            {
                input.last_wintab_tip_press = Some((x, y, now_ms));
            }
            if in_contact
                && input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()]
                    .as_ref()
                    .is_some_and(|p| wintab_sample_matches_pending_mouse(p, x, y, now_ms))
            {
                input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()] = None;
                input.last_wintab_tip_press = None;
                let _ = flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input);
            }
            let (next_tip_suppression, suppress_tip) = step_driver_switch_tip_suppression(
                input.tip_suppression,
                in_contact,
                fresh_contact_start,
            );
            input.tip_suppression = next_tip_suppression;
            if suppress_tip {
                let suppressed_transitions = input.tablet_buttons.update(buttons);
                if suppressed_transitions.iter().any(|t| t.pressed) {
                    if driver == ActiveStylusDriver::Wintab {
                        input.last_wintab_barrel_press = Some((x, y, now_ms));
                    }
                    for wb in [WintabMouseButton::Right, WintabMouseButton::Middle] {
                        if input.pending_wintab_mouse_downs[wb.index()]
                            .as_ref()
                            .is_some_and(|p| {
                                p.canvas_eligible
                                    && wintab_sample_matches_pending_mouse(p, x, y, now_ms)
                            })
                        {
                            input.pending_wintab_mouse_downs[wb.index()] = None;
                            input.last_wintab_barrel_press = None;
                        }
                    }
                    let _ = flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input);
                }
                ctrl.set_pen_pressure(pressure);
                input.pen_tilt_x = tilt_x_deg;
                input.pen_tilt_y = tilt_y_deg;
                ctrl.set_pen_tilt(tilt_x_deg, tilt_y_deg);
                ctrl.set_cursor_pos(Some([x, y]));
                input
                    .raw_egui_events
                    .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                return true;
            }
            let allow_canvas_start = !ctrl.has_blocking_modal()
                && !egui_ctx.egui_wants_pointer_input()
                && !is_pos_over_egui(egui_ctx, Pos2::new(x, y), canvas_rect);
            let in_canvas = canvas_rect.is_positive() && canvas_rect.contains(Pos2::new(x, y));

            let mut was_in_contact = input.pointer_guard.pen_in_contact();
            let is_tip_release = was_in_contact && !in_contact;
            let defer_eraser_button_up = is_tip_release
                && matches!(
                    input.active_pen_button,
                    Some((_, PenButtonAction::ToggleEraser))
                );
            let tool_before_buttons = ctrl.tool();
            let button_transitions = input.tablet_buttons.update(buttons);
            if button_transitions.iter().any(|t| t.pressed) {
                if driver == ActiveStylusDriver::Wintab {
                    input.last_wintab_barrel_press = Some((x, y, now_ms));
                }
                for wb in [WintabMouseButton::Right, WintabMouseButton::Middle] {
                    if input.pending_wintab_mouse_downs[wb.index()]
                        .as_ref()
                        .is_some_and(|p| {
                            p.canvas_eligible
                                && wintab_sample_matches_pending_mouse(p, x, y, now_ms)
                        })
                    {
                        input.pending_wintab_mouse_downs[wb.index()] = None;
                        input.last_wintab_barrel_press = None;
                    }
                }
                let _ = flush_pending_wintab_key_commands_if_ready(vw, vh, ctrl, input);
            }
            if !defer_eraser_button_up {
                for transition in &button_transitions {
                    if !transition.pressed {
                        apply_pen_button_up(transition.button, vw, vh, ctrl, input, pacer);
                    }
                }
            }
            if !is_tip_release {
                for transition in &button_transitions {
                    if transition.pressed && allow_canvas_start && in_canvas {
                        let action = ctrl.pen_button_action(transition.button);
                        if was_in_contact
                            && matches!(
                                action,
                                PenButtonAction::PanCanvas
                                    | PenButtonAction::BrushResize
                                    | PenButtonAction::Eyedropper
                                    | PenButtonAction::Undo
                            )
                        {
                            cancel_pen_ui_press(egui_ctx, input);
                            let _ = input.pointer_guard.on_pen_up(now_ms);
                            end_primary_canvas_gesture(ctrl, input);
                            input.pending_pen_down_sample = None;
                            input.native_barrel_interrupted_pos = Some([x, y]);
                            was_in_contact = false;
                        }
                        apply_pen_button_down(transition.button, x, y, vw, vh, ctrl, input, pacer);
                    }
                }
            }

            ctrl.set_pen_pressure(pressure);
            input.pen_tilt_x = tilt_x_deg;
            input.pen_tilt_y = tilt_y_deg;
            ctrl.set_pen_tilt(tilt_x_deg, tilt_y_deg);

            if barrel_button_owns_gesture(input) {
                input.native_barrel_interrupted_pos = if in_contact { Some([x, y]) } else { None };
                cancel_pen_ui_press(egui_ctx, input);
                if was_in_contact {
                    let _ = input.pointer_guard.on_pen_up(now_ms);
                    ctrl.end_pointer();
                    input.pending_pen_down_sample = None;
                }
                if !in_contact || !eraser {
                    restore_pen_eraser_override(input, ctrl, vw, vh);
                }
                match input.pointer_guard.on_pen_motion(
                    x,
                    y,
                    timestamp_ms,
                    now_ms,
                    vw,
                    vh,
                    canvas_bounds,
                    false,
                ) {
                    PenMotionAction::IgnoreSpike => {
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("WinPenMotion"),
                            x,
                            y,
                            pressure: ctrl.pen_pressure(),
                            flags: Cow::Borrowed("barrel_spike"),
                            outcome: Cow::Borrowed("spike_ignored"),
                        });
                    }
                    PenMotionAction::Accept { move_pos, .. } => {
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
                                false,
                                vw,
                                vh,
                                ctrl,
                                input,
                            );
                        }
                    }
                }
                return true;
            }

            if was_in_contact
                && in_contact
                && !input.pen_ui_button_down
                && ctrl.tool() != tool_before_buttons
            {
                let _ = input.pointer_guard.on_pen_up(now_ms);
                input.pending_pen_down_sample = None;
                was_in_contact = false;
            }

            let driver_flag = match driver {
                saier_studio::stylus_backend::ActiveStylusDriver::Wintab => "wintab",
                saier_studio::stylus_backend::ActiveStylusDriver::WindowsInk => "winink",
                saier_studio::stylus_backend::ActiveStylusDriver::SdlNative => "sdl",
            };

            let (next_barrel_pos, suppress_post_barrel_contact) = resolve_post_barrel_contact(
                input.native_barrel_interrupted_pos,
                x,
                y,
                in_contact,
                allow_canvas_start && in_canvas,
            );
            input.native_barrel_interrupted_pos = next_barrel_pos;
            if suppress_post_barrel_contact {
                ctrl.set_cursor_pos(Some([x, y]));
                input
                    .raw_egui_events
                    .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                return true;
            }

            if !was_in_contact && in_contact {
                input.last_native_hover_pos = None;
                if eraser && allow_canvas_start {
                    if input.pen_eraser_override_prev_tool.is_none() {
                        let current_tool = ctrl.tool();
                        if current_tool != ActiveTool::Eraser {
                            input.pen_eraser_override_prev_tool = Some(current_tool);
                            ctrl.apply_action(StudioAction::SelectTool(ActiveTool::Eraser), vw, vh);
                        }
                    }
                } else if !eraser {
                    restore_pen_eraser_override(input, ctrl, vw, vh);
                }

                let action = input.pointer_guard.on_pen_down(
                    x,
                    y,
                    timestamp_ms,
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
                    kind: Cow::Borrowed("WinPenDown"),
                    x,
                    y,
                    pressure: ctrl.pen_pressure(),
                    flags: Cow::Borrowed(driver_flag),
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
                    if !allow_canvas_start {
                        input.pending_pen_down_sample = None;
                        if (buttons & 1) != 0 {
                            let modifiers = current_egui_modifiers(
                                input.alt_held,
                                input.shift_held,
                                input.ctrl_held,
                                input.gui_held,
                            );
                            input.raw_egui_events.push(egui::Event::PointerButton {
                                pos: Pos2::new(x, y),
                                button: egui::PointerButton::Primary,
                                pressed: true,
                                modifiers,
                            });
                            input.pen_ui_button_down = true;
                        }
                    } else {
                        // Hold initial pressure + tilt so a same-batch motion packet can still filter
                        // a stale pen-down coordinate jump before flushing at loop end.
                        input.pending_pen_down_sample =
                            Some((ctrl.mapped_pen_pressure(), tilt_x_deg, tilt_y_deg));
                    }
                } else {
                    input.pending_pen_down_sample = None;
                }
            } else if was_in_contact && in_contact {
                if input.pen_ui_button_down {
                    if let PenMotionAction::Accept { .. } = input.pointer_guard.on_pen_motion(
                        x,
                        y,
                        timestamp_ms,
                        now_ms,
                        vw,
                        vh,
                        None,
                        false,
                    ) {
                        ctrl.set_cursor_pos(Some([x, y]));
                        input
                            .raw_egui_events
                            .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                    }
                } else {
                    match input.pointer_guard.on_pen_motion(
                        x,
                        y,
                        timestamp_ms,
                        now_ms,
                        vw,
                        vh,
                        canvas_bounds,
                        allow_canvas_start,
                    ) {
                        PenMotionAction::IgnoreSpike => {
                            record_input_event(InputTraceEntry {
                                t_ms: now_ms,
                                kind: Cow::Borrowed("WinPenMotion"),
                                x,
                                y,
                                pressure: ctrl.pen_pressure(),
                                flags: Cow::Borrowed(driver_flag),
                                outcome: Cow::Borrowed("spike_ignored"),
                            });
                        }
                        PenMotionAction::Accept {
                            begin_pos,
                            move_pos,
                            allow_draw,
                        } => {
                            if let Some((bx, by, bts)) = begin_pos {
                                if reconcile_live_modifiers(sdl, input, ctrl, now_ms) {
                                    pacer.request_redraw();
                                }
                                let saved = input
                                    .pending_pen_down_sample
                                    .take()
                                    .filter(|_| move_pos.is_some());
                                flush_pending_pen_start((bx, by, bts), saved, vw, vh, ctrl, input);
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
            } else if was_in_contact && !in_contact {
                finish_pen_ui_press(input, Pos2::new(x, y));
                let up_action = input.pointer_guard.on_pen_up(now_ms);
                let tap_sample = input.pending_pen_down_sample.take();
                record_input_event(InputTraceEntry {
                    t_ms: now_ms,
                    kind: Cow::Borrowed("WinPenUp"),
                    x,
                    y,
                    pressure: ctrl.pen_pressure(),
                    flags: Cow::Borrowed(driver_flag),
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
                    flush_pending_pen_start((bx, by, bts), tap_sample, vw, vh, ctrl, input);
                }
                if up_action.end_gesture {
                    end_primary_canvas_gesture(ctrl, input);
                }
                restore_pen_eraser_override(input, ctrl, vw, vh);
                if defer_eraser_button_up {
                    for transition in &button_transitions {
                        if !transition.pressed {
                            apply_pen_button_up(transition.button, vw, vh, ctrl, input, pacer);
                        }
                    }
                }
                ctrl.set_cursor_pos(Some([x, y]));
                input
                    .raw_egui_events
                    .push(egui::Event::PointerMoved(Pos2::new(x, y)));
                for transition in &button_transitions {
                    if transition.pressed && allow_canvas_start && in_canvas {
                        apply_pen_button_down(transition.button, x, y, vw, vh, ctrl, input, pacer);
                    }
                }
            } else {
                restore_pen_eraser_override(input, ctrl, vw, vh);
                let mouse_owns_interaction = input.pointer_guard.active_source()
                    == ActivePointerSource::Mouse
                    || input.mouse_left_pushed_to_egui
                    || input.mouse_right_pushed_to_egui
                    || input.mouse_middle_pushed_to_egui
                    || input.mouse_pan_active
                    || input.mouse_eyedropper_active
                    || input.pending_wintab_mouse_downs.iter().any(Option::is_some);
                if driver == ActiveStylusDriver::Wintab
                    && mouse_owns_interaction
                    && button_transitions.is_empty()
                {
                    return false;
                }
                if !should_process_native_hover(
                    input.last_native_hover_pos,
                    x,
                    y,
                    !button_transitions.is_empty(),
                ) {
                    return false;
                }
                input.last_native_hover_pos = Some([x, y]);
                let hover_action = if driver == ActiveStylusDriver::Wintab {
                    input.pointer_guard.on_pen_hover_unshadowed(
                        x,
                        y,
                        timestamp_ms,
                        vw,
                        vh,
                        canvas_bounds,
                    )
                } else {
                    input.pointer_guard.on_pen_motion(
                        x,
                        y,
                        timestamp_ms,
                        now_ms,
                        vw,
                        vh,
                        canvas_bounds,
                        allow_canvas_start,
                    )
                };
                if let PenMotionAction::Accept { move_pos, .. } = hover_action {
                    if now_ms.saturating_sub(input.last_hover_trace_ms) >= 16 {
                        input.last_hover_trace_ms = now_ms;
                        record_input_event(InputTraceEntry {
                            t_ms: now_ms,
                            kind: Cow::Borrowed("WinPenHover"),
                            x,
                            y,
                            pressure: ctrl.pen_pressure(),
                            flags: Cow::Borrowed(driver_flag),
                            outcome: Cow::Borrowed("accepted"),
                        });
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
                            false,
                            vw,
                            vh,
                            ctrl,
                            input,
                        );
                    }
                }
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_ime_commit_and_clipboard_roundtrip_in_text_edit() {
        let ctx = egui::Context::default();
        let mut text = String::new();
        let mut selection = ImeSelection::default();
        let mut frame = |mut events: Vec<egui::Event>| {
            selection.prepare(&ctx, &mut events);
            let mut out = ctx.run_ui(
                egui::RawInput {
                    events,
                    ..Default::default()
                },
                |ui| {
                    ui.text_edit_singleline(&mut text).request_focus();
                },
            );
            out.textures_delta.clear();
            selection.observe(&ctx, &out.platform_output);
            (text.clone(), out.platform_output)
        };
        frame(vec![]);
        frame(vec![]);
        let pre = |s: &str| {
            egui::Event::Ime(egui::ImeEvent::Preedit {
                text: s.into(),
                active_range_chars: None,
            })
        };
        let (shown, out) = frame(vec![pre("ni")]);
        assert!(out.ime.is_some());
        assert_eq!(shown, "ni");
        let mut events = vec![pre("")];
        push_egui_text(&mut events, false, "你".into());
        assert_eq!(frame(events).0, "你");
        assert_eq!(frame(vec![pre("hao"), pre("")]).0, "你");
        let select = egui::Event::Key {
            key: egui::Key::A,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::COMMAND,
        };
        frame(vec![select.clone()]);
        assert_eq!(frame(vec![pre("kana")]).0, "kana");
        assert_eq!(frame(vec![pre("")]).0, "你");
        let (cut, out) = frame(vec![select, egui::Event::Cut]);
        assert!(cut.is_empty());
        assert!(out
            .commands
            .iter()
            .any(|cmd| matches!(cmd,egui::OutputCommand::CopyText(t) if t=="你")));
        assert_eq!(frame(vec![egui::Event::Paste("日本語".into())]).0, "日本語");
    }

    #[test]
    fn cancel_pen_ui_press_releases_widget_without_triggering_click() {
        let ctx = egui::Context::default();
        let mut input = DesktopInputState {
            pen_ui_button_down: true,
            ..Default::default()
        };
        let pos = Pos2::new(40.0, 20.0);
        let mut clicked = false;

        let run_step = |events: Vec<egui::Event>, time: f64, clicked: &mut bool| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut full_output = ctx.run_ui(raw, |ui| {
                egui::Area::new(egui::Id::unique("cancel_test_area"))
                    .fixed_pos(Pos2::new(10.0, 10.0))
                    .show(ui, |ui| {
                        if ui.button("Target").clicked() {
                            *clicked = true;
                        }
                    });
            });
            full_output.textures_delta.clear();
        };

        run_step(vec![egui::Event::PointerMoved(pos)], 0.01, &mut clicked);
        run_step(
            vec![egui::Event::PointerButton {
                pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            0.02,
            &mut clicked,
        );

        cancel_pen_ui_press(&ctx, &mut input);
        assert!(!input.pen_ui_button_down);
        run_step(
            core::mem::take(&mut input.raw_egui_events),
            0.05,
            &mut clicked,
        );
        assert!(!clicked);
        assert!(!ctx.input(|i| i.pointer.any_down()));
    }

    #[test]
    fn cancel_pen_ui_press_does_not_drag_slider_to_zero() {
        let ctx = egui::Context::default();
        let mut input = DesktopInputState {
            pen_ui_button_down: true,
            ..Default::default()
        };
        let mut slider_val = 20.0_f32;
        let mut slider_rect = egui::Rect::NOTHING;

        let run_step = |events: Vec<egui::Event>,
                        time: f64,
                        slider_val: &mut f32,
                        slider_rect: &mut egui::Rect| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut full_output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(slider_val, 0.0..=100.0).show_value(false));
                    *slider_rect = resp.rect;
                });
            });
            full_output.textures_delta.clear();
        };

        // Initial layout frame to discover the slider rail rect.
        run_step(Vec::new(), 0.01, &mut slider_val, &mut slider_rect);
        let press_pos = slider_rect.center();
        let drag_pos = Pos2::new(
            slider_rect.left() + slider_rect.width() * 0.65,
            slider_rect.center().y,
        );

        run_step(
            vec![egui::Event::PointerMoved(press_pos)],
            0.02,
            &mut slider_val,
            &mut slider_rect,
        );
        run_step(
            vec![egui::Event::PointerButton {
                pos: press_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            0.03,
            &mut slider_val,
            &mut slider_rect,
        );
        run_step(
            vec![egui::Event::PointerMoved(drag_pos)],
            0.04,
            &mut slider_val,
            &mut slider_rect,
        );
        let val_before_cancel = slider_val;
        assert!(
            val_before_cancel > 50.0,
            "expected slider near 65, got {val_before_cancel}"
        );

        cancel_pen_ui_press(&ctx, &mut input);
        assert!(!input.pen_ui_button_down);
        run_step(
            core::mem::take(&mut input.raw_egui_events),
            0.05,
            &mut slider_val,
            &mut slider_rect,
        );
        assert!(
            (slider_val - val_before_cancel).abs() < 1e-4,
            "slider jumped from {val_before_cancel} to {slider_val}"
        );
        assert!(ctx.dragged_id().is_none());
        assert!(!ctx.input(|i| i.pointer.any_down()));
    }

    #[test]
    fn barrel_gesture_blocks_primary_canvas_stroke_start() {
        let mut ctrl = StudioController::new();
        let mut input = DesktopInputState {
            active_pen_button: Some((2, PenButtonAction::PanCanvas)),
            panning: true,
            ..Default::default()
        };

        assert!(barrel_button_owns_gesture(&input));
        begin_primary_canvas_gesture(
            320.0, 240.0, 12.0, 0.75, 1280.0, 800.0, &mut ctrl, &mut input,
        );
        assert!(!ctrl.is_drawing());
    }

    #[test]
    fn shift_g_held_during_pointer_down_starts_lasso_fill() {
        let mut ctrl = StudioController::new();
        let mut input = DesktopInputState {
            shift_held: true,
            ..Default::default()
        };
        assert!(ctrl.handle_key_down_chord(KeyChord::shift(KeyCodeName::G), 10, 1280.0, 800.0));
        assert_eq!(ctrl.active_tool(), ActiveTool::LassoFill);

        begin_primary_canvas_gesture(
            320.0, 240.0, 20.0, 0.75, 1280.0, 800.0, &mut ctrl, &mut input,
        );
        assert!(ctrl.selection_drag_active());
        assert!(!ctrl.handle_key_up_code(KeyCodeName::G, 30));
        assert!(ctrl.cancel_selection_drag());
        assert_eq!(ctrl.active_tool(), ActiveTool::Pen);
        assert!(!ctrl.has_unsaved_changes());
    }

    #[test]
    fn cancel_egui_mouse_presses_releases_drag_without_jumping_slider() {
        let ctx = egui::Context::default();
        let mut input = DesktopInputState {
            mouse_left_pushed_to_egui: true,
            ..Default::default()
        };
        let mut slider_val = 20.0_f32;
        let mut slider_rect = egui::Rect::NOTHING;

        let run_step = |events: Vec<egui::Event>,
                        time: f64,
                        slider_val: &mut f32,
                        slider_rect: &mut egui::Rect| {
            let raw = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    Pos2::ZERO,
                    egui::vec2(400.0, 300.0),
                )),
                time: Some(time),
                events,
                ..Default::default()
            };
            let mut full_output = ctx.run_ui(raw, |ui| {
                egui::CentralPanel::default().show(ui, |ui| {
                    let resp = ui.add(egui::Slider::new(slider_val, 0.0..=100.0).show_value(false));
                    *slider_rect = resp.rect;
                });
            });
            full_output.textures_delta.clear();
        };

        run_step(Vec::new(), 0.01, &mut slider_val, &mut slider_rect);
        let press_pos = slider_rect.center();
        let drag_pos = Pos2::new(
            slider_rect.left() + slider_rect.width() * 0.65,
            slider_rect.center().y,
        );
        run_step(
            vec![egui::Event::PointerMoved(press_pos)],
            0.02,
            &mut slider_val,
            &mut slider_rect,
        );
        run_step(
            vec![egui::Event::PointerButton {
                pos: press_pos,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: egui::Modifiers::NONE,
            }],
            0.03,
            &mut slider_val,
            &mut slider_rect,
        );
        run_step(
            vec![egui::Event::PointerMoved(drag_pos)],
            0.04,
            &mut slider_val,
            &mut slider_rect,
        );
        let val_before_cancel = slider_val;
        assert!(val_before_cancel > 50.0);

        cancel_egui_mouse_presses(&ctx, &mut input);
        assert!(!input.mouse_left_pushed_to_egui);
        run_step(
            core::mem::take(&mut input.raw_egui_events),
            0.05,
            &mut slider_val,
            &mut slider_rect,
        );
        assert!((slider_val - val_before_cancel).abs() < 1e-4);
        assert!(ctx.dragged_id().is_none());
        assert!(!ctx.input(|i| i.pointer.any_down()));
    }

    #[test]
    fn stationary_native_hover_lets_mouse_take_over() {
        assert!(should_process_native_hover(None, 320.0, 240.0, false));
        assert!(!should_process_native_hover(
            Some([320.0, 240.0]),
            320.01,
            240.01,
            false
        ));
        assert!(should_process_native_hover(
            Some([320.0, 240.0]),
            320.0,
            240.0,
            true
        ));
        assert!(should_process_native_hover(
            Some([320.0, 240.0]),
            321.0,
            240.0,
            false
        ));
    }

    #[test]
    fn key_up_preserves_barrel_owned_pan_and_brush_resize() {
        let mut ctrl = StudioController::new();
        let mut input = DesktopInputState {
            space_held: true,
            panning: true,
            active_pen_button: Some((1, PenButtonAction::PanCanvas)),
            ..Default::default()
        };
        clear_nav_gestures_on_key_up(&mut input, &mut ctrl, true);
        assert!(!input.space_held);
        assert!(input.panning);

        input.panning = false;
        input.active_pen_button = Some((2, PenButtonAction::BrushResize));
        input.resizing_brush = true;
        clear_nav_gestures_on_key_up(&mut input, &mut ctrl, false);
        assert!(input.resizing_brush);
    }

    #[test]
    fn deferred_wintab_mouse_drag_honors_alt_release_during_brush_resize() {
        let mut ctrl = StudioController::new();
        let initial_radius = ctrl.view_model().brush_radius;
        let ctrl_alt = DeferredMouseModifiers {
            ctrl: true,
            alt: true,
            ..Default::default()
        };
        let ctrl_only = DeferredMouseModifiers {
            ctrl: true,
            alt: false,
            ..Default::default()
        };

        // Case 1: Drag +20 px under Ctrl+Alt, then release Alt, then move +200 px.
        let mut pending =
            PendingWintabMouseDown::new(WintabMouseButton::Left, 100.0, 200.0, 10.0, 10, true)
                .with_modifiers(ctrl_alt);
        pending.push_motion(120.0, 200.0, 15.0);
        pending.record_key_up(false, ctrl_only);
        pending.push_motion(320.0, 200.0, 20.0);

        let mut input = DesktopInputState {
            ctrl_held: true,
            ..Default::default()
        };
        replay_deferred_left_canvas_gesture(&pending, 1280.0, 720.0, &mut ctrl, &mut input);
        let expected_radius = (initial_radius + 20.0 * 0.35).clamp(1.0, 256.0);
        assert!((ctrl.view_model().brush_radius - expected_radius).abs() < 1e-4);
        assert!(!input.resizing_brush);
        assert!(ctrl.view_model().brush_resize_preview.is_none());
        assert!(!ctrl.is_drawing());

        // Case 2: Release Alt before any buffered motion occurs, then move +200 px.
        let mut ctrl2 = StudioController::new();
        let start_radius2 = ctrl2.view_model().brush_radius;
        let mut pending_immediate_release =
            PendingWintabMouseDown::new(WintabMouseButton::Left, 100.0, 200.0, 10.0, 10, true)
                .with_modifiers(ctrl_alt);
        pending_immediate_release.record_key_up(false, ctrl_only);
        pending_immediate_release.push_motion(320.0, 200.0, 20.0);

        let mut input2 = DesktopInputState {
            ctrl_held: true,
            ..Default::default()
        };
        replay_deferred_left_canvas_gesture(
            &pending_immediate_release,
            1280.0,
            720.0,
            &mut ctrl2,
            &mut input2,
        );
        assert!((ctrl2.view_model().brush_radius - start_radius2).abs() < 1e-4);
        assert!(!input2.resizing_brush);
        assert!(ctrl2.view_model().brush_resize_preview.is_none());
    }

    #[test]
    fn deferred_wintab_click_executes_before_queued_undo_and_tool_shortcut() {
        let mut ctrl = StudioController::new();
        assert_eq!(ctrl.tool(), ActiveTool::Pen);
        assert!(!ctrl.has_unsaved_changes());

        let mut pending =
            PendingWintabMouseDown::new(WintabMouseButton::Left, 640.0, 360.0, 10.0, 10, true);
        pending.push_motion(680.0, 365.0, 18.0);
        pending.record_release(680.0, 365.0, DeferredMouseModifiers::default());

        let mut input = DesktopInputState::default();
        input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()] = Some(pending);
        input
            .pending_wintab_key_commands
            .push(DeferredCanvasKey::Down(KeyChord::plain(KeyCodeName::E), 40));
        input
            .pending_wintab_key_commands
            .push(DeferredCanvasKey::Up(KeyCodeName::E, 90));
        input
            .pending_wintab_key_commands
            .push(DeferredCanvasKey::Repeat(KeyCommand::Undo));

        // Shortcuts stay queued while the deferred click is still unresolved.
        assert!(!flush_pending_wintab_key_commands_if_ready(
            1280.0, 720.0, &mut ctrl, &mut input
        ));
        assert_eq!(ctrl.tool(), ActiveTool::Pen);
        assert_eq!(input.pending_wintab_key_commands.len(), 3);

        let resolved = input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()]
            .take()
            .expect("pending click");
        assert!(input.pointer_guard.on_mouse_down(false, 35));
        replay_deferred_left_canvas_gesture(&resolved, 1280.0, 720.0, &mut ctrl, &mut input);
        assert_eq!(ctrl.tool(), ActiveTool::Pen);
        assert!(input.pointer_guard.on_mouse_up(false, 35));
        end_primary_canvas_gesture(&mut ctrl, &mut input);
        assert!(ctrl.has_unsaved_changes());

        // Once the click commits and finishes its stroke, ToolEraser and Undo run in order.
        assert!(flush_pending_wintab_key_commands_if_ready(
            1280.0, 720.0, &mut ctrl, &mut input
        ));
        assert_eq!(ctrl.tool(), ActiveTool::Eraser);
        assert!(!ctrl.has_unsaved_changes());
        assert!(input.pending_wintab_key_commands.is_empty());
    }

    #[test]
    fn reset_active_pen_state_preserves_and_flushes_queued_shortcuts() {
        let egui_ctx = egui::Context::default();
        let mut ctrl = StudioController::new();
        assert_eq!(ctrl.tool(), ActiveTool::Pen);
        let mut input = DesktopInputState::default();
        input.pending_wintab_mouse_downs[WintabMouseButton::Left.index()] = Some(
            PendingWintabMouseDown::new(WintabMouseButton::Left, 640.0, 360.0, 10.0, 10, true),
        );
        input
            .pending_wintab_key_commands
            .push(DeferredCanvasKey::Down(KeyChord::plain(KeyCodeName::E), 60));

        let _ = reset_active_pen_state(
            &egui_ctx, &mut ctrl, &mut input, 1280.0, 720.0, 50, true, true,
        );
        assert!(input.pending_wintab_mouse_downs.iter().all(Option::is_none));
        assert!(input.pending_wintab_key_commands.is_empty());
        assert_eq!(ctrl.tool(), ActiveTool::Eraser);
    }

    #[test]
    fn export_psd_shortcut_triggers_confirm_modal_and_quick_tap_requests_badge_redraw() {
        let mut ctrl = StudioController::new();
        ctrl.apply_action(StudioAction::AddGroupLayer, 1280.0, 720.0);
        let gid = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(StudioAction::AddRasterLayer, 1280.0, 720.0);
        let cid = ctrl.view_model().active_layer.unwrap().id;
        ctrl.apply_action(
            StudioAction::MoveLayerIntoGroup {
                layer_id: cid,
                group_id: gid,
            },
            1280.0,
            720.0,
        );
        ctrl.apply_action(
            StudioAction::SetLayerWatercolorFringe {
                id: gid,
                fringe: 0.6,
            },
            1280.0,
            720.0,
        );
        assert!(!ctrl.psd_export_warnings().is_empty());
        let chord = KeyChord {
            code: KeyCodeName::S,
            cmd_or_ctrl: true,
            shift: true,
            alt: false,
        };
        ctrl.apply_action(
            StudioAction::RebindKeyCommand {
                command: KeyCommand::ExportPsd,
                chord,
            },
            1280.0,
            720.0,
        );
        let mut pending_confirm = false;
        assert!(DeferredCanvasKey::Down(chord, 100).apply(
            &mut ctrl,
            1280.0,
            720.0,
            Some(&mut pending_confirm),
        ));
        assert!(
            pending_confirm,
            "ExportPsd shortcut with effect group warning must arm confirmation dialog"
        );
        assert!(
            ctrl.has_blocking_modal(),
            "active PSD confirmation dialog must block editing shortcuts behind the modal"
        );

        let mut input = DesktopInputState::default();
        input
            .pending_wintab_key_commands
            .push(DeferredCanvasKey::Down(KeyChord::cmd(KeyCodeName::Z), 120));
        assert!(
            !flush_pending_wintab_key_commands_if_ready(1280.0, 720.0, &mut ctrl, &mut input),
            "Undo shortcut must stay blocked while PSD confirmation modal is open"
        );
        ctrl.set_psd_export_confirm_open(false);
        assert!(!ctrl.has_blocking_modal());

        assert!(
            DeferredCanvasKey::Down(KeyChord::plain(KeyCodeName::E), 200)
                .apply(&mut ctrl, 1280.0, 720.0, None,)
        );
        assert!(ctrl.spring_loaded_badge_active());
        assert!(DeferredCanvasKey::Up(KeyCodeName::E, 240).apply(&mut ctrl, 1280.0, 720.0, None,));
        assert!(!ctrl.spring_loaded_badge_active());
    }
}
