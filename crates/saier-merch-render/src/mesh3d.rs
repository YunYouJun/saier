//! Procedural 3D mesh builders & perspective auto-framing ported from
//! `packages/print-web/src/printMockup3d.ts`.
//!
//! Produces watertight meshes with exact analytic normals for:
//! - Circular & heart tinplate badges (domed cap, rolled rim, recessed back, 3D safety pin)
//! - Book cover spreads (hinge crease grooves, curved spine, exposed returns, inset paper block)
//! - Acrylic standees & keychains (registered sandwich artwork, chamfered PMMA die-cut slab,
//!   optional clear oval standee base with slot, cylindrical punch wall)
//! - Flat card/paper/rounded-rect badges (extruded trim outline with physical thickness)

use std::f64::consts::{PI, TAU};

use bytemuck::{Pod, Zeroable};
use saier_merch_core::die_cut::{
    polygon_has_self_intersection, triangulate_simple_polygon_2d, DieCutContourResult,
    STANDEE_SOCKET_FLOOR_Y, STANDEE_SOCKET_HALF_W, STANDEE_SOCKET_TOP_Y, STANDEE_TAB_MAX_CENTER_X,
};
use saier_merch_core::template::{
    build_print_template_geometry, print_template_total_height_mm, print_template_total_width_mm,
    PrintTemplateCategory, PrintTemplateShape, PrintTemplateSpec,
};

use crate::state::MerchStageParams;

const SLAB_H: f64 = 0.044;

type Vec3 = [f64; 3];
type Pair = [f64; 2];

/// Interleaved 36-byte vertex matching Web's `stride = 9`.
#[repr(C)]
#[derive(Copy, Clone, Debug, Pod, Zeroable)]
pub struct Vertex3D {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub mat_id: f32,
}

/// Complete built 3D mesh plus pass boundaries & framing metadata.
#[derive(Clone, Debug)]
pub struct Mesh3DData {
    pub vertices: Vec<Vertex3D>,
    pub indices: Vec<u32>,
    /// Compact sampled hull points (`<= ~262`) for fast O(1) per-frame perspective auto-framing.
    pub bounds_points: Vec<[f32; 3]>,
    /// Start index of the clear oval base triangles (`mat 6`). `None` for opaque meshes.
    pub glass_start: Option<u32>,
    /// Start index of the die-cut acrylic slab triangles (`mat 4`).
    pub slab_glass_start: Option<u32>,
    /// First vertex belonging to glass geometry (used for silhouette framing).
    pub glass_vertex_start: usize,
    pub is_stand: bool,
    pub punch_y: f32,
    pub punch_radius: f32,
    pub is_badge_ring: bool,
    pub is_book_or_sheet: bool,
    pub is_heart: bool,
    pub page_width: f32,
    pub page_height: f32,
    pub spine_mm: f32,
}

/// Compact geometric signature of an extracted die-cut contour loop.
pub type ContourSignature = (usize, [i64; 2], [i64; 2], [i64; 2], i64);

/// Comparable cache key so GPU vertex/index buffers are only rebuilt when geometry changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mesh3DKey {
    pub template_id: String,
    pub category: u8,
    pub shape: u8,
    pub trim_w_q: i64,
    pub trim_h_q: i64,
    pub bleed_q: i64,
    pub corner_q: i64,
    pub spine_q: i64,
    pub thickness_q: i64,
    pub punch_key: Option<(i64, i64)>,
    pub has_slot: bool,
    pub die_cut_enabled: bool,
    pub contour_sig: Option<ContourSignature>,
}

fn q100(v: f64) -> i64 {
    (v * 100.0).round() as i64
}

fn q1000(v: f64) -> i64 {
    (v * 1000.0).round() as i64
}

impl Mesh3DKey {
    #[must_use]
    pub fn from_params(params: &MerchStageParams) -> Self {
        let s = &params.spec;
        let category = match s.category {
            PrintTemplateCategory::Badge => 0,
            PrintTemplateCategory::Book => 1,
            PrintTemplateCategory::Acrylic => 2,
            PrintTemplateCategory::Paper => 3,
        };
        let shape = match s.shape {
            PrintTemplateShape::Rect => 0,
            PrintTemplateShape::RoundedRect => 1,
            PrintTemplateShape::Circle => 2,
            PrintTemplateShape::Heart => 3,
        };
        let contour_sig = if params.die_cut_enabled {
            params.contour.as_ref().and_then(|c| {
                let n = c.points_norm.len();
                if n < 3 {
                    return None;
                }
                let p0 = c.points_norm[0];
                let pm = c.points_norm[n / 2];
                let pl = c.points_norm[n - 1];
                Some((
                    n,
                    [q1000(p0[0]), q1000(p0[1])],
                    [q1000(pm[0]), q1000(pm[1])],
                    [q1000(pl[0]), q1000(pl[1])],
                    q1000(c.tab_center_x_norm),
                ))
            })
        } else {
            None
        };
        Self {
            template_id: s.id.clone(),
            category,
            shape,
            trim_w_q: q100(s.trim_width_mm),
            trim_h_q: q100(s.trim_height_mm),
            bleed_q: q100(s.bleed_mm),
            corner_q: q100(s.corner_radius_mm),
            spine_q: q100(s.spine_width_mm.unwrap_or(0.0)),
            thickness_q: q100(params.thickness_mm),
            punch_key: s
                .punch_hole_mm
                .map(|p| (q100(p.offset_top_mm), q100(p.diameter_mm))),
            has_slot: s.standee_slot_mm.is_some(),
            die_cut_enabled: params.die_cut_enabled,
            contour_sig,
        }
    }

    /// Compare against `params` without allocating a `String` for `template_id`.
    #[must_use]
    pub fn matches(&self, params: &MerchStageParams) -> bool {
        let s = &params.spec;
        let category = match s.category {
            PrintTemplateCategory::Badge => 0,
            PrintTemplateCategory::Book => 1,
            PrintTemplateCategory::Acrylic => 2,
            PrintTemplateCategory::Paper => 3,
        };
        let shape = match s.shape {
            PrintTemplateShape::Rect => 0,
            PrintTemplateShape::RoundedRect => 1,
            PrintTemplateShape::Circle => 2,
            PrintTemplateShape::Heart => 3,
        };
        let contour_sig = if params.die_cut_enabled {
            params.contour.as_ref().and_then(|c| {
                let n = c.points_norm.len();
                if n < 3 {
                    return None;
                }
                let p0 = c.points_norm[0];
                let pm = c.points_norm[n / 2];
                let pl = c.points_norm[n - 1];
                Some((
                    n,
                    [q1000(p0[0]), q1000(p0[1])],
                    [q1000(pm[0]), q1000(pm[1])],
                    [q1000(pl[0]), q1000(pl[1])],
                    q1000(c.tab_center_x_norm),
                ))
            })
        } else {
            None
        };
        self.template_id == s.id
            && self.category == category
            && self.shape == shape
            && self.trim_w_q == q100(s.trim_width_mm)
            && self.trim_h_q == q100(s.trim_height_mm)
            && self.bleed_q == q100(s.bleed_mm)
            && self.corner_q == q100(s.corner_radius_mm)
            && self.spine_q == q100(s.spine_width_mm.unwrap_or(0.0))
            && self.thickness_q == q100(params.thickness_mm)
            && self.punch_key
                == s.punch_hole_mm
                    .map(|p| (q100(p.offset_top_mm), q100(p.diameter_mm)))
            && self.has_slot == s.standee_slot_mm.is_some()
            && self.die_cut_enabled == params.die_cut_enabled
            && self.contour_sig == contour_sig
    }
}

#[inline]
fn cross(a: Vec3, b: Vec3) -> Vec3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

#[inline]
fn diff(a: Vec3, b: Vec3) -> Vec3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

#[inline]
fn unit(v: Vec3) -> Vec3 {
    let l = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    if l > 1e-12 {
        [v[0] / l, v[1] / l, v[2] / l]
    } else {
        [0.0, 0.0, 1.0]
    }
}

/// Finite tangent at both heart cusps keeps the rolled tinplate lip smooth.
fn contour_xy(t: f64, romantic: bool) -> Pair {
    let s = -t.sin();
    if romantic {
        [
            s * (0.27 + 0.73 * s * s),
            (13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos()
                + 2.5)
                / 16.0,
        ]
    } else {
        [s, t.cos()]
    }
}

struct MeshBuilder {
    vertices: Vec<Vertex3D>,
    indices: Vec<u32>,
    glass_start: Option<u32>,
    slab_glass_start: Option<u32>,
    glass_vertex_start: usize,
}

impl MeshBuilder {
    fn new() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            glass_start: None,
            slab_glass_start: None,
            glass_vertex_start: 0,
        }
    }

    fn push_vert(&mut self, pos: Vec3, normal: Vec3, uv: Pair, mat: f64) -> u32 {
        let idx = self.vertices.len() as u32;
        self.vertices.push(Vertex3D {
            pos: [pos[0] as f32, pos[1] as f32, pos[2] as f32],
            normal: [normal[0] as f32, normal[1] as f32, normal[2] as f32],
            uv: [uv[0] as f32, uv[1] as f32],
            mat_id: mat as f32,
        });
        idx
    }

    fn scale_from(&mut self, start: usize, sx: f64, sy: f64, sz: f64) {
        let sx = sx as f32;
        let sy = sy as f32;
        let sz = sz as f32;
        for v in &mut self.vertices[start..] {
            v.pos[0] *= sx;
            v.pos[1] *= sy;
            v.pos[2] *= sz;
            v.normal[0] /= sx;
            v.normal[1] /= sy;
            v.normal[2] /= sz;
            let len =
                (v.normal[0] * v.normal[0] + v.normal[1] * v.normal[1] + v.normal[2] * v.normal[2])
                    .sqrt();
            if len > 1e-8 {
                v.normal[0] /= len;
                v.normal[1] /= len;
                v.normal[2] /= len;
            }
        }
    }

    fn same_position(&self, a: usize, b: usize) -> bool {
        let pa = self.vertices[a].pos;
        let pb = self.vertices[b].pos;
        pa[0] == pb[0] && pa[1] == pb[1] && pa[2] == pb[2]
    }

    fn grid<P, U, N>(
        &mut self,
        mat: f64,
        cols: usize,
        rows: usize,
        point: P,
        uv_fn: U,
        normal_fn: Option<N>,
    ) where
        P: Fn(f64, f64) -> Vec3,
        U: Fn(Vec3, f64, f64) -> Pair,
        N: Fn(f64, f64) -> Vec3,
    {
        let start = self.vertices.len();
        let h = 0.00001;
        for j in 0..=rows {
            for i in 0..=cols {
                let u = i as f64 / cols as f64;
                let v = j as f64 / rows as f64;
                let p = point(u, v);
                let n = if let Some(ref nf) = normal_fn {
                    nf(u, v)
                } else {
                    cross(
                        diff(point(u + h, v), point(u - h, v)),
                        diff(point(u, v + h), point(u, v - h)),
                    )
                };
                let un = unit(n);
                let uv = uv_fn(p, u, v);
                self.push_vert(p, un, uv, mat);
                if i > 0 && j > 0 {
                    let k = start + j * (cols + 1) + i;
                    // At a pole the entire row collapses, just as a column
                    // can collapse at a closed profile's axis.
                    if !self.same_position(k - cols - 1, k)
                        && !self.same_position(k - cols - 2, k - cols - 1)
                    {
                        self.indices.push((k - cols - 2) as u32);
                        self.indices.push((k - cols - 1) as u32);
                        self.indices.push(k as u32);
                    }
                    if !self.same_position(k - cols - 2, k - 1) && !self.same_position(k - 1, k) {
                        self.indices.push((k - cols - 2) as u32);
                        self.indices.push(k as u32);
                        self.indices.push((k - 1) as u32);
                    }
                }
            }
        }
    }

    fn grid_default_uv<P>(&mut self, mat: f64, cols: usize, rows: usize, point: P)
    where
        P: Fn(f64, f64) -> Vec3,
    {
        let dummy: Option<fn(f64, f64) -> Vec3> = None;
        self.grid(
            mat,
            cols,
            rows,
            point,
            |p, _u, _v| [0.5 + p[0] / 2.0, 0.5 + p[1] / 2.0],
            dummy,
        );
    }

    fn wire<P>(&mut self, path: P, r: f64, steps: usize, axis: Vec3)
    where
        P: Fn(f64) -> Vec3,
    {
        self.grid_default_uv(2.0, 16, steps, |u, t| {
            let p = path(t);
            let d = unit(diff(path(t + 0.0001), path(t - 0.0001)));
            let a = unit(cross(d, axis));
            let b = cross(d, a);
            let c = (TAU * u).cos();
            let s = (TAU * u).sin();
            [
                p[0] + r * (a[0] * c + b[0] * s),
                p[1] + r * (a[1] * c + b[1] * s),
                p[2] + r * (a[2] * c + b[2] * s),
            ]
        });
    }

    fn badge(&mut self, romantic: bool) {
        let radius = 3.48f64;
        let cap = |u: f64, v: f64| -> Vec3 {
            let [x, y] = contour_xy(TAU * v, romantic);
            let r = u * 0.965;
            let len2 = x * x + y * y;
            let radial2 = r * r * (len2 + (1.0 - len2) * u.powi(4));
            [
                r * x,
                r * y,
                (radius * radius - radial2).max(0.0).sqrt() - 3.31,
            ]
        };

        self.grid(
            0.0,
            20,
            128,
            cap,
            |p, _u, _v| [0.5 + p[0] / 2.0, 0.5 + p[1] / 2.0],
            Some(|u: f64, v: f64| -> Vec3 {
                if u == 0.0 {
                    return [0.0, 0.0, 1.0];
                }
                let h = 0.00001;
                cross(
                    diff(cap(u + h, v), cap(u - h, v)),
                    diff(cap(u, v + h), cap(u, v - h)),
                )
            }),
        );

        let edge_z = cap(1.0, 0.0)[2];
        let profile: [Pair; 19] = [
            [0.965, edge_z],
            [0.982, 0.026],
            [0.995, 0.012],
            [1.0, -0.012],
            [1.0, -0.063],
            [0.99, -0.087],
            [0.966, -0.1],
            [0.94, -0.096],
            [0.922, -0.077],
            [0.916, -0.048],
            [0.9, -0.039],
            [0.883, -0.057],
            [0.86, -0.061],
            [0.84, -0.046],
            [0.82, -0.034],
            [0.7, -0.026],
            [0.45, -0.016],
            [0.2, -0.011],
            [0.0, -0.01],
        ];

        for i in 1..profile.len() {
            let [r, z] = profile[i - 1];
            let [s, w] = profile[i];
            self.grid(
                1.0,
                1,
                128,
                |u, v| {
                    let [x, y] = contour_xy(TAU * v, romantic);
                    let q = r + (s - r) * u;
                    [q * x, q * y, z + (w - z) * u]
                },
                |p, _u, _v| [0.5 + p[0] / 2.0, 0.5 + p[1] / 2.0],
                Some(|u: f64, v: f64| -> Vec3 {
                    if s == 0.0 && u > 0.0 {
                        return [0.0, 0.0, -1.0];
                    }
                    let k = (i - 1) + (u.round() as usize);
                    let [ra, za] = profile[k.saturating_sub(1)];
                    let [rb, zb] = profile[(k + 1).min(profile.len() - 1)];
                    let [x, y] = contour_xy(TAU * v, romantic);
                    let [a, b] = contour_xy(TAU * (v + 0.00001), romantic);
                    let n = unit(cross(
                        [(rb - ra) * x, (rb - ra) * y, zb - za],
                        [a - x, b - y, 0.0],
                    ));
                    if romantic && k >= 14 {
                        let q = profile[k][0];
                        let mix_t = ((0.82 - q) * 9.0).clamp(0.0, 1.0);
                        return [
                            n[0] * (1.0 - mix_t) + 0.065 * q * x * mix_t,
                            n[1] * (1.0 - mix_t) + 0.065 * q * y * mix_t,
                            n[2] * (1.0 - mix_t) - mix_t,
                        ];
                    }
                    n
                }),
            );
        }

        // 3D stainless-steel safety pin wire, spring coil, catch hook, and base lugs.
        let axis = [0.0, 1.0, 0.0];
        self.wire(
            |t| [-0.56 + 1.18 * t, 0.085, -0.163 + 0.04 * t * t],
            0.017,
            28,
            axis,
        );
        self.wire(
            |t| {
                [
                    -0.56 - 0.067 * (5.0 * PI * t).sin(),
                    0.085 - 0.115 * t,
                    -0.096 - 0.067 * (5.0 * PI * t).cos(),
                ]
            },
            0.016,
            96,
            axis,
        );
        self.wire(
            |t| [-0.56 + 1.09 * t, -0.03, -0.037 - 0.026 * (PI * t).sin()],
            0.018,
            24,
            axis,
        );
        self.wire(
            |t| {
                [
                    0.54 + 0.057 * (t * PI).cos(),
                    0.085,
                    -0.112 - 0.086 * (t * PI).sin(),
                ]
            },
            0.026,
            32,
            axis,
        );
        for x in [-0.54f64, 0.54] {
            self.wire(|t| [x, 0.026, -0.008 - 0.066 * t], 0.092, 2, axis);
            self.grid(
                2.0,
                1,
                48,
                |u, v| {
                    [
                        x + 0.092 * u * (TAU * v).cos(),
                        0.026 - 0.092 * u * (TAU * v).sin(),
                        -0.074,
                    ]
                },
                |p, _u, _v| [0.5 + p[0] / 2.0, 0.5 + p[1] / 2.0],
                Some(|_u: f64, _v: f64| [0.0, 0.0, -1.0]),
            );
        }
        for x in [0.483f64, 0.597] {
            self.wire(|t| [x, 0.085, -0.024 - 0.088 * t], 0.026, 2, axis);
        }
    }

    fn cover(&mut self, mm: f64, page_width: f64, page_height: f64) {
        let w = page_width / page_height;
        let d = mm / page_height;
        let back_end = page_width / (2.0 * page_width + mm);
        let dummy_n: Option<fn(f64, f64) -> Vec3> = None;

        for side in [-1.0f64, 1.0] {
            self.grid(
                0.0,
                160,
                1,
                |u, v| {
                    let t = if side > 0.0 { u } else { 1.0 - u };
                    let groove = (0.0025f64.min(d * 0.05)) * (-((t - 0.038) / 0.012).powi(2)).exp();
                    [w * (2.0 * t - 1.0), 2.0 * v - 1.0, side * (d - groove)]
                },
                |_p, u, v| {
                    [
                        back_end * u + if side > 0.0 { 1.0 - back_end } else { 0.0 },
                        v,
                    ]
                },
                dummy_n,
            );
            self.grid_default_uv(3.0, 1, 1, |u, v| {
                [
                    side * (2.0 * u - 1.0) * (w - 0.008),
                    side * 0.994,
                    d * 0.94 * (1.0 - 2.0 * v),
                ]
            });
            for end in [-1.0f64, 1.0] {
                self.grid(
                    0.0,
                    1,
                    1,
                    |u, v| {
                        [
                            end * w * (2.0 * u - 1.0),
                            end,
                            side * d + d * 0.08 * (0.5 - v),
                        ]
                    },
                    |_p, u, _v| {
                        [
                            if side > 0.0 {
                                1.0 - back_end + back_end * u
                            } else {
                                back_end * (1.0 - u)
                            },
                            if end > 0.0 { 1.0 } else { 0.0 },
                        ]
                    },
                    dummy_n,
                );
            }
            self.grid(
                0.0,
                1,
                1,
                |u, v| [w, 2.0 * v - 1.0, side * d + d * 0.08 * (0.5 - u)],
                |_p, _u, _v| [if side > 0.0 { 1.0 } else { 0.0 }, 0.0],
                dummy_n,
            );
        }

        self.grid(
            0.0,
            40,
            1,
            |u, v| {
                [
                    -w - d * 0.58 * (PI * u).sin(),
                    2.0 * v - 1.0,
                    -d * (PI * u).cos(),
                ]
            },
            |_p, u, v| [back_end + u * (1.0 - 2.0 * back_end), v],
            dummy_n,
        );
        self.grid_default_uv(3.0, 1, 1, |u, v| {
            [
                w - 0.008,
                2.0 * v * 0.994 - 0.994,
                d * 0.94 * (1.0 - 2.0 * u),
            ]
        });
    }

    fn sheet(&mut self, template: &PrintTemplateSpec, thickness_mm: f64) {
        let width = template.trim_width_mm;
        let height = template.trim_height_mm;
        let longest = width.max(height).max(1.0);
        let default_half = if template.category == PrintTemplateCategory::Badge {
            3.0 / longest
        } else {
            (thickness_mm / longest * 0.85).clamp(0.005, 0.08)
        };
        let half_depth = default_half.max(0.005);
        let mut trimmed = template.clone();
        trimmed.bleed_mm = 0.0;
        let mut rim_pts =
            build_print_template_geometry(&trimmed, [width.round() as u32, height.round() as u32])
                .trim_mask_loop_doc;
        rim_pts.reverse();
        let rim: Vec<Pair> = rim_pts
            .into_iter()
            .map(|[x, y]| [(2.0 * x - width) / longest, (height - 2.0 * y) / longest])
            .collect();
        if rim.len() < 3 {
            return;
        }
        let edge_mat = if template.category == PrintTemplateCategory::Badge {
            1.0
        } else if template.id == "paper_clear_card" {
            4.0
        } else {
            3.0
        };
        let back_mat = if template.category == PrintTemplateCategory::Badge {
            1.0
        } else if template.id == "paper_clear_card" {
            0.0
        } else {
            3.0
        };

        for side in [1.0f64, -1.0] {
            let mat = if side > 0.0 { 0.0 } else { back_mat };
            self.grid(
                mat,
                1,
                rim.len(),
                |u, v| {
                    let frac = if side > 0.0 { v } else { 1.0 - v };
                    let idx = (frac * rim.len() as f64).round() as usize % rim.len();
                    let [x, y] = rim[idx];
                    [u * x, u * y, side * half_depth]
                },
                |p, _u, _v| {
                    [
                        0.5 + p[0] * longest / (2.0 * width),
                        0.5 + p[1] * longest / (2.0 * height),
                    ]
                },
                Some(|_u: f64, _v: f64| [0.0, 0.0, side]),
            );
        }

        for i in 0..rim.len() {
            let [x, y] = rim[i];
            let [tx, ty] = rim[(i + 1) % rim.len()];
            self.grid_default_uv(edge_mat, 1, 1, |u, v| {
                [
                    x + (tx - x) * u,
                    y + (ty - y) * u,
                    (2.0 * v - 1.0) * half_depth,
                ]
            });
        }
    }

    fn acrylic(&mut self, die_cut: Option<(&[Pair], f64)>, with_base: bool) {
        // Registered artwork sandwich: front (mat 0) + mirrored back (mat 5)
        self.grid(
            0.0,
            1,
            1,
            |u, v| {
                [
                    0.56 * (2.0 * u - 1.0),
                    0.85 * (2.0 * v - 1.0) + 0.055,
                    0.005,
                ]
            },
            |_p, u, v| [u, v],
            Some(|_u: f64, _v: f64| [0.0, 0.0, 1.0]),
        );
        self.grid(
            5.0,
            1,
            1,
            |u, v| {
                [
                    0.56 * (1.0 - 2.0 * u),
                    0.85 * (2.0 * v - 1.0) + 0.055,
                    -0.005,
                ]
            },
            |_p, u, v| [1.0 - u, v],
            Some(|_u: f64, _v: f64| [0.0, 0.0, -1.0]),
        );

        self.glass_start = Some(self.indices.len() as u32);
        self.glass_vertex_start = self.vertices.len();
        if with_base {
            let tab_x = die_cut
                .map_or(0.0, |(_, tx)| tx)
                .clamp(-STANDEE_TAB_MAX_CENTER_X, STANDEE_TAB_MAX_CENTER_X);
            self.acrylic_base(tab_x);
        }
        self.slab_glass_start = Some(self.indices.len() as u32);
        self.acrylic_slab(die_cut.map(|(pts, _)| pts));
    }

    fn acrylic_base(&mut self, tab_x: f64) {
        let slot_half_d = 0.050;
        let slot = |v: f64| -> Pair {
            let x = (TAU * v).cos();
            let z = -(TAU * v).sin();
            let scale = 1.0 / x.abs().max(z.abs());
            [
                tab_x + STANDEE_SOCKET_HALF_W * x * scale,
                slot_half_d * z * scale,
            ]
        };

        let base_h = 0.056;
        let socket_floor = STANDEE_SOCKET_FLOOR_Y;
        let socket_height = STANDEE_SOCKET_TOP_Y - socket_floor + 0.018;
        let dummy_n: Option<fn(f64, f64) -> Vec3> = None;

        self.grid(
            6.0,
            1,
            128,
            |u, v| {
                let [x, z] = slot(v);
                [x, socket_floor + u * socket_height, z]
            },
            |_p, _u, _v| [0.95, 0.5],
            dummy_n,
        );
        self.grid(
            6.0,
            1,
            1,
            |u, v| {
                [
                    tab_x + (u - 0.5) * STANDEE_SOCKET_HALF_W * 2.0,
                    socket_floor,
                    (0.5 - v) * slot_half_d * 2.0,
                ]
            },
            |_p, _u, _v| [0.95, 0.5],
            Some(|_u: f64, _v: f64| [0.0, 1.0, 0.0]),
        );

        let base_profile: [[f64; 4]; 6] = [
            [0.0, base_h, 0.0, 0.5],
            [0.972, base_h, 0.42, 0.0],
            [1.0, base_h - 0.013, 0.84, 0.18],
            [1.0, 0.013 - base_h, 1.0, 0.82],
            [0.972, -base_h, 0.42, 1.0],
            [0.0, -base_h, 0.0, 0.5],
        ];
        for i in 1..base_profile.len() {
            let [a, b, edge_a, depth_a] = base_profile[i - 1];
            let [c, d, edge_b, depth_b] = base_profile[i];
            let is_wall = i == 3;
            let wall_cut = if is_wall { 1.0 } else { edge_a };
            let use_flat_n = a * c == 0.0;
            let flat_sign = if b >= 0.0 { 1.0 } else { -1.0 };

            if use_flat_n {
                self.grid(
                    6.0,
                    1,
                    128,
                    |u, v| {
                        let r = a + (c - a) * u;
                        let z = b + (d - b) * u;
                        if i == 1 {
                            let [sx, sz] = slot(v);
                            [
                                sx * (1.0 - u) + 0.68 * r * (TAU * v).cos(),
                                z - 0.94,
                                sz * (1.0 - u) - 0.39 * r * (TAU * v).sin(),
                            ]
                        } else {
                            [
                                0.68 * r * (TAU * v).cos(),
                                z - 0.94,
                                -0.39 * r * (TAU * v).sin(),
                            ]
                        }
                    },
                    |_p, u, _v| {
                        [
                            if is_wall {
                                wall_cut
                            } else {
                                edge_a + (edge_b - edge_a) * u
                            },
                            if is_wall {
                                u
                            } else {
                                depth_a + (depth_b - depth_a) * u
                            },
                        ]
                    },
                    Some(|_u: f64, _v: f64| [0.0, flat_sign, 0.0]),
                );
            } else {
                self.grid(
                    6.0,
                    1,
                    128,
                    |u, v| {
                        let r = a + (c - a) * u;
                        let z = b + (d - b) * u;
                        [
                            0.68 * r * (TAU * v).cos(),
                            z - 0.94,
                            -0.39 * r * (TAU * v).sin(),
                        ]
                    },
                    |_p, u, _v| {
                        [
                            if is_wall {
                                wall_cut
                            } else {
                                edge_a + (edge_b - edge_a) * u
                            },
                            if is_wall {
                                u
                            } else {
                                depth_a + (depth_b - depth_a) * u
                            },
                        ]
                    },
                    dummy_n,
                );
            }
        }
    }

    /// Revolve a (height, radius) profile about +Y. Negative Z keeps the
    /// winding outward in the back-face-culled art pass.
    fn chrome_lathe(&mut self, x: f64, y: f64, profile: &[Pair], segments: usize) {
        for pair in profile.windows(2) {
            let [[h0, r0], [h1, r1]] = [pair[0], pair[1]];
            self.grid_default_uv(2.0, segments, 1, |u, v| {
                let (sin, cos) = (TAU * u).sin_cos();
                let r = r0 + (r1 - r0) * v;
                [x + r * cos, y + h0 + (h1 - h0) * v, -r * sin]
            });
        }
    }

    fn chrome_bead(&mut self, x: f64, y: f64) {
        let sphere = |u: f64, v: f64| {
            let (sin, cos) = (TAU * u).sin_cos();
            let (h, radial) = (PI * (v - 0.5)).sin_cos();
            let r = if v == 0.0 || v == 1.0 { 0.0 } else { radial };
            [r * cos, h, -r * sin]
        };
        self.grid(
            2.0,
            8,
            4,
            |u, v| {
                let [dx, dy, dz] = sphere(u, v);
                [x + dx * 0.032, y + dy * 0.032, dz * 0.032]
            },
            |_, u, v| [u, v],
            Some(sphere),
        );
    }

    fn keychain_hardware(&mut self, punch_y: f64, bore: f64, top: f64) {
        // One turn plus a short split overlap above the slab. The low point
        // passes through the bore along Z, with clearance for the 0.044 faces.
        let radius = ((top - punch_y) * 0.5 + 0.036).max(0.104);
        let wire = (bore * 0.35).min(0.015);
        let (sx, sz) = (-0.21_f64).sin_cos();
        self.grid_default_uv(2.0, 6, 32, |u, v| {
            let (sin, cos) = ((v - 0.5) * TAU * 1.12).sin_cos();
            let (across, radial) = (TAU * u).sin_cos();
            let r = radius + wire * radial;
            let split = wire * (across + 2.35 * (v - 0.5));
            [
                sx * r * sin + sz * split,
                punch_y + radius - r * cos,
                sz * r * sin - sx * split,
            ]
        });

        let joint = punch_y + 2.0 * radius;
        self.chrome_lathe(
            0.0,
            joint,
            &[
                [0.0, 0.0],
                [0.0, 0.027],
                [0.012, 0.040],
                [0.026, 0.040],
                [0.030, 0.036],
                [0.034, 0.040],
                [0.106, 0.040],
                [0.118, 0.029],
                [0.118, 0.0],
            ],
            10,
        );

        // Two fine stems run through the balls. Bend the last links around
        // a semicircle, keeping the bead spacing close to the straight runs.
        let start = joint + 0.125;
        let end = start + 9.0 * 0.075;
        let spread = 0.047;
        for side in [-1.0, 1.0] {
            self.chrome_lathe(
                side * spread,
                start,
                &[[-0.018, 0.007], [end - start, 0.007]],
                5,
            );
            for i in 0..10 {
                self.chrome_bead(side * spread, start + f64::from(i) * 0.075);
            }
        }
        self.chrome_bead(0.0, end + spread);
        self.grid_default_uv(2.0, 5, 8, |u, v| {
            let r = spread + 0.005 * (TAU * u).cos();
            [
                r * (PI * v).cos(),
                end + r * (PI * v).sin(),
                -0.005 * (TAU * u).sin(),
            ]
        });
    }

    fn punch_wall(&mut self, center_y: f64, radius: f64) {
        let dummy_n: Option<fn(f64, f64) -> Vec3> = None;
        self.grid(
            4.0,
            64,
            1,
            |u, v| {
                [
                    radius * (TAU * u).cos(),
                    center_y + radius * (TAU * u).sin(),
                    SLAB_H * (1.0 - 2.0 * v),
                ]
            },
            |_p, _u, v| [1.0, v],
            dummy_n,
        );
    }

    fn acrylic_slab(&mut self, contour: Option<&[Pair]>) {
        let mut outer: Vec<Pair> = match contour {
            Some(pts) if pts.len() >= 6 => pts
                .iter()
                .map(|&[u, v]| [0.56 * (2.0 * u - 1.0), 0.85 * (1.0 - 2.0 * v) + 0.055])
                .collect(),
            _ => {
                let count = 128usize;
                (0..count)
                    .map(|i| {
                        let a = i as f64 / count as f64 * TAU;
                        [
                            0.608 * a.cos() * (1.0 + 0.78 * a.sin().powi(2)).sqrt(),
                            (STANDEE_SOCKET_FLOOR_Y + 0.002).max(
                                0.932 * a.sin() * (1.0 + 0.94 * a.cos().powi(2)).sqrt() + 0.04,
                            ),
                        ]
                    })
                    .collect()
            }
        };

        let mut area2 = 0.0;
        for i in 0..outer.len() {
            let p = outer[i];
            let q = outer[(i + 1) % outer.len()];
            area2 += p[0] * q[1] - q[0] * p[1];
        }
        if area2 < 0.0 {
            outer.reverse();
        }

        let n = outer.len();
        let max_bevel_z = 0.011;
        let mut edge_normals = Vec::with_capacity(n);
        let mut edge_lengths = Vec::with_capacity(n);
        for i in 0..n {
            let p = outer[i];
            let q = outer[(i + 1) % n];
            let dx = q[0] - p[0];
            let dy = q[1] - p[1];
            let len = dx.hypot(dy).max(1e-9);
            edge_lengths.push(len);
            edge_normals.push([dy / len, -dx / len]);
        }

        let compute_safe_inset = |inset: f64| -> Vec<Pair> {
            let mut ring = Vec::with_capacity(n);
            for i in 0..n {
                let pi = outer[i];
                let n0 = edge_normals[(i + n - 1) % n];
                let n1 = edge_normals[i];
                let mut ax = n0[0] + n1[0];
                let mut ay = n0[1] + n1[1];
                let alen = ax.hypot(ay);
                if alen < 1e-5 {
                    ax = n1[0];
                    ay = n1[1];
                } else {
                    ax /= alen;
                    ay /= alen;
                }
                let dot = (ax * n1[0] + ay * n1[1]).max(0.45);
                let mut min_non_adj_dist = f64::INFINITY;
                for (j, pj) in outer.iter().enumerate() {
                    let diff_idx = i.abs_diff(j);
                    if diff_idx <= 2 || diff_idx >= n - 2 {
                        continue;
                    }
                    let d = (pj[0] - pi[0]).hypot(pj[1] - pi[1]);
                    if d < min_non_adj_dist {
                        min_non_adj_dist = d;
                    }
                }
                let adj_max = 0.30 * edge_lengths[(i + n - 1) % n].min(edge_lengths[i]);
                let local_max = adj_max.min(min_non_adj_dist * 0.30);
                let dist = (inset * 1.35).min(inset / dot).min(local_max);
                ring.push([pi[0] - ax * dist, pi[1] - ay * dist]);
            }
            ring
        };

        let mut inner = outer.clone();
        let mut tri_indices: Vec<usize> = Vec::new();
        let mut bevel_z = 0.0;

        for candidate in [0.014f64, 0.010, 0.006, 0.003, 0.0] {
            if candidate == 0.0 {
                let tris = triangulate_simple_polygon_2d(&outer);
                if !tris.is_empty() {
                    inner = outer.clone();
                    tri_indices = tris;
                    bevel_z = 0.0;
                }
                break;
            }
            let ring = compute_safe_inset(candidate);
            let mut reversed = false;
            for i in 0..n {
                let p0 = outer[i];
                let p1 = outer[(i + 1) % n];
                let q0 = ring[i];
                let q1 = ring[(i + 1) % n];
                if (p1[0] - p0[0]) * (q1[0] - q0[0]) + (p1[1] - p0[1]) * (q1[1] - q0[1]) <= 1e-10 {
                    reversed = true;
                    break;
                }
            }
            if reversed || polygon_has_self_intersection(&ring) {
                continue;
            }
            let tris = triangulate_simple_polygon_2d(&ring);
            if !tris.is_empty() {
                inner = ring;
                tri_indices = tris;
                bevel_z = max_bevel_z * (candidate / 0.012).min(1.0);
                break;
            }
        }

        if !tri_indices.is_empty() {
            let front_start = self.vertices.len() as u32;
            for p in &inner {
                self.push_vert([p[0], p[1], SLAB_H], [0.0, 0.0, 1.0], [0.0, 0.5], 4.0);
            }
            for tri in tri_indices.as_chunks::<3>().0 {
                self.indices.push(front_start + tri[0] as u32);
                self.indices.push(front_start + tri[1] as u32);
                self.indices.push(front_start + tri[2] as u32);
            }

            let back_start = self.vertices.len() as u32;
            for p in &inner {
                self.push_vert([p[0], p[1], -SLAB_H], [0.0, 0.0, -1.0], [0.0, 0.5], 4.0);
            }
            for tri in tri_indices.as_chunks::<3>().0 {
                self.indices.push(back_start + tri[0] as u32);
                self.indices.push(back_start + tri[2] as u32);
                self.indices.push(back_start + tri[1] as u32);
            }
        }

        let mut push_quad_strip = |ring_a: &[Pair],
                                   z_a: f64,
                                   ring_b: &[Pair],
                                   z_b: f64,
                                   cut_a: f64,
                                   cut_b: f64,
                                   depth_a: f64,
                                   depth_b: f64| {
            for i in 0..n {
                let j = (i + 1) % n;
                let pa = [ring_a[i][0], ring_a[i][1], z_a];
                let pb = [ring_b[i][0], ring_b[i][1], z_b];
                let pc = [ring_b[j][0], ring_b[j][1], z_b];
                let pd = [ring_a[j][0], ring_a[j][1], z_a];
                let face = cross(diff(pb, pa), diff(pc, pa));
                let flen = (face[0] * face[0] + face[1] * face[1] + face[2] * face[2]).sqrt();
                let nrm = if flen > 1e-10 {
                    [face[0] / flen, face[1] / flen, face[2] / flen]
                } else {
                    [edge_normals[i][0], edge_normals[i][1], 0.0]
                };
                let a = self.push_vert(pa, nrm, [cut_a, depth_a], 4.0);
                let b = self.push_vert(pb, nrm, [cut_b, depth_b], 4.0);
                let c = self.push_vert(pc, nrm, [cut_b, depth_b], 4.0);
                let d = self.push_vert(pd, nrm, [cut_a, depth_a], 4.0);
                self.indices.extend_from_slice(&[a, b, c, a, c, d]);
            }
        };

        if bevel_z > 1e-4 {
            push_quad_strip(
                &inner,
                SLAB_H,
                &outer,
                SLAB_H - bevel_z,
                0.42,
                0.84,
                0.0,
                0.18,
            );
            push_quad_strip(
                &outer,
                SLAB_H - bevel_z,
                &outer,
                -SLAB_H + bevel_z,
                1.0,
                1.0,
                0.0,
                1.0,
            );
            push_quad_strip(
                &outer,
                -SLAB_H + bevel_z,
                &inner,
                -SLAB_H,
                0.84,
                0.42,
                0.82,
                1.0,
            );
        } else {
            push_quad_strip(&outer, SLAB_H, &outer, -SLAB_H, 1.0, 1.0, 0.0, 1.0);
        }
    }
}

fn contour_sheet_to_trim(
    spec: &PrintTemplateSpec,
    contour: &DieCutContourResult,
) -> (Vec<Pair>, f64) {
    let total_w = print_template_total_width_mm(spec).max(1.0);
    let total_h = print_template_total_height_mm(spec).max(1.0);
    let bx = (spec.bleed_mm / total_w).clamp(0.0, 0.45);
    let by = (spec.bleed_mm / total_h).clamp(0.0, 0.45);
    let sx = (1.0 - 2.0 * bx).max(0.05);
    let sy = (1.0 - 2.0 * by).max(0.05);
    let pts: Vec<Pair> = contour
        .points_norm
        .iter()
        .map(|&[u, v]| {
            [
                ((u - bx) / sx).clamp(-0.08, 1.08),
                ((v - by) / sy).clamp(-0.08, 1.08),
            ]
        })
        .collect();
    let tab_u = ((contour.tab_center_x_norm - bx) / sx).clamp(0.0, 1.0);
    let tab_x = (tab_u - 0.5) * 1.12;
    (pts, tab_x)
}

/// Build the exact 3D mesh for the current template & die-cut contour.
#[must_use]
pub fn build_mockup_mesh(params: &MerchStageParams) -> Mesh3DData {
    let s = &params.spec;
    let mut b = MeshBuilder::new();

    let is_sheet = s.category == PrintTemplateCategory::Paper
        || (s.category == PrintTemplateCategory::Book && s.spine_width_mm.unwrap_or(0.0) <= 0.0)
        || (s.category == PrintTemplateCategory::Badge
            && s.shape == PrintTemplateShape::RoundedRect);
    let is_heart = s.shape == PrintTemplateShape::Heart || s.id.contains("heart");
    let is_stand = s.category == PrintTemplateCategory::Acrylic
        || s.id.contains("standee")
        || s.id.contains("acrylic");
    let is_book = !is_sheet
        && (s.category == PrintTemplateCategory::Book
            || s.spine_width_mm.unwrap_or(0.0) > 0.0
            || s.id.contains("book")
            || s.id.contains("cover"));

    let page_width = s.trim_width_mm.max(1.0);
    let page_height = s.trim_height_mm.max(1.0);
    let spine_mm = if is_book {
        s.spine_width_mm.unwrap_or(8.0).clamp(2.0, 20.0)
    } else {
        0.0
    };
    let longest = page_width.max(page_height).max(spine_mm).max(1.0);
    let punch = if is_stand { s.punch_hole_mm } else { None };
    let punch_y = punch.map_or(0.0, |h| {
        (0.905 * page_height - 1.7 * h.offset_top_mm) / longest
    });
    let punch_radius = punch.map_or(0.0, |h| 0.85 * h.diameter_mm / longest);

    let mut is_badge_ring = false;

    if is_sheet {
        b.sheet(s, params.thickness_mm);
    } else if is_book {
        b.cover(spine_mm, page_width, page_height);
        if longest > page_height {
            let k = page_height / longest;
            b.scale_from(0, k, k, k);
        }
    } else if is_stand {
        let with_base = punch.is_none();
        let die_cut_storage = if params.die_cut_enabled {
            params
                .contour
                .as_ref()
                .filter(|c| c.points_norm.len() >= 6)
                .map(|c| {
                    let (mut pts, tab_x) = contour_sheet_to_trim(s, c);
                    if with_base && c.has_tab {
                        // Ensure bottom plug tab extends cleanly into the base socket slot.
                        for p in &mut pts {
                            let y_model = 0.85 * (1.0 - 2.0 * p[1]) + 0.055;
                            if y_model < STANDEE_SOCKET_TOP_Y + 0.01 {
                                let clamped_y = STANDEE_SOCKET_FLOOR_Y + 0.002;
                                p[1] = (1.0 - (clamped_y - 0.055) / 0.85) * 0.5;
                            }
                        }
                    }
                    (pts, tab_x)
                })
        } else {
            None
        };
        let die_cut_ref = die_cut_storage
            .as_ref()
            .map(|(pts, tx)| (pts.as_slice(), *tx));
        // Hardware is round in final model space. Only rescale the subsequent slab.
        if punch.is_some() {
            b.keychain_hardware(punch_y, punch_radius, 0.972 * page_height / longest);
        }
        let acrylic_start = b.vertices.len();
        b.acrylic(die_cut_ref, with_base);
        b.scale_from(
            acrylic_start,
            1.7 * page_width / longest / 1.12,
            page_height / longest,
            1.0,
        );
        if punch.is_some() {
            b.punch_wall(punch_y, punch_radius);
        }
    } else {
        b.badge(is_heart);
        is_badge_ring = true;
    }

    let first_v = if is_stand && punch.is_none() && b.glass_vertex_start < b.vertices.len() {
        b.glass_vertex_start
    } else {
        0
    };
    let slice = &b.vertices[first_v..];
    let mut bounds_points = Vec::with_capacity(264);
    if !slice.is_empty() {
        let stride = (slice.len() / 256).max(1);
        for v in slice.iter().step_by(stride) {
            bounds_points.push(v.pos);
        }
        // Always include exact axis extremes so framing & floor shadows remain tight.
        let mut min_x = slice[0].pos;
        let mut max_x = slice[0].pos;
        let mut min_y = slice[0].pos;
        let mut max_y = slice[0].pos;
        let mut min_z = slice[0].pos;
        let mut max_z = slice[0].pos;
        for v in slice {
            let p = v.pos;
            if p[0] < min_x[0] {
                min_x = p;
            }
            if p[0] > max_x[0] {
                max_x = p;
            }
            if p[1] < min_y[1] {
                min_y = p;
            }
            if p[1] > max_y[1] {
                max_y = p;
            }
            if p[2] < min_z[2] {
                min_z = p;
            }
            if p[2] > max_z[2] {
                max_z = p;
            }
        }
        bounds_points.extend_from_slice(&[min_x, max_x, min_y, max_y, min_z, max_z]);
    }

    Mesh3DData {
        vertices: b.vertices,
        indices: b.indices,
        bounds_points,
        glass_start: b.glass_start,
        slab_glass_start: b.slab_glass_start,
        glass_vertex_start: b.glass_vertex_start,
        is_stand,
        punch_y: punch_y as f32,
        punch_radius: punch_radius as f32,
        is_badge_ring,
        is_book_or_sheet: is_book || is_sheet,
        is_heart,
        page_width: page_width as f32,
        page_height: page_height as f32,
        spine_mm: spine_mm as f32,
    }
}

/// Port Web's perspective silhouette auto-framing & floor contact shadow calculation.
/// Returns `(rotation_columns_vec4, frame_and_slope, shadow_params)`.
#[must_use]
pub fn compute_frame_and_shadow(
    mesh: &Mesh3DData,
    yaw: f32,
    pitch: f32,
    zoom: f32,
    aspect: f32,
) -> ([[f32; 4]; 3], [f32; 4], [f32; 4]) {
    let cy = yaw.cos();
    let sy = yaw.sin();
    let cp = pitch.cos();
    let sp = pitch.sin();

    // Column-major 3x3 rotation matrix matching Web's `uRotation`.
    let rot = [
        [cy, sp * sy, -cp * sy, 0.0],
        [0.0, cp, sp, 0.0],
        [sy, -sp * cy, cp * cy, 0.0],
    ];

    let mut bottom = f32::INFINITY;
    let mut top = f32::NEG_INFINITY;
    let mut width = 0.0f32;
    for &[px, py, pz] in &mesh.bounds_points {
        let z = cy * pz - sy * px;
        let w = (1.0 - (cp * z + sp * py) / 6.0).max(0.1);
        let y = (cp * py - sp * z) / w;
        let x = ((cy * px + sy * pz) / w).abs();
        let radial = px.hypot(pz) / w;
        bottom = bottom.min(y);
        top = top.max(y);
        width = width.max(x).max(radial);
    }

    if !bottom.is_finite() || !top.is_finite() || top <= bottom {
        bottom = -1.0;
        top = 1.0;
        width = 1.0;
    }

    let mut left = f32::INFINITY;
    let mut right = f32::NEG_INFINITY;
    for &[px, py, pz] in &mesh.bounds_points {
        let z = cy * pz - sy * px;
        let w = (1.0 - (cp * z + sp * py) / 6.0).max(0.1);
        if (cp * py - sp * z) / w > bottom + 0.115 {
            continue;
        }
        let x = (cy * px + sy * pz) / w;
        left = left.min(x);
        right = right.max(x);
    }
    if !left.is_finite() || !right.is_finite() {
        left = -0.5;
        right = 0.5;
    }

    let safe_aspect = aspect.max(0.2);
    let base_scale = 0.86f32
        .min(1.63 / (top - bottom).max(0.05))
        .min(0.88 * safe_aspect / width.max(0.05));
    let scale = base_scale * zoom.clamp(0.45, 2.5);
    let frame_z = 0.035 - scale * (top + bottom) * 0.5;

    let mut slope = 0.0f32;
    let mut center_y = bottom;
    let mut radius = (0.22f32).max((right - left) * 0.68);
    if mesh.is_book_or_sheet && cy.abs() > 0.25 && cp.abs() > 0.45 {
        let longest = mesh
            .page_width
            .max(mesh.page_height)
            .max(mesh.spine_mm)
            .max(1.0);
        let sp_sign = if sp + 0.00001 >= 0.0 { 1.0 } else { -1.0 };
        let cy_sign = if cy >= 0.0 { 1.0 } else { -1.0 };
        let cp_sign = if cp >= 0.0 { 1.0 } else { -1.0 };
        let edge = |x: f32| -> (f32, f32) {
            let z = mesh.spine_mm / longest * sp_sign * cy_sign;
            let depth = cy * z - sy * x;
            let y = -cp_sign * mesh.page_height / longest;
            let w = (1.0 - (cp * depth + sp * y) / 6.0).max(0.1);
            ((cy * x + sy * z) / w, (cp * y - sp * depth) / w)
        };
        let (x1, y1) = edge(-mesh.page_width / longest);
        let (x2, y2) = edge(mesh.page_width / longest);
        let dx = x2 - x1;
        if dx.abs() > 1e-4 {
            slope = (y2 - y1) / dx;
        }
        center_y = (y1 + y2) * 0.5;
        left = x1;
        right = x2;
        radius = dx.abs() * 0.52;
    }

    let frame_slope = [scale / safe_aspect, scale, frame_z, slope];
    let shadow = [
        (left + right) * 0.5,
        center_y,
        radius,
        0.056 + 0.04 * sp.abs(),
    ];

    (rot, frame_slope, shadow)
}

#[cfg(test)]
mod tests {
    use super::*;
    use saier_merch_core::template::find_builtin_template;

    #[test]
    fn keychain_chrome_is_framed_and_depth_tested_with_the_print() {
        let params = MerchStageParams::new(find_builtin_template("acrylic_keychain_6cm").unwrap());
        let mesh = build_mockup_mesh(&params);
        let split = mesh.glass_start.unwrap() as usize;
        let chrome = |i: &&u32| mesh.vertices[**i as usize].mat_id == 2.0;
        let triangles = mesh.indices[..split].iter().filter(chrome).count() / 3;
        eprintln!("Keychain hardware: {triangles} triangles");
        assert!(
            (1..1800).contains(&triangles),
            "{triangles} hardware triangles"
        );
        assert_eq!(mesh.indices[split..].iter().filter(chrome).count(), 0);
        let mut hardware = mesh.vertices.iter().filter(|v| v.mat_id == 2.0);
        let top = hardware
            .clone()
            .map(|v| v.pos[1])
            .fold(f32::NEG_INFINITY, f32::max);
        assert!(top > mesh.punch_y + 0.8 && mesh.bounds_points.iter().any(|p| p[1] == top));
        assert!(hardware.any(|v| {
            v.pos[2].abs() < SLAB_H as f32
                && v.pos[0].hypot(v.pos[1] - mesh.punch_y) < mesh.punch_radius
        }));
    }

    #[test]
    fn builds_valid_meshes_for_all_product_families() {
        for id in [
            "badge_58_circle",
            "badge_57x52_heart",
            "book_b5_cover_spread",
            "acrylic_standee_15cm",
            "acrylic_keychain_6cm",
            "paper_postcard",
        ] {
            let spec = find_builtin_template(id).unwrap();
            let params = MerchStageParams::new(spec);
            let mesh = build_mockup_mesh(&params);
            assert!(!mesh.vertices.is_empty(), "{id} had empty vertices");
            assert!(!mesh.indices.is_empty(), "{id} had empty indices");
            assert_eq!(mesh.indices.len() % 3, 0, "{id} indices not multiple of 3");
            let max_idx = *mesh.indices.iter().max().unwrap() as usize;
            assert!(max_idx < mesh.vertices.len(), "{id} index out of bounds");
            let (_, frame, shadow) = compute_frame_and_shadow(&mesh, -0.45, 0.18, 1.0, 1.25);
            assert!(frame[0].is_finite() && frame[1].is_finite() && shadow[2] > 0.0);
        }
    }
}
