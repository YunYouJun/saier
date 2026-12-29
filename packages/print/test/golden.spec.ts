import type { DieCutContourResult, PrintArtworkTransform, PrintPreflight, PrintTemplateSpec } from '../src'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  buildPrintTemplateGeometry,
  BUILTIN_PRINT_TEMPLATES,
  encodePrintPdf,
  extractDieCutContour,
  fitPrintArtwork,
  polygonHasSelfIntersection,
  preflightPrint,
  printArtworkScale,
  printTemplateDieCutOptions,
  printTemplatePixelSize,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
  resolvePrintTemplateCanvasSize,
  triangulateSimplePolygon2D,
} from '../src'

type DieCutRecipe = 'blank' | 'opaque' | 'circle' | 'standee_with_island' | 'keychain_silhouette'
type SampleKind = 'full' | 'blank' | 'left_strip' | 'center_blob' | 'book_pages' | 'top_gap_center' | 'corner_cut' | 'upper_part'
type ContourKind = 'none' | 'fallback_null' | 'valid_rect' | 'close_to_trim' | 'outside_trim' | 'outside_sheet' | 'self_intersect' | 'degenerate' | 'through_hole' | 'standee_tab_good' | 'standee_tab_narrow'

interface GoldenFile {
  schema: string
  templates: Array<{
    id: string
    pixel_size: [number, number]
    recommended_canvas_size: [number, number]
    total_width_mm: number
    total_height_mm: number
    trim_mask_loop_doc: Array<[number, number]>
    guides: Array<{ role: string, closed: boolean, points_doc: Array<[number, number]> }>
  }>
  artwork_fit: Array<{
    sheet: [number, number]
    image: [number, number]
    fit: 'cover' | 'contain'
    rotation: number
    scale_at_1: number
    transform: PrintArtworkTransform
  }>
  die_cut: Array<{
    name: string
    template_id: string
    target: 'model' | 'sheet'
    recipe: DieCutRecipe
    width: number
    height: number
    result: null | {
      has_tab: boolean
      tab_center_x_norm: number
      bounds_norm: [number, number, number, number]
      point_count: number
      points_norm: Array<[number, number]>
      self_intersects: boolean
      triangle_count: number
    }
  }>
  preflight: Array<{
    name: string
    spec_id: string
    spec_overrides?: Partial<PrintTemplateSpec>
    source: [number, number]
    transform: PrintArtworkTransform
    sample_kind: SampleKind
    sample_width: number
    sample_height: number
    contour_kind: ContourKind
    expected: PrintPreflight
  }>
}

function getTemplate(id: string): PrintTemplateSpec {
  const found = BUILTIN_PRINT_TEMPLATES.find(t => t.spec.id === id)
  if (!found)
    throw new Error(`Unknown template: ${id}`)
  return found.spec
}

function makeDieCutRgba(kind: DieCutRecipe, width: number, height: number): Uint8Array {
  const data = new Uint8Array(width * height * 4)
  const m = Math.min(width, height)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const px = x + 0.5
      const py = y + 0.5
      let opaque = false
      if (kind === 'opaque') {
        opaque = true
      }
      else if (kind === 'circle') {
        const dx = px - width * 0.5
        const dy = py - height * 0.5
        const r = m * 0.28
        opaque = dx * dx + dy * dy <= r * r
      }
      else if (kind === 'standee_with_island') {
        const body = Math.abs(px - width * 0.45) <= width * 0.16 && py >= height * 0.22 && py <= height * 0.88
        const hdx = px - width * 0.45
        const hdy = py - height * 0.22
        const hr = m * 0.14
        const head = hdx * hdx + hdy * hdy <= hr * hr
        const idx = px - width * 0.80
        const idy = py - height * 0.30
        const ir = m * 0.07
        const island = idx * idx + idy * idy <= ir * ir
        opaque = body || head || island
      }
      else if (kind === 'keychain_silhouette') {
        const nx = (px - width * 0.5) / (width * 0.26)
        const ny = (py - height * 0.58) / (height * 0.26)
        opaque = nx * nx + ny * ny <= 1.0
      }
      if (opaque) {
        const off = (y * width + x) * 4
        data[off] = 200
        data[off + 1] = 160
        data[off + 2] = 220
        data[off + 3] = 255
      }
    }
  }
  return data
}

function makeSample(kind: SampleKind, width: number, height: number) {
  const data = new Uint8Array(width * height * 4)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++) {
      const fx = x / width
      const fy = y / height
      let ink = false
      switch (kind) {
        case 'full':
          ink = true
          break
        case 'blank':
          ink = false
          break
        case 'left_strip':
          ink = fx < 0.02
          break
        case 'center_blob':
          ink = Math.abs(fx - 0.5) < 0.03 && Math.abs(fy - 0.5) < 0.1
          break
        case 'book_pages':
          ink = (fx === 0.25 || fx === 0.75) && fy === 0.5
          break
        case 'top_gap_center':
          ink = fx !== 0.5 || fy > 0
          break
        case 'corner_cut':
          ink = fx + fy > 0.1
          break
        case 'upper_part':
          ink = fy < 0.75
          break
      }
      data[(y * width + x) * 4 + 3] = ink ? 255 : 0
    }
  }
  return { width, height, data }
}

function makeContour(kind: ContourKind): DieCutContourResult | null | undefined {
  const rect: DieCutContourResult = {
    pointsNorm: [[0.2, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]],
    boundsNorm: [0.2, 0.1, 0.8, 0.9],
    hasTab: false,
    tabCenterXNorm: 0.5,
  }
  const standeeTab: DieCutContourResult = {
    pointsNorm: [[0.1, 0.1], [0.9, 0.1], [0.9, 0.8], [0.65, 0.8], [0.65, 0.96], [0.35, 0.96], [0.35, 0.8], [0.1, 0.8]],
    boundsNorm: [0.1, 0.1, 0.9, 0.96],
    hasTab: true,
    tabCenterXNorm: 0.5,
  }
  switch (kind) {
    case 'none': return undefined
    case 'fallback_null': return null
    case 'valid_rect': return rect
    case 'close_to_trim': return { ...rect, pointsNorm: [[3.999 / 58, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]] }
    case 'outside_trim': return { ...rect, pointsNorm: [[3.9 / 58, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]] }
    case 'outside_sheet': return { ...rect, pointsNorm: [[-0.02, 0.4], [0.5, 0.2], [0.5, 0.8]] }
    case 'self_intersect': return { ...rect, pointsNorm: [[0, 0], [1, 1], [1, 0], [0, 0.5]] }
    case 'degenerate': return { ...rect, pointsNorm: [[0, 0], [0, 0.1], [0, 0.3]] }
    case 'through_hole': return { ...rect, pointsNorm: rect.pointsNorm.map(([x, y]) => [x, Math.max(y, 0.11)]) }
    case 'standee_tab_good': return standeeTab
    case 'standee_tab_narrow': return standeeTab
  }
}

function expectPointsClose(actual: Array<[number, number]>, expected: Array<[number, number]>, eps = 1e-9) {
  expect(actual.length).toBe(expected.length)
  for (let i = 0; i < actual.length; i++) {
    expect(Math.abs(actual[i]![0] - expected[i]![0])).toBeLessThanOrEqual(eps)
    expect(Math.abs(actual[i]![1] - expected[i]![1])).toBeLessThanOrEqual(eps)
  }
}

const golden: GoldenFile = JSON.parse(
  readFileSync(resolve(import.meta.dirname, '../../../fixtures/print-golden/v1.json'), 'utf8'),
)

describe('print-golden v1', () => {
  it('matches schema and all 28 built-in templates', () => {
    expect(golden.schema).toBe('saier.print-golden.v1')
    expect(golden.templates.length).toBe(BUILTIN_PRINT_TEMPLATES.length)
    for (const tc of golden.templates) {
      const spec = getTemplate(tc.id)
      const pixelSize = printTemplatePixelSize(spec)
      expect(pixelSize).toEqual(tc.pixel_size)
      expect(resolvePrintTemplateCanvasSize(spec, 16384)).toEqual(tc.recommended_canvas_size)
      expect(Math.abs(printTemplateTotalWidthMm(spec) - tc.total_width_mm)).toBeLessThanOrEqual(1e-9)
      expect(Math.abs(printTemplateTotalHeightMm(spec) - tc.total_height_mm)).toBeLessThanOrEqual(1e-9)
      const geom = buildPrintTemplateGeometry(spec, pixelSize)
      expectPointsClose(geom.trim_mask_loop_doc, tc.trim_mask_loop_doc)
      expect(geom.guides.length).toBe(tc.guides.length)
      for (let i = 0; i < geom.guides.length; i++) {
        expect(geom.guides[i]!.role).toBe(tc.guides[i]!.role)
        expect(geom.guides[i]!.closed).toBe(tc.guides[i]!.closed)
        expectPointsClose(geom.guides[i]!.points_doc, tc.guides[i]!.points_doc)
      }
    }
  })

  it('matches artwork_fit cases', () => {
    for (const tc of golden.artwork_fit) {
      expect(Math.abs(printArtworkScale(tc.sheet, tc.image, 1) - tc.scale_at_1)).toBeLessThanOrEqual(1e-9)
      const actual = fitPrintArtwork(tc.sheet, tc.image, tc.fit, tc.rotation)
      expect(Math.abs(actual.offsetX - tc.transform.offsetX)).toBeLessThanOrEqual(1e-9)
      expect(Math.abs(actual.offsetY - tc.transform.offsetY)).toBeLessThanOrEqual(1e-9)
      expect(Math.abs(actual.scale - tc.transform.scale)).toBeLessThanOrEqual(1e-9)
      expect(Math.abs(actual.rotation - tc.transform.rotation)).toBeLessThanOrEqual(1e-9)
    }
  })

  it('matches die_cut cases', () => {
    for (const tc of golden.die_cut) {
      const spec = getTemplate(tc.template_id)
      const rgba = makeDieCutRgba(tc.recipe, tc.width, tc.height)
      const res = extractDieCutContour(rgba, tc.width, tc.height, printTemplateDieCutOptions(spec, tc.target))
      if (!tc.result) {
        expect(res).toBeNull()
      }
      else {
        expect(res).not.toBeNull()
        expect(res!.hasTab).toBe(tc.result.has_tab)
        expect(Math.abs(res!.tabCenterXNorm - tc.result.tab_center_x_norm)).toBeLessThanOrEqual(1e-9)
        for (let i = 0; i < 4; i++)
          expect(Math.abs(res!.boundsNorm[i]! - tc.result.bounds_norm[i]!)).toBeLessThanOrEqual(1e-9)
        expectPointsClose(res!.pointsNorm, tc.result.points_norm)
        expect(polygonHasSelfIntersection(res!.pointsNorm)).toBe(tc.result.self_intersects)
        expect(triangulateSimplePolygon2D(res!.pointsNorm).length / 3).toBe(tc.result.triangle_count)
      }
    }
  })

  it('matches preflight matrix cases', () => {
    for (const tc of golden.preflight) {
      const baseSpec = getTemplate(tc.spec_id)
      const spec = tc.spec_overrides ? { ...baseSpec, ...tc.spec_overrides } : baseSpec
      const sample = makeSample(tc.sample_kind, tc.sample_width, tc.sample_height)
      const contour = makeContour(tc.contour_kind)
      const actual = preflightPrint({
        spec,
        source: tc.source,
        transform: tc.transform,
        sample,
        ...(contour !== undefined ? { contour } : {}),
      })
      expect(actual).toEqual(tc.expected)
    }
  })

  it('preserves physical sticker margins on large and wide sheets and emits PDF cut page fallback', async () => {
    const base = getTemplate('paper_sticker_7cm')
    const rw = 192
    const rh = 192
    const rgba = new Uint8Array(rw * rh * 4)
    for (let y = 0; y < rh; y++) {
      for (let x = 0; x < rw; x++) {
        if (x >= rw * 0.3 && x < rw * 0.7 && y >= rh * 0.3 && y < rh * 0.7) {
          const i = (y * rw + x) * 4
          rgba[i] = 240
          rgba[i + 1] = 100
          rgba[i + 2] = 140
          rgba[i + 3] = 255
        }
      }
    }

    const widths: number[] = []
    for (const marginMm of [1, 2, 3]) {
      const spec = {
        ...base,
        trim_width_mm: 400,
        trim_height_mm: 400,
        bleed_mm: 2,
        cut_policy: { default_mode: 'alpha' as const, allow_alpha: true, margin_mm: marginMm },
      }
      const c = extractDieCutContour(rgba, rw, rh, printTemplateDieCutOptions(spec, 'sheet'))!
      widths.push(c.boundsNorm[2] - c.boundsNorm[0])
    }
    expect(widths[0]!).toBeLessThan(widths[1]!)
    expect(widths[1]!).toBeLessThan(widths[2]!)

    const wide = {
      ...base,
      trim_width_mm: 400,
      trim_height_mm: 100,
      bleed_mm: 2,
      cut_policy: { default_mode: 'alpha' as const, allow_alpha: true, margin_mm: 2 },
    }
    const wideC = extractDieCutContour(rgba, rw, rh, printTemplateDieCutOptions(wide, 'sheet'))!
    const leftMm = (0.3 - wideC.boundsNorm[0]) * printTemplateTotalWidthMm(wide)
    const topMm = (0.3 - wideC.boundsNorm[1]) * printTemplateTotalHeightMm(wide)
    expect(Math.abs(leftMm - 2)).toBeLessThan(1.4)
    expect(Math.abs(topMm - 2)).toBeLessThan(0.8)

    const tinyRgba = new Uint8Array(4 * 4 * 4).fill(255)
    const pdfBytes = await encodePrintPdf({
      spec: base,
      width: 4,
      height: 4,
      rgba: tinyRgba,
      colorMode: 'rgb',
      compress: raw => raw,
    })
    const pdfText = new TextDecoder().decode(pdfBytes)
    expect(pdfText).toContain('/Count 2')

    // P1 repro: 500×500mm sticker with 2mm bleed and 1mm border must stay outside [0.25..0.75] artwork.
    const small = {
      ...base,
      trim_width_mm: 500,
      trim_height_mm: 500,
      bleed_mm: 2,
      cut_policy: { default_mode: 'alpha' as const, allow_alpha: true, margin_mm: 1 },
    }
    const sq = new Uint8Array(rw * rh * 4)
    for (let y = 0; y < rh; y++) {
      for (let x = 0; x < rw; x++) {
        if (x >= rw / 4 && x < rw * 3 / 4 && y >= rh / 4 && y < rh * 3 / 4) {
          const i = (y * rw + x) * 4
          sq[i] = 240
          sq[i + 1] = 100
          sq[i + 2] = 140
          sq[i + 3] = 255
        }
      }
    }
    const smallC = extractDieCutContour(sq, rw, rh, printTemplateDieCutOptions(small, 'sheet'))!
    expect(smallC.boundsNorm[0]).toBeLessThan(0.25)
    expect(smallC.boundsNorm[1]).toBeLessThan(0.25)
    expect(smallC.boundsNorm[2]).toBeGreaterThan(0.75)
    expect(smallC.boundsNorm[3]).toBeGreaterThan(0.75)

    // P2 repro: 10cm standee with 3mm cut_policy margin compensates plug width using X margin.
    const standee = {
      ...getTemplate('acrylic_standee_10cm'),
      cut_policy: { default_mode: 'alpha' as const, allow_alpha: true, margin_mm: 3 },
    }
    const standeeC = extractDieCutContour(sq, rw, rh, printTemplateDieCutOptions(standee, 'sheet'))!
    const pf = preflightPrint({
      spec: standee,
      source: [rw, rh],
      transform: { offsetX: 0, offsetY: 0, scale: 1, rotation: 0 },
      sample: { width: rw, height: rh, data: sq },
      contour: standeeC,
    })
    expect(pf.cut.issues.some(i => i.code === 'slot')).toBe(false)
  })
})
