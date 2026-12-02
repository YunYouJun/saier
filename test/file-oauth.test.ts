import { Buffer } from 'node:buffer'
import { afterEach, describe, expect, it, vi } from 'vitest'
import { createFileOAuth } from '../site/app/utils/fileOAuth'
import { uploadReservedFile } from '../site/app/utils/storageUpload'

const issuer = 'https://auth.example/api/auth'
const endpoint = 'https://files.example/v1/storage'

afterEach(() => vi.unstubAllGlobals())

function tab() {
  const values = new Map<string, string>()
  const storage = { getItem: (k: string) => values.get(k) ?? null, setItem: (k: string, v: string) => values.set(k, v), removeItem: (k: string) => values.delete(k) } as Storage
  const location = { origin: 'https://saier.example', pathname: '/paint', search: '?draft=1', hash: '', assign: vi.fn() }
  vi.stubGlobal('location', location)
  const account = vi.fn()
  const client = () => createFileOAuth(endpoint, issuer, storage, account)
  const token = (value: string, ttl = 300) => Response.json({ access_token: value, refresh_token: `refresh.${value}`, expires_in: ttl })
  return { storage, location, account, client, token }
}

describe('file OAuth across the full-page redirect', () => {
  it('binds PKCE, preserves the old UID, rotates once for concurrent calls, and forgets a disconnected grant', async () => {
    const { client, location, account, token } = tab()
    await client().begin('Old-00.Mixed')
    const request = new URL(location.assign.mock.calls[0]![0])
    expect(request.searchParams.get('code_challenge_method')).toBe('S256')
    expect(request.searchParams.get('resource')).toBe('https://files.yunle.fun')
    expect(request.searchParams.get('redirect_uri')).toBe('https://saier.example/auth/files/callback')
    const state = request.searchParams.get('state')!
    location.search = `?${new URLSearchParams({ state, code: 'once', iss: issuer })}`
    const fetcher = vi.fn(async (url: string, options: RequestInit) => {
      if (url === endpoint) {
        expect(options.credentials).toBe('omit')
        return Response.json({ userId: 'Old-00.Mixed' })
      }
      const params = options.body as URLSearchParams
      if (params.get('grant_type') === 'authorization_code') {
        const hash = await crypto.subtle.digest('SHA-256', new TextEncoder().encode(params.get('code_verifier')!))
        expect(Buffer.from(hash).toString('base64url')).toBe(request.searchParams.get('code_challenge'))
        return token('first', 1)
      }
      expect(params.get('refresh_token')).toBe('refresh.first')
      return token('second')
    })
    vi.stubGlobal('fetch', fetcher)
    const resumed = client()
    await expect(resumed.complete()).resolves.toBe('https://saier.example/paint?draft=1')
    expect(account).toHaveBeenLastCalledWith('Old-00.Mixed')
    await expect(resumed.complete()).rejects.toThrow('not_authenticated')
    await Promise.all([resumed.call('getStorageQuota', {}), resumed.call('listStorageFiles', {})])
    expect(fetcher.mock.calls.filter(([url]) => url === `${issuer}/oauth2/token`)).toHaveLength(2)
    resumed.clear()
    await expect(client().call('getStorageQuota', {})).rejects.toThrow('not_authenticated')
  })

  it.each(['getStorageQuota', 'listStorageFiles'])('disconnects when the grant loses access to %s', async (action) => {
    const { client, location, token, account } = tab()
    const resumed = client()
    await resumed.begin()
    const state = new URL(location.assign.mock.lastCall![0]).searchParams.get('state')!
    location.search = `?${new URLSearchParams({ state, iss: issuer, code: 'once' })}`
    const fetcher = vi.fn()
      .mockResolvedValueOnce(token('first'))
      .mockResolvedValueOnce(Response.json({ userId: 'original' }))
      .mockResolvedValueOnce(Response.json({ error: 'file forbidden' }, { status: 403 }))
      .mockResolvedValueOnce(Response.json({ error: 'temporarily unavailable' }, { status: 503 }))
      .mockResolvedValueOnce(Response.json({ error: 'grant forbidden' }, { status: 403 }))
    vi.stubGlobal('fetch', fetcher)
    await resumed.complete()

    await expect(resumed.call('downloadStorageFile', {})).rejects.toThrow('file forbidden')
    await expect(resumed.call(action, {})).rejects.toThrow('temporarily unavailable')
    expect(account).toHaveBeenLastCalledWith('original')
    await expect(resumed.call(action, {})).rejects.toThrow('not_authenticated')
    expect(account).toHaveBeenLastCalledWith(undefined)
    await expect(client().call(action, {})).rejects.toThrow('not_authenticated')
    expect(fetcher).toHaveBeenCalledTimes(5)
  })

  it('returns an absolute same-origin destination after path normalization', async () => {
    const { client, location, token } = tab()
    location.pathname = '/path/..//section'
    await client().begin()
    const state = new URL(location.assign.mock.lastCall![0]).searchParams.get('state')!
    location.search = `?${new URLSearchParams({ state, iss: issuer, code: 'once' })}`
    vi.stubGlobal('fetch', vi.fn().mockResolvedValueOnce(token('first')).mockResolvedValueOnce(Response.json({ userId: 'original' })))
    await expect(client().complete()).resolves.toBe('https://saier.example//section?draft=1')
  })

  it('refuses a mismatched issuer or an account different from the one that initiated login', async () => {
    const { client, location, token, account } = tab()
    const fetcher = vi.fn().mockResolvedValueOnce(token('other')).mockResolvedValueOnce(Response.json({ userId: 'other' }))
    vi.stubGlobal('fetch', fetcher)
    for (const iss of ['https://wrong.example', issuer]) {
      const start = client()
      await start.begin('original')
      const u = new URL(location.assign.mock.lastCall![0])
      location.search = `?${new URLSearchParams({ state: u.searchParams.get('state')!, iss, code: 'x' })}`
      await expect(client().complete()).rejects.toThrow('not_authenticated')
    }
    expect(fetcher).toHaveBeenCalledTimes(2)
    expect(account).not.toHaveBeenCalledWith('other')
  })
})

it('performs the signed PUT with all required headers and never falls back after a signed upload error', async () => {
  const setRequestHeader = vi.fn()
  const open = vi.fn()
  const progress = vi.fn()
  let result = 200
  class Upload {
    open = open
    setRequestHeader = setRequestHeader
    upload = { onprogress: (e: unknown) => e }
    onload = () => {}
    status = result
    send() {
      this.upload.onprogress({ lengthComputable: true, loaded: 1, total: 2 })
      this.onload()
    }
  }
  vi.stubGlobal('XMLHttpRequest', Upload)
  const options = { upload: { url: 'https://private.example/object', method: 'PUT', headers: { 'Content-Type': 'application/json', 'x-cos-forbid-overwrite': 'true' } }, storageKey: 'object', file: new File(['{}'], 'project.json'), onProgress: progress }
  await expect(uploadReservedFile(options)).resolves.toEqual({})
  expect(setRequestHeader.mock.calls).toEqual(Object.entries(options.upload.headers))
  expect(progress).toHaveBeenCalledWith(0.5)
  result = 403
  await expect(uploadReservedFile(options)).rejects.toThrow('storage_unavailable')
  const uploadFile = vi.fn().mockResolvedValue({ fileID: 'cloud://existing' })
  const legacyUpload = await uploadReservedFile({ ...options, legacy: async () => ({ uploadFile, auth: vi.fn() }) })
  expect(legacyUpload.fileId).toBe('cloud://existing')
  expect(uploadFile).toHaveBeenCalledOnce()
})
