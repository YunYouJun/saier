import type { PrintTemplateSpec } from './printTemplate'

/** Physical stock and cut of the preview. */
export type PrintPresetId = 'badge_58_circle' | 'badge_57x52_heart' | 'book_b5_cover_spread' | 'acrylic_standee_15cm'
/** Surface treatment applied independently of the ink proof. */
export type PrintCraftFinish = 'glossy' | 'foil' | 'glitter' | 'holo'

/** Live image source supported by the WebGL2 PBR texture uploader. */
export type PrintMockupArtworkSource = HTMLCanvasElement | HTMLImageElement | ImageBitmap

/** Angles in radians, yaw about Y followed by pitch about X. */
export interface PrintMockup3DRenderParams {
  preset: PrintPresetId
  finish: PrintCraftFinish
  yaw: number
  pitch: number
  spineMm: number
  softProof: boolean
  isDark: boolean
  timeSec: number
  /** Optional live canvas/bitmap artwork replacing the built-in demo illustration. */
  artworkSource?: PrintMockupArtworkSource | null
  /** Optional dedicated grayscale/alpha mask indicating metallic foil / holo regions. */
  foilMaskSource?: PrintMockupArtworkSource | null
  /** Caller-incremented revision key so updated canvas pixels trigger texture re-upload. */
  artworkVersion?: number
}

/** Caller controls the frame clock and CSS sizing. */
export interface PrintMockup3DRenderer {
  render: (params: PrintMockup3DRenderParams) => void
  resize: (widthCss: number, heightCss: number, dpr: number) => void
  capturePngDataUrl: () => string | null
  dispose: () => void
}

/** Maps any built-in print template spec to its closest real-time 3D mockup preset. */
export function resolvePrintMockupPreset(template: PrintTemplateSpec | null | undefined): PrintPresetId {
  if (!template)
    return 'badge_58_circle'
  if (template.shape === 'heart' || template.id.includes('heart'))
    return 'badge_57x52_heart'
  if (template.category === 'acrylic' || template.id.includes('standee') || template.id.includes('acrylic'))
    return 'acrylic_standee_15cm'
  if (template.category === 'book' || (template.spine_width_mm ?? 0) > 0 || template.id.includes('book') || template.id.includes('cover'))
    return 'book_b5_cover_spread'
  return 'badge_58_circle'
}

type Vec = [number, number, number]
type Pair = [number, number]
const { sin, cos, PI, sqrt } = Math
const tau = PI * 2
const book = 'book_b5_cover_spread'
const stand = 'acrylic_standee_15cm'
const heart = 'badge_57x52_heart'
const stride = 9

function cross([x, y, z]: Vec, [a, b, c]: Vec): Vec {
  return [y * c - z * b, z * a - x * c, x * b - y * a]
}

function unit([x, y, z]: Vec): Vec {
  const l = Math.hypot(x, y, z) || 1
  return [x / l, y / l, z / l]
}

function diff(a: Vec, b: Vec): Vec {
  return [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

// A finite tangent at both cusps keeps the rolled lip smooth.
function contour(t: number, romantic: boolean): Pair {
  const s = -sin(t)
  return romantic ? [s * (0.27 + 0.73 * s * s), (13 * cos(t) - 5 * cos(2 * t) - 2 * cos(3 * t) - cos(4 * t) + 2.5) / 16] : [s, cos(t)]
}

function spreadWidth(mm: number): number {
  return mm / (364 + mm)
}

class Mesh {
  vertices: number[] = []
  indices: number[] = []
  glassStart = -1

  private samePosition(a: number, b: number): boolean {
    const p = this.vertices
    return p[a * stride] === p[b * stride] && p[a * stride + 1] === p[b * stride + 1] && p[a * stride + 2] === p[b * stride + 2]
  }

  // Signed parametric partials give smooth normals independent of tessellation.
  grid(mat: number, cols: number, rows: number, point: (u: number, v: number) => Vec, uv: (p: Vec, u: number, v: number) => Pair = ([x, y]) => [0.5 + x / 2, 0.5 + y / 2], normal?: (u: number, v: number) => Vec): void {
    const start = this.vertices.length / stride
    const h = 0.00001
    for (let j = 0; j <= rows; j++) {
      for (let i = 0; i <= cols; i++) {
        const u = i / cols
        const v = j / rows
        const p = point(u, v)
        const n = normal?.(u, v) ?? cross(diff(point(u + h, v), point(u - h, v)), diff(point(u, v + h), point(u, v - h)))
        this.vertices.push(...p, ...unit(n), ...uv(p, u, v), mat)
        if (i && j) {
          const k = start + j * (cols + 1) + i
          // A collapsed boundary (e.g. a pole) needs only one triangle.
          if (!this.samePosition(k - cols - 1, k))
            this.indices.push(k - cols - 2, k - cols - 1, k)
          if (!this.samePosition(k - cols - 2, k - 1))
            this.indices.push(k - cols - 2, k, k - 1)
        }
      }
    }
  }

  wire(path: (t: number) => Vec, r: number, steps: number, axis: Vec): void {
    this.grid(2, 16, steps, (u, t) => {
      const p = path(t)
      const d = unit(diff(path(t + 0.0001), path(t - 0.0001)))
      const a = unit(cross(d, axis))
      const b = cross(d, a)
      return p.map((x, i) => x + r * (a[i]! * cos(tau * u) + b[i]! * sin(tau * u))) as Vec
    })
  }

  badge(romantic: boolean): void {
    const xy = (v: number) => contour(tau * v, romantic)
    const radius = 3.48
    const cap = (u: number, v: number): Vec => {
      const [x, y] = xy(v)
      const r = u * 0.965
      // Blend from a spherical centre to the die-cut profile only near the rim.
      const length2 = x * x + y * y
      const radial2 = r * r * (length2 + (1 - length2) * u ** 4)
      return [r * x, r * y, sqrt(radius ** 2 - radial2) - 3.31]
    }
    this.grid(0, 28, 192, cap, undefined, (u, v) => {
      if (!u)
        return [0, 0, 1]
      const h = 0.00001
      return cross(diff(cap(u + h, v), cap(u - h, v)), diff(cap(u, v + h), cap(u, v - h)))
    })
    const profile: Pair[] = [[0.965, cap(1, 0)[2]], [0.982, 0.026], [0.995, 0.012], [1, -0.012], [1, -0.063], [0.99, -0.087], [0.966, -0.1], [0.94, -0.096], [0.922, -0.077], [0.916, -0.048], [0.9, -0.039], [0.883, -0.057], [0.86, -0.061], [0.84, -0.046], [0.82, -0.034], [0.7, -0.026], [0.45, -0.016], [0.2, -0.011], [0, -0.01]]
    for (let i = 1; i < profile.length; i++) {
      const [r, z] = profile[i - 1]!
      const [s, w] = profile[i]!
      this.grid(1, 1, 192, (u, v) => {
        const [x, y] = xy(v)
        const q = r + (s - r) * u
        return [q * x, q * y, z + (w - z) * u]
      }, undefined, (u, v) => {
        if (!s && u)
          return [0, 0, -1]
        const k = i - 1 + u
        const [ra, za] = profile[Math.max(0, k - 1)]!
        const [rb, zb] = profile[Math.min(profile.length - 1, k + 1)]!
        const [x, y] = xy(v)
        const [a, b] = xy(v + 0.00001)
        const n = unit(cross([(rb - ra) * x, (rb - ra) * y, zb - za], [a - x, b - y, 0]))
        // Fade the die's cleft into the shallow, pressed centre of the back.
        if (romantic && k >= 14) {
          const q = profile[k]![0]
          const mix = Math.min(1, (0.82 - q) * 9)
          return [n[0] * (1 - mix) + 0.065 * q * x * mix, n[1] * (1 - mix) + 0.065 * q * y * mix, n[2] * (1 - mix) - mix]
        }
        return n
      })
    }
    const axis: Vec = [0, 1, 0]
    this.wire(t => [-0.56 + 1.18 * t, 0.085, -0.163 + 0.04 * t * t], 0.017, 28, axis)
    this.wire(t => [-0.56 - 0.067 * sin(5 * PI * t), 0.085 - 0.115 * t, -0.096 - 0.067 * cos(5 * PI * t)], 0.016, 96, axis)
    this.wire(t => [-0.56 + 1.09 * t, -0.03, -0.037 - 0.026 * sin(PI * t)], 0.018, 24, axis)
    this.wire(t => [0.54 + 0.057 * cos(t * PI), 0.085, -0.112 - 0.086 * sin(t * PI)], 0.026, 32, axis)
    for (const x of [-0.54, 0.54]) {
      this.wire(t => [x, 0.026, -0.008 - 0.066 * t], 0.092, 2, axis)
      this.grid(2, 1, 48, (u, v) => [x + 0.092 * u * cos(tau * v), 0.026 - 0.092 * u * sin(tau * v), -0.074], undefined, () => [0, 0, -1])
    }
    for (const x of [0.483, 0.597])
      this.wire(t => [x, 0.085, -0.024 - 0.088 * t], 0.026, 2, axis)
  }

  cover(mm: number): void {
    const w = 182 / 257
    const d = mm / 257
    const backEnd = (1 - spreadWidth(mm)) / 2
    for (const side of [-1, 1]) {
      this.grid(0, 160, 1, (u, v) => {
        const t = side > 0 ? u : 1 - u
        const groove = Math.min(0.0025, d * 0.05) * Math.exp(-(((t - 0.038) / 0.012) ** 2))
        return [w * (2 * t - 1), 2 * v - 1, side * (d - groove)]
      }, (_, u, v) => [backEnd * u + (side > 0 ? 1 - backEnd : 0), v])
      this.grid(3, 1, 1, (u, v) => [side * (2 * u - 1) * (w - 0.008), side * 0.994, d * 0.94 * (1 - 2 * v)])
      // Thin exposed returns above and below the inset page block.
      for (const end of [-1, 1]) {
        this.grid(0, 1, 1, (u, v) => [end * w * (2 * u - 1), end, side * d + d * 0.08 * (0.5 - v)], (_, u) => [side > 0 ? 1 - backEnd + backEnd * u : backEnd * (1 - u), end > 0 ? 1 : 0])
      }
      this.grid(0, 1, 1, (u, v) => [w, 2 * v - 1, side * d + d * 0.08 * (0.5 - u)], () => [side > 0 ? 1 : 0, 0])
    }
    this.grid(0, 40, 1, (u, v) => [-w - d * 0.58 * sin(PI * u), 2 * v - 1, -d * cos(PI * u)], (_, u, v) => [backEnd + u * (1 - 2 * backEnd), v])
    this.grid(3, 1, 1, (u, v) => [w - 0.008, 2 * v * 0.994 - 0.994, d * 0.94 * (1 - 2 * u)])
  }

  acrylic(): void {
    const edge = (t: number): Pair => {
      const a = t * tau
      return [0.608 * cos(a) * sqrt(1 + 0.78 * sin(a) ** 2), 0.932 * sin(a) * sqrt(1 + 0.94 * cos(a) ** 2)]
    }
    // Inscribed print layers use the same registration on both sides.
    for (const side of [-1, 1])
      this.grid(side < 0 ? 5 : 0, 1, 1, (u, v) => [0.56 * (2 * u - 1), 0.85 * (2 * v - 1) + 0.055, side * 0.02], (_, u, v) => [u, v])
    // Bridge the rectangular socket to the oval, leaving its mouth open.
    const slot = (v: number): Pair => {
      const x = cos(tau * v)
      const z = -sin(tau * v)
      const scale = 1 / Math.max(Math.abs(x), Math.abs(z))
      return [0.27 * x * scale, 0.049 * z * scale]
    }
    this.grid(1, 1, 128, (u, v) => {
      const [x, z] = slot(v)
      return [x, -0.905 + u * 0.027, z]
    })
    this.grid(1, 1, 1, (u, v) => [(u - 0.5) * 0.54, -0.905, (0.5 - v) * 0.098])
    this.glassStart = this.indices.length
    for (const base of [true, false]) {
      const h = base ? 0.062 : 0.034
      const profile: Pair[] = [[0, h], [0.976, h], [1, h - 0.014], [1, 0.014 - h], [0.976, -h], [0, -h]]
      for (let i = 1; i < profile.length; i++) {
        const [a, b] = profile[i - 1]!
        const [c, d] = profile[i]!
        this.grid(4, 1, 128, (u, v) => {
          const r = a + (c - a) * u
          const z = b + (d - b) * u
          const [x, y] = edge(v)
          if (base && i === 1) {
            const [sx, sz] = slot(v)
            return [sx * (1 - u) + 0.68 * r * cos(tau * v), z - 0.94, sz * (1 - u) - 0.39 * r * sin(tau * v)]
          }
          return base ? [0.68 * r * cos(tau * v), z - 0.94, -0.39 * r * sin(tau * v)] : [r * x, r * y + 0.04, z]
        }, undefined, a * c === 0 ? () => base ? [0, Math.sign(b), 0] : [0, 0, Math.sign(b)] : undefined)
      }
    }
  }
}
type Pen = CanvasRenderingContext2D
const ink = '#202044'
const sky = '#435389'
const rose = '#df7996'
const blush = '#f5bdc3'
const milk = '#fff2dc'
const gilt = '#eab86a'

function sheet(): Pen {
  const canvas = document.createElement('canvas')
  canvas.width = canvas.height = 1024
  const ctx = canvas.getContext('2d')
  if (!ctx)
    throw new Error('Missing print surface')
  ctx.lineJoin = 'round'
  ctx.lineCap = 'round'
  return ctx
}

function line(c: Pen, path: Path2D, color: string, width: number): void {
  c.strokeStyle = color
  c.lineWidth = width
  c.stroke(path)
}

function disk(x: number, y: number, r: number): Path2D {
  const p = new Path2D()
  p.arc(x, y, r, 0, tau)
  return p
}

function fill(c: Pen, path: Path2D, color: string): void {
  c.fillStyle = color
  c.fill(path)
}

function label(c: Pen, s: string, x: number, y: number, size: number, color: string, font = 'Georgia, serif'): void {
  c.textAlign = 'center'
  c.fillStyle = color
  c.font = `bold ${size}px ${font}`
  c.fillText(s, x, y)
}

function local(c: Pen, x: number, y: number, s: number, fn: () => void, angle = 0, sy = s): void {
  c.save()
  c.translate(x, y)
  c.rotate(angle)
  c.scale(s, sy)
  fn()
  c.restore()
}

const spark = 'M0 -29 Q3 -3 19 0 Q3 3 0 29 Q-3 3 -19 0 Q-3 -3 0 -29Z'

function blossom(c: Pen, x: number, y: number, r: number, color: string): void {
  for (let i = 0; i < 5; i++) {
    local(c, x, y, r / 48, () => {
      fill(c, new Path2D('M0 0 Q-24 -24 -6 -48 L0 -41 L6 -48 Q24 -24 0 0'), color)
      line(c, new Path2D('M0 0 L0 -23'), rose, 2)
    }, tau * i / 5)
  }
  fill(c, disk(x, y, r / 8), gilt)
}

// Original chibi illustrator. Shared by the acrylic cutout and the printed cameos.
function muse(c: Pen): void {
  function shape(d: string, color: string, w = 6): void {
    const p = new Path2D(d)
    fill(c, p, color)
    if (w)
      line(c, p, ink, w)
  }
  function pair(draw: () => void): void {
    for (const side of [-1, 1]) local(c, 0, 0, side, draw, 0, 1)
  }
  pair(() => {
    shape('M137 188 C375 58 297 445 415 523 Q383 531 348 494 Q417 700 232 739 Q315 660 254 540 Q273 624 212 657 Q253 430 139 333Z', ink)
    shape('M192 216 Q298 121 305 405 Q287 348 251 333 Q340 498 317 588 Q266 374 171 308Z', sky, 0)
    shape('M217 234 Q267 216 292 348 L260 303 L259 328Z', '#9e98c6', 0)
    shape('M143 220 Q109 145 220 102 L206 189 L284 179 Q255 256 170 263Z', rose)
    blossom(c, 197, 209, 38, milk)
    shape('M30 722 L132 717 L119 899 Q98 935 58 907Z', milk)
    shape('M53 839 L127 828 L125 864 Q196 908 147 927 L65 928Z', sky)
    shape('M67 855 L121 849 L120 869 L72 875Z', blush, 3)
  })
  shape('M-138 525 L-266 748 Q-244 800 -179 778 Q-131 835 -69 797 Q0 840 69 797 Q131 835 179 778 Q244 800 266 748 L138 525Z', milk)
  shape('M-123 517 L-257 727 Q0 835 257 727 L123 517Z', ink)
  pair(() => {
    shape('M57 557 L128 753 L187 736 L111 544Z', sky, 0)
    shape('M16 602 L36 751 L77 754Z', sky, 0)
    blossom(c, 155, 711, 24, blush)
    shape('M99 440 Q181 414 215 506 L275 578 Q267 646 194 641 L97 571Z', blush)
    shape('M204 583 L263 550 L282 580 L231 622Z', milk)
    fill(c, disk(252, 554, 32), '#ffddc3')
  })
  shape('M-126 416 L-138 619 Q0 693 138 619 L126 416Z', sky)
  shape('M-152 437 L0 583 L152 437Z', milk)
  shape('M-98 499 L0 533 L98 499 L75 589 L18 563 L57 659 L0 635 L-57 659 L-18 563 L-75 589Z', rose)
  fill(c, disk(0, 547, 23), gilt)
  shape('M-224 296 C-246 -20 246 -20 224 296 Q220 487 0 480 Q-220 487 -224 296Z', '#ffdfc9')
  pair(() => {
    fill(c, disk(152, 396, 24), blush)
    shape('M43 341 Q96 275 161 324 L187 305 L156 347 Q147 423 89 406 Q49 395 57 335Z', ink, 4)
    fill(c, disk(106, 366, 34), sky)
    fill(c, disk(106, 350, 26), ink)
    fill(c, disk(98, 385, 14), '#86d7e2')
    fill(c, disk(128, 341, 13), 'white')
    fill(c, disk(80, 370, 6), 'white')
    line(c, new Path2D('M63 293 Q108 267 142 290'), ink, 6)
  })
  shape('M-22 419 Q0 434 22 419 Q0 460 -22 419Z', rose, 4)
  shape('M-180 418 Q-320 109 -74 68 Q26 53 76 91 Q286 86 207 417 L172 288 Q90 279 57 193 Q28 295 -78 322 L-28 254 Q-70 304 -171 318Z', ink)
  shape('M-203 283 Q-232 131 -52 105 Q-112 127 -127 171 Q-67 114 24 119 Q-9 223 -101 263 L-59 201 Q-123 262 -178 274 L-158 227Z', sky, 0)
  shape('M72 129 Q210 113 205 285 Q110 228 72 129Z', sky, 0)
  shape('M-185 206 L-125 167 L-136 188 L-58 151 L-79 185 L-37 170 L-108 212 L-101 191Z', '#ada7d1', 0)
  shape('M-169 120 Q-125 15 10 40 Q145 31 178 146 Q17 71 -169 120Z', rose)
  shape('M-169 120 Q-54 55 178 146 Q126 180 30 128 Q-79 103 -169 120Z', blush)
  blossom(c, 154, 191, 49, milk)
  local(c, 261, 537, 1, () => {
    shape('M-9 146 L-10 -172 L10 -172 L8 146 L0 187Z', gilt, 5)
    shape('M0 -252 L18 -206 L55 -199 L24 -169 L34 -123 L0 -148 L-34 -123 L-24 -169 L-55 -199 L-18 -206Z', gilt)
    fill(c, new Path2D('M0 -219 L11 -191 L0 -171 L-11 -191Z'), milk)
  }, 0.23)
  fill(c, disk(250, 555, 19), '#ffdfc9')
}

function artwork(preset: PrintPresetId, proof: boolean, mm: number): Pen[] {
  const c = sheet()
  const mask = sheet()
  function stamp(p: Path2D, w = 0, color = gilt): void {
    for (const ctx of [c, mask]) {
      ctx.setTransform(c.getTransform())
      const paint = ctx === mask ? 'white' : color
      if (w)
        line(ctx, p, paint, w)
      else fill(ctx, p, paint)
    }
  }
  function knockOut(p: Path2D): void {
    mask.save()
    mask.setTransform(c.getTransform())
    mask.globalCompositeOperation = 'destination-out'
    fill(mask, p, 'white')
    mask.restore()
  }
  function star(x: number, y: number, s: number): void {
    local(c, x, y, s, () => stamp(new Path2D(spark)))
  }
  function seal(x: number, y: number, s: number, letter: string): void {
    local(c, x, y, s, () => {
      knockOut(disk(0, 0, 78))
      fill(c, disk(0, 0, 78), ink)
      stamp(disk(0, 0, 77), 9)
      stamp(disk(0, 0, 64), 2)
      for (let i = 0; i < 16; i++) stamp(disk(69 * cos(i * PI / 8), 69 * sin(i * PI / 8), 2))
      for (const ctx of [c, mask]) {
        ctx.setTransform(c.getTransform())
        label(ctx, letter, 0, 36, 111, ctx === mask ? 'white' : gilt)
      }
      star(39, -29, 0.53)
    }, -0.23)
  }
  function dots(x: number, y: number, w: number, h: number, color: string): void {
    for (let i = 0; i < w; i += 10) {
      for (let j = 0; j < h; j += 10) fill(c, disk(x + i, y + j + (i % 20) / 2, 2.8 * (1 - j / h)), color)
    }
  }
  if (preset === stand) {
    local(c, 512, 0, 1.14, () => muse(c), 0, 0.99)
    fill(c, new Path2D('M267 928 H757 L726 997 H298Z'), ink)
    label(c, 'SAIER · 15CM', 512, 978, 49, milk)
    star(325, 961, 0.62)
    star(699, 961, 0.62)
    star(512, 541, 0.84)
    star(857, 353, 1.09)
    const copy = sheet()
    copy.drawImage(c.canvas, 0, 0)
    c.globalCompositeOperation = 'destination-over'
    for (let i = 0; i < 32; i++) c.drawImage(copy.canvas, 12 * cos(tau * i / 32), 9 * sin(tau * i / 32))
    c.globalCompositeOperation = 'source-in'
    c.fillStyle = 'white'
    c.fillRect(0, 0, 1024, 1024)
    c.globalCompositeOperation = 'source-over'
    c.drawImage(copy.canvas, 0, 0)
  }
  else if (preset === book) {
    const bw = 512 * (1 - spreadWidth(mm))
    c.fillStyle = ink
    c.fillRect(0, 0, 1024, 1024)
    for (const front of [false, true]) {
      local(c, front ? 1024 - bw : 0, 0, bw / 724, () => {
        c.fillStyle = front ? milk : blush
        c.fillRect(0, 0, 724, 1024)
        for (const m of [23, 34]) {
          const frame = new Path2D()
          frame.rect(m, m, 724 - 2 * m, 1024 - 2 * m)
          stamp(frame, m === 23 ? 6 : 2)
        }
        label(c, '雲   絵   紙   上   展     ✦     S A I E R     2 0 2 7', 362, 79, 23, ink)
        if (front) {
          c.fillStyle = ink
          c.fillRect(54, 109, 616, 699)
          fill(c, disk(362, 457, 293), rose)
          dots(82, 230, 565, 470, blush)
          stamp(disk(362, 457, 277), 6)
          local(c, 348, 178, 0.64, () => muse(c))
          for (let i = 0; i < 12; i++) {
            const t = i * 2.4
            blossom(c, 362 + 266 * cos(t), 457 + 266 * sin(t), 24 + i % 3 * 12, i % 2 ? milk : blush)
          }
          label(c, '星 月 夜', 362, 185, 78, milk)
          star(112, 172, 1.4)
          star(602, 173, 1.4)
          label(c, 'SAIER', 276, 930, 127, ink)
          label(c, 'ILLUSTRATION  ANTHOLOGY    /    VOL. 01', 279, 968, 18, ink)
          seal(573, 879, 1.16, 'S')
        }
        else {
          label(c, '花 暦    /    COLLECTION', 362, 171, 41, ink)
          const titles = ['春 霞', '星 祭', '月 見', '初 雪']
          for (let i = 0; i < 4; i++) {
            local(c, 61 + i % 2 * 304, 215 + Math.floor(i / 2) * 284, 1, () => {
              c.fillStyle = [milk, ink, sky, milk][i]!
              c.fillRect(0, 0, 298, 278)
              dots(12, 12, 270, 208, rose)
              stamp(disk(149, 112, 89), 4)
              if (i === 1 || i === 2) {
                c.save()
                c.clip(disk(149, 112, 85))
                local(c, 149, 22, 0.36, () => muse(c))
                c.restore()
              }
              else {
                blossom(c, 149, 111, 78, rose)
              }
              label(c, `0${i + 1}   ·   ${titles[i]}`, 149, 250, 29, i === 0 || i === 3 ? ink : milk)
            })
          }
          label(c, 'SAIER    /    ART BOOK SERIES      NO. 001', 362, 830, 25, ink)
          seal(145, 914, 0.7, 'S')
          c.fillStyle = milk
          c.fillRect(308, 858, 340, 110)
          c.fillStyle = ink
          for (let i = 0; i < 148; i++) {
            if ((i * 37 % 89) < 44)
              c.fillRect(328 + i * 2, 870, 2, 61)
          }
          label(c, 'ISBN 978-4-0123-4567-8', 477, 957, 22, ink)
        }
      }, 0, 1)
    }
    local(c, 512, 512, 1, () => label(c, `SAIER VOL.01 · ${mm}mm`, 0, 14, 42, milk), PI / 2, (512 - bw) / 28)
  }
  else {
    const romantic = preset === heart
    c.fillStyle = romantic ? blush : ink
    c.fillRect(0, 0, 1024, 1024)
    const ring = (r: number) => {
      const p = new Path2D()
      for (let i = 0; i <= 384; i++) {
        const [x, y] = contour(tau * i / 384, romantic)
        p.lineTo(512 + x * r, 512 - y * r)
      }
      p.closePath()
      return p
    }
    fill(c, ring(444), romantic ? ink : sky)
    c.save()
    c.clip(ring(399))
    dots(80, 100, 865, 807, romantic ? rose : ink)
    fill(c, disk(488, 467, 288), romantic ? blush : ink)
    if (!romantic)
      stamp(new Path2D('M501 184 A287 287 0 1 0 733 633 A267 267 0 0 1 501 184Z'))
    else blossom(c, 512, 527, 243, milk)
    const portrait = sheet()
    local(portrait, romantic ? 505 : 544, romantic ? 304 : 217, romantic ? 0.57 : 0.67, () => muse(portrait))
    c.drawImage(portrait.canvas, 0, 0)
    mask.save()
    mask.resetTransform()
    mask.globalCompositeOperation = 'destination-out'
    mask.drawImage(portrait.canvas, 0, 0)
    mask.restore()
    c.restore()
    for (const r of [397, 407, 445, 468]) stamp(ring(r), r === 445 ? 10 : 4)
    for (let i = 0; i < 88; i++) {
      const t = i * tau / 88
      const [x, y] = contour(t, romantic)
      const [a, b] = contour(t + 0.001, romantic)
      local(c, 512 + x * 426, 512 - y * 426, Math.min(1, Math.hypot(a - x, b - y) * 1100), () => {
        if (romantic)
          stamp(new Path2D('M-15 2 Q0 -25 12 0 Q18 13 5 12 Q-5 9 2 1'), 3)
        else stamp(new Path2D('M0 -11 L5 0 L0 11 L-5 0Z'))
      }, Math.atan2(y - b, a - x))
    }
    for (let i = 0; i < 12; i++) {
      const [x, y] = contour(tau * (i + 0.5) / 12, romantic)
      star(512 + x * 362, 512 - y * 362, i % 2 ? 0.62 : 1)
    }
    for (const side of [-1, 1]) {
      for (let i = 0; i < 4; i++)
        blossom(c, 512 + side * (261 + 43 * sin(i)), 429 + 74 * i, 34 + 12 * (i % 2), i % 2 ? milk : blush)
    }
    local(c, 512, romantic ? 656 : 766, romantic ? 0.76 : 1, () => {
      const ribbon = new Path2D('M-284 -51 Q0 -15 284 -51 L261 0 L284 44 Q0 86 -284 44 L-261 0Z')
      knockOut(ribbon)
      fill(c, ribbon, ink)
      stamp(ribbon, 7)
      label(c, romantic ? 'SAIER · HEART EDITION' : 'SAIER · 58MM', 0, 28, romantic ? 37 : 54, milk)
    })
    seal(512, romantic ? 765 : 876, 0.59, 'S')
  }
  if (proof) {
    const pixels = c.getImageData(0, 0, 1024, 1024)
    const data = pixels.data
    for (let i = 0; i < data.length; i += 4) {
      const r = data[i]!
      const g = data[i + 1]!
      const b = data[i + 2]!
      const l = 0.3 * r + 0.59 * g + 0.11 * b
      data[i] = 13 + 0.89 * (0.68 * r + 0.32 * l)
      data[i + 1] = 13 + 0.89 * (0.68 * g + 0.32 * l)
      data[i + 2] = 13 + 0.89 * (0.68 * b + 0.32 * l)
    }
    c.putImageData(pixels, 0, 0)
  }
  return [c, mask]
}

function sourceDimensions(src: PrintMockupArtworkSource): Pair {
  if ('naturalWidth' in src && src.naturalWidth > 0)
    return [src.naturalWidth, src.naturalHeight]
  return [src.width, src.height]
}

function applySoftProofInPlace(ctx: CanvasRenderingContext2D, size: number): void {
  const pixels = ctx.getImageData(0, 0, size, size)
  const data = pixels.data
  for (let i = 0; i < data.length; i += 4) {
    if (data[i + 3] === 0)
      continue
    const r = data[i]!
    const g = data[i + 1]!
    const b = data[i + 2]!
    const l = 0.3 * r + 0.59 * g + 0.11 * b
    data[i] = 13 + 0.89 * (0.68 * r + 0.32 * l)
    data[i + 1] = 13 + 0.89 * (0.68 * g + 0.32 * l)
    data[i + 2] = 13 + 0.89 * (0.68 * b + 0.32 * l)
  }
  ctx.putImageData(pixels, 0, 0)
}

function drawFittedArtwork(
  ctx: CanvasRenderingContext2D,
  source: PrintMockupArtworkSource,
  size: number,
  contain: boolean,
): void {
  const [sw, sh] = sourceDimensions(source)
  if (sw <= 0 || sh <= 0)
    return
  const scale = contain ? Math.min(size / sw, size / sh) : Math.max(size / sw, size / sh)
  const dw = sw * scale
  const dh = sh * scale
  ctx.drawImage(source as CanvasImageSource, (size - dw) * 0.5, (size - dh) * 0.5, dw, dh)
}

function prepareExternalArtwork(
  source: PrintMockupArtworkSource,
  foilSource: PrintMockupArtworkSource | null | undefined,
  preset: PrintPresetId,
  proof: boolean,
): CanvasRenderingContext2D[] {
  const size = 1024
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
  const mask = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
  c.canvas.width = mask.canvas.width = size
  c.canvas.height = mask.canvas.height = size

  const isAcrylic = preset === stand
  c.clearRect(0, 0, size, size)
  if (!isAcrylic) {
    c.fillStyle = '#f8f6f0'
    c.fillRect(0, 0, size, size)
  }
  drawFittedArtwork(c, source, size, isAcrylic)

  // Synthesize a subtle gold/holo highlight mask from bright ink highlights + badge trim ring
  // when the caller doesn't provide an explicit foil layer mask.
  mask.clearRect(0, 0, size, size)
  if (foilSource) {
    drawFittedArtwork(mask, foilSource, size, isAcrylic)
  }
  else {
    const srcPixels = c.getImageData(0, 0, size, size).data
    const out = mask.createImageData(size, size)
    const md = out.data
    for (let i = 0; i < srcPixels.length; i += 4) {
      const r = srcPixels[i]!
      const g = srcPixels[i + 1]!
      const b = srcPixels[i + 2]!
      const a = srcPixels[i + 3]! / 255
      const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255
      const maxC = Math.max(r, g, b) / 255
      const minC = Math.min(r, g, b) / 255
      const sat = maxC > 0.01 ? (maxC - minC) / maxC : 0
      // Keep neutral white/gray paper matte; emphasize saturated bright gold/accent inks.
      const v = sat > 0.14
        ? Math.round(255 * a * Math.max(0, Math.min(1, (lum - 0.56) * 1.9 + (sat - 0.35) * 0.5)))
        : 0
      md[i] = v
      md[i + 1] = v
      md[i + 2] = v
      md[i + 3] = v
    }
    mask.putImageData(out, 0, 0)
    if (preset === 'badge_58_circle' || preset === heart) {
      mask.strokeStyle = 'rgba(255,255,255,0.68)'
      mask.lineWidth = 8
      mask.beginPath()
      if (preset === heart) {
        for (let i = 0; i <= 96; i++) {
          const [hx, hy] = contour((tau * i) / 96, true)
          const px = 512 + hx * 412
          const py = 512 - hy * 412
          if (i === 0)
            mask.moveTo(px, py)
          else
            mask.lineTo(px, py)
        }
        mask.closePath()
      }
      else {
        mask.arc(512, 512, 416, 0, tau)
      }
      mask.stroke()
    }
  }

  if (proof)
    applySoftProofInPlace(c, size)

  return [c, mask]
}
const vertexSource = `#version 300 es
layout(location=0) in vec3 aPosition;
layout(location=1) in vec3 aNormal;
layout(location=2) in vec2 aUV;
layout(location=3) in float aMatId;
uniform mat3 uRotation;
uniform vec3 uFrame;
uniform bool uStudio;
out vec3 world, normal, model;
out vec2 uv;
flat out int material;
void main(){
  model=aPosition;
  world=uRotation*model;
  normal=uRotation*aNormal;
  uv=aUV;
  material=int(aMatId);
  float w=1.-world.z/6.;
  gl_Position=vec4(world.xy*uFrame.xy+vec2(0.,uFrame.z*w),-world.z*.25,w);
  if(uStudio){
    vec2 p=vec2((gl_VertexID<<1)&2,gl_VertexID&2);
    uv=p;
    gl_Position=vec4(p*2.-1.,.99,1.);
  }
}`

const fragmentSource = `#version 300 es
precision highp float;
precision highp int;
in vec3 world, normal, model;
in vec2 uv;
flat in int material;
uniform sampler2D uArtTex, uFoilMaskTex;
uniform bool uStudio, uDark, uStand;
uniform int uFinish;
uniform float uTime;
uniform vec3 uFrame;
uniform mat3 uRotation;
uniform vec4 uShadow;
uniform float uFloorSlope;
out vec4 outColor;
const float PI=3.14159265;
float sat(float a){return clamp(a,0.,1.);}
float sq(float a){return a*a;}
float hash(vec2 p){
  vec3 q=fract(p.xyx*vec3(.1031,.1030,.0973));
  q+=dot(q,q.yzx+33.33);
  return fract((q.x+q.y)*q.z);
}
vec3 film(vec3 x){
  x=clamp((x*(2.51*x+.03))/(x*(2.43*x+.59)+.14),0.,1.);
  return mix(12.92*x,1.055*pow(x,vec3(1./2.4))-.055,step(vec3(.0031308),x));
}
vec3 studio(){
  vec3 a=uDark?vec3(11,16,27):vec3(216,220,227);
  vec3 b=uDark?vec3(26,35,53):vec3(238,241,245);
  vec3 bg=mix(a,b,.18+.82*exp(-5.*sq(uv.y-.42)-2.*sq(uv.x-.5)))/255.;
  vec2 p=((uv*2.-1.)-vec2(0.,uFrame.z))/uFrame.xy-uShadow.xy;
  p.y-=uFloorSlope*clamp(p.x,-uShadow.z,uShadow.z);
  vec2 q=p/uShadow.zw;
  float contact=exp(-2.4*dot(q,q));
  if(uFloorSlope!=0.) contact=exp(-2.4*sq(q.y)-6.*sq(max(abs(q.x)-.75,0.)));
  float soft=exp(-.9*sq(q.x-.12)-.19*sq(q.y));
  bg*=1.-.22*contact-.13*soft;
  if(uStand) bg+=vec3(.01,.12,.14)*exp(-6.*sq(length(q)-.84));
  return bg+(hash(gl_FragCoord.xy)-.5)/255.;
}
float card(vec2 p,vec2 extent,float blur){
  vec2 d=abs(p)-extent;
  return 1.-smoothstep(-blur,blur,max(d.x,d.y));
}
vec3 environment(vec3 r,float rough){
  float blur=.014+rough*rough*1.3;
  vec3 light=mix(vec3(.48,.46,.43),vec3(.13,.16,.23),smoothstep(-.6,.75,r.y));
  light*=1.-.91*card(vec2(r.x+.28*r.y+.38,r.y),vec2(.13,.88),blur);
  light*=1.-.84*card(vec2(r.x-.42,r.y+.1),vec2(.11,.94),blur);
  light+=vec3(4.8,5.3,6.)*card(vec2(r.x+.14,r.y-.76),vec2(.63,.18),blur);
  light+=vec3(8.,7.9,7.6)*card(vec2(r.x+.31*r.y+.76,r.y+.12),vec2(.074,.74),blur);
  light+=vec3(3.8,2.9,2.1)*card(vec2(r.x-.9,r.y),vec2(.07,.56),blur);
  return mix(light,vec3(.52),rough*.78);
}
vec3 fresnel(vec3 f,float v){return f+(1.-f)*pow(1.-sat(v),5.);}
float smith(float x,float a2){return 2.*x/(x+sqrt(a2+(1.-a2)*x*x));}
float ggx(float nh,float nv,float nl,float rough){
  float a2=max(.000012,sq(sq(rough)));
  float D=a2/(PI*sq(nh*nh*(a2-1.)+1.));
  return D*smith(nv,a2)*smith(nl,a2)/max(4.*nv*nl,.0001);
}
vec3 flakes(vec2 p,vec3 h,float seed){
  vec2 id=floor(p);
  float best=5.;
  vec2 cell=id;
  for(int j=-1;j<=1;j++)for(int i=-1;i<=1;i++){
    vec2 k=id+vec2(i,j);
    vec2 d=k+vec2(hash(k),hash(k+13.))-p;
    if(dot(d,d)<best){best=dot(d,d);cell=k;}
  }
  float a=hash(cell+seed);
  vec2 slope=vec2(hash(cell+41.),hash(cell-8.))-.5;
  vec3 n=normalize(vec3(slope*2.,1.));
  float sparkle=pow(sat(dot(h,n)),145.);
  float size=.014+.05*a;
  vec3 tint=a<.33?vec3(1.,.63,.21):a<.66?vec3(.58,.81,1.):vec3(1.);
  return tint*(.23+sparkle*25.)*(1.-smoothstep(0.,size,best));
}
void main(){
  if(uStudio){outColor=vec4(studio(),1.);return;}
  vec4 art=texture(uArtTex,uv);
  float mask=texture(uFoilMaskTex,uv).a;
  vec3 V=normalize(vec3(0,0,6)-world);
  vec3 N=normalize(normal);
  if(!gl_FrontFacing) N=-N;
  vec3 L=normalize(vec3(-.52,.68,1.));
  vec3 H=normalize(V+L);
  vec3 base=pow(art.rgb,vec3(2.2));
  float metallic=0., rough=.49, coatWeight=0., coatRoughness=.07;
  vec3 extra=vec3(0.);
  float sheetWidth=fwidth(model.z)*2450.;
  float grain=hash(floor(uv*1120.))-.5;
  vec3 dx=dFdx(world),dy=dFdy(world);
  vec3 sx=cross(dy,N),sy=cross(N,dx);
  float det=dot(dx,sx);
  vec3 slope=(dFdx(mask)*sx+dFdy(mask)*sy)*sign(det)/max(abs(det),1.e-9);
  if(material==4){
    float nv=sat(dot(N,V));
    float F=fresnel(vec3(sq(.49/2.49)),nv).r;
    float edge=1.-pow(nv,.4);
    vec3 reflection=environment(reflect(-V,N),.05);
    vec3 tint=exp(-vec3(1.82,.32,.16)*(.09+edge*1.8));
    float alpha=min(.96,.027+F*.82+.48*edge+.014*reflection.g);
    outColor=vec4(film(tint*.59+reflection*(F+.028)/alpha),alpha);
    return;
  }
  if(material==0 || material==5){
    if(uStand && art.a<.42) discard;
    if(material==5){
      base=vec3(.93,.93,.91);
      rough=.64;
    }else if(uFinish==0){
      coatWeight=.96;
      coatRoughness=.035;
      N=normalize(N+uRotation*vec3((uv-.5)*.036,0.));
    }else if(uFinish==1){
      float gold=smoothstep(.18,.77,mask);
      base=mix(base*(1.+.14*grain),pow(vec3(229,185,92)/255.,vec3(2.2)),gold);
      rough=mix(.72,.11,gold);
      metallic=.96*gold;
      vec2 fiber=vec2(grain,hash(floor(uv*910.)+17.)-.5);
      N=normalize(N-.004*slope+uRotation*vec3(fiber*mix(.12,.021,gold),0.));
    }else if(uFinish==2){
      rough=.37;
      metallic=.33+.22*mask;
      coatWeight=.65;
      vec3 h=transpose(uRotation)*normalize(H+.037*vec3(sin(uTime),cos(uTime*.73),0));
      extra=(flakes(uv*128.,h,11.)+flakes(uv*238.,h,5.)*.59)*(.64+mask);
    }else{
      float nv=sat(dot(N,V)),nh=sat(dot(N,H));
      float wave=sin(dot(uv,vec2(39.,75.))+.7*sin(uv.y*39.));
      float phase=27.*nv+16.*nh+wave*.85+dot(uv,vec2(7.,-9.));
      vec3 spectral=.5+.5*cos(phase*vec3(1.,1.17,1.38)+vec3(0.,2.,4.));
      float strength=.11+.64*mask+.25*sq(1.-nv);
      extra=spectral*strength*(.34+nh*.32);
      metallic=.16+.58*mask;
      rough=.21;
      coatWeight=.75;
    }
  }else if(material==1){
    vec3 axis=uRotation*vec3(0,1,0);
    float brush=hash(vec2(floor(model.y*1300.),floor(model.x*6.)))-.5;
    N=normalize(N+axis*brush*.11);
    base=uStand?vec3(.012,.022,.034):vec3(.66,.69,.74)*(1.+.12*brush);
    metallic=.94;
    rough=.24+.09*brush;
    vec3 R=reflect(-V,N);
    for(int i=-2;i<=2;i++)
      extra+=.066*base*environment(normalize(R+axis*(float(i)*.09)),rough);
    if(model.z<0. && !uStand){
      float ao=exp(-180.*sq(model.y-.04)-4.*pow(abs(model.x),8.));
      base*=1.-.55*ao;
    }
  }else if(material==2){
    base=vec3(.86,.89,.94);
    metallic=1.;
    rough=.068;
  }else{
    float sheet=model.z*2450.+.34*grain;
    float band=sin(sheet)*(.3+.7/(1.+sheetWidth));
    base=vec3(.91,.815,.65)*(.88+.17*band+.065*grain);
    N=normalize(N+uRotation*vec3(0,0,.12*band));
    rough=.83;
  }
  float nl=sat(dot(N,L)),nv=max(.001,dot(N,V)),nh=sat(dot(N,H));
  vec3 f0=mix(vec3(.04),base,metallic);
  vec3 F=fresnel(f0,dot(V,H));
  vec3 R=reflect(-V,N);
  vec3 diffuse=(1.-F)*(1.-metallic)*base*(.27+.58*nl+.08*N.y);
  vec3 spec=environment(R,rough)*fresnel(f0,nv)*(.97-.72*rough);
  spec+=F*ggx(nh,nv,nl,rough)*nl*.36;
  vec3 coat=environment(R,coatRoughness)*fresnel(vec3(.04),nv);
  coat+=vec3(.014*ggx(nh,nv,nl,coatRoughness)*nl);
  outColor=vec4(film(diffuse+spec+coatWeight*coat*(uStand?.18:1.)+extra),1.);
}`
function programFor(gl: WebGL2RenderingContext): WebGLProgram | null {
  const program = gl.createProgram()
  if (!program)
    return null
  for (const [type, source] of [[gl.VERTEX_SHADER, vertexSource], [gl.FRAGMENT_SHADER, fragmentSource]] as const) {
    const shader = gl.createShader(type)
    if (!shader) {
      gl.deleteProgram(program)
      return null
    }
    gl.shaderSource(shader, source)
    gl.compileShader(shader)
    if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
      gl.deleteShader(shader)
      gl.deleteProgram(program)
      return null
    }
    gl.attachShader(program, shader)
    gl.deleteShader(shader)
  }
  gl.linkProgram(program)
  if (gl.getProgramParameter(program, gl.LINK_STATUS))
    return program
  gl.deleteProgram(program)
  return null
}

function pipeline(gl: WebGL2RenderingContext) {
  const program = programFor(gl)
  if (!program)
    return null
  const vao = gl.createVertexArray()
  const positions = gl.createBuffer()
  const elements = gl.createBuffer()
  const cache = new Map<string, WebGLTexture[]>()
  function release() {
    gl.deleteProgram(program)
    gl.deleteBuffer(positions)
    gl.deleteBuffer(elements)
    gl.deleteVertexArray(vao)
    for (const pair of cache.values()) pair.forEach(t => gl.deleteTexture(t))
    cache.clear()
  }
  if (!vao || !positions || !elements) {
    release()
    return null
  }
  gl.bindVertexArray(vao)
  gl.bindBuffer(gl.ARRAY_BUFFER, positions)
  gl.bindBuffer(gl.ELEMENT_ARRAY_BUFFER, elements)
  const sizes = [3, 3, 2, 1]
  let offset = 0
  for (const [index, size] of sizes.entries()) {
    gl.vertexAttribPointer(index, size, gl.FLOAT, false, stride * 4, offset)
    gl.enableVertexAttribArray(index)
    offset += size * 4
  }
  const ext = gl.getExtension('EXT_texture_filter_anisotropic')
  const maxAniso = ext ? gl.getParameter(ext.MAX_TEXTURE_MAX_ANISOTROPY_EXT) : 1
  const loc = (name: string) => gl.getUniformLocation(program, name)
  const uniforms = {
    frame: loc('uFrame'),
    rotation: loc('uRotation'),
    studio: loc('uStudio'),
    stand: loc('uStand'),
    dark: loc('uDark'),
    finish: loc('uFinish'),
    time: loc('uTime'),
    shadow: loc('uShadow'),
    floorSlope: loc('uFloorSlope'),
  }
  gl.useProgram(program)
  gl.uniform1i(loc('uArtTex'), 0)
  gl.uniform1i(loc('uFoilMaskTex'), 1)
  gl.pixelStorei(gl.UNPACK_FLIP_Y_WEBGL, true)
  let mesh = new Mesh()
  let key = ''
  function render({ preset, finish, yaw, pitch, spineMm, softProof, isDark, timeSec, artworkSource, foilMaskSource, artworkVersion }: PrintMockup3DRenderParams) {
    const mm = preset === book ? Math.max(2, Math.min(20, Math.round(spineMm * 2) / 2)) : 0
    const shape = `${preset}:${mm}`
    gl.useProgram(program)
    gl.bindVertexArray(vao)
    if (key !== shape) {
      mesh = new Mesh()
      if (preset === book)
        mesh.cover(mm)
      else if (preset === stand)
        mesh.acrylic()
      else mesh.badge(preset === heart)
      gl.bindBuffer(gl.ARRAY_BUFFER, positions)
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(mesh.vertices), gl.STATIC_DRAW)
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(mesh.indices), gl.STATIC_DRAW)
      key = shape
    }
    const print = artworkSource
      ? `${key}:${softProof}:ext:${artworkVersion ?? 0}:${foilMaskSource ? 1 : 0}`
      : `${key}:${softProof}:demo`
    let textures = cache.get(print)
    if (!textures) {
      const sheets = artworkSource
        ? prepareExternalArtwork(artworkSource, foilMaskSource, preset, softProof)
        : artwork(preset, softProof, mm)
      textures = []
      for (const ctx of sheets) {
        const texture = gl.createTexture()
        if (!texture) {
          textures.forEach(t => gl.deleteTexture(t))
          return
        }
        textures.push(texture)
        gl.bindTexture(gl.TEXTURE_2D, texture)
        gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA, gl.RGBA, gl.UNSIGNED_BYTE, ctx.canvas)
        for (const wrap of [gl.TEXTURE_WRAP_S, gl.TEXTURE_WRAP_T]) gl.texParameteri(gl.TEXTURE_2D, wrap, gl.CLAMP_TO_EDGE)
        gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR_MIPMAP_LINEAR)
        if (ext)
          gl.texParameterf(gl.TEXTURE_2D, ext.TEXTURE_MAX_ANISOTROPY_EXT, maxAniso)
        gl.generateMipmap(gl.TEXTURE_2D)
      }
      if (cache.size >= 4) {
        const [old, pair] = cache.entries().next().value!
        cache.delete(old)
        pair.forEach(t => gl.deleteTexture(t))
      }
      cache.set(print, textures)
    }
    textures.forEach((texture, i) => {
      gl.activeTexture(gl.TEXTURE0 + i)
      gl.bindTexture(gl.TEXTURE_2D, texture)
    })
    const cy = cos(yaw)
    const sy = sin(yaw)
    const cp = cos(pitch)
    const sp = sin(pitch)
    gl.uniformMatrix3fv(uniforms.rotation, false, [cy, sp * sy, -cp * sy, 0, cp, sp, sy, -sp * cy, cp * cy])
    // Fit to the perspective silhouette and estimate the footprint from
    // vertices within the lowest band, including the stand's oval base.
    let bottom = Infinity
    let top = -Infinity
    let width = 0
    const p = mesh.vertices
    for (let i = 0; i < p.length; i += stride) {
      const px = p[i]!
      const py = p[i + 1]!
      const pz = p[i + 2]!
      const z = cy * pz - sy * px
      const w = 1 - (cp * z + sp * py) / 6
      const y = (cp * py - sp * z) / w
      bottom = Math.min(bottom, y)
      top = Math.max(top, y)
      width = Math.max(width, Math.abs((cy * px + sy * pz) / w))
    }
    let left = Infinity
    let right = -Infinity
    for (let i = 0; i < p.length; i += stride) {
      const px = p[i]!
      const py = p[i + 1]!
      const pz = p[i + 2]!
      const z = cy * pz - sy * px
      const w = 1 - (cp * z + sp * py) / 6
      if ((cp * py - sp * z) / w > bottom + 0.115)
        continue
      const x = (cy * px + sy * pz) / w
      left = Math.min(left, x)
      right = Math.max(right, x)
    }
    const aspect = gl.drawingBufferWidth / gl.drawingBufferHeight
    const scale = Math.min(0.86, 1.63 / (top - bottom), 0.88 * aspect / width)
    gl.uniform3f(uniforms.frame, scale / aspect, scale, 0.035 - scale * (top + bottom) / 2)
    // The lower cover edge projects to a line on the studio floor.
    let slope = 0
    let centerY = bottom
    let radius = Math.max(0.22, (right - left) * 0.68)
    if (preset === book && Math.abs(cy) > 0.25 && Math.abs(cp) > 0.45) {
      const edge = (x: number): Pair => {
        const z = mm / 257 * Math.sign(sp + 0.00001) * Math.sign(cy)
        const depth = cy * z - sy * x
        const y = -Math.sign(cp)
        const w = 1 - (cp * depth + sp * y) / 6
        return [(cy * x + sy * z) / w, (cp * y - sp * depth) / w]
      }
      const [x1, y1] = edge(-182 / 257)
      const [x2, y2] = edge(182 / 257)
      slope = (y2 - y1) / (x2 - x1)
      centerY = (y1 + y2) / 2
      left = x1
      right = x2
      radius = Math.abs(x2 - x1) * 0.52
    }
    gl.uniform1f(uniforms.floorSlope, slope)
    gl.uniform4f(uniforms.shadow, (left + right) / 2, centerY, radius, 0.056 + 0.04 * Math.abs(sp))
    gl.uniform1i(uniforms.dark, Number(isDark))
    gl.uniform1i(uniforms.stand, Number(preset === stand))
    gl.uniform1i(uniforms.finish, ['glossy', 'foil', 'glitter', 'holo'].indexOf(finish))
    gl.uniform1f(uniforms.time, timeSec)
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight)
    gl.clear(gl.DEPTH_BUFFER_BIT)
    gl.disable(gl.DEPTH_TEST)
    gl.disable(gl.CULL_FACE)
    gl.uniform1i(uniforms.studio, 1)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    gl.uniform1i(uniforms.studio, 0)
    gl.enable(gl.DEPTH_TEST)
    const glass = mesh.glassStart
    if (glass < 0)
      gl.enable(gl.CULL_FACE)
    gl.drawElements(gl.TRIANGLES, glass < 0 ? mesh.indices.length : glass, gl.UNSIGNED_INT, 0)
    if (glass >= 0) {
      gl.enable(gl.BLEND)
      gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
      gl.depthMask(false)
      gl.enable(gl.CULL_FACE)
      for (const face of [gl.FRONT, gl.BACK]) {
        gl.cullFace(face)
        gl.drawElements(gl.TRIANGLES, mesh.indices.length - glass, gl.UNSIGNED_INT, glass * 4)
      }
      gl.depthMask(true)
      gl.disable(gl.BLEND)
    }
  }
  return { render, release }
}

/** Create an isolated WebGL2 merchandise preview, or null for a 2D fallback. */
export function createPrintMockup3DRenderer(canvas: HTMLCanvasElement): PrintMockup3DRenderer | null {
  if (typeof document === 'undefined')
    return null
  let gl: WebGL2RenderingContext | null
  try {
    gl = canvas.getContext('webgl2', { alpha: false, antialias: true })
  }
  catch {
    return null
  }
  if (!gl || gl.isContextLost())
    return null
  const context = gl
  let active = pipeline(context)
  if (!active)
    return null
  let disposed = false
  let last: PrintMockup3DRenderParams | undefined
  function lost(event: Event) {
    event.preventDefault()
    active = null
  }
  function restored() {
    active = pipeline(context)
    if (last)
      active?.render(last)
  }
  canvas.addEventListener('webglcontextlost', lost)
  canvas.addEventListener('webglcontextrestored', restored)
  return {
    render(params) {
      if (disposed)
        return
      last = params
      if (!context.isContextLost())
        active?.render(params)
    },
    resize(width, height, dpr) {
      if (disposed)
        return
      const w = Math.max(1, Math.round(width * dpr))
      const h = Math.max(1, Math.round(height * dpr))
      if (canvas.width !== w)
        canvas.width = w
      if (canvas.height !== h)
        canvas.height = h
    },
    capturePngDataUrl() {
      if (disposed || context.isContextLost() || !active)
        return null
      if (last)
        active.render(last)
      try {
        return canvas.toDataURL('image/png')
      }
      catch {
        return null
      }
    },
    dispose() {
      disposed = true
      canvas.removeEventListener('webglcontextlost', lost)
      canvas.removeEventListener('webglcontextrestored', restored)
      active?.release()
      active = null
      last = undefined
    },
  }
}
