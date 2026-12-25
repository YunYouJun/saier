import type { BrushDab, CompositeMode, DirtyRect } from '../types'
import type { RasterizerKernel } from './kernel'
import type { TiledSurfaceDirtySnapshot } from './TiledSurface'
import { empty, isEmpty, union } from '../math'
import { JS_RASTERIZER_KERNEL } from './kernel'
import {
  compositeLockAlphaRegion,
  compositeSourceOverRegion,
  compositeTileData,
  compositeTiledSurfaceInPlace,
  dabDirtyBounds,
  effectiveCoverageAlpha,
} from './rasterizer'
import { TiledSurface } from './TiledSurface'

/**
 * Stroke-scoped dab accumulator for {@link TiledSurface}.
 *
 * Isolates `blendMode: 'max-alpha'` dabs onto a sparse overlay surface so
 * overlapping dabs within a single stroke never darken past their strongest
 * coverage and never inspect pre-existing destination alpha until the stroke
 * segment flushes onto the target surface.
 */
export class TiledStrokeAccumulator {
  readonly surface: TiledSurface
  readonly kernel: RasterizerKernel

  private maxAlphaSurface: TiledSurface | null = null
  private maxAlphaLockAlpha = false

  constructor(surface: TiledSurface, kernel: RasterizerKernel = JS_RASTERIZER_KERNEL) {
    this.surface = surface
    this.kernel = kernel
  }

  reset(): void {
    this.maxAlphaSurface = null
    this.maxAlphaLockAlpha = false
  }

  paintDab(dab: BrushDab, mode: CompositeMode, lockAlpha = false): DirtyRect {
    const rect = dabDirtyBounds(dab, this.surface.width, this.surface.height)
    if (isEmpty(rect) || effectiveCoverageAlpha(dab) <= 0)
      return empty()

    const effectiveLockAlpha = lockAlpha || Boolean(dab.keepOpacity)
    if (mode !== 'normal' || dab.blendMode !== 'max-alpha') {
      this.flush()
      return this.kernel.rasterizeDab(this.surface, dab, mode, { lockAlpha: effectiveLockAlpha })
    }

    if (this.maxAlphaSurface && this.maxAlphaLockAlpha !== effectiveLockAlpha)
      this.flush()

    if (!this.maxAlphaSurface) {
      this.maxAlphaLockAlpha = effectiveLockAlpha
      this.maxAlphaSurface = new TiledSurface({
        width: this.surface.width,
        height: this.surface.height,
        tileSize: this.surface.tileSize,
      })
    }

    return this.kernel.rasterizeDab(this.maxAlphaSurface, dab, 'normal', {
      lockAlpha: false,
      ignoreDabKeepOpacity: true,
    })
  }

  paintDabBatch(dabs: readonly BrushDab[], mode: CompositeMode, lockAlpha = false): DirtyRect {
    if (dabs.length === 0)
      return empty()
    if (dabs.length === 1)
      return this.paintDab(dabs[0]!, mode, lockAlpha)

    let totalDirty = empty()
    let runStart = 0
    while (runStart < dabs.length) {
      const first = dabs[runStart]!
      const firstRect = dabDirtyBounds(first, this.surface.width, this.surface.height)
      if (isEmpty(firstRect) || effectiveCoverageAlpha(first) <= 0) {
        runStart += 1
        continue
      }

      const firstEffectiveLock = lockAlpha || Boolean(first.keepOpacity)
      const isMaxAlpha = mode === 'normal' && first.blendMode === 'max-alpha'
      let runEnd = runStart + 1
      while (runEnd < dabs.length) {
        const next = dabs[runEnd]!
        const nextRect = dabDirtyBounds(next, this.surface.width, this.surface.height)
        if (isEmpty(nextRect) || effectiveCoverageAlpha(next) <= 0)
          break
        const nextEffectiveLock = lockAlpha || Boolean(next.keepOpacity)
        const nextIsMaxAlpha = mode === 'normal' && next.blendMode === 'max-alpha'
        if (nextIsMaxAlpha !== isMaxAlpha || nextEffectiveLock !== firstEffectiveLock)
          break
        runEnd += 1
      }

      const run = runStart === 0 && runEnd === dabs.length ? dabs : dabs.slice(runStart, runEnd)
      if (!isMaxAlpha) {
        this.flush()
        const dirty = this.rasterizeRun(this.surface, run, mode, { lockAlpha: firstEffectiveLock })
        totalDirty = union(totalDirty, dirty)
      }
      else {
        if (this.maxAlphaSurface && this.maxAlphaLockAlpha !== firstEffectiveLock)
          this.flush()
        if (!this.maxAlphaSurface) {
          this.maxAlphaLockAlpha = firstEffectiveLock
          this.maxAlphaSurface = new TiledSurface({
            width: this.surface.width,
            height: this.surface.height,
            tileSize: this.surface.tileSize,
          })
        }
        const dirty = this.rasterizeRun(this.maxAlphaSurface, run, 'normal', {
          lockAlpha: false,
          ignoreDabKeepOpacity: true,
        })
        totalDirty = union(totalDirty, dirty)
      }

      runStart = runEnd
    }

    return totalDirty
  }

  private rasterizeRun(
    surface: TiledSurface,
    run: readonly BrushDab[],
    mode: CompositeMode,
    options: { lockAlpha: boolean, ignoreDabKeepOpacity?: boolean },
  ): DirtyRect {
    if (run.length === 1)
      return this.kernel.rasterizeDab(surface, run[0]!, mode, options)
    if (this.kernel.rasterizeDabBatch)
      return this.kernel.rasterizeDabBatch(surface, run, mode, options)
    let dirty = empty()
    for (const dab of run)
      dirty = union(dirty, this.kernel.rasterizeDab(surface, dab, mode, options))
    return dirty
  }

  flush(): void {
    if (!this.maxAlphaSurface)
      return

    compositeTiledSurfaceInPlace(this.surface, this.maxAlphaSurface, this.maxAlphaLockAlpha)
    this.reset()
  }

  hasPendingOverlay(): boolean {
    return this.maxAlphaSurface !== null
  }

  hasOverlayTile(tileX: number, tileY: number): boolean {
    return Boolean(this.maxAlphaSurface?.getTile(tileX, tileY)?.data)
  }

  getOverlayBounds(): DirtyRect {
    if (!this.maxAlphaSurface)
      return empty()
    let rect = empty()
    for (const tile of this.maxAlphaSurface.allocatedTiles)
      rect = union(rect, this.surface.tileRect(tile.tileX, tile.tileY))
    return rect
  }

  get overlayAllocatedTileCount(): number {
    return this.maxAlphaSurface?.allocatedTileCount ?? 0
  }

  flushOverlayDirty(): TiledSurfaceDirtySnapshot {
    return this.maxAlphaSurface ? this.maxAlphaSurface.flushDirty() : { rect: empty(), tiles: [] }
  }

  /**
   * Read the live tile buffer for `(tileX, tileY)`, compositing any active
   * `max-alpha` stroke overlay non-destructively into `scratch` when present.
   */
  readComposedTileData(
    tileX: number,
    tileY: number,
    scratch?: Uint8ClampedArray,
  ): Uint8ClampedArray | undefined {
    const baseData = this.surface.getTile(tileX, tileY)?.data ?? undefined
    const overlayData = this.maxAlphaSurface?.getTile(tileX, tileY)?.data ?? undefined
    if (!overlayData)
      return baseData

    const byteLength = this.surface.tileSize * this.surface.tileSize * 4
    const out = scratch && scratch.length === byteLength
      ? scratch
      : new Uint8ClampedArray(byteLength)
    const hasVisible = compositeTileData(baseData, overlayData, this.maxAlphaLockAlpha, out)
    return hasVisible ? out : undefined
  }

  readRegion(rect: DirtyRect): Uint8ClampedArray {
    const base = this.surface.readRegion(rect)
    if (!this.maxAlphaSurface || base.length === 0)
      return base

    const overlay = this.maxAlphaSurface.readRegion(rect)
    const baseView = new Uint8Array(base.buffer, base.byteOffset, base.byteLength)
    const overlayView = new Uint8Array(overlay.buffer, overlay.byteOffset, overlay.byteLength)
    const composed = this.maxAlphaLockAlpha
      ? compositeLockAlphaRegion(baseView, overlayView)
      : compositeSourceOverRegion(baseView, overlayView)
    return new Uint8ClampedArray(composed.buffer, composed.byteOffset, composed.byteLength)
  }
}
