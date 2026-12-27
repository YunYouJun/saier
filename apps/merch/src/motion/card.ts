import type { Context } from '../showcase/drawing'
import type { Paper } from './paper'
import { fill, line, linear, oval, rectangle, star } from '../showcase/drawing'
import { gold, label } from './paper'

export function cut(x: number): number {
  return Math.sin(x * 0.73) * 0.57 + Math.sin(x * 2.41) * 0.46 + Math.cos(x * 0.27) * 0.45
}

function rim(stub: boolean): Path2D {
  const p = new Path2D()
  p.moveTo(-140, 114)
  for (let x = -140; x <= 140; x += 0.65)
    p.lineTo(x, 114 + cut(x))
  const y = stub ? 182 : -182
  const dy = stub ? 1 : -1
  p.quadraticCurveTo(140, 114 + dy * 8, 148, 114 + dy * 8)
  p.arcTo(148, y, 132, y, 14)
  p.arcTo(-148, y, -148, y - dy * 16, 14)
  p.lineTo(-148, 114 + dy * 8)
  p.quadraticCurveTo(-140, 114 + dy * 8, -140, 114)
  p.closePath()
  return p
}

export function backing(paper: Paper, liner: HTMLCanvasElement | undefined): HTMLCanvasElement {
  const { poster, color: c } = paper
  const g = paper.layer(300, 302)
  g.translate(150, 184)
  const path = rim(false)
  fill(g, path, linear(g, -147, -172, 116, 113, ['#fffffe', '#fffefb', c.wash]))
  g.clip(path)
  const ink = linear(g, -141, -183, 128, 106, [c.ink, c.accent, c.ink])
  const title = poster.title.trim()
  fill(g, oval(-121, -155, 10), c.edge)
  fill(g, star(-121, -155, 7), '#fff')
  fill(g, star(-111, -164, 4.3), '#e9b563')
  if (title)
    label(g, title, -100, -154, 17, 171, ink)
  else
    stripes(g, -98, -155, c.edge)
  label(g, 'No. 01', 130, -154, 14, 53, c.ink, 'right', 'italic 700 Georgia, serif')

  const window = rectangle(-134, -129, 268, 226, 16)
  fill(g, window, linear(g, -82, -125, 88, 99, [c.sky, c.dusk, c.trim]))
  g.save()
  g.clip(window)
  const halo = g.createRadialGradient(-40, -92, 0, -40, -92, 226)
  halo.addColorStop(0, '#fff9')
  halo.addColorStop(1, '#fffcf332')
  fill(g, window, halo)
  for (let row = -4; row < 4; row++) {
    for (let i = -4; i <= 4; i++)
      fill(g, star(32 * i + (row % 2) * 16, row * 32 - 13, (row + i) % 2 ? 3.1 : 1.4), '#ffffff9c')
  }
  for (const sign of [-1, 1]) {
    for (const [x, y, r] of [[142, 69, 50], [108, 75, 28], [72, 94, 33], [32, 110, 29], [0, 109, 24]])
      fill(g, oval(sign * x, y + sign * 5, r), '#ffffff98')
    for (let i = 0; i < 3; i++) {
      const x = sign * (i === 0 ? 108 : i === 1 ? 116 : 98)
      const y = i === 1 ? -97 : i === 0 ? -84 : 26
      const r = i === 0 ? 10 : i === 1 ? 4.8 : 6.4
      fill(g, star(x, y, r), linear(g, x - r, y - r, x + r, y + r, gold))
    }
  }
  if (liner)
    g.drawImage(liner, -150, -166, 300, 300)
  g.restore()
  line(g, window, 0.72, `${c.ink}35`)
  line(g, rectangle(-129, -124, 258, 216, 12), 1.1, '#fffd')
  fill(g, path, paper.grain)
  line(g, path, 1.5, `${c.ink}33`)
  return g.canvas
}

function stripes(g: Context, x: number, y: number, ink: string): void {
  for (let i = 0; i < 5; i++)
    fill(g, rectangle(x + 11 * i, y - 2, 7, 4, 2), ink)
}

export function ticket(paper: Paper): HTMLCanvasElement {
  const { poster, color: c } = paper
  const g = paper.layer(300, 74)
  g.translate(150, -110)
  const path = rim(true)
  fill(g, path, linear(g, -128, 110, 130, 174, [c.wash, '#fffefb', c.wash]))
  g.clip(path)
  line(g, path, 1.45, `${c.ink}33`)
  fill(g, oval(-111, 147, 17), linear(g, -128, 130, -92, 163, [c.ink, c.accent, c.edge]))
  line(g, oval(-111, 147, 14.5), 0.8, '#fff7')
  fill(g, star(-111, 147, 10), '#fffefb')
  fill(g, star(-102, 140, 3.4), '#fffefb')
  const author = poster.author.trim()
  if (author) {
    label(g, author, -84, 148, 13.5, 105, c.ink)
  }
  else {
    label(g, 'Admit One', -84, 145, 18, 105, c.ink, 'left', 'italic 600 Georgia, serif')
    stripes(g, -82, 160, c.edge)
  }
  g.setLineDash([2.5, 3])
  line(g, new Path2D('M32 125V170'), 0.8, `${c.ink}73`)
  g.setLineDash([])
  g.fillStyle = `${c.ink}bf`
  let x = 48
  for (let i = 0; x < 125; i++) {
    const width = [1, 1.8, 0.7, 2.8, 0.84, 1.3, 2, 2.5][i % 8]!
    g.fillRect(x, 133, width, 25)
    x += width + (i % 3 === 1 ? 2.1 : 1.42)
  }
  fill(g, path, paper.grain)
  return g.canvas
}

/** Short unbroken bridges give way to light, irregular paper fibres as the tear travels. */
export function perforation(g: Context, part: number, side: number, color: string): void {
  const edge = (part - 0.5) * 280 * side
  for (let x = -135; x < 139; x += 10) {
    if ((x - edge) * side > 0) {
      fill(g, rectangle(x - 3, 113.2, 6, 1.6, 0.8), `${color}94`)
    }
    else {
      for (let j = 0; j < 4; j++) {
        const u = x + j * 2.5
        const y = 113.35 + cut(u)
        const p = new Path2D()
        p.moveTo(u, y)
        p.lineTo(u - side, y + 1.64 + Math.abs(cut(u)))
        p.lineTo(u + 1.25, y)
        fill(g, p, '#fffff6')
      }
    }
  }
}
