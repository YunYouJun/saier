import type { TiledSurface } from '@saier/core'

const blankPngCache = new Map<number, string>()
let scratchCanvas: HTMLCanvasElement | undefined
let scratchCtx: CanvasRenderingContext2D | null | undefined

function ensureScratchContext(width: number, height: number): {
  canvas: HTMLCanvasElement
  ctx: CanvasRenderingContext2D
} | null {
  if (typeof document === 'undefined')
    return null

  if (!scratchCanvas) {
    scratchCanvas = document.createElement('canvas')
    scratchCtx = scratchCanvas.getContext('2d')
  }
  if (!scratchCtx)
    return null

  if (scratchCanvas.width !== width)
    scratchCanvas.width = width
  if (scratchCanvas.height !== height)
    scratchCanvas.height = height
  return { canvas: scratchCanvas, ctx: scratchCtx }
}

function getBlankPngDataUrl(size: number): string {
  const cached = blankPngCache.get(size)
  if (cached)
    return cached

  const scratch = ensureScratchContext(size, size)
  if (!scratch)
    return ''

  scratch.ctx.clearRect(0, 0, size, size)
  const url = scratch.canvas.toDataURL('image/png')
  if (blankPngCache.size > 16)
    blankPngCache.clear()
  blankPngCache.set(size, url)
  return url
}

export interface TiledThumbnailLayer {
  surface: TiledSurface
  opacity: number
}

/**
 * Sample a sparse {@link TiledSurface} into a centered aspect-fit `size x size`
 * PNG data URL entirely on the CPU (zero GPU readback stall).
 */
export function renderTiledLayerThumbnail(surface: TiledSurface, size: number): string {
  const safeSize = Math.max(1, Math.round(size))
  if (surface.allocatedTileCount === 0)
    return getBlankPngDataUrl(safeSize)

  const scratch = ensureScratchContext(safeSize, safeSize)
  if (!scratch)
    return ''

  const docW = Math.max(1, surface.width)
  const docH = Math.max(1, surface.height)
  const scale = Math.min(safeSize / docW, safeSize / docH)
  const drawW = Math.max(1, Math.round(docW * scale))
  const drawH = Math.max(1, Math.round(docH * scale))
  const offsetX = Math.round((safeSize - drawW) / 2)
  const offsetY = Math.round((safeSize - drawH) / 2)

  const imageData = scratch.ctx.createImageData(safeSize, safeSize)
  const out = imageData.data
  const tileSize = surface.tileSize

  // Fast 2x2 box sampling when downscaling, single sample when 1:1 or upscaling.
  const subStepX = (docW / drawW) > 1.5 ? 0.25 : 0
  const subStepY = (docH / drawH) > 1.5 ? 0.25 : 0
  const useBox = subStepX > 0 || subStepY > 0
  const invDrawW = docW / drawW
  const invDrawH = docH / drawH

  for (let py = 0; py < drawH; py++) {
    const destY = offsetY + py
    if (destY < 0 || destY >= safeSize)
      continue
    const rowBase = destY * safeSize
    const sy0 = Math.min(docH - 1, Math.floor((py + (useBox ? 0.25 : 0.5)) * invDrawH))
    const sy1 = useBox ? Math.min(docH - 1, Math.floor((py + 0.75) * invDrawH)) : sy0
    const ty0 = Math.floor(sy0 / tileSize)
    const ty1 = Math.floor(sy1 / tileSize)
    const ly0 = sy0 - ty0 * tileSize
    const ly1 = sy1 - ty1 * tileSize

    for (let px = 0; px < drawW; px++) {
      const destX = offsetX + px
      if (destX < 0 || destX >= safeSize)
        continue

      const sx0 = Math.min(docW - 1, Math.floor((px + (useBox ? 0.25 : 0.5)) * invDrawW))
      if (!useBox) {
        const tx = Math.floor(sx0 / tileSize)
        const tileData = surface.getTile(tx, ty0)?.data
        if (!tileData)
          continue
        const srcOff = (ly0 * tileSize + (sx0 - tx * tileSize)) * 4
        const a = tileData[srcOff + 3]!
        if (a === 0)
          continue
        const invA = 255 / a
        const dstOff = (rowBase + destX) * 4
        out[dstOff] = Math.min(255, Math.round(tileData[srcOff]! * invA))
        out[dstOff + 1] = Math.min(255, Math.round(tileData[srcOff + 1]! * invA))
        out[dstOff + 2] = Math.min(255, Math.round(tileData[srcOff + 2]! * invA))
        out[dstOff + 3] = a
        continue
      }

      const sx1 = Math.min(docW - 1, Math.floor((px + 0.75) * invDrawW))
      let rPre = 0
      let gPre = 0
      let bPre = 0
      let aSum = 0

      for (let sample = 0; sample < 4; sample++) {
        const sx = (sample & 1) === 0 ? sx0 : sx1
        const syTy = sample < 2 ? ty0 : ty1
        const syLy = sample < 2 ? ly0 : ly1
        const tx = Math.floor(sx / tileSize)
        const tileData = surface.getTile(tx, syTy)?.data
        if (!tileData)
          continue
        const srcOff = (syLy * tileSize + (sx - tx * tileSize)) * 4
        const a = tileData[srcOff + 3]!
        if (a === 0)
          continue
        rPre += tileData[srcOff]!
        gPre += tileData[srcOff + 1]!
        bPre += tileData[srcOff + 2]!
        aSum += a
      }

      if (aSum === 0)
        continue
      const invA = 255 / aSum
      const dstOff = (rowBase + destX) * 4
      out[dstOff] = Math.min(255, Math.round(rPre * invA))
      out[dstOff + 1] = Math.min(255, Math.round(gPre * invA))
      out[dstOff + 2] = Math.min(255, Math.round(bPre * invA))
      out[dstOff + 3] = Math.min(255, Math.round(aSum * 0.25))
    }
  }

  scratch.ctx.putImageData(imageData, 0, 0)
  return scratch.canvas.toDataURL('image/png')
}

/**
 * Composite visible normal-blend sparse {@link TiledSurface} layers bottom-to-top
 * directly at navigator thumbnail resolution on a white preview background.
 */
export function renderTiledDocumentThumbnail(
  layers: readonly TiledThumbnailLayer[],
  width: number,
  height: number,
  maxSize: number,
): string {
  const docW = Math.max(1, Math.round(width))
  const docH = Math.max(1, Math.round(height))
  const scale = Math.min(maxSize / docW, maxSize / docH, 1)
  const thumbW = Math.max(1, Math.round(docW * scale))
  const thumbH = Math.max(1, Math.round(docH * scale))

  const activeLayers = layers.filter(layer => layer.opacity > 0 && layer.surface.allocatedTileCount > 0)
  const scratch = ensureScratchContext(thumbW, thumbH)
  if (!scratch)
    return ''

  if (activeLayers.length === 0) {
    scratch.ctx.fillStyle = '#ffffff'
    scratch.ctx.fillRect(0, 0, thumbW, thumbH)
    return scratch.canvas.toDataURL('image/png')
  }

  const imageData = scratch.ctx.createImageData(thumbW, thumbH)
  const out = imageData.data
  // Fill opaque white preview backdrop matching extractDocumentThumbnail.
  out.fill(255)

  const invDrawW = docW / thumbW
  const invDrawH = docH / thumbH

  for (let l = 0; l < activeLayers.length; l++) {
    const { surface, opacity } = activeLayers[l]!
    const layerOpacity = Math.max(0, Math.min(1, opacity))
    const tileSize = surface.tileSize

    for (let py = 0; py < thumbH; py++) {
      const sy = Math.min(docH - 1, Math.floor((py + 0.5) * invDrawH))
      const ty = Math.floor(sy / tileSize)
      const ly = sy - ty * tileSize
      const rowBase = py * thumbW

      for (let px = 0; px < thumbW; px++) {
        const sx = Math.min(docW - 1, Math.floor((px + 0.5) * invDrawW))
        const tx = Math.floor(sx / tileSize)
        const tileData = surface.getTile(tx, ty)?.data
        if (!tileData)
          continue
        const srcOff = (ly * tileSize + (sx - tx * tileSize)) * 4
        const srcAByte = tileData[srcOff + 3]!
        if (srcAByte === 0)
          continue

        const srcA = (srcAByte / 255) * layerOpacity
        const inv = 1 - srcA
        const dstOff = (rowBase + px) * 4
        out[dstOff] = Math.min(255, Math.round(tileData[srcOff]! * layerOpacity + out[dstOff]! * inv))
        out[dstOff + 1] = Math.min(255, Math.round(tileData[srcOff + 1]! * layerOpacity + out[dstOff + 1]! * inv))
        out[dstOff + 2] = Math.min(255, Math.round(tileData[srcOff + 2]! * layerOpacity + out[dstOff + 2]! * inv))
      }
    }
  }

  scratch.ctx.putImageData(imageData, 0, 0)
  return scratch.canvas.toDataURL('image/png')
}
