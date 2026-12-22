import type { BrushInputPoint, BrushPreset, BrushTip, PaperTexture } from '../src'
import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { afterEach, describe, expect, it } from 'vitest'
import {
  AbrParseError,
  assertTilePatches,
  classifySupportPlatform,
  clearCustomBrushTips,
  clearCustomPaperTextures,
  computeBrushPackageDigest,
  createBrushEngineFromPreset,
  createBrushPackage,
  createPressureCurve,
  createRemixPreset,
  decodeBrushSharePayload,
  DEFAULT_BRUSH_PRESETS,
  Document,
  encodeBrushSharePayload,
  extractAbrBrushTips,
  filterMarketplaceEntries,
  formatSupportPlatformName,
  inferBrushCapabilities,
  installBrushPackage,
  normalizeSupportLinks,
  PainterController,
  parseBrushPackage,
  rasterizeDab,
  registerCustomBrushTip,
  registerCustomPaperTexture,
  renderBrushPreview,
  resolveMarketplaceEntryMeta,
  sampleBrushTipAlpha,
  samplePaper,
  sanitizeExternalHttpsUrl,
  serializeBrushPackage,
  SimpleBrushEngine,
  SmudgeEngine,
  TiledSurface,
  TilePatchRecorder,
  toBrushPresetSummary,
} from '../src'

afterEach(() => {
  clearCustomBrushTips()
  clearCustomPaperTextures()
})

function buildSyntheticAbrV6(width: number, height: number, pixels: Uint8Array, packBits = false): Uint8Array {
  const rowTable = packBits ? new Uint8Array(height * 2) : new Uint8Array(0)
  const compressedRows: number[] = []
  if (packBits) {
    for (let y = 0; y < height; y++) {
      // Encode each row as literal run of `width` bytes: header = width - 1
      const rowLen = 1 + width
      rowTable[y * 2] = (rowLen >> 8) & 0xFF
      rowTable[y * 2 + 1] = rowLen & 0xFF
      compressedRows.push(width - 1)
      for (let x = 0; x < width; x++)
        compressedRows.push(pixels[y * width + x]!)
    }
  }
  const pixelPayload = packBits ? new Uint8Array(compressedRows) : pixels
  const headerOffset = 47
  const sampleSize = headerOffset + 19 + rowTable.length + pixelPayload.length
  const sampSectionSize = 4 + sampleSize
  const total = 4 + 12 + sampSectionSize
  const out = new Uint8Array(total)
  const view = new DataView(out.buffer)

  // Version 6, subversion 2
  view.setUint16(0, 6, false)
  view.setUint16(2, 2, false)
  // 8BIMsamp
  out.set([0x38, 0x42, 0x49, 0x4D, 0x73, 0x61, 0x6D, 0x70], 4)
  view.setUint32(12, sampSectionSize, false)
  // Sample length
  view.setUint32(16, sampleSize, false)
  const entryStart = 20
  const hdr = entryStart + headerOffset
  view.setInt32(hdr, 0, false) // top
  view.setInt32(hdr + 4, 0, false) // left
  view.setInt32(hdr + 8, height, false) // bottom
  view.setInt32(hdr + 12, width, false) // right
  view.setInt16(hdr + 16, 8, false) // depth
  out[hdr + 18] = packBits ? 1 : 0
  out.set(rowTable, hdr + 19)
  out.set(pixelPayload, hdr + 19 + rowTable.length)
  return out
}

describe('brush v2 engine, bitmap assets, packages & marketplace', () => {
  it('supports bilinear custom bitmap brush tips and roundness', () => {
    const tip: BrushTip = {
      id: 'test-diamond',
      name: 'Diamond',
      shape: 'bitmap',
      hardness: 0,
      width: 4,
      height: 4,
      alpha: new Uint8Array([
        0,
        0,
        0,
        0,
        0,
        255,
        255,
        0,
        0,
        255,
        255,
        0,
        0,
        0,
        0,
        0,
      ]),
      custom: true,
    }
    registerCustomBrushTip(tip)

    const center = sampleBrushTipAlpha({ tipId: 'test-diamond', x: 0, y: 0 })
    const outside = sampleBrushTipAlpha({ tipId: 'test-diamond', x: 0, y: 0.7, roundness: 0.4 })
    expect(center).toBeGreaterThan(0.95)
    expect(outside).toBe(0)

    const surface = new TiledSurface({ width: 64, height: 64, tileSize: 32 })
    rasterizeDab(surface, {
      x: 32,
      y: 32,
      radius: 10,
      opacity: 1,
      roundness: 0.5,
      rotation: Math.PI / 4,
      tipId: 'test-diamond',
      color: { r: 0, g: 0, b: 0, a: 1 },
    }, 'normal')
    const pxCenter = surface.readRegion({ x: 32, y: 32, width: 1, height: 1 })
    expect(pxCenter[3]).toBeGreaterThan(200)
  })

  it('supports custom tileable bitmap paper textures with scale', () => {
    const tex: PaperTexture = {
      id: 'checker-paper',
      name: 'Checker',
      seed: 1,
      scale: 1,
      contrast: 0.5,
      min: 0,
      width: 2,
      height: 2,
      alpha: new Uint8Array([255, 40, 40, 255]),
      custom: true,
    }
    registerCustomPaperTexture(tex)
    expect(samplePaper('checker-paper', 0, 0, 1)).toBeCloseTo(1, 2)
    expect(samplePaper('checker-paper', 1, 0, 1)).toBeCloseTo(40 / 255, 2)
  })

  it('produces deterministic scatter, jitter, angleFollow, and hueJitter', () => {
    const points: BrushInputPoint[] = [
      { x: 10, y: 10, pressure: 0.6, time: 0, hasPressure: true },
      { x: 90, y: 50, pressure: 0.9, time: 20, hasPressure: true },
    ]
    const options = {
      spacingRatio: 0.3,
      angleFollow: true,
      scatter: 0.8,
      sizeJitter: 0.4,
      opacityJitter: 0.3,
      angleJitter: 0.5,
      hueJitter: 0.25,
      seed: 12345,
    }

    const run = () => {
      const eng = new SimpleBrushEngine(options)
      eng.beginStroke({ color: { r: 0.8, g: 0.2, b: 0.2, a: 1 }, baseSize: 20 })
      return [...eng.addPoint(points[0]!), ...eng.addPoint(points[1]!), ...eng.endStroke()]
    }

    const first = run()
    const second = run()
    expect(first).toEqual(second)
    expect(first.length).toBeGreaterThan(3)
    expect(first.some(d => d.color.r !== first[0]!.color.r || d.color.g !== first[0]!.color.g)).toBe(true)
  })

  it('renders canonical S-curve previews deterministically for simple and smudge presets', () => {
    const pen = DEFAULT_BRUSH_PRESETS.find(p => p.id === 'pen')!
    const smudge = DEFAULT_BRUSH_PRESETS.find(p => p.id === 'watercolor')!
    const a = renderBrushPreview(pen, { width: 160, height: 48 })
    const b = renderBrushPreview(pen, { width: 160, height: 48 })
    expect(a.pixels).toEqual(b.pixels)
    expect(a.pixels.some((v, idx) => idx % 4 === 3 && v > 0)).toBe(true)

    const smudgePreview = renderBrushPreview(smudge, { width: 160, height: 48 })
    expect(smudgePreview.pixels.some((v, idx) => idx % 4 === 3 && v > 0)).toBe(true)
  })

  it('roundtrips .saierbrush packages, installs bitmap assets, and supports ?tryBrush payloads', () => {
    const tip: BrushTip = {
      id: 'leaf-pack-tip',
      name: 'Leaf Tip',
      shape: 'bitmap',
      hardness: 0,
      width: 4,
      height: 4,
      alpha: new Uint8Array(16).fill(200),
      custom: true,
    }
    const preset: BrushPreset = {
      id: 'leaf-brush',
      name: 'Leaf Brush',
      group: 'Nature',
      source: 'custom',
      custom: true,
      license: 'CC-BY-4.0',
      author: { name: 'Tester', handle: '@tester' },
      engine: 'simple',
      tipId: tip.id,
      size: 24,
      opacity: 0.9,
      spacing: 0.35,
      hardness: 0.1,
      roundness: 0.75,
      angleFollow: true,
      scatter: 0.6,
    }

    const pkg = createBrushPackage([preset], { tips: [tip] })
    const json = serializeBrushPackage(pkg)
    clearCustomBrushTips()

    const parsed = parseBrushPackage(json)
    expect(parsed.tips).toHaveLength(1)
    expect(parsed.presets[0]?.author?.name).toBe('Tester')

    const controller = new PainterController({ document: new Document({ width: 128, height: 128 }) })
    const installed = installBrushPackage(parsed, { controller, selectFirst: true })
    expect(installed.presets).toHaveLength(1)
    expect(controller.getState().brush.presetId).toBe(installed.presets[0]!.id)

    const sharePayload = encodeBrushSharePayload(pkg)
    const decoded = decodeBrushSharePayload(sharePayload)
    expect(decoded.presets[0]?.name).toBe('Leaf Brush')
    expect(decoded.tips[0]?.width).toBe(4)

    // Verify engine works with installed preset + tip
    const eng = createBrushEngineFromPreset(installed.presets[0]!)
    eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 24 })
    expect(eng.addPoint({ x: 20, y: 20, pressure: 0.8, time: 0 })).toHaveLength(1)

    // Preserve binaryMode (both true and false) & SAI2 wet-mix fields across web parse/serialize roundtrip.
    for (const binFlag of [true, false]) {
      const binJson = serializeBrushPackage(createBrushPackage([{
        ...preset,
        id: 'custom-binary-roundtrip',
        binaryMode: binFlag,
        keepOpacity: true,
        blending: 0.72,
        pressureBlending: 0.45,
      }]))
      const reparsed = parseBrushPackage(binJson)
      expect(reparsed.presets[0]?.binaryMode).toBe(binFlag)
      expect(reparsed.presets[0]?.keepOpacity).toBe(true)
      expect(reparsed.presets[0]?.blending).toBeCloseTo(0.72, 4)
      expect(reparsed.presets[0]?.pressureBlending).toBeCloseTo(0.45, 4)
    }
  })

  it('extracts uncompressed and PackBits RLE 8-bit grayscale tips from Photoshop .abr v6', () => {
    const rawPixels = new Uint8Array([
      0,
      128,
      255,
      128,
      255,
      128,
      255,
      128,
      0,
    ])
    const uncompressed = buildSyntheticAbrV6(3, 3, rawPixels, false)
    const res1 = extractAbrBrushTips(uncompressed)
    expect(res1.tips).toHaveLength(1)
    expect(res1.tips[0]!.alpha).toEqual(rawPixels)

    const packbits = buildSyntheticAbrV6(3, 3, rawPixels, true)
    const res2 = extractAbrBrushTips(packbits)
    expect(res2.tips).toHaveLength(1)
    expect(res2.tips[0]!.alpha).toEqual(rawPixels)

    expect(() => extractAbrBrushTips(new Uint8Array([0, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]))).toThrow(AbrParseError)
  })

  it('filters marketplace entries and tracks Remix provenance', () => {
    const base = DEFAULT_BRUSH_PRESETS[0]!
    const pkg = createBrushPackage([base], { author: { name: 'Origin' }, license: 'CC-BY-4.0' })
    const remix = createRemixPreset({ ...base, author: { name: 'Origin' } }, {
      author: { name: 'Remixer' },
      packageHash: pkg.integrity?.digest,
    })

    expect(remix.source).toBe('remix')
    expect(remix.custom).toBe(true)
    expect(remix.remixedFrom).toEqual({
      presetId: base.id,
      name: base.name,
      author: 'Origin',
      packageHash: pkg.integrity?.digest,
    })

    const filtered = filterMarketplaceEntries([
      {
        slug: 'a',
        name: 'Ink Pen',
        description: 'Crisp lineart',
        category: 'lineart',
        tags: ['ink'],
        author: { name: 'Origin' },
        license: 'CC0-1.0',
        downloads: 100,
        likes: 10,
        createdAt: 1,
        updatedAt: 2,
        package: pkg,
      },
      {
        slug: 'b',
        name: 'Soft Cloud',
        description: 'Airy spray',
        category: 'fx',
        tags: ['cloud'],
        author: { name: 'Other' },
        license: 'CC-BY-4.0',
        downloads: 10,
        likes: 1,
        createdAt: 1,
        updatedAt: 3,
        package: pkg,
      },
    ], { category: 'lineart', query: 'crisp' })

    expect(filtered.map(e => e.slug)).toEqual(['a'])
  })

  it('evaluates tilt/azimuth dynamics deterministically and preserves zero-tilt compatibility', () => {
    const pencil = DEFAULT_BRUSH_PRESETS.find(p => p.id === 'pencil')!
    expect(pencil.tiltSize).toBeGreaterThan(0)
    expect(inferBrushCapabilities(pencil)).toContain('tilt-dynamics')

    const tiltedDabs = (() => {
      const eng = createBrushEngineFromPreset(pencil)
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
      return [
        ...eng.addPoint({ x: 20, y: 20, pressure: 0.6, tiltX: 60, tiltY: 0, time: 0 }),
        ...eng.addPoint({ x: 80, y: 20, pressure: 0.6, tiltX: 60, tiltY: 0, time: 16 }),
        ...eng.endStroke(),
      ]
    })()

    const uprightDabs = (() => {
      const eng = createBrushEngineFromPreset(pencil)
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
      return [
        ...eng.addPoint({ x: 20, y: 20, pressure: 0.6, time: 0 }),
        ...eng.addPoint({ x: 80, y: 20, pressure: 0.6, time: 16 }),
        ...eng.endStroke(),
      ]
    })()

    const uprightNoTiltOptions = (() => {
      const eng = createBrushEngineFromPreset({
        ...pencil,
        tiltSize: 0,
        tiltRoundness: 0,
        tiltAngleFollow: 0,
        tiltScatter: 0,
        tiltTextureDensity: 0,
      })
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
      return [
        ...eng.addPoint({ x: 20, y: 20, pressure: 0.6, time: 0 }),
        ...eng.addPoint({ x: 80, y: 20, pressure: 0.6, time: 16 }),
        ...eng.endStroke(),
      ]
    })()

    expect(uprightDabs).toEqual(uprightNoTiltOptions)
    expect(tiltedDabs[0]!.radius).toBeGreaterThan(uprightDabs[0]!.radius)
    expect(tiltedDabs[0]!.roundness ?? 1).toBeLessThan(uprightDabs[0]!.roundness ?? 1)
    expect(Math.abs(tiltedDabs[0]!.rotation ?? 1)).toBeLessThan(0.05)

    // Vertical tilt rotates azimuth by +PI/2.
    const vertEng = createBrushEngineFromPreset(pencil)
    vertEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const vertStart = vertEng.addPoint({ x: 20, y: 20, pressure: 0.6, tiltX: 0, tiltY: 60, time: 0 })[0]!
    expect(Math.abs((vertStart.rotation ?? 0) - Math.PI / 2)).toBeLessThan(0.05)

    // Package roundtrip preserves tilt dynamics fields.
    const pkg = createBrushPackage([pencil])
    const parsed = parseBrushPackage(serializeBrushPackage(pkg))
    expect(parsed.presets[0]?.tiltSize).toBe(pencil.tiltSize)
    expect(parsed.presets[0]?.tiltRoundness).toBe(pencil.tiltRoundness)
    expect(parsed.presets[0]?.tiltAngleFollow).toBe(pencil.tiltAngleFollow)
    expect(parsed.presets[0]?.tiltScatter).toBe(pencil.tiltScatter)
    expect(parsed.presets[0]?.tiltTextureDensity).toBe(pencil.tiltTextureDensity)

    // Spherical planar projection (70 deg, 30 deg -> ~11.87 deg).
    const diagEng = createBrushEngineFromPreset({ ...pencil, angleFollow: false })
    diagEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const diagDab = diagEng.addPoint({ x: 20, y: 20, pressure: 0.6, tiltX: 70, tiltY: 30, time: 0 })[0]!
    expect(Math.abs((diagDab.rotation ?? 0) * 180 / Math.PI - 11.87)).toBeLessThan(0.25)

    // Continuous azimuth follow across +/-pi wrap for marker (partial follow 0.9).
    const marker = DEFAULT_BRUSH_PRESETS.find(p => p.id === 'marker')!
    const markerEng = createBrushEngineFromPreset(marker)
    markerEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const wrapDabs = [
      ...markerEng.addPoint({ x: 20, y: 50, pressure: 0.8, tiltX: -72, tiltY: 2, time: 0 }),
      ...markerEng.addPoint({ x: 35, y: 50, pressure: 0.8, tiltX: -72, tiltY: 0.5, time: 8 }),
      ...markerEng.addPoint({ x: 50, y: 50, pressure: 0.8, tiltX: -72, tiltY: -2, time: 16 }),
      ...markerEng.endStroke(),
    ]
    for (let i = 1; i < wrapDabs.length; i++) {
      const diff = (wrapDabs[i]!.rotation ?? 0) - (wrapDabs[i - 1]!.rotation ?? 0)
      const wrapped = (((diff + Math.PI) % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2) - Math.PI
      expect(Math.abs(wrapped)).toBeLessThan(0.15)
    }

    // 360-degree loop at fixed tilt does not wind up partial azimuth blend.
    const loopEng = createBrushEngineFromPreset({
      ...pencil,
      angleFollow: true,
      tiltAngleFollow: 0.5,
      scatter: 0,
      tiltScatter: 0,
    })
    loopEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
    const loopDabs = []
    for (let i = 0; i <= 24; i++) {
      const theta = (i / 24) * Math.PI * 2
      loopDabs.push(...loopEng.addPoint({
        x: 100 + Math.cos(theta) * 40,
        y: 100 + Math.sin(theta) * 40,
        pressure: 0.7,
        tiltX: 54,
        tiltY: 0,
        time: i * 8,
      }))
    }
    loopDabs.push(...loopEng.endStroke())
    const rotDiff = (loopDabs.at(-1)!.rotation ?? 0) - (loopDabs[1]!.rotation ?? 0)
    const wrappedLoopDiff = (((rotDiff + Math.PI) % (Math.PI * 2)) + Math.PI * 2) % (Math.PI * 2) - Math.PI
    expect(Math.abs(wrappedLoopDiff)).toBeLessThan(0.25)

    // Flattening does not thicken narrow roundness=0.05 tips.
    const narrowEng = createBrushEngineFromPreset({ ...pencil, roundness: 0.05 })
    narrowEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const narrowDab = narrowEng.addPoint({ x: 20, y: 20, pressure: 0.5, tiltX: 70, tiltY: 0, time: 0 })[0]!
    expect(narrowDab.roundness ?? 1).toBeLessThanOrEqual(0.05 + 1e-6)

    // SmudgeEngine.prepareDab preserves tilt-modulated paperTextureStrength.
    const wet = DEFAULT_BRUSH_PRESETS.find(p => p.id === 'watercolor')!
    const smudge = new SmudgeEngine({
      paperTextureId: wet.paperTextureId,
      paperTextureStrength: 0.4,
      tiltTextureDensity: 0.8,
      smudge: 0.65,
      colorAmount: 0.35,
    })
    smudge.beginStroke({ color: { r: 0.2, g: 0.3, b: 0.8, a: 1 }, baseSize: 24 })
    const rawWetDab = smudge.addPoint({ x: 40, y: 40, pressure: 0.25, tiltX: 70, tiltY: 0, time: 0 })[0]!
    expect(rawWetDab.paperTextureStrength).toBeGreaterThan(0.4)
    const prepared = smudge.prepareDab(rawWetDab, { r: 0, g: 0, b: 0, a: 0 })
    expect(prepared.paperTextureStrength).toBeCloseTo(rawWetDab.paperTextureStrength ?? 0, 5)

    // Non-tilt engines (airbrush, calligraphy) do not falsely advertise tilt-dynamics.
    const airbrush = DEFAULT_BRUSH_PRESETS.find(p => p.id === 'airbrush')!
    expect(inferBrushCapabilities({ ...airbrush, tiltSize: 0.8 })).not.toContain('tilt-dynamics')
  })

  it('roundtrips pigmentMix and pigmentLuminancePreserve in .saierbrush without injecting defaults for legacy presets', () => {
    const pigmentJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'pigment-pack',
      name: 'Pigment Pack',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'pigment-oil',
          name: 'Pigment Oil',
          engine: 'simple',
          tipId: 'round-soft',
          size: 24,
          opacity: 0.9,
          spacing: 0.2,
          hardness: 0.4,
          pigmentMix: 1,
          pigmentLuminancePreserve: 0.3,
        },
        {
          id: 'pigment-clamped',
          name: 'Pigment Clamped',
          engine: 'simple',
          tipId: 'round-soft',
          size: 24,
          opacity: 0.9,
          spacing: 0.2,
          hardness: 0.4,
          pigmentMix: 1.8,
          pigmentLuminancePreserve: -0.4,
        },
      ],
    })

    const parsed = parseBrushPackage(pigmentJson)
    expect(parsed.presets[0]).toMatchObject({
      pigmentMix: 1,
      pigmentLuminancePreserve: 0.3,
    })
    expect(parsed.presets[1]).toMatchObject({
      pigmentMix: 1,
      pigmentLuminancePreserve: 0,
    })

    const reserialized = serializeBrushPackage(parsed.pkg)
    const reparsed = parseBrushPackage(reserialized)
    expect(reparsed.presets[0]).toMatchObject({
      pigmentMix: 1,
      pigmentLuminancePreserve: 0.3,
    })
    expect(reparsed.presets[1]).toMatchObject({
      pigmentMix: 1,
      pigmentLuminancePreserve: 0,
    })

    // Legacy package without pigment fields should not have extra defaults injected
    const legacyJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'legacy-pack',
      name: 'Legacy Pack',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'legacy-pen',
          name: 'Legacy Pen',
          engine: 'simple',
          tipId: 'round-hard',
          size: 10,
          opacity: 1,
          spacing: 0.22,
          hardness: 0,
        },
      ],
    })

    const parsedLegacy = parseBrushPackage(legacyJson)
    const legacyPreset = parsedLegacy.presets[0]!
    expect('pigmentMix' in legacyPreset).toBe(false)
    expect('pigmentLuminancePreserve' in legacyPreset).toBe(false)

    const reserializedLegacy = serializeBrushPackage(parsedLegacy.pkg)
    expect(reserializedLegacy).not.toContain('pigmentMix')
    expect(reserializedLegacy).not.toContain('pigmentLuminancePreserve')
  })

  it('creates, serializes, parses, and clamps water/impasto fields in .saierbrush without injecting defaults for legacy presets', () => {
    const preset: BrushPreset = {
      id: 'wet-impasto',
      name: 'Wet Impasto',
      engine: 'simple',
      tipId: 'round-soft',
      size: 28,
      opacity: 0.85,
      spacing: 0.2,
      hardness: 0.5,
      waterAmount: 0.7,
      waterDiffusion: 0.55,
      granulation: 0.35,
      backrunStrength: 0.45,
      impastoDepth: 0.6,
      impastoGloss: 0.25,
    }

    const pkg = createBrushPackage([preset])
    expect(pkg.presets[0]?.capabilities).toContain('water-diffusion')
    expect(pkg.presets[0]?.capabilities).toContain('impasto')

    const parsedFromPkg = parseBrushPackage(serializeBrushPackage(pkg))
    expect(parsedFromPkg.presets[0]).toMatchObject({
      waterAmount: 0.7,
      waterDiffusion: 0.55,
      granulation: 0.35,
      backrunStrength: 0.45,
      impastoDepth: 0.6,
      impastoGloss: 0.25,
    })
    expect(parsedFromPkg.presets[0]?.capabilities).toContain('water-diffusion')
    expect(parsedFromPkg.presets[0]?.capabilities).toContain('impasto')

    const clampedJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'm9-clamped-pack',
      name: 'M9 Clamped Pack',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'm9-clamped',
          name: 'M9 Clamped',
          engine: 'simple',
          tipId: 'round-soft',
          size: 24,
          opacity: 0.9,
          spacing: 0.2,
          hardness: 0.4,
          waterAmount: 1.5,
          waterDiffusion: -0.2,
          granulation: 2.1,
          backrunStrength: -0.05,
          impastoDepth: 1.3,
          impastoGloss: -1,
        },
      ],
    })

    const parsedClamped = parseBrushPackage(clampedJson)
    expect(parsedClamped.presets[0]).toMatchObject({
      waterAmount: 1,
      waterDiffusion: 0,
      granulation: 1,
      backrunStrength: 0,
      impastoDepth: 1,
      impastoGloss: 0,
    })

    const reparsedClamped = parseBrushPackage(serializeBrushPackage(parsedClamped.pkg))
    expect(reparsedClamped.presets[0]).toMatchObject({
      waterAmount: 1,
      waterDiffusion: 0,
      granulation: 1,
      backrunStrength: 0,
      impastoDepth: 1,
      impastoGloss: 0,
    })

    const legacyJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'm9-legacy-pack',
      name: 'M9 Legacy Pack',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'm9-legacy-pen',
          name: 'M9 Legacy Pen',
          engine: 'simple',
          tipId: 'round-hard',
          size: 10,
          opacity: 1,
          spacing: 0.22,
          hardness: 0,
        },
      ],
    })

    const parsedLegacy = parseBrushPackage(legacyJson)
    const legacyPreset = parsedLegacy.presets[0]!
    expect('waterAmount' in legacyPreset).toBe(false)
    expect('waterDiffusion' in legacyPreset).toBe(false)
    expect('granulation' in legacyPreset).toBe(false)
    expect('backrunStrength' in legacyPreset).toBe(false)
    expect('impastoDepth' in legacyPreset).toBe(false)
    expect('impastoGloss' in legacyPreset).toBe(false)

    const reserializedLegacy = serializeBrushPackage(parsedLegacy.pkg)
    expect(reserializedLegacy).not.toContain('waterAmount')
    expect(reserializedLegacy).not.toContain('waterDiffusion')
    expect(reserializedLegacy).not.toContain('granulation')
    expect(reserializedLegacy).not.toContain('backrunStrength')
    expect(reserializedLegacy).not.toContain('impastoDepth')
    expect(reserializedLegacy).not.toContain('impastoGloss')
  })

  it('roundtrips, clamps, and embeds custom bitmap dualTipId assets for M9-03 color dynamics & dual brush in .saierbrush', () => {
    const dualTip: BrushTip = {
      id: 'dual-grain-tip',
      name: 'Dual Grain Tip',
      shape: 'bitmap',
      hardness: 0,
      width: 4,
      height: 4,
      alpha: new Uint8Array(16).fill(180),
      custom: true,
    }
    const preset: BrushPreset = {
      id: 'color-dual-brush',
      name: 'Color Dual Brush',
      engine: 'simple',
      tipId: 'round-soft',
      size: 26,
      opacity: 0.9,
      spacing: 0.25,
      hardness: 0.4,
      fgBgJitter: 0.35,
      colorPressureShift: -0.6,
      colorVelocityShift: 0.45,
      dualTipId: dualTip.id,
      dualTipScale: 1.75,
      dualTipScatter: 0.9,
      dualTipRotation: 1.25,
      dualTipStrength: 0.7,
      dualTipBlend: 'subtract',
    }

    const pkg = createBrushPackage([preset], { tips: [dualTip] })
    expect(pkg.presets[0]?.capabilities).toContain('color-jitter')
    expect(pkg.presets[0]?.capabilities).toContain('dual-brush')
    expect(pkg.assets?.tips?.map(t => t.id)).toEqual(['dual-grain-tip'])

    const json = serializeBrushPackage(pkg)
    clearCustomBrushTips()

    const parsed = parseBrushPackage(json)
    expect(parsed.tips).toHaveLength(1)
    expect(parsed.tips[0]?.id).toBe('dual-grain-tip')
    expect(parsed.presets[0]).toMatchObject({
      fgBgJitter: 0.35,
      colorPressureShift: -0.6,
      colorVelocityShift: 0.45,
      dualTipId: 'dual-grain-tip',
      dualTipScale: 1.75,
      dualTipScatter: 0.9,
      dualTipRotation: 1.25,
      dualTipStrength: 0.7,
      dualTipBlend: 'subtract',
    })

    const clampedJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'm9-03-clamped-pack',
      name: 'M9-03 Clamped Pack',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'm9-03-clamped',
          name: 'M9-03 Clamped',
          engine: 'simple',
          tipId: 'round-soft',
          size: 24,
          opacity: 0.9,
          spacing: 0.2,
          hardness: 0.4,
          fgBgJitter: 1.8,
          colorPressureShift: -2.5,
          colorVelocityShift: 3.2,
          dualTipId: '  dual-grain-tip  ',
          dualTipScale: 0.01,
          dualTipScatter: 5.5,
          dualTipRotation: -2.1,
          dualTipStrength: 1.4,
          dualTipBlend: 'invalid-blend',
        },
        {
          id: 'm9-03-clamped-upper',
          name: 'M9-03 Clamped Upper',
          engine: 'simple',
          tipId: 'round-soft',
          size: 24,
          opacity: 0.9,
          spacing: 0.2,
          hardness: 0.4,
          fgBgJitter: -0.3,
          colorPressureShift: 2.5,
          colorVelocityShift: -3.2,
          dualTipId: '   ',
          dualTipScale: 9,
          dualTipScatter: -1,
          dualTipStrength: -0.5,
          dualTipBlend: 'min',
        },
      ],
    })

    const parsedClamped = parseBrushPackage(clampedJson)
    expect(parsedClamped.presets[0]).toMatchObject({
      fgBgJitter: 1,
      colorPressureShift: -1,
      colorVelocityShift: 1,
      dualTipId: 'dual-grain-tip',
      dualTipScale: 0.1,
      dualTipScatter: 2,
      dualTipRotation: -2.1,
      dualTipStrength: 1,
    })
    expect('dualTipBlend' in parsedClamped.presets[0]!).toBe(false)

    expect(parsedClamped.presets[1]).toMatchObject({
      fgBgJitter: 0,
      colorPressureShift: 1,
      colorVelocityShift: -1,
      dualTipScale: 4,
      dualTipScatter: 0,
      dualTipStrength: 0,
      dualTipBlend: 'min',
    })
    expect('dualTipId' in parsedClamped.presets[1]!).toBe(false)
  })

  it('clamps hue/saturation/lightness jitter and roundtrips lossless 64-bit seedHex in .saierbrush', () => {
    const seededPreset: BrushPreset = {
      id: 'seeded-64bit',
      name: 'Seeded 64-bit',
      engine: 'simple',
      tipId: 'round-soft',
      size: 20,
      opacity: 0.9,
      spacing: 0.25,
      hardness: 0.4,
      seedHex: '9e3779b97f4a7c15',
    }
    const pkg = createBrushPackage([seededPreset])
    const parsed = parseBrushPackage(serializeBrushPackage(pkg))
    expect(parsed.presets[0]?.seedHex).toBe('9e3779b97f4a7c15')
    expect(parsed.presets[0]?.seed).toBe(0x7F4A7C15)

    const clampedJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'hsl-seed-clamped',
      name: 'HSL Seed Clamped',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'hsl-clamped',
          name: 'HSL Clamped',
          engine: 'simple',
          tipId: 'round-soft',
          size: 16,
          opacity: 1,
          spacing: 0.2,
          hardness: 0.5,
          hueJitter: 2,
          saturationJitter: -0.5,
          lightnessJitter: 3,
          seed: 1,
          seedHex: '9E3779B97F4A7C15',
        },
        {
          id: 'hsl-negative-seed',
          name: 'HSL Negative Seed',
          engine: 'simple',
          tipId: 'round-soft',
          size: 16,
          opacity: 1,
          spacing: 0.2,
          hardness: 0.5,
          hueJitter: -1,
          saturationJitter: 1.5,
          lightnessJitter: -0.2,
          seed: -42,
          seedHex: 'invalid-hex',
        },
        {
          id: 'numeric-seed-overflow',
          name: 'Numeric Seed Overflow',
          engine: 'simple',
          tipId: 'round-soft',
          size: 16,
          opacity: 1,
          spacing: 0.2,
          hardness: 0.5,
          seed: 1e20,
        },
      ],
    })

    const parsedClamped = parseBrushPackage(clampedJson)
    expect(parsedClamped.presets[0]).toMatchObject({
      hueJitter: 1,
      saturationJitter: 0,
      lightnessJitter: 1,
      seed: 0x7F4A7C15,
      seedHex: '9e3779b97f4a7c15',
    })
    expect(parsedClamped.presets[1]).toMatchObject({
      hueJitter: 0,
      saturationJitter: 1,
      lightnessJitter: 0,
      seed: 0,
    })
    expect('seedHex' in parsedClamped.presets[1]!).toBe(false)
    expect(parsedClamped.presets[2]).toMatchObject({
      seed: 0xFFFFFFFF,
    })
  })

  it('preserves native sortOrder, toolHint, icon, and binaryMode across .saierbrush round trips and summaries', () => {
    const nativePreset: BrushPreset = {
      id: 'native-wc-1',
      name: 'Native Watercolor',
      icon: 'watercolor',
      group: 'SAI2 Pack',
      sortOrder: -2,
      toolHint: '  WaterColor  ',
      binaryMode: false,
      engine: 'simple',
      tipId: 'round-soft',
      size: 24,
      opacity: 0.85,
      spacing: 0.14,
      hardness: 0.35,
    }

    const pkg = createBrushPackage([nativePreset])
    const serialized = serializeBrushPackage(pkg)
    const parsed = parseBrushPackage(serialized)
    expect(parsed.presets[0]).toMatchObject({
      icon: 'watercolor',
      group: 'SAI2 Pack',
      sortOrder: -2,
      toolHint: 'watercolor',
      binaryMode: false,
    })

    const summary = toBrushPresetSummary(parsed.presets[0]!)
    expect(summary).toMatchObject({
      icon: 'watercolor',
      group: 'SAI2 Pack',
      sortOrder: -2,
      toolHint: 'watercolor',
    })

    const reshared = parseBrushPackage(serializeBrushPackage(createBrushPackage(parsed.presets)))
    expect(reshared.presets[0]?.sortOrder).toBe(-2)
    expect(reshared.presets[0]?.toolHint).toBe('watercolor')
    expect(reshared.presets[0]?.icon).toBe('watercolor')

    const clampedJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'native-meta-edge',
      name: 'Native Meta Edge',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'meta-clamped',
          name: 'Meta Clamped',
          engine: 'simple',
          tipId: 'round-soft',
          size: 16,
          opacity: 1,
          spacing: 0.2,
          hardness: 0.5,
          sortOrder: 1e20,
          toolHint: '   ',
        },
        {
          id: 'meta-zero',
          name: 'Meta Zero',
          engine: 'simple',
          tipId: 'round-soft',
          size: 16,
          opacity: 1,
          spacing: 0.2,
          hardness: 0.5,
          sortOrder: -0,
        },
      ],
    })
    const parsedEdge = parseBrushPackage(clampedJson)
    expect(parsedEdge.presets[0]?.sortOrder).toBe(2147483647)
    expect('toolHint' in parsedEdge.presets[0]!).toBe(false)
    expect(Object.is(parsedEdge.presets[1]?.sortOrder, 0)).toBe(true)
  })

  it('imports Studio Blur packages on the web using smudge engine while preserving blur toolHint', () => {
    const newAndLegacyBlurPkg = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'studio-blur-compat',
      name: 'Studio Blur Compat',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'studio-blur-v2',
          name: 'SAI2 Blur',
          engine: 'smudge',
          toolHint: 'blur',
          tipId: 'round-soft',
          size: 28,
          opacity: 0.72,
          spacing: 0.12,
          hardness: 0.25,
          colorAmount: 1,
        },
        {
          id: 'studio-blur-legacy',
          name: 'SAI2 Blur Legacy',
          engine: 'blur',
          tipId: 'round-soft',
          size: 24,
          opacity: 0.7,
          spacing: 0.12,
          hardness: 0.25,
        },
      ],
    })

    const parsed = parseBrushPackage(newAndLegacyBlurPkg)
    const controller = new PainterController({ document: new Document({ width: 64, height: 64 }) })
    const installed = installBrushPackage(parsed, { controller, selectFirst: true })
    expect(installed.presets).toHaveLength(2)

    for (const preset of installed.presets) {
      expect(preset.engine).toBe('smudge')
      expect(preset.toolHint).toBe('blur')
      expect(toBrushPresetSummary(preset).engineAvailable).toBe(true)
      const engine = createBrushEngineFromPreset(preset)
      expect(engine).toBeInstanceOf(SmudgeEngine)

      engine.beginStroke({
        color: { r: 0.1, g: 0.2, b: 0.9, a: 1 },
        baseSize: preset.size,
      })
      const dabs = engine.addPoint({ x: 16, y: 16, pressure: 0.9, time: 0 })
      const dab = dabs[0]
      expect(dab).toBeDefined()
      const mixed = (engine as SmudgeEngine).prepareDab(dab!, { r: 0.9, g: 0.8, b: 0.1, a: 1 })
      // Blur fallback has colorAmount=0, so it blends sampled canvas yellow rather than painting foreground blue.
      expect(mixed.color.r).toBeGreaterThan(0.75)
      expect(mixed.color.b).toBeLessThan(0.25)
    }
  })

  it('signals binary-mode capability and renders crisp 0/255 alpha without AA fringes when binaryMode is true', () => {
    const pkgJson = JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'web-binary-parity',
      name: 'Web Binary Parity',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'bin-pen',
          name: 'Pixel Binary',
          engine: 'simple',
          tipId: 'round-hard',
          size: 16,
          opacity: 1,
          spacing: 0.25,
          hardness: 0.75,
          binaryMode: true,
        },
        {
          id: 'aa-pen',
          name: 'Soft AA',
          engine: 'simple',
          tipId: 'round-hard',
          size: 16,
          opacity: 1,
          spacing: 0.25,
          hardness: 0.75,
          binaryMode: false,
        },
      ],
    })

    const parsed = parseBrushPackage(pkgJson)
    const binPreset = parsed.presets[0]!
    const softPreset = parsed.presets[1]!
    expect(binPreset.capabilities).toContain('binary-mode')
    expect(softPreset.capabilities).not.toContain('binary-mode')

    const binSummary = toBrushPresetSummary(binPreset)
    expect(binSummary.binaryMode).toBe(true)
    expect(binSummary.capabilities).toContain('binary-mode')

    const renderAlphaProfile = (preset: BrushPreset) => {
      const surface = new TiledSurface({ width: 48, height: 48 })
      const engine = createBrushEngineFromPreset(preset)
      engine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
      const dabs = [
        ...engine.addPoint({ x: 24, y: 24, pressure: 1, time: 0 }),
        ...engine.endStroke(),
      ]
      expect(dabs.length).toBeGreaterThan(0)
      for (const dab of dabs)
        rasterizeDab(surface, dab, 'normal')
      const rgba = surface.readRegion({ x: 0, y: 0, width: 48, height: 48 })
      let opaque = 0
      let partial = 0
      for (let i = 3; i < rgba.length; i += 4) {
        const a = rgba[i]!
        if (a === 255)
          opaque++
        else if (a > 0)
          partial++
      }
      return { opaque, partial }
    }

    const binProfile = renderAlphaProfile(binPreset)
    const softProfile = renderAlphaProfile(softPreset)
    expect(binProfile.opaque).toBeGreaterThan(0)
    expect(binProfile.partial).toBe(0)
    expect(softProfile.partial).toBeGreaterThan(0)
  })

  it('snaps 1 px binary dabs, preserves sizeCurve gamma, and applies blending fallback on web smudge brushes', () => {
    // 1. 1 px binary dabs snap to exactly one document pixel at floor(x), floor(y).
    for (const [cx, cy] of [[4, 4], [4, 4.5]] as const) {
      const surface = new TiledSurface({ width: 16, height: 16 })
      rasterizeDab(surface, {
        x: cx,
        y: cy,
        radius: 0.5,
        opacity: 1,
        binaryMode: true,
        color: { r: 0, g: 0, b: 0, a: 1 },
      }, 'normal')
      const rgba = surface.readRegion({ x: 0, y: 0, width: 16, height: 16 })
      const paintedCoords: Array<[number, number, number]> = []
      for (let y = 0; y < 16; y++) {
        for (let x = 0; x < 16; x++) {
          const a = rgba[(y * 16 + x) * 4 + 3]!
          if (a > 0)
            paintedCoords.push([x, y, a])
        }
      }
      expect(paintedCoords).toEqual([[4, 4, 255]])
    }

    // 2. Calibrated sizeCurve gamma & blending strength survive .saierbrush web import & execution.
    const pkg = parseBrushPackage(JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'round18-parity',
      name: 'Round18 Parity',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'gamma-pen',
          name: 'Gamma Pen',
          engine: 'simple',
          tipId: 'round-hard',
          size: 20,
          opacity: 1,
          spacing: 0.25,
          hardness: 0,
          minSizeRatio: 0.2,
          maxSizeRatio: 1,
          taperIn: 0,
          sizeCurve: { kind: 'gamma', gamma: 2, min: 0.2, max: 1 },
        },
        {
          id: 'smudge-low',
          name: 'Low Blend',
          engine: 'smudge',
          tipId: 'round-hard',
          size: 16,
          opacity: 1,
          spacing: 0.25,
          hardness: 0,
          blending: 0.1,
          colorAmount: 0,
          persistence: 0,
        },
        {
          id: 'smudge-high',
          name: 'High Blend',
          engine: 'smudge',
          tipId: 'round-hard',
          size: 16,
          opacity: 1,
          spacing: 0.25,
          hardness: 0,
          blending: 0.9,
          colorAmount: 0,
          persistence: 0,
        },
      ],
    }))

    const gammaEngine = createBrushEngineFromPreset(pkg.presets[0]!)
    gammaEngine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const gammaDabs = gammaEngine.addPoint({ x: 10, y: 10, pressure: 0.5, time: 0 })
    expect(gammaDabs[0]?.radius).toBeCloseTo(4, 3)

    const sampleMix = (preset: BrushPreset) => {
      const eng = createBrushEngineFromPreset(preset) as SmudgeEngine
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
      const d1 = eng.addPoint({ x: 10, y: 10, pressure: 1, time: 0 })[0]!
      eng.prepareDab(d1, { r: 1, g: 0, b: 0, a: 1 })
      const nextDabs = [
        ...eng.addPoint({ x: 20, y: 10, pressure: 1, time: 16 }),
        ...eng.endStroke(),
      ]
      return eng.prepareDab(nextDabs[0]!, { r: 0, g: 0, b: 1, a: 1 }).color
    }
    const lowColor = sampleMix(pkg.presets[1]!)
    const highColor = sampleMix(pkg.presets[2]!)
    expect(highColor.b).toBeGreaterThan(lowColor.b + 0.5)
  })

  it('preserves gamma curve min/max bounds and s-curve kind when importing or evaluating presets on web', () => {
    const pkg = parseBrushPackage(JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'round19-curve-bounds',
      name: 'Round19 Curve Bounds',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'gamma-bounds-only',
          name: 'Gamma Bounds Only',
          engine: 'simple',
          tipId: 'round-hard',
          size: 20,
          opacity: 1,
          spacing: 0.25,
          hardness: 0,
          taperIn: 0,
          sizeCurve: { kind: 'gamma', gamma: 2, min: 0.1, max: 0.8 },
          opacityCurve: { kind: 'gamma', gamma: 1.5, min: 0.2, max: 0.7 },
        },
      ],
    }))

    const imported = pkg.presets[0]!
    expect(imported.minSizeRatio).toBeCloseTo(0.1, 4)
    expect(imported.maxSizeRatio).toBeCloseTo(0.8, 4)
    expect(imported.minOpacity).toBeCloseTo(0.2, 4)
    expect(imported.maxOpacity).toBeCloseTo(0.7, 4)

    const engine = createBrushEngineFromPreset(imported)
    engine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const d0 = engine.addPoint({ x: 10, y: 10, pressure: 0, time: 0 })[0]!

    const d50 = createBrushEngineFromPreset(imported)
    d50.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const dabHalf = d50.addPoint({ x: 10, y: 10, pressure: 0.5, time: 0 })[0]!

    const d100 = createBrushEngineFromPreset(imported)
    d100.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const dabFull = d100.addPoint({ x: 10, y: 10, pressure: 1, time: 0 })[0]!

    // radius = baseSize/2 * lerp(0.1, 0.8, 0.5^2 = 0.25) = 10 * 0.275 = 2.75
    expect(d0.radius).toBeCloseTo(1, 3)
    expect(dabHalf.radius).toBeCloseTo(2.75, 3)
    expect(dabFull.radius).toBeCloseTo(8, 3)
    // opacity at p=0 is minOpacity (0.2), at p=0.5 is lerp(0.2, 0.7, 0.5^1.5), at p=1 is maxOpacity (0.7)
    expect(d0.opacity).toBeCloseTo(0.2, 3)
    expect(dabHalf.opacity).toBeCloseTo(0.2 + 0.5 * (0.5 ** 1.5), 3)
    expect(dabFull.opacity).toBeCloseTo(0.7, 3)

    // Direct preset (without going through parseBrushPackage) with s-curve object also honors min/max + s-curve.
    const directPreset: BrushPreset = {
      id: 'direct-scurve',
      name: 'Direct S-Curve',
      engine: 'simple',
      tipId: 'round-hard',
      size: 20,
      opacity: 1,
      spacing: 0.25,
      hardness: 0,
      taperIn: 0,
      sizeCurve: { kind: 'gamma', gamma: 2, min: 0.15, max: 0.85 },
      opacityCurve: { kind: 's-curve', gamma: 1, min: 0.25, max: 0.75 },
    }
    const directEngine = createBrushEngineFromPreset(directPreset)
    directEngine.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const directQuarter = directEngine.addPoint({ x: 10, y: 10, pressure: 0.25, time: 0 })[0]!
    expect(directQuarter.radius).toBeCloseTo(10 * (0.15 + 0.7 * 0.0625), 3)
    expect(directQuarter.opacity).toBeCloseTo(0.25 + 0.5 * 0.125, 3)

    const sCurve = createPressureCurve({ kind: 's-curve', gamma: 1 })
    expect(sCurve(0.25)).toBeCloseTo(0.125, 4)
    expect(sCurve(0.5)).toBeCloseTo(0.5, 4)
    expect(sCurve(0.75)).toBeCloseTo(0.875, 4)
  })

  it('honors binaryMode in airbrush and calligraphy engines and defaults unlicensed exports to custom', () => {
    for (const engineKind of ['airbrush', 'calligraphy'] as const) {
      const preset: BrushPreset = {
        id: `bin-${engineKind}`,
        name: `Binary ${engineKind}`,
        engine: engineKind,
        tipId: 'round-soft',
        size: 16,
        opacity: 1,
        spacing: 0.25,
        hardness: 0.6,
        binaryMode: true,
        minOpacity: 1,
        maxOpacity: 1,
      }
      expect(inferBrushCapabilities(preset)).toContain('binary-mode')
      const eng = createBrushEngineFromPreset(preset)
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
      const dabs = [
        ...eng.addPoint({ x: 8, y: 24, pressure: 1, time: 0 }),
        ...eng.addPoint({ x: 24, y: 24, pressure: 1, time: 16 }),
        ...eng.addPoint({ x: 40, y: 24, pressure: 1, time: 32 }),
        ...eng.endStroke(),
      ]
      expect(dabs.length).toBeGreaterThan(0)
      expect(dabs.every(d => d.binaryMode === true)).toBe(true)

      const surface = new TiledSurface({ width: 48, height: 48 })
      for (const d of dabs)
        rasterizeDab(surface, d, 'normal')
      const rgba = surface.readRegion({ x: 0, y: 0, width: 48, height: 48 })
      let opaque = 0
      let partial = 0
      for (let i = 3; i < rgba.length; i += 4) {
        const a = rgba[i]!
        if (a === 255)
          opaque++
        else if (a > 0)
          partial++
      }
      expect(opaque).toBeGreaterThan(0)
      expect(partial).toBe(0)
    }

    // Unlicensed presets and imported packages default license to 'custom' rather than 'CC0-1.0'.
    const unlicensedPkg = createBrushPackage([
      {
        id: 'imported-tip',
        name: 'Imported Tip',
        engine: 'simple',
        tipId: 'round-hard',
        size: 12,
        opacity: 1,
        spacing: 0.2,
        hardness: 0.9,
      },
    ])
    expect(unlicensedPkg.license).toBe('custom')
    const parsedNoLicense = parseBrushPackage(JSON.stringify({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'no-lic',
      name: 'No License',
      license: 'custom',
      presets: [
        {
          id: 'p1',
          name: 'P1',
          engine: 'simple',
          tipId: 'round-hard',
          size: 10,
          opacity: 1,
          spacing: 0.2,
          hardness: 0.9,
        },
      ],
    }))
    expect(parsedNoLicense.pkg.license).toBe('custom')
  })

  it('clamps omitted minimum ratios to curve ceilings and avoids CC0 bleed in mixed exports', () => {
    for (const engineKind of ['simple', 'smudge'] as const) {
      const cappedPreset: BrushPreset = {
        id: `capped-${engineKind}`,
        name: `Capped ${engineKind}`,
        engine: engineKind,
        tipId: 'round-hard',
        size: 20,
        opacity: 1,
        spacing: 0.2,
        hardness: 0.9,
        opacityCurve: { kind: 'gamma', gamma: 2, max: 0.5 },
        sizeCurve: { kind: 'gamma', gamma: 2, max: 0.1 },
      }
      const eng = createBrushEngineFromPreset(cappedPreset)
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
      const dabs = [
        ...eng.addPoint({ x: 4, y: 12, pressure: 0.1, time: 0 }),
        ...eng.addPoint({ x: 16, y: 12, pressure: 0.5, time: 16 }),
        ...eng.addPoint({ x: 28, y: 12, pressure: 1, time: 32 }),
        ...eng.endStroke(),
      ]
      expect(dabs.length).toBeGreaterThan(0)
      for (const dab of dabs) {
        expect(dab.opacity).toBeLessThanOrEqual(0.5001)
        expect(dab.radius).toBeLessThanOrEqual(1.001)
      }
    }

    const explicitLinear: BrushPreset = {
      id: 'explicit-linear-over-pressure',
      name: 'Explicit Linear',
      engine: 'simple',
      tipId: 'round-hard',
      size: 20,
      opacity: 1,
      spacing: 0.5,
      hardness: 0.9,
      pressureCurve: { kind: 'gamma', gamma: 2, min: 0.1, max: 0.5 },
      sizeCurve: 'linear',
    }
    const linEng = createBrushEngineFromPreset(explicitLinear)
    linEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const fullDabs = [
      ...linEng.addPoint({ x: 10, y: 10, pressure: 1, time: 0 }),
      ...linEng.addPoint({ x: 50, y: 10, pressure: 1, time: 16 }),
      ...linEng.addPoint({ x: 90, y: 10, pressure: 1, time: 32 }),
      ...linEng.endStroke(),
    ]
    expect(fullDabs.length).toBeGreaterThan(0)
    expect(Math.max(...fullDabs.map(d => d.radius))).toBeCloseTo(10, 3)

    const mixedPkg = createBrushPackage([
      {
        id: 'cc0-first',
        name: 'CC0 First',
        engine: 'simple',
        tipId: 'round-hard',
        size: 10,
        opacity: 1,
        spacing: 0.2,
        hardness: 0.9,
        license: 'CC0-1.0',
      },
      {
        id: 'unlicensed-second',
        name: 'Unlicensed Second',
        engine: 'simple',
        tipId: 'round-hard',
        size: 10,
        opacity: 1,
        spacing: 0.2,
        hardness: 0.9,
      },
    ])
    expect(mixedPkg.license).toBe('custom')
    const installed = installBrushPackage(parseBrushPackage(serializeBrushPackage(mixedPkg)))
    expect(installed.presets[0]!.license).toBe('CC0-1.0')
    expect(installed.presets[1]!.license).toBe('custom')
  })

  it('aligns point-list opacity defaults to 0..1 and supports ease-out gamma curves', () => {
    for (const engineKind of ['simple', 'smudge'] as const) {
      const pointOpacityPreset: BrushPreset = {
        id: `point-opacity-${engineKind}`,
        name: `Point Opacity ${engineKind}`,
        engine: engineKind,
        tipId: 'round-hard',
        size: 16,
        opacity: 1,
        spacing: 0.25,
        hardness: 0.9,
        opacityCurve: [
          { x: 0, y: 0 },
          { x: 0.5, y: 1 },
          { x: 1, y: 0 },
        ],
      }
      const eng = createBrushEngineFromPreset(pointOpacityPreset)
      eng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
      const allDabs = [
        ...eng.addPoint({ x: 4, y: 10, pressure: 0.05, time: 0 }),
        ...eng.addPoint({ x: 24, y: 10, pressure: 0.5, time: 16 }),
        ...eng.addPoint({ x: 44, y: 10, pressure: 0.5, time: 32 }),
        ...eng.addPoint({ x: 64, y: 10, pressure: 1, time: 48 }),
        ...eng.endStroke(),
      ]
      const minOp = Math.min(...allDabs.map(d => d.opacity))
      const maxOp = Math.max(...allDabs.map(d => d.opacity))
      expect(minOp).toBeLessThan(0.3)
      expect(maxOp).toBeGreaterThan(0.7)
    }

    const explicitOverride: BrushPreset = {
      id: 'point-opacity-override',
      name: 'Point Opacity Override',
      engine: 'simple',
      tipId: 'round-hard',
      size: 16,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.9,
      minOpacity: 0.3,
      maxOpacity: 0.7,
      opacityCurve: [
        { x: 0, y: 0 },
        { x: 0.5, y: 1 },
        { x: 1, y: 0 },
      ],
    }
    const ovEng = createBrushEngineFromPreset(explicitOverride)
    ovEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
    const ovDabs = [
      ...ovEng.addPoint({ x: 4, y: 10, pressure: 0, time: 0 }),
      ...ovEng.addPoint({ x: 24, y: 10, pressure: 0.5, time: 16 }),
      ...ovEng.addPoint({ x: 44, y: 10, pressure: 1, time: 32 }),
      ...ovEng.endStroke(),
    ]
    for (const d of ovDabs) {
      expect(d.opacity).toBeGreaterThanOrEqual(0.299)
      expect(d.opacity).toBeLessThanOrEqual(0.701)
    }

    const easeOutGamma = createPressureCurve({ kind: 'ease-out', gamma: 2 })
    expect(easeOutGamma(0.5)).toBeCloseTo(0.75 ** 2, 4)
  })

  it('applies sizeCurve, opacityCurve, and point-list curves on calligraphy presets and validates easing enum in schema', () => {
    const calPreset: BrushPreset = {
      id: 'cal-gamma',
      name: 'Cal Gamma',
      engine: 'calligraphy',
      tipId: 'calligraphy-round',
      size: 20,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.5,
      minSizeRatio: 0,
      maxSizeRatio: 1,
      minOpacity: 0,
      maxOpacity: 1,
      sizeCurve: { kind: 'gamma', gamma: 2 },
      opacityCurve: { kind: 'gamma', gamma: 2 },
      calligraphy: { bufferSize: 1 },
    }
    const calEng = createBrushEngineFromPreset(calPreset)
    calEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const calDabs = [
      ...calEng.addPoint({ x: 8, y: 12, pressure: 0.5, time: 0 }),
      ...calEng.addPoint({ x: 24, y: 12, pressure: 0.5, time: 16 }),
    ]
    expect(calDabs.length).toBeGreaterThan(0)
    expect(calDabs[0]!.radius).toBeCloseTo(2.5, 4)
    expect(calDabs[0]!.opacity).toBeCloseTo(0.25, 4)

    const calPointPreset: BrushPreset = {
      id: 'cal-points',
      name: 'Cal Points',
      engine: 'calligraphy',
      tipId: 'calligraphy-round',
      size: 20,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.5,
      sizeCurve: [
        { x: 0, y: 0 },
        { x: 0.5, y: 1 },
        { x: 1, y: 0 },
      ],
      calligraphy: { bufferSize: 1 },
    }
    const calPtEng = createBrushEngineFromPreset(calPointPreset)
    calPtEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 20 })
    const peakDabs = calPtEng.addPoint({ x: 8, y: 12, pressure: 0.5, time: 0 })
    expect(peakDabs[0]!.radius).toBeCloseTo(10, 4)

    const here = dirname(fileURLToPath(import.meta.url))
    const schema = JSON.parse(readFileSync(resolve(here, '../../../schemas/brush-preset.v2.json'), 'utf8'))
    const curveEnum = schema.$defs.PressureCurve.oneOf[0].enum as string[]
    expect(curveEnum).toEqual(expect.arrayContaining(['ease-in', 'ease-out', 'ease-in-out', 's-curve']))
  })

  it('honors keepOpacity when smudging with an imported wet preset', () => {
    const json = serializeBrushPackage(createBrushPackage([
      {
        id: 'wet-keep-opacity',
        name: 'Wet Keep Opacity',
        engine: 'smudge',
        tipId: 'round-hard',
        size: 8,
        opacity: 1,
        spacing: 0.25,
        hardness: 0.9,
        smudge: 0.7,
        colorAmount: 0,
        persistence: 0.6,
        density: 1,
        dilution: 0,
        keepOpacity: true,
      },
      {
        id: 'wet-open-opacity',
        name: 'Wet Open Opacity',
        engine: 'smudge',
        tipId: 'round-hard',
        size: 8,
        opacity: 1,
        spacing: 0.25,
        hardness: 0.9,
        smudge: 0.7,
        colorAmount: 0,
        persistence: 0.6,
        density: 1,
        dilution: 0,
        keepOpacity: false,
      },
    ], {
      packageId: 'wet-keep-opacity-pack',
      name: 'Wet Keep Opacity Pack',
    }))
    const parsed = parseBrushPackage(json)
    const keepPreset = parsed.presets[0]!
    const openPreset = parsed.presets[1]!
    expect(keepPreset.keepOpacity).toBe(true)

    const seedSurface = (): TiledSurface => {
      const surface = new TiledSurface({ width: 64, height: 32, tileSize: 32 })
      rasterizeDab(surface, {
        x: 12,
        y: 16,
        radius: 12,
        opacity: 1,
        color: { r: 1, g: 0, b: 0, a: 1 },
        hardness: 1,
      }, 'normal')
      return surface
    }

    const runSmudge = (preset: BrushPreset, useRecorder: boolean): Uint8ClampedArray => {
      const surface = seedSurface()
      const recorder = useRecorder ? new TilePatchRecorder({ layerId: 'layer-1', surface }) : null
      recorder?.beginStroke()
      const engine = createBrushEngineFromPreset(preset) as SmudgeEngine
      engine.beginStroke({ color: { r: 0, g: 0, b: 1, a: 1 }, baseSize: 8 })
      const dabs = [
        ...engine.addPoint({ x: 10, y: 16, pressure: 1, time: 0 }),
        ...engine.addPoint({ x: 24, y: 16, pressure: 1, time: 16 }),
        ...engine.addPoint({ x: 36, y: 16, pressure: 1, time: 32 }),
        ...engine.endStroke(),
      ]
      for (const dab of dabs) {
        const sample = surface.sampleRegion({ x: Math.floor(dab.x) - 2, y: Math.floor(dab.y) - 2, width: 4, height: 4 })
        const prepared = engine.prepareDab(dab, sample)
        expect(Boolean(prepared.keepOpacity)).toBe(Boolean(preset.keepOpacity))
        if (recorder)
          recorder.paintDab(prepared, 'normal')
        else
          rasterizeDab(surface, prepared, 'normal')
      }
      recorder?.endStroke()
      return surface.readRegion({ x: 0, y: 0, width: 64, height: 32 })
    }

    for (const useRecorder of [false, true]) {
      const keepPixels = runSmudge(keepPreset, useRecorder)
      const openPixels = runSmudge(openPreset, useRecorder)

      const maxAlphaInTransparentZone = (pixels: Uint8ClampedArray): number => {
        let maxAlpha = 0
        for (let y = 0; y < 32; y++) {
          for (let x = 28; x < 44; x++)
            maxAlpha = Math.max(maxAlpha, pixels[(y * 64 + x) * 4 + 3] ?? 0)
        }
        return maxAlpha
      }

      expect(maxAlphaInTransparentZone(keepPixels)).toBe(0)
      expect(maxAlphaInTransparentZone(openPixels)).toBeGreaterThan(0)
    }
  })

  it('starts calligraphy taper from mapped terminal opacity instead of maxOpacity', () => {
    const zeroOpacityCurve: BrushPreset = {
      id: 'cal-zero-opacity-end',
      name: 'Cal Zero Opacity End',
      engine: 'calligraphy',
      tipId: 'calligraphy-round',
      size: 16,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.8,
      minOpacity: 0,
      maxOpacity: 1,
      opacityCurve: [
        { x: 0, y: 0 },
        { x: 1, y: 0 },
      ],
      calligraphy: { bufferSize: 1, taperOutSteps: 4 },
    }
    const zeroEng = createBrushEngineFromPreset(zeroOpacityCurve)
    zeroEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
    zeroEng.addPoint({ x: 8, y: 12, pressure: 0.6, time: 0 })
    zeroEng.addPoint({ x: 32, y: 12, pressure: 0.8, time: 16 })
    const zeroEndDabs = zeroEng.endStroke()
    expect(zeroEndDabs.length).toBeGreaterThan(0)
    for (const d of zeroEndDabs)
      expect(d.opacity).toBeCloseTo(0, 6)

    const gammaPreset: BrushPreset = {
      id: 'cal-gamma-taper',
      name: 'Cal Gamma Taper',
      engine: 'calligraphy',
      tipId: 'calligraphy-round',
      size: 16,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.8,
      minOpacity: 0,
      maxOpacity: 1,
      opacityCurve: { kind: 'gamma', gamma: 2 },
      calligraphy: { bufferSize: 1, taperOutSteps: 4 },
    }
    const gammaEng = createBrushEngineFromPreset(gammaPreset)
    gammaEng.beginStroke({ color: { r: 0, g: 0, b: 0, a: 1 }, baseSize: 16 })
    const startDabs = [
      ...gammaEng.addPoint({ x: 8, y: 12, pressure: 0.5, time: 0 }),
      ...gammaEng.addPoint({ x: 32, y: 12, pressure: 0.5, time: 16 }),
    ]
    const lastStrokeOpacity = startDabs[startDabs.length - 1]!.opacity
    expect(lastStrokeOpacity).toBeCloseTo(0.25, 4)

    const endDabs = gammaEng.endStroke()
    expect(endDabs.length).toBeGreaterThan(0)
    for (const d of endDabs)
      expect(d.opacity).toBeLessThanOrEqual(lastStrokeOpacity + 1e-6)
  })

  it('flushes max-alpha sub-batches on keepOpacity and blendMode transitions without reordering', () => {
    const surface = new TiledSurface({ width: 64, height: 64, tileSize: 64 })
    const recorder = new TilePatchRecorder({ layerId: 'layer-1', surface })

    // Sub-case A: max-alpha keepOpacity: false followed by max-alpha keepOpacity: true in one stroke
    // must not retroactively drop the earlier dab on transparent pixels.
    recorder.beginStroke()
    recorder.paintDab({
      x: 16.5,
      y: 16.5,
      radius: 4,
      opacity: 0.6,
      color: { r: 0, g: 0, b: 1, a: 1 },
      hardness: 1,
      blendMode: 'max-alpha',
      keepOpacity: false,
    }, 'normal', false)
    recorder.paintDab({
      x: 48.5,
      y: 16.5,
      radius: 4,
      opacity: 0.6,
      color: { r: 0, g: 1, b: 0, a: 1 },
      hardness: 1,
      blendMode: 'max-alpha',
      keepOpacity: true,
    }, 'normal', false)
    // Sub-case B: max-alpha blue at (20.5, 44.5) followed by opaque source-over red at (20.5, 44.5)
    // must preserve draw order (red stays on top of blue).
    recorder.paintDab({
      x: 20.5,
      y: 44.5,
      radius: 4,
      opacity: 0.6,
      color: { r: 0, g: 0, b: 1, a: 1 },
      hardness: 1,
      blendMode: 'max-alpha',
    }, 'normal', false)
    recorder.paintDab({
      x: 20.5,
      y: 44.5,
      radius: 4,
      opacity: 1,
      color: { r: 1, g: 0, b: 0, a: 1 },
      hardness: 1,
      blendMode: 'source-over',
    }, 'normal', false)
    recorder.endStroke()

    const earlyPx = surface.readRegion({ x: 16, y: 16, width: 1, height: 1 })
    expect(earlyPx[3]).toBeGreaterThan(120)
    expect(earlyPx[2]).toBeGreaterThan(120)

    const lockedEmptyPx = surface.readRegion({ x: 48, y: 16, width: 1, height: 1 })
    expect(lockedEmptyPx[3]).toBe(0)

    const orderedPx = surface.readRegion({ x: 20, y: 44, width: 1, height: 1 })
    expect(orderedPx[0]).toBeGreaterThan(200)
    expect(orderedPx[2]).toBe(0)
    expect(orderedPx[3]).toBeGreaterThan(200)
  })

  it('commits sparse max-alpha strokes per tile without materializing empty intervening tiles', () => {
    const surface = new TiledSurface({ width: 2048, height: 2048, tileSize: 64 })
    const recorder = new TilePatchRecorder({ layerId: 'sparse', surface })

    recorder.beginStroke()
    recorder.paintDab({
      x: 10,
      y: 10,
      radius: 4,
      opacity: 0.5,
      color: { r: 1, g: 0, b: 0, a: 1 },
      hardness: 1,
      blendMode: 'max-alpha',
    }, 'normal', false)
    recorder.paintDab({
      x: 2000,
      y: 2000,
      radius: 4,
      opacity: 0.5,
      color: { r: 0, g: 0, b: 1, a: 1 },
      hardness: 1,
      blendMode: 'max-alpha',
    }, 'normal', false)
    const patch = recorder.endStroke()

    expect(surface.allocatedTiles).toHaveLength(2)
    expect(assertTilePatches(patch)).toHaveLength(2)
  })

  it('prefers authored blending over smudge fallback when resolving smudge engine options', () => {
    const sampleTwoDabs = (preset: BrushPreset) => {
      const engine = createBrushEngineFromPreset(preset) as SmudgeEngine
      engine.beginStroke({ color: { r: 0, g: 0, b: 1, a: 1 }, baseSize: preset.size })
      const dabs = [
        ...engine.addPoint({ x: 10, y: 10, pressure: 1, time: 0 }),
        ...engine.addPoint({ x: 14, y: 10, pressure: 1, time: 16 }),
        ...engine.endStroke(),
      ]
      expect(dabs.length).toBeGreaterThanOrEqual(2)
      engine.prepareDab(dabs[0]!, { r: 1, g: 0, b: 0, a: 1 })
      return engine.prepareDab(dabs[1]!, { r: 0, g: 1, b: 0, a: 1 })
    }

    // Explicit `blending: 0` overrides a fallback `smudge: 0.75` for non-blur smudge presets.
    const zeroBlendingDab = sampleTwoDabs({
      id: 'custom-zero-blending',
      name: 'Zero Blending',
      engine: 'smudge',
      toolHint: 'smudge',
      tipId: 'round-hard',
      size: 8,
      opacity: 1,
      spacing: 0.25,
      hardness: 1,
      smudge: 0.75,
      blending: 0,
      persistence: 0,
      colorAmount: 0,
    })
    expect(zeroBlendingDab.color.g).toBe(0)

    // Explicit `blending: 0.8` also takes precedence over `smudge: 0.1`.
    const explicitBlendingDab = sampleTwoDabs({
      id: 'custom-high-blending',
      name: 'High Blending',
      engine: 'smudge',
      toolHint: 'smudge',
      tipId: 'round-hard',
      size: 8,
      opacity: 1,
      spacing: 0.25,
      hardness: 1,
      smudge: 0.1,
      blending: 0.8,
      persistence: 0,
      colorAmount: 0,
    })
    expect(explicitBlendingDab.color.g).toBeCloseTo(0.8, 5)

    // `toolHint: 'blur'` with `blending: 0 <= 0.05` activates the blur fallback (smudge=0.85, persistence=0.55).
    const blurFallbackDab = sampleTwoDabs({
      id: 'custom-blur-fallback',
      name: 'Blur Fallback',
      engine: 'smudge',
      toolHint: 'blur',
      tipId: 'round-hard',
      size: 8,
      opacity: 1,
      spacing: 0.25,
      hardness: 1,
      smudge: 0.75,
      blending: 0,
    })
    expect(blurFallbackDab.color.g).toBeCloseTo(0.85 * (1 - 0.55), 5)

    // Explicit zeros exported from Studio wet brushes (`dilution: 0`, `persistence: 0`) must NOT
    // fall back to Smudge defaults (`0.15` / `0.82`).
    const exportedZeroWetPkg = parseBrushPackage({
      format: 'saier.brush-package.v1',
      version: 1,
      packageId: 'exported-zero-wet',
      name: 'Exported Zero Wet',
      license: 'CC0-1.0',
      presets: [
        {
          id: 'zero-wet-wc',
          name: 'Zero Wet WC',
          engine: 'smudge',
          tipId: 'round-hard',
          size: 8,
          opacity: 1,
          spacing: 0.25,
          hardness: 1,
          blending: 0.5,
          colorAmount: 0,
          dilution: 0,
          persistence: 0,
        },
        {
          id: 'zero-pblend-smudge',
          name: 'Pressure Smudge',
          engine: 'smudge',
          tipId: 'round-hard',
          size: 8,
          opacity: 1,
          spacing: 0.25,
          hardness: 1,
          blending: 0,
          pressureBlending: 0.7,
          colorAmount: 0,
          dilution: 0,
          persistence: 0,
        },
      ],
    })
    const zwDab = sampleTwoDabs(exportedZeroWetPkg.presets[0]!)
    expect(zwDab.dilution).toBe(0)
    // With blending=0.5, persistence=0, sampleInfluence = 0.5*(1-0) = 0.5 -> r=0.5, g=0.5 (not persistence=0.82 -> r=0.91).
    expect(zwDab.color.r).toBeCloseTo(0.5, 5)
    expect(zwDab.color.g).toBeCloseTo(0.5, 5)

    const pbDab = sampleTwoDabs(exportedZeroWetPkg.presets[1]!)
    expect(pbDab.dilution).toBe(0)
    // With explicit blending=0 and pressure=1 (light=0), dab 1 keeps dab 0's red bucket without green pickup.
    expect(pbDab.color.r).toBeCloseTo(1, 5)
    expect(pbDab.color.g).toBeCloseTo(0, 5)
  })

  it('applies mixPressureFloor and wet-mix pressure dynamics in SmudgeEngine on the web', () => {
    const pkgJson = serializeBrushPackage(createBrushPackage([{
      id: 'wc-pressure-dynamics',
      name: 'WC Pressure Dynamics',
      engine: 'smudge',
      toolHint: 'watercolor',
      tipId: 'round-hard',
      size: 16,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.5,
      minOpacity: 1,
      maxOpacity: 1,
      blending: 0.5,
      colorAmount: 0.65,
      dilution: 0.2,
      persistence: 0,
      mixPressureFloor: 0.1,
      pressureColorLoad: 1,
      pressureBlending: 0.75,
      pressureDilution: 0.45,
    }], { name: 'WC Pressure Pkg' }))
    const parsed = parseBrushPackage(pkgJson)
    const preset = parsed.presets[0]!

    const runTwoDabs = (pressure: number) => {
      const engine = createBrushEngineFromPreset(preset) as SmudgeEngine
      engine.beginStroke({ color: { r: 0, g: 0, b: 1, a: 1 }, baseSize: preset.size })
      const dabs = [
        ...engine.addPoint({ x: 10, y: 10, pressure, time: 0 }),
        ...engine.addPoint({ x: 14, y: 10, pressure, time: 16 }),
        ...engine.endStroke(),
      ]
      expect(dabs.length).toBeGreaterThanOrEqual(2)
      const first = engine.prepareDab(dabs[0]!, { r: 1, g: 0, b: 0, a: 1 })
      const second = engine.prepareDab(dabs[1]!, { r: 0, g: 1, b: 0, a: 1 })
      return { first, second }
    }

    // Light pressure below mixPressureFloor (0.08 <= 0.1 -> mixPressure = 0, light = 1):
    // zero foreground paint deposited (colorAmount = 0), blending elevated (0.875), dilution elevated (0.56).
    const light = runTwoDabs(0.08)
    expect(light.first.color.b).toBe(0)
    expect(light.second.color.b).toBe(0)
    expect(light.second.color.g).toBeCloseTo(0.875, 5)
    expect(light.second.color.r).toBeCloseTo(0.125, 5)
    expect(light.second.dilution).toBeCloseTo(0.56, 5)

    // Full pressure (1.0 -> mixPressure = 1, light = 0):
    // full authored colorAmount (0.65), blending (0.5), and dilution (0.2).
    const full = runTwoDabs(1)
    expect(full.first.color.b).toBeCloseTo(0.65, 5)
    expect(full.first.color.r).toBeCloseTo(0.35, 5)
    expect(full.second.color.b).toBeCloseTo(0.65, 5)
    expect(full.second.color.g).toBeCloseTo(0.5 * 0.35, 5)
    expect(full.second.dilution).toBeCloseTo(0.2, 5)
  })

  it('sanitizes creator support links, sample/full-pack metadata, and keeps digest parity', () => {
    expect(sanitizeExternalHttpsUrl('https://afdian.com/a/saier')).toBe('https://afdian.com/a/saier')
    expect(sanitizeExternalHttpsUrl('http://afdian.com/a/saier')).toBeUndefined()
    expect(sanitizeExternalHttpsUrl('javascript:alert(1)')).toBeUndefined()
    expect(sanitizeExternalHttpsUrl('https://user:pass@ko-fi.com/saier')).toBeUndefined()
    expect(sanitizeExternalHttpsUrl(`https://example.com/${'a'.repeat(520)}`)).toBeUndefined()

    expect(classifySupportPlatform('https://afdian.com/a/foo')).toBe('afdian')
    expect(classifySupportPlatform('https://afdian.net/a/foo')).toBe('afdian')
    expect(classifySupportPlatform('https://ko-fi.com/foo')).toBe('kofi')
    expect(classifySupportPlatform('https://foo.gumroad.com/l/bar')).toBe('gumroad')
    expect(classifySupportPlatform('https://foo.booth.pm/items/1')).toBe('booth')
    expect(classifySupportPlatform('https://www.patreon.com/foo')).toBe('patreon')
    expect(classifySupportPlatform('https://github.com/sponsors/foo')).toBe('github-sponsors')
    expect(classifySupportPlatform('https://github.com/foo/bar')).toBe('website')

    expect(formatSupportPlatformName('afdian', 'zh')).toBe('爱发电')
    expect(formatSupportPlatformName('website', 'en', 'https://www.example.org/pack')).toBe('example.org')

    const links = normalizeSupportLinks([
      'https://afdian.com/a/saier',
      'https://afdian.com/a/saier',
      'http://evil.example',
      'https://ko-fi.com/saier',
      'https://booth.pm/items/1',
      'https://gumroad.com/l/pack',
      'https://patreon.com/extra-dropped',
    ])
    expect(links).toHaveLength(4)
    expect(links.map(l => l.platform)).toEqual(['afdian', 'kofi', 'booth', 'gumroad'])

    const base = DEFAULT_BRUSH_PRESETS[0]!
    const plainPkg = createBrushPackage([base], { author: { name: 'Creator' }, license: 'CC0-1.0' })
    const samplePkg = createBrushPackage([base], {
      author: { name: 'Creator' },
      license: 'CC0-1.0',
      distribution: 'sample',
      fullPackUrl: 'https://booth.pm/en/items/42',
      fullPackLabel: 'Full 18-brush set',
      supportLinks: ['https://afdian.com/a/creator', 'https://ko-fi.com/creator'],
    })
    // Adding distribution/supportLinks/fullPackUrl must not change the backend-verified digest.
    expect(computeBrushPackageDigest(samplePkg)).toBe(computeBrushPackageDigest(plainPkg))

    const parsed = parseBrushPackage(serializeBrushPackage(samplePkg))
    expect(parsed.pkg.distribution).toBe('sample')
    expect(parsed.pkg.fullPackUrl).toBe('https://booth.pm/en/items/42')
    expect(parsed.pkg.fullPackLabel).toBe('Full 18-brush set')
    expect(parsed.pkg.supportLinks?.map(l => l.platform)).toEqual(['afdian', 'kofi'])

    // Simulate api.yunle.fun overwriting author to { name } while preserving top-level pkg fields.
    const serverReturnedEntry = {
      slug: 'sample-oil',
      name: base.name,
      description: 'Sample brush',
      category: 'painting' as const,
      tags: ['sample'],
      author: { name: 'Creator' },
      license: 'CC0-1.0' as const,
      downloads: 5,
      likes: 2,
      createdAt: 1,
      updatedAt: 2,
      package: { ...parsed.pkg, author: { name: 'Creator' } },
    }
    const meta = resolveMarketplaceEntryMeta(serverReturnedEntry)
    expect(meta.distribution).toBe('sample')
    expect(meta.fullPackUrl).toBe('https://booth.pm/en/items/42')
    expect(meta.supportLinks.map(l => l.platform)).toEqual(['afdian', 'kofi'])

    const freeEntry = {
      ...serverReturnedEntry,
      slug: 'free-pen',
      package: plainPkg,
    }
    expect(filterMarketplaceEntries([serverReturnedEntry, freeEntry], { distribution: 'sample' }).map(e => e.slug)).toEqual(['sample-oil'])
    expect(filterMarketplaceEntries([serverReturnedEntry, freeEntry], { distribution: 'free' }).map(e => e.slug)).toEqual(['free-pen'])
  })
})
