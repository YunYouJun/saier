use serde::{Deserialize, Serialize};

use crate::math::Vec3;
use crate::mesh::Scene3D;
use crate::perspective::{
    compute_perspective_guide, orbit_camera_spec, CameraSpec, PerspectiveGuide,
};

/// Painter-oriented shading modes for built-in 3D reference models.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ShadingMode {
    #[default]
    Clay,
    CelToon,
    LineArt,
    Normal,
}

impl ShadingMode {
    pub const ALL: [Self; 4] = [Self::Clay, Self::CelToon, Self::LineArt, Self::Normal];
}

/// Camera, lighting, and shading parameters for [`render_reference_view`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Render3DConfig {
    pub width: u32,
    pub height: u32,
    pub yaw_rad: f32,
    pub pitch_rad: f32,
    pub distance: f32,
    pub target: [f32; 3],
    pub focal_length_mm: f32,
    pub light_azimuth_deg: f32,
    pub light_elevation_deg: f32,
    pub shading: ShadingMode,
    pub show_ground_grid: bool,
    pub line_sensitivity: f32,
}

impl Default for Render3DConfig {
    fn default() -> Self {
        Self {
            width: 256,
            height: 256,
            yaw_rad: 0.55,
            pitch_rad: 0.25,
            distance: 3.4,
            target: [0.0, 0.90, 0.0],
            focal_length_mm: 50.0,
            light_azimuth_deg: 38.0,
            light_elevation_deg: 48.0,
            shading: ShadingMode::Clay,
            show_ground_grid: true,
            line_sensitivity: 1.0,
        }
    }
}

/// Deterministic rendered image + aligned perspective guide output.
#[derive(Clone, Debug)]
pub struct Render3DOutput {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
    pub camera: CameraSpec,
    pub perspective: PerspectiveGuide,
}

#[derive(Copy, Clone)]
struct GBufferPixel {
    depth: f32,
    normal: [f32; 3],
    albedo: [f32; 3],
    hit: bool,
}

impl Default for GBufferPixel {
    fn default() -> Self {
        Self {
            depth: f32::INFINITY,
            normal: [0.0, 1.0, 0.0],
            albedo: [0.85, 0.85, 0.85],
            hit: false,
        }
    }
}

/// Renders `scene` into an sRGB RGBA8 buffer with transparent background plus aligned perspective data.
#[must_use]
pub fn render_reference_view(scene: &Scene3D, config: &Render3DConfig) -> Render3DOutput {
    let w = config.width.max(16);
    let h = config.height.max(16);
    let camera = orbit_camera_spec(
        config.yaw_rad,
        config.pitch_rad,
        config.distance,
        config.target,
        config.focal_length_mm,
    );
    let perspective = compute_perspective_guide(&camera, w, h);

    let mut gbuf = vec![GBufferPixel::default(); (w as usize) * (h as usize)];
    let (right, up, fwd) = camera.basis();
    let cam_loc = Vec3::from_array(camera.location);
    let f_px = camera.focal_px(w, h);
    let cx_screen = (w as f32) * 0.5;
    let cy_screen = (h as f32) * 0.5;

    for mesh in &scene.meshes {
        for &[i0, i1, i2] in &mesh.indices {
            let Some(v0) = mesh.vertices.get(i0) else {
                continue;
            };
            let Some(v1) = mesh.vertices.get(i1) else {
                continue;
            };
            let Some(v2) = mesh.vertices.get(i2) else {
                continue;
            };

            let c0 = world_to_cam(Vec3::from_array(v0.pos), cam_loc, right, up, fwd);
            let c1 = world_to_cam(Vec3::from_array(v1.pos), cam_loc, right, up, fwd);
            let c2 = world_to_cam(Vec3::from_array(v2.pos), cam_loc, right, up, fwd);

            if c0.z <= 0.08 || c1.z <= 0.08 || c2.z <= 0.08 {
                continue;
            }

            let p0 = [
                cx_screen + f_px * (c0.x / c0.z),
                cy_screen - f_px * (c0.y / c0.z),
                c0.z,
            ];
            let p1 = [
                cx_screen + f_px * (c1.x / c1.z),
                cy_screen - f_px * (c1.y / c1.z),
                c1.z,
            ];
            let p2 = [
                cx_screen + f_px * (c2.x / c2.z),
                cy_screen - f_px * (c2.y / c2.z),
                c2.z,
            ];

            let area = edge_fn(p0, p1, p2);
            if area.abs() <= 1e-5 {
                continue;
            }

            let min_x = p0[0].min(p1[0]).min(p2[0]).floor().max(0.0) as i32;
            let max_x = p0[0].max(p1[0]).max(p2[0]).ceil().min((w - 1) as f32) as i32;
            let min_y = p0[1].min(p1[1]).min(p2[1]).floor().max(0.0) as i32;
            let max_y = p0[1].max(p1[1]).max(p2[1]).ceil().min((h - 1) as f32) as i32;
            if min_x > max_x || min_y > max_y {
                continue;
            }

            let inv_area = 1.0 / area;
            let inv_z0 = 1.0 / p0[2];
            let inv_z1 = 1.0 / p1[2];
            let inv_z2 = 1.0 / p2[2];

            for py in min_y..=max_y {
                for px in min_x..=max_x {
                    let pt = [px as f32 + 0.5, py as f32 + 0.5, 0.0];
                    let w0 = edge_fn(p1, p2, pt) * inv_area;
                    let w1 = edge_fn(p2, p0, pt) * inv_area;
                    let w2 = edge_fn(p0, p1, pt) * inv_area;

                    // Accept both windings so external .obj/.glb assets with inverted winding still render cleanly.
                    if w0 < -1e-4 || w1 < -1e-4 || w2 < -1e-4 {
                        continue;
                    }

                    let inv_z = w0 * inv_z0 + w1 * inv_z1 + w2 * inv_z2;
                    if inv_z <= 1e-6 {
                        continue;
                    }
                    let depth = 1.0 / inv_z;
                    let idx = (py as usize) * (w as usize) + (px as usize);
                    if depth >= gbuf[idx].depth {
                        continue;
                    }

                    let bw0 = (w0 * inv_z0) * depth;
                    let bw1 = (w1 * inv_z1) * depth;
                    let bw2 = (w2 * inv_z2) * depth;

                    let nx = v0.normal[0] * bw0 + v1.normal[0] * bw1 + v2.normal[0] * bw2;
                    let ny = v0.normal[1] * bw0 + v1.normal[1] * bw1 + v2.normal[1] * bw2;
                    let nz = v0.normal[2] * bw0 + v1.normal[2] * bw1 + v2.normal[2] * bw2;
                    let n = Vec3::new(nx, ny, nz).normalized();

                    let albedo = [
                        v0.color[0] * bw0 + v1.color[0] * bw1 + v2.color[0] * bw2,
                        v0.color[1] * bw0 + v1.color[1] * bw1 + v2.color[1] * bw2,
                        v0.color[2] * bw0 + v1.color[2] * bw1 + v2.color[2] * bw2,
                    ];

                    gbuf[idx] = GBufferPixel {
                        depth,
                        normal: n.to_array(),
                        albedo,
                        hit: true,
                    };
                }
            }
        }
    }

    let az = config.light_azimuth_deg.to_radians();
    let el = config.light_elevation_deg.clamp(-20.0, 88.0).to_radians();
    let light_dir = Vec3::new(el.cos() * az.sin(), el.sin(), el.cos() * az.cos()).normalized();

    let mut rgba = vec![0u8; (w as usize) * (h as usize) * 4];

    if config.show_ground_grid && config.shading != ShadingMode::LineArt {
        draw_ground_grid(&mut rgba, &gbuf, w, h, &camera);
    }

    for y in 0..h {
        for x in 0..w {
            let idx = (y as usize) * (w as usize) + (x as usize);
            let px = gbuf[idx];

            match config.shading {
                ShadingMode::LineArt => {
                    let edge = compute_edge_strength(&gbuf, w, h, x, y, config.line_sensitivity);
                    if edge > 0.04 {
                        let a = (edge.clamp(0.0, 1.0) * 255.0).round() as u8;
                        let out = idx * 4;
                        rgba[out] = 20;
                        rgba[out + 1] = 24;
                        rgba[out + 2] = 32;
                        rgba[out + 3] = a;
                    }
                }
                ShadingMode::Clay => {
                    if !px.hit {
                        continue;
                    }
                    let n = Vec3::from_array(px.normal);
                    let ndl = n.dot(light_dir).max(0.0);
                    let hemi = 0.5 + 0.5 * n.y;
                    let rim = (1.0 - n.dot(fwd.scale(-1.0)).abs()).powf(2.4) * 0.20;
                    let shade = (0.28 + 0.56 * ndl + 0.14 * hemi + rim).clamp(0.0, 1.0);
                    let out = idx * 4;
                    rgba[out] = (px.albedo[0] * shade * 255.0).clamp(0.0, 255.0) as u8;
                    rgba[out + 1] = (px.albedo[1] * shade * 255.0).clamp(0.0, 255.0) as u8;
                    rgba[out + 2] = (px.albedo[2] * shade * 255.0).clamp(0.0, 255.0) as u8;
                    rgba[out + 3] = 255;
                }
                ShadingMode::CelToon => {
                    if !px.hit {
                        continue;
                    }
                    let n = Vec3::from_array(px.normal);
                    let ndl = n.dot(light_dir);
                    let edge = compute_edge_strength(&gbuf, w, h, x, y, 0.85);
                    let band = if ndl > 0.62 {
                        1.02
                    } else if ndl > 0.12 {
                        0.84
                    } else {
                        0.48
                    };
                    let ink_mul = 1.0 - edge.clamp(0.0, 0.88);
                    let out = idx * 4;
                    rgba[out] = (px.albedo[0] * band * ink_mul * 255.0).clamp(0.0, 255.0) as u8;
                    rgba[out + 1] = (px.albedo[1] * band * ink_mul * 255.0).clamp(0.0, 255.0) as u8;
                    rgba[out + 2] =
                        (px.albedo[2] * (band + 0.04) * ink_mul * 255.0).clamp(0.0, 255.0) as u8;
                    rgba[out + 3] = 255;
                }
                ShadingMode::Normal => {
                    if !px.hit {
                        continue;
                    }
                    let out = idx * 4;
                    rgba[out] = ((px.normal[0] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                    rgba[out + 1] = ((px.normal[1] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                    rgba[out + 2] = ((px.normal[2] * 0.5 + 0.5).clamp(0.0, 1.0) * 255.0) as u8;
                    rgba[out + 3] = 255;
                }
            }
        }
    }

    Render3DOutput {
        rgba,
        width: w,
        height: h,
        camera,
        perspective,
    }
}

fn world_to_cam(p: Vec3, cam_loc: Vec3, right: Vec3, up: Vec3, fwd: Vec3) -> Vec3 {
    let d = p.sub(cam_loc);
    Vec3::new(d.dot(right), d.dot(up), d.dot(fwd))
}

fn edge_fn(a: [f32; 3], b: [f32; 3], c: [f32; 3]) -> f32 {
    (c[0] - a[0]) * (b[1] - a[1]) - (c[1] - a[1]) * (b[0] - a[0])
}

fn compute_edge_strength(
    gbuf: &[GBufferPixel],
    w: u32,
    h: u32,
    x: u32,
    y: u32,
    sensitivity: f32,
) -> f32 {
    let idx = (y as usize) * (w as usize) + (x as usize);
    let c = gbuf[idx];
    let left = gbuf[(y as usize) * (w as usize) + (x.saturating_sub(1) as usize)];
    let right = gbuf[(y as usize) * (w as usize) + ((x + 1).min(w - 1) as usize)];
    let up = gbuf[(y.saturating_sub(1) as usize) * (w as usize) + (x as usize)];
    let down = gbuf[((y + 1).min(h - 1) as usize) * (w as usize) + (x as usize)];

    let hit_count = u8::from(c.hit)
        + u8::from(left.hit)
        + u8::from(right.hit)
        + u8::from(up.hit)
        + u8::from(down.hit);
    if hit_count == 0 {
        return 0.0;
    }
    if c.hit && hit_count < 5 {
        // Silhouette boundary
        return 0.96;
    }
    if !c.hit {
        return 0.0;
    }

    let nc = Vec3::from_array(c.normal);
    let min_ndot = [left, right, up, down]
        .into_iter()
        .filter(|n| n.hit)
        .map(|n| nc.dot(Vec3::from_array(n.normal)))
        .fold(1.0_f32, f32::min);
    let normal_edge = ((0.82 - min_ndot) * 2.4 * sensitivity).clamp(0.0, 1.0);

    let max_d_diff = [left, right, up, down]
        .into_iter()
        .filter(|n| n.hit)
        .map(|n| (c.depth - n.depth).abs() / c.depth.max(0.2))
        .fold(0.0_f32, f32::max);
    let depth_edge = ((max_d_diff - 0.04) * 5.0 * sensitivity).clamp(0.0, 1.0);

    normal_edge.max(depth_edge)
}

fn draw_ground_grid(rgba: &mut [u8], gbuf: &[GBufferPixel], w: u32, h: u32, camera: &CameraSpec) {
    let steps = -4..=4;
    for i in steps.clone() {
        let coord = (i as f32) * 0.5;
        let color = if i == 0 {
            [70, 145, 210, 120]
        } else {
            [135, 145, 160, 75]
        };
        draw_world_segment(
            rgba,
            gbuf,
            w,
            h,
            camera,
            Vec3::new(coord, 0.0, -2.0),
            Vec3::new(coord, 0.0, 2.0),
            color,
        );
        let z_color = if i == 0 {
            [210, 95, 95, 120]
        } else {
            [135, 145, 160, 75]
        };
        draw_world_segment(
            rgba,
            gbuf,
            w,
            h,
            camera,
            Vec3::new(-2.0, 0.0, coord),
            Vec3::new(2.0, 0.0, coord),
            z_color,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_world_segment(
    rgba: &mut [u8],
    gbuf: &[GBufferPixel],
    w: u32,
    h: u32,
    camera: &CameraSpec,
    a: Vec3,
    b: Vec3,
    color: [u8; 4],
) {
    let sub = 16usize;
    for s in 0..sub {
        let t0 = (s as f32) / (sub as f32);
        let t1 = ((s + 1) as f32) / (sub as f32);
        let Some(p0) = camera.project_world_point(a.lerp(b, t0), w, h) else {
            continue;
        };
        let Some(p1) = camera.project_world_point(a.lerp(b, t1), w, h) else {
            continue;
        };
        let dist = ((p1[0] - p0[0]).powi(2) + (p1[1] - p0[1]).powi(2)).sqrt();
        let px_steps = dist.ceil().clamp(1.0, 256.0) as usize;
        for step in 0..=px_steps {
            let u = (step as f32) / (px_steps as f32);
            let x = (p0[0] + (p1[0] - p0[0]) * u).round() as i32;
            let y = (p0[1] + (p1[1] - p0[1]) * u).round() as i32;
            let d = p0[2] + (p1[2] - p0[2]) * u;
            if x >= 0 && y >= 0 && x < w as i32 && y < h as i32 {
                let idx = (y as usize) * (w as usize) + (x as usize);
                if d < gbuf[idx].depth {
                    let out = idx * 4;
                    rgba[out] = color[0];
                    rgba[out + 1] = color[1];
                    rgba[out + 2] = color[2];
                    rgba[out + 3] = rgba[out + 3].max(color[3]);
                }
            }
        }
    }
}
