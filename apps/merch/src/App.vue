<script setup lang="ts">
import type { Action } from './motion/model'
import type { CheckRow } from './preflight'
import type { OutputKind } from './render'
import type { MobilePanel } from './workshop'
import type { PrintMotionHintAction, PrintTemplateSpec } from '@saier/print'
import { printDeliverySummary } from '@saier/print'
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, ref, shallowRef, useId, useTemplateRef, watch } from 'vue'
import logo from './assets/app-icon.png'
import cloud from './assets/motion-cloud.svg'
import Artboard from './components/Artboard.vue'
import ArtworkPanel from './components/ArtworkPanel.vue'
import GuidePanel from './components/GuidePanel.vue'
import HelpGuideDialog from './components/HelpGuideDialog.vue'
import PreflightDialog from './components/PreflightDialog.vue'
import SettingsPanel from './components/SettingsPanel.vue'
import ShowcasePanel from './components/ShowcasePanel.vue'
import ShowcaseView from './components/ShowcaseView.vue'
import SizeComparison from './components/SizeComparison.vue'
import SpecPanel from './components/SpecPanel.vue'
import TemplateLibrary from './components/TemplateLibrary.vue'
import { actions, seconds } from './motion/model'
import { downloadDesign, formats, sheetSizeWarning } from './output'
import { inspectDesign } from './preflight'
import { provideShowcase } from './showcase/settings'
import { usePreferences } from './useAppearance'
import { useDraft } from './useDraft'
import { provideWorkshop } from './workshop'

const MockupView = defineAsyncComponent(() => import('./components/MockupView.vue'))
const MotionView = defineAsyncComponent(() => import('./components/MotionView.vue'))
const ws = provideWorkshop()
const studio = provideShowcase(ws)
const { offer, available, saving, failed, restore, clear } = useDraft(ws, studio)
const draftDismissed = ref(false)
const draftStatus = computed(() => {
  if (failed.value)
    return '未能保存'
  if (saving.value)
    return '正在保存…'
  if (offer.value)
    return '待恢复，示例不会覆盖草稿'
  return available.value ? '已保存在此浏览器' : '编辑后自动保存'
})
const showcase = useTemplateRef('showcase')
const focusButton = useTemplateRef('focusButton')
const boothButton = useTemplateRef('boothButton')
const motionButton = useTemplateRef('motionButton')
const player = useTemplateRef('player')
const playerDock = useId()
const sampleButton = useTemplateRef('sampleButton')
const { theme, dark, acrylic, disabledReason, preflightGate, importFit, defaultBleedFill, resetDefaults: resetPreferences } = usePreferences()
const fileInput = useTemplateRef('fileInput')
const settingsArea = useTemplateRef('settingsArea')
const settingsButton = useTemplateRef('settingsButton')
const comparisonButton = useTemplateRef('comparisonButton')
const exportArea = useTemplateRef('exportArea')
const exportButton = useTemplateRef('exportButton')
const mockup = useTemplateRef('mockup')
const library = useTemplateRef('library')
const inspector = useTemplateRef('inspector')
const menu = shallowRef<'settings' | 'export' | null>(null)
const review = shallowRef<'print' | 'svg' | null>(null)
const helpTab = shallowRef<'walkthrough' | 'docs' | null>(null)
const toast = ref('')
const toastAction = shallowRef<{ label: string, run: () => void } | null>(null)
let toastTimer: ReturnType<typeof setTimeout> | undefined
const report = computed(() => inspectDesign(ws.design))
const delivery = computed(() => printDeliverySummary(ws.spec))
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

function saveMockupVideo(): void {
  menu.value = null
  void mockup.value?.saveVideo()
}

const availableFormats = computed<OutputKind[]>(() => {
  const flat: OutputKind[] = ['print', 'bundle', 'trim', 'proof', 'svg']
  return !presenting.value && view.value === 'mockup' && mockupReady.value ? ['mockup', ...flat] : flat
})
const prepressFormats: OutputKind[] = ['pdf', 'pdf_cmyk', 'psd', 'psd_cmyk']

function formatHint(kind: OutputKind): string {
  const d = delivery.value
  if (kind === 'print')
    return `自动裁切送印 · ${d.bleedLabel} ${d.totalLabel} · ${d.pixelLabel} · ${d.dpiLabel}`
  if (kind === 'bundle')
    return d.isAcrylic ? '含印刷稿、成品图、白墨层、刀线 SVG 与说明' : '含印刷稿、成品图、刀线 SVG 与说明'
  if (kind === 'trim')
    return `去除出血 · ${d.trimLabel} · ${d.trimPixels.join(' × ')} px`
  return formats[kind].hint
}

function showToast(message: string, action?: { label: string, run: () => void }): void {
  toast.value = message
  toastAction.value = action ?? null
  if (toastTimer !== undefined)
    clearTimeout(toastTimer)
  toastTimer = setTimeout(() => {
    toast.value = ''
    toastAction.value = null
    toastTimer = undefined
  }, 5000)
}

function handleTemplateSelected(spec: PrintTemplateSpec): void {
  const w = Math.round(spec.spine_width_mm ? spec.trim_width_mm * 2 + spec.spine_width_mm : spec.trim_width_mm)
  const h = Math.round(spec.trim_height_mm)
  const canCompare = view.value !== 'compare'
  showToast(
    `已切换至 ${spec.name_zh} · ${w}×${h} mm`,
    canCompare
      ? {
          label: '看看实际大小',
          run: () => {
            view.value = 'compare'
          },
        }
      : undefined,
  )
}

function handleMotionHint(hint: PrintMotionHintAction): void {
  market.value = false
  action.value = hint
  motion.value = true
}

function fixBleedInReview(): void {
  ws.edit({ bleedFill: 'mirror' })
}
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
  if (file && !review.value && !ws.busy)
    void ws.openFile(file, { fit: importFit.value, bleedFill: defaultBleedFill.value })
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
  if (e.target instanceof HTMLTextAreaElement || (e.target instanceof HTMLInputElement && ['text', 'search'].includes(e.target.type)))
    return
  if (!helpTab.value)
    load(e.clipboardData?.files[0])
}

function closeMenu(): void {
  const trigger = menu.value === 'settings' ? settingsButton : exportButton
  menu.value = null
  trigger.value?.focus()
}

function requestExport(kind: OutputKind, inspect = false): void {
  closeMenu()
  ws.notice = kind === 'print' && !inspect ? sheetSizeWarning(ws.design, kind) : ''
  if (ws.notice)
    return
  const shouldReviewPrint = kind === 'print' && (inspect || (preflightGate.value && report.value.count))
  if (shouldReviewPrint || (kind === 'svg' && report.value.confirmSvg)) {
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
    const receipt = await downloadDesign(ws.design, kind, () => mockup.value?.capture() ?? null)
    showToast(receipt.message)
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
  const area = menu.value === 'settings' ? settingsArea : exportArea
  if (!area.value?.contains(e.target as Node))
    menu.value = null
}

function openTemplateSearch(): void {
  if (focused.value)
    focused.value = false
  if (showing.value)
    tray.value = 'templates'
  else
    ws.panel = 'templates'
  library.value?.focusSearch()
}

function shortcuts(e: KeyboardEvent): void {
  if (helpTab.value || review.value)
    return
  if (e.key === 'Escape' && menu.value) {
    closeMenu()
    return
  }
  if ((e.metaKey || e.ctrlKey) && e.key.toLowerCase() === 'k' && !e.altKey) {
    e.preventDefault()
    openTemplateSearch()
    return
  }
  const escapeSlider = e.key === 'Escape' && e.target instanceof HTMLInputElement && e.target.type === 'range'
  if (e.isComposing || (!escapeSlider && (e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement || e.target instanceof HTMLTextAreaElement)))
    return
  if (e.key === '/' && !e.metaKey && !e.ctrlKey && !e.altKey && !presenting.value) {
    e.preventDefault()
    openTemplateSearch()
    return
  }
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
    case ',':
      menu.value = menu.value === 'settings' ? null : 'settings'
      break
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
  if (toastTimer !== undefined)
    clearTimeout(toastTimer)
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
        云打样 <span>制品工坊</span>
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
          title="查看云打样 macOS / iOS / Windows 原生客户端"
        >
          <span class="i-ph-devices" /><span>下载原生版</span>
        </a>
        <button
          class="settings-trigger icon-button" title="30 秒动画引导" aria-label="新手引导"
          @click="helpTab = 'walkthrough'"
        >
          <span class="i-ph-play-circle" /><span class="desktop-only">引导</span>
        </button>
        <div ref="settingsArea" class="settings-area">
          <button
            ref="settingsButton" class="settings-trigger icon-button" title="设置 (⌘,)" aria-label="设置"
            :aria-expanded="menu === 'settings'" @click="menu = menu === 'settings' ? null : 'settings'"
          >
            <span class="i-ph-gear" /><span class="desktop-only">设置</span>
          </button>
          <SettingsPanel
            v-if="menu === 'settings'"
            v-model:theme="theme"
            v-model:acrylic="acrylic"
            v-model:preflight-gate="preflightGate"
            v-model:import-fit="importFit"
            v-model:default-bleed-fill="defaultBleedFill"
            :disabled-reason="disabledReason"
            :draft-status="draftStatus"
            :can-restore="offer && !!ws.artwork && !ws.busy"
            @restore="menu = null; restore()"
            :has-draft="available && !saving && !ws.busy"
            @clear="clear"
            @reset="resetPreferences"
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
            <button v-if="!presenting && view === 'mockup' && mockupReady" class="format" :disabled="ws.exporting" @click="saveMockupVideo">
              <span class="i-ph-film-strip" />
              <span><strong>3D 旋转展示视频</strong><small>无缝循环 · 优先 MP4</small></span>
            </button>
            <button v-for="kind in availableFormats" :key="kind" class="format" @click="requestExport(kind)">
              <span :class="formats[kind].icon" />
              <span>
                <span class="format-title"><strong>{{ formats[kind].label }}</strong><span v-if="kind === 'print'" class="format-badge">推荐</span></span>
                <small>{{ formatHint(kind) }}</small>
              </span>
            </button>
            <details class="export-more">
              <summary><span class="i-ph-sliders-horizontal" />更多印厂格式（PDF / PSD / CMYK）</summary>
              <button v-for="kind in prepressFormats" :key="kind" class="format format-sub" @click="requestExport(kind)">
                <span :class="formats[kind].icon" />
                <span><strong>{{ formats[kind].label }}</strong><small>{{ formats[kind].hint }}</small></span>
              </button>
            </details>
            <label class="export-check">
              <input type="checkbox" :checked="ws.spec.transparent_background" @change="ws.changeSpec({ transparent_background: !ws.spec.transparent_background })">
              保留透明背景
            </label>
          </div>
        </div>
      </div>
    </header>
    <TemplateLibrary ref="library" @help="helpTab = 'docs'" @selected="handleTemplateSelected" @motion-hint="handleMotionHint" />
    <main class="stage" :data-view="presenting ? scene : view" :aria-label="motion ? `互动试玩，印刷模板 ${templateName}` : undefined">
      <div class="stage-tools">
        <div v-if="motion" class="motion-heading">
          <h2><img :src="cloud" width="35" height="22" alt=""><span>{{ focused ? actions.find(item => item.id === action)?.label : '互动试玩' }}</span></h2>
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
          <span>{{ focused ? '退出' : motion ? '沉浸' : '专注' }}</span>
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
      <div v-else-if="offer && !draftDismissed && ws.artwork" class="notice acrylic" role="status">
        <span>有一份本机草稿</span>
        <button class="toast-action" @click="restore">恢复草稿</button>
        <button class="icon-button" aria-label="暂不恢复" @click="draftDismissed = true"><span class="i-ph-x" /></button>
      </div>
      <div v-else-if="toast" class="notice toast acrylic" role="status" aria-live="polite">
        <span class="i-ph-check-circle-fill toast-icon" aria-hidden="true" />
        <span>{{ toast }}</span>
        <button
          v-if="toastAction"
          class="toast-action"
          type="button"
          @click="toastAction.run(); toast = ''; toastAction = null"
        >
          {{ toastAction.label }}
        </button>
        <button class="icon-button" aria-label="关闭提示" @click="toast = ''; toastAction = null"><span class="i-ph-x" /></button>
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
      <ShowcasePanel
        v-if="showing" :market="market" :motion="motion" :report="report"
        @inspect="requestExport('print', true)" @edit="edit" @export-print="requestExport('print')"
      />
      <template v-else>
        <SpecPanel @selected="handleTemplateSelected" @motion-hint="handleMotionHint" />
        <ArtworkPanel @import="openPicker" />
        <GuidePanel />
      </template>
    </aside>
    <div v-if="dragging" class="drop-target" @dragleave="dragging = false">松开以导入图片</div>
    <PreflightDialog
      v-if="review" :kind="review" :report="report" :design="ws.design"
      @dismiss="dismissReview()" @revise="dismissReview" @fix-bleed="fixBleedInReview" @confirm="save(review)"
    />
    <HelpGuideDialog
      v-if="helpTab" :initial-tab="helpTab"
      @close="helpTab = null"
      @import-artwork="helpTab = null; openPicker()"
    />
  </div>
</template>
