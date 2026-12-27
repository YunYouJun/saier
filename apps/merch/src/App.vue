<script setup lang="ts">
import type { CheckRow } from './preflight'
import type { OutputKind } from './render'
import type { MobilePanel } from './workshop'
import { computed, defineAsyncComponent, nextTick, onMounted, onUnmounted, ref, shallowRef, useTemplateRef, watch } from 'vue'
import logo from './assets/brush.svg'
import AppearancePanel from './components/AppearancePanel.vue'
import Artboard from './components/Artboard.vue'
import ArtworkPanel from './components/ArtworkPanel.vue'
import GuidePanel from './components/GuidePanel.vue'
import PreflightDialog from './components/PreflightDialog.vue'
import SizeComparison from './components/SizeComparison.vue'
import SpecPanel from './components/SpecPanel.vue'
import TemplateLibrary from './components/TemplateLibrary.vue'
import { downloadDesign, formats, sheetSizeWarning } from './output'
import { inspectDesign } from './preflight'
import { useAppearance } from './useAppearance'
import { provideWorkshop } from './workshop'

const MockupView = defineAsyncComponent(() => import('./components/MockupView.vue'))
const ws = provideWorkshop()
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
// A temporary comparison keeps the previous camera or canvas position intact.
const comparing = ref(false)
const view = computed<'flat' | 'mockup' | 'compare'>({
  get: () => comparing.value ? 'compare' : ws.mode,
  set: (next) => {
    comparing.value = next === 'compare'
    if (next !== 'compare')
      ws.mode = next
  },
})
const availableFormats = computed<OutputKind[]>(() => {
  const flat: OutputKind[] = ['print', 'trim', 'proof', 'svg']
  return view.value === 'mockup' && mockupReady.value ? ['mockup', ...flat] : flat
})
const tabs: { id: MobilePanel, label: string, icon: string }[] = [
  { id: 'templates', label: '模板', icon: 'i-ph-stack' },
  { id: 'spec', label: '规格', icon: 'i-ph-sliders-horizontal' },
  { id: 'image', label: '图片', icon: 'i-ph-image' },
  { id: 'guides', label: '参考线', icon: 'i-ph-crosshair' },
]

watch(() => ws.panel, () => inspector.value?.scrollTo(0, 0), { flush: 'post' })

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
    view.value = 'flat'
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
  if (e.key === 'Escape' && comparing.value && !(e.target instanceof HTMLInputElement || e.target instanceof HTMLSelectElement)) {
    comparing.value = false
    comparisonButton.value?.focus()
    return
  }
  if (!(e.metaKey || e.ctrlKey) || e.target instanceof HTMLInputElement)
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
  document.addEventListener('paste', paste)
  document.addEventListener('pointerdown', outside)
  document.addEventListener('focusin', outside)
  document.addEventListener('keydown', shortcuts)
})
onUnmounted(() => {
  document.removeEventListener('paste', paste)
  document.removeEventListener('pointerdown', outside)
  document.removeEventListener('focusin', outside)
  document.removeEventListener('keydown', shortcuts)
})
</script>

<template>
  <div
    class="workshop" :data-panel="ws.panel" :data-theme="dark ? 'dark' : 'light'" :data-acrylic="acrylic"
    @dragover.prevent="dragging = !review" @dragleave.self="dragging = false" @drop.prevent="drop"
  >
    <header class="topbar">
      <h1>
        <img :src="logo" width="36" height="36" alt="">
        制品工坊 <span>Saier</span>
      </h1>
      <div class="file-actions">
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
            ref="exportButton" class="button primary" :disabled="!ws.artwork || ws.busy || ws.exporting"
            :aria-expanded="menu === 'export'" @click="menu = menu === 'export' ? null : 'export'"
          >
            <span class="i-ph-download-simple" />{{ ws.exporting ? '导出中' : '导出' }}<span class="i-ph-caret-down" />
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
    <main class="stage" :data-view="view">
      <div class="stage-tools acrylic">
        <div class="history acrylic">
          <button class="icon-button" title="撤销" aria-label="撤销" :disabled="!ws.canUndo" @click="ws.travel(false)">
            <span class="i-ph-arrow-bend-up-left" />
          </button>
          <button class="icon-button" title="重做" aria-label="重做" :disabled="!ws.canRedo" @click="ws.travel(true)">
            <span class="i-ph-arrow-bend-up-right" />
          </button>
        </div>
        <div class="modes" role="group" aria-label="预览方式">
          <button aria-label="平面设计" :aria-pressed="view === 'flat'" @click="view = 'flat'">
            <span class="i-ph-image" /><span>平面<span class="mode-detail">设计</span></span>
          </button>
          <button aria-label="3D 样机" :aria-pressed="view === 'mockup'" @click="view = 'mockup'">
            <span class="i-ph-cube" /><span>3D<span class="mode-detail"> 样机</span></span>
          </button>
          <button ref="comparisonButton" aria-label="尺寸对比" :aria-pressed="comparing" @click="view = 'compare'">
            <span class="i-ph-ruler" /><span><span class="mode-detail">尺寸</span>对比</span>
          </button>
        </div>
      </div>
      <div v-show="!comparing" class="stage-surface">
        <Artboard v-if="ws.mode === 'flat'" />
        <MockupView v-else ref="mockup" :dark="dark" @ready="mockupReady = $event" />
      </div>
      <SizeComparison v-show="comparing" />
      <div v-if="ws.notice || ws.busy" class="notice acrylic" role="alert">
        {{ ws.busy ? '正在载入图片…' : ws.notice }}
        <button v-if="!ws.busy" class="icon-button" aria-label="关闭提示" @click="ws.notice = ''"><span class="i-ph-x" /></button>
      </div>
    </main>
    <nav class="panel-tabs mobile-only" aria-label="编辑面板">
      <button v-for="tab in tabs" :key="tab.id" :aria-pressed="ws.panel === tab.id" @click="ws.panel = tab.id">
        <span :class="tab.icon" />{{ tab.label }}
      </button>
    </nav>
    <aside ref="inspector" class="inspector" aria-label="制品参数">
      <SpecPanel />
      <ArtworkPanel @import="openPicker" />
      <GuidePanel />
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
        <h3>检查印刷范围</h3>
        <p>让背景铺满红色出血线，沿青色裁切线预览成品，重要内容放在绿色安全线内。透明图片可生成亚克力刀模参考。样机只供预览，工艺与尺寸请和制作方确认。</p>
        <h3>对比实物大小</h3>
        <p>切换到「尺寸对比」，用一元硬币或银行卡对照去掉出血后的制品。上下拖动查看厚度，或选「侧面」对比边缘。厚度默认为示例值，可改成实测值，不含别针等配件。两者按相同比例缩放，不能直接在屏幕上量取实物尺寸。参照物和厚度不会导出。按 Esc 返回之前的视图。</p>
        <h3>选择导出格式</h3>
        <p>导出菜单会检查原图有效分辨率、出血、安全边距与刀线。点击「印前检查」可查看完整参考线。点击检查项返回编辑，或确认风险后继续导出。透明轮廓由采样估算，请自行核对文字、人脸和工厂要求。</p>
        <p>印刷稿保留出血和完整矩形画面，成品图去除出血。校对图保留当前参考线和遮罩。SVG 只含参考线，样机图可在 3D 模式中导出。</p>
        <h3>示例插画</h3>
        <p>
          <a href="https://github.com/YunYouJun/yun" target="_blank" rel="noopener noreferrer">小云</a>
          由云游君委托 Ai_Floverse 绘制，按
          <a href="https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh" target="_blank" rel="noopener noreferrer">CC BY-NC-SA 4.0</a>
          许可使用。商用制品请换用已获授权的图片。
        </p>
      </div>
    </dialog>
  </div>
</template>
