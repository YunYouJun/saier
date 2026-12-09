<script setup lang="ts">
import { useData } from 'vitepress'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import memoryComparison from '../../../design/performance-baseline/memory-comparison.json'

type ScenarioId = 'S1-idle-4k' | 'S2-active-4k-10layers' | 'S3-sustained-4k-20layers'

interface Props {
  mode?: 'compact' | 'full'
}

interface ParsedBarItem {
  id: string
  name: string
  badge: string
  isMeasured: boolean
  isHighlight: boolean
  minMiB: number
  maxMiB: number
  rangeLabel: string
  subNote?: string
}

const props = withDefaults(defineProps<Props>(), {
  mode: 'full',
})

const { lang } = useData()
const isEn = computed(() => lang.value.toLowerCase().startsWith('en'))
const isCompact = computed(() => props.mode === 'compact')

const COLS = 8
const ROWS = 4
const TOTAL_TILES = COLS * ROWS
const DENSE_PER_LAYER_MIB = 64 // 4096 * 4096 * 4 bytes = 64 MiB (8-bit); 128 MiB in 16-bit
const TILE_SIZE_MIB = 0.5 // 256 * 256 * 8 bytes RGBA16F = 512 KiB
const UNDO_CAP = 25

// Default brush sweep indices across the 8x4 tile grid
const STROKE_SWEEP_S2 = [1, 2, 10, 11, 12, 19, 20, 21, 29]
const STROKE_SWEEP_S3 = [1, 2, 9, 10, 11, 12, 17, 18, 19, 20, 21, 26, 27, 29, 30]

const scenario = ref<ScenarioId>('S2-active-4k-10layers')
const layers = ref(10)
const undoSteps = ref(25)
const paintedTiles = ref<boolean[]>(createInitialTiles('S2-active-4k-10layers'))
const isPainting = ref(false)
const paintActionMode = ref<'add' | 'remove'>('add')
const isAnimatingStroke = ref(false)
const barsReady = ref(false)

let reducedMotion = false
let strokeTimer: ReturnType<typeof setInterval> | null = null
let barsTimer: ReturnType<typeof setTimeout> | null = null

function createInitialTiles(id: ScenarioId): boolean[] {
  const tiles = Array.from({ length: TOTAL_TILES }, () => false)
  if (id === 'S2-active-4k-10layers') {
    for (const idx of STROKE_SWEEP_S2)
      tiles[idx] = true
  }
  else if (id === 'S3-sustained-4k-20layers') {
    for (const idx of STROKE_SWEEP_S3)
      tiles[idx] = true
  }
  return tiles
}

function stopStrokeReplay(): void {
  if (strokeTimer) {
    clearInterval(strokeTimer)
    strokeTimer = null
  }
  isAnimatingStroke.value = false
}

function selectScenario(id: ScenarioId): void {
  stopStrokeReplay()
  scenario.value = id
  if (id === 'S1-idle-4k') {
    layers.value = 1
    undoSteps.value = 0
    paintedTiles.value = createInitialTiles(id)
  }
  else if (id === 'S2-active-4k-10layers') {
    layers.value = 10
    undoSteps.value = 25
    paintedTiles.value = createInitialTiles(id)
  }
  else {
    layers.value = 20
    undoSteps.value = 32
    paintedTiles.value = createInitialTiles(id)
  }
}

function replayStroke(): void {
  stopStrokeReplay()
  const sweep = scenario.value === 'S3-sustained-4k-20layers' ? STROKE_SWEEP_S3 : STROKE_SWEEP_S2
  if (reducedMotion) {
    const next = Array.from({ length: TOTAL_TILES }, () => false)
    for (const idx of sweep)
      next[idx] = true
    paintedTiles.value = next
    return
  }

  paintedTiles.value = Array.from({ length: TOTAL_TILES }, () => false)
  isAnimatingStroke.value = true
  let step = 0
  strokeTimer = setInterval(() => {
    if (step >= sweep.length) {
      stopStrokeReplay()
      return
    }
    const idx = sweep[step]!
    const next = [...paintedTiles.value]
    next[idx] = true
    paintedTiles.value = next
    step += 1
  }, 55)
}

function clearTiles(): void {
  stopStrokeReplay()
  paintedTiles.value = Array.from({ length: TOTAL_TILES }, () => false)
}

function onTilePointerDown(idx: number): void {
  stopStrokeReplay()
  const nextVal = !paintedTiles.value[idx]
  paintActionMode.value = nextVal ? 'add' : 'remove'
  isPainting.value = true
  const next = [...paintedTiles.value]
  next[idx] = nextVal
  paintedTiles.value = next
}

function onTilePointerEnter(idx: number): void {
  if (!isPainting.value)
    return
  const want = paintActionMode.value === 'add'
  if (paintedTiles.value[idx] === want)
    return
  const next = [...paintedTiles.value]
  next[idx] = want
  paintedTiles.value = next
}

function onPointerUpGlobal(): void {
  isPainting.value = false
}

const activeTileCount = computed(() =>
  paintedTiles.value.reduce((sum, active) => sum + (active ? 1 : 0), 0),
)

// Illustrative sparse tile surface across active layers (capped nicely for multi-layer overlap)
const effectiveSparseTiles = computed(() => {
  if (activeTileCount.value === 0)
    return 0
  // Only touched layers allocate tiles; sparse model keeps memory proportional to inked area
  const activeLayerMultiplier = Math.max(1, Math.round(layers.value * 0.45))
  return activeTileCount.value * activeLayerMultiplier
})

const sparseSurfaceMiB = computed(() =>
  Math.round(effectiveSparseTiles.value * TILE_SIZE_MIB * 10) / 10,
)

const denseSurfaceMiB = computed(() =>
  layers.value * DENSE_PER_LAYER_MIB,
)

const savingsRatioText = computed(() => {
  if (sparseSurfaceMiB.value <= 0)
    return isEn.value ? '0 MiB on blank 4K' : '空白 4K 零瓦片分配'
  const ratio = Math.max(1, Math.round(denseSurfaceMiB.value / sparseSurfaceMiB.value))
  return isEn.value ? `~${ratio}× less surface RAM` : `画布缓冲节省约 ${ratio}×`
})

const measuredWebBaseline = computed(() => memoryComparison.measured[0])

// Parse ranges like "30–80 MiB" or "1500–4500+ MiB"
function parseRangeMiB(text: string): { min: number, max: number } {
  const nums = text.match(/\d+(?:\.\d+)?/g)?.map(Number) ?? [0, 0]
  if (nums.length === 1)
    return { min: nums[0]!, max: nums[0]! }
  return { min: nums[0]!, max: nums[1]! }
}

const activeScenarioMaxMiB = computed(() => {
  if (scenario.value === 'S1-idle-4k')
    return 2000
  if (scenario.value === 'S2-active-4k-10layers')
    return 4800
  return 6200
})

const comparisonBars = computed<ParsedBarItem[]>(() => {
  const webEntry = measuredWebBaseline.value
  const webEngineMiB = webEntry?.engineTotalMiB ?? 52.0
  const saierBar: ParsedBarItem = {
    id: 'saier-web-core',
    name: isEn.value ? 'Saier Web (@saier/core)' : '云绘 Web (@saier/core)',
    badge: isEn.value ? 'Measured' : '引擎实测',
    isMeasured: true,
    isHighlight: true,
    minMiB: scenario.value === 'S1-idle-4k' ? 2 : webEngineMiB,
    maxMiB: scenario.value === 'S1-idle-4k' ? 8 : webEngineMiB,
    rangeLabel: scenario.value === 'S1-idle-4k'
      ? (isEn.value ? '~2–8 MiB (sparse)' : '~2–8 MiB（稀疏未落笔）')
      : `${webEngineMiB.toFixed(1)} MiB`,
    subNote: scenario.value === 'S1-idle-4k'
      ? undefined
      : (isEn.value ? '+~87 MiB browser shell' : '+约 87 MiB 浏览器外壳'),
  }

  const communityBars: ParsedBarItem[] = memoryComparison.communityReference.map((entry) => {
    const rawRange
      = scenario.value === 'S1-idle-4k'
        ? entry.s1Idle4kMiB
        : scenario.value === 'S2-active-4k-10layers'
          ? entry.s2Active4kMiB
          : entry.s3Sustained4kMiB

    const { min, max } = parseRangeMiB(rawRange)
    const shortName = entry.app
      .replace('Easy Paint Tool ', '')
      .replace('Clip Studio Paint (CSP)', 'Clip Studio Paint')
      .replace('Adobe ', '')

    return {
      id: entry.app,
      name: shortName,
      badge: isEn.value ? 'Est.' : '参考',
      isMeasured: false,
      isHighlight: false,
      minMiB: min,
      maxMiB: max,
      rangeLabel: rawRange,
    }
  })

  const filtered = isCompact.value
    ? communityBars.filter(item => !item.name.includes('Procreate'))
    : communityBars

  return [saierBar, ...filtered]
})

function barLeftPct(item: ParsedBarItem): number {
  const scale = activeScenarioMaxMiB.value
  return Math.min(92, Math.max(0, (item.minMiB / scale) * 100))
}

function barSpanPct(item: ParsedBarItem): number {
  const scale = activeScenarioMaxMiB.value
  const left = barLeftPct(item)
  const right = Math.min(100, (item.maxMiB / scale) * 100)
  return Math.max(2.8, right - left)
}

function barCorePct(item: ParsedBarItem): number {
  const scale = activeScenarioMaxMiB.value
  const right = Math.min(100, (item.minMiB / scale) * 100)
  return Math.max(2.5, right)
}

// SVG curve coordinates for the 25-step undo cap chart (full mode)
const SVG_W = 340
const SVG_H = 136
const PAD_L = 34
const PAD_R = 14
const PAD_T = 16
const PAD_B = 24
const MAX_STEPS = 35
const MAX_CURVE_MIB = 80

function curveX(step: number): number {
  return PAD_L + (step / MAX_STEPS) * (SVG_W - PAD_L - PAD_R)
}

function curveY(mib: number): number {
  const clamped = Math.min(MAX_CURVE_MIB, Math.max(0, mib))
  return SVG_H - PAD_B - (clamped / MAX_CURVE_MIB) * (SVG_H - PAD_T - PAD_B)
}

function saierUndoMiBAt(step: number): number {
  const capped = Math.min(UNDO_CAP, Math.max(0, step))
  return 2 + capped * 2 // 2 MiB surface + 2 MiB/undo step up to 52 MiB
}

function uncappedMiBAt(step: number): number {
  return 2 + Math.max(0, step) * 2.25
}

const saierCurvePath = computed(() => {
  const pts: string[] = []
  for (let s = 0; s <= MAX_STEPS; s += 1) {
    pts.push(`${s === 0 ? 'M' : 'L'}${curveX(s).toFixed(1)},${curveY(saierUndoMiBAt(s)).toFixed(1)}`)
  }
  return pts.join(' ')
})

const saierAreaPath = computed(() => {
  const base = curveY(0).toFixed(1)
  return `${saierCurvePath.value} L${curveX(MAX_STEPS).toFixed(1)},${base} L${curveX(0).toFixed(1)},${base} Z`
})

const uncappedCurvePath = computed(() => {
  const pts: string[] = []
  for (let s = 0; s <= MAX_STEPS; s += 1) {
    pts.push(`${s === 0 ? 'M' : 'L'}${curveX(s).toFixed(1)},${curveY(uncappedMiBAt(s)).toFixed(1)}`)
  }
  return pts.join(' ')
})

const copy = computed(() => {
  if (isEn.value) {
    return {
      scenarios: [
        { id: 'S1-idle-4k' as ScenarioId, label: 'S1 · Blank 4K' },
        { id: 'S2-active-4k-10layers' as ScenarioId, label: 'S2 · 4K 10L' },
        { id: 'S3-sustained-4k-20layers' as ScenarioId, label: 'S3 · 4K 20L' },
      ],
      sparseLabel: 'Saier Sparse 256² Tiles',
      denseLabel: 'Dense Full-Canvas',
      replayBtn: 'Replay Stroke',
      resetBtn: 'Clear',
      tileHint: 'Paint tiles directly',
      tilesActiveUnit: 'tiles',
      layersLabel: 'Layers',
      undoLabel: 'Undo Steps',
      undoCapNote: '25-step cap · 0 B drift',
      saierCurveLegend: 'Saier @saier/core (52 MiB cap)',
      uncappedLegend: 'Uncapped history',
      barsHeading: '4K Memory Comparison',
      barsDisclaimer: 'Community estimates vs. @saier/core engine baseline',
      fullCompareLink: 'Open interactive sliders & full benchmark →',
      fullCompareHref: '/en/guide/comparisons#memory-footprint--reproducible-benchmark',
      cliHint: 'Measure live RSS on your machine: pnpm perf:memory --sample-process ... --save',
    }
  }
  return {
    scenarios: [
      { id: 'S1-idle-4k' as ScenarioId, label: 'S1 · 空白 4K' },
      { id: 'S2-active-4k-10layers' as ScenarioId, label: 'S2 · 4K 10层' },
      { id: 'S3-sustained-4k-20layers' as ScenarioId, label: 'S3 · 4K 20层' },
    ],
    sparseLabel: '云绘稀疏 256² 瓦片',
    denseLabel: '传统整图缓冲',
    replayBtn: '演示落笔',
    resetBtn: '清空',
    tileHint: '点击或划过网格试画',
    tilesActiveUnit: '瓦片',
    layersLabel: '图层数',
    undoLabel: '撤销步数',
    undoCapNote: '25 步封顶 · 0 B 漂移',
    saierCurveLegend: 'Saier @saier/core（52 MiB 封顶）',
    uncappedLegend: '无上限历史参考',
    barsHeading: '4K 画布内存量级对照',
    barsDisclaimer: '第三方为社区参考区间，云绘 Web 为 @saier/core 引擎实测',
    fullCompareLink: '打开完整滑块实验台与 Benchmark →',
    fullCompareHref: '/guide/comparisons#内存占用参考与可复现-benchmark',
    cliHint: '本机实测采样命令：pnpm perf:memory --sample-process ... --save',
  }
})

watch(scenario, () => {
  if (reducedMotion) {
    barsReady.value = true
    return
  }
  barsReady.value = false
  if (barsTimer)
    clearTimeout(barsTimer)
  barsTimer = setTimeout(() => {
    barsReady.value = true
  }, 40)
})

onMounted(() => {
  reducedMotion = window.matchMedia('(prefers-reduced-motion: reduce)').matches
  window.addEventListener('pointerup', onPointerUpGlobal)
  requestAnimationFrame(() => {
    barsReady.value = true
  })
})

onBeforeUnmount(() => {
  stopStrokeReplay()
  if (barsTimer)
    clearTimeout(barsTimer)
  if (typeof window !== 'undefined')
    window.removeEventListener('pointerup', onPointerUpGlobal)
})
</script>

<template>
  <div class="saier-mp" :class="[isCompact ? 'is-compact' : 'is-full']">
    <!-- Scenario Selector + Action Controls -->
    <div class="saier-mp__toolbar">
      <div class="saier-mp__scenarios" role="group" :aria-label="copy.barsHeading">
        <button
          v-for="item in copy.scenarios"
          :key="item.id"
          type="button"
          class="saier-mp__pill-btn"
          :class="{ 'is-active': scenario === item.id }"
          @click="selectScenario(item.id)"
        >
          {{ item.label }}
        </button>
      </div>

      <div class="saier-mp__actions">
        <button
          type="button"
          class="saier-mp__ghost-btn"
          :disabled="isAnimatingStroke"
          @click="replayStroke"
        >
          <span class="saier-mp__dot" :class="{ 'is-pulsing': isAnimatingStroke }" aria-hidden="true" />
          {{ copy.replayBtn }}
        </button>
        <button
          type="button"
          class="saier-mp__ghost-btn"
          @click="clearTiles"
        >
          {{ copy.resetBtn }}
        </button>
      </div>
    </div>

    <!-- Interactive Sparse Tile vs. Dense Buffer Stage -->
    <div class="saier-mp__stage-grid">
      <div class="saier-mp__panel">
        <div class="saier-mp__panel-head">
          <span class="saier-mp__panel-title is-brand">{{ copy.sparseLabel }}</span>
          <code class="saier-mp__metric-badge is-brand">
            {{ activeTileCount }}/{{ TOTAL_TILES }} {{ copy.tilesActiveUnit }} · ~{{ sparseSurfaceMiB }} MiB
          </code>
        </div>

        <div
          class="saier-mp__tile-grid"
          role="grid"
          :aria-label="copy.tileHint"
          @pointerleave="isPainting = false"
        >
          <button
            v-for="(active, idx) in paintedTiles"
            :key="idx"
            type="button"
            class="saier-mp__tile"
            :class="{ 'is-active': active }"
            :aria-pressed="active"
            :aria-label="`Tile ${idx + 1}`"
            @pointerdown.prevent="onTilePointerDown(idx)"
            @pointerenter="onTilePointerEnter(idx)"
          />
        </div>

        <div class="saier-mp__panel-foot">
          <span>{{ copy.tileHint }}</span>
          <span class="saier-mp__savings">{{ savingsRatioText }}</span>
        </div>
      </div>

      <div class="saier-mp__panel">
        <div class="saier-mp__panel-head">
          <span class="saier-mp__panel-title">{{ copy.denseLabel }}</span>
          <code class="saier-mp__metric-badge">
            {{ TOTAL_TILES }}/{{ TOTAL_TILES }} × {{ layers }}L · ~{{ denseSurfaceMiB }} MiB
          </code>
        </div>

        <div class="saier-mp__tile-grid is-dense" aria-hidden="true">
          <div
            v-for="idx in TOTAL_TILES"
            :key="idx"
            class="saier-mp__tile is-dense-filled"
            :style="{ opacity: Math.min(0.88, 0.22 + layers * 0.032) }"
          />
        </div>

        <div class="saier-mp__panel-foot">
          <span>4096² × {{ layers }} {{ copy.layersLabel }}</span>
          <span>512 KiB/tile vs. full-frame</span>
        </div>
      </div>
    </div>

    <!-- Full-Mode Interactive Sliders & 25-Step Undo Cap Curve -->
    <div v-if="!isCompact" class="saier-mp__lab-row">
      <div class="saier-mp__controls-box">
        <label class="saier-mp__slider-field">
          <div class="saier-mp__slider-meta">
            <span>{{ copy.layersLabel }}</span>
            <code>{{ layers }}</code>
          </div>
          <input v-model.number="layers" type="range" min="1" max="20" step="1">
        </label>

        <label class="saier-mp__slider-field">
          <div class="saier-mp__slider-meta">
            <span>{{ copy.undoLabel }}</span>
            <code>{{ undoSteps }} / 35</code>
          </div>
          <input v-model.number="undoSteps" type="range" min="0" max="35" step="1">
        </label>

        <div class="saier-mp__cap-summary">
          <span class="saier-mp__cap-pill">{{ copy.undoCapNote }}</span>
          <code>{{ saierUndoMiBAt(undoSteps).toFixed(1) }} MiB</code>
        </div>
      </div>

      <div class="saier-mp__chart-box">
        <div class="saier-mp__chart-legend">
          <span class="saier-mp__legend-item is-brand">
            <i /> {{ copy.saierCurveLegend }}
          </span>
          <span class="saier-mp__legend-item is-muted">
            <i /> {{ copy.uncappedLegend }}
          </span>
        </div>

        <svg class="saier-mp__svg" :viewBox="`0 0 ${SVG_W} ${SVG_H}`" role="img" :aria-label="copy.saierCurveLegend">
          <defs>
            <linearGradient id="saierCurveFill" x1="0" y1="0" x2="0" y2="1">
              <stop offset="0%" stop-color="var(--vp-c-brand-1)" stop-opacity="0.28" />
              <stop offset="100%" stop-color="var(--vp-c-brand-1)" stop-opacity="0.02" />
            </linearGradient>
          </defs>

          <!-- Grid & 25-step Cap Marker -->
          <line :x1="PAD_L" :y1="curveY(52)" :x2="SVG_W - PAD_R" :y2="curveY(52)" class="saier-mp__svg-grid" />
          <line :x1="curveX(UNDO_CAP)" :y1="PAD_T" :x2="curveX(UNDO_CAP)" :y2="SVG_H - PAD_B" class="saier-mp__svg-capline" />
          <text :x="curveX(UNDO_CAP) - 4" :y="PAD_T + 9" text-anchor="end" class="saier-mp__svg-label">cap=25</text>
          <text :x="PAD_L - 5" :y="curveY(52) + 3" text-anchor="end" class="saier-mp__svg-label">52M</text>
          <text :x="PAD_L" :y="SVG_H - 6" class="saier-mp__svg-label">0</text>
          <text :x="SVG_W - PAD_R" :y="SVG_H - 6" text-anchor="end" class="saier-mp__svg-label">35 strokes</text>

          <!-- Uncapped Reference & Capped Saier Curve -->
          <path :d="uncappedCurvePath" class="saier-mp__svg-uncapped" />
          <path :d="saierAreaPath" fill="url(#saierCurveFill)" />
          <path :d="saierCurvePath" class="saier-mp__svg-saier" />

          <!-- Live Interactive Dot -->
          <circle
            :cx="curveX(undoSteps)"
            :cy="curveY(saierUndoMiBAt(undoSteps))"
            r="5"
            class="saier-mp__svg-dot"
          />
        </svg>
      </div>
    </div>

    <!-- Animated Memory Range Comparison Bars -->
    <div class="saier-mp__bars-section">
      <div class="saier-mp__bars-header">
        <span>{{ copy.barsHeading }}</span>
        <span class="saier-mp__bars-sub">{{ copy.barsDisclaimer }}</span>
      </div>

      <div class="saier-mp__bars-list">
        <div v-for="item in comparisonBars" :key="item.id" class="saier-mp__bar-row">
          <div class="saier-mp__bar-meta">
            <div class="saier-mp__bar-title">
              <span :class="{ 'is-highlight': item.isHighlight }">{{ item.name }}</span>
              <span class="saier-mp__tag" :class="{ 'is-measured': item.isMeasured }">{{ item.badge }}</span>
            </div>
            <div class="saier-mp__bar-value">
              <code :class="{ 'is-highlight': item.isHighlight }">{{ item.rangeLabel }}</code>
              <span v-if="item.subNote && !isCompact" class="saier-mp__bar-note">{{ item.subNote }}</span>
            </div>
          </div>

          <div class="saier-mp__bar-track">
            <!-- Core baseline up to minMiB -->
            <div
              class="saier-mp__bar-core"
              :class="{ 'is-brand': item.isHighlight }"
              :style="{ width: barsReady ? `${barCorePct(item)}%` : '0%' }"
            />
            <!-- Community range spread [min..max] -->
            <div
              v-if="!item.isMeasured"
              class="saier-mp__bar-range"
              :style="{
                left: barsReady ? `${barLeftPct(item)}%` : '0%',
                width: barsReady ? `${barSpanPct(item)}%` : '0%',
              }"
            />
          </div>
        </div>
      </div>

      <div v-if="isCompact" class="saier-mp__compact-foot">
        <a :href="copy.fullCompareHref" class="saier-mp__more-link">
          {{ copy.fullCompareLink }}
        </a>
      </div>
      <p v-else class="saier-mp__cli-hint">
        <code>{{ copy.cliHint }}</code>
      </p>
    </div>
  </div>
</template>

<style scoped>
.saier-mp {
  display: grid;
  gap: 14px;
  color: var(--vp-c-text-1);
}

.saier-mp.is-full {
  margin: 20px 0 24px;
  padding: 20px;
  border: 1px solid var(--saier-glass-border-strong);
  border-radius: 18px;
  background: var(--saier-glass-bg);
  -webkit-backdrop-filter: saturate(var(--saier-glass-saturate)) blur(var(--saier-glass-blur));
  backdrop-filter: saturate(var(--saier-glass-saturate)) blur(var(--saier-glass-blur));
  box-shadow: var(--saier-glass-highlight), var(--saier-glass-shadow);
}

.saier-mp__toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.saier-mp__scenarios,
.saier-mp__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.saier-mp__pill-btn,
.saier-mp__ghost-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 10px;
  border: 1px solid var(--saier-glass-border);
  border-radius: 8px;
  background: var(--saier-glass-bg-subtle);
  color: var(--vp-c-text-2);
  font-size: 12px;
  font-weight: 560;
  cursor: pointer;
  transition:
    background-color 0.2s ease,
    border-color 0.2s ease,
    color 0.2s ease,
    transform 0.15s ease;
}

.saier-mp__pill-btn:hover,
.saier-mp__ghost-btn:hover:not(:disabled) {
  border-color: var(--saier-glass-border-strong);
  color: var(--vp-c-text-1);
}

.saier-mp__pill-btn.is-active {
  border-color: rgb(37 99 235 / 35%);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.saier-mp__ghost-btn:disabled {
  opacity: 0.65;
  cursor: default;
}

.saier-mp__dot {
  width: 7px;
  height: 7px;
  border-radius: 999px;
  background: var(--vp-c-brand-1);
}

.saier-mp__dot.is-pulsing {
  animation: saierPulse 0.7s ease-in-out infinite alternate;
}

@keyframes saierPulse {
  from {
    transform: scale(0.85);
    opacity: 0.55;
  }
  to {
    transform: scale(1.25);
    opacity: 1;
  }
}

.saier-mp__stage-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.saier-mp__panel {
  display: grid;
  gap: 8px;
  padding: 10px 12px;
  border: 1px solid var(--saier-glass-border);
  border-radius: 12px;
  background: var(--saier-glass-bg-subtle);
}

.saier-mp__panel-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.saier-mp__panel-title {
  font-size: 12px;
  font-weight: 640;
  color: var(--vp-c-text-2);
}

.saier-mp__panel-title.is-brand {
  color: var(--vp-c-brand-1);
}

.saier-mp__metric-badge {
  padding: 2px 6px;
  border-radius: 6px;
  background: var(--saier-track-bg);
  color: var(--vp-c-text-2);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.saier-mp__metric-badge.is-brand {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.saier-mp__tile-grid {
  display: grid;
  grid-template-columns: repeat(8, minmax(0, 1fr));
  gap: 4px;
  touch-action: none;
  user-select: none;
}

.saier-mp__tile {
  aspect-ratio: 1.18;
  padding: 0;
  border: 1px solid var(--saier-glass-border);
  border-radius: 4px;
  background: var(--saier-track-bg);
  cursor: crosshair;
  transition:
    transform 0.22s cubic-bezier(0.34, 1.56, 0.64, 1),
    background-color 0.2s ease,
    border-color 0.2s ease,
    box-shadow 0.2s ease;
}

.saier-mp__tile.is-active {
  transform: scale(1.04);
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-1);
  box-shadow: 0 2px 8px rgb(37 99 235 / 32%);
}

.saier-mp__tile.is-dense-filled {
  cursor: default;
  border-color: rgb(100 116 139 / 35%);
  background: var(--vp-c-text-3);
  transition: opacity 0.35s ease;
}

.saier-mp__panel-foot {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 6px;
  font-size: 11px;
  color: var(--vp-c-text-3);
}

.saier-mp__savings {
  color: var(--vp-c-brand-1);
  font-weight: 600;
}

.saier-mp__lab-row {
  display: grid;
  grid-template-columns: minmax(210px, 0.9fr) minmax(260px, 1.1fr);
  gap: 12px;
}

.saier-mp__controls-box,
.saier-mp__chart-box {
  display: grid;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--saier-glass-border);
  border-radius: 12px;
  background: var(--saier-glass-bg-subtle);
}

.saier-mp__slider-field {
  display: grid;
  gap: 4px;
  font-size: 12.5px;
}

.saier-mp__slider-meta {
  display: flex;
  justify-content: space-between;
  color: var(--vp-c-text-2);
  font-weight: 560;
}

.saier-mp__slider-field input[type='range'] {
  width: 100%;
  accent-color: var(--vp-c-brand-1);
  cursor: pointer;
}

.saier-mp__cap-summary {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 4px;
  border-top: 1px dashed var(--saier-glass-border);
  font-size: 12px;
}

.saier-mp__cap-pill {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  font-weight: 600;
}

.saier-mp__chart-legend {
  display: flex;
  flex-wrap: wrap;
  gap: 12px;
  font-size: 11.5px;
  color: var(--vp-c-text-2);
}

.saier-mp__legend-item {
  display: inline-flex;
  align-items: center;
  gap: 6px;
}

.saier-mp__legend-item i {
  display: inline-block;
  width: 12px;
  height: 2px;
  border-radius: 2px;
}

.saier-mp__legend-item.is-brand i {
  background: var(--vp-c-brand-1);
}

.saier-mp__legend-item.is-muted i {
  border-top: 2px dashed var(--vp-c-text-3);
}

.saier-mp__svg {
  width: 100%;
  height: auto;
  overflow: visible;
}

.saier-mp__svg-grid {
  stroke: var(--saier-glass-border-strong);
  stroke-dasharray: 3 3;
  stroke-width: 1;
}

.saier-mp__svg-capline {
  stroke: var(--vp-c-brand-1);
  stroke-opacity: 0.45;
  stroke-dasharray: 4 3;
  stroke-width: 1;
}

.saier-mp__svg-label {
  fill: var(--vp-c-text-3);
  font-size: 9.5px;
  font-family: var(--vp-font-family-mono);
}

.saier-mp__svg-uncapped {
  fill: none;
  stroke: var(--vp-c-text-3);
  stroke-width: 1.5;
  stroke-dasharray: 4 4;
  opacity: 0.7;
}

.saier-mp__svg-saier {
  fill: none;
  stroke: var(--vp-c-brand-1);
  stroke-width: 2.25;
  stroke-linecap: round;
  stroke-linejoin: round;
}

.saier-mp__svg-dot {
  fill: var(--vp-c-brand-1);
  stroke: var(--vp-c-bg-elv);
  stroke-width: 2;
  transition:
    cx 0.25s cubic-bezier(0.22, 1, 0.36, 1),
    cy 0.25s cubic-bezier(0.22, 1, 0.36, 1);
}

.saier-mp__bars-section {
  display: grid;
  gap: 9px;
}

.saier-mp__bars-header {
  display: flex;
  flex-wrap: wrap;
  justify-content: space-between;
  gap: 6px;
  font-size: 12px;
  font-weight: 640;
  color: var(--vp-c-text-2);
}

.saier-mp__bars-sub {
  font-weight: 450;
  color: var(--vp-c-text-3);
}

.saier-mp__bars-list {
  display: grid;
  gap: 9px;
}

.saier-mp__bar-meta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
  margin-bottom: 4px;
  font-size: 12px;
}

.saier-mp__bar-title {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  color: var(--vp-c-text-2);
}

.saier-mp__bar-title .is-highlight,
.saier-mp__bar-value .is-highlight {
  color: var(--vp-c-text-1);
  font-weight: 660;
}

.saier-mp__tag {
  padding: 1px 6px;
  border-radius: 999px;
  background: var(--saier-track-bg);
  color: var(--vp-c-text-3);
  font-size: 10.5px;
  font-weight: 560;
}

.saier-mp__tag.is-measured {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.saier-mp__bar-value {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
}

.saier-mp__bar-note {
  color: var(--vp-c-text-3);
  font-size: 11px;
}

.saier-mp__bar-track {
  position: relative;
  height: 8px;
  border-radius: 999px;
  background: var(--saier-track-bg);
  overflow: hidden;
}

.saier-mp__bar-core {
  position: absolute;
  top: 0;
  left: 0;
  height: 100%;
  border-radius: 999px;
  background: var(--vp-c-text-3);
  opacity: 0.48;
  transition: width 0.55s cubic-bezier(0.22, 1, 0.36, 1);
}

.saier-mp__bar-core.is-brand {
  background: var(--vp-c-brand-1);
  opacity: 1;
}

.saier-mp__bar-range {
  position: absolute;
  top: 0;
  height: 100%;
  border-radius: 0 999px 999px 0;
  background: var(--vp-c-text-3);
  opacity: 0.24;
  transition:
    left 0.55s cubic-bezier(0.22, 1, 0.36, 1),
    width 0.55s cubic-bezier(0.22, 1, 0.36, 1);
}

.saier-mp__compact-foot {
  display: flex;
  justify-content: flex-end;
  padding-top: 2px;
}

.saier-mp__more-link {
  color: var(--vp-c-brand-1);
  font-size: 12px;
  font-weight: 600;
  text-decoration: none;
}

.saier-mp__more-link:hover {
  text-decoration: underline;
}

.saier-mp__cli-hint {
  margin: 4px 0 0;
  font-size: 12px;
  color: var(--vp-c-text-3);
}

@media (max-width: 680px) {
  .saier-mp__stage-grid,
  .saier-mp__lab-row {
    grid-template-columns: 1fr;
  }
}

@media (prefers-reduced-motion: reduce) {
  .saier-mp__dot.is-pulsing {
    animation: none;
  }

  .saier-mp__tile,
  .saier-mp__bar-core,
  .saier-mp__bar-range,
  .saier-mp__svg-dot {
    transition: none;
  }
}
</style>
