import { describe, expect, it } from 'vitest'
import {
  buildPrintTemplateGeometry,
  buildPrintTemplateSvgData,
  BUILTIN_PRINT_TEMPLATES,
  deserializeSaierProject,
  Document,
  mmToPx,
  PRINT_TEMPLATE_SCHEMA,
  printTemplateTotalWidthMm,
  resolvePrintTemplateCanvasSize,
  serializeSaierProject,
  TiledSurface,
} from '../src'

describe('print templates', () => {
  it('defines 28 unique valid templates matching the shared schema', () => {
    expect(BUILTIN_PRINT_TEMPLATES).toHaveLength(28)
    expect(BUILTIN_PRINT_TEMPLATES[0]?.spec.id).toBe('badge_58_circle')
    const ids = new Set<string>()
    for (const preset of BUILTIN_PRINT_TEMPLATES) {
      expect(ids.has(preset.spec.id)).toBe(false)
      ids.add(preset.spec.id)
      expect(preset.spec.schema).toBe(PRINT_TEMPLATE_SCHEMA)
      expect(preset.recommended_width_px).toBeGreaterThanOrEqual(64)
      expect(preset.recommended_height_px).toBeGreaterThanOrEqual(64)

      const geom = buildPrintTemplateGeometry(preset.spec, [
        preset.recommended_width_px,
        preset.recommended_height_px,
      ])
      expect(geom.trim_mask_loop_doc.length).toBeGreaterThanOrEqual(4)
      expect(geom.guides.some(g => g.role === 'bleed')).toBe(true)
      expect(geom.guides.some(g => g.role === 'trim')).toBe(true)
      expect(geom.guides.some(g => g.role === 'safe')).toBe(true)
    }
  })

  it('computes mmToPx and B5 cover spread spine geometry identically to Rust', () => {
    expect(Math.abs(mmToPx(188, 350) - 2590.5513)).toBeLessThan(0.05)

    const cover = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'book_b5_cover_spread')!
    const spec = { ...cover.spec, spine_width_mm: 8 }
    expect(printTemplateTotalWidthMm(spec)).toBeCloseTo(182 * 2 + 8 + 6, 4)

    const size = resolvePrintTemplateCanvasSize(spec, 16384)
    const geom = buildPrintTemplateGeometry(spec, size)
    expect(geom.guides.filter(g => g.role === 'fold')).toHaveLength(3)
    expect(geom.guides.filter(g => g.role === 'safe')).toHaveLength(2)

    const svg = buildPrintTemplateSvgData(spec, [400, 300])
    expect(svg.maskPath).toContain('Z M')
    expect(svg.guides.length).toBeGreaterThanOrEqual(7)
  })

  it('round-trips dpi, transparentBackground, and printTemplate via saier.project', () => {
    const keychain = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'acrylic_keychain_6cm')!
    const doc = new Document({
      width: 256,
      height: 256,
      dpi: 350,
      transparentBackground: true,
      printTemplate: keychain.spec,
    })
    const layer = doc.addLayer({ id: 'layer-1', label: 'Layer 1' })
    const surfaces = new Map<string, TiledSurface>([
      [layer.id, new TiledSurface({ width: 256, height: 256, tileSize: 256 })],
    ])

    const file = serializeSaierProject({
      document: doc,
      resolveSurface: id => surfaces.get(id),
    })
    expect(file.dpi).toBe(350)
    expect(file.transparentBackground).toBe(true)
    expect(file.printTemplate?.id).toBe('acrylic_keychain_6cm')

    const restored = deserializeSaierProject(file)
    expect(restored.document.dpi).toBe(350)
    expect(restored.document.transparentBackground).toBe(true)
    expect(restored.document.printTemplate?.id).toBe('acrylic_keychain_6cm')
    expect(restored.document.printTemplate?.punch_hole_mm?.diameter_mm).toBe(3)
  })
})
