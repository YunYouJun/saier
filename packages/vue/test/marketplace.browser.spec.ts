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
