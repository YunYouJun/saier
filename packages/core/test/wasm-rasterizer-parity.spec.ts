import type { BrushDab, RasterizerKernel } from '../src'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterAll, beforeAll, describe, expect, it } from 'vitest'
import {
  clearCustomBrushTips,
  clearCustomPaperTextures,
  createWasmRasterizerKernel,
  JS_RASTERIZER_KERNEL,
  registerCustomBrushTip,
  registerCustomPaperTexture,
  TiledSurface,
} from '../src'

const here = dirname(fileURLToPath(import.meta.url))
const wasmPath = resolve(here, '../wasm/saier_wasm.wasm')

let wasmKernel: RasterizerKernel

beforeAll(async () => {
  const bytes = readFileSync(wasmPath)
  wasmKernel = await createWasmRasterizerKernel(bytes)
  registerCustomBrushTip({
    id: 'wasm-test-tip',
    name: 'WASM Test Tip',
    shape: 'bitmap',
    hardness: 0.25,
    width: 4,
    height: 4,
    alpha: new Uint8Array([
      64,
      128,
      192,
      255,
      128,
      255,
      255,
      192,
      192,
      255,
      192,
      128,
      255,
      192,
      128,
      64,
    ]),
  })
  registerCustomPaperTexture({
    id: 'wasm-test-paper',
    name: 'WASM Test Paper',
    seed: 1,
    scale: 1,
    contrast: 0,
    min: 0,
    width: 4,
    height: 4,
    alpha: new Uint8Array([
      80,
      140,
      200,
      255,
      100,
      160,
      220,
      240,
      120,
      180,
      210,
      190,
      90,
      150,
      170,
      230,
    ]),
  })
})

afterAll(() => {
  wasmKernel?.dispose?.()
  clearCustomBrushTips()
  clearCustomPaperTextures()
})

function expectSurfaceParity(
  jsSurface: TiledSurface,
  wasmSurface: TiledSurface,
  label: string,
  maxDiff = 1,
): void {
  const rect = { x: 0, y: 0, width: jsSurface.width, height: jsSurface.height }
  const jsPixels = jsSurface.readRegion(rect)
  const wasmPixels = wasmSurface.readRegion(rect)
  expect(wasmPixels.length, `${label}: buffer length`).toBe(jsPixels.length)
  let worstDiff = 0
  let worstIndex = -1
  for (let i = 0; i < jsPixels.length; i++) {
    const diff = Math.abs(jsPixels[i]! - wasmPixels[i]!)
    if (diff > worstDiff) {
      worstDiff = diff
      worstIndex = i
    }
  }
  expect(
    worstDiff,
    `${label}: max byte diff ${worstDiff} at offset ${worstIndex} (js=${jsPixels[worstIndex]}, wasm=${wasmPixels[worstIndex]})`,
  ).toBeLessThanOrEqual(maxDiff)
}

describe('wasmRasterizerKernel cross-language parity with JS_RASTERIZER_KERNEL', () => {
  it('matches all procedural and bitmap brush tips across tile boundaries', () => {
    const tipIds = [
      'round-hard',
      'round-soft',
      'pencil-grain',
      'marker-chisel',
      'flat-bristle',
      'charcoal-rough',
      'speckle-scatter',
      'wasm-test-tip',
    ]

    for (const tipId of tipIds) {
      const jsSurface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
      const wasmSurface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
      const dab: BrushDab = {
        x: 31.75,
        y: 32.25,
        radius: 11,
        opacity: 0.78,
        hardness: 0.35,
        roundness: 0.7,
        rotation: 0.42,
        tipId,
        color: { r: 0.85, g: 0.25, b: 0.15, a: 0.9 },
      }
      JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, dab, 'normal')
      wasmKernel.rasterizeDab(wasmSurface, dab, 'normal')
      expectSurfaceParity(jsSurface, wasmSurface, `tip=${tipId}`)
    }
  })

  it('matches source-over, lock-alpha, max-alpha, erase, wetEdge, binaryMode, and paper textures', () => {
    const paperIds = ['cold-press', 'rough', 'linen', 'watercolor-cotton', 'canvas-weave', 'wasm-test-paper']
    for (const paperTextureId of paperIds) {
      const jsSurface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
      const wasmSurface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
      const dab: BrushDab = {
        x: 24,
        y: 24,
        radius: 12,
        opacity: 0.9,
        hardness: 0.2,
        wetEdge: 0.45,
        paperTextureId,
        paperTextureStrength: 0.65,
        paperTextureScale: 1.5,
        color: { r: 0.1, g: 0.5, b: 0.8, a: 1 },
      }
      JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, dab, 'normal')
      wasmKernel.rasterizeDab(wasmSurface, dab, 'normal')
      expectSurfaceParity(jsSurface, wasmSurface, `paper=${paperTextureId}`)
    }

    const jsSurface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const wasmSurface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const base: BrushDab = {
      x: 32,
      y: 32,
      radius: 10,
      opacity: 0.6,
      hardness: 0.1,
      color: { r: 1, g: 0, b: 0, a: 1 },
    }
    JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, base, 'normal')
    wasmKernel.rasterizeDab(wasmSurface, base, 'normal')

    const lock: BrushDab = { ...base, x: 35, opacity: 0.8, color: { r: 0, g: 1, b: 0, a: 1 } }
    JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, lock, 'normal', { lockAlpha: true })
    wasmKernel.rasterizeDab(wasmSurface, lock, 'normal', { lockAlpha: true })
    expectSurfaceParity(jsSurface, wasmSurface, 'lockAlpha')

    const maxAlpha: BrushDab = { ...base, x: 29, opacity: 0.75, blendMode: 'max-alpha', color: { r: 0, g: 0, b: 1, a: 1 } }
    JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, maxAlpha, 'normal')
    wasmKernel.rasterizeDab(wasmSurface, maxAlpha, 'normal')
    expectSurfaceParity(jsSurface, wasmSurface, 'max-alpha')

    const erase: BrushDab = { ...base, radius: 7, opacity: 0.5 }
    JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, erase, 'erase')
    wasmKernel.rasterizeDab(wasmSurface, erase, 'erase')
    expectSurfaceParity(jsSurface, wasmSurface, 'erase')

    const binary: BrushDab = { ...base, x: 10, y: 10, radius: 5, binaryMode: true, opacity: 1 }
    JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, binary, 'normal')
    wasmKernel.rasterizeDab(wasmSurface, binary, 'normal')
    expectSurfaceParity(jsSurface, wasmSurface, 'binaryMode')

    const singlePx: BrushDab = { ...base, x: 4.3, y: 5.7, radius: 0.5, binaryMode: true, opacity: 1 }
    JS_RASTERIZER_KERNEL.rasterizeDab(jsSurface, singlePx, 'normal')
    wasmKernel.rasterizeDab(wasmSurface, singlePx, 'normal')
    expectSurfaceParity(jsSurface, wasmSurface, 'binarySinglePixel')
  })

  it('matches sampleRegion across plain rects, rotated elliptical dabs, binary dabs, and OOB rects', () => {
    const surface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    JS_RASTERIZER_KERNEL.rasterizeDab(surface, {
      x: 32,
      y: 32,
      radius: 16,
      opacity: 0.8,
      hardness: 0.25,
      color: { r: 0.9, g: 0.3, b: 0.2, a: 1 },
    }, 'normal')
    JS_RASTERIZER_KERNEL.rasterizeDab(surface, {
      x: 4,
      y: 4,
      radius: 8,
      opacity: 0.65,
      hardness: 0.1,
      color: { r: 0.1, g: 0.4, b: 0.95, a: 1 },
    }, 'normal')

    const cases = [
      {
        name: 'plain-rect',
        rect: { x: 20, y: 20, width: 24, height: 24 },
        options: undefined,
      },
      {
        name: 'rotated-ellipse-dab',
        rect: { x: 18, y: 18, width: 28, height: 28 },
        options: {
          dab: {
            x: 32,
            y: 32,
            radius: 12,
            roundness: 0.5,
            rotation: 0.6,
            hardness: 0.3,
            tipId: 'round-soft',
          },
        },
      },
      {
        name: 'binary-dab',
        rect: { x: 20, y: 20, width: 24, height: 24 },
        options: {
          dab: {
            x: 32,
            y: 32,
            radius: 8,
            hardness: 0,
            binaryMode: true,
            wetEdge: 0.4,
            paperTextureId: 'cold-press',
            paperTextureStrength: 0.5,
          },
        },
      },
      {
        name: 'out-of-bounds-rect',
        rect: { x: -4, y: -4, width: 14, height: 14 },
        options: {
          dab: {
            x: 3,
            y: 3,
            radius: 6,
            hardness: 0.2,
          },
        },
      },
    ] as const

    for (const c of cases) {
      const jsAvg = JS_RASTERIZER_KERNEL.sampleRegion!(surface, c.rect, c.options)
      const wasmAvg = wasmKernel.sampleRegion!(surface, c.rect, c.options)
      expect(Math.abs(wasmAvg.r - jsAvg.r), `${c.name}.r`).toBeLessThan(1e-6)
      expect(Math.abs(wasmAvg.g - jsAvg.g), `${c.name}.g`).toBeLessThan(1e-6)
      expect(Math.abs(wasmAvg.b - jsAvg.b), `${c.name}.b`).toBeLessThan(1e-6)
      expect(Math.abs(wasmAvg.a - jsAvg.a), `${c.name}.a`).toBeLessThan(1e-6)
    }
  })

  it('matches binarySinglePixel sampleRegion with custom paper valley and ridge', () => {
    const texId = 'wasm-binary-valley-ridge'
    const texData = new Uint8Array(8 * 8)
    for (let y = 0; y < 8; y++) {
      for (let x = 0; x < 8; x++)
        texData[y * 8 + x] = x < 4 ? 0 : 255
    }
    registerCustomPaperTexture({
      id: texId,
      seed: 1,
      scale: 1,
      contrast: 0,
      min: 0,
      width: 8,
      height: 8,
      alpha: texData,
    })

    const surface = new TiledSurface({ width: 16, height: 16, tileSize: 8 })
    surface.writeRegion({ x: 1, y: 4, width: 1, height: 1 }, new Uint8ClampedArray([255, 0, 0, 255]))
    surface.writeRegion({ x: 5, y: 4, width: 1, height: 1 }, new Uint8ClampedArray([0, 0, 255, 255]))

    const valleyDab = {
      x: 1.5,
      y: 4.5,
      radius: 0.5,
      hardness: 1,
      binaryMode: true,
      paperTextureId: texId,
      paperTextureStrength: 1,
    }
    const ridgeDab = { ...valleyDab, x: 5.5 }

    const jsValley = JS_RASTERIZER_KERNEL.sampleRegion!(surface, { x: 1, y: 4, width: 1, height: 1 }, { dab: valleyDab })
    const wasmValley = wasmKernel.sampleRegion!(surface, { x: 1, y: 4, width: 1, height: 1 }, { dab: valleyDab })
    expect(jsValley.a).toBe(0)
    expect(wasmValley.a).toBe(0)

    const jsRidge = JS_RASTERIZER_KERNEL.sampleRegion!(surface, { x: 5, y: 4, width: 1, height: 1 }, { dab: ridgeDab })
    const wasmRidge = wasmKernel.sampleRegion!(surface, { x: 5, y: 4, width: 1, height: 1 }, { dab: ridgeDab })
    expect(jsRidge.a).toBe(1)
    expect(wasmRidge.a).toBe(1)
    expect(Math.abs(wasmRidge.b - jsRidge.b)).toBeLessThan(1e-6)
  })

  it('matches rasterizeDabBatch across overlapping tile boundaries, modes, and bitmap tips', () => {
    const roundDabs: BrushDab[] = [
      { x: 28.5, y: 31.25, radius: 14, opacity: 0.72, hardness: 0.25, color: { r: 0.9, g: 0.2, b: 0.15, a: 1 } },
      { x: 34.75, y: 33.5, radius: 12, opacity: 0.6, hardness: 0.4, color: { r: 0.1, g: 0.5, b: 0.95, a: 0.9 } },
      { x: 31.5, y: 29.0, radius: 9, opacity: 0.85, hardness: 0, color: { r: 0.2, g: 0.8, b: 0.3, a: 1 } },
    ]
    const jsRound = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const wasmRound = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    JS_RASTERIZER_KERNEL.rasterizeDabBatch!(jsRound, roundDabs, 'normal')
    wasmKernel.rasterizeDabBatch!(wasmRound, roundDabs, 'normal')
    expectSurfaceParity(jsRound, wasmRound, 'batch-round-normal')

    JS_RASTERIZER_KERNEL.rasterizeDabBatch!(jsRound, roundDabs.slice(0, 2), 'normal', { lockAlpha: true })
    wasmKernel.rasterizeDabBatch!(wasmRound, roundDabs.slice(0, 2), 'normal', { lockAlpha: true })
    expectSurfaceParity(jsRound, wasmRound, 'batch-round-lockAlpha')

    const maxDabs = roundDabs.map(dab => ({ ...dab, blendMode: 'max-alpha' as const }))
    JS_RASTERIZER_KERNEL.rasterizeDabBatch!(jsRound, maxDabs, 'normal')
    wasmKernel.rasterizeDabBatch!(wasmRound, maxDabs, 'normal')
    expectSurfaceParity(jsRound, wasmRound, 'batch-round-maxAlpha')

    const eraseDabs = roundDabs.map(dab => ({ ...dab, radius: 7, opacity: 0.45 }))
    JS_RASTERIZER_KERNEL.rasterizeDabBatch!(jsRound, eraseDabs, 'erase')
    wasmKernel.rasterizeDabBatch!(wasmRound, eraseDabs, 'erase')
    expectSurfaceParity(jsRound, wasmRound, 'batch-round-erase')

    const mixedTipDabs: BrushDab[] = [
      { ...roundDabs[0]!, tipId: 'wasm-test-tip', paperTextureId: 'wasm-test-paper', paperTextureStrength: 0.5 },
      { ...roundDabs[1]!, tipId: 'pencil-grain', paperTextureId: 'cold-press', paperTextureStrength: 0.4 },
      { ...roundDabs[2]!, tipId: 'wasm-test-tip', paperTextureId: 'wasm-test-paper', paperTextureStrength: 0.5 },
    ]
    const jsMixed = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const wasmMixed = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    JS_RASTERIZER_KERNEL.rasterizeDabBatch!(jsMixed, mixedTipDabs, 'normal')
    wasmKernel.rasterizeDabBatch!(wasmMixed, mixedTipDabs, 'normal')
    expectSurfaceParity(jsMixed, wasmMixed, 'batch-mixed-bitmap-tips')
  })
})
