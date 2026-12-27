<script setup lang="ts">
import { printTemplateTotalWidthMm } from '@saier/print'
import { computed, onMounted, onUnmounted, shallowRef, useId, useTemplateRef, watch } from 'vue'
import { renderSheet } from '../render'
import { useWorkshop } from '../workshop'

// Nominal sizes in mm: PBOC Announcement [2019] No. 4 and ISO/IEC 7810 ID-1.
const references = [
  { id: 'yuan2019', name: '2019 版一元', width: 22.25, height: 22.25 },
  { id: 'yuan1999', name: '1999 版一元', width: 25, height: 25 },
  { id: 'card', name: '银行卡', width: 85.6, height: 53.98 },
] as const
const reference = shallowRef<typeof references[number]>(references[0])
const id = useId()
const ws = useWorkshop()
const space = useTemplateRef('space')
const product = useTemplateRef('product')
const room = shallowRef({ width: 0, height: 0 })
const width = computed(() => printTemplateTotalWidthMm({ ...ws.spec, bleed_mm: 0 }))
const height = computed(() => ws.spec.trim_height_mm)
const dieCut = computed(() => ws.spec.category === 'acrylic' && ws.design.dieCut)
const gap = computed(() => Math.min(48, room.value.width * 0.07))
// One common scale, independent of export DPI, canvas zoom, and device pixel ratio.
const scale = computed(() => Math.min(
  (room.value.width - gap.value) / (width.value + reference.value.width),
  room.value.height / Math.max(height.value, reference.value.height),
))
const label = computed(() => {
  const w = Number(width.value.toFixed(3))
  if (ws.spec.shape === 'circle')
    return `直径 ${w} mm`
  const kind = ws.spec.spine_width_mm ? '展开' : dieCut.value ? '规格框' : '成品'
  return `${kind} ${w} × ${Number(height.value.toFixed(3))} mm`
})
const comparison = computed(() => {
  const tall = height.value > width.value
  const side = ws.spec.shape === 'circle' ? '' : tall ? '高' : '宽'
  const against = reference.value.id === 'card' ? (tall ? '卡高' : '卡宽') : '硬币直径'
  const ratio = tall ? height.value / reference.value.height : width.value / reference.value.width
  return `${side}约为${against}的 ${Number(ratio.toFixed(2))} 倍`
})
let observer: ResizeObserver
let frame = 0

function size(w: number, h: number) {
  return { width: `${w * scale.value}px`, height: `${h * scale.value}px` }
}

function draw(): void {
  if (!product.value || !scale.value)
    return
  const dpr = Math.min(window.devicePixelRatio || 1, 2560 / (scale.value * Math.max(width.value, height.value)))
  const pixelsPerMm = scale.value * dpr
  renderSheet(product.value, ws.design, 'comparison', [width.value * pixelsPerMm, height.value * pixelsPerMm], dpr)
}

watch([scale, () => ws.design], () => {
  cancelAnimationFrame(frame)
  if (scale.value)
    frame = requestAnimationFrame(draw)
})
onMounted(() => {
  observer = new ResizeObserver(([entry]) => {
    if (entry)
      room.value = entry.contentRect
  })
  observer.observe(space.value!)
})
onUnmounted(() => {
  observer.disconnect()
  cancelAnimationFrame(frame)
})
</script>

<template>
  <section class="size-comparison" aria-label="制品尺寸对比">
    <div ref="space" class="comparison-space">
      <div class="comparison-pair" :style="{ gap: `${gap}px` }">
        <canvas ref="product" :class="{ framed: dieCut }" :aria-label="label" :style="size(width, height)" />
        <div
          role="img" class="reference-object" :class="reference.id === 'card' ? 'bank-card' : 'coin'"
          :aria-label="reference.name" :aria-describedby="id + reference.id" :style="size(reference.width, reference.height)"
        >
          <template v-if="reference.id === 'card'">
            <span>Saier</span>
            <span class="chip" />
            <span class="i-ph-contactless-payment" />
          </template>
          <span v-else>1<small>元</small></span>
        </div>
      </div>
    </div>
    <output class="comparison-summary">
      <strong>{{ label }}</strong>
      <span>{{ comparison }}</span>
    </output>
    <div class="reference-picker acrylic" role="group" aria-label="尺寸参照物">
      <button
        v-for="item in references" :key="item.id" :aria-pressed="item.id === reference.id" :aria-label="item.name"
        :aria-describedby="id + item.id" @click="reference = item"
      >
        {{ item.name }}
        <small :id="id + item.id">{{ item.id === 'card' ? `${item.width} × ${item.height}` : `Ø ${item.width}` }} mm</small>
      </button>
    </div>
    <small class="comparison-note">等比例示意 · 不含出血 · 参照物不会导出</small>
  </section>
</template>

<style scoped>
.size-comparison {
  position: absolute;
  inset: var(--room-top) 0 clamp(12px, 2.2dvh, 26px);
  display: grid;
  grid-template-rows: minmax(0, 1fr) auto auto;
  justify-items: center;
  gap: clamp(10px, 2.4cqh, 24px);
  padding-inline: 10px;
}
.comparison-space {
  display: grid;
  grid-template: 100% / 100%;
  width: 93%;
  min-height: 0;
  place-items: center;
}
.comparison-pair {
  display: flex;
  align-items: flex-end;
  position: relative;
}
.comparison-pair::after {
  content: '';
  position: absolute;
  inset: auto -3% -9px;
  height: 1px;
  background: linear-gradient(90deg, transparent, var(--saier-color-border-control) 10% 90%, transparent);
}
.comparison-pair > * {
  display: block;
  flex: none;
  filter: drop-shadow(0 2px 2px rgb(var(--saier-color-shade) / 13%))
    drop-shadow(0 8px 10px rgb(var(--saier-color-shade) / 13%));
}
.framed {
  outline: 1px dashed var(--saier-color-border-control);
}
.comparison-note {
  position: absolute;
  right: var(--gutter);
  top: calc(-1 * var(--room-top) + 10px);
  color: var(--saier-color-text-muted);
  font-size: var(--saier-font-size-caption);
}
@media (max-width: 960px) {
  .comparison-note {
    position: static;
    margin-top: -3px;
  }
}
@container (max-height: 380px) {
  .comparison-note {
    display: none;
  }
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
  .reference-picker button {
    font-size: 12px;
  }
  .reference-picker small {
    font-size: 11px;
  }
}
@container (max-height: 350px) {
  .size-comparison {
    bottom: 6px;
    gap: 6px;
  }
  .reference-picker button {
    min-height: 44px;
    gap: 0;
  }
}

/* Illustrative objects use their own materials, independent of the editor theme. */
.reference-object {
  container-type: size;
  position: relative;
  overflow: hidden;
  user-select: none;
}
@media (forced-colors: active) {
  .reference-object {
    forced-color-adjust: none;
    outline: 1px solid CanvasText;
  }
}
.coin {
  border-radius: 50%;
  background: conic-gradient(from 20deg, #fafbfb, #a4a8b0, #f9fafb, #adb1b7, #eef1f3, #8b9099, #fafbfb);
  box-shadow: inset 0 0 0 1px #757e8b, inset 0 -2px 2px #626974;
}
.coin::before,
.coin::after {
  content: '';
  position: absolute;
  border-radius: 50%;
}
.coin::before {
  inset: 4%;
  background: linear-gradient(135deg, #a7abb0 0%, #fbfbfc 35%, #c5c8ce 60%, #eeeff0 85%);
  box-shadow: inset 0 2px 4px #646b77, 0 1px 1px white;
}
.coin::after {
  inset: 9%;
  border: 1.2cqi dotted #868c9580;
}
.coin span {
  position: absolute;
  inset: 0;
  display: flex;
  align-items: baseline;
  justify-content: center;
  padding-top: 21%;
  color: #727986;
  font: 600 54cqi/1 Georgia, serif;
  text-shadow: 0 -0.6cqi 0 #565d67, 0 0.8cqi 0 white;
}
.coin small {
  font: 600 15cqi/1 var(--saier-font-ui);
}
.bank-card {
  background:
    radial-gradient(ellipse 80% 120% at 90% -35%, #94d4ff 5%, transparent 82%),
    repeating-radial-gradient(ellipse 90% 120% at 112% 135%, transparent 0 4%, #ffffff25 4.1% 4.4%),
    linear-gradient(115deg, #294776, #3363ad 56%, #635bbb);
  color: white;
  border-radius: 3.72% / 5.89%;
  box-shadow: inset 0 1px 1px #ffffff80, inset 0 -1px 1px #10163c40;
}
.bank-card span {
  position: absolute;
  top: 9%;
  left: 8%;
  font: 650 8cqi/1.2 ui-rounded, var(--saier-font-ui);
}
.bank-card .chip {
  top: 40%;
  width: 15%;
  height: 18%;
  background:
    linear-gradient(transparent 47%, #8c671d99 48% 52%, transparent 53%),
    linear-gradient(90deg, transparent 28%, #8c671d99 29% 31%, transparent 32% 68%, #8c671d99 69% 71%, transparent 72%),
    linear-gradient(120deg, #d6ae61, #fff2ce 46%, #d4a15b);
  border-radius: 16%;
}
.bank-card .i-ph-contactless-payment {
  left: 26%;
  top: 43%;
  font-size: 8cqi;
}
</style>
