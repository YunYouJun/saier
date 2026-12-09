use crate::perspective::clip_segment_rect;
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
            let (hs, hc) = spec.angle_rad.sin_cos();
            let h = snap_line_dir(anchor, [hc, hs]);
            if h.1 < best.1 {
                best = h;
            }
            if spec.snap_vertical {
                let v = snap_line_dir(anchor, [-hs, hc]);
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
                let hdx = spec.vp_b[0] - spec.vp_a[0];
                let hdy = spec.vp_b[1] - spec.vp_a[1];
                let hlen = hdx.hypot(hdy);
                let vert_dir = if hlen > 1e-4 {
                    [-hdy / hlen, hdx / hlen]
                } else {
                    [0.0, 1.0]
                };
                let v = snap_line_dir(anchor, vert_dir);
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

/// Interactive handle role for direct canvas manipulation of a [`RulerLayerSpec`].
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RulerHandleKind {
    Origin,
    Angle,
    RadiusX,
    RadiusY,
    Rotate,
    VpA,
    VpB,
    VpC,
    HorizonMove,
    HorizonRotate,
}

impl RulerHandleKind {
    /// Canonical lowercase snake_case name exposed to FFI and UI overlays.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Origin => "origin",
            Self::Angle => "angle",
            Self::RadiusX => "radius_x",
            Self::RadiusY => "radius_y",
            Self::Rotate => "rotate",
            Self::VpA => "vp_a",
            Self::VpB => "vp_b",
            Self::VpC => "vp_c",
            Self::HorizonMove => "horizon_move",
            Self::HorizonRotate => "horizon_rotate",
        }
    }
}

/// Document-space geometry and metadata for a single interactive ruler handle.
#[derive(Clone, Debug, PartialEq)]
pub struct RulerHandleSpec {
    pub kind: RulerHandleKind,
    pub pos_doc: [f32; 2],
    pub label: &'static str,
    pub pivot_doc: [f32; 2],
    pub is_primary: bool,
}

fn snap_angle_step(rad: f32, step_deg: f32) -> f32 {
    let step = step_deg.to_radians();
    (rad / step).round() * step
}

fn snap_offset_45(start: [f32; 2], cur: [f32; 2]) -> [f32; 2] {
    let dx = cur[0] - start[0];
    let dy = cur[1] - start[1];
    let dist = dx.hypot(dy);
    if dist <= 1e-4 {
        return start;
    }
    let ang = snap_angle_step(dy.atan2(dx), 45.0);
    let (s, c) = ang.sin_cos();
    [start[0] + dist * c, start[1] + dist * s]
}

fn wrap_angle_pi(rad: f32) -> f32 {
    let tau = std::f32::consts::TAU;
    (rad + std::f32::consts::PI).rem_euclid(tau) - std::f32::consts::PI
}

fn clip_infinite_line_rect(
    pt: [f32; 2],
    dir: [f32; 2],
    cw: f32,
    ch: f32,
) -> Option<([f32; 2], [f32; 2])> {
    let len = dir[0].hypot(dir[1]);
    if len <= 1e-4 {
        return None;
    }
    let ux = dir[0] / len;
    let uy = dir[1] / len;
    let proj_t = (cw * 0.5 - pt[0]) * ux + (ch * 0.5 - pt[1]) * uy;
    let closest = [pt[0] + ux * proj_t, pt[1] + uy * proj_t];
    let span = cw.hypot(ch) * 2.0;
    clip_segment_rect(
        [closest[0] - ux * span, closest[1] - uy * span],
        [closest[0] + ux * span, closest[1] + uy * span],
        cw,
        ch,
    )
}

fn horizon_anchor_2p_doc(vp_a: [f32; 2], vp_b: [f32; 2], cw: f32, ch: f32) -> [f32; 2] {
    let mid = [(vp_a[0] + vp_b[0]) * 0.5, (vp_a[1] + vp_b[1]) * 0.5];
    if mid[0] >= 0.0 && mid[0] <= cw && mid[1] >= 0.0 && mid[1] <= ch {
        return mid;
    }
    if let Some((ca, cb)) =
        clip_infinite_line_rect(vp_a, [vp_b[0] - vp_a[0], vp_b[1] - vp_a[1]], cw, ch)
    {
        return [(ca[0] + cb[0]) * 0.5, (ca[1] + cb[1]) * 0.5];
    }
    mid
}

/// Computes document-space handle coordinates for an independent [`RulerLayerSpec`].
#[must_use]
pub fn compute_ruler_handles_doc(
    spec: &RulerLayerSpec,
    canvas_w: u32,
    canvas_h: u32,
    zoom: f32,
) -> Vec<RulerHandleSpec> {
    let cw = canvas_w.max(1) as f32;
    let ch = canvas_h.max(1) as f32;
    let z = zoom.max(0.05);
    let (s, c) = spec.angle_rad.sin_cos();

    match spec.kind {
        RulerLayerKind::Parallel => {
            let arm = (96.0 / z).clamp(32.0, 240.0);
            vec![
                RulerHandleSpec {
                    kind: RulerHandleKind::Origin,
                    pos_doc: spec.origin,
                    label: "O",
                    pivot_doc: spec.origin,
                    is_primary: true,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::Angle,
                    pos_doc: [spec.origin[0] + c * arm, spec.origin[1] + s * arm],
                    label: "∠",
                    pivot_doc: spec.origin,
                    is_primary: false,
                },
            ]
        }
        RulerLayerKind::Ellipse => {
            let u = [c, s];
            let v = [-s, c];
            let rx = spec.radii[0].max(8.0);
            let ry = spec.radii[1].max(8.0);
            let stem = (28.0 / z).clamp(12.0, 96.0);
            vec![
                RulerHandleSpec {
                    kind: RulerHandleKind::Origin,
                    pos_doc: spec.origin,
                    label: "C",
                    pivot_doc: spec.origin,
                    is_primary: true,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::RadiusX,
                    pos_doc: [spec.origin[0] + u[0] * rx, spec.origin[1] + u[1] * rx],
                    label: "Rx",
                    pivot_doc: spec.origin,
                    is_primary: false,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::RadiusY,
                    pos_doc: [spec.origin[0] + v[0] * ry, spec.origin[1] + v[1] * ry],
                    label: "Ry",
                    pivot_doc: spec.origin,
                    is_primary: false,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::Rotate,
                    pos_doc: [
                        spec.origin[0] - v[0] * (ry + stem),
                        spec.origin[1] - v[1] * (ry + stem),
                    ],
                    label: "↻",
                    pivot_doc: spec.origin,
                    is_primary: false,
                },
            ]
        }
        RulerLayerKind::Concentric => {
            let r = spec.radii[0].max(16.0);
            vec![
                RulerHandleSpec {
                    kind: RulerHandleKind::Origin,
                    pos_doc: spec.origin,
                    label: "C",
                    pivot_doc: spec.origin,
                    is_primary: true,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::RadiusX,
                    pos_doc: [spec.origin[0] + r, spec.origin[1]],
                    label: "R",
                    pivot_doc: spec.origin,
                    is_primary: false,
                },
            ]
        }
        RulerLayerKind::Radial => vec![RulerHandleSpec {
            kind: RulerHandleKind::Origin,
            pos_doc: spec.origin,
            label: "VP",
            pivot_doc: spec.origin,
            is_primary: true,
        }],
        RulerLayerKind::Perspective1P => {
            let arm = (96.0 / z).clamp(32.0, 240.0);
            let vp_inside = spec.vp_a[0] >= 0.0
                && spec.vp_a[0] <= cw
                && spec.vp_a[1] >= 0.0
                && spec.vp_a[1] <= ch;
            let (h_move_pos, h_pivot) = if vp_inside {
                ([spec.vp_a[0] - c * arm, spec.vp_a[1] - s * arm], spec.vp_a)
            } else {
                let anchor = clip_infinite_line_rect(spec.vp_a, [c, s], cw, ch)
                    .map_or(spec.vp_a, |(a, b)| {
                        [(a[0] + b[0]) * 0.5, (a[1] + b[1]) * 0.5]
                    });
                (anchor, anchor)
            };
            vec![
                RulerHandleSpec {
                    kind: RulerHandleKind::VpA,
                    pos_doc: spec.vp_a,
                    label: "VP1",
                    pivot_doc: spec.vp_a,
                    is_primary: true,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::HorizonMove,
                    pos_doc: h_move_pos,
                    label: "H",
                    pivot_doc: h_pivot,
                    is_primary: false,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::HorizonRotate,
                    pos_doc: [h_pivot[0] + c * arm, h_pivot[1] + s * arm],
                    label: "H°",
                    pivot_doc: h_pivot,
                    is_primary: false,
                },
            ]
        }
        RulerLayerKind::Perspective2P | RulerLayerKind::Perspective3P => {
            let h_anchor = horizon_anchor_2p_doc(spec.vp_a, spec.vp_b, cw, ch);
            let dx = spec.vp_b[0] - spec.vp_a[0];
            let dy = spec.vp_b[1] - spec.vp_a[1];
            let dist = dx.hypot(dy);
            let dir = if dist > 1e-3 {
                [dx / dist, dy / dist]
            } else {
                [1.0, 0.0]
            };
            let arm = (72.0 / z).clamp(24.0, 200.0).min((dist * 0.25).max(20.0));
            let mut out = vec![
                RulerHandleSpec {
                    kind: RulerHandleKind::VpA,
                    pos_doc: spec.vp_a,
                    label: "VP1",
                    pivot_doc: spec.vp_b,
                    is_primary: true,
                },
                RulerHandleSpec {
                    kind: RulerHandleKind::VpB,
                    pos_doc: spec.vp_b,
                    label: "VP2",
                    pivot_doc: spec.vp_a,
                    is_primary: false,
                },
            ];
            if spec.kind == RulerLayerKind::Perspective3P {
                out.push(RulerHandleSpec {
                    kind: RulerHandleKind::VpC,
                    pos_doc: spec.vp_c,
                    label: "VP3",
                    pivot_doc: h_anchor,
                    is_primary: false,
                });
            }
            out.push(RulerHandleSpec {
                kind: RulerHandleKind::HorizonMove,
                pos_doc: h_anchor,
                label: "H",
                pivot_doc: h_anchor,
                is_primary: false,
            });
            out.push(RulerHandleSpec {
                kind: RulerHandleKind::HorizonRotate,
                pos_doc: [h_anchor[0] + dir[0] * arm, h_anchor[1] + dir[1] * arm],
                label: "H°",
                pivot_doc: h_anchor,
                is_primary: false,
            });
            out
        }
    }
}

/// Builds clipped document-space horizon segment and convergence/grid rays `(axis, p0, p1)`.
#[must_use]
#[allow(clippy::type_complexity)]
pub fn build_ruler_guide_rays_doc(
    spec: &RulerLayerSpec,
    canvas_w: u32,
    canvas_h: u32,
) -> (Option<([f32; 2], [f32; 2])>, Vec<(u8, [f32; 2], [f32; 2])>) {
    let cw = canvas_w.max(1) as f32;
    let ch = canvas_h.max(1) as f32;
    let density = spec.grid_density.clamp(2, 32) as usize;
    let mut rays = Vec::new();

    let emit_vp_fan =
        |axis: u8, vp: [f32; 2], count: usize, rays: &mut Vec<(u8, [f32; 2], [f32; 2])>| {
            let diag = cw.hypot(ch);
            let inside = vp[0] >= 0.0 && vp[0] <= cw && vp[1] >= 0.0 && vp[1] <= ch;
            if inside {
                let total = count * 2;
                let reach = diag * 2.0;
                for i in 0..total {
                    let ang = (i as f32 / total as f32) * std::f32::consts::TAU;
                    let (sa, ca) = ang.sin_cos();
                    let far = [vp[0] + ca * reach, vp[1] + sa * reach];
                    if let Some((a, b)) = clip_segment_rect(vp, far, cw, ch) {
                        rays.push((axis, a, b));
                    }
                }
            } else {
                let cx = cw * 0.5 - vp[0];
                let cy = ch * 0.5 - vp[1];
                let dist = cx.hypot(cy);
                let base_ang = cy.atan2(cx);
                let corners = [[0.0, 0.0], [cw, 0.0], [cw, ch], [0.0, ch]];
                let mut min_d = f32::INFINITY;
                let mut max_d = f32::NEG_INFINITY;
                for c in corners {
                    let d = wrap_angle_pi((c[1] - vp[1]).atan2(c[0] - vp[0]) - base_ang);
                    min_d = min_d.min(d);
                    max_d = max_d.max(d);
                }
                let span_ang = (max_d - min_d).max(1e-3);
                let inset = span_ang * 0.04;
                let lo = min_d + inset;
                let hi = max_d - inset;
                let reach = dist + diag * 1.5;
                for i in 0..count {
                    let ang = if count <= 1 {
                        base_ang + (lo + hi) * 0.5
                    } else {
                        let u = i as f32 / (count - 1) as f32;
                        base_ang + lo + (hi - lo) * u
                    };
                    let (sa, ca) = ang.sin_cos();
                    let far = [vp[0] + ca * reach, vp[1] + sa * reach];
                    if let Some((a, b)) = clip_segment_rect(vp, far, cw, ch) {
                        rays.push((axis, a, b));
                    }
                }
            }
        };

    match spec.kind {
        RulerLayerKind::Parallel => {
            let (s, c) = spec.angle_rad.sin_cos();
            let normal = [-s, c];
            let half_span = cw.hypot(ch) * 0.45;
            for i in 0..density {
                let t = (i as f32 / (density - 1) as f32) * 2.0 - 1.0;
                let anchor = [
                    spec.origin[0] + normal[0] * (t * half_span),
                    spec.origin[1] + normal[1] * (t * half_span),
                ];
                if let Some((a, b)) = clip_infinite_line_rect(anchor, [c, s], cw, ch) {
                    rays.push((0, a, b));
                }
            }
            (None, rays)
        }
        RulerLayerKind::Radial => {
            let total = density.max(4) * 2;
            let reach = cw.hypot(ch) * 2.0;
            for i in 0..total {
                let ang = (i as f32 / total as f32) * std::f32::consts::TAU;
                let (sa, ca) = ang.sin_cos();
                let far = [spec.origin[0] + ca * reach, spec.origin[1] + sa * reach];
                if let Some((a, b)) = clip_segment_rect(spec.origin, far, cw, ch) {
                    rays.push((0, a, b));
                }
            }
            (None, rays)
        }
        RulerLayerKind::Perspective1P => {
            let (s, c) = spec.angle_rad.sin_cos();
            let horizon = clip_infinite_line_rect(spec.vp_a, [c, s], cw, ch);
            emit_vp_fan(0, spec.vp_a, density, &mut rays);
            (horizon, rays)
        }
        RulerLayerKind::Perspective2P => {
            let horizon = clip_infinite_line_rect(
                spec.vp_a,
                [spec.vp_b[0] - spec.vp_a[0], spec.vp_b[1] - spec.vp_a[1]],
                cw,
                ch,
            );
            emit_vp_fan(0, spec.vp_a, density, &mut rays);
            emit_vp_fan(1, spec.vp_b, density, &mut rays);
            (horizon, rays)
        }
        RulerLayerKind::Perspective3P => {
            let horizon = clip_infinite_line_rect(
                spec.vp_a,
                [spec.vp_b[0] - spec.vp_a[0], spec.vp_b[1] - spec.vp_a[1]],
                cw,
                ch,
            );
            emit_vp_fan(0, spec.vp_a, density, &mut rays);
            emit_vp_fan(1, spec.vp_b, density, &mut rays);
            emit_vp_fan(2, spec.vp_c, density, &mut rays);
            (horizon, rays)
        }
        RulerLayerKind::Ellipse | RulerLayerKind::Concentric => (None, rays),
    }
}

/// Levels a perspective ruler horizon cleanly to 0° while preserving VP separation for 2P/3P.
pub fn level_ruler_horizon(spec: &mut RulerLayerSpec) {
    spec.angle_rad = 0.0;
    if matches!(
        spec.kind,
        RulerLayerKind::Perspective2P | RulerLayerKind::Perspective3P
    ) {
        let mid_x = (spec.vp_a[0] + spec.vp_b[0]) * 0.5;
        let mid_y = (spec.vp_a[1] + spec.vp_b[1]) * 0.5;
        let half_dist =
            ((spec.vp_b[0] - spec.vp_a[0]).hypot(spec.vp_b[1] - spec.vp_a[1]) * 0.5).max(32.0);
        let sign = if spec.vp_b[0] < spec.vp_a[0] {
            -1.0
        } else {
            1.0
        };
        spec.vp_a = [mid_x - sign * half_dist, mid_y];
        spec.vp_b = [mid_x + sign * half_dist, mid_y];
    }
}

/// Applies an interactive canvas handle drag to produce an updated [`RulerLayerSpec`].
#[must_use]
pub fn apply_ruler_handle_drag(
    start_spec: &RulerLayerSpec,
    handle: RulerHandleKind,
    start_doc: [f32; 2],
    cur_doc: [f32; 2],
    pivot_doc: [f32; 2],
    start_pointer_angle: f32,
    shift_held: bool,
) -> RulerLayerSpec {
    let mut next = start_spec.clone();
    let delta = [cur_doc[0] - start_doc[0], cur_doc[1] - start_doc[1]];
    match handle {
        RulerHandleKind::Origin => {
            let moved = [
                start_spec.origin[0] + delta[0],
                start_spec.origin[1] + delta[1],
            ];
            next.origin = if shift_held {
                let dx = moved[0] - start_spec.origin[0];
                let dy = moved[1] - start_spec.origin[1];
                if dx.abs() >= dy.abs() {
                    [moved[0], start_spec.origin[1]]
                } else {
                    [start_spec.origin[0], moved[1]]
                }
            } else {
                moved
            };
        }
        RulerHandleKind::Angle => {
            let cur_ang = (cur_doc[1] - pivot_doc[1]).atan2(cur_doc[0] - pivot_doc[0]);
            let raw = start_spec.angle_rad + wrap_angle_pi(cur_ang - start_pointer_angle);
            next.angle_rad = wrap_angle_pi(if shift_held {
                snap_angle_step(raw, 15.0)
            } else {
                raw
            });
        }
        RulerHandleKind::RadiusX => {
            if start_spec.kind == RulerLayerKind::Concentric {
                let start_r = (start_doc[0] - start_spec.origin[0])
                    .hypot(start_doc[1] - start_spec.origin[1]);
                let cur_r =
                    (cur_doc[0] - start_spec.origin[0]).hypot(cur_doc[1] - start_spec.origin[1]);
                let r = (start_spec.radii[0] + (cur_r - start_r)).clamp(16.0, 4096.0);
                next.radii[0] = if shift_held {
                    (r / 16.0).round().max(1.0) * 16.0
                } else {
                    r
                };
            } else {
                let (s, c) = start_spec.angle_rad.sin_cos();
                let delta_proj = delta[0] * c + delta[1] * s;
                let rx = (start_spec.radii[0] + delta_proj).clamp(8.0, 4096.0);
                next.radii[0] = rx;
                if shift_held {
                    next.radii[1] = rx;
                }
            }
        }
        RulerHandleKind::RadiusY => {
            let (s, c) = start_spec.angle_rad.sin_cos();
            let delta_proj = -delta[0] * s + delta[1] * c;
            let ry = (start_spec.radii[1] + delta_proj).clamp(8.0, 4096.0);
            next.radii[1] = ry;
            if shift_held {
                next.radii[0] = ry;
            }
        }
        RulerHandleKind::Rotate => {
            let cur_ang = (cur_doc[1] - pivot_doc[1]).atan2(cur_doc[0] - pivot_doc[0]);
            let raw = start_spec.angle_rad + wrap_angle_pi(cur_ang - start_pointer_angle);
            next.angle_rad = wrap_angle_pi(if shift_held {
                snap_angle_step(raw, 15.0)
            } else {
                raw
            });
        }
        RulerHandleKind::VpA => {
            let moved = [start_spec.vp_a[0] + delta[0], start_spec.vp_a[1] + delta[1]];
            if start_spec.kind == RulerLayerKind::Perspective1P {
                next.vp_a = if shift_held {
                    snap_offset_45(start_spec.vp_a, moved)
                } else {
                    moved
                };
            } else {
                next.vp_a = if shift_held {
                    let dx = moved[0] - start_spec.vp_b[0];
                    let dy = moved[1] - start_spec.vp_b[1];
                    let dist = dx.hypot(dy).max(16.0);
                    let ang = snap_angle_step(dy.atan2(dx), 15.0);
                    [
                        start_spec.vp_b[0] + dist * ang.cos(),
                        start_spec.vp_b[1] + dist * ang.sin(),
                    ]
                } else {
                    moved
                };
                next.angle_rad =
                    wrap_angle_pi((next.vp_b[1] - next.vp_a[1]).atan2(next.vp_b[0] - next.vp_a[0]));
            }
        }
        RulerHandleKind::VpB => {
            let moved = [start_spec.vp_b[0] + delta[0], start_spec.vp_b[1] + delta[1]];
            next.vp_b = if shift_held {
                let dx = moved[0] - start_spec.vp_a[0];
                let dy = moved[1] - start_spec.vp_a[1];
                let dist = dx.hypot(dy).max(16.0);
                let ang = snap_angle_step(dy.atan2(dx), 15.0);
                [
                    start_spec.vp_a[0] + dist * ang.cos(),
                    start_spec.vp_a[1] + dist * ang.sin(),
                ]
            } else {
                moved
            };
            next.angle_rad =
                wrap_angle_pi((next.vp_b[1] - next.vp_a[1]).atan2(next.vp_b[0] - next.vp_a[0]));
        }
        RulerHandleKind::VpC => {
            let moved = [start_spec.vp_c[0] + delta[0], start_spec.vp_c[1] + delta[1]];
            next.vp_c = if shift_held {
                let dx = moved[0] - pivot_doc[0];
                let dy = moved[1] - pivot_doc[1];
                let dist = dx.hypot(dy).max(16.0);
                let ang = snap_angle_step(dy.atan2(dx), 15.0);
                [
                    pivot_doc[0] + dist * ang.cos(),
                    pivot_doc[1] + dist * ang.sin(),
                ]
            } else {
                moved
            };
        }
        RulerHandleKind::HorizonMove => {
            let mut ddx = delta[0];
            let mut ddy = delta[1];
            if shift_held {
                if ddx.abs() >= ddy.abs() {
                    ddy = 0.0;
                } else {
                    ddx = 0.0;
                }
            }
            next.vp_a = [start_spec.vp_a[0] + ddx, start_spec.vp_a[1] + ddy];
            if start_spec.kind != RulerLayerKind::Perspective1P {
                next.vp_b = [start_spec.vp_b[0] + ddx, start_spec.vp_b[1] + ddy];
            }
        }
        RulerHandleKind::HorizonRotate => {
            if start_spec.kind == RulerLayerKind::Perspective1P {
                let cur_ang = (cur_doc[1] - pivot_doc[1]).atan2(cur_doc[0] - pivot_doc[0]);
                let raw = start_spec.angle_rad + wrap_angle_pi(cur_ang - start_pointer_angle);
                let target_ang = wrap_angle_pi(if shift_held {
                    snap_angle_step(raw, 15.0)
                } else {
                    raw
                });
                let d_ang = target_ang - start_spec.angle_rad;
                let (s, c) = d_ang.sin_cos();
                let vx = start_spec.vp_a[0] - pivot_doc[0];
                let vy = start_spec.vp_a[1] - pivot_doc[1];
                next.vp_a = [
                    pivot_doc[0] + vx * c - vy * s,
                    pivot_doc[1] + vx * s + vy * c,
                ];
                next.angle_rad = target_ang;
            } else {
                let cur_ang = (cur_doc[1] - pivot_doc[1]).atan2(cur_doc[0] - pivot_doc[0]);
                let start_h_ang = (start_spec.vp_b[1] - start_spec.vp_a[1])
                    .atan2(start_spec.vp_b[0] - start_spec.vp_a[0]);
                let mut target_h_ang = start_h_ang + (cur_ang - start_pointer_angle);
                if shift_held {
                    target_h_ang = snap_angle_step(target_h_ang, 15.0);
                }
                let rot_delta = target_h_ang - start_h_ang;
                let (s, c) = rot_delta.sin_cos();
                let rotate_pt = |pt: [f32; 2]| -> [f32; 2] {
                    let vx = pt[0] - pivot_doc[0];
                    let vy = pt[1] - pivot_doc[1];
                    [
                        pivot_doc[0] + vx * c - vy * s,
                        pivot_doc[1] + vx * s + vy * c,
                    ]
                };
                next.vp_a = rotate_pt(start_spec.vp_a);
                next.vp_b = rotate_pt(start_spec.vp_b);
                next.angle_rad = wrap_angle_pi(target_h_ang);
            }
        }
    }
    next
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compute_ruler_handles_and_rays_cover_ellipse_and_3p_perspective() {
        let mut ellipse = RulerLayerSpec {
            kind: RulerLayerKind::Ellipse,
            origin: [400.0, 300.0],
            radii: [180.0, 90.0],
            angle_rad: 0.0,
            ..RulerLayerSpec::default()
        };
        let handles = compute_ruler_handles_doc(&ellipse, 1024, 1024, 1.0);
        assert_eq!(handles.len(), 4);
        assert_eq!(handles[0].kind, RulerHandleKind::Origin);
        assert_eq!(handles[1].kind, RulerHandleKind::RadiusX);
        assert!((handles[1].pos_doc[0] - 580.0).abs() < 1e-3);
        assert_eq!(handles[2].kind, RulerHandleKind::RadiusY);
        assert!((handles[2].pos_doc[1] - 390.0).abs() < 1e-3);
        assert_eq!(handles[3].kind, RulerHandleKind::Rotate);

        ellipse = apply_ruler_handle_drag(
            &ellipse,
            RulerHandleKind::RadiusX,
            handles[1].pos_doc,
            [640.0, 300.0],
            ellipse.origin,
            0.0,
            true,
        );
        assert!((ellipse.radii[0] - 240.0).abs() < 1e-3);
        assert!((ellipse.radii[1] - 240.0).abs() < 1e-3);

        let p3 = RulerLayerSpec {
            kind: RulerLayerKind::Perspective3P,
            vp_a: [120.0, 240.0],
            vp_b: [880.0, 240.0],
            vp_c: [500.0, 1400.0],
            grid_density: 6,
            ..RulerLayerSpec::default()
        };
        let p3_handles = compute_ruler_handles_doc(&p3, 1024, 1024, 1.0);
        assert_eq!(p3_handles.len(), 5);
        assert!(p3_handles.iter().any(|h| h.kind == RulerHandleKind::VpC));
        let (horizon, rays) = build_ruler_guide_rays_doc(&p3, 1024, 1024);
        assert!(horizon.is_some());
        assert!(rays.len() >= 12);
    }

    #[test]
    fn tilted_2p_horizon_rotates_vps_and_snaps_perpendicular_verticals() {
        let base = RulerLayerSpec {
            kind: RulerLayerKind::Perspective2P,
            vp_a: [200.0, 400.0],
            vp_b: [800.0, 400.0],
            snap_vertical: true,
            ..RulerLayerSpec::default()
        };
        let handles = compute_ruler_handles_doc(&base, 1000, 800, 1.0);
        let h_rot = handles
            .iter()
            .find(|h| h.kind == RulerHandleKind::HorizonRotate)
            .expect("HorizonRotate handle");
        let pivot = h_rot.pivot_doc;
        let start_ang = (h_rot.pos_doc[1] - pivot[1]).atan2(h_rot.pos_doc[0] - pivot[0]);
        let target_ang = start_ang + std::f32::consts::FRAC_PI_6; // +30 deg
        let cur_doc = [
            pivot[0] + 72.0 * target_ang.cos(),
            pivot[1] + 72.0 * target_ang.sin(),
        ];
        let rotated = apply_ruler_handle_drag(
            &base,
            RulerHandleKind::HorizonRotate,
            h_rot.pos_doc,
            cur_doc,
            pivot,
            start_ang,
            true,
        );
        assert!((rotated.angle_rad - std::f32::consts::FRAC_PI_6).abs() < 1e-3);
        let h_len_old = (base.vp_b[0] - base.vp_a[0]).hypot(base.vp_b[1] - base.vp_a[1]);
        let h_len_new =
            (rotated.vp_b[0] - rotated.vp_a[0]).hypot(rotated.vp_b[1] - rotated.vp_a[1]);
        assert!((h_len_old - h_len_new).abs() < 1e-2);

        // Stroke near the midpoint heading perpendicular to the 30deg horizon should snap perpendicular (120deg).
        let anchor = [500.0, 600.0];
        let dir_perp = [-rotated.angle_rad.sin(), rotated.angle_rad.cos()];
        let probe = [
            anchor[0] + dir_perp[0] * 80.0,
            anchor[1] + dir_perp[1] * 80.0,
        ];
        let snapped = snap_stroke_point_to_ruler_layer(&rotated, Some(anchor), probe);
        assert!((snapped[0] - probe[0]).hypot(snapped[1] - probe[1]) < 1.0);
    }

    #[test]
    fn off_canvas_far_vp_clips_horizon_rays_exposes_1p_move_and_preserves_grab_offset() {
        let spec = RulerLayerSpec {
            kind: RulerLayerKind::Perspective1P,
            vp_a: [-3100.0, 256.0],
            angle_rad: 0.0,
            grid_density: 2,
            ..RulerLayerSpec::default()
        };
        let (horizon, rays) = build_ruler_guide_rays_doc(&spec, 512, 512);
        let (ha, hb) =
            horizon.expect("far off-canvas horizontal horizon must still clip across canvas");
        assert!((ha[1] - 256.0).abs() < 1e-2 && (hb[1] - 256.0).abs() < 1e-2);
        assert!((hb[0] - ha[0]).abs() > 500.0);
        assert_eq!(
            rays.len(),
            2,
            "density=2 off-canvas VP must hit canvas with both rays"
        );

        let handles_1p = compute_ruler_handles_doc(&spec, 512, 512, 1.0);
        assert!(handles_1p
            .iter()
            .any(|h| h.kind == RulerHandleKind::HorizonMove));

        let center_grab = RulerLayerSpec {
            kind: RulerLayerKind::Parallel,
            origin: [200.0, 200.0],
            ..RulerLayerSpec::default()
        };
        let moved = apply_ruler_handle_drag(
            &center_grab,
            RulerHandleKind::Origin,
            [208.0, 204.0],
            [218.0, 214.0],
            center_grab.origin,
            0.0,
            false,
        );
        assert!((moved.origin[0] - 210.0).abs() < 1e-3);
        assert!((moved.origin[1] - 210.0).abs() < 1e-3);
    }

    #[test]
    fn ellipse_radius_grab_offset_preserved_and_rotation_normalized() {
        let ellipse = RulerLayerSpec {
            kind: RulerLayerKind::Ellipse,
            origin: [300.0, 300.0],
            radii: [100.0, 60.0],
            angle_rad: 0.0,
            ..RulerLayerSpec::default()
        };
        // Grab 60 doc px beyond Rx (460, 300), move perpendicular & +5 in X -> radius must change by +5, not +65.
        let resized = apply_ruler_handle_drag(
            &ellipse,
            RulerHandleKind::RadiusX,
            [460.0, 300.0],
            [465.0, 380.0],
            ellipse.origin,
            0.0,
            false,
        );
        assert!((resized.radii[0] - 105.0).abs() < 1e-3);

        // Rotating into the lower-left quadrant must normalize angle into [-PI, PI].
        let start_pt = [300.0, 220.0];
        let start_ang = (start_pt[1] - ellipse.origin[1]).atan2(start_pt[0] - ellipse.origin[0]);
        let rotated = apply_ruler_handle_drag(
            &ellipse,
            RulerHandleKind::Rotate,
            start_pt,
            [220.0, 380.0],
            ellipse.origin,
            start_ang,
            false,
        );
        assert!(
            rotated.angle_rad >= -std::f32::consts::PI && rotated.angle_rad <= std::f32::consts::PI
        );

        // Off-center grab on Rotate with zero move preserves starting angle exactly.
        let off_pt = [308.0, 222.0];
        let off_ang = (off_pt[1] - ellipse.origin[1]).atan2(off_pt[0] - ellipse.origin[0]);
        let stationary = apply_ruler_handle_drag(
            &ellipse,
            RulerHandleKind::Rotate,
            off_pt,
            off_pt,
            ellipse.origin,
            off_ang,
            false,
        );
        assert!((stationary.angle_rad - ellipse.angle_rad).abs() < 1e-5);

        // Leveling a vertical 2P horizon rotates VPs about midpoint without collapsing them.
        let mut vertical_2p = RulerLayerSpec {
            kind: RulerLayerKind::Perspective2P,
            vp_a: [400.0, 100.0],
            vp_b: [400.0, 500.0],
            angle_rad: std::f32::consts::FRAC_PI_2,
            ..RulerLayerSpec::default()
        };
        level_ruler_horizon(&mut vertical_2p);
        assert!(vertical_2p.angle_rad.abs() < 1e-6);
        assert!((vertical_2p.vp_a[1] - 300.0).abs() < 1e-3);
        assert!((vertical_2p.vp_b[1] - 300.0).abs() < 1e-3);
        assert!((vertical_2p.vp_b[0] - vertical_2p.vp_a[0]).abs() >= 399.0);
    }
}
