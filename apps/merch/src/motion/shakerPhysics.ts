import { clamp, seconds, shakerAmount, smooth } from './model'

/**
 * Crystal heart shaker physics, shared with the native Rust renderer.
 *
 * All lengths are normalized viewport units with +y pointing down. The heart chamber is
 * Inigo Quilez's heart SDF scaled by `heartScale`: the tip sits at `y = +0.14 S` and the
 * lobes rise towards `-y`. A bead may only occupy the cavity `sdHeartRaw * S < -heartWall * S`.
 */
export const heartScale = 0.255
/** Thickness of the acrylic wall, in units of `heartScale`. */
export const heartWall = 0.028
/** Lobe tops and tip, in heart-local units. Beads rotate about the midpoint. */
export const heartTop = (0.14 - 0.75 - Math.SQRT2 / 4) * heartScale
export const heartBottom = 0.14 * heartScale
export const heartCenterY = (heartTop + heartBottom) / 2
/** Tilt in radians for a pose amount of ±1. */
export const tiltGain = 0.52
/** The heart also slides sideways with the tilt, like a hand shaking a charm. */
export const shakerSway = 0.022
/**
 * How strongly the hand's shove (tilt acceleration) kicks the beads. The visible sway is only
 * part of the wrist motion, so the coupling is larger than `shakerSway`.
 */
export const shakerShove = 0.3
export const shakerGravity = 3.4
export const simulationHz = 120
export const timelineStep = 1 / 60
export const wallRestitution = 0.48
export const beadRestitution = 0.52
export const linearDamping = 1.15
export const angularDamping = 1.8
export const clinkSpeed = 0.28
export const clinkCooldown = 0.065
/** The film eases every bead back onto its resting seat over this window. */
export const settleStart = 5.65

export type BeadKind = 'capsule' | 'tablet' | 'pearl' | 'star' | 'heart'

export interface BeadSpec {
  kind: BeadKind
  /** Primary ink and its companion (capsule cap or shaded rim). */
  colors: readonly [string, string]
  /** Collision radius of the rounded body (end caps for capsules). */
  radius: number
  /** Half length of the straight capsule section; zero for round beads. */
  half: number
  mass: number
  inertia: number
}

export interface BeadState {
  x: number
  y: number
  vx: number
  vy: number
  angle: number
  spin: number
  /** Time of the last audible impact, for the per-bead cooldown. */
  clink: number
}

export interface ShakerClink {
  time: number
  /** Normal impact speed in units per second. */
  strength: number
  bead: number
  x: number
  y: number
}

export interface ShakerFrame {
  time: number
  amount: number
  beads: BeadState[]
  clinks: ShakerClink[]
}

const k = 1
const cream = '#fbf4e4'

function bead(kind: BeadKind, colors: readonly [string, string], radius: number, half = 0, density = 1): BeadSpec {
  const r = radius * k
  const h = half * k
  const mass = (Math.PI * r * r + 4 * r * h) * density * 1000
  const inertia = mass * (0.5 * r * r + h * h / 3 + (h ? r * h * 0.5 : 0))
  return { kind, colors, radius: r, half: h, mass, inertia }
}

/** 14 curated beads: 5 capsules, 3 scored tablets, 3 pearls, 2 mini stars and 1 mini heart. */
export const shakerBeads: readonly BeadSpec[] = [
  bead('capsule', ['#2f5fd8', cream], 0.0092, 0.0125),
  bead('tablet', ['#fbf5e8', '#e4d6bb'], 0.0145),
  bead('pearl', ['#a9ead2', '#58b998'], 0.0112, 0, 1.25),
  bead('capsule', ['#ff7a59', cream], 0.0092, 0.0125),
  bead('star', ['#ffd75e', '#e2a12a'], 0.0135, 0, 0.8),
  bead('tablet', ['#f8bfd0', '#e18aa5'], 0.0145),
  bead('capsule', ['#f59bb5', cream], 0.0092, 0.0125),
  bead('pearl', ['#fff7ea', '#dccbb0'], 0.0112, 0, 1.25),
  bead('heart', ['#ff8a6b', '#e35a43'], 0.0145, 0, 0.7),
  bead('capsule', ['#7fd8b6', cream], 0.0092, 0.0125),
  bead('tablet', ['#ffe28f', '#e6b548'], 0.0145),
  bead('pearl', ['#ffab90', '#ea7458'], 0.0112, 0, 1.25),
  bead('star', ['#ffb3c8', '#df7898'], 0.0135, 0, 0.8),
  bead('capsule', ['#ffd257', cream], 0.0092, 0.0125),
]

/** Signed distance to the unit heart, with the tip at the origin and lobes towards +y. */
export function sdHeartRaw(px: number, py: number): number {
  const x = Math.abs(px)
  if (py + x > 1)
    return Math.hypot(x - 0.25, py - 0.75) - Math.SQRT2 / 4
  const m = 0.5 * Math.max(x + py, 0)
  const a = x * x + (py - 1) ** 2
  const b = (x - m) ** 2 + (py - m) ** 2
  return Math.sqrt(Math.min(a, b)) * Math.sign(x - py)
}

/** Distance from a heart-local point to the inner wall. Negative inside the cavity. */
export function cavityDistance(x: number, y: number): number {
  const S = heartScale
  return (sdHeartRaw(Math.abs(x) / S, (-y + 0.14 * S) / S) + heartWall) * S
}

export function insideCavity(x: number, y: number): boolean {
  return cavityDistance(x, y) < 0
}

const probe = 1e-4

function wallNormal(x: number, y: number): [number, number] {
  const nx = cavityDistance(x + probe, y) - cavityDistance(x - probe, y)
  const ny = cavityDistance(x, y + probe) - cavityDistance(x, y - probe)
  const length = Math.hypot(nx, ny)
  // The lobe cusp has no gradient on the axis. Push straight down into the chamber.
  return length > 1e-12 ? [nx / length, ny / length] : [0, -1]
}

/** Centres of the two end caps of a bead's core segment (equal for round beads). */
export function beadEnds(spec: BeadSpec, b: BeadState): [number, number, number, number] {
  const cx = Math.cos(b.angle) * spec.half
  const cy = Math.sin(b.angle) * spec.half
  return [b.x - cx, b.y - cy, b.x + cx, b.y + cy]
}

/** Parameters of the closest points between two segments (Ericson, Real-Time Collision Detection). */
function closest(
  ax: number,
  ay: number,
  bx: number,
  by: number,
  cx: number,
  cy: number,
  dx: number,
  dy: number,
): [number, number] {
  const ux = bx - ax
  const uy = by - ay
  const vx = dx - cx
  const vy = dy - cy
  const rx = ax - cx
  const ry = ay - cy
  const a = ux * ux + uy * uy
  const e = vx * vx + vy * vy
  const f = vx * rx + vy * ry
  const eps = 1e-14
  if (a <= eps && e <= eps)
    return [0, 0]
  if (a <= eps)
    return [0, clamp(f / e)]
  const c = ux * rx + uy * ry
  if (e <= eps)
    return [clamp(-c / a), 0]
  const b = ux * vx + uy * vy
  const denom = a * e - b * b
  let s = denom > eps ? clamp((b * f - c * e) / denom) : 0
  let t = (b * s + f) / e
  if (t < 0) {
    t = 0
    s = clamp(-c / a)
  }
  else if (t > 1) {
    t = 1
    s = clamp((b - c) / a)
  }
  return [s, t]
}

const seedAngles = [0.42, -0.3, 1.1, -0.95, 0.2, 0.75, -0.55, 1.45, 0, -1.2, 0.6, -0.1, 0.95, -0.7]

/** Whether a bead fits at its current pose, clear of the wall and of every placed bead. */
function fits(spec: BeadSpec, state: BeadState, placed: readonly BeadState[]): boolean {
  const [ax, ay, bx, by] = beadEnds(spec, state)
  if ([[ax, ay], [bx, by], [state.x, state.y]].some(([x, y]) => cavityDistance(x, y) + spec.radius > -0.002))
    return false
  return placed.every((other, o) => {
    const os = shakerBeads[o]
    const [cx, cy, dx, dy] = beadEnds(os, other)
    const [s, t] = closest(ax, ay, bx, by, cx, cy, dx, dy)
    const gap = Math.hypot(ax + (bx - ax) * s - cx - (dx - cx) * t, ay + (by - ay) * s - cy - (dy - cy) * t)
    return gap > spec.radius + os.radius + 0.002
  })
}

/** Fill the chamber from the tip upwards on a fixed lattice. */
function seedBeads(): BeadState[] {
  const placed: BeadState[] = []
  shakerBeads.forEach((spec, i) => {
    const state: BeadState = { x: 0, y: 0, vx: 0, vy: 0, angle: seedAngles[i % seedAngles.length], spin: 0, clink: -Infinity }
    let found = false
    for (let y = heartBottom; y > heartTop && !found; y -= 0.004) {
      for (let j = 0; j < 81 && !found; j++) {
        state.x = ((j + 1) >> 1) * 0.004 * (j % 2 ? 1 : -1)
        state.y = y
        found = fits(spec, state, placed)
      }
    }
    placed.push(state)
  })
  return placed
}

/** Push a bead's end caps back inside the chamber without touching its velocity. */
function confine(spec: BeadSpec, b: BeadState): void {
  for (let iteration = 0; iteration < 3; iteration++) {
    const [ax, ay, bx, by] = beadEnds(spec, b)
    for (const [x, y] of [[ax, ay], [bx, by]]) {
      const depth = cavityDistance(x, y) + spec.radius
      if (depth > 0) {
        const [nx, ny] = wallNormal(x, y)
        b.x -= nx * depth
        b.y -= ny * depth
      }
    }
  }
}

function copyBeads(beads: readonly BeadState[]): BeadState[] {
  return beads.map(b => ({ ...b }))
}

/** 120 Hz substepped rigid beads inside a tilting, swaying acrylic heart. */
export class ShakerSim {
  readonly beads: BeadState[]
  readonly clinks: ShakerClink[] = []
  time = 0
  /** Skip work while the pile is settled and the tilt holds still. */
  canSleep = true
  /** Tilt input reached at the end of the last substep. */
  amount = 0
  private tiltVelocity = 0

  /**
   * @param beads starting pile, copied.
   * @param record keep a history of clinks (the deterministic timeline). Live previews pass false.
   */
  constructor(beads: readonly BeadState[] = restBeads(), readonly record = true) {
    this.beads = copyBeads(beads)
  }

  clone(): ShakerSim {
    const sim = new ShakerSim(this.beads, this.record)
    sim.clinks.push(...this.clinks)
    sim.time = this.time
    sim.canSleep = this.canSleep
    sim.amount = this.amount
    sim.tiltVelocity = this.tiltVelocity
    return sim
  }

  /** Advance by `dt`, ramping the tilt linearly towards `amount`. Returns the new clinks. */
  step(dt: number, amount: number): ShakerClink[] {
    const events: ShakerClink[] = []
    if (!(dt > 0)) {
      this.amount = amount
      return events
    }
    // A settled pile under a steady tilt stays exactly where it is.
    if (this.canSleep && amount === this.amount && this.tiltVelocity === 0 && this.asleep()) {
      this.time += dt
      return events
    }
    const n = Math.max(1, Math.ceil(dt * simulationHz - 1e-6))
    const h = dt / n
    const from = this.amount
    for (let i = 1; i <= n; i++)
      this.substep(h, from + (amount - from) * i / n, events)
    if (this.record)
      this.clinks.push(...events)
    return events
  }

  private asleep(): boolean {
    return this.beads.every(b => Math.abs(b.vx) + Math.abs(b.vy) < 2e-3 && Math.abs(b.spin) < 0.03)
  }

  private substep(h: number, amount: number, events: ShakerClink[]): void {
    const theta = amount * tiltGain
    const omega = (theta - this.amount * tiltGain) / h
    const alpha = clamp((omega - this.tiltVelocity) / h, -90, 90)
    this.tiltVelocity = omega
    this.amount = amount
    this.time += h
    // Gravity and the sideways shove of the hand, expressed in the heart's rotating frame.
    const shove = clamp(shakerShove * alpha / tiltGain, -14, 14)
    const sin = Math.sin(theta)
    const cos = Math.cos(theta)
    const gx = shakerGravity * sin - shove * cos
    const gy = shakerGravity * cos + shove * sin
    const linear = Math.exp(-linearDamping * h)
    const angular = Math.exp(-angularDamping * h)
    for (const b of this.beads) {
      const rx = b.x
      const ry = b.y - heartCenterY
      // Euler, centrifugal and Coriolis terms make a flick toss beads across the window.
      b.vx += (gx + alpha * ry + omega * omega * rx + 2 * omega * b.vy) * h
      b.vy += (gy - alpha * rx + omega * omega * ry - 2 * omega * b.vx) * h
      b.vx *= linear
      b.vy *= linear
      b.spin *= angular
      b.x += b.vx * h
      b.y += b.vy * h
      b.angle += b.spin * h
    }
    for (let iteration = 0; iteration < 3; iteration++) {
      for (let i = 0; i < this.beads.length; i++) {
        for (let j = i + 1; j < this.beads.length; j++)
          this.collide(i, j, iteration === 0, events)
      }
      for (let i = 0; i < this.beads.length; i++)
        this.contain(i, iteration === 0, events)
    }
  }

  private clink(i: number, j: number, strength: number, x: number, y: number, events: ShakerClink[]): void {
    const a = this.beads[i]
    const b = j >= 0 ? this.beads[j] : undefined
    if (strength <= clinkSpeed || this.time - a.clink < clinkCooldown || (b && this.time - b.clink < clinkCooldown))
      return
    a.clink = this.time
    if (b)
      b.clink = this.time
    events.push({ time: this.time, strength, bead: i, x, y })
  }

  /** Keep both end caps inside the chamber and bounce off the acrylic wall. */
  private contain(i: number, audible: boolean, events: ShakerClink[]): void {
    const spec = shakerBeads[i]
    const b = this.beads[i]
    const invM = 1 / spec.mass
    const invI = 1 / spec.inertia
    const points = spec.half ? [-1, 1, 0] : [0]
    for (const side of points) {
      const qx = b.x + Math.cos(b.angle) * spec.half * side
      const qy = b.y + Math.sin(b.angle) * spec.half * side
      const depth = cavityDistance(qx, qy) + spec.radius
      if (depth <= 0)
        continue
      const [nx, ny] = wallNormal(qx, qy)
      const rx = qx - b.x + nx * spec.radius
      const ry = qy - b.y + ny * spec.radius
      b.x -= nx * depth
      b.y -= ny * depth
      const vn = (b.vx - b.spin * ry) * nx + (b.vy + b.spin * rx) * ny
      if (vn <= 0)
        continue
      const e = vn > 0.05 ? wallRestitution : 0
      const rn = rx * ny - ry * nx
      const jn = (1 + e) * vn / (invM + rn * rn * invI)
      b.vx -= jn * nx * invM
      b.vy -= jn * ny * invM
      b.spin -= rn * jn * invI
      // Coulomb friction rolls round beads and tips capsules end over end.
      const tx = -ny
      const ty = nx
      const vt = (b.vx - b.spin * ry) * tx + (b.vy + b.spin * rx) * ty
      const rt = rx * ty - ry * tx
      const jt = clamp(vt / (invM + rt * rt * invI), -0.2 * jn, 0.2 * jn)
      b.vx -= jt * tx * invM
      b.vy -= jt * ty * invM
      b.spin -= rt * jt * invI
      if (audible)
        this.clink(i, -1, vn, qx + nx * spec.radius, qy + ny * spec.radius, events)
    }
  }

  private collide(i: number, j: number, audible: boolean, events: ShakerClink[]): void {
    const sa = shakerBeads[i]
    const sb = shakerBeads[j]
    const a = this.beads[i]
    const b = this.beads[j]
    const reach = sa.radius + sb.radius + sa.half + sb.half
    if (Math.abs(a.x - b.x) > reach || Math.abs(a.y - b.y) > reach)
      return
    const [ax, ay, bx, by] = beadEnds(sa, a)
    const [cx, cy, dx, dy] = beadEnds(sb, b)
    const [s, t] = closest(ax, ay, bx, by, cx, cy, dx, dy)
    const px = ax + (bx - ax) * s
    const py = ay + (by - ay) * s
    const qx = cx + (dx - cx) * t
    const qy = cy + (dy - cy) * t
    const distance = Math.hypot(px - qx, py - qy)
    const overlap = sa.radius + sb.radius - distance
    if (overlap <= 0)
      return
    const nx = distance > 1e-9 ? (px - qx) / distance : 0
    const ny = distance > 1e-9 ? (py - qy) / distance : -1
    const invA = 1 / sa.mass
    const invB = 1 / sb.mass
    const share = overlap / (invA + invB)
    a.x += nx * share * invA
    a.y += ny * share * invA
    b.x -= nx * share * invB
    b.y -= ny * share * invB
    const ox = qx + nx * sb.radius
    const oy = qy + ny * sb.radius
    const arx = ox - a.x
    const ary = oy - a.y
    const brx = ox - b.x
    const bry = oy - b.y
    const relX = (a.vx - a.spin * ary) - (b.vx - b.spin * bry)
    const relY = (a.vy + a.spin * arx) - (b.vy + b.spin * brx)
    const vn = relX * nx + relY * ny
    if (vn >= 0)
      return
    const invIA = 1 / sa.inertia
    const invIB = 1 / sb.inertia
    const e = -vn > 0.05 ? beadRestitution : 0
    const ra = arx * ny - ary * nx
    const rb = brx * ny - bry * nx
    const jn = -(1 + e) * vn / (invA + invB + ra * ra * invIA + rb * rb * invIB)
    a.vx += jn * nx * invA
    a.vy += jn * ny * invA
    a.spin += ra * jn * invIA
    b.vx -= jn * nx * invB
    b.vy -= jn * ny * invB
    b.spin -= rb * jn * invIB
    const tx = -ny
    const ty = nx
    const vt = relX * tx + relY * ty
    const ta = arx * ty - ary * tx
    const tb = brx * ty - bry * tx
    const jt = clamp(-vt / (invA + invB + ta * ta * invIA + tb * tb * invIB), -0.12 * jn, 0.12 * jn)
    a.vx += jt * tx * invA
    a.vy += jt * ty * invA
    a.spin += ta * jt * invIA
    b.vx -= jt * tx * invB
    b.vy -= jt * ty * invB
    b.spin -= tb * jt * invIB
    if (audible)
      this.clink(i, j, -vn, ox, oy, events)
  }
}

let resting: BeadState[] | undefined

/** The settled pile at the tip of the heart, shared by the first and the last film frame. */
export function restBeads(): BeadState[] {
  if (!resting) {
    const sim = new ShakerSim(seedBeads(), false)
    sim.canSleep = false
    for (let i = 0; i < 4 * simulationHz; i++)
      sim.step(1 / simulationHz, 0)
    resting = sim.beads.map(b => ({ ...b, vx: 0, vy: 0, spin: 0, clink: -Infinity }))
  }
  return copyBeads(resting)
}

let timeline: { step: number, sim: ShakerSim } | undefined

function advance(step: number): ShakerSim {
  if (!timeline || timeline.step > step)
    timeline = { step: 0, sim: new ShakerSim(restBeads()) }
  while (timeline.step < step) {
    timeline.step++
    timeline.sim.step(timelineStep, shakerAmount(timeline.step * timelineStep))
  }
  return timeline.sim
}

function settleBead(b: BeadState, seat: BeadState, t: number): BeadState {
  if (t >= 1)
    return { ...seat }
  const turn = 2 * Math.PI
  const angle = seat.angle + turn * Math.round((b.angle - seat.angle) / turn)
  const keep = 1 - t
  return {
    x: seat.x + (b.x - seat.x) * keep,
    y: seat.y + (b.y - seat.y) * keep,
    vx: b.vx * keep,
    vy: b.vy * keep,
    angle: angle + (b.angle - angle) * keep,
    spin: b.spin * keep,
    clink: b.clink,
  }
}

/**
 * Deterministic film state: integrated from rest at `t = 0` in fixed 1/60 s steps, independent
 * of seek order. Beads glide back onto their resting seats in `5.65..6 s`, so the first and
 * last frames match exactly for seamless loops.
 */
export function simulateShakerAtTime(time: number): ShakerFrame {
  const t = clamp(time, 0, seconds)
  const whole = Math.floor(t / timelineStep + 1e-6)
  let sim = advance(whole)
  const rest = t - whole * timelineStep
  if (rest > 1e-6) {
    sim = sim.clone()
    sim.step(rest, shakerAmount(t))
  }
  const blend = smooth(t, settleStart, seconds)
  const seats = blend > 0 ? restBeads() : []
  return {
    time: t,
    amount: shakerAmount(t),
    beads: sim.beads.map((b, i) => {
      if (!blend)
        return { ...b }
      const seated = settleBead(b, seats[i], blend)
      // A turning capsule must not swing its caps through the wall on the way to its seat.
      if (blend < 1)
        confine(shakerBeads[i], seated)
      return seated
    }),
    clinks: sim.clinks.filter(clink => clink.time <= Math.min(t, settleStart)),
  }
}
