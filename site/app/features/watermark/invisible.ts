/**
 * Cross-platform `SWM1` blind invisible watermark codec.
 * Bit-identical with `crates/saier-studio/src/watermark.rs` so PNGs exported
 * from Native Desktop Studio can be verified on Web and vice versa.
 */

export const SWM1_FRAME_BYTES = 64
export const SWM1_FRAME_BITS = SWM1_FRAME_BYTES * 8
export const SWM1_MAX_PAYLOAD_BYTES = 55
export const SWM1_MAX_KEY_BYTES = 64
export const MAX_SWM1_CANVAS_EDGE = 16_384
export const MAX_SWM1_PIXELS = 32_000_000

const SWM1_MAGIC = [0x53, 0x57, 0x4D, 0x31] as const // "SWM1"
const GRID_DIM = 16
const BLOCK_SIZE = 8
const MIN_BLOCK_ALPHA = 240

const utf8Encoder = new TextEncoder()
const utf8Decoder = new TextDecoder('utf-8', { fatal: true, ignoreBOM: true })

export interface InvisibleWatermarkEmbedStats {
  payloadBytes: number
  blocksEmbedded: number
  redundantCopies: number
  strength: number
}

export interface InvisibleWatermarkDetection {
  payload: string
  confidence: number
  redundantCopies: number
  phaseOffset: [number, number]
}

interface DctBasis {
  d0: Float64Array
  d1: Float64Array
}

let cachedBasis: DctBasis | undefined

function getDctBasis(): DctBasis {
  if (cachedBasis)
    return cachedBasis
  const b = (u: number, v: number, x: number, y: number): number =>
    0.25 * Math.cos(((2 * x + 1) * u * Math.PI) / 16) * Math.cos(((2 * y + 1) * v * Math.PI) / 16)
  const d0 = new Float64Array(64)
  const d1 = new Float64Array(64)
  for (let y = 0; y < BLOCK_SIZE; y++) {
    for (let x = 0; x < BLOCK_SIZE; x++) {
      const idx = y * BLOCK_SIZE + x
      d0[idx] = (b(2, 3, x, y) - b(3, 2, x, y)) / Math.SQRT2
      d1[idx] = (b(1, 4, x, y) - b(4, 1, x, y)) / Math.SQRT2
    }
  }
  cachedBasis = { d0, d1 }
  return cachedBasis
}

/** Rust-compatible rounding (half away from zero). */
function roundHalfAwayFromZero(value: number): number {
  return value < 0 ? -Math.round(-value) : Math.round(value)
}

function clampInt(v: number, lo: number, hi: number): number {
  return v < lo ? lo : v > hi ? hi : v
}

function validateCanvasBudget(width: number, height: number): string | null {
  if (!Number.isInteger(width) || !Number.isInteger(height) || width <= 0 || height <= 0)
    return '图像缓冲尺寸无效'
  if (width > MAX_SWM1_CANVAS_EDGE || height > MAX_SWM1_CANVAS_EDGE)
    return `画布单边尺寸 (${width}×${height}) 超过水印安全上限 ${MAX_SWM1_CANVAS_EDGE}px`
  const pixels = width * height
  if (pixels > MAX_SWM1_PIXELS)
    return `画布总像素 (${width}×${height}) 超过水印安全上限 ${MAX_SWM1_PIXELS / 1_000_000} MP`
  return null
}

function validateKey(key: string): string | null {
  const bytes = utf8Encoder.encode(key).length
  if (bytes > SWM1_MAX_KEY_BYTES)
    return `隐式水印密钥超过 ${SWM1_MAX_KEY_BYTES} 字节（当前 ${bytes} 字节）`
  return null
}

/** IEEE 802.3 CRC-32 (`0xEDB88320`) matching Rust `swm1_crc32` bit-for-bit. */
export function swm1Crc32(bytes: Uint8Array | Uint8ClampedArray, length = bytes.length): number {
  let crc = 0xFFFFFFFF
  for (let i = 0; i < length; i++) {
    crc ^= bytes[i]!
    for (let b = 0; b < 8; b++) {
      const mask = -(crc & 1)
      crc = (crc >>> 1) ^ (0xEDB88320 & mask)
    }
  }
  return (~crc) >>> 0
}

/** FNV-1a 32-bit hash over UTF-8 bytes of `"SWM1:" + key`, expanded via SplitMix32 into 16 u32 words. */
export function swm1MaskWords(key: string): Uint32Array {
  const input = utf8Encoder.encode(`SWM1:${key}`)
  let hash = 0x811C9DC5
  for (let i = 0; i < input.length; i++) {
    hash ^= input[i]!
    hash = Math.imul(hash, 0x01000193) >>> 0
  }
  let state = hash >>> 0
  const words = new Uint32Array(16)
  for (let w = 0; w < 16; w++) {
    state = (state + 0x9E3779B9) >>> 0
    let z = state
    z = Math.imul(z ^ (z >>> 16), 0x85EBCA6B) >>> 0
    z = Math.imul(z ^ (z >>> 13), 0xC2B2AE35) >>> 0
    words[w] = (z ^ (z >>> 16)) >>> 0
  }
  return words
}

function maskBitAt(words: Uint32Array, slot: number): number {
  return (words[slot >>> 5]! >>> (slot & 31)) & 1
}

/** Encodes a UTF-8 payload (`1..=55` bytes) into a 64-byte `SWM1` frame with trailing CRC-32. */
export function swm1BuildFrame(payload: string): Uint8Array {
  const bytes = utf8Encoder.encode(payload)
  if (!bytes.length)
    throw new Error('隐式水印内容不能为空')
  if (bytes.length > SWM1_MAX_PAYLOAD_BYTES)
    throw new Error(`隐式水印内容超过 ${SWM1_MAX_PAYLOAD_BYTES} 字节（当前 ${bytes.length} 字节，中文每字约占 3 字节）`)
  const frame = new Uint8Array(SWM1_FRAME_BYTES)
  frame[0] = SWM1_MAGIC[0]
  frame[1] = SWM1_MAGIC[1]
  frame[2] = SWM1_MAGIC[2]
  frame[3] = SWM1_MAGIC[3]
  frame[4] = bytes.length
  frame.set(bytes, 5)
  const crc = swm1Crc32(frame, 60)
  frame[60] = (crc >>> 24) & 0xFF
  frame[61] = (crc >>> 16) & 0xFF
  frame[62] = (crc >>> 8) & 0xFF
  frame[63] = crc & 0xFF
  return frame
}

/** Builds the 512 XOR-masked bits embedded into each 16×16 block macro-tile. */
export function swm1BuildMaskedBits(payload: string, key = ''): Uint8Array {
  const keyErr = validateKey(key)
  if (keyErr)
    throw new Error(keyErr)
  const frame = swm1BuildFrame(payload)
  const words = swm1MaskWords(key)
  const bits = new Uint8Array(SWM1_FRAME_BITS)
  for (let slot = 0; slot < SWM1_FRAME_BITS; slot++) {
    const frameBit = (frame[slot >>> 3]! >>> (7 - (slot & 7))) & 1
    bits[slot] = frameBit ^ maskBitAt(words, slot)
  }
  return bits
}

function isOpaqueBlock(rgba: Uint8ClampedArray | Uint8Array, width: number, bx: number, by: number): boolean {
  const x0 = bx * BLOCK_SIZE
  const y0 = by * BLOCK_SIZE
  for (let dy = 0; dy < BLOCK_SIZE; dy++) {
    const row = (y0 + dy) * width + x0
    for (let dx = 0; dx < BLOCK_SIZE; dx++) {
      if (rgba[(row + dx) * 4 + 3]! < MIN_BLOCK_ALPHA)
        return false
    }
  }
  return true
}

/**
 * Embeds an `SWM1` blind watermark in-place into a straight sRGB RGBA8 buffer.
 * Preflights full coverage, bounds distortion on a working copy, and verifies immediate
 * blind extraction before mutating `rgba` so failures never leave partial modifications.
 */
export function embedInvisibleWatermarkRgba(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  payload: string,
  key = '',
  strength = 0.5,
): InvisibleWatermarkEmbedStats {
  const budgetErr = validateCanvasBudget(width, height)
  if (budgetErr)
    throw new Error(budgetErr)
  const keyErr = validateKey(key)
  if (keyErr)
    throw new Error(keyErr)
  const expected = width * height * 4
  if (rgba.length < expected)
    throw new Error('图像缓冲尺寸无效')
  const blocksX = Math.floor(width / BLOCK_SIZE)
  const blocksY = Math.floor(height / BLOCK_SIZE)
  if (blocksX < GRID_DIM || blocksY < GRID_DIM)
    throw new Error('画布至少需要 128×128 像素的不透明区域才能写入隐式水印')

  const clampedStrength = Number.isFinite(strength) ? Math.min(1, Math.max(0.15, strength)) : 0.5
  const margin = clampedStrength * 18
  const maxStep = Math.min(28, Math.max(8, clampedStrength * 24))
  const maxTotal = roundHalfAwayFromZero(Math.min(48, Math.max(16, clampedStrength * 48)))
  const maskedBits = swm1BuildMaskedBits(payload, key)
  const { d0, d1 } = getDctBasis()

  // Preflight full 16×16 phase-cell coverage before allocating or modifying pixels.
  const cellCounts = new Uint32Array(GRID_DIM * GRID_DIM)
  for (let by = 0; by < blocksY; by++) {
    for (let bx = 0; bx < blocksX; bx++) {
      if (isOpaqueBlock(rgba, width, bx, by)) {
        const cell = (by & 15) * GRID_DIM + (bx & 15)
        cellCounts[cell] = cellCounts[cell]! + 1
      }
    }
  }
  let minCopies = Infinity
  for (let c = 0; c < cellCounts.length; c++) {
    if (cellCounts[c]! < minCopies)
      minCopies = cellCounts[c]!
  }
  if (!Number.isFinite(minCopies) || minCopies === 0)
    throw new Error('不透明区域不足以覆盖完整的 128×128 隐式水印网格')

  // Work on a copy so verification failure leaves the caller's buffer untouched.
  const working = new Uint8ClampedArray(rgba.subarray(0, expected))
  const origR = new Int32Array(64)
  const origG = new Int32Array(64)
  const origB = new Int32Array(64)
  const lum = new Float64Array(64)
  const deltaY = new Float64Array(64)
  let blocksEmbedded = 0

  for (let by = 0; by < blocksY; by++) {
    for (let bx = 0; bx < blocksX; bx++) {
      if (!isOpaqueBlock(working, width, bx, by))
        continue
      const cell = (by & 15) * GRID_DIM + (bx & 15)
      const slot0 = cell * 2
      const s0 = maskedBits[slot0] ? 1 : -1
      const s1 = maskedBits[slot0 + 1] ? 1 : -1
      const x0 = bx * BLOCK_SIZE
      const y0 = by * BLOCK_SIZE

      for (let dy = 0; dy < BLOCK_SIZE; dy++) {
        const row = (y0 + dy) * width + x0
        for (let dx = 0; dx < BLOCK_SIZE; dx++) {
          const i = (row + dx) * 4
          const k = dy * BLOCK_SIZE + dx
          origR[k] = working[i]!
          origG[k] = working[i + 1]!
          origB[k] = working[i + 2]!
        }
      }

      for (let pass = 0; pass < 4; pass++) {
        for (let dy = 0; dy < BLOCK_SIZE; dy++) {
          const row = (y0 + dy) * width + x0
          for (let dx = 0; dx < BLOCK_SIZE; dx++) {
            const i = (row + dx) * 4
            lum[dy * BLOCK_SIZE + dx] = 0.299 * working[i]! + 0.587 * working[i + 1]! + 0.114 * working[i + 2]!
          }
        }
        let p0 = 0
        let p1 = 0
        for (let k = 0; k < 64; k++) {
          p0 += lum[k]! * d0[k]!
          p1 += lum[k]! * d1[k]!
        }
        if (pass > 0 && s0 * p0 >= margin * 0.85 && s1 * p1 >= margin * 0.85)
          break

        deltaY.fill(0)
        let modified = false
        if (s0 * p0 < margin) {
          const scale = s0 * ((margin - s0 * p0) + 1)
          for (let k = 0; k < 64; k++)
            deltaY[k] = deltaY[k]! + scale * d0[k]!
          modified = true
        }
        if (s1 * p1 < margin) {
          const scale = s1 * ((margin - s1 * p1) + 1)
          for (let k = 0; k < 64; k++)
            deltaY[k] = deltaY[k]! + scale * d1[k]!
          modified = true
        }
        if (!modified)
          break

        let blockChanged = false
        for (let dy = 0; dy < BLOCK_SIZE; dy++) {
          const row = (y0 + dy) * width + x0
          for (let dx = 0; dx < BLOCK_SIZE; dx++) {
            const k = dy * BLOCK_SIZE + dx
            const clampedStep = Math.min(maxStep, Math.max(-maxStep, deltaY[k]!))
            const d = roundHalfAwayFromZero(clampedStep)
            if (d === 0)
              continue
            const i = (row + dx) * 4
            const nr = clampInt(clampInt(working[i]! + d, origR[k]! - maxTotal, origR[k]! + maxTotal), 0, 255)
            const ng = clampInt(clampInt(working[i + 1]! + d, origG[k]! - maxTotal, origG[k]! + maxTotal), 0, 255)
            const nb = clampInt(clampInt(working[i + 2]! + d, origB[k]! - maxTotal, origB[k]! + maxTotal), 0, 255)
            if (nr !== working[i] || ng !== working[i + 1] || nb !== working[i + 2]) {
              working[i] = nr
              working[i + 1] = ng
              working[i + 2] = nb
              blockChanged = true
            }
          }
        }
        if (!blockChanged)
          break
      }

      blocksEmbedded++
    }
  }

  const verified = extractInvisibleWatermarkRgba(working, width, height, key)
  if (!verified || verified.payload !== payload)
    throw new Error('当前画面高对比度或透明区域限制导致隐式水印校验未通过，请提高嵌入强度或增大画布')

  rgba.set(working, 0)
  return {
    payloadBytes: utf8Encoder.encode(payload).length,
    blocksEmbedded,
    redundantCopies: minCopies,
    strength: clampedStrength,
  }
}

/** Blindly detects and decodes an `SWM1` watermark from a straight sRGB RGBA8 buffer. */
export function extractInvisibleWatermarkRgba(
  rgba: Uint8ClampedArray | Uint8Array,
  width: number,
  height: number,
  key = '',
): InvisibleWatermarkDetection | null {
  if (validateCanvasBudget(width, height) || validateKey(key))
    return null
  const expected = width * height * 4
  if (rgba.length < expected)
    return null
  const blocksX = Math.floor(width / BLOCK_SIZE)
  const blocksY = Math.floor(height / BLOCK_SIZE)
  if (blocksX < GRID_DIM || blocksY < GRID_DIM)
    return null

  const { d0, d1 } = getDctBasis()
  const votes0 = new Float64Array(GRID_DIM * GRID_DIM)
  const votes1 = new Float64Array(GRID_DIM * GRID_DIM)
  const counts = new Uint32Array(GRID_DIM * GRID_DIM)

  for (let by = 0; by < blocksY; by++) {
    for (let bx = 0; bx < blocksX; bx++) {
      if (!isOpaqueBlock(rgba, width, bx, by))
        continue
      const x0 = bx * BLOCK_SIZE
      const y0 = by * BLOCK_SIZE
      let p0 = 0
      let p1 = 0
      for (let dy = 0; dy < BLOCK_SIZE; dy++) {
        const row = (y0 + dy) * width + x0
        for (let dx = 0; dx < BLOCK_SIZE; dx++) {
          const i = (row + dx) * 4
          const yVal = 0.299 * rgba[i]! + 0.587 * rgba[i + 1]! + 0.114 * rgba[i + 2]!
          const k = dy * BLOCK_SIZE + dx
          p0 += yVal * d0[k]!
          p1 += yVal * d1[k]!
        }
      }
      const cell = (by & 15) * GRID_DIM + (bx & 15)
      votes0[cell] = votes0[cell]! + p0
      votes1[cell] = votes1[cell]! + p1
      counts[cell] = counts[cell]! + 1
    }
  }

  let minCopies = Infinity
  for (let c = 0; c < counts.length; c++) {
    if (counts[c]! < minCopies)
      minCopies = counts[c]!
  }
  if (!Number.isFinite(minCopies) || minCopies === 0)
    return null

  const words = swm1MaskWords(key)
  const frame = new Uint8Array(SWM1_FRAME_BYTES)

  for (let phaseY = 0; phaseY < GRID_DIM; phaseY++) {
    for (let phaseX = 0; phaseX < GRID_DIM; phaseX++) {
      frame.fill(0)
      let magSum = 0
      for (let slot = 0; slot < SWM1_FRAME_BITS; slot++) {
        const cellIdx = slot >>> 1
        const pair = slot & 1
        const cy = Math.floor(cellIdx / GRID_DIM)
        const cx = cellIdx % GRID_DIM
        const srcCell = ((cy + phaseY) & 15) * GRID_DIM + ((cx + phaseX) & 15)
        const v = pair === 0 ? votes0[srcCell]! : votes1[srcCell]!
        const c = counts[srcCell]!
        magSum += Math.abs(v) / c
        const rawBit = v >= 0 ? 1 : 0
        const decodedBit = rawBit ^ maskBitAt(words, slot)
        if (decodedBit)
          frame[slot >>> 3] = frame[slot >>> 3]! | (1 << (7 - (slot & 7)))
      }

      if (
        frame[0] !== SWM1_MAGIC[0]
        || frame[1] !== SWM1_MAGIC[1]
        || frame[2] !== SWM1_MAGIC[2]
        || frame[3] !== SWM1_MAGIC[3]
      ) {
        continue
      }
      const len = frame[4]!
      if (len === 0 || len > SWM1_MAX_PAYLOAD_BYTES)
        continue
      let paddingOk = true
      for (let i = 5 + len; i < 60; i++) {
        if (frame[i] !== 0) {
          paddingOk = false
          break
        }
      }
      if (!paddingOk)
        continue
      const expectedCrc = swm1Crc32(frame, 60)
      const actualCrc = ((frame[60]! << 24) | (frame[61]! << 16) | (frame[62]! << 8) | frame[63]!) >>> 0
      if (actualCrc !== expectedCrc)
        continue
      try {
        const payload = utf8Decoder.decode(frame.subarray(5, 5 + len))
        const confidence = Math.min(1, Math.max(0, (magSum / SWM1_FRAME_BITS) / 9))
        return {
          payload,
          confidence,
          redundantCopies: minCopies,
          phaseOffset: [phaseX, phaseY],
        }
      }
      catch {
        continue
      }
    }
  }

  return null
}

/** Validates an `SWM1` secret key against the cross-platform UTF-8 byte cap. */
export function validateSwm1Key(key: string): void {
  const err = validateKey(key)
  if (err)
    throw new Error(err)
}

/** Validates canvas edge and total pixel budget before reading pixels or allocating intermediates. */
export function validateSwm1CanvasBudget(width: number, height: number): void {
  const err = validateCanvasBudget(width, height)
  if (err)
    throw new Error(err)
}

/** Embeds an `SWM1` watermark directly onto an `HTMLCanvasElement`, verifying actual readback before committing. */
export function embedInvisibleWatermarkCanvas(
  canvas: HTMLCanvasElement,
  payload: string,
  key = '',
  strength = 0.5,
): InvisibleWatermarkEmbedStats {
  validateSwm1CanvasBudget(canvas.width, canvas.height)
  validateSwm1Key(key)
  const srcCtx = canvas.getContext('2d', { willReadFrequently: true })
  if (!srcCtx)
    throw new Error('无法读取画布像素')
  const img = srcCtx.getImageData(0, 0, canvas.width, canvas.height)
  const stats = embedInvisibleWatermarkRgba(img.data, canvas.width, canvas.height, payload, key, strength)

  // Verify on a temporary canvas so premultiplication rounding cannot corrupt `canvas` on failure.
  const tmp = document.createElement('canvas')
  tmp.width = canvas.width
  tmp.height = canvas.height
  const tmpCtx = tmp.getContext('2d', { willReadFrequently: true })!
  tmpCtx.putImageData(img, 0, 0)
  const readback = tmpCtx.getImageData(0, 0, tmp.width, tmp.height)
  const verified = extractInvisibleWatermarkRgba(readback.data, tmp.width, tmp.height, key)
  if (!verified || verified.payload !== payload)
    throw new Error('画布预乘转换后隐式水印校验未通过，请提高嵌入强度或检查透明区域')

  srcCtx.putImageData(img, 0, 0)
  return stats
}

/**
 * Generates a sparse transparent overlay canvas containing ONLY modified fully opaque (`alpha === 255`)
 * pixels so compositing it above mixed opaque/translucent artwork never alters translucent regions.
 */
export function embedInvisibleWatermarkSparseCanvas(
  sourceCanvas: HTMLCanvasElement,
  payload: string,
  key = '',
  strength = 0.5,
): { canvas: HTMLCanvasElement, stats: InvisibleWatermarkEmbedStats, changedPixels: number } {
  validateSwm1CanvasBudget(sourceCanvas.width, sourceCanvas.height)
  validateSwm1Key(key)
  const ctx = sourceCanvas.getContext('2d', { willReadFrequently: true })
  if (!ctx)
    throw new Error('无法读取画布像素')
  const orig = ctx.getImageData(0, 0, sourceCanvas.width, sourceCanvas.height)
  const working = new Uint8ClampedArray(orig.data)
  // Force SWM1 to skip any pixel that is not fully opaque so SrcOver preserves original alpha.
  for (let i = 0; i < working.length; i += 4) {
    if (orig.data[i + 3]! < 255)
      working[i + 3] = 0
  }
  const stats = embedInvisibleWatermarkRgba(working, sourceCanvas.width, sourceCanvas.height, payload, key, strength)

  // Verify on the true intended composite (including untouched alpha>=240 pixels) before returning.
  const finalRgba = new Uint8ClampedArray(orig.data)
  let changedPixels = 0
  for (let i = 0; i < working.length; i += 4) {
    if (orig.data[i + 3] !== 255)
      continue
    if (
      working[i] === orig.data[i]
      && working[i + 1] === orig.data[i + 1]
      && working[i + 2] === orig.data[i + 2]
    ) {
      continue
    }
    finalRgba[i] = working[i]!
    finalRgba[i + 1] = working[i + 1]!
    finalRgba[i + 2] = working[i + 2]!
    changedPixels++
  }
  const verified = extractInvisibleWatermarkRgba(finalRgba, sourceCanvas.width, sourceCanvas.height, key)
  if (!verified || verified.payload !== payload)
    throw new Error('半透明区域导致合成后隐式水印校验未通过，请提高强度或减少高对比半透明区域')

  const outCanvas = document.createElement('canvas')
  outCanvas.width = sourceCanvas.width
  outCanvas.height = sourceCanvas.height
  const outCtx = outCanvas.getContext('2d')!
  const outImg = outCtx.createImageData(sourceCanvas.width, sourceCanvas.height)
  for (let i = 0; i < working.length; i += 4) {
    if (orig.data[i + 3] !== 255)
      continue
    if (
      working[i] === orig.data[i]
      && working[i + 1] === orig.data[i + 1]
      && working[i + 2] === orig.data[i + 2]
    ) {
      continue
    }
    outImg.data[i] = working[i]!
    outImg.data[i + 1] = working[i + 1]!
    outImg.data[i + 2] = working[i + 2]!
    outImg.data[i + 3] = 255
  }
  outCtx.putImageData(outImg, 0, 0)
  return { canvas: outCanvas, stats, changedPixels }
}

/** Detects and decodes an `SWM1` watermark from an `HTMLCanvasElement`. */
export function extractInvisibleWatermarkCanvas(
  canvas: HTMLCanvasElement,
  key = '',
): InvisibleWatermarkDetection | null {
  validateSwm1CanvasBudget(canvas.width, canvas.height)
  validateSwm1Key(key)
  const ctx = canvas.getContext('2d', { willReadFrequently: true })
  if (!ctx)
    return null
  const img = ctx.getImageData(0, 0, canvas.width, canvas.height)
  return extractInvisibleWatermarkRgba(img.data, canvas.width, canvas.height, key)
}
