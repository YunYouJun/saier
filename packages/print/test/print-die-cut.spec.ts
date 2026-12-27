import { describe, expect, it } from 'vitest'
import {
  buildDieCutSvgPath,
  downsampleAlphaCoverage,
  extractDieCutContour,
  polygonHasSelfIntersection,
  STANDEE_SOCKET_FLOOR_Y,
  STANDEE_TAB_MAX_CENTER_X,
  triangulateSimplePolygon2D,
  validateTriangulation,
} from '../src'

function makeRgba(width: number, height: number, fillAlpha = 0): Uint8Array {
  const data = new Uint8Array(width * height * 4)
  for (let i = 0; i < width * height; i++) {
    data[i * 4] = 240
    data[i * 4 + 1] = 120
    data[i * 4 + 2] = 150
    data[i * 4 + 3] = fillAlpha
  }
  return data
}

function fillRectAlpha(data: Uint8Array, w: number, x0: number, y0: number, x1: number, y1: number, alpha = 255): void {
  for (let y = y0; y < y1; y++) {
    for (let x = x0; x < x1; x++)
      data[(y * w + x) * 4 + 3] = alpha
  }
}

function triArea2(a: [number, number], b: [number, number], c: [number, number]): number {
  return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

describe('print die-cut contour extractor', () => {
  it('returns null for blank or fully opaque canvases', () => {
    expect(extractDieCutContour(makeRgba(64, 64, 0), 64, 64)).toBeNull()
    expect(extractDieCutContour(makeRgba(64, 64, 255), 64, 64)).toBeNull()
  })

  it('preserves 1px vertical strands via conservative max-pool alpha downsampling', () => {
    const size = 1024
    const rgba = makeRgba(size, size, 0)
    // 1px vertical strand near x=300
    fillRectAlpha(rgba, size, 300, 80, 301, 480, 255)
    const cov = downsampleAlphaCoverage(rgba, size, size, 128, true)
    let hitCount = 0
    for (let i = 0; i < cov.length; i++) {
      if (cov[i] === 255)
        hitCount++
    }
    expect(hitCount).toBeGreaterThanOrEqual(45)
  })

  it('extracts a closed silhouette contour enclosing an L-shaped figure with margin', () => {
    const w = 128
    const h = 128
    const rgba = makeRgba(w, h, 0)
    fillRectAlpha(rgba, w, 28, 20, 62, 108)
    fillRectAlpha(rgba, w, 28, 76, 100, 108)

    const result = extractDieCutContour(rgba, w, h, { marginRatio: 0.05 })
    expect(result).not.toBeNull()
    expect(result!.pointsNorm.length).toBeGreaterThanOrEqual(24)
    expect(result!.hasTab).toBe(false)
    expect(polygonHasSelfIntersection(result!.pointsNorm)).toBe(false)
    expect(result!.boundsNorm[0]).toBeLessThan(28 / w)
    expect(result!.boundsNorm[1]).toBeLessThan(20 / h)
    expect(result!.boundsNorm[2]).toBeGreaterThan(100 / w)
    expect(result!.boundsNorm[3]).toBeGreaterThan(108 / h)

    const svg = buildDieCutSvgPath(result!.pointsNorm, [400, 600])
    expect(svg.startsWith('M ')).toBe(true)
    expect(svg.endsWith('Z')).toBe(true)
  })

  it('keeps thin adjacent strands simple and free of self-intersections at 2mm margin', () => {
    const w = 128
    const h = 128
    const rgba = makeRgba(w, h, 0)
    fillRectAlpha(rgba, w, 6, 85, 122, 111)
    fillRectAlpha(rgba, w, 9, 6, 10, 86)
    fillRectAlpha(rgba, w, 15, 6, 16, 86)

    const result = extractDieCutContour(rgba, w, h, { marginRatio: 2 / 150, includeStandeeTab: true })
    expect(result).not.toBeNull()
    expect(polygonHasSelfIntersection(result!.pointsNorm)).toBe(false)
    const modelPts: Array<[number, number]> = result!.pointsNorm.map(([u, v]) => [0.56 * (2 * u - 1), 0.85 * (1 - 2 * v) + 0.055])
    const tris = triangulateSimplePolygon2D(modelPts)
    expect(validateTriangulation(modelPts, tris)).toBe(true)
  })

  it('bridges disconnected floating islands into a single outer contour', () => {
    const w = 128
    const h = 128
    const rgba = makeRgba(w, h, 0)
    fillRectAlpha(rgba, w, 40, 36, 88, 104)
    fillRectAlpha(rgba, w, 12, 14, 26, 28)

    const result = extractDieCutContour(rgba, w, h, { marginRatio: 0.04 })
    expect(result).not.toBeNull()
    expect(result!.boundsNorm[0]).toBeLessThan(12 / w)
    expect(result!.boundsNorm[1]).toBeLessThan(14 / h)
    expect(result!.boundsNorm[2]).toBeGreaterThan(88 / w)
  })

  it('fits the standee plug tab above the socket floor across 2mm, 3.5mm, and 8mm margins', () => {
    const w = 128
    const h = 128
    const rgba = makeRgba(w, h, 0)
    // Off-center silhouette testing clamped horizontal tab center
    fillRectAlpha(rgba, w, 42, 22, 86, 103)

    for (const marginMm of [2, 3.5, 8]) {
      const result = extractDieCutContour(rgba, w, h, {
        marginRatio: marginMm / 150,
        includeStandeeTab: true,
      })
      expect(result).not.toBeNull()
      expect(result!.hasTab).toBe(true)
      const tabXModel = (result!.tabCenterXNorm - 0.5) * 1.12
      expect(Math.abs(tabXModel)).toBeLessThanOrEqual(STANDEE_TAB_MAX_CENTER_X + 1e-6)
      const minModelY = Math.min(...result!.pointsNorm.map(([, v]) => 0.85 * (1 - 2 * v) + 0.055))
      expect(minModelY).toBeGreaterThanOrEqual(STANDEE_SOCKET_FLOOR_Y)
    }
  })

  it('rejects self-intersecting polygons instead of fabricating inverted triangles', () => {
    const bowtie: Array<[number, number]> = [[0, 0], [1, 1], [1, 0], [0, 1]]
    expect(polygonHasSelfIntersection(bowtie)).toBe(true)
    expect(triangulateSimplePolygon2D(bowtie)).toEqual([])
  })

  it('triangulates concave polygons with positive CCW area', () => {
    const star: Array<[number, number]> = []
    for (let i = 0; i < 10; i++) {
      const a = (i / 10) * Math.PI * 2
      const r = i % 2 === 0 ? 1 : 0.42
      star.push([Math.cos(a) * r, Math.sin(a) * r])
    }
    const indices = triangulateSimplePolygon2D(star)
    expect(indices).toHaveLength(3 * (star.length - 2))
    let totalArea2 = 0
    for (let i = 0; i < indices.length; i += 3) {
      const a = star[indices[i]!]!
      const b = star[indices[i + 1]!]!
      const c = star[indices[i + 2]!]!
      const area = triArea2(a, b, c)
      expect(area).toBeGreaterThan(0)
      totalArea2 += area
    }
    expect(totalArea2).toBeGreaterThan(0.5)
  })
})
