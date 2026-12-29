<script setup lang="ts">
import type { CheckRow, Inspection } from '../preflight'
import type { Design } from '../workshop'
import { printDeliverySummary } from '@saier/print'
import { computed, onBeforeUnmount, onMounted, useTemplateRef } from 'vue'
import { formats } from '../output'
import PreflightPreview from './PreflightPreview.vue'

const props = defineProps<{
  report: Inspection
  design: Design
  kind: 'print' | 'svg'
}>()
const emit = defineEmits<{
  dismiss: []
  confirm: []
  revise: [row: CheckRow]
  fixBleed: []
}>()
const sheet = useTemplateRef('sheet')
const summary = computed(() => printDeliverySummary(props.design.spec))
const panels = { image: '图片调整', spec: '制品规格', guides: '参考线' }
onMounted(() => sheet.value?.showModal())
onBeforeUnmount(() => sheet.value?.close())
</script>

<template>
  <dialog
    ref="sheet" class="preflight acrylic" aria-labelledby="check-title" aria-describedby="check-desc"
    @click.self="emit('dismiss')" @cancel.prevent="emit('dismiss')"
  >
    <div class="check-layout">
      <header>
        <div>
          <h2 id="check-title">
            印前检查
            <span :class="{ caution: report.count }">{{ report.count ? `${report.count} 项需确认` : '未发现异常' }}</span>
          </h2>
          <p id="check-desc">
            {{ design.spec.name_zh }} · 自动裁切为 {{ summary.totalLabel }}（成品 {{ summary.trimLabel }}）· {{ summary.pixelLabel }} · {{ summary.dpiLabel }}
          </p>
        </div>
        <button class="icon-button" aria-label="关闭印前检查" @click="emit('dismiss')"><span class="i-ph-x" /></button>
      </header>
      <div class="check-body">
        <PreflightPreview :design="design" :automatic="report.automatic" />
        <div class="checks">
          <button
            v-for="row in report.rows" :key="row.name" class="check-row"
            :class="{ caution: row.warning }"
            :title="`${row.warning ? '需确认' : '未发现异常'}，前往${panels[row.panel]}`"
            @click="emit('revise', row)"
          >
            <span :class="row.warning ? 'i-ph-warning-fill' : 'i-ph-check-circle-fill'" aria-hidden="true" />
            <span>
              <strong>{{ row.name }} <b>{{ row.value }}</b></strong>
              <small>{{ row.advice }}</small>
            </span>
            <span class="i-ph-caret-right" />
          </button>
          <div v-if="report.canAutoFixBleed" class="auto-fix-bar">
            <span>原图未铺满出血线？不用放大裁切主体：</span>
            <button type="button" class="button small" @click="emit('fixBleed')">
              <span class="i-ph-magic-wand" />一键开启镜像补出血
            </button>
          </div>
        </div>
      </div>
      <footer>
        <p>
          <strong>{{ formats[kind].label }}</strong>
          <span>{{ kind === 'svg' ? `仅含参考线 · ${summary.totalLabel}` : `已按模板裁切 · ${summary.bleedLabel} · ${summary.totalLabel}` }}</span>
        </p>
        <button class="button" autofocus @click="emit('dismiss')">返回调整</button>
        <button class="button primary" @click="emit('confirm')">
          <span class="i-ph-download-simple" />{{ report.count ? '继续导出' : '确认导出' }}
        </button>
      </footer>
    </div>
  </dialog>
</template>

<style scoped>
.preflight {
  width: min(742px, 95vw - env(safe-area-inset-left) - env(safe-area-inset-right));
  max-height: none;
  overflow: hidden;
}
.check-layout {
  --inset: 22px;
  display: flex;
  flex-direction: column;
  max-height: min(var(--saier-dialog-max-height), 94dvh - env(safe-area-inset-top) - env(safe-area-inset-bottom));
}
header,
footer,
h2 {
  display: flex;
  align-items: center;
  gap: 10px;
}
header,
footer {
  padding: 16px var(--inset);
}
header {
  justify-content: space-between;
  border-bottom: 1px solid var(--saier-color-border);
}
h2 {
  font-size: 19px;
}
h2 span {
  color: var(--saier-color-positive);
  font-size: 13px;
  font-weight: 550;
}
p {
  color: var(--saier-color-text-muted);
  font-size: 13px;
  margin-top: 4px;
}
.check-body {
  display: grid;
  grid-template-columns: minmax(0, 0.71fr) minmax(0, 1fr);
  gap: var(--inset);
  overflow-y: auto;
  overscroll-behavior: contain;
  padding: 14px var(--inset);
}
.check-row {
  display: grid;
  grid-template-columns: auto 1fr auto;
  gap: 9px;
  width: 100%;
  align-items: start;
  text-align: left;
  padding: 12px 8px;
  color: var(--saier-color-positive);
}
.check-row + .check-row {
  border-top: 1px solid var(--saier-color-border);
}
.check-row :first-child[class] {
  margin-top: 2px;
  font-size: 19px;
}
.check-row .i-ph-caret-right {
  align-self: center;
  color: var(--saier-color-text-muted);
  font-size: 15px;
}
.check-row strong {
  display: flex;
  align-items: baseline;
  flex-wrap: wrap;
  gap: 2px 10px;
  color: var(--saier-color-text);
  font-size: 15px;
  font-weight: 600;
}
.check-row b {
  color: var(--saier-color-text-muted);
  font-size: 14px;
  font-weight: 550;
}
.caution,
.caution b {
  color: var(--saier-color-caution);
}
.auto-fix-bar {
  display: flex;
  align-items: center;
  justify-content: space-between;
  flex-wrap: wrap;
  gap: 8px;
  margin-top: 10px;
  padding: 10px 12px;
  border-radius: var(--saier-radius-control);
  background: color-mix(in srgb, var(--saier-color-accent) 9%, transparent);
  color: var(--saier-color-text);
  font-size: 13px;
}
.check-row small {
  display: block;
  margin-top: 4px;
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.55;
  text-wrap: pretty;
}
footer {
  border-top: 1px solid var(--saier-color-border);
}
footer p {
  margin: 0 auto 0 0;
}
footer strong {
  color: var(--saier-color-text);
  margin-right: 8px;
}
footer .button {
  min-height: 40px;
}
@media (max-width: 660px) {
  .check-layout {
    --inset: 14px;
  }
  .check-body {
    display: block;
    padding-block: 10px;
  }
  .check-row {
    padding: 10px 1px;
  }
  header,
  footer {
    padding-block: 12px;
    gap: 6px;
  }
  footer p span {
    display: none;
  }
  footer .button {
    padding-inline: 9px;
  }
}
@media (max-width: 370px) {
  footer .button span {
    display: none;
  }
  footer p {
    font-size: 12px;
  }
}
@media (max-height: 450px) {
  header,
  footer {
    padding-block: 6px;
  }
}
@media (max-height: 520px) and (min-width: 500px) {
  .check-body {
    display: grid;
    grid-template-columns: minmax(0, 0.55fr) minmax(0, 1fr);
    gap: 12px;
    padding: 8px 14px;
  }
  .check-row {
    padding: 7px 4px;
  }
}
</style>
