<script setup lang="ts">
import type { SaierTrajectoryDocument, TrajectoryReplayFrame } from '@saier/core'
import {
  createDemoTrajectoryDocument,
  parseSaierTrajectoryJson,
  TrajectoryReplayPlayer,
} from '@saier/core'
import { computed, onBeforeUnmount, onMounted, shallowRef, useTemplateRef, watch } from 'vue'
import { useSiteI18n } from '~/composables/useSiteI18n'
import { useSiteTheme } from '~/composables/useSiteTheme'

const props = defineProps<{
  initialUrl?: string
}>()

const { locale } = useSiteI18n()
useSiteTheme()

const isZh = computed(() => locale.value === 'zh')

const copy = computed(() => isZh.value
  ? {
      back: '返回画板',
      title: '轨迹复现预览',
      subtitle: '打开或拖入 .saier.trajectory.json，在浏览器中逐笔复现图层、填充与悬停运笔。',
      openFile: '打开轨迹 JSON',
      loadDemo: '加载示例',
      exportPng: '导出当前帧 PNG',
      dropHint: '拖放 .saier.trajectory.json 到此处即可复现预览',
      play: '播放',
      pause: '暂停',
      restart: '回到开头',
      prevOp: '上一操作',
      nextOp: '下一操作',
      progress: '回放进度',
      speed: '倍速',
      showCursor: '显示笔尖',
      includeHover: '抬笔轨迹',
      loading: '正在加载轨迹…',
      invalidUrl: '仅支持加载同源或 https:// 的轨迹文件地址。',
      loadFailed: '加载轨迹失败',
      inspector: '轨迹信息',
      schema: '格式版本',
      canvas: '画布尺寸',
      source: '来源引擎',
      operations: '操作统计',
      strokes: '笔迹',
      fills: '填充',
      hovers: '悬停',
      points: '采样点',
      assets: '去重资源',
      brushes: '笔刷',
      bitmaps: '位图',
      layers: '图层列表',
      currentOp: '当前操作',
      clip: '剪贴',
      none: '无',
      emptyTitle: '尚未载入轨迹',
      emptyDesc: '点击上方「打开轨迹 JSON」、将文件拖入窗口，或先加载内置示例体验。',
    }
  : {
      back: 'Back to Canvas',
      title: 'Trajectory Replay',
      subtitle: 'Open or drop a .saier.trajectory.json file to reproduce strokes, fills, layers, and pen-up travel in the browser.',
      openFile: 'Open Trajectory JSON',
      loadDemo: 'Load Demo',
      exportPng: 'Export Frame PNG',
      dropHint: 'Drop a .saier.trajectory.json file anywhere to preview',
      play: 'Play',
      pause: 'Pause',
      restart: 'Restart',
      prevOp: 'Previous operation',
      nextOp: 'Next operation',
      progress: 'Progress',
      speed: 'Speed',
      showCursor: 'Cursor',
      includeHover: 'Hover travel',
      loading: 'Loading trajectory…',
      invalidUrl: 'Only same-origin or https:// trajectory URLs are supported.',
      loadFailed: 'Failed to load trajectory',
      inspector: 'Inspector',
      schema: 'Schema',
      canvas: 'Canvas',
      source: 'Source',
      operations: 'Operations',
      strokes: 'Strokes',
      fills: 'Fills',
      hovers: 'Hovers',
      points: 'Points',
      assets: 'Assets',
      brushes: 'Brushes',
      bitmaps: 'Bitmaps',
      layers: 'Layers',
      currentOp: 'Current op',
      clip: 'Clip',
      none: 'None',
      emptyTitle: 'No trajectory loaded',
      emptyDesc: 'Click Open Trajectory JSON, drop a file anywhere here, or load the built-in demo.',
    })

const SPEED_OPTIONS = [0.25, 0.5, 1, 2, 4, 8]

const displayCanvas = useTemplateRef<HTMLCanvasElement>('displayCanvas')
const fileInput = useTemplateRef<HTMLInputElement>('fileInput')

const doc = shallowRef<SaierTrajectoryDocument | null>(null)
const currentFileName = shallowRef<string>('demo.saier.trajectory.json')
const loading = shallowRef(false)
const dragging = shallowRef(false)
const errorMessage = shallowRef<string | null>(null)

const playing = shallowRef(false)
const progress = shallowRef(0)
const speed = shallowRef(1)
const showCursor = shallowRef(true)
const includeHover = shallowRef(true)

const currentFrame = shallowRef<TrajectoryReplayFrame | null>(null)

let player: TrajectoryReplayPlayer | null = null
let rafId: number | null = null
let lastTimestamp = 0

const stats = computed(() => {
  const current = doc.value
  if (!current)
    return null
  if (current.summary)
    return current.summary
  let strokeCount = 0
  let hoverCount = 0
  let fillCount = 0
  let totalPoints = 0
  for (const op of current.operations) {
    if (op.type === 'stroke') {
      strokeCount += 1
      totalPoints += op.events.filter(e => e.kind === 'point').length
    }
    else if (op.type === 'hover') {
      hoverCount += 1
      totalPoints += op.points.length
    }
    else if (op.type === 'fill') {
      fillCount += 1
    }
  }
  return {
    operationCount: current.operations.length,
    strokeCount,
    hoverCount,
    fillCount,
    totalPoints,
  }
})

const assetCounts = computed(() => ({
  brushes: Object.keys(doc.value?.assets?.brushes ?? {}).length,
  bitmaps: Object.keys(doc.value?.assets?.bitmaps ?? {}).length,
}))

const currentOpSummary = computed(() => {
  const current = doc.value
  const frame = currentFrame.value
  if (!current || !frame || frame.currentOpIndex < 0)
    return null
  const op = current.operations[frame.currentOpIndex]
  if (!op)
    return null
  return `${frame.currentOpIndex + 1} / ${current.operations.length} · ${op.type}`
})

const progressSliderValue = computed({
  get: () => Math.round(progress.value * 1000),
  set: (value: number) => {
    stopPlayback()
    progress.value = Math.max(0, Math.min(1, value / 1000))
    renderFrame(progress.value)
  },
})

function loadDocument(nextDoc: SaierTrajectoryDocument, fileName: string, autoPlay = true): void {
  stopPlayback()
  errorMessage.value = null
  doc.value = nextDoc
  currentFileName.value = fileName
  player = new TrajectoryReplayPlayer(nextDoc)
  progress.value = 0
  renderFrame(0)
  if (autoPlay && nextDoc.operations.length > 0)
    startPlayback()
}

function loadDemo(): void {
  loadDocument(createDemoTrajectoryDocument(), 'demo-mountain-emblem.saier.trajectory.json', true)
}

async function handleFile(file: File): Promise<void> {
  loading.value = true
  errorMessage.value = null
  try {
    const parsed = parseSaierTrajectoryJson(await file.text())
    loadDocument(parsed, file.name, true)
  }
  catch (err) {
    errorMessage.value = `${copy.value.loadFailed}: ${err instanceof Error ? err.message : String(err)}`
  }
  finally {
    loading.value = false
  }
}

function triggerFilePick(): void {
  fileInput.value?.click()
}

function onFileChange(event: Event): void {
  const input = event.target as HTMLInputElement
  const file = input.files?.[0]
  input.value = ''
  if (file)
    void handleFile(file)
}

function onDrop(event: DragEvent): void {
  dragging.value = false
  const file = event.dataTransfer?.files[0]
  if (file)
    void handleFile(file)
}

async function loadFromUrl(rawUrl: string): Promise<void> {
  let targetUrl: URL
  try {
    targetUrl = new URL(rawUrl, window.location.href)
  }
  catch {
    errorMessage.value = copy.value.invalidUrl
    return
  }
  if (targetUrl.origin !== window.location.origin && targetUrl.protocol !== 'https:') {
    errorMessage.value = copy.value.invalidUrl
    return
  }
  loading.value = true
  errorMessage.value = null
  try {
    const res = await fetch(targetUrl.toString())
    if (!res.ok)
      throw new Error(`HTTP ${res.status}`)
    const parsed = parseSaierTrajectoryJson(await res.text())
    const name = targetUrl.pathname.split('/').pop() || 'remote.saier.trajectory.json'
    loadDocument(parsed, name, true)
  }
  catch (err) {
    errorMessage.value = `${copy.value.loadFailed}: ${err instanceof Error ? err.message : String(err)}`
  }
  finally {
    loading.value = false
  }
}

function renderFrame(targetProgress: number): void {
  if (!player)
    return
  const frame = player.renderAtProgress(targetProgress, {
    includeHover: includeHover.value,
  })
  currentFrame.value = frame
  drawFrameToCanvas(frame)
}

function renderAtOperationIndex(opIndex: number): void {
  if (!player)
    return
  stopPlayback()
  const frame = player.renderAtOperation(opIndex, {
    includeHover: includeHover.value,
  })
  currentFrame.value = frame
  progress.value = frame.progress
  drawFrameToCanvas(frame)
}

function drawFrameToCanvas(frame: TrajectoryReplayFrame): void {
  const canvas = displayCanvas.value
  if (!canvas)
    return
  if (canvas.width !== frame.width || canvas.height !== frame.height) {
    canvas.width = frame.width
    canvas.height = frame.height
  }
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return
  const imgData = ctx.createImageData(frame.width, frame.height)
  imgData.data.set(frame.rgba)
  ctx.putImageData(imgData, 0, 0)

  if (!showCursor.value)
    return

  if (frame.trail.length >= 2) {
    ctx.save()
    ctx.lineCap = 'round'
    ctx.lineJoin = 'round'
    for (let i = 1; i < frame.trail.length; i++) {
      const prev = frame.trail[i - 1]!
      const curr = frame.trail[i]!
      const t = i / frame.trail.length
      ctx.beginPath()
      ctx.moveTo(prev.x, prev.y)
      ctx.lineTo(curr.x, curr.y)
      ctx.lineWidth = curr.penDown ? 2.5 : 1.5
      ctx.strokeStyle = curr.penDown
        ? `rgba(37, 99, 235, ${0.15 + t * 0.55})`
        : `rgba(100, 116, 139, ${0.12 + t * 0.35})`
      ctx.stroke()
    }
    ctx.restore()
  }

  if (frame.cursor) {
    const { x, y, radius, penDown, erase } = frame.cursor
    ctx.save()
    ctx.beginPath()
    ctx.arc(x, y, Math.max(4, radius), 0, Math.PI * 2)
    ctx.lineWidth = 2
    ctx.strokeStyle = erase
      ? 'rgba(220, 38, 38, 0.85)'
      : penDown
        ? 'rgba(37, 99, 235, 0.9)'
        : 'rgba(100, 116, 139, 0.8)'
    ctx.stroke()
    ctx.beginPath()
    ctx.arc(x, y, 2, 0, Math.PI * 2)
    ctx.fillStyle = erase ? '#dc2626' : penDown ? '#2563eb' : '#64748b'
    ctx.fill()
    ctx.restore()
  }
}

function startPlayback(): void {
  if (!player || playing.value)
    return
  if (progress.value >= 1)
    progress.value = 0
  playing.value = true
  lastTimestamp = performance.now()
  rafId = requestAnimationFrame(tickPlayback)
}

function stopPlayback(): void {
  playing.value = false
  if (rafId !== null) {
    cancelAnimationFrame(rafId)
    rafId = null
  }
}

function togglePlayback(): void {
  if (playing.value)
    stopPlayback()
  else
    startPlayback()
}

function tickPlayback(now: number): void {
  if (!playing.value || !player)
    return
  const dtSec = Math.min(0.1, Math.max(0, (now - lastTimestamp) / 1000))
  lastTimestamp = now
  const totalUnits = Math.max(1, player.getTotalUnits(includeHover.value))
  // Base pace: ~40 units/sec, clamped cleanly so short and long recordings both feel crisp.
  const unitsPerSec = Math.max(12, Math.min(240, totalUnits / 6))
  const next = Math.min(1, progress.value + (dtSec * unitsPerSec * speed.value) / totalUnits)
  progress.value = next
  renderFrame(next)
  if (next >= 1) {
    stopPlayback()
    return
  }
  rafId = requestAnimationFrame(tickPlayback)
}

function stepPrevOp(): void {
  const frame = currentFrame.value
  if (!frame)
    return
  renderAtOperationIndex(Math.max(-1, frame.currentOpIndex - 1))
}

function stepNextOp(): void {
  const frame = currentFrame.value
  const current = doc.value
  if (!frame || !current)
    return
  renderAtOperationIndex(Math.min(current.operations.length - 1, frame.currentOpIndex + 1))
}

function restartReplay(): void {
  stopPlayback()
  progress.value = 0
  renderFrame(0)
}

function exportCurrentPng(): void {
  const canvas = displayCanvas.value
  if (!canvas || !doc.value)
    return
  const url = canvas.toDataURL('image/png')
  const a = document.createElement('a')
  const base = currentFileName.value.replace(/\.saier\.trajectory\.json$/i, '').replace(/\.json$/i, '')
  a.href = url
  a.download = `${base || 'trajectory'}-replay-${Math.round(progress.value * 100)}.png`
  a.click()
}

function onKeyDown(event: KeyboardEvent): void {
  if (event.target instanceof HTMLInputElement || event.target instanceof HTMLSelectElement || event.target instanceof HTMLTextAreaElement)
    return
  if (event.code === 'Space' && doc.value) {
    event.preventDefault()
    togglePlayback()
  }
  else if (event.code === 'ArrowLeft' && doc.value) {
    event.preventDefault()
    stepPrevOp()
  }
  else if (event.code === 'ArrowRight' && doc.value) {
    event.preventDefault()
    stepNextOp()
  }
}

watch([showCursor, includeHover], () => {
  if (player)
    renderFrame(progress.value)
})

watch(() => props.initialUrl, (url) => {
  if (url)
    void loadFromUrl(url)
})

onMounted(() => {
  window.addEventListener('keydown', onKeyDown)
  if (props.initialUrl)
    void loadFromUrl(props.initialUrl)
  else
    loadDemo()
})

onBeforeUnmount(() => {
  stopPlayback()
  window.removeEventListener('keydown', onKeyDown)
})
</script>

<template>
  <main
    class="replay-page"
    :class="{ 'is-dragging': dragging }"
    @dragover.prevent="dragging = true"
    @dragleave.self="dragging = false"
    @drop.prevent="onDrop"
  >
    <header class="replay-header">
      <div class="replay-header__left">
        <NuxtLink class="replay-link" to="/">
          <span class="i-ph-arrow-left" />
          <span>{{ copy.back }}</span>
        </NuxtLink>
        <div class="replay-title-group">
          <h1 class="replay-title">
            {{ copy.title }}
          </h1>
          <span v-if="doc" class="replay-file-badge">{{ currentFileName }}</span>
        </div>
      </div>
      <div class="replay-header__actions">
        <input
          ref="fileInput"
          type="file"
          accept=".saier.trajectory.json,.json,application/json"
          hidden
          @change="onFileChange"
        >
        <button class="replay-btn" type="button" :disabled="loading" @click="triggerFilePick">
          <span class="i-ph-upload-simple" />
          <span>{{ copy.openFile }}</span>
        </button>
        <button class="replay-btn" type="button" :disabled="loading" @click="loadDemo">
          <span class="i-ph-sparkle" />
          <span>{{ copy.loadDemo }}</span>
        </button>
        <button class="replay-btn replay-btn--primary" type="button" :disabled="!doc" @click="exportCurrentPng">
          <span class="i-ph-download-simple" />
          <span>{{ copy.exportPng }}</span>
        </button>
      </div>
    </header>

    <div v-if="errorMessage" class="replay-alert" role="alert">
      <span class="i-ph-warning-circle" />
      <span>{{ errorMessage }}</span>
    </div>

    <div class="replay-body">
      <section class="replay-stage" :aria-label="copy.title">
        <div v-if="loading" class="replay-empty">
          {{ copy.loading }}
        </div>
        <div v-else-if="!doc" class="replay-empty">
          <span class="i-ph-play-circle replay-empty__icon" />
          <p class="replay-empty__title">
            {{ copy.emptyTitle }}
          </p>
          <p class="replay-empty__desc">
            {{ copy.emptyDesc }}
          </p>
        </div>
        <div v-show="doc && !loading" class="replay-canvas-frame">
          <canvas ref="displayCanvas" class="replay-canvas" />
        </div>
        <div v-if="dragging" class="replay-drop-overlay">
          <span class="i-ph-file-arrow-down" />
          <span>{{ copy.dropHint }}</span>
        </div>
      </section>

      <aside class="replay-inspector" :aria-label="copy.inspector">
        <h2 class="replay-inspector__heading">
          {{ copy.inspector }}
        </h2>
        <template v-if="doc && stats">
          <dl class="replay-meta">
            <div class="replay-meta__row">
              <dt>{{ copy.schema }}</dt>
              <dd class="mono">
                {{ doc.schema }}
              </dd>
            </div>
            <div class="replay-meta__row">
              <dt>{{ copy.canvas }}</dt>
              <dd class="mono">
                {{ doc.canvas.width }} × {{ doc.canvas.height }}
              </dd>
            </div>
            <div class="replay-meta__row">
              <dt>{{ copy.source }}</dt>
              <dd class="mono">
                {{ doc.source?.app || doc.source?.engine || copy.none }}
              </dd>
            </div>
            <div class="replay-meta__row">
              <dt>{{ copy.currentOp }}</dt>
              <dd class="mono">
                {{ currentOpSummary || copy.none }}
              </dd>
            </div>
          </dl>

          <div class="replay-section">
            <h3 class="replay-section__title">
              {{ copy.operations }}
            </h3>
            <div class="replay-stats-grid">
              <div class="replay-stat">
                <span class="replay-stat__val mono">{{ stats.strokeCount }}</span>
                <span class="replay-stat__lbl">{{ copy.strokes }}</span>
              </div>
              <div class="replay-stat">
                <span class="replay-stat__val mono">{{ stats.fillCount }}</span>
                <span class="replay-stat__lbl">{{ copy.fills }}</span>
              </div>
              <div class="replay-stat">
                <span class="replay-stat__val mono">{{ stats.hoverCount }}</span>
                <span class="replay-stat__lbl">{{ copy.hovers }}</span>
              </div>
              <div class="replay-stat">
                <span class="replay-stat__val mono">{{ stats.totalPoints }}</span>
                <span class="replay-stat__lbl">{{ copy.points }}</span>
              </div>
            </div>
          </div>

          <div v-if="assetCounts.brushes > 0 || assetCounts.bitmaps > 0" class="replay-section">
            <h3 class="replay-section__title">
              {{ copy.assets }}
            </h3>
            <div class="replay-stats-grid replay-stats-grid--two">
              <div class="replay-stat">
                <span class="replay-stat__val mono">{{ assetCounts.brushes }}</span>
                <span class="replay-stat__lbl">{{ copy.brushes }}</span>
              </div>
              <div class="replay-stat">
                <span class="replay-stat__val mono">{{ assetCounts.bitmaps }}</span>
                <span class="replay-stat__lbl">{{ copy.bitmaps }}</span>
              </div>
            </div>
          </div>

          <div v-if="doc.layers?.length" class="replay-section">
            <h3 class="replay-section__title">
              {{ copy.layers }}
            </h3>
            <ul class="replay-layers">
              <li v-for="layer in [...doc.layers].reverse()" :key="layer.id" class="replay-layer-row">
                <span class="replay-layer-row__name" :title="layer.name || layer.id">
                  {{ layer.name || layer.id }}
                </span>
                <span class="replay-layer-row__meta mono">
                  <span v-if="layer.clippingMask" class="replay-tag">{{ copy.clip }}</span>
                  {{ layer.blendMode || 'normal' }} · {{ Math.round((layer.opacity ?? 1) * 100) }}%
                </span>
              </li>
            </ul>
          </div>
        </template>
      </aside>
    </div>

    <footer class="replay-transport">
      <div class="replay-transport__buttons">
        <button class="replay-icon-btn" type="button" :disabled="!doc" :title="copy.restart" @click="restartReplay">
          <span class="i-ph-skip-back" />
        </button>
        <button class="replay-icon-btn" type="button" :disabled="!doc" :title="copy.prevOp" @click="stepPrevOp">
          <span class="i-ph-caret-left" />
        </button>
        <button
          class="replay-icon-btn replay-icon-btn--accent"
          type="button"
          :disabled="!doc"
          :title="playing ? copy.pause : copy.play"
          @click="togglePlayback"
        >
          <span :class="playing ? 'i-ph-pause-fill' : 'i-ph-play-fill'" />
        </button>
        <button class="replay-icon-btn" type="button" :disabled="!doc" :title="copy.nextOp" @click="stepNextOp">
          <span class="i-ph-caret-right" />
        </button>
      </div>

      <div class="replay-scrubber">
        <input
          v-model.number="progressSliderValue"
          type="range"
          min="0"
          max="1000"
          step="1"
          :disabled="!doc"
          :aria-label="copy.progress"
        >
        <span class="replay-pct mono">{{ Math.round(progress * 100) }}%</span>
      </div>

      <div class="replay-transport__options">
        <label class="replay-inline-opt">
          <span>{{ copy.speed }}</span>
          <select v-model.number="speed" class="replay-select mono">
            <option v-for="opt in SPEED_OPTIONS" :key="opt" :value="opt">
              {{ opt }}x
            </option>
          </select>
        </label>
        <label class="replay-inline-opt">
          <input v-model="showCursor" type="checkbox">
          <span>{{ copy.showCursor }}</span>
        </label>
        <label class="replay-inline-opt">
          <input v-model="includeHover" type="checkbox">
          <span>{{ copy.includeHover }}</span>
        </label>
      </div>
    </footer>
  </main>
</template>

<style scoped>
.replay-page {
  display: flex;
  flex-direction: column;
  height: 100dvh;
  background: var(--saier-color-canvas-bg, var(--saier-color-bg));
  color: var(--saier-color-text);
  font-size: var(--saier-font-size-control, 12px);
}

.replay-header {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: var(--saier-space-2, 8px);
  min-height: 44px;
  padding: var(--saier-space-2, 8px) var(--saier-space-3, 12px);
  background: var(--saier-color-panel-bg, var(--saier-color-surface));
  border-bottom: 1px solid var(--saier-color-border);
}

.replay-header__left,
.replay-header__actions,
.replay-title-group {
  display: flex;
  align-items: center;
  gap: var(--saier-space-2, 8px);
}

.replay-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 4px 8px;
  border-radius: var(--saier-radius-control, 5px);
  color: var(--saier-color-text-subtle);
  text-decoration: none;
}

.replay-link:hover {
  background: var(--saier-color-hover, rgba(127, 127, 127, 0.12));
  color: var(--saier-color-text);
}

.replay-title {
  margin: 0;
  font-size: 14px;
  font-weight: 600;
}

.replay-file-badge {
  padding: 2px 6px;
  border-radius: var(--saier-radius-control, 5px);
  border: 1px solid var(--saier-color-border);
  color: var(--saier-color-text-subtle);
  font-size: var(--saier-font-size-caption, 11px);
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
}

.replay-btn {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  height: var(--saier-control-size, 28px);
  padding: 0 10px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control, 5px);
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
  font-size: var(--saier-font-size-control, 12px);
  cursor: pointer;
}

.replay-btn:disabled {
  opacity: 0.45;
  cursor: not-allowed;
}

.replay-btn--primary {
  background: var(--saier-color-accent, #2563eb);
  border-color: var(--saier-color-accent, #2563eb);
  color: #fff;
}

.replay-alert {
  display: flex;
  align-items: center;
  gap: 6px;
  padding: 8px 12px;
  background: var(--saier-color-danger-bg, rgba(220, 38, 38, 0.12));
  color: var(--saier-color-danger, #dc2626);
  border-bottom: 1px solid var(--saier-color-border);
}

.replay-body {
  display: grid;
  flex: 1 1 auto;
  grid-template-columns: 1fr 272px;
  min-height: 0;
  overflow: hidden;
}

.replay-stage {
  position: relative;
  display: flex;
  align-items: center;
  justify-content: center;
  min-height: 0;
  padding: var(--saier-space-4, 16px);
  overflow: hidden;
}

.replay-canvas-frame {
  display: flex;
  align-items: center;
  justify-content: center;
  max-width: 100%;
  max-height: 100%;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  overflow: hidden;
  box-shadow: var(--saier-shadow-panel, 0 8px 28px rgba(0, 0, 0, 0.12));
}

.replay-canvas {
  display: block;
  max-width: min(100%, 72vw);
  max-height: calc(100dvh - 150px);
  width: auto;
  height: auto;
  object-fit: contain;
}

.replay-drop-overlay {
  position: absolute;
  inset: var(--saier-space-3, 12px);
  display: flex;
  flex-direction: column;
  align-items: center;
  justify-content: center;
  gap: 8px;
  border: 2px dashed var(--saier-color-accent, #2563eb);
  border-radius: var(--saier-radius-panel, 10px);
  background: var(--saier-color-surface);
  opacity: 0.94;
  pointer-events: none;
  font-weight: 500;
}

.replay-empty {
  text-align: center;
  color: var(--saier-color-text-subtle);
}

.replay-empty__icon {
  font-size: 36px;
  margin-bottom: 8px;
}

.replay-empty__title {
  margin: 0 0 4px;
  font-weight: 600;
  color: var(--saier-color-text);
}

.replay-empty__desc {
  margin: 0;
  max-width: 320px;
}

.replay-inspector {
  overflow-y: auto;
  padding: var(--saier-space-3, 12px);
  background: var(--saier-color-panel-bg, var(--saier-color-surface));
  border-left: 1px solid var(--saier-color-border);
}

.replay-inspector__heading {
  margin: 0 0 var(--saier-space-2, 8px);
  font-size: var(--saier-font-size-control, 12px);
  font-weight: 600;
}

.replay-meta {
  margin: 0;
  display: grid;
  gap: 6px;
}

.replay-meta__row {
  display: flex;
  justify-content: space-between;
  gap: 8px;
}

.replay-meta__row dt {
  color: var(--saier-color-text-subtle);
}

.replay-meta__row dd {
  margin: 0;
  text-align: right;
  word-break: break-all;
}

.replay-section {
  margin-top: var(--saier-space-3, 12px);
  padding-top: var(--saier-space-3, 12px);
  border-top: 1px solid var(--saier-color-border);
}

.replay-section__title {
  margin: 0 0 var(--saier-space-2, 8px);
  font-size: var(--saier-font-size-caption, 11px);
  font-weight: 600;
  color: var(--saier-color-text-subtle);
}

.replay-stats-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 6px;
}

.replay-stats-grid--two {
  grid-template-columns: repeat(2, minmax(0, 1fr));
}

.replay-stat {
  display: flex;
  flex-direction: column;
  align-items: center;
  padding: 6px 4px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control, 5px);
  background: var(--saier-color-surface);
}

.replay-stat__val {
  font-size: 13px;
  font-weight: 600;
}

.replay-stat__lbl {
  font-size: 10px;
  color: var(--saier-color-text-subtle);
}

.replay-layers {
  list-style: none;
  margin: 0;
  padding: 0;
  display: grid;
  gap: 4px;
}

.replay-layer-row {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  padding: 5px 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control, 5px);
  background: var(--saier-color-surface);
}

.replay-layer-row__name {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.replay-layer-row__meta {
  flex: 0 0 auto;
  font-size: 10px;
  color: var(--saier-color-text-subtle);
}

.replay-tag {
  margin-right: 4px;
  padding: 1px 4px;
  border-radius: 3px;
  border: 1px solid var(--saier-color-border);
}

.replay-transport {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: var(--saier-space-3, 12px);
  padding: var(--saier-space-2, 8px) var(--saier-space-3, 12px);
  background: var(--saier-color-panel-bg, var(--saier-color-surface));
  border-top: 1px solid var(--saier-color-border);
}

.replay-transport__buttons,
.replay-transport__options {
  display: flex;
  align-items: center;
  gap: 6px;
}

.replay-icon-btn {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  width: var(--saier-control-size, 28px);
  height: var(--saier-control-size, 28px);
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control, 5px);
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
  cursor: pointer;
}

.replay-icon-btn:disabled {
  opacity: 0.4;
  cursor: not-allowed;
}

.replay-icon-btn--accent {
  background: var(--saier-color-accent, #2563eb);
  border-color: var(--saier-color-accent, #2563eb);
  color: #fff;
}

.replay-scrubber {
  display: flex;
  flex: 1 1 220px;
  align-items: center;
  gap: 8px;
}

.replay-scrubber input[type='range'] {
  flex: 1 1 auto;
}

.replay-pct {
  width: 38px;
  text-align: right;
  color: var(--saier-color-text-subtle);
}

.replay-inline-opt {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  color: var(--saier-color-text-subtle);
}

.replay-select {
  height: var(--saier-control-size-sm, 24px);
  padding: 0 4px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control, 5px);
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
}

.mono {
  font-family: ui-monospace, SFMono-Regular, Menlo, monospace;
  font-variant-numeric: tabular-nums;
}

@media (max-width: 900px) {
  .replay-body {
    grid-template-columns: 1fr;
    grid-template-rows: 1fr auto;
  }

  .replay-canvas {
    max-width: 100%;
    max-height: 55dvh;
  }

  .replay-inspector {
    max-height: 220px;
    border-left: 0;
    border-top: 1px solid var(--saier-color-border);
  }
}
</style>
