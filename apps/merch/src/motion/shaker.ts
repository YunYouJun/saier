import type { Context } from '../showcase/drawing'
import type { Styling } from '../showcase/settings'
import type { Pose } from './model'
import type { Paper } from './paper'
import type { BeadSpec, BeadState } from './shakerPhysics'
import { fill, line, linear, oval, rectangle, star } from '../showcase/drawing'
import { clamp, seconds } from './model'
import { cast, label } from './paper'
import {
  heartBottom,
  heartCenterY,
  heartScale,
  heartTop,
  heartWall,
  restBeads,
  shakerBeads,
  ShakerSim,
  shakerSway,
  simulateShakerAtTime,
  tiltGain,
} from './shakerPhysics'

/** Studio light from the upper left, in world space. */
const light = [-0.55, -0.835] as const
const turn = Math.PI * 2

/** Pixels per normalized shaker unit, so the heart fills the frame for every poster shape. */
export function shakerUnit(paper: Paper): number {
  return Math.min(paper.width, paper.height * 0.75) * 2.2
}

/** Vertical position of the heart's pivot, slightly above the middle to leave room for its shadow. */
function pivot(paper: Paper): number {
  return -paper.height * 0.04
}

/** The exact SDF heart, optionally inset by `inset` heart units, in pixels around the pivot. */
export function heartOutline(unit: number, inset = 0): Path2D {
  const S = heartScale * unit
  const r = Math.SQRT2 / 4 - inset
  const end = Math.acos(clamp(-0.25 / r, -1, 1))
  const y = (hy: number): number => ((0.14 - hy) * heartScale - heartCenterY) * unit
  const p = new Path2D()
  p.moveTo(0, y(inset * Math.SQRT2))
  p.lineTo((0.5 - inset / Math.SQRT2) * S, y(0.5 + inset / Math.SQRT2))
  p.arc(0.25 * S, y(0.75), r * S, Math.PI / 4, -end, true)
  p.arc(-0.25 * S, y(0.75), r * S, Math.PI + end, Math.PI * 3 / 4, true)
  p.closePath()
  return p
}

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

function capsulePath(spec: BeadSpec, unit: number): Path2D {
  const r = spec.radius * unit
  const h = spec.half * unit
  return rectangle(-h - r, -r, 2 * (h + r), 2 * r, r)
}

function starPath(r: number, inner = 0.5): Path2D {
  const p = new Path2D()
  for (let i = 0; i < 10; i++) {
    const a = -Math.PI / 2 + i * Math.PI / 5
    const k = i % 2 ? r * inner : r
    if (i)
      p.lineTo(Math.cos(a) * k, Math.sin(a) * k)
    else
      p.moveTo(Math.cos(a) * k, Math.sin(a) * k)
  }
  p.closePath()
  return p
}

function miniHeart(r: number): Path2D {
  const p = new Path2D()
  p.moveTo(0, r * 0.92)
  p.bezierCurveTo(-r * 0.35, r * 0.6, -r * 1.15, r * 0.15, -r * 1.05, -r * 0.38)
  p.bezierCurveTo(-r * 0.96, -r * 0.92, -r * 0.24, -r * 1.06, 0, -r * 0.5)
  p.bezierCurveTo(r * 0.24, -r * 1.06, r * 0.96, -r * 0.92, r * 1.05, -r * 0.38)
  p.bezierCurveTo(r * 1.15, r * 0.15, r * 0.35, r * 0.6, 0, r * 0.92)
  p.closePath()
  return p
}

function silhouette(spec: BeadSpec, unit: number): Path2D {
  const r = spec.radius * unit
  if (spec.kind === 'capsule')
    return capsulePath(spec, unit)
  if (spec.kind === 'star')
    return starPath(r * 1.22, 0.52)
  if (spec.kind === 'heart')
    return miniHeart(r * 1.02)
  return oval(0, 0, r)
}

/** Blurred, tinted silhouettes, rendered once and stamped under each bead. */
function shadowSprites(paper: Paper, unit: number): { canvas: HTMLCanvasElement, size: number }[] {
  return shakerBeads.map((spec) => {
    const size = (spec.radius + spec.half) * unit * 2 + 18
    const g = paper.layer(size, size)
    g.translate(size / 2 - 1000, size / 2)
    cast(g, 3.4, 1000, 0, hex(spec.kind === 'pearl' || spec.kind === 'tablet' ? '#6b4a5a' : spec.colors[1], 0.42))
    fill(g, silhouette(spec, unit), '#000')
    return { canvas: g.canvas, size }
  })
}

function drawCapsule(g: Context, spec: BeadSpec, body: Path2D, unit: number, lx: number, ly: number): void {
  const r = spec.radius * unit
  const h = spec.half * unit
  const [ink] = spec.colors
  fill(g, body, linear(g, 0, -r, 0, r, ['#fffdf7', spec.colors[1], '#e6dccb']))
  g.save()
  g.clip(body)
  fill(g, rectangle(-h - r - 1, -r - 1, h + r + 1, 2 * r + 2), linear(g, 0, -r, 0, r, [hex(ink, 0.72), ink, ink]))
  // The coloured cap overlaps the body: a fine ridge where the halves meet.
  fill(g, rectangle(-1.1, -r, 1.4, 2 * r), '#00000024')
  fill(g, rectangle(0.3, -r, 0.7, 2 * r), '#ffffff8a')
  // Cylinder shading follows the world light across the rolling capsule.
  fill(g, body, linear(g, lx * h * 0.3, ly * r, -lx * h * 0.3, -ly * r, [
    [0, '#ffffff80'],
    [0.32, '#ffffff10'],
    [0.62, '#00000000'],
    [1, '#2a1a3045'],
  ]))
  g.restore()
  const streak = rectangle(-h * 0.85 + lx * h * 0.2, ly * r * 0.52 - r * 0.17, h * 1.7, r * 0.34, r * 0.17)
  fill(g, streak, '#ffffffd8')
  fill(g, oval(lx * h * 0.75, ly * r * 0.5, r * 0.16), '#fff')
  line(g, body, 0.55, '#3a243a2e')
}

function drawTablet(g: Context, spec: BeadSpec, body: Path2D, unit: number, lx: number, ly: number): void {
  const r = spec.radius * unit
  const [ink, rim] = spec.colors
  const face = g.createRadialGradient(lx * r * 0.4, ly * r * 0.4, r * 0.1, 0, 0, r)
  face.addColorStop(0, '#fffefb')
  face.addColorStop(0.55, ink)
  face.addColorStop(1, rim)
  fill(g, body, face)
  // Bevelled shoulder: lit on the light side, shaded opposite.
  line(g, oval(0, 0, r * 0.8), r * 0.13, linear(g, lx * r, ly * r, -lx * r, -ly * r, ['#ffffffb0', '#ffffff10', '#0000001c']))
  // The score groove turns with the tablet.
  fill(g, rectangle(-r * 0.66, -r * 0.07, r * 1.32, r * 0.14, r * 0.07), hex(rim, 0.9))
  fill(g, rectangle(-r * 0.62, r * 0.05, r * 1.24, r * 0.05, r * 0.03), '#ffffff90')
}

function drawPearl(g: Context, spec: BeadSpec, ball: Path2D, unit: number, lx: number, ly: number): void {
  const r = spec.radius * unit
  const [ink, deep] = spec.colors
  const sphere = g.createRadialGradient(lx * r * 0.45, ly * r * 0.45, r * 0.05, 0, 0, r * 1.05)
  sphere.addColorStop(0, '#ffffff')
  sphere.addColorStop(0.32, ink)
  sphere.addColorStop(0.82, deep)
  sphere.addColorStop(1, hex(deep, 0.92))
  fill(g, ball, sphere)
  // Nacre: a faint pink-aqua iridescence rolls over the shoulder.
  fill(g, ball, linear(g, -r, r, r, -r, ['#ffc6e000', '#ffc6e04a', '#bff3ff40', '#e5d4ff38', '#fff0']))
  // Bounce light from the artwork below.
  line(g, oval(-lx * r * 0.08, -ly * r * 0.08, r * 0.82), r * 0.12, linear(g, lx * r, ly * r, -lx * r, -ly * r, ['#fff0', '#fff0', '#ffffff66']))
  fill(g, oval(lx * r * 0.42, ly * r * 0.42, r * 0.22, r * 0.15), '#fffffff0')
}

function drawStar(g: Context, spec: BeadSpec, body: Path2D, unit: number, lx: number, ly: number): void {
  const r = spec.radius * unit * 1.22
  const [ink, deep] = spec.colors
  fill(g, body, linear(g, lx * r, ly * r, -lx * r, -ly * r, ['#fffbe8', ink, deep]))
  // Ten facets, alternately catching and turning away from the light.
  for (let i = 0; i < 10; i++) {
    const a = -Math.PI / 2 + i * Math.PI / 5
    const b = a + Math.PI / 5
    const ka = i % 2 ? r * 0.52 : r
    const kb = i % 2 ? r : r * 0.52
    const facet = new Path2D()
    facet.moveTo(0, 0)
    facet.lineTo(Math.cos(a) * ka, Math.sin(a) * ka)
    facet.lineTo(Math.cos(b) * kb, Math.sin(b) * kb)
    facet.closePath()
    const mid = a + Math.PI / 10
    const lit = Math.cos(mid) * lx + Math.sin(mid) * ly
    fill(g, facet, lit > 0 ? hex('#ffffff', 0.12 + 0.3 * lit) : hex('#3b1d10', -0.16 * lit))
  }
  line(g, body, 0.7, hex(deep, 0.75))
  fill(g, star(lx * r * 0.3, ly * r * 0.3, r * 0.32), '#fff')
}

function drawHeart(g: Context, spec: BeadSpec, body: Path2D, unit: number, lx: number, ly: number): void {
  const r = spec.radius * unit * 1.02
  const [ink, deep] = spec.colors
  // Translucent resin: the artwork glows through the plump middle.
  fill(g, body, hex(ink, 0.7))
  const glow = g.createRadialGradient(-lx * r * 0.2, -ly * r * 0.2 + r * 0.1, r * 0.1, 0, 0, r * 1.1)
  glow.addColorStop(0, '#ffe7d890')
  glow.addColorStop(0.6, hex(ink, 0.25))
  glow.addColorStop(1, hex(deep, 0.85))
  fill(g, body, glow)
  line(g, body, 0.9, hex(deep, 0.8))
  fill(g, oval(-r * 0.45 + lx * r * 0.15, -r * 0.4 + ly * r * 0.15, r * 0.24, r * 0.15), '#ffffffe8')
  line(g, new Path2D(`M${r * 0.55} ${r * 0.05}Q${r * 0.4} ${r * 0.45} ${r * 0.05} ${r * 0.65}`), 0.9, '#ffffff9a')
}

function drawBead(g: Context, spec: BeadSpec, body: Path2D, b: BeadState, unit: number, theta: number): void {
  const phi = theta + b.angle
  const lx = light[0] * Math.cos(phi) + light[1] * Math.sin(phi)
  const ly = -light[0] * Math.sin(phi) + light[1] * Math.cos(phi)
  g.save()
  g.translate(b.x * unit, (b.y - heartCenterY) * unit)
  g.rotate(b.angle)
  if (spec.kind === 'capsule')
    drawCapsule(g, spec, body, unit, lx, ly)
  else if (spec.kind === 'tablet')
    drawTablet(g, spec, body, unit, lx, ly)
  else if (spec.kind === 'pearl')
    drawPearl(g, spec, body, unit, lx, ly)
  else if (spec.kind === 'star')
    drawStar(g, spec, body, unit, lx, ly)
  else
    drawHeart(g, spec, body, unit, lx, ly)
  g.restore()
}

/** Tinted acrylic shell, the recessed cavity wall and the static glass veins, in heart space. */
function shellLayers(paper: Paper, unit: number, style: Styling) {
  const { color: c } = paper
  const width = ((0.25 + Math.SQRT2 / 4) * 2 * heartScale + 0.06) * unit
  const height = (heartBottom - heartTop + 0.06) * unit
  const outer = heartOutline(unit)
  const cavity = heartOutline(unit, heartWall)
  const back = paper.layer(width, height)
  back.translate(width / 2, height / 2)
  const S = heartScale * unit
  const top = (heartTop - heartCenterY) * unit
  const bottom = (heartBottom - heartCenterY) * unit
  // Slab depth: the far face of the acrylic peeks out below and to the right.
  fill(back, outer, hex(c.accent, 0.26), 0.012 * S, 0.022 * S)
  line(back, outer, 1.2, hex(c.accent, 0.4), 0.012 * S, 0.022 * S)
  fill(back, outer, linear(back, -0.6 * S, top, 0.6 * S, bottom, [hex(c.tint, 0.75), hex(c.edge, 0.55), hex(c.accent, 0.45)]))
  // The acrylic wall: thicker tint, lit along the upper left.
  const wall = new Path2D()
  wall.addPath(outer)
  wall.addPath(cavity)
  fill(back, wall, linear(back, -0.5 * S, top, 0.5 * S, bottom, [hex('#ffffff', 0.7), hex(c.edge, 0.75), hex(c.accent, 0.8)]))
  const recess = paper.layer(width, height)
  recess.translate(width / 2, height / 2)
  const glass = paper.layer(width, height)
  glass.translate(width / 2, height / 2)
  const gloss = style.finish === 'matte' ? 0.55 : 0.75 + style.gloss / 400
  // Recessed cavity: the wall casts a soft inner shadow over the mounted artwork.
  recess.save()
  recess.clip(cavity)
  const ring = new Path2D()
  ring.rect(-width, -height, width * 2, height * 2)
  ring.addPath(cavity)
  cast(recess, 7, 1.5, 3, hex(c.ink, 0.42))
  fill(recess, ring, hex(c.edge, 0.6))
  recess.restore()
  line(recess, cavity, 1.1, hex(c.accent, 0.55))
  line(recess, heartOutline(unit, heartWall - 0.006), 0.7, '#ffffffb0')
  const g = glass
  g.save()
  g.clip(outer)
  // Fresnel: the curved glass brightens towards its silhouette.
  line(g, outer, 0.05 * S, hex('#ffffff', 0.16 * gloss))
  line(g, outer, 0.022 * S, hex('#ffffff', 0.3 * gloss))
  // Internal heart veins echo the outline, catching light only on the upper shoulders.
  g.lineCap = 'round'
  for (const [inset, alpha, dash] of [[0.075, 0.62, [0.5 * S, 0.24 * S, 0.12 * S, 2 * S]], [0.15, 0.42, [0.28 * S, 0.5 * S, 0.06 * S, 2 * S]]] as const) {
    g.save()
    g.setLineDash(dash)
    g.lineDashOffset = -0.95 * S
    line(g, heartOutline(unit, inset), 1.35, hex('#ffffff', alpha * gloss))
    g.restore()
  }
  g.restore()
  // Crisp outer rim with the warm tint of the acrylic edge.
  line(g, outer, 2.4, linear(g, -0.6 * S, top, 0.6 * S, bottom, ['#ffffff', hex(c.edge, 0.95), hex(c.accent, 0.9), hex(c.edge, 0.95)]))
  line(g, outer, 0.8, '#ffffffc0')
  line(g, heartOutline(unit, 0.012), 0.6, hex('#ffffff', 0.55 * gloss))
  // Pre-bake the drop shadow into the back layer so dragging never runs a per-frame blur.
  let bakedBack = back.canvas
  let backWidth = width
  let backHeight = height
  if (style.shadow) {
    const pad = 36
    backWidth = width + pad * 2
    backHeight = height + pad * 2
    const shadowed = paper.layer(backWidth, backHeight)
    cast(shadowed, 16, 6, 12, hex(c.ink, 0.2))
    shadowed.drawImage(back.canvas, pad, pad)
    shadowed.shadowColor = 'transparent'
    shadowed.drawImage(back.canvas, pad, pad)
    bakedBack = shadowed.canvas
  }
  return { back: bakedBack, backWidth, backHeight, recess: recess.canvas, glass: glass.canvas, width, height, outer, cavity }
}

/** Mount the printed sticker on a soft paper insert, larger than the cavity for parallax. */
function artLayer(paper: Paper, skin: HTMLCanvasElement, unit: number) {
  const { color: c } = paper
  const width = 0.36 * unit
  const height = 0.34 * unit
  const g = paper.layer(width, height)
  g.translate(width / 2, height / 2)
  fill(g, rectangle(-width / 2, -height / 2, width, height), linear(g, 0, -height / 2, 0, height / 2, ['#fffdf8', c.wash, hex(c.tint, 0.9)]))
  fill(g, rectangle(-width / 2, -height / 2, width, height), paper.grain)
  for (let i = 0; i < 7; i++) {
    const a = i * 2.39996
    const d = 0.05 * unit + (i % 3) * 0.022 * unit
    fill(g, star(Math.cos(a) * d * 1.3, Math.sin(a) * d - 0.02 * unit, 2.6 + (i % 2) * 1.6), hex(c.edge, 0.45))
  }
  const size = 0.165 * unit * 300 / 213
  g.drawImage(skin, -size / 2, -size / 2 - 0.035 * unit, size, size)
  return { canvas: g.canvas, width, height }
}

/** The Crystal Heart Shaker: tilt the charm and the beads tumble over the mounted artwork. */
export function createShaker(paper: Paper, skin: HTMLCanvasElement, style: Styling): (g: Context, pose: Pose) => void {
  const { color: c } = paper
  const unit = shakerUnit(paper)
  const S = heartScale * unit
  const shell = shellLayers(paper, unit, style)
  const art = artLayer(paper, skin, unit)
  const beadPaths = shakerBeads.map(spec => silhouette(spec, unit))
  const sprites = style.shadow ? shadowSprites(paper, unit) : []
  const centre = pivot(paper)
  const floor = (heartBottom - heartCenterY) * unit + centre + paper.height * 0.09
  const live = new ShakerSim(restBeads(), false)
  let clock: number | undefined

  function beads(pose: Pose): BeadState[] {
    if (pose.time > 0) {
      const frame = simulateShakerAtTime(pose.time)
      live.beads.splice(0, live.beads.length, ...frame.beads)
      live.step(0, pose.amount)
      clock = undefined
      return frame.beads
    }
    // Hand-driven preview runs the same solver on the wall clock.
    const now = performance.now()
    live.step(clock === undefined ? 0 : clamp((now - clock) / 1000, 0, 0.05), pose.amount)
    clock = now
    return live.beads
  }

  return (g, pose) => {
    const state = beads(pose)
    const theta = pose.amount * tiltGain
    const sway = pose.amount * shakerSway * unit
    const float = Math.sin(turn * pose.time / seconds) * 2.2
    // Floating contact shadow: drifts with the sway and widens as the heart leans.
    g.save()
    g.translate(sway * 0.8 + theta * 18, floor)
    g.scale(1, 0.17)
    const spread = (0.26 + 0.05 * Math.abs(pose.amount)) * unit
    const umbra = g.createRadialGradient(0, 0, 0, 0, 0, spread)
    umbra.addColorStop(0, hex(c.ink, 0.2))
    umbra.addColorStop(0.45, hex(c.ink, 0.08))
    umbra.addColorStop(1, hex(c.ink, 0))
    fill(g, oval(0, 0, spread), umbra)
    const caustic = g.createRadialGradient(spread * 0.18, -spread * 0.05, 0, spread * 0.18, -spread * 0.05, spread * 0.42)
    caustic.addColorStop(0, hex(c.edge, 0.38))
    caustic.addColorStop(1, hex(c.edge, 0))
    fill(g, oval(spread * 0.18, -spread * 0.05, spread * 0.42), caustic)
    g.restore()

    g.save()
    g.translate(sway, centre + float)
    g.rotate(theta)
    g.drawImage(shell.back, -shell.backWidth / 2, -shell.backHeight / 2, shell.backWidth, shell.backHeight)
    g.save()
    g.clip(shell.cavity)
    // The insert sits deeper than the beads, so it lags the tilt slightly.
    g.drawImage(art.canvas, -art.width / 2 - pose.amount * 0.009 * unit, -art.height / 2 + Math.abs(pose.amount) * 0.003 * unit, art.width, art.height)
    // Soft coloured shadows land on the artwork, offset along the world light.
    const ox = (Math.cos(theta) * 2.2 + Math.sin(theta) * 4.2) * unit / 940
    const oy = (-Math.sin(theta) * 2.2 + Math.cos(theta) * 4.2) * unit / 940
    sprites.forEach(({ canvas, size }, i) => {
      const b = state[i]
      g.save()
      g.translate(b.x * unit + ox * 1.3, (b.y - heartCenterY) * unit + oy * 1.3)
      g.rotate(b.angle)
      g.drawImage(canvas, -size / 2, -size / 2, size, size)
      g.restore()
    })
    g.restore()
    g.drawImage(shell.recess, -shell.width / 2, -shell.height / 2, shell.width, shell.height)
    state.forEach((b, i) => drawBead(g, shakerBeads[i], beadPaths[i], b, unit, theta))
    g.drawImage(shell.glass, -shell.width / 2, -shell.height / 2, shell.width, shell.height)
    // Front dome: a studio softbox ribbon stays put in the world while the heart turns.
    g.save()
    g.clip(shell.outer)
    fill(g, shell.outer, linear(g, -0.6 * S, -0.9 * S, 0.5 * S, 0.3 * S, ['#ffffff3a', '#ffffff08', hex(c.accent, 0.06)]))
    g.rotate(-theta)
    g.translate(-sway * 0.12, 0)
    const gloss = style.finish === 'matte' ? 0.45 : 0.6 + style.gloss / 250
    g.lineCap = 'round'
    const ribbon = new Path2D()
    ribbon.moveTo(-0.5 * S, 0.06 * S)
    ribbon.bezierCurveTo(-0.52 * S, -0.22 * S, -0.36 * S, -0.42 * S, -0.12 * S, -0.48 * S)
    line(g, ribbon, 0.075 * S, linear(g, -0.5 * S, 0.1 * S, -0.1 * S, -0.5 * S, [hex('#ffffff', 0), hex('#ffffff', 0.62 * gloss), hex('#ffffff', 0.85 * gloss), hex('#ffffff', 0.1)]))
    line(g, ribbon, 0.018 * S, hex('#ffffff', 0.7 * gloss), 0.06 * S, 0.035 * S)
    const second = new Path2D()
    second.moveTo(0.36 * S, -0.44 * S)
    second.quadraticCurveTo(0.5 * S, -0.36 * S, 0.52 * S, -0.2 * S)
    line(g, second, 0.03 * S, hex('#ffffff', 0.6 * gloss))
    fill(g, star(0.3 * S, -0.5 * S, 0.06 * S), hex('#ffffff', 0.9 * gloss))
    fill(g, oval(0.16 * S, 0.3 * S, 0.05 * S, 0.018 * S), hex('#ffffff', 0.32 * gloss))
    g.restore()
    g.restore()
  }
}
