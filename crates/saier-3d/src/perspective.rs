use serde::{Deserialize, Serialize};

use crate::math::{Mat3, Vec3};

/// Camera intrinsics and world-to-camera pose shared between Blender Z-up and Saier Y-up viewports.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct CameraSpec {
    pub focal_length_mm: f32,
    pub sensor_width_mm: f32,
    pub sensor_height_mm: f32,
    pub location: [f32; 3],
    /// Camera-to-world 3x3 rotation matrix whose columns are `[cam_right, cam_up, cam_back]`
    /// (standard Blender / OpenGL camera convention looking down `-Z`).
    pub rotation_3x3: [[f32; 3]; 3],
    pub z_up: bool,
    pub ortho: bool,
}

impl Default for CameraSpec {
    fn default() -> Self {
        orbit_camera_spec(0.55, 0.25, 3.8, [0.0, 0.95, 0.0], 50.0)
    }
}

/// Builds a Y-up orbit [`CameraSpec`] looking at `target`.
#[must_use]
pub fn orbit_camera_spec(
    yaw_rad: f32,
    pitch_rad: f32,
    distance: f32,
    target: [f32; 3],
    focal_length_mm: f32,
) -> CameraSpec {
    let clamped_pitch = pitch_rad.clamp(-1.45, 1.45);
    let (sp, cp) = clamped_pitch.sin_cos();
    let (sy, cy) = yaw_rad.sin_cos();
    let dist = distance.max(0.4);
    let t = Vec3::from_array(target);
    let offset = Vec3::new(cp * sy * dist, sp * dist, cp * cy * dist);
    let eye = t.add(offset);

    let fwd = t.sub(eye).normalized();
    let world_up = Vec3::Y;
    let right = fwd.cross(world_up).normalized();
    let right = if right.length_sq() < 1e-6 {
        Vec3::X
    } else {
        right
    };
    let up = right.cross(fwd).normalized();
    let back = fwd.scale(-1.0);
    let rot = Mat3::from_cols(right, up, back);

    CameraSpec {
        focal_length_mm: focal_length_mm.max(8.0),
        sensor_width_mm: 36.0,
        sensor_height_mm: 24.0,
        location: eye.to_array(),
        rotation_3x3: rot.m,
        z_up: false,
        ortho: false,
    }
}

/// A solved vanishing point in document pixel coordinates.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct VanishingPoint {
    pub axis: char,
    pub pos_doc: [f32; 2],
    pub in_front: bool,
    pub visible_in_canvas: bool,
}

/// Complete 1/2/3-point perspective guide ready to project onto the painting canvas.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PerspectiveGuide {
    pub horizon_segment: Option<([f32; 2], [f32; 2])>,
    pub vanishing_points: Vec<VanishingPoint>,
    /// `(axis, start_doc, end_doc)` clipped to `[0, canvas_w] x [0, canvas_h]`.
    pub rays: Vec<(char, [f32; 2], [f32; 2])>,
    pub focal_length_mm: f32,
    pub point_count: u8,
}

impl CameraSpec {
    #[must_use]
    pub fn focal_px(&self, canvas_w: u32, canvas_h: u32) -> f32 {
        let w = canvas_w.max(1) as f32;
        let h = canvas_h.max(1) as f32;
        if w >= h {
            (self.focal_length_mm / self.sensor_width_mm.max(1.0)) * w
        } else {
            (self.focal_length_mm / self.sensor_height_mm.max(1.0)) * h
        }
    }

    #[must_use]
    pub fn basis(&self) -> (Vec3, Vec3, Vec3) {
        let m = Mat3 {
            m: self.rotation_3x3,
        };
        let right = m.col(0).normalized();
        let up = m.col(1).normalized();
        let fwd = m.col(2).scale(-1.0).normalized();
        (right, up, fwd)
    }

    /// Projects a world-space point into `(doc_x, doc_y, depth_forward)`.
    #[must_use]
    pub fn project_world_point(
        &self,
        world_p: Vec3,
        canvas_w: u32,
        canvas_h: u32,
    ) -> Option<[f32; 3]> {
        let (right, up, fwd) = self.basis();
        let rel = world_p.sub(Vec3::from_array(self.location));
        let cx = rel.dot(right);
        let cy = rel.dot(up);
        let cz = rel.dot(fwd);
        if cz <= 0.02 {
            return None;
        }
        let w = canvas_w.max(1) as f32;
        let h = canvas_h.max(1) as f32;
        let f_px = self.focal_px(canvas_w, canvas_h);
        Some([w * 0.5 + f_px * (cx / cz), h * 0.5 - f_px * (cy / cz), cz])
    }
}

/// Solves horizon line, 1/2/3-point vanishing points, and clipped convergence rays in document space.
#[must_use]
pub fn compute_perspective_guide(
    camera: &CameraSpec,
    canvas_w: u32,
    canvas_h: u32,
) -> PerspectiveGuide {
    let w = canvas_w.max(1) as f32;
    let h = canvas_h.max(1) as f32;
    let f_px = camera.focal_px(canvas_w, canvas_h);
    let (right, up, fwd) = camera.basis();

    if camera.ortho {
        return PerspectiveGuide {
            horizon_segment: Some(([0.0, h * 0.5], [w, h * 0.5])),
            vanishing_points: Vec::new(),
            rays: Vec::new(),
            focal_length_mm: camera.focal_length_mm,
            point_count: 0,
        };
    }

    let world_up = if camera.z_up { Vec3::Z } else { Vec3::Y };
    // Horizon line: all rays perpendicular to world_up satisfy dot(p_cam, n_cam) = 0,
    // where p_cam = ((u - W/2)/f_px, -(v - H/2)/f_px, 1).
    let nx = world_up.dot(right);
    let ny = world_up.dot(up);
    let nz = world_up.dot(fwd);
    let horizon_segment = clip_line_equation(
        nx / f_px,
        -ny / f_px,
        nz - (nx * (w * 0.5) - ny * (h * 0.5)) / f_px,
        w,
        h,
    );

    let axes: [(char, Vec3); 3] = [('X', Vec3::X), ('Y', Vec3::Y), ('Z', Vec3::Z)];
    let mut vanishing_points = Vec::new();
    let mut rays = Vec::new();
    let mut finite_axes = 0u8;

    for (axis_name, dir_world) in axes {
        let cx = dir_world.dot(right);
        let cy = dir_world.dot(up);
        let cz = dir_world.dot(fwd);

        if cz.abs() <= 1e-3 {
            // Parallel to image plane (infinite VP): emit subtle parallel guide lines when
            // aligned with vertical axis.
            let len_2d = (cx * cx + cy * cy).sqrt();
            if len_2d > 1e-4 {
                let dir_2d = [cx / len_2d, -cy / len_2d];
                let normal_2d = [-dir_2d[1], dir_2d[0]];
                let max_span = w.max(h);
                for step in [-0.36_f32, -0.18, 0.0, 0.18, 0.36] {
                    let anchor = [
                        w * 0.5 + normal_2d[0] * max_span * step,
                        h * 0.5 + normal_2d[1] * max_span * step,
                    ];
                    let a = [
                        anchor[0] - dir_2d[0] * max_span,
                        anchor[1] - dir_2d[1] * max_span,
                    ];
                    let b = [
                        anchor[0] + dir_2d[0] * max_span,
                        anchor[1] + dir_2d[1] * max_span,
                    ];
                    if let Some((ca, cb)) = clip_segment_rect(a, b, w, h) {
                        rays.push((axis_name, ca, cb));
                    }
                }
            }
            continue;
        }

        finite_axes = finite_axes.saturating_add(1);
        let in_front = cz > 0.0;
        let sign = if in_front { 1.0 } else { -1.0 };
        let vp_x = w * 0.5 + f_px * ((cx * sign) / (cz * sign));
        let vp_y = h * 0.5 - f_px * ((cy * sign) / (cz * sign));
        let visible_in_canvas = vp_x >= 0.0 && vp_x <= w && vp_y >= 0.0 && vp_y <= h;

        vanishing_points.push(VanishingPoint {
            axis: axis_name,
            pos_doc: [vp_x, vp_y],
            in_front,
            visible_in_canvas,
        });

        // Generate perspective fan rays converging toward the vanishing point, clipped to canvas.
        let to_center_x = w * 0.5 - vp_x;
        let to_center_y = h * 0.5 - vp_y;
        let dist_center = (to_center_x * to_center_x + to_center_y * to_center_y).sqrt();

        if dist_center < 24.0 {
            // 1-point center VP: emit full radial spokes around the canvas center.
            for idx in 0..12 {
                let ang = (idx as f32) * (std::f32::consts::TAU / 12.0);
                let (sa, ca) = ang.sin_cos();
                let far = [vp_x + ca * w.max(h) * 2.0, vp_y + sa * w.max(h) * 2.0];
                if let Some((p0, p1)) = clip_segment_rect([vp_x, vp_y], far, w, h) {
                    rays.push((axis_name, p0, p1));
                }
            }
        } else {
            let base_angle = to_center_y.atan2(to_center_x);
            let half_fov_span = ((w.hypot(h) * 0.55) / dist_center).atan().clamp(0.18, 1.35);
            let ray_count = 9;
            for idx in 0..ray_count {
                let t = (idx as f32) / ((ray_count - 1) as f32) * 2.0 - 1.0;
                let ang = base_angle + t * half_fov_span;
                let (sa, ca) = ang.sin_cos();
                let reach = dist_center + w.hypot(h);
                let far = [vp_x + ca * reach, vp_y + sa * reach];
                if let Some((p0, p1)) = clip_segment_rect([vp_x, vp_y], far, w, h) {
                    rays.push((axis_name, p0, p1));
                }
            }
        }
    }

    PerspectiveGuide {
        horizon_segment,
        vanishing_points,
        rays,
        focal_length_mm: camera.focal_length_mm,
        point_count: finite_axes.min(3),
    }
}

/// Clips line `a*x + b*y + c = 0` against `[0, w] x [0, h]`.
fn clip_line_equation(a: f32, b: f32, c: f32, w: f32, h: f32) -> Option<([f32; 2], [f32; 2])> {
    let norm = (a * a + b * b).sqrt();
    if norm <= 1e-8 {
        return None;
    }
    let dir = [-b / norm, a / norm];
    let p0 = if a.abs() > b.abs() {
        [-c / a, 0.0]
    } else {
        [0.0, -c / b]
    };
    let span = w.hypot(h) * 4.0;
    let p1 = [p0[0] - dir[0] * span, p0[1] - dir[1] * span];
    let p2 = [p0[0] + dir[0] * span, p0[1] + dir[1] * span];
    clip_segment_rect(p1, p2, w, h)
}

/// Liang-Barsky segment clip against `[0, w] x [0, h]`.
#[must_use]
pub fn clip_segment_rect(
    p0: [f32; 2],
    p1: [f32; 2],
    w: f32,
    h: f32,
) -> Option<([f32; 2], [f32; 2])> {
    let dx = p1[0] - p0[0];
    let dy = p1[1] - p0[1];
    let mut t0 = 0.0_f32;
    let mut t1 = 1.0_f32;

    let checks = [(-dx, p0[0]), (dx, w - p0[0]), (-dy, p0[1]), (dy, h - p0[1])];

    for (p, q) in checks {
        if p.abs() <= 1e-8 {
            if q < 0.0 {
                return None;
            }
        } else {
            let r = q / p;
            if p < 0.0 {
                if r > t1 {
                    return None;
                }
                t0 = t0.max(r);
            } else {
                if r < t0 {
                    return None;
                }
                t1 = t1.min(r);
            }
        }
    }

    if t1 < t0 {
        return None;
    }
    let a = [p0[0] + t0 * dx, p0[1] + t0 * dy];
    let b = [p0[0] + t1 * dx, p0[1] + t1 * dy];
    let len_sq = (b[0] - a[0]).powi(2) + (b[1] - a[1]).powi(2);
    if len_sq < 4.0 {
        return None;
    }
    Some((a, b))
}
