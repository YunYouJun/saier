use std::collections::VecDeque;

use serde::{Deserialize, Serialize};

/// Single document-space pointer or stylus sample.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StrokePoint {
    pub x: f32,
    pub y: f32,
    pub pressure: f32,
    pub tilt_x: f32,
    pub tilt_y: f32,
    pub time_ms: f64,
}

/// Parametric or piecewise-linear pressure response curve mapping raw `[0.0, 1.0]` pressure to `[min, max]`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PressureCurve {
    pub gamma: f32,
    pub min: f32,
    pub max: f32,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub s_curve: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub ease_out: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub points: Option<Vec<[f32; 2]>>,
}

pub(crate) fn evaluate_piecewise_points(points: &[[f32; 2]], raw: f32) -> f32 {
    let p = raw.clamp(0.0, 1.0);
    if points.is_empty() {
        return p;
    }
    if p <= points[0][0] {
        return points[0][1].clamp(0.0, 1.0);
    }
    for pair in points.windows(2) {
        let prev = pair[0];
        let next = pair[1];
        if p > next[0] {
            continue;
        }
        let span = next[0] - prev[0];
        let t = if span.abs() <= 1e-6 {
            0.0
        } else {
            ((p - prev[0]) / span).clamp(0.0, 1.0)
        };
        return (prev[1] + (next[1] - prev[1]) * t).clamp(0.0, 1.0);
    }
    points[points.len() - 1][1].clamp(0.0, 1.0)
}

/// Bounds a sorted `[x, y]` pressure curve to at most `max_points` entries while
/// preserving exact endpoints and the full `[x_min, x_max]` pressure domain.
pub(crate) fn resample_sorted_curve_points(
    sorted: Vec<[f32; 2]>,
    max_points: usize,
) -> Vec<[f32; 2]> {
    if sorted.len() <= max_points || max_points < 2 {
        return sorted;
    }
    let first = sorted[0];
    let last = sorted[sorted.len() - 1];
    let span = last[0] - first[0];
    if span <= 1e-6 {
        return vec![first, last];
    }
    let mut out = Vec::with_capacity(max_points);
    out.push(first);
    let denom = (max_points - 1) as f32;
    for i in 1..(max_points - 1) {
        let x = first[0] + span * (i as f32 / denom);
        out.push([x, evaluate_piecewise_points(&sorted, x)]);
    }
    out.push(last);
    out
}

impl PressureCurve {
    pub const LINEAR: Self = Self {
        gamma: 1.0,
        min: 0.0,
        max: 1.0,
        s_curve: false,
        ease_out: false,
        points: None,
    };

    /// Creates a gamma-shaped pressure curve over `[min, max]`.
    #[must_use]
    pub const fn with_gamma(gamma: f32, min: f32, max: f32) -> Self {
        Self {
            gamma,
            min,
            max,
            s_curve: false,
            ease_out: false,
            points: None,
        }
    }

    /// Evaluates the mapped dynamic factor for a normalized pressure input.
    #[must_use]
    pub fn evaluate(&self, raw: f32) -> f32 {
        let clamped = raw.clamp(0.0, 1.0);
        let g = self.gamma.max(0.05);
        let curved = if let Some(ref pts) = self.points {
            if pts.is_empty() {
                clamped.powf(g)
            } else {
                let shaped = if (g - 1.0).abs() <= 1e-4 {
                    clamped
                } else {
                    clamped.powf(g)
                };
                evaluate_piecewise_points(pts, shaped)
            }
        } else {
            let shaped = if self.s_curve {
                if clamped < 0.5 {
                    2.0 * clamped * clamped
                } else {
                    let t = -2.0 * clamped + 2.0;
                    1.0 - (t * t) * 0.5
                }
            } else if self.ease_out {
                let inv = 1.0 - clamped;
                1.0 - inv * inv
            } else {
                clamped
            };
            shaped.powf(g)
        };
        self.min + (self.max - self.min) * curved
    }
}

impl Default for PressureCurve {
    fn default() -> Self {
        Self::LINEAR
    }
}

/// Built-in presets for global tablet stylus pressure response calibration.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum PressureCurvePreset {
    Linear,
    Soft,
    Firm,
    FineInk,
}

/// 4-point global stylus pressure response curve (`[[0.0, y0], p1, p2, [1.0, y3]]`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct GlobalPressureCurve {
    pub points: [[f32; 2]; 4],
}

impl Default for GlobalPressureCurve {
    fn default() -> Self {
        Self::from_preset(PressureCurvePreset::Linear)
    }
}

impl GlobalPressureCurve {
    /// Returns one of the built-in pressure response presets.
    #[must_use]
    pub const fn from_preset(preset: PressureCurvePreset) -> Self {
        let points = match preset {
            PressureCurvePreset::Linear => [[0.0, 0.0], [0.33, 0.33], [0.67, 0.67], [1.0, 1.0]],
            PressureCurvePreset::Soft => [[0.0, 0.0], [0.25, 0.45], [0.60, 0.85], [1.0, 1.0]],
            PressureCurvePreset::Firm => [[0.0, 0.0], [0.42, 0.16], [0.75, 0.56], [1.0, 1.0]],
            PressureCurvePreset::FineInk => [[0.0, 0.0], [0.30, 0.14], [0.70, 0.86], [1.0, 1.0]],
        };
        Self { points }
    }

    /// Returns a clamped copy with valid endpoint X coordinates and strictly ordered interior points.
    #[must_use]
    pub fn sanitized(&self) -> Self {
        let mut pts = self.points;
        pts[0][0] = 0.0;
        pts[0][1] = pts[0][1].clamp(0.0, 0.5);
        pts[3][0] = 1.0;
        pts[3][1] = pts[3][1].clamp(0.5, 1.0);
        pts[1][0] = pts[1][0].clamp(0.05, 0.91);
        pts[2][0] = pts[2][0].clamp((pts[1][0] + 0.04).min(0.95), 0.95);
        pts[1][1] = pts[1][1].clamp(0.0, 1.0);
        pts[2][1] = pts[2][1].clamp(0.0, 1.0);
        Self { points: pts }
    }

    /// Builds a 256-entry monotone cubic Hermite lookup table for fast hot-path evaluation.
    #[must_use]
    pub fn build_lut(&self) -> [f32; 256] {
        let san = self.sanitized();
        saier_scene::build_curve_lut(&san.points)
    }

    /// Evaluates the mapped pressure for a raw input in `[0.0, 1.0]`.
    #[must_use]
    pub fn evaluate(&self, raw: f32) -> f32 {
        let lut = self.build_lut();
        Self::evaluate_lut(&lut, raw)
    }

    /// Zero-allocation hot-path lookup using a precomputed [`Self::build_lut`] table.
    #[inline]
    #[must_use]
    pub fn evaluate_lut(lut: &[f32; 256], raw: f32) -> f32 {
        saier_scene::sample_curve_lut(lut, raw)
    }
}

/// Operating algorithm of [`Stabilizer`] matching SAI2's dual stabilizer system.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum StabilizerMode {
    /// Bypass stabilization (`0`).
    Off,
    /// SAI2 `1..=15`: weighted moving average over a sliding sample window.
    WeightedAverage { window: usize },
    /// SAI2 `S-1..S-7`: virtual pull-string tether that absorbs jitter inside `radius`.
    PullString { radius: f32, damping: f32 },
}

/// SAI2-compatible dual-mode stabilizer (`0..=15` weighted average + `S-1..S-7` pull-string)
/// with end-of-stroke catch-up tail generation.
#[derive(Clone, Debug)]
pub struct Stabilizer {
    mode: StabilizerMode,
    history: VecDeque<StrokePoint>,
    last_raw: Option<StrokePoint>,
    last_out: Option<StrokePoint>,
}

impl Stabilizer {
    /// Creates a stabilizer from normalized strength `0.0..=1.0` (mapped to SAI2 `0..=15`).
    #[must_use]
    pub fn new(strength: f32) -> Self {
        let s = strength.clamp(0.0, 1.0);
        if s <= 0.0 {
            Self::from_sai2_level(0)
        } else {
            let level = (s * 15.0).round().max(1.0) as u8;
            Self::from_sai2_level(level)
        }
    }

    /// Creates a stabilizer from SAI2's full 23-level scale (`0..=15` + `16..=22` for `S-1..S-7`).
    #[must_use]
    pub fn from_sai2_level(level: u8) -> Self {
        let clamped = level.min(22);
        let mode = match clamped {
            0 => StabilizerMode::Off,
            1..=15 => StabilizerMode::WeightedAverage {
                window: (clamped as usize + 1).clamp(2, 16),
            },
            16..=22 => {
                let s_idx = f32::from(clamped - 16); // 0..=6 -> S-1..S-7
                StabilizerMode::PullString {
                    radius: 6.0 + s_idx * 5.5,
                    damping: (0.38 - s_idx * 0.032).clamp(0.16, 0.45),
                }
            }
            _ => unreachable!(),
        };
        Self {
            mode,
            history: VecDeque::with_capacity(64),
            last_raw: None,
            last_out: None,
        }
    }

    /// Formats a level in `0..=22` as SAI2's label (`"0"`..`"15"` or `"S-1"`..`"S-7"`).
    #[must_use]
    pub fn sai2_label(level: u8) -> String {
        let clamped = level.min(22);
        if clamped <= 15 {
            clamped.to_string()
        } else {
            format!("S-{}", clamped - 15)
        }
    }

    #[must_use]
    pub const fn mode(&self) -> StabilizerMode {
        self.mode
    }

    /// Resets stabilizer history at stroke boundaries.
    pub fn reset(&mut self) {
        self.history.clear();
        self.last_raw = None;
        self.last_out = None;
    }

    /// Returns the active pull-string tether `([ink_x, ink_y], [raw_x, raw_y])` for UI preview.
    #[must_use]
    pub fn guide_segment(&self) -> Option<([f32; 2], [f32; 2])> {
        if !matches!(self.mode, StabilizerMode::PullString { .. }) {
            return None;
        }
        let (Some(ink), Some(raw)) = (self.last_out, self.last_raw) else {
            return None;
        };
        if (raw.x - ink.x).hypot(raw.y - ink.y) > 1.0 {
            Some(([ink.x, ink.y], [raw.x, raw.y]))
        } else {
            None
        }
    }

    /// Pushes a raw input point and returns the stabilized point.
    pub fn push(&mut self, point: StrokePoint) -> StrokePoint {
        self.last_raw = Some(point);
        let out = match self.mode {
            StabilizerMode::Off => point,
            StabilizerMode::WeightedAverage { window } => {
                self.history.push_back(point);
                while self.history.len() > 64 {
                    self.history.pop_front();
                }
                let level = window.saturating_sub(1) as f32;
                let window_ms = f64::from(level) * 5.0 + 10.0;
                let time_advancing = self
                    .history
                    .front()
                    .is_some_and(|oldest| point.time_ms > oldest.time_ms);
                if time_advancing {
                    while self.history.len() > 2
                        && self
                            .history
                            .front()
                            .is_some_and(|oldest| point.time_ms - oldest.time_ms > window_ms)
                    {
                        self.history.pop_front();
                    }
                } else {
                    while self.history.len() > window.max(1) {
                        self.history.pop_front();
                    }
                }
                let mut w_sum = 0.0_f32;
                let mut sx = 0.0_f32;
                let mut sy = 0.0_f32;
                let mut sp = 0.0_f32;
                let mut stx = 0.0_f32;
                let mut sty = 0.0_f32;
                for (i, pt) in self.history.iter().enumerate() {
                    let w = if time_advancing {
                        let age = (point.time_ms - pt.time_ms).max(0.0);
                        (1.0 - (age / window_ms) as f32).clamp(0.08, 1.0)
                    } else {
                        (i + 1) as f32
                    };
                    w_sum += w;
                    sx += pt.x * w;
                    sy += pt.y * w;
                    sp += pt.pressure * w;
                    stx += pt.tilt_x * w;
                    sty += pt.tilt_y * w;
                }
                StrokePoint {
                    x: sx / w_sum,
                    y: sy / w_sum,
                    pressure: sp / w_sum,
                    tilt_x: stx / w_sum,
                    tilt_y: sty / w_sum,
                    time_ms: point.time_ms,
                }
            }
            StabilizerMode::PullString { radius, damping } => {
                let Some(ink) = self.last_out else {
                    self.last_out = Some(point);
                    return point;
                };
                let dx = point.x - ink.x;
                let dy = point.y - ink.y;
                let dist = dx.hypot(dy);
                if dist <= radius {
                    StrokePoint {
                        x: ink.x,
                        y: ink.y,
                        pressure: ink.pressure + (point.pressure - ink.pressure) * 0.25,
                        tilt_x: ink.tilt_x,
                        tilt_y: ink.tilt_y,
                        time_ms: point.time_ms,
                    }
                } else {
                    let target_x = point.x - (dx / dist) * radius;
                    let target_y = point.y - (dy / dist) * radius;
                    let follow = (1.0 - damping).clamp(0.35, 0.90);
                    StrokePoint {
                        x: ink.x + (target_x - ink.x) * follow,
                        y: ink.y + (target_y - ink.y) * follow,
                        pressure: ink.pressure + (point.pressure - ink.pressure) * follow,
                        tilt_x: ink.tilt_x + (point.tilt_x - ink.tilt_x) * follow,
                        tilt_y: ink.tilt_y + (point.tilt_y - ink.tilt_y) * follow,
                        time_ms: point.time_ms,
                    }
                }
            }
        };
        self.last_out = Some(out);
        out
    }

    /// Generates smooth catch-up points from the stabilized tip to the final raw sample on pen-up.
    pub fn flush_tail(&mut self) -> Vec<StrokePoint> {
        self.flush_tail_inner(false)
    }

    /// Follow the last measured pressure while catching up the wet tip. Synthetic
    /// tapering can otherwise add fresh pigment after the user releases pressure.
    pub fn flush_pressure_tail(&mut self) -> Vec<StrokePoint> {
        self.flush_tail_inner(true)
    }

    fn flush_tail_inner(&mut self, follow_pressure: bool) -> Vec<StrokePoint> {
        let (Some(ink), Some(raw)) = (self.last_out, self.last_raw) else {
            return Vec::new();
        };
        let dist = (raw.x - ink.x).hypot(raw.y - ink.y);
        if dist < 0.75 {
            if follow_pressure && raw.pressure < ink.pressure {
                self.last_out = Some(raw);
                return vec![raw];
            }
            return Vec::new();
        }
        let steps = match self.mode {
            StabilizerMode::Off => 0,
            StabilizerMode::WeightedAverage { .. } => 4,
            StabilizerMode::PullString { .. } => 6,
        };
        let mut tail = Vec::with_capacity(steps);
        for i in 1..=steps {
            let t = (i as f32) / (steps as f32);
            let ease = 1.0 - (1.0 - t) * (1.0 - t);
            let p_taper = if follow_pressure {
                ink.pressure + (raw.pressure - ink.pressure) * ease
            } else {
                (ink.pressure * (1.0 - 0.35 * t)).max(0.05)
            };
            tail.push(StrokePoint {
                x: ink.x + (raw.x - ink.x) * ease,
                y: ink.y + (raw.y - ink.y) * ease,
                pressure: p_taper,
                tilt_x: ink.tilt_x + (raw.tilt_x - ink.tilt_x) * ease,
                tilt_y: ink.tilt_y + (raw.tilt_y - ink.tilt_y) * ease,
                time_ms: ink.time_ms + (raw.time_ms - ink.time_ms) * f64::from(t),
            });
        }
        if let Some(&last) = tail.last() {
            self.last_out = Some(last);
        }
        tail
    }
}
