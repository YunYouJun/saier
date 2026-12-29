import { describe, expect, it } from 'vitest'
import { fps, perform, seconds, shakerAmount } from '../apps/merch/src/motion/model'
import {
  beadEnds,
  cavityDistance,
  heartScale,
  insideCavity,
  restBeads,
  sdHeartRaw,
  settleStart,
  shakerBeads,
  ShakerSim,
  simulateShakerAtTime,
} from '../apps/merch/src/motion/shakerPhysics'

function meanX(time: number): number {
  const { beads } = simulateShakerAtTime(time)
  return beads.reduce((sum, b) => sum + b.x, 0) / beads.length
}

describe('crystal heart shaker', () => {
  it('follows the choreographed, seamless six-second tilt curve', () => {
    expect(perform('shaker', 0)).toEqual({ amount: 0, velocity: 0, angle: 0.72, side: 1, time: 0 })
    expect(shakerAmount(0.3)).toBe(0)
    expect(shakerAmount(1.75)).toBeCloseTo(-0.88, 2)
    expect(shakerAmount(3.45)).toBeCloseTo(0.92, 2)
    expect(shakerAmount(4.25)).toBeCloseTo(-0.48, 2)
    expect(Math.abs(shakerAmount(5.05))).toBeLessThan(0.15)
    expect(shakerAmount(seconds)).toBe(0)
    let previous = shakerAmount(0)
    for (let i = 1; i <= fps * seconds * 4; i++) {
      const t = i / (fps * 4)
      const pose = perform('shaker', t)
      expect(Math.abs(pose.amount)).toBeLessThanOrEqual(1)
      // Continuous: no jump between 120 Hz samples.
      expect(Math.abs(pose.amount - previous)).toBeLessThan(0.08)
      expect(Number.isFinite(pose.velocity)).toBe(true)
      previous = pose.amount
    }
    expect(perform('shaker', 0.6).velocity).toBeLessThan(0)
    expect(perform('shaker', 2.6).velocity).toBeGreaterThan(0)
    expect(Math.abs(perform('shaker', 5.99).velocity)).toBeLessThan(1e-6)
  })

  it('matches the heart SDF contract', () => {
    // IQ heart: tip at the origin, lobes centred on (±0.25, 0.75) with radius √2/4.
    expect(sdHeartRaw(0, 0)).toBeCloseTo(0, 9)
    expect(sdHeartRaw(0.25, 0.75)).toBeCloseTo(-Math.SQRT2 / 4, 9)
    expect(sdHeartRaw(0, 0.5)).toBeLessThan(0)
    expect(sdHeartRaw(0.9, 0.2)).toBeGreaterThan(0)
    // The tip points down (+y) and the lobes rise (-y) in viewport units.
    expect(insideCavity(0, 0.13 * heartScale)).toBe(false)
    expect(insideCavity(0, 0)).toBe(true)
    expect(insideCavity(0.25 * heartScale, (0.14 - 0.75) * heartScale)).toBe(true)
    expect(insideCavity(0, -heartScale)).toBe(false)
  })

  it('curates 14 beads and keeps every bead inside the chamber on every frame', () => {
    const kinds = shakerBeads.map(b => b.kind)
    expect(kinds.filter(k => k === 'capsule')).toHaveLength(5)
    expect(kinds.filter(k => k === 'tablet')).toHaveLength(3)
    expect(kinds.filter(k => k === 'pearl')).toHaveLength(3)
    expect(kinds.filter(k => k === 'star')).toHaveLength(2)
    expect(kinds.filter(k => k === 'heart')).toHaveLength(1)
    let worst = -Infinity
    for (let i = 0; i <= fps * seconds; i++) {
      const { beads } = simulateShakerAtTime(i / fps)
      beads.forEach((b, j) => {
        const spec = shakerBeads[j]
        const [ax, ay, bx, by] = beadEnds(spec, b)
        worst = Math.max(worst, cavityDistance(ax, ay) + spec.radius, cavityDistance(bx, by) + spec.radius)
        expect(Number.isFinite(b.x) && Number.isFinite(b.y)).toBe(true)
      })
    }
    expect(worst).toBeLessThan(0.004)
  })

  it('tosses the pile across the window with the tilt', () => {
    const rest = meanX(0)
    const left = meanX(1.75)
    const right = meanX(3.45)
    expect(left).toBeLessThan(rest - 0.01)
    expect(right).toBeGreaterThan(left + 0.04)
    expect(right).toBeGreaterThan(rest + 0.01)
  })

  it('records distinct clinks during the shake and stays silent at rest', () => {
    const { clinks } = simulateShakerAtTime(seconds)
    expect(clinks.length).toBeGreaterThan(4)
    expect(clinks.length).toBeLessThan(400)
    for (const clink of clinks) {
      expect(clink.time).toBeGreaterThan(0.45)
      expect(clink.time).toBeLessThanOrEqual(settleStart)
      expect(clink.strength).toBeGreaterThan(0.28)
    }
    expect(simulateShakerAtTime(0.4).clinks).toHaveLength(0)
    // A live simulation emits impacts on a hard flick and none once settled.
    const live = new ShakerSim(restBeads(), false)
    let flick = 0
    for (let i = 0; i < 30; i++)
      flick += live.step(1 / 60, i < 10 ? -1 : 1).length
    expect(flick).toBeGreaterThan(0)
    for (let i = 0; i < 360; i++)
      live.step(1 / 60, 0)
    expect(live.step(1 / 60, 0)).toHaveLength(0)
  })

  it('loops seamlessly and is independent of seek order', () => {
    const first = simulateShakerAtTime(0)
    const last = simulateShakerAtTime(seconds)
    expect(last.beads).toEqual(first.beads)
    expect(first.beads.every(b => b.vx === 0 && b.vy === 0 && b.spin === 0)).toBe(true)
    const late = simulateShakerAtTime(4.2)
    simulateShakerAtTime(5.5)
    const early = simulateShakerAtTime(2.1)
    expect(simulateShakerAtTime(4.2)).toEqual(late)
    simulateShakerAtTime(0.5)
    expect(simulateShakerAtTime(2.1)).toEqual(early)
    // Near the loop point, the beads have nearly arrived back on their seats.
    const near = simulateShakerAtTime(seconds - 1 / fps)
    near.beads.forEach((b, i) => expect(Math.hypot(b.x - first.beads[i].x, b.y - first.beads[i].y)).toBeLessThan(0.006))
  })
})
