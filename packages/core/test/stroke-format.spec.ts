import type {
  BrushEngine,
  BrushInputPoint,
  BrushPreset,
  SaierStrokeCommit,
  ShodoStrokeRecord,
} from '../src'
import { describe, expect, it } from 'vitest'
import {
  AirbrushEngine,
  assertSaierStrokeCommit,
  BUILTIN_BRUSH_ENGINE_VERSION,
  CALLIGRAPHY_ENGINE_VERSION,
  createBrushEngineFromPreset,
  createDefaultBrushEngineRegistry,
  isSaierStrokeCommit,
  isSmudgeBrushEngine,
  LEGACY_BRUSH_ENGINE_VERSION,
  rasterizeDab,
  registerCustomPaperTexture,
  replaySaierStroke,
  SAIER_STROKE_SCHEMA,
  saierStrokeCommitToShodo,
  SHODO_OPERATION,
  shodoStrokeToSaierStrokeCommit,
  SimpleBrushEngine,
  SmudgeEngine,
  TiledSurface,
  TilePatchRecorder,
  toSaierStrokeEvents,
  unregisterCustomPaperTexture,
} from '../src'

const FULL_RECT = { x: 0, y: 0, width: 64, height: 48 }
const BLACK = { r: 0, g: 0, b: 0, a: 1 }

describe('saier stroke format', () => {
  it('replays canonical point events into deterministic pixels', () => {
    const points: BrushInputPoint[] = [
      pt(8, 8, 100, 1),
      pt(18, 10, 112, 0.8),
      pt(30, 16, 130, 0.6),
      pt(44, 20, 145, 1),
    ]
    const commit = strokeCommit({
      events: toSaierStrokeEvents(points),
    })

    expect(commit.events).toEqual([
      { kind: 'point', x: 8, y: 8, t: 0, pressure: 1, hasPressure: true, pointerType: 'pen' },
      { kind: 'point', x: 18, y: 10, t: 12, pressure: 0.8, hasPressure: true, pointerType: 'pen' },
      { kind: 'point', x: 30, y: 16, t: 30, pressure: 0.6, hasPressure: true, pointerType: 'pen' },
      { kind: 'point', x: 44, y: 20, t: 45, pressure: 1, hasPressure: true, pointerType: 'pen' },
    ])

    const first = replay(commit, () => new SimpleBrushEngine({ spacingRatio: 0.25, hardness: 0 }))
    const second = replay(commit, () => new SimpleBrushEngine({ spacingRatio: 0.25, hardness: 0 }))

    expect(first.surface.readRegion(FULL_RECT)).toEqual(second.surface.readRegion(FULL_RECT))
    expect(first.result.dirtyRect.width).toBeGreaterThan(0)
    expect(first.result.patchHash).toMatch(/^fnv1a32:/)
    expect(first.result.patchHashMatches).toBeUndefined()
  })

  it('replays airbrush dwell through recorded tick events', () => {
    const withTicks = strokeCommit({
      brushEngine: { id: 'airbrush', version: '0.1.6-beta.1' },
      brushPresetId: 'airbrush',
      events: [
        { kind: 'point', x: 24, y: 24, t: 0, pressure: 1, hasPressure: true },
        { kind: 'tick', t: 100 },
        { kind: 'tick', t: 200 },
      ],
    })
    const withoutTicks = strokeCommit({
      brushEngine: { id: 'airbrush', version: '0.1.6-beta.1' },
      brushPresetId: 'airbrush',
      events: [
        { kind: 'point', x: 24, y: 24, t: 0, pressure: 1, hasPressure: true },
      ],
    })
    const createEngine = () => new AirbrushEngine({ flowRate: 10, minOpacity: 0.1, maxOpacity: 0.1 })

    const dwell = replay(withTicks, createEngine)
    const pointOnly = replay(withoutTicks, createEngine)

    expect(alphaAt(dwell.surface, 24, 24)).toBeGreaterThan(alphaAt(pointOnly.surface, 24, 24))
    expect(dwell.surface.readRegion(FULL_RECT)).toEqual(
      replay(withTicks, createEngine).surface.readRegion(FULL_RECT),
    )
  })

  it('validates public saier stroke commits without shodo types', () => {
    const commit = strokeCommit({
      events: [
        { kind: 'point', x: 24, y: 24, t: 0, pressure: 1, hasPressure: true },
        { kind: 'tick', t: 100 },
      ],
    })

    expect(isSaierStrokeCommit(commit)).toBe(true)
    expect(() => assertSaierStrokeCommit(commit)).not.toThrow()

    expect(isSaierStrokeCommit({
      ...commit,
      brushEngine: { id: 'simple' },
    })).toBe(false)
    expect(() => assertSaierStrokeCommit({
      ...commit,
      brushPresetSnapshot: undefined,
    })).toThrow(/Invalid Saier stroke commit/)
  })

  it('converts legacy shodo stroke records to saier stroke commits', () => {
    const shodo: ShodoStrokeRecord = {
      O: SHODO_OPERATION.STROKE,
      L: 'ink',
      M: 'erase',
      D: [
        { X: 10, Y: 12, T: 0, P: 1 },
        { X: 20, Y: 16, T: 14, P: 0.5 },
      ],
    }

    const commit = shodoStrokeToSaierStrokeCommit(shodo, {
      id: 'stroke-legacy',
      brushEngine: { id: 'simple', version: '0.1.6-beta.1' },
      brushPresetId: 'pen',
      brushPresetSnapshot: { id: 'pen' },
      brushContextSnapshot: { color: BLACK, baseSize: 8 },
    })

    expect(commit).toMatchObject({
      schema: SAIER_STROKE_SCHEMA,
      id: 'stroke-legacy',
      layerId: 'ink',
      paintTarget: 'layer',
      tool: 'eraser',
      compositeMode: 'erase',
    })
    expect(commit.events).toEqual([
      { kind: 'point', x: 10, y: 12, t: 0, pressure: 1, hasPressure: true },
      { kind: 'point', x: 20, y: 16, t: 14, pressure: 0.5, hasPressure: true },
    ])
    expect(saierStrokeCommitToShodo(commit)).toEqual(shodo)
  })

  it('detects patch hash mismatches without failing replay', () => {
    const commit = strokeCommit({
      events: toSaierStrokeEvents([pt(16, 16, 0, 1), pt(32, 16, 16, 1)]),
    })
    const first = replay(commit, () => new SimpleBrushEngine({ spacingRatio: 0.25 }))
    const matching = replay({
      ...commit,
      result: {
        dirtyRect: first.result.dirtyRect,
        patchHash: first.result.patchHash,
      },
    }, () => new SimpleBrushEngine({ spacingRatio: 0.25 }))
    const mismatching = replay({
      ...commit,
      result: {
        dirtyRect: first.result.dirtyRect,
        patchHash: 'fnv1a32:00000000',
      },
    }, () => new SimpleBrushEngine({ spacingRatio: 0.25 }))

    expect(matching.result.patchHashMatches).toBe(true)
    expect(mismatching.result.patchHashMatches).toBe(false)
  })

  it('matches live TilePatchRecorder accumulation for max-alpha marker strokes over opaque pixels', () => {
    const paintBase = (surface: TiledSurface) => {
      const rec = new TilePatchRecorder({ layerId: 'ink', surface })
      rec.beginStroke()
      rec.paintDab({
        x: 24,
        y: 24,
        radius: 16,
        opacity: 1,
        hardness: 0,
        binaryMode: true,
        color: { r: 0, g: 0, b: 1, a: 1 },
      }, 'normal')
      rec.endStroke()
    }

    const liveSurface = new TiledSurface({ width: FULL_RECT.width, height: FULL_RECT.height, tileSize: 16 })
    const replaySurface = new TiledSurface({ width: FULL_RECT.width, height: FULL_RECT.height, tileSize: 16 })
    paintBase(liveSurface)
    paintBase(replaySurface)

    const points: BrushInputPoint[] = [
      pt(18, 24, 0, 1),
      pt(24, 24, 16, 1),
      pt(30, 24, 32, 1),
    ]
    const red = { r: 1, g: 0, b: 0, a: 1 }
    const engineOpts = {
      spacingRatio: 0.25,
      minOpacity: 0.4,
      maxOpacity: 0.4,
      hardness: 0,
      blendMode: 'max-alpha' as const,
    }

    // Paint via live TilePatchRecorder.
    const liveEngine = new SimpleBrushEngine(engineOpts)
    const recorder = new TilePatchRecorder({ layerId: 'ink', surface: liveSurface })
    recorder.beginStroke()
    liveEngine.beginStroke({ color: red, baseSize: 12 })
    for (const point of points) {
      for (const d of liveEngine.addPoint(point))
        recorder.paintDab(d, 'normal')
    }
    for (const d of liveEngine.endStroke())
      recorder.paintDab(d, 'normal')
    recorder.endStroke()

    // Replay the exact same stroke commit.
    const commit = strokeCommit({
      brushPresetId: 'marker',
      brushContextSnapshot: { color: red, baseSize: 12 },
      events: toSaierStrokeEvents(points),
    })
    replaySaierStroke(commit, {
      engine: new SimpleBrushEngine(engineOpts),
      surface: replaySurface,
    })

    expect(replaySurface.readRegion(FULL_RECT)).toEqual(liveSurface.readRegion(FULL_RECT))
    const overlapPx = replaySurface.readRegion({ x: 24, y: 24, width: 1, height: 1 })
    expect(overlapPx[0]).toBeGreaterThan(95)
    expect(overlapPx[0]).toBeLessThan(110)
    expect(overlapPx[2]).toBeGreaterThan(145)
    expect(overlapPx[2]).toBeLessThan(162)
  })

  it('skips zero-opacity dabs before flushing max-alpha overlays in replay', () => {
    const liveSurface = new TiledSurface({ width: FULL_RECT.width, height: FULL_RECT.height, tileSize: 16 })
    const replaySurface = new TiledSurface({ width: FULL_RECT.width, height: FULL_RECT.height, tileSize: 16 })

    const createMixedZeroGapEngine = (): BrushEngine => {
      let step = 0
      return {
        beginStroke: () => {
          step = 0
        },
        addPoint: (point) => {
          step++
          if (step === 1) {
            return [{
              x: point.x,
              y: point.y,
              radius: 6,
              opacity: 0.5,
              hardness: 0,
              blendMode: 'max-alpha',
              color: { r: 1, g: 0, b: 0, a: 1 },
            }]
          }
          if (step === 2) {
            return [{
              x: point.x,
              y: point.y,
              radius: 6,
              opacity: 0,
              hardness: 0,
              blendMode: 'source-over',
              color: { r: 1, g: 0, b: 0, a: 1 },
            }]
          }
          return [{
            x: point.x,
            y: point.y,
            radius: 6,
            opacity: 0.5,
            hardness: 0,
            blendMode: 'max-alpha',
            color: { r: 1, g: 0, b: 0, a: 1 },
          }]
        },
        endStroke: () => [],
      }
    }

    const points: BrushInputPoint[] = [
      pt(24, 24, 0, 1),
      pt(24, 24, 8, 1),
      pt(24, 24, 16, 1),
    ]
    const liveEngine = createMixedZeroGapEngine()
    const recorder = new TilePatchRecorder({ layerId: 'ink', surface: liveSurface })
    recorder.beginStroke()
    liveEngine.beginStroke({ color: BLACK, baseSize: 12 })
    for (const p of points) {
      for (const d of liveEngine.addPoint(p))
        recorder.paintDab(d, 'normal')
    }
    recorder.endStroke()

    const commit = strokeCommit({
      brushPresetId: 'marker',
      brushContextSnapshot: { color: BLACK, baseSize: 12 },
      events: toSaierStrokeEvents(points),
    })
    replaySaierStroke(commit, {
      engine: createMixedZeroGapEngine(),
      surface: replaySurface,
    })

    expect(replaySurface.readRegion(FULL_RECT)).toEqual(liveSurface.readRegion(FULL_RECT))
    const pxAlpha = alphaAt(replaySurface, 24, 24)
    expect(pxAlpha).toBeGreaterThanOrEqual(125)
    expect(pxAlpha).toBeLessThanOrEqual(131)
  })

  it('versions builtin brush engines at 0.2.0 and preserves 0.1.6-beta.1 legacy pressure defaults on replay', () => {
    const registry = createDefaultBrushEngineRegistry()
    expect(registry.getDescriptor('simple')?.version).toBe(BUILTIN_BRUSH_ENGINE_VERSION)
    expect(registry.getDescriptor('airbrush')?.version).toBe(BUILTIN_BRUSH_ENGINE_VERSION)
    expect(registry.getDescriptor('calligraphy')?.version).toBe(CALLIGRAPHY_ENGINE_VERSION)
    expect(registry.getDescriptor('smudge')?.version).toBe(BUILTIN_BRUSH_ENGINE_VERSION)

    const pointCurve = [
      { x: 0, y: 0 },
      { x: 1, y: 1 },
    ]

    const simplePreset: BrushPreset = {
      id: 'legacy-simple-point-curve',
      name: 'Legacy Simple Point Curve',
      engine: 'simple',
      tipId: 'round-hard',
      size: 6,
      opacity: 1,
      spacing: 0.25,
      hardness: 1,
      pressureCurve: pointCurve,
      taperMinFactor: 0.5,
    }
    const sampleFirstDab = (version: string) => {
      const engine = createBrushEngineFromPreset(simplePreset, { engineVersion: version }, registry)
      engine.beginStroke({ color: BLACK, baseSize: 6 })
      const dabs = engine.addPoint(pt(12, 12, 0, 0.25))
      return dabs[0]!
    }
    // 0.1.6-beta.1: default minSizeRatio=0.2, p=0.25 -> (0.2 + 0.8*0.25)*0.5 * 3 = 0.6 px
    expect(sampleFirstDab(LEGACY_BRUSH_ENGINE_VERSION).radius).toBeCloseTo(0.6, 5)
    // 0.2.0: point-list default minSizeRatio=0, p=0.25 -> (0 + 1*0.25)*0.5 * 3 = 0.375 px
    expect(sampleFirstDab(BUILTIN_BRUSH_ENGINE_VERSION).radius).toBeCloseTo(0.375, 5)

    const airbrushPreset: BrushPreset = {
      id: 'legacy-airbrush-point-curve',
      name: 'Legacy Airbrush Point Curve',
      engine: 'airbrush',
      tipId: 'airbrush-soft',
      size: 20,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.5,
      flow: 0.5,
      pressureCurve: pointCurve,
    }
    const sampleAirbrush = (version: string) => {
      const engine = createBrushEngineFromPreset(airbrushPreset, { engineVersion: version }, registry)
      engine.beginStroke({ color: BLACK, baseSize: 20 })
      return engine.addPoint(pt(24, 24, 0, 0.5))[0]!
    }
    const legacyAir = sampleAirbrush(LEGACY_BRUSH_ENGINE_VERSION)
    const modernAir = sampleAirbrush(BUILTIN_BRUSH_ENGINE_VERSION)
    // Legacy minSizeRatio=0.65 (at p=0.5: 0.825*10 = 8.25) vs v2 minSizeRatio=0 (at p=0.5: 0.5*10 = 5.0)
    expect(legacyAir.radius).toBeCloseTo(8.25, 5)
    expect(modernAir.radius).toBeCloseTo(5.0, 5)
    // Legacy minOpacity=0.015..0.055 (at p=0.5: 0.035) vs v2 minOpacity=0..1 (at p=0.5: 0.5)
    expect(legacyAir.opacity).toBeCloseTo(0.035, 5)
    expect(modernAir.opacity).toBeCloseTo(0.5, 5)

    const smudgePreset: BrushPreset = {
      id: 'legacy-smudge-point-curve',
      name: 'Legacy Smudge Point Curve',
      engine: 'smudge',
      tipId: 'round-soft',
      size: 20,
      opacity: 1,
      spacing: 0.25,
      hardness: 0.5,
      taperIn: 0,
      persistence: 0,
      blending: 0.5,
      pressureCurve: pointCurve,
    }
    const sampleSmudge = (version: string) => {
      const engine = createBrushEngineFromPreset(smudgePreset, { engineVersion: version }, registry)
      if (!isSmudgeBrushEngine(engine))
        throw new Error('expected smudge engine')
      engine.beginStroke({ color: BLACK, baseSize: 20 })
      const dabs = [
        ...engine.addPoint(pt(24, 24, 0, 0.5)),
        ...engine.addPoint(pt(30, 24, 16, 0.5)),
        ...engine.endStroke(),
      ]
      const dab0 = dabs[0]!
      const dab1 = dabs[1]!
      engine.prepareDab(dab0, { r: 1, g: 0, b: 0, a: 1 })
      const prepared1 = engine.prepareDab(dab1, { r: 0, g: 1, b: 0, a: 1 })
      return { dab0, prepared1 }
    }
    const legacySmudge = sampleSmudge(LEGACY_BRUSH_ENGINE_VERSION)
    const modernSmudge = sampleSmudge(BUILTIN_BRUSH_ENGINE_VERSION)
    expect(legacySmudge.dab0.radius).toBeCloseTo(6.0, 5)
    expect(modernSmudge.dab0.radius).toBeCloseTo(5.0, 5)
    expect(legacySmudge.dab0.opacity).toBeCloseTo(1.0, 5)
    expect(modernSmudge.dab0.opacity).toBeCloseTo(0.5, 5)
    // Legacy resolveSmudgeOptions does not map `blending` when `smudge` is omitted (uses DEFAULTS.smudge=1 -> g=1),
    // whereas 0.2.0 maps `blending: 0.5` via resolvePresetMixingDefaults (`g=0.5`).
    expect(legacySmudge.prepared1.color.g).toBeCloseTo(1.0, 5)
    expect(modernSmudge.prepared1.color.g).toBeCloseTo(0.5, 5)
  })

  it('prepares smudge dabs (keepOpacity) and preserves legacy 0.1.6-beta.1 circular sampling in replaySaierStroke', () => {
    // 1. Headless keep-opacity smudge replay must call prepareDab() so transparent pixels keep alpha=0.
    const keepSurface = new TiledSurface({ width: 32, height: 32, tileSize: 16 })
    for (let y = 12; y < 20; y++) {
      for (let x = 4; x < 16; x++)
        keepSurface.writeRegion({ x, y, width: 1, height: 1 }, new Uint8ClampedArray([255, 0, 0, 255]))
    }

    const keepCommit = strokeCommit({
      brushEngine: { id: 'smudge', version: BUILTIN_BRUSH_ENGINE_VERSION },
      brushPresetId: 'keep-opacity-smudge',
      brushContextSnapshot: { color: { r: 0, g: 0, b: 1, a: 1 }, baseSize: 8 },
      events: [
        { kind: 'point', x: 10, y: 16, t: 0, pressure: 1, hasPressure: true },
        { kind: 'point', x: 16, y: 16, t: 8, pressure: 1, hasPressure: true },
        { kind: 'point', x: 24, y: 16, t: 16, pressure: 1, hasPressure: true },
      ],
    })
    replaySaierStroke(keepCommit, {
      engine: new SmudgeEngine({
        spacingRatio: 0.25,
        hardness: 1,
        smudge: 0.8,
        colorAmount: 0.5,
        persistence: 0,
        dilution: 0,
        keepOpacity: true,
        taperIn: 0,
      }),
      surface: keepSurface,
    })
    expect(alphaAt(keepSurface, 24, 16)).toBe(0)
    const paintedPx = keepSurface.readRegion({ x: 14, y: 16, width: 1, height: 1 })
    expect(paintedPx[3]).toBe(255)
    expect(paintedPx[2]).toBeGreaterThan(0)

    // 2. Legacy 0.1.6-beta.1 smudge replay samples a circular footprint even for elliptical dabs,
    // while 0.2.0 samples using roundness.
    const seedSplitStrip = (surface: TiledSurface) => {
      for (let y = 12; y <= 20; y++) {
        for (let x = 10; x <= 26; x++) {
          const px = Math.abs(y - 16) <= 1
            ? new Uint8ClampedArray([255, 0, 0, 255])
            : new Uint8ClampedArray([0, 0, 255, 255])
          surface.writeRegion({ x, y, width: 1, height: 1 }, px)
        }
      }
    }
    const createEllipticalEngine = () => new SmudgeEngine({
      spacingRatio: 0.25,
      hardness: 1,
      roundness: 0.25,
      rotation: 0,
      smudge: 1,
      colorAmount: 0,
      persistence: 0.8,
      dilution: 0,
      taperIn: 0,
    })
    const events = [
      { kind: 'point' as const, x: 18, y: 16.5, t: 0, pressure: 1, hasPressure: true },
      { kind: 'point' as const, x: 24, y: 16.5, t: 8, pressure: 1, hasPressure: true },
      { kind: 'point' as const, x: 30, y: 16.5, t: 16, pressure: 1, hasPressure: true },
    ]
    const modernSurface = new TiledSurface({ width: 48, height: 32, tileSize: 16 })
    const legacySurface = new TiledSurface({ width: 48, height: 32, tileSize: 16 })
    seedSplitStrip(modernSurface)
    seedSplitStrip(legacySurface)

    const modernRes = replaySaierStroke(
      strokeCommit({
        brushEngine: { id: 'smudge', version: BUILTIN_BRUSH_ENGINE_VERSION },
        brushPresetId: 'elliptical-smudge',
        brushContextSnapshot: { color: BLACK, baseSize: 12 },
        events,
      }),
      { engine: createEllipticalEngine(), surface: modernSurface },
    )
    const legacyRes = replaySaierStroke(
      strokeCommit({
        brushEngine: { id: 'smudge', version: LEGACY_BRUSH_ENGINE_VERSION },
        brushPresetId: 'elliptical-smudge',
        brushContextSnapshot: { color: BLACK, baseSize: 12 },
        events,
      }),
      { engine: createEllipticalEngine(), surface: legacySurface },
    )

    expect(modernRes.patchHash).not.toBe(legacyRes.patchHash)
    const modernDest = modernSurface.readRegion({ x: 30, y: 16, width: 1, height: 1 })
    const legacyDest = legacySurface.readRegion({ x: 30, y: 16, width: 1, height: 1 })
    expect(modernDest[0]!).toBeGreaterThan(modernDest[2]!)
    expect(legacyDest[2]!).toBeGreaterThan(modernDest[2]!)

    // 3. Smudge replay with compositeMode 'erase' erases destination pixels even when starting over transparent space.
    const eraseSurface = new TiledSurface({ width: 48, height: 32, tileSize: 16 })
    for (let y = 8; y < 28; y++) {
      for (let x = 20; x < 40; x++) {
        eraseSurface.writeRegion({ x, y, width: 1, height: 1 }, new Uint8ClampedArray([255, 0, 0, 255]))
      }
    }
    const eraseEngine = new SmudgeEngine({
      spacingRatio: 0.25,
      hardness: 1,
      smudge: 1,
      colorAmount: 0,
      persistence: 0.8,
      dilution: 0.25,
      taperIn: 0,
    })
    replaySaierStroke(
      strokeCommit({
        compositeMode: 'erase',
        brushEngine: { id: 'smudge', version: BUILTIN_BRUSH_ENGINE_VERSION },
        brushPresetId: 'watercolor-erase',
        brushContextSnapshot: { color: BLACK, baseSize: 12 },
        events: [
          { kind: 'point', x: 8, y: 16.5, t: 0, pressure: 1, hasPressure: true },
          { kind: 'point', x: 28, y: 16.5, t: 10, pressure: 1, hasPressure: true },
        ],
      }),
      { engine: eraseEngine, surface: eraseSurface },
    )
    expect(alphaAt(eraseSurface, 24, 16)).toBeLessThan(5)
    expect(alphaAt(eraseSurface, 28, 16)).toBeLessThan(20)
    expect(alphaAt(eraseSurface, 28, 26)).toBe(255)

    // 4. Historical 0.1.6-beta.1 engines evaluate non-legacy curve shapes ({ gamma }, soft/firm/cubic/s-curve) linearly.
    const engines: BrushPreset['engine'][] = ['simple', 'smudge', 'airbrush']
    const curves: BrushPreset['pressureCurve'][] = [
      { gamma: 2 },
      'soft',
      'firm',
      'cubic',
      's-curve',
    ]
    for (const engineKind of engines) {
      for (const curve of curves) {
        const basePreset: BrushPreset = {
          id: `legacy-curve-${engineKind}`,
          name: 'Legacy Curve Test',
          engine: engineKind,
          tipId: 'round-hard',
          size: 20,
          opacity: 1,
          spacing: 0.25,
          hardness: 1,
          minSizeRatio: 0,
          maxSizeRatio: 1,
          pressureCurve: curve,
          smudge: engineKind === 'smudge' ? 0.5 : 0,
          colorAmount: 1,
          dilution: 0,
          persistence: 0,
          taperIn: 0,
        }
        const legacyEngine = createBrushEngineFromPreset(basePreset, { engineVersion: LEGACY_BRUSH_ENGINE_VERSION })
        const linearEngine = createBrushEngineFromPreset({ ...basePreset, pressureCurve: 'linear' }, { engineVersion: LEGACY_BRUSH_ENGINE_VERSION })
        const modernEngine = createBrushEngineFromPreset(basePreset, { engineVersion: BUILTIN_BRUSH_ENGINE_VERSION })

        for (const eng of [legacyEngine, linearEngine, modernEngine])
          eng.beginStroke({ color: BLACK, baseSize: 20 })

        const legacyDab = legacyEngine.addPoint(pt(10, 10, 0, 0.25))[0]!
        const linearDab = linearEngine.addPoint(pt(10, 10, 0, 0.25))[0]!
        const modernDab = modernEngine.addPoint(pt(10, 10, 0, 0.25))[0]!
        expect(legacyDab.radius).toBeCloseTo(linearDab.radius, 5)
        expect(modernDab.radius).not.toBeCloseTo(legacyDab.radius, 2)
      }
    }

    // 5. Modern binary smudge sampling matches rasterizer effectiveCoverage with strong paper texture.
    const texId = 'r37-binary-valley-ridge'
    const texData = new Uint8Array(64)
    for (let y = 0; y < 8; y++) {
      for (let x = 0; x < 8; x++)
        texData[y * 8 + x] = x < 4 ? 0 : 255
    }
    registerCustomPaperTexture({
      id: texId,
      seed: 1,
      scale: 1,
      contrast: 0,
      min: 0,
      width: 8,
      height: 8,
      alpha: texData,
    })
    try {
      const surface = new TiledSurface({ width: 32, height: 32, tileSize: 16 })
      for (let y = 0; y < 24; y++) {
        for (let x = 0; x < 24; x++) {
          const isValley = (x % 8) < 3
          const px = isValley
            ? new Uint8ClampedArray([255, 0, 0, 255])
            : new Uint8ClampedArray([0, 0, 255, 255])
          surface.writeRegion({ x, y, width: 1, height: 1 }, px)
        }
      }
      // Multi-pixel binary dab covering valleys (red, effectiveCoverage=0) and ridges (blue, effectiveCoverage=1).
      const multiDab = {
        x: 12,
        y: 12,
        radius: 6,
        opacity: 1,
        hardness: 1,
        color: BLACK,
        binaryMode: true,
        paperTextureId: texId,
        paperTextureStrength: 1,
      }
      const multiSample = surface.sampleRegion({ x: 6, y: 6, width: 12, height: 12 }, { dab: multiDab })
      expect(multiSample.r).toBeLessThan(0.05)
      expect(multiSample.b).toBeGreaterThan(0.9)

      // 1px binary dab centered inside a valley pixel (1, 12) has 0 painted coverage -> 0 sampled alpha.
      const singleDab = {
        x: 1.5,
        y: 12.5,
        radius: 0.5,
        opacity: 1,
        hardness: 1,
        color: BLACK,
        binaryMode: true,
        paperTextureId: texId,
        paperTextureStrength: 1,
      }
      const scratch = new TiledSurface({ width: 32, height: 32, tileSize: 16 })
      const paintedDirty = rasterizeDab(scratch, singleDab, 'normal')
      const singleSample = surface.sampleRegion({ x: 1, y: 12, width: 1, height: 1 }, { dab: singleDab })
      expect(paintedDirty.width).toBe(1)
      expect(alphaAt(scratch, 1, 12)).toBe(0)
      expect(singleSample.a).toBe(0)
    }
    finally {
      unregisterCustomPaperTexture(texId)
    }
  })
})

function pt(x: number, y: number, time: number, pressure: number): BrushInputPoint {
  return { x, y, time, pressure, hasPressure: true, pointerType: 'pen' }
}

function strokeCommit(overrides: Partial<SaierStrokeCommit>): SaierStrokeCommit {
  return {
    schema: SAIER_STROKE_SCHEMA,
    id: 'stroke-1',
    layerId: 'ink',
    paintTarget: 'layer',
    tool: 'brush',
    compositeMode: 'normal',
    brushEngine: { id: 'simple', version: '0.1.6-beta.1' },
    brushPresetId: 'pen',
    brushPresetSnapshot: { id: 'pen' },
    brushContextSnapshot: { color: BLACK, baseSize: 8 },
    inputPipeline: 'resolved-v1',
    events: [],
    ...overrides,
  }
}

function replay(commit: SaierStrokeCommit, createEngine: () => BrushEngine) {
  const surface = new TiledSurface({ width: FULL_RECT.width, height: FULL_RECT.height, tileSize: 16 })
  const result = replaySaierStroke(commit, {
    engine: createEngine(),
    surface,
  })
  return { surface, result }
}

function alphaAt(surface: TiledSurface, x: number, y: number): number {
  return surface.readRegion({ x, y, width: 1, height: 1 })[3]!
}
