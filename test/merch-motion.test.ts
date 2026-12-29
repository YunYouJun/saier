import { describe, expect, it } from 'vitest'
import { actions, fps, perform, rest, seconds, starDrop, swing, swingVelocity, videoSizes } from '../apps/merch/src/motion/model'

describe('merchandise motion', () => {
  it('produces reproducible frames independent of seek order, including the last frame', () => {
    expect(fps * seconds).toBe(180)
    for (const { id } of actions) {
      const frames = Array.from({ length: fps * seconds }, (_, i) => perform(id, i / fps))
      expect(frames[0]).toEqual(rest())
      for (let i = frames.length - 1; i >= 0; i -= 7) {
        const pose = perform(id, i / fps)
        expect(pose).toEqual(frames[i])
        expect(pose.amount).toBeGreaterThanOrEqual(id === 'swing' || id === 'shaker' ? -1 : 0)
        expect(pose.amount).toBeLessThanOrEqual(1)
      }
      expect(frames.at(-1)!.amount).toBeCloseTo(id === 'open' || id === 'tear' ? 1 : 0, 3)
    }
  })

  it('holds the detached sticker, unseal step and separate stub at distinct beats', () => {
    expect(perform('peel', 3.7).amount).toBe(1)
    expect(perform('peel', 5).amount).toBeCloseTo(0.49, 1)
    expect(perform('open', 2.3).amount).toBe(0.58)
    expect(perform('open', 2.4).amount).toBe(0.58)
    expect(perform('open', 3.8).amount).toBeGreaterThan(0.8)
    expect(perform('tear', 2.6).amount).toBeLessThan(0.77)
    expect(perform('tear', 4.5).amount).toBe(1)
  })

  it('replays from the selected edge without carrying over a half-finished gesture', () => {
    const pose = { ...rest(), side: -1, angle: -2.21, velocity: 2, amount: 0.57 }
    for (const mode of ['peel', 'tear', 'open'] as const) {
      expect(perform(mode, 0, pose)).toEqual({ ...rest(), side: -1, angle: -2.21 })
      expect(perform(mode, 2, pose)).toEqual({ ...perform(mode, 2), side: -1, angle: -2.21 })
    }
    expect(pose.amount).toBe(0.57)
  })

  it('keeps the star outside the moving chain, with distinct contacts and a silent rest', () => {
    let touching = false
    let impacts = 0
    for (let i = 0; i < fps * seconds; i++) {
      const pose = perform('swing', i / fps)
      const star = starDrop(pose)
      const link = 23 * Math.sin(0.42 * pose.amount + 0.018 * pose.velocity)
      expect(star.x).toBeGreaterThanOrEqual(link + 18)
      if (star.touching && !touching)
        impacts++
      touching = star.touching
    }
    expect(impacts).toBeGreaterThan(0)
    expect(impacts).toBeLessThan(5)
    expect(touching).toBe(false)
  })

  it('carries the same throw across different pointer rates and reverses with the hand', () => {
    const speeds = [30, 60, 120, 240].map((hz) => {
      let velocity = 0
      for (let i = 0; i < hz / 5; i++)
        velocity = swingVelocity(velocity, 3 / hz, 1000 / hz)
      return velocity
    })
    expect(Math.max(...speeds) - Math.min(...speeds)).toBeLessThan(0.001)
    expect(speeds[0]).toBeGreaterThan(2.9)
    expect(swingVelocity(3, -0.25, 50)).toBeLessThan(0)
    expect(swingVelocity(0, 1, 0)).toBe(6)
  })

  it('limits the fling, reverses under gravity and comes to rest across refresh rates', () => {
    const endpoints = [30, 60, 120].map((hz) => {
      const pose = { ...rest(), amount: 1, velocity: 6 }
      swing(pose, 1 / hz)
      expect(pose.velocity).toBeLessThan(0)
      for (let i = 1; i < hz / 2; i++)
        swing(pose, 1 / hz)
      expect(pose.amount).toBeLessThan(0)
      const bottom = pose.amount
      swing(pose, 10)
      expect(Math.abs(pose.amount) + Math.abs(pose.velocity)).toBeLessThan(0.01)
      return bottom
    })
    expect(Math.max(...endpoints) - Math.min(...endpoints)).toBeLessThan(0.001)
  })

  it('uses even frame dimensions for both export paths', () => {
    for (const [width, height] of Object.values(videoSizes)) {
      expect(width).toBe(1080)
      expect(height % 6).toBe(0)
    }
  })
})
