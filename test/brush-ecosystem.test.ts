import type { BrushMarketplaceCatalog, BrushPreset } from '@saier/core'
import { readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import { createBrushPackage, DEFAULT_BRUSH_PRESETS, serializeBrushPackage } from '@saier/core'
import { describe, expect, it } from 'vitest'
import { parseBrushPresetImportBytes } from '../site/app/utils/brushImport'
import { createBrushLibraryFile, parseBrushLibraryText, serializeBrushLibraryFile } from '../site/app/utils/brushLibrary'
import {
  createBuiltInOpenSourceCatalog,
  createOpenSourceBrushMarketplaceProvider,
} from '../site/app/utils/brushMarketplace'
import {
  embedBrushPackageInPng,
  extractBrushPackageFromPng,
  generateQrMatrix,
} from '../site/app/utils/brushShareCard'

// Minimal valid 1x1 transparent PNG (signature + IHDR + IDAT + IEND)
const MINIMAL_PNG = new Uint8Array([
  137,
  80,
  78,
  71,
  13,
  10,
  26,
  10,
  0,
  0,
  0,
  13,
  73,
  72,
  68,
  82,
  0,
  0,
  0,
  1,
  0,
  0,
  0,
  1,
  8,
  6,
  0,
  0,
  0,
  31,
  21,
  196,
  137,
  0,
  0,
  0,
  11,
  73,
  68,
  65,
  84,
  8,
  153,
  99,
  96,
  0,
  2,
  0,
  0,
  5,
  0,
  1,
  226,
  38,
  5,
  155,
  0,
  0,
  0,
  0,
  73,
  69,
  78,
  68,
  174,
  66,
  96,
  130,
])

describe('site brush share card, v2 library, & open-source marketplace', () => {
  it('embeds and extracts saier-brush-package tEXt chunks in PNG bytes', () => {
    const preset: BrushPreset = {
      ...DEFAULT_BRUSH_PRESETS[0]!,
      id: 'card-ink',
      name: 'Card Ink',
      custom: true,
      source: 'custom',
      roundness: 0.72,
      angleFollow: true,
      scatter: 0.35,
    }
    const pkgJson = serializeBrushPackage(createBrushPackage([preset], {
      name: 'Card Ink',
      author: { name: 'YunYou' },
      license: 'CC0-1.0',
    }))

    const cardPng = embedBrushPackageInPng(MINIMAL_PNG, pkgJson)
    const extracted = extractBrushPackageFromPng(cardPng)
    expect(extracted).toBe(pkgJson)

    // Importing the PNG card bytes via brushImport recovers the exact preset
    const imported = parseBrushPresetImportBytes(cardPng, { fileName: 'card-ink.png' })
    expect(imported.format).toBe('png-card')
    expect(imported.preset).toMatchObject({
      name: 'Card Ink',
      roundness: 0.72,
      angleFollow: true,
      scatter: 0.35,
      custom: true,
    })
  })

  it('generates valid QR matrix with finder patterns for share URLs', () => {
    const qr = generateQrMatrix('https://saier.yunle.fun/?brush=g-pen-crisp-ink')
    expect(qr.size).toBeGreaterThanOrEqual(21)
    expect(qr.modules.length).toBe(qr.size * qr.size)
    // Top-left finder pattern center (3,3) must be dark (1)
    expect(qr.modules[3 * qr.size + 3]).toBe(1)
    // Top-left finder outer ring (0,0) must be dark (1)
    expect(qr.modules[0]).toBe(1)
  })

  it('preserves v2 dynamics & attribution metadata in cloud brush library', () => {
    const preset: BrushPreset = {
      ...DEFAULT_BRUSH_PRESETS[0]!,
      id: 'v2-sync-brush',
      name: 'V2 Sync Brush',
      custom: true,
      source: 'remix',
      roundness: 0.65,
      angleFollow: true,
      scatter: 0.4,
      sizeJitter: 0.25,
      hueJitter: 0.1,
      license: 'CC-BY-4.0',
      author: { name: 'Artist', handle: '@artist' },
      remixedFrom: { presetId: 'pen', name: 'Pen', author: 'Saier' },
    }
    const file = createBrushLibraryFile([preset], 1796600000000)
    const parsed = parseBrushLibraryText(serializeBrushLibraryFile(file))
    expect(parsed?.presets[0]).toMatchObject({
      id: 'v2-sync-brush',
      source: 'remix',
      roundness: 0.65,
      angleFollow: true,
      scatter: 0.4,
      sizeJitter: 0.25,
      hueJitter: 0.1,
      license: 'CC-BY-4.0',
      author: { name: 'Artist', handle: '@artist' },
      remixedFrom: { presetId: 'pen', name: 'Pen', author: 'Saier' },
    })
  })

  it('provides 10 curated open-source brushes and supports filtering/lookup', async () => {
    const catalog = createBuiltInOpenSourceCatalog()
    expect(catalog.entries).toHaveLength(10)

    const provider = createOpenSourceBrushMarketplaceProvider()
    const all = await provider.listEntries()
    expect(all.length).toBeGreaterThanOrEqual(10)

    const fx = await provider.listEntries({ category: 'fx' })
    expect(fx.length).toBeGreaterThanOrEqual(2)

    const leaf = await provider.getEntry('botanical-leaf-canopy')
    expect(leaf?.package.assets?.tips?.length).toBe(1)

    const staticCatalog = JSON.parse(
      readFileSync(resolve('site/public/brushes/catalog.json'), 'utf8'),
    ) as BrushMarketplaceCatalog
    expect(staticCatalog.format).toBe('saier.brush-marketplace.v1')
    expect(staticCatalog.entries).toHaveLength(10)
  })
})
