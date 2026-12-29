import type { useShowcase } from './showcase/settings'
import type { Design, Workshop } from './workshop'
import { onUnmounted, ref, toRaw, watch } from 'vue'

type Studio = ReturnType<typeof useShowcase>
interface Draft {
  design: Omit<Design, 'artwork'>
  original?: File
  mask?: File
  thickness?: number
  sampleCutout: boolean
  studio: Pick<Studio, 'styling' | 'poster' | 'videoShape' | 'cutout'>
}

function openDraft(): Promise<IDBDatabase> {
  return new Promise((resolve, reject) => {
    const request = indexedDB.open('saier-merch', 1)
    request.onupgradeneeded = () => request.result.createObjectStore('draft')
    request.onsuccess = () => resolve(request.result)
    request.onerror = () => reject(request.error)
  })
}

/** Keep a single local draft. Opening a demo must never load private artwork. */
export function useDraft(ws: Workshop, studio: Studio) {
  const available = ref(false)
  const offer = ref(false)
  const saving = ref(false)
  const failed = ref(false)
  let db: IDBDatabase | undefined
  let disposed = false
  let changed = false
  let restoring = false
  let revision = 0

  function fail(): void {
    saving.value = false
    failed.value = true
    ws.notice = '本机草稿不可用，请在离开前导出作品。'
  }

  function write(draft?: Draft): void {
    if (!db)
      return
    const current = ++revision
    saving.value = true
    try {
      const tx = db.transaction('draft', 'readwrite')
      const store = tx.objectStore('draft')
      tx.oncomplete = () => {
        if (current !== revision)
          return
        saving.value = false
        failed.value = false
        available.value = !!draft
      }
      tx.onabort = () => {
        if (current === revision)
          fail()
      }
      if (draft)
        store.put(draft, 'latest')
      else
        store.clear()
    }
    catch {
      fail()
    }
  }

  function save(): void {
    if (restoring || !ws.artwork || ws.interacting)
      return
    // Do not replace an existing draft just by exploring templates on a demo.
    if (offer.value && ws.demo)
      return
    changed = true
    offer.value = false
    const { artwork, ...design } = toRaw(ws.design)
    write({
      design,
      original: artwork?.file,
      sampleCutout: !!ws.sampleCutout,
      mask: studio.maskFile,
      thickness: ws.exampleThickness ? undefined : ws.thickness,
      studio: { styling: { ...studio.styling }, poster: { ...studio.poster }, videoShape: studio.videoShape, cutout: studio.cutout },
    })
  }

  async function restore(): Promise<void> {
    const connection = db
    if (!connection || ws.busy || restoring)
      return
    restoring = true
    ws.busy = true
    try {
      const draft = await new Promise<Draft>((resolve, reject) => {
        const request = connection.transaction('draft').objectStore('draft').get('latest')
        request.onsuccess = () => resolve(request.result)
        request.onerror = () => reject(request.error)
      })
      await ws.restoreDraft(draft.design, draft.sampleCutout, draft.original)
      if (draft.thickness !== undefined)
        ws.thickness = draft.thickness
      Object.assign(studio.styling, draft.studio.styling)
      Object.assign(studio.poster, draft.studio.poster)
      studio.cutout = draft.studio.cutout
      studio.videoShape = draft.studio.videoShape
      if (draft.mask)
        await studio.loadMask(draft.mask)
      offer.value = false
    }
    catch {
      ws.notice = '无法恢复本机草稿，请重新导入原图。'
    }
    finally {
      restoring = false
      ws.busy = false
    }
  }

  function clear(): void {
    offer.value = false
    write()
  }

  // The first sample decode is initialization, not a document edit.
  let initialized = false
  watch([() => ws.design, () => ws.interacting, () => ws.thickness, studio.styling, studio.poster, () => studio.mask, () => studio.videoShape, () => studio.cutout], () => {
    if (initialized || ws.artwork?.file)
      save()
    initialized = !!ws.artwork
  })
  void openDraft().then((connection) => {
    if (disposed) {
      connection.close()
      return
    }
    db = connection
    if (changed)
      return save()
    const request = db.transaction('draft').objectStore('draft').count('latest')
    request.onsuccess = () => {
      if (!changed)
        offer.value = available.value = request.result > 0
    }
    request.onerror = fail
  }).catch(fail)
  onUnmounted(() => {
    disposed = true
    db?.close()
  })
  return { offer, available, saving, failed, restore, clear }
}
