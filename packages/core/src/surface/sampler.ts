import type { DirtyRect, RGBA, SurfaceSampleRegionOptions } from '../types'
import type { TiledSurface } from './TiledSurface'
import { getPaperTexture, samplePaperTexture } from '../brush/paper'
import { getBrushTip, sampleResolvedBrushTipAlpha } from '../brush/tips'

export interface AveragePremultipliedOptions extends SurfaceSampleRegionOptions {
  /** Document-space rect represented by the pixel buffer. Required for dab weights. */
  rect?: DirtyRect
}

interface ResolvedSamplerWeights {
  hasDab: boolean
  dabX: number
  dabY: number
  radius: number
  edgeSize: number
  cos: number
  sin: number
  legacySampling: boolean
  binaryMode: boolean
  binarySinglePixel: boolean
  anchorX: number
  anchorY: number
  tip: ReturnType<typeof getBrushTip> | undefined
  roundness: number
  hardness: number
  wetEdge: number
  paperStrength: number
  paperScale: number
  paper: ReturnType<typeof getPaperTexture> | undefined
}

function resolveSamplerWeights(options: AveragePremultipliedOptions): ResolvedSamplerWeights {
  const dab = options.dab
  const rect = options.rect
  if (!dab || !rect) {
    return {
      hasDab: false,
      dabX: 0,
      dabY: 0,
      radius: 0,
      edgeSize: 0,
      cos: 1,
      sin: 0,
      legacySampling: false,
      binaryMode: false,
      binarySinglePixel: false,
      anchorX: 0,
      anchorY: 0,
      tip: undefined,
      roundness: 1,
      hardness: 0,
      wetEdge: 0,
      paperStrength: 0,
      paperScale: 1,
      paper: undefined,
    }
  }

  const radius = dab.radius
  const legacySampling = Boolean(options.legacySampling)
  const binaryMode = !legacySampling && Boolean(dab.binaryMode)
  const binarySinglePixel = binaryMode && radius > 0 && radius < 0.75
  const rotation = -(dab.rotation ?? 0)
  const tip = radius > 0 && !binarySinglePixel ? getBrushTip(dab.tipId) : undefined
  const roundness = legacySampling ? 1 : clampRange(dab.roundness ?? 1, 0.05, 1)
  const hardness = tip ? clamp01(dab.hardness ?? tip.hardness) : 0
  const wetEdge = binaryMode ? clamp01(dab.wetEdge ?? 0) : 0
  const paperStrength = binaryMode ? clamp01(dab.paperTextureStrength ?? 0) : 0
  const paperScale = dab.paperTextureScale ?? 1
  const paper = binaryMode && paperStrength > 0 && dab.paperTextureId
    ? getPaperTexture(dab.paperTextureId)
    : undefined

  return {
    hasDab: true,
    dabX: dab.x,
    dabY: dab.y,
    radius,
    edgeSize: radius > 0 ? 0.5 / radius : 0,
    cos: rotation === 0 ? 1 : Math.cos(rotation),
    sin: rotation === 0 ? 0 : Math.sin(rotation),
    legacySampling,
    binaryMode,
    binarySinglePixel,
    anchorX: Math.floor(dab.x),
    anchorY: Math.floor(dab.y),
    tip,
    roundness,
    hardness,
    wetEdge,
    paperStrength,
    paperScale,
    paper,
  }
}

function evalSampleWeight(docX: number, docY: number, state: ResolvedSamplerWeights): number {
  if (!state.hasDab)
    return 1
  if (state.radius <= 0)
    return 0

  const px = docX + 0.5
  const py = docY + 0.5
  if (state.binaryMode) {
    let coverage: number
    if (state.binarySinglePixel) {
      if (docX !== state.anchorX || docY !== state.anchorY)
        return 0
      coverage = 1
    }
    else {
      const dx = px - state.dabX
      const dy = py - state.dabY
      const rx = (dx * state.cos - dy * state.sin) / state.radius
      const ry = (dx * state.sin + dy * state.cos) / state.radius
      coverage = sampleResolvedBrushTipAlpha(state.tip!, rx, ry, state.roundness, state.hardness, state.edgeSize)
      if (coverage <= 0)
        return 0
    }
    if (state.wetEdge > 0) {
      const centerWash = coverage * (1 - state.wetEdge * 0.5)
      const edgeDeposit = coverage * (1 - coverage) * state.wetEdge * 1.3
      coverage = centerWash + edgeDeposit
    }
    if (state.paper) {
      const grain = samplePaperTexture(state.paper, px, py, state.paperScale)
      coverage *= 1 - state.paperStrength + grain * state.paperStrength
    }
    return clamp01(coverage) >= 0.5 ? 1 : 0
  }

  const dx = px - state.dabX
  const dy = py - state.dabY
  const rx = (dx * state.cos - dy * state.sin) / state.radius
  const ry = (dx * state.sin + dy * state.cos) / state.radius
  return sampleResolvedBrushTipAlpha(state.tip!, rx, ry, state.roundness, state.hardness, state.edgeSize)
}

/**
 * Average premultiplied RGBA bytes and return straight RGBA. Transparent pixels
 * reduce average alpha but do not pull RGB toward black.
 */
export function averagePremultiplied(
  pixels: Uint8ClampedArray,
  width: number,
  height: number,
  options: AveragePremultipliedOptions = {},
): RGBA {
  if (width <= 0 || height <= 0 || pixels.length === 0)
    return transparent()

  const state = resolveSamplerWeights(options)
  if (state.hasDab && state.radius <= 0)
    return transparent()

  const rectX = options.rect?.x ?? 0
  const rectY = options.rect?.y ?? 0
  let weightSum = 0
  let alphaSum = 0
  let rSum = 0
  let gSum = 0
  let bSum = 0

  for (let y = 0; y < height; y++) {
    const docY = rectY + y
    const rowOffset = y * width
    for (let x = 0; x < width; x++) {
      const weight = evalSampleWeight(rectX + x, docY, state)
      if (weight <= 0)
        continue

      const offset = (rowOffset + x) * 4
      const alpha = (pixels[offset + 3] ?? 0) / 255

      weightSum += weight
      alphaSum += alpha * weight

      if (alpha <= 0)
        continue

      rSum += ((pixels[offset] ?? 0) / 255) * weight
      gSum += ((pixels[offset + 1] ?? 0) / 255) * weight
      bSum += ((pixels[offset + 2] ?? 0) / 255) * weight
    }
  }

  if (weightSum <= 0 || alphaSum <= 0)
    return transparent()

  return {
    r: clamp01(rSum / alphaSum),
    g: clamp01(gSum / alphaSum),
    b: clamp01(bSum / alphaSum),
    a: clamp01(alphaSum / weightSum),
  }
}

/**
 * Zero-copy weighted premultiplied average directly over a {@link TiledSurface}.
 * Missing tiles and out-of-bounds pixels count toward `weightSum` as transparent
 * without allocating any intermediate region copy buffer.
 */
export function sampleTiledSurfaceRegion(
  surface: TiledSurface,
  rect: DirtyRect,
  options: SurfaceSampleRegionOptions = {},
): RGBA {
  if (rect.width <= 0 || rect.height <= 0)
    return transparent()

  const state = resolveSamplerWeights({ ...options, rect })
  if (state.hasDab && state.radius <= 0)
    return transparent()

  const tileSize = surface.tileSize
  const docW = surface.width
  const docH = surface.height
  const startX = rect.x
  const startY = rect.y
  const endX = startX + rect.width
  const endY = startY + rect.height
  const minTileX = Math.floor(Math.max(0, startX) / tileSize)
  const maxTileX = Math.floor((Math.min(docW, endX) - 1) / tileSize)
  const minTileY = Math.floor(Math.max(0, startY) / tileSize)
  const maxTileY = Math.floor((Math.min(docH, endY) - 1) / tileSize)

  let weightSum = 0
  let alphaSum = 0
  let rSum = 0
  let gSum = 0
  let bSum = 0

  // Fast path: when there are no pixels inside canvas bounds, all weights see alpha = 0.
  if (startX >= docW || startY >= docH || endX <= 0 || endY <= 0)
    return transparent()

  // Fast check: if no touched tile is allocated, average alpha is guaranteed to be 0.
  let hasAnyAllocatedTile = false
  for (let ty = minTileY; ty <= maxTileY; ty++) {
    for (let tx = minTileX; tx <= maxTileX; tx++) {
      if (surface.getTile(tx, ty)?.data) {
        hasAnyAllocatedTile = true
        break
      }
    }
    if (hasAnyAllocatedTile)
      break
  }
  if (!hasAnyAllocatedTile)
    return transparent()

  // Specialized fast path for non-binary round tips (zero per-pixel helper calls or sqrt inside interior).
  if (state.hasDab && state.tip?.shape === 'round' && !state.binaryMode) {
    const invRadius = 1 / state.radius
    const invRoundness = 1 / state.roundness
    const outer = 1 + state.edgeSize
    const outerSq = outer * outer
    const inner = state.hardness === 0
      ? Math.max(0, 1 - state.edgeSize)
      : Math.max(0, 1 - state.hardness)
    const innerSq = inner * inner
    const invSpan = 1 / Math.max(0.000001, outer - inner)
    const scaledCos = state.cos * invRadius
    const scaledSin = state.sin * invRadius
    const inv255 = 1 / 255
    const dabX = state.dabX
    const dabY = state.dabY

    for (let y = startY; y < endY; y++) {
      const dy = y + 0.5 - dabY
      const negDySin = -dy * scaledSin
      const dyCos = dy * scaledCos
      const inDocY = y >= 0 && y < docH
      const ty = inDocY ? Math.floor(y / tileSize) : 0
      const tileRowBase = inDocY ? (y - ty * tileSize) * tileSize : 0

      if (!inDocY) {
        for (let x = startX; x < endX; x++) {
          const dx = x + 0.5 - dabX
          const nx = dx * scaledCos + negDySin
          const ny = (dx * scaledSin + dyCos) * invRoundness
          const distSq = nx * nx + ny * ny
          if (distSq >= outerSq)
            continue
          weightSum += distSq <= innerSq ? 1 : clamp01((outer - Math.sqrt(distSq)) * invSpan)
        }
        continue
      }

      let x = startX
      while (x < endX) {
        if (x < 0 || x >= docW) {
          const dx = x + 0.5 - dabX
          const nx = dx * scaledCos + negDySin
          const ny = (dx * scaledSin + dyCos) * invRoundness
          const distSq = nx * nx + ny * ny
          if (distSq < outerSq)
            weightSum += distSq <= innerSq ? 1 : clamp01((outer - Math.sqrt(distSq)) * invSpan)
          x += 1
          continue
        }

        const tx = Math.floor(x / tileSize)
        const tileOriginX = tx * tileSize
        const spanEnd = Math.min(endX, docW, tileOriginX + tileSize)
        const tileData = surface.getTile(tx, ty)?.data

        if (!tileData) {
          for (let sx = x; sx < spanEnd; sx++) {
            const dx = sx + 0.5 - dabX
            const nx = dx * scaledCos + negDySin
            const ny = (dx * scaledSin + dyCos) * invRoundness
            const distSq = nx * nx + ny * ny
            if (distSq < outerSq)
              weightSum += distSq <= innerSq ? 1 : clamp01((outer - Math.sqrt(distSq)) * invSpan)
          }
          x = spanEnd
          continue
        }

        for (let sx = x; sx < spanEnd; sx++) {
          const dx = sx + 0.5 - dabX
          const nx = dx * scaledCos + negDySin
          const ny = (dx * scaledSin + dyCos) * invRoundness
          const distSq = nx * nx + ny * ny
          if (distSq >= outerSq)
            continue
          const weight = distSq <= innerSq ? 1 : clamp01((outer - Math.sqrt(distSq)) * invSpan)
          if (weight <= 0)
            continue

          const offset = (tileRowBase + (sx - tileOriginX)) * 4
          const alpha = tileData[offset + 3]! * inv255
          weightSum += weight
          alphaSum += alpha * weight
          if (alpha <= 0)
            continue

          rSum += tileData[offset]! * inv255 * weight
          gSum += tileData[offset + 1]! * inv255 * weight
          bSum += tileData[offset + 2]! * inv255 * weight
        }
        x = spanEnd
      }
    }

    if (weightSum <= 0 || alphaSum <= 0)
      return transparent()

    return {
      r: clamp01(rSum / alphaSum),
      g: clamp01(gSum / alphaSum),
      b: clamp01(bSum / alphaSum),
      a: clamp01(alphaSum / weightSum),
    }
  }

  for (let y = startY; y < endY; y++) {
    if (y < 0 || y >= docH) {
      if (!state.hasDab) {
        weightSum += rect.width
        continue
      }
      for (let x = startX; x < endX; x++)
        weightSum += evalSampleWeight(x, y, state)
      continue
    }

    const ty = Math.floor(y / tileSize)
    const localY = y - ty * tileSize
    const tileRowBase = localY * tileSize

    let x = startX
    while (x < endX) {
      if (x < 0 || x >= docW) {
        weightSum += evalSampleWeight(x, y, state)
        x += 1
        continue
      }

      const tx = Math.floor(x / tileSize)
      const tileOriginX = tx * tileSize
      const spanEnd = Math.min(endX, docW, tileOriginX + tileSize)
      const tileData = surface.getTile(tx, ty)?.data

      if (!tileData) {
        if (!state.hasDab) {
          weightSum += spanEnd - x
        }
        else {
          for (let sx = x; sx < spanEnd; sx++)
            weightSum += evalSampleWeight(sx, y, state)
        }
        x = spanEnd
        continue
      }

      for (let sx = x; sx < spanEnd; sx++) {
        const weight = evalSampleWeight(sx, y, state)
        if (weight <= 0)
          continue

        const offset = (tileRowBase + (sx - tileOriginX)) * 4
        const alpha = tileData[offset + 3]! / 255
        weightSum += weight
        alphaSum += alpha * weight
        if (alpha <= 0)
          continue

        rSum += (tileData[offset]! / 255) * weight
        gSum += (tileData[offset + 1]! / 255) * weight
        bSum += (tileData[offset + 2]! / 255) * weight
      }
      x = spanEnd
    }
  }

  if (weightSum <= 0 || alphaSum <= 0)
    return transparent()

  return {
    r: clamp01(rSum / alphaSum),
    g: clamp01(gSum / alphaSum),
    b: clamp01(bSum / alphaSum),
    a: clamp01(alphaSum / weightSum),
  }
}

function transparent(): RGBA {
  return { r: 0, g: 0, b: 0, a: 0 }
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
