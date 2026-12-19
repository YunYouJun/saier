import { shallowRef } from 'vue'
import { createStorageOAuth } from './storageOAuth'

export const subject = shallowRef<string>()
let browser: ReturnType<typeof createStorageOAuth> | undefined

/** Disconnect the storage grant when the host signs out or replaces its account. */
export function clearStorageAccount(): void {
  if (browser) {
    browser.clear()
    return
  }
  if (typeof sessionStorage !== 'undefined') {
    for (const key of Object.keys(sessionStorage)) {
      if (key.startsWith('saier.storage.v1:') || key.startsWith('saier.files.v1:'))
        sessionStorage.removeItem(key)
    }
  }
}

export function reconcileStorageAccount(uid: string): void {
  if (subject.value && subject.value !== uid)
    clearStorageAccount()
}

export function getStorageBrowser(endpoint: string, issuer: string, clientId = 'saier-web'): ReturnType<typeof createStorageOAuth> {
  return browser ??= createStorageOAuth(endpoint, issuer, sessionStorage, uid => subject.value = uid, clientId)
}
