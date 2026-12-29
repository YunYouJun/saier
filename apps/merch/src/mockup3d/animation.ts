/** Deterministic 3D turntable animation presets mirroring `crates/saier-merch-core/src/turntable.rs`. */

export const turntablePresets = [
  { id: 'turntable', label: '360° 转盘' },
  { id: 'shimmer', label: '光影微摆' },
  { id: 'flip', label: '正反翻面' },
  { id: 'orbit', label: '立体环绕' },
] as const

export type TurntablePreset = typeof turntablePresets[number]['id']

export const turntableSpeeds = [
  { id: 'slow', label: '慢速 0.5×', duration: 12 },
  { id: 'medium', label: '标准 1×', duration: 6 },
  { id: 'fast', label: '快速 1.5×', duration: 4 },
] as const

export type TurntableSpeed = typeof turntableSpeeds[number]['id']

export interface CameraPose {
  yaw: number
  pitch: number
  zoom: number
  shimmerTime: number
}

const TAU = Math.PI * 2

export function wrapAngle(rad: number): number {
  return ((((rad + Math.PI) % TAU) + TAU) % TAU) - Math.PI
}

export function shortestAngleDelta(from: number, to: number): number {
  return Math.atan2(Math.sin(to - from), Math.cos(to - from))
}

export function smootherstep(t: number): number {
  const x = Math.min(1, Math.max(0, t))
  return x * x * x * (x * (x * 6 - 15) + 10)
}

export function turntableDuration(speed: TurntableSpeed): number {
  if (speed === 'slow')
    return 12
  if (speed === 'fast')
    return 4
  return 6
}

export function sampleTurntablePose(
  preset: TurntablePreset,
  phase: number,
  anchorYaw: number,
  anchorPitch: number,
  baseZoom = 1,
): CameraPose {
  const u = ((phase % 1) + 1) % 1
  const shimmerTime = Math.sin(TAU * u) * 2.2
  const zoom = Math.min(4, Math.max(0.25, baseZoom))

  if (preset === 'shimmer') {
    return {
      yaw: wrapAngle(0.44 * Math.sin(TAU * u)),
      pitch: Math.min(1.4, Math.max(-1.4, 0.14 + 0.09 * Math.sin(2 * TAU * u))),
      zoom,
      shimmerTime,
    }
  }
  if (preset === 'flip') {
    const turn1 = smootherstep((u - 0.16) / 0.28)
    const turn2 = smootherstep((u - 0.66) / 0.28)
    const yaw = -0.22 + Math.PI * (turn1 + turn2) + 0.06 * Math.sin(2 * TAU * u)
    return {
      yaw: wrapAngle(yaw),
      pitch: Math.min(1.4, Math.max(-1.4, 0.12 + 0.05 * Math.cos(2 * TAU * u))),
      zoom,
      shimmerTime,
    }
  }
  if (preset === 'orbit') {
    return {
      yaw: wrapAngle(-0.45 + TAU * u),
      pitch: Math.min(1.4, Math.max(-1.4, 0.18 + 0.24 * Math.sin(TAU * u))),
      zoom: Math.min(4, Math.max(0.25, zoom * (1 + 0.045 * 0.5 * (1 - Math.cos(TAU * u))))),
      shimmerTime,
    }
  }
  return {
    yaw: wrapAngle(anchorYaw + TAU * u),
    pitch: Math.min(1.4, Math.max(-1.4, anchorPitch)),
    zoom,
    shimmerTime,
  }
}
