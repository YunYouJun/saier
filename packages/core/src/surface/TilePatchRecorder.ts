import type { BrushDab, CompositeMode, DirtyRect, StrokePatch, TilePatch } from '../types'
import type { RasterizerKernel } from './kernel'
import type { TiledSurface, TiledSurfaceDirtySnapshot } from './TiledSurface'
import { empty, isEmpty, union } from '../math'
import { dabDirtyBounds, effectiveCoverageAlpha } from './rasterizer'
import { TiledStrokeAccumulator } from './TiledStrokeAccumulator'
import { packTileKey, unpackTileKey } from './TiledSurface'

const emptyTileBytesCache = new Map<number, Uint8Array>()

function getEmptyTileBytes(byteLength: number): Uint8Array {
  let cached = emptyTileBytesCache.get(byteLength)
  if (!cached) {
    cached = new Uint8Array(byteLength)
    emptyTileBytesCache.set(byteLength, cached)
  }
  return cached
}

export interface TilePatchRecorderOptions {
  layerId: string
  surface: TiledSurface
  /** Optional synchronous dab rasterizer kernel (pure JS by default, or WASM). */
  kernel?: RasterizerKernel
}

/**
 * Stroke-scoped tile undo recorder.
 *
 * It snapshots each tile only once, just before the first dab in the stroke
 * can touch it. `endStroke` pairs those before snapshots with after snapshots
 * from the same tiles, so undo/redo only copies dirty tiles.
 */
export class TilePatchRecorder {
  readonly layerId: string
  readonly surface: TiledSurface

  private readonly before = new Map<number, Uint8Array>()
  private readonly accumulator: TiledStrokeAccumulator
  private dirty: DirtyRect = empty()

  constructor(options: TilePatchRecorderOptions) {
    this.layerId = options.layerId
    this.surface = options.surface
    this.accumulator = new TiledStrokeAccumulator(options.surface, options.kernel)
  }

  beginStroke(): void {
    this.before.clear()
    this.dirty = empty()
    this.accumulator.reset()
  }

  paintDab(dab: BrushDab, mode: CompositeMode, lockAlpha = false): DirtyRect {
    const rect = dabDirtyBounds(dab, this.surface.width, this.surface.height)
    if (isEmpty(rect) || effectiveCoverageAlpha(dab) <= 0)
      return empty()

    this.captureBefore(rect)
    const dirty = this.accumulator.paintDab(dab, mode, lockAlpha)
    this.dirty = union(this.dirty, dirty)
    return dirty
  }

  paintDabBatch(dabs: readonly BrushDab[], mode: CompositeMode, lockAlpha = false): DirtyRect {
    if (dabs.length === 0)
      return empty()
    if (dabs.length === 1)
      return this.paintDab(dabs[0]!, mode, lockAlpha)

    const validDabs: BrushDab[] = []
    for (let i = 0; i < dabs.length; i++) {
      const dab = dabs[i]!
      if (effectiveCoverageAlpha(dab) <= 0)
        continue
      const rect = dabDirtyBounds(dab, this.surface.width, this.surface.height)
      if (isEmpty(rect))
        continue
      this.captureBefore(rect)
      validDabs.push(dab)
    }

    if (validDabs.length === 0)
      return empty()

    const dirty = this.accumulator.paintDabBatch(validDabs, mode, lockAlpha)
    this.dirty = union(this.dirty, dirty)
    return dirty
  }

  endStroke(): StrokePatch {
    this.accumulator.flush()

    if (this.before.size === 0 || isEmpty(this.dirty)) {
      this.beginStroke()
      return {
        layerId: this.layerId,
        rect: empty(),
        before: [],
        after: [],
      }
    }

    const byteLength = this.surface.tileSize * this.surface.tileSize * 4
    const patches: TilePatch[] = []
    for (const [key, before] of this.before) {
      const { tileX, tileY } = unpackTileKey(key)
      const tile = this.surface.getTile(tileX, tileY)
      patches.push({
        layerId: this.layerId,
        tileX,
        tileY,
        before,
        after: tile ? tile.cloneBytes() : getEmptyTileBytes(byteLength),
      })
    }

    const rect = this.dirty
    this.beginStroke()

    return {
      layerId: this.layerId,
      rect,
      before: patches,
      after: patches,
    }
  }

  applyPatch(patch: StrokePatch, dir: 'undo' | 'redo'): void {
    if (patch.layerId !== this.layerId)
      throw new Error(`Tile patch layer mismatch: expected ${this.layerId}, got ${patch.layerId}`)

    for (const tilePatch of assertTilePatches(patch)) {
      const data = dir === 'undo' ? tilePatch.before : tilePatch.after
      this.surface.writeTileData(
        tilePatch.tileX,
        tilePatch.tileY,
        data,
      )
    }
  }

  hasPendingOverlay(): boolean {
    return this.accumulator.hasPendingOverlay()
  }

  hasOverlayTile(tileX: number, tileY: number): boolean {
    return this.accumulator.hasOverlayTile(tileX, tileY)
  }

  getOverlayBounds(): DirtyRect {
    return this.accumulator.getOverlayBounds()
  }

  get overlayAllocatedTileCount(): number {
    return this.accumulator.overlayAllocatedTileCount
  }

  flushOverlayDirty(): TiledSurfaceDirtySnapshot {
    return this.accumulator.flushOverlayDirty()
  }

  readComposedTileData(
    tileX: number,
    tileY: number,
    scratch?: Uint8ClampedArray,
  ): Uint8ClampedArray | undefined {
    return this.accumulator.readComposedTileData(tileX, tileY, scratch)
  }

  readRegion(rect: DirtyRect): Uint8ClampedArray {
    return this.accumulator.readRegion(rect)
  }

  private captureBefore(rect: DirtyRect): void {
    const byteLength = this.surface.tileSize * this.surface.tileSize * 4
    this.surface.forEachTileCoordInRect(rect, (tileX, tileY) => {
      const key = packTileKey(tileX, tileY)
      if (this.before.has(key))
        return
      const tile = this.surface.getTile(tileX, tileY)
      this.before.set(
        key,
        tile ? tile.cloneBytes() : getEmptyTileBytes(byteLength),
      )
    })
  }
}

export function assertTilePatches(patch: StrokePatch): TilePatch[] {
  if (Array.isArray(patch.before))
    return patch.before
  throw new TypeError('Expected StrokePatch.before to contain TilePatch[]')
}
