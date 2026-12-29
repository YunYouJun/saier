function clamp01(v: number): number {
  return v < 0 ? 0 : v > 1 ? 1 : v
}

/**
 * Deterministic print-friendly sRGB -> CMYK conversion using smooth GCR black generation
 * and a 300% total area coverage (TAC) ceiling approximating Japan Color 2001 Coated.
 *
 * Returns byte values `[C, M, Y, K]` in `0..255`.
 */
export function srgbToCmyk(r: number, g: number, b: number): [number, number, number, number] {
  const rn = clamp01(r / 255)
  const gn = clamp01(g / 255)
  const bn = clamp01(b / 255)

  let c = 1 - rn
  let m = 1 - gn
  let y = 1 - bn
  const kRaw = Math.min(c, m, y)

  const k = kRaw <= 0.15
    ? 0
    : Math.min(0.95, ((kRaw - 0.15) / 0.85) ** 1.35 * 0.92)

  const ucr = k * 0.85
  const denom = 1 - ucr
  if (denom > 1e-6) {
    c = clamp01((c - ucr) / denom)
    m = clamp01((m - ucr) / denom)
    y = clamp01((y - ucr) / denom)
  }
  else {
    c = 0
    m = 0
    y = 0
  }

  const cmy = c + m + y
  const maxCmy = Math.max(0, 3.0 - k)
  if (cmy > maxCmy && cmy > 1e-6) {
    const scale = maxCmy / cmy
    c *= scale
    m *= scale
    y *= scale
  }

  return [
    Math.round(c * 255),
    Math.round(m * 255),
    Math.round(y * 255),
    Math.round(k * 255),
  ]
}

/**
 * Convert an RGBA8 image buffer into interleaved CMYK8 bytes (`width * height * 4`).
 * When `matteWhite` is true (default), transparent pixels are composited over white paper.
 */
export function rgbaToCmykBytes(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  matteWhite = true,
): Uint8Array<ArrayBuffer> {
  const total = width * height
  const out = new Uint8Array(total * 4)
  for (let i = 0; i < total; i++) {
    const o = i * 4
    let r = rgba[o]!
    let g = rgba[o + 1]!
    let b = rgba[o + 2]!
    const a = rgba[o + 3]!
    if (matteWhite && a < 255) {
      const af = a / 255
      const inv = 1 - af
      r = Math.round(r * af + 255 * inv)
      g = Math.round(g * af + 255 * inv)
      b = Math.round(b * af + 255 * inv)
    }
    const [c, m, y, k] = srgbToCmyk(r, g, b)
    out[o] = c
    out[o + 1] = m
    out[o + 2] = y
    out[o + 3] = k
  }
  return out
}
