#!/usr/bin/env node
/**
 * Helper CLI & testable primitives for GitHub Release, R2 preflight validation,
 * and `release-meta` branch monotonic updates in `.github/workflows/studio-release.yml`.
 */

import { createHash } from 'node:crypto'
import { existsSync } from 'node:fs'
import { appendFile, copyFile, mkdir, readdir, readFile, stat, writeFile } from 'node:fs/promises'
import { dirname, join, resolve } from 'node:path'
import process from 'node:process'
import { pathToFileURL } from 'node:url'
import {
  assertSafeUrl,
  compareSemVer,
  isPrereleaseVersion,
  sha256File,
} from './generate-release-manifest.ts'

export interface ValidateR2ConfigOptions {
  tag: string
  tagPrefix?: string
  manifestName?: string
  prereleaseManifestName?: string
  env?: NodeJS.ProcessEnv | Record<string, string | undefined>
  fetchImpl?: typeof fetch
  publicBaseUrl?: string
  appPrefix?: string
}

export interface ValidateR2ConfigResult {
  r2Enabled: boolean
  pointerFile?: string
  probeUrl?: string
  probeStatus?: number | null
}

export interface RemoteGitHubAsset {
  id?: number | string | null
  name: string
  state?: string | null
  size?: number | null
  digest?: string | null
  browser_download_url?: string | null
}

export interface PlanGitHubAssetUploadsOptions {
  assetsDir: string
  remoteAssets: readonly RemoteGitHubAsset[]
  fetchImpl?: typeof fetch
  computeSha256?: (filePath: string) => Promise<string>
}

export interface PlanGitHubAssetUploadsResult {
  uploadPaths: string[]
  deleteAssetIds: string[]
  skippedNames: string[]
}

export interface UpdateReleaseMetaWorktreeOptions {
  workDir: string
  nextManifestPath: string
  checksumsPath?: string
  tagPrefix?: string
  manifestName?: string
  prereleaseManifestName?: string
  subdir?: string
}

export type UpdateReleaseMetaReason
  = | 'stale-version'
    | 'already-current'
    | 'created'
    | 'upgraded'

export interface UpdateReleaseMetaWorktreeResult {
  updated: boolean
  reason: UpdateReleaseMetaReason
  targetFile: string
  tag: string
  version: string
  currentTag?: string
  currentVersion?: string
}

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i)
    if (code < 0x20 || code === 0x7F)
      return true
  }
  return false
}

function validateSafeSubdir(subdir: string): string {
  const trimmed = subdir.trim()
  if (!trimmed)
    return ''
  if (trimmed.startsWith('/') || trimmed.startsWith('\\') || /^[a-z]:/i.test(trimmed))
    throw new Error(`Invalid release-meta subdir '${subdir}': must be a relative path`)
  const parts = trimmed.split(/[\\/]+/).filter(Boolean)
  for (const part of parts) {
    if (part === '.' || part === '..' || hasControlChar(part))
      throw new Error(`Invalid release-meta subdir segment '${part}' in '${subdir}'`)
  }
  return parts.join('/')
}

interface ManifestMetaRecord {
  tag?: unknown
  version?: unknown
}

const REQUIRED_R2_SECRETS = [
  'RELEASE_S3_ENDPOINT',
  'RELEASE_S3_BUCKET',
  'RELEASE_S3_ACCESS_KEY_ID',
  'RELEASE_S3_SECRET_ACCESS_KEY',
] as const

/**
 * Validate R2/S3 release secret completeness and fail fast when GitHub-only
 * publishing would leave an already-live R2 channel pointer stranded.
 */
export async function validateR2Config(
  options: ValidateR2ConfigOptions,
): Promise<ValidateR2ConfigResult> {
  const {
    tag,
    tagPrefix = 'studio-v',
    manifestName = 'studio-latest.json',
    prereleaseManifestName = 'studio-prerelease.json',
    env = process.env,
    fetchImpl,
    publicBaseUrl = 'https://dl.yunle.fun',
    appPrefix = 'saier',
  } = options ?? {}

  if (!tag)
    throw new Error('tag is required')

  const present = REQUIRED_R2_SECRETS.filter(name => Boolean(env[name]?.trim()))
  const missing = REQUIRED_R2_SECRETS.filter(name => !env[name]?.trim())

  if (present.length > 0 && missing.length > 0)
    throw new Error(`Incomplete R2/S3 release secrets; missing: ${missing.join(', ')}`)

  if (present.length === 0) {
    const requireR2 = env.REQUIRE_R2 !== undefined ? env.REQUIRE_R2 : env.RELEASE_REQUIRE_R2
    if (requireR2 === 'true')
      throw new Error('RELEASE_REQUIRE_R2=true but none of the RELEASE_S3_* secrets are configured.')

    const disableGitMeta = env.DISABLE_GIT_META !== undefined
      ? env.DISABLE_GIT_META
      : env.RELEASE_DISABLE_GIT_META
    if (disableGitMeta === 'true') {
      throw new Error(
        'RELEASE_DISABLE_GIT_META=true requires RELEASE_S3_* secrets; refusing to publish without updating any client-readable manifest channel.',
      )
    }

    const normalizedBaseUrl = String(publicBaseUrl).replace(/\/+$/, '')
    assertSafeUrl(normalizedBaseUrl, 'publicBaseUrl')
    const normalizedPrefix = String(appPrefix).replace(/^\/+|\/+$/g, '')

    const pointerFile = isPrereleaseVersion(tag, tagPrefix)
      ? prereleaseManifestName
      : manifestName
    const probeUrl = normalizedPrefix
      ? `${normalizedBaseUrl}/${normalizedPrefix}/${pointerFile}`
      : `${normalizedBaseUrl}/${pointerFile}`

    const fetcher = fetchImpl ?? (typeof fetch === 'function' ? fetch : null)
    if (!fetcher)
      throw new Error('fetch implementation is required to probe R2 release channel')

    let probeStatus: number | null = null
    try {
      const res = await fetcher(probeUrl, {
        method: 'HEAD',
        signal: AbortSignal.timeout(5000),
      })
      probeStatus = res.status
    }
    catch (error) {
      console.log(
        `::notice::R2 channel probe (${probeUrl}) did not respond (${error instanceof Error ? error.message : String(error)}); proceeding with GitHub-only fallback.`,
      )
    }

    if (probeStatus === 200) {
      throw new Error(
        `Refusing GitHub-only release: R2 production channel pointer ${probeUrl} is already live (HTTP 200). Configure RELEASE_S3_* secrets so clients on R2 do not stay stuck on an older version.`,
      )
    }

    console.log('::warning::RELEASE_S3_* secrets are not configured; skipping R2 publish and using GitHub Release only.')
    return {
      r2Enabled: false,
      pointerFile,
      probeUrl,
      probeStatus,
    }
  }

  return {
    r2Enabled: true,
  }
}

async function computeResponseSha256(response: Response): Promise<string> {
  const hash = createHash('sha256')
  if (response.body) {
    for await (const chunk of response.body)
      hash.update(chunk)
  }
  else {
    const buffer = await response.arrayBuffer()
    hash.update(new Uint8Array(buffer))
  }
  return hash.digest('hex')
}

/**
 * Plan GitHub Release asset deletions and uploads, verifying size and SHA-256
 * digests for already-uploaded assets so retries are idempotent and never mutate
 * existing release artifacts silently.
 */
export async function planGitHubAssetUploads(
  options: PlanGitHubAssetUploadsOptions,
): Promise<PlanGitHubAssetUploadsResult> {
  const {
    assetsDir,
    remoteAssets,
    fetchImpl,
    computeSha256 = sha256File,
  } = options ?? {}

  if (!assetsDir)
    throw new Error('assetsDir is required')
  if (!Array.isArray(remoteAssets))
    throw new TypeError('remoteAssets must be an array')

  const existingMap = new Map<string, RemoteGitHubAsset>()
  for (const asset of remoteAssets) {
    if (asset && typeof asset.name === 'string')
      existingMap.set(asset.name, asset)
  }

  const names = (await readdir(assetsDir)).sort()
  const uploadPaths: string[] = []
  const deleteAssetIds: string[] = []
  const skippedNames: string[] = []

  for (const name of names) {
    const fullPath = join(assetsDir, name)
    const st = await stat(fullPath)
    if (!st.isFile())
      continue

    const remote = existingMap.get(name)
    if (!remote) {
      uploadPaths.push(fullPath)
      continue
    }

    if (remote.state !== 'uploaded') {
      console.error(
        `[cleanup] deleting incomplete GitHub Release asset '${name}' (state=${String(remote.state)}, id=${String(remote.id)})`,
      )
      if (remote.id !== undefined && remote.id !== null)
        deleteAssetIds.push(String(remote.id))
      uploadPaths.push(fullPath)
      continue
    }

    if (typeof remote.size === 'number' && remote.size !== st.size) {
      throw new Error(
        `Immutable GitHub Release asset '${name}' already exists with size ${remote.size} != ${st.size}`,
      )
    }

    const localDigest = (await computeSha256(fullPath)).toLowerCase()
    if (typeof remote.digest === 'string' && remote.digest.startsWith('sha256:')) {
      const remoteDigest = remote.digest.slice('sha256:'.length).toLowerCase()
      if (remoteDigest !== localDigest) {
        throw new Error(
          `Immutable GitHub Release asset '${name}' already exists with sha256 ${remoteDigest} != ${localDigest}`,
        )
      }
    }
    else {
      if (typeof remote.browser_download_url !== 'string' || !remote.browser_download_url) {
        throw new Error(
          `Immutable GitHub Release asset '${name}' has no sha256 digest and no browser_download_url to verify integrity`,
        )
      }
      assertSafeUrl(remote.browser_download_url, `remote asset '${name}' browser_download_url`)
      const fetcher = fetchImpl ?? (typeof fetch === 'function' ? fetch : null)
      if (!fetcher)
        throw new Error('fetch implementation is required to verify remote GitHub Release asset without digest')

      const res = await fetcher(remote.browser_download_url, {
        signal: AbortSignal.timeout(120_000),
      })
      if (!res.ok) {
        throw new Error(
          `Failed to download GitHub Release asset '${name}' (${remote.browser_download_url}) for SHA-256 verification: HTTP ${res.status}`,
        )
      }
      const downloadedDigest = (await computeResponseSha256(res)).toLowerCase()
      if (downloadedDigest !== localDigest) {
        throw new Error(
          `Immutable GitHub Release asset '${name}' already exists with downloaded sha256 ${downloadedDigest} != ${localDigest}`,
        )
      }
    }

    console.error(`[skip] GitHub Release asset already matches: ${name}`)
    skippedNames.push(name)
  }

  return {
    uploadPaths,
    deleteAssetIds,
    skippedNames,
  }
}

/**
 * Copy the next release manifest (and `SHA256SUMS.txt` for stable releases)
 * into a `release-meta` git worktree while enforcing monotonic SemVer rules.
 */
export async function updateReleaseMetaWorktree(
  options: UpdateReleaseMetaWorktreeOptions,
): Promise<UpdateReleaseMetaWorktreeResult> {
  const {
    workDir,
    nextManifestPath,
    checksumsPath,
    tagPrefix = 'studio-v',
    manifestName = 'studio-latest.json',
    prereleaseManifestName = 'studio-prerelease.json',
    subdir = '',
  } = options ?? {}

  if (!workDir)
    throw new Error('workDir is required')
  if (!nextManifestPath)
    throw new Error('nextManifestPath is required')

  const safeSubdir = validateSafeSubdir(subdir)
  const targetDir = safeSubdir ? join(workDir, safeSubdir) : workDir

  const nextManifest = JSON.parse(await readFile(nextManifestPath, 'utf8')) as ManifestMetaRecord
  if (
    !nextManifest
    || typeof nextManifest.tag !== 'string'
    || !nextManifest.tag
    || typeof nextManifest.version !== 'string'
    || !nextManifest.version
  ) {
    throw new Error(`Invalid manifest at '${nextManifestPath}': tag and version are required`)
  }

  const prerelease = isPrereleaseVersion(nextManifest.tag, tagPrefix)
  const targetFile = prerelease ? prereleaseManifestName : manifestName
  const targetPath = join(targetDir, targetFile)
  const existed = existsSync(targetPath)

  if (existed) {
    const currentManifest = JSON.parse(await readFile(targetPath, 'utf8')) as ManifestMetaRecord
    if (typeof currentManifest?.version === 'string' && currentManifest.version) {
      const currentTag = typeof currentManifest.tag === 'string' ? currentManifest.tag : undefined
      const cmp = compareSemVer(nextManifest.version, currentManifest.version)
      if (cmp < 0) {
        console.log(
          `[skip] release-meta ${targetFile} is already at newer version ${currentManifest.version} (${String(currentTag)}) > ${nextManifest.version}`,
        )
        return {
          updated: false,
          reason: 'stale-version',
          targetFile,
          tag: nextManifest.tag,
          version: nextManifest.version,
          currentTag,
          currentVersion: currentManifest.version,
        }
      }
      if (cmp === 0 && currentTag === nextManifest.tag) {
        console.log(`[skip] release-meta ${targetFile} already points to ${nextManifest.tag}`)
        return {
          updated: false,
          reason: 'already-current',
          targetFile,
          tag: nextManifest.tag,
          version: nextManifest.version,
          currentTag,
          currentVersion: currentManifest.version,
        }
      }
      if (cmp === 0 && currentTag !== nextManifest.tag) {
        throw new Error(
          `Refusing to overwrite release-meta ${targetFile}: equal SemVer precedence ${nextManifest.version} for conflicting tags '${String(currentTag)}' vs '${nextManifest.tag}'.`,
        )
      }
    }
  }

  if (!prerelease && !checksumsPath)
    throw new Error('checksumsPath is required for non-prerelease release-meta updates')

  await mkdir(targetDir, { recursive: true })
  if (!prerelease && checksumsPath)
    await copyFile(checksumsPath, join(targetDir, 'SHA256SUMS.txt'))
  await copyFile(nextManifestPath, targetPath)

  return {
    updated: true,
    reason: existed ? 'upgraded' : 'created',
    targetFile,
    tag: nextManifest.tag,
    version: nextManifest.version,
  }
}

function printHelp(): void {
  console.log(`Usage: node scripts/publish-release-github.ts <subcommand> [options]

Subcommands:
  validate-r2-config   Validate R2/S3 secrets and probe live R2 channel pointer
    --tag <tag>                     Release Git tag (required)
    --tag-prefix <prefix>           Tag prefix stripped before SemVer (default: studio-v)
    --manifest-name <name>          Stable manifest filename (default: studio-latest.json)
    --prerelease-manifest-name <n>  Prerelease manifest filename (default: studio-prerelease.json)
    --github-output <path>          Optional path to append r2_enabled=true|false
    --public-base-url <url>         Public CDN base URL (default: https://dl.yunle.fun)
    --app-prefix <prefix>           Channel key prefix (default: saier)

  plan-github-assets   Verify existing GitHub Release assets and compute upload/delete lists
    --assets-dir <dir>              Local release assets directory (required)
    --remote-assets-json <path>     Path to JSON array from GitHub Release API (required)
    --upload-list-out <path>        Output file path for asset paths to upload (required)
    --delete-ids-out <path>         Output file path for incomplete asset IDs to delete (required)

  update-release-meta  Update release-meta worktree with monotonic SemVer checks
    --work-dir <dir>                Checked-out release-meta worktree directory (required)
    --subdir <path>                 Optional relative subdirectory inside release-meta worktree
    --manifest <path>               Path to next release manifest JSON (required)
    --tag-prefix <prefix>           Tag prefix stripped before SemVer (default: studio-v)
    --manifest-name <name>          Stable manifest filename (default: studio-latest.json)
    --prerelease-manifest-name <n>  Prerelease manifest filename (default: studio-prerelease.json)
    --checksums <path>              Path to SHA256SUMS.txt (required for stable releases)

  is-prerelease        Print 'true' or 'false' for a release tag
    --tag <tag>                     Release Git tag (required)
    --tag-prefix <prefix>           Tag prefix stripped before SemVer (default: studio-v)

  -h, --help           Show help`)
}

function readFlagValue(argv: string[], flag: string, index: number): string {
  const val = argv[index]
  if (val === undefined)
    throw new Error(`Missing value for ${flag}`)
  return val
}

async function main(argv: string[] = process.argv.slice(2)): Promise<number> {
  if (argv.length === 0) {
    printHelp()
    return 1
  }

  const first = argv[0]
  if (first === '-h' || first === '--help' || first === 'help') {
    printHelp()
    return 0
  }

  const subcommand = first
  const rest = argv.slice(1)
  if (rest.includes('-h') || rest.includes('--help')) {
    printHelp()
    return 0
  }

  switch (subcommand) {
    case 'validate-r2-config': {
      let tag: string | undefined
      let tagPrefix = 'studio-v'
      let manifestName = 'studio-latest.json'
      let prereleaseManifestName = 'studio-prerelease.json'
      let githubOutput: string | undefined
      let publicBaseUrl = 'https://dl.yunle.fun'
      let appPrefix = 'saier'

      for (let i = 0; i < rest.length; i += 1) {
        const arg = rest[i]
        switch (arg) {
          case '--tag':
            tag = readFlagValue(rest, arg, ++i)
            break
          case '--tag-prefix':
            tagPrefix = readFlagValue(rest, arg, ++i)
            break
          case '--manifest-name':
            manifestName = readFlagValue(rest, arg, ++i)
            break
          case '--prerelease-manifest-name':
            prereleaseManifestName = readFlagValue(rest, arg, ++i)
            break
          case '--github-output':
            githubOutput = readFlagValue(rest, arg, ++i)
            break
          case '--public-base-url':
            publicBaseUrl = readFlagValue(rest, arg, ++i)
            break
          case '--app-prefix':
            appPrefix = readFlagValue(rest, arg, ++i)
            break
          default:
            throw new Error(`Unknown argument for validate-r2-config: ${String(arg)}`)
        }
      }

      if (!tag)
        throw new Error('validate-r2-config requires --tag <tag>')

      const result = await validateR2Config({
        tag,
        tagPrefix,
        manifestName,
        prereleaseManifestName,
        publicBaseUrl,
        appPrefix,
      })
      if (githubOutput) {
        const outPath = resolve(githubOutput)
        await mkdir(dirname(outPath), { recursive: true })
        await appendFile(outPath, `r2_enabled=${result.r2Enabled ? 'true' : 'false'}\n`, 'utf8')
      }
      return 0
    }

    case 'plan-github-assets': {
      let assetsDir: string | undefined
      let remoteAssetsJson: string | undefined
      let uploadListOut: string | undefined
      let deleteIdsOut: string | undefined

      for (let i = 0; i < rest.length; i += 1) {
        const arg = rest[i]
        switch (arg) {
          case '--assets-dir':
            assetsDir = readFlagValue(rest, arg, ++i)
            break
          case '--remote-assets-json':
            remoteAssetsJson = readFlagValue(rest, arg, ++i)
            break
          case '--upload-list-out':
            uploadListOut = readFlagValue(rest, arg, ++i)
            break
          case '--delete-ids-out':
            deleteIdsOut = readFlagValue(rest, arg, ++i)
            break
          default:
            throw new Error(`Unknown argument for plan-github-assets: ${String(arg)}`)
        }
      }

      if (!assetsDir || !remoteAssetsJson || !uploadListOut || !deleteIdsOut) {
        throw new Error(
          'plan-github-assets requires --assets-dir, --remote-assets-json, --upload-list-out, and --delete-ids-out',
        )
      }

      const rawRemote = await readFile(resolve(remoteAssetsJson), 'utf8')
      const remoteAssets = JSON.parse(rawRemote) as unknown
      if (!Array.isArray(remoteAssets))
        throw new TypeError(`Expected JSON array in '${remoteAssetsJson}'`)

      const plan = await planGitHubAssetUploads({
        assetsDir,
        remoteAssets: remoteAssets as RemoteGitHubAsset[],
      })

      const uploadPathResolved = resolve(uploadListOut)
      const deletePathResolved = resolve(deleteIdsOut)
      await mkdir(dirname(uploadPathResolved), { recursive: true })
      await mkdir(dirname(deletePathResolved), { recursive: true })
      await writeFile(
        uploadPathResolved,
        plan.uploadPaths.length > 0 ? `${plan.uploadPaths.join('\n')}\n` : '',
        'utf8',
      )
      await writeFile(
        deletePathResolved,
        plan.deleteAssetIds.length > 0 ? `${plan.deleteAssetIds.join('\n')}\n` : '',
        'utf8',
      )
      return 0
    }

    case 'update-release-meta': {
      let workDir: string | undefined
      let subdir = ''
      let manifestPath: string | undefined
      let checksumsPath: string | undefined
      let tagPrefix = 'studio-v'
      let manifestName = 'studio-latest.json'
      let prereleaseManifestName = 'studio-prerelease.json'

      for (let i = 0; i < rest.length; i += 1) {
        const arg = rest[i]
        switch (arg) {
          case '--work-dir':
            workDir = readFlagValue(rest, arg, ++i)
            break
          case '--subdir':
            subdir = readFlagValue(rest, arg, ++i)
            break
          case '--manifest':
            manifestPath = readFlagValue(rest, arg, ++i)
            break
          case '--tag-prefix':
            tagPrefix = readFlagValue(rest, arg, ++i)
            break
          case '--manifest-name':
            manifestName = readFlagValue(rest, arg, ++i)
            break
          case '--prerelease-manifest-name':
            prereleaseManifestName = readFlagValue(rest, arg, ++i)
            break
          case '--checksums':
            checksumsPath = readFlagValue(rest, arg, ++i)
            break
          default:
            throw new Error(`Unknown argument for update-release-meta: ${String(arg)}`)
        }
      }

      if (!workDir || !manifestPath)
        throw new Error('update-release-meta requires --work-dir and --manifest')

      await updateReleaseMetaWorktree({
        workDir: resolve(workDir),
        nextManifestPath: resolve(manifestPath),
        checksumsPath: checksumsPath ? resolve(checksumsPath) : undefined,
        tagPrefix,
        manifestName,
        prereleaseManifestName,
        subdir,
      })
      return 0
    }

    case 'is-prerelease': {
      let tag: string | undefined
      let tagPrefix: string | undefined
      for (let i = 0; i < rest.length; i += 1) {
        const arg = rest[i]
        switch (arg) {
          case '--tag':
            tag = readFlagValue(rest, arg, ++i)
            break
          case '--tag-prefix':
            tagPrefix = readFlagValue(rest, arg, ++i)
            break
          default:
            throw new Error(`Unknown argument for is-prerelease: ${String(arg)}`)
        }
      }
      if (!tag)
        throw new Error('is-prerelease requires --tag <tag>')
      console.log(isPrereleaseVersion(tag, tagPrefix) ? 'true' : 'false')
      return 0
    }

    default:
      throw new Error(`Unknown subcommand: ${String(subcommand)}`)
  }
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href) {
  main().then((code) => {
    process.exitCode = code
  }).catch((error) => {
    console.error(error instanceof Error ? error.message : String(error))
    process.exitCode = 1
  })
}
