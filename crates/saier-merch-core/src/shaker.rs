//! Deterministic **Crystal Heart Shaker (透明摇摇乐)** bead physics.
//!
//! A clear acrylic heart window holds 14 curated beads (capsules, tablets, pearls, stars and a
//! mini heart). Tilting / shaking the card ([`MotionAction::Shaker`]) tosses them around the
//! chamber with wall + bead-bead collisions, spin, and rate-limited "clink" impacts that drive
//! crystal rattle audio and haptics.
//!
//! # Coordinate frame (shared verbatim with `shader.wgsl`)
//!
//! Viewport units, **Y-down**, origin `(0, 0)` at the heart window anchor. The chamber is Inigo
//! Quilez's exact heart SDF mapped as:
//!
//! ```text
//! S  = HEART_SCALE = 0.255
//! hx = abs(x) / S
//! hy = (-y + 0.14 * S) / S          // tip at the bottom (+y), twin lobes at the top (-y)
//! heart_chamber_sdf(x, y) = sd_heart(hx, hy) * S + 0.028 * S   // < 0 strictly inside
//! ```
//!
//! Bead centers packed by [`ShakerSim::pack_beads`] live in this exact frame.

use std::sync::OnceLock;

use crate::motion::{perform_motion, smooth, MotionAction, MOTION_DURATION_SECS};

/// Heart chamber scale `S` in viewport units.
pub const HEART_SCALE: f32 = 0.255;
/// Vertical offset of the IQ heart space (`hy = (-y + HEART_Y_OFFSET * S) / S`).
pub const HEART_Y_OFFSET: f32 = 0.14;
/// Inner wall thickness of the acrylic chamber (in heart units, multiplied by `S`).
pub const HEART_WALL_INSET: f32 = 0.028;
/// Uniform scale applied to the curated bead radii so the heap (~55% chamber height at rest)
/// leaves room for beads to tumble and cascade across the heart window.
pub const SHAKER_BEAD_RADIUS_SCALE: f32 = 0.85;
/// Number of active beads.
pub const SHAKER_BEAD_COUNT: usize = 14;
/// Number of packed bead slots in the GPU uniform (`SHAKER_BEAD_COUNT..16` are zeroed).
pub const SHAKER_BEAD_SLOTS: usize = 16;
/// Gravity magnitude in viewport units per second squared.
pub const SHAKER_GRAVITY: f64 = 1.65;
/// Maximum tilt angle in radians for `|tilt_amount| == 1`.
pub const SHAKER_TILT_RAD: f64 = 0.52;
/// Physics sub-step rate in Hz.
pub const SHAKER_SUBSTEP_HZ: f64 = 120.0;
/// Fixed timeline step used by [`simulate_shaker_at_time`].
pub const SHAKER_TIMELINE_DT: f64 = 1.0 / 60.0;
/// Start of the seamless-loop ease back toward the resting layout.
pub const SHAKER_LOOP_BLEND_START: f64 = 5.65;
/// Minimum impact speed that emits a clink.
pub const SHAKER_CLINK_THRESHOLD: f64 = 0.28;
/// Minimum delay between two clinks in seconds.
pub const SHAKER_CLINK_COOLDOWN: f64 = 0.065;

const MAX_ACCEL: f64 = 4.2;
const MAX_SPEED: f64 = 2.2;
const MAX_SPIN: f64 = 40.0;
const LINEAR_DAMPING: f64 = 1.15;
const SPIN_DAMPING: f64 = 1.8;
const WALL_RESTITUTION: f64 = 0.48;
const BEAD_RESTITUTION: f64 = 0.52;
const SOLVER_ITERATIONS: usize = 3;
const IMPACT_DECAY: f64 = 7.5;

/// Visual bead family, packed as `kind_id` in [`ShakerSim::pack_beads`].
#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShakerBeadKind {
    /// Two-tone glossy capsule.
    Capsule = 0,
    /// Scored round tablet.
    Tablet = 1,
    /// Glossy pearl.
    Pearl = 2,
    /// Mini five-point star.
    Star = 3,
    /// Translucent mini heart.
    Heart = 4,
}

/// Palette color id, packed as `color_id` in [`ShakerSim::pack_beads`].
#[repr(u8)]
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ShakerBeadColor {
    CobaltBlue = 0,
    CoralOrange = 1,
    SakuraPink = 2,
    MintGreen = 3,
    ButterYellow = 4,
    CreamWhite = 5,
}

/// Curated static description of one bead.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShakerBeadSpec {
    pub kind: ShakerBeadKind,
    pub color: ShakerBeadColor,
    /// Collision radius in viewport units.
    pub radius: f32,
    /// Resting rotation in radians.
    pub rest_rotation: f32,
}

const fn bead(
    kind: ShakerBeadKind,
    color: ShakerBeadColor,
    radius: f32,
    rest_rotation: f32,
) -> ShakerBeadSpec {
    ShakerBeadSpec {
        kind,
        color,
        radius: radius * SHAKER_BEAD_RADIUS_SCALE,
        rest_rotation,
    }
}

/// The 14 curated beads, largest first (nominal radii scaled by [`SHAKER_BEAD_RADIUS_SCALE`]).
pub const SHAKER_BEADS: [ShakerBeadSpec; SHAKER_BEAD_COUNT] = {
    use ShakerBeadColor as C;
    use ShakerBeadKind as K;
    [
        bead(K::Capsule, C::CobaltBlue, 0.030, 0.42),
        bead(K::Capsule, C::CoralOrange, 0.029, -0.85),
        bead(K::Capsule, C::SakuraPink, 0.028, 1.31),
        bead(K::Capsule, C::MintGreen, 0.027, -0.24),
        bead(K::Capsule, C::ButterYellow, 0.025, 2.05),
        bead(K::Tablet, C::CreamWhite, 0.028, 0.18),
        bead(K::Tablet, C::SakuraPink, 0.026, 0.96),
        bead(K::Tablet, C::ButterYellow, 0.024, -1.12),
        bead(K::Pearl, C::MintGreen, 0.024, 0.0),
        bead(K::Pearl, C::CreamWhite, 0.022, 0.0),
        bead(K::Pearl, C::CoralOrange, 0.020, 0.0),
        bead(K::Star, C::ButterYellow, 0.026, 0.31),
        bead(K::Star, C::SakuraPink, 0.024, -0.47),
        bead(K::Heart, C::CoralOrange, 0.025, -0.12),
    ]
};

#[inline]
fn dot2(x: f64, y: f64) -> f64 {
    x * x + y * y
}

/// Inigo Quilez's exact heart SDF in raw heart space (tip at `(0, 0)`, lobes toward `+y`).
#[must_use]
pub fn sd_heart_raw(hx: f64, hy: f64) -> f64 {
    let px = hx.abs();
    let py = hy;
    if py + px > 1.0 {
        return dot2(px - 0.25, py - 0.75).sqrt() - std::f64::consts::SQRT_2 / 4.0;
    }
    let m = 0.5 * (px + py).max(0.0);
    let d = dot2(px, py - 1.0).min(dot2(px - m, py - m)).sqrt();
    if px - py > 0.0 {
        d
    } else {
        -d
    }
}

fn chamber_sdf_f64(x: f64, y: f64) -> f64 {
    let s = f64::from(HEART_SCALE);
    let hx = x.abs() / s;
    let hy = (-y + f64::from(HEART_Y_OFFSET) * s) / s;
    sd_heart_raw(hx, hy) * s + f64::from(HEART_WALL_INSET) * s
}

fn chamber_normal_f64(x: f64, y: f64) -> [f64; 2] {
    let e = 1e-4;
    let gx = chamber_sdf_f64(x + e, y) - chamber_sdf_f64(x - e, y);
    let gy = chamber_sdf_f64(x, y + e) - chamber_sdf_f64(x, y - e);
    let len = (gx * gx + gy * gy).sqrt();
    if len > 1e-12 && len.is_finite() {
        [gx / len, gy / len]
    } else {
        [0.0, 1.0]
    }
}

/// Signed distance to the inner acrylic chamber wall in viewport units (Y-down; `< 0` inside).
#[must_use]
pub fn heart_chamber_sdf(x: f32, y: f32) -> f32 {
    chamber_sdf_f64(f64::from(x), f64::from(y)) as f32
}

/// Outward unit normal (gradient of [`heart_chamber_sdf`]) at `(x, y)`.
#[must_use]
pub fn heart_chamber_normal(x: f32, y: f32) -> [f32; 2] {
    let n = chamber_normal_f64(f64::from(x), f64::from(y));
    [n[0] as f32, n[1] as f32]
}

/// Encode a bead's packed metadata float: `radius + kind * 1.0 + color * 10.0`.
#[must_use]
pub fn pack_bead_meta(radius: f32, kind: ShakerBeadKind, color: ShakerBeadColor) -> f32 {
    radius + f32::from(kind as u8) + f32::from(color as u8) * 10.0
}

/// Dynamic state of one bead.
#[derive(Copy, Clone, Debug, PartialEq)]
struct BeadState {
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    rot: f64,
    spin: f64,
}

/// Outcome of one [`ShakerSim::step`] call.
#[derive(Copy, Clone, Debug, Default, PartialEq)]
pub struct ShakerStepResult {
    /// A (rate-limited) audible clink happened during this step.
    pub clink: bool,
    /// Max impact speed (viewport units / s) observed during this step.
    pub impact_speed: f32,
    /// Decaying impact intensity in `0.0..=1.0`.
    pub impact_intensity: f32,
}

/// Deterministic crystal heart shaker simulation.
#[derive(Clone, Debug, PartialEq)]
pub struct ShakerSim {
    beads: [BeadState; SHAKER_BEAD_COUNT],
    cooldown: f64,
    impact_intensity: f64,
}

impl Default for ShakerSim {
    fn default() -> Self {
        Self::new()
    }
}

fn wrap_angle(a: f64) -> f64 {
    let tau = std::f64::consts::TAU;
    (a + std::f64::consts::PI).rem_euclid(tau) - std::f64::consts::PI
}

/// Greedy "gravity drop" placement: each bead takes the lowest feasible spot.
fn drop_layout() -> [BeadState; SHAKER_BEAD_COUNT] {
    let mut placed: Vec<(f64, f64, f64)> = Vec::with_capacity(SHAKER_BEAD_COUNT);
    let mut out = [BeadState {
        x: 0.0,
        y: 0.0,
        vx: 0.0,
        vy: 0.0,
        rot: 0.0,
        spin: 0.0,
    }; SHAKER_BEAD_COUNT];
    let step = 0.0025;
    for (i, spec) in SHAKER_BEADS.iter().enumerate() {
        let r = f64::from(spec.radius);
        let mut best: Option<(f64, f64)> = None;
        // Scan bottom-up so the first feasible row is the lowest; within a row prefer the center.
        let mut gy = 0.04;
        while gy > -0.26 && best.is_none() {
            let mut row_best: Option<(f64, f64)> = None;
            let mut gx = -0.17;
            while gx <= 0.17 {
                let feasible = chamber_sdf_f64(gx, gy) + r + 0.0015 < 0.0
                    && placed.iter().all(|&(px, py, pr)| {
                        dot2(gx - px, gy - py) > (pr + r + 0.0012) * (pr + r + 0.0012)
                    });
                // Alternate the tie-break side per bead for a natural, slightly asymmetric heap.
                let bias = if i % 2 == 0 { 1e-6 } else { -1e-6 };
                if feasible
                    && row_best
                        .is_none_or(|(bx, _)| gx.abs() + bias * gx < bx.abs() + bias * bx - 1e-12)
                {
                    row_best = Some((gx, gy));
                }
                gx += step;
            }
            best = row_best;
            gy -= step;
        }
        let (x, y) = best.unwrap_or((0.0, -0.1));
        placed.push((x, y, r));
        out[i] = BeadState {
            x,
            y,
            vx: 0.0,
            vy: 0.0,
            rot: f64::from(spec.rest_rotation),
            spin: 0.0,
        };
    }
    out
}

fn rest_layout() -> &'static [BeadState; SHAKER_BEAD_COUNT] {
    static REST: OnceLock<[BeadState; SHAKER_BEAD_COUNT]> = OnceLock::new();
    REST.get_or_init(|| {
        let mut sim = ShakerSim {
            beads: drop_layout(),
            cooldown: 0.0,
            impact_intensity: 0.0,
        };
        // Relax the heap under plain gravity so the resting layout is physically settled.
        for _ in 0..180 {
            sim.step(SHAKER_TIMELINE_DT, 0.0, 0.0);
        }
        let mut beads = sim.beads;
        for (b, spec) in beads.iter_mut().zip(SHAKER_BEADS.iter()) {
            b.vx = 0.0;
            b.vy = 0.0;
            b.spin = 0.0;
            b.rot = f64::from(spec.rest_rotation);
        }
        beads
    })
}

impl ShakerSim {
    /// Create a simulation with every bead resting at the bottom of the heart chamber.
    #[must_use]
    pub fn new() -> Self {
        Self {
            beads: *rest_layout(),
            cooldown: SHAKER_CLINK_COOLDOWN,
            impact_intensity: 0.0,
        }
    }

    /// Current decaying impact intensity in `0.0..=1.0`.
    #[must_use]
    pub fn impact_intensity(&self) -> f32 {
        self.impact_intensity as f32
    }

    /// True when the impact flash has faded and every bead is below resting contact noise.
    #[must_use]
    pub fn is_settled(&self) -> bool {
        self.impact_intensity < 0.004
            && self
                .beads
                .iter()
                .all(|b| b.vx * b.vx + b.vy * b.vy < 0.022 * 0.022 && b.spin.abs() < 1.2)
    }

    /// Bead center `[x, y]` positions in the heart frame.
    #[must_use]
    pub fn bead_positions(&self) -> [[f32; 2]; SHAKER_BEAD_COUNT] {
        let mut out = [[0.0; 2]; SHAKER_BEAD_COUNT];
        for (o, b) in out.iter_mut().zip(self.beads.iter()) {
            *o = [b.x as f32, b.y as f32];
        }
        out
    }

    /// Advance the simulation by `dt` seconds given the card tilt amount (`-1..=1`) and its
    /// velocity (amount units / s). Internally sub-stepped at 120 Hz.
    pub fn step(&mut self, dt: f64, tilt_amount: f64, tilt_velocity: f64) -> ShakerStepResult {
        if !(dt.is_finite() && dt > 0.0) {
            return ShakerStepResult {
                clink: false,
                impact_speed: 0.0,
                impact_intensity: self.impact_intensity as f32,
            };
        }
        let dt = dt.min(0.25);
        let amount = if tilt_amount.is_finite() {
            tilt_amount.clamp(-1.0, 1.0)
        } else {
            0.0
        };
        let tvel = if tilt_velocity.is_finite() {
            tilt_velocity.clamp(-12.0, 12.0)
        } else {
            0.0
        };
        let angle = amount * SHAKER_TILT_RAD;
        let mut gx = SHAKER_GRAVITY * angle.sin() - tvel * 3.2;
        let mut gy = SHAKER_GRAVITY * angle.cos() - tvel.abs() * 0.85;
        let g_len = (gx * gx + gy * gy).sqrt();
        if g_len > MAX_ACCEL {
            gx *= MAX_ACCEL / g_len;
            gy *= MAX_ACCEL / g_len;
        }

        let steps = (dt * SHAKER_SUBSTEP_HZ).ceil().max(1.0) as usize;
        let h = dt / steps as f64;
        let lin_damp = (-LINEAR_DAMPING * h).exp();
        let spin_damp = (-SPIN_DAMPING * h).exp();
        let mut impact: f64 = 0.0;
        for _ in 0..steps {
            for b in &mut self.beads {
                b.vx = (b.vx + gx * h) * lin_damp;
                b.vy = (b.vy + gy * h) * lin_damp;
                let speed = (b.vx * b.vx + b.vy * b.vy).sqrt();
                if speed > MAX_SPEED {
                    b.vx *= MAX_SPEED / speed;
                    b.vy *= MAX_SPEED / speed;
                }
                b.x += b.vx * h;
                b.y += b.vy * h;
                b.spin = (b.spin * spin_damp).clamp(-MAX_SPIN, MAX_SPIN);
                b.rot = wrap_angle(b.rot + b.spin * h);
            }
            for _ in 0..SOLVER_ITERATIONS {
                impact = impact.max(self.solve_pairs());
                impact = impact.max(self.solve_walls());
            }
        }

        self.cooldown += dt;
        let clink = impact > SHAKER_CLINK_THRESHOLD && self.cooldown >= SHAKER_CLINK_COOLDOWN;
        if clink {
            self.cooldown = 0.0;
        }
        let target = ((impact - 0.1) / 0.9).clamp(0.0, 1.0);
        self.impact_intensity = (self.impact_intensity * (-IMPACT_DECAY * dt).exp()).max(target);
        ShakerStepResult {
            clink,
            impact_speed: impact as f32,
            impact_intensity: self.impact_intensity as f32,
        }
    }

    fn solve_walls(&mut self) -> f64 {
        let mut impact: f64 = 0.0;
        for (b, spec) in self.beads.iter_mut().zip(SHAKER_BEADS.iter()) {
            let r = f64::from(spec.radius);
            for _ in 0..3 {
                let d = chamber_sdf_f64(b.x, b.y) + r;
                if d <= 0.0 {
                    break;
                }
                let [nx, ny] = chamber_normal_f64(b.x, b.y);
                b.x -= nx * d;
                b.y -= ny * d;
                let vn = b.vx * nx + b.vy * ny;
                if vn > 0.0 {
                    impact = impact.max(vn);
                    b.vx -= (1.0 + WALL_RESTITUTION) * vn * nx;
                    b.vy -= (1.0 + WALL_RESTITUTION) * vn * ny;
                    // Rolling contact: tangential slide kicks spin.
                    let vt = -b.vx * ny + b.vy * nx;
                    b.spin += (vt / r) * 0.35 * (vn / (vn + 0.2));
                }
            }
        }
        impact
    }

    #[allow(clippy::needless_range_loop)]
    fn solve_pairs(&mut self) -> f64 {
        let mut impact: f64 = 0.0;
        for i in 0..SHAKER_BEAD_COUNT {
            for j in (i + 1)..SHAKER_BEAD_COUNT {
                let ri = f64::from(SHAKER_BEADS[i].radius);
                let rj = f64::from(SHAKER_BEADS[j].radius);
                let (a, b) = {
                    let (left, right) = self.beads.split_at_mut(j);
                    (&mut left[i], &mut right[0])
                };
                let dx = b.x - a.x;
                let dy = b.y - a.y;
                let min_d = ri + rj;
                let d2 = dx * dx + dy * dy;
                if d2 >= min_d * min_d {
                    continue;
                }
                let dist = d2.sqrt();
                let (nx, ny) = if dist > 1e-9 {
                    (dx / dist, dy / dist)
                } else {
                    // Deterministic fallback for coincident centers.
                    (if i % 2 == 0 { 1.0 } else { -1.0 }, 0.0)
                };
                let mi = ri * ri;
                let mj = rj * rj;
                let inv_i = 1.0 / mi;
                let inv_j = 1.0 / mj;
                let inv_sum = inv_i + inv_j;
                let overlap = min_d - dist;
                a.x -= nx * overlap * (inv_i / inv_sum);
                a.y -= ny * overlap * (inv_i / inv_sum);
                b.x += nx * overlap * (inv_j / inv_sum);
                b.y += ny * overlap * (inv_j / inv_sum);

                let rvx = b.vx - a.vx;
                let rvy = b.vy - a.vy;
                let vn = rvx * nx + rvy * ny;
                if vn < 0.0 {
                    impact = impact.max(-vn);
                    let jn = -(1.0 + BEAD_RESTITUTION) * vn / inv_sum;
                    a.vx -= jn * nx * inv_i;
                    a.vy -= jn * ny * inv_i;
                    b.vx += jn * nx * inv_j;
                    b.vy += jn * ny * inv_j;
                    // Spin transfer from the tangential slip at the contact point.
                    let vt = -rvx * ny + rvy * nx - (a.spin * ri + b.spin * rj);
                    let kick = vt * 0.18 * (-vn / (-vn + 0.2));
                    a.spin += kick / ri;
                    b.spin += kick / rj;
                }
            }
        }
        impact
    }

    /// Pack beads for the GPU: `[cx, cy, rot_rad, radius + kind * 1 + color * 10]`.
    ///
    /// `cx`/`cy`/`radius` are in the heart frame's viewport units (see module docs). Slots
    /// `14..16` are zeroed.
    #[must_use]
    pub fn pack_beads(&self) -> [[f32; 4]; SHAKER_BEAD_SLOTS] {
        pack_states(&self.beads)
    }
}

fn pack_states(beads: &[BeadState; SHAKER_BEAD_COUNT]) -> [[f32; 4]; SHAKER_BEAD_SLOTS] {
    let mut out = [[0.0_f32; 4]; SHAKER_BEAD_SLOTS];
    for ((o, b), spec) in out.iter_mut().zip(beads.iter()).zip(SHAKER_BEADS.iter()) {
        *o = [
            b.x as f32,
            b.y as f32,
            b.rot as f32,
            pack_bead_meta(spec.radius, spec.kind, spec.color),
        ];
    }
    out
}

/// One timestamped clink on the deterministic 6-second shaker timeline.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShakerClink {
    /// Timeline time in seconds.
    pub time: f64,
    /// Impact speed (viewport units / s).
    pub speed: f32,
    /// Impact intensity `0.0..=1.0` after the step.
    pub intensity: f32,
}

/// Deterministic snapshot of the shaker timeline at a given time.
#[derive(Copy, Clone, Debug, PartialEq)]
pub struct ShakerSnapshot {
    pub time: f64,
    /// Packed beads, identical layout to [`ShakerSim::pack_beads`].
    pub beads: [[f32; 4]; SHAKER_BEAD_SLOTS],
    /// Decaying impact intensity `0.0..=1.0`.
    pub impact_intensity: f32,
    /// A clink happened within the last 1/30 s of the timeline (one 30 fps video frame).
    pub clink: bool,
}

fn integrate_timeline(
    until: f64,
    mut on_clink: impl FnMut(ShakerClink),
) -> (ShakerSim, Option<f64>, usize) {
    let until = until.clamp(0.0, MOTION_DURATION_SECS);
    let steps = (until / SHAKER_TIMELINE_DT + 1e-9).floor() as usize;
    let mut sim = ShakerSim::new();
    let mut last_clink = None;
    for i in 0..steps {
        let t = (i + 1) as f64 * SHAKER_TIMELINE_DT;
        let pose = perform_motion(MotionAction::Shaker, t, None);
        let res = sim.step(SHAKER_TIMELINE_DT, pose.amount, pose.velocity);
        if res.clink {
            last_clink = Some(t);
            on_clink(ShakerClink {
                time: t,
                speed: res.impact_speed,
                intensity: res.impact_intensity,
            });
        }
    }
    (sim, last_clink, steps)
}

/// Evaluate the deterministic 6-second shaker timeline at `time` (clamped to `0..=6`).
///
/// Integrates from `t = 0` at fixed 1/60 s steps driven by
/// `perform_motion(MotionAction::Shaker, t, None)`, then eases beads back to the resting layout
/// over `5.65..6.0 s` so `t = 0` and `t = 6` match exactly (seamless MP4 loop).
#[must_use]
pub fn simulate_shaker_at_time(time: f64) -> ShakerSnapshot {
    let time = if time.is_finite() {
        time.clamp(0.0, MOTION_DURATION_SECS)
    } else {
        0.0
    };
    let (sim, last_clink, _) = integrate_timeline(time, |_| {});
    let blend = smooth(time, SHAKER_LOOP_BLEND_START, MOTION_DURATION_SECS);
    let rest = rest_layout();
    let beads = if blend >= 1.0 {
        pack_states(rest)
    } else if blend > 0.0 {
        let mut mixed = sim.beads;
        for (m, r) in mixed.iter_mut().zip(rest.iter()) {
            m.x += (r.x - m.x) * blend;
            m.y += (r.y - m.y) * blend;
            m.rot = wrap_angle(m.rot + wrap_angle(r.rot - m.rot) * blend);
        }
        pack_states(&mixed)
    } else {
        sim.pack_beads()
    };
    let clink = blend < 1.0 && last_clink.is_some_and(|t| time - t < 1.0 / 30.0 - 1e-9);
    ShakerSnapshot {
        time,
        beads,
        impact_intensity: (f64::from(sim.impact_intensity()) * (1.0 - blend)) as f32,
        clink,
    }
}

/// All clinks emitted on the deterministic 6-second shaker timeline (for soundtrack synthesis).
///
/// Clinks inside the loop-blend window are attenuated so the rattle fades out with the ease.
#[must_use]
pub fn shaker_clink_events() -> Vec<ShakerClink> {
    let mut out = Vec::new();
    let _ = integrate_timeline(MOTION_DURATION_SECS, |c| {
        let fade = 1.0 - smooth(c.time, SHAKER_LOOP_BLEND_START, MOTION_DURATION_SECS);
        if fade > 0.05 {
            out.push(ShakerClink {
                intensity: (f64::from(c.intensity) * fade) as f32,
                ..c
            });
        }
    });
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_inside(sim_beads: &[[f32; 4]; SHAKER_BEAD_SLOTS], label: &str) {
        for (i, b) in sim_beads.iter().take(SHAKER_BEAD_COUNT).enumerate() {
            let r = SHAKER_BEADS[i].radius;
            let d = heart_chamber_sdf(b[0], b[1]);
            assert!(
                d < 0.0 && d + r <= 2e-3,
                "{label}: bead {i} at ({}, {}) escapes chamber (sdf={d}, r={r})",
                b[0],
                b[1]
            );
        }
    }

    #[test]
    fn heart_sdf_orientation_matches_contract() {
        let s = HEART_SCALE;
        // Tip at the bottom (+y), lobes at the top (-y).
        assert!(heart_chamber_sdf(0.0, -0.10) < 0.0);
        assert!(heart_chamber_sdf(0.0, 0.14 * s + 0.01) > 0.0);
        assert!(heart_chamber_sdf(0.0, -0.30) > 0.0);
        assert!(
            heart_chamber_sdf(0.25 * s, -0.61 * s) < 0.0,
            "lobe center inside"
        );
        // Mirror symmetric.
        assert!((heart_chamber_sdf(0.07, -0.12) - heart_chamber_sdf(-0.07, -0.12)).abs() < 1e-7);
        // Outward normal at the bottom points down (+y), at the top of a lobe up (-y).
        let n_bottom = heart_chamber_normal(0.0, 0.03);
        assert!(n_bottom[1] > 0.9, "{n_bottom:?}");
        let n_top = heart_chamber_normal(0.25 * s, -(0.75 + 0.35) * s + 0.14 * s);
        assert!(n_top[1] < -0.9, "{n_top:?}");
    }

    #[test]
    fn pack_layout_and_meta_encoding() {
        let packed = ShakerSim::new().pack_beads();
        for slot in &packed[SHAKER_BEAD_COUNT..] {
            assert_eq!(*slot, [0.0; 4]);
        }
        for (b, spec) in packed.iter().zip(SHAKER_BEADS.iter()) {
            let meta = b[3];
            let color = (meta / 10.0).floor();
            let kind = (meta - color * 10.0).floor();
            let radius = meta - color * 10.0 - kind;
            assert_eq!(color as u8, spec.color as u8);
            assert_eq!(kind as u8, spec.kind as u8);
            assert!((radius - spec.radius).abs() < 1e-5);
        }
        assert_eq!(
            SHAKER_BEADS
                .iter()
                .filter(|b| b.kind == ShakerBeadKind::Capsule)
                .count(),
            5
        );
    }

    #[test]
    fn resting_beads_are_inside_and_non_overlapping() {
        let sim = ShakerSim::new();
        let packed = sim.pack_beads();
        assert_inside(&packed, "rest");
        for i in 0..SHAKER_BEAD_COUNT {
            for j in (i + 1)..SHAKER_BEAD_COUNT {
                let dx = packed[i][0] - packed[j][0];
                let dy = packed[i][1] - packed[j][1];
                let min_d = SHAKER_BEADS[i].radius + SHAKER_BEADS[j].radius;
                assert!(
                    (dx * dx + dy * dy).sqrt() > min_d - 2.5e-3,
                    "beads {i} and {j} overlap at rest"
                );
            }
        }
    }

    #[test]
    fn beads_move_when_tilted_and_stay_inside() {
        let mut sim = ShakerSim::new();
        let start = sim.bead_positions();
        let mut clinks = 0;
        for i in 0..240 {
            let t = f64::from(i) / 60.0;
            let amount = (t * 5.0).sin();
            let vel = 5.0 * (t * 5.0).cos();
            if sim.step(1.0 / 60.0, amount, vel).clink {
                clinks += 1;
            }
            assert_inside(&sim.pack_beads(), "shaking");
        }
        let end = sim.bead_positions();
        let moved = start
            .iter()
            .zip(end.iter())
            .filter(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt() > 0.02)
            .count();
        assert!(moved >= 6, "only {moved} beads moved");
        assert!(clinks > 0, "shaking must emit clinks");
    }

    #[test]
    fn timeline_is_dynamic_emits_clinks_and_loops_seamlessly() {
        let s0 = simulate_shaker_at_time(0.0);
        let s6 = simulate_shaker_at_time(MOTION_DURATION_SECS);
        assert_eq!(s0.beads, s6.beads);
        assert_eq!(s0.beads, ShakerSim::new().pack_beads());
        assert!(s6.impact_intensity.abs() < 1e-6);

        let mid = simulate_shaker_at_time(2.6);
        let max_shift = s0
            .beads
            .iter()
            .zip(mid.beads.iter())
            .map(|(a, b)| ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2)).sqrt())
            .fold(0.0_f32, f32::max);
        assert!(max_shift > 0.05, "beads barely moved ({max_shift})");

        let clinks = shaker_clink_events();
        assert!(clinks.len() >= 4, "only {} clinks", clinks.len());
        assert!(clinks
            .windows(2)
            .all(|w| w[1].time - w[0].time >= SHAKER_CLINK_COOLDOWN - 1e-9));
        assert!(clinks.iter().all(|c| c.time > 0.45));

        let mut t = 0.0;
        while t <= MOTION_DURATION_SECS {
            let snap = simulate_shaker_at_time(t);
            assert!(snap.beads.iter().flatten().all(|v| v.is_finite()));
            assert!(snap.impact_intensity.is_finite());
            if t < SHAKER_LOOP_BLEND_START {
                assert_inside(&snap.beads, "timeline");
            }
            t += 0.25;
        }
    }

    #[test]
    fn step_rejects_non_finite_input() {
        let mut sim = ShakerSim::new();
        let res = sim.step(f64::NAN, 0.5, 0.0);
        assert!(!res.clink);
        let res = sim.step(1.0 / 60.0, f64::INFINITY, f64::NAN);
        assert!(res.impact_intensity.is_finite());
        assert!(sim.pack_beads().iter().flatten().all(|v| v.is_finite()));
    }

    #[test]
    fn settled_state_tracks_rest_motion_and_recovery() {
        let mut sim = ShakerSim::new();
        assert!(
            sim.is_settled(),
            "impact={} max_v={} max_spin={}",
            sim.impact_intensity,
            sim.beads
                .iter()
                .map(|b| (b.vx * b.vx + b.vy * b.vy).sqrt())
                .fold(0.0_f64, f64::max),
            sim.beads
                .iter()
                .map(|b| b.spin.abs())
                .fold(0.0_f64, f64::max)
        );
        sim.step(1.0 / 60.0, 0.85, 6.0);
        assert!(!sim.is_settled());
        for _ in 0..360 {
            sim.step(1.0 / 60.0, 0.0, 0.0);
        }
        assert!(
            sim.is_settled(),
            "impact={} max_v={} max_spin={}",
            sim.impact_intensity,
            sim.beads
                .iter()
                .map(|b| (b.vx * b.vx + b.vy * b.vy).sqrt())
                .fold(0.0_f64, f64::max),
            sim.beads
                .iter()
                .map(|b| b.spin.abs())
                .fold(0.0_f64, f64::max)
        );
        let mut sim2 = ShakerSim::new();
        let (mut amt, mut vel) = (0.65_f64, 4.8_f64);
        vel *= (-14.0 / 60.0_f64).exp();
        sim2.step(1.0 / 60.0, amt, vel);
        for _ in 0..420 {
            let h = 1.0 / 120.0;
            for _ in 0..2 {
                vel -= (42.0 * amt + 5.5 * vel) * h;
                amt += vel * h;
            }
            sim2.step(1.0 / 60.0, amt, vel);
        }
        assert!(
            sim2.is_settled(),
            "spring release: amt={amt} vel={vel} impact={} max_v={} max_spin={}",
            sim2.impact_intensity,
            sim2.beads
                .iter()
                .map(|b| (b.vx * b.vx + b.vy * b.vy).sqrt())
                .fold(0.0_f64, f64::max),
            sim2.beads
                .iter()
                .map(|b| b.spin.abs())
                .fold(0.0_f64, f64::max)
        );
    }
}
