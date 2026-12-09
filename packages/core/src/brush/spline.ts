export interface StrokeSplinePoint {
  x: number
  y: number
  pressure: number
  time: number
  tiltX?: number
  tiltY?: number
  twist?: number
  hasPressure?: boolean
  pointerType?: string
}

const EPSILON = 1e-4
const DEFAULT_TOLERANCE_PX = 0.25
const DEFAULT_MAX_SUBSTEPS = 64

/**
 * Subdivides the curve segment `q1 -> q2` using a centripetal Catmull-Rom spline
 * (alpha = 0.5) converted to a cubic Bezier and bounded by Wang's flatness criterion.
 *
 * Returns the intermediate micro-segment endpoints excluding `q1` and ending at exact `q2`.
 */
export function subdivideCatmullRomSegment<T extends StrokeSplinePoint>(
  q0: T,
  q1: T,
  q2: T,
  q3: T,
  tolerancePx = DEFAULT_TOLERANCE_PX,
  maxSubSteps = DEFAULT_MAX_SUBSTEPS,
): T[] {
  const d01 = Math.hypot(q1.x - q0.x, q1.y - q0.y)
  const d12 = Math.hypot(q2.x - q1.x, q2.y - q1.y)
  const d23 = Math.hypot(q3.x - q2.x, q3.y - q2.y)
  if (d12 <= EPSILON)
    return []

  const dt0 = Math.sqrt(Math.max(d01, EPSILON))
  const dt1 = Math.sqrt(Math.max(d12, EPSILON))
  const dt2 = Math.sqrt(Math.max(d23, EPSILON))

  const t1x = ((q1.x - q0.x) / dt0 - (q2.x - q0.x) / (dt0 + dt1) + (q2.x - q1.x) / dt1) * dt1
  const t1y = ((q1.y - q0.y) / dt0 - (q2.y - q0.y) / (dt0 + dt1) + (q2.y - q1.y) / dt1) * dt1
  const t2x = ((q2.x - q1.x) / dt1 - (q3.x - q1.x) / (dt1 + dt2) + (q3.x - q2.x) / dt2) * dt1
  const t2y = ((q2.y - q1.y) / dt1 - (q3.y - q1.y) / (dt1 + dt2) + (q3.y - q2.y) / dt2) * dt1

  const b0x = q1.x
  const b0y = q1.y
  const b1x = q1.x + t1x / 3
  const b1y = q1.y + t1y / 3
  const b2x = q2.x - t2x / 3
  const b2y = q2.y - t2y / 3
  const b3x = q2.x
  const b3y = q2.y

  const spanX = q2.x - q1.x
  const spanY = q2.y - q1.y
  const dd1 = Math.hypot(spanX - (2 * t1x + t2x) / 3, spanY - (2 * t1y + t2y) / 3)
  const dd2 = Math.hypot((t1x + 2 * t2x) / 3 - spanX, (t1y + 2 * t2y) / 3 - spanY)
  const maxDd = Math.max(dd1, dd2)

  if (maxDd <= 1e-5)
    return [{ ...q2 }]

  const tol = Math.max(0.05, tolerancePx)
  const nFlat = Math.ceil(Math.sqrt((0.75 * maxDd) / tol))
  const nLen = Math.ceil(d12 / 8)
  const subSteps = Math.min(Math.max(2, maxSubSteps), Math.max(2, nFlat, nLen))

  const out: T[] = []
  for (let i = 1; i <= subSteps; i++) {
    if (i === subSteps) {
      out.push({ ...q2 })
      break
    }

    const u = i / subSteps
    const inv = 1 - u
    const w0 = inv * inv * inv
    const w1 = 3 * inv * inv * u
    const w2 = 3 * inv * u * u
    const w3 = u * u * u

    const x = w0 * b0x + w1 * b1x + w2 * b2x + w3 * b3x
    const y = w0 * b0y + w1 * b1y + w2 * b2y + w3 * b3y
    const point: T = {
      ...q1,
      x,
      y,
      pressure: lerp(q1.pressure, q2.pressure, u),
      time: lerp(q1.time, q2.time, u),
    }

    if (q1.tiltX !== undefined || q2.tiltX !== undefined)
      point.tiltX = lerp(q1.tiltX ?? 0, q2.tiltX ?? 0, u)
    if (q1.tiltY !== undefined || q2.tiltY !== undefined)
      point.tiltY = lerp(q1.tiltY ?? 0, q2.tiltY ?? 0, u)

    out.push(point)
  }

  return out
}

/**
 * Streaming 1-point-lag centripetal Catmull-Rom spline builder.
 *
 * Accepts raw or stabilized input points one at a time and yields C1-continuous
 * subdivided micro-segments ready for dab spacing.
 */
export class CatmullRomSpline<T extends StrokeSplinePoint = StrokeSplinePoint> {
  private p0: T | null = null
  private p1: T | null = null
  private p2: T | null = null

  private readonly tolerancePx: number
  private readonly maxSubSteps: number

  constructor(tolerancePx = DEFAULT_TOLERANCE_PX, maxSubSteps = DEFAULT_MAX_SUBSTEPS) {
    this.tolerancePx = tolerancePx
    this.maxSubSteps = maxSubSteps
  }

  reset(): void {
    this.p0 = null
    this.p1 = null
    this.p2 = null
  }

  push(point: T): T[] {
    const pt = { ...point }

    if (!this.p1) {
      this.p1 = pt
      return [{ ...pt }]
    }

    if (!this.p2) {
      if (Math.hypot(pt.x - this.p1.x, pt.y - this.p1.y) <= EPSILON)
        return []
      this.p2 = pt
      return []
    }

    if (Math.hypot(pt.x - this.p2.x, pt.y - this.p2.y) <= EPSILON)
      return []

    const q0 = this.p0 ?? reflectPoint(this.p1, this.p2)
    const seg = subdivideCatmullRomSegment(
      q0,
      this.p1,
      this.p2,
      pt,
      this.tolerancePx,
      this.maxSubSteps,
    )
    this.p0 = this.p1
    this.p1 = this.p2
    this.p2 = pt
    return seg
  }

  finish(): T[] {
    const p1 = this.p1
    const p2 = this.p2
    if (!p1 || !p2) {
      this.reset()
      return []
    }

    const q0 = this.p0 ?? reflectPoint(p1, p2)
    const q3 = reflectPoint(p2, p1)
    const seg = subdivideCatmullRomSegment(
      q0,
      p1,
      p2,
      q3,
      this.tolerancePx,
      this.maxSubSteps,
    )
    this.reset()
    return seg
  }

  /**
   * Read-only preview of the uncommitted final segment `[p1, ...subdivided(p1 -> p2)]`.
   */
  pendingSegment(): T[] {
    if (!this.p1 || !this.p2)
      return []

    const q0 = this.p0 ?? reflectPoint(this.p1, this.p2)
    const q3 = reflectPoint(this.p2, this.p1)
    return [
      { ...this.p1 },
      ...subdivideCatmullRomSegment(
        q0,
        this.p1,
        this.p2,
        q3,
        this.tolerancePx,
        this.maxSubSteps,
      ),
    ]
  }
}

function reflectPoint<T extends StrokeSplinePoint>(anchor: T, other: T): T {
  return {
    ...anchor,
    x: 2 * anchor.x - other.x,
    y: 2 * anchor.y - other.y,
    pressure: 2 * anchor.pressure - other.pressure,
    time: 2 * anchor.time - other.time,
  }
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t
}
