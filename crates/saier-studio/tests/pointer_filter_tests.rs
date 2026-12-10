use saier_studio::pointer_filter::{
    ActivePointerSource, PenMotionAction, PointerGuard, RectBounds, PEN_MOUSE_SHADOW_MS,
};

const VW: f32 = 1440.0;
const VH: f32 = 900.0;
const CANVAS_RECT: RectBounds = RectBounds {
    min_x: 294.0,
    min_y: 84.0,
    max_x: 1162.0,
    max_y: 874.0,
};

#[test]
fn pen_stroke_ignores_interleaved_legacy_mouse_events() {
    let mut guard = PointerGuard::default();

    let down = guard.on_pen_down(600.0, 420.0, 100.0, 100, VW, VH, Some(CANVAS_RECT), true);
    assert!(down.accept_cursor_pos);
    assert!(!down.end_mouse_first);
    assert!(guard.pen_in_contact());
    assert_eq!(guard.active_source(), ActivePointerSource::Pen);

    // Windows Ink often synthesizes legacy mouse events with from_pen=false and stale coordinates.
    assert!(!guard.on_mouse_down(false, 102));
    assert_eq!(guard.on_mouse_motion(false, 104), (false, false));
    assert!(!guard.on_mouse_up(false, 106));

    // Pen motion continues uninterrupted.
    assert_eq!(
        guard.on_pen_motion(612.0, 428.0, 108.0, 108, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::Accept {
            begin_pos: Some((600.0, 420.0, 100.0)),
            move_pos: Some((612.0, 428.0, 108.0)),
            allow_draw: true,
        }
    );

    let up = guard.on_pen_up(112);
    assert!(up.end_gesture);
    assert!(!guard.pen_in_contact());

    // Immediately after pen-up, mouse events remain shadowed for PEN_MOUSE_SHADOW_MS.
    assert!(!guard.on_mouse_down(false, 120));
    assert_eq!(guard.on_mouse_motion(false, 120), (false, false));
}

#[test]
fn pen_stroke_ignores_origin_and_off_window_coordinate_spikes() {
    let mut guard = PointerGuard::default();

    guard.on_pen_down(640.0, 450.0, 10.0, 10, VW, VH, Some(CANVAS_RECT), true);
    assert_eq!(
        guard.on_pen_motion(648.0, 454.0, 14.0, 14, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::Accept {
            begin_pos: Some((640.0, 450.0, 10.0)),
            move_pos: Some((648.0, 454.0, 14.0)),
            allow_draw: true,
        }
    );

    // Exact (0, 0) glitch packet mid-stroke is discarded completely.
    assert_eq!(
        guard.on_pen_motion(0.0, 0.0, 16.0, 16, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::IgnoreSpike
    );

    // Out-of-window (-100, -50) glitch packet (e.g. ptHimetricLocationRaw == (0,0)) is discarded.
    assert_eq!(
        guard.on_pen_motion(-100.0, -50.0, 18.0, 18, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::IgnoreSpike
    );

    // Non-finite coordinates are discarded.
    assert_eq!(
        guard.on_pen_motion(f32::NAN, 460.0, 20.0, 20, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::IgnoreSpike
    );

    // Subsequent valid pen motion resumes cleanly from (648, 454) without drawing a ray.
    assert_eq!(
        guard.on_pen_motion(655.0, 460.0, 22.0, 22, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::Accept {
            begin_pos: None,
            move_pos: Some((655.0, 460.0, 22.0)),
            allow_draw: true,
        }
    );
}

#[test]
fn bogus_zero_pen_down_waits_for_first_valid_in_canvas_motion() {
    let mut guard = PointerGuard::default();

    // PenDown arrives with (0, 0) outside canvas rect while allow_canvas_start is true.
    let down = guard.on_pen_down(0.0, 0.0, 50.0, 50, VW, VH, Some(CANVAS_RECT), true);
    assert!(!down.accept_cursor_pos);
    assert!(guard.take_pending_pen_down().is_none());

    // First valid in-canvas PenMotion starts the stroke cleanly at (520, 360) with no line from (0, 0).
    assert_eq!(
        guard.on_pen_motion(520.0, 360.0, 54.0, 54, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::Accept {
            begin_pos: Some((520.0, 360.0, 54.0)),
            move_pos: None,
            allow_draw: true,
        }
    );
}

#[test]
fn stale_pen_down_jump_replaces_start_instead_of_straight_line() {
    let mut guard = PointerGuard::default();

    // PenDown carries a stale corner coordinate inside canvas_rect, then 4ms later PenMotion
    // jumps >120px to the real contact point.
    guard.on_pen_down(310.0, 100.0, 100.0, 100, VW, VH, Some(CANVAS_RECT), true);
    assert_eq!(
        guard.on_pen_motion(640.0, 460.0, 104.0, 104, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::Accept {
            begin_pos: Some((640.0, 460.0, 104.0)),
            move_pos: None,
            allow_draw: true,
        }
    );
}

#[test]
fn hovering_pen_motion_never_draws_and_proximity_out_ends_stroke() {
    let mut guard = PointerGuard::default();

    // Hovering without PenDown updates cursor pos but must have allow_draw == false.
    assert_eq!(
        guard.on_pen_motion(500.0, 350.0, 10.0, 10, VW, VH, Some(CANVAS_RECT), true),
        PenMotionAction::Accept {
            begin_pos: None,
            move_pos: Some((500.0, 350.0, 10.0)),
            allow_draw: false,
        }
    );

    // Start a stroke, then lose proximity without PenUp.
    guard.on_pen_down(500.0, 350.0, 20.0, 20, VW, VH, Some(CANVAS_RECT), true);
    assert!(guard.on_pen_proximity_out(30));
    assert!(!guard.pen_in_contact());
    assert_eq!(guard.active_source(), ActivePointerSource::None);
}

#[test]
fn legitimate_fast_continuous_stroke_and_mouse_after_cooldown_work() {
    let mut guard = PointerGuard::default();

    guard.on_pen_down(400.0, 300.0, 0.0, 0, VW, VH, Some(CANVAS_RECT), true);
    // Smooth fast stroke moving across canvas in 8ms steps (~90px/step) and near canvas edge.
    let mut prev_t = 0.0;
    for step in 1..=6 {
        let x = 400.0 + (step as f32) * 85.0;
        let y = 300.0 + (step as f32) * 55.0;
        let t = (step as f64) * 8.0;
        let res = guard.on_pen_motion(x, y, t, t as u64, VW, VH, Some(CANVAS_RECT), true);
        assert!(
            matches!(
                res,
                PenMotionAction::Accept {
                    allow_draw: true,
                    ..
                }
            ),
            "step {step} at ({x}, {y}) dt={}ms should not be rejected",
            t - prev_t
        );
        prev_t = t;
    }
    assert!(guard.on_pen_up(56).end_gesture);

    // Once PEN_MOUSE_SHADOW_MS has elapsed, normal mouse drawing works again.
    let after_cooldown = 56 + PEN_MOUSE_SHADOW_MS + 10;
    assert!(guard.on_mouse_down(false, after_cooldown));
    assert_eq!(
        guard.on_mouse_motion(false, after_cooldown + 4),
        (true, true)
    );
    assert!(guard.on_mouse_up(false, after_cooldown + 8));
}

#[test]
fn note_pen_activity_shadows_non_pen_mouse_events_within_window() {
    let mut guard = PointerGuard::default();
    guard.note_pen_activity(1_000);

    // Wintab `CXO_SYSTEM` can report emulated mouse clicks without `SDL_PEN_MOUSEID` (`from_pen = false`).
    assert!(guard.is_mouse_shadowed(false, 1_000 + PEN_MOUSE_SHADOW_MS - 1));
    assert!(!guard.is_mouse_shadowed(false, 1_000 + PEN_MOUSE_SHADOW_MS));
}

#[test]
fn mouse_only_deactivation_does_not_start_pen_cooldown() {
    let mut guard = PointerGuard::default();
    assert!(!guard.on_pen_deactivated(1_000));
    assert!(!guard.is_mouse_shadowed(false, 1_050));
    assert!(guard.on_mouse_down(false, 1_050));
    assert!(guard.on_mouse_up(false, 1_060));

    // When a pen stroke IS active, deactivation ends it cleanly and starts the cooldown.
    let mut pen_guard = PointerGuard::default();
    let down = pen_guard.on_pen_down(100.0, 100.0, 10.0, 2_000, 1280.0, 800.0, None, true);
    assert!(down.accept_cursor_pos);
    assert!(pen_guard.on_pen_deactivated(2_020));
    assert!(pen_guard.is_mouse_shadowed(false, 2_050));
}

#[test]
fn on_pen_hover_unshadowed_does_not_block_physical_mouse_clicks() {
    let mut guard = PointerGuard::default();

    guard.on_pen_down(500.0, 350.0, 10.0, 10, VW, VH, Some(CANVAS_RECT), true);
    assert!(guard.on_pen_up(40).end_gesture);

    // Wait past the initial post-stroke shadow window, then stream continuous hover jitter.
    let mut now = 40 + PEN_MOUSE_SHADOW_MS + 10;
    for step in 0..20 {
        let hx = 520.0 + (step as f32) * 0.5;
        let hy = 360.0 - (step as f32) * 0.25;
        assert_eq!(
            guard.on_pen_hover_unshadowed(hx, hy, now as f64, VW, VH, Some(CANVAS_RECT)),
            PenMotionAction::Accept {
                begin_pos: None,
                move_pos: Some((hx, hy, now as f64)),
                allow_draw: false,
            }
        );
        // Hover validation still rejects NaN / (0, 0) spikes.
        assert_eq!(
            guard.on_pen_hover_unshadowed(0.0, 0.0, now as f64, VW, VH, Some(CANVAS_RECT)),
            PenMotionAction::IgnoreSpike
        );
        now += 10;
    }

    // Physical mouse click and drag on canvas must not be shadowed by hover jitter.
    assert!(!guard.is_mouse_shadowed(false, now));
    assert!(guard.on_mouse_down(false, now));
    assert_eq!(guard.on_mouse_motion(false, now + 8), (true, true));
    assert!(guard.on_mouse_up(false, now + 16));
}
