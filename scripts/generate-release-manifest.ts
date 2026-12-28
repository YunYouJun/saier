#!/usr/bin/env node
/**
 * Generate deterministic SHA256SUMS.txt and app-release-manifest.v1 JSON.
 */

import { createHash } from 'node:crypto'
import { createReadStream } from 'node:fs'
import { mkdir, readdir, stat, writeFile } from 'node:fs/promises'
import { basename, dirname, join, resolve } from 'node:path'
import process from 'node:process'
import { pathToFileURL } from 'node:url'

export type ReleaseAssetRule = readonly [key: string, pattern: string]

export type ReleaseAssetRuleInput
  = | string
    | readonly [string, string]
    | { readonly key: string, readonly pattern: string }

export interface ReleaseAssetEntry {
  name: string
  url: string
  size: number
  sha256: string
}

export interface ReleaseManifestV1 {
  schemaVersion: 1
  product: string
  tag: string
  version: string
  prerelease: boolean
  publishedAt: string
  homepage: string
  releaseUrl: string
  checksumsUrl: string
  assets: Record<string, ReleaseAssetEntry>
}

export interface ParsedSemVer {
  major: number
  minor: number
  patch: number
  prerelease: string[]
  build: string | null
  version: string
}

export interface BuildManifestOptions {
  assetsDir: string
  tag: string
  repo: string
  product?: string
  homepage?: string
  tagPrefix?: string
  manifestName?: string
  checksumsName?: string
  baseUrl?: string
  rules?: readonly ReleaseAssetRuleInput[]
  requireAllRules?: boolean
  publishedAt?: string
  excludeNames?: readonly string[]
}

export interface BuildManifestResult {
  manifest: ReleaseManifestV1
  checksumsText: string
}

interface CliOptions {
  help?: boolean
  assetsDir?: string
  tag?: string
  repo?: string
  product: string
  homepage: string
  tagPrefix: string
  manifestName: string
  checksumsName: string
  baseUrl?: string
  manifestOut?: string
  checksumsOut?: string
  requireAllRules: boolean
  publishedAt?: string
  assetRules: string[]
}

/**
 * Default asset matching rules mapping manifest asset keys to filename globs.
 */
export const DEFAULT_ASSET_RULES: readonly ReleaseAssetRule[] = [
  ['macosNativeArm64Dmg', 'Saier-Native-macos-*.dmg'],
  ['macosNativeArm64Zip', 'Saier-Native-macos-*.zip'],
  ['windowsX64Installer', 'Saier-Studio-windows-x86_64-setup.exe'],
  ['windowsX64Zip', 'Saier-Studio-windows-x86_64.zip'],
  ['linuxX64Cli', 'saier-studio-cli-linux-x86_64.tar.gz'],
  ['windowsX64Cli', 'saier-studio-cli-windows-x86_64.zip'],
  ['blenderExtension', 'saier-studio-blender-bridge.zip'],
]

const SEMVER_CORE_RE = /^(0|[1-9]\d*)\.(0|[1-9]\d*)\.(0|[1-9]\d*)$/
const SEMVER_PRERELEASE_ID_RE = /^[0-9a-z-]+$/i
const SEMVER_NUMERIC_ID_RE = /^(?:0|[1-9]\d*)$/
const DIGITS_ONLY_RE = /^\d+$/

function hasWhitespaceOrControlChars(value: string): boolean {
  if (/\s/.test(value))
    return true
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i)
    if (code < 0x20 || code === 0x7F)
      return true
  }
  return false
}

/**
 * Strip the configured tag prefix (or leading `v`) from a Git tag.
 */
export function normalizeVersion(tag: string, tagPrefix = 'studio-v'): string {
  if (typeof tag !== 'string' || !tag)
    throw new Error('tag must be a non-empty string')
  if (tagPrefix && tag.startsWith(tagPrefix))
    return tag.slice(tagPrefix.length)
  if (tag.startsWith('v'))
    return tag.slice(1)
  return tag
}

const APP_TAG_PREFIX_RE = /^[a-z][a-z0-9-]*-v(?=\d)/

/**
 * Parse a SemVer 2.0.0 string (stripping optional `<app>-v` / `v` prefix and `+build` metadata
 * before splitting `-prerelease` so build metadata like `+build-1` is never misread as prerelease).
 */
export function parseSemVer(raw: string, tagPrefix?: string): ParsedSemVer {
  if (typeof raw !== 'string')
    throw new TypeError(`Invalid SemVer version: ${String(raw)}`)

  let stripped = raw.trim()
  if (tagPrefix && stripped.startsWith(tagPrefix))
    stripped = stripped.slice(tagPrefix.length)
  else if (APP_TAG_PREFIX_RE.test(stripped))
    stripped = stripped.replace(APP_TAG_PREFIX_RE, '')
  else if (stripped.startsWith('v'))
    stripped = stripped.slice(1)

  if (!stripped)
    throw new Error(`Invalid SemVer version: '${raw}'`)

  const plusIndex = stripped.indexOf('+')
  let build: string | null = null
  let withoutBuild = stripped
  if (plusIndex >= 0) {
    build = stripped.slice(plusIndex + 1)
    withoutBuild = stripped.slice(0, plusIndex)
    if (!build || !build.split('.').every(part => part.length > 0 && SEMVER_PRERELEASE_ID_RE.test(part)))
      throw new Error(`Invalid SemVer build metadata in '${raw}'`)
  }

  const dashIndex = withoutBuild.indexOf('-')
  const core = dashIndex >= 0 ? withoutBuild.slice(0, dashIndex) : withoutBuild
  const prereleaseRaw = dashIndex >= 0 ? withoutBuild.slice(dashIndex + 1) : ''

  const coreMatch = SEMVER_CORE_RE.exec(core)
  if (!coreMatch)
    throw new Error(`Invalid SemVer core version in '${raw}'`)

  let prerelease: string[] = []
  if (dashIndex >= 0) {
    if (!prereleaseRaw)
      throw new Error(`Empty SemVer prerelease section in '${raw}'`)
    prerelease = prereleaseRaw.split('.')
    for (const id of prerelease) {
      if (!id || !SEMVER_PRERELEASE_ID_RE.test(id))
        throw new Error(`Invalid SemVer prerelease identifier '${id}' in '${raw}'`)
      if (DIGITS_ONLY_RE.test(id) && !SEMVER_NUMERIC_ID_RE.test(id))
        throw new Error(`Leading zero in numeric SemVer prerelease identifier '${id}' in '${raw}'`)
    }
  }

  return {
    major: Number(coreMatch[1]),
    minor: Number(coreMatch[2]),
    patch: Number(coreMatch[3]),
    prerelease,
    build,
    version: withoutBuild,
  }
}

/**
 * Compare two SemVer 2.0.0 version strings or parsed objects.
 * Build metadata is ignored per SemVer 2.0.0 precedence rules.
 */
export function compareSemVer(a: string | ParsedSemVer, b: string | ParsedSemVer): -1 | 0 | 1 {
  const pa = typeof a === 'string' ? parseSemVer(a) : a
  const pb = typeof b === 'string' ? parseSemVer(b) : b

  if (pa.major !== pb.major)
    return pa.major < pb.major ? -1 : 1
  if (pa.minor !== pb.minor)
    return pa.minor < pb.minor ? -1 : 1
  if (pa.patch !== pb.patch)
    return pa.patch < pb.patch ? -1 : 1

  const aPre = pa.prerelease
  const bPre = pb.prerelease
  if (aPre.length === 0 && bPre.length === 0)
    return 0
  if (aPre.length === 0)
    return 1
  if (bPre.length === 0)
    return -1

  const minLen = Math.min(aPre.length, bPre.length)
  for (let i = 0; i < minLen; i += 1) {
    const idA = aPre[i]
    const idB = bPre[i]
    if (idA === undefined || idB === undefined)
      continue
    if (idA === idB)
      continue

    const isNumA = SEMVER_NUMERIC_ID_RE.test(idA)
    const isNumB = SEMVER_NUMERIC_ID_RE.test(idB)
    if (isNumA && isNumB) {
      const numA = BigInt(idA)
      const numB = BigInt(idB)
      if (numA !== numB)
        return numA < numB ? -1 : 1
      continue
    }
    if (isNumA !== isNumB)
      return isNumA ? -1 : 1

    return idA < idB ? -1 : 1
  }

  if (aPre.length === bPre.length)
    return 0
  return aPre.length < bPre.length ? -1 : 1
}

/**
 * Return true when a version or tag represents a SemVer pre-release.
 */
export function isPrereleaseVersion(version: string, tagPrefix?: string): boolean {
  return parseSemVer(version, tagPrefix).prerelease.length > 0
}

/**
 * Parse `KEY=GLOB` asset rule strings into `[key, pattern]` pairs.
 */
export function parseAssetRules(rawRules?: readonly ReleaseAssetRuleInput[]): ReleaseAssetRule[] {
  if (!rawRules || rawRules.length === 0)
    return DEFAULT_ASSET_RULES.map(([key, pattern]) => [key, pattern] as const)

  const parsed: ReleaseAssetRule[] = []
  for (const item of rawRules) {
    if (Array.isArray(item) && item.length === 2) {
      const key = String(item[0]).trim()
      const pattern = String(item[1]).trim()
      if (!key || !pattern)
        throw new Error(`invalid asset rule '${JSON.stringify(item)}': empty key or pattern`)
      parsed.push([key, pattern] as const)
      continue
    }
    if (item && typeof item === 'object' && 'key' in item && 'pattern' in item) {
      const key = String(item.key).trim()
      const pattern = String(item.pattern).trim()
      if (!key || !pattern)
        throw new Error(`invalid asset rule '${JSON.stringify(item)}': empty key or pattern`)
      parsed.push([key, pattern] as const)
      continue
    }
    if (typeof item !== 'string' || !item.includes('='))
      throw new Error(`invalid --asset-rule '${String(item)}': expected KEY=PATTERN`)
    const eqIndex = item.indexOf('=')
    const key = item.slice(0, eqIndex).trim()
    const pattern = item.slice(eqIndex + 1).trim()
    if (!key || !pattern)
      throw new Error(`invalid --asset-rule '${item}': empty key or pattern`)
    parsed.push([key, pattern] as const)
  }
  return parsed
}

/**
 * Stream a file and compute its lowercase hex SHA-256 digest.
 */
export async function sha256File(filePath: string): Promise<string> {
  const hash = createHash('sha256')
  for await (const chunk of createReadStream(filePath))
    hash.update(chunk)
  return hash.digest('hex')
}

/**
 * Match a filename against a shell-style glob pattern (`*`, `?`, `[...]`).
 */
function matchGlob(filename: string, pattern: string): boolean {
  let regex = '^'
  for (let i = 0; i < pattern.length; i += 1) {
    const ch = pattern[i]
    if (ch === undefined)
      continue
    if (ch === '*') {
      regex += '.*'
    }
    else if (ch === '?') {
      regex += '.'
    }
    else if (ch === '[') {
      let j = i + 1
      if (j < pattern.length && (pattern[j] === '!' || pattern[j] === '^'))
        j += 1
      if (j < pattern.length && pattern[j] === ']')
        j += 1
      while (j < pattern.length && pattern[j] !== ']')
        j += 1
      if (j >= pattern.length) {
        regex += '\\['
      }
      else {
        let stuff = pattern.slice(i + 1, j).replace(/\\/g, '\\\\')
        if (stuff.startsWith('!'))
          stuff = `^${stuff.slice(1)}`
        else if (stuff.startsWith('^'))
          stuff = `\\^${stuff.slice(1)}`
        regex += `[${stuff}]`
        i = j
      }
    }
    else {
      regex += ch.replace(/[.+^${}()|\\]/g, '\\$&')
    }
  }
  regex += '$'
  return new RegExp(regex).test(filename)
}

/**
 * Validate that a URL uses HTTPS or a local loopback HTTP test endpoint.
 */
export function assertSafeUrl(rawUrl: string, label = 'URL'): string {
  if (typeof rawUrl !== 'string' || !rawUrl || hasWhitespaceOrControlChars(rawUrl))
    throw new Error(`Unsafe or empty ${label}: '${String(rawUrl)}'`)

  let parsed: URL
  try {
    parsed = new URL(rawUrl)
  }
  catch {
    throw new Error(`Invalid ${label}: '${rawUrl}'`)
  }

  const isHttps = parsed.protocol === 'https:'
  const isLocalHttp = parsed.protocol === 'http:'
    && (parsed.hostname === 'localhost' || parsed.hostname === '127.0.0.1' || parsed.hostname === '[::1]')

  if (!isHttps && !isLocalHttp)
    throw new Error(`Disallowed ${label} protocol/host '${rawUrl}': must be https:// or http://localhost|127.0.0.1`)

  return rawUrl
}

/**
 * Build deterministic SHA256SUMS.txt text and an `app-release-manifest.v1` JSON object.
 */
export async function buildManifest(options: BuildManifestOptions): Promise<BuildManifestResult> {
  const {
    assetsDir,
    tag,
    repo,
    product = 'Saier Studio',
    homepage = 'https://www.yunle.fun/apps/saier',
    tagPrefix = 'studio-v',
    manifestName = 'studio-latest.json',
    checksumsName = 'SHA256SUMS.txt',
    baseUrl,
    rules = DEFAULT_ASSET_RULES,
    requireAllRules = false,
    publishedAt,
    excludeNames = [],
  } = options ?? {}

  if (!assetsDir)
    throw new Error('assetsDir is required')
  if (!tag)
    throw new Error('tag is required')
  if (!repo)
    throw new Error('repo is required')

  assertSafeUrl(homepage, 'homepage')

  const normalizedRules = parseAssetRules(rules)
  const effectiveBaseUrl = baseUrl && baseUrl.trim()
    ? baseUrl.trim().replace(/\/+$/, '')
    : `https://github.com/${repo}/releases/download/${tag}`
  assertSafeUrl(effectiveBaseUrl, 'baseUrl')

  const excluded = new Set([manifestName, checksumsName, ...excludeNames])
  const entries = await readdir(assetsDir, { withFileTypes: true })
  const fileNames = entries
    .filter(entry => entry.isFile() && !excluded.has(entry.name))
    .map(entry => entry.name)
    .sort((a, b) => (a < b ? -1 : a > b ? 1 : 0))

  const digests: Record<string, string> = {}
  const sizes: Record<string, number> = {}
  const checksumLines: string[] = []

  for (const fileName of fileNames) {
    const fullPath = join(assetsDir, fileName)
    const [digest, fileStat] = await Promise.all([
      sha256File(fullPath),
      stat(fullPath),
    ])
    digests[fileName] = digest
    sizes[fileName] = fileStat.size
    checksumLines.push(`${digest}  ${fileName}`)
  }

  const assets: Record<string, ReleaseAssetEntry> = {}
  const missingRules: ReleaseAssetRule[] = []

  for (const [key, pattern] of normalizedRules) {
    const matchedName = fileNames.find(name => matchGlob(name, pattern))
    if (!matchedName) {
      missingRules.push([key, pattern])
      continue
    }
    const size = sizes[matchedName]
    const sha256 = digests[matchedName]
    if (size === undefined || sha256 === undefined)
      continue
    const assetUrl = assertSafeUrl(`${effectiveBaseUrl}/${matchedName}`, `assets.${key}.url`)
    assets[key] = {
      name: matchedName,
      url: assetUrl,
      size,
      sha256,
    }
  }

  if (requireAllRules && missingRules.length > 0) {
    const missingSummary = missingRules.map(([key, pattern]) => `${key}=${pattern}`).join(', ')
    throw new Error(`Missing required release assets for rules [${missingSummary}] in '${assetsDir}'`)
  }

  const version = normalizeVersion(tag, tagPrefix)
  const prerelease = isPrereleaseVersion(version)

  let resolvedPublishedAt: string
  if (publishedAt !== undefined && publishedAt !== null && publishedAt !== '') {
    if (typeof publishedAt !== 'string' || Number.isNaN(Date.parse(publishedAt)))
      throw new TypeError(`Invalid publishedAt ISO-8601 timestamp: '${String(publishedAt)}'`)
    resolvedPublishedAt = publishedAt
  }
  else {
    resolvedPublishedAt = new Date().toISOString().replace(/\.\d{3}Z$/, 'Z')
  }

  const releaseUrl = assertSafeUrl(`https://github.com/${repo}/releases/tag/${tag}`, 'releaseUrl')
  const checksumsUrl = assertSafeUrl(`${effectiveBaseUrl}/${checksumsName}`, 'checksumsUrl')

  const manifest: ReleaseManifestV1 = {
    schemaVersion: 1,
    product,
    tag,
    version,
    prerelease,
    publishedAt: resolvedPublishedAt,
    homepage,
    releaseUrl,
    checksumsUrl,
    assets,
  }

  const checksumsText = checksumLines.length > 0 ? `${checksumLines.join('\n')}\n` : ''
  return { manifest, checksumsText }
}

function printHelp(): void {
  console.log(`Usage: node scripts/generate-release-manifest.ts [options]

Options:
  --assets-dir <dir>        Directory containing release artifacts (required)
  --tag <tag>               Git release tag, e.g. studio-v0.1.0 (required)
  --repo <owner/repo>       GitHub owner/repo slug, e.g. YunYouJun/saier (required)
  --product <name>          Human-readable product name (default: Saier Studio)
  --homepage <url>          Landing page URL (default: https://www.yunle.fun/apps/saier)
  --tag-prefix <prefix>     Prefix stripped before SemVer version (default: studio-v)
  --manifest-name <name>    Output manifest filename (default: studio-latest.json)
  --checksums-name <name>   Output checksums filename (default: SHA256SUMS.txt)
  --base-url <url>          Optional base URL for asset/checksums downloads
  --manifest-out <path>     Optional explicit output path for manifest JSON
  --checksums-out <path>    Optional explicit output path for checksums file
  --require-all-rules       Fail if any asset rule fails to match a file
  --published-at <iso>      Fixed UTC ISO-8601 timestamp for idempotent runs
  --asset-rule <KEY=GLOB>   Repeatable asset matching rule
  -h, --help                Show help`)
}

function parseCliArgs(argv: string[]): CliOptions {
  const opts: CliOptions = {
    product: 'Saier Studio',
    homepage: 'https://www.yunle.fun/apps/saier',
    tagPrefix: 'studio-v',
    manifestName: 'studio-latest.json',
    checksumsName: 'SHA256SUMS.txt',
    requireAllRules: false,
    assetRules: [],
  }

  const readValue = (flag: string, index: number): string => {
    const val = argv[index]
    if (val === undefined)
      throw new Error(`Missing value for ${flag}`)
    return val
  }

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    switch (arg) {
      case '-h':
      case '--help':
        opts.help = true
        break
      case '--assets-dir':
        opts.assetsDir = readValue(arg, ++i)
        break
      case '--tag':
        opts.tag = readValue(arg, ++i)
        break
      case '--repo':
        opts.repo = readValue(arg, ++i)
        break
      case '--product':
        opts.product = readValue(arg, ++i)
        break
      case '--homepage':
        opts.homepage = readValue(arg, ++i)
        break
      case '--tag-prefix':
        opts.tagPrefix = readValue(arg, ++i)
        break
      case '--manifest-name':
        opts.manifestName = readValue(arg, ++i)
        break
      case '--checksums-name':
        opts.checksumsName = readValue(arg, ++i)
        break
      case '--base-url':
        opts.baseUrl = readValue(arg, ++i)
        break
      case '--manifest-out':
        opts.manifestOut = readValue(arg, ++i)
        break
      case '--checksums-out':
        opts.checksumsOut = readValue(arg, ++i)
        break
      case '--require-all-rules':
        opts.requireAllRules = true
        break
      case '--published-at':
        opts.publishedAt = readValue(arg, ++i)
        break
      case '--asset-rule':
        opts.assetRules.push(readValue(arg, ++i))
        break
      default:
        throw new Error(`Unknown argument: ${arg}`)
    }
  }

  return opts
}

async function main(): Promise<number> {
  const opts = parseCliArgs(process.argv.slice(2))
  if (opts.help) {
    printHelp()
    return 0
  }

  if (!opts.assetsDir || !opts.tag || !opts.repo)
    throw new Error('--assets-dir, --tag, and --repo are required')

  const assetsDir = resolve(opts.assetsDir)
  const manifestOut = opts.manifestOut
    ? resolve(opts.manifestOut)
    : join(assetsDir, opts.manifestName)
  const checksumsOut = opts.checksumsOut
    ? resolve(opts.checksumsOut)
    : join(assetsDir, opts.checksumsName)

  const excludeNames: string[] = []
  if (dirname(manifestOut) === assetsDir)
    excludeNames.push(basename(manifestOut))
  if (dirname(checksumsOut) === assetsDir)
    excludeNames.push(basename(checksumsOut))

  const rules = parseAssetRules(opts.assetRules)
  const { manifest, checksumsText } = await buildManifest({
    assetsDir,
    tag: opts.tag,
    repo: opts.repo,
    product: opts.product,
    homepage: opts.homepage,
    tagPrefix: opts.tagPrefix,
    manifestName: opts.manifestName,
    checksumsName: opts.checksumsName,
    baseUrl: opts.baseUrl,
    rules,
    requireAllRules: opts.requireAllRules,
    publishedAt: opts.publishedAt,
    excludeNames,
  })

  await mkdir(dirname(checksumsOut), { recursive: true })
  await mkdir(dirname(manifestOut), { recursive: true })
  await writeFile(checksumsOut, checksumsText, 'utf8')
  await writeFile(manifestOut, `${JSON.stringify(manifest, null, 2)}\n`, 'utf8')
  return 0
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().then((code) => {
    process.exitCode = code
  }).catch((error) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exitCode = 1
  })
}
