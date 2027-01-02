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

  it('wires my_orders, creator_dashboard, refund, and set_review_status actions', async () => {
    const calls: Array<Record<string, unknown>> = []
    vi.stubGlobal('fetch', vi.fn(async (_url: unknown, init?: RequestInit) => {
      const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>
      calls.push(body)
      if (body.action === 'my_orders') {
        return Response.json({
          orders: [{
            orderId: 'ord-1',
            slug: 'paid-oil',
            revision: 1,
            priceCoins: 40,
            status: 'paid',
            createdAt: '2027-01-02T10:00:00Z',
            paidAt: '2027-01-02T10:00:05Z',
            firstDownloadedAt: null,
            refundable: true,
          }],
        })
      }
      if (body.action === 'creator_dashboard') {
        return Response.json({
          summary: {
            totalGrossCoins: 40,
            totalFeeCoins: 6,
            totalNetCoins: 34,
            frozenCoins: 34,
            settleableCoins: 0,
            settledCoins: 0,
            availablePayoutCoins: 0,
          },
          orders: [],
          ledger: [{
            entryId: 'led-1',
            orderId: 'ord-1',
            kind: 'sale',
            amountCoins: 34,
            settleAfter: '2027-01-09T10:00:05Z',
            note: 'brush_sale',
            createdAt: '2027-01-02T10:00:05Z',
          }],
        })
      }
      if (body.action === 'refund') {
        return Response.json({
          ok: true,
          orderId: 'ord-1',
          slug: 'paid-oil',
          refundedCoins: 40,
          status: 'refunded',
          balance: 100,
        })
      }
      if (body.action === 'set_review_status')
        return Response.json({ ok: true })
      return new Response('{}', { status: 400 })
    }))

    const provider = createOpenSourceBrushMarketplaceProvider({
      uid: () => 'u-1',
      token: async () => 'tok-1',
    })

    const orders = await provider.listMyOrders!()
    expect(orders).toHaveLength(1)
    expect(orders[0]).toMatchObject({ orderId: 'ord-1', refundable: true })

    const dash = await provider.getCreatorDashboard!()
    expect(dash.summary).toMatchObject({ totalGrossCoins: 40, totalNetCoins: 34, frozenCoins: 34 })

    const refund = await provider.requestRefund!('ord-1', 'duplicate')
    expect(refund).toMatchObject({ ok: true, refundedCoins: 40, status: 'refunded' })

    await provider.setReviewStatus!('paid-oil', 'suspended', 'policy')
    expect(calls.map(c => c.action)).toEqual(['my_orders', 'creator_dashboard', 'refund', 'set_review_status'])
  })

  it('preserves refund_pending, retryRefund, downloadState, and payoutRef fields from api', async () => {
    vi.stubGlobal('fetch', vi.fn(async (_url: unknown, init?: RequestInit) => {
      const body = JSON.parse(String(init?.body ?? '{}')) as Record<string, unknown>
      if (body.action === 'my_orders') {
        return Response.json({
          orders: [{
            orderId: 'ord-2',
            slug: 'ink-full',
            revision: 2,
            priceCoins: 30,
            status: 'refund_pending',
            createdAt: '2027-01-02T10:00:00Z',
            paidAt: '2027-01-02T10:00:05Z',
            firstDownloadedAt: null,
            downloadState: 'legacy_unknown',
            retryRefund: true,
            refundable: true,
          }],
        })
      }
      if (body.action === 'creator_dashboard') {
        return Response.json({
          summary: {
            totalGrossCoins: 30,
            totalFeeCoins: 5,
            totalNetCoins: 25,
            frozenCoins: 0,
            settleableCoins: 5,
            settledCoins: 20,
            availablePayoutCoins: 5,
          },
          orders: [],
          ledger: [{
            entryId: 'led-2',
            orderId: null,
            kind: 'payout',
            amountCoins: -20,
            settleAfter: '2027-01-02T12:00:00Z',
            payoutRef: 'pay-2027-01',
            note: 'january',
            createdAt: '2027-01-02T12:00:00Z',
          }],
        })
      }
      return new Response('{}', { status: 400 })
    }))

    const provider = createOpenSourceBrushMarketplaceProvider({
      uid: () => 'u-1',
      token: async () => 'tok-1',
    })

    const orders = await provider.listMyOrders!()
    expect(orders[0]).toMatchObject({
      status: 'refund_pending',
      downloadState: 'legacy_unknown',
      retryRefund: true,
      refundable: true,
    })

    const dash = await provider.getCreatorDashboard!()
    expect(dash.ledger[0]).toMatchObject({ kind: 'payout', payoutRef: 'pay-2027-01', amountCoins: -20 })
  })
})
