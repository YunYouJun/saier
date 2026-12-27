import type { Context } from './drawing'
import type { Product } from './product'
import type { Poster, Styling } from './settings'
import { createPrintPngTextChunk } from '@saier/print'
import { drawBag, sewLoop } from './bag'
import { drawCard } from './card'
import { drawProduct, placement } from './product'
import { sizes } from './settings'

/** A live view can switch to transparent acrylic. A finished PNG has an opaque backdrop. */
export function showcaseContext(canvas: HTMLCanvasElement, alpha = true): Context {
  const g = canvas.getContext('2d', { alpha })
  if (!g)
    throw new Error('当前设备画布空间不足，请关闭其他预览后重试。')
  g.imageSmoothingQuality = 'high'
  return g
}

/** Paint a real object against the live, theme-dependent work surface. */
export function drawSample(g: Context, product: Product, style: Styling, depth: number, dark: boolean, zoom: number): void {
  const { width, height } = g.canvas
  const light = dark ? 'night' : 'day'
  const rotation = product.hole ? 7 : product.spec.standee_slot_mm ? 0 : -5
  const k = zoom / 100
  const frame = { x: width / 2, y: height * 0.48, width: width * k * 0.87, height: height * k * 0.92, rotation }
  drawProduct(g, product, style, light, depth, placement(product, style, light, frame))
}

/** The canvas is the whole poster, without guides, toolbars, filename, screen zoom or UI theme. */
export function drawPoster(g: Context, product: Product, style: Styling, depth: number, poster: Poster): void {
  const { canvas } = g
  const h = poster.shape === 'portrait' ? 1600 : 1200
  g.save()
  g.scale(canvas.width / 1200, canvas.height / h)
  const bag = poster.scene === 'bag'
  if (bag)
    drawBag(g, h, poster)
  const frame = bag
    ? { x: 575, y: h * 0.558, width: product.hole ? 615 : 551, height: h * (poster.shape === 'square' ? 0.425 : 0.454), rotation: product.hole ? 9 : -7 }
    : drawCard(g, h, poster)
  const matrix = placement(product, style, poster.scene, frame)
  drawProduct(g, product, style, poster.scene, depth, matrix)
  if (bag && product.hole) {
    const [x, y] = product.hole
    sewLoop(g, h, poster, matrix.transformPoint({ x: x - 3.6, y: y - 20.9 }))
  }
  // WebKit can round opaque pixels to 254 when blending rotated fabric and glass.
  // Composite behind the full poster, leaving transparent product and print layers intact.
  g.globalCompositeOperation = 'destination-over'
  g.fillStyle = '#fff'
  g.fillRect(0, 0, 1200, h)
  g.restore()
}

/** Redraw at a fixed sharing resolution regardless of viewport size, including on mobile. */
export async function posterPng(product: Product, style: Styling, depth: number, poster: Poster): Promise<Blob> {
  const canvas = document.createElement('canvas')
  try {
    // Snapshot provenance before encoding. A new image may be imported during toBlob.
    const demo = poster.demo
    const [width, height] = sizes[poster.shape]
    canvas.width = width
    canvas.height = height
    drawPoster(showcaseContext(canvas, false), product, style, depth, poster)
    const png = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/png'))
    if (!png)
      throw new Error('展示图生成失败，请稍后重试。')
    if (!demo)
      return png
    // Canvas PNGs start with the 8-byte signature and the 25-byte IHDR chunk.
    // Keep the illustration credit separate from the optional visible booth signature.
    return new Blob([
      png.slice(0, 33),
      createPrintPngTextChunk('Description', 'Xiao Yun illustration by Ai_Floverse, commissioned by YunYouJun. Adapted for a merchandise preview.'),
      createPrintPngTextChunk('Source', 'https://github.com/YunYouJun/yun'),
      createPrintPngTextChunk('Copyright', 'CC BY-NC-SA 4.0 https://creativecommons.org/licenses/by-nc-sa/4.0/'),
      png.slice(33),
    ], { type: 'image/png' })
  }
  finally {
    canvas.width = canvas.height = 1
  }
}
