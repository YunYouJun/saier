import type { Page } from '@playwright/test'
import { readFile } from 'node:fs/promises'
import process from 'node:process'
import { expect, test } from '@playwright/test'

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

test('creates a badge from the shared presets and retains the studio guide controls', async ({ page }) => {
  await page.locator('.site-workspace-tabs').getByTitle('新建画布', { exact: true }).click()
  const dialog = page.getByRole('dialog', { name: '新建画布' })
  await dialog.getByRole('button', { name: '吧唧徽章' }).click()
  await dialog.getByRole('button', { name: /57×52mm 心形吧唧/ }).click()
  await expect(dialog.locator('.site-new-canvas__preview-meta')).toContainText('951 × 882 px')
  await dialog.getByRole('button', { name: '创建' }).click()
  const guides = page.getByRole('toolbar', { name: '制品参考线' })
  await expect(guides).toContainText('57×52mm 心形吧唧')
  const overlay = page.locator('.site-print-overlay')
  await expect(overlay).toHaveAttribute('viewBox', '0 0 951 882')
  const toggle = guides.getByRole('button', { name: '参考线', exact: true })
  await toggle.click()
  await expect(overlay).toBeHidden()
  await toggle.click()
  await expect(overlay).toBeVisible()
})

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
