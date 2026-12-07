import { afterEach, describe, expect, it, vi } from 'vitest'
import { createBoardDrag } from '../src/board/drag'
import { PainterBrush } from '../src/brush'
import { PainterEraser } from '../src/eraser'

type Listener = (event: any) => void

class MiniEmitter {
  private readonly listeners = new Map<string, Set<Listener>>()

  on(event: string, fn: Listener) {
    let set = this.listeners.get(event)
    if (!set) {
      set = new Set()
      this.listeners.set(event, set)
    }
    set.add(fn)
    return this
  }

  off(event: string, fn: Listener) {
    this.listeners.get(event)?.delete(fn)
    return this
  }

  emit(event: string, payload: any) {
    for (const fn of this.listeners.get(event) ?? [])
      fn(payload)
  }
}

class MiniDomTarget {
  private readonly listeners = new Map<string, Set<Listener>>()

  addEventListener(type: string, fn: Listener) {
    let set = this.listeners.get(type)
    if (!set) {
      set = new Set()
      this.listeners.set(type, set)
    }
    set.add(fn)
  }

  removeEventListener(type: string, fn: Listener) {
    this.listeners.get(type)?.delete(fn)
  }

  dispatch(type: string, event: any) {
    for (const fn of this.listeners.get(type) ?? [])
      fn(event)
  }
}

const originalDocument = globalThis.document
const originalWindow = globalThis.window
const cleanups: Array<() => void> = []

afterEach(() => {
  for (const cleanup of cleanups.splice(0))
    cleanup()
  globalThis.document = originalDocument
  globalThis.window = originalWindow
  PainterBrush.enabled = true
  PainterEraser.enabled = true
})

function setupBoardHarness(initialTool: 'brush' | 'eraser' | 'selection' | 'drag' = 'brush') {
  const docTarget = new MiniDomTarget()
  const winTarget = new MiniDomTarget()
  globalThis.document = docTarget as unknown as Document
  globalThis.window = winTarget as unknown as Window & typeof globalThis

  const stage = new MiniEmitter() as MiniEmitter & { cursor: string }
  stage.cursor = 'none'

  const canvasEl = { style: { cursor: 'none' } }
  const panViewportBy = vi.fn()

  const board: any = {
    dragMode: initialTool === 'drag',
    container: { cursor: 'default' },
    painter: {
      tool: initialTool,
      isPointerInStage: true,
      app: {
        stage,
        canvas: canvasEl,
      },
      brush: {
        circle: { visible: initialTool === 'brush' || initialTool === 'eraser' },
      },
      boundingBoxes: { cursor: 'default' },
      panViewportBy,
      syncToolInteractionState: vi.fn(),
    },
  }

  let dragCtrl: ReturnType<typeof createBoardDrag>
  board.painter.syncToolInteractionState.mockImplementation(() => {
    const panning = dragCtrl.isDragging()
    const canPan = board.dragMode || dragCtrl.isSpacePressed()
    const panOverride = panning || canPan

    PainterBrush.enabled = board.painter.tool === 'brush' && !panOverride
    PainterEraser.enabled = board.painter.tool === 'eraser' && !panOverride

    let cursor = 'default'
    if (panning)
      cursor = 'grabbing'
    else if (canPan)
      cursor = 'grab'
    else if (board.painter.tool === 'brush' || board.painter.tool === 'eraser')
      cursor = 'none'
    else if (board.painter.tool === 'selection')
      cursor = 'crosshair'

    stage.cursor = cursor
    board.container.cursor = cursor
    board.painter.boundingBoxes.cursor = cursor
    canvasEl.style.cursor = cursor
    board.painter.brush.circle.visible = (board.painter.tool === 'brush' || board.painter.tool === 'eraser')
      && board.painter.isPointerInStage
      && !panOverride
  })

  dragCtrl = createBoardDrag(board)
  board.painter.syncToolInteractionState()
  cleanups.push(() => dragCtrl.destroy())

  return { board, stage, canvasEl, docTarget, winTarget, panViewportBy, dragCtrl }
}

describe('createBoardDrag', () => {
  it('switches cursor to grab on Space keydown, grabbing on drag, and back to grab/tool cursor on release', () => {
    const { stage, canvasEl, docTarget, panViewportBy, board } = setupBoardHarness('brush')
    expect(stage.cursor).toBe('none')
    expect(PainterBrush.enabled).toBe(true)
    expect(board.painter.brush.circle.visible).toBe(true)

    const preventDefault = vi.fn()
    docTarget.dispatch('keydown', { code: 'Space', repeat: false, target: null, preventDefault })
    expect(preventDefault).toHaveBeenCalled()
    expect(stage.cursor).toBe('grab')
    expect(canvasEl.style.cursor).toBe('grab')
    expect(PainterBrush.enabled).toBe(false)
    expect(board.painter.brush.circle.visible).toBe(false)

    stage.emit('pointerdown', { button: 0, global: { x: 100, y: 120 } })
    expect(stage.cursor).toBe('grabbing')
    expect(canvasEl.style.cursor).toBe('grabbing')

    stage.emit('pointermove', { global: { x: 130, y: 145 } })
    expect(panViewportBy).toHaveBeenCalledWith(30, 25)

    // Pointer released while Space is still held -> returns to 'grab', not 'default'.
    stage.emit('pointerup', {})
    expect(stage.cursor).toBe('grab')
    expect(canvasEl.style.cursor).toBe('grab')
    expect(PainterBrush.enabled).toBe(false)

    // Space released -> restores brush cursor ('none') and brush ring.
    docTarget.dispatch('keyup', { code: 'Space' })
    expect(stage.cursor).toBe('none')
    expect(canvasEl.style.cursor).toBe('none')
    expect(PainterBrush.enabled).toBe(true)
    expect(PainterEraser.enabled).toBe(false)
    expect(board.painter.brush.circle.visible).toBe(true)
  })

  it('restores active eraser or selection tool state after Space keyup and window blur', () => {
    const eraserHarness = setupBoardHarness('eraser')
    eraserHarness.docTarget.dispatch('keydown', { code: 'Space', repeat: false, target: null, preventDefault: vi.fn() })
    expect(PainterEraser.enabled).toBe(false)
    expect(eraserHarness.stage.cursor).toBe('grab')

    eraserHarness.docTarget.dispatch('keyup', { code: 'Space' })
    expect(PainterEraser.enabled).toBe(true)
    expect(PainterBrush.enabled).toBe(false)
    expect(eraserHarness.stage.cursor).toBe('none')

    const selectionHarness = setupBoardHarness('selection')
    selectionHarness.docTarget.dispatch('keydown', { code: 'Space', repeat: false, target: null, preventDefault: vi.fn() })
    expect(selectionHarness.stage.cursor).toBe('grab')

    selectionHarness.winTarget.dispatch('blur', {})
    expect(selectionHarness.stage.cursor).toBe('crosshair')
    expect(PainterBrush.enabled).toBe(false)
    expect(PainterEraser.enabled).toBe(false)
  })

  it('supports middle-mouse panning and ignores Space inside editable inputs', () => {
    const { stage, docTarget, panViewportBy } = setupBoardHarness('brush')

    const inputPrevent = vi.fn()
    docTarget.dispatch('keydown', {
      code: 'Space',
      repeat: false,
      target: { tagName: 'INPUT' },
      preventDefault: inputPrevent,
    })
    expect(inputPrevent).not.toHaveBeenCalled()
    expect(stage.cursor).toBe('none')

    stage.emit('pointerdown', { button: 1, global: { x: 10, y: 10 } })
    expect(stage.cursor).toBe('grabbing')
    stage.emit('pointermove', { global: { x: 25, y: 30 } })
    expect(panViewportBy).toHaveBeenCalledWith(15, 20)
    stage.emit('pointerup', {})
    expect(stage.cursor).toBe('none')
  })
})
