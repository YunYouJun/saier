import type { DirtyRect, RGBA, SurfaceSampleRegionOptions } from '../types'
import type { SurfaceMemorySnapshot } from '../types/memory'
import { clampToSize, empty, isEmpty, union } from '../math'
import { sampleTiledSurfaceRegion } from './sampler'
import { Tile } from './Tile'

export interface TileCoord {
  tileX: number
  tileY: number
}

export interface TileDocOrigin {
  x: number
  y: number
}

export interface TiledSurfaceDirtySnapshot {
  rect: DirtyRect
  tiles: TileCoord[]
}

export interface TiledSurfaceOptions {
  width: number
  height: number
  tileSize?: number
}

export type TileVisitor = (tile: Tile | undefined, coord: TileCoord) => void

const DEFAULT_TILE_SIZE = 256
const TILE_COORD_BIAS = 0x400000
const TILE_COORD_STRIDE = 0x800000

/** Pack signed tile coordinates into an exact safe-integer Map/Set key without string allocation. */
export function packTileKey(tileX: number, tileY: number): number {
  return (tileY + TILE_COORD_BIAS) * TILE_COORD_STRIDE + (tileX + TILE_COORD_BIAS)
}

/** Unpack a numeric key produced by {@link packTileKey}. */
export function unpackTileKey(key: number): TileCoord {
  const xBiased = key % TILE_COORD_STRIDE
  const yBiased = (key - xBiased) / TILE_COORD_STRIDE
  return {
    tileX: xBiased - TILE_COORD_BIAS,
    tileY: yBiased - TILE_COORD_BIAS,
  }
}

export class TiledSurface {
  readonly width: number
  readonly height: number
  readonly tileSize: number

  private readonly tiles = new Map<number, Tile>()
  private readonly dirtyTiles = new Set<number>()
  private dirtyRect: DirtyRect = empty()

  constructor(options: TiledSurfaceOptions) {
    this.width = options.width
    this.height = options.height
    this.tileSize = options.tileSize ?? DEFAULT_TILE_SIZE

    if (this.width <= 0 || this.height <= 0)
      throw new Error('TiledSurface dimensions must be positive')
    if (this.tileSize <= 0)
      throw new Error('TiledSurface tileSize must be positive')
  }

  get allocatedTileCount(): number {
    return this.tiles.size
  }

  get allocatedTiles(): Tile[] {
    return [...this.tiles.values()]
  }

  get dirtyTileCount(): number {
    return this.dirtyTiles.size
  }

  docToTile(x: number, y: number): TileCoord {
    return {
      tileX: Math.floor(x / this.tileSize),
      tileY: Math.floor(y / this.tileSize),
    }
  }

  tileToDoc(tileX: number, tileY: number): TileDocOrigin {
    return {
      x: tileX * this.tileSize,
      y: tileY * this.tileSize,
    }
  }

  tilesForRect(rect: DirtyRect): TileCoord[] {
    const normalized = this.normalizeRect(rect)
    if (isEmpty(normalized))
      return []

    const minX = Math.floor(normalized.x / this.tileSize)
    const minY = Math.floor(normalized.y / this.tileSize)
    const maxX = Math.floor((normalized.x + normalized.width - 1) / this.tileSize)
    const maxY = Math.floor((normalized.y + normalized.height - 1) / this.tileSize)
    const coords: TileCoord[] = []

    for (let tileY = minY; tileY <= maxY; tileY++) {
      for (let tileX = minX; tileX <= maxX; tileX++)
        coords.push({ tileX, tileY })
    }

    return coords
  }

  /** Zero-allocation tile coordinate iterator for a document-space rectangle. */
  forEachTileCoordInRect(rect: DirtyRect, cb: (tileX: number, tileY: number) => void): void {
    const normalized = this.normalizeRect(rect)
    if (isEmpty(normalized))
      return

    const minX = Math.floor(normalized.x / this.tileSize)
    const minY = Math.floor(normalized.y / this.tileSize)
    const maxX = Math.floor((normalized.x + normalized.width - 1) / this.tileSize)
    const maxY = Math.floor((normalized.y + normalized.height - 1) / this.tileSize)

    for (let tileY = minY; tileY <= maxY; tileY++) {
      for (let tileX = minX; tileX <= maxX; tileX++)
        cb(tileX, tileY)
    }
  }

  forEachTileInRect(rect: DirtyRect, cb: TileVisitor): void {
    this.forEachTileCoordInRect(rect, (tileX, tileY) => {
      cb(this.getTile(tileX, tileY), { tileX, tileY })
    })
  }

  getTile(tileX: number, tileY: number): Tile | undefined {
    return this.tiles.get(packTileKey(tileX, tileY))
  }

  hasTile(tileX: number, tileY: number): boolean {
    return this.tiles.has(packTileKey(tileX, tileY))
  }

  ensureTile(tileX: number, tileY: number): Tile {
    const key = packTileKey(tileX, tileY)
    let tile = this.tiles.get(key)
    if (!tile) {
      tile = new Tile({ tileX, tileY, tileSize: this.tileSize })
      this.tiles.set(key, tile)
    }
    tile.ensureData()
    return tile
  }

  deleteTile(tileX: number, tileY: number): void {
    this.tiles.delete(packTileKey(tileX, tileY))
  }

  cloneTileData(tileX: number, tileY: number): Uint8ClampedArray {
    const tile = this.getTile(tileX, tileY)
    return tile ? tile.cloneData() : new Uint8ClampedArray(this.tileByteLength)
  }

  writeTileData(tileX: number, tileY: number, data: Uint8ClampedArray | Uint8Array): void {
    if (data.length !== this.tileByteLength) {
      throw new Error(
        `Tile data length ${data.length} does not match tileSize ${this.tileSize}`,
      )
    }

    if (isTransparent(data)) {
      this.deleteTile(tileX, tileY)
    }
    else {
      const tile = this.ensureTile(tileX, tileY)
      tile.ensureData().set(data)
      tile.markNonEmpty()
    }

    this.markDirty(this.tileRect(tileX, tileY))
  }

  readRegion(rect: DirtyRect): Uint8ClampedArray {
    const normalized = this.normalizeRect(rect)
    if (isEmpty(normalized))
      return new Uint8ClampedArray()

    const out = new Uint8ClampedArray(byteLengthForRect(normalized))

    this.copyRegion(normalized, (tile, source, target) => {
      if (!tile?.data)
        return
      for (let row = 0; row < source.height; row++) {
        const srcOffset = tileOffset(source.x, source.y + row, this.tileSize)
        const dstOffset = regionOffset(target.x, target.y + row, normalized.width)
        const widthBytes = source.width * 4
        out.set(tile.data.subarray(srcOffset, srcOffset + widthBytes), dstOffset)
      }
    })

    return out
  }

  sampleRegion(rect: DirtyRect, options: SurfaceSampleRegionOptions = {}): RGBA {
    const normalized = normalizeSampleRect(rect)
    if (isEmpty(normalized))
      return { r: 0, g: 0, b: 0, a: 0 }

    return sampleTiledSurfaceRegion(this, normalized, options)
  }

  writeRegion(rect: DirtyRect, data: Uint8ClampedArray): void {
    const normalized = this.normalizeRect(rect)
    if (isEmpty(normalized)) {
      if (data.length !== 0)
        throw new Error('Cannot write non-empty data into an empty region')
      return
    }
    if (data.length !== byteLengthForRect(normalized)) {
      throw new Error(
        `Region data length ${data.length} does not match rect ${normalized.width}x${normalized.height}`,
      )
    }

    this.copyRegion(normalized, (_tile, source, target, tileX, tileY) => {
      const tile = this.ensureTile(tileX, tileY)
      const tileData = tile.ensureData()
      for (let row = 0; row < source.height; row++) {
        const srcOffset = regionOffset(target.x, target.y + row, normalized.width)
        const dstOffset = tileOffset(source.x, source.y + row, this.tileSize)
        const widthBytes = source.width * 4
        tileData.set(data.subarray(srcOffset, srcOffset + widthBytes), dstOffset)
      }
      tile.invalidateVisibility()
    })

    this.markDirty(normalized)
  }

  markDirty(rect: DirtyRect): void {
    const normalized = this.normalizeRect(rect)
    if (isEmpty(normalized))
      return

    this.forEachTileCoordInRect(normalized, (tileX, tileY) => {
      this.dirtyTiles.add(packTileKey(tileX, tileY))
    })
    this.dirtyRect = union(this.dirtyRect, normalized)
  }

  flushDirty(): TiledSurfaceDirtySnapshot {
    const snapshot = {
      rect: { ...this.dirtyRect },
      tiles: [...this.dirtyTiles].map(unpackTileKey).sort(compareTileCoords),
    }

    this.dirtyTiles.clear()
    this.dirtyRect = empty()

    return snapshot
  }

  clear(): void {
    this.tiles.clear()
    this.dirtyTiles.clear()
    this.dirtyRect = empty()
  }

  getMemorySnapshot(id = 'tiled-surface'): SurfaceMemorySnapshot {
    const allocatedTileCount = this.allocatedTileCount
    const bytes = allocatedTileCount * this.tileByteLength

    return {
      source: 'tiled-surface',
      width: this.width,
      height: this.height,
      totalEstimatedBytes: bytes,
      entries: [
        {
          id: `${id}:allocated-tiles`,
          label: 'Allocated tile pixel buffers',
          bytes,
          kind: 'cpu',
          count: allocatedTileCount,
          metadata: {
            tileSize: this.tileSize,
          },
        },
      ],
      metadata: {
        allocatedTileCount,
        tileSize: this.tileSize,
      },
    }
  }

  tileRect(tileX: number, tileY: number): DirtyRect {
    const origin = this.tileToDoc(tileX, tileY)
    return clampToSize(
      { x: origin.x, y: origin.y, width: this.tileSize, height: this.tileSize },
      this.width,
      this.height,
    )
  }

  private get tileByteLength(): number {
    return this.tileSize * this.tileSize * 4
  }

  private normalizeRect(rect: DirtyRect): DirtyRect {
    if (isEmpty(rect))
      return empty()

    const x = Math.floor(rect.x)
    const y = Math.floor(rect.y)
    const right = Math.ceil(rect.x + rect.width)
    const bottom = Math.ceil(rect.y + rect.height)
    return clampToSize({ x, y, width: right - x, height: bottom - y }, this.width, this.height)
  }

  private copyRegion(
    rect: DirtyRect,
    cb: (
      tile: Tile | undefined,
      source: DirtyRect,
      target: DirtyRect,
      tileX: number,
      tileY: number,
    ) => void,
  ): void {
    this.forEachTileCoordInRect(rect, (tileX, tileY) => {
      const originX = tileX * this.tileSize
      const originY = tileY * this.tileSize
      const left = Math.max(rect.x, originX)
      const top = Math.max(rect.y, originY)
      const right = Math.min(rect.x + rect.width, originX + this.tileSize)
      const bottom = Math.min(rect.y + rect.height, originY + this.tileSize)
      const width = right - left
      const height = bottom - top

      cb(
        this.getTile(tileX, tileY),
        { x: left - originX, y: top - originY, width, height },
        { x: left - rect.x, y: top - rect.y, width, height },
        tileX,
        tileY,
      )
    })
  }
}

export function tileKey(tileX: number, tileY: number): string {
  return `${tileX},${tileY}`
}

function compareTileCoords(a: TileCoord, b: TileCoord): number {
  return a.tileY - b.tileY || a.tileX - b.tileX
}

function byteLengthForRect(rect: DirtyRect): number {
  return rect.width * rect.height * 4
}

function normalizeSampleRect(rect: DirtyRect): DirtyRect {
  if (isEmpty(rect))
    return empty()

  const x = Math.floor(rect.x)
  const y = Math.floor(rect.y)
  const right = Math.ceil(rect.x + rect.width)
  const bottom = Math.ceil(rect.y + rect.height)
  if (right <= x || bottom <= y)
    return empty()
  return { x, y, width: right - x, height: bottom - y }
}

function tileOffset(x: number, y: number, tileSize: number): number {
  return (y * tileSize + x) * 4
}

function regionOffset(x: number, y: number, regionWidth: number): number {
  return (y * regionWidth + x) * 4
}

function isTransparent(data: Uint8ClampedArray | Uint8Array): boolean {
  if ((data.byteOffset & 3) === 0 && (data.byteLength & 3) === 0) {
    const u32 = new Uint32Array(data.buffer, data.byteOffset, data.byteLength >>> 2)
    for (let i = 0; i < u32.length; i++) {
      if ((u32[i]! & 0xFF000000) !== 0)
        return false
    }
    return true
  }

  for (let i = 3; i < data.length; i += 4) {
    if (data[i] !== 0)
      return false
  }
  return true
}
