export {
  JS_RASTERIZER_KERNEL,
  loadRasterizerKernel,
  type LoadRasterizerKernelOptions,
  type RasterizerKernel,
  type RasterizerKernelKind,
} from './kernel'

export {
  compositeLockAlphaRegion,
  compositeSourceOverRegion,
  compositeTileData,
  compositeTiledSurfaceInPlace,
  dabDirtyBounds,
  dabSampleRect,
  effectiveCoverageAlpha,
  rasterizeDab,
  type RasterizeDabOptions,
} from './rasterizer'

export {
  averagePremultiplied,
  type AveragePremultipliedOptions,
  sampleTiledSurfaceRegion,
} from './sampler'

export {
  Tile,
  type TileOptions,
} from './Tile'

export { TiledStrokeAccumulator } from './TiledStrokeAccumulator'

export {
  packTileKey,
  type TileCoord,
  type TileDocOrigin,
  TiledSurface,
  type TiledSurfaceDirtySnapshot,
  type TiledSurfaceOptions,
  tileKey,
  type TileVisitor,
  unpackTileKey,
} from './TiledSurface'

export {
  assertTilePatches,
  TilePatchRecorder,
  type TilePatchRecorderOptions,
} from './TilePatchRecorder'

export {
  createWasmRasterizerKernel,
  loadWasmRasterizerKernel,
  type LoadWasmRasterizerKernelOptions,
} from './wasm-kernel'
