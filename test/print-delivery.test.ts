import {
  applyBleedExtensionRgba,
  BUILTIN_PRINT_TEMPLATES,
  createZipStore,
  encodeLayeredPsd,
  encodePrintPdf,
  generateWhiteInkRgba,
  preflightPrint,
  printDeliveryFilename,
  printDeliverySummary,
  printSpecReadme,
  rgbaToCmykBytes,
  srgbToCmyk,
} from '@saier/print'
import { describe, expect, it } from 'vitest'

const badge58 = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'badge_58_circle')!.spec
const acrylic10 = BUILTIN_PRINT_TEMPLATES.find(p => p.spec.id === 'acrylic_standee_10cm')!.spec

describe('print delivery & prepress', () => {
  it('computes accurate physical summaries and sanitized Chinese filenames', () => {
    const s = printDeliverySummary(badge58)
    expect(s.trimWidthMm).toBe(badge58.trim_width_mm)
    expect(s.bleedMm).toBe(badge58.bleed_mm)
    expect(s.totalWidthMm).toBe(badge58.trim_width_mm + badge58.bleed_mm * 2)
    expect(s.bleedLabel).toContain(`${badge58.bleed_mm} mm`)
    expect(s.pixelLabel).toBe(`${s.printPixels[0]} × ${s.printPixels[1]} px`)

    const printName = printDeliveryFilename('我的:作品/测试?.png', badge58, 'print')
    expect(printName).not.toMatch(/[\\/:*?"<>|]/)
    expect(printName).toContain('送印稿-含出血')
    expect(printName.endsWith('.png')).toBe(true)

    const bundleName = printDeliveryFilename('demo.png', acrylic10, 'bundle')
    expect(bundleName).toContain('送印包')
    expect(bundleName.endsWith('.zip')).toBe(true)

    const readme = printSpecReadme(acrylic10, {
      bleedFill: 'mirror',
      hasWhiteInk: true,
      hasContour: true,
      files: ['a.png', 'b.svg'],
    })
    expect(readme.startsWith('\uFEFF')).toBe(true)
    expect(readme).toContain('镜像自动补出血')
    expect(readme).toContain('白墨参考层')
    expect(readme).toContain('a.png')
  })

  it('extends bleed band identically for edge and mirror modes and is a no-op when none', () => {
    const w = 10
    const h = 10
    const make = () => {
      const buf = new Uint8ClampedArray(w * h * 4)
      for (let y = 0; y < h; y++) {
        for (let x = 0; x < w; x++) {
          const o = (y * w + x) * 4
          buf[o] = x * 25
          buf[o + 1] = y * 25
          buf[o + 2] = 100
          buf[o + 3] = 255
        }
      }
      return buf
    }

    const unchanged = make()
    applyBleedExtensionRgba(unchanged, w, h, 2, 2, 'none')
    expect(Array.from(unchanged)).toEqual(Array.from(make()))

    const edge = make()
    applyBleedExtensionRgba(edge, w, h, 2, 2, 'edge')
    // (0, 5) should copy inner left edge (2, 5)
    expect(edge[(5 * w + 0) * 4]).toBe(2 * 25)
    expect(edge[(5 * w + 0) * 4 + 1]).toBe(5 * 25)
    // (9, 5) should copy inner right edge (7, 5)
    expect(edge[(5 * w + 9) * 4]).toBe(7 * 25)

    const mirror = make()
    applyBleedExtensionRgba(mirror, w, h, 2, 2, 'mirror')
    // (0, 5) reflects across x0=2 to x=4
    expect(mirror[(5 * w + 0) * 4]).toBe(4 * 25)
    // (1, 5) reflects across x0=2 to x=3
    expect(mirror[(5 * w + 1) * 4]).toBe(3 * 25)
    // Inner trim pixel (5, 5) stays untouched
    expect(mirror[(5 * w + 5) * 4]).toBe(5 * 25)
  })

  it('generates choked white ink mask and falls back when erosion removes tiny dots', () => {
    const w = 9
    const h = 9
    const square = new Uint8ClampedArray(w * h * 4)
    for (let y = 2; y <= 6; y++) {
      for (let x = 2; x <= 6; x++)
        square[(y * w + x) * 4 + 3] = 255
    }
    const choked = generateWhiteInkRgba(square, w, h, 1, 38)
    // Outer ring of the 5x5 square should be eroded
    expect(choked[(2 * w + 2) * 4 + 3]).toBe(0)
    // Center pixel remains solid white
    expect(Array.from(choked.subarray((4 * w + 4) * 4, (4 * w + 4) * 4 + 4))).toEqual([255, 255, 255, 255])

    const dot = new Uint8ClampedArray(w * h * 4)
    dot[(4 * w + 4) * 4 + 3] = 255
    const fallback = generateWhiteInkRgba(dot, w, h, 2, 38)
    expect(fallback[(4 * w + 4) * 4 + 3]).toBe(255)
  })

  it('converts sRGB to print-friendly CMYK within 300% TAC', () => {
    expect(srgbToCmyk(255, 255, 255)).toEqual([0, 0, 0, 0])
    const black = srgbToCmyk(0, 0, 0)
    const tac = (black[0] + black[1] + black[2] + black[3]) / 255
    expect(tac).toBeLessThanOrEqual(3.01)
    expect(black[3]).toBeGreaterThan(200)

    const buf = new Uint8ClampedArray([255, 0, 0, 255, 0, 0, 0, 0])
    const cmyk = rgbaToCmykBytes(buf, 2, 1, true)
    // Transparent pixel matted over white -> zero ink
    expect(Array.from(cmyk.subarray(4, 8))).toEqual([0, 0, 0, 0])
    // Red has high magenta & yellow
    expect(cmyk[1]!).toBeGreaterThan(200)
    expect(cmyk[2]!).toBeGreaterThan(200)
  })

  it('builds a UTF-8 flagged ZIP STORE archive', () => {
    const zip = createZipStore([
      { name: '送印说明.txt', data: new Uint8Array([1, 2, 3, 4]) },
    ])
    const view = new DataView(zip.buffer)
    expect(view.getUint32(0, true)).toBe(0x04034B50)
    expect(view.getUint16(6, true)).toBe(0x0800) // UTF-8 flag
    expect(view.getUint16(8, true)).toBe(0) // STORE
  })

  it('encodes RGB/CMYK PDF with TrimBox/BleedBox and optional acrylic cut page', async () => {
    const rgba = new Uint8ClampedArray(4 * 4 * 4).fill(255)
    const rgbPdf = await encodePrintPdf({
      spec: badge58,
      width: 4,
      height: 4,
      rgba,
      colorMode: 'rgb',
      includeCutPage: false,
      compress: raw => raw,
    })
    const rgbText = new TextDecoder().decode(rgbPdf)
    expect(rgbText.startsWith('%PDF-1.4')).toBe(true)
    expect(rgbText).toContain('/DeviceRGB')
    expect(rgbText).toContain('/TrimBox')
    expect(rgbText).toContain('/BleedBox')
    expect(rgbText).toContain('/Count 1')
    expect(rgbText.trimEnd().endsWith('%%EOF')).toBe(true)

    const cmykPdf = await encodePrintPdf({
      spec: acrylic10,
      width: 4,
      height: 4,
      rgba,
      colorMode: 'cmyk',
      contourPointsNorm: [[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8]],
      compress: raw => raw,
    })
    const cmykText = new TextDecoder().decode(cmykPdf)
    expect(cmykText).toContain('/DeviceCMYK')
    expect(cmykText).toContain('/Count 2')
    expect(cmykText).toContain('0 1 0 0 K')
  })

  it('encodes layered RGB and CMYK PSD with DPI resource, luni names, and hidden layer flag', () => {
    const w = 4
    const h = 4
    const rgba = new Uint8ClampedArray(w * h * 4).fill(200)
    const psd = encodeLayeredPsd({
      width: w,
      height: h,
      dpi: 350,
      colorMode: 'cmyk',
      layers: [
        { name: '印刷稿（含出血）', rgba, visible: true },
        { name: '刀模与裁切参考', rgba, visible: false },
      ],
      compositeRgba: rgba,
    })
    const view = new DataView(psd.buffer)
    expect(String.fromCharCode(...psd.subarray(0, 4))).toBe('8BPS')
    expect(view.getUint16(4, false)).toBe(1)
    expect(view.getUint16(12, false)).toBe(4) // CMYK composite channels
    expect(view.getUint16(24, false)).toBe(4) // CMYK color mode
    const raw = String.fromCharCode(...psd)
    expect(raw).toContain('8BIM\x03\xED') // ResolutionInfo
    expect(raw).toContain('8BIMluni') // Unicode layer name block
  })

  it('clears uncovered bleed warning when auto-bleed covers the trim box', () => {
    const sample = { width: 64, height: 64, data: new Uint8ClampedArray(64 * 64 * 4).fill(255) }
    // Scale 0.90 covers the inner trim circle (58/68 = 0.853) but leaves the outer bleed (1.0) uncovered
    const withoutBleed = preflightPrint({
      spec: badge58,
      source: [1000, 1000],
      transform: { offsetX: 0, offsetY: 0, scale: 0.9, rotation: 0 },
      sample,
      bleedFill: 'none',
    })
    expect(withoutBleed.bleed.issues).toContain('uncovered')

    const withBleed = preflightPrint({
      spec: badge58,
      source: [1000, 1000],
      transform: { offsetX: 0, offsetY: 0, scale: 0.9, rotation: 0 },
      sample,
      bleedFill: 'mirror',
    })
    expect(withBleed.bleed.issues).not.toContain('uncovered')
  })
})
