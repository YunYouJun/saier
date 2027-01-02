<script setup lang="ts">
import { onBeforeUnmount, onMounted, ref, useTemplateRef, watch } from 'vue'
import { seconds } from '../motion/model'

const props = defineProps<{
  initialTab?: 'walkthrough' | 'docs'
}>()
const emit = defineEmits<{
  close: []
  importArtwork: []
}>()

const dialog = useTemplateRef('dialog')
const tab = ref<'walkthrough' | 'docs'>(props.initialTab ?? 'walkthrough')
const step = ref(0)
const playing = ref(true)
const reduceMotion = typeof matchMedia === 'function' && matchMedia('(prefers-reduced-motion: reduce)').matches

const steps = [
  {
    title: '选模板',
    caption: '先选你要做的制品（吧唧、亚克力、明信片或本子），画布会按真实毫米与出血自动建好。',
  },
  {
    title: '导图调构图',
    caption: '拖入图片并缩放定位；如果原图没画出血，点「自动补出血」就能延展边缘，不用放大裁掉主体。',
  },
  {
    title: '预览确认效果',
    caption: '切到实物预览、3D 样机或同人摊位检查最终裁切、反光和厚度，确认满意再送印。',
  },
  {
    title: '一键保存送印',
    caption: '导出「印刷稿 PNG」或「送印打包 ZIP」，文件自动裁切为准确尺寸并写入 300 DPI，可直接发给印厂。',
  },
] as const

const STEP_MS = 3400
let timer: ReturnType<typeof setInterval> | undefined

function stopTimer(): void {
  if (timer !== undefined) {
    clearInterval(timer)
    timer = undefined
  }
}

function startTimer(): void {
  stopTimer()
  if (!playing.value || tab.value !== 'walkthrough')
    return
  timer = setInterval(() => {
    step.value = (step.value + 1) % steps.length
  }, STEP_MS)
}

function selectStep(index: number): void {
  step.value = (index + steps.length) % steps.length
  if (playing.value)
    startTimer()
}

function togglePlay(): void {
  playing.value = !playing.value
  if (playing.value)
    startTimer()
  else
    stopTimer()
}

watch(tab, (next) => {
  if (next === 'walkthrough' && playing.value)
    startTimer()
  else
    stopTimer()
})

onMounted(() => {
  dialog.value?.showModal()
  if (reduceMotion)
    playing.value = false
  if (playing.value && tab.value === 'walkthrough')
    startTimer()
})

onBeforeUnmount(() => {
  stopTimer()
  dialog.value?.close()
})
</script>

<template>
  <dialog
    ref="dialog"
    class="guide-dialog acrylic"
    aria-labelledby="guide-dialog-title"
    @click.self="emit('close')"
    @cancel.prevent="emit('close')"
  >
    <div class="guide-shell">
      <header class="guide-header">
        <div>
          <h2 id="guide-dialog-title">使用帮助</h2>
        </div>
        <div class="guide-tabs" role="tablist" aria-label="帮助模式">
          <button
            role="tab"
            :aria-selected="tab === 'walkthrough'"
            @click="tab = 'walkthrough'"
          >
            <span class="i-ph-play-circle" />30 秒引导
          </button>
          <button
            role="tab"
            :aria-selected="tab === 'docs'"
            @click="tab = 'docs'"
          >
            <span class="i-ph-book-open" />完整说明
          </button>
        </div>
        <button class="icon-button" aria-label="关闭帮助" @click="emit('close')">
          <span class="i-ph-x" />
        </button>
      </header>

      <div v-if="tab === 'walkthrough'" class="walkthrough-body">
        <div class="guide-stage" :data-step="step" aria-hidden="true">
          <!-- Step 1: Select template -->
          <div v-if="step === 0" class="scene scene-templates">
            <div class="tpl-card tpl-badge is-active">
              <div class="tpl-ring" />
              <span>58 mm 吧唧</span>
            </div>
            <div class="tpl-card tpl-acrylic">
              <div class="tpl-standee" />
              <span>亚克力立牌</span>
            </div>
            <div class="tpl-card tpl-paper">
              <div class="tpl-rect" />
              <span>明信片</span>
            </div>
          </div>

          <!-- Step 2: Import artwork & auto-bleed -->
          <div v-else-if="step === 1" class="scene scene-artwork">
            <div class="bleed-sheet">
              <div class="bleed-glow" />
              <div class="trim-frame" />
              <div class="art-chip">
                <span class="i-ph-image" />
              </div>
              <span class="bleed-tag">镜像补出血</span>
            </div>
          </div>

          <!-- Step 3: Preview finish & 3D confirm -->
          <div v-else-if="step === 2" class="scene scene-preview">
            <div class="badge-mock">
              <div class="badge-art" />
              <div class="badge-sheen" />
            </div>
            <div class="confirm-pill">
              <span class="i-ph-check-circle-fill" />效果确认无误
            </div>
          </div>

          <!-- Step 4: Auto-crop & export print-ready file -->
          <div v-else class="scene scene-export">
            <div class="crop-sheet">
              <div class="crop-inner" />
              <div class="crop-badge">
                <span class="i-ph-printer" />
                <strong>64 × 64 mm · 300 DPI</strong>
              </div>
            </div>
            <div class="zip-chip">
              <span class="i-ph-package" />送印打包 ZIP / 印刷稿 PNG
            </div>
          </div>
        </div>

        <div class="guide-caption">
          <h3>{{ step + 1 }}. {{ steps[step]!.title }}</h3>
          <p>{{ steps[step]!.caption }}</p>
        </div>

        <div class="guide-controls">
          <div class="playback-buttons">
            <button class="icon-button" aria-label="上一步" @click="selectStep(step - 1)">
              <span class="i-ph-caret-left" />
            </button>
            <button class="button small" :aria-label="playing ? '暂停引导' : '播放引导'" @click="togglePlay">
              <span :class="playing ? 'i-ph-pause-fill' : 'i-ph-play-fill'" />
              {{ playing ? '暂停' : '播放' }}
            </button>
            <button class="icon-button" aria-label="下一步" @click="selectStep(step + 1)">
              <span class="i-ph-caret-right" />
            </button>
          </div>
          <div class="step-dots" role="tablist" aria-label="引导步骤">
            <button
              v-for="(item, idx) in steps"
              :key="item.title"
              class="step-dot"
              :class="{ active: step === idx, done: idx < step }"
              :aria-selected="step === idx"
              :aria-label="`第 ${idx + 1} 步：${item.title}`"
              @click="selectStep(idx)"
            >
              <span class="dot-label">{{ idx + 1 }}. {{ item.title }}</span>
              <span class="dot-track">
                <span
                  class="dot-fill"
                  :class="{ animating: step === idx && playing }"
                  :style="{ animationDuration: `${STEP_MS}ms` }"
                />
              </span>
            </button>
          </div>
        </div>
      </div>

      <div v-else class="docs-body help-content">
        <h3>选择模板，导入图片</h3>
        <p>支持 PNG、JPG 和 WebP，也可拖放或粘贴。图片只在本机处理。导入会重置撤销记录并替换本机草稿。重新打开可点「恢复草稿」，也可在设置中删除。重要作品请另行导出。</p>
        <h3>调整构图与自动补出血</h3>
        <p>单指或鼠标拖动图片，双指缩放图片。选中画布后用方向键微调，按住 Shift 每次移动 10 像素。如果原图未预留出血，可在「图片调整」开启「镜像 / 边缘」自动补出血。</p>
        <h3>实物预览与同人摊位</h3>
        <p>雾白工作台和夜间灯箱共用同一份稿件。在「实物」里左右拖动查看反光，按 F 专注预览。进入「同人摊位」可选择背卡或帆布包，导出展示图 PNG。</p>
        <h3>互动试玩和视频</h3>
        <p>可体验揭贴纸、拆包装、撕卡片、摇挂件和摇摇乐。手机点画面右上角的放大按钮进入沉浸试玩。点击「导出完整视频」生成 {{ seconds }} 秒演示，优先保存 MP4。</p>
        <h3>一键送印与更多印厂格式</h3>
        <p>确认效果后导出「印刷稿 PNG」，会自动按模板尺寸（含出血）裁切并写入 DPI，去掉所有参考线和遮罩。也可以一键导出「送印打包 ZIP」（亚克力自动包含白墨参考层、刀模 SVG 和送印说明），或在「更多印厂格式」导出带物理裁切框的 PDF（RGB / CMYK）与分层 PSD（RGB / CMYK）。</p>
        <h3>云打样原生客户端</h3>
        <p>
          需要保存多个本地工程（<code>.saiermerch</code>）、120Hz 原生渲染与 <code>CoreHaptics</code> 触感、硬件编码视频或 AI 指令操作，可前往
          <a href="https://www.yunle.fun/apps/yunmerch" target="_blank" rel="noopener noreferrer">云打样官网下载页</a>
          了解 macOS / iOS / Windows 原生版本。
        </p>
        <h3>示例插画</h3>
        <p>
          <a href="https://github.com/YunYouJun/yun" target="_blank" rel="noopener noreferrer">小云</a>
          由云游君委托 Ai_Floverse 绘制，按
          <a href="https://creativecommons.org/licenses/by-nc-sa/4.0/deed.zh" target="_blank" rel="noopener noreferrer">CC BY-NC-SA 4.0</a>
          许可使用。商用制品请换用已获授权的图片。
        </p>
      </div>

      <footer class="guide-footer">
        <button class="button" @click="emit('close')">先随便看看</button>
        <button class="button primary" @click="emit('importArtwork')">
          <span class="i-ph-upload-simple" />导入我的图片
        </button>
      </footer>
    </div>
  </dialog>
</template>

<style scoped>
.guide-dialog {
  width: min(680px, 95vw - env(safe-area-inset-left) - env(safe-area-inset-right));
  max-height: none;
  overflow: hidden;
}
.guide-shell {
  display: flex;
  flex-direction: column;
  max-height: min(var(--saier-dialog-max-height), 92dvh);
}
.guide-header,
.guide-footer {
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 14px 20px;
}
.guide-header {
  border-bottom: 1px solid var(--saier-color-border);
}
.guide-header h2 {
  font-size: 18px;
}
.guide-tabs {
  margin-left: auto;
  display: flex;
  padding: 3px;
  border-radius: 10px;
  background: var(--saier-color-surface);
  border: 1px solid var(--saier-color-border);
  gap: 2px;
}
.guide-tabs button {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 5px 11px;
  border-radius: 7px;
  font-size: 13px;
  color: var(--saier-color-text-muted);
}
.guide-tabs button[aria-selected='true'] {
  background: var(--saier-color-active);
  color: var(--saier-color-selected-text);
  font-weight: 600;
}
.walkthrough-body {
  padding: 18px 20px 14px;
  overflow-y: auto;
  display: grid;
  gap: 14px;
}
.guide-stage {
  position: relative;
  height: 228px;
  border-radius: 14px;
  background: radial-gradient(circle at 50% 30%, color-mix(in srgb, var(--saier-color-accent) 12%, var(--saier-color-surface)), var(--saier-color-surface));
  border: 1px solid var(--saier-color-border);
  overflow: hidden;
  display: grid;
  place-items: center;
}
.scene {
  width: 100%;
  height: 100%;
  display: flex;
  align-items: center;
  justify-content: center;
  gap: 18px;
  position: relative;
}
.tpl-card {
  width: 112px;
  height: 132px;
  border-radius: 12px;
  background: var(--saier-color-panel);
  border: 1px solid var(--saier-color-border-control);
  display: grid;
  grid-template-rows: 1fr auto;
  place-items: center;
  padding: 14px 8px 10px;
  font-size: 12px;
  font-weight: 550;
  color: var(--saier-color-text);
  box-shadow: 0 8px 20px rgb(var(--saier-color-shade) / 10%);
  animation: card-float 2.4s ease-in-out infinite;
}
.tpl-card.is-active {
  border-color: var(--saier-color-accent);
  background: var(--saier-color-active);
  color: var(--saier-color-selected-text);
  transform: scale(1.08);
}
.tpl-acrylic {
  animation-delay: 0.35s;
}
.tpl-paper {
  animation-delay: 0.7s;
}
.tpl-ring {
  width: 60px;
  height: 60px;
  border-radius: 50%;
  border: 2px dashed #ef4444;
  background: color-mix(in srgb, var(--saier-color-accent) 18%, white);
  box-shadow: inset 0 0 0 6px #ffffff;
}
.tpl-standee {
  width: 48px;
  height: 70px;
  border-radius: 18px 18px 6px 6px;
  border: 2px dashed #ec4899;
  background: color-mix(in srgb, #60a5fa 22%, white);
}
.tpl-rect {
  width: 68px;
  height: 48px;
  border-radius: 5px;
  border: 2px dashed #22d3ee;
  background: color-mix(in srgb, #a78bfa 20%, white);
}
.bleed-sheet {
  position: relative;
  width: 170px;
  height: 170px;
  border-radius: 14px;
  border: 2px dashed #ef4444;
  display: grid;
  place-items: center;
  overflow: hidden;
  background: var(--saier-color-panel);
}
.bleed-glow {
  position: absolute;
  inset: 0;
  background: linear-gradient(135deg, #dbeafe, #fce7f3, #fef3c7);
  opacity: 0;
  animation: bleed-expand 2.6s ease-in-out infinite;
}
.trim-frame {
  position: absolute;
  inset: 16px;
  border-radius: 8px;
  border: 2px solid #22d3ee;
}
.art-chip {
  position: relative;
  width: 108px;
  height: 108px;
  border-radius: 10px;
  background: linear-gradient(135deg, #60a5fa, #f472b6);
  color: white;
  display: grid;
  place-items: center;
  font-size: 40px;
  animation: art-drop 2.2s ease-out infinite;
}
.bleed-tag {
  position: absolute;
  bottom: 8px;
  right: 8px;
  padding: 2px 8px;
  border-radius: 999px;
  background: rgb(15 23 42 / 78%);
  color: white;
  font-size: 11px;
}
.scene-preview {
  flex-direction: column;
  gap: 14px;
}
.badge-mock {
  position: relative;
  width: 128px;
  height: 128px;
  border-radius: 50%;
  overflow: hidden;
  box-shadow: 0 16px 34px rgb(var(--saier-color-shade) / 26%), inset 0 0 0 3px rgb(255 255 255 / 72%);
  animation: badge-tilt 3.2s ease-in-out infinite;
}
.badge-art {
  width: 100%;
  height: 100%;
  background: radial-gradient(circle at 35% 30%, #fde68a, #f9a8d4 52%, #60a5fa 100%);
}
.badge-sheen {
  position: absolute;
  inset: -40% -60%;
  background: linear-gradient(115deg, transparent 35%, rgb(255 255 255 / 65%) 50%, transparent 65%);
  animation: sheen-sweep 2.4s ease-in-out infinite;
}
.confirm-pill {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 12px;
  border-radius: 999px;
  background: color-mix(in srgb, var(--saier-color-positive) 14%, var(--saier-color-panel));
  color: var(--saier-color-positive);
  font-size: 13px;
  font-weight: 600;
}
.scene-export {
  flex-direction: column;
  gap: 14px;
}
.crop-sheet {
  position: relative;
  width: 168px;
  height: 126px;
  border-radius: 12px;
  background: var(--saier-color-panel);
  border: 2px solid var(--saier-color-accent);
  box-shadow: 0 12px 26px rgb(var(--saier-color-shade) / 14%);
  display: grid;
  place-items: center;
  animation: crop-snap 2.4s ease-in-out infinite;
}
.crop-inner {
  position: absolute;
  inset: 10px;
  border-radius: 7px;
  background: linear-gradient(135deg, #bae6fd, #fbcfe8);
  opacity: 0.72;
}
.crop-badge {
  position: relative;
  display: flex;
  flex-direction: column;
  align-items: center;
  gap: 4px;
  color: var(--saier-color-text);
  font-size: 12px;
}
.crop-badge :first-child {
  font-size: 26px;
  color: var(--saier-color-accent);
}
.zip-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 5px 12px;
  border-radius: 999px;
  background: var(--saier-color-active);
  color: var(--saier-color-selected-text);
  font-size: 12px;
  font-weight: 600;
}
.guide-caption {
  text-align: center;
  padding-inline: 12px;
}
.guide-caption h3 {
  font-size: 16px;
  margin: 0 0 4px;
}
.guide-caption p {
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.55;
  text-wrap: pretty;
}
.guide-controls {
  display: grid;
  gap: 10px;
}
.playback-buttons {
  display: flex;
  justify-content: center;
  align-items: center;
  gap: 8px;
}
.step-dots {
  display: grid;
  grid-template-columns: repeat(4, minmax(0, 1fr));
  gap: 8px;
}
.step-dot {
  display: grid;
  gap: 5px;
  text-align: left;
  padding: 4px;
  border-radius: 8px;
  color: var(--saier-color-text-muted);
  font-size: 12px;
}
.step-dot.active {
  color: var(--saier-color-selected-text);
  font-weight: 600;
}
.dot-label {
  white-space: nowrap;
  overflow: hidden;
  text-overflow: ellipsis;
}
.dot-track {
  height: 4px;
  border-radius: 999px;
  background: var(--saier-color-border);
  overflow: hidden;
}
.dot-fill {
  display: block;
  width: 0%;
  height: 100%;
  background: var(--saier-color-accent);
}
.step-dot.done .dot-fill,
.step-dot.active .dot-fill:not(.animating) {
  width: 100%;
}
.dot-fill.animating {
  animation-name: step-progress;
  animation-timing-function: linear;
  animation-fill-mode: forwards;
}
.docs-body {
  overflow-y: auto;
  overscroll-behavior: contain;
}
.guide-footer {
  border-top: 1px solid var(--saier-color-border);
  justify-content: flex-end;
}
@keyframes card-float {
  0%, 100% { transform: translateY(0); }
  50% { transform: translateY(-6px); }
}
@keyframes bleed-expand {
  0%, 20% { opacity: 0.15; transform: scale(0.75); }
  65%, 100% { opacity: 0.95; transform: scale(1); }
}
@keyframes art-drop {
  0% { transform: scale(0.86); }
  45%, 100% { transform: scale(1); }
}
@keyframes badge-tilt {
  0%, 100% { transform: perspective(500px) rotateY(-12deg) rotateX(4deg); }
  50% { transform: perspective(500px) rotateY(12deg) rotateX(-3deg); }
}
@keyframes sheen-sweep {
  0% { transform: translateX(-60%); }
  100% { transform: translateX(60%); }
}
@keyframes crop-snap {
  0%, 100% { transform: scale(1); }
  50% { transform: scale(1.04); }
}
@keyframes step-progress {
  from { width: 0%; }
  to { width: 100%; }
}
@media (max-width: 560px) {
  .guide-header,
  .guide-footer {
    padding: 12px 14px;
  }
  .tpl-card {
    width: 90px;
    height: 112px;
  }
  .step-dots {
    grid-template-columns: repeat(2, minmax(0, 1fr));
  }
}
@media (prefers-reduced-motion: reduce) {
  .tpl-card,
  .bleed-glow,
  .art-chip,
  .badge-mock,
  .badge-sheen,
  .crop-sheet {
    animation: none;
  }
}
</style>
