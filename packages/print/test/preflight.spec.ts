import type { DieCutContourResult, PrintPreflightInput, PrintTemplateSpec } from '../src'
import { describe, expect, it } from 'vitest'
import { BUILTIN_PRINT_TEMPLATES, fitPrintArtwork, preflightPrint, printResolution, printTemplatePixelSize } from '../src'

function template(id: string): PrintTemplateSpec {
  return BUILTIN_PRINT_TEMPLATES.find(t => t.spec.id === id)!.spec
}

function sample(ink = (_x: number, _y: number) => true) {
  const width = 96
  const height = 80
  const data = new Uint8Array(width * height * 4)
  for (let y = 0; y < height; y++) {
    for (let x = 0; x < width; x++)
      data[4 * (y * width + x) + 3] = ink(x / width, y / height) ? 255 : 0
  }
  return { width, height, data }
}

const badge = template('badge_58_circle')
const card = template('paper_postcard')
const chain = template('acrylic_keychain_6cm')
const stand = template('acrylic_standee_10cm')
const spread = template('book_b5_cover_spread')
const transform = { offsetX: 0, offsetY: 0, scale: 1, rotation: 0 }
function inspect(spec = badge, overrides: Partial<PrintPreflightInput> = {}) {
  return preflightPrint({ spec, source: printTemplatePixelSize(spec), sample: sample(), transform, ...overrides })
}

describe('print preflight', () => {
  it('reports source PPI at the placed size independently of zoom and guide settings', () => {
    const avatar = { source: [611, 611] as const }
    const result = inspect(badge, avatar)
    expect(Math.round(result.resolution.effectivePpi)).toBe(222)
    expect(result.resolution).toMatchObject({ issues: ['upsampled'], requiredPixels: [965, 965], targetDpi: 350 })
    const rotated = inspect({ ...badge, visible: false, show_trim_mask: false }, { ...avatar, transform: { ...transform, rotation: -40 } })
    expect(rotated.resolution).toEqual(result.resolution)
    expect(rotated.bleed.issues).toEqual([])
    expect(printResolution(badge, avatar.source, 2).effectivePpi).toBe(result.resolution.effectivePpi / 2)
    expect(printResolution({ ...badge, dpi: 150 }, avatar.source, 1).issues).toEqual(['low-output-dpi'])
    expect(printResolution({ ...badge, dpi: 1200 }, avatar.source, 1).effectivePpi).toBe(result.resolution.effectivePpi)
    expect(printResolution(spread, [1000, 1000], 1).requiredPixels).toEqual([5167, 5167])
  })

  it('accepts a full sheet with the original settings of every template', () => {
    for (const { spec } of BUILTIN_PRINT_TEMPLATES) {
      const result = inspect(spec)
      expect(result.resolution.issues).toEqual([])
      expect(result.bleed.issues).toEqual([])
      expect(result.safe.issues).toEqual([])
      expect(result.safe.checkedSilhouette).toBe(false)
      expect(result.cut.issues).toEqual(spec.punch_hole_mm || spec.standee_slot_mm ? ['overlap'] : [])
    }
  })

  it('uses actual bleed contours, including rotated corners and translated edges', () => {
    expect(inspect(badge, { transform: { ...transform, offsetY: 0.001 } }).bleed.issues).toEqual(['uncovered'])
    const t = { ...transform, rotation: 45 }
    expect(inspect(card, { transform: t }).bleed.issues).toEqual(['uncovered'])
    const size = printTemplatePixelSize(card)
    expect(inspect(card, { transform: fitPrintArtwork(size, size, 'cover', 45) }).bleed.issues).toEqual([])
    expect(inspect(card, { sample: sample((x, y) => x !== 0.5 || y > 0) }).bleed.issues).toEqual(['transparent-edge'])
    expect(inspect(badge, { sample: sample((x, y) => x + y > 0.1) }).bleed.issues).toEqual([])
    expect(inspect({ ...badge, bleed_mm: 5.9 }).bleed.issues).toEqual(['small'])
    expect(inspect({ ...badge, bleed_mm: 0 }).bleed.issues).toEqual(['missing'])
  })

  it('distinguishes blank art, transparent stock and alpha outside both book safe zones', () => {
    expect(inspect(chain, { sample: sample(() => false) }).bleed.issues).toEqual(['empty'])
    expect(inspect(chain, { sample: sample(x => x < 0.02) }).bleed.issues).toEqual(['empty'])
    const center = sample((x, y) => Math.abs(x - 0.5) < 0.03 && Math.abs(y - 0.5) < 0.1)
    const acrylic = inspect(chain, { sample: center })
    expect(acrylic.safe.checkedSilhouette).toBe(true)
    expect(acrylic.safe.issues).toEqual([])
    expect(acrylic.bleed.issues).toEqual([])
    expect(inspect(spread, { sample: center }).safe.issues).toEqual(['outside'])
    const pages = sample((x, y) => (x === 0.25 || x === 0.75) && y === 0.5)
    expect(inspect(spread, { sample: pages }).safe.issues).toEqual([])
    expect(inspect({ ...badge, safe_margin_mm: 0 }).safe.issues).toEqual(['missing'])
    expect(inspect({ ...template('paper_polaroid'), safe_margin_mm: 2, safe_margin_bottom_mm: 6 }).safe.issues)
      .toEqual(['small', 'small-bottom'])
  })

  it('distinguishes deliberate template cuts from fallback, invalid loops and clipping', () => {
    const contour: DieCutContourResult = {
      pointsNorm: [[0.2, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]],
      boundsNorm: [0.2, 0.1, 0.8, 0.9],
      hasTab: false,
      tabCenterXNorm: 0.5,
    }
    const spec = { ...chain, punch_hole_mm: null }
    expect(inspect(spec).cut).toEqual({ kind: 'template', issues: [] })
    expect(inspect(spec, { contour: null }).cut).toEqual({ kind: 'fallback', issues: ['no-contour'] })
    const cut = (pointsNorm: DieCutContourResult['pointsNorm']) => inspect(spec, { contour: { ...contour, pointsNorm } }).cut.issues
    expect(cut(contour.pointsNorm)).toEqual([])
    const closeToTrim = (x: number) => cut([[x / 58, 0.1], [0.8, 0.1], [0.8, 0.9], [0.2, 0.9]])
    expect(closeToTrim(3.999)).toEqual([])
    expect(closeToTrim(3.9)).toEqual(['outside-trim'])
    expect(cut([[0, 0], [1, 1], [1, 0], [0, 0.5]])).toContain('invalid')
    expect(cut([[0, 0], [0, 0.1], [0, 0.3]])).toContain('invalid')
    expect(cut([[0, 0], [1, 0], [1, 1]])).toEqual(['outside-trim'])
    expect(cut([[-0.02, 0.4], [0.5, 0.2], [0.5, 0.8]])).toEqual(['outside-sheet'])
    // Hole centre is 8.5 mm down the sheet. A top edge at 6.8 mm clears
    // its 1.5 mm radius, while a top edge at 7.48 mm cuts through it.
    expect(inspect(chain, { contour }).cut.issues).not.toContain('hole')
    const through = { ...contour, pointsNorm: contour.pointsNorm.map<[number, number]>(([x, y]) => [x, Math.max(y, 0.11)]) }
    expect(inspect(chain, { contour: through }).cut.issues).toContain('hole')
    expect(inspect(stand, { contour }).cut.issues).toContain('slot')
  })

  it('detects punched holes crossing an edge, impossible slots and ink over hardware', () => {
    const result = inspect({ ...chain, punch_hole_mm: { diameter_mm: 4, offset_top_mm: 2 } })
    expect(result.cut.issues).toEqual(['hole', 'overlap'])
    expect(inspect({ ...stand, standee_slot_mm: { height_mm: 3, width_mm: 70 } }).cut.issues).toEqual(['slot', 'overlap'])
    expect(() => inspect(badge, { sample: { ...sample(), data: new Uint8Array() } })).toThrow(RangeError)
  })

  it('measures the actual plug in the contour rather than trusting the requested width', () => {
    const contour: DieCutContourResult = {
      pointsNorm: [[0.1, 0.1], [0.9, 0.1], [0.9, 0.8], [0.65, 0.8], [0.65, 0.96], [0.35, 0.96], [0.35, 0.8], [0.1, 0.8]],
      boundsNorm: [0.1, 0.1, 0.9, 0.96],
      tabCenterXNorm: 0.5,
      hasTab: true,
    }
    const artwork = sample((_x, y) => y < 0.75)
    const normal = inspect(stand, { sample: artwork, contour })
    expect(normal.cut.tabWidthMm).toBeCloseTo(23.4)
    expect(normal.cut.issues).toEqual([])
    const narrow = { ...stand, standee_slot_mm: { width_mm: 1, height_mm: 3 } }
    expect(inspect(narrow, { sample: artwork, contour }).cut.issues).toEqual(['slot'])
  })
})
