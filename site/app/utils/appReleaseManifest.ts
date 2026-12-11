export type DesktopPlatform = 'macos' | 'windows' | 'linux' | 'unknown'

export const SAIER_RELEASE_BASE_URL = 'https://dl.yunle.fun/saier'
export const SAIER_RELEASE_REPO = 'YunYouJun/saier'
export const SAIER_RELEASE_FILE = 'studio-latest.json'
export const SAIER_RELEASES_URL = 'https://github.com/YunYouJun/saier/releases'
export const SAIER_HOMEPAGE_URL = 'https://www.yunle.fun/apps/saier'

export interface AppReleaseAsset {
  name: string
  url: string
  size: number
  sha256: string
}

export interface ReleaseDownloadEntry {
  key: string
  platform: DesktopPlatform | 'addon'
  shell?: 'native' | 'sdl3'
  format: string
  asset: AppReleaseAsset
  secondaryAsset?: AppReleaseAsset
}

export interface ReleaseDownloadsListing {
  desktop: ReleaseDownloadEntry[]
  extras: ReleaseDownloadEntry[]
}

export interface AppReleaseManifestV1 {
  schemaVersion: 1
  product: string
  tag: string
  version: string
  prerelease: boolean
  publishedAt: string
  homepage: string
  releaseUrl: string
  checksumsUrl: string
  assets: Record<string, AppReleaseAsset>
}

export interface ReleaseManifestLocation {
  baseUrl?: string
  repo?: string
  branch?: string
  file?: string
  expectedPrerelease?: boolean
}

export interface AppReleaseFetchOptions extends ReleaseManifestLocation {
  fetchImpl?: typeof fetch
  signal?: AbortSignal
  timeoutMs?: number
  totalTimeoutMs?: number
}

const SHA256_RE = /^[0-9a-f]{64}$/
// eslint-disable-next-line no-control-regex
const CONTROL_OR_WHITESPACE_RE = /[\u0000-\u001F\u007F\s]/

export function isSafeHttpUrl(url: unknown): url is string {
  if (typeof url !== 'string' || url.length === 0 || CONTROL_OR_WHITESPACE_RE.test(url))
    return false
  try {
    const parsed = new URL(url)
    if (parsed.protocol === 'https:')
      return url.startsWith('https://') && parsed.hostname.length > 0
    if (parsed.protocol === 'http:')
      return parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1'
    return false
  }
  catch {
    return false
  }
}

export function buildReleaseManifestUrls(options: ReleaseManifestLocation): string[] {
  const branch = options.branch ?? 'release-meta'
  const file = options.file ?? 'studio-latest.json'
  const urls: string[] = []

  const cleanBase = options.baseUrl?.trim().replace(/\/+$/, '')
  if (cleanBase)
    urls.push(`${cleanBase}/${file}`)

  const repo = options.repo?.trim()
  if (repo) {
    urls.push(
      `https://cdn.jsdelivr.net/gh/${repo}@${branch}/${file}`,
      `https://raw.githubusercontent.com/${repo}/${branch}/${file}`,
    )
  }

  return [...new Set(urls)]
}

export function detectDesktopPlatform(userAgent?: string): DesktopPlatform {
  const ua = (userAgent ?? (typeof navigator !== 'undefined' ? navigator.userAgent : '')).toLowerCase()
  if (ua.includes('mac os') || ua.includes('macintosh'))
    return 'macos'
  if (ua.includes('windows') || ua.includes('win64') || ua.includes('win32'))
    return 'windows'
  if (ua.includes('linux') && !ua.includes('android'))
    return 'linux'
  return 'unknown'
}

function isNonEmptyString(value: unknown): value is string {
  return typeof value === 'string' && value.length > 0
}

function parseReleaseAsset(input: unknown): AppReleaseAsset | null {
  if (!input || typeof input !== 'object')
    return null
  const raw = input as Record<string, unknown>
  if (
    !isNonEmptyString(raw.name)
    || !isSafeHttpUrl(raw.url)
    || typeof raw.size !== 'number'
    || !Number.isFinite(raw.size)
    || raw.size < 0
    || typeof raw.sha256 !== 'string'
    || !SHA256_RE.test(raw.sha256)
  ) {
    return null
  }
  return {
    name: raw.name,
    url: raw.url,
    size: raw.size,
    sha256: raw.sha256,
  }
}

export function parseAppReleaseManifest(input: unknown): AppReleaseManifestV1 | null {
  if (!input || typeof input !== 'object')
    return null
  const raw = input as Record<string, unknown>
  if (
    raw.schemaVersion !== 1
    || !isNonEmptyString(raw.product)
    || !isNonEmptyString(raw.tag)
    || !isNonEmptyString(raw.version)
    || typeof raw.prerelease !== 'boolean'
    || !isNonEmptyString(raw.publishedAt)
    || !isSafeHttpUrl(raw.homepage)
    || !isSafeHttpUrl(raw.releaseUrl)
    || !isSafeHttpUrl(raw.checksumsUrl)
    || !raw.assets
    || typeof raw.assets !== 'object'
    || Array.isArray(raw.assets)
  ) {
    return null
  }

  const assets: Record<string, AppReleaseAsset> = {}
  for (const [key, val] of Object.entries(raw.assets as Record<string, unknown>)) {
    const parsed = parseReleaseAsset(val)
    if (parsed)
      assets[key] = parsed
  }

  if (Object.keys(assets).length === 0)
    return null

  return {
    schemaVersion: 1,
    product: raw.product,
    tag: raw.tag,
    version: raw.version,
    prerelease: raw.prerelease,
    publishedAt: raw.publishedAt,
    homepage: raw.homepage,
    releaseUrl: raw.releaseUrl,
    checksumsUrl: raw.checksumsUrl,
    assets,
  }
}

export function pickRecommendedAsset(
  manifest: AppReleaseManifestV1,
  platform: DesktopPlatform,
): AppReleaseAsset | null {
  const { assets } = manifest
  if (platform === 'macos')
    return assets.macosNativeArm64Dmg ?? assets.macosNativeArm64Zip ?? assets.macosArm64Dmg ?? assets.macosArm64Zip ?? assets.macosX64Dmg ?? null
  if (platform === 'windows')
    return assets.windowsX64Installer ?? assets.windowsX64Exe ?? assets.windowsX64Zip ?? assets.windowsArm64Zip ?? null
  if (platform === 'linux')
    return assets.linuxX64AppImage ?? assets.linuxX64Cli ?? null
  return assets.macosNativeArm64Dmg ?? assets.macosArm64Dmg ?? assets.windowsX64Installer ?? assets.windowsX64Zip ?? null
}

export function listReleaseDownloads(manifest: AppReleaseManifestV1): ReleaseDownloadsListing {
  const { assets } = manifest
  const desktop: ReleaseDownloadEntry[] = []
  const extras: ReleaseDownloadEntry[] = []

  const hasNativeMac = Boolean(assets.macosNativeArm64Dmg || assets.macosNativeArm64Zip)
  const macPrimary = hasNativeMac
    ? (assets.macosNativeArm64Dmg ?? assets.macosNativeArm64Zip)
    : (assets.macosArm64Dmg ?? assets.macosArm64Zip ?? assets.macosX64Dmg)
  if (macPrimary) {
    const macSecondary = hasNativeMac
      ? (assets.macosNativeArm64Dmg && assets.macosNativeArm64Zip ? assets.macosNativeArm64Zip : undefined)
      : (assets.macosArm64Dmg && assets.macosArm64Zip ? assets.macosArm64Zip : undefined)
    desktop.push({
      key: 'macosArm64',
      platform: 'macos',
      shell: hasNativeMac ? 'native' : 'sdl3',
      format: macPrimary.name.endsWith('.dmg') ? 'DMG' : 'ZIP',
      asset: macPrimary,
      ...(macSecondary ? { secondaryAsset: macSecondary } : {}),
    })
  }

  if (hasNativeMac) {
    const macSdlPrimary = assets.macosArm64Dmg ?? assets.macosArm64Zip
    if (macSdlPrimary) {
      const macSdlSecondary = assets.macosArm64Dmg && assets.macosArm64Zip
        ? assets.macosArm64Zip
        : undefined
      desktop.push({
        key: 'macosSdlArm64',
        platform: 'macos',
        shell: 'sdl3',
        format: macSdlPrimary.name.endsWith('.dmg') ? 'DMG' : 'ZIP',
        asset: macSdlPrimary,
        ...(macSdlSecondary ? { secondaryAsset: macSdlSecondary } : {}),
      })
    }
  }

  const winPrimary = assets.windowsX64Installer ?? assets.windowsX64Exe ?? assets.windowsX64Zip ?? assets.windowsArm64Zip
  if (winPrimary) {
    const winSecondary = (assets.windowsX64Installer || assets.windowsX64Exe) && assets.windowsX64Zip
      ? assets.windowsX64Zip
      : undefined
    desktop.push({
      key: 'windowsX64',
      platform: 'windows',
      format: winPrimary.name.endsWith('.exe') ? 'EXE' : 'ZIP',
      asset: winPrimary,
      ...(winSecondary ? { secondaryAsset: winSecondary } : {}),
    })
  }

  if (assets.linuxX64Cli) {
    extras.push({
      key: 'linuxX64Cli',
      platform: 'linux',
      format: 'TAR.GZ',
      asset: assets.linuxX64Cli,
    })
  }

  if (assets.windowsX64Cli) {
    extras.push({
      key: 'windowsX64Cli',
      platform: 'windows',
      format: 'ZIP',
      asset: assets.windowsX64Cli,
    })
  }

  if (assets.blenderExtension) {
    extras.push({
      key: 'blenderExtension',
      platform: 'addon',
      format: 'ZIP',
      asset: assets.blenderExtension,
    })
  }

  return { desktop, extras }
}

export function formatAssetSize(bytes: number): string {
  if (!Number.isFinite(bytes) || bytes < 0)
    return '0 B'
  if (bytes >= 1024 * 1024)
    return `${(bytes / (1024 * 1024)).toFixed(1)} MB`
  if (bytes >= 1024)
    return `${(bytes / 1024).toFixed(1)} KB`
  return `${Math.round(bytes)} B`
}

export async function fetchAppReleaseManifest(
  options: AppReleaseFetchOptions,
): Promise<AppReleaseManifestV1 | null> {
  const fetcher = options.fetchImpl ?? (typeof fetch !== 'undefined' ? fetch : null)
  if (!fetcher)
    return null

  const urls = buildReleaseManifestUrls(options)
  if (urls.length === 0)
    return null

  const file = options.file ?? SAIER_RELEASE_FILE
  const expectedPrerelease = options.expectedPrerelease ?? (!file.toLowerCase().includes('prerelease') ? false : undefined)
  const perRequestTimeoutMs = options.timeoutMs ?? 6000
  const totalTimeoutMs = options.totalTimeoutMs ?? 8000
  const deadline = Date.now() + totalTimeoutMs

  for (let i = 0; i < urls.length; i += 1) {
    const url = urls[i]
    if (!url || options.signal?.aborted)
      break
    const remainingMs = deadline - Date.now()
    if (remainingMs <= 0)
      break

    const remainingUrls = urls.length - i
    const fairBudgetMs = Math.max(1, Math.floor(remainingMs / remainingUrls))
    const attemptTimeoutMs = Math.min(perRequestTimeoutMs, fairBudgetMs)
    const controller = new AbortController()
    const onAbort = () => controller.abort(options.signal?.reason)
    if (options.signal)
      options.signal.addEventListener('abort', onAbort, { once: true })
    const timer = setTimeout(() => controller.abort(), attemptTimeoutMs)

    try {
      const response = await fetcher(url, {
        headers: { accept: 'application/json' },
        signal: controller.signal,
      })
      if (!response.ok)
        continue
      const data: unknown = await response.json()
      const parsed = parseAppReleaseManifest(data)
      if (!parsed)
        continue
      if (expectedPrerelease !== undefined && parsed.prerelease !== expectedPrerelease)
        continue
      return parsed
    }
    catch {
      // Try next fallback URL cleanly.
    }
    finally {
      clearTimeout(timer)
      options.signal?.removeEventListener('abort', onAbort)
    }
  }
  return null
}
