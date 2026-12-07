import type { PendingWatermarkUpload, PrivateAssetTransport, StorageWatermarkAsset } from './private-assets'
import { getCurrentScope, onScopeDispose, ref, shallowRef, watch } from 'vue'
import { createPrivateAssetClient } from './private-assets'

export interface UsePrivateWatermarksOptions {
  enabled: () => boolean
  userId: () => string | null
  transport: () => PrivateAssetTransport | null
}

function formatError(reason: unknown, fallback: string): string {
  return reason instanceof Error && reason.message ? reason.message : fallback
}

export function usePrivateWatermarks(options: UsePrivateWatermarksOptions) {
  const items = shallowRef<StorageWatermarkAsset[]>([])
  const nextSkip = ref<number | null>(null)
  const query = ref('')
  const loading = ref(false)
  const uploading = ref(false)
  const busyId = ref<string | null>(null)
  const pendingUpload = shallowRef<PendingWatermarkUpload | null>(null)
  const error = ref('')
  const status = ref('')

  let epoch = 0

  function resetState(): void {
    epoch += 1
    items.value = []
    nextSkip.value = null
    pendingUpload.value = null
    busyId.value = null
    loading.value = false
    uploading.value = false
    error.value = ''
    status.value = ''
  }

  watch(options.userId, () => {
    resetState()
  }, { flush: 'sync' })

  if (getCurrentScope()) {
    onScopeDispose(() => {
      epoch += 1
    })
  }

  function getClient() {
    if (!options.enabled())
      return null
    const uid = options.userId()
    const transport = options.transport()
    if (!uid || !transport)
      return null
    return { uid, client: createPrivateAssetClient(transport) }
  }

  function isCurrent(expectedEpoch: number, expectedUid: string): boolean {
    return expectedEpoch === epoch && options.userId() === expectedUid
  }

  function upsertItem(asset: StorageWatermarkAsset): void {
    items.value = [asset, ...items.value.filter(entry => entry.reservationId !== asset.reservationId)]
  }

  async function refresh(append = false): Promise<void> {
    const context = getClient()
    if (!context)
      return
    if (append && nextSkip.value === null)
      return
    const expectedEpoch = epoch
    loading.value = true
    error.value = ''
    try {
      const skip = append ? nextSkip.value ?? undefined : undefined
      const result = await context.client.list(skip, query.value)
      if (!isCurrent(expectedEpoch, context.uid))
        return
      items.value = append ? [...items.value, ...result.items] : result.items
      nextSkip.value = result.nextSkip
    }
    catch (reason) {
      if (isCurrent(expectedEpoch, context.uid))
        error.value = formatError(reason, '读取云端水印素材失败')
    }
    finally {
      if (isCurrent(expectedEpoch, context.uid))
        loading.value = false
    }
  }

  async function upload(file: File): Promise<StorageWatermarkAsset | null> {
    const context = getClient()
    if (!context) {
      error.value = '请先登录云乐坊云存储账号'
      return null
    }
    const expectedEpoch = epoch
    uploading.value = true
    error.value = ''
    status.value = ''
    try {
      const uploaded = await context.client.upload(file, (pending) => {
        if (isCurrent(expectedEpoch, context.uid))
          pendingUpload.value = pending
      })
      if (!isCurrent(expectedEpoch, context.uid))
        return null
      pendingUpload.value = null
      upsertItem(uploaded)
      status.value = `已保存「${uploaded.fileName}」到云端水印素材库`
      return uploaded
    }
    catch (reason) {
      if (isCurrent(expectedEpoch, context.uid))
        error.value = formatError(reason, '上传水印素材失败')
      return null
    }
    finally {
      if (isCurrent(expectedEpoch, context.uid))
        uploading.value = false
    }
  }

  async function retryComplete(): Promise<StorageWatermarkAsset | null> {
    const pending = pendingUpload.value
    const context = getClient()
    if (!pending || !context)
      return null
    const expectedEpoch = epoch
    uploading.value = true
    error.value = ''
    status.value = ''
    try {
      const completed = await context.client.complete(pending)
      if (!isCurrent(expectedEpoch, context.uid))
        return null
      pendingUpload.value = null
      upsertItem(completed)
      status.value = `已完成「${completed.fileName}」上传`
      return completed
    }
    catch (reason) {
      if (isCurrent(expectedEpoch, context.uid))
        error.value = formatError(reason, '确认上传失败')
      return null
    }
    finally {
      if (isCurrent(expectedEpoch, context.uid))
        uploading.value = false
    }
  }

  async function download(item: StorageWatermarkAsset): Promise<File | null> {
    const context = getClient()
    if (!context) {
      error.value = '请先登录云乐坊云存储账号'
      return null
    }
    const expectedEpoch = epoch
    busyId.value = item.reservationId
    error.value = ''
    try {
      const file = await context.client.download(item)
      if (!isCurrent(expectedEpoch, context.uid))
        return null
      return file
    }
    catch (reason) {
      if (isCurrent(expectedEpoch, context.uid))
        error.value = formatError(reason, '下载水印素材失败')
      return null
    }
    finally {
      if (isCurrent(expectedEpoch, context.uid))
        busyId.value = null
    }
  }

  async function remove(item: StorageWatermarkAsset): Promise<boolean> {
    const context = getClient()
    if (!context) {
      error.value = '请先登录云乐坊云存储账号'
      return false
    }
    const expectedEpoch = epoch
    busyId.value = item.reservationId
    error.value = ''
    status.value = ''
    try {
      await context.client.remove(item.reservationId)
      if (!isCurrent(expectedEpoch, context.uid))
        return false
      items.value = items.value.filter(entry => entry.reservationId !== item.reservationId)
      status.value = `已删除「${item.fileName}」`
      return true
    }
    catch (reason) {
      if (isCurrent(expectedEpoch, context.uid))
        error.value = formatError(reason, '删除水印素材失败')
      return false
    }
    finally {
      if (isCurrent(expectedEpoch, context.uid))
        busyId.value = null
    }
  }

  return {
    items,
    nextSkip,
    query,
    loading,
    uploading,
    busyId,
    pendingUpload,
    error,
    status,
    refresh,
    upload,
    retryComplete,
    download,
    remove,
  }
}
