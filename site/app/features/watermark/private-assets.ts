import { MAX_WATERMARK_BYTES, WATERMARK_IMAGE_TYPES } from './custom-asset'

const STORAGE_APP_ID = 'saier'
const STORAGE_FILE_KIND = 'asset'
const PAGE_LIMIT = 20

const MIME_EXTENSION_RULES: Record<string, { defaultExt: string, validExts: readonly string[] }> = {
  'image/png': { defaultExt: '.png', validExts: ['.png'] },
  'image/jpeg': { defaultExt: '.jpg', validExts: ['.jpg', '.jpeg'] },
  'image/webp': { defaultExt: '.webp', validExts: ['.webp'] },
}

export interface StorageWatermarkAsset {
  reservationId: string
  storageKey: string
  fileId: string
  fileName: string
  contentType: string
  sizeBytes: number
  updatedAt: number | null
}

export interface PendingWatermarkUpload {
  reservationId: string
  storageKey: string
  fileName: string
  contentType: string
  sizeBytes: number
}

export interface PrivateAssetTransport {
  call: (action: string, data: Record<string, unknown>) => Promise<unknown>
}

function asRecord(value: unknown, message = '云存储响应格式无效'): Record<string, unknown> {
  if (!value || typeof value !== 'object' || Array.isArray(value))
    throw new Error(message)
  return value as Record<string, unknown>
}

function asNonEmptyString(value: unknown, message = '云存储响应缺少必要字段'): string {
  if (typeof value !== 'string' || !value.trim())
    throw new Error(message)
  return value
}

function asPositiveSize(value: unknown, message = '云存储文件大小无效'): number {
  if (typeof value !== 'number' || !Number.isFinite(value) || value <= 0)
    throw new Error(message)
  return value
}

function assertSafeRemoteUrl(rawUrl: unknown): string {
  const href = asNonEmptyString(rawUrl, '云存储地址无效')
  const url = new URL(href)
  if (url.protocol !== 'https:' || url.username || url.password || url.hash)
    throw new Error('云存储地址不安全')
  return url.href
}

export function normalizeWatermarkAssetFileName(rawName: string, contentType: string): string {
  const rule = MIME_EXTENSION_RULES[contentType]
  if (!rule)
    throw new Error('仅支持 PNG / JPEG / WebP 水印素材')
  const trimmed = rawName.trim().replace(/[/\\]+/g, '_') || 'watermark'
  const lower = trimmed.toLowerCase()
  const matchedExt = rule.validExts.find(ext => lower.endsWith(ext))
  if (matchedExt) {
    if (trimmed.length <= 120)
      return trimmed
    const stem = trimmed.slice(0, trimmed.length - matchedExt.length)
    return `${stem.slice(0, 120 - matchedExt.length)}${matchedExt}`
  }
  const stem = trimmed.replace(/\.(?:png|jpe?g|webp|gif|svg|bmp)$/i, '') || 'watermark'
  return `${stem.slice(0, 120 - rule.defaultExt.length)}${rule.defaultExt}`
}

function parseStorageAsset(raw: unknown): StorageWatermarkAsset {
  const record = asRecord(raw, '云存储素材格式无效')
  const contentType = asNonEmptyString(record.contentType, '缺少素材 MIME 类型')
  if (!WATERMARK_IMAGE_TYPES.includes(contentType))
    throw new Error('不支持的水印素材类型')
  const reservationId = asNonEmptyString(record.reservationId, '缺少素材 reservationId')
  const storageKey = asNonEmptyString(record.storageKey, '缺少素材 storageKey')
  const fileName = asNonEmptyString(record.fileName, '缺少素材文件名')
  const sizeBytes = asPositiveSize(record.sizeBytes, '素材体积无效')
  if (sizeBytes > MAX_WATERMARK_BYTES)
    throw new Error('云端素材超过 25 MB 限制')
  return {
    reservationId,
    storageKey,
    fileId: typeof record.fileId === 'string' && record.fileId.trim() ? record.fileId : reservationId,
    fileName,
    contentType,
    sizeBytes,
    updatedAt: typeof record.updatedAt === 'number' && Number.isFinite(record.updatedAt) ? record.updatedAt : null,
  }
}

async function readResponseWithLimit(response: Response, maxBytes: number): Promise<Uint8Array> {
  const contentLength = response.headers.get('content-length')
  if (contentLength !== null) {
    const declared = Number(contentLength)
    if (Number.isFinite(declared) && declared > maxBytes) {
      await response.body?.cancel().catch(() => {})
      throw new Error('水印素材体积超出限制')
    }
  }
  const reader = response.body?.getReader()
  if (!reader) {
    const buffer = new Uint8Array(await response.arrayBuffer())
    if (buffer.byteLength > maxBytes)
      throw new Error('水印素材体积超出限制')
    return buffer
  }
  const chunks: Uint8Array[] = []
  let total = 0
  while (true) {
    const { done, value } = await reader.read()
    if (done)
      break
    if (!value)
      continue
    total += value.byteLength
    if (total > maxBytes) {
      await reader.cancel().catch(() => {})
      throw new Error('水印素材体积超出限制')
    }
    chunks.push(value)
  }
  const merged = new Uint8Array(total)
  let offset = 0
  for (const chunk of chunks) {
    merged.set(chunk, offset)
    offset += chunk.byteLength
  }
  return merged
}

export function createPrivateAssetClient(transport: PrivateAssetTransport, fetcher: typeof fetch = fetch) {
  async function complete(pending: PendingWatermarkUpload): Promise<StorageWatermarkAsset> {
    const response = asRecord(await transport.call('finalizeStorageUpload', {
      reservationId: pending.reservationId,
      storageKey: pending.storageKey,
    }))
    return parseStorageAsset(response.file)
  }

  async function list(skip?: number, query?: string): Promise<{ items: StorageWatermarkAsset[], nextSkip: number | null }> {
    const payload: Record<string, unknown> = {
      appId: STORAGE_APP_ID,
      kind: STORAGE_FILE_KIND,
      limit: PAGE_LIMIT,
    }
    if (typeof skip === 'number' && Number.isInteger(skip) && skip >= 0)
      payload.skip = skip
    const response = asRecord(await transport.call('listStorageFiles', payload))
    const rawItems = Array.isArray(response.items) ? response.items : []
    const parsed = rawItems.flatMap((entry) => {
      try {
        return [parseStorageAsset(entry)]
      }
      catch {
        return []
      }
    })
    const normalizedQuery = query?.trim().toLowerCase() ?? ''
    const items = normalizedQuery
      ? parsed.filter(item => item.fileName.toLowerCase().includes(normalizedQuery))
      : parsed
    const nextSkip = typeof response.nextSkip === 'number' && Number.isInteger(response.nextSkip) && response.nextSkip >= 0
      ? response.nextSkip
      : null
    return { items, nextSkip }
  }

  async function upload(
    file: File,
    onTransferred?: (pending: PendingWatermarkUpload) => void,
  ): Promise<StorageWatermarkAsset> {
    if (!WATERMARK_IMAGE_TYPES.includes(file.type) || !file.size || file.size > MAX_WATERMARK_BYTES)
      throw new Error('请选择 25 MB 以内的 PNG / JPEG / WebP 水印')
    const fileName = normalizeWatermarkAssetFileName(file.name, file.type)
    const reservation = asRecord(await transport.call('reserveStorageUpload', {
      appId: STORAGE_APP_ID,
      kind: STORAGE_FILE_KIND,
      fileName,
      contentType: file.type,
      sizeBytes: file.size,
    }))
    const reservedFile = asRecord(reservation.file, '预分配上传响应缺少 file')
    const reservationId = asNonEmptyString(reservedFile.reservationId, '缺少 reservationId')
    const storageKey = asNonEmptyString(reservedFile.storageKey, '缺少 storageKey')
    const uploadSpec = asRecord(reservation.upload, '预分配上传响应缺少 upload')
    if (uploadSpec.method !== 'PUT')
      throw new Error('不支持的上传方式')
    const uploadUrl = assertSafeRemoteUrl(uploadSpec.url)
    const headersRecord = uploadSpec.headers ? asRecord(uploadSpec.headers, '上传请求头格式无效') : {}
    const headers: Record<string, string> = {}
    for (const [key, value] of Object.entries(headersRecord)) {
      if (typeof value !== 'string')
        throw new TypeError('上传请求头值无效')
      headers[key] = value
    }

    const putResponse = await fetcher(uploadUrl, {
      method: 'PUT',
      headers,
      body: file,
      credentials: 'omit',
      redirect: 'error',
    })
    if (!putResponse.ok)
      throw new Error(`上传水印素材失败 (${putResponse.status})`)

    const pending: PendingWatermarkUpload = {
      reservationId,
      storageKey,
      fileName,
      contentType: file.type,
      sizeBytes: file.size,
    }
    onTransferred?.(pending)
    return await complete(pending)
  }

  async function download(item: StorageWatermarkAsset): Promise<File> {
    if (!WATERMARK_IMAGE_TYPES.includes(item.contentType) || item.sizeBytes <= 0 || item.sizeBytes > MAX_WATERMARK_BYTES)
      throw new Error('无效的水印素材参数')
    const response = asRecord(await transport.call('downloadStorageFile', {
      reservationId: item.reservationId,
      maxBytes: MAX_WATERMARK_BYTES,
    }))
    const serverFile = parseStorageAsset(response.file)
    if (serverFile.contentType !== item.contentType)
      throw new Error('素材 MIME 类型与声明不一致')
    const maxBytes = Math.min(serverFile.sizeBytes, MAX_WATERMARK_BYTES)
    const downloadUrl = assertSafeRemoteUrl(response.downloadUrl)
    const binaryResponse = await fetcher(downloadUrl, {
      credentials: 'omit',
      redirect: 'error',
    })
    if (!binaryResponse.ok)
      throw new Error(`下载水印素材失败 (${binaryResponse.status})`)
    const bytes = await readResponseWithLimit(binaryResponse, maxBytes)
    if (!bytes.byteLength || bytes.byteLength !== serverFile.sizeBytes)
      throw new Error('下载的水印素材大小与服务端记录不一致')
    const buffer = bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength) as ArrayBuffer
    return new File([buffer], serverFile.fileName, { type: serverFile.contentType })
  }

  async function remove(reservationId: string): Promise<void> {
    const id = asNonEmptyString(reservationId, '缺少素材 reservationId')
    await transport.call('deleteStorageFile', { reservationId: id })
  }

  return { list, upload, complete, download, remove }
}
