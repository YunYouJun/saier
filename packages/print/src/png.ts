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
  let crc = 0xFFFFFFFF
  for (const byte of chunk.subarray(4, 17)) {
    crc ^= byte
    for (let i = 0; i < 8; i++)
      crc = (crc >>> 1) ^ (crc & 1 ? 0xEDB88320 : 0)
  }
  view.setUint32(17, (crc ^ 0xFFFFFFFF) >>> 0)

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
