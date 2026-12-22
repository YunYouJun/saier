import type { BrushDab, DirtyRect } from '@saier/core'
import { Application, Container, Rectangle } from 'pixi.js'
import { afterEach, describe, expect, it } from 'vitest'

import { PixiTileTextureBackend } from '../src'

interface Fixture {
  app: Application
  backend: PixiTileTextureBackend
  stage: Container
}

const fixtures: Fixture[] = []

afterEach(() => {
  for (const { app, backend } of fixtures.splice(0)) {
    backend.destroy()
    app.destroy(true)
  }
})

async function createFixture(): Promise<Fixture> {
  const app = new Application()
  await app.init({
    width: 64,
    height: 64,
    backgroundAlpha: 0,
    preference: 'webgl',
    useBackBuffer: true,
  })

  const stage = new Container()
  app.stage.addChild(stage)
  const backend = new PixiTileTextureBackend({
    renderer: app.renderer,
    stage,
    width: 64,
    height: 64,
    tileSize: 16,
    autoFlush: false,
  })
  const fixture = { app, backend, stage }
  fixtures.push(fixture)
  return fixture
}

function dab(
  x: number,
  y: number,
  radius = 4,
  color: BrushDab['color'] = { r: 1, g: 0, b: 0, a: 1 },
): BrushDab {
  return {
    x,
    y,
    radius,
    opacity: 1,
    color,
  }
}

function readPixels(app: Application, target: Container, rect: DirtyRect): Uint8Array {
  const { pixels } = app.renderer.extract.pixels({
    target,
    frame: new Rectangle(rect.x, rect.y, rect.width, rect.height),
  })

  return new Uint8Array(pixels)
}

function pixelAt(pixels: Uint8Array, width: number, x: number, y: number): Uint8Array {
  const offset = (y * width + x) * 4
  return pixels.slice(offset, offset + 4)
}

function alphaAt(app: Application, target: Container, x: number, y: number): number {
  return readPixels(app, target, { x, y, width: 1, height: 1 })[3]
}

describe('pixiTileTextureBackend', () => {
  it('creates sparse tile sprites after flushing dirty pixels', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('ink')
    const layer = backend.getDisplayHandle('ink') as Container
    expect(stage.children).toEqual([layer])
    expect(layer.children).toHaveLength(0)

    backend.beginStroke('ink')
    backend.paintDab('ink', dab(8, 8), 'normal')
    backend.endStroke('ink')

    expect(layer.children).toHaveLength(0)
    backend.flushUploads()

    expect(layer.children).toHaveLength(1)
    expect(alphaAt(app, layer, 8, 8)).toBeGreaterThan(0)
  })

  it('uploads each dirty tile once per flush, not once per dab', async () => {
    const { backend } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    for (let i = 0; i < 100; i++)
      backend.paintDab('ink', dab(8 + (i % 2), 8, 2), 'normal')
    backend.endStroke('ink')

    backend.flushUploads()
    expect(backend.__uploadsThisFrame).toBe(1)

    backend.flushUploads()
    expect(backend.__uploadsThisFrame).toBe(0)
  })

  it('samples straight RGBA from CPU tile pixels before GPU upload', async () => {
    const { backend } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(16, 16, 6, { r: 1, g: 0, b: 0, a: 1 }), 'normal')
    backend.paintDab('ink', dab(24, 16, 6, { r: 0, g: 0, b: 1, a: 1 }), 'normal')
    backend.endStroke('ink')

    const color = backend.sampleRegion('ink', { x: 12, y: 10, width: 16, height: 12 })

    expect(color.r).toBeGreaterThan(0.2)
    expect(color.b).toBeGreaterThan(0.2)
    expect(color.a).toBeGreaterThan(0.2)
  })

  it('reports tile memory from allocated buffers and uploaded textures', async () => {
    const { backend } = await createFixture()
    const bytesPerTile = 16 * 16 * 4

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(8, 8), 'normal')
    backend.endStroke('ink')

    let snapshot = backend.getMemorySnapshot()
    expect(snapshot.totalEstimatedBytes).toBe(bytesPerTile)
    expect(snapshot.metadata).toMatchObject({
      allocatedTileCount: 1,
      displayTileCount: 0,
    })

    backend.flushUploads()
    snapshot = backend.getMemorySnapshot()
    expect(snapshot.totalEstimatedBytes).toBe(bytesPerTile * 2)
    expect(snapshot.entries).toEqual([
      expect.objectContaining({ id: 'surface:tiled-cpu-buffers', bytes: bytesPerTile, count: 1 }),
      expect.objectContaining({ id: 'surface:tiled-gpu-textures', bytes: bytesPerTile, count: 1 }),
    ])
  })

  it('erases transparent pixels and round-trips tile patches', async () => {
    const { app, backend } = await createFixture()

    backend.createLayer('ink')
    const layer = backend.getDisplayHandle('ink') as Container

    backend.beginStroke('ink')
    backend.paintDab('ink', dab(8, 8, 6), 'normal')
    const paintPatch = backend.endStroke('ink')
    backend.flushUploads()
    expect(alphaAt(app, layer, 8, 8)).toBe(255)

    backend.beginStroke('ink')
    backend.paintDab('ink', dab(8, 8, 3), 'erase')
    const erasePatch = backend.endStroke('ink')
    backend.flushUploads()
    expect(alphaAt(app, layer, 8, 8)).toBe(0)

    backend.applyPatch(erasePatch, 'undo')
    backend.flushUploads()
    expect(alphaAt(app, layer, 8, 8)).toBe(255)

    backend.applyPatch(erasePatch, 'redo')
    backend.flushUploads()
    expect(alphaAt(app, layer, 8, 8)).toBe(0)

    backend.applyPatch(paintPatch, 'undo')
    backend.flushUploads()
    expect(alphaAt(app, layer, 8, 8)).toBe(0)
  })

  it('keeps tile sprites proportional to touched tiles across 5000 dabs', async () => {
    const { backend } = await createFixture()

    backend.createLayer('ink')
    const layer = backend.getDisplayHandle('ink') as Container
    backend.beginStroke('ink')
    for (let i = 0; i < 5000; i++)
      backend.paintDab('ink', dab(8 + (i % 4), 8 + (Math.floor(i / 4) % 4), 1), 'normal')
    backend.endStroke('ink')
    backend.flushUploads()

    expect(layer.children).toHaveLength(1)
    expect(backend.__uploadsThisFrame).toBe(1)
  })

  it('syncs layer visibility, opacity, blend mode and order to display containers', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('red')
    backend.beginStroke('red')
    backend.paintDab('red', dab(32, 32, 8, { r: 1, g: 0, b: 0, a: 1 }), 'normal')
    backend.endStroke('red')

    backend.createLayer('blue')
    backend.beginStroke('blue')
    backend.paintDab('blue', dab(32, 32, 8, { r: 0, g: 0, b: 1, a: 1 }), 'normal')
    backend.endStroke('blue')
    backend.flushUploads()

    const blueTop = pixelAt(readPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(blueTop[2]).toBeGreaterThan(blueTop[0])

    backend.reorderLayers(['blue', 'red'])
    const redTop = pixelAt(readPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(redTop[0]).toBeGreaterThan(redTop[2])

    backend.setLayerState('red', { visible: false })
    const redHidden = pixelAt(readPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(redHidden[2]).toBeGreaterThan(redHidden[0])

    backend.setLayerState('red', { visible: true, opacity: 0.5 })
    const redHalf = pixelAt(readPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(redHalf[0]).toBeGreaterThan(80)
    expect(redHalf[2]).toBeGreaterThan(80)

    backend.setLayerState('red', { opacity: 1, blendMode: 'multiply' })
    const multiplied = pixelAt(readPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(multiplied[0]).toBeLessThan(40)
    expect(multiplied[2]).toBeLessThan(40)
  })

  it('renders max-alpha marker strokes live mid-stroke before endStroke without double-darkening', async () => {
    const { app, backend } = await createFixture()

    backend.createLayer('ink')
    const layer = backend.getDisplayHandle('ink') as Container

    // Seed an opaque red base inside tile (1, 1) [16..32, 16..32] and nearby neighbor tiles.
    backend.beginStroke('ink')
    backend.paintDab('ink', {
      x: 20,
      y: 20,
      radius: 12,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 1, g: 0, b: 0, a: 1 },
    }, 'normal')
    backend.endStroke('ink')
    backend.flushUploads()

    const baselineChildren = layer.children.length

    // Begin a max-alpha Marker stroke and flush uploads mid-stroke before endStroke.
    backend.beginStroke('ink')
    backend.paintDab('ink', {
      x: 18.5,
      y: 20.5,
      radius: 5,
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 0, g: 0, b: 1, a: 1 },
    }, 'normal')
    backend.paintDab('ink', {
      x: 44.5,
      y: 20.5,
      radius: 5,
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 0, g: 1, b: 0, a: 1 },
    }, 'normal')

    backend.flushUploads()

    // Live stage shows mid-stroke Marker pixels both over opaque base (21, 20) and over transparent canvas (44, 20).
    const firstOverRed = pixelAt(readPixels(app, layer, { x: 16, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(firstOverRed[2]).toBeGreaterThan(95)
    expect(firstOverRed[2]).toBeLessThan(110)
    expect(firstOverRed[0]).toBeGreaterThan(145)
    expect(firstOverRed[0]).toBeLessThan(162)

    const liveOnEmpty = pixelAt(readPixels(app, layer, { x: 44, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(liveOnEmpty[3]).toBeGreaterThan(95)
    expect(liveOnEmpty[3]).toBeLessThan(110)
    expect(liveOnEmpty[1]).toBeGreaterThan(95)
    expect(liveOnEmpty[1]).toBeLessThan(110)

    // Paint an overlapping second max-alpha dab inside tile (1, 1) and flush mid-stroke again.
    backend.paintDab('ink', {
      x: 23.5,
      y: 20.5,
      radius: 5,
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 0, g: 0, b: 1, a: 1 },
    }, 'normal')
    backend.flushUploads()

    // No duplicate tile sprites created in the layer container for overlapping tile (1, 1).
    expect(layer.children.length).toBeGreaterThan(baselineChildren)
    const singleMid = pixelAt(readPixels(app, layer, { x: 16, y: 20, width: 1, height: 1 }), 1, 0, 0)
    const overlapMid = pixelAt(readPixels(app, layer, { x: 21, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(Math.abs(overlapMid[2]! - singleMid[2]!)).toBeLessThanOrEqual(2)
    expect(Math.abs(overlapMid[0]! - singleMid[0]!)).toBeLessThanOrEqual(2)

    // readRegion matches the mid-stroke preview before endStroke.
    const midReadRegion = backend.readRegion('ink', { x: 14, y: 14, width: 34, height: 14 })
    expect(pixelAt(midReadRegion, 34, 21 - 14, 20 - 14)).toEqual(overlapMid)

    // End the stroke and flush: committed pixels equal mid-stroke preview bit-for-bit and release preview buffers.
    const spriteCountDuringStroke = layer.children.length
    backend.endStroke('ink')
    backend.flushUploads()

    expect(layer.children.length).toBe(spriteCountDuringStroke)
    expect(backend.readRegion('ink', { x: 14, y: 14, width: 34, height: 14 })).toEqual(midReadRegion)
    const afterCommitOverlap = pixelAt(readPixels(app, layer, { x: 21, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(afterCommitOverlap).toEqual(overlapMid)
    const mem = backend.getMemorySnapshot()
    expect(mem.metadata?.allocatedTileCount).toBe(backend.getSurface('ink').allocatedTileCount)
  })

  it('renders max-alpha marker preview on display-masked layers mid-stroke', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('base')
    backend.beginStroke('base')
    backend.paintDab('base', {
      x: 20,
      y: 20,
      radius: 6,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 1, g: 1, b: 1, a: 1 },
    }, 'normal')
    backend.endStroke('base')

    backend.createLayer('clip')
    backend.beginStroke('clip')
    backend.paintDab('clip', {
      x: 20,
      y: 20,
      radius: 12,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 1, g: 0, b: 0, a: 1 },
    }, 'normal')
    backend.endStroke('clip')

    backend.setLayerDisplayMask('clip', 'base', 'alpha')
    backend.flushUploads()

    backend.beginStroke('clip')
    backend.paintDab('clip', {
      x: 22,
      y: 20,
      radius: 10,
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 0, g: 0, b: 1, a: 1 },
    }, 'normal')
    backend.flushUploads()

    // Masked-out region remains hidden while masked-in region updates mid-stroke.
    const maskedOut = pixelAt(readPixels(app, stage, { x: 29, y: 20, width: 1, height: 1 }), 1, 0, 0)
    const maskedIn = pixelAt(readPixels(app, stage, { x: 22, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(maskedOut[3]).toBe(0)
    expect(maskedIn[2]).toBeGreaterThan(95)
    expect(maskedIn[2]).toBeLessThan(110)

    backend.endStroke('clip')
    backend.flushUploads()
    expect(pixelAt(readPixels(app, stage, { x: 22, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(maskedIn)
  })

  it('invalidates display-masked and mask previews when restarting a tiled stroke without endStroke', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('base')
    backend.beginStroke('base')
    backend.paintDab('base', {
      x: 20,
      y: 20,
      radius: 10,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 1, g: 1, b: 1, a: 1 },
    }, 'normal')
    backend.endStroke('base')

    backend.createLayer('clip')
    backend.beginStroke('clip')
    backend.paintDab('clip', {
      x: 20,
      y: 20,
      radius: 10,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 1, g: 0, b: 0, a: 1 },
    }, 'normal')
    backend.endStroke('clip')

    backend.setLayerDisplayMask('clip', 'base', 'alpha')
    backend.flushUploads()

    const baseline = pixelAt(readPixels(app, stage, { x: 20, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(baseline).toEqual(new Uint8Array([255, 0, 0, 255]))

    // 1. Restarting stroke on masked layer ('clip') discards its blue max-alpha preview.
    backend.beginStroke('clip')
    backend.paintDab('clip', {
      x: 20,
      y: 20,
      radius: 8,
      opacity: 0.5,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 0, g: 0, b: 1, a: 1 },
    }, 'normal')
    backend.flushUploads()
    expect(pixelAt(readPixels(app, stage, { x: 20, y: 20, width: 1, height: 1 }), 1, 0, 0)[2]).toBeGreaterThan(100)

    backend.beginStroke('clip')
    backend.flushUploads()
    expect(pixelAt(readPixels(app, stage, { x: 20, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(baseline)
    backend.endStroke('clip')

    // 2. Restarting stroke on mask layer ('base') clears its overlay preview on the clipped stage too.
    backend.beginStroke('base')
    backend.paintDab('base', {
      x: 42,
      y: 20,
      radius: 8,
      opacity: 1,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 1, g: 1, b: 1, a: 1 },
    }, 'normal')
    backend.flushUploads()

    backend.beginStroke('base')
    backend.flushUploads()
    expect(pixelAt(readPixels(app, stage, { x: 42, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
  })

  it('discards active stroke overlay on the previous layer when beginStroke switches layers', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('a')
    backend.createLayer('b')

    backend.beginStroke('a')
    backend.paintDab('a', {
      x: 16,
      y: 16,
      radius: 6,
      opacity: 0.6,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 1, g: 0, b: 0, a: 1 },
    }, 'normal')
    backend.flushUploads()
    expect(alphaAt(app, stage, 16, 16)).toBeGreaterThan(100)

    // Switch straight to layer 'b' without calling endStroke('a'): layer 'a' overlay must be discarded.
    backend.beginStroke('b')
    expect(backend.readRegion('a', { x: 16, y: 16, width: 1, height: 1 })[3]).toBe(0)

    backend.flushUploads()
    expect(alphaAt(app, stage, 16, 16)).toBe(0)
    backend.endStroke('b')

    // Also verify masked layer 'masked' discards its preview when beginStroke switches to 'b'.
    backend.createHiddenLayer('mask')
    backend.beginStroke('mask')
    backend.paintDab('mask', {
      x: 40,
      y: 40,
      radius: 8,
      opacity: 1,
      hardness: 0,
      binaryMode: true,
      color: { r: 1, g: 1, b: 1, a: 1 },
    }, 'normal')
    backend.endStroke('mask')

    backend.createLayer('masked')
    backend.setLayerDisplayMask('masked', 'mask', 'alpha')
    backend.flushUploads()

    backend.beginStroke('masked')
    backend.paintDab('masked', {
      x: 40,
      y: 40,
      radius: 6,
      opacity: 0.5,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 0, g: 0, b: 1, a: 1 },
    }, 'normal')
    backend.flushUploads()
    const maskedMid = pixelAt(readPixels(app, stage, { x: 40, y: 40, width: 1, height: 1 }), 1, 0, 0)
    expect(maskedMid[2]).toBeGreaterThan(100)
    expect(maskedMid[0]).toBe(0)

    backend.beginStroke('b')
    expect(backend.readRegion('masked', { x: 40, y: 40, width: 1, height: 1 })[3]).toBe(0)
    backend.flushUploads()
    expect(alphaAt(app, stage, 40, 40)).toBe(0)
    backend.endStroke('b')
  })

  it('reuses tile textures when switching between max-alpha preview and committed buffers', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', {
      x: 8,
      y: 8,
      radius: 4,
      opacity: 0.6,
      hardness: 0,
      blendMode: 'max-alpha',
      color: { r: 1, g: 0, b: 0, a: 1 },
    }, 'normal')
    backend.flushUploads()
    const createdAfterPreview = backend.__textureCreations
    expect(createdAfterPreview).toBe(1)
    expect(pixelAt(readPixels(app, stage, { x: 8, y: 8, width: 1, height: 1 }), 1, 0, 0)[0]).toBeGreaterThan(100)

    // Committing switches resource from preview scratch buffer to committed tile buffer.
    backend.endStroke('ink')
    backend.flushUploads()
    expect(backend.__textureCreations).toBe(1)
    expect(pixelAt(readPixels(app, stage, { x: 8, y: 8, width: 1, height: 1 }), 1, 0, 0)[0]).toBeGreaterThan(100)

    // Painting a different color directly onto the committed tile must reflect in WebGL pixels.
    backend.beginStroke('ink')
    backend.paintDab('ink', {
      x: 8,
      y: 8,
      radius: 4,
      opacity: 1,
      hardness: 0,
      color: { r: 0, g: 0, b: 1, a: 1 },
    }, 'normal')
    backend.endStroke('ink')
    backend.flushUploads()
    expect(backend.__textureCreations).toBe(1)
    const updated = pixelAt(readPixels(app, stage, { x: 8, y: 8, width: 1, height: 1 }), 1, 0, 0)
    expect(updated[2]).toBeGreaterThan(200)
    expect(updated[0]).toBeLessThan(20)
  })

  it('reuses textures across masked-layer updates and cancels pending RAF on manual flush', async () => {
    const app = new Application()
    await app.init({
      width: 64,
      height: 64,
      backgroundAlpha: 0,
      preference: 'webgl',
      useBackBuffer: true,
    })
    const stage = new Container()
    app.stage.addChild(stage)
    const backend = new PixiTileTextureBackend({
      renderer: app.renderer,
      stage,
      width: 64,
      height: 64,
      tileSize: 16,
      autoFlush: true,
    })
    fixtures.push({ app, backend, stage })

    backend.createHiddenLayer('mask')
    backend.fillLayerOpaque('mask')
    backend.createLayer('masked')
    backend.setLayerDisplayMask('masked', 'mask', 'luminance')
    backend.flushUploads()

    backend.beginStroke('masked')
    backend.paintDab('masked', dab(8, 8, 4, { r: 1, g: 0, b: 0, a: 1 }), 'normal')
    backend.endStroke('masked')
    // Manual flush should immediately drain and cancel the scheduled RAF.
    backend.flushUploads()
    const createdAfterFirst = backend.__textureCreations
    expect(createdAfterFirst).toBe(1)
    const uploadsBeforeRaf = backend.uploadCount

    await new Promise<void>(resolve => requestAnimationFrame(() => resolve()))
    expect(backend.uploadCount).toBe(uploadsBeforeRaf)

    backend.beginStroke('masked')
    backend.paintDab('masked', dab(8, 8, 4, { r: 0, g: 1, b: 0, a: 1 }), 'normal')
    backend.endStroke('masked')
    backend.flushUploads()
    expect(backend.__textureCreations).toBe(createdAfterFirst)
    const green = pixelAt(readPixels(app, stage, { x: 8, y: 8, width: 1, height: 1 }), 1, 0, 0)
    expect(green[1]).toBeGreaterThan(200)
    expect(green[0]).toBeLessThan(20)
  })
})
