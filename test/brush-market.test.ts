import { DEFAULT_BRUSH_PRESETS } from '@saier/core'
import { afterEach, expect, it, vi } from 'vitest'
import { createMarketplaceEntryFromPreset, createOpenSourceBrushMarketplaceProvider } from '../site/app/utils/brushMarketplace'

const entry = createMarketplaceEntryFromPreset(DEFAULT_BRUSH_PRESETS[0]!, { license: 'CC-BY-4.0' })

afterEach(() => vi.unstubAllGlobals())

it('uses the platform token for the market, skips invalid packages and follows opaque page cursors', async () => {
  const provider = createOpenSourceBrushMarketplaceProvider({ uid: () => 'artist', token: async () => 'test' })
  const request = vi.fn(async (url: string, init: RequestInit) => {
    expect(url).toBe('https://api.yunle.fun/v1/storage/brush-market')
    expect(init.headers).toMatchObject({ Authorization: 'Bearer test' })
    const body = JSON.parse(String(init.body))
    expect(body.expectedUid).toBe('artist')
    if (body.action === 'publish')
      return Response.json({ ...entry, mine: true, revision: 1 })
    return Response.json(body.cursor
      ? { entries: [entry], next: null }
      : { entries: [{ package: null }], curated: {}, next: 'second' })
  })
  vi.stubGlobal('fetch', request)
  await expect(provider.publishEntry!(entry)).resolves.toMatchObject({ revision: 1 })
  expect(await provider.listEntries()).toHaveLength(11)
  expect(request).toHaveBeenCalledTimes(3)
})

it('does not publish under a changed account or report offline writes as successful', async () => {
  let uid = 'a'
  const provider = createOpenSourceBrushMarketplaceProvider({ uid: () => uid, token: async () => {
    uid = 'b'
    return 'test'
  } })
  const request = vi.fn(async () => new Response('offline', { status: 503 }))
  vi.stubGlobal('fetch', request)
  await expect(provider.publishEntry!(entry)).rejects.toThrow('401')
  expect(request).not.toHaveBeenCalled()
  await expect(provider.publishEntry!(entry)).rejects.toThrow('503')
  expect(await provider.listEntries()).toHaveLength(10)
  expect(provider.offline).toBe(true)
})
