import { resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'
import { chromium, expect } from '@playwright/test'
import { signedInYunlefunSitePage } from './fixtures/yunlefun-browser-session'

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
  const marker = `Saier QA ${runId}`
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
    page.on('response', (r) => {
      if (r.url() === api && r.request().method() === 'POST')
        log('market', r.request().postDataJSON().action, r.status())
    })
    await page.goto(origin)
    await page.locator('.site-account-button--signed-in').waitFor()
    const card = page.locator('.brush-market__card').filter({ has: page.getByText(marker, { exact: true }) })
    const open = async () => {
      const listed = page.waitForResponse(r => r.url() === api && r.request().method() === 'POST' && r.request().postDataJSON().action === 'list')
      await page.getByRole('button', { name: '笔刷市场', exact: true }).click()
      expect((await listed).status()).toBe(200)
      await page.locator('.brush-market__card').first().waitFor()
    }
    if (mode === 'publish' || mode === 'update') {
      step = 'studio'
      await page.getByRole('button', { name: '笔刷工作室', exact: true }).click()
      await page.locator('.brush-studio__tab').last().click()
      await page.locator('.brush-studio__pane input[type=text]').first().fill(marker)
      await page.locator('.brush-studio__share-actions .brush-studio__btn--accent').click()
      step = mode
      if (mode === 'update') {
        const update = page.getByLabel('发布方式')
        const option = update.locator('option').filter({ hasText: marker })
        await update.selectOption({ label: (await option.textContent())!.trim() })
        await page.locator('.brush-market__upload textarea').fill('Saier marketplace revision check')
      }
      await page.locator('.brush-market__upload-actions button').first().click()
      await card.waitFor()
      if (mode === 'update')
        await expect(card).toContainText('Saier marketplace revision check')
      log('confirmed published and read back')
    }
    else {
      step = 'browse'
      await open()
      if (mode === 'absent') {
        await expect(card).toHaveCount(0)
        log('withdrawal confirmed')
      }
      else {
        await card.waitFor()
        if (mode === 'reader' || mode === 'owner-install') {
          step = 'reader'
          await expect(card.getByText('撤下')).toHaveCount(mode === 'reader' ? 0 : 1)
          await card.getByText('收藏', { exact: true }).click()
          await card.getByText('已收藏', { exact: true }).waitFor()
          await card.locator('[aria-pressed]').first().click()
          await expect(card.locator('[aria-pressed]').first()).toHaveAttribute('aria-pressed', 'true')
          const done = page.waitForResponse(r => r.url() === api && r.request().method() === 'POST' && r.request().postDataJSON()?.action === 'install')
          await card.getByText('一键安装', { exact: true }).click()
          expect((await done).status()).toBe(200)
          await open()
          await expect(card).toContainText('已安装')
          await expect(card).toContainText('已收藏')
          log('install and saved state confirmed')
        }
        if (mode === 'remove') {
          step = 'remove'
          page.once('dialog', d => d.type() === 'confirm' && d.message().includes(marker) ? d.accept() : d.dismiss())
          await card.getByText('撤下').click()
          await expect(card).toHaveCount(0)
          log('removed')
        }
      }
    }
  }
  catch (error) {
    console.error('failed at', step, error instanceof Error ? error.name : 'error')
    process.exitCode = 1
  }
  finally {
    await browser.close()
  }
}

void main().catch(() => {
  console.error('Market acceptance could not start. Check arguments and managed account configuration.')
  process.exitCode = 1
})
