import type { PrintTemplateSpec } from '@saier/print'
import type { Design } from '../workshop'
import type { Context } from './drawing'
import type { Lighting, Styling } from './settings'
import { buildPrintTemplateGeometry, isDieCutSticker, printTemplatePixelSize, printTemplateTotalHeightMm, printTemplateTotalWidthMm } from '@saier/print'
import { renderSheet, sheetContour } from '../render'
import { chrome, conic, fill, foilPaint, line, linear, oval, rad, ring, shadow, star, stops } from './drawing'

type Point = [number, number]

export interface Product {
  face: HTMLCanvasElement
  mask?: HTMLCanvasElement
  spec: PrintTemplateSpec
  path: Path2D
  outline: Point[]
  hasProductionContour: boolean
  w: number
  h: number
  unit: number
  bounds: [number, number, number, number]
  hole?: Point
}

export interface Frame {
  x: number
  y: number
  width: number
  height: number
  rotation: number
}

const glass = [
  '#d2edf9',
  '#f8feff',
  '#a1bdd6',
  '#6389aa',
  '#eaffff',
  '#f9f5ff',
  '#c8cde8',
  '#7495b0',
  '#8ebae8',
  '#f7fdff',
  '#dde8f6',
  '#78a0c4',
  '#c1f6fc',
  '#ffffff',
  '#9db0cd',
  '#9492b3',
  '#fcfbff',
  '#c4dfec',
  '#fff',
  '#78b0dc',
  '#d2edf9',
]
const holo = ['#d5bdff', '#fff1fa', '#72d5ff', '#b0e5ff', '#caffdb', '#fff3cb', '#ffc7e7', '#d5bdff']

function outline(path: Path2D, points: Point[], smooth: boolean): void {
  const [u, v] = points.at(-1)!
  const [a, b] = points[0]!
  path.moveTo(smooth ? (u + a) / 2 : u, smooth ? (v + b) / 2 : v)
  points.forEach(([x, y], i) => {
    if (smooth) {
      const [nextX, nextY] = points[(i + 1) % points.length]!
      path.quadraticCurveTo(x, y, (x + nextX) / 2, (y + nextY) / 2)
    }
    else {
      path.lineTo(x, y)
    }
  })
  path.closePath()
}

/** Cache a bounded, guide-free face and the actual cut loop. The longest trimmed side is 60 drawing units. */
export function prepareProduct(design: Design, layer?: HTMLImageElement | null, maxSide = 2048): Product {
  const { spec } = design
  const width = printTemplateTotalWidthMm(spec)
  const height = printTemplateTotalHeightMm(spec)
  const unit = 60 / (Math.max(width, height) - spec.bleed_mm * 2)
  const w = width * unit
  const h = height * unit
  const scale = maxSide / Math.max(w, h)
  const face = document.createElement('canvas')
  renderSheet(face, design, 'print', [w * scale, h * scale])

  let mask: HTMLCanvasElement | undefined
  if (layer && design.artwork) {
    mask = document.createElement('canvas')
    // The extra layer follows the same source-to-sheet transform, including crop and rotation.
    renderSheet(mask, {
      ...design,
      artwork: { ...design.artwork, image: layer },
      spec: { ...spec, transparent_background: true },
    }, 'print', [face.width, face.height])
  }

  const pixels = printTemplatePixelSize(spec)
  const geometry = buildPrintTemplateGeometry(spec, pixels)
  const toLocal = ([x, y]: Point): Point => [x * w / pixels[0], y * h / pixels[1]]
  const die = sheetContour(design)
  const points = die?.pointsNorm.map<Point>(([x, y]) => [x * w, y * h]) ?? geometry.trim_mask_loop_doc.map(toLocal)
  const path = new Path2D()
  outline(path, points, !!die && !isDieCutSticker(spec))
  const punch = geometry.guides.find(guide => guide.role === 'punch')
  if (punch)
    outline(path, punch.points_doc.map(toLocal), false)
  const xs = points.map(p => p[0])
  const ys = points.map(p => p[1])
  return {
    face,
    mask,
    spec,
    w,
    h,
    path,
    outline: points,
    hasProductionContour: !!die,
    unit,
    bounds: [Math.min(...xs), Math.min(...ys), Math.max(...xs), Math.max(...ys)],
    hole: spec.punch_hole_mm ? [w / 2, (spec.bleed_mm + spec.punch_hole_mm.offset_top_mm) * unit] : undefined,
  }
}

/** Release native bitmap storage immediately when changing artwork or leaving a view. */
export function releaseProduct(product?: Product): void {
  if (product)
    product.face.width = product.face.height = 1
  if (product?.mask)
    product.mask.width = product.mask.height = 1
}

function hasRing(product: Product, style: Styling, light: Lighting): boolean {
  return !!product.hole && (style.ring || light === 'bag')
}

/** Compute placement first so the fabric loop can meet the ring exactly at any tilt or aspect ratio. */
export function placement(product: Product, style: Styling, light: Lighting, frame: Frame): DOMMatrix {
  const { hole, w, h, spec } = product
  let [left, top, right, bottom] = product.bounds
  if (hole && hasRing(product, style, light)) {
    top = Math.min(top, hole[1] - 22)
    left = Math.min(left, hole[0] - 12)
    right = Math.max(right, hole[0] + 5)
  }
  if (spec.standee_slot_mm) {
    bottom = h + 3
    left = Math.min(left, w / 2 - 16)
    right = Math.max(right, w / 2 + 16)
  }
  const angle = rad(frame.rotation)
  const s = Math.abs(Math.sin(angle))
  const c = Math.abs(Math.cos(angle))
  const width = right - left
  const height = bottom - top
  const k = Math.min(frame.width / (width * c + height * s + 2), frame.height / (height * c + width * s + 3))
  return new DOMMatrix().translate(frame.x, frame.y).rotate(frame.rotation).scale(k * Math.cos(rad(style.yaw) * 0.72), k * 0.98).translate(-(left + right) / 2, -(top + bottom) / 2)
}

/** Contact and ambient shadows stay outside the transparent acrylic. */
function cast(g: Context, path: Path2D, depth: number, light: Lighting): void {
  g.save()
  const excess = new Path2D()
  excess.rect(-100, -100, 300, 300)
  excess.addPath(path)
  g.clip(excess, 'evenodd')
  const night = light === 'night'
  const f = light === 'card' ? 0.6 : 1
  shadow(g, path, night ? '#000513b5' : '#25334788', f * 2.1, 1.55 * f, (2.6 + depth * 0.52) * f, '#dce7f0')
  shadow(g, path, night ? '#000718c0' : '#24405f43', 5 * f, 2.1 * f, (5 + depth * 0.4) * f, '#f0f4fa')
  g.restore()
}

function clasp(g: Context, hole: Point, front: boolean, shade: boolean): void {
  g.save()
  g.translate(...hole)
  if (front) {
    ring(g, 0.08, -3.46, 2.56, 3.62, -0.36, 1.13, -Math.PI * 0.53, Math.PI * 0.60)
  }
  else {
    if (shade) {
      const wire = oval(-3.6, -13.4, 7.6)
      wire.addPath(oval(-3.6, -13.4, 5.8))
      shadow(g, wire, '#19283b88', 0.88, 0.68, 1.3, '#52667a')
    }
    ring(g, -3.6, -13.4, 7.1, 7.75, -0.43, 1.42)
    ring(g, -3.65, -13.4, 5.8, 6.49, -0.43, 1.15, 0.55, 5.9)
    ring(g, 0.08, -3.46, 2.56, 3.62, -0.36, 1.13, Math.PI * 0.54, Math.PI * 1.53)
  }
  g.restore()
}

function stand(g: Context, product: Product, style: Styling, depth: number, light: Lighting): void {
  const { w, h } = product
  const base = oval(w / 2, h - 2.5, 16, 4.2)
  const edge = linear(g, w / 2 - 16, 0, w / 2 + 16, 0, style.finish === 'holo' ? holo : glass)
  if (style.shadow)
    cast(g, base, depth, light)
  fill(g, base, edge, 0, depth)
  line(g, base, 0.14, '#57718a', 0, depth)
  fill(g, base, light === 'night' ? '#415574' : '#eaf5f8')
  line(g, base, 0.36, '#fff')
  line(g, base, 0.16, edge, 0, -0.22)
}

function side(g: Context, p: Product, style: Styling, light: Lighting, depth: number, rim: CanvasGradient): void {
  const { path, w, h, spec } = p
  const night = light === 'night'
  const dx = -Math.sin(rad(style.yaw)) * depth * 1.4 + depth * 0.12
  const dy = Math.cos(rad(style.yaw)) * depth * (spec.category === 'badge' ? 0.65 : 0.82)
  g.save()
  const excess = new Path2D()
  excess.rect(-30, -30, w + 60, h + 60)
  excess.addPath(path)
  g.clip(excess, 'evenodd')
  if (night && spec.category === 'acrylic')
    shadow(g, path, '#64ccffed', 1.35, dx, dy, rim)
  fill(g, path, rim, dx, dy)
  const steps = Math.max(3, Math.ceil(depth * 6))
  for (let i = steps; i >= 0; i--)
    line(g, path, 0.32, rim, dx * i / steps, dy * i / steps)
  line(g, path, 0.18, night ? '#adceed' : '#4e668699', dx, dy)
  line(g, path, 0.17, '#ffffffdf', dx * 0.94, dy * 0.94)
  line(g, path, depth * 0.23, '#23487340', dx * 0.65, dy * 0.65)
  line(g, path, 0.14, '#f0f8ffcf', dx * 0.45, dy * 0.45)
  if (style.finish === 'holo')
    line(g, path, 0.32, conic(g, 0.84, w / 2, h / 2, holo), dx * 0.28, dy * 0.28)
  g.restore()
}

function surface(g: Context, p: Product, style: Styling): void {
  const { w, h, path, spec } = p
  const x = w * (0.19 + style.yaw / 70)
  const intensity = style.gloss / 100
  if (spec.category === 'badge' && spec.shape === 'circle') {
    const dome = g.createRadialGradient(w / 2, h / 2, 0, w / 2, h / 2, 30)
    stops(dome, [[0, '#fff0'], [0.72, '#fff0'], [0.845, '#fff1'], [0.925, '#ffffff7d'], [0.965, '#1e295644'], [1, '#031634ae']])
    fill(g, path, dome)
  }
  if (style.finish === 'holo') {
    g.globalAlpha = 0.07 + intensity * 0.145
    fill(g, path, linear(g, x - 20, 4, x + 15, h, [...holo, ...holo.slice(1)]))
    g.globalAlpha = 0.68
    g.fillStyle = '#fff'
    let seed = 303
    const random = () => (seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0) / 4294967296
    for (let i = 0; i < 240; i++) {
      const cx = w * random()
      const cy = h * random()
      const d = random() ** 4 * 0.55 + 0.06
      g.fillRect(cx - d, cy, d * 2, 0.063)
      g.fillRect(cx, cy - d, 0.063, d * 2)
    }
  }
  g.globalAlpha = intensity
  if (style.finish === 'matte') {
    fill(g, path, '#ffffff38')
  }
  else {
    fill(g, path, linear(g, x - 32, 0, x + 32, h * 0.6, [
      [0, '#fff0'],
      [0.32, '#ffffff0a'],
      [0.47, '#ffffff29'],
      [0.487, '#ffffff55'],
      [0.51, '#ffffff35'],
      [0.58, '#ffffff52'],
      [0.582, '#ffffff0c'],
      [0.7, '#ffffff16'],
      [0.78, '#fff0'],
      [0.965, '#fff0'],
      [0.975, '#fff3'],
      [1, '#fff1'],
    ]))
  }
  g.globalAlpha = 1
}

/** A separate simulated foil border follows the real die, including the punch. */
function foil(g: Context, p: Product, style: Styling): void {
  const { path, w, h } = p
  if (p.mask) {
    // Recolour only the covered pixels. An opaque source-in gradient preserves alpha.
    const ctx = p.mask.getContext('2d')!
    ctx.save()
    ctx.resetTransform()
    ctx.globalCompositeOperation = 'source-in'
    ctx.fillStyle = foilPaint(ctx, style, p.mask.width, p.mask.height)
    ctx.fillRect(0, 0, p.mask.width, p.mask.height)
    ctx.restore()
    g.drawImage(p.mask, 0, 0, w, h)
    return
  }
  const metal = foilPaint(g, style, w, h)
  line(g, path, 2.1, '#6f381b7a', 0, 0.08)
  line(g, path, 1.95, metal)
  line(g, path, 0.58, '#ffffffad')
  line(g, path, 0.45, metal)
  const [left, top, right, bottom] = p.bounds
  const r = Math.min(right - left, bottom - top) / 27
  // Find a corner along the actual edge, even for freeform standees and hearts.
  const y = top + (bottom - top) * 0.71
  g.save()
  g.resetTransform()
  let x = right
  while (x > left && !g.isPointInPath(path, x, y, 'evenodd'))
    x -= 0.2
  g.restore()
  if (x <= left + 3 * r)
    return
  const stars = star(x - 2.2 * r, y, r)
  stars.addPath(star(x - 3.2 * r, y - r * 1.12, r * 0.48))
  stars.addPath(star(x - 3.56 * r, y + r * 0.65, r * 0.32))
  line(g, stars, 0.18, '#ffffffd9')
  fill(g, stars, metal)
}

/** Paint in product coordinates. The poster and the workbench use this same material pass. */
export function drawProduct(g: Context, p: Product, style: Styling, light: Lighting, thickness: number, matrix: DOMMatrix): void {
  const { path, w, h, hole, spec } = p
  const night = light === 'night'
  const vinyl = isDieCutSticker(spec)
  const acrylic = spec.category === 'acrylic' || spec.id === 'paper_clear_card'
  const badge = spec.category === 'badge'
  const hardware = hasRing(p, style, light)
  const depth = Math.min(vinyl ? 0.48 : 5, Math.max(0.08, thickness * p.unit * 0.83))
  g.save()
  g.transform(matrix.a, matrix.b, matrix.c, matrix.d, matrix.e, matrix.f)
  const colors = vinyl ? ['#d3ccc1', '#fffefa', '#e9e3da', '#d3ccc1'] : badge ? chrome : style.finish === 'holo' ? holo : acrylic ? glass : ['#bcb7bc', '#faf8f5', '#aaa5ad']
  const rim = conic(g, 0.34 + style.yaw * 0.012, w * 0.52, h * 0.49, colors)
  g.lineCap = 'round'
  g.lineJoin = 'round'
  if (hole && hardware)
    clasp(g, hole, false, style.shadow)
  if (style.shadow) {
    if (vinyl) {
      shadow(g, path, night ? '#160e1055' : '#49352a38', 1.35, 0.52, 0.92, '#fff')
      shadow(g, path, '#382a2440', 0.44, 0.15, 0.26 + depth * 0.5, '#fff')
    }
    else {
      cast(g, path, depth, light)
    }
  }
  if (spec.standee_slot_mm)
    stand(g, p, style, depth, light)
  if (vinyl) {
    const dx = -Math.sin(rad(style.yaw)) * depth
    fill(g, path, rim, dx, depth)
    line(g, path, 0.075, '#76665477', dx, depth)
  }
  else {
    side(g, p, style, light, depth, rim)
  }
  g.save()
  g.clip(path, 'evenodd')
  if (acrylic) {
    const bg = night
      ? ['#7896b6', '#223349', '#99b2d3', '#435875', '#172136', '#55628a']
      : ['#f9ffff', '#b6cddb', '#f5fafc', '#cfddeb', '#95b0c6', '#deebf2']
    g.globalAlpha = style.finish === 'matte' ? 0.91 : night ? 0.39 : 0.34
    fill(g, path, linear(g, 0, 0, w, h, bg))
    g.globalAlpha = 1
  }
  else {
    fill(g, path, '#fff')
  }
  g.drawImage(p.face, 0, 0, w, h)
  surface(g, p, style)
  if (acrylic) {
    line(g, path, 1.65, rim)
    line(g, path, 1.17, night ? '#e3faff6e' : '#fff9')
    line(g, path, 0.86, conic(g, 1.04 - style.yaw * 0.023, w * 0.54, h * 0.46, glass))
    line(g, path, 0.27, '#ffffffde')
  }
  else if (vinyl) {
    line(g, path, 0.14, '#fffefa')
  }
  else {
    line(g, path, badge ? 0.47 : 0.1, '#e8f0fb')
  }
  if (style.foil !== 'none')
    foil(g, p, style)
  g.restore()
  if (!vinyl)
    line(g, path, 0.082, night ? '#dcecff' : '#4a627795')
  if (hole && hardware)
    clasp(g, hole, true, false)
  g.restore()
}
