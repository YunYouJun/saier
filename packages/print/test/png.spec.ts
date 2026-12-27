import { Buffer } from 'node:buffer'
import { crc32 } from 'node:zlib'
import { describe, expect, it } from 'vitest'
import { setPrintPngDpi } from '../src'

describe('physical resolution metadata', () => {
  const data = Buffer.from('iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAQAAAC1HAwCAAAAC0lEQVR42mNk+A8AAQUBAScY42YAAAAASUVORK5CYII=', 'base64')

  it('adds and replaces pHYs before IDAT without re-encoding or modifying the input', () => {
    const initial = Buffer.from(data)
    const first = setPrintPngDpi(data, 350)
    const second = Buffer.from(setPrintPngDpi(first, 600))
    expect(data).toEqual(initial)
    expect(second.length).toBe(data.length + 21)
    expect(second.indexOf('pHYs')).toBe(37)
    expect(second.lastIndexOf('pHYs')).toBe(37)
    expect(second.readUInt32BE(41)).toBe(23622)
    expect(second.readUInt32BE(45)).toBe(23622)
    expect(second[49]).toBe(1)
    expect(second.readUInt32BE(50)).toBe(crc32(second.subarray(37, 50)))
    expect(second.subarray(54)).toEqual(data.subarray(33))
  })

  it('rejects unencoded or incomplete data and invalid resolutions', () => {
    expect(() => setPrintPngDpi(new Uint8Array(8), 300)).toThrow()
    expect(() => setPrintPngDpi(data.subarray(0, 41), 300)).toThrow()
    expect(() => setPrintPngDpi(data, Number.NaN)).toThrow(RangeError)
  })
})
