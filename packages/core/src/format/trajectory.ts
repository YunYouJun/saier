import type { BrushPreset } from '../brush'
import type { CompositeMode, DirtyRect } from '../types'
import type {
  SaierBrushEngineSnapshot,
  SaierPaintTarget,
  SaierStrokeCommit,
  SaierStrokeReplayEvent,
  SaierStrokeTool,
} from './stroke'
import { BUILTIN_BRUSH_ENGINE_VERSION } from '../brush'
import { assertSaierStrokeCommit, SAIER_STROKE_SCHEMA } from './stroke'

/** Canonical schema identifier for unified Saier trajectory JSON files. */
export const SAIER_TRAJECTORY_SCHEMA = 'saier.trajectory.v1'

/** Recommended standalone file extension for unified trajectory JSON files. */
export const SAIER_TRAJECTORY_FILE_EXT = '.saier.trajectory.json'

/** Hard upper bound on operations loaded from a single trajectory JSON file. */
export const MAX_TRAJECTORY_OPERATIONS = 200_000

export interface SaierTrajectoryCanvas {
  width: number
  height: number
  /** Straight sRGB RGBA8 paper/background color. */
  background?: [number, number, number, number]
}

export interface SaierTrajectorySource {
  app?: string
  engine?: string
  engineVersion?: string
  createdAt?: string
}

export interface SaierTrajectorySummary {
  operationCount: number
  strokeCount: number
  hoverCount: number
  fillCount: number
  totalPoints: number
}

export interface SaierTrajectoryColor {
  r: number
  g: number
  b: number
  a: number
}

export interface SaierTrajectoryLayerDesc {
  id: string
  name?: string
  z?: number
  blendMode?: string
  opacity?: number
  visible?: boolean
  clippingMask?: boolean
  lockAlpha?: boolean
  clipBase?: unknown
  ancestorClipGroups?: unknown[]
}

export interface SaierTrajectoryBitmapAsset {
  id: string
  width: number
  height: number
  encoding: 'rle-u8-base64'
  data: string
}

export interface SaierTrajectoryBrushAsset {
  id?: string
  engine?: string
  engineVersion?: string
  capabilities?: string[]
  preset?: unknown
  extensions?: {
    web?: unknown
    native?: unknown
  }
}

export interface SaierTrajectoryAssets {
  brushes?: Record<string, SaierTrajectoryBrushAsset>
  bitmaps?: Record<string, SaierTrajectoryBitmapAsset>
}

export interface SaierTrajectoryHoverPoint {
  t: number
  x: number
  y: number
}

export interface SaierTrajectoryOperationResult {
  dirtyRect: DirtyRect
  patchHash?: string
}

export interface SaierTrajectoryStrokeOperation {
  id: string
  type: 'stroke'
  seq?: number
  layerId: string
  paintTarget?: SaierPaintTarget
  tool: SaierStrokeTool
  compositeMode?: CompositeMode
  presetId: string
  brushRef?: string
  color: SaierTrajectoryColor
  /** Brush diameter in document pixels (`2 * radius`). */
  size: number
  opacity: number
  hardness: number
  seed?: string
  inputPipeline?: 'resolved-v1'
  events: SaierStrokeReplayEvent[]
  layerMeta?: Record<string, unknown>
  result?: SaierTrajectoryOperationResult
  extensions?: {
    native?: Record<string, unknown>
    web?: {
      brushEngine?: SaierBrushEngineSnapshot
      brushPresetSnapshot?: unknown
      brushContextSnapshot?: SaierStrokeCommit['brushContextSnapshot']
      metadata?: SaierStrokeCommit['metadata']
    }
  }
}

export interface SaierTrajectoryHoverOperation {
  id: string
  type: 'hover'
  seq?: number
  layerId?: string
  points: SaierTrajectoryHoverPoint[]
}

export interface SaierTrajectoryFillOperation {
  id: string
  type: 'fill'
  seq?: number
  layerId: string
  color: SaierTrajectoryColor
  opacity: number
  erase?: boolean
  seeds: [number, number][]
  referenceLayers?: string[]
  tolerance: number
  closeGapPx?: number
  expandPx?: number
  clipRoi?: [number, number, number, number]
  instant?: boolean
  layerMeta?: Record<string, unknown>
  extensions?: {
    native?: Record<string, unknown>
  }
}

export interface SaierTrajectoryLayerClearOperation {
  id: string
  type: 'layer:clear'
  seq?: number
  layerId: string
  layerMeta?: Record<string, unknown>
  extensions?: Record<string, unknown>
}

export interface SaierTrajectoryLayerDeleteOperation {
  id: string
  type: 'layer:delete'
  seq?: number
  layerId: string
  extensions?: Record<string, unknown>
}

export interface SaierTrajectoryLayerDryOperation {
  id: string
  type: 'layer:dry'
  seq?: number
  layerId: string
  extensions?: Record<string, unknown>
}

export interface SaierTrajectoryImpastoLightingOperation {
  id: string
  type: 'impasto:lighting'
  seq?: number
  lighting: Record<string, unknown>
  extensions?: Record<string, unknown>
}

export type SaierTrajectoryOperation
  = | SaierTrajectoryStrokeOperation
    | SaierTrajectoryHoverOperation
    | SaierTrajectoryFillOperation
    | SaierTrajectoryLayerClearOperation
    | SaierTrajectoryLayerDeleteOperation
    | SaierTrajectoryLayerDryOperation
    | SaierTrajectoryImpastoLightingOperation

export interface SaierTrajectoryDocument {
  schema: typeof SAIER_TRAJECTORY_SCHEMA
  documentId?: string
  canvas: SaierTrajectoryCanvas
  source?: SaierTrajectorySource
  summary?: SaierTrajectorySummary
  layers?: SaierTrajectoryLayerDesc[]
  assets?: SaierTrajectoryAssets
  operations: SaierTrajectoryOperation[]
}

export interface StrokeCommitsToTrajectoryOptions {
  documentId?: string
  canvas: SaierTrajectoryCanvas
  layers?: SaierTrajectoryLayerDesc[]
  source?: SaierTrajectorySource
}

export interface TrajectoryToStrokeCommitsOptions {
  documentId?: string
  layerIdFallback?: string
  resolveLayerExists?: (layerId: string) => boolean
}

export interface TrajectoryToStrokeCommitsResult {
  commits: SaierStrokeCommit[]
  skippedOperations: number
}

export function isSaierTrajectoryDocument(value: unknown): value is SaierTrajectoryDocument {
  const record = asRecord(value)
  if (!record || record.schema !== SAIER_TRAJECTORY_SCHEMA)
    return false
  const canvas = asRecord(record.canvas)
  if (!canvas || !isPositiveInt(canvas.width) || !isPositiveInt(canvas.height))
    return false
  if (!Array.isArray(record.operations) || record.operations.length > MAX_TRAJECTORY_OPERATIONS)
    return false
  return true
}

export function assertSaierTrajectoryDocument(value: unknown): asserts value is SaierTrajectoryDocument {
  if (!isSaierTrajectoryDocument(value))
    throw new Error(`Invalid Saier trajectory document (expected schema "${SAIER_TRAJECTORY_SCHEMA}")`)

  for (const op of value.operations) {
    const rec = asRecord(op)
    if (!rec || typeof rec.id !== 'string' || typeof rec.type !== 'string')
      throw new Error('Trajectory operation must include string id and type')

    if (rec.type === 'stroke') {
      if (typeof rec.layerId !== 'string' || !rec.layerId)
        throw new Error(`Trajectory stroke "${rec.id}" has empty layerId`)
      if (rec.tool !== 'brush' && rec.tool !== 'eraser')
        throw new Error(`Trajectory stroke "${rec.id}" has invalid tool: ${String(rec.tool)}`)
      if (typeof rec.size !== 'number' || !Number.isFinite(rec.size) || rec.size <= 0)
        throw new Error(`Trajectory stroke "${rec.id}" size must be finite and > 0`)
      if (typeof rec.opacity !== 'number' || !Number.isFinite(rec.opacity) || rec.opacity < 0 || rec.opacity > 1)
        throw new Error(`Trajectory stroke "${rec.id}" opacity must be in 0..=1`)
      if (typeof rec.hardness !== 'number' || !Number.isFinite(rec.hardness) || rec.hardness < 0 || rec.hardness > 1)
        throw new Error(`Trajectory stroke "${rec.id}" hardness must be in 0..=1`)
      if (!isValidColor(rec.color))
        throw new Error(`Trajectory stroke "${rec.id}" has invalid color`)
      if (!Array.isArray(rec.events) || rec.events.length === 0)
        throw new Error(`Trajectory stroke "${rec.id}" must contain at least one event`)
      for (const ev of rec.events) {
        const event = asRecord(ev)
        if (!event || (event.kind !== 'point' && event.kind !== 'tick') || !isFiniteNumber(event.t))
          throw new Error(`Trajectory stroke "${rec.id}" contains an invalid event`)
        if (event.kind === 'point') {
          if (!isFiniteNumber(event.x) || !isFiniteNumber(event.y) || !isFiniteNumber(event.pressure))
            throw new Error(`Trajectory stroke "${rec.id}" contains non-finite point coordinates`)
          if (event.tiltX !== undefined && !isFiniteNumber(event.tiltX))
            throw new Error(`Trajectory stroke "${rec.id}" contains non-finite tiltX`)
          if (event.tiltY !== undefined && !isFiniteNumber(event.tiltY))
            throw new Error(`Trajectory stroke "${rec.id}" contains non-finite tiltY`)
        }
      }
    }
    else if (rec.type === 'hover') {
      if (!Array.isArray(rec.points))
        throw new TypeError(`Trajectory hover "${rec.id}" points must be an array`)
      for (const pt of rec.points) {
        const point = asRecord(pt)
        if (!point || !isFiniteNumber(point.t) || !isFiniteNumber(point.x) || !isFiniteNumber(point.y))
          throw new Error(`Trajectory hover "${rec.id}" contains non-finite point coordinates`)
      }
    }
    else if (rec.type === 'fill') {
      if (typeof rec.layerId !== 'string' || !rec.layerId)
        throw new Error(`Trajectory fill "${rec.id}" has empty layerId`)
      if (!isValidColor(rec.color))
        throw new Error(`Trajectory fill "${rec.id}" has invalid color`)
      if (!Array.isArray(rec.seeds))
        throw new TypeError(`Trajectory fill "${rec.id}" seeds must be an array`)
    }
  }
}

export function parseSaierTrajectoryJson(text: string): SaierTrajectoryDocument {
  const parsed = JSON.parse(text) as unknown
  assertSaierTrajectoryDocument(parsed)
  return parsed
}

export function strokeCommitsToTrajectoryDocument(
  commits: SaierStrokeCommit[],
  options: StrokeCommitsToTrajectoryOptions,
): SaierTrajectoryDocument {
  const brushes: Record<string, SaierTrajectoryBrushAsset> = {}
  const brushKeyBySignature = new Map<string, string>()
  let brushSeq = 0
  let totalPoints = 0

  const operations: SaierTrajectoryStrokeOperation[] = commits.map((commit, index) => {
    assertSaierStrokeCommit(commit)
    const presetMeta = extractPresetSummary(commit)
    const brushSig = JSON.stringify({
      engine: commit.brushEngine,
      presetId: commit.brushPresetId,
      presetSnapshot: commit.brushPresetSnapshot,
    })
    let brushRef = brushKeyBySignature.get(brushSig)
    if (!brushRef) {
      brushRef = `brush-${++brushSeq}`
      brushKeyBySignature.set(brushSig, brushRef)
      brushes[brushRef] = {
        id: commit.brushPresetId,
        engine: commit.brushEngine.id,
        engineVersion: commit.brushEngine.version,
        ...(commit.brushEngine.capabilities ? { capabilities: [...commit.brushEngine.capabilities] } : {}),
        ...(presetMeta.rawPreset ? { preset: cloneJson(presetMeta.rawPreset) } : {}),
        extensions: {
          web: cloneJson(commit.brushPresetSnapshot),
        },
      }
    }

    for (const ev of commit.events) {
      if (ev.kind === 'point')
        totalPoints += 1
    }

    const color = commit.brushContextSnapshot.color
    return {
      id: commit.id,
      type: 'stroke',
      seq: index + 1,
      layerId: commit.layerId,
      paintTarget: commit.paintTarget,
      tool: commit.tool,
      compositeMode: commit.compositeMode,
      presetId: commit.brushPresetId,
      brushRef,
      color: {
        r: clamp(color.r * 255, 0, 255),
        g: clamp(color.g * 255, 0, 255),
        b: clamp(color.b * 255, 0, 255),
        a: clamp(color.a, 0, 1),
      },
      size: Math.max(0.5, commit.brushContextSnapshot.baseSize),
      opacity: clamp(presetMeta.opacity, 0, 1),
      hardness: clamp(presetMeta.hardness, 0, 1),
      ...(commit.seed ? { seed: commit.seed } : {}),
      inputPipeline: commit.inputPipeline,
      events: commit.events.map(toTrajectoryReplayEvent),
      ...(commit.result
        ? {
            result: {
              dirtyRect: { ...commit.result.dirtyRect },
              ...(commit.result.patchHash ? { patchHash: commit.result.patchHash } : {}),
            },
          }
        : {}),
      extensions: {
        web: {
          brushEngine: {
            ...commit.brushEngine,
            ...(commit.brushEngine.capabilities ? { capabilities: [...commit.brushEngine.capabilities] } : {}),
          },
          brushContextSnapshot: {
            ...commit.brushContextSnapshot,
            color: { ...commit.brushContextSnapshot.color },
          },
          ...(commit.metadata ? { metadata: { ...commit.metadata } } : {}),
        },
      },
    }
  })

  const hasBrushes = Object.keys(brushes).length > 0
  return {
    schema: SAIER_TRAJECTORY_SCHEMA,
    ...(options.documentId ? { documentId: options.documentId } : {}),
    canvas: {
      width: Math.max(1, Math.round(options.canvas.width)),
      height: Math.max(1, Math.round(options.canvas.height)),
      ...(options.canvas.background ? { background: [...options.canvas.background] as [number, number, number, number] } : {}),
    },
    source: {
      app: options.source?.app ?? 'saier-web',
      engine: options.source?.engine ?? 'saier-ts',
      ...(options.source?.engineVersion ? { engineVersion: options.source.engineVersion } : {}),
      ...(options.source?.createdAt ? { createdAt: options.source.createdAt } : {}),
    },
    summary: {
      operationCount: operations.length,
      strokeCount: operations.length,
      hoverCount: 0,
      fillCount: 0,
      totalPoints,
    },
    ...(options.layers && options.layers.length > 0 ? { layers: options.layers.map(l => ({ ...l })) } : {}),
    ...(hasBrushes ? { assets: { brushes } } : {}),
    operations,
  }
}

export function trajectoryDocumentToStrokeCommits(
  doc: SaierTrajectoryDocument,
  options: TrajectoryToStrokeCommitsOptions = {},
): TrajectoryToStrokeCommitsResult {
  assertSaierTrajectoryDocument(doc)
  const commits: SaierStrokeCommit[] = []
  let skippedOperations = 0
  const brushes = doc.assets?.brushes ?? {}

  for (const op of doc.operations) {
    if (op.type !== 'stroke') {
      skippedOperations += 1
      continue
    }

    const webExt = op.extensions?.web
    const brushAsset = op.brushRef ? brushes[op.brushRef] : undefined
    const targetLayerId = resolveTargetLayerId(op.layerId, options)
    const documentId = options.documentId ?? doc.documentId
    const tool: SaierStrokeTool = op.tool === 'eraser' ? 'eraser' : 'brush'
    const compositeMode: CompositeMode = op.compositeMode ?? (tool === 'eraser' ? 'erase' : 'normal')

    if (webExt?.brushEngine && brushAsset?.extensions?.web !== undefined) {
      commits.push({
        schema: SAIER_STROKE_SCHEMA,
        id: op.id,
        ...(documentId ? { documentId } : {}),
        layerId: targetLayerId,
        paintTarget: op.paintTarget ?? 'layer',
        tool,
        compositeMode,
        brushEngine: {
          ...webExt.brushEngine,
          ...(webExt.brushEngine.capabilities ? { capabilities: [...webExt.brushEngine.capabilities] } : {}),
        },
        brushPresetId: op.presetId,
        brushPresetSnapshot: cloneJson(brushAsset.extensions.web),
        brushContextSnapshot: webExt.brushContextSnapshot
          ? {
              ...webExt.brushContextSnapshot,
              color: { ...webExt.brushContextSnapshot.color },
            }
          : {
              color: {
                r: clamp(op.color.r / 255, 0, 1),
                g: clamp(op.color.g / 255, 0, 1),
                b: clamp(op.color.b / 255, 0, 1),
                a: clamp(op.color.a, 0, 1),
              },
              baseSize: op.size,
            },
        ...(op.seed ? { seed: op.seed } : {}),
        inputPipeline: op.inputPipeline ?? 'resolved-v1',
        events: op.events.map(fromTrajectoryReplayEvent),
        ...(op.result
          ? {
              result: {
                dirtyRect: { ...op.result.dirtyRect },
                ...(op.result.patchHash ? { patchHash: op.result.patchHash } : {}),
              },
            }
          : {}),
        ...(webExt.metadata ? { metadata: { ...webExt.metadata } } : {}),
      })
      continue
    }

    // Cross-platform fallback for Rust-authored or external saier.trajectory.v1 files.
    const synthesizedPreset: BrushPreset = {
      id: op.presetId || 'pen',
      name: op.presetId || 'Pen',
      engine: 'simple',
      tipId: 'round',
      size: Math.max(0.5, op.size),
      opacity: clamp(op.opacity, 0, 1),
      spacing: 0.25,
      hardness: clamp(op.hardness, 0, 1),
    }
    const presetSnapshot = tool === 'eraser'
      ? { kind: 'eraser', options: { pressureFallback: 'none' } }
      : { kind: 'brush', preset: synthesizedPreset, options: {} }

    commits.push({
      schema: SAIER_STROKE_SCHEMA,
      id: op.id,
      ...(documentId ? { documentId } : {}),
      layerId: targetLayerId,
      paintTarget: op.paintTarget ?? 'layer',
      tool,
      compositeMode,
      brushEngine: {
        id: 'simple',
        version: BUILTIN_BRUSH_ENGINE_VERSION,
      },
      brushPresetId: op.presetId || (tool === 'eraser' ? 'eraser' : 'pen'),
      brushPresetSnapshot: presetSnapshot,
      brushContextSnapshot: {
        color: {
          r: clamp(op.color.r / 255, 0, 1),
          g: clamp(op.color.g / 255, 0, 1),
          b: clamp(op.color.b / 255, 0, 1),
          a: clamp(op.color.a, 0, 1),
        },
        baseSize: Math.max(0.5, op.size),
      },
      ...(op.seed ? { seed: op.seed } : {}),
      inputPipeline: op.inputPipeline ?? 'resolved-v1',
      events: op.events.map(fromTrajectoryReplayEvent),
    })
  }

  return { commits, skippedOperations }
}

function resolveTargetLayerId(
  layerId: string,
  options: TrajectoryToStrokeCommitsOptions,
): string {
  if (options.layerIdFallback && options.resolveLayerExists && !options.resolveLayerExists(layerId))
    return options.layerIdFallback
  return layerId
}

function extractPresetSummary(commit: SaierStrokeCommit): {
  opacity: number
  hardness: number
  rawPreset?: unknown
} {
  const snap = asRecord(commit.brushPresetSnapshot)
  if (snap?.kind === 'brush') {
    const preset = asRecord(snap.preset)
    return {
      opacity: typeof preset?.opacity === 'number' ? preset.opacity : 1,
      hardness: typeof preset?.hardness === 'number' ? preset.hardness : 1,
      rawPreset: snap.preset,
    }
  }
  return {
    opacity: 1,
    hardness: 1,
  }
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null
    ? value as Record<string, unknown>
    : undefined
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value)
}

function isPositiveInt(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 1
}

function isValidColor(value: unknown): value is SaierTrajectoryColor {
  const c = asRecord(value)
  return Boolean(
    c
    && isFiniteNumber(c.r)
    && c.r >= 0
    && c.r <= 255
    && isFiniteNumber(c.g)
    && c.g >= 0
    && c.g <= 255
    && isFiniteNumber(c.b)
    && c.b >= 0
    && c.b <= 255
    && isFiniteNumber(c.a)
    && c.a >= 0
    && c.a <= 1,
  )
}

function degreesToNormalizedTilt(value: number): number {
  return clamp(value / 90, -1, 1)
}

/**
 * Convert trajectory tilt back to Web PointerEvent degrees.
 * Values outside `[-1, 1]` are treated as legacy Web-exported degrees for
 * backward compatibility with older `.saier.trajectory.json` files.
 */
function trajectoryTiltToDegrees(value: number): number {
  if (Math.abs(value) > 1)
    return clamp(value, -90, 90)
  return clamp(value, -1, 1) * 90
}

function toTrajectoryReplayEvent(ev: SaierStrokeReplayEvent): SaierStrokeReplayEvent {
  if (ev.kind !== 'point')
    return { ...ev }
  return {
    ...ev,
    ...(typeof ev.tiltX === 'number' && Number.isFinite(ev.tiltX)
      ? { tiltX: degreesToNormalizedTilt(ev.tiltX) }
      : {}),
    ...(typeof ev.tiltY === 'number' && Number.isFinite(ev.tiltY)
      ? { tiltY: degreesToNormalizedTilt(ev.tiltY) }
      : {}),
  }
}

function fromTrajectoryReplayEvent(ev: SaierStrokeReplayEvent): SaierStrokeReplayEvent {
  if (ev.kind !== 'point')
    return { ...ev }
  return {
    ...ev,
    ...(typeof ev.tiltX === 'number' && Number.isFinite(ev.tiltX)
      ? { tiltX: trajectoryTiltToDegrees(ev.tiltX) }
      : {}),
    ...(typeof ev.tiltY === 'number' && Number.isFinite(ev.tiltY)
      ? { tiltY: trajectoryTiltToDegrees(ev.tiltY) }
      : {}),
  }
}

function clamp(value: number, min: number, max: number): number {
  return Math.max(min, Math.min(max, value))
}

function cloneJson<T>(value: T): T {
  return JSON.parse(JSON.stringify(value)) as T
}
