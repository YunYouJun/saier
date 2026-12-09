import type { BrushInputPoint } from '../types'

export type StabilizerMode
  = | { kind: 'off' }
    | { kind: 'weighted-average', window: number }
    | { kind: 'pull-string', radius: number, damping: number }

export type StabilizerGuideSegment = [{ x: number, y: number }, { x: number, y: number }]

export interface StabilizerOptions {
  /** 0 = passthrough, 1 = moving average, 2 = exponential, 3+ = SAI-style lazy rope. */
  strength?: number
  /** Optional SAI2 23-level mode (`0` = off, `1..=15` = time-weighted average, `16..=22` = `S-1..S-7` pull-string). */
  sai2Level?: number
  movingAverageWindow?: number
  exponentialAlpha?: number
  /** Base lazy-rope radius in document px. Defaults to a strength-derived value. */
  ropeLength?: number
  /** Pointer speed in document px/ms where lazy-rope shortening starts. */
  velocityMin?: number
  /** Pointer speed in document px/ms where lazy-rope shortening reaches its maximum. */
  velocityMax?: number
  /** Fraction of `ropeLength` kept at `velocityMax`. Lower follows fast strokes more closely. */
  fastRopeRatio?: number
}

export class Stabilizer {
  readonly strength: number
  readonly sai2Level: number | undefined
  readonly mode: StabilizerMode | undefined

  private readonly movingAverageWindow: number
  private readonly exponentialAlpha: number
  private readonly ropeLength: number
  private readonly velocityMin: number
  private readonly velocityMax: number
  private readonly fastRopeRatio: number
  private readonly buffer: BrushInputPoint[] = []
  private smoothed: BrushInputPoint | null = null
  private lastRaw: BrushInputPoint | null = null

  /** Creates a stabilizer from SAI2's full 23-level scale (`0..=15` + `16..=22` for `S-1..S-7`). */
  static fromSai2Level(level: number): Stabilizer {
    return new Stabilizer({ sai2Level: level })
  }

  /** Formats a level in `0..=22` as SAI2's label (`"0"`..`"15"` or `"S-1"`..`"S-7"`). */
  static sai2Label(level: number): string {
    const clamped = clampSai2Level(level)
    return clamped <= 15 ? String(clamped) : `S-${clamped - 15}`
  }

  constructor(options: StabilizerOptions = {}) {
    if (options.sai2Level !== undefined) {
      const clamped = clampSai2Level(options.sai2Level)
      this.sai2Level = clamped
      this.mode = resolveSai2Mode(clamped)
      this.strength = clamped
    }
    else {
      this.sai2Level = undefined
      this.mode = undefined
      this.strength = Math.max(0, finiteOr(options.strength, 0))
    }
    this.movingAverageWindow = Math.max(1, finiteOr(options.movingAverageWindow, 4))
    this.exponentialAlpha = clamp(finiteOr(options.exponentialAlpha, 0.35), 0.05, 1)
    this.ropeLength = Math.max(0, finiteOr(options.ropeLength, defaultRopeLength(this.strength)))
    this.velocityMin = Math.max(0, finiteOr(options.velocityMin, 0.08))
    this.velocityMax = Math.max(this.velocityMin + 0.000001, finiteOr(options.velocityMax, 1.2))
    this.fastRopeRatio = clamp(finiteOr(options.fastRopeRatio, 0.45), 0.1, 1)
  }

  push(point: BrushInputPoint): BrushInputPoint[] {
    const raw = clonePoint(point)
    const previousRaw = this.lastRaw
    this.lastRaw = raw

    if (this.mode)
      return [this.pushSai2(raw, this.mode)]

    if (this.strength <= 0)
      return [raw]

    if (this.strength < 2)
      return [this.pushMovingAverage(raw)]

    if (this.strength < 3)
      return [this.pushExponential(raw)]

    return [this.pushLazyRope(raw, previousRaw)]
  }

  flush(): BrushInputPoint[] {
    if (this.mode)
      return this.flushSai2(this.mode)

    if (!this.lastRaw || this.strength < 3)
      return []

    const current = this.smoothed
    if (!current || (current.x === this.lastRaw.x && current.y === this.lastRaw.y))
      return []

    this.smoothed = clonePoint(this.lastRaw)
    return [clonePoint(this.lastRaw)]
  }

  /** Returns the active pull-string tether `[ink, raw]` for UI preview when separated by `> 1px`. */
  guideSegment(): StabilizerGuideSegment | null {
    const isPullString = this.mode ? this.mode.kind === 'pull-string' : this.strength >= 3
    if (!isPullString || !this.smoothed || !this.lastRaw)
      return null

    if (Math.hypot(this.lastRaw.x - this.smoothed.x, this.lastRaw.y - this.smoothed.y) <= 1)
      return null

    return [
      { x: this.smoothed.x, y: this.smoothed.y },
      { x: this.lastRaw.x, y: this.lastRaw.y },
    ]
  }

  reset(): void {
    this.buffer.length = 0
    this.smoothed = null
    this.lastRaw = null
  }

  private pushMovingAverage(point: BrushInputPoint): BrushInputPoint {
    this.buffer.push(point)
    if (this.buffer.length > this.movingAverageWindow)
      this.buffer.shift()

    const avg = averagePoints(this.buffer)
    return {
      ...point,
      x: avg.x,
      y: avg.y,
    }
  }

  private pushExponential(point: BrushInputPoint): BrushInputPoint {
    this.buffer.push(point)
    if (this.buffer.length > this.movingAverageWindow)
      this.buffer.shift()
    const avg = averagePoints(this.buffer)
    const target = {
      ...point,
      x: avg.x,
      y: avg.y,
    }

    if (!this.smoothed) {
      this.smoothed = clonePoint(target)
      return clonePoint(target)
    }

    const alpha = Math.max(0.05, Math.min(1, this.exponentialAlpha))
    this.smoothed = {
      ...target,
      x: lerp(this.smoothed.x, target.x, alpha),
      y: lerp(this.smoothed.y, target.y, alpha),
    }
    return clonePoint(this.smoothed)
  }

  private pushLazyRope(point: BrushInputPoint, previousRaw: BrushInputPoint | null): BrushInputPoint {
    if (!this.smoothed) {
      this.smoothed = clonePoint(point)
      return clonePoint(point)
    }

    const ropeLength = this.effectiveRopeLength(point, previousRaw)
    const dx = point.x - this.smoothed.x
    const dy = point.y - this.smoothed.y
    const distance = Math.hypot(dx, dy)
    if (distance <= ropeLength) {
      this.smoothed = {
        ...point,
        x: this.smoothed.x,
        y: this.smoothed.y,
      }
      return clonePoint(this.smoothed)
    }

    const pull = (distance - ropeLength) / distance
    this.smoothed = {
      ...point,
      x: this.smoothed.x + dx * pull,
      y: this.smoothed.y + dy * pull,
    }
    return clonePoint(this.smoothed)
  }

  private pushSai2(point: BrushInputPoint, mode: StabilizerMode): BrushInputPoint {
    let out: BrushInputPoint
    switch (mode.kind) {
      case 'off':
        out = point
        break
      case 'weighted-average': {
        this.buffer.push(point)
        while (this.buffer.length > 64)
          this.buffer.shift()

        const level = Math.max(0, mode.window - 1)
        const windowMs = level * 5 + 10
        const timeAdvancing = this.buffer.length > 0 && point.time > this.buffer[0]!.time
        if (timeAdvancing) {
          while (this.buffer.length > 2 && point.time - this.buffer[0]!.time > windowMs)
            this.buffer.shift()
        }
        else {
          const maxLen = Math.max(1, mode.window)
          while (this.buffer.length > maxLen)
            this.buffer.shift()
        }

        let wSum = 0
        let sx = 0
        let sy = 0
        let sp = 0
        let stx = 0
        let sty = 0
        let hasTiltX = point.tiltX !== undefined
        let hasTiltY = point.tiltY !== undefined

        for (let i = 0; i < this.buffer.length; i++) {
          const pt = this.buffer[i]!
          const w = timeAdvancing
            ? clamp(1 - Math.max(0, point.time - pt.time) / windowMs, 0.08, 1)
            : i + 1
          wSum += w
          sx += pt.x * w
          sy += pt.y * w
          sp += pt.pressure * w
          stx += (pt.tiltX ?? 0) * w
          sty += (pt.tiltY ?? 0) * w
          if (pt.tiltX !== undefined)
            hasTiltX = true
          if (pt.tiltY !== undefined)
            hasTiltY = true
        }

        out = {
          ...point,
          x: sx / wSum,
          y: sy / wSum,
          pressure: sp / wSum,
          time: point.time,
        }
        if (hasTiltX)
          out.tiltX = stx / wSum
        if (hasTiltY)
          out.tiltY = sty / wSum
        break
      }
      case 'pull-string': {
        const ink = this.smoothed
        if (!ink) {
          this.smoothed = clonePoint(point)
          return clonePoint(point)
        }

        const dx = point.x - ink.x
        const dy = point.y - ink.y
        const dist = Math.hypot(dx, dy)
        if (dist <= mode.radius) {
          out = {
            ...point,
            x: ink.x,
            y: ink.y,
            pressure: ink.pressure + (point.pressure - ink.pressure) * 0.25,
            time: point.time,
          }
          if (ink.tiltX !== undefined)
            out.tiltX = ink.tiltX
          else
            delete out.tiltX
          if (ink.tiltY !== undefined)
            out.tiltY = ink.tiltY
          else
            delete out.tiltY
        }
        else {
          const targetX = point.x - (dx / dist) * mode.radius
          const targetY = point.y - (dy / dist) * mode.radius
          const follow = clamp(1 - mode.damping, 0.35, 0.90)
          out = {
            ...point,
            x: ink.x + (targetX - ink.x) * follow,
            y: ink.y + (targetY - ink.y) * follow,
            pressure: ink.pressure + (point.pressure - ink.pressure) * follow,
            time: point.time,
          }
          if (ink.tiltX !== undefined || point.tiltX !== undefined)
            out.tiltX = lerp(ink.tiltX ?? 0, point.tiltX ?? 0, follow)
          if (ink.tiltY !== undefined || point.tiltY !== undefined)
            out.tiltY = lerp(ink.tiltY ?? 0, point.tiltY ?? 0, follow)
        }
        break
      }
    }

    this.smoothed = clonePoint(out)
    return clonePoint(out)
  }

  private flushSai2(mode: StabilizerMode): BrushInputPoint[] {
    const ink = this.smoothed
    const raw = this.lastRaw
    if (!ink || !raw)
      return []

    const dist = Math.hypot(raw.x - ink.x, raw.y - ink.y)
    if (dist < 0.75)
      return []

    const steps = mode.kind === 'off' ? 0 : mode.kind === 'weighted-average' ? 4 : 6
    if (steps === 0)
      return []

    const tail: BrushInputPoint[] = []
    for (let i = 1; i <= steps; i++) {
      const t = i / steps
      const ease = 1 - (1 - t) * (1 - t)
      const pTaper = Math.max(0.05, ink.pressure * (1 - 0.35 * t))
      const pt: BrushInputPoint = {
        ...raw,
        x: ink.x + (raw.x - ink.x) * ease,
        y: ink.y + (raw.y - ink.y) * ease,
        pressure: pTaper,
        time: ink.time + (raw.time - ink.time) * t,
      }
      if (ink.tiltX !== undefined || raw.tiltX !== undefined)
        pt.tiltX = lerp(ink.tiltX ?? 0, raw.tiltX ?? 0, ease)
      if (ink.tiltY !== undefined || raw.tiltY !== undefined)
        pt.tiltY = lerp(ink.tiltY ?? 0, raw.tiltY ?? 0, ease)
      tail.push(pt)
    }

    if (tail.length > 0)
      this.smoothed = clonePoint(tail[tail.length - 1]!)
    return tail
  }

  private effectiveRopeLength(point: BrushInputPoint, previousRaw: BrushInputPoint | null): number {
    if (!previousRaw || this.ropeLength <= 0)
      return this.ropeLength

    const dt = Math.max(1, point.time - previousRaw.time)
    const speed = Math.hypot(point.x - previousRaw.x, point.y - previousRaw.y) / dt
    const fastness = clamp01((speed - this.velocityMin) / (this.velocityMax - this.velocityMin))
    return this.ropeLength * lerp(1, this.fastRopeRatio, fastness)
  }
}

function averagePoints(points: BrushInputPoint[]): { x: number, y: number } {
  let x = 0
  let y = 0
  for (const point of points) {
    x += point.x
    y += point.y
  }
  return {
    x: x / points.length,
    y: y / points.length,
  }
}

function clonePoint(point: BrushInputPoint): BrushInputPoint {
  return { ...point }
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t
}

function defaultRopeLength(strength: number): number {
  return strength < 3 ? 0 : 4 * strength
}

function clamp01(value: number): number {
  return clamp(value, 0, 1)
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value))
}

function clampSai2Level(level: number): number {
  return Math.max(0, Math.min(22, Math.round(finiteOr(level, 0))))
}

function resolveSai2Mode(clamped: number): StabilizerMode {
  if (clamped <= 0)
    return { kind: 'off' }
  if (clamped <= 15)
    return { kind: 'weighted-average', window: Math.min(16, Math.max(2, clamped + 1)) }
  const sIdx = clamped - 16
  return {
    kind: 'pull-string',
    radius: 6 + sIdx * 5.5,
    damping: clamp(0.38 - sIdx * 0.032, 0.16, 0.45),
  }
}

function finiteOr(value: number | undefined, fallback: number): number {
  return value !== undefined && Number.isFinite(value) ? value : fallback
}
