<script setup lang="ts">
import type { Product } from '../showcase/product'
import { BUILTIN_PRINT_TEMPLATES } from '@saier/print'
import { nextTick, onMounted, onUnmounted, useTemplateRef, watch } from 'vue'
import { download } from '../output'
import { prepareProduct } from '../showcase/product'
import { drawPoster, drawSample, posterPng, showcaseContext } from '../showcase/render'
import { useShowcase } from '../showcase/settings'
import { useWorkshop } from '../workshop'

const props = defineProps<{ market: boolean, dark: boolean }>()
const studio = useShowcase()
const charm = BUILTIN_PRINT_TEMPLATES.find(item => item.spec.id === 'acrylic_keychain_6cm')!.spec
const ws = useWorkshop()
const canvas = useTemplateRef('canvas')
const saveButton = useTemplateRef('saveButton')
const { poster, styling } = studio
let cached: Product | undefined
let resize: ResizeObserver
let frame = 0
let drag: { x: number, yaw: number, id: number } | undefined

function release(): void {
  if (cached)
    cached.face.width = cached.face.height = 1
  if (cached?.mask)
    cached.mask.width = cached.mask.height = 1
  cached = undefined
}

function product(): Product {
  return cached ??= prepareProduct(ws.design, studio.mask)
}

function draw(): void {
  const target = canvas.value
  if (!target || !ws.artwork)
    return
  const { width, height } = target.getBoundingClientRect()
  if (!width || !height)
    return
  const ratio = Math.min(2.25, Math.max(1.5, window.devicePixelRatio), 2400 / Math.max(width, height))
  const w = Math.round(width * ratio)
  const h = Math.round(height * ratio)
  // Reuse the buffer during pointer moves. Only the workbench has a transparent backdrop.
  if (target.width !== w || target.height !== h) {
    target.width = w
    target.height = h
  }
  try {
    const g = showcaseContext(target)
    if (props.market) {
      drawPoster(g, product(), styling, ws.thickness, poster)
    }
    else {
      g.clearRect(0, 0, w, h)
      drawSample(g, product(), styling, ws.thickness, props.dark, studio.zoom)
    }
  }
  catch {
    ws.notice = '无法绘制当前预览，请尝试缩小图片。'
  }
}

function schedule(): void {
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(draw)
}

async function save(): Promise<void> {
  if (!props.market || ws.busy || studio.loadingMask || ws.exporting || !ws.artwork)
    return
  ws.exporting = true
  ws.notice = ''
  try {
    const name = `${ws.spec.id}-${poster.scene}-${poster.shape}.png`
    download(name, await posterPng(product(), styling, ws.thickness, poster))
  }
  catch (error) {
    ws.notice = error instanceof Error ? error.message : '展示图导出失败，请稍后重试。'
  }
  finally {
    ws.exporting = false
    await nextTick()
    saveButton.value?.focus({ preventScroll: true })
  }
}
defineExpose({ save })

function start(event: PointerEvent): void {
  if (!event.isPrimary || event.button !== 0)
    return
  drag = { x: event.clientX, id: event.pointerId, yaw: styling.yaw }
  canvas.value?.setPointerCapture(event.pointerId)
}

function turn(angle: number): void {
  styling.yaw = Math.max(-48, Math.min(48, Math.round(angle)))
}

function move(event: PointerEvent): void {
  if (drag?.id === event.pointerId)
    turn(drag.yaw + (event.clientX - drag.x) * 0.34)
}

watch([() => ws.design, () => studio.mask], () => {
  release()
  schedule()
}, { flush: 'sync' })
watch([styling, poster, () => ws.thickness, () => props.market, () => props.dark, () => studio.zoom], schedule)

onMounted(() => {
  resize = new ResizeObserver(schedule)
  resize.observe(canvas.value!)
})
onUnmounted(() => {
  resize.disconnect()
  cancelAnimationFrame(frame)
  release()
})
</script>

<template>
  <div class="showcase-frame" :class="{ poster: market, square: poster.shape === 'square' }">
    <canvas
      ref="canvas" tabindex="0" role="slider" aria-valuemin="-48" aria-valuemax="48"
      :aria-valuenow="styling.yaw" :aria-valuetext="`${styling.yaw}°`"
      :aria-label="`${ws.spec.name_zh}${market ? '展示图' : '实物预览'}，左右拖动查看反光`"
      @pointerdown="start" @pointermove="move" @lostpointercapture="drag = undefined"
      @keydown.left.prevent="turn(styling.yaw - 2)" @keydown.right.prevent="turn(styling.yaw + 2)"
      @keydown.home.prevent="turn(-48)" @keydown.end.prevent="turn(48)"
    />
  </div>
  <div v-if="market" class="stage-footer poster-save acrylic">
    <button v-if="poster.scene === 'bag' && !ws.spec.punch_hole_mm" class="charm-shortcut icon-button" @click="ws.select(charm)">
      <span class="i-ph-key" />换成挂件
    </button>
    <span v-else>{{ studio.size.join(' × ') }} px</span>
    <button ref="saveButton" class="button primary" :disabled="!ws.artwork || ws.exporting || ws.busy || studio.loadingMask" @click="save">
      <span class="i-ph-download-simple" />导出展示图
    </button>
  </div>
  <div v-else class="stage-footer zoom controls acrylic">
    <button class="icon-button" aria-label="缩小实物" :disabled="studio.zoom <= 50" @click="studio.zoom -= 25"><span class="i-ph-minus" /></button>
    <button class="zoom-value" title="重置实物视图" @click="studio.zoom = 100">{{ studio.zoom }}%</button>
    <button class="icon-button" aria-label="放大实物" :disabled="studio.zoom >= 200" @click="studio.zoom += 25"><span class="i-ph-plus" /></button>
    <span class="divider" />
    <button class="icon-button" aria-label="适合窗口" @click="studio.zoom = 100"><span class="i-ph-corners-out" /></button>
  </div>
  <span class="drag-hint"><span class="i-ph-arrows-horizontal" /> 左右拖动查看反光</span>
</template>

<style scoped>
.showcase-frame {
  position: absolute;
  inset: var(--room-top) 0 var(--room-bottom);
  container-type: size;
  display: grid;
  place-items: center;
}
canvas {
  touch-action: none;
  cursor: ew-resize;
  width: 100cqw;
  height: 100cqh;
}
canvas:active {
  cursor: grabbing;
}
.poster {
  margin-inline: 12px;
}
.poster canvas {
  width: min(100cqw, 75cqh);
  height: min(133.3333cqw, 100cqh);
  border-radius: 8px;
  box-shadow: 0 1px 3px #31243a20, 0 13px 42px -10px #44204e4d;
}
.square.poster canvas {
  width: min(100cqw, 100cqh);
  height: min(100cqw, 100cqh);
}
.zoom,
.poster-save {
  border-radius: 14px;
  padding: 4px;
}
.poster-save {
  gap: 15px;
  padding-left: 16px;
  font-size: 13px;
  color: var(--saier-color-text-muted);
}
.poster-save .button {
  min-height: 38px;
  font-size: 14px;
  font-weight: 600;
}
.drag-hint {
  display: flex;
  position: absolute;
  gap: 6px;
  align-items: center;
  color: var(--saier-color-text-muted);
  font-size: 12px;
  bottom: calc(2.2dvh + 13px);
  left: 22px;
}
@container (max-width: 650px) {
  .drag-hint {
    display: none;
  }
}
@container (max-height: 315px) or ((min-width: 715px) and (max-height: 445px)) {
  .poster {
    inset: var(--room-top) 132px 8px 0;
    margin-inline: 6px;
  }
  .poster-save {
    position: absolute;
    flex-direction: column;
    padding: 5px;
    gap: 5px;
    font-size: 12px;
    inset: calc(50% + 22px) 8px auto auto;
    translate: 0 -50%;
  }
  .poster-save .button {
    padding-inline: 9px;
  }
  .drag-hint {
    display: none;
  }
}
@container (min-width: 715px) and (max-height: 445px) {
  .poster {
    inset: 9px 214px;
  }
  .poster-save {
    right: 28px;
  }
}
@container (max-width: 312px) {
  .poster-save > span {
    display: none;
  }
  .poster-save {
    padding-left: 4px;
  }
}
</style>
