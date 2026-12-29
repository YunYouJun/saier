import { rgbaToCmykBytes } from './cmyk'

/** One full-canvas layer embedded inside a layered Photoshop PSD file. */
export interface PsdLayerInput {
  name: string
  rgba: Uint8ClampedArray | Uint8Array
  visible?: boolean
}

export interface PsdEncodeOptions {
  width: number
  height: number
  dpi: number
  colorMode: 'rgb' | 'cmyk'
  layers: readonly PsdLayerInput[]
  compositeRgba: Uint8ClampedArray | Uint8Array
}

class ByteWriter {
  private buf: Uint8Array
  private view: DataView
  private pos = 0

  constructor(initialSize = 65536) {
    this.buf = new Uint8Array(initialSize)
    this.view = new DataView(this.buf.buffer)
  }

  private ensure(extra: number): void {
    const needed = this.pos + extra
    if (needed <= this.buf.length)
      return
    let nextCap = this.buf.length * 2
    while (nextCap < needed)
      nextCap *= 2
    const next = new Uint8Array(nextCap)
    next.set(this.buf.subarray(0, this.pos))
    this.buf = next
    this.view = new DataView(this.buf.buffer)
  }

  u8(v: number): void {
    this.ensure(1)
    this.buf[this.pos++] = v & 0xFF
  }

  u16(v: number): void {
    this.ensure(2)
    this.view.setUint16(this.pos, v & 0xFFFF, false)
    this.pos += 2
  }

  i16(v: number): void {
    this.ensure(2)
    this.view.setInt16(this.pos, v, false)
    this.pos += 2
  }

  u32(v: number): void {
    this.ensure(4)
    this.view.setUint32(this.pos, v >>> 0, false)
    this.pos += 4
  }

  i32(v: number): void {
    this.ensure(4)
    this.view.setInt32(this.pos, v | 0, false)
    this.pos += 4
  }

  ascii(text: string): void {
    this.ensure(text.length)
    for (let i = 0; i < text.length; i++)
      this.buf[this.pos++] = text.charCodeAt(i) & 0x7F
  }

  bytes(data: Uint8Array): void {
    this.ensure(data.length)
    this.buf.set(data, this.pos)
    this.pos += data.length
  }

  toUint8Array(): Uint8Array<ArrayBuffer> {
    const out = new Uint8Array(this.pos)
    out.set(this.buf.subarray(0, this.pos))
    return out
  }
}

/** PackBits RLE encode one scanline (Adobe PSD compression = 1). */
function packBitsEncodeRow(row: Uint8Array): Uint8Array {
  const n = row.length
  const out: number[] = []
  let i = 0
  while (i < n) {
    // Detect a run of >= 3 identical bytes
    let run = 1
    while (i + run < n && run < 128 && row[i + run] === row[i])
      run++
    if (run >= 3 || (run === 2 && i + run === n)) {
      out.push((257 - run) & 0xFF, row[i]!)
      i += run
      continue
    }
    // Literal sequence until a run of >= 3 or 128 bytes
    const start = i
    let lit = 0
    while (i < n && lit < 128) {
      if (i + 2 < n && row[i] === row[i + 1] && row[i] === row[i + 2])
        break
      i++
      lit++
    }
    out.push(lit - 1)
    for (let j = 0; j < lit; j++)
      out.push(row[start + j]!)
  }
  return Uint8Array.from(out)
}

function encodePlaneRle(plane: Uint8Array, width: number, height: number): { lengths: Uint16Array, data: Uint8Array } {
  const lengths = new Uint16Array(height)
  const chunks: Uint8Array[] = []
  let total = 0
  for (let y = 0; y < height; y++) {
    const encoded = packBitsEncodeRow(plane.subarray(y * width, (y + 1) * width))
    lengths[y] = encoded.length
    chunks.push(encoded)
    total += encoded.length
  }
  const data = new Uint8Array(total)
  let pos = 0
  for (const c of chunks) {
    data.set(c, pos)
    pos += c.length
  }
  return { lengths, data }
}

function extractColorPlanes(rgba: Uint8ClampedArray | Uint8Array, width: number, height: number, colorMode: 'rgb' | 'cmyk', matteWhite: boolean): Uint8Array[] {
  const total = width * height
  if (colorMode === 'cmyk') {
    const cmyk = rgbaToCmykBytes(rgba, width, height, matteWhite)
    const c = new Uint8Array(total)
    const m = new Uint8Array(total)
    const y = new Uint8Array(total)
    const k = new Uint8Array(total)
    for (let i = 0; i < total; i++) {
      const o = i * 4
      // Photoshop stores CMYK channels inverted (255 = no ink, 0 = 100% ink).
      c[i] = 255 - cmyk[o]!
      m[i] = 255 - cmyk[o + 1]!
      y[i] = 255 - cmyk[o + 2]!
      k[i] = 255 - cmyk[o + 3]!
    }
    return [c, m, y, k]
  }
  const r = new Uint8Array(total)
  const g = new Uint8Array(total)
  const b = new Uint8Array(total)
  for (let i = 0; i < total; i++) {
    const o = i * 4
    const a = rgba[o + 3]!
    if (matteWhite && a < 255) {
      const af = a / 255
      const inv = 1 - af
      r[i] = Math.round(rgba[o]! * af + 255 * inv)
      g[i] = Math.round(rgba[o + 1]! * af + 255 * inv)
      b[i] = Math.round(rgba[o + 2]! * af + 255 * inv)
    }
    else {
      r[i] = rgba[o]!
      g[i] = rgba[o + 1]!
      b[i] = rgba[o + 2]!
    }
  }
  return [r, g, b]
}

function extractAlphaPlane(rgba: Uint8ClampedArray | Uint8Array, width: number, height: number): Uint8Array {
  const total = width * height
  const a = new Uint8Array(total)
  for (let i = 0; i < total; i++)
    a[i] = rgba[i * 4 + 3]!
  return a
}

function buildResolutionInfoBlock(dpi: number): Uint8Array {
  const w = new ByteWriter(32)
  const fixed = Math.round(dpi * 65536)
  w.ascii('8BIM')
  w.u16(0x03ED) // ResolutionInfo
  w.u16(0) // empty pascal name padded to even (2 bytes)
  w.u32(16) // data length
  w.u32(fixed) // hRes (16.16)
  w.u16(1) // hResUnit: pixels per inch
  w.u16(1) // widthUnit: inches
  w.u32(fixed) // vRes (16.16)
  w.u16(1) // vResUnit: pixels per inch
  w.u16(1) // heightUnit: inches
  return w.toUint8Array()
}

function buildLayerUnicodeNameBlock(name: string): Uint8Array {
  const w = new ByteWriter(16 + name.length * 2)
  w.ascii('8BIM')
  w.ascii('luni')
  const payloadLen = 4 + name.length * 2
  const paddedPayloadLen = payloadLen + (payloadLen % 4 === 0 ? 0 : 4 - (payloadLen % 4))
  w.u32(paddedPayloadLen)
  w.u32(name.length)
  for (let i = 0; i < name.length; i++)
    w.u16(name.charCodeAt(i))
  for (let i = payloadLen; i < paddedPayloadLen; i++)
    w.u8(0)
  return w.toUint8Array()
}

function encodeLayerExtra(name: string): Uint8Array {
  const w = new ByteWriter(64 + name.length * 2)
  w.u32(0) // layer mask data length
  w.u32(0) // blending ranges length

  // ASCII Pascal name padded to multiple of 4 bytes (Photoshop requires this)
  const ascii = Array.from(name).map(ch => ch.charCodeAt(0) < 128 ? ch.charCodeAt(0) : 63).slice(0, 255)
  w.u8(ascii.length)
  for (const code of ascii)
    w.u8(code)
  const pad = (4 - ((ascii.length + 1) % 4)) % 4
  for (let i = 0; i < pad; i++)
    w.u8(0)

  // Additional layer info: UTF-16BE Unicode layer name
  w.bytes(buildLayerUnicodeNameBlock(name))
  return w.toUint8Array()
}

/**
 * Encode a layered Adobe Photoshop PSD v1 (`8BPS`) file with embedded DPI (`0x03ED`),
 * UTF-16BE Chinese layer names (`luni`), RGB or CMYK channels, and PackBits RLE compression.
 */
export function encodeLayeredPsd(options: PsdEncodeOptions): Uint8Array<ArrayBuffer> {
  const { width, height, dpi, colorMode, layers, compositeRgba } = options
  if (width <= 0 || height <= 0)
    throw new RangeError('Invalid PSD dimensions')
  if (!layers.length)
    throw new RangeError('PSD requires at least one layer')

  const isCmyk = colorMode === 'cmyk'
  const compositeChannels = isCmyk ? 4 : 3
  const channelIds = isCmyk ? [-1, 0, 1, 2, 3] : [-1, 0, 1, 2]

  const out = new ByteWriter(Math.min(8 * 1024 * 1024, width * height * 2))

  // 1. File header (26 bytes)
  out.ascii('8BPS')
  out.u16(1) // version
  out.bytes(new Uint8Array(6)) // reserved
  out.u16(compositeChannels)
  out.u32(height)
  out.u32(width)
  out.u16(8) // bit depth
  out.u16(isCmyk ? 4 : 3) // color mode: CMYK=4, RGB=3

  // 2. Color mode data section (empty)
  out.u32(0)

  // 3. Image resources section
  const resBlock = buildResolutionInfoBlock(dpi)
  out.u32(resBlock.length)
  out.bytes(resBlock)

  // 4. Layer and mask information section
  const layerInfo = new ByteWriter(65536)
  layerInfo.i16(layers.length)

  const encodedLayers = layers.map((layer) => {
    const colorPlanes = extractColorPlanes(layer.rgba, width, height, colorMode, false)
    const alphaPlane = extractAlphaPlane(layer.rgba, width, height)
    const allPlanes = [alphaPlane, ...colorPlanes]
    const channels = allPlanes.map((plane, idx) => {
      const rle = encodePlaneRle(plane, width, height)
      // 2 bytes compression + 2 * height scanline byte counts + RLE payload
      const byteLen = 2 + height * 2 + rle.data.length
      return { id: channelIds[idx]!, rle, byteLen }
    })
    return {
      extra: encodeLayerExtra(layer.name),
      visible: layer.visible ?? true,
      channels,
    }
  })

  for (const el of encodedLayers) {
    layerInfo.i32(0) // top
    layerInfo.i32(0) // left
    layerInfo.i32(height) // bottom
    layerInfo.i32(width) // right
    layerInfo.u16(el.channels.length)
    for (const ch of el.channels) {
      layerInfo.i16(ch.id)
      layerInfo.u32(ch.byteLen)
    }
    layerInfo.ascii('8BIM')
    layerInfo.ascii('norm')
    layerInfo.u8(255) // opacity
    layerInfo.u8(0) // clipping: base
    layerInfo.u8(el.visible ? 0 : 0x02) // flags: bit 1 = invisible
    layerInfo.u8(0) // filler
    layerInfo.u32(el.extra.length)
    layerInfo.bytes(el.extra)
  }

  for (const el of encodedLayers) {
    for (const ch of el.channels) {
      layerInfo.u16(1) // PackBits RLE
      for (let y = 0; y < height; y++)
        layerInfo.u16(ch.rle.lengths[y]!)
      layerInfo.bytes(ch.rle.data)
    }
  }

  // Pad layer info section to even byte length
  if (layerInfo.toUint8Array().length % 2 !== 0)
    layerInfo.u8(0)
  const layerInfoBytes = layerInfo.toUint8Array()

  const layerMaskLen = 4 + layerInfoBytes.length + 4 // layerInfo length + bytes + global mask info (0)
  out.u32(layerMaskLen)
  out.u32(layerInfoBytes.length)
  out.bytes(layerInfoBytes)
  out.u32(0) // global layer mask info

  // 5. Merged composite image data (PackBits RLE, planar, matted over white)
  const compPlanes = extractColorPlanes(compositeRgba, width, height, colorMode, true)
  const compEncoded = compPlanes.map(plane => encodePlaneRle(plane, width, height))
  out.u16(1) // PackBits RLE
  for (const plane of compEncoded) {
    for (let y = 0; y < height; y++)
      out.u16(plane.lengths[y]!)
  }
  for (const plane of compEncoded)
    out.bytes(plane.data)

  return out.toUint8Array()
}
