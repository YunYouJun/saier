<script setup lang="ts">
import type { SaierProjectFile } from '@saier/core'
import type { SiteActivityPluginType } from '~/activity-plugins/registry'
import type { YunlefunCloudFile } from '~/composables/useYunlefunCloudFiles'
import type { SetRoomMemberRoleOptions, SetRoomModeOptions } from '~/composables/useYunlefunCloudRooms'
import type { SiteWorkspaceTab } from '~/types/activity-plugin'
import type {
  SiteKeyboardShortcutRow,
  SiteNewCanvasRequest,
  SitePainterColorSectionId,
  SitePainterCommand,
  SitePainterFilterCommand,
  SitePainterMenuCommand,
  SitePainterPanelId,
  SitePainterTool,
} from '~/types/painter-app'
import type { SitePainterShellMode } from '~/types/painter-shell'
import type { SiteActivityPluginRequest } from '~/utils/activityPluginRoutes'
import { loadWasmRasterizerKernel } from '@saier/core'
import PainterIconButton from '@saier/vue/components/PainterIconButton.vue'
import { usePainter } from '@saier/vue/composables/usePainter'
import {
  computed,
  defineAsyncComponent,
  onBeforeUnmount,
  onMounted,
  reactive,
  shallowRef,
  useTemplateRef,
  watch,
} from 'vue'
import { useRouter } from '#imports'
import { isSiteActivityPluginType } from '~/activity-plugins/registry'
import SiteDesktopPainterShell from '~/components/SiteDesktopPainterShell.vue'
import SiteMobilePainterShell from '~/components/SiteMobilePainterShell.vue'
import { useBeforeUnloadGuard } from '~/composables/useBeforeUnloadGuard'
import { syncPainterWorkspaceTheme } from '~/composables/usePainterWorkspaceTheme'
import { useSiteActivityWorkspace } from '~/composables/useSiteActivityWorkspace'
import { downloadTextAsFile, useSiteBrushWorkflow } from '~/composables/useSiteBrushWorkflow'
import { useSiteCloudRoomCollaboration } from '~/composables/useSiteCloudRoomCollaboration'
import { installSiteCloudRoomE2eBridge } from '~/composables/useSiteCloudRoomE2eBridge'
import { useSiteLayerCommands } from '~/composables/useSiteLayerCommands'
import { extractErrorMessage, useSiteNotices } from '~/composables/useSiteNotices'
import { useSitePainterShellMode } from '~/composables/useSitePainterShellMode'
import { useSitePainterShortcuts } from '~/composables/useSitePainterShortcuts'
import { useSitePlatformAdapter } from '~/composables/useSitePlatformAdapter'
import { useSitePrintWorkflow } from '~/composables/useSitePrintWorkflow'
import { projectFileName, useSiteProjectDrafts } from '~/composables/useSiteProjectDrafts'
import { useSiteStrokeReplay } from '~/composables/useSiteStrokeReplay'
import { useSiteTheme } from '~/composables/useSiteTheme'
import { useToolbarScrollFade } from '~/composables/useToolbarScrollFade'
import { useYunlefunBrushLibrary } from '~/composables/useYunlefunBrushLibrary'
import { useYunlefunCloudFiles } from '~/composables/useYunlefunCloudFiles'
import { parseCloudRoomLink, useYunlefunCloudRooms } from '~/composables/useYunlefunCloudRooms'
import { SITE_PAINTER_COMMANDS } from '~/constants/painterCommands'
import { useEditorPlugins } from '~/editor-plugins/useEditorPlugins'
import { useWatermarkDocuments } from '~/editor-plugins/watermark/useWatermarkDocuments'
import WatermarkEditorToolbar from '~/editor-plugins/watermark/WatermarkEditorToolbar.vue'
import WatermarkLayerList from '~/editor-plugins/watermark/WatermarkLayerList.vue'
import { IMAGE_FILE_MESSAGES } from '~/features/image-files/messages'
import { useImageFiles } from '~/features/image-files/useImageFiles'
import { createSiteActivityLocation } from '~/utils/activityPluginRoutes'
import { CloudProjectDocumentRegistry } from '~/utils/cloudProjectDocuments'
import { createLayerFilterPatch, isTiledSurfaceAccessBackend } from '~/utils/layerFilters'
import { downloadWebDiagnosticsFile, installWebDiagnosticsCapture } from '~/utils/webDiagnostics'
import saierWasmUrl from '../../../packages/core/wasm/saier_wasm.wasm?url'
import { version as siteVersion } from '../../package.json'

const BrushMarketplaceDialog = defineAsyncComponent(() => import('@saier/vue/components/BrushMarketplaceDialog.vue'))
const BrushStudioDialog = defineAsyncComponent(() => import('@saier/vue/components/BrushStudioDialog.vue'))
const SiteAboutDialog = defineAsyncComponent(() => import('~/components/SiteAboutDialog.vue'))
const SiteClientGuideDialog = defineAsyncComponent(() => import('~/components/SiteClientGuideDialog.vue'))
const SiteCloudRoomDialog = defineAsyncComponent(() => import('~/components/SiteCloudRoomDialog.vue'))
const SiteCloudSyncDialog = defineAsyncComponent(() => import('~/components/SiteCloudSyncDialog.vue'))
const SiteConfirmDialog = defineAsyncComponent(() => import('~/components/SiteConfirmDialog.vue'))
const SiteImageExportDialog = defineAsyncComponent(() => import('~/components/image-files/SiteImageExportDialog.vue'))
const SiteImageImportDialog = defineAsyncComponent(() => import('~/components/image-files/SiteImageImportDialog.vue'))
const SiteKeyboardShortcutsDialog = defineAsyncComponent(() => import('~/components/SiteKeyboardShortcutsDialog.vue'))
const SiteNewCanvasDialog = defineAsyncComponent(() => import('~/components/SiteNewCanvasDialog.vue'))
const SitePrintMockup3DModal = defineAsyncComponent(() => import('~/components/SitePrintMockup3DModal.vue'))
const SiteProjectDraftRecoveryDialog = defineAsyncComponent(() => import('~/components/SiteProjectDraftRecoveryDialog.vue'))

interface UnsavedChangesConfirmRequest {
  resolve: (confirmed: boolean) => void
}

type ProjectImportFailureReason = 'read-failed' | 'invalid-json' | 'invalid-project'
type UnavailableBrushPresetReason = 'missing-engine' | 'missing-surface-sampler'

interface UnavailableBrushPresetPayload {
  presetId: string
  presetName: string
  reason: UnavailableBrushPresetReason
  message: string
}

const props = withDefaults(defineProps<{
  activityRequest?: SiteActivityPluginRequest | null
}>(), {
  activityRequest: null,
})

const router = useRouter()

const {
  currentLocaleOption,
  htmlLang,
  locale,
  localeOptions,
  setLocale,
  text,
} = useSiteI18n()
const {
  preference: themePreference,
  resolvedTheme,
  setThemePreference,
} = useSiteTheme()
const platformAdapter = useSitePlatformAdapter()
const {
  notices: siteNotices,
  show: showSiteNotice,
  close: closeSiteNotice,
} = useSiteNotices()

const exportPreview = shallowRef<string>()
const aboutDialogOpen = shallowRef(false)
const clientGuideDialogOpen = shallowRef(false)
const webPreviewBannerDismissed = shallowRef(false)
const cloudRoomDialogOpen = shallowRef(false)
const cloudSyncDialogOpen = shallowRef(false)
const lastFilterCommand = shallowRef<SitePainterFilterCommand>()
const keyboardShortcutsDialogOpen = shallowRef(false)
const newCanvasDialogOpen = shallowRef(false)
const pendingCloudRoomLink = shallowRef('')
const stabilizerStrength = shallowRef(1)
const unsavedChangesConfirmRequest = shallowRef<UnsavedChangesConfirmRequest>()
const colorSectionVisibility = reactive<Record<SitePainterColorSectionId, boolean>>({
  palette: true,
  rgbSliders: false,
  wheel: true,
})
const panelVisibility = reactive<Record<SitePainterPanelId, boolean>>({
  controls: true,
  diagnostics: false,
  layers: true,
  navigator: true,
  options: true,
})

const cloudProjectDocuments = new CloudProjectDocumentRegistry()

// Dispose document extensions before usePainter tears down its renderer.
onBeforeUnmount(disposeEditorDocuments)

const {
  activeLayerId,
  activePrintTemplate,
  activeTransparentBackground,
  canvas: srcCanvas,
  documentActions,
  documents,
  input,
  layerActions,
  layerMaskThumbnails,
  layerThumbnails,
  layerTree,
  layers,
  memory,
  navigatorActions,
  navigatorThumbnail,
  paintTarget,
  painter,
  refreshLayerThumbnails,
  refreshMemory,
  state,
  viewport,
} = usePainter({
  afterInit: initializedPainter => syncPainterWorkspaceTheme(initializedPainter, resolvedTheme.value),
  debug: import.meta.env.DEV,
  imageDrop: false,
  loadRasterizerKernel: () => loadWasmRasterizerKernel(saierWasmUrl),
  onImageRequest: requestImage,
  pixiOptions: { backgroundAlpha: 0 },
})
watch(resolvedTheme, (theme) => {
  if (painter.value)
    syncPainterWorkspaceTheme(painter.value, theme)
})

const {
  activityActive,
  activityMenuItems,
  showActivity,
  showDocument,
  workspaceTabs,
} = useSiteActivityWorkspace({
  activityRequest: () => props.activityRequest,
  closeDocumentLabel: () => text.value.documents.closeDocument,
  documents,
  locale,
})
const workspaceMount = useTemplateRef<HTMLDivElement>('workspaceMount')
const toolbarStack = useTemplateRef<HTMLDivElement>('toolbarStack')
const canScrollToolbarRight = useToolbarScrollFade(toolbarStack)
const strokeReplayCanvas = useTemplateRef<HTMLCanvasElement>('strokeReplayCanvas')

const {
  account: marketAccount,
  getRuntimeAccessToken,
  displayName: yunlefunDisplayName,
  errorMessage: yunlefunErrorMessage,
  inNativeApp: isInYunlefunApp,
  isAuthenticated: isYunlefunAuthenticated,
  signIn: signInWithYunlefun,
  status: yunlefunStatus,
  syncSilently: syncYunlefunSilently,
} = useYunlefunAuth()
const storageAccount = useStorageAccount()
const { isAuthenticated: storageAuthenticated } = storageAccount

function handleBrushTopUp(payload: { slug: string, deficitCoins: number, requiredCoins: number, balance: number }): void {
  const message = locale.value === 'zh'
    ? `云点余额不足，还差 ${payload.deficitCoins} 云点即可解锁完整笔刷包。`
    : `Not enough points — need ${payload.deficitCoins} more points to unlock the full brush pack.`
  showSiteNotice('info', message)
  if (typeof window !== 'undefined') {
    const url = `https://www.yunle.fun/pricing?source=saier-brush&slug=${encodeURIComponent(payload.slug)}&deficit=${payload.deficitCoins}`
    window.open(url, '_blank', 'noopener,noreferrer')
  }
}

const {
  downloadProject: downloadCloudProject,
  failureMessage: cloudFileFailureMessage,
  files: cloudFiles,
  isMember: isYunlefunMember,
  maxBytes: cloudFileMaxBytes,
  quota: cloudFileQuota,
  refreshFiles: refreshCloudFiles,
  removeFile: removeCloudFile,
  renameFile: renameCloudFile,
  status: cloudFileStatus,
  uploadProgress: cloudFileUploadProgress,
  uploadProject: uploadCloudProject,
} = useYunlefunCloudFiles()
const {
  appendOperation: appendCloudRoomOperation,
  createCheckpointSnapshot: createCloudRoomCheckpointSnapshot,
  createRoom: createCloudRoom,
  failureMessage: cloudRoomFailureMessage,
  isReadOnly: isCloudRoomReadOnly,
  joinRoom: joinCloudRoomSnapshot,
  leaveRoom: leaveCloudRoomSession,
  listOperations: listCloudRoomOperations,
  session: cloudRoomSession,
  setMemberRole: setCloudRoomMemberRole,
  setRoomMode: setCloudRoomMode,
  shareUrl: cloudRoomShareUrl,
  status: cloudRoomStatus,
  updatePresence: updateCloudRoomPresence,
  uploadProgress: cloudRoomUploadProgress,
} = useYunlefunCloudRooms()
const {
  bindPainter: bindBrushLibraryPainter,
  brushCount: brushLibraryCount,
  failureMessage: brushLibraryFailureMessage,
  lastSyncedAt: brushLibraryLastSyncedAt,
  loadLocal: loadLocalBrushLibrary,
  saveNow: saveBrushLibraryNow,
  status: brushLibraryStatus,
  syncFromCloud: syncBrushLibraryFromCloud,
} = useYunlefunBrushLibrary()
const {
  canSubmit: canSubmitCloudRoomOperation,
  submitDocumentCommand: submitCloudRoomDocumentCommand,
  submitLayerCommand: submitCloudRoomLayerCommand,
  syncNow: syncCloudRoomOperations,
} = useSiteCloudRoomCollaboration({
  appendOperation: appendCloudRoomOperation,
  createSnapshot: createCloudRoomCheckpointSnapshot,
  createPresence: createCloudRoomPresence,
  listOperations: listCloudRoomOperations,
  onError: showCloudRoomOperationFailure,
  onSnapshotRequired: restoreCloudRoomSnapshot,
  painter,
  refreshLayerThumbnails,
  refreshMemory,
  refreshNavigatorThumbnail: navigatorActions.refreshThumbnail,
  session: cloudRoomSession,
  updatePresence: updateCloudRoomPresence,
})

const editorPlugins = useEditorPlugins()
const watermarkDocuments = useWatermarkDocuments(
  painter,
  error => showSiteNotice('error', '水印', extractErrorMessage(error)),
  canInteractWithWatermark,
)
const watermarkActive = watermarkDocuments.active
const pluginMenuItems = computed(() => editorPlugins.all.map(plugin => ({
  id: plugin.id,
  label: plugin.labels[locale.value],
  enabled: editorPlugins.enabled.value.includes(plugin.id),
})))
const extensionPanels = computed(() => editorPlugins.active.value.map(plugin => ({
  id: plugin.panelId,
  icon: plugin.icon,
})))
watch(editorPlugins.enabled, () => {
  for (const plugin of editorPlugins.all)
    panelVisibility[plugin.panelId] = editorPlugins.enabled.value.includes(plugin.id)
})
watch(watermarkDocuments.drafts.ready, (ready) => {
  if (ready && watermarkDocuments.drafts.recoveries.value.length)
    toggleEditorPlugin('watermark', true)
})
function toggleEditorPlugin(id: string, enabled: boolean): void {
  editorPlugins.toggle(id, enabled)
}

const showDiagnostics = import.meta.env.DEV
const availablePanels = computed<SitePainterPanelId[]>(() => [
  ...(watermarkActive.value ? ['layers' as const] : ['options' as const, 'controls' as const, 'layers' as const, 'navigator' as const]),
  ...(showDiagnostics ? ['diagnostics' as const] : []),
  ...extensionPanels.value.map(panel => panel.id),
])
const { mode: painterShellMode } = useSitePainterShellMode()
const painterShellComponents = {
  desktop: SiteDesktopPainterShell,
  mobile: SiteMobilePainterShell,
} satisfies Record<SitePainterShellMode, typeof SiteDesktopPainterShell | typeof SiteMobilePainterShell>
const painterShellComponent = computed(() => painterShellComponents[painterShellMode.value])
const pageTitle = computed(() => `${text.value.appName} - ${text.value.tagline}`)
const activeLayer = computed(() => layers.value.find(layer => layer.id === activeLayerId.value))
const activeLayerIndex = computed(() => layers.value.findIndex(layer => layer.id === activeLayerId.value))
const canApplyFilter = computed(() => Boolean(activeLayer.value && painter.value && isTiledSurfaceAccessBackend(painter.value.surface)))
const activeTool = computed<SitePainterTool>(() => {
  const tool = state.value?.tool
  return isSitePainterTool(tool) ? tool : 'brush'
})
const toolLabels = computed<Record<SitePainterTool, string>>(() => ({
  brush: text.value.menu.brush,
  drag: text.value.menu.pan,
  eraser: text.value.menu.eraser,
  image: text.value.menu.image,
  selection: text.value.menu.selection,
}))
const toolbarLabels = computed(() => ({
  ...text.value.menu,
  stabilizer: text.value.brushOptions.stabilizer,
}))
const panelLabels = computed<Record<SitePainterPanelId, string>>(() => ({
  ...Object.fromEntries(editorPlugins.all.map(plugin => [plugin.panelId, plugin.labels[locale.value]])),
  controls: text.value.controls.palette,
  diagnostics: text.value.menu.diagnosticsPanel,
  layers: text.value.layers.title,
  navigator: text.value.menu.navigatorPanel,
  options: text.value.menu.brushOptionsPanel,
}))
const panelActionLabels = computed(() => ({
  collapse: text.value.menu.collapsePanel,
  detach: text.value.menu.detachPanel,
  expand: text.value.menu.expandPanel,
  hide: text.value.menu.hidePanel,
}))
const canMoveLayerUp = computed(() => activeLayerIndex.value >= 0 && activeLayerIndex.value < layers.value.length - 1)
const canMoveLayerDown = computed(() => activeLayerIndex.value > 0)
const canRemoveLayer = computed(() => layers.value.length > 1 && Boolean(activeLayer.value))
const hasUnsavedChanges = computed(() => documents.value.some(document => document.dirty))
const unsavedChangesDialogOpen = computed(() => Boolean(unsavedChangesConfirmRequest.value))
const imageFileLabels = computed(() => IMAGE_FILE_MESSAGES[locale.value])

const {
  bindAutosave: bindProjectDraftAutosave,
  clearIfClean: clearProjectDraftIfClean,
  detectLocalDraft: detectLocalProjectDraft,
  discardLocalDraft: discardLocalProjectDraft,
  recoveryMeta: projectDraftRecoveryMeta,
  recoveryOpen: projectDraftRecoveryOpen,
  restoreLocalDraft: restoreLocalProjectDraft,
  saveBeforeNavigation: saveProjectDraftBeforeNavigation,
  saveDraftNow: saveProjectDraftNow,
  writeCurrentDraft: writeCurrentProjectDraft,
} = useSiteProjectDrafts({
  painter,
  locale,
  unknownName: () => text.value.documents.draftRecovery.unknownName,
  notices: {
    saveFailed: () => text.value.notices.projectDraftSaveFailed,
    readFailed: () => text.value.notices.projectDraftReadFailed,
    restoreFailed: () => text.value.notices.projectDraftRestoreFailed,
    clearFailed: () => text.value.notices.projectDraftClearFailed,
  },
  showNotice: showSiteNotice,
  errorMessage: extractErrorMessage,
  isWatermarkManaged: id => watermarkDocuments.isManaged(id),
  saveWatermarkDraft: async () => {
    const workspace = watermarkDocuments.active.value
    if (!workspace)
      return
    await watermarkDocuments.drafts.save(workspace)
    const failure = watermarkDocuments.drafts.status(workspace)?.error
    if (failure)
      throw new Error(failure)
  },
})

const strokeReplay = useSiteStrokeReplay({
  painter,
  activeLayerId,
  strokeReplayCanvas,
  platformAdapter,
  canHandleDrop: () => Boolean(painter.value) && !watermarkActive.value && !activityActive.value && !cloudRoomSession.value,
  labels: () => text.value.recording,
  showNotice: showSiteNotice,
  errorMessage: extractErrorMessage,
})
const brushWorkflow = useSiteBrushWorkflow({
  painter,
  locale,
  platformAdapter,
  marketAccountUid: () => marketAccount.value?.uid,
  getRuntimeAccessToken,
  saveBrushLibraryNow,
  brushLibraryFailureMessage: () => brushLibraryFailureMessage(text.value.cloudFiles),
  notices: () => text.value.notices,
  showNotice: showSiteNotice,
  errorMessage: extractErrorMessage,
})
const printWorkflow = useSitePrintWorkflow({
  painter,
  activePrintTemplate,
  activeTransparentBackground,
  navigatorThumbnail,
  viewport,
  updatePrintTemplateDisplay: documentActions.updatePrintTemplateDisplay,
  setPrintTemplate: documentActions.setPrintTemplate,
})
const layerCommands = useSiteLayerCommands({
  painter,
  layers,
  layerTree,
  activeLayer,
  activeLayerIndex,
  canRemoveLayer,
  canSubmitCloudRoomOperation,
  layerActions,
  defaultLayerName: () => text.value.layers.defaultLayerName,
  defaultGroupName: () => text.value.layers.defaultGroupName,
  ensureCanEdit: ensureCloudRoomCanEdit,
  submitLayerCommand: payload => submitCloudRoomLayerCommand(payload as Parameters<typeof submitCloudRoomLayerCommand>[0]),
})

const {
  pending: imageImportRequest,
  busy: imageFileBusy,
  exportOpen: imageExportOpen,
  exportName: imageExportName,
  exportSize: imageExportSize,
  pick: pickImage,
  importPending: importPendingImage,
  cancelImport: cancelImageImport,
  openExport: openImageExport,
  download: downloadImage,
} = useImageFiles({
  painter,
  canvas: srcCanvas,
  platform: platformAdapter,
  activeDocumentId: () => documents.value.find(document => document.active)?.id,
  canImport: () => !watermarkActive.value && !watermarkDocuments.busy.value && !activityActive.value && !cloudRoomSession.value && !strokeReplay.previewing.value,
  canReceive: canReceiveImage,
  onImported: () => {
    showDocument()
    void refreshLayerThumbnails()
    void navigatorActions.refreshThumbnail()
    void refreshMemory()
  },
  onError: reason => showSiteNotice('error', imageFileLabels.value[reason]),
})

const shortcutsDisabled = computed(() =>
  watermarkDocuments.busy.value
  || aboutDialogOpen.value
  || clientGuideDialogOpen.value
  || Boolean(imageImportRequest.value)
  || imageFileBusy.value
  || imageExportOpen.value
  || printWorkflow.mockup3dOpen.value
  || cloudSyncDialogOpen.value
  || cloudRoomDialogOpen.value
  || keyboardShortcutsDialogOpen.value
  || newCanvasDialogOpen.value
  || projectDraftRecoveryOpen.value
  || strokeReplay.previewing.value
  || unsavedChangesDialogOpen.value,
)
const pluginAvailable = computed(() =>
  Boolean(painter.value)
  && !activityActive.value
  && !cloudRoomSession.value
  && !strokeReplay.previewing.value
  && !shortcutsDisabled.value,
)

function canInteractWithWatermark(): boolean {
  return !activityActive.value && !shortcutsDisabled.value
}
function disposeEditorDocuments(): void {
  watermarkDocuments.dispose()
}
function requestImage(): void {
  if (!shortcutsDisabled.value && !watermarkActive.value)
    void pickImage('place')
}
function canReceiveImage(): boolean {
  return !shortcutsDisabled.value && !activityActive.value && !watermarkActive.value
}

const {
  formatCommandShortcuts,
  resetShortcuts,
} = useSitePainterShortcuts({
  disabled: shortcutsDisabled,
  canRunCommand,
  runCommand: handleMenuCommand,
})
const menuShortcutLabels = computed<Partial<Record<SitePainterCommand, string>>>(() => {
  const labels: Partial<Record<SitePainterCommand, string>> = {}
  for (const definition of SITE_PAINTER_COMMANDS) {
    const shortcut = formatCommandShortcuts(definition.id)
    if (shortcut)
      labels[definition.id] = shortcut
  }
  return labels
})
const shortcutRows = computed<SiteKeyboardShortcutRow[]>(() =>
  SITE_PAINTER_COMMANDS.map(definition => ({
    id: definition.id,
    category: definition.category,
    categoryLabel: text.value.shortcuts.categories[definition.category],
    label: text.value.shortcuts.commands[definition.id],
    shortcutLabel: formatCommandShortcuts(definition.id, text.value.shortcuts.unassigned),
  })),
)
const memoryStatusLabel = computed(() => {
  const snapshot = memory.value
  if (!snapshot || snapshot.riskLevel === 'normal')
    return ''
  return `${text.value.memory.status}: ~${formatBytes(snapshot.totalEstimatedBytes)}`
})
const yunlefunAccountLoading = computed(() =>
  yunlefunStatus.value === 'checking' || yunlefunStatus.value === 'signing-in',
)
const cloudFileErrorMessage = computed(() => cloudFileFailureMessage(text.value.cloudFiles))
const cloudRoomErrorMessage = computed(() => cloudRoomFailureMessage(text.value.cloudRooms))
const cloudRoomDefaultTitle = computed(() => {
  const p = painter.value
  return p ? projectFileName(p.exportProject()) : text.value.appName
})
const brushLibraryErrorMessage = computed(() => brushLibraryFailureMessage(text.value.cloudFiles))
const statusLabel = computed(() => {
  if (!painter.value)
    return text.value.loading
  const toolLabel = toolLabels.value[activeTool.value]
  const layerLabel = activeLayer.value?.label ?? text.value.status.noLayer
  const parts = [
    text.value.status.ready,
    `${text.value.status.tool}: ${toolLabel}`,
    `${text.value.status.layer}: ${layerLabel}`,
  ]
  if (cloudRoomSession.value) {
    parts.push(cloudRoomSession.value.readOnly
      ? text.value.cloudRooms.readOnly
      : text.value.cloudRooms.status)
  }
  if (memoryStatusLabel.value)
    parts.push(memoryStatusLabel.value)
  return parts.join(' · ')
})

useHead(() => ({
  title: pageTitle.value,
  htmlAttrs: { lang: htmlLang.value },
}))

useBeforeUnloadGuard(hasUnsavedChanges, {
  lifecycle: platformAdapter.lifecycle,
  onBeforeUnload: () => {
    const current = painter.value
    if (current)
      void saveProjectDraftNow(current)
  },
})

watch(painter, (current) => {
  bindBrushLibraryPainter(current)
  bindProjectDraftAutosave(current)
  strokeReplay.bind(current)
  if (!current)
    return
  void detectLocalProjectDraft()
  setStabilizerStrength(current.brush.getStabilizerStrength())
  syncBrushLibraryForCurrentAccount(current)
}, { immediate: true })

watch(() => storageAccount.account.value?.uid, () => {
  syncBrushLibraryForCurrentAccount()
})

watch(isCloudRoomReadOnly, (readOnly) => {
  if (readOnly)
    painter.value?.useTool('drag')
})

onMounted(() => {
  installWebDiagnosticsCapture()
  void syncYunlefunSilently()
  void detectCloudRoomLink()
  void brushWorkflow.detectSharedDeepLink()
})

async function handleMenuCommand(command: SitePainterMenuCommand): Promise<void> {
  if (watermarkDocuments.busy.value || await watermarkDocuments.command(command))
    return
  if (isCloudRoomReadOnly.value && isRoomWriteCommand(command)) {
    showCloudRoomReadOnlyNotice()
    return
  }
  if (command === 'file:open-image' || command === 'file:import-image' || command === 'tool:image') {
    if (!cloudRoomSession.value && !activityActive.value)
      await pickImage(command === 'file:open-image' ? 'open' : 'place')
    return
  }
  if (command.startsWith('tool:')) {
    painter.value?.useTool(command.slice(5) as SitePainterTool)
    return
  }

  switch (command) {
    case 'app:keyboard-shortcuts':
      keyboardShortcutsDialogOpen.value = true
      break
    case 'brush:size-down':
      painter.value?.brushSizeDown()
      break
    case 'brush:size-up':
      painter.value?.brushSizeUp()
      break
    case 'file:new':
      createNewCanvas()
      break
    case 'file:open-project':
      await openProject()
      break
    case 'file:save-project':
      await saveProject()
      break
    case 'file:cloud-sync':
      openCloudSyncDialog()
      break
    case 'file:cloud-room':
      openCloudRoomDialog()
      break
    case 'file:import-brush':
      await brushWorkflow.importBrushPreset()
      break
    case 'brush:open-studio':
      brushWorkflow.openStudio()
      break
    case 'brush:open-marketplace':
      brushWorkflow.openMarketplace()
      break
    case 'file:export-preview':
      await previewExport()
      break
    case 'file:download':
      openImageExport()
      break
    case 'edit:undo':
      painter.value?.history.undo()
      break
    case 'edit:redo':
      painter.value?.history.redo()
      break
    case 'view:zoom-in':
      painter.value?.zoomIn()
      break
    case 'view:zoom-out':
      painter.value?.zoomOut()
      break
    case 'view:reset':
      painter.value?.resetViewport()
      break
    case 'selection:cancel':
      painter.value?.cancelSelection()
      break
    case 'filter:repeat':
      if (lastFilterCommand.value)
        await applyLayerFilter(lastFilterCommand.value)
      break
    case 'filter:grayscale':
    case 'filter:invert':
      await applyLayerFilter(command)
      break
    case 'layer:add':
      layerCommands.addLayer()
      break
    case 'layer:add-group':
      layerCommands.addGroup()
      break
    case 'layer:move-up':
      layerCommands.moveActiveLayer(1)
      break
    case 'layer:move-down':
      layerCommands.moveActiveLayer(-1)
      break
    case 'layer:remove':
      layerCommands.removeActiveLayer()
      break
    case 'recording:toggle':
      strokeReplay.toggle()
      break
    case 'recording:replay-last':
      await strokeReplay.replayLast()
      break
    case 'recording:clear':
      strokeReplay.clear()
      break
    case 'recording:export-log':
      await strokeReplay.exportLog()
      break
    case 'recording:import-log':
      await strokeReplay.importLog()
      break
    case 'recording:apply-to-canvas':
      strokeReplay.applyToCanvas()
      break
    case 'recording:play':
      await strokeReplay.start()
      break
    case 'recording:pause':
      strokeReplay.stop()
      break
    case 'recording:seek-start':
      await strokeReplay.seek(0)
      break
    case 'recording:step-forward':
      await strokeReplay.stepForward()
      break
    case 'recording:close-preview':
      strokeReplay.stop()
      strokeReplay.closePreview()
      break
  }
}

async function loginWithYunlefun(): Promise<void> {
  await signInWithYunlefunPreservingDraft()
}
async function loginWithYunlefunForCloudSync(): Promise<void> {
  const ok = await storageAccount.signIn('interactive', { beforeRedirect: saveCurrentDraftBeforeLogin })
  if (ok) {
    await refreshCloudFiles()
    await syncBrushLibraryForCurrentAccount()
  }
}
async function loginWithYunlefunForCloudRoom(): Promise<void> {
  const ok = await signInWithYunlefunPreservingDraft()
  if (ok && pendingCloudRoomLink.value)
    await joinCloudRoom(pendingCloudRoomLink.value)
}
async function signInWithYunlefunPreservingDraft(): Promise<boolean> {
  return signInWithYunlefun('interactive', { beforeRedirect: saveCurrentDraftBeforeLogin })
}
async function saveCurrentDraftBeforeLogin(): Promise<void> {
  if (painter.value)
    await saveProjectDraftBeforeNavigation(painter.value)
}

async function detectCloudRoomLink(): Promise<void> {
  if (!import.meta.client)
    return
  const href = window.location.href
  if (!parseCloudRoomLink(href))
    return
  pendingCloudRoomLink.value = href
  cloudRoomDialogOpen.value = true
  if (isYunlefunAuthenticated.value)
    await joinCloudRoom(href)
}
function openCloudRoomDialog(): void {
  if (!watermarkActive.value && !watermarkDocuments.busy.value)
    cloudRoomDialogOpen.value = true
}
async function createCloudRoomFromCurrent(title: string): Promise<void> {
  const p = painter.value
  if (!p)
    return
  const result = await createCloudRoom(p.exportProject(), { title, visibility: 'link' })
  if (result.ok)
    showSiteNotice('info', text.value.cloudRooms.status, result.session?.room.title)
}
async function joinCloudRoom(link: string): Promise<void> {
  const p = painter.value
  if (!p)
    return
  const result = await joinCloudRoomSnapshot(link)
  if (!result.ok || !result.project)
    return
  try {
    p.importProject(result.project, { activate: true })
    p.markDocumentSaved()
    p.useTool('drag')
    pendingCloudRoomLink.value = ''
    await syncCloudRoomOperations()
  }
  catch (error) {
    console.error('Failed to import cloud room snapshot.', error)
    showProjectImportFailure('invalid-project')
  }
}
async function restoreCloudRoomSnapshot(project: SaierProjectFile, revision: number): Promise<void> {
  const p = painter.value
  if (!p)
    return
  try {
    p.importProject(project, { activate: true })
    p.markDocumentSaved()
    p.useTool('drag')
    await Promise.all([
      refreshLayerThumbnails(),
      refreshMemory(),
      navigatorActions.refreshThumbnail(),
    ])
    showSiteNotice('info', text.value.cloudRooms.status, `Snapshot r${revision}`)
  }
  catch (error) {
    console.error('Failed to restore cloud room snapshot.', error)
    showProjectImportFailure('invalid-project')
  }
}
function createCloudRoomPresence(): Record<string, unknown> {
  return {
    activeDocumentId: painter.value?.getActiveDocumentId(),
    activeLayerId: activeLayerId.value ?? undefined,
    tool: activeTool.value,
  }
}
async function shareCloudRoom(): Promise<void> {
  const url = cloudRoomShareUrl.value
  if (!url)
    return
  try {
    if (await platformAdapter.share({ title: text.value.cloudRooms.shareTitle, url }))
      return
    if (!import.meta.client || !navigator.clipboard) {
      showSiteNotice('error', text.value.cloudRooms.errorTitle, text.value.cloudRooms.copyFailed)
      return
    }
    await navigator.clipboard.writeText(url)
    showSiteNotice('info', text.value.cloudRooms.copySucceeded)
  }
  catch (error) {
    console.error('Failed to share cloud room link.', error)
    showSiteNotice('error', text.value.cloudRooms.errorTitle, text.value.cloudRooms.shareFailed)
  }
}
function leaveCloudRoom(): void {
  leaveCloudRoomSession()
  pendingCloudRoomLink.value = ''
}
async function updateCloudRoomMemberRole(options: SetRoomMemberRoleOptions): Promise<void> {
  const result = await setCloudRoomMemberRole(options)
  if (!result.ok)
    showCloudRoomOperationFailure()
  else
    showSiteNotice('info', text.value.cloudRooms.status, result.session?.room.title)
}
async function updateCloudRoomMode(options: SetRoomModeOptions): Promise<void> {
  const result = await setCloudRoomMode(options)
  if (!result.ok)
    showCloudRoomOperationFailure()
  else
    showSiteNotice('info', text.value.cloudRooms.status, result.session?.room.title)
}

function closePreview(): void {
  exportPreview.value = undefined
}
function createNewCanvas(): void {
  if (watermarkDocuments.busy.value || !ensureCloudRoomCanEdit())
    return
  closePreview()
  newCanvasDialogOpen.value = true
}
async function clearActiveCanvas(): Promise<void> {
  const p = painter.value
  if (!p || !ensureCloudRoomCanEdit() || !await confirmDiscardUnsavedDocument())
    return
  p.clearCanvas()
  void submitCloudRoomDocumentCommand({ command: 'clear-canvas' })
}
function openCloudSyncDialog(): void {
  if (watermarkActive.value || watermarkDocuments.busy.value)
    return
  cloudSyncDialogOpen.value = true
  if (storageAuthenticated.value)
    void refreshCloudFiles()
}
async function syncBrushLibraryForCurrentAccount(current = painter.value): Promise<void> {
  if (!current)
    return
  if (storageAuthenticated.value) {
    const result = await syncBrushLibraryFromCloud(current)
    if (result.ok)
      await refreshCloudFiles()
  }
  else {
    loadLocalBrushLibrary(current)
  }
}
async function syncBrushLibraryNow(): Promise<void> {
  const current = painter.value
  if (!current)
    return
  if (!storageAuthenticated.value) {
    await loginWithYunlefunForCloudSync()
    return
  }
  await saveBrushLibraryNow(current)
  await syncBrushLibraryForCurrentAccount(current)
}
function openClientGuideDialog(): void {
  aboutDialogOpen.value = false
  clientGuideDialogOpen.value = true
}
function createCanvasDocument(request: SiteNewCanvasRequest): void {
  documentActions.create({
    name: request.name,
    width: request.width,
    height: request.height,
    ...(request.dpi !== undefined ? { dpi: request.dpi } : {}),
    ...(request.transparentBackground !== undefined ? { transparentBackground: request.transparentBackground } : {}),
    ...(request.printTemplate !== undefined ? { printTemplate: request.printTemplate } : {}),
    defaultLayerLabel: layerCommands.layerLabel(1),
  })
  if (request.enableSoftProof !== undefined)
    printWorkflow.softProofEnabled.value = request.enableSoftProof
  showDocument()
  newCanvasDialogOpen.value = false
}

async function openProject(): Promise<void> {
  const p = painter.value
  if (!p)
    return
  const file = await platformAdapter.openFile({ accept: '.saier.project.json,.json,application/json' })
  if (!file)
    return
  let rawProject = ''
  try {
    rawProject = await file.text()
  }
  catch (error) {
    console.error('Failed to read Saier project file.', error)
    showProjectImportFailure('read-failed')
    return
  }
  let project: SaierProjectFile
  try {
    project = JSON.parse(rawProject) as SaierProjectFile
  }
  catch (error) {
    console.error('Failed to parse Saier project file.', error)
    showProjectImportFailure('invalid-json')
    return
  }
  try {
    p.importProject(project, { activate: true })
  }
  catch (error) {
    console.error('Failed to import Saier project file.', error)
    showProjectImportFailure('invalid-project')
  }
}

async function saveProject(): Promise<void> {
  const p = painter.value
  if (!p)
    return
  try {
    await writeCurrentProjectDraft(p)
    p.markDocumentSaved()
  }
  catch (error) {
    console.error('Failed to save Saier project locally.', error)
    showSiteNotice('error', text.value.notices.projectDraftSaveFailed, extractErrorMessage(error))
  }
}

async function uploadCurrentProjectToCloud(): Promise<void> {
  const p = painter.value
  if (!p)
    return
  const documentId = p.getActiveDocumentId()
  await saveProjectDraftNow(p)
  const project = p.exportProject()
  const result = await uploadCloudProject(project, { name: projectFileName(project) })
  if (result.ok) {
    if (result.file)
      cloudProjectDocuments.bind(result.file.id, documentId)
    p.markDocumentSaved()
    await clearProjectDraftIfClean(p)
  }
}

async function loadCloudProject(file: YunlefunCloudFile): Promise<void> {
  const p = painter.value
  if (!p)
    return
  const openDocumentId = cloudProjectDocuments.resolve(file.id, documents.value.map(document => document.id))
  if (openDocumentId) {
    p.switchDocument(openDocumentId)
    cloudSyncDialogOpen.value = false
    return
  }
  if (!cloudProjectDocuments.beginLoading(file.id))
    return
  try {
    const result = await downloadCloudProject(file)
    if (!result.ok || !result.project)
      return
    try {
      const imported = p.importProject(result.project, { activate: true })
      cloudProjectDocuments.bind(file.id, imported.id)
      cloudSyncDialogOpen.value = false
    }
    catch (error) {
      console.error('Failed to import cloud Saier project file.', error)
      showProjectImportFailure('invalid-project')
    }
  }
  finally {
    cloudProjectDocuments.finishLoading(file.id)
  }
}

async function deleteCloudProject(file: YunlefunCloudFile): Promise<void> {
  const result = await removeCloudFile(file)
  if (result.ok)
    cloudProjectDocuments.removeFile(file.id)
}

function showProjectImportFailure(reason: ProjectImportFailureReason): void {
  const messages: Record<ProjectImportFailureReason, string> = {
    'read-failed': text.value.notices.projectImportReadFailed,
    'invalid-json': text.value.notices.projectImportInvalidJson,
    'invalid-project': text.value.notices.projectImportInvalidProject,
  }
  showSiteNotice('error', text.value.notices.projectImportFailed, messages[reason])
}

function showUnavailableBrushPresetNotice(payload: UnavailableBrushPresetPayload): void {
  const reason = payload.reason === 'missing-engine'
    ? text.value.notices.brushPresetMissingEngine
    : text.value.notices.brushPresetRequiresSampler
  showSiteNotice('warning', text.value.notices.brushPresetUnavailable, `${payload.presetName}: ${reason}`)
}

async function applyLayerFilter(command: SitePainterFilterCommand): Promise<void> {
  if (!ensureCloudRoomCanEdit())
    return
  const p = painter.value
  const layerId = activeLayerId.value
  if (!p || !layerId || !isTiledSurfaceAccessBackend(p.surface))
    return
  const patch = createLayerFilterPatch(layerId, p.surface.getSurface(layerId), command)
  if (!patch)
    return
  p.recordStrokePatch(patch)
  p.flushSurfaceUploads()
  lastFilterCommand.value = command
  await Promise.all([
    refreshLayerThumbnails([layerId]),
    refreshMemory(),
  ])
}

async function previewExport(): Promise<void> {
  painter.value?.confirmTransform()
  const dataUrl = await painter.value?.extractCanvas('base64', { mode: 'content' })
  if (typeof dataUrl === 'string')
    exportPreview.value = dataUrl
}

function setActiveLayerVisible(visible: boolean): void {
  if (watermarkActive.value || watermarkDocuments.busy.value)
    return
  const layer = activeLayer.value
  if (layer)
    layerCommands.setLayerVisible(layer.id, visible)
}

function setColorSectionVisible(sectionId: SitePainterColorSectionId, visible: boolean): void {
  colorSectionVisibility[sectionId] = visible
}
function setPanelVisible(panelId: SitePainterPanelId, visible: boolean): void {
  panelVisibility[panelId] = visible
  const plugin = editorPlugins.all.find(item => item.panelId === panelId)
  if (plugin)
    editorPlugins.toggle(plugin.id, visible)
}
function setStabilizerStrength(strength: number): void {
  const next = Number.isFinite(strength) ? Math.max(0, Math.min(15, Math.round(strength))) : 0
  stabilizerStrength.value = next
  painter.value?.brush.setStabilizerStrength(next)
  painter.value?.eraser.setStabilizerStrength(next)
}

function switchDocument(id: string): void {
  documentActions.switch(id)
  showDocument()
}
function switchWorkspaceTab(tab: SiteWorkspaceTab): void {
  if (watermarkDocuments.busy.value)
    return
  if (tab.kind === 'activity')
    showActivity()
  else
    switchDocument(tab.documentId)
}
async function closeWorkspaceTab(tab: SiteWorkspaceTab): Promise<void> {
  if (watermarkDocuments.busy.value)
    return
  if (tab.kind === 'activity') {
    showDocument()
    await router.replace({ path: '/' })
    return
  }
  await closeDocument(tab.documentId)
}
async function openActivity(pluginId: string): Promise<void> {
  if (watermarkDocuments.busy.value || !isSiteActivityPluginType(pluginId))
    return
  if (props.activityRequest?.type === pluginId) {
    showActivity()
    return
  }
  await router.push(createSiteActivityLocation({ type: pluginId as SiteActivityPluginType }))
}
async function closeActivity(): Promise<void> {
  showDocument()
  await router.replace({ path: '/' })
}
async function closeDocument(id: string): Promise<void> {
  if (!ensureCloudRoomCanEdit() || !await confirmDiscardUnsavedDocument(id))
    return
  documentActions.close(id)
  cloudProjectDocuments.unbindDocument(id)
}
async function confirmDiscardUnsavedDocument(id?: string): Promise<boolean> {
  const document = id
    ? documents.value.find(item => item.id === id)
    : documents.value.find(item => item.active)
  if (!document?.dirty)
    return true
  if (unsavedChangesConfirmRequest.value)
    return false
  return new Promise((resolve) => {
    unsavedChangesConfirmRequest.value = { resolve }
  })
}
function resolveUnsavedChangesConfirmation(confirmed: boolean): void {
  const request = unsavedChangesConfirmRequest.value
  unsavedChangesConfirmRequest.value = undefined
  request?.resolve(confirmed)
}

function ensureCloudRoomCanEdit(): boolean {
  if (!isCloudRoomReadOnly.value)
    return true
  showCloudRoomReadOnlyNotice()
  return false
}
function showCloudRoomReadOnlyNotice(): void {
  showSiteNotice('warning', text.value.cloudRooms.readOnlyTitle, text.value.cloudRooms.readOnlyBlocked)
}
function showCloudRoomOperationFailure(): void {
  showSiteNotice('error', text.value.cloudRooms.errorTitle, cloudRoomErrorMessage.value || text.value.cloudRooms.backendUnavailable)
}

function isRoomWriteCommand(command: SitePainterCommand): boolean {
  return command !== 'app:keyboard-shortcuts'
    && command !== 'file:cloud-room'
    && command !== 'file:download'
    && command !== 'file:export-preview'
    && command !== 'file:save-project'
    && command !== 'recording:clear'
    && command !== 'recording:export-log'
    && command !== 'recording:import-log'
    && command !== 'recording:apply-to-canvas'
    && command !== 'recording:pause'
    && command !== 'recording:play'
    && command !== 'recording:step-forward'
    && command !== 'recording:replay-last'
    && command !== 'recording:close-preview'
    && command !== 'recording:seek-start'
    && command !== 'recording:toggle'
    && command !== 'view:reset'
    && command !== 'view:zoom-in'
    && command !== 'view:zoom-out'
    && command !== 'tool:drag'
}

function canRunCommand(command: SitePainterCommand): boolean {
  if (watermarkDocuments.busy.value || !watermarkDocuments.allows(command))
    return false
  if (command === 'app:keyboard-shortcuts')
    return true
  if (!painter.value)
    return false
  if (isCloudRoomReadOnly.value && isRoomWriteCommand(command))
    return false
  if (command === 'file:open-image' || command === 'file:import-image' || command === 'tool:image')
    return !cloudRoomSession.value && !activityActive.value
  if (command.startsWith('tool:'))
    return true

  switch (command) {
    case 'edit:undo':
      return state.value?.history.canUndo ?? false
    case 'edit:redo':
      return state.value?.history.canRedo ?? false
    case 'filter:repeat':
      return canApplyFilter.value && Boolean(lastFilterCommand.value)
    case 'filter:grayscale':
    case 'filter:invert':
      return canApplyFilter.value
    case 'layer:move-up':
      return canMoveLayerUp.value
    case 'layer:move-down':
      return canMoveLayerDown.value
    case 'layer:remove':
      return canRemoveLayer.value
    case 'recording:replay-last':
      return strokeReplay.canReplay.value
    case 'recording:clear':
    case 'recording:export-log':
    case 'recording:apply-to-canvas':
      return strokeReplay.count.value > 0
    case 'recording:play':
    case 'recording:step-forward':
      return strokeReplay.canReplay.value && strokeReplay.position.value < strokeReplay.count.value
    case 'recording:pause':
      return strokeReplay.playing.value
    case 'recording:close-preview':
      return strokeReplay.previewing.value
    case 'recording:seek-start':
      return strokeReplay.position.value > 0
    default:
      return true
  }
}

function isSitePainterTool(tool: unknown): tool is SitePainterTool {
  return tool === 'brush'
    || tool === 'drag'
    || tool === 'eraser'
    || tool === 'image'
    || tool === 'selection'
}

function formatBytes(bytes: number): string {
  if (bytes < 1024)
    return `${bytes} B`
  const units = ['KiB', 'MiB', 'GiB']
  let value = bytes / 1024
  let unit = units[0]!
  for (let index = 1; index < units.length && value >= 1024; index++) {
    value /= 1024
    unit = units[index]!
  }
  return `${value >= 10 ? Math.round(value) : value.toFixed(1)} ${unit}`
}

installSiteCloudRoomE2eBridge({
  activeLayerId,
  addLayer: layerCommands.addLayer,
  cloudRoomSession,
  ensureCloudRoomCanEdit,
  isCloudRoomReadOnly,
  layers,
  painter,
  refreshLayerThumbnails: () => refreshLayerThumbnails(),
  refreshMemory,
  refreshNavigatorThumbnail: navigatorActions.refreshThumbnail,
  siteNotices,
  syncCloudRoomOperations,
})
</script>

<template>
  <component
    :is="painterShellComponent"
    :app-name="text.appName"
    :available-panels="availablePanels"
    :extension-panels="extensionPanels"
    :close-preview-label="text.closePreview"
    :export-preview="exportPreview"
    :export-preview-label="text.exportPreview"
    :current-locale-label="currentLocaleOption.shortLabel"
    :locale="locale"
    :locale-options="localeOptions"
    :language-label="text.language"
    :loading="!painter"
    :loading-label="text.loading"
    :panel-action-labels="panelActionLabels"
    :panel-labels="panelLabels"
    :panel-visibility="panelVisibility"
    :status-label="statusLabel"
    :tagline="text.tagline"
    :workspace-kind="activityActive ? 'activity' : 'document'"
    @close-preview="closePreview"
    @set-locale="setLocale"
    @set-panel-visible="setPanelVisible"
  >
    <template #account>
      <button type="button" class="site-preview-pill" @click="openClientGuideDialog">
        <span class="i-ph-desktop" aria-hidden="true" />
        <span>{{ text.webPreviewBanner.badge }}</span>
      </button>
      <SiteAccountButton
        :display-name="yunlefunDisplayName"
        :error-message="yunlefunErrorMessage"
        :is-authenticated="isYunlefunAuthenticated"
        :is-in-native-app="isInYunlefunApp"
        :labels="text.account"
        :loading="yunlefunAccountLoading"
        settings-href="https://yunle.fun/settings"
        @login="loginWithYunlefun"
      />
    </template>

    <template #theme>
      <SiteThemeSwitcher
        :appearance-label="text.menu.appearance"
        :dark-label="text.menu.themeDark"
        :light-label="text.menu.themeLight"
        :preference="themePreference"
        :system-label="text.menu.themeSystem"
        @set-theme-preference="setThemePreference"
      />
    </template>

    <template #menubar>
      <SitePainterMenubar
        :activity-menu-items="activityMenuItems"
        :editor-plugins="pluginMenuItems"
        :active-layer-visible="activeLayer?.visible ?? false"
        :active-tool="activeTool"
        :available-panels="availablePanels"
        :can-apply-filter="!watermarkActive && canApplyFilter"
        :can-move-layer-down="!watermarkActive && canMoveLayerDown"
        :can-move-layer-up="!watermarkActive && canMoveLayerUp"
        :can-redo="state?.history.canRedo ?? false"
        :can-remove-layer="!watermarkActive && canRemoveLayer"
        :can-repeat-filter="Boolean(lastFilterCommand)"
        :can-undo="state?.history.canUndo ?? false"
        :color-section-visibility="colorSectionVisibility"
        :disabled="!painter || activityActive || watermarkDocuments.busy.value"
        :has-active-layer="!watermarkActive && Boolean(activeLayer)"
        :labels="text.menu"
        :locale="locale"
        :locale-options="localeOptions"
        :panel-visibility="panelVisibility"
        :shortcuts="menuShortcutLabels"
        :theme-preference="themePreference"
        :active-print-template="activePrintTemplate"
        :soft-proof-enabled="printWorkflow.softProofEnabled.value"
        @toggle-editor-plugin="toggleEditorPlugin"
        @toggle-print-guides="printWorkflow.toggleGuides"
        @toggle-print-mask="printWorkflow.toggleMask"
        @toggle-soft-proof="printWorkflow.toggleSoftProof"
        @open-print-mockup3d="printWorkflow.openMockup3d"
        @clear-print-template="printWorkflow.clearTemplate"
        @command="handleMenuCommand"
        @open-about="aboutDialogOpen = true"
        @open-client-guide="openClientGuideDialog"
        @export-diagnostics="downloadWebDiagnosticsFile()"
        @open-activity="openActivity"
        @set-active-layer-visible="setActiveLayerVisible"
        @set-color-section-visible="setColorSectionVisible"
        @set-locale="setLocale"
        @set-panel-visible="setPanelVisible"
        @set-theme-preference="setThemePreference"
      />
    </template>

    <template #toolbar>
      <div
        ref="toolbarStack"
        class="site-painter-toolbar-stack"
        :class="{ 'can-scroll-right': canScrollToolbarRight }"
        :aria-label="toolbarLabels.tools"
        role="region"
        tabindex="0"
      >
        <WatermarkEditorToolbar
          v-if="watermarkActive"
          :active-tool="activeTool"
          :busy="watermarkDocuments.busy.value"
          :can-undo="watermarkDocuments.state.value?.canUndo ?? false"
          :can-redo="watermarkDocuments.state.value?.canRedo ?? false"
          @command="handleMenuCommand"
          @settings="toggleEditorPlugin('watermark', true)"
        />
        <SitePainterToolbar
          v-else
          :active-tool="activeTool"
          :can-redo="state?.history.canRedo ?? false"
          :can-replay-recording="strokeReplay.canReplay.value"
          :can-undo="state?.history.canUndo ?? false"
          :disabled="!painter"
          :labels="toolbarLabels"
          :recording-count="strokeReplay.count.value"
          :recording-enabled="strokeReplay.enabled.value"
          :stabilizer-strength="stabilizerStrength"
          @command="handleMenuCommand"
          @update:stabilizer-strength="setStabilizerStrength"
        />
        <SiteStrokeReplayControls
          v-if="!watermarkActive"
          :count="strokeReplay.count.value"
          :disabled="!painter"
          :labels="text.recording"
          :playing="strokeReplay.playing.value"
          :position="strokeReplay.position.value"
          :previewing="strokeReplay.previewing.value"
          :speed="strokeReplay.speed.value"
          @command="handleMenuCommand"
          @seek="strokeReplay.seek"
          @update:speed="strokeReplay.setSpeed"
        />
      </div>
    </template>

    <template #documents>
      <SiteWorkspaceTabs
        :disabled="!painter || watermarkDocuments.busy.value"
        :labels="text.documents"
        :tabs="workspaceTabs"
        @new="createNewCanvas"
        @switch="switchWorkspaceTab"
        @close="closeWorkspaceTab"
      />
      <div
        v-if="!webPreviewBannerDismissed"
        class="site-preview-banner"
        role="region"
        :aria-label="text.webPreviewBanner.title"
      >
        <span class="site-preview-banner__dot" aria-hidden="true" />
        <span class="site-preview-banner__message">
          {{ text.webPreviewBanner.message }}
        </span>
        <button type="button" class="site-preview-banner__cta" @click="openClientGuideDialog">
          {{ text.webPreviewBanner.compareAction }}
        </button>
        <button
          type="button"
          class="site-preview-banner__dismiss"
          :aria-label="text.webPreviewBanner.dismiss"
          :title="text.webPreviewBanner.dismiss"
          @click="webPreviewBannerDismissed = true"
        >
          <span class="i-ph-x" aria-hidden="true" />
        </button>
      </div>
    </template>

    <template #canvas>
      <div ref="workspaceMount" class="site-main-surface-host" />
    </template>

    <template #options>
      <template v-if="painter && panelVisibility.options">
        <PainterTransformBar
          v-if="state?.tool === 'selection' && painter.getTransformSelection()"
          :painter="painter"
        />
        <PainterOptionsBar
          v-else
          :painter="painter"
          :labels="text.brushOptions"
          :stabilizer-strength="stabilizerStrength"
          can-open-studio
          can-open-marketplace
          @open-studio="brushWorkflow.openStudio()"
          @open-marketplace="brushWorkflow.openMarketplace()"
          @unavailable-preset="showUnavailableBrushPresetNotice"
          @update:stabilizer-strength="setStabilizerStrength"
        />
      </template>
    </template>

    <template #controls>
      <PainterControls
        v-if="painter && panelVisibility.controls"
        color-panel-mode="inline"
        :color-sections="colorSectionVisibility"
        guard-clear
        :painter="painter"
        :labels="text.controls"
        mode="palette"
        @clear="clearActiveCanvas"
        @extract="exportPreview = $event"
      />
    </template>

    <template #panel-actions="{ panelId }">
      <template v-if="painter && !watermarkActive && panelId === 'layers'">
        <PainterIconButton size="sm" :title="text.layers.addGroup" icon="i-ph-folder-plus" @pointerdown.stop @click.stop="layerCommands.addGroup()" />
        <PainterIconButton size="sm" :title="text.layers.addLayer" icon="i-ph-plus" @pointerdown.stop @click.stop="layerCommands.addLayer()" />
      </template>
      <template v-if="painter && panelId === 'navigator'">
        <PainterIconButton size="sm" :title="text.navigator.refresh" icon="i-ph-arrows-clockwise" @pointerdown.stop @click.stop="navigatorActions.refreshThumbnail()" />
        <PainterIconButton size="sm" :title="text.navigator.resetView" icon="i-ph-crosshair" @pointerdown.stop @click.stop="navigatorActions.reset()" />
      </template>
    </template>

    <template #layers>
      <WatermarkLayerList v-if="watermarkActive" :host="watermarkDocuments" />
      <PainterLayerPanel
        v-if="!watermarkActive && painter && panelVisibility.layers"
        :show-header="painterShellMode === 'mobile'"
        :layers="layers"
        :layer-tree="layerTree"
        :active-layer-id="activeLayerId"
        :thumbnails="layerThumbnails"
        :mask-thumbnails="layerMaskThumbnails"
        :paint-target="paintTarget"
        :labels="text.layers"
        @add="layerCommands.addLayer"
        @add-group="layerCommands.addGroup"
        @remove="layerCommands.removeLayer"
        @move="layerCommands.moveLayer"
        @move-node="layerCommands.moveLayerNode"
        @select="layerActions.setActive"
        @ungroup="layerCommands.ungroupLayer"
        @update:visible="layerCommands.setLayerVisible"
        @update:opacity="layerCommands.setLayerOpacity"
        @update:blend-mode="layerCommands.setLayerBlendMode"
        @update:label="layerCommands.setLayerLabel"
        @update:lock-alpha="layerCommands.setLayerLockAlpha"
        @update:clip="layerCommands.setLayerClip"
        @add-mask="layerCommands.addLayerMask"
        @remove-mask="layerCommands.removeLayerMask"
        @update:mask-enabled="layerCommands.setLayerMaskEnabled"
        @update:paint-target="layerActions.setPaintTarget"
        @update:group-collapsed="layerCommands.setLayerGroupCollapsed"
      />
    </template>

    <template #navigator>
      <PainterNavigator
        v-if="painter && panelVisibility.navigator"
        :show-header="painterShellMode === 'mobile'"
        :thumbnail="navigatorThumbnail"
        :viewport="viewport"
        :labels="text.navigator"
        @center="navigatorActions.setCenter"
        @refresh="navigatorActions.refreshThumbnail"
        @reset="navigatorActions.reset"
      />
    </template>

    <template v-for="plugin in editorPlugins.active.value" :key="plugin.id" #[plugin.panelId]>
      <component :is="editorPlugins.components[plugin.id]" :painter="painter" :host="watermarkDocuments" :available="pluginAvailable" />
    </template>

    <template #diagnostics>
      <SitePainterDiagnostics
        v-if="showDiagnostics && panelVisibility.diagnostics && (memory || input)"
        :memory="memory"
        :input="input"
        :labels="text.memory"
      />
    </template>
  </component>

  <!-- Keep the Painter view and activity instances alive when the responsive shell changes. -->
  <div id="saier-surface-staging" hidden />
  <Teleport defer :to="workspaceMount ?? '#saier-surface-staging'">
    <SiteActivityWorkspaceSurface
      :active="activityActive"
      :request="activityRequest"
      @exit="closeActivity"
    >
      <template #document>
        <canvas
          ref="srcCanvas"
          tabindex="0"
          aria-label="Saier 主画布"
          :class="{ 'is-cmyk-soft-proof': printWorkflow.softProofEnabled.value }"
        />
        <SitePrintTemplateOverlay
          :template="activePrintTemplate"
          :viewport="viewport"
          :soft-proof-enabled="printWorkflow.softProofEnabled.value"
          :transparent-background="activeTransparentBackground"
          :locale="locale"
          :die-cut-path="printWorkflow.acrylicDieCutPath.value"
          :die-cut-enabled="printWorkflow.acrylicDieCutEnabled.value"
          @toggle-guides="printWorkflow.toggleGuides"
          @toggle-mask="printWorkflow.toggleMask"
          @toggle-soft-proof="printWorkflow.toggleSoftProof"
          @toggle-die-cut="printWorkflow.toggleAcrylicDieCut"
          @open3d-mockup="printWorkflow.openMockup3d"
          @clear-template="printWorkflow.clearTemplate"
        />
        <div v-if="watermarkDocuments.busy.value" class="site-stroke-replay-blocker" role="status">
          正在处理水印图层…
        </div>
        <canvas
          v-show="strokeReplay.previewing.value"
          ref="strokeReplayCanvas"
          aria-hidden="true"
          class="site-stroke-replay-canvas"
        />
        <div
          v-if="strokeReplay.previewing.value"
          class="site-stroke-replay-blocker"
          role="status"
        >
          <span class="site-stroke-replay-badge">
            <span class="i-ph-play-circle" />
            {{ text.recording.previewActive }}
          </span>
        </div>
      </template>
    </SiteActivityWorkspaceSurface>
  </Teleport>

  <SiteNoticeStack
    :close-label="text.notices.close"
    :notices="siteNotices"
    @close="closeSiteNotice"
  />

  <SiteProjectDraftRecoveryDialog
    v-if="projectDraftRecoveryOpen"
    :open="projectDraftRecoveryOpen"
    :labels="text.documents.draftRecovery"
    :meta="projectDraftRecoveryMeta"
    @discard="discardLocalProjectDraft"
    @restore="restoreLocalProjectDraft"
  />

  <SiteImageImportDialog
    v-if="imageImportRequest"
    :request="imageImportRequest"
    :busy="imageFileBusy"
    :labels="imageFileLabels"
    @close="cancelImageImport"
    @import="importPendingImage"
  />

  <SiteImageExportDialog
    v-if="imageExportOpen"
    :open="imageExportOpen"
    :busy="imageFileBusy"
    :name="imageExportName"
    :size="imageExportSize"
    :labels="imageFileLabels"
    @close="imageExportOpen = false"
    @download="downloadImage"
  />

  <SiteNewCanvasDialog
    v-if="newCanvasDialogOpen"
    :open="newCanvasDialogOpen"
    :next-index="documents.length + 1"
    :labels="text.documents"
    :locale="locale"
    @close="newCanvasDialogOpen = false"
    @create="createCanvasDocument"
  />

  <SitePrintMockup3DModal
    v-if="printWorkflow.mockup3dOpen.value"
    :template="activePrintTemplate"
    :soft-proof-enabled="printWorkflow.softProofEnabled.value"
    :transparent-background="activeTransparentBackground"
    :locale="locale"
    :is-dark="resolvedTheme === 'dark'"
    :capture-artwork="printWorkflow.captureMockupArtwork"
    @close="printWorkflow.closeMockup3d"
  />

  <SiteConfirmDialog
    v-if="unsavedChangesDialogOpen"
    :open="unsavedChangesDialogOpen"
    :title="text.documents.unsavedChangesTitle"
    :message="text.documents.unsavedChangesConfirm"
    :cancel-label="text.documents.cancel"
    :confirm-label="text.documents.discardChanges"
    @cancel="resolveUnsavedChangesConfirmation(false)"
    @confirm="resolveUnsavedChangesConfirmation(true)"
  />

  <SiteKeyboardShortcutsDialog
    v-if="keyboardShortcutsDialogOpen"
    :open="keyboardShortcutsDialogOpen"
    :labels="text.shortcuts"
    :rows="shortcutRows"
    @close="keyboardShortcutsDialogOpen = false"
    @reset-defaults="resetShortcuts"
  />

  <SiteAboutDialog
    v-if="aboutDialogOpen"
    :app-name="text.appName"
    :client-guide-label="text.webPreviewBanner.compareAction"
    :labels="text.about"
    :open="aboutDialogOpen"
    :version="siteVersion"
    @close="aboutDialogOpen = false"
    @open-client-guide="openClientGuideDialog"
  />

  <SiteClientGuideDialog
    v-if="clientGuideDialogOpen"
    download-href="https://www.yunle.fun/apps/saier"
    download-page-href="/download"
    :labels="text.clientGuide"
    :open="clientGuideDialogOpen"
    releases-href="https://github.com/YunYouJun/saier/releases"
    @close="clientGuideDialogOpen = false"
  />

  <SiteCloudRoomDialog
    v-if="cloudRoomDialogOpen"
    :default-title="cloudRoomDefaultTitle"
    :error-message="cloudRoomErrorMessage"
    :is-authenticated="isYunlefunAuthenticated"
    :labels="text.cloudRooms"
    :open="cloudRoomDialogOpen"
    :session="cloudRoomSession"
    :share-url="cloudRoomShareUrl"
    :status="cloudRoomStatus"
    :upload-progress="cloudRoomUploadProgress"
    @close="cloudRoomDialogOpen = false"
    @create="createCloudRoomFromCurrent"
    @join="joinCloudRoom"
    @leave="leaveCloudRoom"
    @login="loginWithYunlefunForCloudRoom"
    @set-member-role="updateCloudRoomMemberRole"
    @set-room-mode="updateCloudRoomMode"
    @share="shareCloudRoom"
  />

  <SiteCloudSyncDialog
    v-if="cloudSyncDialogOpen"
    :brush-library-count="brushLibraryCount"
    :brush-library-error-message="brushLibraryErrorMessage"
    :brush-library-last-synced-at="brushLibraryLastSyncedAt"
    :brush-library-status="brushLibraryStatus"
    :error-message="cloudFileErrorMessage"
    :files="cloudFiles"
    :is-authenticated="storageAuthenticated"
    :file-account="storageAccount.account.value?.uid"
    :is-member="isYunlefunMember"
    :labels="text.cloudFiles"
    :max-bytes="cloudFileMaxBytes"
    :open="cloudSyncDialogOpen"
    :quota="cloudFileQuota"
    :status="cloudFileStatus"
    :upload-progress="cloudFileUploadProgress"
    @disconnect="storageAccount.clear()"
    @close="cloudSyncDialogOpen = false"
    @load-file="loadCloudProject"
    @login="loginWithYunlefunForCloudSync"
    @refresh="refreshCloudFiles"
    @remove-file="deleteCloudProject"
    @rename-file="renameCloudFile"
    @sync-brush-library="syncBrushLibraryNow"
    @upload-current="uploadCurrentProjectToCloud"
  />

  <BrushStudioDialog
    v-if="brushWorkflow.studioOpen.value"
    :open="brushWorkflow.studioOpen.value"
    :preset="brushWorkflow.studioPreset.value"
    :labels="text.brushStudio"
    @close="brushWorkflow.studioOpen.value = false"
    @apply="brushWorkflow.applyStudioPreset($event, false)"
    @save-as-new="brushWorkflow.applyStudioPreset($event, true)"
    @export-package="(json, fileName) => downloadTextAsFile(json, fileName)"
    @export-share-card="brushWorkflow.exportShareCard"
    @copy-share-link="(payload) => brushWorkflow.copyShareLink(payload)"
    @publish-to-marketplace="brushWorkflow.publishFromStudio"
  />

  <BrushMarketplaceDialog
    v-if="brushWorkflow.marketplaceOpen.value"
    :key="marketAccount?.uid ?? 'guest'"
    :account-id="marketAccount?.uid"
    :draft="brushWorkflow.marketDraft.value"
    :open="brushWorkflow.marketplaceOpen.value"
    :provider="brushWorkflow.marketplaceProvider"
    :user-presets="brushWorkflow.userPresets.value"
    :installed-preset-ids="brushWorkflow.installedPresetIds.value"
    :locale="locale"
    :labels="text.brushMarketplace"
    @login="signInWithYunlefunPreservingDraft()"
    @close="brushWorkflow.marketplaceOpen.value = false"
    @install="brushWorkflow.installMarketplaceEntry"
    @remix="brushWorkflow.remixMarketplacePreset"
    @import-file="brushWorkflow.importBrushFile"
    @export-package="(json, fileName) => downloadTextAsFile(json, fileName)"
    @export-share-card="brushWorkflow.exportShareCard"
    @copy-share-link="(payload) => brushWorkflow.copyShareLink(payload)"
    @copy-pr-json="brushWorkflow.copyMarketplacePrJson"
    @topup="handleBrushTopUp"
    @published="entry => showSiteNotice('info', text.notices.brushPublishedToMarketplace, entry.name)"
  />
</template>

<style scoped>
.site-main-surface-host {
  width: 100%;
  height: 100%;
  min-width: 0;
  min-height: 0;
}

.site-preview-pill {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  border: 1px solid var(--saier-color-border-strong);
  border-radius: 999px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-accent);
  font-size: 11px;
  font-weight: 550;
  white-space: nowrap;
  cursor: pointer;
}

.site-preview-pill:hover {
  background: var(--saier-color-surface-hover);
}

.site-preview-banner {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding: 6px 12px;
  border-top: 1px solid var(--saier-color-border);
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
  line-height: 1.4;
}

.site-preview-banner__dot {
  width: 7px;
  height: 7px;
  flex-shrink: 0;
  border-radius: 999px;
  background: var(--saier-color-accent);
}

.site-preview-banner__message {
  flex: 1 1 280px;
  min-width: 0;
}

.site-preview-banner__cta {
  padding: 3px 9px;
  border: 1px solid var(--saier-color-accent);
  border-radius: 6px;
  background: transparent;
  color: var(--saier-color-accent);
  font-size: 11px;
  font-weight: 550;
  white-space: nowrap;
  cursor: pointer;
}

.site-preview-banner__cta:hover {
  background: var(--saier-color-accent);
  color: var(--saier-color-on-accent);
}

.site-preview-banner__dismiss {
  display: inline-grid;
  width: 22px;
  height: 22px;
  place-items: center;
  border: 1px solid transparent;
  border-radius: 5px;
  background: transparent;
  color: var(--saier-color-text-muted);
  cursor: pointer;
}

.site-preview-banner__dismiss:hover {
  border-color: var(--saier-color-border);
  background: var(--saier-color-surface-hover);
  color: var(--saier-color-text);
}

.site-painter-toolbar-stack {
  display: flex;
  width: 100%;
  min-width: 0;
  max-width: 100%;
  align-items: center;
  gap: 8px;
  overflow-x: auto;
  overflow-y: hidden;
  overscroll-behavior-inline: contain;
  scrollbar-color: var(--saier-color-border-strong) transparent;
  scrollbar-width: thin;
}

.site-painter-toolbar-stack.can-scroll-right {
  mask-image: linear-gradient(to right, #000 calc(100% - 32px), transparent);
}

.site-painter-toolbar-stack::-webkit-scrollbar {
  height: 4px;
}

.site-painter-toolbar-stack::-webkit-scrollbar-thumb {
  border-radius: 999px;
  background: var(--saier-color-border-strong);
}

.site-painter-toolbar-stack:focus-visible {
  outline: 2px solid var(--saier-color-focus);
  outline-offset: -2px;
}

.site-stroke-replay-blocker {
  position: absolute;
  z-index: var(--saier-z-replay, 30);
  inset: 0;
  pointer-events: auto;
}

.site-stroke-replay-badge {
  position: absolute;
  top: 10px;
  left: 50%;
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 9px;
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: color-mix(in srgb, var(--saier-color-panel-raised) 78%, transparent);
  box-shadow: var(--saier-shadow-control);
  color: var(--saier-color-text);
  font-size: 11px;
  pointer-events: none;
  transform: translateX(-50%);
}

:deep(canvas.is-cmyk-soft-proof) {
  filter: saturate(0.84) contrast(0.95) brightness(0.985);
}
</style>
