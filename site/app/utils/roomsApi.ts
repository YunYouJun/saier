export interface CallRoomsApiOptions {
  action: string
  data?: Record<string, unknown>
  endpoint?: string
  fetcher?: typeof fetch
  getAccessToken: () => Promise<string>
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value)
}

function isSafeHttpsOrLocalDevUrl(url: URL): boolean {
  if (url.username || url.password || url.hash)
    return false
  if (url.protocol === 'https:')
    return true
  return url.protocol === 'http:' && (url.hostname === 'localhost' || url.hostname === '127.0.0.1')
}

export function normalizeRoomsApiEndpoint(raw?: string): string | null {
  const trimmed = typeof raw === 'string' ? raw.trim() : ''
  if (!trimmed)
    return null
  let url: URL
  try {
    url = new URL(trimmed)
  }
  catch {
    throw new Error('backend_unavailable')
  }
  if (!isSafeHttpsOrLocalDevUrl(url))
    throw new Error('backend_unavailable')
  return url.href
}

function fallbackStatusCode(status: number): string {
  switch (status) {
    case 401:
      return 'not_authenticated'
    case 403:
      return 'forbidden'
    case 404:
      return 'room_not_found'
    case 409:
      return 'revision_conflict'
    case 413:
      return 'too_large'
    default:
      return 'backend_unavailable'
  }
}

export async function callRoomsApi(options: CallRoomsApiOptions): Promise<unknown> {
  const url = normalizeRoomsApiEndpoint(options.endpoint)
  if (!url)
    throw new Error('backend_unavailable')

  const token = (await options.getAccessToken()).trim()
  if (!token)
    throw new Error('not_authenticated')

  const fetcher = options.fetcher ?? fetch
  const response = await fetcher(url, {
    method: 'POST',
    headers: {
      'Authorization': `Bearer ${token}`,
      'Content-Type': 'application/json',
    },
    body: JSON.stringify({
      action: options.action,
      ...(options.data ?? {}),
    }),
    credentials: 'omit',
    redirect: 'error',
  })

  let body: unknown
  try {
    body = await response.json()
  }
  catch {
    body = undefined
  }

  if (!response.ok) {
    if (isRecord(body)) {
      const candidate = body.message ?? body.error ?? body.msg
      if (typeof candidate === 'string' && candidate.trim())
        throw new Error(candidate.trim())
    }
    throw new Error(fallbackStatusCode(response.status))
  }

  if (isRecord(body) && body.result !== undefined)
    return body.result
  if (body === undefined)
    throw new Error('backend_unavailable')
  return body
}

function assertSafeRemoteHttpsUrl(raw: unknown, errorCode: string): string {
  if (typeof raw !== 'string' || !raw.trim())
    throw new Error(errorCode)
  let url: URL
  try {
    url = new URL(raw.trim())
  }
  catch {
    throw new Error(errorCode)
  }
  if (url.protocol !== 'https:' || url.username || url.password || url.hash)
    throw new Error(errorCode)
  return url.href
}

export async function resolveRoomRemoteFileUrl(
  fileId: string,
  callAction: (action: string, data: Record<string, unknown>) => Promise<unknown>,
): Promise<string> {
  const trimmed = fileId.trim()
  if (!trimmed)
    throw new Error('download_failed')
  if (trimmed.startsWith('https://'))
    return assertSafeRemoteHttpsUrl(trimmed, 'download_failed')

  const result = await callAction('resolveActivityFileUrl', { fileId: trimmed })
  if (!isRecord(result))
    throw new Error('download_failed')
  return assertSafeRemoteHttpsUrl(result.url ?? result.downloadUrl, 'download_failed')
}
