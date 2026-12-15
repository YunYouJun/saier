//! Pure, UI-framework-independent canvas cursor resolution, gesture helpers,
//! and analytical-SDF 32×32 RGBA cursor bitmaps for Saier Studio.

use crate::controller::ActiveTool;

/// Semantic cursor shape requested by the canvas or studio UI.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum StudioCursor {
    Arrow,
    IBeam,
    Wait,
    Progress,
    Crosshair,
    PointingHand,
    ResizeEW,
    ResizeNS,
    ResizeNWSE,
    ResizeNESW,
    Move,
    NotAllowed,
    Grab,
    Grabbing,
    RotateCanvas,
    Zoom,
    Eyedropper,
    FillBucket,
    MagicWand,
    Lasso,
    BrushPrecision,
}

/// Active keyboard modifier & canvas navigation drag state.
#[derive(Copy, Clone, Default, PartialEq, Eq, Debug)]
pub struct CanvasNavState {
    pub space_held: bool,
    pub alt_held: bool,
    pub ctrl_or_gui_held: bool,
    pub panning: bool,
    pub rotating: bool,
    pub scrub_zooming: bool,
    pub resizing_brush: bool,
    pub eyedropper_active: bool,
}

/// Hovered or actively dragged handle zone during Free Transform.
#[derive(Copy, Clone, PartialEq, Debug)]
pub enum TransformHoverZone {
    Move,
    Rotate,
    Corner {
        index: usize,
        effective_angle_rad: f32,
    },
    MeshPoint {
        index: usize,
        dragging: bool,
    },
}

/// Complete frame snapshot needed to resolve the canvas cursor and brush ring visibility.
#[derive(Copy, Clone, PartialEq, Debug)]
pub struct CanvasCursorInput {
    pub pointer_over_canvas: bool,
    pub pointer_over_ui: bool,
    pub nav: CanvasNavState,
    pub tool: ActiveTool,
    pub active_layer_editable: bool,
    pub free_transform_active: bool,
    pub transform_hover: Option<TransformHoverZone>,
}

/// Returns `true` when `tool` draws a live document-scaled brush/eraser contour ring.
#[must_use]
pub const fn is_brush_ring_tool(tool: ActiveTool) -> bool {
    matches!(
        tool,
        ActiveTool::Pen
            | ActiveTool::BinaryPen
            | ActiveTool::Pencil
            | ActiveTool::Marker
            | ActiveTool::Watercolor
            | ActiveTool::Airbrush
            | ActiveTool::Smudge
            | ActiveTool::Blur
            | ActiveTool::Liquify
            | ActiveTool::Eraser
            | ActiveTool::VectorIntersectionEraser
            | ActiveTool::SelectionPen
            | ActiveTool::SelectionEraser
    )
}

/// Returns `true` when using `tool` writes pixels or vector paths into the active layer.
#[must_use]
pub const fn tool_mutates_active_layer(tool: ActiveTool) -> bool {
    !matches!(
        tool,
        ActiveTool::Eyedropper
            | ActiveTool::SelectRect
            | ActiveTool::SelectEllipse
            | ActiveTool::SelectLasso
            | ActiveTool::MagicWand
            | ActiveTool::SelectionPen
            | ActiveTool::SelectionEraser
    )
}

/// Quantizes a screen-space radial angle into the nearest 45° bidirectional resize cursor.
#[must_use]
pub fn resize_cursor_for_angle(angle_rad: f32) -> StudioCursor {
    let mut deg = angle_rad.to_degrees().rem_euclid(180.0);
    if deg >= 157.5 {
        deg -= 180.0;
    }
    if (-22.5..22.5).contains(&deg) {
        StudioCursor::ResizeEW
    } else if (22.5..67.5).contains(&deg) {
        StudioCursor::ResizeNWSE
    } else if (67.5..112.5).contains(&deg) {
        StudioCursor::ResizeNS
    } else {
        StudioCursor::ResizeNESW
    }
}

/// Normalizes an angle to `(-PI, PI]` and optionally snaps to 15° increments when `shift_held`.
#[must_use]
pub fn snap_rotation_rad(raw_rad: f32, shift_held: bool) -> f32 {
    let mut angle = if shift_held {
        let step = 15.0_f32.to_radians();
        (raw_rad / step).round() * step
    } else {
        raw_rad
    };
    angle = angle.rem_euclid(std::f32::consts::TAU);
    if angle > std::f32::consts::PI {
        angle -= std::f32::consts::TAU;
    }
    angle
}

/// Resolves the desired OS cursor for the canvas, or `None` when egui UI owns the pointer.
#[must_use]
pub fn resolve_canvas_cursor(input: &CanvasCursorInput) -> Option<StudioCursor> {
    let nav = input.nav;

    // 1. Active ongoing canvas gestures retain their cursor even if pointer drifts out of bounds.
    if nav.resizing_brush {
        return Some(StudioCursor::ResizeEW);
    }
    if nav.scrub_zooming {
        return Some(StudioCursor::Zoom);
    }
    if nav.rotating {
        return Some(StudioCursor::RotateCanvas);
    }
    if nav.panning {
        return Some(StudioCursor::Grabbing);
    }
    if nav.eyedropper_active {
        return Some(StudioCursor::Eyedropper);
    }

    // 2. Yield to docked panels / popovers / outside-canvas Chrome when not in an active drag.
    if !input.pointer_over_canvas || input.pointer_over_ui {
        return None;
    }

    // 3. Modifier-key hover overrides matching exact MouseButtonDown precedence.
    if nav.ctrl_or_gui_held && nav.alt_held {
        return Some(StudioCursor::ResizeEW);
    }
    if nav.ctrl_or_gui_held && nav.space_held {
        return Some(StudioCursor::Zoom);
    }
    if nav.alt_held && nav.space_held {
        return Some(StudioCursor::RotateCanvas);
    }
    if nav.space_held {
        return Some(StudioCursor::Grab);
    }
    if nav.alt_held {
        return Some(StudioCursor::Eyedropper);
    }

    // 4. Free Transform handles override active painting tool cursors.
    if input.free_transform_active {
        return Some(match input.transform_hover {
            Some(TransformHoverZone::Rotate) => StudioCursor::RotateCanvas,
            Some(TransformHoverZone::Corner {
                effective_angle_rad,
                ..
            }) => resize_cursor_for_angle(effective_angle_rad),
            Some(TransformHoverZone::MeshPoint { dragging, .. }) => {
                if dragging {
                    StudioCursor::Grabbing
                } else {
                    StudioCursor::Grab
                }
            }
            Some(TransformHoverZone::Move) | None => StudioCursor::Move,
        });
    }

    // 5. Locked/hidden active layer blocks mutating tools with a clear NotAllowed cursor.
    if tool_mutates_active_layer(input.tool) && !input.active_layer_editable {
        return Some(StudioCursor::NotAllowed);
    }

    // 6. Per-tool canvas cursor.
    Some(match input.tool {
        ActiveTool::Eyedropper => StudioCursor::Eyedropper,
        ActiveTool::FloodFill => StudioCursor::FillBucket,
        ActiveTool::LassoFill => StudioCursor::Lasso,
        ActiveTool::MagicWand => StudioCursor::MagicWand,
        ActiveTool::SelectLasso => StudioCursor::Lasso,
        ActiveTool::Text => StudioCursor::IBeam,
        ActiveTool::SelectRect
        | ActiveTool::SelectEllipse
        | ActiveTool::Gradient
        | ActiveTool::VectorCurve
        | ActiveTool::VectorLine => StudioCursor::Crosshair,
        ActiveTool::VectorEdit | ActiveTool::VectorPressure => StudioCursor::Arrow,
        tool if is_brush_ring_tool(tool) => StudioCursor::BrushPrecision,
        _ => StudioCursor::Crosshair,
    })
}

/// Returns `true` when the canvas should render the document-scaled brush/eraser contour ring.
#[must_use]
pub const fn should_draw_brush_ring(input: &CanvasCursorInput) -> bool {
    let nav = input.nav;
    if !input.pointer_over_canvas || input.pointer_over_ui || input.free_transform_active {
        return false;
    }
    if nav.space_held
        || nav.alt_held
        || nav.panning
        || nav.rotating
        || nav.scrub_zooming
        || nav.resizing_brush
        || nav.eyedropper_active
    {
        return false;
    }
    if !is_brush_ring_tool(input.tool) {
        return false;
    }
    !tool_mutates_active_layer(input.tool) || input.active_layer_editable
}

const CURSOR_SIZE: usize = 32;

struct CursorCanvas {
    size: usize,
    scale: f32,
    fill: Vec<f32>,
    stroke: Vec<f32>,
}

impl CursorCanvas {
    fn new(size: usize) -> Self {
        Self {
            size,
            scale: size as f32 / CURSOR_SIZE as f32,
            fill: vec![0.0; size * size],
            stroke: vec![0.0; size * size],
        }
    }

    fn paint_sdf<F>(&mut self, half_width: f32, outline_pad: f32, sdf: F)
    where
        F: Fn(f32, f32) -> f32,
    {
        for y in 0..self.size {
            let py = (y as f32 + 0.5) / self.scale;
            for x in 0..self.size {
                let px = (x as f32 + 0.5) / self.scale;
                let d = sdf(px, py) - half_width;
                let idx = y * self.size + x;
                let f_cov = (0.6 - d * self.scale).clamp(0.0, 1.0);
                let s_cov = (0.6 - (d - outline_pad) * self.scale).clamp(0.0, 1.0);
                if f_cov > self.fill[idx] {
                    self.fill[idx] = f_cov;
                }
                if s_cov > self.stroke[idx] {
                    self.stroke[idx] = s_cov;
                }
            }
        }
    }

    fn add_segment(&mut self, ax: f32, ay: f32, bx: f32, by: f32, half_width: f32, outline: f32) {
        self.paint_sdf(half_width, outline, |px, py| {
            sd_segment(px, py, ax, ay, bx, by)
        });
    }

    fn add_circle(
        &mut self,
        cx: f32,
        cy: f32,
        r: f32,
        half_width: f32,
        outline: f32,
        filled: bool,
    ) {
        self.paint_sdf(half_width, outline, |px, py| {
            let d = (px - cx).hypot(py - cy) - r;
            if filled {
                d
            } else {
                d.abs()
            }
        });
    }

    fn add_arc(
        &mut self,
        center: [f32; 2],
        r: f32,
        start_rad: f32,
        end_rad: f32,
        half_width: f32,
        outline: f32,
    ) {
        let [cx, cy] = center;
        let mid = (start_rad + end_rad) * 0.5;
        let half_span = (end_rad - start_rad).abs() * 0.5;
        self.paint_sdf(half_width, outline, |px, py| {
            let dx = px - cx;
            let dy = py - cy;
            let ang = dy.atan2(dx);
            let diff = wrap_angle_pi(ang - mid).abs();
            if diff <= half_span {
                ((dx.hypot(dy)) - r).abs()
            } else {
                let a0 = cx + r * start_rad.cos();
                let b0 = cy + r * start_rad.sin();
                let a1 = cx + r * end_rad.cos();
                let b1 = cy + r * end_rad.sin();
                (px - a0).hypot(py - b0).min((px - a1).hypot(py - b1))
            }
        });
    }

    fn to_rgba(&self) -> Vec<u8> {
        let mut out = vec![0u8; self.size * self.size * 4];
        for i in 0..(self.size * self.size) {
            let s = self.stroke[i].clamp(0.0, 1.0);
            let f = self.fill[i].clamp(0.0, 1.0);
            let alpha = s.max(f);
            if alpha <= 0.004 {
                continue;
            }
            // Crisp dark outer rim (#12151C) with bright pure-white interior (#FFFFFF).
            let lum = (20.0 * (1.0 - f) + 255.0 * f).round().clamp(0.0, 255.0) as u8;
            let b_lum = (28.0 * (1.0 - f) + 255.0 * f).round().clamp(0.0, 255.0) as u8;
            let off = i * 4;
            out[off] = lum;
            out[off + 1] = lum;
            out[off + 2] = b_lum;
            out[off + 3] = (alpha * 255.0).round() as u8;
        }
        out
    }
}

fn wrap_angle_pi(mut a: f32) -> f32 {
    a = a.rem_euclid(std::f32::consts::TAU);
    if a > std::f32::consts::PI {
        a -= std::f32::consts::TAU;
    }
    a
}

fn sd_segment(px: f32, py: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    let pax = px - ax;
    let pay = py - ay;
    let bax = bx - ax;
    let bay = by - ay;
    let denom = (bax * bax + bay * bay).max(1e-6);
    let h = ((pax * bax + pay * bay) / denom).clamp(0.0, 1.0);
    (pax - bax * h).hypot(pay - bay * h)
}

fn sd_rounded_box(px: f32, py: f32, cx: f32, cy: f32, hx: f32, hy: f32, r: f32) -> f32 {
    let qx = (px - cx).abs() - (hx - r);
    let qy = (py - cy).abs() - (hy - r);
    qx.max(0.0).hypot(qy.max(0.0)) + qx.max(qy).min(0.0) - r
}

/// Renders high-contrast 32×32 RGBA32 hardware cursor bitmaps for custom painting cursors.
///
/// Returns `Some((width, height, hot_x, hot_y, rgba))` for custom cursors, or `None` for
/// standard OS cursors that should use `SystemCursor`.
#[must_use]
pub fn render_custom_cursor_rgba(cursor: StudioCursor) -> Option<(u32, u32, i32, i32, Vec<u8>)> {
    render_scaled_cursor_rgba(cursor, CURSOR_SIZE as u32)
}

/// Rasterize the tool SDF at the requested device resolution.
#[must_use]
pub fn render_scaled_cursor_rgba(
    cursor: StudioCursor,
    size: u32,
) -> Option<(u32, u32, i32, i32, Vec<u8>)> {
    let size = size.clamp(1, MAX_HW_BRUSH_CURSOR_PX);
    let mut c = CursorCanvas::new(size as usize);
    let (hot_x, hot_y) = match cursor {
        StudioCursor::Grab => {
            // Open palm hand: palm + thumb + 4 extended fingers.
            c.paint_sdf(0.0, 1.3, |px, py| {
                sd_rounded_box(px, py, 16.5, 19.0, 5.2, 5.2, 3.2)
            });
            // Thumb
            c.add_segment(11.6, 18.5, 8.2, 14.5, 1.65, 1.3);
            // Index, middle, ring, pinky
            c.add_segment(12.2, 15.0, 12.2, 8.5, 1.45, 1.3);
            c.add_segment(15.2, 14.2, 15.2, 7.0, 1.45, 1.3);
            c.add_segment(18.2, 14.6, 18.2, 8.0, 1.45, 1.3);
            c.add_segment(21.1, 15.8, 21.1, 10.6, 1.35, 1.3);
            (16, 16)
        }
        StudioCursor::Grabbing => {
            // Closed fist hand: compact rounded palm + curled knuckles.
            c.paint_sdf(0.0, 1.3, |px, py| {
                sd_rounded_box(px, py, 16.5, 17.5, 5.6, 5.0, 3.4)
            });
            c.add_segment(11.4, 17.8, 9.4, 15.2, 1.6, 1.3);
            c.add_segment(12.3, 13.0, 12.3, 11.4, 1.5, 1.3);
            c.add_segment(15.2, 12.6, 15.2, 10.8, 1.5, 1.3);
            c.add_segment(18.1, 12.8, 18.1, 11.1, 1.5, 1.3);
            c.add_segment(20.9, 13.5, 20.9, 12.0, 1.4, 1.3);
            (16, 16)
        }
        StudioCursor::RotateCanvas => {
            // Curved circular arrows around center.
            c.add_arc([16.0, 16.0], 7.8, -2.55, -0.35, 1.05, 1.2);
            c.add_arc([16.0, 16.0], 7.8, 0.55, 2.75, 1.05, 1.2);
            // Arrowhead 1 (top-right)
            c.add_segment(23.2, 13.2, 20.4, 12.2, 1.0, 1.2);
            c.add_segment(23.2, 13.2, 23.6, 10.2, 1.0, 1.2);
            // Arrowhead 2 (bottom-left)
            c.add_segment(8.8, 18.8, 11.6, 19.8, 1.0, 1.2);
            c.add_segment(8.8, 18.8, 8.4, 21.8, 1.0, 1.2);
            (16, 16)
        }
        StudioCursor::Zoom => {
            // Magnifying glass with handle.
            c.add_circle(13.5, 13.5, 6.4, 1.05, 1.2, false);
            c.add_segment(18.4, 18.4, 25.0, 25.0, 1.5, 1.2);
            c.add_segment(10.6, 13.5, 16.4, 13.5, 0.85, 1.0);
            c.add_segment(13.5, 10.6, 13.5, 16.4, 0.85, 1.0);
            (13, 13)
        }
        StudioCursor::Eyedropper => {
            // Pipette pointing down-left to hotspot (5, 26).
            c.add_segment(5.2, 26.2, 8.0, 23.4, 0.85, 1.2);
            c.add_segment(8.0, 23.4, 18.0, 13.4, 2.0, 1.2);
            // Crossguard collar
            c.add_segment(15.2, 10.6, 20.8, 16.2, 1.35, 1.2);
            // Rubber bulb
            c.add_segment(19.0, 12.4, 24.4, 7.0, 2.8, 1.2);
            (5, 26)
        }
        StudioCursor::FillBucket => {
            // Tilted bucket pouring a drop on the left at hotspot (6, 23).
            c.add_segment(10.0, 15.0, 19.0, 8.0, 2.5, 1.2);
            c.add_segment(12.8, 18.6, 21.8, 11.6, 2.5, 1.2);
            c.add_segment(10.0, 15.0, 13.0, 19.0, 1.4, 1.2);
            c.add_arc([17.5, 9.8], 4.0, -2.7, -0.3, 0.9, 1.1);
            // Paint drop at tip
            c.add_segment(8.6, 17.0, 6.2, 22.8, 1.15, 1.2);
            c.add_circle(6.2, 23.5, 1.7, 0.0, 1.1, true);
            (6, 24)
        }
        StudioCursor::MagicWand => {
            // Diagonal wand with sparkle star at top-left hotspot (8, 8).
            c.add_segment(11.5, 11.5, 25.0, 25.0, 1.45, 1.2);
            c.add_segment(8.5, 4.0, 8.5, 13.0, 0.85, 1.1);
            c.add_segment(4.0, 8.5, 13.0, 8.5, 0.85, 1.1);
            c.add_segment(5.6, 5.6, 11.4, 11.4, 0.65, 1.0);
            c.add_segment(11.4, 5.6, 5.6, 11.4, 0.65, 1.0);
            (8, 8)
        }
        StudioCursor::Lasso => {
            // Freehand lasso loop with knot tail at bottom-left hotspot (7, 25).
            c.add_circle(17.5, 13.5, 6.8, 0.95, 1.15, false);
            c.add_segment(12.5, 18.8, 7.2, 25.0, 1.05, 1.15);
            c.add_circle(12.2, 18.9, 1.5, 0.0, 1.0, true);
            (7, 25)
        }
        StudioCursor::BrushPrecision => {
            // Minimal 4-tick precision reticle leaving the center completely clear
            // so the document-scaled brush contour ring stays unobstructed.
            c.add_segment(15.5, 8.0, 15.5, 12.0, 0.65, 1.0);
            c.add_segment(15.5, 19.0, 15.5, 23.0, 0.65, 1.0);
            c.add_segment(8.0, 15.5, 12.0, 15.5, 0.65, 1.0);
            c.add_segment(19.0, 15.5, 23.0, 15.5, 0.65, 1.0);
            (15, 15)
        }
        _ => return None,
    };
    Some((
        size,
        size,
        ((hot_x as f32 + 0.5) * c.scale).floor() as i32,
        ((hot_y as f32 + 0.5) * c.scale).floor() as i32,
        c.to_rgba(),
    ))
}

/// Maximum bitmap width/height (in physical pixels) for hardware OS brush-ring cursors.
pub const MAX_HW_BRUSH_CURSOR_PX: u32 = 128;

/// Visual color variant for a live brush/eraser contour cursor.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub enum BrushRingKind {
    Normal,
    Eraser,
    TransparentErase,
    SelectionPen,
    SelectionEraser,
}

/// Quantized hardware brush-ring cursor specification used as cache key.
#[derive(Copy, Clone, PartialEq, Eq, Hash, Debug)]
pub struct BrushCursorSpec {
    pub radius_px: u16,
    pub roundness_pct: u8,
    pub rotation_deg: i16,
    pub kind: BrushRingKind,
}

/// Renders a crisp RGBA32 hardware OS cursor bitmap showing the live brush/eraser contour ring.
///
/// Returns `None` if the requested diameter exceeds [`MAX_HW_BRUSH_CURSOR_PX`], so callers can
/// fall back to [`StudioCursor::BrushPrecision`] plus the software overlay ring.
#[must_use]
pub fn render_brush_ring_cursor_rgba(
    spec: BrushCursorSpec,
) -> Option<(u32, u32, i32, i32, Vec<u8>)> {
    let r = f32::from(spec.radius_px.max(3));
    if u32::from(spec.radius_px) * 2 + 8 > MAX_HW_BRUSH_CURSOR_PX {
        return None;
    }
    let raw_dim = (u32::from(spec.radius_px) * 2 + 8).clamp(24, MAX_HW_BRUSH_CURSOR_PX);
    let dim = (raw_dim + 1) & !1;
    let half = (dim / 2) as f32;
    let center = half + 0.5;
    let roundness = (f32::from(spec.roundness_pct.clamp(5, 100)) / 100.0).clamp(0.05, 1.0);
    let rot_rad = f32::from(spec.rotation_deg).to_radians();
    let (sin_r, cos_r) = (-rot_rad).sin_cos();

    let (ring_r, ring_g, ring_b): (f32, f32, f32) = match spec.kind {
        BrushRingKind::Normal => (255.0, 255.0, 255.0),
        BrushRingKind::Eraser => (251.0, 113.0, 133.0),
        BrushRingKind::TransparentErase => (245.0, 158.0, 11.0),
        BrushRingKind::SelectionPen => (56.0, 189.0, 248.0),
        BrushRingKind::SelectionEraser => (251.0, 146.0, 60.0),
    };

    let size = dim as usize;
    let mut rgba = vec![0u8; size * size * 4];
    let inner_half_w = 0.65_f32;
    let outline_pad = 0.85_f32;
    let show_center_dot = spec.radius_px >= 8 && spec.kind == BrushRingKind::Normal;

    for y in 0..size {
        let py = y as f32 + 0.5;
        let dy = py - center;
        for x in 0..size {
            let px = x as f32 + 0.5;
            let dx = px - center;

            let ring_d = if roundness >= 0.99 {
                (dx.hypot(dy) - r).abs()
            } else {
                let lx = dx * cos_r - dy * sin_r;
                let ly = dx * sin_r + dy * cos_r;
                let a = r;
                let b = (r * roundness).max(1.5);
                let k0 = (lx / a).hypot(ly / b);
                if k0 > 1e-4 {
                    let gx = lx / (a * a);
                    let gy = ly / (b * b);
                    let g = gx.hypot(gy).max(1e-5);
                    ((k0 - 1.0) * k0 / g).abs()
                } else {
                    b
                }
            };

            let d_ring = ring_d - inner_half_w;
            let mut inner_cov = (0.6 - d_ring).clamp(0.0, 1.0);
            let mut outer_cov = (0.6 - (d_ring - outline_pad)).clamp(0.0, 1.0);
            let mut fg_rgb = (ring_r, ring_g, ring_b);

            if show_center_dot {
                let d_dot = dx.hypot(dy) - 1.1;
                let dot_inner = (0.6 - d_dot).clamp(0.0, 1.0);
                let dot_outer = (0.6 - (d_dot - 0.7)).clamp(0.0, 1.0);
                if dot_outer > outer_cov {
                    outer_cov = dot_outer;
                }
                if dot_inner > inner_cov {
                    inner_cov = dot_inner;
                    fg_rgb = (96.0, 165.0, 250.0);
                }
            }

            let alpha = outer_cov.max(inner_cov);
            if alpha <= 0.004 {
                continue;
            }
            let r_col = (18.0 * (1.0 - inner_cov) + fg_rgb.0 * inner_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let g_col = (21.0 * (1.0 - inner_cov) + fg_rgb.1 * inner_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let b_col = (28.0 * (1.0 - inner_cov) + fg_rgb.2 * inner_cov)
                .round()
                .clamp(0.0, 255.0) as u8;
            let off = (y * size + x) * 4;
            rgba[off] = r_col;
            rgba[off + 1] = g_col;
            rgba[off + 2] = b_col;
            rgba[off + 3] = (alpha * 255.0).round() as u8;
        }
    }

    let hot = (dim / 2) as i32;
    Some((dim, dim, hot, hot, rgba))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn base_input() -> CanvasCursorInput {
        CanvasCursorInput {
            pointer_over_canvas: true,
            pointer_over_ui: false,
            nav: CanvasNavState::default(),
            tool: ActiveTool::Pen,
            active_layer_editable: true,
            free_transform_active: false,
            transform_hover: None,
        }
    }

    #[test]
    fn scaled_tool_hotspot_tracks_pixel_center() {
        for size in [32, 40, 48, 64, 32] {
            let (w, h, x, y, rgba) =
                render_scaled_cursor_rgba(StudioCursor::BrushPrecision, size).unwrap();
            assert_eq!((w, h), (size, size));
            assert_eq!((x, y), ((size / 2 - 1) as i32, (size / 2 - 1) as i32));
            assert_eq!(rgba.len(), (size * size * 4) as usize);
        }
    }
    #[test]
    fn space_and_nav_modifiers_resolve_expected_cursors_and_hide_brush_ring() {
        let mut inp = base_input();
        assert_eq!(
            resolve_canvas_cursor(&inp),
            Some(StudioCursor::BrushPrecision)
        );
        assert!(should_draw_brush_ring(&inp));

        inp.nav.space_held = true;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Grab));
        assert!(!should_draw_brush_ring(&inp));

        inp.nav.panning = true;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Grabbing));
        assert!(!should_draw_brush_ring(&inp));

        inp.nav.panning = false;
        inp.nav.alt_held = true;
        assert_eq!(
            resolve_canvas_cursor(&inp),
            Some(StudioCursor::RotateCanvas)
        );

        inp.nav.alt_held = false;
        inp.nav.ctrl_or_gui_held = true;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Zoom));

        inp.nav.space_held = false;
        inp.nav.alt_held = true;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::ResizeEW));

        inp.nav.ctrl_or_gui_held = false;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Eyedropper));
        assert!(!should_draw_brush_ring(&inp));
    }

    #[test]
    fn ongoing_drag_keeps_cursor_even_if_pointer_leaves_canvas() {
        let mut inp = base_input();
        inp.pointer_over_canvas = false;
        assert_eq!(resolve_canvas_cursor(&inp), None);

        inp.nav.panning = true;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Grabbing));
    }

    #[test]
    fn hidden_layer_blocks_mutating_tools_only() {
        let mut inp = base_input();
        inp.active_layer_editable = false;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::NotAllowed));
        assert!(!should_draw_brush_ring(&inp));

        inp.tool = ActiveTool::SelectRect;
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Crosshair));

        inp.tool = ActiveTool::SelectionPen;
        assert_eq!(
            resolve_canvas_cursor(&inp),
            Some(StudioCursor::BrushPrecision)
        );
        assert!(should_draw_brush_ring(&inp));
    }

    #[test]
    fn free_transform_zones_and_snap_rotation_work() {
        let mut inp = base_input();
        inp.free_transform_active = true;
        assert!(!should_draw_brush_ring(&inp));

        inp.transform_hover = Some(TransformHoverZone::Rotate);
        assert_eq!(
            resolve_canvas_cursor(&inp),
            Some(StudioCursor::RotateCanvas)
        );

        inp.transform_hover = Some(TransformHoverZone::Corner {
            index: 0,
            effective_angle_rad: 45.0_f32.to_radians(),
        });
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::ResizeNWSE));

        inp.transform_hover = Some(TransformHoverZone::Corner {
            index: 1,
            effective_angle_rad: 135.0_f32.to_radians(),
        });
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::ResizeNESW));

        inp.transform_hover = Some(TransformHoverZone::MeshPoint {
            index: 0,
            dragging: false,
        });
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Grab));

        inp.transform_hover = Some(TransformHoverZone::MeshPoint {
            index: 0,
            dragging: true,
        });
        assert_eq!(resolve_canvas_cursor(&inp), Some(StudioCursor::Grabbing));

        let snapped = snap_rotation_rad(22.0_f32.to_radians(), true);
        assert!((snapped.to_degrees() - 15.0).abs() < 1e-4);
    }

    #[test]
    fn all_custom_cursors_render_valid_non_empty_bitmaps() {
        let custom = [
            StudioCursor::Grab,
            StudioCursor::Grabbing,
            StudioCursor::RotateCanvas,
            StudioCursor::Zoom,
            StudioCursor::Eyedropper,
            StudioCursor::FillBucket,
            StudioCursor::MagicWand,
            StudioCursor::Lasso,
            StudioCursor::BrushPrecision,
        ];
        for cur in custom {
            let (w, h, hx, hy, rgba) =
                render_custom_cursor_rgba(cur).expect("custom cursor should render");
            assert_eq!(w, 32);
            assert_eq!(h, 32);
            assert!((0..32).contains(&hx));
            assert!((0..32).contains(&hy));
            assert_eq!(rgba.len(), 32 * 32 * 4);
            assert!(
                rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 200),
                "cursor {cur:?} must have opaque pixels"
            );
        }
    }

    #[test]
    fn hardware_brush_ring_cursor_renders_valid_bitmaps_and_rejects_oversized() {
        for spec in [
            BrushCursorSpec {
                radius_px: 4,
                roundness_pct: 100,
                rotation_deg: 0,
                kind: BrushRingKind::Normal,
            },
            BrushCursorSpec {
                radius_px: 20,
                roundness_pct: 100,
                rotation_deg: 0,
                kind: BrushRingKind::Eraser,
            },
            BrushCursorSpec {
                radius_px: 14,
                roundness_pct: 45,
                rotation_deg: -26,
                kind: BrushRingKind::SelectionPen,
            },
        ] {
            let (w, h, hx, hy, rgba) =
                render_brush_ring_cursor_rgba(spec).expect("brush ring within limit");
            assert_eq!(w, h);
            assert!(w <= MAX_HW_BRUSH_CURSOR_PX);
            assert_eq!(hx, (w / 2) as i32);
            assert_eq!(hy, (h / 2) as i32);
            assert_eq!(rgba.len(), (w as usize) * (h as usize) * 4);
            assert!(rgba.as_chunks::<4>().0.iter().any(|px| px[3] > 200));
        }

        assert!(render_brush_ring_cursor_rgba(BrushCursorSpec {
            radius_px: 80,
            roundness_pct: 100,
            rotation_deg: 0,
            kind: BrushRingKind::Normal,
        })
        .is_none());
    }
}
