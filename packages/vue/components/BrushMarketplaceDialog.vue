<script lang="ts" setup>
import type {
  BrushCreatorDashboard,
  BrushDab,
  BrushDistributionMode,
  BrushEngine,
  BrushLicense,
  BrushMarketplaceCategory,
  BrushMarketplaceDistributionFilter,
  BrushMarketplaceEntry,
  BrushMarketplaceProvider,
  BrushMarketplaceSort,
  BrushOrderSummary,
  BrushPreset,
  BrushSupportLink,
} from '@saier/core'
import {
  classifySupportPlatform,
  createBrushEngineFromPreset,
  createBrushPackage,
  createDefaultBrushEngineRegistry,
  createRemixPreset,
  dabSampleRect,
  encodeBrushSharePayload,
  filterMarketplaceEntries,
  formatSupportPlatformName,
  isSmudgeBrushEngine,
  normalizeSupportLinks,
  parseBrushPackage,
  rasterizeDab,
  registerCustomBrushTip,
  registerCustomPaperTexture,
  renderBrushPreview,
  resolveMarketplaceEntryMeta,
  sanitizeExternalHttpsUrl,
  serializeBrushPackage,
  Stabilizer,
  TiledSurface,
  unpremultiplyRgba,
} from '@saier/core'
import type { BrushMarketplaceLabels } from '../types/brush'
import { computed, ref, shallowRef, watch } from 'vue'
import PainterDialog from './PainterDialog.vue'
import '../styles/tokens.css'

export type { BrushMarketplaceLabels }

const DEFAULT_LABELS: BrushMarketplaceLabels = {
  title: 'Open-Source Brush Marketplace',
  close: 'Close',
  tabExplore: 'Explore Plaza',
  tabUpload: 'Share & Upload',
  tabOrders: 'Orders & Earnings',
  searchPlaceholder: 'Search brushes, authors, tags…',
  sortPopular: 'Popular',
  sortNewest: 'Newest',
  sortName: 'Name',
  allCategories: 'All',
  categoryLineart: 'Lineart',
  categorySketch: 'Sketch',
  categoryPainting: 'Painting',
  categoryWatercolor: 'Watercolor',
  categoryTexture: 'Texture',
  categoryFx: 'FX & Scatter',
  categoryCommunity: 'Community',
  allLicenses: 'All licenses',
  allEditions: 'All editions',
  editionFree: 'Free open-source',
  editionSample: 'Free sample (+ full pack)',
  editionPaid: 'Paid (Points)',
  sampleBadge: 'Sample',
  paidBadge: 'pts',
  ownedBadge: 'Owned',
  unlockFullPack: 'Unlock',
  installOwnedPack: 'Install Full',
  insufficientCoinsHint: 'Not enough points',
  topUpDeficitBtn: 'Top up',
  scopePurchased: 'Purchased',
  fullPackBtn: 'Full Pack',
  tryLive: 'Try Live',
  install: 'Install',
  installed: 'Installed',
  remix: 'Remix',
  downloads: 'installs',
  likes: 'likes',
  liveTrialTitle: 'Live Brush Trial',
  liveTrialClear: 'Clear',
  selectPresetLabel: 'Choose a custom brush to share',
  importFileLabel: 'Or import .saierbrush / .myb / .abr / Share PNG',
  categoryLabel: 'Category',
  descriptionLabel: 'Description',
  authorLabel: 'Author name',
  licenseLabel: 'Open-source license',
  distributionLabel: 'Edition',
  distributionFreeOption: 'Free open-source',
  distributionSampleOption: 'Free sample + Full pack link',
  fullPackUrlLabel: 'Full pack external URL (https://)',
  fullPackUrlPlaceholder: 'https://booth.pm/en/items/... or Gumroad / Afdian',
  fullPackLabelLabel: 'Full pack label (optional)',
  fullPackLabelPlaceholder: 'e.g. Full 18-brush oil set',
  supportLinksLabel: 'Creator support / store links (optional, 1 per line, max 4)',
  supportLinksHint: 'Supports Afdian, Ko-fi, Gumroad, BOOTH, Patreon, GitHub Sponsors, or HTTPS website.',
  invalidUrlHint: 'Only valid https:// URLs without credentials are allowed.',
  publishBtn: 'Publish to Plaza',
  downloadPackBtn: 'Download .saierbrush',
  shareCardBtn: 'Download Share Card PNG',
  copyLinkBtn: 'Copy Live Trial Link',
  copyPrJsonBtn: 'Copy Catalog PR JSON',
  emptyState: 'No matching brushes found.',
}

const props = withDefaults(defineProps<{
  accountId?: string
  draft?: BrushPreset
  open: boolean
  provider: BrushMarketplaceProvider
  userPresets: BrushPreset[]
  installedPresetIds?: string[]
  locale?: 'en' | 'zh'
  labels?: Partial<BrushMarketplaceLabels>
}>(), {
  installedPresetIds: () => [],
  locale: 'en',
  labels: () => ({}),
})

const emit = defineEmits<{
  'login': []
  'close': []
  'copyPrJson': [entry: BrushMarketplaceEntry]
  'copyShareLink': [payload: string, preset: BrushPreset]
  'exportPackage': [json: string, fileName: string]
  'exportShareCard': [preset: BrushPreset]
  'importFile': [file: File]
  'install': [entry: BrushMarketplaceEntry]
  'published': [entry: BrushMarketplaceEntry]
  'remix': [preset: BrushPreset]
  'topup': [payload: { slug: string, deficitCoins: number, requiredCoins: number, balance: number }]
}>()

const text = computed(() => ({ ...DEFAULT_LABELS, ...props.labels }))

const activeTab = shallowRef<'explore' | 'upload' | 'orders'>('explore')
const entries = ref<BrushMarketplaceEntry[]>([])
const loading = shallowRef(false)
const myOrders = ref<BrushOrderSummary[]>([])
const creatorDashboard = ref<BrushCreatorDashboard | null>(null)
const ordersLoaded = shallowRef(false)
const ordersLoading = shallowRef(false)
const ordersError = shallowRef('')
const ordersNotice = shallowRef('')
let ordersGeneration = 0

const query = ref('')
const selectedCategory = shallowRef<BrushMarketplaceCategory>('all')
const selectedLicense = shallowRef<BrushLicense | 'all'>('all')
const selectedDistribution = shallowRef<BrushMarketplaceDistributionFilter>('all')
const selectedSort = shallowRef<BrushMarketplaceSort>('popular')

const trialEntry = shallowRef<BrushMarketplaceEntry | null>(null)
const trialCanvasEl = shallowRef<HTMLCanvasElement>()
const cardCanvases = new Map<string, HTMLCanvasElement>()
const previewCache = new Map<string, Uint8ClampedArray>()

// Upload / share state
const shareablePresets = computed(() => props.draft ? [props.draft, ...props.userPresets.filter(item => item.id !== props.draft?.id)] : props.userPresets)
const selectedShareId = shallowRef(props.userPresets[0]?.id ?? '')
const uploadCategory = shallowRef<Exclude<BrushMarketplaceCategory, 'all'>>('community')
const uploadDescription = ref('')
const uploadAuthor = ref('')
const uploadLicense = shallowRef<BrushLicense>('CC0-1.0')
const uploadDistribution = shallowRef<BrushDistributionMode>('free')
const uploadFullPackUrl = ref('')
const uploadFullPackLabel = ref('')
const uploadSupportLinksText = ref('')
const uploadPreviewCanvasEl = shallowRef<HTMLCanvasElement>()

const selectedSharePreset = computed(() => {
  return shareablePresets.value.find(item => item.id === selectedShareId.value)
    ?? shareablePresets.value[0]
})

const parsedUploadSupport = computed<{ links: BrushSupportLink[], invalidLines: string[] }>(() => {
  const lines = uploadSupportLinksText.value
    .split(/\r?\n/)
    .map(line => line.trim())
    .filter(Boolean)
  const invalidLines: string[] = []
  const validRaw: string[] = []
  for (const line of lines) {
    const safe = sanitizeExternalHttpsUrl(line)
    if (!safe)
      invalidLines.push(line)
    else
      validRaw.push(safe)
  }
  return {
    links: normalizeSupportLinks(validRaw),
    invalidLines,
  }
})

const sanitizedUploadFullPackUrl = computed(() => {
  const raw = uploadFullPackUrl.value.trim()
  if (!raw)
    return undefined
  return sanitizeExternalHttpsUrl(raw)
})

const uploadFullPackUrlInvalid = computed(() => {
  return uploadDistribution.value === 'sample'
    && uploadFullPackUrl.value.trim().length > 0
    && !sanitizedUploadFullPackUrl.value
})

const uploadLinksInvalid = computed(() => {
  return uploadFullPackUrlInvalid.value || parsedUploadSupport.value.invalidLines.length > 0
})

watch(selectedSharePreset, (preset) => {
  if (!preset)
    return
  uploadDescription.value = preset.description ?? ''
  uploadAuthor.value = preset.author?.name ?? ''
  uploadLicense.value = preset.license ?? 'CC0-1.0'
  uploadSupportLinksText.value = (preset.author?.supportLinks ?? []).map(link => link.url).join('\n')
  drawUploadPreview()
}, { immediate: true })

const CATEGORIES = computed<Array<{ id: BrushMarketplaceCategory, label: string }>>(() => [
  { id: 'all', label: text.value.allCategories },
  { id: 'lineart', label: text.value.categoryLineart },
  { id: 'sketch', label: text.value.categorySketch },
  { id: 'painting', label: text.value.categoryPainting },
  { id: 'watercolor', label: text.value.categoryWatercolor },
  { id: 'texture', label: text.value.categoryTexture },
  { id: 'fx', label: text.value.categoryFx },
  { id: 'community', label: text.value.categoryCommunity },
])

const UPLOAD_CATEGORIES = computed(() => CATEGORIES.value.filter(c => c.id !== 'all'))

const LICENSES: BrushLicense[] = ['CC0-1.0', 'CC-BY-4.0', 'CC-BY-SA-4.0', 'CC-BY-NC-4.0', 'MPL-2.0']

const zh = computed(() => props.locale === 'zh')
const busy = shallowRef(false)
const failure = shallowRef('')
const offline = shallowRef(false)
const needsLogin = shallowRef(false)
const scope = shallowRef('all')
const publisher = computed(() => entries.value.find(entry => entry.publisherId === scope.value))
const updateSlug = shallowRef('')
const owned = computed(() => entries.value.filter(item => item.mine && !item.hidden))
const visible = computed(() => entries.value.filter(item => {
  if (scope.value === 'mine')
    return item.mine
  if (scope.value === 'saved')
    return item.saved
  if (scope.value === 'purchased')
    return item.owned && item.saleMode === 'paid'
  if (scope.value === 'review')
    return item.moderator && (item.reports || item.hidden)
  return !item.hidden && (scope.value === 'all' || item.publisherId === scope.value)
}))
const filteredEntries = computed(() => filterMarketplaceEntries(visible.value, {
  query: query.value,
  category: selectedCategory.value,
  license: selectedLicense.value,
  distribution: selectedDistribution.value,
  sort: selectedSort.value,
}))

let generation = 0
async function refreshEntries(): Promise<void> {
  const current = ++generation
  loading.value = true
  try {
    const result = await props.provider.listEntries()
    if (current === generation) {
      entries.value = result
      if (!['all', 'mine', 'saved', 'purchased', 'review'].includes(scope.value) && !publisher.value)
        scope.value = 'all'
      offline.value = !!props.provider.offline
      needsLogin.value = !!props.provider.needsLogin
    }
  }
  catch {
    if (current === generation)
      offline.value = true
  }
  finally {
    if (current === generation)
      loading.value = false
  }
}

async function mutate(task: () => Promise<void>): Promise<void> {
  if (busy.value)
    return
  busy.value = true
  failure.value = ''
  try {
    await task()
    await refreshEntries()
  }
  catch (error) {
    const code = error instanceof Error ? error.message : ''
    if (code === '409') {
      failure.value = zh.value ? '版本已变化，请检查最新版本后再更新。' : 'Version changed. Review the latest version before updating.'
      updateSlug.value = ''
      await refreshEntries()
    }
    else if (code === '401') {
      needsLogin.value = true
      failure.value = zh.value ? '请重新登录云乐坊。' : 'Please sign in again.'
    }
    else {
      failure.value = zh.value ? '操作失败，请检查笔刷包、权限和网络后重试。' : 'Request failed. Check the package, permissions and connection.'
    }
  }
  finally {
    busy.value = false
  }
}

function change(action: 'like' | 'save' | 'report' | 'remove' | 'hide' | 'restore', entry: BrushMarketplaceEntry, enabled?: boolean): void {
  if (['report', 'remove', 'hide', 'restore'].includes(action)
    && !window.confirm(zh.value ? `确认对「${entry.name}」执行此操作？` : `Confirm ${action}: ${entry.name}?`))
    return
  void mutate(async () => props.provider.change?.(action, entry, enabled))
}

async function loadOrdersAndEarnings(options: { preserveNotice?: boolean } = {}): Promise<void> {
  if (!props.accountId || (!props.provider.listMyOrders && !props.provider.getCreatorDashboard))
    return
  const current = ++ordersGeneration
  ordersLoading.value = true
  ordersError.value = ''
  if (!options.preserveNotice)
    ordersNotice.value = ''
  try {
    const [ordersResult, dashResult] = await Promise.allSettled([
      props.provider.listMyOrders ? props.provider.listMyOrders() : Promise.resolve(null),
      props.provider.getCreatorDashboard ? props.provider.getCreatorDashboard() : Promise.resolve(null),
    ])
    if (current !== ordersGeneration)
      return

    let authFailed = false
    let failed = false

    if (ordersResult.status === 'fulfilled') {
      if (ordersResult.value !== null) {
        myOrders.value = ordersResult.value
        ordersLoaded.value = true
      }
    }
    else {
      failed = true
      if (ordersResult.reason instanceof Error && ordersResult.reason.message === '401')
        authFailed = true
    }

    if (dashResult.status === 'fulfilled') {
      if (dashResult.value !== null)
        creatorDashboard.value = dashResult.value
    }
    else {
      failed = true
      if (dashResult.reason instanceof Error && dashResult.reason.message === '401')
        authFailed = true
    }

    if (authFailed) {
      myOrders.value = []
      creatorDashboard.value = null
      ordersLoaded.value = false
      ordersNotice.value = ''
      needsLogin.value = true
      ordersError.value = zh.value
        ? '请重新登录云乐坊以查看订单与收益。'
        : 'Please sign in again to view orders and earnings.'
    }
    else if (failed) {
      ordersError.value = zh.value
        ? '订单或收益加载失败，请稍后重试。'
        : 'Failed to load orders or earnings. Please try again.'
    }
    else {
      needsLogin.value = false
    }
  }
  finally {
    if (current === ordersGeneration)
      ordersLoading.value = false
  }
}

async function handleRequestRefund(order: BrushOrderSummary): Promise<void> {
  if (!props.provider.requestRefund || !order.refundable || busy.value || ordersLoading.value)
    return
  const isRetry = Boolean(order.retryRefund || order.status === 'refund_pending')
  const confirmMessage = isRetry
    ? (zh.value ? `确认继续重试退回「${order.slug}」（${order.priceCoins} 云点）？` : `Retry refund for "${order.slug}" (${order.priceCoins} pts)?`)
    : (zh.value ? `确认申请退回「${order.slug}」（${order.priceCoins} 云点）？` : `Refund "${order.slug}" (${order.priceCoins} pts)?`)
  if (!window.confirm(confirmMessage))
    return
  busy.value = true
  failure.value = ''
  ordersError.value = ''
  ordersNotice.value = ''
  const requestAccountId = props.accountId
  try {
    const res = await props.provider.requestRefund(order.orderId, isRetry ? 'retry_refund' : 'buyer_request')
    if (props.accountId !== requestAccountId)
      return
    myOrders.value = myOrders.value.map(item => item.orderId === order.orderId
      ? { ...item, status: 'refunded', refundable: false, retryRefund: false }
      : item)
    const successNotice = zh.value
      ? `已退回 ${res.refundedCoins} 云点，对应权益已撤回。`
      : `Refunded ${res.refundedCoins} pts and revoked entitlement.`
    ordersNotice.value = successNotice
    await Promise.all([loadOrdersAndEarnings({ preserveNotice: true }), refreshEntries()])
    if (props.accountId === requestAccountId && !ordersNotice.value)
      ordersNotice.value = successNotice
  }
  catch (error) {
    if (props.accountId !== requestAccountId)
      return
    const code = error instanceof Error ? error.message : ''
    if (code === '401') {
      resetOrdersState()
      needsLogin.value = true
      failure.value = zh.value ? '请重新登录云乐坊。' : 'Please sign in again.'
    }
    else if (code === '409') {
      myOrders.value = myOrders.value.map(item => item.orderId === order.orderId
        ? { ...item, refundable: false, retryRefund: false }
        : item)
      failure.value = zh.value
        ? '订单状态已变化，当前不可自助退款，已为你刷新最新状态。'
        : 'Order status changed and can no longer be self-refunded. Refreshed latest status.'
      await Promise.all([loadOrdersAndEarnings({ preserveNotice: false }), refreshEntries()])
    }
    else {
      failure.value = zh.value ? '退款暂不可用，请稍后重试或联系客服。' : 'Refund is currently unavailable. Please try again later.'
    }
  }
  finally {
    busy.value = false
  }
}

function orderStatusLabel(status: BrushOrderSummary['status']): string {
  if (status === 'paid')
    return zh.value ? '已支付' : 'Paid'
  if (status === 'refund_pending')
    return zh.value ? '退款处理中' : 'Refund pending'
  if (status === 'refunded')
    return zh.value ? '已退款' : 'Refunded'
  if (status === 'failed')
    return zh.value ? '失败' : 'Failed'
  return zh.value ? '处理中' : 'Pending'
}

function orderDownloadLabel(order: BrushOrderSummary): string {
  if (order.firstDownloadedAt || order.downloadState === 'downloaded')
    return zh.value ? '已下载' : 'Downloaded'
  if (order.downloadState === 'legacy_unknown')
    return zh.value ? '历史订单' : 'Legacy'
  return zh.value ? '未下载' : 'Not downloaded'
}

function ledgerKindLabel(kind: 'sale' | 'refund_reversal' | 'payout'): string {
  if (kind === 'sale')
    return zh.value ? '销售分成' : 'Sale'
  if (kind === 'refund_reversal')
    return zh.value ? '退款冲正' : 'Refund reversal'
  return zh.value ? '已打款结算' : 'Payout'
}

function formatShortDate(iso: string | null): string {
  if (!iso)
    return '—'
  return iso.slice(0, 10)
}

function resetOrdersState(): void {
  ordersGeneration++
  myOrders.value = []
  creatorDashboard.value = null
  ordersLoaded.value = false
  ordersLoading.value = false
  ordersError.value = ''
  ordersNotice.value = ''
}

watch(() => props.accountId, (next, prev) => {
  if (next === prev)
    return
  resetOrdersState()
  generation++
  scope.value = 'all'
  entries.value = []
  failure.value = ''
  needsLogin.value = false
  trialEntry.value = null
  updateSlug.value = ''
  if (props.open)
    void refreshEntries()
  if (activeTab.value === 'orders') {
    if (next)
      void loadOrdersAndEarnings()
    else
      activeTab.value = 'explore'
  }
})

watch(activeTab, (tab) => {
  if (tab === 'orders')
    void loadOrdersAndEarnings()
})

watch(() => props.open, (open) => {
  if (open) {
    previewCache.clear()
    activeTab.value = props.draft ? 'upload' : 'explore'
    selectedShareId.value = shareablePresets.value[0]?.id ?? ''
    updateSlug.value = ''
    failure.value = ''
    ordersError.value = ''
    ordersNotice.value = ''
    scope.value = 'all'
    trialEntry.value = null
    void refreshEntries()
  }
}, { immediate: true })

function registerEntryAssets(entry: BrushMarketplaceEntry): BrushPreset {
  const parsed = parseBrushPackage(entry.package)
  for (const tip of parsed.tips)
    registerCustomBrushTip(tip)
  for (const tex of parsed.textures)
    registerCustomPaperTexture(tex)
  return parsed.presets[0]!
}

function setCardCanvasRef(slug: string, el: unknown): void {
  if (el instanceof HTMLCanvasElement) {
    cardCanvases.set(slug, el)
    const entry = entries.value.find(item => item.slug === slug)
    if (entry)
      drawEntryCardPreview(entry, el)
  }
  else {
    cardCanvases.delete(slug)
  }
}

function drawEntryCardPreview(entry: BrushMarketplaceEntry, canvas: HTMLCanvasElement): void {
  if (typeof document === 'undefined')
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return
  const w = 220
  const h = 56
  if (canvas.width !== w)
    canvas.width = w
  if (canvas.height !== h)
    canvas.height = h

  const cacheKey = `${entry.slug}:${entry.revision ?? 0}`
  let pixels = previewCache.get(cacheKey)
  if (!pixels) {
    const preset = registerEntryAssets(entry)
    pixels = renderBrushPreview(preset, {
      width: w,
      height: h,
      color: { r: 0.94, g: 0.96, b: 1, a: 1 },
      secondaryColor: { r: 0.96, g: 0.48, b: 0.36, a: 1 },
    }).pixels
    previewCache.set(cacheKey, pixels)
  }
  ctx.clearRect(0, 0, w, h)
  ctx.putImageData(new ImageData(new Uint8ClampedArray(pixels), w, h), 0, 0)
}

function drawUploadPreview(): void {
  const canvas = uploadPreviewCanvasEl.value
  const preset = selectedSharePreset.value
  if (!canvas || !preset || typeof document === 'undefined')
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return
  const w = 280
  const h = 64
  if (canvas.width !== w)
    canvas.width = w
  if (canvas.height !== h)
    canvas.height = h
  const result = renderBrushPreview(preset, {
    width: w,
    height: h,
    color: { r: 0.94, g: 0.96, b: 1, a: 1 },
    secondaryColor: { r: 0.96, g: 0.48, b: 0.36, a: 1 },
  })
  ctx.clearRect(0, 0, w, h)
  ctx.putImageData(new ImageData(new Uint8ClampedArray(result.pixels), w, h), 0, 0)
}

watch([activeTab, uploadPreviewCanvasEl, selectedSharePreset], () => {
  if (activeTab.value === 'upload')
    drawUploadPreview()
}, { flush: 'post' })

// Inline live trial pad
const TRIAL_W = 540
const TRIAL_H = 148
let trialSurface = new TiledSurface({ width: TRIAL_W, height: TRIAL_H, tileSize: 128 })
let trialEngine: BrushEngine | null = null
let trialStabilizer = new Stabilizer({ strength: 2 })
let trialDrawing = false

function openTryLive(entry: BrushMarketplaceEntry): void {
  registerEntryAssets(entry)
  trialEntry.value = entry
  clearTrialPad()
}

function clearTrialPad(): void {
  trialSurface = new TiledSurface({ width: TRIAL_W, height: TRIAL_H, tileSize: 128 })
  const preset = trialEntry.value?.package.presets[0]
  if (preset?.engine === 'smudge') {
    for (let i = 0; i <= 16; i++) {
      rasterizeDab(trialSurface, {
        x: 110 + i * 20,
        y: TRIAL_H * 0.5,
        radius: 24,
        opacity: 0.65,
        hardness: 0.5,
        color: i < 8 ? { r: 0.96, g: 0.45, b: 0.34, a: 1 } : { r: 0.25, g: 0.62, b: 0.98, a: 1 },
      }, 'normal')
    }
  }
  flushTrialPad()
}

function flushTrialPad(): void {
  const canvas = trialCanvasEl.value
  if (!canvas || typeof document === 'undefined')
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return
  const straight = unpremultiplyRgba(trialSurface.readRegion({ x: 0, y: 0, width: TRIAL_W, height: TRIAL_H }))
  ctx.clearRect(0, 0, TRIAL_W, TRIAL_H)
  ctx.putImageData(new ImageData(new Uint8ClampedArray(straight), TRIAL_W, TRIAL_H), 0, 0)
}

watch([trialEntry, trialCanvasEl], () => {
  if (trialEntry.value && trialCanvasEl.value)
    flushTrialPad()
}, { flush: 'post' })

function trialPoint(e: PointerEvent) {
  const canvas = trialCanvasEl.value!
  const rect = canvas.getBoundingClientRect()
  const scaleX = TRIAL_W / Math.max(1, rect.width)
  const scaleY = TRIAL_H / Math.max(1, rect.height)
  const hasPressure = e.pointerType !== 'mouse' && e.pressure > 0
  return {
    x: (e.clientX - rect.left) * scaleX,
    y: (e.clientY - rect.top) * scaleY,
    pressure: hasPressure ? e.pressure : 0.78,
    hasPressure,
    pointerType: e.pointerType || 'mouse',
    time: e.timeStamp || performance.now(),
  }
}

function applyTrialDabs(dabs: BrushDab[]): void {
  if (!trialEngine)
    return
  const smudgeEngine = isSmudgeBrushEngine(trialEngine) ? trialEngine : null
  for (const dab of dabs) {
    if (smudgeEngine) {
      const sample = trialSurface.sampleRegion(dabSampleRect(dab), { dab })
      rasterizeDab(trialSurface, smudgeEngine.prepareDab(dab, sample), 'normal')
    }
    else {
      rasterizeDab(trialSurface, dab, 'normal')
    }
  }
}

function onTrialDown(e: PointerEvent): void {
  const entry = trialEntry.value
  const canvas = trialCanvasEl.value
  if (!entry || !canvas)
    return
  canvas.setPointerCapture(e.pointerId)
  trialDrawing = true
  const preset = registerEntryAssets(entry)
  trialEngine = createBrushEngineFromPreset(preset, {}, createDefaultBrushEngineRegistry())
  trialStabilizer = new Stabilizer({ strength: 2 })
  trialEngine.beginStroke({ color: { r: 0.94, g: 0.96, b: 1, a: 1 }, baseSize: preset.size })
  for (const s of trialStabilizer.push(trialPoint(e)))
    applyTrialDabs(trialEngine.addPoint(s))
  flushTrialPad()
}

function onTrialMove(e: PointerEvent): void {
  if (!trialDrawing || !trialEngine)
    return
  for (const s of trialStabilizer.push(trialPoint(e)))
    applyTrialDabs(trialEngine.addPoint(s))
  flushTrialPad()
}

function onTrialUp(e: PointerEvent): void {
  if (!trialDrawing || !trialEngine)
    return
  trialDrawing = false
  try {
    trialCanvasEl.value?.releasePointerCapture(e.pointerId)
  }
  catch {
    // Ignore
  }
  for (const s of trialStabilizer.flush())
    applyTrialDabs(trialEngine.addPoint(s))
  applyTrialDabs(trialEngine.endStroke())
  flushTrialPad()
}

function handleInstall(entry: BrushMarketplaceEntry): void {
  emit('install', entry)
}

async function handleUnlockOrInstallPaid(entry: BrushMarketplaceEntry): Promise<void> {
  if (!props.accountId) {
    emit('login')
    return
  }
  if (!props.provider.purchaseEntry || !props.provider.downloadPaidPackage) {
    handleInstall(entry)
    return
  }
  if (busy.value)
    return
  busy.value = true
  failure.value = ''
  try {
    if (!entry.owned) {
      const result = await props.provider.purchaseEntry(entry)
      if (!result.ok) {
        failure.value = zh.value
          ? `${text.value.insufficientCoinsHint}（还差 ${result.deficitCoins} 云点）`
          : `${text.value.insufficientCoinsHint} (need ${result.deficitCoins} more ${text.value.paidBadge})`
        emit('topup', {
          slug: entry.slug,
          deficitCoins: result.deficitCoins,
          requiredCoins: result.requiredCoins,
          balance: result.balance,
        })
        return
      }
      entry.owned = true
    }
    const fullPackage = await props.provider.downloadPaidPackage(entry.slug)
    emit('install', { ...entry, owned: true, package: fullPackage })
  }
  catch (error) {
    const code = error instanceof Error ? error.message : ''
    if (code === '401') {
      needsLogin.value = true
      failure.value = zh.value ? '请重新登录云乐坊。' : 'Please sign in again.'
    }
    else if (code === '409') {
      failure.value = zh.value ? '价格已更新，请刷新后重试。' : 'Price changed. Refresh and try again.'
      await refreshEntries()
    }
    else {
      failure.value = zh.value ? '解锁或下载失败，请稍后重试。' : 'Unlock or download failed. Please retry.'
    }
  }
  finally {
    busy.value = false
  }
}

function handleRemix(entry: BrushMarketplaceEntry): void {
  const basePreset = registerEntryAssets(entry)
  const remixed = createRemixPreset(basePreset, {
    packageHash: entry.package.integrity?.digest,
  })
  emit('remix', remixed)
}

function isInstalled(entry: BrushMarketplaceEntry): boolean {
  const firstId = entry.package.presets[0]?.id
  return Boolean(firstId && props.installedPresetIds.includes(firstId))
}

function buildEntryFromShareForm(): BrushMarketplaceEntry | undefined {
  const base = selectedSharePreset.value
  if (!base)
    return undefined
  const now = Date.now()
  const authorName = uploadAuthor.value.trim() || base.author?.name || 'Saier Artist'
  const supportLinks = parsedUploadSupport.value.links
  const fullPackUrl = uploadDistribution.value === 'sample' ? sanitizedUploadFullPackUrl.value : undefined
  const fullPackLabel = fullPackUrl && uploadFullPackLabel.value.trim()
    ? uploadFullPackLabel.value.trim().slice(0, 80)
    : undefined
  const distribution: BrushDistributionMode = uploadDistribution.value === 'sample' || Boolean(fullPackUrl)
    ? 'sample'
    : 'free'
  const preset: BrushPreset = {
    ...base,
    description: uploadDescription.value.trim() || base.description,
    author: {
      name: authorName,
      ...(supportLinks.length > 0 ? { supportLinks } : {}),
    },
    license: uploadLicense.value,
  }
  const pkg = createBrushPackage([preset], {
    name: preset.name,
    description: preset.description,
    author: preset.author,
    license: uploadLicense.value,
    distribution,
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    ...(supportLinks.length > 0 ? { supportLinks } : {}),
    createdAt: now,
    updatedAt: now,
  })
  const slug = `${preset.name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-') || 'brush'}-${pkg.integrity?.digest.slice(0, 6) ?? 'oss'}`
  return {
    slug,
    name: preset.name,
    description: preset.description ?? `${preset.name} custom brush`,
    category: uploadCategory.value,
    tags: preset.tags?.length ? [...preset.tags] : ['community'],
    author: preset.author!,
    license: uploadLicense.value,
    distribution,
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    ...(supportLinks.length > 0 ? { supportLinks } : {}),
    downloads: 0,
    likes: 0,
    createdAt: now,
    updatedAt: now,
    package: pkg,
  }
}

function entryMeta(entry: BrushMarketplaceEntry) {
  return resolveMarketplaceEntryMeta(entry)
}

function supportChipLabel(link: BrushSupportLink): string {
  if (link.label)
    return link.label
  return formatSupportPlatformName(link.platform, props.locale, link.url)
}

function fullPackActionLabel(meta: ReturnType<typeof resolveMarketplaceEntryMeta>): string {
  if (!meta.fullPackUrl)
    return ''
  const platform = formatSupportPlatformName(classifySupportPlatform(meta.fullPackUrl), props.locale, meta.fullPackUrl)
  return meta.fullPackLabel ? `${meta.fullPackLabel} · ${platform}` : `${text.value.fullPackBtn} · ${platform}`
}

async function handlePublish(): Promise<void> {
  if (uploadLinksInvalid.value) {
    failure.value = text.value.invalidUrlHint ?? 'Only valid https:// URLs are allowed.'
    return
  }
  await mutate(async () => {
    const entry = buildEntryFromShareForm()
    if (!entry || !props.provider.publishEntry)
      return
    if (updateSlug.value) {
      const target = owned.value.find(item => item.slug === updateSlug.value)
      if (!target)
        throw new Error('409')
      entry.slug = target.slug
      entry.revision = target.revision
    }
    const saved = await props.provider.publishEntry(entry)
    updateSlug.value = ''
    activeTab.value = 'explore'
    scope.value = saved.mine ? 'mine' : 'all'
    query.value = ''
    selectedCategory.value = 'all'
    selectedLicense.value = 'all'
    emit('published', saved)
  })
}

function handleDownloadPack(): void {
  const entry = buildEntryFromShareForm()
  if (!entry)
    return
  emit('exportPackage', serializeBrushPackage(entry.package), `${entry.slug}.saierbrush`)
}

function handleShareCard(): void {
  const entry = buildEntryFromShareForm()
  if (!entry)
    return
  emit('exportShareCard', entry.package.presets[0]!)
}

function handleCopyLink(): void {
  const entry = buildEntryFromShareForm()
  if (!entry)
    return
  emit('copyShareLink', encodeBrushSharePayload(entry.package), entry.package.presets[0]!)
}

function handleCopyPrJson(): void {
  const entry = buildEntryFromShareForm()
  if (!entry)
    return
  emit('copyPrJson', entry)
}

function handleUploadFileChange(e: Event): void {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (file)
    emit('importFile', file)
}

function entryName(entry: BrushMarketplaceEntry): string {
  return props.locale === 'zh' && entry.nameZh ? entry.nameZh : entry.name
}

function entryDescription(entry: BrushMarketplaceEntry): string {
  return props.locale === 'zh' && entry.descriptionZh ? entry.descriptionZh : entry.description
}
</script>

<template>
  <PainterDialog
    :open="open"
    :aria-label="text.title"
    :close-label="text.close"
    :show-header="false"
    size="xl"
    panel-class="brush-market"
    body-class="brush-market__dialog-body"
    @close="emit('close')"
  >
    <header class="brush-market__header">
        <div class="brush-market__title-wrap">
          <span class="i-ph-storefront" aria-hidden="true" />
          <h2 class="brush-market__title">
            {{ text.title }}
          </h2>
          <div class="brush-market__tabs" role="tablist">
            <button
              type="button"
              role="tab"
              class="brush-market__tab"
              :class="{ 'is-active': activeTab === 'explore' }"
              :aria-selected="activeTab === 'explore'"
              @click="activeTab = 'explore'"
            >
              {{ text.tabExplore }}
            </button>
            <button
              type="button"
              role="tab"
              class="brush-market__tab"
              :class="{ 'is-active': activeTab === 'upload' }"
              :aria-selected="activeTab === 'upload'"
              @click="activeTab = 'upload'"
            >
              {{ text.tabUpload }}
            </button>
            <button
              v-if="accountId && (provider.listMyOrders || provider.getCreatorDashboard)"
              type="button"
              role="tab"
              class="brush-market__tab"
              :class="{ 'is-active': activeTab === 'orders' }"
              :aria-selected="activeTab === 'orders'"
              @click="activeTab = 'orders'"
            >
              {{ text.tabOrders }}
            </button>
          </div>
        </div>
        <button type="button" class="brush-market__close" :aria-label="text.close" @click="emit('close')">
          <span class="i-ph-x" aria-hidden="true" />
        </button>
      </header>
      <div class="brush-market__status">
        <button v-if="provider.change && (!accountId || needsLogin)" class="brush-market__btn" @click="emit('login')">
          {{ zh ? '登录云乐坊以发布、点赞和收藏' : 'Sign in to publish, like and save' }}
        </button>
        <select v-if="(accountId || publisher) && activeTab === 'explore'" v-model="scope" class="brush-market__select" :aria-label="zh ? '浏览范围' : 'Collection'">
          <option value="all">{{ zh ? '全部笔刷' : 'All brushes' }}</option>
          <option v-if="publisher" :value="publisher.publisherId">{{ publisher.author.name }}</option>
          <option v-if="accountId" value="mine">{{ zh ? '我的发布' : 'Published by me' }}</option>
          <option v-if="accountId" value="saved">{{ zh ? '我的收藏' : 'Saved' }}</option>
          <option v-if="accountId" value="purchased">{{ text.scopePurchased }}</option>
          <option v-if="entries.some(e => e.moderator)" value="review">{{ zh ? '举报与下架' : 'Review reports' }}</option>
        </select>
        <span v-if="failure" role="alert">{{ failure }}</span>
        <span v-if="offline" role="status">{{ zh ? '社区暂不可用，仅显示内置目录' : 'Community unavailable. Built-in brushes only.' }}</span>
        <button class="brush-market__btn" :disabled="loading || busy" @click="refreshEntries">{{ zh ? '刷新' : 'Refresh' }}</button>
      </div>

      <div v-if="activeTab === 'explore'" class="brush-market__explore">
        <div class="brush-market__filters">
          <input
            v-model="query"
            type="search"
            class="brush-market__search"
            :placeholder="text.searchPlaceholder"
          >
          <select v-model="selectedDistribution" class="brush-market__select" :aria-label="text.distributionLabel">
            <option value="all">{{ text.allEditions }}</option>
            <option value="free">{{ text.editionFree }}</option>
            <option value="sample">{{ text.editionSample }}</option>
            <option value="paid">{{ text.editionPaid }}</option>
          </select>
          <select v-model="selectedLicense" class="brush-market__select">
            <option value="all">{{ text.allLicenses }}</option>
            <option v-for="lic in LICENSES" :key="lic" :value="lic">{{ lic }}</option>
          </select>
          <select v-model="selectedSort" class="brush-market__select">
            <option value="popular">{{ text.sortPopular }}</option>
            <option value="newest">{{ text.sortNewest }}</option>
            <option value="name">{{ text.sortName }}</option>
          </select>
        </div>

        <div class="brush-market__categories">
          <button
            v-for="cat in CATEGORIES"
            :key="cat.id"
            type="button"
            class="brush-market__pill"
            :class="{ 'is-active': selectedCategory === cat.id }"
            @click="selectedCategory = cat.id"
          >
            {{ cat.label }}
          </button>
        </div>

        <div v-if="trialEntry" class="brush-market__trial">
          <div class="brush-market__trial-head">
            <span>{{ text.liveTrialTitle }} · <strong>{{ entryName(trialEntry) }}</strong></span>
            <div class="brush-market__trial-actions">
              <button type="button" class="brush-market__btn" @click="clearTrialPad">
                {{ text.liveTrialClear }}
              </button>
              <button type="button" class="brush-market__btn" @click="trialEntry = null">
                <span class="i-ph-x" aria-hidden="true" />
              </button>
            </div>
          </div>
          <canvas
            ref="trialCanvasEl"
            class="brush-market__trial-pad"
            width="540"
            height="148"
            @pointerdown="onTrialDown"
            @pointermove="onTrialMove"
            @pointerup="onTrialUp"
            @pointercancel="onTrialUp"
          />
        </div>

        <div class="brush-market__grid">
          <p v-if="!loading && filteredEntries.length === 0" class="brush-market__empty">
            {{ text.emptyState }}
          </p>
          <article v-for="entry in filteredEntries" :key="entry.slug" class="brush-market__card">
            <div class="brush-market__card-preview">
              <canvas :ref="el => setCardCanvasRef(entry.slug, el)" width="220" height="56" />
            </div>
            <div class="brush-market__card-body">
              <div class="brush-market__card-head">
                <strong class="brush-market__card-name">{{ entryName(entry) }}</strong>
                <div class="brush-market__badges">
                  <span v-if="entry.saleMode === 'paid' && entry.owned" class="brush-market__badge brush-market__badge--owned">
                    {{ text.ownedBadge }}
                  </span>
                  <span v-else-if="entry.saleMode === 'paid'" class="brush-market__badge brush-market__badge--paid">
                    {{ entry.priceCoins }} {{ text.paidBadge }}
                  </span>
                  <span v-if="entryMeta(entry).distribution === 'sample'" class="brush-market__badge brush-market__badge--sample">
                    {{ text.sampleBadge }}
                  </span>
                  <span class="brush-market__badge">{{ entry.license }}</span>
                </div>
              </div>
              <p class="brush-market__card-desc">
                {{ entryDescription(entry) }}
              </p>
              <div class="brush-market__card-meta">
                <button v-if="entry.publisherId" class="brush-market__btn" :title="entry.publisherId" @click="scope = entry.publisherId">
                  {{ entry.author.name }} · v{{ entry.revision }}
                </button>
                <span v-else>{{ entry.author.name }}</span>
                <span>{{ entry.downloads }} {{ text.downloads }}</span>
              </div>
              <div v-if="entryMeta(entry).supportLinks.length || entryMeta(entry).fullPackUrl" class="brush-market__links">
                <a
                  v-if="entryMeta(entry).fullPackUrl"
                  :href="entryMeta(entry).fullPackUrl"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="brush-market__link-chip brush-market__link-chip--store"
                  :title="entryMeta(entry).fullPackUrl"
                >
                  {{ fullPackActionLabel(entryMeta(entry)) }} ↗
                </a>
                <a
                  v-for="link in entryMeta(entry).supportLinks"
                  :key="link.url"
                  :href="link.url"
                  target="_blank"
                  rel="noopener noreferrer"
                  class="brush-market__link-chip"
                  :title="link.url"
                >
                  {{ supportChipLabel(link) }} ↗
                </a>
              </div>
            </div>
            <div class="brush-market__card-actions">
              <template v-if="accountId && provider.change">
                <button class="brush-market__btn" :disabled="busy || entry.hidden" :aria-pressed="!!entry.liked" @click="change('like', entry, !entry.liked)">
                  {{ entry.liked ? '♥' : '♡' }} {{ entry.likes }}
                </button>
                <button class="brush-market__btn" :disabled="busy || entry.hidden" :aria-pressed="!!entry.saved" @click="change('save', entry, !entry.saved)">
                  {{ entry.saved ? (zh ? '已收藏' : 'Saved') : (zh ? '收藏' : 'Save') }}
                </button>
                <button v-if="entry.mine" class="brush-market__btn" :disabled="busy" @click="change('remove', entry)">{{ zh ? '撤下' : 'Remove' }}</button>
                <button v-else-if="entry.revision" class="brush-market__btn" :disabled="busy || !!entry.reported || entry.hidden" @click="change('report', entry)">
                  {{ entry.reported ? (zh ? '已举报' : 'Reported') : (zh ? '举报' : 'Report') }}
                </button>
                <button v-if="entry.moderator" class="brush-market__btn" :disabled="busy" @click="change(entry.hidden ? 'restore' : 'hide', entry)">
                  {{ entry.hidden ? (zh ? '恢复' : 'Restore') : (zh ? '下架' : 'Hide') }} ({{ entry.reports }})
                </button>
              </template>
              <button type="button" class="brush-market__btn" @click="openTryLive(entry)">
                {{ text.tryLive }}
              </button>
              <button type="button" class="brush-market__btn" @click="handleRemix(entry)">
                {{ text.remix }}
              </button>
              <button
                v-if="entry.saleMode === 'paid'"
                type="button"
                class="brush-market__btn brush-market__btn--accent"
                :disabled="busy"
                @click="handleUnlockOrInstallPaid(entry)"
              >
                {{ entry.owned ? text.installOwnedPack : `${text.unlockFullPack} · ${entry.priceCoins} ${text.paidBadge}` }}
              </button>
              <button
                v-else
                type="button"
                class="brush-market__btn brush-market__btn--accent"
                @click="handleInstall(entry)"
              >
                {{ isInstalled(entry) ? text.installed : text.install }}
              </button>
            </div>
          </article>
        </div>
      </div>

      <div v-else-if="activeTab === 'orders'" class="brush-market__orders">
        <p v-if="ordersError" class="brush-market__error" role="alert">
          {{ ordersError }}
        </p>
        <p v-if="ordersNotice" class="brush-market__notice" role="status">
          {{ ordersNotice }}
        </p>

        <section
          v-if="creatorDashboard && (creatorDashboard.summary.totalGrossCoins > 0 || creatorDashboard.ledger.length > 0)"
          class="brush-market__orders-section"
        >
          <div class="brush-market__section-head">
            <h3>{{ zh ? '创作者收益概览' : 'Creator Earnings' }}</h3>
            <button type="button" class="brush-market__btn" :disabled="ordersLoading || busy" @click="loadOrdersAndEarnings()">
              {{ zh ? '刷新' : 'Refresh' }}
            </button>
          </div>
          <div class="brush-market__stats-grid">
            <div class="brush-market__stat-card">
              <span>{{ zh ? '累计净收益' : 'Total Net' }}</span>
              <strong>{{ creatorDashboard.summary.totalNetCoins }} {{ text.paidBadge }}</strong>
            </div>
            <div class="brush-market__stat-card">
              <span>{{ zh ? '7天冻结中' : 'Frozen (7d)' }}</span>
              <strong>{{ creatorDashboard.summary.frozenCoins }} {{ text.paidBadge }}</strong>
            </div>
            <div class="brush-market__stat-card">
              <span>{{ zh ? '可结算余额' : 'Settleable' }}</span>
              <strong>{{ creatorDashboard.summary.availablePayoutCoins }} {{ text.paidBadge }}</strong>
            </div>
            <div class="brush-market__stat-card">
              <span>{{ zh ? '已结算' : 'Paid Out' }}</span>
              <strong>{{ creatorDashboard.summary.settledCoins }} {{ text.paidBadge }}</strong>
            </div>
          </div>
          <div v-if="creatorDashboard.ledger.length" class="brush-market__table-wrap">
            <table class="brush-market__table">
              <thead>
                <tr>
                  <th>{{ zh ? '类型' : 'Type' }}</th>
                  <th>{{ zh ? '金额' : 'Amount' }}</th>
                  <th>{{ zh ? '可结算日' : 'Settle After' }}</th>
                  <th>{{ zh ? '备注' : 'Note' }}</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="item in creatorDashboard.ledger" :key="item.entryId">
                  <td>{{ ledgerKindLabel(item.kind) }}</td>
                  <td :class="item.amountCoins >= 0 ? 'is-plus' : 'is-minus'">
                    {{ item.amountCoins >= 0 ? `+${item.amountCoins}` : item.amountCoins }}
                  </td>
                  <td>{{ formatShortDate(item.settleAfter) }}</td>
                  <td>{{ item.note || '—' }}</td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>

        <section class="brush-market__orders-section">
          <div class="brush-market__section-head">
            <h3>{{ zh ? '我的购买订单' : 'My Orders' }}</h3>
            <button type="button" class="brush-market__btn" :disabled="ordersLoading || busy" @click="loadOrdersAndEarnings()">
              {{ zh ? '刷新' : 'Refresh' }}
            </button>
          </div>
          <p v-if="ordersLoading && !myOrders.length" class="brush-market__empty">
            {{ zh ? '正在加载订单…' : 'Loading orders…' }}
          </p>
          <p v-else-if="!ordersLoading && !ordersError && ordersLoaded && !myOrders.length" class="brush-market__empty">
            {{ zh ? '暂无购买订单。' : 'No purchase orders yet.' }}
          </p>
          <div v-else-if="myOrders.length" class="brush-market__table-wrap">
            <table class="brush-market__table">
              <thead>
                <tr>
                  <th>{{ zh ? '笔刷' : 'Brush' }}</th>
                  <th>{{ zh ? '金额' : 'Price' }}</th>
                  <th>{{ zh ? '状态' : 'Status' }}</th>
                  <th>{{ zh ? '下载状态' : 'Download' }}</th>
                  <th>{{ zh ? '时间' : 'Date' }}</th>
                  <th>{{ zh ? '操作' : 'Action' }}</th>
                </tr>
              </thead>
              <tbody>
                <tr v-for="order in myOrders" :key="order.orderId">
                  <td>{{ order.slug }} · v{{ order.revision }}</td>
                  <td>{{ order.priceCoins }} {{ text.paidBadge }}</td>
                  <td>{{ orderStatusLabel(order.status) }}</td>
                  <td>{{ orderDownloadLabel(order) }}</td>
                  <td>{{ formatShortDate(order.paidAt ?? order.createdAt) }}</td>
                  <td>
                    <button
                      v-if="order.refundable && provider.requestRefund"
                      type="button"
                      class="brush-market__btn"
                      :disabled="busy || ordersLoading"
                      @click="handleRequestRefund(order)"
                    >
                      {{ order.retryRefund || order.status === 'refund_pending' ? (zh ? '重试退款' : 'Retry Refund') : (zh ? '申请退款' : 'Refund') }}
                    </button>
                    <span v-else class="brush-market__hint">—</span>
                  </td>
                </tr>
              </tbody>
            </table>
          </div>
        </section>
      </div>

      <div v-else class="brush-market__upload">
        <div class="brush-market__upload-col">
          <label class="brush-market__field">
            <span>{{ text.selectPresetLabel }}</span>
            <select v-model="selectedShareId" class="brush-market__select">
              <option v-for="item in shareablePresets" :key="item.id" :value="item.id">
                {{ item.name }}
              </option>
            </select>
          </label>

          <label class="brush-market__upload-drop">
            <span class="i-ph-upload-simple" aria-hidden="true" />
            <span>{{ text.importFileLabel }}</span>
            <input type="file" accept=".saierbrush,.saierbrushes,.json,.myb,.abr,.png" hidden @change="handleUploadFileChange">
          </label>

          <div class="brush-market__row-2">
            <label class="brush-market__field">
              <span>{{ text.categoryLabel }}</span>
              <select v-model="uploadCategory" class="brush-market__select">
                <option v-for="cat in UPLOAD_CATEGORIES" :key="cat.id" :value="cat.id">
                  {{ cat.label }}
                </option>
              </select>
            </label>
            <label class="brush-market__field">
              <span>{{ text.licenseLabel }}</span>
              <select v-model="uploadLicense" class="brush-market__select">
                <option v-for="lic in LICENSES" :key="lic" :value="lic">{{ lic }}</option>
              </select>
            </label>
          </div>

          <label class="brush-market__field">
            <span>{{ text.authorLabel }}</span>
            <input v-model="uploadAuthor" type="text" class="brush-market__search">
          </label>

          <label class="brush-market__field">
            <span>{{ text.descriptionLabel }}</span>
            <textarea v-model="uploadDescription" rows="3" class="brush-market__search" />
          </label>

          <label class="brush-market__field">
            <span>{{ text.distributionLabel }}</span>
            <select v-model="uploadDistribution" class="brush-market__select">
              <option value="free">{{ text.distributionFreeOption }}</option>
              <option value="sample">{{ text.distributionSampleOption }}</option>
            </select>
          </label>

          <template v-if="uploadDistribution === 'sample'">
            <label class="brush-market__field">
              <span>{{ text.fullPackUrlLabel }}</span>
              <input
                v-model="uploadFullPackUrl"
                type="url"
                class="brush-market__search"
                :placeholder="text.fullPackUrlPlaceholder"
              >
              <span v-if="uploadFullPackUrlInvalid" class="brush-market__error" role="alert">
                {{ text.invalidUrlHint }}
              </span>
            </label>
            <label class="brush-market__field">
              <span>{{ text.fullPackLabelLabel }}</span>
              <input
                v-model="uploadFullPackLabel"
                type="text"
                maxlength="80"
                class="brush-market__search"
                :placeholder="text.fullPackLabelPlaceholder"
              >
            </label>
          </template>

          <label class="brush-market__field">
            <span>{{ text.supportLinksLabel }}</span>
            <textarea
              v-model="uploadSupportLinksText"
              rows="2"
              class="brush-market__search"
              placeholder="https://afdian.com/a/yourname&#10;https://ko-fi.com/yourname"
            />
            <span class="brush-market__hint">{{ text.supportLinksHint }}</span>
            <div v-if="parsedUploadSupport.links.length" class="brush-market__links">
              <span v-for="link in parsedUploadSupport.links" :key="link.url" class="brush-market__link-chip">
                {{ supportChipLabel(link) }}
              </span>
            </div>
            <span v-if="parsedUploadSupport.invalidLines.length" class="brush-market__error" role="alert">
              {{ text.invalidUrlHint }}
            </span>
          </label>
        </div>

        <div class="brush-market__upload-col">
          <div class="brush-market__upload-preview">
            <canvas ref="uploadPreviewCanvasEl" width="280" height="64" />
          </div>
          <select v-if="owned.length" v-model="updateSlug" class="brush-market__select" :aria-label="zh ? '发布方式' : 'Publish mode'">
            <option value="">{{ zh ? '发布新笔刷' : 'New brush' }}</option>
            <option v-for="item in owned" :key="item.slug" :value="item.slug">{{ zh ? '更新' : 'Update' }} {{ item.name }} · v{{ item.revision }}</option>
          </select>
          <div class="brush-market__upload-actions">
            <button type="button" class="brush-market__btn brush-market__btn--accent" :disabled="!selectedSharePreset || busy || loading || offline || (!!provider.change && !accountId)" @click="handlePublish">
              {{ text.publishBtn }}
            </button>
            <button type="button" class="brush-market__btn" :disabled="!selectedSharePreset" @click="handleDownloadPack">
              {{ text.downloadPackBtn }}
            </button>
            <button type="button" class="brush-market__btn" :disabled="!selectedSharePreset" @click="handleShareCard">
              {{ text.shareCardBtn }}
            </button>
            <button type="button" class="brush-market__btn" :disabled="!selectedSharePreset" @click="handleCopyLink">
              {{ text.copyLinkBtn }}
            </button>
            <button type="button" class="brush-market__btn" :disabled="!selectedSharePreset" @click="handleCopyPrJson">
              {{ text.copyPrJsonBtn }}
            </button>
          </div>
        </div>
      </div>
  </PainterDialog>
</template>

<style scoped>
:deep(.brush-market) {
  width: min(920px, calc(100vw - 28px));
  max-height: min(720px, calc(100dvh - 28px));
  background: var(--saier-color-panel, #18181b);
  font-family: var(--saier-font-ui);
  font-size: 12px;
}

:deep(.brush-market__dialog-body) {
  display: grid;
  grid-template-rows: auto auto minmax(0, 1fr);
  overflow: hidden;
  padding: 0;
}

.brush-market__header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 14px;
  border-bottom: 1px solid var(--saier-color-border, rgb(255 255 255 / 10%));
}

.brush-market__title-wrap {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}

.brush-market__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.brush-market__tabs {
  display: flex;
  gap: 4px;
}

.brush-market__tab {
  border: 1px solid transparent;
  border-radius: 5px;
  background: transparent;
  color: var(--saier-color-text-muted, #a1a1aa);
  font-size: 12px;
  padding: 4px 10px;
  cursor: pointer;
}

.brush-market__tab.is-active {
  border-color: var(--saier-color-accent-border, rgb(96 165 250 / 35%));
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 16%));
  color: var(--saier-color-text, #fff);
  font-weight: 600;
}

.brush-market__close {
  display: grid;
  width: 28px;
  height: 28px;
  place-items: center;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: inherit;
  cursor: pointer;
}

.brush-market__status {
  display: flex;
  align-items: center;
  flex-wrap: wrap;
  gap: 8px;
  padding: 6px 14px;
}

.brush-market__explore {
  display: grid;
  min-height: 0;
  grid-template-rows: auto auto minmax(0, 1fr);

  &:has(.brush-market__trial) {
    grid-template-rows: auto auto auto minmax(0, 1fr);
  }
  gap: 10px;
  padding: 12px 14px;
}

.brush-market__filters {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto auto auto;
  gap: 8px;
}

.brush-market__search,
.brush-market__select {
  box-sizing: border-box;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 14%));
  border-radius: 5px;
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  color: var(--saier-color-text, #fff);
  font: inherit;
  padding: 6px 8px;
}

.brush-market__categories {
  display: flex;
  flex-wrap: wrap;
  gap: 5px;
}

.brush-market__pill {
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 999px;
  background: transparent;
  color: var(--saier-color-text-muted, #a1a1aa);
  font-size: 11px;
  padding: 4px 10px;
  cursor: pointer;
}

.brush-market__pill.is-active {
  border-color: var(--saier-color-accent, #60a5fa);
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 18%));
  color: var(--saier-color-text, #fff);
}

.brush-market__trial {
  display: grid;
  gap: 6px;
  border: 1px solid var(--saier-color-accent-border, rgb(96 165 250 / 40%));
  border-radius: 7px;
  background: #141519;
  padding: 8px;
}

.brush-market__trial-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
}

.brush-market__trial-actions {
  display: flex;
  gap: 6px;
}

.brush-market__trial-pad {
  display: block;
  width: 100%;
  height: 132px;
  border-radius: 5px;
  background: #101116;
  cursor: crosshair;
  touch-action: none;
}

.brush-market__grid {
  display: grid;
  grid-template-columns: repeat(auto-fill, minmax(248px, 1fr));
  align-content: start;
  gap: 10px;
  overflow-y: auto;
  padding-right: 2px;
}

.brush-market__card {
  display: grid;
  gap: 8px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 8px;
  background: var(--saier-color-surface, rgb(255 255 255 / 4%));
  padding: 10px;
}

.brush-market__card-preview,
.brush-market__upload-preview {
  display: grid;
  place-items: center;
  overflow: hidden;
  border-radius: 6px;
  background: #141519;
  padding: 4px;
}

.brush-market__card-preview canvas,
.brush-market__upload-preview canvas {
  display: block;
  width: 100%;
  height: auto;
}

.brush-market__card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.brush-market__card-name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.brush-market__badges {
  display: flex;
  flex: 0 0 auto;
  align-items: center;
  gap: 4px;
}

.brush-market__badge {
  flex: 0 0 auto;
  border-radius: 4px;
  background: var(--saier-color-surface-hover, rgb(255 255 255 / 10%));
  font-size: 10px;
  padding: 2px 5px;
}

.brush-market__badge--sample {
  border: 1px solid var(--saier-color-accent-border, rgb(96 165 250 / 45%));
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 18%));
  color: var(--saier-color-accent, #60a5fa);
  font-weight: 600;
}

.brush-market__links {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-top: 6px;
}

.brush-market__link-chip {
  display: inline-flex;
  align-items: center;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 14%));
  border-radius: 999px;
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  color: var(--saier-color-text-muted, #d4d4d8);
  font-size: 10px;
  line-height: 1.2;
  padding: 2px 7px;
  text-decoration: none;
}

.brush-market__link-chip:hover {
  border-color: var(--saier-color-accent-border, rgb(96 165 250 / 45%));
  color: var(--saier-color-text, #fff);
}

.brush-market__link-chip--store {
  border-color: var(--saier-color-accent-border, rgb(96 165 250 / 45%));
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 14%));
  color: var(--saier-color-accent, #60a5fa);
  font-weight: 600;
}

.brush-market__hint {
  color: var(--saier-color-text-subtle, #71717a);
  font-size: 10px;
}

.brush-market__error {
  color: var(--saier-color-danger, #f87171);
  font-size: 10px;
}

.brush-market__card-desc {
  margin: 4px 0;
  color: var(--saier-color-text-muted, #a1a1aa);
  font-size: 11px;
  line-height: 1.35;
}

.brush-market__card-meta {
  display: flex;
  justify-content: space-between;
  color: var(--saier-color-text-subtle, #71717a);
  font-size: 10px;
  font-variant-numeric: tabular-nums;
}

.brush-market__card-actions {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 5px;
}

.brush-market__btn {
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 16%));
  border-radius: 5px;
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  color: inherit;
  font-size: 11px;
  padding: 5px 8px;
  cursor: pointer;
}

.brush-market__btn--accent {
  border-color: var(--saier-color-accent, #3b82f6);
  background: var(--saier-color-accent, #2563eb);
  color: #fff;
  font-weight: 600;
}

.brush-market__btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.brush-market__upload {
  display: grid;
  grid-template-columns: minmax(0, 1.2fr) minmax(0, 1fr);
  gap: 16px;
  overflow-y: auto;
  padding: 16px;
}

.brush-market__upload-col {
  display: grid;
  align-content: start;
  gap: 10px;
}

.brush-market__field {
  display: grid;
  gap: 4px;
  font-size: 11px;
  color: var(--saier-color-text-muted, #a1a1aa);
}

.brush-market__row-2 {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.brush-market__upload-drop {
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 8px;
  border: 1px dashed var(--saier-color-border-strong, rgb(255 255 255 / 24%));
  border-radius: 7px;
  padding: 12px;
  cursor: pointer;
}

.brush-market__upload-actions {
  display: grid;
  gap: 7px;
}

.brush-market__empty {
  grid-column: 1 / -1;
  text-align: center;
  color: var(--saier-color-text-muted, #a1a1aa);
  padding: 32px 0;
}

.brush-market__orders {
  display: grid;
  align-content: start;
  gap: 16px;
  overflow-y: auto;
  padding: 16px;
}

.brush-market__orders-section {
  display: grid;
  gap: 10px;
}

.brush-market__section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.brush-market__section-head h3 {
  margin: 0;
  font-size: 13px;
  font-weight: 600;
}

.brush-market__notice {
  margin: 0;
  border: 1px solid var(--saier-color-accent-border, rgb(96 165 250 / 40%));
  border-radius: 6px;
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 12%));
  padding: 8px 10px;
  font-size: 11px;
}

.brush-market__stats-grid {
  display: grid;
  grid-template-columns: repeat(auto-fit, minmax(140px, 1fr));
  gap: 8px;
}

.brush-market__stat-card {
  display: grid;
  gap: 4px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 7px;
  background: var(--saier-color-surface, rgb(255 255 255 / 4%));
  padding: 10px;
  font-size: 11px;
  color: var(--saier-color-text-muted, #a1a1aa);
}

.brush-market__stat-card strong {
  color: var(--saier-color-text, #fff);
  font-size: 15px;
  font-variant-numeric: tabular-nums;
}

.brush-market__table-wrap {
  overflow-x: auto;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 7px;
}

.brush-market__table {
  width: 100%;
  border-collapse: collapse;
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.brush-market__table th,
.brush-market__table td {
  border-bottom: 1px solid var(--saier-color-border, rgb(255 255 255 / 8%));
  padding: 7px 9px;
  text-align: left;
  white-space: nowrap;
}

.brush-market__table th {
  color: var(--saier-color-text-muted, #a1a1aa);
  font-weight: 500;
}

.brush-market__table tr:last-child td {
  border-bottom: 0;
}

.brush-market__table .is-plus {
  color: var(--saier-color-success-text, rgb(167 243 208));
}

.brush-market__table .is-minus {
  color: var(--saier-color-danger-text, #fda48c);
}

@media (max-width: 720px) {
  .brush-market__upload {
    grid-template-columns: 1fr;
  }
}
</style>
