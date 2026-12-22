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
