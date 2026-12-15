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
  /** Tilt magnitude contribution to dab size expansion `0..2`. Default `0`. */
  tiltSize?: number
  /** Tilt magnitude contribution to footprint flattening (side-shading) `0..1`. Default `0`. */
  tiltRoundness?: number
  /** Stylus azimuth rotation blend strength `0..1`. Default `0`. */
  tiltAngleFollow?: number
  /** Tilt + low-pressure coupled scatter boost `0..2`. Default `0`. */
  tiltScatter?: number
  /** Tilt + low-pressure coupled paper tooth density boost `0..1`. Default `0`. */
  tiltTextureDensity?: number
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
  /** When true, dab coverage is thresholded to 0 or 1 (zero anti-aliasing). Default `false`. */
  binaryMode?: boolean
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
  tiltSize: number
  tiltRoundness: number
  tiltAngleFollow: number
  tiltScatter: number
  tiltTextureDensity: number
  dilution: number
  wetEdge: number
  paperTextureId?: string
  paperTextureStrength: number
  paperTextureScale: number
  binaryMode: boolean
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
  tiltSize: 0,
  tiltRoundness: 0,
  tiltAngleFollow: 0,
  tiltScatter: 0,
  tiltTextureDensity: 0,
  dilution: 0,
  wetEdge: 0,
  paperTextureStrength: 0,
  paperTextureScale: 1,
  binaryMode: false,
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
      binaryMode: Boolean(options.binaryMode ?? DEFAULTS.binaryMode),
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
      const dab = this.makeDab(
        point.x,
        point.y,
        resolvedPressure,
        0,
        this.lastAngle,
        false,
        point.tiltX ?? 0,
        point.tiltY ?? 0,
      )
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
      this.lastPoint.tiltX ?? 0,
      this.lastPoint.tiltY ?? 0,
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
    const atx = prev.tiltX ?? 0
    const aty = prev.tiltY ?? 0
    const btx = point.tiltX ?? 0
    const bty = point.tiltY ?? 0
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
      const tiltX = lerp(atx, btx, t)
      const tiltY = lerp(aty, bty, t)
      const distance = segmentStartDistance + traveled

      dabs.push(this.makeDab(px, py, pressure, distance, strokeAngle, false, tiltX, tiltY))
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
    tiltXDeg = 0,
    tiltYDeg = 0,
  ): BrushDab {
    const taper = forceTaperEnd
      ? this.options.taperMinFactor
      : this.taperFactor(distance)

    let radius = this.radiusFor(pressure, taper)
    let opacity = this.opacityFor(pressure)
    let roundness = clampRange(this.options.roundness, 0.05, 1)
    let rotation = this.options.rotation + (this.options.angleFollow ? strokeAngle : 0)
    let paperTextureStrength = clamp01(this.options.paperTextureStrength)
    let effectiveScatter = clampRange(this.options.scatter, 0, 4)

    // Spherical planar projection from W3C PointerEvent degree tilt (-90..90).
    const tilt = evaluateTilt(tiltXDeg, tiltYDeg)
    if (tilt.effective > 0) {
      const t = tilt.effective
      const p = clamp01(pressure)
      const ts = clampRange(this.options.tiltSize, 0, 2)
      if (ts > 0)
        radius *= 1 + t * ts

      const tr = clampRange(this.options.tiltRoundness, 0, 1)
      if (tr > 0)
        roundness = clampRange(roundness * (1 - t * tr), 0.05, 1)

      const ta = clampRange(this.options.tiltAngleFollow, 0, 1)
      if (ta > 0) {
        const weight = this.options.angleFollow
          ? clamp01(ta * t)
          : clamp01(ta * clamp01(t / 0.15))
        rotation = blendAngleCircular(rotation, this.options.rotation + tilt.azimuthRad, weight)
      }

      const ttd = clampRange(this.options.tiltTextureDensity, 0, 1)
      if (ttd > 0) {
        const toothCurve = t * (1 - 0.55 * p)
        if ((this.options.paperTextureId !== undefined && this.options.paperTextureId.length > 0) || paperTextureStrength > 0)
          paperTextureStrength = clamp01(paperTextureStrength + (1 - paperTextureStrength) * toothCurve * ttd)
        opacity = clamp01(opacity * (1 - 0.35 * ttd * toothCurve))
      }

      const tsc = clampRange(this.options.tiltScatter, 0, 2)
      if (tsc > 0)
        effectiveScatter = clampRange(effectiveScatter + t * tsc * (1 - 0.45 * p), 0, 4)
    }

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
    if (effectiveScatter > 0 || this.options.scatterAlong > 0) {
      const perpAngle = strokeAngle + Math.PI / 2
      const perpOffset = effectiveScatter > 0
        ? this.rng.nextSigned() * radius * effectiveScatter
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

    const paperTextureScale = clampRange(this.options.paperTextureScale, 0.1, 16)

    return {
      x: dabX,
      y: dabY,
      radius,
      opacity: clamp01(opacity),
      pressure: clamp01(pressure),
      color,
      hardness: this.options.hardness,
      ...(roundness < 0.9999 ? { roundness } : {}),
      rotation,
      tipId: this.options.tipId,
      density: clamp01(this.options.density),
      dilution: clamp01(this.options.dilution),
      wetEdge: clamp01(this.options.wetEdge),
      paperTextureId: this.options.paperTextureId,
      paperTextureStrength,
      ...(Math.abs(paperTextureScale - 1) > 1e-4 ? { paperTextureScale } : {}),
      ...(this.options.binaryMode ? { binaryMode: true } : {}),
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

const TILT_DEADZONE = 0.05
const MAX_PLANAR_TILT_DEG = 89.95

function wrapAnglePi(rad: number): number {
  const tau = Math.PI * 2
  return (((rad + Math.PI) % tau) + tau) % tau - Math.PI
}

function blendAngleCircular(base: number, target: number, weight: number): number {
  const w = clamp01(weight)
  if (w <= 0)
    return base
  if (w >= 1)
    return target
  const vx = (1 - w) * Math.cos(base) + w * Math.cos(target)
  const vy = (1 - w) * Math.sin(base) + w * Math.sin(target)
  if (vx * vx + vy * vy < 1e-6)
    return base + wrapAnglePi(target - base) * w
  return Math.atan2(vy, vx)
}

function evaluateTilt(tiltXDeg: number, tiltYDeg: number): {
  azimuthRad: number
  effective: number
} {
  const dx = Number.isFinite(tiltXDeg) ? clampRange(tiltXDeg, -90, 90) : 0
  const dy = Number.isFinite(tiltYDeg) ? clampRange(tiltYDeg, -90, 90) : 0
  const maxRad = MAX_PLANAR_TILT_DEG * Math.PI / 180
  const thetaX = clampRange(dx * Math.PI / 180, -maxRad, maxRad)
  const thetaY = clampRange(dy * Math.PI / 180, -maxRad, maxRad)
  const px = Math.tan(thetaX)
  const py = Math.tan(thetaY)
  const atHorizon = Math.abs(dx) >= 90 || Math.abs(dy) >= 90
  const magnitude = atHorizon
    ? 1
    : clamp01(Math.atan(Math.hypot(px, py)) / (Math.PI / 2))
  if (magnitude <= TILT_DEADZONE)
    return { azimuthRad: 0, effective: 0 }

  const effective = clamp01((magnitude - TILT_DEADZONE) / (1 - TILT_DEADZONE))
  const azimuthRad = Math.atan2(py, px)
  return { azimuthRad, effective }
}
