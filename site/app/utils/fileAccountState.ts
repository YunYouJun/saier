import { shallowRef } from 'vue'
import { createFileOAuth } from './fileOAuth'

export const subject = shallowRef<string>()
let browser: ReturnType<typeof createFileOAuth> | undefined

/** Disconnect the file grant when the host signs out or replaces its account. */
export function clearFileAccount(): void {
  if (browser) {
    browser.clear()
    return
  }
  if (typeof sessionStorage !== 'undefined') {
    for (const key of Object.keys(sessionStorage)) {
      if (key.startsWith('saier.files.v1:'))
        sessionStorage.removeItem(key)
    }
  }
}

export function reconcileFileAccount(uid: string): void {
  if (subject.value && subject.value !== uid)
    clearFileAccount()
}

export function getFileBrowser(endpoint: string, issuer: string): ReturnType<typeof createFileOAuth> {
  return browser ??= createFileOAuth(endpoint, issuer, sessionStorage, uid => subject.value = uid)
}
