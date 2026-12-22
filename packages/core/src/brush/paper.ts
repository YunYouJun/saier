export type BuiltinPaperTextureId = 'cold-press' | 'rough' | 'linen' | 'watercolor-cotton' | 'canvas-weave'
export type PaperTextureId = BuiltinPaperTextureId | (string & {})

export interface PaperTexture {
  id: PaperTextureId
  name?: string
  seed: number
  scale: number
  contrast: number
  min: number
  /** Custom grayscale tileable texture width (1..512). */
  width?: number
  /** Custom grayscale tileable texture height (1..512). */
  height?: number
  /** Custom grayscale coverage bytes (`0..255`), length `width * height`. */
  alpha?: Uint8Array
  /** Optional content fingerprint for deduplication & marketplace assets. */
  sha256?: string
  /** True for user-uploaded or imported paper textures. */
  custom?: boolean
}

export const BUILTIN_PAPER_TEXTURES: readonly PaperTexture[] = [
  {
    id: 'cold-press',
    name: 'Cold Press',
    seed: 1729,
    scale: 9,
    contrast: 0.6,
    min: 0.46,
  },
  {
    id: 'rough',
    name: 'Rough Paper',
    seed: 3191,
    scale: 6,
    contrast: 0.78,
    min: 0.34,
  },
  {
    id: 'linen',
    name: 'Linen',
    seed: 7477,
    scale: 11,
    contrast: 0.52,
    min: 0.5,
  },
  {
    id: 'watercolor-cotton',
    name: 'Watercolor Cotton',
    seed: 5113,
    scale: 13,
    contrast: 0.68,
    min: 0.38,
  },
  {
    id: 'canvas-weave',
    name: 'Canvas Weave',
    seed: 8831,
    scale: 8,
    contrast: 0.62,
    min: 0.42,
  },
]

export class PaperTextureRegistry {
  private readonly textures = new Map<PaperTextureId, PaperTexture>()

  constructor(textures: readonly PaperTexture[] = []) {
    for (const texture of textures)
      this.register(texture)
  }

  register(texture: PaperTexture): void {
    this.textures.set(texture.id, clonePaperTexture(texture))
  }

  unregister(id: PaperTextureId): boolean {
    return this.textures.delete(id)
  }

  get(id: PaperTextureId): PaperTexture | undefined {
    const texture = this.textures.get(id)
    return texture ? clonePaperTexture(texture) : undefined
  }

  list(): PaperTexture[] {
    return [...this.textures.values()].map(clonePaperTexture)
  }
}

const customPaperTextures = new Map<PaperTextureId, PaperTexture>()

export function registerCustomPaperTexture(texture: PaperTexture): PaperTexture {
  const normalized = clonePaperTexture({
    ...texture,
    custom: texture.custom ?? true,
  })
  customPaperTextures.set(normalized.id, normalized)
  return clonePaperTexture(normalized)
}

export function unregisterCustomPaperTexture(id: PaperTextureId): boolean {
  return customPaperTextures.delete(id)
}

export function clearCustomPaperTextures(): void {
  customPaperTextures.clear()
}

export function getPaperTexture(id: PaperTextureId | undefined): PaperTexture | undefined {
  if (!id)
    return undefined
  return customPaperTextures.get(id) ?? getBuiltinPaperTexture(id)
}

export function listPaperTextures(): PaperTexture[] {
  const out = BUILTIN_PAPER_TEXTURES.map(clonePaperTexture)
  for (const texture of customPaperTextures.values())
    out.push(clonePaperTexture(texture))
  return out
}

/**
 * Deterministic document-space paper grain. Returns a coverage multiplier in
 * `0..1`; callers blend it with `1` according to strength.
 */
export function samplePaper(
  textureId: PaperTextureId | undefined,
  docX: number,
  docY: number,
  scale = 1,
): number {
  const texture = getPaperTexture(textureId)
  if (!texture)
    return 1

  return samplePaperTexture(texture, docX, docY, scale)
}

/**
 * Sample a pre-resolved {@link PaperTexture} directly (avoids per-pixel
 * registry lookups in rasterizer hot loops).
 */
export function samplePaperTexture(
  texture: PaperTexture,
  docX: number,
  docY: number,
  scale = 1,
): number {
  const safeScale = clampRange(scale, 0.1, 16)
  if (texture.width && texture.height && texture.alpha)
    return sampleTiledBitmapPaper(texture, docX / safeScale, docY / safeScale)

  const sx = docX / safeScale
  const sy = docY / safeScale
  const x = Math.floor(sx / texture.scale)
  const y = Math.floor(sy / texture.scale)
  const fine = hash2(Math.floor(sx), Math.floor(sy), texture.seed)
  const coarse = smoothNoise(x, y, texture.seed)

  let pattern = 0.5
  if (texture.id === 'linen')
    pattern = (Math.sin(sx * 0.9) * Math.sin(sy * 0.9) + 1) * 0.5
  else if (texture.id === 'canvas-weave')
    pattern = ((Math.sin(sx * 0.72) + 1) * 0.5) * 0.5 + ((Math.sin(sy * 0.72) + 1) * 0.5) * 0.5
  else if (texture.id === 'watercolor-cotton')
    pattern = smoothNoise(Math.floor(sx / 22), Math.floor(sy / 22), texture.seed + 19)

  const grain = clamp01(coarse * 0.62 + fine * 0.28 + pattern * 0.1)
  const shaped = grain ** (1 + texture.contrast)
  return clamp01(texture.min + shaped * (1 - texture.min))
}

export function getBuiltinPaperTexture(id: PaperTextureId | undefined): PaperTexture | undefined {
  return BUILTIN_PAPER_TEXTURES.find(texture => texture.id === id)
}

function sampleTiledBitmapPaper(texture: PaperTexture, sx: number, sy: number): number {
  const width = texture.width!
  const height = texture.height!
  const data = texture.alpha!
  if (data.length < width * height)
    return 1

  const x0 = modInt(Math.floor(sx), width)
  const y0 = modInt(Math.floor(sy), height)
  const x1 = modInt(x0 + 1, width)
  const y1 = modInt(y0 + 1, height)
  const fx = sx - Math.floor(sx)
  const fy = sy - Math.floor(sy)

  const a00 = data[y0 * width + x0]! / 255
  const a10 = data[y0 * width + x1]! / 255
  const a01 = data[y1 * width + x0]! / 255
  const a11 = data[y1 * width + x1]! / 255
  const top = a00 + (a10 - a00) * fx
  const bottom = a01 + (a11 - a01) * fx
  return clamp01(top + (bottom - top) * fy)
}

function modInt(value: number, mod: number): number {
  const r = value % mod
  return r < 0 ? r + mod : r
}

function clonePaperTexture(texture: PaperTexture): PaperTexture {
  return {
    ...texture,
    ...(texture.alpha ? { alpha: new Uint8Array(texture.alpha) } : {}),
  }
}

function smoothNoise(x: number, y: number, seed: number): number {
  const corners = (
    hash2(x - 1, y - 1, seed)
    + hash2(x + 1, y - 1, seed)
    + hash2(x - 1, y + 1, seed)
    + hash2(x + 1, y + 1, seed)
  ) / 16
  const sides = (
    hash2(x - 1, y, seed)
    + hash2(x + 1, y, seed)
    + hash2(x, y - 1, seed)
    + hash2(x, y + 1, seed)
  ) / 8
  const center = hash2(x, y, seed) / 4
  return corners + sides + center
}

function hash2(x: number, y: number, seed: number): number {
  let h = x * 374761393 + y * 668265263 + seed * 1442695041
  h = (h ^ (h >>> 13)) * 1274126177
  h = h ^ (h >>> 16)
  return ((h >>> 0) & 0xFFFF) / 0xFFFF
}

function clampRange(value: number, min: number, max: number): number {
  if (value < min)
    return min
  if (value > max)
    return max
  return value
}

function clamp01(value: number): number {
  return clampRange(value, 0, 1)
}
