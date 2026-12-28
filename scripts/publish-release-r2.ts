#!/usr/bin/env node
/**
 * Publish immutable versioned release artifacts and monotonically promoted
 * channel pointers (`studio-latest.json` / `studio-prerelease.json`) to an
 * S3-compatible object store (Cloudflare R2 / Tencent Cloud COS) via AWS CLI v2.
 */

import type { ReleaseAssetEntry, ReleaseManifestV1 } from './generate-release-manifest.ts'
import { execFile } from 'node:child_process'
import { createHash } from 'node:crypto'
import { createReadStream } from 'node:fs'
import { mkdtemp, readFile, rm, stat, writeFile } from 'node:fs/promises'
import { tmpdir } from 'node:os'
import { basename, join, resolve } from 'node:path'
import process from 'node:process'
import { pathToFileURL } from 'node:url'
import { promisify } from 'node:util'
import {
  assertSafeUrl,
  compareSemVer,
  isPrereleaseVersion,
  normalizeVersion,
  parseSemVer,
  sha256File,
} from './generate-release-manifest.ts'

const execFileAsync = promisify(execFile)

export const IMMUTABLE_CACHE_CONTROL = 'public, max-age=31536000, immutable, no-transform'
export const POINTER_CACHE_CONTROL = 'public, max-age=300, stale-while-revalidate=60'

const SHA256_RE = /^[0-9a-f]{64}$/
const MD5_ETAG_RE = /^[0-9a-f]{32}$/i
const NOT_FOUND_RE = /\b404\b|Not Found|NoSuchKey|NotFound/i
const PRECONDITION_FAILED_RE = /\b412\b|PreconditionFailed|ConditionalRequestConflict/i

export interface S3ObjectHead {
  key: string
  etag?: string
  contentLength?: number
  sha256?: string
}

export interface S3ObjectWithEtag {
  body: string
  etag: string
}

export interface S3PutObjectParams {
  key: string
  filePath?: string
  body?: string | Uint8Array
  contentType: string
  cacheControl: string
  ifMatch?: string
  ifNoneMatch?: string
}

export interface S3Adapter {
  headObject: (key: string) => Promise<S3ObjectHead | null>
  getObjectSha256?: (key: string) => Promise<string | null>
  getObjectWithEtag: (key: string) => Promise<S3ObjectWithEtag | null>
  putObject: (params: S3PutObjectParams) => Promise<void>
}

export interface AwsCliS3AdapterOptions {
  bucket: string
  endpoint: string
  region?: string
  env?: NodeJS.ProcessEnv | Record<string, string | undefined>
}

export interface PublishReleaseOptions {
  assetsDir: string
  manifestPath?: string
  checksumsPath?: string
  tag: string
  tagPrefix?: string
  manifestName?: string
  prereleaseManifestName?: string
  bucket?: string
  endpoint?: string
  region?: string
  appPrefix?: string
  publicBaseUrl?: string
  s3?: S3Adapter
  fetchImpl?: typeof fetch
  verifyPublic?: boolean
  maxVerifyAttempts?: number
  verifyDelayMs?: number
}

export type PublishReleaseReason
  = | 'stale-version'
    | 'already-current'
    | 'upgraded'
    | 'created'

export interface PublishReleaseResult {
  promoted: boolean
  reason: PublishReleaseReason
  pointerKey: string
  tag: string
  version: string
  currentVersion?: string
  currentTag?: string
  previousVersion?: string
  previousTag?: string
  uploadedKeys: string[]
  skippedKeys: string[]
}

interface ExecError extends Error {
  stderr?: string
  stdout?: string
}

interface UploadItem {
  fileName: string
  filePath: string
  size: number
  sha256: string
  contentType: string
}

interface ValidatedReleaseInputs {
  manifest: ReleaseManifestV1
  rawManifest: string
  uploadItems: UploadItem[]
  checksumsSize: number
  checksumsFileName: string
}

interface CliOptions {
  help?: boolean
  assetsDir?: string
  manifestPath?: string
  checksumsPath?: string
  tag?: string
  tagPrefix: string
  manifestName: string
  prereleaseManifestName: string
  bucket?: string
  endpoint?: string
  region?: string
  appPrefix: string
  publicBaseUrl: string
  verifyPublic: boolean
}

function hasControlChar(value: string): boolean {
  for (let i = 0; i < value.length; i += 1) {
    const code = value.charCodeAt(i)
    if (code < 0x20 || code === 0x7F)
      return true
  }
  return false
}

function assertSafeManifestFileName(fileName: string, label: string): string {
  if (
    typeof fileName !== 'string'
    || !fileName
    || fileName === '.'
    || fileName === '..'
    || fileName.includes('/')
    || fileName.includes('\\')
    || fileName.includes('..')
    || hasControlChar(fileName)
  ) {
    throw new Error(`Invalid ${label}: '${String(fileName)}'`)
  }
  return fileName
}

/**
 * Thrown when an operation attempts to overwrite an immutable versioned artifact
 * or regress/conflict with an existing release version.
 */
export class ImmutabilityError extends Error {
  constructor(message: string) {
    super(message)
    this.name = 'ImmutabilityError'
  }
}

/**
 * Build AWS CLI v2 environment variables compatible with Cloudflare R2 and COS.
 * Preserves an explicitly configured `AWS_DEFAULT_REGION` while defaulting to `auto`.
 */
export function buildAwsCliEnv(
  baseEnv: NodeJS.ProcessEnv | Record<string, string | undefined> = process.env,
  regionOverride?: string,
): Record<string, string | undefined> {
  const region = (regionOverride && regionOverride.trim())
    || (baseEnv.AWS_DEFAULT_REGION && baseEnv.AWS_DEFAULT_REGION.trim())
    || 'auto'

  return {
    ...baseEnv,
    AWS_DEFAULT_REGION: region,
    AWS_REQUEST_CHECKSUM_CALCULATION: 'when_required',
    AWS_RESPONSE_CHECKSUM_VALIDATION: 'when_required',
  }
}

/**
 * Compute lowercase hex MD5 digest of a file (used only when comparing non-multipart S3 ETags).
 */
async function md5File(filePath: string): Promise<string> {
  const hash = createHash('md5')
  for await (const chunk of createReadStream(filePath))
    hash.update(chunk)
  return hash.digest('hex')
}

/**
 * Map release artifact filenames to accurate HTTP Content-Type headers.
 */
export function guessContentType(fileName: string): string {
  if (fileName.endsWith('.json'))
    return 'application/json; charset=utf-8'
  if (fileName.endsWith('.txt'))
    return 'text/plain; charset=utf-8'
  if (fileName.endsWith('.dmg'))
    return 'application/x-apple-diskimage'
  if (fileName.endsWith('.tar.gz') || fileName.endsWith('.tgz'))
    return 'application/gzip'
  if (fileName.endsWith('.zip'))
    return 'application/zip'
  if (fileName.endsWith('.exe'))
    return 'application/vnd.microsoft.portable-executable'
  return 'application/octet-stream'
}

/**
 * Create a zero-dependency S3 adapter backed by `aws s3api` (AWS CLI v2).
 */
export function createAwsCliS3Adapter({
  bucket,
  endpoint,
  region,
  env = process.env,
}: AwsCliS3AdapterOptions): S3Adapter {
  if (!bucket)
    throw new Error('S3 bucket is required')
  if (!endpoint)
    throw new Error('S3 endpoint is required')

  assertSafeUrl(endpoint, 'endpoint')
  const awsEnv = buildAwsCliEnv(env, region)

  const runAws = async (args: string[]): Promise<{ stdout: string, stderr: string }> => {
    try {
      return await execFileAsync('aws', args, {
        env: awsEnv,
        maxBuffer: 10 * 1024 * 1024,
      })
    }
    catch (error) {
      const err = error as ExecError
      const detail = err.stderr || err.stdout || err.message
      const wrapped: ExecError = new Error(`aws ${args.slice(0, 2).join(' ')} failed: ${detail}`)
      wrapped.cause = error
      wrapped.stderr = detail
      throw wrapped
    }
  }

  return {
    async headObject(key: string): Promise<S3ObjectHead | null> {
      try {
        const { stdout } = await runAws([
          's3api',
          'head-object',
          '--endpoint-url',
          endpoint,
          '--bucket',
          bucket,
          '--key',
          key,
          '--output',
          'json',
        ])
        const parsed = JSON.parse(stdout) as { ETag?: string, ContentLength?: number }
        return {
          key,
          etag: parsed.ETag,
          contentLength: typeof parsed.ContentLength === 'number' ? parsed.ContentLength : undefined,
        }
      }
      catch (error) {
        const stderr = (error as ExecError).stderr || ''
        if (NOT_FOUND_RE.test(stderr) || NOT_FOUND_RE.test(String(error)))
          return null
        throw error
      }
    },

    async getObjectSha256(key: string): Promise<string | null> {
      const tempDir = await mkdtemp(join(tmpdir(), 'saier-r2-sha-'))
      const outFile = join(tempDir, 'object.bin')
      try {
        await runAws([
          's3api',
          'get-object',
          '--endpoint-url',
          endpoint,
          '--bucket',
          bucket,
          '--key',
          key,
          outFile,
        ])
        return await sha256File(outFile)
      }
      catch (error) {
        const stderr = (error as ExecError).stderr || ''
        if (NOT_FOUND_RE.test(stderr) || NOT_FOUND_RE.test(String(error)))
          return null
        throw error
      }
      finally {
        await rm(tempDir, { recursive: true, force: true })
      }
    },

    async getObjectWithEtag(key: string): Promise<S3ObjectWithEtag | null> {
      const tempDir = await mkdtemp(join(tmpdir(), 'saier-r2-get-'))
      const outFile = join(tempDir, 'object.json')
      try {
        const { stdout } = await runAws([
          's3api',
          'get-object',
          '--endpoint-url',
          endpoint,
          '--bucket',
          bucket,
          '--key',
          key,
          '--output',
          'json',
          outFile,
        ])
        const meta = JSON.parse(stdout) as { ETag: string }
        const body = await readFile(outFile, 'utf8')
        return {
          body,
          etag: meta.ETag,
        }
      }
      catch (error) {
        const stderr = (error as ExecError).stderr || ''
        if (NOT_FOUND_RE.test(stderr) || NOT_FOUND_RE.test(String(error)))
          return null
        throw error
      }
      finally {
        await rm(tempDir, { recursive: true, force: true })
      }
    },

    async putObject({
      key,
      filePath,
      body,
      contentType,
      cacheControl,
      ifMatch,
      ifNoneMatch,
    }: S3PutObjectParams): Promise<void> {
      let tempDir: string | null = null
      let sourcePath = filePath
      try {
        if (!sourcePath) {
          if (body === undefined)
            throw new Error(`putObject('${key}') requires either filePath or body`)
          tempDir = await mkdtemp(join(tmpdir(), 'saier-r2-put-'))
          sourcePath = join(tempDir, 'payload')
          await writeFile(sourcePath, body)
        }

        const args = [
          's3api',
          'put-object',
          '--endpoint-url',
          endpoint,
          '--bucket',
          bucket,
          '--key',
          key,
          '--body',
          sourcePath,
          '--content-type',
          contentType,
          '--cache-control',
          cacheControl,
        ]
        if (ifNoneMatch !== undefined)
          args.push('--if-none-match', ifNoneMatch)
        if (ifMatch !== undefined)
          args.push('--if-match', ifMatch)

        try {
          await runAws(args)
        }
        catch (error) {
          const stderr = (error as ExecError).stderr || ''
          if (PRECONDITION_FAILED_RE.test(stderr) || PRECONDITION_FAILED_RE.test(String(error)))
            throw new ImmutabilityError(`Precondition failed while writing S3 key '${key}': ${stderr}`)
          throw error
        }
      }
      finally {
        if (tempDir)
          await rm(tempDir, { recursive: true, force: true })
      }
    },
  }
}

/**
 * Compare two manifests for structural and cryptographic equivalence (ignoring `publishedAt`).
 */
function areManifestAssetsEquivalent(a: ReleaseManifestV1, b: ReleaseManifestV1): boolean {
  if (!a || !b)
    return false
  if (a.schemaVersion !== 1 || b.schemaVersion !== 1)
    return false
  if (a.tag !== b.tag || a.version !== b.version)
    return false
  if (Boolean(a.prerelease) !== Boolean(b.prerelease))
    return false
  if (a.checksumsUrl !== b.checksumsUrl)
    return false

  const assetsA: Record<string, ReleaseAssetEntry> = a.assets && typeof a.assets === 'object' ? a.assets : {}
  const assetsB: Record<string, ReleaseAssetEntry> = b.assets && typeof b.assets === 'object' ? b.assets : {}
  const keysA = Object.keys(assetsA).sort()
  const keysB = Object.keys(assetsB).sort()
  if (keysA.length !== keysB.length)
    return false

  for (let i = 0; i < keysA.length; i += 1) {
    const key = keysA[i]
    if (key === undefined || key !== keysB[i])
      return false
    const itemA = assetsA[key]
    const itemB = assetsB[key]
    if (
      !itemA
      || !itemB
      || itemA.name !== itemB.name
      || itemA.url !== itemB.url
      || itemA.size !== itemB.size
      || itemA.sha256 !== itemB.sha256
    ) {
      return false
    }
  }
  return true
}

/**
 * Validate manifest fields and local release files before touching object storage.
 */
async function validateReleaseInputs(params: {
  assetsDir: string
  manifestPath: string
  checksumsPath: string
  tag: string
  tagPrefix: string
  normalizedPrefix: string
  normalizedBaseUrl: string
}): Promise<ValidatedReleaseInputs> {
  const {
    assetsDir,
    manifestPath,
    checksumsPath,
    tag,
    tagPrefix,
    normalizedPrefix,
    normalizedBaseUrl,
  } = params

  if (!assetsDir)
    throw new Error('assetsDir is required')
  if (!tag)
    throw new Error('tag is required')
  if (!normalizedPrefix)
    throw new Error('appPrefix must be non-empty')

  assertSafeUrl(normalizedBaseUrl, 'publicBaseUrl')

  const rawManifest = await readFile(manifestPath, 'utf8')
  const parsed = JSON.parse(rawManifest) as Record<string, unknown>

  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))
    throw new Error('Manifest must be a JSON object')
  if (parsed.schemaVersion !== 1)
    throw new Error(`Unsupported manifest schemaVersion: ${String(parsed.schemaVersion)}`)
  if (parsed.tag !== tag)
    throw new Error(`Manifest tag '${String(parsed.tag)}' does not match expected tag '${tag}'`)
  if (typeof parsed.version !== 'string' || !parsed.version)
    throw new Error('Manifest version must be a non-empty string')

  // Validate SemVer formatting and consistency with tag early.
  parseSemVer(parsed.version)
  const expectedVersion = normalizeVersion(tag, tagPrefix)
  if (parsed.version !== expectedVersion) {
    throw new Error(
      `Manifest version '${parsed.version}' does not match expected version '${expectedVersion}' for tag '${tag}'`,
    )
  }

  if (typeof parsed.prerelease !== 'boolean')
    throw new TypeError('Manifest prerelease flag must be a boolean')
  const expectedPrerelease = isPrereleaseVersion(tag, tagPrefix)
  if (parsed.prerelease !== expectedPrerelease) {
    throw new Error(
      `Manifest prerelease (${String(parsed.prerelease)}) does not match expected prerelease (${String(expectedPrerelease)}) for tag '${tag}'`,
    )
  }
  if (!parsed.assets || typeof parsed.assets !== 'object' || Array.isArray(parsed.assets))
    throw new Error('Manifest assets must be an object')

  const assetEntries = Object.entries(parsed.assets as Record<string, unknown>)
  if (assetEntries.length === 0)
    throw new Error('Manifest assets must not be empty')

  const expectedUrlPrefix = `${normalizedBaseUrl}/${normalizedPrefix}/${tag}/`
  const checksumsFileName = basename(checksumsPath)
  const expectedChecksumsUrl = `${expectedUrlPrefix}${checksumsFileName}`
  if (parsed.checksumsUrl !== expectedChecksumsUrl) {
    throw new Error(
      `Manifest checksumsUrl '${String(parsed.checksumsUrl)}' must equal '${expectedChecksumsUrl}'`,
    )
  }

  const uploadMap = new Map<string, UploadItem>()

  for (const [key, rawAsset] of assetEntries) {
    if (!rawAsset || typeof rawAsset !== 'object' || Array.isArray(rawAsset))
      throw new Error(`Invalid asset entry '${key}'`)
    const asset = rawAsset as Record<string, unknown>
    if (typeof asset.name !== 'string' || !asset.name)
      throw new Error(`Asset '${key}' is missing a valid name`)
    if (typeof asset.url !== 'string' || asset.url !== `${expectedUrlPrefix}${asset.name}`) {
      throw new Error(
        `Asset '${key}' url '${String(asset.url)}' must equal '${expectedUrlPrefix}${asset.name}'`,
      )
    }
    if (typeof asset.size !== 'number' || !Number.isInteger(asset.size) || asset.size < 0)
      throw new Error(`Asset '${key}' has invalid size: ${String(asset.size)}`)
    if (typeof asset.sha256 !== 'string' || !SHA256_RE.test(asset.sha256))
      throw new Error(`Asset '${key}' has invalid sha256: ${String(asset.sha256)}`)

    const localPath = join(assetsDir, asset.name)
    const [fileStat, localSha256] = await Promise.all([
      stat(localPath),
      sha256File(localPath),
    ])
    if (fileStat.size !== asset.size) {
      throw new Error(
        `Local file '${localPath}' size (${fileStat.size}) differs from manifest (${asset.size})`,
      )
    }
    if (localSha256 !== asset.sha256) {
      throw new Error(
        `Local file '${localPath}' sha256 (${localSha256}) differs from manifest (${asset.sha256})`,
      )
    }

    uploadMap.set(asset.name, {
      fileName: asset.name,
      filePath: localPath,
      size: asset.size,
      sha256: asset.sha256,
      contentType: guessContentType(asset.name),
    })
  }

  const [checksumsStat, checksumsSha256, checksumsRaw] = await Promise.all([
    stat(checksumsPath),
    sha256File(checksumsPath),
    readFile(checksumsPath, 'utf8'),
  ])
  if (checksumsStat.size <= 0)
    throw new Error(`Checksums file '${checksumsPath}' must not be empty`)

  const checksumEntries = new Map<string, string>()
  const checksumLineRe = /^([0-9a-f]{64}) {2}([^\r\n]+)$/
  const checksumLines = checksumsRaw.split(/\r?\n/)
  for (let i = 0; i < checksumLines.length; i += 1) {
    const line = checksumLines[i]
    if (line === undefined || line === '')
      continue
    const match = checksumLineRe.exec(line)
    if (!match) {
      throw new Error(
        `Invalid SHA256SUMS.txt entry on line ${i + 1}: '${line}' (expected '<64-hex>  <filename>')`,
      )
    }
    const digest = match[1]!
    const fileName = match[2]!
    if (checksumEntries.has(fileName))
      throw new Error(`Duplicate filename '${fileName}' in SHA256SUMS.txt`)
    checksumEntries.set(fileName, digest)
  }

  if (checksumEntries.size === 0)
    throw new Error(`Checksums file '${checksumsPath}' contains no entries`)

  for (const [assetFileName, item] of uploadMap) {
    const recordedDigest = checksumEntries.get(assetFileName)
    if (!recordedDigest)
      throw new Error(`SHA256SUMS.txt is missing entry for manifest asset '${assetFileName}'`)
    if (recordedDigest !== item.sha256) {
      throw new Error(
        `SHA256SUMS.txt digest for '${assetFileName}' (${recordedDigest}) does not match artifact sha256 (${item.sha256})`,
      )
    }
  }

  for (const fileName of checksumEntries.keys()) {
    if (!uploadMap.has(fileName)) {
      throw new Error(
        `SHA256SUMS.txt contains unexpected or stale entry '${fileName}' not present in manifest upload artifacts`,
      )
    }
  }

  uploadMap.set(checksumsFileName, {
    fileName: checksumsFileName,
    filePath: checksumsPath,
    size: checksumsStat.size,
    sha256: checksumsSha256,
    contentType: guessContentType(checksumsFileName),
  })

  return {
    manifest: parsed as unknown as ReleaseManifestV1,
    rawManifest,
    uploadItems: [...uploadMap.values()],
    checksumsSize: checksumsStat.size,
    checksumsFileName,
  }
}

/**
 * Verify an already-existing immutable remote object matches the local artifact byte-for-byte.
 */
async function assertRemoteArtifactMatches(params: {
  s3: S3Adapter
  key: string
  existing: S3ObjectHead
  item: UploadItem
}): Promise<void> {
  const { s3, key, existing, item } = params
  if (existing.contentLength !== undefined && existing.contentLength !== item.size) {
    throw new ImmutabilityError(
      `Immutable artifact '${key}' already exists with size ${existing.contentLength}, expected ${item.size}. Bump a new release tag instead of overwriting.`,
    )
  }

  if (typeof s3.getObjectSha256 === 'function') {
    const remoteSha256 = await s3.getObjectSha256(key)
    if (!remoteSha256 || remoteSha256.toLowerCase() !== item.sha256.toLowerCase()) {
      throw new ImmutabilityError(
        `Immutable artifact '${key}' already exists with sha256 '${String(remoteSha256)}', expected '${item.sha256}'. Bump a new release tag instead of overwriting.`,
      )
    }
    return
  }

  if (typeof existing.sha256 === 'string' && existing.sha256) {
    if (existing.sha256.toLowerCase() !== item.sha256.toLowerCase()) {
      throw new ImmutabilityError(
        `Immutable artifact '${key}' already exists with sha256 '${existing.sha256}', expected '${item.sha256}'. Bump a new release tag instead of overwriting.`,
      )
    }
    return
  }

  if (typeof existing.etag === 'string' && existing.etag) {
    const cleanEtag = existing.etag.replace(/^"+|"+$/g, '')
    if (MD5_ETAG_RE.test(cleanEtag)) {
      const localMd5 = await md5File(item.filePath)
      if (cleanEtag.toLowerCase() !== localMd5.toLowerCase()) {
        throw new ImmutabilityError(
          `Immutable artifact '${key}' already exists with ETag '${existing.etag}', expected MD5 '${localMd5}'. Bump a new release tag instead of overwriting.`,
        )
      }
      return
    }
    if (existing.contentLength === item.size)
      return
  }

  if (existing.contentLength === item.size)
    return

  throw new ImmutabilityError(
    `Immutable artifact '${key}' already exists and cannot be verified as identical. Bump a new release tag instead of overwriting.`,
  )
}

function sleep(ms: number): Promise<void> {
  return new Promise(resolveSleep => setTimeout(resolveSleep, ms))
}

/**
 * Verify a public HTTPS URL responds HTTP 200 and includes an exact matching Content-Length header.
 */
async function verifyPublicUrlWithRetry(params: {
  fetcher: typeof fetch
  url: string
  expectedSize: number
  maxAttempts: number
  delayMs: number
}): Promise<void> {
  const { fetcher, url, expectedSize, maxAttempts, delayMs } = params
  let lastError: unknown = null

  for (let attempt = 1; attempt <= maxAttempts; attempt += 1) {
    try {
      const response = await fetcher(url, {
        method: 'HEAD',
        headers: { 'accept-encoding': 'identity' },
      })
      if (response.status !== 200)
        throw new Error(`HEAD ${url} returned HTTP ${response.status} (expected 200)`)

      const contentLengthHeader = response.headers?.get?.('content-length')
      if (contentLengthHeader === null || contentLengthHeader === undefined || contentLengthHeader.trim() === '') {
        throw new Error(
          `HEAD ${url} response is missing required Content-Length header (expected ${expectedSize})`,
        )
      }
      const trimmedLength = contentLengthHeader.trim()
      if (!/^\d+$/.test(trimmedLength)) {
        throw new Error(
          `HEAD ${url} returned non-numeric Content-Length '${contentLengthHeader}' (expected ${expectedSize})`,
        )
      }
      const parsedLength = Number(trimmedLength)
      if (!Number.isSafeInteger(parsedLength) || parsedLength !== expectedSize) {
        throw new Error(
          `HEAD ${url} Content-Length (${contentLengthHeader}) does not match expected size ${expectedSize}`,
        )
      }
      return
    }
    catch (error) {
      lastError = error
      if (attempt < maxAttempts && delayMs > 0)
        await sleep(delayMs * attempt)
    }
  }

  throw lastError instanceof Error
    ? lastError
    : new Error(`Public verification failed for ${url}: ${String(lastError)}`)
}

/**
 * Publish versioned release artifacts + immutable tag manifest + monotonically promoted channel pointer.
 */
export async function publishReleaseToS3(options: PublishReleaseOptions): Promise<PublishReleaseResult> {
  const {
    assetsDir,
    tag,
    tagPrefix = 'studio-v',
    manifestName = 'studio-latest.json',
    prereleaseManifestName = 'studio-prerelease.json',
    manifestPath = assetsDir ? join(assetsDir, manifestName) : '',
    checksumsPath = assetsDir ? join(assetsDir, 'SHA256SUMS.txt') : '',
    bucket,
    endpoint,
    region,
    appPrefix = 'saier',
    publicBaseUrl = 'https://dl.yunle.fun',
    s3: injectedS3,
    fetchImpl,
    verifyPublic = true,
    maxVerifyAttempts = 4,
    verifyDelayMs = 1500,
  } = options ?? {}

  assertSafeManifestFileName(manifestName, 'manifestName')
  assertSafeManifestFileName(prereleaseManifestName, 'prereleaseManifestName')

  const normalizedPrefix = String(appPrefix).replace(/^\/+|\/+$/g, '')
  const normalizedBaseUrl = String(publicBaseUrl).replace(/\/+$/, '')

  const {
    manifest,
    rawManifest,
    uploadItems,
    checksumsSize,
    checksumsFileName,
  } = await validateReleaseInputs({
    assetsDir,
    manifestPath,
    checksumsPath,
    tag,
    tagPrefix,
    normalizedPrefix,
    normalizedBaseUrl,
  })

  const s3 = injectedS3 ?? createAwsCliS3Adapter({
    bucket: bucket ?? '',
    endpoint: endpoint ?? '',
    region,
  })
  const uploadedKeys: string[] = []
  const skippedKeys: string[] = []

  // 1. Upload immutable release artifacts + SHA256SUMS.txt (create-only, idempotent on identical bytes).
  for (const item of uploadItems) {
    const key = `${normalizedPrefix}/${tag}/${item.fileName}`
    const existing = await s3.headObject(key)
    if (existing) {
      await assertRemoteArtifactMatches({ s3, key, existing, item })
      console.log(`[skip] immutable artifact already exists with identical digest: ${key}`)
      skippedKeys.push(key)
    }
    else {
      await s3.putObject({
        key,
        filePath: item.filePath,
        contentType: item.contentType,
        cacheControl: IMMUTABLE_CACHE_CONTROL,
        ifNoneMatch: '*',
      })
      console.log(`[upload] immutable artifact: ${key}`)
      uploadedKeys.push(key)
    }
  }

  // 2. Upload (or reuse) immutable per-tag manifest snapshot: <appPrefix>/<tag>/<manifestName>.
  const versionManifestKey = `${normalizedPrefix}/${tag}/${manifestName}`
  let effectiveManifest = manifest
  let effectiveManifestJson = rawManifest.endsWith('\n') ? rawManifest : `${rawManifest}\n`

  const existingVersionManifest = await s3.getObjectWithEtag(versionManifestKey)
  if (existingVersionManifest) {
    const remoteManifest = JSON.parse(existingVersionManifest.body) as ReleaseManifestV1
    if (!areManifestAssetsEquivalent(remoteManifest, manifest)) {
      throw new ImmutabilityError(
        `Immutable tag manifest '${versionManifestKey}' already exists with different assets or metadata. Bump a new release tag instead of overwriting.`,
      )
    }
    effectiveManifest = remoteManifest
    effectiveManifestJson = existingVersionManifest.body
    console.log(`[skip] reusing existing immutable tag manifest (preserving publishedAt=${remoteManifest.publishedAt}): ${versionManifestKey}`)
    skippedKeys.push(versionManifestKey)
  }
  else {
    await s3.putObject({
      key: versionManifestKey,
      body: effectiveManifestJson,
      contentType: 'application/json; charset=utf-8',
      cacheControl: IMMUTABLE_CACHE_CONTROL,
      ifNoneMatch: '*',
    })
    console.log(`[upload] immutable tag manifest: ${versionManifestKey}`)
    uploadedKeys.push(versionManifestKey)
  }

  // 3. Verify public URLs BEFORE promoting any floating channel pointer.
  if (verifyPublic) {
    const fetcher = fetchImpl ?? (typeof fetch === 'function' ? fetch : null)
    if (!fetcher)
      throw new Error('fetch implementation is required when verifyPublic is enabled')

    const seenUrls = new Set<string>()
    const verifyTargets: Array<{ url: string, expectedSize: number, label: string }> = []
    for (const asset of Object.values(effectiveManifest.assets)) {
      if (seenUrls.has(asset.url))
        continue
      seenUrls.add(asset.url)
      verifyTargets.push({ url: asset.url, expectedSize: asset.size, label: asset.name })
    }
    verifyTargets.push({
      url: effectiveManifest.checksumsUrl,
      expectedSize: checksumsSize,
      label: checksumsFileName,
    })

    for (const target of verifyTargets) {
      await verifyPublicUrlWithRetry({
        fetcher,
        url: target.url,
        expectedSize: target.expectedSize,
        maxAttempts: maxVerifyAttempts,
        delayMs: verifyDelayMs,
      })
      console.log(`[verify] HEAD 200 OK (${target.expectedSize} bytes): ${target.url}`)
    }
  }

  // 4. Monotonically promote single channel pointer (no floating SHA256SUMS.txt).
  const pointerKey = effectiveManifest.prerelease
    ? `${normalizedPrefix}/${prereleaseManifestName}`
    : `${normalizedPrefix}/${manifestName}`

  const currentPointer = await s3.getObjectWithEtag(pointerKey)
  if (currentPointer) {
    const currentManifest = JSON.parse(currentPointer.body) as ReleaseManifestV1
    const cmp = compareSemVer(effectiveManifest.version, currentManifest.version)

    if (cmp < 0) {
      console.log(
        `[skip] channel pointer '${pointerKey}' is already at newer version ${currentManifest.version} (${currentManifest.tag}) > ${effectiveManifest.version} (${effectiveManifest.tag}); refusing downgrade`,
      )
      return {
        promoted: false,
        reason: 'stale-version',
        pointerKey,
        tag,
        version: effectiveManifest.version,
        currentVersion: currentManifest.version,
        currentTag: currentManifest.tag,
        uploadedKeys,
        skippedKeys,
      }
    }

    if (cmp === 0) {
      if (currentManifest.tag === effectiveManifest.tag) {
        if (!areManifestAssetsEquivalent(currentManifest, effectiveManifest)) {
          throw new ImmutabilityError(
            `Channel pointer '${pointerKey}' already references tag '${effectiveManifest.tag}' with different asset digests`,
          )
        }
        console.log(`[skip] channel pointer '${pointerKey}' already points to ${effectiveManifest.tag}`)
        return {
          promoted: false,
          reason: 'already-current',
          pointerKey,
          tag,
          version: effectiveManifest.version,
          currentVersion: currentManifest.version,
          currentTag: currentManifest.tag,
          uploadedKeys,
          skippedKeys,
        }
      }

      throw new ImmutabilityError(
        `Channel pointer '${pointerKey}' already holds version ${currentManifest.version} (${currentManifest.tag}); refusing to overwrite with different tag ${effectiveManifest.tag}`,
      )
    }

    await s3.putObject({
      key: pointerKey,
      body: effectiveManifestJson,
      contentType: 'application/json; charset=utf-8',
      cacheControl: POINTER_CACHE_CONTROL,
      ifMatch: currentPointer.etag,
    })
    console.log(`[promote] ${pointerKey}: ${currentManifest.version} -> ${effectiveManifest.version} (${effectiveManifest.tag})`)
    return {
      promoted: true,
      reason: 'upgraded',
      pointerKey,
      tag,
      version: effectiveManifest.version,
      previousVersion: currentManifest.version,
      previousTag: currentManifest.tag,
      uploadedKeys,
      skippedKeys,
    }
  }

  await s3.putObject({
    key: pointerKey,
    body: effectiveManifestJson,
    contentType: 'application/json; charset=utf-8',
    cacheControl: POINTER_CACHE_CONTROL,
    ifNoneMatch: '*',
  })
  console.log(`[promote] created ${pointerKey} -> ${effectiveManifest.version} (${effectiveManifest.tag})`)
  return {
    promoted: true,
    reason: 'created',
    pointerKey,
    tag,
    version: effectiveManifest.version,
    uploadedKeys,
    skippedKeys,
  }
}

function printHelp(): void {
  console.log(`Usage: node scripts/publish-release-r2.ts [options]

Options:
  --assets-dir <dir>              Directory containing release artifacts (required)
  --manifest <path>               Path to R2-backed manifest JSON (default: <assets-dir>/<manifest-name>)
  --checksums <path>              Path to SHA256SUMS.txt (default: <assets-dir>/SHA256SUMS.txt)
  --tag <tag>                     Git release tag, e.g. studio-v0.1.0 (required)
  --tag-prefix <prefix>           Tag prefix stripped before SemVer (default: studio-v)
  --manifest-name <name>          Stable manifest filename (default: studio-latest.json)
  --prerelease-manifest-name <n>  Prerelease manifest filename (default: studio-prerelease.json)
  --bucket <name>                 S3 / R2 bucket name (or env RELEASE_S3_BUCKET)
  --endpoint <url>                S3 / R2 endpoint URL (or env RELEASE_S3_ENDPOINT)
  --region <region>               AWS region override (default: AWS_DEFAULT_REGION or 'auto')
  --app-prefix <prefix>           Object key prefix (default: saier)
  --public-base-url <url>         Public CDN base URL (default: https://dl.yunle.fun)
  --skip-verify-public            Skip public HEAD verification before pointer promotion
  -h, --help                      Show help`)
}

function parseCliArgs(argv: string[]): CliOptions {
  const opts: CliOptions = {
    tagPrefix: 'studio-v',
    manifestName: 'studio-latest.json',
    prereleaseManifestName: 'studio-prerelease.json',
    appPrefix: 'saier',
    publicBaseUrl: 'https://dl.yunle.fun',
    verifyPublic: true,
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
      case '--manifest':
        opts.manifestPath = readValue(arg, ++i)
        break
      case '--checksums':
        opts.checksumsPath = readValue(arg, ++i)
        break
      case '--tag':
        opts.tag = readValue(arg, ++i)
        break
      case '--tag-prefix':
        opts.tagPrefix = readValue(arg, ++i)
        break
      case '--manifest-name':
        opts.manifestName = readValue(arg, ++i)
        break
      case '--prerelease-manifest-name':
        opts.prereleaseManifestName = readValue(arg, ++i)
        break
      case '--bucket':
        opts.bucket = readValue(arg, ++i)
        break
      case '--endpoint':
        opts.endpoint = readValue(arg, ++i)
        break
      case '--region':
        opts.region = readValue(arg, ++i)
        break
      case '--app-prefix':
        opts.appPrefix = readValue(arg, ++i)
        break
      case '--public-base-url':
        opts.publicBaseUrl = readValue(arg, ++i)
        break
      case '--skip-verify-public':
        opts.verifyPublic = false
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

  if (!opts.assetsDir || !opts.tag)
    throw new Error('--assets-dir and --tag are required')

  const assetsDir = resolve(opts.assetsDir)
  const manifestPath = opts.manifestPath ? resolve(opts.manifestPath) : join(assetsDir, opts.manifestName)
  const checksumsPath = opts.checksumsPath ? resolve(opts.checksumsPath) : join(assetsDir, 'SHA256SUMS.txt')
  const bucket = opts.bucket || process.env.RELEASE_S3_BUCKET
  const endpoint = opts.endpoint || process.env.RELEASE_S3_ENDPOINT

  const result = await publishReleaseToS3({
    assetsDir,
    manifestPath,
    checksumsPath,
    tag: opts.tag,
    tagPrefix: opts.tagPrefix,
    manifestName: opts.manifestName,
    prereleaseManifestName: opts.prereleaseManifestName,
    bucket,
    endpoint,
    region: opts.region,
    appPrefix: opts.appPrefix,
    publicBaseUrl: opts.publicBaseUrl,
    verifyPublic: opts.verifyPublic,
  })

  console.log(JSON.stringify(result, null, 2))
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
