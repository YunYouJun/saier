import type { Page } from '@playwright/test'
import { readFile } from 'node:fs/promises'
import process from 'node:process'
import { expect, test } from '@playwright/test'
import { comparePng, exportPng, testArtwork } from './site-png'

test.use({
  baseURL: process.env.SAIER_SITE_E2E_URL ?? 'http://127.0.0.1:8090',
  viewport: { width: 1440, height: 960 },
})

test.beforeEach(async ({ page }) => {
  test.slow()
  await page.addInitScript(() => localStorage.setItem('saier:locale', 'zh'))
  await page.goto('/')
  await expect(page.getByLabel('Saier 主画布', { exact: true })).toBeVisible({ timeout: 30000 })
})

async function openMockup(page: Page) {
  await page.getByRole('menuitem', { name: '窗口', exact: true }).click()
  await page.getByRole('menuitem', { name: '制品参考线与校样', exact: true }).click()
  await page.getByRole('menuitem', { name: '3D 实物样机预览…', exact: true }).click()
  const dialog = page.getByRole('dialog', { name: '3D 实物样机预览', exact: true })
  // Headless software WebGL can block the first paint while compiling the shaders.
  await expect(dialog).toBeVisible({ timeout: 60_000 })
  return dialog
}

async function placeArtwork(page: Page, width: number, height: number) {
  // The artwork fills the bleed so an accidental trim mask changes real pixels.
  const buffer = await testArtwork(page, width, height)
  await page.getByRole('menuitem', { name: '文件', exact: true }).click()
  const picker = page.waitForEvent('filechooser')
  await page.getByRole('menuitem', { name: '置入图片为图层…' }).click()
  await (await picker).setFiles({ name: 'bleed.png', mimeType: 'image/png', buffer })
  await expect(page.getByRole('textbox', { name: 'bleed.png', exact: true })).toBeVisible()
  return buffer
}

for (const { category, name, width, height } of [
  { category: '吧唧徽章', name: '57×52mm 心形吧唧', width: 951, height: 882 },
  { category: '立牌挂件', name: '6cm 亚克力挂件', width: 799, height: 937 },
  { category: '纸品票根', name: '拍立得相卡', width: 799, height: 1240 },
]) {
  test(`exports the original pixels with guides and mask on or off for ${name}`, async ({ page }) => {
    await page.locator('.site-workspace-tabs').getByTitle('新建画布', { exact: true }).click()
    const dialog = page.getByRole('dialog', { name: '新建画布' })
    await dialog.getByRole('button', { name: category }).click()
    await dialog.getByRole('button', { name }).click()
    await expect(dialog.locator('.site-new-canvas__preview-meta')).toContainText(`${width} × ${height} px`)
    await dialog.getByRole('button', { name: '创建' }).click()
    const guides = page.getByRole('toolbar', { name: '制品参考线' })
    await expect(guides).toContainText(name)
    const artwork = await placeArtwork(page, width, height)
    const mask = guides.getByRole('button', { name: '遮罩', exact: true })
    if (await mask.getAttribute('aria-pressed') !== 'true')
      await mask.click()
    const overlay = page.locator('.site-print-overlay')
    await expect(overlay).toHaveAttribute('viewBox', `0 0 ${width} ${height}`)
    await expect(overlay.locator('path[stroke]').first()).toBeVisible()
    await expect(overlay.locator('path[fill-opacity]')).toBeVisible()
    expect(await comparePng(page, artwork, await exportPng(page))).toMatchObject({ width, height, changed: 0 })

    const toggle = guides.getByRole('button', { name: '参考线', exact: true })
    await toggle.click()
    await expect(overlay).toBeHidden()
    expect(await comparePng(page, artwork, await exportPng(page))).toMatchObject({ width, height, changed: 0 })
    await toggle.click()
    await expect(overlay).toBeVisible()
  })
}

test('lazy 3D preview renders a real PNG, handles Escape and can be reopened', async ({ page }) => {
  const errors: string[] = []
  page.on('pageerror', error => errors.push(error.message))
  await page.emulateMedia({ reducedMotion: 'reduce' })
  const picker = page.waitForEvent('filechooser')
  await page.getByTitle('打开图片…', { exact: true }).click()
  await (await picker).setFiles('site/public/pwa-192x192.png')
  await expect(page.locator('.site-workspace-tabs')).toContainText('pwa-192x192.png')
  const dialog = await openMockup(page)
  const canvas = dialog.locator('canvas')
  const size = () => canvas.evaluate((c: HTMLCanvasElement) => [c.width, c.height])
  await expect.poll(async () => (await size())[0]).toBeGreaterThan(300)
  await dialog.getByRole('button', { name: '正面', exact: true }).click()
  const event = page.waitForEvent('download')
  await dialog.getByRole('button', { name: '导出 PNG', exact: true }).click()
  const download = await event
  expect(download.suggestedFilename()).toBe('saier-3d-mockup-badge_58_circle-foil.png')
  const bytes = await readFile((await download.path())!)
  const pixels = await page.evaluate(async (base64) => {
    const blob = await (await fetch(`data:image/png;base64,${base64}`)).blob()
    const bitmap = await createImageBitmap(blob)
    const ctx = new OffscreenCanvas(32, 32).getContext('2d')!
    ctx.drawImage(bitmap, 0, 0, 32, 32)
    const pixels = ctx.getImageData(0, 0, 32, 32).data
    // The imported app icon has saturated red and blue strokes on a neutral badge.
    let hasRed = false
    let hasBlue = false
    for (let i = 0; i < pixels.length; i += 4) {
      const difference = pixels[i]! - pixels[i + 2]!
      hasRed ||= difference > 80
      hasBlue ||= difference < -80
    }
    const dimensions = [bitmap.width, bitmap.height]
    bitmap.close()
    return { dimensions, hasRed, hasBlue }
  }, bytes.toString('base64'))
  expect(pixels.dimensions).toEqual(await size())
  expect(pixels).toMatchObject({ hasRed: true, hasBlue: true })
  if (process.env.SAIER_QA_SCREENSHOT_DIR)
    await page.screenshot({ path: `${process.env.SAIER_QA_SCREENSHOT_DIR}/saier-3d-preview-fixed.png` })
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()

  await page.emulateMedia({ reducedMotion: 'no-preference' })
  await openMockup(page)
  await expect.poll(async () => (await size())[0]).toBeGreaterThan(300)
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  expect(errors).toEqual([])
})

test('a missing WebGL2 context shows a dismissible fallback and disables PNG export', async ({ page }) => {
  await page.evaluate(() => {
    HTMLCanvasElement.prototype.getContext = new Proxy(HTMLCanvasElement.prototype.getContext, {
      apply(target, canvas: HTMLCanvasElement, args: unknown[]) {
        if (args[0] === 'webgl2' && canvas.classList.contains('site-mockup-canvas'))
          return null
        return Reflect.apply(target, canvas, args)
      },
    })
  })
  const dialog = await openMockup(page)
  await expect(dialog.getByText('当前浏览器不支持 WebGL2', { exact: false })).toBeVisible()
  await expect(dialog.getByRole('button', { name: '导出 PNG', exact: true })).toBeDisabled()
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
})
