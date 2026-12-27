export const actions = [
  { id: 'peel', label: '揭贴纸', icon: 'i-ph-sticker', hint: '从边缘向内揭开' },
  { id: 'open', label: '拆包装', icon: 'i-ph-package', hint: '沿封条撕开，再向下抽出' },
  { id: 'tear', label: '撕卡片', icon: 'i-ph-ticket', hint: '捏住票根，沿齿线撕开' },
  { id: 'swing', label: '摇挂件', icon: 'i-ph-key', hint: '左右拖动，松手摇晃' },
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
