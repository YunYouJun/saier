export const actions = [
  { id: 'peel', label: '揭贴纸', hint: '从边缘向内揭' },
  { id: 'open', label: '拆包装', hint: '沿封口滑开再向下抽' },
  { id: 'tear', label: '撕卡片', hint: '沿虚线横向撕开' },
  { id: 'swing', label: '摇挂件', hint: '左右拖动，松手摇摆' },
  { id: 'shaker', label: '摇摇乐', hint: '拨动立牌，松手看弹簧回摆' },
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
  /** Fore/aft spring displacement and speed in the horizontal camera frame. */
  depth?: number
  depthSpeed?: number
  camera?: { yaw: number, pitch: number }
  /** Angle normal to the fold, in the card's local coordinates. */
  angle: number
  side: number
  time: number
}

export type Direction = Pick<Pose, 'angle' | 'side' | 'camera'>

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

/** Estimate signed throws in swing units per second, independent of pointer sampling rate. */
export function swingVelocity(previous: number, delta: number, milliseconds: number): number {
  const dt = Math.max(1, milliseconds)
  const weight = -Math.expm1(-dt / 42)
  return clamp(previous * (1 - weight) + delta * 1000 / dt * weight, -6, 6)
}

/** Pendulum-like modes drag in both directions and spring back to centre on release. */
export function isPendulum(action: Action): boolean {
  return action === 'swing' || action === 'shaker'
}

/** Place the centre of the lower contact edge over the spring, independent of the artwork bounds. */
export function springMount(outline: readonly [number, number][], bottom: number, nominalScale: number, frameWidth: number) {
  // Intersect a thin band with the outline so rounded corners and uneven vertex
  // spacing don't pull the mount towards a single low vertex.
  const edge = bottom - 1 / nominalScale
  let left = Infinity
  let right = -Infinity
  for (let i = 0; i < outline.length; i++) {
    const [x, y] = outline[i]
    const [u, v] = outline[(i + 1) % outline.length]
    if (y >= edge) {
      left = Math.min(left, x)
      right = Math.max(right, x)
    }
    if ((y < edge) !== (v < edge)) {
      const intersection = x + (u - x) * (edge - y) / (v - y)
      left = Math.min(left, intersection)
      right = Math.max(right, intersection)
    }
  }
  const center = (left + right) / 2
  const angle = frameWidth > 400 ? 0.85 : 0.73
  const length = 94
  // Reserve the spring's lateral travel and the socket before fitting the plate.
  const travel = length * (1 - Math.cos(angle)) / angle
  const room = frameWidth / 2 - travel - 6 - 7 * Math.sin(angle)
  let scale = nominalScale
  for (const [x, y] of outline) {
    const dx = Math.abs(x - center)
    const dy = bottom - y
    const tilt = Math.min(angle, Math.atan2(dy, dx))
    const reach = dx * Math.cos(tilt) + dy * Math.sin(tilt)
    if (reach > 0)
      scale = Math.min(scale, room / reach)
  }
  return { center, scale, length, angle }
}

// About 0.29 seconds per oscillation on the tightly wound desk spring.
const damping = 1.27
const frequency = 2 * Math.PI * 3.5

/** Bound the remaining travel on both axes, including fast centre crossings. */
export function springAtRest(pose: Pose): boolean {
  const x = pose.amount
  const z = pose.depth ?? 0
  return Math.hypot(x, z, (pose.velocity + damping * x) / frequency, ((pose.depthSpeed ?? 0) + damping * z) / frequency) < 0.0025
}

/** Exact underdamped spring response, shared by manual release and absolute video seeks. */
export function spring(pose: Pose, elapsed: number): void {
  if (elapsed <= 0)
    return
  const decay = Math.exp(-damping * elapsed)
  const sin = Math.sin(frequency * elapsed)
  const cos = Math.cos(frequency * elapsed)
  function integrate(amount: number, speed: number): [number, number] {
    const b = (speed + damping * amount) / frequency
    const displacement = decay * (amount * cos + b * sin)
    return [displacement, frequency * decay * (b * cos - amount * sin) - damping * displacement]
  }

  const [x, vx] = integrate(pose.amount, pose.velocity)
  const [z, vz] = integrate(pose.depth ?? 0, pose.depthSpeed ?? 0)
  const radius = Math.max(1, Math.hypot(x, z))
  pose.amount = x / radius
  pose.velocity = radius > 1 ? 0 : vx
  if (pose.depth !== undefined || pose.depthSpeed !== undefined) {
    pose.depth = z / radius
    pose.depthSpeed = radius > 1 ? 0 : vz
  }
}

/** Playback and file export sample the same absolute timeline. No frame-rate dependent motion. */
export function perform(action: Action, time: number, direction?: Direction): Pose {
  const pose = { ...rest(), time }
  if (direction) {
    if (direction.camera)
      pose.camera = direction.camera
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
    // Two hand pulls, each followed by free vibration. Ease to rest before the next pull.
    const second = time >= 3
    const t = time - (second ? 3 : 0)
    if (t <= 0.18 || t >= 3)
      return pose
    const pull = second ? -0.48 : 0.96
    const progress = clamp((t - 0.18) / 0.42)
    // The second push is diagonal, towards the viewer.
    const depth = second ? 0.85 : -0.09
    const speed = 6 * progress * (1 - progress) / 0.42
    pose.amount = pull * smooth(progress)
    pose.velocity = pull * speed
    pose.depth = depth * smooth(progress)
    pose.depthSpeed = depth * speed
    spring(pose, t - 0.6)
    const settle = 1 - smooth(t, 2.65, 3)
    pose.amount *= settle
    pose.velocity *= settle
    pose.depth *= settle
    pose.depthSpeed *= settle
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
