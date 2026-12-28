//! Deterministic motion timeline and damped pendulum physics mirroring `apps/merch/src/motion/model.ts`.

use serde::{Deserialize, Serialize};

/// Default duration of exported motion showcase videos in seconds.
pub const MOTION_DURATION_SECS: f64 = 6.0;

/// Default frame rate of exported motion showcase videos.
pub const MOTION_FPS: u32 = 30;

/// Interactive merchandise motion play modes.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum MotionAction {
    #[default]
    Peel,
    Open,
    Tear,
    Swing,
}

/// Output aspect ratios for showcase video export.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VideoShape {
    #[default]
    Portrait,
    Square,
    Story,
}

impl VideoShape {
    /// Pixel dimensions `[width, height]` matching the Web showcase encoder.
    #[must_use]
    pub const fn dimensions(self) -> [u32; 2] {
        match self {
            Self::Portrait => [1080, 1440],
            Self::Square => [1080, 1080],
            Self::Story => [1080, 1920],
        }
    }
}

/// Pose state for peel/open/tear progression or pendulum swing.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionPose {
    pub amount: f64,
    pub velocity: f64,
    pub angle: f64,
    pub side: f64,
    pub time: f64,
}

/// Initial fold/tear direction parameters.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct MotionDirection {
    pub angle: f64,
    pub side: f64,
}

/// Secondary star charm offset and main-chain collision flag.
#[derive(Copy, Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct StarDropState {
    pub x: f64,
    pub touching: bool,
}

/// Default resting pose.
#[must_use]
pub const fn rest_pose() -> MotionPose {
    MotionPose {
        amount: 0.0,
        velocity: 0.0,
        angle: 0.72,
        side: 1.0,
        time: 0.0,
    }
}

/// Clamp `x` into `[min, max]`.
#[inline]
#[must_use]
pub fn clamp(x: f64, min: f64, max: f64) -> f64 {
    x.clamp(min, max)
}

/// Hermite smoothstep mapped from `[start, end]` onto `[0, 1]`.
#[must_use]
pub fn smooth(x: f64, start: f64, end: f64) -> f64 {
    let t = clamp((x - start) / (end - start), 0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

/// Compute the trailing star drop position and whether it touches the second chain link.
#[must_use]
pub fn star_drop(pose: &MotionPose) -> StarDropState {
    let link = 23.0 * (0.42 * pose.amount + pose.velocity * 0.018).sin();
    let free = 24.0 + 37.0 * (pose.amount * 0.24 - pose.velocity * 0.096).sin();
    let contact = link + 18.0;
    StarDropState {
        x: free.max(contact),
        touching: free <= contact,
    }
}

/// Integrate the damped pendulum using bounded sub-steps for high-refresh consistency.
pub fn swing(pose: &mut MotionPose, elapsed: f64) {
    if elapsed <= 0.0 {
        return;
    }
    let steps = (elapsed * 120.0).ceil() as usize;
    let dt = elapsed / steps as f64;
    for _ in 0..steps {
        let gravity = 38.0 * (pose.amount * 0.42).sin() / 0.42;
        pose.velocity -= (gravity + 1.46 * pose.velocity) * dt;
        pose.amount += pose.velocity * dt;
        if pose.amount.abs() > 1.0 {
            pose.amount = pose.amount.signum();
            pose.velocity *= -0.36;
        }
    }
}

/// Sample the deterministic absolute timeline used identically by interactive playback and export.
#[must_use]
pub fn perform_motion(
    action: MotionAction,
    time: f64,
    direction: Option<MotionDirection>,
) -> MotionPose {
    let mut pose = rest_pose();
    pose.time = time;
    if let Some(dir) = direction {
        pose.angle = dir.angle;
        pose.side = dir.side;
    }
    match action {
        MotionAction::Swing => {
            if time <= 0.22 || time >= MOTION_DURATION_SECS {
                return pose;
            }
            pose.amount = -0.92 * smooth(time, 0.22, 0.86);
            if time > 0.86 {
                swing(&mut pose, time - 0.86);
            }
            let settle = 1.0 - smooth(time, 5.35, MOTION_DURATION_SECS);
            pose.amount *= settle;
            pose.velocity *= settle;
        }
        MotionAction::Open => {
            pose.amount = 0.58 * smooth(time, 0.45, 2.25) + 0.42 * smooth(time, 2.47, 4.42);
        }
        MotionAction::Peel => {
            pose.amount = smooth(time, 0.28, 3.45) - smooth(time, 4.13, 5.85);
        }
        MotionAction::Tear => {
            pose.amount = 0.75 * smooth(time, 0.42, 3.21) + 0.25 * smooth(time, 3.12, 3.95);
        }
    }
    pose
}
