import type { BrushPreset, SaierBrushPackageV1 } from '@saier/core'
import { createBrushPackage, renderBrushPreview, serializeBrushPackage } from '@saier/core'

export const SAIER_PNG_BRUSH_CHUNK_KEY = 'saier-brush-package'

const PNG_SIGNATURE = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10])

const CRC_TABLE = (() => {
  const table = new Uint32Array(256)
  for (let n = 0; n < 256; n++) {
    let c = n
    for (let k = 0; k < 8; k++)
      c = (c & 1) ? (0xEDB88320 ^ (c >>> 1)) : (c >>> 1)
    table[n] = c >>> 0
  }
  return table
})()

export function crc32(bytes: Uint8Array): number {
  let c = 0xFFFFFFFF
  for (let i = 0; i < bytes.length; i++)
    c = CRC_TABLE[(c ^ bytes[i]!) & 0xFF]! ^ (c >>> 8)
  return (c ^ 0xFFFFFFFF) >>> 0
}

export function isPngBytes(bytes: Uint8Array): boolean {
  if (bytes.length < 8)
    return false
  for (let i = 0; i < 8; i++) {
    if (bytes[i] !== PNG_SIGNATURE[i])
      return false
  }
  return true
}

/**
 * Embeds a `tEXt` metadata chunk carrying serialized `saier.brush-package.v1` JSON
 * right before the PNG `IEND` chunk. Pure Uint8Array, SSR-safe.
 */
export function embedBrushPackageInPng(
  pngBytes: Uint8Array,
  packageJson: string,
  keyword = SAIER_PNG_BRUSH_CHUNK_KEY,
): Uint8Array {
  if (!isPngBytes(pngBytes))
    throw new Error('Invalid PNG signature')

  const keyBytes = new TextEncoder().encode(keyword)
  const valBytes = new TextEncoder().encode(packageJson)
  const chunkData = new Uint8Array(keyBytes.length + 1 + valBytes.length)
  chunkData.set(keyBytes, 0)
  chunkData[keyBytes.length] = 0
  chunkData.set(valBytes, keyBytes.length + 1)

  const chunkType = new TextEncoder().encode('tEXt')
  const crcInput = new Uint8Array(4 + chunkData.length)
  crcInput.set(chunkType, 0)
  crcInput.set(chunkData, 4)
  const checksum = crc32(crcInput)

  const fullChunk = new Uint8Array(12 + chunkData.length)
  const view = new DataView(fullChunk.buffer)
  view.setUint32(0, chunkData.length, false)
  fullChunk.set(chunkType, 4)
  fullChunk.set(chunkData, 8)
  view.setUint32(8 + chunkData.length, checksum, false)

  // Locate IEND chunk to insert right before it
  let offset = 8
  let iendOffset = -1
  const srcView = new DataView(pngBytes.buffer, pngBytes.byteOffset, pngBytes.byteLength)
  while (offset + 12 <= pngBytes.length) {
    const len = srcView.getUint32(offset, false)
    const type = String.fromCharCode(
      pngBytes[offset + 4]!,
      pngBytes[offset + 5]!,
      pngBytes[offset + 6]!,
      pngBytes[offset + 7]!,
    )
    if (type === 'IEND') {
      iendOffset = offset
      break
    }
    offset += 12 + len
  }

  if (iendOffset < 0)
    throw new Error('Malformed PNG: missing IEND chunk')

  const out = new Uint8Array(pngBytes.length + fullChunk.length)
  out.set(pngBytes.subarray(0, iendOffset), 0)
  out.set(fullChunk, iendOffset)
  out.set(pngBytes.subarray(iendOffset), iendOffset + fullChunk.length)
  return out
}

/**
 * Extracts `saier-brush-package` JSON from a PNG `tEXt` chunk if present.
 */
export function extractBrushPackageFromPng(
  pngBytes: Uint8Array,
  keyword = SAIER_PNG_BRUSH_CHUNK_KEY,
): string | undefined {
  if (!isPngBytes(pngBytes))
    return undefined

  const view = new DataView(pngBytes.buffer, pngBytes.byteOffset, pngBytes.byteLength)
  const decoder = new TextDecoder()
  let offset = 8

  while (offset + 12 <= pngBytes.length) {
    const len = view.getUint32(offset, false)
    if (offset + 12 + len > pngBytes.length)
      break

    const type = String.fromCharCode(
      pngBytes[offset + 4]!,
      pngBytes[offset + 5]!,
      pngBytes[offset + 6]!,
      pngBytes[offset + 7]!,
    )
    if (type === 'tEXt') {
      const payload = pngBytes.subarray(offset + 8, offset + 8 + len)
      const nul = payload.indexOf(0)
      if (nul > 0) {
        const key = decoder.decode(payload.subarray(0, nul))
        if (key === keyword)
          return decoder.decode(payload.subarray(nul + 1))
      }
    }
    if (type === 'IEND')
      break
    offset += 12 + len
  }

  return undefined
}

// ============================================================================
// Pure-TS QR Code Matrix Generator (Byte Mode, Error Correction Level L, V1..10)
// ============================================================================

export interface QrMatrix {
  size: number
  modules: Uint8Array // 0 = light, 1 = dark
}

interface QrVersionSpec {
  version: number
  size: number
  totalCodewords: number
  ecPerBlock: number
  g1Blocks: number
  g1DataCw: number
  g2Blocks: number
  g2DataCw: number
  alignment: number[]
}

const QR_VERSIONS_L: readonly QrVersionSpec[] = [
  { version: 1, size: 21, totalCodewords: 26, ecPerBlock: 7, g1Blocks: 1, g1DataCw: 19, g2Blocks: 0, g2DataCw: 0, alignment: [] },
  { version: 2, size: 25, totalCodewords: 44, ecPerBlock: 10, g1Blocks: 1, g1DataCw: 34, g2Blocks: 0, g2DataCw: 0, alignment: [6, 18] },
  { version: 3, size: 29, totalCodewords: 70, ecPerBlock: 15, g1Blocks: 1, g1DataCw: 55, g2Blocks: 0, g2DataCw: 0, alignment: [6, 22] },
  { version: 4, size: 33, totalCodewords: 100, ecPerBlock: 20, g1Blocks: 1, g1DataCw: 80, g2Blocks: 0, g2DataCw: 0, alignment: [6, 26] },
  { version: 5, size: 37, totalCodewords: 134, ecPerBlock: 26, g1Blocks: 1, g1DataCw: 108, g2Blocks: 0, g2DataCw: 0, alignment: [6, 30] },
  { version: 6, size: 41, totalCodewords: 172, ecPerBlock: 18, g1Blocks: 2, g1DataCw: 68, g2Blocks: 0, g2DataCw: 0, alignment: [6, 34] },
  { version: 7, size: 45, totalCodewords: 196, ecPerBlock: 20, g1Blocks: 2, g1DataCw: 78, g2Blocks: 0, g2DataCw: 0, alignment: [6, 22, 38] },
  { version: 8, size: 49, totalCodewords: 242, ecPerBlock: 24, g1Blocks: 2, g1DataCw: 97, g2Blocks: 0, g2DataCw: 0, alignment: [6, 24, 42] },
  { version: 9, size: 53, totalCodewords: 292, ecPerBlock: 30, g1Blocks: 2, g1DataCw: 116, g2Blocks: 0, g2DataCw: 0, alignment: [6, 26, 46] },
  { version: 10, size: 57, totalCodewords: 346, ecPerBlock: 18, g1Blocks: 2, g1DataCw: 68, g2Blocks: 2, g2DataCw: 69, alignment: [6, 28, 50] },
]

const GF_EXP = new Uint8Array(512)
const GF_LOG = new Uint8Array(256)
;(() => {
  let x = 1
  for (let i = 0; i < 255; i++) {
    GF_EXP[i] = x
    GF_LOG[x] = i
    x <<= 1
    if (x & 0x100)
      x ^= 0x11D
  }
  for (let i = 255; i < 512; i++)
    GF_EXP[i] = GF_EXP[i - 255]!
})()

function gfMul(a: number, b: number): number {
  if (a === 0 || b === 0)
    return 0
  return GF_EXP[GF_LOG[a]! + GF_LOG[b]!]!
}

function rsGeneratorPoly(degree: number): Uint8Array {
  let poly = new Uint8Array([1])
  for (let i = 0; i < degree; i++) {
    const next = new Uint8Array(poly.length + 1)
    const factor = GF_EXP[i]!
    for (let j = 0; j < poly.length; j++) {
      next[j] = next[j]! ^ poly[j]!
      next[j + 1] = next[j + 1]! ^ gfMul(poly[j]!, factor)
    }
    poly = next
  }
  return poly
}

function rsComputeEc(data: Uint8Array, ecCount: number): Uint8Array {
  const gen = rsGeneratorPoly(ecCount)
  const buf = new Uint8Array(data.length + ecCount)
  buf.set(data, 0)
  for (let i = 0; i < data.length; i++) {
    const coef = buf[i]!
    if (coef !== 0) {
      for (let j = 0; j < gen.length; j++)
        buf[i + j] = buf[i + j]! ^ gfMul(gen[j]!, coef)
    }
  }
  return buf.slice(data.length)
}

export function generateQrMatrix(text: string): QrMatrix {
  const utf8 = new TextEncoder().encode(text)
  const spec = QR_VERSIONS_L.find((v) => {
    const totalDataCw = v.g1Blocks * v.g1DataCw + v.g2Blocks * v.g2DataCw
    const headerBits = v.version >= 10 ? 20 : 12 // 4 mode + 16 or 8 count
    return Math.ceil((headerBits + utf8.length * 8) / 8) <= totalDataCw
  }) ?? QR_VERSIONS_L[QR_VERSIONS_L.length - 1]!

  const totalDataCw = spec.g1Blocks * spec.g1DataCw + spec.g2Blocks * spec.g2DataCw
  const maxPayloadBytes = totalDataCw - (spec.version >= 10 ? 3 : 2)
  const payload = utf8.length > maxPayloadBytes ? utf8.subarray(0, maxPayloadBytes) : utf8

  // Build bit stream: 0100 (byte mode) + length + payload + terminator + pad
  const bits: number[] = []
  const pushBits = (val: number, count: number) => {
    for (let i = count - 1; i >= 0; i--)
      bits.push((val >>> i) & 1)
  }

  pushBits(0b0100, 4)
  pushBits(payload.length, spec.version >= 10 ? 16 : 8)
  for (const byte of payload)
    pushBits(byte, 8)

  const totalDataBits = totalDataCw * 8
  const terminator = Math.min(4, totalDataBits - bits.length)
  for (let i = 0; i < terminator; i++)
    bits.push(0)
  while (bits.length % 8 !== 0)
    bits.push(0)

  const dataCw = new Uint8Array(totalDataCw)
  for (let i = 0; i < bits.length / 8; i++) {
    let b = 0
    for (let k = 0; k < 8; k++)
      b = (b << 1) | bits[i * 8 + k]!
    dataCw[i] = b
  }
  const padBytes = [0xEC, 0x11]
  for (let i = bits.length / 8, p = 0; i < totalDataCw; i++, p++)
    dataCw[i] = padBytes[p % 2]!

  // Split into RS blocks and interleave
  const dataBlocks: Uint8Array[] = []
  const ecBlocks: Uint8Array[] = []
  let offset = 0
  for (let i = 0; i < spec.g1Blocks; i++) {
    const blk = dataCw.subarray(offset, offset + spec.g1DataCw)
    dataBlocks.push(blk)
    ecBlocks.push(rsComputeEc(blk, spec.ecPerBlock))
    offset += spec.g1DataCw
  }
  for (let i = 0; i < spec.g2Blocks; i++) {
    const blk = dataCw.subarray(offset, offset + spec.g2DataCw)
    dataBlocks.push(blk)
    ecBlocks.push(rsComputeEc(blk, spec.ecPerBlock))
    offset += spec.g2DataCw
  }

  const finalBytes: number[] = []
  const maxDataLen = Math.max(spec.g1DataCw, spec.g2DataCw)
  for (let i = 0; i < maxDataLen; i++) {
    for (const blk of dataBlocks) {
      if (i < blk.length)
        finalBytes.push(blk[i]!)
    }
  }
  for (let i = 0; i < spec.ecPerBlock; i++) {
    for (const blk of ecBlocks)
      finalBytes.push(blk[i]!)
  }

  const size = spec.size
  const modules = new Uint8Array(size * size)
  const reserved = new Uint8Array(size * size)

  const setModule = (x: number, y: number, dark: boolean, isFunction = true) => {
    if (x < 0 || y < 0 || x >= size || y >= size)
      return
    modules[y * size + x] = dark ? 1 : 0
    if (isFunction)
      reserved[y * size + x] = 1
  }

  const drawFinder = (cx: number, cy: number) => {
    for (let dy = -4; dy <= 4; dy++) {
      for (let dx = -4; dx <= 4; dx++) {
        const x = cx + dx
        const y = cy + dy
        if (x < 0 || y < 0 || x >= size || y >= size)
          continue
        const dist = Math.max(Math.abs(dx), Math.abs(dy))
        setModule(x, y, dist !== 2 && dist !== 4, true)
      }
    }
  }

  drawFinder(3, 3)
  drawFinder(size - 4, 3)
  drawFinder(3, size - 4)

  // Alignment patterns
  if (spec.alignment.length > 0) {
    for (const ay of spec.alignment) {
      for (const ax of spec.alignment) {
        if (reserved[ay * size + ax])
          continue
        for (let dy = -2; dy <= 2; dy++) {
          for (let dx = -2; dx <= 2; dx++) {
            const dist = Math.max(Math.abs(dx), Math.abs(dy))
            setModule(ax + dx, ay + dy, dist !== 1, true)
          }
        }
      }
    }
  }

  // Timing patterns
  for (let i = 8; i < size - 8; i++) {
    if (!reserved[6 * size + i])
      setModule(i, 6, i % 2 === 0, true)
    if (!reserved[i * size + 6])
      setModule(6, i, i % 2 === 0, true)
  }

  // Dark module & reserve format info areas
  setModule(8, size - 8, true, true)
  for (let i = 0; i < 9; i++) {
    if (!reserved[8 * size + i])
      reserved[8 * size + i] = 1
    if (!reserved[i * size + 8])
      reserved[i * size + 8] = 1
  }
  for (let i = 0; i < 8; i++) {
    reserved[8 * size + (size - 1 - i)] = 1
    reserved[(size - 1 - i) * size + 8] = 1
  }

  // Place data bits in zig-zag columns using Mask 0 ((x + y) % 2 === 0)
  let bitIndex = 0
  const totalBits = finalBytes.length * 8
  for (let right = size - 1; right >= 1; right -= 2) {
    if (right === 6)
      right = 5
    for (let vert = 0; vert < size; vert++) {
      for (let j = 0; j < 2; j++) {
        const x = right - j
        const upward = ((right + 1) & 2) === 0
        const y = upward ? size - 1 - vert : vert
        if (reserved[y * size + x])
          continue
        let dark = false
        if (bitIndex < totalBits) {
          const byte = finalBytes[bitIndex >>> 3]!
          dark = ((byte >>> (7 - (bitIndex & 7))) & 1) !== 0
          bitIndex += 1
        }
        // Mask pattern 0: (x + y) % 2 === 0
        if ((x + y) % 2 === 0)
          dark = !dark
        modules[y * size + x] = dark ? 1 : 0
      }
    }
  }

  // Format information for EC Level L (01) + Mask 0 (000) -> 15-bit BCH + mask 0x5412 = 0x77C4
  const formatBits = 0x77C4
  for (let i = 0; i < 15; i++) {
    const bit = ((formatBits >>> i) & 1) !== 0
    if (i < 6)
      setModule(8, i, bit, true)
    else if (i < 8)
      setModule(8, i + 1, bit, true)
    else
      setModule(8, size - 15 + i, bit, true)

    if (i < 8)
      setModule(size - 1 - i, 8, bit, true)
    else if (i < 9)
      setModule(15 - i, 8, bit, true)
    else
      setModule(14 - i, 8, bit, true)
  }

  return { size, modules }
}

// ============================================================================
// Share Card PNG Renderer (Browser Canvas2D + Embedded Brush Package)
// ============================================================================

export interface RenderBrushShareCardOptions {
  pkg?: SaierBrushPackageV1
  shareUrl?: string
  locale?: 'en' | 'zh'
}

export async function renderBrushShareCardPng(
  preset: BrushPreset,
  options: RenderBrushShareCardOptions = {},
): Promise<Uint8Array> {
  if (typeof document === 'undefined')
    throw new Error('renderBrushShareCardPng requires a browser DOM environment')

  const pkg = options.pkg ?? createBrushPackage([preset], {
    name: preset.name,
    author: preset.author,
    license: preset.license ?? 'CC0-1.0',
  })
  const pkgJson = serializeBrushPackage(pkg)
  const shareUrl = options.shareUrl || 'https://saier.yunle.fun/'
  const qr = generateQrMatrix(shareUrl)
  const preview = renderBrushPreview(preset, { width: 420, height: 108 })

  const width = 720
  const height = 400
  const canvas = document.createElement('canvas')
  canvas.width = width
  canvas.height = height
  const ctx = canvas.getContext('2d')
  if (!ctx)
    throw new Error('Could not initialize 2D context for Share Card')

  // Card background
  ctx.fillStyle = '#f8f6f2'
  ctx.fillRect(0, 0, width, height)

  // Subtle top accent bar
  const grad = ctx.createLinearGradient(0, 0, width, 0)
  grad.addColorStop(0, '#2563eb')
  grad.addColorStop(0.5, '#0ea5e9')
  grad.addColorStop(1, '#10b981')
  ctx.fillStyle = grad
  ctx.fillRect(0, 0, width, 6)

  // Header metadata
  const isZh = options.locale === 'zh'
  ctx.fillStyle = '#0f172a'
  ctx.font = '700 28px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  ctx.fillText(preset.name, 36, 62, 460)

  const authorText = preset.author?.name
    ? `${isZh ? '作者' : 'By'} ${preset.author.name}`
    : (isZh ? '云绘自定义笔刷' : 'Saier Custom Brush')
  const licenseText = preset.license ?? 'CC0-1.0'
  ctx.fillStyle = '#475569'
  ctx.font = '500 14px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  ctx.fillText(`${authorText}  ·  ${licenseText}`, 36, 90, 460)

  // Preview well
  ctx.fillStyle = '#ffffff'
  roundRect(ctx, 36, 114, 460, 146, 12)
  ctx.fill()
  ctx.strokeStyle = '#e2e8f0'
  ctx.lineWidth = 1.5
  ctx.stroke()

  // Draw canonical S-curve stroke inside preview well
  const previewCanvas = document.createElement('canvas')
  previewCanvas.width = preview.width
  previewCanvas.height = preview.height
  const pCtx = previewCanvas.getContext('2d')
  if (pCtx) {
    pCtx.putImageData(new ImageData(new Uint8ClampedArray(preview.pixels), preview.width, preview.height), 0, 0)
    ctx.drawImage(previewCanvas, 56, 133, 420, 108)
  }

  // Parameters row
  ctx.fillStyle = '#334155'
  ctx.font = '600 13px ui-monospace, SFMono-Regular, Menlo, monospace'
  const metaItems = [
    `${isZh ? '笔径' : 'SIZE'} ${Math.round(preset.size)}px`,
    `${isZh ? '不透明' : 'OPACITY'} ${Math.round(preset.opacity * 100)}%`,
    `${isZh ? '间距' : 'SPACING'} ${Math.round(preset.spacing * 100)}%`,
    `${isZh ? '圆度' : 'ROUND'} ${Math.round((preset.roundness ?? 1) * 100)}%`,
  ]
  ctx.fillText(metaItems.join('   ·   '), 36, 294, 460)

  // Remix badge if applicable
  if (preset.remixedFrom) {
    ctx.fillStyle = '#64748b'
    ctx.font = '500 12px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
    ctx.fillText(
      `${isZh ? '二改源自' : 'Remixed from'}: ${preset.remixedFrom.name}${preset.remixedFrom.author ? ` (${preset.remixedFrom.author})` : ''}`,
      36,
      322,
      460,
    )
  }

  // QR block on right
  ctx.fillStyle = '#ffffff'
  roundRect(ctx, 524, 52, 160, 198, 12)
  ctx.fill()
  ctx.strokeStyle = '#e2e8f0'
  ctx.stroke()

  const qrSizePx = 128
  const cell = qrSizePx / qr.size
  const qrX = 524 + (160 - qrSizePx) / 2
  const qrY = 66
  ctx.fillStyle = '#0f172a'
  for (let y = 0; y < qr.size; y++) {
    for (let x = 0; x < qr.size; x++) {
      if (qr.modules[y * qr.size + x])
        ctx.fillRect(qrX + x * cell, qrY + y * cell, Math.ceil(cell), Math.ceil(cell))
    }
  }
  ctx.fillStyle = '#475569'
  ctx.font = '600 11px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  ctx.textAlign = 'center'
  ctx.fillText(isZh ? '扫码或拖入画布试画' : 'Scan or drop to try live', 604, 224)
  ctx.textAlign = 'left'

  // Footer
  ctx.fillStyle = '#94a3b8'
  ctx.font = '500 12px -apple-system, BlinkMacSystemFont, "Segoe UI", sans-serif'
  ctx.fillText(
    isZh
      ? 'Saier 云绘 · 本 PNG 图片内置完整笔刷与笔尖数据包，可直接拖入云绘导入'
      : 'Saier · Drop this PNG card directly into Saier to import the full brush & tip data',
    36,
    368,
    648,
  )

  const blob = await new Promise<Blob>((resolve, reject) => {
    canvas.toBlob((out) => {
      if (out)
        resolve(out)
      else
        reject(new Error('Failed to encode share card PNG'))
    }, 'image/png')
  })
  const rawPng = new Uint8Array(await blob.arrayBuffer())
  return embedBrushPackageInPng(rawPng, pkgJson)
}

function roundRect(ctx: CanvasRenderingContext2D, x: number, y: number, w: number, h: number, r: number): void {
  ctx.beginPath()
  ctx.moveTo(x + r, y)
  ctx.arcTo(x + w, y, x + w, y + h, r)
  ctx.arcTo(x + w, y + h, x, y + h, r)
  ctx.arcTo(x, y + h, x, y, r)
  ctx.arcTo(x, y, x + w, y, r)
  ctx.closePath()
}
