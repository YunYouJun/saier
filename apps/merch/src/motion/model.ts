export const actions = [
  { id: 'peel', label: '揭贴纸', hint: '从边缘向内揭' },
  { id: 'open', label: '拆包装', hint: '沿封口滑开再向下抽' },
  { id: 'tear', label: '撕卡片', hint: '沿虚线横向撕开' },
  { id: 'swing', label: '摇挂件', hint: '左右拖动，松手摇摆' },
  { id: 'shaker', label: '摇摇乐', hint: '左右晃动，看胶囊碰撞' },
] as const
export type Action = typeof actions[number]['id']
export const seconds = 6
export const fps = 30
export const videoSizes = {
  portrait: [1080, 1440],
  square: [1080, 1080],
  story: [1080, 1920],
} as const
export type VideoShape = keyof typeof videoSizes

export interface Pose {
  /** Fraction peeled/opened/torn, or the signed excursion of the pendulum. */
  amount: number
  velocity: number
  /** Angle normal to the fold, in the card's local coordinates. */
  angle: number
  side: number
  time: number
}

export type Direction = Pick<Pose, 'angle' | 'side'>

export function rest(): Pose {
  return { amount: 0, velocity: 0, angle: 0.72, side: 1, time: 0 }
}

export function clamp(x: number, min = 0, max = 1): number {
  return Math.min(max, Math.max(min, x))
}

export function smooth(x: number, start = 0, end = 1): number {
  const t = clamp((x - start) / (end - start))
  return t * t * (3 - 2 * t)
}

/** A lighter star on the same split ring trails the chain and bumps against the second link. */
export function starDrop(pose: Pose): { x: number, touching: boolean } {
  const link = 23 * Math.sin(0.42 * pose.amount + pose.velocity * 0.018)
  const free = 24 + 37 * Math.sin(pose.amount * 0.24 - pose.velocity * 0.096)
  const contact = link + 18
  return { x: Math.max(free, contact), touching: free <= contact }
}

/** Damped pendulum, integrated with bounded steps for both slow and high-refresh screens. */
export function swing(pose: Pose, elapsed: number): void {
  if (elapsed <= 0)
    return
  const steps = Math.ceil(elapsed * 120)
  const dt = elapsed / steps
  for (let i = 0; i < steps; i++) {
    const gravity = 38 * Math.sin(pose.amount * 0.42) / 0.42
    pose.velocity -= (gravity + 1.46 * pose.velocity) * dt
    pose.amount += pose.velocity * dt
    if (Math.abs(pose.amount) > 1) {
      pose.amount = Math.sign(pose.amount)
      pose.velocity *= -0.36
    }
  }
}

/** Pendulum-like modes drag in both directions and spring back to centre on release. */
export function isPendulum(action: Action): boolean {
  return action === 'swing' || action === 'shaker'
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t
}

/** A bell envelope that vanishes with zero slope at both ends of a beat. */
function wobble(time: number, start: number, end: number, amplitude: number, hz: number): number {
  if (time <= start || time >= end)
    return 0
  const u = (time - start) / (end - start)
  const bell = Math.sin(Math.PI * u) ** 2
  return amplitude * bell * Math.sin(2 * Math.PI * hz * (time - start))
}

/**
 * Choreographed tilt of the crystal heart shaker. Every beat ends on a flat tangent, so the
 * six-second film loops seamlessly from a resting heart back to a resting heart.
 */
export function shakerAmount(time: number): number {
  // The settle envelope is fully closed slightly before the loop point.
  if (time <= 0.45 || time >= 5.95)
    return 0
  let amount: number
  if (time < 1.75)
    amount = lerp(0, -0.88, smooth(time, 0.45, 1.75)) + wobble(time, 0.45, 1.75, 0.075, 3.4)
  else if (time < 3.45)
    amount = lerp(-0.88, 0.92, smooth(time, 1.75, 3.45)) + wobble(time, 1.75, 3.45, 0.06, 2.6)
  else if (time < 4.25)
    amount = lerp(0.92, -0.48, smooth(time, 3.45, 4.25))
  else if (time < 5.05)
    amount = lerp(-0.48, -0.1, smooth(time, 4.25, 5.05)) + wobble(time, 4.25, 5.05, 0.035, 2.2)
  else
    amount = -0.1 * (1 - smooth(time, 5.05, 5.95)) * Math.cos(2 * Math.PI * 1.35 * (time - 5.05))
  return clamp(amount, -1, 1)
}

/** Playback and file export sample the same absolute timeline. No frame-rate dependent motion. */
export function perform(action: Action, time: number, direction?: Direction): Pose {
  const pose = { ...rest(), time }
  if (direction) {
    pose.angle = direction.angle
    pose.side = direction.side
  }
  if (action === 'swing') {
    if (time <= 0.22 || time >= seconds)
      return pose
    pose.amount = -0.92 * smooth(time, 0.22, 0.86)
    if (time > 0.86)
      swing(pose, time - 0.86)
    const settle = 1 - smooth(time, 5.35, seconds)
    pose.amount *= settle
    pose.velocity *= settle
  }
  else if (action === 'shaker') {
    const eps = 1 / 480
    pose.amount = shakerAmount(time)
    pose.velocity = (shakerAmount(time + eps) - shakerAmount(time - eps)) / (2 * eps)
  }
  else if (action === 'open') {
    pose.amount = 0.58 * smooth(time, 0.45, 2.25) + 0.42 * smooth(time, 2.47, 4.42)
  }
  else if (action === 'peel') {
    pose.amount = smooth(time, 0.28, 3.45) - smooth(time, 4.13, 5.85)
  }
  else {
    pose.amount = 0.75 * smooth(time, 0.42, 3.21) + 0.25 * smooth(time, 3.12, 3.95)
  }
  return pose
}
