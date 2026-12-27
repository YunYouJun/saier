import type { Page } from '@playwright/test'
import { Buffer } from 'node:buffer'
import { readFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { BUILTIN_PRINT_TEMPLATES } from '@saier/print'

function button(page: Page, name: string) {
  return page.getByRole('button', { name, exact: true })
}

async function open(page: Page): Promise<void> {
  await page.goto('./')
  await expect(button(page, '导出')).toBeEnabled()
  await expect(page.locator('.dimensions')).toContainText('965 × 965 px')
}

async function output(page: Page, label: string): Promise<Buffer> {
  await button(page, '导出').click()
  const download = page.waitForEvent('download')
  await page.getByRole('button', { name: new RegExp(`^${label}`) }).click()
  const confirm = button(page, '继续导出')
  if (await confirm.isVisible())
    await confirm.click()
  return readFile(await (await download).path())
}

function checkPng(png: Buffer, size: number, dpi = 350): void {
  expect(png.toString('ascii', 1, 4)).toBe('PNG')
  expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([size, size])
  const density = png.indexOf('pHYs') + 4
  expect(density).toBeGreaterThan(4)
  expect([png.readUInt32BE(density), png.readUInt32BE(density + 4), png[density + 8]])
    .toEqual([Math.round(dpi / 0.0254), Math.round(dpi / 0.0254), 1])
}

async function sample(page: Page, png: Buffer) {
  return page.evaluate(async (data) => {
    const img = new Image()
    img.src = `data:image/png;base64,${data}`
    await img.decode()
    const ctx = new OffscreenCanvas(48, 48).getContext('2d')!
    ctx.drawImage(img, 0, 0, 48, 48)
    const pixels = ctx.getImageData(0, 0, 48, 48).data
    const brightness = []
    for (let i = 0; i < pixels.length; i += 4)
      brightness.push((pixels[i]! + pixels[i + 1]! + pixels[i + 2]!) / 3)
    return { brightness, corner: pixels[3], center: pixels[4 * (24 * 48 + 24) + 3] }
  }, png.toString('base64'))
}

// Keep the camera fixed and verify the print changes, independent of the illustration's palette.
async function checkMockupArtwork(page: Page): Promise<void> {
  const before = await sample(page, await output(page, '样机图 PNG'))
  const rotation = page.getByLabel('旋转', { exact: true })
  await rotation.fill('180')
  await rotation.press('Enter')
  const after = await sample(page, await output(page, '样机图 PNG'))
  const changed = before.brightness.filter((value, i) => Math.abs(value - after.brightness[i]!) > 15)
  expect(changed.length).toBeGreaterThan(60)
  await button(page, '撤销').click()
}

test('appearance persists separately from design history and print pixels', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' })
  await open(page)
  const appearance = button(page, '外观')
  const material = page.getByRole('switch', { name: '亚克力毛玻璃' })
  const tools = page.locator('.view-tools')
  const editor = page.locator('.workshop')
  const png = await output(page, '印刷稿 PNG')
  await expect(tools).toHaveCSS('backdrop-filter', /blur\(/)
  await expect(page.locator('.inspector')).toHaveCSS('backdrop-filter', 'none')
  await appearance.press('Enter')
  await expect(material).toBeChecked()
  await button(page, '深色').click()
  await material.click()
  await expect(tools).toHaveCSS('backdrop-filter', 'none')
  await page.keyboard.press('Escape')
  await expect(appearance).toBeFocused()
  await expect(button(page, '撤销')).toBeDisabled()
  expect((await output(page, '印刷稿 PNG')).equals(png)).toBe(true)

  await page.reload()
  await expect(editor).toHaveAttribute('data-theme', 'dark')
  await appearance.click()
  await expect(material).not.toBeChecked()
  await material.click()
  await button(page, '跟随系统').click()
  await expect(editor).toHaveAttribute('data-theme', 'light')
  await page.emulateMedia({ colorScheme: 'dark' })
  await expect(editor).toHaveAttribute('data-theme', 'dark')
  await expect(tools).toHaveCSS('backdrop-filter', /blur\(/)
  await button(page, '导出').click()
  await expect(material).toBeHidden()
  await expect(page.locator('.export-popover')).toBeVisible()
})

test('system accessibility settings temporarily override acrylic on mobile', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 667 })
  await open(page)
  const client = await page.context().newCDPSession(page)
  const material = page.getByRole('switch', { name: '亚克力毛玻璃' })
  await expect(button(page, '外观').locator('.i-ph-circle-half')).toHaveCSS('mask-image', /url\(/)
  await button(page, '外观').click()
  await expect(material).toBeInViewport({ ratio: 1 })
  for (const feature of [
    { name: 'prefers-reduced-transparency', value: 'reduce' },
    { name: 'prefers-contrast', value: 'more' },
    { name: 'forced-colors', value: 'active' },
  ]) {
    await client.send('Emulation.setEmulatedMedia', { features: [feature] })
    await expect(material).toBeDisabled()
    await expect(material).not.toBeChecked()
    await expect(page.locator('.popover')).toHaveCSS('backdrop-filter', 'none')
    await client.send('Emulation.setEmulatedMedia', { features: [] })
    await expect(material).toBeEnabled()
    await expect(material).toBeChecked()
  }
})

// Read the rendered boxes, including fractional CSS pixels and responsive resizing.
async function checkScale(page: Page, width: number, height: number, refWidth: number, refHeight: number): Promise<void> {
  const art = page.locator('.comparison-pair .product')
  const reference = page.locator('.reference-object')
  await expect(art).toBeInViewport({ ratio: 0.99 })
  await expect(reference).toBeInViewport({ ratio: 0.99 })
  await expect.poll(async () => {
    const [a, b] = await Promise.all([art.boundingBox(), reference.boundingBox()])
    if (!a?.width || !b?.width || a.x + a.width >= b.x)
      return Infinity
    const scale = a.width / width
    return Math.max(
      Math.abs(a.height - height * scale),
      Math.abs(b.width - refWidth * scale),
      Math.abs(b.height - refHeight * scale),
      Math.abs(a.y + a.height - b.y - b.height),
    )
  }).toBeLessThan(0.25)
}

test('size comparison uses physical trim dimensions and stays out of artwork and history', async ({ page }) => {
  await open(page)
  const png = await output(page, '印刷稿 PNG')
  const trim = await output(page, '成品图 PNG')
  await button(page, '放大画布').click()
  const compare = button(page, '尺寸对比')
  await compare.click()
  await expect(button(page, '2019 版一元')).toHaveAccessibleDescription('Ø 22.25 mm')
  await expect(page.locator('.comparison-summary')).toContainText('直径 58 mm')
  await expect(page.locator('.comparison-summary')).toContainText('2.61 倍')
  await checkScale(page, 58, 58, 22.25, 22.25)
  await button(page, '1999 版一元').click()
  await checkScale(page, 58, 58, 25, 25)
  await button(page, '银行卡').click()
  await checkScale(page, 58, 58, 85.6, 53.98)
  expect((await output(page, '印刷稿 PNG')).equals(png)).toBe(true)
  expect((await output(page, '成品图 PNG')).equals(trim)).toBe(true)
  await expect(button(page, '撤销')).toBeDisabled()
  await page.keyboard.press('Escape')
  await expect(compare).toBeFocused()
  await expect(page.locator('.zoom-value')).toHaveText('125%')

  await compare.click()
  await button(page, '本子印刷').click()
  await button(page, 'B5 封面展开（含书脊）').click()
  const spine = page.getByLabel('书脊宽度')
  await spine.fill('8')
  await spine.press('Enter')
  await page.getByLabel('分辨率').selectOption('1200')
  await expect(page.locator('.comparison-summary')).toContainText('展开 372 × 257 mm')
  await checkScale(page, 372, 257, 85.6, 53.98)
  await button(page, '撤销').click()
  await button(page, '撤销').click()
  await checkScale(page, 369, 257, 85.6, 53.98)
})

test('coin and product tilt together and show measured thickness without changing exports', async ({ page }) => {
  await open(page)
  const clean = await output(page, '印刷稿 PNG')
  await button(page, '尺寸对比').click()
  const thickness = page.getByLabel('制品厚度', { exact: true })
  const views = page.getByRole('group', { name: '对比视角' })
  const side = views.getByRole('button', { name: '侧面' })
  await expect(thickness).toHaveValue('3')
  await views.getByRole('button', { name: '斜视' }).click()
  const projected = (h: number, t: number) => h / 2 + t * Math.sqrt(3) / 2
  await checkScale(page, 58, projected(58, 3), 22.25, projected(22.25, 1.84))
  await expect(page.locator('.comparison-summary')).toContainText('1.63 倍')
  await expect(button(page, '2019 版一元')).toHaveAccessibleDescription('厚约 1.84 mm')
  await side.click()
  await checkScale(page, 58, 3, 22.25, 1.84)
  await thickness.fill('2.5')
  await thickness.press('Enter')
  await button(page, '1999 版一元').click()
  await checkScale(page, 58, 2.5, 25, 1.85)
  const gauges = page.locator('.gauge canvas')
  await expect(gauges).toHaveCount(2)
  const [a, b] = await gauges.evaluateAll(elements => elements.map(el => el.getBoundingClientRect().height))
  expect(a! / b!).toBeCloseTo(2.5 / 1.85, 2)
  await button(page, '银行卡').click()
  await checkScale(page, 58, 2.5, 85.6, 0.76)
  await expect(button(page, '撤销')).toBeDisabled()
  expect((await output(page, '印刷稿 PNG')).equals(clean)).toBe(true)
  await button(page, '75mm 大圆吧唧').click()
  await expect(thickness).toHaveValue('3')
  await button(page, '撤销').click()
  await expect(thickness).toHaveValue('2.5')
  await views.getByRole('button', { name: '正面' }).click()
  await checkScale(page, 58, 58, 85.6, 53.98)
  const area = (await page.locator('.projection').boundingBox())!
  await page.mouse.move(area.x + 60, area.y + area.height / 2)
  await page.mouse.down()
  await page.mouse.move(area.x + 60, area.y + area.height / 2 - 70)
  await page.mouse.up()
  await expect(views.getByRole('button', { name: '斜视' })).toHaveAttribute('aria-pressed', 'true')
  await expect(button(page, '撤销')).toBeDisabled()
})

test('preflight explains placement and margins, returns to the right control and waits for consent', async ({ page }) => {
  await open(page)
  const downloads: string[] = []
  page.on('download', item => downloads.push(item.suggestedFilename()))
  const dialog = page.getByRole('dialog', { name: /印前检查/ })
  const show = async () => {
    await button(page, '导出').click()
    await page.getByRole('button', { name: /^印刷稿 PNG/ }).click()
    await expect(dialog).toBeVisible()
  }
  await button(page, '放大画布').click()
  await show()
  await expect(dialog.locator('.check-row')).toHaveCount(4)
  await expect(dialog.locator('.caution.check-row')).toContainText('222 PPI')
  await expect(dialog).toContainText('965 × 965 px 的原图')
  await page.keyboard.press('Escape')
  await expect(dialog).toBeHidden()
  await expect(button(page, '导出')).toBeFocused()
  await expect(button(page, '撤销')).toBeDisabled()
  await page.getByLabel('缩放', { exact: true }).fill('200')
  await page.getByLabel('缩放', { exact: true }).press('Enter')
  await expect(page.locator('.artwork-info')).toContainText('111 PPI')
  for (const field of ['出血', '安全边距']) {
    await page.getByLabel(field, { exact: true }).fill('0')
    await page.getByLabel(field, { exact: true }).press('Enter')
  }
  await show()
  await expect(dialog).toContainText('3 项需确认')
  await expect(dialog).toContainText('未设置出血')
  await dialog.getByRole('button', { name: /安全边距/ }).click()
  await expect(page.getByLabel('安全边距', { exact: true })).toBeFocused()
  expect(downloads).toHaveLength(0)
  await show()
  const download = page.waitForEvent('download')
  await button(page, '继续导出').click()
  checkPng(await readFile(await (await download).path()), 799)
  expect(downloads).toHaveLength(1)
  await expect(dialog).toBeHidden()
})

test('preflight describes each status and lets a keyboard user fix uncovered bleed', async ({ page }) => {
  await open(page)
  const scale = page.getByLabel('缩放', { exact: true })
  await scale.fill('70')
  await scale.press('Enter')
  const bleed = page.getByRole('dialog').getByRole('button', { name: /^出血/ })
  async function review() {
    await button(page, '导出').press('Enter')
    await page.keyboard.press('Tab')
    await expect(page.getByRole('button', { name: /^印前检查/ })).toBeFocused()
    await page.keyboard.press('Enter')
    await expect(button(page, '返回调整')).toBeFocused()
  }
  await review()
  await expect(bleed).toHaveAccessibleDescription('需确认，前往图片调整')
  await bleed.press('Enter')
  await expect(button(page, '铺满')).toBeFocused()
  await page.keyboard.press('Enter')
  await expect(scale).toHaveValue('100')
  await review()
  await expect(bleed).toHaveAccessibleDescription('未发现异常，前往制品规格')
  await page.keyboard.press('Escape')
  await expect(button(page, '导出')).toBeFocused()
})

test('preflight flags an opaque cut fallback and an impossible hole even when guides are hidden', async ({ page }) => {
  await open(page)
  await page.locator('input[type="file"]').setInputFiles(fileURLToPath(new URL('../src/assets/yun-good-with-bg.jpg', import.meta.url)))
  await expect(page.locator('.artwork-row')).toContainText('yun-good-with-bg.jpg')
  await button(page, '亚克力').click()
  await button(page, '6cm 亚克力挂件').click()
  await button(page, '铺满').click()
  await page.getByRole('switch', { name: '显示参考线' }).click()
  const offset = page.getByLabel('孔心距顶', { exact: true })
  await offset.fill('0')
  await offset.press('Enter')
  await button(page, '导出').click()
  await page.getByRole('button', { name: /^模板线稿 SVG/ }).click()
  const dialog = page.getByRole('dialog', { name: /印前检查/ })
  await expect(dialog).toContainText('回退到模板外框')
  await expect(dialog).toContainText('挂孔触及或超出外轮廓')
  await expect(dialog.locator('canvas')).toBeVisible()
  await expect(dialog.locator('.legend')).not.toContainText('刀模边')
  await dialog.getByRole('button', { name: /^刀线/ }).click()
  await expect(offset).toBeFocused()
  await expect(page.getByRole('switch', { name: '显示参考线' })).not.toBeChecked()
  const svg = (await output(page, '模板线稿 SVG')).toString()
  expect(svg).not.toContain('data-role="contour"')
  expect(svg).toContain('data-role="punch"')
})

test('preflight checks a clean design without changing undo or delaying download', async ({ page }) => {
  await open(page)
  await button(page, '亚克力').click()
  await button(page, '10cm 亚克力立牌').click()
  await button(page, '导出').click()
  await page.getByRole('button', { name: /印前检查.*未发现异常/ }).click()
  await expect(page.getByRole('dialog')).toContainText('自动刀模')
  await expect(page.getByRole('dialog')).toContainText('槽宽 24 mm')
  await button(page, '返回调整').click()
  await button(page, '导出').click()
  const download = page.waitForEvent('download')
  await page.getByRole('button', { name: /^印刷稿 PNG/ }).click()
  expect((await download).suggestedFilename()).toMatch(/-print\.png$/)
  await expect(page.getByRole('dialog')).toHaveCount(0)
  const slot = page.getByLabel('插槽宽度', { exact: true })
  await slot.fill('1')
  await slot.press('Enter')
  await button(page, '导出').click()
  await page.getByRole('button', { name: /^模板线稿 SVG/ }).click()
  await expect(page.getByRole('dialog')).toContainText('槽宽 1 mm。宽度不匹配')
  await button(page, '返回调整').click()
  await button(page, '撤销').click()
  await button(page, '撤销').click()
  await expect(page.locator('.artwork-row')).toContainText('云游君头像')
})

test('exports real physical pixels and separates print, preview, trim and vector guides', async ({ page }) => {
  await open(page)
  const clean = await output(page, '印刷稿 PNG')
  checkPng(clean, 965)
  expect((await sample(page, clean)).corner).toBe(255)
  const proof = await output(page, '校对图 PNG')
  checkPng(proof, 965)
  expect(proof.equals(clean)).toBe(false)
  const trim = await output(page, '成品图 PNG')
  checkPng(trim, 799)
  expect(await sample(page, trim)).toMatchObject({ corner: 0, center: 255 })
  await button(page, '放大画布').click()
  await page.getByRole('switch', { name: '显示参考线' }).click()
  await page.getByRole('switch', { name: '成品遮罩' }).click()
  expect((await output(page, '印刷稿 PNG')).equals(clean)).toBe(true)
  expect((await output(page, '校对图 PNG')).equals(clean)).toBe(true)
  const svg = (await output(page, '模板线稿 SVG')).toString()
  expect(svg).toContain('width="70mm" height="70mm"')
  expect(svg).toContain('data-role="safe"')
  expect(svg).not.toContain('<image')
})

test('every built-in template is selectable and exports its physical guides', async ({ page }) => {
  const errors: string[] = []
  page.on('pageerror', e => errors.push(e.message))
  await open(page)
  const categories = { badge: '吧唧徽章', acrylic: '亚克力', paper: '纸品票根', book: '本子印刷' }
  const selected = new Set<string>()
  for (const [id, title] of Object.entries(categories)) {
    const category = button(page, title)
    if (await category.getAttribute('aria-expanded') !== 'true')
      await category.click()
    const templates = BUILTIN_PRINT_TEMPLATES.filter(p => p.spec.category === id)
    await expect(page.locator('.tile')).toHaveCount(templates.length)
    for (const { spec, recommended_width_px: w, recommended_height_px: h } of templates) {
      const tile = button(page, spec.name_zh)
      await tile.click()
      await expect(tile).toHaveAttribute('aria-pressed', 'true')
      await expect(page.locator('.dimensions')).toContainText(`${w} × ${h} px`)
      const portrait = spec.standee_slot_mm || spec.spine_width_mm || spec.id === 'paper_laser_ticket'
      const sampleName = portrait ? '小云立绘.webp' : spec.punch_hole_mm ? '小云点赞.png' : '云游君头像.jpg'
      await expect(page.locator('.artwork-row')).toContainText(sampleName)
      expect(await tile.locator('image').getAttribute('href')).toBe(await page.locator('.artwork-row img').getAttribute('src'))
      const svg = (await output(page, '模板线稿 SVG')).toString()
      expect(svg).toContain(`viewBox="0 0 ${w} ${h}"`)
      expect(svg).toContain('data-role="trim"')
      expect(svg).toContain('data-role="bleed"')
      if (spec.category === 'acrylic')
        expect(svg).toContain('data-role="contour"')
      if (spec.standee_slot_mm)
        expect(svg).toContain('data-role="slot"')
      if (spec.spine_width_mm)
        expect(svg).toContain('data-role="fold"')
      if (spec.punch_hole_mm)
        expect(svg).toContain('data-role="punch"')
      selected.add(spec.id)
    }
  }
  expect(selected.size).toBe(BUILTIN_PRINT_TEMPLATES.length)
  expect(errors).toEqual([])
})

test('switches stock, edits dimensions and recovers from an oversized export', async ({ page }) => {
  await open(page)
  await button(page, '57×52mm 心形吧唧').click()
  await expect(page.locator('.dimensions')).toContainText('951 × 882')
  await button(page, '撤销').click()
  await expect(page.locator('.dimensions')).toContainText('965 × 965')
  await button(page, '重做').click()
  await expect(button(page, '57×52mm 心形吧唧')).toHaveAttribute('aria-pressed', 'true')
  await button(page, '本子印刷').click()
  await button(page, 'B5 封面展开（含书脊）').click()
  const spine = page.getByLabel('书脊宽度')
  await spine.fill('8')
  await spine.press('Enter')
  const svg = (await output(page, '模板线稿 SVG')).toString()
  expect(svg).toContain('width="378mm" height="263mm"')
  expect(svg.match(/data-role="fold"/g)).toHaveLength(3)
  await page.getByLabel('分辨率').selectOption('1200')
  await button(page, '导出').click()
  await page.getByRole('button', { name: /^印刷稿 PNG/ }).click()
  await expect(page.getByRole('alert')).toContainText('8192')
  await button(page, '关闭提示').click()
  await button(page, '亚克力').click()
  await button(page, '6cm 亚克力挂件').click()
  const keychain = (await output(page, '模板线稿 SVG')).toString()
  expect(keychain).toContain('data-role="punch"')
  expect(keychain).toContain('data-role="contour"')
  await page.getByRole('switch', { name: '自动刀模边' }).click()
  expect((await output(page, '模板线稿 SVG')).toString()).not.toContain('data-role="contour"')
})

test('imports locally, keeps the artwork on template changes and groups a drag as one edit', async ({ page }) => {
  await open(page)
  const choose = page.locator('input[type="file"]')
  await choose.setInputFiles({ name: 'bad.png', mimeType: 'image/png', buffer: Buffer.from('invalid') })
  await expect(page.getByRole('alert')).toContainText('无法读取图片')
  const file = fileURLToPath(new URL('../src/assets/yun-good-alpha-compressed.png', import.meta.url))
  await choose.setInputFiles(file)
  await expect(page.locator('.artwork-row')).toContainText('yun-good-alpha-compressed.png')
  await expect(page.getByRole('alert')).toHaveCount(0)
  await expect(button(page, '撤销')).toBeDisabled()
  const original = await output(page, '印刷稿 PNG')
  const rect = (await page.locator('.viewport canvas').boundingBox())!
  const x = rect.x + rect.width / 2
  const y = rect.y + rect.height / 2
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x + 62, y - 6, { steps: 6 })
  await page.mouse.up()
  expect((await output(page, '印刷稿 PNG')).equals(original)).toBe(false)
  await page.keyboard.press('Control+z')
  expect((await output(page, '印刷稿 PNG')).equals(original)).toBe(true)
  await expect(button(page, '撤销')).toBeDisabled()
  await button(page, '亚克力').click()
  await button(page, '10cm 亚克力立牌').click()
  await expect(page.locator('.artwork-row')).toContainText('yun-good-alpha-compressed.png')
  await button(page, '纸品票根').click()
  await button(page, '明信片 (100×148mm)').click()
  await expect(page.locator('.artwork-row')).toContainText('yun-good-alpha-compressed.png')
  await choose.setInputFiles(file)
  await expect(button(page, '撤销')).toBeDisabled()
})

test('mobile tabs, a real pinch, rotation and resizing keep the editor usable', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, isMobile: true, hasTouch: true, deviceScaleFactor: 2, viewport: { width: 390, height: 844 } })
  try {
    await open(page)
    await button(page, '吧唧徽章').tap()
    await expect(page.locator('.tile')).toHaveCount(4)
    await button(page, '图片').tap()
    const rect = (await page.locator('.viewport canvas').boundingBox())!
    const touchPoints = (span: number) => [-1, 1].map((sign, id) => ({
      id,
      x: rect.x + rect.width / 2 + span * sign,
      y: rect.y + rect.height / 2,
    }))
    const client = await page.context().newCDPSession(page)
    await client.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: touchPoints(42) })
    await client.send('Input.dispatchTouchEvent', { type: 'touchMove', touchPoints: touchPoints(63) })
    await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [] })
    await expect(page.getByLabel('缩放', { exact: true })).toHaveValue('150')
    await button(page, '撤销').tap()
    await expect(page.getByLabel('缩放', { exact: true })).toHaveValue('100')
    const rotation = page.getByLabel('旋转', { exact: true })
    await rotation.fill('45')
    await rotation.press('Enter')
    await button(page, '铺满').tap()
    await expect(page.getByLabel('缩放', { exact: true })).toHaveValue('141')
    await button(page, '规格').tap()
    await page.getByLabel('分辨率').selectOption('300')
    await expect(page.locator('.dimensions')).toContainText('827 × 827')
    checkPng(await output(page, '印刷稿 PNG'), 827, 300)
    await button(page, '参考线').tap()
    await button(page, '安全线').tap()
    await expect(button(page, '安全线')).toHaveAttribute('aria-pressed', 'false')
    await button(page, '模板').tap()
    await button(page, '尺寸对比').tap()
    await checkScale(page, 58, 58, 22.25, 22.25)
    await button(page, '57×52mm 心形吧唧').tap()
    await checkScale(page, 57, 52, 22.25, 22.25)
    await button(page, '银行卡').tap()
    await page.setViewportSize({ width: 320, height: 568 })
    await checkScale(page, 57, 52, 85.6, 53.98)
    await button(page, '侧面').tap()
    await checkScale(page, 57, 3, 85.6, 0.76)
    await button(page, '导出').tap()
    await page.getByRole('button', { name: /印前检查/ }).tap()
    await expect(button(page, '继续导出')).toBeInViewport({ ratio: 1 })
    await button(page, '返回调整').tap()
    await checkScale(page, 57, 3, 85.6, 0.76)
    await button(page, '平面设计').tap()
    for (const [width, height] of [[844, 390], [320, 568], [568, 320], [768, 1024]]) {
      await page.setViewportSize({ width, height })
      await expect(button(page, '57×52mm 心形吧唧')).toBeInViewport({ ratio: 0.95 })
      await expect(button(page, '导出')).toBeInViewport()
      await expect(button(page, '外观')).toBeInViewport({ ratio: 1 })
      await expect(page.locator('.view-tools')).toBeInViewport({ ratio: 1 })
      expect(await page.locator('.library').evaluate(el => el.scrollWidth - el.clientWidth)).toBeLessThanOrEqual(1)
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width)
      await button(page, '图片').tap()
      const artwork = (await page.locator('.artwork-row').boundingBox())!
      const scale = (await page.locator('.slider-row').first().boundingBox())!
      expect(artwork.y + artwork.height).toBeLessThanOrEqual(scale.y)
      await button(page, '模板').tap()
    }
    await button(page, '本子印刷').tap()
    await button(page, '16开 内页单页').tap()
    await expect(button(page, '吧唧徽章')).toBeInViewport({ ratio: 1 })
  }
  finally {
    await page.close()
  }
})

test('3D renders the artwork on badges, paper and acrylic and downloads the current view', async ({ page }) => {
  test.slow()
  const errors: string[] = []
  page.on('pageerror', e => errors.push(e.message))
  await open(page)
  await button(page, '3D 样机').click()
  await expect(page.locator('canvas.mockup')).toBeVisible({ timeout: 60_000 })
  await button(page, '正面').click()
  await button(page, '尺寸对比').click()
  await checkScale(page, 58, 58, 22.25, 22.25)
  await page.keyboard.press('Escape')
  await expect(button(page, '正面')).toHaveAttribute('aria-pressed', 'true')
  await checkMockupArtwork(page)
  await button(page, '纸品票根').click()
  await button(page, '明信片 (100×148mm)').click()
  await checkMockupArtwork(page)
  await button(page, '亚克力').click()
  await button(page, '10cm 亚克力立牌').click()
  await checkMockupArtwork(page)
  await button(page, '6cm 亚克力挂件').click()
  await page.getByLabel('印刷工艺').selectOption('white_back')
  await checkMockupArtwork(page)
  await button(page, '平面设计').click()
  await expect(page.locator('.viewport canvas')).toBeVisible()
  expect(errors).toEqual([])
})

test('WebGL2 unavailable leaves all flat formats available', async ({ page }) => {
  await open(page)
  await page.evaluate(() => {
    HTMLCanvasElement.prototype.getContext = new Proxy(HTMLCanvasElement.prototype.getContext, {
      apply(target, canvas, args) {
        return args[0] === 'webgl2' ? null : Reflect.apply(target, canvas, args)
      },
    })
  })
  await button(page, '3D 样机').click()
  await expect(page.getByText('当前浏览器无法使用 WebGL2')).toBeVisible()
  await button(page, '尺寸对比').click()
  await button(page, '侧面').click()
  await checkScale(page, 58, 3, 22.25, 1.84)
  await page.keyboard.press('Escape')
  await button(page, '导出').click()
  await expect(page.locator('.format')).toHaveCount(4)
  await expect(page.getByText('样机图 PNG')).toHaveCount(0)
  await page.keyboard.press('Escape')
  await button(page, '返回平面设计').click()
  await expect(page.locator('.viewport canvas')).toBeVisible()
})
