import type { S3Adapter, S3ObjectHead, S3ObjectWithEtag, S3PutObjectParams } from '../scripts/publish-release-r2.ts'
import { Buffer } from 'node:buffer'
import { execFileSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  buildManifest,
  compareSemVer,
  isPrereleaseVersion,
  parseSemVer,
} from '../scripts/generate-release-manifest.ts'
import {
  planGitHubAssetUploads,
  updateReleaseMetaWorktree,
  validateR2Config,
} from '../scripts/publish-release-github.ts'
import {
  buildAwsCliEnv,
  ImmutabilityError,
  IMMUTABLE_CACHE_CONTROL,
  POINTER_CACHE_CONTROL,
  publishReleaseToS3,
} from '../scripts/publish-release-r2.ts'
import { useAppRelease } from '../site/app/composables/useAppRelease'
import {
  buildReleaseManifestUrls,
  detectDesktopPlatform,
  fetchAppReleaseManifest,
  formatAssetSize,
  listReleaseDownloads,
  parseAppReleaseManifest,
  pickRecommendedAsset,
  SAIER_RELEASE_BASE_URL,
  SAIER_RELEASE_REPO,
} from '../site/app/utils/appReleaseManifest'

const GENERATE_SCRIPT_PATH = resolve(import.meta.dirname, '../scripts/generate-release-manifest.ts')
const PUBLISH_GITHUB_SCRIPT_PATH = resolve(import.meta.dirname, '../scripts/publish-release-github.ts')

const ALL_SEVEN_ASSET_FILES: ReadonlyArray<readonly [string, string]> = [
  ['Saier-Native-macos-arm64.dmg', 'dmg-payload'],
  ['Saier-Native-macos-arm64.zip', 'mac-zip-payload'],
  ['Saier-Studio-windows-x86_64-setup.exe', 'win-setup-payload'],
  ['Saier-Studio-windows-x86_64.zip', 'win-zip-payload'],
  ['saier-studio-cli-linux-x86_64.tar.gz', 'linux-cli-payload'],
  ['saier-studio-cli-windows-x86_64.zip', 'win-cli-payload'],
  ['saier-studio-blender-bridge.zip', 'blender-payload'],
]

const tempDirs: string[] = []

afterEach(() => {
  vi.useRealTimers()
  vi.restoreAllMocks()
  for (const dir of tempDirs.splice(0))
    rmSync(dir, { recursive: true, force: true })
})

interface StoredR2Object {
  body: Uint8Array
  sha256: string
  size: number
  etag: string
  contentType: string
  cacheControl: string
}

interface MockS3Operation {
  op: 'head' | 'getSha256' | 'getWithEtag' | 'put'
  key: string
  cacheControl?: string
  ifMatch?: string
  ifNoneMatch?: string
}

function createMockR2Store(timeline: string[] = []) {
  const objects = new Map<string, StoredR2Object>()
  const ops: MockS3Operation[] = []
  let etagSeq = 0

  const s3: S3Adapter = {
    async headObject(key: string): Promise<S3ObjectHead | null> {
      ops.push({ op: 'head', key })
      timeline.push(`s3:head:${key}`)
      const obj = objects.get(key)
      if (!obj)
        return null
      return {
        key,
        etag: obj.etag,
        contentLength: obj.size,
      }
    },

    async getObjectSha256(key: string): Promise<string | null> {
      ops.push({ op: 'getSha256', key })
      timeline.push(`s3:getSha256:${key}`)
      return objects.get(key)?.sha256 ?? null
    },

    async getObjectWithEtag(key: string): Promise<S3ObjectWithEtag | null> {
      ops.push({ op: 'getWithEtag', key })
      timeline.push(`s3:getWithEtag:${key}`)
      const obj = objects.get(key)
      if (!obj)
        return null
      return {
        body: new TextDecoder().decode(obj.body),
        etag: obj.etag,
      }
    },

    async putObject(params: S3PutObjectParams): Promise<void> {
      const { key, filePath, body, contentType, cacheControl, ifMatch, ifNoneMatch } = params
      ops.push({ op: 'put', key, cacheControl, ifMatch, ifNoneMatch })
      timeline.push(`s3:put:${key}`)

      const existing = objects.get(key)
      if (ifNoneMatch === '*' && existing) {
        throw new ImmutabilityError(`Precondition failed (If-None-Match: *) for existing key '${key}'`)
      }
      if (ifMatch !== undefined && (!existing || existing.etag !== ifMatch)) {
        throw new ImmutabilityError(`Precondition failed (If-Match: ${ifMatch}) for key '${key}'`)
      }

      const bytes = filePath
        ? new Uint8Array(readFileSync(filePath))
        : typeof body === 'string'
          ? new TextEncoder().encode(body)
          : new Uint8Array(body ?? [])

      const sha256 = createHash('sha256').update(bytes).digest('hex')
      etagSeq += 1
      objects.set(key, {
        body: bytes,
        sha256,
        size: bytes.byteLength,
        etag: `"etag-${etagSeq}"`,
        contentType,
        cacheControl,
      })
    },
  }

  return { s3, objects, ops }
}

async function createLocalReleaseDir(options: {
  tag: string
  publishedAt?: string
  baseUrl?: string
  files?: ReadonlyArray<readonly [string, string]>
}) {
  const dir = mkdtempSync(join(tmpdir(), 'saier-release-local-'))
  tempDirs.push(dir)

  const files = options.files ?? ALL_SEVEN_ASSET_FILES
  for (const [name, content] of files)
    writeFileSync(join(dir, name), content)

  const baseUrl = options.baseUrl ?? `https://dl.yunle.fun/saier/${options.tag}`
  const { manifest, checksumsText } = await buildManifest({
    assetsDir: dir,
    tag: options.tag,
    repo: SAIER_RELEASE_REPO,
    baseUrl,
    publishedAt: options.publishedAt ?? '2026-12-08T10:00:00Z',
    requireAllRules: files.length === ALL_SEVEN_ASSET_FILES.length,
  })

  const manifestPath = join(dir, 'studio-latest.json')
  const checksumsPath = join(dir, 'SHA256SUMS.txt')
  writeFileSync(checksumsPath, checksumsText, 'utf8')
  writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')

  return { dir, manifestPath, checksumsPath, manifest }
}

function createHeadVerifierFromStore(
  objects: Map<string, StoredR2Object>,
  timeline: string[] = [],
  baseUrl = 'https://dl.yunle.fun',
): typeof fetch {
  return vi.fn<typeof fetch>(async (input, init) => {
    const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
    timeline.push(`fetch:${init?.method ?? 'GET'}:${url}`)
    const prefix = `${baseUrl.replace(/\/+$/, '')}/`
    const key = url.startsWith(prefix) ? url.slice(prefix.length) : url
    const obj = objects.get(key)
    if (!obj)
      return new Response('Not Found', { status: 404 })
    return new Response(null, {
      status: 200,
      headers: {
        'content-length': String(obj.size),
        'content-type': obj.contentType,
      },
    })
  })
}

function makeManifestFixture(overrides: Partial<{
  tag: string
  version: string
  prerelease: boolean
  publishedAt: string
  baseUrl: string
}> = {}) {
  const tag = overrides.tag ?? 'studio-v0.1.0'
  const version = overrides.version ?? '0.1.0'
  const prerelease = overrides.prerelease ?? false
  const publishedAt = overrides.publishedAt ?? '2026-12-07T14:39:27Z'
  const baseUrl = overrides.baseUrl ?? `https://dl.yunle.fun/saier/${tag}`

  return {
    schemaVersion: 1 as const,
    product: 'Saier Studio',
    tag,
    version,
    prerelease,
    publishedAt,
    homepage: 'https://www.yunle.fun/apps/saier',
    releaseUrl: `https://github.com/YunYouJun/saier/releases/tag/${tag}`,
    checksumsUrl: `${baseUrl}/SHA256SUMS.txt`,
    assets: {
      macosArm64Dmg: {
        name: 'Saier-Studio-macos-arm64.dmg',
        url: `${baseUrl}/Saier-Studio-macos-arm64.dmg`,
        size: 10_085_907,
        sha256: '88660d24cf7c9ef9b271f0175991bb1a931a0b472d858f9ed879e23dbdfa05f2',
      },
      windowsX64Zip: {
        name: 'Saier-Studio-windows-x86_64.zip',
        url: `${baseUrl}/Saier-Studio-windows-x86_64.zip`,
        size: 9_155_929,
        sha256: '821f040e80be5aa86d53ac1d2d26cebb5a71c32de80d653537c92dc00ae30d9d',
      },
    },
  }
}

describe('app release manifest standard v1', () => {
  it('declares required contract fields in schemas/app-release-manifest.v1.json', () => {
    const schemaPath = resolve(import.meta.dirname, '../schemas/app-release-manifest.v1.json')
    const schema = JSON.parse(readFileSync(schemaPath, 'utf8')) as {
      properties?: { schemaVersion?: { const?: number } }
      required?: string[]
    }
    expect(schema.properties?.schemaVersion?.const).toBe(1)
    expect(schema.required).toEqual(
      expect.arrayContaining([
        'schemaVersion',
        'product',
        'tag',
        'version',
        'prerelease',
        'publishedAt',
        'homepage',
        'releaseUrl',
        'checksumsUrl',
        'assets',
      ]),
    )
  })

  it('generates default GitHub Release URLs and SHA256SUMS.txt via node native TS', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-release-manifest-'))
    tempDirs.push(dir)

    writeFileSync(join(dir, 'Saier-Native-macos-arm64.dmg'), 'dmg-payload')
    writeFileSync(join(dir, 'Saier-Studio-windows-x86_64.zip'), 'win-payload')
    writeFileSync(join(dir, 'saier-studio-blender-bridge.zip'), 'blender-payload')

    execFileSync(process.execPath, [
      GENERATE_SCRIPT_PATH,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v0.1.0',
      '--repo',
      'YunYouJun/saier',
    ])

    const sums = readFileSync(join(dir, 'SHA256SUMS.txt'), 'utf8')
    expect(sums).toContain('Saier-Native-macos-arm64.dmg')
    expect(sums).toContain('Saier-Studio-windows-x86_64.zip')
    expect(sums).toContain('saier-studio-blender-bridge.zip')
    expect(sums).not.toContain('studio-latest.json')
    expect(sums).not.toContain('SHA256SUMS.txt')

    const stableRaw = JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown
    const stable = parseAppReleaseManifest(stableRaw)
    expect(stable).not.toBeNull()
    expect(stable!.version).toBe('0.1.0')
    expect(stable!.prerelease).toBe(false)
    expect(stable!.releaseUrl).toBe('https://github.com/YunYouJun/saier/releases/tag/studio-v0.1.0')
    expect(stable!.checksumsUrl).toBe('https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/SHA256SUMS.txt')
    expect(stable!.assets.macosNativeArm64Dmg?.url).toBe('https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/Saier-Native-macos-arm64.dmg')
    expect(stable!.assets.windowsX64Zip?.url).toBe('https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/Saier-Studio-windows-x86_64.zip')
    expect(stable!.assets.blenderExtension?.url).toBe('https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/saier-studio-blender-bridge.zip')
  })

  it('normalizes trailing slashes in --base-url while keeping releaseUrl on GitHub', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-release-baseurl-'))
    tempDirs.push(dir)

    writeFileSync(join(dir, 'Saier-Native-macos-arm64.dmg'), 'dmg-payload')
    writeFileSync(join(dir, 'saier-studio-blender-bridge.zip'), 'blender-payload')

    execFileSync(process.execPath, [
      GENERATE_SCRIPT_PATH,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v0.1.0',
      '--repo',
      'YunYouJun/saier',
      '--base-url',
      'https://dl.yunle.fun/saier/studio-v0.1.0/',
    ])

    const manifest = parseAppReleaseManifest(
      JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown,
    )
    expect(manifest).not.toBeNull()
    expect(manifest!.checksumsUrl).toBe('https://dl.yunle.fun/saier/studio-v0.1.0/SHA256SUMS.txt')
    expect(manifest!.assets.macosNativeArm64Dmg?.url).toBe('https://dl.yunle.fun/saier/studio-v0.1.0/Saier-Native-macos-arm64.dmg')
    expect(manifest!.assets.blenderExtension?.url).toBe('https://dl.yunle.fun/saier/studio-v0.1.0/saier-studio-blender-bridge.zip')
    expect(manifest!.releaseUrl).toBe('https://github.com/YunYouJun/saier/releases/tag/studio-v0.1.0')
  })

  it('classifies SemVer 2.0.0 build metadata vs prereleases and orders versions correctly', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-release-semver-'))
    tempDirs.push(dir)
    writeFileSync(join(dir, 'Saier-Native-macos-arm64.dmg'), 'dmg-payload')

    execFileSync(process.execPath, [
      GENERATE_SCRIPT_PATH,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v1.2.3+build-1',
      '--repo',
      'YunYouJun/saier',
    ])
    const buildManifest = parseAppReleaseManifest(
      JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown,
    )
    expect(buildManifest).not.toBeNull()
    expect(buildManifest!.version).toBe('1.2.3+build-1')
    expect(buildManifest!.prerelease).toBe(false)

    execFileSync(process.execPath, [
      GENERATE_SCRIPT_PATH,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v0.2.0-beta.1',
      '--repo',
      'YunYouJun/saier',
    ])
    const preManifest = parseAppReleaseManifest(
      JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown,
    )
    expect(preManifest).not.toBeNull()
    expect(preManifest!.version).toBe('0.2.0-beta.1')
    expect(preManifest!.prerelease).toBe(true)

    expect(isPrereleaseVersion('studio-v1.2.3+build-1')).toBe(false)
    expect(parseSemVer('studio-v1.2.3+build-1')).toEqual({
      major: 1,
      minor: 2,
      patch: 3,
      prerelease: [],
      build: 'build-1',
      version: '1.2.3',
    })
    expect(isPrereleaseVersion('studio-v0.2.0-beta.1')).toBe(true)

    const ordered = [
      '0.1.0',
      '0.2.0-alpha.1',
      '0.2.0-alpha.2',
      '0.2.0-beta.1',
      '0.2.0-beta.10',
      '0.2.0-rc.1',
      '0.2.0',
      '1.0.0',
    ]
    for (let i = 0; i < ordered.length; i += 1) {
      for (let j = 0; j < ordered.length; j += 1) {
        const expected = i < j ? -1 : i > j ? 1 : 0
        expect(compareSemVer(ordered[i]!, ordered[j]!)).toBe(expected)
      }
    }
    expect(compareSemVer('1.2.3+build-1', '1.2.3+build-2')).toBe(0)
    expect(compareSemVer('studio-v0.1.5', 'studio-v0.2.0')).toBe(-1)
    expect(compareSemVer('1.0.0-1', '1.0.0-alpha')).toBe(-1)
    expect(compareSemVer('1.0.0-rc.9007199254740993', '1.0.0-rc.9007199254740992')).toBe(1)
    expect(compareSemVer('1.0.0-rc.9007199254740992', '1.0.0-rc.9007199254740993')).toBe(-1)
    expect(compareSemVer('1.0.0-rc.9007199254740993', '1.0.0-rc.9007199254740993')).toBe(0)
  })

  it('enforces --require-all-rules when any artifact is missing and passes with all 7', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-release-rules-'))
    tempDirs.push(dir)

    for (const [name, content] of ALL_SEVEN_ASSET_FILES.slice(0, 6))
      writeFileSync(join(dir, name), content)

    expect(() => {
      execFileSync(process.execPath, [
        GENERATE_SCRIPT_PATH,
        '--assets-dir',
        dir,
        '--tag',
        'studio-v0.1.0',
        '--repo',
        'YunYouJun/saier',
        '--require-all-rules',
      ], { stdio: 'pipe' })
    }).toThrow(/Missing required release assets|blenderExtension/)

    const [seventhName, seventhContent] = ALL_SEVEN_ASSET_FILES[6]!
    writeFileSync(join(dir, seventhName), seventhContent)

    execFileSync(process.execPath, [
      GENERATE_SCRIPT_PATH,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v0.1.0',
      '--repo',
      'YunYouJun/saier',
      '--require-all-rules',
    ])

    const manifest = parseAppReleaseManifest(
      JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown,
    )
    expect(manifest).not.toBeNull()
    expect(Object.keys(manifest!.assets).sort()).toEqual([
      'blenderExtension',
      'linuxX64Cli',
      'macosNativeArm64Dmg',
      'macosNativeArm64Zip',
      'windowsX64Cli',
      'windowsX64Installer',
      'windowsX64Zip',
    ])
  })

  it('detects platform, formats sizes, and builds 3-tier manifest URLs with trailing slash normalization', () => {
    expect(detectDesktopPlatform('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe('macos')
    expect(detectDesktopPlatform('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toBe('windows')
    expect(detectDesktopPlatform('Mozilla/5.0 (X11; Linux x86_64)')).toBe('linux')
    expect(formatAssetSize(10_085_907)).toBe('9.6 MB')
    expect(formatAssetSize(10_240)).toBe('10.0 KB')

    expect(buildReleaseManifestUrls({
      baseUrl: SAIER_RELEASE_BASE_URL,
      repo: SAIER_RELEASE_REPO,
    })).toEqual([
      'https://dl.yunle.fun/saier/studio-latest.json',
      'https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json',
      'https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json',
    ])

    expect(buildReleaseManifestUrls({
      baseUrl: 'https://dl.yunle.fun/saier///',
      repo: SAIER_RELEASE_REPO,
    })).toEqual([
      'https://dl.yunle.fun/saier/studio-latest.json',
      'https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json',
      'https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json',
    ])
  })

  it('falls back across corrupt JSON, unsafe javascript: URLs, empty assets, and prerelease mismatch', async () => {
    const validManifest = makeManifestFixture()
    const unsafeManifest = {
      ...validManifest,
      assets: {
        macosArm64Dmg: {
          ...validManifest.assets.macosArm64Dmg,
          url: 'javascript:alert(1)',
        },
      },
    }
    const emptyAssetsManifest = {
      ...validManifest,
      assets: {},
    }
    const prereleaseOnStableManifest = {
      ...validManifest,
      tag: 'studio-v0.2.0-beta.1',
      version: '0.2.0-beta.1',
      prerelease: true,
    }

    // Corrupt JSON on primary -> unsafe URL on jsDelivr -> valid on raw
    const fetch1 = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(new Response('{corrupt json', { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(unsafeManifest), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(validManifest), { status: 200 }))

    const fetched1 = await fetchAppReleaseManifest({
      baseUrl: SAIER_RELEASE_BASE_URL,
      repo: SAIER_RELEASE_REPO,
      fetchImpl: fetch1,
    })
    expect(fetch1).toHaveBeenCalledTimes(3)
    expect(fetched1?.tag).toBe('studio-v0.1.0')
    expect(pickRecommendedAsset(fetched1!, 'macos')?.name).toBe('Saier-Studio-macos-arm64.dmg')
    expect(pickRecommendedAsset(fetched1!, 'windows')?.name).toBe('Saier-Studio-windows-x86_64.zip')

    const listed = listReleaseDownloads(fetched1!)
    expect(listed.desktop.map(entry => entry.key)).toEqual(['macosArm64', 'windowsX64'])
    expect(listed.desktop[0]?.format).toBe('DMG')
    expect(listed.desktop[1]?.format).toBe('ZIP')

    // Empty assets on primary -> prerelease:true on stable channel -> valid on raw
    const fetch2 = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(new Response(JSON.stringify(emptyAssetsManifest), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(prereleaseOnStableManifest), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(validManifest), { status: 200 }))

    const fetched2 = await fetchAppReleaseManifest({
      baseUrl: SAIER_RELEASE_BASE_URL,
      repo: SAIER_RELEASE_REPO,
      fetchImpl: fetch2,
    })
    expect(fetch2).toHaveBeenCalledTimes(3)
    expect(fetched2?.prerelease).toBe(false)
  })

  it('enforces totalTimeoutMs budget across fallback attempts', async () => {
    vi.useFakeTimers()
    const fetchMock = vi.fn<typeof fetch>((_url, init) => {
      return new Promise((_resolve, reject) => {
        const timer = setTimeout(() => {
          reject(new Error('unexpectedly completed without abort'))
        }, 500)
        init?.signal?.addEventListener('abort', () => {
          clearTimeout(timer)
          reject(new DOMException('The operation was aborted.', 'AbortError'))
        }, { once: true })
      })
    })

    const startedAt = Date.now()
    const pending = fetchAppReleaseManifest({
      baseUrl: SAIER_RELEASE_BASE_URL,
      repo: SAIER_RELEASE_REPO,
      fetchImpl: fetchMock,
      timeoutMs: 500,
      totalTimeoutMs: 40,
    })
    await vi.runAllTimersAsync()

    expect(await pending).toBeNull()
    expect(fetchMock).toHaveBeenCalledTimes(3)
    expect(Date.now() - startedAt).toBe(40)
  })

  it('splits totalTimeoutMs fairly so raw.githubusercontent.com still succeeds when the first two sources hang', async () => {
    vi.useFakeTimers()
    const validManifest = makeManifestFixture({ tag: 'studio-v0.2.0', version: '0.2.0' })
    const attemptedUrls: string[] = []
    const fetchMock = vi.fn<typeof fetch>((input, init) => {
      const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
      attemptedUrls.push(url)
      if (url.includes('raw.githubusercontent.com')) {
        return Promise.resolve(new Response(JSON.stringify(validManifest), { status: 200 }))
      }
      return new Promise((_resolve, reject) => {
        const timer = setTimeout(() => {
          reject(new Error('unexpectedly completed without abort'))
        }, 5000)
        init?.signal?.addEventListener('abort', () => {
          clearTimeout(timer)
          reject(new DOMException('The operation was aborted.', 'AbortError'))
        }, { once: true })
      })
    })

    const startedAt = Date.now()
    const pending = fetchAppReleaseManifest({
      baseUrl: SAIER_RELEASE_BASE_URL,
      repo: SAIER_RELEASE_REPO,
      fetchImpl: fetchMock,
      timeoutMs: 6000,
      totalTimeoutMs: 120,
    })
    await vi.runAllTimersAsync()
    const result = await pending

    expect(result?.tag).toBe('studio-v0.2.0')
    expect(fetchMock).toHaveBeenCalledTimes(3)
    expect(attemptedUrls[2]).toContain('raw.githubusercontent.com')
    expect(Date.now() - startedAt).toBe(80)
  })

  it('prefers Windows installer over portable zip and organizes CLI/Blender extras', () => {
    const manifest = parseAppReleaseManifest({
      schemaVersion: 1,
      product: 'Saier Studio',
      tag: 'studio-v0.2.0',
      version: '0.2.0',
      prerelease: false,
      publishedAt: '2026-12-08T10:00:00Z',
      homepage: 'https://www.yunle.fun/apps/saier',
      releaseUrl: 'https://github.com/YunYouJun/saier/releases/tag/studio-v0.2.0',
      checksumsUrl: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.2.0/SHA256SUMS.txt',
      assets: {
        macosArm64Dmg: {
          name: 'Saier-Studio-macos-arm64.dmg',
          url: 'https://example.com/Saier-Studio-macos-arm64.dmg',
          size: 10_000_000,
          sha256: 'a'.repeat(64),
        },
        macosArm64Zip: {
          name: 'Saier-Studio-macos-arm64.zip',
          url: 'https://example.com/Saier-Studio-macos-arm64.zip',
          size: 9_800_000,
          sha256: 'b'.repeat(64),
        },
        windowsX64Installer: {
          name: 'Saier-Studio-windows-x86_64-setup.exe',
          url: 'https://example.com/Saier-Studio-windows-x86_64-setup.exe',
          size: 8_900_000,
          sha256: 'c'.repeat(64),
        },
        windowsX64Zip: {
          name: 'Saier-Studio-windows-x86_64.zip',
          url: 'https://example.com/Saier-Studio-windows-x86_64.zip',
          size: 9_100_000,
          sha256: 'd'.repeat(64),
        },
        linuxX64Cli: {
          name: 'saier-studio-cli-linux-x86_64.tar.gz',
          url: 'https://example.com/saier-studio-cli-linux-x86_64.tar.gz',
          size: 4_300_000,
          sha256: 'e'.repeat(64),
        },
        blenderExtension: {
          name: 'saier-studio-blender-bridge.zip',
          url: 'https://example.com/saier-studio-blender-bridge.zip',
          size: 10_240,
          sha256: 'f'.repeat(64),
        },
      },
    })

    expect(manifest).not.toBeNull()
    expect(pickRecommendedAsset(manifest!, 'windows')?.name).toBe('Saier-Studio-windows-x86_64-setup.exe')
    const listed = listReleaseDownloads(manifest!)
    expect(listed.desktop[0]?.secondaryAsset?.name).toBe('Saier-Studio-macos-arm64.zip')
    expect(listed.desktop[1]?.asset.name).toBe('Saier-Studio-windows-x86_64-setup.exe')
    expect(listed.desktop[1]?.secondaryAsset?.name).toBe('Saier-Studio-windows-x86_64.zip')
    expect(listed.extras.map(entry => entry.key)).toEqual(['linuxX64Cli', 'blenderExtension'])
  })

  it('prefers macosNativeArm64Dmg over legacy macosArm64Dmg and emits a single macOS entry', () => {
    const manifest = parseAppReleaseManifest({
      schemaVersion: 1,
      product: 'Saier Studio',
      tag: 'studio-v0.3.0',
      version: '0.3.0',
      prerelease: false,
      publishedAt: '2026-12-11T00:00:00Z',
      homepage: 'https://www.yunle.fun/apps/saier',
      releaseUrl: 'https://github.com/YunYouJun/saier/releases/tag/studio-v0.3.0',
      checksumsUrl: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.3.0/SHA256SUMS.txt',
      assets: {
        macosNativeArm64Dmg: {
          name: 'Saier-Native-macos-arm64.dmg',
          url: 'https://example.com/Saier-Native-macos-arm64.dmg',
          size: 11_000_000,
          sha256: '1'.repeat(64),
        },
        macosNativeArm64Zip: {
          name: 'Saier-Native-macos-arm64.zip',
          url: 'https://example.com/Saier-Native-macos-arm64.zip',
          size: 10_800_000,
          sha256: '2'.repeat(64),
        },
        macosArm64Dmg: {
          name: 'Saier-Studio-macos-arm64.dmg',
          url: 'https://example.com/Saier-Studio-macos-arm64.dmg',
          size: 10_000_000,
          sha256: 'a'.repeat(64),
        },
        macosArm64Zip: {
          name: 'Saier-Studio-macos-arm64.zip',
          url: 'https://example.com/Saier-Studio-macos-arm64.zip',
          size: 9_800_000,
          sha256: 'd'.repeat(64),
        },
        windowsX64Installer: {
          name: 'Saier-Studio-windows-x86_64-setup.exe',
          url: 'https://example.com/Saier-Studio-windows-x86_64-setup.exe',
          size: 8_900_000,
          sha256: 'c'.repeat(64),
        },
      },
    })

    expect(manifest).not.toBeNull()
    expect(pickRecommendedAsset(manifest!, 'macos')?.name).toBe('Saier-Native-macos-arm64.dmg')
    const listed = listReleaseDownloads(manifest!)
    expect(listed.desktop.map(entry => entry.key)).toEqual(['macosArm64', 'windowsX64'])
    expect(listed.desktop[0]?.asset.name).toBe('Saier-Native-macos-arm64.dmg')
    expect(listed.desktop[0]?.secondaryAsset?.name).toBe('Saier-Native-macos-arm64.zip')
    expect(listed.desktop[1]?.asset.name).toBe('Saier-Studio-windows-x86_64-setup.exe')
    expect(listed.extras).toEqual([])

    // Native ZIP-only manifest still surfaces as the sole macOS entry without SDL3 duplicate
    const zipOnlyManifest = parseAppReleaseManifest({
      schemaVersion: 1,
      product: 'Saier Studio',
      tag: 'studio-v0.3.1',
      version: '0.3.1',
      prerelease: false,
      publishedAt: '2026-12-11T00:00:00Z',
      homepage: 'https://www.yunle.fun/apps/saier',
      releaseUrl: 'https://github.com/YunYouJun/saier/releases/tag/studio-v0.3.1',
      checksumsUrl: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.3.1/SHA256SUMS.txt',
      assets: {
        macosNativeArm64Zip: {
          name: 'Saier-Native-macos-arm64.zip',
          url: 'https://example.com/Saier-Native-macos-arm64.zip',
          size: 10_800_000,
          sha256: '2'.repeat(64),
        },
        macosArm64Zip: {
          name: 'Saier-Studio-macos-arm64.zip',
          url: 'https://example.com/Saier-Studio-macos-arm64.zip',
          size: 9_800_000,
          sha256: 'd'.repeat(64),
        },
      },
    })
    expect(zipOnlyManifest).not.toBeNull()
    expect(pickRecommendedAsset(zipOnlyManifest!, 'macos')?.name).toBe('Saier-Native-macos-arm64.zip')
    const zipListed = listReleaseDownloads(zipOnlyManifest!)
    expect(zipListed.desktop.map(entry => entry.key)).toEqual(['macosArm64'])
    expect(zipListed.desktop[0]?.format).toBe('ZIP')
    expect(zipListed.desktop[0]?.secondaryAsset).toBeUndefined()
    expect(zipListed.extras).toEqual([])
  })

  it('reuses cached manifest in useAppRelease and refreshes on force or maxAgeMs expiration', async () => {
    vi.useFakeTimers()
    vi.setSystemTime(new Date('2026-12-08T12:00:00Z'))

    const m1 = makeManifestFixture({ tag: 'studio-v0.1.0', version: '0.1.0' })
    const m2 = makeManifestFixture({ tag: 'studio-v0.2.0', version: '0.2.0' })
    const m3 = makeManifestFixture({ tag: 'studio-v0.3.0', version: '0.3.0' })

    const fetchMock = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(new Response(JSON.stringify(m1), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(m2), { status: 200 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(m3), { status: 200 }))

    const release = useAppRelease({
      baseUrl: SAIER_RELEASE_BASE_URL,
      repo: SAIER_RELEASE_REPO,
      fetchImpl: fetchMock,
      maxAgeMs: 5_000,
    })

    const first = await release.load()
    expect(first?.version).toBe('0.1.0')
    expect(release.loaded.value).toBe(true)
    expect(release.versionLabel.value).toBe('v0.1.0')
    expect(fetchMock).toHaveBeenCalledTimes(1)

    // Within maxAgeMs: returns cached manifest without hitting network
    vi.advanceTimersByTime(2_000)
    const cached = await release.load()
    expect(cached?.version).toBe('0.1.0')
    expect(fetchMock).toHaveBeenCalledTimes(1)

    // Explicit force: true bypasses cache
    const forced = await release.load({ force: true })
    expect(forced?.version).toBe('0.2.0')
    expect(release.versionLabel.value).toBe('v0.2.0')
    expect(fetchMock).toHaveBeenCalledTimes(2)

    // Elapsed >= maxAgeMs: auto-refreshes without force
    vi.advanceTimersByTime(5_000)
    const expired = await release.load()
    expect(expired?.version).toBe('0.3.0')
    expect(release.versionLabel.value).toBe('v0.3.0')
    expect(fetchMock).toHaveBeenCalledTimes(3)
  })
})

describe('publishReleaseToS3', () => {
  it('uploads immutable versioned artifacts, verifies public HEADs, then creates pointer without floating SHA256SUMS.txt', async () => {
    const timeline: string[] = []
    const { s3, objects, ops } = createMockR2Store(timeline)
    const fetchMock = createHeadVerifierFromStore(objects, timeline)
    const { dir, manifestPath, checksumsPath } = await createLocalReleaseDir({ tag: 'studio-v0.1.0' })

    const result = await publishReleaseToS3({
      assetsDir: dir,
      manifestPath,
      checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })

    expect(result).toMatchObject({
      promoted: true,
      reason: 'created',
      pointerKey: 'saier/studio-latest.json',
      tag: 'studio-v0.1.0',
      version: '0.1.0',
    })
    expect(result.skippedKeys).toEqual([])
    expect(result.uploadedKeys).toHaveLength(9) // 7 artifacts + SHA256SUMS.txt + versioned studio-latest.json

    // Must never write floating saier/SHA256SUMS.txt
    expect(objects.has('saier/SHA256SUMS.txt')).toBe(false)
    expect(objects.has('saier/studio-v0.1.0/SHA256SUMS.txt')).toBe(true)

    // Verify Cache-Control and preconditions for all putObject calls
    const putOps = ops.filter(op => op.op === 'put')
    const pointerPut = putOps.find(op => op.key === 'saier/studio-latest.json')
    expect(pointerPut).toEqual({
      op: 'put',
      key: 'saier/studio-latest.json',
      cacheControl: POINTER_CACHE_CONTROL,
      ifNoneMatch: '*',
      ifMatch: undefined,
    })

    const immutablePuts = putOps.filter(op => op.key !== 'saier/studio-latest.json')
    expect(immutablePuts).toHaveLength(9)
    expect(IMMUTABLE_CACHE_CONTROL).toContain('no-transform')
    for (const op of immutablePuts) {
      expect(op.ifNoneMatch).toBe('*')
      expect(op.cacheControl).toBe(IMMUTABLE_CACHE_CONTROL)
    }
    expect(fetchMock).toHaveBeenCalled()
    for (const [, init] of (fetchMock as unknown as { mock: { calls: Array<[unknown, RequestInit | undefined]> } }).mock.calls) {
      const headers = new Headers(init?.headers)
      expect(headers.get('accept-encoding')).toBe('identity')
    }

    // Strict ordering: all immutable puts -> all HEAD verifications -> channel pointer put
    const lastImmutableIdx = timeline.lastIndexOf('s3:put:saier/studio-v0.1.0/studio-latest.json')
    const firstHeadIdx = timeline.findIndex(entry => entry.startsWith('fetch:HEAD:'))
    const lastHeadIdx = timeline.findLastIndex(entry => entry.startsWith('fetch:HEAD:'))
    const pointerPutIdx = timeline.indexOf('s3:put:saier/studio-latest.json')

    expect(lastImmutableIdx).toBeGreaterThanOrEqual(0)
    expect(firstHeadIdx).toBeGreaterThan(lastImmutableIdx)
    expect(lastHeadIdx).toBeGreaterThanOrEqual(firstHeadIdx)
    expect(pointerPutIdx).toBeGreaterThan(lastHeadIdx)
  })

  it('is idempotent on same-tag retry and preserves original publishedAt', async () => {
    const { s3, objects } = createMockR2Store()
    const fetchMock = createHeadVerifierFromStore(objects)

    const first = await createLocalReleaseDir({
      tag: 'studio-v0.1.0',
      publishedAt: '2026-12-01T00:00:00Z',
    })
    await publishReleaseToS3({
      assetsDir: first.dir,
      manifestPath: first.manifestPath,
      checksumsPath: first.checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })

    const retry = await createLocalReleaseDir({
      tag: 'studio-v0.1.0',
      publishedAt: '2026-12-02T12:34:56Z',
    })
    const retryResult = await publishReleaseToS3({
      assetsDir: retry.dir,
      manifestPath: retry.manifestPath,
      checksumsPath: retry.checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })

    expect(retryResult).toMatchObject({
      promoted: false,
      reason: 'already-current',
      pointerKey: 'saier/studio-latest.json',
      tag: 'studio-v0.1.0',
      version: '0.1.0',
      uploadedKeys: [],
    })
    expect(retryResult.skippedKeys).toHaveLength(9)

    const remoteVersionManifest = JSON.parse(
      new TextDecoder().decode(objects.get('saier/studio-v0.1.0/studio-latest.json')!.body),
    ) as { publishedAt: string }
    const remotePointerManifest = JSON.parse(
      new TextDecoder().decode(objects.get('saier/studio-latest.json')!.body),
    ) as { publishedAt: string }
    expect(remoteVersionManifest.publishedAt).toBe('2026-12-01T00:00:00Z')
    expect(remotePointerManifest.publishedAt).toBe('2026-12-01T00:00:00Z')
  })

  it('throws ImmutabilityError and preserves online pointer if same-tag artifact bytes change', async () => {
    const { s3, objects } = createMockR2Store()
    const fetchMock = createHeadVerifierFromStore(objects)

    const initial = await createLocalReleaseDir({ tag: 'studio-v0.1.0' })
    await publishReleaseToS3({
      assetsDir: initial.dir,
      manifestPath: initial.manifestPath,
      checksumsPath: initial.checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })

    const pointerBefore = objects.get('saier/studio-latest.json')!
    const mutatedFiles = ALL_SEVEN_ASSET_FILES.map(([name, content]) =>
      name === 'Saier-Native-macos-arm64.dmg' ? [name, 'dmg-tamperd'] as const : [name, content] as const,
    )
    const tampered = await createLocalReleaseDir({
      tag: 'studio-v0.1.0',
      files: mutatedFiles,
    })

    await expect(publishReleaseToS3({
      assetsDir: tampered.dir,
      manifestPath: tampered.manifestPath,
      checksumsPath: tampered.checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })).rejects.toThrow(ImmutabilityError)

    const pointerAfter = objects.get('saier/studio-latest.json')!
    expect(pointerAfter.etag).toBe(pointerBefore.etag)
    expect(pointerAfter.sha256).toBe(pointerBefore.sha256)
  })

  it('enforces monotonic SemVer promotion and rejects downgrades with stale-version', async () => {
    const { s3, objects, ops } = createMockR2Store()
    const fetchMock = createHeadVerifierFromStore(objects)

    const v020 = await createLocalReleaseDir({ tag: 'studio-v0.2.0' })
    const res020 = await publishReleaseToS3({
      assetsDir: v020.dir,
      manifestPath: v020.manifestPath,
      checksumsPath: v020.checksumsPath,
      tag: 'studio-v0.2.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })
    expect(res020.promoted).toBe(true)
    const etag020 = objects.get('saier/studio-latest.json')!.etag

    // Older tag 0.1.5 must not downgrade studio-latest.json
    const v015 = await createLocalReleaseDir({ tag: 'studio-v0.1.5' })
    const res015 = await publishReleaseToS3({
      assetsDir: v015.dir,
      manifestPath: v015.manifestPath,
      checksumsPath: v015.checksumsPath,
      tag: 'studio-v0.1.5',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })
    expect(res015).toMatchObject({
      promoted: false,
      reason: 'stale-version',
      pointerKey: 'saier/studio-latest.json',
      tag: 'studio-v0.1.5',
      version: '0.1.5',
      currentVersion: '0.2.0',
      currentTag: 'studio-v0.2.0',
    })
    expect(objects.get('saier/studio-latest.json')!.etag).toBe(etag020)

    // Newer tag 0.3.0 upgrades pointer via ifMatch: etag020
    const v030 = await createLocalReleaseDir({ tag: 'studio-v0.3.0' })
    const res030 = await publishReleaseToS3({
      assetsDir: v030.dir,
      manifestPath: v030.manifestPath,
      checksumsPath: v030.checksumsPath,
      tag: 'studio-v0.3.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })
    expect(res030).toMatchObject({
      promoted: true,
      reason: 'upgraded',
      pointerKey: 'saier/studio-latest.json',
      tag: 'studio-v0.3.0',
      version: '0.3.0',
      previousVersion: '0.2.0',
      previousTag: 'studio-v0.2.0',
    })

    const upgradePut = ops.findLast(op => op.op === 'put' && op.key === 'saier/studio-latest.json')
    expect(upgradePut?.ifMatch).toBe(etag020)
    expect(upgradePut?.ifNoneMatch).toBeUndefined()
  })

  it('aborts without modifying channel pointer when public HEAD verification fails', async () => {
    const { s3, objects } = createMockR2Store()
    const failingFetch = vi.fn<typeof fetch>(async () => new Response('Not Found', { status: 404 }))
    const { dir, manifestPath, checksumsPath } = await createLocalReleaseDir({ tag: 'studio-v0.1.0' })

    await expect(publishReleaseToS3({
      assetsDir: dir,
      manifestPath,
      checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: failingFetch,
      maxVerifyAttempts: 2,
      verifyDelayMs: 0,
    })).rejects.toThrow(/HTTP 404/)

    expect(failingFetch).toHaveBeenCalledTimes(2)
    expect(objects.has('saier/studio-latest.json')).toBe(false)
    expect(objects.has('saier/studio-v0.1.0/studio-latest.json')).toBe(true)
  })

  it('publishes prerelease builds only to studio-prerelease.json without touching studio-latest.json', async () => {
    const { s3, objects, ops } = createMockR2Store()
    const fetchMock = createHeadVerifierFromStore(objects)

    const stable = await createLocalReleaseDir({ tag: 'studio-v0.1.0' })
    await publishReleaseToS3({
      assetsDir: stable.dir,
      manifestPath: stable.manifestPath,
      checksumsPath: stable.checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })

    const stablePointerBefore = objects.get('saier/studio-latest.json')!
    const opsCountBefore = ops.length

    const pre = await createLocalReleaseDir({ tag: 'studio-v0.2.0-rc.1' })
    const preResult = await publishReleaseToS3({
      assetsDir: pre.dir,
      manifestPath: pre.manifestPath,
      checksumsPath: pre.checksumsPath,
      tag: 'studio-v0.2.0-rc.1',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })

    expect(preResult).toMatchObject({
      promoted: true,
      reason: 'created',
      pointerKey: 'saier/studio-prerelease.json',
      tag: 'studio-v0.2.0-rc.1',
      version: '0.2.0-rc.1',
    })

    expect(objects.has('saier/studio-prerelease.json')).toBe(true)
    const stablePointerAfter = objects.get('saier/studio-latest.json')!
    expect(stablePointerAfter.etag).toBe(stablePointerBefore.etag)
    expect(ops.slice(opsCountBefore).some(op => op.op === 'put' && op.key === 'saier/studio-latest.json')).toBe(false)
  })

  it('configures buildAwsCliEnv defaults for R2/COS while respecting explicit AWS_DEFAULT_REGION', () => {
    const defaults = buildAwsCliEnv({})
    expect(defaults).toEqual({
      AWS_DEFAULT_REGION: 'auto',
      AWS_REQUEST_CHECKSUM_CALCULATION: 'when_required',
      AWS_RESPONSE_CHECKSUM_VALIDATION: 'when_required',
    })

    const preserved = buildAwsCliEnv({
      AWS_DEFAULT_REGION: 'ap-shanghai',
      AWS_ACCESS_KEY_ID: 'key-id',
    })
    expect(preserved).toEqual({
      AWS_ACCESS_KEY_ID: 'key-id',
      AWS_DEFAULT_REGION: 'ap-shanghai',
      AWS_REQUEST_CHECKSUM_CALCULATION: 'when_required',
      AWS_RESPONSE_CHECKSUM_VALIDATION: 'when_required',
    })

    const overridden = buildAwsCliEnv({ AWS_DEFAULT_REGION: 'ap-shanghai' }, 'weur')
    expect(overridden.AWS_DEFAULT_REGION).toBe('weur')
  })

  it('rejects manifests whose version or prerelease flag does not match the release tag', async () => {
    const { s3, objects, ops } = createMockR2Store()
    const fetchMock = createHeadVerifierFromStore(objects)

    const versionMismatch = await createLocalReleaseDir({ tag: 'studio-v0.2.0' })
    writeFileSync(
      versionMismatch.manifestPath,
      `${JSON.stringify({ ...versionMismatch.manifest, version: '0.1.0' }, null, 2)}\n`,
      'utf8',
    )
    await expect(publishReleaseToS3({
      assetsDir: versionMismatch.dir,
      manifestPath: versionMismatch.manifestPath,
      checksumsPath: versionMismatch.checksumsPath,
      tag: 'studio-v0.2.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })).rejects.toThrow(/Manifest version '0\.1\.0' does not match expected version '0\.2\.0'/)

    const prereleaseMismatch = await createLocalReleaseDir({ tag: 'studio-v0.2.0-rc.1' })
    writeFileSync(
      prereleaseMismatch.manifestPath,
      `${JSON.stringify({ ...prereleaseMismatch.manifest, prerelease: false }, null, 2)}\n`,
      'utf8',
    )
    await expect(publishReleaseToS3({
      assetsDir: prereleaseMismatch.dir,
      manifestPath: prereleaseMismatch.manifestPath,
      checksumsPath: prereleaseMismatch.checksumsPath,
      tag: 'studio-v0.2.0-rc.1',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })).rejects.toThrow(/Manifest prerelease \(false\) does not match expected prerelease \(true\)/)

    expect(ops).toEqual([])
    expect(objects.size).toBe(0)
  })

  it('rejects SHA256SUMS.txt with digest mismatches, missing assets, or stale extra entries', async () => {
    const { s3, objects, ops } = createMockR2Store()
    const fetchMock = createHeadVerifierFromStore(objects)

    // 1. Digest mismatch inside SHA256SUMS.txt
    const wrongDigest = await createLocalReleaseDir({ tag: 'studio-v0.2.0' })
    const originalSums = readFileSync(wrongDigest.checksumsPath, 'utf8')
    const tamperedSums = originalSums.replace(
      /^([0-9a-f]{64}) {2}(Saier-Native-macos-arm64\.dmg)$/m,
      `${'0'.repeat(64)}  $2`,
    )
    writeFileSync(wrongDigest.checksumsPath, tamperedSums, 'utf8')
    await expect(publishReleaseToS3({
      assetsDir: wrongDigest.dir,
      manifestPath: wrongDigest.manifestPath,
      checksumsPath: wrongDigest.checksumsPath,
      tag: 'studio-v0.2.0',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })).rejects.toThrow(/does not match artifact sha256/)

    // 2. Unexpected/stale extra entry in SHA256SUMS.txt
    const staleEntry = await createLocalReleaseDir({ tag: 'studio-v0.2.1' })
    const staleSums = `${readFileSync(staleEntry.checksumsPath, 'utf8')}${'a'.repeat(64)}  stale-artifact.zip\n`
    writeFileSync(staleEntry.checksumsPath, staleSums, 'utf8')
    await expect(publishReleaseToS3({
      assetsDir: staleEntry.dir,
      manifestPath: staleEntry.manifestPath,
      checksumsPath: staleEntry.checksumsPath,
      tag: 'studio-v0.2.1',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })).rejects.toThrow(/unexpected or stale entry 'stale-artifact\.zip'/)

    // 3. Missing manifest asset in SHA256SUMS.txt
    const missingEntry = await createLocalReleaseDir({ tag: 'studio-v0.2.2' })
    const missingSums = readFileSync(missingEntry.checksumsPath, 'utf8')
      .split('\n')
      .filter(line => !line.includes('Saier-Native-macos-arm64.dmg'))
      .join('\n')
    writeFileSync(missingEntry.checksumsPath, missingSums, 'utf8')
    await expect(publishReleaseToS3({
      assetsDir: missingEntry.dir,
      manifestPath: missingEntry.manifestPath,
      checksumsPath: missingEntry.checksumsPath,
      tag: 'studio-v0.2.2',
      s3,
      fetchImpl: fetchMock,
      verifyDelayMs: 0,
    })).rejects.toThrow(/missing entry for manifest asset 'Saier-Native-macos-arm64\.dmg'/)

    expect(ops).toEqual([])
    expect(objects.size).toBe(0)
  })

  it('aborts without promoting channel pointer when public HEAD 200 omits Content-Length', async () => {
    const { s3, objects } = createMockR2Store()
    const missingLengthFetch = vi.fn<typeof fetch>(async () => new Response(null, { status: 200 }))
    const { dir, manifestPath, checksumsPath } = await createLocalReleaseDir({ tag: 'studio-v0.1.0' })

    await expect(publishReleaseToS3({
      assetsDir: dir,
      manifestPath,
      checksumsPath,
      tag: 'studio-v0.1.0',
      s3,
      fetchImpl: missingLengthFetch,
      maxVerifyAttempts: 2,
      verifyDelayMs: 0,
    })).rejects.toThrow(/missing required Content-Length header/)

    expect(missingLengthFetch).toHaveBeenCalledTimes(2)
    expect(objects.has('saier/studio-latest.json')).toBe(false)
    expect(objects.has('saier/studio-v0.1.0/studio-latest.json')).toBe(true)
  })
})

describe('publish-release-github helpers', () => {
  describe('validateR2Config', () => {
    it('throws on partial RELEASE_S3_* secrets', async () => {
      await expect(validateR2Config({
        tag: 'studio-v0.1.0',
        env: {
          RELEASE_S3_ENDPOINT: 'https://example.r2.cloudflarestorage.com',
          RELEASE_S3_BUCKET: 'saier-release',
        },
        fetchImpl: vi.fn<typeof fetch>(),
      })).rejects.toThrow(/Incomplete R2\/S3 release secrets; missing: RELEASE_S3_ACCESS_KEY_ID, RELEASE_S3_SECRET_ACCESS_KEY/)
    })

    it('throws when RELEASE_REQUIRE_R2=true and all RELEASE_S3_* secrets are missing', async () => {
      await expect(validateR2Config({
        tag: 'studio-v0.1.0',
        env: {
          REQUIRE_R2: 'true',
        },
        fetchImpl: vi.fn<typeof fetch>(),
      })).rejects.toThrow(/RELEASE_REQUIRE_R2=true/)

      await expect(validateR2Config({
        tag: 'studio-v0.1.0',
        env: {
          RELEASE_REQUIRE_R2: 'true',
        },
        fetchImpl: vi.fn<typeof fetch>(),
      })).rejects.toThrow(/RELEASE_REQUIRE_R2=true/)
    })

    it('throws when RELEASE_DISABLE_GIT_META=true and all RELEASE_S3_* secrets are missing', async () => {
      await expect(validateR2Config({
        tag: 'studio-v0.1.0',
        env: {
          DISABLE_GIT_META: 'true',
        },
        fetchImpl: vi.fn<typeof fetch>(),
      })).rejects.toThrow(/RELEASE_DISABLE_GIT_META=true/)

      await expect(validateR2Config({
        tag: 'studio-v0.1.0',
        env: {
          RELEASE_DISABLE_GIT_META: 'true',
        },
        fetchImpl: vi.fn<typeof fetch>(),
      })).rejects.toThrow(/RELEASE_DISABLE_GIT_META=true/)
    })

    it('blocks GitHub-only release when R2 channel probe returns HTTP 200', async () => {
      const fetchMock = vi.fn<typeof fetch>(async () => new Response(null, { status: 200 }))

      await expect(validateR2Config({
        tag: 'studio-v0.2.0',
        env: {},
        fetchImpl: fetchMock,
      })).rejects.toThrow(/Refusing GitHub-only release: R2 production channel pointer https:\/\/dl\.yunle\.fun\/saier\/studio-latest\.json is already live \(HTTP 200\)/)

      expect(fetchMock).toHaveBeenCalledWith(
        'https://dl.yunle.fun/saier/studio-latest.json',
        expect.objectContaining({ method: 'HEAD' }),
      )

      const fetchPreMock = vi.fn<typeof fetch>(async () => new Response(null, { status: 200 }))
      await expect(validateR2Config({
        tag: 'studio-v0.2.0-rc.1',
        env: {},
        fetchImpl: fetchPreMock,
      })).rejects.toThrow(/studio-prerelease\.json is already live \(HTTP 200\)/)
    })

    it('falls back to r2Enabled=false when R2 probe returns 404 or throws network error', async () => {
      const fetch404 = vi.fn<typeof fetch>(async () => new Response('Not Found', { status: 404 }))
      const res404 = await validateR2Config({
        tag: 'studio-v0.1.0',
        env: {},
        fetchImpl: fetch404,
      })
      expect(res404).toMatchObject({
        r2Enabled: false,
        pointerFile: 'studio-latest.json',
        probeStatus: 404,
      })

      const fetchErr = vi.fn<typeof fetch>(async () => {
        throw new Error('network unreachable')
      })
      const resErr = await validateR2Config({
        tag: 'studio-v0.1.0-beta.1',
        env: {},
        fetchImpl: fetchErr,
      })
      expect(resErr).toMatchObject({
        r2Enabled: false,
        pointerFile: 'studio-prerelease.json',
        probeStatus: null,
      })
    })

    it('returns r2Enabled=true when all 4 RELEASE_S3_* secrets are present and writes --github-output via CLI', async () => {
      const env = {
        RELEASE_S3_ENDPOINT: 'https://example.r2.cloudflarestorage.com',
        RELEASE_S3_BUCKET: 'saier-release',
        RELEASE_S3_ACCESS_KEY_ID: 'key-id',
        RELEASE_S3_SECRET_ACCESS_KEY: 'secret-key',
      }
      const fetchMock = vi.fn<typeof fetch>()
      const res = await validateR2Config({
        tag: 'studio-v0.1.0',
        env,
        fetchImpl: fetchMock,
      })
      expect(res).toEqual({ r2Enabled: true })
      expect(fetchMock).not.toHaveBeenCalled()

      const dir = mkdtempSync(join(tmpdir(), 'saier-gh-output-'))
      tempDirs.push(dir)
      const ghOutputPath = join(dir, 'github-output.txt')
      execFileSync(process.execPath, [
        PUBLISH_GITHUB_SCRIPT_PATH,
        'validate-r2-config',
        '--tag',
        'studio-v0.1.0',
        '--github-output',
        ghOutputPath,
      ], {
        env: { ...process.env, ...env },
      })
      expect(readFileSync(ghOutputPath, 'utf8')).toBe('r2_enabled=true\n')
    })
  })

  describe('planGitHubAssetUploads', () => {
    it('plans uploads for new assets, deletes & reuploads starter placeholders, and skips matching uploaded assets', async () => {
      const dir = mkdtempSync(join(tmpdir(), 'saier-gh-plan-'))
      tempDirs.push(dir)

      writeFileSync(join(dir, 'a-new.zip'), 'new-content')
      writeFileSync(join(dir, 'b-starter.dmg'), 'starter-content')
      writeFileSync(join(dir, 'c-matching.zip'), 'matching-content')
      writeFileSync(join(dir, 'd-no-digest.tar.gz'), 'no-digest-content')

      const cHash = createHash('sha256').update('matching-content').digest('hex')
      const fetchMock = vi.fn<typeof fetch>(async (input) => {
        const url = typeof input === 'string' ? input : input instanceof URL ? input.toString() : input.url
        if (url === 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/d-no-digest.tar.gz')
          return new Response('no-digest-content', { status: 200 })
        return new Response('Not Found', { status: 404 })
      })

      const plan = await planGitHubAssetUploads({
        assetsDir: dir,
        remoteAssets: [
          {
            id: 101,
            name: 'b-starter.dmg',
            state: 'starter',
            size: 15,
          },
          {
            id: 102,
            name: 'c-matching.zip',
            state: 'uploaded',
            size: Buffer.byteLength('matching-content'),
            digest: `sha256:${cHash}`,
          },
          {
            id: 103,
            name: 'd-no-digest.tar.gz',
            state: 'uploaded',
            size: Buffer.byteLength('no-digest-content'),
            digest: null,
            browser_download_url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/d-no-digest.tar.gz',
          },
        ],
        fetchImpl: fetchMock,
      })

      expect(plan).toEqual({
        uploadPaths: [
          join(dir, 'a-new.zip'),
          join(dir, 'b-starter.dmg'),
        ],
        deleteAssetIds: ['101'],
        skippedNames: [
          'c-matching.zip',
          'd-no-digest.tar.gz',
        ],
      })
      expect(fetchMock).toHaveBeenCalledTimes(1)
    })

    it('aborts on size mismatch, digest mismatch, or downloaded SHA-256 mismatch without writing CLI outputs', async () => {
      const dir = mkdtempSync(join(tmpdir(), 'saier-gh-plan-err-'))
      tempDirs.push(dir)

      const filePath = join(dir, 'asset.zip')
      writeFileSync(filePath, 'local-payload')

      // 1. Size mismatch
      await expect(planGitHubAssetUploads({
        assetsDir: dir,
        remoteAssets: [
          {
            id: 201,
            name: 'asset.zip',
            state: 'uploaded',
            size: 999,
            digest: `sha256:${'0'.repeat(64)}`,
          },
        ],
      })).rejects.toThrow(/size 999 !=/)

      // 2. Remote sha256 digest mismatch
      await expect(planGitHubAssetUploads({
        assetsDir: dir,
        remoteAssets: [
          {
            id: 202,
            name: 'asset.zip',
            state: 'uploaded',
            size: Buffer.byteLength('local-payload'),
            digest: `sha256:${'0'.repeat(64)}`,
          },
        ],
      })).rejects.toThrow(/sha256/)

      // 3. Downloaded sha256 mismatch when remote.digest is absent
      const fetchMismatch = vi.fn<typeof fetch>(async () => new Response('wrong-payload', { status: 200 }))
      await expect(planGitHubAssetUploads({
        assetsDir: dir,
        remoteAssets: [
          {
            id: 203,
            name: 'asset.zip',
            state: 'uploaded',
            size: Buffer.byteLength('local-payload'),
            digest: null,
            browser_download_url: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/asset.zip',
          },
        ],
        fetchImpl: fetchMismatch,
      })).rejects.toThrow(/downloaded sha256/)

      // 4. CLI must fail non-zero and not write output files when validation throws
      const remoteJsonPath = join(dir, 'remote.json')
      const uploadListOut = join(dir, 'upload.txt')
      const deleteIdsOut = join(dir, 'delete.txt')
      writeFileSync(remoteJsonPath, JSON.stringify([
        {
          id: 204,
          name: 'asset.zip',
          state: 'uploaded',
          size: Buffer.byteLength('local-payload'),
          digest: `sha256:${'f'.repeat(64)}`,
        },
      ]), 'utf8')

      expect(() => {
        execFileSync(process.execPath, [
          PUBLISH_GITHUB_SCRIPT_PATH,
          'plan-github-assets',
          '--assets-dir',
          dir,
          '--remote-assets-json',
          remoteJsonPath,
          '--upload-list-out',
          uploadListOut,
          '--delete-ids-out',
          deleteIdsOut,
        ], { stdio: 'pipe' })
      }).toThrow()

      expect(() => readFileSync(uploadListOut, 'utf8')).toThrow()
      expect(() => readFileSync(deleteIdsOut, 'utf8')).toThrow()
    })
  })

  describe('updateReleaseMetaWorktree', () => {
    it('writes studio-latest.json + SHA256SUMS.txt for stable and only studio-prerelease.json for prerelease', async () => {
      const stableLocal = await createLocalReleaseDir({ tag: 'studio-v0.1.0' })
      const workDir = mkdtempSync(join(tmpdir(), 'saier-release-meta-work-'))
      tempDirs.push(workDir)

      const stableRes = await updateReleaseMetaWorktree({
        workDir,
        nextManifestPath: stableLocal.manifestPath,
        checksumsPath: stableLocal.checksumsPath,
      })
      expect(stableRes).toMatchObject({
        updated: true,
        targetFile: 'studio-latest.json',
      })
      expect(readFileSync(join(workDir, 'studio-latest.json'), 'utf8')).toBe(
        readFileSync(stableLocal.manifestPath, 'utf8'),
      )
      expect(readFileSync(join(workDir, 'SHA256SUMS.txt'), 'utf8')).toBe(
        readFileSync(stableLocal.checksumsPath, 'utf8'),
      )

      const preLocal = await createLocalReleaseDir({ tag: 'studio-v0.2.0-rc.1' })
      const preWorkDir = mkdtempSync(join(tmpdir(), 'saier-release-meta-pre-'))
      tempDirs.push(preWorkDir)

      const preRes = await updateReleaseMetaWorktree({
        workDir: preWorkDir,
        nextManifestPath: preLocal.manifestPath,
        checksumsPath: preLocal.checksumsPath,
      })
      expect(preRes).toMatchObject({
        updated: true,
        targetFile: 'studio-prerelease.json',
      })
      expect(readFileSync(join(preWorkDir, 'studio-prerelease.json'), 'utf8')).toBe(
        readFileSync(preLocal.manifestPath, 'utf8'),
      )
      expect(() => readFileSync(join(preWorkDir, 'SHA256SUMS.txt'), 'utf8')).toThrow()
      expect(() => readFileSync(join(preWorkDir, 'studio-latest.json'), 'utf8')).toThrow()
    })

    it('skips stale versions, skips identical tags idempotently, and rejects conflicting tags with equal SemVer', async () => {
      const workDir = mkdtempSync(join(tmpdir(), 'saier-release-meta-semver-'))
      tempDirs.push(workDir)

      const v123 = await createLocalReleaseDir({ tag: 'studio-v1.2.3' })
      await updateReleaseMetaWorktree({
        workDir,
        nextManifestPath: v123.manifestPath,
        checksumsPath: v123.checksumsPath,
      })
      const baselineJson = readFileSync(join(workDir, 'studio-latest.json'), 'utf8')
      const baselineSums = readFileSync(join(workDir, 'SHA256SUMS.txt'), 'utf8')

      // Stale version 1.2.0 must not downgrade
      const v120 = await createLocalReleaseDir({ tag: 'studio-v1.2.0' })
      const staleRes = await updateReleaseMetaWorktree({
        workDir,
        nextManifestPath: v120.manifestPath,
        checksumsPath: v120.checksumsPath,
      })
      expect(staleRes).toMatchObject({
        updated: false,
        reason: 'stale-version',
      })
      expect(readFileSync(join(workDir, 'studio-latest.json'), 'utf8')).toBe(baselineJson)
      expect(readFileSync(join(workDir, 'SHA256SUMS.txt'), 'utf8')).toBe(baselineSums)

      // Same tag 1.2.3 is idempotently skipped
      const v123Retry = await createLocalReleaseDir({
        tag: 'studio-v1.2.3',
        publishedAt: '2026-12-09T00:00:00Z',
      })
      const sameRes = await updateReleaseMetaWorktree({
        workDir,
        nextManifestPath: v123Retry.manifestPath,
        checksumsPath: v123Retry.checksumsPath,
      })
      expect(sameRes).toMatchObject({
        updated: false,
        reason: 'already-current',
      })
      expect(readFileSync(join(workDir, 'studio-latest.json'), 'utf8')).toBe(baselineJson)

      // Equal SemVer precedence with different tag (studio-v1.2.3 vs studio-v1.2.3+build-1) must fail
      const v123Build = await createLocalReleaseDir({ tag: 'studio-v1.2.3+build-1' })
      await expect(updateReleaseMetaWorktree({
        workDir,
        nextManifestPath: v123Build.manifestPath,
        checksumsPath: v123Build.checksumsPath,
      })).rejects.toThrow(/Refusing to overwrite release-meta studio-latest\.json: equal SemVer precedence.*studio-v1\.2\.3.*studio-v1\.2\.3\+build-1/)
      expect(readFileSync(join(workDir, 'studio-latest.json'), 'utf8')).toBe(baselineJson)
    })
  })

  it('reports prerelease status via is-prerelease CLI subcommand', () => {
    const stableOut = execFileSync(process.execPath, [
      PUBLISH_GITHUB_SCRIPT_PATH,
      'is-prerelease',
      '--tag',
      'studio-v1.2.3+build-1',
    ], { encoding: 'utf8' })
    expect(stableOut.trim()).toBe('false')

    const preOut = execFileSync(process.execPath, [
      PUBLISH_GITHUB_SCRIPT_PATH,
      'is-prerelease',
      '--tag',
      'studio-v0.2.0-beta.1',
    ], { encoding: 'utf8' })
    expect(preOut.trim()).toBe('true')

    const merchStableOut = execFileSync(process.execPath, [
      PUBLISH_GITHUB_SCRIPT_PATH,
      'is-prerelease',
      '--tag',
      'merch-v0.1.0+build-1',
      '--tag-prefix',
      'merch-v',
    ], { encoding: 'utf8' })
    expect(merchStableOut.trim()).toBe('false')

    const merchPreOut = execFileSync(process.execPath, [
      PUBLISH_GITHUB_SCRIPT_PATH,
      'is-prerelease',
      '--tag',
      'merch-v0.1.0-beta.1',
      '--tag-prefix',
      'merch-v',
    ], { encoding: 'utf8' })
    expect(merchPreOut.trim()).toBe('true')
  })

  describe('multi-app YunMerch (merch-v*) release support', () => {
    const MERCH_ASSET_RULES = [
      ['macosNativeArm64Dmg', 'YunMerch-macos-*.dmg'],
      ['macosNativeArm64Zip', 'YunMerch-macos-*.zip'],
      ['windowsX64Installer', 'YunMerch-windows-x86_64-setup.exe'],
      ['windowsX64Zip', 'YunMerch-windows-x86_64.zip'],
    ] as const

    const MERCH_ASSET_FILES = [
      ['YunMerch-macos-arm64.dmg', 'merch-dmg'],
      ['YunMerch-macos-arm64.zip', 'merch-mac-zip'],
      ['YunMerch-windows-x86_64-setup.exe', 'merch-win-setup'],
      ['YunMerch-windows-x86_64.zip', 'merch-win-zip'],
    ] as const

    async function createMerchReleaseDir(tag: string, baseUrl?: string) {
      const dir = mkdtempSync(join(tmpdir(), 'saier-merch-release-'))
      tempDirs.push(dir)
      for (const [name, content] of MERCH_ASSET_FILES)
        writeFileSync(join(dir, name), content)
      const { manifest, checksumsText } = await buildManifest({
        assetsDir: dir,
        tag,
        repo: SAIER_RELEASE_REPO,
        product: 'YunMerch',
        homepage: 'https://www.yunle.fun/apps/yunmerch',
        tagPrefix: 'merch-v',
        manifestName: 'clients-latest.json',
        baseUrl,
        rules: MERCH_ASSET_RULES,
        requireAllRules: true,
        publishedAt: '2026-12-28T09:00:00Z',
      })
      const manifestPath = join(dir, 'clients-latest.json')
      const checksumsPath = join(dir, 'SHA256SUMS.txt')
      writeFileSync(manifestPath, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
      writeFileSync(checksumsPath, checksumsText, 'utf8')
      return { dir, manifest, manifestPath, checksumsPath }
    }

    it('parses merch-v SemVer tags accurately', () => {
      expect(parseSemVer('merch-v0.1.0')).toMatchObject({ major: 0, minor: 1, patch: 0, prerelease: [], version: '0.1.0' })
      expect(parseSemVer('merch-v0.1.0-beta.1')).toMatchObject({ prerelease: ['beta', '1'], version: '0.1.0-beta.1' })
      expect(parseSemVer('merch-v0.1.0+build-1')).toMatchObject({ prerelease: [], build: 'build-1', version: '0.1.0' })
      expect(isPrereleaseVersion('merch-v0.1.0', 'merch-v')).toBe(false)
      expect(isPrereleaseVersion('merch-v0.1.0-beta.1', 'merch-v')).toBe(true)
      expect(isPrereleaseVersion('merch-v0.1.0+build-1', 'merch-v')).toBe(false)
    })

    it('publishes YunMerch stable and prerelease pointers to R2 under yunmerch/', async () => {
      const store = createMockR2Store()
      const stable = await createMerchReleaseDir('merch-v0.1.0', 'https://dl.yunle.fun/yunmerch/merch-v0.1.0')
      expect(stable.manifest.product).toBe('YunMerch')
      expect(stable.manifest.homepage).toBe('https://www.yunle.fun/apps/yunmerch')
      expect(stable.manifest.version).toBe('0.1.0')
      expect(Object.keys(stable.manifest.assets)).toEqual([
        'macosNativeArm64Dmg',
        'macosNativeArm64Zip',
        'windowsX64Installer',
        'windowsX64Zip',
      ])

      const stableRes = await publishReleaseToS3({
        assetsDir: stable.dir,
        manifestPath: stable.manifestPath,
        checksumsPath: stable.checksumsPath,
        tag: 'merch-v0.1.0',
        tagPrefix: 'merch-v',
        manifestName: 'clients-latest.json',
        prereleaseManifestName: 'clients-prerelease.json',
        appPrefix: 'yunmerch',
        publicBaseUrl: 'https://dl.yunle.fun',
        s3: store.s3,
        verifyPublic: false,
      })
      expect(stableRes.promoted).toBe(true)
      expect(stableRes.pointerKey).toBe('yunmerch/clients-latest.json')
      expect(store.objects.has('yunmerch/merch-v0.1.0/clients-latest.json')).toBe(true)
      expect(store.objects.has('yunmerch/clients-latest.json')).toBe(true)

      const pre = await createMerchReleaseDir('merch-v0.2.0-beta.1', 'https://dl.yunle.fun/yunmerch/merch-v0.2.0-beta.1')
      const preRes = await publishReleaseToS3({
        assetsDir: pre.dir,
        manifestPath: pre.manifestPath,
        checksumsPath: pre.checksumsPath,
        tag: 'merch-v0.2.0-beta.1',
        tagPrefix: 'merch-v',
        manifestName: 'clients-latest.json',
        prereleaseManifestName: 'clients-prerelease.json',
        appPrefix: 'yunmerch',
        publicBaseUrl: 'https://dl.yunle.fun',
        s3: store.s3,
        verifyPublic: false,
      })
      expect(preRes.promoted).toBe(true)
      expect(preRes.pointerKey).toBe('yunmerch/clients-prerelease.json')
      expect(store.objects.has('yunmerch/merch-v0.2.0-beta.1/clients-latest.json')).toBe(true)
      expect(store.objects.has('yunmerch/clients-prerelease.json')).toBe(true)
    })

    it('isolates YunMerch release-meta updates under yunmerch/ without touching root studio-latest.json', async () => {
      const workDir = mkdtempSync(join(tmpdir(), 'saier-merch-meta-'))
      tempDirs.push(workDir)
      writeFileSync(join(workDir, 'studio-latest.json'), '{"tag":"studio-v0.1.0"}\n', 'utf8')
      writeFileSync(join(workDir, 'SHA256SUMS.txt'), 'studio-sums\n', 'utf8')

      const merch = await createMerchReleaseDir('merch-v0.1.0')
      const res = await updateReleaseMetaWorktree({
        workDir,
        subdir: 'yunmerch',
        nextManifestPath: merch.manifestPath,
        checksumsPath: merch.checksumsPath,
        tagPrefix: 'merch-v',
        manifestName: 'clients-latest.json',
        prereleaseManifestName: 'clients-prerelease.json',
      })
      expect(res).toMatchObject({ updated: true, targetFile: 'clients-latest.json' })
      expect(readFileSync(join(workDir, 'studio-latest.json'), 'utf8')).toBe('{"tag":"studio-v0.1.0"}\n')
      expect(readFileSync(join(workDir, 'SHA256SUMS.txt'), 'utf8')).toBe('studio-sums\n')
      expect(readFileSync(join(workDir, 'yunmerch', 'clients-latest.json'), 'utf8')).toBe(
        readFileSync(merch.manifestPath, 'utf8'),
      )
      expect(readFileSync(join(workDir, 'yunmerch', 'SHA256SUMS.txt'), 'utf8')).toBe(
        readFileSync(merch.checksumsPath, 'utf8'),
      )

      const probe = await validateR2Config({
        tag: 'merch-v0.1.0',
        tagPrefix: 'merch-v',
        manifestName: 'clients-latest.json',
        prereleaseManifestName: 'clients-prerelease.json',
        appPrefix: 'yunmerch',
        env: {},
        fetchImpl: async () => new Response(null, { status: 404 }),
      })
      expect(probe.r2Enabled).toBe(false)
      expect(probe.probeUrl).toBe('https://dl.yunle.fun/yunmerch/clients-latest.json')
    })
  })
})
