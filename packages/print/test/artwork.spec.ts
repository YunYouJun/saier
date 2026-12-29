import { describe, expect, it } from 'vitest'
import {
  buildPrintTemplateGeometry,
  BUILTIN_PRINT_TEMPLATES,
  drawPrintArtwork,
  extractDieCutContourFromAlpha,
  fitPrintArtwork,
  printTemplateDieCutOptions,
  printTemplatePixelSize,
} from '../src'

describe('print layout without a DOM', () => {
  it('produces physical dimensions for all templates without mutating or capping the spec', () => {
    for (const { spec, recommended_width_px, recommended_height_px } of BUILTIN_PRINT_TEMPLATES) {
      const size = printTemplatePixelSize(spec)
      expect(size).toEqual([recommended_width_px, recommended_height_px])
      expect(buildPrintTemplateGeometry(spec, size).guides.every(
        g => g.points_doc.every(([x, y]) => Number.isFinite(x) && Number.isFinite(y)),
      )).toBe(true)
    }
    const badge = BUILTIN_PRINT_TEMPLATES[0]!.spec
    expect(printTemplatePixelSize(badge)).toEqual([965, 965])
    expect(printTemplatePixelSize({ ...badge, trim_width_mm: 500, dpi: 600 })).toEqual([12094, 1654])
    expect(printTemplatePixelSize(badge)).toEqual([965, 965])
  })

  it('includes slots and punched holes in the shared die-cut settings', () => {
    const presets = BUILTIN_PRINT_TEMPLATES.filter(p => p.spec.category === 'acrylic')
    expect(presets).toHaveLength(6)
    for (const { spec } of presets) {
      const options = printTemplateDieCutOptions(spec)
      expect(options.includeStandeeTab).toBe(Boolean(spec.standee_slot_mm))
      if (spec.punch_hole_mm) {
        const expectedCy = (spec.bleed_mm + spec.punch_hole_mm.offset_top_mm) / (spec.trim_height_mm + spec.bleed_mm * 2)
        expect(options.punchHole?.cyNorm).toBeCloseTo(expectedCy)
      }
    }
  })

  it('computes cover and contain against the rotated bounds', () => {
    expect(fitPrintArtwork([300, 200], [100, 100], 'contain').scale).toBeCloseTo(2 / 3)
    expect(fitPrintArtwork([300, 200], [100, 100], 'cover').scale).toBe(1)
    expect(fitPrintArtwork([100, 100], [100, 100], 'cover', 45).scale).toBeCloseTo(Math.SQRT2)
    expect(fitPrintArtwork([100, 100], [100, 100], 'contain', -45).scale).toBeCloseTo(Math.SQRT1_2)
    expect(fitPrintArtwork([100, 200], [200, 100], 'cover', 90).scale).toBeCloseTo(0.5)
    expect(() => fitPrintArtwork([100, 100], [0, 100], 'contain')).toThrow(RangeError)
  })

  it('fits the standee tab on the printed sheet and preserves the original 3D plug', () => {
    const { spec } = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'acrylic_standee_10cm')!
    const alpha = new Uint8Array(128 * 128)
    for (let y = 16; y < 72; y++)
      alpha.fill(255, y * 128 + 24, y * 128 + 65)
    const sheet = extractDieCutContourFromAlpha(alpha, 128, printTemplateDieCutOptions(spec, 'sheet'))!
    const model = extractDieCutContourFromAlpha(alpha, 128, printTemplateDieCutOptions(spec))!
    expect(sheet.tabCenterXNorm).toBe(0.5)
    expect(sheet.boundsNorm[3]).toBeCloseTo(104 / 108, 2)
    expect(model.boundsNorm[3]).toBeGreaterThan(1)
    const plug = sheet.pointsNorm.filter(([, y]) => y > 0.8).map(([x]) => x)
    expect(Math.abs((Math.max(...plug) - Math.min(...plug)) * 78 - 24)).toBeLessThan(2)
  })

  it('works with a five-method adapter, and scales offsets with output size', () => {
    const calls: unknown[][] = []
    const ctx = {
      save: () => calls.push(['save']),
      restore: () => calls.push(['restore']),
      translate: (x: number, y: number) => calls.push(['translate', x, y]),
      rotate: (angle: number) => calls.push(['rotate', angle]),
      drawImage: (id: string, ...args: number[]) => calls.push(['image', id, ...args]),
    }
    const transform = { offsetX: 0.25, offsetY: -0.1, scale: 0.5, rotation: 90 }
    for (const k of [1, 3]) {
      calls.length = 0
      drawPrintArtwork(ctx, 'local-image', [200, 100], [400 * k, 400 * k], transform)
      expect(calls).toEqual([
        ['save'],
        ['translate', 300 * k, 160 * k],
        ['rotate', Math.PI / 2],
        ['image', 'local-image', -200 * k, -100 * k, 400 * k, 200 * k],
        ['restore'],
      ])
    }
  })
})
