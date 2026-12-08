import { beforeEach, describe, expect, it, vi } from 'vitest'
import {
  createIdentitySynchronizationCoordinator,
  createLoginStatePublicationGate,
  createSaierAuthClient,
  formatAuthFailureMessage,
  normalizeVerifiedAccount,
} from '../utils/yunlefunIdentity'

function createMemoryStorage() {
  const store = new Map<string, string>()
  return {
    getItem: (key: string) => store.get(key) ?? null,
    removeItem: (key: string) => {
      store.delete(key)
    },
    setItem: (key: string, value: string) => {
      store.set(key, value)
    },
  }
}

beforeEach(() => {
  vi.clearAllMocks()
  window.history.replaceState({}, '', '/')
  window.sessionStorage.clear()
  window.localStorage.clear()
})

describe('yunlefun OAuth 2.1 identity synchronization', () => {
  it('does not publish transient login states while a session mutation is pending', async () => {
    const gate = createLoginStatePublicationGate()
    const publish = vi.fn()
    let releaseMutation!: () => void
    const mutationBlocked = new Promise<void>((resolve) => {
      releaseMutation = resolve
    })

    const mutation = gate.run(async () => {
      expect(gate.publish(publish)).toBe(false)
      await mutationBlocked
      expect(gate.publish(publish)).toBe(false)
    })
    await Promise.resolve()
    expect(publish).not.toHaveBeenCalled()

    releaseMutation()
    await mutation
    expect(gate.publish(publish)).toBe(true)
    expect(publish).toHaveBeenCalledOnce()
  })

  it('keeps a queued refresh from publishing an identity superseded by the host', async () => {
    const coordinator = createIdentitySynchronizationCoordinator()
    const publication = createLoginStatePublicationGate()
    const published = vi.fn()
    let releaseAdoption!: () => void
    let markAdoptionStarted!: () => void
    const adoptionStarted = new Promise<void>((resolve) => {
      markAdoptionStarted = resolve
    })
    const adoptionBlocked = new Promise<void>((resolve) => {
      releaseAdoption = resolve
    })

    const adoption = coordinator.run(context => publication.run(async () => {
      markAdoptionStarted()
      publication.publish(() => published('OAuth callback'))
      await adoptionBlocked
      if (context.isCurrent())
        published('older adoption')
    }))
    await adoptionStarted

    const refresh = coordinator.run(context => publication.run(async () => {
      if (context.isCurrent())
        published('older refresh')
    }))
    const hostChange = coordinator.supersede(context => publication.run(async () => {
      if (context.isCurrent())
        published('new host identity')
    }))

    releaseAdoption()
    await Promise.all([adoption, refresh, hostChange])
    expect(published).toHaveBeenCalledOnce()
    expect(published).toHaveBeenCalledWith('new host identity')
  })

  it('serializes account changes and marks the older authorization stale', async () => {
    const coordinator = createIdentitySynchronizationCoordinator()
    let releaseOlder!: () => void
    let markOlderStarted!: () => void
    const olderStarted = new Promise<void>((resolve) => {
      markOlderStarted = resolve
    })
    const olderBlocked = new Promise<void>((resolve) => {
      releaseOlder = resolve
    })
    const events: string[] = []

    const older = coordinator.run(async ({ isCurrent }) => {
      events.push('older:start')
      markOlderStarted()
      await olderBlocked
      events.push(isCurrent() ? 'older:current' : 'older:stale')
    })
    await olderStarted

    const newer = coordinator.supersede(async ({ isCurrent }) => {
      events.push(isCurrent() ? 'newer:current' : 'newer:stale')
    })
    releaseOlder()
    await Promise.all([older, newer])

    expect(events).toEqual([
      'older:start',
      'older:stale',
      'newer:current',
    ])
  })

  it('starts PKCE OAuth 2.1 login with auth.yunle.fun and preserves returnTo', async () => {
    const storage = createMemoryStorage()
    const transactionStorage = createMemoryStorage()
    const autoLoginAttemptStorage = createMemoryStorage()
    const navigate = vi.fn()

    const client = createSaierAuthClient({}, {
      autoLoginAttemptStorage,
      navigate,
      now: () => 1_700_000_000_000,
      storage,
      transactionStorage,
    })

    const result = await client.login({ returnTo: '/rooms/paint?invite=abc' })
    expect(navigate).toHaveBeenCalledWith(result.url)

    const authUrl = new URL(result.url)
    expect(authUrl.origin).toBe('https://auth.yunle.fun')
    expect(authUrl.pathname).toBe('/api/auth/oauth2/authorize')
    expect(authUrl.searchParams.get('client_id')).toBe('saier-web')
    expect(authUrl.searchParams.get('resource')).toBe('https://api.yunle.fun')
    expect(authUrl.searchParams.get('redirect_uri')).toBe(`${window.location.origin}/auth/callback`)
    expect(authUrl.searchParams.get('code_challenge_method')).toBe('S256')
    expect(authUrl.searchParams.get('state')).toBe(result.state)
  })

  it('triggers silent prompt=none login only when ylf_auth_hint cookie is present', async () => {
    const storage = createMemoryStorage()
    const transactionStorage = createMemoryStorage()
    const autoLoginAttemptStorage = createMemoryStorage()
    const navigate = vi.fn()
    let cookie = ''

    const client = createSaierAuthClient({}, {
      autoLoginAttemptStorage,
      navigate,
      now: () => 1_700_000_000_000,
      readCookie: () => cookie,
      storage,
      transactionStorage,
    })

    await expect(client.trySilentLogin({ returnTo: '/' })).resolves.toBeNull()
    expect(navigate).not.toHaveBeenCalled()

    cookie = 'ylf_auth_hint=1'
    const silentResult = await client.trySilentLogin({ returnTo: '/watermark-lab' })
    expect(silentResult).not.toBeNull()
    const silentUrl = new URL(silentResult!.url)
    expect(silentUrl.searchParams.get('prompt')).toBe('none')
    expect(navigate).toHaveBeenCalledOnce()
  })

  it('completes OAuth callback, fetches verified userinfo, and clears session on logout', async () => {
    const storage = createMemoryStorage()
    const transactionStorage = createMemoryStorage()
    const autoLoginAttemptStorage = createMemoryStorage()
    const navigate = vi.fn()
    let nowMs = 1_700_000_000_000

    const fetchMock = vi.fn<typeof fetch>(async (input) => {
      const url = String(input)
      if (url.endsWith('/oauth2/token')) {
        return new Response(JSON.stringify({
          access_token: 'saier-access-token-1',
          expires_in: 300,
          refresh_token: 'saier-refresh-token-1',
          token_type: 'Bearer',
        }), { status: 200, headers: { 'content-type': 'application/json' } })
      }
      if (url.endsWith('/oauth2/userinfo')) {
        return new Response(JSON.stringify({
          email: 'phone-13800138000@phone.auth.invalid',
          nickname: '画师小云',
          picture: 'https://cdn.yunle.fun/avatar.png',
          sub: 'uid_saier_001',
        }), { status: 200, headers: { 'content-type': 'application/json' } })
      }
      return new Response(null, { status: 404 })
    })

    const client = createSaierAuthClient({}, {
      autoLoginAttemptStorage,
      fetch: fetchMock,
      navigate,
      now: () => nowMs,
      storage,
      transactionStorage,
    })

    const started = await client.login({ returnTo: '/watermark-lab' })
    nowMs += 1_000

    const callbackResult = await client.completeCallback({
      search: `?code=auth_code_123&state=${encodeURIComponent(started.state)}&iss=${encodeURIComponent('https://auth.yunle.fun/api/auth')}`,
    })

    expect(callbackResult).toMatchObject({
      ok: true,
      returnTo: '/watermark-lab',
      session: {
        accessToken: 'saier-access-token-1',
        refreshToken: 'saier-refresh-token-1',
      },
    })

    const info = await client.fetchUserInfo()
    expect(normalizeVerifiedAccount(info)).toEqual({
      avatarUrl: 'https://cdn.yunle.fun/avatar.png',
      displayName: '画师小云',
      email: undefined,
      uid: 'uid_saier_001',
    })

    expect(client.logout({ localOnly: true })).toBeNull()
    expect(client.getSession()).toBeNull()
  })

  it('formats user-facing auth failure messages cleanly', () => {
    expect(formatAuthFailureMessage('login_required')).toBe('')
    expect(formatAuthFailureMessage('access_denied')).toBe('已取消登录授权')
    expect(formatAuthFailureMessage('invalid_grant')).toBe('授权码已失效，请重新发起登录')
    expect(formatAuthFailureMessage('state_mismatch')).toBe('登录状态已过期，请重新尝试')
  })
})
