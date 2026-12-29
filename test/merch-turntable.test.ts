import { describe, expect, it } from 'vitest'
import {
  sampleTurntablePose,
  shortestAngleDelta,
  turntableDuration,
  turntablePresets,
  turntableSpeeds,
  wrapAngle,
} from '../apps/merch/src/mockup3d/animation'

describe('3D turntable animation presets', () => {
  it('produces seamless loop endpoints across all presets', () => {
    for (const { id } of turntablePresets) {
      const p0 = sampleTurntablePose(id, 0, -0.45, 0.18, 1)
      const p1 = sampleTurntablePose(id, 1, -0.45, 0.18, 1)
      expect(Math.abs(Math.sin(p0.yaw) - Math.sin(p1.yaw))).toBeLessThan(1e-6)
      expect(Math.abs(Math.cos(p0.yaw) - Math.cos(p1.yaw))).toBeLessThan(1e-6)
      expect(Math.abs(p0.pitch - p1.pitch)).toBeLessThan(1e-6)
      expect(Math.abs(p0.zoom - p1.zoom)).toBeLessThan(1e-6)
      expect(Math.abs(p0.shimmerTime - p1.shimmerTime)).toBeLessThan(1e-6)

      const prev = sampleTurntablePose(id, 1 - 1 / 180, -0.45, 0.18, 1)
      expect(Math.abs(shortestAngleDelta(prev.yaw, p0.yaw))).toBeLessThan(0.08)
    }
  })

  it('matches preset envelopes and integer 30fps durations', () => {
    const flipFront = sampleTurntablePose('flip', 0, 0, 0, 1)
    const flipBack = sampleTurntablePose('flip', 0.55, 0, 0, 1)
    expect(Math.cos(flipFront.yaw)).toBeGreaterThan(0.9)
    expect(Math.cos(flipBack.yaw)).toBeLessThan(-0.9)

    for (let i = 0; i < 100; i++) {
      const p = sampleTurntablePose('shimmer', i / 100, 0.5, 0.2, 1)
      expect(Math.abs(p.yaw)).toBeLessThanOrEqual(0.46)
    }

    expect(turntableSpeeds.map(s => turntableDuration(s.id) * 30)).toEqual([360, 180, 120])
    expect(Math.abs(shortestAngleDelta(Math.PI - 0.1, -Math.PI + 0.1) - 0.2)).toBeLessThan(1e-6)
    expect(wrapAngle(Math.PI * 3)).toBeCloseTo(-Math.PI, 6)
  })
})
