import type { Context } from './drawing'
import type { Poster } from './settings'
import { fill, line, linear, oval, rad, rectangle, shadow, star } from './drawing'

const tones = {
  sakura: { wall: ['#fff2e4', '#f4dfdc', '#d6b5c8'], cloth: ['#c58191', '#e2acb0', '#f8c7c8', '#a86472'], ink: '#8d4658' },
  sky: { wall: ['#f9f2de', '#e4efe9', '#acc3d5'], cloth: ['#486581', '#7898ad', '#accad8', '#354a6a'], ink: '#294467' },
  oat: { wall: ['#faf0e7', '#e4ddca', '#b6bda9'], cloth: ['#85633f', '#b48f67', '#deb883', '#694b30'], ink: '#62452d' },
}

// Repeat a small, deterministic interlaced weave, independent of the preview DPR.
let textile: HTMLCanvasElement | undefined
export function canvasWeave(g: Context): CanvasPattern {
  if (!textile) {
    const tile = document.createElement('canvas')
    tile.width = tile.height = 96
    const ctx = tile.getContext('2d')!
    const pixels = ctx.createImageData(96, 96)
    let seed = 147
    for (let y = 0; y < 96; y++) {
      for (let x = 0; x < 96; x++) {
        seed = (Math.imul(seed, 1664525) + 1013904223) >>> 0
        const strand = ((x >> 2) + (y >> 2)) % 2 ? x : y
        const strength = [0.28, 0.17, 0.04, -0.14][strand % 4]! + (seed / 4294967296 - 0.5) * 0.29
        const i = (y * 96 + x) * 4
        pixels.data.fill(strength > 0 ? 255 : 0, i, i + 3)
        pixels.data[i + 3] = Math.abs(strength) * 184
      }
    }
    ctx.putImageData(pixels, 0, 0)
    textile = tile
  }
  return g.createPattern(textile, 'repeat')!
}

function stitches(g: Context, path: Path2D, width = 2.6): void {
  g.save()
  g.setLineDash([12, 7])
  line(g, path, width + 1, '#43251d52', 0, 1.5)
  line(g, path, width, '#fff8e9ce')
  g.restore()
}

function handle(g: Context, rise: number, colors: string[], weave: CanvasPattern, rear: boolean): void {
  const strap = new Path2D()
  strap.moveTo(-284, 72)
  strap.bezierCurveTo(-284, -rise * 0.93, -173, -rise, 0, -rise)
  strap.bezierCurveTo(201, -rise, 284, -rise * 0.84, 284, 72)
  const shading = linear(g, -295, 0, 310, 0, colors)
  g.save()
  g.shadowColor = '#34263352'
  g.shadowBlur = 19 * g.getTransform().a
  g.shadowOffsetY = 12 * g.getTransform().a
  line(g, strap, 108, colors[3]!)
  g.restore()
  line(g, strap, 103, shading)
  line(g, strap, 101, weave)
  line(g, strap, 90, '#3c132b27')
  line(g, strap, 87, '#ffead91a')
  if (!rear) {
    for (const x of [-284, 284]) {
      const tab = rectangle(x - 52, -20, 104, 229, 12)
      shadow(g, tab, '#5e3a3059', 13, 6, 6, linear(g, x - 52, 0, x + 52, 0, colors))
      fill(g, tab, weave)
      stitches(g, rectangle(x - 41, -13, 82, 209, 5))
      stitches(g, new Path2D(`M${x - 40} 188l80 -82h-80l80 82`))
    }
  }
  else {
    line(g, strap, 105, '#30223d42')
  }
}

function wovenLabel(g: Context, poster: Poster, ink: string, weave: CanvasPattern): void {
  const label = rectangle(-341, -57, 682, 114, 9)
  shadow(g, label, '#422b3144', 7, 3, 6, '#fff5e2')
  fill(g, label, weave)
  stitches(g, rectangle(-331, -47, 662, 94, 3), 2)
  fill(g, star(-281, 0, 23), ink)
  fill(g, star(-255, -15, 10), ink)
  g.textBaseline = 'middle'
  g.fillStyle = ink
  g.font = 'bold 39px "PingFang SC", "Microsoft YaHei", sans-serif'
  const title = poster.title.trim()
  const credit = poster.author.trim()
  if (!credit || !title) {
    fill(g, star(281, 0, 23), ink)
    fill(g, star(255, -15, 10), ink)
    g.textAlign = 'center'
    g.fillText(title || credit, 0, 2, 455)
    return
  }
  const stacked = g.measureText(title).width > 325 || Array.from(credit).length > 17
  g.fillText(title, -221, stacked ? -15 : 2, stacked ? 513 : 251)
  g.textAlign = stacked ? 'left' : 'right'
  g.font = '500 24px "PingFang SC", "Microsoft YaHei", sans-serif'
  g.fillText(credit, stacked ? -221 : 293, stacked ? 22 : 3, stacked ? 513 : 232)
}

/** Draw the tote behind the design. The short webbing loop is sewn over the ring in a second pass. */
export function drawBag(g: Context, h: number, poster: Poster): void {
  const { wall, cloth, ink } = tones[poster.palette]
  const weave = canvasWeave(g)
  g.fillStyle = linear(g, 0, 0, 1110, h, wall)
  g.fillRect(0, 0, 1200, h)
  g.save()
  g.translate(556, h * 0.257)
  g.scale(0.97, 1)
  g.rotate(rad(-6))
  g.lineJoin = 'round'
  g.lineCap = 'round'
  const height = h * 0.685
  const body = new Path2D(`M-539 0 Q0 36 539 0 L510 ${height - 65}
    Q506 ${height} 442 ${height} L-434 ${height} Q-515 ${height} -515 ${height - 78} Z`)
  g.save()
  g.translate(-39, -24)
  handle(g, h * 0.179, [...cloth].reverse(), weave, true)
  g.restore()
  fill(g, oval(0, 0, 539, 39), linear(g, 0, -39, 0, 30, [ink, '#312634', '#93817c']))
  const canvas = linear(g, -546, 0, 535, 0, [
    [0, '#cdb9a5'],
    [0.04, '#f5e5d4'],
    [0.13, '#fbf1df'],
    [0.35, '#eee2cf'],
    [0.6, '#faf5ea'],
    [0.83, '#eee3d3'],
    [0.93, '#e2d6c4'],
    [1, '#b9a598'],
  ])
  shadow(g, body, '#48303761', 53, 33, 46, canvas)
  shadow(g, body, '#4727342e', 11, 7, 8, canvas)
  fill(g, body, weave)
  g.save()
  g.clip(body)
  const hem = new Path2D('M-556 -30H550V81Q60 125 -556 82Z')
  shadow(g, hem, '#56453c5c', 10, 0, 7, canvas)
  fill(g, hem, weave)
  stitches(g, new Path2D('M-550 13 Q0 51 550 13 M-550 69 Q0 110 550 68'))
  // The coloured gusset curves up at each lower corner.
  g.save()
  g.translate(0, height)
  const foot = new Path2D('M-562 -229 Q0 -206 562 -229 V75 H-562 Z')
  shadow(g, foot, '#62473545', 10, 0, -4, linear(g, -520, 0, 520, 0, cloth))
  fill(g, foot, weave)
  stitches(g, new Path2D('M-550 -213Q0 -191 550 -213 M-520 -34 Q0 -19 520 -34'))
  g.restore()
  for (const side of [-1, 1]) {
    g.save()
    g.scale(side, 1)
    const seam = new Path2D(`M511 -21 L475 ${height}`)
    line(g, seam, 18, '#613c2415')
    line(g, seam, 4, '#67381632')
    stitches(g, seam)
    g.restore()
  }
  if (poster.title.trim() || poster.author.trim()) {
    g.save()
    g.translate(0, height - 117)
    wovenLabel(g, poster, ink, weave)
    g.restore()
  }
  g.restore()
  handle(g, h * 0.18, cloth, weave, false)
  g.restore()
}

/** Attach to the moving ring, never to a fixed point in the exported image. */
export function sewLoop(g: Context, h: number, poster: Poster, anchor: DOMPoint): void {
  const colors = tones[poster.palette].cloth
  g.save()
  g.translate(anchor.x, anchor.y)
  g.rotate(rad(-6))
  const length = Math.max(63, anchor.y - h * 0.257 - (556 - anchor.x) * 0.105 - 24)
  const tab = rectangle(-38, -length, 76, length + 16, 13)
  shadow(g, tab, '#37233162', 9, 4, 6, linear(g, -38, 0, 38, 0, colors))
  fill(g, tab, canvasWeave(g))
  stitches(g, rectangle(-29, -length + 8, 58, length - 7, 7))
  fill(g, oval(0, -length + 30, 13), linear(g, -10, -length + 17, 10, -length + 43, ['#77573d', '#fcf6d3', '#b28956', '#654732']))
  g.restore()
}
