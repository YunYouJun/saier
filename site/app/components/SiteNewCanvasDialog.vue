<script setup lang="ts">
import type {
  PrintGuideRole,
  PrintTemplateCategory,
  PrintTemplatePreset,
  PrintTemplateSpec,
} from '@saier/core'
import type { SiteNewCanvasRequest } from '~/types/painter-app'
import {
  BUILTIN_PRINT_TEMPLATES,
  buildPrintTemplateSvgData,
  printTemplateTotalHeightMm,
  printTemplateTotalWidthMm,
  resolvePrintTemplateCanvasSize,
  sanitizePrintTemplateSpec,
} from '@saier/core'
import { computed, shallowRef, watch } from 'vue'

interface SiteNewCanvasDialogLabels {
  title: string
  name: string
  width: string
  height: string
  preset: string
  custom: string
  preview: string
  aspectRatio: string
  create: string
  cancel: string
  invalidSize: string
  defaultName: string
  presets: {
    square512: string
    square1024: string
    hd: string
    portrait: string
    a4: string
    large4096: string
  }
}

interface CanvasPreset {
  id: keyof SiteNewCanvasDialogLabels['presets']
  width: number
  height: number
}

type DialogTab = 'standard' | PrintTemplateCategory

const props = defineProps<{
  open: boolean
  nextIndex: number
  labels: SiteNewCanvasDialogLabels
  locale?: 'zh' | 'en'
}>()

const emit = defineEmits<{
  close: []
  create: [request: SiteNewCanvasRequest]
}>()

const presets: CanvasPreset[] = [
  { id: 'square512', width: 512, height: 512 },
  { id: 'square1024', width: 1024, height: 1024 },
  { id: 'hd', width: 1920, height: 1080 },
  { id: 'portrait', width: 1080, height: 1920 },
  { id: 'a4', width: 2480, height: 3508 },
  { id: 'large4096', width: 4096, height: 4096 },
]

const categoryTabs: Array<{ id: DialogTab, zh: string, en: string }> = [
  { id: 'standard', zh: '常用尺寸', en: 'Standard' },
  { id: 'badge', zh: '吧唧徽章', en: 'Badges' },
  { id: 'book', zh: '本子印刷', en: 'Books' },
  { id: 'acrylic', zh: '立牌挂件', en: 'Acrylic' },
  { id: 'paper', zh: '纸品票根', en: 'Paper' },
]

const guideColors: Record<PrintGuideRole, { color: string, width: number, dash?: string }> = {
  bleed: { color: '#ef4444', width: 1.2, dash: '4 3' },
  trim: { color: '#06b6d4', width: 1.5 },
  safe: { color: '#22c55e', width: 1.1, dash: '4 3' },
  fold: { color: '#f59e0b', width: 1.2, dash: '4 3' },
  punch: { color: '#a855f7', width: 1.2, dash: '3 2' },
  slot: { color: '#a855f7', width: 1.2, dash: '3 2' },
}

const isZh = computed(() => (props.locale ?? 'zh') === 'zh')
const activeTab = shallowRef<DialogTab>('standard')
const selectedPresetId = shallowRef<CanvasPreset['id']>('square1024')
const selectedTemplateId = shallowRef<string>('badge_58_circle')
const name = shallowRef('')
const width = shallowRef(1024)
const height = shallowRef(1024)

// Editable draft fields for active print template
const trimWidthMm = shallowRef(58)
const trimHeightMm = shallowRef(58)
const bleedMm = shallowRef(6)
const safeMarginMm = shallowRef(5)
const spineWidthMm = shallowRef<number | null>(null)
const templateDpi = shallowRef(350)
const transparentBg = shallowRef(false)
const showTrimMask = shallowRef(true)
const enableSoftProof = shallowRef(true)

const activeCategoryTemplates = computed<PrintTemplatePreset[]>(() => {
  if (activeTab.value === 'standard')
    return []
  return BUILTIN_PRINT_TEMPLATES.filter(t => t.spec.category === activeTab.value)
})

const activeTemplatePreset = computed<PrintTemplatePreset>(() =>
  BUILTIN_PRINT_TEMPLATES.find(t => t.spec.id === selectedTemplateId.value)
  ?? BUILTIN_PRINT_TEMPLATES[0]!,
)

const draftTemplateSpec = computed<PrintTemplateSpec>(() => sanitizePrintTemplateSpec({
  ...activeTemplatePreset.value.spec,
  trim_width_mm: trimWidthMm.value,
  trim_height_mm: trimHeightMm.value,
  bleed_mm: bleedMm.value,
  safe_margin_mm: safeMarginMm.value,
  spine_width_mm: spineWidthMm.value,
  dpi: templateDpi.value,
  transparent_background: transparentBg.value,
  show_trim_mask: showTrimMask.value,
  visible: true,
}))

const templatePixels = computed(() => resolvePrintTemplateCanvasSize(draftTemplateSpec.value, 8192))

const templatePreviewSvg = computed(() => {
  if (activeTab.value === 'standard')
    return null
  const spec = draftTemplateSpec.value
  const totalW = Math.max(1, printTemplateTotalWidthMm(spec))
  const totalH = Math.max(1, printTemplateTotalHeightMm(spec))
  const maxW = 140
  const maxH = 98
  const scale = Math.min(maxW / totalW, maxH / totalH)
  const frameW = Math.max(20, Math.round(totalW * scale))
  const frameH = Math.max(20, Math.round(totalH * scale))
  return {
    frameW,
    frameH,
    totalW,
    totalH,
    data: buildPrintTemplateSvgData(spec, [frameW, frameH]),
  }
})

const canvasPreview = computed(() => {
  const previewWidth = positiveDimension(width.value)
  const previewHeight = positiveDimension(height.value)
  const frameMaxWidth = 140
  const frameMaxHeight = 104

  if (!previewWidth || !previewHeight) {
    return {
      frameHeight: frameMaxHeight,
      frameWidth: frameMaxWidth,
      ratio: '-',
      size: '-',
    }
  }

  const scale = Math.min(frameMaxWidth / previewWidth, frameMaxHeight / previewHeight)
  const frameWidth = Math.max(18, Math.round(previewWidth * scale))
  const frameHeight = Math.max(18, Math.round(previewHeight * scale))

  return {
    frameHeight,
    frameWidth,
    ratio: aspectRatioLabel(previewWidth, previewHeight),
    size: `${Math.round(previewWidth)} x ${Math.round(previewHeight)} px`,
  }
})

const canvasPreviewStyle = computed(() => ({
  height: `${canvasPreview.value.frameHeight}px`,
  width: `${canvasPreview.value.frameWidth}px`,
}))

const isValidSize = computed(() => {
  if (activeTab.value !== 'standard')
    return templatePixels.value[0] >= 64 && templatePixels.value[1] >= 64
  return isValidDimension(width.value) && isValidDimension(height.value)
})

watch(
  () => props.open,
  (open) => {
    if (open)
      resetForm()
  },
  { immediate: true },
)

function resetForm(): void {
  const preset = presets.find(item => item.id === selectedPresetId.value) ?? presets[1]!
  name.value = `${props.labels.defaultName} ${props.nextIndex}`
  width.value = preset.width
  height.value = preset.height
  if (activeTab.value !== 'standard')
    applyTemplatePreset(activeTemplatePreset.value)
}

function selectTab(tab: DialogTab): void {
  activeTab.value = tab
  if (tab !== 'standard') {
    const first = BUILTIN_PRINT_TEMPLATES.find(t => t.spec.category === tab)
    if (first)
      applyTemplatePreset(first)
  }
}

function applyTemplatePreset(preset: PrintTemplatePreset): void {
  selectedTemplateId.value = preset.spec.id
  trimWidthMm.value = preset.spec.trim_width_mm
  trimHeightMm.value = preset.spec.trim_height_mm
  bleedMm.value = preset.spec.bleed_mm
  safeMarginMm.value = preset.spec.safe_margin_mm
  spineWidthMm.value = preset.spec.spine_width_mm ?? null
  templateDpi.value = preset.spec.dpi
  transparentBg.value = preset.spec.transparent_background
  showTrimMask.value = preset.spec.show_trim_mask
  enableSoftProof.value = preset.spec.recommended_soft_proof !== 'off'
  name.value = isZh.value ? preset.spec.name_zh : preset.spec.name_en
}

function selectPreset(preset: CanvasPreset): void {
  selectedPresetId.value = preset.id
  width.value = preset.width
  height.value = preset.height
}

function submit(): void {
  if (!isValidSize.value)
    return

  if (activeTab.value !== 'standard') {
    const spec = draftTemplateSpec.value
    const [pw, ph] = templatePixels.value
    emit('create', {
      name: name.value.trim() || (isZh.value ? spec.name_zh : spec.name_en),
      width: pw,
      height: ph,
      dpi: spec.dpi,
      transparentBackground: spec.transparent_background,
      printTemplate: spec,
      enableSoftProof: enableSoftProof.value,
    })
    return
  }

  emit('create', {
    name: name.value.trim() || `${props.labels.defaultName} ${props.nextIndex}`,
    width: Math.round(width.value),
    height: Math.round(height.value),
  })
}

function isValidDimension(value: number): boolean {
  return Number.isInteger(value) && value >= 64 && value <= 8192
}

function positiveDimension(value: number): number | undefined {
  return Number.isFinite(value) && value > 0 ? value : undefined
}

function aspectRatioLabel(w: number, h: number): string {
  const roundedWidth = Math.round(w)
  const roundedHeight = Math.round(h)
  const divisor = greatestCommonDivisor(roundedWidth, roundedHeight)
  return `${roundedWidth / divisor}:${roundedHeight / divisor}`
}

function greatestCommonDivisor(a: number, b: number): number {
  let left = Math.abs(a)
  let right = Math.abs(b)

  while (right !== 0) {
    const next = left % right
    left = right
    right = next
  }

  return left || 1
}
</script>

<template>
  <div v-if="open" class="site-new-canvas" role="dialog" aria-modal="true" :aria-label="labels.title">
    <form class="site-new-canvas__panel" @submit.prevent="submit">
      <header class="site-new-canvas__header">
        <h2 class="site-new-canvas__title">
          {{ labels.title }}
        </h2>
        <button type="button" class="site-new-canvas__icon" :title="labels.cancel" @click="emit('close')">
          <span class="i-ph-x" />
        </button>
      </header>

      <nav class="site-new-canvas__tabs" :aria-label="isZh ? '画布分类' : 'Canvas categories'">
        <button
          v-for="tab in categoryTabs"
          :key="tab.id"
          type="button"
          class="site-new-canvas__tab"
          :class="{ 'is-active': activeTab === tab.id }"
          @click="selectTab(tab.id)"
        >
          {{ isZh ? tab.zh : tab.en }}
        </button>
      </nav>

      <label class="site-new-canvas__field">
        <span>{{ labels.name }}</span>
        <input v-model="name" class="site-new-canvas__input" type="text" autocomplete="off">
      </label>

      <template v-if="activeTab === 'standard'">
        <section class="site-new-canvas__presets" :aria-label="labels.preset">
          <button
            v-for="preset in presets"
            :key="preset.id"
            type="button"
            class="site-new-canvas__preset"
            :class="{ 'is-active': selectedPresetId === preset.id }"
            @click="selectPreset(preset)"
          >
            <span>{{ labels.presets[preset.id] }}</span>
            <small>{{ preset.width }} x {{ preset.height }}</small>
          </button>
        </section>

        <div class="site-new-canvas__size">
          <label class="site-new-canvas__field">
            <span>{{ labels.width }}</span>
            <input v-model.number="width" class="site-new-canvas__input" type="number" min="64" max="8192" step="1">
          </label>
          <label class="site-new-canvas__field">
            <span>{{ labels.height }}</span>
            <input v-model.number="height" class="site-new-canvas__input" type="number" min="64" max="8192" step="1">
          </label>
        </div>

        <section class="site-new-canvas__preview" :aria-label="labels.preview">
          <div class="site-new-canvas__preview-stage">
            <div
              class="site-new-canvas__preview-frame"
              :class="{ 'is-invalid': !isValidSize }"
              :style="canvasPreviewStyle"
            />
          </div>
          <div class="site-new-canvas__preview-meta">
            <span>{{ labels.preview }}</span>
            <strong>{{ canvasPreview.size }}</strong>
            <small>{{ labels.aspectRatio }} {{ canvasPreview.ratio }}</small>
          </div>
        </section>
      </template>

      <template v-else>
        <section class="site-new-canvas__presets site-new-canvas__presets--scroll">
          <button
            v-for="tpl in activeCategoryTemplates"
            :key="tpl.spec.id"
            type="button"
            class="site-new-canvas__preset"
            :class="{ 'is-active': selectedTemplateId === tpl.spec.id }"
            @click="applyTemplatePreset(tpl)"
          >
            <span>{{ isZh ? tpl.spec.name_zh : tpl.spec.name_en }}</span>
            <small>{{ tpl.spec.trim_width_mm }}×{{ tpl.spec.trim_height_mm }}mm · {{ tpl.spec.dpi }} DPI</small>
          </button>
        </section>

        <div class="site-new-canvas__mm-grid">
          <label class="site-new-canvas__field">
            <span>{{ isZh ? '成品宽 (mm)' : 'Trim W (mm)' }}</span>
            <input v-model.number="trimWidthMm" class="site-new-canvas__input" type="number" min="5" max="2000" step="0.5">
          </label>
          <label class="site-new-canvas__field">
            <span>{{ isZh ? '成品高 (mm)' : 'Trim H (mm)' }}</span>
            <input v-model.number="trimHeightMm" class="site-new-canvas__input" type="number" min="5" max="2000" step="0.5">
          </label>
          <label class="site-new-canvas__field">
            <span>{{ isZh ? '出血 (mm)' : 'Bleed (mm)' }}</span>
            <input v-model.number="bleedMm" class="site-new-canvas__input" type="number" min="0" max="100" step="0.5">
          </label>
          <label class="site-new-canvas__field">
            <span>{{ isZh ? '安全区 (mm)' : 'Safe (mm)' }}</span>
            <input v-model.number="safeMarginMm" class="site-new-canvas__input" type="number" min="0" max="200" step="0.5">
          </label>
          <label v-if="spineWidthMm !== null" class="site-new-canvas__field">
            <span>{{ isZh ? '书脊 (mm)' : 'Spine (mm)' }}</span>
            <input v-model.number="spineWidthMm" class="site-new-canvas__input" type="number" min="0.5" max="200" step="0.5">
          </label>
          <label class="site-new-canvas__field">
            <span>DPI</span>
            <select v-model.number="templateDpi" class="site-new-canvas__input">
              <option :value="300">
                300 DPI
              </option>
              <option :value="350">
                350 DPI
              </option>
              <option :value="600">
                600 DPI
              </option>
            </select>
          </label>
        </div>

        <div class="site-new-canvas__checks">
          <label class="site-new-canvas__check">
            <input v-model="transparentBg" type="checkbox">
            <span>{{ isZh ? '透明背景（立牌/挂件/透卡）' : 'Transparent background' }}</span>
          </label>
          <label class="site-new-canvas__check">
            <input v-model="showTrimMask" type="checkbox">
            <span>{{ isZh ? '成品外围遮罩预览' : 'Dim outside trim contour' }}</span>
          </label>
          <label class="site-new-canvas__check">
            <input v-model="enableSoftProof" type="checkbox">
            <span>{{ isZh ? '开启 CMYK 打印预览' : 'Enable CMYK preview' }}</span>
          </label>
        </div>

        <section v-if="templatePreviewSvg" class="site-new-canvas__preview" :aria-label="labels.preview">
          <div class="site-new-canvas__preview-stage">
            <svg
              :width="templatePreviewSvg.frameW"
              :height="templatePreviewSvg.frameH"
              :viewBox="`0 0 ${templatePreviewSvg.frameW} ${templatePreviewSvg.frameH}`"
              :class="{ 'is-opaque': !transparentBg }"
              class="site-new-canvas__svg-preview"
            >
              <path
                v-if="showTrimMask"
                :d="templatePreviewSvg.data.maskPath"
                fill="rgba(12, 14, 18, 0.38)"
                fill-rule="evenodd"
              />
              <path
                v-for="(g, i) in templatePreviewSvg.data.guides"
                :key="`${g.role}-${i}`"
                :d="g.d"
                fill="none"
                :stroke="guideColors[g.role].color"
                :stroke-width="guideColors[g.role].width"
                :stroke-dasharray="guideColors[g.role].dash"
              />
            </svg>
          </div>
          <div class="site-new-canvas__preview-meta">
            <span>{{ isZh ? draftTemplateSpec.name_zh : draftTemplateSpec.name_en }}</span>
            <strong>{{ templatePixels[0] }} × {{ templatePixels[1] }} px</strong>
            <small>{{ templatePreviewSvg.totalW.toFixed(1) }} × {{ templatePreviewSvg.totalH.toFixed(1) }} mm · {{ templateDpi }} DPI</small>
            <small>{{ isZh ? '导出默认隐藏辅助线与遮罩' : 'Guides excluded from export' }}</small>
          </div>
        </section>
      </template>

      <p v-if="!isValidSize" class="site-new-canvas__error">
        {{ labels.invalidSize }}
      </p>

      <footer class="site-new-canvas__footer">
        <button type="button" class="site-new-canvas__button" @click="emit('close')">
          {{ labels.cancel }}
        </button>
        <button type="submit" class="site-new-canvas__button site-new-canvas__button--primary" :disabled="!isValidSize">
          {{ labels.create }}
        </button>
      </footer>
    </form>
  </div>
</template>

<style scoped>
.site-new-canvas {
  box-sizing: border-box;
  position: absolute;
  z-index: 40;
  inset: 0;
  display: grid;
  place-items: center;
  overflow: auto;
  padding: 14px;
  background: var(--saier-color-scrim);
}

.site-new-canvas__panel {
  box-sizing: border-box;
  width: min(460px, calc(100vw - 28px));
  max-height: calc(100vh - 28px);
  overflow: auto;
  border: 1px solid var(--saier-color-border);
  border-radius: 8px;
  background: var(--saier-color-panel-raised);
  box-shadow: var(--saier-shadow-dialog);
  color: var(--saier-color-text);
  padding: 12px;
}

.site-new-canvas__header,
.site-new-canvas__footer,
.site-new-canvas__size {
  display: flex;
  align-items: center;
  gap: 10px;
}

.site-new-canvas__header {
  justify-content: space-between;
  margin-bottom: 10px;
}

.site-new-canvas__title {
  margin: 0;
  font-size: 15px;
  font-weight: 700;
}

.site-new-canvas__tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 4px;
  margin-bottom: 10px;
}

.site-new-canvas__tab {
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-muted);
  cursor: pointer;
  font-size: 11px;
  padding: 4px 10px;
}

.site-new-canvas__tab.is-active {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
  color: var(--saier-color-text);
  font-weight: 600;
}

.site-new-canvas__icon {
  display: grid;
  width: 28px;
  height: 28px;
  place-items: center;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
}

.site-new-canvas__field {
  display: grid;
  min-width: 0;
  gap: 4px;
  color: var(--saier-color-text-muted);
  font-size: 11px;
}

.site-new-canvas__input {
  box-sizing: border-box;
  width: 100%;
  min-width: 0;
  height: 32px;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
  font-size: 12px;
  outline: none;
  padding: 0 8px;
}

.site-new-canvas__input:focus {
  border-color: var(--saier-color-accent-border);
  box-shadow: 0 0 0 2px var(--saier-color-accent-soft);
}

.site-new-canvas__presets {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 7px;
  margin: 10px 0;
}

.site-new-canvas__presets--scroll {
  max-height: 140px;
  overflow: auto;
  padding-right: 2px;
}

.site-new-canvas__preset {
  box-sizing: border-box;
  display: grid;
  min-width: 0;
  gap: 2px;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
  cursor: pointer;
  font-size: 12px;
  padding: 7px 8px;
  text-align: left;
}

.site-new-canvas__preset small {
  color: var(--saier-color-text-subtle);
  font-size: 10px;
}

.site-new-canvas__preset.is-active {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
}

.site-new-canvas__size > * {
  flex: 1 1 0;
}

.site-new-canvas__mm-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 7px;
}

.site-new-canvas__checks {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 12px;
  margin-top: 8px;
}

.site-new-canvas__check {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  color: var(--saier-color-text-muted);
  font-size: 11px;
}

.site-new-canvas__preview {
  display: grid;
  grid-template-columns: 156px minmax(0, 1fr);
  align-items: center;
  gap: 10px;
  margin-top: 10px;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
  background: var(--saier-color-surface);
  padding: 8px;
}

.site-new-canvas__preview-stage {
  display: grid;
  height: 112px;
  min-width: 0;
  place-items: center;
  overflow: hidden;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background:
    linear-gradient(45deg, var(--saier-color-checker-light) 25%, transparent 25%),
    linear-gradient(-45deg, var(--saier-color-checker-light) 25%, transparent 25%),
    linear-gradient(45deg, transparent 75%, var(--saier-color-checker-light) 75%),
    linear-gradient(-45deg, transparent 75%, var(--saier-color-checker-light) 75%);
  background-color: var(--saier-color-checker-dark);
  background-position:
    0 0,
    0 8px,
    8px -8px,
    -8px 0;
  background-size: 16px 16px;
}

.site-new-canvas__svg-preview {
  box-shadow: var(--saier-shadow-panel);
}

.site-new-canvas__svg-preview.is-opaque {
  background: var(--saier-color-canvas-paper);
}

.site-new-canvas__preview-frame {
  border: 1px solid var(--saier-color-accent-border);
  border-radius: 3px;
  background: var(--saier-color-canvas-paper);
  box-shadow: var(--saier-shadow-panel);
}

.site-new-canvas__preview-frame.is-invalid {
  border-color: var(--saier-color-danger-border);
  background: var(--saier-color-canvas-error-paper);
}

.site-new-canvas__preview-meta {
  display: grid;
  min-width: 0;
  gap: 3px;
  color: var(--saier-color-text-subtle);
  font-size: 11px;
}

.site-new-canvas__preview-meta strong {
  overflow: hidden;
  color: var(--saier-color-text);
  font-size: 13px;
  font-weight: 650;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-new-canvas__preview-meta small {
  color: var(--saier-color-text-subtle);
  font-size: 10px;
}

.site-new-canvas__error {
  margin: 8px 0 0;
  color: var(--saier-color-danger-text);
  font-size: 12px;
}

.site-new-canvas__footer {
  justify-content: flex-end;
  margin-top: 12px;
}

.site-new-canvas__button {
  height: 32px;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
  font-size: 12px;
  padding: 0 12px;
}

.site-new-canvas__button--primary {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-strong);
}

.site-new-canvas__button:disabled {
  color: var(--saier-color-text-disabled);
  pointer-events: none;
}

@media (max-width: 460px) {
  .site-new-canvas__preview {
    grid-template-columns: 1fr;
  }

  .site-new-canvas__mm-grid {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
</style>
