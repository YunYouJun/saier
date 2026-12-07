import { describe, expect, it } from 'vitest'
import { effectScope, nextTick, ref } from 'vue'
import { readCustomWatermark } from './custom-asset'
import { createPrivateAssetClient } from './private-assets'
import { usePrivateWatermarks } from './usePrivateWatermarks'

function pngBlob(): Promise<Blob> {
  const canvas = document.createElement('canvas')
  canvas.width = 4
  canvas.height = 4
  const ctx = canvas.getContext('2d')!
  ctx.fillStyle = '#000'
  ctx.fillRect(0, 0, 4, 4)
  return new Promise(resolve => canvas.toBlob(blob => resolve(blob!), 'image/png'))
}

describe('private watermark storage (browser)', () => {
  it('clears state on account change and drops stale list responses', async () => {
    const uid = ref<string | null>('u-1')
    let releaseFirst!: () => void
    const calls: string[] = []
    const libraryClient = createPrivateAssetClient({
      call(action, data) {
        calls.push(`${action}:${String(data.appId ?? data.reservationId ?? '')}`)
        if (action === 'listStorageFiles') {
          return new Promise((resolve) => {
            releaseFirst = () => resolve({
              items: [{
                reservationId: 'res-u1',
                storageKey: 'saier/u-1/asset/mark.png',
                fileId: 'file-u1',
                fileName: 'mark.png',
                contentType: 'image/png',
                sizeBytes: 8,
                updatedAt: 1765065600000,
              }],
              nextSkip: null,
            })
          })
        }
        return Promise.resolve({})
      },
    })
    expect(libraryClient).toBeTruthy()

    const scope = effectScope()
    const library = scope.run(() => usePrivateWatermarks({
      enabled: () => true,
      userId: () => uid.value,
      transport: () => uid.value
        ? {
            call: action => action === 'listStorageFiles'
              ? new Promise((resolve) => {
                  releaseFirst = () => resolve({
                    items: [{
                      reservationId: 'res-u1',
                      storageKey: 'saier/u-1/asset/mark.png',
                      fileId: 'file-u1',
                      fileName: 'mark.png',
                      contentType: 'image/png',
                      sizeBytes: 8,
                      updatedAt: 1765065600000,
                    }],
                    nextSkip: null,
                  })
                })
              : Promise.resolve({}),
          }
        : null,
    }))!

    const task = library.refresh()
    uid.value = 'u-2'
    await nextTick()
    releaseFirst()
    await task
    expect(library.items.value).toEqual([])
    scope.stop()
  })

  it('rasterizes custom uploaded PNG into self-contained asset', async () => {
    const blob = await pngBlob()
    const file = new File([blob], 'custom-seal.png', { type: 'image/png' })
    const loaded = await readCustomWatermark(file, 'footer-signature', true)
    expect(loaded.width).toBe(4)
    expect(loaded.height).toBe(4)
    expect(loaded.source.startsWith('data:image/png;base64,')).toBe(true)
  })
})
