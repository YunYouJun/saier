<script setup lang="ts">
import { printTemplateTotalWidthMm } from '@saier/print'
import { computed, reactive, shallowRef, useId } from 'vue'
import { references } from '../references'
import { useWorkshop } from '../workshop'
import ComparisonPair from './ComparisonPair.vue'

const reference = shallowRef<typeof references[number]>(references[0])
const ws = useWorkshop()
const id = useId()
const angle = shallowRef(0)
const views = [
  { label: '正面', angle: 0, icon: 'i-ph-circle' },
  { label: '斜视', angle: 60, icon: 'i-ph-cylinder' },
  { label: '侧面', angle: 90, icon: 'i-ph-rows' },
]
const thicknesses = reactive<Record<string, number>>({})
// Illustrative material only. Never use spine width, punch or slot dimensions as thickness.
const defaults = { badge: 3, acrylic: 3, paper: 0.4, book: 0.15 }
const thickness = computed(() => thicknesses[ws.spec.id] ?? defaults[ws.spec.category])
const example = computed(() => thicknesses[ws.spec.id] == null)
const width = computed(() => printTemplateTotalWidthMm({ ...ws.spec, bleed_mm: 0 }))
const height = computed(() => ws.spec.trim_height_mm)
const sizeLabel = computed(() => {
  const w = Number(width.value.toFixed(3))
  if (ws.spec.shape === 'circle')
    return `直径 ${w} mm`
  const acrylic = ws.spec.category === 'acrylic' && ws.design.dieCut
  const kind = ws.spec.spine_width_mm ? '展开' : acrylic ? '规格框' : '成品'
  return `${kind} ${w} × ${Number(height.value.toFixed(3))} mm`
})
const comparison = computed(() => {
  if (angle.value) {
    const name = reference.value.id === 'card' ? '卡片' : '硬币'
    const ratio = thickness.value / reference.value.thickness
    return `约为${name}厚度的 ${Number(ratio.toFixed(2))} 倍`
  }
  const tall = height.value > width.value
  const side = ws.spec.shape === 'circle' ? '' : tall ? '高' : '宽'
  const against = reference.value.id === 'card' ? (tall ? '卡高' : '卡宽') : '硬币直径'
  const ratio = tall ? height.value / reference.value.height : width.value / reference.value.width
  return `${side}约为${against}的 ${Number(ratio.toFixed(2))} 倍`
})

function updateThickness(event: Event): void {
  const el = event.target as HTMLInputElement
  const next = el.valueAsNumber
  if (Number.isFinite(next)) {
    thicknesses[ws.spec.id] = Number(Math.min(100, Math.max(0.01, next)).toFixed(3))
    if (!angle.value)
      angle.value = 60
  }
  el.value = String(thickness.value)
}
</script>

<template>
  <section class="size-comparison" aria-label="制品尺寸对比">
    <div class="comparison-controls">
      <div class="view-picker acrylic" role="group" aria-label="对比视角">
        <button
          v-for="item in views" :key="item.label" :aria-pressed="item.angle === 60 ? angle > 0 && angle < 90 : angle === item.angle"
          :title="`${item.label} ${item.angle}°`" @click="angle = item.angle"
        >
          <span :class="item.icon" />{{ item.label }}
        </button>
      </div>
      <label class="thickness">
        <span>{{ example ? '示例厚度' : '制品厚度' }}</span>
        <span class="number-box">
          <input
            :key="ws.spec.id" aria-label="制品厚度" type="number" inputmode="decimal" min="0.01" max="100"
            :value="thickness" step="any" :aria-describedby="id" @change="updateThickness"
            @keydown.enter="($event.target as HTMLInputElement).blur()"
            @keydown.esc="($event.target as HTMLInputElement).value = String(thickness)"
          >
          <span>mm</span>
        </span>
      </label>
    </div>
    <ComparisonPair
      v-model:angle="angle" :design="ws.design" :width="width" :height="height" :thickness="thickness"
      :reference="reference" :label="angle ? `制品厚度 ${thickness} mm` : sizeLabel" :description-id="id + reference.id"
    />
    <output class="comparison-summary">
      <strong>{{ angle ? `制品厚 ${thickness} mm` : sizeLabel }}</strong>
      <span>{{ comparison }}</span>
    </output>
    <div class="reference-picker acrylic" role="group" aria-label="尺寸参照物">
      <button
        v-for="item in references" :key="item.id" :aria-pressed="item.id === reference.id" :aria-label="item.name"
        :aria-describedby="id + item.id" @click="reference = item"
      >
        {{ item.name }}
        <small :id="id + item.id">
          {{ angle ? `厚约 ${item.thickness}` : item.id === 'card' ? `${item.width} × ${item.height}` : `Ø ${item.width}` }} mm
        </small>
      </button>
    </div>
    <small :id="id" class="comparison-note">
      {{ angle ? `${angle}° · ${example ? '可按实物厚度修改' : '自定厚度，仅用于对比'}` : '上下拖动看厚度 · 等比例示意 · 不会导出' }}
    </small>
  </section>
</template>

<style scoped>
.size-comparison {
  position: absolute;
  inset: var(--room-top) 0 clamp(12px, 2.2dvh, 26px);
  display: grid;
  grid-template-columns: minmax(0, 1fr);
  grid-template-rows: minmax(0, 1fr) auto auto auto;
  justify-items: center;
  gap: clamp(9px, 1.9cqh, 18px);
  padding-inline: 10px;
}
.comparison-controls,
.view-picker,
.thickness {
  display: flex;
  gap: 12px;
  align-items: center;
  font-size: 13px;
}
.comparison-controls {
  position: absolute;
  top: calc(-1 * var(--room-top));
  right: var(--gutter);
}
.view-picker {
  gap: 2px;
  border-radius: 12px;
  padding: 3px;
}
.view-picker button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 5px;
  padding-inline: 10px;
  min-height: 32px;
  white-space: nowrap;
}
.view-picker button[aria-pressed='true'] {
  color: var(--saier-color-selected-text);
  background: var(--saier-color-field);
  box-shadow: var(--saier-shadow-control);
  font-weight: 600;
}
.thickness {
  gap: 6px;
  color: var(--saier-color-text-muted);
  white-space: nowrap;
}
.thickness .number-box {
  color: var(--saier-color-text);
  height: 36px;
}
.thickness input {
  width: 60px;
  padding: 0 5px;
  font-size: 14px;
  text-align: center;
}
.thickness .number-box > span {
  padding-right: 8px;
}
.comparison-note {
  color: var(--saier-color-text-muted);
  font-size: var(--saier-font-size-caption);
}
.comparison-summary {
  display: flex;
  align-items: center;
  justify-content: center;
  flex-wrap: wrap;
  gap: 4px 14px;
  color: var(--saier-color-text-muted);
  margin-top: 10px;
}
.comparison-summary strong {
  color: var(--saier-color-text);
  font-weight: 600;
  font-size: 16px;
}
.reference-picker {
  display: grid;
  min-width: 0;
  grid-template-columns: 1fr 1fr 1.2fr;
  width: min(100%, 406px);
  padding: 4px;
  border-radius: 17px;
  gap: 3px;
}
.reference-picker button {
  display: grid;
  align-content: center;
  min-height: 54px;
  gap: 2px;
  white-space: nowrap;
  font-weight: 550;
  border-radius: 12px;
}
.reference-picker small {
  color: var(--saier-color-text-muted);
  font-size: var(--saier-font-size-caption);
  font-weight: 400;
}
.reference-picker button[aria-pressed='true'] {
  color: var(--saier-color-selected-text);
  background: var(--saier-color-active);
  box-shadow: inset 0 0 0 1px var(--saier-color-accent);
}
.reference-picker button[aria-pressed='true'] small {
  color: inherit;
}
@media (max-width: 960px) {
  .size-comparison {
    grid-template-rows: auto minmax(0, 1fr) auto auto auto;
  }
  .comparison-controls {
    position: static;
  }
  .thickness input {
    font-size: 16px;
  }
}
@container (max-width: 546px) {
  .view-picker button span {
    display: none;
  }
}
@container (max-width: 420px) {
  .comparison-summary {
    font-size: 13px;
    gap: 2px 10px;
  }
  .comparison-summary strong {
    font-size: 14px;
  }
  .reference-picker button {
    font-size: 13px;
  }
}
@container (max-width: 355px) {
  .size-comparison {
    padding-inline: 5px;
  }
  .comparison-controls {
    gap: 6px;
  }
  .view-picker button {
    padding-inline: 5px;
  }
  .thickness {
    font-size: 12px;
    gap: 4px;
  }
  .thickness input {
    width: 52px;
    padding-inline: 2px;
  }
  .reference-picker button {
    font-size: 12px;
  }
  .reference-picker small {
    font-size: 11px;
  }
}
@container (max-height: 380px) {
  .comparison-note {
    display: none;
  }
  .size-comparison {
    bottom: 6px;
    gap: 6px;
  }
  .reference-picker button {
    min-height: 44px;
    gap: 0;
  }
}
@container (max-width: 285px) {
  .view-picker button {
    padding-inline: 4px;
    font-size: 12px;
  }
  .thickness input {
    width: 46px;
    font-size: 14px;
  }
  .thickness .number-box > span {
    padding-right: 4px;
  }
  .reference-picker {
    gap: 1px;
    padding: 2px;
  }
  .comparison-summary {
    font-size: 12px;
    gap: 2px 5px;
  }
  .comparison-summary strong {
    font-size: 13px;
  }
}
@container (max-height: 298px) {
  .size-comparison {
    grid-template-rows: auto minmax(0, 1fr) auto auto;
    gap: 4px;
  }
  .comparison-summary {
    margin-top: 5px;
  }
  .comparison-controls {
    position: static;
  }
  .reference-picker button {
    min-height: 39px;
  }
}
</style>
