<script setup lang="ts">
import type { Reference } from '../references'
import type { Design } from '../workshop'
import { specAllowsAlphaDieCut } from '@saier/print'
import { computed, onMounted, onUnmounted, shallowRef, useTemplateRef, watch } from 'vue'
import { drawEdgeDetail, drawPlate, productPlate, projectedHeight, referencePlate } from '../comparison'

const props = defineProps<{
  design: Design
  reference: Reference
  width: number
  height: number
  thickness: number
  label: string
  descriptionId: string
}>()
const angle = defineModel<number>('angle', { required: true })
const space = useTemplateRef('space')
const product = useTemplateRef('product')
const object = useTemplateRef('object')
const details = useTemplateRef<HTMLCanvasElement[]>('details')
const room = shallowRef({ width: 0, height: 0 })
const side = computed(() => angle.value === 90)
const gap = computed(() => Math.min(48, room.value.width * 0.07))
const silhouette = computed(() => projectedHeight(props.height, props.thickness, angle.value))
const referenceHeight = computed(() => projectedHeight(props.reference.height, props.reference.thickness, angle.value))
const scale = computed(() => Math.max(0, Math.min(
  (room.value.width - gap.value) / (props.width + props.reference.width),
  room.value.height / Math.max(silhouette.value, referenceHeight.value),
)))
const plate = computed(() => {
  const maxSide = Math.min(2560, Math.max(768, room.value.width * (window.devicePixelRatio || 1)))
  const factor = maxSide / Math.max(props.width, props.height)
  return productPlate(props.design, [props.width * factor, props.height * factor])
})
const comparisonObject = computed(() => referencePlate(props.reference))
let observer: ResizeObserver
let frame = 0
let drag: { id: number, y: number, angle: number } | null = null

function size(w: number, h: number) {
  return { width: `${w * scale.value}px`, height: `${h * scale.value}px` }
}

function draw(): void {
  if (!product.value || !object.value || !scale.value)
    return
  const { width, height, thickness, reference } = props
  const ratio = Math.min(Math.max(2, window.devicePixelRatio), 2560 / Math.max(room.value.width, room.value.height))
  const px = scale.value * ratio
  drawPlate(product.value, plate.value, height, thickness, angle.value, [width * px, silhouette.value * px])
  drawPlate(object.value, comparisonObject.value, reference.height, reference.thickness, angle.value, [reference.width * px, referenceHeight.value * px])
  if (side.value) {
    for (const detail of details.value ?? [])
      drawEdgeDetail(detail, detail.dataset.side === '0' ? plate.value : comparisonObject.value)
  }
}

function start(event: PointerEvent): void {
  if (drag || event.button !== 0)
    return
  space.value?.setPointerCapture(event.pointerId)
  drag = { id: event.pointerId, angle: angle.value, y: event.clientY }
}

function tilt(event: PointerEvent): void {
  if (drag?.id !== event.pointerId)
    return
  const delta = (drag.y - event.clientY) / Math.max(60, Math.min(240, room.value.height * 0.7))
  angle.value = Math.round(Math.max(0, Math.min(90, drag.angle + 90 * delta)))
}

function release(event: PointerEvent): void {
  if (drag?.id === event.pointerId)
    drag = null
}

watch([scale, angle, () => props.design, () => props.thickness, () => props.reference], () => {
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
  <div
    class="comparison-space" :class="{ profile: side }"
    @pointerdown="start" @pointermove="tilt" @pointerup="release" @pointercancel="release" @lostpointercapture="release"
  >
    <div ref="space" class="projection">
      <div class="comparison-pair" :style="{ gap: `${gap}px` }">
        <canvas
          ref="product" class="product" :class="{ framed: !angle && specAllowsAlphaDieCut(design.spec) && design.dieCut }"
          role="img" :aria-label="label" :style="size(width, silhouette)"
        />
        <canvas
          ref="object" class="reference-object" role="img" :aria-label="reference.name"
          :aria-describedby="descriptionId" :style="size(reference.width, referenceHeight)"
        />
      </div>
    </div>
    <div v-if="side" class="profile-detail">
      <span>侧边局部 · 同比例放大</span>
      <div class="sections">
        <div v-for="(item, i) in [thickness, reference.thickness]" :key="i">
          <span>{{ i ? reference.name : '制品' }} <b>{{ item }} mm</b></span>
          <div class="gauge" :style="{ '--portion': item / Math.max(thickness, reference.thickness) }">
            <canvas ref="details" :data-side="i" aria-hidden="true" />
          </div>
        </div>
      </div>
    </div>
  </div>
</template>

<style scoped>
.comparison-space,
.projection {
  display: grid;
  grid-template: 100% / 100%;
  min-height: 0;
  place-items: center;
}
.comparison-space {
  width: 93%;
  touch-action: none;
  cursor: ns-resize;
  user-select: none;
}
.projection {
  width: 100%;
  height: 100%;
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
.profile {
  grid-template-rows: minmax(0, 1fr) auto;
}
.profile-detail {
  width: min(100%, 510px);
  text-align: center;
  color: var(--saier-color-text-muted);
  font-size: var(--saier-font-size-caption);
  padding: 0 0 min(7cqh, 42px);
}
.sections {
  display: grid;
  grid-template-columns: 1fr 1fr;
  align-items: end;
  gap: 10%;
  padding: 12px 4%;
  color: var(--saier-color-text);
  border-bottom: 1px solid var(--saier-color-border-control);
}
.sections b {
  font-size: 15px;
}
.gauge {
  position: relative;
  margin: 10px 12px 0;
  height: calc(clamp(26px, 9cqh, 74px) * var(--portion));
}
.gauge canvas {
  display: block;
  width: 100%;
  height: 100%;
  mask-image: linear-gradient(to right, transparent, black 6% 94%, transparent);
}
.gauge::after {
  content: '';
  position: absolute;
  width: 9px;
  inset: 0 -11px 0 auto;
  border-block: 1px solid;
  color: var(--saier-color-text-muted);
  background: linear-gradient(currentColor, currentColor) center / 1px 100% no-repeat;
}
@container (max-height: 470px) {
  .profile-detail {
    padding-bottom: 0;
  }
  .sections {
    padding: 6px 0;
    gap: 6px;
  }
  .gauge {
    margin-top: 4px;
  }
}
@container (max-height: 340px) {
  .profile-detail {
    display: none;
  }
}
</style>
