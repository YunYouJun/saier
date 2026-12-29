import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { describe, expect, it } from 'vitest'
import {
  BUILTIN_PRINT_CATALOG,
  BUILTIN_PRINT_TEMPLATES,
  effectivePrintCutPolicy,
  extractDieCutContour,
  findTemplateMotionHint,
  groupPrintTemplatesByFamily,
  isDieCutSticker,
  PRINT_TEMPLATE_CATALOG_SCHEMA,
  printTemplateDieCutOptions,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
  sanitizePrintTemplateSpec,
  searchPrintTemplates,
  specAllowsAlphaDieCut,
} from '../src'

const catalogJson = JSON.parse(
  readFileSync(resolve(import.meta.dirname, '../../../schemas/print-template-catalog.v1.json'), 'utf8'),
) as {
  schema: string
  entries: Record<string, unknown>
}

describe('print template catalog & search', () => {
  it('matches schemas/print-template-catalog.v1.json 1:1', () => {
    expect(catalogJson.schema).toBe(PRINT_TEMPLATE_CATALOG_SCHEMA)
    expect(Object.keys(BUILTIN_PRINT_CATALOG).sort()).toEqual(Object.keys(catalogJson.entries).sort())
    expect(BUILTIN_PRINT_CATALOG).toEqual(catalogJson.entries)
    expect(BUILTIN_PRINT_TEMPLATES).toHaveLength(28)
    expect(BUILTIN_PRINT_TEMPLATES[0]!.spec.id).toBe('badge_58_circle')
    for (const preset of BUILTIN_PRINT_TEMPLATES) {
      expect(preset.catalog).toBeDefined()
      expect(preset.catalog).toEqual(BUILTIN_PRINT_CATALOG[preset.spec.id])
    }
  })

  it('normalizes legacy soft-proof alias in sanitizePrintTemplateSpec', () => {
    const base = BUILTIN_PRINT_TEMPLATES[0]!.spec
    const sanitized = sanitizePrintTemplateSpec({
      ...base,
      recommended_soft_proof: 'japan_color2001_coated' as typeof base.recommended_soft_proof,
    })
    expect(sanitized.recommended_soft_proof).toBe('japan_color_2001_coated')
  })

  it('groups 28 templates into 12 families with exactly 1 default each', () => {
    const families = groupPrintTemplatesByFamily(BUILTIN_PRINT_TEMPLATES)
    expect(families).toHaveLength(12)
    for (const fam of families) {
      const defaults = fam.variants.filter(v => v.catalog?.is_family_default)
      expect(defaults).toHaveLength(1)
      expect(fam.default_preset.spec.id).toBe(defaults[0]!.spec.id)
    }
    const keychains = families.find(f => f.family_id === 'acrylic_keychain')!
    expect(keychains.variants.map(v => v.spec.id)).toEqual([
      'acrylic_keychain_5cm',
      'acrylic_keychain_6cm',
      'acrylic_keychain_8cm',
    ])
  })

  it('supports bilingual synonym, no-space, full-width, dimension, and boundary search', () => {
    const kc = searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '钥匙扣')
    expect(kc.map(m => m.preset.spec.id)).toEqual([
      'acrylic_keychain_5cm',
      'acrylic_keychain_6cm',
      'acrylic_keychain_8cm',
    ])
    // Family name already contains 钥匙扣, so matchedTag should not redundantly repeat it.
    expect(kc[0]!.matchedTag).toBeUndefined()

    // Non-redundant tag hit shows matchedTag explanation.
    const charm = searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '吊坠')
    expect(charm.length).toBe(3)
    expect(charm[0]!.matchedTag).toBe('吊坠')

    // No-space mixed CJK + size
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '钥匙扣8cm')[0]!.preset.spec.id).toBe('acrylic_keychain_8cm')
    // Full-width digits & unit
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '８ｃｍ 钥匙扣')[0]!.preset.spec.id).toBe('acrylic_keychain_8cm')
    // cm pair -> mm pair equivalence & star separator
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '5*6cm')[0]!.preset.spec.id).toBe('acrylic_keychain_6cm')
    // CJK short synonym
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '吧唧 58 方')[0]!.preset.spec.id).toBe('badge_58_square')
    // Strict numeric boundary: 5cm must NOT match 15cm
    const fiveCm = searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '5cm').map(m => m.preset.spec.id)
    expect(fiveCm).toContain('acrylic_keychain_5cm')
    expect(fiveCm).not.toContain('acrylic_standee_15cm')
    // Decimal dimension pairs stay intact during tokenization
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '4.5x5cm')[0]!.preset.spec.id).toBe('acrylic_keychain_5cm')
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '5.5×8.5cm')[0]!.preset.spec.id).toBe('paper_photocard_55x85')
    // Overflow numeric queries return empty cleanly
    expect(searchPrintTemplates(BUILTIN_PRINT_TEMPLATES, '1000000000000000000cm')).toEqual([])
  })

  it('decouples PrintCutPolicy and produces uniform mm white border on rectangular sheets', () => {
    const sticker = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'paper_sticker_7cm')!.spec
    const clearCard = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'paper_clear_card')!.spec
    const keychain = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'acrylic_keychain_6cm')!.spec

    expect(isDieCutSticker(sticker)).toBe(true)
    expect(specAllowsAlphaDieCut(sticker)).toBe(true)
    expect(isDieCutSticker(clearCard)).toBe(false)
    expect(specAllowsAlphaDieCut(clearCard)).toBe(false)
    expect(effectivePrintCutPolicy(keychain).allow_alpha).toBe(true)
    expect(isDieCutSticker(keychain)).toBe(false)

    // 40×80mm rectangular sticker with 2mm border must produce uniform physical border in X and Y.
    const rectSticker = {
      ...sticker,
      trim_width_mm: 40,
      trim_height_mm: 80,
      bleed_mm: 2,
      cut_policy: { default_mode: 'alpha' as const, allow_alpha: true, margin_mm: 2 },
    }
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
    const contour = extractDieCutContour(rgba, rw, rh, printTemplateDieCutOptions(rectSticker, 'sheet'))!
    const borderLeftMm = (0.3 - contour.boundsNorm[0]) * printTemplateTotalWidthMm(rectSticker)
    const borderTopMm = (0.3 - contour.boundsNorm[1]) * printTemplateTotalHeightMm(rectSticker)
    expect(Math.abs(borderLeftMm - 2)).toBeLessThan(0.35)
    expect(Math.abs(borderTopMm - 2)).toBeLessThan(0.35)
    expect(Math.abs(borderLeftMm - borderTopMm)).toBeLessThan(0.25)
  })

  it('returns interactive motion hints for shaker and sticker queries', () => {
    expect(findTemplateMotionHint('摇摇乐')?.action).toBe('shaker')
    expect(findTemplateMotionHint('弹簧立牌')?.action).toBe('shaker')
    expect(findTemplateMotionHint('模切贴纸')?.action).toBe('peel')
    expect(findTemplateMotionHint('钥匙扣')).toBeUndefined()
  })
})
