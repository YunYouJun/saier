import type { BrushEngineFromPresetOptions, BrushPreset } from '../brush'
import type { BrushDab, BrushEngine, CompositeMode } from '../types'
import type {
  SaierTrajectoryColor,
  SaierTrajectoryDocument,
  SaierTrajectoryFillOperation,
  SaierTrajectoryHoverOperation,
  SaierTrajectoryLayerDesc,
  SaierTrajectoryOperation,
  SaierTrajectoryStrokeOperation,
} from './trajectory'
import { createBrushEngineFromPreset, isSmudgeBrushEngine, isTickableBrushEngine, SimpleBrushEngine } from '../brush'
import { fromCircle } from '../math'
import { dabSampleRect, TiledStrokeAccumulator, TiledSurface } from '../surface'
import { assertSaierTrajectoryDocument, SAIER_TRAJECTORY_SCHEMA } from './trajectory'

export interface TrajectoryReplayOptions {
  /** Background paper color as straight sRGB RGBA8. Defaults to `doc.canvas.background` or `[251, 250, 247, 255]`. */
  paperRgba?: [number, number, number, number]
  /** Whether pen-up `hover` travel operations participate in playback and cursor trail. Defaults to `true`. */
  includeHover?: boolean
}

export interface TrajectoryCursorState {
  x: number
  y: number
  penDown: boolean
  radius: number
  color: SaierTrajectoryColor
  erase: boolean
}

export interface TrajectoryCursorTrailPoint {
  x: number
  y: number
  penDown: boolean
}

export interface TrajectoryReplayFrame {
  width: number
  height: number
  /** Straight sRGB RGBA8 pixels ready for HTML5 Canvas `ImageData`. */
  rgba: Uint8ClampedArray
  currentUnit: number
  totalUnits: number
  currentOpIndex: number
  totalOperations: number
  progress: number
  cursor: TrajectoryCursorState | null
  trail: TrajectoryCursorTrailPoint[]
}

interface ReplayLayerState {
  id: string
  name?: string
  z: number
  order: number
  blendMode: string
  opacity: number
  visible: boolean
  clippingMask: boolean
  lockAlpha: boolean
  surface: TiledSurface
}

interface ActiveStrokeState {
  opIndex: number
  op: SaierTrajectoryStrokeOperation
  engine: BrushEngine
  accumulator: TiledStrokeAccumulator
  mode: CompositeMode
  lockAlpha: boolean
  eventIndex: number
}

interface ActiveHoverState {
  opIndex: number
  op: SaierTrajectoryHoverOperation
  pointIndex: number
}

const DEFAULT_PAPER_RGBA: [number, number, number, number] = [251, 250, 247, 255]
const TRAIL_CAPACITY = 48

/**
 * Pixi-agnostic CPU trajectory reproduction engine for `saier.trajectory.v1`.
 *
 * Supports incremental forward stepping, deterministic backward scrubbing,
 * multi-layer compositing (`blendMode`, `opacity`, `clippingMask`, `lockAlpha`),
 * progressive `stroke`/`eraser` events, `hover` cursor travel + trail,
 * reference-layer BFS flood `fill`, `layer:clear`, and `layer:delete`.
 */
export class TrajectoryReplayPlayer {
  readonly doc: SaierTrajectoryDocument
  readonly width: number
  readonly height: number

  private readonly layers = new Map<string, ReplayLayerState>()
  private readonly layerDescMap = new Map<string, SaierTrajectoryLayerDesc>()
  private nextLayerOrder = 0
  private includeHover = true
  private totalUnits = 0
  private currentUnit = 0
  private opIndex = 0
  private activeStroke: ActiveStrokeState | null = null
  private activeHover: ActiveHoverState | null = null
  private cursor: TrajectoryCursorState | null = null
  private trail: TrajectoryCursorTrailPoint[] = []

  constructor(doc: SaierTrajectoryDocument) {
    assertSaierTrajectoryDocument(doc)
    this.doc = doc
    this.width = doc.canvas.width
    this.height = doc.canvas.height
    for (const desc of doc.layers ?? [])
      this.layerDescMap.set(desc.id, desc)
    this.totalUnits = this.computeTotalUnits(true)
    this.resetState()
  }

  getLayerDescriptors(): SaierTrajectoryLayerDesc[] {
    return [...(this.doc.layers ?? [])]
  }

  getTotalUnits(includeHover = this.includeHover): number {
    return this.computeTotalUnits(includeHover)
  }

  /** Renders trajectory reproduction at normalized progress `0..=1`. */
  renderAtProgress(
    progress01: number,
    options: TrajectoryReplayOptions = {},
  ): TrajectoryReplayFrame {
    const includeHover = options.includeHover ?? true
    if (includeHover !== this.includeHover) {
      this.includeHover = includeHover
      this.totalUnits = this.computeTotalUnits(includeHover)
      this.resetState()
    }

    const clamped = Number.isFinite(progress01) ? Math.max(0, Math.min(1, progress01)) : 0
    const targetUnit = this.totalUnits === 0
      ? 0
      : clamped <= 0
        ? 0
        : clamped >= 1
          ? this.totalUnits
          : Math.round(clamped * this.totalUnits)

    return this.renderAtUnit(targetUnit, options.paperRgba)
  }

  /** Renders immediately after completing operation index `opIdx` (`-1` = empty canvas). */
  renderAtOperation(
    opIdx: number,
    options: TrajectoryReplayOptions = {},
  ): TrajectoryReplayFrame {
    const includeHover = options.includeHover ?? true
    if (includeHover !== this.includeHover) {
      this.includeHover = includeHover
      this.totalUnits = this.computeTotalUnits(includeHover)
      this.resetState()
    }

    const maxOp = this.doc.operations.length - 1
    const bounded = Math.max(-1, Math.min(maxOp, Math.floor(opIdx)))
    let targetUnit = 0
    for (let i = 0; i <= bounded; i++)
      targetUnit += this.unitsForOperation(this.doc.operations[i]!, includeHover)

    return this.renderAtUnit(targetUnit, options.paperRgba)
  }

  private renderAtUnit(
    targetUnit: number,
    paperOverride?: [number, number, number, number],
  ): TrajectoryReplayFrame {
    if (targetUnit < this.currentUnit)
      this.resetState()

    while (this.currentUnit < targetUnit) {
      if (this.activeStroke) {
        this.stepActiveStroke()
        continue
      }
      if (this.activeHover) {
        this.stepActiveHover()
        continue
      }
      if (this.opIndex >= this.doc.operations.length)
        break

      const op = this.doc.operations[this.opIndex]!
      if (op.type === 'hover') {
        if (!this.includeHover || op.points.length === 0) {
          this.opIndex += 1
          continue
        }
        this.activeHover = { opIndex: this.opIndex, op, pointIndex: 0 }
        this.stepActiveHover()
        continue
      }

      if (op.type === 'stroke') {
        if (op.events.length === 0) {
          this.opIndex += 1
          continue
        }
        this.beginStrokeOp(this.opIndex, op)
        this.stepActiveStroke()
        continue
      }

      if (op.type === 'fill') {
        this.applyFillOp(op)
      }
      else if (op.type === 'layer:clear') {
        const layer = this.ensureLayer(op.layerId, op.layerMeta)
        layer.surface.clear()
      }
      else if (op.type === 'layer:delete') {
        this.layers.delete(op.layerId)
      }
      // `layer:dry` and `impasto:lighting` are native-only no-ops on the CPU Web preview.
      this.currentUnit += 1
      this.opIndex += 1
    }

    const paper = paperOverride ?? this.doc.canvas.background ?? DEFAULT_PAPER_RGBA
    const rgba = this.compositeLayers(paper)
    const showCursor = this.currentUnit > 0 && this.currentUnit < this.totalUnits
    const totalOperations = this.doc.operations.length
    const progress = this.totalUnits > 0 ? this.currentUnit / this.totalUnits : 0
    const currentOpIndex = this.activeStroke?.opIndex
      ?? this.activeHover?.opIndex
      ?? Math.max(0, Math.min(totalOperations - 1, this.opIndex - 1))

    return {
      width: this.width,
      height: this.height,
      rgba,
      currentUnit: this.currentUnit,
      totalUnits: this.totalUnits,
      currentOpIndex: totalOperations === 0 ? -1 : currentOpIndex,
      totalOperations,
      progress,
      cursor: showCursor && this.cursor ? { ...this.cursor, color: { ...this.cursor.color } } : null,
      trail: showCursor ? this.trail.map(pt => ({ ...pt })) : [],
    }
  }

  private resetState(): void {
    this.layers.clear()
    this.nextLayerOrder = 0
    this.currentUnit = 0
    this.opIndex = 0
    this.activeStroke = null
    this.activeHover = null
    this.cursor = null
    this.trail = []
    for (const desc of this.doc.layers ?? []) {
      this.layers.set(desc.id, {
        id: desc.id,
        name: desc.name,
        z: desc.z ?? this.nextLayerOrder,
        order: this.nextLayerOrder++,
        blendMode: desc.blendMode ?? 'normal',
        opacity: clamp01(desc.opacity ?? 1),
        visible: desc.visible ?? true,
        clippingMask: Boolean(desc.clippingMask),
        lockAlpha: Boolean(desc.lockAlpha),
        surface: new TiledSurface({ width: this.width, height: this.height }),
      })
    }
  }

  private computeTotalUnits(includeHover: boolean): number {
    let total = 0
    for (const op of this.doc.operations)
      total += this.unitsForOperation(op, includeHover)
    return total
  }

  private unitsForOperation(op: SaierTrajectoryOperation, includeHover: boolean): number {
    if (op.type === 'stroke')
      return op.events.length
    if (op.type === 'hover')
      return includeHover ? op.points.length : 0
    return 1
  }

  private ensureLayer(layerId: string, inlineMeta?: Record<string, unknown>): ReplayLayerState {
    let layer = this.layers.get(layerId)
    if (!layer) {
      const desc = this.layerDescMap.get(layerId)
      layer = {
        id: layerId,
        name: desc?.name,
        z: desc?.z ?? this.nextLayerOrder,
        order: this.nextLayerOrder++,
        blendMode: desc?.blendMode ?? 'normal',
        opacity: clamp01(desc?.opacity ?? 1),
        visible: desc?.visible ?? true,
        clippingMask: Boolean(desc?.clippingMask),
        lockAlpha: Boolean(desc?.lockAlpha),
        surface: new TiledSurface({ width: this.width, height: this.height }),
      }
      this.layers.set(layerId, layer)
    }

    if (inlineMeta) {
      if (typeof inlineMeta.blendMode === 'string')
        layer.blendMode = inlineMeta.blendMode
      if (typeof inlineMeta.blend_mode === 'string')
        layer.blendMode = inlineMeta.blend_mode
      if (typeof inlineMeta.clippingMask === 'boolean')
        layer.clippingMask = inlineMeta.clippingMask
      if (typeof inlineMeta.clipping_mask === 'boolean')
        layer.clippingMask = inlineMeta.clipping_mask
      if (typeof inlineMeta.lockAlpha === 'boolean')
        layer.lockAlpha = inlineMeta.lockAlpha
      if (typeof inlineMeta.lock_alpha === 'boolean')
        layer.lockAlpha = inlineMeta.lock_alpha
      if (typeof inlineMeta.visible === 'boolean')
        layer.visible = inlineMeta.visible
      if (typeof inlineMeta.opacity === 'number' && Number.isFinite(inlineMeta.opacity))
        layer.opacity = clamp01(inlineMeta.opacity)
      if (typeof inlineMeta.opacity_u8 === 'number' && Number.isFinite(inlineMeta.opacity_u8))
        layer.opacity = clamp01(inlineMeta.opacity_u8 / 255)
    }

    return layer
  }

  private beginStrokeOp(opIndex: number, op: SaierTrajectoryStrokeOperation): void {
    const layer = this.ensureLayer(op.layerId, op.layerMeta)
    const engine = this.createBrushEngineForOp(op)
    const context = op.extensions?.web?.brushContextSnapshot ?? {
      color: {
        r: clamp01(op.color.r / 255),
        g: clamp01(op.color.g / 255),
        b: clamp01(op.color.b / 255),
        a: clamp01(op.color.a),
      },
      baseSize: Math.max(0.5, op.size),
    }
    engine.beginStroke({
      ...context,
      color: { ...context.color },
    })
    const mode: CompositeMode = op.tool === 'eraser' || op.compositeMode === 'erase'
      ? 'erase'
      : 'normal'
    this.activeStroke = {
      opIndex,
      op,
      engine,
      accumulator: new TiledStrokeAccumulator(layer.surface),
      mode,
      lockAlpha: layer.lockAlpha,
      eventIndex: 0,
    }
  }

  private createBrushEngineForOp(op: SaierTrajectoryStrokeOperation): BrushEngine {
    const brushAsset = op.brushRef ? this.doc.assets?.brushes?.[op.brushRef] : undefined
    const webPresetSnap = asRecord(brushAsset?.extensions?.web)
    if (webPresetSnap?.kind === 'eraser')
      return new SimpleBrushEngine(asRecord(webPresetSnap.options) as { pressureFallback?: 'velocity' | 'none' } | undefined)

    if (webPresetSnap?.kind === 'brush' && webPresetSnap.preset) {
      return createBrushEngineFromPreset(
        webPresetSnap.preset as BrushPreset,
        {
          ...(asRecord(webPresetSnap.options) as BrushEngineFromPresetOptions | undefined),
          ...(op.extensions?.web?.brushEngine?.version
            ? { engineVersion: op.extensions.web.brushEngine.version }
            : {}),
        },
      )
    }

    if (op.tool === 'eraser')
      return new SimpleBrushEngine({ pressureFallback: 'none' })

    const preset: BrushPreset = {
      id: op.presetId || 'pen',
      name: op.presetId || 'Pen',
      engine: 'simple',
      tipId: 'round',
      size: Math.max(0.5, op.size),
      opacity: clamp01(op.opacity),
      spacing: 0.25,
      hardness: clamp01(op.hardness),
    }
    return createBrushEngineFromPreset(preset)
  }

  private stepActiveStroke(): void {
    const active = this.activeStroke
    if (!active)
      return

    const event = active.op.events[active.eventIndex]
    if (!event) {
      this.finishActiveStroke()
      return
    }

    let dabs: BrushDab[] = []
    if (event.kind === 'point') {
      dabs = active.engine.addPoint({
        x: event.x,
        y: event.y,
        pressure: clamp01(event.pressure),
        time: event.t,
        ...(event.hasPressure !== undefined ? { hasPressure: event.hasPressure } : {}),
        ...(event.pointerType !== undefined ? { pointerType: event.pointerType } : {}),
        ...(event.tiltX !== undefined ? { tiltX: event.tiltX } : {}),
        ...(event.tiltY !== undefined ? { tiltY: event.tiltY } : {}),
        ...(event.twist !== undefined ? { twist: event.twist } : {}),
      })
      this.pushTrail(event.x, event.y, true)
      this.cursor = {
        x: event.x,
        y: event.y,
        penDown: true,
        radius: Math.max(1, active.op.size * 0.5),
        color: { ...active.op.color },
        erase: active.mode === 'erase',
      }
    }
    else if (isTickableBrushEngine(active.engine)) {
      dabs = active.engine.tick(event.t)
    }

    this.paintDabs(active, dabs)
    active.accumulator.flush()
    active.eventIndex += 1
    this.currentUnit += 1

    if (active.eventIndex >= active.op.events.length)
      this.finishActiveStroke()
  }

  private finishActiveStroke(): void {
    const active = this.activeStroke
    if (!active)
      return
    this.paintDabs(active, active.engine.endStroke())
    active.accumulator.flush()
    this.activeStroke = null
    this.opIndex = active.opIndex + 1
  }

  private paintDabs(active: ActiveStrokeState, dabs: BrushDab[]): void {
    if (active.mode === 'normal' && isSmudgeBrushEngine(active.engine)) {
      for (const dab of dabs) {
        active.accumulator.flush()
        const sample = active.accumulator.surface.sampleRegion(dabSampleRect(dab), { dab })
        active.accumulator.paintDab(active.engine.prepareDab(dab, sample), active.mode, active.lockAlpha)
      }
      return
    }
    for (const dab of dabs)
      active.accumulator.paintDab(dab, active.mode, active.lockAlpha)
  }

  private stepActiveHover(): void {
    const active = this.activeHover
    if (!active)
      return
    const pt = active.op.points[active.pointIndex]
    if (!pt) {
      this.activeHover = null
      this.opIndex = active.opIndex + 1
      return
    }
    this.pushTrail(pt.x, pt.y, false)
    this.cursor = {
      x: pt.x,
      y: pt.y,
      penDown: false,
      radius: 8,
      color: { r: 90, g: 110, b: 145, a: 1 },
      erase: false,
    }
    active.pointIndex += 1
    this.currentUnit += 1
    if (active.pointIndex >= active.op.points.length) {
      this.activeHover = null
      this.opIndex = active.opIndex + 1
    }
  }

  private applyFillOp(op: SaierTrajectoryFillOperation): void {
    const target = this.ensureLayer(op.layerId, op.layerMeta)
    if (op.seeds.length === 0)
      return

    const w = this.width
    const h = this.height
    const fullRect = { x: 0, y: 0, width: w, height: h }
    const [rx0, ry0, rw, rh] = op.clipRoi ?? [0, 0, w, h]
    const x0 = Math.max(0, Math.floor(rx0))
    const y0 = Math.max(0, Math.floor(ry0))
    const x1 = Math.min(w, Math.floor(rx0 + rw))
    const y1 = Math.min(h, Math.floor(ry0 + rh))
    if (x0 >= x1 || y0 >= y1)
      return

    // Build straight RGBA8 reference buffer from referenceLayers (or target layer).
    const refIds = op.referenceLayers && op.referenceLayers.length > 0
      ? op.referenceLayers
      : [op.layerId]
    const refRgba = new Uint8ClampedArray(w * h * 4)
    for (const rid of refIds) {
      const refLayer = this.layers.get(rid)
      if (!refLayer)
        continue
      const src = refLayer.surface.readRegion(fullRect)
      for (let i = 0; i < src.length; i += 4) {
        const sa = src[i + 3]! / 255
        if (sa <= 0)
          continue
        const sr = src[i]! / 255
        const sg = src[i + 1]! / 255
        const sb = src[i + 2]! / 255
        const da = refRgba[i + 3]! / 255
        const outA = sa + da * (1 - sa)
        if (outA <= 0)
          continue
        const dr = refRgba[i]! / 255
        const dg = refRgba[i + 1]! / 255
        const db = refRgba[i + 2]! / 255
        refRgba[i] = Math.min(255, Math.round((sr + dr * da * (1 - sa)) / outA * 255))
        refRgba[i + 1] = Math.min(255, Math.round((sg + dg * da * (1 - sa)) / outA * 255))
        refRgba[i + 2] = Math.min(255, Math.round((sb + db * da * (1 - sa)) / outA * 255))
        refRgba[i + 3] = Math.min(255, Math.round(outA * 255))
      }
    }

    const tol = Math.max(0, Math.min(255, op.tolerance))
    const mask = new Uint8Array(w * h)
    const queue = new Int32Array(w * h)
    let head = 0
    let tail = 0

    for (const [sxRaw, syRaw] of op.seeds) {
      const sx = Math.floor(sxRaw)
      const sy = Math.floor(syRaw)
      if (sx < x0 || sx >= x1 || sy < y0 || sy >= y1)
        continue
      const startIdx = sy * w + sx
      if (mask[startIdx])
        continue
      const baseOff = startIdx * 4
      const sr = refRgba[baseOff]!
      const sg = refRgba[baseOff + 1]!
      const sb = refRgba[baseOff + 2]!
      const sa = refRgba[baseOff + 3]!

      mask[startIdx] = 1
      queue[tail++] = startIdx
      while (head < tail) {
        const idx = queue[head++]!
        const cx = idx % w
        const cy = (idx - cx) / w
        const neighbors = [
          cx > x0 ? idx - 1 : -1,
          cx + 1 < x1 ? idx + 1 : -1,
          cy > y0 ? idx - w : -1,
          cy + 1 < y1 ? idx + w : -1,
        ]
        for (const nIdx of neighbors) {
          if (nIdx < 0 || mask[nIdx])
            continue
          const nOff = nIdx * 4
          const diff = Math.max(
            Math.abs(refRgba[nOff]! - sr),
            Math.abs(refRgba[nOff + 1]! - sg),
            Math.abs(refRgba[nOff + 2]! - sb),
            Math.abs(refRgba[nOff + 3]! - sa),
          )
          if (diff <= tol) {
            mask[nIdx] = 1
            queue[tail++] = nIdx
          }
        }
      }
    }

    // Optional positive expansion to seal anti-aliased line edges.
    let activeMask = mask
    const expand = Math.max(0, Math.min(8, Math.floor(op.expandPx ?? 0)))
    for (let step = 0; step < expand; step++) {
      const next = new Uint8Array(activeMask)
      for (let y = y0; y < y1; y++) {
        for (let x = x0; x < x1; x++) {
          const idx = y * w + x
          if (activeMask[idx])
            continue
          if ((x > x0 && activeMask[idx - 1])
            || (x + 1 < x1 && activeMask[idx + 1])
            || (y > y0 && activeMask[idx - w])
            || (y + 1 < y1 && activeMask[idx + w])) {
            next[idx] = 1
          }
        }
      }
      activeMask = next
    }

    const dst = target.surface.readRegion(fullRect)
    const fillA = clamp01(op.color.a * op.opacity)
    const fr = clamp01(op.color.r / 255)
    const fg = clamp01(op.color.g / 255)
    const fb = clamp01(op.color.b / 255)
    const lockAlpha = target.lockAlpha

    for (let idx = 0; idx < activeMask.length; idx++) {
      if (!activeMask[idx])
        continue
      const off = idx * 4
      const da = dst[off + 3]! / 255
      if (op.erase) {
        if (!lockAlpha && da > 0) {
          const k = 1 - fillA
          dst[off] = Math.round(dst[off]! * k)
          dst[off + 1] = Math.round(dst[off + 1]! * k)
          dst[off + 2] = Math.round(dst[off + 2]! * k)
          dst[off + 3] = Math.round(dst[off + 3]! * k)
        }
        continue
      }
      if (lockAlpha) {
        if (da <= 0)
          continue
        const inv = 1 - fillA
        dst[off] = Math.min(255, Math.round((fr * fillA * da) * 255 + dst[off]! * inv))
        dst[off + 1] = Math.min(255, Math.round((fg * fillA * da) * 255 + dst[off + 1]! * inv))
        dst[off + 2] = Math.min(255, Math.round((fb * fillA * da) * 255 + dst[off + 2]! * inv))
      }
      else {
        const inv = 1 - fillA
        dst[off] = Math.min(255, Math.round((fr * fillA) * 255 + dst[off]! * inv))
        dst[off + 1] = Math.min(255, Math.round((fg * fillA) * 255 + dst[off + 1]! * inv))
        dst[off + 2] = Math.min(255, Math.round((fb * fillA) * 255 + dst[off + 2]! * inv))
        dst[off + 3] = Math.min(255, Math.round((fillA + da * inv) * 255))
      }
    }
    target.surface.writeRegion(fullRect, dst)

    const [sx, sy] = op.seeds[0]!
    this.pushTrail(sx, sy, true)
    this.cursor = {
      x: sx,
      y: sy,
      penDown: true,
      radius: 12,
      color: { ...op.color },
      erase: Boolean(op.erase),
    }
  }

  private compositeLayers(paperRgba: [number, number, number, number]): Uint8ClampedArray {
    const pixelCount = this.width * this.height
    const out = new Uint8ClampedArray(pixelCount * 4)
    const pr = paperRgba[0]
    const pg = paperRgba[1]
    const pb = paperRgba[2]
    const pa = paperRgba[3]
    for (let i = 0; i < out.length; i += 4) {
      out[i] = pr
      out[i + 1] = pg
      out[i + 2] = pb
      out[i + 3] = pa
    }

    const ordered = [...this.layers.values()]
      .filter(l => l.visible && l.opacity > 0)
      .sort((a, b) => a.z - b.z || a.order - b.order)

    const fullRect = { x: 0, y: 0, width: this.width, height: this.height }
    let clipBaseAlpha: Float32Array | null = null

    for (const layer of ordered) {
      const premul = layer.surface.readRegion(fullRect)
      const isClipping = layer.clippingMask && clipBaseAlpha !== null
      const nextBaseAlpha = !layer.clippingMask ? new Float32Array(pixelCount) : null

      for (let p = 0; p < pixelCount; p++) {
        const off = p * 4
        const rawA = premul[off + 3]! / 255
        if (nextBaseAlpha)
          nextBaseAlpha[p] = rawA * layer.opacity
        if (rawA <= 0)
          continue

        const clipMask = isClipping ? clipBaseAlpha![p]! : 1
        const sa = rawA * layer.opacity * clipMask
        if (sa <= 0)
          continue

        // Unpremultiply straight source RGB.
        const sr = Math.min(1, (premul[off]! / 255) / rawA)
        const sg = Math.min(1, (premul[off + 1]! / 255) / rawA)
        const sb = Math.min(1, (premul[off + 2]! / 255) / rawA)

        const dr = out[off]! / 255
        const dg = out[off + 1]! / 255
        const db = out[off + 2]! / 255
        const da = out[off + 3]! / 255

        const [br, bg, bb] = blendChannels(layer.blendMode, dr, dg, db, sr, sg, sb)
        const outA = sa + da * (1 - sa)
        if (outA <= 0)
          continue

        const cr = (1 - da) * sr + da * br
        const cg = (1 - da) * sg + da * bg
        const cb = (1 - da) * sb + da * bb

        out[off] = Math.min(255, Math.round((sa * cr + da * (1 - sa) * dr) / outA * 255))
        out[off + 1] = Math.min(255, Math.round((sa * cg + da * (1 - sa) * dg) / outA * 255))
        out[off + 2] = Math.min(255, Math.round((sa * cb + da * (1 - sa) * db) / outA * 255))
        out[off + 3] = Math.min(255, Math.round(outA * 255))
      }

      if (nextBaseAlpha)
        clipBaseAlpha = nextBaseAlpha
    }

    return out
  }

  private pushTrail(x: number, y: number, penDown: boolean): void {
    if (this.trail.length >= TRAIL_CAPACITY)
      this.trail.shift()
    this.trail.push({ x, y, penDown })
  }
}

/** Generates a built-in 512×512 multi-layer demo trajectory showcasing strokes, hover, fill, and clipping mask. */
export function createDemoTrajectoryDocument(): SaierTrajectoryDocument {
  const sampleCircle = (cx: number, cy: number, r: number, count: number) =>
    Array.from({ length: count + 1 }, (_, i) => {
      const a = (i / count) * Math.PI * 2
      return {
        kind: 'point' as const,
        t: i * 16,
        x: Math.round((cx + Math.cos(a) * r) * 100) / 100,
        y: Math.round((cy + Math.sin(a) * r) * 100) / 100,
        pressure: 0.65 + 0.25 * Math.sin(a * 2),
      }
    })

  const ridgeEvents = (points: [number, number, number][]) =>
    points.map(([x, y, pressure], i) => ({
      kind: 'point' as const,
      t: i * 18,
      x,
      y,
      pressure,
    }))

  return {
    schema: SAIER_TRAJECTORY_SCHEMA,
    documentId: 'demo-mountain-emblem',
    canvas: {
      width: 512,
      height: 512,
      background: [248, 246, 241, 255],
    },
    source: {
      app: 'saier-web',
      engine: 'saier-ts',
      engineVersion: 'demo-1',
    },
    summary: {
      operationCount: 8,
      strokeCount: 5,
      hoverCount: 2,
      fillCount: 1,
      totalPoints: 76,
    },
    layers: [
      { id: 'bg-fill', name: 'Color Fill', z: 0, blendMode: 'normal', opacity: 1, visible: true },
      { id: 'shade', name: 'Multiply Shade', z: 1, blendMode: 'multiply', opacity: 0.6, visible: true, clippingMask: true },
      { id: 'sketch', name: 'Line Art', z: 2, blendMode: 'normal', opacity: 1, visible: true },
    ],
    operations: [
      {
        id: 'hover-1',
        type: 'hover',
        seq: 1,
        points: [
          { t: 0, x: 80, y: 120 },
          { t: 16, x: 220, y: 92 },
          { t: 32, x: 386, y: 256 },
        ],
      },
      {
        id: 'stroke-circle',
        type: 'stroke',
        seq: 2,
        layerId: 'sketch',
        tool: 'brush',
        presetId: 'pen',
        color: { r: 34, g: 41, b: 56, a: 1 },
        size: 10,
        opacity: 1,
        hardness: 0.9,
        events: sampleCircle(256, 256, 136, 36),
      },
      {
        id: 'fill-sky',
        type: 'fill',
        seq: 3,
        layerId: 'bg-fill',
        color: { r: 214, g: 230, b: 244, a: 1 },
        opacity: 1,
        seeds: [[256, 200]],
        referenceLayers: ['sketch'],
        tolerance: 36,
        expandPx: 2,
      },
      {
        id: 'stroke-shade-band',
        type: 'stroke',
        seq: 4,
        layerId: 'shade',
        tool: 'brush',
        presetId: 'marker',
        color: { r: 105, g: 138, b: 186, a: 0.85 },
        size: 92,
        opacity: 0.85,
        hardness: 0.35,
        events: ridgeEvents([
          [110, 320, 0.7],
          [190, 310, 0.9],
          [280, 328, 0.95],
          [400, 312, 0.8],
        ]),
      },
      {
        id: 'hover-2',
        type: 'hover',
        seq: 5,
        points: [
          { t: 0, x: 380, y: 310 },
          { t: 16, x: 300, y: 210 },
          { t: 32, x: 256, y: 175 },
        ],
      },
      {
        id: 'stroke-sun',
        type: 'stroke',
        seq: 6,
        layerId: 'bg-fill',
        tool: 'brush',
        presetId: 'pen',
        color: { r: 232, g: 122, b: 84, a: 0.95 },
        size: 56,
        opacity: 0.95,
        hardness: 0.8,
        events: ridgeEvents([
          [308, 204, 0.85],
          [309, 205, 0.95],
        ]),
      },
      {
        id: 'stroke-mountain',
        type: 'stroke',
        seq: 7,
        layerId: 'sketch',
        tool: 'brush',
        presetId: 'pen',
        color: { r: 34, g: 41, b: 56, a: 1 },
        size: 11,
        opacity: 1,
        hardness: 0.9,
        events: ridgeEvents([
          [148, 324, 0.5],
          [184, 276, 0.85],
          [218, 232, 0.95],
          [242, 266, 0.8],
          [274, 224, 0.95],
          [314, 282, 0.9],
          [364, 324, 0.55],
        ]),
      },
      {
        id: 'stroke-water',
        type: 'stroke',
        seq: 8,
        layerId: 'sketch',
        tool: 'brush',
        presetId: 'pen',
        color: { r: 58, g: 88, b: 126, a: 0.9 },
        size: 6,
        opacity: 0.9,
        hardness: 0.85,
        events: ridgeEvents([
          [178, 344, 0.45],
          [224, 348, 0.85],
          [286, 342, 0.85],
          [332, 348, 0.45],
        ]),
      },
    ],
  }
}

function blendChannels(
  rawMode: string,
  dr: number,
  dg: number,
  db: number,
  sr: number,
  sg: number,
  sb: number,
): [number, number, number] {
  const mode = rawMode.toLowerCase().replace(/[_-]/g, '')
  switch (mode) {
    case 'multiply':
      return [dr * sr, dg * sg, db * sb]
    case 'screen':
      return [1 - (1 - dr) * (1 - sr), 1 - (1 - dg) * (1 - sg), 1 - (1 - db) * (1 - sb)]
    case 'overlay':
      return [overlayCh(dr, sr), overlayCh(dg, sg), overlayCh(db, sb)]
    case 'darken':
      return [Math.min(dr, sr), Math.min(dg, sg), Math.min(db, sb)]
    case 'lighten':
      return [Math.max(dr, sr), Math.max(dg, sg), Math.max(db, sb)]
    case 'addglow':
    case 'add':
      return [Math.min(1, dr + sr), Math.min(1, dg + sg), Math.min(1, db + sb)]
    case 'colordodge':
      return [dodgeCh(dr, sr), dodgeCh(dg, sg), dodgeCh(db, sb)]
    case 'colorburn':
      return [burnCh(dr, sr), burnCh(dg, sg), burnCh(db, sb)]
    case 'hardlight':
      return [overlayCh(sr, dr), overlayCh(sg, dg), overlayCh(sb, db)]
    case 'softlight':
      return [softLightCh(dr, sr), softLightCh(dg, sg), softLightCh(db, sb)]
    default:
      return [sr, sg, sb]
  }
}

function overlayCh(d: number, s: number): number {
  return d < 0.5 ? 2 * d * s : 1 - 2 * (1 - d) * (1 - s)
}

function dodgeCh(d: number, s: number): number {
  return s >= 1 ? 1 : Math.min(1, d / (1 - s))
}

function burnCh(d: number, s: number): number {
  return s <= 0 ? 0 : Math.max(0, 1 - (1 - d) / s)
}

function softLightCh(d: number, s: number): number {
  if (s <= 0.5)
    return d - (1 - 2 * s) * d * (1 - d)
  const g = d <= 0.25 ? ((16 * d - 12) * d + 4) * d : Math.sqrt(d)
  return d + (2 * s - 1) * (g - d)
}

function asRecord(value: unknown): Record<string, unknown> | undefined {
  return typeof value === 'object' && value !== null
    ? value as Record<string, unknown>
    : undefined
}

function clamp01(value: number): number {
  return Math.max(0, Math.min(1, value))
}

export { fromCircle }
