import type { SaierStrokeCommit, SaierTrajectoryDocument } from '@saier/core'
import type { Painter } from 'saier'
import type { ComputedRef, ShallowRef } from 'vue'
import type { SiteNoticeItem } from './useSiteNotices'
import type { SitePlatformAdapter } from '~/types/platform-adapter'
import { parseSaierTrajectoryJson, SAIER_TRAJECTORY_FILE_EXT } from '@saier/core'
import { computed, onBeforeUnmount, onMounted, shallowRef } from 'vue'
import { projectFileName } from './useSiteProjectDrafts'
import { useStrokeReplayPreview } from './useStrokeReplayPreview'

export interface UseSiteStrokeReplayOptions {
  painter: ShallowRef<Painter | undefined>
  activeLayerId: ComputedRef<string | null>
  strokeReplayCanvas: Readonly<ShallowRef<HTMLCanvasElement | null>>
  platformAdapter: SitePlatformAdapter
  canHandleDrop: () => boolean
  labels: () => {
    exportFailed: string
    importFailed: string
    invalidLog: string
    imported: string
    skippedOpsSuffix: string
    appliedToCanvas: string
    play: string
  }
  showNotice: (type: SiteNoticeItem['type'], title: string, message?: string) => void
  errorMessage: (error: unknown) => string | undefined
}

function clampInteger(value: number, min: number, max: number): number {
  if (!Number.isFinite(value))
    return min
  return Math.max(min, Math.min(max, Math.round(value)))
}

function safeFileName(name: string): string {
  return name
    .trim()
    .replace(/[^\w.-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    || 'saier'
}

export function useSiteStrokeReplay(options: UseSiteStrokeReplayOptions) {
  const playing = shallowRef(false)
  const position = shallowRef(0)
  const speed = shallowRef(1)
  const count = shallowRef(0)
  const enabled = shallowRef(false)
  const canReplay = computed(() => Boolean(options.painter.value) && count.value > 0)

  const {
    captureBase,
    clearBase,
    close: closePreview,
    hasBase,
    playStroke,
    previewing,
    showAt,
  } = useStrokeReplayPreview({ canvas: options.strokeReplayCanvas })

  let removeListeners: (() => void) | undefined
  let abortController: AbortController | undefined
  let replayTimer: ReturnType<typeof setTimeout> | undefined

  function getReplayableStrokes(current: Painter): SaierStrokeCommit[] {
    const documentId = current.getActiveDocumentId()
    return current.strokeRecording.getStrokes()
      .filter(stroke => stroke.documentId === documentId && Boolean(current.document.getLayer(stroke.layerId)))
  }

  function stop(): void {
    playing.value = false
    abortController?.abort()
    abortController = undefined
    if (replayTimer !== undefined) {
      clearTimeout(replayTimer)
      replayTimer = undefined
    }
  }

  function syncState(current = options.painter.value): void {
    if (!current) {
      enabled.value = false
      count.value = 0
      return
    }
    enabled.value = current.strokeRecording.isEnabled()
    count.value = getReplayableStrokes(current).length
    if (position.value > count.value)
      position.value = count.value
    if (position.value >= count.value)
      stop()
  }

  function bind(current: Painter | undefined): void {
    removeListeners?.()
    removeListeners = undefined
    syncState(current)
    if (!current)
      return

    const sync = () => syncState(current)
    const syncActiveDocument = () => {
      stop()
      closePreview()
      position.value = 0
      if (current.strokeRecording.isEnabled() && !hasBase(current))
        captureBase(current)
      sync()
    }
    const removeStrokeCommitted = current.onStrokeCommitted(sync, { detail: 'summary' })
    current.emitter.on('documents:change', sync)
    current.emitter.on('active-document:change', syncActiveDocument)
    current.controller.on('layers:change', sync)
    removeListeners = () => {
      removeStrokeCommitted()
      current.emitter.off('documents:change', sync)
      current.emitter.off('active-document:change', syncActiveDocument)
      current.controller.off('layers:change', sync)
    }
  }

  function toggle(): void {
    const current = options.painter.value
    if (!current)
      return
    const nextEnabled = !current.strokeRecording.isEnabled()
    if (nextEnabled && !hasBase(current)) {
      captureBase(current)
      position.value = 0
    }
    current.strokeRecording.setEnabled(nextEnabled)
    syncState(current)
  }

  function clear(): void {
    const current = options.painter.value
    if (!current)
      return
    stop()
    current.strokeRecording.clear()
    clearBase(current)
    position.value = 0
    syncState(current)
  }

  async function seek(nextPosition: number): Promise<void> {
    stop()
    position.value = clampInteger(nextPosition, 0, count.value)
    const current = options.painter.value
    if (!current || count.value === 0)
      return
    try {
      await showAt(current, getReplayableStrokes(current), position.value)
    }
    catch (error) {
      console.error('Failed to seek stroke replay preview.', error)
      closePreview()
      options.showNotice('error', options.labels().play, options.errorMessage(error))
    }
  }

  async function stepForward(): Promise<boolean> {
    const current = options.painter.value
    if (!current)
      return false
    const strokes = getReplayableStrokes(current)
    const stroke = strokes[position.value]
    if (!stroke)
      return false
    if (!previewing.value)
      await showAt(current, strokes, position.value)

    const controller = new AbortController()
    abortController = controller
    try {
      await playStroke(stroke, speed.value, controller.signal)
      position.value += 1
      syncState(current)
      return true
    }
    catch (error) {
      if (error instanceof Error && error.name === 'AbortError')
        return false
      console.error('Failed to replay recorded stroke.', error)
      stop()
      options.showNotice('error', options.labels().play, options.errorMessage(error))
      return false
    }
    finally {
      if (abortController === controller)
        abortController = undefined
    }
  }

  function scheduleTick(delay: number): void {
    if (replayTimer !== undefined)
      clearTimeout(replayTimer)
    replayTimer = setTimeout(() => {
      replayTimer = undefined
      void (async () => {
        if (!playing.value)
          return
        const replayed = await stepForward()
        if (!replayed || position.value >= count.value) {
          stop()
          return
        }
        scheduleTick(0)
      })()
    }, delay)
  }

  async function start(): Promise<void> {
    if (playing.value || position.value >= count.value)
      return
    const current = options.painter.value
    if (!current)
      return
    try {
      stop()
      await showAt(current, getReplayableStrokes(current), position.value)
      playing.value = true
      scheduleTick(0)
    }
    catch (error) {
      console.error('Failed to prepare stroke replay preview.', error)
      stop()
      options.showNotice('error', options.labels().play, options.errorMessage(error))
    }
  }

  async function replayLast(): Promise<void> {
    const current = options.painter.value
    if (!current)
      return
    const strokes = getReplayableStrokes(current)
    if (strokes.length === 0)
      return
    await seek(strokes.length - 1)
    await start()
  }

  function setSpeed(nextSpeed: number): void {
    speed.value = Math.max(0.25, Math.min(4, Math.round(nextSpeed * 4) / 4))
  }

  async function exportLog(): Promise<void> {
    const current = options.painter.value
    if (!current)
      return
    try {
      const project = current.exportProject()
      const trajectory = current.strokeRecording.exportTrajectory({
        documentId: current.getActiveDocumentId(),
        canvas: { width: project.width, height: project.height },
        layers: project.layers.map((layer, index) => ({
          id: layer.id,
          name: layer.label,
          z: index,
          visible: layer.visible,
          opacity: layer.opacity,
          blendMode: layer.blendMode,
          lockAlpha: layer.lockAlpha,
          clippingMask: layer.clip,
        })),
      })
      await options.platformAdapter.saveText(JSON.stringify(trajectory, null, 2), {
        suggestedName: `${safeFileName(projectFileName(project))}${SAIER_TRAJECTORY_FILE_EXT}`,
        type: 'application/json',
      })
    }
    catch (error) {
      console.error('Failed to export Saier trajectory JSON.', error)
      options.showNotice('error', options.labels().exportFailed, options.errorMessage(error))
    }
  }

  async function importTrajectoryFile(file: { text: () => Promise<string> }): Promise<void> {
    const current = options.painter.value
    const layerId = options.activeLayerId.value
    if (!current || !layerId)
      return
    const labels = options.labels()
    let trajectory: SaierTrajectoryDocument
    try {
      trajectory = parseSaierTrajectoryJson(await file.text())
    }
    catch (error) {
      console.error('Failed to parse Saier trajectory JSON.', error)
      options.showNotice('error', labels.importFailed, labels.invalidLog)
      return
    }
    try {
      stop()
      captureBase(current)
      const { importedStrokes, skippedOperations } = current.strokeRecording.importTrajectory(trajectory, {
        documentId: current.getActiveDocumentId(),
        layerIdFallback: current.resolvePaintLayerId(layerId),
        replace: true,
      })
      position.value = 0
      syncState(current)
      const detail = skippedOperations > 0
        ? `${importedStrokes} (${skippedOperations} ${labels.skippedOpsSuffix})`
        : String(importedStrokes)
      options.showNotice('info', labels.imported, detail)
      if (importedStrokes > 0) {
        await seek(0)
        await start()
      }
    }
    catch (error) {
      console.error('Failed to import Saier trajectory JSON.', error)
      options.showNotice('error', labels.importFailed, options.errorMessage(error))
    }
  }

  async function importLog(): Promise<void> {
    if (!options.painter.value || !options.activeLayerId.value)
      return
    const file = await options.platformAdapter.openFile({
      accept: '.saier.trajectory.json,.json,application/json',
    })
    if (file)
      await importTrajectoryFile(file)
  }

  function applyToCanvas(): void {
    const current = options.painter.value
    if (!current)
      return
    const strokes = getReplayableStrokes(current)
    if (strokes.length === 0)
      return
    try {
      stop()
      closePreview()
      current.strokeRecording.redrawToCanvas(strokes, { recordHistory: true })
      captureBase(current)
      position.value = strokes.length
      syncState(current)
      options.showNotice('info', options.labels().appliedToCanvas, String(strokes.length))
    }
    catch (error) {
      console.error('Failed to redraw trajectory onto canvas.', error)
      options.showNotice('error', options.labels().importFailed, options.errorMessage(error))
    }
  }

  function onDragOver(event: DragEvent): void {
    if (!options.canHandleDrop())
      return
    const items = event.dataTransfer?.items
    if (!items || items.length === 0)
      return
    for (const item of items) {
      if (item.kind === 'file') {
        event.preventDefault()
        return
      }
    }
  }

  function onDrop(event: DragEvent): void {
    if (!options.canHandleDrop())
      return
    const file = event.dataTransfer?.files?.[0]
    if (!file || !file.name.toLowerCase().endsWith(SAIER_TRAJECTORY_FILE_EXT))
      return
    event.preventDefault()
    void importTrajectoryFile(file)
  }

  onMounted(() => {
    window.addEventListener('dragover', onDragOver)
    window.addEventListener('drop', onDrop)
  })

  onBeforeUnmount(() => {
    window.removeEventListener('dragover', onDragOver)
    window.removeEventListener('drop', onDrop)
    removeListeners?.()
    removeListeners = undefined
    stop()
  })

  return {
    applyToCanvas,
    bind,
    canReplay,
    clear,
    closePreview,
    count,
    enabled,
    exportLog,
    importLog,
    playing,
    position,
    previewing,
    replayLast,
    seek,
    setSpeed,
    speed,
    start,
    stepForward,
    stop,
    toggle,
  }
}
