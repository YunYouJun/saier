import type { BrushInputPoint } from '../types'

/**
 * Default single-frame prediction horizon matching Rust native
 * `saier_studio::controller` (`frame_dt_ms = 6.0`).
 */
export const NATIVE_PREDICT_FRAME_MS = 6

/**
 * Maximum SAI2 stabilizer level where transient stroke prediction is active
 * (pull-string levels `16..=22` / `S-1..S-7` disable prediction).
 */
export const MAX_PREDICT_STABILIZER_LEVEL = 15

/**
 * Native prediction displacement clamp (`clamp(radius * 1.5, 4, 14)`).
 */
export function computeNativeMaxPredictPx(radius: number): number {
  const safeRadius = Number.isFinite(radius) ? Math.max(0, radius) : 0
  return Math.max(4, Math.min(14, safeRadius * 1.5))
}

/**
 * Clamp a sequence of browser-provided predicted points so total cumulative
 * displacement from `anchor` never exceeds `maxPredictPx`.
 */
export function clampPredictedPath(
  anchor: BrushInputPoint,
  candidates: readonly BrushInputPoint[],
  maxPredictPx: number,
): BrushInputPoint[] {
  if (candidates.length === 0 || !Number.isFinite(maxPredictPx) || maxPredictPx <= 0)
    return []

  const out: BrushInputPoint[] = []
  let curX = anchor.x
  let curY = anchor.y
  let totalDist = 0

  for (const candidate of candidates) {
    if (!Number.isFinite(candidate.x) || !Number.isFinite(candidate.y))
      continue

    const dx = candidate.x - curX
    const dy = candidate.y - curY
    const stepDist = Math.hypot(dx, dy)
    if (stepDist <= 1e-4)
      continue

    const remaining = Math.max(0, maxPredictPx - totalDist)
    if (remaining <= 1e-4)
      break

    const scale = stepDist > remaining ? remaining / stepDist : 1
    curX += dx * scale
    curY += dy * scale
    totalDist += stepDist * scale

    out.push({
      ...candidate,
      x: curX,
      y: curY,
    })

    if (scale < 1)
      break
  }

  return out
}

/**
 * 1-frame ahead kinematic stroke predictor for the transient prediction overlay.
 *
 * Mirrors `crates/saier-brush/src/predictor.rs`: extrapolates damped velocity
 * from the most recent stabilized samples and clamps maximum predicted offset
 * so fast flicks feel lower-latency without overshoot.
 */
export class StrokePredictor {
  private readonly history: BrushInputPoint[] = []

  /** Clears prediction history at stroke start/end/cancel. */
  reset(): void {
    this.history.length = 0
  }

  /** Returns the most recently pushed stabilized sample, if any. */
  lastPoint(): BrushInputPoint | null {
    return this.history.length > 0 ? this.history[this.history.length - 1]! : null
  }

  /** Records the latest real stabilized pointer sample (never feed predicted points). */
  push(point: BrushInputPoint): void {
    if (this.history.length === 3)
      this.history.shift()
    this.history.push({ ...point })
  }

  /**
   * Predicts `steps` future points spaced by `frameDtMs`, clamping total
   * displacement from the last real point to `maxPredictPx`.
   */
  predictAhead(
    steps = 1,
    frameDtMs = NATIVE_PREDICT_FRAME_MS,
    maxPredictPx = 14,
  ): BrushInputPoint[] {
    if (steps <= 0 || this.history.length < 2 || frameDtMs <= 0 || maxPredictPx <= 0)
      return []

    const last = this.history[this.history.length - 1]!
    const prev = this.history[this.history.length - 2]!
    const dt = Math.max(1, last.time - prev.time)

    let vx = (last.x - prev.x) / dt
    let vy = (last.y - prev.y) / dt

    if (this.history.length === 3) {
      const prev2 = this.history[0]!
      const dtPrev = Math.max(1, prev.time - prev2.time)
      const oldVx = (prev.x - prev2.x) / dtPrev
      const oldVy = (prev.y - prev2.y) / dtPrev
      vx = vx * 0.75 + oldVx * 0.25
      vy = vy * 0.75 + oldVy * 0.25
    }

    const out: BrushInputPoint[] = []
    let curX = last.x
    let curY = last.y
    let totalDist = 0
    let curTime = last.time

    for (let step = 0; step < steps; step++) {
      const damping = 0.75 ** step
      const dx = vx * frameDtMs * damping
      const dy = vy * frameDtMs * damping
      const stepDist = Math.hypot(dx, dy)
      if (stepDist <= 1e-4)
        break

      const remaining = Math.max(0, maxPredictPx - totalDist)
      if (remaining <= 1e-4)
        break

      const scale = stepDist > remaining ? remaining / stepDist : 1
      curX += dx * scale
      curY += dy * scale
      totalDist += stepDist * scale
      curTime += frameDtMs

      out.push({
        x: curX,
        y: curY,
        pressure: last.pressure,
        hasPressure: last.hasPressure,
        pointerType: last.pointerType,
        tiltX: last.tiltX,
        tiltY: last.tiltY,
        twist: last.twist,
        time: curTime,
      })
    }

    return out
  }
}
