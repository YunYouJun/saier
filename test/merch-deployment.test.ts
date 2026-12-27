import { expect, it } from 'vitest'
import { pwa } from '../site/app/config/pwa'

it('leaves workshop navigations to its static entry instead of the painter app shell', () => {
  expect(pwa.generateSW?.globIgnores).toContain('merch/**')
  const bypass = (url: string) => pwa.generateSW?.navigateFallbackDenylist?.some(pattern => pattern.test(url))
  for (const url of ['/merch', '/merch/', '/merch?from=studio', '/merch/index.html'])
    expect(bypass(url)).toBe(true)
  for (const url of ['/', '/shodo', '/merchandise'])
    expect(bypass(url)).toBe(false)
})
