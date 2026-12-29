import { describe, expect, it } from 'vitest'
import { fps, perform, rest, seconds, spring, springAtRest, springMount } from '../apps/merch/src/motion/model'

describe('spring standee', () => {
  it('centres the contact edge even when the hair extends to one side', () => {
    const outline: [number, number][] = [[0, 0], [95, 0], [95, 82], [55, 85], [55, 100], [25, 100], [25, 90], [0, 82]]
    const { center, angle, scale, length } = springMount(outline, 100, 1.9, 384)
    expect(center).toBe(40)
    expect((25 - center) * scale).toBe(-(55 - center) * scale)
    const reach = length * (1 - Math.cos(angle)) / angle + (100 * scale + 7) * Math.sin(angle) + (95 - center) * scale * Math.cos(angle)
    expect(reach).toBeLessThan(192)
    expect(springMount([[0, 0], [90, 0], [90, 100], [0, 100]], 100, 1.9, 384).center).toBe(45)
  })

  it('releases in both directions, overshoots and settles upright', () => {
    for (const side of [-1, 1]) {
      const pose = { ...rest(), amount: 0.8 * side }
      spring(pose, 1 / 7)
      expect(pose.amount * side).toBeLessThan(-0.4)
      spring(pose, 1 / 7)
      expect(pose.amount * side).toBeGreaterThan(0.2)
      expect(Math.abs(pose.amount)).toBeLessThan(0.6)
      spring(pose, 9)
      expect(Math.abs(pose.amount) + Math.abs(pose.velocity)).toBeLessThan(0.001)
    }
  })

  it('settles on remaining travel even when crossing the centre', () => {
    expect(springAtRest({ ...rest(), depthSpeed: 3 })).toBe(false)
    expect(springAtRest({ ...rest(), velocity: 0.02 })).toBe(true)
    const pose = { ...rest(), amount: 0.6, depth: -0.8, velocity: 2 }
    spring(pose, 5)
    expect(springAtRest(pose)).toBe(true)
  })

  it('preserves flick velocity across refresh rates', () => {
    const start = { ...rest(), amount: 0.12, velocity: 5 }
    const expected = { ...start }
    spring(expected, 1 / 30)
    expect(expected.amount).toBeGreaterThan(start.amount)
    spring(expected, 1 - 1 / 30)
    for (const hz of [30, 60, 120]) {
      const pose = { ...start }
      for (let frame = 0; frame < hz; frame++)
        spring(pose, 1 / hz)
      expect(pose.amount).toBeCloseTo(expected.amount, 9)
      expect(pose.velocity).toBeCloseTo(expected.velocity, 9)
    }
  })

  it('keeps a diagonal pull on its axis and preserves the camera when seeking', () => {
    const camera = { yaw: 2.4, pitch: 0.48 }
    const pose = { ...rest(), camera, amount: 0.4, depth: -0.8, depthSpeed: 0 }
    spring(pose, 1 / 7)
    expect(pose.amount).toBeLessThan(0)
    expect(pose.depth).toBeCloseTo(-2 * pose.amount, 8)
    expect(perform('shaker', 1.4, pose).camera).toEqual(camera)
    spring(pose, 9)
    expect(Math.abs(pose.depth) + Math.abs(pose.depthSpeed)).toBeLessThan(0.001)
  })

  it('uses the same release for the film, with no discontinuity at the loop or second pull', () => {
    for (const start of [0, 3]) {
      const released = perform('shaker', start + 0.6)
      expect(Math.hypot(released.amount, released.depth ?? 0)).toBeGreaterThan(0.9)
      spring(released, 0.25)
      expect(perform('shaker', start + 0.85).amount).toBeCloseTo(released.amount, 8)
    }
    for (const t of [0, 3, seconds])
      expect(perform('shaker', t)).toEqual({ ...rest(), time: t })
    let previous = 0
    for (let i = 0; i <= fps * seconds * 4; i++) {
      const pose = perform('shaker', i / (fps * 4))
      expect(Math.abs(pose.amount - previous)).toBeLessThan(0.17)
      expect(Number.isFinite(pose.velocity)).toBe(true)
      previous = pose.amount
    }
  })
})
