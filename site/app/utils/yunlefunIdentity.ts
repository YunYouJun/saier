import type { VerifiedUserInfo } from '@yunlefun/auth/client'
import type { BrowserAuthClient, BrowserAuthClientOptions } from '@yunlefun/auth/session'
import {
  isSilentAuthError,
  YLF_AUTH_ISSUER,
  YLF_PLATFORM_API_RESOURCE,
} from '@yunlefun/auth/protocol'
import { createBrowserAuthClient } from '@yunlefun/auth/session'

export interface SaierAuthAccount {
  uid: string
  displayName: string
  email?: string
  avatarUrl?: string
}

export interface SaierAuthConfig {
  clientId?: string
  issuer?: string
  resource?: string
}

export interface IdentitySynchronizationContext {
  isCurrent: () => boolean
}

export interface IdentitySynchronizationCoordinator {
  run: <T>(
    task: (context: IdentitySynchronizationContext) => Promise<T>,
  ) => Promise<T>
  supersede: <T>(
    task: (context: IdentitySynchronizationContext) => Promise<T>,
  ) => Promise<T>
}

export interface LoginStatePublicationGate {
  publish: (publishState: () => void) => boolean
  run: <T>(mutation: () => Promise<T>) => Promise<T>
}

const LOOPBACK_HOSTS = new Set(['localhost', '127.0.0.1', '[::1]'])

export function isLoopbackHost(hostname: string): boolean {
  const lower = hostname.toLowerCase()
  return LOOPBACK_HOSTS.has(lower) || lower.endsWith('.localhost')
}

function normalize(value: string | undefined): string {
  return typeof value === 'string' ? value.trim() : ''
}

function firstNonEmpty(values: Array<string | null | undefined>): string | undefined {
  for (const value of values) {
    if (typeof value === 'string' && value.trim())
      return value.trim()
  }
  return undefined
}

/**
 * Serializes session mutations and invalidates older work as soon as the host
 * announces an account change. A superseding task never overlaps an earlier
 * authorization-code exchange or refresh.
 */
export function createIdentitySynchronizationCoordinator(): IdentitySynchronizationCoordinator {
  let generation = 0
  let queue: Promise<unknown> = Promise.resolve()

  function enqueue<T>(
    taskGeneration: number,
    task: (context: IdentitySynchronizationContext) => Promise<T>,
  ): Promise<T> {
    const result = queue.then(() => task({
      isCurrent: () => taskGeneration === generation,
    }))
    queue = result.then(
      () => undefined,
      () => undefined,
    )
    return result
  }

  return {
    run: task => enqueue(generation, task),
    supersede: (task) => {
      generation += 1
      return enqueue(generation, task)
    },
  }
}

/**
 * Prevents auth callbacks from exposing an intermediate account while a
 * serialized session mutation is still being validated.
 */
export function createLoginStatePublicationGate(): LoginStatePublicationGate {
  let activeMutations = 0

  return {
    publish: (publishState) => {
      if (activeMutations > 0)
        return false
      publishState()
      return true
    },
    run: async (mutation) => {
      activeMutations += 1
      try {
        return await mutation()
      }
      finally {
        activeMutations -= 1
      }
    },
  }
}

/**
 * Creates the OAuth 2.1 + PKCE browser auth client for Saier against `auth.yunle.fun`.
 */
export function createSaierAuthClient(
  config: SaierAuthConfig = {},
  overrides: Partial<BrowserAuthClientOptions> = {},
): BrowserAuthClient {
  const hasWindow = typeof window !== 'undefined'
  return createBrowserAuthClient({
    clientId: normalize(config.clientId) || 'saier-web',
    issuer: normalize(config.issuer) || YLF_AUTH_ISSUER,
    resource: normalize(config.resource) || YLF_PLATFORM_API_RESOURCE,
    scope: ['openid', 'profile', 'email', 'offline_access'],
    redirectUri: () => `${window.location.origin}/auth/callback`,
    postLogoutRedirectUri: () => `${window.location.origin}/`,
    storage: hasWindow ? window.localStorage : undefined,
    storageKey: 'saier:auth:v1:session',
    transactionStorage: hasWindow ? window.sessionStorage : undefined,
    transactionStorageKey: 'saier:auth:v1:transaction',
    autoLogin: 'hint',
    blockedReturnPaths: ['/auth/callback', '/auth/storage/callback'],
    stripPlaceholderEmail: true,
    allowLocalhostHttp: hasWindow && isLoopbackHost(window.location.hostname),
    ...overrides,
  })
}

export function normalizeVerifiedAccount(info: VerifiedUserInfo | null): SaierAuthAccount | null {
  if (!info?.userId)
    return null

  return {
    uid: info.userId,
    displayName: firstNonEmpty([
      info.nickname,
      info.name,
      info.preferredUsername,
      info.email,
      info.userId.slice(0, 8),
    ])!,
    email: firstNonEmpty([info.email]),
    avatarUrl: firstNonEmpty([info.picture]),
  }
}

export function formatAuthFailureMessage(
  error: string | null | undefined,
  description?: string,
): string {
  if (!error || isSilentAuthError(error))
    return ''

  if (error === 'access_denied')
    return '已取消登录授权'
  if (error === 'invalid_grant')
    return '授权码已失效，请重新发起登录'
  if (error === 'missing_transaction' || error === 'state_mismatch')
    return '登录状态已过期，请重新尝试'

  return firstNonEmpty([description, error]) ?? ''
}
