import type { BrushInputPoint, SaierStrokeCommit } from '@saier/core'
import type {
  Painter,
  PainterStrokeCommittedEvent,
  PainterStrokeCommittedSummaryEvent,
  PainterStrokeEventScope,
} from '../src'
import {
  BUILTIN_BRUSH_ENGINE_VERSION,
  CALLIGRAPHY_ENGINE_VERSION,
  LEGACY_BRUSH_ENGINE_VERSION,
  LEGACY_CALLIGRAPHY_ENGINE_VERSION,
} from '@saier/core'
import { PixiTileTextureBackend } from '@saier/pixi'
import { afterEach, describe, expect, it } from 'vitest'
import { createPainter, PainterBrush, PainterEraser } from '../src'

const painters: Painter[] = []

afterEach(() => {
  for (const painter of painters.splice(0))
    painter.destroy()
  PainterBrush.enabled = true
  PainterBrush.color = 0x000000
  PainterBrush.size = 10
  PainterBrush.presetId = 'pen'
  PainterBrush.enablePressure = true
  PainterBrush.stabilizerStrength = 1
  PainterEraser.enabled = true
  PainterEraser.size = 10
})

async function createFixture(strokeEventScope?: PainterStrokeEventScope): Promise<Painter> {
  const canvas = document.createElement('canvas')
  const painter = createPainter({
    backend: 'tiled',
    view: canvas,
    size: { width: 64, height: 64 },
    boardSize: { width: 64, height: 64 },
    pixiOptions: { backgroundAlpha: 0 },
    strokeEventScope,
  })
  await painter.init()
  painters.push(painter)
  return painter
}

describe('stroke recording runtime', () => {
  it('counts successful local strokes per document without changing the count on undo or redo', async () => {
    const painter = await createFixture()

    expect(painter.getStrokeCount()).toBe(0)
    drawDocumentStroke(painter)
    expect(painter.getStrokeCount()).toBe(1)

    drawDocumentEraserStroke(painter)
    expect(painter.getStrokeCount()).toBe(2)

    painter.history.undo()
    expect(painter.getStrokeCount()).toBe(2)
    painter.history.redo()
    expect(painter.getStrokeCount()).toBe(2)

    painter.clearCanvas()
    expect(painter.getStrokeCount()).toBe(0)
  })

  it('does not count an eraser stroke that leaves a blank canvas unchanged', async () => {
    const painter = await createFixture()

    drawDocumentEraserStroke(painter)

    expect(painter.getStrokeCount()).toBe(0)
  })

  it('offers a lightweight committed-stroke summary for counters and plugins', async () => {
    const painter = await createFixture()
    const events: PainterStrokeCommittedSummaryEvent[] = []
    const dispose = painter.onStrokeCommitted(
      event => events.push(event),
      { detail: 'summary' },
    )

    drawDocumentStroke(painter)
    dispose()
    drawDocumentStroke(painter)

    expect(events).toHaveLength(1)
    expect(events[0]).toMatchObject({
      documentScope: 'room-main',
      documentId: painter.getActiveDocumentId(),
      tool: 'brush',
      paintTarget: 'layer',
      source: 'local',
      strokeNumber: 1,
    })
    expect(events[0]?.dirtyRect.width).toBeGreaterThan(0)
    expect(events[0]).not.toHaveProperty('commit')
    expect(events[0]).not.toHaveProperty('patch')
  })

  it('keeps the persistent log opt-in while still emitting committed strokes', async () => {
    const disabled = await createFixture()
    const disabledEmitted: SaierStrokeCommit[] = []
    disabled.emitter.on('stroke:commit', commit => disabledEmitted.push(commit))
    drawDocumentStroke(disabled)
    expect(disabled.strokeRecording.getStrokes()).toHaveLength(0)
    expect(disabledEmitted).toHaveLength(1)
  })

  it('emits a scoped stroke event with the canonical patch and activity fence', async () => {
    const painter = await createFixture({
      documentScope: 'activity',
      sessionId: 'session-1',
      activityEpoch: 3,
      roundId: 'round-2',
    })
    const events: PainterStrokeCommittedEvent[] = []
    const dispose = painter.onStrokeCommitted(event => events.push(event))

    drawDocumentStroke(painter)
    dispose()
    drawDocumentStroke(painter)

    expect(events).toHaveLength(1)
    expect(events[0]).toMatchObject({
      documentScope: 'activity',
      sessionId: 'session-1',
      activityEpoch: 3,
      roundId: 'round-2',
      surfaceId: events[0]?.commit.layerId,
      patch: {
        layerId: events[0]?.commit.layerId,
      },
    })
  })

  it('rejects activity painters without a complete session fence', () => {
    const canvas = document.createElement('canvas')
    expect(() => createPainter({
      view: canvas,
      strokeEventScope: {
        documentScope: 'activity',
        sessionId: 'session-1',
      },
    })).toThrow('Activity stroke events require sessionId, activityEpoch, and roundId.')
  })

  it('is opt-in and replays a recorded brush stroke into identical pixels', async () => {
    const source = await createFixture()
    const emitted: SaierStrokeCommit[] = []
    source.emitter.on('stroke:commit', commit => emitted.push(commit))
    source.strokeRecording.setEnabled(true)
    drawDocumentStroke(source)

    const strokes = source.strokeRecording.getStrokes()
    expect(strokes).toHaveLength(1)
    expect(emitted).toHaveLength(1)
    expect(strokes[0]).toMatchObject({
      schema: 'saier.stroke.v1',
      tool: 'brush',
      compositeMode: 'normal',
      inputPipeline: 'resolved-v1',
    })
    expect(strokes[0]!.events.some(event => event.kind === 'point')).toBe(true)

    const target = await createFixture()
    target.strokeRecording.replayStroke(strokes[0]!)
    target.flushSurfaceUploads()

    expect(readActiveLayerPixels(target)).toEqual(readActiveLayerPixels(source))
  })

  it('imports an exported stroke log into the active document with a fallback target layer', async () => {
    const source = await createFixture()
    source.strokeRecording.setEnabled(true)
    drawDocumentStroke(source)
    const log = source.strokeRecording.getLog()

    const target = await createFixture()
    const layerId = target.document.activeLayerId
    if (!layerId)
      throw new Error('missing active layer')

    const imported = target.strokeRecording.importLog(log, {
      documentId: target.getActiveDocumentId(),
      layerIdFallback: layerId,
    })
    expect(imported).toBe(1)
    expect(target.strokeRecording.getStrokes()).toHaveLength(1)

    target.strokeRecording.replayLog(target.strokeRecording.getLog())
    target.flushSurfaceUploads()

    expect(readActiveLayerPixels(target)).toEqual(readActiveLayerPixels(source))
  })

  it('replays stroke-local timing without changing the resulting pixels', async () => {
    const source = await createFixture()
    source.strokeRecording.setEnabled(true)
    drawDocumentStroke(source)
    const stroke = source.strokeRecording.getStrokes()[0]
    if (!stroke)
      throw new Error('missing recorded stroke')

    const target = await createFixture()
    await target.strokeRecording.replayStrokeTimed(stroke, {
      recordHistory: false,
      speed: 1000,
    })

    expect(readActiveLayerPixels(target)).toEqual(readActiveLayerPixels(source))
    expect(target.history.canUndo()).toBe(false)
  })

  it('records versioned calligraphy strokes and preserves 0.1.6-beta.1 tail replay', async () => {
    const source = await createFixture()
    source.strokeRecording.setEnabled(true)
    source.useTool('brush')
    source.brush.setPreset('calligraphy')
    source.brush.setColor(0x000000)
    source.brush.setSize(20)
    source.brush.beginDocumentStroke({ x: 12, y: 24, pressure: 0.2, hasPressure: true, pointerType: 'pen', time: 0 }, 1)
    source.brush.moveDocumentStroke({ x: 20, y: 24, pressure: 0.2, hasPressure: true, pointerType: 'pen', time: 8 }, 1)
    source.brush.moveDocumentStroke({ x: 28, y: 24, pressure: 0.2, hasPressure: true, pointerType: 'pen', time: 16 }, 1)
    source.brush.moveDocumentStroke({ x: 36, y: 24, pressure: 0.2, hasPressure: true, pointerType: 'pen', time: 24 }, 1)
    source.brush.endDocumentStroke(1)
    source.flushSurfaceUploads()

    const modernCommit = source.strokeRecording.getStrokes()[0]
    if (!modernCommit)
      throw new Error('missing calligraphy stroke commit')

    expect(modernCommit.brushEngine).toEqual({
      id: 'calligraphy',
      version: CALLIGRAPHY_ENGINE_VERSION,
    })

    const modernTarget = await createFixture()
    modernTarget.strokeRecording.replayStroke(modernCommit, { recordHistory: false })
    modernTarget.flushSurfaceUploads()
    expect(readActiveLayerPixels(modernTarget)).toEqual(readActiveLayerPixels(source))

    const legacyCommit: SaierStrokeCommit = {
      ...modernCommit,
      brushEngine: {
        ...modernCommit.brushEngine,
        version: LEGACY_CALLIGRAPHY_ENGINE_VERSION,
      },
    }
    const legacyTarget = await createFixture()
    legacyTarget.strokeRecording.replayStroke(legacyCommit, { recordHistory: false })
    legacyTarget.flushSurfaceUploads()

    const totalAlphaSum = (painter: Painter): number => {
      const bytes = readActiveLayerPixels(painter)
      let sum = 0
      for (let i = 3; i < bytes.length; i += 4)
        sum += bytes[i]!
      return sum
    }

    expect(totalAlphaSum(modernTarget)).toBeGreaterThan(0)
    expect(totalAlphaSum(legacyTarget)).toBeGreaterThan(totalAlphaSum(modernTarget))
  })

  it('records 0.2.0 simple strokes with point curves and replays 0.1.6-beta.1 legacy minSizeRatio', async () => {
    const source = await createFixture()
    source.strokeRecording.setEnabled(true)
    source.useTool('brush')
    source.brush.setStabilizerStrength(0)
    source.brush.registerPreset({
      id: 'simple-point-curve-test',
      name: 'Simple Point Curve Test',
      engine: 'simple',
      tipId: 'round-hard',
      size: 24,
      opacity: 1,
      spacing: 0.25,
      hardness: 1,
      pressureCurve: [
        { x: 0, y: 0 },
        { x: 1, y: 1 },
      ],
    }, { select: true })
    source.brush.setColor(0x000000)
    source.brush.setSize(24)
    source.brush.beginDocumentStroke({ x: 12, y: 32, pressure: 0.25, hasPressure: true, pointerType: 'pen', time: 0 }, 1)
    source.brush.moveDocumentStroke({ x: 24, y: 32, pressure: 0.25, hasPressure: true, pointerType: 'pen', time: 8 }, 1)
    source.brush.moveDocumentStroke({ x: 36, y: 32, pressure: 0.25, hasPressure: true, pointerType: 'pen', time: 16 }, 1)
    source.brush.moveDocumentStroke({ x: 48, y: 32, pressure: 0.25, hasPressure: true, pointerType: 'pen', time: 24 }, 1)
    source.brush.endDocumentStroke(1)
    source.flushSurfaceUploads()

    const modernCommit = source.strokeRecording.getStrokes()[0]
    if (!modernCommit)
      throw new Error('missing simple stroke commit')

    expect(modernCommit.brushEngine).toEqual({
      id: 'simple',
      version: BUILTIN_BRUSH_ENGINE_VERSION,
    })

    const modernTarget = await createFixture()
    modernTarget.strokeRecording.replayStroke(modernCommit, { recordHistory: false })
    modernTarget.flushSurfaceUploads()
    expect(readActiveLayerPixels(modernTarget)).toEqual(readActiveLayerPixels(source))

    const legacyCommit: SaierStrokeCommit = {
      ...modernCommit,
      brushEngine: {
        ...modernCommit.brushEngine,
        version: LEGACY_BRUSH_ENGINE_VERSION,
      },
    }
    const legacyTarget = await createFixture()
    legacyTarget.strokeRecording.replayStroke(legacyCommit, { recordHistory: false })
    legacyTarget.flushSurfaceUploads()

    const countOpaque = (painter: Painter): number => {
      const bytes = readActiveLayerPixels(painter)
      let count = 0
      for (let i = 3; i < bytes.length; i += 4) {
        if (bytes[i]! > 0)
          count++
      }
      return count
    }

    expect(countOpaque(modernTarget)).toBeGreaterThan(0)
    // Legacy minSizeRatio=0.2 produces a larger dot at p=0.25 than v2 minSizeRatio=0.
    expect(countOpaque(legacyTarget)).toBeGreaterThan(countOpaque(modernTarget))
  })

  it('preserves 0.1.6-beta.1 circular smudge sampling when replaying recorded elliptical smudge strokes', async () => {
    const seedSplitCanvas = (painter: Painter) => {
      const layerId = painter.document.activeLayerId
      if (!layerId)
        throw new Error('missing active layer')
      const surface = backend(painter).getSurface(layerId)
      for (let y = 26; y <= 38; y++) {
        for (let x = 14; x <= 36; x++) {
          const px = y === 32
            ? new Uint8ClampedArray([255, 0, 0, 255])
            : new Uint8ClampedArray([0, 0, 255, 255])
          surface.writeRegion({ x, y, width: 1, height: 1 }, px)
        }
      }
      painter.flushSurfaceUploads()
    }

    const source = await createFixture()
    seedSplitCanvas(source)
    source.strokeRecording.setEnabled(true)
    source.useTool('brush')
    source.brush.setStabilizerStrength(0)
    source.brush.registerPreset({
      id: 'elliptical-smudge-replay-test',
      name: 'Elliptical Smudge Replay Test',
      engine: 'smudge',
      tipId: 'round-hard',
      size: 12,
      opacity: 1,
      spacing: 0.25,
      hardness: 1,
      roundness: 0.25,
      rotation: 0,
      smudge: 1,
      colorAmount: 0,
      persistence: 0.8,
      dilution: 0,
      taperIn: 0,
    }, { select: true })
    source.brush.setSize(12)
    source.brush.beginDocumentStroke({ x: 24, y: 32.5, pressure: 1, hasPressure: true, pointerType: 'pen', time: 0 }, 1)
    source.brush.moveDocumentStroke({ x: 32, y: 32.5, pressure: 1, hasPressure: true, pointerType: 'pen', time: 8 }, 1)
    source.brush.moveDocumentStroke({ x: 40, y: 32.5, pressure: 1, hasPressure: true, pointerType: 'pen', time: 16 }, 1)
    source.brush.endDocumentStroke(1)
    source.flushSurfaceUploads()

    const modernCommit = source.strokeRecording.getStrokes()[0]
    if (!modernCommit)
      throw new Error('missing smudge stroke commit')

    expect(modernCommit.brushEngine).toEqual({
      id: 'smudge',
      version: BUILTIN_BRUSH_ENGINE_VERSION,
    })

    const modernTarget = await createFixture()
    seedSplitCanvas(modernTarget)
    modernTarget.strokeRecording.replayStroke(modernCommit, { recordHistory: false })
    modernTarget.flushSurfaceUploads()
    expect(readActiveLayerPixels(modernTarget)).toEqual(readActiveLayerPixels(source))

    const legacyTarget = await createFixture()
    seedSplitCanvas(legacyTarget)
    legacyTarget.strokeRecording.replayStroke({
      ...modernCommit,
      brushEngine: {
        ...modernCommit.brushEngine,
        version: LEGACY_BRUSH_ENGINE_VERSION,
      },
    }, { recordHistory: false })
    legacyTarget.flushSurfaceUploads()

    const readBlue = (painter: Painter, x: number, y: number) => {
      const layerId = painter.document.activeLayerId!
      return backend(painter).getSurface(layerId).readRegion({ x, y, width: 1, height: 1 })[2]!
    }
    // 0.2.0 elliptical sampling tracks the red center strip at (40, 32);
    // 0.1.6-beta.1 circular sampling picks up surrounding blue rows too.
    expect(readBlue(legacyTarget, 40, 32)).toBeGreaterThan(readBlue(modernTarget, 40, 32))
  })
})

function drawDocumentStroke(painter: Painter): void {
  painter.useTool('brush')
  painter.brush.setColor(0x000000)
  painter.brush.setSize(16)
  painter.brush.beginDocumentStroke(pt(16, 16, 0), 1)
  painter.brush.moveDocumentStroke(pt(24, 18, 8), 1)
  painter.brush.moveDocumentStroke(pt(32, 16, 16), 1)
  painter.brush.endDocumentStroke(1)
  painter.flushSurfaceUploads()
}

function drawDocumentEraserStroke(painter: Painter): void {
  painter.useTool('eraser')
  PainterEraser.size = 8
  painter.eraser.beginDocumentStroke(pt(20, 16, 20), 2)
  painter.eraser.moveDocumentStroke(pt(24, 16, 28), 2)
  painter.eraser.endDocumentStroke(2)
  painter.flushSurfaceUploads()
}

function pt(x: number, y: number, time: number): BrushInputPoint {
  return { x, y, pressure: 1, hasPressure: true, pointerType: 'pen', time }
}

function backend(painter: Painter): PixiTileTextureBackend {
  if (!(painter.surface instanceof PixiTileTextureBackend))
    throw new TypeError('expected tiled backend')
  return painter.surface
}

function readActiveLayerPixels(painter: Painter): Uint8ClampedArray {
  const layerId = painter.document.activeLayerId
  if (!layerId)
    throw new Error('missing active layer')
  return backend(painter).getSurface(layerId).readRegion({
    x: 0,
    y: 0,
    width: painter.surface.width,
    height: painter.surface.height,
  })
}
