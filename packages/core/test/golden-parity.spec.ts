import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { SimpleBrushEngine, subdivideCatmullRomSegment } from '@saier/core/brush'
import { Stabilizer } from '@saier/core/input'
import { describe, expect, it } from 'vitest'

interface GoldenPoint {
  x: number
  y: number
  pressure: number
  time: number
}

interface GoldenExpectedPoint {
  x: number
  y: number
  pressure: number
}

interface GoldenFixture {
  sai2_stabilizer: Array<{
    name: string
    level: number
    points: GoldenPoint[]
    expected: {
      pushed: GoldenExpectedPoint[]
      guide_segment: [{ x: number, y: number }, { x: number, y: number }] | null
      flushed: GoldenExpectedPoint[]
    }
  }>
  catmull_rom_subdivide: Array<{
    name: string
    q0: GoldenPoint
    q1: GoldenPoint
    q2: GoldenPoint
    q3: GoldenPoint
    expected: GoldenExpectedPoint[]
  }>
  dab_envelope: {
    name: string
    params: {
      base_radius: number
      rust_spacing: number
      ts_spacing_ratio: number
      pressure_min: number
      pressure_max: number
    }
    points: GoldenPoint[]
    expected: {
      start: { x: number, y: number }
      end: { x: number, y: number }
      end_tolerance_px: number
      min_radius_bounds: [number, number]
      max_radius_bounds: [number, number]
      bbox: {
        min_x: number
        max_x: number
        min_y: number
        max_y: number
      }
      min_dabs: number
      max_dabs: number
    }
  }
  constant_pressure_spacing: {
    name: string
    params: {
      base_radius: number
      rust_spacing: number
      ts_spacing_ratio: number
      pressure_min: number
      pressure_max: number
    }
    points: GoldenPoint[]
    expected: {
      expected_step_px: number
      step_tolerance_px: number
      expected_radius: number
      min_dabs: number
      max_dabs: number
    }
  }
}

const here = dirname(fileURLToPath(import.meta.url))
const fixturePath = resolve(here, '../../../schemas/golden/brush-algorithms.v1.json')
const fixture = JSON.parse(readFileSync(fixturePath, 'utf8')) as GoldenFixture

const TOL = 1e-3

describe('cross-language golden parity (@saier/core <-> saier-brush)', () => {
  it('matches SAI2 stabilizer push, guideSegment, and flush outputs', () => {
    for (const testCase of fixture.sai2_stabilizer) {
      const stabilizer = Stabilizer.fromSai2Level(testCase.level)
      const pushed = testCase.points.flatMap(point => stabilizer.push({
        ...point,
        hasPressure: true,
      }))

      expect(pushed, testCase.name).toHaveLength(testCase.expected.pushed.length)
      for (let i = 0; i < pushed.length; i++) {
        expect(Math.abs(pushed[i]!.x - testCase.expected.pushed[i]!.x), `${testCase.name}[${i}].x`).toBeLessThan(TOL)
        expect(Math.abs(pushed[i]!.y - testCase.expected.pushed[i]!.y), `${testCase.name}[${i}].y`).toBeLessThan(TOL)
        expect(Math.abs(pushed[i]!.pressure - testCase.expected.pushed[i]!.pressure), `${testCase.name}[${i}].pressure`).toBeLessThan(TOL)
      }

      const guide = stabilizer.guideSegment()
      if (testCase.expected.guide_segment === null) {
        expect(guide, `${testCase.name}.guide`).toBeNull()
      }
      else {
        expect(guide, `${testCase.name}.guide`).not.toBeNull()
        expect(Math.abs(guide![0].x - testCase.expected.guide_segment[0].x)).toBeLessThan(TOL)
        expect(Math.abs(guide![0].y - testCase.expected.guide_segment[0].y)).toBeLessThan(TOL)
        expect(Math.abs(guide![1].x - testCase.expected.guide_segment[1].x)).toBeLessThan(TOL)
        expect(Math.abs(guide![1].y - testCase.expected.guide_segment[1].y)).toBeLessThan(TOL)
      }

      const flushed = stabilizer.flush()
      expect(flushed, `${testCase.name}.flush`).toHaveLength(testCase.expected.flushed.length)
      for (let i = 0; i < flushed.length; i++) {
        expect(Math.abs(flushed[i]!.x - testCase.expected.flushed[i]!.x), `${testCase.name}.flush[${i}].x`).toBeLessThan(TOL)
        expect(Math.abs(flushed[i]!.y - testCase.expected.flushed[i]!.y), `${testCase.name}.flush[${i}].y`).toBeLessThan(TOL)
        expect(Math.abs(flushed[i]!.pressure - testCase.expected.flushed[i]!.pressure), `${testCase.name}.flush[${i}].pressure`).toBeLessThan(TOL)
      }
    }
  })

  it('matches centripetal Catmull-Rom subdivision across all segments', () => {
    for (const testCase of fixture.catmull_rom_subdivide) {
      const actual = subdivideCatmullRomSegment(testCase.q0, testCase.q1, testCase.q2, testCase.q3)
      expect(actual, testCase.name).toHaveLength(testCase.expected.length)
      for (let i = 0; i < actual.length; i++) {
        expect(Math.abs(actual[i]!.x - testCase.expected[i]!.x), `${testCase.name}[${i}].x`).toBeLessThan(TOL)
        expect(Math.abs(actual[i]!.y - testCase.expected[i]!.y), `${testCase.name}[${i}].y`).toBeLessThan(TOL)
        expect(Math.abs(actual[i]!.pressure - testCase.expected[i]!.pressure), `${testCase.name}[${i}].pressure`).toBeLessThan(TOL)
      }
    }
  })

  it('matches shared dab envelope and diameter-vs-radius spacing contract', () => {
    const { params, points, expected } = fixture.dab_envelope
    expect(params.ts_spacing_ratio).toBeCloseTo(params.rust_spacing * 2)

    const engine = new SimpleBrushEngine({
      spacingRatio: params.ts_spacing_ratio,
      minSizeRatio: params.pressure_min,
      maxSizeRatio: params.pressure_max,
      sizeCurve: 'linear',
      taperIn: 0,
      taperOut: 0,
      curveSmoothing: true,
    })
    engine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: params.base_radius * 2 })
    const dabs = points.flatMap(point => engine.addPoint({ ...point, hasPressure: true }))
    dabs.push(...engine.endStroke())

    expect(dabs.length).toBeGreaterThanOrEqual(expected.min_dabs)
    expect(dabs.length).toBeLessThanOrEqual(expected.max_dabs)

    const first = dabs[0]!
    const last = dabs.at(-1)!
    expect(Math.hypot(first.x - expected.start.x, first.y - expected.start.y)).toBeLessThan(0.5)
    expect(Math.hypot(last.x - expected.end.x, last.y - expected.end.y)).toBeLessThan(expected.end_tolerance_px)

    const radii = dabs.map(d => d.radius)
    const minR = Math.min(...radii)
    const maxR = Math.max(...radii)
    expect(minR).toBeGreaterThanOrEqual(expected.min_radius_bounds[0])
    expect(minR).toBeLessThanOrEqual(expected.min_radius_bounds[1])
    expect(maxR).toBeGreaterThanOrEqual(expected.max_radius_bounds[0])
    expect(maxR).toBeLessThanOrEqual(expected.max_radius_bounds[1])

    for (const dab of dabs) {
      expect(dab.x).toBeGreaterThanOrEqual(expected.bbox.min_x)
      expect(dab.x).toBeLessThanOrEqual(expected.bbox.max_x)
      expect(dab.y).toBeGreaterThanOrEqual(expected.bbox.min_y)
      expect(dab.y).toBeLessThanOrEqual(expected.bbox.max_y)
    }
  })

  it('matches constant-pressure adjacent dab spacing and radius', () => {
    const { params, points, expected } = fixture.constant_pressure_spacing
    expect(params.ts_spacing_ratio).toBeCloseTo(params.rust_spacing * 2)

    const engine = new SimpleBrushEngine({
      spacingRatio: params.ts_spacing_ratio,
      minSizeRatio: params.pressure_min,
      maxSizeRatio: params.pressure_max,
      sizeCurve: 'linear',
      taperIn: 0,
      taperOut: 0,
      curveSmoothing: true,
    })
    engine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: params.base_radius * 2 })
    const dabs = points.flatMap(point => engine.addPoint({ ...point, hasPressure: true }))
    dabs.push(...engine.endStroke())

    expect(dabs.length).toBeGreaterThanOrEqual(expected.min_dabs)
    expect(dabs.length).toBeLessThanOrEqual(expected.max_dabs)

    for (const dab of dabs)
      expect(Math.abs(dab.radius - expected.expected_radius)).toBeLessThan(TOL)

    const interiorSteps: number[] = []
    for (let i = 1; i < dabs.length; i++) {
      const step = Math.hypot(dabs[i]!.x - dabs[i - 1]!.x, dabs[i]!.y - dabs[i - 1]!.y)
      if (step > 1e-4)
        interiorSteps.push(step)
    }
    expect(interiorSteps.length).toBeGreaterThanOrEqual(18)
    for (const step of interiorSteps)
      expect(Math.abs(step - expected.expected_step_px)).toBeLessThan(expected.step_tolerance_px)
  })
})
