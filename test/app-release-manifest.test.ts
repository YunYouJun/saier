import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import { afterEach, describe, expect, it, vi } from 'vitest'
import {
  buildReleaseManifestUrls,
  detectDesktopPlatform,
  fetchAppReleaseManifest,
  formatAssetSize,
  listReleaseDownloads,
  parseAppReleaseManifest,
  pickRecommendedAsset,
} from '../site/app/utils/appReleaseManifest'

const tempDirs: string[] = []

afterEach(() => {
  for (const dir of tempDirs.splice(0))
    rmSync(dir, { recursive: true, force: true })
})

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

  it('generates SHA256SUMS.txt and studio-latest.json for stable and prerelease tags', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-release-manifest-'))
    tempDirs.push(dir)

    writeFileSync(join(dir, 'Saier-Studio-macos-arm64.dmg'), 'dmg-payload')
    writeFileSync(join(dir, 'Saier-Studio-windows-x86_64.zip'), 'win-payload')
    writeFileSync(join(dir, 'saier-studio-blender-bridge.zip'), 'blender-payload')

    const scriptPath = resolve(import.meta.dirname, '../scripts/generate-release-manifest.py')

    execFileSync('python3', [
      scriptPath,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v0.1.0',
      '--repo',
      'YunYouJun/saier',
    ])

    const sums = readFileSync(join(dir, 'SHA256SUMS.txt'), 'utf8')
    expect(sums).toContain('Saier-Studio-macos-arm64.dmg')
    expect(sums).toContain('Saier-Studio-windows-x86_64.zip')
    expect(sums).toContain('saier-studio-blender-bridge.zip')
    expect(sums).not.toContain('studio-latest.json')

    const stableRaw = JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown
    const stable = parseAppReleaseManifest(stableRaw)
    expect(stable).not.toBeNull()
    expect(stable!.version).toBe('0.1.0')
    expect(stable!.prerelease).toBe(false)
    expect(stable!.assets.macosArm64Dmg?.name).toBe('Saier-Studio-macos-arm64.dmg')
    expect(stable!.assets.windowsX64Zip?.name).toBe('Saier-Studio-windows-x86_64.zip')
    expect(stable!.assets.blenderExtension?.name).toBe('saier-studio-blender-bridge.zip')

    execFileSync('python3', [
      scriptPath,
      '--assets-dir',
      dir,
      '--tag',
      'studio-v0.2.0-beta.1',
      '--repo',
      'YunYouJun/saier',
    ])
    const preRaw = JSON.parse(readFileSync(join(dir, 'studio-latest.json'), 'utf8')) as unknown
    const pre = parseAppReleaseManifest(preRaw)
    expect(pre).not.toBeNull()
    expect(pre!.version).toBe('0.2.0-beta.1')
    expect(pre!.prerelease).toBe(true)
  })

  it('detects platform, formats sizes, and falls back from jsDelivr CDN to GitHub raw', async () => {
    expect(detectDesktopPlatform('Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7)')).toBe('macos')
    expect(detectDesktopPlatform('Mozilla/5.0 (Windows NT 10.0; Win64; x64)')).toBe('windows')
    expect(detectDesktopPlatform('Mozilla/5.0 (X11; Linux x86_64)')).toBe('linux')
    expect(formatAssetSize(10_085_907)).toBe('9.6 MB')
    expect(formatAssetSize(10_240)).toBe('10.0 KB')

    const urls = buildReleaseManifestUrls({ repo: 'YunYouJun/saier' })
    expect(urls).toEqual([
      'https://cdn.jsdelivr.net/gh/YunYouJun/saier@release-meta/studio-latest.json',
      'https://raw.githubusercontent.com/YunYouJun/saier/release-meta/studio-latest.json',
    ])

    const validManifest = {
      schemaVersion: 1,
      product: 'Saier Studio',
      tag: 'studio-v0.1.0',
      version: '0.1.0',
      prerelease: false,
      publishedAt: '2026-12-07T14:39:27Z',
      homepage: 'https://www.yunle.fun/apps/saier',
      releaseUrl: 'https://github.com/YunYouJun/saier/releases/tag/studio-v0.1.0',
      checksumsUrl: 'https://github.com/YunYouJun/saier/releases/download/studio-v0.1.0/SHA256SUMS.txt',
      assets: {
        macosArm64Dmg: {
          name: 'Saier-Studio-macos-arm64.dmg',
          url: 'https://example.com/Saier-Studio-macos-arm64.dmg',
          size: 10085907,
          sha256: '88660d24cf7c9ef9b271f0175991bb1a931a0b472d858f9ed879e23dbdfa05f2',
        },
        windowsX64Zip: {
          name: 'Saier-Studio-windows-x86_64.zip',
          url: 'https://example.com/Saier-Studio-windows-x86_64.zip',
          size: 9155929,
          sha256: '821f040e80be5aa86d53ac1d2d26cebb5a71c32de80d653537c92dc00ae30d9d',
        },
      },
    }

    const fetchMock = vi.fn<typeof fetch>()
      .mockResolvedValueOnce(new Response('blocked', { status: 503 }))
      .mockResolvedValueOnce(new Response(JSON.stringify(validManifest), { status: 200 }))

    const fetched = await fetchAppReleaseManifest({
      repo: 'YunYouJun/saier',
      fetchImpl: fetchMock,
    })

    expect(fetchMock).toHaveBeenCalledTimes(2)
    expect(fetched).not.toBeNull()
    expect(pickRecommendedAsset(fetched!, 'macos')?.name).toBe('Saier-Studio-macos-arm64.dmg')
    expect(pickRecommendedAsset(fetched!, 'windows')?.name).toBe('Saier-Studio-windows-x86_64.zip')

    const listed = listReleaseDownloads(fetched!)
    expect(listed.desktop.map(entry => entry.key)).toEqual(['macosArm64', 'windowsX64'])
    expect(listed.desktop[0]?.format).toBe('DMG')
    expect(listed.desktop[1]?.format).toBe('ZIP')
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
})
