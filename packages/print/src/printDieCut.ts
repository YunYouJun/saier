import type { PrintTemplateSpec } from './printTemplate'
import { effectivePrintCutPolicy, pointsToSvgPath, printTemplateTotalHeightMm, printTemplateTotalWidthMm } from './printTemplate'

/**
 * Shared mechanical dimensions (model space) keeping the standee plug tab and
 * acrylic base slot aligned independently of decorative die-cut margin.
 */
export const STANDEE_SOCKET_TOP_Y = -0.866
export const STANDEE_SOCKET_FLOOR_Y = -0.905
export const STANDEE_PLUG_TARGET_BOTTOM_Y = -0.903
export const STANDEE_SOCKET_HALF_W = 0.27
export const STANDEE_PLUG_HALF_W = 0.245
export const STANDEE_TAB_MAX_CENTER_X = 0.18

const ART_HALF_W = 0.56
const ART_HALF_H = 0.85
const ART_CENTER_Y = 0.055

const STANDEE_TAB_MIN_NORM_X = 0.5 - STANDEE_TAB_MAX_CENTER_X / (ART_HALF_W * 2)
const STANDEE_TAB_MAX_NORM_X = 0.5 + STANDEE_TAB_MAX_CENTER_X / (ART_HALF_W * 2)
const STANDEE_PLUG_BOTTOM_NORM_Y = 0.5 + (ART_CENTER_Y - STANDEE_PLUG_TARGET_BOTTOM_Y) / (ART_HALF_H * 2)
const STANDEE_PLUG_HALF_W_NORM = STANDEE_PLUG_HALF_W / (ART_HALF_W * 2)

/** Top punch-hole boss specification in normalized top-left artwork coordinates. */
export interface DieCutPunchHole {
  /** Horizontal hole center in normalized artwork space (`0..1`). */
  cxNorm: number
  /** Vertical hole center in normalized artwork space (`0..1`, top-down). */
  cyNorm: number
  /** Hole radius relative to the working contour grid size. */
  radiusNorm: number
}

/** Configuration options for automatic alpha-silhouette die-cut contour extraction. */
export interface DieCutContourOptions {
  /** Decorative margin around the alpha silhouette relative to grid size. Default: `0.055`. */
  marginRatio?: number
  /** Alpha threshold (`1..254`) marking opaque pixels. Default: `38` (~15%). */
  alphaThreshold?: number
  /** Optional horizontal margin ratio for anisotropic uniform-mm dilation on non-square sheets. */
  marginRatioX?: number
  /** Working square grid resolution for the distance field. Default: `128`. */
  gridSize?: number
  /** Number of Taubin smoothing iterations (lambda/mu pairs). Default: `6`. */
  smoothIterations?: number
  /** Maximum number of points in the returned closed contour. Default: `160`. */
  maxPoints?: number
  /** Attach a mechanically fitted bottom plug tab for the standee slot. Default: `false`. */
  includeStandeeTab?: boolean
  /** Optional 2D slot bounds in sheet coordinates. The 3D socket defaults stay in model space. */
  sheetTab?: { widthNorm: number, bottomNorm: number }
  /** Width of the bottom tab relative to artwork width (used when non-standee fallback applies). Default: `0.36`. */
  tabWidthRatio?: number
  /** Legacy bottom overshoot override (kept for API compatibility; standee tabs use shared mechanical constants). */
  tabBottomOvershoot?: number
  /** Optional top punch-hole boss for acrylic keychains. */
  punchHole?: DieCutPunchHole | null
}

/** Resolve the shared acrylic guide settings for a template. */
export function printTemplateDieCutOptions(tpl: PrintTemplateSpec, target: 'model' | 'sheet' = 'model'): DieCutContourOptions {
  const totalH = Math.max(1, printTemplateTotalHeightMm(tpl))
  const totalW = Math.max(1, printTemplateTotalWidthMm(tpl))
  const policy = effectivePrintCutPolicy(tpl)
  const marginRatio = policy.margin_mm != null
    ? Math.max(0.0005, Math.min(0.22, policy.margin_mm / totalH))
    : Math.max(0.02, Math.min(0.12, (tpl.bleed_mm || 3.5) / totalH))
  const marginRatioX = policy.margin_mm != null
    ? Math.max(0.0005, Math.min(0.22, policy.margin_mm / totalW))
    : undefined
  const punchHole = tpl.punch_hole_mm
    ? {
        cxNorm: 0.5,
        cyNorm: (tpl.bleed_mm + tpl.punch_hole_mm.offset_top_mm) / totalH,
        radiusNorm: Math.max(tpl.punch_hole_mm.diameter_mm, 3) / Math.min(totalW, totalH),
      }
    : null
  return {
    marginRatio,
    ...(marginRatioX !== undefined ? { marginRatioX } : {}),
    gridSize: 128,
    includeStandeeTab: Boolean(tpl.standee_slot_mm),
    sheetTab: target === 'sheet' && tpl.standee_slot_mm
      ? { widthNorm: tpl.standee_slot_mm.width_mm / totalW, bottomNorm: 1 - tpl.bleed_mm / totalH }
      : undefined,
    tabWidthRatio: tpl.standee_slot_mm ? Math.max(0.18, Math.min(0.55, tpl.standee_slot_mm.width_mm / totalW)) : 0.36,
    punchHole,
  }
}

/** Extracted single-loop die-cut contour in normalized top-left image space. */
export interface DieCutContourResult {
  /**
   * Closed outer contour (CW in Y-down image coords, CCW in Y-up model coords).
   * Coordinates use top-left `[0, 1]` artwork bounds and may legitimately exceed
   * `[0, 1]` by the decorative margin and bottom standee plug tab.
   */
  pointsNorm: Array<[number, number]>
  /** Shared horizontal center of the standee plug tab and slot, clamped to match `STANDEE_TAB_MAX_CENTER_X`. */
  tabCenterXNorm: number
  /** Axis-aligned bounding box `[minX, minY, maxX, maxY]` in normalized image space. */
  boundsNorm: [number, number, number, number]
  /** Whether a mechanical standee slot tab was integrated into the contour. */
  hasTab: boolean
}

const INF = 1e20

function clamp(v: number, min: number, max: number): number {
  if (!Number.isFinite(v))
    return min
  return Math.min(max, Math.max(min, v))
}

/**
 * Conservatively max-pools source RGBA alpha into a single-channel square
 * coverage grid using the same aspect-fit transform as the 3D artwork sampler,
 * preventing 1px hair strands or ahoge tips from vanishing before contour extraction.
 */
export function downsampleAlphaCoverage(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  gridSize = 128,
  contain = true,
): Uint8Array {
  const g = Math.max(8, Math.round(gridSize))
  const out = new Uint8Array(g * g)
  if (width <= 0 || height <= 0 || rgba.length < width * height * 4)
    return out

  const span = contain ? Math.max(width, height) : Math.min(width, height)
  const ox = (span - width) * 0.5
  const oy = (span - height) * 0.5

  for (let gy = 0; gy < g; gy++) {
    const fy0 = (gy / g) * span - oy
    const fy1 = ((gy + 1) / g) * span - oy
    if (fy1 <= 0 || fy0 >= height)
      continue
    const sy0 = Math.max(0, Math.floor(fy0))
    const sy1 = Math.min(height, Math.max(sy0 + 1, Math.ceil(fy1)))
    for (let gx = 0; gx < g; gx++) {
      const fx0 = (gx / g) * span - ox
      const fx1 = ((gx + 1) / g) * span - ox
      if (fx1 <= 0 || fx0 >= width)
        continue
      const sx0 = Math.max(0, Math.floor(fx0))
      const sx1 = Math.min(width, Math.max(sx0 + 1, Math.ceil(fx1)))
      let maxA = 0
      for (let sy = sy0; sy < sy1; sy++) {
        const row = sy * width
        for (let sx = sx0; sx < sx1; sx++) {
          const a = rgba[(row + sx) * 4 + 3]!
          if (a > maxA) {
            maxA = a
            if (maxA === 255)
              break
          }
        }
        if (maxA === 255)
          break
      }
      out[gy * g + gx] = maxA
    }
  }
  return out
}

/**
 * 1D squared Euclidean distance transform via Felzenszwalb-Huttenlocher
 * lower envelope of parabolas in O(n).
 */
function edt1d(
  f: Float64Array,
  n: number,
  out: Float64Array,
  v: Int32Array,
  z: Float64Array,
): void {
  let k = 0
  v[0] = 0
  z[0] = -INF
  z[1] = INF
  for (let q = 1; q < n; q++) {
    let s = 0
    while (true) {
      const r = v[k]!
      s = ((f[q]! + q * q) - (f[r]! + r * r)) / (2 * q - 2 * r)
      if (s <= z[k]! && k > 0)
        k--
      else
        break
    }
    k++
    v[k] = q
    z[k] = s
    z[k + 1] = INF
  }
  k = 0
  for (let q = 0; q < n; q++) {
    while (z[k + 1]! < q)
      k++
    const r = v[k]!
    const d = q - r
    out[q] = d * d + f[r]!
  }
}

function edt1dWeighted(
  f: Float64Array,
  n: number,
  w2: number,
  out: Float64Array,
  v: Int32Array,
  z: Float64Array,
): void {
  let k = 0
  v[0] = 0
  z[0] = -INF
  z[1] = INF
  for (let q = 1; q < n; q++) {
    let s = 0
    while (true) {
      const r = v[k]!
      s = ((f[q]! + w2 * q * q) - (f[r]! + w2 * r * r)) / (2 * w2 * (q - r))
      if (s <= z[k]! && k > 0)
        k--
      else
        break
    }
    k++
    v[k] = q
    z[k] = s
    z[k + 1] = INF
  }
  k = 0
  for (let q = 0; q < n; q++) {
    while (z[k + 1]! < q)
      k++
    const r = v[k]!
    const d = q - r
    out[q] = w2 * d * d + f[r]!
  }
}

function computeWeightedDistanceField(
  solid: Uint8Array,
  w: number,
  h: number,
  marginCellsX: number,
  marginCellsY: number,
): Float64Array {
  const w2x = 1 / Math.max(1e-6, marginCellsX * marginCellsX)
  const w2y = 1 / Math.max(1e-6, marginCellsY * marginCellsY)
  const dist2 = new Float64Array(w * h)
  const maxDim = Math.max(w, h)
  const f = new Float64Array(maxDim)
  const d = new Float64Array(maxDim)
  const v = new Int32Array(maxDim)
  const z = new Float64Array(maxDim + 1)

  for (let i = 0; i < solid.length; i++)
    dist2[i] = solid[i] ? 0 : INF

  for (let y = 0; y < h; y++) {
    const row = y * w
    for (let x = 0; x < w; x++)
      f[x] = dist2[row + x]!
    edt1dWeighted(f, w, w2x, d, v, z)
    for (let x = 0; x < w; x++)
      dist2[row + x] = d[x]!
  }

  for (let x = 0; x < w; x++) {
    for (let y = 0; y < h; y++)
      f[y] = dist2[y * w + x]!
    edt1dWeighted(f, h, w2y, d, v, z)
    for (let y = 0; y < h; y++)
      dist2[y * w + x] = d[y]!
  }

  return dist2
}

function computeSquaredDistanceField(solid: Uint8Array, w: number, h: number): Float64Array {
  const dist2 = new Float64Array(w * h)
  const maxDim = Math.max(w, h)
  const f = new Float64Array(maxDim)
  const d = new Float64Array(maxDim)
  const v = new Int32Array(maxDim)
  const z = new Float64Array(maxDim + 1)

  for (let i = 0; i < solid.length; i++)
    dist2[i] = solid[i] ? 0 : INF

  for (let y = 0; y < h; y++) {
    const row = y * w
    for (let x = 0; x < w; x++)
      f[x] = dist2[row + x]!
    edt1d(f, w, d, v, z)
    for (let x = 0; x < w; x++)
      dist2[row + x] = d[x]!
  }

  for (let x = 0; x < w; x++) {
    for (let y = 0; y < h; y++)
      f[y] = dist2[y * w + x]!
    edt1d(f, h, d, v, z)
    for (let y = 0; y < h; y++)
      dist2[y * w + x] = d[y]!
  }

  return dist2
}

function drawDisk(solid: Uint8Array, w: number, h: number, cx: number, cy: number, r: number): void {
  const r2 = r * r
  const x0 = Math.max(1, Math.floor(cx - r))
  const x1 = Math.min(w - 2, Math.ceil(cx + r))
  const y0 = Math.max(1, Math.floor(cy - r))
  const y1 = Math.min(h - 2, Math.ceil(cy + r))
  for (let y = y0; y <= y1; y++) {
    const dy = y - cy
    for (let x = x0; x <= x1; x++) {
      const dx = x - cx
      if (dx * dx + dy * dy <= r2)
        solid[y * w + x] = 1
    }
  }
}

function drawBridgeLine(
  solid: Uint8Array,
  w: number,
  h: number,
  x0: number,
  y0: number,
  x1: number,
  y1: number,
  radius: number,
): void {
  const dx = x1 - x0
  const dy = y1 - y0
  const steps = Math.max(1, Math.ceil(Math.hypot(dx, dy) * 1.5))
  for (let i = 0; i <= steps; i++) {
    const t = i / steps
    drawDisk(solid, w, h, x0 + dx * t, y0 + dy * t, radius)
  }
}

function bridgeDisconnectedIslands(
  solid: Uint8Array,
  w: number,
  h: number,
  marginCells: number,
): { mainCells: Int32Array, mainCount: number } {
  const dist2 = computeSquaredDistanceField(solid, w, h)
  const threshold2 = marginCells * marginCells
  const dilated = new Uint8Array(w * h)
  for (let i = 0; i < solid.length; i++) {
    if (dist2[i]! <= threshold2)
      dilated[i] = 1
  }

  const labels = new Int32Array(w * h)
  labels.fill(-1)
  const queue = new Int32Array(w * h)
  const compSolidCounts: number[] = []
  const compBoundaries: Array<Array<[number, number]>> = []

  let nextLabel = 0
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const startIdx = y * w + x
      if (!dilated[startIdx] || labels[startIdx] !== -1)
        continue
      const label = nextLabel++
      let head = 0
      let tail = 0
      queue[tail++] = startIdx
      labels[startIdx] = label
      let solidCount = 0
      const boundary: Array<[number, number]> = []

      while (head < tail) {
        const idx = queue[head++]!
        const cx = idx % w
        const cy = (idx - cx) / w
        if (solid[idx]) {
          solidCount++
          const isBoundary = cx === 0 || cx === w - 1 || cy === 0 || cy === h - 1
            || !solid[idx - 1] || !solid[idx + 1] || !solid[idx - w] || !solid[idx + w]
          if (isBoundary)
            boundary.push([cx, cy])
        }
        if (cx > 0 && dilated[idx - 1] && labels[idx - 1] === -1) {
          labels[idx - 1] = label
          queue[tail++] = idx - 1
        }
        if (cx + 1 < w && dilated[idx + 1] && labels[idx + 1] === -1) {
          labels[idx + 1] = label
          queue[tail++] = idx + 1
        }
        if (cy > 0 && dilated[idx - w] && labels[idx - w] === -1) {
          labels[idx - w] = label
          queue[tail++] = idx - w
        }
        if (cy + 1 < h && dilated[idx + w] && labels[idx + w] === -1) {
          labels[idx + w] = label
          queue[tail++] = idx + w
        }
      }

      compSolidCounts.push(solidCount)
      compBoundaries.push(boundary)
    }
  }

  // Strictly greater ensures deterministic first-maximum tie-breaking (matching Rust).
  let mainLabel = 0
  let maxSolid = -1
  for (let i = 0; i < compSolidCounts.length; i++) {
    if (compSolidCounts[i]! > maxSolid) {
      maxSolid = compSolidCounts[i]!
      mainLabel = i
    }
  }

  // Snapshot main-component solid cells before bridge lines mutate `solid` inside the dilated halo.
  const mainCells = new Int32Array(Math.max(1, maxSolid))
  let mainCount = 0
  for (let i = 0; i < solid.length; i++) {
    if (solid[i] && labels[i] === mainLabel)
      mainCells[mainCount++] = i
  }

  const mainBoundary = compBoundaries[mainLabel] ?? []
  const mainStride = Math.max(1, Math.floor(mainBoundary.length / 260))

  for (let i = 0; i < compSolidCounts.length; i++) {
    if (i === mainLabel || compSolidCounts[i]! < 12)
      continue
    const otherBoundary = compBoundaries[i]!
    if (!otherBoundary.length || !mainBoundary.length)
      continue
    const otherStride = Math.max(1, Math.floor(otherBoundary.length / 180))
    let bestD2 = INF
    let bestA: [number, number] = mainBoundary[0]!
    let bestB: [number, number] = otherBoundary[0]!
    for (let a = 0; a < mainBoundary.length; a += mainStride) {
      const pa = mainBoundary[a]!
      for (let b = 0; b < otherBoundary.length; b += otherStride) {
        const pb = otherBoundary[b]!
        const dx = pa[0] - pb[0]
        const dy = pa[1] - pb[1]
        const dd = dx * dx + dy * dy
        if (dd < bestD2) {
          bestD2 = dd
          bestA = pa
          bestB = pb
        }
      }
    }
    drawBridgeLine(solid, w, h, bestA[0], bestA[1], bestB[0], bestB[1], 1.1)
  }

  return { mainCells, mainCount }
}

interface EdgeSegment {
  aKey: number
  bKey: number
  ax: number
  ay: number
  bx: number
  by: number
}

function interpolateIso(a: number, b: number): number {
  const denom = a - b
  if (Math.abs(denom) < 1e-12)
    return 0.5
  return clamp(a / denom, 0.001, 0.999)
}

function extractMarchingSquaresLoops(phi: Float64Array, w: number, h: number): Array<Array<[number, number]>> {
  const edgeStride = w + 1
  const hKey = (x: number, y: number) => (y * edgeStride + x) * 2
  const vKey = (x: number, y: number) => (y * edgeStride + x) * 2 + 1

  const segments: EdgeSegment[] = []
  const adj = new Map<number, number[]>()

  const pushSeg = (aKey: number, ax: number, ay: number, bKey: number, bx: number, by: number): void => {
    const idx = segments.length
    segments.push({ aKey, bKey, ax, ay, bx, by })
    let list = adj.get(aKey)
    if (!list) {
      list = []
      adj.set(aKey, list)
    }
    list.push(idx)
  }

  for (let y = 0; y < h - 1; y++) {
    const row0 = y * w
    const row1 = (y + 1) * w
    for (let x = 0; x < w - 1; x++) {
      const p0 = phi[row0 + x]!
      const p1 = phi[row0 + x + 1]!
      const p2 = phi[row1 + x + 1]!
      const p3 = phi[row1 + x]!

      const mask = (p0 <= 0 ? 1 : 0) | (p1 <= 0 ? 2 : 0) | (p2 <= 0 ? 4 : 0) | (p3 <= 0 ? 8 : 0)
      if (mask === 0 || mask === 15)
        continue

      const topX = x + interpolateIso(p0, p1)
      const topY = y
      const topK = hKey(x, y)

      const rightX = x + 1
      const rightY = y + interpolateIso(p1, p2)
      const rightK = vKey(x + 1, y)

      const botX = x + interpolateIso(p3, p2)
      const botY = y + 1
      const botK = hKey(x, y + 1)

      const leftX = x
      const leftY = y + interpolateIso(p0, p3)
      const leftK = vKey(x, y)

      switch (mask) {
        case 1:
          pushSeg(topK, topX, topY, leftK, leftX, leftY)
          break
        case 2:
          pushSeg(rightK, rightX, rightY, topK, topX, topY)
          break
        case 3:
          pushSeg(rightK, rightX, rightY, leftK, leftX, leftY)
          break
        case 4:
          pushSeg(botK, botX, botY, rightK, rightX, rightY)
          break
        case 5: {
          const avg = (p0 + p1 + p2 + p3) * 0.25
          if (avg <= 0) {
            pushSeg(topK, topX, topY, rightK, rightX, rightY)
            pushSeg(botK, botX, botY, leftK, leftX, leftY)
          }
          else {
            pushSeg(topK, topX, topY, leftK, leftX, leftY)
            pushSeg(botK, botX, botY, rightK, rightX, rightY)
          }
          break
        }
        case 6:
          pushSeg(botK, botX, botY, topK, topX, topY)
          break
        case 7:
          pushSeg(botK, botX, botY, leftK, leftX, leftY)
          break
        case 8:
          pushSeg(leftK, leftX, leftY, botK, botX, botY)
          break
        case 9:
          pushSeg(topK, topX, topY, botK, botX, botY)
          break
        case 10: {
          const avg = (p0 + p1 + p2 + p3) * 0.25
          if (avg <= 0) {
            pushSeg(rightK, rightX, rightY, botK, botX, botY)
            pushSeg(leftK, leftX, leftY, topK, topX, topY)
          }
          else {
            pushSeg(rightK, rightX, rightY, topK, topX, topY)
            pushSeg(leftK, leftX, leftY, botK, botX, botY)
          }
          break
        }
        case 11:
          pushSeg(rightK, rightX, rightY, botK, botX, botY)
          break
        case 12:
          pushSeg(leftK, leftX, leftY, rightK, rightX, rightY)
          break
        case 13:
          pushSeg(topK, topX, topY, rightK, rightX, rightY)
          break
        case 14:
          pushSeg(leftK, leftX, leftY, topK, topX, topY)
          break
      }
    }
  }

  const used = new Uint8Array(segments.length)
  const loops: Array<Array<[number, number]>> = []

  for (let i = 0; i < segments.length; i++) {
    if (used[i])
      continue
    const loop: Array<[number, number]> = []
    let current = i
    const startKey = segments[i]!.aKey
    let guard = 0
    while (guard++ <= segments.length) {
      if (used[current])
        break
      used[current] = 1
      const seg = segments[current]!
      loop.push([seg.ax, seg.ay])
      if (seg.bKey === startKey)
        break
      const nextList = adj.get(seg.bKey)
      if (!nextList)
        break
      let found = -1
      for (const candidate of nextList) {
        if (!used[candidate]) {
          found = candidate
          break
        }
      }
      if (found === -1)
        break
      current = found
    }
    if (loop.length >= 6)
      loops.push(loop)
  }

  return loops
}

function signedArea2D(points: ReadonlyArray<[number, number]>): number {
  let sum = 0
  const n = points.length
  for (let i = 0; i < n; i++) {
    const [x0, y0] = points[i]!
    const [x1, y1] = points[(i + 1) % n]!
    sum += x0 * y1 - x1 * y0
  }
  return sum * 0.5
}

function taubinSmoothClosed(points: Array<[number, number]>, iterations: number): Array<[number, number]> {
  const n = points.length
  if (n < 4 || iterations <= 0)
    return points
  let cur: Array<[number, number]> = points.map(([x, y]) => [x, y])
  let next: Array<[number, number]> = points.map(([x, y]) => [x, y])

  const step = (factor: number): void => {
    for (let i = 0; i < n; i++) {
      const prev = cur[(i + n - 1) % n]!
      const self = cur[i]!
      const succ = cur[(i + 1) % n]!
      const avgX = (prev[0] + succ[0]) * 0.5
      const avgY = (prev[1] + succ[1]) * 0.5
      next[i]![0] = self[0] + factor * (avgX - self[0])
      next[i]![1] = self[1] + factor * (avgY - self[1])
    }
    const tmp = cur
    cur = next
    next = tmp
  }

  for (let iter = 0; iter < iterations; iter++) {
    step(0.45)
    step(-0.47)
  }
  return cur
}

function resampleClosedLoop(points: ReadonlyArray<[number, number]>, targetCount: number): Array<[number, number]> {
  const n = points.length
  if (n <= 3)
    return points.map(([x, y]) => [x, y])
  const count = Math.max(8, Math.min(targetCount, n))
  const cum = new Float64Array(n + 1)
  for (let i = 0; i < n; i++) {
    const a = points[i]!
    const b = points[(i + 1) % n]!
    cum[i + 1] = cum[i]! + Math.hypot(b[0] - a[0], b[1] - a[1])
  }
  const total = cum[n]!
  if (total < 1e-6)
    return points.slice(0, count).map(([x, y]) => [x, y])

  const out: Array<[number, number]> = []
  let seg = 0
  for (let i = 0; i < count; i++) {
    const dist = (i / count) * total
    while (seg < n - 1 && cum[seg + 1]! < dist)
      seg++
    const d0 = cum[seg]!
    const d1 = cum[seg + 1]!
    const span = Math.max(1e-9, d1 - d0)
    const t = clamp((dist - d0) / span, 0, 1)
    const a = points[seg]!
    const b = points[(seg + 1) % n]!
    out.push([a[0] + (b[0] - a[0]) * t, a[1] + (b[1] - a[1]) * t])
  }
  return out
}

function simplifyClosedLoop(points: ReadonlyArray<[number, number]>): Array<[number, number]> {
  const deduped: Array<[number, number]> = []
  for (const pt of points) {
    const prev = deduped[deduped.length - 1]
    if (!prev || Math.hypot(pt[0] - prev[0], pt[1] - prev[1]) > 1e-4)
      deduped.push([pt[0], pt[1]])
  }
  if (deduped.length > 1) {
    const first = deduped[0]!
    const last = deduped[deduped.length - 1]!
    if (Math.hypot(first[0] - last[0], first[1] - last[1]) <= 1e-4)
      deduped.pop()
  }
  if (deduped.length <= 6)
    return deduped

  const result: Array<[number, number]> = []
  const n = deduped.length
  for (let i = 0; i < n; i++) {
    const a = deduped[(i + n - 1) % n]!
    const b = deduped[i]!
    const c = deduped[(i + 1) % n]!
    const abx = b[0] - a[0]
    const aby = b[1] - a[1]
    const bcx = c[0] - b[0]
    const bcy = c[1] - b[1]
    const cross = Math.abs(abx * bcy - aby * bcx)
    const scale = Math.hypot(abx, aby) * Math.hypot(bcx, bcy)
    if (scale > 1e-9 && cross / scale < 1e-4 && deduped.length > 24)
      continue
    result.push(b)
  }
  return result.length >= 6 ? result : deduped
}

function extractContourFromSolid(
  solid: Uint8Array,
  w: number,
  h: number,
  pad: number,
  gridSize: number,
  solidCount: number,
  options: DieCutContourOptions,
): DieCutContourResult | null {
  if (solidCount < 8 || solidCount > 0.94 * gridSize * gridSize)
    return null

  const hasAniso = options.marginRatioX != null
  const marginRatio = hasAniso
    ? clamp(options.marginRatio ?? 0.055, 0.0005, 0.22)
    : clamp(options.marginRatio ?? 0.055, 0.012, 0.14)
  const smoothIterations = Math.round(clamp(options.smoothIterations ?? 6, 0, 20))
  const maxPoints = Math.round(clamp(options.maxPoints ?? 160, 24, 320))
  const includeTab = Boolean(options.includeStandeeTab)
  const tabBottom = options.sheetTab?.bottomNorm ?? STANDEE_PLUG_BOTTOM_NORM_Y
  // Occupied cell centers lie 0.5 cells inside the outer cell boundary, so explicit physical
  // margins add 0.5 cells to avoid cutting inside the artwork when `marginMm` is sub-cell.
  const effMarginY = hasAniso
    ? Math.max(0.55, marginRatio * gridSize + 0.5)
    : Math.max(1.5, marginRatio * gridSize)
  const effMarginX = hasAniso
    ? Math.max(0.55, clamp(options.marginRatioX!, 0.0005, 0.22) * gridSize + 0.5)
    : effMarginY
  const isAnisotropic = Math.abs(effMarginX - effMarginY) > 1e-4

  const { mainCells, mainCount } = bridgeDisconnectedIslands(solid, w, h, Math.max(1.0, Math.max(effMarginX, effMarginY)))

  if (options.punchHole) {
    const hx = pad + options.punchHole.cxNorm * gridSize
    const hy = pad + options.punchHole.cyNorm * gridSize
    const hr = Math.max(options.punchHole.radiusNorm * gridSize, effMarginY * 0.45)
    let bestD2 = INF
    let bestX = pad + gridSize * 0.5
    let bestY = pad + gridSize * 0.5
    const stride = Math.max(1, Math.floor(mainCount / 400))
    for (let i = 0; i < mainCount; i += stride) {
      const idx = mainCells[i]!
      const cx = idx % w
      const cy = (idx - cx) / w
      const dd = (cx - hx) ** 2 + (cy - hy) ** 2
      if (dd < bestD2) {
        bestD2 = dd
        bestX = cx
        bestY = cy
      }
    }
    drawDisk(solid, w, h, hx, hy, hr)
    drawBridgeLine(solid, w, h, hx, hy, bestX, bestY, Math.max(1.2, hr * 0.55))
  }

  let tabCenterXNorm = 0.5
  if (includeTab && mainCount > 0) {
    let maxGy = -1
    for (let i = 0; i < mainCount; i++) {
      const idx = mainCells[i]!
      const cy = (idx - (idx % w)) / w
      if (cy > maxGy)
        maxGy = cy
    }
    let sumX = 0
    let countBottom = 0
    let nearestX = pad + gridSize * 0.5
    for (let i = 0; i < mainCount; i++) {
      const idx = mainCells[i]!
      const cx = idx % w
      const cy = (idx - cx) / w
      if (cy >= maxGy - 4) {
        sumX += cx
        countBottom++
      }
    }
    if (countBottom > 0)
      nearestX = sumX / countBottom
    tabCenterXNorm = options.sheetTab ? 0.5 : clamp((nearestX - pad) / gridSize, STANDEE_TAB_MIN_NORM_X, STANDEE_TAB_MAX_NORM_X)

    // Subtract marginCells so the dilated outer plug matches the exact mechanical socket
    // dimensions regardless of whether decorative margin is 2mm, 3.5mm, or 8mm.
    const tabCenterGridX = pad + tabCenterXNorm * gridSize
    const plugTargetBottomGrid = pad + tabBottom * gridSize
    const plugHalfWidth = options.sheetTab ? options.sheetTab.widthNorm / 2 : STANDEE_PLUG_HALF_W_NORM
    const plugHalfWGrid = Math.max(1.5, plugHalfWidth * gridSize - effMarginX)
    const plugSolidBottom = Math.max(pad + gridSize * 0.5, plugTargetBottomGrid - effMarginY)
    const neckTopY = Math.max(pad, maxGy - 2)
    const plugTopY = Math.min(neckTopY, pad + gridSize - effMarginY)

    const x0 = Math.max(1, Math.floor(tabCenterGridX - plugHalfWGrid))
    const x1 = Math.min(w - 2, Math.ceil(tabCenterGridX + plugHalfWGrid))
    const y0 = Math.max(1, Math.floor(plugTopY))
    const y1 = Math.min(h - Math.ceil(effMarginY) - 2, Math.ceil(plugSolidBottom))

    let bridgeX = tabCenterGridX
    let bridgeD2 = INF
    for (let i = 0; i < mainCount; i++) {
      const idx = mainCells[i]!
      const cx = idx % w
      const cy = (idx - cx) / w
      if (cy >= maxGy - 6) {
        const dd = (cx - tabCenterGridX) ** 2 + (cy - maxGy) ** 2
        if (dd < bridgeD2) {
          bridgeD2 = dd
          bridgeX = cx
        }
      }
    }
    drawBridgeLine(solid, w, h, bridgeX, maxGy, tabCenterGridX, Math.min(y1, y0 + 1), Math.max(1.5, effMarginY * 0.55))

    for (let y = y0; y <= y1; y++) {
      const row = y * w
      for (let x = x0; x <= x1; x++)
        solid[row + x] = 1
    }
  }

  const phi = new Float64Array(w * h)
  if (isAnisotropic) {
    const scale = Math.max(1e-3, Math.min(effMarginX, effMarginY))
    const weightedDist2 = computeWeightedDistanceField(solid, w, h, effMarginX, effMarginY)
    for (let i = 0; i < weightedDist2.length; i++)
      phi[i] = (Math.sqrt(weightedDist2[i]!) - 1) * scale
  }
  else {
    const finalDist2 = computeSquaredDistanceField(solid, w, h)
    for (let i = 0; i < finalDist2.length; i++)
      phi[i] = Math.sqrt(finalDist2[i]!) - effMarginY
  }

  const loops = extractMarchingSquaresLoops(phi, w, h)
  if (!loops.length)
    return null

  let bestLoop = loops[0]!
  let bestArea = Math.abs(signedArea2D(bestLoop))
  for (let i = 1; i < loops.length; i++) {
    const area = Math.abs(signedArea2D(loops[i]!))
    if (area > bestArea) {
      bestArea = area
      bestLoop = loops[i]!
    }
  }

  const smoothed = taubinSmoothClosed(bestLoop, smoothIterations)
  const resampled = resampleClosedLoop(smoothed, maxPoints)
  const simplified = simplifyClosedLoop(resampled)
  if (simplified.length < 6)
    return null

  let minX = Infinity
  let minY = Infinity
  let maxX = -Infinity
  let maxY = -Infinity
  const pointsNorm: Array<[number, number]> = simplified.map(([gx, gy]) => {
    const nx = (gx - pad + 0.5) / gridSize
    const rawNy = (gy - pad + 0.5) / gridSize
    // Guarantee zero penetration below the acrylic socket floor.
    const ny = includeTab ? Math.min(tabBottom, rawNy) : rawNy
    if (nx < minX)
      minX = nx
    if (ny < minY)
      minY = ny
    if (nx > maxX)
      maxX = nx
    if (ny > maxY)
      maxY = ny
    return [nx, ny]
  })

  return {
    pointsNorm,
    tabCenterXNorm,
    boundsNorm: [minX, minY, maxX, maxY],
    hasTab: includeTab,
  }
}

/**
 * Extracts a smooth, single-loop die-cut contour from a pre-pooled single-channel
 * square alpha coverage grid (`gridSize × gridSize`).
 */
export function extractDieCutContourFromAlpha(
  alpha: Uint8Array | Uint8ClampedArray,
  gridSize: number,
  options: DieCutContourOptions = {},
): DieCutContourResult | null {
  const g = Math.round(clamp(gridSize, 32, 256))
  if (alpha.length < g * g)
    return null

  const hasAniso = options.marginRatioX != null
  const marginCellsY = hasAniso
    ? Math.max(0.55, clamp(options.marginRatio ?? 0.055, 0.0005, 0.22) * g + 0.5)
    : Math.max(1.5, clamp(options.marginRatio ?? 0.055, 0.012, 0.14) * g)
  const marginCellsX = hasAniso
    ? Math.max(0.55, clamp(options.marginRatioX!, 0.0005, 0.22) * g + 0.5)
    : marginCellsY
  const alphaThreshold = Math.round(clamp(options.alphaThreshold ?? 38, 1, 254))
  const includeTab = Boolean(options.includeStandeeTab)
  const tabExtraCells = includeTab
    ? Math.ceil(Math.max(0.085, STANDEE_PLUG_BOTTOM_NORM_Y - 1.0) * g)
    : 0
  const pad = Math.ceil(Math.max(marginCellsX, marginCellsY)) + tabExtraCells + 6
  const w = g + pad * 2
  const h = g + pad * 2
  const solid = new Uint8Array(w * h)

  let solidCount = 0
  for (let gy = 0; gy < g; gy++) {
    const srcRow = gy * g
    const dstRow = (pad + gy) * w + pad
    for (let gx = 0; gx < g; gx++) {
      if (alpha[srcRow + gx]! >= alphaThreshold) {
        solid[dstRow + gx] = 1
        solidCount++
      }
    }
  }

  return extractContourFromSolid(solid, w, h, pad, g, solidCount, options)
}

/**
 * Extracts a smooth, single-loop die-cut acrylic contour around the opaque
 * silhouette of an RGBA image using conservative max-pooled alpha downsampling.
 * Returns `null` for blank or fully opaque images so callers can fall back to a
 * classic rounded plate outline.
 */
export function extractDieCutContour(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  options: DieCutContourOptions = {},
): DieCutContourResult | null {
  if (width <= 0 || height <= 0 || rgba.length < width * height * 4)
    return null

  const gridSize = Math.round(clamp(options.gridSize ?? 128, 32, 256))
  const alpha = downsampleAlphaCoverage(rgba, width, height, gridSize, true)
  return extractDieCutContourFromAlpha(alpha, gridSize, options)
}

function cross2D(a: [number, number], b: [number, number], c: [number, number]): number {
  return (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
}

function segmentsProperlyIntersect(
  a: [number, number],
  b: [number, number],
  c: [number, number],
  d: [number, number],
): boolean {
  const d1 = cross2D(a, b, c)
  const d2 = cross2D(a, b, d)
  const d3 = cross2D(c, d, a)
  const d4 = cross2D(c, d, b)
  if (((d1 > 1e-10 && d2 < -1e-10) || (d1 < -1e-10 && d2 > 1e-10))
    && ((d3 > 1e-10 && d4 < -1e-10) || (d3 < -1e-10 && d4 > 1e-10))) {
    return true
  }
  return false
}

/** Returns `true` if any two non-adjacent edges of the closed polygon intersect. */
export function polygonHasSelfIntersection(points: ReadonlyArray<[number, number]>): boolean {
  const n = points.length
  if (n < 4)
    return false
  for (let i = 0; i < n; i++) {
    const a = points[i]!
    const b = points[(i + 1) % n]!
    for (let j = i + 2; j < n; j++) {
      if (i === 0 && j === n - 1)
        continue
      const c = points[j]!
      const d = points[(j + 1) % n]!
      if (segmentsProperlyIntersect(a, b, c, d))
        return true
    }
  }
  return false
}

/** Validates triangle count, strictly positive CCW area, and total area preservation. */
export function validateTriangulation(
  points: ReadonlyArray<[number, number]>,
  indices: ReadonlyArray<number>,
): boolean {
  const n = points.length
  if (n < 3 || indices.length !== (n - 2) * 3)
    return false
  const targetArea2 = Math.abs(signedArea2D(points)) * 2
  if (targetArea2 <= 1e-10)
    return false
  let sumArea2 = 0
  for (let i = 0; i < indices.length; i += 3) {
    const ia = indices[i]!
    const ib = indices[i + 1]!
    const ic = indices[i + 2]!
    if (ia < 0 || ia >= n || ib < 0 || ib >= n || ic < 0 || ic >= n)
      return false
    const a2 = cross2D(points[ia]!, points[ib]!, points[ic]!)
    if (a2 <= 1e-10)
      return false
    sumArea2 += a2
  }
  return Math.abs(sumArea2 - targetArea2) <= targetArea2 * 0.02 + 1e-6
}

/**
 * Strict deterministic ear-clipping triangulator for simple (including concave)
 * 2D polygons. Never fabricates inverted fallback triangles: returns an empty
 * array if the polygon self-intersects or fails strict area invariants.
 */
export function triangulateSimplePolygon2D(points: ReadonlyArray<[number, number]>): number[] {
  const n = points.length
  if (n < 3 || polygonHasSelfIntersection(points))
    return []

  const area2 = signedArea2D(points)
  if (Math.abs(area2) <= 1e-10)
    return []

  const ring: number[] = []
  for (let i = 0; i < n; i++)
    ring.push(i)
  if (area2 < 0)
    ring.reverse()

  const epsScale = Math.max(1e-10, Math.abs(area2) * 1e-9)
  const indices: number[] = []
  let guard = n * n + 16

  while (ring.length > 3 && guard-- > 0) {
    const m = ring.length
    let clipped = false

    for (const eps of [epsScale, 1e-12]) {
      if (clipped)
        break
      for (let i = 0; i < m; i++) {
        const iPrev = ring[(i + m - 1) % m]!
        const iCurr = ring[i]!
        const iNext = ring[(i + 1) % m]!
        const a = points[iPrev]!
        const b = points[iCurr]!
        const c = points[iNext]!
        if (cross2D(a, b, c) <= eps)
          continue
        let hasInside = false
        for (let j = 0; j < m; j++) {
          const idx = ring[j]!
          if (idx === iPrev || idx === iCurr || idx === iNext)
            continue
          const p = points[idx]!
          if (cross2D(a, b, p) >= -1e-9 && cross2D(b, c, p) >= -1e-9 && cross2D(c, a, p) >= -1e-9) {
            hasInside = true
            break
          }
        }
        if (hasInside)
          continue
        indices.push(iPrev, iCurr, iNext)
        ring.splice(i, 1)
        clipped = true
        break
      }
    }

    if (!clipped)
      return []
  }

  if (ring.length === 3) {
    const a = points[ring[0]!]!
    const b = points[ring[1]!]!
    const c = points[ring[2]!]!
    if (cross2D(a, b, c) <= 1e-10)
      return []
    indices.push(ring[0]!, ring[1]!, ring[2]!)
  }

  return validateTriangulation(points, indices) ? indices : []
}

/**
 * Formats a normalized die-cut contour as a closed SVG path string in document
 * pixel space.
 */
export function buildDieCutSvgPath(
  pointsNorm: ReadonlyArray<[number, number]>,
  canvasSize: [number, number],
): string {
  const [w, h] = canvasSize
  if (!pointsNorm.length || w <= 0 || h <= 0)
    return ''
  return pointsToSvgPath(
    pointsNorm.map(([u, v]) => [u * w, v * h]),
    true,
  )
}
