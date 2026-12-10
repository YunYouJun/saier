import type { BrushInputPoint, BrushPreset, BrushTip, PaperTexture } from '../src'
import { afterEach, describe, expect, it } from 'vitest'
import {
  AbrParseError,
  clearCustomBrushTips,
  clearCustomPaperTextures,
  createBrushEngineFromPreset,
  createBrushPackage,
  createRemixPreset,
  decodeBrushSharePayload,
  DEFAULT_BRUSH_PRESETS,
  Document,
  encodeBrushSharePayload,
  extractAbrBrushTips,
  filterMarketplaceEntries,
  inferBrushCapabilities,
  installBrushPackage,
  PainterController,
  parseBrushPackage,
  rasterizeDab,
  registerCustomBrushTip,
  registerCustomPaperTexture,
  renderBrushPreview,
  sampleBrushTipAlpha,
  samplePaper,
  serializeBrushPackage,
  SimpleBrushEngine,
  SmudgeEngine,
  TiledSurface,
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
})
