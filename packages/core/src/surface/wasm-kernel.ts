import type { BrushTip } from '../brush/tips'
import type { BrushDab, CompositeMode, DirtyRect, RGBA, SurfaceSampleRegionOptions } from '../types'
import type { RasterizerKernel } from './kernel'
import type { RasterizeDabOptions } from './rasterizer'
import type { TiledSurface } from './TiledSurface'
import { getPaperTexture } from '../brush/paper'
import { getBrushTip } from '../brush/tips'
import { clampToSize, isEmpty } from '../math'
import { loadRasterizerKernel } from './kernel'
import { dabDirtyBounds, effectiveCoverageAlpha } from './rasterizer'
import { packTileKey } from './TiledSurface'

const EXPECTED_ABI_VERSION = 1
const PARAMS_BYTE_LEN = 200
const OUT_RGBA_BYTE_LEN = 32

const MODE_SOURCE_OVER = 0
const MODE_ERASE = 1
const MODE_LOCK_ALPHA = 2
const MODE_MAX_ALPHA = 3

const FLAG_BINARY_MODE = 1 << 2
const FLAG_BINARY_SINGLE_PIXEL = 1 << 3
const FLAG_LEGACY_SAMPLING = 1 << 4
const FLAG_NO_DAB = 1 << 5

const TIP_SHAPE_MAP: Record<BrushTip['shape'], number> = {
  'round': 0,
  'textured-round': 1,
  'chisel': 2,
  'flat-bristle': 3,
  'charcoal-rough': 4,
  'speckle': 5,
  'bitmap': 6,
}

const PAPER_KIND_MAP: Record<string, number> = {
  'cold-press': 1,
  'rough': 2,
  'linen': 3,
  'watercolor-cotton': 4,
  'canvas-weave': 5,
}

interface SaierWasmExports {
  memory: WebAssembly.Memory
  saier_wasm_abi_version: () => number
  saier_wasm_alloc: (len: number) => number
  saier_wasm_dealloc: (ptr: number, len: number) => void
  saier_wasm_rasterize_dab_rgba8: (
    paramsPtr: number,
    bufPtr: number,
    tipBmpPtr: number,
    paperBmpPtr: number,
  ) => void
  saier_wasm_rasterize_dab_batch_rgba8?: (
    dabsPtr: number,
    dabCount: number,
    bufPtr: number,
    bufOriginX: number,
    bufOriginY: number,
    bufWidth: number,
    bufHeight: number,
    tipBmpPtr: number,
    paperBmpPtr: number,
  ) => void
  saier_wasm_sample_region_rgba8: (
    paramsPtr: number,
    bufPtr: number,
    tipBmpPtr: number,
    paperBmpPtr: number,
    outRgbaPtr: number,
  ) => void
}

interface ScratchSlot {
  ptr: number
  cap: number
}

interface ResolvedDabResources {
  tip: BrushTip
  tipShape: number
  tipBmp: Uint8Array | undefined
  tipBmpW: number
  tipBmpH: number
  paper: ReturnType<typeof getPaperTexture>
  paperKind: number
  paperBmp: Uint8Array | undefined
  paperBmpW: number
  paperBmpH: number
  paperStrength: number
  wetEdge: number
  rotation: number
  cos: number
  sin: number
  roundness: number
  hardness: number
}

interface PreparedBatchDab {
  dab: BrushDab
  dirty: DirtyRect
  coverageAlpha: number
  modeFlags: number
  res: ResolvedDabResources
}

interface TileBatchBucket {
  tileX: number
  tileY: number
  left: number
  top: number
  right: number
  bottom: number
  dabs: PreparedBatchDab[]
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

function normalizeSampleRect(rect: DirtyRect): DirtyRect {
  if (isEmpty(rect))
    return { x: 0, y: 0, width: 0, height: 0 }
  const x = Math.floor(rect.x)
  const y = Math.floor(rect.y)
  const right = Math.ceil(rect.x + rect.width)
  const bottom = Math.ceil(rect.y + rect.height)
  if (right <= x || bottom <= y)
    return { x: 0, y: 0, width: 0, height: 0 }
  return { x, y, width: right - x, height: bottom - y }
}

/**
 * Instantiate the lightweight `saier-wasm` RGBA8 rasterizer/sampler kernel
 * from raw bytes or a pre-compiled `WebAssembly.Module`.
 *
 * Uses cached linear-memory views, cached bitmap tip/paper uploads, reusable
 * scratch buffers, and tile-grouped batch dispatch for zero per-dab overhead.
 */
export async function createWasmRasterizerKernel(
  source: BufferSource | WebAssembly.Module,
): Promise<RasterizerKernel> {
  const instantiated = source instanceof WebAssembly.Module
    ? await WebAssembly.instantiate(source, {})
    : (await WebAssembly.instantiate(source, {})).instance

  const exports = instantiated.exports as unknown as SaierWasmExports
  const abi = exports.saier_wasm_abi_version()
  if (abi !== EXPECTED_ABI_VERSION)
    throw new Error(`Unsupported saier-wasm ABI version: expected ${EXPECTED_ABI_VERSION}, got ${abi}`)

  const paramsPtr = exports.saier_wasm_alloc(PARAMS_BYTE_LEN)
  const outRgbaPtr = exports.saier_wasm_alloc(OUT_RGBA_BYTE_LEN)
  if (!paramsPtr || !outRgbaPtr)
    throw new Error('Failed to allocate saier-wasm control buffers')

  const pixelScratch: ScratchSlot = { ptr: 0, cap: 0 }
  const batchParamsScratch: ScratchSlot = { ptr: 0, cap: 0 }
  const tipScratch: ScratchSlot = { ptr: 0, cap: 0 }
  const paperScratch: ScratchSlot = { ptr: 0, cap: 0 }

  let cachedBuf: ArrayBufferLike | null = null
  let memU8: Uint8Array = new Uint8Array(exports.memory.buffer)
  let memDV: DataView = new DataView(exports.memory.buffer)
  let cachedTipRef: Uint8Array | undefined
  let cachedTipLen = 0
  let cachedTipPtr = 0
  let cachedPaperRef: Uint8Array | undefined
  let cachedPaperLen = 0
  let cachedPaperPtr = 0
  let disposed = false

  function syncMemoryViews(): void {
    const buffer = exports.memory.buffer
    if (buffer === cachedBuf)
      return
    cachedBuf = buffer
    memU8 = new Uint8Array(buffer)
    memDV = new DataView(buffer)
  }

  function assertAlive(): void {
    if (disposed)
      throw new Error('WasmRasterizerKernel has already been disposed')
  }

  function ensureScratch(slot: ScratchSlot, required: number): number {
    if (required <= 0)
      return 0
    if (slot.cap >= required)
      return slot.ptr
    if (slot.ptr)
      exports.saier_wasm_dealloc(slot.ptr, slot.cap)
    const nextCap = Math.max(required, slot.cap > 0 ? slot.cap * 2 : 16 * 1024)
    const nextPtr = exports.saier_wasm_alloc(nextCap)
    if (!nextPtr) {
      slot.ptr = 0
      slot.cap = 0
      throw new Error(`Failed to allocate ${nextCap} bytes in saier-wasm linear memory`)
    }
    slot.ptr = nextPtr
    slot.cap = nextCap
    syncMemoryViews()
    return nextPtr
  }

  function ensureTipUploaded(bytes: Uint8Array | undefined): number {
    if (!bytes || bytes.length === 0)
      return 0
    if (bytes === cachedTipRef && bytes.length === cachedTipLen && cachedTipPtr !== 0)
      return cachedTipPtr
    const ptr = ensureScratch(tipScratch, bytes.length)
    syncMemoryViews()
    memU8.set(bytes, ptr)
    cachedTipRef = bytes
    cachedTipLen = bytes.length
    cachedTipPtr = ptr
    return ptr
  }

  function ensurePaperUploaded(bytes: Uint8Array | undefined): number {
    if (!bytes || bytes.length === 0)
      return 0
    if (bytes === cachedPaperRef && bytes.length === cachedPaperLen && cachedPaperPtr !== 0)
      return cachedPaperPtr
    const ptr = ensureScratch(paperScratch, bytes.length)
    syncMemoryViews()
    memU8.set(bytes, ptr)
    cachedPaperRef = bytes
    cachedPaperLen = bytes.length
    cachedPaperPtr = ptr
    return ptr
  }

  function resolveDabResources(
    dab: NonNullable<SurfaceSampleRegionOptions['dab']>,
    legacySampling: boolean,
    usePaper: boolean,
  ): ResolvedDabResources {
    const rotation = -(dab.rotation ?? 0)
    const cos = rotation === 0 ? 1 : Math.cos(rotation)
    const sin = rotation === 0 ? 0 : Math.sin(rotation)
    const tip = getBrushTip(dab.tipId)
    const tipShape = TIP_SHAPE_MAP[tip.shape] ?? 0
    const roundness = legacySampling ? 1 : clampRange(dab.roundness ?? 1, 0.05, 1)
    const hardness = clamp01(dab.hardness ?? tip.hardness)
    const tipBmp = tip.shape === 'bitmap' && tip.width && tip.height && tip.alpha
      ? tip.alpha
      : undefined
    const tipBmpW = tipBmp ? tip.width! : 0
    const tipBmpH = tipBmp ? tip.height! : 0

    const wetEdge = clamp01(dab.wetEdge ?? 0)
    const paperStrength = usePaper ? clamp01(dab.paperTextureStrength ?? 0) : 0
    const paper = paperStrength > 0 && dab.paperTextureId
      ? getPaperTexture(dab.paperTextureId)
      : undefined
    const hasPaperBmp = Boolean(paper && paper.width && paper.height && paper.alpha)
    const paperKind = !paper
      ? 0
      : hasPaperBmp
        ? 6
        : (PAPER_KIND_MAP[paper.id] ?? 7)
    const paperBmp = hasPaperBmp ? paper!.alpha : undefined
    const paperBmpW = hasPaperBmp ? paper!.width! : 0
    const paperBmpH = hasPaperBmp ? paper!.height! : 0

    return {
      tip,
      tipShape,
      tipBmp,
      tipBmpW,
      tipBmpH,
      paper,
      paperKind,
      paperBmp,
      paperBmpW,
      paperBmpH,
      paperStrength,
      wetEdge,
      rotation,
      cos,
      sin,
      roundness,
      hardness,
    }
  }

  function writeDabParamsAt(
    byteOffset: number,
    originX: number,
    originY: number,
    width: number,
    height: number,
    dab: NonNullable<SurfaceSampleRegionOptions['dab']>,
    res: ResolvedDabResources,
    coverageAlpha: number,
    modeFlags: number,
  ): void {
    const dv = memDV
    const color = 'color' in dab ? (dab as BrushDab).color : { r: 0, g: 0, b: 0 }
    dv.setFloat64(byteOffset, dab.x, true)
    dv.setFloat64(byteOffset + 8, dab.y, true)
    dv.setFloat64(byteOffset + 16, dab.radius, true)
    dv.setFloat64(byteOffset + 24, res.cos, true)
    dv.setFloat64(byteOffset + 32, res.sin, true)
    dv.setFloat64(byteOffset + 40, res.roundness, true)
    dv.setFloat64(byteOffset + 48, res.hardness, true)
    dv.setFloat64(byteOffset + 56, coverageAlpha, true)
    dv.setFloat64(byteOffset + 64, clamp01(color.r), true)
    dv.setFloat64(byteOffset + 72, clamp01(color.g), true)
    dv.setFloat64(byteOffset + 80, clamp01(color.b), true)
    dv.setFloat64(byteOffset + 88, clamp01(res.tip.textureStrength ?? 0), true)
    dv.setFloat64(byteOffset + 96, res.wetEdge, true)
    dv.setFloat64(byteOffset + 104, res.paperStrength, true)
    dv.setFloat64(byteOffset + 112, dab.paperTextureScale ?? 1, true)
    dv.setFloat64(byteOffset + 120, res.paper?.scale ?? 1, true)
    dv.setFloat64(byteOffset + 128, res.paper?.contrast ?? 0, true)
    dv.setFloat64(byteOffset + 136, res.paper?.min ?? 1, true)
    dv.setInt32(byteOffset + 144, originX, true)
    dv.setInt32(byteOffset + 148, originY, true)
    dv.setUint32(byteOffset + 152, width, true)
    dv.setUint32(byteOffset + 156, height, true)
    dv.setUint32(byteOffset + 160, modeFlags, true)
    dv.setUint32(byteOffset + 164, res.tipShape, true)
    dv.setInt32(byteOffset + 168, res.tip.seed ?? defaultTipSeed(res.tip.shape), true)
    dv.setUint32(byteOffset + 172, res.tipBmpW, true)
    dv.setUint32(byteOffset + 176, res.tipBmpH, true)
    dv.setUint32(byteOffset + 180, res.paperKind, true)
    dv.setInt32(byteOffset + 184, res.paper?.seed ?? 0, true)
    dv.setUint32(byteOffset + 188, res.paperBmpW, true)
    dv.setUint32(byteOffset + 192, res.paperBmpH, true)
    dv.setUint32(byteOffset + 196, 0, true)
  }

  function writeNoDabParams(
    originX: number,
    originY: number,
    width: number,
    height: number,
    coverageAlpha: number,
    modeFlags: number,
  ): void {
    const dv = memDV
    dv.setFloat64(paramsPtr, 0, true)
    dv.setFloat64(paramsPtr + 8, 0, true)
    dv.setFloat64(paramsPtr + 16, 0, true)
    dv.setFloat64(paramsPtr + 24, 1, true)
    dv.setFloat64(paramsPtr + 32, 0, true)
    dv.setFloat64(paramsPtr + 40, 1, true)
    dv.setFloat64(paramsPtr + 48, 0, true)
    dv.setFloat64(paramsPtr + 56, coverageAlpha, true)
    dv.setFloat64(paramsPtr + 64, 0, true)
    dv.setFloat64(paramsPtr + 72, 0, true)
    dv.setFloat64(paramsPtr + 80, 0, true)
    dv.setFloat64(paramsPtr + 88, 0, true)
    dv.setFloat64(paramsPtr + 96, 0, true)
    dv.setFloat64(paramsPtr + 104, 0, true)
    dv.setFloat64(paramsPtr + 112, 1, true)
    dv.setFloat64(paramsPtr + 120, 1, true)
    dv.setFloat64(paramsPtr + 128, 0, true)
    dv.setFloat64(paramsPtr + 136, 0, true)
    dv.setInt32(paramsPtr + 144, originX, true)
    dv.setInt32(paramsPtr + 148, originY, true)
    dv.setUint32(paramsPtr + 152, width, true)
    dv.setUint32(paramsPtr + 156, height, true)
    dv.setUint32(paramsPtr + 160, modeFlags | FLAG_NO_DAB, true)
    dv.setUint32(paramsPtr + 164, 0, true)
    dv.setInt32(paramsPtr + 168, 0, true)
    dv.setUint32(paramsPtr + 172, 0, true)
    dv.setUint32(paramsPtr + 176, 0, true)
    dv.setUint32(paramsPtr + 180, 0, true)
    dv.setInt32(paramsPtr + 184, 0, true)
    dv.setUint32(paramsPtr + 188, 0, true)
    dv.setUint32(paramsPtr + 192, 0, true)
    dv.setUint32(paramsPtr + 196, 0, true)
  }

  function copyTileSubRectToWasm(
    tileData: Uint8ClampedArray,
    tileSize: number,
    tileOriginX: number,
    tileOriginY: number,
    left: number,
    top: number,
    subW: number,
    subH: number,
    bufPtr: number,
  ): void {
    const rowBytes = subW * 4
    if (subW === tileSize) {
      const startOff = (top - tileOriginY) * tileSize * 4
      memU8.set(tileData.subarray(startOff, startOff + subH * rowBytes), bufPtr)
      return
    }
    for (let row = 0; row < subH; row++) {
      const srcOff = ((top + row - tileOriginY) * tileSize + (left - tileOriginX)) * 4
      memU8.set(tileData.subarray(srcOff, srcOff + rowBytes), bufPtr + row * rowBytes)
    }
  }

  function copyWasmToTileSubRect(
    bufPtr: number,
    tileData: Uint8ClampedArray,
    tileSize: number,
    tileOriginX: number,
    tileOriginY: number,
    left: number,
    top: number,
    subW: number,
    subH: number,
  ): void {
    const rowBytes = subW * 4
    if (subW === tileSize) {
      const dstOff = (top - tileOriginY) * tileSize * 4
      tileData.set(memU8.subarray(bufPtr, bufPtr + subH * rowBytes), dstOff)
      return
    }
    for (let row = 0; row < subH; row++) {
      const dstOff = ((top + row - tileOriginY) * tileSize + (left - tileOriginX)) * 4
      const srcOff = bufPtr + row * rowBytes
      tileData.set(memU8.subarray(srcOff, srcOff + rowBytes), dstOff)
    }
  }

  function rasterizeSingleDab(
    surface: TiledSurface,
    dab: BrushDab,
    mode: CompositeMode,
    options: RasterizeDabOptions = {},
  ): DirtyRect {
    assertAlive()
    const binarySinglePixel = Boolean(dab.binaryMode) && dab.radius > 0 && dab.radius < 0.75
    const dirty = dabDirtyBounds(dab, surface.width, surface.height)
    if (isEmpty(dirty))
      return dirty

    const coverageAlpha = effectiveCoverageAlpha(dab)
    if (coverageAlpha <= 0)
      return { x: 0, y: 0, width: 0, height: 0 }

    const isErase = mode === 'erase'
    const lockAlpha = !isErase && (Boolean(options.lockAlpha) || (!options.ignoreDabKeepOpacity && Boolean(dab.keepOpacity)))
    const isMaxAlpha = !isErase && !lockAlpha && !options.ignoreDabBlendMode && dab.blendMode === 'max-alpha'
    const modeKind = isErase ? MODE_ERASE : lockAlpha ? MODE_LOCK_ALPHA : isMaxAlpha ? MODE_MAX_ALPHA : MODE_SOURCE_OVER
    let modeFlags = modeKind
    if (dab.binaryMode)
      modeFlags |= FLAG_BINARY_MODE
    if (binarySinglePixel)
      modeFlags |= FLAG_BINARY_SINGLE_PIXEL

    const res = resolveDabResources(dab, false, true)
    const tipBmpPtr = ensureTipUploaded(res.tipBmp)
    const paperBmpPtr = ensurePaperUploaded(res.paperBmp)
    const tileSize = surface.tileSize

    surface.forEachTileCoordInRect(dirty, (tileX, tileY) => {
      const tile = surface.ensureTile(tileX, tileY)
      const tileData = tile.ensureData()
      const tileOriginX = tileX * tileSize
      const tileOriginY = tileY * tileSize
      const left = Math.max(dirty.x, tileOriginX)
      const top = Math.max(dirty.y, tileOriginY)
      const right = Math.min(dirty.x + dirty.width, Math.min(tileOriginX + tileSize, surface.width))
      const bottom = Math.min(dirty.y + dirty.height, Math.min(tileOriginY + tileSize, surface.height))
      const subW = right - left
      const subH = bottom - top
      if (subW <= 0 || subH <= 0)
        return

      const byteLen = subW * subH * 4
      const bufPtr = ensureScratch(pixelScratch, byteLen)
      syncMemoryViews()
      writeDabParamsAt(paramsPtr, left, top, subW, subH, dab, res, coverageAlpha, modeFlags)
      copyTileSubRectToWasm(tileData, tileSize, tileOriginX, tileOriginY, left, top, subW, subH, bufPtr)

      exports.saier_wasm_rasterize_dab_rgba8(paramsPtr, bufPtr, tipBmpPtr, paperBmpPtr)
      copyWasmToTileSubRect(bufPtr, tileData, tileSize, tileOriginX, tileOriginY, left, top, subW, subH)

      if (modeKind === MODE_SOURCE_OVER || modeKind === MODE_MAX_ALPHA)
        tile.markNonEmpty()
      else
        tile.invalidateVisibility()
    })

    surface.markDirty(dirty)
    return dirty
  }

  function flushTileBatchChunk(
    surface: TiledSurface,
    chunk: PreparedBatchDab[],
  ): DirtyRect {
    const firstRes = chunk[0]!.res
    const tipBmpPtr = ensureTipUploaded(firstRes.tipBmp)
    const paperBmpPtr = ensurePaperUploaded(firstRes.paperBmp)
    const tileSize = surface.tileSize
    const buckets = new Map<number, TileBatchBucket>()
    let dirtyLeft = Infinity
    let dirtyTop = Infinity
    let dirtyRight = -Infinity
    let dirtyBottom = -Infinity

    for (let i = 0; i < chunk.length; i++) {
      const item = chunk[i]!
      const d = item.dirty
      if (d.x < dirtyLeft)
        dirtyLeft = d.x
      if (d.y < dirtyTop)
        dirtyTop = d.y
      if (d.x + d.width > dirtyRight)
        dirtyRight = d.x + d.width
      if (d.y + d.height > dirtyBottom)
        dirtyBottom = d.y + d.height

      surface.forEachTileCoordInRect(d, (tileX, tileY) => {
        const tileOriginX = tileX * tileSize
        const tileOriginY = tileY * tileSize
        const left = Math.max(d.x, tileOriginX)
        const top = Math.max(d.y, tileOriginY)
        const right = Math.min(d.x + d.width, Math.min(tileOriginX + tileSize, surface.width))
        const bottom = Math.min(d.y + d.height, Math.min(tileOriginY + tileSize, surface.height))
        if (right <= left || bottom <= top)
          return

        const key = packTileKey(tileX, tileY)
        let bucket = buckets.get(key)
        if (!bucket) {
          bucket = { tileX, tileY, left, top, right, bottom, dabs: [item] }
          buckets.set(key, bucket)
        }
        else {
          if (left < bucket.left)
            bucket.left = left
          if (top < bucket.top)
            bucket.top = top
          if (right > bucket.right)
            bucket.right = right
          if (bottom > bucket.bottom)
            bucket.bottom = bottom
          bucket.dabs.push(item)
        }
      })
    }

    if (buckets.size === 0)
      return { x: 0, y: 0, width: 0, height: 0 }

    const batchFn = exports.saier_wasm_rasterize_dab_batch_rgba8!
    for (const bucket of buckets.values()) {
      const subW = bucket.right - bucket.left
      const subH = bucket.bottom - bucket.top
      const byteLen = subW * subH * 4
      const bufPtr = ensureScratch(pixelScratch, byteLen)
      const dabsPtr = ensureScratch(batchParamsScratch, bucket.dabs.length * PARAMS_BYTE_LEN)
      syncMemoryViews()

      const tile = surface.ensureTile(bucket.tileX, bucket.tileY)
      const tileData = tile.ensureData()
      const tileOriginX = bucket.tileX * tileSize
      const tileOriginY = bucket.tileY * tileSize

      let wroteAdditive = false
      let wroteSub = false
      for (let i = 0; i < bucket.dabs.length; i++) {
        const item = bucket.dabs[i]!
        const modeKind = item.modeFlags & 0x3
        if (modeKind === MODE_SOURCE_OVER || modeKind === MODE_MAX_ALPHA)
          wroteAdditive = true
        else
          wroteSub = true
        writeDabParamsAt(
          dabsPtr + i * PARAMS_BYTE_LEN,
          item.dirty.x,
          item.dirty.y,
          item.dirty.width,
          item.dirty.height,
          item.dab,
          item.res,
          item.coverageAlpha,
          item.modeFlags,
        )
      }

      copyTileSubRectToWasm(tileData, tileSize, tileOriginX, tileOriginY, bucket.left, bucket.top, subW, subH, bufPtr)
      batchFn(dabsPtr, bucket.dabs.length, bufPtr, bucket.left, bucket.top, subW, subH, tipBmpPtr, paperBmpPtr)
      copyWasmToTileSubRect(bufPtr, tileData, tileSize, tileOriginX, tileOriginY, bucket.left, bucket.top, subW, subH)

      if (wroteSub)
        tile.invalidateVisibility()
      else if (wroteAdditive)
        tile.markNonEmpty()
    }

    const unionDirty: DirtyRect = {
      x: dirtyLeft,
      y: dirtyTop,
      width: dirtyRight - dirtyLeft,
      height: dirtyBottom - dirtyTop,
    }
    surface.markDirty(unionDirty)
    return unionDirty
  }

  function rasterizeDabBatch(
    surface: TiledSurface,
    dabs: readonly BrushDab[],
    mode: CompositeMode,
    options: RasterizeDabOptions = {},
  ): DirtyRect {
    assertAlive()
    if (dabs.length === 0)
      return { x: 0, y: 0, width: 0, height: 0 }
    if (dabs.length === 1 || !exports.saier_wasm_rasterize_dab_batch_rgba8) {
      let dirty: DirtyRect = { x: 0, y: 0, width: 0, height: 0 }
      for (const dab of dabs) {
        const next = rasterizeSingleDab(surface, dab, mode, options)
        if (isEmpty(dirty)) {
          dirty = next
        }
        else if (!isEmpty(next)) {
          const left = Math.min(dirty.x, next.x)
          const top = Math.min(dirty.y, next.y)
          const right = Math.max(dirty.x + dirty.width, next.x + next.width)
          const bottom = Math.max(dirty.y + dirty.height, next.y + next.height)
          dirty = { x: left, y: top, width: right - left, height: bottom - top }
        }
      }
      return dirty
    }

    const isErase = mode === 'erase'
    let chunk: PreparedBatchDab[] = []
    let chunkTipBmp: Uint8Array | undefined
    let chunkPaperBmp: Uint8Array | undefined
    let totalDirty: DirtyRect = { x: 0, y: 0, width: 0, height: 0 }

    const mergeDirty = (next: DirtyRect): void => {
      if (isEmpty(next))
        return
      if (isEmpty(totalDirty)) {
        totalDirty = next
        return
      }
      const left = Math.min(totalDirty.x, next.x)
      const top = Math.min(totalDirty.y, next.y)
      const right = Math.max(totalDirty.x + totalDirty.width, next.x + next.width)
      const bottom = Math.max(totalDirty.y + totalDirty.height, next.y + next.height)
      totalDirty = { x: left, y: top, width: right - left, height: bottom - top }
    }

    for (let i = 0; i < dabs.length; i++) {
      const dab = dabs[i]!
      const dirty = dabDirtyBounds(dab, surface.width, surface.height)
      if (isEmpty(dirty))
        continue
      const coverageAlpha = effectiveCoverageAlpha(dab)
      if (coverageAlpha <= 0)
        continue

      const binarySinglePixel = Boolean(dab.binaryMode) && dab.radius > 0 && dab.radius < 0.75
      const lockAlpha = !isErase && (Boolean(options.lockAlpha) || (!options.ignoreDabKeepOpacity && Boolean(dab.keepOpacity)))
      const isMaxAlpha = !isErase && !lockAlpha && !options.ignoreDabBlendMode && dab.blendMode === 'max-alpha'
      let modeFlags = isErase ? MODE_ERASE : lockAlpha ? MODE_LOCK_ALPHA : isMaxAlpha ? MODE_MAX_ALPHA : MODE_SOURCE_OVER
      if (dab.binaryMode)
        modeFlags |= FLAG_BINARY_MODE
      if (binarySinglePixel)
        modeFlags |= FLAG_BINARY_SINGLE_PIXEL

      const res = resolveDabResources(dab, false, true)
      if (chunk.length > 0 && (res.tipBmp !== chunkTipBmp || res.paperBmp !== chunkPaperBmp)) {
        mergeDirty(flushTileBatchChunk(surface, chunk))
        chunk = []
      }
      chunkTipBmp = res.tipBmp
      chunkPaperBmp = res.paperBmp
      chunk.push({ dab, dirty, coverageAlpha, modeFlags, res })
    }

    if (chunk.length > 0)
      mergeDirty(flushTileBatchChunk(surface, chunk))

    return totalDirty
  }

  function sampleRegion(
    surface: TiledSurface,
    rect: DirtyRect,
    options: SurfaceSampleRegionOptions = {},
  ): RGBA {
    assertAlive()
    const normalized = normalizeSampleRect(rect)
    if (isEmpty(normalized))
      return { r: 0, g: 0, b: 0, a: 0 }

    const clipped = clampToSize(normalized, surface.width, surface.height)
    if (isEmpty(clipped))
      return { r: 0, g: 0, b: 0, a: 0 }

    const tileSize = surface.tileSize
    const minTx = Math.floor(clipped.x / tileSize)
    const maxTx = Math.floor((clipped.x + clipped.width - 1) / tileSize)
    const minTy = Math.floor(clipped.y / tileSize)
    const maxTy = Math.floor((clipped.y + clipped.height - 1) / tileSize)
    let hasTile = false
    for (let ty = minTy; ty <= maxTy && !hasTile; ty++) {
      for (let tx = minTx; tx <= maxTx; tx++) {
        if (surface.getTile(tx, ty)?.data) {
          hasTile = true
          break
        }
      }
    }
    if (!hasTile)
      return { r: 0, g: 0, b: 0, a: 0 }

    const byteLen = normalized.width * normalized.height * 4
    const bufPtr = ensureScratch(pixelScratch, byteLen)
    const dab = options.dab
    const legacySampling = Boolean(options.legacySampling)
    let modeFlags = 0
    if (!dab)
      modeFlags |= FLAG_NO_DAB
    if (legacySampling)
      modeFlags |= FLAG_LEGACY_SAMPLING
    if (dab && !legacySampling && dab.binaryMode)
      modeFlags |= FLAG_BINARY_MODE

    let tipBmpPtr = 0
    let paperBmpPtr = 0
    if (!dab) {
      syncMemoryViews()
      writeNoDabParams(normalized.x, normalized.y, normalized.width, normalized.height, 1, modeFlags)
    }
    else {
      const res = resolveDabResources(dab, legacySampling, Boolean(!legacySampling && dab.binaryMode))
      tipBmpPtr = ensureTipUploaded(res.tipBmp)
      paperBmpPtr = ensurePaperUploaded(res.paperBmp)
      syncMemoryViews()
      writeDabParamsAt(paramsPtr, normalized.x, normalized.y, normalized.width, normalized.height, dab, res, 1, modeFlags)
    }

    memU8.fill(0, bufPtr, bufPtr + byteLen)
    const dstRowBytes = normalized.width * 4
    for (let ty = minTy; ty <= maxTy; ty++) {
      const originY = ty * tileSize
      for (let tx = minTx; tx <= maxTx; tx++) {
        const tileData = surface.getTile(tx, ty)?.data
        if (!tileData)
          continue
        const originX = tx * tileSize
        const left = Math.max(clipped.x, originX)
        const top = Math.max(clipped.y, originY)
        const right = Math.min(clipped.x + clipped.width, originX + tileSize)
        const bottom = Math.min(clipped.y + clipped.height, originY + tileSize)
        const copyBytes = (right - left) * 4
        if (copyBytes <= 0)
          continue
        for (let y = top; y < bottom; y++) {
          const srcOff = ((y - originY) * tileSize + (left - originX)) * 4
          const dstOff = bufPtr + (y - normalized.y) * dstRowBytes + (left - normalized.x) * 4
          memU8.set(tileData.subarray(srcOff, srcOff + copyBytes), dstOff)
        }
      }
    }

    exports.saier_wasm_sample_region_rgba8(paramsPtr, bufPtr, tipBmpPtr, paperBmpPtr, outRgbaPtr)
    syncMemoryViews()
    const avg = new Float64Array(exports.memory.buffer, outRgbaPtr, 4)
    return {
      r: avg[0] ?? 0,
      g: avg[1] ?? 0,
      b: avg[2] ?? 0,
      a: avg[3] ?? 0,
    }
  }

  return {
    id: 'saier-wasm-rasterizer-v1',
    kind: 'wasm',
    rasterizeDab: rasterizeSingleDab,
    rasterizeDabBatch,
    sampleRegion,
    dispose() {
      if (disposed)
        return
      disposed = true
      if (pixelScratch.ptr)
        exports.saier_wasm_dealloc(pixelScratch.ptr, pixelScratch.cap)
      if (batchParamsScratch.ptr)
        exports.saier_wasm_dealloc(batchParamsScratch.ptr, batchParamsScratch.cap)
      if (tipScratch.ptr)
        exports.saier_wasm_dealloc(tipScratch.ptr, tipScratch.cap)
      if (paperScratch.ptr)
        exports.saier_wasm_dealloc(paperScratch.ptr, paperScratch.cap)
      exports.saier_wasm_dealloc(paramsPtr, PARAMS_BYTE_LEN)
      exports.saier_wasm_dealloc(outRgbaPtr, OUT_RGBA_BYTE_LEN)
      cachedTipRef = undefined
      cachedPaperRef = undefined
    },
  }
}

export interface LoadWasmRasterizerKernelOptions {
  fallback?: RasterizerKernel
  onError?: (error: unknown) => void
}

/**
 * Fetch and instantiate `saier_wasm.wasm` asynchronously, falling back cleanly
 * to {@link JS_RASTERIZER_KERNEL} on fetch, CSP, or instantiation errors.
 */
export async function loadWasmRasterizerKernel(
  source: string | URL | (() => Promise<BufferSource>),
  options: LoadWasmRasterizerKernelOptions = {},
): Promise<RasterizerKernel> {
  return loadRasterizerKernel({
    fallback: options.fallback,
    onError: options.onError,
    load: async () => {
      if (typeof source === 'function')
        return createWasmRasterizerKernel(await source())
      const response = await fetch(source)
      if (!response.ok)
        throw new Error(`Failed to fetch saier-wasm (${response.status} ${response.statusText})`)
      return createWasmRasterizerKernel(await response.arrayBuffer())
    },
  })
}

function defaultTipSeed(shape: BrushTip['shape']): number {
  if (shape === 'flat-bristle')
    return 109
  if (shape === 'charcoal-rough')
    return 251
  if (shape === 'speckle')
    return 401
  return 0
}
