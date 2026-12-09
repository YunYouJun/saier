<script setup lang="ts">
import type { BrushDab, BrushEngine } from '../../../../packages/core/src/types'
import type { Stabilizer } from '../utils/brushCore'
import { useData } from 'vitepress'
import { computed, onBeforeUnmount, onMounted, ref, watch } from 'vue'

type ShowcaseMode = 'brush' | 'mcp' | 'timelapse'
type BrushKind = 'spectrum' | 'ink' | 'watercolor' | 'calligraphy'
type StabilizerPreset = 's0' | 's4' | 's7'
type ProposalOutcome = 'pending' | 'accepted' | 'discarded'
type TimelapseSpeed = 1 | 3 | 6
type ExportPreset = 'mp4-30s' | 'mp4-trajectory' | 'mov-builtin'
type TimelapseSource = 'demo' | 'user'

interface ShowcaseDab {
  x: number
  y: number
  radius: number
  color: string
  alpha: number
  hardness: number
  rotation: number
  roundness: number
  kind: BrushKind
}

interface DemoSample {
  x: number
  y: number
  pressure: number
  time: number
}

type BrushCoreModule = typeof import('../utils/brushCore')

const SPECTRUM = [
  '#2563eb',
  '#06b6d4',
  '#22c55e',
  '#facc15',
  '#ff6b4a',
  '#ec4899',
] as const

const { lang, isDark } = useData()

const isEn = computed(() => lang.value.toLowerCase().startsWith('en'))

const copy = computed(() => {
  if (isEn.value) {
    return {
      modes: {
        brush: 'Live Brush & Stabilizer',
        mcp: 'AI Shadow Branch',
        timelapse: 'Trajectory & Video Export',
      },
      status: {
        brush: 'wgpu · Linear 16-bit',
        mcp: 'saier-studio mcp-stdio · 21 tools · MVCC',
        timelapse: '0.25px Δ + zstd · Compact MP4 / MOV',
      },
      brushLoading: 'Loading brush engine...',
      brushError: 'Brush engine failed to load — click Replay to retry',
      brushKinds: {
        spectrum: 'Spectrum',
        ink: 'Ink Pen',
        watercolor: 'Watercolor',
        calligraphy: 'Calligraphy',
      },
      stabilizers: {
        s0: 'S-0 Off',
        s4: 'S-4 Soft',
        s7: 'S-7 Tether',
      },
      drawHint: 'Draw on the canvas below to feel the pull-string stabilizer, or replay the demo stroke.',
      mcpHint: 'Drag the split curtain to inspect main vs. AI proposal/lighting-01 before committing.',
      timelapseHint: 'Recorded via 0.25px delta trajectory + zstd — replay every stroke and export ultra-compact UI-free video.',
      replay: 'Replay',
      clear: 'Clear',
      mainBranch: 'main (Artist)',
      proposalBranch: 'proposal/lighting-01 (AI)',
      accept: 'Accept Merge',
      discard: 'Discard',
      reset: 'Reset',
      acceptedBadge: 'Merged to main (single Cmd+Z undo)',
      discardedBadge: 'Proposal discarded (main untouched)',
      play: 'Play',
      pause: 'Pause',
      speedLabels: {
        1: '1×',
        3: '3×',
        6: '30s',
      } as Record<TimelapseSpeed, string>,
      demoSource: 'Demo Artwork',
      userSource: 'My Strokes',
      exportPresets: [
        {
          id: 'mp4-30s' as ExportPreset,
          label: '30s MP4',
          hint: 'FFmpeg H.264 yuv420p +faststart',
        },
        {
          id: 'mp4-trajectory' as ExportPreset,
          label: 'Trajectory MP4',
          hint: '0.25px Δ stroke-by-stroke encode',
        },
        {
          id: 'mov-builtin' as ExportPreset,
          label: 'Built-in MOV',
          hint: 'Pure-Rust QuickTime (zero FFmpeg)',
        },
      ],
      previewExport: 'Preview Export',
      exportingLabel: 'Encoding',
      exportedCleanNote: 'Pure canvas · Zero UI · Zero zoom jitter · Rejected AI drafts filtered',
      trajectoryStatsLabel: 'Trajectory',
      pointsUnit: 'pts',
      recLabel: 'REC',
      splitLabel: 'Split comparison slider',
      timelineLabel: 'Timelapse progress',
      stages: [
        '01 · Rough Construction',
        '02 · Clean Lineart',
        '03 · Base Flat Colors',
        '04 · Multiply Shadows',
        '05 · Rim Glow & Accents',
      ],
      downloadLink: 'Download Studio',
      downloadHref: '/en/guide/download',
      webStudioLink: 'Open Web Studio',
    }
  }

  return {
    modes: {
      brush: '实时笔刷与防抖',
      mcp: 'AI 影子分支对比',
      timelapse: '轨迹录制与视频导出',
    },
    status: {
      brush: 'wgpu · 16-bit 线性混色',
      mcp: 'saier-studio mcp-stdio · 21 原生工具 · MVCC',
      timelapse: '0.25px Δ + zstd · 极小体积 MP4 / MOV',
    },
    brushLoading: '正在加载笔刷引擎…',
    brushError: '笔刷引擎加载失败，点击「重播演示」重试',
    brushKinds: {
      spectrum: '彩虹笔刷',
      ink: '勾线墨笔',
      watercolor: '湿混水彩',
      calligraphy: '书法笔锋',
    },
    stabilizers: {
      s0: 'S-0 直出',
      s4: 'S-4 柔和',
      s7: 'S-7 牵引绳',
    },
    drawHint: '直接在画布上落笔试画体验 SAI2 牵引绳防抖，或点击「重播演示」。',
    mcpHint: '左右拖动分屏卷帘对比人类 main 主干与 AI proposal/lighting-01 光影提案。',
    timelapseHint: '原生 0.25px 增量轨迹 + zstd 压缩录制 —— 支持逐笔重演并导出极小体积纯净画布视频。',
    replay: '重播演示',
    clear: '清空',
    mainBranch: 'main（画师原稿）',
    proposalBranch: 'proposal/lighting-01（AI 提案）',
    accept: '采纳合并',
    discard: '放弃提案',
    reset: '重置对比',
    acceptedBadge: '已合并至 main（支持单步 Cmd/Ctrl+Z 整包撤回）',
    discardedBadge: '已放弃提案（main 主干零污染）',
    play: '播放',
    pause: '暂停',
    speedLabels: {
      1: '1×',
      3: '3×',
      6: '30s',
    } as Record<TimelapseSpeed, string>,
    demoSource: '演示轨迹',
    userSource: '我的笔迹',
    exportPresets: [
      {
        id: 'mp4-30s' as ExportPreset,
        label: '30s MP4',
        hint: 'FFmpeg H.264 yuv420p +faststart',
      },
      {
        id: 'mp4-trajectory' as ExportPreset,
        label: '轨迹 MP4',
        hint: '0.25px Δ 逐笔重演编码',
      },
      {
        id: 'mov-builtin' as ExportPreset,
        label: '内置 MOV',
        hint: '纯 Rust QuickTime（零 FFmpeg 依赖）',
      },
    ],
    previewExport: '模拟导出',
    exportingLabel: '编码中',
    exportedCleanNote: '纯画布 · 零 UI 遮挡 · 零缩放抖动 · 已过滤 AI 废稿',
    trajectoryStatsLabel: '轨迹记录',
    pointsUnit: '采样点',
    recLabel: 'REC',
    splitLabel: '分屏卷帘位置',
    timelineLabel: '延时回放进度',
    stages: [
      '01 · 草图构型',
      '02 · 清晰线稿',
      '03 · 平涂铺色',
      '04 · 正片叠底阴影',
      '05 · 轮廓高光与收尾',
    ],
    downloadLink: '下载客户端',
    downloadHref: '/guide/download',
    webStudioLink: '体验 Web 版',
  }
})

const mode = ref<ShowcaseMode>('brush')
const brushKind = ref<BrushKind>('spectrum')
const stabilizer = ref<StabilizerPreset>('s7')
const splitPercent = ref(52)
const proposalOutcome = ref<ProposalOutcome>('pending')
const timelapseProgress = ref(68)
const timelapsePlaying = ref(false)
const timelapseSpeed = ref<TimelapseSpeed>(3)
const exportPreset = ref<ExportPreset>('mp4-30s')
const timelapseSource = ref<TimelapseSource>('demo')
const exportState = ref<'idle' | 'exporting' | 'done'>('idle')
const exportProgress = ref(0)
const userStrokeCount = ref(0)
const userPointCount = ref(0)
const pointerCoords = ref({ x: 420, y: 180 })
const brushCoreStatus = ref<'loading' | 'ready' | 'error'>('loading')

const statusText = computed(() => {
  if (mode.value === 'brush') {
    if (brushCoreStatus.value === 'loading')
      return copy.value.brushLoading
    if (brushCoreStatus.value === 'error')
      return copy.value.brushError
  }
  return copy.value.status[mode.value]
})

const stageRef = ref<HTMLDivElement | null>(null)
const canvasRef = ref<HTMLCanvasElement | null>(null)

const LOGICAL_WIDTH = 860
const LOGICAL_HEIGHT = 420

let rafId: number | null = null
let resizeObserver: ResizeObserver | null = null
let isUnmounted = false
let isDrawing = false
let isDraggingSplit = false
let activePointerId: number | null = null
let brushCanvasEpoch = 0
let dabs: ShowcaseDab[] = []
let userRecordedStrokes: ShowcaseDab[][] = []
let activeUserStroke: ShowcaseDab[] | null = null
let strokeDistance = 0
let lastDabPos: { x: number, y: number } | null = null
let lastEffectivePressure: number | null = null
let livePointer: { x: number, y: number } | null = null
let activePointerType = 'mouse'
let activeBrushKind: BrushKind = 'spectrum'
let activeStabilizer: Stabilizer | null = null
let activeEngine: BrushEngine | null = null
let brushCore: BrushCoreModule | null = null
let brushCorePromise: Promise<BrushCoreModule | null> | null = null
let committedBrushCanvas: HTMLCanvasElement | null = null
let committedBrushDpr = 0
let demoIndex = 0
let demoPath: DemoSample[] = []
let demoActive = false
let demoLastTime = 0
let timelapseLastTime = 0
let exportLastTime = 0
let hasVisitedTimelapse = false
let splitAnimTarget: number | null = null
let mcpBaseCanvas: HTMLCanvasElement | null = null
let mcpProposalCanvas: HTMLCanvasElement | null = null
let reducedMotion = false

async function loadBrushCore(): Promise<BrushCoreModule | null> {
  if (brushCore)
    return brushCore
  if (!brushCorePromise) {
    brushCoreStatus.value = 'loading'
    brushCorePromise = import('../utils/brushCore')
      .then((mod) => {
        brushCore = mod
        brushCoreStatus.value = 'ready'
        return mod
      })
      .catch(() => {
        brushCorePromise = null
        brushCoreStatus.value = 'error'
        return null
      })
  }
  return brushCorePromise
}

function sai2LevelForPreset(preset: StabilizerPreset): number {
  if (preset === 's0')
    return 0
  if (preset === 's4')
    return 19
  return 22
}

const activeExportPreset = computed(() =>
  copy.value.exportPresets.find(preset => preset.id === exportPreset.value) ?? copy.value.exportPresets[0]!,
)

const activeStageLabel = computed(() => {
  const p = timelapseProgress.value
  const stages = copy.value.stages
  if (p < 18)
    return stages[0]
  if (p < 42)
    return stages[1]
  if (p < 68)
    return stages[2]
  if (p < 86)
    return stages[3]
  return stages[4]
})

interface TrajectoryPoint2D {
  x: number
  y: number
}

interface TrajectoryStep {
  startPct: number
  endPct: number
  kind: 'stroke' | 'wash'
  pts: TrajectoryPoint2D[]
  strokeStyle?: string
  lineWidth?: number
  dash?: number[]
  drawWash?: (ctx: CanvasRenderingContext2D, alpha: number) => void
}

function sampleCirclePts(cx: number, cy: number, r: number, steps: number, startAngle = -Math.PI / 2): TrajectoryPoint2D[] {
  const pts: TrajectoryPoint2D[] = []
  for (let i = 0; i <= steps; i++) {
    const a = startAngle + (i / steps) * Math.PI * 2
    pts.push({ x: cx + Math.cos(a) * r, y: cy + Math.sin(a) * r })
  }
  return pts
}

function sampleQuadPts(x0: number, y0: number, cx0: number, cy0: number, x1: number, y1: number, steps: number): TrajectoryPoint2D[] {
  const pts: TrajectoryPoint2D[] = []
  for (let i = 0; i <= steps; i++) {
    const t = i / steps
    const inv = 1 - t
    pts.push({
      x: inv * inv * x0 + 2 * inv * t * cx0 + t * t * x1,
      y: inv * inv * y0 + 2 * inv * t * cy0 + t * t * y1,
    })
  }
  return pts
}

function sampleCubicPts(
  x0: number,
  y0: number,
  c1x: number,
  c1y: number,
  c2x: number,
  c2y: number,
  x1: number,
  y1: number,
  steps: number,
): TrajectoryPoint2D[] {
  const pts: TrajectoryPoint2D[] = []
  for (let i = 0; i <= steps; i++) {
    const t = i / steps
    const inv = 1 - t
    pts.push({
      x: inv ** 3 * x0 + 3 * inv ** 2 * t * c1x + 3 * inv * t ** 2 * c2x + t ** 3 * x1,
      y: inv ** 3 * y0 + 3 * inv ** 2 * t * c1y + 3 * inv * t ** 2 * c2y + t ** 3 * y1,
    })
  }
  return pts
}

function sampleZigZagWashPts(x0: number, y0: number, x1: number, y1: number, passes: number, stepsPerPass: number): TrajectoryPoint2D[] {
  const pts: TrajectoryPoint2D[] = []
  for (let p = 0; p < passes; p++) {
    const rowT0 = p / passes
    const rowT1 = (p + 1) / passes
    const leftToRight = p % 2 === 0
    for (let s = 0; s <= stepsPerPass; s++) {
      const colT = s / stepsPerPass
      const u = leftToRight ? colT : 1 - colT
      const v = rowT0 + (rowT1 - rowT0) * colT * 0.6
      pts.push({
        x: x0 + (x1 - x0) * u,
        y: y0 + (y1 - y0) * v,
      })
    }
  }
  return pts
}

function buildDemoTrajectorySteps(): TrajectoryStep[] {
  const cx = LOGICAL_WIDTH / 2
  const cy = LOGICAL_HEIGHT / 2 + 12

  return [
    // Stage 0: Rough construction (0..18%)
    {
      startPct: 0,
      endPct: 11,
      kind: 'stroke',
      pts: sampleCirclePts(cx, cy - 16, 118, 84),
      strokeStyle: 'rgba(6, 182, 212, 0.45)',
      lineWidth: 1.4,
      dash: [5, 4],
    },
    {
      startPct: 11,
      endPct: 18,
      kind: 'stroke',
      pts: sampleQuadPts(cx - 160, cy + 84, cx, cy + 54, cx + 160, cy + 84, 52),
      strokeStyle: 'rgba(6, 182, 212, 0.45)',
      lineWidth: 1.4,
      dash: [5, 4],
    },
    // Stage 2 base fills (rendered underneath lineart once reached; drawn smoothly across 42..68%)
    {
      startPct: 42,
      endPct: 50,
      kind: 'wash',
      pts: sampleZigZagWashPts(cx - 96, cy - 110, cx + 96, cy + 72, 4, 20),
      drawWash: (ctx, alpha) => {
        ctx.save()
        ctx.globalAlpha = alpha
        const sky = ctx.createLinearGradient(cx - 140, cy - 140, cx + 140, cy + 120)
        sky.addColorStop(0, '#dbeafe')
        sky.addColorStop(0.55, '#cffafe')
        sky.addColorStop(1, '#dcfce7')
        ctx.fillStyle = sky
        ctx.beginPath()
        ctx.arc(cx, cy - 16, 118, 0, Math.PI * 2)
        ctx.fill()
        ctx.restore()
      },
    },
    {
      startPct: 50,
      endPct: 57,
      kind: 'wash',
      pts: sampleZigZagWashPts(cx - 88, cy - 42, cx + 88, cy + 88, 3, 20),
      drawWash: (ctx, alpha) => {
        ctx.save()
        ctx.globalAlpha = alpha
        ctx.fillStyle = '#60a5fa'
        ctx.beginPath()
        ctx.moveTo(cx - 116, cy + 16)
        ctx.quadraticCurveTo(cx - 42, cy - 82, cx + 12, cy - 18)
        ctx.quadraticCurveTo(cx + 68, cy - 68, cx + 116, cy + 20)
        ctx.arc(cx, cy - 16, 118, 0.25, Math.PI - 0.25, false)
        ctx.closePath()
        ctx.fill()
        ctx.restore()
      },
    },
    {
      startPct: 57,
      endPct: 61,
      kind: 'wash',
      pts: sampleCirclePts(cx + 46, cy - 66, 20, 32),
      drawWash: (ctx, alpha) => {
        ctx.save()
        ctx.globalAlpha = alpha
        ctx.fillStyle = '#facc15'
        ctx.beginPath()
        ctx.arc(cx + 46, cy - 66, 24, 0, Math.PI * 2)
        ctx.fill()
        ctx.restore()
      },
    },
    {
      startPct: 61,
      endPct: 68,
      kind: 'stroke',
      pts: sampleCubicPts(cx - 150, cy + 78, cx - 60, cy + 36, cx + 52, cy + 114, cx + 152, cy + 62, 64),
      strokeStyle: '#ec4899',
      lineWidth: 16,
    },
    // Stage 3: Multiply shadows (68..86%)
    {
      startPct: 68,
      endPct: 78,
      kind: 'wash',
      pts: sampleZigZagWashPts(cx - 60, cy - 84, cx + 100, cy + 88, 3, 18),
      drawWash: (ctx, alpha) => {
        ctx.save()
        ctx.globalAlpha = alpha
        ctx.globalCompositeOperation = 'multiply'
        const shade = ctx.createLinearGradient(cx - 100, cy - 120, cx + 110, cy + 110)
        shade.addColorStop(0, 'rgba(255, 255, 255, 0)')
        shade.addColorStop(0.55, 'rgba(37, 99, 235, 0.28)')
        shade.addColorStop(1, 'rgba(30, 58, 138, 0.48)')
        ctx.fillStyle = shade
        ctx.beginPath()
        ctx.arc(cx, cy - 16, 118, 0, Math.PI * 2)
        ctx.fill()
        ctx.restore()
      },
    },
    {
      startPct: 78,
      endPct: 86,
      kind: 'wash',
      pts: sampleQuadPts(cx - 90, cy + 48, cx - 8, cy - 16, cx + 92, cy + 38, 42),
      drawWash: (ctx, alpha) => {
        ctx.save()
        ctx.globalAlpha = alpha
        ctx.globalCompositeOperation = 'multiply'
        ctx.fillStyle = 'rgba(37, 99, 235, 0.26)'
        ctx.beginPath()
        ctx.moveTo(cx - 95, cy + 52)
        ctx.quadraticCurveTo(cx - 12, cy - 26, cx + 96, cy + 38)
        ctx.arc(cx, cy - 16, 118, 0.45, Math.PI - 0.45, false)
        ctx.closePath()
        ctx.fill()
        ctx.restore()
      },
    },
    // Stage 1: Clean lineart (18..42%) — kept crisp over washes
    {
      startPct: 18,
      endPct: 29,
      kind: 'stroke',
      pts: sampleCirclePts(cx, cy - 16, 118, 84),
      strokeStyle: '#0f172a',
      lineWidth: 2.6,
    },
    {
      startPct: 29,
      endPct: 37,
      kind: 'stroke',
      pts: [
        ...sampleQuadPts(cx - 116, cy + 16, cx - 42, cy - 82, cx + 12, cy - 18, 36),
        ...sampleQuadPts(cx + 12, cy - 18, cx + 68, cy - 68, cx + 116, cy + 20, 36).slice(1),
      ],
      strokeStyle: '#0f172a',
      lineWidth: 2.6,
    },
    {
      startPct: 37,
      endPct: 42,
      kind: 'stroke',
      pts: sampleCirclePts(cx + 46, cy - 66, 24, 36),
      strokeStyle: '#0f172a',
      lineWidth: 2.6,
    },
    // Stage 4: Rim glow & crisp highlights (86..100%)
    {
      startPct: 86,
      endPct: 93,
      kind: 'wash',
      pts: sampleCirclePts(cx + 46, cy - 66, 48, 36),
      drawWash: (ctx, alpha) => {
        ctx.save()
        ctx.globalAlpha = alpha
        const rim = ctx.createRadialGradient(cx + 46, cy - 66, 8, cx + 46, cy - 66, 78)
        rim.addColorStop(0, 'rgba(250, 204, 21, 0.55)')
        rim.addColorStop(0.45, 'rgba(255, 107, 74, 0.25)')
        rim.addColorStop(1, 'rgba(255, 107, 74, 0)')
        ctx.fillStyle = rim
        ctx.beginPath()
        ctx.arc(cx + 46, cy - 66, 78, 0, Math.PI * 2)
        ctx.fill()
        ctx.restore()
      },
    },
    {
      startPct: 93,
      endPct: 100,
      kind: 'stroke',
      pts: sampleQuadPts(cx - 40, cy - 49, cx - 10, cy - 52, cx + 12, cy - 18, 36),
      strokeStyle: '#fffbeb',
      lineWidth: 3,
    },
  ]
}

const DEMO_TRAJECTORY_STEPS = buildDemoTrajectorySteps()
const DEMO_TRAJECTORY_POINTS = DEMO_TRAJECTORY_STEPS.reduce((sum, step) => sum + step.pts.length, 0)

const activeTrajectoryPointCount = computed(() =>
  timelapseSource.value === 'user' && userPointCount.value > 0
    ? userPointCount.value
    : DEMO_TRAJECTORY_POINTS,
)

const compressedTrajectoryKb = computed(() =>
  Math.max(0.1, (activeTrajectoryPointCount.value * 2.4) / 1024).toFixed(1),
)

function buildDemoPath(): DemoSample[] {
  const pts: DemoSample[] = []
  const count = 160
  for (let i = 0; i <= count; i++) {
    const t = i / count
    const x = 110 + t * 640
    const wave = Math.sin(t * Math.PI * 2.15) * 92
    const loop = Math.sin(t * Math.PI * 4.3) * 24 * Math.sin(t * Math.PI)
    const y = 212 - wave + loop
    const pressure = 0.25 + 0.75 * Math.sin(t * Math.PI)
    pts.push({ x, y, pressure, time: i * 10 })
  }
  return pts
}

function hexToRgb(hex: string): [number, number, number] {
  const clean = hex.replace('#', '')
  const n = Number.parseInt(clean, 16)
  return [(n >> 16) & 255, (n >> 8) & 255, n & 255]
}

function sampleSpectrumColor(dist: number): string {
  const scaled = ((dist / 95) % SPECTRUM.length + SPECTRUM.length) % SPECTRUM.length
  const idx = Math.floor(scaled)
  const next = (idx + 1) % SPECTRUM.length
  const frac = scaled - idx
  const [r0, g0, b0] = hexToRgb(SPECTRUM[idx]!)
  const [r1, g1, b1] = hexToRgb(SPECTRUM[next]!)
  const r = Math.round(r0 + (r1 - r0) * frac)
  const g = Math.round(g0 + (g1 - g0) * frac)
  const b = Math.round(b0 + (b1 - b0) * frac)
  return `rgb(${r}, ${g}, ${b})`
}

function colorForKind(kind: BrushKind, dist: number): { color: string, alpha: number, baseSize: number } {
  switch (kind) {
    case 'spectrum':
      return { color: sampleSpectrumColor(dist), alpha: 0.94, baseSize: 18 }
    case 'ink':
      return { color: '#18181b', alpha: 0.96, baseSize: 9 }
    case 'watercolor':
      return { color: sampleSpectrumColor(dist * 0.65), alpha: 0.24, baseSize: 28 }
    case 'calligraphy':
      return { color: '#1e293b', alpha: 0.95, baseSize: 22 }
  }
}

function createShowcaseEngine(core: BrushCoreModule, kind: BrushKind): BrushEngine {
  const { SimpleBrushEngine, CalligraphyEngine } = core
  switch (kind) {
    case 'spectrum':
      return new SimpleBrushEngine({
        spacingRatio: 0.22,
        minSizeRatio: 0.22,
        maxSizeRatio: 1,
        hardness: 0.08,
        taperIn: 14,
        taperOut: 0,
        taperMinFactor: 0.12,
      })
    case 'ink':
      return new SimpleBrushEngine({
        spacingRatio: 0.18,
        minSizeRatio: 0.15,
        maxSizeRatio: 1,
        hardness: 0.05,
        sizeCurve: 'ease-in',
        taperIn: 10,
        taperOut: 0,
        taperMinFactor: 0.1,
      })
    case 'watercolor':
      return new SimpleBrushEngine({
        spacingRatio: 0.28,
        minSizeRatio: 0.42,
        maxSizeRatio: 1,
        hardness: 0.72,
        taperIn: 10,
        taperOut: 0,
        taperMinFactor: 0.25,
      })
    case 'calligraphy':
      return new CalligraphyEngine({
        bufferSize: 3,
        spacingRatio: 0.22,
        minSizeRatio: 0.14,
        maxSizeRatio: 1,
        taperOutSteps: 6,
        taperMinFactor: 0.08,
        hardness: 0.15,
      })
  }
}

function drawPaperBackdrop(ctx: CanvasRenderingContext2D): void {
  ctx.save()
  ctx.fillStyle = '#ffffff'
  ctx.fillRect(0, 0, LOGICAL_WIDTH, LOGICAL_HEIGHT)

  // Subtle 24px registration dots on paper
  ctx.fillStyle = 'rgba(15, 23, 42, 0.08)'
  for (let y = 24; y < LOGICAL_HEIGHT; y += 24) {
    for (let x = 24; x < LOGICAL_WIDTH; x += 24)
      ctx.fillRect(x, y, 1.2, 1.2)
  }
  ctx.restore()
}

function drawDab(ctx: CanvasRenderingContext2D, dab: ShowcaseDab): void {
  const radius = Math.max(0.5, dab.radius)
  ctx.save()
  ctx.globalAlpha = dab.alpha

  if (dab.hardness > 0.15) {
    const innerR = radius * Math.max(0, 1 - dab.hardness)
    const grad = ctx.createRadialGradient(dab.x, dab.y, innerR, dab.x, dab.y, radius)
    grad.addColorStop(0, dab.color)
    grad.addColorStop(1, 'rgba(255, 255, 255, 0)')
    ctx.fillStyle = grad
    ctx.beginPath()
    ctx.arc(dab.x, dab.y, radius, 0, Math.PI * 2)
    ctx.fill()
  }
  else {
    ctx.fillStyle = dab.color
    ctx.beginPath()
    if (dab.kind === 'calligraphy') {
      const rx = radius
      const ry = Math.max(0.6, radius * dab.roundness)
      ctx.ellipse(dab.x, dab.y, rx, ry, dab.rotation, 0, Math.PI * 2)
    }
    else {
      ctx.arc(dab.x, dab.y, radius, 0, Math.PI * 2)
    }
    ctx.fill()
  }

  ctx.restore()
}

function drawStabilizerOverlay(ctx: CanvasRenderingContext2D): void {
  const guide = activeStabilizer?.guideSegment()
  const nib = guide?.[0] ?? livePointer
  if (!nib && !livePointer)
    return

  ctx.save()

  if (guide) {
    ctx.strokeStyle = '#2563eb'
    ctx.lineWidth = 1.5
    ctx.setLineDash([4, 3])
    ctx.beginPath()
    ctx.moveTo(guide[0].x, guide[0].y)
    ctx.lineTo(guide[1].x, guide[1].y)
    ctx.stroke()
  }

  ctx.setLineDash([])
  if (nib) {
    ctx.strokeStyle = 'rgba(15, 23, 42, 0.72)'
    ctx.lineWidth = 1.25
    ctx.beginPath()
    ctx.arc(nib.x, nib.y, 7, 0, Math.PI * 2)
    ctx.stroke()
  }

  if (livePointer) {
    ctx.fillStyle = '#2563eb'
    ctx.beginPath()
    ctx.arc(livePointer.x, livePointer.y, 3.5, 0, Math.PI * 2)
    ctx.fill()
  }

  ctx.restore()
}

function renderArtworkScene(
  ctx: CanvasRenderingContext2D,
  options: {
    sketch?: boolean
    lineart?: boolean
    flatColor?: boolean
    shadow?: boolean
    glow?: boolean
    rulers?: boolean
  },
): void {
  drawPaperBackdrop(ctx)

  const cx = LOGICAL_WIDTH / 2
  const cy = LOGICAL_HEIGHT / 2 + 12

  if (options.sketch) {
    ctx.save()
    ctx.strokeStyle = 'rgba(6, 182, 212, 0.42)'
    ctx.lineWidth = 1.4
    ctx.setLineDash([5, 4])
    ctx.beginPath()
    ctx.arc(cx, cy - 16, 118, 0, Math.PI * 2)
    ctx.stroke()
    ctx.beginPath()
    ctx.moveTo(cx - 160, cy + 84)
    ctx.quadraticCurveTo(cx, cy + 54, cx + 160, cy + 84)
    ctx.stroke()
    ctx.restore()
  }

  if (options.flatColor) {
    ctx.save()
    // Soft sky halo
    const sky = ctx.createLinearGradient(cx - 140, cy - 140, cx + 140, cy + 120)
    sky.addColorStop(0, '#dbeafe')
    sky.addColorStop(0.55, '#cffafe')
    sky.addColorStop(1, '#dcfce7')
    ctx.fillStyle = sky
    ctx.beginPath()
    ctx.arc(cx, cy - 16, 118, 0, Math.PI * 2)
    ctx.fill()

    // Stylised mountain & ribbon hills
    ctx.fillStyle = '#60a5fa'
    ctx.beginPath()
    ctx.moveTo(cx - 116, cy + 16)
    ctx.quadraticCurveTo(cx - 42, cy - 82, cx + 12, cy - 18)
    ctx.quadraticCurveTo(cx + 68, cy - 68, cx + 116, cy + 20)
    ctx.arc(cx, cy - 16, 118, 0.25, Math.PI - 0.25, false)
    ctx.closePath()
    ctx.fill()

    // Warm sun / palette orb
    ctx.fillStyle = '#facc15'
    ctx.beginPath()
    ctx.arc(cx + 46, cy - 66, 24, 0, Math.PI * 2)
    ctx.fill()

    // Painterly brush ribbon foreground
    ctx.strokeStyle = '#ec4899'
    ctx.lineWidth = 16
    ctx.lineCap = 'round'
    ctx.beginPath()
    ctx.moveTo(cx - 150, cy + 78)
    ctx.bezierCurveTo(cx - 60, cy + 36, cx + 52, cy + 114, cx + 152, cy + 62)
    ctx.stroke()
    ctx.restore()
  }

  if (options.shadow) {
    ctx.save()
    ctx.globalCompositeOperation = 'multiply'
    const shade = ctx.createLinearGradient(cx - 100, cy - 120, cx + 110, cy + 110)
    shade.addColorStop(0, 'rgba(255, 255, 255, 0)')
    shade.addColorStop(0.55, 'rgba(37, 99, 235, 0.28)')
    shade.addColorStop(1, 'rgba(30, 58, 138, 0.48)')
    ctx.fillStyle = shade
    ctx.beginPath()
    ctx.arc(cx, cy - 16, 118, 0, Math.PI * 2)
    ctx.fill()

    // Crisp cel shadow across lower ridge
    ctx.fillStyle = 'rgba(37, 99, 235, 0.26)'
    ctx.beginPath()
    ctx.moveTo(cx - 95, cy + 52)
    ctx.quadraticCurveTo(cx - 12, cy - 26, cx + 96, cy + 38)
    ctx.arc(cx, cy - 16, 118, 0.45, Math.PI - 0.45, false)
    ctx.closePath()
    ctx.fill()
    ctx.restore()
  }

  if (options.lineart) {
    ctx.save()
    ctx.strokeStyle = '#0f172a'
    ctx.lineWidth = 2.6
    ctx.lineCap = 'round'
    ctx.lineJoin = 'round'

    ctx.beginPath()
    ctx.arc(cx, cy - 16, 118, 0, Math.PI * 2)
    ctx.stroke()

    ctx.beginPath()
    ctx.moveTo(cx - 116, cy + 16)
    ctx.quadraticCurveTo(cx - 42, cy - 82, cx + 12, cy - 18)
    ctx.quadraticCurveTo(cx + 68, cy - 68, cx + 116, cy + 20)
    ctx.stroke()

    ctx.beginPath()
    ctx.arc(cx + 46, cy - 66, 24, 0, Math.PI * 2)
    ctx.stroke()
    ctx.restore()
  }

  if (options.glow) {
    ctx.save()
    // Rim highlight on sun & ridge
    const rim = ctx.createRadialGradient(cx + 46, cy - 66, 8, cx + 46, cy - 66, 78)
    rim.addColorStop(0, 'rgba(250, 204, 21, 0.55)')
    rim.addColorStop(0.45, 'rgba(255, 107, 74, 0.25)')
    rim.addColorStop(1, 'rgba(255, 107, 74, 0)')
    ctx.fillStyle = rim
    ctx.beginPath()
    ctx.arc(cx + 46, cy - 66, 78, 0, Math.PI * 2)
    ctx.fill()

    // Crisp rim highlight stroke
    ctx.strokeStyle = '#fffbeb'
    ctx.lineWidth = 3
    ctx.lineCap = 'round'
    ctx.beginPath()
    ctx.moveTo(cx - 40, cy - 49)
    ctx.quadraticCurveTo(cx - 10, cy - 52, cx + 12, cy - 18)
    ctx.stroke()
    ctx.restore()
  }

  if (options.rulers) {
    ctx.save()
    ctx.fillStyle = 'rgba(15, 23, 42, 0.04)'
    ctx.fillRect(0, 0, LOGICAL_WIDTH, 20)
    ctx.fillRect(0, 0, 24, LOGICAL_HEIGHT)
    ctx.strokeStyle = 'rgba(15, 23, 42, 0.16)'
    ctx.lineWidth = 1
    ctx.beginPath()
    ctx.moveTo(0, 20.5)
    ctx.lineTo(LOGICAL_WIDTH, 20.5)
    ctx.moveTo(24.5, 0)
    ctx.lineTo(24.5, LOGICAL_HEIGHT)
    ctx.stroke()
    ctx.fillStyle = 'rgba(15, 23, 42, 0.45)'
    ctx.font = '10px ui-monospace, SFMono-Regular, monospace'
    for (let x = 100; x < LOGICAL_WIDTH; x += 100) {
      ctx.fillText(String(x), x + 2, 13)
      ctx.fillRect(x, 15, 1, 5)
    }
    ctx.restore()
  }
}

function ensureMcpLayers(): void {
  if (typeof document === 'undefined')
    return
  if (!mcpBaseCanvas) {
    mcpBaseCanvas = document.createElement('canvas')
    mcpBaseCanvas.width = LOGICAL_WIDTH
    mcpBaseCanvas.height = LOGICAL_HEIGHT
    const bCtx = mcpBaseCanvas.getContext('2d')
    if (bCtx) {
      renderArtworkScene(bCtx, {
        sketch: false,
        flatColor: true,
        lineart: true,
        shadow: false,
        glow: false,
        rulers: true,
      })
    }
  }
  if (!mcpProposalCanvas) {
    mcpProposalCanvas = document.createElement('canvas')
    mcpProposalCanvas.width = LOGICAL_WIDTH
    mcpProposalCanvas.height = LOGICAL_HEIGHT
    const pCtx = mcpProposalCanvas.getContext('2d')
    if (pCtx) {
      renderArtworkScene(pCtx, {
        sketch: false,
        flatColor: true,
        lineart: true,
        shadow: true,
        glow: true,
        rulers: true,
      })
    }
  }
}

function drawReplayCursor(ctx: CanvasRenderingContext2D, x: number, y: number): void {
  ctx.save()
  ctx.fillStyle = 'rgba(37, 99, 235, 0.14)'
  ctx.beginPath()
  ctx.arc(x, y, 10, 0, Math.PI * 2)
  ctx.fill()

  ctx.strokeStyle = '#2563eb'
  ctx.lineWidth = 1.6
  ctx.beginPath()
  ctx.arc(x, y, 6.5, 0, Math.PI * 2)
  ctx.stroke()

  ctx.fillStyle = '#2563eb'
  ctx.beginPath()
  ctx.arc(x, y, 2.3, 0, Math.PI * 2)
  ctx.fill()
  ctx.restore()
}

function samplePointAlongPts(pts: TrajectoryPoint2D[], t: number): TrajectoryPoint2D | null {
  if (pts.length === 0)
    return null
  const clamped = Math.max(0, Math.min(1, t))
  const scaled = clamped * (pts.length - 1)
  const idx = Math.floor(scaled)
  const next = Math.min(pts.length - 1, idx + 1)
  const frac = scaled - idx
  const p0 = pts[idx]!
  const p1 = pts[next]!
  return {
    x: p0.x + (p1.x - p0.x) * frac,
    y: p0.y + (p1.y - p0.y) * frac,
  }
}

function drawPartialStrokeStep(
  ctx: CanvasRenderingContext2D,
  step: TrajectoryStep,
  fraction: number,
): TrajectoryPoint2D | null {
  if (fraction <= 0 || step.pts.length < 2)
    return null

  const exactPos = Math.min(step.pts.length - 1, fraction * (step.pts.length - 1))
  const lastIdx = Math.floor(exactPos)
  const frac = exactPos - lastIdx
  const head = samplePointAlongPts(step.pts, fraction)

  ctx.save()
  ctx.strokeStyle = step.strokeStyle ?? '#0f172a'
  ctx.lineWidth = step.lineWidth ?? 2
  ctx.lineCap = 'round'
  ctx.lineJoin = 'round'
  if (step.dash)
    ctx.setLineDash(step.dash)

  ctx.beginPath()
  ctx.moveTo(step.pts[0]!.x, step.pts[0]!.y)
  for (let i = 1; i <= lastIdx; i++)
    ctx.lineTo(step.pts[i]!.x, step.pts[i]!.y)
  if (head && frac > 0)
    ctx.lineTo(head.x, head.y)
  ctx.stroke()
  ctx.restore()

  return head
}

function renderDemoTrajectoryAt(ctx: CanvasRenderingContext2D, progress: number): TrajectoryPoint2D | null {
  drawPaperBackdrop(ctx)

  let activeHead: TrajectoryPoint2D | null = null
  const fadeOutSketch = progress >= 56

  for (const step of DEMO_TRAJECTORY_STEPS) {
    if (progress <= step.startPct)
      continue
    if (fadeOutSketch && step.endPct <= 18)
      continue

    const span = Math.max(1, step.endPct - step.startPct)
    const frac = Math.max(0, Math.min(1, (progress - step.startPct) / span))

    if (step.kind === 'wash' && step.drawWash) {
      step.drawWash(ctx, frac)
      if (frac > 0 && frac < 1)
        activeHead = samplePointAlongPts(step.pts, frac)
    }
    else {
      const tip = drawPartialStrokeStep(ctx, step, frac)
      if (frac > 0 && frac < 1 && tip)
        activeHead = tip
    }
  }

  return activeHead
}

function renderUserTrajectoryAt(ctx: CanvasRenderingContext2D, progress: number): TrajectoryPoint2D | null {
  drawPaperBackdrop(ctx)
  const allDabs = userRecordedStrokes.flat()
  if (allDabs.length === 0)
    return null

  const visibleCount = Math.max(0, Math.min(allDabs.length, Math.round((progress / 100) * allDabs.length)))
  for (let i = 0; i < visibleCount; i++)
    drawDab(ctx, allDabs[i]!)

  if (visibleCount > 0 && visibleCount < allDabs.length) {
    const dab = allDabs[visibleCount - 1]!
    return { x: dab.x, y: dab.y }
  }
  return null
}

function currentDisplayDpr(): number {
  return typeof window !== 'undefined' ? Math.min(window.devicePixelRatio || 1, 2) : 1
}

function ensureCommittedBrushCanvas(dpr: number, replayExisting: boolean): CanvasRenderingContext2D | null {
  if (typeof document === 'undefined')
    return null
  if (!committedBrushCanvas)
    committedBrushCanvas = document.createElement('canvas')

  const targetW = Math.round(LOGICAL_WIDTH * dpr)
  const targetH = Math.round(LOGICAL_HEIGHT * dpr)
  const needsResize = committedBrushCanvas.width !== targetW
    || committedBrushCanvas.height !== targetH
    || committedBrushDpr !== dpr

  if (needsResize) {
    committedBrushCanvas.width = targetW
    committedBrushCanvas.height = targetH
    committedBrushDpr = dpr
  }

  const cCtx = committedBrushCanvas.getContext('2d')
  if (!cCtx)
    return null

  if (needsResize || !replayExisting) {
    cCtx.save()
    cCtx.setTransform(dpr, 0, 0, dpr, 0, 0)
    drawPaperBackdrop(cCtx)
    if (replayExisting) {
      for (const dab of dabs)
        drawDab(cCtx, dab)
    }
    cCtx.restore()
  }
  return cCtx
}

function resetCommittedBrushCanvas(): void {
  const dpr = currentDisplayDpr()
  ensureCommittedBrushCanvas(dpr, false)
}

function effectivePressureForDab(kind: BrushKind, radius: number): number | null {
  if (kind !== 'spectrum' && kind !== 'ink')
    return null
  const { baseSize } = colorForKind(kind, 0)
  const maxRadius = baseSize / 2
  const minRatio = kind === 'spectrum' ? 0.22 : 0.15
  const minRadius = minRatio * maxRadius
  const span = Math.max(1e-4, maxRadius - minRadius)
  const factor = Math.max(0, Math.min(1, (radius - minRadius) / span))
  return kind === 'ink' ? Math.sqrt(factor) : factor
}

function stampDabOnCommittedCanvas(dab: ShowcaseDab): void {
  const dpr = currentDisplayDpr()
  const cCtx = ensureCommittedBrushCanvas(dpr, true)
  if (!cCtx)
    return
  cCtx.save()
  cCtx.setTransform(dpr, 0, 0, dpr, 0, 0)
  drawDab(cCtx, dab)
  cCtx.restore()
}

function drawFrame(): void {
  const canvas = canvasRef.value
  if (!canvas)
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return

  const dpr = currentDisplayDpr()
  const targetW = Math.round(LOGICAL_WIDTH * dpr)
  const targetH = Math.round(LOGICAL_HEIGHT * dpr)
  if (canvas.width !== targetW || canvas.height !== targetH) {
    canvas.width = targetW
    canvas.height = targetH
  }

  ctx.save()
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)

  if (mode.value === 'brush') {
    ensureCommittedBrushCanvas(dpr, true)
    if (committedBrushCanvas)
      ctx.drawImage(committedBrushCanvas, 0, 0, LOGICAL_WIDTH, LOGICAL_HEIGHT)
    else
      drawPaperBackdrop(ctx)
    drawStabilizerOverlay(ctx)
  }
  else if (mode.value === 'mcp') {
    ensureMcpLayers()
    if (mcpBaseCanvas && mcpProposalCanvas) {
      const splitX = (splitPercent.value / 100) * LOGICAL_WIDTH
      if (splitX > 0) {
        ctx.save()
        ctx.beginPath()
        ctx.rect(0, 0, splitX, LOGICAL_HEIGHT)
        ctx.clip()
        ctx.drawImage(mcpBaseCanvas, 0, 0)
        ctx.restore()
      }
      if (splitX < LOGICAL_WIDTH) {
        ctx.save()
        ctx.beginPath()
        ctx.rect(splitX, 0, LOGICAL_WIDTH - splitX, LOGICAL_HEIGHT)
        ctx.clip()
        ctx.drawImage(mcpProposalCanvas, 0, 0)
        ctx.restore()
      }

      // Curtain divider
      ctx.save()
      ctx.strokeStyle = '#2563eb'
      ctx.lineWidth = 2
      ctx.beginPath()
      ctx.moveTo(splitX, 0)
      ctx.lineTo(splitX, LOGICAL_HEIGHT)
      ctx.stroke()

      ctx.fillStyle = '#2563eb'
      ctx.beginPath()
      ctx.arc(splitX, LOGICAL_HEIGHT / 2, 13, 0, Math.PI * 2)
      ctx.fill()
      ctx.fillStyle = '#ffffff'
      ctx.font = 'bold 11px ui-sans-serif, system-ui, sans-serif'
      ctx.textAlign = 'center'
      ctx.textBaseline = 'middle'
      ctx.fillText('⇄', splitX, LOGICAL_HEIGHT / 2 + 0.5)
      ctx.restore()
    }
  }
  else {
    const p = timelapseProgress.value
    const head = timelapseSource.value === 'user' && userRecordedStrokes.length > 0
      ? renderUserTrajectoryAt(ctx, p)
      : renderDemoTrajectoryAt(ctx, p)
    if (head && p > 0 && p < 100) {
      drawReplayCursor(ctx, head.x, head.y)
      pointerCoords.value = { x: Math.round(head.x), y: Math.round(head.y) }
    }
  }

  ctx.restore()
}

function emitDabs(engineDabs: BrushDab[], kind: BrushKind): void {
  for (const dab of engineDabs) {
    if (lastDabPos)
      strokeDistance += Math.hypot(dab.x - lastDabPos.x, dab.y - lastDabPos.y)
    lastDabPos = { x: dab.x, y: dab.y }
    const effP = effectivePressureForDab(kind, dab.radius)
    if (effP !== null)
      lastEffectivePressure = effP

    const { color, alpha } = colorForKind(kind, strokeDistance)
    const out: ShowcaseDab = {
      x: dab.x,
      y: dab.y,
      radius: dab.radius,
      color,
      alpha: Math.max(0.04, Math.min(1, dab.opacity * alpha)),
      hardness: dab.hardness ?? 0,
      rotation: dab.rotation ?? -Math.PI / 5,
      roundness: dab.roundness ?? (kind === 'calligraphy' ? 0.55 : 1),
      kind,
    }
    // Ensure backing canvas is up-to-date before pushing `out` so a DPR rebuild
    // never replays `out` and then stamps it a second time.
    const dpr = currentDisplayDpr()
    ensureCommittedBrushCanvas(dpr, true)
    dabs.push(out)
    stampDabOnCommittedCanvas(out)
    if (isDrawing && activeUserStroke) {
      activeUserStroke.push(out)
      userPointCount.value += 1
    }
  }
}

function beginStrokeSession(core: BrushCoreModule, kind: BrushKind, pointerType: string): void {
  strokeDistance = 0
  lastDabPos = null
  lastEffectivePressure = null
  activePointerType = pointerType
  activeBrushKind = kind
  activeStabilizer = core.Stabilizer.fromSai2Level(sai2LevelForPreset(stabilizer.value))
  activeEngine = createShowcaseEngine(core, kind)
  const { baseSize } = colorForKind(kind, 0)
  activeEngine.beginStroke({
    color: { r: 0, g: 0, b: 0, a: 1 },
    baseSize,
  })
}

function pushStrokeSample(x: number, y: number, pressure: number, time: number, hasPressure: boolean): void {
  livePointer = { x, y }
  pointerCoords.value = { x: Math.round(x), y: Math.round(y) }
  if (!activeStabilizer || !activeEngine)
    return

  for (const pt of activeStabilizer.push({ x, y, pressure, time, hasPressure }))
    emitDabs(activeEngine.addPoint(pt), activeBrushKind)
}

function finishStrokeSession(): void {
  if (!activeStabilizer || !activeEngine) {
    livePointer = null
    return
  }

  const flushed = activeStabilizer.flush()
  const shouldTaperMouse = activePointerType === 'mouse'
    && (activeBrushKind === 'spectrum' || activeBrushKind === 'ink')
  const startP = lastEffectivePressure ?? flushed[0]?.pressure ?? 0.5
  const minP = Math.min(startP, 0.08)
  const count = flushed.length
  for (let i = 0; i < count; i++) {
    const pt = flushed[i]!
    const t = (i + 1) / count
    const inputPt = shouldTaperMouse
      ? {
          ...pt,
          pressure: startP + (minP - startP) * t,
          hasPressure: true,
        }
      : pt
    emitDabs(activeEngine.addPoint(inputPt), activeBrushKind)
  }

  emitDabs(activeEngine.endStroke(), activeBrushKind)
  activeStabilizer = null
  activeEngine = null
  livePointer = null
  lastDabPos = null
  lastEffectivePressure = null
}

function startDemoStroke(): void {
  const epoch = ++brushCanvasEpoch
  dabs = []
  resetCommittedBrushCanvas()
  strokeDistance = 0
  lastDabPos = null
  livePointer = null
  activeStabilizer = null
  activeEngine = null
  demoPath = buildDemoPath()
  demoIndex = 0

  if (!brushCore) {
    drawFrame()
    void loadBrushCore().then((core) => {
      if (core && !isUnmounted && epoch === brushCanvasEpoch && mode.value === 'brush' && !isDrawing)
        startDemoStroke()
    })
    return
  }

  beginStrokeSession(brushCore, brushKind.value, 'pen')

  if (reducedMotion) {
    for (const pt of demoPath)
      pushStrokeSample(pt.x, pt.y, pt.pressure, pt.time, true)
    finishStrokeSession()
    demoActive = false
    drawFrame()
    return
  }

  demoActive = true
  demoLastTime = performance.now()
  scheduleTick()
}

function clearBrushCanvas(): void {
  brushCanvasEpoch += 1
  demoActive = false
  isDrawing = false
  activePointerId = null
  dabs = []
  resetCommittedBrushCanvas()
  userRecordedStrokes = []
  activeUserStroke = null
  userStrokeCount.value = 0
  userPointCount.value = 0
  timelapseSource.value = 'demo'
  strokeDistance = 0
  lastDabPos = null
  livePointer = null
  activeStabilizer = null
  activeEngine = null
  drawFrame()
}

function toLogicalPoint(event: PointerEvent): { x: number, y: number } {
  const canvas = canvasRef.value
  if (!canvas)
    return { x: 0, y: 0 }
  const rect = canvas.getBoundingClientRect()
  const scaleX = rect.width > 0 ? LOGICAL_WIDTH / rect.width : 1
  const scaleY = rect.height > 0 ? LOGICAL_HEIGHT / rect.height : 1
  return {
    x: Math.max(0, Math.min(LOGICAL_WIDTH, (event.clientX - rect.left) * scaleX)),
    y: Math.max(0, Math.min(LOGICAL_HEIGHT, (event.clientY - rect.top) * scaleY)),
  }
}

function handlePointerDown(event: PointerEvent): void {
  const pt = toLogicalPoint(event)
  pointerCoords.value = { x: Math.round(pt.x), y: Math.round(pt.y) }

  if (mode.value === 'mcp') {
    if (activePointerId !== null && activePointerId !== event.pointerId)
      return
    activePointerId = event.pointerId
    isDraggingSplit = true
    splitAnimTarget = null
    proposalOutcome.value = 'pending'
    splitPercent.value = Math.round((pt.x / LOGICAL_WIDTH) * 100)
    canvasRef.value?.setPointerCapture?.(event.pointerId)
    drawFrame()
    return
  }

  if (mode.value !== 'brush')
    return

  if (activePointerId !== null && activePointerId !== event.pointerId)
    return

  if (!brushCore) {
    void loadBrushCore()
    return
  }

  brushCanvasEpoch += 1
  demoActive = false
  activePointerId = event.pointerId
  isDrawing = true
  activeUserStroke = []
  userRecordedStrokes.push(activeUserStroke)
  userStrokeCount.value = userRecordedStrokes.length
  beginStrokeSession(brushCore, brushKind.value, event.pointerType || 'mouse')
  const hasPressure = event.pointerType !== 'mouse' && event.pressure > 0
  const pressure = hasPressure ? Math.max(0.15, event.pressure) : 0.8
  pushStrokeSample(pt.x, pt.y, pressure, event.timeStamp, hasPressure)
  canvasRef.value?.setPointerCapture?.(event.pointerId)
  drawFrame()
}

function handlePointerMove(event: PointerEvent): void {
  if ((isDraggingSplit || isDrawing) && activePointerId !== null && event.pointerId !== activePointerId)
    return

  const pt = toLogicalPoint(event)
  pointerCoords.value = { x: Math.round(pt.x), y: Math.round(pt.y) }

  if (mode.value === 'mcp' && isDraggingSplit) {
    splitPercent.value = Math.max(0, Math.min(100, Math.round((pt.x / LOGICAL_WIDTH) * 100)))
    drawFrame()
    return
  }

  if (mode.value !== 'brush' || !isDrawing)
    return

  const hasPressure = event.pointerType !== 'mouse' && event.pressure > 0
  const pressure = hasPressure ? Math.max(0.15, event.pressure) : 0.8
  pushStrokeSample(pt.x, pt.y, pressure, event.timeStamp, hasPressure)
  drawFrame()
}

function releaseCanvasCapture(pointerId: number): void {
  const canvas = canvasRef.value
  if (!canvas)
    return
  try {
    if (canvas.hasPointerCapture?.(pointerId))
      canvas.releasePointerCapture(pointerId)
  }
  catch {
    // Capture may already be released on pointercancel / lostpointercapture.
  }
}

function handlePointerUp(event: PointerEvent): void {
  if (activePointerId !== null && event.pointerId !== activePointerId)
    return

  if (isDraggingSplit) {
    isDraggingSplit = false
    activePointerId = null
    releaseCanvasCapture(event.pointerId)
    return
  }
  if (!isDrawing) {
    activePointerId = null
    return
  }
  finishStrokeSession()
  isDrawing = false
  activePointerId = null
  activeUserStroke = null
  releaseCanvasCapture(event.pointerId)
  drawFrame()
}

function acceptProposal(): void {
  proposalOutcome.value = 'accepted'
  splitAnimTarget = 0
  scheduleTick()
}

function discardProposal(): void {
  proposalOutcome.value = 'discarded'
  splitAnimTarget = 100
  scheduleTick()
}

function resetProposal(): void {
  proposalOutcome.value = 'pending'
  splitAnimTarget = 52
  scheduleTick()
}

function toggleTimelapsePlay(): void {
  if (timelapseProgress.value >= 100)
    timelapseProgress.value = 0
  timelapsePlaying.value = !timelapsePlaying.value
  if (timelapsePlaying.value) {
    timelapseLastTime = performance.now()
    scheduleTick()
  }
}

function triggerExportDemo(): void {
  if (reducedMotion) {
    exportProgress.value = 100
    exportState.value = 'done'
    return
  }
  exportProgress.value = 0
  exportState.value = 'exporting'
  exportLastTime = performance.now()
  scheduleTick()
}

function scheduleTick(): void {
  if (rafId !== null || typeof window === 'undefined')
    return
  rafId = window.requestAnimationFrame(tick)
}

function tick(now: number): void {
  rafId = null
  let needsMore = false

  if (mode.value === 'brush' && demoActive) {
    const dt = Math.min(48, now - demoLastTime)
    demoLastTime = now
    const stepCount = Math.max(1, Math.round(dt / 10))
    for (let i = 0; i < stepCount && demoIndex < demoPath.length; i++) {
      const pt = demoPath[demoIndex++]!
      pushStrokeSample(pt.x, pt.y, pt.pressure, pt.time, true)
    }
    if (demoIndex >= demoPath.length) {
      finishStrokeSession()
      demoActive = false
    }
    else {
      needsMore = true
    }
    drawFrame()
  }
  else if (mode.value === 'mcp' && splitAnimTarget !== null) {
    const diff = splitAnimTarget - splitPercent.value
    if (Math.abs(diff) <= 1.2 || reducedMotion) {
      splitPercent.value = splitAnimTarget
      splitAnimTarget = null
    }
    else {
      splitPercent.value += diff * 0.22
      needsMore = true
    }
    drawFrame()
  }
  else if (mode.value === 'timelapse') {
    if (timelapsePlaying.value) {
      const dt = Math.min(64, now - timelapseLastTime)
      timelapseLastTime = now
      timelapseProgress.value = Math.min(100, timelapseProgress.value + dt * 0.009 * timelapseSpeed.value)
      if (timelapseProgress.value >= 100)
        timelapsePlaying.value = false
      else
        needsMore = true
      drawFrame()
    }
    if (exportState.value === 'exporting') {
      const dt = Math.min(64, now - exportLastTime)
      exportLastTime = now
      exportProgress.value = Math.min(100, exportProgress.value + dt * (100 / 900))
      if (exportProgress.value >= 100)
        exportState.value = 'done'
      else
        needsMore = true
    }
  }

  if (needsMore)
    scheduleTick()
}

watch(mode, (next) => {
  demoActive = false
  timelapsePlaying.value = false
  splitAnimTarget = null
  if (next === 'brush' && dabs.length === 0) {
    startDemoStroke()
    return
  }
  if (next === 'timelapse') {
    if (userStrokeCount.value > 0 && !hasVisitedTimelapse)
      timelapseSource.value = 'user'
    if (!reducedMotion && (!hasVisitedTimelapse || timelapseProgress.value >= 98)) {
      hasVisitedTimelapse = true
      timelapseProgress.value = 0
      timelapsePlaying.value = true
      timelapseLastTime = performance.now()
      scheduleTick()
    }
    else {
      hasVisitedTimelapse = true
    }
  }
  drawFrame()
})

watch([exportPreset, timelapseSource], () => {
  exportState.value = 'idle'
  exportProgress.value = 0
})

watch(timelapseSource, (next) => {
  if (mode.value === 'timelapse' && !reducedMotion && next === 'user') {
    timelapseProgress.value = 0
    timelapsePlaying.value = true
    timelapseLastTime = performance.now()
    scheduleTick()
  }
  drawFrame()
})

watch([splitPercent, timelapseProgress, isDark], () => {
  drawFrame()
})

onMounted(() => {
  if (typeof window === 'undefined')
    return
  reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
  if (stageRef.value && 'ResizeObserver' in window) {
    resizeObserver = new ResizeObserver(() => drawFrame())
    resizeObserver.observe(stageRef.value)
  }
  startDemoStroke()
})

onBeforeUnmount(() => {
  isUnmounted = true
  if (rafId !== null && typeof window !== 'undefined')
    window.cancelAnimationFrame(rafId)
  resizeObserver?.disconnect()
})
</script>

<template>
  <section class="saier-showcase" :aria-label="copy.modes[mode]">
    <header class="saier-showcase__chrome">
      <div class="saier-showcase__tabs" role="tablist">
        <button
          v-for="tab in (['brush', 'mcp', 'timelapse'] as const)"
          :key="tab"
          type="button"
          role="tab"
          class="saier-showcase__tab"
          :class="{ 'is-active': mode === tab }"
          :aria-selected="mode === tab"
          @click="mode = tab"
        >
          {{ copy.modes[tab] }}
        </button>
      </div>
      <span class="saier-showcase__status">{{ statusText }}</span>
    </header>

    <div class="saier-showcase__toolbar">
      <template v-if="mode === 'brush'">
        <div class="saier-showcase__group" role="group" :aria-label="copy.modes.brush">
          <button
            v-for="kind in (['spectrum', 'ink', 'watercolor', 'calligraphy'] as const)"
            :key="kind"
            type="button"
            class="saier-showcase__pill"
            :class="{ 'is-active': brushKind === kind }"
            @click="brushKind = kind"
          >
            {{ copy.brushKinds[kind] }}
          </button>
        </div>

        <div class="saier-showcase__group">
          <button
            v-for="stab in (['s0', 's4', 's7'] as const)"
            :key="stab"
            type="button"
            class="saier-showcase__pill"
            :class="{ 'is-active': stabilizer === stab }"
            @click="stabilizer = stab"
          >
            {{ copy.stabilizers[stab] }}
          </button>
        </div>

        <div class="saier-showcase__actions">
          <button type="button" class="saier-showcase__btn" @click="startDemoStroke">
            {{ copy.replay }}
          </button>
          <button type="button" class="saier-showcase__btn" @click="clearBrushCanvas">
            {{ copy.clear }}
          </button>
        </div>
      </template>

      <template v-else-if="mode === 'mcp'">
        <div class="saier-showcase__split-meta">
          <span class="saier-showcase__branch">{{ copy.mainBranch }}</span>
          <input
            v-model.number="splitPercent"
            class="saier-showcase__slider"
            type="range"
            min="0"
            max="100"
            :aria-label="copy.splitLabel"
          >
          <span class="saier-showcase__branch is-proposal">{{ copy.proposalBranch }}</span>
        </div>

        <div class="saier-showcase__actions">
          <button type="button" class="saier-showcase__btn is-primary" @click="acceptProposal">
            {{ copy.accept }}
          </button>
          <button type="button" class="saier-showcase__btn" @click="discardProposal">
            {{ copy.discard }}
          </button>
          <button type="button" class="saier-showcase__btn" @click="resetProposal">
            {{ copy.reset }}
          </button>
        </div>
      </template>

      <template v-else>
        <div class="saier-showcase__actions">
          <button type="button" class="saier-showcase__btn is-primary" @click="toggleTimelapsePlay">
            {{ timelapsePlaying ? copy.pause : copy.play }}
          </button>
          <div class="saier-showcase__group">
            <button
              v-for="spd in ([1, 3, 6] as const)"
              :key="spd"
              type="button"
              class="saier-showcase__pill"
              :class="{ 'is-active': timelapseSpeed === spd }"
              @click="timelapseSpeed = spd"
            >
              {{ copy.speedLabels[spd] }}
            </button>
          </div>
          <div v-if="userStrokeCount > 0" class="saier-showcase__group">
            <button
              type="button"
              class="saier-showcase__pill"
              :class="{ 'is-active': timelapseSource === 'demo' }"
              @click="timelapseSource = 'demo'"
            >
              {{ copy.demoSource }}
            </button>
            <button
              type="button"
              class="saier-showcase__pill"
              :class="{ 'is-active': timelapseSource === 'user' }"
              @click="timelapseSource = 'user'"
            >
              {{ copy.userSource }} ({{ userStrokeCount }})
            </button>
          </div>
        </div>

        <div class="saier-showcase__split-meta">
          <input
            v-model.number="timelapseProgress"
            class="saier-showcase__slider"
            type="range"
            min="0"
            max="100"
            :aria-label="copy.timelineLabel"
          >
          <span class="saier-showcase__stage-badge">
            {{ Math.round(timelapseProgress) }}% · {{ activeStageLabel }}
          </span>
        </div>
      </template>
    </div>

    <div ref="stageRef" class="saier-showcase__stage">
      <div class="saier-showcase__artboard">
        <canvas
          ref="canvasRef"
          class="saier-showcase__canvas"
          :class="{ 'is-brush': mode === 'brush', 'is-mcp': mode === 'mcp' }"
          @pointerdown="handlePointerDown"
          @pointermove="handlePointerMove"
          @pointerup="handlePointerUp"
          @pointercancel="handlePointerUp"
          @lostpointercapture="handlePointerUp"
        />

        <div
          v-if="mode === 'mcp' && proposalOutcome !== 'pending'"
          class="saier-showcase__outcome-pill"
        >
          {{ proposalOutcome === 'accepted' ? copy.acceptedBadge : copy.discardedBadge }}
        </div>
      </div>

      <div v-if="mode === 'timelapse'" class="saier-showcase__export-bar">
        <div class="saier-showcase__export-stats">
          <span>
            {{ copy.trajectoryStatsLabel }}:
            <code>{{ activeTrajectoryPointCount }} {{ copy.pointsUnit }}</code>
          </span>
          <span>·</span>
          <code>0.25px Δ + zstd ≈ {{ compressedTrajectoryKb }} KB</code>
        </div>

        <div class="saier-showcase__export-controls">
          <div class="saier-showcase__group">
            <button
              v-for="preset in copy.exportPresets"
              :key="preset.id"
              type="button"
              class="saier-showcase__pill"
              :class="{ 'is-active': exportPreset === preset.id }"
              @click="exportPreset = preset.id"
            >
              {{ preset.label }}
            </button>
          </div>
          <span class="saier-showcase__export-hint">{{ activeExportPreset.hint }}</span>
        </div>

        <div class="saier-showcase__export-action">
          <button type="button" class="saier-showcase__btn is-primary" @click="triggerExportDemo">
            {{
              exportState === 'exporting'
                ? `${copy.exportingLabel} ${Math.round(exportProgress)}%`
                : copy.previewExport
            }}
          </button>
          <span v-if="exportState === 'done'" class="saier-showcase__export-done">
            {{ copy.exportedCleanNote }}
          </span>
        </div>
      </div>

      <p class="saier-showcase__hint">
        {{ mode === 'brush' ? copy.drawHint : mode === 'mcp' ? copy.mcpHint : copy.timelapseHint }}
      </p>
    </div>

    <footer class="saier-showcase__footer">
      <div class="saier-showcase__telemetry">
        <span v-if="mode === 'brush' && userPointCount > 0" class="saier-showcase__rec">
          <span class="saier-showcase__rec-dot" />
          {{ copy.recLabel }} · {{ userPointCount }} {{ copy.pointsUnit }}
        </span>
        <span>branch: <code>{{ mode === 'mcp' && proposalOutcome !== 'accepted' ? 'proposal/lighting-01' : 'main' }}</code></span>
        <span>cursor: <code>{{ pointerCoords.x }}, {{ pointerCoords.y }}</code></span>
      </div>
      <div class="saier-showcase__links">
        <a :href="copy.downloadHref">{{ copy.downloadLink }}</a>
        <a href="https://saier.yunle.fun" target="_blank" rel="noopener noreferrer">{{ copy.webStudioLink }}</a>
      </div>
    </footer>
  </section>
</template>

<style scoped>
.saier-showcase {
  margin: 0;
  border: 1px solid var(--saier-glass-border, var(--vp-c-divider));
  border-radius: 14px;
  overflow: hidden;
  background: var(--saier-glass-bg-subtle, var(--vp-c-bg-alt));
  color: var(--vp-c-text-1);
  box-shadow: var(--saier-glass-highlight);
}

.saier-showcase__chrome {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 10px 14px;
  border-bottom: 1px solid var(--saier-glass-border, var(--vp-c-divider));
  background: var(--saier-glass-bg-strong, var(--vp-c-bg-elv));
  -webkit-backdrop-filter: saturate(170%) blur(14px);
  backdrop-filter: saturate(170%) blur(14px);
}

.saier-showcase__tabs {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.saier-showcase__tab {
  padding: 5px 12px;
  border: 1px solid transparent;
  border-radius: 8px;
  background: transparent;
  color: var(--vp-c-text-2);
  font-size: 13px;
  font-weight: 550;
  cursor: pointer;
  transition: background-color 0.16s ease, border-color 0.16s ease, color 0.16s ease;
}

.saier-showcase__tab:hover {
  background: var(--vp-c-default-soft);
  color: var(--vp-c-text-1);
}

.saier-showcase__tab.is-active {
  border-color: var(--saier-glass-border-strong, var(--vp-c-brand-1));
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  box-shadow: var(--saier-glass-highlight);
}

.saier-showcase__status {
  color: var(--vp-c-text-3);
  font-size: 12px;
  font-family: var(--vp-font-family-mono);
}

.saier-showcase__toolbar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 14px;
  border-bottom: 1px solid var(--saier-glass-border, var(--vp-c-divider));
  background: var(--saier-glass-bg-subtle, var(--vp-c-bg));
}

.saier-showcase__group,
.saier-showcase__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
}

.saier-showcase__pill,
.saier-showcase__btn {
  padding: 4px 10px;
  border: 1px solid var(--saier-glass-border, var(--vp-c-divider));
  border-radius: 7px;
  background: var(--saier-glass-bg, var(--vp-c-bg-elv));
  color: var(--vp-c-text-2);
  font-size: 12px;
  font-weight: 500;
  cursor: pointer;
  box-shadow: var(--saier-glass-highlight);
  transition: border-color 0.16s ease, background-color 0.16s ease, color 0.16s ease;
}

.saier-showcase__pill.is-active {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
}

.saier-showcase__btn:hover,
.saier-showcase__pill:hover {
  border-color: var(--vp-c-brand-1);
  color: var(--vp-c-text-1);
}

.saier-showcase__btn.is-primary {
  border-color: var(--vp-c-brand-1);
  background: var(--vp-c-brand-1);
  color: var(--saier-docs-on-accent);
  box-shadow: inset 0 1px 0 rgb(255 255 255 / 28%);
}

.saier-showcase__btn.is-primary:hover {
  background: var(--vp-c-brand-2);
}

.saier-showcase__tab:focus-visible,
.saier-showcase__pill:focus-visible,
.saier-showcase__btn:focus-visible,
.saier-showcase__slider:focus-visible {
  outline: 2px solid var(--vp-c-brand-1);
  outline-offset: 2px;
}

.saier-showcase__split-meta {
  display: flex;
  flex: 1 1 280px;
  align-items: center;
  gap: 10px;
}

.saier-showcase__branch {
  color: var(--vp-c-text-2);
  font-size: 12px;
  font-weight: 550;
  white-space: nowrap;
}

.saier-showcase__branch.is-proposal {
  color: var(--vp-c-brand-1);
}

.saier-showcase__slider {
  flex: 1 1 140px;
  accent-color: var(--vp-c-brand-1);
  cursor: pointer;
}

.saier-showcase__stage-badge {
  color: var(--vp-c-text-2);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  white-space: nowrap;
}

.saier-showcase__stage {
  display: grid;
  gap: 10px;
  padding: 16px;
  background: var(--saier-stage-bg, #dcdfe6);
}

.saier-showcase__artboard {
  position: relative;
  width: 100%;
  border-radius: 8px;
  overflow: hidden;
  border: 1px solid var(--saier-glass-border-strong, rgb(15 23 42 / 14%));
  box-shadow: 0 10px 26px -12px rgb(0 0 0 / 28%);
  background: #fff;
}

.saier-showcase__canvas {
  display: block;
  width: 100%;
  aspect-ratio: 860 / 420;
  touch-action: none;
  user-select: none;
}

.saier-showcase__canvas.is-brush {
  cursor: crosshair;
}

.saier-showcase__canvas.is-mcp {
  cursor: ew-resize;
}

.saier-showcase__outcome-pill {
  position: absolute;
  left: 12px;
  bottom: 12px;
  padding: 5px 11px;
  border: 1px solid rgb(255 255 255 / 18%);
  border-radius: 999px;
  background: rgb(15 23 42 / 72%);
  -webkit-backdrop-filter: saturate(180%) blur(14px);
  backdrop-filter: saturate(180%) blur(14px);
  box-shadow: inset 0 1px 0 rgb(255 255 255 / 18%), 0 6px 18px rgb(0 0 0 / 24%);
  color: #f8fafc;
  font-size: 12px;
  font-weight: 500;
}

.saier-showcase__export-bar {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px 14px;
  padding: 9px 12px;
  border: 1px solid var(--saier-glass-border, var(--vp-c-divider));
  border-radius: 10px;
  background: var(--saier-glass-bg-strong, var(--vp-c-bg-elv));
  -webkit-backdrop-filter: saturate(170%) blur(14px);
  backdrop-filter: saturate(170%) blur(14px);
  box-shadow: var(--saier-glass-highlight);
  font-size: 12px;
}

.saier-showcase__export-stats {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 6px;
  color: var(--vp-c-text-2);
  font-variant-numeric: tabular-nums;
}

.saier-showcase__export-stats code {
  color: var(--vp-c-text-1);
  font-size: 11.5px;
}

.saier-showcase__export-controls {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.saier-showcase__export-hint {
  color: var(--vp-c-text-3);
  font-size: 11.5px;
  font-family: var(--vp-font-family-mono);
}

.saier-showcase__export-action {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
}

.saier-showcase__export-done {
  padding: 2px 8px;
  border-radius: 999px;
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  font-size: 11.5px;
  font-weight: 550;
}

.saier-showcase__rec {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 2px 8px;
  border: 1px solid var(--vp-c-divider);
  border-radius: 999px;
  background: var(--vp-c-bg-alt);
  color: var(--vp-c-text-2);
  font-size: 11.5px;
  font-weight: 550;
  font-variant-numeric: tabular-nums;
}

.saier-showcase__rec-dot {
  width: 6px;
  height: 6px;
  border-radius: 50%;
  background: #ef4444;
}

.saier-showcase__hint {
  margin: 0;
  color: var(--vp-c-text-2);
  font-size: 12.5px;
  text-align: center;
}

.saier-showcase__footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 8px 14px;
  border-top: 1px solid var(--saier-glass-border, var(--vp-c-divider));
  background: var(--saier-glass-bg-strong, var(--vp-c-bg-elv));
  font-size: 12px;
}

.saier-showcase__telemetry {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px 14px;
  color: var(--vp-c-text-3);
  font-variant-numeric: tabular-nums;
}

.saier-showcase__telemetry code {
  color: var(--vp-c-text-2);
  font-size: 11.5px;
}

.saier-showcase__links {
  display: flex;
  gap: 14px;
}

.saier-showcase__links a {
  color: var(--vp-c-brand-1);
  font-weight: 550;
  text-decoration: none;
}

.saier-showcase__links a:hover {
  text-decoration: underline;
}

@media (max-width: 640px) {
  .saier-showcase__stage {
    padding: 10px;
  }

  .saier-showcase__split-meta {
    flex-wrap: wrap;
  }
}
</style>
