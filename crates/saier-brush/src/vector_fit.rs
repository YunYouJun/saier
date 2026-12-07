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
        }];
    }

    let subs = subdivisions_per_segment.max(1);
    let n = control_points.len();
    let mut raw_xy = Vec::with_capacity((n - 1) * subs + 1);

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
            let t = (step as f32) / (subs as f32);
            raw_xy.push(catmull_rom_point(p0, p1, p2, p3, t));
        }
    }

    let total = raw_xy.len().max(2);
    raw_xy
        .into_iter()
        .enumerate()
        .map(|(idx, [x, y])| {
            let u = (idx as f32) / ((total - 1) as f32);
            VectorPoint {
                x,
                y,
                pressure: envelope.evaluate(u),
                tilt_x: 0.0,
                tilt_y: 0.0,
            }
        })
        .collect()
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
