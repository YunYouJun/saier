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

/// Angles are in radians. Time is supplied by the caller for reproducible sparkles.
#[derive(Copy, Clone, Debug, PartialEq, Default)]
pub struct PrintMockup3dParams {
    pub preset: PrintMockup3dPreset,
    pub finish: PrintMockup3dFinish,
    pub yaw: f32,
    pub pitch: f32,
    pub spine_mm: f32,
    pub soft_proof: bool,
    pub dark_mode: bool,
    pub time_sec: f32,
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
    /// First transparent index, or the index count for opaque products.
    pub glass_start: u32,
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
    fn acrylic(&mut self) {
        for (mat, side) in [(5, -1.), (0, 1.)] {
            self.grid(
                mat,
                1,
                1,
                |u, v| {
                    [
                        0.56 * (2. * u - 1.),
                        0.85 * (2. * v - 1.) + 0.055,
                        side * 0.02,
                    ]
                },
                |_, u, v| [u, v],
                None,
            );
        }
        let slot = |v: f64| {
            let (s, x) = (TAU * v).sin_cos();
            let scale = 1. / x.abs().max(s.abs());
            [0.27 * x * scale, -0.049 * s * scale]
        };
        self.grid(
            1,
            1,
            128,
            |u, v| {
                let [x, z] = slot(v);
                [x, -0.905 + u * 0.027, z]
            },
            planar,
            None,
        );
        self.grid(
            1,
            1,
            1,
            |u, v| [(u - 0.5) * 0.54, -0.905, (0.5 - v) * 0.098],
            planar,
            None,
        );
        self.glass_start = self.indices.len() as u32;
        for base in [true, false] {
            let h: f64 = if base { 0.062 } else { 0.034 };
            let profile = [
                [0., h],
                [0.976, h],
                [1., h - 0.014],
                [1., 0.014 - h],
                [0.976, -h],
                [0., -h],
            ];
            for i in 1..profile.len() {
                let [a, b] = profile[i - 1];
                let [c, d] = profile[i];
                let face = |_: f64, _: f64| {
                    if base {
                        [0., b.signum(), 0.]
                    } else {
                        [0., 0., b.signum()]
                    }
                };
                self.grid(
                    4,
                    1,
                    128,
                    |u, v| {
                        let r = a + (c - a) * u;
                        let z = b + (d - b) * u;
                        let (sin, cos) = (TAU * v).sin_cos();
                        if base {
                            let [sx, sz] = if i == 1 { slot(v) } else { [0., 0.] };
                            [
                                sx * (1. - u) + 0.68 * r * cos,
                                z - 0.94,
                                sz * (1. - u) - 0.39 * r * sin,
                            ]
                        } else {
                            [
                                r * 0.608 * cos * (1. + 0.78 * sin * sin).sqrt(),
                                r * 0.932 * sin * (1. + 0.94 * cos * cos).sqrt() + 0.04,
                                z,
                            ]
                        }
                    },
                    planar,
                    if a * c == 0. { Some(&face) } else { None },
                );
            }
        }
    }
}

/// Tessellate a product, quantizing book thickness to half-millimeter steps.
pub fn build_mockup_mesh(preset: PrintMockup3dPreset, spine_mm: f32) -> MockupMesh {
    let mut mesh = MockupMesh::default();
    match preset {
        PrintMockup3dPreset::BookCover => mesh.cover(preset.half_mm(spine_mm) as f64 / 2.),
        PrintMockup3dPreset::AcrylicStandee => {
            mesh.acrylic();
            return mesh;
        }
        _ => mesh.badge(preset == PrintMockup3dPreset::HeartBadge),
    }
    mesh.glass_start = mesh.indices.len() as u32;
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
    padding: [u32; 3],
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
            padding: [0; 3],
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
    key: (PrintMockup3dPreset, u8),
    mesh: MockupMesh,
    vertices: wgpu::Buffer,
    indices: wgpu::Buffer,
}
impl Geometry {
    fn new(device: &wgpu::Device, key: (PrintMockup3dPreset, u8)) -> Self {
        let mesh = build_mockup_mesh(key.0, key.1 as f32 / 2.);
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
}

/// Reusable offscreen renderer. Use one device and queue for its lifetime.
pub struct PrintMockup3dRenderer {
    layout: wgpu::BindGroupLayout,
    sampler: wgpu::Sampler,
    uniforms: [wgpu::Buffer; 2],
    studio: wgpu::RenderPipeline,
    opaque: wgpu::RenderPipeline,
    double_sided: wgpu::RenderPipeline,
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
        let pipeline = |label, studio: bool, glass: bool, cull_mode| {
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
                        blend: glass.then_some(wgpu::BlendState::ALPHA_BLENDING),
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState {
                    cull_mode,
                    ..Default::default()
                },
                depth_stencil: (!studio).then_some(wgpu::DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(!glass),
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
            studio: pipeline("mockup studio", true, false, None),
            opaque: pipeline("mockup opaque", false, false, back),
            double_sided: pipeline("mockup printed layers", false, false, None),
            glass: [
                pipeline("mockup glass back", false, true, Some(wgpu::Face::Front)),
                pipeline("mockup glass front", false, true, back),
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
        self.artwork = Some(Artwork { key, groups });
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
        let key = (params.preset, params.preset.half_mm(params.spine_mm));
        if self.geometry.as_ref().is_none_or(|g| g.key != key) {
            self.geometry = Some(Geometry::new(device, key));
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
            let glass = g.mesh.glass_start;
            pass.set_pipeline(if glass < end {
                &self.double_sided
            } else {
                &self.opaque
            });
            pass.draw_indexed(0..glass, 0, 0..1);
            if glass < end {
                for pipeline in &self.glass {
                    pass.set_pipeline(pipeline);
                    pass.draw_indexed(glass..end, 0, 0..1);
                }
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
            submission_index: Some(submission),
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
                assert_eq!(a.material == 4, i * 3 >= mesh.glass_start as usize);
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
        }
    }
}
