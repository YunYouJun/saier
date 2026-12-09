<script setup lang="ts">
import { useData } from 'vitepress'
import { computed, nextTick, onBeforeUnmount, onMounted, ref, watch } from 'vue'
import { appIcon } from '../../../../site/app/constants/brand'

import SaierMemoryPlayground from './SaierMemoryPlayground.vue'

type SizeTab = 'desktop' | 'cli' | 'memory'
type BlenderPreset = 'low' | 'eye' | 'top'
type CopyState = 'idle' | 'copied' | 'unavailable'

interface JsonToken {
  text: string
  kind?: 'key' | 'string' | 'literal' | 'punct'
}

interface McpStepDef {
  id: string
  label: string
  lines: JsonToken[][]
}

const { lang, isDark } = useData()
const isEn = computed(() => lang.value.toLowerCase().startsWith('en'))

const sizeTab = ref<SizeTab>('desktop')
const barsReady = ref(true)
const sizeCardRef = ref<HTMLElement | null>(null)
const activeMcpStep = ref(1)
const activeBrushRow = ref(0)
const cardTilt = ref({ x: 0, y: 0 })
const sdkCopyState = ref<CopyState>('idle')
let copyTimer: ReturnType<typeof setTimeout> | null = null

// Blender 5.2 interactive perspective canvas state
const blenderCanvasRef = ref<HTMLCanvasElement | null>(null)
const blenderYaw = ref(0.58)
const blenderPitch = ref(0.14)
const activeBlenderPreset = ref<BlenderPreset>('eye')
let isDraggingBlender = false
let lastDragPos = { x: 0, y: 0 }
let reducedMotion = false
let blenderResizeObserver: ResizeObserver | null = null
let blenderDrawFrame = 0

/** Logical drawing width of the Blender bridge canvas (document-space units). */
const BLENDER_W = 560
/** Minimum / maximum logical height; the stage grows with its bento row so the viewport never leaves an empty gap. */
const BLENDER_MIN_H = 244
const BLENDER_MAX_H = 640

/**
 * Match the canvas's logical height to its CSS box so the split viewport fills
 * the stretched bento card without distorting pixels.
 */
function resolveBlenderHeight(canvas: HTMLCanvasElement): number {
  const { clientWidth, clientHeight } = canvas
  if (clientWidth <= 0 || clientHeight <= 0)
    return BLENDER_MIN_H
  const fitted = Math.round((BLENDER_W * clientHeight) / clientWidth)
  return Math.min(BLENDER_MAX_H, Math.max(BLENDER_MIN_H, fitted))
}

function scheduleBlenderDraw(): void {
  if (blenderDrawFrame)
    return
  blenderDrawFrame = requestAnimationFrame(() => {
    blenderDrawFrame = 0
    drawBlenderBridge()
  })
}

function mcpCallLines(id: number, name: string, argsLines: JsonToken[][]): JsonToken[][] {
  return [
    [{ text: '{', kind: 'punct' }],
    [
      { text: '  ' },
      { text: '"jsonrpc"', kind: 'key' },
      { text: ': ', kind: 'punct' },
      { text: '"2.0"', kind: 'string' },
      { text: ', ', kind: 'punct' },
      { text: '"id"', kind: 'key' },
      { text: ': ', kind: 'punct' },
      { text: String(id), kind: 'literal' },
      { text: ',', kind: 'punct' },
    ],
    [
      { text: '  ' },
      { text: '"method"', kind: 'key' },
      { text: ': ', kind: 'punct' },
      { text: '"tools/call"', kind: 'string' },
      { text: ',', kind: 'punct' },
    ],
    [
      { text: '  ' },
      { text: '"params"', kind: 'key' },
      { text: ': {', kind: 'punct' },
    ],
    [
      { text: '    ' },
      { text: '"name"', kind: 'key' },
      { text: ': ', kind: 'punct' },
      { text: `"${name}"`, kind: 'string' },
      { text: ',', kind: 'punct' },
    ],
    [
      { text: '    ' },
      { text: '"arguments"', kind: 'key' },
      { text: ': {', kind: 'punct' },
    ],
    ...argsLines.map(tokens => [{ text: '      ' }, ...tokens]),
    [{ text: '    }', kind: 'punct' }],
    [{ text: '  }', kind: 'punct' }],
    [{ text: '}', kind: 'punct' }],
  ]
}

function makeMcpSteps(): McpStepDef[] {
  return [
    {
      id: 'outline',
      label: 'scene_get_outline',
      lines: mcpCallLines(1, 'scene_get_outline', [
        [
          { text: '"branch"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"main"', kind: 'string' },
        ],
      ]),
    },
    {
      id: 'begin',
      label: 'proposal_begin',
      lines: mcpCallLines(2, 'proposal_begin', [
        [
          { text: '"proposal_id"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"lighting-01"', kind: 'string' },
          { text: ',', kind: 'punct' },
        ],
        [
          { text: '"title"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"Rim lighting pass"', kind: 'string' },
        ],
      ]),
    },
    {
      id: 'draw',
      label: 'raster_draw_strokes',
      lines: mcpCallLines(3, 'raster_draw_strokes', [
        [
          { text: '"branch"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"proposal/lighting-01"', kind: 'string' },
          { text: ',', kind: 'punct' },
        ],
        [
          { text: '"layer_id"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '1', kind: 'literal' },
          { text: ', ', kind: 'punct' },
          { text: '"brush_preset"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"airbrush"', kind: 'string' },
          { text: ',', kind: 'punct' },
        ],
        [
          { text: '"keypoints"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '[[120, 80], [280, 140]]', kind: 'literal' },
        ],
      ]),
    },
    {
      id: 'commit',
      label: 'proposal_commit',
      lines: mcpCallLines(4, 'proposal_commit', [
        [
          { text: '"proposal_id"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"lighting-01"', kind: 'string' },
          { text: ',', kind: 'punct' },
        ],
        [
          { text: '"target_branch"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"main"', kind: 'string' },
          { text: ', ', kind: 'punct' },
          { text: '"strategy"', kind: 'key' },
          { text: ': ', kind: 'punct' },
          { text: '"prefer_proposal"', kind: 'string' },
        ],
      ]),
    },
  ]
}

const MCP_STEPS = makeMcpSteps()

const copy = computed(() => {
  if (isEn.value) {
    return {
      hero: {
        eyebrow: 'Saier Studio · Rust + wgpu Flagship',
        headline: '9 MB light. Instant at the nib.',
        subtitle:
          'Pure Rust + wgpu painting flagship with 21 built-in MCP AI tools and 0.25px trajectory recording — paired with an independent PixiJS v8 Web engine & npm SDK.',
        primaryCta: 'Download Studio',
        primaryHref: '/en/guide/download',
        secondaryCta: 'Try Web Studio',
        tertiaryCta: 'Read Docs',
        tertiaryHref: '/en/guide/what-is',
      },
      specs: [
        { value: '~9.6 MB', label: 'macOS .dmg · Zero Electron' },
        { value: '21', label: 'Built-in Native MCP Tools' },
        { value: '16-bit', label: 'Linear wgpu Sparse Tiles' },
        { value: '0.25px', label: 'zstd Trajectory & Pure Video' },
      ],
      bento: {
        eyebrow: 'Engineered Without Bloat',
        title: 'Desktop speed. Zero baggage.',
        size: {
          eyebrow: 'EXTREME FOOTPRINT',
          title: 'A full GPU studio without the bloat.',
          desc: 'Full-LTO pure Rust + wgpu + bundled SDL3. Zero Electron/Chromium runtime and zero bundled static FFmpeg.',
          desktopTab: 'Desktop App',
          cliTab: 'Headless CLI / MCP',
          memoryTab: '4K RAM',
          heroMetric: {
            desktop: '~9.6 MB',
            cli: '~4.1 MB',
            memory: '52.0 MiB',
          },
          heroRatio: {
            desktop: '~1/40 vs traditional desktop suites',
            cli: 'Single self-contained MCP binary',
            memory: '@saier/core 4K engine cap (0 B drift)',
          },
          footnote: 'Reference bars illustrate typical Electron-wrapped or multi-hundred-MB traditional painting suites.',
          memoryFootnote: 'Third-party RAM bands show community estimates; @saier/core is measured on 4096² with 25-step undo.',
          bars: {
            desktop: [
              { name: 'Saier Studio (macOS .dmg)', size: '~9.6 MB', pct: 8, highlight: true },
              { name: 'Saier Studio (Windows .zip)', size: '~8.7 MB', pct: 7, highlight: true },
              { name: 'Typical Electron App (ref)', size: '~180 MB', pct: 56, highlight: false },
              { name: 'Traditional Suites (ref)', size: '400+ MB', pct: 100, highlight: false },
            ],
            cli: [
              { name: 'Blender 5.2 Bridge', size: '~10 KB', pct: 2, highlight: true },
              { name: 'Headless MCP CLI (Windows)', size: '~4.0 MB', pct: 12, highlight: true },
              { name: 'Headless MCP CLI (Linux)', size: '~4.1 MB', pct: 13, highlight: true },
              { name: 'Typical Script Runtime (ref)', size: '80+ MB', pct: 100, highlight: false },
            ],
          },
        },
        macos: {
          eyebrow: 'MACOS NATIVE SHELL',
          title: 'Feels right at home on macOS.',
          desc: 'Ships prebuilt Metal Saier.app, plus source-buildable apps/macos (SaierNative.app) pairing SwiftUI, AppKit NSApp.mainMenu & floating NSPanel over CAMetalLayer.',
          pill: '120Hz Metal',
          menus: ['Saier', 'File', 'Edit', 'Layer', 'MCP'],
          panelTitle: 'NSPanel · Brushes',
          brushes: ['Inking Pen (S-5)', 'Wet Watercolor', 'Soft Charcoal'],
          footerNote: 'Prebuilt .dmg: Saier.app (SDL3 + wgpu) · Source build: SaierNative.app (SwiftUI)',
        },
        mcp: {
          eyebrow: 'AI NATIVE · JSON-RPC 2.0',
          title: '21 native MCP tools. Never steals your pen.',
          desc: 'Built-in saier-studio mcp-stdio connects straight to Claude, Cursor, or Codex CLI while keeping human painting on main lock-free.',
          liveBadge: 'saier-studio mcp-stdio · connected · 21 tools',
          mainTag: 'main (lock-free)',
          branchTag: 'proposal/lighting-01 · split review · 1-step Cmd/Ctrl+Z',
        },
        blender: {
          eyebrow: 'BLENDER 5.2 LIVE BRIDGE · ~10 KB',
          title: 'Real-time 3D camera to 2D perspective.',
          desc: 'Drag the 3D viewport on the left to orbit camera pitch & yaw — horizon guides sync live on Saier canvas.',
          presets: [
            { id: 'low' as BlenderPreset, label: 'Low' },
            { id: 'eye' as BlenderPreset, label: 'Eye' },
            { id: 'top' as BlenderPreset, label: 'Top' },
          ],
          dragHint: 'Drag Blender 3D view to orbit · Horizon & vanishing rays sync live',
          horizonLabel: 'Horizon Sync',
        },
        workflow: [
          {
            title: 'Familiar Feel on Day One',
            desc: 'Instant switch between Saier, SAI2, CSP, and Photoshop keymaps — plus .saierbrush, .myb, .abr & layered PSD round-trips.',
            linkText: 'Desktop Guide →',
            linkHref: '/en/guide/studio-guide',
          },
          {
            title: 'Crash-Proof .saier Autosave',
            desc: 'Content-addressed 256×256 SQLite WAL + zstd incremental saves with 60s background recovery and zero hot-path frame drops.',
            linkText: 'Native Architecture →',
            linkHref: '/design/native-engine',
          },
          {
            title: 'Compare with Mainstream Apps',
            desc: 'Honest architectural trade-offs vs. SAI2, CSP, Photoshop, Krita & Procreate — footprint, memory, native macOS UI & MCP.',
            linkText: 'Read Comparison →',
            linkHref: '/en/guide/comparisons',
          },
        ],
      },
      tracks: {
        eyebrow: 'Two Clear Engine Tracks',
        title: 'Desktop flagship. Independent Web engine & SDK.',
        subtitle:
          'Saier Studio (Rust + wgpu) and Saier Web (TypeScript + PixiJS v8) are built on purposefully separate engines — never confusing lightweight browser trials with full GPU desktop compute.',
        desktop: {
          tag: 'Flagship Desktop',
          name: 'Saier Studio',
          engine: 'Rust + wgpu · Metal / Vulkan / DX12',
          desc: 'Built for serious illustration sessions, hardware tablet latency, 60s SQLite recovery, native 21-tool MCP, 0.25px trajectory video export & Blender 5.2 live sync.',
          chips: ['macOS arm64', 'Windows x64', 'Linux CLI'],
          pipeline: 'SwiftUI / SDL3  →  16-bit wgpu Compute  →  SQLite .saier',
          cta: 'Download Studio',
          href: '/en/guide/download',
        },
        web: {
          tag: 'Independent Web Engine & SDK',
          name: 'Saier Web & saier npm SDK',
          engine: 'TypeScript + PixiJS v8 + @saier/core',
          desc: 'A separate browser-native engine crafted for zero-install sketching, cloud rooms, Quick Watermark Workbench, and embedding painting canvases into web apps.',
          chips: ['PixiJS v8', '@saier/core', 'Cloud Rooms', 'Watermark Lab'],
          copyCmd: 'pnpm add saier',
          copyLabel: 'Copy',
          copiedLabel: 'Copied',
          copyUnavailableLabel: 'Copy unavailable',
          copyAria: 'Copy npm install command',
          cta: 'Open Web Studio',
          href: 'https://saier.yunle.fun',
          sdkLink: 'SDK Quick Start →',
          sdkHref: '/en/guide/getting-started',
        },
      },
      closing: {
        title: 'Ready to paint at 9 MB?',
        desc: 'Download the native desktop studio, connect Claude or Cursor over MCP, or embed @saier/core on the Web.',
        primaryCta: 'Download Saier Studio',
        primaryHref: '/en/guide/download',
        secondaryCta: 'Explore MCP Guide',
        secondaryHref: '/en/guide/mcp-agent',
      },
    }
  }

  return {
    hero: {
      eyebrow: 'Saier Studio · Rust + wgpu 原生旗舰',
      headline: '轻至 9 MB。快如笔锋。',
      subtitle:
        '纯 Rust + wgpu 原生绘画桌面旗舰，内置 21 工具 MCP AI 协绘与 0.25px 轨迹录制；并配备独立 PixiJS v8 路线的 Web 在线工作台与开源 npm SDK。',
      primaryCta: '下载桌面版 (~9.6 MB)',
      primaryHref: '/guide/download',
      secondaryCta: '打开 Web 工作台',
      tertiaryCta: '阅读文档',
      tertiaryHref: '/guide/what-is',
    },
    specs: [
      { value: '~9.6 MB', label: 'macOS .dmg · 零 Electron' },
      { value: '21', label: '内置原生 MCP 工具' },
      { value: '16-bit', label: 'Linear wgpu 稀疏瓦片' },
      { value: '0.25px', label: 'zstd 轨迹与纯画布视频' },
    ],
    bento: {
      eyebrow: '极致工程克制',
      title: '桌面端全速性能，零冗余运行时。',
      size: {
        eyebrow: 'EXTREME FOOTPRINT',
        title: '完整 GPU 工作室，压缩进 ~9 MB。',
        desc: '全量纯 Rust LTO 编译，内置最小 SDL3，既不打包百兆 Electron/Chromium，也不捆绑静态 FFmpeg。',
        desktopTab: '桌面安装包',
        cliTab: '无头 CLI / MCP',
        memoryTab: '4K 内存',
        heroMetric: {
          desktop: '~9.6 MB',
          cli: '~4.1 MB',
          memory: '52.0 MiB',
        },
        heroRatio: {
          desktop: '约 1/40 传统商业套件体积',
          cli: '单文件开箱即连 MCP',
          memory: '@saier/core 4K 引擎实测封顶（0 B 漂移）',
        },
        footnote: '参考值仅作量级对照，对应常见 Electron 桌面套壳与传统数百 MB 级商业绘画软件。',
        memoryFootnote: '第三方数值为社区参考量级（非同机跑分）；@saier/core 为 4096² 实测引擎缓冲，浏览器外壳另计。',
        bars: {
          desktop: [
            { name: 'Saier Studio (macOS .dmg)', size: '~9.6 MB', pct: 8, highlight: true },
            { name: 'Saier Studio (Windows .zip)', size: '~8.7 MB', pct: 7, highlight: true },
            { name: '常见 Electron 应用（参考量级）', size: '~180 MB', pct: 56, highlight: false },
            { name: '传统大型商业套件（参考量级）', size: '400+ MB', pct: 100, highlight: false },
          ],
          cli: [
            { name: 'Blender 5.2 实时桥接插件', size: '~10 KB', pct: 2, highlight: true },
            { name: '无头 MCP CLI (Windows)', size: '~4.0 MB', pct: 12, highlight: true },
            { name: '无头 MCP CLI (Linux)', size: '~4.1 MB', pct: 13, highlight: true },
            { name: '常见脚本运行时（参考量级）', size: '80+ MB', pct: 100, highlight: false },
          ],
        },
      },
      macos: {
        eyebrow: 'MACOS NATIVE SHELL',
        title: '专为 macOS 打磨的原生质感。',
        desc: '除预构建 Metal Saier.app 外，apps/macos（SaierNative.app）直接使用 SwiftUI + AppKit（系统 NSApp.mainMenu 与悬浮 NSPanel）+ CAMetalLayer。',
        pill: '120Hz Metal',
        menus: ['云绘', '文件', '编辑', '图层', 'MCP'],
        panelTitle: 'NSPanel · 笔刷预设',
        brushes: ['勾线墨笔 (S-5)', '湿混水彩', '细腻炭笔'],
        footerNote: '预构建 .dmg：Saier.app (SDL3 + wgpu) · 源码构建：SaierNative.app (SwiftUI)',
      },
      mcp: {
        eyebrow: 'AI NATIVE · JSON-RPC 2.0',
        title: '21 个原生 MCP 工具，永不抢画师鼠标。',
        desc: '内置 saier-studio mcp-stdio 直连 Claude / Cursor / Codex CLI。AI 始终在 MVCC proposal/* 影子分支作画，人类 main 主干零锁。',
        liveBadge: 'saier-studio mcp-stdio · connected · 21 tools',
        mainTag: 'main (画师零锁主干)',
        branchTag: 'proposal/lighting-01 · 分屏验收 · 单步 Cmd/Ctrl+Z',
      },
      blender: {
        eyebrow: 'BLENDER 5.2 LIVE BRIDGE · ~10 KB',
        title: '3D 视角与 2D 透视尺实时同步。',
        desc: '拖动左侧 3D 白模视口旋转俯仰角与偏航角 —— 观察云绘 2D 地平线与空间透视引导线实时联动。',
        presets: [
          { id: 'low' as BlenderPreset, label: '低仰角' },
          { id: 'eye' as BlenderPreset, label: '平视' },
          { id: 'top' as BlenderPreset, label: '俯视' },
        ],
        dragHint: '拖动 Blender 3D 视口旋转相机 · 2D 地平线与透视线实时同步',
        horizonLabel: '透视同步',
      },
      workflow: [
        {
          title: '老画师零门槛迁徙',
          desc: '内置 Saier / SAI2 / CSP / Photoshop 四套快捷键预设，兼容 .saierbrush、.myb、.abr 笔刷及多图层 PSD 往返。',
          linkText: '桌面端指南 →',
          linkHref: '/guide/studio-guide',
        },
        {
          title: '内容寻址防丢 .saier 工程',
          desc: '256×256 SQLite WAL + zstd 增量存盘与 60 秒后台自动恢复，热路径 240Hz 零卡顿。',
          linkText: '原生架构设计 →',
          linkHref: '/design/native-engine',
        },
        {
          title: '对比主流绘画软件',
          desc: '坦诚对照 SAI2、CSP、Photoshop、Krita 与 Procreate 在跨平台、体积、内存占用与 AI 协绘上的取舍。',
          linkText: '查看全景对比 →',
          linkHref: '/guide/comparisons',
        },
      ],
    },
    tracks: {
      eyebrow: '两条独立引擎路线，清晰分工',
      title: '原生桌面旗舰与独立 Web 引擎，各司其职。',
      subtitle:
        '桌面旗舰（Rust + wgpu）与浏览器端（TypeScript + PixiJS v8）是两条独立演进的引擎路线，互不混淆体验边界。',
      desktop: {
        tag: '主力桌面旗舰',
        name: 'Saier Studio 原生客户端',
        engine: 'Rust + wgpu · Metal / Vulkan / DX12',
        desc: '专为专业插画长会话打造：原生硬件数位板压感、60s SQLite 自动保存、21 工具 MCP、0.25px 轨迹纯净视频导出与 Blender 5.2 实时桥接。',
        chips: ['macOS arm64', 'Windows x64', 'Linux CLI'],
        pipeline: 'SwiftUI / SDL3  →  16-bit wgpu Compute  →  SQLite .saier',
        cta: '下载 Saier Studio',
        href: '/guide/download',
      },
      web: {
        tag: '独立 Web 引擎 & 开源 SDK',
        name: 'Saier Web 工作台与 saier npm SDK',
        engine: 'TypeScript + PixiJS v8 + @saier/core',
        desc: '独立轻量化浏览器绘画运行时：面向零安装在线尝鲜、云端共享房间、快速水印工作台，并可作为开源 npm SDK 嵌入任意前端项目。',
        chips: ['PixiJS v8', '@saier/core', '云端共享房间', '快速水印台'],
        copyCmd: 'pnpm add saier',
        copyLabel: '复制',
        copiedLabel: '已复制',
        copyUnavailableLabel: '请手动复制',
        copyAria: '复制 npm 安装命令',
        cta: '打开 Web 工作台',
        href: 'https://saier.yunle.fun',
        sdkLink: 'Web SDK 上手 →',
        sdkHref: '/guide/getting-started',
      },
    },
    closing: {
      title: '现在就体验 9 MB 的极致绘画引擎。',
      desc: '下载原生桌面客户端、通过 MCP 接入你的 AI 编程助手，或在浏览器里直接试用与集成 @saier/core。',
      primaryCta: '下载 Saier Studio',
      primaryHref: '/guide/download',
      secondaryCta: '配置 MCP AI 协绘',
      secondaryHref: '/guide/mcp-agent',
    },
  }
})

const currentMcpStep = computed(() =>
  MCP_STEPS[activeMcpStep.value] ?? MCP_STEPS[0]!,
)

const sizeBars = computed(() =>
  sizeTab.value === 'desktop'
    ? copy.value.bento.size.bars.desktop
    : copy.value.bento.size.bars.cli,
)

const activeSizeMetric = computed(() => {
  if (sizeTab.value === 'desktop')
    return copy.value.bento.size.heroMetric.desktop
  if (sizeTab.value === 'cli')
    return copy.value.bento.size.heroMetric.cli
  return copy.value.bento.size.heroMetric.memory
})

const activeSizeRatio = computed(() => {
  if (sizeTab.value === 'desktop')
    return copy.value.bento.size.heroRatio.desktop
  if (sizeTab.value === 'cli')
    return copy.value.bento.size.heroRatio.cli
  return copy.value.bento.size.heroRatio.memory
})

const sdkCopyLabel = computed(() => {
  if (sdkCopyState.value === 'copied')
    return copy.value.tracks.web.copiedLabel
  if (sdkCopyState.value === 'unavailable')
    return copy.value.tracks.web.copyUnavailableLabel
  return copy.value.tracks.web.copyLabel
})

function resetCopyStateSoon(): void {
  if (copyTimer)
    clearTimeout(copyTimer)
  copyTimer = setTimeout(() => {
    sdkCopyState.value = 'idle'
    copyTimer = null
  }, 1800)
}

async function copySdkCommand(): Promise<void> {
  if (typeof navigator === 'undefined' || typeof navigator.clipboard?.writeText !== 'function') {
    sdkCopyState.value = 'unavailable'
    resetCopyStateSoon()
    return
  }
  try {
    await navigator.clipboard.writeText('pnpm add saier')
    sdkCopyState.value = 'copied'
    resetCopyStateSoon()
  }
  catch {
    sdkCopyState.value = 'unavailable'
    resetCopyStateSoon()
  }
}

function nextTabIndex(key: string, current: number, count: number): number | null {
  if (key === 'ArrowRight')
    return (current + 1) % count
  if (key === 'ArrowLeft')
    return (current - 1 + count) % count
  if (key === 'Home')
    return 0
  if (key === 'End')
    return count - 1
  return null
}

function handleSizeTabKeydown(event: KeyboardEvent): void {
  const tabs: SizeTab[] = ['desktop', 'cli', 'memory']
  const current = tabs.indexOf(sizeTab.value)
  const target = nextTabIndex(event.key, current, tabs.length)
  if (target === null)
    return
  event.preventDefault()
  const next = tabs[target]!
  sizeTab.value = next
  nextTick(() => document.getElementById(`saier-size-tab-${next}`)?.focus())
}

function handleMcpTabKeydown(event: KeyboardEvent, idx: number): void {
  const target = nextTabIndex(event.key, idx, MCP_STEPS.length)
  if (target === null)
    return
  event.preventDefault()
  activeMcpStep.value = target
  const nextStep = MCP_STEPS[target]
  if (nextStep)
    nextTick(() => document.getElementById(`saier-mcp-tab-${nextStep.id}`)?.focus())
}

function handleMacCardMove(event: PointerEvent): void {
  if (reducedMotion)
    return
  const el = event.currentTarget as HTMLElement | null
  if (!el)
    return
  const rect = el.getBoundingClientRect()
  if (rect.width <= 0 || rect.height <= 0)
    return
  const nx = ((event.clientX - rect.left) / rect.width - 0.5) * 2
  const ny = ((event.clientY - rect.top) / rect.height - 0.5) * 2
  cardTilt.value = { x: ny * -4.5, y: nx * 5.5 }
}

function resetMacCardTilt(): void {
  cardTilt.value = { x: 0, y: 0 }
}

function setBlenderPreset(preset: BlenderPreset): void {
  activeBlenderPreset.value = preset
  if (preset === 'low') {
    blenderYaw.value = 0.68
    blenderPitch.value = -0.16
  }
  else if (preset === 'eye') {
    blenderYaw.value = 0.58
    blenderPitch.value = 0.14
  }
  else {
    blenderYaw.value = 0.78
    blenderPitch.value = 0.44
  }
  drawBlenderBridge()
}

function drawBlenderBridge(): void {
  const canvas = blenderCanvasRef.value
  if (!canvas || typeof window === 'undefined')
    return
  const ctx = canvas.getContext('2d')
  if (!ctx)
    return

  const W = BLENDER_W
  const H = resolveBlenderHeight(canvas)
  const dpr = Math.min(window.devicePixelRatio || 1, 2)
  if (canvas.width !== W * dpr || canvas.height !== H * dpr) {
    canvas.width = W * dpr
    canvas.height = H * dpr
  }

  ctx.save()
  ctx.setTransform(dpr, 0, 0, dpr, 0, 0)

  const dark = isDark.value
  const leftBg = '#17191f'
  const rightBg = dark ? '#141822' : '#fbfcfe'
  const dividerColor = dark ? '#334155' : '#cbd5e1'
  const splitX = W * 0.48

  ctx.fillStyle = leftBg
  ctx.fillRect(0, 0, splitX, H)
  ctx.fillStyle = rightBg
  ctx.fillRect(splitX, 0, W - splitX, H)

  const yaw = blenderYaw.value
  const pitch = blenderPitch.value
  const cy = Math.cos(yaw)
  const sy = Math.sin(yaw)
  const cp = Math.cos(pitch)
  const sp = Math.sin(pitch)

  function project(x: number, y: number, z: number, cx: number, cyCenter: number, scale: number) {
    const rx = x * cy - z * sy
    const rz = x * sy + z * cy
    const ry = y * cp - rz * sp
    const rz2 = y * sp + rz * cp
    const fov = 3.6
    const p = fov / (fov + rz2 + 1.2)
    return {
      x: cx + rx * scale * p,
      y: cyCenter + ry * scale * p,
      z: rz2,
    }
  }

  const rightCenterX = splitX + (W - splitX) * 0.5
  const rightCenterY = H * 0.52
  const rightScale = 114
  const fov = 3.6
  const horizonY = rightCenterY - rightScale * fov * (cp === 0 ? 0 : sp / cp)

  // Left half: Authentic Blender 3D Viewport (world grid + RGB axis triad + shaded clay faces + orange outline)
  ctx.save()
  ctx.beginPath()
  ctx.rect(0, 0, splitX, H)
  ctx.clip()

  ctx.strokeStyle = 'rgba(148, 163, 184, 0.16)'
  ctx.lineWidth = 1
  for (let i = -3; i <= 3; i++) {
    const a = project(i * 0.42, 0.65, -1.26, splitX * 0.5, H * 0.55, 96)
    const b = project(i * 0.42, 0.65, 1.26, splitX * 0.5, H * 0.55, 96)
    ctx.beginPath()
    ctx.moveTo(a.x, a.y)
    ctx.lineTo(b.x, b.y)
    ctx.stroke()

    const c = project(-1.26, 0.65, i * 0.42, splitX * 0.5, H * 0.55, 96)
    const d = project(1.26, 0.65, i * 0.42, splitX * 0.5, H * 0.55, 96)
    ctx.beginPath()
    ctx.moveTo(c.x, c.y)
    ctx.lineTo(d.x, d.y)
    ctx.stroke()
  }

  // Blender RGB world axes
  const axisO = project(-0.95, 0.65, -0.95, splitX * 0.5, H * 0.55, 96)
  const axisX = project(-0.45, 0.65, -0.95, splitX * 0.5, H * 0.55, 96)
  const axisY = project(-0.95, 0.15, -0.95, splitX * 0.5, H * 0.55, 96)
  const axisZ = project(-0.95, 0.65, -0.45, splitX * 0.5, H * 0.55, 96)
  for (const [end, color] of [
    [axisX, '#ef4444'],
    [axisY, '#22c55e'],
    [axisZ, '#3b82f6'],
  ] as const) {
    ctx.strokeStyle = color
    ctx.lineWidth = 1.6
    ctx.beginPath()
    ctx.moveTo(axisO.x, axisO.y)
    ctx.lineTo(end.x, end.y)
    ctx.stroke()
  }

  const verts = [
    [-0.58, -0.52, -0.58],
    [0.58, -0.52, -0.58],
    [0.58, 0.52, -0.58],
    [-0.58, 0.52, -0.58],
    [-0.58, -0.52, 0.58],
    [0.58, -0.52, 0.58],
    [0.58, 0.52, 0.58],
    [-0.58, 0.52, 0.58],
  ] as const

  const faces = [
    { idx: [0, 1, 2, 3], shade: 'rgba(148, 163, 184, 0.24)' },
    { idx: [4, 5, 6, 7], shade: 'rgba(226, 232, 240, 0.34)' },
    { idx: [0, 4, 7, 3], shade: 'rgba(100, 116, 139, 0.28)' },
    { idx: [1, 5, 6, 2], shade: 'rgba(203, 213, 225, 0.32)' },
    { idx: [3, 2, 6, 7], shade: 'rgba(71, 85, 105, 0.3)' },
    { idx: [0, 1, 5, 4], shade: 'rgba(248, 250, 252, 0.38)' },
  ] as const

  const edges = [
    [0, 1], [1, 2], [2, 3], [3, 0],
    [4, 5], [5, 6], [6, 7], [7, 4],
    [0, 4], [1, 5], [2, 6], [3, 7],
  ] as const

  const projLeft = verts.map(([x, y, z]) => project(x, y, z, splitX * 0.5, H * 0.52, 114))
  const sortedFaces = [...faces]
    .map(face => ({
      ...face,
      depth: face.idx.reduce((acc, vi) => acc + projLeft[vi]!.z, 0) / 4,
    }))
    .sort((a, b) => b.depth - a.depth)

  for (const face of sortedFaces) {
    ctx.fillStyle = face.shade
    ctx.beginPath()
    face.idx.forEach((vi, k) => {
      const pt = projLeft[vi]!
      if (k === 0)
        ctx.moveTo(pt.x, pt.y)
      else
        ctx.lineTo(pt.x, pt.y)
    })
    ctx.closePath()
    ctx.fill()
  }

  ctx.strokeStyle = '#fb923c'
  ctx.lineWidth = 1.9
  for (const [i, j] of edges) {
    const p0 = projLeft[i]!
    const p1 = projLeft[j]!
    ctx.beginPath()
    ctx.moveTo(p0.x, p0.y)
    ctx.lineTo(p1.x, p1.y)
    ctx.stroke()
  }
  ctx.restore()

  // Right half: Saier 2D Illustration Canvas Perspective Rulers + Sketch
  ctx.save()
  ctx.beginPath()
  ctx.rect(splitX, 0, W - splitX, H)
  ctx.clip()

  ctx.strokeStyle = '#2563eb'
  ctx.lineWidth = 1.5
  ctx.setLineDash([5, 4])
  ctx.beginPath()
  ctx.moveTo(splitX, horizonY)
  ctx.lineTo(W, horizonY)
  ctx.stroke()

  ctx.strokeStyle = 'rgba(37, 99, 235, 0.34)'
  ctx.lineWidth = 1
  ctx.setLineDash([])
  const projRight = verts.map(([x, y, z]) => project(x, y, z, rightCenterX, rightCenterY, rightScale))
  const denomX = sy * cp
  const denomZ = cy * cp
  const vpXx = Math.abs(denomX) > 0.05 ? rightCenterX + (rightScale * fov * cy) / denomX : null
  const vpZx = Math.abs(denomZ) > 0.05 ? rightCenterX + (rightScale * fov * -sy) / denomZ : null

  for (const idx of [0, 2, 5, 7]) {
    const pt = projRight[idx]!
    if (vpXx !== null) {
      ctx.beginPath()
      ctx.moveTo(vpXx, horizonY)
      ctx.lineTo(pt.x, pt.y)
      ctx.stroke()
    }
    if (vpZx !== null) {
      ctx.beginPath()
      ctx.moveTo(vpZx, horizonY)
      ctx.lineTo(pt.x, pt.y)
      ctx.stroke()
    }
  }

  // Painted perspective fill hint
  ctx.fillStyle = dark ? 'rgba(59, 130, 246, 0.14)' : 'rgba(37, 99, 235, 0.08)'
  for (const face of faces.slice(0, 3)) {
    ctx.beginPath()
    face.idx.forEach((vi, k) => {
      const pt = projRight[vi]!
      if (k === 0)
        ctx.moveTo(pt.x, pt.y)
      else
        ctx.lineTo(pt.x, pt.y)
    })
    ctx.closePath()
    ctx.fill()
  }

  ctx.strokeStyle = dark ? '#e2e8f0' : '#0f172a'
  ctx.lineWidth = 2
  ctx.lineCap = 'round'
  for (const [i, j] of edges) {
    const p0 = projRight[i]!
    const p1 = projRight[j]!
    ctx.beginPath()
    ctx.moveTo(p0.x, p0.y)
    ctx.lineTo(p1.x, p1.y)
    ctx.stroke()
  }

  ctx.fillStyle = '#2563eb'
  ctx.font = '600 10.5px ui-monospace, SFMono-Regular, monospace'
  ctx.fillText(copy.value.bento.blender.horizonLabel, splitX + 10, Math.max(36, Math.min(H - 12, horizonY - 6)))
  ctx.restore()

  ctx.strokeStyle = dividerColor
  ctx.lineWidth = 1
  ctx.beginPath()
  ctx.moveTo(splitX, 0)
  ctx.lineTo(splitX, H)
  ctx.stroke()

  const yawDeg = Math.round((yaw * 180) / Math.PI)
  const pitchDeg = Math.round((pitch * 180) / Math.PI)

  ctx.fillStyle = 'rgba(255, 255, 255, 0.8)'
  ctx.font = '600 10.5px ui-monospace, SFMono-Regular, monospace'
  ctx.fillText(`Blender 5.2 · 50mm`, 10, 18)

  ctx.fillStyle = dark ? 'rgba(226, 232, 240, 0.82)' : 'rgba(15, 23, 42, 0.78)'
  ctx.fillText(`Saier Guide · Yaw ${yawDeg}° Pitch ${pitchDeg}°`, splitX + 10, 18)

  ctx.restore()
}

function handleBlenderPointerDown(event: PointerEvent): void {
  isDraggingBlender = true
  lastDragPos = { x: event.clientX, y: event.clientY }
  blenderCanvasRef.value?.setPointerCapture?.(event.pointerId)
}

function handleBlenderPointerMove(event: PointerEvent): void {
  if (!isDraggingBlender)
    return
  const dx = event.clientX - lastDragPos.x
  const dy = event.clientY - lastDragPos.y
  lastDragPos = { x: event.clientX, y: event.clientY }
  blenderYaw.value += dx * 0.012
  blenderPitch.value = Math.max(-0.65, Math.min(1.15, blenderPitch.value + dy * 0.01))
  drawBlenderBridge()
}

function handleBlenderPointerUp(event: PointerEvent): void {
  if (!isDraggingBlender)
    return
  isDraggingBlender = false
  blenderCanvasRef.value?.releasePointerCapture?.(event.pointerId)
}

watch([isDark, lang], () => {
  drawBlenderBridge()
})

let revealObserver: IntersectionObserver | null = null
let sizeObserver: IntersectionObserver | null = null

onMounted(() => {
  if (typeof window === 'undefined')
    return
  reducedMotion = window.matchMedia?.('(prefers-reduced-motion: reduce)').matches ?? false
  drawBlenderBridge()

  if ('ResizeObserver' in window && blenderCanvasRef.value) {
    blenderResizeObserver = new ResizeObserver(() => scheduleBlenderDraw())
    blenderResizeObserver.observe(blenderCanvasRef.value)
  }

  if (!reducedMotion && 'IntersectionObserver' in window) {
    if (sizeCardRef.value) {
      const sRect = sizeCardRef.value.getBoundingClientRect()
      if (sRect.top >= window.innerHeight * 0.96) {
        barsReady.value = false
        sizeObserver = new IntersectionObserver(
          (entries) => {
            if (entries.some(e => e.isIntersecting)) {
              barsReady.value = true
              sizeObserver?.disconnect()
            }
          },
          { threshold: 0.12 },
        )
        sizeObserver.observe(sizeCardRef.value)
      }
    }

    const sections = document.querySelectorAll<HTMLElement>('.saier-reveal')
    revealObserver = new IntersectionObserver(
      (entries) => {
        for (const entry of entries) {
          if (entry.isIntersecting) {
            entry.target.classList.add('is-visible')
            revealObserver?.unobserve(entry.target)
          }
        }
      },
      { threshold: 0.08, rootMargin: '0px 0px -32px 0px' },
    )
    sections.forEach((sec) => {
      const rect = sec.getBoundingClientRect()
      if (rect.top < window.innerHeight * 0.92) {
        sec.classList.add('is-visible')
      }
      else {
        sec.classList.add('is-reveal-armed')
        revealObserver?.observe(sec)
      }
    })
  }
})

onBeforeUnmount(() => {
  revealObserver?.disconnect()
  sizeObserver?.disconnect()
  blenderResizeObserver?.disconnect()
  if (blenderDrawFrame) {
    cancelAnimationFrame(blenderDrawFrame)
    blenderDrawFrame = 0
  }
  if (copyTimer) {
    clearTimeout(copyTimer)
    copyTimer = null
  }
})
</script>

<template>
  <div class="saier-lp">
    <!-- 1. Hero Theater (Pure Ceramic / Deep Graphite Band) -->
    <section class="saier-lp__band saier-lp__band--a saier-lp__hero">
      <div class="saier-lp__hero-glow" aria-hidden="true" />
      <div class="saier-lp__container saier-lp__hero-inner">
        <div class="saier-lp__brand-badge">
          <img
            :src="appIcon.src"
            :alt="isEn ? 'Saier' : '云绘 Saier'"
            class="saier-lp__app-icon"
          >
          <span>{{ copy.hero.eyebrow }}</span>
        </div>

        <h1 class="saier-lp__headline">
          {{ copy.hero.headline }}
        </h1>

        <p class="saier-lp__subtitle">
          {{ copy.hero.subtitle }}
        </p>

        <div class="saier-lp__ctas">
          <a :href="copy.hero.primaryHref" class="saier-lp__cta is-primary">
            {{ copy.hero.primaryCta }}
          </a>
          <a
            href="https://saier.yunle.fun"
            target="_blank"
            rel="noopener noreferrer"
            class="saier-lp__cta is-secondary"
          >
            {{ copy.hero.secondaryCta }}
          </a>
          <a :href="copy.hero.tertiaryHref" class="saier-lp__cta is-ghost">
            {{ copy.hero.tertiaryCta }} →
          </a>
        </div>

        <div class="saier-lp__theater-bezel">
          <div class="saier-lp__bezel-spectrum" aria-hidden="true" />
          <ClientOnly>
            <SaierHeroShowcase />
            <template #fallback>
              <div class="saier-lp__theater-skeleton" />
            </template>
          </ClientOnly>
        </div>
      </div>
    </section>

    <!-- 2 & 3. Spec Ribbon + Bento Feature Showcase (Porcelain / Studio Dark Band) -->
    <section class="saier-lp__band saier-lp__band--b saier-lp__section saier-reveal">
      <div class="saier-lp__ambient-orb saier-lp__ambient-orb--bento" aria-hidden="true" />
      <div class="saier-lp__container">
        <div class="saier-lp__spec-grid">
          <div v-for="spec in copy.specs" :key="spec.value" class="saier-lp__spec-cell">
            <div class="saier-lp__spec-value">
              {{ spec.value }}
            </div>
            <div class="saier-lp__spec-label">
              {{ spec.label }}
            </div>
          </div>
        </div>

        <header class="saier-lp__section-head saier-lp__bento-head">
          <span class="saier-lp__eyebrow">{{ copy.bento.eyebrow }}</span>
          <h2 class="saier-lp__section-title">
            {{ copy.bento.title }}
          </h2>
        </header>

        <div class="saier-lp__bento">
          <!-- Card 1: Size & Performance Scale -->
          <article ref="sizeCardRef" class="saier-lp__card saier-lp__card--span7">
            <div class="saier-lp__card-top">
              <div>
                <span class="saier-lp__card-eyebrow">{{ copy.bento.size.eyebrow }}</span>
                <h3>{{ copy.bento.size.title }}</h3>
              </div>
              <div class="saier-lp__seg-control" role="tablist">
                <button
                  id="saier-size-tab-desktop"
                  type="button"
                  role="tab"
                  aria-controls="saier-size-panel"
                  :tabindex="sizeTab === 'desktop' ? 0 : -1"
                  class="saier-lp__seg-btn"
                  :class="{ 'is-active': sizeTab === 'desktop' }"
                  :aria-selected="sizeTab === 'desktop'"
                  @click="sizeTab = 'desktop'"
                  @keydown="handleSizeTabKeydown"
                >
                  {{ copy.bento.size.desktopTab }}
                </button>
                <button
                  id="saier-size-tab-cli"
                  type="button"
                  role="tab"
                  aria-controls="saier-size-panel"
                  :tabindex="sizeTab === 'cli' ? 0 : -1"
                  class="saier-lp__seg-btn"
                  :class="{ 'is-active': sizeTab === 'cli' }"
                  :aria-selected="sizeTab === 'cli'"
                  @click="sizeTab = 'cli'"
                  @keydown="handleSizeTabKeydown"
                >
                  {{ copy.bento.size.cliTab }}
                </button>
                <button
                  id="saier-size-tab-memory"
                  type="button"
                  role="tab"
                  aria-controls="saier-size-panel"
                  :tabindex="sizeTab === 'memory' ? 0 : -1"
                  class="saier-lp__seg-btn"
                  :class="{ 'is-active': sizeTab === 'memory' }"
                  :aria-selected="sizeTab === 'memory'"
                  @click="sizeTab = 'memory'"
                  @keydown="handleSizeTabKeydown"
                >
                  {{ copy.bento.size.memoryTab }}
                </button>
              </div>
            </div>

            <div
              id="saier-size-panel"
              role="tabpanel"
              :aria-labelledby="`saier-size-tab-${sizeTab}`"
            >
              <div class="saier-lp__hero-metric-row">
                <span class="saier-lp__hero-metric">{{ activeSizeMetric }}</span>
                <span class="saier-lp__hero-ratio">{{ activeSizeRatio }}</span>
              </div>

              <template v-if="sizeTab === 'memory'">
                <div class="saier-lp__memory-wrap">
                  <SaierMemoryPlayground mode="compact" />
                </div>
              </template>
              <template v-else>
                <p class="saier-lp__card-desc">
                  {{ copy.bento.size.desc }}
                </p>

                <div class="saier-lp__bars">
                  <div v-for="bar in sizeBars" :key="bar.name" class="saier-lp__bar-row">
                    <div class="saier-lp__bar-meta">
                      <span :class="{ 'is-highlight': bar.highlight }">{{ bar.name }}</span>
                      <code :class="{ 'is-highlight': bar.highlight }">{{ bar.size }}</code>
                    </div>
                    <div class="saier-lp__bar-track">
                      <div
                        class="saier-lp__bar-fill"
                        :class="{ 'is-brand': bar.highlight }"
                        :style="{ width: barsReady ? `${bar.pct}%` : '0%' }"
                      />
                    </div>
                  </div>
                </div>
              </template>
            </div>

            <p class="saier-lp__card-footnote">
              {{ sizeTab === 'memory' ? copy.bento.size.memoryFootnote : copy.bento.size.footnote }}
            </p>
          </article>

          <!-- Card 2: macOS Native UI Card -->
          <article
            class="saier-lp__card saier-lp__card--span5 saier-lp__mac-card"
            @pointermove="handleMacCardMove"
            @pointerleave="resetMacCardTilt"
          >
            <div class="saier-lp__card-top">
              <div>
                <span class="saier-lp__card-eyebrow">{{ copy.bento.macos.eyebrow }}</span>
                <h3>{{ copy.bento.macos.title }}</h3>
              </div>
              <span class="saier-lp__metal-pill">{{ copy.bento.macos.pill }}</span>
            </div>

            <p class="saier-lp__card-desc">
              {{ copy.bento.macos.desc }}
            </p>

            <div
              class="saier-lp__mac-window"
              :style="{
                transform: `perspective(900px) rotateX(${cardTilt.x}deg) rotateY(${cardTilt.y}deg)`,
              }"
            >
              <div class="saier-lp__mac-menubar">
                <div class="saier-lp__traffic-lights" aria-hidden="true">
                  <span class="is-red" />
                  <span class="is-yellow" />
                  <span class="is-green" />
                </div>
                <div class="saier-lp__mac-menu-items">
                  <span v-for="(item, idx) in copy.bento.macos.menus" :key="item" :class="{ 'is-bold': idx === 0 }">
                    {{ item }}
                  </span>
                </div>
              </div>

              <div class="saier-lp__mac-canvas-area">
                <svg class="saier-lp__mac-stroke" viewBox="0 0 240 156" fill="none" aria-hidden="true">
                  <defs>
                    <linearGradient id="saierMacInk" x1="12" y1="20" x2="210" y2="120" gradientUnits="userSpaceOnUse">
                      <stop offset="0%" stop-color="#2563eb" />
                      <stop offset="30%" stop-color="#06b6d4" />
                      <stop offset="60%" stop-color="#22c55e" />
                      <stop offset="82%" stop-color="#facc15" />
                      <stop offset="100%" stop-color="#ec4899" />
                    </linearGradient>
                  </defs>

                  <!-- Brush 0: Sharp expressive Spectrum Inking Pen -->
                  <g v-if="activeBrushRow === 0">
                    <path
                      d="M16 118 C 52 26, 108 134, 168 38 C 184 18, 206 38, 214 56"
                      stroke="url(#saierMacInk)"
                      stroke-width="10"
                      stroke-linecap="round"
                    />
                    <path
                      d="M28 132 C 74 96, 128 118, 178 72"
                      stroke="#2563eb"
                      stroke-width="3"
                      stroke-linecap="round"
                      opacity="0.7"
                    />
                  </g>

                  <!-- Brush 1: Translucent Wet Watercolor washes -->
                  <g v-else-if="activeBrushRow === 1">
                    <circle cx="88" cy="74" r="42" fill="#38bdf8" opacity="0.28" />
                    <circle cx="126" cy="92" r="38" fill="#ec4899" opacity="0.24" />
                    <circle cx="62" cy="96" r="28" fill="#facc15" opacity="0.26" />
                    <path
                      d="M24 98 C 68 42, 126 118, 198 54"
                      stroke="url(#saierMacInk)"
                      stroke-width="22"
                      stroke-linecap="round"
                      opacity="0.45"
                    />
                  </g>

                  <!-- Brush 2: Textured Dry Charcoal strokes -->
                  <g v-else>
                    <path
                      d="M18 112 C 62 34, 114 114, 186 42"
                      stroke="#334155"
                      stroke-width="14"
                      stroke-linecap="round"
                      stroke-dasharray="4 3 10 2"
                      opacity="0.72"
                    />
                    <path
                      d="M24 120 C 68 44, 118 122, 192 50"
                      stroke="#64748b"
                      stroke-width="6"
                      stroke-linecap="round"
                      stroke-dasharray="2 4 6 3"
                      opacity="0.85"
                    />
                    <path
                      d="M30 84 C 76 58, 130 96, 178 66"
                      stroke="#0f172a"
                      stroke-width="2.5"
                      stroke-dasharray="3 3"
                      opacity="0.65"
                    />
                  </g>
                </svg>

                <div class="saier-lp__mac-nspanel">
                  <div class="saier-lp__mac-panel-title">
                    {{ copy.bento.macos.panelTitle }}
                  </div>
                  <button
                    v-for="(brush, idx) in copy.bento.macos.brushes"
                    :key="brush"
                    type="button"
                    class="saier-lp__mac-brush-item"
                    :class="{ 'is-selected': activeBrushRow === idx }"
                    @click="activeBrushRow = idx"
                  >
                    {{ brush }}
                  </button>
                </div>
              </div>
            </div>

            <p class="saier-lp__card-footnote">
              {{ copy.bento.macos.footerNote }}
            </p>
          </article>

          <!-- Card 3: Obsidian Native MCP Protocol Card -->
          <article class="saier-lp__card saier-lp__card--span6 saier-lp__card--obsidian">
            <div class="saier-lp__card-top">
              <div>
                <span class="saier-lp__card-eyebrow">{{ copy.bento.mcp.eyebrow }}</span>
                <h3>{{ copy.bento.mcp.title }}</h3>
              </div>
            </div>

            <p class="saier-lp__card-desc">
              {{ copy.bento.mcp.desc }}
            </p>

            <div class="saier-lp__mcp-status-line">
              <span class="saier-lp__pulse-dot" aria-hidden="true" />
              <code>{{ copy.bento.mcp.liveBadge }}</code>
            </div>

            <div class="saier-lp__mcp-steps" role="tablist">
              <button
                v-for="(step, idx) in MCP_STEPS"
                :id="`saier-mcp-tab-${step.id}`"
                :key="step.id"
                type="button"
                role="tab"
                aria-controls="saier-mcp-panel"
                :tabindex="activeMcpStep === idx ? 0 : -1"
                class="saier-lp__mcp-step"
                :class="{ 'is-active': activeMcpStep === idx }"
                :aria-selected="activeMcpStep === idx"
                @click="activeMcpStep = idx"
                @keydown="handleMcpTabKeydown($event, idx)"
              >
                <code>{{ idx + 1 }}. {{ step.label }}</code>
              </button>
            </div>

            <pre
              id="saier-mcp-panel"
              role="tabpanel"
              :aria-labelledby="`saier-mcp-tab-${currentMcpStep.id}`"
              tabindex="0"
              class="saier-lp__code-box"
            ><code><template v-for="(line, li) in currentMcpStep.lines" :key="li"><span v-for="(tok, ti) in line" :key="ti" :class="tok.kind ? `tok-${tok.kind}` : undefined">{{ tok.text }}</span>{{ '\n' }}</template></code></pre>

            <div class="saier-lp__mvcc-graph">
              <span class="saier-lp__mvcc-node">●──● {{ copy.bento.mcp.mainTag }}</span>
              <span class="saier-lp__mvcc-branch">╰──● {{ copy.bento.mcp.branchTag }}</span>
            </div>
          </article>

          <!-- Card 4: Interactive Blender 5.2 Live Perspective Sync -->
          <article class="saier-lp__card saier-lp__card--span6">
            <div class="saier-lp__card-top">
              <div>
                <span class="saier-lp__card-eyebrow">{{ copy.bento.blender.eyebrow }}</span>
                <h3>{{ copy.bento.blender.title }}</h3>
              </div>
              <div class="saier-lp__seg-control">
                <button
                  v-for="preset in copy.bento.blender.presets"
                  :key="preset.id"
                  type="button"
                  class="saier-lp__seg-btn"
                  :class="{ 'is-active': activeBlenderPreset === preset.id }"
                  @click="setBlenderPreset(preset.id)"
                >
                  {{ preset.label }}
                </button>
              </div>
            </div>

            <p class="saier-lp__card-desc">
              {{ copy.bento.blender.desc }}
            </p>

            <div class="saier-lp__blender-stage">
              <canvas
                ref="blenderCanvasRef"
                class="saier-lp__blender-canvas"
                @pointerdown="handleBlenderPointerDown"
                @pointermove="handleBlenderPointerMove"
                @pointerup="handleBlenderPointerUp"
                @pointercancel="handleBlenderPointerUp"
              />
            </div>

            <p class="saier-lp__card-footnote">
              {{ copy.bento.blender.dragHint }}
            </p>
          </article>

          <!-- Card 5: Pro Workflow Strip -->
          <article class="saier-lp__card saier-lp__card--span12 saier-lp__workflow-strip">
            <div v-for="item in copy.bento.workflow" :key="item.title" class="saier-lp__workflow-cell">
              <h4>{{ item.title }}</h4>
              <p>{{ item.desc }}</p>
              <a :href="item.linkHref">{{ item.linkText }}</a>
            </div>
          </article>
        </div>
      </div>
    </section>

    <!-- 4. Two Clear Engine Tracks (Pure Band) -->
    <section class="saier-lp__band saier-lp__band--a saier-lp__section saier-reveal">
      <div class="saier-lp__container">
        <header class="saier-lp__section-head">
          <span class="saier-lp__eyebrow">{{ copy.tracks.eyebrow }}</span>
          <h2 class="saier-lp__section-title">
            {{ copy.tracks.title }}
          </h2>
          <p class="saier-lp__section-sub">
            {{ copy.tracks.subtitle }}
          </p>
        </header>

        <div class="saier-lp__tracks-grid">
          <article class="saier-lp__track-card saier-lp__card--obsidian is-flagship">
            <div class="saier-lp__track-eyebrow">
              {{ copy.tracks.desktop.tag }}
            </div>
            <h3>{{ copy.tracks.desktop.name }}</h3>
            <div class="saier-lp__track-engine">
              <code>{{ copy.tracks.desktop.engine }}</code>
            </div>
            <p>{{ copy.tracks.desktop.desc }}</p>

            <div class="saier-lp__chip-row">
              <span v-for="chip in copy.tracks.desktop.chips" :key="chip" class="saier-lp__chip is-dark">
                {{ chip }}
              </span>
            </div>

            <div class="saier-lp__pipeline-strip">
              <code>{{ copy.tracks.desktop.pipeline }}</code>
            </div>

            <div class="saier-lp__track-actions">
              <a :href="copy.tracks.desktop.href" class="saier-lp__cta is-primary">
                {{ copy.tracks.desktop.cta }}
              </a>
            </div>
          </article>

          <article class="saier-lp__track-card">
            <div class="saier-lp__track-eyebrow is-muted">
              {{ copy.tracks.web.tag }}
            </div>
            <h3>{{ copy.tracks.web.name }}</h3>
            <div class="saier-lp__track-engine">
              <code>{{ copy.tracks.web.engine }}</code>
            </div>
            <p>{{ copy.tracks.web.desc }}</p>

            <div class="saier-lp__chip-row">
              <span v-for="chip in copy.tracks.web.chips" :key="chip" class="saier-lp__chip">
                {{ chip }}
              </span>
            </div>

            <div class="saier-lp__sdk-copy">
              <code class="saier-lp__sdk-copy-code">$ {{ copy.tracks.web.copyCmd }}</code>
              <button
                type="button"
                class="saier-lp__sdk-copy-btn"
                :class="{ 'is-unavailable': sdkCopyState === 'unavailable' }"
                :aria-label="copy.tracks.web.copyAria"
                @click="copySdkCommand"
              >
                {{ sdkCopyLabel }}
              </button>
            </div>

            <div class="saier-lp__track-actions">
              <a
                :href="copy.tracks.web.href"
                target="_blank"
                rel="noopener noreferrer"
                class="saier-lp__cta is-secondary"
              >
                {{ copy.tracks.web.cta }}
              </a>
              <a :href="copy.tracks.web.sdkHref" class="saier-lp__cta is-ghost">
                {{ copy.tracks.web.sdkLink }}
              </a>
            </div>
          </article>
        </div>
      </div>
    </section>

    <!-- 5. Closing CTA (Porcelain / Studio Dark Band) -->
    <section class="saier-lp__band saier-lp__band--b saier-lp__closing saier-reveal">
      <div class="saier-lp__ambient-orb saier-lp__ambient-orb--closing" aria-hidden="true" />
      <div class="saier-lp__container">
        <div class="saier-lp__closing-inner">
          <h2>{{ copy.closing.title }}</h2>
          <p>{{ copy.closing.desc }}</p>
          <div class="saier-lp__ctas">
            <a :href="copy.closing.primaryHref" class="saier-lp__cta is-primary">
              {{ copy.closing.primaryCta }}
            </a>
            <a :href="copy.closing.secondaryHref" class="saier-lp__cta is-secondary">
              {{ copy.closing.secondaryCta }}
            </a>
          </div>
        </div>
      </div>
    </section>
  </div>
</template>

<style scoped>
.saier-lp {
  position: relative;
  color: var(--vp-c-text-1);
}

.saier-lp__band--a {
  background: var(--saier-band-a);
}

.saier-lp__band--b {
  position: relative;
  overflow: hidden;
  border-top: 1px solid var(--vp-c-divider);
  border-bottom: 1px solid var(--vp-c-divider);
  background: var(--saier-band-b);
}

.saier-lp__container {
  position: relative;
  z-index: 1;
  max-width: 1180px;
  margin: 0 auto;
  padding: 0 24px;
}

.saier-lp__ambient-orb {
  position: absolute;
  border-radius: 50%;
  pointer-events: none;
  filter: blur(28px);
}

.saier-lp__ambient-orb--bento {
  inset: 40px auto auto 50%;
  width: 920px;
  height: 460px;
  transform: translateX(-50%);
  background:
    radial-gradient(closest-side at 30% 45%, rgb(37 99 235 / 11%), transparent 70%),
    radial-gradient(closest-side at 72% 55%, rgb(6 182 212 / 9%), transparent 72%);
}

.saier-lp__ambient-orb--closing {
  inset: -60px auto auto 50%;
  width: 760px;
  height: 360px;
  transform: translateX(-50%);
  background:
    radial-gradient(closest-side at 42% 50%, rgb(37 99 235 / 10%), transparent 72%),
    radial-gradient(closest-side at 65% 45%, rgb(236 72 153 / 7%), transparent 74%);
}

/* Shared Apple frosted glass material */
.saier-lp__brand-badge,
.saier-lp__cta.is-secondary,
.saier-lp__theater-bezel,
.saier-lp__spec-grid,
.saier-lp__card,
.saier-lp__track-card,
.saier-lp__closing-inner {
  border: 1px solid var(--saier-glass-border);
  background: var(--saier-glass-bg);
  -webkit-backdrop-filter: saturate(var(--saier-glass-saturate)) blur(var(--saier-glass-blur));
  backdrop-filter: saturate(var(--saier-glass-saturate)) blur(var(--saier-glass-blur));
  box-shadow: var(--saier-glass-highlight), var(--saier-glass-shadow);
}

/*
 * Specular rim: a 1px gradient ring laid over the border that is brightest on
 * the top edge and fades out before mid-height, so panes read as lit glass
 * rather than flat outlined boxes.
 */
.saier-lp__spec-grid,
.saier-lp__card,
.saier-lp__track-card,
.saier-lp__closing-inner {
  position: relative;
  isolation: isolate;
}

.saier-lp__spec-grid::before,
.saier-lp__card::before,
.saier-lp__track-card::before,
.saier-lp__closing-inner::before {
  position: absolute;
  inset: -1px;
  z-index: -1;
  padding: 1px;
  border-radius: inherit;
  background: linear-gradient(180deg, var(--saier-glass-rim), transparent 46%);
  content: '';
  pointer-events: none;
  -webkit-mask:
    linear-gradient(#000 0 0) content-box,
    linear-gradient(#000 0 0);
  -webkit-mask-composite: xor;
  mask:
    linear-gradient(#000 0 0) content-box exclude,
    linear-gradient(#000 0 0);
}

.saier-lp__card--obsidian::before {
  background: linear-gradient(180deg, var(--saier-obsidian-rim), transparent 52%);
}

/* 1. Hero Theater */
.saier-lp__hero {
  position: relative;
  overflow: hidden;
  padding: 84px 0 64px;
}

.saier-lp__hero-glow {
  position: absolute;
  inset: -140px auto auto 50%;
  width: 920px;
  height: 480px;
  transform: translateX(-50%);
  border-radius: 50%;
  background:
    radial-gradient(closest-side at 44% 48%, rgb(37 99 235 / 14%), transparent 72%),
    radial-gradient(closest-side at 62% 40%, rgb(6 182 212 / 10%), transparent 74%);
  pointer-events: none;
}

.saier-lp__hero-inner {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  text-align: center;
}

.saier-lp__brand-badge {
  display: inline-flex;
  align-items: center;
  gap: 8px;
  padding: 5px 14px 5px 6px;
  border-radius: 999px;
  color: var(--vp-c-text-2);
  font-size: 13px;
  font-weight: 550;
}

.saier-lp__app-icon {
  width: 24px;
  height: 24px;
  border-radius: 21.5%;
}

.saier-lp__headline {
  margin: 26px 0 0;
  font-family: var(--saier-font-brand);
  font-size: clamp(2.65rem, 6vw, 4.5rem);
  font-weight: 700;
  line-height: 1.06;
  letter-spacing: -0.032em;
  color: var(--vp-c-text-1);
  text-wrap: balance;
}

.saier-lp__subtitle {
  max-width: 680px;
  margin: 22px 0 0;
  color: var(--vp-c-text-2);
  font-size: clamp(1.02rem, 1.8vw, 1.22rem);
  line-height: 1.62;
  text-wrap: pretty;
}

.saier-lp__ctas {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: center;
  gap: 12px;
  margin-top: 30px;
}

.saier-lp__cta {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  padding: 11px 22px;
  border-radius: 999px;
  font-size: 14.5px;
  font-weight: 600;
  text-decoration: none;
  transition: transform 0.18s ease, background-color 0.18s ease, border-color 0.18s ease;
}

.saier-lp__cta:hover {
  transform: translateY(-1px);
}

.saier-lp__cta.is-primary {
  background: var(--vp-c-brand-1);
  color: var(--saier-docs-on-accent);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 32%),
    0 10px 24px -10px rgb(37 99 235 / 55%);
}

.saier-lp__cta.is-primary:hover {
  background: var(--vp-c-brand-2);
}

.saier-lp__cta.is-secondary {
  color: var(--vp-c-text-1);
}

.saier-lp__cta.is-secondary:hover {
  border-color: var(--vp-c-brand-1);
  background: var(--saier-glass-bg-strong);
}

.saier-lp__cta.is-ghost {
  color: var(--vp-c-brand-1);
  padding-inline: 12px;
}

.saier-lp__theater-bezel {
  position: relative;
  overflow: hidden;
  width: 100%;
  margin-top: 44px;
  padding: 10px;
  border-color: var(--saier-glass-border-strong);
  border-radius: 22px;
  box-shadow: var(--saier-glass-highlight), var(--saier-glass-shadow-elevated);
  text-align: left;
}

.saier-lp__bezel-spectrum {
  height: 2px;
  margin: -10px -10px 10px;
  background: var(--saier-brand-spectrum);
  opacity: 0.78;
}

.saier-lp__theater-skeleton {
  min-height: 490px;
  border-radius: 12px;
  background: var(--vp-c-bg);
}

/* 2. Specs Bar */
.saier-lp__section {
  padding: 68px 0;
}

/* One continuous glass ribbon with hairline dividers, not four floating tiles. */
.saier-lp__spec-grid {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  border-radius: 22px;
}

.saier-lp__spec-cell {
  padding: 26px 18px 24px;
  text-align: center;
}

.saier-lp__spec-cell + .saier-lp__spec-cell {
  border-left: 1px solid var(--saier-glass-border);
}

.saier-lp__spec-value {
  font-size: clamp(1.65rem, 2.8vw, 2.25rem);
  font-weight: 700;
  line-height: 1.1;
  letter-spacing: -0.028em;
  color: var(--vp-c-text-1);
}

.saier-lp__spec-label {
  margin-top: 8px;
  color: var(--vp-c-text-2);
  font-size: 13px;
  letter-spacing: 0.005em;
}

/* 3. Sections & Bento Grid */
.saier-lp__bento-head {
  margin-top: 60px;
}

.saier-lp__section-head {
  margin-bottom: 32px;
  text-align: center;
}

.saier-lp__eyebrow {
  display: inline-block;
  color: var(--vp-c-brand-1);
  font-size: 12px;
  font-weight: 650;
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.saier-lp__section-title {
  margin: 10px 0 0;
  border: 0;
  padding: 0;
  font-size: clamp(1.8rem, 3.4vw, 2.6rem);
  font-weight: 700;
  letter-spacing: -0.024em;
  line-height: 1.14;
  text-wrap: balance;
}

.saier-lp__section-sub {
  max-width: 660px;
  margin: 14px auto 0;
  color: var(--vp-c-text-2);
  font-size: 15.5px;
  line-height: 1.62;
  text-wrap: pretty;
}

.saier-lp__bento {
  display: grid;
  grid-template-columns: repeat(12, minmax(0, 1fr));
  gap: 20px;
}

.saier-lp__card {
  display: flex;
  flex-direction: column;
  padding: 30px;
  border-radius: 24px;
  transition: border-color 0.2s ease;
}

.saier-lp__card:hover {
  border-color: var(--saier-glass-border-strong);
}

.saier-lp__card--obsidian {
  border-color: var(--saier-obsidian-border);
  background:
    radial-gradient(520px circle at 85% 0%, rgb(37 99 235 / 16%), transparent 60%),
    var(--saier-obsidian-bg);
  color: #f8fafc;
  box-shadow: var(--saier-obsidian-shadow);
}

.saier-lp__card.saier-lp__card--obsidian:hover {
  border-color: rgb(96 165 250 / 34%);
}

.saier-lp__card--span7 {
  grid-column: span 7;
}

.saier-lp__card--span5 {
  grid-column: span 5;
}

.saier-lp__card--span6 {
  grid-column: span 6;
}

.saier-lp__card--span12 {
  grid-column: span 12;
}

.saier-lp__card-top {
  display: flex;
  flex-wrap: wrap;
  align-items: flex-start;
  justify-content: space-between;
  gap: 12px;
}

.saier-lp__card-eyebrow {
  display: block;
  color: var(--vp-c-text-3);
  font-size: 11px;
  font-weight: 650;
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.saier-lp__card--obsidian .saier-lp__card-eyebrow {
  color: #94a3b8;
}

.saier-lp__card-top h3 {
  margin: 6px 0 0;
  font-size: 1.28rem;
  font-weight: 680;
  letter-spacing: -0.025em;
  line-height: 1.25;
}

.saier-lp__card--obsidian h3 {
  color: #f8fafc;
}

.saier-lp__card-desc {
  margin: 10px 0 18px;
  color: var(--vp-c-text-2);
  font-size: 14px;
  line-height: 1.58;
  text-wrap: pretty;
}

.saier-lp__card--obsidian .saier-lp__card-desc {
  color: #94a3b8;
}

.saier-lp__card-footnote {
  margin: 16px 0 0;
  color: var(--vp-c-text-3);
  font-size: 12px;
  line-height: 1.45;
}

.saier-lp__seg-control {
  display: inline-flex;
  padding: 3px;
  border: 1px solid var(--saier-glass-border);
  border-radius: 10px;
  background: var(--saier-glass-bg-subtle);
}

.saier-lp__seg-btn {
  padding: 4px 10px;
  border: 0;
  border-radius: 7px;
  background: transparent;
  color: var(--vp-c-text-2);
  font-size: 12px;
  font-weight: 550;
  cursor: pointer;
}

.saier-lp__seg-btn.is-active {
  background: var(--saier-glass-bg-strong);
  color: var(--vp-c-brand-1);
  box-shadow: var(--saier-glass-highlight), 0 2px 6px rgb(15 23 42 / 10%);
}

/* Size Bars + Oversized Hero Metric */
.saier-lp__hero-metric-row {
  display: flex;
  flex-wrap: wrap;
  align-items: baseline;
  gap: 12px;
  margin-top: 14px;
}

.saier-lp__memory-wrap {
  margin-top: 14px;
}

.saier-lp__hero-metric {
  font-size: clamp(2.25rem, 4vw, 3.1rem);
  font-weight: 750;
  letter-spacing: -0.04em;
  line-height: 1;
  color: var(--vp-c-brand-1);
  font-variant-numeric: tabular-nums;
}

.saier-lp__hero-ratio {
  color: var(--vp-c-text-2);
  font-size: 13px;
  font-weight: 550;
}

.saier-lp__bars {
  display: grid;
  gap: 12px;
  margin-top: auto;
}

.saier-lp__bar-meta {
  display: flex;
  justify-content: space-between;
  gap: 8px;
  margin-bottom: 5px;
  font-size: 12.5px;
  color: var(--vp-c-text-2);
}

.saier-lp__bar-meta .is-highlight {
  color: var(--vp-c-text-1);
  font-weight: 650;
}

.saier-lp__bar-track {
  height: 8px;
  border-radius: 999px;
  background: var(--saier-track-bg);
  box-shadow: inset 0 1px 1px rgb(15 23 42 / 6%);
  overflow: hidden;
}

.saier-lp__bar-fill {
  height: 100%;
  border-radius: 999px;
  background: var(--vp-c-text-3);
  opacity: 0.38;
  transition: width 0.55s cubic-bezier(0.22, 1, 0.36, 1);
}

.saier-lp__bar-fill.is-brand {
  background: var(--vp-c-brand-1);
  opacity: 1;
}

/* macOS Native Window */
.saier-lp__metal-pill {
  padding: 3px 9px;
  border: 1px solid var(--vp-c-divider);
  border-radius: 999px;
  background: var(--vp-c-bg-alt);
  color: var(--vp-c-text-2);
  font-size: 11.5px;
  font-family: var(--vp-font-family-mono);
}

.saier-lp__mac-window {
  margin-top: auto;
  border: 1px solid var(--saier-glass-border-strong);
  border-radius: 14px;
  overflow: hidden;
  background: var(--saier-glass-bg-strong);
  box-shadow: var(--saier-glass-highlight), 0 16px 32px -16px rgb(15 23 42 / 24%);
  transition: transform 0.2s ease-out;
}

.saier-lp__mac-menubar {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 7px 11px;
  border-bottom: 1px solid var(--saier-glass-border);
  background: var(--saier-glass-bg);
  -webkit-backdrop-filter: saturate(180%) blur(14px);
  backdrop-filter: saturate(180%) blur(14px);
  font-size: 11px;
  color: var(--vp-c-text-2);
}

.saier-lp__traffic-lights {
  display: flex;
  gap: 5px;
}

.saier-lp__traffic-lights span {
  width: 8px;
  height: 8px;
  border-radius: 50%;
}

.saier-lp__traffic-lights .is-red {
  background: #ff5f57;
}

.saier-lp__traffic-lights .is-yellow {
  background: #febc2e;
}

.saier-lp__traffic-lights .is-green {
  background: #28c840;
}

.saier-lp__mac-menu-items {
  display: flex;
  gap: 10px;
  overflow: hidden;
  white-space: nowrap;
}

.saier-lp__mac-menu-items .is-bold {
  font-weight: 700;
  color: var(--vp-c-text-1);
}

.saier-lp__mac-canvas-area {
  position: relative;
  height: 188px;
  padding: 14px;
  background-color: #ffffff;
  background-image: radial-gradient(rgb(15 23 42 / 12%) 1px, transparent 1px);
  background-size: 16px 16px;
}

.saier-lp__mac-stroke {
  width: 62%;
  height: 100%;
}

.saier-lp__mac-nspanel {
  position: absolute;
  top: 12px;
  right: 12px;
  width: 144px;
  padding: 8px;
  border: 1px solid rgb(15 23 42 / 12%);
  border-radius: 11px;
  background: rgb(255 255 255 / 74%);
  -webkit-backdrop-filter: saturate(200%) blur(18px);
  backdrop-filter: saturate(200%) blur(18px);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 88%),
    0 12px 26px -6px rgb(15 23 42 / 18%);
}

.saier-lp__mac-panel-title {
  margin-bottom: 5px;
  padding-inline: 4px;
  color: var(--vp-c-text-3);
  font-size: 10px;
  font-weight: 650;
}

.saier-lp__mac-brush-item {
  display: block;
  width: 100%;
  padding: 5px 7px;
  border: 0;
  border-radius: 6px;
  background: transparent;
  text-align: left;
  font-size: 11px;
  color: var(--vp-c-text-2);
  cursor: pointer;
}

.saier-lp__mac-brush-item.is-selected {
  background: var(--vp-c-brand-soft);
  color: var(--vp-c-brand-1);
  font-weight: 600;
}

/* Obsidian MCP Card */
.saier-lp__mcp-status-line {
  display: inline-flex;
  align-items: center;
  align-self: flex-start;
  gap: 8px;
  margin-bottom: 12px;
  padding: 4px 10px;
  border: 1px solid rgb(255 255 255 / 12%);
  border-radius: 999px;
  background: var(--saier-obsidian-surface);
  color: #cbd5e1;
  font-size: 11.5px;
}

.saier-lp__pulse-dot {
  width: 7px;
  height: 7px;
  border-radius: 50%;
  background: #22c55e;
  box-shadow: 0 0 8px #22c55e;
}

.saier-lp__mcp-steps {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 7px;
  margin-bottom: 12px;
}

.saier-lp__mcp-step {
  padding: 6px 9px;
  border: 1px solid rgb(255 255 255 / 12%);
  border-radius: 8px;
  background: var(--saier-obsidian-surface);
  color: #94a3b8;
  font-size: 11.5px;
  text-align: left;
  cursor: pointer;
}

.saier-lp__mcp-step.is-active {
  border-color: #60a5fa;
  background: rgb(37 99 235 / 22%);
  color: #93c5fd;
}

.saier-lp__code-box {
  margin: 0;
  padding: 13px 14px;
  border: 1px solid rgb(255 255 255 / 10%);
  border-radius: 12px;
  background: #090b10;
  color: #e2e8f0;
  font-size: 11.5px;
  line-height: 1.5;
  overflow-x: auto;
}

.tok-key {
  color: #93c5fd;
}

.tok-string {
  color: #86efac;
}

.tok-literal {
  color: #fcd34d;
}

.tok-punct {
  color: #64748b;
}

.saier-lp__mvcc-graph {
  display: flex;
  flex-wrap: wrap;
  gap: 8px 16px;
  margin-top: auto;
  padding-top: 14px;
  font-size: 11.5px;
  font-family: var(--vp-font-family-mono);
}

.saier-lp__mvcc-node {
  color: #94a3b8;
}

.saier-lp__mvcc-branch {
  color: #60a5fa;
}

/*
 * Blender Canvas: the stage takes its 560:244 ratio as a base size, then grows
 * with the bento row (the MCP card sets the height) so the split viewport
 * fills the card instead of leaving an empty band above it. The canvas redraws
 * at the stage's exact ratio via ResizeObserver, so pixels never stretch.
 */
.saier-lp__blender-stage {
  position: relative;
  flex: 1 0 auto;
  aspect-ratio: 560 / 244;
  border: 1px solid var(--saier-glass-border-strong);
  border-radius: 14px;
  overflow: hidden;
  background: #17191f;
  background-clip: padding-box;
  box-shadow: 0 10px 24px -18px rgb(15 23 42 / 40%);
}

.saier-lp__blender-canvas {
  position: absolute;
  inset: 0;
  display: block;
  width: 100%;
  height: 100%;
  object-fit: contain;
  cursor: grab;
  touch-action: none;
}

.saier-lp__blender-canvas:active {
  cursor: grabbing;
}

/* Workflow Strip */
.saier-lp__workflow-strip {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 24px;
}

.saier-lp__workflow-cell h4 {
  margin: 0 0 6px;
  font-size: 15.5px;
  font-weight: 650;
}

.saier-lp__workflow-cell p {
  margin: 0 0 10px;
  color: var(--vp-c-text-2);
  font-size: 13.5px;
  line-height: 1.55;
}

.saier-lp__workflow-cell a {
  color: var(--vp-c-brand-1);
  font-size: 13.5px;
  font-weight: 600;
  text-decoration: none;
}

.saier-lp__workflow-cell a:hover {
  text-decoration: underline;
}

/* 4. Two Clear Tracks */
.saier-lp__tracks-grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 22px;
}

.saier-lp__track-card {
  display: flex;
  flex-direction: column;
  padding: 32px;
  border-radius: 24px;
  transition: border-color 0.2s ease;
}

.saier-lp__track-card:hover {
  border-color: var(--saier-glass-border-strong);
}

.saier-lp__track-card.is-flagship {
  border-color: var(--saier-obsidian-border);
  background:
    radial-gradient(500px circle at 12% 0%, rgb(37 99 235 / 18%), transparent 60%),
    var(--saier-obsidian-bg);
  color: #f8fafc;
  box-shadow: var(--saier-obsidian-shadow);
}

.saier-lp__track-card.is-flagship:hover {
  border-color: rgb(96 165 250 / 34%);
}

.saier-lp__track-eyebrow {
  color: #60a5fa;
  font-size: 11.5px;
  font-weight: 650;
  letter-spacing: 0.08em;
  text-transform: uppercase;
}

.saier-lp__track-eyebrow.is-muted {
  color: var(--vp-c-text-3);
}

.saier-lp__track-card h3 {
  margin: 10px 0 4px;
  font-size: 1.48rem;
  font-weight: 700;
  letter-spacing: -0.025em;
}

.saier-lp__track-card.is-flagship h3 {
  color: #f8fafc;
}

.saier-lp__track-engine {
  margin-bottom: 14px;
  color: var(--vp-c-text-3);
  font-size: 12.5px;
}

.saier-lp__track-card.is-flagship .saier-lp__track-engine {
  color: #93c5fd;
}

.saier-lp__track-card p {
  margin: 0 0 18px;
  color: var(--vp-c-text-2);
  font-size: 14.5px;
  line-height: 1.62;
  text-wrap: pretty;
}

.saier-lp__track-card.is-flagship p {
  color: #cbd5e1;
}

.saier-lp__chip-row {
  display: flex;
  flex-wrap: wrap;
  gap: 8px;
  margin-bottom: 16px;
}

.saier-lp__chip {
  padding: 4px 10px;
  border: 1px solid var(--vp-c-divider);
  border-radius: 999px;
  background: var(--vp-c-bg-alt);
  color: var(--vp-c-text-2);
  font-size: 12px;
  font-weight: 550;
}

.saier-lp__chip.is-dark {
  border-color: rgb(255 255 255 / 14%);
  background: var(--saier-obsidian-surface);
  color: #e2e8f0;
}

/* Pipeline strip and SDK copy row share one height so both track cards keep a common baseline. */
.saier-lp__pipeline-strip,
.saier-lp__sdk-copy {
  box-sizing: border-box;
  display: flex;
  align-items: center;
  min-height: 50px;
}

.saier-lp__pipeline-strip {
  margin-bottom: 22px;
  padding: 10px 14px;
  white-space: nowrap;
  border: 1px solid rgb(255 255 255 / 10%);
  border-radius: 10px;
  background: #090b10;
  color: #94a3b8;
  font-size: 12px;
  overflow-x: auto;
}

.saier-lp__sdk-copy {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 12px;
  width: 100%;
  margin-bottom: 22px;
  padding: 8px 8px 8px 14px;
  border: 1px solid var(--saier-glass-border);
  border-radius: 10px;
  background: var(--saier-glass-bg-subtle);
  color: var(--vp-c-text-1);
  font-size: 12.5px;
}

.saier-lp__sdk-copy-code {
  user-select: all;
}

.saier-lp__sdk-copy-btn {
  padding: 4px 10px;
  border: 1px solid var(--saier-glass-border-strong);
  border-radius: 7px;
  background: var(--saier-glass-bg-strong);
  box-shadow: var(--saier-glass-highlight);
  color: var(--vp-c-brand-1);
  font-size: 11.5px;
  font-weight: 600;
  cursor: pointer;
}

.saier-lp__sdk-copy-btn:hover {
  border-color: var(--vp-c-brand-1);
}

.saier-lp__sdk-copy-btn.is-unavailable {
  color: var(--vp-c-text-2);
}

.saier-lp__track-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  margin-top: auto;
}

/* 5. Closing CTA */
.saier-lp__closing {
  padding: 72px 0 88px;
}

.saier-lp__closing-inner {
  padding: 60px 32px 56px;
  border-radius: 26px;
  text-align: center;
}

/* Short spectrum tab: a bookend to the hero bezel's spectrum edge. */
.saier-lp__closing-inner::after {
  position: absolute;
  top: -1px;
  left: 50%;
  width: 96px;
  height: 3px;
  border-radius: 0 0 3px 3px;
  background: var(--saier-brand-spectrum);
  content: '';
  transform: translateX(-50%);
}

.saier-lp__closing-inner h2 {
  margin: 0;
  border: 0;
  padding: 0;
  font-size: clamp(1.6rem, 3.2vw, 2.35rem);
  font-weight: 700;
  line-height: 1.16;
  letter-spacing: -0.024em;
  text-wrap: balance;
}

.saier-lp__closing-inner p {
  max-width: 560px;
  margin: 16px auto 0;
  color: var(--vp-c-text-2);
  font-size: 15.5px;
  line-height: 1.65;
  text-wrap: pretty;
}

.saier-lp__closing-inner .saier-lp__ctas {
  margin-top: 28px;
}

/* Progressive scroll reveal (visible by default for SSR & reduced-motion) */
.saier-reveal.is-reveal-armed {
  opacity: 0;
  transform: translateY(18px);
  transition: opacity 0.55s ease, transform 0.55s cubic-bezier(0.22, 1, 0.36, 1);
}

.saier-reveal.is-reveal-armed.is-visible {
  opacity: 1;
  transform: translateY(0);
}

.saier-lp :is(a, button, [tabindex='0']):focus-visible {
  outline: 2px solid var(--vp-c-brand-1);
  outline-offset: 2px;
}

@media (prefers-reduced-motion: reduce) {
  .saier-reveal.is-reveal-armed,
  .saier-lp__bar-fill,
  .saier-lp__cta,
  .saier-lp__mac-window,
  .saier-lp__spec-cell,
  .saier-lp__card,
  .saier-lp__track-card {
    transition: none !important;
  }
}

@media (max-width: 960px) {
  .saier-lp__spec-grid,
  .saier-lp__tracks-grid {
    grid-template-columns: 1fr 1fr;
  }

  .saier-lp__spec-cell:nth-child(odd) {
    border-left: 0;
  }

  .saier-lp__spec-cell:nth-child(n + 3) {
    border-top: 1px solid var(--saier-glass-border);
  }

  .saier-lp__workflow-strip {
    grid-template-columns: 1fr;
  }

  .saier-lp__card--span7,
  .saier-lp__card--span5,
  .saier-lp__card--span6 {
    grid-column: span 12;
  }
}

@media (max-width: 640px) {
  .saier-lp__hero {
    padding: 52px 0 36px;
  }

  .saier-lp__spec-grid,
  .saier-lp__tracks-grid,
  .saier-lp__mcp-steps {
    grid-template-columns: 1fr;
  }

  .saier-lp__spec-cell + .saier-lp__spec-cell {
    border-top: 1px solid var(--saier-glass-border);
    border-left: 0;
  }

  .saier-lp__closing-inner {
    padding: 44px 20px 40px;
  }

  .saier-lp__card,
  .saier-lp__track-card {
    padding: 20px;
  }

  .saier-lp__theater-bezel {
    margin-top: 28px;
    padding: 6px;
  }

  .saier-lp__theater-skeleton {
    min-height: 320px;
  }
}
</style>

<style>
html.dark .saier-lp .saier-lp__hero-glow {
  background:
    radial-gradient(closest-side at 44% 48%, rgb(96 165 250 / 16%), transparent 72%),
    radial-gradient(closest-side at 62% 40%, rgb(6 182 212 / 12%), transparent 74%);
}

html.dark .saier-lp .saier-lp__ambient-orb--bento {
  background:
    radial-gradient(closest-side at 30% 45%, rgb(96 165 250 / 15%), transparent 70%),
    radial-gradient(closest-side at 72% 55%, rgb(6 182 212 / 12%), transparent 72%);
}

html.dark .saier-lp .saier-lp__ambient-orb--closing {
  background:
    radial-gradient(closest-side at 42% 50%, rgb(96 165 250 / 14%), transparent 72%),
    radial-gradient(closest-side at 65% 45%, rgb(236 72 153 / 10%), transparent 74%);
}

html.dark .saier-lp .saier-lp__mac-canvas-area {
  background-color: #141822;
  background-image: radial-gradient(rgb(255 255 255 / 12%) 1px, transparent 1px);
}

html.dark .saier-lp .saier-lp__mac-nspanel {
  border-color: rgb(255 255 255 / 14%);
  background: rgb(24 28 38 / 78%);
  box-shadow:
    inset 0 1px 0 rgb(255 255 255 / 14%),
    0 14px 28px -8px rgb(0 0 0 / 55%);
}
</style>
