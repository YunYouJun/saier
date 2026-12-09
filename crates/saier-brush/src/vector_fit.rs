use serde::{Deserialize, Serialize};

use saier_scene::VectorPoint;

/// Pressure profile synthesized along a fitted AI or vector curve.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind")]
pub enum PressureEnvelope {
    Constant,
    TaperBoth { min_end: f32 },
    TaperIn { min_start: f32 },
    TaperOut { min_end: f32 },
}

impl PressureEnvelope {
    /// Evaluates pressure in `[0.0, 1.0]` at normalized arc parameter `u in [0.0, 1.0]`.
    #[must_use]
    pub fn evaluate(self, u: f32) -> f32 {
        let t = u.clamp(0.0, 1.0);
        match self {
            Self::Constant => 1.0,
            Self::TaperBoth { min_end } => {
                let min_v = min_end.clamp(0.0, 1.0);
                let arch = (std::f32::consts::PI * t).sin().max(0.0).powf(0.65);
                min_v + (1.0 - min_v) * arch
            }
            Self::TaperIn { min_start } => {
                let min_v = min_start.clamp(0.0, 1.0);
                let ramp = (t * 2.5).min(1.0);
                min_v + (1.0 - min_v) * ramp
            }
            Self::TaperOut { min_end } => {
                let min_v = min_end.clamp(0.0, 1.0);
                let ramp = ((1.0 - t) * 2.5).min(1.0);
                min_v + (1.0 - min_v) * ramp
            }
        }
    }
}

/// Fits a centripetal-like Catmull-Rom spline through compact `control_points`
/// and samples dense [`VectorPoint`]s with synthesized pressure dynamics.
#[must_use]
pub fn sample_catmull_rom(
    control_points: &[[f32; 2]],
    subdivisions_per_segment: usize,
    envelope: PressureEnvelope,
) -> Vec<VectorPoint> {
    sample_catmull_rom_with_closed(control_points, subdivisions_per_segment, envelope, false)
}

/// Fits an open or periodically closed Catmull-Rom spline through compact `control_points`
/// and samples dense [`VectorPoint`]s with either explicit `keypoint_pressures` or a
/// synthesized [`PressureEnvelope`].
///
/// When `keypoint_pressures` is non-empty, each segment smoothly Hermite-interpolates
/// between the start and end keypoint pressures (clamped to `[0.0, 1.0]`), taking precedence
/// over `envelope`. When `None` or empty, behaves identically to
/// [`sample_catmull_rom_with_closed`].
#[must_use]
pub fn sample_catmull_rom_with_pressures(
    control_points: &[[f32; 2]],
    keypoint_pressures: Option<&[f32]>,
    subdivisions_per_segment: usize,
    envelope: PressureEnvelope,
    closed: bool,
) -> Vec<VectorPoint> {
    let Some(pressures) = keypoint_pressures.filter(|p| !p.is_empty()) else {
        return sample_catmull_rom_with_closed(
            control_points,
            subdivisions_per_segment,
            envelope,
            closed,
        );
    };
    if control_points.is_empty() {
        return Vec::new();
    }
    let pressure_at = |idx: usize| -> f32 {
        pressures
            .get(idx)
            .copied()
            .unwrap_or_else(|| *pressures.last().unwrap_or(&1.0))
            .clamp(0.0, 1.0)
    };
    if control_points.len() == 1 {
        return vec![VectorPoint {
            x: control_points[0][0],
            y: control_points[0][1],
            pressure: pressure_at(0),
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        }];
    }

    let n = control_points.len();
    let (subs, cap) = bounded_subdivisions_and_cap(n, closed, subdivisions_per_segment);
    if closed && n >= 3 {
        let mut pts = Vec::with_capacity(cap);
        for seg in 0..n {
            let p0 = control_points[(seg + n - 1) % n];
            let p1 = control_points[seg];
            let p2 = control_points[(seg + 1) % n];
            let p3 = control_points[(seg + 2) % n];
            let pr1 = pressure_at(seg);
            let pr2 = pressure_at((seg + 1) % n);
            let start_step = usize::from(seg > 0);
            for step in start_step..=subs {
                if pts.len() >= MAX_SPLINE_SAMPLES {
                    return pts;
                }
                let t = (step as f32) / (subs as f32);
                let [x, y] = catmull_rom_point(p0, p1, p2, p3, t);
                let smooth_t = t * t * (3.0 - 2.0 * t);
                let pressure = (pr1 + (pr2 - pr1) * smooth_t).clamp(0.0, 1.0);
                pts.push(VectorPoint {
                    x,
                    y,
                    pressure,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                });
            }
        }
        pts
    } else {
        let mut pts = Vec::with_capacity(cap);
        for seg in 0..(n - 1) {
            let p0 = if seg == 0 {
                extrapolate(control_points[0], control_points[1])
            } else {
                control_points[seg - 1]
            };
            let p1 = control_points[seg];
            let p2 = control_points[seg + 1];
            let p3 = if seg + 2 < n {
                control_points[seg + 2]
            } else {
                extrapolate(control_points[n - 1], control_points[n - 2])
            };
            let pr1 = pressure_at(seg);
            let pr2 = pressure_at(seg + 1);
            let start_step = usize::from(seg > 0);
            for step in start_step..=subs {
                if pts.len() >= MAX_SPLINE_SAMPLES {
                    return pts;
                }
                let t = (step as f32) / (subs as f32);
                let [x, y] = catmull_rom_point(p0, p1, p2, p3, t);
                let smooth_t = t * t * (3.0 - 2.0 * t);
                let pressure = (pr1 + (pr2 - pr1) * smooth_t).clamp(0.0, 1.0);
                pts.push(VectorPoint {
                    x,
                    y,
                    pressure,
                    tilt_x: 0.0,
                    tilt_y: 0.0,
                    corner: false,
                });
            }
        }
        pts
    }
}

/// Fits an open or periodically closed Catmull-Rom spline through compact `control_points`
/// and samples dense [`VectorPoint`]s with synthesized pressure dynamics.
#[must_use]
pub fn sample_catmull_rom_with_closed(
    control_points: &[[f32; 2]],
    subdivisions_per_segment: usize,
    envelope: PressureEnvelope,
    closed: bool,
) -> Vec<VectorPoint> {
    if control_points.is_empty() {
        return Vec::new();
    }
    if control_points.len() == 1 {
        return vec![VectorPoint {
            x: control_points[0][0],
            y: control_points[0][1],
            pressure: envelope.evaluate(0.5),
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        }];
    }

    let n = control_points.len();
    let (subs, cap) = bounded_subdivisions_and_cap(n, closed, subdivisions_per_segment);
    let mut raw_xy = if closed && n >= 3 {
        let mut pts = Vec::with_capacity(cap);
        for seg in 0..n {
            let p0 = control_points[(seg + n - 1) % n];
            let p1 = control_points[seg];
            let p2 = control_points[(seg + 1) % n];
            let p3 = control_points[(seg + 2) % n];
            let start_step = usize::from(seg > 0);
            for step in start_step..=subs {
                if pts.len() >= MAX_SPLINE_SAMPLES {
                    break;
                }
                let t = (step as f32) / (subs as f32);
                pts.push(catmull_rom_point(p0, p1, p2, p3, t));
            }
        }
        pts
    } else {
        let mut pts = Vec::with_capacity(cap);
        for seg in 0..(n - 1) {
            let p0 = if seg == 0 {
                extrapolate(control_points[0], control_points[1])
            } else {
                control_points[seg - 1]
            };
            let p1 = control_points[seg];
            let p2 = control_points[seg + 1];
            let p3 = if seg + 2 < n {
                control_points[seg + 2]
            } else {
                extrapolate(control_points[n - 1], control_points[n - 2])
            };

            let start_step = usize::from(seg > 0);
            for step in start_step..=subs {
                if pts.len() >= MAX_SPLINE_SAMPLES {
                    break;
                }
                let t = (step as f32) / (subs as f32);
                pts.push(catmull_rom_point(p0, p1, p2, p3, t));
            }
        }
        pts
    };

    let total = raw_xy.len().max(2);
    raw_xy
        .drain(..)
        .enumerate()
        .map(|(idx, [x, y])| {
            let u = (idx as f32) / ((total - 1) as f32);
            VectorPoint {
                x,
                y,
                pressure: envelope.evaluate(u),
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
            }
        })
        .collect()
}

/// Samples a crisp open or closed polyline through `control_points` without Catmull-Rom rounding,
/// linearly interpolating points while applying explicit `keypoint_pressures` or `envelope`.
#[must_use]
pub fn sample_polyline_with_pressures(
    control_points: &[[f32; 2]],
    keypoint_pressures: Option<&[f32]>,
    subdivisions_per_segment: usize,
    envelope: PressureEnvelope,
    closed: bool,
) -> Vec<VectorPoint> {
    if control_points.is_empty() {
        return Vec::new();
    }
    let has_explicit = keypoint_pressures.is_some_and(|p| !p.is_empty());
    let pressure_at = |idx: usize| -> f32 {
        keypoint_pressures
            .and_then(|ps| ps.get(idx).copied().or_else(|| ps.last().copied()))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    };
    if control_points.len() == 1 {
        return vec![VectorPoint {
            x: control_points[0][0],
            y: control_points[0][1],
            pressure: if has_explicit {
                pressure_at(0)
            } else {
                envelope.evaluate(0.5)
            },
            tilt_x: 0.0,
            tilt_y: 0.0,
            corner: false,
        }];
    }

    let n = control_points.len();
    let (subs, cap) = bounded_subdivisions_and_cap(n, closed, subdivisions_per_segment.max(4));
    let seg_count = if closed && n >= 3 { n } else { n - 1 };
    let mut pts = Vec::with_capacity(cap);

    for seg in 0..seg_count {
        let i1 = seg;
        let i2 = (seg + 1) % n;
        let p1 = control_points[i1];
        let p2 = control_points[i2];
        let pr1 = pressure_at(i1);
        let pr2 = pressure_at(i2);
        let start_step = usize::from(seg > 0);
        for step in start_step..=subs {
            if pts.len() >= MAX_SPLINE_SAMPLES {
                return pts;
            }
            let t = (step as f32) / (subs as f32);
            let x = p1[0] + (p2[0] - p1[0]) * t;
            let y = p1[1] + (p2[1] - p1[1]) * t;
            let pressure = if has_explicit {
                let smooth_t = t * t * (3.0 - 2.0 * t);
                (pr1 + (pr2 - pr1) * smooth_t).clamp(0.0, 1.0)
            } else {
                1.0
            };
            pts.push(VectorPoint {
                x,
                y,
                pressure,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
            });
        }
    }

    if !has_explicit {
        let total = pts.len().max(2);
        for (idx, pt) in pts.iter_mut().enumerate() {
            let u = (idx as f32) / ((total - 1) as f32);
            pt.pressure = envelope.evaluate(u);
        }
    }
    pts
}

/// Fits a hybrid Catmull-Rom spline through `control_points` that breaks tangent continuity at any
/// keypoint index listed in `sharp_corners`, keeping sharp tips crisp while smoothly curving spans.
#[must_use]
pub fn sample_path_with_corners(
    control_points: &[[f32; 2]],
    sharp_corners: &[usize],
    keypoint_pressures: Option<&[f32]>,
    subdivisions_per_segment: usize,
    envelope: PressureEnvelope,
    closed: bool,
) -> Vec<VectorPoint> {
    if sharp_corners.is_empty() || control_points.len() < 3 {
        return sample_catmull_rom_with_pressures(
            control_points,
            keypoint_pressures,
            subdivisions_per_segment,
            envelope,
            closed,
        );
    }

    let n = control_points.len();
    let mut is_sharp = vec![false; n];
    for &idx in sharp_corners {
        if idx < n {
            is_sharp[idx] = true;
        }
    }

    let has_explicit = keypoint_pressures.is_some_and(|p| !p.is_empty());
    let pressure_at = |idx: usize| -> f32 {
        keypoint_pressures
            .and_then(|ps| ps.get(idx).copied().or_else(|| ps.last().copied()))
            .unwrap_or(1.0)
            .clamp(0.0, 1.0)
    };

    let (subs, cap) = bounded_subdivisions_and_cap(n, closed, subdivisions_per_segment);
    let seg_count = if closed && n >= 3 { n } else { n - 1 };
    let mut pts = Vec::with_capacity(cap);

    for seg in 0..seg_count {
        let i1 = seg;
        let i2 = if closed { (seg + 1) % n } else { seg + 1 };
        let p1 = control_points[i1];
        let p2 = control_points[i2];

        let p0 = if is_sharp[i1] {
            extrapolate(p1, p2)
        } else if closed {
            control_points[(seg + n - 1) % n]
        } else if seg == 0 {
            extrapolate(p1, p2)
        } else {
            control_points[seg - 1]
        };

        let p3 = if is_sharp[i2] {
            extrapolate(p2, p1)
        } else if closed {
            control_points[(seg + 2) % n]
        } else if seg + 2 < n {
            control_points[seg + 2]
        } else {
            extrapolate(p2, p1)
        };

        let pr1 = pressure_at(i1);
        let pr2 = pressure_at(i2);
        let start_step = usize::from(seg > 0);
        for step in start_step..=subs {
            if pts.len() >= MAX_SPLINE_SAMPLES {
                return pts;
            }
            let t = (step as f32) / (subs as f32);
            let [x, y] = catmull_rom_point(p0, p1, p2, p3, t);
            let pressure = if has_explicit {
                let smooth_t = t * t * (3.0 - 2.0 * t);
                (pr1 + (pr2 - pr1) * smooth_t).clamp(0.0, 1.0)
            } else {
                1.0
            };
            pts.push(VectorPoint {
                x,
                y,
                pressure,
                tilt_x: 0.0,
                tilt_y: 0.0,
                corner: false,
            });
        }
    }

    if !has_explicit {
        let total = pts.len().max(2);
        for (idx, pt) in pts.iter_mut().enumerate() {
            let u = (idx as f32) / ((total - 1) as f32);
            pt.pressure = envelope.evaluate(u);
        }
    }
    pts
}

const MAX_SPLINE_SAMPLES: usize = 250_000;

fn bounded_subdivisions_and_cap(
    point_count: usize,
    closed: bool,
    subdivisions_per_segment: usize,
) -> (usize, usize) {
    let segs = if closed && point_count >= 3 {
        point_count
    } else {
        point_count.saturating_sub(1).max(1)
    };
    let max_subs_per_seg = (MAX_SPLINE_SAMPLES - 1) / segs;
    let subs = subdivisions_per_segment.clamp(1, max_subs_per_seg.max(1));
    let cap = segs
        .saturating_mul(subs)
        .saturating_add(1)
        .min(MAX_SPLINE_SAMPLES);
    (subs, cap)
}

fn extrapolate(anchor: [f32; 2], neighbor: [f32; 2]) -> [f32; 2] {
    [2.0 * anchor[0] - neighbor[0], 2.0 * anchor[1] - neighbor[1]]
}

fn catmull_rom_point(p0: [f32; 2], p1: [f32; 2], p2: [f32; 2], p3: [f32; 2], t: f32) -> [f32; 2] {
    let t2 = t * t;
    let t3 = t2 * t;
    let x = 0.5
        * ((2.0 * p1[0])
            + (-p0[0] + p2[0]) * t
            + (2.0 * p0[0] - 5.0 * p1[0] + 4.0 * p2[0] - p3[0]) * t2
            + (-p0[0] + 3.0 * p1[0] - 3.0 * p2[0] + p3[0]) * t3);
    let y = 0.5
        * ((2.0 * p1[1])
            + (-p0[1] + p2[1]) * t
            + (2.0 * p0[1] - 5.0 * p1[1] + 4.0 * p2[1] - p3[1]) * t2
            + (-p0[1] + 3.0 * p1[1] - 3.0 * p2[1] + p3[1]) * t3);
    [x, y]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_catmull_rom_loops_smoothly_back_to_start() {
        let loop_pts = [[100.0, 50.0], [150.0, 100.0], [100.0, 150.0], [50.0, 100.0]];
        let sampled =
            sample_catmull_rom_with_closed(&loop_pts, 8, PressureEnvelope::Constant, true);
        assert_eq!(sampled.len(), 4 * 8 + 1);
        let first = sampled.first().unwrap();
        let last = sampled.last().unwrap();
        assert!((first.x - last.x).abs() < 1e-4);
        assert!((first.y - last.y).abs() < 1e-4);

        // Verify C1 tangent continuity across the seam (first & last secants match in x
        // and approach the horizontal apex y=50 symmetrically with zero slope).
        let t_start = [sampled[1].x - first.x, sampled[1].y - first.y];
        let prev = &sampled[sampled.len() - 2];
        let t_end = [last.x - prev.x, last.y - prev.y];
        assert!((t_start[0] - t_end[0]).abs() < 1e-3);
        assert!((t_start[1] + t_end[1]).abs() < 1e-3);
        assert!(t_start[1].abs() < 1.5);
    }

    #[test]
    fn sample_catmull_rom_with_pressures_interpolates_open_and_closed_anchors() {
        let open_pts = [[0.0, 0.0], [50.0, 10.0], [100.0, 0.0]];
        let open_sampled = sample_catmull_rom_with_pressures(
            &open_pts,
            Some(&[0.15, 1.0, 0.25]),
            4,
            PressureEnvelope::TaperBoth { min_end: 0.2 },
            false,
        );
        assert_eq!(open_sampled.len(), 2 * 4 + 1);
        assert!((open_sampled[0].pressure - 0.15).abs() < 1e-5);
        assert!((open_sampled[4].pressure - 1.0).abs() < 1e-5);
        assert!((open_sampled[8].pressure - 0.25).abs() < 1e-5);
        assert!(open_sampled[2].pressure > 0.4 && open_sampled[2].pressure < 0.8);

        let loop_pts = [[100.0, 50.0], [150.0, 100.0], [100.0, 150.0], [50.0, 100.0]];
        let loop_sampled = sample_catmull_rom_with_pressures(
            &loop_pts,
            Some(&[0.2, 0.9, 0.4, 0.7]),
            4,
            PressureEnvelope::Constant,
            true,
        );
        assert_eq!(loop_sampled.len(), 4 * 4 + 1);
        assert!((loop_sampled[0].pressure - 0.2).abs() < 1e-5);
        assert!((loop_sampled[4].pressure - 0.9).abs() < 1e-5);
        assert!((loop_sampled[8].pressure - 0.4).abs() < 1e-5);
        assert!((loop_sampled[12].pressure - 0.7).abs() < 1e-5);
        assert!(
            (loop_sampled.first().unwrap().pressure - loop_sampled.last().unwrap().pressure).abs()
                < 1e-5
        );
    }

    #[test]
    fn sample_polyline_and_sharp_corners_preserve_crisp_vertices() {
        let star = [[50.0, 10.0], [90.0, 50.0], [50.0, 90.0], [10.0, 50.0]];
        let poly = sample_polyline_with_pressures(&star, None, 4, PressureEnvelope::Constant, true);
        assert_eq!(poly.len(), 4 * 4 + 1);
        // Midpoint along edge (50,10)->(90,50) stays strictly on the straight diagonal (70,30).
        assert!((poly[2].x - 70.0).abs() < 1e-4 && (poly[2].y - 30.0).abs() < 1e-4);

        // Open V-shape with sharp apex at index 1 keeps left & right arms curved outward/straight
        // without bowing past the sharp corner into the other side.
        let bang = [[0.0, 0.0], [50.0, 100.0], [100.0, 0.0]];
        let hybrid = sample_path_with_corners(
            &bang,
            &[1],
            Some(&[0.5, 1.0, 0.5]),
            4,
            PressureEnvelope::Constant,
            false,
        );
        assert_eq!(hybrid.len(), 2 * 4 + 1);
        assert!((hybrid[4].x - 50.0).abs() < 1e-4 && (hybrid[4].y - 100.0).abs() < 1e-4);
        // Segment 0->1 has reflected tangent at index 1 so points stay strictly on x <= 50.0!
        for pt in &hybrid[..=4] {
            assert!(pt.x <= 50.0 + 1e-4, "bulged past sharp tip: {:?}", pt);
        }
    }
}
