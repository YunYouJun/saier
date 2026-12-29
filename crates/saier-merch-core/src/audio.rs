//! Deterministic procedural audio cues and 6-second soundtrack synthesis.
//!
//! Mirrors `apps/merch/src/motion/feedback.ts` (48 kHz mono `f32` PCM, zero audio asset files).

use crate::motion::{
    perform_motion, star_drop, MotionAction, MotionDirection, MotionPose, MOTION_DURATION_SECS,
    MOTION_FPS,
};
use crate::shaker::shaker_clink_events;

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
    /// Crisp acrylic / polycarbonate crystal rattle from shaker bead impacts.
    Clink = 6,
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
            6 => Self::Clink,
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
    if action == MotionAction::Shaker {
        // Shaker clinks come from bead collisions in `crate::shaker`, not from pose thresholds.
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

fn cue_duration_secs(cue: AudioCue) -> f64 {
    match cue {
        AudioCue::Link => 0.19,
        AudioCue::Clink => 0.13,
        _ => 0.095,
    }
}

/// Crystal acrylic clink: 2400 / 5180 / 9400 Hz damped resonances plus a short click transient.
fn write_clink(samples: &mut [f32], offset: usize, amount: f64) {
    use std::f64::consts::TAU;
    if offset >= samples.len() {
        return;
    }
    let sr = f64::from(SAMPLE_RATE);
    let end = ((sr * cue_duration_secs(AudioCue::Clink)) as usize).min(samples.len() - offset);
    let intensity = if amount.is_finite() {
        amount.clamp(0.0, 1.0)
    } else {
        0.5
    };
    let mut seed: u32 = (7919_i64 + (intensity * 997.0).round() as i64 + offset as i64) as u32;
    // Tiny deterministic detune so consecutive clinks don't sound identical.
    seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
    let detune = 1.0 + ((seed >> 8) as f64 / 16_777_216.0 - 0.5) * 0.06;
    let gain = 0.07 + 0.11 * intensity;
    for i in 0..end {
        let t = i as f64 / sr;
        seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        let noise = (seed as f64 / 2_147_483_648.0) - 1.0;
        let ring = (TAU * 2400.0 * detune * t).sin() * (-38.0 * t).exp() * 0.55
            + (TAU * 5180.0 * detune * t).sin() * (-55.0 * t).exp() * 0.32
            + (TAU * 9400.0 * detune * t).sin() * (-80.0 * t).exp() * 0.2;
        let click = noise * (-900.0 * t).exp() * 0.45;
        let fade_in = (i as f64 / 12.0).min(1.0);
        let fade_out = ((end - i) as f64 / 60.0).min(1.0);
        samples[offset + i] += ((ring + click) * gain * fade_in.min(fade_out)) as f32;
    }
}

fn write_cue(samples: &mut [f32], offset: usize, cue: AudioCue, amount: f64) {
    if cue == AudioCue::None || offset >= samples.len() {
        return;
    }
    if cue == AudioCue::Clink {
        write_clink(samples, offset, amount);
        return;
    }
    let sr = SAMPLE_RATE as f64;
    let metal = cue == AudioCue::Link;
    let duration_samples = (sr * cue_duration_secs(cue)) as usize;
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
    let len = (SAMPLE_RATE as f64 * cue_duration_secs(cue)) as usize;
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
    if action == MotionAction::Shaker {
        for clink in shaker_clink_events() {
            let offset = (clink.time * f64::from(SAMPLE_RATE)).round() as usize;
            write_cue(
                &mut samples,
                offset,
                AudioCue::Clink,
                f64::from(clink.intensity),
            );
        }
        for s in &mut samples {
            *s = s.clamp(-1.0, 1.0);
        }
        return samples;
    }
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
    fn clink_cue_is_crisp_and_bounded() {
        assert_eq!(AudioCue::from_i32(6), AudioCue::Clink);
        let pcm = synthesize_cue_pcm(AudioCue::Clink, 0.8);
        assert_eq!(pcm.len(), (f64::from(SAMPLE_RATE) * 0.13) as usize);
        let peak = pcm.iter().fold(0.0_f32, |m, s| m.max(s.abs()));
        assert!(peak > 0.02 && peak < 1.0, "clink peak {peak}");
        // Energy is front-loaded (short damped resonance).
        let head: f32 = pcm[..1200].iter().map(|s| s * s).sum();
        let tail: f32 = pcm[pcm.len() - 1200..].iter().map(|s| s * s).sum();
        assert!(head > tail * 20.0);
    }

    #[test]
    fn soundtracks_are_finite_bounded_and_non_silent() {
        for action in [
            MotionAction::Peel,
            MotionAction::Open,
            MotionAction::Tear,
            MotionAction::Swing,
            MotionAction::Shaker,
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
