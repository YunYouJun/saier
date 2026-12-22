import type {
  BrushAuthor,
  BrushDistributionMode,
  BrushLicense,
  BrushPreset,
  BrushPresetId,
  BrushPresetSource,
  BrushSupportLink,
  BrushSupportPlatform,
  BrushTip,
  PaperTexture,
} from '../brush'
import type { PainterController } from '../controller'
import type { PressureCurveConfig } from '../input'
import {
  clonePreset,
  getBrushTip,
  getPaperTexture,
  inferBrushCapabilities,
  registerCustomBrushTip,
  registerCustomPaperTexture,
} from '../brush'

export const SAIER_BRUSH_PACKAGE_FORMAT = 'saier.brush-package.v1'
export const SAIER_BRUSH_PACKAGE_VERSION = 1
export const SAIER_BRUSH_PACKAGE_MAX_ASSET_DIMENSION = 512
export const SAIER_BRUSH_PACKAGE_MAX_ASSETS_PER_KIND = 32
export const SAIER_BRUSH_PACKAGE_MAX_BYTES = 4 * 1024 * 1024
export const SAIER_BRUSH_SHARE_URL_MAX_BYTES = 16 * 1024
export const SAIER_BRUSH_MAX_SUPPORT_LINKS = 4
export const SAIER_BRUSH_MAX_EXTERNAL_URL_LENGTH = 512
export const SAIER_BRUSH_MAX_FULL_PACK_LABEL_LENGTH = 80

export interface BrushBitmapAsset {
  id: string
  name: string
  kind: 'tip' | 'paper'
  width: number
  height: number
  sha256: string
  encoding: 'raw-gray8-base64' | 'png-base64'
  data: string
}

export interface SaierBrushPackagePreview {
  width: number
  height: number
  strokePreset: 'canonical-s-v1'
  dataUrl?: string
}

export interface SaierBrushPackageIntegrity {
  algorithm: string
  digest: string
}

export interface SaierBrushPackageV1 {
  format: typeof SAIER_BRUSH_PACKAGE_FORMAT
  version: typeof SAIER_BRUSH_PACKAGE_VERSION
  packageId: string
  name: string
  description?: string
  author?: BrushAuthor
  license: BrushLicense
  distribution?: BrushDistributionMode
  fullPackUrl?: string
  fullPackLabel?: string
  supportLinks?: BrushSupportLink[]
  createdAt?: number
  updatedAt?: number
  minEngineVersion?: string
  presets: BrushPreset[]
  assets?: {
    tips?: BrushBitmapAsset[]
    textures?: BrushBitmapAsset[]
  }
  preview?: SaierBrushPackagePreview
  integrity?: SaierBrushPackageIntegrity
}

export interface CreateBrushPackageOptions {
  packageId?: string
  name?: string
  description?: string
  author?: BrushAuthor
  license?: BrushLicense
  distribution?: BrushDistributionMode
  fullPackUrl?: string
  fullPackLabel?: string
  supportLinks?: readonly (BrushSupportLink | string)[]
  createdAt?: number
  updatedAt?: number
  minEngineVersion?: string
  tips?: readonly BrushTip[]
  textures?: readonly PaperTexture[]
  preview?: SaierBrushPackagePreview
}

export interface ParsedBrushPackage {
  pkg: SaierBrushPackageV1
  presets: BrushPreset[]
  tips: BrushTip[]
  textures: PaperTexture[]
  warnings: string[]
}

export interface InstallBrushPackageOptions {
  controller?: PainterController
  existingPresetIds?: Iterable<BrushPresetId | string>
  selectFirst?: boolean
  markAsMarketplace?: boolean
  onRegisterPreset?: (preset: BrushPreset, select: boolean) => void
}

export interface InstalledBrushPackageResult {
  presets: BrushPreset[]
  tips: BrushTip[]
  textures: PaperTexture[]
  warnings: string[]
}

const VALID_LICENSES = new Set<BrushLicense>([
  'CC0-1.0',
  'CC-BY-4.0',
  'CC-BY-SA-4.0',
  'CC-BY-NC-4.0',
  'MPL-2.0',
  'custom',
])

const VALID_SOURCES = new Set<BrushPresetSource>([
  'builtin',
  'custom',
  'external',
  'mypaint',
  'marketplace',
  'remix',
])

export function createBrushPackage(
  presets: readonly BrushPreset[],
  options: CreateBrushPackageOptions = {},
): SaierBrushPackageV1 {
  if (presets.length === 0)
    throw new Error('Cannot create a brush package with zero presets')

  const clonedPresets = presets.map((preset) => {
    const copy = clonePreset(preset)
    copy.capabilities = inferBrushCapabilities(copy)
    return copy
  })

  const tipAssets: BrushBitmapAsset[] = []
  const textureAssets: BrushBitmapAsset[] = []
  const seenTips = new Set<string>()
  const seenTextures = new Set<string>()

  const providedTips = new Map((options.tips ?? []).map(tip => [tip.id, tip]))
  const providedTextures = new Map((options.textures ?? []).map(tex => [tex.id, tex]))

  for (const preset of clonedPresets) {
    if (!seenTips.has(preset.tipId)) {
      seenTips.add(preset.tipId)
      const tip = providedTips.get(preset.tipId) ?? getBrushTip(preset.tipId)
      if (tip.shape === 'bitmap' && tip.width && tip.height && tip.alpha)
        tipAssets.push(encodeBitmapAsset(tip.id, tip.name, 'tip', tip.width, tip.height, tip.alpha, tip.sha256))
    }

    if (preset.dualTipId && !seenTips.has(preset.dualTipId)) {
      seenTips.add(preset.dualTipId)
      const dualTip = providedTips.get(preset.dualTipId) ?? getBrushTip(preset.dualTipId)
      if (dualTip.shape === 'bitmap' && dualTip.width && dualTip.height && dualTip.alpha)
        tipAssets.push(encodeBitmapAsset(dualTip.id, dualTip.name, 'tip', dualTip.width, dualTip.height, dualTip.alpha, dualTip.sha256))
    }

    if (preset.paperTextureId && !seenTextures.has(preset.paperTextureId)) {
      seenTextures.add(preset.paperTextureId)
      const texture = providedTextures.get(preset.paperTextureId) ?? getPaperTexture(preset.paperTextureId)
      if (texture && texture.width && texture.height && texture.alpha) {
        textureAssets.push(
          encodeBitmapAsset(
            texture.id,
            texture.name ?? texture.id,
            'paper',
            texture.width,
            texture.height,
            texture.alpha,
            texture.sha256,
          ),
        )
      }
    }
  }

  const first = clonedPresets[0]!
  const name = options.name?.trim() || first.name
  const packageId = options.packageId?.trim() || slugify(name)
  const allSameLicense = first.license !== undefined
    && clonedPresets.every(p => p.license === first.license)
  const license = options.license ?? (allSameLicense ? first.license! : 'custom')
  const authorBase = options.author ?? first.author
  const mergedSupportLinks = normalizeSupportLinks([
    ...(options.supportLinks ?? []),
    ...(options.author?.supportLinks ?? []),
    ...(first.author?.supportLinks ?? []),
  ])
  const author = authorBase
    ? {
        ...authorBase,
        ...(mergedSupportLinks.length > 0 ? { supportLinks: mergedSupportLinks.map(link => ({ ...link })) } : {}),
      }
    : undefined
  const fullPackUrl = sanitizeExternalHttpsUrl(options.fullPackUrl)
  const fullPackLabel = fullPackUrl ? trimToMax(options.fullPackLabel, SAIER_BRUSH_MAX_FULL_PACK_LABEL_LENGTH) : undefined
  const distribution: BrushDistributionMode | undefined
    = options.distribution === 'sample' || Boolean(fullPackUrl)
      ? 'sample'
      : options.distribution === 'free'
        ? 'free'
        : undefined

  const pkg: SaierBrushPackageV1 = {
    format: SAIER_BRUSH_PACKAGE_FORMAT,
    version: SAIER_BRUSH_PACKAGE_VERSION,
    packageId,
    name,
    ...(options.description ? { description: options.description } : first.description ? { description: first.description } : {}),
    ...(author ? { author } : {}),
    license,
    ...(distribution ? { distribution } : {}),
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    ...(mergedSupportLinks.length > 0 ? { supportLinks: mergedSupportLinks.map(link => ({ ...link })) } : {}),
    ...(options.createdAt !== undefined ? { createdAt: options.createdAt } : {}),
    ...(options.updatedAt !== undefined ? { updatedAt: options.updatedAt } : {}),
    minEngineVersion: options.minEngineVersion ?? '0.1.6',
    presets: clonedPresets,
    ...((tipAssets.length > 0 || textureAssets.length > 0)
      ? {
          assets: {
            ...(tipAssets.length > 0 ? { tips: tipAssets } : {}),
            ...(textureAssets.length > 0 ? { textures: textureAssets } : {}),
          },
        }
      : {}),
    ...(options.preview ? { preview: { ...options.preview } } : {}),
  }

  pkg.integrity = {
    algorithm: 'fnv1a-64',
    digest: computeBrushPackageDigest(pkg),
  }

  return pkg
}

export function serializeBrushPackage(pkg: SaierBrushPackageV1): string {
  const json = JSON.stringify(pkg, null, 2)
  if (utf8ByteLength(json) > SAIER_BRUSH_PACKAGE_MAX_BYTES)
    throw new Error('brush_package_too_large')
  return json
}

export function parseBrushPackage(input: string | unknown): ParsedBrushPackage {
  if (typeof input === 'string' && utf8ByteLength(input) > SAIER_BRUSH_PACKAGE_MAX_BYTES)
    throw new Error('brush_package_too_large')

  const raw = typeof input === 'string' ? safeJsonParse(input) : input
  const record = asRecord(raw)
  if (!record)
    throw new Error('invalid_brush_package')

  if (record.format !== SAIER_BRUSH_PACKAGE_FORMAT || record.version !== SAIER_BRUSH_PACKAGE_VERSION)
    throw new Error('unsupported_brush_package_version')

  const packageId = nonEmptyString(record.packageId)
  const name = nonEmptyString(record.name)
  if (!packageId || !name || !Array.isArray(record.presets) || record.presets.length === 0)
    throw new Error('invalid_brush_package')

  const presets: BrushPreset[] = []
  for (const item of record.presets) {
    const parsed = normalizeBrushPresetRecord(item)
    if (!parsed)
      throw new Error('invalid_brush_preset')
    presets.push(parsed)
  }

  const warnings: string[] = []
  const tips: BrushTip[] = []
  const textures: PaperTexture[] = []

  const assetsRecord = asRecord(record.assets)
  if (assetsRecord) {
    if (Array.isArray(assetsRecord.tips)) {
      if (assetsRecord.tips.length > SAIER_BRUSH_PACKAGE_MAX_ASSETS_PER_KIND)
        throw new Error('brush_package_too_many_assets')
      for (const rawAsset of assetsRecord.tips) {
        const tip = decodeTipAsset(rawAsset, warnings)
        if (tip)
          tips.push(tip)
      }
    }
    if (Array.isArray(assetsRecord.textures)) {
      if (assetsRecord.textures.length > SAIER_BRUSH_PACKAGE_MAX_ASSETS_PER_KIND)
        throw new Error('brush_package_too_many_assets')
      for (const rawAsset of assetsRecord.textures) {
        const texture = decodeTextureAsset(rawAsset, warnings)
        if (texture)
          textures.push(texture)
      }
    }
  }

  const licenseRaw = nonEmptyString(record.license) as BrushLicense | undefined
  const license = licenseRaw && VALID_LICENSES.has(licenseRaw) ? licenseRaw : 'custom'
  const author = parseAuthor(record.author)
  const fullPackUrl = sanitizeExternalHttpsUrl(record.fullPackUrl)
  const fullPackLabel = fullPackUrl ? trimToMax(record.fullPackLabel, SAIER_BRUSH_MAX_FULL_PACK_LABEL_LENGTH) : undefined
  const supportLinks = normalizeSupportLinks(record.supportLinks)
  const distribution: BrushDistributionMode | undefined
    = record.distribution === 'sample' || Boolean(fullPackUrl)
      ? 'sample'
      : record.distribution === 'free'
        ? 'free'
        : undefined
  const pkg: SaierBrushPackageV1 = {
    format: SAIER_BRUSH_PACKAGE_FORMAT,
    version: SAIER_BRUSH_PACKAGE_VERSION,
    packageId,
    name,
    ...(nonEmptyString(record.description) ? { description: nonEmptyString(record.description) } : {}),
    ...(author ? { author } : {}),
    license,
    ...(distribution ? { distribution } : {}),
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    ...(supportLinks.length > 0 ? { supportLinks } : {}),
    ...(finiteNumber(record.createdAt) !== undefined ? { createdAt: finiteNumber(record.createdAt) } : {}),
    ...(finiteNumber(record.updatedAt) !== undefined ? { updatedAt: finiteNumber(record.updatedAt) } : {}),
    ...(nonEmptyString(record.minEngineVersion) ? { minEngineVersion: nonEmptyString(record.minEngineVersion) } : {}),
    presets,
    ...(assetsRecord ? { assets: assetsRecord as SaierBrushPackageV1['assets'] } : {}),
    ...(asRecord(record.preview) ? { preview: record.preview as SaierBrushPackagePreview } : {}),
    ...(asRecord(record.integrity) ? { integrity: record.integrity as SaierBrushPackageIntegrity } : {}),
  }

  return { pkg, presets, tips, textures, warnings }
}

export function installBrushPackage(
  parsed: ParsedBrushPackage,
  options: InstallBrushPackageOptions = {},
): InstalledBrushPackageResult {
  const registeredTips = parsed.tips.map(tip => registerCustomBrushTip(tip))
  const registeredTextures = parsed.textures.map(texture => registerCustomPaperTexture(texture))

  const existingIds = new Set<string>(
    options.existingPresetIds
    ?? options.controller?.brush.listPresets().map(item => item.id)
    ?? [],
  )

  const installedPresets: BrushPreset[] = []
  parsed.presets.forEach((rawPreset, index) => {
    const preset = clonePreset(rawPreset)
    preset.id = ensureUniqueId(preset.id, existingIds)
    existingIds.add(preset.id)
    preset.custom = true
    if (options.markAsMarketplace && preset.source !== 'remix')
      preset.source = 'marketplace'
    else if (!preset.source || preset.source === 'builtin')
      preset.source = 'custom'
    if (!preset.author && parsed.pkg.author)
      preset.author = { ...parsed.pkg.author }
    if (!preset.license)
      preset.license = parsed.pkg.license

    const select = Boolean(options.selectFirst && index === 0)
    if (options.onRegisterPreset)
      options.onRegisterPreset(preset, select)
    else if (options.controller)
      options.controller.brush.registerPreset(preset, { select })

    installedPresets.push(preset)
  })

  return {
    presets: installedPresets,
    tips: registeredTips,
    textures: registeredTextures,
    warnings: [...parsed.warnings],
  }
}

export function encodeBrushSharePayload(pkg: SaierBrushPackageV1): string {
  const compact: SaierBrushPackageV1 = {
    ...pkg,
    preview: undefined,
  }
  const json = JSON.stringify(compact)
  if (utf8ByteLength(json) > SAIER_BRUSH_SHARE_URL_MAX_BYTES)
    throw new Error('brush_share_payload_too_large')
  return toBase64Url(new TextEncoder().encode(json))
}

export function decodeBrushSharePayload(encoded: string): ParsedBrushPackage {
  const trimmed = encoded.trim()
  if (!trimmed || trimmed.length > SAIER_BRUSH_SHARE_URL_MAX_BYTES * 2)
    throw new Error('invalid_brush_share_payload')
  const bytes = fromBase64Url(trimmed)
  const json = new TextDecoder().decode(bytes)
  return parseBrushPackage(json)
}

export function normalizeBrushPresetRecord(value: unknown): BrushPreset | undefined {
  const record = asRecord(value)
  if (!record)
    return undefined

  const id = nonEmptyString(record.id)
  const name = nonEmptyString(record.name)
  const rawEngine = nonEmptyString(record.engine) ?? 'simple'
  const isLegacyBlurEngine = rawEngine.toLowerCase() === 'blur'
  const engine = isLegacyBlurEngine ? 'smudge' : rawEngine
  const tipId = nonEmptyString(record.tipId) ?? 'round-hard'
  const size = finiteNumber(record.size)
  const opacity = finiteNumber(record.opacity)
  const spacing = finiteNumber(record.spacing)
  const hardness = finiteNumber(record.hardness)
  if (!id || !name || size === undefined || opacity === undefined || spacing === undefined || hardness === undefined)
    return undefined

  const sourceRaw = nonEmptyString(record.source) as BrushPresetSource | undefined
  const licenseRaw = nonEmptyString(record.license) as BrushLicense | undefined
  const preset: BrushPreset = {
    id,
    name,
    engine,
    tipId,
    size: Math.max(1, size),
    opacity: clamp01(opacity),
    spacing: Math.max(0.01, spacing),
    hardness: clamp01(hardness),
  }

  const icon = nonEmptyString(record.icon)
  if (icon)
    preset.icon = icon
  const group = nonEmptyString(record.group)
  if (group)
    preset.group = group
  const sortOrder = finiteNumber(record.sortOrder)
  if (sortOrder !== undefined) {
    const truncated = Math.trunc(sortOrder)
    preset.sortOrder = clampRange(truncated === 0 ? 0 : truncated, -2147483648, 2147483647)
  }
  const toolHint = nonEmptyString(record.toolHint)
  if (toolHint)
    preset.toolHint = toolHint.toLowerCase()
  else if (isLegacyBlurEngine)
    preset.toolHint = 'blur'
  if (sourceRaw && VALID_SOURCES.has(sourceRaw))
    preset.source = sourceRaw
  if (typeof record.custom === 'boolean')
    preset.custom = record.custom
  if (Array.isArray(record.tags))
    preset.tags = record.tags.filter((t): t is string => typeof t === 'string' && t.trim().length > 0)
  const description = nonEmptyString(record.description)
  if (description)
    preset.description = description
  const author = parseAuthor(record.author)
  if (author)
    preset.author = author
  if (licenseRaw && VALID_LICENSES.has(licenseRaw))
    preset.license = licenseRaw
  const version = nonEmptyString(record.version)
  if (version)
    preset.version = version
  const remixedFrom = parseRemixSource(record.remixedFrom)
  if (remixedFrom)
    preset.remixedFrom = remixedFrom

  const numFields = [
    'roundness',
    'rotation',
    'scatter',
    'scatterAlong',
    'sizeJitter',
    'opacityJitter',
    'angleJitter',
    'hueJitter',
    'saturationJitter',
    'lightnessJitter',
    'fgBgJitter',
    'colorPressureShift',
    'colorVelocityShift',
    'dualTipScale',
    'dualTipScatter',
    'dualTipRotation',
    'dualTipStrength',
    'seed',
    'smudge',
    'colorAmount',
    'dilution',
    'persistence',
    'wetEdge',
    'blending',
    'mixPressureFloor',
    'pressureColorLoad',
    'pressureBlending',
    'pressureDilution',
    'density',
    'pigmentMix',
    'pigmentLuminancePreserve',
    'waterAmount',
    'waterDiffusion',
    'granulation',
    'backrunStrength',
    'impastoDepth',
    'impastoGloss',
    'tiltSize',
    'tiltRoundness',
    'tiltAngleFollow',
    'tiltScatter',
    'tiltTextureDensity',
    'paperTextureStrength',
    'paperTextureScale',
    'flow',
    'minSizeRatio',
    'maxSizeRatio',
    'minOpacity',
    'maxOpacity',
    'taperIn',
    'taperOut',
    'taperMinFactor',
  ] as const

  for (const field of numFields) {
    const val = finiteNumber(record[field])
    if (val !== undefined)
      (preset as unknown as Record<string, unknown>)[field] = val
  }

  if (preset.hueJitter !== undefined)
    preset.hueJitter = clamp01(preset.hueJitter)
  if (preset.saturationJitter !== undefined)
    preset.saturationJitter = clamp01(preset.saturationJitter)
  if (preset.lightnessJitter !== undefined)
    preset.lightnessJitter = clamp01(preset.lightnessJitter)
  if (preset.blending !== undefined)
    preset.blending = clamp01(preset.blending)
  if (preset.mixPressureFloor !== undefined)
    preset.mixPressureFloor = clampRange(preset.mixPressureFloor, 0, 0.99)
  if (preset.pressureColorLoad !== undefined)
    preset.pressureColorLoad = clamp01(preset.pressureColorLoad)
  if (preset.pressureBlending !== undefined)
    preset.pressureBlending = clamp01(preset.pressureBlending)
  if (preset.pressureDilution !== undefined)
    preset.pressureDilution = clamp01(preset.pressureDilution)
  if (preset.pigmentMix !== undefined)
    preset.pigmentMix = clamp01(preset.pigmentMix)
  if (preset.pigmentLuminancePreserve !== undefined)
    preset.pigmentLuminancePreserve = clamp01(preset.pigmentLuminancePreserve)
  if (preset.waterAmount !== undefined)
    preset.waterAmount = clamp01(preset.waterAmount)
  if (preset.waterDiffusion !== undefined)
    preset.waterDiffusion = clamp01(preset.waterDiffusion)
  if (preset.granulation !== undefined)
    preset.granulation = clamp01(preset.granulation)
  if (preset.backrunStrength !== undefined)
    preset.backrunStrength = clamp01(preset.backrunStrength)
  if (preset.impastoDepth !== undefined)
    preset.impastoDepth = clamp01(preset.impastoDepth)
  if (preset.impastoGloss !== undefined)
    preset.impastoGloss = clamp01(preset.impastoGloss)
  if (preset.fgBgJitter !== undefined)
    preset.fgBgJitter = clamp01(preset.fgBgJitter)
  if (preset.colorPressureShift !== undefined)
    preset.colorPressureShift = clampRange(preset.colorPressureShift, -1, 1)
  if (preset.colorVelocityShift !== undefined)
    preset.colorVelocityShift = clampRange(preset.colorVelocityShift, -1, 1)
  if (preset.dualTipScale !== undefined)
    preset.dualTipScale = clampRange(preset.dualTipScale, 0.1, 4)
  if (preset.dualTipScatter !== undefined)
    preset.dualTipScatter = clampRange(preset.dualTipScatter, 0, 2)
  if (preset.dualTipStrength !== undefined)
    preset.dualTipStrength = clamp01(preset.dualTipStrength)
  if (preset.seed !== undefined) {
    const clamped = clampRange(Math.trunc(preset.seed), 0, 0xFFFFFFFF)
    preset.seed = clamped === 0 ? 0 : clamped
  }

  const seedHexRaw = nonEmptyString(record.seedHex)
  if (seedHexRaw && /^[0-9a-f]{1,16}$/i.test(seedHexRaw)) {
    const normalizedHex = seedHexRaw.toLowerCase()
    preset.seedHex = normalizedHex
    // Always derive low-32 seed from seedHex when present so TS matches Rust seedHex precedence.
    preset.seed = Number(BigInt(`0x${normalizedHex}`) & 0xFFFFFFFFn)
  }

  const dualTipId = nonEmptyString(record.dualTipId)
  if (dualTipId)
    preset.dualTipId = dualTipId
  if (
    record.dualTipBlend === 'multiply'
    || record.dualTipBlend === 'subtract'
    || record.dualTipBlend === 'min'
    || record.dualTipBlend === 'overlay'
  ) {
    preset.dualTipBlend = record.dualTipBlend
  }

  if (typeof record.angleFollow === 'boolean')
    preset.angleFollow = record.angleFollow
  if (typeof record.keepOpacity === 'boolean')
    preset.keepOpacity = record.keepOpacity
  if (typeof record.binaryMode === 'boolean')
    preset.binaryMode = record.binaryMode
  const paperTextureId = nonEmptyString(record.paperTextureId)
  if (paperTextureId)
    preset.paperTextureId = paperTextureId
  if (record.blendMode === 'source-over' || record.blendMode === 'max-alpha')
    preset.blendMode = record.blendMode
  if (record.pressureFallback === 'fixed' || record.pressureFallback === 'none' || record.pressureFallback === 'velocity')
    preset.pressureFallback = record.pressureFallback
  const sizeCurve = sanitizePressureCurveConfig(record.sizeCurve)
  if (sizeCurve !== undefined)
    preset.sizeCurve = sizeCurve
  const opacityCurve = sanitizePressureCurveConfig(record.opacityCurve)
  if (opacityCurve !== undefined)
    preset.opacityCurve = opacityCurve
  const pressureCurve = sanitizePressureCurveConfig(record.pressureCurve)
  if (pressureCurve !== undefined)
    preset.pressureCurve = pressureCurve

  const extractCurveMinMax = (cfg: PressureCurveConfig | undefined): { min?: number, max?: number } => {
    if (typeof cfg !== 'object' || cfg === null || Array.isArray(cfg) || !('gamma' in cfg))
      return {}
    return { min: cfg.min, max: cfg.max }
  }
  const sizeBounds = extractCurveMinMax(preset.sizeCurve !== undefined ? preset.sizeCurve : preset.pressureCurve)
  const opacityBounds = extractCurveMinMax(preset.opacityCurve !== undefined ? preset.opacityCurve : preset.pressureCurve)
  if (preset.minSizeRatio === undefined && sizeBounds.min !== undefined)
    preset.minSizeRatio = clamp01(sizeBounds.min)
  if (preset.maxSizeRatio === undefined && sizeBounds.max !== undefined)
    preset.maxSizeRatio = clampRange(sizeBounds.max, 0, 4)
  if (preset.minOpacity === undefined && opacityBounds.min !== undefined)
    preset.minOpacity = clamp01(opacityBounds.min)
  if (preset.maxOpacity === undefined && opacityBounds.max !== undefined)
    preset.maxOpacity = clamp01(opacityBounds.max)

  preset.capabilities = inferBrushCapabilities(preset)
  return preset
}

const VALID_CURVE_PRESETS = new Set([
  'linear',
  'ease-in',
  'ease-out',
  'ease-in-out',
  'soft',
  'firm',
  'cubic',
  's-curve',
])

function sanitizePressureCurveConfig(raw: unknown): PressureCurveConfig | undefined {
  if (typeof raw === 'string') {
    const trimmed = raw.trim().toLowerCase()
    return VALID_CURVE_PRESETS.has(trimmed) ? (trimmed as PressureCurveConfig) : undefined
  }
  if (Array.isArray(raw)) {
    const pts = raw
      .filter(
        (item): item is { x: number, y: number } =>
          typeof item === 'object'
          && item !== null
          && typeof (item as { x?: unknown }).x === 'number'
          && Number.isFinite((item as { x: number }).x)
          && typeof (item as { y?: unknown }).y === 'number'
          && Number.isFinite((item as { y: number }).y),
      )
      .map(pt => ({ x: clamp01(pt.x), y: clamp01(pt.y) }))
    return pts.length > 0 ? pts : undefined
  }
  if (typeof raw === 'object' && raw !== null) {
    const obj = raw as Record<string, unknown>
    if (typeof obj.gamma === 'number' && Number.isFinite(obj.gamma)) {
      return {
        ...(typeof obj.kind === 'string' && obj.kind.trim().length > 0 ? { kind: obj.kind.trim() } : {}),
        gamma: clampRange(obj.gamma, 0.05, 8),
        ...(typeof obj.min === 'number' && Number.isFinite(obj.min) ? { min: clamp01(obj.min) } : {}),
        ...(typeof obj.max === 'number' && Number.isFinite(obj.max) ? { max: clampRange(obj.max, 0, 4) } : {}),
      }
    }
  }
  return undefined
}

export function computeBytesFingerprint(bytes: Uint8Array): string {
  let hash = 0xCBF29CE484222325n
  const prime = 0x100000001B3n
  const mask = 0xFFFFFFFFFFFFFFFFn
  for (let i = 0; i < bytes.length; i++) {
    hash ^= BigInt(bytes[i]!)
    hash = (hash * prime) & mask
  }
  return hash.toString(16).padStart(16, '0')
}

export function computeBrushPackageDigest(pkg: SaierBrushPackageV1): string {
  const payload = JSON.stringify({
    format: pkg.format,
    version: pkg.version,
    packageId: pkg.packageId,
    presets: pkg.presets,
    assets: pkg.assets,
  })
  return computeBytesFingerprint(new TextEncoder().encode(payload))
}

function encodeBitmapAsset(
  id: string,
  name: string,
  kind: 'tip' | 'paper',
  width: number,
  height: number,
  alpha: Uint8Array,
  sha256?: string,
): BrushBitmapAsset {
  if (width <= 0 || height <= 0 || width > SAIER_BRUSH_PACKAGE_MAX_ASSET_DIMENSION || height > SAIER_BRUSH_PACKAGE_MAX_ASSET_DIMENSION)
    throw new Error(`Brush asset "${id}" exceeds ${SAIER_BRUSH_PACKAGE_MAX_ASSET_DIMENSION}px limit`)
  const expected = width * height
  const normalized = alpha.length === expected ? alpha : alpha.subarray(0, expected)
  return {
    id,
    name,
    kind,
    width,
    height,
    sha256: sha256 || computeBytesFingerprint(normalized),
    encoding: 'raw-gray8-base64',
    data: toBase64(normalized),
  }
}

function decodeTipAsset(value: unknown, warnings: string[]): BrushTip | undefined {
  const asset = parseBitmapAsset(value, 'tip', warnings)
  if (!asset)
    return undefined
  return {
    id: asset.id,
    name: asset.name,
    shape: 'bitmap',
    hardness: 0,
    width: asset.width,
    height: asset.height,
    alpha: asset.alpha,
    sha256: asset.sha256,
    custom: true,
  }
}

function decodeTextureAsset(value: unknown, warnings: string[]): PaperTexture | undefined {
  const asset = parseBitmapAsset(value, 'paper', warnings)
  if (!asset)
    return undefined
  return {
    id: asset.id,
    name: asset.name,
    seed: 1,
    scale: 8,
    contrast: 0.6,
    min: 0.4,
    width: asset.width,
    height: asset.height,
    alpha: asset.alpha,
    sha256: asset.sha256,
    custom: true,
  }
}

function parseBitmapAsset(
  value: unknown,
  expectedKind: 'tip' | 'paper',
  warnings: string[],
): { id: string, name: string, width: number, height: number, sha256: string, alpha: Uint8Array } | undefined {
  const record = asRecord(value)
  if (!record)
    return undefined
  const id = nonEmptyString(record.id)
  const name = nonEmptyString(record.name) ?? id
  const width = finiteNumber(record.width)
  const height = finiteNumber(record.height)
  const data = nonEmptyString(record.data)
  const encoding = nonEmptyString(record.encoding)
  if (!id || !name || width === undefined || height === undefined || !data)
    return undefined

  if (
    !Number.isInteger(width)
    || !Number.isInteger(height)
    || width <= 0
    || height <= 0
    || width > SAIER_BRUSH_PACKAGE_MAX_ASSET_DIMENSION
    || height > SAIER_BRUSH_PACKAGE_MAX_ASSET_DIMENSION
  ) {
    throw new Error('brush_asset_dimension_out_of_bounds')
  }

  if (encoding !== 'raw-gray8-base64') {
    warnings.push(`Skipped ${expectedKind} "${id}": unsupported encoding "${encoding ?? 'unknown'}"`)
    return undefined
  }

  const alpha = fromBase64(data)
  if (alpha.length !== width * height)
    throw new Error('brush_asset_length_mismatch')

  return {
    id,
    name,
    width,
    height,
    sha256: nonEmptyString(record.sha256) ?? computeBytesFingerprint(alpha),
    alpha,
  }
}

/**
 * Validates and normalizes an external HTTPS URL for creator support links
 * or full-pack store pages. Rejects non-HTTPS schemes, embedded credentials,
 * control characters/whitespace, and excessively long URLs.
 */
export function sanitizeExternalHttpsUrl(raw: unknown): string | undefined {
  if (typeof raw !== 'string')
    return undefined
  const trimmed = raw.trim()
  if (!trimmed || trimmed.length > SAIER_BRUSH_MAX_EXTERNAL_URL_LENGTH)
    return undefined
  if (hasWhitespaceOrControl(trimmed))
    return undefined
  let parsed: URL
  try {
    parsed = new URL(trimmed)
  }
  catch {
    return undefined
  }
  if (parsed.protocol !== 'https:' || parsed.username || parsed.password || !parsed.hostname)
    return undefined
  const normalized = parsed.href
  if (normalized.length > SAIER_BRUSH_MAX_EXTERNAL_URL_LENGTH)
    return undefined
  return normalized
}

/**
 * Classifies a sanitized HTTPS URL into a known creator support/store platform
 * using strict hostname matching (and `/sponsors/` prefix for GitHub).
 */
export function classifySupportPlatform(url: string): BrushSupportPlatform {
  let parsed: URL
  try {
    parsed = new URL(url)
  }
  catch {
    return 'website'
  }
  const host = parsed.hostname.toLowerCase()
  const isHost = (domain: string) => host === domain || host.endsWith(`.${domain}`)
  if (isHost('afdian.com') || isHost('afdian.net'))
    return 'afdian'
  if (isHost('ko-fi.com'))
    return 'kofi'
  if (isHost('gumroad.com'))
    return 'gumroad'
  if (isHost('booth.pm'))
    return 'booth'
  if (isHost('patreon.com'))
    return 'patreon'
  if (isHost('github.com') && parsed.pathname.toLowerCase().startsWith('/sponsors/'))
    return 'github-sponsors'
  return 'website'
}

/**
 * Normalizes and deduplicates up to {@link SAIER_BRUSH_MAX_SUPPORT_LINKS}
 * creator support / store links, forcing strict HTTPS validation and hostname-based
 * platform classification.
 */
export function normalizeSupportLinks(raw: unknown): BrushSupportLink[] {
  if (!Array.isArray(raw))
    return []
  const seen = new Set<string>()
  const out: BrushSupportLink[] = []
  for (const item of raw) {
    if (out.length >= SAIER_BRUSH_MAX_SUPPORT_LINKS)
      break
    let rawUrl: unknown
    let rawLabel: unknown
    if (typeof item === 'string') {
      rawUrl = item
    }
    else {
      const rec = asRecord(item)
      if (!rec)
        continue
      rawUrl = rec.url
      rawLabel = rec.label
    }
    const url = sanitizeExternalHttpsUrl(rawUrl)
    if (!url || seen.has(url))
      continue
    seen.add(url)
    const platform = classifySupportPlatform(url)
    const label = trimToMax(rawLabel, 64)
    out.push({
      platform,
      url,
      ...(label ? { label } : {}),
    })
  }
  return out
}

/**
 * Formats a human-readable platform name for UI chips/buttons. For unrecognized
 * `'website'` URLs, returns the explicit hostname so destination origin stays clear.
 */
export function formatSupportPlatformName(
  platform: BrushSupportPlatform,
  locale: 'en' | 'zh' = 'en',
  url?: string,
): string {
  switch (platform) {
    case 'afdian':
      return locale === 'zh' ? '爱发电' : 'Afdian'
    case 'kofi':
      return 'Ko-fi'
    case 'gumroad':
      return 'Gumroad'
    case 'booth':
      return 'BOOTH'
    case 'patreon':
      return 'Patreon'
    case 'github-sponsors':
      return 'GitHub Sponsors'
    case 'website': {
      if (url) {
        try {
          return new URL(url).hostname.replace(/^www\./i, '')
        }
        catch {
          // Fall back below
        }
      }
      return locale === 'zh' ? '外链' : 'Website'
    }
  }
}

function parseAuthor(value: unknown): BrushAuthor | undefined {
  const record = asRecord(value)
  const name = record ? nonEmptyString(record.name) : undefined
  if (!name)
    return undefined
  const handle = nonEmptyString(record!.handle)
  const url = sanitizeExternalHttpsUrl(record!.url)
  const supportLinks = normalizeSupportLinks(record!.supportLinks)
  return {
    name,
    ...(handle ? { handle } : {}),
    ...(url ? { url } : {}),
    ...(supportLinks.length > 0 ? { supportLinks } : {}),
  }
}

function hasWhitespaceOrControl(value: string): boolean {
  for (let i = 0; i < value.length; i++) {
    const code = value.charCodeAt(i)
    if (code <= 32 || code === 127)
      return true
  }
  return false
}

function trimToMax(value: unknown, maxLen: number): string | undefined {
  const str = nonEmptyString(value)
  if (!str)
    return undefined
  return str.length > maxLen ? str.slice(0, maxLen).trim() : str
}

function parseRemixSource(value: unknown): BrushPreset['remixedFrom'] {
  const record = asRecord(value)
  if (!record)
    return undefined
  const presetId = nonEmptyString(record.presetId)
  const name = nonEmptyString(record.name)
  if (!presetId || !name)
    return undefined
  const author = nonEmptyString(record.author)
  const packageHash = nonEmptyString(record.packageHash)
  return {
    presetId,
    name,
    ...(author ? { author } : {}),
    ...(packageHash ? { packageHash } : {}),
  }
}

function ensureUniqueId(id: string, used: Set<string>): string {
  if (!used.has(id))
    return id
  let index = 2
  let candidate = `${id}-${index}`
  while (used.has(candidate)) {
    index += 1
    candidate = `${id}-${index}`
  }
  return candidate
}

function slugify(value: string): string {
  return value
    .trim()
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '') || 'brush-pack'
}

export function toBase64(bytes: Uint8Array): string {
  if (typeof globalThis.btoa === 'function') {
    let binary = ''
    const chunkSize = 0x8000
    for (let i = 0; i < bytes.length; i += chunkSize)
      binary += String.fromCharCode(...bytes.subarray(i, i + chunkSize))
    return globalThis.btoa(binary)
  }
  // Node fallback when btoa is unavailable
  const nodeBuf = Reflect.get(globalThis, 'Buffer') as { from?: (b: Uint8Array) => { toString: (enc: string) => string } } | undefined
  if (nodeBuf?.from)
    return nodeBuf.from(bytes).toString('base64')
  throw new Error('Base64 encoding unavailable in current runtime')
}

export function fromBase64(b64: string): Uint8Array {
  if (typeof globalThis.atob === 'function') {
    const binary = globalThis.atob(b64)
    const out = new Uint8Array(binary.length)
    for (let i = 0; i < binary.length; i++)
      out[i] = binary.charCodeAt(i)
    return out
  }
  const nodeBuf = Reflect.get(globalThis, 'Buffer') as { from?: (s: string, enc: string) => Uint8Array } | undefined
  if (nodeBuf?.from)
    return new Uint8Array(nodeBuf.from(b64, 'base64'))
  throw new Error('Base64 decoding unavailable in current runtime')
}

function toBase64Url(bytes: Uint8Array): string {
  return toBase64(bytes).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/g, '')
}

function fromBase64Url(str: string): Uint8Array {
  const padded = str.replace(/-/g, '+').replace(/_/g, '/') + '='.repeat((4 - (str.length % 4)) % 4)
  return fromBase64(padded)
}

function utf8ByteLength(value: string): number {
  return new TextEncoder().encode(value).byteLength
}

function safeJsonParse(value: string): unknown {
  try {
    return JSON.parse(value)
  }
  catch {
    return undefined
  }
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null ? value as Record<string, unknown> : undefined
}

function nonEmptyString(value: unknown): string | undefined {
  return typeof value === 'string' && value.trim().length > 0 ? value.trim() : undefined
}

function finiteNumber(value: unknown): number | undefined {
  return typeof value === 'number' && Number.isFinite(value) ? value : undefined
}

function clamp01(value: number): number {
  return clampRange(value, 0, 1)
}

function clampRange(value: number, min: number, max: number): number {
  if (value < min)
    return min
  if (value > max)
    return max
  return value
}
