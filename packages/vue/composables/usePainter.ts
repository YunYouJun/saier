import type {
  BlendMode,
  CreateLayerGroupOptions,
  CreateLayerOptions,
  LayerNodeMoveTarget,
  PainterControllerState,
  PainterLayerNodeState,
  PainterLayerState,
  PainterMemorySnapshot,
  PrintTemplateSpec,
  RasterizerKernel,
} from '@saier/core'
import type {
  CreatePainterDocumentOptions,
  Painter,
  PainterDocumentState,
  PainterInputSnapshot,
  PainterOptions,
  PainterViewportSnapshot,
} from 'saier'
import type { ComputedRef, Ref, ShallowRef } from 'vue'
import { createPainter } from 'saier'
import { computed, onBeforeUnmount, onMounted, ref, shallowRef } from 'vue'

type MaybeFactory<T> = T | (() => T)
export type PainterPaintTarget = Painter['paintTarget']

export interface UsePainterOptions extends Omit<PainterOptions, 'boardSize' | 'pixiOptions' | 'size' | 'view'> {
  boardSize?: MaybeFactory<PainterOptions['boardSize']>
  pixiOptions?: MaybeFactory<PainterOptions['pixiOptions']>
  size?: MaybeFactory<PainterOptions['size']>
  /** Optional async rasterizer kernel loader (e.g. `loadWasmRasterizerKernel`); disposed on unmount. */
  loadRasterizerKernel?: () => Promise<RasterizerKernel>
  afterInit?: (painter: Painter) => Promise<void> | void
}

export interface UsePainterReturn {
  canvas: Ref<HTMLCanvasElement | undefined>
  painter: ShallowRef<Painter | undefined>
  state: ShallowRef<PainterControllerState | undefined>
  memory: ShallowRef<PainterMemorySnapshot | undefined>
  input: ShallowRef<PainterInputSnapshot | undefined>
  documents: ShallowRef<PainterDocumentState[]>
  activeDocumentId: ComputedRef<string | null>
  activePrintTemplate: ComputedRef<PrintTemplateSpec | null>
  activeTransparentBackground: ComputedRef<boolean>
  layers: ComputedRef<PainterLayerState[]>
  layerTree: ComputedRef<PainterLayerNodeState[]>
  activeLayerId: ComputedRef<string | null>
  layerThumbnails: ShallowRef<Record<string, string>>
  layerMaskThumbnails: ShallowRef<Record<string, string>>
  navigatorThumbnail: ShallowRef<string>
  paintTarget: ShallowRef<PainterPaintTarget>
  viewport: ShallowRef<PainterViewportSnapshot | undefined>
  layerActions: {
    add: (options?: CreateLayerOptions) => void
    addGroup: (options?: CreateLayerGroupOptions) => void
    remove: (id: string) => void
    move: (id: string, toIndex: number) => void
    moveNode: (id: string, target: LayerNodeMoveTarget) => void
    ungroup: (id: string) => void
    setActive: (id: string) => void
    setVisible: (id: string, visible: boolean) => void
    setOpacity: (id: string, opacity: number) => void
    setBlendMode: (id: string, blendMode: BlendMode) => void
    setLabel: (id: string, label: string) => void
    setLockAlpha: (id: string, lockAlpha: boolean) => void
    setClip: (id: string, clip: boolean) => void
    addMask: (id: string) => void
    removeMask: (id: string) => void
    setMaskEnabled: (id: string, enabled: boolean) => void
    setPaintTarget: (target: PainterPaintTarget) => void
    setGroupCollapsed: (id: string, collapsed: boolean) => void
  }
  documentActions: {
    create: (options: CreatePainterDocumentOptions) => void
    switch: (id: string) => void
    close: (id: string) => void
    rename: (id: string, name: string) => void
    setPrintTemplate: (template: PrintTemplateSpec | null, id?: string) => void
    updatePrintTemplateDisplay: (patch: Partial<Pick<PrintTemplateSpec, 'visible' | 'show_trim_mask' | 'mask_opacity'>>, id?: string) => void
    setTransparentBackground: (transparent: boolean, id?: string) => void
  }
  refreshLayerThumbnails: (layerIds?: readonly string[]) => Promise<void>
  refreshNavigatorThumbnail: () => Promise<void>
  refreshMemory: () => Promise<void>
  navigatorActions: {
    refreshThumbnail: () => Promise<void>
    reset: () => void
    setCenter: (point: { x: number, y: number }) => void
  }
}

export function usePainter(options: UsePainterOptions = {}): UsePainterReturn {
  const canvas = ref<HTMLCanvasElement>()
  const painter = shallowRef<Painter>()
  const state = shallowRef<PainterControllerState>()
  const memory = shallowRef<PainterMemorySnapshot>()
  const input = shallowRef<PainterInputSnapshot>()
  const documents = shallowRef<PainterDocumentState[]>([])
  const layerThumbnails = shallowRef<Record<string, string>>({})
  const layerMaskThumbnails = shallowRef<Record<string, string>>({})
  const navigatorThumbnail = shallowRef('')
  const paintTarget = shallowRef<PainterPaintTarget>('content')
  const viewport = shallowRef<PainterViewportSnapshot>()

  const layers = computed(() => state.value?.layers ?? [])
  const layerTree = computed(() => state.value?.layerTree ?? [])
  const activeLayerId = computed(() => state.value?.activeLayerId ?? null)
  const activeDocumentId = computed(() => documents.value.find(document => document.active)?.id ?? null)
  const activePrintTemplate = computed(() => documents.value.find(document => document.active)?.printTemplate ?? null)
  const activeTransparentBackground = computed(() => documents.value.find(document => document.active)?.transparentBackground ?? false)

  let removeControllerListeners: (() => void) | undefined
  let removePainterListeners: (() => void) | undefined
  let resizeObserver: ResizeObserver | undefined
  let thumbnailRun = 0
  let pendingThumbnailIds: Set<string> | 'all' | null = null
  let thumbnailRafId: number | undefined
  let navigatorThumbnailRun = 0
  let navigatorThumbnailTimer: ReturnType<typeof setTimeout> | undefined
  let memoryRun = 0
  let memoryRefreshTimer: ReturnType<typeof setTimeout> | undefined
  let viewportRafId: number | undefined
  let pendingViewportSnapshot: PainterViewportSnapshot | undefined
  let inputRafId: number | undefined
  let pendingInputSnapshot: PainterInputSnapshot | undefined
  let unmounted = false
  let ownedRasterizerKernel: RasterizerKernel | undefined

  function syncState(p: Painter): void {
    state.value = p.controller.getState()
    normalizePaintTarget(p)
  }

  function syncDocuments(p: Painter): void {
    documents.value = p.getDocuments()
  }

  function syncViewport(p: Painter, snapshot?: PainterViewportSnapshot): void {
    viewport.value = snapshot ?? p.getViewportSnapshot()
  }

  async function refreshLayerThumbnails(layerIds?: readonly string[]): Promise<void> {
    const p = painter.value
    const currentLayers = state.value?.layers ?? []
    if (!p || currentLayers.length === 0) {
      layerThumbnails.value = {}
      layerMaskThumbnails.value = {}
      return
    }

    const filterIds = layerIds ? new Set(layerIds) : null
    const run = ++thumbnailRun
    const next: Record<string, string> = {}
    const nextMasks: Record<string, string> = {}
    const existingThumbs = layerThumbnails.value
    const existingMasks = layerMaskThumbnails.value
    const tasks: Promise<void>[] = []

    for (const layer of currentLayers) {
      const shouldUpdateLayer = !filterIds
        || filterIds.has(layer.id)
        || !(layer.id in existingThumbs)
      if (shouldUpdateLayer) {
        tasks.push((async () => {
          try {
            next[layer.id] = await p.extractLayerThumbnail(layer.id, 40)
          }
          catch {
            next[layer.id] = existingThumbs[layer.id] ?? ''
          }
        })())
      }
      else {
        next[layer.id] = existingThumbs[layer.id] ?? ''
      }

      if (!layer.mask)
        continue

      const maskId = layer.mask.id
      const shouldUpdateMask = !filterIds
        || filterIds.has(maskId)
        || !(maskId in existingMasks)
      if (shouldUpdateMask) {
        tasks.push((async () => {
          try {
            nextMasks[maskId] = await p.extractLayerThumbnail(maskId, 40)
          }
          catch {
            nextMasks[maskId] = existingMasks[maskId] ?? ''
          }
        })())
      }
      else {
        nextMasks[maskId] = existingMasks[maskId] ?? ''
      }
    }

    await Promise.all(tasks)

    if (run === thumbnailRun || filterIds) {
      if (run === thumbnailRun) {
        layerThumbnails.value = next
        layerMaskThumbnails.value = nextMasks
      }
      else {
        const mergedThumbs = { ...layerThumbnails.value }
        const mergedMasks = { ...layerMaskThumbnails.value }
        for (const id of filterIds!) {
          if (id in next)
            mergedThumbs[id] = next[id]!
          if (id in nextMasks)
            mergedMasks[id] = nextMasks[id]!
        }
        layerThumbnails.value = mergedThumbs
        layerMaskThumbnails.value = mergedMasks
      }
    }
  }

  function scheduleLayerThumbnails(layerIds: readonly string[] | 'all'): void {
    if (layerIds === 'all') {
      pendingThumbnailIds = 'all'
    }
    else if (pendingThumbnailIds !== 'all') {
      pendingThumbnailIds ??= new Set()
      for (const id of layerIds)
        pendingThumbnailIds.add(id)
    }

    if (thumbnailRafId !== undefined)
      return

    if (typeof requestAnimationFrame === 'undefined') {
      const target = pendingThumbnailIds
      pendingThumbnailIds = null
      if (target)
        void refreshLayerThumbnails(target === 'all' ? undefined : [...target])
      return
    }

    thumbnailRafId = requestAnimationFrame(() => {
      thumbnailRafId = undefined
      const target = pendingThumbnailIds
      pendingThumbnailIds = null
      if (target)
        void refreshLayerThumbnails(target === 'all' ? undefined : [...target])
    })
  }

  function pruneStaleThumbnails(): void {
    const currentLayers = state.value?.layers ?? []
    const validLayerIds = new Set(currentLayers.map(layer => layer.id))
    const validMaskIds = new Set(
      currentLayers.filter(layer => layer.mask).map(layer => layer.mask!.id),
    )

    let changedThumbs = false
    const nextThumbs: Record<string, string> = {}
    for (const [id, value] of Object.entries(layerThumbnails.value)) {
      if (validLayerIds.has(id))
        nextThumbs[id] = value
      else
        changedThumbs = true
    }
    if (changedThumbs)
      layerThumbnails.value = nextThumbs

    let changedMasks = false
    const nextMasks: Record<string, string> = {}
    for (const [id, value] of Object.entries(layerMaskThumbnails.value)) {
      if (validMaskIds.has(id))
        nextMasks[id] = value
      else
        changedMasks = true
    }
    if (changedMasks)
      layerMaskThumbnails.value = nextMasks
  }

  async function refreshNavigatorThumbnail(): Promise<void> {
    const p = painter.value
    if (!p) {
      navigatorThumbnail.value = ''
      return
    }

    const run = ++navigatorThumbnailRun
    try {
      const next = await p.extractDocumentThumbnail(192)
      if (run === navigatorThumbnailRun)
        navigatorThumbnail.value = next
    }
    catch {
      if (run === navigatorThumbnailRun && !navigatorThumbnail.value)
        navigatorThumbnail.value = ''
    }
  }

  async function refreshMemory(): Promise<void> {
    const p = painter.value
    if (!p) {
      memory.value = undefined
      return
    }

    const run = ++memoryRun
    const next = await p.measureMemory()
    if (run === memoryRun)
      memory.value = next
  }

  function scheduleMemoryRefresh(delay = 400): void {
    if (memoryRefreshTimer !== undefined)
      clearTimeout(memoryRefreshTimer)

    memoryRefreshTimer = setTimeout(() => {
      memoryRefreshTimer = undefined
      const p = painter.value
      if (!p) {
        memory.value = undefined
        return
      }
      memory.value = p.getMemorySnapshot()
    }, delay)
  }

  function scheduleNavigatorThumbnailRefresh(delay = 160): void {
    if (navigatorThumbnailTimer !== undefined)
      clearTimeout(navigatorThumbnailTimer)

    navigatorThumbnailTimer = setTimeout(() => {
      navigatorThumbnailTimer = undefined
      void refreshNavigatorThumbnail()
    }, delay)
  }

  function bindController(p: Painter, updateLayers: () => void): void {
    const update = () => {
      syncState(p)
    }
    const updateHistory = () => {
      update()
      const activeId = state.value?.activeLayerId
      if (activeId) {
        const layer = state.value?.layers.find(item => item.id === activeId)
        const ids = layer?.mask?.enabled ? [activeId, layer.mask.id] : [activeId]
        scheduleLayerThumbnails(ids)
      }
      scheduleNavigatorThumbnailRefresh()
      scheduleMemoryRefresh()
    }

    removeControllerListeners?.()
    p.controller.on('tool:change', update)
    p.controller.on('brush:change', update)
    p.controller.on('history:change', updateHistory)
    p.controller.on('layers:change', updateLayers)

    removeControllerListeners = () => {
      p.controller.off('tool:change', update)
      p.controller.off('brush:change', update)
      p.controller.off('history:change', updateHistory)
      p.controller.off('layers:change', updateLayers)
    }
  }

  function bindPainter(p: Painter): void {
    const updateAfterStroke = () => {
      syncState(p)
      syncDocuments(p)
      scheduleMemoryRefresh()
      const activeId = state.value?.activeLayerId
      if (activeId)
        scheduleLayerThumbnails([p.resolvePaintLayerId(activeId)])
      scheduleNavigatorThumbnailRefresh()
    }
    const updateLayers = () => {
      syncState(p)
      syncDocuments(p)
      pruneStaleThumbnails()
      const missingIds: string[] = []
      for (const layer of state.value?.layers ?? []) {
        if (!(layer.id in layerThumbnails.value))
          missingIds.push(layer.id)
        if (layer.mask && !(layer.mask.id in layerMaskThumbnails.value))
          missingIds.push(layer.mask.id)
      }
      if (missingIds.length > 0)
        scheduleLayerThumbnails(missingIds)
      scheduleMemoryRefresh()
      scheduleNavigatorThumbnailRefresh()
    }
    const handleCanvasClear = () => {
      bindController(p, updateLayers)
      syncState(p)
      syncDocuments(p)
      layerThumbnails.value = {}
      layerMaskThumbnails.value = {}
      scheduleLayerThumbnails('all')
      scheduleMemoryRefresh()
      scheduleNavigatorThumbnailRefresh(0)
    }
    const updateInput = (snapshot: PainterInputSnapshot) => {
      if (typeof requestAnimationFrame === 'undefined') {
        input.value = snapshot
        return
      }
      pendingInputSnapshot = snapshot
      if (inputRafId !== undefined)
        return
      inputRafId = requestAnimationFrame(() => {
        inputRafId = undefined
        if (pendingInputSnapshot) {
          input.value = pendingInputSnapshot
          pendingInputSnapshot = undefined
        }
      })
    }
    const updateViewport = (snapshot: PainterViewportSnapshot) => {
      if (typeof requestAnimationFrame === 'undefined') {
        syncViewport(p, snapshot)
        return
      }
      pendingViewportSnapshot = snapshot
      if (viewportRafId !== undefined)
        return
      viewportRafId = requestAnimationFrame(() => {
        viewportRafId = undefined
        if (pendingViewportSnapshot) {
          syncViewport(p, pendingViewportSnapshot)
          pendingViewportSnapshot = undefined
        }
      })
    }
    const updateDocuments = () => {
      syncDocuments(p)
      syncState(p)
      syncViewport(p)
      layerThumbnails.value = {}
      layerMaskThumbnails.value = {}
      navigatorThumbnail.value = ''
      scheduleMemoryRefresh()
      scheduleLayerThumbnails('all')
      scheduleNavigatorThumbnailRefresh(0)
    }

    bindController(p, updateLayers)
    p.emitter.on('brush:up', updateAfterStroke)
    p.emitter.on('eraser:up', updateAfterStroke)
    p.emitter.on('canvas:clear', handleCanvasClear)
    p.emitter.on('input:pointer', updateInput)
    p.emitter.on('viewport:change', updateViewport)
    p.emitter.on('documents:change', updateDocuments)
    p.emitter.on('active-document:change', updateDocuments)

    removePainterListeners = () => {
      p.emitter.off('brush:up', updateAfterStroke)
      p.emitter.off('eraser:up', updateAfterStroke)
      p.emitter.off('canvas:clear', handleCanvasClear)
      p.emitter.off('input:pointer', updateInput)
      p.emitter.off('viewport:change', updateViewport)
      p.emitter.off('documents:change', updateDocuments)
      p.emitter.off('active-document:change', updateDocuments)
    }
  }

  function requirePainter(): Painter | undefined {
    return painter.value
  }

  function activeLayerCanPaintMask(): boolean {
    const id = activeLayerId.value
    if (!id)
      return false
    return Boolean(layers.value.find(layer => layer.id === id)?.mask?.enabled)
  }

  function normalizePaintTarget(p: Painter): void {
    const next = paintTarget.value === 'mask' && !activeLayerCanPaintMask()
      ? 'content'
      : paintTarget.value
    if (p.paintTarget !== next)
      p.setPaintTarget(next)
    paintTarget.value = next
  }

  function setPaintTarget(target: PainterPaintTarget): void {
    const p = requirePainter()
    if (!p)
      return

    const next = target === 'mask' && !activeLayerCanPaintMask()
      ? 'content'
      : target
    p.setPaintTarget(next)
    paintTarget.value = next
  }

  const layerActions = {
    add: (addOptions: CreateLayerOptions = {}) => {
      const p = requirePainter()
      if (!p)
        return
      p.controller.layer.add({
        ...addOptions,
        label: addOptions.label ?? `Layer ${layers.value.length + 1}`,
      })
    },
    addGroup: (addOptions: CreateLayerGroupOptions = {}) => {
      const p = requirePainter()
      if (!p)
        return
      p.controller.layer.addGroup({
        ...addOptions,
        label: addOptions.label ?? `Group ${countGroups(layerTree.value) + 1}`,
      })
    },
    remove: (id: string) => {
      const p = requirePainter()
      const node = findLayerNode(layerTree.value, id)
      if (!p || !node || layers.value.length - countRasterLayers(node) < 1)
        return
      p.controller.layer.remove(id)
    },
    move: (id: string, toIndex: number) => {
      requirePainter()?.controller.layer.move(id, toIndex)
    },
    moveNode: (id: string, target: LayerNodeMoveTarget) => {
      requirePainter()?.controller.layer.moveNode(id, target)
    },
    ungroup: (id: string) => {
      requirePainter()?.controller.layer.ungroup(id)
    },
    setActive: (id: string) => {
      requirePainter()?.controller.layer.setActive(id)
    },
    setVisible: (id: string, visible: boolean) => {
      requirePainter()?.controller.layer.setVisible(id, visible)
    },
    setOpacity: (id: string, opacity: number) => {
      requirePainter()?.controller.layer.setOpacity(id, opacity)
    },
    setBlendMode: (id: string, blendMode: BlendMode) => {
      requirePainter()?.controller.layer.setBlendMode(id, blendMode)
    },
    setLabel: (id: string, label: string) => {
      requirePainter()?.controller.layer.setLabel(id, label)
    },
    setLockAlpha: (id: string, lockAlpha: boolean) => {
      requirePainter()?.controller.layer.setLockAlpha(id, lockAlpha)
    },
    setClip: (id: string, clip: boolean) => {
      requirePainter()?.controller.layer.setClip(id, clip)
    },
    addMask: (id: string) => {
      const p = requirePainter()
      const layer = layers.value.find(item => item.id === id)
      if (!p || !layer)
        return
      p.controller.layer.setActive(id)
      p.controller.layer.addMask(id)
      p.setPaintTarget('mask')
      paintTarget.value = 'mask'
      syncState(p)
      const maskId = layers.value.find(item => item.id === id)?.mask?.id
      scheduleLayerThumbnails(maskId ? [id, maskId] : [id])
    },
    removeMask: (id: string) => {
      const p = requirePainter()
      if (!p)
        return
      if (activeLayerId.value === id)
        setPaintTarget('content')
      p.controller.layer.removeMask(id)
      syncState(p)
      pruneStaleThumbnails()
      scheduleLayerThumbnails([id])
    },
    setMaskEnabled: (id: string, enabled: boolean) => {
      const p = requirePainter()
      if (!p)
        return
      if (activeLayerId.value === id && !enabled)
        setPaintTarget('content')
      p.controller.layer.setMaskEnabled(id, enabled)
      syncState(p)
      scheduleLayerThumbnails([id])
    },
    setPaintTarget,
    setGroupCollapsed: (id: string, collapsed: boolean) => {
      requirePainter()?.controller.layer.setGroupCollapsed(id, collapsed)
    },
  }

  const documentActions = {
    create: (createOptions: CreatePainterDocumentOptions) => {
      requirePainter()?.createDocument(createOptions)
    },
    switch: (id: string) => {
      requirePainter()?.switchDocument(id)
    },
    close: (id: string) => {
      requirePainter()?.closeDocument(id)
    },
    rename: (id: string, name: string) => {
      requirePainter()?.renameDocument(id, name)
    },
    setPrintTemplate: (template: PrintTemplateSpec | null, id?: string) => {
      requirePainter()?.setPrintTemplate(template, id)
    },
    updatePrintTemplateDisplay: (patch: Partial<Pick<PrintTemplateSpec, 'visible' | 'show_trim_mask' | 'mask_opacity'>>, id?: string) => {
      requirePainter()?.updatePrintTemplateDisplay(patch, id)
    },
    setTransparentBackground: (transparent: boolean, id?: string) => {
      requirePainter()?.setDocumentTransparentBackground(transparent, id)
    },
  }

  const navigatorActions = {
    refreshThumbnail: refreshNavigatorThumbnail,
    reset: () => {
      requirePainter()?.resetViewport()
    },
    setCenter: (point: { x: number, y: number }) => {
      requirePainter()?.setViewportCenter(point)
    },
  }

  onMounted(async () => {
    if (!canvas.value)
      return

    const { afterInit, boardSize, loadRasterizerKernel: loadKernelOption, pixiOptions, size, ...painterOptions } = options
    let resolvedKernel = painterOptions.rasterizerKernel
    if (!resolvedKernel && loadKernelOption) {
      const loaded = await loadKernelOption()
      if (unmounted) {
        loaded?.dispose?.()
        return
      }
      ownedRasterizerKernel = loaded
      resolvedKernel = loaded
    }

    const p = createPainter({
      ...painterOptions,
      rasterizerKernel: resolvedKernel,
      boardSize: resolveMaybe(boardSize),
      pixiOptions: resolveMaybe(pixiOptions),
      size: resolveMaybe(size) ?? sizeFromCanvas(canvas.value),
      view: canvas.value,
    })

    await p.init()
    if (unmounted) {
      p.destroy()
      ownedRasterizerKernel?.dispose?.()
      ownedRasterizerKernel = undefined
      return
    }
    if (typeof ResizeObserver !== 'undefined') {
      resizeObserver = new ResizeObserver(() => {
        p.onResize()
      })
      resizeObserver.observe(canvas.value)
    }
    bindPainter(p)
    syncState(p)
    syncDocuments(p)
    syncViewport(p)
    await afterInit?.(p)
    syncState(p)
    syncDocuments(p)
    syncViewport(p)
    painter.value = p
    void refreshLayerThumbnails()
    scheduleNavigatorThumbnailRefresh(0)
    void refreshMemory()
  })

  onBeforeUnmount(() => {
    unmounted = true
    resizeObserver?.disconnect()
    resizeObserver = undefined
    removePainterListeners?.()
    removeControllerListeners?.()
    if (navigatorThumbnailTimer !== undefined) {
      clearTimeout(navigatorThumbnailTimer)
      navigatorThumbnailTimer = undefined
    }
    if (memoryRefreshTimer !== undefined) {
      clearTimeout(memoryRefreshTimer)
      memoryRefreshTimer = undefined
    }
    if (thumbnailRafId !== undefined && typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(thumbnailRafId)
      thumbnailRafId = undefined
    }
    if (viewportRafId !== undefined && typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(viewportRafId)
      viewportRafId = undefined
    }
    if (inputRafId !== undefined && typeof cancelAnimationFrame !== 'undefined') {
      cancelAnimationFrame(inputRafId)
      inputRafId = undefined
    }
    painter.value?.destroy()
    painter.value = undefined
    ownedRasterizerKernel?.dispose?.()
    ownedRasterizerKernel = undefined
    state.value = undefined
    memory.value = undefined
    input.value = undefined
    documents.value = []
    layerThumbnails.value = {}
    layerMaskThumbnails.value = {}
    navigatorThumbnail.value = ''
    paintTarget.value = 'content'
    viewport.value = undefined
  })

  return {
    canvas,
    painter,
    state,
    memory,
    input,
    documents,
    activeDocumentId,
    activePrintTemplate,
    activeTransparentBackground,
    layers,
    layerTree,
    activeLayerId,
    layerThumbnails,
    layerMaskThumbnails,
    navigatorThumbnail,
    paintTarget,
    viewport,
    layerActions,
    documentActions,
    refreshLayerThumbnails,
    refreshNavigatorThumbnail,
    refreshMemory,
    navigatorActions,
  }
}

function resolveMaybe<T>(value: MaybeFactory<T> | undefined): T | undefined {
  return typeof value === 'function' ? (value as () => T)() : value
}

function sizeFromCanvas(canvas: HTMLCanvasElement): PainterOptions['size'] | undefined {
  const box = canvas.getBoundingClientRect()
  if (box.width <= 0 || box.height <= 0)
    return undefined

  return {
    width: Math.round(box.width),
    height: Math.round(box.height),
  }
}

function findLayerNode(nodes: readonly PainterLayerNodeState[], id: string): PainterLayerNodeState | undefined {
  for (const node of nodes) {
    if (node.id === id)
      return node
    if (node.type === 'group') {
      const found = findLayerNode(node.children, id)
      if (found)
        return found
    }
  }
  return undefined
}

function countRasterLayers(node: PainterLayerNodeState): number {
  if (node.type === 'raster')
    return 1
  return node.children.reduce((sum, child) => sum + countRasterLayers(child), 0)
}

function countGroups(nodes: readonly PainterLayerNodeState[]): number {
  let count = 0
  for (const node of nodes) {
    if (node.type !== 'group')
      continue
    count += 1 + countGroups(node.children)
  }
  return count
}
