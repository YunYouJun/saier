import type { BrushDab, DirtyRect } from '@saier/core'
import { Application, Container, Rectangle, Sprite } from 'pixi.js'
import { afterEach, describe, expect, it } from 'vitest'

import { RenderTextureBackend } from '../src'

interface Fixture {
  app: Application
  stage: Container
  backend: RenderTextureBackend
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

  const backend = new RenderTextureBackend({
    renderer: app.renderer,
    stage,
    width: 64,
    height: 64,
  })

  const fixture = { app, stage, backend }
  fixtures.push(fixture)
  return fixture
}

function dab(
  x: number,
  y: number,
  radius = 3,
  color: BrushDab['color'] = { r: 1, g: 0, b: 0, a: 1 },
  overrides: Partial<BrushDab> = {},
): BrushDab {
  return {
    x,
    y,
    radius,
    opacity: 1,
    color,
    ...overrides,
  }
}

function readPixels(app: Application, sprite: Sprite, rect: DirtyRect): Uint8Array {
  const { pixels } = app.renderer.extract.pixels({
    target: sprite,
    frame: new Rectangle(rect.x, rect.y, rect.width, rect.height),
  })

  return new Uint8Array(pixels)
}

function readTargetPixels(app: Application, target: Container | Sprite, rect: DirtyRect): Uint8Array {
  const { pixels } = app.renderer.extract.pixels({
    target,
    frame: new Rectangle(rect.x, rect.y, rect.width, rect.height),
  })

  return new Uint8Array(pixels)
}

function countNonTransparent(pixels: Uint8Array): number {
  let count = 0
  for (let i = 3; i < pixels.length; i += 4) {
    if (pixels[i] > 0)
      count++
  }
  return count
}

function pixelAt(pixels: Uint8Array, width: number, x: number, y: number): Uint8Array {
  const offset = (y * width + x) * 4
  return pixels.slice(offset, offset + 4)
}

describe('renderTextureBackend', () => {
  it('creates a display sprite for each layer', async () => {
    const { backend, stage } = await createFixture()

    stage.position.set(4, 6)
    stage.scale.set(2)
    backend.createLayer('ink')

    const handle = backend.getDisplayHandle('ink')
    expect(handle).toBeInstanceOf(Sprite)
    expect(stage.children).toContain(handle)
    expect((handle as Sprite).getGlobalPosition()).toMatchObject({ x: 4, y: 6 })
    expect((handle as Sprite).toGlobal({ x: 1, y: 0 }).x).toBe(6)
  })

  it('keeps scene graph size stable across 5000 dabs', async () => {
    const { backend, stage } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    const childCountAfterBegin = stage.children.length

    for (let i = 0; i < 5000; i++) {
      backend.paintDab(
        'ink',
        dab(8 + (i % 48), 8 + (Math.floor(i / 48) % 48), 1),
        'normal',
      )
    }

    expect(stage.children.length).toBe(childCountAfterBegin)

    const patch = backend.endStroke('ink')
    expect(stage.children.length).toBe(1)
    expect(patch.rect.width).toBeGreaterThan(0)
    expect(patch.rect.height).toBeGreaterThan(0)
  })

  it('reports RenderTexture memory by layer count, not dab count', async () => {
    const { backend } = await createFixture()
    const textureBytes = 64 * 64 * 4

    backend.createLayer('ink')
    const initial = backend.getMemorySnapshot()
    expect(initial.totalEstimatedBytes).toBe(textureBytes * 2)

    backend.beginStroke('ink')
    for (let i = 0; i < 5000; i++)
      backend.paintDab('ink', dab(8 + (i % 48), 8, 1), 'normal')
    backend.endStroke('ink')

    expect(backend.getMemorySnapshot().totalEstimatedBytes).toBe(initial.totalEstimatedBytes)

    backend.createLayer('color')
    expect(backend.getMemorySnapshot().totalEstimatedBytes).toBe(textureBytes * 3)
  })

  it('keeps scene graph size stable across 5000 erase dabs', async () => {
    const { backend, stage } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 20), 'normal')
    backend.endStroke('ink')

    backend.beginStroke('ink')
    const childCountAfterBegin = stage.children.length

    for (let i = 0; i < 5000; i++) {
      backend.paintDab(
        'ink',
        dab(8 + (i % 48), 8 + (Math.floor(i / 48) % 48), 1),
        'erase',
      )
    }

    expect(stage.children.length).toBe(childCountAfterBegin)

    const patch = backend.endStroke('ink')
    expect(stage.children.length).toBe(1)
    expect(patch.rect.width).toBeGreaterThan(0)
    expect(patch.rect.height).toBeGreaterThan(0)
  })

  it('commits dirty pixels and round-trips undo/redo patches', async () => {
    const { app, backend } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(20, 22, 5), 'normal')
    backend.paintDab('ink', dab(28, 26, 4), 'normal')

    const patch = backend.endStroke('ink')
    const sprite = backend.getDisplayHandle('ink') as Sprite
    const afterCommit = readPixels(app, sprite, patch.rect)

    expect(countNonTransparent(patch.before as Uint8Array)).toBe(0)
    expect(countNonTransparent(afterCommit)).toBeGreaterThan(0)
    expect(afterCommit).toEqual(patch.after)

    backend.applyPatch(patch, 'undo')
    expect(readPixels(app, sprite, patch.rect)).toEqual(patch.before)

    backend.applyPatch(patch, 'redo')
    expect(readPixels(app, sprite, patch.rect)).toEqual(patch.after)
  })

  it('erases to transparent pixels and round-trips undo/redo patches', async () => {
    const { app, backend } = await createFixture()

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 10), 'normal')
    backend.endStroke('ink')

    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 5), 'erase')
    const patch = backend.endStroke('ink')

    const sprite = backend.getDisplayHandle('ink') as Sprite
    const erasedCenter = readPixels(app, sprite, { x: 32, y: 32, width: 1, height: 1 })

    expect(countNonTransparent(patch.before as Uint8Array)).toBeGreaterThan(0)
    expect(erasedCenter[3]).toBe(0)

    backend.applyPatch(patch, 'undo')
    expect(readPixels(app, sprite, patch.rect)).toEqual(patch.before)

    backend.applyPatch(patch, 'redo')
    expect(readPixels(app, sprite, patch.rect)).toEqual(patch.after)
    expect(readPixels(app, sprite, { x: 32, y: 32, width: 1, height: 1 })[3]).toBe(0)
  })

  it('reveals lower layer color instead of painting white', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('paper')
    backend.beginStroke('paper')
    backend.paintDab('paper', dab(32, 32, 14, { r: 0, g: 0, b: 1, a: 1 }), 'normal')
    backend.endStroke('paper')

    backend.createLayer('ink')
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 14), 'normal')
    backend.endStroke('ink')

    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 6), 'erase')
    backend.endStroke('ink')

    const pixels = readTargetPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 })
    const [r, g, b, a] = pixelAt(pixels, 1, 0, 0)

    expect(r).toBeLessThan(20)
    expect(g).toBeLessThan(20)
    expect(b).toBeGreaterThan(200)
    expect(a).toBe(255)
  })

  it('syncs layer visibility, opacity, blend mode and order to display sprites', async () => {
    const { app, backend, stage } = await createFixture()

    backend.createLayer('red')
    backend.beginStroke('red')
    backend.paintDab('red', dab(32, 32, 14, { r: 1, g: 0, b: 0, a: 1 }), 'normal')
    backend.endStroke('red')

    backend.createLayer('blue')
    backend.beginStroke('blue')
    backend.paintDab('blue', dab(32, 32, 14, { r: 0, g: 0, b: 1, a: 1 }), 'normal')
    backend.endStroke('blue')

    const blueTop = pixelAt(readTargetPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(blueTop[2]).toBeGreaterThan(blueTop[0])

    backend.reorderLayers(['blue', 'red'])
    const redTop = pixelAt(readTargetPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(redTop[0]).toBeGreaterThan(redTop[2])

    backend.setLayerState('red', { visible: false })
    const redHidden = pixelAt(readTargetPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(redHidden[2]).toBeGreaterThan(redHidden[0])

    backend.setLayerState('red', { visible: true, opacity: 0.5 })
    const redHalf = pixelAt(readTargetPixels(app, stage, { x: 32, y: 32, width: 1, height: 1 }), 1, 0, 0)
    expect(redHalf[0]).toBeGreaterThan(80)
    expect(redHalf[2]).toBeGreaterThan(80)

    backend.setLayerState('red', { opacity: 1, blendMode: 'multiply' })
    expect((backend.getDisplayHandle('red') as Sprite).blendMode).toBe('multiply')
  })

  it('renders dab tips with distinct hard and soft edges', async () => {
    const hardFixture = await createFixture()

    hardFixture.backend.createLayer('hard')
    hardFixture.backend.beginStroke('hard')
    hardFixture.backend.paintDab('hard', dab(32, 32, 12, { r: 1, g: 0, b: 0, a: 1 }, {
      hardness: 0,
      tipId: 'round-hard',
    }), 'normal')
    hardFixture.backend.endStroke('hard')

    const softFixture = await createFixture()
    softFixture.backend.createLayer('soft')
    softFixture.backend.beginStroke('soft')
    softFixture.backend.paintDab('soft', dab(32, 32, 12, { r: 1, g: 0, b: 0, a: 1 }, {
      hardness: 0.75,
      tipId: 'round-soft',
    }), 'normal')
    softFixture.backend.endStroke('soft')

    const hard = readPixels(hardFixture.app, hardFixture.backend.getDisplayHandle('hard') as Sprite, { x: 41, y: 32, width: 1, height: 1 })
    const soft = readPixels(softFixture.app, softFixture.backend.getDisplayHandle('soft') as Sprite, { x: 41, y: 32, width: 1, height: 1 })

    expect(hard[3]).toBeGreaterThan(soft[3])
    expect(soft[3]).toBeGreaterThan(0)
  })

  it('uses max-alpha accumulation for marker dabs within one stroke', async () => {
    const { app, backend } = await createFixture()
    const marker = dab(32, 32, 12, { r: 0, g: 0, b: 0, a: 1 }, {
      opacity: 0.25,
      hardness: 0.16,
      tipId: 'marker-chisel',
      blendMode: 'max-alpha',
    })

    backend.createLayer('ink')
    backend.beginStroke('ink')
    for (let i = 0; i < 20; i++)
      backend.paintDab('ink', marker, 'normal')
    backend.endStroke('ink')

    const sprite = backend.getDisplayHandle('ink') as Sprite
    const single = readPixels(app, sprite, { x: 32, y: 32, width: 1, height: 1 })[3]
    expect(single).toBeLessThanOrEqual(80)

    backend.beginStroke('ink')
    for (let i = 0; i < 20; i++)
      backend.paintDab('ink', marker, 'normal')
    backend.endStroke('ink')

    expect(readPixels(app, sprite, { x: 32, y: 32, width: 1, height: 1 })[3])
      .toBeGreaterThan(single)
  })

  it('keeps 1 px binary erase strictly inside recorded undo bounds and restores cleanly', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('ink')
    backend.autoFlushPreview = false

    // Paint a solid binary block covering x=[8..16), y=[8..16)
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(12, 12, 4, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('ink')

    const sprite = backend.getDisplayHandle('ink') as Sprite
    expect(pixelAt(readPixels(app, sprite, { x: 10, y: 10, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(255)

    // Erase a single pixel at (10.6, 10.4) -> snaps to (10, 10).
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(10.6, 10.4, 0.5, { r: 0, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'erase')
    const erasePatch = backend.endStroke('ink')

    expect(erasePatch.rect).toEqual({ x: 10, y: 10, width: 1, height: 1 })
    const block = readPixels(app, sprite, { x: 9, y: 9, width: 3, height: 3 })
    expect(pixelAt(block, 3, 1, 1)[3]).toBe(0)
    expect(pixelAt(block, 3, 0, 1)[3]).toBe(255)
    expect(pixelAt(block, 3, 2, 1)[3]).toBe(255)
    expect(pixelAt(block, 3, 1, 0)[3]).toBe(255)
    expect(pixelAt(block, 3, 1, 2)[3]).toBe(255)

    backend.applyPatch(erasePatch, 'undo')
    expect(pixelAt(readPixels(app, sprite, { x: 10, y: 10, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(255)
  })

  it('preserves soft eraser dabs when a single erase stroke mixes soft and binary dabs', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('ink')
    backend.autoFlushPreview = false

    // Fill the canvas region x=[4..60), y=[4..60) solidly.
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 28, { r: 0.2, g: 0.5, b: 0.9, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('ink')

    const sprite = backend.getDisplayHandle('ink') as Sprite

    // Stroke A: binary (14, 20), soft (20, 20), binary (26, 20) — both sides + soft center.
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(14.5, 20.5, 0.5, { r: 0, g: 0, b: 0, a: 1 }, { binaryMode: true, hardness: 0 }), 'erase')
    backend.paintDab('ink', dab(20, 20, 3, { r: 0, g: 0, b: 0, a: 1 }, { binaryMode: false, hardness: 0.25 }), 'erase')
    backend.paintDab('ink', dab(26.5, 20.5, 0.5, { r: 0, g: 0, b: 0, a: 1 }, { binaryMode: true, hardness: 0 }), 'erase')
    const patchA = backend.endStroke('ink')

    expect(pixelAt(readPixels(app, sprite, { x: 14, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
    expect(pixelAt(readPixels(app, sprite, { x: 20, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBeLessThan(30)
    expect(pixelAt(readPixels(app, sprite, { x: 26, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)

    // Stroke B: soft GPU dab FIRST (40, 40), then non-overlapping binary dabs on either side (35, 40) and (45, 40).
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(40, 40, 3, { r: 0, g: 0, b: 0, a: 1 }, { binaryMode: false, hardness: 0.25 }), 'erase')
    backend.paintDab('ink', dab(35.5, 40.5, 0.5, { r: 0, g: 0, b: 0, a: 1 }, { binaryMode: true, hardness: 0 }), 'erase')
    backend.paintDab('ink', dab(45.5, 40.5, 0.5, { r: 0, g: 0, b: 0, a: 1 }, { binaryMode: true, hardness: 0 }), 'erase')
    const patchB = backend.endStroke('ink')

    expect(pixelAt(readPixels(app, sprite, { x: 35, y: 40, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
    expect(pixelAt(readPixels(app, sprite, { x: 40, y: 40, width: 1, height: 1 }), 1, 0, 0)[3]).toBeLessThan(30)
    expect(pixelAt(readPixels(app, sprite, { x: 45, y: 40, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)

    backend.applyPatch(patchB, 'undo')
    backend.applyPatch(patchA, 'undo')
    expect(pixelAt(readPixels(app, sprite, { x: 20, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(255)
    expect(pixelAt(readPixels(app, sprite, { x: 40, y: 40, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(255)
  })

  it('applies keepOpacity per dab on unlocked layers without locking earlier or off-canvas dabs', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('unlocked')
    backend.autoFlushPreview = false
    const sprite = backend.getDisplayHandle('unlocked') as Sprite

    // Seed a solid red block at x=[8..24), y=[8..24).
    backend.beginStroke('unlocked')
    backend.paintDab('unlocked', dab(16, 16, 8, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('unlocked')

    // Case A: normal CPU dab on transparent pixels followed by an off-canvas keepOpacity dab.
    backend.beginStroke('unlocked')
    backend.paintDab('unlocked', dab(40, 16, 4, { r: 0, g: 0, b: 1, a: 1 }, {
      hardness: 0.5,
      keepOpacity: false,
    }), 'normal')
    backend.paintDab('unlocked', dab(200, 200, 4, { r: 0, g: 1, b: 0, a: 1 }, {
      hardness: 0.5,
      keepOpacity: true,
    }), 'normal')
    backend.endStroke('unlocked')
    expect(pixelAt(readPixels(app, sprite, { x: 40, y: 16, width: 1, height: 1 }), 1, 0, 0)[3]).toBeGreaterThan(200)

    // Case B: mixed stroke on unlocked layer:
    // 1) Normal green dab over transparent area (10, 44) must stay painted.
    // 2) keepOpacity blue dab straddling painted red/transparent edge (24, 16) recolors red side ONLY (x=20) without filling transparent x=28.
    // 3) Trailing normal magenta dab over transparent area (44, 44) still paints normally.
    backend.beginStroke('unlocked')
    backend.paintDab('unlocked', dab(10, 44, 4, { r: 0, g: 1, b: 0, a: 1 }, {
      hardness: 0.5,
      keepOpacity: false,
    }), 'normal')
    backend.paintDab('unlocked', dab(24, 16, 6, { r: 0, g: 0, b: 1, a: 1 }, {
      hardness: 0.2,
      keepOpacity: true,
    }), 'normal')
    backend.paintDab('unlocked', dab(44, 44, 4, { r: 1, g: 0, b: 1, a: 1 }, {
      hardness: 0.5,
      keepOpacity: false,
    }), 'normal')
    const mixedPatch = backend.endStroke('unlocked')

    // Earlier normal green dab survived intact.
    const earlyPx = pixelAt(readPixels(app, sprite, { x: 10, y: 44, width: 1, height: 1 }), 1, 0, 0)
    expect(earlyPx[3]).toBeGreaterThan(200)
    expect(earlyPx[1]).toBeGreaterThan(200)

    // keepOpacity dab recolored opaque x=22 to blue while keeping transparent x=28 empty.
    const lockedOpaquePx = pixelAt(readPixels(app, sprite, { x: 22, y: 16, width: 1, height: 1 }), 1, 0, 0)
    expect(lockedOpaquePx[3]).toBe(255)
    expect(lockedOpaquePx[2]).toBeGreaterThan(200)
    const lockedEmptyPx = pixelAt(readPixels(app, sprite, { x: 28, y: 16, width: 1, height: 1 }), 1, 0, 0)
    expect(lockedEmptyPx[3]).toBe(0)

    // Trailing normal dab painted normally on transparent pixels.
    const trailingPx = pixelAt(readPixels(app, sprite, { x: 44, y: 44, width: 1, height: 1 }), 1, 0, 0)
    expect(trailingPx[3]).toBeGreaterThan(200)

    backend.applyPatch(mixedPatch, 'undo')
    expect(pixelAt(readPixels(app, sprite, { x: 10, y: 44, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
    expect(pixelAt(readPixels(app, sprite, { x: 22, y: 16, width: 1, height: 1 }), 1, 0, 0)[0]).toBe(255)
    expect(pixelAt(readPixels(app, sprite, { x: 44, y: 44, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
  })

  it('preserves masked-out committed pixels when painting keepOpacity or undoing on a display-masked layer', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('base')
    backend.createLayer('clip')
    backend.autoFlushPreview = false

    // Mask 'base' is only opaque around x=[8..20], leaving x=[24..44] masked out.
    backend.beginStroke('base')
    backend.paintDab('base', dab(14, 20, 6, { r: 1, g: 1, b: 1, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('base')

    // Paint 'clip' solidly in red across both masked-in (x=14) and masked-out (x=32..38) pixels.
    backend.beginStroke('clip')
    backend.paintDab('clip', dab(16, 20, 8, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.paintDab('clip', dab(32, 20, 8, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('clip')

    backend.setLayerDisplayMask('clip', 'base', 'alpha')

    // Live stage shows masked-out (34, 20) as transparent, while committedRT still holds red.
    const clipSprite = backend.getDisplayHandle('clip') as Sprite
    expect(pixelAt(readTargetPixels(app, app.stage, { x: 34, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
    expect(pixelAt(backend.readRegion('clip', { x: 34, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([255, 0, 0, 255]),
    )

    // Paint a keepOpacity blue dab spanning both masked-out (32, 20) and untouched red neighbors (26, 20).
    backend.beginStroke('clip')
    backend.paintDab('clip', dab(34, 20, 4, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 1,
      binaryMode: true,
      hardness: 0,
      keepOpacity: true,
    }), 'normal')
    const patch = backend.endStroke('clip')

    // Masked-out committed pixel at (34, 20) kept alpha=255 and recolored to blue;
    // untouched masked-out neighbor (27, 20) remained intact red in committedRT.
    expect(pixelAt(backend.readRegion('clip', { x: 34, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([0, 0, 255, 255]),
    )
    expect(pixelAt(backend.readRegion('clip', { x: 27, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([255, 0, 0, 255]),
    )
    // Display sprite remains masked on stage after commit.
    expect(pixelAt(readPixels(app, clipSprite, { x: 34, y: 20, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)

    // Undo restores the unmasked committed red pixel at (34, 20) cleanly.
    backend.applyPatch(patch, 'undo')
    expect(pixelAt(backend.readRegion('clip', { x: 34, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([255, 0, 0, 255]),
    )
  })

  it('renders keepOpacity live preview with replacement semantics without double-blending or unmasking', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('translucent')
    backend.autoFlushPreview = false

    // Seed a translucent red region (~50% alpha = 128).
    backend.beginStroke('translucent')
    backend.paintDab('translucent', dab(20, 20, 8, { r: 1, g: 0, b: 0, a: 1 }, {
      opacity: 0.5,
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('translucent')

    // Paint keepOpacity green over the translucent layer and inspect stage BEFORE endStroke.
    backend.beginStroke('translucent')
    backend.paintDab('translucent', dab(20, 20, 4, { r: 0, g: 1, b: 0, a: 1 }, {
      opacity: 0.5,
      binaryMode: true,
      hardness: 0,
      keepOpacity: true,
    }), 'normal')

    const previewRegion = readTargetPixels(app, app.stage, { x: 10, y: 10, width: 20, height: 20 })
    const previewCenter = pixelAt(previewRegion, 20, 10, 10)
    // Alpha must stay ~128 (0.5 * 255), NOT double-blended (~191).
    expect(previewCenter[3]!).toBeGreaterThanOrEqual(124)
    expect(previewCenter[3]!).toBeLessThanOrEqual(132)

    backend.endStroke('translucent')
    const committedRegion = readTargetPixels(app, app.stage, { x: 10, y: 10, width: 20, height: 20 })
    for (let i = 0; i < previewRegion.length; i++)
      expect(Math.abs(previewRegion[i]! - committedRegion[i]!)).toBeLessThanOrEqual(2)

    // Also verify live preview respects active display masks.
    backend.createLayer('base')
    backend.createLayer('clip')
    backend.beginStroke('base')
    backend.paintDab('base', dab(14, 48, 5, { r: 1, g: 1, b: 1, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('base')

    backend.beginStroke('clip')
    backend.paintDab('clip', dab(20, 48, 12, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('clip')
    backend.setLayerDisplayMask('clip', 'base', 'alpha')

    backend.beginStroke('clip')
    backend.paintDab('clip', dab(20, 48, 8, { r: 0, g: 0, b: 1, a: 1 }, {
      binaryMode: true,
      hardness: 0,
      keepOpacity: true,
    }), 'normal')
    // Masked-out region at (26, 48) stays hidden during preview; masked-in (14, 48) turns blue.
    expect(pixelAt(readTargetPixels(app, app.stage, { x: 26, y: 48, width: 1, height: 1 }), 1, 0, 0)[3]).toBe(0)
    expect(pixelAt(readTargetPixels(app, app.stage, { x: 14, y: 48, width: 1, height: 1 }), 1, 0, 0)[2]).toBe(255)
    backend.endStroke('clip')
  })

  it('preserves stroke-local max-alpha accumulation in directCpuSurface preview and commit', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('ink')
    backend.autoFlushPreview = false

    // Fill an opaque red base over [6..58, 6..58].
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(32, 32, 26, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('ink')

    // Case A: overlapping keepOpacity + max-alpha dabs stay at single-application opacity (no darkening).
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(18.5, 20.5, 5, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      keepOpacity: true,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.paintDab('ink', dab(23.5, 20.5, 5, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      keepOpacity: true,
      blendMode: 'max-alpha',
    }), 'normal')

    // Live preview before endStroke: overlap (21, 20) matches single-dab (16, 20).
    const previewSingle = pixelAt(readTargetPixels(app, app.stage, { x: 16, y: 20, width: 1, height: 1 }), 1, 0, 0)
    const previewOverlap = pixelAt(readTargetPixels(app, app.stage, { x: 21, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(previewSingle[2]).toBeGreaterThan(95)
    expect(previewSingle[2]).toBeLessThan(110)
    expect(Math.abs(previewOverlap[2]! - previewSingle[2]!)).toBeLessThanOrEqual(2)

    backend.endStroke('ink')
    const committedSingle = pixelAt(backend.readRegion('ink', { x: 16, y: 20, width: 1, height: 1 }), 1, 0, 0)
    const committedOverlap = pixelAt(backend.readRegion('ink', { x: 21, y: 20, width: 1, height: 1 }), 1, 0, 0)
    expect(Math.abs(committedOverlap[2]! - committedSingle[2]!)).toBeLessThanOrEqual(2)

    // Case B: after promoting to directCpuSurface via keepOpacity, a trailing keepOpacity: false
    // max-alpha stroke still paints over opaque red and accumulates max-alpha rather than stalling.
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(12, 44, 3, { r: 0, g: 1, b: 0, a: 1 }, {
      opacity: 0.5,
      hardness: 0,
      keepOpacity: true,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.paintDab('ink', dab(31.5, 44.5, 5, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      keepOpacity: false,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.paintDab('ink', dab(36.5, 44.5, 5, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      keepOpacity: false,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.endStroke('ink')

    const trailingSingle = pixelAt(backend.readRegion('ink', { x: 29, y: 44, width: 1, height: 1 }), 1, 0, 0)
    const trailingOverlap = pixelAt(backend.readRegion('ink', { x: 34, y: 44, width: 1, height: 1 }), 1, 0, 0)
    expect(trailingSingle[2]).toBeGreaterThan(95)
    expect(trailingSingle[2]).toBeLessThan(110)
    expect(Math.abs(trailingOverlap[2]! - trailingSingle[2]!)).toBeLessThanOrEqual(2)
  })

  it('keeps prior GPU source-over paint separate from subsequent max-alpha dabs in the same stroke', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('ink')
    backend.autoFlushPreview = false

    backend.beginStroke('ink')
    // Dab 1 is GPU-rendered opaque red source-over (round-hard, hardness: 0).
    backend.paintDab('ink', dab(24.5, 24.5, 12, { r: 1, g: 0, b: 0, a: 1 }, {
      opacity: 1,
      hardness: 0,
      blendMode: 'source-over',
    }), 'normal')
    // Dabs 2 & 3 overlap Dab 1 using lower-opacity max-alpha in the same stroke.
    backend.paintDab('ink', dab(21.5, 24.5, 5, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.paintDab('ink', dab(26.5, 24.5, 5, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
    }), 'normal')

    // Preview must keep Dab 2/3 visible (~40% blue over red) with no double-darkening in overlap.
    const previewSingle = pixelAt(readTargetPixels(app, app.stage, { x: 19, y: 24, width: 1, height: 1 }), 1, 0, 0)
    const previewOverlap = pixelAt(readTargetPixels(app, app.stage, { x: 24, y: 24, width: 1, height: 1 }), 1, 0, 0)
    expect(previewSingle[2]).toBeGreaterThan(95)
    expect(previewSingle[2]).toBeLessThan(110)
    expect(Math.abs(previewOverlap[2]! - previewSingle[2]!)).toBeLessThanOrEqual(2)

    const patch = backend.endStroke('ink')
    const committedSingle = pixelAt(backend.readRegion('ink', { x: 19, y: 24, width: 1, height: 1 }), 1, 0, 0)
    const committedOverlap = pixelAt(backend.readRegion('ink', { x: 24, y: 24, width: 1, height: 1 }), 1, 0, 0)
    expect(committedSingle[2]).toBeGreaterThan(95)
    expect(committedSingle[2]).toBeLessThan(110)
    expect(Math.abs(committedOverlap[2]! - committedSingle[2]!)).toBeLessThanOrEqual(2)

    backend.applyPatch(patch, 'undo')
    expect(pixelAt(backend.readRegion('ink', { x: 24, y: 24, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([0, 0, 0, 0]),
    )
  })

  it('keeps keepOpacity seeding, readRegion, and undo in document pixels on resolution: 2 renderers', async () => {
    const app = new Application()
    await app.init({
      width: 64,
      height: 64,
      resolution: 2,
      backgroundAlpha: 0,
      preference: 'webgl',
      useBackBuffer: true,
    })

    const stage = new Container()
    app.stage.addChild(stage)

    const backend = new RenderTextureBackend({
      renderer: app.renderer,
      stage,
      width: 64,
      height: 64,
    })
    fixtures.push({ app, stage, backend })

    backend.createLayer('ink')
    backend.autoFlushPreview = false

    // Seed an opaque red block covering [12..28, 12..28].
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(20, 20, 8, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('ink')

    // Paint keepOpacity blue straddling red (24, 20) and transparent (31, 20).
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(28, 20, 6, { r: 0, g: 0, b: 1, a: 1 }, {
      hardness: 0,
      keepOpacity: true,
    }), 'normal')
    const patch = backend.endStroke('ink')

    expect(patch.before).toBeInstanceOf(Uint8Array)
    expect((patch.before as Uint8Array).length).toBe(patch.rect.width * patch.rect.height * 4)
    expect(pixelAt(backend.readRegion('ink', { x: 24, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([0, 0, 255, 255]),
    )
    expect(pixelAt(backend.readRegion('ink', { x: 31, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([0, 0, 0, 0]),
    )

    backend.applyPatch(patch, 'undo')
    expect(pixelAt(backend.readRegion('ink', { x: 24, y: 20, width: 1, height: 1 }), 1, 0, 0)).toEqual(
      new Uint8Array([255, 0, 0, 255]),
    )

    // Mixed GPU source-over -> max-alpha CPU promotion also works cleanly at resolution: 2.
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(44.5, 24.5, 10, { r: 1, g: 0, b: 0, a: 1 }, {
      opacity: 1,
      hardness: 0,
      blendMode: 'source-over',
    }), 'normal')
    backend.paintDab('ink', dab(42.5, 24.5, 4, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.paintDab('ink', dab(46.5, 24.5, 4, { r: 0, g: 0, b: 1, a: 1 }, {
      opacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha',
    }), 'normal')
    backend.endStroke('ink')

    const single = pixelAt(backend.readRegion('ink', { x: 40, y: 24, width: 1, height: 1 }), 1, 0, 0)
    const overlap = pixelAt(backend.readRegion('ink', { x: 44, y: 24, width: 1, height: 1 }), 1, 0, 0)
    expect(single[2]).toBeGreaterThan(95)
    expect(single[2]).toBeLessThan(110)
    expect(Math.abs(overlap[2]! - single[2]!)).toBeLessThanOrEqual(2)
  })

  it('preserves source-over accumulation when erasing with binary max-alpha dabs', async () => {
    const { app, backend } = await createFixture()
    backend.createLayer('ink')
    backend.autoFlushPreview = false

    backend.beginStroke('ink')
    backend.paintDab('ink', dab(24, 24, 10, { r: 1, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      hardness: 0,
    }), 'normal')
    backend.endStroke('ink')

    // Overlapping two 0.4 erase dabs carrying blendMode: 'max-alpha' should accumulate
    // source-over (~64% erased -> remaining alpha ~92), not cap at 40% (~153).
    backend.beginStroke('ink')
    backend.paintDab('ink', dab(24, 24, 4, { r: 0, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      blendMode: 'max-alpha',
      opacity: 0.4,
      hardness: 0,
    }), 'erase')
    backend.paintDab('ink', dab(24, 24, 4, { r: 0, g: 0, b: 0, a: 1 }, {
      binaryMode: true,
      blendMode: 'max-alpha',
      opacity: 0.4,
      hardness: 0,
    }), 'erase')
    backend.endStroke('ink')

    const stagePx = pixelAt(readTargetPixels(app, app.stage, { x: 24, y: 24, width: 1, height: 1 }), 1, 0, 0)
    const committedPx = pixelAt(backend.readRegion('ink', { x: 24, y: 24, width: 1, height: 1 }), 1, 0, 0)
    expect(committedPx[3]).toBeGreaterThanOrEqual(88)
    expect(committedPx[3]).toBeLessThanOrEqual(96)
    expect(stagePx[3]).toBeGreaterThanOrEqual(88)
    expect(stagePx[3]).toBeLessThanOrEqual(96)
  })
})
