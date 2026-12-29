import type { Page } from '@playwright/test'
import { Buffer } from 'node:buffer'
import { readFile } from 'node:fs/promises'
import { expect, test } from '@playwright/test'

const exportLabel = '导出完整视频 · 6 秒'

function button(page: Page, name: string) {
  return page.getByRole('button', { name, exact: true })
}

function libraryButton(page: Page, name: string) {
  return page.locator('.library').getByRole('button', { name, exact: true })
}

async function pickTemplate(page: Page, familyName: string, templateName: string): Promise<void> {
  const lib = page.locator('.library')
  const pill = lib.getByRole('button', { name: templateName, exact: true })
  if (!await pill.isVisible())
    await lib.getByRole('button', { name: new RegExp(`^${familyName}`) }).click()
  await pill.click()
}

async function open(page: Page): Promise<void> {
  await page.goto('./')
  await expect(button(page, '导出')).toBeEnabled()
  await button(page, '互动试玩').click()
  await expect(button(page, exportLabel)).toBeEnabled()
}

async function image(page: Page): Promise<string> {
  return page.locator('.motion-frame canvas').evaluate(async (canvas: HTMLCanvasElement) => {
    await new Promise(requestAnimationFrame)
    await new Promise(requestAnimationFrame)
    const mini = document.createElement('canvas')
    mini.width = mini.height = 72
    mini.getContext('2d')!.drawImage(canvas, 0, 0, 72, 72)
    return mini.toDataURL()
  })
}

test('direct play distinguishes hand gestures from the linear movie timeline', async ({ page }) => {
  await open(page)
  const canvas = page.locator('.motion-frame canvas')
  const picker = page.getByRole('group', { name: '试玩动效' })
  await expect(picker.getByRole('button')).toHaveText(['揭贴纸', '拆包装', '撕卡片', '摇挂件', '摇摇乐'])
  await expect(picker.locator('svg')).toHaveCount(5)
  await expect(page.locator('.motion-template')).toContainText('58 mm 圆形吧唧')
  await expect(page.locator('.motion-hint')).toContainText('轻点播放')
  await expect(button(page, '撤销')).toBeHidden()
  const amount = page.getByRole('slider', { name: '互动进度' })
  await amount.fill('38')
  await expect(canvas).toHaveAttribute('aria-valuenow', '38')
  await canvas.click()
  await button(page, '暂停演示').click()
  const timeline = page.getByRole('slider', { name: '播放进度' })
  await timeline.fill('45')
  await expect(timeline).toHaveAttribute('aria-valuetext', '1.5 秒，共 6 秒')
  await timeline.press('ArrowRight')
  await expect(timeline).toHaveValue('46')
  await canvas.click()
  await expect.poll(async () => Number(await timeline.inputValue())).toBeGreaterThan(46)
  await timeline.fill('120')
  await expect(button(page, '播放演示')).toBeVisible()
  await expect(canvas).toHaveAttribute('aria-valuenow', '100')
  await timeline.press('End')
  await expect(timeline).toHaveValue('180')
  await expect(canvas).toHaveAttribute('aria-valuenow', '0')
  await button(page, '复位').click()
  await expect(amount).toHaveValue('0')
  await button(page, '摇挂件').click()
  await canvas.press('ArrowLeft')
  await expect(page.getByRole('slider', { name: '挂件摆幅' })).toHaveValue('-5')
  await button(page, '摇摇乐').click()
  await canvas.press('ArrowRight')
  await expect(page.getByRole('slider', { name: '摇摇乐摆幅' })).toHaveValue('5')
  await expect(button(page, exportLabel)).toBeEnabled()
  await expect(button(page, '撤销')).toBeHidden()
})

test('holding Space toggles playback once and Escape exits from the timeline', async ({ page }) => {
  await open(page)
  const canvas = page.locator('.motion-frame canvas')
  await canvas.focus()
  await page.keyboard.down('Space')
  await page.keyboard.down('Space')
  await page.keyboard.up('Space')
  await expect(button(page, '暂停演示')).toBeVisible()
  await canvas.press('Space')
  const timeline = page.getByRole('slider', { name: '播放进度' })
  await timeline.press('Escape')
  await expect(button(page, '互动试玩')).toBeFocused()
  await expect(canvas).toBeHidden()
})

test('cancelling a gesture restores the running demo', async ({ page }) => {
  await open(page)
  await button(page, '播放演示').click()
  const canvas = page.locator('.motion-frame canvas')
  await canvas.hover()
  await page.mouse.down()
  await expect(button(page, '播放演示')).toBeVisible()
  await canvas.dispatchEvent('pointercancel', { pointerId: 1 })
  await page.mouse.up()
  await expect(button(page, '暂停演示')).toBeVisible()
})

test('five reversible interactions preserve the booth, poster controls and print history', async ({ page }) => {
  await page.goto('./')
  await expect(button(page, '导出')).toBeEnabled()
  await button(page, '同人摊位').click()
  await button(page, '帆布包').click()
  await button(page, '方图 1:1').click()
  await page.getByLabel('展示图署名').fill('冬日摊位')
  await button(page, '互动试玩').click()
  await expect(page.getByLabel('视频署名')).toHaveValue('冬日摊位')
  const canvas = page.locator('.motion-frame canvas')
  for (const mode of ['揭贴纸', '拆包装', '撕卡片', '摇挂件', '摇摇乐']) {
    await button(page, mode).click()
    await expect(canvas).toHaveAttribute('aria-valuenow', '0')
    const before = await image(page)
    await canvas.press('End')
    await expect(canvas).toHaveAttribute('aria-valuenow', '100')
    expect(await image(page)).not.toBe(before)
    await button(page, '复位').click()
    expect(await image(page)).toBe(before)
  }
  await button(page, '全屏 9:16').click()
  await button(page, '晴空蓝').click()
  await button(page, '烫金').click()
  await button(page, '播放演示').click()
  await expect(canvas).not.toHaveAttribute('aria-valuenow', '0')
  await button(page, '暂停演示').click()
  await expect(button(page, '播放演示')).toBeVisible()
  await button(page, '专注').click()
  await expect(page.locator('.inspector')).toBeHidden()
  await page.keyboard.press('Escape')
  await page.keyboard.press('Escape')
  for (const label of ['帆布包', '方图 1:1', '晴空蓝', '烫金'])
    await expect(button(page, label)).toHaveAttribute('aria-pressed', 'true')
  await expect(button(page, '撤销')).toBeDisabled()
  await page.keyboard.press('Escape')
  await expect(button(page, '平面设计')).toHaveAttribute('aria-pressed', 'true')
  await expect(page.locator('.dimensions')).toContainText('965 × 965 px')
})

test('swing playback paints on consecutive animation frames', async ({ page }) => {
  await page.goto('./#motion/swing')
  await expect(button(page, exportLabel)).toBeEnabled()
  await button(page, '播放演示').click()
  const painted = await page.locator('.motion-frame canvas').evaluate(async (canvas: HTMLCanvasElement) => {
    const g = canvas.getContext('2d')!
    const original = g.drawImage
    let drew = false
    let count = 0
    g.drawImage = new Proxy(original, {
      apply(target, receiver, args) {
        drew = true
        return Reflect.apply(target, receiver, args)
      },
    })
    try {
      await new Promise(requestAnimationFrame)
      for (let i = 0; i < 16; i++) {
        drew = false
        await new Promise(requestAnimationFrame)
        if (drew)
          count++
      }
    }
    finally {
      g.drawImage = original
    }
    return count
  })
  // Count painted frames, not individual layers or elapsed time on the CI host.
  expect(painted).toBeGreaterThanOrEqual(14)
})

test('a flick carries the charm forward and a held drag releases under gravity', async ({ page }) => {
  await page.goto('./#motion/swing')
  await expect(button(page, exportLabel)).toBeEnabled()
  const canvas = page.locator('.motion-frame canvas')
  const rect = (await canvas.boundingBox())!
  const y = rect.y + rect.height * 0.52
  const x = rect.x + rect.width / 2
  const amount = async () => Number(await canvas.getAttribute('aria-valuenow'))
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x + rect.width * 0.08, y)
  await page.mouse.up()
  await expect.poll(amount, { intervals: [16] }).toBeGreaterThan(40)
  await page.mouse.down()
  const caught = await amount()
  await page.waitForTimeout(240)
  expect(await amount()).toBe(caught)
  await page.mouse.move(x + rect.width * 0.16, y)
  await page.waitForTimeout(260)
  const held = await amount()
  expect(held).toBeGreaterThan(caught)
  await page.mouse.up()
  await expect.poll(amount, { intervals: [30] }).toBeLessThan(-15)
  await page.mouse.down()
  await page.waitForTimeout(240)
  await page.mouse.up()
  await expect(button(page, '播放演示')).toBeVisible()
  await expect.poll(amount, { intervals: [30] }).toBeGreaterThan(5)
  await button(page, '复位').click()
  await expect(canvas).toHaveAttribute('aria-valuenow', '0')
})

test('the spring standee rebounds above a stationary base and resets cleanly', async ({ page }) => {
  await page.goto('./#motion/shaker')
  await expect(button(page, exportLabel)).toBeEnabled()
  const canvas = page.locator('.motion-frame canvas')
  await expect(canvas).toHaveAccessibleName(/拨动立牌/)
  const rect = (await canvas.boundingBox())!
  const initial = await image(page)
  const base = () => canvas.evaluate((c: HTMLCanvasElement) => {
    const sample = document.createElement('canvas')
    sample.width = 100
    sample.height = 12
    sample.getContext('2d')!.drawImage(c, 0, c.height * 0.78, c.width, c.height * 0.1, 0, 0, 100, 12)
    return sample.toDataURL()
  })
  const anchored = await base()
  const y = rect.y + rect.height * 0.39
  await page.mouse.move(rect.x + rect.width * 0.5, y)
  await page.mouse.down()
  await page.mouse.move(rect.x + rect.width * 0.7, y, { steps: 5 })
  expect(await image(page)).not.toBe(initial)
  expect(await base()).toBe(anchored)
  await page.mouse.up()
  await expect.poll(async () => Number(await canvas.getAttribute('aria-valuenow')), { intervals: [25] }).toBeLessThan(-15)
  await button(page, '复位').click()
  expect(await image(page)).toBe(initial)
})

test('orbiting the 3D standee preserves the pose and lets the user pull in depth', async ({ page }) => {
  await page.goto('./#motion/shaker')
  await expect(button(page, '拨动')).toHaveAttribute('aria-pressed', 'true')
  const canvas = page.locator('.motion-frame canvas')
  const rect = (await canvas.boundingBox())!
  const x = rect.x + rect.width / 2
  const y = rect.y + rect.height * 0.38
  const front = await image(page)
  await button(page, '转视角').click()
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x + rect.width * 0.22, y + rect.width * 0.18, { steps: 4 })
  await page.mouse.up()
  const side = await image(page)
  expect(side).not.toBe(front)
  await expect(canvas).toHaveAttribute('aria-valuetext', /水平 -8.°，俯仰 5.°/)
  await button(page, '拨动').click()
  await expect(canvas).toHaveAttribute('aria-valuenow', '0')
  await page.mouse.move(x, y)
  await page.mouse.down()
  await page.mouse.move(x, y + rect.width * 0.19, { steps: 4 })
  await expect(canvas).toHaveAttribute('aria-valuenow', /^8\d$/)
  await expect(page.getByRole('slider', { name: '摇摇乐摆幅' })).toHaveValue(/^8\d$/)
  expect(await image(page)).not.toBe(side)
  await page.mouse.up()
  await expect.poll(async () => (await image(page)) === side, { timeout: 8000 }).toBe(true)
  await button(page, '恢复初始视角').click()
  expect(await image(page)).toBe(front)
})

test('a browser without WebGL2 retains flat standee playback', async ({ page }) => {
  await page.addInitScript(() => {
    HTMLCanvasElement.prototype.getContext = new Proxy(HTMLCanvasElement.prototype.getContext, {
      apply: (target, canvas, args) => args[0] === 'webgl2' ? null : Reflect.apply(target, canvas, args),
    })
  })
  await page.goto('./#motion/shaker')
  await expect(button(page, exportLabel)).toBeEnabled()
  await expect(button(page, '转视角')).toBeHidden()
  const before = await image(page)
  await page.getByRole('slider', { name: '摇摇乐摆幅' }).fill('75')
  expect(await image(page)).not.toBe(before)
})

test('touch pulls start at either edge, with a two-stage opening and a bounded swing', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, isMobile: true, hasTouch: true, deviceScaleFactor: 2, viewport: { width: 390, height: 844 } })
  try {
    await open(page)
    const client = await page.context().newCDPSession(page)
    const canvas = page.locator('.motion-frame canvas')
    async function drag(x: number, y: number, dx: number, dy: number): Promise<void> {
      const rect = (await canvas.boundingBox())!
      const clock = Date.now() / 1000
      for (const step of [0, 0.3, 0.72, 1]) {
        await client.send('Input.dispatchTouchEvent', {
          type: step ? 'touchMove' : 'touchStart',
          touchPoints: [{ x: rect.x + rect.width * (x + dx * step), y: rect.y + rect.height * y + rect.width * dy * step }],
          timestamp: clock - 0.5 + step * 0.36,
        })
      }
      await client.send('Input.dispatchTouchEvent', { type: 'touchEnd', touchPoints: [], timestamp: clock })
    }
    await drag(0.29, 0.46, 0.18, 0)
    await expect(canvas).toHaveAttribute('aria-valuenow', /^3\d$/)
    const left = await image(page)
    await button(page, '复位').tap()
    await drag(0.71, 0.46, -0.18, 0)
    await expect(canvas).toHaveAttribute('aria-valuenow', /^3\d$/)
    expect(await image(page)).not.toBe(left)
    await button(page, '拆包装').tap()
    await drag(0.2, 0.13, 0.33, 0)
    await expect(canvas).toHaveAttribute('aria-valuenow', '58')
    await drag(0.45, 0.55, 0, 0.23)
    await expect(canvas).toHaveAttribute('aria-valuenow', '100')
    await button(page, '撕卡片').tap()
    await drag(0.84, 0.77, -0.52, 0.04)
    await expect(canvas).toHaveAttribute('aria-valuenow', '100')
    await button(page, '摇挂件').tap()
    await drag(0.5, 0.54, 0.19, 0)
    await expect(canvas).toHaveAttribute('aria-valuenow', /^-\d+/)
    await button(page, '复位').tap()
    await button(page, '版式').tap()
    await button(page, '全屏 9:16').tap()
    for (const [width, height] of [[320, 568], [568, 320], [812, 375], [844, 390], [390, 844], [768, 1024]]) {
      await page.setViewportSize({ width, height })
      const inset = width === 812 ? 58 : 0
      await client.send('Emulation.setSafeAreaInsetsOverride', { insets: { left: inset, right: inset, bottom: inset ? 21 : 0 } })
      const menu = button(page, '更多导出')
      await expect(menu).toBeInViewport({ ratio: 1 })
      const rect = (await menu.boundingBox())!
      expect(rect.x + rect.width).toBeLessThanOrEqual(width - inset)
      await expect(button(page, exportLabel)).toBeInViewport({ ratio: 1 })
      await expect(canvas).toBeInViewport({ ratio: 0.99 })
      await expect.poll(async () => (await canvas.boundingBox())!.height).toBeGreaterThan(120)
      await expect(button(page, '全屏 9:16')).toBeInViewport({ ratio: 1 })
      for (const label of ['揭贴纸', '拆包装', '撕卡片', '摇挂件', '摇摇乐']) {
        const choice = button(page, label)
        await expect(choice).toBeInViewport({ ratio: 1 })
        await choice.tap({ trial: true })
      }
    }
    await button(page, '版式').tap()
    await expect(button(page, '复位')).toBeInViewport({ ratio: 1 })
    await canvas.tap()
    await button(page, '暂停演示').tap()
    const timeline = page.getByRole('slider', { name: '播放进度' })
    await timeline.fill('63')
    await page.setViewportSize({ width: 390, height: 844 })
    await expect(timeline).toHaveValue('63')
    await expect(button(page, '摇挂件')).toHaveAttribute('aria-pressed', 'true')
  }
  finally {
    await page.close()
  }
})

test('one click saves a decodable full motion video of the local art without the UI or demo metadata', async ({ page }) => {
  await open(page)
  const source = await page.evaluate(() => {
    const canvas = document.createElement('canvas')
    canvas.width = canvas.height = 512
    const ctx = canvas.getContext('2d')!
    ctx.fillStyle = '#d22512'
    ctx.fillRect(60, 95, 378, 342)
    return canvas.toDataURL().split(',')[1]!
  })
  await page.getByLabel('选择本地图片').setInputFiles({
    name: 'private-unpublished-design.png',
    mimeType: 'image/png',
    buffer: Buffer.from(source, 'base64'),
  })
  await expect(page.getByLabel('视频标题')).toHaveValue('')
  await expect(page.getByLabel('视频署名')).toHaveValue('')
  await button(page, '方图 1:1').click()
  const canvas = page.locator('.motion-frame canvas')
  await canvas.press('End')
  const before = await image(page)
  const pending = page.waitForEvent('download', { timeout: 75_000 })
  await button(page, exportLabel).click()
  const file = await pending
  expect(file.suggestedFilename()).toMatch(/^badge_58_circle-peel-square\.(mp4|webm)$/)
  const bytes = await readFile(await file.path())
  expect(bytes.includes('Ai_Floverse')).toBe(false)
  expect(bytes.includes('private-unpublished')).toBe(false)
  const mp4 = file.suggestedFilename().endsWith('.mp4')
  if (mp4)
    expect(bytes.toString('ascii', 4, 8)).toBe('ftyp')
  else
    expect(bytes.readUInt32BE(0)).toBe(0x1A45DFA3)
  const result = await page.evaluate(async ({ data, type }) => {
    const video = document.createElement('video')
    video.muted = true
    video.playsInline = true
    await new Promise<void>((resolve, reject) => {
      video.onloadeddata = () => resolve()
      video.onerror = () => reject(new Error('Unable to decode exported video'))
      video.src = `data:video/${type};base64,${data}`
    })
    const g = document.createElement('canvas').getContext('2d', { willReadFrequently: true })!
    g.canvas.width = g.canvas.height = 80
    async function redPixels(time: number): Promise<number> {
      // loadeddata can precede the first composited frame in headless Chromium.
      await new Promise<void>((resolve) => {
        video.onseeked = () => resolve()
        video.currentTime = time
      })
      g.drawImage(video, 0, 0, 80, 80)
      const pixels = g.getImageData(0, 0, 80, 80).data
      let n = 0
      for (let i = 0; i < pixels.length; i += 4) {
        if (pixels[i]! > 145 && pixels[i + 1]! < 95 && pixels[i + 2]! < 90)
          n++
      }
      return n
    }
    return {
      flat: await redPixels(0.1),
      curled: await redPixels(2),
      duration: video.duration,
      width: video.videoWidth,
      height: video.videoHeight,
    }
  }, { data: bytes.toString('base64'), type: mp4 ? 'mp4' : 'webm' })
  expect([result.width, result.height]).toEqual([1080, 1080])
  expect(result.duration).toBeCloseTo(6, 1)
  expect(result.flat).toBeGreaterThan(260)
  expect(result.curled).toBeLessThan(result.flat * 0.8)
  await expect(button(page, '再次保存')).toBeVisible()
  expect(await image(page)).toBe(before)
  await page.setViewportSize({ width: 320, height: 568 })
  await button(page, '版式').click()
  const saved = button(page, '再次保存')
  await expect(saved).toBeInViewport({ ratio: 1 })
  const rect = (await canvas.boundingBox())!
  expect((await saved.boundingBox())!.y).toBeGreaterThan(rect.y + rect.height)
  await button(page, '关闭视频提示').click()
  await expect(button(page, exportLabel)).toBeVisible()
  await expect(button(page, '撤销')).toBeHidden()
  await button(page, '雾白工作台').click()
  await expect(button(page, '撤销')).toBeDisabled()
})

test('cancel, missing encoders and preflight leave the working design accessible', async ({ page }) => {
  await open(page)
  let downloads = 0
  page.on('download', () => downloads++)
  await button(page, '更多导出').click()
  await page.getByText('动态展示视频', { exact: true }).click()
  await button(page, '取消导出').click()
  await expect(button(page, exportLabel)).toBeEnabled()
  await page.evaluate(() => {
    Object.defineProperty(window, 'VideoEncoder', { value: undefined })
    Object.defineProperty(window, 'MediaRecorder', { value: undefined })
  })
  await button(page, exportLabel).click()
  await expect(page.getByRole('alert')).toContainText('当前浏览器无法导出视频')
  await button(page, '关闭提示').click()
  await button(page, '更多导出').click()
  await page.getByText('印刷稿 PNG', { exact: true }).click()
  const dialog = page.getByRole('dialog', { name: /印前检查/ })
  await expect(dialog.locator('.check-row')).toHaveCount(4)
  await dialog.locator('.check-row').first().click()
  await expect(button(page, '平面设计')).toHaveAttribute('aria-pressed', 'true')
  await expect(button(page, '撤销')).toBeDisabled()
  expect(downloads).toBe(0)
})

test('demo links load just the selected player and an offset opaque source retains its template contour', async ({ page }) => {
  const requests: string[] = []
  page.on('request', (request) => {
    if (request.resourceType() === 'script')
      requests.push(request.url())
  })
  await page.goto('./#motion/tear')
  await expect(button(page, '撕卡片')).toHaveAttribute('aria-pressed', 'true')
  await expect(button(page, exportLabel)).toBeEnabled()
  await pickTemplate(page, '异形吧唧', '57×52mm 心形吧唧')
  await expect(page.locator('.motion-template')).toContainText('57×52 mm 心形吧唧')
  await button(page, '烫银').click()
  const heart = await image(page)
  await button(page, '按模板').click()
  expect(await image(page)).toEqual(heart)
  await button(page, '亚克力').click()
  await pickTemplate(page, '亚克力钥匙扣 / 挂件', '6cm 亚克力挂件')
  await button(page, '摇挂件').click()
  const charm = await image(page)
  expect(charm).not.toEqual(heart)
  expect(new URL(page.url()).hash).toBe('#motion/swing')
  await page.goto('./#motion/open')
  await expect(button(page, '拆包装')).toHaveAttribute('aria-pressed', 'true')
  await button(page, '撤销').click()
  await expect(libraryButton(page, '57×52mm 心形吧唧')).toHaveAttribute('aria-pressed', 'true')
  expect(requests.some(url => /mediabunny|\/video[-.]/.test(url))).toBe(false)
})

test('reduced motion stops a manual fling, and a new image cancels an active compatibility recording', async ({ page }) => {
  await page.emulateMedia({ reducedMotion: 'reduce' })
  await page.addInitScript(() => Object.defineProperty(window, 'VideoEncoder', { value: undefined }))
  await open(page)
  await button(page, '摇挂件').click()
  const canvas = page.locator('.motion-frame canvas')
  const rect = (await canvas.boundingBox())!
  const y = rect.y + rect.height * 0.54
  await page.mouse.move(rect.x + rect.width * 0.5, y)
  await page.mouse.down()
  await page.mouse.move(rect.x + rect.width * 0.68, y, { steps: 5 })
  await page.mouse.up()
  await expect(canvas).toHaveAttribute('aria-valuenow', /^7\d$/)
  expect(await image(page)).toBe(await image(page))
  let downloads = 0
  page.on('download', () => downloads++)
  await button(page, exportLabel).click()
  const bar = page.getByRole('progressbar')
  await expect(bar).toBeVisible()
  await expect.poll(() => bar.evaluate((el: HTMLProgressElement) => el.value)).toBeGreaterThan(0)
  const data = await page.evaluate(() => document.createElement('canvas').toDataURL())
  await page.getByLabel('选择本地图片').setInputFiles({
    name: 'new.png',
    mimeType: 'image/png',
    buffer: Buffer.from(data.split(',')[1]!, 'base64'),
  })
  await expect(page.getByLabel('视频标题')).toHaveValue('')
  await expect(button(page, exportLabel)).toBeEnabled()
  await expect(canvas).toHaveAttribute('aria-valuenow', '0')
  await expect(button(page, '再次保存')).toHaveCount(0)
  await expect(page.getByRole('alert')).toHaveCount(0)
  expect(downloads).toBe(0)
})

test('phone immersive play enlarges the same canvas and preserves the camera across rotation', async ({ browser, baseURL }) => {
  const page = await browser.newPage({ baseURL, isMobile: true, hasTouch: true, viewport: { width: 375, height: 667 } })
  try {
    await page.goto('./#motion/shaker')
    const canvas = page.locator('.motion-frame canvas')
    await button(page, '转视角').tap()
    await canvas.press('ArrowRight')
    const angle = await canvas.getAttribute('aria-valuetext')
    const before = (await canvas.boundingBox())!
    await button(page, '专注').tap()
    await expect(page.locator('.topbar')).toBeHidden()
    expect((await canvas.boundingBox())!.height).toBeGreaterThan(before.height * 1.6)
    await expect(button(page, '播放演示')).toBeInViewport()
    for (const [width, height] of [[568, 320], [320, 568], [390, 844]]) {
      await page.setViewportSize({ width, height })
      for (const label of ['拨动', '转视角', '恢复初始视角', '退出专注']) {
        const target = button(page, label)
        await target.tap({ trial: true })
        const rect = (await target.boundingBox())!
        expect(Math.min(rect.width, rect.height)).toBeGreaterThanOrEqual(44)
      }
    }
    await button(page, '退出专注').tap()
    await expect(canvas).toHaveAttribute('aria-valuetext', angle!)
    await expect(button(page, exportLabel)).toBeVisible()
  }
  finally {
    await page.close()
  }
})
