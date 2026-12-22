/** Quick one-click visible text watermark renderer for the Web editor plugin. */

export type QuickWatermarkLayout
  = | 'bottom-right'
    | 'bottom-left'
    | 'top-right'
    | 'top-left'
    | 'center'
    | 'diagonal-tile'

export interface QuickWatermarkOptions {
  text: string
  layout: QuickWatermarkLayout
  fontSize: number
  opacity: number
  color: string
  outline: boolean
  angleDeg: number
}

function parseHexLuma(hex: string): number {
  const m = /^#([0-9a-f]{6})$/i.exec(hex.trim())
  if (!m)
    return 1
  const n = Number.parseInt(m[1]!, 16)
  const r = ((n >> 16) & 255) / 255
  const g = ((n >> 8) & 255) / 255
  const b = (n & 255) / 255
  return 0.299 * r + 0.587 * g + 0.114 * b
}

export const MAX_QUICK_WATERMARK_EDGE = 16_384
export const MAX_QUICK_WATERMARK_PIXELS = 64_000_000

/** Renders a transparent canvas containing the requested visible text watermark. */
export function renderQuickTextWatermarkCanvas(
  width: number,
  height: number,
  options: QuickWatermarkOptions,
): HTMLCanvasElement {
  const text = options.text.trim()
  if (!text)
    throw new Error('水印文字不能为空')
  if (!Number.isFinite(width) || !Number.isFinite(height) || width <= 0 || height <= 0)
    throw new Error('画布尺寸无效')
  const cw = Math.round(width)
  const ch = Math.round(height)
  if (cw > MAX_QUICK_WATERMARK_EDGE || ch > MAX_QUICK_WATERMARK_EDGE || cw * ch > MAX_QUICK_WATERMARK_PIXELS)
    throw new Error(`画布尺寸 (${cw}×${ch}) 超过水印安全上限`)

  const canvas = document.createElement('canvas')
  canvas.width = cw
  canvas.height = ch
  const ctx = canvas.getContext('2d')!
  const fontSize = Math.min(180, Math.max(12, Math.round(options.fontSize || 36)))
  const opacity = Math.min(1, Math.max(0.05, Number.isFinite(options.opacity) ? options.opacity : 0.45))
  const color = /^#[0-9a-f]{6}$/i.test(options.color.trim()) ? options.color.trim() : '#ffffff'
  const outlineWidth = options.outline ? Math.min(8, Math.max(1.5, fontSize * 0.14)) : 0
  const outlineColor = parseHexLuma(color) > 0.55 ? 'rgba(15, 20, 28, 0.72)' : 'rgba(255, 255, 255, 0.80)'

  ctx.save()
  ctx.globalAlpha = opacity
  ctx.font = `600 ${fontSize}px system-ui, -apple-system, "PingFang SC", "Microsoft YaHei", sans-serif`
  ctx.textBaseline = 'middle'
  ctx.lineJoin = 'round'
  ctx.fillStyle = color
  ctx.strokeStyle = outlineColor
  ctx.lineWidth = outlineWidth

  const drawText = (x: number, y: number): void => {
    if (options.outline)
      ctx.strokeText(text, x, y)
    ctx.fillText(text, x, y)
  }

  const metrics = ctx.measureText(text)
  const textW = Math.max(1, metrics.width)
  const textH = fontSize * 1.2
  const margin = Math.max(16, Math.min(canvas.width, canvas.height) * 0.04)

  if (options.layout === 'diagonal-tile') {
    const angleDeg = Math.min(60, Math.max(-60, Number.isFinite(options.angleDeg) ? options.angleDeg : -25))
    const rad = (angleDeg * Math.PI) / 180
    const stepX = Math.max(96, Math.round(Math.max(textW * 1.55, fontSize * 4.5)))
    const stepY = Math.max(80, Math.round(Math.max(fontSize * 3.4, textH * 2.2)))
    ctx.textAlign = 'center'
    // Anchor the grid at the canvas center so even large fonts on small canvases remain visible.
    const centerX = canvas.width / 2
    const centerY = canvas.height / 2
    const rows = Math.ceil((canvas.height + stepY) / stepY)
    const cols = Math.ceil((canvas.width + stepX) / stepX)
    for (let r = -rows; r <= rows; r++) {
      const y = centerY + r * stepY
      const stagger = Math.abs(r) % 2 === 0 ? 0 : stepX / 2
      for (let c = -cols; c <= cols; c++) {
        const x = centerX + c * stepX + stagger
        if (x < -textW - stepX || x > canvas.width + textW + stepX || y < -textH - stepY || y > canvas.height + textH + stepY)
          continue
        ctx.save()
        ctx.translate(x, y)
        ctx.rotate(rad)
        drawText(0, 0)
        ctx.restore()
      }
    }
  }
  else {
    let x = canvas.width / 2
    let y = canvas.height / 2
    if (options.layout === 'bottom-right') {
      ctx.textAlign = 'right'
      x = canvas.width - margin - outlineWidth
      y = canvas.height - margin - textH / 2
    }
    else if (options.layout === 'bottom-left') {
      ctx.textAlign = 'left'
      x = margin + outlineWidth
      y = canvas.height - margin - textH / 2
    }
    else if (options.layout === 'top-right') {
      ctx.textAlign = 'right'
      x = canvas.width - margin - outlineWidth
      y = margin + textH / 2
    }
    else if (options.layout === 'top-left') {
      ctx.textAlign = 'left'
      x = margin + outlineWidth
      y = margin + textH / 2
    }
    else {
      ctx.textAlign = 'center'
    }
    drawText(x, y)
  }

  ctx.restore()
  return canvas
}
