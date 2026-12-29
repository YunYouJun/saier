import type { Page } from '@playwright/test'
import { Buffer } from 'node:buffer'
import { readFile } from 'node:fs/promises'
import { fileURLToPath } from 'node:url'
import { expect, test } from '@playwright/test'
import { BUILTIN_PRINT_TEMPLATES } from '@saier/print'

function button(page: Page, name: string) {
  return page.getByRole('button', { name, exact: true })
}

function libraryButton(page: Page, name: string) {
  return page.locator('.library').getByRole('button', { name, exact: true })
}

async function pickTemplate(page: Page, familyName: string, templateName: string, touch = false): Promise<void> {
  const lib = page.locator('.library')
  const pill = lib.getByRole('button', { name: templateName, exact: true })
  if (!await pill.isVisible()) {
    const familyBtn = lib.getByRole('button', { name: new RegExp(`^${familyName}`) })
    if (touch)
      await familyBtn.tap()
    else
      await familyBtn.click()
  }
  if (touch)
    await pill.tap()
  else
    await pill.click()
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
  expect(changed.length).toBeGreaterThan(40)
  await button(page, '撤销').click()
}

test('settings persist separately from design history and print pixels', async ({ page }) => {
  await page.emulateMedia({ colorScheme: 'light' })
  await open(page)
  const settings = button(page, '设置')
  const material = page.getByRole('switch', { name: '亚克力毛玻璃' })
  const preflightGate = page.getByRole('switch', { name: '导出印刷稿前检查提醒' })
  const tools = page.locator('.view-tools')
  const editor = page.locator('.workshop')
  const png = await output(page, '印刷稿 PNG')
  await expect(tools).toHaveCSS('backdrop-filter', /blur\(/)
  await expect(page.locator('.inspector')).toHaveCSS('backdrop-filter', 'none')
  await settings.press('Enter')
  await expect(material).toBeChecked()
  await expect(preflightGate).toBeChecked()
  await button(page, '深色').click()
  await material.click()
  await preflightGate.click()
  await expect(preflightGate).not.toBeChecked()
  await expect(tools).toHaveCSS('backdrop-filter', 'none')
  await page.keyboard.press('Escape')
  await expect(settings).toBeFocused()
  await expect(button(page, '撤销')).toBeDisabled()
  expect((await output(page, '印刷稿 PNG')).equals(png)).toBe(true)

  await page.reload()
  await expect(editor).toHaveAttribute('data-theme', 'dark')
  await page.keyboard.press('Control+,')
  await expect(material).not.toBeChecked()
  await expect(preflightGate).not.toBeChecked()
  await material.click()
  await button(page, '跟随系统').click()
  await expect(editor).toHaveAttribute('data-theme', 'light')
  await page.emulateMedia({ colorScheme: 'dark' })
  await expect(editor).toHaveAttribute('data-theme', 'dark')
  await expect(tools).toHaveCSS('backdrop-filter', /blur\(/)
  await button(page, '恢复默认设置').click()
  await expect(preflightGate).toBeChecked()
  await button(page, '导出').click()
  await expect(material).toBeHidden()
  await expect(page.locator('.export-popover')).toBeVisible()
})

test('system accessibility settings temporarily override acrylic on mobile', async ({ page }) => {
  await page.setViewportSize({ width: 375, height: 667 })
  await open(page)
  const client = await page.context().newCDPSession(page)
  const material = page.getByRole('switch', { name: '亚克力毛玻璃' })
  await expect(button(page, '设置').locator('.i-ph-gear')).toHaveCSS('mask-image', /url\(/)
  await button(page, '设置').click()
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
  await pickTemplate(page, 'B5 同人本', 'B5 封面展开（含书脊）')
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
  await pickTemplate(page, '圆形吧唧', '75mm 大圆吧唧')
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
  await pickTemplate(page, '亚克力钥匙扣 / 挂件', '6cm 亚克力挂件')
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
  await pickTemplate(page, '亚克力立牌', '10cm 亚克力立牌')
  await button(page, '导出').click()
  await page.getByRole('button', { name: /印前检查.*未发现异常/ }).click()
  await expect(page.getByRole('dialog')).toContainText('自动刀模')
  await expect(page.getByRole('dialog')).toContainText('槽宽 24 mm')
  await button(page, '返回调整').click()
  await button(page, '导出').click()
  const download = page.waitForEvent('download')
  await page.getByRole('button', { name: /^印刷稿 PNG/ }).click()
  expect((await download).suggestedFilename()).toMatch(/-送印稿-含出血-\d+x\d+mm-\d+DPI\.png$/)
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
    for (const { spec, recommended_width_px: w, recommended_height_px: h } of templates) {
      const search = page.getByLabel('搜索模板')
      await search.fill(spec.id)
      const tile = libraryButton(page, spec.name_zh)
      await tile.click()
      await expect(tile).toHaveAttribute('aria-pressed', 'true')
      await search.fill('')
      await expect(page.locator('.dimensions')).toContainText(`${w} × ${h} px`)
      const portrait = spec.standee_slot_mm || spec.spine_width_mm || spec.id === 'paper_laser_ticket'
      const sampleName = portrait ? '小云立绘.webp' : (spec.punch_hole_mm || spec.cut_policy?.allow_alpha) ? '小云点赞.png' : '云游君头像.jpg'
      await expect(page.locator('.artwork-row')).toContainText(sampleName)
      const svg = (await output(page, '模板线稿 SVG')).toString()
      expect(svg).toContain(`viewBox="0 0 ${w} ${h}"`)
      expect(svg).toContain('data-role="trim"')
      expect(svg).toContain('data-role="bleed"')
      if (spec.category === 'acrylic' || spec.cut_policy?.allow_alpha)
        expect(svg).toContain('data-role="contour"')
      if (spec.id === 'paper_clear_card')
        expect(svg).not.toContain('data-role="contour"')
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

test('tag search finds keychains and family pills switch variants', async ({ page }) => {
  await open(page)
  const lib = page.locator('.library')
  const search = page.getByLabel('搜索模板')
  await search.fill('钥匙扣')
  await expect(libraryButton(page, '5cm 亚克力挂件')).toBeVisible()
  await expect(libraryButton(page, '6cm 亚克力挂件')).toBeVisible()
  await expect(libraryButton(page, '8cm 大亚克力挂件')).toBeVisible()
  await libraryButton(page, '8cm 大亚克力挂件').click()
  await search.fill('')
  await expect(lib.locator('.variant-strip')).toBeVisible()
  await libraryButton(page, '5cm 亚克力挂件').click()
  await expect(page.locator('.dimensions')).toContainText('703 × 772 px')
})

test('switches stock, edits dimensions and recovers from an oversized export', async ({ page }) => {
  await open(page)
  await pickTemplate(page, '异形吧唧', '57×52mm 心形吧唧')
  await expect(page.locator('.dimensions')).toContainText('951 × 882')
  await button(page, '撤销').click()
  await expect(page.locator('.dimensions')).toContainText('965 × 965')
  await button(page, '重做').click()
  await expect(libraryButton(page, '57×52mm 心形吧唧')).toHaveAttribute('aria-pressed', 'true')
  await button(page, '本子印刷').click()
  await pickTemplate(page, 'B5 同人本', 'B5 封面展开（含书脊）')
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
  await pickTemplate(page, '亚克力钥匙扣 / 挂件', '6cm 亚克力挂件')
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
  await pickTemplate(page, '亚克力立牌', '10cm 亚克力立牌')
  await expect(page.locator('.artwork-row')).toContainText('yun-good-alpha-compressed.png')
  await button(page, '纸品票根').click()
  await libraryButton(page, '明信片 (100×148mm)').click()
  await expect(page.locator('.artwork-row')).toContainText('yun-good-alpha-compressed.png')
  await choose.setInputFiles(file)
  await expect(button(page, '撤销')).toBeDisabled()
})

test('mobile tabs, a real pinch, rotation and resizing keep the editor usable', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, isMobile: true, hasTouch: true, deviceScaleFactor: 2, viewport: { width: 390, height: 844 } })
  try {
    await open(page)
    await button(page, '吧唧徽章').tap()
    await expect(page.locator('.library .tile')).toHaveCount(2)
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
    await pickTemplate(page, '异形吧唧', '57×52mm 心形吧唧', true)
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
      await expect(page.locator('.library').getByRole('button', { name: /^异形吧唧/ })).toBeInViewport({ ratio: 0.95 })
      await expect(libraryButton(page, '57×52mm 心形吧唧')).toHaveAttribute('aria-pressed', 'true')
      await expect(button(page, '导出')).toBeInViewport()
      await expect(button(page, '设置')).toBeInViewport({ ratio: 1 })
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
    await pickTemplate(page, '画集 / 16开', '16开 内页单页', true)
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
  await libraryButton(page, '明信片 (100×148mm)').click()
  await checkMockupArtwork(page)
  await button(page, '亚克力').click()
  await pickTemplate(page, '亚克力立牌', '10cm 亚克力立牌')
  await checkMockupArtwork(page)
  await pickTemplate(page, '亚克力钥匙扣 / 挂件', '6cm 亚克力挂件')
  await page.getByLabel('印刷工艺').selectOption('white_back')
  await checkMockupArtwork(page)
  await button(page, '纸品票根').click()
  await pickTemplate(page, '模切贴纸', '7cm 模切贴纸')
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
  await expect(page.locator('.format:not(.format-sub)')).toHaveCount(5)
  await expect(page.locator('.format')).toHaveCount(9)
  await expect(page.getByText('样机图 PNG')).toHaveCount(0)
  await expect(page.getByText('3D 旋转展示视频')).toHaveCount(0)
  await page.keyboard.press('Escape')
  await button(page, '返回平面设计').click()
  await expect(page.locator('.viewport canvas')).toBeVisible()
})

async function posterDownload(page: Page, width: number, height: number): Promise<Buffer> {
  const pending = page.waitForEvent('download')
  await button(page, '导出展示图').click()
  const file = await pending
  expect(file.suggestedFilename()).toMatch(/^(badge|acrylic|book|paper)_.+-(bag|card)-(portrait|square)\.png$/)
  const png = await readFile(await file.path())
  expect(png.toString('ascii', 1, 4)).toBe('PNG')
  expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([width, height])
  expect(png.length).toBeGreaterThan(100_000)
  return png
}

test('showcase lighting, material and bag settings preserve the working design and its exports', async ({ page }) => {
  test.slow()
  await open(page)
  await button(page, '亚克力').click()
  await pickTemplate(page, '亚克力钥匙扣 / 挂件', '6cm 亚克力挂件')
  await button(page, '放大画布').click()
  const print = await output(page, '印刷稿 PNG')
  const svg = await output(page, '模板线稿 SVG')
  await button(page, '雾白工作台').click()
  await button(page, '实物预览').click()
  const scene = page.locator('.showcase-frame canvas')
  await expect(scene).toBeVisible()
  await button(page, '夜间灯箱').click()
  await expect(page.locator('.workshop')).toHaveAttribute('data-theme', 'dark')
  await button(page, '幻彩').click()
  await button(page, '玫瑰金').click()
  await button(page, '5 mm').click()
  await scene.press('ArrowRight')
  await expect(scene).toHaveAttribute('aria-valuenow', '-10')
  await page.getByRole('switch', { name: '金属扣环' }).click()
  await page.keyboard.press('f')
  await expect(page.locator('.inspector')).toBeHidden()
  await page.keyboard.press('Escape')
  await expect(page.locator('.inspector')).toBeVisible()
  await button(page, '同人摊位').click()
  const signature = page.getByLabel('展示图署名')
  await expect(signature).toBeEditable()
  await expect(signature).toHaveValue('')
  await expect(signature).toHaveAttribute('placeholder', '如 XX 社团（选填）')
  const card = await posterDownload(page, 1536, 2048)
  expect(card.includes('Xiao Yun illustration by Ai_Floverse')).toBe(true)
  expect(card.includes('CC BY-NC-SA 4.0')).toBe(true)
  await signature.fill('晴空社')
  await signature.press('Tab')
  const signed = await posterDownload(page, 1536, 2048)
  expect(signed.equals(card)).toBe(false)
  await button(page, '帆布包').click()
  await expect(page.getByRole('switch', { name: '金属扣环' })).toBeHidden()
  const bag = await posterDownload(page, 1536, 2048)
  expect(bag.equals(card)).toBe(false)
  expect(await sample(page, bag)).toMatchObject({ corner: 255, center: 255 })
  await button(page, '方图 1:1').click()
  await posterDownload(page, 1800, 1800)
  await page.keyboard.press('Escape')
  await expect(button(page, '实物预览')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.getByRole('switch', { name: '金属扣环' })).not.toBeChecked()
  await button(page, '尺寸对比').click()
  await expect(page.getByLabel('制品厚度', { exact: true })).toHaveValue('5')
  await button(page, '平面设计').click()
  await expect(page.locator('.zoom-value')).toHaveText('125%')
  expect((await output(page, '印刷稿 PNG')).equals(print)).toBe(true)
  expect((await output(page, '模板线稿 SVG')).equals(svg)).toBe(true)
  await button(page, '撤销').click()
  await expect(page.locator('.dimensions')).toContainText('965 × 965 px')
})

test('showcase uses the current artwork, transforms a local foil mask and clears private data on import', async ({ page }) => {
  await open(page)
  const art = await page.evaluate(() => {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 240
    const g = canvas.getContext('2d')!
    g.fillStyle = '#002255'
    g.fillRect(0, 0, 240, 240)
    const full = canvas.toDataURL()
    g.clearRect(0, 0, 240, 240)
    g.fillRect(58, 100, 36, 40)
    const mask = canvas.toDataURL()
    canvas.width = 160
    return { full, mask, wrong: canvas.toDataURL() }
  })
  const file = (data: string) => ({ name: 'private-unpublished.png', mimeType: 'image/png', buffer: Buffer.from(data.split(',')[1]!, 'base64') })
  const upload = page.getByLabel('选择本地图片')
  await button(page, '同人摊位').click()
  await upload.setInputFiles(file(art.full))
  const title = page.getByLabel('展示图标题')
  const author = page.getByLabel('展示图署名')
  await expect(title).toHaveValue('')
  await expect(author).toHaveValue('')
  await title.fill('午后的星')
  await author.fill('测试社团')
  await button(page, '烫金').click()
  const layer = page.getByLabel('选择烫印图层')
  await layer.setInputFiles(file(art.wrong))
  await expect(page.getByRole('alert')).toContainText('宽高比')
  await layer.setInputFiles(file(art.full))
  await expect(page.getByRole('alert')).toContainText('透明')
  await layer.setInputFiles(file(art.mask))
  await expect(button(page, '移除图层')).toBeVisible()
  const goldPosition = () => page.locator('.showcase-frame canvas').evaluate((el) => {
    const canvas = el as HTMLCanvasElement
    const g = canvas.getContext('2d')!
    const { width, height } = canvas
    const { data } = g.getImageData(0, 0, width, height)
    let sum = 0
    let count = 0
    for (let y = Math.floor(height * 0.4); y < height * 0.56; y += 3) {
      for (let x = Math.floor(width * 0.32); x < width * 0.68; x += 3) {
        const i = (y * width + x) * 4
        if (data[i]! - data[i + 2]! > 70) {
          sum += x / width
          count++
        }
      }
    }
    return count > 8 ? sum / count : 0
  })
  await expect.poll(goldPosition).toBeGreaterThan(0.32)
  expect(await goldPosition()).toBeLessThan(0.48)
  await button(page, '返回平面设计').click()
  const angle = page.getByLabel('旋转', { exact: true })
  await angle.fill('180')
  await angle.press('Enter')
  await button(page, '同人摊位').click()
  await expect.poll(goldPosition).toBeGreaterThan(0.52)
  await expect(title).toHaveValue('午后的星')
  await expect(author).toHaveValue('测试社团')
  const custom = await posterDownload(page, 1536, 2048)
  expect(custom.includes('Ai_Floverse')).toBe(false)
  expect(custom.includes('private-unpublished')).toBe(false)
  await upload.setInputFiles(file(art.mask))
  await expect(title).toHaveValue('')
  await expect(author).toHaveValue('')
  await expect(button(page, '移除图层')).toHaveCount(0)
})

test('showcase on a touch screen keeps export, controls and the full poster in view', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, isMobile: true, hasTouch: true, deviceScaleFactor: 2, viewport: { width: 390, height: 844 } })
  try {
    await open(page)
    await button(page, '同人摊位').tap()
    await button(page, '帆布包').tap()
    await button(page, '换成挂件').tap()
    await button(page, '工艺').tap()
    await button(page, '磨砂').tap()
    await button(page, '烫银').tap()
    await expect(button(page, '烫银')).toHaveAttribute('aria-pressed', 'true')
    const canvas = page.locator('.showcase-frame canvas')
    const rect = (await canvas.boundingBox())!
    const client = await page.context().newCDPSession(page)
    const y = rect.y + rect.height / 2
    const x = rect.x + rect.width / 2
    // Model a deliberate drag that comes to rest before lift-off. A single
    // instantaneous move can be read as a fling and consume the next tap.
    const end = Date.now() / 1000
    await client.send('Input.dispatchTouchEvent', { type: 'touchStart', touchPoints: [{ x, y }], timestamp: end - 0.45 })
    for (const [offset, beforeEnd] of [[30, 0.30], [56, 0.20], [60, 0.12]] as const) {
      await client.send('Input.dispatchTouchEvent', {
        type: 'touchMove',
        touchPoints: [{ x: x + offset, y }],
        timestamp: end - beforeEnd,
      })
    }
    await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [], timestamp: end })
    await expect(canvas).toHaveAttribute('aria-valuenow', '8')
    await button(page, '版式').tap()
    await expect(button(page, '版式')).toHaveAttribute('aria-expanded', 'true')
    await button(page, '方图 1:1').tap()
    await expect(button(page, '方图 1:1')).toHaveAttribute('aria-pressed', 'true')
    const save = button(page, '导出展示图')
    for (const [width, height] of [[320, 568], [568, 320], [844, 390], [390, 844], [768, 1024]]) {
      await page.setViewportSize({ width, height })
      await expect(save).toBeInViewport({ ratio: 1 })
      await expect(canvas).toBeInViewport({ ratio: 0.99 })
      await expect(button(page, '方图 1:1')).toBeInViewport()
      expect(await page.evaluate(() => document.documentElement.scrollWidth)).toBe(width)
      const a = (await canvas.boundingBox())!
      const b = (await save.boundingBox())!
      expect(a.y + a.height <= b.y || a.x + a.width <= b.x).toBe(true)
    }
    await button(page, '版式').tap()
    const pending = page.waitForEvent('download')
    await save.tap()
    const png = await readFile(await (await pending).path())
    expect([png.readUInt32BE(16), png.readUInt32BE(20)]).toEqual([1800, 1800])
    await button(page, '雾白工作台').tap()
    await expect(button(page, '平面设计')).toHaveAttribute('aria-pressed', 'true')
    await expect(libraryButton(page, '6cm 亚克力挂件')).toHaveAttribute('aria-pressed', 'true')
  }
  finally {
    await page.close()
  }
})

test('the booth keeps print review accessible and returns to the flagged editor control', async ({ page }) => {
  await open(page)
  await button(page, '同人摊位').click()
  await button(page, '专注').click()
  await button(page, '导出').click()
  const options = page.locator('.export-popover')
  await expect(options.getByText('展示图 PNG')).toBeVisible()
  await options.getByText('印刷稿 PNG').click()
  const dialog = page.getByRole('dialog', { name: /印前检查/ })
  await expect(dialog.locator('.check-row')).toHaveCount(4)
  await dialog.locator('.check-row').first().click()
  await expect(button(page, '平面设计')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('.inspector')).toBeVisible()
  await expect(page.locator('.inspector :focus')).toHaveCount(1)
  await expect(button(page, '撤销')).toBeDisabled()
})

test('a local draft restores original pixels and styling only on request and can be deleted', async ({ page }) => {
  await open(page)
  const file = fileURLToPath(new URL('../src/assets/yun-good-alpha-compressed.png', import.meta.url))
  await page.getByLabel('选择本地图片').setInputFiles(file)
  await expect(page.locator('.artwork-row')).toContainText('yun-good-alpha-compressed.png')
  const rotation = page.getByLabel('旋转', { exact: true })
  await rotation.fill('45')
  await rotation.press('Enter')
  const original = await output(page, '印刷稿 PNG')
  await button(page, '互动试玩').click()
  await button(page, '晴空蓝').click()
  await button(page, '烫金').click()
  await page.getByLabel('选择烫印图层').setInputFiles(file)
  await expect(button(page, '移除图层')).toBeVisible()
  await page.getByLabel('视频标题').fill('本机限定')
  await button(page, '设置').click()
  await expect(page.getByText(/本机草稿 · 已保存在此浏览器/)).toBeVisible()
  await page.reload()
  await expect(button(page, '恢复草稿')).toBeVisible()
  await expect(page.getByLabel('视频标题')).not.toHaveValue('本机限定')
  await button(page, '暂不恢复').click()
  await button(page, '燕麦杏').click()
  await button(page, '设置').click()
  await button(page, '恢复上次草稿').click()
  await expect(page.getByLabel('视频标题')).toHaveValue('本机限定')
  await expect(button(page, '晴空蓝')).toHaveAttribute('aria-pressed', 'true')
  await expect(button(page, '移除图层')).toBeVisible()
  await button(page, '雾白工作台').click()
  await expect(rotation).toHaveValue('45')
  await expect(button(page, '撤销')).toBeDisabled()
  expect((await output(page, '印刷稿 PNG')).equals(original)).toBe(true)
  await button(page, '设置').click()
  await button(page, '删除本机草稿').click()
  await button(page, '确认删除').click()
  await expect(page.getByText(/本机草稿 · 编辑后自动保存/)).toBeVisible()
  await expect(button(page, '删除本机草稿')).toHaveCount(0)
  await page.reload()
  await expect(button(page, '导出')).toBeEnabled()
  await button(page, '设置').click()
  await expect(page.getByText(/本机草稿 · 编辑后自动保存/)).toBeVisible()
  await expect(button(page, '恢复草稿')).toHaveCount(0)
})

test('unavailable draft storage leaves editing and export available', async ({ page }) => {
  await page.addInitScript(() => Object.defineProperty(window, 'indexedDB', { value: undefined }))
  await open(page)
  await button(page, '设置').click()
  await expect(page.getByText('本机草稿 · 未能保存')).toBeVisible()
  await page.keyboard.press('Escape')
  const rotation = page.getByLabel('旋转', { exact: true })
  await rotation.fill('15')
  await rotation.press('Enter')
  await expect(button(page, '撤销')).toBeEnabled()
  expect((await output(page, '印刷稿 PNG')).length).toBeGreaterThan(1000)
})
