import type { BrushCreatorDashboard, BrushMarketplaceEntry, BrushMarketplaceProvider, BrushOrderSummary } from '@saier/core'
import { DEFAULT_BRUSH_PRESETS } from '@saier/core'
import { expect, it, vi } from 'vitest'
import { createApp, h, nextTick, ref } from 'vue'
import BrushMarketplaceDialog from '../components/BrushMarketplaceDialog.vue'

it('keeps the studio draft after failure and shows the confirmed server revision after retry', async () => {
  const draft = { ...DEFAULT_BRUSH_PRESETS[0]!, name: 'Studio pen' }
  const entries: BrushMarketplaceEntry[] = []
  const published = vi.fn()
  const provider: BrushMarketplaceProvider = {
    listEntries: async () => [...entries],
    getEntry: async () => undefined,
    publishEntry: vi.fn(async (entry: BrushMarketplaceEntry) => {
      const saved = { ...entry, mine: true, revision: 1, slug: 'community-pen' }
      entries.push(saved)
      return saved
    }).mockRejectedValueOnce(new Error('503')),
    change: async () => {},
  }
  const root = document.createElement('div')
  document.body.append(root)
  const app = createApp(BrushMarketplaceDialog, { open: true, draft, userPresets: [], accountId: 'artist', provider, onPublished: published })
  try {
    app.mount(root)
    await nextTick()
    const button = () => root.querySelector<HTMLButtonElement>('.brush-market__upload-actions button')!
    await vi.waitFor(() => expect(button().disabled).toBe(false))
    button().click()
    await vi.waitFor(() => expect(root.querySelector('[role=alert]')).toBeTruthy())
    expect(published).not.toHaveBeenCalled()
    button().click()
    await vi.waitFor(() => expect(root.querySelector('.brush-market__card')?.textContent).toContain('Studio pen'))
    expect(published).toHaveBeenCalledOnce()
  }
  finally {
    app.unmount()
    root.remove()
  }
})

it('publishes sample edition with validated support/store links, blocks non-HTTPS URLs, and filters editions', async () => {
  const draft = { ...DEFAULT_BRUSH_PRESETS[0]!, name: 'Oil Sample' }
  const entries: BrushMarketplaceEntry[] = []
  const provider: BrushMarketplaceProvider = {
    listEntries: async () => [...entries],
    getEntry: async () => undefined,
    publishEntry: vi.fn(async (entry: BrushMarketplaceEntry) => {
      const saved = {
        ...entry,
        mine: true,
        revision: 1,
        slug: 'community-sample',
        // Simulate server overwriting author to { name } while preserving top-level pkg fields.
        author: { name: 'Creator' },
        package: { ...entry.package, author: { name: 'Creator' } },
      }
      entries.push(saved)
      return saved
    }),
    change: async () => {},
  }
  const root = document.createElement('div')
  document.body.append(root)
  const app = createApp(BrushMarketplaceDialog, { open: true, draft, userPresets: [], accountId: 'artist', provider })
  try {
    app.mount(root)
    await nextTick()

    const editionSelect = root.querySelectorAll<HTMLSelectElement>('.brush-market__upload select')[3]!
    editionSelect.value = 'sample'
    editionSelect.dispatchEvent(new Event('change'))
    await nextTick()

    const fullPackInput = root.querySelector<HTMLInputElement>('input[type="url"]')!
    fullPackInput.value = 'http://insecure.example/pack'
    fullPackInput.dispatchEvent(new Event('input'))
    await nextTick()

    const publishBtn = root.querySelector<HTMLButtonElement>('.brush-market__upload-actions button')!
    await vi.waitFor(() => expect(publishBtn.disabled).toBe(false))
    publishBtn.click()
    await vi.waitFor(() => expect(root.querySelector('[role=alert]')).toBeTruthy())
    expect(provider.publishEntry).not.toHaveBeenCalled()

    fullPackInput.value = 'https://booth.pm/en/items/12345'
    fullPackInput.dispatchEvent(new Event('input'))
    const textareas = root.querySelectorAll<HTMLTextAreaElement>('.brush-market__upload textarea')
    const supportTextarea = textareas[textareas.length - 1]!
    supportTextarea.value = 'https://afdian.com/a/creator\nhttps://ko-fi.com/creator'
    supportTextarea.dispatchEvent(new Event('input'))
    await nextTick()

    publishBtn.click()
    await vi.waitFor(() => expect(root.querySelector('.brush-market__card')).toBeTruthy())

    const card = root.querySelector('.brush-market__card')!
    expect(card.textContent).toContain('Sample')
    const links = Array.from(card.querySelectorAll<HTMLAnchorElement>('a.brush-market__link-chip'))
    expect(links.map(a => a.getAttribute('href'))).toEqual([
      'https://booth.pm/en/items/12345',
      'https://afdian.com/a/creator',
      'https://ko-fi.com/creator',
    ])
    for (const anchor of links)
      expect(anchor.getAttribute('rel')).toBe('noopener noreferrer')
  }
  finally {
    app.unmount()
    root.remove()
  }
})

it('preserves refund notice, isolates accounts, distinguishes errors from empty state, guards stale refreshes, and reloads on 409', async () => {
  const accountId = ref<string | undefined>('buyer-1')
  let orders: BrushOrderSummary[] = [{
    orderId: 'ord-1',
    slug: 'ink-pack',
    revision: 1,
    priceCoins: 40,
    status: 'paid',
    createdAt: '2027-01-02T10:00:00Z',
    paidAt: '2027-01-02T10:00:05Z',
    firstDownloadedAt: null,
    downloadState: 'not_downloaded',
    refundable: true,
  }]
  const dash: BrushCreatorDashboard = {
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
  }

  let resolveStaleOrders: ((value: BrushOrderSummary[]) => void) | undefined
  let nextOrdersMode: 'normal' | 'fail' | 'stale' = 'normal'
  let refundMode: 'ok' | 'conflict' = 'ok'

  const listMyOrders = vi.fn(async () => {
    if (nextOrdersMode === 'fail')
      throw new Error('503')
    if (nextOrdersMode === 'stale') {
      return await new Promise<BrushOrderSummary[]>((resolve) => {
        resolveStaleOrders = resolve
      })
    }
    return orders.map(o => ({ ...o }))
  })
  const getCreatorDashboard = vi.fn(async () => {
    if (nextOrdersMode === 'fail')
      throw new Error('503')
    return dash
  })
  const requestRefund = vi.fn(async (orderId: string) => {
    if (refundMode === 'conflict') {
      orders = orders.map(o => o.orderId === orderId ? { ...o, refundable: false, downloadState: 'downloaded' } : o)
      throw new Error('409')
    }
    orders = orders.map(o => o.orderId === orderId ? { ...o, status: 'refunded', refundable: false } : o)
    return { ok: true as const, orderId, slug: 'ink-pack', refundedCoins: 40, status: 'refunded' as const, balance: 100 }
  })

  const provider: BrushMarketplaceProvider = {
    listEntries: async () => [],
    getEntry: async () => undefined,
    listMyOrders,
    getCreatorDashboard,
    requestRefund,
  }

  vi.stubGlobal('confirm', () => true)
  const root = document.createElement('div')
  document.body.append(root)
  const app = createApp({
    setup: () => () => h(BrushMarketplaceDialog, {
      open: true,
      accountId: accountId.value,
      userPresets: [],
      provider,
    }),
  })
  try {
    app.mount(root)
    await nextTick()

    const tabs = () => Array.from(root.querySelectorAll<HTMLButtonElement>('[role="tab"]'))
    const ordersTab = tabs().find(t => t.textContent?.includes('Orders & Earnings'))!
    ordersTab.click()
    await vi.waitFor(() => expect(root.querySelector('.brush-market__orders')?.textContent).toContain('ink-pack'))

    // Refund success keeps confirmation notice across reload and disables further refunds.
    const refundBtn = () => Array.from(root.querySelectorAll<HTMLButtonElement>('.brush-market__orders button'))
      .find(b => b.textContent?.trim() === 'Refund')
    refundBtn()!.click()
    await vi.waitFor(() => expect(root.querySelector('.brush-market__notice')?.textContent).toContain('Refunded 40 pts'))
    expect(root.querySelector('.brush-market__orders')?.textContent).toContain('Refunded')
    expect(refundBtn()).toBeUndefined()

    // Failed refresh shows alert and preserves loaded dashboard/orders instead of empty state.
    nextOrdersMode = 'fail'
    const refreshBtn = () => Array.from(root.querySelectorAll<HTMLButtonElement>('.brush-market__orders-section button'))
      .find(b => b.textContent?.trim() === 'Refresh')!
    refreshBtn().click()
    await vi.waitFor(() => expect(root.querySelector('.brush-market__orders [role="alert"]')?.textContent).toContain('Failed to load'))
    expect(root.querySelector('.brush-market__orders')?.textContent).not.toContain('No purchase orders yet')
    expect(root.querySelector('.brush-market__orders')?.textContent).toContain('ink-pack')

    // 409 conflict reloads order eligibility and removes stale refund button.
    orders = [{
      ...orders[0]!,
      orderId: 'ord-2',
      status: 'paid',
      refundable: true,
      downloadState: 'not_downloaded',
    }]
    nextOrdersMode = 'normal'
    refundMode = 'conflict'
    refreshBtn().click()
    await vi.waitFor(() => expect(refundBtn()).toBeTruthy())
    refundBtn()!.click()
    await vi.waitFor(() => expect(root.querySelector('[role="alert"]')?.textContent).toContain('Order status changed'))
    await vi.waitFor(() => expect(refundBtn()).toBeUndefined())

    // Stale in-flight refresh is ignored after account switch clears data.
    nextOrdersMode = 'stale'
    refreshBtn().click()
    await nextTick()
    accountId.value = 'buyer-2'
    nextOrdersMode = 'normal'
    orders = []
    await vi.waitFor(() => expect(root.querySelector('.brush-market__orders')?.textContent).toContain('No purchase orders yet'))
    expect(resolveStaleOrders).toBeDefined()
    resolveStaleOrders!([{
      orderId: 'ord-leaked',
      slug: 'leaked-brush',
      revision: 1,
      priceCoins: 99,
      status: 'paid',
      createdAt: '2027-01-02T10:00:00Z',
      paidAt: '2027-01-02T10:00:05Z',
      firstDownloadedAt: null,
      downloadState: 'not_downloaded',
      refundable: true,
    }])
    await new Promise(resolve => setTimeout(resolve, 0))
    await nextTick()
    expect(root.querySelector('.brush-market__orders')?.textContent).not.toContain('leaked-brush')

    // Logging out hides orders data and leaves the orders tab.
    accountId.value = undefined
    await vi.waitFor(() => expect(root.querySelector('.brush-market__orders')).toBeNull())
  }
  finally {
    vi.unstubAllGlobals()
    app.unmount()
    root.remove()
  }
})
