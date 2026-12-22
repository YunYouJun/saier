<script lang="ts" setup>
import type {
  BrushDab,
  BrushEngine,
  BrushLicense,
  BrushPreset,
  BrushTip,
  PaperTexture,
  RGBA,
} from '@saier/core'
import {
  clonePreset,
  createBrushEngineFromPreset,
  createBrushPackage,
  createDefaultBrushEngineRegistry,
  dabSampleRect,
  encodeBrushSharePayload,
  isSmudgeBrushEngine,
  listBrushTips,
  listPaperTextures,
  normalizeSupportLinks,
  rasterizeDab,
  registerCustomBrushTip,
  registerCustomPaperTexture,
  renderBrushPreview,
  resolvePresetMixingDefaults,
  sanitizeExternalHttpsUrl,
  serializeBrushPackage,
  Stabilizer,
  TiledSurface,
  unpremultiplyRgba,
} from '@saier/core'
import type { BrushStudioLabels } from '../types/brush'
import { computed, reactive, ref, shallowRef, watch } from 'vue'
import PainterCheckbox from './PainterCheckbox.vue'
import PainterSlider from './PainterSlider.vue'
import '../styles/tokens.css'

export type { BrushStudioLabels }

const DEFAULT_LABELS: BrushStudioLabels = {
  title: 'Brush Studio',
  close: 'Close',
  tabShape: 'Shape & Tip',
  tabDynamics: 'Dynamics',
  tabGrain: 'Grain & Mix',
  tabShare: 'About & Share',
  tipShape: 'Brush Tip',
  uploadTipImage: 'Upload Tip PNG',
  invertTip: 'Invert uploaded grayscale',
  roundness: 'Roundness',
  rotation: 'Rotation',
  angleFollow: 'Rotate along stroke',
  hardness: 'Hardness',
  size: 'Size',
  opacity: 'Opacity',
  spacing: 'Spacing',
  scatter: 'Scatter',
  scatterAlong: 'Along scatter',
  sizeJitter: 'Size jitter',
  opacityJitter: 'Opacity jitter',
  angleJitter: 'Angle jitter',
  hueJitter: 'Hue jitter',
  taperIn: 'Taper in',
  taperOut: 'Taper out',
  flow: 'Flow',
  pressureCurve: 'Pressure curve',
  engine: 'Engine',
  paperTexture: 'Paper grain',
  paperNone: 'None',
  paperStrength: 'Grain strength',
  paperScale: 'Grain scale',
  uploadPaperImage: 'Upload Grain PNG',
  smudge: 'Pickup',
  colorAmount: 'Color amount',
  dilution: 'Dilution',
  persistence: 'Persistence',
  wetEdge: 'Wet edge',
  density: 'Density',
  name: 'Name',
  group: 'Group',
  description: 'Description',
  tags: 'Tags (comma separated)',
  authorName: 'Author',
  authorHandle: 'Handle / URL',
  authorSupportUrl: 'Support / Tip URL (Afdian / Ko-fi / Gumroad / BOOTH)',
  license: 'Open-source license',
  remixedFrom: 'Remixed from',
  exportPackage: 'Export .saierbrush',
  exportShareCard: 'Share Card PNG',
  copyTryLink: 'Copy Live Trial Link',
  publishMarketplace: 'Publish to Plaza',
  padTitle: 'Interactive Trial Pad',
  padHint: 'Draw here with pen or mouse to test pressure, scatter & mixing',
  padClear: 'Clear',
  padLight: 'Light',
  padDark: 'Dark',
  reset: 'Reset',
  saveNew: 'Save as New',
  apply: 'Apply',
}

const props = withDefaults(defineProps<{
  open: boolean
  preset: BrushPreset
  labels?: Partial<BrushStudioLabels>
}>(), {
  labels: () => ({}),
})

const emit = defineEmits<{
  'apply': [preset: BrushPreset]
  'close': []
  'copyShareLink': [urlPayload: string, preset: BrushPreset]
  'exportPackage': [json: string, fileName: string, preset: BrushPreset]
  'exportShareCard': [preset: BrushPreset]
  'publishToMarketplace': [preset: BrushPreset]
  'saveAsNew': [preset: BrushPreset]
}>()

const text = computed(() => ({ ...DEFAULT_LABELS, ...props.labels }))

type StudioTab = 'shape' | 'dynamics' | 'grain' | 'share'
const activeTab = shallowRef<StudioTab>('shape')
const padTheme = shallowRef<'dark' | 'light'>('dark')
const invertUploaded = shallowRef(false)
const activeColor = shallowRef<RGBA>({ r: 0.22, g: 0.56, b: 0.98, a: 1 })

const SWATCHES: { label: string, hex: string, rgba: RGBA }[] = [
  { label: 'Ink', hex: '#18181b', rgba: { r: 0.09, g: 0.09, b: 0.11, a: 1 } },
  { label: 'Cobalt', hex: '#388ff9', rgba: { r: 0.22, g: 0.56, b: 0.98, a: 1 } },
  { label: 'Coral', hex: '#f97352', rgba: { r: 0.98, g: 0.45, b: 0.32, a: 1 } },
  { label: 'Emerald', hex: '#10b981', rgba: { r: 0.06, g: 0.73, b: 0.51, a: 1 } },
  { label: 'White', hex: '#f8fafc', rgba: { r: 0.97, g: 0.98, b: 0.99, a: 1 } },
]

const CURVE_OPTIONS = ['linear', 'soft', 'firm', 'cubic', 's-curve'] as const
const ENGINE_OPTIONS = ['simple', 'smudge', 'airbrush', 'calligraphy'] as const
const LICENSE_OPTIONS: BrushLicense[] = ['CC0-1.0', 'CC-BY-4.0', 'CC-BY-SA-4.0', 'CC-BY-NC-4.0', 'MPL-2.0']

const draft = reactive<BrushPreset>(clonePreset(props.preset))
const availableTips = ref<BrushTip[]>(listBrushTips())
const availableTextures = ref<PaperTexture[]>(listPaperTextures())
const tagsText = ref((props.preset.tags ?? []).join(', '))
const authorName = ref(props.preset.author?.name ?? '')
const authorHandle = ref(props.preset.author?.handle ?? '')
const authorSupportUrl = ref(props.preset.author?.supportLinks?.[0]?.url ?? '')

const canonicalCanvas = shallowRef<HTMLCanvasElement>()
const trialCanvas = shallowRef<HTMLCanvasElement>()

const PAD_W = 360
const PAD_H = 260
let trialSurface = new TiledSurface({ width: PAD_W, height: PAD_H, tileSize: 128 })
let trialEngine: BrushEngine | null = null
let trialStabilizer = new Stabilizer({ strength: 2 })
let drawing = false

function syncDraftFromProp(source: BrushPreset): void {
  const copy = clonePreset(source)
  const resolvedMix = resolvePresetMixingDefaults(copy)
  Object.keys(draft).forEach((key) => {
    delete (draft as unknown as Record<string, unknown>)[key]
  })
  Object.assign(draft, {
    roundness: 1,
    rotation: 0,
    angleFollow: false,
    scatter: 0,
    scatterAlong: 0,
    sizeJitter: 0,
    opacityJitter: 0,
    angleJitter: 0,
    hueJitter: 0,
    flow: 24,
    taperIn: 0,
    taperOut: 0,
    wetEdge: 0,
    paperTextureStrength: 0,
    paperTextureScale: 1,
    license: 'CC0-1.0',
    ...copy,
    smudge: resolvedMix.smudge,
    colorAmount: resolvedMix.colorAmount,
    dilution: resolvedMix.dilution,
    persistence: resolvedMix.persistence,
    density: resolvedMix.density,
    ...(copy.blending !== undefined ? { blending: resolvedMix.smudge } : {}),
  })
  tagsText.value = (copy.tags ?? []).join(', ')
  authorName.value = copy.author?.name ?? ''
  authorHandle.value = copy.author?.handle ?? ''
  authorSupportUrl.value = copy.author?.supportLinks?.[0]?.url ?? ''
  availableTips.value = listBrushTips()
  availableTextures.value = listPaperTextures()
}

watch(() => [props.open, props.preset] as const, ([open, preset]) => {
  if (open) {
    syncDraftFromProp(preset)
    clearTrialPad()
    renderCanonicalStrip()
  }
}, { immediate: true })

function updateSmudgePickup(value: number): void {
  draft.smudge = value
  if (draft.blending !== undefined)
    draft.blending = value
}

function buildFinalPreset(): BrushPreset {
  const out = clonePreset(draft)
  if (out.blending !== undefined)
    out.blending = out.smudge
  const tags = tagsText.value.split(',').map(s => s.trim()).filter(Boolean)
  out.tags = tags.length > 0 ? tags : undefined
  const existingLinks = out.author?.supportLinks ?? []
  const primarySupportUrl = sanitizeExternalHttpsUrl(authorSupportUrl.value)
  const mergedSupportLinks = normalizeSupportLinks([
    ...(primarySupportUrl ? [primarySupportUrl] : []),
    ...existingLinks.slice(primarySupportUrl ? 1 : 0),
  ])
  if (authorName.value.trim()) {
    out.author = {
      name: authorName.value.trim(),
      ...(authorHandle.value.trim() ? { handle: authorHandle.value.trim() } : {}),
      ...(mergedSupportLinks.length > 0 ? { supportLinks: mergedSupportLinks } : {}),
    }
  }
  else {
    delete out.author
  }
  return out
}

function renderCanonicalStrip(): void {
  const canvas = canonicalCanvas.value
  if (!canvas || typeof document === 'undefined')
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return
  const w = 360
  const h = 68
  if (canvas.width !== w)
    canvas.width = w
  if (canvas.height !== h)
    canvas.height = h

  const color = padTheme.value === 'dark'
    ? { r: 0.94, g: 0.96, b: 1, a: 1 }
    : { r: 0.1, g: 0.12, b: 0.18, a: 1 }
  const result = renderBrushPreview(buildFinalPreset(), {
    width: w,
    height: h,
    color,
    secondaryColor: { r: 0.95, g: 0.44, b: 0.32, a: 1 },
  })
  ctx.clearRect(0, 0, w, h)
  ctx.putImageData(new ImageData(new Uint8ClampedArray(result.pixels), w, h), 0, 0)
}

watch(
  () => [
    draft.engine,
    draft.tipId,
    draft.size,
    draft.opacity,
    draft.spacing,
    draft.hardness,
    draft.roundness,
    draft.rotation,
    draft.angleFollow,
    draft.scatter,
    draft.scatterAlong,
    draft.sizeJitter,
    draft.opacityJitter,
    draft.angleJitter,
    draft.hueJitter,
    draft.taperIn,
    draft.taperOut,
    draft.flow,
    draft.sizeCurve,
    draft.smudge,
    draft.blending,
    draft.colorAmount,
    draft.dilution,
    draft.persistence,
    draft.wetEdge,
    draft.density,
    draft.paperTextureId,
    draft.paperTextureStrength,
    draft.paperTextureScale,
    padTheme.value,
  ],
  () => {
    if (props.open)
      renderCanonicalStrip()
  },
  { flush: 'post' },
)

function clearTrialPad(): void {
  trialSurface = new TiledSurface({ width: PAD_W, height: PAD_H, tileSize: 128 })
  // Seed a subtle color patch when testing smudge/blender brushes
  if (draft.engine === 'smudge') {
    for (let i = 0; i <= 14; i++) {
      rasterizeDab(trialSurface, {
        x: 70 + i * 16,
        y: PAD_H * 0.5,
        radius: 26,
        opacity: 0.65,
        hardness: 0.55,
        color: i < 7 ? { r: 0.95, g: 0.45, b: 0.34, a: 1 } : { r: 0.24, g: 0.62, b: 0.96, a: 1 },
      }, 'normal')
    }
  }
  flushTrialCanvas()
}

function flushTrialCanvas(): void {
  const canvas = trialCanvas.value
  if (!canvas || typeof document === 'undefined')
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return
  const premul = trialSurface.readRegion({ x: 0, y: 0, width: PAD_W, height: PAD_H })
  const straight = unpremultiplyRgba(premul)
  ctx.clearRect(0, 0, PAD_W, PAD_H)
  ctx.putImageData(new ImageData(new Uint8ClampedArray(straight), PAD_W, PAD_H), 0, 0)
}

function padPointFromEvent(e: PointerEvent) {
  const canvas = trialCanvas.value!
  const rect = canvas.getBoundingClientRect()
  const scaleX = PAD_W / Math.max(1, rect.width)
  const scaleY = PAD_H / Math.max(1, rect.height)
  const hasPressure = e.pointerType !== 'mouse' && e.pressure > 0
  return {
    x: (e.clientX - rect.left) * scaleX,
    y: (e.clientY - rect.top) * scaleY,
    pressure: hasPressure ? e.pressure : 0.75,
    ...(Number.isFinite(e.tiltX) ? { tiltX: e.tiltX } : {}),
    ...(Number.isFinite(e.tiltY) ? { tiltY: e.tiltY } : {}),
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

function onPadPointerDown(e: PointerEvent): void {
  const canvas = trialCanvas.value
  if (!canvas)
    return
  canvas.setPointerCapture(e.pointerId)
  drawing = true
  const preset = buildFinalPreset()
  trialEngine = createBrushEngineFromPreset(preset, {}, createDefaultBrushEngineRegistry())
  trialStabilizer = new Stabilizer({ strength: 2 })
  trialEngine.beginStroke({ color: activeColor.value, baseSize: preset.size })
  const pt = padPointFromEvent(e)
  for (const s of trialStabilizer.push(pt))
    applyTrialDabs(trialEngine.addPoint(s))
  flushTrialCanvas()
}

function onPadPointerMove(e: PointerEvent): void {
  if (!drawing || !trialEngine)
    return
  const pt = padPointFromEvent(e)
  for (const s of trialStabilizer.push(pt))
    applyTrialDabs(trialEngine.addPoint(s))
  flushTrialCanvas()
}

function onPadPointerUp(e: PointerEvent): void {
  if (!drawing || !trialEngine)
    return
  drawing = false
  try {
    trialCanvas.value?.releasePointerCapture(e.pointerId)
  }
  catch {
    // Ignore
  }
  for (const s of trialStabilizer.flush())
    applyTrialDabs(trialEngine.addPoint(s))
  applyTrialDabs(trialEngine.endStroke())
  flushTrialCanvas()
}

async function handleImageUpload(e: Event, kind: 'tip' | 'paper'): Promise<void> {
  const input = e.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (!file || typeof document === 'undefined')
    return

  const url = URL.createObjectURL(file)
  try {
    const img = await new Promise<HTMLImageElement>((resolve, reject) => {
      const image = new Image()
      image.onload = () => resolve(image)
      image.onerror = reject
      image.src = url
    })
    const maxDim = 96
    const scale = Math.min(1, maxDim / Math.max(img.width, img.height))
    const w = Math.max(16, Math.round(img.width * scale))
    const h = Math.max(16, Math.round(img.height * scale))
    const canvas = document.createElement('canvas')
    canvas.width = w
    canvas.height = h
    const ctx = canvas.getContext('2d')
    if (!ctx)
      return
    ctx.drawImage(img, 0, 0, w, h)
    const { data } = ctx.getImageData(0, 0, w, h)
    const gray = new Uint8Array(w * h)
    for (let i = 0; i < w * h; i++) {
      const r = data[i * 4]!
      const g = data[i * 4 + 1]!
      const b = data[i * 4 + 2]!
      const a = data[i * 4 + 3]! / 255
      const lum = (0.299 * r + 0.587 * g + 0.114 * b) / 255
      const rawVal = a < 0.98 ? a * (1 - lum * 0.15) : lum
      const val = invertUploaded.value ? 1 - rawVal : rawVal
      gray[i] = Math.max(0, Math.min(255, Math.round(val * 255)))
    }
    const baseName = file.name.replace(/\.[^.]+$/, '') || kind
    const id = `custom-${kind}-${Date.now().toString(36)}`
    if (kind === 'tip') {
      registerCustomBrushTip({
        id,
        name: baseName,
        shape: 'bitmap',
        hardness: 0,
        width: w,
        height: h,
        alpha: gray,
        custom: true,
      })
      availableTips.value = listBrushTips()
      draft.tipId = id
    }
    else {
      registerCustomPaperTexture({
        id,
        name: baseName,
        seed: 1,
        scale: 8,
        contrast: 0.6,
        min: 0.4,
        width: w,
        height: h,
        alpha: gray,
        custom: true,
      })
      availableTextures.value = listPaperTextures()
      draft.paperTextureId = id
      if ((draft.paperTextureStrength ?? 0) <= 0)
        draft.paperTextureStrength = 0.5
    }
  }
  finally {
    URL.revokeObjectURL(url)
  }
}

function handleExportPackage(): void {
  const preset = buildFinalPreset()
  const pkg = createBrushPackage([preset], {
    name: preset.name,
    description: preset.description,
    author: preset.author,
    license: preset.license ?? 'CC0-1.0',
  })
  const json = serializeBrushPackage(pkg)
  const slug = preset.name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-') || 'brush'
  emit('exportPackage', json, `${slug}.saierbrush`, preset)
}

function handleCopyTryLink(): void {
  const preset = buildFinalPreset()
  const pkg = createBrushPackage([preset], {
    name: preset.name,
    author: preset.author,
    license: preset.license ?? 'CC0-1.0',
  })
  const payload = encodeBrushSharePayload(pkg)
  emit('copyShareLink', payload, preset)
}

const formatPercent = (v: number) => `${Math.round(v * 100)}%`
const formatPx = (v: number) => `${Math.round(v)} px`
const formatDeg = (v: number) => `${Math.round((v * 180) / Math.PI)}°`
const formatScale = (v: number) => `${v.toFixed(1)}×`
const formatFlow = (v: number) => `${Math.round(v)}/s`
</script>

<template>
  <div
    v-if="open"
    class="brush-studio-backdrop"
    role="dialog"
    aria-modal="true"
    :aria-label="text.title"
    @click.self="emit('close')"
    @keydown.esc.stop.prevent="emit('close')"
  >
    <section class="brush-studio">
      <header class="brush-studio__header">
        <div class="brush-studio__title-wrap">
          <span class="i-ph-sliders-horizontal" aria-hidden="true" />
          <h2 class="brush-studio__title">
            {{ text.title }} · {{ draft.name }}
          </h2>
        </div>
        <button type="button" class="brush-studio__close" :aria-label="text.close" @click="emit('close')">
          <span class="i-ph-x" aria-hidden="true" />
        </button>
      </header>

      <div class="brush-studio__body">
        <div class="brush-studio__controls">
          <div class="brush-studio__tabs" role="tablist">
            <button
              v-for="tab in ([
                ['shape', text.tabShape],
                ['dynamics', text.tabDynamics],
                ['grain', text.tabGrain],
                ['share', text.tabShare],
              ] as const)"
              :key="tab[0]"
              type="button"
              role="tab"
              class="brush-studio__tab"
              :class="{ 'is-active': activeTab === tab[0] }"
              :aria-selected="activeTab === tab[0]"
              @click="activeTab = tab[0]"
            >
              {{ tab[1] }}
            </button>
          </div>

          <div v-if="activeTab === 'shape'" class="brush-studio__pane">
            <div class="brush-studio__section-head">
              <span>{{ text.tipShape }}</span>
              <label class="brush-studio__upload">
                <span class="i-ph-upload-simple" aria-hidden="true" />
                <span>{{ text.uploadTipImage }}</span>
                <input type="file" accept="image/*" hidden @change="handleImageUpload($event, 'tip')">
              </label>
            </div>
            <PainterCheckbox v-model="invertUploaded" :label="text.invertTip" />
            <div class="brush-studio__tip-grid">
              <button
                v-for="tip in availableTips"
                :key="tip.id"
                type="button"
                class="brush-studio__chip"
                :class="{ 'is-active': draft.tipId === tip.id }"
                @click="draft.tipId = tip.id"
              >
                {{ tip.name }}
              </button>
            </div>
            <PainterSlider
              :model-value="draft.roundness ?? 1"
              variant="row"
              :label="text.roundness"
              :min="0.1"
              :max="1"
              :step="0.02"
              :format-value="formatPercent"
              @update:model-value="draft.roundness = $event"
            />
            <PainterSlider
              :model-value="draft.rotation ?? 0"
              variant="row"
              :label="text.rotation"
              :min="-3.14"
              :max="3.14"
              :step="0.05"
              :format-value="formatDeg"
              @update:model-value="draft.rotation = $event"
            />
            <PainterSlider
              v-model="draft.hardness"
              variant="row"
              :label="text.hardness"
              :min="0"
              :max="1"
              :step="0.01"
              :format-value="formatPercent"
            />
            <PainterCheckbox
              :model-value="Boolean(draft.angleFollow)"
              :label="text.angleFollow"
              @update:model-value="draft.angleFollow = $event"
            />
          </div>

          <div v-else-if="activeTab === 'dynamics'" class="brush-studio__pane">
            <PainterSlider v-model="draft.size" variant="row" :label="text.size" :min="1" :max="120" :step="1" :format-value="formatPx" />
            <PainterSlider v-model="draft.opacity" variant="row" :label="text.opacity" :min="0.05" :max="1" :step="0.01" :format-value="formatPercent" />
            <PainterSlider v-model="draft.spacing" variant="row" :label="text.spacing" :min="0.05" :max="2" :step="0.01" :format-value="formatPercent" />
            <PainterSlider :model-value="draft.scatter ?? 0" variant="row" :label="text.scatter" :min="0" :max="2.5" :step="0.02" :format-value="formatPercent" @update:model-value="draft.scatter = $event" />
            <PainterSlider :model-value="draft.scatterAlong ?? 0" variant="row" :label="text.scatterAlong" :min="0" :max="1.5" :step="0.02" :format-value="formatPercent" @update:model-value="draft.scatterAlong = $event" />
            <PainterSlider :model-value="draft.sizeJitter ?? 0" variant="row" :label="text.sizeJitter" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.sizeJitter = $event" />
            <PainterSlider :model-value="draft.opacityJitter ?? 0" variant="row" :label="text.opacityJitter" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.opacityJitter = $event" />
            <PainterSlider :model-value="draft.angleJitter ?? 0" variant="row" :label="text.angleJitter" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.angleJitter = $event" />
            <PainterSlider :model-value="draft.hueJitter ?? 0" variant="row" :label="text.hueJitter" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.hueJitter = $event" />
            <PainterSlider :model-value="draft.taperIn ?? 0" variant="row" :label="text.taperIn" :min="0" :max="64" :step="1" :format-value="formatPx" @update:model-value="draft.taperIn = $event" />
            <PainterSlider :model-value="draft.taperOut ?? 0" variant="row" :label="text.taperOut" :min="0" :max="64" :step="1" :format-value="formatPx" @update:model-value="draft.taperOut = $event" />
            <PainterSlider v-if="draft.engine === 'airbrush'" :model-value="draft.flow ?? 24" variant="row" :label="text.flow" :min="1" :max="80" :step="1" :format-value="formatFlow" @update:model-value="draft.flow = $event" />

            <label class="brush-studio__field">
              <span>{{ text.pressureCurve }}</span>
              <select
                class="brush-studio__input"
                :value="typeof draft.sizeCurve === 'string' ? draft.sizeCurve : 'linear'"
                @change="draft.sizeCurve = ($event.target as HTMLSelectElement).value as BrushPreset['sizeCurve']"
              >
                <option v-for="c in CURVE_OPTIONS" :key="c" :value="c">{{ c }}</option>
              </select>
            </label>
          </div>

          <div v-else-if="activeTab === 'grain'" class="brush-studio__pane">
            <label class="brush-studio__field">
              <span>{{ text.engine }}</span>
              <select v-model="draft.engine" class="brush-studio__input">
                <option v-for="eng in ENGINE_OPTIONS" :key="eng" :value="eng">{{ eng }}</option>
              </select>
            </label>

            <div class="brush-studio__section-head">
              <span>{{ text.paperTexture }}</span>
              <label class="brush-studio__upload">
                <span class="i-ph-upload-simple" aria-hidden="true" />
                <span>{{ text.uploadPaperImage }}</span>
                <input type="file" accept="image/*" hidden @change="handleImageUpload($event, 'paper')">
              </label>
            </div>
            <div class="brush-studio__tip-grid">
              <button
                type="button"
                class="brush-studio__chip"
                :class="{ 'is-active': !draft.paperTextureId }"
                @click="draft.paperTextureId = undefined; draft.paperTextureStrength = 0"
              >
                {{ text.paperNone }}
              </button>
              <button
                v-for="tex in availableTextures"
                :key="tex.id"
                type="button"
                class="brush-studio__chip"
                :class="{ 'is-active': draft.paperTextureId === tex.id }"
                @click="draft.paperTextureId = tex.id; if ((draft.paperTextureStrength ?? 0) === 0) draft.paperTextureStrength = 0.45"
              >
                {{ tex.name ?? tex.id }}
              </button>
            </div>
            <PainterSlider :model-value="draft.paperTextureStrength ?? 0" variant="row" :label="text.paperStrength" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.paperTextureStrength = $event" />
            <PainterSlider :model-value="draft.paperTextureScale ?? 1" variant="row" :label="text.paperScale" :min="0.25" :max="4" :step="0.05" :format-value="formatScale" @update:model-value="draft.paperTextureScale = $event" />

            <PainterSlider :model-value="draft.density ?? 1" variant="row" :label="text.density" :min="0.05" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.density = $event" />
            <PainterSlider :model-value="draft.dilution ?? 0" variant="row" :label="text.dilution" :min="0" :max="0.95" :step="0.01" :format-value="formatPercent" @update:model-value="draft.dilution = $event" />
            <PainterSlider :model-value="draft.wetEdge ?? 0" variant="row" :label="text.wetEdge" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.wetEdge = $event" />

            <template v-if="draft.engine === 'smudge'">
              <PainterSlider :model-value="draft.smudge ?? 0.5" variant="row" :label="text.smudge" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="updateSmudgePickup($event)" />
              <PainterSlider :model-value="draft.colorAmount ?? 0.25" variant="row" :label="text.colorAmount" :min="0" :max="1" :step="0.01" :format-value="formatPercent" @update:model-value="draft.colorAmount = $event" />
              <PainterSlider :model-value="draft.persistence ?? 0.75" variant="row" :label="text.persistence" :min="0" :max="0.98" :step="0.01" :format-value="formatPercent" @update:model-value="draft.persistence = $event" />
            </template>
          </div>

          <div v-else class="brush-studio__pane">
            <label class="brush-studio__field">
              <span>{{ text.name }}</span>
              <input v-model="draft.name" type="text" class="brush-studio__input">
            </label>
            <label class="brush-studio__field">
              <span>{{ text.group }}</span>
              <input v-model="draft.group" type="text" class="brush-studio__input">
            </label>
            <label class="brush-studio__field">
              <span>{{ text.description }}</span>
              <textarea v-model="draft.description" rows="2" class="brush-studio__input" />
            </label>
            <label class="brush-studio__field">
              <span>{{ text.tags }}</span>
              <input v-model="tagsText" type="text" class="brush-studio__input">
            </label>
            <div class="brush-studio__row-2">
              <label class="brush-studio__field">
                <span>{{ text.authorName }}</span>
                <input v-model="authorName" type="text" class="brush-studio__input">
              </label>
              <label class="brush-studio__field">
                <span>{{ text.authorHandle }}</span>
                <input v-model="authorHandle" type="text" class="brush-studio__input">
              </label>
            </div>
            <label class="brush-studio__field">
              <span>{{ text.authorSupportUrl }}</span>
              <input
                v-model="authorSupportUrl"
                type="url"
                class="brush-studio__input"
                placeholder="https://afdian.com/a/... or https://ko-fi.com/..."
              >
            </label>
            <label class="brush-studio__field">
              <span>{{ text.license }}</span>
              <select v-model="draft.license" class="brush-studio__input">
                <option v-for="lic in LICENSE_OPTIONS" :key="lic" :value="lic">{{ lic }}</option>
              </select>
            </label>

            <p v-if="draft.remixedFrom" class="brush-studio__remix-note">
              {{ text.remixedFrom }}: <strong>{{ draft.remixedFrom.name }}</strong>
              <span v-if="draft.remixedFrom.author"> ({{ draft.remixedFrom.author }})</span>
            </p>

            <div class="brush-studio__share-actions">
              <button type="button" class="brush-studio__btn" @click="handleExportPackage">
                <span class="i-ph-package" aria-hidden="true" />
                {{ text.exportPackage }}
              </button>
              <button type="button" class="brush-studio__btn" @click="emit('exportShareCard', buildFinalPreset())">
                <span class="i-ph-identification-card" aria-hidden="true" />
                {{ text.exportShareCard }}
              </button>
              <button type="button" class="brush-studio__btn" @click="handleCopyTryLink">
                <span class="i-ph-link" aria-hidden="true" />
                {{ text.copyTryLink }}
              </button>
              <button type="button" class="brush-studio__btn brush-studio__btn--accent" @click="emit('publishToMarketplace', buildFinalPreset())">
                <span class="i-ph-storefront" aria-hidden="true" />
                {{ text.publishMarketplace }}
              </button>
            </div>
          </div>
        </div>

        <div class="brush-studio__pad-col">
          <div class="brush-studio__canonical-wrap" :class="`is-${padTheme}`">
            <canvas ref="canonicalCanvas" class="brush-studio__canonical" width="360" height="68" />
          </div>

          <div class="brush-studio__pad-toolbar">
            <span class="brush-studio__pad-title">{{ text.padTitle }}</span>
            <div class="brush-studio__pad-tools">
              <button
                v-for="sw in SWATCHES"
                :key="sw.label"
                type="button"
                class="brush-studio__swatch"
                :class="{ 'is-active': activeColor.r === sw.rgba.r && activeColor.g === sw.rgba.g }"
                :style="{ background: sw.hex }"
                :aria-label="sw.label"
                @click="activeColor = sw.rgba"
              />
              <button type="button" class="brush-studio__mini-btn" @click="padTheme = padTheme === 'dark' ? 'light' : 'dark'">
                {{ padTheme === 'dark' ? text.padLight : text.padDark }}
              </button>
              <button type="button" class="brush-studio__mini-btn" @click="clearTrialPad">
                {{ text.padClear }}
              </button>
            </div>
          </div>

          <div class="brush-studio__pad-wrap" :class="`is-${padTheme}`">
            <canvas
              ref="trialCanvas"
              class="brush-studio__pad"
              width="360"
              height="260"
              @pointerdown="onPadPointerDown"
              @pointermove="onPadPointerMove"
              @pointerup="onPadPointerUp"
              @pointercancel="onPadPointerUp"
            />
          </div>
          <p class="brush-studio__hint">
            {{ text.padHint }}
          </p>
        </div>
      </div>

      <footer class="brush-studio__footer">
        <button type="button" class="brush-studio__btn" @click="syncDraftFromProp(preset)">
          {{ text.reset }}
        </button>
        <div class="brush-studio__footer-right">
          <button type="button" class="brush-studio__btn" @click="emit('saveAsNew', buildFinalPreset())">
            {{ text.saveNew }}
          </button>
          <button type="button" class="brush-studio__btn brush-studio__btn--accent" @click="emit('apply', buildFinalPreset())">
            {{ text.apply }}
          </button>
        </div>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.brush-studio-backdrop {
  position: fixed;
  z-index: 120;
  inset: 0;
  display: grid;
  place-items: center;
  background: rgb(0 0 0 / 56%);
  backdrop-filter: blur(4px);
  padding: 16px;
}

.brush-studio {
  display: grid;
  width: min(860px, 100%);
  max-height: min(680px, calc(100vh - 32px));
  grid-template-rows: auto minmax(0, 1fr) auto;
  overflow: hidden;
  border: 1px solid var(--saier-color-border-strong, rgb(255 255 255 / 16%));
  border-radius: var(--saier-radius-panel, 10px);
  background: var(--saier-color-panel, #18181b);
  color: var(--saier-color-text, #f4f4f5);
  box-shadow: 0 24px 64px rgb(0 0 0 / 48%);
  font-family: system-ui, -apple-system, BlinkMacSystemFont, sans-serif;
  font-size: 12px;
}

.brush-studio__header,
.brush-studio__footer {
  display: flex;
  align-items: center;
  justify-content: space-between;
  padding: 10px 14px;
  border-bottom: 1px solid var(--saier-color-border, rgb(255 255 255 / 10%));
}

.brush-studio__footer {
  border-top: 1px solid var(--saier-color-border, rgb(255 255 255 / 10%));
  border-bottom: 0;
}

.brush-studio__footer-right {
  display: flex;
  gap: 8px;
}

.brush-studio__title-wrap {
  display: flex;
  align-items: center;
  gap: 8px;
}

.brush-studio__title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.brush-studio__close {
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

.brush-studio__close:hover {
  background: var(--saier-color-surface-hover, rgb(255 255 255 / 10%));
}

.brush-studio__body {
  display: grid;
  min-height: 0;
  grid-template-columns: minmax(0, 1.05fr) minmax(0, 1fr);
}

.brush-studio__controls {
  display: grid;
  min-height: 0;
  grid-template-rows: auto minmax(0, 1fr);
  border-right: 1px solid var(--saier-color-border, rgb(255 255 255 / 10%));
}

.brush-studio__tabs {
  display: flex;
  gap: 4px;
  padding: 8px 12px 0;
  border-bottom: 1px solid var(--saier-color-border, rgb(255 255 255 / 10%));
}

.brush-studio__tab {
  border: 0;
  border-bottom: 2px solid transparent;
  background: transparent;
  color: var(--saier-color-text-muted, #a1a1aa);
  font-size: 12px;
  padding: 6px 8px;
  cursor: pointer;
}

.brush-studio__tab.is-active {
  border-bottom-color: var(--saier-color-accent, #60a5fa);
  color: var(--saier-color-text, #fff);
  font-weight: 600;
}

.brush-studio__pane {
  display: grid;
  align-content: start;
  gap: 8px;
  overflow-y: auto;
  padding: 12px;
}

.brush-studio__section-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  font-weight: 600;
}

.brush-studio__upload {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 16%));
  border-radius: 5px;
  padding: 3px 8px;
  font-size: 11px;
  cursor: pointer;
}

.brush-studio__tip-grid {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
}

.brush-studio__chip {
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 14%));
  border-radius: 4px;
  background: var(--saier-color-surface, rgb(255 255 255 / 5%));
  color: inherit;
  font-size: 11px;
  padding: 4px 8px;
  cursor: pointer;
}

.brush-studio__chip.is-active {
  border-color: var(--saier-color-accent, #60a5fa);
  background: var(--saier-color-accent-soft, rgb(96 165 250 / 18%));
}

.brush-studio__field {
  display: grid;
  gap: 4px;
  font-size: 11px;
  color: var(--saier-color-text-muted, #a1a1aa);
}

.brush-studio__row-2 {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 8px;
}

.brush-studio__input {
  box-sizing: border-box;
  width: 100%;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 14%));
  border-radius: 5px;
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  color: var(--saier-color-text, #fff);
  font: inherit;
  padding: 5px 8px;
}

.brush-studio__remix-note {
  margin: 0;
  border-radius: 5px;
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  padding: 6px 8px;
  font-size: 11px;
}

.brush-studio__share-actions {
  display: grid;
  grid-template-columns: 1fr 1fr;
  gap: 6px;
  margin-top: 4px;
}

.brush-studio__pad-col {
  display: grid;
  align-content: start;
  gap: 8px;
  padding: 12px;
}

.brush-studio__canonical-wrap,
.brush-studio__pad-wrap {
  overflow: hidden;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 12%));
  border-radius: 7px;
  background: #141519;
}

.brush-studio__canonical-wrap.is-light,
.brush-studio__pad-wrap.is-light {
  background: #f8fafc;
}

.brush-studio__canonical,
.brush-studio__pad {
  display: block;
  width: 100%;
  height: auto;
  touch-action: none;
}

.brush-studio__pad {
  cursor: crosshair;
}

.brush-studio__pad-toolbar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.brush-studio__pad-title {
  font-weight: 600;
}

.brush-studio__pad-tools {
  display: flex;
  align-items: center;
  gap: 5px;
}

.brush-studio__swatch {
  width: 16px;
  height: 16px;
  border: 2px solid transparent;
  border-radius: 999px;
  cursor: pointer;
}

.brush-studio__swatch.is-active {
  border-color: var(--saier-color-accent, #60a5fa);
}

.brush-studio__mini-btn,
.brush-studio__btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 6px;
  border: 1px solid var(--saier-color-border, rgb(255 255 255 / 16%));
  border-radius: 5px;
  background: var(--saier-color-surface, rgb(255 255 255 / 6%));
  color: inherit;
  font-size: 11px;
  padding: 5px 10px;
  cursor: pointer;
}

.brush-studio__btn--accent {
  border-color: var(--saier-color-accent, #3b82f6);
  background: var(--saier-color-accent, #2563eb);
  color: #fff;
  font-weight: 600;
}

.brush-studio__hint {
  margin: 0;
  color: var(--saier-color-text-muted, #a1a1aa);
  font-size: 11px;
}

@media (max-width: 720px) {
  .brush-studio__body {
    grid-template-columns: 1fr;
    overflow-y: auto;
  }

  .brush-studio__controls {
    border-right: 0;
    border-bottom: 1px solid var(--saier-color-border, rgb(255 255 255 / 10%));
  }
}
</style>
