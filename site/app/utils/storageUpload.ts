import type { YunlefunCloudbaseApp } from '../composables/useYunlefunAuth'

interface UploadOptions {
  upload: unknown
  storageKey: string
  file: File
  onProgress: (fraction: number) => void
  legacy?: () => Promise<YunlefunCloudbaseApp>
}

export async function uploadReservedFile({ upload, storageKey, file, onProgress, legacy }: UploadOptions): Promise<{ fileId?: string, cleanup?: () => Promise<void> }> {
  if (legacy) {
    const app = await legacy()
    if (!app.uploadFile)
      throw new Error('storage_unavailable')
    const { fileID } = await app.uploadFile({
      cloudPath: storageKey,
      filePath: file,
      onUploadProgress({ loaded, total }) {
        if (total)
          onProgress(Math.max(0, Math.min(1, loaded / total)))
      },
    })
    if (!fileID)
      throw new Error('storage_unavailable')
    return {
      fileId: fileID,
      async cleanup() {
        await app.deleteFile?.({ fileList: [fileID] }).catch(() => {})
      },
    }
  }
  const signed = upload as { url?: unknown, method?: unknown, headers?: unknown } | null
  if (signed?.method !== 'PUT' || typeof signed.url !== 'string')
    throw new Error('storage_unavailable')
  const url = new URL(signed.url)
  if (url.protocol !== 'https:' || url.username || url.password || url.hash)
    throw new Error('storage_unavailable')
  const headers = signed.headers ?? {}
  if (typeof headers !== 'object' || Array.isArray(headers) || Object.values(headers).some(v => typeof v !== 'string'))
    throw new Error('storage_unavailable')
  await new Promise<void>((resolve, reject) => {
    const xhr = new XMLHttpRequest()
    xhr.open('PUT', url.href)
    xhr.timeout = 300_000
    for (const [name, value] of Object.entries(headers))
      xhr.setRequestHeader(name, value as string)
    xhr.upload.onprogress = (event) => {
      if (event.lengthComputable && event.total > 0)
        onProgress(Math.min(1, event.loaded / event.total))
    }
    const fail = () => reject(new Error('storage_unavailable'))
    xhr.onerror = xhr.ontimeout = xhr.onabort = fail
    xhr.onload = () => xhr.status >= 200 && xhr.status < 300 ? resolve() : fail()
    xhr.send(file)
  })
  // The file service resolves the private object from the reservation and owns expiry cleanup.
  return {}
}
