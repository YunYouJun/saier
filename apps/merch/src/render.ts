import type { DieCutContourResult, PrintDeliveryKind, PrintGuideRole, PrintSize } from '@saier/print'
import type { Design } from './workshop'
import {
  applyBleedExtensionRgba,
  buildDieCutSvgPath,
  buildPrintTemplateSvgData,
  drawPrintArtwork,
  extractDieCutContour,
  generateWhiteInkRgba,
  mmToPx,
  printTemplateDieCutOptions,
  printTemplatePixelSize,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
  specAllowsAlphaDieCut,
} from '@saier/print'

export const guides = {
  bleed: { label: '出血线', color: '#ef4444', dash: [3, 3] },
  trim: { label: '裁切线', color: '#22d3ee', dash: [] },
  safe: { label: '安全线', color: '#4ade80', dash: [7, 5] },
  fold: { label: '折线', color: '#f59e0b', dash: [5, 3] },
  punch: { label: '挂孔', color: '#a855f7', dash: [3, 3] },
  slot: { label: '插槽', color: '#a855f7', dash: [3, 3] },
  contour: { label: '刀模边', color: '#ec4899', dash: [6, 3] },
} satisfies Record<PrintGuideRole | 'contour', { label: string, color: string, dash: number[] }>

export type OutputKind = Exclude<PrintDeliveryKind, 'white_ink'>
type SheetKind = 'preview' | 'texture' | 'comparison' | 'print' | 'proof' | 'trim'

function context(canvas: HTMLCanvasElement): CanvasRenderingContext2D {
  const ctx = canvas.getContext('2d')
  if (!ctx)
    throw new Error('画布空间不足，请降低分辨率后重试。')
  return ctx
}

function draw(ctx: CanvasRenderingContext2D, design: Design, size: PrintSize): void {
  const art = design.artwork
  if (art)
    drawPrintArtwork(ctx, art.image, art.size, size, design.transform)
}

/** Sample just the placed artwork in normalized sheet coordinates, even for large exports. */
export function sampleArtwork(design: Design): ImageData {
  const size = printTemplatePixelSize(design.spec)
  const scratch = document.createElement('canvas')
  const side = 192
  scratch.width = scratch.height = side
  const ctx = context(scratch)
  ctx.scale(side / size[0], side / size[1])
  draw(ctx, design, size)
  return ctx.getImageData(0, 0, side, side)
}

/** Keep the exact same contour for preflight, preview and vector output. */
export function sheetContour(design: Design, sample?: ImageData): DieCutContourResult | null | undefined {
  if (!specAllowsAlphaDieCut(design.spec) || !design.dieCut || !design.artwork)
    return undefined
  const { data, width, height } = sample ?? sampleArtwork(design)
  return extractDieCutContour(data, width, height, printTemplateDieCutOptions(design.spec, 'sheet'))
}

function contour(design: Design, size: [number, number]): string | null {
  const result = sheetContour(design)
  return result ? buildDieCutSvgPath(result.pointsNorm, size) : null
}

/** Vector reference sheet. Physical page dimensions are independent of screen zoom. */
export function guideSvg(design: Design): string {
  const { spec } = design
  const size = printTemplatePixelSize(spec)
  const { guides: lines } = buildPrintTemplateSvgData(spec, size)
  const die = contour(design, size)
  const paths = lines.map(({ d, role }) => `<path data-role="${role}" stroke="${guides[role].color}" d="${d}"/>`)
  if (die)
    paths.push(`<path data-role="contour" stroke="${guides.contour.color}" d="${die}"/>`)
  return `<svg xmlns="http://www.w3.org/2000/svg" width="${printTemplateTotalWidthMm(spec)}mm" height="${printTemplateTotalHeightMm(spec)}mm" viewBox="0 0 ${size.join(' ')}" fill="none" stroke-width="${spec.dpi / 254}">${paths.join('')}</svg>`
}

/** Pixel dimensions without cropping the bleed in the print or proof file. */
export function outputSize(design: Design, kind: SheetKind): [number, number] {
  if (kind === 'trim' || kind === 'texture' || kind === 'comparison')
    return printTemplatePixelSize({ ...design.spec, bleed_mm: 0 })
  return printTemplatePixelSize(design.spec)
}

/**
 * Render in sheet coordinates. Preview zoom and DPR only set the backing buffer.
 * The print path deliberately excludes masks, clipping and reference strokes.
 */
export function renderSheet(
  canvas: HTMLCanvasElement,
  design: Design,
  kind: SheetKind,
  target: PrintSize = outputSize(design, kind),
  dpr = 1,
): void {
  const { spec } = design
  const size = printTemplatePixelSize(spec)
  const [w, h] = size
  const [outW, outH] = outputSize(design, kind)
  canvas.width = Math.max(1, Math.round(target[0]))
  canvas.height = Math.max(1, Math.round(target[1]))
  const ctx = context(canvas)
  ctx.scale(canvas.width / outW, canvas.height / outH)
  ctx.translate((outW - w) / 2, (outH - h) / 2)
  ctx.imageSmoothingQuality = 'high'
  const { guides: lines, maskPath } = buildPrintTemplateSvgData(spec, size)
  const bleed = lines.find(g => g.role === 'bleed')!.d
  const trim = lines.find(g => g.role === 'trim')!.d
  const die = kind === 'print' || kind === 'texture' ? null : contour(design, size)
  if (kind === 'preview')
    ctx.clip(new Path2D(bleed))
  if (kind === 'trim' || kind === 'comparison') {
    const outline = new Path2D(die || trim)
    ctx.clip(outline)
    for (const line of lines.filter(g => g.role === 'punch')) {
      ctx.clip(new Path2D(`M0 0H${w}V${h}H0Z ${line.d}`), 'evenodd')
      if (kind === 'comparison')
        outline.addPath(new Path2D(line.d))
    }
    if (kind === 'comparison' && spec.transparent_background) {
      // Show the clear material around the artwork, including the rim of the hole.
      ctx.fillStyle = 'rgba(221, 236, 255, 0.46)'
      ctx.fillRect(0, 0, w, h)
      ctx.lineWidth = 3 * dpr * outW / canvas.width
      ctx.strokeStyle = 'rgba(255, 255, 255, 0.9)'
      ctx.stroke(outline)
    }
  }
  if (!spec.transparent_background) {
    ctx.fillStyle = '#fff'
    ctx.fillRect(0, 0, w, h)
  }
  else if (kind === 'preview') {
    // Keep the checker tile in screen pixels even for oversized print specs.
    ctx.save()
    ctx.resetTransform()
    const tile = document.createElement('canvas')
    const side = Math.max(1, Math.round(9 * dpr))
    tile.width = tile.height = side * 2
    const pattern = context(tile)
    pattern.fillStyle = '#fff'
    pattern.fillRect(0, 0, side * 2, side * 2)
    pattern.fillStyle = '#e7eaf0'
    pattern.fillRect(0, 0, side, side)
    pattern.fillRect(side, side, side, side)
    ctx.fillStyle = ctx.createPattern(tile, 'repeat')!
    ctx.fillRect(0, 0, canvas.width, canvas.height)
    ctx.restore()
  }
  draw(ctx, design, size)
  if (
    design.bleedFill !== 'none'
    && spec.bleed_mm > 0
    && !spec.transparent_background
    && !specAllowsAlphaDieCut(spec)
    && (kind === 'print' || kind === 'preview' || kind === 'proof')
  ) {
    const scaleX = canvas.width / outW
    const scaleY = canvas.height / outH
    const bleedPxX = mmToPx(spec.bleed_mm, spec.dpi) * scaleX
    const bleedPxY = mmToPx(spec.bleed_mm, spec.dpi) * scaleY
    if (bleedPxX > 0 || bleedPxY > 0) {
      const img = ctx.getImageData(0, 0, canvas.width, canvas.height)
      applyBleedExtensionRgba(img.data, canvas.width, canvas.height, bleedPxX, bleedPxY, design.bleedFill)
      ctx.putImageData(img, 0, 0)
    }
  }
  if (kind !== 'preview' && kind !== 'proof')
    return

  if (spec.show_trim_mask) {
    ctx.fillStyle = `rgba(255, 255, 255, ${spec.mask_opacity})`
    ctx.fill(new Path2D(die ? `M0 0H${w}V${h}H0Z ${die}` : maskPath), 'evenodd')
  }
  if (!spec.visible)
    return
  const unit = kind === 'proof' ? spec.dpi / 254 : w * dpr / canvas.width
  function stroke(role: keyof typeof guides, path: string): void {
    const { color, dash } = guides[role]
    ctx.lineWidth = (role === 'bleed' ? 3 : 1.6) * unit
    ctx.strokeStyle = color
    ctx.setLineDash(dash.map(n => n * unit))
    ctx.stroke(new Path2D(path))
  }
  for (const line of lines) {
    if (!design.hidden.includes(line.role))
      stroke(line.role, line.d)
  }
  if (die)
    stroke('contour', die)
}

/** Render a choked spot white-ink mask canvas aligned to the full-bleed print sheet. */
export function renderWhiteInkCanvas(design: Design): HTMLCanvasElement {
  const [w, h] = outputSize(design, 'print')
  const raw = document.createElement('canvas')
  raw.width = w
  raw.height = h
  const ctx = context(raw)
  ctx.imageSmoothingQuality = 'high'
  draw(ctx, design, [w, h])
  const src = ctx.getImageData(0, 0, w, h)
  const chokePx = Math.max(1, Math.min(8, Math.round(mmToPx(0.15, design.spec.dpi))))
  const mask = generateWhiteInkRgba(src.data, w, h, chokePx, 38)
  ctx.putImageData(new ImageData(mask, w, h), 0, 0)
  return raw
}

/** Render only guide lines and die-cut contour onto a transparent sheet canvas (for layered PSD). */
export function renderGuidesOnlyCanvas(design: Design): HTMLCanvasElement {
  const { spec } = design
  const size = printTemplatePixelSize(spec)
  const [w, h] = size
  const canvas = document.createElement('canvas')
  canvas.width = w
  canvas.height = h
  const ctx = context(canvas)
  const { guides: lines } = buildPrintTemplateSvgData(spec, size)
  const die = contour(design, size)
  const unit = spec.dpi / 254
  for (const line of lines) {
    const { color, dash } = guides[line.role]
    ctx.lineWidth = (line.role === 'bleed' ? 3 : 1.8) * unit
    ctx.strokeStyle = color
    ctx.setLineDash(dash.map(n => n * unit))
    ctx.stroke(new Path2D(line.d))
  }
  if (die) {
    const { color, dash } = guides.contour
    ctx.lineWidth = 2 * unit
    ctx.strokeStyle = color
    ctx.setLineDash(dash.map(n => n * unit))
    ctx.stroke(new Path2D(die))
  }
  return canvas
}
