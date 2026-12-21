export const SAIER_WEB_SUPPORT_ORIGIN = 'https://support.yunle.fun'
export const SAIER_WEB_SUPPORT_PRODUCT = 'saier'
export const SAIER_WEB_SUPPORT_URL = `${SAIER_WEB_SUPPORT_ORIGIN}/contact?v=1&product=${SAIER_WEB_SUPPORT_PRODUCT}&type=ticket&source=saier-web`

export interface WebDiagnosticLogEntry {
  time: number
  level: 'info' | 'warn' | 'error' | 'fatal'
  source?: string
  message: string
}

const MAX_WEB_LOG_ENTRIES = 100
const logBuffer: WebDiagnosticLogEntry[] = []
let captureInstalled = false

/**
 * Redacts tokens, secrets, email addresses, and URL queries/fragments from web diagnostic text.
 */
export function redactWebDiagnosticText(value: string): string {
  return value
    .replace(/(Authorization\s*[:=]\s*)Bearer\s+[\w.~+/=-]+/gi, '$1Bearer [redacted]')
    .replace(/Bearer\s+[\w.~+/=-]+/gi, 'Bearer [redacted]')
    .replace(/\beyJ[\w-]{10,}\.[\w-]{10,}\.[\w-]{10,}\b/g, '[redacted-token]')
    .replace(/((?:access[_-]?token|refresh[_-]?token|password|secret|cookie|session|token)\s*[:=]\s*)["']?[^\s,;&}"']+["']?/gi, '$1[redacted]')
    .replace(/(https?:\/\/[^\s"'<>?#]+)[?#][^\s"'<>]*/gi, '$1?[redacted]')
    .replace(/\b[\w.%+-]+@[\w.-]+\.[A-Z]{2,}\b/gi, '[redacted-email]')
    .slice(0, 480)
}

/**
 * Builds a sanitized YunLeFun Support contact URL carrying public context only.
 */
export function buildWebSupportUrl(version?: string, pageUrl?: string): string {
  const url = new URL('/contact', SAIER_WEB_SUPPORT_ORIGIN)
  url.searchParams.set('v', '1')
  url.searchParams.set('product', SAIER_WEB_SUPPORT_PRODUCT)
  url.searchParams.set('type', 'ticket')
  url.searchParams.set('source', 'saier-web')
  if (version?.trim())
    url.searchParams.set('appVersion', version.trim().replace(/^v/, '').slice(0, 32))
  if (pageUrl?.trim()) {
    try {
      const safePage = new URL(pageUrl)
      if (safePage.protocol === 'https:' || safePage.protocol === 'http:') {
        safePage.username = ''
        safePage.password = ''
        safePage.search = ''
        safePage.hash = ''
        url.searchParams.set('page', safePage.toString())
      }
    }
    catch {
      // Ignore invalid page URLs.
    }
  }
  return url.toString()
}

export function recordWebDiagnosticLog(
  level: WebDiagnosticLogEntry['level'],
  source: string,
  message: string,
): void {
  const cleanMessage = redactWebDiagnosticText(message.trim())
  if (!cleanMessage)
    return
  logBuffer.push({
    time: Date.now(),
    level,
    source: source.replace(/[^\w.:-]/g, '').slice(0, 48) || undefined,
    message: cleanMessage,
  })
  while (logBuffer.length > MAX_WEB_LOG_ENTRIES)
    logBuffer.shift()
}

export function getWebDiagnosticLogs(): readonly WebDiagnosticLogEntry[] {
  return [...logBuffer]
}

export function clearWebDiagnosticLogs(): void {
  logBuffer.length = 0
}

/**
 * Registers global `error` and `unhandledrejection` listeners once per browser session.
 */
export function installWebDiagnosticsCapture(): void {
  if (captureInstalled || typeof window === 'undefined')
    return
  captureInstalled = true
  window.addEventListener('error', (event) => {
    const loc = event.filename ? `${event.filename.split('/').pop()}:${event.lineno}` : 'window.error'
    recordWebDiagnosticLog('error', loc, event.message || 'Uncaught runtime error')
  })
  window.addEventListener('unhandledrejection', (event) => {
    const reason = event.reason instanceof Error
      ? `${event.reason.name}: ${event.reason.message}`
      : String(event.reason ?? 'Unhandled promise rejection')
    recordWebDiagnosticLog('error', 'unhandledrejection', reason)
  })
}

/**
 * Builds a redacted Support `schema: 2` diagnostics JSON string for web sessions.
 */
export function buildWebDiagnosticsJson(version = 'web'): string {
  const env: Record<string, string> = {}
  if (typeof window !== 'undefined') {
    env.viewport = `${window.innerWidth}x${window.innerHeight} dpr=${window.devicePixelRatio || 1}`
    env.page = `${window.location.origin}${window.location.pathname}`
  }
  if (typeof navigator !== 'undefined') {
    env.language = navigator.language || 'unknown'
    env.user_agent = redactWebDiagnosticText(navigator.userAgent).slice(0, 240)
  }
  return JSON.stringify({
    schema: 2,
    version: version.replace(/^v/, '').slice(0, 32) || 'web',
    platform: 'web-browser',
    environment: env,
    logs: [...logBuffer],
  }, null, 2)
}

/**
 * Triggers a client-side download of the redacted diagnostics JSON file.
 */
export function downloadWebDiagnosticsFile(version = 'web'): void {
  if (typeof document === 'undefined')
    return
  const json = buildWebDiagnosticsJson(version)
  const blob = new Blob([json], { type: 'application/json;charset=utf-8' })
  const href = URL.createObjectURL(blob)
  const anchor = document.createElement('a')
  anchor.href = href
  anchor.download = `saier-web-diagnostics-${Math.floor(Date.now() / 1000)}.json`
  document.body.appendChild(anchor)
  anchor.click()
  anchor.remove()
  window.setTimeout(() => URL.revokeObjectURL(href), 1000)
}
