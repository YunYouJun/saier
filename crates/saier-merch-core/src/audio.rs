//! Deterministic procedural audio cues and 6-second soundtrack synthesis.
//!
//! Mirrors `apps/merch/src/motion/feedback.ts` (48 kHz mono `f32` PCM, zero audio asset files).

use crate::motion::{
    perform_motion, star_drop, MotionAction, MotionDirection, MotionPose, MOTION_DURATION_SECS,
    MOTION_FPS,
};

/// Standard audio sample rate shared with Web Audio and Apple/Windows video encoders.
pub const SAMPLE_RATE: u32 = 48_000;

/// Discrete foley cue identifiers triggered on motion crossings.
#[repr(i32)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash, Default)]
pub enum AudioCue {
    #[default]
    None = 0,
    Link = 1,
    Paper = 2,
    Film = 3,
    Glue = 4,
    Snap = 5,
}

impl AudioCue {
    #[must_use]
    pub const fn from_i32(code: i32) -> Self {
        match code {
            1 => Self::Link,
            2 => Self::Paper,
            3 => Self::Film,
            4 => Self::Glue,
            5 => Self::Snap,
            _ => Self::None,
        }
    }
}

/// Detect whether transitioning from `before` to `after` crosses a tactile/audio cue threshold.
#[must_use]
pub fn cue_crossing(action: MotionAction, before: &MotionPose, after: &MotionPose) -> AudioCue {
    let a = before.amount;
    let b = after.amount;
    if action == MotionAction::Swing {
        if after.velocity.abs() > 0.62 && star_drop(after).touching && !star_drop(before).touching {
            return AudioCue::Link;
        }
        return AudioCue::None;
    }
    let limit = match action {
        MotionAction::Tear => 0.77,
        MotionAction::Open => 0.52,
        _ => 0.84,
    };
    if (a < limit && b >= limit) || (action == MotionAction::Peel && a > 0.025 && b <= 0.025) {
        return AudioCue::Snap;
    }
    let steps = if action == MotionAction::Tear {
        33.0
    } else {
        21.0
    };
    if (a * steps).floor() == (b * steps).floor() || a.min(b) > limit {
        return AudioCue::None;
    }
    match action {
        MotionAction::Peel => AudioCue::Glue,
        MotionAction::Open => AudioCue::Film,
        _ => AudioCue::Paper,
    }
}

fn write_cue(samples: &mut [f32], offset: usize, cue: AudioCue, amount: f64) {
    if cue == AudioCue::None || offset >= samples.len() {
        return;
    }
    let sr = SAMPLE_RATE as f64;
    let metal = cue == AudioCue::Link;
    let duration_samples = (sr * if metal { 0.19 } else { 0.095 }) as usize;
    let end = duration_samples.min(samples.len() - offset);
    let mut seed: u32 = (4531_i64 + (amount * 439.0).round() as i64) as u32;
    let mut low = 0.0_f64;
    let speed = match cue {
        AudioCue::Glue => 26.0,
        AudioCue::Snap => 71.0,
        _ => 48.0,
    };
    let gain = match cue {
        AudioCue::Glue => 0.079,
        AudioCue::Snap => 0.34,
        _ => 0.15,
    };
    let lp_alpha = if cue == AudioCue::Film { 0.45 } else { 0.16 };
    let hp_mix = if cue == AudioCue::Paper { 0.32 } else { 0.09 };

    for i in 0..end {
        let t = i as f64 / sr;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (seed as f64 / 2_147_483_648.0) - 1.0;
        low += (noise - low) * lp_alpha;
        let air = low + (noise - low) * hp_mix;
        let sample = if metal {
            ((9880.0 * t).sin() + 0.48 * (21360.0 * t).sin() + 0.35 * noise)
                * 0.067
                * (-35.0 * t).exp()
        } else {
            air * gain * (-speed * t).exp()
        };
        let fade_in = (i as f64 / 30.0).min(1.0);
        let fade_out = ((end - i) as f64 / 60.0).min(1.0);
        let env = fade_in.min(fade_out).min(1.0);
        samples[offset + i] += (sample * env) as f32;
    }
}

/// Synthesize a single short PCM cue burst at 48 kHz mono `f32`.
#[must_use]
pub fn synthesize_cue_pcm(cue: AudioCue, amount: f64) -> Vec<f32> {
    if cue == AudioCue::None {
        return Vec::new();
    }
    let len = if cue == AudioCue::Link {
        (SAMPLE_RATE as f64 * 0.19) as usize
    } else {
        (SAMPLE_RATE as f64 * 0.095) as usize
    };
    let mut samples = vec![0.0_f32; len];
    write_cue(&mut samples, 0, cue, amount);
    samples
}

/// Synthesize the full 6-second 48 kHz mono soundtrack aligned with [`perform_motion`].
#[must_use]
pub fn synthesize_soundtrack_pcm(
    action: MotionAction,
    direction: Option<MotionDirection>,
) -> Vec<f32> {
    let total_samples = (SAMPLE_RATE as f64 * MOTION_DURATION_SECS) as usize;
    let total_frames = (MOTION_FPS as f64 * MOTION_DURATION_SECS) as usize;
    let mut samples = vec![0.0_f32; total_samples];
    let mut prev = perform_motion(action, 0.0, direction);
    for i in 1..total_frames {
        let t = i as f64 / MOTION_FPS as f64;
        let pose = perform_motion(action, t, direction);
        let cue = cue_crossing(action, &prev, &pose);
        if cue != AudioCue::None {
            let offset = i * SAMPLE_RATE as usize / MOTION_FPS as usize;
            write_cue(&mut samples, offset, cue, pose.amount);
        }
        prev = pose;
    }
    for s in &mut samples {
        *s = s.clamp(-1.0, 1.0);
    }
    samples
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn soundtracks_are_finite_bounded_and_non_silent() {
        for action in [
            MotionAction::Peel,
            MotionAction::Open,
            MotionAction::Tear,
            MotionAction::Swing,
        ] {
            let pcm = synthesize_soundtrack_pcm(action, None);
            assert_eq!(pcm.len(), SAMPLE_RATE as usize * 6);
            assert!(pcm
                .iter()
                .all(|s| s.is_finite() && (-1.0..=1.0).contains(s)));
            assert!(
                pcm.iter().any(|s| s.abs() > 1e-4),
                "soundtrack for {action:?} must contain synthesized audio cues"
            );
        }
    }
}
