import type { BrushDab, CompositeMode, DirtyRect, StrokePatch, TilePatch } from '../types'
import type { RasterizerKernel } from './kernel'
import type { TiledSurface, TiledSurfaceDirtySnapshot } from './TiledSurface'
import { empty, isEmpty, union } from '../math'
import { dabDirtyBounds, effectiveCoverageAlpha } from './rasterizer'
import { TiledStrokeAccumulator } from './TiledStrokeAccumulator'
import { tileKey } from './TiledSurface'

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

  private readonly before = new Map<string, Uint8Array>()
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

    const patches = [...this.before].map(([key, before]) => {
      const [tileX, tileY] = parseTileKey(key)
      return {
        layerId: this.layerId,
        tileX,
        tileY,
        before,
        after: toUint8Array(this.surface.cloneTileData(tileX, tileY)),
      } satisfies TilePatch
    })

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
        new Uint8ClampedArray(data),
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
    for (const coord of this.surface.tilesForRect(rect)) {
      const key = tileKey(coord.tileX, coord.tileY)
      if (this.before.has(key))
        continue
      this.before.set(
        key,
        toUint8Array(this.surface.cloneTileData(coord.tileX, coord.tileY)),
      )
    }
  }
}

export function assertTilePatches(patch: StrokePatch): TilePatch[] {
  if (Array.isArray(patch.before))
    return patch.before
  throw new TypeError('Expected StrokePatch.before to contain TilePatch[]')
}

function toUint8Array(data: Uint8ClampedArray): Uint8Array {
  return new Uint8Array(data)
}

function parseTileKey(key: string): [number, number] {
  const [tileX, tileY] = key.split(',').map(Number)
  return [tileX ?? 0, tileY ?? 0]
}
