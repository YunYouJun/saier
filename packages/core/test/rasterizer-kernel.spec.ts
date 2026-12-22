import type { BrushDab, RasterizerKernel } from '../src'
import { describe, expect, it, vi } from 'vitest'
import {
  JS_RASTERIZER_KERNEL,
  loadRasterizerKernel,
  rasterizeDab,
  TiledStrokeAccumulator,
  TiledSurface,
  TilePatchRecorder,
} from '../src'

function makeDab(x: number, y: number, radius = 6): BrushDab {
  return {
    x,
    y,
    radius,
    opacity: 0.85,
    hardness: 0.3,
    color: { r: 0.2, g: 0.6, b: 0.9, a: 1 },
  }
}

describe('rasterizerKernel dual JS/WASM seam', () => {
  it('matches direct rasterizeDab output when using JS_RASTERIZER_KERNEL', () => {
    const a = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const b = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const dab = makeDab(31.5, 32.5, 8)

    const rectA = rasterizeDab(a, dab, 'normal')
    const rectB = JS_RASTERIZER_KERNEL.rasterizeDab(b, dab, 'normal')

    expect(rectB).toEqual(rectA)
    expect(b.readRegion(rectB)).toEqual(a.readRegion(rectA))
  })

  it('routes TilePatchRecorder and TiledStrokeAccumulator through an injected kernel synchronously', () => {
    const surface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    const calls: Array<{ mode: string, dab: BrushDab }> = []
    const fakeWasmKernel: RasterizerKernel = {
      id: 'fake-wasm-v1',
      kind: 'wasm',
      rasterizeDab(target, dab, mode, options) {
        calls.push({ mode, dab })
        return rasterizeDab(target, dab, mode, options)
      },
    }

    const recorder = new TilePatchRecorder({
      layerId: 'layer-1',
      surface,
      kernel: fakeWasmKernel,
    })
    recorder.beginStroke()
    recorder.paintDab(makeDab(16, 16, 5), 'normal')
    recorder.paintDab({ ...makeDab(20, 16, 5), blendMode: 'max-alpha' }, 'normal')
    const patch = recorder.endStroke()

    expect(calls).toHaveLength(2)
    expect(patch.rect.width).toBeGreaterThan(0)

    const acc = new TiledStrokeAccumulator(surface, fakeWasmKernel)
    acc.paintDab(makeDab(40, 40, 4), 'erase')
    expect(calls).toHaveLength(3)
    expect(calls[2]?.mode).toBe('erase')
  })

  it('loads an async kernel and falls back cleanly to JS_RASTERIZER_KERNEL on error', async () => {
    const customKernel: RasterizerKernel = {
      id: 'wasm-ok',
      kind: 'wasm',
      rasterizeDab: (s, d, m, o) => rasterizeDab(s, d, m, o),
    }

    const loaded = await loadRasterizerKernel({
      load: async () => customKernel,
    })
    expect(loaded).toBe(customKernel)

    const onError = vi.fn()
    const boom = new Error('wasm blocked by CSP')
    const fallback = await loadRasterizerKernel({
      load: async () => {
        throw boom
      },
      onError,
    })
    expect(fallback).toBe(JS_RASTERIZER_KERNEL)
    expect(onError).toHaveBeenCalledWith(boom)
  })
})
