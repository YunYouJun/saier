export interface TileOptions {
  tileX: number
  tileY: number
  tileSize: number
}

export type TileVisibilityState = 'unknown' | 'empty' | 'non-empty'

/**
 * A lazily allocated RGBA tile.
 *
 * `data === null` means the tile is fully transparent and has never been
 * written. The first write calls {@link ensureData}; this keeps large sparse
 * documents from paying memory for untouched regions.
 */
export class Tile {
  readonly tileX: number
  readonly tileY: number
  readonly tileSize: number
  data: Uint8ClampedArray | null = null
  private visibilityState: TileVisibilityState = 'empty'

  constructor(options: TileOptions) {
    this.tileX = options.tileX
    this.tileY = options.tileY
    this.tileSize = options.tileSize
  }

  get byteLength(): number {
    return this.tileSize * this.tileSize * 4
  }

  ensureData(): Uint8ClampedArray {
    this.data ??= new Uint8ClampedArray(this.byteLength)
    this.visibilityState = 'unknown'
    return this.data
  }

  /** Mark this tile as known to contain at least one pixel with alpha > 0. */
  markNonEmpty(): void {
    if (this.data)
      this.visibilityState = 'non-empty'
  }

  /** Force the next {@link hasVisiblePixels} call to re-scan pixel alpha. */
  invalidateVisibility(): void {
    this.visibilityState = this.data ? 'unknown' : 'empty'
  }

  cloneData(): Uint8ClampedArray {
    return this.data ? new Uint8ClampedArray(this.data) : new Uint8ClampedArray(this.byteLength)
  }

  /** Snapshot raw bytes with a single allocation (avoids `Uint8ClampedArray` → `Uint8Array` double copy). */
  cloneBytes(): Uint8Array {
    return this.data ? new Uint8Array(this.data) : new Uint8Array(this.byteLength)
  }

  hasVisiblePixels(): boolean {
    if (!this.data)
      return false
    if (this.visibilityState === 'non-empty')
      return true
    if (this.visibilityState === 'empty')
      return false

    const visible = bufferHasVisibleAlpha(this.data)
    this.visibilityState = visible ? 'non-empty' : 'empty'
    return visible
  }

  clear(): void {
    this.data = null
    this.visibilityState = 'empty'
  }
}

function bufferHasVisibleAlpha(data: Uint8ClampedArray): boolean {
  if ((data.byteOffset & 3) === 0 && (data.byteLength & 3) === 0) {
    const u32 = new Uint32Array(data.buffer, data.byteOffset, data.byteLength >>> 2)
    for (let i = 0; i < u32.length; i++) {
      if ((u32[i]! & 0xFF000000) !== 0)
        return true
    }
    return false
  }

  for (let i = 3; i < data.length; i += 4) {
    if (data[i] !== 0)
      return true
  }
  return false
}
