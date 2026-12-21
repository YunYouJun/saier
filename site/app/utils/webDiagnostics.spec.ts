import { beforeEach, describe, expect, it } from 'vitest'
import {
  buildWebDiagnosticsJson,
  buildWebSupportUrl,
  clearWebDiagnosticLogs,
  getWebDiagnosticLogs,
  recordWebDiagnosticLog,
  redactWebDiagnosticText,
  SAIER_WEB_SUPPORT_URL,
} from './webDiagnostics'

describe('webDiagnostics', () => {
  beforeEach(() => {
    clearWebDiagnosticLogs()
  })

  it('builds a sanitized support URL for saier-web without query secrets', () => {
    const url = buildWebSupportUrl('v0.4.0', 'https://saier.yunle.fun/?token=secret#frag')
    expect(url.startsWith('https://support.yunle.fun/contact?')).toBe(true)
    expect(url).toContain('product=saier')
    expect(url).toContain('source=saier-web')
    expect(url).toContain('appVersion=0.4.0')
    expect(url).not.toContain('secret')
    expect(url).not.toContain('frag')
    expect(SAIER_WEB_SUPPORT_URL).toContain('product=saier')
  })

  it('redacts sensitive tokens, emails, and query strings', () => {
    const clean = redactWebDiagnosticText('Bearer abc123 token=xyz artist@example.com https://api.yunle.fun/x?sig=999')
    expect(clean).not.toContain('abc123')
    expect(clean).not.toContain('xyz')
    expect(clean).not.toContain('artist@example.com')
    expect(clean).not.toContain('sig=999')
  })

  it('records bounded logs and produces schema 2 JSON', () => {
    for (let i = 0; i < 120; i++)
      recordWebDiagnosticLog('error', 'canvas.gl', `err ${i}`)
    expect(getWebDiagnosticLogs().length).toBe(100)
    const parsed = JSON.parse(buildWebDiagnosticsJson('0.4.0')) as { schema: number, platform: string, logs: unknown[] }
    expect(parsed.schema).toBe(2)
    expect(parsed.platform).toBe('web-browser')
    expect(parsed.logs.length).toBe(100)
  })
})
