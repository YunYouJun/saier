import type { BleedFillMode } from './delivery'

/**
 * Extend pixels from the inner trim rectangle outward into the bleed band in-place.
 *
 * When `mode === 'none'` or both bleed values are <= 0, this is a strict no-op so
 * default exports remain bit-for-bit identical.
 */
export function applyBleedExtensionRgba(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  bleedPxX: number,
  bleedPxY: number,
  mode: BleedFillMode,
): void {
  if (mode === 'none' || width <= 1 || height <= 1)
    return
  if (bleedPxX <= 0 && bleedPxY <= 0)
    return

  const maxX = Math.max(0, Math.floor(width / 2) - 1)
  const maxY = Math.max(0, Math.floor(height / 2) - 1)
  const x0 = Math.min(maxX, Math.max(0, Math.round(bleedPxX)))
  const y0 = Math.min(maxY, Math.max(0, Math.round(bleedPxY)))
  const x1 = width - 1 - x0
  const y1 = height - 1 - y0
  if (x0 === 0 && y0 === 0)
    return
  if (x0 > x1 || y0 > y1)
    return

  const mapCoord = (v: number, lo: number, hi: number): number => {
    if (v >= lo && v <= hi)
      return v
    if (mode === 'edge')
      return v < lo ? lo : hi
    const reflected = v < lo ? lo + (lo - v) : hi - (v - hi)
    return Math.min(hi, Math.max(lo, reflected))
  }

  for (let y = 0; y < height; y++) {
    const sy = mapCoord(y, y0, y1)
    const rowOff = y * width
    const srcRowOff = sy * width
    const yOutside = y < y0 || y > y1
    if (!yOutside) {
      // Left bleed strip
      for (let x = 0; x < x0; x++) {
        const sx = mapCoord(x, x0, x1)
        const dst = (rowOff + x) * 4
        const src = (srcRowOff + sx) * 4
        rgba[dst] = rgba[src]!
        rgba[dst + 1] = rgba[src + 1]!
        rgba[dst + 2] = rgba[src + 2]!
        rgba[dst + 3] = rgba[src + 3]!
      }
      // Right bleed strip
      for (let x = x1 + 1; x < width; x++) {
        const sx = mapCoord(x, x0, x1)
        const dst = (rowOff + x) * 4
        const src = (srcRowOff + sx) * 4
        rgba[dst] = rgba[src]!
        rgba[dst + 1] = rgba[src + 1]!
        rgba[dst + 2] = rgba[src + 2]!
        rgba[dst + 3] = rgba[src + 3]!
      }
    }
    else {
      // Full top / bottom bleed strips
      for (let x = 0; x < width; x++) {
        const sx = mapCoord(x, x0, x1)
        const dst = (rowOff + x) * 4
        const src = (srcRowOff + sx) * 4
        rgba[dst] = rgba[src]!
        rgba[dst + 1] = rgba[src + 1]!
        rgba[dst + 2] = rgba[src + 2]!
        rgba[dst + 3] = rgba[src + 3]!
      }
    }
  }
}
