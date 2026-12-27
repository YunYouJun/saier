<script setup lang="ts">
import type { AcrylicPrintMode, PrintCraftFinish, PrintMockup3DRenderer } from '@saier/print-web'
import { createPrintMockup3DRenderer, resolvePrintMockupPreset } from '@saier/print-web'
import { onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue'
import { renderSheet } from '../render'
import { useWorkshop } from '../workshop'

const emit = defineEmits<{ ready: [boolean] }>()
const ws = useWorkshop()
const canvas = useTemplateRef('preview')
const fail = ref(false)
const finish = ref<PrintCraftFinish>('glossy')
const printMode = ref<AcrylicPrintMode>('double_sided')
const proof = ref(false)
const finishes = { glossy: '亮膜', foil: '烫金', glitter: '双闪', holo: '镭射' }
const cameras = { 正面: [0, 0], 斜侧: [-0.45, 0.18], 侧面: [-1.24, 0.1], 背面: [Math.PI, 0] } as const
const angle = ref({ yaw: -0.45, pitch: 0.18 })
const texture = document.createElement('canvas')
const dark = matchMedia('(prefers-color-scheme: dark)')
let renderer: PrintMockup3DRenderer | null = null
let version = 0
let frame = 0
let resize: ResizeObserver | undefined
let pointer: { id: number, x: number, y: number } | null = null
let dirty = true

function render(): void {
  frame = 0
  const el = canvas.value
  const { spec, artwork } = ws
  if (!renderer || !el || !artwork || !el.clientWidth || !el.clientHeight)
    return
  if (dirty) {
    // The mesh restores the physical aspect ratio from normalized UVs.
    renderSheet(texture, ws.design, 'texture', [1024, 1024])
    version++
    dirty = false
  }
  renderer.resize(el.clientWidth, el.clientHeight, Math.min(window.devicePixelRatio, 2))
  renderer.render({
    preset: resolvePrintMockupPreset(spec),
    template: spec,
    ...angle.value,
    finish: finish.value,
    spineMm: spec.spine_width_mm ?? 0,
    softProof: proof.value,
    isDark: dark.matches,
    timeSec: 0,
    artworkSource: texture,
    artworkVersion: version,
    acrylicDieCut: ws.design.dieCut,
    acrylicMarginMm: spec.bleed_mm,
    acrylicPrintMode: printMode.value,
  })
  emit('ready', true)
}

function schedule(): void {
  cancelAnimationFrame(frame)
  frame = requestAnimationFrame(render)
}

function start(event: PointerEvent): void {
  if (pointer || event.button !== 0)
    return
  canvas.value?.setPointerCapture(event.pointerId)
  pointer = { id: event.pointerId, x: event.clientX, y: event.clientY }
}

function move(event: PointerEvent): void {
  if (pointer?.id !== event.pointerId)
    return
  angle.value = {
    yaw: angle.value.yaw + (event.clientX - pointer.x) * 0.012,
    pitch: Math.max(-1.4, Math.min(1.4, angle.value.pitch + (event.clientY - pointer.y) * 0.012)),
  }
  pointer.x = event.clientX
  pointer.y = event.clientY
}

function release(event: PointerEvent): void {
  if (pointer?.id === event.pointerId)
    pointer = null
}

function capture(): string | null {
  if (frame) {
    cancelAnimationFrame(frame)
    render()
  }
  return renderer?.capturePngDataUrl() ?? null
}

defineExpose({ capture })
watch([angle, finish, printMode, proof], schedule)
watch(() => ws.design, (next, prev) => {
  // Guide visibility and the trim mask never affect the texture.
  dirty ||= next.artwork !== prev.artwork || next.transform !== prev.transform
    || next.spec.id !== prev.spec.id || next.spec.trim_width_mm !== prev.spec.trim_width_mm
    || next.spec.trim_height_mm !== prev.spec.trim_height_mm || next.spec.dpi !== prev.spec.dpi
    || next.spec.spine_width_mm !== prev.spec.spine_width_mm || next.spec.bleed_mm !== prev.spec.bleed_mm
    || next.spec.transparent_background !== prev.spec.transparent_background
  schedule()
})
onMounted(() => {
  renderer = createPrintMockup3DRenderer(canvas.value!)
  if (!renderer) {
    fail.value = true
    return
  }
  resize = new ResizeObserver(schedule)
  resize.observe(canvas.value!)
  dark.addEventListener('change', schedule)
  schedule()
})
onBeforeUnmount(() => {
  emit('ready', false)
  dark.removeEventListener('change', schedule)
  cancelAnimationFrame(frame)
  resize?.disconnect()
  renderer?.dispose()
})
</script>

<template>
  <div v-if="fail" class="no-preview">
    <span class="i-ph-cube" />
    <h2>当前浏览器无法使用 WebGL2</h2>
    <p>仍可调整图片、查看参考线和导出平面文件。</p>
    <button class="button primary" @click="ws.mode = 'flat'">返回平面设计</button>
  </div>
  <template v-else>
    <canvas
      ref="preview" class="mockup" aria-label="3D 样机，拖动旋转"
      @pointerdown="start" @pointermove="move" @pointerup="release" @pointercancel="release" @lostpointercapture="release"
    />
    <div class="mockup-actions stage-footer">
      <div class="controls">
        <button
          v-for="([yaw, pitch], label) in cameras" :key="label"
          :aria-pressed="yaw === angle.yaw && pitch === angle.pitch"
          @click="angle = { yaw, pitch }"
        >
          {{ label }}
        </button>
      </div>
      <div class="controls">
        <select v-model="finish" aria-label="表面工艺">
          <option v-for="(label, id) in finishes" :key="id" :value="id">{{ label }}</option>
        </select>
        <select v-if="ws.spec.category === 'acrylic'" v-model="printMode" aria-label="印刷工艺">
          <option value="double_sided">双面夹层</option>
          <option value="white_back">白墨背印</option>
          <option value="translucent">全透</option>
        </select>
        <label><input v-model="proof" type="checkbox">模拟校色</label>
      </div>
    </div>
  </template>
</template>
