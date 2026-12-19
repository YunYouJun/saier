import { computed } from 'vue'
import { useRuntimeConfig } from '#imports'
import { clearStorageAccount, getStorageBrowser, reconcileStorageAccount, subject } from '../utils/storageAccountState'
import { useYunlefunAuth } from './useYunlefunAuth'

/** Cloud storage composable backed by the dedicated OAuth 2.1 storage resource (`storage.yunle.fun`). */
export function useStorageAccount() {
  const original = useYunlefunAuth()
  const config = useRuntimeConfig().public
  const endpoint = String(config.saierStorageApi || 'https://api.yunle.fun/v1/storage').trim()
  const issuer = String(config.saierStorageIssuer || 'https://auth.yunle.fun/api/auth').trim()
  const clientId = String(config.yunlefunAuthClientId || config.yunlefunSsoClientId || 'saier-web').trim() || 'saier-web'
  const browser = import.meta.client && endpoint ? getStorageBrowser(endpoint, issuer, clientId) : undefined
  if (original.account.value)
    reconcileStorageAccount(original.account.value.uid)
  const account = computed(() => subject.value ? { uid: subject.value } : null)
  return {
    account,
    isAuthenticated: computed(() => Boolean(account.value)),
    clear: clearStorageAccount,
    async signIn(_mode: 'interactive', options?: { beforeRedirect?: () => Promise<void> | void }): Promise<boolean> {
      if (!browser)
        return false
      await options?.beforeRedirect?.()
      await browser.begin(original.account.value?.uid)
      return false
    },
    complete: () => {
      if (!browser)
        throw new Error('not_authenticated')
      return browser.complete(original.account.value?.uid)
    },
    async call(action: string, data: Record<string, unknown>): Promise<unknown> {
      if (!browser)
        throw new Error('storage_unavailable')
      return browser.call(action, data)
    },
  }
}
