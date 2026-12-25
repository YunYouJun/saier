import type { SaierProjectFile } from '@saier/core'
import type { Painter } from 'saier'
import type { ComputedRef, ShallowRef } from 'vue'
import type { SiteNoticeItem } from './useSiteNotices'
import type { SaierProjectDraftFile } from '~/utils/projectDraft'
import { computed, onBeforeUnmount, shallowRef } from 'vue'
import {
  clearProjectDraft,
  createProjectDraft,
  readProjectDraft,
  writeProjectDraft,
} from '~/utils/projectDraft'
import { persistProjectDraftBeforeNavigation } from '~/utils/projectDraftNavigation'

const PROJECT_DRAFT_SAVE_DEBOUNCE_MS = 1200

export interface UseSiteProjectDraftsOptions {
  painter: ShallowRef<Painter | undefined>
  locale: ComputedRef<'zh' | 'en'> | ShallowRef<'zh' | 'en'>
  unknownName: () => string
  notices: {
    saveFailed: () => string
    readFailed: () => string
    restoreFailed: () => string
    clearFailed: () => string
  }
  showNotice: (type: SiteNoticeItem['type'], title: string, message?: string) => void
  errorMessage: (error: unknown) => string | undefined
  isWatermarkManaged: (documentId: string) => boolean
  saveWatermarkDraft: (documentId: string) => Promise<void>
}

export function projectFileName(project: SaierProjectFile): string {
  return typeof project.metadata?.name === 'string' && project.metadata.name.trim()
    ? project.metadata.name
    : 'saier'
}

export function useSiteProjectDrafts(options: UseSiteProjectDraftsOptions) {
  const recovery = shallowRef<SaierProjectDraftFile>()
  const recoveryOpen = computed(() => Boolean(recovery.value))
  const recoveryMeta = computed(() => {
    const draft = recovery.value
    if (!draft)
      return undefined
    const name = typeof draft.project.metadata?.name === 'string'
      ? draft.project.metadata.name.trim()
      : ''
    return {
      name: name || options.unknownName(),
      size: `${draft.project.width} x ${draft.project.height}`,
      updatedAt: new Intl.DateTimeFormat(options.locale.value === 'zh' ? 'zh-CN' : 'en-US', {
        dateStyle: 'medium',
        timeStyle: 'short',
      }).format(new Date(draft.updatedAt)),
    }
  })

  let saveTimer: ReturnType<typeof setTimeout> | undefined
  let storageQueue = Promise.resolve()
  let removeListeners: (() => void) | undefined
  let restoring = false

  function queueStorage(operation: () => Promise<void>): Promise<void> {
    const queued = storageQueue.then(operation, operation)
    storageQueue = queued.catch(() => {})
    return queued
  }

  function reportSaveFailure(error: unknown): void {
    console.error('Failed to write Saier local project draft.', error)
    options.showNotice('error', options.notices.saveFailed(), options.errorMessage(error))
  }

  async function writeCurrentDraft(current: Painter): Promise<void> {
    const documentId = current.getActiveDocumentId()
    if (options.isWatermarkManaged(documentId)) {
      await options.saveWatermarkDraft(documentId)
      return
    }
    const draft = createProjectDraft(current.exportProject())
    await queueStorage(() => writeProjectDraft(draft))
  }

  async function saveDraftNow(current: Painter): Promise<void> {
    if (!import.meta.client)
      return
    const activeDocument = current.getDocuments().find(document => document.active)
    if (!activeDocument?.dirty)
      return
    try {
      await writeCurrentDraft(current)
    }
    catch (error) {
      reportSaveFailure(error)
    }
  }

  async function saveBeforeNavigation(current: Painter): Promise<void> {
    if (!import.meta.client)
      return
    const activeDocument = current.getDocuments().find(document => document.active)
    if (!activeDocument?.dirty)
      return
    await persistProjectDraftBeforeNavigation(
      () => writeCurrentDraft(current),
      reportSaveFailure,
    )
  }

  function scheduleSave(current: Painter): void {
    if (restoring)
      return
    if (saveTimer)
      clearTimeout(saveTimer)
    saveTimer = setTimeout(() => {
      saveTimer = undefined
      void saveDraftNow(current)
    }, PROJECT_DRAFT_SAVE_DEBOUNCE_MS)
  }

  async function clearStoredDraft(): Promise<void> {
    try {
      await queueStorage(() => clearProjectDraft())
    }
    catch (error) {
      console.error('Failed to clear Saier local project draft.', error)
      options.showNotice('error', options.notices.clearFailed(), options.errorMessage(error))
    }
  }

  async function clearIfClean(current: Painter): Promise<void> {
    if (!import.meta.client)
      return
    if (!current.hasUnsavedChanges())
      await clearStoredDraft()
    else
      scheduleSave(current)
  }

  async function detectLocalDraft(): Promise<void> {
    if (!import.meta.client)
      return
    try {
      recovery.value = await readProjectDraft()
    }
    catch (error) {
      console.error('Failed to read Saier local project draft.', error)
      options.showNotice('error', options.notices.readFailed(), options.errorMessage(error))
    }
  }

  async function restoreLocalDraft(): Promise<void> {
    const current = options.painter.value
    const draft = recovery.value
    if (!current || !draft)
      return

    recovery.value = undefined
    const documentsBeforeRestore = current.getDocuments()
    const previousActiveId = current.getActiveDocumentId()
    restoring = true
    try {
      const restored = current.importProject(draft.project, {
        activate: true,
        name: projectFileName(draft.project),
      })
      current.markDocumentDirty(restored.id)

      const previous = documentsBeforeRestore.find(document => document.id === previousActiveId)
      if (documentsBeforeRestore.length === 1 && previous && !previous.dirty)
        current.closeDocument(previousActiveId)
    }
    catch (error) {
      console.error('Failed to restore Saier local project draft.', error)
      options.showNotice('error', options.notices.restoreFailed(), options.errorMessage(error))
      await clearStoredDraft()
    }
    finally {
      restoring = false
    }
  }

  async function discardLocalDraft(): Promise<void> {
    recovery.value = undefined
    await clearStoredDraft()
  }

  function bindAutosave(current: Painter | undefined): void {
    removeListeners?.()
    removeListeners = undefined
    if (saveTimer) {
      clearTimeout(saveTimer)
      saveTimer = undefined
    }
    if (!current)
      return

    const schedule = () => scheduleSave(current)
    current.emitter.on('brush:up', schedule)
    current.emitter.on('eraser:up', schedule)
    current.emitter.on('canvas:clear', schedule)
    current.emitter.on('documents:change', schedule)
    current.emitter.on('active-document:change', schedule)
    current.controller.on('layers:change', schedule)
    removeListeners = () => {
      current.emitter.off('brush:up', schedule)
      current.emitter.off('eraser:up', schedule)
      current.emitter.off('canvas:clear', schedule)
      current.emitter.off('documents:change', schedule)
      current.emitter.off('active-document:change', schedule)
      current.controller.off('layers:change', schedule)
    }
  }

  onBeforeUnmount(() => {
    removeListeners?.()
    removeListeners = undefined
    if (saveTimer) {
      clearTimeout(saveTimer)
      saveTimer = undefined
    }
  })

  return {
    bindAutosave,
    clearIfClean,
    detectLocalDraft,
    discardLocalDraft,
    recovery,
    recoveryMeta,
    recoveryOpen,
    restoreLocalDraft,
    saveBeforeNavigation,
    saveDraftNow,
    writeCurrentDraft,
  }
}
