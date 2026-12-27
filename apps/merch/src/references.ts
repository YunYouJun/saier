// PBOC [2019] No. 4 for diameters, Numista 178139 / 1588 for approximate
// thickness. The card uses ID-1 nominal dimensions. All units are mm.
export const references = [
  { id: 'yuan2019', name: '2019 版一元', width: 22.25, height: 22.25, thickness: 1.84 },
  { id: 'yuan1999', name: '1999 版一元', width: 25, height: 25, thickness: 1.85 },
  { id: 'card', name: '银行卡', width: 85.6, height: 53.98, thickness: 0.76 },
] as const

export type Reference = typeof references[number]

type Pen = CanvasRenderingContext2D

function surface(width: number, height = width): Pen {
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  return canvas.getContext('2d')!
}

// Original relief for the workshop token, not a scan of a bank-issued coin.
function relief(ctx: Pen, modern: boolean): void {
  ctx.save()
  ctx.scale(ctx.canvas.width / 100, ctx.canvas.height / 100)
  ctx.translate(50, 50)
  ctx.fillStyle = ctx.strokeStyle = '#fff'
  function circle(x: number, y: number, r: number, stroke = 0): void {
    ctx.beginPath()
    ctx.arc(x, y, r, 0, 2 * Math.PI)
    if (stroke) {
      ctx.lineWidth = stroke
      ctx.stroke()
    }
    else {
      ctx.fill()
    }
  }
  circle(0, 0, 47.7, 3.1)
  circle(0, 0, 44.9, 0.65)
  for (let i = 0; i < 96; i++) {
    const theta = i * Math.PI / 48
    circle(42.6 * Math.cos(theta), 42.6 * Math.sin(theta), modern ? 0.59 : 0.8)
  }
  ctx.textAlign = 'center'
  ctx.font = 'bold 6.4px Georgia, serif'
  for (const [i, letter] of [...'SAIER'].entries()) {
    ctx.save()
    ctx.rotate((i - 2) * 0.19)
    ctx.fillText(letter, 0, -33)
    ctx.restore()
  }
  ctx.save()
  if (modern)
    ctx.transform(1, 0, -0.13, 1, 0, 0)
  ctx.fill(new Path2D('M-19 -18 L-3 -26 L2 -26 L2 14 Q2 17 9 17 L9 20 L-20 20 L-20 17 Q-11 17 -11 14 L-11 -15 L-19 -13Z'))
  ctx.restore()
  ctx.font = 'bold 17px sans-serif'
  ctx.fillText('元', 16, 9)
  ctx.font = 'bold 8.5px Georgia, serif'
  ctx.fillText(modern ? '2019' : '1999', 0, 35)
  for (const side of [-1, 1]) {
    ctx.save()
    ctx.scale(side, 1)
    ctx.lineWidth = 0.7
    ctx.beginPath()
    ctx.arc(0, 0, 34.5, -0.48, 1.18)
    ctx.stroke()
    for (let i = 0; i < 9; i++) {
      ctx.save()
      ctx.rotate(1.07 - i * 0.19)
      ctx.fill(new Path2D('M34.5 2 Q28 0 29 -5 Q34 -3 34.5 2 M34.5 2 Q35 -4 39 -6 Q40 0 34.5 2'))
      ctx.restore()
    }
    circle(23, -26, 1.25)
    ctx.restore()
  }
  ctx.restore()
}

// A shallow height field with two bevel widths, brushed grain and reflected studio lights.
function mint(modern: boolean): HTMLCanvasElement {
  const size = 512
  const ctx = surface(size)
  relief(ctx, modern)
  const mask = ctx.getImageData(0, 0, size, size).data
  const pixels = ctx.createImageData(size, size)
  const { data } = pixels
  const height = (i: number) => (mask[4 * i + 3] ?? 0) / 255
  const band = (a: number) => Math.exp(-a * a)
  let seed = 123
  for (let i = 0; i < size * size; i++) {
    const x = (i % size + 0.5) / size * 2 - 1
    const y = (Math.floor(i / size) + 0.5) / size * 2 - 1
    const r = Math.hypot(x, y)
    if (r >= 1)
      continue
    const slope = (step: number) => (height(i + step) - height(i - step)) * 0.62
      + (height(i + 3 * step) - height(i - 3 * step)) * 0.38
    const light = 0.57 * slope(1) + 0.84 * slope(size)
    seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
    const grain = (seed / 4294967296 - 0.5) * 15 + 1.7 * Math.sin(570 * r)
    const diagonal = x * 0.66 + y * 0.75
    const reflection = 48 * band(3.2 * (diagonal + 0.43)) - 40 * band(4.4 * (diagonal - 0.17))
      + 54 * band(4.2 * (diagonal - 0.72))
    const rim = 58 * Math.sin(5 * Math.atan2(y, x) - 0.4)
    const base = r > 0.91 ? 178 + rim : 183 + reflection
    const shade = base + grain + 14 * height(i) + 118 * light - 50 * band((r - 0.993) * 145)
    data[4 * i] = shade - 3
    data[4 * i + 1] = shade + 1
    data[4 * i + 2] = shade + 7
    data[4 * i + 3] = 255
  }
  ctx.putImageData(pixels, 0, 0)
  return ctx.canvas
}

function card(): HTMLCanvasElement {
  const ctx = surface(856, 540)
  ctx.beginPath()
  ctx.roundRect(0, 0, 856, 540, 32)
  ctx.clip()
  const blue = ctx.createLinearGradient(0, 540, 800, 0)
  blue.addColorStop(0, '#29338c')
  blue.addColorStop(0.5, '#3568a8')
  blue.addColorStop(1, '#94d4ff')
  ctx.fillStyle = blue
  ctx.fillRect(0, 0, 856, 540)
  ctx.strokeStyle = '#ffffff45'
  for (let r = 230; r < 1300; r += 32) {
    ctx.beginPath()
    ctx.ellipse(1010, 780, r, r * 0.8, -0.6, 0, 2 * Math.PI)
    ctx.stroke()
  }
  ctx.font = 'bold 68px system-ui, sans-serif'
  ctx.fillStyle = '#fff'
  ctx.fillText('Saier', 64, 116)
  const chip = ctx.createLinearGradient(68, 217, 194, 312)
  chip.addColorStop(0, '#d6ae61')
  chip.addColorStop(0.5, '#fff2ce')
  chip.addColorStop(1, '#d4a15b')
  ctx.fillStyle = chip
  ctx.beginPath()
  ctx.roundRect(68, 217, 126, 95, 15)
  ctx.fill()
  ctx.strokeStyle = '#8c671d99'
  ctx.lineWidth = 2
  ctx.stroke(new Path2D('M68 264H194M104 217V312M158 217V312'))
  ctx.strokeStyle = 'white'
  ctx.lineWidth = 6
  ctx.lineCap = 'round'
  for (let r = 25; r < 80; r += 17) {
    ctx.beginPath()
    ctx.arc(208, 264, r, -0.53, 0.53)
    ctx.stroke()
  }
  return ctx.canvas
}

const faces = new Map<string, HTMLCanvasElement>()

/** Lazily mint one independent, immutable material texture per reference. */
export function referenceFace(reference: Reference): HTMLCanvasElement {
  let face = faces.get(reference.id)
  if (!face) {
    face = reference.id === 'card' ? card() : mint(reference.id === 'yuan2019')
    faces.set(reference.id, face)
  }
  return face
}
