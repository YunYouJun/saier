export type BrushTipShape
  = | 'round'
    | 'textured-round'
    | 'chisel'
    | 'flat-bristle'
    | 'charcoal-rough'
    | 'speckle'
    | 'bitmap'

export type BuiltinBrushTipId
  = | 'round-hard'
    | 'round-soft'
    | 'pencil-grain'
    | 'marker-chisel'
    | 'airbrush-soft'
    | 'calligraphy-round'
    | 'flat-bristle'
    | 'charcoal-rough'
    | 'speckle-scatter'

export type BrushTipId = BuiltinBrushTipId | (string & {})

export interface BrushTip {
  id: BrushTipId
  name: string
  shape: BrushTipShape
  /** Edge softness `0..1`; `0` is a hard antialiased edge. */
  hardness: number
  /** Deterministic alpha variation for textured tips. */
  textureStrength?: number
  seed?: number
  /** Custom grayscale bitmap tip width (1..512). */
  width?: number
  /** Custom grayscale bitmap tip height (1..512). */
  height?: number
  /** Grayscale coverage bytes (`0..255`), length `width * height`. */
  alpha?: Uint8Array
  /** Optional content fingerprint for deduplication & marketplace assets. */
  sha256?: string
  /** True for user-created or imported bitmap tips. */
  custom?: boolean
}

export const DEFAULT_BRUSH_TIP_ID: BuiltinBrushTipId = 'round-hard'

export const BUILTIN_BRUSH_TIPS: readonly BrushTip[] = [
  {
    id: 'round-hard',
    name: 'Round Hard',
    shape: 'round',
    hardness: 0,
  },
  {
    id: 'round-soft',
    name: 'Round Soft',
    shape: 'round',
    hardness: 0.55,
  },
  {
    id: 'pencil-grain',
    name: 'Pencil Grain',
    shape: 'textured-round',
    hardness: 0.38,
    textureStrength: 0.5,
    seed: 17,
  },
  {
    id: 'marker-chisel',
    name: 'Marker Chisel',
    shape: 'chisel',
    hardness: 0.18,
  },
  {
    id: 'airbrush-soft',
    name: 'Airbrush Soft',
    shape: 'round',
    hardness: 0.9,
  },
  {
    id: 'calligraphy-round',
    name: 'Calligraphy Round',
    shape: 'round',
    hardness: 0.28,
  },
  {
    id: 'flat-bristle',
    name: 'Flat Bristle',
    shape: 'flat-bristle',
    hardness: 0.22,
    textureStrength: 0.65,
    seed: 109,
  },
  {
    id: 'charcoal-rough',
    name: 'Charcoal Rough',
    shape: 'charcoal-rough',
    hardness: 0.35,
    textureStrength: 0.72,
    seed: 251,
  },
  {
    id: 'speckle-scatter',
    name: 'Speckle Cluster',
    shape: 'speckle',
    hardness: 0.2,
    textureStrength: 0.8,
    seed: 401,
  },
]

export class BrushTipRegistry {
  private readonly tips = new Map<BrushTipId, BrushTip>()

  constructor(tips: readonly BrushTip[] = []) {
    for (const tip of tips)
      this.register(tip)
  }

  register(tip: BrushTip): void {
    this.tips.set(tip.id, cloneTip(tip))
  }

  unregister(id: BrushTipId): boolean {
    return this.tips.delete(id)
  }

  get(id: BrushTipId): BrushTip | undefined {
    const tip = this.tips.get(id)
    return tip ? cloneTip(tip) : undefined
  }

  require(id: BrushTipId): BrushTip {
    const tip = this.get(id)
    if (!tip)
      throw new Error(`Unknown brush tip: ${id}`)
    return tip
  }

  list(): BrushTip[] {
    return [...this.tips.values()].map(cloneTip)
  }
}

const customBrushTips = new Map<BrushTipId, BrushTip>()

export function registerCustomBrushTip(tip: BrushTip): BrushTip {
  const normalized = cloneTip({
    ...tip,
    custom: tip.custom ?? true,
  })
  customBrushTips.set(normalized.id, normalized)
  return cloneTip(normalized)
}

export function unregisterCustomBrushTip(id: BrushTipId): boolean {
  return customBrushTips.delete(id)
}

export function clearCustomBrushTips(): void {
  customBrushTips.clear()
}

export function getBrushTip(id: BrushTipId | undefined): BrushTip {
  if (id) {
    const custom = customBrushTips.get(id)
    if (custom)
      return custom
  }
  return getBuiltinBrushTip(id)
}

export function listBrushTips(): BrushTip[] {
  const out = BUILTIN_BRUSH_TIPS.map(cloneTip)
  for (const tip of customBrushTips.values())
    out.push(cloneTip(tip))
  return out
}

export function createDefaultBrushTipRegistry(): BrushTipRegistry {
  return new BrushTipRegistry(listBrushTips())
}

export function getBuiltinBrushTip(id: BrushTipId | undefined): BrushTip {
  return BUILTIN_BRUSH_TIPS.find(tip => tip.id === (id ?? DEFAULT_BRUSH_TIP_ID))
    ?? BUILTIN_BRUSH_TIPS[0]!
}

export interface BrushTipSampleOptions {
  tipId?: BrushTipId
  /** Optional explicit tip override (avoids registry lookup on hot paths). */
  tip?: BrushTip
  /** Normalized x in tip space, `-1..1` around the dab center. */
  x: number
  /** Normalized y in tip space, `-1..1` around the dab center. */
  y: number
  /** Ellipse roundness `0.05..1` (1 = circle). */
  roundness?: number
  /** Overrides the tip default edge softness. */
  hardness?: number
  /** Antialias edge width in normalized tip coordinates. */
  edgeSize?: number
}

export function sampleBrushTipAlpha(options: BrushTipSampleOptions): number {
  const tip = options.tip ?? getBrushTip(options.tipId)
  const edgeSize = Math.max(0, options.edgeSize ?? 0)
  const hardness = clamp01(options.hardness ?? tip.hardness)
  const roundness = clampRange(options.roundness ?? 1, 0.05, 1)
  return sampleResolvedBrushTipAlpha(tip, options.x, options.y, roundness, hardness, edgeSize)
}

/**
 * Sample a pre-resolved {@link BrushTip} directly without per-pixel options
 * allocation or registry lookup (used in rasterizer hot loops).
 */
export function sampleResolvedBrushTipAlpha(
  tip: BrushTip,
  x: number,
  y: number,
  roundness: number,
  hardness: number,
  edgeSize: number,
): number {
  const nx = x
  const ny = y / roundness

  if (tip.shape === 'bitmap' && tip.width && tip.height && tip.alpha)
    return sampleBitmapTip(tip, nx, ny, hardness, edgeSize)

  if (tip.shape === 'round') {
    const outer = 1 + edgeSize
    const distSq = nx * nx + ny * ny
    if (distSq >= outer * outer)
      return 0
    const inner = hardness === 0
      ? Math.max(0, 1 - edgeSize)
      : Math.max(0, 1 - hardness)
    if (distSq <= inner * inner)
      return 1
    return clamp01((outer - Math.sqrt(distSq)) / Math.max(0.000001, outer - inner))
  }

  let distance: number
  if (tip.shape === 'chisel') {
    const cx = Math.abs(nx) / 0.95
    const cy = Math.abs(ny) / 0.32
    distance = Math.max(cx, cy)
  }
  else if (tip.shape === 'flat-bristle') {
    const fx = Math.abs(nx) / 0.96
    const fy = Math.abs(ny) / 0.36
    distance = Math.max(fx, fy)
  }
  else {
    distance = Math.sqrt(nx * nx + ny * ny)
  }

  let alpha = edgeCoverage(distance, hardness, edgeSize)

  if (tip.shape === 'textured-round' && alpha > 0) {
    const grain = grainAt(nx, ny, tip.seed ?? 0)
    const strength = clamp01(tip.textureStrength ?? 0)
    alpha *= (1 - strength) + strength * grain
  }
  else if (tip.shape === 'flat-bristle' && alpha > 0) {
    const streak = bristleAt(nx, ny, tip.seed ?? 109)
    const strength = clamp01(tip.textureStrength ?? 0.65)
    alpha *= (1 - strength) + strength * streak
  }
  else if (tip.shape === 'charcoal-rough' && alpha > 0) {
    const rough = charcoalAt(nx, ny, tip.seed ?? 251)
    const edgeJitter = (rough - 0.5) * 0.42
    const roughDist = distance + edgeJitter
    const shaped = edgeCoverage(roughDist, hardness, edgeSize)
    alpha = shaped * (0.35 + rough * 0.65)
  }
  else if (tip.shape === 'speckle') {
    alpha = speckleAt(nx, ny, tip.seed ?? 401)
  }

  return clamp01(alpha)
}

function sampleBitmapTip(
  tip: BrushTip,
  nx: number,
  ny: number,
  hardness: number,
  edgeSize: number,
): number {
  if (nx < -1 || nx > 1 || ny < -1 || ny > 1)
    return 0

  const width = tip.width!
  const height = tip.height!
  const data = tip.alpha!
  if (data.length < width * height)
    return 0

  const u = ((nx + 1) * 0.5) * (width - 1)
  const v = ((ny + 1) * 0.5) * (height - 1)
  const x0 = Math.max(0, Math.min(width - 1, Math.floor(u)))
  const y0 = Math.max(0, Math.min(height - 1, Math.floor(v)))
  const x1 = Math.min(width - 1, x0 + 1)
  const y1 = Math.min(height - 1, y0 + 1)
  const fx = u - x0
  const fy = v - y0

  const a00 = data[y0 * width + x0]! / 255
  const a10 = data[y0 * width + x1]! / 255
  const a01 = data[y1 * width + x0]! / 255
  const a11 = data[y1 * width + x1]! / 255
  const top = a00 + (a10 - a00) * fx
  const bottom = a01 + (a11 - a01) * fx
  let alpha = top + (bottom - top) * fy

  if (hardness > 0.01) {
    const vignette = edgeCoverage(Math.sqrt(nx * nx + ny * ny), hardness, edgeSize)
    alpha *= vignette
  }
  return clamp01(alpha)
}

function edgeCoverage(distance: number, hardness: number, edgeSize: number): number {
  const outer = 1 + edgeSize
  const inner = hardness === 0
    ? Math.max(0, 1 - edgeSize)
    : Math.max(0, 1 - hardness)

  if (distance <= inner)
    return 1
  if (distance >= outer)
    return 0
  return (outer - distance) / Math.max(0.000001, outer - inner)
}

function grainAt(x: number, y: number, seed: number): number {
  const gx = Math.floor((x + 1) * 32)
  const gy = Math.floor((y + 1) * 32)
  const value = hash2(gx, gy, seed)
  return 0.25 + value * 0.75
}

function bristleAt(x: number, y: number, seed: number): number {
  const strand = Math.floor((x + 1) * 18)
  const strandBias = hash2(strand, 1, seed)
  const wave = Math.sin(x * Math.PI * 11 + strandBias * 3) * 0.5 + 0.5
  const micro = hash2(Math.floor((x + 1) * 24), Math.floor((y + 1) * 8), seed + 37)
  return clamp01(0.2 + strandBias * 0.35 + wave * 0.3 + micro * 0.25)
}

function charcoalAt(x: number, y: number, seed: number): number {
  const gx = Math.floor((x + 1) * 14)
  const gy = Math.floor((y + 1) * 14)
  const coarse = hash2(gx, gy, seed)
  const fine = hash2(Math.floor((x + 1) * 40), Math.floor((y + 1) * 40), seed + 91)
  return clamp01(coarse * 0.65 + fine * 0.35)
}

function speckleAt(x: number, y: number, seed: number): number {
  if (x * x + y * y > 1)
    return 0
  let maxAlpha = 0
  const count = 9
  for (let i = 0; i < count; i++) {
    const angle = hash2(i, 1, seed) * Math.PI * 2
    const dist = Math.sqrt(hash2(i, 2, seed)) * 0.72
    const cx = Math.cos(angle) * dist
    const cy = Math.sin(angle) * dist
    const r = 0.14 + hash2(i, 3, seed) * 0.14
    const dx = x - cx
    const dy = y - cy
    const d = Math.sqrt(dx * dx + dy * dy) / r
    if (d < 1) {
      const a = 1 - d * d
      if (a > maxAlpha)
        maxAlpha = a
    }
  }
  return clamp01(maxAlpha)
}

function hash2(x: number, y: number, seed: number): number {
  let h = x * 374761393 + y * 668265263 + seed * 1442695041
  h = (h ^ (h >>> 13)) * 1274126177
  h = h ^ (h >>> 16)
  return ((h >>> 0) & 0xFFFF) / 0xFFFF
}

function cloneTip(tip: BrushTip): BrushTip {
  return {
    ...tip,
    ...(tip.alpha ? { alpha: new Uint8Array(tip.alpha) } : {}),
  }
}

function clampRange(value: number, min: number, max: number): number {
  if (value < min)
    return min
  if (value > max)
    return max
  return value
}

function clamp01(value: number): number {
  return clampRange(value, 0, 1)
}
