import type { PrintSize } from '@saier/print'
import type { Reference } from './references'
import type { Design } from './workshop'
import { buildPrintTemplateGeometry, printTemplatePixelSize } from '@saier/print'
import { referenceFace } from './references'
import { outputSize, renderSheet, sheetContour } from './render'

type Point = [number, number]
type Material = 'nickel' | 'badge' | 'acrylic' | 'paper' | 'card'

interface Plate {
  face: HTMLCanvasElement
  material: Material
  // Closed, normalized outlines. Holes run opposite to the exterior.
  loops: Point[][]
}

/** Height of the orthographic projection after rotating the plate around its horizontal axis. */
export function projectedHeight(height: number, depth: number, degrees: number): number {
  if (degrees === 90)
    return depth
  const angle = degrees * Math.PI / 180
  return height * Math.cos(angle) + depth * Math.sin(angle)
}

function clockwise(points: Point[]): Point[] {
  const area = points.reduce((sum, [x, y], i) => {
    const [u, v] = points[(i + 1) % points.length]!
    return sum + x * v - y * u
  }, 0)
  return area < 0 ? points.reverse() : points
}

/** Build the physical front and perimeter once per artwork change, independent of the camera. */
export function productPlate(design: Design, pixels: PrintSize): Plate {
  const face = document.createElement('canvas')
  renderSheet(face, design, 'comparison', pixels, 2)
  const size = printTemplatePixelSize(design.spec)
  const [w, h] = size
  const [tw, th] = outputSize(design, 'comparison')
  const trim = buildPrintTemplateGeometry(design.spec, size)
  const contour = sheetContour(design)
  const outer = contour?.pointsNorm.map<Point>(([x, y]) => [x * w, y * h]) ?? trim.trim_mask_loop_doc
  const clamp = (v: number) => Math.min(1, Math.max(0, v))
  const normalized = (points: Point[]) => clockwise(points.map(([x, y]) => [
    clamp((x - (w - tw) / 2) / tw),
    clamp((y - (h - th) / 2) / th),
  ]))
  const loops = [normalized(outer)]
  for (const guide of trim.guides) {
    if (guide.role === 'punch')
      loops.push(normalized(guide.points_doc).reverse())
  }
  const { category, id } = design.spec
  const material = category === 'book' ? 'paper' : id === 'paper_clear_card' ? 'card' : category
  return { face, loops, material }
}

/** Model the circular rim and the rounded ID-1 card in the same coordinates as the product. */
export function referencePlate(ref: Reference): Plate {
  const card = ref.id === 'card'
  const rx = card ? 3.18 / ref.width : 0.5
  const ry = card ? 3.18 / ref.height : 0.5
  const points: Point[] = []
  for (let corner = 0; corner < 4; corner++) {
    for (let step = 0; step <= 48; step++) {
      const t = (corner - 1 + step / 48) * Math.PI / 2
      points.push([
        (corner < 2 ? 1 - rx : rx) + rx * Math.cos(t),
        (corner === 1 || corner === 2 ? 1 - ry : ry) + ry * Math.sin(t),
      ])
    }
  }
  return { face: referenceFace(ref), material: card ? 'card' : 'nickel', loops: [points] }
}

const edgeColors: Record<Material, string[]> = {
  nickel: ['#535962', '#dadfe3', '#8c9198', '#636976', '#eeeef0', '#b4b7ba', '#8a8d94', '#555e6b', '#c9ced2', '#fbfbf9', '#646768'],
  badge: ['#525865', '#a1a8b3', '#565e70', '#bdc4ce', '#959fac', '#606a7a', '#d6dce2', '#626977'],
  acrylic: ['#7594b4', '#effcff', '#abcae3', '#6e95b1', '#d6f1ff', '#86b1d6', '#c4daef', '#618cb2'],
  paper: ['#b3aead', '#edeae5', '#dad6ce'],
  card: ['#91a6bc', '#eef4fc', '#b9c7d7'],
}

// Orthographic projection makes each wall a vertical extrusion of its front edge.
// Cull back-facing edges before filling the strip, including concave cuts and punched holes.
function drawWalls(ctx: CanvasRenderingContext2D, plate: Plate, front: number, depth: number): void {
  const w = ctx.canvas.width
  const walls = new Path2D()
  const rim = new Path2D()
  for (const loop of plate.loops) {
    for (let i = 0; i < loop.length; i++) {
      const [x, y] = loop[i]!
      const [u, v] = loop[(i + 1) % loop.length]!
      if (x <= u)
        continue
      const a = x * w
      const b = y * front
      const c = u * w
      const d = v * front
      walls.moveTo(a, b)
      walls.lineTo(c, d)
      walls.lineTo(c, d + depth)
      walls.lineTo(a, b + depth)
      walls.closePath()
      rim.moveTo(a, b)
      rim.lineTo(c, d)
    }
  }
  ctx.save()
  ctx.clip(walls)
  const gradient = ctx.createLinearGradient(0, 0, w, 0)
  const colors = edgeColors[plate.material]
  colors.forEach((color, i) => gradient.addColorStop(i / (colors.length - 1), color))
  ctx.fillStyle = gradient
  ctx.fillRect(0, 0, w, front + depth)
  ctx.lineCap = 'round'
  function band(t: number, width: number, color: string): void {
    ctx.save()
    ctx.translate(0, t * depth)
    ctx.strokeStyle = color
    ctx.lineWidth = Math.max(0.55, depth * width)
    ctx.stroke(rim)
    ctx.restore()
  }
  if (plate.material === 'badge') {
    band(0.32, 0.62, '#fafbff50')
    band(0.63, 0.09, '#282f4077')
    band(0.73, 0.05, '#ffffff88')
  }
  if (plate.material === 'acrylic') {
    band(0.25, 0.16, '#fff9')
    band(0.7, 0.14, '#25568455')
  }
  if (plate.material === 'nickel' && depth > 5) {
    for (let row = 2; row < depth; row += 1.6)
      band(row / depth, 0.008, '#11181f16')
  }
  band(0.07, 0.09, '#ffffffad')
  band(0.89, 0.06, '#ffffff9c')
  band(0.98, 0.08, '#252833ac')
  ctx.restore()
}

/** Project a solid with a shared mm scale. A true 90° profile has zero front-face area. */
export function drawPlate(canvas: HTMLCanvasElement, plate: Plate, height: number, depth: number, degrees: number, pixels: PrintSize): void {
  canvas.width = Math.max(1, Math.round(pixels[0]))
  canvas.height = Math.max(1, Math.round(pixels[1]))
  const ctx = canvas.getContext('2d')!
  const angle = degrees * Math.PI / 180
  const tilt = Math.sin(angle)
  const side = depth * tilt * canvas.height / projectedHeight(height, depth, degrees)
  const front = canvas.height - side
  if (side > 0)
    drawWalls(ctx, plate, front, side)
  if (degrees === 90)
    return
  ctx.imageSmoothingQuality = 'high'
  ctx.drawImage(plate.face, 0, 0, canvas.width, front)
  if (plate.material === 'paper' || !degrees)
    return
  ctx.globalCompositeOperation = 'source-atop'
  const x = (0.66 - tilt * 0.47) * canvas.width
  const glint = ctx.createLinearGradient(x - canvas.width * 0.32, 0, x + canvas.width * 0.36, front * 0.45)
  glint.addColorStop(0, '#ffffff00')
  glint.addColorStop(0.38, '#ffffff21')
  glint.addColorStop(0.48, '#ffffff81')
  glint.addColorStop(0.8, '#ffffff00')
  glint.addColorStop(1, '#0b224317')
  ctx.globalAlpha = tilt
  ctx.fillStyle = glint
  ctx.fillRect(0, 0, canvas.width, front)
}

/** Reuse the actual edge material in the detail view, cropping to the middle of the wall. */
export function drawEdgeDetail(canvas: HTMLCanvasElement, plate: Plate): void {
  canvas.width = 560
  canvas.height = 144
  const ctx = canvas.getContext('2d')!
  ctx.translate(-canvas.width * 0.15, 0)
  ctx.scale(1.3, 1)
  drawWalls(ctx, { ...plate, loops: [[[1, 0], [0, 0]]] }, 0, canvas.height)
}
