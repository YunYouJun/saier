import { TiledSurface } from '@saier/core'
import { describe, expect, it } from 'vitest'
import { createLayerFilterPatch } from './layerFilters'

describe('createLayerFilterPatch', () => {
  it('applies grayscale and invert only to visible pixels and records tile patches', () => {
    const surface = new TiledSurface({ width: 8, height: 8, tileSize: 4 })
    surface.writeRegion({ x: 0, y: 0, width: 2, height: 1 }, new Uint8ClampedArray([
      255,
      0,
      0,
      255,
      0,
      0,
      0,
      0,
    ]))

    const grayPatch = createLayerFilterPatch('layer-1', surface, 'filter:grayscale')
    expect(grayPatch).toBeDefined()
    expect(Array.isArray(grayPatch!.before)).toBe(true)
    const afterGray = surface.readRegion({ x: 0, y: 0, width: 2, height: 1 })
    expect(afterGray[0]).toBe(afterGray[1])
    expect(afterGray[1]).toBe(afterGray[2])
    expect(afterGray[3]).toBe(255)
    expect(afterGray[7]).toBe(0)

    const invertPatch = createLayerFilterPatch('layer-1', surface, 'filter:invert')
    expect(invertPatch).toBeDefined()
    const afterInvert = surface.readRegion({ x: 0, y: 0, width: 2, height: 1 })
    expect(afterInvert[0]).toBe(255 - afterGray[0]!)
    expect(afterInvert[3]).toBe(255)
    expect(afterInvert[7]).toBe(0)
  })

  it('returns undefined when layer has no allocated pixels', () => {
    const surface = new TiledSurface({ width: 8, height: 8, tileSize: 4 })
    expect(createLayerFilterPatch('layer-1', surface, 'filter:invert')).toBeUndefined()
  })
})
