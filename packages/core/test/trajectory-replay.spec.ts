import type { SaierTrajectoryDocument } from '../src'
import { describe, expect, it } from 'vitest'
import {
  assertSaierTrajectoryDocument,
  createDemoTrajectoryDocument,
  SAIER_TRAJECTORY_SCHEMA,
  TrajectoryReplayPlayer,
} from '../src'

function countNonPaperPixels(
  rgba: Uint8ClampedArray,
  paper: [number, number, number, number],
): number {
  let count = 0
  for (let i = 0; i < rgba.length; i += 4) {
    if (rgba[i] !== paper[0] || rgba[i + 1] !== paper[1] || rgba[i + 2] !== paper[2])
      count += 1
  }
  return count
}

describe('trajectoryReplayPlayer', () => {
  it('progressively renders strokes, tracks cursor mid-replay, and scrubs deterministically', () => {
    const paper: [number, number, number, number] = [255, 255, 255, 255]
    const doc: SaierTrajectoryDocument = {
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 96, height: 96, background: paper },
      layers: [{ id: 'ink', z: 0, blendMode: 'normal', opacity: 1 }],
      operations: [
        {
          id: 'h-1',
          type: 'hover',
          points: [{ t: 0, x: 5, y: 5 }, { t: 10, x: 16, y: 24 }],
        },
        {
          id: 's-1',
          type: 'stroke',
          layerId: 'ink',
          tool: 'brush',
          presetId: 'pen',
          color: { r: 20, g: 30, b: 200, a: 1 },
          size: 10,
          opacity: 1,
          hardness: 0.9,
          events: [
            { kind: 'point', t: 0, x: 16, y: 24, pressure: 0.8 },
            { kind: 'point', t: 16, x: 32, y: 36, pressure: 0.85 },
            { kind: 'point', t: 32, x: 48, y: 48, pressure: 0.9 },
            { kind: 'point', t: 48, x: 64, y: 60, pressure: 0.9 },
            { kind: 'point', t: 64, x: 80, y: 72, pressure: 0.9 },
          ],
        },
      ],
    }

    const player = new TrajectoryReplayPlayer(doc)
    const f0 = player.renderAtProgress(0)
    expect(countNonPaperPixels(f0.rgba, paper)).toBe(0)
    expect(f0.cursor).toBeNull()

    const fMid = player.renderAtProgress(0.75)
    const inkMid = countNonPaperPixels(fMid.rgba, paper)
    expect(inkMid).toBeGreaterThan(0)
    expect(fMid.cursor).not.toBeNull()
    expect(fMid.trail.length).toBeGreaterThan(0)

    const fEnd = player.renderAtProgress(1)
    const inkEnd = countNonPaperPixels(fEnd.rgba, paper)
    expect(inkEnd).toBeGreaterThan(inkMid)
    expect(fEnd.cursor).toBeNull()
    const sampleOff = (48 * 96 + 48) * 4
    expect(fEnd.rgba[sampleOff]!).toBeLessThan(60)
    expect(fEnd.rgba[sampleOff + 1]!).toBeLessThan(80)
    expect(fEnd.rgba[sampleOff + 2]!).toBeGreaterThan(160)

    // Backward scrub matches a fresh player at the same progress byte-for-byte.
    const fBack = player.renderAtProgress(0.75)
    expect(fBack.rgba).toEqual(fMid.rgba)

    // Disabling hover removes hover units.
    const unitsWithHover = player.getTotalUnits(true)
    const fNoHover = player.renderAtProgress(1, { includeHover: false })
    expect(fNoHover.totalUnits).toBeLessThan(unitsWithHover)
  })

  it('supports flood fill, clippingMask multiply blending, layer clear, and delete', () => {
    const paper: [number, number, number, number] = [255, 255, 255, 255]
    const doc: SaierTrajectoryDocument = {
      schema: SAIER_TRAJECTORY_SCHEMA,
      canvas: { width: 64, height: 64, background: paper },
      layers: [
        { id: 'base', z: 0, blendMode: 'normal', opacity: 1 },
        { id: 'shade', z: 1, blendMode: 'multiply', opacity: 1, clippingMask: true },
        { id: 'line', z: 2, blendMode: 'normal', opacity: 1 },
      ],
      operations: [
        // Draw a closed box on `line`.
        {
          id: 'box',
          type: 'stroke',
          layerId: 'line',
          tool: 'brush',
          presetId: 'pen',
          color: { r: 0, g: 0, b: 0, a: 1 },
          size: 4,
          opacity: 1,
          hardness: 1,
          events: [
            { kind: 'point', t: 0, x: 10, y: 10, pressure: 1 },
            { kind: 'point', t: 10, x: 54, y: 10, pressure: 1 },
            { kind: 'point', t: 20, x: 54, y: 54, pressure: 1 },
            { kind: 'point', t: 30, x: 10, y: 54, pressure: 1 },
            { kind: 'point', t: 40, x: 10, y: 10, pressure: 1 },
          ],
        },
        // Flood fill interior on `base`.
        {
          id: 'fill-1',
          type: 'fill',
          layerId: 'base',
          color: { r: 220, g: 240, b: 255, a: 1 },
          opacity: 1,
          seeds: [[32, 32]],
          referenceLayers: ['line'],
          tolerance: 20,
        },
        // Paint outside box on clipped `shade`: must NOT affect (2, 2).
        {
          id: 'shade-1',
          type: 'stroke',
          layerId: 'shade',
          tool: 'brush',
          presetId: 'pen',
          color: { r: 120, g: 120, b: 200, a: 1 },
          size: 20,
          opacity: 1,
          hardness: 1,
          events: [{ kind: 'point', t: 0, x: 2, y: 2, pressure: 1 }],
        },
        {
          id: 'clear-base',
          type: 'layer:clear',
          layerId: 'base',
        },
        {
          id: 'delete-line',
          type: 'layer:delete',
          layerId: 'line',
        },
      ],
    }

    const player = new TrajectoryReplayPlayer(doc)
    const afterFill = player.renderAtOperation(1)
    const centerIdx = (32 * 64 + 32) * 4
    expect(afterFill.rgba[centerIdx]).toBeLessThan(230)
    expect(afterFill.rgba[centerIdx + 2]).toBeGreaterThan(240)

    const afterShade = player.renderAtOperation(2)
    const outsideIdx = (2 * 64 + 2) * 4
    expect(afterShade.rgba[outsideIdx]).toBe(255)
    expect(afterShade.rgba[outsideIdx + 1]).toBe(255)
    expect(afterShade.rgba[outsideIdx + 2]).toBe(255)

    const afterDelete = player.renderAtOperation(4)
    expect(countNonPaperPixels(afterDelete.rgba, paper)).toBe(0)
  })

  it('provides a valid built-in demo trajectory that renders visibly', () => {
    const demo = createDemoTrajectoryDocument()
    expect(() => assertSaierTrajectoryDocument(demo)).not.toThrow()
    const player = new TrajectoryReplayPlayer(demo)
    const finalFrame = player.renderAtProgress(1)
    expect(finalFrame.width).toBe(512)
    expect(finalFrame.height).toBe(512)
    expect(countNonPaperPixels(finalFrame.rgba, demo.canvas.background!)).toBeGreaterThan(5000)
  })
})
