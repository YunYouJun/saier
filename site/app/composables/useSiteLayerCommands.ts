import type { BlendMode, LayerNodeMoveTarget, PainterLayerNodeState, PainterLayerState } from '@saier/core'
import type { UsePainterReturn } from '@saier/vue/composables/usePainter'
import type { Painter } from 'saier'
import type { ComputedRef, ShallowRef } from 'vue'
import {
  createCloudRoomAddLayerArgs,
  createCloudRoomLayerBooleanArgs,
  createCloudRoomLayerValueArgs,
  createCloudRoomMoveNodeArgs,
} from '~/composables/useSiteCloudRoomCollaboration'
import { createCloudRoomClientOperationId } from '~/utils/cloudRoomOperations'

export interface LayerCreateTarget {
  id?: string
  parentId?: string | null
  index?: number
}

export interface UseSiteLayerCommandsOptions {
  painter: ShallowRef<Painter | undefined>
  layers: ComputedRef<PainterLayerState[]>
  layerTree: ComputedRef<PainterLayerNodeState[]>
  activeLayer: ComputedRef<PainterLayerState | undefined>
  activeLayerIndex: ComputedRef<number>
  canRemoveLayer: ComputedRef<boolean>
  canSubmitCloudRoomOperation: ComputedRef<boolean>
  layerActions: UsePainterReturn['layerActions']
  defaultLayerName: () => string
  defaultGroupName: () => string
  ensureCanEdit: () => boolean
  submitLayerCommand: (payload: { args: Record<string, unknown>, command: string }) => Promise<void> | void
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

export function useSiteLayerCommands(options: UseSiteLayerCommandsOptions) {
  function runEdit(action: () => void, command?: string, args?: Record<string, unknown>): void {
    if (!options.ensureCanEdit())
      return
    action()
    if (command && args)
      void options.submitLayerCommand({ command, args })
  }

  function layerLabel(index: number): string {
    return `${options.defaultLayerName()} ${index}`
  }

  function addLayer(target: LayerCreateTarget = {}): void {
    if (!options.ensureCanEdit())
      return
    const p = options.painter.value
    if (!p)
      return

    const addOptions = {
      ...target,
      id: target.id ?? (options.canSubmitCloudRoomOperation.value ? createCloudRoomClientOperationId('layer') : undefined),
      label: layerLabel(options.layers.value.length + 1),
    }
    p.controller.layer.add(addOptions)
    if (addOptions.id) {
      void options.submitLayerCommand({
        args: createCloudRoomAddLayerArgs({
          id: addOptions.id,
          index: addOptions.index,
          label: addOptions.label,
          parentId: addOptions.parentId,
        }),
        command: 'add',
      })
    }
  }

  function addGroup(target: LayerCreateTarget = {}): void {
    if (!options.ensureCanEdit())
      return
    const p = options.painter.value
    if (!p)
      return

    const addOptions = {
      ...target,
      id: target.id ?? (options.canSubmitCloudRoomOperation.value ? createCloudRoomClientOperationId('group') : undefined),
      label: `${options.defaultGroupName()} ${countGroups(options.layerTree.value) + 1}`,
    }
    p.controller.layer.addGroup(addOptions)
    if (addOptions.id) {
      void options.submitLayerCommand({
        args: createCloudRoomAddLayerArgs({
          id: addOptions.id,
          index: addOptions.index,
          label: addOptions.label,
          parentId: addOptions.parentId,
        }),
        command: 'add-group',
      })
    }
  }

  function moveActiveLayer(offset: 1 | -1): void {
    const layer = options.activeLayer.value
    if (!layer || !options.ensureCanEdit())
      return
    const nextIndex = options.activeLayerIndex.value + offset
    if (nextIndex < 0 || nextIndex >= options.layers.value.length)
      return
    options.layerActions.move(layer.id, nextIndex)
    void options.submitLayerCommand({ args: { id: layer.id, toIndex: nextIndex }, command: 'move' })
  }

  function removeActiveLayer(): void {
    const layer = options.activeLayer.value
    if (!layer || !options.canRemoveLayer.value)
      return
    runEdit(() => options.layerActions.remove(layer.id), 'remove', { id: layer.id })
  }

  return {
    addGroup,
    addLayer,
    addLayerMask: (id: string) => runEdit(() => options.layerActions.addMask(id), 'add-mask', { id, maskId: `${id}:mask` }),
    layerLabel,
    moveActiveLayer,
    moveLayer: (id: string, toIndex: number) => runEdit(() => options.layerActions.move(id, toIndex), 'move', { id, toIndex }),
    moveLayerNode: (id: string, target: LayerNodeMoveTarget) =>
      runEdit(() => options.layerActions.moveNode(id, target), 'move-node', createCloudRoomMoveNodeArgs(id, target)),
    removeActiveLayer,
    removeLayer: (id: string) => runEdit(() => options.layerActions.remove(id), 'remove', { id }),
    removeLayerMask: (id: string) => runEdit(() => options.layerActions.removeMask(id), 'remove-mask', { id }),
    setLayerBlendMode: (id: string, blendMode: BlendMode) =>
      runEdit(() => options.layerActions.setBlendMode(id, blendMode), 'set-blend-mode', createCloudRoomLayerValueArgs(id, 'blendMode', blendMode)),
    setLayerClip: (id: string, clip: boolean) =>
      runEdit(() => options.layerActions.setClip(id, clip), 'set-clip', createCloudRoomLayerBooleanArgs(id, 'clip', clip)),
    setLayerGroupCollapsed: (id: string, collapsed: boolean) =>
      runEdit(() => options.layerActions.setGroupCollapsed(id, collapsed), 'set-group-collapsed', createCloudRoomLayerBooleanArgs(id, 'collapsed', collapsed)),
    setLayerLabel: (id: string, label: string) =>
      runEdit(() => options.layerActions.setLabel(id, label), 'set-label', createCloudRoomLayerValueArgs(id, 'label', label)),
    setLayerLockAlpha: (id: string, lockAlpha: boolean) =>
      runEdit(() => options.layerActions.setLockAlpha(id, lockAlpha), 'set-lock-alpha', createCloudRoomLayerBooleanArgs(id, 'lockAlpha', lockAlpha)),
    setLayerMaskEnabled: (id: string, enabled: boolean) =>
      runEdit(() => options.layerActions.setMaskEnabled(id, enabled), 'set-mask-enabled', createCloudRoomLayerBooleanArgs(id, 'enabled', enabled)),
    setLayerOpacity: (id: string, opacity: number) =>
      runEdit(() => options.layerActions.setOpacity(id, opacity), 'set-opacity', createCloudRoomLayerValueArgs(id, 'opacity', opacity)),
    setLayerVisible: (id: string, visible: boolean) =>
      runEdit(() => options.layerActions.setVisible(id, visible), 'set-visible', createCloudRoomLayerBooleanArgs(id, 'visible', visible)),
    ungroupLayer: (id: string) => runEdit(() => options.layerActions.ungroup(id), 'ungroup', { id }),
  }
}
