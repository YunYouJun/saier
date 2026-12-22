import type { BrushMarketplaceEntry, BrushMarketplaceProvider } from '@saier/core'
import { DEFAULT_BRUSH_PRESETS } from '@saier/core'
import { expect, it, vi } from 'vitest'
import { createApp, nextTick } from 'vue'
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
