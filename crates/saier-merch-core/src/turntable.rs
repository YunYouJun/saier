//! Deterministic 3D turntable camera animation presets shared across native Apple, Windows,
//! and headless MP4 exporters (mirrored in `apps/merch/src/mockup3d/animation.ts`).

use std::f32::consts::{PI, TAU};
use std::f64::consts::{PI as PI64, TAU as TAU64};

use serde::{Deserialize, Serialize};

use crate::motion::VideoShape;

/// Default loop duration at `TurntableSpeed::Medium` (seconds).
pub const TURNTABLE_BASE_DURATION_SECS: f64 = 6.0;

/// Default frame rate of exported 3D showcase videos.
pub const TURNTABLE_FPS: u32 = 30;

/// Default hero camera yaw (radians).
pub const DEFAULT_HERO_YAW: f32 = -0.45;

/// Default hero camera pitch (radians).
pub const DEFAULT_HERO_PITCH: f32 = 0.18;

/// Built-in 3D camera animation presets.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TurntablePreset {
    #[default]
    Turntable,
    Shimmer,
    Flip,
    Orbit,
}

/// Loop speed presets tuned to produce exact integer frame counts at 30 fps.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum TurntableSpeed {
    Slow,
    #[default]
    Medium,
    Fast,
}

impl TurntableSpeed {
    /// Relative angular speed multiplier.
    #[must_use]
    pub const fn multiplier(self) -> f64 {
        match self {
            Self::Slow => 0.5,
            Self::Medium => 1.0,
            Self::Fast => 1.5,
        }
    }

    /// Exact loop duration in seconds (`360`, `180`, `120` frames at 30 fps).
    #[must_use]
    pub const fn duration_secs(self) -> f64 {
        match self {
            Self::Slow => 12.0,
            Self::Medium => 6.0,
            Self::Fast => 4.0,
        }
    }
}

/// Sampled camera & shader shimmer pose at a normalized loop phase `u ∈ [0, 1)`.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurntablePose {
    pub yaw: f32,
    pub pitch: f32,
    pub zoom: f32,
    pub shimmer_time: f32,
}

/// Persistent user preferences for 3D auto-rotation and video export.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TurntablePreferences {
    #[serde(default)]
    pub preset: TurntablePreset,
    #[serde(default)]
    pub speed: TurntableSpeed,
    #[serde(default)]
    pub video_shape: VideoShape,
}

impl Default for TurntablePreferences {
    fn default() -> Self {
        Self {
            preset: TurntablePreset::Turntable,
            speed: TurntableSpeed::Medium,
            video_shape: VideoShape::Portrait,
        }
    }
}

/// Wrap an angle in radians onto `[-π, π]`.
#[inline]
#[must_use]
pub fn wrap_angle_rad(rad: f32) -> f32 {
    (rad + PI).rem_euclid(TAU) - PI
}

/// Shortest signed angular delta from `from` to `to` in radians (`[-π, π]`).
#[inline]
#[must_use]
pub fn shortest_angle_delta(from: f32, to: f32) -> f32 {
    (to - from).sin().atan2((to - from).cos())
}

/// Ken Perlin's C² quintic smootherstep clamped to `[0, 1]`.
#[inline]
#[must_use]
pub fn smootherstep(t: f64) -> f64 {
    let x = t.clamp(0.0, 1.0);
    x * x * x * (x * (x * 6.0 - 15.0) + 10.0)
}

/// Loop duration in seconds for the given speed preset.
#[inline]
#[must_use]
pub const fn turntable_duration_secs(speed: TurntableSpeed) -> f64 {
    speed.duration_secs()
}

/// Deterministically sample a seamless 3D camera pose at normalized loop `phase ∈ [0, 1)`.
#[must_use]
pub fn sample_turntable_pose(
    preset: TurntablePreset,
    phase: f64,
    anchor_yaw: f32,
    anchor_pitch: f32,
    base_zoom: f32,
) -> TurntablePose {
    let u = phase.rem_euclid(1.0);
    let shimmer_time = ((TAU64 * u).sin() * 2.2) as f32;
    let z = base_zoom.clamp(0.25, 4.0);

    match preset {
        TurntablePreset::Turntable => TurntablePose {
            yaw: wrap_angle_rad(anchor_yaw + (TAU64 * u) as f32),
            pitch: anchor_pitch.clamp(-1.4, 1.4),
            zoom: z,
            shimmer_time,
        },
        TurntablePreset::Shimmer => TurntablePose {
            yaw: wrap_angle_rad((0.44 * (TAU64 * u).sin()) as f32),
            pitch: (0.14 + 0.09 * (2.0 * TAU64 * u).sin()).clamp(-1.4, 1.4) as f32,
            zoom: z,
            shimmer_time,
        },
        TurntablePreset::Flip => {
            let turn1 = smootherstep((u - 0.16) / 0.28);
            let turn2 = smootherstep((u - 0.66) / 0.28);
            let yaw = -0.22 + PI64 * (turn1 + turn2) + 0.06 * (2.0 * TAU64 * u).sin();
            TurntablePose {
                yaw: wrap_angle_rad(yaw as f32),
                pitch: (0.12 + 0.05 * (2.0 * TAU64 * u).cos()).clamp(-1.4, 1.4) as f32,
                zoom: z,
                shimmer_time,
            }
        }
        TurntablePreset::Orbit => TurntablePose {
            yaw: wrap_angle_rad((-0.45 + TAU64 * u) as f32),
            pitch: (0.18 + 0.24 * (TAU64 * u).sin()).clamp(-1.4, 1.4) as f32,
            zoom: (z * (1.0 + 0.045 * 0.5 * (1.0 - (TAU64 * u).cos()) as f32)).clamp(0.25, 4.0),
            shimmer_time,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL_PRESETS: [TurntablePreset; 4] = [
        TurntablePreset::Turntable,
        TurntablePreset::Shimmer,
        TurntablePreset::Flip,
        TurntablePreset::Orbit,
    ];

    #[test]
    fn loop_endpoints_match_seamlessly_for_all_presets() {
        for preset in ALL_PRESETS {
            let p0 = sample_turntable_pose(preset, 0.0, DEFAULT_HERO_YAW, DEFAULT_HERO_PITCH, 1.0);
            let p1 = sample_turntable_pose(preset, 1.0, DEFAULT_HERO_YAW, DEFAULT_HERO_PITCH, 1.0);
            assert!(
                (p0.yaw.sin() - p1.yaw.sin()).abs() < 1e-5,
                "{preset:?} yaw sin mismatch"
            );
            assert!(
                (p0.yaw.cos() - p1.yaw.cos()).abs() < 1e-5,
                "{preset:?} yaw cos mismatch"
            );
            assert!(
                (p0.pitch - p1.pitch).abs() < 1e-5,
                "{preset:?} pitch mismatch"
            );
            assert!((p0.zoom - p1.zoom).abs() < 1e-5, "{preset:?} zoom mismatch");
            assert!(
                (p0.shimmer_time - p1.shimmer_time).abs() < 1e-5,
                "{preset:?} shimmer_time mismatch"
            );

            let prev = sample_turntable_pose(
                preset,
                1.0 - 1.0 / 180.0,
                DEFAULT_HERO_YAW,
                DEFAULT_HERO_PITCH,
                1.0,
            );
            let dyaw = shortest_angle_delta(prev.yaw, p0.yaw).abs();
            assert!(dyaw < 0.08, "{preset:?} seam step too large: {dyaw}");
            assert!((prev.pitch - p0.pitch).abs() < 0.05);
        }
    }

    #[test]
    fn preset_motion_envelopes_match_design() {
        // Flip shows front near u=0 and back near u=0.55.
        let flip_front = sample_turntable_pose(TurntablePreset::Flip, 0.0, 0.0, 0.0, 1.0);
        let flip_back = sample_turntable_pose(TurntablePreset::Flip, 0.55, 0.0, 0.0, 1.0);
        assert!(flip_front.yaw.cos() > 0.9, "flip front={}", flip_front.yaw);
        assert!(flip_back.yaw.cos() < -0.9, "flip back={}", flip_back.yaw);

        // Shimmer stays gently within ±0.46 rad.
        for i in 0..100 {
            let p =
                sample_turntable_pose(TurntablePreset::Shimmer, i as f64 / 100.0, 0.5, 0.2, 1.0);
            assert!(p.yaw.abs() <= 0.46, "shimmer exceeded bound: {}", p.yaw);
        }

        // Turntable preserves anchor_pitch and spans full 2π.
        let t0 = sample_turntable_pose(TurntablePreset::Turntable, 0.0, 0.3, 0.25, 1.1);
        let t_half = sample_turntable_pose(TurntablePreset::Turntable, 0.5, 0.3, 0.25, 1.1);
        assert!((t0.pitch - 0.25).abs() < 1e-6);
        assert!((t_half.pitch - 0.25).abs() < 1e-6);
        assert!(shortest_angle_delta(t0.yaw, t_half.yaw).abs() > 3.0);

        // Orbit varies pitch across full span > 0.45 rad.
        let mut min_pitch = f32::INFINITY;
        let mut max_pitch = f32::NEG_INFINITY;
        for i in 0..120 {
            let p = sample_turntable_pose(TurntablePreset::Orbit, i as f64 / 120.0, 0.0, 0.0, 1.0);
            min_pitch = min_pitch.min(p.pitch);
            max_pitch = max_pitch.max(p.pitch);
        }
        assert!(max_pitch - min_pitch > 0.45);
    }

    #[test]
    fn speed_durations_produce_exact_integer_frame_counts() {
        assert_eq!(
            (turntable_duration_secs(TurntableSpeed::Slow) * f64::from(TURNTABLE_FPS)) as u32,
            360
        );
        assert_eq!(
            (turntable_duration_secs(TurntableSpeed::Medium) * f64::from(TURNTABLE_FPS)) as u32,
            180
        );
        assert_eq!(
            (turntable_duration_secs(TurntableSpeed::Fast) * f64::from(TURNTABLE_FPS)) as u32,
            120
        );
    }
}
