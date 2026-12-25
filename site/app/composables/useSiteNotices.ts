import { shallowRef } from 'vue'

export interface SiteNoticeItem {
  id: number
  type: 'error' | 'warning' | 'info'
  title: string
  message?: string
}

export function extractErrorMessage(error: unknown): string | undefined {
  if (error instanceof Error && error.message)
    return error.message
  return typeof error === 'string' && error ? error : undefined
}

export function useSiteNotices(maxCount = 4) {
  const notices = shallowRef<SiteNoticeItem[]>([])
  let nextId = 0

  function show(type: SiteNoticeItem['type'], title: string, message?: string): void {
    const notice: SiteNoticeItem = {
      id: ++nextId,
      type,
      title,
      ...(message ? { message } : {}),
    }
    notices.value = [
      ...notices.value.filter(item => item.title !== title),
      notice,
    ].slice(-maxCount)
  }

  function close(id: number): void {
    notices.value = notices.value.filter(item => item.id !== id)
  }

  return {
    notices,
    show,
    close,
  }
}
