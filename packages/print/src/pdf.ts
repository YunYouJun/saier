import type { PrintTemplateSpec } from './printTemplate'
import { rgbaToCmykBytes } from './cmyk'
import { buildPrintTemplateGeometry, printTemplateTotalHeightMm, printTemplateTotalWidthMm, specAllowsAlphaDieCut } from './printTemplate'

const PT_PER_MM = 72 / 25.4

export interface PrintPdfOptions {
  spec: PrintTemplateSpec
  width: number
  height: number
  rgba: Uint8ClampedArray | Uint8Array
  colorMode: 'rgb' | 'cmyk'
  contourPointsNorm?: ReadonlyArray<readonly [number, number]> | null
  includeCutPage?: boolean
  compress?: (raw: Uint8Array) => Promise<Uint8Array> | Uint8Array
}

function fmtNum(v: number): string {
  return Number(v.toFixed(4)).toString()
}

function encodeAscii(text: string): Uint8Array {
  const out = new Uint8Array(text.length)
  for (let i = 0; i < text.length; i++)
    out[i] = text.charCodeAt(i) & 0xFF
  return out
}

interface GlobalDeflateHost {
  CompressionStream?: new (format: 'deflate') => {
    writable: { getWriter: () => { write: (chunk: Uint8Array) => Promise<void>, close: () => Promise<void> } }
    readable: unknown
  }
  Response?: new (body: unknown) => { arrayBuffer: () => Promise<ArrayBuffer> }
}

async function tryDeflate(raw: Uint8Array): Promise<Uint8Array | null> {
  const host = globalThis as unknown as GlobalDeflateHost
  if (!host.CompressionStream || !host.Response)
    return null
  try {
    const stream = new host.CompressionStream('deflate')
    const writer = stream.writable.getWriter()
    const copy = new Uint8Array(raw.byteLength)
    copy.set(raw)
    const writePromise = writer.write(copy).then(() => writer.close())
    const response = new host.Response(stream.readable)
    const buf = await response.arrayBuffer()
    await writePromise
    return new Uint8Array(buf)
  }
  catch {
    return null
  }
}

function buildRgbBytes(rgba: Uint8ClampedArray | Uint8Array, width: number, height: number): Uint8Array {
  const total = width * height
  const rgb = new Uint8Array(total * 3)
  for (let i = 0; i < total; i++) {
    const s = i * 4
    const d = i * 3
    const a = rgba[s + 3]!
    if (a >= 255) {
      rgb[d] = rgba[s]!
      rgb[d + 1] = rgba[s + 1]!
      rgb[d + 2] = rgba[s + 2]!
    }
    else {
      const af = a / 255
      const inv = 1 - af
      rgb[d] = Math.round(rgba[s]! * af + 255 * inv)
      rgb[d + 1] = Math.round(rgba[s + 1]! * af + 255 * inv)
      rgb[d + 2] = Math.round(rgba[s + 2]! * af + 255 * inv)
    }
  }
  return rgb
}

function appendLoopPath(lines: string[], points: ReadonlyArray<readonly [number, number]>, totalHpt: number, closed = true): void {
  if (!points.length)
    return
  const [x0, y0] = points[0]!
  lines.push(`${fmtNum(x0)} ${fmtNum(totalHpt - y0)} m`)
  for (let i = 1; i < points.length; i++) {
    const [x, y] = points[i]!
    lines.push(`${fmtNum(x)} ${fmtNum(totalHpt - y)} l`)
  }
  if (closed)
    lines.push('h')
  lines.push('S')
}

function buildCutPageContent(
  spec: PrintTemplateSpec,
  totalWpt: number,
  totalHpt: number,
  contourPointsNorm?: ReadonlyArray<readonly [number, number]> | null,
): string {
  const lines: string[] = ['q', '0.5 w']
  const geom = buildPrintTemplateGeometry(spec, [totalWpt, totalHpt])

  if (contourPointsNorm && contourPointsNorm.length >= 3) {
    lines.push('0 1 0 0 K') // 100% magenta spot-style cut contour
    appendLoopPath(
      lines,
      contourPointsNorm.map(([u, v]) => [u * totalWpt, v * totalHpt] as const),
      totalHpt,
      true,
    )
  }
  else {
    lines.push('0 1 0 0 K') // magenta cut line
    appendLoopPath(lines, geom.trim_mask_loop_doc, totalHpt, true)
  }

  for (const guide of geom.guides) {
    if (guide.role === 'punch' || guide.role === 'slot') {
      lines.push('0.45 0.9 0 0 K')
      appendLoopPath(lines, guide.points_doc, totalHpt, guide.closed)
    }
    else if (guide.role === 'fold') {
      lines.push('[3 2] 0 d', '0 0.45 0.95 0 K')
      appendLoopPath(lines, guide.points_doc, totalHpt, guide.closed)
      lines.push('[] 0 d')
    }
  }
  lines.push('Q')
  return lines.join('\n')
}

class PdfBuilder {
  private readonly chunks: Uint8Array[] = []
  private readonly offsets: number[] = [0]
  private length = 0

  pushText(text: string): void {
    const bytes = encodeAscii(text)
    this.chunks.push(bytes)
    this.length += bytes.length
  }

  pushBytes(bytes: Uint8Array): void {
    this.chunks.push(bytes)
    this.length += bytes.length
  }

  beginObj(id: number): void {
    this.offsets[id] = this.length
    this.pushText(`${id} 0 obj\n`)
  }

  endObj(): void {
    this.pushText('\nendobj\n')
  }

  finish(rootId: number, objCount: number): Uint8Array<ArrayBuffer> {
    const xrefOffset = this.length
    const lines = [`xref\n0 ${objCount + 1}\n0000000000 65535 f \n`]
    for (let i = 1; i <= objCount; i++) {
      const off = String(this.offsets[i] ?? 0).padStart(10, '0')
      lines.push(`${off} 00000 n \n`)
    }
    lines.push(`trailer\n<< /Size ${objCount + 1} /Root ${rootId} 0 R >>\nstartxref\n${xrefOffset}\n%%EOF\n`)
    this.pushText(lines.join(''))

    const out = new Uint8Array(this.length)
    let pos = 0
    for (const chunk of this.chunks) {
      out.set(chunk, pos)
      pos += chunk.length
    }
    return out
  }
}

/**
 * Encode a print-ready PDF 1.4 with physical `MediaBox`, `BleedBox`, and `TrimBox` in points.
 * Supports RGB (`/DeviceRGB`) and CMYK (`/DeviceCMYK`), plus an optional vector cut-line page 2.
 */
export async function encodePrintPdf(options: PrintPdfOptions): Promise<Uint8Array<ArrayBuffer>> {
  const { spec, width, height, rgba, colorMode, contourPointsNorm } = options
  if (width <= 0 || height <= 0 || rgba.length < width * height * 4)
    throw new RangeError('Invalid PDF image dimensions or RGBA buffer')

  const totalWpt = printTemplateTotalWidthMm(spec) * PT_PER_MM
  const totalHpt = printTemplateTotalHeightMm(spec) * PT_PER_MM
  const bleedPt = Math.max(0, spec.bleed_mm) * PT_PER_MM
  const includeCutPage = options.includeCutPage ?? (specAllowsAlphaDieCut(spec) || Boolean(contourPointsNorm?.length))

  const rawPixels = colorMode === 'cmyk'
    ? rgbaToCmykBytes(rgba, width, height, true)
    : buildRgbBytes(rgba, width, height)

  const compressed = options.compress
    ? await options.compress(rawPixels)
    : await tryDeflate(rawPixels)
  const imageData = compressed ?? rawPixels
  const filterEntry = compressed ? ' /Filter /FlateDecode' : ''
  const colorSpace = colorMode === 'cmyk' ? '/DeviceCMYK' : '/DeviceRGB'

  const mediaBox = `[0 0 ${fmtNum(totalWpt)} ${fmtNum(totalHpt)}]`
  const trimBox = `[${fmtNum(bleedPt)} ${fmtNum(bleedPt)} ${fmtNum(Math.max(bleedPt, totalWpt - bleedPt))} ${fmtNum(Math.max(bleedPt, totalHpt - bleedPt))}]`

  const page1Content = encodeAscii(`q\n${fmtNum(totalWpt)} 0 0 ${fmtNum(totalHpt)} 0 0 cm\n/Im1 Do\nQ\n`)

  const pdf = new PdfBuilder()
  pdf.pushText('%PDF-1.4\n%\xE2\xE3\xCF\xD3\n')

  // Object IDs:
  // 1: Catalog, 2: Pages, 3: Image XObject, 4: Page 1 content, 5: Page 1
  // Optional: 6: Page 2 content, 7: Page 2
  const kids = includeCutPage ? '[5 0 R 7 0 R]' : '[5 0 R]'
  const pageCount = includeCutPage ? 2 : 1

  pdf.beginObj(1)
  pdf.pushText('<< /Type /Catalog /Pages 2 0 R >>')
  pdf.endObj()

  pdf.beginObj(2)
  pdf.pushText(`<< /Type /Pages /Kids ${kids} /Count ${pageCount} >>`)
  pdf.endObj()

  pdf.beginObj(3)
  pdf.pushText(`<< /Type /XObject /Subtype /Image /Width ${width} /Height ${height} /ColorSpace ${colorSpace} /BitsPerComponent 8${filterEntry} /Length ${imageData.length} >>\nstream\n`)
  pdf.pushBytes(imageData)
  pdf.pushText('\nendstream')
  pdf.endObj()

  pdf.beginObj(4)
  pdf.pushText(`<< /Length ${page1Content.length} >>\nstream\n`)
  pdf.pushBytes(page1Content)
  pdf.pushText('\nendstream')
  pdf.endObj()

  pdf.beginObj(5)
  pdf.pushText(
    `<< /Type /Page /Parent 2 0 R /MediaBox ${mediaBox} /BleedBox ${mediaBox} /TrimBox ${trimBox} `
    + `/Resources << /XObject << /Im1 3 0 R >> >> /Contents 4 0 R >>`,
  )
  pdf.endObj()

  let objCount = 5
  if (includeCutPage) {
    const cutStream = encodeAscii(buildCutPageContent(spec, totalWpt, totalHpt, contourPointsNorm))
    pdf.beginObj(6)
    pdf.pushText(`<< /Length ${cutStream.length} >>\nstream\n`)
    pdf.pushBytes(cutStream)
    pdf.pushText('\nendstream')
    pdf.endObj()

    pdf.beginObj(7)
    pdf.pushText(
      `<< /Type /Page /Parent 2 0 R /MediaBox ${mediaBox} /BleedBox ${mediaBox} /TrimBox ${trimBox} `
      + `/Resources << >> /Contents 6 0 R >>`,
    )
    pdf.endObj()
    objCount = 7
  }

  return pdf.finish(1, objCount)
}
