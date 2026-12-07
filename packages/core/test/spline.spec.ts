import type { BrushContext, BrushDab, BrushEngine, BrushInputPoint } from '../src'
import { describe, expect, it } from 'vitest'
import { AirbrushEngine, CalligraphyEngine, CatmullRomSpline, SimpleBrushEngine } from '../src'

const BLACK = { r: 0, g: 0, b: 0, a: 1 }

function ctx(baseSize = 10): BrushContext {
  return { color: BLACK, baseSize }
}

function sparseCirclePoints(radius = 100, segments = 8, centerX = 200, centerY = 200): BrushInputPoint[] {
  return Array.from({ length: segments + 1 }, (_, i) => {
    const angle = (Math.PI * 2 * i) / segments
    return {
      x: centerX + Math.cos(angle) * radius,
      y: centerY + Math.sin(angle) * radius,
      pressure: 0.75,
      hasPressure: true,
      time: i * 16,
    }
  })
}

function runStroke(engine: BrushEngine, points: BrushInputPoint[], baseSize = 10): BrushDab[] {
  engine.beginStroke(ctx(baseSize))
  const dabs = points.flatMap(point => engine.addPoint(point))
  dabs.push(...engine.endStroke())
  return dabs
}

function maxTurnAngleDeg(dabs: BrushDab[]): number {
  const dirs: { dx: number, dy: number }[] = []
  for (let i = 1; i < dabs.length; i++) {
    const dx = dabs[i]!.x - dabs[i - 1]!.x
    const dy = dabs[i]!.y - dabs[i - 1]!.y
    const len = Math.hypot(dx, dy)
    if (len > 0.5)
      dirs.push({ dx: dx / len, dy: dy / len })
  }

  let maxAngle = 0
  for (let i = 1; i < dirs.length; i++) {
    const a = dirs[i - 1]!
    const b = dirs[i]!
    const dot = Math.max(-1, Math.min(1, a.dx * b.dx + a.dy * b.dy))
    const deg = (Math.acos(dot) * 180) / Math.PI
    maxAngle = Math.max(maxAngle, deg)
  }
  return maxAngle
}

function interiorCircleRadii(dabs: BrushDab[], centerX = 200, centerY = 200): number[] {
  // Skip the first/last ~12% of dabs where boundary reflection affects the open ends.
  const margin = Math.max(4, Math.floor(dabs.length * 0.14))
  return dabs
    .slice(margin, dabs.length - margin)
    .map(dab => Math.hypot(dab.x - centerX, dab.y - centerY))
}

describe('centripetal Catmull-Rom stroke smoothing', () => {
  it('smooths a sparse 8-point fast circle without polygonal flattening or sharp corners', () => {
    const circle = sparseCirclePoints(100, 8)

    const linearDabs = runStroke(new SimpleBrushEngine({ spacingRatio: 0.25, curveSmoothing: false }), circle)
    const linearRadii = interiorCircleRadii(linearDabs)
    expect(Math.min(...linearRadii)).toBeLessThan(94)
    expect(maxTurnAngleDeg(linearDabs)).toBeGreaterThan(40)

    const engines: { name: string, dabs: BrushDab[] }[] = [
      {
        name: 'SimpleBrushEngine',
        dabs: runStroke(new SimpleBrushEngine({ spacingRatio: 0.25 }), circle),
      },
      {
        name: 'AirbrushEngine',
        dabs: runStroke(new AirbrushEngine({ spacingRatio: 0.3, flowRate: 1 }), circle),
      },
      {
        name: 'CalligraphyEngine',
        dabs: runStroke(new CalligraphyEngine({ bufferSize: 1, spacingRatio: 0.25, taperOutSteps: 1 }), circle).slice(0, -1),
      },
    ]

    for (const { dabs } of engines) {
      const radii = interiorCircleRadii(dabs)
      expect(radii.length).toBeGreaterThan(20)
      expect(Math.min(...radii)).toBeGreaterThanOrEqual(97.5)
      expect(Math.max(...radii)).toBeLessThanOrEqual(102.5)

      const interiorMargin = Math.max(4, Math.floor(dabs.length * 0.14))
      const turnDeg = maxTurnAngleDeg(dabs.slice(interiorMargin, dabs.length - interiorMargin))
      expect(turnDeg).toBeLessThan(12)
    }
  })

  it('preserves exact collinear straight lines without drift', () => {
    const line: BrushInputPoint[] = [
      { x: 10, y: 50, pressure: 0.5, hasPressure: true, time: 0 },
      { x: 25, y: 50, pressure: 0.7, hasPressure: true, time: 4 },
      { x: 110, y: 50, pressure: 0.9, hasPressure: true, time: 8 },
      { x: 130, y: 50, pressure: 0.4, hasPressure: true, time: 16 },
    ]

    const dabs = runStroke(new SimpleBrushEngine({ spacingRatio: 0.25 }), line)
    expect(dabs.length).toBeGreaterThan(10)
    for (const dab of dabs)
      expect(Math.abs(dab.y - 50)).toBeLessThan(1e-4)
  })

  it('avoids cusps/overshoot on unevenly spaced samples and stays deterministic', () => {
    const uneven: BrushInputPoint[] = [
      { x: 0, y: 0, pressure: 0.4, hasPressure: true, time: 0 },
      { x: 4, y: 2, pressure: 0.5, hasPressure: true, time: 4 },
      { x: 90, y: 40, pressure: 0.8, hasPressure: true, time: 12 },
      { x: 95, y: 42, pressure: 0.9, hasPressure: true, time: 16 },
      { x: 180, y: 10, pressure: 0.6, hasPressure: true, time: 24 },
    ]

    const run = () => runStroke(new SimpleBrushEngine({ spacingRatio: 0.25 }), uneven)
    const first = run()
    const second = run()
    expect(first).toEqual(second)

    for (let i = 1; i < first.length; i++)
      expect(first[i]!.x).toBeGreaterThanOrEqual(first[i - 1]!.x - 1e-4)
  })

  it('exposes a read-only pendingSegment preview without mutating spline state', () => {
    const spline = new CatmullRomSpline()
    spline.push({ x: 0, y: 0, pressure: 1, time: 0 })
    spline.push({ x: 60, y: 30, pressure: 1, time: 8 })

    const preview = spline.pendingSegment()
    expect(preview.length).toBeGreaterThanOrEqual(2)
    expect(preview[0]).toMatchObject({ x: 0, y: 0 })
    expect(preview.at(-1)).toMatchObject({ x: 60, y: 30 })

    // Finishing afterwards still emits the exact segment from (0,0) to (60,30).
    const finished = spline.finish()
    expect(finished.at(-1)).toMatchObject({ x: 60, y: 30 })
  })
})
