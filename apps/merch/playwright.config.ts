import process from 'node:process'
import { defineConfig } from '@playwright/test'

const baseURL = process.env.SAIER_MERCH_E2E_URL || 'http://127.0.0.1:5176/'

export default defineConfig({
  testDir: './e2e',
  testMatch: '**/*.pw.ts',
  reporter: 'list',
  workers: 1,
  timeout: 90_000,
  expect: { timeout: 15_000 },
  use: {
    baseURL,
    viewport: { width: 1280, height: 820 },
    launchOptions: { args: ['--enable-unsafe-swiftshader'] },
  },
  webServer: process.env.SAIER_MERCH_E2E_URL
    ? undefined
    : {
        command: 'pnpm dev --host 127.0.0.1 --strictPort',
        url: baseURL,
        reuseExistingServer: !process.env.CI,
        timeout: 120_000,
      },
})
