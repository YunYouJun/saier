import type { BrushPreset, BrushPresetId, BrushTip, PaperTexture } from '@saier/core'
import {
  extractAbrBrushTips,
  parseBrushPackage,
  parseMyPaintBrushPreset,
  registerCustomBrushTip,
  registerCustomPaperTexture,
} from '@saier/core'
import { extractBrushPackageFromPng, isPngBytes } from './brushShareCard'

export type BrushPresetImportFormat = 'mypaint' | 'saierbrush' | 'abr' | 'png-card'

export type BrushPresetImportFailureReason
  = | 'empty_file'
    | 'invalid_mypaint'
    | 'invalid_saierbrush'
    | 'invalid_abr'
    | 'invalid_png_card'
    | 'unsupported_format'
    | 'unsupported_sai'

export interface BrushPresetImportOptions {
  existingIds?: Iterable<BrushPresetId | string>
  fileName?: string
  /** Register extracted custom bitmap tips & textures immediately (default true). */
  registerAssets?: boolean
}

export interface BrushPresetImportResult {
  format: BrushPresetImportFormat
  preset: BrushPreset
  presets: BrushPreset[]
  tips: BrushTip[]
  textures: PaperTexture[]
  warnings: string[]
}

export class BrushPresetImportError extends Error {
  constructor(readonly reason: BrushPresetImportFailureReason) {
    super(reason)
    this.name = 'BrushPresetImportError'
  }
}

const MYPAINT_SETTING_KEYS = [
  'radius_logarithmic',
  'opaque',
  'hardness',
  'dabs_per_actual_radius',
  'smudge',
  'smudge_length',
] as const

const MYPAINT_SETTING_KEY_PATTERN = new RegExp(`^(?:${MYPAINT_SETTING_KEYS.join('|')})\\s+-?\\d`, 'm')

export function parseBrushPresetImportBytes(
  bytes: Uint8Array,
  options: BrushPresetImportOptions = {},
): BrushPresetImportResult {
  if (bytes.byteLength === 0)
    throw new BrushPresetImportError('empty_file')

  const fileName = options.fileName?.trim() ?? ''
  if (isSaiBrushFileName(fileName))
    throw new BrushPresetImportError('unsupported_sai')

  if (isPngBytes(bytes) || /\.png$/i.test(fileName)) {
    const pkgJson = extractBrushPackageFromPng(bytes)
    if (!pkgJson)
      throw new BrushPresetImportError('invalid_png_card')
    const result = parseSaierBrushPackageText(pkgJson, options)
    return {
      ...result,
      format: 'png-card',
    }
  }

  if (/\.abr$/i.test(fileName) || looksLikeAbrBinary(bytes)) {
    try {
      const abr = extractAbrBrushTips(bytes)
      const used = new Set(options.existingIds ?? [])
      const presets = abr.presets.map((raw) => {
        const next = { ...raw }
        next.id = uniqueImportedBrushPresetId(next.id, used)
        used.add(next.id)
        return next
      })
      if (options.registerAssets !== false) {
        for (const tip of abr.tips)
          registerCustomBrushTip(tip)
      }
      return {
        format: 'abr',
        preset: presets[0]!,
        presets,
        tips: abr.tips,
        textures: [],
        warnings: abr.warnings,
      }
    }
    catch {
      throw new BrushPresetImportError('invalid_abr')
    }
  }

  const text = new TextDecoder().decode(bytes)
  return parseBrushPresetImportText(text, options)
}

export function parseBrushPresetImportText(
  source: string,
  options: BrushPresetImportOptions = {},
): BrushPresetImportResult {
  const text = source.trim()
  if (!text)
    throw new BrushPresetImportError('empty_file')

  const fileName = options.fileName?.trim() ?? ''
  if (isSaiBrushFileName(fileName))
    throw new BrushPresetImportError('unsupported_sai')

  if (isSaierBrushFileName(fileName) || looksLikeSaierBrushPackage(text))
    return parseSaierBrushPackageText(text, options)

  const mypaintFile = isMyPaintBrushFileName(fileName)
  if (!mypaintFile && !looksLikeMyPaintBrushText(text))
    throw new BrushPresetImportError('unsupported_format')

  if (!looksLikeMyPaintBrushText(text))
    throw new BrushPresetImportError('invalid_mypaint')

  const preset = parseMyPaintBrushPreset(text)
  preset.id = uniqueImportedBrushPresetId(preset.id, options.existingIds)
  preset.source = 'mypaint'
  preset.custom = true
  preset.tags = uniqueTags([...(preset.tags ?? []), 'imported'])
  return {
    format: 'mypaint',
    preset,
    presets: [preset],
    tips: [],
    textures: [],
    warnings: [],
  }
}

export function isBrushPresetImportError(error: unknown): error is BrushPresetImportError {
  return error instanceof BrushPresetImportError
}

function parseSaierBrushPackageText(
  text: string,
  options: BrushPresetImportOptions,
): BrushPresetImportResult {
  try {
    const parsed = parseBrushPackage(text)
    if (options.registerAssets !== false) {
      for (const tip of parsed.tips)
        registerCustomBrushTip(tip)
      for (const texture of parsed.textures)
        registerCustomPaperTexture(texture)
    }

    const used = new Set(options.existingIds ?? [])
    const presets = parsed.presets.map((raw) => {
      const next = { ...raw }
      next.id = uniqueImportedBrushPresetId(next.id, used)
      used.add(next.id)
      next.custom = true
      if (!next.source || next.source === 'builtin')
        next.source = 'custom'
      return next
    })

    return {
      format: 'saierbrush',
      preset: presets[0]!,
      presets,
      tips: parsed.tips,
      textures: parsed.textures,
      warnings: parsed.warnings,
    }
  }
  catch {
    throw new BrushPresetImportError('invalid_saierbrush')
  }
}

function looksLikeSaierBrushPackage(text: string): boolean {
  const json = parseJsonRecord(text)
  return Boolean(json && json.format === 'saier.brush-package.v1')
}

function looksLikeAbrBinary(bytes: Uint8Array): boolean {
  if (bytes.length < 12)
    return false
  const version = (bytes[0]! << 8) | bytes[1]!
  if (version !== 6 && version !== 7 && version !== 10)
    return false
  return bytes[4] === 0x38 && bytes[5] === 0x42 && bytes[6] === 0x49 && bytes[7] === 0x4D // "8BIM"
}

function looksLikeMyPaintBrushText(text: string): boolean {
  const json = parseJsonRecord(text)
  if (json) {
    const settings = asRecord(json.settings)
    return Boolean(settings && MYPAINT_SETTING_KEYS.some(key => key in settings))
  }

  return MYPAINT_SETTING_KEY_PATTERN.test(text)
}

function uniqueImportedBrushPresetId(
  id: BrushPresetId,
  existingIds: Iterable<BrushPresetId | string> | undefined,
): BrushPresetId {
  const used = new Set(existingIds ?? [])
  if (!used.has(id))
    return id

  let index = 2
  let next = `${id}-${index}` as BrushPresetId
  while (used.has(next)) {
    index += 1
    next = `${id}-${index}` as BrushPresetId
  }
  return next
}

function isSaierBrushFileName(fileName: string): boolean {
  return /\.saierbrush(?:es)?(?:\.json)?$/i.test(fileName)
}

function isMyPaintBrushFileName(fileName: string): boolean {
  return /\.myb(?:\.json)?$/i.test(fileName)
}

function isSaiBrushFileName(fileName: string): boolean {
  return /\.(?:sai2tool|sai2br|sai2tex|conf|ini|bmp)$/i.test(fileName)
}

function uniqueTags(tags: string[]): string[] {
  return [...new Set(tags.map(tag => tag.trim()).filter(Boolean))]
}

function parseJsonRecord(text: string): Record<string, unknown> | undefined {
  try {
    return asRecord(JSON.parse(text))
  }
  catch {
    return undefined
  }
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null ? value as Record<string, unknown> : undefined
}
