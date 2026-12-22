import { describe, expect, it } from 'vitest'
import {
  embedInvisibleWatermarkRgba,
  extractInvisibleWatermarkRgba,
  SWM1_MAX_KEY_BYTES,
  SWM1_MAX_PAYLOAD_BYTES,
  swm1BuildFrame,
  swm1BuildMaskedBits,
  swm1Crc32,
  swm1MaskWords,
} from '../site/app/features/watermark/invisible'

function makeGradientRgba(w: number, h: number): Uint8ClampedArray {
  const rgba = new Uint8ClampedArray(w * h * 4)
  for (let y = 0; y < h; y++) {
    for (let x = 0; x < w; x++) {
      const i = (y * w + x) * 4
      rgba[i] = Math.floor((x * 255) / w)
      rgba[i + 1] = Math.floor((y * 255) / h)
      rgba[i + 2] = Math.floor(((x + y) * 127) / (w + h))
      rgba[i + 3] = 255
    }
  }
  return rgba
}

describe('swm1 cross-platform blind invisible watermark', () => {
  it('matches the Rust golden vector and full-buffer pixel parity fixture bit-for-bit', () => {
    const frame = swm1BuildFrame('© Saier 云绘')
    const crc = swm1Crc32(frame, 60)
    const words = swm1MaskWords('saier-test')
    const bits = swm1BuildMaskedBits('© Saier 云绘', 'saier-test')
    const first8 = Array.from<number>({ length: 8 }).fill(0)
    for (let i = 0; i < 64; i++) {
      if (bits[i])
        first8[i >>> 3] = first8[i >>> 3]! | (1 << (7 - (i & 7)))
    }

    // Identical constants asserted in crates/saier-studio/src/watermark.rs
    expect(crc).toBe(0x084302E4)
    expect(words[0]).toBe(0xE052B79B)
    expect(words[1]).toBe(0x2A88AA8F)
    expect(first8).toEqual([138, 186, 7, 54, 254, 151, 184, 116])

    // Near-rounding-boundary fixture (Codex #8) proving bit-exact pixel parity with Rust f64.
    const boundary = new Uint8ClampedArray(128 * 128 * 4).fill(128)
    for (let i = 3; i < boundary.length; i += 4)
      boundary[i] = 255
    boundary[4] = 169
    boundary[5] = 207
    boundary[6] = 128
    embedInvisibleWatermarkRgba(boundary, 128, 128, '@saier', '', 0.7)
    const det = extractInvisibleWatermarkRgba(boundary, 128, 128, '')
    expect(det?.payload).toBe('@saier')
    const p42Idx = (2 * 128 + 4) * 4
    expect([boundary[p42Idx], boundary[p42Idx + 1], boundary[p42Idx + 2]]).toEqual([125, 125, 125])
    expect(swm1Crc32(boundary)).toBe(0x2E36DFC6)
    expect(Math.abs((det?.confidence ?? 0) - 1)).toBeLessThan(1e-12)
  })

  it('roundtrips on gradient, pure white, pure black, CJK payloads, and leading UTF-8 BOM', () => {
    const grad = makeGradientRgba(256, 256)
    const stats = embedInvisibleWatermarkRgba(grad, 256, 256, '© Saier 云绘', '', 0.5)
    expect(stats.redundantCopies).toBe(4)
    const det = extractInvisibleWatermarkRgba(grad, 256, 256, '')
    expect(det?.payload).toBe('© Saier 云绘')
    expect(det?.phaseOffset).toEqual([0, 0])
    expect(det?.confidence).toBeGreaterThan(0.3)

    const white = new Uint8ClampedArray(128 * 128 * 4).fill(255)
    embedInvisibleWatermarkRgba(white, 128, 128, 'white-ok', '', 0.5)
    expect(extractInvisibleWatermarkRgba(white, 128, 128, '')?.payload).toBe('white-ok')

    const black = new Uint8ClampedArray(128 * 128 * 4)
    for (let i = 3; i < black.length; i += 4)
      black[i] = 255
    embedInvisibleWatermarkRgba(black, 128, 128, 'black-ok', '', 0.5)
    expect(extractInvisibleWatermarkRgba(black, 128, 128, '')?.payload).toBe('black-ok')

    // Leading UTF-8 BOM must be preserved verbatim (matching Rust).
    const bomPayload = '\uFEFF云'
    const bomImg = makeGradientRgba(128, 128)
    embedInvisibleWatermarkRgba(bomImg, 128, 128, bomPayload, '', 0.5)
    expect(extractInvisibleWatermarkRgba(bomImg, 128, 128, '')?.payload).toBe(bomPayload)
  })

  it('never reports false success or mutates input on failure', () => {
    // Codex repro #1: opaque white 128x128 with black square covering 31..=91.
    const base = new Uint8ClampedArray(128 * 128 * 4).fill(255)
    for (let y = 31; y <= 91; y++) {
      for (let x = 31; x <= 91; x++) {
        const i = (y * 128 + x) * 4
        base[i] = 0
        base[i + 1] = 0
        base[i + 2] = 0
        base[i + 3] = 255
      }
    }
    for (const strength of [0.15, 0.5, 1]) {
      const buf = base.slice()
      let succeeded = false
      try {
        embedInvisibleWatermarkRgba(buf, 128, 128, '@saier', '', strength)
        succeeded = true
      }
      catch {
        expect(buf).toEqual(base)
      }
      if (succeeded)
        expect(extractInvisibleWatermarkRgba(buf, 128, 128, '')?.payload).toBe('@saier')
    }

    // Codex repro #14: single alpha=239 pixel breaks coverage and must leave buffer untouched.
    const partial = new Uint8ClampedArray(128 * 128 * 4).fill(255)
    partial[3] = 239
    const snapshot = partial.slice()
    expect(() => embedInvisibleWatermarkRgba(partial, 128, 128, '@saier', '', 0.5)).toThrow()
    expect(partial).toEqual(snapshot)
  })

  it('rejects unwatermarked images, wrong keys, oversize payloads, and oversize keys', () => {
    const plain = makeGradientRgba(256, 256)
    expect(extractInvisibleWatermarkRgba(plain, 256, 256, '')).toBeNull()

    const marked = plain.slice()
    embedInvisibleWatermarkRgba(marked, 256, 256, '@artist', 'secret-42', 0.5)
    expect(extractInvisibleWatermarkRgba(marked, 256, 256, '')).toBeNull()
    expect(extractInvisibleWatermarkRgba(marked, 256, 256, 'wrong-key')).toBeNull()
    expect(extractInvisibleWatermarkRgba(marked, 256, 256, 'secret-42')?.payload).toBe('@artist')

    const small = makeGradientRgba(128, 128)
    const tooLongKey = 'k'.repeat(SWM1_MAX_KEY_BYTES + 1)
    expect(() => embedInvisibleWatermarkRgba(small, 128, 128, '', '', 0.5)).toThrow()
    expect(() => embedInvisibleWatermarkRgba(small, 128, 128, 'a'.repeat(SWM1_MAX_PAYLOAD_BYTES + 1), '', 0.5)).toThrow()
    expect(() => embedInvisibleWatermarkRgba(small, 128, 128, 'ok', tooLongKey, 0.5)).toThrow()
    expect(extractInvisibleWatermarkRgba(small, 128, 128, tooLongKey)).toBeNull()
  })

  it('survives 8px-aligned crops and ±2 quantization noise', () => {
    const w = 256
    const h = 256
    const img = makeGradientRgba(w, h)
    embedInvisibleWatermarkRgba(img, w, h, 'crop-safe', 'k', 0.6)

    const cw = 192
    const ch = 192
    const cropped = new Uint8ClampedArray(cw * ch * 4)
    for (let y = 0; y < ch; y++) {
      for (let x = 0; x < cw; x++) {
        const si = ((y + 24) * w + (x + 16)) * 4
        const di = (y * cw + x) * 4
        cropped.set(img.subarray(si, si + 4), di)
      }
    }
    const det = extractInvisibleWatermarkRgba(cropped, cw, ch, 'k')
    expect(det?.payload).toBe('crop-safe')
    expect(det?.phaseOffset).toEqual([14, 13])

    const noisy = img.slice()
    let state = 0x12345678
    for (let i = 0; i < noisy.length; i += 4) {
      for (let c = 0; c < 3; c++) {
        state = (Math.imul(state, 1664525) + 1013904223) >>> 0
        const delta = ((state >>> 28) % 5) - 2
        noisy[i + c] = Math.min(255, Math.max(0, noisy[i + c]! + delta))
      }
    }
    expect(extractInvisibleWatermarkRgba(noisy, w, h, 'k')?.payload).toBe('crop-safe')
  })
})
