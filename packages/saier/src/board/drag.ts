import type * as PIXI from 'pixi.js'
import type { PainterBoard } from '../board'

function isEditableTarget(target: EventTarget | null): boolean {
  if (!target || typeof target !== 'object')
    return false
  const el = target as { tagName?: string, isContentEditable?: boolean }
  if (el.isContentEditable)
    return true
  const tag = el.tagName?.toUpperCase()
  return tag === 'INPUT' || tag === 'TEXTAREA' || tag === 'SELECT'
}

/**
 * Press Space (or use the Drag tool / middle mouse button) to pan the board.
 */
export function createBoardDrag(board: PainterBoard) {
  let spacePressed = false
  let dragging = false
  let middleButtonPanning = false
  let lastPointer: { x: number, y: number } | null = null

  const app = board.painter.app
  const area = app.stage
  const keyCode = 'Space'

  const canDrag = () => spacePressed || board.dragMode

  function onDragMove(e: PIXI.FederatedPointerEvent) {
    if (!dragging)
      return

    const gx = e.global?.x
    const gy = e.global?.y
    if (typeof gx === 'number' && typeof gy === 'number' && lastPointer) {
      const dx = gx - lastPointer.x
      const dy = gy - lastPointer.y
      lastPointer = { x: gx, y: gy }
      board.painter.panViewportBy(dx, dy)
      return
    }

    if (e.movement)
      board.painter.panViewportBy(e.movement.x, e.movement.y)
  }

  function onDragStart(e: PIXI.FederatedPointerEvent) {
    const isMiddleButton = e.button === 1
    if (!canDrag() && !isMiddleButton)
      return

    dragging = true
    middleButtonPanning = isMiddleButton && !canDrag()
    lastPointer = typeof e.global?.x === 'number' && typeof e.global?.y === 'number'
      ? { x: e.global.x, y: e.global.y }
      : null
    area.on('pointermove', onDragMove)
    board.painter.syncToolInteractionState()
  }

  function finishDrag() {
    if (!dragging)
      return
    dragging = false
    middleButtonPanning = false
    lastPointer = null
    area.off('pointermove', onDragMove)
    board.painter.syncToolInteractionState()
  }

  function onKeyDown(e: KeyboardEvent) {
    if (e.code !== keyCode || isEditableTarget(e.target))
      return

    e.preventDefault()
    if (e.repeat || spacePressed)
      return

    spacePressed = true
    board.painter.syncToolInteractionState()
  }

  function onKeyUp(e: KeyboardEvent) {
    if (e.code !== keyCode)
      return

    const wasPressed = spacePressed
    spacePressed = false
    if (dragging && !middleButtonPanning && !board.dragMode) {
      finishDrag()
      return
    }
    if (wasPressed)
      board.painter.syncToolInteractionState()
  }

  function onWindowBlur() {
    if (!spacePressed && !dragging)
      return
    spacePressed = false
    if (dragging) {
      finishDrag()
      return
    }
    board.painter.syncToolInteractionState()
  }

  document.addEventListener('keydown', onKeyDown)
  document.addEventListener('keyup', onKeyUp)
  window.addEventListener('blur', onWindowBlur)

  area.on('pointerdown', onDragStart)
  area.on('pointerup', finishDrag)
  area.on('pointerupoutside', finishDrag)

  return {
    isSpacePressed: () => spacePressed,
    isDragging: () => dragging,
    destroy() {
      document.removeEventListener('keydown', onKeyDown)
      document.removeEventListener('keyup', onKeyUp)
      window.removeEventListener('blur', onWindowBlur)

      area.off('pointerdown', onDragStart)
      area.off('pointerup', finishDrag)
      area.off('pointerupoutside', finishDrag)
      area.off('pointermove', onDragMove)
    },
  }
}
