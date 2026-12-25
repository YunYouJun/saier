<script setup lang="ts">
import type {
  AcrylicPrintMode,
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

type CameraPresetId = 'front' | 'hero' | 'side' | 'back'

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
const acrylicDieCut = ref(true)
const acrylicMarginMm = ref(3.5)
const acrylicPrintMode = ref<AcrylicPrintMode>('double_sided')
const acrylicGlare = ref(true)
const softProof = ref(false)
const useDemoArtwork = ref(false)
const activeCameraPreset = ref<CameraPresetId | null>('hero')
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
let targetYaw: number | null = null
let targetPitch: number | null = null
let lastDragX = 0
let lastDragY = 0
let autoPhase = 0
let lastTickMs = 0
let activePointerId: number | null = null
let reducedMotion = false
let keydownBound = false

const presetItems = computed<Array<{ id: PrintPresetId, label: string, icon: string }>>(() =>
  isZh.value
    ? [
        { id: 'badge_58_circle', label: '58mm 圆吧唧', icon: 'i-ph-circle' },
        { id: 'badge_57x52_heart', label: '心形吧唧', icon: 'i-ph-heart' },
        { id: 'book_b5_cover_spread', label: 'B5 封面书脊', icon: 'i-ph-book-open' },
        { id: 'acrylic_standee_15cm', label: '15cm 立牌', icon: 'i-ph-cube-duotone' },
      ]
    : [
        { id: 'badge_58_circle', label: '58mm Round', icon: 'i-ph-circle' },
        { id: 'badge_57x52_heart', label: 'Heart Badge', icon: 'i-ph-heart' },
        { id: 'book_b5_cover_spread', label: 'B5 Cover', icon: 'i-ph-book-open' },
        { id: 'acrylic_standee_15cm', label: '15cm Standee', icon: 'i-ph-cube-duotone' },
      ],
)

const finishItems = computed<Array<{ id: PrintCraftFinish, label: string, title: string }>>(() =>
  isZh.value
    ? [
        { id: 'glossy', label: '亮膜', title: '高亮覆膜' },
        { id: 'foil', label: '烫金', title: '凹凸烫金' },
        { id: 'glitter', label: '双闪', title: '双闪细闪' },
        { id: 'holo', label: '镭射', title: '全息镭射' },
      ]
    : [
        { id: 'glossy', label: 'Glossy', title: 'Glossy film' },
        { id: 'foil', label: 'Foil', title: 'Gold foil' },
        { id: 'glitter', label: 'Glitter', title: 'Fine glitter' },
        { id: 'holo', label: 'Holo', title: 'Holographic' },
      ],
)

const printModeItems = computed<Array<{ id: AcrylicPrintMode, label: string, title: string }>>(() =>
  isZh.value
    ? [
        { id: 'double_sided', label: '双面夹层', title: '双面镜像夹层印刷' },
        { id: 'white_back', label: '白墨背印', title: '背面哑光白墨打底' },
        { id: 'translucent', label: '全透', title: '无白墨全透彩印' },
      ]
    : [
        { id: 'double_sided', label: 'Double', title: 'Double-sided sandwich print' },
        { id: 'white_back', label: 'White', title: 'Matte white ink backing' },
        { id: 'translucent', label: 'Clear', title: 'Translucent ink (no white)' },
      ],
)

const cameraPresetItems = computed<Array<{ id: CameraPresetId, label: string }>>(() =>
  isZh.value
    ? [
        { id: 'front', label: '正面' },
        { id: 'hero', label: '3/4' },
        { id: 'side', label: '侧厚' },
        { id: 'back', label: '背面' },
      ]
    : [
        { id: 'front', label: 'Front' },
        { id: 'hero', label: '3/4' },
        { id: 'side', label: 'Edge' },
        { id: 'back', label: 'Back' },
      ],
)

const acrylicMarginPct = computed(() => `${((acrylicMarginMm.value - 2) / 6) * 100}%`)
const spinePct = computed(() => `${((spineMm.value - 2) / 18) * 100}%`)

function resolveCameraPose(id: CameraPresetId): { yaw: number, pitch: number } {
  if (id === 'front')
    return { yaw: 0, pitch: 0.08 }
  if (id === 'side')
    return { yaw: -1.04, pitch: 0.12 }
  if (id === 'back')
    return { yaw: preset.value === 'acrylic_standee_15cm' ? 2.7 : 2.8, pitch: 0.14 }
  return {
    yaw: preset.value === 'book_b5_cover_spread'
      ? -0.46
      : (preset.value === 'acrylic_standee_15cm' ? -0.44 : -0.34),
    pitch: preset.value === 'acrylic_standee_15cm' ? 0.14 : 0.18,
  }
}

function setCameraView(id: CameraPresetId, instant = false): void {
  const pose = resolveCameraPose(id)
  activeCameraPreset.value = id
  autoPhase = 0
  if (instant || reducedMotion) {
    baseYaw = pose.yaw
    basePitch = pose.pitch
    targetYaw = null
    targetPitch = null
    renderOnce()
    return
  }
  targetYaw = pose.yaw
  targetPitch = pose.pitch
  renderOnce()
  scheduleLoop()
}

function handleKeydown(event: KeyboardEvent): void {
  if (event.key === 'Escape' && props.open) {
    event.preventDefault()
    emit('close')
  }
}

function bindEscapeListener(active: boolean): void {
  if (typeof window === 'undefined')
    return
  if (active && !keydownBound) {
    window.addEventListener('keydown', handleKeydown)
    keydownBound = true
  }
  else if (!active && keydownBound) {
    window.removeEventListener('keydown', handleKeydown)
    keydownBound = false
  }
}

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
  const cssW = rect.width > 16 ? rect.width : 720
  const cssH = rect.height > 16 ? rect.height : 520
  const dpr = typeof window !== 'undefined' ? Math.min(window.devicePixelRatio || 1, 2) : 1
  renderer.resize(cssW, cssH, dpr)

  const settling = targetYaw !== null || targetPitch !== null
  const yaw = isDragging.value || reducedMotion || settling ? baseYaw : baseYaw + Math.sin(autoPhase) * 0.08
  const pitch = isDragging.value || reducedMotion || settling ? basePitch : basePitch + Math.cos(autoPhase * 0.7) * 0.02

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
    acrylicDieCut: acrylicDieCut.value,
    acrylicMarginMm: acrylicMarginMm.value,
    acrylicPrintMode: acrylicPrintMode.value,
    acrylicGlare: acrylicGlare.value,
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
    if (!isDragging.value) {
      if (targetYaw !== null && targetPitch !== null) {
        const factor = 1 - Math.exp(-dt * 0.014)
        baseYaw += (targetYaw - baseYaw) * factor
        basePitch += (targetPitch - basePitch) * factor
        if (Math.abs(targetYaw - baseYaw) < 0.002 && Math.abs(targetPitch - basePitch) < 0.002) {
          baseYaw = targetYaw
          basePitch = targetPitch
          targetYaw = null
          targetPitch = null
        }
      }
      else {
        autoPhase += dt * 0.001
      }
    }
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
  setCameraView('hero', true)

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
  setCameraView('hero')
}

function selectPreset(id: PrintPresetId): void {
  preset.value = id
  setCameraView('hero', true)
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
  targetYaw = null
  targetPitch = null
  activeCameraPreset.value = null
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
  bindEscapeListener(isOpen)
  if (isOpen)
    void initSession()
  else
    disposeRenderer()
})

watch([preset, finish, spineMm, acrylicDieCut, acrylicMarginMm, acrylicPrintMode, acrylicGlare, softProof, useDemoArtwork, () => props.isDark], () => {
  renderOnce()
})

onBeforeUnmount(() => {
  bindEscapeListener(false)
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
            <span class="i-ph-cube-duotone site-mockup-title-icon" />
            <strong>{{ isZh ? '3D 实物样机预览' : '3D Print Mockup' }}</strong>
            <span class="site-mockup-tag">WebGL2 · PBR</span>
          </div>
          <div class="site-mockup-header-actions">
            <button type="button" class="site-mockup-btn" :disabled="capturing" @click="refreshArtwork">
              <span class="i-ph-arrows-clockwise" :class="{ 'is-spinning': capturing }" />
              <span>{{ capturing ? (isZh ? '提取中…' : 'Syncing…') : (isZh ? '刷新画布' : 'Sync Canvas') }}</span>
            </button>
            <button type="button" class="site-mockup-btn is-primary" :disabled="!webglAvailable" @click="exportPng">
              <span class="i-ph-download-simple" />
              <span>{{ isZh ? '导出 PNG' : 'Export PNG' }}</span>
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

        <div class="site-mockup-body">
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

            <div
              v-if="errorMessage || useDemoArtwork"
              class="site-mockup-status-chip"
              :class="{ 'is-warning': Boolean(errorMessage) }"
            >
              {{ errorMessage || (isZh ? '示例图 · 小云' : 'Demo · XiaoYun') }}
            </div>

            <div class="site-mockup-hud" role="group" :aria-label="isZh ? '视角切换' : 'Camera views'">
              <button
                v-for="cam in cameraPresetItems"
                :key="cam.id"
                type="button"
                class="site-mockup-hud-btn"
                :class="{ 'is-active': activeCameraPreset === cam.id }"
                :aria-pressed="activeCameraPreset === cam.id"
                @click="setCameraView(cam.id)"
              >
                {{ cam.label }}
              </button>
              <span class="site-mockup-hud-divider" aria-hidden="true" />
              <button
                type="button"
                class="site-mockup-hud-reset"
                :aria-label="isZh ? '重置视角' : 'Reset View'"
                :title="isZh ? '重置视角' : 'Reset View'"
                @click="resetView"
              >
                <span class="i-ph-arrow-counter-clockwise" />
              </button>
            </div>
          </div>

          <aside class="site-mockup-inspector" :aria-label="isZh ? '样机参数' : 'Mockup inspector'">
            <section class="site-mockup-section">
              <div class="site-mockup-section-label">
                {{ isZh ? '制品模板' : 'Product' }}
              </div>
              <div class="site-mockup-preset-grid">
                <button
                  v-for="item in presetItems"
                  :key="item.id"
                  type="button"
                  class="site-mockup-preset-tile"
                  :class="{ 'is-active': preset === item.id }"
                  :aria-pressed="preset === item.id"
                  @click="selectPreset(item.id)"
                >
                  <span class="site-mockup-tile-icon" :class="item.icon" />
                  <span class="site-mockup-tile-label">{{ item.label }}</span>
                </button>
              </div>
            </section>

            <section class="site-mockup-section">
              <div class="site-mockup-section-label">
                {{ isZh ? '表面工艺' : 'Finish' }}
              </div>
              <div class="site-mockup-segmented" role="group" :aria-label="isZh ? '表面工艺' : 'Finish'">
                <button
                  v-for="item in finishItems"
                  :key="item.id"
                  type="button"
                  class="site-mockup-segment"
                  :class="{ 'is-active': finish === item.id }"
                  :aria-pressed="finish === item.id"
                  :title="item.title"
                  @click="finish = item.id"
                >
                  {{ item.label }}
                </button>
              </div>
            </section>

            <section v-if="preset === 'acrylic_standee_15cm'" class="site-mockup-section">
              <div class="site-mockup-section-label">
                {{ isZh ? '亚克力工艺' : 'Acrylic Craft' }}
              </div>
              <div class="site-mockup-segmented site-mockup-segmented--3" role="group" :aria-label="isZh ? '亚克力印刷工艺' : 'Acrylic print mode'">
                <button
                  v-for="mode in printModeItems"
                  :key="mode.id"
                  type="button"
                  class="site-mockup-segment"
                  :class="{ 'is-active': acrylicPrintMode === mode.id }"
                  :aria-pressed="acrylicPrintMode === mode.id"
                  :title="mode.title"
                  @click="acrylicPrintMode = mode.id"
                >
                  {{ mode.label }}
                </button>
              </div>

              <div class="site-mockup-switch-row">
                <span class="site-mockup-row-label">{{ isZh ? '异形刀模' : 'Silhouette Die-Cut' }}</span>
                <button
                  type="button"
                  class="site-mockup-switch"
                  :class="{ 'is-on': acrylicDieCut }"
                  role="switch"
                  :aria-checked="acrylicDieCut"
                  :aria-label="isZh ? '异形刀模' : 'Silhouette Die-Cut'"
                  @click="acrylicDieCut = !acrylicDieCut"
                >
                  <span class="site-mockup-switch-thumb" />
                </button>
              </div>

              <label v-if="acrylicDieCut" class="site-mockup-slider-block">
                <span class="site-mockup-slider-head">
                  <span class="site-mockup-row-label">{{ isZh ? '刀模留边' : 'Die-Cut Margin' }}</span>
                  <span class="site-mockup-slider-value">{{ acrylicMarginMm.toFixed(1) }} mm</span>
                </span>
                <input
                  v-model.number="acrylicMarginMm"
                  type="range"
                  class="site-mockup-range"
                  :style="{ '--slider-pct': acrylicMarginPct }"
                  min="2"
                  max="8"
                  step="0.5"
                  :aria-label="isZh ? '亚克力留边宽度' : 'Acrylic die-cut margin'"
                >
              </label>

              <div class="site-mockup-switch-row">
                <span class="site-mockup-row-label">{{ isZh ? '炫彩折射光' : 'Prismatic Glare' }}</span>
                <button
                  type="button"
                  class="site-mockup-switch"
                  :class="{ 'is-on': acrylicGlare }"
                  role="switch"
                  :aria-checked="acrylicGlare"
                  :aria-label="isZh ? '炫彩折射光' : 'Prismatic Glare'"
                  @click="acrylicGlare = !acrylicGlare"
                >
                  <span class="site-mockup-switch-thumb" />
                </button>
              </div>
            </section>

            <section v-if="preset === 'book_b5_cover_spread'" class="site-mockup-section">
              <div class="site-mockup-section-label">
                {{ isZh ? '装帧参数' : 'Binding' }}
              </div>
              <label class="site-mockup-slider-block">
                <span class="site-mockup-slider-head">
                  <span class="site-mockup-row-label">{{ isZh ? '书脊厚度' : 'Spine Width' }}</span>
                  <span class="site-mockup-slider-value">{{ spineMm.toFixed(1) }} mm</span>
                </span>
                <input
                  v-model.number="spineMm"
                  type="range"
                  class="site-mockup-range"
                  :style="{ '--slider-pct': spinePct }"
                  min="2"
                  max="20"
                  step="0.5"
                  :aria-label="isZh ? '书脊厚度' : 'Spine Width'"
                >
              </label>
            </section>

            <section class="site-mockup-section">
              <div class="site-mockup-section-label">
                {{ isZh ? '画布与校样' : 'Source & Proof' }}
              </div>

              <div class="site-mockup-switch-row">
                <span class="site-mockup-row-label">{{ isZh ? 'CMYK 软打样' : 'CMYK Soft Proof' }}</span>
                <button
                  type="button"
                  class="site-mockup-switch"
                  :class="{ 'is-on': softProof }"
                  role="switch"
                  :aria-checked="softProof"
                  :aria-label="isZh ? 'CMYK 软打样' : 'CMYK Soft Proof'"
                  @click="softProof = !softProof"
                >
                  <span class="site-mockup-switch-thumb" />
                </button>
              </div>

              <div class="site-mockup-switch-row">
                <span class="site-mockup-row-label-wrap">
                  <span class="site-mockup-row-label">{{ isZh ? '内置示例图' : 'Built-in Demo' }}</span>
                  <span class="site-mockup-row-sub">{{ isZh ? '小云' : 'XiaoYun' }}</span>
                </span>
                <button
                  type="button"
                  class="site-mockup-switch"
                  :class="{ 'is-on': useDemoArtwork }"
                  role="switch"
                  :aria-checked="useDemoArtwork"
                  :aria-label="isZh ? '内置示例图' : 'Built-in Demo'"
                  @click="useDemoArtwork = !useDemoArtwork"
                >
                  <span class="site-mockup-switch-thumb" />
                </button>
              </div>
            </section>

            <div class="site-mockup-inspector-tip">
              {{ isZh ? '拖拽画布可 360° 自由旋转查看材质细节' : 'Drag canvas to orbit 360° and inspect details' }}
            </div>
          </aside>
        </div>
      </div>
    </div>
  </Teleport>
</template>

<style scoped>
.site-mockup-backdrop {
  position: fixed;
  inset: 0;
  z-index: var(--saier-z-dialog, 70);
  display: grid;
  place-items: center;
  padding: 20px;
  background: var(--saier-color-scrim, rgb(15 23 42 / 34%));
  backdrop-filter: blur(8px);
}

.site-mockup-dialog {
  --mk-chrome: var(--saier-color-chrome, #ebebed);
  --mk-panel: var(--saier-color-panel, #f6f6f7);
  --mk-raised: var(--saier-color-panel-raised, #ffffff);
  --mk-border: var(--saier-color-border, rgb(25 25 30 / 12%));
  --mk-border-strong: var(--saier-color-border-strong, rgb(25 25 30 / 20%));
  --mk-surface: var(--saier-color-surface, rgb(25 25 30 / 4.5%));
  --mk-surface-hover: var(--saier-color-surface-hover, rgb(25 25 30 / 8.5%));
  --mk-track: var(--saier-color-control-track, rgb(25 25 30 / 10%));
  --mk-text: var(--saier-color-text, #292a2e);
  --mk-muted: var(--saier-color-text-muted, #5c5e66);
  --mk-subtle: var(--saier-color-text-subtle, #6c6c74);
  --mk-accent: var(--saier-color-accent, #2563eb);
  --mk-on-accent: var(--saier-color-on-accent, #ffffff);
  --mk-accent-soft: var(--saier-color-accent-soft, rgb(37 99 235 / 12%));
  --mk-accent-border: var(--saier-color-accent-border, rgb(37 99 235 / 44%));
  --mk-accent-text: var(--saier-color-accent-text, #1d4ed8);
  --mk-seg-active: #ffffff;
  --mk-stage-bg: #d8dce3;
  --mk-hud-bg: rgb(246 246 247 / 78%);
  --mk-hud-border: rgb(25 25 30 / 12%);
  --mk-switch-off: rgb(25 25 30 / 18%);
  --mk-shadow-ctrl: var(--saier-shadow-control, 0 1px 2px rgb(18 20 26 / 14%), 0 2px 6px rgb(18 20 26 / 8%));

  display: flex;
  width: min(1040px, 94vw);
  height: min(680px, 88vh);
  flex-direction: column;
  overflow: hidden;
  border: 1px solid var(--mk-border-strong);
  border-radius: 14px;
  background: var(--mk-panel);
  color: var(--mk-text);
  box-shadow: var(--saier-shadow-dialog, 0 2px 6px rgb(18 20 26 / 10%), 0 24px 64px -12px rgb(18 20 26 / 24%));
}

.site-mockup-dialog.is-dark {
  --mk-chrome: #303033;
  --mk-panel: #292a2d;
  --mk-raised: #343437;
  --mk-border: rgb(255 255 255 / 9%);
  --mk-border-strong: rgb(255 255 255 / 14%);
  --mk-surface: rgb(255 255 255 / 6%);
  --mk-surface-hover: rgb(255 255 255 / 11%);
  --mk-track: rgb(0 0 0 / 32%);
  --mk-text: #eeeef0;
  --mk-muted: rgb(238 238 240 / 72%);
  --mk-subtle: rgb(238 238 240 / 50%);
  --mk-accent: #60a5fa;
  --mk-on-accent: #141820;
  --mk-accent-soft: rgb(96 165 250 / 16%);
  --mk-accent-border: rgb(96 165 250 / 52%);
  --mk-accent-text: #bfdbfe;
  --mk-seg-active: #42444a;
  --mk-stage-bg: #0b101b;
  --mk-hud-bg: rgb(41 42 45 / 76%);
  --mk-hud-border: rgb(255 255 255 / 14%);
  --mk-switch-off: rgb(255 255 255 / 18%);
  --mk-shadow-ctrl: 0 1px 2px rgb(0 0 0 / 42%), 0 3px 8px rgb(0 0 0 / 28%);
}

.site-mockup-header {
  display: flex;
  flex: 0 0 44px;
  height: 44px;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  padding: 0 12px 0 16px;
  background: var(--mk-chrome);
  border-bottom: 1px solid var(--mk-border);
}

.site-mockup-title {
  display: flex;
  align-items: center;
  gap: 8px;
  min-width: 0;
  font-size: 13px;
  font-weight: 600;
  letter-spacing: -0.01em;
}

.site-mockup-title-icon {
  width: 16px;
  height: 16px;
  color: var(--mk-muted);
}

.site-mockup-tag {
  padding: 2px 7px;
  border: 1px solid var(--mk-border);
  border-radius: 999px;
  background: var(--mk-surface);
  color: var(--mk-subtle);
  font-size: 10px;
  font-weight: 500;
  letter-spacing: 0.02em;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  white-space: nowrap;
}

.site-mockup-header-actions {
  display: flex;
  align-items: center;
  gap: 6px;
}

.site-mockup-btn {
  display: inline-flex;
  height: 28px;
  align-items: center;
  gap: 5px;
  padding: 0 10px;
  border: 1px solid var(--mk-border-strong);
  border-radius: 6px;
  background: var(--mk-raised);
  color: var(--mk-text);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
  transition: background-color 120ms ease, border-color 120ms ease, opacity 120ms ease;
}

.site-mockup-btn:hover:not(:disabled) {
  background: var(--mk-surface-hover);
}

.site-mockup-btn.is-primary {
  border-color: var(--mk-accent);
  background: var(--mk-accent);
  color: var(--mk-on-accent);
}

.site-mockup-btn.is-primary:hover:not(:disabled) {
  filter: brightness(1.06);
  background: var(--mk-accent);
}

.site-mockup-btn:disabled {
  opacity: 0.48;
  cursor: not-allowed;
}

.is-spinning {
  animation: saier-mockup-spin 0.9s linear infinite;
}

@keyframes saier-mockup-spin {
  to { transform: rotate(360deg); }
}

.site-mockup-close {
  display: inline-grid;
  width: 28px;
  height: 28px;
  place-items: center;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--mk-muted);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}

.site-mockup-close:hover {
  background: var(--mk-surface-hover);
  color: var(--mk-text);
}

.site-mockup-body {
  display: flex;
  flex: 1 1 auto;
  min-height: 0;
  overflow: hidden;
}

.site-mockup-stage {
  position: relative;
  flex: 1 1 auto;
  min-width: 0;
  min-height: 0;
  background: var(--mk-stage-bg);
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
  color: var(--mk-muted);
}

.site-mockup-status-chip {
  position: absolute;
  top: 12px;
  left: 12px;
  padding: 4px 10px;
  border: 1px solid var(--mk-hud-border);
  border-radius: 999px;
  background: var(--mk-hud-bg);
  backdrop-filter: blur(14px);
  color: var(--mk-text);
  font-size: 11px;
  font-weight: 500;
  pointer-events: none;
}

.site-mockup-status-chip.is-warning {
  border-color: var(--saier-color-warning-border, rgb(250 204 21 / 45%));
  color: var(--saier-color-warning-text, #854d0e);
}

.site-mockup-hud {
  position: absolute;
  left: 50%;
  bottom: 14px;
  transform: translateX(-50%);
  display: inline-flex;
  align-items: center;
  gap: 2px;
  padding: 3px;
  border: 1px solid var(--mk-hud-border);
  border-radius: 999px;
  background: var(--mk-hud-bg);
  backdrop-filter: blur(16px);
  box-shadow: 0 6px 20px -6px rgb(0 0 0 / 28%);
}

.site-mockup-hud-btn {
  height: 24px;
  padding: 0 11px;
  border: 0;
  border-radius: 999px;
  background: transparent;
  color: var(--mk-muted);
  font-size: 11px;
  font-weight: 500;
  cursor: pointer;
  white-space: nowrap;
  transition: background-color 120ms ease, color 120ms ease;
}

.site-mockup-hud-btn:hover {
  color: var(--mk-text);
}

.site-mockup-hud-btn.is-active {
  background: var(--mk-seg-active);
  color: var(--mk-text);
  box-shadow: var(--mk-shadow-ctrl);
}

.site-mockup-hud-divider {
  width: 1px;
  height: 14px;
  margin: 0 3px;
  background: var(--mk-hud-border);
}

.site-mockup-hud-reset {
  display: inline-grid;
  width: 24px;
  height: 24px;
  place-items: center;
  border: 0;
  border-radius: 999px;
  background: transparent;
  color: var(--mk-muted);
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease;
}

.site-mockup-hud-reset:hover {
  background: var(--mk-surface-hover);
  color: var(--mk-text);
}

.site-mockup-inspector {
  display: flex;
  flex: 0 0 272px;
  width: 272px;
  flex-direction: column;
  overflow-y: auto;
  border-left: 1px solid var(--mk-border);
  background: var(--mk-panel);
}

.site-mockup-section {
  display: flex;
  flex-direction: column;
  gap: 10px;
  padding: 14px 16px;
  border-bottom: 1px solid var(--mk-border);
}

.site-mockup-section-label {
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.04em;
  color: var(--mk-subtle);
}

.site-mockup-preset-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 6px;
}

.site-mockup-preset-tile {
  display: flex;
  flex-direction: column;
  align-items: flex-start;
  justify-content: center;
  gap: 5px;
  min-height: 54px;
  padding: 8px 10px;
  border: 1px solid var(--mk-border);
  border-radius: 8px;
  background: var(--mk-surface);
  color: var(--mk-muted);
  font-size: 11.5px;
  font-weight: 500;
  text-align: left;
  cursor: pointer;
  transition: background-color 120ms ease, border-color 120ms ease, color 120ms ease, box-shadow 120ms ease;
}

.site-mockup-preset-tile:hover {
  background: var(--mk-surface-hover);
  color: var(--mk-text);
}

.site-mockup-preset-tile.is-active {
  border-color: var(--mk-accent-border);
  background: var(--mk-accent-soft);
  color: var(--mk-accent-text);
  box-shadow: 0 1px 3px rgb(0 0 0 / 12%);
}

.site-mockup-tile-icon {
  width: 15px;
  height: 15px;
  opacity: 0.9;
}

.site-mockup-tile-label {
  line-height: 1.2;
}

.site-mockup-segmented {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 2px;
  padding: 2px;
  border-radius: 8px;
  background: var(--mk-track);
}

.site-mockup-segmented--3 {
  grid-template-columns: repeat(3, minmax(0, 1fr));
}

.site-mockup-segment {
  height: 26px;
  padding: 0 4px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  color: var(--mk-muted);
  font-size: 11.5px;
  font-weight: 500;
  white-space: nowrap;
  cursor: pointer;
  transition: background-color 120ms ease, color 120ms ease, box-shadow 120ms ease;
}

.site-mockup-segment:hover {
  color: var(--mk-text);
}

.site-mockup-segment.is-active {
  background: var(--mk-seg-active);
  color: var(--mk-text);
  box-shadow: var(--mk-shadow-ctrl);
}

.site-mockup-switch-row {
  display: flex;
  min-height: 24px;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.site-mockup-row-label-wrap {
  display: inline-flex;
  align-items: baseline;
  gap: 6px;
}

.site-mockup-row-label {
  font-size: 12px;
  font-weight: 450;
  color: var(--mk-text);
}

.site-mockup-row-sub {
  font-size: 11px;
  color: var(--mk-subtle);
}

.site-mockup-switch {
  position: relative;
  flex: 0 0 32px;
  width: 32px;
  height: 18px;
  padding: 2px;
  border: 0;
  border-radius: 999px;
  background: var(--mk-switch-off);
  cursor: pointer;
  transition: background-color 140ms ease;
}

.site-mockup-switch.is-on {
  background: var(--mk-accent);
}

.site-mockup-switch-thumb {
  display: block;
  width: 14px;
  height: 14px;
  border-radius: 999px;
  background: #ffffff;
  box-shadow: 0 1px 2px rgb(0 0 0 / 28%);
  transition: transform 140ms ease;
}

.site-mockup-switch.is-on .site-mockup-switch-thumb {
  transform: translateX(14px);
}

.site-mockup-slider-block {
  display: flex;
  flex-direction: column;
  gap: 6px;
}

.site-mockup-slider-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.site-mockup-slider-value {
  font-size: 11.5px;
  font-weight: 500;
  font-variant-numeric: tabular-nums;
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  color: var(--mk-muted);
}

.site-mockup-range {
  --slider-pct: 25%;
  -webkit-appearance: none;
  appearance: none;
  width: 100%;
  height: 4px;
  border-radius: 999px;
  background: linear-gradient(
    to right,
    var(--mk-accent) 0%,
    var(--mk-accent) var(--slider-pct),
    var(--mk-track) var(--slider-pct),
    var(--mk-track) 100%
  );
  outline: none;
  cursor: pointer;
}

.site-mockup-range::-webkit-slider-thumb {
  -webkit-appearance: none;
  appearance: none;
  width: 12px;
  height: 12px;
  border: 1px solid rgb(0 0 0 / 18%);
  border-radius: 999px;
  background: #ffffff;
  box-shadow: 0 1px 3px rgb(0 0 0 / 28%);
  transition: transform 100ms ease;
}

.site-mockup-range::-webkit-slider-thumb:hover {
  transform: scale(1.12);
}

.site-mockup-range::-moz-range-thumb {
  width: 12px;
  height: 12px;
  border: 1px solid rgb(0 0 0 / 18%);
  border-radius: 999px;
  background: #ffffff;
  box-shadow: 0 1px 3px rgb(0 0 0 / 28%);
}

.site-mockup-btn:focus-visible,
.site-mockup-close:focus-visible,
.site-mockup-hud-btn:focus-visible,
.site-mockup-hud-reset:focus-visible,
.site-mockup-preset-tile:focus-visible,
.site-mockup-segment:focus-visible,
.site-mockup-switch:focus-visible,
.site-mockup-range:focus-visible {
  outline: 2px solid var(--saier-color-focus, rgb(96 165 250 / 72%));
  outline-offset: 2px;
}

.site-mockup-inspector-tip {
  margin-top: auto;
  padding: 12px 16px;
  font-size: 11px;
  line-height: 1.45;
  color: var(--mk-subtle);
}

@media (max-width: 780px) {
  .site-mockup-dialog {
    height: auto;
    max-height: 92vh;
  }

  .site-mockup-body {
    flex-direction: column;
    overflow-y: auto;
  }

  .site-mockup-stage {
    flex: 0 0 auto;
    min-height: 300px;
    height: 44vh;
  }

  .site-mockup-inspector {
    flex: 0 0 auto;
    width: 100%;
    overflow-y: visible;
    border-left: 0;
    border-top: 1px solid var(--mk-border);
  }
}

@media (prefers-reduced-motion: reduce) {
  .site-mockup-btn,
  .site-mockup-close,
  .site-mockup-hud-btn,
  .site-mockup-hud-reset,
  .site-mockup-preset-tile,
  .site-mockup-segment,
  .site-mockup-switch,
  .site-mockup-switch-thumb,
  .site-mockup-range::-webkit-slider-thumb {
    transition: none;
  }

  .is-spinning {
    animation: none;
  }
}
</style>
