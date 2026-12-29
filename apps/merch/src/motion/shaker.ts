import type { Context } from '../showcase/drawing'
import type { Product } from '../showcase/product'
import type { Styling } from '../showcase/settings'
import type { Pose } from './model'
import type { Paper } from './paper'
import { chrome, fill, line, linear, oval, rectangle } from '../showcase/drawing'
import { drawProduct } from '../showcase/product'
import { clamp, springMount } from './model'
import { cast, label } from './paper'
import { standee3D } from './standee3d'

function hex(color: string, alpha: number): string {
  return `${color}${Math.round(clamp(alpha) * 255).toString(16).padStart(2, '0')}`
}

/** Luminous gallery wall and floor, tinted by the poster palette. */
export function gallery(paper: Paper): HTMLCanvasElement {
  const { width: w, height: h, color: c, poster } = paper
  const g = paper.layer(w, h)
  const horizon = h * 0.64
  // Opaque base: every frame paints the backdrop over the previous one without clearing.
  fill(g, rectangle(0, 0, w, h), c.wash)
  fill(g, rectangle(0, 0, w, horizon), linear(g, 0, 0, 0, horizon, ['#fffefc', c.wash, hex(c.tint, 0.92)]))
  fill(g, rectangle(0, horizon, w, h - horizon), linear(g, 0, horizon, 0, h, [c.tint, c.wash, hex(c.tint, 0.95)]))
  // Window light falls across the wall and spills onto the floor.
  g.save()
  g.translate(-2000, 0)
  cast(g, 22, 2000, 0, '#ffffffb8')
  const pane = new Path2D()
  for (const [x, width] of [[0.56, 0.15], [0.74, 0.15]]) {
    pane.moveTo(w * x, h * 0.1)
    pane.lineTo(w * (x + width), h * 0.06)
    pane.lineTo(w * (x + width - 0.06), horizon - 8)
    pane.lineTo(w * (x - 0.06), horizon - 4)
    pane.closePath()
  }
  pane.moveTo(w * 0.48, horizon + 6)
  pane.lineTo(w * 0.84, horizon + 4)
  pane.lineTo(w * 1.06, h * 0.9)
  pane.lineTo(w * 0.62, h * 0.94)
  pane.closePath()
  fill(g, pane, '#fff')
  g.restore()
  // The skirting meets the floor in a soft, warm contact line.
  fill(g, rectangle(0, horizon - 1, w, 1.2), '#ffffffd0')
  fill(g, rectangle(0, horizon, w, 14), linear(g, 0, horizon, 0, horizon + 14, [hex(c.ink, 0.1), hex(c.ink, 0)]))
  fill(g, rectangle(0, 0, w, h), paper.grain)
  const vignette = g.createRadialGradient(w / 2, h * 0.45, h * 0.25, w / 2, h * 0.45, h * 0.8)
  vignette.addColorStop(0, '#fff0')
  vignette.addColorStop(1, hex(c.ink, 0.1))
  fill(g, rectangle(0, 0, w, h), vignette)
  const title = poster.title.trim()
  const author = poster.author.trim()
  if (title || author) {
    const y = h - Math.min(46, h * 0.09)
    fill(g, rectangle(w / 2 - 14, y - (author && title ? 20 : 13), 28, 1), hex(c.accent, 0.55))
    label(g, title || author, w / 2, y - (author && title ? 6 : 0), 13, w - 80, c.ink, 'center', '600 system-ui, sans-serif')
    if (title && author)
      label(g, author, w / 2, y + 11, 9.5, w - 80, c.accent, 'center', '500 system-ui, sans-serif')
  }
  return g.canvas
}

/** Compact metal foot for the non-WebGL preview. */
function plinth(paper: Paper, shade: boolean): HTMLCanvasElement {
  const g = paper.layer(100, 56)
  g.translate(50, 28)
  if (shade) {
    g.save()
    cast(g, 7, 3, 4, hex(paper.color.ink, 0.36))
    fill(g, oval(0, 5, 34, 11), paper.color.ink)
    g.restore()
  }
  const rim = linear(g, -34, 0, 34, 0, chrome)
  for (let i = 7; i >= 2; i--)
    fill(g, oval(0, i, 34, 11), rim)
  fill(g, oval(0, 2, 34, 11), linear(g, -23, -4, 23, 4, ['#9d8873', '#fff', '#887664', '#efe8d9']))
  line(g, oval(0, 0, 21, 7), 2, rim)
  return g.canvas
}

/** Project a helix around a bent centreline. The bottom coil stays seated in the socket. */
function coil(g: Context, bend: number, rise: number): void {
  const wire = new Path2D()
  for (let i = 0; i <= 288; i++) {
    const t = i / 288
    const phase = t * 24 * Math.PI + Math.PI / 2
    const radius = 17.5 * Math.cos(phase)
    const slope = Math.atan2(bend * t * (3 - 1.5 * t), rise)
    const x = bend * t * t * (1.5 - 0.5 * t) + radius * Math.cos(slope)
    const y = -rise * t + radius * Math.sin(slope) - 1.7 * Math.sin(phase)
    wire.lineTo(x, y)
  }
  g.lineCap = g.lineJoin = 'round'
  line(g, wire, 4.3, '#51516c')
  line(g, wire, 3.3, linear(g, -17, 0, 17, bend * 0.5, chrome))
  line(g, wire, 0.95, '#ffffffd9', 0, -1)
}

/** Cache the user's cut contour once, then move the rigid plate with the spring tip. */
export function createShaker(paper: Paper, p: Product, style: Styling, thickness: number): { draw: (g: Context, pose: Pose) => void, dispose?: () => void } {
  const [left, top, right, bottom] = p.bounds
  const mount = springMount(p.outline, bottom, Math.min(172 / (right - left), 190 / (bottom - top)), paper.width)
  const { center, scale, length } = mount
  const w = (right - left) * scale
  const h = (bottom - top) * scale
  const pad = 36
  const plate = paper.layer(w + 2 * pad, h + 2 * pad)
  const matrix = new DOMMatrix().translate(pad, pad).scale(scale).translate(-left, -top)
  drawProduct(plate, p, { ...style, ring: false, shadow: false }, 'card', thickness, matrix)
  // Reach into concave cutouts so a gap between the character's feet cannot detach the plate.
  plate.save()
  plate.resetTransform()
  let gap = 0
  while (gap < h && !plate.isPointInPath(p.path, center, bottom - gap / scale, 'evenodd'))
    gap++
  plate.restore()
  const face = paper.layer(w, h, Math.min(3, paper.density))
  face.drawImage(plate.canvas, -pad, -pad, w + pad * 2, h + pad * 2)
  const spatial = standee3D(paper, p, face.canvas, mount, thickness, gap, style.finish === 'matte' ? 0 : style.gloss / 100, style.shadow)
  if (spatial)
    return spatial
  const base = plinth(paper, style.shadow)
  const floor = Math.min(161, paper.height * 0.29)
  const metal = ['#6c7292', '#e9f6ff', '#fff', '#a7b3c9', '#fff', '#8a91ae']
  function draw(g: Context, pose: Pose): void {
    g.save()
    g.translate(0, floor)
    g.drawImage(base, -50, -28, 100, 56)
    const angle = pose.amount * mount.angle
    const bend = angle ? length * (1 - Math.cos(angle)) / angle : 0
    const rise = angle ? length * Math.sin(angle) / angle : length
    coil(g, bend, rise)
    g.translate(bend, -rise)
    g.rotate(angle)
    fill(g, oval(0, -2, 36, 12), '#ecf9ffb5')
    line(g, oval(0, -2, 36, 12), 1.5, '#ffffffdc')
    g.translate(0, -7)
    if (gap > 8) {
      const support = rectangle(-8, -gap - 5, 16, gap + 5, 3)
      fill(g, support, '#d4ebfa99')
      line(g, support, 1.2, '#ffffffde')
    }
    fill(g, rectangle(-17, -19, 34, 23, 4), linear(g, -17, 0, 17, 0, metal))
    fill(g, oval(0, 3, 17, 3), '#8091ac')
    g.drawImage(plate.canvas, (left - center) * scale - pad, -h - pad, w + pad * 2, h + pad * 2)
    fill(g, rectangle(-20, -8, 40, 11, 3), linear(g, -20, 0, 20, 0, metal))
    line(g, rectangle(-20, -8, 40, 11, 3), 0.7, '#546182ad')
    g.restore()
  }
  return { draw }
}
