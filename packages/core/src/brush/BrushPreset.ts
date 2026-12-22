import type { PressureCurveConfig, PressureCurveGamma } from '../input'
import type { BrushDabBlendMode, BrushEngine } from '../types'
import type { AirbrushEngineOptions } from './AirbrushEngine'
import type { CalligraphyEngineOptions } from './CalligraphyEngine'
import type { PressureFallbackMode, SimpleBrushEngineOptions } from './SimpleBrushEngine'
import type { SmudgeEngineOptions } from './SmudgeEngine'
import { AirbrushEngine } from './AirbrushEngine'
import {
  CALLIGRAPHY_ENGINE_VERSION,
  CalligraphyEngine,
  LEGACY_CALLIGRAPHY_ENGINE_VERSION,
} from './CalligraphyEngine'
import { SimpleBrushEngine } from './SimpleBrushEngine'
import { SmudgeEngine } from './SmudgeEngine'

/** Current semantic version for built-in web brush engines. */
export const BUILTIN_BRUSH_ENGINE_VERSION = '0.2.0'
/** Pre-0.2.0 legacy version preserved for historical stroke replay compatibility. */
export const LEGACY_BRUSH_ENGINE_VERSION = '0.1.6-beta.1'

export type BuiltinBrushPresetId
  = | 'pen'
    | 'pencil'
    | 'marker'
    | 'airbrush'
    | 'calligraphy'
    | 'smudge'
    | 'blender'
    | 'watercolor'
    | 'flat-oil'
    | 'charcoal'
    | 'foliage-scatter'

export type BrushPresetId = BuiltinBrushPresetId | (string & {})

export type BrushPresetSource = 'builtin' | 'custom' | 'external' | 'mypaint' | 'marketplace' | 'remix'

export type BrushLicense = 'CC0-1.0' | 'CC-BY-4.0' | 'CC-BY-SA-4.0' | 'CC-BY-NC-4.0' | 'MPL-2.0' | 'custom'

export type BrushSupportPlatform
  = | 'afdian'
    | 'kofi'
    | 'gumroad'
    | 'booth'
    | 'patreon'
    | 'github-sponsors'
    | 'website'

export interface BrushSupportLink {
  platform: BrushSupportPlatform
  url: string
  label?: string
}

export type BrushDistributionMode = 'free' | 'sample'

export interface BrushAuthor {
  name: string
  handle?: string
  url?: string
  supportLinks?: BrushSupportLink[]
}

export interface BrushRemixSource {
  presetId: string
  name: string
  author?: string
  packageHash?: string
}

export type BrushCapability
  = | 'bitmap-tip'
    | 'custom-paper'
    | 'dynamics-jitter'
    | 'angle-follow'
    | 'scatter'
    | 'color-jitter'
    | 'dual-brush'
    | 'smudge'
    | 'wet-edge'
    | 'pressure-curves'
    | 'airbrush-flow'
    | 'calligraphy-velocity'
    | 'tilt-dynamics'
    | 'water-diffusion'
    | 'impasto'
    | 'binary-mode'

export type DualBrushBlendMode = 'multiply' | 'subtract' | 'min' | 'overlay'

export type BuiltinBrushPresetEngine = 'simple' | 'airbrush' | 'calligraphy' | 'smudge'

export type BrushPresetEngine = BuiltinBrushPresetEngine | (string & {})

export interface BrushEngineDescriptor {
  id: BrushPresetEngine
  label?: string
  /** Semantic version of the brush engine runtime implementation. */
  version?: string
  /**
   * Engine needs read access to committed canvas pixels, so it only works on
   * surface backends that implement `sampleRegion`.
   */
  requiresSurfaceSampler?: boolean
  /** The engine exposes the P7 mixing controls in UI packages. */
  supportsMixingControls?: boolean
  /** Experimental engines are available but should be surfaced as unstable. */
  experimental?: boolean
}

export interface BrushEngineFactoryContext {
  preset: BrushPreset
  options: BrushEngineFromPresetOptions
}

export type BrushEngineFactory = (context: BrushEngineFactoryContext) => BrushEngine

export interface BrushEngineRegistration extends BrushEngineDescriptor {
  create: BrushEngineFactory
}

interface BrushEngineRegistryEntry {
  descriptor: BrushEngineDescriptor
  create: BrushEngineFactory
}

export interface BrushPreset {
  id: BrushPresetId
  name: string
  icon?: string
  group?: string
  sortOrder?: number
  toolHint?: string
  source?: BrushPresetSource
  custom?: boolean
  tags?: string[]
  description?: string
  author?: BrushAuthor
  license?: BrushLicense
  version?: string
  remixedFrom?: BrushRemixSource
  capabilities?: BrushCapability[]
  engine: BrushPresetEngine
  tipId: string
  /** Default brush diameter in document pixels. */
  size: number
  /** Default stroke opacity multiplier `0..1`. */
  opacity: number
  spacing: number
  hardness: number
  /** Ellipse roundness `0.05..1` (`1` = circle). */
  roundness?: number
  /** Rotate tip along stroke tangent direction. */
  angleFollow?: boolean
  /** Perpendicular scatter multiplier relative to dab radius. */
  scatter?: number
  /** Tangential scatter multiplier relative to dab radius. */
  scatterAlong?: number
  /** Deterministic per-dab size jitter `0..1`. */
  sizeJitter?: number
  /** Deterministic per-dab opacity jitter `0..1`. */
  opacityJitter?: number
  /** Deterministic per-dab angle jitter `0..1`. */
  angleJitter?: number
  /** Deterministic per-dab hue jitter `0..1`. */
  hueJitter?: number
  /** Deterministic per-dab saturation jitter `0..1`. */
  saturationJitter?: number
  /** Deterministic per-dab lightness jitter `0..1`. */
  lightnessJitter?: number
  /** Deterministic per-dab foreground/background color mix jitter `0..1`. */
  fgBgJitter?: number
  /** Pressure-driven foreground/background or hue/value color shift `-1..1`. */
  colorPressureShift?: number
  /** Velocity-driven foreground/background or hue/value color shift `-1..1`. */
  colorVelocityShift?: number
  /** Secondary dual-brush tip id. */
  dualTipId?: string
  /** Secondary dual-brush tip scale relative to primary dab size `0.1..4`. */
  dualTipScale?: number
  /** Secondary dual-brush tip scatter multiplier `0..2`. */
  dualTipScatter?: number
  /** Secondary dual-brush tip rotation in radians. */
  dualTipRotation?: number
  /** Secondary dual-brush modulation strength `0..1`. */
  dualTipStrength?: number
  /** Secondary dual-brush alpha blend mode. */
  dualTipBlend?: DualBrushBlendMode
  /** Deterministic PRNG seed for jitter & scatter. */
  seed?: number
  /** Lossless 64-bit unsigned PRNG seed as 1-16 hex digits (without `0x` prefix). */
  seedHex?: string
  /** Canvas pickup amount for future smudge / color-mixing engines, `0..1`. */
  smudge?: number
  /** Brush's own color contribution when mixing sampled color, `0..1`. */
  colorAmount?: number
  /** Pigment dilution / wetness, `0..1`; `0` preserves current stamp behavior. */
  dilution?: number
  /** Smudge bucket memory / drag length, `0..1`. */
  persistence?: number
  /** Wet-edge strength, `0..1`; `0` disables wet-edge behavior. */
  wetEdge?: number
  /** Preserve existing alpha / keep opacity during wet mixing. */
  keepOpacity?: boolean
  /** Binary aliased 0/1 coverage mode (`0%` AA fringe). */
  binaryMode?: boolean
  /** Canvas blending weight for SAI2-style wet mixing, `0..1`. */
  blending?: number
  /** Minimum mixing pressure floor `0..0.99`. */
  mixPressureFloor?: number
  /** Light-pressure fresh color load reduction `0..1`. */
  pressureColorLoad?: number
  /** Light-pressure canvas blending increase `0..1`. */
  pressureBlending?: number
  /** Light-pressure dilution increase `0..1`. */
  pressureDilution?: number
  /** Per-dab pigment deposit strength, `0..1`; omitted means full density. */
  density?: number
  /** Optical pigment mixing strength, `0..1`; `0` disables pigment mixing. */
  pigmentMix?: number
  /** Pigment mixing luminance preservation factor, `0..1`. */
  pigmentLuminancePreserve?: number
  /** Watercolor carrier fluid amount, `0..1`; `0` disables fluid simulation. */
  waterAmount?: number
  /** Watercolor capillary diffusion rate, `0..1`. */
  waterDiffusion?: number
  /** Paper-tooth pigment settling / granulation strength, `0..1`. */
  granulation?: number
  /** Drying rim / backrun edge concentration strength, `0..1`. */
  backrunStrength?: number
  /** Impasto paint pile height / thickness contribution, `0..1`; `0` disables relief. */
  impastoDepth?: number
  /** Impasto specular glossiness for directional relief shading, `0..1`. */
  impastoGloss?: number
  /** Tilt magnitude contribution to dab size expansion, `0..2`. */
  tiltSize?: number
  /** Tilt magnitude contribution to footprint flattening (side-shading), `0..1`. */
  tiltRoundness?: number
  /** Stylus azimuth rotation blend strength, `0..1`. */
  tiltAngleFollow?: number
  /** Tilt + low-pressure coupled scatter boost, `0..2`. */
  tiltScatter?: number
  /** Tilt + low-pressure coupled paper tooth density boost, `0..1`. */
  tiltTextureDensity?: number
  /** Paper texture id used by later paper-grain coverage modulation. */
  paperTextureId?: string
  /** Paper texture coverage modulation strength, `0..1`; `0` disables paper. */
  paperTextureStrength?: number
  /** Paper texture tiling scale, `0.1..16`; omitted means `1`. */
  paperTextureScale?: number
  /** Dabs per second; used by airbrush. */
  flow?: number
  minSizeRatio?: number
  maxSizeRatio?: number
  minOpacity?: number
  maxOpacity?: number
  sizeCurve?: PressureCurveConfig
  opacityCurve?: PressureCurveConfig
  pressureCurve?: PressureCurveConfig
  pressureFallback?: PressureFallbackMode
  taperIn?: number
  taperOut?: number
  taperMinFactor?: number
  rotation?: number
  blendMode?: BrushDabBlendMode
  simple?: SimpleBrushEngineOptions
  airbrush?: AirbrushEngineOptions
  calligraphy?: CalligraphyEngineOptions
}

export interface BrushPresetSummary {
  id: BrushPresetId
  name: string
  icon?: string
  group?: string
  sortOrder?: number
  toolHint?: string
  source?: BrushPresetSource
  custom?: boolean
  tags?: string[]
  engine: BrushPresetEngine
  tipId: string
  /** Default brush diameter in document pixels, useful for compact UI previews. */
  size?: number
  /** Default stroke opacity multiplier `0..1`, useful for compact UI previews. */
  opacity?: number
  /** Default hardness `0..1`, useful for compact UI previews. */
  hardness?: number
  /** Optical pigment mixing strength, `0..1`. */
  pigmentMix?: number
  /** Pigment mixing luminance preservation factor, `0..1`. */
  pigmentLuminancePreserve?: number
  /** Watercolor carrier fluid amount, `0..1`. */
  waterAmount?: number
  /** Watercolor capillary diffusion rate, `0..1`. */
  waterDiffusion?: number
  /** Paper-tooth pigment settling / granulation strength, `0..1`. */
  granulation?: number
  /** Drying rim / backrun edge concentration strength, `0..1`. */
  backrunStrength?: number
  /** Impasto paint pile height / thickness contribution, `0..1`. */
  impastoDepth?: number
  /** Impasto specular glossiness for directional relief shading, `0..1`. */
  impastoGloss?: number
  /** Deterministic per-dab foreground/background color mix jitter `0..1`. */
  fgBgJitter?: number
  /** Pressure-driven color shift `-1..1`. */
  colorPressureShift?: number
  /** Velocity-driven color shift `-1..1`. */
  colorVelocityShift?: number
  /** Secondary dual-brush tip id. */
  dualTipId?: string
  /** Secondary dual-brush tip scale relative to primary dab size `0.1..4`. */
  dualTipScale?: number
  /** Secondary dual-brush tip scatter multiplier `0..2`. */
  dualTipScatter?: number
  /** Secondary dual-brush tip rotation in radians. */
  dualTipRotation?: number
  /** Secondary dual-brush modulation strength `0..1`. */
  dualTipStrength?: number
  /** Secondary dual-brush alpha blend mode. */
  dualTipBlend?: DualBrushBlendMode
  author?: BrushAuthor
  license?: BrushLicense
  description?: string
  remixedFrom?: BrushRemixSource
  capabilities?: BrushCapability[]
  binaryMode?: boolean
  engineAvailable?: boolean
  engineLabel?: string
  requiresSurfaceSampler?: boolean
  supportsMixingControls?: boolean
  experimental?: boolean
}

export interface BrushEngineFromPresetOptions {
  opacity?: number
  spacing?: number
  hardness?: number
  flow?: number
  baseSize?: number
  tipId?: string
  roundness?: number
  rotation?: number
  angleFollow?: boolean
  scatter?: number
  scatterAlong?: number
  sizeJitter?: number
  opacityJitter?: number
  angleJitter?: number
  hueJitter?: number
  saturationJitter?: number
  lightnessJitter?: number
  seed?: number
  pressureFallback?: PressureFallbackMode
  smudge?: number
  colorAmount?: number
  dilution?: number
  persistence?: number
  wetEdge?: number
  density?: number
  tiltSize?: number
  tiltRoundness?: number
  tiltAngleFollow?: number
  tiltScatter?: number
  tiltTextureDensity?: number
  paperTextureId?: string
  paperTextureStrength?: number
  paperTextureScale?: number
  binaryMode?: boolean
  keepOpacity?: boolean
  mixPressureFloor?: number
  pressureColorLoad?: number
  pressureBlending?: number
  pressureDilution?: number
  /** Recorded stroke engine version used to select replay compatibility behavior. */
  engineVersion?: string
}

export const DEFAULT_BRUSH_PRESET_ID: BuiltinBrushPresetId = 'pen'

export const DEFAULT_BRUSH_PRESETS: readonly BrushPreset[] = [
  {
    id: 'pen',
    name: 'Pen',
    group: 'Sketching',
    source: 'builtin',
    engine: 'simple',
    tipId: 'round-hard',
    size: 10,
    opacity: 1,
    spacing: 0.22,
    hardness: 0,
    minSizeRatio: 0.18,
    maxSizeRatio: 1,
    minOpacity: 0.85,
    maxOpacity: 1,
    sizeCurve: 'linear',
    opacityCurve: 'ease-out',
    taperMinFactor: 0.18,
  },
  {
    id: 'pencil',
    name: 'Pencil',
    group: 'Sketching',
    source: 'builtin',
    engine: 'simple',
    tipId: 'pencil-grain',
    size: 14,
    opacity: 0.72,
    spacing: 0.32,
    hardness: 0.36,
    minSizeRatio: 0.35,
    maxSizeRatio: 1,
    minOpacity: 0.12,
    maxOpacity: 0.55,
    sizeCurve: 'ease-out',
    opacityCurve: 'ease-in',
    pressureFallback: 'velocity',
    tiltSize: 0.9,
    tiltRoundness: 0.65,
    tiltAngleFollow: 1,
    tiltScatter: 0.25,
    tiltTextureDensity: 0.7,
  },
  {
    id: 'marker',
    name: 'Marker',
    group: 'Inking',
    source: 'builtin',
    engine: 'simple',
    tipId: 'marker-chisel',
    size: 22,
    opacity: 0.62,
    spacing: 0.18,
    hardness: 0.16,
    minSizeRatio: 0.72,
    maxSizeRatio: 1,
    minOpacity: 0.28,
    maxOpacity: 0.42,
    opacityCurve: 'linear',
    blendMode: 'max-alpha',
    rotation: -Math.PI / 7,
    tiltSize: 0.35,
    tiltRoundness: 0.35,
    tiltAngleFollow: 0.9,
  },
  {
    id: 'airbrush',
    name: 'Airbrush',
    group: 'Painting',
    source: 'builtin',
    engine: 'airbrush',
    tipId: 'airbrush-soft',
    size: 34,
    opacity: 0.75,
    spacing: 0.5,
    hardness: 0.9,
    flow: 28,
    minSizeRatio: 0.7,
    maxSizeRatio: 1,
    minOpacity: 0.015,
    maxOpacity: 0.055,
  },
  {
    id: 'calligraphy',
    name: 'Calligraphy',
    group: 'Inking',
    source: 'builtin',
    engine: 'calligraphy',
    tipId: 'calligraphy-round',
    size: 28,
    opacity: 1,
    spacing: 0.35,
    hardness: 0.25,
    minSizeRatio: 0.15,
    maxSizeRatio: 1,
    minOpacity: 0.35,
    maxOpacity: 1,
  },
  {
    id: 'smudge',
    name: 'Smudge',
    group: 'Blending',
    source: 'builtin',
    engine: 'smudge',
    tipId: 'round-soft',
    size: 32,
    opacity: 0.9,
    spacing: 0.18,
    hardness: 0.7,
    minSizeRatio: 0.85,
    maxSizeRatio: 1,
    minOpacity: 0.8,
    maxOpacity: 1,
    smudge: 1,
    colorAmount: 0,
    persistence: 0.86,
    density: 0.75,
    dilution: 0.18,
  },
  {
    id: 'blender',
    name: 'Blender',
    group: 'Blending',
    source: 'builtin',
    engine: 'smudge',
    tipId: 'round-soft',
    size: 40,
    opacity: 0.85,
    spacing: 0.2,
    hardness: 0.78,
    minSizeRatio: 0.9,
    maxSizeRatio: 1,
    minOpacity: 0.75,
    maxOpacity: 1,
    smudge: 0.75,
    colorAmount: 0.12,
    persistence: 0.78,
    density: 0.55,
    dilution: 0.28,
  },
  {
    id: 'watercolor',
    name: 'Watercolor',
    group: 'Painting',
    source: 'builtin',
    engine: 'smudge',
    tipId: 'round-soft',
    size: 36,
    opacity: 0.78,
    spacing: 0.16,
    hardness: 0.82,
    minSizeRatio: 0.88,
    maxSizeRatio: 1,
    minOpacity: 0.72,
    maxOpacity: 1,
    smudge: 0.65,
    colorAmount: 0.38,
    persistence: 0.72,
    density: 0.6,
    dilution: 0.42,
    wetEdge: 0.72,
    paperTextureId: 'cold-press',
    paperTextureStrength: 0.45,
  },
  {
    id: 'flat-oil',
    name: 'Flat Oil',
    group: 'Painting',
    source: 'builtin',
    engine: 'simple',
    tipId: 'flat-bristle',
    size: 28,
    opacity: 0.92,
    spacing: 0.14,
    hardness: 0.24,
    roundness: 0.68,
    angleFollow: true,
    angleJitter: 0.04,
    sizeJitter: 0.06,
    minSizeRatio: 0.55,
    maxSizeRatio: 1,
    minOpacity: 0.72,
    maxOpacity: 1,
    paperTextureId: 'canvas-weave',
    paperTextureStrength: 0.28,
    paperTextureScale: 1,
    tiltSize: 0.8,
    tiltRoundness: 0.6,
    tiltAngleFollow: 1,
    tiltTextureDensity: 0.25,
    tags: ['painting', 'oil', 'bristle'],
  },
  {
    id: 'charcoal',
    name: 'Charcoal',
    group: 'Sketching',
    source: 'builtin',
    engine: 'simple',
    tipId: 'charcoal-rough',
    size: 22,
    opacity: 0.78,
    spacing: 0.2,
    hardness: 0.35,
    roundness: 0.82,
    angleFollow: true,
    angleJitter: 0.18,
    opacityJitter: 0.12,
    minSizeRatio: 0.45,
    maxSizeRatio: 1,
    minOpacity: 0.2,
    maxOpacity: 0.85,
    paperTextureId: 'rough',
    paperTextureStrength: 0.58,
    paperTextureScale: 1.2,
    tiltSize: 1.15,
    tiltRoundness: 0.72,
    tiltAngleFollow: 1,
    tiltScatter: 0.4,
    tiltTextureDensity: 0.85,
    tags: ['sketch', 'charcoal', 'texture'],
  },
  {
    id: 'foliage-scatter',
    name: 'Foliage Scatter',
    group: 'Texture',
    source: 'builtin',
    engine: 'simple',
    tipId: 'speckle-scatter',
    size: 32,
    opacity: 0.86,
    spacing: 0.48,
    hardness: 0.2,
    scatter: 0.85,
    sizeJitter: 0.38,
    opacityJitter: 0.22,
    angleJitter: 0.8,
    hueJitter: 0.08,
    saturationJitter: 0.12,
    lightnessJitter: 0.14,
    seed: 2026,
    minSizeRatio: 0.45,
    maxSizeRatio: 1,
    minOpacity: 0.5,
    maxOpacity: 1,
    tags: ['fx', 'scatter', 'foliage'],
  },
]

export class BrushPresetRegistry {
  private readonly presets = new Map<BrushPresetId, BrushPreset>()

  constructor(presets: readonly BrushPreset[] = []) {
    for (const preset of presets)
      this.register(preset)
  }

  register(preset: BrushPreset): void {
    this.presets.set(preset.id, clonePreset(preset))
  }

  unregister(id: BrushPresetId): boolean {
    return this.presets.delete(id)
  }

  get(id: BrushPresetId): BrushPreset | undefined {
    const preset = this.presets.get(id)
    return preset ? clonePreset(preset) : undefined
  }

  require(id: BrushPresetId): BrushPreset {
    const preset = this.get(id)
    if (!preset)
      throw new Error(`Unknown brush preset: ${id}`)
    return preset
  }

  list(): BrushPreset[] {
    return [...this.presets.values()].map(clonePreset)
  }

  summaries(engineRegistry = createDefaultBrushEngineRegistry()): BrushPresetSummary[] {
    return this.list().map(preset => toBrushPresetSummary(preset, engineRegistry))
  }
}

export function createDefaultBrushPresetRegistry(): BrushPresetRegistry {
  return new BrushPresetRegistry(DEFAULT_BRUSH_PRESETS)
}

export class BrushEngineRegistry {
  private readonly engines = new Map<BrushPresetEngine, BrushEngineRegistryEntry>()

  constructor(engines: readonly BrushEngineRegistration[] = []) {
    for (const engine of engines)
      this.register(engine)
  }

  register(engine: BrushEngineRegistration): void {
    const { create, ...descriptor } = engine
    this.engines.set(engine.id, {
      descriptor: cloneBrushEngineDescriptor(descriptor),
      create,
    })
  }

  unregister(id: BrushPresetEngine): boolean {
    return this.engines.delete(id)
  }

  has(id: BrushPresetEngine): boolean {
    return this.engines.has(id)
  }

  getDescriptor(id: BrushPresetEngine): BrushEngineDescriptor | undefined {
    const entry = this.engines.get(id)
    return entry ? cloneBrushEngineDescriptor(entry.descriptor) : undefined
  }

  list(): BrushEngineDescriptor[] {
    return [...this.engines.values()].map(entry => cloneBrushEngineDescriptor(entry.descriptor))
  }

  create(preset: BrushPreset, options: BrushEngineFromPresetOptions = {}): BrushEngine {
    const entry = this.engines.get(preset.engine)
    if (!entry)
      throw new Error(`No brush engine registered for preset engine: ${preset.engine}`)
    return entry.create({ preset: clonePreset(preset), options: { ...options } })
  }
}

export function createDefaultBrushEngineRegistry(): BrushEngineRegistry {
  return new BrushEngineRegistry([
    {
      id: 'simple',
      label: 'Simple',
      version: BUILTIN_BRUSH_ENGINE_VERSION,
      create: ({ preset, options }) => new SimpleBrushEngine(resolveSimpleOptions(preset, options)),
    },
    {
      id: 'airbrush',
      label: 'Airbrush',
      version: BUILTIN_BRUSH_ENGINE_VERSION,
      create: ({ preset, options }) => new AirbrushEngine(resolveAirbrushOptions(preset, options)),
    },
    {
      id: 'calligraphy',
      label: 'Calligraphy',
      version: CALLIGRAPHY_ENGINE_VERSION,
      create: ({ preset, options }) => new CalligraphyEngine(resolveCalligraphyOptions(preset, options)),
    },
    {
      id: 'smudge',
      label: 'Smudge',
      version: BUILTIN_BRUSH_ENGINE_VERSION,
      requiresSurfaceSampler: true,
      supportsMixingControls: true,
      create: ({ preset, options }) => new SmudgeEngine(resolveSmudgeOptions(preset, options)),
    },
  ])
}

export function inferBrushCapabilities(preset: BrushPreset): BrushCapability[] {
  const caps = new Set<BrushCapability>(preset.capabilities ?? [])
  if (preset.engine === 'smudge')
    caps.add('smudge')
  if (preset.engine === 'airbrush')
    caps.add('airbrush-flow')
  if (preset.engine === 'calligraphy')
    caps.add('calligraphy-velocity')
  if ((preset.wetEdge ?? 0) > 0)
    caps.add('wet-edge')
  if (preset.angleFollow)
    caps.add('angle-follow')
  if ((preset.scatter ?? 0) > 0 || (preset.scatterAlong ?? 0) > 0)
    caps.add('scatter')
  if ((preset.sizeJitter ?? 0) > 0 || (preset.opacityJitter ?? 0) > 0 || (preset.angleJitter ?? 0) > 0)
    caps.add('dynamics-jitter')
  if (
    (preset.hueJitter ?? 0) > 0
    || (preset.saturationJitter ?? 0) > 0
    || (preset.lightnessJitter ?? 0) > 0
    || (preset.fgBgJitter ?? 0) > 0
    || Math.abs(preset.colorPressureShift ?? 0) > 0
    || Math.abs(preset.colorVelocityShift ?? 0) > 0
  ) {
    caps.add('color-jitter')
  }
  if (Boolean(preset.dualTipId) && (preset.dualTipStrength ?? 0) > 0)
    caps.add('dual-brush')
  if (preset.sizeCurve || preset.opacityCurve || preset.pressureCurve)
    caps.add('pressure-curves')
  if (preset.paperTextureId && (preset.paperTextureStrength ?? 0) > 0)
    caps.add('custom-paper')
  if (
    (preset.engine === 'simple' || preset.engine === 'smudge')
    && (
      (preset.tiltSize ?? 0) > 0
      || (preset.tiltRoundness ?? 0) > 0
      || (preset.tiltAngleFollow ?? 0) > 0
      || (preset.tiltScatter ?? 0) > 0
      || (preset.tiltTextureDensity ?? 0) > 0
    )
  ) {
    caps.add('tilt-dynamics')
  }
  if (
    (preset.waterAmount ?? 0) > 0
    || (preset.waterDiffusion ?? 0) > 0
    || (preset.granulation ?? 0) > 0
    || (preset.backrunStrength ?? 0) > 0
  ) {
    caps.add('water-diffusion')
  }
  if ((preset.impastoDepth ?? 0) > 0)
    caps.add('impasto')
  if (preset.binaryMode === true)
    caps.add('binary-mode')
  return [...caps]
}

export function toBrushPresetSummary(
  preset: BrushPreset,
  engineRegistry = createDefaultBrushEngineRegistry(),
): BrushPresetSummary {
  const descriptor = engineRegistry.getDescriptor(preset.engine)
  return {
    id: preset.id,
    name: preset.name,
    ...(preset.icon ? { icon: preset.icon } : {}),
    group: preset.group,
    ...(preset.sortOrder !== undefined ? { sortOrder: preset.sortOrder } : {}),
    ...(preset.toolHint ? { toolHint: preset.toolHint } : {}),
    source: preset.source,
    custom: preset.custom,
    tags: preset.tags ? [...preset.tags] : undefined,
    engine: preset.engine,
    tipId: preset.tipId,
    size: preset.size,
    opacity: preset.opacity,
    hardness: preset.hardness,
    ...(preset.pigmentMix !== undefined ? { pigmentMix: preset.pigmentMix } : {}),
    ...(preset.pigmentLuminancePreserve !== undefined ? { pigmentLuminancePreserve: preset.pigmentLuminancePreserve } : {}),
    ...(preset.waterAmount !== undefined ? { waterAmount: preset.waterAmount } : {}),
    ...(preset.waterDiffusion !== undefined ? { waterDiffusion: preset.waterDiffusion } : {}),
    ...(preset.granulation !== undefined ? { granulation: preset.granulation } : {}),
    ...(preset.backrunStrength !== undefined ? { backrunStrength: preset.backrunStrength } : {}),
    ...(preset.impastoDepth !== undefined ? { impastoDepth: preset.impastoDepth } : {}),
    ...(preset.impastoGloss !== undefined ? { impastoGloss: preset.impastoGloss } : {}),
    ...(preset.fgBgJitter !== undefined ? { fgBgJitter: preset.fgBgJitter } : {}),
    ...(preset.colorPressureShift !== undefined ? { colorPressureShift: preset.colorPressureShift } : {}),
    ...(preset.colorVelocityShift !== undefined ? { colorVelocityShift: preset.colorVelocityShift } : {}),
    ...(preset.dualTipId !== undefined ? { dualTipId: preset.dualTipId } : {}),
    ...(preset.dualTipScale !== undefined ? { dualTipScale: preset.dualTipScale } : {}),
    ...(preset.dualTipScatter !== undefined ? { dualTipScatter: preset.dualTipScatter } : {}),
    ...(preset.dualTipRotation !== undefined ? { dualTipRotation: preset.dualTipRotation } : {}),
    ...(preset.dualTipStrength !== undefined ? { dualTipStrength: preset.dualTipStrength } : {}),
    ...(preset.dualTipBlend !== undefined ? { dualTipBlend: preset.dualTipBlend } : {}),
    ...(preset.author ? { author: { ...preset.author } } : {}),
    ...(preset.license ? { license: preset.license } : {}),
    ...(preset.description ? { description: preset.description } : {}),
    ...(preset.remixedFrom ? { remixedFrom: { ...preset.remixedFrom } } : {}),
    ...(preset.binaryMode !== undefined ? { binaryMode: preset.binaryMode } : {}),
    capabilities: inferBrushCapabilities(preset),
    engineAvailable: Boolean(descriptor),
    engineLabel: descriptor?.label,
    requiresSurfaceSampler: descriptor?.requiresSurfaceSampler ?? false,
    supportsMixingControls: descriptor?.supportsMixingControls ?? false,
    experimental: descriptor?.experimental ?? false,
  }
}

export function isSyncableBrushPreset(preset: BrushPreset): boolean {
  return preset.custom === true && preset.source !== 'builtin'
}

export interface ResolvedPresetMixingDefaults {
  smudge: number
  colorAmount: number
  persistence: number
  density: number
  dilution: number
}

/**
 * Resolve effective wet-mixing defaults for a preset across both UI state
 * (`PainterController`) and engine creation (`SmudgeEngine`).
 */
export function resolvePresetMixingDefaults(preset: BrushPreset): ResolvedPresetMixingDefaults {
  const isSmudgeEngine = preset.engine === 'smudge'
  const isBlurRole = preset.toolHint?.toLowerCase() === 'blur'
  const hasExplicitLowWebSmudge = preset.smudge !== undefined
    && preset.smudge <= 0.05
    && (preset.blending === undefined || Math.abs(preset.blending - preset.smudge) <= 1e-6)
  const authoredSmudge = preset.blending ?? preset.smudge
  const useBlurFallback = isSmudgeEngine
    && isBlurRole
    && !hasExplicitLowWebSmudge
    && (authoredSmudge ?? 0) <= 0.05

  const smudge = useBlurFallback
    ? 0.85
    : authoredSmudge ?? (isSmudgeEngine ? 1 : 0)
  const colorAmount = useBlurFallback
    ? 0
    : preset.colorAmount ?? (isSmudgeEngine ? 0 : 1)
  const persistence = useBlurFallback && !(preset.persistence && preset.persistence > 0)
    ? 0.55
    : preset.persistence ?? (isSmudgeEngine ? 0.82 : 0)
  const density = preset.density ?? (isSmudgeEngine ? 0.7 : 1)
  const dilution = preset.dilution ?? (isSmudgeEngine ? 0.15 : 0)

  return {
    smudge: clamp01(smudge),
    colorAmount: clamp01(colorAmount),
    persistence: clamp01(persistence),
    density: clamp01(density),
    dilution: clamp01(dilution),
  }
}

export function createBrushEngineFromPreset(
  preset: BrushPreset,
  options: BrushEngineFromPresetOptions = {},
  engineRegistry = createDefaultBrushEngineRegistry(),
): BrushEngine {
  return engineRegistry.create(preset, options)
}

function resolveCurveBounds(
  specific: PressureCurveConfig | undefined,
  fallback: PressureCurveConfig | undefined,
): { min?: number, max?: number } {
  const readGammaBounds = (cfg: PressureCurveConfig | undefined): { min?: number, max?: number } => {
    if (typeof cfg !== 'object' || cfg === null || Array.isArray(cfg) || !('gamma' in cfg))
      return {}
    const obj = cfg as PressureCurveGamma
    return {
      min: typeof obj.min === 'number' && Number.isFinite(obj.min) ? clamp01(obj.min) : undefined,
      max: typeof obj.max === 'number' && Number.isFinite(obj.max)
        ? Math.max(0, Math.min(4, obj.max))
        : undefined,
    }
  }
  return readGammaBounds(specific !== undefined ? specific : fallback)
}

function resolveClampedBounds(
  explicitMin: number | undefined,
  explicitMax: number | undefined,
  curveBounds: { min?: number, max?: number },
  defaultMin: number,
  defaultMax: number,
  maxCap: number,
): { min: number, max: number } {
  const rawMax = explicitMax ?? curveBounds.max
  const max = rawMax !== undefined ? Math.max(0, Math.min(maxCap, rawMax)) : defaultMax
  const rawMin = explicitMin ?? curveBounds.min
  const min = rawMin !== undefined ? clamp01(rawMin) : Math.min(defaultMin, max)
  return { min, max }
}

function isPointListCurve(
  specific: PressureCurveConfig | undefined,
  fallback: PressureCurveConfig | undefined,
): boolean {
  const active = specific !== undefined ? specific : fallback
  return Array.isArray(active) && active.length > 0
}

function isLegacyEngineVersion(version: string | undefined): boolean {
  return version === LEGACY_BRUSH_ENGINE_VERSION
}

function sanitizeLegacyPressureCurve(
  config: PressureCurveConfig | undefined,
): PressureCurveConfig | undefined {
  if (config === undefined || typeof config === 'function' || Array.isArray(config))
    return config
  if (config === 'linear' || config === 'ease-in' || config === 'ease-out' || config === 'ease-in-out')
    return config
  return 'linear'
}

function withLegacyCurvesIfNeeded<T extends {
  pressureCurve?: PressureCurveConfig
  sizeCurve?: PressureCurveConfig
  opacityCurve?: PressureCurveConfig
}>(resolved: T, legacy: boolean): T {
  if (!legacy)
    return resolved
  return {
    ...resolved,
    pressureCurve: sanitizeLegacyPressureCurve(resolved.pressureCurve),
    sizeCurve: sanitizeLegacyPressureCurve(resolved.sizeCurve),
    opacityCurve: sanitizeLegacyPressureCurve(resolved.opacityCurve),
  }
}

function resolveSimpleOptions(
  preset: BrushPreset,
  options: BrushEngineFromPresetOptions,
): SimpleBrushEngineOptions {
  const opacity = clamp01(options.opacity ?? preset.opacity)
  const baseSize = options.baseSize ?? preset.size
  const legacy = isLegacyEngineVersion(options.engineVersion)
  const sizeRatios = legacy
    ? { min: preset.minSizeRatio, max: preset.maxSizeRatio }
    : resolveClampedBounds(
        preset.minSizeRatio,
        preset.maxSizeRatio,
        resolveCurveBounds(preset.sizeCurve, preset.pressureCurve),
        isPointListCurve(preset.sizeCurve, preset.pressureCurve) ? 0 : 0.2,
        1,
        4,
      )
  const opacityRatios = legacy
    ? { min: preset.minOpacity ?? 1, max: preset.maxOpacity ?? 1 }
    : resolveClampedBounds(
        preset.minOpacity,
        preset.maxOpacity,
        resolveCurveBounds(preset.opacityCurve, preset.pressureCurve),
        isPointListCurve(preset.opacityCurve, preset.pressureCurve) ? 0 : 1,
        1,
        1,
      )
  return withLegacyCurvesIfNeeded({
    spacingRatio: options.spacing ?? preset.spacing,
    minSizeRatio: sizeRatios.min,
    maxSizeRatio: sizeRatios.max,
    minOpacity: opacityRatios.min * opacity,
    maxOpacity: opacityRatios.max * opacity,
    hardness: options.hardness ?? preset.hardness,
    tipId: options.tipId ?? preset.tipId,
    roundness: options.roundness ?? preset.roundness,
    blendMode: preset.blendMode,
    rotation: options.rotation ?? preset.rotation,
    angleFollow: options.angleFollow ?? preset.angleFollow,
    scatter: options.scatter ?? preset.scatter,
    scatterAlong: options.scatterAlong ?? preset.scatterAlong,
    sizeJitter: options.sizeJitter ?? preset.sizeJitter,
    opacityJitter: options.opacityJitter ?? preset.opacityJitter,
    angleJitter: options.angleJitter ?? preset.angleJitter,
    hueJitter: options.hueJitter ?? preset.hueJitter,
    saturationJitter: options.saturationJitter ?? preset.saturationJitter,
    lightnessJitter: options.lightnessJitter ?? preset.lightnessJitter,
    seed: options.seed ?? preset.seed,
    density: options.density ?? preset.density,
    dilution: options.dilution ?? preset.dilution,
    wetEdge: options.wetEdge ?? preset.wetEdge,
    tiltSize: options.tiltSize ?? preset.tiltSize,
    tiltRoundness: options.tiltRoundness ?? preset.tiltRoundness,
    tiltAngleFollow: options.tiltAngleFollow ?? preset.tiltAngleFollow,
    tiltScatter: options.tiltScatter ?? preset.tiltScatter,
    tiltTextureDensity: options.tiltTextureDensity ?? preset.tiltTextureDensity,
    paperTextureId: options.paperTextureId ?? preset.paperTextureId,
    paperTextureStrength: options.paperTextureStrength ?? preset.paperTextureStrength,
    paperTextureScale: options.paperTextureScale ?? preset.paperTextureScale,
    ...(legacy ? {} : { binaryMode: options.binaryMode ?? preset.binaryMode }),
    pressureCurve: preset.pressureCurve,
    sizeCurve: preset.sizeCurve,
    opacityCurve: preset.opacityCurve,
    pressureFallback: options.pressureFallback ?? preset.pressureFallback,
    taperIn: preset.taperIn ?? baseSize,
    taperOut: preset.taperOut ?? baseSize,
    taperMinFactor: preset.taperMinFactor,
    ...preset.simple,
  }, legacy)
}

function resolveSmudgeOptions(
  preset: BrushPreset,
  options: BrushEngineFromPresetOptions,
): SmudgeEngineOptions {
  const opacity = clamp01(options.opacity ?? preset.opacity)
  const baseSize = options.baseSize ?? preset.size
  const legacy = isLegacyEngineVersion(options.engineVersion)
  const mixing = legacy ? null : resolvePresetMixingDefaults(preset)
  const sizeRatios = legacy
    ? { min: preset.minSizeRatio, max: preset.maxSizeRatio }
    : resolveClampedBounds(
        preset.minSizeRatio,
        preset.maxSizeRatio,
        resolveCurveBounds(preset.sizeCurve, preset.pressureCurve),
        isPointListCurve(preset.sizeCurve, preset.pressureCurve) ? 0 : 0.2,
        1,
        4,
      )
  const opacityRatios = legacy
    ? { min: preset.minOpacity ?? 1, max: preset.maxOpacity ?? 1 }
    : resolveClampedBounds(
        preset.minOpacity,
        preset.maxOpacity,
        resolveCurveBounds(preset.opacityCurve, preset.pressureCurve),
        isPointListCurve(preset.opacityCurve, preset.pressureCurve) ? 0 : 1,
        1,
        1,
      )
  return withLegacyCurvesIfNeeded({
    spacingRatio: options.spacing ?? preset.spacing,
    minSizeRatio: sizeRatios.min,
    maxSizeRatio: sizeRatios.max,
    minOpacity: opacityRatios.min * opacity,
    maxOpacity: opacityRatios.max * opacity,
    hardness: options.hardness ?? preset.hardness,
    tipId: options.tipId ?? preset.tipId,
    roundness: options.roundness ?? preset.roundness,
    rotation: options.rotation ?? preset.rotation,
    angleFollow: options.angleFollow ?? preset.angleFollow,
    scatter: options.scatter ?? preset.scatter,
    scatterAlong: options.scatterAlong ?? preset.scatterAlong,
    sizeJitter: options.sizeJitter ?? preset.sizeJitter,
    opacityJitter: options.opacityJitter ?? preset.opacityJitter,
    angleJitter: options.angleJitter ?? preset.angleJitter,
    hueJitter: options.hueJitter ?? preset.hueJitter,
    saturationJitter: options.saturationJitter ?? preset.saturationJitter,
    lightnessJitter: options.lightnessJitter ?? preset.lightnessJitter,
    seed: options.seed ?? preset.seed,
    pressureCurve: preset.pressureCurve,
    sizeCurve: preset.sizeCurve,
    opacityCurve: preset.opacityCurve,
    pressureFallback: options.pressureFallback ?? preset.pressureFallback,
    taperIn: preset.taperIn ?? baseSize,
    taperOut: preset.taperOut ?? baseSize,
    taperMinFactor: preset.taperMinFactor,
    smudge: options.smudge ?? (mixing ? mixing.smudge : preset.smudge),
    colorAmount: options.colorAmount ?? (mixing ? mixing.colorAmount : preset.colorAmount),
    persistence: options.persistence ?? (mixing ? mixing.persistence : preset.persistence),
    density: options.density ?? (mixing ? mixing.density : preset.density),
    dilution: options.dilution ?? (mixing ? mixing.dilution : preset.dilution),
    wetEdge: options.wetEdge ?? preset.wetEdge,
    tiltSize: options.tiltSize ?? preset.tiltSize,
    tiltRoundness: options.tiltRoundness ?? preset.tiltRoundness,
    tiltAngleFollow: options.tiltAngleFollow ?? preset.tiltAngleFollow,
    tiltScatter: options.tiltScatter ?? preset.tiltScatter,
    tiltTextureDensity: options.tiltTextureDensity ?? preset.tiltTextureDensity,
    paperTextureId: options.paperTextureId ?? preset.paperTextureId,
    paperTextureStrength: options.paperTextureStrength ?? preset.paperTextureStrength,
    paperTextureScale: options.paperTextureScale ?? preset.paperTextureScale,
    ...(legacy
      ? {}
      : {
          binaryMode: options.binaryMode ?? preset.binaryMode,
          keepOpacity: options.keepOpacity ?? preset.keepOpacity,
          mixPressureFloor: options.mixPressureFloor ?? preset.mixPressureFloor,
          pressureColorLoad: options.pressureColorLoad ?? preset.pressureColorLoad,
          pressureBlending: options.pressureBlending ?? preset.pressureBlending,
          pressureDilution: options.pressureDilution ?? preset.pressureDilution,
        }),
    ...preset.simple,
  }, legacy)
}

function resolveAirbrushOptions(
  preset: BrushPreset,
  options: BrushEngineFromPresetOptions,
): AirbrushEngineOptions {
  const opacity = clamp01(options.opacity ?? preset.opacity)
  const legacy = isLegacyEngineVersion(options.engineVersion)
  const sizeRatios = legacy
    ? { min: preset.minSizeRatio, max: preset.maxSizeRatio }
    : resolveClampedBounds(
        preset.minSizeRatio,
        preset.maxSizeRatio,
        resolveCurveBounds(preset.sizeCurve, preset.pressureCurve),
        isPointListCurve(preset.sizeCurve, preset.pressureCurve) ? 0 : 0.65,
        1,
        4,
      )
  const opacityRatios = legacy
    ? { min: preset.minOpacity ?? 0.015, max: preset.maxOpacity ?? 0.055 }
    : resolveClampedBounds(
        preset.minOpacity,
        preset.maxOpacity,
        resolveCurveBounds(preset.opacityCurve, preset.pressureCurve),
        isPointListCurve(preset.opacityCurve, preset.pressureCurve) ? 0 : 0.015,
        isPointListCurve(preset.opacityCurve, preset.pressureCurve) ? 1 : 0.055,
        1,
      )
  return withLegacyCurvesIfNeeded({
    flowRate: options.flow ?? preset.flow,
    spacingRatio: options.spacing ?? preset.spacing,
    minSizeRatio: sizeRatios.min,
    maxSizeRatio: sizeRatios.max,
    minOpacity: opacityRatios.min * opacity,
    maxOpacity: opacityRatios.max * opacity,
    hardness: options.hardness ?? preset.hardness,
    tipId: preset.tipId,
    ...(legacy ? {} : { binaryMode: options.binaryMode ?? preset.binaryMode }),
    pressureCurve: preset.pressureCurve,
    sizeCurve: preset.sizeCurve,
    opacityCurve: preset.opacityCurve,
    ...preset.airbrush,
  }, legacy)
}

function resolveCalligraphyOptions(
  preset: BrushPreset,
  options: BrushEngineFromPresetOptions,
): CalligraphyEngineOptions {
  const opacity = clamp01(options.opacity ?? preset.opacity)
  const compatibilityMode = preset.calligraphy?.compatibilityMode
    ?? (options.engineVersion === LEGACY_CALLIGRAPHY_ENGINE_VERSION ? 'v1' : 'v2')
  if (compatibilityMode === 'v1') {
    return {
      spacingRatio: options.spacing ?? preset.spacing,
      minSizeRatio: preset.minSizeRatio,
      maxSizeRatio: preset.maxSizeRatio,
      minOpacity: (preset.minOpacity ?? 0.35) * opacity,
      maxOpacity: (preset.maxOpacity ?? 1) * opacity,
      hardness: options.hardness ?? preset.hardness,
      tipId: preset.tipId,
      ...preset.calligraphy,
      compatibilityMode: 'v1',
    }
  }

  const sizeBounds = resolveCurveBounds(preset.sizeCurve, preset.pressureCurve)
  const opacityBounds = resolveCurveBounds(preset.opacityCurve, preset.pressureCurve)
  const sizeIsPoints = isPointListCurve(preset.sizeCurve, preset.pressureCurve)
  const opacityIsPoints = isPointListCurve(preset.opacityCurve, preset.pressureCurve)
  const sizeRatios = resolveClampedBounds(preset.minSizeRatio, preset.maxSizeRatio, sizeBounds, sizeIsPoints ? 0 : 0.15, 1, 4)
  const opacityRatios = resolveClampedBounds(preset.minOpacity, preset.maxOpacity, opacityBounds, opacityIsPoints ? 0 : 0.35, 1, 1)
  return {
    spacingRatio: options.spacing ?? preset.spacing,
    minSizeRatio: sizeRatios.min,
    maxSizeRatio: sizeRatios.max,
    minOpacity: opacityRatios.min * opacity,
    maxOpacity: opacityRatios.max * opacity,
    hardness: options.hardness ?? preset.hardness,
    tipId: preset.tipId,
    binaryMode: options.binaryMode ?? preset.binaryMode,
    pressureCurve: preset.pressureCurve,
    sizeCurve: preset.sizeCurve,
    opacityCurve: preset.opacityCurve,
    ...preset.calligraphy,
    compatibilityMode,
  }
}

/** Return a defensive copy of a brush preset and its nested option objects. */
export function clonePreset(preset: BrushPreset): BrushPreset {
  return {
    ...preset,
    tags: preset.tags ? [...preset.tags] : undefined,
    author: preset.author
      ? {
          ...preset.author,
          ...(preset.author.supportLinks ? { supportLinks: preset.author.supportLinks.map(link => ({ ...link })) } : {}),
        }
      : undefined,
    remixedFrom: preset.remixedFrom ? { ...preset.remixedFrom } : undefined,
    capabilities: preset.capabilities ? [...preset.capabilities] : undefined,
    sizeCurve: clonePressureCurveConfig(preset.sizeCurve),
    opacityCurve: clonePressureCurveConfig(preset.opacityCurve),
    pressureCurve: clonePressureCurveConfig(preset.pressureCurve),
    simple: preset.simple ? { ...preset.simple } : undefined,
    airbrush: preset.airbrush ? { ...preset.airbrush } : undefined,
    calligraphy: preset.calligraphy ? { ...preset.calligraphy } : undefined,
  }
}

function cloneBrushEngineDescriptor(descriptor: BrushEngineDescriptor): BrushEngineDescriptor {
  return { ...descriptor }
}

function clonePressureCurveConfig(config: PressureCurveConfig | undefined): PressureCurveConfig | undefined {
  if (Array.isArray(config))
    return config.map(point => ({ ...point }))
  if (config && typeof config === 'object')
    return { ...config }
  return config
}

function clamp01(value: number): number {
  if (value < 0)
    return 0
  if (value > 1)
    return 1
  return value
}
