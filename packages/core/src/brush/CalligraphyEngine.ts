import type {
  PressureCurve,
  PressureCurveConfig,
} from '../input'
import type {
  BrushContext,
  BrushDab,
  BrushEngine,
  BrushInputPoint,
} from '../types'
import { clamp01, createPressureCurve } from '../input'
import { CatmullRomSpline } from './spline'

export const CALLIGRAPHY_ENGINE_VERSION = '0.2.0'
export const LEGACY_CALLIGRAPHY_ENGINE_VERSION = '0.1.6-beta.1'

export type CalligraphyCompatibilityMode = 'v1' | 'v2'

export interface CalligraphyEngineOptions {
  /** Moving-average window. shodo used 4 points. */
  bufferSize?: number
  /** Dab spacing as a fraction of the current radius. */
  spacingRatio?: number
  minSizeRatio?: number
  maxSizeRatio?: number
  minOpacity?: number
  maxOpacity?: number
  /** Velocity in document px/ms that maps close to the minimum size. */
  pressureVelocity?: number
  /** Number of deterministic tail dabs for the final flick. */
  taperOutSteps?: number
  taperMinFactor?: number
  hardness?: number
  tipId?: string
  binaryMode?: boolean
  pressureCurve?: PressureCurveConfig
  sizeCurve?: PressureCurveConfig
  opacityCurve?: PressureCurveConfig
  /** Replay compatibility mode (`'v1'` preserves pre-0.2.0 stroke-replay output). */
  compatibilityMode?: CalligraphyCompatibilityMode
}

interface BufferedPoint extends BrushInputPoint {
  resolvedPressure: number
}

const DEFAULTS = {
  bufferSize: 4,
  spacingRatio: 0.35,
  minSizeRatio: 0.15,
  maxSizeRatio: 1,
  minOpacity: 0.35,
  maxOpacity: 1,
  pressureVelocity: 1.2,
  taperOutSteps: 3,
  taperMinFactor: 0.08,
  hardness: 0.25,
  tipId: 'calligraphy-round',
  binaryMode: false,
  compatibilityMode: 'v2' as CalligraphyCompatibilityMode,
}

/**
 * A deterministic brush engine distilled from `packages/shodo`.
 *
 * It keeps shodo's useful pieces (4-point moving average, velocity-to-width,
 * and a final flick) but emits normal `BrushDab`s into any `SurfaceBackend`.
 */
export class CalligraphyEngine implements BrushEngine {
  private readonly options: typeof DEFAULTS
  private readonly sizeCurve: PressureCurve
  private readonly opacityCurve: PressureCurve

  private ctx: BrushContext | null = null
  private readonly buffer: BrushInputPoint[] = []
  private readonly spline = new CatmullRomSpline<BrushInputPoint>()
  private lastVelocityPoint: BrushInputPoint | null = null
  private lastPoint: BufferedPoint | null = null
  private lastRadius = 0
  private residual = 0
  private lastDirection = { x: 0, y: 0 }

  constructor(options: CalligraphyEngineOptions = {}) {
    this.options = { ...DEFAULTS, ...withoutUndefined(options) }
    if (this.options.compatibilityMode === 'v1') {
      this.sizeCurve = createPressureCurve('linear')
      this.opacityCurve = createPressureCurve('linear')
      return
    }
    const pressureCurve = options.pressureCurve ?? 'linear'
    this.sizeCurve = createPressureCurve(options.sizeCurve ?? pressureCurve)
    this.opacityCurve = createPressureCurve(options.opacityCurve ?? pressureCurve)
  }

  beginStroke(ctx: BrushContext): void {
    this.ctx = ctx
    this.buffer.length = 0
    this.spline.reset()
    this.lastVelocityPoint = null
    this.lastPoint = null
    this.lastRadius = 0
    this.residual = 0
    this.lastDirection = { x: 0, y: 0 }
  }

  addPoint(point: BrushInputPoint): BrushDab[] {
    if (!this.ctx)
      throw new Error('CalligraphyEngine.addPoint called before beginStroke')

    this.buffer.push({ ...point })
    if (this.buffer.length > this.options.bufferSize)
      this.buffer.shift()

    const current = this.resolveBufferedPoint()
    this.lastVelocityPoint = point

    if (!this.lastPoint) {
      const radius = this.radiusFor(current.resolvedPressure)
      this.lastPoint = current
      this.lastRadius = radius
      this.spline.push({ ...current, pressure: current.resolvedPressure })
      return [this.makeDab(current.x, current.y, radius, current.resolvedPressure)]
    }

    const dabs: BrushDab[] = []
    for (const sub of this.spline.push({ ...current, pressure: current.resolvedPressure }))
      this.emitSegment({ ...sub, resolvedPressure: sub.pressure }, dabs)

    return dabs
  }

  endStroke(): BrushDab[] {
    if (!this.lastPoint)
      return []

    const dabs: BrushDab[] = []
    for (const sub of this.spline.finish())
      this.emitSegment({ ...sub, resolvedPressure: sub.pressure }, dabs)

    const steps = Math.max(1, this.options.taperOutSteps)
    const spacing = Math.max(1, this.options.spacingRatio * Math.max(1, this.lastRadius))
    const startOpacity = this.opacityFor(this.lastPoint.resolvedPressure)
    const endOpacity = Math.min(startOpacity, this.options.minOpacity)

    for (let i = 1; i <= steps; i++) {
      const t = i / steps
      const radius = lerp(this.lastRadius, this.lastRadius * this.options.taperMinFactor, t)
      const opacity = this.options.compatibilityMode === 'v1'
        ? lerp(this.options.maxOpacity, this.options.minOpacity, t)
        : lerp(startOpacity, endOpacity, t)
      dabs.push({
        x: this.lastPoint.x + this.lastDirection.x * spacing * i,
        y: this.lastPoint.y + this.lastDirection.y * spacing * i,
        radius,
        opacity,
        color: { ...this.ctx!.color },
        hardness: this.options.hardness,
        tipId: this.options.tipId,
        ...(this.options.binaryMode ? { binaryMode: true } : {}),
      })
    }

    this.reset()
    return dabs
  }

  private emitSegment(current: BufferedPoint, dabs: BrushDab[]): void {
    const previous = this.lastPoint!
    const distance = Math.hypot(current.x - previous.x, current.y - previous.y)
    if (distance === 0) {
      this.lastPoint = current
      return
    }

    this.lastDirection = {
      x: (current.x - previous.x) / distance,
      y: (current.y - previous.y) / distance,
    }

    const radius = this.radiusFor(current.resolvedPressure)
    let traveled = 0

    while (true) {
      const spacing = Math.max(1, this.options.spacingRatio * Math.max(1, this.lastRadius))
      if (this.residual + (distance - traveled) < spacing)
        break

      const advance = spacing - this.residual
      traveled += advance
      const t = traveled / distance
      const x = lerp(previous.x, current.x, t)
      const y = lerp(previous.y, current.y, t)
      const pressure = lerp(previous.resolvedPressure, current.resolvedPressure, t)
      const dabRadius = this.options.compatibilityMode === 'v1'
        ? lerp(this.lastRadius, radius, t)
        : this.radiusFor(pressure)
      dabs.push(this.makeDab(x, y, dabRadius, pressure))
      this.lastRadius = dabRadius
      this.residual = 0
    }

    this.residual += distance - traveled
    this.lastPoint = current
    this.lastRadius = radius
  }

  private reset(): void {
    this.ctx = null
    this.buffer.length = 0
    this.spline.reset()
    this.lastVelocityPoint = null
    this.lastPoint = null
    this.lastRadius = 0
    this.residual = 0
    this.lastDirection = { x: 0, y: 0 }
  }

  private resolveBufferedPoint(): BufferedPoint {
    let x = 0
    let y = 0
    let pressure = 0
    let time = 0

    for (const point of this.buffer) {
      x += point.x
      y += point.y
      pressure += this.resolvePressure(point)
      time += point.time
    }

    const n = this.buffer.length
    const latest = this.buffer[this.buffer.length - 1]!
    return {
      ...latest,
      x: x / n,
      y: y / n,
      pressure: latest.pressure,
      time: time / n,
      resolvedPressure: pressure / n,
    }
  }

  private resolvePressure(point: BrushInputPoint): number {
    if (point.hasPressure !== false)
      return clamp01(point.pressure)

    const previous = this.lastVelocityPoint ?? this.lastPoint
    if (!previous)
      return 1

    const dt = Math.max(1, point.time - previous.time)
    const velocity = Math.hypot(point.x - previous.x, point.y - previous.y) / dt
    return 1 - clamp01(velocity / this.options.pressureVelocity)
  }

  private radiusFor(pressure: number): number {
    const maxRadius = this.ctx!.baseSize / 2
    return lerp(
      this.options.minSizeRatio * maxRadius,
      this.options.maxSizeRatio * maxRadius,
      this.sizeCurve(clamp01(pressure)),
    )
  }

  private opacityFor(pressure: number): number {
    return lerp(
      this.options.minOpacity,
      this.options.maxOpacity,
      this.opacityCurve(clamp01(pressure)),
    )
  }

  private makeDab(x: number, y: number, radius: number, pressure: number): BrushDab {
    return {
      x,
      y,
      radius,
      opacity: this.opacityFor(pressure),
      color: { ...this.ctx!.color },
      hardness: this.options.hardness,
      tipId: this.options.tipId,
      ...(this.options.binaryMode ? { binaryMode: true } : {}),
    }
  }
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
