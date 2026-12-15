//! Pure, deterministic window/display DPI scaling and coordinate conversion helpers.
//!
//! Kept free of `sdl3` and `egui` dependencies so all cross-platform DPI math (Windows
//! `PerMonitorV2`, macOS Retina, Linux Wayland/X11) can be verified in headless unit tests.

/// Unified window geometry and DPI scale metrics derived from SDL3 window/display queries.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct DisplayMetrics {
    /// Raw window size reported by `SDL_GetWindowSize`.
    pub window_size: (u32, u32),
    /// Drawable backbuffer pixel size reported by `SDL_GetWindowSizeInPixels`.
    pub pixel_size: (u32, u32),
    /// Effective UI/content scale factor (`pixels_per_point`).
    pub scale_factor: f32,
    /// Logical viewport width in `egui` points / controller viewport units.
    pub logical_w: f32,
    /// Logical viewport height in `egui` points / controller viewport units.
    pub logical_h: f32,
    event_to_logical_x: f32,
    event_to_logical_y: f32,
}

impl DisplayMetrics {
    /// Inverse of pointer mapping. SDL expects client coordinates even for IMM32.
    #[must_use]
    pub fn ime_area(&self, [x, y, w, h]: [f32; 4]) -> [i32; 4] {
        let sx = self.event_to_logical_x;
        let sy = self.event_to_logical_y;
        [
            (x / sx).round() as i32,
            (y / sy).round() as i32,
            (w / sx).round().max(1.) as i32,
            (h / sy).round().max(1.) as i32,
        ]
    }

    /// Derives consistent logical viewport metrics and pointer coordinate conversion factors
    /// from SDL3's `size()`, `size_in_pixels()`, `display_scale()`, and `pixel_density()`.
    #[must_use]
    pub fn from_sdl(
        window_size: (u32, u32),
        pixel_size: (u32, u32),
        display_scale: f32,
        pixel_density: f32,
    ) -> Self {
        let fallback_density = if pixel_density.is_finite() && pixel_density > 0.05 {
            pixel_density
        } else if window_size.0 > 0 && pixel_size.0 > 0 {
            (pixel_size.0 as f32) / (window_size.0 as f32)
        } else {
            1.0
        };

        let scale_factor = if display_scale.is_finite() && (0.25..=8.0).contains(&display_scale) {
            display_scale
        } else {
            fallback_density.clamp(0.25, 8.0)
        };

        let (logical_w, logical_h) = if pixel_size.0 > 0 && pixel_size.1 > 0 {
            (
                (pixel_size.0 as f32 / scale_factor).max(1.0),
                (pixel_size.1 as f32 / scale_factor).max(1.0),
            )
        } else if window_size.0 > 0 && window_size.1 > 0 {
            (
                (window_size.0 as f32 / scale_factor).max(1.0),
                (window_size.1 as f32 / scale_factor).max(1.0),
            )
        } else {
            (1.0, 1.0)
        };

        let event_to_logical_x = if window_size.0 > 0 && pixel_size.0 > 0 {
            logical_w / (window_size.0 as f32)
        } else {
            1.0 / scale_factor
        };
        let event_to_logical_y = if window_size.1 > 0 && pixel_size.1 > 0 {
            logical_h / (window_size.1 as f32)
        } else {
            1.0 / scale_factor
        };

        Self {
            window_size,
            pixel_size,
            scale_factor,
            logical_w,
            logical_h,
            event_to_logical_x,
            event_to_logical_y,
        }
    }

    /// Converts an SDL window-space pointer coordinate into logical viewport points.
    #[must_use]
    pub fn window_to_logical(&self, x: f32, y: f32) -> (f32, f32) {
        (x * self.event_to_logical_x, y * self.event_to_logical_y)
    }

    /// Returns rounded logical viewport dimensions `[width, height]` clamped to at least `1`.
    #[must_use]
    pub fn logical_size_u32(&self) -> [u32; 2] {
        [
            self.logical_w.round().max(1.0) as u32,
            self.logical_h.round().max(1.0) as u32,
        ]
    }

    /// Returns a composite key capturing window size, pixel size, and scale factor bits so
    /// display/DPI changes are detected even when pixel dimensions stay identical.
    #[must_use]
    pub const fn display_key(&self) -> (u32, u32, u32, u32, u32) {
        (
            self.window_size.0,
            self.window_size.1,
            self.pixel_size.0,
            self.pixel_size.1,
            self.scale_factor.to_bits(),
        )
    }
}

/// Computes the initial SDL3 window creation size scaled by the primary display's content
/// scale and clamped to fit comfortably inside the usable display bounds.
#[must_use]
pub fn compute_initial_window_size(
    target_logical_w: u32,
    target_logical_h: u32,
    content_scale: f32,
    usable_bounds: Option<(u32, u32)>,
) -> (u32, u32) {
    let scale = if content_scale.is_finite() && (0.5..=6.0).contains(&content_scale) {
        content_scale
    } else {
        1.0
    };

    let mut w = ((target_logical_w as f32) * scale).round().max(320.0) as u32;
    let mut h = ((target_logical_h as f32) * scale).round().max(240.0) as u32;

    if let Some((uw, uh)) = usable_bounds {
        if uw > 0 && uh > 0 {
            let max_w = ((uw as f32) * 0.92).round().max(1.0) as u32;
            let max_h = ((uh as f32) * 0.90).round().max(1.0) as u32;
            w = w.min(max_w.max(640.min(uw)));
            h = h.min(max_h.max(480.min(uh)));
        }
    }

    (w.max(1), h.max(1))
}

/// Converts a logical-point canvas rect `[min_x, min_y]..[max_x, max_y]` into a clamped
/// physical-pixel scissor rect `[x, y, width, height]` for `wgpu::RenderPass::set_scissor_rect`.
///
/// Uses outward rounding (`floor` on min, `ceil` on max) so fractional DPI never leaves an
/// unpainted 1px seam next to opaque docked UI panels. Returns `[0, 0, 0, 0]` for empty/invalid rects.
#[must_use]
pub fn canvas_rect_to_scissor_px(
    min: [f32; 2],
    max: [f32; 2],
    pixels_per_point: f32,
    surface_size: (u32, u32),
) -> [u32; 4] {
    if surface_size.0 == 0
        || surface_size.1 == 0
        || !pixels_per_point.is_finite()
        || pixels_per_point <= 0.0
        || !min[0].is_finite()
        || !min[1].is_finite()
        || !max[0].is_finite()
        || !max[1].is_finite()
        || max[0] <= min[0]
        || max[1] <= min[1]
    {
        return [0, 0, 0, 0];
    }
    let sw_f = surface_size.0 as f32;
    let sh_f = surface_size.1 as f32;
    let x0 = (min[0] * pixels_per_point).floor().clamp(0.0, sw_f) as u32;
    let y0 = (min[1] * pixels_per_point).floor().clamp(0.0, sh_f) as u32;
    let x1 = (max[0] * pixels_per_point).ceil().clamp(x0 as f32, sw_f) as u32;
    let y1 = (max[1] * pixels_per_point).ceil().clamp(y0 as f32, sh_f) as u32;
    [x0, y0, x1.saturating_sub(x0), y1.saturating_sub(y0)]
}

/// Validates and clamps a persisted window rect `(x, y, width, height)` against the usable
/// bounds `(dx, dy, dw, dh)` of all currently connected displays.
///
/// Picks the display with the largest intersection area (at least `80x40` overlap so a
/// disconnected monitor cleanly falls back to fresh centered sizing) and ensures the titlebar
/// and resize handles stay reachable inside that display's usable bounds.
#[must_use]
pub fn validate_restored_window_rect(
    saved: (i32, i32, u32, u32),
    display_usable_bounds: &[(i32, i32, u32, u32)],
) -> Option<(i32, i32, u32, u32)> {
    let (sx, sy, sw, sh) = saved;
    if sw < 480 || sh < 360 || display_usable_bounds.is_empty() {
        return None;
    }

    let sx0 = i64::from(sx);
    let sy0 = i64::from(sy);
    let sx1 = sx0 + i64::from(sw);
    let sy1 = sy0 + i64::from(sh);

    let mut best: Option<(i64, (i32, i32, u32, u32))> = None;
    for &(dx, dy, dw, dh) in display_usable_bounds {
        if dw == 0 || dh == 0 {
            continue;
        }
        let dx0 = i64::from(dx);
        let dy0 = i64::from(dy);
        let dx1 = dx0 + i64::from(dw);
        let dy1 = dy0 + i64::from(dh);

        let ix = (sx1.min(dx1) - sx0.max(dx0)).max(0);
        let iy = (sy1.min(dy1) - sy0.max(dy0)).max(0);
        if ix < 80 || iy < 40 {
            continue;
        }
        let area = ix.saturating_mul(iy);
        if best.is_none_or(|(best_area, _)| area > best_area) {
            best = Some((area, (dx, dy, dw, dh)));
        }
    }

    let (_, (dx, dy, dw, dh)) = best?;
    let min_w = 480_u32.min(dw.max(1));
    let min_h = 360_u32.min(dh.max(1));
    let clamped_w = sw.clamp(min_w, dw.max(1));
    let clamped_h = sh.clamp(min_h, dh.max(1));

    let min_x = i64::from(dx) - i64::from(clamped_w) + 80;
    let max_x = (i64::from(dx) + i64::from(dw) - 80).max(min_x);
    let clamped_x = sx0.clamp(min_x, max_x) as i32;

    let min_y = i64::from(dy);
    let max_y = (i64::from(dy) + i64::from(dh) - 40).max(min_y);
    let clamped_y = sy0.clamp(min_y, max_y) as i32;

    Some((clamped_x, clamped_y, clamped_w, clamped_h))
}

#[test]
fn ime_area_tracks_window_units_across_displays() {
    for scale in [1., 1.25, 1.5, 2., 1.] {
        let m = DisplayMetrics::from_sdl((1920, 1080), (1920, 1080), scale, 1.);
        let [x, y, _, h] = m.ime_area([100., 200., 1., 20.]);
        assert_eq!(m.window_to_logical(x as f32, y as f32), (100., 200.));
        assert_eq!(h, (20. * scale) as i32);
    }
    let retina = DisplayMetrics::from_sdl((960, 540), (1920, 1080), 2., 2.);
    assert_eq!(retina.ime_area([100., 200., 1., 20.]), [100, 200, 1, 20]);
}
