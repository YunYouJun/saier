use saier_brush::BrushDab;
use saier_scene::{RulerLayerKind, RulerLayerSpec};
use serde::{Deserialize, Serialize};

/// Active SAI2 geometric ruler / snap guide mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum RulerMode {
    #[default]
    None,
    Straight,
    Ellipse,
    PerspectiveSnap,
}

/// Active SAI2 symmetry mirror / kaleidoscope mode.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
pub enum SymmetryMode {
    #[default]
    None,
    Vertical,
    Horizontal,
    Quad,
    Radial,
}

/// Document-space geometric ruler parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RulerState {
    pub mode: RulerMode,
    pub origin: [f32; 2],
    pub angle_rad: f32,
    pub radius_x: f32,
    pub radius_y: f32,
    pub vanishing_point_a: [f32; 2],
    pub vanishing_point_b: [f32; 2],
}

impl Default for RulerState {
    fn default() -> Self {
        Self {
            mode: RulerMode::None,
            origin: [960.0, 540.0],
            angle_rad: 0.0,
            radius_x: 320.0,
            radius_y: 220.0,
            vanishing_point_a: [200.0, 360.0],
            vanishing_point_b: [1720.0, 360.0],
        }
    }
}

/// Document-space symmetry mirroring parameters.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct SymmetryState {
    pub mode: SymmetryMode,
    pub axis_x: f32,
    pub axis_y: f32,
    pub radial_count: u8,
}

impl Default for SymmetryState {
    fn default() -> Self {
        Self {
            mode: SymmetryMode::None,
            axis_x: 960.0,
            axis_y: 540.0,
            radial_count: 6,
        }
    }
}

/// Snaps a document-space pointer coordinate to the active geometric ruler.
#[must_use]
pub fn snap_stroke_point(
    pt: [f32; 2],
    stroke_start: Option<[f32; 2]>,
    ruler: &RulerState,
) -> [f32; 2] {
    match ruler.mode {
        RulerMode::None => pt,
        RulerMode::Straight => {
            let dir = [ruler.angle_rad.cos(), ruler.angle_rad.sin()];
            let anchor = stroke_start.unwrap_or(ruler.origin);
            let vx = pt[0] - anchor[0];
            let vy = pt[1] - anchor[1];
            let proj = vx * dir[0] + vy * dir[1];
            [anchor[0] + dir[0] * proj, anchor[1] + dir[1] * proj]
        }
        RulerMode::Ellipse => {
            let rx = ruler.radius_x.max(8.0);
            let ry = ruler.radius_y.max(8.0);
            let dx = pt[0] - ruler.origin[0];
            let dy = pt[1] - ruler.origin[1];
            let (s, c) = ruler.angle_rad.sin_cos();
            let lx = dx * c + dy * s;
            let ly = -dx * s + dy * c;
            let theta = (ly / ry).atan2(lx / rx);
            let ex = rx * theta.cos();
            let ey = ry * theta.sin();
            [
                ruler.origin[0] + ex * c - ey * s,
                ruler.origin[1] + ex * s + ey * c,
            ]
        }
        RulerMode::PerspectiveSnap => {
            let anchor = stroke_start.unwrap_or(pt);
            // Snap toward whichever vanishing point produces the smaller perpendicular deviation.
            let snap_to_vp = |vp: [f32; 2]| -> ([f32; 2], f32) {
                let vx = anchor[0] - vp[0];
                let vy = anchor[1] - vp[1];
                let len = vx.hypot(vy);
                if len <= 1e-4 {
                    return (pt, 0.0);
                }
                let ux = vx / len;
                let uy = vy / len;
                let px = pt[0] - vp[0];
                let py = pt[1] - vp[1];
                let proj = px * ux + py * uy;
                let snapped = [vp[0] + ux * proj, vp[1] + uy * proj];
                let err = (pt[0] - snapped[0]).hypot(pt[1] - snapped[1]);
                (snapped, err)
            };
            let (sa, ea) = snap_to_vp(ruler.vanishing_point_a);
            let (sb, eb) = snap_to_vp(ruler.vanishing_point_b);
            if ea <= eb {
                sa
            } else {
                sb
            }
        }
    }
}

/// Snaps `pt` deterministically onto an independent [`RulerLayerSpec`] guide.
#[must_use]
pub fn snap_stroke_point_to_ruler_layer(
    spec: &RulerLayerSpec,
    stroke_start: Option<[f32; 2]>,
    pt: [f32; 2],
) -> [f32; 2] {
    if !spec.snap_enabled {
        return pt;
    }
    let anchor = stroke_start.unwrap_or(pt);
    let snap_line_dir = |origin: [f32; 2], dir: [f32; 2]| -> ([f32; 2], f32) {
        let len = dir[0].hypot(dir[1]);
        if len <= 1e-4 {
            return (pt, f32::INFINITY);
        }
        let ux = dir[0] / len;
        let uy = dir[1] / len;
        let proj = (pt[0] - origin[0]) * ux + (pt[1] - origin[1]) * uy;
        let snapped = [origin[0] + ux * proj, origin[1] + uy * proj];
        let err = (pt[0] - snapped[0]).hypot(pt[1] - snapped[1]);
        (snapped, err)
    };
    let snap_to_vp = |vp: [f32; 2]| -> ([f32; 2], f32) {
        snap_line_dir(vp, [anchor[0] - vp[0], anchor[1] - vp[1]])
    };

    match spec.kind {
        RulerLayerKind::Parallel => {
            let dir = [spec.angle_rad.cos(), spec.angle_rad.sin()];
            snap_line_dir(stroke_start.unwrap_or(spec.origin), dir).0
        }
        RulerLayerKind::Ellipse => {
            let rx = spec.radii[0].max(8.0);
            let ry = spec.radii[1].max(8.0);
            let dx = pt[0] - spec.origin[0];
            let dy = pt[1] - spec.origin[1];
            let (s, c) = spec.angle_rad.sin_cos();
            let lx = dx * c + dy * s;
            let ly = -dx * s + dy * c;
            let theta = (ly / ry).atan2(lx / rx);
            let ex = rx * theta.cos();
            let ey = ry * theta.sin();
            [
                spec.origin[0] + ex * c - ey * s,
                spec.origin[1] + ex * s + ey * c,
            ]
        }
        RulerLayerKind::Concentric => {
            let r = (anchor[0] - spec.origin[0])
                .hypot(anchor[1] - spec.origin[1])
                .max(4.0);
            let theta = (pt[1] - spec.origin[1]).atan2(pt[0] - spec.origin[0]);
            [
                spec.origin[0] + r * theta.cos(),
                spec.origin[1] + r * theta.sin(),
            ]
        }
        RulerLayerKind::Radial => snap_to_vp(spec.origin).0,
        RulerLayerKind::Perspective1P => {
            let mut best = snap_to_vp(spec.vp_a);
            let h = snap_line_dir(anchor, [1.0, 0.0]);
            if h.1 < best.1 {
                best = h;
            }
            if spec.snap_vertical {
                let v = snap_line_dir(anchor, [0.0, 1.0]);
                if v.1 < best.1 {
                    best = v;
                }
            }
            best.0
        }
        RulerLayerKind::Perspective2P => {
            let mut best = snap_to_vp(spec.vp_a);
            let b = snap_to_vp(spec.vp_b);
            if b.1 < best.1 {
                best = b;
            }
            if spec.snap_vertical {
                let v = snap_line_dir(anchor, [0.0, 1.0]);
                if v.1 < best.1 {
                    best = v;
                }
            }
            best.0
        }
        RulerLayerKind::Perspective3P => {
            let mut best = snap_to_vp(spec.vp_a);
            for vp in [spec.vp_b, spec.vp_c] {
                let cand = snap_to_vp(vp);
                if cand.1 < best.1 {
                    best = cand;
                }
            }
            if spec.snap_vertical {
                let v = snap_line_dir(anchor, [0.0, 1.0]);
                if v.1 < best.1 {
                    best = v;
                }
            }
            best.0
        }
    }
}

/// Expands a slice of [`BrushDab`] according to the active [`SymmetryState`].
#[must_use]
pub fn expand_symmetry_dabs(dabs: &[BrushDab], sym: &SymmetryState) -> Vec<BrushDab> {
    if sym.mode == SymmetryMode::None || dabs.is_empty() {
        return dabs.to_vec();
    }
    let mut out = Vec::new();
    match sym.mode {
        SymmetryMode::None => return dabs.to_vec(),
        SymmetryMode::Vertical => {
            for &dab in dabs {
                out.push(dab);
                let mut m = dab;
                m.x = 2.0 * sym.axis_x - dab.x;
                out.push(m);
            }
        }
        SymmetryMode::Horizontal => {
            for &dab in dabs {
                out.push(dab);
                let mut m = dab;
                m.y = 2.0 * sym.axis_y - dab.y;
                out.push(m);
            }
        }
        SymmetryMode::Quad => {
            for &dab in dabs {
                out.push(dab);
                let mut mx = dab;
                mx.x = 2.0 * sym.axis_x - dab.x;
                out.push(mx);
                let mut my = dab;
                my.y = 2.0 * sym.axis_y - dab.y;
                out.push(my);
                let mut mxy = dab;
                mxy.x = 2.0 * sym.axis_x - dab.x;
                mxy.y = 2.0 * sym.axis_y - dab.y;
                out.push(mxy);
            }
        }
        SymmetryMode::Radial => {
            let count = sym.radial_count.max(2);
            let step = std::f32::consts::TAU / f32::from(count);
            for &dab in dabs {
                let vx = dab.x - sym.axis_x;
                let vy = dab.y - sym.axis_y;
                for k in 0..count {
                    let ang = step * f32::from(k);
                    let (s, c) = ang.sin_cos();
                    let mut rot = dab;
                    rot.x = sym.axis_x + vx * c - vy * s;
                    rot.y = sym.axis_y + vx * s + vy * c;
                    out.push(rot);
                }
            }
        }
    }
    out
}

/// Expands a single document coordinate according to the active [`SymmetryState`].
#[must_use]
pub fn expand_symmetry_point(pt: [f32; 2], sym: &SymmetryState) -> Vec<[f32; 2]> {
    match sym.mode {
        SymmetryMode::None => vec![pt],
        SymmetryMode::Vertical => vec![pt, [2.0 * sym.axis_x - pt[0], pt[1]]],
        SymmetryMode::Horizontal => vec![pt, [pt[0], 2.0 * sym.axis_y - pt[1]]],
        SymmetryMode::Quad => vec![
            pt,
            [2.0 * sym.axis_x - pt[0], pt[1]],
            [pt[0], 2.0 * sym.axis_y - pt[1]],
            [2.0 * sym.axis_x - pt[0], 2.0 * sym.axis_y - pt[1]],
        ],
        SymmetryMode::Radial => {
            let count = sym.radial_count.max(2);
            let step = std::f32::consts::TAU / f32::from(count);
            let vx = pt[0] - sym.axis_x;
            let vy = pt[1] - sym.axis_y;
            (0..count)
                .map(|k| {
                    let ang = step * f32::from(k);
                    let (s, c) = ang.sin_cos();
                    [sym.axis_x + vx * c - vy * s, sym.axis_y + vx * s + vy * c]
                })
                .collect()
        }
    }
}
