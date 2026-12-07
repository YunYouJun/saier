import { readFileSync } from 'node:fs'
import { describe, expect, it } from 'vitest'

const packageJson = JSON.parse(readFileSync(new URL('../package.json', import.meta.url), 'utf8'))
const gateway = readFileSync(new URL('../dev/Caddyfile', import.meta.url), 'utf8')
const launcher = readFileSync(new URL('../scripts/dev-site-sso.mjs', import.meta.url), 'utf8')

describe('local OAuth development entrypoint', () => {
  it('starts Saier behind its registered HTTPS origin', () => {
    expect(packageJson.scripts['dev:site:sso']).toBe('node scripts/dev-site-sso.mjs')
    expect(packageJson.scripts['dev:site:sso:trust']).toBe('caddy trust --address 127.0.0.1:2032')
    expect(launcher).toContain('const appOrigin = \'https://saier.yunle.localhost:3452\'')
    expect(launcher).toContain('NUXT_PUBLIC_YUNLEFUN_AUTH_CLIENT_ID: \'saier-web\'')
    expect(gateway).toContain('https://saier.yunle.localhost:3452')
    expect(gateway).toContain('reverse_proxy {$YUNLE_SAIER_UPSTREAM:127.0.0.1:8080}')
  })

  it('uses the isolated development OAuth issuer by default without CloudBase or sso-ticket', () => {
    expect(launcher).toContain('const developmentAuthOrigin = \'https://www.yunle.localhost:3000\'')
    expect(launcher).toMatch(/const developmentAuthIssuer = `\$\{developmentAuthOrigin\}\/api\/auth`/)
    expect(launcher).toContain('NUXT_PUBLIC_YUNLEFUN_AUTH_ISSUER: process.env.NUXT_PUBLIC_YUNLEFUN_AUTH_ISSUER ?? developmentAuthIssuer')
    expect(launcher).toContain('NUXT_PUBLIC_SAIER_STORAGE_ISSUER: process.env.NUXT_PUBLIC_SAIER_STORAGE_ISSUER ?? developmentAuthIssuer')
    expect(launcher).not.toContain('CLOUDBASE')
    expect(launcher).not.toContain('sso-ticket')
  })
})
