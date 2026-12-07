import { afterEach, describe, expect, it, vi } from 'vitest'
import { createCloudWatermarkProvider } from '../site/app/features/watermark/cloud-provider'
import { createPrivateAssetClient, normalizeWatermarkAssetFileName } from '../site/app/features/watermark/private-assets'
import { usePrivateWatermarks } from '../site/app/features/watermark/usePrivateWatermarks'

afterEach(() => {
  vi.unstubAllGlobals()
})

describe('watermark storage assets client', () => {
  it('normalizes mismatched or missing extensions to match MIME type', () => {
    expect(normalizeWatermarkAssetFileName('seal.png', 'image/jpeg')).toBe('seal.jpg')
    expect(normalizeWatermarkAssetFileName('signature', 'image/png')).toBe('signature.png')
    expect(normalizeWatermarkAssetFileName('logo.WEBP', 'image/webp')).toBe('logo.WEBP')
  })

  it('lists, uploads, retries finalize, downloads with byte check, and deletes assets via storage API', async () => {
    const calls: Array<{ action: string, data: Record<string, unknown> }> = []
    const fetchCalls: Array<{ url: string, init?: RequestInit }> = []
    let finalizeCalls = 0
    const pngBytes = new Uint8Array([137, 80, 78, 71, 13, 10, 26, 10])

    const transport = {
      async call(action: string, data: Record<string, unknown>) {
        calls.push({ action, data })
        if (action === 'listStorageFiles') {
          return {
            items: [
              {
                reservationId: 'res-1',
                storageKey: 'saier/u1/asset/seal.png',
                fileId: 'file-1',
                fileName: 'seal.png',
                contentType: 'image/png',
                sizeBytes: pngBytes.byteLength,
                updatedAt: 1765108800000,
              },
              {
                reservationId: 'res-2',
                storageKey: 'saier/u1/asset/logo.webp',
                fileId: 'file-2',
                fileName: 'logo.webp',
                contentType: 'image/webp',
                sizeBytes: 12,
                updatedAt: 1765108800000,
              },
            ],
            nextSkip: 20,
          }
        }
        if (action === 'reserveStorageUpload') {
          return {
            file: {
              reservationId: 'res-up',
              storageKey: 'saier/u1/asset/mark.jpg',
            },
            upload: {
              method: 'PUT',
              url: 'https://r2.yunle.fun/upload/res-up',
              headers: { 'Content-Type': 'image/jpeg' },
            },
          }
        }
        if (action === 'finalizeStorageUpload') {
          finalizeCalls += 1
          if (finalizeCalls === 1)
            throw new Error('temporary finalize failure')
          return {
            file: {
              reservationId: 'res-up',
              storageKey: 'saier/u1/asset/mark.jpg',
              fileId: 'file-up',
              fileName: 'mark.jpg',
              contentType: 'image/jpeg',
              sizeBytes: 4,
              updatedAt: 1765108860000,
            },
          }
        }
        if (action === 'downloadStorageFile') {
          return {
            file: {
              reservationId: 'res-1',
              storageKey: 'saier/u1/asset/seal.png',
              fileId: 'file-1',
              fileName: 'seal.png',
              contentType: 'image/png',
              sizeBytes: pngBytes.byteLength,
              updatedAt: 1765108800000,
            },
            downloadUrl: 'https://r2.yunle.fun/download/res-1',
          }
        }
        if (action === 'deleteStorageFile')
          return { file: { reservationId: data.reservationId } }
        throw new Error(`unexpected action: ${action}`)
      },
    }

    const fetcher = (async (input: string | URL | Request, init?: RequestInit) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.href : input.url
      fetchCalls.push({ url, init })
      if (init?.method === 'PUT')
        return new Response(null, { status: 200 })
      return new Response(pngBytes, { status: 200, headers: { 'Content-Type': 'image/png' } })
    }) as typeof fetch

    const client = createPrivateAssetClient(transport, fetcher)

    const listed = await client.list(0, 'seal')
    expect(listed.items).toHaveLength(1)
    expect(listed.items[0]?.reservationId).toBe('res-1')
    expect(listed.nextSkip).toBe(20)
    expect(calls[0]).toEqual({
      action: 'listStorageFiles',
      data: { appId: 'saier', kind: 'asset', limit: 20, skip: 0 },
    })

    const jpegFile = new File([new Uint8Array([1, 2, 3, 4])], 'mark.png', { type: 'image/jpeg' })
    let savedPending = null as Awaited<ReturnType<typeof client.complete>> | unknown
    await expect(client.upload(jpegFile, (pending) => {
      savedPending = pending
    })).rejects.toThrow('temporary finalize failure')

    expect(calls[1]).toEqual({
      action: 'reserveStorageUpload',
      data: {
        appId: 'saier',
        kind: 'asset',
        fileName: 'mark.jpg',
        contentType: 'image/jpeg',
        sizeBytes: 4,
      },
    })
    expect(fetchCalls[0]?.init?.credentials).toBe('omit')
    expect(fetchCalls[0]?.init?.redirect).toBe('error')

    const completed = await client.complete(savedPending as Parameters<typeof client.complete>[0])
    expect(completed.fileName).toBe('mark.jpg')

    const downloaded = await client.download(listed.items[0]!)
    expect(downloaded.name).toBe('seal.png')
    expect(downloaded.type).toBe('image/png')
    expect(new Uint8Array(await downloaded.arrayBuffer())).toEqual(pngBytes)

    await client.remove('res-1')
    expect(calls.at(-1)).toEqual({
      action: 'deleteStorageFile',
      data: { reservationId: 'res-1' },
    })
  })

  it('rejects download when stream exceeds server declared sizeBytes', async () => {
    const client = createPrivateAssetClient({
      async call() {
        return {
          file: {
            reservationId: 'res-big',
            storageKey: 'saier/u1/asset/seal.png',
            fileId: 'file-big',
            fileName: 'seal.png',
            contentType: 'image/png',
            sizeBytes: 4,
          },
          downloadUrl: 'https://r2.yunle.fun/download/res-big',
        }
      },
    }, (async () => new Response(new Uint8Array(10), { status: 200 })) as typeof fetch)

    await expect(client.download({
      reservationId: 'res-big',
      storageKey: 'saier/u1/asset/seal.png',
      fileId: 'file-big',
      fileName: 'seal.png',
      contentType: 'image/png',
      sizeBytes: 4,
      updatedAt: null,
    })).rejects.toThrow('超出限制')
  })

  it('fences stale responses when userId changes mid-request and supports remove', async () => {
    let uid: string | null = 'user-a'
    let resolveList!: (value: unknown) => void
    const deletedIds: string[] = []
    const transport = {
      call(action: string, data: Record<string, unknown>) {
        if (action === 'listStorageFiles') {
          return new Promise((resolve) => {
            resolveList = resolve
          })
        }
        if (action === 'deleteStorageFile') {
          deletedIds.push(String(data.reservationId))
          return Promise.resolve({ file: { reservationId: data.reservationId } })
        }
        return Promise.resolve({})
      },
    }

    const library = usePrivateWatermarks({
      enabled: () => true,
      userId: () => uid,
      transport: () => uid ? transport : null,
    })

    const pendingRefresh = library.refresh()
    expect(library.loading.value).toBe(true)

    uid = 'user-b'
    resolveList({
      items: [{
        reservationId: 'res-stale',
        storageKey: 'saier/user-a/asset/stale.png',
        fileId: 'f-stale',
        fileName: 'stale.png',
        contentType: 'image/png',
        sizeBytes: 4,
      }],
      nextSkip: null,
    })
    await pendingRefresh
    expect(library.items.value).toEqual([])

    const secondRefresh = library.refresh()
    const validItem = {
      reservationId: 'res-b1',
      storageKey: 'saier/user-b/asset/seal.png',
      fileId: 'f-b1',
      fileName: 'seal.png',
      contentType: 'image/png',
      sizeBytes: 4,
      updatedAt: 1765108800000,
    }
    resolveList({ items: [validItem], nextSkip: null })
    await secondRefresh
    expect(library.items.value).toHaveLength(1)

    await expect(library.remove(validItem)).resolves.toBe(true)
    expect(deletedIds).toEqual(['res-b1'])
    expect(library.items.value).toEqual([])
  })

  it('routes cloud watermark analysis through api.yunle.fun with bearer token', async () => {
    const fetchMock = vi.fn(async () => new Response(JSON.stringify({
      result: {
        snapshot: { documentId: 'doc-1', revision: 1, sha256: 'a'.repeat(64), width: 100, height: 100 },
        analysis: { regions: [], warnings: [], placements: [] },
      },
      usage: { chargedMicroPoints: 10 },
      operationId: 'op-1',
    }), { status: 200, headers: { 'Content-Type': 'application/json' } }))
    vi.stubGlobal('fetch', fetchMock)

    const provider = createCloudWatermarkProvider(
      'https://api.yunle.fun/ai/v2/apps/saier/watermark',
      async () => 'runtime-token-123',
    )
    const response = await provider.analyze({
      snapshot: { documentId: 'doc-1', revision: 1, sha256: 'a'.repeat(64), width: 100, height: 100 },
      image: 'data:image/png;base64,iVBORw0KGgo=',
      rules: '',
      preset: {
        version: 1,
        name: '我的水印',
        rules: '',
        assets: [{
          id: 'sig-1',
          role: 'footer-signature',
          recolorable: true,
          width: 100,
          height: 40,
          blendMode: 'normal',
        }],
      },
    }, new AbortController().signal)

    expect(response.snapshot.documentId).toBe('doc-1')
    expect(fetchMock).toHaveBeenCalledTimes(1)
    const [requestUrl, requestInit] = fetchMock.mock.calls[0]! as unknown as [URL | string, RequestInit]
    expect(String(requestUrl)).toBe('https://api.yunle.fun/ai/v2/apps/saier/watermark')
    expect(requestInit.method).toBe('POST')
    expect(requestInit.credentials).toBe('omit')
    expect(requestInit.headers).toMatchObject({
      Authorization: 'Bearer runtime-token-123',
    })
  })
})
