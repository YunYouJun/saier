import { computed } from 'vue'
import { useRuntimeConfig } from '#imports'
import { clearFileAccount, getFileBrowser, reconcileFileAccount, subject } from '../utils/fileAccountState'
import { useYunlefunAuth } from './useYunlefunAuth'

/** The storage panel uses its own OAuth resource when the HTTP API is configured. */
export function useFileAccount() {
  const original = useYunlefunAuth()
  const config = useRuntimeConfig().public
  const enabled = Boolean(config.saierFilesApi)
  const browser = import.meta.client && enabled ? getFileBrowser(config.saierFilesApi, config.saierFilesIssuer) : undefined
  if (enabled && original.account.value)
    reconcileFileAccount(original.account.value.uid)
  const account = computed(() => enabled ? (subject.value ? { uid: subject.value } : null) : original.account.value)
  return {
    account,
    enabled,
    isAuthenticated: computed(() => Boolean(account.value)),
    getCloudbaseApp: original.getCloudbaseApp,
    clear: clearFileAccount,
    async signIn(mode: 'interactive', options?: { beforeRedirect?: () => Promise<void> | void }): Promise<boolean> {
      if (!enabled)
        return original.signIn(mode, options)
      if (!browser)
        return false
      await options?.beforeRedirect?.()
      await browser.begin(original.account.value?.uid)
      return false
    },
    complete: () => {
      if (!enabled || !browser)
        throw new Error('not_authenticated')
      return browser.complete(original.account.value?.uid)
    },
    async call(action: string, data: Record<string, unknown>): Promise<unknown> {
      if (!enabled || !browser)
        throw new Error('storage_unavailable')
      return browser.call(action, data)
    },
  }
}
