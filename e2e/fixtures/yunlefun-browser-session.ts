import type { BrowserContext, Page } from '@playwright/test'
import { expect } from '@playwright/test'

export interface YunlefunTestCredentials {
  password: string
  username: string
}

export interface SignedInYunlefunPageOptions {
  siteUrl: string
  waitForPainter?: boolean
}

export async function signedInYunlefunSitePage(
  context: BrowserContext,
  credentials: YunlefunTestCredentials,
  options: SignedInYunlefunPageOptions,
): Promise<Page> {
  const page = await context.newPage()
  const siteOrigin = new URL(options.siteUrl).origin
  await page.goto(`${options.siteUrl}/`)
  if (options.waitForPainter !== false)
    await waitForPainterReady(page)

  const signedInIndicator = page.locator('.site-account-button--signed-in')
  if (!await signedInIndicator.isVisible().catch(() => false)) {
    const signInButton = page.locator('button.site-account-button')
    await expect(signInButton).toBeVisible({ timeout: 30_000 })
    await signInButton.click()

    const usernameInput = page.locator('input[name="identifier"], input[name="username"], input[autocomplete="username"], input[type="email"], input[type="text"]').first()
    const passwordInput = page.locator('input[type="password"]').first()

    await Promise.race([
      signedInIndicator.waitFor({ state: 'visible', timeout: 30_000 }),
      passwordInput.waitFor({ state: 'visible', timeout: 30_000 }),
    ])

    if (!await signedInIndicator.isVisible().catch(() => false)) {
      await expect(usernameInput).toBeVisible({ timeout: 30_000 })
      if (siteOrigin === 'https://saier.yunle.fun')
        await expect(page).toHaveURL(/^https:\/\/auth\.yunle\.fun\/login(?:\?|$)/)
      await usernameInput.fill(credentials.username)
      await passwordInput.fill(credentials.password)
      await page.locator('button[type="submit"]').first().click()

      await page.waitForURL(url => url.origin === siteOrigin, { timeout: 30_000 })
    }
  }

  await expect(signedInIndicator).toBeVisible({ timeout: 30_000 })
  if (options.waitForPainter !== false)
    await waitForPainterReady(page)

  return page
}

export async function waitForPainterReady(page: Page): Promise<void> {
  await expect
    .poll(
      () => page.evaluate(() => {
        const record = globalThis as Record<string, unknown>
        const app = record.__PIXI_APP__ && typeof record.__PIXI_APP__ === 'object'
          ? record.__PIXI_APP__ as Record<string, unknown>
          : undefined
        const canvas = document.querySelector<HTMLCanvasElement>('.site-painter canvas')
        return Boolean(app?.renderer || (canvas && canvas.width > 0 && canvas.height > 0))
      }),
      { timeout: 30_000, message: 'site: Pixi app.renderer should exist before cloud room interaction' },
    )
    .toBe(true)
}
