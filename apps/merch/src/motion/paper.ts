import type { Context } from '../showcase/drawing'
import type { Poster } from '../showcase/settings'
import type { VideoShape } from './model'
import { fill, line, linear, oval, rectangle, shadow, star } from '../showcase/drawing'
import { showcaseContext } from '../showcase/render'

const inks = {
  sakura: { ink: '#654064', accent: '#bf5079', edge: '#e790ac', tint: '#ffe6ea', wash: '#ffeff3', sky: '#efacc6', dusk: '#d3caf7', trim: '#b6e6f5' },
  sky: { ink: '#34477e', accent: '#467ebc', edge: '#81b5ed', tint: '#d5ebff', wash: '#ecfaff', sky: '#8dcafa', dusk: '#c0c1fc', trim: '#ffd9dd' },
  oat: { ink: '#764636', accent: '#b06546', edge: '#dfa66a', tint: '#ffe3bb', wash: '#fff6de', sky: '#ffcc9d', dusk: '#ebbea9', trim: '#b3e5da' },
}
export const gold = ['#9a591a', '#ffda84', '#fff3b4', '#d38e43', '#ffeda7', '#ae6730']
export type Inks = typeof inks[keyof typeof inks]
export type MotionPoster = Omit<Poster, 'shape'> & { shape: VideoShape }

/** Per-scene bitmap pool. Local drawing coordinates are independent of preview DPR. */
export class Paper {
  readonly color: Inks
  readonly width: number
  readonly height: number
  readonly grain: CanvasPattern
  private readonly layers: HTMLCanvasElement[] = []

  constructor(readonly poster: MotionPoster, readonly density: number) {
    this.color = inks[poster.palette]
    this.width = poster.shape === 'square' ? 464 : 384
    this.height = poster.shape === 'square' ? 464 : poster.shape === 'story' ? 384 * 16 / 9 : 512
    // Tiny deterministic fibre texture, cached rather than generated on each frame.
    const g = this.layer(128, 128, 1)
    const data = g.createImageData(128, 128)
    let seed = 602
    for (let i = 0; i < data.data.length; i += 4) {
      seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
      const value = (seed & 1024) ? 255 : 63
      data.data[i] = data.data[i + 1] = data.data[i + 2] = value
      data.data[i + 3] = seed >>> 28
    }
    g.putImageData(data, 0, 0)
    this.grain = g.createPattern(g.canvas, 'repeat')!
    this.grain.setTransform(new DOMMatrix().scale(0.58))
  }

  layer(width: number, height: number, scale = this.density): Context {
    const canvas = document.createElement('canvas')
    this.layers.push(canvas)
    canvas.width = Math.ceil(width * scale)
    canvas.height = Math.ceil(height * scale)
    const g = showcaseContext(canvas)
    g.scale(canvas.width / width, canvas.height / height)
    return g
  }

  dispose(): void {
    for (const layer of this.layers)
      layer.width = layer.height = 1
    this.layers.length = 0
  }
}

export function label(g: Context, text: string, x: number, y: number, size: number, max: number, color: string | CanvasGradient, align: CanvasTextAlign = 'left', type = '650 system-ui, sans-serif'): void {
  g.save()
  g.textAlign = align
  g.textBaseline = 'middle'
  g.font = type.replace(/(\d+) /, `$1 ${size}px `)
  g.fillStyle = color
  g.fillText(text, x, y, max)
  g.restore()
}

export function cast(g: Context, blur: number, x: number, y: number, color: string): void {
  const { a, b } = g.getTransform()
  const k = Math.hypot(a, b)
  g.shadowBlur = k * blur
  g.shadowOffsetX = k * x
  g.shadowOffsetY = k * y
  g.shadowColor = color
}

/** Window light, a woven grid and loose, faceted star sequins at the edges of the frame. */
export function tabletop(paper: Paper): HTMLCanvasElement {
  const { width: w, height: h, color: c } = paper
  const g = paper.layer(w, h)
  const area = rectangle(0, 0, w, h)
  fill(g, area, linear(g, 5, h * 0.12, w * 0.85, h, [c.tint, c.wash, c.dusk, c.sky]))
  g.save()
  g.translate(w / 2, h / 2)
  g.rotate(0.16)
  for (let i = -400; i <= 400; i += 32) {
    g.fillStyle = '#ffffff3c'
    g.fillRect(i, -400, 15, 800)
    g.fillRect(-400, i, 800, 15)
    g.fillStyle = `${c.ink}0d`
    g.fillRect(i - 3, -400, 0.65, 800)
    g.fillRect(-400, i - 3, 800, 0.65)
  }
  g.restore()
  fill(g, area, linear(g, 0, 0, w, h, [
    [0, `${c.ink}24`],
    [0.14, '#fffffd96'],
    [0.32, '#fffefa28'],
    [0.34, `${c.ink}16`],
    [0.4, '#fffffb35'],
    [0.71, '#fff0'],
    [0.79, '#fff8f4b8'],
    [1, `${c.ink}14`],
  ]))
  fill(g, area, paper.grain)
  for (const [x, y, r, a] of [[26, 42, 16, -0.2], [49, 26, 6, 0.13], [w - 23, 100, 8, 0.34], [w - 34, h - 46, 17, 0.21], [w - 18, h - 72, 5, -0.15], [23, h - 115, 8, -0.3]]) {
    g.save()
    g.translate(x, y)
    g.rotate(a)
    const path = star(0, 0, r)
    shadow(g, path, `${c.ink}57`, 3, 1, 3, linear(g, -r, -r, r, r, [c.trim, '#fff', c.dusk, '#ffead7', c.trim]))
    line(g, path, 0.85, '#ffffffdc')
    line(g, star(0, 0, r * 0.69), 0.64, `${c.ink}57`)
    fill(g, oval(0, 0, r * 0.123), '#ffffffce')
    g.restore()
  }
  return g.canvas
}
