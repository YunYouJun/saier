import type { Context } from '../showcase/drawing'
import type { Product } from '../showcase/product'
import type { Styling } from '../showcase/settings'
import type { Pose } from './model'
import type { Paper } from './paper'
import { canvasWeave } from '../showcase/bag'
import { chrome, conic, fill, line, linear, oval, rad, rectangle, ring, shadow, star } from '../showcase/drawing'
import { drawProduct } from '../showcase/product'
import { clamp, starDrop } from './model'
import { cast, gold, label } from './paper'

/** Thread the split ring through a folded, stitched canvas strap. */
export function hanger(g: Context, paper: Paper, shade: boolean): void {
  const { poster, color: c } = paper
  const y = -178
  const top = -paper.height / 2 - 8
  const band = rectangle(-19, top, 38, -193 - top, 7)
  const wire = oval(0, y, 30)
  wire.addPath(oval(0, y, 23))
  if (shade) {
    shadow(g, wire, '#41263a61', 6, 4, 6, c.ink)
    shadow(g, band, '#41263a69', 6, 3, 5, c.accent)
  }
  ring(g, 0, y, 28.6, 28.6, 0.28, 4.9)
  ring(g, 0, y, 24.6, 24.6, -0.25, 3.9, -1, 4.95)
  fill(g, band, linear(g, -19, 0, 19, 0, [c.ink, c.edge, c.tint, c.edge, c.accent]))
  const weave = canvasWeave(g)
  weave.setTransform(new DOMMatrix().scale(0.29))
  fill(g, band, weave)
  fill(g, band, linear(g, 0, -205, 0, -192, ['#fff0', '#fff6', `${c.ink}ac`]))
  g.save()
  g.setLineDash([2.8, 2])
  line(g, rectangle(-15, top, 30, -198 - top, 4), 0.86, '#fff6dd')
  g.restore()
  fill(g, oval(0, -217, 6.4), conic(g, 0.27, 0, -217, chrome))
  fill(g, oval(0, -217, 5.1), linear(g, -6, -221, 4, -209, chrome.slice(0, 5)))
  const title = poster.title.trim()
  const author = poster.author.trim()
  if (!title && !author)
    return
  const both = !!title && !!author
  const width = clamp(Math.max(title.length * 18, author.length * 12) + 76, 194, 309)
  g.save()
  g.translate(0, Math.min(213, paper.height / 2 - 53))
  const ticket = rectangle(-width / 2, -29, width, 58, 10)
  if (shade)
    shadow(g, ticket, `${c.ink}38`, 6, 2, 4, '#fffefa')
  else
    fill(g, ticket, '#fffefa')
  fill(g, ticket, paper.grain)
  g.setLineDash([3, 2])
  line(g, rectangle(5 - width / 2, -24, width - 10, 48, 7), 0.9, c.edge)
  g.setLineDash([])
  for (const x of [-width / 2 + 22, width / 2 - 22])
    fill(g, star(x, 0, 8), linear(g, x - 7, -6, x + 6, 5, gold))
  label(g, title || author, 0, both ? -7 : 1, 16.5, width - 72, c.ink, 'center')
  if (both)
    label(g, author, 0, 11, 10.8, width - 55, c.accent, 'center', '500 system-ui, sans-serif')
  g.restore()
}

/** Place a display-only eyelet at the first intersection of the vertical centre line and the real die. */
export function attachment(g: Context, p: Product): [number, number] {
  if (p.hole)
    return p.hole
  const [left, top, right, bottom] = p.bounds
  const x = (left + right) / 2
  let y = top
  g.save()
  g.resetTransform()
  while (y < bottom && !g.isPointInPath(p.path, x, y, 'evenodd'))
    y += 0.12
  g.restore()
  return [x, y < bottom ? y : top]
}

function pendant(g: Context, pose: Pose, shade: boolean): void {
  const { x, touching } = starDrop(pose)
  g.save()
  g.translate(24, -165)
  g.rotate(-Math.asin((x - 24) / 37))
  ring(g, 0, 2, 4.1, 5.4, 0.18, 2.3)
  line(g, new Path2D('M0 7V25'), 1.3, '#55617c')
  for (let y = 9; y <= 25; y += 5)
    fill(g, oval(0, y, 2.65), linear(g, -2.5, y - 1, 3, y + 1, chrome.slice(0, 7)))
  g.translate(0, 37)
  g.rotate(pose.velocity * 0.12)
  const gem = star(0, 0, 12)
  if (shade)
    shadow(g, gem, '#55374873', 2.3, 1.6, 3, '#a17544')
  fill(g, gem, linear(g, -9, -8, 10, 11, gold))
  line(g, gem, 1.7, conic(g, 0.47, 0, 0, gold))
  line(g, star(0, 0, 8), 1.24, '#fffbd3')
  const shine = touching ? Math.min(6, Math.abs(pose.velocity)) : 0
  fill(g, star(-5, -1, 2.2 + shine), '#fff')
  g.restore()
}

export function swingCharm(g: Context, p: Product, style: Styling, thickness: number, pin: [number, number], pose: Pose, desk: HTMLCanvasElement): void {
  const { amount, velocity: v } = pose
  const [l, top, r, b] = p.bounds
  pendant(g, pose, style.shadow)
  // The lower links and pendant lag behind the top of the chain at speed.
  g.save()
  g.translate(0, -151)
  for (let i = 0; i < 5; i++) {
    const a = -amount * 0.42 + (i - 2) * v * 0.014
    const radius = (i % 2 ? 3.2 : 6.3) + Math.sin(i * 2.3 + v * 0.3) * 1.22
    g.rotate(a)
    if (style.shadow) {
      g.save()
      cast(g, 3, 2, 4, '#282a5166')
      line(g, oval(0, 7, radius, 9.45), 3.4, '#536180')
      g.restore()
    }
    ring(g, 0, 7, radius, 9.45, 0, 3.4)
    g.translate(0, 14)
    g.rotate(-a)
  }
  const angle = -amount * 0.29 + v * 0.014
  g.rotate(angle)
  ring(g, 0, 5, 7.4, 8.8, 0.39, 3.8, Math.PI * 0.55, Math.PI * 1.56)
  g.translate(0, 12)
  const yaw = clamp(style.yaw + v * 5.8 + amount * 15, -65, 65)
  const maxX = Math.max(r - pin[0], pin[0] - l)
  const k = Math.min(116 / maxX, 203 / (b - top), 151 / (maxX + (b - pin[1]) * 0.31))
  const tilt = Math.cos(rad(yaw) * 0.83)
  const matrix = new DOMMatrix().scale(k * tilt, k).translate(-pin[0], -pin[1])
  // The transparent border shifts and magnifies the fabric behind it as the slab turns.
  if (p.spec.transparent_background && style.finish !== 'matte') {
    const origin = g.getTransform()
    const depth = Math.min(5, thickness * p.unit) * k
    const lens = 1 + depth * 0.003
    const offset = depth * Math.sin(rad(yaw)) * Math.hypot(origin.a, origin.b)
    g.save()
    g.transform(matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f)
    g.clip(p.path, 'evenodd')
    g.resetTransform()
    g.drawImage(desk, origin.e * (1 - lens) + offset, origin.f * (1 - lens), g.canvas.width * lens, g.canvas.height * lens)
    g.restore()
  }
  if (!p.hole) {
    const tab = rectangle(-9, -6, 18, 17, 5.5)
    fill(g, tab, linear(g, -9, -6, 9, 8, chrome))
    line(g, tab, 0.85, '#587594')
  }
  drawProduct(g, p, { ...style, yaw, ring: false }, 'card', thickness, matrix)
  if (!p.hole) {
    const clip = rectangle(-9, -6, 18, 12, 4)
    fill(g, clip, linear(g, -8, -6, 8, 6, chrome))
    line(g, clip, 0.6, '#324c6c86')
    fill(g, oval(0, 0, 3.7), '#4d6072')
  }
  ring(g, 0, -7, 7.4, 8.8, 0.39, 3.8, -Math.PI * 0.49, Math.PI * 0.55)
  // A quick glint on polished hardware marks the reversal of the moving clasp.
  const flash = Math.min(1, Math.abs(amount) * 2) * Math.exp(-0.42 * v * v)
  fill(g, star(8, -6, 10 * flash + 0.2), '#fff')
  g.restore()
}
