import type { BrushPreset, BrushTip } from '../brush'
import { computeBytesFingerprint } from './brushPackage'

export interface AbrExtractOptions {
  /** Maximum tip dimension after downsampling (default 256, max 512). */
  maxDimension?: number
  /** Maximum number of sampled tips to extract (default 32). */
  maxTips?: number
  /** Prefix used when generating tip & preset IDs. */
  idPrefix?: string
}

export interface AbrExtractResult {
  version: number
  subVersion: number
  tips: BrushTip[]
  presets: BrushPreset[]
  warnings: string[]
}

export class AbrParseError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'AbrParseError'
  }
}

/**
 * Pure-TS Photoshop `.abr` (v6 / v10 `8BIMsamp`) grayscale sampled brush tip extractor.
 * Extracts 8-bit grayscale tip masks (uncompressed and PackBits RLE) and synthesizes
 * ready-to-use {@link BrushTip} + {@link BrushPreset} pairs.
 */
export function extractAbrBrushTips(
  input: ArrayBuffer | Uint8Array,
  options: AbrExtractOptions = {},
): AbrExtractResult {
  const bytes = input instanceof Uint8Array ? input : new Uint8Array(input)
  if (bytes.length < 12)
    throw new AbrParseError('Invalid ABR file: too short')

  const view = new DataView(bytes.buffer, bytes.byteOffset, bytes.byteLength)
  const version = view.getUint16(0, false)
  const subVersion = view.getUint16(2, false)

  if (version !== 6 && version !== 10 && version !== 7)
    throw new AbrParseError(`Unsupported ABR version ${version} (only v6/v7/v10 sampled tips are supported)`)

  const maxDim = Math.max(16, Math.min(512, options.maxDimension ?? 256))
  const maxTips = Math.max(1, Math.min(64, options.maxTips ?? 32))
  const prefix = (options.idPrefix ?? 'abr').replace(/[^\w-]/g, '-').toLowerCase() || 'abr'
  const warnings: string[] = []

  const sampBounds = find8BimSection(bytes, view, 'samp')
  if (!sampBounds)
    throw new AbrParseError('ABR file does not contain an 8BIMsamp tip section')

  const tips: BrushTip[] = []
  const presets: BrushPreset[] = []
  let cursor = sampBounds.start
  let index = 0

  while (cursor + 4 <= sampBounds.end && tips.length < maxTips) {
    const sampleSize = view.getUint32(cursor, false)
    cursor += 4
    if (sampleSize === 0 || cursor + sampleSize > sampBounds.end)
      break

    const sampleEnd = cursor + sampleSize
    index += 1
    try {
      const parsed = parseSampEntry(bytes, view, cursor, sampleEnd, version, subVersion)
      if (parsed) {
        const normalized = normalizeTipDimensions(parsed.width, parsed.height, parsed.alpha, maxDim)
        const id = `${prefix}-tip-${index}`
        const name = `ABR Tip ${index}`
        const tip: BrushTip = {
          id,
          name,
          shape: 'bitmap',
          hardness: 0,
          width: normalized.width,
          height: normalized.height,
          alpha: normalized.alpha,
          sha256: computeBytesFingerprint(normalized.alpha),
          custom: true,
        }
        tips.push(tip)
        presets.push({
          id: `${prefix}-brush-${index}`,
          name,
          group: 'Imported',
          source: 'custom',
          custom: true,
          tags: ['imported', 'abr'],
          engine: 'simple',
          tipId: tip.id,
          license: 'custom',
          size: Math.max(12, Math.min(64, Math.round(Math.max(normalized.width, normalized.height) * 0.25))),
          opacity: 0.92,
          spacing: 0.18,
          hardness: 0,
          angleFollow: true,
          minSizeRatio: 0.25,
          maxSizeRatio: 1,
          minOpacity: 0.5,
          maxOpacity: 1,
        })
      }
    }
    catch (error) {
      warnings.push(`Tip #${index} skipped: ${error instanceof Error ? error.message : String(error)}`)
    }

    // Samples in 8BIMsamp are padded to 4-byte boundaries
    cursor = align4(sampleEnd)
  }

  if (tips.length === 0)
    throw new AbrParseError('No readable grayscale brush tips found in ABR file')

  return {
    version,
    subVersion,
    tips,
    presets,
    warnings,
  }
}

function find8BimSection(
  bytes: Uint8Array,
  view: DataView,
  tag: string,
): { start: number, end: number } | undefined {
  let offset = 4
  while (offset + 12 <= bytes.length) {
    const sig = ascii(bytes, offset, 4)
    if (sig !== '8BIM')
      break
    const key = ascii(bytes, offset + 4, 4)
    const size = view.getUint32(offset + 8, false)
    const dataStart = offset + 12
    const dataEnd = Math.min(bytes.length, dataStart + size)
    if (key === tag)
      return { start: dataStart, end: dataEnd }
    offset = align4(dataEnd)
  }
  return undefined
}

function parseSampEntry(
  bytes: Uint8Array,
  view: DataView,
  start: number,
  end: number,
  version: number,
  subVersion: number,
): { width: number, height: number, alpha: Uint8Array } | undefined {
  let offset = start
  // Skip brush tag (37 bytes in v6.1, variable Pascal string in v6.2 / v10)
  if (version === 6 && subVersion === 1) {
    offset += 37 + 10
  }
  else {
    // Pascal-like or 4-byte-padded identifier in v6.2 / v10: locate bounding box header
    // Standard ABR v6.2/v10: 37 bytes ID + 264 bytes misc or 47 bytes header before bounds (top,left,bottom,right)
    // Scan cleanly if exact offset doesn't yield valid 8-bit grayscale header
    const candidateOffsets = [start + 47, start + 301, start + 263, start + 37]
    let foundOffset: number | undefined
    for (const candidate of candidateOffsets) {
      if (isValidTipHeaderAt(bytes, view, candidate, end)) {
        foundOffset = candidate
        break
      }
    }
    if (foundOffset === undefined) {
      // Bounded fallback scan within the first 320 bytes of sample
      const scanLimit = Math.min(end - 19, start + 320)
      for (let probe = start; probe <= scanLimit; probe++) {
        if (isValidTipHeaderAt(bytes, view, probe, end)) {
          foundOffset = probe
          break
        }
      }
    }
    if (foundOffset === undefined)
      return undefined
    offset = foundOffset
  }

  if (offset + 19 > end)
    return undefined

  const top = view.getInt32(offset, false)
  const left = view.getInt32(offset + 4, false)
  const bottom = view.getInt32(offset + 8, false)
  const right = view.getInt32(offset + 12, false)
  const depth = view.getInt16(offset + 16, false)
  const compression = bytes[offset + 18]!

  const width = right - left
  const height = bottom - top
  if (width <= 0 || height <= 0 || width > 4096 || height > 4096 || depth !== 8)
    return undefined

  const pixelStart = offset + 19
  let alpha: Uint8Array
  if (compression === 0) {
    const needed = width * height
    if (pixelStart + needed > end)
      return undefined
    alpha = bytes.slice(pixelStart, pixelStart + needed)
  }
  else if (compression === 1) {
    alpha = decodePackBits(bytes, view, pixelStart, end, width, height)
  }
  else {
    return undefined
  }

  return { width, height, alpha }
}

function isValidTipHeaderAt(
  bytes: Uint8Array,
  view: DataView,
  offset: number,
  end: number,
): boolean {
  if (offset + 19 > end)
    return false
  const top = view.getInt32(offset, false)
  const left = view.getInt32(offset + 4, false)
  const bottom = view.getInt32(offset + 8, false)
  const right = view.getInt32(offset + 12, false)
  const depth = view.getInt16(offset + 16, false)
  const compression = bytes[offset + 18]!

  const width = right - left
  const height = bottom - top
  if (width <= 0 || height <= 0 || width > 4096 || height > 4096)
    return false
  if (depth !== 8 || (compression !== 0 && compression !== 1))
    return false
  if (compression === 0)
    return offset + 19 + width * height === end || offset + 19 + width * height <= end
  // PackBits row byte-count table must fit
  return offset + 19 + height * 2 <= end
}

function decodePackBits(
  bytes: Uint8Array,
  view: DataView,
  start: number,
  end: number,
  width: number,
  height: number,
): Uint8Array {
  const rowCountsBytes = height * 2
  if (start + rowCountsBytes > end)
    throw new AbrParseError('Truncated PackBits row table')

  const rowLengths = new Uint16Array(height)
  for (let y = 0; y < height; y++)
    rowLengths[y] = view.getUint16(start + y * 2, false)

  const out = new Uint8Array(width * height)
  let cursor = start + rowCountsBytes

  for (let y = 0; y < height; y++) {
    const rowEnd = Math.min(end, cursor + rowLengths[y]!)
    let outX = 0
    const rowOffset = y * width

    while (cursor < rowEnd && outX < width) {
      const n = (bytes[cursor]! << 24) >> 24 // signed int8
      cursor += 1
      if (n >= 0) {
        const count = n + 1
        for (let i = 0; i < count && cursor < rowEnd && outX < width; i++) {
          out[rowOffset + outX] = bytes[cursor]!
          cursor += 1
          outX += 1
        }
      }
      else if (n >= -127) {
        const count = -n + 1
        const val = cursor < rowEnd ? bytes[cursor]! : 0
        cursor += 1
        for (let i = 0; i < count && outX < width; i++) {
          out[rowOffset + outX] = val
          outX += 1
        }
      }
    }
    cursor = rowEnd
  }

  return out
}

function normalizeTipDimensions(
  width: number,
  height: number,
  alpha: Uint8Array,
  maxDim: number,
): { width: number, height: number, alpha: Uint8Array } {
  if (width <= maxDim && height <= maxDim)
    return { width, height, alpha }

  const scale = maxDim / Math.max(width, height)
  const targetW = Math.max(1, Math.round(width * scale))
  const targetH = Math.max(1, Math.round(height * scale))
  const out = new Uint8Array(targetW * targetH)

  for (let y = 0; y < targetH; y++) {
    const sy = Math.min(height - 1, Math.floor((y + 0.5) * height / targetH))
    for (let x = 0; x < targetW; x++) {
      const sx = Math.min(width - 1, Math.floor((x + 0.5) * width / targetW))
      out[y * targetW + x] = alpha[sy * width + sx]!
    }
  }
  return { width: targetW, height: targetH, alpha: out }
}

function ascii(bytes: Uint8Array, start: number, length: number): string {
  let out = ''
  for (let i = 0; i < length; i++)
    out += String.fromCharCode(bytes[start + i]!)
  return out
}

function align4(n: number): number {
  return (n + 3) & ~3
}
