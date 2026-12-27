import type { Context } from '../showcase/drawing'
import type { Product } from '../showcase/product'
import type { Styling } from '../showcase/settings'
import type { Paper } from './paper'
import { fill, line, linear, star } from '../showcase/drawing'
import { drawProduct } from '../showcase/product'
import { clamp, smooth } from './model'
import { cast } from './paper'

/** Print a matte white kiss-cut rim outside the same artwork and foil used on the booth. */
export function sticker(paper: Paper, product: Product, style: Styling, thickness: number): HTMLCanvasElement {
  const g = paper.layer(300, 300)
  const [x, y, right, bottom] = product.bounds
  const scale = Math.min(213 / (right - x), 198 / (bottom - y))
  const matrix = new DOMMatrix().translate(150, 150).scale(scale).translate(-(x + right) / 2, -(y + bottom) / 2)
  const edge = new Path2D()
  edge.addPath(product.path, matrix)
  g.lineJoin = 'round'
  line(g, edge, 12, `${paper.color.ink}36`, 0.35, 0.72)
  line(g, edge, 11.5, '#fffefa')
  fill(g, edge, '#fff')
  drawProduct(g, product, { ...style, ring: false, shadow: false }, 'card', Math.min(0.65, thickness * 0.14), matrix)
  return g.canvas
}

export function adhesive(paper: Paper, skin: HTMLCanvasElement): HTMLCanvasElement {
  const g = paper.layer(300, 300)
  const { color: c } = paper
  g.drawImage(skin, 0, 0, 300, 300)
  g.globalCompositeOperation = 'source-in'
  g.fillStyle = linear(g, 29, 34, 238, 254, [`${c.ink}54`, '#f9fbff', c.wash, c.tint])
  g.fillRect(0, 0, 300, 300)
  g.globalCompositeOperation = 'source-atop'
  for (let i = 0; i < 11; i++) {
    for (let j = 0; j < 11; j++)
      fill(g, star(30 + 24 * i + (j % 2) * 12, 36 + 24 * j, 2.7), `${c.ink}29`)
  }
  fill(g, star(150, 150, 18), `${c.edge}9c`)
  fill(g, star(168, 138, 7), `${c.edge}9c`)
  return g.canvas
}

/** Rotate once when the user chooses an edge. Subsequent frames only sample occupied columns. */
function scan(g: Context, skin: HTMLCanvasElement, angle: number) {
  const n = g.canvas.width
  g.clearRect(0, 0, 360, 360)
  g.save()
  g.translate(180, 180)
  g.rotate(-angle)
  g.drawImage(skin, -150, -150, 300, 300)
  g.restore()
  const pixels = g.getImageData(0, 0, n, n).data
  const low = new Int32Array(n).fill(n)
  const high = new Int32Array(n)
  let start = n
  let end = 0
  for (let i = 3; i < pixels.length; i += 4) {
    if (pixels[i] < 3)
      continue
    const x = (i >> 2) % n
    const y = Math.floor((i >> 2) / n)
    low[x] = Math.min(low[x], y)
    high[x] = y
    start = Math.min(start, x)
    end = Math.max(end, x)
  }
  return { angle, pixels, start, end, low, high }
}

/** Wrap arc length around a moving cylinder, then continue along the tangent of the lifted edge. */
export function createPeel(paper: Paper, skin: HTMLCanvasElement, style: Styling): (g: Context, t: number, angle: number) => void {
  const rotated = paper.layer(360, 360, Math.min(paper.density, 2.65))
  const curl = paper.layer(360, 360, Math.min(paper.density, 2.65))
  const n = rotated.canvas.width
  const unit = n / 360
  const output = curl.createImageData(n, n)
  const dst = output.data
  let texture: ReturnType<typeof scan>

  return (g, t, angle) => {
    if (texture?.angle !== angle)
      texture = scan(rotated, skin, angle)
    const { start, end, low, high, pixels } = texture
    const lift = smooth(t, 0.48, 0.84)
    const r = (16 + 6 * Math.sin(t * Math.PI) + 38 * lift) * unit
    const peak = smooth(t, 0, 0.105) * 2.69 * (1 - lift)
    const fold = end + 1 - (end - start + 2) * clamp(t / 0.84)
    const tilt = 0.14 * Math.sin(angle) + 0.055 * Math.cos(angle)
    const shear = -0.14 * Math.cos(angle) + 0.055 * Math.sin(angle)
    dst.fill(0)
    let left = Math.floor(fold)
    for (let x = Math.max(start, left); x <= end; x++) {
      const d = x + 1 - fold
      const a = Math.min(peak, d / r)
      const s = Math.sin(a)
      const c = Math.cos(a)
      const tail = d - a * r
      const z = r * (1 - c) + tail * s
      const right = Math.round(fold + r * s + tail * c - z * tilt)
      const dy = Math.round(z * shear)
      const back = right < left
      const shine = 0.25 * Math.exp(-((a - 0.54) ** 2) / 0.055) + 0.17 * Math.exp(-((a - 2.08) ** 2) / 0.05)
      const light = 1 - 0.28 * s + shine * (style.gloss / 100 + 0.24)
      const pigment = back ? 0.2 * light : light
      const white = back ? 0.8 * light : 0
      const first = Math.max(low[x], -dy)
      const last = Math.min(high[x], n - 1 - dy)
      for (let col = Math.max(0, Math.min(left, right)); col < Math.min(n, Math.max(left, right)); col++) {
        let src = (first * n + x) * 4
        let dest = ((first + dy) * n + col) * 4
        for (let j = first; j <= last; j++, dest += n * 4, src += n * 4) {
          if (!pixels[src + 3])
            continue
          dst[dest] = pixels[src] * pigment + white * 254
          dst[dest + 1] = pixels[src + 1] * pigment + white * 247
          dst[dest + 2] = pixels[src + 2] * pigment + white * 240
          dst[dest + 3] = pixels[src + 3]
        }
      }
      left = right
    }
    curl.putImageData(output, 0, 0)
    g.save()
    g.rotate(angle)
    g.beginPath()
    g.rect(-180, -180, Math.max(0, fold / unit + 0.45), 360)
    g.clip()
    g.rotate(-angle)
    g.drawImage(skin, -150, -150, 300, 300)
    g.restore()
    g.save()
    const height = smooth(t, 0.02, 0.55)
    if (style.shadow)
      cast(g, 2 + 14 * height, 1 + 6 * height, 2 + 13 * height, '#391c4580')
    g.rotate(angle)
    g.drawImage(curl.canvas, -180, -180, 360, 360)
    g.restore()
  }
}
