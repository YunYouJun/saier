//! Native offscreen merchandise previews, matching core's printMockup3d.ts.
use bytemuck::{Pod, Zeroable};
use saier_scene::{PrintTemplateCategory, PrintTemplateShape, PrintTemplateSpec};
use serde::{Deserialize, Serialize};
use std::f64::consts::{PI, TAU};
use wgpu::util::DeviceExt;

/// Product geometry, independent of the document's print resolution.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintMockup3dPreset {
    #[default]
    RoundBadge,
    HeartBadge,
    BookCover,
    AcrylicStandee,
}

impl PrintMockup3dPreset {
    /// Accept both serialized preset names and built-in template IDs.
    pub fn from_wire(s: &str) -> Self {
        match s {
            "heart_badge" | "badge_57x52_heart" => Self::HeartBadge,
            "book_cover" | "book_b5_cover_spread" => Self::BookCover,
            "acrylic_standee" | "acrylic_standee_15cm" => Self::AcrylicStandee,
            _ => Self::RoundBadge,
        }
    }
    /// Stable snake-case name used by serde.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RoundBadge => "round_badge",
            Self::HeartBadge => "heart_badge",
            Self::BookCover => "book_cover",
            Self::AcrylicStandee => "acrylic_standee",
        }
    }
    /// Resolve custom templates with the same precedence as the web preview.
    pub fn from_print_template(spec: Option<&PrintTemplateSpec>) -> Self {
        let Some(t) = spec else {
            return Self::RoundBadge;
        };
        if t.shape == PrintTemplateShape::Heart || t.id.contains("heart") {
            Self::HeartBadge
        } else if t.category == PrintTemplateCategory::Acrylic
            || t.id.contains("standee")
            || t.id.contains("acrylic")
        {
            Self::AcrylicStandee
        } else if t.category == PrintTemplateCategory::Book
            || t.spine_width_mm.unwrap_or_default() > 0.
            || t.id.contains("book")
            || t.id.contains("cover")
        {
            Self::BookCover
        } else {
            Self::RoundBadge
        }
    }
    fn half_mm(self, mm: f32) -> u8 {
        if self == Self::BookCover {
            (mm * 2.).round().clamp(4., 40.) as u8
        } else {
            0
        }
    }
}

/// Discriminants are also WGSL finish IDs.
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PrintMockup3dFinish {
    #[default]
    Glossy,
    Foil,
    Glitter,
    Holo,
}
impl PrintMockup3dFinish {
    /// Unknown finishes fall back to glossy film.
    pub fn from_wire(s: &str) -> Self {
        match s {
            "foil" => Self::Foil,
            "glitter" => Self::Glitter,
            "holo" => Self::Holo,
            _ => Self::Glossy,
        }
    }
    /// Stable wire tag.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Glossy => "glossy",
            Self::Foil => "foil",
            Self::Glitter => "glitter",
            Self::Holo => "holo",
        }
    }
}

/// Acrylic sandwich printing craft matching core's `AcrylicPrintMode`.
#[repr(u32)]
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AcrylicPrintMode {
    #[default]
    DoubleSided = 0,
    WhiteBack = 1,
    Translucent = 2,
}

impl AcrylicPrintMode {
    /// Parse wire integer (`0` = double-sided, `1` = white-back, `2` = translucent).
    pub const fn from_code(code: u32) -> Self {
        match code {
            1 => Self::WhiteBack,
            2 => Self::Translucent,
            _ => Self::DoubleSided,
        }
    }
}

/// Shared mechanical dimensions keeping the standee plug tab and acrylic socket
/// aligned independently of decorative margin.
const STANDEE_SOCKET_TOP_Y: f64 = -0.866;
const STANDEE_SOCKET_FLOOR_Y: f64 = -0.905;
const STANDEE_PLUG_TARGET_BOTTOM_Y: f64 = -0.903;
const STANDEE_SOCKET_HALF_W: f64 = 0.27;
const STANDEE_PLUG_HALF_W: f64 = 0.245;
const STANDEE_TAB_MAX_CENTER_X: f64 = 0.18;

const ART_HALF_W: f64 = 0.56;
const ART_HALF_H: f64 = 0.85;
const ART_CENTER_Y: f64 = 0.055;
const STANDEE_TAB_MIN_NORM_X: f64 = 0.5 - STANDEE_TAB_MAX_CENTER_X / (ART_HALF_W * 2.);
const STANDEE_TAB_MAX_NORM_X: f64 = 0.5 + STANDEE_TAB_MAX_CENTER_X / (ART_HALF_W * 2.);
const STANDEE_PLUG_BOTTOM_NORM_Y: f64 =
    0.5 + (ART_CENTER_Y - STANDEE_PLUG_TARGET_BOTTOM_Y) / (ART_HALF_H * 2.);
const STANDEE_PLUG_HALF_W_NORM: f64 = STANDEE_PLUG_HALF_W / (ART_HALF_W * 2.);

/// Angles are in radians. Time is supplied by the caller for reproducible sparkles.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct PrintMockup3dParams {
    pub preset: PrintMockup3dPreset,
    pub finish: PrintMockup3dFinish,
    pub yaw: f32,
    pub pitch: f32,
    pub spine_mm: f32,
    pub soft_proof: bool,
    pub dark_mode: bool,
    pub time_sec: f32,
    /// Enable automatic alpha-silhouette die-cut border on acrylic standees.
    pub acrylic_die_cut: bool,
    /// Die-cut margin around artwork in millimeters (for 15cm standee).
    pub acrylic_margin_mm: f32,
    /// Acrylic UV printing craft: double-sided sandwich (default), white-ink back, or translucent.
    pub acrylic_print_mode: AcrylicPrintMode,
    /// Enable localized diagonal prismatic rainbow glare on the acrylic standee plate (never on the base).
    pub acrylic_glare: bool,
}

impl Default for PrintMockup3dParams {
    fn default() -> Self {
        Self {
            preset: PrintMockup3dPreset::default(),
            finish: PrintMockup3dFinish::default(),
            yaw: 0.0,
            pitch: 0.0,
            spine_mm: 0.0,
            soft_proof: false,
            dark_mode: false,
            time_sec: 0.0,
            acrylic_die_cut: true,
            acrylic_margin_mm: 3.5,
            acrylic_print_mode: AcrylicPrintMode::DoubleSided,
            acrylic_glare: true,
        }
    }
}

/// Extracted outer silhouette die-cut contour in normalized top-left `[0, 1]` coordinates.
/// Margin and bottom standee plug tab coordinates may legitimately exceed `[0, 1]`.
#[derive(Clone, Debug, PartialEq)]
pub struct DieCutContour {
    pub points_norm: Vec<[f64; 2]>,
    pub tab_center_x_norm: f64,
}

/// Interleaved model-space vertex. UV origin is bottom left.
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
#[repr(C)]
pub struct MockupVertex {
    pub position: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    pub material: u32,
}
/// Counterclockwise triangles with transparent geometry last.
#[derive(Default, Debug)]
pub struct MockupMesh {
    pub vertices: Vec<MockupVertex>,
    pub indices: Vec<u32>,
    /// First transparent base index, or the index count for opaque products.
    pub glass_start: u32,
    /// First transparent standee slab index (equals `indices.len()` when absent).
    pub slab_glass_start: u32,
}

// Differentiate in double precision before packing GPU vertices. The tiny
// finite differences on the pin coil lose precision in single precision.
type Point = [f64; 3];
type Pair = [f64; 2];
fn diff(a: Point, b: Point) -> Point {
    std::array::from_fn(|i| a[i] - b[i])
}
fn cross([x, y, z]: Point, [a, b, c]: Point) -> Point {
    [y * c - z * b, z * a - x * c, x * b - y * a]
}
fn unit(p: Point) -> Point {
    let len = p.iter().map(|x| x * x).sum::<f64>().sqrt();
    p.map(|x| x / len)
}
fn contour(t: f64, heart: bool) -> Pair {
    let s = -t.sin();
    if heart {
        [
            s * (0.27 + 0.73 * s * s),
            (13. * t.cos() - 5. * (2. * t).cos() - 2. * (3. * t).cos() - (4. * t).cos() + 2.5)
                / 16.,
        ]
    } else {
        [s, t.cos()]
    }
}
fn planar([x, y, _]: Point, _: f64, _: f64) -> Pair {
    [0.5 + x / 2., 0.5 + y / 2.]
}
const H: f64 = 0.00001;
impl MockupMesh {
    fn grid(
        &mut self,
        mat: u32,
        cols: u32,
        rows: u32,
        point: impl Fn(f64, f64) -> Point,
        uv: impl Fn(Point, f64, f64) -> Pair,
        normal: Option<&dyn Fn(f64, f64) -> Point>,
    ) {
        let start = self.vertices.len() as u32;
        for j in 0..=rows {
            for i in 0..=cols {
                let u = i as f64 / cols as f64;
                let v = j as f64 / rows as f64;
                let p = point(u, v);
                let n = if let Some(f) = normal {
                    f(u, v)
                } else {
                    cross(
                        diff(point(u + H, v), point(u - H, v)),
                        diff(point(u, v + H), point(u, v - H)),
                    )
                };
                self.vertices.push(MockupVertex {
                    position: p.map(|x| x as f32),
                    normal: unit(n).map(|x| x as f32),
                    uv: uv(p, u, v).map(|x| x as f32),
                    material: mat,
                });
                if i > 0 && j > 0 {
                    let k = start + j * (cols + 1) + i;
                    let [a, b, c, d] = [k - cols - 2, k - cols - 1, k, k - 1];
                    let pos = |index: u32| self.vertices[index as usize].position;
                    if pos(b) != pos(c) {
                        self.indices.extend([a, b, c]);
                    }
                    if pos(a) != pos(d) {
                        self.indices.extend([a, c, d]);
                    }
                }
            }
        }
    }
    fn wire(&mut self, path: impl Fn(f64) -> Point, r: f64, steps: u32) {
        self.grid(
            2,
            16,
            steps,
            |u, t| {
                let p = path(t);
                let d = unit(diff(path(t + 0.0001), path(t - 0.0001)));
                let a = unit(cross(d, [0., 1., 0.]));
                let b = cross(d, a);
                let (s, c) = (TAU * u).sin_cos();
                std::array::from_fn(|i| p[i] + r * (a[i] * c + b[i] * s))
            },
            planar,
            None,
        );
    }
    fn badge(&mut self, heart: bool) {
        let xy = |v| contour(TAU * v, heart);
        let cap = |u: f64, v| {
            let [x, y] = xy(v);
            let r = u * 0.965;
            let l = x * x + y * y;
            [
                r * x,
                r * y,
                (3.48 * 3.48 - r * r * (l + (1. - l) * u.powi(4))).sqrt() - 3.31,
            ]
        };
        self.grid(
            0,
            28,
            192,
            cap,
            planar,
            Some(&|u, v| {
                if u == 0. {
                    [0., 0., 1.]
                } else {
                    cross(
                        diff(cap(u + H, v), cap(u - H, v)),
                        diff(cap(u, v + H), cap(u, v - H)),
                    )
                }
            }),
        );
        let profile = [
            [0.965, cap(1., 0.)[2]],
            [0.982, 0.026],
            [0.995, 0.012],
            [1., -0.012],
            [1., -0.063],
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
            [0., -0.01],
        ];
        for i in 1..profile.len() {
            let [r, z] = profile[i - 1];
            let [s, w] = profile[i];
            self.grid(
                1,
                1,
                192,
                |u, v| {
                    let [x, y] = xy(v);
                    let q = r + (s - r) * u;
                    [q * x, q * y, z + (w - z) * u]
                },
                planar,
                Some(&|u, v| {
                    if s == 0. && u == 1. {
                        return [0., 0., -1.];
                    }
                    let k = i - 1 + u as usize;
                    let [ra, za] = profile[k.saturating_sub(1)];
                    let [rb, zb] = profile[(k + 1).min(profile.len() - 1)];
                    let [x, y] = xy(v);
                    let [a, b] = xy(v + H);
                    let n = unit(cross(
                        [(rb - ra) * x, (rb - ra) * y, zb - za],
                        [a - x, b - y, 0.],
                    ));
                    if heart && k >= 14 {
                        let q = profile[k][0];
                        let m = ((0.82 - q) * 9.).min(1.);
                        [
                            n[0] * (1. - m) + 0.065 * q * x * m,
                            n[1] * (1. - m) + 0.065 * q * y * m,
                            n[2] * (1. - m) - m,
                        ]
                    } else {
                        n
                    }
                }),
            );
        }
        self.wire(
            |t| [-0.56 + 1.18 * t, 0.085, -0.163 + 0.04 * t * t],
            0.017,
            28,
        );
        self.wire(
            |t| {
                [
                    -0.56 - 0.067 * (5. * PI * t).sin(),
                    0.085 - 0.115 * t,
                    -0.096 - 0.067 * (5. * PI * t).cos(),
                ]
            },
            0.016,
            96,
        );
        self.wire(
            |t| [-0.56 + 1.09 * t, -0.03, -0.037 - 0.026 * (PI * t).sin()],
            0.018,
            24,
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
        );
        for x in [-0.54, 0.54] {
            self.wire(|t| [x, 0.026, -0.008 - 0.066 * t], 0.092, 2);
            self.grid(
                2,
                1,
                48,
                |u, v| {
                    [
                        x + 0.092 * u * (TAU * v).cos(),
                        0.026 - 0.092 * u * (TAU * v).sin(),
                        -0.074,
                    ]
                },
                planar,
                Some(&|_, _| [0., 0., -1.]),
            );
        }
        for x in [0.483, 0.597] {
            self.wire(|t| [x, 0.085, -0.024 - 0.088 * t], 0.026, 2);
        }
    }
    fn cover(&mut self, mm: f64) {
        let w = 182. / 257.;
        let d = mm / 257.;
        let back = (1. - mm / (364. + mm)) / 2.;
        for side in [-1., 1.] {
            self.grid(
                0,
                160,
                1,
                |u, v| {
                    let t = if side > 0. { u } else { 1. - u };
                    let groove = (d * 0.05).min(0.0025) * (-((t - 0.038) / 0.012).powi(2)).exp();
                    [w * (2. * t - 1.), 2. * v - 1., side * (d - groove)]
                },
                |_, u, v| [back * u + if side > 0. { 1. - back } else { 0. }, v],
                None,
            );
            self.grid(
                3,
                1,
                1,
                |u, v| {
                    [
                        side * (2. * u - 1.) * (w - 0.008),
                        side * 0.994,
                        d * 0.94 * (1. - 2. * v),
                    ]
                },
                planar,
                None,
            );
            for end in [-1., 1.] {
                self.grid(
                    0,
                    1,
                    1,
                    |u, v| {
                        [
                            end * w * (2. * u - 1.),
                            end,
                            side * d + d * 0.08 * (0.5 - v),
                        ]
                    },
                    |_, u, _| {
                        [
                            if side > 0. {
                                1. - back + back * u
                            } else {
                                back * (1. - u)
                            },
                            if end > 0. { 1. } else { 0. },
                        ]
                    },
                    None,
                );
            }
            self.grid(
                0,
                1,
                1,
                |u, v| [w, 2. * v - 1., side * d + d * 0.08 * (0.5 - u)],
                |_, _, _| [if side > 0. { 1. } else { 0. }, 0.],
                None,
            );
        }
        self.grid(
            0,
            40,
            1,
            |u, v| {
                [
                    -w - d * 0.58 * (PI * u).sin(),
                    2. * v - 1.,
                    -d * (PI * u).cos(),
                ]
            },
            |_, u, v| [back + u * (1. - 2. * back), v],
            None,
        );
        self.grid(
            3,
            1,
            1,
            |u, v| [w - 0.008, 2. * v * 0.994 - 0.994, d * 0.94 * (1. - 2. * u)],
            planar,
            None,
        );
    }
    fn acrylic_with_contour(&mut self, die_cut: Option<&DieCutContour>) {
        // Registered artwork sandwich: front (mat 0) + mirrored back (mat 5)
        self.grid(
            0,
            1,
            1,
            |u, v| [0.56 * (2. * u - 1.), 0.85 * (2. * v - 1.) + 0.055, 0.005],
            |_, u, v| [u, v],
            Some(&|_, _| [0., 0., 1.]),
        );
        self.grid(
            5,
            1,
            1,
            |u, v| [0.56 * (1. - 2. * u), 0.85 * (2. * v - 1.) + 0.055, -0.005],
            |_, u, v| [1. - u, v],
            Some(&|_, _| [0., 0., -1.]),
        );

        let tab_x = die_cut
            .map(|c| (c.tab_center_x_norm - 0.5) * 1.12)
            .unwrap_or(0.)
            .clamp(-STANDEE_TAB_MAX_CENTER_X, STANDEE_TAB_MAX_CENTER_X);
        let slot_half_d = 0.050_f64;
        let slot = |v: f64| {
            let (s, x) = (TAU * v).sin_cos();
            let scale = 1. / x.abs().max(s.abs());
            [
                tab_x + STANDEE_SOCKET_HALF_W * x * scale,
                -slot_half_d * s * scale,
            ]
        };

        // Neutral clear acrylic base index range (mat 6)
        self.glass_start = self.indices.len() as u32;
        let base_h = 0.056_f64;
        let socket_floor = STANDEE_SOCKET_FLOOR_Y;
        let socket_h = STANDEE_SOCKET_TOP_Y - socket_floor + 0.018;

        self.grid(
            6,
            1,
            128,
            |u, v| {
                let [x, z] = slot(v);
                [x, socket_floor + u * socket_h, z]
            },
            |_, _, _| [0.95, 0.5],
            None,
        );
        self.grid(
            6,
            1,
            1,
            |u, v| {
                [
                    tab_x + (u - 0.5) * STANDEE_SOCKET_HALF_W * 2.,
                    socket_floor,
                    (0.5 - v) * slot_half_d * 2.,
                ]
            },
            |_, _, _| [0.95, 0.5],
            Some(&|_, _| [0., 1., 0.]),
        );

        let base_profile = [
            [0., base_h, 0.0, 0.5],
            [0.972, base_h, 0.42, 0.0],
            [1., base_h - 0.013, 0.84, 0.18],
            [1., 0.013 - base_h, 1.0, 0.82],
            [0.972, -base_h, 0.42, 1.0],
            [0., -base_h, 0.0, 0.5],
        ];
        for i in 1..base_profile.len() {
            let [a, b, edge_a, depth_a] = base_profile[i - 1];
            let [c, d, edge_b, depth_b] = base_profile[i];
            let is_wall = i == 3;
            let wall_cut = if is_wall { 1.0 } else { edge_a };
            let face = |_: f64, _: f64| [0., b.signum(), 0.];
            self.grid(
                6,
                1,
                128,
                |u, v| {
                    let r = a + (c - a) * u;
                    let z = b + (d - b) * u;
                    let (sin, cos) = (TAU * v).sin_cos();
                    if i == 1 {
                        let [sx, sz] = slot(v);
                        [
                            sx * (1. - u) + 0.68 * r * cos,
                            z - 0.94,
                            sz * (1. - u) - 0.39 * r * sin,
                        ]
                    } else {
                        [0.68 * r * cos, z - 0.94, -0.39 * r * sin]
                    }
                },
                |_, u, _| {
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
                if a * c == 0. { Some(&face) } else { None },
            );
        }

        // Die-cut standee acrylic slab index range (mat 4)
        self.slab_glass_start = self.indices.len() as u32;

        let mut outer: Vec<Pair> = if let Some(c) = die_cut.filter(|c| c.points_norm.len() >= 6) {
            c.points_norm
                .iter()
                .map(|&[u, v]| [0.56 * (2. * u - 1.), 0.85 * (1. - 2. * v) + 0.055])
                .collect()
        } else {
            (0..128)
                .map(|i| {
                    let (sin, cos) = (TAU * i as f64 / 128.).sin_cos();
                    [
                        0.608 * cos * (1. + 0.78 * sin * sin).sqrt(),
                        (0.932 * sin * (1. + 0.94 * cos * cos).sqrt() + 0.04)
                            .max(socket_floor + 0.002),
                    ]
                })
                .collect()
        };
        if signed_area_2d(&outer) < 0. {
            outer.reverse();
        }

        let n = outer.len();
        let slab_h = 0.044_f64;
        let max_bevel_z = 0.011_f64;
        let mut edge_normals = Vec::with_capacity(n);
        let mut edge_lengths = Vec::with_capacity(n);
        for i in 0..n {
            let p = outer[i];
            let q = outer[(i + 1) % n];
            let (dx, dy) = (q[0] - p[0], q[1] - p[1]);
            let len = dx.hypot(dy).max(1e-9);
            edge_lengths.push(len);
            edge_normals.push([dy / len, -dx / len]);
        }

        let compute_safe_inset = |inset: f64| -> Vec<Pair> {
            (0..n)
                .map(|i| {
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
                    let mut min_non_adj = f64::INFINITY;
                    for (j, pj) in outer.iter().enumerate().take(n) {
                        let d_idx = i.abs_diff(j);
                        if d_idx <= 2 || d_idx >= n - 2 {
                            continue;
                        }
                        let d = (pj[0] - pi[0]).hypot(pj[1] - pi[1]);
                        if d < min_non_adj {
                            min_non_adj = d;
                        }
                    }
                    let adj_max = 0.30 * edge_lengths[(i + n - 1) % n].min(edge_lengths[i]);
                    let local_max = adj_max.min(min_non_adj * 0.30);
                    let dist = (inset / dot).min(inset * 1.35).min(local_max);
                    [pi[0] - ax * dist, pi[1] - ay * dist]
                })
                .collect()
        };

        let mut inner = outer.clone();
        let mut tri_indices = Vec::new();
        let mut bevel_z = 0.0_f64;
        for candidate in [0.014_f64, 0.010, 0.006, 0.003, 0.0] {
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
            let reversed = (0..n).any(|i| {
                let (p0, p1) = (outer[i], outer[(i + 1) % n]);
                let (q0, q1) = (ring[i], ring[(i + 1) % n]);
                (p1[0] - p0[0]) * (q1[0] - q0[0]) + (p1[1] - p0[1]) * (q1[1] - q0[1]) <= 1e-10
            });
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

        let push_vert =
            |verts: &mut Vec<MockupVertex>, pos: [f64; 3], norm: [f64; 3], uv: [f64; 2]| -> u32 {
                let idx = verts.len() as u32;
                let un = unit(norm);
                verts.push(MockupVertex {
                    position: pos.map(|x| x as f32),
                    normal: un.map(|x| x as f32),
                    uv: uv.map(|x| x as f32),
                    material: 4,
                });
                idx
            };

        if !tri_indices.is_empty() {
            let front_start = self.vertices.len() as u32;
            for pt in &inner {
                push_vert(
                    &mut self.vertices,
                    [pt[0], pt[1], slab_h],
                    [0., 0., 1.],
                    [0., 0.5],
                );
            }
            for tri in tri_indices.as_chunks::<3>().0 {
                self.indices.extend([
                    front_start + tri[0],
                    front_start + tri[1],
                    front_start + tri[2],
                ]);
            }

            let back_start = self.vertices.len() as u32;
            for pt in &inner {
                push_vert(
                    &mut self.vertices,
                    [pt[0], pt[1], -slab_h],
                    [0., 0., -1.],
                    [0., 0.5],
                );
            }
            for tri in tri_indices.as_chunks::<3>().0 {
                self.indices.extend([
                    back_start + tri[0],
                    back_start + tri[2],
                    back_start + tri[1],
                ]);
            }
        }

        // Perimeter strips with actual geometric normals (no hardcoded 45 deg slope).
        #[allow(clippy::too_many_arguments)]
        let mut push_geom_strip = |ring_a: &[Pair],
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
                    face.map(|v| v / flen)
                } else {
                    [edge_normals[i][0], edge_normals[i][1], 0.]
                };
                let a = push_vert(&mut self.vertices, pa, nrm, [cut_a, depth_a]);
                let b = push_vert(&mut self.vertices, pb, nrm, [cut_b, depth_b]);
                let c = push_vert(&mut self.vertices, pc, nrm, [cut_b, depth_b]);
                let d = push_vert(&mut self.vertices, pd, nrm, [cut_a, depth_a]);
                self.indices.extend([a, b, c, a, c, d]);
            }
        };

        if bevel_z > 1e-4 {
            push_geom_strip(
                &inner,
                slab_h,
                &outer,
                slab_h - bevel_z,
                0.42,
                0.84,
                0.0,
                0.18,
            );
            push_geom_strip(
                &outer,
                slab_h - bevel_z,
                &outer,
                -slab_h + bevel_z,
                1.0,
                1.0,
                0.0,
                1.0,
            );
            push_geom_strip(
                &outer,
                -slab_h + bevel_z,
                &inner,
                -slab_h,
                0.84,
                0.42,
                0.82,
                1.0,
            );
        } else {
            push_geom_strip(&outer, slab_h, &outer, -slab_h, 1.0, 1.0, 0.0, 1.0);
        }
    }
}

const EDT_INF: f64 = 1e20;

fn signed_area_2d(points: &[Pair]) -> f64 {
    let n = points.len();
    let mut sum = 0.0;
    for i in 0..n {
        let [x0, y0] = points[i];
        let [x1, y1] = points[(i + 1) % n];
        sum += x0 * y1 - x1 * y0;
    }
    sum * 0.5
}

fn edt_1d(f: &[f64], n: usize, out: &mut [f64], v: &mut [usize], z: &mut [f64]) {
    let mut k = 0usize;
    v[0] = 0;
    z[0] = -EDT_INF;
    z[1] = EDT_INF;
    for q in 1..n {
        let qf = q as f64;
        let mut s;
        loop {
            let r = v[k];
            let rf = r as f64;
            s = ((f[q] + qf * qf) - (f[r] + rf * rf)) / (2. * qf - 2. * rf);
            if s <= z[k] && k > 0 {
                k -= 1;
            } else {
                break;
            }
        }
        k += 1;
        v[k] = q;
        z[k] = s;
        z[k + 1] = EDT_INF;
    }
    k = 0;
    for (q, slot) in out.iter_mut().enumerate().take(n) {
        let qf = q as f64;
        while z[k + 1] < qf {
            k += 1;
        }
        let r = v[k];
        let d = qf - r as f64;
        *slot = d * d + f[r];
    }
}

fn compute_squared_distance_field(solid: &[u8], w: usize, h: usize) -> Vec<f64> {
    let mut dist2: Vec<f64> = solid
        .iter()
        .map(|&s| if s != 0 { 0. } else { EDT_INF })
        .collect();
    let max_dim = w.max(h);
    let mut f = vec![0.0; max_dim];
    let mut d = vec![0.0; max_dim];
    let mut v = vec![0usize; max_dim];
    let mut z = vec![0.0; max_dim + 1];

    for y in 0..h {
        let row = y * w;
        f[..w].copy_from_slice(&dist2[row..row + w]);
        edt_1d(&f, w, &mut d, &mut v, &mut z);
        dist2[row..row + w].copy_from_slice(&d[..w]);
    }
    for x in 0..w {
        for y in 0..h {
            f[y] = dist2[y * w + x];
        }
        edt_1d(&f, h, &mut d, &mut v, &mut z);
        for y in 0..h {
            dist2[y * w + x] = d[y];
        }
    }
    dist2
}

fn draw_disk(solid: &mut [u8], w: usize, h: usize, cx: f64, cy: f64, r: f64) {
    let r2 = r * r;
    let x0 = (cx - r).floor().max(1.) as usize;
    let x1 = ((cx + r).ceil().max(1.) as usize).min(w.saturating_sub(2));
    let y0 = (cy - r).floor().max(1.) as usize;
    let y1 = ((cy + r).ceil().max(1.) as usize).min(h.saturating_sub(2));
    for y in y0..=y1 {
        let dy = y as f64 - cy;
        for x in x0..=x1 {
            let dx = x as f64 - cx;
            if dx * dx + dy * dy <= r2 {
                solid[y * w + x] = 1;
            }
        }
    }
}

fn draw_bridge_line(solid: &mut [u8], w: usize, h: usize, from: Pair, to: Pair, r: f64) {
    let (dx, dy) = (to[0] - from[0], to[1] - from[1]);
    let steps = (dx.hypot(dy) * 1.5).ceil().max(1.) as usize;
    for i in 0..=steps {
        let t = i as f64 / steps as f64;
        draw_disk(solid, w, h, from[0] + dx * t, from[1] + dy * t, r);
    }
}

fn bridge_disconnected_islands(
    solid: &mut [u8],
    w: usize,
    h: usize,
    margin_cells: f64,
) -> Vec<usize> {
    let dist2 = compute_squared_distance_field(solid, w, h);
    let thr2 = margin_cells * margin_cells;
    let dilated: Vec<u8> = dist2.iter().map(|&d| u8::from(d <= thr2)).collect();
    let mut labels = vec![-1_i32; w * h];
    let mut comp_counts = Vec::<usize>::new();
    let mut comp_bounds = Vec::<Vec<(usize, usize)>>::new();
    let mut queue = std::collections::VecDeque::<usize>::new();

    for y in 0..h {
        for x in 0..w {
            let start = y * w + x;
            if dilated[start] == 0 || labels[start] != -1 {
                continue;
            }
            let lbl = comp_counts.len() as i32;
            labels[start] = lbl;
            queue.clear();
            queue.push_back(start);
            let mut count = 0usize;
            let mut boundary = Vec::new();
            while let Some(idx) = queue.pop_front() {
                let cx = idx % w;
                let cy = idx / w;
                if solid[idx] != 0 {
                    count += 1;
                    let is_b = cx == 0
                        || cx + 1 == w
                        || cy == 0
                        || cy + 1 == h
                        || solid[idx - 1] == 0
                        || solid[idx + 1] == 0
                        || solid[idx - w] == 0
                        || solid[idx + w] == 0;
                    if is_b {
                        boundary.push((cx, cy));
                    }
                }
                for (nx, ny) in [
                    (cx.wrapping_sub(1), cy),
                    (cx + 1, cy),
                    (cx, cy.wrapping_sub(1)),
                    (cx, cy + 1),
                ] {
                    if nx < w && ny < h {
                        let nidx = ny * w + nx;
                        if dilated[nidx] != 0 && labels[nidx] == -1 {
                            labels[nidx] = lbl;
                            queue.push_back(nidx);
                        }
                    }
                }
            }
            comp_counts.push(count);
            comp_bounds.push(boundary);
        }
    }

    let Some((main_lbl, _)) = comp_counts.iter().enumerate().max_by_key(|&(_, c)| c) else {
        return Vec::new();
    };
    let main_boundary = &comp_bounds[main_lbl];
    let main_stride = (main_boundary.len() / 260).max(1);
    for (lbl, &count) in comp_counts.iter().enumerate() {
        if lbl == main_lbl || count < 12 {
            continue;
        }
        let other = &comp_bounds[lbl];
        if other.is_empty() || main_boundary.is_empty() {
            continue;
        }
        let other_stride = (other.len() / 180).max(1);
        let mut best_d2 = EDT_INF;
        let mut best_a = main_boundary[0];
        let mut best_b = other[0];
        for &pa in main_boundary.iter().step_by(main_stride) {
            for &pb in other.iter().step_by(other_stride) {
                let dx = pa.0 as f64 - pb.0 as f64;
                let dy = pa.1 as f64 - pb.1 as f64;
                let dd = dx * dx + dy * dy;
                if dd < best_d2 {
                    best_d2 = dd;
                    best_a = pa;
                    best_b = pb;
                }
            }
        }
        draw_bridge_line(
            solid,
            w,
            h,
            [best_a.0 as f64, best_a.1 as f64],
            [best_b.0 as f64, best_b.1 as f64],
            1.1,
        );
    }
    solid
        .iter()
        .enumerate()
        .filter_map(|(idx, &s)| (s != 0 && labels[idx] == main_lbl as i32).then_some(idx))
        .collect()
}

fn interpolate_iso(a: f64, b: f64) -> f64 {
    let denom = a - b;
    if denom.abs() < 1e-12 {
        0.5
    } else {
        (a / denom).clamp(0.001, 0.999)
    }
}

fn extract_marching_squares_loops(phi: &[f64], w: usize, h: usize) -> Vec<Vec<Pair>> {
    struct Seg {
        a_key: usize,
        b_key: usize,
        ax: f64,
        ay: f64,
    }
    let stride = w + 1;
    let h_key = |x: usize, y: usize| (y * stride + x) * 2;
    let v_key = |x: usize, y: usize| (y * stride + x) * 2 + 1;
    let mut segs = Vec::<Seg>::new();
    let mut adj = std::collections::HashMap::<usize, Vec<usize>>::new();
    let mut push = |a_key: usize, ax: f64, ay: f64, b_key: usize| {
        let idx = segs.len();
        segs.push(Seg {
            a_key,
            b_key,
            ax,
            ay,
        });
        adj.entry(a_key).or_default().push(idx);
    };

    for y in 0..h.saturating_sub(1) {
        for x in 0..w.saturating_sub(1) {
            let p0 = phi[y * w + x];
            let p1 = phi[y * w + x + 1];
            let p2 = phi[(y + 1) * w + x + 1];
            let p3 = phi[(y + 1) * w + x];
            let mask = (u8::from(p0 <= 0.))
                | (u8::from(p1 <= 0.) << 1)
                | (u8::from(p2 <= 0.) << 2)
                | (u8::from(p3 <= 0.) << 3);
            if mask == 0 || mask == 15 {
                continue;
            }
            let xf = x as f64;
            let yf = y as f64;
            let (tx, ty, tk) = (xf + interpolate_iso(p0, p1), yf, h_key(x, y));
            let (rx, ry, rk) = (xf + 1., yf + interpolate_iso(p1, p2), v_key(x + 1, y));
            let (bx, by, bk) = (xf + interpolate_iso(p3, p2), yf + 1., h_key(x, y + 1));
            let (lx, ly, lk) = (xf, yf + interpolate_iso(p0, p3), v_key(x, y));
            match mask {
                1 => push(tk, tx, ty, lk),
                2 => push(rk, rx, ry, tk),
                3 => push(rk, rx, ry, lk),
                4 => push(bk, bx, by, rk),
                5 => {
                    if (p0 + p1 + p2 + p3) * 0.25 <= 0. {
                        push(tk, tx, ty, rk);
                        push(bk, bx, by, lk);
                    } else {
                        push(tk, tx, ty, lk);
                        push(bk, bx, by, rk);
                    }
                }
                6 => push(bk, bx, by, tk),
                7 => push(bk, bx, by, lk),
                8 => push(lk, lx, ly, bk),
                9 => push(tk, tx, ty, bk),
                10 => {
                    if (p0 + p1 + p2 + p3) * 0.25 <= 0. {
                        push(rk, rx, ry, bk);
                        push(lk, lx, ly, tk);
                    } else {
                        push(rk, rx, ry, tk);
                        push(lk, lx, ly, bk);
                    }
                }
                11 => push(rk, rx, ry, bk),
                12 => push(lk, lx, ly, rk),
                13 => push(tk, tx, ty, rk),
                14 => push(lk, lx, ly, tk),
                _ => {}
            }
        }
    }

    let mut used = vec![false; segs.len()];
    let mut loops = Vec::new();
    for i in 0..segs.len() {
        if used[i] {
            continue;
        }
        let mut lp = Vec::new();
        let start = segs[i].a_key;
        let mut cur = i;
        for _ in 0..=segs.len() {
            if used[cur] {
                break;
            }
            used[cur] = true;
            let s = &segs[cur];
            lp.push([s.ax, s.ay]);
            if s.b_key == start {
                break;
            }
            let Some(next) = adj
                .get(&s.b_key)
                .and_then(|list| list.iter().copied().find(|&c| !used[c]))
            else {
                break;
            };
            cur = next;
        }
        if lp.len() >= 6 {
            loops.push(lp);
        }
    }
    loops
}

fn taubin_smooth_closed(mut cur: Vec<Pair>, iterations: usize) -> Vec<Pair> {
    let n = cur.len();
    if n < 4 || iterations == 0 {
        return cur;
    }
    let mut next = vec![[0., 0.]; n];
    for _ in 0..iterations {
        for factor in [0.45_f64, -0.47_f64] {
            for i in 0..n {
                let p = cur[(i + n - 1) % n];
                let s = cur[i];
                let q = cur[(i + 1) % n];
                let ax = (p[0] + q[0]) * 0.5;
                let ay = (p[1] + q[1]) * 0.5;
                next[i] = [s[0] + factor * (ax - s[0]), s[1] + factor * (ay - s[1])];
            }
            std::mem::swap(&mut cur, &mut next);
        }
    }
    cur
}

fn resample_closed_loop(points: &[Pair], max_points: usize) -> Vec<Pair> {
    let n = points.len();
    if n <= 3 {
        return points.to_vec();
    }
    let count = max_points.min(n).max(8);
    let mut cum = vec![0.0; n + 1];
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        cum[i + 1] = cum[i] + (b[0] - a[0]).hypot(b[1] - a[1]);
    }
    let total = cum[n];
    if total < 1e-6 {
        return points[..count].to_vec();
    }
    let mut out = Vec::with_capacity(count);
    let mut seg = 0usize;
    for i in 0..count {
        let dist = (i as f64 / count as f64) * total;
        while seg + 1 < n && cum[seg + 1] < dist {
            seg += 1;
        }
        let span = (cum[seg + 1] - cum[seg]).max(1e-9);
        let t = ((dist - cum[seg]) / span).clamp(0., 1.);
        let a = points[seg];
        let b = points[(seg + 1) % n];
        out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t]);
    }
    out
}

/// Conservatively max-pool source RGBA alpha into a single-channel square
/// coverage grid using the same aspect-fit transform as the 3D artwork sampler.
pub fn downsample_alpha_coverage(
    rgba: &[u8],
    width: u32,
    height: u32,
    grid_size: usize,
    contain: bool,
) -> Vec<u8> {
    let g = grid_size.max(8);
    let mut out = vec![0u8; g * g];
    let (w, h) = (width as usize, height as usize);
    if w == 0 || h == 0 || rgba.len() < w.saturating_mul(h).saturating_mul(4) {
        return out;
    }
    let span = if contain { w.max(h) } else { w.min(h) } as f64;
    let ox = (span - w as f64) * 0.5;
    let oy = (span - h as f64) * 0.5;
    for gy in 0..g {
        let fy0 = (gy as f64 / g as f64) * span - oy;
        let fy1 = ((gy + 1) as f64 / g as f64) * span - oy;
        if fy1 <= 0. || fy0 >= h as f64 {
            continue;
        }
        let sy0 = fy0.floor().max(0.) as usize;
        let sy1 = (fy1.ceil().max((sy0 + 1) as f64) as usize).min(h);
        for gx in 0..g {
            let fx0 = (gx as f64 / g as f64) * span - ox;
            let fx1 = ((gx + 1) as f64 / g as f64) * span - ox;
            if fx1 <= 0. || fx0 >= w as f64 {
                continue;
            }
            let sx0 = fx0.floor().max(0.) as usize;
            let sx1 = (fx1.ceil().max((sx0 + 1) as f64) as usize).min(w);
            let mut max_a = 0u8;
            'cell: for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let a = rgba[(sy * w + sx) * 4 + 3];
                    if a > max_a {
                        max_a = a;
                        if max_a == 255 {
                            break 'cell;
                        }
                    }
                }
            }
            out[gy * g + gx] = max_a;
        }
    }
    out
}

/// Extract a smooth single-loop die-cut contour from a pre-pooled single-channel
/// square alpha coverage grid (`grid_size × grid_size`).
pub fn extract_die_cut_contour_from_alpha(
    alpha: &[u8],
    grid_size: usize,
    margin_ratio: f32,
    include_tab: bool,
) -> Option<DieCutContour> {
    let grid = grid_size.clamp(32, 256);
    if alpha.len() < grid * grid {
        return None;
    }
    let margin_r = f64::from(margin_ratio).clamp(0.012, 0.14);
    let margin_cells = (margin_r * grid as f64).max(1.5);
    let tab_extra = if include_tab {
        ((STANDEE_PLUG_BOTTOM_NORM_Y - 1.0).max(0.085) * grid as f64).ceil() as usize
    } else {
        0
    };
    let pad = margin_cells.ceil() as usize + tab_extra + 6;
    let w = grid + pad * 2;
    let h = grid + pad * 2;
    let mut solid = vec![0u8; w * h];
    let mut solid_count = 0usize;
    for gy in 0..grid {
        let src_row = gy * grid;
        let dst_row = (pad + gy) * w + pad;
        for gx in 0..grid {
            if alpha[src_row + gx] >= 38 {
                solid[dst_row + gx] = 1;
                solid_count += 1;
            }
        }
    }
    extract_contour_from_solid(
        &mut solid,
        w,
        h,
        pad,
        grid,
        solid_count,
        margin_cells,
        include_tab,
    )
}

/// Extract a smooth single-loop die-cut acrylic contour around opaque pixels
/// using conservative max-pooled alpha downsampling.
pub fn extract_die_cut_contour(
    rgba: &[u8],
    width: u32,
    height: u32,
    margin_ratio: f32,
    include_tab: bool,
) -> Option<DieCutContour> {
    if width == 0
        || height == 0
        || rgba.len()
            < (width as usize)
                .checked_mul(height as usize)?
                .checked_mul(4)?
    {
        return None;
    }
    let alpha = downsample_alpha_coverage(rgba, width, height, 128, true);
    extract_die_cut_contour_from_alpha(&alpha, 128, margin_ratio, include_tab)
}

#[allow(clippy::too_many_arguments)]
fn extract_contour_from_solid(
    solid: &mut [u8],
    w: usize,
    h: usize,
    pad: usize,
    grid: usize,
    solid_count: usize,
    margin_cells: f64,
    include_tab: bool,
) -> Option<DieCutContour> {
    if solid_count < 8 || solid_count as f64 > 0.94 * (grid * grid) as f64 {
        return None;
    }
    let main_cells = bridge_disconnected_islands(solid, w, h, margin_cells);
    let mut tab_center_x_norm = 0.5_f64;
    if include_tab && !main_cells.is_empty() {
        let max_gy = main_cells.iter().map(|&idx| idx / w).max().unwrap_or(pad);
        let (mut sum_x, mut cnt) = (0.0, 0usize);
        for &idx in &main_cells {
            if idx / w >= max_gy.saturating_sub(4) {
                sum_x += (idx % w) as f64;
                cnt += 1;
            }
        }
        let nearest_x = if cnt > 0 {
            sum_x / cnt as f64
        } else {
            (pad + grid / 2) as f64
        };
        tab_center_x_norm = ((nearest_x - pad as f64) / grid as f64)
            .clamp(STANDEE_TAB_MIN_NORM_X, STANDEE_TAB_MAX_NORM_X);

        // Subtract margin_cells so the dilated outer plug matches the mechanical socket
        // regardless of decorative margin width.
        let tab_cx = pad as f64 + tab_center_x_norm * grid as f64;
        let plug_target_bottom = pad as f64 + STANDEE_PLUG_BOTTOM_NORM_Y * grid as f64;
        let plug_half_w = (STANDEE_PLUG_HALF_W_NORM * grid as f64 - margin_cells).max(1.5);
        let plug_solid_bottom =
            (plug_target_bottom - margin_cells).max(pad as f64 + grid as f64 * 0.5);
        let neck_top = max_gy.saturating_sub(2).max(pad) as f64;
        let plug_top = neck_top.min((pad + grid) as f64 - margin_cells);
        let x0 = (tab_cx - plug_half_w).floor().max(1.) as usize;
        let x1 = ((tab_cx + plug_half_w).ceil().max(1.) as usize).min(w - 2);
        let y0 = plug_top.floor().max(1.) as usize;
        let y1 =
            (plug_solid_bottom.ceil().max(1.) as usize).min(h - margin_cells.ceil() as usize - 2);

        let mut bridge_x = tab_cx;
        let mut best_d2 = EDT_INF;
        for &idx in &main_cells {
            let cx = (idx % w) as f64;
            let cy = (idx / w) as f64;
            if cy >= max_gy.saturating_sub(6) as f64 {
                let dd = (cx - tab_cx).powi(2) + (cy - max_gy as f64).powi(2);
                if dd < best_d2 {
                    best_d2 = dd;
                    bridge_x = cx;
                }
            }
        }
        draw_bridge_line(
            solid,
            w,
            h,
            [bridge_x, max_gy as f64],
            [tab_cx, y1.min(y0 + 1) as f64],
            (margin_cells * 0.55).max(1.5),
        );
        for y in y0..=y1 {
            for x in x0..=x1 {
                solid[y * w + x] = 1;
            }
        }
    }

    let final_d2 = compute_squared_distance_field(solid, w, h);
    let phi: Vec<f64> = final_d2
        .into_iter()
        .map(|d| d.sqrt() - margin_cells)
        .collect();
    let loops = extract_marching_squares_loops(&phi, w, h);
    let best = loops
        .into_iter()
        .max_by(|a, b| signed_area_2d(a).abs().total_cmp(&signed_area_2d(b).abs()))?;
    let smoothed = taubin_smooth_closed(best, 6);
    let resampled = resample_closed_loop(&smoothed, 160);
    if resampled.len() < 6 {
        return None;
    }

    let mut deduped = Vec::<Pair>::with_capacity(resampled.len());
    for pt in resampled {
        if deduped
            .last()
            .is_none_or(|p| (pt[0] - p[0]).hypot(pt[1] - p[1]) > 1e-4)
        {
            deduped.push(pt);
        }
    }
    if deduped.len() > 1
        && (deduped[0][0] - deduped.last().unwrap()[0])
            .hypot(deduped[0][1] - deduped.last().unwrap()[1])
            <= 1e-4
    {
        deduped.pop();
    }
    if deduped.len() < 6 {
        return None;
    }
    let simplified = if deduped.len() > 24 {
        let m = deduped.len();
        let kept: Vec<Pair> = (0..m)
            .filter_map(|i| {
                let a = deduped[(i + m - 1) % m];
                let b = deduped[i];
                let c = deduped[(i + 1) % m];
                let (abx, aby) = (b[0] - a[0], b[1] - a[1]);
                let (bcx, bcy) = (c[0] - b[0], c[1] - b[1]);
                let cr = (abx * bcy - aby * bcx).abs();
                let sc = abx.hypot(aby) * bcx.hypot(bcy);
                if sc > 1e-9 && cr / sc < 1e-4 {
                    None
                } else {
                    Some(b)
                }
            })
            .collect();
        if kept.len() >= 6 {
            kept
        } else {
            deduped
        }
    } else {
        deduped
    };

    let points_norm = simplified
        .into_iter()
        .map(|[gx, gy]| {
            let nx = (gx - pad as f64 + 0.5) / grid as f64;
            let raw_ny = (gy - pad as f64 + 0.5) / grid as f64;
            let ny = if include_tab {
                raw_ny.min(STANDEE_PLUG_BOTTOM_NORM_Y)
            } else {
                raw_ny
            };
            [nx, ny]
        })
        .collect();
    Some(DieCutContour {
        points_norm,
        tab_center_x_norm,
    })
}

fn cross_2d(a: Pair, b: Pair, c: Pair) -> f64 {
    (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

fn segments_properly_intersect(a: Pair, b: Pair, c: Pair, d: Pair) -> bool {
    let d1 = cross_2d(a, b, c);
    let d2 = cross_2d(a, b, d);
    let d3 = cross_2d(c, d, a);
    let d4 = cross_2d(c, d, b);
    ((d1 > 1e-10 && d2 < -1e-10) || (d1 < -1e-10 && d2 > 1e-10))
        && ((d3 > 1e-10 && d4 < -1e-10) || (d3 < -1e-10 && d4 > 1e-10))
}

/// Returns `true` if any two non-adjacent edges of the closed polygon intersect.
pub fn polygon_has_self_intersection(points: &[Pair]) -> bool {
    let n = points.len();
    if n < 4 {
        return false;
    }
    for i in 0..n {
        let a = points[i];
        let b = points[(i + 1) % n];
        for j in (i + 2)..n {
            if i == 0 && j == n - 1 {
                continue;
            }
            if segments_properly_intersect(a, b, points[j], points[(j + 1) % n]) {
                return true;
            }
        }
    }
    false
}

/// Validates triangle count, strictly positive CCW area, and total area preservation.
pub fn validate_triangulation(points: &[Pair], indices: &[u32]) -> bool {
    let n = points.len();
    if n < 3 || indices.len() != (n - 2) * 3 {
        return false;
    }
    let target = signed_area_2d(points).abs() * 2.;
    if target <= 1e-10 {
        return false;
    }
    let mut sum = 0.0;
    for tri in indices.as_chunks::<3>().0 {
        let [ia, ib, ic] = tri.map(|k| k as usize);
        if ia >= n || ib >= n || ic >= n {
            return false;
        }
        let a2 = cross_2d(points[ia], points[ib], points[ic]);
        if a2 <= 1e-10 {
            return false;
        }
        sum += a2;
    }
    (sum - target).abs() <= target * 0.02 + 1e-6
}

/// Strict deterministic ear-clipping triangulator for simple (including concave) 2D polygons.
/// Returns an empty vector if the polygon self-intersects or fails strict area invariants.
pub fn triangulate_simple_polygon_2d(points: &[Pair]) -> Vec<u32> {
    let n = points.len();
    if n < 3 || polygon_has_self_intersection(points) {
        return Vec::new();
    }
    let area2 = signed_area_2d(points);
    if area2.abs() <= 1e-10 {
        return Vec::new();
    }
    let mut ring: Vec<usize> = (0..n).collect();
    if area2 < 0. {
        ring.reverse();
    }
    let eps_scale = (area2.abs() * 1e-9).max(1e-10);
    let mut indices = Vec::with_capacity((n - 2) * 3);
    let mut guard = n * n + 16;
    while ring.len() > 3 && guard > 0 {
        guard -= 1;
        let m = ring.len();
        let mut clipped = false;
        for eps in [eps_scale, 1e-12_f64] {
            if clipped {
                break;
            }
            for i in 0..m {
                let ip = ring[(i + m - 1) % m];
                let ic = ring[i];
                let inx = ring[(i + 1) % m];
                let (a, b, c) = (points[ip], points[ic], points[inx]);
                if cross_2d(a, b, c) <= eps {
                    continue;
                }
                let blocked = ring.iter().copied().any(|idx| {
                    if idx == ip || idx == ic || idx == inx {
                        return false;
                    }
                    let p = points[idx];
                    cross_2d(a, b, p) >= -1e-9
                        && cross_2d(b, c, p) >= -1e-9
                        && cross_2d(c, a, p) >= -1e-9
                });
                if !blocked {
                    indices.extend([ip as u32, ic as u32, inx as u32]);
                    ring.remove(i);
                    clipped = true;
                    break;
                }
            }
        }
        if !clipped {
            return Vec::new();
        }
    }
    if ring.len() == 3 {
        if cross_2d(points[ring[0]], points[ring[1]], points[ring[2]]) <= 1e-10 {
            return Vec::new();
        }
        indices.extend([ring[0] as u32, ring[1] as u32, ring[2] as u32]);
    }
    if validate_triangulation(points, &indices) {
        indices
    } else {
        Vec::new()
    }
}

/// Tessellate a product, quantizing book thickness to half-millimeter steps.
pub fn build_mockup_mesh(preset: PrintMockup3dPreset, spine_mm: f32) -> MockupMesh {
    build_mockup_mesh_with_contour(preset, spine_mm, None)
}

/// Tessellate a product with an optional die-cut silhouette contour for acrylic standees.
pub fn build_mockup_mesh_with_contour(
    preset: PrintMockup3dPreset,
    spine_mm: f32,
    contour: Option<&DieCutContour>,
) -> MockupMesh {
    let mut mesh = MockupMesh::default();
    match preset {
        PrintMockup3dPreset::BookCover => mesh.cover(preset.half_mm(spine_mm) as f64 / 2.),
        PrintMockup3dPreset::AcrylicStandee => {
            mesh.acrylic_with_contour(contour);
            return mesh;
        }
        _ => mesh.badge(preset == PrintMockup3dPreset::HeartBadge),
    }
    mesh.glass_start = mesh.indices.len() as u32;
    mesh.slab_glass_start = mesh.glass_start;
    mesh
}

/// Approximate the web preview's print gamut compression in display space.
pub fn apply_soft_proof_rgba(rgba: &mut [u8]) {
    for p in rgba.as_chunks_mut::<4>().0 {
        if p[3] == 0 {
            continue;
        }
        let l = 0.3 * p[0] as f32 + 0.59 * p[1] as f32 + 0.11 * p[2] as f32;
        for c in &mut p[..3] {
            *c = (13. + 0.89 * (0.68 * (*c as f32) + 0.32 * l)).round_ties_even() as u8;
        }
    }
}

/// Build an opaque grayscale mask from fitted, unproofed, square artwork.
pub fn synthesize_foil_mask_rgba(rgba: &[u8], size: u32, preset: PrintMockup3dPreset) -> Vec<u8> {
    if (u64::from(size) * u64::from(size)).checked_mul(4) != Some(rgba.len() as u64) {
        return Vec::new();
    }
    let mut out = rgba.to_vec();
    for p in out.as_chunks_mut::<4>().0 {
        let lum = (0.299 * p[0] as f32 + 0.587 * p[1] as f32 + 0.114 * p[2] as f32) / 255.;
        let hi = p[0].max(p[1]).max(p[2]);
        let lo = p[0].min(p[1]).min(p[2]);
        let sat = if hi > 2 {
            (hi - lo) as f32 / hi as f32
        } else {
            0.
        };
        // Keep neutral white/gray paper matte; emphasize saturated bright gold/accent inks.
        let v = if sat > 0.14 {
            (p[3] as f32 * ((lum - 0.56) * 1.9 + (sat - 0.35) * 0.5).clamp(0., 1.)).round() as u8
        } else {
            0
        };
        p.copy_from_slice(&[v, v, v, 255]);
    }
    if matches!(
        preset,
        PrintMockup3dPreset::RoundBadge | PrintMockup3dPreset::HeartBadge
    ) {
        let heart = preset == PrintMockup3dPreset::HeartBadge;
        let scale = size as f64 / 1024.;
        let radius = if heart { 412. } else { 416. } * scale;
        let steps = if heart { 96 } else { 512 };
        let point = |i| {
            let [x, y] = contour(TAU * i as f64 / steps as f64, heart);
            [512. * scale + radius * x, 512. * scale - radius * y]
        };
        // Rasterize only each segment's bounding box. Max coverage avoids
        // double-compositing the joins of the 68% white trim.
        let mut coverage = vec![0_f32; out.len() / 4];
        let r = 4. * scale + 0.5;
        for i in 0..steps {
            let a = point(i);
            let b = point(i + 1);
            let range = |j: usize| {
                (a[j].min(b[j]) - r) as u32..size.min((a[j].max(b[j]) + r).ceil() as u32)
            };
            let [dx, dy] = [b[0] - a[0], b[1] - a[1]];
            for y in range(1) {
                for x in range(0) {
                    let px = x as f64 + 0.5 - a[0];
                    let py = y as f64 + 0.5 - a[1];
                    let t = ((px * dx + py * dy) / (dx * dx + dy * dy)).clamp(0., 1.);
                    let alpha = (r - (px - t * dx).hypot(py - t * dy)).min(1.) as f32;
                    let c = &mut coverage[(y * size + x) as usize];
                    *c = c.max(alpha);
                }
            }
        }
        for (p, c) in out.as_chunks_mut::<4>().0.iter_mut().zip(coverage) {
            let v = p[0] as f32;
            p[..3].fill((v + (255. - v) * 0.68 * c).round() as u8);
        }
    }
    out
}

// Bilinear interpolation in premultiplied alpha prevents transparent RGB
// bleeding into the print. Convert back to straight alpha for the shader.
fn fit(src: &[u8], width: u32, height: u32, size: u32, contain: bool, paper: bool) -> Vec<u8> {
    let span = if contain {
        width.max(height)
    } else {
        width.min(height)
    } as f32;
    let axis = |i: u32, n: u32| {
        let p = ((i as f32 + 0.5) / size as f32 - 0.5) * span + n as f32 * 0.5;
        let f = (p - 0.5).clamp(0., (n - 1) as f32);
        (
            f as usize,
            ((f as u32 + 1).min(n - 1)) as usize,
            f.fract(),
            p >= 0. && p < n as f32,
        )
    };
    let mut dst = vec![0; size as usize * size as usize * 4];
    for y in 0..size {
        let (y0, y1, fy, inside) = axis(y, height);
        if !inside {
            continue;
        }
        for x in 0..size {
            let (x0, x1, fx, inside) = axis(x, width);
            if !inside {
                continue;
            }
            let mut rgb = [0.; 3];
            let mut alpha = 0.;
            for (j, wy) in [(y0, 1. - fy), (y1, fy)] {
                for (i, wx) in [(x0, 1. - fx), (x1, fx)] {
                    let p = &src[(j * width as usize + i) * 4..];
                    let weight = wx * wy * p[3] as f32 / 255.;
                    alpha += weight;
                    for k in 0..3 {
                        rgb[k] += weight * p[k] as f32;
                    }
                }
            }
            let p = &mut dst[((y * size + x) * 4) as usize..];
            for k in 0..3 {
                p[k] = if paper {
                    rgb[k] + (1. - alpha) * [248., 246., 240.][k]
                } else {
                    rgb[k] / alpha.max(1e-9)
                }
                .round() as u8;
            }
            p[3] = if paper {
                255
            } else {
                (alpha * 255.).round() as u8
            };
        }
    }
    dst
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Frame {
    rotation: [[f32; 4]; 3],
    frame: [f32; 3],
    floor_slope: f32,
    shadow: [f32; 4],
    finish: u32,
    dark: u32,
    stand: u32,
    time_sec: f32,
    studio: u32,
    print_mode: u32,
    glare: u32,
    padding: u32,
}
impl Frame {
    fn new(params: PrintMockup3dParams, vertices: &[MockupVertex], aspect: f32) -> Self {
        let (sy, cy) = params.yaw.sin_cos();
        let (sp, cp) = params.pitch.sin_cos();
        let project = |[x, y, z]: [f32; 3]| {
            let depth = cy * z - sy * x;
            let w = 1. - (cp * depth + sp * y) / 6.;
            [(cy * x + sy * z) / w, (cp * y - sp * depth) / w]
        };
        let mut bottom = f32::INFINITY;
        let mut top = f32::NEG_INFINITY;
        let mut width = 0_f32;
        for v in vertices {
            let [x, y] = project(v.position);
            bottom = bottom.min(y);
            top = top.max(y);
            width = width.max(x.abs());
        }
        let scale = 0.86_f32
            .min(1.63 / (top - bottom))
            .min(0.88 * aspect / width);
        let mut left = f32::INFINITY;
        let mut right = f32::NEG_INFINITY;
        for v in vertices {
            let [x, y] = project(v.position);
            if y <= bottom + 0.115 {
                left = left.min(x);
                right = right.max(x);
            }
        }
        let mut floor_slope = 0.;
        let mut center = bottom;
        let mut radius = ((right - left) * 0.68).max(0.22);
        if params.preset == PrintMockup3dPreset::BookCover && cy.abs() > 0.25 && cp.abs() > 0.45 {
            let mm = params.preset.half_mm(params.spine_mm) as f32 / 2.;
            let z = mm / 257. * (sp + 0.00001).signum() * cy.signum();
            let [x1, y1] = project([-182. / 257., -cp.signum(), z]);
            let [x2, y2] = project([182. / 257., -cp.signum(), z]);
            floor_slope = (y2 - y1) / (x2 - x1);
            center = (y1 + y2) * 0.5;
            left = x1;
            right = x2;
            radius = (x2 - x1).abs() * 0.52;
        }
        Self {
            rotation: [
                [cy, sp * sy, -cp * sy, 0.],
                [0., cp, sp, 0.],
                [sy, -sp * cy, cp * cy, 0.],
            ],
            frame: [scale / aspect, scale, 0.035 - scale * (top + bottom) * 0.5],
            floor_slope,
            shadow: [
                (left + right) * 0.5,
                center,
                radius,
                0.056 + 0.04 * sp.abs(),
            ],
            finish: params.finish as u32,
            dark: params.dark_mode as u32,
            stand: (params.preset == PrintMockup3dPreset::AcrylicStandee) as u32,
            time_sec: params.time_sec,
            studio: 0,
            print_mode: if params.preset == PrintMockup3dPreset::AcrylicStandee {
                params.acrylic_print_mode as u32
            } else {
                0
            },
            glare: (params.preset == PrintMockup3dPreset::AcrylicStandee && params.acrylic_glare)
                as u32,
            padding: 0,
        }
    }
}

const COLOR: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth24Plus;
fn texture_desc(
    label: &str,
    width: u32,
    height: u32,
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureDescriptor<'_> {
    wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
        texture_binding_view_dimension: None,
    }
}

struct Target {
    color: wgpu::Texture,
    color_view: wgpu::TextureView,
    depth: wgpu::TextureView,
    readback: wgpu::Buffer,
    stride: u32,
}
impl Target {
    fn new(device: &wgpu::Device, w: u32, h: u32) -> Result<Self, String> {
        let limits = device.limits();
        if w == 0 || h == 0 || w.max(h) > limits.max_texture_dimension_2d {
            return Err("Invalid preview dimensions".into());
        }
        let stride = (w * 4).next_multiple_of(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
        let size = u64::from(stride) * u64::from(h);
        if size > limits.max_buffer_size {
            return Err("Preview exceeds readback buffer limit".into());
        }
        let render = wgpu::TextureUsages::RENDER_ATTACHMENT;
        let color = device.create_texture(&texture_desc(
            "mockup color",
            w,
            h,
            COLOR,
            render | wgpu::TextureUsages::COPY_SRC,
        ));
        let color_view = color.create_view(&Default::default());
        let depth = device
            .create_texture(&texture_desc("mockup depth", w, h, DEPTH, render))
            .create_view(&Default::default());
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("mockup readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Ok(Self {
            color,
            color_view,
            depth,
            readback,
            stride,
        })
    }
}

struct Geometry {
    key: (PrintMockup3dPreset, u8, bool, u16, u64),
    mesh: MockupMesh,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}
impl Geometry {
    fn new(
        device: &wgpu::Device,
        key: (PrintMockup3dPreset, u8, bool, u16, u64),
        contour: Option<&DieCutContour>,
    ) -> Self {
        let mesh = build_mockup_mesh_with_contour(key.0, key.1 as f32 / 2., contour);
        let buffer = |label, usage, contents| {
            device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };
        let vertices = buffer(
            "mockup vertices",
            wgpu::BufferUsages::VERTEX,
            bytemuck::cast_slice(&mesh.vertices),
        );
        let indices = buffer(
            "mockup indices",
            wgpu::BufferUsages::INDEX,
            bytemuck::cast_slice(&mesh.indices),
        );
        Self {
            key,
            mesh,
            vertices,
            indices,
        }
    }
}

// Square power-of-two sheets allow a compact box-filtered mip chain.
fn upload_sheet(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    label: &str,
    size: u32,
    mut data: Vec<u8>,
) -> wgpu::TextureView {
    let mut desc = texture_desc(
        label,
        size,
        size,
        COLOR,
        wgpu::TextureUsages::TEXTURE_BINDING,
    );
    desc.mip_level_count = 1 + size.ilog2();
    let mut offset = 0;
    let mut n = size as usize;
    while n > 1 {
        for y in (0..n).step_by(2) {
            for x in (0..n).step_by(2) {
                let i = offset + (y * n + x) * 4;
                for c in i..i + 4 {
                    let sum = data[c] as u16
                        + data[c + 4] as u16
                        + data[c + n * 4] as u16
                        + data[c + n * 4 + 4] as u16;
                    data.push(((sum + 2) / 4) as u8);
                }
            }
        }
        offset += n * n * 4;
        n /= 2;
    }
    device
        .create_texture_with_data(
            queue,
            &desc,
            wgpu::util::TextureDataOrder::LayerMajor,
            &data,
        )
        .create_view(&Default::default())
}

struct Artwork {
    key: (u64, PrintMockup3dPreset, bool, bool),
    groups: [wgpu::BindGroup; 2],
    coverage_128: Option<Vec<u8>>,
}

/// Reusable offscreen renderer. Use one device and queue for its lifetime.
pub struct PrintMockup3dRenderer {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: [wgpu::Buffer; 2],
    studio: wgpu::RenderPipeline,
    opaque: wgpu::RenderPipeline,
    art_blend_depth: wgpu::RenderPipeline,
    art_blend_translucent: wgpu::RenderPipeline,
    glass: [wgpu::RenderPipeline; 2],
    artwork: Option<Artwork>,
    geometry: Option<Geometry>,
    target: Option<Target>,
}
impl PrintMockup3dRenderer {
    /// Compile shared material shaders and fixed-function pass states.
    pub fn new(device: &wgpu::Device) -> Self {
        let shader =
            device.create_shader_module(wgpu::include_wgsl!("shaders/print_mockup_3d.wgsl"));
        let entry = |binding, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: if binding == 0 {
                wgpu::ShaderStages::VERTEX_FRAGMENT
            } else {
                wgpu::ShaderStages::FRAGMENT
            },
            ty,
            count: None,
        };
        let sampled = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("mockup layout"),
            entries: &[
                entry(
                    0,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, sampled),
                entry(2, sampled),
                entry(
                    3,
                    wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                ),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("mockup pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes =
            wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Uint32];
        let pipeline = |label, studio: bool, blend: bool, depth_write: bool, cull_mode| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipeline_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some("vs"),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: std::mem::size_of::<MockupVertex>() as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: &attributes,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs"),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: COLOR,
                        blend: blend.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: (!studio).then_some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(depth_write),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let back = Some(wgpu::Face::Back);
        Self {
            layout,
            sampler: device.create_sampler(&wgpu::SamplerDescriptor {
                mag_filter: wgpu::FilterMode::Linear,
                min_filter: wgpu::FilterMode::Linear,
                mipmap_filter: wgpu::MipmapFilterMode::Linear,
                anisotropy_clamp: 16,
                ..Default::default()
            }),
            uniforms: std::array::from_fn(|_| {
                device.create_buffer(&wgpu::BufferDescriptor {
                    label: Some("mockup frame"),
                    size: std::mem::size_of::<Frame>() as u64,
                    usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                })
            }),
            studio: pipeline("mockup studio", true, false, false, None),
            opaque: pipeline("mockup opaque", false, false, true, back),
            art_blend_depth: pipeline("mockup art blend depth", false, true, true, back),
            art_blend_translucent: pipeline("mockup art blend clear", false, true, false, back),
            glass: [
                pipeline(
                    "mockup glass back",
                    false,
                    true,
                    false,
                    Some(wgpu::Face::Front),
                ),
                pipeline("mockup glass front", false, true, false, back),
            ],
            artwork: None,
            geometry: None,
            target: None,
        }
    }

    /// Upload top-down straight RGBA8. Increment revision when either image
    /// or its dimensions change. Invalid input clears the current upload.
    #[allow(clippy::too_many_arguments)]
    pub fn upload_artwork(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        revision: u64,
        width: u32,
        height: u32,
        rgba: &[u8],
        foil_mask_rgba: Option<&[u8]>,
        preset: PrintMockup3dPreset,
        soft_proof: bool,
    ) {
        let key = (revision, preset, soft_proof, foil_mask_rgba.is_some());
        if self.artwork.as_ref().is_some_and(|art| art.key == key) {
            return;
        }
        if width == 0
            || height == 0
            || (width as u64 * height as u64).checked_mul(4) != Some(rgba.len() as u64)
            || foil_mask_rgba.is_some_and(|m| m.len() != rgba.len())
        {
            self.artwork = None;
            return;
        }
        let size = width.max(height).clamp(256, 1024).next_power_of_two();
        let stand = preset == PrintMockup3dPreset::AcrylicStandee;
        let mut art = fit(rgba, width, height, size, stand, !stand);
        let coverage_128 = stand.then(|| downsample_alpha_coverage(rgba, width, height, 128, true));
        let mask = if let Some(source) = foil_mask_rgba {
            // Transparent masks encode coverage in alpha, opaque masks in grayscale.
            let use_alpha = source.as_chunks::<4>().0.iter().any(|p| p[3] != 255);
            let mut mask = fit(source, width, height, size, stand, false);
            if use_alpha {
                for p in mask.as_chunks_mut::<4>().0 {
                    p[0] = p[3];
                }
            }
            mask
        } else {
            synthesize_foil_mask_rgba(&art, size, preset)
        };
        if soft_proof {
            apply_soft_proof_rgba(&mut art)
        }
        let art = upload_sheet(device, queue, "mockup art", size, art);
        let mask = upload_sheet(device, queue, "mockup foil", size, mask);
        let groups = std::array::from_fn(|i| {
            device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("mockup bindings"),
                layout: &self.layout,
                entries: &[
                    wgpu::BindGroupEntry {
                        binding: 0,
                        resource: self.uniforms[i].as_entire_binding(),
                    },
                    wgpu::BindGroupEntry {
                        binding: 1,
                        resource: wgpu::BindingResource::TextureView(&art),
                    },
                    wgpu::BindGroupEntry {
                        binding: 2,
                        resource: wgpu::BindingResource::TextureView(&mask),
                    },
                    wgpu::BindGroupEntry {
                        binding: 3,
                        resource: wgpu::BindingResource::Sampler(&self.sampler),
                    },
                ],
            })
        });
        self.artwork = Some(Artwork {
            key,
            groups,
            coverage_128,
        });
    }

    /// Render the matching upload and synchronously read tightly packed
    /// display-ready sRGB bytes, starting at the top left.
    pub fn render_to_rgba(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        params: PrintMockup3dParams,
        out_width: u32,
        out_height: u32,
        out_rgba: &mut Vec<u8>,
    ) -> Result<(), String> {
        let art = self
            .artwork
            .as_ref()
            .filter(|a| a.key.1 == params.preset && a.key.2 == params.soft_proof)
            .ok_or("Upload matching artwork before rendering")?;
        let is_stand = params.preset == PrintMockup3dPreset::AcrylicStandee;
        let die_cut_active = is_stand && params.acrylic_die_cut;
        let margin_q = if die_cut_active {
            (params.acrylic_margin_mm * 10.).round().clamp(12., 80.) as u16
        } else {
            0
        };
        let key = (
            params.preset,
            params.preset.half_mm(params.spine_mm),
            die_cut_active,
            margin_q,
            if is_stand { art.key.0 } else { 0 },
        );
        if self.geometry.as_ref().is_none_or(|g| g.key != key) {
            let contour = if die_cut_active {
                art.coverage_128.as_deref().and_then(|buf| {
                    let margin_ratio = (margin_q as f32 / 10.) / 150.;
                    extract_die_cut_contour_from_alpha(buf, 128, margin_ratio, true)
                })
            } else {
                None
            };
            self.geometry = Some(Geometry::new(device, key, contour.as_ref()));
        }
        let g = self.geometry.as_ref().unwrap();
        if self
            .target
            .as_ref()
            .is_none_or(|t| t.color.width() != out_width || t.color.height() != out_height)
        {
            self.target = Some(Target::new(device, out_width, out_height)?);
        }
        let t = self.target.as_ref().unwrap();
        let mut frame = Frame::new(
            params,
            &g.mesh.vertices,
            out_width as f32 / out_height as f32,
        );
        for (i, uniform) in self.uniforms.iter().enumerate() {
            frame.studio = i as u32;
            queue.write_buffer(uniform, 0, bytemuck::bytes_of(&frame));
        }
        let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("mockup render"),
        });
        let color = |load| {
            Some(wgpu::RenderPassColorAttachment {
                view: &t.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("studio"),
                color_attachments: &[color(wgpu::LoadOp::Clear(wgpu::Color::BLACK))],
                ..Default::default()
            });
            pass.set_pipeline(&self.studio);
            pass.set_bind_group(0, &art.groups[1], &[]);
            // The studio branch generates the full-screen triangle from vertex_index.
            pass.set_vertex_buffer(0, g.vertices.slice(..));
            pass.draw(0..3, 0..1);
        }
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("merchandise"),
                color_attachments: &[color(wgpu::LoadOp::Load)],
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &t.depth,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(1.),
                        store: wgpu::StoreOp::Discard,
                    }),
                    stencil_ops: None,
                }),
                ..Default::default()
            });
            pass.set_bind_group(0, &art.groups[0], &[]);
            pass.set_vertex_buffer(0, g.vertices.slice(..));
            pass.set_index_buffer(g.indices.slice(..), wgpu::IndexFormat::Uint32);
            let end = g.mesh.indices.len() as u32;
            let base_glass = g.mesh.glass_start;
            let slab_glass = g.mesh.slab_glass_start;
            if base_glass < end {
                // 1. Back faces of neutral clear oval base & socket
                pass.set_pipeline(&self.glass[0]);
                if base_glass < slab_glass {
                    pass.draw_indexed(base_glass..slab_glass, 0, 0..1);
                }
                // 2. Back faces of die-cut standee acrylic slab
                if slab_glass < end {
                    pass.draw_indexed(slab_glass..end, 0, 0..1);
                }
                // 3. Artwork sandwich (front + back)
                pass.set_pipeline(
                    if params.acrylic_print_mode == AcrylicPrintMode::Translucent {
                        &self.art_blend_translucent
                    } else {
                        &self.art_blend_depth
                    },
                );
                pass.draw_indexed(0..base_glass, 0, 0..1);
                // 4. Front faces of die-cut standee acrylic slab
                pass.set_pipeline(&self.glass[1]);
                if slab_glass < end {
                    pass.draw_indexed(slab_glass..end, 0, 0..1);
                }
                // 5. Front faces of neutral clear oval base & socket
                if base_glass < slab_glass {
                    pass.draw_indexed(base_glass..slab_glass, 0, 0..1);
                }
            } else {
                pass.set_pipeline(&self.opaque);
                pass.draw_indexed(0..end, 0, 0..1);
            }
        }
        encoder.copy_texture_to_buffer(
            t.color.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &t.readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(t.stride),
                    rows_per_image: Some(out_height),
                },
            },
            t.color.size(),
        );
        let submission = queue.submit([encoder.finish()]);
        let slice = t.readback.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |res| {
            let _ = tx.send(res);
        });
        if let Err(e) = device.poll(wgpu::PollType::Wait {
            submission_index: submission,
            timeout: None,
        }) {
            t.readback.unmap();
            return Err(e.to_string());
        }
        rx.recv()
            .map_err(|e| e.to_string())?
            .map_err(|e| e.to_string())?;
        {
            let mapped = slice.get_mapped_range().map_err(|e| {
                t.readback.unmap();
                e.to_string()
            })?;
            out_rgba.clear();
            out_rgba.reserve(out_width as usize * out_height as usize * 4);
            for row in mapped.chunks_exact(t.stride as usize) {
                out_rgba.extend_from_slice(&row[..out_width as usize * 4]);
            }
        }
        t.readback.unmap();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use PrintMockup3dPreset::*;
    const PRESETS: [PrintMockup3dPreset; 4] = [RoundBadge, HeartBadge, BookCover, AcrylicStandee];
    #[test]
    fn mesh_integrity() {
        for preset in PRESETS {
            let mesh = build_mockup_mesh(preset, 8.);
            assert!(!mesh.vertices.is_empty() && !mesh.indices.is_empty());
            assert_eq!(mesh.indices.len() % 3, 0);
            assert_eq!(mesh.glass_start % 3, 0);
            assert_eq!(
                mesh.glass_start < mesh.indices.len() as u32,
                preset == AcrylicStandee
            );
            for v in &mesh.vertices {
                assert!(v.position.iter().chain(&v.uv).all(|x| x.is_finite()));
                assert!((v.normal.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-5);
            }
            for (i, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
                let [a, b, c] = tri.map(|k| mesh.vertices[k as usize]);
                assert_eq!(a.material, b.material);
                assert_eq!(a.material, c.material);
                assert_eq!(
                    a.material == 4 || a.material == 6,
                    i * 3 >= mesh.glass_start as usize
                );
                let [p, q, r] = [a, b, c].map(|v| v.position.map(f64::from));
                let face = cross(diff(q, p), diff(r, p));
                assert!(face.iter().any(|&x| x != 0.), "{preset:?} triangle {i}");
                let normal: Point =
                    std::array::from_fn(|k| (a.normal[k] + b.normal[k] + c.normal[k]) as f64 / 3.);
                let dot = (0..3).map(|k| face[k] * normal[k]).sum::<f64>();
                assert!(dot > -1e-4, "{preset:?} triangle {i} dot {dot}");
            }
        }
    }
    #[test]
    fn mapping() {
        assert_eq!(PrintMockup3dPreset::from_print_template(None), RoundBadge);
        for (id, preset) in [
            "badge_58_circle",
            "badge_57x52_heart",
            "book_b5_cover_spread",
            "acrylic_standee_15cm",
        ]
        .into_iter()
        .zip(PRESETS)
        {
            let template = saier_scene::builtin_print_templates()
                .iter()
                .find(|p| p.spec.id == id)
                .unwrap();
            assert_eq!(
                PrintMockup3dPreset::from_print_template(Some(&template.spec)),
                preset
            );
            assert_eq!(PrintMockup3dPreset::from_wire(id), preset);
            assert_eq!(PrintMockup3dPreset::from_wire(preset.as_str()), preset);
        }
        use PrintMockup3dFinish::*;
        for finish in [Glossy, Foil, Glitter, Holo] {
            assert_eq!(PrintMockup3dFinish::from_wire(finish.as_str()), finish);
        }
    }
    #[test]
    fn spine_thickness() {
        let depth = |mm| {
            build_mockup_mesh(BookCover, mm)
                .vertices
                .iter()
                .map(|v| v.position[2].abs())
                .fold(0., f32::max)
        };
        assert!((depth(20.) / depth(2.) - 10.).abs() < 1e-5);
        assert_eq!(depth(2.), depth(2.24));
        assert_eq!(depth(20.), depth(25.));
    }
    #[test]
    fn mask_and_proof() {
        let mut ink = [
            0, 0, 0, 255, 255, 218, 20, 255, 255, 255, 255, 0, 255, 0, 0, 128,
        ];
        let mask = synthesize_foil_mask_rgba(&ink, 2, BookCover);
        assert_eq!(mask[0], 0);
        assert!(mask[4] > 100);
        assert_eq!(mask[8], 0);
        apply_soft_proof_rgba(&mut ink);
        assert_eq!(ink[0], 13);
        assert_eq!(&ink[8..12], &[255, 255, 255, 0]);
        assert!(ink[12] < 255 && ink[13] > 0);
        assert_eq!(ink[15], 128);
        for preset in [HeartBadge, RoundBadge] {
            let rim = synthesize_foil_mask_rgba(&[0, 0, 0, 255].repeat(256 * 256), 256, preset);
            assert!(rim.as_chunks::<4>().0.iter().any(|p| p[0] > 100));
            assert_eq!(rim[(128 * 256 + 128) * 4], 0);
        }
    }
    #[test]
    fn front_registration_and_fit() {
        let strip = [255, 0, 0, 255, 0, 0, 255, 255];
        let sheet = fit(&strip, 2, 1, 4, true, false);
        assert_eq!(&sheet[..16], &[0; 16]);
        assert_eq!(&sheet[16..20], &strip[..4]);
        assert_eq!(&sheet[44..48], &strip[4..]);
        assert_eq!(&sheet[48..], &[0; 16]);
        assert_eq!(fit(&[0; 4], 1, 1, 1, false, true), [248, 246, 240, 255]);
        let mesh = build_mockup_mesh(RoundBadge, 0.);
        let frame = Frame::new(Default::default(), &mesh.vertices, 1.);
        for v in mesh.vertices.iter().filter(|v| v.material == 0) {
            let [x, y, z] = v.position;
            let w = 1. - z / 6.;
            let screen_x = x * frame.frame[0] / w;
            let row_offset = -y * frame.frame[1] / w;
            let [u, v] = v.uv;
            assert!(screen_x * (u - 0.5) >= -1e-6);
            assert!(row_offset * ((1. - v) - 0.5) >= -1e-6);
            assert!((0.0..1.).contains(&(0.5 - z * 0.125 / w)));
        }
    }

    #[test]
    fn validate_shader() {
        use wgpu::naga::{
            front::wgsl,
            valid::{Capabilities, ValidationFlags, Validator},
        };
        let source = include_str!("shaders/print_mockup_3d.wgsl");
        let module =
            wgsl::parse_str(source).unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        let _info = Validator::new(ValidationFlags::all(), Capabilities::empty())
            .validate(&module)
            .unwrap_or_else(|e| panic!("{}", e.emit_to_string(source)));
        let frame = module
            .types
            .iter()
            .find(|(_, ty)| ty.name.as_deref() == Some("Frame"))
            .unwrap()
            .0;
        let wgpu::naga::TypeInner::Struct { span, .. } = module.types[frame].inner else {
            panic!("expected Frame struct")
        };
        assert_eq!(span as usize, std::mem::size_of::<Frame>());
        #[cfg(target_os = "macos")]
        {
            let (_, translation) = wgpu::naga::back::msl::write_string(
                &module,
                &_info,
                &Default::default(),
                &Default::default(),
            )
            .unwrap();
            assert!(translation.entry_point_names.iter().all(Result::is_ok));
        }
    }
    #[test]
    fn die_cut_contour_and_triangulation() {
        let mut rgba = vec![0u8; 128 * 128 * 4];
        for y in 20..108 {
            for x in 28..62 {
                rgba[(y * 128 + x) * 4 + 3] = 255;
            }
        }
        for y in 76..108 {
            for x in 28..100 {
                rgba[(y * 128 + x) * 4 + 3] = 255;
            }
        }
        let contour = extract_die_cut_contour(&rgba, 128, 128, 0.05, true).unwrap();
        assert!(contour.points_norm.len() >= 24);
        assert!(contour.points_norm.iter().any(|&[_, y]| y > 1.0));
        assert!((0.32..=0.68).contains(&contour.tab_center_x_norm));

        let mesh = build_mockup_mesh_with_contour(AcrylicStandee, 0., Some(&contour));
        assert!(!mesh.vertices.is_empty() && mesh.glass_start < mesh.indices.len() as u32);
        for v in &mesh.vertices {
            assert!(v.position.iter().chain(&v.uv).all(|x| x.is_finite()));
            assert!((v.normal.iter().map(|x| x * x).sum::<f32>() - 1.).abs() < 1e-5);
        }
        for (i, tri) in mesh.indices.as_chunks::<3>().0.iter().enumerate() {
            let [a, b, c] = tri.map(|k| mesh.vertices[k as usize]);
            assert_eq!(
                a.material == 4 || a.material == 6,
                i * 3 >= mesh.glass_start as usize
            );
            let [p, q, r] = [a, b, c].map(|v| v.position.map(f64::from));
            let face = cross(diff(q, p), diff(r, p));
            assert!(face.iter().any(|&x| x != 0.), "die_cut triangle {i}");
            let normal: Point =
                std::array::from_fn(|k| (a.normal[k] + b.normal[k] + c.normal[k]) as f64 / 3.);
            let dot = (0..3).map(|k| face[k] * normal[k]).sum::<f64>();
            assert!(dot > -1e-4, "die_cut triangle {i} dot {dot}");
        }

        // Thin adjacent strands + socket fit regression across 2mm, 3.5mm, 8mm margins
        let mut thin = vec![0u8; 128 * 128 * 4];
        for y in 85..111 {
            for x in 6..122 {
                thin[(y * 128 + x) * 4 + 3] = 255;
            }
        }
        for y in 6..86 {
            thin[(y * 128 + 9) * 4 + 3] = 255;
            thin[(y * 128 + 15) * 4 + 3] = 255;
        }
        for margin_mm in [2.0_f32, 3.5, 8.0] {
            let c = extract_die_cut_contour(&thin, 128, 128, margin_mm / 150., true).unwrap();
            assert!(!polygon_has_self_intersection(&c.points_norm));
            let tab_x = (c.tab_center_x_norm - 0.5) * 1.12;
            assert!(tab_x.abs() <= STANDEE_TAB_MAX_CENTER_X + 1e-6);
            let min_y = c
                .points_norm
                .iter()
                .map(|&[_, v]| 0.85 * (1. - 2. * v) + 0.055)
                .fold(f64::INFINITY, f64::min);
            assert!(
                min_y >= STANDEE_SOCKET_FLOOR_Y,
                "margin {margin_mm}: min_y={min_y}"
            );
            let m = build_mockup_mesh_with_contour(AcrylicStandee, 0., Some(&c));
            assert!(
                m.slab_glass_start > m.glass_start && m.slab_glass_start < m.indices.len() as u32
            );
        }

        // Reject bowtie self-intersection explicitly
        let bowtie = [[0., 0.], [1., 1.], [1., 0.], [0., 1.]];
        assert!(polygon_has_self_intersection(&bowtie));
        assert!(triangulate_simple_polygon_2d(&bowtie).is_empty());

        // Concave 5-point star triangulation
        let star: Vec<Pair> = (0..10)
            .map(|i| {
                let a = i as f64 / 10. * TAU;
                let r = if i % 2 == 0 { 1. } else { 0.42 };
                [a.cos() * r, a.sin() * r]
            })
            .collect();
        let tris = triangulate_simple_polygon_2d(&star);
        assert!(validate_triangulation(&star, &tris));
    }

    #[test]
    fn gpu_readback() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let Ok(adapter) = pollster::block_on(instance.request_adapter(&Default::default())) else {
            eprintln!("No GPU adapter, skipping mockup readback");
            return;
        };
        let (device, queue) =
            pollster::block_on(adapter.request_device(&Default::default())).unwrap();
        let mut renderer = PrintMockup3dRenderer::new(&device);
        let art = [
            255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 255,
        ];
        let mut out = Vec::new();
        use PrintMockup3dFinish::*;
        for (preset, finish) in PRESETS.into_iter().zip([Glossy, Foil, Glitter, Holo]) {
            renderer.upload_artwork(&device, &queue, 1, 2, 2, &art, None, preset, false);
            let mut params = PrintMockup3dParams {
                preset,
                finish,
                ..Default::default()
            };
            renderer
                .render_to_rgba(&device, &queue, params, 129, 129, &mut out)
                .unwrap();
            assert_eq!(out.len(), 129 * 129 * 4);
            assert!(out.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
            if preset == RoundBadge {
                for (x, y, channel) in [(38, 38, 0), (90, 38, 1), (38, 90, 2)] {
                    let i = (y * 129 + x) * 4;
                    let rgb = &out[i..i + 3];
                    assert!(
                        rgb[channel] > rgb[(channel + 1) % 3].saturating_add(50)
                            && rgb[channel] > rgb[(channel + 2) % 3].saturating_add(50),
                        "{x},{y}: {rgb:?}"
                    );
                }
            }
            params.yaw = 2.9;
            params.pitch = 0.2;
            params.dark_mode = true;
            renderer
                .render_to_rgba(&device, &queue, params, 129, 129, &mut out)
                .unwrap();
            assert!(out[0] < 32);
            assert!(out[(64 * 129 + 64) * 4..][..3].iter().any(|&v| v > 60));
            if preset == AcrylicStandee {
                // Verify all 3 acrylic print modes & glare toggle with transparent L-shape
                let mut l_art = vec![0u8; 64 * 64 * 4];
                for y in 10..56 {
                    for x in 14..32 {
                        let i = (y * 64 + x) * 4;
                        l_art[i..i + 4].copy_from_slice(&[230, 80, 140, 255]);
                    }
                }
                for y in 40..56 {
                    for x in 14..50 {
                        let i = (y * 64 + x) * 4;
                        l_art[i..i + 4].copy_from_slice(&[60, 150, 240, 255]);
                    }
                }
                renderer.upload_artwork(&device, &queue, 2, 64, 64, &l_art, None, preset, false);
                for mode in [
                    AcrylicPrintMode::DoubleSided,
                    AcrylicPrintMode::WhiteBack,
                    AcrylicPrintMode::Translucent,
                ] {
                    params.acrylic_print_mode = mode;
                    params.acrylic_glare = mode != AcrylicPrintMode::WhiteBack;
                    renderer
                        .render_to_rgba(&device, &queue, params, 129, 129, &mut out)
                        .unwrap();
                    assert!(out.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
                }

                // Front vs back vivid red color fidelity regression (DoubleSided, Glossy & Holo)
                let mut red_sq = vec![0u8; 64 * 64 * 4];
                for y in 24..40 {
                    for x in 24..40 {
                        let i = (y * 64 + x) * 4;
                        red_sq[i..i + 4].copy_from_slice(&[226, 62, 54, 255]);
                    }
                }
                renderer.upload_artwork(&device, &queue, 3, 64, 64, &red_sq, None, preset, false);
                for test_finish in [Glossy, Holo] {
                    let mut sample_center = |yaw: f32| -> [u8; 3] {
                        let p = PrintMockup3dParams {
                            preset,
                            finish: test_finish,
                            yaw,
                            pitch: 0.14,
                            dark_mode: true,
                            acrylic_print_mode: AcrylicPrintMode::DoubleSided,
                            acrylic_glare: true,
                            ..Default::default()
                        };
                        renderer
                            .render_to_rgba(&device, &queue, p, 129, 129, &mut out)
                            .unwrap();
                        let i = (64 * 129 + 64) * 4;
                        [out[i], out[i + 1], out[i + 2]]
                    };
                    let front = sample_center(-0.44);
                    let back = sample_center(-0.44 + std::f32::consts::PI);
                    assert!(
                        front[0] > front[1].saturating_add(60)
                            && front[0] > front[2].saturating_add(60),
                        "{test_finish:?} front not vivid red: {front:?}"
                    );
                    assert!(
                        back[0] > back[1].saturating_add(60)
                            && back[0] > back[2].saturating_add(60),
                        "{test_finish:?} back not vivid red: {back:?}"
                    );
                    assert!(
                        (front[0] as i16 - back[0] as i16).abs() <= 24,
                        "{test_finish:?} front/back red drift: front={front:?}, back={back:?}"
                    );
                }
            }
        }
    }
}
