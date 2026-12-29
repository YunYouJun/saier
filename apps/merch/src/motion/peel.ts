import type { Context } from '../showcase/drawing'
import type { Product } from '../showcase/product'
import type { Styling } from '../showcase/settings'
import type { Paper } from './paper'
import { isDieCutSticker } from '@saier/print'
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
  // A production die already contains its millimetre white margin.
  const vinyl = isDieCutSticker(product.spec) && product.hasProductionContour
  line(g, edge, vinyl ? 1.5 : 12, `${paper.color.ink}36`, 0.35, 0.72)
  line(g, edge, vinyl ? 1.5 : 11.5, '#fffefa')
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

// Keep the shadow close to the thin vinyl, including the handoff to the detached sticker.
export function castSticker(g: Context, lift: number): void {
  cast(g, 1.5 + 4 * lift, 0.6 + 1.4 * lift, 1 + 3 * lift, '#391c4538')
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

/**
 * Wrap arc length around a moving cylinder, then continue along the tangent of the lifted edge.
 *
 * The flap is forward-mapped at every source column centre, and each destination column inverts
 * that piecewise-linear map to a fractional source coordinate. Sampling is bilinear in both axes
 * on premultiplied colour, so the curl has smooth, anti-aliased edges and no column seams.
 */
export function createPeel(paper: Paper, skin: HTMLCanvasElement, style: Styling): (g: Context, t: number, angle: number) => void {
  const density = Math.min(paper.density, 2.65)
  const rotated = paper.layer(360, 360, density)
  const curl = paper.layer(360, 360, density)
  const crease = paper.layer(360, 360, density)
  const { color: c } = paper
  const n = rotated.canvas.width
  const unit = n / 360
  const output = curl.createImageData(n, n)
  const dst = output.data
  // Forward-mapped nodes along the flap: source coordinate, destination x/y, lift and wrap angle.
  const U = new Float64Array(n + 4)
  const X = new Float64Array(n + 4)
  const Y = new Float64Array(n + 4)
  const Z = new Float64Array(n + 4)
  const A = new Float64Array(n + 4)
  const gloss = style.gloss / 100 + 0.24
  let texture: ReturnType<typeof scan>

  return (g, t, angle) => {
    if (texture?.angle !== angle)
      texture = scan(rotated, skin, angle)
    const { start, end, low, high, pixels } = texture
    const lift = smooth(t, 0.48, 0.84)
    const height = smooth(t, 0.02, 0.55)
    const r = (16 + 6 * Math.sin(t * Math.PI) + 38 * lift) * unit
    const peak = smooth(t, 0, 0.105) * 2.69 * (1 - lift)
    const fold = end + 1 - (end - start + 2) * clamp(t / 0.84)
    const tilt = 0.14 * Math.sin(angle) + 0.055 * Math.cos(angle)
    const shear = -0.14 * Math.cos(angle) + 0.055 * Math.sin(angle)
    // The crease darkens the flap only within a few pixels of the release line.
    const creaseDepth = 0.1 + 0.16 * height
    const creaseReach = (1.5 + 3 * height) * unit
    let count = 0
    const node = (u: number): void => {
      const d = Math.max(0, u - fold)
      const a = Math.min(peak, d / r)
      const s = Math.sin(a)
      const co = Math.cos(a)
      const tail = d - a * r
      const z = r * (1 - co) + tail * s
      U[count] = u
      X[count] = fold + r * s + tail * co - z * tilt
      Y[count] = z * shear
      Z[count] = z
      A[count] = a
      count++
    }
    node(fold)
    for (let x = Math.max(start, Math.floor(fold)); x <= end + 1; x++) {
      if (x + 0.5 > fold + 1e-3)
        node(x + 0.5)
    }
    dst.fill(0)
    for (let k = 0; k + 1 < count; k++) {
      const x0 = X[k]
      const x1 = X[k + 1]
      if (Math.abs(x1 - x0) < 1e-6)
        continue
      const back = x1 < x0
      const first = Math.max(0, Math.ceil(Math.min(x0, x1) - 0.5))
      const last = Math.min(n - 1, Math.ceil(Math.max(x0, x1) - 0.5) - 1)
      for (let col = first; col <= last; col++) {
        const w = (col + 0.5 - x0) / (x1 - x0)
        const u = U[k] + (U[k + 1] - U[k]) * w
        const dy = Y[k] + (Y[k + 1] - Y[k]) * w
        const z = Z[k] + (Z[k + 1] - Z[k]) * w
        const a = A[k] + (A[k + 1] - A[k]) * w
        const s = Math.sin(a)
        const shine = 0.25 * Math.exp(-((a - 0.54) ** 2) / 0.055) + 0.17 * Math.exp(-((a - 2.08) ** 2) / 0.05)
        const light = 1 - 0.28 * s + shine * gloss
        // Front: printed vinyl, with a tight contact shadow where it leaves the liner.
        // Back: warm matte vinyl, a faint mirrored print, and AO inside the curl pocket.
        const tone = back
          ? (0.95 + 0.55 * shine * gloss - 0.05 * s) * (1 - 0.17 * Math.exp(-((a - 1.72) ** 2) / 0.09)) * (1 - 0.1 * Math.exp(-z / (0.7 * r + unit)))
          : light * (1 - creaseDepth * Math.exp(-(u - fold) / creaseReach))
        const ink = back ? 0.13 : 1
        const fx = u - 0.5
        const sx = Math.floor(fx)
        const wx = fx - sx
        const ax = Math.max(0, sx)
        const bx = Math.min(n - 1, sx + 1)
        const top = Math.min(low[ax], low[bx])
        const bottom = Math.max(high[ax], high[bx])
        if (top > bottom || sx > n - 1 || sx < -1)
          continue
        const okA = sx >= 0
        const okB = sx + 1 <= n - 1
        const rowFirst = Math.max(0, Math.ceil(top - 1 + dy))
        const rowLast = Math.min(n - 1, Math.floor(bottom + 1 + dy))
        for (let j = rowFirst; j <= rowLast; j++) {
          const fy = j - dy
          const sy = Math.floor(fy)
          const wy = fy - sy
          let alpha = 0
          let red = 0
          let green = 0
          let blue = 0
          for (let tap = 0; tap < 4; tap++) {
            const tx = tap & 1
            const ty = tap >> 1
            const row = sy + ty
            if (row < 0 || row >= n || !(tx ? okB : okA))
              continue
            const weight = (tx ? wx : 1 - wx) * (ty ? wy : 1 - wy)
            const i = (row * n + sx + tx) * 4
            const p = pixels[i + 3] * weight
            if (!p)
              continue
            alpha += p
            red += pixels[i] * p
            green += pixels[i + 1] * p
            blue += pixels[i + 2] * p
          }
          if (alpha < 0.5)
            continue
          red /= alpha
          green /= alpha
          blue /= alpha
          const sa = alpha / 255
          const R = (red * ink + (1 - ink) * 255) * tone
          const G = (green * ink + (1 - ink) * 245) * tone
          const B = (blue * ink + (1 - ink) * 231) * tone
          const dest = (j * n + col) * 4
          const da = dst[dest + 3] / 255
          if (sa >= 0.998 || da === 0) {
            dst[dest] = R
            dst[dest + 1] = G
            dst[dest + 2] = B
            dst[dest + 3] = alpha
          }
          else {
            // Later columns lie on top of the curl: composite "over" the earlier ones.
            const under = da * (1 - sa)
            const oa = sa + under
            dst[dest] = (R * sa + dst[dest] * under) / oa
            dst[dest + 1] = (G * sa + dst[dest + 1] * under) / oa
            dst[dest + 2] = (B * sa + dst[dest + 2] * under) / oa
            dst[dest + 3] = oa * 255
          }
        }
      }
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
    // Separation crease: a tight contact shadow that deepens and softens as the curl lifts,
    // plus a pearlescent sheen on the freshly exposed silicone, both masked to the die line.
    const f = fold / unit
    const column = clamp(Math.round(fold), 0, n - 1)
    const lowY = Math.min(low[column], high[column]) / unit
    const highY = Math.max(low[column], high[column]) / unit
    crease.save()
    crease.clearRect(0, 0, 360, 360)
    const behind = 1.2 + 3 * height
    const ahead = 1.5 + 2 * height
    const depth = 0.14 + 0.14 * height
    crease.fillStyle = linear(crease, f - behind, 0, f + ahead, 0, [
      [0, `${c.ink}00`],
      [clamp((behind - 0.5) / (behind + ahead)), hex(c.ink, depth)],
      [clamp((behind + 0.8) / (behind + ahead)), hex(c.ink, depth * 0.8)],
      [1, `${c.ink}00`],
    ])
    crease.fillRect(f - behind, 0, behind + ahead, 360)
    const sheen = smooth(t, 0.01, 0.08) * (1 - 0.5 * lift)
    if (sheen > 0 && highY > lowY) {
      crease.globalAlpha = sheen
      crease.fillStyle = linear(crease, 0, lowY, 0, highY, ['#ffd6ec00', '#ffd6ec9a', '#c9f4ff9a', '#e8dcff8c', '#fffbeecc', '#ffd6ec00'])
      crease.fillRect(f + 0.6, lowY, 2.4 + 4 * height, highY - lowY)
      crease.globalAlpha = 1
    }
    crease.globalCompositeOperation = 'destination-in'
    crease.drawImage(rotated.canvas, 0, 0, 360, 360)
    crease.restore()
    g.save()
    g.rotate(angle)
    g.drawImage(crease.canvas, -180, -180, 360, 360)
    if (style.shadow) {
      castSticker(g, height)
      g.drawImage(curl.canvas, -180, -180, 360, 360)
    }
    // Vinyl thickness: a crisp ~1.5 px cut edge, offset away from the studio light.
    cast(g, 0, 0.7, 1.25, '#cdbfb2e0')
    g.drawImage(curl.canvas, -180, -180, 360, 360)
    g.restore()
  }
}

function hex(color: string, alpha: number): string {
  return `${color}${Math.round(clamp(alpha) * 255).toString(16).padStart(2, '0')}`
}
