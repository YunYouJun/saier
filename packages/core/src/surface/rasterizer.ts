import type { BrushDab, CompositeMode, DirtyRect, SurfaceSampleRegionOptions } from '../types'
import type { TiledSurface } from './TiledSurface'
import { getPaperTexture, samplePaper, samplePaperTexture } from '../brush/paper'
import { getBrushTip, sampleBrushTipAlpha, sampleResolvedBrushTipAlpha } from '../brush/tips'
import { clampToSize, fromCircle, isEmpty } from '../math'

/**
 * Rasterize one round dab into a CPU {@link TiledSurface}.
 *
 * Tiles store premultiplied RGBA bytes. `normal` uses source-over compositing;
 * `erase` uses destination-out. The implementation is deterministic and does
 * not depend on Pixi or browser canvas APIs.
 */
export interface RasterizeDabOptions {
  /** lock transparency: only recolour existing pixels, keep their alpha (P6-02) */
  lockAlpha?: boolean
  /** ignore `dab.keepOpacity` while stamping onto a transparent scratch surface */
  ignoreDabKeepOpacity?: boolean
  /** ignore `dab.blendMode` (e.g. force source-over when accumulating an erase mask on a scratch surface) */
  ignoreDabBlendMode?: boolean
}

/**
 * Return the document-space rectangle sampled by smudge / wet-mix brushes for
 * `dab`, snapping 1px binary dabs to their exact target pixel `(floor(x), floor(y))`.
 */
export function dabSampleRect(dab: BrushDab): DirtyRect {
  if (Boolean(dab.binaryMode) && dab.radius > 0 && dab.radius < 0.75)
    return { x: Math.floor(dab.x), y: Math.floor(dab.y), width: 1, height: 1 }
  return fromCircle(dab.x, dab.y, dab.radius)
}

export function dabDirtyBounds(dab: BrushDab, width: number, height: number): DirtyRect {
  const binarySinglePixel = Boolean(dab.binaryMode) && dab.radius > 0 && dab.radius < 0.75
  const anchorX = Math.floor(dab.x)
  const anchorY = Math.floor(dab.y)
  if (binarySinglePixel) {
    return anchorX >= 0 && anchorY >= 0 && anchorX < width && anchorY < height
      ? { x: anchorX, y: anchorY, width: 1, height: 1 }
      : emptyDirty()
  }
  return clampToSize(fromCircle(dab.x, dab.y, dab.radius), width, height)
}

export function rasterizeDab(
  surface: TiledSurface,
  dab: BrushDab,
  mode: CompositeMode,
  options: RasterizeDabOptions = {},
): DirtyRect {
  const binarySinglePixel = Boolean(dab.binaryMode) && dab.radius > 0 && dab.radius < 0.75
  const dirty = dabDirtyBounds(dab, surface.width, surface.height)
  if (isEmpty(dirty))
    return dirty

  const coverageAlpha = effectiveCoverageAlpha(dab)
  if (coverageAlpha <= 0)
    return emptyDirty()

  const isErase = mode === 'erase'
  const lockAlpha = !isErase && (Boolean(options.lockAlpha) || (!options.ignoreDabKeepOpacity && Boolean(dab.keepOpacity)))
  const isMaxAlpha = !isErase && !lockAlpha && !options.ignoreDabBlendMode && dab.blendMode === 'max-alpha'

  const radius = dab.radius
  const edgeSize = radius > 0 ? 0.5 / radius : 0
  const rotation = -(dab.rotation ?? 0)
  const cos = rotation === 0 ? 1 : Math.cos(rotation)
  const sin = rotation === 0 ? 0 : Math.sin(rotation)
  const tip = binarySinglePixel ? undefined : getBrushTip(dab.tipId)
  const roundness = clampRange(dab.roundness ?? 1, 0.05, 1)
  const hardness = tip ? clamp01(dab.hardness ?? tip.hardness) : 0
  const wetEdge = clamp01(dab.wetEdge ?? 0)
  const paperStrength = clamp01(dab.paperTextureStrength ?? 0)
  const paperScale = dab.paperTextureScale ?? 1
  const paper = paperStrength > 0 && dab.paperTextureId ? getPaperTexture(dab.paperTextureId) : undefined
  const binaryMode = Boolean(dab.binaryMode)
  const dabR = clamp01(dab.color.r)
  const dabG = clamp01(dab.color.g)
  const dabB = clamp01(dab.color.b)
  const dabX = dab.x
  const dabY = dab.y
  const tileSize = surface.tileSize

  for (const coord of surface.tilesForRect(dirty)) {
    const tile = surface.ensureTile(coord.tileX, coord.tileY)
    const tileData = tile.ensureData()
    const tileRect = surface.tileRect(coord.tileX, coord.tileY)
    const left = Math.max(dirty.x, tileRect.x)
    const top = Math.max(dirty.y, tileRect.y)
    const right = Math.min(dirty.x + dirty.width, tileRect.x + tileRect.width)
    const bottom = Math.min(dirty.y + dirty.height, tileRect.y + tileRect.height)
    const tileOriginX = coord.tileX * tileSize
    const tileOriginY = coord.tileY * tileSize

    for (let y = top; y < bottom; y++) {
      const py = y + 0.5
      const dy = py - dabY
      const rowOffset = (y - tileOriginY) * tileSize - tileOriginX
      for (let x = left; x < right; x++) {
        const px = x + 0.5
        let coverage: number
        if (binarySinglePixel) {
          coverage = 1
        }
        else if (radius <= 0) {
          continue
        }
        else {
          const dx = px - dabX
          const rx = (dx * cos - dy * sin) / radius
          const ry = (dx * sin + dy * cos) / radius
          coverage = sampleResolvedBrushTipAlpha(tip!, rx, ry, roundness, hardness, edgeSize)
        }
        if (coverage <= 0)
          continue

        let adjusted = wetEdge > 0
          ? applyWetEdge(coverage, wetEdge)
          : coverage
        if (paper) {
          const grain = samplePaperTexture(paper, px, py, paperScale)
          adjusted *= 1 - paperStrength + grain * paperStrength
        }
        const clamped = clamp01(adjusted)
        const finalCoverage = binaryMode ? (clamped >= 0.5 ? 1 : 0) : clamped
        if (finalCoverage <= 0)
          continue

        const srcAlpha = finalCoverage * coverageAlpha
        const offset = (rowOffset + x) * 4

        if (isErase) {
          const inv = 1 - srcAlpha
          tileData[offset] = toByte((tileData[offset]! / 255) * inv)
          tileData[offset + 1] = toByte((tileData[offset + 1]! / 255) * inv)
          tileData[offset + 2] = toByte((tileData[offset + 2]! / 255) * inv)
          tileData[offset + 3] = toByte((tileData[offset + 3]! / 255) * inv)
        }
        else if (lockAlpha) {
          const dstAlpha = tileData[offset + 3]!
          if (dstAlpha <= 0)
            continue
          const inv = 1 - srcAlpha
          const keep = srcAlpha * dstAlpha
          tileData[offset] = toByte((tileData[offset]! * inv + dabR * keep) / 255)
          tileData[offset + 1] = toByte((tileData[offset + 1]! * inv + dabG * keep) / 255)
          tileData[offset + 2] = toByte((tileData[offset + 2]! * inv + dabB * keep) / 255)
        }
        else if (isMaxAlpha) {
          const dstAlpha = tileData[offset + 3]! / 255
          if (srcAlpha <= dstAlpha)
            continue
          tileData[offset] = toByte(dabR * srcAlpha)
          tileData[offset + 1] = toByte(dabG * srcAlpha)
          tileData[offset + 2] = toByte(dabB * srcAlpha)
          tileData[offset + 3] = toByte(srcAlpha)
        }
        else {
          const inv = 1 - srcAlpha
          tileData[offset] = toByte(dabR * srcAlpha + (tileData[offset]! / 255) * inv)
          tileData[offset + 1] = toByte(dabG * srcAlpha + (tileData[offset + 1]! / 255) * inv)
          tileData[offset + 2] = toByte(dabB * srcAlpha + (tileData[offset + 2]! / 255) * inv)
          tileData[offset + 3] = toByte(srcAlpha + (tileData[offset + 3]! / 255) * inv)
        }
      }
    }
  }

  surface.markDirty(dirty)
  return dirty
}

function dabCoverage(x: number, y: number, dab: NonNullable<SurfaceSampleRegionOptions['dab']>): number {
  const radius = dab.radius
  if (radius <= 0)
    return 0

  const dx = x - dab.x
  const dy = y - dab.y
  const rotation = -(dab.rotation ?? 0)
  const cos = Math.cos(rotation)
  const sin = Math.sin(rotation)
  const rx = (dx * cos - dy * sin) / radius
  const ry = (dx * sin + dy * cos) / radius

  return sampleBrushTipAlpha({
    tipId: dab.tipId,
    x: rx,
    y: ry,
    roundness: dab.roundness,
    hardness: dab.hardness,
    edgeSize: 0.5 / radius,
  })
}

export function effectiveCoverage(
  x: number,
  y: number,
  dab: NonNullable<SurfaceSampleRegionOptions['dab']>,
  binarySinglePixel = false,
): number {
  const coverage = binarySinglePixel ? 1 : dabCoverage(x, y, dab)
  if (coverage <= 0)
    return 0

  const wetEdge = clamp01(dab.wetEdge ?? 0)
  const paperStrength = clamp01(dab.paperTextureStrength ?? 0)
  let adjusted = wetEdge > 0
    ? applyWetEdge(coverage, wetEdge)
    : coverage

  if (paperStrength > 0 && dab.paperTextureId) {
    const paper = samplePaper(dab.paperTextureId, x, y, dab.paperTextureScale ?? 1)
    adjusted *= 1 - paperStrength + paper * paperStrength
  }

  const clamped = clamp01(adjusted)
  if (dab.binaryMode)
    return clamped >= 0.5 ? 1 : 0
  return clamped
}

function applyWetEdge(coverage: number, wetEdge: number): number {
  const centerWash = coverage * (1 - wetEdge * 0.5)
  const edgeDeposit = coverage * (1 - coverage) * wetEdge * 1.3
  return centerWash + edgeDeposit
}

export function effectiveCoverageAlpha(dab: BrushDab): number {
  const density = clamp01(dab.density ?? 1)
  const dilution = clamp01(dab.dilution ?? 0)
  return clamp01(dab.opacity * dab.color.a * density * (1 - dilution))
}

export function compositeSourceOverRegion(dst: Uint8Array, stroke: Uint8Array): Uint8Array {
  const out = new Uint8Array(dst)
  for (let o = 0; o < dst.length; o += 4) {
    const srcAlpha = stroke[o + 3]! / 255
    if (srcAlpha <= 0)
      continue
    const inv = 1 - srcAlpha
    out[o] = clampByte(stroke[o]! + dst[o]! * inv)
    out[o + 1] = clampByte(stroke[o + 1]! + dst[o + 1]! * inv)
    out[o + 2] = clampByte(stroke[o + 2]! + dst[o + 2]! * inv)
    out[o + 3] = clampByte(stroke[o + 3]! + dst[o + 3]! * inv)
  }
  return out
}

function toByte(value: number): number {
  return Math.round(Math.max(0, Math.min(1, value)) * 255)
}

function clampRange(value: number, min: number, max: number): number {
  if (value < min)
    return min
  if (value > max)
    return max
  return value
}

function clamp01(value: number): number {
  return clampRange(value, 0, 1)
}

function emptyDirty(): DirtyRect {
  return { x: 0, y: 0, width: 0, height: 0 }
}

/**
 * Lock-alpha composite of a stroke region onto a destination region, both in
 * premultiplied RGBA bytes. The destination's alpha is preserved exactly and
 * only already-opaque pixels are recoloured (transparent areas never gain
 * paint). Returns a new buffer; inputs are not mutated.
 *
 * Derivation (premultiplied, `cov = strokeA/255`, dst alpha kept):
 *   out_pre = dst_pre·(1 − cov) + strokeStraight·cov·dstA
 *           = dst_pre·(1 − cov) + stroke_pre·dstA/255
 */
export function compositeLockAlphaRegion(dst: Uint8Array, stroke: Uint8Array): Uint8Array {
  const out = new Uint8Array(dst.length)
  for (let o = 0; o < dst.length; o += 4) {
    const dstAlpha = dst[o + 3]!
    const cov = stroke[o + 3]! / 255
    const inv = 1 - cov
    const keep = dstAlpha / 255
    out[o] = clampByte(dst[o]! * inv + stroke[o]! * keep)
    out[o + 1] = clampByte(dst[o + 1]! * inv + stroke[o + 1]! * keep)
    out[o + 2] = clampByte(dst[o + 2]! * inv + stroke[o + 2]! * keep)
    out[o + 3] = dstAlpha
  }
  return out
}

/**
 * Composite every allocated tile in {@link src} onto {@link dst} in place,
 * avoiding a full dirty-bounding-box copy on sparse strokes.
 */
export function compositeTiledSurfaceInPlace(
  dst: TiledSurface,
  src: TiledSurface,
  lockAlpha: boolean,
): void {
  if (dst.tileSize !== src.tileSize || dst.width !== src.width || dst.height !== src.height)
    throw new Error('compositeTiledSurfaceInPlace requires matching surface dimensions and tileSize')

  for (const srcTile of src.allocatedTiles) {
    const srcData = srcTile.data
    if (!srcData || !srcTile.hasVisiblePixels())
      continue

    const existingDst = dst.getTile(srcTile.tileX, srcTile.tileY)
    if (lockAlpha) {
      const dstData = existingDst?.data
      if (!dstData)
        continue
      let mutated = false
      for (let o = 0; o < dstData.length; o += 4) {
        const srcAlphaByte = srcData[o + 3]!
        const dstAlpha = dstData[o + 3]!
        if (srcAlphaByte === 0 || dstAlpha === 0)
          continue
        const cov = srcAlphaByte / 255
        const inv = 1 - cov
        const keep = dstAlpha / 255
        dstData[o] = clampByte(dstData[o]! * inv + srcData[o]! * keep)
        dstData[o + 1] = clampByte(dstData[o + 1]! * inv + srcData[o + 1]! * keep)
        dstData[o + 2] = clampByte(dstData[o + 2]! * inv + srcData[o + 2]! * keep)
        mutated = true
      }
      if (mutated)
        dst.markDirty(dst.tileRect(srcTile.tileX, srcTile.tileY))
      continue
    }

    if (!existingDst?.data) {
      dst.ensureTile(srcTile.tileX, srcTile.tileY).ensureData().set(srcData)
      dst.markDirty(dst.tileRect(srcTile.tileX, srcTile.tileY))
      continue
    }

    const dstData = existingDst.data
    let mutated = false
    for (let o = 0; o < dstData.length; o += 4) {
      const srcAlpha = srcData[o + 3]! / 255
      if (srcAlpha <= 0)
        continue
      const inv = 1 - srcAlpha
      dstData[o] = clampByte(srcData[o]! + dstData[o]! * inv)
      dstData[o + 1] = clampByte(srcData[o + 1]! + dstData[o + 1]! * inv)
      dstData[o + 2] = clampByte(srcData[o + 2]! + dstData[o + 2]! * inv)
      dstData[o + 3] = clampByte(srcData[o + 3]! + dstData[o + 3]! * inv)
      mutated = true
    }
    if (mutated)
      dst.markDirty(dst.tileRect(srcTile.tileX, srcTile.tileY))
  }
}

/**
 * Composite one premultiplied RGBA tile `src` over `dst` (treated as transparent
 * when undefined) into `out` without mutating either input tile. Returns
 * whether any pixel in `out` has non-zero alpha.
 */
export function compositeTileData(
  dst: Uint8ClampedArray | undefined,
  src: Uint8ClampedArray | undefined,
  lockAlpha: boolean,
  out: Uint8ClampedArray,
): boolean {
  if (!src) {
    if (!dst) {
      out.fill(0)
      return false
    }
    out.set(dst)
    return hasVisibleAlpha(out)
  }

  if (lockAlpha) {
    if (!dst) {
      out.fill(0)
      return false
    }
    let hasVisible = false
    for (let o = 0; o < out.length; o += 4) {
      const dstAlpha = dst[o + 3]!
      if (dstAlpha === 0) {
        out[o] = 0
        out[o + 1] = 0
        out[o + 2] = 0
        out[o + 3] = 0
        continue
      }
      hasVisible = true
      const srcAlphaByte = src[o + 3]!
      if (srcAlphaByte === 0) {
        out[o] = dst[o]!
        out[o + 1] = dst[o + 1]!
        out[o + 2] = dst[o + 2]!
        out[o + 3] = dstAlpha
        continue
      }
      const cov = srcAlphaByte / 255
      const inv = 1 - cov
      const keep = dstAlpha / 255
      out[o] = clampByte(dst[o]! * inv + src[o]! * keep)
      out[o + 1] = clampByte(dst[o + 1]! * inv + src[o + 1]! * keep)
      out[o + 2] = clampByte(dst[o + 2]! * inv + src[o + 2]! * keep)
      out[o + 3] = dstAlpha
    }
    return hasVisible
  }

  if (!dst) {
    out.set(src)
    return hasVisibleAlpha(out)
  }

  let hasVisible = false
  for (let o = 0; o < out.length; o += 4) {
    const srcAlphaByte = src[o + 3]!
    if (srcAlphaByte === 0) {
      const dstAlpha = dst[o + 3]!
      out[o] = dst[o]!
      out[o + 1] = dst[o + 1]!
      out[o + 2] = dst[o + 2]!
      out[o + 3] = dstAlpha
      if (dstAlpha > 0)
        hasVisible = true
      continue
    }
    const srcAlpha = srcAlphaByte / 255
    const inv = 1 - srcAlpha
    out[o] = clampByte(src[o]! + dst[o]! * inv)
    out[o + 1] = clampByte(src[o + 1]! + dst[o + 1]! * inv)
    out[o + 2] = clampByte(src[o + 2]! + dst[o + 2]! * inv)
    const outAlpha = clampByte(srcAlphaByte + dst[o + 3]! * inv)
    out[o + 3] = outAlpha
    if (outAlpha > 0)
      hasVisible = true
  }
  return hasVisible
}

function hasVisibleAlpha(data: Uint8ClampedArray): boolean {
  for (let o = 3; o < data.length; o += 4) {
    if (data[o]! > 0)
      return true
  }
  return false
}

function clampByte(value: number): number {
  return Math.max(0, Math.min(255, Math.round(value)))
}
