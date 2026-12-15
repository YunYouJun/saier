import type { BrushContext, BrushEngine, BrushInputPoint, BrushPreset } from '../src'
import { describe, expect, it } from 'vitest'
import {
  CALLIGRAPHY_ENGINE_VERSION,
  CalligraphyEngine,
  createBrushEngineFromPreset,
  createDefaultBrushEngineRegistry,
  fromShodoStroke,
  LEGACY_CALLIGRAPHY_ENGINE_VERSION,
  toShodoStroke,
} from '../src'

const BLACK = { r: 0, g: 0, b: 0, a: 1 }

function ctx(): BrushContext {
  return { color: BLACK, baseSize: 24 }
}

function pt(x: number, y: number, time: number, hasPressure = false): BrushInputPoint {
  return { x, y, time, pressure: hasPressure ? 1 : 0, hasPressure }
}

function stroke(engine: BrushEngine, points: BrushInputPoint[]) {
  engine.beginStroke(ctx())
  const dabs = points.flatMap(point => engine.addPoint(point))
  dabs.push(...engine.endStroke())
  return dabs
}

describe('calligraphyEngine', () => {
  it('is interchangeable through the BrushEngine interface', () => {
    const engine: BrushEngine = new CalligraphyEngine({ bufferSize: 1 })
    const dabs = stroke(engine, [pt(0, 0, 0), pt(20, 0, 100)])

    expect(dabs.length).toBeGreaterThan(0)
    expect(dabs[0]).toMatchObject({ color: BLACK })
  })

  it('keeps shodo behavior: fast strokes are thinner than slow strokes', () => {
    const slow = stroke(new CalligraphyEngine({ bufferSize: 1, pressureVelocity: 1 }), [
      pt(0, 0, 0),
      pt(30, 0, 300),
    ])
    const fast = stroke(new CalligraphyEngine({ bufferSize: 1, pressureVelocity: 1 }), [
      pt(0, 0, 0),
      pt(30, 0, 1),
    ])

    expect(avgRadius(fast.slice(1))).toBeLessThan(avgRadius(slow.slice(1)))
  })

  it('adds a deterministic taper-out flick at stroke end', () => {
    const dabs = stroke(new CalligraphyEngine({ bufferSize: 1, taperOutSteps: 3 }), [
      pt(0, 0, 0),
      pt(30, 0, 100),
    ])
    const tail = dabs.slice(-3)

    expect(tail[0].x).toBeGreaterThan(30)
    expect(tail[2].radius).toBeLessThan(tail[0].radius)
  })

  it('is deterministic and supports the shodo stroke format', () => {
    const points = [pt(1, 2, 10, true), pt(5, 8, 20, true), pt(9, 2, 30, true)]
    const encoded = toShodoStroke(points)
    const decoded = fromShodoStroke(encoded, points[0].time)

    expect(decoded).toEqual(points)
    expect(stroke(new CalligraphyEngine(), decoded))
      .toEqual(stroke(new CalligraphyEngine(), decoded))
  })

  it('versions calligraphy replay behavior and preserves 0.1.6-beta.1 legacy taper', () => {
    const registry = createDefaultBrushEngineRegistry()
    expect(CALLIGRAPHY_ENGINE_VERSION).toBe('0.2.0')
    expect(registry.getDescriptor('calligraphy')?.version).toBe('0.2.0')

    const preset: BrushPreset = {
      id: 'calligraphy-version-test',
      name: 'Calligraphy Version Test',
      engine: 'calligraphy',
      tipId: 'calligraphy-round',
      size: 20,
      opacity: 1,
      spacing: 0.3,
      hardness: 0.25,
      minOpacity: 0.1,
      maxOpacity: 1,
      calligraphy: { bufferSize: 1, taperOutSteps: 4, pressureVelocity: 1 },
    }
    const lowPressurePoints: BrushInputPoint[] = [
      { x: 0, y: 0, time: 0, pressure: 0.2, hasPressure: true },
      { x: 24, y: 0, time: 20, pressure: 0.2, hasPressure: true },
    ]

    const modernEngine = createBrushEngineFromPreset(preset, { engineVersion: CALLIGRAPHY_ENGINE_VERSION })
    const legacyEngine = createBrushEngineFromPreset(preset, { engineVersion: LEGACY_CALLIGRAPHY_ENGINE_VERSION })

    const modernDabs = stroke(modernEngine, lowPressurePoints)
    const legacyDabs = stroke(legacyEngine, lowPressurePoints)
    const modernTail = modernDabs.slice(-4)
    const legacyTail = legacyDabs.slice(-4)

    // Modern (0.2.0) starts taper from resolved terminal opacity (~0.28).
    // Legacy (0.1.6-beta.1) starts taper from maxOpacity (1.0), yielding lerp(1.0, 0.1, 0.25) = 0.775.
    expect(modernTail[0]!.opacity).toBeLessThan(0.35)
    expect(legacyTail[0]!.opacity).toBeCloseTo(0.775, 4)

    // Top-level sizeCurve / opacityCurve / binaryMode are ignored when replaying 0.1.6-beta.1 recordings.
    const curvedPreset: BrushPreset = {
      id: 'calligraphy-legacy-curved',
      name: 'Calligraphy Legacy Curved',
      engine: 'calligraphy',
      tipId: 'calligraphy-round',
      size: 40,
      opacity: 1,
      spacing: 0.3,
      hardness: 0.25,
      minSizeRatio: 0.15,
      maxSizeRatio: 1,
      minOpacity: 0.2,
      maxOpacity: 1,
      sizeCurve: 'ease-in',
      opacityCurve: 'ease-in',
      calligraphy: { bufferSize: 1, taperOutSteps: 1, pressureVelocity: 1 },
    }
    const runHalfWithSize = (engine: BrushEngine) => {
      engine.beginStroke({ color: BLACK, baseSize: curvedPreset.size })
      const dabs = engine.addPoint({ x: 0, y: 0, time: 0, pressure: 0.5, hasPressure: true })
      dabs.push(...engine.endStroke())
      return dabs
    }
    const modernCurved = createBrushEngineFromPreset(curvedPreset, { engineVersion: CALLIGRAPHY_ENGINE_VERSION })
    const legacyLinear = createBrushEngineFromPreset(curvedPreset, { engineVersion: LEGACY_CALLIGRAPHY_ENGINE_VERSION })
    const modernFirst = runHalfWithSize(modernCurved)[0]!
    const legacyFirst = runHalfWithSize(legacyLinear)[0]!

    // Half pressure on size=40 (maxRadius=20, minSizeRatio=0.15):
    // ease-in (t^2 = 0.25) -> lerp(3, 20, 0.25) = 7.25; linear (t = 0.5) -> lerp(3, 20, 0.5) = 11.5.
    expect(modernFirst.radius).toBeCloseTo(7.25, 4)
    expect(legacyFirst.radius).toBeCloseTo(11.5, 4)
    expect(modernFirst.opacity).toBeCloseTo(0.4, 4)
    expect(legacyFirst.opacity).toBeCloseTo(0.6, 4)
  })
})

function avgRadius(dabs: { radius: number }[]): number {
  return dabs.reduce((sum, dab) => sum + dab.radius, 0) / dabs.length
}
