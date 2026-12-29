/** One file stored inside a ZIP archive created by {@link createZipStore}. */
export interface ZipEntry {
  name: string
  data: Uint8Array
}

function encodeUtf8(text: string): Uint8Array {
  const out: number[] = []
  for (let i = 0; i < text.length; i++) {
    let code = text.charCodeAt(i)
    if (code >= 0xD800 && code <= 0xDBFF && i + 1 < text.length) {
      const next = text.charCodeAt(i + 1)
      if (next >= 0xDC00 && next <= 0xDFFF) {
        code = 0x10000 + ((code - 0xD800) << 10) + (next - 0xDC00)
        i++
      }
    }
    if (code < 0x80) {
      out.push(code)
    }
    else if (code < 0x800) {
      out.push(0xC0 | (code >> 6), 0x80 | (code & 0x3F))
    }
    else if (code < 0x10000) {
      out.push(0xE0 | (code >> 12), 0x80 | ((code >> 6) & 0x3F), 0x80 | (code & 0x3F))
    }
    else {
      out.push(
        0xF0 | (code >> 18),
        0x80 | ((code >> 12) & 0x3F),
        0x80 | ((code >> 6) & 0x3F),
        0x80 | (code & 0x3F),
      )
    }
  }
  return Uint8Array.from(out)
}

function crc32(bytes: Uint8Array): number {
  let crc = 0xFFFFFFFF
  for (let i = 0; i < bytes.length; i++) {
    crc ^= bytes[i]!
    for (let bit = 0; bit < 8; bit++)
      crc = (crc >>> 1) ^ (crc & 1 ? 0xEDB88320 : 0)
  }
  return (crc ^ 0xFFFFFFFF) >>> 0
}

/**
 * Create a dependency-free ZIP STORE archive with UTF-8 filenames (`flag 0x0800`)
 * so Chinese entry names extract cleanly across macOS, Windows, and Linux.
 */
export function createZipStore(entries: readonly ZipEntry[]): Uint8Array<ArrayBuffer> {
  const prepared = entries.map((entry) => {
    const nameBytes = encodeUtf8(entry.name)
    return {
      nameBytes,
      data: entry.data,
      crc: crc32(entry.data),
      offset: 0,
    }
  })

  let totalSize = 22 // End of central directory
  for (const item of prepared) {
    totalSize += 30 + item.nameBytes.length + item.data.length // Local header + payload
    totalSize += 46 + item.nameBytes.length // Central directory header
  }

  const out = new Uint8Array(totalSize)
  const view = new DataView(out.buffer)
  let pos = 0

  for (const item of prepared) {
    item.offset = pos
    view.setUint32(pos, 0x04034B50, true) // local file header signature
    view.setUint16(pos + 4, 20, true) // version needed to extract
    view.setUint16(pos + 6, 0x0800, true) // UTF-8 filename flag
    view.setUint16(pos + 8, 0, true) // compression method: STORE
    view.setUint16(pos + 10, 0, true) // mod time
    view.setUint16(pos + 12, 0x5421, true) // mod date (2022-01-01)
    view.setUint32(pos + 14, item.crc, true)
    view.setUint32(pos + 18, item.data.length, true)
    view.setUint32(pos + 22, item.data.length, true)
    view.setUint16(pos + 26, item.nameBytes.length, true)
    view.setUint16(pos + 28, 0, true) // extra field length
    pos += 30
    out.set(item.nameBytes, pos)
    pos += item.nameBytes.length
    out.set(item.data, pos)
    pos += item.data.length
  }

  const cdStart = pos
  for (const item of prepared) {
    view.setUint32(pos, 0x02014B50, true) // central directory header signature
    view.setUint16(pos + 4, 20, true) // version made by
    view.setUint16(pos + 6, 20, true) // version needed to extract
    view.setUint16(pos + 8, 0x0800, true) // UTF-8 filename flag
    view.setUint16(pos + 10, 0, true) // compression method: STORE
    view.setUint16(pos + 12, 0, true)
    view.setUint16(pos + 14, 0x5421, true)
    view.setUint32(pos + 16, item.crc, true)
    view.setUint32(pos + 20, item.data.length, true)
    view.setUint32(pos + 24, item.data.length, true)
    view.setUint16(pos + 28, item.nameBytes.length, true)
    view.setUint16(pos + 30, 0, true) // extra length
    view.setUint16(pos + 32, 0, true) // comment length
    view.setUint16(pos + 34, 0, true) // disk number start
    view.setUint16(pos + 36, 0, true) // internal attrs
    view.setUint32(pos + 38, 0, true) // external attrs
    view.setUint32(pos + 42, item.offset, true) // relative offset of local header
    pos += 46
    out.set(item.nameBytes, pos)
    pos += item.nameBytes.length
  }

  const cdSize = pos - cdStart
  view.setUint32(pos, 0x06054B50, true) // EOCD signature
  view.setUint16(pos + 4, 0, true)
  view.setUint16(pos + 6, 0, true)
  view.setUint16(pos + 8, prepared.length, true)
  view.setUint16(pos + 10, prepared.length, true)
  view.setUint32(pos + 12, cdSize, true)
  view.setUint32(pos + 16, cdStart, true)
  view.setUint16(pos + 20, 0, true)

  return out
}
