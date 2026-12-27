<script setup lang="ts">
import type { PrintGuideRole, PrintTemplateSpec } from '@saier/print'
import type { PainterViewportSnapshot } from 'saier'
import { buildPrintTemplateSvgData } from '@saier/print'
import { computed } from 'vue'

const props = defineProps<{
  template: PrintTemplateSpec | null
  viewport: PainterViewportSnapshot | undefined
  softProofEnabled: boolean
  transparentBackground: boolean
  locale: 'zh' | 'en'
  dieCutPath?: string | null
  dieCutEnabled?: boolean
}>()

const emit = defineEmits<{
  toggleGuides: []
  toggleMask: []
  toggleSoftProof: []
  toggleDieCut: []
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
    transform: `translate3d(${left}px, ${top}px, 0)`,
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

const activeDieCutPath = computed(() =>
  props.template?.category === 'acrylic' && props.dieCutEnabled && props.dieCutPath
    ? props.dieCutPath
    : null,
)

const effectiveMaskPath = computed(() => {
  if (!svgData.value || !props.viewport)
    return ''
  if (activeDieCutPath.value) {
    const w = props.viewport.documentWidth
    const h = props.viewport.documentHeight
    return `M 0 0 L ${w} 0 L ${w} ${h} L 0 ${h} Z ${activeDieCutPath.value}`
  }
  return svgData.value.maskPath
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
      :d="effectiveMaskPath"
      fill="rgba(12, 14, 18, 1)"
      :fill-opacity="Math.min(0.95, Math.max(0, template.mask_opacity))"
      fill-rule="evenodd"
    />
    <path
      v-if="activeDieCutPath"
      :d="activeDieCutPath"
      fill="rgba(56, 189, 248, 0.05)"
      stroke="rgba(226, 232, 240, 0.65)"
      stroke-width="3.2"
      vector-effect="non-scaling-stroke"
    />
    <path
      v-if="activeDieCutPath"
      :d="activeDieCutPath"
      fill="none"
      stroke="#ec4899"
      stroke-width="1.5"
      stroke-dasharray="6 3"
      vector-effect="non-scaling-stroke"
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
    <div class="site-print-pill__info">
      <span class="site-print-pill__name">{{ isZh ? template.name_zh : template.name_en }}</span>
      <span class="site-print-pill__meta">{{ Math.round(template.dpi) }} DPI</span>
    </div>

    <span class="site-print-pill__divider" aria-hidden="true" />

    <div class="site-print-pill__toggles">
      <button
        type="button"
        class="site-print-pill__seg"
        :class="{ 'is-active': template.visible }"
        :aria-pressed="template.visible"
        @click="emit('toggleGuides')"
      >
        {{ isZh ? '参考线' : 'Guides' }}
      </button>
      <button
        type="button"
        class="site-print-pill__seg"
        :class="{ 'is-active': template.show_trim_mask }"
        :aria-pressed="template.show_trim_mask"
        @click="emit('toggleMask')"
      >
        {{ isZh ? '遮罩' : 'Mask' }}
      </button>
      <button
        v-if="template.category === 'acrylic'"
        type="button"
        class="site-print-pill__seg"
        :class="{ 'is-active': dieCutEnabled }"
        :aria-pressed="Boolean(dieCutEnabled)"
        @click="emit('toggleDieCut')"
      >
        {{ isZh ? '刀模边' : 'Die-cut' }}
      </button>
      <button
        type="button"
        class="site-print-pill__seg"
        :class="{ 'is-active': softProofEnabled }"
        :aria-pressed="softProofEnabled"
        @click="emit('toggleSoftProof')"
      >
        {{ isZh ? 'CMYK 校样' : 'CMYK' }}
      </button>
    </div>

    <span class="site-print-pill__divider" aria-hidden="true" />

    <button
      type="button"
      class="site-print-pill__cta"
      @click="emit('open3dMockup')"
    >
      <span class="i-ph-cube-duotone site-print-pill__cta-icon" aria-hidden="true" />
      <span>{{ isZh ? '3D 实物' : '3D' }}</span>
    </button>
    <button
      type="button"
      class="site-print-pill__close"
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
  top: 0;
  left: 0;
  z-index: 0;
  pointer-events: none;
  will-change: transform;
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
  top: 0;
  left: 0;
  z-index: 4;
  overflow: visible;
  pointer-events: none;
  will-change: transform;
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
  max-width: calc(100% - 24px);
  overflow-x: auto;
  border: 1px solid var(--saier-color-border-strong, var(--saier-color-border));
  border-radius: 999px;
  background: color-mix(in srgb, var(--saier-color-panel-raised) 86%, transparent);
  backdrop-filter: blur(14px);
  box-shadow: var(--saier-shadow-menu, var(--saier-shadow-panel));
  color: var(--saier-color-text);
  font-size: 11px;
  padding: 4px 5px 4px 12px;
}

.site-print-pill__info {
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
  flex-shrink: 0;
}

.site-print-pill__name {
  font-size: 11.5px;
  font-weight: 600;
  white-space: nowrap;
}

.site-print-pill__meta {
  color: var(--saier-color-text-subtle);
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-size: 10px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.site-print-pill__divider {
  flex: 0 0 1px;
  width: 1px;
  height: 14px;
  background: var(--saier-color-border-strong, var(--saier-color-border));
}

.site-print-pill__toggles {
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 2px;
  border-radius: 999px;
  background: var(--saier-color-control-track, var(--saier-color-surface));
  flex-shrink: 0;
}

.site-print-pill__seg {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  height: 22px;
  padding: 0 9px;
  border: 0;
  border-radius: 999px;
  background: transparent;
  color: var(--saier-color-text-muted);
  cursor: pointer;
  font-size: 10.5px;
  font-weight: 500;
  line-height: 1;
  white-space: nowrap;
  transition: background-color 120ms ease, color 120ms ease, box-shadow 120ms ease;
}

.site-print-pill__seg:hover {
  color: var(--saier-color-text);
}

.site-print-pill__seg.is-active {
  background: var(--saier-color-panel-raised, #fff);
  color: var(--saier-color-text);
  box-shadow: var(--saier-shadow-control, 0 1px 2px rgb(0 0 0 / 18%));
}

:global(.dark) .site-print-pill__seg.is-active,
:global([data-saier-theme='dark']) .site-print-pill__seg.is-active {
  background: var(--saier-color-surface-strong);
}

.site-print-pill__cta {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 4px;
  height: 24px;
  padding: 0 10px;
  border: 0;
  border-radius: 999px;
  background: var(--saier-color-accent, #2563eb);
  color: var(--saier-color-on-accent, #fff);
  cursor: pointer;
  font-size: 10.5px;
  font-weight: 600;
  line-height: 1;
  white-space: nowrap;
  flex-shrink: 0;
  transition: filter 120ms ease;
}

.site-print-pill__cta:hover {
  filter: brightness(1.06);
}

.site-print-pill__cta-icon {
  display: inline-block;
  width: 12px;
  height: 12px;
}

.site-print-pill__close {
  display: inline-grid;
  width: 22px;
  height: 22px;
  place-items: center;
  flex-shrink: 0;
  border: 0;
  border-radius: 999px;
  background: transparent;
  color: var(--saier-color-text-muted);
  cursor: pointer;
  padding: 0;
  transition: background-color 120ms ease, color 120ms ease;
}

.site-print-pill__close:hover {
  background: var(--saier-color-surface-hover);
  color: var(--saier-color-text);
}

.site-print-pill__seg:focus-visible,
.site-print-pill__cta:focus-visible,
.site-print-pill__close:focus-visible {
  outline: 2px solid var(--saier-color-focus, rgb(96 165 250 / 72%));
  outline-offset: 2px;
}

.site-print-pill__icon {
  display: inline-block;
  width: 12px;
  height: 12px;
}

@media (prefers-reduced-motion: reduce) {
  .site-print-pill__seg,
  .site-print-pill__cta,
  .site-print-pill__close {
    transition: none;
  }
}
</style>
