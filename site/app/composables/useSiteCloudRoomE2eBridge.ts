import type { PainterLayerState } from '@saier/core'
import type { Painter } from 'saier'
import type { ComputedRef, ShallowRef } from 'vue'
import type { SiteNoticeItem } from './useSiteNotices'
import type { YunlefunCloudRoomSession } from './useYunlefunCloudRooms'

interface SiteCloudRoomE2eDabOptions {
  a?: number
  b?: number
  g?: number
  hardness?: number
  opacity?: number
  r?: number
  radius?: number
  x?: number
  y?: number
}

interface SiteCloudRoomE2eState {
  activeLayerId?: string
  canvasHash: string
  headRevision: number
  layers: Array<{ id: string, label: string, visible: boolean }>
  latestSnapshotRevision: number
  notices: Array<{ message?: string, title: string, type: SiteNoticeItem['type'] }>
  readOnly: boolean
  role?: string
  roomId?: string
}

interface SiteCloudRoomE2eBridge {
  addLayer: (id: string) => Promise<SiteCloudRoomE2eState>
  drawDab: (options?: SiteCloudRoomE2eDabOptions) => Promise<SiteCloudRoomE2eState>
  state: () => Promise<SiteCloudRoomE2eState>
  syncNow: () => Promise<SiteCloudRoomE2eState>
  tryReadOnlyAddLayer: (id: string) => Promise<SiteCloudRoomE2eState>
}

export interface InstallSiteCloudRoomE2eBridgeOptions {
  activeLayerId: ComputedRef<string | null>
  addLayer: (options: { id: string }) => void
  cloudRoomSession: ShallowRef<YunlefunCloudRoomSession | null>
  ensureCloudRoomCanEdit: () => boolean
  isCloudRoomReadOnly: ComputedRef<boolean>
  layers: ComputedRef<PainterLayerState[]>
  painter: ShallowRef<Painter | undefined>
  refreshLayerThumbnails: () => Promise<void>
  refreshMemory: () => Promise<void>
  refreshNavigatorThumbnail: () => Promise<void>
  siteNotices: ShallowRef<SiteNoticeItem[]>
  syncCloudRoomOperations: () => Promise<void>
}

function hashString(value: string): string {
  let hash = 2166136261
  for (let index = 0; index < value.length; index++) {
    hash ^= value.charCodeAt(index)
    hash = Math.imul(hash, 16777619)
  }
  return hash.toString(16).padStart(8, '0')
}

export function installSiteCloudRoomE2eBridge(options: InstallSiteCloudRoomE2eBridgeOptions): void {
  if (!import.meta.client || !import.meta.dev)
    return

  async function snapshot(): Promise<SiteCloudRoomE2eState> {
    const session = options.cloudRoomSession.value
    const dataUrl = await options.painter.value?.extractCanvas('base64', { mode: 'preview' })
    return {
      activeLayerId: options.activeLayerId.value ?? undefined,
      canvasHash: hashString(typeof dataUrl === 'string' ? dataUrl : ''),
      headRevision: session?.room.headRevision ?? 0,
      latestSnapshotRevision: session?.room.latestSnapshotRevision ?? 0,
      layers: options.layers.value.map(layer => ({
        id: layer.id,
        label: layer.label,
        visible: layer.visible,
      })),
      notices: options.siteNotices.value.map(notice => ({
        message: notice.message,
        title: notice.title,
        type: notice.type,
      })),
      readOnly: session?.readOnly ?? false,
      role: session?.role,
      roomId: session?.room.id,
    }
  }

  const target = globalThis as typeof globalThis & {
    __SAIER_SITE_E2E__?: SiteCloudRoomE2eBridge
  }
  target.__SAIER_SITE_E2E__ = {
    async addLayer(id: string) {
      options.addLayer({ id })
      await Promise.resolve()
      return snapshot()
    },
    async drawDab(dab: SiteCloudRoomE2eDabOptions = {}) {
      if (!options.ensureCloudRoomCanEdit())
        return snapshot()
      const current = options.painter.value
      const layerId = options.activeLayerId.value
      if (!current || !layerId)
        return snapshot()

      current.surface.beginStroke(layerId)
      current.surface.paintDab(layerId, {
        color: { a: dab.a ?? 1, b: dab.b ?? 0, g: dab.g ?? 0, r: dab.r ?? 1 },
        hardness: dab.hardness ?? 0,
        opacity: dab.opacity ?? 1,
        radius: dab.radius ?? 10,
        x: dab.x ?? 48,
        y: dab.y ?? 48,
      }, 'normal')
      const patch = current.surface.endStroke(layerId)
      current.recordStrokePatch(patch)
      current.flushSurfaceUploads()
      await Promise.all([
        options.refreshLayerThumbnails(),
        options.refreshMemory(),
        options.refreshNavigatorThumbnail(),
      ])
      await Promise.resolve()
      return snapshot()
    },
    state: snapshot,
    async syncNow() {
      await options.syncCloudRoomOperations()
      return snapshot()
    },
    async tryReadOnlyAddLayer(id: string) {
      if (options.isCloudRoomReadOnly.value)
        options.addLayer({ id })
      await Promise.resolve()
      return snapshot()
    },
  }
}
