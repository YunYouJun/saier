import { describe, expect, it } from 'vitest'
import { averagePremultiplied, dabSampleRect, TiledSurface } from '../src'

describe('surface sampling', () => {
  it('samples a solid color from tiled surface as straight RGBA', () => {
    const surface = new TiledSurface({ width: 4, height: 4, tileSize: 2 })
    surface.writeRegion(
      { x: 1, y: 1, width: 2, height: 1 },
      new Uint8ClampedArray([
        255,
        0,
        0,
        255,
        255,
        0,
        0,
        255,
      ]),
    )

    expect(surface.sampleRegion({ x: 1, y: 1, width: 2, height: 1 }))
      .toEqual({ r: 1, g: 0, b: 0, a: 1 })
  })

  it('averages red and blue regions without premultiplied color drift', () => {
    const color = averagePremultiplied(
      new Uint8ClampedArray([
        255,
        0,
        0,
        255,
        0,
        0,
        255,
        255,
      ]),
      2,
      1,
    )

    expect(color.r).toBeCloseTo(0.5, 5)
    expect(color.g).toBe(0)
    expect(color.b).toBeCloseTo(0.5, 5)
    expect(color.a).toBe(1)
  })

  it('unpremultiplies semitransparent pixels', () => {
    const color = averagePremultiplied(
      new Uint8ClampedArray([128, 0, 0, 128]),
      1,
      1,
    )

    expect(color.r).toBeCloseTo(1, 2)
    expect(color.g).toBe(0)
    expect(color.b).toBe(0)
    expect(color.a).toBeCloseTo(128 / 255, 5)
  })

  it('lets transparent pixels reduce alpha without polluting RGB', () => {
    const color = averagePremultiplied(
      new Uint8ClampedArray([
        255,
        0,
        0,
        255,
        0,
        0,
        0,
        0,
      ]),
      2,
      1,
    )

    expect(color.r).toBe(1)
    expect(color.g).toBe(0)
    expect(color.b).toBe(0)
    expect(color.a).toBeCloseTo(0.5, 5)
  })

  it('treats out-of-bounds sampling area as transparent', () => {
    const surface = new TiledSurface({ width: 2, height: 2, tileSize: 2 })
    surface.writeRegion(
      { x: 0, y: 0, width: 1, height: 1 },
      new Uint8ClampedArray([255, 0, 0, 255]),
    )

    const color = surface.sampleRegion({ x: -1, y: -1, width: 2, height: 2 })

    expect(color.r).toBe(1)
    expect(color.g).toBe(0)
    expect(color.b).toBe(0)
    expect(color.a).toBeCloseTo(0.25, 5)
  })

  it('weights sampling by dab footprint when requested', () => {
    const surface = new TiledSurface({ width: 4, height: 1, tileSize: 4 })
    surface.writeRegion(
      { x: 0, y: 0, width: 4, height: 1 },
      new Uint8ClampedArray([
        255,
        0,
        0,
        255,
        255,
        0,
        0,
        255,
        0,
        0,
        255,
        255,
        0,
        0,
        255,
        255,
      ]),
    )

    const unweighted = surface.sampleRegion({ x: 0, y: 0, width: 4, height: 1 })
    const weighted = surface.sampleRegion(
      { x: 0, y: 0, width: 4, height: 1 },
      {
        dab: {
          x: 1,
          y: 0.5,
          radius: 1.5,
          hardness: 0,
          tipId: 'round-hard',
        },
      },
    )

    expect(weighted.r).toBeGreaterThan(unweighted.r)
    expect(weighted.b).toBeLessThan(unweighted.b)
    expect(weighted.a).toBe(1)
  })

  it('snaps 1px binary smudge sampling to the stamped pixel instead of reading neighbors', () => {
    const surface = new TiledSurface({ width: 8, height: 8, tileSize: 8 })
    // Neighbor (3, 3) is red while target (4, 4) starts transparent.
    surface.writeRegion({ x: 3, y: 3, width: 1, height: 1 }, new Uint8ClampedArray([255, 0, 0, 255]))

    const dab = {
      x: 4,
      y: 4,
      radius: 0.5,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 0, g: 0, b: 0, a: 1 },
    }
    expect(dabSampleRect(dab)).toEqual({ x: 4, y: 4, width: 1, height: 1 })
    expect(surface.sampleRegion({ x: 3, y: 3, width: 2, height: 2 }, { dab })).toEqual({
      r: 0,
      g: 0,
      b: 0,
      a: 0,
    })
    expect(surface.sampleRegion(dabSampleRect(dab), { dab })).toEqual({
      r: 0,
      g: 0,
      b: 0,
      a: 0,
    })

    // Once target (4, 4) holds green pixels, sampling reads green cleanly even with neighbor red in rect.
    surface.writeRegion({ x: 4, y: 4, width: 1, height: 1 }, new Uint8ClampedArray([0, 255, 0, 255]))
    expect(surface.sampleRegion({ x: 3, y: 3, width: 2, height: 2 }, { dab })).toEqual({
      r: 0,
      g: 1,
      b: 0,
      a: 1,
    })
  })

  it('preserves 0.1.6-beta.1 circular smudge sampling under legacySampling while using roundness by default', () => {
    const surface = new TiledSurface({ width: 9, height: 9, tileSize: 9 })
    for (let y = 1; y <= 7; y++) {
      for (let x = 1; x <= 7; x++) {
        const px = y === 4
          ? new Uint8ClampedArray([255, 0, 0, 255])
          : new Uint8ClampedArray([0, 0, 255, 255])
        surface.writeRegion({ x, y, width: 1, height: 1 }, px)
      }
    }

    const ellipticalDab = {
      x: 4.5,
      y: 4.5,
      radius: 3,
      hardness: 1,
      roundness: 0.25,
      rotation: 0,
    }
    const circularDab = {
      ...ellipticalDab,
      roundness: 1,
    }
    const rect = { x: 1, y: 1, width: 8, height: 8 }

    const modern = surface.sampleRegion(rect, { dab: ellipticalDab })
    expect(modern.r).toBeGreaterThan(0.85)
    expect(modern.b).toBeLessThan(0.15)

    const legacy = surface.sampleRegion(rect, { dab: ellipticalDab, legacySampling: true })
    const circular = surface.sampleRegion(rect, { dab: circularDab })
    expect(legacy).toEqual(circular)
    expect(legacy.b).toBeGreaterThan(0.3)
  })
})
