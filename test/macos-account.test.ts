import { existsSync, readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'
import { pwa } from '../site/app/config/pwa'

function read(path: string) {
  return readFileSync(new URL(`../${path}`, import.meta.url), 'utf8')
}

interface Rule {
  source: string
  headers: { key: string, value: string }[]
}

function headers(path: string) {
  const rules: Rule[] = JSON.parse(read('edgeone.json')).headers
  const rule = rules.find(r => r.source === path)
  return Object.fromEntries((rule?.headers ?? []).map(h => [h.key.toLowerCase(), h.value]))
}

describe('native macOS sign-in on the public site', () => {
  it('associates only the native bundle with the HTTPS callback host', () => {
    const path = '/.well-known/apple-app-site-association'
    expect(JSON.parse(read(`site/public${path}`)).webcredentials.apps).toEqual(['QT792GAY4C.fun.yunle.saier.native'])
    expect(headers(path)['content-type']).toBe('application/json')
  })

  it('keeps authorization responses out of the SPA on a single callback without breaking web sign-in', () => {
    const denied = (path: string) => pwa.generateSW?.navigateFallbackDenylist?.some(pattern => pattern.test(path))
    expect(denied('/auth/callback')).toBe(false)
    expect(denied('/auth/storage/callback')).toBe(false)

    const callback = '/auth/macos/callback'
    expect(denied(`${callback}?code=test&state=test`)).toBe(true)
    expect(existsSync(new URL('../site/public/auth/macos/storage/callback', import.meta.url))).toBe(false)

    const html = read(`site/public${callback}`)
    expect(html).not.toMatch(/<(?:script|img|link|iframe|form|base)\b/i)
    expect(html).toContain('name="referrer" content="no-referrer"')
    expect(headers(callback)).toMatchObject({
      'cache-control': 'no-store',
      'referrer-policy': 'no-referrer',
      'content-security-policy': expect.stringContaining('default-src \'none\''),
    })
  })
})
