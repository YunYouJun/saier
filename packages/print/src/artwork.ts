import type { PrintTemplateSpec } from './printTemplate'
import { mmToPx, printTemplateTotalHeightMm, printTemplateTotalWidthMm, sanitizePrintTemplateSpec } from './printTemplate'

/** Width and height, in the same units for both axes. */
export type PrintSize = readonly [number, number]

/** Placement is independent of preview size, viewport zoom and device pixel ratio. */
export interface PrintArtworkTransform {
  /** Centre offset as a fraction of the full sheet, including the bleed. */
  offsetX: number
  offsetY: number
  /** Relative to filling the unrotated sheet without stretching. */
  scale: number
  /** Clockwise degrees. */
  rotation: number
}

/** Minimal drawing API shared by browser and mini-program 2D canvas adapters. */
export interface PrintDrawingContext<Image> {
  save: () => void
  restore: () => void
  translate: (x: number, y: number) => void
  rotate: (radians: number) => void
  drawImage: (image: Image, x: number, y: number, width: number, height: number) => void
}

/**
 * Physical output size. Unlike the editor's bounded canvas allocation helper,
 * this never silently lowers the print resolution to meet a device limit.
 */
export function printTemplatePixelSize(spec: PrintTemplateSpec): [number, number] {
  const s = sanitizePrintTemplateSpec(spec)
  return [
    Math.round(mmToPx(printTemplateTotalWidthMm(s), s.dpi)),
    Math.round(mmToPx(printTemplateTotalHeightMm(s), s.dpi)),
  ]
}

/** Sheet units per original pixel at the specified placement scale. */
export function printArtworkScale([w, h]: PrintSize, [iw, ih]: PrintSize, scale = 1): number {
  if (![w, h, iw, ih, scale].every(v => Number.isFinite(v) && v > 0))
    throw new RangeError('Invalid sheet or artwork dimensions')
  return Math.max(w / iw, h / ih) * scale
}

/** Fit a rotated image completely inside the sheet or cover all four corners. */
export function fitPrintArtwork(
  sheet: PrintSize,
  image: PrintSize,
  fit: 'cover' | 'contain',
  rotation = 0,
): PrintArtworkTransform {
  const [w, h] = sheet
  const [iw, ih] = image
  const radians = rotation * Math.PI / 180
  const c = Math.abs(Math.cos(radians))
  const s = Math.abs(Math.sin(radians))
  const ratio = fit === 'contain'
    ? Math.min(w / (iw * c + ih * s), h / (iw * s + ih * c))
    : Math.max((w * c + h * s) / iw, (w * s + h * c) / ih)
  return { offsetX: 0, offsetY: 0, scale: ratio / printArtworkScale(sheet, image), rotation }
}

/** Draw only the artwork. Background, proof overlays and output encoding belong to the caller. */
export function drawPrintArtwork<Image>(
  ctx: PrintDrawingContext<Image>,
  image: Image,
  source: PrintSize,
  sheet: PrintSize,
  transform: PrintArtworkTransform,
): void {
  const k = printArtworkScale(sheet, source, transform.scale)
  const w = source[0] * k
  const h = source[1] * k
  ctx.save()
  try {
    ctx.translate(sheet[0] * (0.5 + transform.offsetX), sheet[1] * (0.5 + transform.offsetY))
    ctx.rotate(transform.rotation * Math.PI / 180)
    ctx.drawImage(image, -w / 2, -h / 2, w, h)
  }
  finally {
    ctx.restore()
  }
}
