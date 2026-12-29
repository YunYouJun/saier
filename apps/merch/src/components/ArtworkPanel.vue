<script setup lang="ts">
import type { BleedFillMode } from '@saier/print'
import { printResolution, specAllowsAlphaDieCut } from '@saier/print'
import { computed } from 'vue'
import { useWorkshop } from '../workshop'
import MeasureField from './MeasureField.vue'

defineEmits<{ import: [] }>()
const ws = useWorkshop()
const density = computed(() => ws.artwork && printResolution(ws.spec, ws.artwork.size, ws.design.transform.scale))

const bleedModes: { id: BleedFillMode, label: string }[] = [
  { id: 'none', label: '关闭' },
  { id: 'mirror', label: '镜像' },
  { id: 'edge', label: '边缘' },
]
const showBleedFill = computed(() => ws.spec.bleed_mm > 0 && !ws.spec.transparent_background && !specAllowsAlphaDieCut(ws.spec))
const sliders = [
  { key: 'scale', label: '缩放', min: 1, max: 400, unit: '%' },
  { key: 'rotation', label: '旋转', min: -180, max: 180, unit: '°' },
] as const

function update(key: 'scale' | 'rotation', value: number, live = false): void {
  ws.transform(key === 'scale' ? { scale: value / 100 } : { rotation: value }, live)
}

function read(key: 'scale' | 'rotation'): number {
  const t = ws.design.transform
  return Math.round(key === 'scale' ? t.scale * 100 : t.rotation)
}
</script>

<template>
  <section class="properties image-panel">
    <div class="section-heading">
      <h2>图片调整</h2>
      <button class="icon-button" title="重置图片调整" aria-label="重置图片调整" @click="ws.fit('reset')">
        <span class="i-ph-arrow-counter-clockwise" />
      </button>
    </div>
    <div class="artwork-row">
      <img v-if="ws.artwork" :src="ws.artwork.thumb" alt="">
      <div class="artwork-info">
        <span :title="ws.artwork?.name">{{ ws.artwork?.name || '选择图片' }}</span>
        <small v-if="ws.artwork && density">
          {{ ws.artwork.size.join('×') }} px
          <span
            :class="{ low: density.issues.includes('upsampled') }"
            :title="`原图有效分辨率，输出目标为 ${density.targetDpi} DPI`"
          >{{ Math.round(density.effectivePpi) }} PPI</span>
        </small>
      </div>
      <button class="button small" @click="$emit('import')">
        <span class="i-ph-arrows-clockwise" />替换
      </button>
    </div>
    <div v-for="item in sliders" :key="item.key" class="slider-row">
      <span>{{ item.label }}</span>
      <input
        type="range" :aria-label="`图片${item.label}`"
        :min="item.min" :max="item.max" :value="read(item.key)"
        :style="{ '--progress': `${Math.min(100, Math.max(0, (read(item.key) - item.min) / (item.max - item.min) * 100))}%` }"
        @input="update(item.key, ($event.target as HTMLInputElement).valueAsNumber, true)"
        @change="ws.finish" @blur="ws.finish"
      >
      <MeasureField
        :label="item.label" :unit="item.unit" :min="item.min" :max="item.max" :value="read(item.key)"
        @change="update(item.key, $event)"
      />
    </div>
    <div class="fit-buttons">
      <button class="button small" aria-label="铺满" @click="ws.fit('cover')"><span class="i-ph-corners-out" />铺满</button>
      <button class="button small" @click="ws.fit('contain')"><span class="i-ph-square" />适应</button>
      <button class="button small" @click="ws.fit('center')"><span class="i-ph-crosshair" />居中</button>
    </div>
    <div v-if="showBleedFill" class="bleed-fill-row">
      <div class="bleed-fill-head">
        <span>自动补出血</span>
        <div class="segments bleed-fill-segments" role="group" aria-label="自动补出血">
          <button
            v-for="m in bleedModes" :key="m.id"
            :aria-pressed="ws.design.bleedFill === m.id"
            @click="ws.edit({ bleedFill: m.id })"
          >
            {{ m.label }}
          </button>
        </div>
      </div>
      <small v-if="ws.design.bleedFill !== 'none'" class="bleed-fill-hint">
        自动延展画面边缘填满红线出血区，无需放大裁切主体。
      </small>
    </div>
  </section>
</template>

<style scoped>
.artwork-info small span {
  display: inline-block;
  margin-left: 4px;
}
.low {
  color: var(--saier-color-caution);
}
.bleed-fill-row {
  margin-top: var(--gap);
  padding-top: var(--gap);
  border-top: 1px solid var(--saier-color-border);
  display: grid;
  gap: 6px;
}
.bleed-fill-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  font-size: 13px;
}
.bleed-fill-head > span {
  color: var(--saier-color-text-muted);
  font-weight: 500;
}
.bleed-fill-segments {
  display: flex;
  padding: 2px;
  border-radius: 9px;
  background: var(--saier-color-surface);
  border: 1px solid var(--saier-color-border);
}
.bleed-fill-segments button {
  padding: 3px 9px;
  font-size: 12px;
  border-radius: 7px;
  color: var(--saier-color-text-muted);
}
.bleed-fill-segments button[aria-pressed='true'] {
  background: var(--saier-color-active);
  color: var(--saier-color-selected-text);
  font-weight: 600;
}
.bleed-fill-hint {
  color: var(--saier-color-text-muted);
  font-size: 12px;
  line-height: 1.45;
}
</style>
