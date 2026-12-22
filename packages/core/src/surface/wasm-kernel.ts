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

interface SaierWasmExports extends WebAssembly.Exports {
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
 * Uses reusable linear-memory scratch buffers (zero per-dab alloc/dealloc) and
 * re-acquires typed-array views whenever WASM memory grows.
 */
export async function createWasmRasterizerKernel(
  source: BufferSource | WebAssembly.Module,
): Promise<RasterizerKernel> {
  const instantiated = source instanceof WebAssembly.Module
    ? await WebAssembly.instantiate(source, {})
    : (await WebAssembly.instantiate(source, {})).instance

  const exports = instantiated.exports as SaierWasmExports
  const abi = exports.saier_wasm_abi_version()
  if (abi !== EXPECTED_ABI_VERSION)
    throw new Error(`Unsupported saier-wasm ABI version: expected ${EXPECTED_ABI_VERSION}, got ${abi}`)

  const paramsPtr = exports.saier_wasm_alloc(PARAMS_BYTE_LEN)
  const outRgbaPtr = exports.saier_wasm_alloc(OUT_RGBA_BYTE_LEN)
  if (!paramsPtr || !outRgbaPtr)
    throw new Error('Failed to allocate saier-wasm control buffers')

  const pixelScratch: ScratchSlot = { ptr: 0, cap: 0 }
  const tipScratch: ScratchSlot = { ptr: 0, cap: 0 }
  const paperScratch: ScratchSlot = { ptr: 0, cap: 0 }
  let disposed = false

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
    return nextPtr
  }

  function uploadBytes(slot: ScratchSlot, bytes: Uint8Array | undefined): number {
    if (!bytes || bytes.length === 0)
      return 0
    const ptr = ensureScratch(slot, bytes.length)
    new Uint8Array(exports.memory.buffer, ptr, bytes.length).set(bytes)
    return ptr
  }

  function writeParams(
    originX: number,
    originY: number,
    width: number,
    height: number,
    dab: NonNullable<SurfaceSampleRegionOptions['dab']> | undefined,
    coverageAlpha: number,
    modeFlags: number,
    usePaper: boolean,
  ): { tipBmpPtr: number, paperBmpPtr: number } {
    const view = new DataView(exports.memory.buffer, paramsPtr, PARAMS_BYTE_LEN)
    if (!dab) {
      view.setFloat64(0, 0, true)
      view.setFloat64(8, 0, true)
      view.setFloat64(16, 0, true)
      view.setFloat64(24, 1, true)
      view.setFloat64(32, 0, true)
      view.setFloat64(40, 1, true)
      view.setFloat64(48, 0, true)
      view.setFloat64(56, coverageAlpha, true)
      view.setFloat64(64, 0, true)
      view.setFloat64(72, 0, true)
      view.setFloat64(80, 0, true)
      view.setFloat64(88, 0, true)
      view.setFloat64(96, 0, true)
      view.setFloat64(104, 0, true)
      view.setFloat64(112, 1, true)
      view.setFloat64(120, 1, true)
      view.setFloat64(128, 0, true)
      view.setFloat64(136, 0, true)
      view.setInt32(144, originX, true)
      view.setInt32(148, originY, true)
      view.setUint32(152, width, true)
      view.setUint32(156, height, true)
      view.setUint32(160, modeFlags | FLAG_NO_DAB, true)
      view.setUint32(164, 0, true)
      view.setInt32(168, 0, true)
      view.setUint32(172, 0, true)
      view.setUint32(176, 0, true)
      view.setUint32(180, 0, true)
      view.setInt32(184, 0, true)
      view.setUint32(188, 0, true)
      view.setUint32(192, 0, true)
      view.setUint32(196, 0, true)
      return { tipBmpPtr: 0, paperBmpPtr: 0 }
    }

    const legacySampling = (modeFlags & FLAG_LEGACY_SAMPLING) !== 0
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

    const tipBmpPtr = uploadBytes(tipScratch, tipBmp)
    const paperBmpPtr = uploadBytes(paperScratch, paperBmp)

    // Re-acquire DataView after uploadBytes in case WASM linear memory grew.
    const dv = new DataView(exports.memory.buffer, paramsPtr, PARAMS_BYTE_LEN)
    const color = 'color' in dab ? (dab as BrushDab).color : { r: 0, g: 0, b: 0 }
    dv.setFloat64(0, dab.x, true)
    dv.setFloat64(8, dab.y, true)
    dv.setFloat64(16, dab.radius, true)
    dv.setFloat64(24, cos, true)
    dv.setFloat64(32, sin, true)
    dv.setFloat64(40, roundness, true)
    dv.setFloat64(48, hardness, true)
    dv.setFloat64(56, coverageAlpha, true)
    dv.setFloat64(64, clamp01(color.r), true)
    dv.setFloat64(72, clamp01(color.g), true)
    dv.setFloat64(80, clamp01(color.b), true)
    dv.setFloat64(88, clamp01(tip.textureStrength ?? 0), true)
    dv.setFloat64(96, wetEdge, true)
    dv.setFloat64(104, paperStrength, true)
    dv.setFloat64(112, dab.paperTextureScale ?? 1, true)
    dv.setFloat64(120, paper?.scale ?? 1, true)
    dv.setFloat64(128, paper?.contrast ?? 0, true)
    dv.setFloat64(136, paper?.min ?? 1, true)
    dv.setInt32(144, originX, true)
    dv.setInt32(148, originY, true)
    dv.setUint32(152, width, true)
    dv.setUint32(156, height, true)
    dv.setUint32(160, modeFlags, true)
    dv.setUint32(164, tipShape, true)
    dv.setInt32(168, tip.seed ?? defaultTipSeed(tip.shape), true)
    dv.setUint32(172, tipBmpW, true)
    dv.setUint32(176, tipBmpH, true)
    dv.setUint32(180, paperKind, true)
    dv.setInt32(184, paper?.seed ?? 0, true)
    dv.setUint32(188, paperBmpW, true)
    dv.setUint32(192, paperBmpH, true)
    dv.setUint32(196, 0, true)
    return { tipBmpPtr, paperBmpPtr }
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
    let modeFlags = isErase
      ? MODE_ERASE
      : lockAlpha
        ? MODE_LOCK_ALPHA
        : isMaxAlpha
          ? MODE_MAX_ALPHA
          : MODE_SOURCE_OVER
    if (dab.binaryMode)
      modeFlags |= FLAG_BINARY_MODE
    if (binarySinglePixel)
      modeFlags |= FLAG_BINARY_SINGLE_PIXEL

    const tileSize = surface.tileSize
    for (const coord of surface.tilesForRect(dirty)) {
      const tile = surface.ensureTile(coord.tileX, coord.tileY)
      const tileData = tile.ensureData()
      const tileRect = surface.tileRect(coord.tileX, coord.tileY)
      const left = Math.max(dirty.x, tileRect.x)
      const top = Math.max(dirty.y, tileRect.y)
      const right = Math.min(dirty.x + dirty.width, tileRect.x + tileRect.width)
      const bottom = Math.min(dirty.y + dirty.height, tileRect.y + tileRect.height)
      const subW = right - left
      const subH = bottom - top
      if (subW <= 0 || subH <= 0)
        continue

      const byteLen = subW * subH * 4
      const bufPtr = ensureScratch(pixelScratch, byteLen)
      const { tipBmpPtr, paperBmpPtr } = writeParams(
        left,
        top,
        subW,
        subH,
        dab,
        coverageAlpha,
        modeFlags,
        true,
      )

      const wasmBuf = new Uint8Array(exports.memory.buffer, bufPtr, byteLen)
      const tileOriginX = coord.tileX * tileSize
      const tileOriginY = coord.tileY * tileSize
      const rowBytes = subW * 4
      for (let row = 0; row < subH; row++) {
        const srcOff = ((top + row - tileOriginY) * tileSize + (left - tileOriginX)) * 4
        wasmBuf.set(tileData.subarray(srcOff, srcOff + rowBytes), row * rowBytes)
      }

      exports.saier_wasm_rasterize_dab_rgba8(paramsPtr, bufPtr, tipBmpPtr, paperBmpPtr)

      const outBuf = new Uint8Array(exports.memory.buffer, bufPtr, byteLen)
      for (let row = 0; row < subH; row++) {
        const dstOff = ((top + row - tileOriginY) * tileSize + (left - tileOriginX)) * 4
        const srcOff = row * rowBytes
        tileData.set(outBuf.subarray(srcOff, srcOff + rowBytes), dstOff)
      }
    }

    surface.markDirty(dirty)
    return dirty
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

    const { tipBmpPtr, paperBmpPtr } = writeParams(
      normalized.x,
      normalized.y,
      normalized.width,
      normalized.height,
      dab,
      1,
      modeFlags,
      Boolean(dab && !legacySampling && dab.binaryMode),
    )

    const wasmBuf = new Uint8Array(exports.memory.buffer, bufPtr, byteLen)
    wasmBuf.fill(0)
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
          const dstOff = (y - normalized.y) * dstRowBytes + (left - normalized.x) * 4
          wasmBuf.set(tileData.subarray(srcOff, srcOff + copyBytes), dstOff)
        }
      }
    }

    exports.saier_wasm_sample_region_rgba8(paramsPtr, bufPtr, tipBmpPtr, paperBmpPtr, outRgbaPtr)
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
    rasterizeDabBatch(surface, dabs, mode, options) {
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
    },
    sampleRegion,
    dispose() {
      if (disposed)
        return
      disposed = true
      if (pixelScratch.ptr)
        exports.saier_wasm_dealloc(pixelScratch.ptr, pixelScratch.cap)
      if (tipScratch.ptr)
        exports.saier_wasm_dealloc(tipScratch.ptr, tipScratch.cap)
      if (paperScratch.ptr)
        exports.saier_wasm_dealloc(paperScratch.ptr, paperScratch.cap)
      exports.saier_wasm_dealloc(paramsPtr, PARAMS_BYTE_LEN)
      exports.saier_wasm_dealloc(outRgbaPtr, OUT_RGBA_BYTE_LEN)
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
