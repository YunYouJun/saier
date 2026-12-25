import type { BrushInputPoint, PointerEventLike } from '@saier/core'
import type { Painter } from '../painter'
import { PointerSampler } from '@saier/core'
import { TouchGestureRouter } from '@saier/pixi'

export type PainterPointerSource = 'dom' | 'pixi'
export type PainterWheelMode = 'figma' | 'zoom'

export interface PainterInputOptions {
  pointerSource?: PainterPointerSource
  /**
   * Wheel / trackpad navigation mode.
   * Defaults to `zoom`, which is usually better for painting workflows.
   * `figma`: plain wheel pans; modified wheel or trackpad pinch zooms.
   * `zoom`: every wheel event zooms, matching the previous behavior.
   */
  wheelMode?: PainterWheelMode
  /**
   * Pinch zoom gain for two-finger touch gestures.
   * `1` is physical one-to-one scaling; values above `1` zoom faster.
   */
  pinchZoomSensitivity?: number
  /**
   * Enable strictly isolated 1-frame transient stroke prediction overlay
   * (`getPredictedEvents()` preferred, damped local extrapolation fallback).
   * Defaults to `true`.
   */
  prediction?: boolean
  diagnostics?: boolean
}

export interface PainterInputSnapshot {
  source: PainterPointerSource
  eventType: 'pointerdown' | 'pointermove' | 'pointerup' | 'pointercancel'
  pointerId: number
  pointerType: string
  pressure: number
  hasPressure: boolean
  tiltX?: number
  tiltY?: number
  twist?: number
  coalescedCount: number
  sampleCount: number
  isDrawing: boolean
  time: number
}

interface DocumentStrokeTarget {
  beginDocumentStroke: (point: BrushInputPoint, pointerId: number) => boolean
  moveDocumentStroke: (point: BrushInputPoint, pointerId: number) => void
  updatePredictedPoints?: (points: BrushInputPoint[], pointerId: number) => void
  endDocumentStroke: (pointerId: number, finalPoint?: BrushInputPoint) => void
  cancelStroke: () => void
}

interface SampledPointerEvent {
  points: BrushInputPoint[]
  coalescedCount: number
}

export class PainterPointerInput {
  private readonly painter: Painter
  private readonly canvas: HTMLCanvasElement
  private readonly diagnostics: boolean
  private readonly sampler: PointerSampler
  private readonly touchGestureRouter: TouchGestureRouter
  private activePointerId: number | null = null
  private activeStrokeTarget: DocumentStrokeTarget | null = null
  private currentRouterEvent: PointerEvent | null = null
  private previousTouchAction = ''
  private listening = false
  private usedRawUpdate = false
  private lastRawTimeStamp = -Infinity
  private lastStrokePoint: { x: number, y: number } | null = null
  private cachedCanvasRect: DOMRect | null = null
  private readonly invalidateCanvasRect = (): void => {
    this.cachedCanvasRect = null
  }

  constructor(options: {
    painter: Painter
    diagnostics: boolean
  }) {
    this.painter = options.painter
    this.canvas = options.painter.app.canvas
    this.diagnostics = options.diagnostics
    this.sampler = new PointerSampler({
      viewport: {
        toDocument: point => this.toDocument(point.x, point.y),
      },
    })
    this.touchGestureRouter = new TouchGestureRouter({
      viewport: {
        panBy: (dx, dy) => this.painter.panViewportBy(dx, dy),
        zoomAt: (point, scaleFactor) => this.painter.zoomViewportAt(point, scaleFactor),
      },
      pinchZoomSensitivity: options.painter.options.input?.pinchZoomSensitivity,
      onStrokeStart: () => this.withCurrentEvent(event => this.beginStroke(event)),
      onStrokeMove: () => this.withCurrentEvent(event => this.moveStroke(event)),
      onStrokeEnd: () => this.withCurrentEvent(event => this.endStroke(event)),
      onStrokeCancel: () => this.withCurrentEvent(event => this.cancelStroke(event)),
    })
  }

  start(): void {
    if (this.listening)
      return

    this.previousTouchAction = this.canvas.style.touchAction
    this.canvas.style.touchAction = 'none'
    this.canvas.addEventListener('pointerdown', this.handlePointerDown)
    this.canvas.addEventListener('pointerrawupdate' as keyof HTMLElementEventMap, this.handlePointerRawUpdate as EventListener)
    this.canvas.addEventListener('pointermove', this.handlePointerMove)
    this.canvas.addEventListener('pointerup', this.handlePointerUp)
    this.canvas.addEventListener('pointercancel', this.handlePointerCancel)
    window.addEventListener('resize', this.invalidateCanvasRect, { passive: true })
    window.addEventListener('scroll', this.invalidateCanvasRect, { capture: true, passive: true })
    this.listening = true
  }

  destroy(): void {
    if (!this.listening)
      return

    this.cancelActiveStroke()
    this.cachedCanvasRect = null
    this.canvas.style.touchAction = this.previousTouchAction
    this.canvas.removeEventListener('pointerdown', this.handlePointerDown)
    this.canvas.removeEventListener('pointerrawupdate' as keyof HTMLElementEventMap, this.handlePointerRawUpdate as EventListener)
    this.canvas.removeEventListener('pointermove', this.handlePointerMove)
    this.canvas.removeEventListener('pointerup', this.handlePointerUp)
    this.canvas.removeEventListener('pointercancel', this.handlePointerCancel)
    window.removeEventListener('resize', this.invalidateCanvasRect)
    window.removeEventListener('scroll', this.invalidateCanvasRect, true)
    this.listening = false
  }

  get activeTouchCount(): number {
    return this.touchGestureRouter.activeTouchCount
  }

  get isTouchGestureActive(): boolean {
    return this.touchGestureRouter.isGestureActive
  }

  private readonly handlePointerDown = (event: PointerEvent): void => {
    event.preventDefault()
    if (event.pointerType === 'mouse' && event.button !== 0)
      return
    if (this.painter.board.canPan() || this.painter.board.isPanning())
      return
    this.cachedCanvasRect = this.canvas.getBoundingClientRect()
    this.capturePointer(event)
    this.routePointerEvent(event, 'pointerDown')
  }

  private readonly handlePointerRawUpdate = (event: PointerEvent): void => {
    if (
      this.activePointerId !== event.pointerId
      || !this.activeStrokeTarget
      || this.touchGestureRouter.isGestureActive
    ) {
      return
    }

    const sampled = this.sample(event)
    let dispatched = false
    for (const point of sampled.points) {
      if (isStaleOrDuplicateSample(point, this.lastRawTimeStamp, this.lastStrokePoint))
        continue
      this.activeStrokeTarget.moveDocumentStroke(point, event.pointerId)
      this.lastRawTimeStamp = point.time
      this.lastStrokePoint = { x: point.x, y: point.y }
      dispatched = true
    }
    if (dispatched) {
      this.usedRawUpdate = true
      this.dispatchPrediction(event, this.activeStrokeTarget!)
    }
  }

  private readonly handlePointerMove = (event: PointerEvent): void => {
    event.preventDefault()
    this.routePointerEvent(event, 'pointerMove')
  }

  private readonly handlePointerUp = (event: PointerEvent): void => {
    event.preventDefault()
    this.routePointerEvent(event, 'pointerUp')
    this.releasePointer(event)
    this.cachedCanvasRect = null
  }

  private readonly handlePointerCancel = (event: PointerEvent): void => {
    event.preventDefault()
    this.routePointerEvent(event, 'pointerCancel')
    this.releasePointer(event)
    this.cachedCanvasRect = null
  }

  private routePointerEvent(
    event: PointerEvent,
    method: 'pointerDown' | 'pointerMove' | 'pointerUp' | 'pointerCancel',
  ): void {
    this.currentRouterEvent = event
    try {
      this.touchGestureRouter[method](this.toGestureEvent(event))
    }
    finally {
      this.currentRouterEvent = null
    }
  }

  private beginStroke(event: PointerEvent): void {
    this.usedRawUpdate = false
    this.lastRawTimeStamp = -Infinity
    this.lastStrokePoint = null

    const sampled = this.sample(event)
    const target = this.getStrokeTarget()
    if (!target || sampled.points.length === 0) {
      this.emitSnapshot(event, sampled, false)
      return
    }

    const [first, ...rest] = sampled.points
    const started = target.beginDocumentStroke(first!, event.pointerId)
    if (!started) {
      this.emitSnapshot(event, sampled, false)
      return
    }

    this.activePointerId = event.pointerId
    this.activeStrokeTarget = target
    this.lastStrokePoint = { x: first!.x, y: first!.y }
    for (const point of rest) {
      target.moveDocumentStroke(point, event.pointerId)
      this.lastStrokePoint = { x: point.x, y: point.y }
    }
    this.emitSnapshot(event, sampled, true)
  }

  private moveStroke(event: PointerEvent): void {
    const sampled = this.sample(event)
    const canDraw = this.activePointerId === event.pointerId && this.activeStrokeTarget !== null
    if (canDraw) {
      for (const point of sampled.points) {
        if (this.usedRawUpdate && isStaleOrDuplicateSample(point, this.lastRawTimeStamp, this.lastStrokePoint))
          continue
        this.activeStrokeTarget!.moveDocumentStroke(point, event.pointerId)
        this.lastStrokePoint = { x: point.x, y: point.y }
      }
      this.dispatchPrediction(event, this.activeStrokeTarget!)
    }

    this.emitSnapshot(event, sampled, canDraw)
  }

  private endStroke(event: PointerEvent): void {
    const sampled = this.sample(event)
    const target = this.activePointerId === event.pointerId
      ? this.activeStrokeTarget
      : null

    const tailPoint = sampled.points.at(-1)
    const finalPoint = tailPoint && !isSamePosition(tailPoint, this.lastStrokePoint, 1e-3)
      ? tailPoint
      : undefined

    if (target)
      target.endDocumentStroke(event.pointerId, finalPoint)
    this.activePointerId = null
    this.activeStrokeTarget = null
    this.usedRawUpdate = false
    this.lastRawTimeStamp = -Infinity
    this.lastStrokePoint = null
    this.emitSnapshot(event, sampled, false)
  }

  private cancelStroke(event: PointerEvent): void {
    const sampled = this.sample(event)
    this.cancelActiveStroke()
    this.emitSnapshot(event, sampled, false)
  }

  private cancelActiveStroke(): void {
    this.activeStrokeTarget?.cancelStroke()
    this.activePointerId = null
    this.activeStrokeTarget = null
    this.usedRawUpdate = false
    this.lastRawTimeStamp = -Infinity
    this.lastStrokePoint = null
  }

  private dispatchPrediction(event: PointerEvent, target: DocumentStrokeTarget): void {
    if (!target.updatePredictedPoints)
      return
    const predictedEvents = getPredictedEvents(event)
    if (predictedEvents.length === 0) {
      target.updatePredictedPoints([], event.pointerId)
      return
    }
    const predicted = this.sampler.samplePredicted(toPointerEventLike(event, [], predictedEvents))
    target.updatePredictedPoints(predicted, event.pointerId)
  }

  private sample(event: PointerEvent): SampledPointerEvent {
    const coalesced = getCoalescedEvents(event)
    const eventLike = toPointerEventLike(event, coalesced)
    return {
      points: this.sampler.sample(eventLike),
      coalescedCount: coalesced.length,
    }
  }

  private emitSnapshot(
    event: PointerEvent,
    sampled: SampledPointerEvent,
    isDrawing: boolean,
  ): void {
    if (!this.diagnostics)
      return

    const point = sampled.points.at(-1)
    const pointerType = point?.pointerType ?? event.pointerType ?? 'mouse'
    const pressure = point?.pressure ?? clampPressure(event.pressure)
    const snapshot: PainterInputSnapshot = {
      source: 'dom',
      eventType: event.type as PainterInputSnapshot['eventType'],
      pointerId: event.pointerId,
      pointerType,
      pressure,
      hasPressure: point?.hasPressure ?? (pointerType !== 'mouse' && pressure > 0),
      tiltX: point?.tiltX ?? event.tiltX,
      tiltY: point?.tiltY ?? event.tiltY,
      twist: point?.twist ?? event.twist,
      coalescedCount: sampled.coalescedCount,
      sampleCount: sampled.points.length,
      isDrawing,
      time: point?.time ?? event.timeStamp,
    }
    this.painter.emitter.emit('input:pointer', snapshot)
  }

  private getStrokeTarget(): DocumentStrokeTarget | null {
    if (this.painter.tool === 'brush')
      return this.painter.brush
    if (this.painter.tool === 'eraser')
      return this.painter.eraser
    return null
  }

  private toDocument(clientX: number, clientY: number): { x: number, y: number } {
    const point = this.toCanvasPoint(clientX, clientY)
    const board = this.painter.board.container
    return {
      x: (point.x - board.position.x) / board.scale.x + this.painter.surface.width / 2,
      y: (point.y - board.position.y) / board.scale.y + this.painter.surface.height / 2,
    }
  }

  private toGestureEvent(event: PointerEvent): {
    pointerId: number
    pointerType: string
    clientX: number
    clientY: number
  } {
    const point = this.toCanvasPoint(event.clientX, event.clientY)
    return {
      pointerId: event.pointerId,
      pointerType: event.pointerType,
      clientX: point.x,
      clientY: point.y,
    }
  }

  private toCanvasPoint(clientX: number, clientY: number): { x: number, y: number } {
    const rect = this.cachedCanvasRect ?? this.canvas.getBoundingClientRect()
    const scaleX = rect.width > 0 ? this.painter.app.screen.width / rect.width : 1
    const scaleY = rect.height > 0 ? this.painter.app.screen.height / rect.height : 1
    return {
      x: (clientX - rect.left) * scaleX,
      y: (clientY - rect.top) * scaleY,
    }
  }

  private withCurrentEvent(callback: (event: PointerEvent) => void): void {
    if (this.currentRouterEvent)
      callback(this.currentRouterEvent)
  }

  private capturePointer(event: PointerEvent): void {
    try {
      this.canvas.setPointerCapture?.(event.pointerId)
    }
    catch {
      // Synthetic browser tests may not register an active pointer capture.
    }
  }

  private releasePointer(event: PointerEvent): void {
    try {
      this.canvas.releasePointerCapture?.(event.pointerId)
    }
    catch {
      // Matching capture can be absent for synthetic or canceled events.
    }
  }
}

function getCoalescedEvents(event: PointerEvent): PointerEvent[] {
  if (
    (event.type !== 'pointermove' && event.type !== 'pointerrawupdate')
    || typeof event.getCoalescedEvents !== 'function'
  ) {
    return []
  }

  return event.getCoalescedEvents()
}

function getPredictedEvents(event: PointerEvent): PointerEvent[] {
  if (
    (event.type !== 'pointermove' && event.type !== 'pointerrawupdate')
    || typeof event.getPredictedEvents !== 'function'
  ) {
    return []
  }

  return event.getPredictedEvents()
}

function isSamePosition(
  a: { x: number, y: number },
  b: { x: number, y: number } | null,
  tolerance = 1e-4,
): boolean {
  if (!b)
    return false
  return Math.hypot(a.x - b.x, a.y - b.y) <= tolerance
}

function isStaleOrDuplicateSample(
  point: BrushInputPoint,
  lastTime: number,
  lastPos: { x: number, y: number } | null,
): boolean {
  if (point.time < lastTime)
    return true
  if (point.time === lastTime)
    return isSamePosition(point, lastPos)
  return false
}

function toPointerEventLike(
  event: PointerEvent,
  coalesced: PointerEvent[],
  predicted: PointerEvent[] = [],
): PointerEventLike {
  const base: PointerEventLike = {
    type: event.type,
    clientX: event.clientX,
    clientY: event.clientY,
    pressure: event.pressure,
    pointerType: event.pointerType,
    tiltX: event.tiltX,
    tiltY: event.tiltY,
    twist: event.twist,
    timeStamp: event.timeStamp,
  }
  if (coalesced.length > 0)
    base.getCoalescedEvents = () => coalesced.map(item => toPointerEventLike(item, []))
  if (predicted.length > 0)
    base.getPredictedEvents = () => predicted.map(item => toPointerEventLike(item, []))
  return base
}

function clampPressure(pressure: number): number {
  if (pressure < 0)
    return 0
  if (pressure > 1)
    return 1
  return pressure
}
