/**
 * Generate a choked white-ink spot mask (solid white where artwork alpha passes threshold,
 * transparent elsewhere) suitable for acrylic / UV print delivery.
 */
export function generateWhiteInkRgba(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  chokePx = 1,
  alphaThreshold = 38,
): Uint8ClampedArray<ArrayBuffer> {
  const total = width * height
  const base = new Uint8Array(total)
  let baseCount = 0
  for (let i = 0; i < total; i++) {
    if (rgba[i * 4 + 3]! >= alphaThreshold) {
      base[i] = 1
      baseCount++
    }
  }

  let mask = base
  const r = Math.min(8, Math.max(0, Math.round(chokePx)))
  if (r > 0 && baseCount > 0) {
    // Separable 2-pass binary erosion using prefix sums for O(width * height) speed.
    const hPass = new Uint8Array(total)
    const rowPrefix = new Int32Array(width + 1)
    for (let y = 0; y < height; y++) {
      const row = y * width
      rowPrefix[0] = 0
      for (let x = 0; x < width; x++)
        rowPrefix[x + 1] = rowPrefix[x]! + base[row + x]!
      for (let x = 0; x < width; x++) {
        const lo = Math.max(0, x - r)
        const hi = Math.min(width - 1, x + r)
        // Out-of-bounds pixels count as uncovered (0), so edges also choke inward.
        const needed = 2 * r + 1
        const sum = rowPrefix[hi + 1]! - rowPrefix[lo]!
        hPass[row + x] = (x >= r && x + r < width && sum === needed) ? 1 : 0
      }
    }

    const vPass = new Uint8Array(total)
    const colPrefix = new Int32Array(height + 1)
    let erodedCount = 0
    for (let x = 0; x < width; x++) {
      colPrefix[0] = 0
      for (let y = 0; y < height; y++)
        colPrefix[y + 1] = colPrefix[y]! + hPass[y * width + x]!
      for (let y = 0; y < height; y++) {
        const lo = Math.max(0, y - r)
        const hi = Math.min(height - 1, y + r)
        const needed = 2 * r + 1
        const sum = colPrefix[hi + 1]! - colPrefix[lo]!
        const ok = (y >= r && y + r < height && sum === needed) ? 1 : 0
        vPass[y * width + x] = ok
        erodedCount += ok
      }
    }
    // Fall back to un-choked mask if erosion would erase extremely fine artwork completely.
    if (erodedCount > 0)
      mask = vPass
  }

  const out = new Uint8ClampedArray(total * 4)
  for (let i = 0; i < total; i++) {
    if (mask[i]) {
      const o = i * 4
      out[o] = 255
      out[o + 1] = 255
      out[o + 2] = 255
      out[o + 3] = 255
    }
  }
  return out
}
