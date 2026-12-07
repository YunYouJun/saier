interface UploadOptions {
  upload: unknown
  file: File
  onProgress: (fraction: number) => void
}

export async function uploadReservedFile({ upload, file, onProgress }: UploadOptions): Promise<void> {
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
}
