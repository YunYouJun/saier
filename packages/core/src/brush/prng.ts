import type { RGBA } from '../types'

export interface DeterministicBrushRng {
  /** Uniform pseudo-random number in `[0, 1)`. */
  next: () => number
  /** Uniform pseudo-random number in `[-1, 1)`. */
  nextSigned: () => number
}

export interface ColorJitterOptions {
  hueJitter?: number
  saturationJitter?: number
  lightnessJitter?: number
}

const DEFAULT_SEED = 0x9E3779B9

/**
 * Mulberry32 deterministic PRNG for brush jitter and scatter.
 * Never delegates to `Math.random()` or `Date.now()`.
 */
export function createBrushRng(seed = DEFAULT_SEED): DeterministicBrushRng {
  let state = (Math.floor(seed) >>> 0) || DEFAULT_SEED

  const next = (): number => {
    state = (state + 0x6D2B79F5) >>> 0
    let t = Math.imul(state ^ (state >>> 15), 1 | state)
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296
  }

  return {
    next,
    nextSigned: () => next() * 2 - 1,
  }
}

export function applyColorJitter(
  color: RGBA,
  rng: DeterministicBrushRng,
  options: ColorJitterOptions,
): RGBA {
  const hueJitter = clamp01(options.hueJitter ?? 0)
  const satJitter = clamp01(options.saturationJitter ?? 0)
  const lightJitter = clamp01(options.lightnessJitter ?? 0)
  if (hueJitter <= 0 && satJitter <= 0 && lightJitter <= 0)
    return { ...color }

  const [h, s, l] = rgbToHsl(clamp01(color.r), clamp01(color.g), clamp01(color.b))
  const dh = hueJitter > 0 ? rng.nextSigned() * hueJitter * 0.5 : 0
  const ds = satJitter > 0 ? rng.nextSigned() * satJitter * 0.5 : 0
  const dl = lightJitter > 0 ? rng.nextSigned() * lightJitter * 0.5 : 0

  const nextH = wrap01(h + dh)
  const nextS = clamp01(s + ds)
  const nextL = clamp01(l + dl)
  const [r, g, b] = hslToRgb(nextH, nextS, nextL)
  return { r, g, b, a: clamp01(color.a) }
}

function rgbToHsl(r: number, g: number, b: number): [number, number, number] {
  const max = Math.max(r, g, b)
  const min = Math.min(r, g, b)
  const l = (max + min) / 2
  if (max === min)
    return [0, 0, l]

  const d = max - min
  const s = l > 0.5 ? d / (2 - max - min) : d / (max + min)
  let h = 0
  switch (max) {
    case r:
      h = (g - b) / d + (g < b ? 6 : 0)
      break
    case g:
      h = (b - r) / d + 2
      break
    default:
      h = (r - g) / d + 4
      break
  }
  return [h / 6, s, l]
}

function hslToRgb(h: number, s: number, l: number): [number, number, number] {
  if (s === 0)
    return [l, l, l]

  const q = l < 0.5 ? l * (1 + s) : l + s - l * s
  const p = 2 * l - q
  return [
    hueToRgb(p, q, h + 1 / 3),
    hueToRgb(p, q, h),
    hueToRgb(p, q, h - 1 / 3),
  ]
}

function hueToRgb(p: number, q: number, tInput: number): number {
  let t = tInput
  if (t < 0)
    t += 1
  if (t > 1)
    t -= 1
  if (t < 1 / 6)
    return p + (q - p) * 6 * t
  if (t < 1 / 2)
    return q
  if (t < 2 / 3)
    return p + (q - p) * (2 / 3 - t) * 6
  return p
}

function wrap01(value: number): number {
  const mod = value % 1
  return mod < 0 ? mod + 1 : mod
}

function clamp01(value: number): number {
  if (value < 0)
    return 0
  if (value > 1)
    return 1
  return value
}
