import type { BrowserAuthClient, CompleteBrowserCallbackResult } from '@yunlefun/auth/session'
import type { SaierAuthAccount } from '../utils/yunlefunIdentity'
import { AuthVerificationError } from '@yunlefun/auth/client'
import { computed, readonly } from 'vue'
import { useRuntimeConfig, useState } from '#imports'
import { clearStorageAccount, reconcileStorageAccount } from '../utils/storageAccountState'
import {
  createIdentitySynchronizationCoordinator,
  createLoginStatePublicationGate,
  createSaierAuthClient,
  formatAuthFailureMessage,
  normalizeVerifiedAccount,
} from '../utils/yunlefunIdentity'

export type YunlefunAuthStatus = 'idle' | 'checking' | 'signed-in' | 'signed-out' | 'signing-in' | 'error'
export type YunlefunSsoMode = 'interactive' | 'silent'
export type YunlefunAccount = SaierAuthAccount

interface YunlefunRuntimeConfig {
  public: {
    yunlefunAuthClientId?: string
    yunlefunAuthIssuer?: string
    yunlefunAuthResource?: string
    yunlefunSsoClientId?: string
  }
}

let cachedClientKey = ''
let cachedClient: BrowserAuthClient | undefined
let hostIdentityListenerAttached = false

const identitySynchronization = createIdentitySynchronizationCoordinator()
const loginStatePublication = createLoginStatePublicationGate()

function resolveAuthClient(config: YunlefunRuntimeConfig['public']): BrowserAuthClient | undefined {
  if (!import.meta.client)
    return undefined

  const clientId = normalizeConfigValue(config.yunlefunAuthClientId) || normalizeConfigValue(config.yunlefunSsoClientId) || 'saier-web'
  const issuer = normalizeConfigValue(config.yunlefunAuthIssuer)
  const resource = normalizeConfigValue(config.yunlefunAuthResource)
  const nextKey = `${clientId}|${issuer}|${resource}`
  if (!cachedClient || cachedClientKey !== nextKey) {
    cachedClientKey = nextKey
    cachedClient = createSaierAuthClient({ clientId, issuer, resource })
  }
  return cachedClient
}

function currentReturnTo(): string {
  if (typeof window === 'undefined')
    return '/'
  return `${window.location.pathname}${window.location.search}${window.location.hash}`
}

export function useYunlefunAuth() {
  const config = useRuntimeConfig() as unknown as YunlefunRuntimeConfig
  const account = useState<YunlefunAccount | null>('yunlefun:auth:account', () => null)
  const status = useState<YunlefunAuthStatus>('yunlefun:auth:status', () => 'idle')
  const lastError = useState<string | null>('yunlefun:auth:last-error', () => null)
  const silentAttempted = useState<boolean>('yunlefun:auth:silent-attempted', () => false)
  const inNativeApp = useState<boolean>('yunlefun:auth:in-native-app', () => false)

  const isAuthenticated = computed(() => Boolean(account.value))
  const displayName = computed(() => account.value?.displayName ?? '')
  const errorMessage = computed(() => lastError.value ?? '')

  function getClient(): BrowserAuthClient | undefined {
    return resolveAuthClient(config.public)
  }

  function applySignedOut(client?: BrowserAuthClient): void {
    client?.clearSession()
    clearStorageAccount()
    loginStatePublication.publish(() => {
      account.value = null
      status.value = 'signed-out'
    })
  }

  async function refresh(): Promise<boolean> {
    const client = getClient()
    if (!client)
      return false

    return identitySynchronization.run(async (context) => {
      return loginStatePublication.run(async () => {
        const token = await client.getAccessToken()
        if (!context.isCurrent())
          return false
        if (!token) {
          account.value = null
          status.value = 'signed-out'
          return false
        }

        try {
          const info = await client.fetchUserInfo()
          if (!context.isCurrent())
            return false

          const next = normalizeVerifiedAccount(info)
          if (!next) {
            client.clearSession()
            clearStorageAccount()
            account.value = null
            status.value = 'signed-out'
            return false
          }

          reconcileStorageAccount(next.uid)
          account.value = next
          status.value = 'signed-in'
          lastError.value = null
          return true
        }
        catch (error) {
          if (!context.isCurrent())
            return false
          if (error instanceof AuthVerificationError && (error.statusCode === 401 || error.statusCode === 403)) {
            client.clearSession()
            clearStorageAccount()
            account.value = null
            status.value = 'signed-out'
            return false
          }
          lastError.value = error instanceof Error ? error.message : String(error)
          account.value = null
          status.value = 'error'
          return false
        }
      })
    })
  }

  async function initialize(): Promise<void> {
    const client = getClient()
    if (!client)
      return
    attachHostIdentityListener(resyncFromHost)
    await refresh()
  }

  async function signIn(
    mode: YunlefunSsoMode = 'interactive',
    options: { beforeRedirect?: () => Promise<void> | void } = {},
  ): Promise<boolean> {
    if (!import.meta.client)
      return false

    const client = getClient()
    if (!client)
      return false

    attachHostIdentityListener(resyncFromHost)
    status.value = mode === 'interactive' ? 'signing-in' : 'checking'
    lastError.value = null

    try {
      if (mode === 'silent') {
        const restored = await refresh()
        if (restored)
          return true
        await client.trySilentLogin({ returnTo: currentReturnTo() })
        return false
      }

      await options.beforeRedirect?.()
      await client.login({ returnTo: currentReturnTo() })
      return false
    }
    catch (error) {
      lastError.value = error instanceof Error ? error.message : String(error)
      status.value = mode === 'interactive' ? 'error' : 'signed-out'
      return false
    }
  }

  async function completeCallback(): Promise<CompleteBrowserCallbackResult | null> {
    const client = getClient()
    if (!client)
      return null

    lastError.value = null
    const result = await client.completeCallback()
    if (!result)
      return null

    if (result.ok) {
      await refresh()
      return result
    }

    if (!result.silent) {
      lastError.value = formatAuthFailureMessage(result.error, result.errorDescription)
      status.value = 'error'
    }
    return result
  }

  async function syncSilently(): Promise<boolean> {
    if (silentAttempted.value)
      return isAuthenticated.value

    silentAttempted.value = true
    const synchronized = await signIn('silent')
    return synchronized || isAuthenticated.value
  }

  async function resyncFromHost(): Promise<void> {
    clearStorageAccount()
    await identitySynchronization.supersede(async () => {
      const client = getClient()
      client?.clearSession()
      account.value = null
      status.value = 'checking'
      silentAttempted.value = false
      await client?.trySilentLogin({ returnTo: currentReturnTo(), force: true })
    })
  }

  async function signOut(options: { federated?: boolean } = {}): Promise<void> {
    await identitySynchronization.supersede(async () => {
      const client = getClient()
      applySignedOut(client)
      lastError.value = null
      silentAttempted.value = false
      if (client)
        client.logout({ localOnly: !options.federated })
    })
  }

  async function getRuntimeAccessToken(): Promise<string> {
    const client = getClient()
    const token = await client?.getAccessToken()
    if (!token || !account.value)
      throw new Error('请先登录云乐坊账号')
    return token
  }

  return {
    account: readonly(account),
    completeCallback,
    displayName,
    errorMessage,
    getRuntimeAccessToken,
    inNativeApp: readonly(inNativeApp),
    initialize,
    isAuthenticated,
    refresh,
    signIn,
    signOut,
    status: readonly(status),
    syncSilently,
  }
}

function attachHostIdentityListener(resync: () => Promise<void>): void {
  if (!import.meta.client || hostIdentityListenerAttached)
    return
  hostIdentityListenerAttached = true
  window.addEventListener('ylf:identityChanged', () => {
    void resync()
  })
}

function normalizeConfigValue(value: string | undefined): string {
  return typeof value === 'string' ? value.trim() : ''
}
