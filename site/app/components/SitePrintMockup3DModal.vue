<script setup lang="ts">
import type {
  PrintCraftFinish,
  PrintMockup3DRenderer,
  PrintPresetId,
  PrintTemplateSpec,
} from '@saier/core'
import {
  createPrintMockup3DRenderer,
  resolvePrintMockupPreset,
} from '@saier/core'
import { computed, nextTick, onBeforeUnmount, ref, watch } from 'vue'

const props = defineProps<{
  open: boolean
  template: PrintTemplateSpec | null
  softProofEnabled: boolean
  transparentBackground: boolean
  locale: 'zh' | 'en'
  isDark: boolean
  captureArtwork: () => Promise<HTMLCanvasElement | null>
}>()

const emit = defineEmits<{
  close: []
}>()

const isZh = computed(() => props.locale === 'zh')

const preset = ref<PrintPresetId>('badge_58_circle')
const finish = ref<PrintCraftFinish>('foil')
const spineMm = ref(8)
const softProof = ref(false)
const useDemoArtwork = ref(false)
const webglAvailable = ref(true)
const capturing = ref(false)
const isDragging = ref(false)
const errorMessage = ref('')

const canvasRef = ref<HTMLCanvasElement | null>(null)
const stageRef = ref<HTMLDivElement | null>(null)

let renderer: PrintMockup3DRenderer | null = null
let resizeObserver: ResizeObserver | null = null
let rafId: number | null = null
let capturedCanvas: HTMLCanvasElement | null = null
let artworkVersion = 0
let baseYaw = -0.34
let basePitch = 0.18
let lastDragX = 0
let lastDragY = 0
let autoPhase = 0
let lastTickMs = 0
let activePointerId: number | null = null
let reducedMotion = false

const presetItems = computed<Array<{ id: PrintPresetId, label: string }>>(() =>
  isZh.value
    ? [
        { id: 'badge_58_circle', label: '58mm 圆吧唧' },
        { id: 'badge_57x52_heart', label: '心形吧唧' },
        { id: 'book_b5_cover_spread', label: 'B5 封面书脊' },
        { id: 'acrylic_standee_15cm', label: '15cm 立牌' },
      ]
    : [
        { id: 'badge_58_circle', label: '58mm Round' },
        { id: 'badge_57x52_heart', label: 'Heart Badge' },
        { id: 'book_b5_cover_spread', label: 'B5 Cover' },
        { id: 'acrylic_standee_15cm', label: '15cm Standee' },
      ],
)

const finishItems = computed<Array<{ id: PrintCraftFinish, label: string }>>(() =>
  isZh.value
    ? [
        { id: 'glossy', label: '亮膜' },
        { id: 'foil', label: '烫金' },
        { id: 'glitter', label: '双闪细闪' },
        { id: 'holo', label: '镭射' },
      ]
    : [
        { id: 'glossy', label: 'Glossy' },
        { id: 'foil', label: 'Gold Foil' },
        { id: 'glitter', label: 'Glitter' },
        { id: 'holo', label: 'Holo' },
      ],
)

function disposeRenderer(): void {
  if (rafId !== null && typeof window !== 'undefined') {
    window.cancelAnimationFrame(rafId)
    rafId = null
  }
  resizeObserver?.disconnect()
  resizeObserver = null
  renderer?.dispose()
  renderer = null
}

function renderOnce(): void {
  const glCanvas = canvasRef.value
  if (!props.open || !renderer || !glCanvas)
    return
  const rect = glCanvas.getBoundingClientRect()
  const cssW = rect.width > 16 ? rect.width : 820
  const cssH = rect.height > 16 ? rect.height : 460
  const dpr = typeof window !== 'undefined' ? Math.min(window.devicePixelRatio || 1, 2) : 1
  renderer.resize(cssW, cssH, dpr)

  const yaw = isDragging.value || reducedMotion ? baseYaw : baseYaw + Math.sin(autoPhase) * 0.14
  const pitch = isDragging.value || reducedMotion ? basePitch : basePitch + Math.cos(autoPhase * 0.7) * 0.035

  renderer.render({
    preset: preset.value,
    finish: finish.value,
    yaw,
    pitch,
    spineMm: spineMm.value,
    softProof: softProof.value,
    isDark: props.isDark,
    timeSec: reducedMotion ? 0 : performance.now() * 0.001,
    artworkSource: useDemoArtwork.value ? null : capturedCanvas,
    artworkVersion,
  })
}

function scheduleLoop(): void {
  if (!props.open || rafId !== null || typeof window === 'undefined')
    return
  if (reducedMotion || !renderer)
    return
  rafId = window.requestAnimationFrame((now) => {
    rafId = null
    if (!props.open || !renderer)
      return
    const dt = Math.min(64, lastTickMs > 0 ? now - lastTickMs : 16)
    lastTickMs = now
    if (!isDragging.value)
      autoPhase += dt * 0.0011
    renderOnce()
    scheduleLoop()
  })
}

async function refreshArtwork(): Promise<void> {
  if (capturing.value)
    return
  capturing.value = true
  errorMessage.value = ''
  try {
    const next = await props.captureArtwork()
    if (next) {
      capturedCanvas = next
      useDemoArtwork.value = false
      artworkVersion += 1
    }
    else {
      errorMessage.value = isZh.value
        ? '当前画布暂无可提取图像，已切换为内置示例图。'
        : 'Could not extract canvas artwork; showing built-in demo.'
      useDemoArtwork.value = true
    }
  }
  catch {
    errorMessage.value = isZh.value
      ? '提取画布失败，已切换为内置示例图。'
      : 'Canvas capture failed; showing built-in demo.'
    useDemoArtwork.value = true
  }
  finally {
    capturing.value = false
    renderOnce()
  }
}

async function initSession(): Promise<void> {
  if (typeof window === 'undefined')
    return
  reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
  preset.value = resolvePrintMockupPreset(props.template)
  spineMm.value = Math.max(2, Math.min(20, props.template?.spine_width_mm ?? 8))
  softProof.value = props.softProofEnabled
  resetView()

  await nextTick()
  const canvas = canvasRef.value
  if (!canvas)
    return
  disposeRenderer()
  const created = createPrintMockup3DRenderer(canvas)
  if (!created) {
    webglAvailable.value = false
    return
  }
  webglAvailable.value = true
  renderer = created
  if (stageRef.value && 'ResizeObserver' in window) {
    resizeObserver = new ResizeObserver(() => renderOnce())
    resizeObserver.observe(stageRef.value)
  }
  await refreshArtwork()
  lastTickMs = performance.now()
  renderOnce()
  scheduleLoop()
}

function resetView(): void {
  baseYaw = preset.value === 'book_b5_cover_spread' ? -0.46 : -0.34
  basePitch = preset.value === 'acrylic_standee_15cm' ? 0.12 : 0.18
  autoPhase = 0
  renderOnce()
}

function exportPng(): void {
  const dataUrl = renderer?.capturePngDataUrl()
  if (!dataUrl)
    return
  const link = document.createElement('a')
  link.href = dataUrl
  link.download = `saier-3d-mockup-${preset.value}-${finish.value}.png`
  link.click()
}

function handlePointerDown(event: PointerEvent): void {
  if (activePointerId !== null && activePointerId !== event.pointerId)
    return
  activePointerId = event.pointerId
  isDragging.value = true
  lastDragX = event.clientX
  lastDragY = event.clientY
  canvasRef.value?.setPointerCapture?.(event.pointerId)
}

function handlePointerMove(event: PointerEvent): void {
  if (!isDragging.value || (activePointerId !== null && event.pointerId !== activePointerId))
    return
  const dx = event.clientX - lastDragX
  const dy = event.clientY - lastDragY
  lastDragX = event.clientX
  lastDragY = event.clientY
  baseYaw += dx * 0.011
  basePitch = Math.max(-0.95, Math.min(0.95, basePitch + dy * 0.009))
  renderOnce()
}

function handlePointerUp(event: PointerEvent): void {
  if (activePointerId !== null && event.pointerId !== activePointerId)
    return
  isDragging.value = false
  activePointerId = null
  lastTickMs = performance.now()
  try {
    if (canvasRef.value?.hasPointerCapture?.(event.pointerId))
      canvasRef.value.releasePointerCapture(event.pointerId)
  }
  catch {
    // Capture already released.
  }
  renderOnce()
  scheduleLoop()
}

watch(() => props.open, (isOpen) => {
  if (isOpen)
    void initSession()
  else
    disposeRenderer()
})

watch([preset, finish, spineMm, softProof, useDemoArtwork, () => props.isDark], () => {
  renderOnce()
})

onBeforeUnmount(() => {
  disposeRenderer()
})
</script>

<template>
  <Teleport to="body">
    <div
      v-if="open"
      class="site-mockup-backdrop"
      role="dialog"
      aria-modal="true"
      :aria-label="isZh ? '3D 实物样机预览' : '3D Print Mockup Preview'"
      @click.self="emit('close')"
    >
      <div class="site-mockup-dialog" :class="{ 'is-dark': isDark }">
        <header class="site-mockup-header">
          <div class="site-mockup-title">
            <span class="i-ph-cube-duotone" />
            <strong>{{ isZh ? '3D 实物样机预览' : '3D Print Mockup Preview' }}</strong>
            <span class="site-mockup-badge">WebGL2 PBR</span>
          </div>
          <div class="site-mockup-header-actions">
            <button type="button" class="site-mockup-btn" :disabled="capturing" @click="refreshArtwork">
              <span class="i-ph-arrows-clockwise" />
              {{ capturing ? (isZh ? '提取中…' : 'Syncing…') : (isZh ? '刷新画布' : 'Sync Canvas') }}
            </button>
            <button type="button" class="site-mockup-btn is-primary" :disabled="!webglAvailable" @click="exportPng">
              <span class="i-ph-download-simple" />
              {{ isZh ? '导出 PNG' : 'Export PNG' }}
            </button>
            <button
              type="button"
              class="site-mockup-close"
              :aria-label="isZh ? '关闭' : 'Close'"
              @click="emit('close')"
            >
              <span class="i-ph-x" />
            </button>
          </div>
        </header>

        <div class="site-mockup-toolbar">
          <div class="site-mockup-group">
            <button
              v-for="item in presetItems"
              :key="item.id"
              type="button"
              class="site-mockup-pill"
              :class="{ 'is-active': preset === item.id }"
              @click="preset = item.id; resetView()"
            >
              {{ item.label }}
            </button>
          </div>

          <div class="site-mockup-group">
            <button
              v-for="item in finishItems"
              :key="item.id"
              type="button"
              class="site-mockup-pill"
              :class="{ 'is-active': finish === item.id }"
              @click="finish = item.id"
            >
              {{ item.label }}
            </button>
          </div>

          <label v-if="preset === 'book_b5_cover_spread'" class="site-mockup-spine">
            <span>{{ isZh ? '书脊' : 'Spine' }} {{ spineMm }}mm</span>
            <input v-model.number="spineMm" type="range" min="2" max="20" step="0.5">
          </label>

          <div class="site-mockup-group">
            <button
              type="button"
              class="site-mockup-pill"
              :class="{ 'is-active': softProof }"
              @click="softProof = !softProof"
            >
              {{ isZh ? 'CMYK 校样' : 'CMYK Proof' }}
            </button>
            <button
              type="button"
              class="site-mockup-pill"
              :class="{ 'is-active': useDemoArtwork }"
              @click="useDemoArtwork = !useDemoArtwork"
            >
              {{ isZh ? '示例图' : 'Demo Art' }}
            </button>
            <button type="button" class="site-mockup-btn" @click="resetView">
              {{ isZh ? '重置视角' : 'Reset View' }}
            </button>
          </div>
        </div>

        <div ref="stageRef" class="site-mockup-stage">
          <canvas
            v-if="webglAvailable"
            ref="canvasRef"
            class="site-mockup-canvas"
            :class="{ 'is-dragging': isDragging }"
            @pointerdown="handlePointerDown"
            @pointermove="handlePointerMove"
            @pointerup="handlePointerUp"
            @pointercancel="handlePointerUp"
            @lostpointercapture="handlePointerUp"
          />
          <div v-else class="site-mockup-fallback">
            {{ isZh ? '当前浏览器不支持 WebGL2，无法渲染实时 3D 样机。' : 'WebGL2 is required for real-time 3D preview.' }}
          </div>

          <div class="site-mockup-hint">
            {{
              errorMessage
                || (isZh
                  ? '拖拽 360° 旋转查看金属卷边、凹凸烫金、双闪细闪与背面 3D 别针 · 与官网共用 @saier/core PBR 引擎'
                  : 'Drag 360° to inspect metallic rim, foil, glitter & safety pin · Shared @saier/core PBR engine')
            }}
          </div>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.site-mockup-backdrop {
  position: fixed;
  inset: 0;
  z-index: 90;
  display: grid;
  place-items: center;
  padding: 20px;
  background: rgb(15 23 42 / 56%);
  backdrop-filter: blur(8px);
}

.site-mockup-dialog {
  display: flex;
  width: min(1020px, 96vw);
  max-height: 92vh;
  flex-direction: column;
  border: 1px solid rgb(15 23 42 / 14%);
  border-radius: 16px;
  overflow: hidden;
  background: #ffffff;
  color: #0f172a;
  box-shadow: 0 28px 80px -24px rgb(0 0 0 / 48%);
}

.site-mockup-dialog.is-dark {
  background: #111827;
  color: #f1f5f9;
  border-color: rgb(148 163 184 / 24%);
}

.site-mockup-header {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 12px 16px;
  background: #f8fafc;
  border-bottom: 1px solid rgb(15 23 42 / 10%);
}

.site-mockup-dialog.is-dark .site-mockup-header {
  background: #0f172a;
  border-bottom-color: rgb(148 163 184 / 18%);
}

.site-mockup-title {
  display: flex;
  align-items: center;
  gap: 8px;
  font-size: 14px;
}

.site-mockup-badge {
  padding: 2px 8px;
  border-radius: 999px;
  background: rgb(37 99 235 / 12%);
  color: var(--saier-color-accent, #2563eb);
  font-size: 11px;
  font-weight: 600;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}

.site-mockup-header-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.site-mockup-toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 12px;
  padding: 10px 16px;
  border-bottom: 1px solid var(--saier-color-border, rgb(15 23 42 / 10%));
  background: var(--saier-color-bg-subtle, rgb(248 250 252 / 75%));
}

.site-mockup-dialog.is-dark .site-mockup-toolbar {
  background: rgb(15 23 42 / 72%);
}

.site-mockup-group {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.site-mockup-pill,
.site-mockup-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 4px 10px;
  border: 1px solid var(--saier-color-border, rgb(15 23 42 / 16%));
  border-radius: 7px;
  background: var(--saier-color-surface, #ffffff);
  color: var(--saier-color-text-muted, #475569);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
}

.site-mockup-dialog.is-dark .site-mockup-pill,
.site-mockup-dialog.is-dark .site-mockup-btn {
  background: #1e293b;
  color: #cbd5e1;
  border-color: rgb(148 163 184 / 24%);
}

.site-mockup-pill.is-active {
  border-color: var(--saier-color-accent, #2563eb);
  background: rgb(37 99 235 / 12%);
  color: var(--saier-color-accent, #2563eb);
}

.site-mockup-btn.is-primary {
  border-color: var(--saier-color-accent, #2563eb);
  background: var(--saier-color-accent, #2563eb);
  color: #ffffff;
}

.site-mockup-btn:disabled {
  opacity: 0.55;
  cursor: not-allowed;
}

.site-mockup-close {
  display: inline-grid;
  width: 28px;
  height: 28px;
  place-items: center;
  border: 1px solid transparent;
  border-radius: 7px;
  background: transparent;
  color: inherit;
  cursor: pointer;
}

.site-mockup-close:hover {
  background: rgb(148 163 184 / 18%);
}

.site-mockup-spine {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  font-size: 12px;
  white-space: nowrap;
}

.site-mockup-spine input[type='range'] {
  width: 96px;
  accent-color: var(--saier-color-accent, #2563eb);
}

.site-mockup-stage {
  position: relative;
  flex: 1 1 auto;
  min-height: 440px;
  height: min(56vh, 520px);
  background: #e2e8f0;
}

.site-mockup-dialog.is-dark .site-mockup-stage {
  background: #0b101b;
}

.site-mockup-canvas {
  display: block;
  width: 100%;
  height: 100%;
  cursor: grab;
  touch-action: none;
}

.site-mockup-canvas.is-dragging {
  cursor: grabbing;
}

.site-mockup-fallback {
  display: grid;
  height: 100%;
  place-items: center;
  padding: 24px;
  font-size: 13px;
  color: #475569;
}

.site-mockup-hint {
  position: absolute;
  left: 50%;
  bottom: 12px;
  transform: translateX(-50%);
  padding: 4px 12px;
  border: 1px solid rgb(15 23 42 / 12%);
  border-radius: 999px;
  background: rgb(255 255 255 / 84%);
  backdrop-filter: blur(12px);
  color: #0f172a;
  font-size: 11px;
  font-weight: 500;
  white-space: nowrap;
  pointer-events: none;
}

.site-mockup-dialog.is-dark .site-mockup-hint {
  background: rgb(15 23 42 / 78%);
  border-color: rgb(148 163 184 / 26%);
  color: #e2e8f0;
}
</style>
