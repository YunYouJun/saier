import type {
  BrushContext,
  BrushDab,
  BrushEngine,
  BrushInputPoint,
  RGBA,
} from '../types'
import type { SimpleBrushEngineOptions } from './SimpleBrushEngine'
import { SimpleBrushEngine } from './SimpleBrushEngine'

export interface SmudgeEngineOptions extends SimpleBrushEngineOptions {
  /** How strongly each sample refreshes the smudge bucket. */
  smudge?: number
  /** Brush color contribution, `0` = pure smudge, `1` = pure paint. */
  colorAmount?: number
  /** Bucket memory, `0` = short drag, `1` = longest drag. */
  persistence?: number
  /** Per-dab pigment deposit strength. */
  density?: number
  /** Per-dab dilution / wetness. */
  dilution?: number
  /** Wet-edge pigment buildup. */
  wetEdge?: number
  /** Paper texture id used to modulate dab coverage. */
  paperTextureId?: string
  /** Paper texture modulation strength. */
  paperTextureStrength?: number
  /** Paper texture tiling scale. */
  paperTextureScale?: number
  /** When true, compositing preserves existing destination alpha (keep opacity). */
  keepOpacity?: boolean
  /** Minimum stylus pressure required before pigment pickup rises above the floor, `0..0.99`. */
  mixPressureFloor?: number
  /** Light-pressure fresh color load reduction, `0..1`. */
  pressureColorLoad?: number
  /** Light-pressure canvas blending increase, `0..1`. */
  pressureBlending?: number
  /** Light-pressure dilution increase, `0..1`. */
  pressureDilution?: number
}

export interface SmudgeBrushEngine extends BrushEngine {
  prepareDab: (dab: BrushDab, sample: RGBA) => BrushDab
}

interface ResolvedSmudgeEngineOptions {
  smudge: number
  colorAmount: number
  persistence: number
  density: number
  dilution: number
  wetEdge: number
  paperTextureId?: string
  paperTextureStrength: number
  paperTextureScale: number
  keepOpacity: boolean
  mixPressureFloor: number
  pressureColorLoad: number
  pressureBlending: number
  pressureDilution: number
}

const DEFAULTS: ResolvedSmudgeEngineOptions = {
  smudge: 1,
  colorAmount: 0,
  persistence: 0.82,
  density: 0.7,
  dilution: 0.15,
  wetEdge: 0,
  paperTextureStrength: 0,
  paperTextureScale: 1,
  keepOpacity: false,
  mixPressureFloor: 0,
  pressureColorLoad: 0,
  pressureBlending: 0,
  pressureDilution: 0,
}

/**
 * Color-smudge brush. Geometry is delegated to SimpleBrushEngine; color is
 * resolved one dab at a time by sampling the target surface and updating a
 * deterministic smudge bucket.
 */
export class SmudgeEngine implements SmudgeBrushEngine {
  private readonly geometry: SimpleBrushEngine
  private readonly options: ResolvedSmudgeEngineOptions

  private ctx: BrushContext | null = null
  private bucket: RGBA | null = null

  constructor(options: SmudgeEngineOptions = {}) {
    this.geometry = new SimpleBrushEngine(options)
    this.options = {
      smudge: clamp01(options.smudge ?? DEFAULTS.smudge),
      colorAmount: clamp01(options.colorAmount ?? DEFAULTS.colorAmount),
      persistence: clamp01(options.persistence ?? DEFAULTS.persistence),
      density: clamp01(options.density ?? DEFAULTS.density),
      dilution: clamp01(options.dilution ?? DEFAULTS.dilution),
      wetEdge: clamp01(options.wetEdge ?? DEFAULTS.wetEdge),
      paperTextureId: options.paperTextureId,
      paperTextureStrength: clamp01(options.paperTextureStrength ?? DEFAULTS.paperTextureStrength),
      paperTextureScale: Math.max(0.1, Math.min(16, options.paperTextureScale ?? DEFAULTS.paperTextureScale)),
      keepOpacity: Boolean(options.keepOpacity ?? DEFAULTS.keepOpacity),
      mixPressureFloor: Math.max(0, Math.min(0.99, options.mixPressureFloor ?? DEFAULTS.mixPressureFloor)),
      pressureColorLoad: clamp01(options.pressureColorLoad ?? DEFAULTS.pressureColorLoad),
      pressureBlending: clamp01(options.pressureBlending ?? DEFAULTS.pressureBlending),
      pressureDilution: clamp01(options.pressureDilution ?? DEFAULTS.pressureDilution),
    }
  }

  beginStroke(ctx: BrushContext): void {
    this.ctx = ctx
    this.bucket = null
    this.geometry.beginStroke(ctx)
  }

  addPoint(point: BrushInputPoint): BrushDab[] {
    return this.geometry.addPoint(point)
  }

  endStroke(): BrushDab[] {
    return this.geometry.endStroke()
  }

  prepareDab(dab: BrushDab, sample: RGBA): BrushDab {
    if (!this.ctx)
      throw new Error('SmudgeEngine.prepareDab called before beginStroke')

    const rawPressure = clamp01(dab.pressure ?? 1)
    const mixFloor = this.options.mixPressureFloor
    const mixPressure = mixFloor > 0
      ? clamp01((rawPressure - mixFloor) / (1 - mixFloor))
      : rawPressure
    let blending = this.options.smudge
    let dilution = this.options.dilution
    let colorAmount = this.options.colorAmount
    if (
      this.options.pressureColorLoad > 0
      || this.options.pressureBlending > 0
      || this.options.pressureDilution > 0
    ) {
      const light = 1 - mixPressure
      colorAmount = clamp01(colorAmount * (1 - light * this.options.pressureColorLoad))
      blending = clamp01(blending + (1 - blending) * (light * this.options.pressureBlending))
      dilution = clamp01(dilution + (1 - dilution) * (light * this.options.pressureDilution))
    }

    this.bucket = this.nextBucket(sample, blending)
    const color = mixRGBA(this.bucket, this.ctx.color, colorAmount)

    return {
      ...dab,
      color,
      density: this.options.density,
      dilution,
      wetEdge: this.options.wetEdge,
      paperTextureId: this.options.paperTextureId,
      paperTextureStrength: dab.paperTextureStrength ?? this.options.paperTextureStrength,
      ...(Math.abs(this.options.paperTextureScale - 1) > 1e-4 ? { paperTextureScale: this.options.paperTextureScale } : {}),
      ...(this.options.keepOpacity || dab.keepOpacity ? { keepOpacity: true } : {}),
      blendMode: 'source-over',
    }
  }

  private nextBucket(sample: RGBA, smudgeWeight: number): RGBA {
    const cleanSample = normalizeRGBA(sample)
    if (!this.bucket)
      return cleanSample

    const sampleInfluence = smudgeWeight * (1 - this.options.persistence)
    return mixRGBA(this.bucket, cleanSample, sampleInfluence)
  }
}

export function isSmudgeBrushEngine(engine: BrushEngine): engine is SmudgeBrushEngine {
  return typeof (engine as Partial<SmudgeBrushEngine>).prepareDab === 'function'
}

function mixRGBA(a: RGBA, b: RGBA, t: number): RGBA {
  const f = clamp01(t)
  return {
    r: lerp(a.r, b.r, f),
    g: lerp(a.g, b.g, f),
    b: lerp(a.b, b.b, f),
    a: lerp(a.a, b.a, f),
  }
}

function normalizeRGBA(color: RGBA): RGBA {
  return {
    r: clamp01(color.r),
    g: clamp01(color.g),
    b: clamp01(color.b),
    a: clamp01(color.a),
  }
}

function lerp(a: number, b: number, t: number): number {
  return a + (b - a) * t
}

function clamp01(value: number): number {
  if (value < 0)
    return 0
  if (value > 1)
    return 1
  return value
}
