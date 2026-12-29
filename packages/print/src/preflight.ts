import type { PrintArtworkTransform, PrintSize } from './artwork'
import type { BleedFillMode } from './delivery'
import type { DieCutContourResult } from './printDieCut'
import type { PrintTemplateSpec } from './printTemplate'
import { printArtworkScale, printTemplatePixelSize } from './artwork'
import { polygonHasSelfIntersection } from './printDieCut'
import { buildPrintTemplateGeometry, BUILTIN_PRINT_TEMPLATES, MM_PER_INCH, printTemplateTotalHeightMm, printTemplateTotalWidthMm, specAllowsAlphaDieCut } from './printTemplate'

type Point = [number, number]

/** A small RGBA rendering of the full sheet. Exclude backgrounds, masks and guides. */
export interface PrintSheetSample {
  width: number
  height: number
  data: Uint8ClampedArray | Uint8Array
}

/** Use the same placement and contour that will be sent to the output encoder. */
export interface PrintPreflightInput {
  spec: PrintTemplateSpec
  source: PrintSize
  transform: PrintArtworkTransform
  sample: PrintSheetSample
  /** undefined for template cuts, null for an attempted automatic cut that fell back. */
  contour?: DieCutContourResult | null
  /** Optional automatic bleed extension mode active during export. */
  bleedFill?: BleedFillMode
}

export interface PrintResolution {
  effectivePpi: number
  targetDpi: number
  recommendedDpi: number
  requiredPixels: PrintSize
  issues: ('upsampled' | 'low-output-dpi')[]
}

export interface PrintPreflight {
  resolution: PrintResolution
  bleed: {
    mm: number
    recommendedMm: number
    fullBleed: boolean
    issues: ('missing' | 'small' | 'uncovered' | 'transparent-edge' | 'empty')[]
  }
  safe: {
    mm: number
    bottomMm: number
    recommendedMm: number
    recommendedBottomMm: number
    checkedSilhouette: boolean
    issues: ('missing' | 'small' | 'small-bottom' | 'outside')[]
  }
  cut: {
    kind: 'automatic' | 'template' | 'fallback'
    /** Measured across the centre of the slot, in physical millimetres. */
    tabWidthMm?: number
    issues: ('no-contour' | 'invalid' | 'outside-sheet' | 'outside-trim' | 'hole' | 'slot' | 'overlap')[]
  }
}

/** A rigid rotation or a viewport zoom does not change the source pixel density. */
export function printResolution(spec: PrintTemplateSpec, source: PrintSize, scale: number): PrintResolution {
  // The physical density is independent of export pixel rounding. Test actual
  // resampling separately, using the exact dimensions of the PNG.
  const mmPerPixel = printArtworkScale([printTemplateTotalWidthMm(spec), printTemplateTotalHeightMm(spec)], source, scale)
  const ratio = printArtworkScale(printTemplatePixelSize(spec), source, scale)
  const recommendedDpi = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === spec.id)?.spec.dpi ?? spec.dpi
  const issues: PrintResolution['issues'] = []
  if (ratio > 1 + 1e-9)
    issues.push('upsampled')
  if (spec.dpi < recommendedDpi)
    issues.push('low-output-dpi')
  const need = (px: number) => Math.ceil(px * ratio - 1e-8)
  return {
    effectivePpi: MM_PER_INCH / mmPerPixel,
    requiredPixels: [need(source[0]), need(source[1])],
    targetDpi: spec.dpi,
    recommendedDpi,
    issues,
  }
}

function contains(loop: Point[], x: number, y: number): boolean {
  let inside = false
  for (let i = 0, j = loop.length - 1; i < loop.length; j = i++) {
    const [a, b] = loop[i]!
    const [c, d] = loop[j]!
    if ((b > y) !== (d > y) && x < a + (c - a) * (y - b) / (d - b))
      inside = !inside
  }
  return inside
}

// Measure the connected interval around the slot centre, not the bounding box
// of the full silhouette (a concave outline can cross this scanline many times).
function tabWidth(loop: Point[], x: number, y: number): number {
  if (!contains(loop, x, y))
    return 0
  let left = -Infinity
  let right = Infinity
  for (let i = 0; i < loop.length; i++) {
    const [a, b] = loop[i]!
    const [c, d] = loop[(i + 1) % loop.length]!
    if ((b > y) === (d > y))
      continue
    const crossing = a + (c - a) * (y - b) / (d - b)
    if (crossing <= x)
      left = Math.max(left, crossing)
    if (crossing >= x)
      right = Math.min(right, crossing)
  }
  return right - left
}

function distanceToEdge(loop: Point[], x: number, y: number): number {
  let distance = Infinity
  for (let i = 0; i < loop.length; i++) {
    const [a, b] = loop[i]!
    const [c, d] = loop[(i + 1) % loop.length]!
    const dx = c - a
    const dy = d - b
    const t = Math.max(0, Math.min(1, ((x - a) * dx + (y - b) * dy) / (dx * dx + dy * dy || 1)))
    distance = Math.min(distance, Math.hypot(x - a - dx * t, y - b - dy * t))
  }
  return distance
}

// A contour can be outside the export sheet even when the alpha that produced it fits.
function checkCut(spec: PrintTemplateSpec, contour: PrintPreflightInput['contour'], trim: Point[]): PrintPreflight['cut'] {
  const issues: PrintPreflight['cut']['issues'] = []
  const kind = contour ? 'automatic' : contour === null ? 'fallback' : 'template'
  if (kind === 'fallback')
    issues.push('no-contour')
  const w = printTemplateTotalWidthMm(spec)
  const h = printTemplateTotalHeightMm(spec)
  const loop = contour?.pointsNorm.map<Point>(([x, y]) => [x * w, y * h]) ?? trim
  const area = loop.reduce((sum, [x, y], i) => {
    const [a, b] = loop[(i + 1) % loop.length]!
    return sum + x * b - y * a
  }, 0)
  if (loop.length < 3 || !Number.isFinite(area) || Math.abs(area) < 1e-6 || polygonHasSelfIntersection(loop))
    issues.push('invalid')
  const outside = (margin: number) => loop.some(([x, y]) => x < margin || y < margin || x > w - margin || y > h - margin)
  if (outside(-1e-6))
    issues.push('outside-sheet')
  // The sheet and trimmed PNG are rounded independently. Sub-pixel
  // discrepancies at the trim line are not actionable clipping warnings.
  else if (contour && outside(spec.bleed_mm - MM_PER_INCH / (2 * spec.dpi)))
    issues.push('outside-trim')

  const hole = spec.punch_hole_mm
  if (hole) {
    const y = spec.bleed_mm + hole.offset_top_mm
    const radius = hole.diameter_mm / 2
    if (hole.offset_top_mm <= radius || spec.trim_width_mm <= hole.diameter_mm
      || !contains(loop, w / 2, y) || distanceToEdge(loop, w / 2, y) <= radius) {
      issues.push('hole')
    }
  }
  const slot = spec.standee_slot_mm
  let tabWidthMm: number | undefined
  if (slot) {
    const y = h - spec.bleed_mm - slot.height_mm / 2
    if (contour?.hasTab && !issues.includes('invalid'))
      tabWidthMm = tabWidth(loop, w / 2, y)
    // Allow one cell per edge of the default 128 × 128 extraction grid.
    // This accounts for discretization only, not a factory machining tolerance.
    if (slot.width_mm >= spec.trim_width_mm || slot.height_mm >= spec.trim_height_mm
      || (contour && (!tabWidthMm || Math.abs(tabWidthMm - slot.width_mm) > 2 * w / 128))) {
      issues.push('slot')
    }
  }
  return { kind, issues, tabWidthMm }
}

// Walk every edge, including the long straight sections between rounded corners.
function hasTransparentEdge(loop: Point[], sample: PrintSheetSample): boolean {
  const { width, height, data } = sample
  return loop.some(([x, y], i) => {
    const [a, b] = loop[(i + 1) % loop.length]!
    const steps = Math.max(1, Math.ceil(Math.hypot(a - x, b - y)))
    for (let n = 0; n < steps; n++) {
      const col = Math.min(width - 1, Math.max(0, Math.floor(x + (a - x) * n / steps)))
      const row = Math.min(height - 1, Math.max(0, Math.floor(y + (b - y) * n / steps)))
      if (data[(row * width + col) * 4 + 3]! < 38)
        return true
    }
    return false
  })
}

/**
 * Compare template settings with their original preset, and inspect the actual artwork.
 * Alpha is a conservative silhouette hint. Flattened lettering and faces need human review.
 */
export function preflightPrint({ spec, source, transform, sample, contour, bleedFill = 'none' }: PrintPreflightInput): PrintPreflight {
  const { width, height, data } = sample
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0 || data.length < width * height * 4)
    throw new RangeError('Invalid print sheet sample')
  const preset = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === spec.id)?.spec ?? spec
  const bleed: PrintPreflight['bleed'] = {
    mm: spec.bleed_mm,
    recommendedMm: preset.bleed_mm,
    fullBleed: !spec.transparent_background && !specAllowsAlphaDieCut(spec),
    issues: [],
  }
  const safe: PrintPreflight['safe'] = {
    mm: spec.safe_margin_mm,
    bottomMm: spec.safe_margin_bottom_mm ?? spec.safe_margin_mm,
    recommendedMm: preset.safe_margin_mm,
    recommendedBottomMm: preset.safe_margin_bottom_mm ?? preset.safe_margin_mm,
    checkedSilhouette: false,
    issues: [],
  }
  if (!bleed.mm)
    bleed.issues.push('missing')
  else if (bleed.mm < bleed.recommendedMm)
    bleed.issues.push('small')

  const sheet = printTemplatePixelSize(spec)
  const [w, h] = sheet
  const { guides, trim_mask_loop_doc: trim } = buildPrintTemplateGeometry(spec, sheet)
  const samplePoints = (points: Point[]) => points.map<Point>(([x, y]) => [x * width / w, y * height / h])
  const boundary = guides.find(g => g.role === 'bleed')!.points_doc
  const trimmed = samplePoints(trim)
  const zones = guides.filter(g => g.role === 'safe').map(g => samplePoints(g.points_doc))
  const holes = guides.filter(g => g.role === 'punch' || g.role === 'slot').map(g => samplePoints(g.points_doc))
  if (!safe.mm || !zones.length)
    safe.issues.push('missing')
  else if (safe.mm < safe.recommendedMm)
    safe.issues.push('small')
  if (spec.safe_margin_bottom_mm != null && safe.bottomMm < safe.recommendedBottomMm)
    safe.issues.push('small-bottom')

  // Invert the exact placement used by drawPrintArtwork. A rotated bounding box alone
  // cannot detect the uncovered corners of a rectangular bleed or a translated image.
  const k = printArtworkScale(sheet, source, transform.scale)
  const radians = transform.rotation * Math.PI / 180
  const c = Math.cos(radians)
  const s = Math.sin(radians)
  const covers = (x: number, y: number, inset = 0) => {
    const dx = x - w * (0.5 + transform.offsetX)
    const dy = y - h * (0.5 + transform.offsetY)
    return Math.abs(dx * c + dy * s) + inset <= source[0] * k / 2 + 1e-6
      && Math.abs(dy * c - dx * s) + inset <= source[1] * k / 2 + 1e-6
  }
  const mmW = printTemplateTotalWidthMm(spec)
  const mmH = printTemplateTotalHeightMm(spec)
  const cut = checkCut(spec, contour, trim.map(([x, y]) => [x * mmW / w, y * mmH / h]))
  let empty = true
  let outside = false
  let overlap = false
  const inset = Math.max(w / width, h / height)
  for (let row = 0; row < height; row++) {
    for (let col = 0; col < width; col++) {
      const x = col + 0.5
      const y = row + 0.5
      if (data[(row * width + col) * 4 + 3]! < 38) {
        // Ignore the blank area beyond a moved opaque image.
        if (!safe.checkedSilhouette && covers(x * w / width, y * h / height, inset))
          safe.checkedSilhouette = true
        continue
      }
      if (empty && contains(trimmed, x, y))
        empty = false
      if (!outside && zones.length && !zones.some(zone => contains(zone, x, y)))
        outside = true
      if (!overlap && holes.some(zone => contains(zone, x, y)))
        overlap = true
    }
  }
  const autoBleedActive = bleedFill !== 'none' && spec.bleed_mm > 0 && bleed.fullBleed
  if (empty)
    bleed.issues.push('empty')
  else if (autoBleedActive && trim.some(([x, y]) => !covers(x, y)))
    bleed.issues.push('uncovered')
  else if (bleed.fullBleed && !autoBleedActive && boundary.some(([x, y]) => !covers(x, y)))
    bleed.issues.push('uncovered')
  else if (bleed.fullBleed && !autoBleedActive && hasTransparentEdge(samplePoints(boundary), sample))
    bleed.issues.push('transparent-edge')
  safe.checkedSilhouette &&= !empty && zones.length > 0
  if (safe.checkedSilhouette && outside)
    safe.issues.push('outside')
  if (overlap)
    cut.issues.push('overlap')
  return { resolution: printResolution(spec, source, transform.scale), bleed, safe, cut }
}
