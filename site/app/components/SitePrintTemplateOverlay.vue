<script setup lang="ts">
import type { PrintGuideRole, PrintTemplateSpec } from '@saier/core'
import type { PainterViewportSnapshot } from 'saier'
import { buildPrintTemplateSvgData } from '@saier/core'
import { computed } from 'vue'

const props = defineProps<{
  template: PrintTemplateSpec | null
  viewport: PainterViewportSnapshot | undefined
  softProofEnabled: boolean
  transparentBackground: boolean
  locale: 'zh' | 'en'
}>()

const emit = defineEmits<{
  toggleGuides: []
  toggleMask: []
  toggleSoftProof: []
  open3dMockup: []
  clearTemplate: []
}>()

const guideStyles: Record<PrintGuideRole, { color: string, width: number, dash?: string }> = {
  bleed: { color: '#ef4444', width: 1.3, dash: '6 4' },
  trim: { color: '#06b6d4', width: 1.6 },
  safe: { color: '#22c55e', width: 1.2, dash: '6 4' },
  fold: { color: '#f59e0b', width: 1.3, dash: '6 4' },
  punch: { color: '#a855f7', width: 1.3, dash: '4 3' },
  slot: { color: '#a855f7', width: 1.3, dash: '4 3' },
}

const docRectStyle = computed(() => {
  const vp = props.viewport
  if (!vp)
    return null
  const left = vp.x - (vp.documentWidth / 2) * vp.scale
  const top = vp.y - (vp.documentHeight / 2) * vp.scale
  const width = vp.documentWidth * vp.scale
  const height = vp.documentHeight * vp.scale
  return {
    left: `${left}px`,
    top: `${top}px`,
    width: `${width}px`,
    height: `${height}px`,
  }
})

const svgData = computed(() => {
  if (!props.template || !props.viewport)
    return null
  return buildPrintTemplateSvgData(props.template, [
    props.viewport.documentWidth,
    props.viewport.documentHeight,
  ])
})

const isZh = computed(() => props.locale === 'zh')
</script>

<template>
  <div v-if="transparentBackground && docRectStyle" class="site-print-checker" :style="docRectStyle" aria-hidden="true" />

  <svg
    v-if="template?.visible && svgData && viewport && docRectStyle"
    class="site-print-overlay"
    :style="docRectStyle"
    :viewBox="`0 0 ${viewport.documentWidth} ${viewport.documentHeight}`"
    preserveAspectRatio="none"
    aria-hidden="true"
  >
    <path
      v-if="template.show_trim_mask && template.mask_opacity > 0.01"
      :d="svgData.maskPath"
      fill="rgba(12, 14, 18, 1)"
      :fill-opacity="Math.min(0.95, Math.max(0, template.mask_opacity))"
      fill-rule="evenodd"
    />
    <path
      v-for="(guide, idx) in svgData.guides"
      :key="`${guide.role}-${idx}`"
      :d="guide.d"
      fill="none"
      :stroke="guideStyles[guide.role].color"
      :stroke-width="guideStyles[guide.role].width"
      :stroke-dasharray="guideStyles[guide.role].dash"
      vector-effect="non-scaling-stroke"
    />
  </svg>

  <div v-if="template" class="site-print-pill" role="toolbar" :aria-label="isZh ? '制品参考线' : 'Print guides'">
    <span class="site-print-pill__name">{{ isZh ? template.name_zh : template.name_en }}</span>
    <span class="site-print-pill__meta">{{ Math.round(template.dpi) }} DPI</span>
    <button
      type="button"
      class="site-print-pill__btn"
      :class="{ 'is-active': template.visible }"
      @click="emit('toggleGuides')"
    >
      {{ isZh ? '参考线' : 'Guides' }}
    </button>
    <button
      type="button"
      class="site-print-pill__btn"
      :class="{ 'is-active': template.show_trim_mask }"
      @click="emit('toggleMask')"
    >
      {{ isZh ? '遮罩' : 'Mask' }}
    </button>
    <button
      type="button"
      class="site-print-pill__btn"
      :class="{ 'is-active': softProofEnabled }"
      @click="emit('toggleSoftProof')"
    >
      {{ isZh ? 'CMYK预览' : 'CMYK' }}
    </button>
    <button
      type="button"
      class="site-print-pill__btn site-print-pill__btn--3d"
      @click="emit('open3dMockup')"
    >
      {{ isZh ? '3D 实物' : '3D' }}
    </button>
    <button
      type="button"
      class="site-print-pill__btn site-print-pill__btn--icon"
      :title="isZh ? '清除制品模板' : 'Clear template'"
      :aria-label="isZh ? '清除制品模板' : 'Clear template'"
      @click="emit('clearTemplate')"
    >
      <span class="i-ph-x site-print-pill__icon" aria-hidden="true" />
    </button>
  </div>
</template>

<style scoped>
.site-print-checker {
  position: absolute;
  z-index: 0;
  pointer-events: none;
  background-color: var(--saier-color-checker-dark, #d4d4d8);
  background-image:
    linear-gradient(45deg, var(--saier-color-checker-light, #f4f4f5) 25%, transparent 25%),
    linear-gradient(-45deg, var(--saier-color-checker-light, #f4f4f5) 25%, transparent 25%),
    linear-gradient(45deg, transparent 75%, var(--saier-color-checker-light, #f4f4f5) 75%),
    linear-gradient(-45deg, transparent 75%, var(--saier-color-checker-light, #f4f4f5) 75%);
  background-position:
    0 0,
    0 8px,
    8px -8px,
    -8px 0;
  background-size: 16px 16px;
}

.site-print-overlay {
  position: absolute;
  z-index: 4;
  overflow: visible;
  pointer-events: none;
}

.site-print-pill {
  position: absolute;
  z-index: 12;
  left: 50%;
  bottom: 12px;
  transform: translateX(-50%);
  display: inline-flex;
  align-items: center;
  gap: 6px;
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: color-mix(in srgb, var(--saier-color-panel-raised) 88%, transparent);
  backdrop-filter: blur(8px);
  box-shadow: var(--saier-shadow-panel);
  color: var(--saier-color-text);
  font-size: 11px;
  padding: 4px 8px;
}

.site-print-pill__name {
  font-weight: 600;
  white-space: nowrap;
}

.site-print-pill__meta {
  color: var(--saier-color-text-subtle);
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.site-print-pill__btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-muted);
  cursor: pointer;
  font-size: 10px;
  line-height: 1;
  padding: 3px 8px;
  white-space: nowrap;
}

.site-print-pill__btn--3d {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
  color: var(--saier-color-accent, #2563eb);
  font-weight: 600;
}

.site-print-pill__btn--icon {
  width: 20px;
  height: 20px;
  padding: 0;
}

.site-print-pill__icon {
  display: inline-block;
  width: 11px;
  height: 11px;
}

.site-print-pill__btn.is-active {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
  color: var(--saier-color-text);
}
</style>
