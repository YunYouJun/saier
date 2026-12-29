import type { DieCutContourResult, PrintTemplateSpec } from '@saier/print'
import {
  buildPrintTemplateGeometry,
  downsampleAlphaCoverage,
  extractDieCutContourFromAlpha,
  isDieCutSticker,
  polygonHasSelfIntersection,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
  STANDEE_SOCKET_FLOOR_Y,
  STANDEE_SOCKET_HALF_W,
  STANDEE_SOCKET_TOP_Y,
  STANDEE_TAB_MAX_CENTER_X,
  triangulateSimplePolygon2D,
} from '@saier/print'

/** Physical stock and cut of the preview. */
export type PrintPresetId = 'badge_58_circle' | 'badge_57x52_heart' | 'book_b5_cover_spread' | 'acrylic_standee_15cm'
/** Surface treatment applied independently of the ink proof. */
export type PrintCraftFinish = 'glossy' | 'matte' | 'foil' | 'glitter' | 'holo'
/** Acrylic sandwich printing craft. */
export type AcrylicPrintMode = 'double_sided' | 'white_back' | 'translucent'

/** Live image source supported by the WebGL2 PBR texture uploader. */
export type PrintMockupArtworkSource = HTMLCanvasElement | HTMLImageElement | ImageBitmap

/** Angles in radians, yaw about Y followed by pitch about X. */
export interface PrintMockup3DRenderParams {
  preset: PrintPresetId
  /** Optional physical stock for precomposed, trim-only textures. Omit for the four classic models. */
  template?: PrintTemplateSpec
  /** Production sticker outline in normalized full-sheet coordinates, including bleed. */
  contour?: DieCutContourResult | null
  /** Physical sticker stock thickness. Defaults to 0.32 mm. */
  thicknessMm?: number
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
  /** Enable automatic alpha-silhouette die-cut acrylic border. Default: true. */
  acrylicDieCut?: boolean
  /** Die-cut margin width around artwork in millimeters (for 15cm standee). Default: 3.5. */
  acrylicMarginMm?: number
  /** @deprecated Prefer `acrylicPrintMode`. Kept for backward compatibility. */
  acrylicTranslucent?: boolean
  /** Acrylic UV printing craft: double-sided sandwich (default), white-ink back, or translucent clear ink. */
  acrylicPrintMode?: AcrylicPrintMode
  /** Enable localized diagonal prismatic rainbow glare on the acrylic standee plate (never on the base). Default: true. */
  acrylicGlare?: boolean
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
const slabH = 0.044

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
  freeform = false
  glassStart = -1
  slabGlassStart = -1
  glassVertexStart = 0

  /** Scale positions and transform their normals by the inverse transpose. */
  scale(x: number, y: number, z: number): void {
    for (let i = 0; i < this.vertices.length; i += stride) {
      this.vertices[i] = this.vertices[i]! * x
      this.vertices[i + 1] = this.vertices[i + 1]! * y
      this.vertices[i + 2] = this.vertices[i + 2]! * z
      this.vertices[i + 3] = this.vertices[i + 3]! / x
      this.vertices[i + 4] = this.vertices[i + 4]! / y
      this.vertices[i + 5] = this.vertices[i + 5]! / z
    }
  }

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

  cover(mm: number, pageWidth: number, pageHeight: number): void {
    const w = pageWidth / pageHeight
    const d = mm / pageHeight
    const backEnd = pageWidth / (2 * pageWidth + mm)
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

  // Match native material IDs: 7 satin cut edge, 8 release liner, 9 laminated print.
  private vinyl(template: PrintTemplateSpec, points: Pair[], halfDepth: number): boolean {
    const { trim_width_mm: width, trim_height_mm: height } = template
    const longest = Math.max(width, height)
    const sx = printTemplateTotalWidthMm(template) / longest
    const sy = printTemplateTotalHeightMm(template) / longest
    const rim = points.map<Pair>(([u, v]) => [(2 * u - 1) * sx, (1 - 2 * v) * sy])
    const n = rim.length
    if (rim.some(([x, y]) => !Number.isFinite(x) || !Number.isFinite(y)) || polygonHasSelfIntersection(rim))
      return false
    const area = rim.reduce((sum, [x, y], i) => {
      const [tx, ty] = rim[(i + 1) % n]!
      return sum + x * ty - y * tx
    }, 0)
    if (area < 0)
      rim.reverse()
    const triangles = triangulateSimplePolygon2D(rim)
    if (triangles.length !== (n - 2) * 3)
      return false

    // renderSheet('texture') crops bleed, and UNPACK_FLIP_Y_WEBGL makes V point up.
    for (const side of [1, -1]) {
      const base = this.vertices.length / stride
      for (const [x, y] of rim) {
        const u = 0.5 + x * longest / (2 * width)
        const v = 0.5 + y * longest / (2 * height)
        this.vertices.push(x, y, side * halfDepth, 0, 0, side, u, v, side > 0 ? 9 : 8)
      }
      for (let i = 0; i < triangles.length; i += 3) {
        const a = base + triangles[i]!
        const b = base + triangles[i + 1]!
        const c = base + triangles[i + 2]!
        this.indices.push(a, side > 0 ? b : c, side > 0 ? c : b)
      }
    }

    const normals = rim.map(([x, y], i) => {
      const [tx, ty] = rim[(i + 1) % n]!
      return unit([ty - y, x - tx, 0])
    })
    const crease = cos(35 * PI / 180)
    for (let i = 0; i < n; i++) {
      const [x, y] = normals[i]!
      const join = (k: number) => {
        const [a, b] = normals[k]!
        return x * a + y * b < crease ? normals[i]! : unit([x + a, y + b, 0])
      }
      const j = (i + 1) % n
      const wall = (u: number, v: number): Vec => [...rim[u ? j : i]!, (2 * v - 1) * halfDepth]
      this.grid(7, 1, 1, wall, (_, u, v) => [u, v], u => join(u ? j : (i + n - 1) % n))
    }
    return true
  }

  /** Extrude a production sticker or fall back to convex template trim. */
  sheet(template: PrintTemplateSpec, cut: Pair[] | undefined, thicknessMm: number): void {
    const { trim_width_mm: width, trim_height_mm: height } = template
    const longest = Math.max(width, height)
    if (cut && this.vinyl(template, cut, Math.max(0.003, Math.min(0.008, thicknessMm / longest)))) {
      this.freeform = true
      return
    }
    const halfDepth = (template.category === 'badge' ? 3 : 0.4) / longest
    const rim = buildPrintTemplateGeometry({ ...template, bleed_mm: 0 }, [width, height])
      .trim_mask_loop_doc
      .reverse()
      .map(([x, y]): Pair => [(2 * x - width) / longest, (height - 2 * y) / longest])
    const edge = template.category === 'badge' ? 1 : 3
    for (const side of [1, -1]) {
      this.grid(side > 0 ? 0 : edge, 1, rim.length, (u, v) => {
        const index = Math.round((side > 0 ? v : 1 - v) * rim.length) % rim.length
        const [x, y] = rim[index]!
        return [u * x, u * y, side * halfDepth]
      }, ([x, y]) => [0.5 + x * longest / (2 * width), 0.5 + y * longest / (2 * height)], () => [0, 0, side])
    }
    for (let i = 0; i < rim.length; i++) {
      const [x, y] = rim[i]!
      const [tx, ty] = rim[(i + 1) % rim.length]!
      this.grid(edge, 1, 1, (u, v) => [x + (tx - x) * u, y + (ty - y) * u, (2 * v - 1) * halfDepth])
    }
  }

  acrylic(dieCut?: { contour: Array<[number, number]>, tabCenterX: number } | null, withBase = true): void {
    // Registered artwork sandwich: front (mat 0) + mirrored back (mat 5)
    this.grid(0, 1, 1, (u, v) => [0.56 * (2 * u - 1), 0.85 * (2 * v - 1) + 0.055, 0.005], (_, u, v) => [u, v], () => [0, 0, 1])
    this.grid(5, 1, 1, (u, v) => [0.56 * (1 - 2 * u), 0.85 * (2 * v - 1) + 0.055, -0.005], (_, u, v) => [1 - u, v], () => [0, 0, -1])

    this.glassStart = this.indices.length
    this.glassVertexStart = this.vertices.length
    if (withBase)
      this.acrylicBase(Math.max(-STANDEE_TAB_MAX_CENTER_X, Math.min(STANDEE_TAB_MAX_CENTER_X, dieCut?.tabCenterX ?? 0)))
    this.slabGlassStart = this.indices.length
    this.acrylicSlab(dieCut?.contour)
  }

  private acrylicBase(tabX: number): void {
    const slotHalfD = 0.050
    const slot = (v: number): Pair => {
      const x = cos(tau * v)
      const z = -sin(tau * v)
      const scale = 1 / Math.max(Math.abs(x), Math.abs(z))
      return [tabX + STANDEE_SOCKET_HALF_W * x * scale, slotHalfD * z * scale]
    }

    // Separate index range for neutral clear base (mat 6)
    const baseH = 0.056
    const socketFloor = STANDEE_SOCKET_FLOOR_Y
    const socketHeight = STANDEE_SOCKET_TOP_Y - socketFloor + 0.018

    this.grid(6, 1, 128, (u, v) => {
      const [x, z] = slot(v)
      return [x, socketFloor + u * socketHeight, z]
    }, () => [0.95, 0.5])
    this.grid(6, 1, 1, (u, v) => [tabX + (u - 0.5) * STANDEE_SOCKET_HALF_W * 2, socketFloor, (0.5 - v) * slotHalfD * 2], () => [0.95, 0.5], () => [0, 1, 0])

    const baseProfile: Array<[number, number, number, number]> = [
      [0, baseH, 0.0, 0.5],
      [0.972, baseH, 0.42, 0.0],
      [1, baseH - 0.013, 0.84, 0.18],
      [1, 0.013 - baseH, 1.0, 0.82],
      [0.972, -baseH, 0.42, 1.0],
      [0, -baseH, 0.0, 0.5],
    ]
    for (let i = 1; i < baseProfile.length; i++) {
      const [a, b, edgeA, depthA] = baseProfile[i - 1]!
      const [c, d, edgeB, depthB] = baseProfile[i]!
      const isWall = i === 3
      const wallCut = isWall ? 1.0 : edgeA
      this.grid(6, 1, 128, (u, v) => {
        const r = a + (c - a) * u
        const z = b + (d - b) * u
        if (i === 1) {
          const [sx, sz] = slot(v)
          return [sx * (1 - u) + 0.68 * r * cos(tau * v), z - 0.94, sz * (1 - u) - 0.39 * r * sin(tau * v)]
        }
        return [0.68 * r * cos(tau * v), z - 0.94, -0.39 * r * sin(tau * v)]
      }, (_, u) => [isWall ? wallCut : edgeA + (edgeB - edgeA) * u, isWall ? u : depthA + (depthB - depthA) * u], a * c === 0 ? () => [0, Math.sign(b), 0] : undefined)
    }
  }

  /** The cylindrical inner wall joins the two holes clipped out of the flat caps. */
  punchWall(centerY: number, radius: number): void {
    this.grid(4, 64, 1, (u, v) => [
      radius * cos(tau * u),
      centerY + radius * sin(tau * u),
      slabH * (1 - 2 * v),
    ], (_, _u, v) => [1, v])
  }

  private acrylicSlab(contour?: Pair[]): void {
    let outer: Pair[]
    if (contour && contour.length >= 6) {
      outer = contour.map(([u, v]) => [0.56 * (2 * u - 1), 0.85 * (1 - 2 * v) + 0.055])
    }
    else {
      outer = []
      const count = 128
      for (let i = 0; i < count; i++) {
        const a = (i / count) * tau
        outer.push([0.608 * cos(a) * sqrt(1 + 0.78 * sin(a) ** 2), Math.max(STANDEE_SOCKET_FLOOR_Y + 0.002, 0.932 * sin(a) * sqrt(1 + 0.94 * cos(a) ** 2) + 0.04)])
      }
    }

    let area2 = 0
    for (let i = 0; i < outer.length; i++) {
      const p = outer[i]!
      const q = outer[(i + 1) % outer.length]!
      area2 += p[0] * q[1] - q[0] * p[1]
    }
    if (area2 < 0)
      outer.reverse()

    const n = outer.length
    const maxBevelZ = 0.011
    const edgeNormals: Pair[] = []
    const edgeLengths: number[] = []
    for (let i = 0; i < n; i++) {
      const p = outer[i]!
      const q = outer[(i + 1) % n]!
      const dx = q[0] - p[0]
      const dy = q[1] - p[1]
      const len = Math.max(1e-9, Math.hypot(dx, dy))
      edgeLengths.push(len)
      edgeNormals.push([dy / len, -dx / len])
    }

    const computeSafeInset = (inset: number): Pair[] => {
      const ring: Pair[] = []
      for (let i = 0; i < n; i++) {
        const pi = outer[i]!
        const n0 = edgeNormals[(i + n - 1) % n]!
        const n1 = edgeNormals[i]!
        let ax = n0[0] + n1[0]
        let ay = n0[1] + n1[1]
        const alen = Math.hypot(ax, ay)
        if (alen < 1e-5) {
          ax = n1[0]
          ay = n1[1]
        }
        else {
          ax /= alen
          ay /= alen
        }
        const dot = Math.max(0.45, ax * n1[0] + ay * n1[1])
        let minNonAdjDist = Infinity
        for (let j = 0; j < n; j++) {
          const diffIdx = Math.abs(i - j)
          if (diffIdx <= 2 || diffIdx >= n - 2)
            continue
          const d = Math.hypot(outer[j]![0] - pi[0], outer[j]![1] - pi[1])
          if (d < minNonAdjDist)
            minNonAdjDist = d
        }
        const adjMax = 0.30 * Math.min(edgeLengths[(i + n - 1) % n]!, edgeLengths[i]!)
        const localMax = Math.min(adjMax, minNonAdjDist * 0.30)
        const dist = Math.min(inset * 1.35, inset / dot, localMax)
        ring.push([pi[0] - ax * dist, pi[1] - ay * dist])
      }
      return ring
    }

    // Try progressively smaller bevel insets until both simplicity & strict triangulation succeed
    let inner: Pair[] = outer
    let triIndices: number[] = []
    let bevelZ = 0
    for (const candidate of [0.014, 0.010, 0.006, 0.003, 0]) {
      if (candidate === 0) {
        const tris = triangulateSimplePolygon2D(outer)
        if (tris.length > 0) {
          inner = outer
          triIndices = tris
          bevelZ = 0
        }
        break
      }
      const ring = computeSafeInset(candidate)
      let reversed = false
      for (let i = 0; i < n; i++) {
        const p0 = outer[i]!
        const p1 = outer[(i + 1) % n]!
        const q0 = ring[i]!
        const q1 = ring[(i + 1) % n]!
        if ((p1[0] - p0[0]) * (q1[0] - q0[0]) + (p1[1] - p0[1]) * (q1[1] - q0[1]) <= 1e-10) {
          reversed = true
          break
        }
      }
      if (reversed || polygonHasSelfIntersection(ring))
        continue
      const tris = triangulateSimplePolygon2D(ring)
      if (tris.length > 0) {
        inner = ring
        triIndices = tris
        bevelZ = maxBevelZ * Math.min(1, candidate / 0.012)
        break
      }
    }

    const pushVert = (pos: Vec, norm: Vec, uv: Pair): number => {
      const idx = this.vertices.length / stride
      this.vertices.push(...pos, ...norm, ...uv, 4)
      return idx
    }

    if (triIndices.length > 0) {
      const frontCapStart = this.vertices.length / stride
      for (let i = 0; i < n; i++)
        pushVert([inner[i]![0], inner[i]![1], slabH], [0, 0, 1], [0, 0.5])
      for (let i = 0; i < triIndices.length; i += 3)
        this.indices.push(frontCapStart + triIndices[i]!, frontCapStart + triIndices[i + 1]!, frontCapStart + triIndices[i + 2]!)

      const backCapStart = this.vertices.length / stride
      for (let i = 0; i < n; i++)
        pushVert([inner[i]![0], inner[i]![1], -slabH], [0, 0, -1], [0, 0.5])
      for (let i = 0; i < triIndices.length; i += 3)
        this.indices.push(backCapStart + triIndices[i]!, backCapStart + triIndices[i + 2]!, backCapStart + triIndices[i + 1]!)
    }

    // Perimeter strips with true geometric face normals (never hardcoded 45 deg)
    const pushGeomQuadStrip = (
      ringA: Pair[],
      zA: number,
      ringB: Pair[],
      zB: number,
      cutA: number,
      cutB: number,
      depthA: number,
      depthB: number,
    ): void => {
      for (let i = 0; i < n; i++) {
        const j = (i + 1) % n
        const pa: Vec = [ringA[i]![0], ringA[i]![1], zA]
        const pb: Vec = [ringB[i]![0], ringB[i]![1], zB]
        const pc: Vec = [ringB[j]![0], ringB[j]![1], zB]
        const pd: Vec = [ringA[j]![0], ringA[j]![1], zA]
        const face = cross(diff(pb, pa), diff(pc, pa))
        const flen = Math.hypot(face[0], face[1], face[2])
        const nrm: Vec = flen > 1e-10
          ? [face[0] / flen, face[1] / flen, face[2] / flen]
          : [edgeNormals[i]![0], edgeNormals[i]![1], 0]
        const a = pushVert(pa, nrm, [cutA, depthA])
        const b = pushVert(pb, nrm, [cutB, depthB])
        const c = pushVert(pc, nrm, [cutB, depthB])
        const d = pushVert(pd, nrm, [cutA, depthA])
        this.indices.push(a, b, c, a, c, d)
      }
    }

    if (bevelZ > 1e-4) {
      pushGeomQuadStrip(inner, slabH, outer, slabH - bevelZ, 0.42, 0.84, 0.0, 0.18)
      pushGeomQuadStrip(outer, slabH - bevelZ, outer, -slabH + bevelZ, 1.0, 1.0, 0.0, 1.0)
      pushGeomQuadStrip(outer, -slabH + bevelZ, inner, -slabH, 0.84, 0.42, 0.82, 1.0)
    }
    else {
      pushGeomQuadStrip(outer, slabH, outer, -slabH, 1.0, 1.0, 0.0, 1.0)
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

// Procedural Canvas2D vector mascot 小云 (XiaoYun), shared across acrylic standee and printed cameos.
function xiaoyun(c: Pen): void {
  const plum = '#4a3448'
  const strand = '#645875'
  const seam = '#50577d'
  const peach = '#995960'
  const white = '#ffffff'
  const fade = (x: number, y: number, endX: number, endY: number, ...colors: string[]): CanvasGradient => {
    const gradient = c.createLinearGradient(x, y, endX, endY)
    colors.forEach((color, i) => gradient.addColorStop(i / (colors.length - 1), color))
    return gradient
  }
  const paint = (d: string | Path2D, color: string | CanvasGradient, width = 0, edge = plum): void => {
    const path = typeof d === 'string' ? new Path2D(d) : d
    c.fillStyle = color
    c.fill(path)
    if (width)
      line(c, path, edge, width)
  }
  const trace = (d: string, color: string, width: number): void => line(c, new Path2D(d), color, width)
  const glow = (x: number, y: number, rx: number, ry: number, color: string): void => {
    local(c, x, y, rx, () => {
      const light = c.createRadialGradient(0, 0, 0, 0, 0, 1)
      light.addColorStop(0, color)
      light.addColorStop(1, `${color.slice(0, 7)}00`)
      paint(disk(0, 0, 1), light)
    }, 0, ry)
  }
  const glint = (x: number, y: number, s: number): void => local(c, x, y, s, () => paint(spark, white))
  const cloud = (x: number, y: number, s: number): void => {
    local(c, x, y, s, () => {
      paint('M-30 13 C-48 12 -44 -7 -27 -6 C-23 -25 2 -29 10 -11 Q26 -16 29 -2 C47 1 40 16 25 15 Q0 19 -30 13Z', fade(0, -12, 4, 17, white, '#f2fbff', '#bbdcff'), 2, '#87b6e2')
      trace('M-22 -5 Q-16 -19 -5 -16', white, 4)
    })
  }

  paint('M-177 298 Q-129 578 -145 724 Q-66 794 20 767 L163 707 L183 297Z', fade(0, 437, 0, 726, '#aba6d4', '#d0d0f5', '#f3e9fc'), 3, strand)
  // Long locks fan out behind the skirt. Offset the tips on the far side.
  for (const side of [-1, 1]) {
    local(c, 0, 0, side, () => {
      paint('M178 198 C290 170 222 415 308 576 Q338 640 334 675 Q328 644 301 621 C357 766 266 837 207 846 Q227 833 234 807 Q181 866 92 823 Q140 818 146 787 C48 762 97 509 178 198Z', fade(262, 283, 148, 853, '#aeb8e4', '#e7ecfc', '#fafaff', '#e1d6ef'), 4, strand)
      paint('M192 274 Q234 582 147 704 Q121 790 204 811 Q159 812 127 778 L107 641Z', '#a6a5d47a')
      paint('M245 349 C239 550 351 691 249 808 Q299 720 259 633 Q251 747 191 788 C271 640 200 547 245 349', fade(260, 421, 265, 798, '#cbd3f5', '#fdfeff', '#eff0ff'))
      trace('M244 471 C244 599 330 720 236 830 M233 550 Q237 761 160 799', '#aca8cf', 2)
      paint('M255 464 C276 603 381 688 306 782 Q323 744 309 713 Q311 807 222 850 C332 751 251 652 255 464Z', fade(282, 557, 313, 804, '#fbfdff', white, '#d7d6f2'), 2.8, strand)
      paint('M243 458 C249 625 160 737 229 801 Q141 767 173 649 Q197 591 192 453Z', '#c1c4ed80')
      trace('M268 560 C282 629 326 667 317 726 M232 645 Q229 724 199 765', white, 4)
    }, 0, side === 1 ? 0.94 : 1)
  }

  // Stockings and a kicked-up heel beneath the pleats.
  const satin = fade(-82, 755, -94, 901, '#999fc8', '#e7ecff', white)
  paint('M-91 752 Q-92 800 -140 843 C-170 824 -184 849 -161 875 Q-143 899 -124 888 Q-48 842 -29 764Z', satin, 4, seam)
  paint('M-112 812 Q-98 820 -83 825 L-78 819 Q-96 813 -108 805Z', '#87c9f6')
  paint('M-165 843 Q-154 830 -140 843 Q-148 855 -121 885 C-142 909 -189 859 -165 843Z', '#b7e5ff', 3, seam)
  paint('M-1 767 Q14 842 47 905 C60 929 109 919 94 903 L76 887 L63 746Z', satin, 4, seam)
  trace('M17 824 Q43 829 66 814', '#88c5ef', 6)
  paint('M43 898 Q60 904 77 887 C122 911 84 928 55 914Z', '#b7e5ff', 3, seam)
  trace('M63 893 L75 899 M-148 856 L-132 854', white, 5)

  const skin = fade(0, 600, 0, 684, '#f4b4ae', '#ffede1', '#fff5e9')
  const blue = fade(-56, 540, -15, 657, '#e1faff', '#8edbfa', '#75a1e4')
  const cloth = fade(-77, 536, -10, 654, white, '#f1f6ff', '#ced6fa')
  paint('M-55 604 L-64 682 L70 667 L46 600Z', skin, 3, peach)
  trace('M3 650 Q6 654 4 657', '#e9a098', 2)
  paint('M-65 659 Q-1 676 62 649 Q90 695 147 739 Q110 744 117 763 Q77 763 63 785 L5 781 Q-35 803 -68 782 L-112 788 L-109 774 Q-143 763 -156 739 Q-103 717 -65 659Z', fade(0, 670, 16, 783, '#b0bee9', '#f9fcff', '#eaedff'), 4, seam)
  paint('M-53 679 L-135 749 L-110 763Z M-26 680 L-87 779 L-62 776Z M8 679 L-18 783 L8 772Z M33 675 L59 776 L81 753Z', '#b6bfe7')
  paint('M-42 680 Q-74 753 -105 778 L-79 774Z M-19 682 L-52 775 L-29 780Z M12 681 L16 771 L56 775Z', white)
  trace('M-144 736 L-107 755 L-109 775 L-66 768 Q-32 790 4 768 L59 773 L79 755 L112 749', '#78bce9', 6)
  paint('M-65 658 Q-9 671 63 648 L70 666 Q-1 688 -76 673Z', blue, 3, seam)
  paint('M-55 487 L-113 530 Q-64 575 -76 641 Q-12 607 26 627 L75 610 Q52 582 91 543 L38 500Z', cloth, 4, seam)
  paint('M-77 630 Q-51 605 -48 562 Q-34 597 26 623 Q-24 605 -77 630', white)
  paint('M-42 469 L-47 522 L8 558 L34 505 L23 462Z', '#ffcfbf', 3, peach)
  paint('M-85 505 L-53 488 L0 541 L34 496 L66 516 L7 570Z', blue, 3, seam)
  trace('M-75 506 L0 557 L54 512', white, 4)
  paint('M-2 550 Q-61 511 -46 577 Q-41 593 -5 562 L13 618 L34 628 L42 607 L8 559 Q53 578 45 537 Q43 519 -2 550Z', blue, 3.6, seam)
  trace('M-34 552 L-7 556 L-30 568 M13 551 L34 541 M10 576 L24 605', '#5783c5', 3)
  paint(disk(0, 554, 12), '#92e7ff', 3, seam)
  glint(-3, 550, 0.32)
  cloud(25, 598, 0.29)

  // Puffy sleeves and the near arm crossing under the tie.
  paint('M61 510 Q98 486 146 502 L158 560 Q82 594 60 556', cloth, 4, seam)
  paint('M-80 511 C-118 491 -145 544 -120 581 L-94 607 L-44 572 Q-48 527 -80 511', cloth, 4, seam)
  paint('M-116 580 Q-91 548 -49 556 L-41 574 Q-77 575 -99 604Z', blue, 3, seam)
  trace('M-110 585 Q-89 557 -48 564', white, 3)
  paint('M-92 596 Q-48 650 65 701 L83 657 Q-7 623 -51 576 Q-75 579 -92 596Z', fade(-36, 645, -16, 615, '#ffc3bc', '#ffebdf', '#fff7ed'), 3.5, peach)
  paint('M-57 665 Q-118 686 -160 811 L-126 793 L-113 826 Q-107 724 -57 665Z', cloth, 3, seam)
  trace('M-68 683 Q-109 724 -119 799', '#89cdef', 4)

  // Tilt the whole portrait together, including the wisps and face shadows.
  local(c, 0, 300, 1, () => {
    c.translate(0, -300)
    for (const side of [-1, 1]) {
      local(c, 0, 0, side, () => {
        paint(disk(198, 201, 65), fade(199, 146, 220, 258, white, '#eef1ff', '#c2c8ee'), 4, strand)
        paint('M153 182 Q185 251 255 211 Q244 260 177 257Z', '#bfc2ed85')
        trace('M184 155 Q232 142 249 192', white, 8)
        trace('M205 145 Q245 151 251 185 M247 227 Q221 250 194 236', '#bcbdda', 2)
        paint('M169 233 Q217 269 250 228 Q265 251 244 254 Q236 277 220 264 Q205 281 196 265 Q167 269 169 233Z', fade(213, 235, 219, 276, '#e2fcff', '#7dd2fb', '#759bdf'), 3, '#627fa9')
        glint(232, 251, 0.37)
      }, 0, 1)
    }

    paint('M-180 346 C-235 322 -219 417 -173 406Z M173 342 C223 326 214 398 171 404', '#ffcbbb', 4, peach)
    paint('M-183 263 C-181 353 -192 411 -135 453 Q-70 503 8 501 C106 498 181 459 183 395 L181 247 Q-6 113 -183 263Z', fade(0, 259, 0, 500, '#f6b9b3', '#fff1e5', '#fff6ed', '#ffe7de'), 4.5, '#6d414e')
    paint('M-165 365 Q-135 333 -106 258 Q-107 321 -73 359 Q-89 314 -62 269 Q-42 346 53 359 L46 346 Q119 355 150 289 L170 391 L181 237 L-160 211Z', '#efa6ac65')
    for (const side of [-1, 1]) {
      local(c, 0, 0, side, () => {
        glow(117, 419, 65, 34, '#ff858fb0')
        for (const x of [97, 109, 121, 133])
          trace(`M${x} 414 l-7 11`, '#e4868d', 2.3)
        paint(disk(140, 413, 3), white)
      }, 0, 1)
    }

    // Clip the iris to the lash silhouette, leaving the lower lid open.
    const eye = new Path2D('M-150 364 Q-102 301 -33 372 Q-54 425 -110 409 Q-142 402 -150 364Z')
    paint(eye, fade(0, 342, 0, 406, '#bfb8d7', white, white))
    c.save()
    c.clip(eye)
    paint(disk(-90, 369, 40), fade(0, 343, 0, 410, '#1d3978', '#36a9f7', '#98ecff'), 4, '#353960')
    paint('M-127 370 Q-100 414 -53 370 Q-66 424 -113 400Z', '#98ecff')
    paint('M-109 356 C-113 403 -74 393 -73 361 Q-78 320 -109 356Z', fade(0, 350, 0, 388, '#151934', '#395cc5'))
    glow(-91, 399, 28, 15, '#e4ffff')
    paint('M-138 366 Q-103 340 -46 365 L-54 320 H-134Z', '#24204d80')
    paint('M-123 379 Q-120 390 -112 392 L-117 383 M-69 392 L-60 378 L-59 386', '#f3ffff')
    paint(disk(-66, 354, 13), white)
    paint(disk(-115, 377, 5), white)
    paint(disk(-76, 387, 3), white)
    glint(-102, 389, 0.39)
    glint(-57, 373, 0.23)
    c.restore()
    const lash = '#481f32'
    paint('M-26 377 Q-85 310 -140 364 L-146 385 Q-154 376 -155 362 Q-166 360 -173 345 Q-160 352 -149 347 L-164 330 Q-148 340 -131 338 C-91 316 -42 342 -26 377', lash)
    paint('M-149 344 Q-137 335 -151 318 Q-132 328 -133 341 M-129 336 Q-127 325 -134 318 Q-120 325 -118 334', lash)
    trace('M-127 342 Q-96 326 -66 344', '#995365', 2.8)
    paint('M-128 397 Q-113 407 -84 410 Q-111 415 -128 397', plum)
    trace('M-127 403 l-3 4 M-118 408 l-2 4 M-108 411 l-1 3', '#79485b', 2.6)
    paint('M38 389 Q79 329 132 365 Q144 371 158 358 Q156 370 144 375 L159 375 Q149 385 135 384 Q87 359 38 389', lash)
    paint('M120 363 Q137 366 142 349 Q144 367 133 373', lash)
    trace('M55 366 Q85 342 117 357', '#a06173', 2.6)
    paint('M-6 404 Q0 400 4 405 Q0 406 -6 404', '#e69a90')

    const smile = new Path2D('M-43 445 C-44 423 -26 425 -14 430 Q-7 434 1 429 C16 422 44 428 41 444 C37 490 -39 492 -43 445Z')
    paint(smile, fade(0, 427, 0, 480, '#bb4c61', '#ff8585'))
    c.save()
    c.clip(smile)
    paint('M-44 459 Q-15 431 18 450 Q38 455 40 479 H-44Z', fade(0, 443, 0, 477, '#ff9693', '#ffcfbb'))
    paint('M-34 427 Q-30 439 -24 442 L-16 427Z', white, 2, '#af6268')
    trace('M-21 465 l7 3', '#ffe0d1', 3)
    c.restore()
    line(c, smile, '#894553', 3.6)

    // Crown, translucent fringe, and the long lock sweeping over the sleeve.
    const silk = fade(-12, 105, 9, 428, '#fdfeff', '#f6f5ff', '#e7ecfc', '#cbd3f5')
    paint('M-182 388 C-259 208 -128 87 1 93 C165 87 263 250 170 418 Q173 383 149 276 Q139 311 105 342 L115 318 Q80 353 28 347 L37 337 Q22 346 -4 342 Q-53 292 -53 209 Q-84 272 -75 342 Q-100 313 -102 236 Q-147 303 -182 388Z', silk, 3.7, strand)
    paint('M-51 202 Q-44 282 29 346 L-3 341 Q-45 301 -51 202 M70 180 Q105 296 41 339 Q84 286 70 180 M-104 233 Q-91 301 -80 316 Q-93 244 -57 192 Q-88 218 -104 233', '#c1c5ee99')
    paint('M-127 178 C-207 247 -203 420 -149 467 Q-164 433 -159 391 C-152 517 -72 633 18 653 Q-148 662 -191 467 Q-193 493 -181 525 C-243 428 -219 240 -127 178', silk, 3.2, strand)
    paint('M-191 311 Q-184 554 -47 629 Q-147 588 -173 477 Q-198 427 -191 311', '#bfc3ea99')
    paint('M-170 453 Q-126 600 -4 648 Q-138 625 -170 453', white)
    paint('M131 176 Q239 281 162 441 Q190 419 202 379 Q201 408 189 446 Q259 330 189 224', silk, 3.2, strand)
    paint('M151 235 Q167 285 151 333 L145 289 Q134 321 110 336 Q161 261 123 182Z', '#c7caef99')
    trace('M-162 357 Q-177 220 -76 142 M-53 207 Q-40 172 -14 156 M113 318 Q145 249 105 179 M37 337 Q60 312 60 272 M-135 546 Q-101 609 -39 630', '#aaa9cd', 2)
    paint('M-85 332 Q-64 224 -13 187 Q-74 253 -85 332 M19 187 Q-1 281 24 321 Q-14 287 19 187 M183 279 Q201 348 176 393 Q210 353 183 279', '#ffffffb0')
    paint('M-157 198 Q-36 61 145 173 L108 161 L119 179 Q65 151 32 158 L39 147 Q-9 142 -52 165 L-51 155 Q-94 164 -157 198', '#ffffffdb')
    glow(-38, 141, 97, 29, white)
    trace('M-201 350 Q-193 263 -145 219 M-55 151 Q-4 126 52 139 M150 192 Q186 233 192 298', '#ffffffcd', 4)
    paint('M-145 309 Q-107 276 -55 307 Q-107 289 -145 309 M52 306 Q97 269 134 294 Q96 283 52 306', '#77567896')
    paint('M15 108 C-18 46 30 37 58 55 C98 80 82 5 133 26 Q144 31 148 42 C96 21 127 107 58 76 Q14 54 26 113', fade(44, 32, 54, 108, white, '#f6faff', '#c5c7ec'), 3.2, strand)
    trace('M14 75 Q16 51 45 60', white, 5)

    local(c, -154, 255, 1, () => {
      paint('M-35 2 L0 -37 L35 2 L1 42Z', '#8992cf', 3, '#828ac1')
      paint('M-35 -4 L0 -41 L35 -4 L0 34Z', fade(0, -38, 0, 34, white, '#bbf5ff', '#5dc5f6'), 2.8, '#6baadc')
      paint('M17 -15 L2 -29 L-23 -5 L-1 21 L21 2 L14 -6 L-3 -5 L-3 3 L6 3 L0 9 L-12 -5 L1 -18 L10 -9Z', white, 2, '#6e9cda')
      paint('M24 -32 L33 -49 L39 -32 L33 -17Z', '#83d6fa')
      glint(33, -32, 0.46)
      glint(-31, 17, 0.33)
    }, 0.19)
  }, 0.095)
  cloud(-217, 469, 0.84)
  cloud(-158, 504, 0.49)
  glint(-247, 505, 0.43)

  // The lower hand cups the near edge. The other peeks over the top roller.
  paint('M54 655 Q102 644 118 682 L108 712 Q79 715 49 697', '#ffe9da', 3.5, peach)
  local(c, 181, 639, 1, () => {
    const gold = '#ffdc88'
    for (const y of [-187, 187]) {
      local(c, 0, y, 1, () => {
        paint('M-82 -8 H82 Q89 0 82 8 H-82 Q-89 0 -82 -8Z', fade(0, -8, 0, 8, '#ffc36a', '#fff5b8', '#cb713e'), 3, '#984132')
      })
    }
    paint('M-72 -189 Q0 -194 72 -189 V189 Q0 194 -72 189Z', fade(-72, -15, 72, 10, '#b92a32', '#f45c47', '#e2443b', '#da3432', '#ab2733'), 4, '#87283b')
    trace('M-64 -181 H64 V181 H-64Z', gold, 3)
    trace('M-58 -175 H58 V175 H-58Z', '#ffb976', 1.6)
    for (const x of [-46, 46]) {
      for (const y of [-162, 162]) {
        paint(disk(x, y, 5), gold)
        paint(disk(x - Math.sign(x) * 7, y, 3), gold)
        paint(disk(x, y - Math.sign(y) * 7, 3), gold)
      }
    }

    // Hand-lettered 万物皆有趣 in a common 48-unit em, with tapered brush exits.
    const glyphs = [
      'M-21 -14 Q-4 -13 19 -18 M-4 -13 Q-6 11 -21 19 M-5 -2 L13 -5 Q12 13 6 20 L-2 15',
      'M-19 -13 L-22 0 M-19 -6 L-6 -9 M-12 -20 L-13 20 M-22 9 L-5 1 M3 -19 Q1 -9 -4 -4 M1 -11 L21 -13 Q20 14 15 20 L9 17 M6 -9 Q3 4 -4 9 M14 -10 Q10 10 -2 18',
      'M-15 -19 L-16 -3 L-4 -7 M-14 -13 L-4 -15 M4 -20 Q1 -2 6 -3 Q22 -1 20 -8 M5 -11 L17 -17 M-4 -4 L-9 2 M-13 2 L-12 21 M-13 2 L13 0 L12 20 M-10 10 L9 9 M-11 18 L11 17',
      'M-21 -10 L20 -14 M-3 -21 Q-6 -5 -22 7 M-9 0 L-10 20 M-9 -2 L13 -4 L13 20 L7 17 M-8 5 L11 4 M-8 12 L11 11',
      'M-20 -11 L-8 -13 M-14 -19 L-14 -4 M-22 -2 L-7 -5 M-14 -2 L-14 13 M-13 5 L-8 3 M-20 5 L-23 18 M-19 10 Q-4 22 22 18 M-6 -16 L9 -18 M-3 -15 L-3 8 M5 -16 L5 12 M-3 -9 L4 -10 M-3 -2 L4 -3 M-7 10 L5 5 M10 -10 L20 -12 Q18 2 9 11 M10 -6 Q14 5 22 9',
    ]
    const tips = [
      'M-7 4 Q-12 17 -26 22 L-13 11 M-21 -11 L-26 -18 L-13 -16',
      'M10 -1 Q8 13 -5 21 L3 11 M-17 5 L-25 8 L-22 12',
      'M-17 -4 L-13 1 L-3 -8 M13 -15 L18 -20 L20 -15 L7 -11',
      'M-8 -2 Q-13 7 -26 10 L-14 0 M12 16 L3 14 L12 22',
      'M-4 16 Q13 22 26 17 L15 16 M14 4 L25 11 L20 11',
    ]
    glyphs.forEach((glyph, i) => {
      local(c, 0, (i - 2) * 63, 1.19, () => {
        const weight = i === 4 ? 3.6 : i === 0 ? 6.8 : 4.9
        trace(glyph, '#ff9874', weight + 1.5)
        trace(glyph, '#391923', weight)
        paint(tips[i]!, '#391923')
        c.translate(0.9, -0.9)
        trace(glyph, '#391923', weight * 0.62)
      }, -0.045)
    })

    paint('M-44 -192 C-46 -215 -29 -220 -26 -203 C-19 -219 -6 -207 -10 -191 Q-12 -181 -24 -188 Q-35 -179 -44 -192Z', '#ffe8da', 3, peach)
    trace('M-26 -203 L-27 -192', '#dc9287', 2.5)
    paint('M-85 60 Q-76 42 -59 48 Q-50 53 -57 61 C-45 65 -51 75 -58 76 Q-55 94 -78 88 L-87 81', '#ffecdd', 3, peach)
    trace('M-57 61 l-11 2 M-58 76 l-10 1', '#df948a', 2.4)
    glint(62, -125, 0.43)
    glint(-60, 141, 0.32)
  }, 0.29)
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
    local(c, 512, 0, 1.14, () => xiaoyun(c), 0, 0.99)
    fill(c, new Path2D('M240 928 H784 L752 997 H272Z'), '#355d94')
    label(c, 'SAIER · 小云 15CM', 512, 978, 43, '#f7fbff', 'PingFang SC, Hiragino Sans GB, Georgia, serif')
    star(296, 961, 0.56)
    star(728, 961, 0.56)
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
          local(c, 348, 178, 0.64, () => xiaoyun(c))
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
                local(c, 149, 22, 0.36, () => xiaoyun(c))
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
    local(portrait, romantic ? 505 : 544, romantic ? 304 : 217, romantic ? 0.57 : 0.67, () => xiaoyun(portrait))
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
  flatStock: boolean,
  vinyl: boolean,
): CanvasRenderingContext2D[] {
  const size = 1024
  const c = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
  const mask = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
  c.canvas.width = mask.canvas.width = size
  c.canvas.height = mask.canvas.height = size

  const isAcrylic = preset === stand
  c.clearRect(0, 0, size, size)
  if (!isAcrylic) {
    c.fillStyle = vinyl ? '#fffefa' : '#f8f6f0'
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
    if (!flatStock && (preset === 'badge_58_circle' || preset === heart)) {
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
  gl_Position=vec4(world.xy*uFrame.xy+vec2(0.,uFrame.z*w),-world.z*.10,w);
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
uniform bool uStudio, uDark, uStand, uGlare;
uniform vec3 uPunch;
uniform int uPrintMode;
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
  if(uStand && uPunch.z==0.) bg+=vec3(.01,.12,.14)*exp(-6.*sq(length(q)-.84));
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
  if(uPunch.z>0. && (material!=4 || uv.x<.2) && distance(model.xy,uPunch.xy)<uPunch.z) discard;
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
  vec2 linerUV=vec2(uv.x+uv.y,uv.x-uv.y)*5.;
  vec2 linerAA=max(fwidth(linerUV),vec2(.001));
  float sheetWidth=fwidth(model.z)*2450.;
  float grain=hash(floor(uv*1120.))-.5;
  vec3 dx=dFdx(world),dy=dFdy(world);
  vec3 sx=cross(dy,N),sy=cross(N,dx);
  float det=dot(dx,sx);
  vec3 slope=(dFdx(mask)*sx+dFdy(mask)*sy)*sign(det)/max(abs(det),1.e-9);
  if(material==4 || material==6){
    bool isBase=(material==6);
    float cutEdge=clamp(uv.x,0.,1.);
    float depthT=clamp(uv.y,0.,1.);
    float nv=sat(dot(N,V));
    float nl=sat(dot(N,L));
    float nh=sat(dot(N,H));
    // PMMA acrylic IOR = 1.49 -> F0 = 0.0387
    float F=fresnel(vec3(.0387),nv).r;
    vec3 R=reflect(-V,N);
    vec3 reflFlat=environment(R,.015);
    vec3 reflEdge=environment(R,.035);
    // Internal ray entering the flat slab face and reflecting off the cut sidewall (true TIR!)
    vec3 entryN=normalize(uRotation*vec3(0.,0.,gl_FrontFacing?1.:-1.));
    vec3 insideRay=refract(-V,entryN,1./1.49);
    float cosI=abs(dot(insideRay,N));
    float sinT2=1.49*1.49*(1.-cosI*cosI);
    float tir=smoothstep(.95,1.03,sinT2);
    vec3 internalRefl=environment(reflect(insideRay,N),.025);
    float innerCrease=exp(-sq((cutEdge-.44)/.08));
    float outerLip=exp(-sq((cutEdge-.84)/.075));
    float wallMask=smoothstep(.86,.98,cutEdge);
    float bevelMask=smoothstep(.28,.46,cutEdge)*(1.-wallMask);
    float flatMask=1.-smoothstep(.15,.38,cutEdge);
    float wallRim=sat(exp(-sq(depthT/.15))+exp(-sq((1.-depthT)/.15)));
    float wallCore=1.-wallRim;
    float specKey=ggx(nh,nv,nl,.038)*nl*.55;
    float highlight=smoothstep(2.2,7.,reflFlat.g);
    // 1. Water-clear polished PMMA face (ZERO diffuse white pedestal -> no milky haze!)
    float flatAlpha=clamp(.008+.11*F+.035*highlight,.008,.12);
    vec3 flatRgb=reflFlat*(F*.72+.006)+vec3(specKey*.16);
    // 2. Subtle cool optical absorption for cut bevels & walls
    vec3 pmmaTint=exp(-vec3(.18,.06,.03)*(.14+.52*wallMask));
    // Chamfered bevel: crisp dark-cool inner border crease + specular outer lip
    float edgeDarkCard=1.-smoothstep(.25,1.15,internalRefl.g);
    float bevelAlpha=clamp(.16+.28*innerCrease+.22*outerLip+.24*F+.14*tir,.14,.74);
    vec3 bevelRgb=mix(pmmaTint*(.18+.38*internalRefl),pmmaTint*(.55+.35*reflEdge),outerLip)
      +vec3(specKey*.48);
    if(!uDark) bevelRgb=mix(bevelRgb,vec3(.09,.12,.16),.42*innerCrease*edgeDarkCard+.18*innerCrease);
    // Vertical laser-cut sidewall: genuine TIR brilliance + crisp dark/bright contrast border
    float wallAlpha=clamp(.32+.28*tir+.18*wallRim+.20*F,.28,.86);
    vec3 wallRgb=pmmaTint*(internalRefl*(.32+.58*tir)+reflEdge*.22)*wallCore
      +pmmaTint*(.62+.38*reflEdge)*wallRim*.55
      +vec3(specKey*.65);
    if(!uDark) wallRgb=mix(wallRgb,vec3(.10,.14,.19),.38*wallCore*edgeDarkCard);
    if(!gl_FrontFacing && (wallMask>.2 || bevelMask>.2)){
      // Shifted back-edge TIR contour seen through the clear acrylic margin
      wallAlpha=min(.90,wallAlpha+.10);
      bevelAlpha=min(.80,bevelAlpha+.08);
      vec3 backEdge=uDark?vec3(.18,.22,.28):vec3(.10,.13,.18);
      wallRgb=mix(wallRgb,backEdge,.26*wallCore);
      bevelRgb=mix(bevelRgb,backEdge,.24*innerCrease);
    }
    vec3 rgb=flatRgb*flatMask+bevelRgb*bevelMask+wallRgb*wallMask;
    float alpha=flatAlpha*flatMask+bevelAlpha*bevelMask+wallAlpha*wallMask;
    // 3. Localized diagonal prismatic rainbow glare (strictly gated by uGlare, never on neutral base!)
    if(uGlare && !isBase){
      float diag=dot(model.xy,vec2(.78,.62));
      float bandCenter=-.15+.42*R.x+.18*R.y;
      float diagBand=exp(-sq((diag-bandCenter)/.24));
      vec3 spectral=.5+.5*cos(diag*4.4+nv*5.2+dot(V,R)*1.8+vec3(0.,2.094,4.189));
      float flatStr=uFinish==3?.28:.11;
      float edgeStr=uFinish==3?.42:.20;
      float flatGate=diagBand*(.35+.65*smoothstep(.3,2.2,reflFlat.g));
      float edgeGate=diagBand*(.40+.60*tir);
      rgb+=spectral*(flatMask*flatStr*flatGate+(bevelMask*.75+wallMask)*edgeStr*edgeGate);
      alpha=clamp(alpha+flatMask*.04*flatGate+(bevelMask+wallMask)*.06*edgeGate,.012,.88);
    }
    outColor=vec4(film(rgb),alpha);
    return;
  }
  float outAlpha=1.;
  if(material==0 || material==5 || material==9){
    if(material==9 && any(greaterThan(abs(uv-.5),vec2(.5)))){
      base=vec3(1.,.993,.976);
      mask=0.;
    }
    bool isBack=(material==5);
    bool isWhiteBack=uStand && uPrintMode==1 && isBack;
    bool isTranslucent=uStand && uPrintMode==2;
    if(isWhiteBack){
      base=vec3(.95,.95,.93);
      rough=.62;
      outAlpha=smoothstep(.08,.55,art.a);
    }else if(isTranslucent){
      float lum=dot(base,vec3(.299,.587,.114));
      base=mix(base,pow(art.rgb,vec3(1.85)),.25);
      outAlpha=art.a*mix(.58,.84,1.-lum);
      if(uFinish==4){
        rough=.78;
        coatWeight=.06;
      }else if(uFinish==0){
        coatWeight=.88;
        coatRoughness=.04;
        rough=.28;
      }else if(uFinish==1){
        float gold=smoothstep(.18,.77,mask);
        base=mix(base,pow(vec3(229,185,92)/255.,vec3(2.2)),gold);
        rough=mix(.36,.11,gold);
        metallic=.92*gold;
      }else if(uFinish==2){
        rough=.32;
        coatWeight=.72;
        vec3 h=transpose(uRotation)*normalize(H+.037*vec3(sin(uTime),cos(uTime*.73),0));
        extra=(flakes(uv*128.,h,11.)+flakes(uv*238.,h,5.)*.59)*(.64+mask);
      }else{
        float nv=sat(dot(N,V)),nh=sat(dot(N,H));
        float phase=22.*nv+14.*nh+dot(uv,vec2(8.,-10.));
        vec3 spectral=.5+.5*cos(phase*vec3(1.,1.17,1.38)+vec3(0.,2.,4.));
        extra=spectral*(.12+.48*mask+.18*sq(1.-nv))*(.32+nh*.30);
        rough=.22;
        coatWeight=.78;
      }
    }else{
      if(uStand) outAlpha=art.a;
      if(uFinish==4){
        rough=.78;
        coatWeight=.06;
        vec2 fiber=vec2(grain,hash(floor(uv*910.)+17.)-.5);
        N=normalize(N+uRotation*vec3(fiber*.09,0.));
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
        float strength=uStand?.06+.32*mask+.14*sq(1.-nv):.11+.64*mask+.25*sq(1.-nv);
        extra=spectral*strength*(uStand?.28+nh*.24:.34+nh*.32);
        metallic=uStand?.04+.30*mask:.16+.58*mask;
        rough=.21;
        coatWeight=.75;
      }
    }
    if(uStand && outAlpha<.02) discard;
  }else if(material==7){
    float lip=smoothstep(.56,1.,abs(2.*uv.y-1.));
    base=vec3(.98,.946,.886);
    extra=base*(.26+.40*lip);
    rough=.56;
  }else if(material==8){
    vec2 d=abs(fract(linerUV+.5)-.5);
    vec2 grid=(1.-smoothstep(vec2(0.),linerAA,d))*min(vec2(1.),.022/linerAA);
    float slitAA=max(fwidth(uv.x),.001);
    float slit=(1.-smoothstep(0.,slitAA*1.4,abs(uv.x-.5)))*.22;
    base=vec3(.84,.775,.665)*(1.+.036*grain-.24*max(grid.x,grid.y))*(1.-slit);
    extra=base*.08;
    rough=.80;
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
  vec3 L2=normalize(vec3(.56,.48,.92));
  float nl2=sat(dot(N,L2));
  vec3 f0=mix(vec3(.04),base,metallic);
  vec3 F=fresnel(f0,dot(V,H));
  vec3 R=reflect(-V,N);
  float lightTerm=uStand?.34+.46*nl+.28*nl2+.06*max(0.,N.y):.27+.58*nl+.08*N.y;
  if(material==9) lightTerm+=.22;
  vec3 diffuse=(1.-F)*(1.-metallic)*base*lightTerm;
  vec3 spec=environment(R,rough)*fresnel(f0,nv)*(.97-.72*rough);
  spec+=F*ggx(nh,nv,nl,rough)*nl*.36;
  if(material==9){
    spec*=.72;
    coatWeight*=.65;
  }
  if(uStand) spec*=mix(.14,.68,metallic);
  vec3 coat=environment(R,coatRoughness)*fresnel(vec3(.04),nv);
  coat+=vec3(.014*ggx(nh,nv,nl,coatRoughness)*nl);
  outColor=vec4(film(diffuse+spec+coatWeight*coat*(uStand?.04:1.)+extra),outAlpha);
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
  const cache = new Map<string, { textures: WebGLTexture[], coverage128: Uint8Array | null }>()
  const contourCache = new Map<string, { contour: Array<[number, number]>, tabCenterX: number } | null>()
  function release() {
    gl.deleteProgram(program)
    gl.deleteBuffer(positions)
    gl.deleteBuffer(elements)
    gl.deleteVertexArray(vao)
    for (const entry of cache.values()) entry.textures.forEach(t => gl.deleteTexture(t))
    cache.clear()
    contourCache.clear()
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
    punch: loc('uPunch'),
    printMode: loc('uPrintMode'),
    glare: loc('uGlare'),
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
  let boundsPoints: number[] = []
  let key = ''
  function render({
    preset,
    template,
    contour: productionContour,
    thicknessMm = 0.32,
    finish,
    yaw,
    pitch,
    spineMm,
    softProof,
    isDark,
    timeSec,
    artworkSource,
    foilMaskSource,
    artworkVersion,
    acrylicDieCut = true,
    acrylicMarginMm = 3.5,
    acrylicTranslucent,
    acrylicPrintMode,
    acrylicGlare = true,
  }: PrintMockup3DRenderParams) {
    const resolvedPrintMode: AcrylicPrintMode = acrylicPrintMode
      ?? (acrylicTranslucent ? 'translucent' : 'double_sided')
    const printModeId = resolvedPrintMode === 'double_sided' ? 0 : (resolvedPrintMode === 'white_back' ? 1 : 2)
    const sheet = !!template && (template.category === 'paper'
      || (template.category === 'book' && !template.spine_width_mm)
      || (template.category === 'badge' && template.shape === 'rounded_rect'))
    const punch = preset === stand ? template?.punch_hole_mm : null
    const mm = preset === book && !sheet
      ? template?.spine_width_mm ?? Math.max(2, Math.min(20, Math.round(spineMm * 2) / 2))
      : 0
    const pageWidth = template?.trim_width_mm ?? 182
    const pageHeight = template?.trim_height_mm ?? 257
    const longest = Math.max(pageWidth, pageHeight, mm)
    const punchY = punch ? (0.905 * pageHeight - 1.7 * punch.offset_top_mm) / longest : 0
    const punchRadius = punch ? 0.85 * punch.diameter_mm / longest : 0
    const dieCutActive = preset === stand && acrylicDieCut
    const marginQ = dieCutActive ? Math.max(15, Math.min(80, Math.round(acrylicMarginMm * 10))) : 0
    const vinyl = !!template && isDieCutSticker(template)
    const printKey = artworkSource
      ? `${preset}:${mm}:${softProof}:${sheet}:${vinyl}:ext:${artworkVersion ?? 0}:${foilMaskSource ? 1 : 0}`
      : `${preset}:${mm}:${softProof}:demo`
    const artSourceKey = artworkSource ? `ext:${artworkVersion ?? 0}` : 'demo'
    const cut = vinyl && productionContour && productionContour.pointsNorm.length >= 6
      ? productionContour.pointsNorm
      : undefined
    const stockKey = template ? [template.id, template.trim_width_mm, template.trim_height_mm, template.corner_radius_mm, punch?.offset_top_mm, punch?.diameter_mm].join(':') : ''
    const shape = sheet
      ? `sheet:${stockKey}:${template?.bleed_mm}:${thicknessMm}:${cut?.join(';') ?? 'trim'}`
      : preset === stand
        ? `${preset}:${dieCutActive ? 1 : 0}:${marginQ}:${artSourceKey}:${stockKey}`
        : `${preset}:${mm}:${stockKey}`
    gl.useProgram(program)
    gl.bindVertexArray(vao)
    let entry = cache.get(printKey)
    if (!entry) {
      const sheets = artworkSource
        ? prepareExternalArtwork(artworkSource, foilMaskSource, preset, softProof, sheet, vinyl)
        : artwork(preset, softProof, mm)
      const textures: WebGLTexture[] = []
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
      let coverage128: Uint8Array | null = null
      if (preset === stand && sheets[0]) {
        const w0 = sheets[0].canvas.width
        const h0 = sheets[0].canvas.height
        const full = sheets[0].getImageData(0, 0, w0, h0).data
        coverage128 = downsampleAlphaCoverage(full, w0, h0, 128, true)
      }
      if (cache.size >= 4) {
        const [old, oldEntry] = cache.entries().next().value!
        cache.delete(old)
        oldEntry.textures.forEach(t => gl.deleteTexture(t))
      }
      entry = { textures, coverage128 }
      cache.set(printKey, entry)
    }
    if (key !== shape) {
      mesh = new Mesh()
      if (sheet && template) {
        mesh.sheet(template, cut, thicknessMm)
      }
      else if (preset === book) {
        mesh.cover(mm, pageWidth, pageHeight)
        if (longest > pageHeight) {
          const k = pageHeight / longest
          mesh.scale(k, k, k)
        }
      }
      else if (preset === stand) {
        let dieCut: { contour: Array<[number, number]>, tabCenterX: number } | null = null
        if (dieCutActive && entry.coverage128) {
          const cKey = `${artSourceKey}:${marginQ}:${stockKey}`
          if (contourCache.has(cKey)) {
            dieCut = contourCache.get(cKey) ?? null
          }
          else {
            const marginRatio = Math.max(0.012, Math.min(0.12, (marginQ / 10) / (template?.trim_height_mm ?? 150)))
            const extracted = extractDieCutContourFromAlpha(entry.coverage128, 128, {
              marginRatio,
              gridSize: 128,
              includeStandeeTab: !punch,
              punchHole: punch && template
                ? { cxNorm: 0.5, cyNorm: punch.offset_top_mm / template.trim_height_mm, radiusNorm: punch.diameter_mm / template.trim_width_mm }
                : null,
            })
            if (extracted) {
              dieCut = {
                contour: extracted.pointsNorm,
                tabCenterX: (extracted.tabCenterXNorm - 0.5) * 1.12,
              }
            }
            if (contourCache.size >= 8) {
              const oldest = contourCache.keys().next().value!
              contourCache.delete(oldest)
            }
            contourCache.set(cKey, dieCut)
          }
        }
        mesh.acrylic(dieCut, !punch)
        if (template) {
          mesh.scale(1.7 * pageWidth / longest / 1.12, pageHeight / longest, 1)
          if (punch)
            mesh.punchWall(punchY, punchRadius)
        }
      }
      else {
        mesh.badge(preset === heart)
      }
      gl.bindBuffer(gl.ARRAY_BUFFER, positions)
      gl.bufferData(gl.ARRAY_BUFFER, new Float32Array(mesh.vertices), gl.STATIC_DRAW)
      gl.bufferData(gl.ELEMENT_ARRAY_BUFFER, new Uint32Array(mesh.indices), gl.STATIC_DRAW)
      // Sample a compact vertex hull once per geometry change for fast per-frame auto-framing.
      const firstVertex = template && dieCutActive ? mesh.glassVertexStart : 0
      const totalVerts = Math.floor(mesh.vertices.length / stride)
      const count = Math.max(0, totalVerts - firstVertex)
      const sampleStep = Math.max(1, Math.floor(count / 260))
      boundsPoints = []
      for (let vi = firstVertex; vi < totalVerts; vi += sampleStep) {
        const base = vi * stride
        boundsPoints.push(mesh.vertices[base]!, mesh.vertices[base + 1]!, mesh.vertices[base + 2]!)
      }
      if (count > 0 && (totalVerts - 1 - firstVertex) % sampleStep !== 0) {
        const lastBase = (totalVerts - 1) * stride
        boundsPoints.push(mesh.vertices[lastBase]!, mesh.vertices[lastBase + 1]!, mesh.vertices[lastBase + 2]!)
      }
      key = shape
    }
    entry.textures.forEach((texture, i) => {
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
    for (let i = 0; i < boundsPoints.length; i += 3) {
      const px = boundsPoints[i]!
      const py = boundsPoints[i + 1]!
      const pz = boundsPoints[i + 2]!
      const z = cy * pz - sy * px
      const w = 1 - (cp * z + sp * py) / 6
      const y = (cp * py - sp * z) / w
      const radial = Math.hypot(px, pz) / w
      bottom = Math.min(bottom, y)
      top = Math.max(top, y)
      width = Math.max(width, Math.abs((cy * px + sy * pz) / w), radial)
    }
    let left = Infinity
    let right = -Infinity
    for (let i = 0; i < boundsPoints.length; i += 3) {
      const px = boundsPoints[i]!
      const py = boundsPoints[i + 1]!
      const pz = boundsPoints[i + 2]!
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
    if (!mesh.freeform && (preset === book || sheet) && Math.abs(cy) > 0.25 && Math.abs(cp) > 0.45) {
      const edge = (x: number): Pair => {
        const z = mm / longest * Math.sign(sp + 0.00001) * Math.sign(cy)
        const depth = cy * z - sy * x
        const y = -Math.sign(cp) * pageHeight / longest
        const w = 1 - (cp * depth + sp * y) / 6
        return [(cy * x + sy * z) / w, (cp * y - sp * depth) / w]
      }
      const [x1, y1] = edge(-pageWidth / longest)
      const [x2, y2] = edge(pageWidth / longest)
      slope = (y2 - y1) / (x2 - x1)
      centerY = (y1 + y2) / 2
      left = x1
      right = x2
      radius = Math.abs(x2 - x1) * 0.52
    }
    gl.uniform1f(uniforms.floorSlope, slope)
    gl.uniform4f(uniforms.shadow, (left + right) / 2, centerY, radius, 0.056 + 0.04 * Math.abs(sp))
    gl.uniform1i(uniforms.dark, Number(isDark))
    gl.uniform3f(uniforms.punch, 0, punchY, punchRadius)
    gl.uniform1i(uniforms.stand, Number(preset === stand))
    gl.uniform1i(uniforms.printMode, preset === stand ? printModeId : 0)
    gl.uniform1i(uniforms.glare, Number(preset === stand && acrylicGlare))
    gl.uniform1i(uniforms.finish, ['glossy', 'foil', 'glitter', 'holo', 'matte'].indexOf(finish))
    gl.uniform1f(uniforms.time, timeSec)
    gl.viewport(0, 0, gl.drawingBufferWidth, gl.drawingBufferHeight)
    gl.clear(gl.DEPTH_BUFFER_BIT)
    gl.disable(gl.DEPTH_TEST)
    gl.disable(gl.CULL_FACE)
    gl.uniform1i(uniforms.studio, 1)
    gl.drawArrays(gl.TRIANGLES, 0, 3)
    gl.uniform1i(uniforms.studio, 0)
    gl.enable(gl.DEPTH_TEST)
    const baseGlass = mesh.glassStart
    const slabGlass = mesh.slabGlassStart
    if (baseGlass >= 0 && slabGlass >= baseGlass) {
      const baseCount = slabGlass - baseGlass
      const slabCount = mesh.indices.length - slabGlass
      gl.enable(gl.BLEND)
      gl.blendFuncSeparate(gl.SRC_ALPHA, gl.ONE_MINUS_SRC_ALPHA, gl.ONE, gl.ONE_MINUS_SRC_ALPHA)
      gl.enable(gl.CULL_FACE)
      // 1. Back faces of clear oval base & socket
      gl.depthMask(false)
      gl.cullFace(gl.FRONT)
      if (baseCount > 0)
        gl.drawElements(gl.TRIANGLES, baseCount, gl.UNSIGNED_INT, baseGlass * 4)
      // 2. Back faces of die-cut standee acrylic slab
      if (slabCount > 0)
        gl.drawElements(gl.TRIANGLES, slabCount, gl.UNSIGNED_INT, slabGlass * 4)
      // 3. Artwork sandwich (front + back)
      gl.cullFace(gl.BACK)
      gl.depthMask(printModeId !== 2)
      gl.drawElements(gl.TRIANGLES, baseGlass, gl.UNSIGNED_INT, 0)
      // 4. Front faces of die-cut standee acrylic slab
      gl.depthMask(false)
      if (slabCount > 0)
        gl.drawElements(gl.TRIANGLES, slabCount, gl.UNSIGNED_INT, slabGlass * 4)
      // 5. Front faces of clear oval base & socket
      if (baseCount > 0)
        gl.drawElements(gl.TRIANGLES, baseCount, gl.UNSIGNED_INT, baseGlass * 4)
      gl.depthMask(true)
      gl.disable(gl.BLEND)
    }
    else {
      gl.enable(gl.CULL_FACE)
      gl.cullFace(gl.BACK)
      gl.drawElements(gl.TRIANGLES, mesh.indices.length, gl.UNSIGNED_INT, 0)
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
