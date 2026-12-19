import { derivePkceChallenge } from '@yunlefun/auth/protocol'

interface StorageSession {
  access: string
  refresh: string
  expiresAt: number
  uid: string
}

interface PendingLogin {
  expectedUid?: string
  state: string
  verifier: string
  started: number
  path: string
}

function secureUrl(value: string): URL {
  const url = new URL(value)
  const loopback = ['127.0.0.1', 'localhost', '[::1]'].includes(url.hostname)
  if (url.username || url.password || url.search || url.hash || (url.protocol !== 'https:' && !(loopback && url.protocol === 'http:')))
    throw new Error('Invalid storage service URL')
  return url
}

function randomSecret(): string {
  return Array.from(crypto.getRandomValues(new Uint8Array(32)), b => b.toString(16).padStart(2, '0')).join('')
}

function read<T>(storage: Storage, key: string): T | undefined {
  const value = storage.getItem(key)
  if (!value)
    return
  try {
    return JSON.parse(value) as T
  }
  catch { storage.removeItem(key) }
}

/** One browser tab's PKCE flow and rotating storage credentials. */
export function createStorageOAuth(endpoint: string, issuer: string, storage: Storage, onAccount: (uid: string | undefined) => void, clientId = 'saier-web') {
  const api = secureUrl(endpoint).href
  const authority = secureUrl(issuer).href.replace(/\/$/, '')
  const resource = 'https://storage.yunle.fun'
  const resolvedClientId = clientId.trim() || 'saier-web'
  const redirectUri = `${location.origin}/auth/storage/callback`
  const base = `saier.storage.v1:${authority}:${api}:${resolvedClientId}:`
  const pendingKey = `${base}pending`
  const sessionKey = `${base}session`
  let session = read<StorageSession>(storage, sessionKey)
  let refreshing: Promise<StorageSession> | undefined
  let generation = 0

  function clear(): void {
    generation++
    session = undefined
    refreshing = undefined
    storage.removeItem(sessionKey)
    storage.removeItem(pendingKey)
    onAccount(undefined)
  }
  function save(value: StorageSession, start: number): StorageSession {
    if (generation !== start)
      throw new Error('not_authenticated')
    storage.setItem(sessionKey, JSON.stringify(value))
    session = value
    onAccount(value.uid)
    return value
  }
  if (session?.access && session.refresh && session.uid && Number.isFinite(session.expiresAt)) {
    onAccount(session.uid)
  }
  else {
    session = undefined
    storage.removeItem(sessionKey)
    onAccount(undefined)
  }

  async function exchange(params: Record<string, string>) {
    const result = await fetch(`${authority}/oauth2/token`, { method: 'POST', credentials: 'omit', redirect: 'error', cache: 'no-store', body: new URLSearchParams({ ...params, client_id: resolvedClientId, resource }) })
    if (!result.ok)
      throw new Error(result.status >= 500 || result.status === 429 ? 'storage_unavailable' : 'not_authenticated')
    const body = await result.json()
    if (typeof body.access_token !== 'string' || !body.access_token || typeof body.refresh_token !== 'string' || !body.refresh_token || !Number.isSafeInteger(body.expires_in) || body.expires_in <= 0)
      throw new Error('not_authenticated')
    return { access: body.access_token as string, refresh: body.refresh_token as string, expiresAt: Date.now() + body.expires_in * 1000 }
  }
  async function request(action: string, data: Record<string, unknown>, access: string): Promise<unknown> {
    const response = await fetch(api, { method: 'POST', credentials: 'omit', redirect: 'error', cache: 'no-store', headers: { 'content-type': 'application/json', 'authorization': `Bearer ${access}` }, body: JSON.stringify({ ...data, action }) })
    if (!response.ok) {
      const accountRead = action === 'getStorageQuota' || action === 'listStorageFiles'
      if (response.status === 401 || (response.status === 403 && accountRead))
        throw new Error('not_authenticated')
      const body = await response.json().catch(() => ({}))
      throw new Error(typeof body.error === 'string' ? body.error : 'storage_unavailable')
    }
    return response.json()
  }
  async function current(): Promise<StorageSession> {
    if (!session)
      throw new Error('not_authenticated')
    if (session.expiresAt > Date.now() + 30_000)
      return session
    if (!refreshing) {
      const old = session
      const start = generation
      refreshing = exchange({ grant_type: 'refresh_token', refresh_token: old.refresh })
        .then(token => save({ ...token, uid: old.uid }, start))
        .catch((error) => {
          if (start === generation && error instanceof Error && error.message === 'not_authenticated')
            clear()
          throw error
        })
        .finally(() => {
          if (generation === start)
            refreshing = undefined
        })
    }
    return refreshing
  }
  return {
    clear,
    async begin(expectedUid?: string): Promise<void> {
      clear()
      const verifier = randomSecret()
      const state = randomSecret()
      const path = location.pathname + location.search + location.hash
      storage.setItem(pendingKey, JSON.stringify({ state, verifier, expectedUid, started: Date.now(), path } satisfies PendingLogin))
      const url = new URL(`${authority}/oauth2/authorize`)
      url.search = new URLSearchParams({ client_id: resolvedClientId, redirect_uri: redirectUri, resource, response_type: 'code', scope: 'openid offline_access storage:read storage:write', prompt: 'login consent select_account', code_challenge_method: 'S256', code_challenge: await derivePkceChallenge(verifier), state, nonce: randomSecret() }).toString()
      location.assign(url.href)
    },
    async complete(expectedUid?: string): Promise<string> {
      const flow = read<PendingLogin>(storage, pendingKey)
      const query = new URLSearchParams(location.search)
      if (!flow || query.getAll('state').length !== 1 || query.get('state') !== flow.state)
        throw new Error('not_authenticated')
      storage.removeItem(pendingKey)
      if (Date.now() - flow.started > 600_000 || Date.now() < flow.started || query.getAll('iss').length !== 1 || query.get('iss') !== authority || query.getAll('code').length !== 1 || !query.get('code') || query.has('error'))
        throw new Error('not_authenticated')
      const start = generation
      const token = await exchange({ grant_type: 'authorization_code', code: query.get('code')!, code_verifier: flow.verifier, redirect_uri: redirectUri })
      const quota = await request('getStorageQuota', {}, token.access) as { userId?: unknown }
      if (typeof quota?.userId !== 'string' || !quota.userId || (flow.expectedUid && quota.userId !== flow.expectedUid) || (expectedUid && quota.userId !== expectedUid))
        throw new Error('not_authenticated')
      save({ ...token, uid: quota.userId }, start)
      const back = new URL(flow.path, location.origin)
      return back.origin === location.origin && back.pathname !== new URL(redirectUri).pathname ? back.href : `${location.origin}/`
    },
    async call(action: string, data: Record<string, unknown>): Promise<unknown> {
      const start = generation
      const token = await current()
      if (start !== generation)
        throw new Error('not_authenticated')
      try {
        const result = await request(action, data, token.access)
        if (start !== generation)
          throw new Error('not_authenticated')
        return result
      }
      catch (error) {
        if (session === token && error instanceof Error && error.message === 'not_authenticated')
          clear()
        throw error
      }
    },
  }
}
