<script setup lang="ts">
import type { BrushMarketplaceEntry, BrushPreset, PainterLayerNodeState, SaierProjectFile, SaierStrokeCommit, SaierTrajectoryDocument, StrokePatch, TiledSurface, TilePatch } from '@saier/core'
import { parseSaierTrajectoryJson, SAIER_TRAJECTORY_FILE_EXT } from '@saier/core'
import type { Painter } from 'saier'
import type { SiteActivityPluginType } from '~/activity-plugins/registry'
import type { YunlefunCloudFile } from '~/composables/useYunlefunCloudFiles'
import type { SetRoomMemberRoleOptions, SetRoomModeOptions } from '~/composables/useYunlefunCloudRooms'
import type { SiteWorkspaceTab } from '~/types/activity-plugin'
import type { SiteKeyboardShortcutRow, SiteNewCanvasRequest, SitePainterColorSectionId, SitePainterCommand, SitePainterFilterCommand, SitePainterMenuCommand, SitePainterPanelId, SitePainterTool } from '~/types/painter-app'
import type { SitePainterShellMode } from '~/types/painter-shell'
import type { SiteActivityPluginRequest } from '~/utils/activityPluginRoutes'
import type { SaierProjectDraftFile } from '~/utils/projectDraft'
import {
  buildDieCutSvgPath,
  decodeBrushSharePayload,
  DEFAULT_BRUSH_PRESETS,
  extractDieCutContour,
  installBrushPackage,
  loadWasmRasterizerKernel,
  parseBrushPackage,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
} from '@saier/core'
import saierWasmUrl from '../../../packages/core/wasm/saier_wasm.wasm?url'
import BrushMarketplaceDialog from '@saier/vue/components/BrushMarketplaceDialog.vue'
import BrushStudioDialog from '@saier/vue/components/BrushStudioDialog.vue'
import PainterIconButton from '@saier/vue/components/PainterIconButton.vue'
import { usePainter } from '@saier/vue/composables/usePainter'
import { computed, onBeforeUnmount, onMounted, reactive, shallowRef, useTemplateRef, watch } from 'vue'
import { useRouter } from '#imports'
import { isSiteActivityPluginType } from '~/activity-plugins/registry'
import SiteImageExportDialog from '~/components/image-files/SiteImageExportDialog.vue'
import SiteImageImportDialog from '~/components/image-files/SiteImageImportDialog.vue'
import SiteDesktopPainterShell from '~/components/SiteDesktopPainterShell.vue'
import SiteMobilePainterShell from '~/components/SiteMobilePainterShell.vue'
import { useBeforeUnloadGuard } from '~/composables/useBeforeUnloadGuard'
import { syncPainterWorkspaceTheme } from '~/composables/usePainterWorkspaceTheme'
import { useSiteActivityWorkspace } from '~/composables/useSiteActivityWorkspace'
import {
  createCloudRoomAddLayerArgs,
  createCloudRoomLayerBooleanArgs,
  createCloudRoomLayerValueArgs,
  createCloudRoomMoveNodeArgs,
  useSiteCloudRoomCollaboration,
} from '~/composables/useSiteCloudRoomCollaboration'
import { useSitePainterShellMode } from '~/composables/useSitePainterShellMode'
import { useSitePainterShortcuts } from '~/composables/useSitePainterShortcuts'
import { useSitePlatformAdapter } from '~/composables/useSitePlatformAdapter'
import { useSiteTheme } from '~/composables/useSiteTheme'
import { useStrokeReplayPreview } from '~/composables/useStrokeReplayPreview'
import { useToolbarScrollFade } from '~/composables/useToolbarScrollFade'
import { useYunlefunBrushLibrary } from '~/composables/useYunlefunBrushLibrary'
import { useYunlefunCloudFiles } from '~/composables/useYunlefunCloudFiles'
import { parseCloudRoomLink, useYunlefunCloudRooms } from '~/composables/useYunlefunCloudRooms'
import { SITE_PAINTER_COMMANDS } from '~/constants/painterCommands'
import { useEditorPlugins } from '~/editor-plugins/useEditorPlugins'
import { useWatermarkDocuments } from '~/editor-plugins/watermark/useWatermarkDocuments'
import { downloadWebDiagnosticsFile, installWebDiagnosticsCapture } from '~/utils/webDiagnostics'
import WatermarkEditorToolbar from '~/editor-plugins/watermark/WatermarkEditorToolbar.vue'
import WatermarkLayerList from '~/editor-plugins/watermark/WatermarkLayerList.vue'
import { IMAGE_FILE_MESSAGES } from '~/features/image-files/messages'
import { useImageFiles } from '~/features/image-files/useImageFiles'
import { createSiteActivityLocation } from '~/utils/activityPluginRoutes'
import {
  isBrushPresetImportError,
  parseBrushPresetImportBytes,
} from '~/utils/brushImport'
import {
  createOpenSourceBrushMarketplaceProvider,
  formatMarketplaceContributionJson,
} from '~/utils/brushMarketplace'
import { renderBrushShareCardPng } from '~/utils/brushShareCard'
import { CloudProjectDocumentRegistry } from '~/utils/cloudProjectDocuments'
import { createCloudRoomClientOperationId } from '~/utils/cloudRoomOperations'
import {
  clearProjectDraft,
  createProjectDraft,
  readProjectDraft,
  writeProjectDraft,
} from '~/utils/projectDraft'
import { persistProjectDraftBeforeNavigation } from '~/utils/projectDraftNavigation'
import { version as siteVersion } from '../../package.json'

interface UnsavedChangesConfirmRequest {
  resolve: (confirmed: boolean) => void
}

const props = withDefaults(defineProps<{
  activityRequest?: SiteActivityPluginRequest | null
}>(), {
  activityRequest: null,
})

const router = useRouter()

interface SiteNoticeItem {
  id: number
  type: 'error' | 'warning' | 'info'
  title: string
  message?: string
}

type ProjectImportFailureReason = 'read-failed' | 'invalid-json' | 'invalid-project'
type UnavailableBrushPresetReason = 'missing-engine' | 'missing-surface-sampler'

interface UnavailableBrushPresetPayload {
  presetId: string
  presetName: string
  reason: UnavailableBrushPresetReason
  message: string
}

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

interface SiteCloudRoomE2eLayerState {
  id: string
  label: string
  visible: boolean
}

interface SiteCloudRoomE2eNoticeState {
  message?: string
  title: string
  type: SiteNoticeItem['type']
}

interface SiteCloudRoomE2eState {
  activeLayerId?: string
  canvasHash: string
  headRevision: number
  layers: SiteCloudRoomE2eLayerState[]
  latestSnapshotRevision: number
  notices: SiteCloudRoomE2eNoticeState[]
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

const exportPreview = shallowRef<string>()
const aboutDialogOpen = shallowRef(false)
const clientGuideDialogOpen = shallowRef(false)
const webPreviewBannerDismissed = shallowRef(false)
const cloudRoomDialogOpen = shallowRef(false)
const cloudSyncDialogOpen = shallowRef(false)
const lastFilterCommand = shallowRef<SitePainterFilterCommand>()
const keyboardShortcutsDialogOpen = shallowRef(false)
const newCanvasDialogOpen = shallowRef(false)
const projectDraftRecovery = shallowRef<SaierProjectDraftFile>()
const pendingCloudRoomLink = shallowRef('')
const siteNotices = shallowRef<SiteNoticeItem[]>([])
const stabilizerStrength = shallowRef(1)
const strokeReplayPlaying = shallowRef(false)
const strokeReplayPosition = shallowRef(0)
const strokeReplaySpeed = shallowRef(1)
const strokeRecordingCount = shallowRef(0)
const strokeRecordingEnabled = shallowRef(false)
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

const PROJECT_DRAFT_SAVE_DEBOUNCE_MS = 1200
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
const brushStudioOpen = shallowRef(false)
const brushStudioPreset = shallowRef<BrushPreset>({ ...DEFAULT_BRUSH_PRESETS[0]! })
const brushMarketplaceOpen = shallowRef(false)
const marketDraft = shallowRef<BrushPreset>()
const toolbarStack = useTemplateRef<HTMLDivElement>('toolbarStack')
const canScrollToolbarRight = useToolbarScrollFade(toolbarStack)
const strokeReplayCanvas = useTemplateRef<HTMLCanvasElement>('strokeReplayCanvas')
const {
  captureBase: captureStrokeReplayBase,
  clearBase: clearStrokeReplayBase,
  close: closeStrokeReplayPreview,
  hasBase: hasStrokeReplayBase,
  playStroke: playPreviewStroke,
  previewing: strokeReplayPreviewing,
  showAt: showStrokeReplayAt,
} = useStrokeReplayPreview({ canvas: strokeReplayCanvas })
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
const brushMarketplaceProvider = createOpenSourceBrushMarketplaceProvider({
  uid: () => marketAccount.value?.uid,
  token: getRuntimeAccessToken,
})
const storageAccount = useStorageAccount()
const { isAuthenticated: storageAuthenticated } = storageAccount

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
const watermarkDocuments = useWatermarkDocuments(painter, error => showSiteNotice('error', '水印', errorMessage(error)), canInteractWithWatermark)
const watermarkActive = watermarkDocuments.active
const pluginMenuItems = computed(() => editorPlugins.all.map(plugin => ({ id: plugin.id, label: plugin.labels[locale.value], enabled: editorPlugins.enabled.value.includes(plugin.id) })))
const extensionPanels = computed(() => editorPlugins.active.value.map(plugin => ({ id: plugin.panelId, icon: plugin.icon })))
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
const canReplayStrokeRecording = computed(() => Boolean(painter.value) && strokeRecordingCount.value > 0)
const hasUnsavedChanges = computed(() => documents.value.some(document => document.dirty))
const projectDraftRecoveryOpen = computed(() => Boolean(projectDraftRecovery.value))
const projectDraftRecoveryMeta = computed(() => {
  const draft = projectDraftRecovery.value
  if (!draft)
    return undefined

  return {
    name: projectDraftName(draft),
    size: `${draft.project.width} x ${draft.project.height}`,
    updatedAt: formatDraftUpdatedAt(draft.updatedAt),
  }
})
const unsavedChangesDialogOpen = computed(() => Boolean(unsavedChangesConfirmRequest.value))
const imageFileLabels = computed(() => IMAGE_FILE_MESSAGES[locale.value])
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
  canImport: () => !watermarkActive.value && !watermarkDocuments.busy.value && !activityActive.value && !cloudRoomSession.value && !strokeReplayPreviewing.value,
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
  || cloudSyncDialogOpen.value
  || cloudRoomDialogOpen.value
  || keyboardShortcutsDialogOpen.value
  || newCanvasDialogOpen.value
  || projectDraftRecoveryOpen.value
  || strokeReplayPreviewing.value
  || unsavedChangesDialogOpen.value,
)
const pluginAvailable = computed(() => Boolean(painter.value) && !activityActive.value && !cloudRoomSession.value && !strokeReplayPreviewing.value && !shortcutsDisabled.value)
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
  htmlAttrs: {
    lang: htmlLang.value,
  },
}))

useBeforeUnloadGuard(hasUnsavedChanges, {
  lifecycle: platformAdapter.lifecycle,
  onBeforeUnload: () => {
    const current = painter.value
    if (current)
      void saveProjectDraftNow(current)
  },
})

let projectDraftSaveTimer: ReturnType<typeof setTimeout> | undefined
let projectDraftStorageQueue = Promise.resolve()
let removeProjectDraftListeners: (() => void) | undefined
let removeStrokeRecordingListeners: (() => void) | undefined
let restoringProjectDraft = false
let strokeReplayAbortController: AbortController | undefined
let strokeReplayTimer: ReturnType<typeof setTimeout> | undefined
let siteNoticeId = 0

watch(painter, (current) => {
  bindBrushLibraryPainter(current)
  bindProjectDraftAutosave(current)
  bindStrokeRecordingState(current)
  if (!current)
    return

  void detectLocalProjectDraft(current)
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
  void detectSharedBrushDeepLink()
  window.addEventListener('dragover', onWindowTrajectoryDragOver)
  window.addEventListener('drop', onWindowTrajectoryDrop)
})

onBeforeUnmount(() => {
  window.removeEventListener('dragover', onWindowTrajectoryDragOver)
  window.removeEventListener('drop', onWindowTrajectoryDrop)
  removeProjectDraftListeners?.()
  removeProjectDraftListeners = undefined
  removeStrokeRecordingListeners?.()
  removeStrokeRecordingListeners = undefined
  if (projectDraftSaveTimer) {
    clearTimeout(projectDraftSaveTimer)
    projectDraftSaveTimer = undefined
  }
  stopStrokeReplay()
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
      openKeyboardShortcutsDialog()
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
      await importBrushPreset()
      break
    case 'brush:open-studio':
      openBrushStudio()
      break
    case 'brush:open-marketplace':
      openBrushMarketplace()
      break
    case 'file:export-preview':
      await previewExport()
      break
    case 'file:download':
      await downloadCanvas()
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
      await repeatFilter()
      break
    case 'filter:grayscale':
    case 'filter:invert':
      await applyLayerFilter(command)
      break
    case 'layer:add':
      addLayer()
      break
    case 'layer:add-group':
      addGroup()
      break
    case 'layer:move-up':
      moveActiveLayer(1)
      break
    case 'layer:move-down':
      moveActiveLayer(-1)
      break
    case 'layer:remove':
      removeActiveLayer()
      break
    case 'recording:toggle':
      toggleStrokeRecording()
      break
    case 'recording:replay-last':
      await replayLastRecordedStroke()
      break
    case 'recording:clear':
      clearStrokeRecording()
      break
    case 'recording:export-log':
      await exportStrokeLog()
      break
    case 'recording:import-log':
      await importStrokeLog()
      break
    case 'recording:apply-to-canvas':
      applyRecordedTrajectoryToCanvas()
      break
    case 'recording:play':
      await startStrokeReplay()
      break
    case 'recording:pause':
      stopStrokeReplay()
      break
    case 'recording:seek-start':
      await seekStrokeReplay(0)
      break
    case 'recording:step-forward':
      await replayNextRecordedStroke()
      break
    case 'recording:close-preview':
      stopStrokeReplay()
      closeStrokeReplayPreview()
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
  if (watermarkActive.value || watermarkDocuments.busy.value)
    return

  cloudRoomDialogOpen.value = true
}

function closeCloudRoomDialog(): void {
  cloudRoomDialogOpen.value = false
}

async function createCloudRoomFromCurrent(title: string): Promise<void> {
  const p = painter.value
  if (!p)
    return

  const result = await createCloudRoom(p.exportProject(), {
    title,
    visibility: 'link',
  })
  if (!result.ok)
    return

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
    const shared = await platformAdapter.share({
      title: text.value.cloudRooms.shareTitle,
      url,
    })
    if (shared)
      return

    await copyCloudRoomLink(url)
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
  if (!result.ok) {
    showCloudRoomOperationFailure()
    return
  }

  showSiteNotice('info', text.value.cloudRooms.status, result.session?.room.title)
}

async function updateCloudRoomMode(options: SetRoomModeOptions): Promise<void> {
  const result = await setCloudRoomMode(options)
  if (!result.ok) {
    showCloudRoomOperationFailure()
    return
  }

  showSiteNotice('info', text.value.cloudRooms.status, result.session?.room.title)
}

async function copyCloudRoomLink(url: string): Promise<void> {
  if (!import.meta.client || !navigator.clipboard) {
    showSiteNotice('error', text.value.cloudRooms.errorTitle, text.value.cloudRooms.copyFailed)
    return
  }

  await navigator.clipboard.writeText(url)
  showSiteNotice('info', text.value.cloudRooms.copySucceeded)
}

interface LayerCreateTarget {
  id?: string
  parentId?: string | null
  index?: number
}

function addLayer(options: LayerCreateTarget = {}): void {
  if (!ensureCloudRoomCanEdit())
    return

  const p = painter.value
  if (!p)
    return

  const addOptions = {
    ...options,
    id: options.id ?? (canSubmitCloudRoomOperation.value ? createCloudRoomClientOperationId('layer') : undefined),
    label: layerLabel(layers.value.length + 1),
  }
  p.controller.layer.add(addOptions)
  if (addOptions.id) {
    void submitCloudRoomLayerCommand({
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

function addGroup(options: LayerCreateTarget = {}): void {
  if (!ensureCloudRoomCanEdit())
    return

  const p = painter.value
  if (!p)
    return

  const addOptions = {
    ...options,
    id: options.id ?? (canSubmitCloudRoomOperation.value ? createCloudRoomClientOperationId('group') : undefined),
    label: `${text.value.layers.defaultGroupName} ${countGroups(layerTree.value) + 1}`,
  }
  p.controller.layer.addGroup(addOptions)
  if (addOptions.id) {
    void submitCloudRoomLayerCommand({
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

function closePreview(): void {
  exportPreview.value = undefined
}

function createNewCanvas(): void {
  if (watermarkDocuments.busy.value)
    return

  if (!ensureCloudRoomCanEdit())
    return

  closePreview()
  newCanvasDialogOpen.value = true
}

function closeNewCanvasDialog(): void {
  newCanvasDialogOpen.value = false
}

async function clearActiveCanvas(): Promise<void> {
  const p = painter.value
  if (!p || !ensureCloudRoomCanEdit() || !await confirmDiscardUnsavedDocument())
    return

  p.clearCanvas()
  void submitCloudRoomDocumentCommand({
    command: 'clear-canvas',
  })
}

function openCloudSyncDialog(): void {
  if (watermarkActive.value || watermarkDocuments.busy.value)
    return

  cloudSyncDialogOpen.value = true
  if (storageAuthenticated.value)
    void refreshCloudFiles()
}

function closeCloudSyncDialog(): void {
  cloudSyncDialogOpen.value = false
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

function openKeyboardShortcutsDialog(): void {
  keyboardShortcutsDialogOpen.value = true
}

function closeKeyboardShortcutsDialog(): void {
  keyboardShortcutsDialogOpen.value = false
}

function openAboutDialog(): void {
  aboutDialogOpen.value = true
}

function closeAboutDialog(): void {
  aboutDialogOpen.value = false
}

function openClientGuideDialog(): void {
  aboutDialogOpen.value = false
  clientGuideDialogOpen.value = true
}

function closeClientGuideDialog(): void {
  clientGuideDialogOpen.value = false
}

function resetKeyboardShortcuts(): void {
  resetShortcuts()
}

const webSoftProofEnabled = shallowRef(false)

function togglePrintTemplateGuides(): void {
  const tpl = activePrintTemplate.value
  if (!tpl)
    return
  documentActions.updatePrintTemplateDisplay({ visible: !tpl.visible })
}

function togglePrintTemplateMask(): void {
  const tpl = activePrintTemplate.value
  if (!tpl)
    return
  documentActions.updatePrintTemplateDisplay({ show_trim_mask: !tpl.show_trim_mask })
}

function toggleWebSoftProof(): void {
  webSoftProofEnabled.value = !webSoftProofEnabled.value
}

const printMockup3dOpen = ref(false)
const acrylicDieCutEnabled = ref(true)
const acrylicDieCutPath = ref<string | null>(null)
let dieCutTimer: ReturnType<typeof setTimeout> | undefined
let dieCutSeq = 0
let dieCutScratchCanvas: HTMLCanvasElement | null = null

function toggleAcrylicDieCut(): void {
  acrylicDieCutEnabled.value = !acrylicDieCutEnabled.value
}

async function refreshAcrylicDieCutPath(): Promise<void> {
  const tpl = activePrintTemplate.value
  const vp = viewport.value
  if (!tpl || tpl.category !== 'acrylic' || !acrylicDieCutEnabled.value || !vp || !painter.value) {
    acrylicDieCutPath.value = null
    return
  }
  const seq = ++dieCutSeq
  try {
    const artwork = await capturePrintMockupArtwork()
    if (seq !== dieCutSeq || !artwork || artwork.width <= 0 || artwork.height <= 0) {
      if (seq === dieCutSeq)
        acrylicDieCutPath.value = null
      return
    }
    const maxDim = 160
    const scale = Math.min(1, maxDim / Math.max(artwork.width, artwork.height))
    const sw = Math.max(8, Math.round(artwork.width * scale))
    const sh = Math.max(8, Math.round(artwork.height * scale))
    if (!dieCutScratchCanvas)
      dieCutScratchCanvas = document.createElement('canvas')
    dieCutScratchCanvas.width = sw
    dieCutScratchCanvas.height = sh
    const ctx = dieCutScratchCanvas.getContext('2d', { willReadFrequently: true })
    if (!ctx)
      return
    ctx.clearRect(0, 0, sw, sh)
    ctx.drawImage(artwork, 0, 0, sw, sh)
    const pixels = ctx.getImageData(0, 0, sw, sh).data
    const totalH = Math.max(1, printTemplateTotalHeightMm(tpl))
    const totalW = Math.max(1, printTemplateTotalWidthMm(tpl))
    const marginRatio = Math.max(0.02, Math.min(0.12, (tpl.bleed_mm || 3.5) / totalH))
    const punchHole = tpl.punch_hole_mm
      ? {
          cxNorm: 0.5,
          cyNorm: (tpl.bleed_mm + tpl.punch_hole_mm.offset_top_mm) / totalH,
          radiusNorm: Math.max(tpl.punch_hole_mm.diameter_mm, 3) / Math.min(totalW, totalH),
        }
      : null
    const extracted = extractDieCutContour(pixels, sw, sh, {
      marginRatio,
      gridSize: 128,
      includeStandeeTab: Boolean(tpl.standee_slot_mm),
      tabWidthRatio: tpl.standee_slot_mm ? Math.max(0.18, Math.min(0.55, tpl.standee_slot_mm.width_mm / totalW)) : 0.36,
      punchHole,
    })
    if (seq !== dieCutSeq)
      return
    acrylicDieCutPath.value = extracted
      ? buildDieCutSvgPath(extracted.pointsNorm, [vp.documentWidth, vp.documentHeight])
      : null
  }
  catch {
    if (seq === dieCutSeq)
      acrylicDieCutPath.value = null
  }
}

watch(
  [activePrintTemplate, navigatorThumbnail, acrylicDieCutEnabled, () => viewport.value?.documentWidth, () => viewport.value?.documentHeight],
  () => {
    dieCutSeq += 1
    if (dieCutTimer !== undefined) {
      clearTimeout(dieCutTimer)
      dieCutTimer = undefined
    }
    const tpl = activePrintTemplate.value
    if (!tpl || tpl.category !== 'acrylic' || !acrylicDieCutEnabled.value) {
      acrylicDieCutPath.value = null
      return
    }
    dieCutTimer = setTimeout(() => {
      dieCutTimer = undefined
      void refreshAcrylicDieCutPath()
    }, 200)
  },
)

onBeforeUnmount(() => {
  dieCutSeq += 1
  if (dieCutTimer !== undefined) {
    clearTimeout(dieCutTimer)
    dieCutTimer = undefined
  }
  dieCutScratchCanvas = null
})

function openPrintMockup3d(): void {
  printMockup3dOpen.value = true
}

async function capturePrintMockupArtwork(): Promise<HTMLCanvasElement | null> {
  const p = painter.value
  if (!p)
    return null
  const mode = activeTransparentBackground.value ? 'content' : 'preview'
  const extracted = await p.extractCanvas('canvas', { mode })
  return extracted instanceof HTMLCanvasElement ? extracted : null
}

function clearActivePrintTemplate(): void {
  documentActions.setPrintTemplate(null)
}

function createCanvasDocument(request: SiteNewCanvasRequest): void {
  documentActions.create({
    name: request.name,
    width: request.width,
    height: request.height,
    ...(request.dpi !== undefined ? { dpi: request.dpi } : {}),
    ...(request.transparentBackground !== undefined ? { transparentBackground: request.transparentBackground } : {}),
    ...(request.printTemplate !== undefined ? { printTemplate: request.printTemplate } : {}),
    defaultLayerLabel: layerLabel(1),
  })
  if (request.enableSoftProof !== undefined)
    webSoftProofEnabled.value = request.enableSoftProof
  showDocument()
  closeNewCanvasDialog()
}

function downloadCanvas(): void {
  openImageExport()
}

async function openProject(): Promise<void> {
  const p = painter.value
  if (!p)
    return

  const file = await platformAdapter.openFile({
    accept: '.saier.project.json,.json,application/json',
  })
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

async function importBrushPreset(): Promise<void> {
  const file = await platformAdapter.openFile({
    accept: '.saierbrush,.saierbrushes,.json,.myb,.abr,.png,image/png,application/json,text/plain',
  })
  if (!file)
    return

  await importBrushFile(file)
}

async function importBrushFile(file: { name: string, arrayBuffer: () => Promise<ArrayBuffer> }): Promise<void> {
  const p = painter.value
  if (!p)
    return

  let registeredName = ''
  try {
    const bytes = new Uint8Array(await file.arrayBuffer())
    const imported = parseBrushPresetImportBytes(bytes, {
      existingIds: p.brush.listPresets().map(preset => preset.id),
      fileName: file.name,
    })
    imported.presets.forEach((item, index) => {
      const registered = p.brush.registerPreset(item, { select: index === 0 })
      if (index === 0)
        registeredName = registered.name
    })
    p.useTool('brush')
  }
  catch (error) {
    console.error('Failed to import brush preset file.', error)
    showSiteNotice('error', text.value.notices.brushImportFailed, brushImportFailureMessage(error))
    return
  }

  try {
    const result = await saveBrushLibraryNow(p)
    if (result.ok) {
      showSiteNotice('info', text.value.notices.brushImportSucceeded, registeredName)
    }
    else {
      showSiteNotice('warning', text.value.notices.brushImportSavedLocally, brushLibraryFailureMessage(text.value.cloudFiles))
    }
  }
  catch (error) {
    console.error('Failed to save imported brush preset.', error)
    showSiteNotice('warning', text.value.notices.brushImportSavedLocally, errorMessage(error))
  }
}

function openBrushStudio(preset?: BrushPreset): void {
  const p = painter.value
  if (preset) {
    brushStudioPreset.value = preset
  }
  else if (p) {
    const brushState = p.controller.getState().brush
    const current = p.brush.listPresets().find(item => item.id === brushState.presetId) ?? DEFAULT_BRUSH_PRESETS[0]!
    brushStudioPreset.value = {
      ...current,
      size: brushState.size,
      opacity: brushState.opacity,
      spacing: brushState.spacing,
      hardness: brushState.hardness,
      flow: brushState.flow,
      smudge: brushState.smudge,
      colorAmount: brushState.colorAmount,
      dilution: brushState.dilution,
      persistence: brushState.persistence,
      wetEdge: brushState.wetEdge,
      density: brushState.density,
      paperTextureId: brushState.paperTextureId,
      paperTextureStrength: brushState.paperTextureStrength,
      ...(brushState.tipId ? { tipId: brushState.tipId } : {}),
      ...(brushState.roundness !== undefined ? { roundness: brushState.roundness } : {}),
      ...(brushState.rotation !== undefined ? { rotation: brushState.rotation } : {}),
      ...(brushState.angleFollow !== undefined ? { angleFollow: brushState.angleFollow } : {}),
      ...(brushState.scatter !== undefined ? { scatter: brushState.scatter } : {}),
      ...(brushState.sizeJitter !== undefined ? { sizeJitter: brushState.sizeJitter } : {}),
      ...(brushState.opacityJitter !== undefined ? { opacityJitter: brushState.opacityJitter } : {}),
      ...(brushState.angleJitter !== undefined ? { angleJitter: brushState.angleJitter } : {}),
      ...(brushState.hueJitter !== undefined ? { hueJitter: brushState.hueJitter } : {}),
      ...(brushState.paperTextureScale !== undefined ? { paperTextureScale: brushState.paperTextureScale } : {}),
    }
  }
  brushStudioOpen.value = true
}

function openBrushMarketplace(): void {
  marketDraft.value = undefined
  brushMarketplaceOpen.value = true
}

async function applyStudioBrushPreset(preset: BrushPreset, asNew: boolean): Promise<void> {
  const p = painter.value
  if (!p)
    return

  const next: BrushPreset = {
    ...preset,
    custom: asNew ? true : preset.custom,
    source: asNew ? 'custom' : (preset.source ?? 'custom'),
  }
  if (asNew) {
    const used = new Set(p.brush.listPresets().map(item => item.id))
    let id = next.id.startsWith('custom-') ? next.id : `custom-${next.id}`
    let i = 2
    while (used.has(id)) {
      id = `custom-${next.id}-${i}`
      i += 1
    }
    next.id = id
  }
  p.brush.registerPreset(next, { select: true })
  p.useTool('brush')
  brushStudioOpen.value = false
  await saveBrushLibraryNow(p)
}

async function installMarketplaceEntry(entry: BrushMarketplaceEntry): Promise<void> {
  const p = painter.value
  if (!p)
    return

  const parsed = parseBrushPackage(entry.package)
  const result = installBrushPackage(
    parsed,
    {
      existingPresetIds: p.brush.listPresets().map(item => item.id),
      markAsMarketplace: true,
      selectFirst: true,
      onRegisterPreset: (preset, select) => {
        p.brush.registerPreset(preset, { select })
      },
    },
  )
  p.useTool('brush')
  brushMarketplaceOpen.value = false
  await saveBrushLibraryNow(p)
  void brushMarketplaceProvider.recordInstall?.(entry.slug).catch(() => {
    // Installation is local and must survive a statistics outage.
  })
  showSiteNotice('info', text.value.notices.brushImportSucceeded, result.presets[0]?.name ?? entry.name)
}

function handleRemixMarketplacePreset(preset: BrushPreset): void {
  brushMarketplaceOpen.value = false
  openBrushStudio(preset)
}

function downloadTextAsFile(content: string, fileName: string, mime = 'application/json'): void {
  if (typeof document === 'undefined')
    return
  const blob = new Blob([content], { type: mime })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = fileName
  link.click()
  URL.revokeObjectURL(url)
}

async function handleExportBrushShareCard(preset: BrushPreset): Promise<void> {
  const pngBytes = await renderBrushShareCardPng(preset, {
    locale: locale.value,
    shareUrl: typeof window !== 'undefined' ? window.location.origin : 'https://saier.yunle.fun',
  })
  const slug = preset.name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-') || 'brush'
  if (typeof document === 'undefined')
    return
  const blob = new Blob([new Uint8Array(pngBytes)], { type: 'image/png' })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = `${slug}-card.png`
  link.click()
  URL.revokeObjectURL(url)
}

async function handleCopyBrushShareLink(payload: string): Promise<void> {
  if (typeof window === 'undefined' || typeof navigator === 'undefined' || !navigator.clipboard)
    return
  const url = new URL(window.location.href)
  url.searchParams.delete('brush')
  url.searchParams.set('tryBrush', payload)
  await navigator.clipboard.writeText(url.toString())
  showSiteNotice('info', text.value.notices.brushShareLinkCopied)
}

function handlePublishFromStudio(preset: BrushPreset): void {
  marketDraft.value = preset
  brushStudioOpen.value = false
  brushMarketplaceOpen.value = true
}

async function handleCopyMarketplacePrJson(entry: BrushMarketplaceEntry): Promise<void> {
  if (typeof navigator === 'undefined' || !navigator.clipboard)
    return
  await navigator.clipboard.writeText(formatMarketplaceContributionJson(entry))
  showSiteNotice('info', text.value.notices.brushMarketplacePrCopied)
}

async function detectSharedBrushDeepLink(): Promise<void> {
  if (typeof window === 'undefined')
    return
  const params = new URLSearchParams(window.location.search)
  const tryBrush = params.get('tryBrush')
  const brushSlug = params.get('brush')
  if (!tryBrush && !brushSlug)
    return

  // Wait briefly for painter initialization
  const waitPainter = () => new Promise<Painter | undefined>((resolve) => {
    if (painter.value)
      return resolve(painter.value)
    const stop = watch(painter, (p) => {
      if (p) {
        stop()
        resolve(p)
      }
    })
    setTimeout(() => {
      stop()
      resolve(painter.value)
    }, 3000)
  })
  const p = await waitPainter()
  if (!p)
    return

  if (tryBrush) {
    try {
      const parsed = decodeBrushSharePayload(tryBrush)
      const installed = installBrushPackage(parsed, {
        existingPresetIds: p.brush.listPresets().map(item => item.id),
        selectFirst: true,
        onRegisterPreset: (preset, select) => p.brush.registerPreset(preset, { select }),
      })
      p.useTool('brush')
      showSiteNotice('info', text.value.notices.brushImportSucceeded, installed.presets[0]?.name)
    }
    catch {
      showSiteNotice('error', text.value.notices.brushImportFailed, text.value.notices.brushImportInvalidSaierBrush)
    }
  }
  else if (brushSlug) {
    const entry = await brushMarketplaceProvider.getEntry(brushSlug)
    if (entry)
      await installMarketplaceEntry(entry)
    else
      openBrushMarketplace()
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
    showSiteNotice('error', text.value.notices.projectDraftSaveFailed, errorMessage(error))
  }
}

async function uploadCurrentProjectToCloud(): Promise<void> {
  const p = painter.value
  if (!p)
    return

  const documentId = p.getActiveDocumentId()
  await saveProjectDraftNow(p)
  const project = p.exportProject()
  const result = await uploadCloudProject(project, {
    name: projectFileName(project),
  })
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
    closeCloudSyncDialog()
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
      closeCloudSyncDialog()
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

async function renameCloudProject(file: YunlefunCloudFile, name: string): Promise<void> {
  await renameCloudFile(file, name)
}

function bindProjectDraftAutosave(current: Painter | undefined): void {
  removeProjectDraftListeners?.()
  removeProjectDraftListeners = undefined
  if (projectDraftSaveTimer) {
    clearTimeout(projectDraftSaveTimer)
    projectDraftSaveTimer = undefined
  }
  if (!current)
    return

  const schedule = () => scheduleProjectDraftSave(current)
  current.emitter.on('brush:up', schedule)
  current.emitter.on('eraser:up', schedule)
  current.emitter.on('canvas:clear', schedule)
  current.emitter.on('documents:change', schedule)
  current.emitter.on('active-document:change', schedule)
  current.controller.on('layers:change', schedule)
  removeProjectDraftListeners = () => {
    current.emitter.off('brush:up', schedule)
    current.emitter.off('eraser:up', schedule)
    current.emitter.off('canvas:clear', schedule)
    current.emitter.off('documents:change', schedule)
    current.emitter.off('active-document:change', schedule)
    current.controller.off('layers:change', schedule)
  }
}

function bindStrokeRecordingState(current: Painter | undefined): void {
  removeStrokeRecordingListeners?.()
  removeStrokeRecordingListeners = undefined
  syncStrokeRecordingState(current)
  if (!current)
    return

  const sync = () => syncStrokeRecordingState(current)
  const syncActiveDocument = () => {
    stopStrokeReplay()
    closeStrokeReplayPreview()
    strokeReplayPosition.value = 0
    if (current.strokeRecording.isEnabled() && !hasStrokeReplayBase(current))
      captureStrokeReplayBase(current)
    sync()
  }
  const removeStrokeCommitted = current.onStrokeCommitted(sync, { detail: 'summary' })
  current.emitter.on('documents:change', sync)
  current.emitter.on('active-document:change', syncActiveDocument)
  current.controller.on('layers:change', sync)
  removeStrokeRecordingListeners = () => {
    removeStrokeCommitted()
    current.emitter.off('documents:change', sync)
    current.emitter.off('active-document:change', syncActiveDocument)
    current.controller.off('layers:change', sync)
  }
}

function syncStrokeRecordingState(current = painter.value): void {
  if (!current) {
    strokeRecordingEnabled.value = false
    strokeRecordingCount.value = 0
    return
  }

  strokeRecordingEnabled.value = current.strokeRecording.isEnabled()
  strokeRecordingCount.value = getReplayableRecordedStrokes(current).length
  if (strokeReplayPosition.value > strokeRecordingCount.value)
    strokeReplayPosition.value = strokeRecordingCount.value
  if (strokeReplayPosition.value >= strokeRecordingCount.value)
    stopStrokeReplay()
}

function getReplayableRecordedStrokes(current: Painter): SaierStrokeCommit[] {
  const documentId = current.getActiveDocumentId()
  return current.strokeRecording.getStrokes()
    .filter(stroke => stroke.documentId === documentId && Boolean(current.document.getLayer(stroke.layerId)))
}

function toggleStrokeRecording(): void {
  const current = painter.value
  if (!current)
    return

  const enabled = !current.strokeRecording.isEnabled()
  if (enabled && !hasStrokeReplayBase(current)) {
    captureStrokeReplayBase(current)
    strokeReplayPosition.value = 0
  }
  current.strokeRecording.setEnabled(enabled)
  syncStrokeRecordingState(current)
}

async function replayLastRecordedStroke(): Promise<void> {
  const current = painter.value
  if (!current)
    return

  const strokes = getReplayableRecordedStrokes(current)
  if (strokes.length === 0)
    return

  await seekStrokeReplay(strokes.length - 1)
  await startStrokeReplay()
}

function clearStrokeRecording(): void {
  const current = painter.value
  if (!current)
    return

  stopStrokeReplay()
  current.strokeRecording.clear()
  clearStrokeReplayBase(current)
  strokeReplayPosition.value = 0
  syncStrokeRecordingState(current)
}

async function exportStrokeLog(): Promise<void> {
  const current = painter.value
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
    await platformAdapter.saveText(JSON.stringify(trajectory, null, 2), {
      suggestedName: `${safeFileName(projectFileName(project))}${SAIER_TRAJECTORY_FILE_EXT}`,
      type: 'application/json',
    })
  }
  catch (error) {
    console.error('Failed to export Saier trajectory JSON.', error)
    showSiteNotice('error', text.value.recording.exportFailed, errorMessage(error))
  }
}

function isTrajectoryFileName(name: string): boolean {
  return name.toLowerCase().endsWith(SAIER_TRAJECTORY_FILE_EXT)
}

function canHandleTrajectoryDrop(): boolean {
  return Boolean(painter.value)
    && !watermarkActive.value
    && !activityActive.value
    && !cloudRoomSession.value
}

function onWindowTrajectoryDragOver(event: DragEvent): void {
  if (!canHandleTrajectoryDrop())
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

function onWindowTrajectoryDrop(event: DragEvent): void {
  if (!canHandleTrajectoryDrop())
    return
  const file = event.dataTransfer?.files?.[0]
  if (!file || !isTrajectoryFileName(file.name))
    return
  event.preventDefault()
  void importTrajectoryFile(file)
}

async function importTrajectoryFile(file: { text: () => Promise<string> }): Promise<void> {
  const current = painter.value
  const layerId = activeLayerId.value
  if (!current || !layerId)
    return

  let trajectory: SaierTrajectoryDocument
  try {
    trajectory = parseSaierTrajectoryJson(await file.text())
  }
  catch (error) {
    console.error('Failed to parse Saier trajectory JSON.', error)
    showSiteNotice('error', text.value.recording.importFailed, text.value.recording.invalidLog)
    return
  }

  try {
    stopStrokeReplay()
    captureStrokeReplayBase(current)
    const { importedStrokes, skippedOperations } = current.strokeRecording.importTrajectory(trajectory, {
      documentId: current.getActiveDocumentId(),
      layerIdFallback: current.resolvePaintLayerId(layerId),
      replace: true,
    })
    strokeReplayPosition.value = 0
    syncStrokeRecordingState(current)
    const noticeDetail = skippedOperations > 0
      ? `${importedStrokes} (${skippedOperations} ${text.value.recording.skippedOpsSuffix})`
      : String(importedStrokes)
    showSiteNotice('info', text.value.recording.imported, noticeDetail)
    if (importedStrokes > 0) {
      await seekStrokeReplay(0)
      await startStrokeReplay()
    }
  }
  catch (error) {
    console.error('Failed to import Saier trajectory JSON.', error)
    showSiteNotice('error', text.value.recording.importFailed, errorMessage(error))
  }
}

async function importStrokeLog(): Promise<void> {
  const current = painter.value
  if (!current || !activeLayerId.value)
    return

  const file = await platformAdapter.openFile({
    accept: '.saier.trajectory.json,.json,application/json',
  })
  if (!file)
    return

  await importTrajectoryFile(file)
}

function applyRecordedTrajectoryToCanvas(): void {
  const current = painter.value
  if (!current)
    return

  const strokes = getReplayableRecordedStrokes(current)
  if (strokes.length === 0)
    return

  try {
    stopStrokeReplay()
    closeStrokeReplayPreview()
    current.strokeRecording.redrawToCanvas(strokes, { recordHistory: true })
    captureStrokeReplayBase(current)
    strokeReplayPosition.value = strokes.length
    syncStrokeRecordingState(current)
    showSiteNotice('info', text.value.recording.appliedToCanvas, String(strokes.length))
  }
  catch (error) {
    console.error('Failed to redraw trajectory onto canvas.', error)
    showSiteNotice('error', text.value.recording.importFailed, errorMessage(error))
  }
}

async function startStrokeReplay(): Promise<void> {
  if (strokeReplayPlaying.value || strokeReplayPosition.value >= strokeRecordingCount.value)
    return

  const current = painter.value
  if (!current)
    return

  try {
    stopStrokeReplay()
    await showStrokeReplayAt(current, getReplayableRecordedStrokes(current), strokeReplayPosition.value)
    strokeReplayPlaying.value = true
    scheduleStrokeReplayTick(0)
  }
  catch (error) {
    console.error('Failed to prepare stroke replay preview.', error)
    stopStrokeReplay()
    showSiteNotice('error', text.value.recording.play, errorMessage(error))
  }
}

function stopStrokeReplay(): void {
  strokeReplayPlaying.value = false
  strokeReplayAbortController?.abort()
  strokeReplayAbortController = undefined
  if (strokeReplayTimer !== undefined) {
    clearTimeout(strokeReplayTimer)
    strokeReplayTimer = undefined
  }
}

async function seekStrokeReplay(position: number): Promise<void> {
  stopStrokeReplay()
  strokeReplayPosition.value = clampInteger(position, 0, strokeRecordingCount.value)
  const current = painter.value
  if (!current || strokeRecordingCount.value === 0)
    return

  try {
    await showStrokeReplayAt(current, getReplayableRecordedStrokes(current), strokeReplayPosition.value)
  }
  catch (error) {
    console.error('Failed to seek stroke replay preview.', error)
    closeStrokeReplayPreview()
    showSiteNotice('error', text.value.recording.play, errorMessage(error))
  }
}

function setStrokeReplaySpeed(speed: number): void {
  strokeReplaySpeed.value = Math.max(0.25, Math.min(4, Math.round(speed * 4) / 4))
}

function scheduleStrokeReplayTick(delay: number): void {
  if (strokeReplayTimer !== undefined)
    clearTimeout(strokeReplayTimer)
  strokeReplayTimer = setTimeout(() => {
    strokeReplayTimer = undefined
    void replayStrokePlaybackTick()
  }, delay)
}

async function replayStrokePlaybackTick(): Promise<void> {
  if (!strokeReplayPlaying.value)
    return

  const replayed = await replayNextRecordedStroke()
  if (!replayed || strokeReplayPosition.value >= strokeRecordingCount.value) {
    stopStrokeReplay()
    return
  }

  scheduleStrokeReplayTick(0)
}

async function replayNextRecordedStroke(): Promise<boolean> {
  const current = painter.value
  if (!current)
    return false

  const strokes = getReplayableRecordedStrokes(current)
  const stroke = strokes[strokeReplayPosition.value]
  if (!stroke)
    return false

  if (!strokeReplayPreviewing.value)
    await showStrokeReplayAt(current, strokes, strokeReplayPosition.value)

  const controller = new AbortController()
  strokeReplayAbortController = controller
  try {
    await playPreviewStroke(stroke, strokeReplaySpeed.value, controller.signal)
    strokeReplayPosition.value += 1
    syncStrokeRecordingState(current)
    return true
  }
  catch (error) {
    if (error instanceof Error && error.name === 'AbortError')
      return false
    console.error('Failed to replay recorded stroke.', error)
    stopStrokeReplay()
    showSiteNotice('error', text.value.recording.play, errorMessage(error))
    return false
  }
  finally {
    if (strokeReplayAbortController === controller)
      strokeReplayAbortController = undefined
  }
}

async function detectLocalProjectDraft(_current: Painter): Promise<void> {
  if (!import.meta.client)
    return

  try {
    projectDraftRecovery.value = await readProjectDraft()
  }
  catch (error) {
    console.error('Failed to read Saier local project draft.', error)
    showSiteNotice('error', text.value.notices.projectDraftReadFailed, errorMessage(error))
  }
}

async function restoreLocalProjectDraft(): Promise<void> {
  const current = painter.value
  const draft = projectDraftRecovery.value
  if (!current || !draft)
    return

  projectDraftRecovery.value = undefined
  const documentsBeforeRestore = current.getDocuments()
  const previousActiveId = current.getActiveDocumentId()
  restoringProjectDraft = true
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
    showSiteNotice('error', text.value.notices.projectDraftRestoreFailed, errorMessage(error))
    await discardLocalProjectDraft()
  }
  finally {
    restoringProjectDraft = false
  }
}

async function discardLocalProjectDraft(): Promise<void> {
  projectDraftRecovery.value = undefined
  await clearStoredProjectDraft()
}

function projectDraftName(draft: SaierProjectDraftFile): string {
  const name = typeof draft.project.metadata?.name === 'string'
    ? draft.project.metadata.name.trim()
    : ''
  return name || text.value.documents.draftRecovery.unknownName
}

function formatDraftUpdatedAt(updatedAt: number): string {
  return new Intl.DateTimeFormat(locale.value === 'zh' ? 'zh-CN' : 'en-US', {
    dateStyle: 'medium',
    timeStyle: 'short',
  }).format(new Date(updatedAt))
}

function scheduleProjectDraftSave(current: Painter): void {
  if (restoringProjectDraft)
    return
  if (projectDraftSaveTimer)
    clearTimeout(projectDraftSaveTimer)

  projectDraftSaveTimer = setTimeout(() => {
    projectDraftSaveTimer = undefined
    void saveProjectDraftNow(current)
  }, PROJECT_DRAFT_SAVE_DEBOUNCE_MS)
}

async function saveProjectDraftNow(current: Painter): Promise<void> {
  if (!import.meta.client)
    return

  const activeDocument = current.getDocuments().find(document => document.active)
  if (!activeDocument?.dirty)
    return

  try {
    await writeCurrentProjectDraft(current)
  }
  catch (error) {
    reportProjectDraftSaveFailure(error)
  }
}

async function saveProjectDraftBeforeNavigation(current: Painter): Promise<void> {
  if (!import.meta.client)
    return

  const activeDocument = current.getDocuments().find(document => document.active)
  if (!activeDocument?.dirty)
    return

  await persistProjectDraftBeforeNavigation(
    () => writeCurrentProjectDraft(current),
    reportProjectDraftSaveFailure,
  )
}

function reportProjectDraftSaveFailure(error: unknown): void {
  console.error('Failed to write Saier local project draft.', error)
  showSiteNotice('error', text.value.notices.projectDraftSaveFailed, errorMessage(error))
}

async function writeCurrentProjectDraft(current: Painter): Promise<void> {
  if (watermarkDocuments.isManaged(current.getActiveDocumentId())) {
    const workspace = watermarkDocuments.active.value
    if (workspace) {
      await watermarkDocuments.drafts.save(workspace)
      const failure = watermarkDocuments.drafts.status(workspace)?.error
      if (failure)
        throw new Error(failure)
    }
    return
  }

  const draft = createProjectDraft(current.exportProject())
  await queueProjectDraftStorage(() => writeProjectDraft(draft))
}

async function clearProjectDraftIfClean(current: Painter): Promise<void> {
  if (!import.meta.client)
    return

  if (!current.hasUnsavedChanges())
    await clearStoredProjectDraft()
  else
    scheduleProjectDraftSave(current)
}

async function clearStoredProjectDraft(): Promise<void> {
  try {
    await queueProjectDraftStorage(() => clearProjectDraft())
  }
  catch (error) {
    console.error('Failed to clear Saier local project draft.', error)
    showSiteNotice('error', text.value.notices.projectDraftClearFailed, errorMessage(error))
  }
}

function queueProjectDraftStorage(operation: () => Promise<void>): Promise<void> {
  const queued = projectDraftStorageQueue.then(operation, operation)
  projectDraftStorageQueue = queued.catch(() => {})
  return queued
}

function showProjectImportFailure(reason: ProjectImportFailureReason): void {
  showSiteNotice('error', text.value.notices.projectImportFailed, projectImportFailureMessage(reason))
}

function projectImportFailureMessage(reason: ProjectImportFailureReason): string {
  switch (reason) {
    case 'read-failed':
      return text.value.notices.projectImportReadFailed
    case 'invalid-json':
      return text.value.notices.projectImportInvalidJson
    case 'invalid-project':
      return text.value.notices.projectImportInvalidProject
  }
}

function brushImportFailureMessage(error: unknown): string | undefined {
  if (!isBrushPresetImportError(error))
    return errorMessage(error)

  switch (error.reason) {
    case 'empty_file':
    case 'unsupported_format':
      return text.value.notices.brushImportUnsupported
    case 'invalid_abr':
      return text.value.notices.brushImportInvalidAbr
    case 'invalid_mypaint':
      return text.value.notices.brushImportInvalidMyPaint
    case 'invalid_png_card':
      return text.value.notices.brushImportInvalidPngCard
    case 'invalid_saierbrush':
      return text.value.notices.brushImportInvalidSaierBrush
    case 'unsupported_sai':
      return text.value.notices.brushImportUnsupportedSai
  }
}

function showSiteNotice(type: SiteNoticeItem['type'], title: string, message?: string): void {
  const notice: SiteNoticeItem = {
    id: ++siteNoticeId,
    type,
    title,
    ...(message ? { message } : {}),
  }
  siteNotices.value = [
    ...siteNotices.value.filter(item => item.title !== title),
    notice,
  ].slice(-4)
}

function showUnavailableBrushPresetNotice(payload: UnavailableBrushPresetPayload): void {
  const reason = payload.reason === 'missing-engine'
    ? text.value.notices.brushPresetMissingEngine
    : text.value.notices.brushPresetRequiresSampler
  showSiteNotice('warning', text.value.notices.brushPresetUnavailable, `${payload.presetName}: ${reason}`)
}

function closeSiteNotice(id: number): void {
  siteNotices.value = siteNotices.value.filter(item => item.id !== id)
}

function errorMessage(error: unknown): string | undefined {
  if (error instanceof Error && error.message)
    return error.message
  return typeof error === 'string' && error ? error : undefined
}

async function extractBase64(): Promise<string | undefined> {
  painter.value?.confirmTransform()
  const dataUrl = await painter.value?.extractCanvas('base64', { mode: 'content' })
  return typeof dataUrl === 'string' ? dataUrl : undefined
}

function layerLabel(index: number): string {
  return `${text.value.layers.defaultLayerName} ${index}`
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

function moveActiveLayer(offset: 1 | -1): void {
  if (!ensureCloudRoomCanEdit())
    return

  const layer = activeLayer.value
  if (!layer)
    return

  const nextIndex = activeLayerIndex.value + offset
  if (nextIndex < 0 || nextIndex >= layers.value.length)
    return

  layerActions.move(layer.id, nextIndex)
  void submitCloudRoomLayerCommand({
    args: { id: layer.id, toIndex: nextIndex },
    command: 'move',
  })
}

function onExtract(dataUrl: string): void {
  exportPreview.value = dataUrl
}

async function applyLayerFilter(command: SitePainterFilterCommand): Promise<void> {
  if (!ensureCloudRoomCanEdit())
    return

  const p = painter.value
  const layerId = activeLayerId.value
  if (!p || !layerId || !isTiledSurfaceAccessBackend(p.surface))
    return

  const surface = p.surface.getSurface(layerId)
  const patch = createLayerFilterPatch(layerId, surface, command)
  if (!patch)
    return

  p.recordStrokePatch(patch)
  p.flushSurfaceUploads()
  lastFilterCommand.value = command
  await Promise.all([
    refreshLayerThumbnails(),
    refreshMemory(),
  ])
}

async function previewExport(): Promise<void> {
  const dataUrl = await extractBase64()
  if (dataUrl)
    onExtract(dataUrl)
}

async function repeatFilter(): Promise<void> {
  const command = lastFilterCommand.value
  if (command)
    await applyLayerFilter(command)
}

function removeActiveLayer(): void {
  if (!ensureCloudRoomCanEdit())
    return

  const layer = activeLayer.value
  if (!layer || !canRemoveLayer.value)
    return

  layerActions.remove(layer.id)
  void submitCloudRoomLayerCommand({
    args: { id: layer.id },
    command: 'remove',
  })
}

function setActiveLayerVisible(visible: boolean): void {
  if (watermarkActive.value || watermarkDocuments.busy.value)
    return

  if (!ensureCloudRoomCanEdit())
    return

  const layer = activeLayer.value
  if (layer) {
    layerActions.setVisible(layer.id, visible)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerBooleanArgs(layer.id, 'visible', visible),
      command: 'set-visible',
    })
  }
}

function removeLayer(id: string): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.remove(id)
    void submitCloudRoomLayerCommand({
      args: { id },
      command: 'remove',
    })
  }
}

function moveLayer(id: string, toIndex: number): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.move(id, toIndex)
    void submitCloudRoomLayerCommand({
      args: { id, toIndex },
      command: 'move',
    })
  }
}

function moveLayerNode(id: string, target: Parameters<typeof layerActions.moveNode>[1]): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.moveNode(id, target)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomMoveNodeArgs(id, target),
      command: 'move-node',
    })
  }
}

function ungroupLayer(id: string): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.ungroup(id)
    void submitCloudRoomLayerCommand({
      args: { id },
      command: 'ungroup',
    })
  }
}

function setLayerVisible(id: string, visible: boolean): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setVisible(id, visible)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerBooleanArgs(id, 'visible', visible),
      command: 'set-visible',
    })
  }
}

function setLayerOpacity(id: string, opacity: number): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setOpacity(id, opacity)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerValueArgs(id, 'opacity', opacity),
      command: 'set-opacity',
    })
  }
}

function setLayerBlendMode(id: string, blendMode: Parameters<typeof layerActions.setBlendMode>[1]): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setBlendMode(id, blendMode)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerValueArgs(id, 'blendMode', blendMode),
      command: 'set-blend-mode',
    })
  }
}

function setLayerLabel(id: string, label: string): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setLabel(id, label)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerValueArgs(id, 'label', label),
      command: 'set-label',
    })
  }
}

function setLayerLockAlpha(id: string, lockAlpha: boolean): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setLockAlpha(id, lockAlpha)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerBooleanArgs(id, 'lockAlpha', lockAlpha),
      command: 'set-lock-alpha',
    })
  }
}

function setLayerClip(id: string, clip: boolean): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setClip(id, clip)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerBooleanArgs(id, 'clip', clip),
      command: 'set-clip',
    })
  }
}

function addLayerMask(id: string): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.addMask(id)
    void submitCloudRoomLayerCommand({
      args: { id, maskId: `${id}:mask` },
      command: 'add-mask',
    })
  }
}

function removeLayerMask(id: string): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.removeMask(id)
    void submitCloudRoomLayerCommand({
      args: { id },
      command: 'remove-mask',
    })
  }
}

function setLayerMaskEnabled(id: string, enabled: boolean): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setMaskEnabled(id, enabled)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerBooleanArgs(id, 'enabled', enabled),
      command: 'set-mask-enabled',
    })
  }
}

function setLayerGroupCollapsed(id: string, collapsed: boolean): void {
  if (ensureCloudRoomCanEdit()) {
    layerActions.setGroupCollapsed(id, collapsed)
    void submitCloudRoomLayerCommand({
      args: createCloudRoomLayerBooleanArgs(id, 'collapsed', collapsed),
      command: 'set-group-collapsed',
    })
  }
}

function setColorSectionVisible(sectionId: SitePainterColorSectionId, visible: boolean): void {
  colorSectionVisibility[sectionId] = visible
}

function setPanelVisible(panelId: SitePainterPanelId, visible: boolean): void {
  panelVisibility[panelId] = visible
  const plugin = editorPlugins.all.find(plugin => plugin.panelId === panelId)
  if (plugin)
    editorPlugins.toggle(plugin.id, visible)
}

function setStabilizerStrength(strength: number): void {
  const next = normalizeStabilizerStrength(strength)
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

  if (tab.kind === 'activity') {
    showActivity()
    return
  }
  switchDocument(tab.documentId)
}

async function closeWorkspaceTab(tab: SiteWorkspaceTab): Promise<void> {
  if (watermarkDocuments.busy.value)
    return

  if (tab.kind === 'activity') {
    await closeActivity()
    return
  }
  await closeDocument(tab.documentId)
}

async function openActivity(pluginId: string): Promise<void> {
  if (watermarkDocuments.busy.value)
    return

  if (!isSiteActivityPluginType(pluginId))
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

  return requestUnsavedChangesConfirmation()
}

function requestUnsavedChangesConfirmation(): Promise<boolean> {
  if (unsavedChangesConfirmRequest.value)
    return Promise.resolve(false)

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
  const message = cloudRoomErrorMessage.value || text.value.cloudRooms.backendUnavailable
  showSiteNotice('error', text.value.cloudRooms.errorTitle, message)
}

function isRoomWriteCommand(command: SitePainterCommand): boolean {
  if (command === 'app:keyboard-shortcuts'
    || command === 'file:cloud-room'
    || command === 'file:download'
    || command === 'file:export-preview'
    || command === 'file:save-project'
    || command === 'recording:clear'
    || command === 'recording:export-log'
    || command === 'recording:import-log'
    || command === 'recording:apply-to-canvas'
    || command === 'recording:pause'
    || command === 'recording:play'
    || command === 'recording:step-forward'
    || command === 'recording:replay-last'
    || command === 'recording:close-preview'
    || command === 'recording:seek-start'
    || command === 'recording:toggle'
    || command === 'view:reset'
    || command === 'view:zoom-in'
    || command === 'view:zoom-out'
    || command === 'tool:drag') {
    return false
  }

  return true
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
      return canReplayStrokeRecording.value
    case 'recording:clear':
      return strokeRecordingCount.value > 0
    case 'recording:export-log':
    case 'recording:apply-to-canvas':
      return strokeRecordingCount.value > 0
    case 'recording:play':
    case 'recording:step-forward':
      return canReplayStrokeRecording.value && strokeReplayPosition.value < strokeRecordingCount.value
    case 'recording:pause':
      return strokeReplayPlaying.value
    case 'recording:close-preview':
      return strokeReplayPreviewing.value
    case 'recording:seek-start':
      return strokeReplayPosition.value > 0
    default:
      return true
  }
}

function createLayerFilterPatch(layerId: string, surface: TiledSurface, command: SitePainterFilterCommand): StrokePatch | undefined {
  const tilePatches: TilePatch[] = []
  let rect = emptyRect()

  for (const tile of surface.allocatedTiles) {
    const before = tile.cloneData()
    const after = new Uint8ClampedArray(before)
    const changed = command === 'filter:invert'
      ? invertPixels(after)
      : grayscalePixels(after)

    if (!changed || samePixels(before, after))
      continue

    surface.writeTileData(tile.tileX, tile.tileY, after)
    rect = unionRects(rect, surface.tileRect(tile.tileX, tile.tileY))
    tilePatches.push({
      layerId,
      tileX: tile.tileX,
      tileY: tile.tileY,
      before: new Uint8Array(before),
      after: new Uint8Array(after),
    })
  }

  if (tilePatches.length === 0)
    return undefined

  return {
    layerId,
    rect,
    before: tilePatches,
    after: tilePatches,
  }
}

function emptyRect(): StrokePatch['rect'] {
  return { x: 0, y: 0, width: 0, height: 0 }
}

function grayscalePixels(pixels: Uint8ClampedArray): boolean {
  let changed = false
  for (let offset = 0; offset < pixels.length; offset += 4) {
    if (pixels[offset + 3] === 0)
      continue

    const gray = Math.round(
      pixels[offset]! * 0.299
      + pixels[offset + 1]! * 0.587
      + pixels[offset + 2]! * 0.114,
    )
    if (pixels[offset] === gray && pixels[offset + 1] === gray && pixels[offset + 2] === gray)
      continue

    pixels[offset] = gray
    pixels[offset + 1] = gray
    pixels[offset + 2] = gray
    changed = true
  }
  return changed
}

function invertPixels(pixels: Uint8ClampedArray): boolean {
  let changed = false
  for (let offset = 0; offset < pixels.length; offset += 4) {
    if (pixels[offset + 3] === 0)
      continue

    pixels[offset] = 255 - pixels[offset]!
    pixels[offset + 1] = 255 - pixels[offset + 1]!
    pixels[offset + 2] = 255 - pixels[offset + 2]!
    changed = true
  }
  return changed
}

function isEmptyRect(rect: StrokePatch['rect']): boolean {
  return rect.width <= 0 || rect.height <= 0
}

function isTiledSurfaceAccessBackend(surface: unknown): surface is { getSurface: (layerId: string) => TiledSurface } {
  return typeof surface === 'object'
    && surface !== null
    && 'getSurface' in surface
    && typeof surface.getSurface === 'function'
}

function isSitePainterTool(tool: unknown): tool is SitePainterTool {
  return tool === 'brush'
    || tool === 'drag'
    || tool === 'eraser'
    || tool === 'image'
    || tool === 'selection'
}

function clampInteger(value: number, min: number, max: number): number {
  if (!Number.isFinite(value))
    return min
  return Math.max(min, Math.min(max, Math.round(value)))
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

function normalizeStabilizerStrength(strength: number): number {
  return Number.isFinite(strength) ? Math.max(0, Math.min(15, Math.round(strength))) : 0
}

function samePixels(a: Uint8ClampedArray, b: Uint8ClampedArray): boolean {
  if (a.length !== b.length)
    return false

  for (let index = 0; index < a.length; index++) {
    if (a[index] !== b[index])
      return false
  }
  return true
}

function unionRects(a: StrokePatch['rect'], b: StrokePatch['rect']): StrokePatch['rect'] {
  if (isEmptyRect(a))
    return isEmptyRect(b) ? emptyRect() : { ...b }
  if (isEmptyRect(b))
    return { ...a }

  const x = Math.min(a.x, b.x)
  const y = Math.min(a.y, b.y)
  const right = Math.max(a.x + a.width, b.x + b.width)
  const bottom = Math.max(a.y + a.height, b.y + b.height)
  return { x, y, width: right - x, height: bottom - y }
}

function projectFileName(project: SaierProjectFile): string {
  return typeof project.metadata?.name === 'string' && project.metadata.name.trim()
    ? project.metadata.name
    : 'saier'
}

function safeFileName(name: string): string {
  return name
    .trim()
    .replace(/[^\w.-]+/g, '-')
    .replace(/^-+|-+$/g, '')
    || 'saier'
}

async function createSiteCloudRoomE2eState(): Promise<SiteCloudRoomE2eState> {
  const session = cloudRoomSession.value

  return {
    activeLayerId: activeLayerId.value ?? undefined,
    canvasHash: await createSiteCloudRoomE2eCanvasHash(),
    headRevision: session?.room.headRevision ?? 0,
    latestSnapshotRevision: session?.room.latestSnapshotRevision ?? 0,
    layers: layers.value.map(layer => ({
      id: layer.id,
      label: layer.label,
      visible: layer.visible,
    })),
    notices: siteNotices.value.map(notice => ({
      message: notice.message,
      title: notice.title,
      type: notice.type,
    })),
    readOnly: session?.readOnly ?? false,
    role: session?.role,
    roomId: session?.room.id,
  }
}

async function createSiteCloudRoomE2eCanvasHash(): Promise<string> {
  const dataUrl = await painter.value?.extractCanvas('base64', { mode: 'preview' })
  return hashString(typeof dataUrl === 'string' ? dataUrl : '')
}

async function drawSiteCloudRoomE2eDab(options: SiteCloudRoomE2eDabOptions = {}): Promise<SiteCloudRoomE2eState> {
  if (!ensureCloudRoomCanEdit())
    return createSiteCloudRoomE2eState()

  const current = painter.value
  const layerId = activeLayerId.value
  if (!current || !layerId)
    return createSiteCloudRoomE2eState()

  current.surface.beginStroke(layerId)
  current.surface.paintDab(layerId, {
    color: {
      a: options.a ?? 1,
      b: options.b ?? 0,
      g: options.g ?? 0,
      r: options.r ?? 1,
    },
    hardness: options.hardness ?? 0,
    opacity: options.opacity ?? 1,
    radius: options.radius ?? 10,
    x: options.x ?? 48,
    y: options.y ?? 48,
  }, 'normal')
  const patch = current.surface.endStroke(layerId)
  current.recordStrokePatch(patch)
  current.flushSurfaceUploads()

  await Promise.all([
    refreshLayerThumbnails(),
    refreshMemory(),
    navigatorActions.refreshThumbnail(),
  ])
  await Promise.resolve()

  return createSiteCloudRoomE2eState()
}

async function addSiteCloudRoomE2eLayer(id: string): Promise<SiteCloudRoomE2eState> {
  addLayer({ id })
  await Promise.resolve()
  return createSiteCloudRoomE2eState()
}

async function tryReadOnlyAddSiteCloudRoomE2eLayer(id: string): Promise<SiteCloudRoomE2eState> {
  if (isCloudRoomReadOnly.value)
    addLayer({ id })
  await Promise.resolve()
  return createSiteCloudRoomE2eState()
}

async function syncSiteCloudRoomE2eNow(): Promise<SiteCloudRoomE2eState> {
  await syncCloudRoomOperations()
  return createSiteCloudRoomE2eState()
}

function hashString(value: string): string {
  let hash = 2166136261
  for (let index = 0; index < value.length; index++) {
    hash ^= value.charCodeAt(index)
    hash = Math.imul(hash, 16777619)
  }
  return hash.toString(16).padStart(8, '0')
}

function installSiteCloudRoomE2eBridge(): void {
  if (!import.meta.client || !import.meta.dev)
    return

  const target = globalThis as typeof globalThis & {
    __SAIER_SITE_E2E__?: SiteCloudRoomE2eBridge
  }
  target.__SAIER_SITE_E2E__ = {
    addLayer: addSiteCloudRoomE2eLayer,
    drawDab: drawSiteCloudRoomE2eDab,
    state: createSiteCloudRoomE2eState,
    syncNow: syncSiteCloudRoomE2eNow,
    tryReadOnlyAddLayer: tryReadOnlyAddSiteCloudRoomE2eLayer,
  }
}

installSiteCloudRoomE2eBridge()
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
      <button
        type="button"
        class="site-preview-pill"
        @click="openClientGuideDialog"
      >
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
        :soft-proof-enabled="webSoftProofEnabled"
        @toggle-editor-plugin="toggleEditorPlugin"
        @toggle-print-guides="togglePrintTemplateGuides"
        @toggle-print-mask="togglePrintTemplateMask"
        @toggle-soft-proof="toggleWebSoftProof"
        @open-print-mockup3d="openPrintMockup3d"
        @clear-print-template="clearActivePrintTemplate"
        @command="handleMenuCommand"
        @open-about="openAboutDialog"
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
          :can-replay-recording="canReplayStrokeRecording"
          :can-undo="state?.history.canUndo ?? false"
          :disabled="!painter"
          :labels="toolbarLabels"
          :recording-count="strokeRecordingCount"
          :recording-enabled="strokeRecordingEnabled"
          :stabilizer-strength="stabilizerStrength"
          @command="handleMenuCommand"
          @update:stabilizer-strength="setStabilizerStrength"
        />
        <SiteStrokeReplayControls
          v-if="!watermarkActive"
          :count="strokeRecordingCount"
          :disabled="!painter"
          :labels="text.recording"
          :playing="strokeReplayPlaying"
          :position="strokeReplayPosition"
          :previewing="strokeReplayPreviewing"
          :speed="strokeReplaySpeed"
          @command="handleMenuCommand"
          @seek="seekStrokeReplay"
          @update:speed="setStrokeReplaySpeed"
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
        <button
          type="button"
          class="site-preview-banner__cta"
          @click="openClientGuideDialog"
        >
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
          @open-studio="openBrushStudio()"
          @open-marketplace="openBrushMarketplace()"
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
        @extract="onExtract"
      />
    </template>

    <template #panel-actions="{ panelId }">
      <template v-if="painter && !watermarkActive && panelId === 'layers'">
        <PainterIconButton size="sm" :title="text.layers.addGroup" icon="i-ph-folder-plus" @pointerdown.stop @click.stop="addGroup()" />
        <PainterIconButton size="sm" :title="text.layers.addLayer" icon="i-ph-plus" @pointerdown.stop @click.stop="addLayer()" />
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
        @add="addLayer"
        @add-group="addGroup"
        @remove="removeLayer"
        @move="moveLayer"
        @move-node="moveLayerNode"
        @select="layerActions.setActive"
        @ungroup="ungroupLayer"
        @update:visible="setLayerVisible"
        @update:opacity="setLayerOpacity"
        @update:blend-mode="setLayerBlendMode"
        @update:label="setLayerLabel"
        @update:lock-alpha="setLayerLockAlpha"
        @update:clip="setLayerClip"
        @add-mask="addLayerMask"
        @remove-mask="removeLayerMask"
        @update:mask-enabled="setLayerMaskEnabled"
        @update:paint-target="layerActions.setPaintTarget"
        @update:group-collapsed="setLayerGroupCollapsed"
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
          :class="{ 'is-cmyk-soft-proof': webSoftProofEnabled }"
        />
        <SitePrintTemplateOverlay
          :template="activePrintTemplate"
          :viewport="viewport"
          :soft-proof-enabled="webSoftProofEnabled"
          :transparent-background="activeTransparentBackground"
          :locale="locale"
          :die-cut-path="acrylicDieCutPath"
          :die-cut-enabled="acrylicDieCutEnabled"
          @toggle-guides="togglePrintTemplateGuides"
          @toggle-mask="togglePrintTemplateMask"
          @toggle-soft-proof="toggleWebSoftProof"
          @toggle-die-cut="toggleAcrylicDieCut"
          @open3d-mockup="openPrintMockup3d"
          @clear-template="clearActivePrintTemplate"
        />
        <div v-if="watermarkDocuments.busy.value" class="site-stroke-replay-blocker" role="status">
          正在处理水印图层…
        </div>
        <canvas
          v-show="strokeReplayPreviewing"
          ref="strokeReplayCanvas"
          aria-hidden="true"
          class="site-stroke-replay-canvas"
        />
        <div
          v-if="strokeReplayPreviewing"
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
    :open="projectDraftRecoveryOpen"
    :labels="text.documents.draftRecovery"
    :meta="projectDraftRecoveryMeta"
    @discard="discardLocalProjectDraft"
    @restore="restoreLocalProjectDraft"
  />

  <SiteImageImportDialog
    :request="imageImportRequest"
    :busy="imageFileBusy"
    :labels="imageFileLabels"
    @close="cancelImageImport"
    @import="importPendingImage"
  />
  <SiteImageExportDialog
    :open="imageExportOpen"
    :busy="imageFileBusy"
    :name="imageExportName"
    :size="imageExportSize"
    :labels="imageFileLabels"
    @close="imageExportOpen = false"
    @download="downloadImage"
  />

  <SiteNewCanvasDialog
    :open="newCanvasDialogOpen"
    :next-index="documents.length + 1"
    :labels="text.documents"
    :locale="locale"
    @close="closeNewCanvasDialog"
    @create="createCanvasDocument"
  />

  <SitePrintMockup3DModal
    :open="printMockup3dOpen"
    :template="activePrintTemplate"
    :soft-proof-enabled="webSoftProofEnabled"
    :transparent-background="activeTransparentBackground"
    :locale="locale"
    :is-dark="resolvedTheme === 'dark'"
    :capture-artwork="capturePrintMockupArtwork"
    @close="printMockup3dOpen = false"
  />

  <SiteConfirmDialog
    :open="unsavedChangesDialogOpen"
    :title="text.documents.unsavedChangesTitle"
    :message="text.documents.unsavedChangesConfirm"
    :cancel-label="text.documents.cancel"
    :confirm-label="text.documents.discardChanges"
    @cancel="resolveUnsavedChangesConfirmation(false)"
    @confirm="resolveUnsavedChangesConfirmation(true)"
  />

  <SiteKeyboardShortcutsDialog
    :open="keyboardShortcutsDialogOpen"
    :labels="text.shortcuts"
    :rows="shortcutRows"
    @close="closeKeyboardShortcutsDialog"
    @reset-defaults="resetKeyboardShortcuts"
  />

  <SiteAboutDialog
    :app-name="text.appName"
    :client-guide-label="text.webPreviewBanner.compareAction"
    :labels="text.about"
    :open="aboutDialogOpen"
    :version="siteVersion"
    @close="closeAboutDialog"
    @open-client-guide="openClientGuideDialog"
  />

  <SiteClientGuideDialog
    download-href="https://www.yunle.fun/apps/saier"
    download-page-href="/download"
    :labels="text.clientGuide"
    :open="clientGuideDialogOpen"
    releases-href="https://github.com/YunYouJun/saier/releases"
    @close="closeClientGuideDialog"
  />

  <SiteCloudRoomDialog
    :default-title="cloudRoomDefaultTitle"
    :error-message="cloudRoomErrorMessage"
    :is-authenticated="isYunlefunAuthenticated"
    :labels="text.cloudRooms"
    :open="cloudRoomDialogOpen"
    :session="cloudRoomSession"
    :share-url="cloudRoomShareUrl"
    :status="cloudRoomStatus"
    :upload-progress="cloudRoomUploadProgress"
    @close="closeCloudRoomDialog"
    @create="createCloudRoomFromCurrent"
    @join="joinCloudRoom"
    @leave="leaveCloudRoom"
    @login="loginWithYunlefunForCloudRoom"
    @set-member-role="updateCloudRoomMemberRole"
    @set-room-mode="updateCloudRoomMode"
    @share="shareCloudRoom"
  />

  <SiteCloudSyncDialog
    :brush-library-count="brushLibraryCount"
    :brush-library-error-message="brushLibraryErrorMessage"
    :brush-library-last-synced-at="brushLibraryLastSyncedAt"
    :brush-library-status="brushLibraryStatus"
    :error-message="cloudFileErrorMessage"
    :files="cloudFiles"
    :is-authenticated="storageAuthenticated"
    :file-account="storageAccount.account.value?.uid"
    @disconnect="storageAccount.clear()"
    :is-member="isYunlefunMember"
    :labels="text.cloudFiles"
    :max-bytes="cloudFileMaxBytes"
    :open="cloudSyncDialogOpen"
    :quota="cloudFileQuota"
    :status="cloudFileStatus"
    :upload-progress="cloudFileUploadProgress"
    @close="closeCloudSyncDialog"
    @load-file="loadCloudProject"
    @login="loginWithYunlefunForCloudSync"
    @refresh="refreshCloudFiles"
    @remove-file="deleteCloudProject"
    @rename-file="renameCloudProject"
    @sync-brush-library="syncBrushLibraryNow"
    @upload-current="uploadCurrentProjectToCloud"
  />

  <BrushStudioDialog
    :open="brushStudioOpen"
    :preset="brushStudioPreset"
    :labels="text.brushStudio"
    @close="brushStudioOpen = false"
    @apply="applyStudioBrushPreset($event, false)"
    @save-as-new="applyStudioBrushPreset($event, true)"
    @export-package="(json, fileName) => downloadTextAsFile(json, fileName)"
    @export-share-card="handleExportBrushShareCard"
    @copy-share-link="(payload) => handleCopyBrushShareLink(payload)"
    @publish-to-marketplace="handlePublishFromStudio"
  />

  <BrushMarketplaceDialog
    :key="marketAccount?.uid ?? 'guest'"
    :account-id="marketAccount?.uid"
    :draft="marketDraft"
    :open="brushMarketplaceOpen"
    @login="signInWithYunlefunPreservingDraft()"
    :provider="brushMarketplaceProvider"
    :user-presets="painter ? painter.brush.listPresets().filter(item => item.custom) : []"
    :installed-preset-ids="painter ? painter.brush.listPresets().map(item => item.id) : []"
    :locale="locale"
    :labels="text.brushMarketplace"
    @close="brushMarketplaceOpen = false"
    @install="installMarketplaceEntry"
    @remix="handleRemixMarketplacePreset"
    @import-file="importBrushFile"
    @export-package="(json, fileName) => downloadTextAsFile(json, fileName)"
    @export-share-card="handleExportBrushShareCard"
    @copy-share-link="(payload) => handleCopyBrushShareLink(payload)"
    @copy-pr-json="handleCopyMarketplacePrJson"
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
  color: #fff;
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
  z-index: 31;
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
