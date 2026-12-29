<script setup lang="ts">
import type { Inspection } from '../preflight'
import { printTemplateTotalWidthMm } from '@saier/print'
import { computed, useTemplateRef } from 'vue'
import { seconds, videoSizes } from '../motion/model'
import { finishes, foils, palettes, useShowcase } from '../showcase/settings'
import { useWorkshop } from '../workshop'

defineProps<{ market: boolean, motion: boolean, report: Inspection }>()
defineEmits<{ inspect: [], edit: [], exportPrint: [] }>()
const ws = useWorkshop()
const studio = useShowcase()
const { styling, poster } = studio
const maskInput = useTemplateRef('maskInput')
const width = computed(() => printTemplateTotalWidthMm({ ...ws.spec, bleed_mm: 0 }))
const thicknesses = computed(() => {
  if (ws.spec.category === 'paper')
    return [0.2, 0.4, 0.8]
  return ws.spec.category === 'book' ? [0.1, 0.15, 0.2] : [2, 3, 5]
})

function pickMask(): void {
  const el = maskInput.value
  if (!el)
    return
  void studio.loadMask(el.files?.[0])
  el.value = ''
}
</script>

<template>
  <div class="showcase-panel">
    <section v-if="!motion" class="properties product-info desktop-only">
      <div>
        <h2>{{ ws.spec.name_zh }}</h2>
        <small>{{ Number(width.toFixed(3)) }} × {{ ws.spec.trim_height_mm }} mm</small>
      </div>
      <button class="icon-button" title="重置工艺和灯光" aria-label="重置工艺和灯光" @click="studio.reset">
        <span class="i-ph-arrow-counter-clockwise" />
      </button>
    </section>
    <section v-if="market || motion" class="properties poster-options">
      <div v-if="motion" class="setting-row">
        <h3>视频版式</h3>
        <small>{{ videoSizes[studio.videoShape].join(' × ') }} · {{ seconds }} 秒</small>
      </div>
      <div v-if="motion" class="segments video-shapes" role="group" aria-label="视频画幅">
        <button :aria-pressed="studio.videoShape === 'portrait'" @click="studio.videoShape = 'portrait'">竖版 3:4</button>
        <button :aria-pressed="studio.videoShape === 'square'" @click="studio.videoShape = 'square'">方图 1:1</button>
        <button :aria-pressed="studio.videoShape === 'story'" @click="studio.videoShape = 'story'">全屏 9:16</button>
      </div>
      <div v-else class="setting-row">
        <h3>展示图</h3>
        <div class="segments" role="group" aria-label="画幅">
          <button :aria-pressed="poster.shape === 'portrait'" @click="poster.shape = 'portrait'">竖版 3:4</button>
          <button :aria-pressed="poster.shape === 'square'" @click="poster.shape = 'square'">方图 1:1</button>
        </div>
      </div>
      <div class="setting-row">
        <span>{{ motion ? '场景' : poster.scene === 'bag' ? '帆布包' : '背卡' }}配色</span>
        <div class="swatches" role="group" :aria-label="motion ? '视频配色' : '展示图配色'">
          <button
            v-for="color in palettes" :key="color.id" :aria-label="color.title"
            :title="color.title" :aria-pressed="poster.palette === color.id"
            :style="{ '--swatch': color.color }" @click="poster.palette = color.id"
          ><span /></button>
        </div>
      </div>
      <div v-if="motion" class="setting-row">
        <span>制品轮廓</span>
        <div class="segments" role="group" aria-label="制品轮廓">
          <button :aria-pressed="studio.cutout" @click="studio.cutout = true">随形</button>
          <button :aria-pressed="!studio.cutout" @click="studio.cutout = false">按模板</button>
        </div>
      </div>
      <label class="setting-row">
        标题
        <span class="number-box">
          <input v-model="poster.title" maxlength="18" type="text" placeholder="作品名称（可留空）" :aria-label="motion ? '视频标题' : '展示图标题'">
        </span>
      </label>
      <label class="setting-row">
        署名
        <span class="number-box">
          <input v-model="poster.author" maxlength="24" type="text" placeholder="如 XX 社团（选填）" :aria-label="motion ? '视频署名' : '展示图署名'">
        </span>
      </label>
      <small v-if="motion">随形适合透明插画。标题和署名与同人摊位共用，均可留空。</small>
      <small v-else>留空不显示署名，填写后按原文展示。</small>
    </section>
    <section class="properties material-options">
      <div class="setting-row">
        <h3>表面工艺</h3>
        <button class="reset" :class="{ 'mobile-only': !motion }" @click="studio.reset">重置工艺和灯光</button>
      </div>
      <div class="samples" role="group" aria-label="表面工艺">
        <button
          v-for="finish in finishes" :key="finish.id" :aria-pressed="styling.finish === finish.id"
          @click="styling.finish = finish.id"
        >
          <span :class="finish.id" />{{ finish.title }}
        </button>
      </div>
      <div class="setting-row">
        <span>烫印</span>
        <div class="segments foils" role="group" aria-label="烫印效果">
          <button
            v-for="foil in foils" :key="foil.id" :aria-pressed="styling.foil === foil.id"
            @click="styling.foil = foil.id"
          >
            <span v-if="foil.id !== 'none'" :class="foil.id" />{{ foil.title }}
          </button>
        </div>
      </div>
      <div v-if="styling.foil !== 'none'" class="mask-editor">
        <input ref="maskInput" hidden type="file" accept="image/png" aria-label="选择烫印图层" @change="pickMask">
        <div class="setting-row">
          <span>{{ studio.mask ? '局部烫印' : '描边与星芒' }}</span>
          <button class="reset" :disabled="!ws.artwork || studio.loadingMask" @click="maskInput?.click()">
            {{ studio.loadingMask ? '正在读取…' : studio.mask ? '更换图层' : '导入烫印图层' }}
          </button>
          <button v-if="studio.mask" class="reset" :disabled="studio.loadingMask" @click="studio.mask = null">移除图层</button>
        </div>
        <small>使用与原图同宽高比的透明 PNG，有图案的地方会烫印。</small>
      </div>
      <div class="setting-row">
        <span>{{ ws.exampleThickness ? '示例厚度' : '制品厚度' }}</span>
        <div class="segments" role="group" aria-label="实物厚度">
          <button
            v-for="depth in thicknesses" :key="depth" :aria-pressed="ws.thickness === depth"
            :aria-label="`${depth} mm`" @click="ws.thickness = depth"
          >{{ depth }}</button>
          <span>{{ thicknesses.includes(ws.thickness) ? '' : ws.thickness }} mm</span>
        </div>
      </div>
      <small>仅作效果展示，不改印刷稿，不生成烫印版。</small>
    </section>
    <section class="properties light-options">
      <h3 class="desktop-only">灯光与视角</h3>
      <label>
        <span class="setting-row">旋转角度 <output>{{ styling.yaw }}°</output></span>
        <input v-model.number="styling.yaw" type="range" min="-48" max="48" aria-label="旋转角度" :style="{ '--progress': (styling.yaw + 48) / 0.96 + '%' }">
      </label>
      <label>
        <span class="setting-row">高光强度 <output>{{ styling.gloss }}%</output></span>
        <input v-model.number="styling.gloss" type="range" min="0" max="100" aria-label="高光强度" :style="{ '--progress': styling.gloss + '%' }">
      </label>
      <div class="toggles">
        <button role="switch" class="setting-row" :aria-checked="styling.shadow" @click="styling.shadow = !styling.shadow">
          投影 <span class="switch" aria-hidden="true" />
        </button>
        <button
          v-if="!motion && ws.spec.punch_hole_mm && !(market && poster.scene === 'bag')" role="switch"
          class="setting-row" :aria-checked="styling.ring" @click="styling.ring = !styling.ring"
        >
          金属扣环 <span class="switch" aria-hidden="true" />
        </button>
      </div>
      <button class="mobile-only reset" @click="studio.reset">重置工艺和灯光</button>
    </section>
    <section class="properties desktop-only">
      <button class="preflight-entry" :class="{ warning: report.count }" aria-haspopup="dialog" @click="$emit('inspect')">
        <span :class="report.count ? 'i-ph-warning-fill' : 'i-ph-check-circle-fill'" />
        <span>
          <strong>印前检查 · {{ report.count ? `${report.count} 项需确认` : '未发现异常' }}</strong>
          <small v-if="motion">{{ Number(width.toFixed(3)) }} × {{ ws.spec.trim_height_mm }} mm</small>
          <small>{{ ws.pixels.join(' × ') }} px · {{ ws.spec.dpi }} DPI</small>
        </span>
        <span class="i-ph-caret-right" />
      </button>
      <button v-if="!motion" class="button primary export-print-cta" @click="$emit('exportPrint')">
        <span class="i-ph-printer" />确认效果，导出送印稿
      </button>
      <button class="edit-link" @click="$emit('edit')"><span class="i-ph-pencil-simple" />返回平面设计</button>
    </section>
  </div>
</template>

<style scoped>
.showcase-panel {
  --row-gap: clamp(9px, 1.45dvh, 16px);
  font-size: 13px;
}
h3 {
  font-size: 14px;
  margin: 0;
  font-weight: 650;
}
small,
output {
  display: block;
  font-size: 12px;
  color: var(--saier-color-text-muted);
}
.properties:not(.desktop-only) {
  display: grid;
  gap: var(--row-gap);
}
.product-info,
.setting-row,
.swatches,
.segments,
.edit-link {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}
.product-info h2 {
  font-size: 17px;
}
.product-info small {
  margin-top: 4px;
  font-size: 13px;
}
.setting-row .number-box {
  flex: 1;
  margin-left: 12px;
}
.number-box input {
  font-size: 13px;
  font-weight: 400;
}
.number-box input:read-only {
  color: var(--saier-color-text-muted);
}
.swatches {
  gap: 5px;
}
.swatches button {
  border-radius: 50%;
  padding: 4px;
}
.swatches span {
  display: block;
  border-radius: 50%;
  width: 24px;
  height: 24px;
  box-shadow: inset 0 1px 2px #45325c21, 0 1px 2px #45325c1a;
  background: var(--swatch);
}
.swatches [aria-pressed="true"] span {
  outline: 2px solid var(--saier-color-selected-text);
  outline-offset: 2px;
}
.edit-link,
.reset {
  font-size: 12px;
  color: var(--saier-color-selected-text);
  min-height: 28px;
}
.edit-link {
  margin: 10px auto 0;
  font-size: 13px;
}
.samples {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 12px;
}
.samples button {
  font-size: 12px;
  color: var(--saier-color-text-muted);
}
.samples span {
  display: block;
  height: clamp(38px, 5.6dvh, 60px);
  border-radius: 11px;
  margin: 1px 0 7px;
  box-shadow: inset 0 0 0 1px #304e7f1f, 0 2px 4px #23355117;
}
.samples [aria-pressed='true'] {
  color: var(--saier-color-selected-text);
  font-weight: 600;
}
.samples [aria-pressed='true'] span {
  outline: 1.5px solid var(--saier-color-selected-text);
  outline-offset: 2px;
}
.gloss {
  background: linear-gradient(127deg, #fbffff 7%, #d7e4ec 17%, white 38% 45%, #adbed1 46%, #f8fbff 78%, #bcccd7);
}
.matte {
  background:
    radial-gradient(#61738859 0.6px, transparent 0.8px) 0 0 / 3px 3px,
    linear-gradient(130deg, #bcc8d4, #e3ebf3 48%, #b0bec9);
}
.holo {
  background: linear-gradient(133deg, #c5c3ff, #c4f9ff, #fff8c8, #ffd2e3, #c2c3ff, #e6ffff);
}
.segments {
  gap: 2px;
  padding: 3px;
  border-radius: 10px;
  color: var(--saier-color-text-muted);
  background: var(--saier-color-track);
}
.segments button {
  min-width: 31px;
  min-height: 28px;
  padding-inline: 7px;
  font-size: 12px;
  border-radius: 7px;
  white-space: nowrap;
}
.segments > span {
  padding-inline: 4px;
  font-size: 12px;
}
.video-shapes button {
  flex: 1;
}
.segments [aria-pressed='true'] {
  background: var(--saier-color-field);
  box-shadow: var(--saier-shadow-control);
  color: var(--saier-color-selected-text);
  font-weight: 600;
}
.foils button {
  display: inline-flex;
  align-items: center;
  justify-content: center;
  gap: 3px;
  padding-inline: 6px;
}
.foils span {
  width: 11px;
  height: 11px;
  border-radius: 50%;
  box-shadow: inset 0 0 0 1px #6e543033;
}
.gold {
  background: linear-gradient(135deg, #ac6816, #ffed96 50%, #b46e0f);
}
.silver {
  background: linear-gradient(135deg, #657687, #f7feff 50%, #7794ab);
}
.rose {
  background: linear-gradient(135deg, #b04453, #ffd2bd 50%, #bc5149);
}
.mask-editor {
  background: var(--saier-color-surface);
  border-radius: 10px;
  padding: 4px 10px 8px;
}
.light-options input {
  display: block;
}
.toggles {
  display: flex;
  gap: 24px;
}
.toggles button {
  min-height: 32px;
  padding-right: 5px;
  font-size: 13px;
}
@media (max-width: 960px) {
  .showcase-panel {
    container: settings / inline-size;
    --row-gap: 7px;
    max-width: 495px;
    margin: auto;
  }
  .showcase-panel .desktop-only,
  [data-panel]:not([data-panel='finish']) .material-options,
  [data-panel]:not([data-panel='light']) .light-options,
  [data-panel]:not([data-panel='poster']) .poster-options {
    display: none;
  }
  .number-box input {
    font-size: 16px;
  }
  .segments button {
    min-height: 32px;
    min-width: 35px;
  }
  .swatches button {
    padding: 7px;
  }
  .toggles button {
    min-height: 38px;
  }
  .light-options {
    grid-template-columns: 1fr auto;
  }
  .light-options label {
    grid-column: span 2;
  }
}
@container settings (max-width: 225px) {
  .segments button {
    padding-inline: 4px;
  }
  .setting-row .number-box {
    min-width: 0;
    margin-left: 0;
  }
}
</style>
