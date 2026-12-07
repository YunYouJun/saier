use saier_studio::display_metrics::{
    canvas_rect_to_scissor_px, compute_initial_window_size, validate_restored_window_rect,
    DisplayMetrics,
};

fn approx_eq(a: f32, b: f32) -> bool {
    (a - b).abs() < 1e-3
}

#[test]
fn windows_per_monitor_v2_scales_100_to_250_percent() {
    let cases = [
        (1440, 900, 1.0_f32),
        (1800, 1125, 1.25_f32),
        (2160, 1350, 1.5_f32),
        (2880, 1800, 2.0_f32),
        (3600, 2250, 2.5_f32),
    ];
    for (px_w, px_h, scale) in cases {
        // On Windows PerMonitorV2, window.size() == window.size_in_pixels() and pixel_density() == 1.0.
        let m = DisplayMetrics::from_sdl((px_w, px_h), (px_w, px_h), scale, 1.0);
        assert!(approx_eq(m.scale_factor, scale), "scale={scale}");
        assert!(approx_eq(m.logical_w, 1440.0), "logical_w={}", m.logical_w);
        assert!(approx_eq(m.logical_h, 900.0), "logical_h={}", m.logical_h);
        assert_eq!(m.logical_size_u32(), [1440, 900]);

        let (lx, ly) = m.window_to_logical(px_w as f32, px_h as f32);
        assert!(
            approx_eq(lx, m.logical_w),
            "lx={lx}, logical_w={}",
            m.logical_w
        );
        assert!(
            approx_eq(ly, m.logical_h),
            "ly={ly}, logical_h={}",
            m.logical_h
        );

        let (mid_x, mid_y) = m.window_to_logical((px_w as f32) * 0.5, (px_h as f32) * 0.5);
        assert!(approx_eq(mid_x, 720.0));
        assert!(approx_eq(mid_y, 450.0));
    }
}

#[test]
fn windows_drag_from_100_to_200_monitor_preserves_logical_size_and_updates_key() {
    let primary = DisplayMetrics::from_sdl((1440, 900), (1440, 900), 1.0, 1.0);
    let secondary = DisplayMetrics::from_sdl((2880, 1800), (2880, 1800), 2.0, 1.0);

    assert!(approx_eq(primary.logical_w, 1440.0));
    assert!(approx_eq(primary.logical_h, 900.0));
    assert!(approx_eq(secondary.logical_w, 1440.0));
    assert!(approx_eq(secondary.logical_h, 900.0));
    assert_ne!(primary.display_key(), secondary.display_key());

    // Even if pixel dimensions happen to remain identical while scale changes, display_key() must differ.
    let same_pixels_100 = DisplayMetrics::from_sdl((1920, 1080), (1920, 1080), 1.0, 1.0);
    let same_pixels_200 = DisplayMetrics::from_sdl((1920, 1080), (1920, 1080), 2.0, 1.0);
    assert_ne!(same_pixels_100.display_key(), same_pixels_200.display_key());
    assert!(approx_eq(same_pixels_200.logical_w, 960.0));
    assert!(approx_eq(same_pixels_200.logical_h, 540.0));
}

#[test]
fn macos_retina_2x_keeps_identity_window_to_logical_mapping() {
    let m = DisplayMetrics::from_sdl((1440, 900), (2880, 1800), 2.0, 2.0);
    assert!(approx_eq(m.scale_factor, 2.0));
    assert!(approx_eq(m.logical_w, 1440.0));
    assert!(approx_eq(m.logical_h, 900.0));
    assert_eq!(m.logical_size_u32(), [1440, 900]);

    let (lx, ly) = m.window_to_logical(612.5, 408.25);
    assert!(approx_eq(lx, 612.5));
    assert!(approx_eq(ly, 408.25));
}

#[test]
fn linux_wayland_fractional_and_x11_200_percent() {
    // Wayland fractional 150%: window_size is logical points, pixel_size is scaled backbuffer.
    let wayland = DisplayMetrics::from_sdl((1440, 900), (2160, 1350), 1.5, 1.5);
    assert!(approx_eq(wayland.scale_factor, 1.5));
    assert!(approx_eq(wayland.logical_w, 1440.0));
    assert!(approx_eq(wayland.logical_h, 900.0));
    let (wx, wy) = wayland.window_to_logical(1440.0, 900.0);
    assert!(approx_eq(wx, 1440.0));
    assert!(approx_eq(wy, 900.0));

    // X11 200%: window_size == pixel_size, pixel_density == 1.0, display_scale == 2.0.
    let x11 = DisplayMetrics::from_sdl((2880, 1800), (2880, 1800), 2.0, 1.0);
    assert!(approx_eq(x11.scale_factor, 2.0));
    assert!(approx_eq(x11.logical_w, 1440.0));
    assert!(approx_eq(x11.logical_h, 900.0));
    let (xx, xy) = x11.window_to_logical(2880.0, 1800.0);
    assert!(approx_eq(xx, 1440.0));
    assert!(approx_eq(xy, 900.0));
}

#[test]
fn invalid_scale_fallbacks_and_minimized_zero_size_safety() {
    // Zero display_scale falls back to pixel_density.
    let fallback_density = DisplayMetrics::from_sdl((1440, 900), (2880, 1800), 0.0, 2.0);
    assert!(approx_eq(fallback_density.scale_factor, 2.0));
    assert!(approx_eq(fallback_density.logical_w, 1440.0));
    assert!(approx_eq(fallback_density.logical_h, 900.0));

    // NaN display_scale and zero pixel_density fall back to pixel/window ratio.
    let fallback_ratio = DisplayMetrics::from_sdl((1440, 900), (2160, 1350), f32::NAN, 0.0);
    assert!(approx_eq(fallback_ratio.scale_factor, 1.5));
    assert!(approx_eq(fallback_ratio.logical_w, 1440.0));
    assert!(approx_eq(fallback_ratio.logical_h, 900.0));

    // Zero pixel_size (e.g. minimized window) never divides by zero or produces NaN.
    let minimized = DisplayMetrics::from_sdl((0, 0), (0, 0), f32::NAN, 0.0);
    assert!(approx_eq(minimized.scale_factor, 1.0));
    assert!(approx_eq(minimized.logical_w, 1.0));
    assert!(approx_eq(minimized.logical_h, 1.0));
    let (mx, my) = minimized.window_to_logical(100.0, 50.0);
    assert!(mx.is_finite() && my.is_finite());

    // Zero pixel_size with non-zero window_size uses window_size / scale_factor.
    let zero_px_only = DisplayMetrics::from_sdl((2880, 1800), (0, 0), 2.0, 1.0);
    assert!(approx_eq(zero_px_only.logical_w, 1440.0));
    assert!(approx_eq(zero_px_only.logical_h, 900.0));
}

#[test]
fn initial_window_size_scales_and_clamps_to_usable_bounds() {
    // macOS / 100% Windows 1080p
    assert_eq!(
        compute_initial_window_size(1440, 900, 1.0, Some((1920, 1032))),
        (1440, 900)
    );

    // Windows 150% on 1080p: 1440*1.5=2160, 900*1.5=1350 -> clamped to ~92% x ~90% of usable bounds.
    let (w150, h150) = compute_initial_window_size(1440, 900, 1.5, Some((1920, 1032)));
    assert_eq!(w150, (1920.0_f32 * 0.92).round() as u32);
    assert_eq!(h150, (1032.0_f32 * 0.90).round() as u32);

    // Windows 200% on 4K (3840x2160 usable ~3840x2112)
    assert_eq!(
        compute_initial_window_size(1440, 900, 2.0, Some((3840, 2112))),
        (2880, 1800)
    );

    // No usable bounds + invalid scale fallback
    assert_eq!(
        compute_initial_window_size(1440, 900, f32::NAN, None),
        (1440, 900)
    );
}

#[test]
fn canvas_rect_to_scissor_px_maps_1x_and_2x_dpi() {
    assert_eq!(
        canvas_rect_to_scissor_px([296.0, 88.0], [1164.0, 876.0], 1.0, (1440, 900)),
        [296, 88, 868, 788]
    );
    assert_eq!(
        canvas_rect_to_scissor_px([296.0, 88.0], [1164.0, 876.0], 2.0, (2880, 1800)),
        [592, 176, 1736, 1576]
    );
}

#[test]
fn canvas_rect_to_scissor_px_rounds_outward_for_fractional_dpi() {
    // 1.5x: min=(296.5*1.5=444.75 -> 444, 88.5*1.5=132.75 -> 132)
    //       max=(1163.2*1.5=1744.8 -> 1745, 875.1*1.5=1312.65 -> 1313)
    assert_eq!(
        canvas_rect_to_scissor_px([296.5, 88.5], [1163.2, 875.1], 1.5, (2160, 1350)),
        [444, 132, 1301, 1181]
    );

    // 1.25x: min=(100.3*1.25=125.375 -> 125, 50.7*1.25=63.375 -> 63)
    //        max=(500.1*1.25=625.125 -> 626, 400.9*1.25=501.125 -> 502)
    assert_eq!(
        canvas_rect_to_scissor_px([100.3, 50.7], [500.1, 400.9], 1.25, (1800, 1125)),
        [125, 63, 501, 439]
    );
}

#[test]
fn canvas_rect_to_scissor_px_clamps_bounds_and_rejects_empty_or_non_finite() {
    // Negative mins and oversized maxes clamp cleanly to surface bounds.
    assert_eq!(
        canvas_rect_to_scissor_px([-20.0, -10.0], [1600.0, 1000.0], 1.5, (2160, 1350)),
        [0, 0, 2160, 1350]
    );

    // Collapsed, inverted, zero-surface, and non-finite inputs return empty [0, 0, 0, 0].
    assert_eq!(
        canvas_rect_to_scissor_px([100.0, 100.0], [100.0, 200.0], 1.0, (1440, 900)),
        [0, 0, 0, 0]
    );
    assert_eq!(
        canvas_rect_to_scissor_px([200.0, 100.0], [100.0, 200.0], 1.0, (1440, 900)),
        [0, 0, 0, 0]
    );
    assert_eq!(
        canvas_rect_to_scissor_px([10.0, 10.0], [100.0, 100.0], 1.0, (0, 900)),
        [0, 0, 0, 0]
    );
    assert_eq!(
        canvas_rect_to_scissor_px([f32::NAN, 10.0], [100.0, 100.0], 1.0, (1440, 900)),
        [0, 0, 0, 0]
    );
    assert_eq!(
        canvas_rect_to_scissor_px([10.0, 10.0], [100.0, 100.0], 0.0, (1440, 900)),
        [0, 0, 0, 0]
    );
}

#[test]
fn validate_restored_window_rect_handles_multimonitor_and_disconnects() {
    let displays = [
        (0, 0, 1920, 1032),     // primary 1080p
        (-2560, 0, 2560, 1400), // secondary 1440p positioned to the left (negative X)
        (1920, 0, 3840, 2112),  // secondary 4K positioned to the right
    ];

    // Valid rect on primary display
    assert_eq!(
        validate_restored_window_rect((120, 80, 1440, 900), &displays),
        Some((120, 80, 1440, 900))
    );

    // Valid rect on left-positioned secondary monitor with negative X
    assert_eq!(
        validate_restored_window_rect((-2200, 100, 1800, 1100), &displays),
        Some((-2200, 100, 1800, 1100))
    );

    // Disconnected monitor (e.g. far right monitor removed) falls back to None
    let only_primary = [(0, 0, 1920, 1032)];
    assert_eq!(
        validate_restored_window_rect((2200, 100, 1440, 900), &only_primary),
        None
    );

    // Oversized window and negative titlebar Y clamp cleanly inside primary usable bounds
    assert_eq!(
        validate_restored_window_rect((100, -50, 2400, 1400), &only_primary),
        Some((100, 0, 1920, 1032))
    );

    // Undersized saved dimensions (< 480x360) are rejected
    assert_eq!(
        validate_restored_window_rect((100, 100, 320, 900), &only_primary),
        None
    );
    assert_eq!(
        validate_restored_window_rect((100, 100, 1440, 240), &only_primary),
        None
    );
}
