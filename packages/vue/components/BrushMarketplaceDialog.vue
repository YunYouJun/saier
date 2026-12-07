<script lang="ts" setup>
import type {
  BrushDab,
  BrushEngine,
  BrushLicense,
  BrushMarketplaceCategory,
  BrushMarketplaceEntry,
  BrushMarketplaceProvider,
  BrushMarketplaceSort,
  BrushPreset,
} from '@saier/core'
import {
  createBrushEngineFromPreset,
  createBrushPackage,
  createDefaultBrushEngineRegistry,
  createRemixPreset,
  encodeBrushSharePayload,
  filterMarketplaceEntries,
  fromCircle,
  isSmudgeBrushEngine,
  parseBrushPackage,
  rasterizeDab,
  registerCustomBrushTip,
  registerCustomPaperTexture,
  renderBrushPreview,
  serializeBrushPackage,
  Stabilizer,
  TiledSurface,
  unpremultiplyRgba,
} from '@saier/core'
import type { BrushMarketplaceLabels } from '../types/brush'
import { computed, onMounted, ref, shallowRef, watch } from 'vue'
import '../styles/tokens.css'

export type { BrushMarketplaceLabels }

const DEFAULT_LABELS: BrushMarketplaceLabels = {
  title: 'Open-Source Brush Marketplace',
  close: 'Close',
  tabExplore: 'Explore Plaza',
  tabUpload: 'Share & Upload',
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
  publishBtn: 'Publish to Plaza',
  downloadPackBtn: 'Download .saierbrush',
  shareCardBtn: 'Download Share Card PNG',
  copyLinkBtn: 'Copy Live Trial Link',
  copyPrJsonBtn: 'Copy Catalog PR JSON',
  emptyState: 'No matching brushes found.',
}

const props = withDefaults(defineProps<{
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
  'close': []
  'copyPrJson': [entry: BrushMarketplaceEntry]
  'copyShareLink': [payload: string, preset: BrushPreset]
  'exportPackage': [json: string, fileName: string]
  'exportShareCard': [preset: BrushPreset]
  'importFile': [file: File]
  'install': [entry: BrushMarketplaceEntry]
  'published': [entry: BrushMarketplaceEntry]
  'remix': [preset: BrushPreset]
}>()

const text = computed(() => ({ ...DEFAULT_LABELS, ...props.labels }))

const activeTab = shallowRef<'explore' | 'upload'>('explore')
const entries = ref<BrushMarketplaceEntry[]>([])
const loading = shallowRef(false)

const query = ref('')
const selectedCategory = shallowRef<BrushMarketplaceCategory>('all')
const selectedLicense = shallowRef<BrushLicense | 'all'>('all')
const selectedSort = shallowRef<BrushMarketplaceSort>('popular')

const trialEntry = shallowRef<BrushMarketplaceEntry | null>(null)
const trialCanvasEl = shallowRef<HTMLCanvasElement>()
const cardCanvases = new Map<string, HTMLCanvasElement>()
const previewCache = new Map<string, Uint8ClampedArray>()

// Upload / share state
const shareablePresets = computed(() => props.userPresets)
const selectedShareId = shallowRef(props.userPresets[0]?.id ?? '')
const uploadCategory = shallowRef<Exclude<BrushMarketplaceCategory, 'all'>>('community')
const uploadDescription = ref('')
const uploadAuthor = ref('')
const uploadLicense = shallowRef<BrushLicense>('CC0-1.0')
const uploadPreviewCanvasEl = shallowRef<HTMLCanvasElement>()

const selectedSharePreset = computed(() => {
  return shareablePresets.value.find(item => item.id === selectedShareId.value)
    ?? shareablePresets.value[0]
})

watch(selectedSharePreset, (preset) => {
  if (!preset)
    return
  uploadDescription.value = preset.description ?? ''
  uploadAuthor.value = preset.author?.name ?? ''
  uploadLicense.value = preset.license ?? 'CC0-1.0'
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

const filteredEntries = computed(() => filterMarketplaceEntries(entries.value, {
  query: query.value,
  category: selectedCategory.value,
  license: selectedLicense.value,
  sort: selectedSort.value,
}))

async function refreshEntries(): Promise<void> {
  loading.value = true
  try {
    entries.value = await props.provider.listEntries()
  }
  finally {
    loading.value = false
  }
}

watch(() => props.open, (open) => {
  if (open) {
    if (!selectedShareId.value && props.userPresets[0])
      selectedShareId.value = props.userPresets[0].id
    refreshEntries()
  }
}, { immediate: true })

onMounted(() => {
  if (props.open)
    refreshEntries()
})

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

  let pixels = previewCache.get(entry.slug)
  if (!pixels) {
    const preset = registerEntryAssets(entry)
    pixels = renderBrushPreview(preset, {
      width: w,
      height: h,
      color: { r: 0.94, g: 0.96, b: 1, a: 1 },
      secondaryColor: { r: 0.96, g: 0.48, b: 0.36, a: 1 },
    }).pixels
    previewCache.set(entry.slug, pixels)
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
      const sample = trialSurface.sampleRegion(fromCircle(dab.x, dab.y, dab.radius), { dab })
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
  props.provider.recordInstall?.(entry.slug)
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
  const preset: BrushPreset = {
    ...base,
    description: uploadDescription.value.trim() || base.description,
    author: { name: authorName },
    license: uploadLicense.value,
  }
  const pkg = createBrushPackage([preset], {
    name: preset.name,
    description: preset.description,
    author: preset.author,
    license: uploadLicense.value,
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
    downloads: 1,
    likes: 1,
    createdAt: now,
    updatedAt: now,
    package: pkg,
  }
}

async function handlePublish(): Promise<void> {
  const entry = buildEntryFromShareForm()
  if (!entry || !props.provider.publishEntry)
    return
  const saved = await props.provider.publishEntry(entry)
  await refreshEntries()
  activeTab.value = 'explore'
  emit('published', saved)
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
  <div
    v-if="open"
    class="brush-market-backdrop"
    role="dialog"
    aria-modal="true"
    :aria-label="text.title"
    @click.self="emit('close')"
    @keydown.esc.stop.prevent="emit('close')"
  >
    <section class="brush-market">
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
          </div>
        </div>
        <button type="button" class="brush-market__close" :aria-label="text.close" @click="emit('close')">
          <span class="i-ph-x" aria-hidden="true" />
        </button>
      </header>

      <div v-if="activeTab === 'explore'" class="brush-market__explore">
        <div class="brush-market__filters">
          <input
            v-model="query"
            type="search"
            class="brush-market__search"
            :placeholder="text.searchPlaceholder"
          >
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
                <span class="brush-market__badge">{{ entry.license }}</span>
              </div>
              <p class="brush-market__card-desc">
                {{ entryDescription(entry) }}
              </p>
              <div class="brush-market__card-meta">
                <span>{{ entry.author.name }}</span>
                <span>{{ entry.downloads }} {{ text.downloads }}</span>
              </div>
            </div>
            <div class="brush-market__card-actions">
              <button type="button" class="brush-market__btn" @click="openTryLive(entry)">
                {{ text.tryLive }}
              </button>
              <button type="button" class="brush-market__btn" @click="handleRemix(entry)">
                {{ text.remix }}
              </button>
              <button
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
        </div>

        <div class="brush-market__upload-col">
          <div class="brush-market__upload-preview">
            <canvas ref="uploadPreviewCanvasEl" width="280" height="64" />
          </div>
          <div class="brush-market__upload-actions">
            <button type="button" class="brush-market__btn brush-market__btn--accent" :disabled="!selectedSharePreset" @click="handlePublish">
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
    </section>
  </div>
</template>

<style scoped>
.brush-market-backdrop {
  position: fixed;
  z-index: 120;
  inset: 0;
  display: grid;
  place-items: center;
  background: rgb(0 0 0 / 56%);
  backdrop-filter: blur(4px);
  padding: 16px;
}

.brush-market {
  display: grid;
  width: min(920px, 100%);
  max-height: min(720px, calc(100vh - 32px));
  grid-template-rows: auto minmax(0, 1fr);
  overflow: hidden;
  border: 1px solid var(--saier-color-border-strong, rgb(255 255 255 / 16%));
  border-radius: var(--saier-radius-panel, 10px);
  background: var(--saier-color-panel, #18181b);
  color: var(--saier-color-text, #f4f4f5);
  box-shadow: 0 24px 64px rgb(0 0 0 / 48%);
  font-family: system-ui, -apple-system, BlinkMacSystemFont, sans-serif;
  font-size: 12px;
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

.brush-market__explore {
  display: grid;
  min-height: 0;
  grid-template-rows: auto auto auto minmax(0, 1fr);
  gap: 10px;
  padding: 12px 14px;
}

.brush-market__filters {
  display: grid;
  grid-template-columns: minmax(0, 1fr) auto auto;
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

.brush-market__badge {
  flex: 0 0 auto;
  border-radius: 4px;
  background: var(--saier-color-surface-hover, rgb(255 255 255 / 10%));
  font-size: 10px;
  padding: 2px 5px;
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

@media (max-width: 720px) {
  .brush-market__upload {
    grid-template-columns: 1fr;
  }
}
</style>
