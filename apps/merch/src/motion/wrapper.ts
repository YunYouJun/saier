import type { Context } from '../showcase/drawing'
import type { Paper } from './paper'
import { fill, line, linear, rectangle, star } from '../showcase/drawing'
import { cut } from './card'
import { clamp, smooth } from './model'
import { cast, gold, label } from './paper'

/** Two heat-sealed hems, a transparent pocket and one tear-away strip with a shared edge. */
export function wrapper(paper: Paper): { sleeve: HTMLCanvasElement, seal: HTMLCanvasElement } {
  const { color: c } = paper
  const g = paper.layer(338, 430)
  g.translate(169, 215)
  const outer = rectangle(-168, -214, 336, 428, 4)
  g.clip(outer)
  fill(g, outer, linear(g, -120, -201, 145, 180, [
    [0, '#fff8'],
    [0.21, `${c.trim}38`],
    [0.32, '#fff9'],
    [0.334, '#fff5'],
    [0.36, '#fff8'],
    [0.39, '#ffffff0b'],
    [0.69, `${c.tint}17`],
    [0.76, '#ffffff56'],
    [0.8, '#fff1'],
    [0.83, '#fff4'],
    [0.86, `${c.sky}42`],
    [1, '#fff8'],
  ]))
  const inside = rectangle(-151, -186, 302, 373, 14)
  line(g, inside, 2, '#fff9')
  for (const side of [-1, 1]) {
    const x = side * 151
    fill(g, rectangle(x, -188, side * 18, 378), linear(g, x, 0, x + 17 * side, 0, [`${c.dusk}9b`, '#fff9', `${c.trim}91`, '#fffa']))
    for (let i = 2; i < 16; i += 2.35)
      fill(g, rectangle(x + side * i, -188, 0.88, 378), '#fff9')
    fill(g, rectangle(x, -180, -18 * side, 360), linear(g, x, 0, x - 18 * side, 0, [side > 0 ? `${c.ink}6a` : '#fffe', '#fff2', '#fff0']))
    for (let i = 0; i < 12; i++) {
      const y = i * 30 - 164 + Math.cos(i) * 11
      const end = x * (0.62 + Math.sin(i * side) * 0.23)
      const fold = new Path2D()
      fold.moveTo(x, y - 20)
      fold.lineTo(x * 0.95, y + 11)
      fold.lineTo(end, y * 0.53)
      fold.closePath()
      fill(g, fold, linear(g, x, y, end, y * 0.53, ['#ffffffc4', '#fff0']))
    }
  }
  for (const y of [-214, 189]) {
    fill(g, rectangle(-168, y, 336, 26), linear(g, -168, 0, 155, 0, [c.edge, c.dusk, '#ffebce', c.trim, c.edge, c.tint, c.dusk]))
    for (let x = -168; x < 168; x += 3.2) {
      fill(g, rectangle(x, y, 1.1, 26), `${c.ink}52`)
      fill(g, rectangle(x + 1, y, 1.35, 26), '#fff9')
    }
    fill(g, rectangle(-168, y, 336, 26), linear(g, 0, y, 0, y + 26, ['#fff6', '#fff0', `${c.ink}26`, '#fff7']))
  }
  fill(g, rectangle(-168, -190, 336, 4), `${c.ink}32`)
  for (let x = -166; x < 166; x += 7)
    fill(g, rectangle(x, -187.8, 4, 0.85), `${c.ink}e1`)
  fill(g, rectangle(-56, -214, 112, 25, 4), c.ink)
  label(g, 'O P E N', 0, -201.5, 11, 52, '#fff', 'center')
  for (const side of [-1, 1]) {
    for (let i = 0; i < 2; i++) {
      const x = side * (34 + 6 * i)
      const p = new Path2D()
      p.moveTo(x, -205)
      p.lineTo(x + side * 3.6, -201)
      p.lineTo(x, -197)
      line(g, p, 1.4, '#fff')
    }
  }
  // A metallic seal holds the bottom edge without covering the illustration.
  const tab = rectangle(-56, 190, 112, 22, 11)
  fill(g, tab, linear(g, -55, 191, 42, 208, [c.ink, c.accent, c.ink]))
  line(g, tab, 1.1, linear(g, -40, 184, 53, 200, gold))
  for (let i = -2; i <= 2; i++)
    fill(g, star(i * 16, 201, 7 - Math.abs(i) * 1.8), '#fff7ca')
  line(g, outer, 2, '#fffd')
  fill(g, outer, paper.grain)
  const strip = new Path2D('M0 0H338')
  for (let x = 338; x >= 0; x--)
    strip.lineTo(x, 28 + cut(x))
  strip.closePath()
  const seal = paper.layer(338, 32)
  seal.clip(strip)
  seal.drawImage(g.canvas, 0, 0, 338, 430)
  const sleeve = paper.layer(338, 406)
  sleeve.translate(0, -24)
  const lower = rectangle(0, 0, 338, 430)
  lower.addPath(strip)
  sleeve.clip(lower, 'evenodd')
  sleeve.drawImage(g.canvas, 0, 0, 338, 430)
  g.canvas.width = g.canvas.height = 1
  return { seal: seal.canvas, sleeve: sleeve.canvas }
}

/** Bend cross sections of the loose part. The untouched edge stays registered to the card. */
export function rip(g: Context, scratch: Context, image: HTMLCanvasElement, t: number, side: number, strip: boolean, shade: boolean): void {
  const width = strip ? 338 : 300
  const height = strip ? 32 : 74
  const y = strip ? -215 : 110
  const threshold = strip ? 0.52 : 0.77
  const part = clamp(t / threshold)
  const free = smooth(t, threshold, strip ? 0.72 : 1)
  if (strip && free === 1)
    return
  if (!t) {
    g.drawImage(image, -width / 2, y, width, height)
    return
  }
  const length = part * width
  const x0 = side > 0 ? 0 : width - length
  const x1 = x0 + length
  const k = image.width / width
  const d = (strip ? -46 : 48) * part ** 0.81 * (1 - 0.76 * free)
  const ctx = scratch
  ctx.save()
  ctx.imageSmoothingQuality = 'low'
  ctx.clearRect(0, 0, 406, 224)
  ctx.translate(203 - width / 2, 88)
  if (part < 1) {
    const x = side > 0 ? x1 : 0
    ctx.drawImage(image, x * k, 0, k * (width - length), image.height, x, 0, width - length, height)
  }
  for (let x = x0; x < x1; x += 1) {
    const u = (side > 0 ? x1 - x : x - x0) / length
    const slope = clamp(-side * d * 1.6 * u ** 0.6 / length, -0.45, 0.45)
    const dy = d * u ** 1.6
    const dx = side * 7 * u * part
    const span = Math.min(1.68, width - x)
    ctx.save()
    ctx.translate(x + dx, dy)
    ctx.transform(1, slope, -slope, 1 - 0.17 * u * (1 - u), 0, 0)
    ctx.drawImage(image, x * k, 0, k * span, image.height, 0, 0, span, height)
    ctx.restore()
  }
  ctx.globalCompositeOperation = 'source-atop'
  const start = side > 0 ? x0 : x1
  ctx.fillStyle = linear(ctx, start, 0, start + side * length, 0, ['#fff2', '#6030550f', '#fff5', '#40204c29', '#ffffff00'])
  ctx.fillRect(x0 - 18, -80, length + 36, 212)
  ctx.restore()
  g.save()
  g.translate(side * free * (strip ? 87 : 11), y + free * (strip ? -77 : 35))
  g.rotate(side * free * (strip ? 0.24 : -0.057))
  if (strip)
    g.globalAlpha = 1 - free
  if (shade)
    cast(g, 3 + 6 * part, 2, 3 + 4 * part, '#38194344')
  g.drawImage(ctx.canvas, -203, -88, 406, 224)
  g.restore()
}
