function writeChecksum(chunk: Uint8Array): void {
  let crc = 0xFFFFFFFF
  for (const byte of chunk.subarray(4, -4)) {
    crc ^= byte
    for (let i = 0; i < 8; i++)
      crc = (crc >>> 1) ^ (crc & 1 ? 0xEDB88320 : 0)
  }
  new DataView(chunk.buffer, chunk.byteOffset, chunk.byteLength).setUint32(chunk.length - 4, (crc ^ 0xFFFFFFFF) >>> 0)
}

/** Encode one ASCII tEXt field for insertion after IHDR, without decoding or copying the image. */
export function createPrintPngTextChunk(keyword: string, value: string): Uint8Array<ArrayBuffer> {
  if (!keyword.length || keyword.length > 79 || keyword.trim() !== keyword || keyword.includes('  '))
    throw new RangeError('Invalid PNG keyword')
  const payload = `${keyword}\0${value}`
  const chunk = new Uint8Array(payload.length + 12)
  const view = new DataView(chunk.buffer)
  view.setUint32(0, payload.length)
  view.setUint32(4, 0x74455874) // tEXt
  for (let i = 0; i < payload.length; i++) {
    const code = payload.charCodeAt(i)
    if (i !== keyword.length && (code < 32 || code > 126))
      throw new RangeError('Expected printable ASCII in PNG text field')
    chunk[i + 8] = code
  }
  writeChecksum(chunk)
  return chunk
}

/**
 * Set the physical pixel size of an encoded PNG without touching the image data.
 * The pHYs chunk stores pixels per metre with a CRC-32 over its type and payload.
 */
export function setPrintPngDpi(png: Uint8Array, dpi: number): Uint8Array<ArrayBuffer> {
  if (!Number.isFinite(dpi) || dpi < 1 || dpi > 2400)
    throw new RangeError('Invalid print resolution')
  const signature = [137, 80, 78, 71, 13, 10, 26, 10]
  if (signature.some((v, i) => png[i] !== v))
    throw new Error('Invalid PNG signature')

  const chunk = new Uint8Array(21)
  const view = new DataView(chunk.buffer)
  const ppm = Math.round(dpi / 0.0254)
  view.setUint32(0, 9)
  view.setUint32(4, 0x70485973) // pHYs
  view.setUint32(8, ppm)
  view.setUint32(12, ppm)
  chunk[16] = 1
  writeChecksum(chunk)

  const input = new DataView(png.buffer, png.byteOffset, png.byteLength)
  let offset = 8
  while (offset + 12 <= png.length) {
    const length = input.getUint32(offset) + 12
    const type = input.getUint32(offset + 4)
    if (offset + length > png.length)
      break
    // Replace an encoder's existing density, or insert immediately before IDAT.
    if (type === 0x70485973 || type === 0x49444154) {
      const skip = type === 0x70485973 ? length : 0
      const result = new Uint8Array(png.length - skip + chunk.length)
      result.set(png.subarray(0, offset))
      result.set(chunk, offset)
      result.set(png.subarray(offset + skip), offset + chunk.length)
      return result
    }
    offset += length
  }
  throw new Error('Missing PNG image data')
}
