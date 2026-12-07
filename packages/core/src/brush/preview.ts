import type { BrushDab, BrushInputPoint, RGBA } from '../types'
import type { BrushEngineFromPresetOptions, BrushEngineRegistry, BrushPreset } from './BrushPreset'
import { fromCircle } from '../math'
import { rasterizeDab, TiledSurface } from '../surface'
import { isTickableBrushEngine } from './AirbrushEngine'
import { createBrushEngineFromPreset, createDefaultBrushEngineRegistry } from './BrushPreset'
import { isSmudgeBrushEngine } from './SmudgeEngine'

export interface BrushPreviewOptions {
  width?: number
  height?: number
  color?: RGBA
  /** Optional secondary color used for smudge/blender background test band. */
  secondaryColor?: RGBA
  /** Override base brush size in preview coordinates (defaults to auto-scaled from preset.size). */
  baseSize?: number
  engineOptions?: BrushEngineFromPresetOptions
  engineRegistry?: BrushEngineRegistry
}

export interface BrushPreviewResult {
  width: number
  height: number
  /** Premultiplied RGBA bytes (`width * height * 4`). */
  premultipliedPixels: Uint8ClampedArray
  /** Straight RGBA bytes (`width * height * 4`), ready for `new ImageData(...)`. */
  pixels: Uint8ClampedArray
}

export const CANONICAL_PREVIEW_STROKE_ID = 'canonical-s-v1'

const DEFAULT_COLOR: RGBA = { r: 0.14, g: 0.17, b: 0.24, a: 1 }
const DEFAULT_SECONDARY: RGBA = { r: 0.94, g: 0.42, b: 0.32, a: 1 }

/**
 * Deterministically renders an honest S-curve pressure stroke preview on an
 * offscreen {@link TiledSurface}. Smudge-capable engines pre-seed a two-tone
 * color band and run dab-interleaved sampling so blending behavior is visible.
 */
export function renderBrushPreview(
  preset: BrushPreset,
  options: BrushPreviewOptions = {},
): BrushPreviewResult {
  const width = Math.max(48, Math.round(options.width ?? 260))
  const height = Math.max(24, Math.round(options.height ?? 68))
  const color = options.color ?? DEFAULT_COLOR
  const secondary = options.secondaryColor ?? DEFAULT_SECONDARY
  const registry = options.engineRegistry ?? createDefaultBrushEngineRegistry()

  const surface = new TiledSurface({ width, height, tileSize: 128 })
  const scaledBaseSize = options.baseSize ?? Math.max(3, Math.min(height * 0.44, preset.size * 0.85))
  const engineOptions: BrushEngineFromPresetOptions = {
    ...options.engineOptions,
    baseSize: scaledBaseSize,
  }

  let engine
  try {
    engine = createBrushEngineFromPreset(preset, engineOptions, registry)
  }
  catch {
    const empty = new Uint8ClampedArray(width * height * 4)
    return { width, height, premultipliedPixels: empty, pixels: new Uint8ClampedArray(empty) }
  }

  const smudgeEngine = isSmudgeBrushEngine(engine) ? engine : null
  if (smudgeEngine)
    seedSmudgeBackdrop(surface, width, height, color, secondary)

  const points = buildCanonicalSCurvePoints(width, height)
  engine.beginStroke({ color, baseSize: scaledBaseSize })

  const applyDabs = (dabs: BrushDab[]) => {
    for (const dab of dabs) {
      if (smudgeEngine) {
        const sample = surface.sampleRegion(
          fromCircle(dab.x, dab.y, dab.radius),
          { dab },
        )
        rasterizeDab(surface, smudgeEngine.prepareDab(dab, sample), 'normal')
      }
      else {
        rasterizeDab(surface, dab, 'normal')
      }
    }
  }

  for (const pt of points) {
    applyDabs(engine.addPoint(pt))
    if (isTickableBrushEngine(engine))
      applyDabs(engine.tick(pt.time + 8))
  }
  applyDabs(engine.endStroke())

  const premultipliedPixels = surface.readRegion({ x: 0, y: 0, width, height })
  const pixels = unpremultiplyRgba(premultipliedPixels)
  return {
    width,
    height,
    premultipliedPixels,
    pixels,
  }
}

export function unpremultiplyRgba(premultiplied: Uint8ClampedArray): Uint8ClampedArray {
  const out = new Uint8ClampedArray(premultiplied.length)
  for (let i = 0; i < premultiplied.length; i += 4) {
    const a = premultiplied[i + 3]!
    if (a === 0)
      continue
    if (a === 255) {
      out[i] = premultiplied[i]!
      out[i + 1] = premultiplied[i + 1]!
      out[i + 2] = premultiplied[i + 2]!
      out[i + 3] = 255
      continue
    }
    const inv = 255 / a
    out[i] = Math.min(255, Math.round(premultiplied[i]! * inv))
    out[i + 1] = Math.min(255, Math.round(premultiplied[i + 1]! * inv))
    out[i + 2] = Math.min(255, Math.round(premultiplied[i + 2]! * inv))
    out[i + 3] = a
  }
  return out
}

function buildCanonicalSCurvePoints(width: number, height: number): BrushInputPoint[] {
  const steps = 44
  const padX = Math.max(12, width * 0.08)
  const spanX = Math.max(24, width - padX * 2)
  const midY = height * 0.5
  const ampY = Math.max(6, height * 0.25)

  const points: BrushInputPoint[] = []
  for (let i = 0; i <= steps; i++) {
    const t = i / steps
    const x = padX + spanX * t
    const y = midY - Math.sin(t * Math.PI * 2) * ampY
    // S-profile pressure: light lead-in -> bold crest -> delicate waist -> bold second crest -> taper out
    const envelope = Math.sin(t * Math.PI)
    const doublePulse = 0.72 + 0.28 * Math.cos(t * Math.PI * 2.5 - 0.6)
    const pressure = Math.max(0.06, Math.min(0.98, envelope * doublePulse))
    points.push({
      x,
      y,
      pressure,
      hasPressure: true,
      pointerType: 'pen',
      time: i * 12,
    })
  }
  return points
}

function seedSmudgeBackdrop(
  surface: TiledSurface,
  width: number,
  height: number,
  primary: RGBA,
  secondary: RGBA,
): void {
  const cy = height * 0.5
  const r = Math.max(8, height * 0.28)
  const startX = width * 0.14
  const midX = width * 0.5
  const endX = width * 0.86

  for (let i = 0; i <= 10; i++) {
    const t = i / 10
    rasterizeDab(surface, {
      x: startX + (midX - startX) * t,
      y: cy,
      radius: r,
      opacity: 0.78,
      hardness: 0.45,
      color: primary,
    }, 'normal')
  }
  for (let i = 0; i <= 10; i++) {
    const t = i / 10
    rasterizeDab(surface, {
      x: midX + (endX - midX) * t,
      y: cy,
      radius: r,
      opacity: 0.78,
      hardness: 0.45,
      color: secondary,
    }, 'normal')
  }
}
