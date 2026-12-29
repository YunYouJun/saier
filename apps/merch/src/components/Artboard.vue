<script setup lang="ts">
import type { PrintArtworkTransform } from '@saier/print'
import { computed, onMounted, onUnmounted, ref, useTemplateRef, watch } from 'vue'
import { renderSheet } from '../render'
import { useWorkshop } from '../workshop'

type Point = { x: number, y: number }

const ws = useWorkshop()
const viewport = useTemplateRef('viewport')
const canvas = useTemplateRef('canvas')
const available = ref([1, 1])
const pan = ref({ x: 0, y: 0 })
const panning = ref(false)
const bounds = computed(() => {
  const [w, h] = ws.pixels
  const scale = Math.min(available.value[0]! / w, available.value[1]! / h) * ws.zoom
  return { width: Math.max(1, w * scale), height: Math.max(1, h * scale) }
})
let resize: ResizeObserver
let frame = 0

function draw(): void {
  if (!canvas.value)
    return
  const { width: w, height: h } = bounds.value
  const ratio = Math.min(window.devicePixelRatio || 1, 2560 / Math.max(w, h))
  renderSheet(canvas.value, ws.design, 'preview', [w * ratio, h * ratio], ratio, ws.interacting)
}

function schedule(): void {
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(draw)
}

function fitViewport(): void {
  pan.value = { x: 0, y: 0 }
  ws.zoom = 1
}

function zoom(delta: number): void {
  ws.zoom = Math.max(0.25, Math.min(4, Math.round((ws.zoom + delta) * 100) / 100))
  if (ws.zoom <= 1)
    pan.value = { x: 0, y: 0 }
}

const pointers = new Map<number, Point>()
let gesture: { anchor: Point, start: PrintArtworkTransform, span: number, pan: Point } | undefined

function touch(): { center: Point, span: number } {
  const [a, b] = [...pointers.values()]
  if (!b)
    return { center: a!, span: 0 }
  return {
    center: { x: (a!.x + b.x) / 2, y: (a!.y + b.y) / 2 },
    span: Math.max(1, Math.hypot(a!.x - b.x, a!.y - b.y)),
  }
}

function begin(): void {
  const { center, span } = touch()
  gesture = { anchor: center, span, start: ws.design.transform, pan: pan.value }
}

function down(e: PointerEvent): void {
  if (pointers.size >= 2 || ![0, 1].includes(e.button))
    return
  e.preventDefault()
  const layer = e.currentTarget as HTMLElement
  layer.focus({ preventScroll: true })
  layer.setPointerCapture(e.pointerId)
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY })
  panning.value = pointers.size === 1 && (e.shiftKey || e.button === 1 || e.target !== canvas.value)
  begin()
}

function move(e: PointerEvent): void {
  if (!pointers.has(e.pointerId) || !gesture || !canvas.value)
    return
  pointers.set(e.pointerId, { x: e.clientX, y: e.clientY })
  const { center, span } = touch()
  const { anchor, start } = gesture
  const dx = center.x - anchor.x
  const dy = center.y - anchor.y
  const { width, height } = bounds.value
  if (panning.value) {
    pan.value = {
      x: Math.max(-width / 2, Math.min(width / 2, gesture.pan.x + dx)),
      y: Math.max(-height / 2, Math.min(height / 2, gesture.pan.y + dy)),
    }
    return
  }
  const scale = gesture.span ? Math.max(0.01, Math.min(4, start.scale * span / gesture.span)) : start.scale
  const factor = scale / start.scale
  const rect = canvas.value.getBoundingClientRect()
  const pivotX = (anchor.x - rect.left) / width - 0.5
  const pivotY = (anchor.y - rect.top) / height - 0.5
  ws.transform({
    offsetX: pivotX + (start.offsetX - pivotX) * factor + dx / width,
    offsetY: pivotY + (start.offsetY - pivotY) * factor + dy / height,
    scale,
  }, true)
}

function up(e: PointerEvent): void {
  if (!pointers.delete(e.pointerId))
    return
  if (pointers.size)
    begin()
  else {
    gesture = undefined
    panning.value = false
    ws.finish()
  }
}

function nudge(e: KeyboardEvent): void {
  const delta: Record<string, [number, number]> = { ArrowLeft: [-1, 0], ArrowRight: [1, 0], ArrowUp: [0, -1], ArrowDown: [0, 1] }
  const vector = delta[e.key]
  if (!vector)
    return
  e.preventDefault()
  const step = e.shiftKey ? 10 : 1
  const t = ws.design.transform
  ws.transform({ offsetX: t.offsetX + vector[0] * step / ws.pixels[0], offsetY: t.offsetY + vector[1] * step / ws.pixels[1] })
}

watch([bounds, () => ws.design, () => ws.interacting], schedule)
watch([() => ws.spec.id, () => ws.artwork], fitViewport)
onMounted(() => {
  resize = new ResizeObserver(([entry]) => {
    if (entry)
      available.value = [Math.max(1, entry.contentRect.width), Math.max(1, entry.contentRect.height)]
  })
  resize.observe(viewport.value!)
})
onUnmounted(() => {
  resize.disconnect()
  cancelAnimationFrame(frame)
  ws.finish()
})
</script>

<template>
  <div
    ref="viewport" class="viewport" tabindex="0" aria-label="图片位置，可拖动或使用方向键微调"
    :class="{ panning }"
    @pointerdown="down" @pointermove="move" @lostpointercapture="up"
    @pointerup="up" @pointercancel="up" @keydown="nudge" @dblclick="fitViewport"
    @wheel.prevent="zoom($event.deltaY > 0 ? -0.1 : 0.1)"
  >
    <canvas
      ref="canvas" :aria-label="`${ws.spec.name_zh} 平面设计`"
      :style="{ width: `${bounds.width}px`, height: `${bounds.height}px`, translate: `${pan.x}px ${pan.y}px` }"
    />
  </div>
  <div class="stage-footer view-tools acrylic">
    <div class="zoom controls">
      <button class="icon-button" aria-label="缩小画布" :disabled="ws.zoom <= 0.25" @click="zoom(-0.25)"><span class="i-ph-minus" /></button>
      <button class="zoom-value" title="重置视图" @click="fitViewport">{{ Math.round(ws.zoom * 100) }}%</button>
      <button class="icon-button" aria-label="放大画布" :disabled="ws.zoom >= 4" @click="zoom(0.25)"><span class="i-ph-plus" /></button>
      <span class="divider" />
      <button class="icon-button" aria-label="适合窗口" title="适合窗口" @click="fitViewport"><span class="i-ph-corners-out" /></button>
    </div>
    <output class="dimensions">
      <span>{{ ws.pixels[0] }} × {{ ws.pixels[1] }} px</span>
      <span aria-hidden="true">·</span>
      <span>{{ ws.spec.dpi }} DPI</span>
    </output>
  </div>
</template>
