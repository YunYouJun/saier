import type { Painter } from '../src'
import { afterEach, describe, expect, it } from 'vitest'
import { createPainter, PainterBrush } from '../src'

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
})

async function createFixture(prediction?: boolean): Promise<{
  painter: Painter
  canvas: HTMLCanvasElement
}> {
  const canvas = document.createElement('canvas')
  canvas.width = 256
  canvas.height = 256
  Object.defineProperty(canvas, 'getBoundingClientRect', {
    value: () => ({ left: 0, top: 0, width: 256, height: 256, right: 256, bottom: 256 }),
  })
  document.body.appendChild(canvas)

  const painter = createPainter({
    backend: 'tiled',
    view: canvas,
    size: { width: 256, height: 256 },
    boardSize: { width: 256, height: 256 },
    pixiOptions: { backgroundAlpha: 0 },
    input: {
      pointerSource: 'dom',
      ...(prediction !== undefined ? { prediction } : {}),
    },
  })
  await painter.init()
  painter.useTool('brush')
  painter.brush.setPreset('pen')
  painter.brush.setColor('#ff0000')
  painter.brush.setSize(12)
  painter.brush.setStabilizerStrength(0)
  painters.push(painter)
  return { painter, canvas }
}

function makePointerEvent(
  type: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel',
  x: number,
  y: number,
  timeStamp: number,
  predicted: Array<{ x: number, y: number, timeStamp: number }> = [],
): PointerEvent {
  const event = new PointerEvent(type, {
    pointerId: 7,
    pointerType: 'pen',
    clientX: x,
    clientY: y,
    pressure: 0.8,
    button: 0,
    buttons: type === 'pointerup' || type === 'pointercancel' ? 0 : 1,
    bubbles: true,
    cancelable: true,
  })
  Object.defineProperty(event, 'timeStamp', { value: timeStamp })
  if (predicted.length > 0) {
    Object.defineProperty(event, 'getPredictedEvents', {
      value: () => predicted.map((p) => {
        const sub = new PointerEvent('pointermove', {
          pointerId: 7,
          pointerType: 'pen',
          clientX: p.x,
          clientY: p.y,
          pressure: 0.8,
        })
        Object.defineProperty(sub, 'timeStamp', { value: p.timeStamp })
        return sub
      }),
    })
  }
  return event
}

describe('prediction overlay isolation', () => {
  it('mounts predictionOverlay outside layersContainer and renders/clears strictly transiently', async () => {
    const { painter, canvas } = await createFixture()
    const overlay = painter.brush.predictionOverlay
    expect(overlay.parent).toBe(painter.canvas.container)
    expect(overlay.parent).not.toBe(painter.canvas.layersContainer)

    const recordedEvents: Array<{ commit: { events: Array<{ kind: string, x?: number }> } }> = []
    painter.emitter.on('stroke:committed', event => recordedEvents.push(event))

    canvas.dispatchEvent(makePointerEvent('pointerdown', 60, 128, 0))
    canvas.dispatchEvent(makePointerEvent('pointermove', 80, 128, 8))

    // Local damped fallback should draw a non-empty prediction tail right ahead of (80, 128).
    const fallbackBounds = overlay.getBounds()
    expect(fallbackBounds.width).toBeGreaterThan(0)

    // Authoritative surface tiles must NOT receive predicted pixels far ahead of 80 (e.g. x=92).
    const layerId = painter.document.activeLayerId!
    const aheadPixel = painter.surface.readRegion!(layerId, { x: 92, y: 128, width: 1, height: 1 })
    expect(aheadPixel[3]).toBe(0)

    // Browser-supplied getPredictedEvents takes precedence (mutually exclusive).
    canvas.dispatchEvent(makePointerEvent('pointermove', 100, 128, 16, [
      { x: 112, y: 128, timeStamp: 22 },
    ]))
    expect(overlay.getBounds().width).toBeGreaterThan(0)
    const farAhead = painter.surface.readRegion!(layerId, { x: 112, y: 128, width: 1, height: 1 })
    expect(farAhead[3]).toBe(0)

    // Ending stroke clears overlay and records ONLY real points.
    canvas.dispatchEvent(makePointerEvent('pointerup', 100, 128, 24))
    expect(overlay.getBounds().width).toBe(0)
    expect(recordedEvents).toHaveLength(1)
    const maxRecordedX = Math.max(...recordedEvents[0]!.commit.events.filter(e => e.kind === 'point').map(e => e.x ?? 0))
    expect(maxRecordedX).toBeLessThanOrEqual(100.01)
  })

  it('disables prediction when input.prediction is false or stabilizer uses pull-string mode', async () => {
    const { painter, canvas } = await createFixture(false)
    const overlay = painter.brush.predictionOverlay
    canvas.dispatchEvent(makePointerEvent('pointerdown', 60, 128, 0))
    canvas.dispatchEvent(makePointerEvent('pointermove', 90, 128, 8))
    expect(overlay.getBounds().width).toBe(0)
    canvas.dispatchEvent(makePointerEvent('pointerup', 90, 128, 16))

    const pullStringFixture = await createFixture(true)
    pullStringFixture.painter.brush.setStabilizerStrength(4)
    pullStringFixture.canvas.dispatchEvent(makePointerEvent('pointerdown', 60, 128, 0))
    pullStringFixture.canvas.dispatchEvent(makePointerEvent('pointermove', 90, 128, 8))
    expect(pullStringFixture.painter.brush.predictionOverlay.getBounds().width).toBe(0)
    pullStringFixture.canvas.dispatchEvent(makePointerEvent('pointerup', 90, 128, 16))
  })
})
