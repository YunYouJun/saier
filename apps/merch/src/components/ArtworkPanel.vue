<script setup lang="ts">
import { useWorkshop } from '../workshop'
import MeasureField from './MeasureField.vue'

defineEmits<{ import: [] }>()
const ws = useWorkshop()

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
        <small v-if="ws.artwork">{{ ws.artwork.size[0] }} × {{ ws.artwork.size[1] }} px</small>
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
      <button class="button small" @click="ws.fit('cover')"><span class="i-ph-corners-out" />铺满</button>
      <button class="button small" @click="ws.fit('contain')"><span class="i-ph-square" />适应</button>
      <button class="button small" @click="ws.fit('center')"><span class="i-ph-crosshair" />居中</button>
    </div>
  </section>
</template>
