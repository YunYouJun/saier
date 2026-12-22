import type { BrushInputPoint } from '../src'
import { describe, expect, it } from 'vitest'
import {
  clampPredictedPath,
  computeNativeMaxPredictPx,
  MAX_PREDICT_STABILIZER_LEVEL,
  NATIVE_PREDICT_FRAME_MS,
  StrokePredictor,
} from '../src'

function pt(x: number, y: number, time: number, pressure = 0.7): BrushInputPoint {
  return { x, y, time, pressure, hasPressure: true, pointerType: 'pen' }
}

describe('strokePredictor (parity with crates/saier-brush/src/predictor.rs)', () => {
  it('exposes native prediction horizon and radius-clamped max displacement', () => {
    expect(NATIVE_PREDICT_FRAME_MS).toBe(6)
    expect(MAX_PREDICT_STABILIZER_LEVEL).toBe(15)
    expect(computeNativeMaxPredictPx(1)).toBe(4)
    expect(computeNativeMaxPredictPx(6)).toBe(9)
    expect(computeNativeMaxPredictPx(20)).toBe(14)
  })

  it('returns empty predictions with fewer than 2 samples or non-positive parameters', () => {
    const predictor = new StrokePredictor()
    expect(predictor.predictAhead(1, 6, 14)).toEqual([])
    expect(predictor.lastPoint()).toBeNull()

    predictor.push(pt(10, 10, 0))
    expect(predictor.lastPoint()?.x).toBe(10)
    expect(predictor.predictAhead(1, 6, 14)).toEqual([])

    predictor.push(pt(20, 10, 10))
    expect(predictor.predictAhead(0, 6, 14)).toEqual([])
    expect(predictor.predictAhead(1, 0, 14)).toEqual([])
    expect(predictor.predictAhead(1, 6, 0)).toEqual([])
  })

  it('extrapolates damped velocity from 2 and 3 samples and matches Rust math', () => {
    const predictor = new StrokePredictor()
    predictor.push(pt(0, 0, 0, 0.5))
    predictor.push(pt(10, 0, 10, 0.8))

    // vx = 1 px/ms, dt = 6ms, damping = 1 => dx = 6
    const p2 = predictor.predictAhead(1, 6, 14)
    expect(p2).toHaveLength(1)
    expect(p2[0]!.x).toBeCloseTo(16, 6)
    expect(p2[0]!.y).toBeCloseTo(0, 6)
    expect(p2[0]!.pressure).toBeCloseTo(0.8, 6)
    expect(p2[0]!.time).toBeCloseTo(16, 6)

    // 3 samples: oldVx = 1, newVx = 2 => blended vx = 2 * 0.75 + 1 * 0.25 = 1.75
    predictor.push(pt(30, 0, 20, 0.9))
    const p3 = predictor.predictAhead(2, 6, 50)
    expect(p3).toHaveLength(2)
    expect(p3[0]!.x).toBeCloseTo(30 + 1.75 * 6, 6)
    expect(p3[1]!.x).toBeCloseTo(30 + 1.75 * 6 + 1.75 * 6 * 0.75, 6)

    predictor.reset()
    expect(predictor.lastPoint()).toBeNull()
    expect(predictor.predictAhead(1, 6, 14)).toEqual([])
  })

  it('clamps cumulative predicted offset to maxPredictPx without overshoot', () => {
    const predictor = new StrokePredictor()
    predictor.push(pt(0, 0, 0))
    predictor.push(pt(100, 0, 4))

    const predicted = predictor.predictAhead(2, 6, 10)
    expect(predicted).toHaveLength(1)
    expect(predicted[0]!.x).toBeCloseTo(110, 6)
    expect(predicted[0]!.y).toBeCloseTo(0, 6)
  })

  it('clamps browser-supplied predicted paths along their segment direction', () => {
    const anchor = pt(10, 10, 0)
    const clamped = clampPredictedPath(anchor, [
      pt(16, 10, 4),
      pt(30, 10, 8),
      pt(50, 10, 12),
    ], 10)

    expect(clamped).toHaveLength(2)
    expect(clamped[0]!.x).toBeCloseTo(16, 6)
    expect(clamped[1]!.x).toBeCloseTo(20, 6)
    expect(clamped[1]!.y).toBeCloseTo(10, 6)

    expect(clampPredictedPath(anchor, [], 10)).toEqual([])
  })
})
