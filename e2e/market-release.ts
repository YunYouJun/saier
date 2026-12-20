import type { Page } from '@playwright/test'
import { resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'
import { chromium, expect } from '@playwright/test'
import { signedInYunlefunSitePage } from './fixtures/yunlefun-browser-session.ts'

const origin = 'https://saier.yunle.fun'
const api = 'https://api.yunle.fun/v1/storage/brush-market'
function log(...values: unknown[]): void {
  process.stdout.write(`${values.join(' ')}\n`)
}

async function main(): Promise<void> {
  const [, , mode, runId, target] = process.argv
  if (!mode || !['publish', 'update', 'reader', 'owner-install', 'remove', 'absent'].includes(mode)
    || !runId || !/^\d{8}-[a-z0-9]{4,16}$/.test(runId) || !['--live', '--candidate'].includes(target ?? '')) {
    throw new Error('Expected action, unique YYYYMMDD-runid and --live or --candidate')
  }

  const username = process.env.YUNLEFUN_TEST_ACCOUNT_USERNAME!
  const password = process.env.YUNLEFUN_TEST_ACCOUNT_PASSWORD!
  delete process.env.YUNLEFUN_TEST_ACCOUNT_USERNAME
  delete process.env.YUNLEFUN_TEST_ACCOUNT_PASSWORD
  if (!username || !password || process.env.YUNLEFUN_TEST_ACCOUNT_ENVIRONMENT !== 'production')
    throw new Error('Managed test account required')
  const browser = await chromium.launch({ channel: 'chrome', headless: true })
  let step = 'login'
  try {
    const context = await browser.newContext({ locale: 'zh-CN', serviceWorkers: 'block', viewport: { width: 1500, height: 950 } })
    context.setDefaultTimeout(12000)
    const page = await signedInYunlefunSitePage(context, { username, password }, { siteUrl: origin, waitForPainter: false })
    log('login OK')
    step = 'load build'
    const dir = fileURLToPath(new URL('../site/.output/public/', import.meta.url))
    if (target === '--candidate') {
      await context.route(`${origin}/**`, async (route) => {
        const { pathname } = new URL(route.request().url())
        if (pathname === '/' || pathname.startsWith('/_nuxt/'))
          return route.fulfill({ path: resolve(dir, pathname === '/' ? 'index.html' : pathname.slice(1)) })
        await route.continue()
      })
    }
    await page.goto(origin)
    step = mode
    await marketAction(page, mode, runId)
    log(mode, 'OK')
  }
  catch (error) {
    console.error('failed at', step, error instanceof Error ? error.name : 'error')
    process.exitCode = 1
  }
  finally {
    await browser.close()
  }
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  void main().catch(() => {
    console.error('Market acceptance could not start. Check arguments and managed account configuration.')
    process.exitCode = 1
  })
}

/** Drive the real UI. Observe its own responses instead of fetching the catalog again. */
export async function marketAction(page: Page, mode: string, runId: string, revision?: number): Promise<void> {
  const marker = `Saier QA ${runId}`
  await page.locator('.site-account-button--signed-in').waitFor()
  const card = page.locator('.brush-market__card').filter({ has: page.getByText(marker, { exact: true }) })
  const status = page.locator('.brush-market__status')
  const button = (name: string) => page.getByRole('button', { name, exact: true })

  async function submit(action: string, click: () => Promise<void>): Promise<void> {
    const [response] = await Promise.all([
      page.waitForResponse(r => r.url() === api && r.request().method() === 'POST' && r.request().postDataJSON().action === action),
      click(),
    ])
    expect(response.status()).toBe(200)
    if (action !== 'install') {
      await expect(status.locator('button').last()).toBeEnabled({ timeout: 20000 })
      await expect(status.locator('[role=alert], [role=status]')).toHaveCount(0)
    }
  }

  async function open(): Promise<void> {
    await submit('list', () => button('笔刷市场').click())
    await expect(page.getByLabel('浏览范围')).toBeVisible()
  }

  if (mode === 'publish' || mode === 'update') {
    if (mode === 'update' && await card.isVisible()) {
      await page.getByRole('tab', { name: '上传与分享' }).click()
    }
    else {
      await button('笔刷工作室').click()
      await page.getByRole('tab', { name: '信息与分享' }).click()
      await page.getByRole('textbox', { name: '笔刷名称' }).fill(marker)
      await submit('list', () => button('发布到笔刷广场').click())
    }
    if (mode === 'update') {
      const update = page.getByLabel('发布方式')
      await update.selectOption({ label: `更新 ${marker} · v1` })
      await page.locator('.brush-market__upload textarea').fill('Saier marketplace revision check')
    }
    await submit('publish', () => page.locator('.brush-market__upload-actions button').first().click())
    await expect(card.getByText('撤下')).toBeVisible()
    await expect(card).toContainText(mode === 'publish' ? '· v1' : '· v2')
    return
  }

  if (mode !== 'remove' || !await card.isVisible())
    await open()
  if (mode === 'absent') {
    await expect(card).toHaveCount(0)
    return
  }

  await expect(card).toHaveCount(1)
  const remove = card.getByText('撤下', { exact: true })
  if (revision)
    await expect(card).toContainText(`· v${revision}`)
  if (mode === 'remove') {
    await expect(remove).toBeVisible()
    page.once('dialog', d => d.type() === 'confirm' && d.message().includes(`「${marker}」`) ? d.accept() : d.dismiss())
    await submit('remove', () => remove.click())
    await expect(card).toHaveCount(0)
    return
  }

  await expect(remove).toHaveCount(mode === 'owner-install' ? 1 : 0)
  const like = card.locator('[aria-pressed]').first()
  if (revision !== 2) {
    await submit('save', () => card.getByText('收藏', { exact: true }).click())
    await expect(card.getByText('已收藏', { exact: true })).toBeVisible()
    await submit('like', () => like.click())
  }
  else {
    await expect(card).toContainText('Saier marketplace revision check')
  }
  await expect(like).toHaveAttribute('aria-pressed', 'true')
  await expect(card).toContainText('已收藏')
  await submit('install', () => card.getByText('一键安装', { exact: true }).click())
  await expect(page.getByRole('option', { name: marker, exact: true, selected: true })).toBeVisible()
  if (!revision) {
    await open()
    await expect(card).toContainText('已安装')
    await expect(card).toContainText('已收藏')
  }
}
