import type { StrokePatch, TiledSurface, TilePatch } from '@saier/core'
import type { SitePainterFilterCommand } from '~/types/painter-app'

export function isTiledSurfaceAccessBackend(
  surface: unknown,
): surface is { getSurface: (layerId: string) => TiledSurface } {
  return typeof surface === 'object'
    && surface !== null
    && 'getSurface' in surface
    && typeof surface.getSurface === 'function'
}

export function createLayerFilterPatch(
  layerId: string,
  surface: TiledSurface,
  command: SitePainterFilterCommand,
): StrokePatch | undefined {
  const tilePatches: TilePatch[] = []
  let rect = emptyRect()

  for (const tile of surface.allocatedTiles) {
    const before = tile.cloneData()
    const after = new Uint8ClampedArray(before)
    const changed = command === 'filter:invert'
      ? invertPixels(after)
      : grayscalePixels(after)

    if (!changed || samePixels(before, after))
      continue

    surface.writeTileData(tile.tileX, tile.tileY, after)
    rect = unionRects(rect, surface.tileRect(tile.tileX, tile.tileY))
    tilePatches.push({
      layerId,
      tileX: tile.tileX,
      tileY: tile.tileY,
      before: new Uint8Array(before),
      after: new Uint8Array(after),
    })
  }

  if (tilePatches.length === 0)
    return undefined

  return {
    layerId,
    rect,
    before: tilePatches,
    after: tilePatches,
  }
}

function emptyRect(): StrokePatch['rect'] {
  return { x: 0, y: 0, width: 0, height: 0 }
}

function grayscalePixels(pixels: Uint8ClampedArray): boolean {
  let changed = false
  for (let offset = 0; offset < pixels.length; offset += 4) {
    if (pixels[offset + 3] === 0)
      continue

    const gray = Math.round(
      pixels[offset]! * 0.299
      + pixels[offset + 1]! * 0.587
      + pixels[offset + 2]! * 0.114,
    )
    if (pixels[offset] === gray && pixels[offset + 1] === gray && pixels[offset + 2] === gray)
      continue

    pixels[offset] = gray
    pixels[offset + 1] = gray
    pixels[offset + 2] = gray
    changed = true
  }
  return changed
}

function invertPixels(pixels: Uint8ClampedArray): boolean {
  let changed = false
  for (let offset = 0; offset < pixels.length; offset += 4) {
    if (pixels[offset + 3] === 0)
      continue

    pixels[offset] = 255 - pixels[offset]!
    pixels[offset + 1] = 255 - pixels[offset + 1]!
    pixels[offset + 2] = 255 - pixels[offset + 2]!
    changed = true
  }
  return changed
}

function samePixels(a: Uint8ClampedArray, b: Uint8ClampedArray): boolean {
  if (a.length !== b.length)
    return false

  for (let index = 0; index < a.length; index++) {
    if (a[index] !== b[index])
      return false
  }
  return true
}

function unionRects(a: StrokePatch['rect'], b: StrokePatch['rect']): StrokePatch['rect'] {
  if (a.width <= 0 || a.height <= 0)
    return b.width <= 0 || b.height <= 0 ? emptyRect() : { ...b }
  if (b.width <= 0 || b.height <= 0)
    return { ...a }

  const x = Math.min(a.x, b.x)
  const y = Math.min(a.y, b.y)
  const right = Math.max(a.x + a.width, b.x + b.width)
  const bottom = Math.max(a.y + a.height, b.y + b.height)
  return { x, y, width: right - x, height: bottom - y }
}
