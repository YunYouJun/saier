import type { BrushDab, CompositeMode, DirtyRect, RGBA, SurfaceSampleRegionOptions } from '../types'
import type { RasterizeDabOptions } from './rasterizer'
import type { TiledSurface } from './TiledSurface'
import { empty, union } from '../math'
import { rasterizeDab } from './rasterizer'

export type RasterizerKernelKind = 'js' | 'wasm'

/**
 * Synchronous dab rasterization kernel invoked on the stroke hot path.
 *
 * Pure JS ({@link JS_RASTERIZER_KERNEL}) is the default baseline. Future
 * `crates/saier-wasm` kernels implement this exact synchronous interface after
 * async WASM initialization via {@link loadRasterizerKernel}, keeping
 * `SurfaceBackend`, `UndoManager`, and Cloud Room contracts unchanged.
 */
export interface RasterizerKernel {
  readonly id: string
  readonly kind: RasterizerKernelKind
  rasterizeDab: (
    surface: TiledSurface,
    dab: BrushDab,
    mode: CompositeMode,
    options?: RasterizeDabOptions,
  ) => DirtyRect
  rasterizeDabBatch?: (
    surface: TiledSurface,
    dabs: readonly BrushDab[],
    mode: CompositeMode,
    options?: RasterizeDabOptions,
  ) => DirtyRect
  sampleRegion?: (
    surface: TiledSurface,
    rect: DirtyRect,
    options?: SurfaceSampleRegionOptions,
  ) => RGBA
  dispose?: () => void
}

/**
 * Default deterministic pure-JS rasterizer kernel.
 */
export const JS_RASTERIZER_KERNEL: RasterizerKernel = {
  id: 'saier-js-rasterizer-v1',
  kind: 'js',
  rasterizeDab(surface, dab, mode, options) {
    return rasterizeDab(surface, dab, mode, options)
  },
  rasterizeDabBatch(surface, dabs, mode, options) {
    let dirty = empty()
    for (const dab of dabs)
      dirty = union(dirty, rasterizeDab(surface, dab, mode, options))
    return dirty
  },
  sampleRegion(surface, rect, options) {
    return surface.sampleRegion(rect, options)
  },
}

export interface LoadRasterizerKernelOptions {
  /** Async initializer (e.g. fetch/instantiate a WASM module) returning a synchronous kernel. */
  load: () => Promise<RasterizerKernel>
  /** Fallback kernel used when `load()` rejects (defaults to {@link JS_RASTERIZER_KERNEL}). */
  fallback?: RasterizerKernel
  /** Optional error observer invoked before returning the fallback kernel. */
  onError?: (error: unknown) => void
}

/**
 * Asynchronously initialize an optional WASM rasterizer kernel while keeping
 * the stroke hot path strictly synchronous. Falls back cleanly to pure JS on
 * load failure so restricted browsers / CSP environments stay fully functional.
 */
export async function loadRasterizerKernel(
  options: LoadRasterizerKernelOptions,
): Promise<RasterizerKernel> {
  const fallback = options.fallback ?? JS_RASTERIZER_KERNEL
  try {
    return await options.load()
  }
  catch (error) {
    options.onError?.(error)
    return fallback
  }
}
