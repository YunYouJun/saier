import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'
import { isSaierProjectStorageFile, normalizeSaierCloudStorageFileKind } from '../site/app/utils/cloudFileKind'
import {
  isOwnedSaierProjectFile,
  resolveCloudFileMaxBytes,
  SAIER_CLOUD_FALLBACK_MAX_BYTES,
} from '../site/app/utils/cloudQuota'

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')

function readRepoFile(path: string): string {
  return readFileSync(resolve(rootDir, path), 'utf8')
}

function readRepoJson(path: string): any {
  return JSON.parse(readRepoFile(path))
}

describe('studio cloud sync contract', () => {
  it('locks single saier-macos multi-resource OAuth, universal quota authority, and provider isolation', () => {
    const schema = readRepoJson('schemas/studio-cloud-sync.v1.json')

    expect(schema.schemaVersion).toBe(2)
    expect(schema.issuer).toBe('https://auth.yunle.fun/api/auth')
    expect(schema.oauthClient).toMatchObject({
      clientId: 'saier-macos',
      appId: 'saier',
      applicationType: 'native',
      publicClient: true,
      redirectUri: 'https://saier.yunle.fun/auth/macos/callback',
    })
    expect(schema.oauthClient.resourceGrants.platform).toMatchObject({
      resource: 'https://api.yunle.fun',
      scopes: ['openid', 'profile', 'offline_access'],
      storageNamespace: 'saier.production.macos.platform',
    })
    expect(schema.oauthClient.resourceGrants.storage).toMatchObject({
      resource: 'https://storage.yunle.fun',
      scopes: ['openid', 'offline_access', 'storage:read', 'storage:write'],
      storageNamespace: 'saier.production.macos.storage',
      prompt: 'consent',
      requireSameSubjectAsPlatform: true,
    })
    expect(schema.storagePolicy).toMatchObject({
      appId: 'saier',
      kind: 'studio-project',
      fileExtension: '.saier',
      contentType: 'application/vnd.saier.project',
      singleFileLimitAuthority: 'quota.singleFileLimitBytes',
      fallbackSingleFileLimitBytes: 209715200,
    })
    expect(schema.cloudProviders['yunlefun-storage']).toMatchObject({
      requiresActiveMembership: false,
      usesUniversalYunlefunQuota: true,
      gatewayEndpoint: 'https://api.yunle.fun/v1/storage',
    })
    expect(schema.cloudProviders['google-drive']).toMatchObject({
      requiresActiveMembership: true,
      usesUniversalYunlefunQuota: false,
      isolation: 'dedicated-provider-credentials-never-share-yunlefun-tokens',
    })
    expect(schema.storageGateway.endpoint).toBe('https://api.yunle.fun/v1/storage')
    expect(schema.membership.endpoint).toBe('https://api.yunle.fun/v1/account/membership')
  })

  it('honors server universal quota singleFileLimitBytes on web without a 200 MiB clamp', () => {
    const webComposable = readRepoFile('site/app/composables/useYunlefunCloudFiles.ts')
    expect(webComposable).toContain('quota.value?.singleFileLimitBytes')
    expect(webComposable).not.toContain('Math.min(configuredMax, quota.value?.singleFileLimitBytes ?? SAIER_CLOUD_FILE_MAX_BYTES, SAIER_CLOUD_FILE_MAX_BYTES)')
  })

  it('keeps desktop .saier studio-project files isolated from web project lists', () => {
    const normalized = normalizeSaierCloudStorageFileKind('studio-project', 'artwork.saier')
    expect(normalized).toBeUndefined()
    expect(isSaierProjectStorageFile(normalized)).toBe(false)
    expect(normalizeSaierCloudStorageFileKind(undefined, 'artwork.saier')).toBeUndefined()
  })

  it('resolves authoritative quota single-file limits and keeps post-downgrade legacy files manageable', () => {
    expect(resolveCloudFileMaxBytes(undefined, undefined)).toBe(SAIER_CLOUD_FALLBACK_MAX_BYTES)
    expect(resolveCloudFileMaxBytes(0, null)).toBe(SAIER_CLOUD_FALLBACK_MAX_BYTES)
    expect(resolveCloudFileMaxBytes(-10, Number.NaN)).toBe(SAIER_CLOUD_FALLBACK_MAX_BYTES)
    expect(resolveCloudFileMaxBytes(undefined, 150 * 1024 * 1024)).toBe(150 * 1024 * 1024)
    expect(resolveCloudFileMaxBytes(2 * 1024 * 1024 * 1024, 200 * 1024 * 1024)).toBe(2 * 1024 * 1024 * 1024)

    const oversizedLegacyFile = {
      app: 'saier',
      contentType: 'application/json',
      format: 'saier-project',
      reservationId: 'res-legacy-big',
      size: 600 * 1024 * 1024,
      userId: 'user-1',
    }
    expect(isOwnedSaierProjectFile(oversizedLegacyFile, 'user-1', 'saier-project')).toBe(true)
    expect(isOwnedSaierProjectFile({ ...oversizedLegacyFile, userId: 'user-2' }, 'user-1', 'saier-project')).toBe(false)
    expect(isOwnedSaierProjectFile({ ...oversizedLegacyFile, app: 'other' }, 'user-1', 'saier-project')).toBe(false)
    expect(isOwnedSaierProjectFile({ ...oversizedLegacyFile, contentType: 'application/octet-stream' }, 'user-1', 'saier-project')).toBe(false)
    expect(isOwnedSaierProjectFile({ ...oversizedLegacyFile, reservationId: '' }, 'user-1', 'saier-project')).toBe(false)
    expect(isOwnedSaierProjectFile({ ...oversizedLegacyFile, size: -1 }, 'user-1', 'saier-project')).toBe(false)
  })
})
