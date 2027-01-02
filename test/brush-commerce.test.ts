import type { BrushMarketplaceEntry } from '@saier/core'
import { createBrushPackage, filterMarketplaceEntries } from '@saier/core'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createOpenSourceBrushMarketplaceProvider } from '../site/app/utils/brushMarketplace'

function makeEntry(slug: string, name: string, extra: Partial<BrushMarketplaceEntry> = {}): BrushMarketplaceEntry {
  const preset = {
    id: slug,
    name,
    engine: 'simple' as const,
    tipId: 'round',
    size: 12,
    spacing: 0.1,
    opacity: 1,
    hardness: 0.9,
    flow: 1,
    pressureCurve: 'linear' as const,
    smoothing: 0,
    custom: true,
    license: 'CC0-1.0' as const,
    author: { name: 'Official Artist' },
  }
  const pkg = createBrushPackage([preset], { name, license: 'CC0-1.0', author: { name: 'Official Artist' } })
  return {
    slug,
    name,
    description: `${name} description`,
    category: 'painting',
    tags: [],
    author: { name: 'Official Artist' },
    license: 'CC0-1.0',
    downloads: 0,
    likes: 0,
    createdAt: 1,
    updatedAt: 1,
    package: pkg,
    ...extra,
  }
}

describe('brush commerce (client contracts)', () => {
  afterEach(() => {
    vi.unstubAllGlobals()
  })

  it('filters paid entries separately from free open-source entries', () => {
    const free = makeEntry('free-pen', 'Free Pen')
    const sample = makeEntry('sample-oil', 'Sample Oil', { distribution: 'sample', fullPackUrl: 'https://booth.pm/en/items/123' })
    const paid = makeEntry('paid-oil', 'Paid Oil', { saleMode: 'paid', priceCoins: 20, owned: false })
    const all = [free, sample, paid]

    expect(filterMarketplaceEntries(all, { distribution: 'paid' }).map(e => e.slug)).toEqual(['paid-oil'])
    expect(filterMarketplaceEntries(all, { distribution: 'free' }).map(e => e.slug)).toEqual(['free-pen'])
    expect(filterMarketplaceEntries(all, { distribution: 'sample' }).map(e => e.slug)).toEqual(['sample-oil'])
  })

  it('handles 402 deficit, purchase success, paid download verification, and my_purchases', async () => {
    const paid = makeEntry('paid-oil', 'Paid Oil', { saleMode: 'paid', priceCoins: 20, owned: false })
    const fullPkg = makeEntry('paid-oil-full', 'Paid Oil Full').package
    const fetchMock = vi.fn(async (_url: unknown, init?: RequestInit) => {
      const body = JSON.parse(String(init?.body ?? '{}'))
      if (body.action === 'purchase' && body.idempotencyKey === 'poor') {
        return new Response(JSON.stringify({
          code: 'insufficient_coins',
          requiredCoins: 20,
          balance: 5,
          deficitCoins: 15,
        }), { status: 402, headers: { 'Content-Type': 'application/json' } })
      }
      if (body.action === 'purchase') {
        return new Response(JSON.stringify({
          ok: true,
          orderId: 'ord-1',
          slug: 'paid-oil',
          purchasedRevision: 1,
          priceCoins: 20,
          balance: 80,
        }), { status: 200, headers: { 'Content-Type': 'application/json' } })
      }
      if (body.action === 'download') {
        return new Response(JSON.stringify({
          slug: 'paid-oil',
          revision: 1,
          package: fullPkg,
        }), { status: 200, headers: { 'Content-Type': 'application/json' } })
      }
      if (body.action === 'my_purchases') {
        return new Response(JSON.stringify({
          purchases: [{
            slug: 'paid-oil',
            orderId: 'ord-1',
            purchasedRevision: 1,
            grantedAt: '2027-01-02T11:00:00Z',
            metadata: { name: 'Paid Oil' },
            listingAvailable: true,
          }],
        }), { status: 200, headers: { 'Content-Type': 'application/json' } })
      }
      return new Response('{}', { status: 400 })
    })
    vi.stubGlobal('fetch', fetchMock)

    const provider = createOpenSourceBrushMarketplaceProvider({
      uid: () => 'u-1',
      token: async () => 'tok-1',
    })

    const deficit = await provider.purchaseEntry!(paid, { idempotencyKey: 'poor' })
    expect(deficit).toEqual({
      ok: false,
      code: 'insufficient_coins',
      requiredCoins: 20,
      balance: 5,
      deficitCoins: 15,
    })

    const bought = await provider.purchaseEntry!(paid, { idempotencyKey: 'rich' })
    expect(bought).toMatchObject({ ok: true, orderId: 'ord-1', priceCoins: 20, balance: 80 })

    const downloaded = await provider.downloadPaidPackage!('paid-oil')
    expect(downloaded.presets[0]?.name).toBe('Paid Oil Full')

    const mine = await provider.listMyPurchases!()
    expect(mine).toHaveLength(1)
    expect(mine[0]?.slug).toBe('paid-oil')
  })
})
