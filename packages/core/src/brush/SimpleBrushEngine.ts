import type { PressureCurve, PressureCurveConfig } from '../input'
import type {
  BrushContext,
  BrushDab,
  BrushDabBlendMode,
  BrushEngine,
  BrushInputPoint,
} from '../types'
import type { DeterministicBrushRng } from './prng'
import { clamp01, createPressureCurve } from '../input'
import { applyColorJitter, createBrushRng } from './prng'
import { CatmullRomSpline } from './spline'

/** Maps normalized pressure `0..1` to a `0..1` dynamics factor. */
export type { PressureCurve }

export type PressureFallbackMode = 'fixed' | 'none' | 'velocity'

export interface SimpleBrushEngineOptions {
  /**
   * Dab spacing as a fraction of the dab **radius**.
   * `spacing = max(1, spacingRatio * radius)` (document px).
   * Smaller → denser, smoother strokes. Default `0.25`.
   */
  spacingRatio?: number
  /**
   * Minimum radius as a fraction of `baseSize / 2`, reached at pressure 0.
   * Default `0.2`.
   */
  minSizeRatio?: number
  /**
   * Maximum radius as a fraction of `baseSize / 2`, reached at pressure 1.
   * Default `1`.
   */
  maxSizeRatio?: number
  /** Single-dab opacity at pressure 0. Default `1`. */
  minOpacity?: number
  /** Single-dab opacity at pressure 1. Default `1`. */
  maxOpacity?: number
  /** Edge softness `0..1` passed through to every dab. Default `0` (hard). */
  hardness?: number
  /** Stamp-tip texture id. Default `round-hard`. */
  tipId?: string
  /** Ellipse roundness `0.05..1` (`1` = circle). Default `1`. */
  roundness?: number
  /** Per-stroke dab accumulation mode. Default `source-over`. */
  blendMode?: BrushDabBlendMode
  /** Dab rotation in radians, used by non-round tips. */
  rotation?: number
  /** Rotate tip along stroke tangent direction. Default `false`. */
  angleFollow?: boolean
  /** Perpendicular scatter radius multiplier relative to dab radius (`0..4`). */
  scatter?: number
  /** Tangential scatter multiplier relative to dab radius (`0..2`). */
  scatterAlong?: number
  /** Deterministic per-dab size jitter `0..1`. */
  sizeJitter?: number
  /** Deterministic per-dab opacity jitter `0..1`. */
  opacityJitter?: number
  /** Deterministic per-dab angle jitter `0..1` (`1` = full ±π). */
  angleJitter?: number
  /** Deterministic per-dab hue jitter `0..1`. */
  hueJitter?: number
  /** Deterministic per-dab saturation jitter `0..1`. */
  saturationJitter?: number
  /** Deterministic per-dab lightness jitter `0..1`. */
  lightnessJitter?: number
  /** Deterministic PRNG seed reset on `beginStroke`. */
  seed?: number
  /** Per-dab pigment deposit strength `0..1`. Default `1`. */
  density?: number
  /** Per-dab dilution / wetness `0..1`. Default `0`. */
  dilution?: number
  /** Wet-edge pigment buildup `0..1`. Default `0`. */
  wetEdge?: number
  /** Paper texture id used by later paper-grain coverage modulation. */
  paperTextureId?: string
  /** Paper texture modulation strength `0..1`. Default `0`. */
  paperTextureStrength?: number
  /** Paper texture tiling scale `0.1..16`. Default `1`. */
  paperTextureScale?: number
  /** Legacy pressure remap used for both size and opacity when specific curves are omitted. */
  pressureCurve?: PressureCurveConfig
  /** Pressure remap for size. Default `linear`. */
  sizeCurve?: PressureCurveConfig
  /** Pressure remap for opacity. Default `linear`. */
  opacityCurve?: PressureCurveConfig
  /**
   * Mouse/no-pressure fallback.
   *
   * `velocity` maps slow strokes to full size and fast strokes thinner.
   * `fixed` uses `fallbackPressure`; `none` disables pressure dynamics.
   */
  pressureFallback?: PressureFallbackMode
  fallbackPressure?: number
  /** Velocity in document px/ms that starts reducing no-pressure size. */
  velocityPressureMin?: number
  /** Velocity in document px/ms that reaches minimum no-pressure size. */
  velocityPressureMax?: number
  /** Taper-in distance in document px. */
  taperIn?: number
  /** Taper-out enabled for the final endpoint dab when > 0. */
  taperOut?: number
  /** Minimum size multiplier at tapered endpoints. */
  taperMinFactor?: number
  /** Smooth sparse pointer samples along a centripetal Catmull-Rom spline. Default `true`. */
  curveSmoothing?: boolean
}

interface ResolvedSimpleBrushEngineOptions {
  spacingRatio: number
  minSizeRatio: number
  maxSizeRatio: number
  minOpacity: number
  maxOpacity: number
  hardness: number
  tipId: string
  roundness: number
  blendMode: BrushDabBlendMode
  rotation: number
  angleFollow: boolean
  scatter: number
  scatterAlong: number
  sizeJitter: number
  opacityJitter: number
  angleJitter: number
  hueJitter: number
  saturationJitter: number
  lightnessJitter: number
  seed: number
  density: number
  dilution: number
  wetEdge: number
  paperTextureId?: string
  paperTextureStrength: number
  paperTextureScale: number
  sizeCurve: PressureCurve
  opacityCurve: PressureCurve
  pressureFallback: PressureFallbackMode
  fallbackPressure: number
  velocityPressureMin: number
  velocityPressureMax: number
  taperIn: number
  taperOut: number
  taperMinFactor: number
  curveSmoothing: boolean
}

const DEFAULTS = {
  spacingRatio: 0.25,
  minSizeRatio: 0.2,
  maxSizeRatio: 1,
  minOpacity: 1,
  maxOpacity: 1,
  hardness: 0,
  tipId: 'round-hard',
  roundness: 1,
  blendMode: 'source-over' as const,
  rotation: 0,
  angleFollow: false,
  scatter: 0,
  scatterAlong: 0,
  sizeJitter: 0,
  opacityJitter: 0,
  angleJitter: 0,
  hueJitter: 0,
  saturationJitter: 0,
  lightnessJitter: 0,
  seed: 0x9E3779B9,
  density: 1,
  dilution: 0,
  wetEdge: 0,
  paperTextureStrength: 0,
  paperTextureScale: 1,
  pressureFallback: 'velocity' as const,
  fallbackPressure: 1,
  velocityPressureMin: 0.05,
  velocityPressureMax: 2,
  taperIn: 0,
  taperOut: 0,
  taperMinFactor: 0.15,
  curveSmoothing: true,
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t
}

function withoutUndefined<T extends object>(options: T): Partial<T> {
  const out: Partial<T> = {}
  for (const key of Object.keys(options) as (keyof T)[]) {
    if (options[key] !== undefined)
      out[key] = options[key]
  }
  return out
}

/**
 * Deterministic document-space stamp brush engine with pressure curves, taper,
 * angle follow, scatter, size/opacity/angle/color jitter, and roundness.
 */
export class SimpleBrushEngine implements BrushEngine {
  private readonly options: ResolvedSimpleBrushEngineOptions

  private ctx: BrushContext | null = null
  private rng: DeterministicBrushRng = createBrushRng(DEFAULTS.seed)
  private readonly spline = new CatmullRomSpline<BrushInputPoint>()
  private lastRawPoint: BrushInputPoint | null = null
  /** last input position consumed by `addPoint` */
  private lastPoint: BrushInputPoint | null = null
  /** pressure of the most recently placed dab (drives next spacing) */
  private lastPressure = 0
  /** distance travelled since the last placed dab, carried across calls */
  private residual = 0
  private strokeDistance = 0
  private lastAngle = 0

  constructor(options: SimpleBrushEngineOptions = {}) {
    const pressureCurve = options.pressureCurve ?? 'linear'
    const definedOptions = withoutUndefined(options)
    this.options = {
      ...DEFAULTS,
      ...definedOptions,
      sizeCurve: createPressureCurve(options.sizeCurve ?? pressureCurve),
      opacityCurve: createPressureCurve(options.opacityCurve ?? pressureCurve),
    }
  }

  beginStroke(ctx: BrushContext): void {
    this.ctx = ctx
    this.rng = createBrushRng(this.options.seed)
    this.spline.reset()
    this.lastRawPoint = null
    this.lastPoint = null
    this.lastPressure = 0
    this.residual = 0
    this.strokeDistance = 0
    this.lastAngle = 0
  }

  addPoint(point: BrushInputPoint): BrushDab[] {
    if (!this.ctx)
      throw new Error('SimpleBrushEngine.addPoint called before beginStroke')

    const dabs: BrushDab[] = []
    const resolvedPressure = this.resolvePressure(point, this.lastRawPoint)
    this.lastRawPoint = point

    // First point of the stroke: stamp it so the start endpoint is covered.
    if (!this.lastPoint) {
      if (this.options.curveSmoothing)
        this.spline.push({ ...point, pressure: resolvedPressure, hasPressure: true })
      const dab = this.makeDab(point.x, point.y, resolvedPressure, 0, this.lastAngle)
      dabs.push(dab)
      this.lastPoint = point
      this.lastPressure = resolvedPressure
      this.residual = 0
      return dabs
    }

    if (!this.options.curveSmoothing) {
      this.emitSegment(point, resolvedPressure, dabs)
      return dabs
    }

    for (const sub of this.spline.push({ ...point, pressure: resolvedPressure, hasPressure: true }))
      this.emitSegment(sub, sub.pressure, dabs)

    return dabs
  }

  endStroke(): BrushDab[] {
    if (!this.lastPoint)
      return []

    const dabs: BrushDab[] = []
    if (this.options.curveSmoothing) {
      for (const sub of this.spline.finish())
        this.emitSegment(sub, sub.pressure, dabs)
    }

    const dab = this.makeDab(
      this.lastPoint.x,
      this.lastPoint.y,
      this.lastPressure,
      this.strokeDistance,
      this.lastAngle,
      this.options.taperOut > 0,
    )
    dabs.push(dab)
    this.reset()
    return dabs
  }

  private emitSegment(point: BrushInputPoint, bp: number, dabs: BrushDab[]): void {
    const prev = this.lastPoint!
    const ax = prev.x
    const ay = prev.y
    const ap = this.lastPressure
    const dx = point.x - ax
    const dy = point.y - ay
    const segLen = Math.hypot(dx, dy)

    if (segLen === 0) {
      this.lastPoint = point
      this.lastPressure = bp
      return
    }

    const strokeAngle = Math.atan2(dy, dx)
    this.lastAngle = strokeAngle

    let traveled = 0
    const segmentStartDistance = this.strokeDistance
    while (true) {
      const spacing = this.spacingFor(this.lastPressure)
      if (this.residual + (segLen - traveled) < spacing)
        break

      const advance = spacing - this.residual
      traveled += advance
      const t = traveled / segLen
      const px = lerp(ax, point.x, t)
      const py = lerp(ay, point.y, t)
      const pressure = lerp(ap, bp, t)
      const distance = segmentStartDistance + traveled

      dabs.push(this.makeDab(px, py, pressure, distance, strokeAngle))
      this.lastPressure = pressure
      this.residual = 0
    }

    this.residual += segLen - traveled
    this.strokeDistance += segLen
    this.lastPoint = point
    this.lastPressure = bp
  }

  private reset(): void {
    this.ctx = null
    this.spline.reset()
    this.lastRawPoint = null
    this.lastPoint = null
    this.lastPressure = 0
    this.residual = 0
    this.strokeDistance = 0
    this.lastAngle = 0
  }

  private radiusFor(pressure: number, taperFactor = 1): number {
    const { minSizeRatio, maxSizeRatio, sizeCurve } = this.options
    const maxRadius = this.ctx!.baseSize / 2
    const f = sizeCurve(clamp01(pressure))
    return lerp(minSizeRatio * maxRadius, maxSizeRatio * maxRadius, f) * taperFactor
  }

  private spacingFor(pressure: number): number {
    return Math.max(1, this.options.spacingRatio * this.radiusFor(pressure))
  }

  private opacityFor(pressure: number): number {
    const { minOpacity, maxOpacity, opacityCurve } = this.options
    return lerp(minOpacity, maxOpacity, opacityCurve(clamp01(pressure)))
  }

  private makeDab(
    x: number,
    y: number,
    pressure: number,
    distance: number,
    strokeAngle: number,
    forceTaperEnd = false,
  ): BrushDab {
    const taper = forceTaperEnd
      ? this.options.taperMinFactor
      : this.taperFactor(distance)

    let radius = this.radiusFor(pressure, taper)
    let opacity = this.opacityFor(pressure)
    let rotation = this.options.rotation + (this.options.angleFollow ? strokeAngle : 0)

    if (this.options.sizeJitter > 0) {
      const jitter = clamp01(this.options.sizeJitter)
      const factor = Math.max(0.1, 1 - jitter * this.rng.next())
      radius *= factor
    }

    if (this.options.opacityJitter > 0) {
      const jitter = clamp01(this.options.opacityJitter)
      opacity *= Math.max(0.05, 1 - jitter * this.rng.next())
    }

    if (this.options.angleJitter > 0)
      rotation += this.rng.nextSigned() * Math.PI * clamp01(this.options.angleJitter)

    let dabX = x
    let dabY = y
    if (this.options.scatter > 0 || this.options.scatterAlong > 0) {
      const perpAngle = strokeAngle + Math.PI / 2
      const perpOffset = this.options.scatter > 0
        ? this.rng.nextSigned() * radius * this.options.scatter
        : 0
      const alongOffset = this.options.scatterAlong > 0
        ? this.rng.nextSigned() * radius * this.options.scatterAlong
        : 0
      dabX += Math.cos(perpAngle) * perpOffset + Math.cos(strokeAngle) * alongOffset
      dabY += Math.sin(perpAngle) * perpOffset + Math.sin(strokeAngle) * alongOffset
    }

    const color = applyColorJitter(this.ctx!.color, this.rng, {
      hueJitter: this.options.hueJitter,
      saturationJitter: this.options.saturationJitter,
      lightnessJitter: this.options.lightnessJitter,
    })

    const roundness = clampRange(this.options.roundness, 0.05, 1)
    const paperTextureScale = clampRange(this.options.paperTextureScale, 0.1, 16)

    return {
      x: dabX,
      y: dabY,
      radius,
      opacity: clamp01(opacity),
      color,
      hardness: this.options.hardness,
      ...(roundness < 0.9999 ? { roundness } : {}),
      rotation,
      tipId: this.options.tipId,
      density: clamp01(this.options.density),
      dilution: clamp01(this.options.dilution),
      wetEdge: clamp01(this.options.wetEdge),
      paperTextureId: this.options.paperTextureId,
      paperTextureStrength: clamp01(this.options.paperTextureStrength),
      ...(Math.abs(paperTextureScale - 1) > 1e-4 ? { paperTextureScale } : {}),
      blendMode: this.options.blendMode,
    }
  }

  private resolvePressure(point: BrushInputPoint, previous: BrushInputPoint | null): number {
    if (point.hasPressure !== false)
      return clamp01(point.pressure)

    switch (this.options.pressureFallback) {
      case 'fixed':
        return clamp01(this.options.fallbackPressure)
      case 'none':
        return 1
      case 'velocity':
      default:
        return this.resolveVelocityPressure(point, previous)
    }
  }

  private resolveVelocityPressure(point: BrushInputPoint, previous: BrushInputPoint | null): number {
    if (!previous)
      return 1

    const dt = Math.max(1, point.time - previous.time)
    const velocity = Math.hypot(point.x - previous.x, point.y - previous.y) / dt
    const { velocityPressureMin, velocityPressureMax } = this.options
    const span = Math.max(0.000001, velocityPressureMax - velocityPressureMin)
    const fastness = clamp01((velocity - velocityPressureMin) / span)
    return 1 - fastness
  }

  private taperFactor(distance: number): number {
    if (this.options.taperIn <= 0)
      return 1

    const t = clamp01(distance / this.options.taperIn)
    return lerp(this.options.taperMinFactor, 1, t)
  }
}

function clampRange(value: number, min: number, max: number): number {
  if (value < min)
    return min
  if (value > max)
    return max
  return value
}
