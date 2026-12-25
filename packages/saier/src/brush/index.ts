import type {
  BrushDab,
  BrushEngine,
  BrushEngineFromPresetOptions,
  BrushInputPoint,
  BrushPreset,
  BrushPresetId,
  BrushPresetSummary,
  CreateCustomBrushPresetOptions,
  PainterBrushState,
  RegisterBrushPresetOptions,
  RGBA,
} from '@saier/core'
import type * as PIXI from 'pixi.js'
import type { Painter } from '../painter'
import {
  clampPredictedPath,
  computeNativeMaxPredictPx,
  createBrushEngineFromPreset,
  dabSampleRect,
  DEFAULT_BRUSH_PRESET_ID,
  isEmpty,
  isIdentityTransform,
  isSmudgeBrushEngine,
  isTickableBrushEngine,
  MAX_PREDICT_STABILIZER_LEVEL,
  NATIVE_PREDICT_FRAME_MS,
  Stabilizer,
  StrokePredictor,
} from '@saier/core'
import { Graphics, Point } from 'pixi.js'
import { PainterEraser } from '../eraser'
import { painterColorToRGBA } from '../utils/color'
import { toLayerLocalDab } from '../utils/transform'

export interface BrushOptions {
  renderTexture?: PIXI.RenderTexture
  /**
   * The radius of the brush.
   */
  radius?: number
}

export class PainterBrush {
  static index = 0

  /**
   * Enable brush
   */
  static enabled = true

  /**
   * The color of the brush.
   */
  static color: string | number = 0x000000
  /**
   * The radius of the brush.
   */
  static size = 10
  static presetId: BrushPresetId = DEFAULT_BRUSH_PRESET_ID

  /**
   * Enable pressure support
   */
  static enablePressure = true
  static stabilizerStrength = 1

  static graphicsPool: PIXI.Graphics[] = []

  /**
   * The circle shape of the brush.
   */
  circle = new Graphics()

  /**
   * Strictly isolated transient prediction overlay mounted on
   * `painter.canvas.container` (outside `layersContainer`, never exported,
   * never recorded, and never mixed into authoritative surface tiles).
   */
  readonly predictionOverlay = new Graphics()

  /**
   * prepare circle texture, that will be our brush
   */
  graphics: PIXI.Graphics | null = null

  dragging = false
  activePointerId: number | null = null
  lastDrawnPoint: PIXI.Point | null = null
  strokeLayerId: string | null = null
  engine!: BrushEngine
  stabilizer = this.createStabilizer()
  private readonly predictor = new StrokePredictor()
  private activeBrowserPrediction = false
  private animationFrameId: number | null = null
  private readonly handlePointerDown = (event: PIXI.FederatedPointerEvent) => this.pointerDown(event)
  private readonly handlePointerUp = (event: PIXI.FederatedPointerEvent) => this.pointerUp(event)
  private readonly handlePointerMove = (event: PIXI.FederatedPointerEvent) => this.pointerMove(event)
  private readonly handlePointerOut = (event: PIXI.FederatedPointerEvent) => this.pointerOut(event)
  private readonly handlePointerEnter = (event: PIXI.FederatedPointerEvent) => this.pointerEnter(event)

  /**
   * setup brush events
   * @inner
   */
  setup(painter: Painter) {
    if (painter.inputPointerSource !== 'pixi')
      return

    const { app } = painter
    app.stage
      .on('pointerdown', this.handlePointerDown)
      .on('pointerup', this.handlePointerUp)
      .on('pointerupoutside', this.handlePointerUp)
      .on('pointermove', this.handlePointerMove)
      .on('pointerout', this.handlePointerOut)
      .on('pointerenter', this.handlePointerEnter)
  }

  painter: Painter
  private readonly handleBrushChange = (brush: PainterBrushState) => {
    PainterBrush.presetId = brush.presetId
    PainterBrush.size = brush.size
    PainterBrush.color = rgbaToHex(brush.color)
    PainterEraser.size = brush.size
    this.redrawCircle(brush.size)
  }

  /**
   * mounted to container
   */
  parentContainer: PIXI.Container

  constructor(painter: Painter) {
    this.painter = painter
    this.engine = this.createEngine()
    this.setup(painter)

    this.parentContainer = painter.canvas.layersContainer

    // brush shape
    this.circle.label = 'brush'
    this.redrawCircle(PainterBrush.size)
    this.circle.zIndex = 999
    painter.controller.on('brush:change', this.handleBrushChange)

    this.predictionOverlay.label = 'predictionOverlay'
    this.predictionOverlay.zIndex = 100
    painter.canvas.container.addChild(this.predictionOverlay)

    const stage = painter.app.stage
    stage.addEventListener('pointermove', (e) => {
      const localPos = stage.toLocal(e.global)
      this.circle.position.set(localPos.x, localPos.y)
      this.painter.requestRender()
    })
    stage.addChild(this.circle)
  }

  getPressure(event: PIXI.FederatedPointerEvent) {
    const { pressure } = event
    return PainterBrush.enablePressure && pressure > 0 ? pressure : 0
  }

  pointerDown(event: PIXI.FederatedPointerEvent) {
    if (!PainterBrush.enabled)
      return
    if (this.shouldIgnoreTouchGesture(event) || this.dragging)
      return

    const layerId = this.requireActiveLayerId()
    const { brush } = this.painter.controller.getState()
    this.engine = this.createEngine()
    this.stabilizer = this.createStabilizer()
    this.predictor.reset()
    this.clearPredictionOverlay()
    const context = { color: brush.color, baseSize: brush.size }
    this.engine.beginStroke(context)
    this.painter.surface.beginStroke(layerId)
    this.painter.strokeRecording.beginStroke(this.createRecordingOptions(layerId, context))
    this.strokeLayerId = layerId
    this.activePointerId = getPointerId(event)
    this.dragging = true
    this.pointerMove(event)
    this.startTicker()
  }

  beginDocumentStroke(point: BrushInputPoint, pointerId: number): boolean {
    if (!PainterBrush.enabled || this.dragging)
      return false

    const layerId = this.requireActiveLayerId()
    const { brush } = this.painter.controller.getState()
    this.engine = this.createEngine()
    this.stabilizer = this.createStabilizer()
    this.predictor.reset()
    this.clearPredictionOverlay()
    const context = { color: brush.color, baseSize: brush.size }
    this.engine.beginStroke(context)
    this.painter.surface.beginStroke(layerId)
    this.painter.strokeRecording.beginStroke(this.createRecordingOptions(layerId, context))
    this.strokeLayerId = layerId
    this.activePointerId = pointerId
    this.dragging = true
    this.paintDocumentPoint(point)
    this.startTicker()
    return true
  }

  pointerMove(event: PIXI.FederatedPointerEvent) {
    if (!PainterBrush.enabled)
      return

    if (this.dragging && this.isActivePointer(event) && !this.shouldIgnoreTouchGesture(event))
      this.paintPoint(event)
  }

  moveDocumentStroke(point: BrushInputPoint, pointerId: number): void {
    if (!PainterBrush.enabled || !this.dragging || this.activePointerId !== pointerId)
      return

    this.paintDocumentPoint(point)
  }

  /**
   * Update the strictly isolated transient prediction overlay using browser
   * `getPredictedEvents()` when available, or damped local extrapolation
   * (mutually exclusive) when `points` is empty.
   */
  updatePredictedPoints(points: BrushInputPoint[], pointerId: number): void {
    if (!this.dragging || this.activePointerId !== pointerId || !this.canPredictStroke()) {
      this.activeBrowserPrediction = false
      this.predictionOverlay.clear()
      return
    }

    const anchor = this.predictor.lastPoint()
    if (!anchor) {
      this.predictionOverlay.clear()
      return
    }

    const { brush } = this.painter.controller.getState()
    const radius = Math.max(0.5, brush.size / 2)
    const maxPredictPx = computeNativeMaxPredictPx(radius)

    if (points.length > 0) {
      this.activeBrowserPrediction = true
      const clamped = clampPredictedPath(anchor, points, maxPredictPx)
      this.drawPredictionTail(anchor, clamped, brush.color, brush.opacity, radius)
      return
    }

    this.activeBrowserPrediction = false
    const extrapolated = this.predictor.predictAhead(1, NATIVE_PREDICT_FRAME_MS, maxPredictPx)
    this.drawPredictionTail(anchor, extrapolated, brush.color, brush.opacity, radius)
  }

  pointerUp(_event: PIXI.FederatedPointerEvent) {
    if (!PainterBrush.enabled)
      return

    const layerId = this.strokeLayerId
    if (!this.dragging || !layerId || !this.isActivePointer(_event))
      return

    this.finishStroke(layerId)
  }

  endDocumentStroke(pointerId: number, finalPoint?: BrushInputPoint): void {
    if (!PainterBrush.enabled)
      return

    const layerId = this.strokeLayerId
    if (!this.dragging || !layerId || this.activePointerId !== pointerId)
      return

    if (finalPoint)
      this.moveDocumentStroke(finalPoint, pointerId)

    this.finishStroke(layerId)
  }

  private finishStroke(layerId: string): void {
    this.dragging = false
    this.stopTicker()
    this.lastDrawnPoint = null
    this.strokeLayerId = null
    this.activePointerId = null
    this.predictor.reset()
    this.clearPredictionOverlay()

    for (const point of this.stabilizer.flush()) {
      this.painter.strokeRecording.recordPoint(point)
      this.paintDabs(layerId, this.engine.addPoint(point))
    }
    this.paintDabs(layerId, this.engine.endStroke())
    const patch = this.painter.surface.endStroke(layerId)
    this.painter.emitter.emit('brush:up')
    this.painter.recordStrokePatch(patch)
    this.painter.strokeRecording.commitStroke(patch)
  }

  pointerEnter(event: PIXI.FederatedPointerEvent) {
    if (!PainterBrush.enabled)
      return

    if (this.dragging) {
      const localPos = this.eventToCanvasLocal(event)
      this.lastDrawnPoint?.set(localPos.x, localPos.y)
    }

    this.painter.emitter.emit('brush:enter')
  }

  pointerOut(event: PIXI.FederatedPointerEvent) {
    if (!PainterBrush.enabled)
      return

    if (this.lastDrawnPoint) {
      this.paintPoint(event)

      this.lastDrawnPoint = null
    }

    this.painter.emitter.emit('brush:out')
  }

  setSize(size: number) {
    this.painter.controller.brush.setSize(size)
  }

  setColor(color: number | string) {
    PainterBrush.color = color
    this.painter.controller.brush.setColor(painterColorToRGBA(color))
  }

  setOpacity(opacity: number) {
    this.painter.controller.brush.setOpacity(opacity)
  }

  setPreset(presetId: BrushPresetId) {
    this.painter.controller.brush.setPreset(presetId)
  }

  setSpacing(spacing: number) {
    this.painter.controller.brush.setSpacing(spacing)
  }

  setHardness(hardness: number) {
    this.painter.controller.brush.setHardness(hardness)
  }

  setFlow(flow: number) {
    this.painter.controller.brush.setFlow(flow)
  }

  setSmudge(smudge: number) {
    this.painter.controller.brush.setSmudge(smudge)
  }

  setColorAmount(colorAmount: number) {
    this.painter.controller.brush.setColorAmount(colorAmount)
  }

  setDilution(dilution: number) {
    this.painter.controller.brush.setDilution(dilution)
  }

  setPersistence(persistence: number) {
    this.painter.controller.brush.setPersistence(persistence)
  }

  setDensity(density: number) {
    this.painter.controller.brush.setDensity(density)
  }

  setWetEdge(wetEdge: number) {
    this.painter.controller.brush.setWetEdge(wetEdge)
  }

  setPaperTextureId(paperTextureId: string | undefined) {
    this.painter.controller.brush.setPaperTextureId(paperTextureId)
  }

  setPaperTextureStrength(paperTextureStrength: number) {
    this.painter.controller.brush.setPaperTextureStrength(paperTextureStrength)
  }

  registerPreset(preset: BrushPreset, options?: RegisterBrushPresetOptions): BrushPreset {
    const registered = this.painter.controller.brush.registerPreset(preset, options)
    this.painter.brushRegistry.register(registered)
    return registered
  }

  createCustomPreset(options: CreateCustomBrushPresetOptions): BrushPreset {
    const preset = this.painter.controller.brush.createCustomPreset(options)
    this.painter.brushRegistry.register(preset)
    return preset
  }

  removePreset(id: BrushPresetId): boolean {
    const removed = this.painter.controller.brush.removePreset(id)
    if (removed)
      this.painter.brushRegistry.unregister(id)
    return removed
  }

  setPressureEnabled(enabled: boolean) {
    PainterBrush.enablePressure = enabled
  }

  getStabilizerStrength(): number {
    return PainterBrush.stabilizerStrength
  }

  setStabilizerStrength(strength: number) {
    PainterBrush.stabilizerStrength = normalizeStabilizerStrength(strength)
    if (!this.dragging)
      this.stabilizer = this.createStabilizer()
  }

  getPresets(): BrushPresetSummary[] {
    return this.painter.controller.getState().brush.presets
  }

  listPresets(): BrushPreset[] {
    return this.painter.controller.brush.listPresets()
  }

  redrawCircle(size: number) {
    this.circle.clear()
    this.circle
      .circle(0, 0, size / 2)
      .stroke({ color: 0x000000, width: 1 })
  }

  sizeDown() {
    const size = Math.max(1, PainterBrush.size - 1)
    this.setSize(size)
  }

  sizeUp() {
    const size = PainterBrush.size + 1
    this.setSize(size)
  }

  paintPoint(event: PIXI.FederatedPointerEvent) {
    const localPos = this.eventToCanvasLocal(event)
    const tiltX = Number.isFinite(event.tiltX) ? event.tiltX : undefined
    const tiltY = Number.isFinite(event.tiltY) ? event.tiltY : undefined
    this.paintLocalPoint(localPos.x, localPos.y, this.getPressure(event), event.timeStamp, getPointerType(event), tiltX, tiltY)
  }

  paintLocalPoint(x: number, y: number, pressure: number, time = 0, pointerType = 'pen', tiltX?: number, tiltY?: number) {
    const layerId = this.strokeLayerId
    if (!layerId)
      return

    const point = this.toDocumentPoint(x, y, pressure, time, pointerType, tiltX, tiltY)
    this.paintDocumentPoint(point)

    this.lastDrawnPoint = this.lastDrawnPoint || new Point()
    this.lastDrawnPoint.set(x, y)
  }

  paintDocumentPoint(point: BrushInputPoint): void {
    const layerId = this.strokeLayerId
    if (!layerId)
      return

    for (const sampled of this.stabilizer.push(this.normalizeDocumentPoint(point))) {
      this.painter.strokeRecording.recordPoint(sampled)
      this.predictor.push(sampled)
      this.paintDabs(layerId, this.engine.addPoint(sampled))
    }

    if (this.canPredictStroke() && !this.activeBrowserPrediction) {
      const anchor = this.predictor.lastPoint()
      if (anchor) {
        const { brush } = this.painter.controller.getState()
        const radius = Math.max(0.5, brush.size / 2)
        const predicted = this.predictor.predictAhead(
          1,
          NATIVE_PREDICT_FRAME_MS,
          computeNativeMaxPredictPx(radius),
        )
        this.drawPredictionTail(anchor, predicted, brush.color, brush.opacity, radius)
      }
    }
    else if (!this.canPredictStroke()) {
      this.predictionOverlay.clear()
    }
  }

  toDocumentPoint(
    x: number,
    y: number,
    pressure: number,
    time: number,
    pointerType = 'pen',
    tiltX?: number,
    tiltY?: number,
  ): BrushInputPoint {
    return {
      x: x + this.painter.surface.width / 2,
      y: y + this.painter.surface.height / 2,
      pressure,
      time,
      ...(tiltX !== undefined ? { tiltX } : {}),
      ...(tiltY !== undefined ? { tiltY } : {}),
      hasPressure: this.hasPressure(pressure, pointerType),
      pointerType,
    }
  }

  requireActiveLayerId(): string {
    const { activeLayerId } = this.painter.controller.getState()
    if (!activeLayerId)
      throw new Error('Cannot paint without an active layer')
    return this.painter.resolvePaintLayerId(activeLayerId)
  }

  syncBrushState(color: RGBA) {
    this.painter.controller.brush.setColor(color)
    this.painter.controller.brush.setSize(PainterBrush.size)
  }

  cancelStroke() {
    const layerId = this.strokeLayerId
    if (this.dragging && layerId) {
      const patch = this.painter.surface.endStroke(layerId)
      if (!isEmpty(patch.rect))
        this.painter.surface.applyPatch(patch, 'undo')
      this.painter.flushSurfaceUploads()
    }
    this.dragging = false
    this.stopTicker()
    this.activePointerId = null
    this.lastDrawnPoint = null
    this.strokeLayerId = null
    this.stabilizer.reset()
    this.predictor.reset()
    this.clearPredictionOverlay()
    this.engine = this.createEngine()
    this.painter.strokeRecording.cancelActiveStroke()
  }

  createEngine(): BrushEngine {
    const { preset, options } = this.resolveEngineConfig()
    return createBrushEngineFromPreset(preset, options, this.painter.brushEngineRegistry)
  }

  private resolveEngineConfig(): { preset: BrushPreset, options: BrushEngineFromPresetOptions } {
    const { brush } = this.painter.controller.getState()
    const preset = this.painter.brushRegistry.require(brush.presetId)
    return {
      preset,
      options: {
        opacity: brush.opacity,
        spacing: brush.spacing,
        hardness: brush.hardness,
        flow: brush.flow,
        baseSize: brush.size,
        pressureFallback: PainterBrush.enablePressure ? preset.pressureFallback : 'none',
        smudge: brush.smudge,
        colorAmount: brush.colorAmount,
        dilution: brush.dilution,
        persistence: brush.persistence,
        wetEdge: brush.wetEdge,
        density: brush.density,
        paperTextureId: brush.paperTextureId,
        paperTextureStrength: brush.paperTextureStrength,
        paperTextureScale: brush.paperTextureScale,
        tipId: brush.tipId,
        roundness: brush.roundness,
        rotation: brush.rotation,
        angleFollow: brush.angleFollow,
        scatter: brush.scatter,
        sizeJitter: brush.sizeJitter,
        opacityJitter: brush.opacityJitter,
        angleJitter: brush.angleJitter,
        hueJitter: brush.hueJitter,
      },
    }
  }

  private createRecordingOptions(
    layerId: string,
    context: { color: RGBA, baseSize: number },
  ) {
    const { preset, options } = this.resolveEngineConfig()
    return {
      layerId,
      tool: 'brush' as const,
      compositeMode: 'normal' as const,
      brushEngineId: preset.engine,
      brushPresetId: preset.id,
      brushPresetSnapshot: {
        kind: 'brush' as const,
        preset,
        options,
      },
      brushContextSnapshot: {
        color: { ...context.color },
        baseSize: context.baseSize,
      },
    }
  }

  createStabilizer() {
    return new Stabilizer({ strength: PainterBrush.stabilizerStrength })
  }

  isActivePointer(event: PIXI.FederatedPointerEvent): boolean {
    return this.activePointerId === getPointerId(event)
  }

  shouldIgnoreTouchGesture(event: PIXI.FederatedPointerEvent): boolean {
    return getPointerType(event) === 'touch'
      && (this.painter.isTouchGestureActive() || this.painter.activeTouchCount() >= 2)
  }

  hasPressure(pressure: number, pointerType: string): boolean {
    return PainterBrush.enablePressure && pointerType !== 'mouse' && pressure > 0
  }

  destroy() {
    this.stopTicker()
    this.graphics?.destroy()
    this.predictionOverlay.parent?.removeChild(this.predictionOverlay)
    this.predictionOverlay.destroy()
    this.painter.controller.off('brush:change', this.handleBrushChange)
    const { app } = this.painter
    app.stage.off('pointerdown', this.handlePointerDown)
    app.stage.off('pointerup', this.handlePointerUp)
    app.stage.off('pointerupoutside', this.handlePointerUp)
    app.stage.off('pointermove', this.handlePointerMove)
    app.stage.off('pointerout', this.handlePointerOut)
    app.stage.off('pointerenter', this.handlePointerEnter)
  }

  private canPredictStroke(): boolean {
    if (this.painter.options.input?.prediction === false || !this.dragging)
      return false
    if (isSmudgeBrushEngine(this.engine) || isTickableBrushEngine(this.engine))
      return false
    const mode = this.stabilizer.mode
    if (mode)
      return mode.kind !== 'pull-string'
    return this.stabilizer.strength < 3 && this.stabilizer.strength <= MAX_PREDICT_STABILIZER_LEVEL
  }

  private clearPredictionOverlay(): void {
    this.activeBrowserPrediction = false
    this.predictionOverlay.clear()
  }

  private drawPredictionTail(
    anchor: BrushInputPoint,
    predicted: readonly BrushInputPoint[],
    color: RGBA,
    opacity: number,
    radius: number,
  ): void {
    this.predictionOverlay.clear()
    if (predicted.length === 0)
      return

    const halfW = this.painter.surface.width / 2
    const halfH = this.painter.surface.height / 2
    const alpha = Math.max(0, Math.min(1, opacity * color.a))
    if (alpha <= 0)
      return

    this.predictionOverlay.moveTo(anchor.x - halfW, anchor.y - halfH)
    for (const point of predicted)
      this.predictionOverlay.lineTo(point.x - halfW, point.y - halfH)

    this.predictionOverlay.stroke({
      color: rgbaToHex(color),
      alpha,
      width: Math.max(1, radius * 2),
      cap: 'round',
      join: 'round',
    })
  }

  private paintDabs(layerId: string, dabs: BrushDab[]): void {
    if (dabs.length === 0)
      return
    const transform = this.painter.document.getLayer(layerId)?.transform
    const hasTransform = Boolean(transform && !isIdentityTransform(transform))
    if (!isSmudgeBrushEngine(this.engine) && dabs.length > 1 && this.painter.surface.paintDabBatch) {
      const localDabs = hasTransform ? dabs.map(dab => toLayerLocalDab(dab, transform)) : dabs
      this.painter.surface.paintDabBatch(layerId, localDabs, 'normal')
      return
    }
    for (const dab of dabs) {
      const localDab = hasTransform ? toLayerLocalDab(dab, transform) : dab

      if (isSmudgeBrushEngine(this.engine)) {
        const sampleRegion = this.painter.surface.sampleRegion
        if (!sampleRegion)
          throw new Error('Smudge brush requires a surface backend with sampleRegion')

        const sample = sampleRegion.call(
          this.painter.surface,
          layerId,
          dabSampleRect(localDab),
          { dab: localDab },
        )
        this.painter.surface.paintDab(layerId, this.engine.prepareDab(localDab, sample), 'normal')
        continue
      }

      this.painter.surface.paintDab(layerId, localDab, 'normal')
    }
  }

  private startTicker(): void {
    if (!isTickableBrushEngine(this.engine) || typeof requestAnimationFrame === 'undefined')
      return
    this.stopTicker()
    this.animationFrameId = requestAnimationFrame(this.handleAnimationFrame)
  }

  private stopTicker(): void {
    if (this.animationFrameId === null || typeof cancelAnimationFrame === 'undefined')
      return
    cancelAnimationFrame(this.animationFrameId)
    this.animationFrameId = null
  }

  private eventToCanvasLocal(event: PIXI.FederatedPointerEvent): PIXI.Point {
    return this.parentContainer.toLocal(event.global)
  }

  private normalizeDocumentPoint(point: BrushInputPoint): BrushInputPoint {
    const pressure = PainterBrush.enablePressure ? point.pressure : 0
    const pointerType = point.pointerType ?? 'pen'
    return {
      ...point,
      pressure,
      hasPressure: this.hasPressure(pressure, pointerType) && point.hasPressure !== false,
      pointerType,
    }
  }

  private readonly handleAnimationFrame = (now: number) => {
    this.animationFrameId = null

    const layerId = this.strokeLayerId
    if (this.dragging && layerId && isTickableBrushEngine(this.engine)) {
      const dabs = this.engine.tick(now)
      if (dabs.length > 0)
        this.painter.strokeRecording.recordTick(now)
      this.paintDabs(layerId, dabs)
    }

    if (this.dragging)
      this.startTicker()
  }
}

export function createBrush(painter: Painter) {
  return new PainterBrush(painter)
}

function getPointerId(event: PIXI.FederatedPointerEvent): number {
  return event.pointerId ?? 1
}

function getPointerType(event: PIXI.FederatedPointerEvent): string {
  return event.pointerType ?? 'pen'
}

function normalizeStabilizerStrength(strength: number): number {
  return Number.isFinite(strength) ? Math.max(0, Math.round(strength)) : 0
}

function rgbaToHex(color: RGBA): string {
  const r = toHexByte(color.r)
  const g = toHexByte(color.g)
  const b = toHexByte(color.b)
  return `#${r}${g}${b}`
}

function toHexByte(value: number): string {
  return Math.round(Math.max(0, Math.min(1, value)) * 255)
    .toString(16)
    .padStart(2, '0')
}
