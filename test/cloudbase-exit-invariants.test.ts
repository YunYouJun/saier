import { existsSync, readdirSync, readFileSync, statSync } from 'node:fs'
import { dirname, extname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')
const SCAN_EXTENSIONS = new Set(['.ts', '.tsx', '.js', '.mjs', '.vue'])

function collectFiles(dirPath: string): string[] {
  if (!existsSync(dirPath))
    return []
  const files: string[] = []
  for (const entry of readdirSync(dirPath)) {
    const fullPath = resolve(dirPath, entry)
    const stats = statSync(fullPath)
    if (stats.isDirectory())
      files.push(...collectFiles(fullPath))
    else if (SCAN_EXTENSIONS.has(extname(entry)))
      files.push(fullPath)
  }
  return files
}

describe('cloudbase exit invariants', () => {
  it('has removed legacy CloudBase directories, configs, and scripts', () => {
    expect(existsSync(resolve(rootDir, 'cloudbase'))).toBe(false)
    expect(existsSync(resolve(rootDir, 'cloudbaserc.json'))).toBe(false)
    expect(existsSync(resolve(rootDir, 'config/mcporter.json'))).toBe(false)
    expect(existsSync(resolve(rootDir, 'scripts/cleanup-yunlefun-test-data.mjs'))).toBe(false)
  })

  it('has removed CloudBase scripts and packages from manifests', () => {
    const rootPkg = JSON.parse(readFileSync(resolve(rootDir, 'package.json'), 'utf8')) as {
      scripts?: Record<string, string>
      dependencies?: Record<string, string>
      devDependencies?: Record<string, string>
    }
    expect(rootPkg.scripts?.['check:cloudbase']).toBeUndefined()
    expect(rootPkg.scripts?.['cleanup:yunlefun-test-data']).toBeUndefined()
    for (const depName of [...Object.keys(rootPkg.dependencies ?? {}), ...Object.keys(rootPkg.devDependencies ?? {})])
      expect(depName.startsWith('@cloudbase/')).toBe(false)

    const sitePkg = JSON.parse(readFileSync(resolve(rootDir, 'site/package.json'), 'utf8')) as {
      dependencies?: Record<string, string>
      devDependencies?: Record<string, string>
    }
    const siteDeps = { ...sitePkg.dependencies, ...sitePkg.devDependencies }
    expect(siteDeps['@cloudbase/js-sdk']).toBeUndefined()
    expect(siteDeps['@yunlefun/sso']).toBeUndefined()
    expect(siteDeps['@yunlefun/assets']).toBeUndefined()
  })

  it('keeps site runtime and nuxt config free of CloudBase references', () => {
    const forbiddenTokens = [
      '@cloudbase',
      'tcloudbase.com',
      'getCloudbaseApp',
      'callFunction',
      'yunlefunCloudbaseEnv',
      'saier-room-api',
      'saier-assets-api',
      'user-storage-api',
      'YunlefunCloudbase',
    ]
    const targetFiles = [
      resolve(rootDir, 'site/nuxt.config.ts'),
      resolve(rootDir, 'scripts/dev-site-sso.mjs'),
      ...collectFiles(resolve(rootDir, 'site/app')),
    ]
    expect(targetFiles.length).toBeGreaterThan(10)

    for (const filePath of targetFiles) {
      const content = readFileSync(filePath, 'utf8')
      for (const token of forbiddenTokens)
        expect(content, `${filePath} must not reference ${token}`).not.toContain(token)
      expect(content.toLowerCase(), `${filePath} must not mention cloudbase or sso-ticket`).not.toMatch(/cloudbase|sso-ticket/)
    }
  })
})
