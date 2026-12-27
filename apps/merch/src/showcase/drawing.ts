import type { Styling } from './settings'

export type Context = CanvasRenderingContext2D
type Paint = string | CanvasGradient | CanvasPattern
type Stops = readonly (string | [number, string])[]
const turn = 2 * Math.PI

const metals = {
  gold: ['#96511b', '#f3cb62', '#fffbd0', '#db9a34', '#b76c1c', '#ffdc76', '#fffee7', '#e5b449', '#8a4b17', '#fadc82'],
  silver: ['#526681', '#ebf6ff', '#a9bed3', '#6d7f9c', '#d2e2ed', '#fff', '#85a0b9', '#43516c', '#d6e5f2', '#fff'],
  rose: ['#8e414d', '#ffb599', '#fff4dc', '#ef9480', '#cc6d66', '#ffe2c5', '#fff3e2', '#d98577', '#9e4848', '#ffd7b3'],
}

export const chrome = [
  '#627580',
  '#faffff',
  '#eef6fb',
  '#7991a5',
  '#374459',
  '#a3b6c4',
  '#fbffff',
  '#a8b8c5',
  '#ebeff1',
  '#516477',
  '#182e40',
  '#8694a0',
  '#faffff',
  '#eaeff1',
  '#667186',
  '#abb8c3',
  '#ffffff',
  '#657789',
  '#2b3950',
  '#bdc8d3',
  '#faffff',
  '#627580',
]

export function rad(degrees: number): number {
  return degrees * Math.PI / 180
}

export function stops(gradient: CanvasGradient, colors: Stops): CanvasGradient {
  colors.forEach((stop, i) => Array.isArray(stop)
    ? gradient.addColorStop(...stop)
    : gradient.addColorStop(i / (colors.length - 1), stop))
  return gradient
}

export function linear(g: Context, x: number, y: number, x2: number, y2: number, colors: Stops): CanvasGradient {
  return stops(g.createLinearGradient(x, y, x2, y2), colors)
}

export function conic(g: Context, a: number, x: number, y: number, colors: Stops): CanvasGradient {
  return stops(g.createConicGradient?.(a, x, y) ?? g.createLinearGradient(x - 18, y - 30, x + 18, y + 30), colors)
}

/** Foil catches a band of light as the view turns. */
export function foilPaint(g: Context, style: Styling, w: number, h: number): CanvasGradient {
  const start = w * style.yaw / 155
  return linear(g, start, 0, start + w * 0.85, h * 0.68, metals[style.foil === 'none' ? 'gold' : style.foil])
}

export function rectangle(x: number, y: number, w: number, h: number, r = 0): Path2D {
  const p = new Path2D()
  p.roundRect(x, y, w, h, r)
  return p
}

export function oval(x: number, y: number, rx: number, ry = rx): Path2D {
  const p = new Path2D()
  p.ellipse(x, y, rx, ry, 0, 0, turn)
  return p
}

export function star(x: number, y: number, r: number): Path2D {
  const p = new Path2D()
  p.moveTo(x, y - r)
  const a = r * 0.24
  p.quadraticCurveTo(x + a, y - a, x + r, y)
  p.quadraticCurveTo(x + a, y + a, x, y + r)
  p.quadraticCurveTo(x - a, y + a, x - r, y)
  p.quadraticCurveTo(x - a, y - a, x, y - r)
  return p
}

export function fill(g: Context, path: Path2D, color: Paint, x = 0, y = 0): void {
  g.save()
  g.translate(x, y)
  g.fillStyle = color
  g.fill(path, 'evenodd')
  g.restore()
}

export function line(g: Context, path: Path2D, width: number, color: Paint, x = 0, y = 0): void {
  g.save()
  g.translate(x, y)
  g.strokeStyle = color
  g.lineWidth = width
  g.stroke(path)
  g.restore()
}

/** Canvas shadow offsets use device pixels, even when the drawing uses a local scale. */
export function shadow(g: Context, path: Path2D, color: string, blur: number, x: number, y: number, paint: Paint): void {
  const { c, d } = g.getTransform()
  const scale = Math.hypot(c, d)
  g.save()
  g.shadowColor = color
  g.shadowBlur = scale * blur
  g.shadowOffsetX = scale * x
  g.shadowOffsetY = scale * y
  fill(g, path, paint)
  g.restore()
}

/** Segmented reflections give the rounded wire a polished, cylindrical profile. */
export function ring(g: Context, cx: number, cy: number, rx: number, ry: number, angle: number, t: number, from = 0, to = turn): void {
  g.save()
  g.translate(cx, cy)
  g.rotate(angle)
  function band(d: number, k: number, color: Paint): void {
    const p = new Path2D()
    p.ellipse(0, 0, rx + d * t, ry + d * t, 0, from, to)
    line(g, p, t * k, color)
  }
  band(0, 1.10, '#47586c')
  band(0, 1.01, conic(g, 0.15, 0, 0, chrome))
  band(0.24, 0.40, conic(g, 0.29, 0, 0, chrome))
  band(0, 0.19, '#e4eaf3d5')
  band(-0.26, 0.28, conic(g, 1.03, 0, 0, chrome))
  band(-0.35, 0.07, '#36475d7f')
  band(0.40, 0.07, '#fff')
  g.restore()
}
