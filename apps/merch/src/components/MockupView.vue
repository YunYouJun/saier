<script setup lang="ts">
import type { AcrylicPrintMode, PrintCraftFinish, PrintMockup3DRenderer } from '@saier/print-web'
import type { VideoShape } from '../motion/model'
import type { Movie } from '../videoEncode'
import type { TurntablePreset, TurntableSpeed } from '../mockup3d/animation'
import { isDieCutSticker } from '@saier/print'
import { createPrintMockup3DRenderer, resolvePrintMockupPreset } from '@saier/print-web'
import { computed, onBeforeUnmount, onMounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import {
  sampleTurntablePose,
  shortestAngleDelta,
  turntableDuration,
  turntablePresets,
  turntableSpeeds,
  wrapAngle,
} from '../mockup3d/animation'
import { download, loadMockupVideoEncoder } from '../output'
import { renderSheet, sheetContour } from '../render'
import { useShowcase } from '../showcase/settings'
import { useWorkshop } from '../workshop'

const props = defineProps<{ dark: boolean }>()
const emit = defineEmits<{ ready: [boolean] }>()
const ws = useWorkshop()
const studio = useShowcase()
const canvas = useTemplateRef('preview')
const fail = ref(false)
const finish = ref<PrintCraftFinish>('glossy')
const printMode = ref<AcrylicPrintMode>('double_sided')
const proof = ref(false)
const finishes = { glossy: '亮膜', matte: '哑膜', foil: '烫金', glitter: '双闪', holo: '镭射' }
const cameras = { 正面: [0, 0], 斜侧: [-0.45, 0.18], 侧面: [-1.24, 0.1], 背面: [Math.PI, 0] } as const
const angle = { yaw: -0.45, pitch: 0.18 }
const targetCameraLabel = ref<keyof typeof cameras | null>('斜侧')

const preset = ref<TurntablePreset>('turntable')
const speed = ref<TurntableSpeed>('medium')
const autoPlaying = ref(false)
const exporting = ref(false)
const exportProgress = ref(0)
const saved = shallowRef<Movie>()
const canShare = computed(() => saved.value && typeof navigator.share === 'function' && navigator.canShare?.({ files: [saved.value.file] }))

// Cache the production loop across camera frames and freeze it with the video texture.
const contour = computed(() => isDieCutSticker(ws.spec) ? sheetContour(ws.design) ?? null : null)
const texture = document.createElement('canvas')
let renderer: PrintMockup3DRenderer | null = null
let version = 0
let frame = 0
let animFrame = 0
let lastAnimTime = 0
let resize: ResizeObserver | undefined
let pointer: { id: number, x: number, y: number, t: number } | null = null
let dirty = true
let timeSec = 0
let turntablePhase = 0
let anchorYaw = -0.45
let anchorPitch = 0.18
let yawVelocity = 0
let pitchVelocity = 0
let transition: {
  startYaw: number
  startPitch: number
  targetYaw: number
  targetPitch: number
  elapsed: number
  duration: number
} | null = null
let exportJob: AbortController | undefined

function prefersReducedMotion(): boolean {
  return typeof window !== 'undefined' && window.matchMedia?.('(prefers-reduced-motion: reduce)').matches
}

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
  renderer.render({
    preset: resolvePrintMockupPreset(spec),
    template: spec,
    contour: contour.value,
    thicknessMm: ws.thickness,
    ...angle,
    finish: finish.value,
    spineMm: spec.spine_width_mm ?? 0,
    softProof: proof.value,
    isDark: props.dark,
    timeSec,
    artworkSource: texture,
    artworkVersion: version,
    acrylicDieCut: ws.design.dieCut,
    acrylicMarginMm: spec.bleed_mm,
    acrylicPrintMode: printMode.value,
  })
  emit('ready', true)
}

function schedule(): void {
  if (!frame)
    frame = requestAnimationFrame(render)
}

function ensureAnimLoop(): void {
  if (!animFrame) {
    lastAnimTime = 0
    animFrame = requestAnimationFrame(stepAnim)
  }
}

function stopAnimLoop(): void {
  if (animFrame) {
    cancelAnimationFrame(animFrame)
    animFrame = 0
  }
  lastAnimTime = 0
}

function stepAnim(now: number): void {
  animFrame = 0
  const dt = lastAnimTime > 0 ? Math.min(0.1, Math.max(1 / 240, (now - lastAnimTime) / 1000)) : 1 / 60
  lastAnimTime = now
  let keepGoing = false

  if (transition) {
    transition.elapsed += dt
    const rawT = Math.min(1, transition.elapsed / transition.duration)
    const eased = 1 - (1 - rawT) ** 3
    const dYaw = shortestAngleDelta(transition.startYaw, transition.targetYaw)
    angle.yaw = wrapAngle(transition.startYaw + dYaw * eased)
    angle.pitch = transition.startPitch + (transition.targetPitch - transition.startPitch) * eased
    if (rawT >= 1)
      transition = null
    else
      keepGoing = true
  }
  else if (autoPlaying.value && !pointer) {
    const dur = turntableDuration(speed.value)
    turntablePhase = ((turntablePhase + dt / dur) % 1 + 1) % 1
    const pose = sampleTurntablePose(preset.value, turntablePhase, anchorYaw, anchorPitch, 1)
    angle.yaw = pose.yaw
    angle.pitch = pose.pitch
    timeSec = pose.shimmerTime
    keepGoing = true
  }
  else if (!pointer && (Math.abs(yawVelocity) > 0.025 || Math.abs(pitchVelocity) > 0.025)) {
    const decay = Math.exp(-dt * 7.5)
    const nextPitch = Math.max(-1.4, Math.min(1.4, angle.pitch + pitchVelocity * dt))
    angle.yaw = wrapAngle(angle.yaw + yawVelocity * dt)
    angle.pitch = nextPitch
    yawVelocity *= decay
    pitchVelocity *= decay
    if (Math.abs(nextPitch) >= 1.399)
      pitchVelocity = 0
    if (Math.abs(yawVelocity) > 0.025 || Math.abs(pitchVelocity) > 0.025)
      keepGoing = true
    else
      yawVelocity = pitchVelocity = 0
  }

  schedule()
  if (keepGoing)
    animFrame = requestAnimationFrame(stepAnim)
  else
    lastAnimTime = 0
}

function selectCamera(label: keyof typeof cameras): void {
  const [yaw, pitch] = cameras[label]
  targetCameraLabel.value = label
  autoPlaying.value = false
  yawVelocity = pitchVelocity = 0
  if (prefersReducedMotion()) {
    transition = null
    angle.yaw = yaw
    angle.pitch = pitch
    schedule()
    return
  }
  transition = {
    startYaw: angle.yaw,
    startPitch: angle.pitch,
    targetYaw: yaw,
    targetPitch: pitch,
    elapsed: 0,
    duration: 0.38,
  }
  ensureAnimLoop()
}

function toggleAutoPlay(): void {
  transition = null
  yawVelocity = pitchVelocity = 0
  if (!autoPlaying.value) {
    anchorYaw = angle.yaw
    anchorPitch = angle.pitch
    turntablePhase = 0
    targetCameraLabel.value = null
    autoPlaying.value = true
    ensureAnimLoop()
  }
  else {
    autoPlaying.value = false
  }
}

function onPresetChange(): void {
  saved.value = undefined
  if (autoPlaying.value) {
    anchorYaw = angle.yaw
    anchorPitch = angle.pitch
    turntablePhase = 0
    ensureAnimLoop()
  }
}

function onVideoShapeChange(event: Event): void {
  const target = event.target as HTMLSelectElement
  studio.videoShape = target.value as VideoShape
  saved.value = undefined
}

function start(event: PointerEvent): void {
  if (pointer || event.button !== 0)
    return
  transition = null
  yawVelocity = pitchVelocity = 0
  if (autoPlaying.value)
    autoPlaying.value = false
  targetCameraLabel.value = null
  canvas.value?.setPointerCapture(event.pointerId)
  pointer = { id: event.pointerId, x: event.clientX, y: event.clientY, t: event.timeStamp }
}

function move(event: PointerEvent): void {
  if (pointer?.id !== event.pointerId)
    return
  const dt = Math.max(1 / 240, Math.min(0.1, (event.timeStamp - pointer.t) / 1000))
  const dYaw = (event.clientX - pointer.x) * 0.012
  const dPitch = (event.clientY - pointer.y) * 0.012
  yawVelocity = yawVelocity * 0.45 + (dYaw / dt) * 0.55
  pitchVelocity = pitchVelocity * 0.45 + (dPitch / dt) * 0.55
  angle.yaw = wrapAngle(angle.yaw + dYaw)
  angle.pitch = Math.max(-1.4, Math.min(1.4, angle.pitch + dPitch))
  pointer.x = event.clientX
  pointer.y = event.clientY
  pointer.t = event.timeStamp
  schedule()
}

function release(event: PointerEvent): void {
  if (pointer?.id !== event.pointerId)
    return
  const stale = event.timeStamp - pointer.t > 80
  pointer = null
  if (stale || (Math.abs(yawVelocity) < 0.12 && Math.abs(pitchVelocity) < 0.12)) {
    yawVelocity = pitchVelocity = 0
  }
  else {
    yawVelocity = Math.max(-10, Math.min(10, yawVelocity))
    pitchVelocity = Math.max(-6, Math.min(6, pitchVelocity))
    ensureAnimLoop()
  }
}

function capture(): string | null {
  if (transition) {
    angle.yaw = transition.targetYaw
    angle.pitch = transition.targetPitch
    transition = null
  }
  if (frame)
    cancelAnimationFrame(frame)
  render()
  return renderer?.capturePngDataUrl() ?? null
}

function cancelExport(): void {
  exportJob?.abort()
}

async function saveVideo(): Promise<void> {
  if (exporting.value || !ws.artwork || !renderer)
    return
  const controller = new AbortController()
  exportJob = controller
  const { signal } = controller
  const wasPlaying = autoPlaying.value
  const frozenDesign = ws.design
  const frozenContour = contour.value
  const frozenThickness = ws.thickness
  const frozenPreset = preset.value
  const frozenSpeed = speed.value
  const frozenShape = studio.videoShape
  const frozenYaw = wasPlaying ? anchorYaw : angle.yaw
  const frozenPitch = wasPlaying ? anchorPitch : angle.pitch
  const frozenFinish = finish.value
  const frozenPrintMode = printMode.value
  const frozenProof = proof.value
  const frozenDark = props.dark
  const frozenDemo = studio.poster.demo
  autoPlaying.value = false
  exporting.value = true
  saved.value = undefined
  exportProgress.value = 0
  ws.exporting = true
  ws.notice = ''
  try {
    const { makeMockupMovie } = await loadMockupVideoEncoder()
    const result = await makeMockupMovie({
      design: frozenDesign,
      contour: frozenContour,
      thicknessMm: frozenThickness,
      preset: frozenPreset,
      speed: frozenSpeed,
      shape: frozenShape,
      anchorYaw: frozenYaw,
      anchorPitch: frozenPitch,
      finish: frozenFinish,
      printMode: frozenPrintMode,
      proof: frozenProof,
      dark: frozenDark,
      demo: frozenDemo,
    }, fraction => exportProgress.value = Math.floor(fraction * 100), signal)
    if (signal.aborted || ws.design.spec.id !== frozenDesign.spec.id)
      return
    saved.value = result
    download(result.file.name, result.file)
  }
  catch (error) {
    if (!signal.aborted)
      ws.notice = error instanceof Error ? error.message : '3D 视频导出失败，请稍后重试。'
  }
  finally {
    exportJob = undefined
    exporting.value = false
    ws.exporting = false
  }
}

async function share(): Promise<void> {
  if (!saved.value)
    return
  try {
    await navigator.share({ files: [saved.value.file] })
  }
  catch (error) {
    if (!(error instanceof DOMException && error.name === 'AbortError'))
      ws.notice = '当前浏览器无法直接分享，请保存视频后分享。'
  }
}

function syncSize(): void {
  const el = canvas.value
  if (!renderer || !el || !el.clientWidth || !el.clientHeight)
    return
  renderer.resize(el.clientWidth, el.clientHeight, Math.min(window.devicePixelRatio, 2))
  schedule()
}

defineExpose({ capture, saveVideo })
watch([finish, printMode, proof, () => props.dark], schedule)
watch([contour, () => ws.thickness], () => {
  saved.value = undefined
  schedule()
})
watch(() => ws.design, (next, prev) => {
  // Guide visibility and the trim mask never affect the texture.
  dirty ||= next.artwork !== prev.artwork || next.transform !== prev.transform
    || next.spec.id !== prev.spec.id || next.spec.trim_width_mm !== prev.spec.trim_width_mm
    || next.spec.trim_height_mm !== prev.spec.trim_height_mm || next.spec.dpi !== prev.spec.dpi
    || next.spec.spine_width_mm !== prev.spec.spine_width_mm || next.spec.bleed_mm !== prev.spec.bleed_mm
    || next.spec.transparent_background !== prev.spec.transparent_background
    || next.spec.cut_policy !== prev.spec.cut_policy || next.dieCut !== prev.dieCut
  saved.value = undefined
  schedule()
})
onMounted(() => {
  renderer = createPrintMockup3DRenderer(canvas.value!)
  if (!renderer) {
    fail.value = true
    return
  }
  resize = new ResizeObserver(syncSize)
  resize.observe(canvas.value!)
  syncSize()
})
onBeforeUnmount(() => {
  emit('ready', false)
  cancelExport()
  stopAnimLoop()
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
      @dblclick="selectCamera('斜侧')"
    />
    <div v-if="saved" class="mockup-saved acrylic" role="status">
      <span><span class="i-ph-check-circle-fill" />已生成 {{ saved.file.type === 'video/mp4' ? 'MP4' : 'WebM' }}</span>
      <button @click="download(saved.file.name, saved.file)">再次保存</button>
      <button v-if="canShare" @click="share">分享</button>
      <button class="icon-button" aria-label="关闭视频提示" @click="saved = undefined">
        <span class="i-ph-x" />
      </button>
    </div>
    <div class="mockup-actions stage-footer">
      <div class="controls acrylic" role="group" aria-label="样机视角">
        <button
          v-for="(_, label) in cameras" :key="label"
          :aria-pressed="!autoPlaying && targetCameraLabel === label"
          @click="selectCamera(label)"
        >
          {{ label }}
        </button>
      </div>
      <div class="controls acrylic" role="group" aria-label="自动旋转">
        <button
          :aria-pressed="autoPlaying"
          :aria-label="autoPlaying ? '暂停自动旋转' : '自动旋转'"
          @click="toggleAutoPlay"
        >
          <span :class="autoPlaying ? 'i-ph-pause' : 'i-ph-play'" />
          <span>{{ autoPlaying ? '暂停' : '旋转' }}</span>
        </button>
        <select v-model="preset" aria-label="动画预设" @change="onPresetChange">
          <option v-for="item in turntablePresets" :key="item.id" :value="item.id">{{ item.label }}</option>
        </select>
        <select v-model="speed" aria-label="旋转速度" @change="saved = undefined">
          <option v-for="item in turntableSpeeds" :key="item.id" :value="item.id">{{ item.label }}</option>
        </select>
        <select :value="studio.videoShape" aria-label="视频画幅" @change="onVideoShapeChange">
          <option value="portrait">3:4 竖版</option>
          <option value="square">1:1 方图</option>
          <option value="story">9:16 全屏</option>
        </select>
        <template v-if="exporting">
          <span class="mockup-progress" role="status">{{ exportProgress }}%</span>
          <button aria-label="取消导出" @click="cancelExport">取消</button>
        </template>
        <button v-else aria-label="导出 3D 展示视频" :disabled="ws.exporting || !ws.artwork" @click="saveVideo">
          <span class="i-ph-film-strip" />
          <span>导出 MP4</span>
        </button>
      </div>
      <div class="controls acrylic" role="group" aria-label="样机工艺">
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
