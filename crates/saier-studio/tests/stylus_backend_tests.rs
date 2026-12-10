use saier_brush::SpscRingBuffer;
use saier_studio::controller::{StudioAction, StudioController};
use saier_studio::diagnostics::{clear_input_trace, record_stylus_info};
use saier_studio::prefs::StylusBackendPref;
use saier_studio::stylus_backend::{
    encode_wintab_transition_ts, is_merged_wintab_contact_stale, is_win32_tablet_extra_info,
    map_himetric_to_screen_px, map_win_ink_buttons_and_eraser,
    mouse_press_matches_recent_wintab_barrel, normalize_win_ink_pressure,
    normalize_wintab_pressure, remap_wintab_buttons, resolve_post_barrel_contact,
    resolve_windows_driver, resolve_wintab_caps_for_cursor, resolve_wintab_cursor_button_bits,
    resolve_wintab_sys_refresh, sample_screen_px_to_logical, screen_px_to_logical,
    select_win_ink_raw_coords, select_wintab_device_caps,
    should_ignore_merged_wintab_proximity_exit, should_replace_merged_wintab_ctx,
    should_upgrade_merged_wintab_to_per_device, step_driver_switch_tip_suppression,
    supported_backends, win_ink_leave_preserves_contact, win_ink_pointer_canceled,
    win_ink_primary_contact, win_ink_tip_in_contact, wintab_mouse_matches_transition,
    wintab_orientation_to_tilt_deg, wintab_orientation_to_tilt_deg_with_res,
    wintab_packet_not_after_msg, wintab_sample_matches_pending_mouse, wintab_serial_reached,
    wintab_tip_in_contact, wintab_twist_to_deg, ActiveStylusDriver, DeferredMouseKeyUp,
    DeferredMouseModifiers, PendingWintabMouseDown, SampleRateEstimator, StylusRuntimeInfo,
    TabletButtonTracker, TabletButtonTransition, TipSuppressionMode, WindowsTabletEvent,
    WintabCoordMapping, WintabCursorButtonBits, WintabDeviceCaps, WintabMouseButton,
    WintabSysRefreshAction, WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS,
    WINTAB_AMBIGUOUS_MOUSE_DOWN_MOVE_PX, WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS,
    WINTAB_PENDING_MOUSE_MATCH_RADIUS_PX, WINTAB_PENDING_MOUSE_MATCH_WINDOW_MS, WINTAB_TU_CIRCLE,
};

#[test]
fn supported_backends_and_driver_resolution_cover_wintab_availability_matrix() {
    let list = supported_backends();
    if cfg!(target_os = "windows") {
        assert_eq!(
            list,
            &[
                StylusBackendPref::Auto,
                StylusBackendPref::WindowsInk,
                StylusBackendPref::Wintab,
            ]
        );
    } else {
        assert_eq!(list, &[StylusBackendPref::Auto]);
    }

    assert_eq!(
        resolve_windows_driver(StylusBackendPref::Auto, true),
        (ActiveStylusDriver::WindowsInk, None)
    );
    assert_eq!(
        resolve_windows_driver(StylusBackendPref::WindowsInk, true),
        (ActiveStylusDriver::WindowsInk, None)
    );
    assert_eq!(
        resolve_windows_driver(StylusBackendPref::Wintab, true),
        (ActiveStylusDriver::Wintab, None)
    );

    let (fallback_driver, reason) = resolve_windows_driver(StylusBackendPref::Wintab, false);
    assert_eq!(fallback_driver, ActiveStylusDriver::WindowsInk);
    assert!(reason.is_some());
}

#[test]
fn wintab_coord_mapping_and_mixed_dpi_monitors_preserve_subpixel_accuracy() {
    // 1) Standard bottom-up Wintab tablet (0..30000 x 0..20000) across dual monitors:
    // Left monitor 1920x1080 @ 100% (x: -1920..0), Primary 2560x1440 @ 150% (x: 0..2560).
    let mapping = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, 30_000, 20_000, 0, 0, 0, 0, -1920, 0, 4480, 1440,
    );
    // Bottom-left of tablet (pkX=0, pkY=0) -> (-1920, 1440) screen pixels
    let (lx, ly) = mapping.map_packet_to_screen_px(0, 0);
    assert!((lx - (-1920.0)).abs() < 1e-6);
    assert!((ly - 1440.0).abs() < 1e-6);

    // Top-right of tablet (pkX=30000, pkY=20000) -> (2560, 0) screen pixels
    let (rx, ry) = mapping.map_packet_to_screen_px(30_000, 20_000);
    assert!((rx - 2560.0).abs() < 1e-6);
    assert!(ry.abs() < 1e-6);

    // Window positioned on primary 150% DPI monitor at client origin (100, 80)
    let (wx, wy) = screen_px_to_logical(1000.0, 530.0, (100, 80), 1.5);
    assert!((wx - 600.0).abs() < 1e-4);
    assert!((wy - 300.0).abs() < 1e-4);

    // 2) Virtual desktop fallback with top-down negative out_ext_y (`ctx_sys_ext = (0, 0)`)
    let top_down = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, 10_000, -10_000, 0, 0, 0, 0, 0, 0, 1920, 1080,
    );
    let (tx, ty) = top_down.map_packet_to_screen_px(5_000, 2_500);
    assert!((tx - 960.0).abs() < 1e-6);
    assert!((ty - 270.0).abs() < 1e-6);

    // 3) Top-down Wintab context (`out_ext_y < 0`) with BOTH unsigned (`+1080`, Wacom/Wine default)
    //    and signed (`-1080`) `ctx_sys_ext_y`: screen Y always increases top-down.
    for sys_ext_y in [1080, -1080] {
        let def_top_down = WintabCoordMapping::from_context_and_virtual_screen(
            0, 0, 10_000, -10_000, 0, 0, 1920, sys_ext_y, 0, 0, 1920, 1080,
        );
        let (tdx0, tdy0) = def_top_down.map_packet_to_screen_px(0, 0);
        let (tdxm, tdym) = def_top_down.map_packet_to_screen_px(5_000, 2_500);
        let (tdx1, tdy1) = def_top_down.map_packet_to_screen_px(10_000, 10_000);
        assert!(tdx0.abs() < 1e-6 && tdy0.abs() < 1e-6);
        assert!((tdxm - 960.0).abs() < 1e-6 && (tdym - 270.0).abs() < 1e-6);
        assert!((tdx1 - 1920.0).abs() < 1e-6 && (tdy1 - 1080.0).abs() < 1e-6);
    }

    // 4) Bottom-up Wintab context (`out_ext_y > 0`, e.g. unmodified tablet axis if negative
    //    `out_ext_y` request is ignored) inverts Y regardless of `ctx_sys_ext_y` sign:
    //    pkY=2500 -> 810.0 px (25% up from bottom).
    for sys_ext_y in [-1080, 1080] {
        let bottom_up = WintabCoordMapping::from_context_and_virtual_screen(
            0, 0, 10_000, 10_000, 1920, 0, 1920, sys_ext_y, 0, 0, 3840, 1440,
        );
        let (dx0, dy0) = bottom_up.map_packet_to_screen_px(0, 0);
        let (dxm, dym) = bottom_up.map_packet_to_screen_px(5_000, 2_500);
        let (dx1, dy1) = bottom_up.map_packet_to_screen_px(10_000, 10_000);
        assert!((dx0 - 1920.0).abs() < 1e-6 && (dy0 - 1080.0).abs() < 1e-6);
        assert!((dxm - 2880.0).abs() < 1e-6 && (dym - 810.0).abs() < 1e-6);
        assert!((dx1 - 3840.0).abs() < 1e-6 && dy1.abs() < 1e-6);
    }

    // 5) Reversed packet X (`out_ext_x < 0` on 1920..3840) + top-down packet Y (`out_ext_y < 0` on 0..1080):
    let reversed_x = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, -10_000, -10_000, 1920, 0, 1920, -1080, 0, 0, 3840, 1440,
    );
    let (bx, by) = reversed_x.map_packet_to_screen_px(2_500, 2_500);
    assert!((bx - 3360.0).abs() < 1e-6);
    assert!((by - 270.0).abs() < 1e-6);

    // 6) Signed `ctx_sys_ext_x < 0` flips positive packet X, and cancels double-negative `out_ext_x < 0`:
    let neg_sys_x = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, 10_000, -10_000, 1920, 0, -1920, 1080, 0, 0, 3840, 1440,
    );
    let (nsx, _) = neg_sys_x.map_packet_to_screen_px(2_500, 2_500);
    assert!((nsx - 3360.0).abs() < 1e-6);

    let both_neg_x = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, -10_000, -10_000, 1920, 0, -1920, 1080, 0, 0, 3840, 1440,
    );
    let (bnx, _) = both_neg_x.map_packet_to_screen_px(2_500, 2_500);
    assert!((bnx - 2400.0).abs() < 1e-6);
}

#[test]
fn wintab_orientation_converts_cardinal_tilts_and_inverted_eraser() {
    // Upright pen (altitude = 900 / 900)
    let (tx, ty, inv) = wintab_orientation_to_tilt_deg(0, 900, 3600, 900);
    assert!(tx.abs() < 0.01);
    assert!(ty.abs() < 0.01);
    assert!(!inv);

    // Tilted 30 deg toward 3 o'clock (+X): azimuth = 90 deg (900/3600), altitude = 60 deg (600/900)
    let (tx, ty, inv) = wintab_orientation_to_tilt_deg(900, 600, 3600, 900);
    assert!((tx - 30.0).abs() < 0.1, "expected tx ~ 30, got {tx}");
    assert!(ty.abs() < 0.1, "expected ty ~ 0, got {ty}");
    assert!(!inv);

    // Tilted 30 deg toward 12 o'clock (-Y): azimuth = 0, altitude = 60 deg
    let (tx, ty, inv) = wintab_orientation_to_tilt_deg(0, 600, 3600, 900);
    assert!(tx.abs() < 0.1);
    assert!((ty - (-30.0)).abs() < 0.1, "expected ty ~ -30, got {ty}");
    assert!(!inv);

    // Inverted eraser (negative altitude)
    let (_tx, _ty, inv) = wintab_orientation_to_tilt_deg(1800, -600, 3600, 900);
    assert!(inv);

    // Resolution-aware conversion (TU_CIRCLE with FIX32 3600 << 16 = 0.1 deg per unit):
    // 1) Standard 90 deg cone (axMax = 900, raw alt = 450 -> 45 deg altitude => 45 deg tilt along +X).
    let res_tenths = 3600u32 << 16;
    let (tx, ty, inv) = wintab_orientation_to_tilt_deg_with_res(
        900,
        450,
        3600,
        900,
        WINTAB_TU_CIRCLE,
        res_tenths,
        WINTAB_TU_CIRCLE,
        res_tenths,
    );
    assert!((tx - 45.0).abs() < 0.1, "expected tx ~ 45, got {tx}");
    assert!(ty.abs() < 0.1);
    assert!(!inv);

    // 2) Restricted 60 deg max cone (axMax = 600, res = 3600 << 16): raw alt = 450 means 45 deg
    //    altitude => 45.0 deg tilt (naive raw/axMax scaling would stretch it to 22.5 deg tilt / 67.5 deg alt!).
    let (tx, ty, inv) = wintab_orientation_to_tilt_deg_with_res(
        900,
        450,
        600,
        600,
        WINTAB_TU_CIRCLE,
        res_tenths,
        WINTAB_TU_CIRCLE,
        res_tenths,
    );
    assert!(
        (tx - 45.0).abs() < 0.1,
        "expected restricted cone tx ~ 45, got {tx}"
    );
    assert!(ty.abs() < 0.1);
    assert!(!inv);

    // 3) Zero axResolution falls back cleanly to max scaling (450 / 600 * 90 = 67.5 deg alt => 22.5 deg tilt).
    let (tx, _, _) =
        wintab_orientation_to_tilt_deg_with_res(900, 450, 3600, 600, 0, 0, WINTAB_TU_CIRCLE, 0);
    assert!(
        (tx - 22.5).abs() < 0.1,
        "expected fallback tx ~ 22.5, got {tx}"
    );

    // Twist conversion honors TU_CIRCLE FIX32 resolution and falls back cleanly.
    assert!((wintab_twist_to_deg(900, 1800, WINTAB_TU_CIRCLE, res_tenths) - 90.0).abs() < 0.1);
    assert!((wintab_twist_to_deg(900, 1800, 0, 0) - 180.0).abs() < 0.1);
}

#[test]
fn pressure_normalization_button_edges_and_sample_rate_are_deterministic() {
    assert!((normalize_wintab_pressure(0, 0, 8191) - 0.0).abs() < 1e-6);
    assert!((normalize_wintab_pressure(4096, 0, 8192) - 0.5).abs() < 1e-6);
    assert!((normalize_wintab_pressure(9000, 0, 8191) - 1.0).abs() < 1e-6);
    assert!((normalize_wintab_pressure(100, 100, 100) - 0.0).abs() < 1e-6);
    assert!((normalize_win_ink_pressure(512) - 0.5).abs() < 1e-6);
    assert!((normalize_win_ink_pressure(2048) - 1.0).abs() < 1e-6);

    let mut tracker = TabletButtonTracker::default();
    assert!(tracker.update(0b001).is_empty());
    assert_eq!(
        tracker.update(0b011),
        vec![TabletButtonTransition {
            button: 1,
            pressed: true
        }]
    );
    assert_eq!(
        tracker.update(0b101),
        vec![
            TabletButtonTransition {
                button: 1,
                pressed: false
            },
            TabletButtonTransition {
                button: 2,
                pressed: true
            },
        ]
    );

    let mut rate = SampleRateEstimator::default();
    for i in 0..=100 {
        rate.record(f64::from(i) * 4.0); // 250 Hz (4 ms period)
    }
    assert!((rate.hz() - 250.0).abs() < 1.0, "got {} Hz", rate.hz());
}

#[test]
fn lock_free_ring_buffer_streams_500hz_tablet_burst_in_order() {
    let (prod, cons) = SpscRingBuffer::<WindowsTabletEvent>::new(512).split();
    for i in 0..300 {
        prod.try_push(WindowsTabletEvent::Sample {
            screen_x: 100.0 + f64::from(i),
            screen_y: 200.0 + f64::from(i) * 0.5,
            client_origin_px: None,
            scale_factor: None,
            pressure: (i as f32) / 300.0,
            tilt_x_deg: 12.0,
            tilt_y_deg: -8.0,
            twist_deg: 0.0,
            in_contact: true,
            fresh_contact_start: false,
            eraser: false,
            buttons: 1,
            timestamp_ms: f64::from(i) * 2.0,
            driver: ActiveStylusDriver::Wintab,
        })
        .expect("ring buffer push");
    }

    let mut drained = Vec::new();
    assert_eq!(cons.drain_into(&mut drained), 300);
    assert!(matches!(
        drained.first(),
        Some(WindowsTabletEvent::Sample { screen_x, .. }) if (*screen_x - 100.0).abs() < 1e-6
    ));
    assert!(matches!(
        drained.last(),
        Some(WindowsTabletEvent::Sample { screen_x, .. }) if (*screen_x - 399.0).abs() < 1e-6
    ));
}

#[test]
fn queued_samples_prefer_capture_time_geometry_across_window_move_or_dpi_change() {
    // Packet captured while window sat at (100, 50) on a 1.0x monitor, later drained after
    // dragging to a 2.0x monitor at (2100, 120): capture-time geometry must win.
    let (lx, ly) =
        sample_screen_px_to_logical(350.0, 200.0, Some((100, 50)), Some(1.0), (2100, 120), 2.0);
    assert!((lx - 250.0).abs() < 1e-6);
    assert!((ly - 150.0).abs() < 1e-6);

    // Missing or invalid capture-time values fall back cleanly to current window geometry.
    let (fx, fy) = sample_screen_px_to_logical(2500.0, 420.0, None, Some(0.0), (2100, 120), 2.0);
    assert!((fx - 200.0).abs() < 1e-6);
    assert!((fy - 150.0).abs() < 1e-6);

    let (nx, ny) = sample_screen_px_to_logical(
        2500.0,
        420.0,
        Some((2100, 120)),
        Some(f32::NAN),
        (0, 0),
        2.0,
    );
    assert!((nx - 200.0).abs() < 1e-6);
    assert!((ny - 150.0).abs() < 1e-6);

    let (hx, hy) =
        sample_screen_px_to_logical(2500.0, 420.0, Some((2100, 120)), Some(100.0), (0, 0), 2.0);
    assert!((hx - 200.0).abs() < 1e-6);
    assert!((hy - 150.0).abs() < 1e-6);
}

#[test]
fn controller_and_diagnostics_expose_stylus_runtime_info() {
    clear_input_trace();
    let info = StylusRuntimeInfo {
        requested_pref: StylusBackendPref::Wintab,
        active_driver: ActiveStylusDriver::Wintab,
        wintab_dll_loaded: true,
        device_name: "Wacom Intuos Pro".to_owned(),
        max_pressure: 8192,
        supports_tilt: true,
        supports_rotation: true,
        reported_rate_hz: 200,
        measured_rate_hz: 201.4,
        ink_feedback_suppressed: true,
        fallback_reason: None,
    };
    let mut global_other = StylusRuntimeInfo::for_current_platform(StylusBackendPref::Auto);
    global_other.device_name = "Other Global Process State".to_owned();
    record_stylus_info(global_other);

    let mut ctrl = StudioController::new();
    ctrl.set_stylus_runtime_info(info.clone());
    ctrl.apply_action(
        StudioAction::SetStylusBackend(StylusBackendPref::Wintab),
        1280.0,
        800.0,
    );
    let vm = ctrl.view_model_for_frame(false);
    assert_eq!(vm.stylus_backend, StylusBackendPref::Wintab);
    assert_eq!(vm.stylus_runtime.device_name, "Wacom Intuos Pro");
    assert_eq!(vm.stylus_runtime.max_pressure, 8192);
    assert!(vm
        .stylus_runtime
        .summary_label(false)
        .contains("Wintab Native"));
    assert!(vm.stylus_runtime.summary_label(true).contains("倾角"));

    // Diagnostic export must read the controller's own runtime info rather than global state.
    let snap = ctrl.build_diagnostic_snapshot();
    assert_eq!(snap.stylus.active_driver, ActiveStylusDriver::Wintab);
    assert_eq!(snap.stylus.device_name, "Wacom Intuos Pro");
    assert_eq!(snap.stylus.max_pressure, 8192);
}

#[test]
fn windows_ink_himetric_mapping_preserves_subpixel_and_guards_glitches() {
    // 4K display on negative secondary origin (-3840..0 x 0..2160), digitizer 0..38400 x 0..21600
    let (sx, sy) = map_himetric_to_screen_px(
        19_203,
        10_805,
        (0, 0, 38_400, 21_600),
        (-3840, 0, 0, 2160),
        (-1920, 1081),
    );
    assert!((sx - (-1919.7)).abs() < 1e-6, "got sx={sx}");
    assert!((sy - 1080.5).abs() < 1e-6, "got sy={sy}");

    // Stale/bogus (0, 0) ptHimetricLocationRaw deviates > 4 px from fallback_pixel -> uses fallback
    let (fx, fy) = map_himetric_to_screen_px(
        0,
        0,
        (0, 0, 38_400, 21_600),
        (0, 0, 3840, 2160),
        (1200, 800),
    );
    assert!((fx - 1200.0).abs() < 1e-6);
    assert!((fy - 800.0).abs() < 1e-6);

    // Invalid zero-extent device rect falls back cleanly
    let (ix, iy) =
        map_himetric_to_screen_px(500, 500, (0, 0, 0, 0), (0, 0, 1920, 1080), (640, 480));
    assert!((ix - 640.0).abs() < 1e-6);
    assert!((iy - 480.0).abs() < 1e-6);
}

#[test]
fn wintab_tip_threshold_and_win_ink_primary_contact_exclude_barrel_or_hover_pressure() {
    // Sub-threshold hover pressure with tip button bit 0 cleared must NOT start contact.
    assert!(!wintab_tip_in_contact(0));
    assert!(!wintab_tip_in_contact(0b10));
    assert!(wintab_tip_in_contact(0b01));
    assert!(wintab_tip_in_contact(0b11));

    const POINTER_FLAG_INRANGE: u32 = 0x0000_0002;
    const POINTER_FLAG_INCONTACT: u32 = 0x0000_0004;
    const POINTER_FLAG_FIRSTBUTTON: u32 = 0x0000_0010;
    const POINTER_FLAG_SECONDBUTTON: u32 = 0x0000_0020;

    // Pen touching surface while barrel button is held (INCONTACT | SECONDBUTTON, no FIRSTBUTTON):
    assert!(!win_ink_primary_contact(
        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_SECONDBUTTON,
        false
    ));
    // Normal primary stroke contact:
    assert!(win_ink_primary_contact(
        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON,
        false
    ));
    // Physical tip contact helper keeps tip contact true during `INCONTACT | SECONDBUTTON` (e.g. Temp Eraser):
    assert!(win_ink_tip_in_contact(
        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_SECONDBUTTON,
        false
    ));
    assert!(!win_ink_tip_in_contact(
        POINTER_FLAG_INRANGE | POINTER_FLAG_SECONDBUTTON,
        false
    ));
    assert!(!win_ink_tip_in_contact(
        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON,
        true
    ));
    // Lift-off / pointer leave always ends contact even if flags still carry INCONTACT:
    assert!(!win_ink_primary_contact(
        POINTER_FLAG_INRANGE | POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON,
        true
    ));
}

#[test]
fn wintab_cursor_button_bits_respect_npbutton_and_buttonmap() {
    // Non-standard cursor: 3 physical buttons where CSR_NPBUTTON = 1 (physical idx 1) and
    // CSR_BUTTONMAP maps phys [0, 1, 2] -> logical bits [3, 2, 5].
    let map = [3u8, 2u8, 5u8];
    let bits = resolve_wintab_cursor_button_bits(3, Some(1), Some(&map));
    assert_eq!(
        bits,
        WintabCursorButtonBits {
            tip_mask: 1 << 2,
            barrel1_mask: 1 << 3,
            barrel2_mask: 1 << 5,
        }
    );

    // Raw pkButtons with logical bit 2 (tip) + bit 5 (barrel 2) remaps to canonical bit 0 + bit 2.
    assert_eq!(remap_wintab_buttons((1 << 2) | (1 << 5), bits), 0b101);
    assert!(wintab_tip_in_contact(remap_wintab_buttons(1 << 2, bits)));
    assert!(!wintab_tip_in_contact(remap_wintab_buttons(1 << 3, bits)));

    // Fallback when cursor reports 0 buttons.
    assert_eq!(
        resolve_wintab_cursor_button_bits(0, None, None),
        WintabCursorButtonBits::default()
    );

    // All-zero 32-byte CSR_BUTTONMAP (uninitialized driver table) falls back to identity mapping.
    let zero_map = [0u8; 32];
    assert_eq!(
        resolve_wintab_cursor_button_bits(3, Some(0), Some(&zero_map)),
        WintabCursorButtonBits {
            tip_mask: 1 << 0,
            barrel1_mask: 1 << 1,
            barrel2_mask: 1 << 2,
        }
    );

    // Duplicate logical bit matching tip must not alias barrel1_mask to tip_mask.
    let dup_map = [0u8, 0u8, 2u8];
    assert_eq!(
        resolve_wintab_cursor_button_bits(3, Some(0), Some(&dup_map)),
        WintabCursorButtonBits {
            tip_mask: 1 << 0,
            barrel1_mask: 1 << 2,
            barrel2_mask: 0,
        }
    );
}

#[test]
fn tablet_button_tracker_suppress_held_until_release_blocks_driver_switch_retrigger() {
    let mut tracker = TabletButtonTracker::default();
    assert_eq!(
        tracker.update(1 << 1),
        vec![TabletButtonTransition {
            button: 1,
            pressed: true
        }]
    );

    // Switching drivers while barrel 1 is held must suppress duplicate press on the new driver.
    tracker.suppress_held_until_release();
    assert!(tracker.update(1 << 1).is_empty());

    // Pressing unrelated barrel 2 still emits normally even while barrel 1 is suppressed.
    assert_eq!(
        tracker.update((1 << 1) | (1 << 2)),
        vec![TabletButtonTransition {
            button: 2,
            pressed: true
        }]
    );

    // Physically releasing barrel 1 clears the suppression cleanly without a synthetic edge.
    assert!(tracker.update(1 << 2).is_empty());

    // Next barrel 1 press fires normally again.
    assert_eq!(
        tracker.update((1 << 1) | (1 << 2)),
        vec![TabletButtonTransition {
            button: 1,
            pressed: true
        }]
    );

    // Ordinary focus loss with NO barrel button held preserves a fresh barrel press on refocus.
    tracker.reset();
    tracker.suppress_held_until_release();
    assert_eq!(
        tracker.update(1 << 1),
        vec![TabletButtonTransition {
            button: 1,
            pressed: true
        }]
    );
    assert_eq!(
        tracker.update(0),
        vec![TabletButtonTransition {
            button: 1,
            pressed: false
        }]
    );

    // If no button was held before switching drivers, a fresh barrel press brought in after
    // switching must fire immediately instead of being swallowed by stale reconciliation.
    tracker.reset();
    tracker.suppress_held_on_driver_switch();
    assert_eq!(
        tracker.update(1 << 2),
        vec![TabletButtonTransition {
            button: 2,
            pressed: true
        }]
    );
    assert_eq!(
        tracker.update(0),
        vec![TabletButtonTransition {
            button: 2,
            pressed: false
        }]
    );

    // Cross-driver bit remapping: outgoing driver reports barrel 1 while held, incoming driver
    // numbers that same held switch as barrel 2. First incoming sample must NOT fire a press.
    assert_eq!(
        tracker.update(1 << 1),
        vec![TabletButtonTransition {
            button: 1,
            pressed: true
        }]
    );
    tracker.suppress_held_on_driver_switch();
    assert!(tracker.update(1 << 2).is_empty());
    assert!(tracker.update(1 << 2).is_empty());
    // Release clears suppression; next press fires cleanly.
    assert!(tracker.update(0).is_empty());
    assert_eq!(
        tracker.update(1 << 2),
        vec![TabletButtonTransition {
            button: 2,
            pressed: true
        }]
    );

    // If a held switch was released before the first post-switch packet arrives (sample shows 0),
    // reconciliation clears immediately and the next press fires on the very next sample.
    tracker.suppress_held_on_driver_switch();
    assert!(tracker.update(0).is_empty());
    assert_eq!(
        tracker.update(1 << 1),
        vec![TabletButtonTransition {
            button: 1,
            pressed: true
        }]
    );
}

#[test]
fn wintab_virtual_device_caps_and_serial_wraparound_are_resolved_cleanly() {
    let devices = vec![
        WintabDeviceCaps {
            device_name: "Legacy Touch".to_owned(),
            min_pressure: 0,
            max_pressure: 1024,
            azimuth_max: 0,
            azimuth_units: 0,
            azimuth_resolution: 0,
            altitude_max: 0,
            altitude_units: 0,
            altitude_resolution: 0,
            twist_max: 0,
            twist_units: 0,
            twist_resolution: 0,
            pkt_rate_hz: 100,
            supports_orient: false,
            first_cursor: 0,
            num_cursors: 2,
        },
        WintabDeviceCaps {
            device_name: "Wacom Intuos Pro".to_owned(),
            min_pressure: 0,
            max_pressure: 8191,
            azimuth_max: 3600,
            azimuth_units: WINTAB_TU_CIRCLE,
            azimuth_resolution: 3600 << 16,
            altitude_max: 900,
            altitude_units: WINTAB_TU_CIRCLE,
            altitude_resolution: 3600 << 16,
            twist_max: 3600,
            twist_units: WINTAB_TU_CIRCLE,
            twist_resolution: 3600 << 16,
            pkt_rate_hz: 200,
            supports_orient: true,
            first_cursor: 2,
            num_cursors: 3,
        },
    ];

    assert_eq!(select_wintab_device_caps(0, &[]), None);
    let direct = select_wintab_device_caps(0, &devices).expect("direct device");
    assert_eq!(direct.device_name, "Legacy Touch");
    assert_eq!(direct.max_pressure, 1024);

    // Virtual default context (`u32::MAX`) resolves the 8191-level + tilt tablet instead of querying invalid `WTI_DEVICES + u32::MAX`.
    let virtual_dev = select_wintab_device_caps(u32::MAX, &devices).expect("virtual merged");
    assert_eq!(virtual_dev.device_name, "Wacom Intuos Pro");
    assert_eq!(virtual_dev.max_pressure, 8191);
    assert!(virtual_dev.supports_orient);
    assert_eq!(virtual_dev.azimuth_max, 3600);
    assert_eq!(virtual_dev.altitude_units, WINTAB_TU_CIRCLE);
    assert_eq!(virtual_dev.altitude_resolution, 3600 << 16);

    // Merged device also propagates orientation units/resolution when a higher-pressure tablet lacks tilt.
    let mixed_devices = vec![
        WintabDeviceCaps {
            device_name: "High Pressure Pen Only".to_owned(),
            min_pressure: 0,
            max_pressure: 16383,
            azimuth_max: 0,
            azimuth_units: 0,
            azimuth_resolution: 0,
            altitude_max: 0,
            altitude_units: 0,
            altitude_resolution: 0,
            twist_max: 0,
            twist_units: 0,
            twist_resolution: 0,
            pkt_rate_hz: 200,
            supports_orient: false,
            first_cursor: 0,
            num_cursors: 1,
        },
        devices[1].clone(),
    ];
    let merged = select_wintab_device_caps(u32::MAX, &mixed_devices).expect("mixed merged");
    assert_eq!(merged.max_pressure, 16383);
    assert!(merged.supports_orient);
    assert_eq!(merged.azimuth_units, WINTAB_TU_CIRCLE);
    assert_eq!(merged.azimuth_resolution, 3600 << 16);
    assert_eq!(merged.altitude_units, WINTAB_TU_CIRCLE);
    assert_eq!(merged.altitude_resolution, 3600 << 16);
    assert_eq!(merged.twist_units, WINTAB_TU_CIRCLE);
    assert_eq!(merged.twist_resolution, 3600 << 16);

    // Partial per-device coverage must NOT replace a working merged `u32::MAX` Wintab context.
    assert!(!should_replace_merged_wintab_ctx(2, 1, true));
    assert!(!should_replace_merged_wintab_ctx(2, 2, false));
    assert!(should_replace_merged_wintab_ctx(2, 2, true));

    // Per-cursor capability resolution ensures a 1024-level stylus alongside an 8191-level stylus normalizes cleanly.
    assert_eq!(
        resolve_wintab_caps_for_cursor(0, &devices, &virtual_dev).max_pressure,
        1024
    );
    assert_eq!(
        resolve_wintab_caps_for_cursor(3, &devices, &virtual_dev).max_pressure,
        8191
    );
    assert_eq!(
        resolve_wintab_caps_for_cursor(99, &devices, &virtual_dev).max_pressure,
        8191
    );

    // Serial comparison handles normal progression, equality, past packets, and 32-bit wraparound.
    assert!(wintab_serial_reached(42, 42));
    assert!(wintab_serial_reached(43, 42));
    assert!(!wintab_serial_reached(41, 42));
    assert!(wintab_serial_reached(0, u32::MAX));
    assert!(wintab_serial_reached(3, u32::MAX - 2));
    assert!(!wintab_serial_reached(u32::MAX - 2, 3));
}

#[test]
fn win_ink_cancel_and_button_mapping_preserve_eraser_side_switch() {
    const POINTER_FLAG_INCONTACT: u32 = 0x0000_0004;
    const POINTER_FLAG_FIRSTBUTTON: u32 = 0x0000_0010;
    const POINTER_FLAG_SECONDBUTTON: u32 = 0x0000_0020;
    const POINTER_FLAG_THIRDBUTTON: u32 = 0x0000_0040;
    const POINTER_FLAG_CANCELED: u32 = 0x0000_8000;
    const PEN_FLAG_BARREL: u32 = 0x0000_0001;
    const PEN_FLAG_INVERTED: u32 = 0x0000_0002;
    const PEN_FLAG_ERASER: u32 = 0x0000_0004;

    assert!(!win_ink_pointer_canceled(
        POINTER_FLAG_INCONTACT | POINTER_FLAG_FIRSTBUTTON
    ));
    assert!(win_ink_pointer_canceled(
        POINTER_FLAG_INCONTACT | POINTER_FLAG_CANCELED
    ));

    // Side-switch `PEN_FLAG_ERASER` maps to barrel button 2 without forcing inverted-tail mode.
    assert_eq!(
        map_win_ink_buttons_and_eraser(POINTER_FLAG_FIRSTBUTTON, PEN_FLAG_ERASER, false),
        ((1 << 0) | (1 << 2), false)
    );
    // Physical inverted eraser tip activates `eraser = true` without triggering barrel button 2
    // even when Windows also sets `PEN_FLAG_ERASER`.
    assert_eq!(
        map_win_ink_buttons_and_eraser(
            POINTER_FLAG_FIRSTBUTTON,
            PEN_FLAG_INVERTED | PEN_FLAG_ERASER,
            false
        ),
        (1 << 0, true)
    );
    assert_eq!(
        map_win_ink_buttons_and_eraser(POINTER_FLAG_FIRSTBUTTON, PEN_FLAG_INVERTED, false),
        (1 << 0, true)
    );
    // Barrel switch + third button + up/leave mask clears tip bit 0.
    assert_eq!(
        map_win_ink_buttons_and_eraser(
            POINTER_FLAG_FIRSTBUTTON | POINTER_FLAG_SECONDBUTTON | POINTER_FLAG_THIRDBUTTON,
            PEN_FLAG_BARREL | PEN_FLAG_INVERTED,
            true
        ),
        ((1 << 1) | (1 << 2), true)
    );
}

#[test]
fn wintab_zero_origin_context_preserves_negative_virtual_screen_origin() {
    // 1. Secondary monitor to the left of primary: virtual screen spans -1920..1920 (width 3840).
    // Wintab driver reports lcSysOrg = (0, 0) but full virtual extent (3840, 1080).
    let left_secondary = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, 20_000, -10_000, 0, 0, 3840, 1080, -1920, 0, 3840, 1080,
    );
    let (lx0, _) = left_secondary.map_packet_to_screen_px(0, 0);
    let (lxm, _) = left_secondary.map_packet_to_screen_px(10_000, 0);
    let (lx1, _) = left_secondary.map_packet_to_screen_px(20_000, 0);
    assert!((lx0 - (-1920.0)).abs() < 1e-6, "got lx0={lx0}");
    assert!((lxm - 0.0).abs() < 1e-6, "got lxm={lxm}");
    assert!((lx1 - 1920.0).abs() < 1e-6, "got lx1={lx1}");

    // 2. Secondary monitor above primary: virtual screen Y spans -1080..1080 (height 2160).
    let top_secondary = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, 10_000, 20_000, 0, 0, 1920, -2160, 0, -1080, 1920, 2160,
    );
    let (_, ty_top) = top_secondary.map_packet_to_screen_px(0, 20_000);
    let (_, ty_bottom) = top_secondary.map_packet_to_screen_px(0, 0);
    assert!((ty_top - (-1080.0)).abs() < 1e-6, "got ty_top={ty_top}");
    assert!(
        (ty_bottom - 1080.0).abs() < 1e-6,
        "got ty_bottom={ty_bottom}"
    );

    // 3. Tablet explicitly mapped ONLY to the primary monitor (0..1920 x 0..1080) inside the
    //    (-1920, 0, 3840, 1080) desktop keeps primary origin (0.0..1920.0).
    let primary_only = WintabCoordMapping::from_context_and_virtual_screen(
        0, 0, 10_000, 10_000, 0, 0, 1920, 1080, -1920, 0, 3840, 1080,
    );
    let (px0, _) = primary_only.map_packet_to_screen_px(0, 0);
    let (px1, _) = primary_only.map_packet_to_screen_px(10_000, 0);
    assert!((px0 - 0.0).abs() < 1e-6, "got px0={px0}");
    assert!((px1 - 1920.0).abs() < 1e-6, "got px1={px1}");
}

#[test]
fn wintab_mouse_correlation_and_extra_info_identify_emulated_clicks() {
    assert!(is_win32_tablet_extra_info(0xFF51_5700));
    assert!(is_win32_tablet_extra_info(0xFF51_5783));
    assert!(!is_win32_tablet_extra_info(0));
    assert!(!is_win32_tablet_extra_info(0x1234_5600));

    // Matches within 50ms (`pkTime` vs `GetMessageTime()`) and 6px of a pen transition.
    let ts_1000 = encode_wintab_transition_ts(1_000, 5_000);
    assert!(wintab_mouse_matches_transition(
        (502, 297),
        (500, 300),
        ts_1000,
        1_024,
        5_024
    ));
    // Old `pkTime` (>50ms before `GetMessageTime()`) pushed through during a busy frame must NOT
    // swallow a later genuine physical mouse click even if QPC drain time is fresh.
    assert!(!wintab_mouse_matches_transition(
        (500, 300),
        (500, 300),
        ts_1000,
        1_120,
        5_010
    ));
    // Earlier physical mouse click (`GetMessageTime() < pkTime`) must not be consumed.
    assert!(!wintab_mouse_matches_transition(
        (500, 300),
        (500, 300),
        ts_1000,
        995,
        5_010
    ));
    // 32-bit `pkTime` wraparound across `u32::MAX` works accurately.
    let ts_wrap = encode_wintab_transition_ts(u32::MAX - 5, 5_000);
    assert!(wintab_mouse_matches_transition(
        (500, 300),
        (500, 300),
        ts_wrap,
        10,
        5_016
    ));
    // Zero `pkTime` falls back cleanly to QPC drain delta.
    let ts_qpc_only = encode_wintab_transition_ts(0, 1_000);
    assert!(wintab_mouse_matches_transition(
        (500, 300),
        (500, 300),
        ts_qpc_only,
        9_999,
        1_024
    ));
    assert!(!wintab_mouse_matches_transition(
        (500, 300),
        (500, 300),
        0,
        1_024,
        1_024
    ));
    assert!(!wintab_mouse_matches_transition(
        (500, 300),
        (500, 300),
        ts_qpc_only,
        1_060,
        1_060
    ));
    // Physical mouse elsewhere on screen is untouched even immediately after a pen press.
    assert!(!wintab_mouse_matches_transition(
        (900, 300),
        (500, 300),
        ts_1000,
        1_010,
        5_010
    ));

    // Wintab `pkTime` ordering vs `GetMessageTime()` handles wraparound and zero sentinel.
    assert!(wintab_packet_not_after_msg(1_000, 1_000));
    assert!(wintab_packet_not_after_msg(990, 1_000));
    assert!(!wintab_packet_not_after_msg(1_010, 1_000));
    assert!(!wintab_packet_not_after_msg(0, 1_000));
    assert!(wintab_packet_not_after_msg(u32::MAX - 5, 10));
    assert!(!wintab_packet_not_after_msg(10, u32::MAX - 5));
}

#[test]
fn stationary_barrel_release_does_not_start_stroke_until_moved_or_re_pressed() {
    // Releasing PanCanvas while tip stays stationary at (200, 150) suppresses stroke start.
    let (anchor, suppress) =
        resolve_post_barrel_contact(Some([200.0, 150.0]), 200.0, 150.0, true, true);
    assert_eq!(anchor, Some([200.0, 150.0]));
    assert!(suppress);

    // Sub-threshold tremor (< 1.5 px) keeps suppressing so no accidental paint dot forms on lift.
    let (anchor, suppress) = resolve_post_barrel_contact(anchor, 200.8, 150.5, true, true);
    assert_eq!(anchor, Some([200.0, 150.0]));
    assert!(suppress);

    // Moving >= 1.5 px over a sidebar/panel (`allow_resume_draw = false`) must NOT click UI
    // controls AND must keep the resume anchor intact until returning to the canvas or lifting.
    let (anchor_ui, suppress_ui) = resolve_post_barrel_contact(anchor, 40.0, 150.0, true, false);
    assert_eq!(anchor_ui, Some([200.0, 150.0]));
    assert!(suppress_ui);

    // Returning from the sidebar onto canvas (`allow_resume_draw = true`) clears and resumes.
    let (anchor_back, suppress_back) =
        resolve_post_barrel_contact(anchor_ui, 210.0, 150.0, true, true);
    assert_eq!(anchor_back, None);
    assert!(!suppress_back);

    // Lifting the pen (even over UI) clears the suppression anchor so a fresh tap draws normally.
    let (anchor_lifted, suppress_lifted) =
        resolve_post_barrel_contact(anchor_ui, 40.0, 150.0, false, false);
    assert_eq!(anchor_lifted, None);
    assert!(!suppress_lifted);

    // Moving >= 1.5 px directly on canvas clears suppression and allows drawing to resume.
    let (anchor_moved, suppress_moved) =
        resolve_post_barrel_contact(Some([200.0, 150.0]), 202.0, 150.0, true, true);
    assert_eq!(anchor_moved, None);
    assert!(!suppress_moved);
}

#[test]
fn windows_ink_raw_himetric_pairs_with_raw_pixel_and_wintab_refreshes_on_topology_change() {
    // Fast stroke: Windows predicted ptPixelLocation jumps 8px ahead of ptPixelLocationRaw, which
    // would trip map_himetric_to_screen_px's >4px guard if compared against raw HIMETRIC.
    let (hm, fb_px) =
        select_win_ink_raw_coords((32_768, 16_384), (32_900, 16_450), (960, 540), (968, 544));
    assert_eq!(hm, (32_768, 16_384));
    assert_eq!(fb_px, (960, 540));
    let (sx, sy) = map_himetric_to_screen_px(
        hm.0,
        hm.1,
        (0, 0, 65_536, 32_768),
        (0, 0, 1920, 1080),
        fb_px,
    );
    assert!((sx - 960.0).abs() < 1e-6);
    assert!((sy - 540.0).abs() < 1e-6);

    // Unpopulated raw fields fall back cleanly to predicted coords, except genuine (0, 0) near origin.
    let (hm_zero, fb_zero) = select_win_ink_raw_coords((0, 0), (500, 500), (0, 0), (4, 5));
    assert_eq!(hm_zero, (500, 500));
    assert_eq!(fb_zero, (0, 0));
    let (hm_fb, fb_pred) = select_win_ink_raw_coords((0, 0), (500, 500), (0, 0), (400, 300));
    assert_eq!(hm_fb, (500, 500));
    assert_eq!(fb_pred, (400, 300));

    // Display / topology changes with Wintab contexts:
    let expanded_screen = (-1920, 0, 3840, 1080);
    // 1) Driver default updated (`live != def`) -> Reopen so the new virtual screen takes effect.
    assert_eq!(
        resolve_wintab_sys_refresh(
            expanded_screen,
            Some((0, 0, 1920, 1080)),
            Some((-1920, 0, 3840, -1080)),
        ),
        WintabSysRefreshAction::Reopen
    );
    // 2) Explicit pen-display mapping (e.g. Cintiq 1920x1080 at startup, then a 2nd monitor is
    //    plugged in -> -1920..1920): when both live & default still report 0..1920, KeepLive
    //    preserves the valid pen-display calibration instead of stretching across the new monitor!
    assert_eq!(
        resolve_wintab_sys_refresh(
            expanded_screen,
            Some((0, 0, 1920, 1080)),
            Some((0, 0, 1920, 1080)),
        ),
        WintabSysRefreshAction::KeepLive
    );
    // 3) Intentional single-monitor mapping stays preserved even when `lcSysExtY` carries opposite
    //    signs between live and default (`-1080` vs `+1080`).
    assert_eq!(
        resolve_wintab_sys_refresh(
            (0, 0, 5760, 1080),
            Some((0, 0, 1920, -1080)),
            Some((0, 0, 1920, 1080)),
        ),
        WintabSysRefreshAction::KeepLive
    );

    // Held tip across driver switch, overflow, or focus loss (`UntilReleaseOrFreshContact`)
    // stays suppressed while dragged continuously, but a verified `fresh_contact_start` edge or
    // physical lift clears it immediately.
    assert_eq!(
        step_driver_switch_tip_suppression(
            TipSuppressionMode::UntilReleaseOrFreshContact,
            true,
            false
        ),
        (TipSuppressionMode::UntilReleaseOrFreshContact, true)
    );
    assert_eq!(
        step_driver_switch_tip_suppression(
            TipSuppressionMode::UntilReleaseOrFreshContact,
            true,
            true
        ),
        (TipSuppressionMode::None, false)
    );
    assert_eq!(
        step_driver_switch_tip_suppression(TipSuppressionMode::None, true, false),
        (TipSuppressionMode::None, false)
    );
    assert_eq!(
        step_driver_switch_tip_suppression(
            TipSuppressionMode::UntilReleaseOrFreshContact,
            false,
            false
        ),
        (TipSuppressionMode::None, false)
    );
}

#[test]
fn pending_wintab_mouse_down_defers_stationary_clicks_and_flushes_on_drag_or_timeout() {
    assert_eq!(WintabMouseButton::Left.index(), 0);
    assert_eq!(WintabMouseButton::Right.index(), 1);
    assert_eq!(WintabMouseButton::Middle.index(), 2);

    let captured_mods = DeferredMouseModifiers {
        shift: true,
        ctrl: true,
        ..Default::default()
    };
    let mut pending =
        PendingWintabMouseDown::new(WintabMouseButton::Left, 100.0, 200.0, 1000.0, 1000, true)
            .with_modifiers(captured_mods);
    assert_eq!(pending.button, WintabMouseButton::Left);
    assert_eq!(pending.modifiers, captured_mods);
    assert!(pending.canvas_eligible);
    assert_eq!(
        pending.remaining_wait_ms(1000),
        WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS
    );
    assert!(!pending.is_expired(1000 + WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS - 1));
    assert!(pending.is_expired(1000 + WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS));

    // Sub-threshold jitter within window stays deferred so late Wintab tip packets can cancel it,
    // while buffering the intermediate motion so short mouse drags still replay their stroke path.
    assert!(!pending.should_flush_on_motion(102.0, 202.0, 1005));
    pending.push_motion(102.0, 202.0, 1005.0);
    assert!(!pending.should_flush_on_motion(103.0, 202.5, 1010));
    pending.push_motion(103.0, 202.5, 1010.0);
    assert_eq!(
        pending.buffered_moves,
        vec![(102.0, 202.0, 1005.0), (103.0, 202.5, 1010.0)]
    );

    // Canvas-eligible presses stay deferred past 4 px until timeout so delayed Wintab tip packets
    // (after unshadowed hover jitter) can still cancel synthetic mouse events.
    assert!(!pending.should_flush_on_motion(
        100.0 + WINTAB_AMBIGUOUS_MOUSE_DOWN_MOVE_PX,
        200.0,
        1005
    ));
    assert!(!pending.should_flush_on_motion(120.0, 200.0, 1005));
    // Reaching timeout flushes even if cursor stayed stationary.
    assert!(pending.should_flush_on_motion(
        100.0,
        200.0,
        1000 + WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS
    ));

    // Non-canvas UI widget hits still flush immediately once dragged >= move threshold, while
    // right/middle barrel clicks defer cleanly with their metadata intact.
    let ui_left =
        PendingWintabMouseDown::new(WintabMouseButton::Left, 24.0, 36.0, 1000.0, 1000, false);
    assert!(!ui_left.canvas_eligible);
    assert!(!ui_left.should_flush_on_motion(26.0, 37.0, 1005));
    assert!(ui_left.should_flush_on_motion(24.0 + WINTAB_AMBIGUOUS_MOUSE_DOWN_MOVE_PX, 36.0, 1005));
    let canvas_right =
        PendingWintabMouseDown::new(WintabMouseButton::Right, 50.0, 60.0, 1000.0, 1000, true);
    assert_eq!(canvas_right.button, WintabMouseButton::Right);
    assert!(canvas_right.canvas_eligible);

    // Buffer caps at 64 entries while preserving the final cursor endpoint.
    let mut capped = PendingWintabMouseDown::new(WintabMouseButton::Middle, 0.0, 0.0, 0.0, 0, true);
    for i in 1..=70 {
        capped.push_motion(i as f32 * 0.05, 0.0, f64::from(i));
    }
    assert_eq!(capped.buffered_moves.len(), 64);
    assert_eq!(
        capped.buffered_moves.last().copied(),
        Some((3.5, 0.0, 70.0))
    );

    // A quick click-and-release inside the deferral window keeps awaiting Wintab cancellation
    // until expiry even when cursor moves afterwards, and does not append post-release moves.
    let mut quick_click =
        PendingWintabMouseDown::new(WintabMouseButton::Left, 120.0, 140.0, 500.0, 500, true);
    quick_click.push_motion(121.0, 140.5, 502.0);
    quick_click.record_release(121.5, 141.0, captured_mods);
    quick_click.push_motion(200.0, 220.0, 504.0);
    assert_eq!(quick_click.buffered_moves, vec![(121.0, 140.5, 502.0)]);
    assert_eq!(
        quick_click.pending_release,
        Some((121.5, 141.0, captured_mods))
    );
    assert!(!quick_click.should_flush_on_motion(300.0, 300.0, 510));
    assert!(quick_click.should_flush_on_motion(
        300.0,
        300.0,
        500 + WINTAB_AMBIGUOUS_MOUSE_DOWN_DEFER_MS
    ));
}

#[test]
fn wintab_sample_matches_pending_mouse_requires_proximity_in_space_and_time() {
    let pending =
        PendingWintabMouseDown::new(WintabMouseButton::Right, 100.0, 200.0, 1000.0, 1000, true);

    assert!(wintab_sample_matches_pending_mouse(
        &pending,
        100.0 + WINTAB_PENDING_MOUSE_MATCH_RADIUS_PX,
        200.0,
        1000 + WINTAB_PENDING_MOUSE_MATCH_WINDOW_MS
    ));
    // Unrelated real mouse click on another corner of the window must not be cancelled.
    assert!(!wintab_sample_matches_pending_mouse(
        &pending, 500.0, 200.0, 1005
    ));
    assert!(!wintab_sample_matches_pending_mouse(
        &pending,
        100.0,
        200.0,
        1000 + WINTAB_PENDING_MOUSE_MATCH_WINDOW_MS + 1
    ));

    // Fast pen motion buffered inside the deferral window still matches the native Wintab tip
    // packet near the latest buffered cursor coordinate.
    let mut dragged =
        PendingWintabMouseDown::new(WintabMouseButton::Left, 100.0, 200.0, 1000.0, 1000, true);
    dragged.push_motion(130.0, 200.0, 1008.0);
    assert!(wintab_sample_matches_pending_mouse(
        &dragged, 132.0, 200.0, 1010
    ));
    assert!(!wintab_sample_matches_pending_mouse(
        &dragged, 500.0, 200.0, 1010
    ));
}

#[test]
fn merged_wintab_proximity_and_per_device_upgrade_isolate_multi_tablet_hover() {
    assert!(should_ignore_merged_wintab_proximity_exit(true, true));
    assert!(!should_ignore_merged_wintab_proximity_exit(true, false));
    assert!(!should_ignore_merged_wintab_proximity_exit(false, true));

    // Even if merged context already supported orientation, upgrade multi-tablet setups when all
    // per-device contexts opened cleanly so secondary pen exits stay isolated.
    assert!(should_upgrade_merged_wintab_to_per_device(2, 2, true, true));
    assert!(!should_upgrade_merged_wintab_to_per_device(
        2, 1, true, true
    ));
    assert!(should_upgrade_merged_wintab_to_per_device(
        1, 1, false, true
    ));
    assert!(!should_upgrade_merged_wintab_to_per_device(
        1, 1, false, false
    ));
}

#[test]
fn merged_wintab_contact_retires_only_after_exit_grace_and_owner_silence() {
    assert!(!is_merged_wintab_contact_stale(0, 1_000, 5_000));
    assert!(!is_merged_wintab_contact_stale(
        1_000,
        1_000,
        1_000 + WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS - 1
    ));
    // Active pen still streaming newer packets means the exit came from a secondary tablet.
    assert!(!is_merged_wintab_contact_stale(
        1_000,
        1_100,
        1_000 + WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS
    ));
    // Once both the exit and the last owner packet exceed the grace period, retire ownership.
    assert!(is_merged_wintab_contact_stale(
        1_000,
        990,
        1_000 + WINTAB_MERGED_PROXIMITY_EXIT_GRACE_MS
    ));
}

#[test]
fn windows_tablet_event_keep_for_driver_preserves_incoming_terminal_events() {
    let incoming_prox_out = WindowsTabletEvent::Proximity {
        in_range: false,
        eraser: false,
        timestamp_ms: 10.0,
        driver: ActiveStylusDriver::Wintab,
    };
    let outgoing_prox_out = WindowsTabletEvent::Proximity {
        in_range: false,
        eraser: false,
        timestamp_ms: 9.0,
        driver: ActiveStylusDriver::WindowsInk,
    };
    let incoming_deactivated = WindowsTabletEvent::Deactivated {
        driver: Some(ActiveStylusDriver::Wintab),
    };
    let outgoing_deactivated = WindowsTabletEvent::Deactivated {
        driver: Some(ActiveStylusDriver::WindowsInk),
    };
    let global_deactivated = WindowsTabletEvent::Deactivated { driver: None };
    let incoming_overflow = WindowsTabletEvent::QueueOverflowed {
        driver: Some(ActiveStylusDriver::Wintab),
    };
    let global_overflow = WindowsTabletEvent::QueueOverflowed { driver: None };

    assert!(incoming_prox_out.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(!outgoing_prox_out.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(incoming_deactivated.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(!outgoing_deactivated.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(!global_deactivated.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(incoming_overflow.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(!global_overflow.keep_for_driver(ActiveStylusDriver::Wintab));
    assert!(WindowsTabletEvent::DeviceChanged.keep_for_driver(ActiveStylusDriver::Wintab));
}

#[test]
fn pending_wintab_mouse_down_records_key_up_boundaries_and_ignores_post_release() {
    let ctrl_alt = DeferredMouseModifiers {
        ctrl: true,
        alt: true,
        ..Default::default()
    };
    let ctrl_only = DeferredMouseModifiers {
        ctrl: true,
        ..Default::default()
    };
    let mut pending =
        PendingWintabMouseDown::new(WintabMouseButton::Left, 100.0, 200.0, 1000.0, 1000, true)
            .with_modifiers(ctrl_alt);

    pending.record_key_up(false, ctrl_only);
    pending.push_motion(110.0, 205.0, 1005.0);
    pending.record_key_up(true, DeferredMouseModifiers::default());
    assert_eq!(
        pending.buffered_key_ups,
        vec![
            DeferredMouseKeyUp {
                before_move_index: 0,
                released_space: false,
                modifiers: ctrl_only,
            },
            DeferredMouseKeyUp {
                before_move_index: 1,
                released_space: true,
                modifiers: DeferredMouseModifiers::default(),
            },
        ]
    );

    pending.record_release(112.0, 206.0, DeferredMouseModifiers::default());
    pending.record_key_up(false, DeferredMouseModifiers::default());
    assert_eq!(pending.buffered_key_ups.len(), 2);

    // At the 64-entry move cap, post-key-up motion does not overwrite the final pre-key-up sample.
    let mut capped = PendingWintabMouseDown::new(WintabMouseButton::Left, 0.0, 0.0, 0.0, 0, true)
        .with_modifiers(ctrl_alt);
    for i in 1..=64 {
        capped.push_motion(i as f32, 0.0, f64::from(i));
    }
    capped.record_key_up(false, ctrl_only);
    capped.push_motion(999.0, 0.0, 65.0);
    assert_eq!(capped.buffered_moves.len(), 64);
    assert_eq!(
        capped.buffered_moves.last().copied(),
        Some((64.0, 0.0, 64.0))
    );
    assert_eq!(
        capped.buffered_key_ups,
        vec![DeferredMouseKeyUp {
            before_move_index: 64,
            released_space: false,
            modifiers: ctrl_only,
        }]
    );
}

#[test]
fn win_ink_leave_preserves_contact_only_when_tip_is_down_and_uncanceled() {
    const IN_RANGE: u32 = 0x0000_0002;
    const IN_CONTACT: u32 = 0x0000_0004;
    const CANCELED: u32 = 0x0000_8000;
    const WPARAM_INRANGE: usize = 0x0002_0000;
    const WPARAM_INCONTACT: usize = 0x0004_0000;
    const WPARAM_CANCELED: usize = 0x8000_0000;

    assert!(win_ink_leave_preserves_contact(IN_RANGE | IN_CONTACT));
    assert!(!win_ink_leave_preserves_contact(IN_RANGE));
    assert!(!win_ink_leave_preserves_contact(
        IN_RANGE | IN_CONTACT | CANCELED
    ));

    let hiword_flags = |wparam: usize| -> u32 { ((wparam >> 16) & 0xFFFF) as u32 };
    assert!(win_ink_leave_preserves_contact(hiword_flags(
        WPARAM_INRANGE | WPARAM_INCONTACT | 42
    )));
    assert!(!win_ink_leave_preserves_contact(hiword_flags(
        WPARAM_INRANGE | 42
    )));
    assert!(!win_ink_leave_preserves_contact(hiword_flags(
        WPARAM_INRANGE | WPARAM_INCONTACT | WPARAM_CANCELED | 42
    )));
}

#[test]
fn mouse_press_matches_recent_wintab_barrel_checks_radius_and_window() {
    let recent = Some((240.0, 320.0, 1000));
    assert!(mouse_press_matches_recent_wintab_barrel(
        recent, 248.0, 320.0, 1030
    ));
    assert!(!mouse_press_matches_recent_wintab_barrel(
        None, 240.0, 320.0, 1030
    ));
    assert!(!mouse_press_matches_recent_wintab_barrel(
        recent, 240.0, 320.0, 1051
    ));
    assert!(!mouse_press_matches_recent_wintab_barrel(
        recent, 400.0, 320.0, 1010
    ));
}
