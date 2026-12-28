import type { Download, Page } from '@playwright/test'
import { Buffer } from 'node:buffer'
import { readFile } from 'node:fs/promises'
import { expect } from '@playwright/test'

/** An asymmetric, opaque source makes cropping, flipping and blank exports visible. */
export async function testArtwork(page: Page, width: number, height: number): Promise<Buffer> {
  const data = await page.evaluate(({ width, height }) => {
    const canvas = document.createElement('canvas')
    canvas.width = width
    canvas.height = height
    const ctx = canvas.getContext('2d')!
    ctx.fillStyle = '#246089'
    ctx.fillRect(0, 0, width, height)
    ctx.fillStyle = '#ffcc44'
    ctx.fillRect(0, 0, 48, 32)
    return canvas.toDataURL().split(',')[1]!
  }, { width, height })
  return Buffer.from(data, 'base64')
}

/** Download through the studio's regular image export dialog. */
export async function exportPng(page: Page): Promise<Download> {
  await page.getByTitle('导出图片…', { exact: true }).click()
  const dialog = page.getByRole('dialog', { name: '导出图片', exact: true })
  const download = page.waitForEvent('download')
  await dialog.getByRole('button', { name: '下载', exact: true }).click()
  await expect(dialog).toBeHidden()
  return download
}

interface PixelDiff {
  width: number
  height: number
  changed: number
  outsideCenter: number
}

/** Compare decoded RGBA, ignoring PNG compression and metadata. */
export async function comparePng(page: Page, original: Buffer, download: Download): Promise<PixelDiff> {
  const bytes = await readFile((await download.path())!)
  expect(bytes.subarray(0, 8).toString('hex')).toBe('89504e470d0a1a0a')
  return page.evaluate(async ([before, after]) => {
    async function decode(base64: string) {
      const blob = await (await fetch(`data:image/png;base64,${base64}`)).blob()
      const bitmap = await createImageBitmap(blob)
      const { width, height } = bitmap
      const ctx = new OffscreenCanvas(width, height).getContext('2d')!
      ctx.drawImage(bitmap, 0, 0)
      bitmap.close()
      const { data } = ctx.getImageData(0, 0, width, height)
      return { width, height, pixels: new Uint32Array(data.buffer) }
    }
    const source = await decode(before)
    const { width, height, pixels } = await decode(after)
    if (source.width !== width || source.height !== height)
      throw new Error(`PNG resized from ${source.width}×${source.height} to ${width}×${height}`)
    let changed = 0
    let outsideCenter = 0
    for (let i = 0; i < pixels.length; i++) {
      if (source.pixels[i] === pixels[i])
        continue
      changed++
      const x = i % width
      const y = Math.floor(i / width)
      if (Math.abs(x - width / 2) > width / 4 || Math.abs(y - height / 2) > height / 4)
        outsideCenter++
    }
    return { width, height, changed, outsideCenter }
  }, [original.toString('base64'), bytes.toString('base64')] as const)
}
