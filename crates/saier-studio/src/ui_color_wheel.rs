use egui::{
    Color32, ColorImage, CornerRadius, CursorIcon, Pos2, Rect, RichText, Shape, Stroke,
    TextureOptions, Ui, Vec2,
};

use saier_studio::controller::{StudioAction, StudioViewModel};
use saier_studio::prefs::ColorWheelStyle;
use saier_studio::scratchpad::ScratchpadState;

use crate::ui_icons::{paint_checker_circle, IconKind};
use crate::ui_kit::{
    card_frame, chevron_collapsing_icon, pill_button, stroke_subtle, studio_button,
    studio_icon_button, ButtonSize, ButtonVariant, GlyphKind, ThemePalette,
};

const WHEEL_PX: usize = 448;
const RING_OUTER: f32 = 0.485;
const RING_INNER: f32 = 0.382;
const SQUARE_HALF: f32 = 0.256;
const DISC_RADIUS: f32 = 0.340;
const TRI_RADIUS: f32 = 0.352;

/// -150° so Red (H=0) sits at 10 o'clock, Yellow (60°) at 12 o'clock, Green (120°) at 2 o'clock,
/// Cyan (180°) at 4 o'clock, Blue (240°) at 6 o'clock, Magenta (300°) at 8 o'clock — matching SAI2.
const HUE_ANGLE_OFFSET: f32 = -5.0 * std::f32::consts::FRAC_PI_6;

const ILLUSTRATION_SWATCHES: [[f32; 4]; 12] = [
    [0.09, 0.10, 0.14, 1.0],
    [0.98, 0.98, 0.98, 1.0],
    [0.145, 0.388, 0.922, 1.0],
    [0.024, 0.714, 0.831, 1.0],
    [0.133, 0.773, 0.369, 1.0],
    [0.980, 0.800, 0.082, 1.0],
    [1.000, 0.420, 0.290, 1.0],
    [0.925, 0.282, 0.600, 1.0],
    [0.545, 0.361, 0.965, 1.0],
    [0.961, 0.816, 0.729, 1.0],
    [0.643, 0.424, 0.357, 1.0],
    [0.376, 0.431, 0.545, 1.0],
];

/// Active sub-tab inside the docked Color panel.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub enum ColorPanelTab {
    #[default]
    Wheel,
    Swatches,
    Scratchpad,
}

/// Which region of the color wheel owns the active pointer drag.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum ActiveWheelDrag {
    #[default]
    None,
    Ring,
    Sv,
}

/// Cached multi-style HSV color wheel texture, drag state, persistent HSV, and Scratchpad.
pub struct ColorWheelCache {
    pub active_tab: ColorPanelTab,
    ring_base_pixels: Vec<u8>,
    working_pixels: Vec<u8>,
    texture: Option<egui::TextureHandle>,
    last_hue_q: i32,
    last_style: Option<ColorWheelStyle>,
    cached_hsv: [f32; 3],
    last_synced_rgb: Option<[f32; 3]>,
    active_drag: ActiveWheelDrag,
    last_drag_pos: Option<Pos2>,
    scratchpad: ScratchpadState,
    scratchpad_tex: Option<egui::TextureHandle>,
    scratchpad_rev: u64,
}

impl Default for ColorWheelCache {
    fn default() -> Self {
        Self {
            active_tab: ColorPanelTab::default(),
            ring_base_pixels: Vec::new(),
            working_pixels: Vec::new(),
            texture: None,
            last_hue_q: -1,
            last_style: None,
            cached_hsv: [0.0, 0.85, 0.9],
            last_synced_rgb: None,
            active_drag: ActiveWheelDrag::None,
            last_drag_pos: None,
            scratchpad: ScratchpadState::default(),
            scratchpad_tex: None,
            scratchpad_rev: 0,
        }
    }
}

#[must_use]
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(1.0) * 6.0;
    let i = h.floor() as i32;
    let f = h - (i as f32);
    let p = v * (1.0 - s);
    let q = v * (1.0 - f * s);
    let t = v * (1.0 - (1.0 - f) * s);
    match i.rem_euclid(6) {
        0 => [v, t, p],
        1 => [q, v, p],
        2 => [p, v, t],
        3 => [p, q, v],
        4 => [t, p, v],
        _ => [v, p, q],
    }
}

#[must_use]
pub fn rgb_to_hsv(r: f32, g: f32, b: f32) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let v = max;
    let s = if max > 1e-5 { d / max } else { 0.0 };
    let h = if d <= 1e-5 {
        0.0
    } else if (max - r).abs() <= 1e-6 {
        ((g - b) / d + if g < b { 6.0 } else { 0.0 }) / 6.0
    } else if (max - g).abs() <= 1e-6 {
        ((b - r) / d + 2.0) / 6.0
    } else {
        ((r - g) / d + 4.0) / 6.0
    };
    [h.rem_euclid(1.0), s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)]
}

#[inline]
#[must_use]
pub(crate) fn hue_to_angle(hue: f32) -> f32 {
    hue.rem_euclid(1.0) * std::f32::consts::TAU + HUE_ANGLE_OFFSET
}

#[inline]
#[must_use]
pub(crate) fn angle_to_hue(angle_rad: f32) -> f32 {
    ((angle_rad - HUE_ANGLE_OFFSET) / std::f32::consts::TAU).rem_euclid(1.0)
}

#[inline]
fn wrap_pi(angle: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    let mut a = (angle + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI;
    if a <= -std::f32::consts::PI {
        a += tau;
    }
    a
}

#[inline]
#[must_use]
pub(crate) fn square_pos_to_sv(dx: f32, dy: f32) -> (f32, f32) {
    let s = ((dx + SQUARE_HALF) / (2.0 * SQUARE_HALF)).clamp(0.0, 1.0);
    let v = (1.0 - (dy + SQUARE_HALF) / (2.0 * SQUARE_HALF)).clamp(0.0, 1.0);
    (s, v)
}

#[inline]
#[must_use]
pub(crate) fn sv_to_square_pos(s: f32, v: f32) -> (f32, f32) {
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let dx = (s * 2.0 - 1.0) * SQUARE_HALF;
    let dy = (1.0 - v * 2.0) * SQUARE_HALF;
    (dx, dy)
}

#[inline]
#[must_use]
pub(crate) fn disc_pos_to_sv(dx: f32, dy: f32) -> (f32, f32) {
    let r = dx.hypot(dy);
    let scale = if r > DISC_RADIUS {
        DISC_RADIUS / r
    } else {
        1.0
    };
    let nx = (dx * scale / DISC_RADIUS).clamp(-1.0, 1.0);
    let ny = (dy * scale / DISC_RADIUS).clamp(-1.0, 1.0);
    let v = ((1.0 - ny) * 0.5).clamp(0.0, 1.0);
    let chord = (1.0 - ny * ny).max(1e-4).sqrt();
    let s = ((nx / chord) * 0.5 + 0.5).clamp(0.0, 1.0);
    (s, v)
}

#[inline]
#[must_use]
pub(crate) fn sv_to_disc_pos(s: f32, v: f32) -> (f32, f32) {
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let ny = 1.0 - 2.0 * v;
    let chord = (1.0 - ny * ny).max(0.0).sqrt();
    let nx = (2.0 * s - 1.0) * chord;
    (nx * DISC_RADIUS, ny * DISC_RADIUS)
}

#[inline]
#[must_use]
pub(crate) fn triangle_vertices(hue: f32) -> ([f32; 2], [f32; 2], [f32; 2]) {
    let a0 = hue_to_angle(hue);
    let a1 = a0 + std::f32::consts::TAU / 3.0;
    let a2 = a0 + 2.0 * std::f32::consts::TAU / 3.0;
    let p_h = [a0.cos() * TRI_RADIUS, a0.sin() * TRI_RADIUS];
    let p_w = [a1.cos() * TRI_RADIUS, a1.sin() * TRI_RADIUS];
    let p_k = [a2.cos() * TRI_RADIUS, a2.sin() * TRI_RADIUS];
    (p_h, p_w, p_k)
}

#[inline]
fn barycentric(px: f32, py: f32, a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> (f32, f32, f32) {
    let v0x = b[0] - a[0];
    let v0y = b[1] - a[1];
    let v1x = c[0] - a[0];
    let v1y = c[1] - a[1];
    let denom = v0x * v1y - v1x * v0y;
    if denom.abs() < 1e-8 {
        return (1.0, 0.0, 0.0);
    }
    let inv = 1.0 / denom;
    let v2x = px - a[0];
    let v2y = py - a[1];
    let wb = (v2x * v1y - v1x * v2y) * inv;
    let wc = (v0x * v2y - v2x * v0y) * inv;
    let wa = 1.0 - wb - wc;
    (wa, wb, wc)
}

#[inline]
fn closest_point_on_segment(px: f32, py: f32, a: [f32; 2], b: [f32; 2]) -> [f32; 2] {
    let abx = b[0] - a[0];
    let aby = b[1] - a[1];
    let len_sq = abx * abx + aby * aby;
    if len_sq < 1e-10 {
        return a;
    }
    let t = (((px - a[0]) * abx + (py - a[1]) * aby) / len_sq).clamp(0.0, 1.0);
    [a[0] + abx * t, a[1] + aby * t]
}

#[inline]
fn clamp_point_to_triangle(px: f32, py: f32, a: [f32; 2], b: [f32; 2], c: [f32; 2]) -> [f32; 2] {
    let (wa, wb, wc) = barycentric(px, py, a, b, c);
    if wa >= 0.0 && wb >= 0.0 && wc >= 0.0 {
        return [px, py];
    }
    let c0 = closest_point_on_segment(px, py, a, b);
    let c1 = closest_point_on_segment(px, py, b, c);
    let c2 = closest_point_on_segment(px, py, c, a);
    let d0 = (px - c0[0]).powi(2) + (py - c0[1]).powi(2);
    let d1 = (px - c1[0]).powi(2) + (py - c1[1]).powi(2);
    let d2 = (px - c2[0]).powi(2) + (py - c2[1]).powi(2);
    if d0 <= d1 && d0 <= d2 {
        c0
    } else if d1 <= d2 {
        c1
    } else {
        c2
    }
}

#[must_use]
pub(crate) fn triangle_pos_to_sv(dx: f32, dy: f32, hue: f32, fallback_s: f32) -> (f32, f32) {
    let (p_h, p_w, p_k) = triangle_vertices(hue);
    let q = clamp_point_to_triangle(dx, dy, p_h, p_w, p_k);
    let (mut w_h, mut w_w, mut w_k) = barycentric(q[0], q[1], p_h, p_w, p_k);
    w_h = w_h.max(0.0);
    w_w = w_w.max(0.0);
    w_k = w_k.max(0.0);
    let sum = (w_h + w_w + w_k).max(1e-6);
    w_h /= sum;
    w_w /= sum;
    let v = (w_h + w_w).clamp(0.0, 1.0);
    let s = if v > 1e-4 {
        (w_h / v).clamp(0.0, 1.0)
    } else {
        fallback_s.clamp(0.0, 1.0)
    };
    (s, v)
}

#[inline]
#[must_use]
pub(crate) fn sv_to_triangle_pos(s: f32, v: f32, hue: f32) -> (f32, f32) {
    let s = s.clamp(0.0, 1.0);
    let v = v.clamp(0.0, 1.0);
    let (p_h, p_w, p_k) = triangle_vertices(hue);
    let w_h = s * v;
    let w_w = (1.0 - s) * v;
    let w_k = 1.0 - v;
    (
        w_h * p_h[0] + w_w * p_w[0] + w_k * p_k[0],
        w_h * p_h[1] + w_w * p_w[1] + w_k * p_k[1],
    )
}

fn sv_to_norm_pos(style: ColorWheelStyle, h: f32, s: f32, v: f32) -> (f32, f32) {
    match style {
        ColorWheelStyle::Sai2Square => sv_to_square_pos(s, v),
        ColorWheelStyle::ProcreateDisc => sv_to_disc_pos(s, v),
        ColorWheelStyle::Triangle => sv_to_triangle_pos(s, v, h),
    }
}

fn norm_pos_to_sv(style: ColorWheelStyle, dx: f32, dy: f32, h: f32, fallback_s: f32) -> (f32, f32) {
    match style {
        ColorWheelStyle::Sai2Square => square_pos_to_sv(dx, dy),
        ColorWheelStyle::ProcreateDisc => disc_pos_to_sv(dx, dy),
        ColorWheelStyle::Triangle => triangle_pos_to_sv(dx, dy, h, fallback_s),
    }
}

#[must_use]
pub(crate) fn classify_wheel_hit(dx: f32, dy: f32, style: ColorWheelStyle) -> ActiveWheelDrag {
    let r = dx.hypot(dy);
    if r > RING_OUTER + 0.035 {
        return ActiveWheelDrag::None;
    }
    match style {
        ColorWheelStyle::Sai2Square => {
            if dx.abs() <= SQUARE_HALF && dy.abs() <= SQUARE_HALF {
                ActiveWheelDrag::Sv
            } else if r >= RING_INNER - 0.025 {
                ActiveWheelDrag::Ring
            } else {
                ActiveWheelDrag::Sv
            }
        }
        ColorWheelStyle::ProcreateDisc => {
            if r <= DISC_RADIUS + 0.015 {
                ActiveWheelDrag::Sv
            } else if r >= (RING_INNER + DISC_RADIUS) * 0.5 {
                ActiveWheelDrag::Ring
            } else {
                ActiveWheelDrag::Sv
            }
        }
        ColorWheelStyle::Triangle => {
            if r < RING_INNER - 0.015 {
                ActiveWheelDrag::Sv
            } else {
                ActiveWheelDrag::Ring
            }
        }
    }
}

impl ColorWheelCache {
    /// Synchronizes cached HSV from external model RGB while preserving hue on achromatic colors
    /// and avoiding floating-point drift on echoes of values emitted by this widget.
    pub(crate) fn sync_hsv_from_rgb(&mut self, rgb: [f32; 3]) -> [f32; 3] {
        let eps = 1.5 / 255.0;
        if let Some(prev) = self.last_synced_rgb {
            if (prev[0] - rgb[0]).abs() <= eps
                && (prev[1] - rgb[1]).abs() <= eps
                && (prev[2] - rgb[2]).abs() <= eps
            {
                return self.cached_hsv;
            }
        }
        let [nh, ns, nv] = rgb_to_hsv(rgb[0], rgb[1], rgb[2]);
        let h = if ns < 1e-4 || nv < 1e-4 {
            self.cached_hsv[0]
        } else {
            nh
        };
        let s = if nv < 1e-4 { self.cached_hsv[1] } else { ns };
        self.cached_hsv = [h, s, nv];
        self.last_synced_rgb = Some(rgb);
        self.cached_hsv
    }

    fn set_hsv_internal(&mut self, hsv: [f32; 3]) -> [f32; 3] {
        let h = hsv[0].rem_euclid(1.0);
        let s = hsv[1].clamp(0.0, 1.0);
        let v = hsv[2].clamp(0.0, 1.0);
        let rgb = hsv_to_rgb(h, s, v);
        self.cached_hsv = [h, s, v];
        self.last_synced_rgb = Some(rgb);
        rgb
    }

    fn ensure_ring_base(&mut self) {
        let expected_len = WHEEL_PX * WHEEL_PX * 4;
        if self.ring_base_pixels.len() == expected_len {
            return;
        }
        self.ring_base_pixels = build_ring_base_pixels();
        self.working_pixels = self.ring_base_pixels.clone();
    }

    fn ensure_texture(
        &mut self,
        ctx: &egui::Context,
        style: ColorWheelStyle,
        hue: f32,
    ) -> &egui::TextureHandle {
        self.ensure_ring_base();
        let hue_q = (hue.rem_euclid(1.0) * 1440.0).round() as i32;
        if self.texture.is_none() || self.last_hue_q != hue_q || self.last_style != Some(style) {
            self.working_pixels.copy_from_slice(&self.ring_base_pixels);
            match style {
                ColorWheelStyle::Sai2Square => rasterize_sv_square(&mut self.working_pixels, hue),
                ColorWheelStyle::ProcreateDisc => rasterize_sv_disc(&mut self.working_pixels, hue),
                ColorWheelStyle::Triangle => rasterize_sv_triangle(&mut self.working_pixels, hue),
            }
            let img =
                ColorImage::from_rgba_unmultiplied([WHEEL_PX, WHEEL_PX], &self.working_pixels);
            match &mut self.texture {
                Some(tex) => tex.set(img, TextureOptions::LINEAR),
                None => {
                    self.texture = Some(ctx.load_texture(
                        "saier_multi_style_color_wheel",
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            self.last_hue_q = hue_q;
            self.last_style = Some(style);
        }
        self.texture.as_ref().expect("wheel texture initialized")
    }
}

fn build_ring_base_pixels() -> Vec<u8> {
    let mut pixels = vec![0u8; WHEEL_PX * WHEEL_PX * 4];
    let size_f = WHEEL_PX as f32;
    let aa = 1.25 / size_f;

    for py in 0..WHEEL_PX {
        let vy = ((py as f32 + 0.5) / size_f) - 0.5;
        for px in 0..WHEEL_PX {
            let ux = ((px as f32 + 0.5) / size_f) - 0.5;
            let r = ux.hypot(vy);
            if r >= RING_INNER - aa && r <= RING_OUTER + aa {
                let outer_a = ((RING_OUTER + aa - r) / (2.0 * aa)).clamp(0.0, 1.0);
                let inner_a = ((r - (RING_INNER - aa)) / (2.0 * aa)).clamp(0.0, 1.0);
                let alpha = outer_a.min(inner_a);
                let ring_h = angle_to_hue(vy.atan2(ux));
                let rgb = hsv_to_rgb(ring_h, 1.0, 1.0);
                let idx = (py * WHEEL_PX + px) * 4;
                pixels[idx] = (rgb[0] * 255.0).round() as u8;
                pixels[idx + 1] = (rgb[1] * 255.0).round() as u8;
                pixels[idx + 2] = (rgb[2] * 255.0).round() as u8;
                pixels[idx + 3] = (alpha * 255.0).round() as u8;
            }
        }
    }
    pixels
}

fn rasterize_sv_square(pixels: &mut [u8], hue: f32) {
    let size_f = WHEEL_PX as f32;
    let aa = 1.0 / size_f;
    let pure = hsv_to_rgb(hue, 1.0, 1.0);
    let min_px = (((0.5 - SQUARE_HALF - aa) * size_f).floor() as isize).max(0) as usize;
    let max_px =
        (((0.5 + SQUARE_HALF + aa) * size_f).ceil() as isize).min(WHEEL_PX as isize - 1) as usize;

    for py in min_px..=max_px {
        let vy = ((py as f32 + 0.5) / size_f) - 0.5;
        let dy_edge = SQUARE_HALF - vy.abs();
        let ay = ((dy_edge + aa) / (2.0 * aa)).clamp(0.0, 1.0);
        if ay <= 0.0 {
            continue;
        }
        let v = (1.0 - (vy + SQUARE_HALF) / (2.0 * SQUARE_HALF)).clamp(0.0, 1.0);
        for px in min_px..=max_px {
            let ux = ((px as f32 + 0.5) / size_f) - 0.5;
            let dx_edge = SQUARE_HALF - ux.abs();
            let ax = ((dx_edge + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let alpha = ax.min(ay);
            if alpha <= 0.0 {
                continue;
            }
            let s = ((ux + SQUARE_HALF) / (2.0 * SQUARE_HALF)).clamp(0.0, 1.0);
            let base = 1.0 - s;
            let r = v * (base + s * pure[0]);
            let g = v * (base + s * pure[1]);
            let b = v * (base + s * pure[2]);
            let idx = (py * WHEEL_PX + px) * 4;
            pixels[idx] = (r * 255.0).round() as u8;
            pixels[idx + 1] = (g * 255.0).round() as u8;
            pixels[idx + 2] = (b * 255.0).round() as u8;
            pixels[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }
}

fn rasterize_sv_disc(pixels: &mut [u8], hue: f32) {
    let size_f = WHEEL_PX as f32;
    let aa = 1.25 / size_f;
    let pure = hsv_to_rgb(hue, 1.0, 1.0);
    let min_px = (((0.5 - DISC_RADIUS - aa) * size_f).floor() as isize).max(0) as usize;
    let max_px =
        (((0.5 + DISC_RADIUS + aa) * size_f).ceil() as isize).min(WHEEL_PX as isize - 1) as usize;

    for py in min_px..=max_px {
        let vy = ((py as f32 + 0.5) / size_f) - 0.5;
        let ny = (vy / DISC_RADIUS).clamp(-1.0, 1.0);
        let v = ((1.0 - ny) * 0.5).clamp(0.0, 1.0);
        let chord = (1.0 - ny * ny).max(1e-4).sqrt();
        for px in min_px..=max_px {
            let ux = ((px as f32 + 0.5) / size_f) - 0.5;
            let r = ux.hypot(vy);
            if r > DISC_RADIUS + aa {
                continue;
            }
            let alpha = ((DISC_RADIUS + aa - r) / (2.0 * aa)).clamp(0.0, 1.0);
            let nx = (ux / DISC_RADIUS).clamp(-1.0, 1.0);
            let s = ((nx / chord) * 0.5 + 0.5).clamp(0.0, 1.0);
            let base = 1.0 - s;
            let idx = (py * WHEEL_PX + px) * 4;
            pixels[idx] = (v * (base + s * pure[0]) * 255.0).round() as u8;
            pixels[idx + 1] = (v * (base + s * pure[1]) * 255.0).round() as u8;
            pixels[idx + 2] = (v * (base + s * pure[2]) * 255.0).round() as u8;
            pixels[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }
}

fn rasterize_sv_triangle(pixels: &mut [u8], hue: f32) {
    let size_f = WHEEL_PX as f32;
    let aa = 1.25 / size_f;
    let pure = hsv_to_rgb(hue, 1.0, 1.0);
    let (p_h, p_w, p_k) = triangle_vertices(hue);

    let min_x = p_h[0].min(p_w[0]).min(p_k[0]) - aa;
    let max_x = p_h[0].max(p_w[0]).max(p_k[0]) + aa;
    let min_y = p_h[1].min(p_w[1]).min(p_k[1]) - aa;
    let max_y = p_h[1].max(p_w[1]).max(p_k[1]) + aa;

    let x0 = (((min_x + 0.5) * size_f).floor() as isize).max(0) as usize;
    let x1 = (((max_x + 0.5) * size_f).ceil() as isize).min(WHEEL_PX as isize - 1) as usize;
    let y0 = (((min_y + 0.5) * size_f).floor() as isize).max(0) as usize;
    let y1 = (((max_y + 0.5) * size_f).ceil() as isize).min(WHEEL_PX as isize - 1) as usize;

    let edge_len = (p_w[0] - p_h[0]).hypot(p_w[1] - p_h[1]).max(1e-6);
    let inv_edge = 1.0 / edge_len;
    let e0 = [p_w[0] - p_h[0], p_w[1] - p_h[1]];
    let e1 = [p_k[0] - p_w[0], p_k[1] - p_w[1]];
    let e2 = [p_h[0] - p_k[0], p_h[1] - p_k[1]];

    for py in y0..=y1 {
        let vy = ((py as f32 + 0.5) / size_f) - 0.5;
        for px in x0..=x1 {
            let ux = ((px as f32 + 0.5) / size_f) - 0.5;
            let d0 = (e0[0] * (vy - p_h[1]) - e0[1] * (ux - p_h[0])) * inv_edge;
            let d1 = (e1[0] * (vy - p_w[1]) - e1[1] * (ux - p_w[0])) * inv_edge;
            let d2 = (e2[0] * (vy - p_k[1]) - e2[1] * (ux - p_k[0])) * inv_edge;
            let min_d = d0.min(d1).min(d2);
            if min_d < -aa {
                continue;
            }
            let alpha = ((min_d + aa) / (2.0 * aa)).clamp(0.0, 1.0);
            let (mut w_h, mut w_w, mut w_k) = barycentric(ux, vy, p_h, p_w, p_k);
            w_h = w_h.max(0.0);
            w_w = w_w.max(0.0);
            w_k = w_k.max(0.0);
            let sum = (w_h + w_w + w_k).max(1e-6);
            w_h /= sum;
            w_w /= sum;
            let r = (w_h * pure[0] + w_w).clamp(0.0, 1.0);
            let g = (w_h * pure[1] + w_w).clamp(0.0, 1.0);
            let b = (w_h * pure[2] + w_w).clamp(0.0, 1.0);
            let idx = (py * WHEEL_PX + px) * 4;
            pixels[idx] = (r * 255.0).round() as u8;
            pixels[idx + 1] = (g * 255.0).round() as u8;
            pixels[idx + 2] = (b * 255.0).round() as u8;
            pixels[idx + 3] = (alpha * 255.0).round() as u8;
        }
    }
}

/// Luminance-adaptive hollow double-ring reticle so the exact picked color remains visible inside.
fn paint_hollow_reticle(
    painter: &egui::Painter,
    center: Pos2,
    base_radius: f32,
    underlying_rgb: [f32; 3],
    is_active: bool,
) {
    let luma = 0.299 * underlying_rgb[0] + 0.587 * underlying_rgb[1] + 0.114 * underlying_rgb[2];
    let radius = base_radius + if is_active { 1.4 } else { 0.0 };
    let (inner_color, outer_color) = if luma >= 0.54 {
        (
            Color32::from_rgb(24, 26, 30),
            Color32::from_white_alpha(200),
        )
    } else {
        (Color32::WHITE, Color32::from_black_alpha(175))
    };
    painter.circle_stroke(center, radius + 1.15, Stroke::new(1.1, outer_color));
    painter.circle_stroke(center, radius, Stroke::new(1.8, inner_color));
}

fn paint_wheel_style_icon(
    painter: &egui::Painter,
    center: Pos2,
    style: ColorWheelStyle,
    color: Color32,
) {
    let r = 4.6;
    let stroke = Stroke::new(1.15, color);
    painter.circle_stroke(center, r, stroke);
    match style {
        ColorWheelStyle::Sai2Square => {
            let s = 2.6;
            painter.rect_stroke(
                Rect::from_center_size(center, Vec2::splat(s * 2.0)),
                CornerRadius::ZERO,
                Stroke::new(1.0, color),
                egui::StrokeKind::Middle,
            );
        }
        ColorWheelStyle::ProcreateDisc => {
            painter.circle_filled(center, 2.3, color.linear_multiply(0.85));
        }
        ColorWheelStyle::Triangle => {
            let pts = [
                Pos2::new(center.x, center.y - 3.1),
                Pos2::new(center.x + 2.8, center.y + 2.1),
                Pos2::new(center.x - 2.8, center.y + 2.1),
            ];
            painter.add(Shape::closed_line(pts.to_vec(), Stroke::new(1.0, color)));
        }
    }
}

fn render_style_switcher(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let current = vm.color_wheel_style;
    let avail_w = ui.available_width();
    let btn_w = ((avail_w - 8.0) / 3.0).floor().max(48.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (style, label) in [
            (ColorWheelStyle::Sai2Square, loc.pick("方块", "Square")),
            (ColorWheelStyle::ProcreateDisc, loc.pick("圆盘", "Disc")),
            (ColorWheelStyle::Triangle, loc.pick("三角", "Triangle")),
        ] {
            let active = current == style;
            let fg = if active { p.accent } else { p.text_muted };
            let (rect, resp) = ui.allocate_exact_size(Vec2::new(btn_w, 20.0), egui::Sense::click());
            let fill = if active {
                p.accent_fill
            } else if resp.hovered() {
                p.ghost_hover
            } else {
                p.well_bg
            };
            let border = if active {
                p.accent
            } else if resp.hovered() {
                p.border_control_hover
            } else {
                p.border_subtle
            };
            ui.painter()
                .rect_filled(rect, CornerRadius::same(p.control_radius), fill);
            ui.painter().rect_stroke(
                rect,
                CornerRadius::same(p.control_radius),
                Stroke::new(1.0, border),
                egui::StrokeKind::Inside,
            );
            let icon_center = Pos2::new(rect.min.x + 13.0, rect.center().y);
            paint_wheel_style_icon(ui.painter(), icon_center, style, fg);
            ui.painter().text(
                Pos2::new(icon_center.x + 9.0, rect.center().y),
                egui::Align2::LEFT_CENTER,
                label,
                egui::FontId::proportional(10.0),
                if active { p.accent } else { p.text_primary },
            );
            let tip = match style {
                ColorWheelStyle::Sai2Square => {
                    loc.pick("SAI2 内接方块色轮", "SAI2 Inscribed Square Wheel")
                }
                ColorWheelStyle::ProcreateDisc => loc.pick("圆盘色轮", "Circular SV Disc Wheel"),
                ColorWheelStyle::Triangle => loc.pick("三角色轮", "Triangular SV Wheel"),
            };
            if resp.on_hover_text(tip).clicked() && current != style {
                actions.push(StudioAction::SetColorWheelStyle(style));
            }
        }
    });
}

fn render_fg_bg_strip(
    ui: &mut Ui,
    p: &ThemePalette,
    vm: &StudioViewModel,
    h: f32,
    s: f32,
    v: f32,
    actions: &mut Vec<StudioAction>,
) {
    let loc = vm.locale;
    let border = p.border_subtle;
    let accent = p.accent;
    let text_muted = p.text_muted;

    ui.horizontal(|ui| {
        let fg_col = Color32::from_rgb(
            (vm.color[0] * 255.0).round() as u8,
            (vm.color[1] * 255.0).round() as u8,
            (vm.color[2] * 255.0).round() as u8,
        );
        let bg_col = Color32::from_rgb(
            (vm.secondary_color[0] * 255.0).round() as u8,
            (vm.secondary_color[1] * 255.0).round() as u8,
            (vm.secondary_color[2] * 255.0).round() as u8,
        );
        let (dual_rect, dual_resp) =
            ui.allocate_exact_size(Vec2::new(40.0, 26.0), egui::Sense::click());
        let bg_c = Pos2::new(dual_rect.min.x + 25.0, dual_rect.min.y + 15.0);
        let fg_c = Pos2::new(dual_rect.min.x + 13.0, dual_rect.min.y + 11.0);
        ui.painter().circle_filled(bg_c, 9.0, bg_col);
        ui.painter()
            .circle_stroke(bg_c, 9.0, Stroke::new(1.2, border));
        ui.painter().circle_filled(fg_c, 10.0, fg_col);
        ui.painter()
            .circle_stroke(fg_c, 10.0, Stroke::new(1.5, Color32::WHITE));
        if dual_resp
            .on_hover_text(loc.pick("切换前景色 / 背景色 (X)", "Swap FG / BG Colors (X)"))
            .clicked()
        {
            actions.push(StudioAction::SwapColors);
        }

        let (tr_rect, tr_resp) = ui.allocate_exact_size(Vec2::splat(24.0), egui::Sense::click());
        paint_checker_circle(
            ui.painter(),
            tr_rect.center(),
            9.5,
            if vm.transparent_erase_mode {
                accent
            } else {
                p.border_control
            },
        );
        if vm.transparent_erase_mode {
            ui.painter()
                .circle_stroke(tr_rect.center(), 11.5, Stroke::new(1.6, accent));
        }
        if tr_resp
            .on_hover_text(loc.pick(
                "SAI2 透明色擦除 (C) · 用当前笔刷形状擦除",
                "Transparent Color Erase (C)",
            ))
            .clicked()
        {
            actions.push(StudioAction::ToggleTransparentColor);
        }

        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            let hex = format!(
                "#{:02X}{:02X}{:02X}",
                (vm.color[0] * 255.0).round() as u8,
                (vm.color[1] * 255.0).round() as u8,
                (vm.color[2] * 255.0).round() as u8,
            );
            let readout = format!(
                "H{:.0} S{:.0} V{:.0}  {hex}",
                h * 360.0,
                s * 100.0,
                v * 100.0
            );
            ui.label(
                RichText::new(readout)
                    .monospace()
                    .size(10.0)
                    .color(text_muted),
            );
        });
    });
}

/// Renders the segmented Color panel (Wheel / Swatches / Scratchpad) inside the dock.
pub(crate) fn render_color_popover(
    ui: &mut Ui,
    cache: &mut ColorWheelCache,
    vm: &StudioViewModel,
    wheel_size: f32,
    p: &ThemePalette,
    actions: &mut Vec<StudioAction>,
) {
    let text_primary = p.text_primary;
    let text_muted = p.text_muted;
    let border = p.border_subtle;
    let accent = p.accent;
    let style = vm.color_wheel_style;
    let [mut h, mut s, mut v] = cache.sync_hsv_from_rgb([vm.color[0], vm.color[1], vm.color[2]]);

    let loc = vm.locale;
    let avail_w = ui.available_width();
    let tab_w = ((avail_w - 8.0) / 3.0).floor().max(52.0);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        for (tab, label) in [
            (ColorPanelTab::Wheel, loc.pick("色轮", "Wheel")),
            (ColorPanelTab::Swatches, loc.pick("色板", "Swatches")),
            (ColorPanelTab::Scratchpad, loc.pick("混色", "Mix")),
        ] {
            let active = cache.active_tab == tab;
            let btn = pill_button(
                RichText::new(label)
                    .size(10.5)
                    .color(if active { accent } else { text_primary }),
                p,
                active,
            )
            .min_size(Vec2::new(tab_w, 22.0));
            if ui.add(btn).clicked() {
                cache.active_tab = tab;
            }
        }
    });

    ui.add_space(4.0);
    let _ = IconKind::TransparentChecker;

    match cache.active_tab {
        ColorPanelTab::Wheel => {
            render_style_switcher(ui, p, vm, actions);
            ui.add_space(4.0);

            let wheel_size = wheel_size
                .min((avail_w - 8.0).max(120.0))
                .clamp(120.0, 212.0);
            let mut wheel_rect = Rect::NOTHING;
            let mut resp_opt = None;
            ui.vertical_centered(|ui| {
                let (r, resp) =
                    ui.allocate_exact_size(Vec2::splat(wheel_size), egui::Sense::click_and_drag());
                wheel_rect = r;
                resp_opt = Some(resp);
            });
            let resp = resp_opt.expect("wheel response");
            let center = wheel_rect.center();

            let (primary_down, primary_pressed, shift_held, pointer_pos) = ui.input(|i| {
                (
                    i.pointer.primary_down(),
                    i.pointer.primary_pressed(),
                    i.modifiers.shift,
                    i.pointer.interact_pos().or_else(|| i.pointer.latest_pos()),
                )
            });

            // Zero-latency pointer-down capture & strict zone locking
            if cache.active_drag == ActiveWheelDrag::None
                && (primary_pressed
                    && (resp.is_pointer_button_down_on()
                        || resp.clicked_by(egui::PointerButton::Primary))
                    || resp.drag_started_by(egui::PointerButton::Primary))
            {
                if let Some(pos) = resp.interact_pointer_pos().or(pointer_pos) {
                    let dx = (pos.x - center.x) / wheel_size;
                    let dy = (pos.y - center.y) / wheel_size;
                    let hit = classify_wheel_hit(dx, dy, style);
                    if hit != ActiveWheelDrag::None {
                        cache.active_drag = hit;
                        cache.last_drag_pos = Some(pos);
                        if hit == ActiveWheelDrag::Ring {
                            h = angle_to_hue(dy.atan2(dx));
                        } else {
                            let (ns, nv) = norm_pos_to_sv(style, dx, dy, h, s);
                            s = ns;
                            v = nv;
                        }
                        let rgb = cache.set_hsv_internal([h, s, v]);
                        actions.push(StudioAction::SetColor([rgb[0], rgb[1], rgb[2], 1.0]));
                    }
                }
            } else if cache.active_drag != ActiveWheelDrag::None && primary_down {
                if let Some(pos) = pointer_pos {
                    let dx = (pos.x - center.x) / wheel_size;
                    let dy = (pos.y - center.y) / wheel_size;
                    if shift_held {
                        if let Some(prev) = cache.last_drag_pos {
                            match cache.active_drag {
                                ActiveWheelDrag::Ring => {
                                    let pdx = (prev.x - center.x) / wheel_size;
                                    let pdy = (prev.y - center.y) / wheel_size;
                                    let delta_a = wrap_pi(dy.atan2(dx) - pdy.atan2(pdx));
                                    h = (h + (delta_a * 0.25) / std::f32::consts::TAU)
                                        .rem_euclid(1.0);
                                }
                                ActiveWheelDrag::Sv => {
                                    let (cur_nx, cur_ny) = sv_to_norm_pos(style, h, s, v);
                                    let step_x = ((pos.x - prev.x) / wheel_size) * 0.25;
                                    let step_y = ((pos.y - prev.y) / wheel_size) * 0.25;
                                    let (ns, nv) = norm_pos_to_sv(
                                        style,
                                        cur_nx + step_x,
                                        cur_ny + step_y,
                                        h,
                                        s,
                                    );
                                    s = ns;
                                    v = nv;
                                }
                                ActiveWheelDrag::None => {}
                            }
                        }
                    } else {
                        match cache.active_drag {
                            ActiveWheelDrag::Ring => {
                                h = angle_to_hue(dy.atan2(dx));
                            }
                            ActiveWheelDrag::Sv => {
                                let (ns, nv) = norm_pos_to_sv(style, dx, dy, h, s);
                                s = ns;
                                v = nv;
                            }
                            ActiveWheelDrag::None => {}
                        }
                    }
                    let rgb = cache.set_hsv_internal([h, s, v]);
                    actions.push(StudioAction::SetColor([rgb[0], rgb[1], rgb[2], 1.0]));
                    cache.last_drag_pos = Some(pos);
                }
            }

            if !primary_down || resp.drag_stopped() {
                cache.active_drag = ActiveWheelDrag::None;
                cache.last_drag_pos = None;
            }

            // Contextual cursor feedback
            match cache.active_drag {
                ActiveWheelDrag::Ring => ui.ctx().set_cursor_icon(CursorIcon::Grabbing),
                ActiveWheelDrag::Sv => ui.ctx().set_cursor_icon(CursorIcon::Crosshair),
                ActiveWheelDrag::None => {
                    if resp.hovered() {
                        if let Some(pos) = resp.hover_pos() {
                            let dx = (pos.x - center.x) / wheel_size;
                            let dy = (pos.y - center.y) / wheel_size;
                            match classify_wheel_hit(dx, dy, style) {
                                ActiveWheelDrag::Ring => ui.ctx().set_cursor_icon(CursorIcon::Grab),
                                ActiveWheelDrag::Sv => {
                                    ui.ctx().set_cursor_icon(CursorIcon::Crosshair);
                                }
                                ActiveWheelDrag::None => {}
                            }
                        }
                    }
                }
            }

            // Draw cached wheel texture
            let tex_id = cache.ensure_texture(ui.ctx(), style, h).id();
            ui.painter().image(
                tex_id,
                wheel_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );

            // Crisp semantic hairlines matching ThemePalette (zero hardcoded RGB)
            let hairline_outer = Stroke::new(1.0, p.border_control);
            let hairline_inner = Stroke::new(1.0, p.border_subtle);
            ui.painter()
                .circle_stroke(center, RING_OUTER * wheel_size, hairline_outer);
            ui.painter()
                .circle_stroke(center, RING_INNER * wheel_size, hairline_inner);
            match style {
                ColorWheelStyle::Sai2Square => {
                    let sq_rect =
                        Rect::from_center_size(center, Vec2::splat(SQUARE_HALF * 2.0 * wheel_size));
                    ui.painter().rect_stroke(
                        sq_rect,
                        CornerRadius::ZERO,
                        hairline_outer,
                        egui::StrokeKind::Outside,
                    );
                }
                ColorWheelStyle::ProcreateDisc => {
                    ui.painter()
                        .circle_stroke(center, DISC_RADIUS * wheel_size, hairline_inner);
                }
                ColorWheelStyle::Triangle => {
                    let (p_h, p_w, p_k) = triangle_vertices(h);
                    let pts = vec![
                        Pos2::new(
                            center.x + p_h[0] * wheel_size,
                            center.y + p_h[1] * wheel_size,
                        ),
                        Pos2::new(
                            center.x + p_w[0] * wheel_size,
                            center.y + p_w[1] * wheel_size,
                        ),
                        Pos2::new(
                            center.x + p_k[0] * wheel_size,
                            center.y + p_k[1] * wheel_size,
                        ),
                    ];
                    ui.painter().add(Shape::closed_line(pts, hairline_outer));
                }
            }

            // Ring luminance-adaptive hollow reticle
            let ring_mid = (RING_INNER + RING_OUTER) * 0.5 * wheel_size;
            let ring_angle = hue_to_angle(h);
            let ring_dot = Pos2::new(
                center.x + ring_angle.cos() * ring_mid,
                center.y + ring_angle.sin() * ring_mid,
            );
            let pure_rgb = hsv_to_rgb(h, 1.0, 1.0);
            paint_hollow_reticle(
                ui.painter(),
                ring_dot,
                5.4,
                pure_rgb,
                cache.active_drag == ActiveWheelDrag::Ring,
            );

            // SV luminance-adaptive hollow reticle
            let (sv_nx, sv_ny) = sv_to_norm_pos(style, h, s, v);
            let sv_dot = Pos2::new(center.x + sv_nx * wheel_size, center.y + sv_ny * wheel_size);
            let current_rgb = hsv_to_rgb(h, s, v);
            paint_hollow_reticle(
                ui.painter(),
                sv_dot,
                5.2,
                current_rgb,
                cache.active_drag == ActiveWheelDrag::Sv,
            );

            // Right-click context menu for quick wheel style switching
            resp.context_menu(|ui| {
                for (opt, label) in [
                    (
                        ColorWheelStyle::Sai2Square,
                        loc.pick("SAI2 方块色轮", "SAI2 Square Wheel"),
                    ),
                    (
                        ColorWheelStyle::ProcreateDisc,
                        loc.pick("圆盘色轮", "Disc Wheel"),
                    ),
                    (
                        ColorWheelStyle::Triangle,
                        loc.pick("三角色轮", "Triangle Wheel"),
                    ),
                ] {
                    if ui.selectable_label(style == opt, label).clicked() {
                        actions.push(StudioAction::SetColorWheelStyle(opt));
                        ui.close();
                    }
                }
            });

            ui.add_space(4.0);
            render_fg_bg_strip(ui, p, vm, h, s, v, actions);

            ui.add_space(2.0);
            egui::CollapsingHeader::new(
                RichText::new(loc.pick("精确数值 (HSV / RGB)", "Exact Values (HSV / RGB)"))
                    .size(10.5)
                    .color(text_muted),
            )
            .id_salt("color_numeric_sliders")
            .icon(chevron_collapsing_icon)
            .default_open(false)
            .show(ui, |ui| {
                let mut h_deg = h * 360.0;
                let mut s_pct = s * 100.0;
                let mut v_pct = v * 100.0;
                let mut hsv_changed = false;
                ui.horizontal(|ui| {
                    ui.spacing_mut().slider_width = 48.0;
                    hsv_changed |= ui
                        .add(
                            egui::DragValue::new(&mut h_deg)
                                .range(0.0..=359.0)
                                .max_decimals(0)
                                .prefix("H "),
                        )
                        .changed();
                    hsv_changed |= ui
                        .add(
                            egui::DragValue::new(&mut s_pct)
                                .range(0.0..=100.0)
                                .max_decimals(0)
                                .prefix("S "),
                        )
                        .changed();
                    hsv_changed |= ui
                        .add(
                            egui::DragValue::new(&mut v_pct)
                                .range(0.0..=100.0)
                                .max_decimals(0)
                                .prefix("V "),
                        )
                        .changed();
                });
                if hsv_changed {
                    let rgb = cache.set_hsv_internal([
                        (h_deg / 360.0).rem_euclid(1.0),
                        (s_pct / 100.0).clamp(0.0, 1.0),
                        (v_pct / 100.0).clamp(0.0, 1.0),
                    ]);
                    actions.push(StudioAction::SetColor([rgb[0], rgb[1], rgb[2], 1.0]));
                }
                let mut r_u8 = (vm.color[0] * 255.0).round() as u8;
                let mut g_u8 = (vm.color[1] * 255.0).round() as u8;
                let mut b_u8 = (vm.color[2] * 255.0).round() as u8;
                let mut rgb_changed = false;
                ui.horizontal(|ui| {
                    rgb_changed |= ui
                        .add(egui::DragValue::new(&mut r_u8).range(0..=255).prefix("R "))
                        .changed();
                    rgb_changed |= ui
                        .add(egui::DragValue::new(&mut g_u8).range(0..=255).prefix("G "))
                        .changed();
                    rgb_changed |= ui
                        .add(egui::DragValue::new(&mut b_u8).range(0..=255).prefix("B "))
                        .changed();
                });
                if rgb_changed {
                    let next_rgb = [
                        f32::from(r_u8) / 255.0,
                        f32::from(g_u8) / 255.0,
                        f32::from(b_u8) / 255.0,
                    ];
                    cache.sync_hsv_from_rgb(next_rgb);
                    actions.push(StudioAction::SetColor([
                        next_rgb[0],
                        next_rgb[1],
                        next_rgb[2],
                        1.0,
                    ]));
                }
                ui.add_space(2.0);
                ui.label(
                    RichText::new(loc.pick(
                        "按住 Shift 拖动微调 (0.25×)",
                        "Hold Shift for fine drag (0.25×)",
                    ))
                    .size(9.5)
                    .color(text_muted),
                );
            });
        }
        ColorPanelTab::Swatches => {
            render_fg_bg_strip(ui, p, vm, h, s, v, actions);
            ui.add_space(4.0);

            // Curated Swatch Grid (6 x 2), dynamically fitted to dock width
            let swatch_outer_w = (ui.available_width() - 12.0).max(120.0);
            let swatch_cell = ((swatch_outer_w - 25.0) / 6.0).floor().clamp(16.0, 24.0);
            let swatch_r = (swatch_cell * 0.41).clamp(6.5, 10.0);
            card_frame(p, 6).show(ui, |ui| {
                egui::Grid::new("procreate_swatches")
                    .num_columns(6)
                    .spacing([5.0, 5.0])
                    .show(ui, |ui| {
                        for (i, sw) in ILLUSTRATION_SWATCHES.iter().enumerate() {
                            let c = Color32::from_rgb(
                                (sw[0] * 255.0).round() as u8,
                                (sw[1] * 255.0).round() as u8,
                                (sw[2] * 255.0).round() as u8,
                            );
                            let (r, resp) = ui.allocate_exact_size(
                                Vec2::splat(swatch_cell),
                                egui::Sense::click(),
                            );
                            ui.painter().circle_filled(r.center(), swatch_r, c);
                            ui.painter().circle_stroke(
                                r.center(),
                                swatch_r,
                                Stroke::new(0.75, border),
                            );
                            let is_cur = (vm.color[0] - sw[0]).abs() < 0.02
                                && (vm.color[1] - sw[1]).abs() < 0.02
                                && (vm.color[2] - sw[2]).abs() < 0.02
                                && !vm.transparent_erase_mode;
                            if is_cur {
                                ui.painter().circle_stroke(
                                    r.center(),
                                    swatch_r + 1.5,
                                    Stroke::new(1.6, accent),
                                );
                            }
                            if resp.clicked() {
                                actions.push(StudioAction::SetColor(*sw));
                            }
                            if i % 6 == 5 {
                                ui.end_row();
                            }
                        }
                    });
            });

            if !vm.recent_colors.is_empty() {
                ui.add_space(4.0);
                ui.label(
                    RichText::new(loc.pick("最近使用", "Recent"))
                        .size(10.5)
                        .color(text_muted),
                );
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(5.0, 4.0);
                    for sw in vm.recent_colors.iter().take(7) {
                        let c = Color32::from_rgb(
                            (sw[0] * 255.0).round() as u8,
                            (sw[1] * 255.0).round() as u8,
                            (sw[2] * 255.0).round() as u8,
                        );
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::splat(20.0), egui::Sense::click());
                        ui.painter().circle_filled(r.center(), 8.5, c);
                        ui.painter()
                            .circle_stroke(r.center(), 8.5, Stroke::new(0.8, border));
                        if resp.clicked() {
                            actions.push(StudioAction::SetColor(*sw));
                        }
                    }
                });
            }

            // User Saved Swatches (+ add / right-click remove)
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("自定义色板", "Custom Swatches"))
                        .size(10.5)
                        .color(text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if studio_icon_button(
                        ui,
                        p,
                        ButtonVariant::Ghost,
                        ButtonSize::Compact,
                        GlyphKind::Icon(IconKind::Plus),
                        loc.pick("保存当前前景色", "Save Foreground Color"),
                    )
                    .clicked()
                    {
                        actions.push(StudioAction::AddUserSwatch(vm.color));
                    }
                });
            });
            if !vm.user_swatches.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for (idx, sw) in vm.user_swatches.iter().enumerate() {
                        let c = Color32::from_rgb(
                            (sw[0] * 255.0).round() as u8,
                            (sw[1] * 255.0).round() as u8,
                            (sw[2] * 255.0).round() as u8,
                        );
                        let (r, resp) =
                            ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::click());
                        ui.painter().circle_filled(r.center(), 7.5, c);
                        ui.painter()
                            .circle_stroke(r.center(), 7.5, Stroke::new(0.8, border));
                        if resp.clicked() {
                            actions.push(StudioAction::SetColor(*sw));
                        }
                        if resp.secondary_clicked() {
                            actions.push(StudioAction::RemoveUserSwatch(idx));
                        }
                    }
                });
            }
        }
        ColorPanelTab::Scratchpad => {
            ui.horizontal(|ui| {
                ui.label(
                    RichText::new(loc.pick("混色草稿纸", "Scratchpad"))
                        .size(10.5)
                        .color(text_muted),
                );
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if studio_button(
                        ui,
                        p,
                        ButtonVariant::Ghost,
                        ButtonSize::Compact,
                        loc.pick("清空", "Clear"),
                    )
                    .clicked()
                    {
                        cache.scratchpad.clear();
                    }
                });
            });
            if cache.scratchpad_tex.is_none() || cache.scratchpad_rev != cache.scratchpad.revision()
            {
                cache.scratchpad_rev = cache.scratchpad.revision();
                let img = ColorImage::from_rgba_unmultiplied(
                    [
                        cache.scratchpad.width() as usize,
                        cache.scratchpad.height() as usize,
                    ],
                    cache.scratchpad.rgba(),
                );
                if let Some(tex) = &mut cache.scratchpad_tex {
                    tex.set(img, TextureOptions::LINEAR);
                } else {
                    cache.scratchpad_tex = Some(ui.ctx().load_texture(
                        "saier_scratchpad",
                        img,
                        TextureOptions::LINEAR,
                    ));
                }
            }
            let pad_w = (ui.available_width() - 4.0).clamp(120.0, 260.0);
            let pad_h = (pad_w
                * (cache.scratchpad.height() as f32 / cache.scratchpad.width() as f32))
                .clamp(108.0, 196.0);
            let (pad_rect, pad_resp) =
                ui.allocate_exact_size(Vec2::new(pad_w, pad_h), egui::Sense::click_and_drag());
            if let Some(tex) = &cache.scratchpad_tex {
                ui.painter().image(
                    tex.id(),
                    pad_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
            }
            ui.painter().rect_stroke(
                pad_rect,
                CornerRadius::same(4),
                stroke_subtle(p, ui.ctx().pixels_per_point()),
                egui::StrokeKind::Inside,
            );
            if let Some(pos) = pad_resp.interact_pointer_pos() {
                let sx = ((pos.x - pad_rect.min.x) / pad_rect.width().max(1.0))
                    * cache.scratchpad.width() as f32;
                let sy = ((pos.y - pad_rect.min.y) / pad_rect.height().max(1.0))
                    * cache.scratchpad.height() as f32;
                let modifiers = ui.input(|i| i.modifiers);
                if pad_resp.secondary_clicked() || (pad_resp.clicked() && modifiers.alt) {
                    if let Some(col) = cache.scratchpad.sample_color(sx, sy) {
                        actions.push(StudioAction::SetColor(col));
                    }
                } else if pad_resp.dragged() || pad_resp.clicked() {
                    if modifiers.shift {
                        cache.scratchpad.smudge_dab(sx, sy, 10.0, 0.55);
                    } else {
                        cache.scratchpad.paint_dab(sx, sy, 7.0, vm.color);
                    }
                }
            }
            ui.add_space(3.0);
            ui.label(
                RichText::new(loc.pick(
                    "左键混色 · Shift 涂抹 · 右键/Alt 吸色",
                    "Left mix · Shift smudge · Right/Alt pick",
                ))
                .size(9.5)
                .color(text_muted),
            );
            ui.add_space(4.0);
            render_fg_bg_strip(ui, p, vm, h, s, v, actions);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sai2_hue_orientation_matches_clock_positions() {
        // Red (H=0) -> 10 o'clock (-150°), Yellow (1/6) -> 12 o'clock (-90°),
        // Green (2/6) -> 2 o'clock (-30°), Blue (4/6) -> 6 o'clock (+90°).
        let red_deg = hue_to_angle(0.0).to_degrees();
        assert!((red_deg - (-150.0)).abs() < 1e-3, "red_deg={red_deg}");
        let yellow_deg = hue_to_angle(1.0 / 6.0).to_degrees();
        assert!(
            (yellow_deg - (-90.0)).abs() < 1e-3,
            "yellow_deg={yellow_deg}"
        );
        let blue_deg = hue_to_angle(4.0 / 6.0).to_degrees();
        assert!((blue_deg - 90.0).abs() < 1e-3, "blue_deg={blue_deg}");

        for step in 0..36 {
            let h = step as f32 / 36.0;
            let back = angle_to_hue(hue_to_angle(h));
            let diff = ((back - h + 0.5).rem_euclid(1.0) - 0.5).abs();
            assert!(diff < 1e-5, "hue round-trip failed for {h} -> {back}");
        }
    }

    #[test]
    fn sv_square_disc_triangle_round_trips_and_clamping() {
        for &(s, v) in &[(0.0, 0.0), (0.0, 1.0), (1.0, 1.0), (1.0, 0.0), (0.37, 0.68)] {
            let (dx, dy) = sv_to_square_pos(s, v);
            let (rs, rv) = square_pos_to_sv(dx, dy);
            assert!((rs - s).abs() < 1e-4 && (rv - v).abs() < 1e-4);

            let (ddx, ddy) = sv_to_disc_pos(s, v);
            let (drs, drv) = disc_pos_to_sv(ddx, ddy);
            if v > 0.01 && v < 0.99 {
                assert!((drs - s).abs() < 1e-3 && (drv - v).abs() < 1e-3);
            } else {
                assert!((drv - v).abs() < 1e-3);
            }

            let (tdx, tdy) = sv_to_triangle_pos(s, v, 0.35);
            let (trs, trv) = triangle_pos_to_sv(tdx, tdy, 0.35, 0.5);
            assert!((trv - v).abs() < 1e-3);
            if v > 0.01 {
                assert!((trs - s).abs() < 1e-3);
            }
        }

        // Far outside square corners must clamp cleanly to exact corners.
        assert_eq!(square_pos_to_sv(-1.0, -1.0), (0.0, 1.0));
        assert_eq!(square_pos_to_sv(1.0, -1.0), (1.0, 1.0));
        assert_eq!(square_pos_to_sv(-1.0, 1.0), (0.0, 0.0));
        assert_eq!(square_pos_to_sv(1.0, 1.0), (1.0, 0.0));

        // Far outside triangle vertices must clamp cleanly to hue / white / black.
        let hue = 0.25;
        let (p_h, p_w, p_k) = triangle_vertices(hue);
        let (sh, vh) = triangle_pos_to_sv(p_h[0] * 3.0, p_h[1] * 3.0, hue, 0.5);
        assert!((sh - 1.0).abs() < 1e-4 && (vh - 1.0).abs() < 1e-4);
        let (sw, vw) = triangle_pos_to_sv(p_w[0] * 3.0, p_w[1] * 3.0, hue, 0.5);
        assert!(sw.abs() < 1e-4 && (vw - 1.0).abs() < 1e-4);
        let (_, vk) = triangle_pos_to_sv(p_k[0] * 3.0, p_k[1] * 3.0, hue, 0.5);
        assert!(vk.abs() < 1e-4);
    }

    #[test]
    fn hit_test_classifies_ring_sv_gap_and_outside_for_all_styles() {
        let ring_r = (RING_INNER + RING_OUTER) * 0.5;
        for style in ColorWheelStyle::ALL {
            assert_eq!(classify_wheel_hit(0.0, 0.0, style), ActiveWheelDrag::Sv);
            assert_eq!(
                classify_wheel_hit(ring_r, 0.0, style),
                ActiveWheelDrag::Ring
            );
            assert_eq!(classify_wheel_hit(0.6, 0.0, style), ActiveWheelDrag::None);
            assert_eq!(classify_wheel_hit(0.45, 0.45, style), ActiveWheelDrag::None);
        }
        // Inside the inner ring gap near the corner of the inscribed square still routes safely.
        assert_eq!(
            classify_wheel_hit(
                SQUARE_HALF * 0.9,
                SQUARE_HALF * 0.9,
                ColorWheelStyle::Sai2Square
            ),
            ActiveWheelDrag::Sv
        );
        assert_eq!(
            classify_wheel_hit(DISC_RADIUS * 0.8, 0.0, ColorWheelStyle::ProcreateDisc),
            ActiveWheelDrag::Sv
        );
        assert_eq!(
            classify_wheel_hit(0.30, 0.0, ColorWheelStyle::Triangle),
            ActiveWheelDrag::Sv
        );
    }

    #[test]
    fn sync_hsv_preserves_hue_on_achromatic_colors() {
        let mut cache = ColorWheelCache::default();
        // Start with pure blue (H = 2/3)
        let hsv = cache.sync_hsv_from_rgb([0.0, 0.0, 1.0]);
        assert!((hsv[0] - (2.0 / 3.0)).abs() < 1e-4);

        // Pure white must keep blue hue
        let white = cache.sync_hsv_from_rgb([1.0, 1.0, 1.0]);
        assert!((white[0] - (2.0 / 3.0)).abs() < 1e-4);
        assert!(white[1].abs() < 1e-4);
        assert!((white[2] - 1.0).abs() < 1e-4);

        // Pure black must keep blue hue and previous saturation
        let black = cache.sync_hsv_from_rgb([0.0, 0.0, 0.0]);
        assert!((black[0] - (2.0 / 3.0)).abs() < 1e-4);
        assert!(black[2].abs() < 1e-4);

        // Neutral gray must keep blue hue
        let gray = cache.sync_hsv_from_rgb([0.5, 0.5, 0.5]);
        assert!((gray[0] - (2.0 / 3.0)).abs() < 1e-4);
        assert!(gray[1].abs() < 1e-4);
        assert!((gray[2] - 0.5).abs() < 1e-4);
    }
}
