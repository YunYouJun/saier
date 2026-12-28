<script setup lang="ts">
import type { Action } from './motion/model'
import type { CheckRow } from './preflight'
import type { OutputKind } from './render'
import type { MobilePanel } from './workshop'
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, ref, shallowRef, useId, useTemplateRef, watch } from 'vue'
import logo from './assets/app-icon.png'
import cloud from './assets/motion-cloud.svg'
import AppearancePanel from './components/AppearancePanel.vue'
import Artboard from './components/Artboard.vue'
import ArtworkPanel from './components/ArtworkPanel.vue'
import GuidePanel from './components/GuidePanel.vue'
import PreflightDialog from './components/PreflightDialog.vue'
import ShowcasePanel from './components/ShowcasePanel.vue'
import ShowcaseView from './components/ShowcaseView.vue'
import SizeComparison from './components/SizeComparison.vue'
import SpecPanel from './components/SpecPanel.vue'
import TemplateLibrary from './components/TemplateLibrary.vue'
import { actions, seconds } from './motion/model'
import { downloadDesign, formats, sheetSizeWarning } from './output'
import { inspectDesign } from './preflight'
import { provideShowcase } from './showcase/settings'
import { useAppearance } from './useAppearance'
import { provideWorkshop } from './workshop'

const MockupView = defineAsyncComponent(() => import('./components/MockupView.vue'))
const MotionView = defineAsyncComponent(() => import('./components/MotionView.vue'))
const ws = provideWorkshop()
const studio = provideShowcase(ws)
const showcase = useTemplateRef('showcase')
const focusButton = useTemplateRef('focusButton')
const boothButton = useTemplateRef('boothButton')
const motionButton = useTemplateRef('motionButton')
const player = useTemplateRef('player')
const playerDock = useId()
const sampleButton = useTemplateRef('sampleButton')
const { theme, dark, acrylic, disabledReason } = useAppearance()
const fileInput = useTemplateRef('fileInput')
const appearanceArea = useTemplateRef('appearanceArea')
const appearanceButton = useTemplateRef('appearanceButton')
const comparisonButton = useTemplateRef('comparisonButton')
const exportArea = useTemplateRef('exportArea')
const exportButton = useTemplateRef('exportButton')
const help = useTemplateRef('help')
const mockup = useTemplateRef('mockup')
const inspector = useTemplateRef('inspector')
const menu = shallowRef<'appearance' | 'export' | null>(null)
const review = shallowRef<'print' | 'svg' | null>(null)
const report = computed(() => inspectDesign(ws.design))
const dragging = ref(false)
const mockupReady = ref(false)
// Temporary physical views leave the previous zoom and 3D camera mounted.
type View = 'flat' | 'mockup' | 'compare' | 'sample'
type Tray = 'closed' | 'templates' | 'finish' | 'light' | 'poster'
const overlay = shallowRef<'compare' | 'sample' | null>(null)
const market = ref(false)
// Optional direct links select a demo only. Artwork and captions never enter the URL.
const motion = ref(false)
const action = shallowRef<Action>('peel')
const templateName = computed(() => ws.spec.name_zh.replace(/(\d)(mm|cm)/g, '$1 $2'))
function followDemoLink(): void {
  const demo = actions.find(item => location.hash === `#motion/${item.id}`)
  if (demo)
    action.value = demo.id
  motion.value = !!demo
}
followDemoLink()
watch([motion, action], () => {
  if (location.hash && !location.hash.startsWith('#motion/'))
    return
  const url = new URL(location.href)
  url.hash = motion.value ? `motion/${action.value}` : ''
  if (url.href !== location.href)
    history.replaceState(history.state, '', url)
})
const presenting = computed(() => motion.value || market.value)
const focused = ref(false)
const tray = shallowRef<Tray>('closed')
const view = computed<View>({
  get: () => overlay.value ?? ws.mode,
  set: (next) => {
    market.value = false
    motion.value = false
    if (next === 'compare' || next === 'sample') {
      overlay.value = next
    }
    else {
      overlay.value = null
      ws.mode = next
    }
  },
})
const showing = computed(() => presenting.value || view.value === 'sample')
const panel = computed(() => showing.value ? tray.value : ws.panel)
const scene = computed(() => motion.value ? 'motion' : market.value ? 'market' : dark.value ? 'night' : 'day')
const showcaseTabs: { id: Exclude<Tray, 'closed'>, label: string, icon: string }[] = [
  { id: 'templates', label: '模板', icon: 'i-ph-stack' },
  { id: 'finish', label: '工艺', icon: 'i-ph-sparkle' },
  { id: 'light', label: '灯光', icon: 'i-ph-sun' },
  { id: 'poster', label: '版式', icon: 'i-ph-layout' },
]

function chooseDesk(choice: 'light' | 'dark'): void {
  market.value = false
  motion.value = false
  theme.value = choice
}

function enterBooth(): void {
  motion.value = false
  market.value = true
}

function edit(): void {
  focused.value = false
  view.value = 'flat'
}

function toggleFocus(): void {
  focused.value = !focused.value
  focusButton.value?.focus()
}

function savePoster(): void {
  menu.value = null
  void showcase.value?.save()
}

function saveMotion(): void {
  menu.value = null
  void player.value?.save()
}

const availableFormats = computed<OutputKind[]>(() => {
  const flat: OutputKind[] = ['print', 'trim', 'proof', 'svg']
  return !presenting.value && view.value === 'mockup' && mockupReady.value ? ['mockup', ...flat] : flat
})
const tabs: { id: MobilePanel, label: string, icon: string }[] = [
  { id: 'templates', label: '模板', icon: 'i-ph-stack' },
  { id: 'spec', label: '规格', icon: 'i-ph-sliders-horizontal' },
  { id: 'image', label: '图片', icon: 'i-ph-image' },
  { id: 'guides', label: '参考线', icon: 'i-ph-crosshair' },
]

watch([market, motion, showing], () => {
  tray.value = 'closed'
})
watch([panel, market, motion], () => inspector.value?.scrollTo(0, 0), { flush: 'post' })

function openPicker(): void {
  fileInput.value?.click()
}

function load(file?: File): void {
  if (file && !review.value)
    void ws.openFile(file)
}

function picked(e: Event): void {
  const input = e.target as HTMLInputElement
  load(input.files?.[0])
  input.value = ''
}

function drop(e: DragEvent): void {
  dragging.value = false
  load(e.dataTransfer?.files[0])
}

function paste(e: ClipboardEvent): void {
  if (e.target instanceof HTMLInputElement && e.target.type === 'text')
    return
  if (!help.value?.open)
    load(e.clipboardData?.files[0])
}

function closeMenu(): void {
  const trigger = menu.value === 'appearance' ? appearanceButton : exportButton
  menu.value = null
  trigger.value?.focus()
}

function requestExport(kind: OutputKind, inspect = false): void {
  closeMenu()
  ws.notice = kind === 'print' && !inspect ? sheetSizeWarning(ws.design, kind) : ''
  if (ws.notice)
    return
  if ((kind === 'print' && (inspect || report.value.count)) || (kind === 'svg' && report.value.confirmSvg)) {
    review.value = kind
    return
  }
  void save(kind)
}

async function dismissReview(row?: CheckRow): Promise<void> {
  review.value = null
  if (row) {
    edit()
    ws.panel = row.panel
  }
  await nextTick()
  if (!row) {
    exportButton.value?.focus()
    return
  }
  const section = inspector.value?.querySelector<HTMLElement>(`.${row.panel}-panel`)
  const control = section?.querySelector<HTMLElement>(`[aria-label="${row.field}"]`)
    ?? section?.querySelector<HTMLElement>('input, select, .switch')
  control?.scrollIntoView({ block: 'nearest' })
  control?.focus({ preventScroll: true })
}

async function save(kind: OutputKind): Promise<void> {
  review.value = null
  ws.exporting = true
  ws.notice = ''
  try {
    await downloadDesign(ws.design, kind, () => mockup.value?.capture() ?? null)
  }
  catch (error) {
    ws.notice = error instanceof Error ? error.message : '导出失败，请调整分辨率后重试。'
  }
  finally {
    ws.exporting = false
    await nextTick()
    exportButton.value?.focus()
  }
}

function outside(e: Event): void {
  if (!menu.value)
    return
  const area = menu.value === 'appearance' ? appearanceArea : exportArea
  if (!area.value?.contains(e.target as Node))
    menu.value = null
}

function shortcuts(e: KeyboardEvent): void {
  if (help.value?.open || review.value)
    return
  if (e.key === 'Escape' && menu.value) {
    closeMenu()
    return
  }
  if (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement || e.isComposing)
    return
  if (e.key === 'Escape') {
    if (focused.value) {
      toggleFocus()
    }
    else if (showing.value && tray.value !== 'closed') {
      tray.value = 'closed'
    }
    else if (motion.value) {
      motion.value = false
      motionButton.value?.focus()
    }
    else if (market.value) {
      market.value = false
      boothButton.value?.focus()
    }
    else if (overlay.value) {
      const trigger = overlay.value === 'compare' ? comparisonButton : sampleButton
      overlay.value = null
      trigger.value?.focus()
    }
    return
  }
  if (e.key.toLowerCase() === 'f' && !e.metaKey && !e.ctrlKey && !e.altKey && !e.repeat) {
    toggleFocus()
    return
  }
  if (!(e.metaKey || e.ctrlKey))
    return
  switch (e.key.toLowerCase()) {
    case 'z':
      ws.travel(e.shiftKey)
      break
    case 'y':
      ws.travel(true)
      break
    case 'o':
      openPicker()
      break
    default:
      return
  }
  e.preventDefault()
}

onMounted(() => {
  window.addEventListener('hashchange', followDemoLink)
  document.addEventListener('paste', paste)
  document.addEventListener('pointerdown', outside)
  document.addEventListener('focusin', outside)
  document.addEventListener('keydown', shortcuts)
})
onUnmounted(() => {
  window.removeEventListener('hashchange', followDemoLink)
  document.removeEventListener('paste', paste)
  document.removeEventListener('pointerdown', outside)
  document.removeEventListener('focusin', outside)
  document.removeEventListener('keydown', shortcuts)
})
</script>

<template>
  <div
    class="workshop" :class="{ focused, showing }" :data-scene="scene" :data-panel="panel" :data-theme="dark ? 'dark' : 'light'" :data-acrylic="acrylic"
    @dragover.prevent="dragging = !review" @dragleave.self="dragging = false" @drop.prevent="drop"
  >
    <header class="topbar">
      <h1>
        <img :src="logo" width="36" height="36" alt="">
        制品工坊 <span>Saier</span>
      </h1>
      <nav class="scene-tabs" aria-label="工作场景">
        <button :aria-pressed="scene === 'day'" @click="chooseDesk('light')">
          <span class="i-ph-sun" />雾白工作台
        </button>
        <button :aria-pressed="scene === 'night'" @click="chooseDesk('dark')">
          <span class="i-ph-moon" />夜间灯箱
        </button>
        <button ref="boothButton" :aria-pressed="scene === 'market'" @click="enterBooth">
          <span class="i-ph-storefront" />同人摊位
        </button>
        <button ref="motionButton" :aria-pressed="motion" @click="motion = true">
          <span class="i-ph-hand-tap" />互动试玩
        </button>
      </nav>
      <div class="file-actions">
        <a
          class="button native-app desktop-only"
          href="https://www.yunle.fun/apps/yunmerch"
          target="_blank"
          rel="noopener noreferrer"
          title="查看云造（YunMerch）macOS / iOS / Windows 原生客户端"
        >
          <span class="i-ph-devices" /><span>下载原生版</span>
        </a>
        <div ref="appearanceArea" class="appearance-area">
          <button
            ref="appearanceButton" class="appearance icon-button" title="外观" aria-label="外观"
            :aria-expanded="menu === 'appearance'" @click="menu = menu === 'appearance' ? null : 'appearance'"
          >
            <span class="i-ph-circle-half" /><span class="desktop-only">外观</span>
          </button>
          <AppearancePanel
            v-if="menu === 'appearance'" v-model:theme="theme" v-model:acrylic="acrylic"
            :disabled-reason="disabledReason"
          />
        </div>
        <input ref="fileInput" type="file" hidden accept="image/png,image/jpeg,image/webp" aria-label="选择本地图片" @change="picked">
        <button class="button import" aria-label="导入图片" :disabled="ws.busy" @click="openPicker">
          <span class="i-ph-upload-simple" /><span>导入<span class="desktop-only">图片</span></span>
        </button>
        <div ref="exportArea" class="export-area">
          <button
            ref="exportButton" class="button" :class="{ primary: !presenting }" :disabled="!ws.artwork || ws.busy || ws.exporting"
            :aria-expanded="menu === 'export'" @click="menu = menu === 'export' ? null : 'export'"
          >
            <span class="i-ph-download-simple" />{{ ws.exporting ? '导出中' : motion ? '更多导出' : '导出' }}<span class="i-ph-caret-down" />
          </button>
          <div v-if="menu === 'export'" class="popover export-popover acrylic" aria-label="导出选项" role="group">
            <button
              class="preflight-entry" :class="{ warning: report.count }" aria-haspopup="dialog"
              @click="requestExport('print', true)"
            >
              <span :class="report.count ? 'i-ph-warning-fill' : 'i-ph-check-circle-fill'" />
              <span>
                <strong>印前检查 · {{ report.count ? `${report.count} 项需确认` : '未发现异常' }}</strong>
                <small>{{ report.summary }}</small>
              </span>
              <span class="i-ph-caret-right" />
            </button>
            <button v-if="motion" class="format" :disabled="!player || studio.loadingMask" @click="saveMotion">
              <span class="i-ph-film-strip" />
              <span><strong>动态展示视频</strong><small>完整演示 · {{ seconds }} 秒 · 优先 MP4</small></span>
            </button>
            <button v-else-if="market" class="format" :disabled="studio.loadingMask" @click="savePoster">
              <span class="i-ph-storefront" />
              <span><strong>展示图 PNG</strong><small>当前摊位构图 · {{ studio.size.join(' × ') }} px</small></span>
            </button>
            <button v-for="kind in availableFormats" :key="kind" class="format" @click="requestExport(kind)">
              <span :class="formats[kind].icon" />
              <span><strong>{{ formats[kind].label }}</strong><small>{{ formats[kind].hint }}</small></span>
            </button>
            <label class="export-check">
              <input type="checkbox" :checked="ws.spec.transparent_background" @change="ws.changeSpec({ transparent_background: !ws.spec.transparent_background })">
              保留透明背景
            </label>
          </div>
        </div>
      </div>
    </header>
    <TemplateLibrary @help="help?.showModal()" />
    <main class="stage" :data-view="presenting ? scene : view" :aria-label="motion ? `互动试玩，印刷模板 ${templateName}` : undefined">
      <div class="stage-tools">
        <div v-if="motion" class="motion-heading">
          <h2><img :src="cloud" width="35" height="22" alt=""><span>互动试玩</span></h2>
          <span class="motion-template" :title="templateName">印刷模板 <b>{{ templateName }}</b></span>
        </div>
        <div v-if="!motion || ws.canUndo || ws.canRedo" class="history" :class="{ acrylic: !motion }">
          <button class="icon-button" title="撤销" aria-label="撤销" :disabled="!ws.canUndo" @click="ws.travel(false)">
            <span class="i-ph-arrow-bend-up-left" />
          </button>
          <button class="icon-button" title="重做" aria-label="重做" :disabled="!ws.canRedo" @click="ws.travel(true)">
            <span class="i-ph-arrow-bend-up-right" />
          </button>
        </div>
        <div v-if="!motion && market" class="modes market-modes acrylic" role="group" aria-label="摊位场景">
          <button :aria-pressed="studio.poster.scene === 'card'" @click="studio.poster.scene = 'card'">
            <span class="i-ph-cards" />背卡陈列
          </button>
          <button :aria-pressed="studio.poster.scene === 'bag'" @click="studio.poster.scene = 'bag'">
            <span class="i-ph-handbag" />帆布包
          </button>
        </div>
        <div v-else-if="!motion" class="modes acrylic" role="group" aria-label="预览方式">
          <button aria-label="平面设计" :aria-pressed="view === 'flat'" @click="view = 'flat'">
            <span class="i-ph-image" /><span>平面<span class="mode-detail">设计</span></span>
          </button>
          <button ref="sampleButton" aria-label="实物预览" :aria-pressed="view === 'sample'" @click="view = 'sample'">
            <span class="i-ph-sparkle" /><span>实物<span class="mode-detail">预览</span></span>
          </button>
          <button aria-label="3D 样机" :aria-pressed="view === 'mockup'" @click="view = 'mockup'">
            <span class="i-ph-cube" /><span>3D<span class="mode-detail"> 样机</span></span>
          </button>
          <button ref="comparisonButton" aria-label="尺寸对比" :aria-pressed="view === 'compare'" @click="view = 'compare'">
            <span class="i-ph-ruler" /><span><span class="mode-detail">尺寸</span>对比</span>
          </button>
        </div>
        <button
          ref="focusButton" class="icon-button focus-toggle" :class="{ acrylic: !motion }" :aria-pressed="focused"
          :aria-label="focused ? '退出专注' : '专注'" title="专注视图 (F)" aria-keyshortcuts="F" @click="toggleFocus"
        >
          <span :class="focused ? 'i-ph-corners-in' : 'i-ph-frame-corners'" />
          <span>{{ focused ? '退出' : '专注' }}</span>
        </button>
      </div>
      <div v-show="!presenting && !overlay" class="stage-surface">
        <Artboard v-if="ws.mode === 'flat'" />
        <MockupView v-else ref="mockup" :dark="dark" @ready="mockupReady = $event" />
      </div>
      <SizeComparison v-show="!presenting && view === 'compare'" />
      <MotionView v-if="motion" ref="player" :action="action" :dock="playerDock" @select="action = $event" />
      <ShowcaseView v-else-if="showing" ref="showcase" :market="market" :dark="dark" />
      <div v-if="ws.notice || ws.busy" class="notice acrylic" role="alert">
        {{ ws.busy ? '正在载入图片…' : ws.notice }}
        <button v-if="!ws.busy" class="icon-button" aria-label="关闭提示" @click="ws.notice = ''"><span class="i-ph-x" /></button>
      </div>
    </main>
    <div v-if="motion" :id="playerDock" class="motion-dock" />
    <nav v-if="showing" class="panel-tabs mobile-only showcase-tabs" aria-label="展示面板">
      <button
        v-for="tab in showcaseTabs.slice(0, presenting ? 4 : 3)" :key="tab.id" :aria-pressed="tray === tab.id"
        :aria-expanded="tray === tab.id" @click="tray = tray === tab.id ? 'closed' : tab.id"
      >
        <span :class="tab.icon" />{{ tab.label }}
      </button>
      <button v-if="!presenting" @click="edit"><span class="i-ph-pencil-simple" />编辑</button>
    </nav>
    <nav v-else class="panel-tabs mobile-only" aria-label="编辑面板">
      <button v-for="tab in tabs" :key="tab.id" :aria-pressed="ws.panel === tab.id" @click="ws.panel = tab.id">
        <span :class="tab.icon" />{{ tab.label }}
      </button>
    </nav>
    <aside ref="inspector" class="inspector" aria-label="制品参数">
      <ShowcasePanel v-if="showing" :market="market" :motion="motion" :report="report" @inspect="requestExport('print', true)" @edit="edit" />
      <template v-else>
        <SpecPanel />
        <ArtworkPanel @import="openPicker" />
        <GuidePanel />
      </template>
    </aside>
    <div v-if="dragging" class="drop-target" @dragleave="dragging = false">松开以导入图片</div>
    <PreflightDialog
      v-if="review" :kind="review" :report="report" :design="ws.design"
      @dismiss="dismissReview()" @revise="dismissReview" @confirm="save(review)"
    />
    <dialog ref="help" class="acrylic" aria-labelledby="help-title" @click.self="help?.close()">
      <div class="help-content">
        <div class="section-heading">
          <h2 id="help-title">使用帮助</h2>
          <button class="icon-button" aria-label="关闭帮助" @click="help?.close()"><span class="i-ph-x" /></button>
        </div>
        <h3>选择模板，导入图片</h3>
        <p>支持 PNG、JPG 和 WebP，也可拖放或粘贴。图片只在本机处理。导入会开启新的撤销记录，离开前请导出作品。</p>
        <h3>调整构图</h3>
        <p>单指或鼠标拖动图片，双指缩放图片。选中画布后用方向键微调，按住 Shift 每次移动 10 像素。滚轮和底部倍率只改变视图，按住 Shift 拖动可平移画布。</p>
        <h3>实物预览与同人摊位</h3>
        <p>雾白工作台和夜间灯箱共用同一份稿件。在「实物」里左右拖动查看反光，按 F 专注预览。手机上点下方的工艺、灯光或版式可展开设置，再点一次收起。</p>
        <p>进入「同人摊位」选择背卡或帆布包。选择 6 cm 挂件可查看扣环上包效果。标题和署名均可留空。点击「导出展示图」即可保存完整 PNG。</p>
        <p>在「工艺」中选烫印色，默认沿轮廓描边。导入与原图同宽高比的透明 PNG 可指定局部烫印位置。工艺和光影仅为示意，不会生成生产用的烫印版。</p>
        <h3>互动试玩和视频</h3>
        <p>从任一边向内揭贴纸，沿封条撕开再向下抽袋，拖动票根撕开卡片，或左右摇晃挂件。轻点画面播放或暂停。手动试玩时滑块调节幅度，播放后可拖动滑块定位到某一帧。键盘可用空格、方向键和 Home。音效与触感默认关闭。</p>
        <p>「随形」根据透明度生成轮廓，「按模板」沿用稿件裁切。未编辑的初始示例在随形时使用透明版小云。切换玩法不会改动稿件或增加挂孔。</p>
        <p>在「版式」选择 3:4、1:1 或全屏 9:16。随时点「导出完整视频」都能从头生成 {{ seconds }} 秒的演示，无需先播放。优先保存 MP4，也可自动保存为 WebM。请留在当前页面，完成后可再次保存。浏览器支持时可直接分享并保留开启的音效。</p>
        <h3>检查印刷范围</h3>
        <p>让背景铺满红色出血线，沿青色裁切线预览成品，重要内容放在绿色安全线内。透明图片可生成亚克力刀模参考。样机只供预览，工艺与尺寸请和制作方确认。</p>
        <h3>对比实物大小</h3>
        <p>切换到「尺寸对比」，用一元硬币或银行卡对照去掉出血后的制品。上下拖动查看厚度，或选「侧面」对比边缘。厚度默认为示例值，可改成实测值，不含别针等配件。两者按相同比例缩放，不能直接在屏幕上量取实物尺寸。厚度也用于实物预览和摊位展示，不会写入印刷稿。按 Esc 返回之前的视图。</p>
        <h3>选择导出格式</h3>
        <p>导出菜单会检查原图有效分辨率、出血、安全边距与刀线。点击「印前检查」可查看完整参考线。点击检查项返回编辑，或确认风险后继续导出。透明轮廓由采样估算，请自行核对文字、人脸和工厂要求。</p>
        <p>印刷稿保留出血和完整矩形画面，成品图去除出血。校对图保留当前参考线和遮罩。SVG 只含参考线，样机图可在 3D 模式中导出。</p>
        <h3>云造（YunMerch）原生客户端</h3>
        <p>
          需要保存多个本地工程（<code>.saiermerch</code>）、体验 120Hz 原生渲染与 Apple <code>CoreHaptics</code> 触感、稳定硬件编码导出 6 秒 MP4 视频或使用 AI 指令操作，可前往
          <a href="https://www.yunle.fun/apps/yunmerch" target="_blank" rel="noopener noreferrer">云造（YunMerch）官网下载页</a>
          了解 macOS / iOS / Windows 原生版本。
        </p>
        <h3>示例插画</h3>
        <p>
          <a href="https://github.com/YunYouJun/yun" target="_blank" rel="noopener noreferrer">小云</a>
          由云游君委托 Ai_Floverse 绘制，按
          <a href="https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh" target="_blank" rel="noopener noreferrer">CC BY-NC-SA 4.0</a>
          许可使用。示例展示图和逐帧编码的视频会在文件信息中保留插画来源，自己的图片不会附加示例信息。商用制品请换用已获授权的图片。
        </p>
      </div>
    </dialog>
  </div>
</template>
