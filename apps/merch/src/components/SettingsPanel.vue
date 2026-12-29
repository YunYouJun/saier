<script setup lang="ts">
import type { DefaultBleedFill, ImportFitMode, Theme } from '../useAppearance'
import { ref } from 'vue'

defineProps<{ disabledReason: string, draftStatus: string, hasDraft: boolean, canRestore: boolean }>()
const emit = defineEmits<{ reset: [], clear: [], restore: [] }>()

const confirming = ref(false)
const theme = defineModel<Theme>('theme', { required: true })
const acrylic = defineModel<boolean>('acrylic', { required: true })
const preflightGate = defineModel<boolean>('preflightGate', { required: true })
const importFit = defineModel<ImportFitMode>('importFit', { required: true })
const defaultBleedFill = defineModel<DefaultBleedFill>('defaultBleedFill', { required: true })

const themeChoices = [
  { id: 'system', label: '跟随系统', icon: 'i-ph-desktop' },
  { id: 'light', label: '浅色', icon: 'i-ph-sun' },
  { id: 'dark', label: '深色', icon: 'i-ph-moon' },
] as const

const fitChoices = [
  { id: 'cover', label: '铺满画布' },
  { id: 'contain', label: '完整适应' },
] as const

const bleedChoices = [
  { id: 'none', label: '关闭' },
  { id: 'mirror', label: '镜像' },
  { id: 'edge', label: '边缘' },
] as const
</script>

<template>
  <section class="popover settings-panel acrylic" aria-labelledby="settings-title">
    <h2 id="settings-title">
      设置
    </h2>

    <div class="group">
      <h3>外观</h3>
      <div class="themes" role="group" aria-label="色彩模式">
        <button
          v-for="choice in themeChoices" :key="choice.id"
          :aria-pressed="theme === choice.id" @click="theme = choice.id"
        >
          <span :class="choice.icon" />{{ choice.label }}
          <span v-if="theme === choice.id" class="i-ph-check-bold selected" aria-hidden="true" />
        </button>
      </div>
      <button
        class="toggle-row" role="switch" aria-label="亚克力毛玻璃" aria-describedby="material-description"
        :aria-checked="acrylic" :disabled="!!disabledReason" @click="acrylic = !acrylic"
      >
        <span>
          亚克力毛玻璃
          <small id="material-description">{{ disabledReason || '为浮动工具栏和菜单添加磨砂质感' }}</small>
        </span>
        <span class="switch" aria-hidden="true" />
      </button>
    </div>

    <div class="group">
      <h3>送印与导出</h3>
      <button
        class="toggle-row" role="switch" aria-label="导出印刷稿前检查提醒" aria-describedby="preflight-gate-description"
        :aria-checked="preflightGate" @click="preflightGate = !preflightGate"
      >
        <span>
          导出印刷稿前检查提醒
          <small id="preflight-gate-description">存在分辨率或出血提醒时先弹出印前检查</small>
        </span>
        <span class="switch" aria-hidden="true" />
      </button>

      <div class="segmented-field">
        <span class="field-label">导入默认构图</span>
        <div class="segmented" role="group" aria-label="导入默认构图">
          <button
            v-for="choice in fitChoices" :key="choice.id"
            :aria-pressed="importFit === choice.id" @click="importFit = choice.id"
          >
            {{ choice.label }}
          </button>
        </div>
      </div>

      <div class="segmented-field">
        <span class="field-label">导入默认补出血</span>
        <div class="segmented" role="group" aria-label="导入默认补出血">
          <button
            v-for="choice in bleedChoices" :key="choice.id"
            :aria-pressed="defaultBleedFill === choice.id" @click="defaultBleedFill = choice.id"
          >
            {{ choice.label }}
          </button>
        </div>
      </div>
    </div>

    <div class="group">
      <h3>本机草稿 · {{ draftStatus }}</h3>
      <p>仅保留最近一份设计和原图，导入新图会替换草稿。请另行导出重要作品。</p>
      <button v-if="canRestore && !confirming" class="reset-button" @click="emit('restore')">恢复上次草稿</button>
      <template v-if="hasDraft && confirming">
        <p>删除后当前画面会保留，下次编辑时重新保存。</p>
        <button class="reset-button" @click="confirming = false">取消</button>
        <button class="reset-button" @click="confirming = false; emit('clear')">确认删除</button>
      </template>
      <button v-else-if="hasDraft" class="reset-button" @click="confirming = true">删除本机草稿</button>
    </div>
    <div class="footer">
      <button class="reset-button" type="button" @click="emit('reset')">
        恢复默认设置
      </button>
    </div>
  </section>
</template>

<style scoped>
.settings-panel {
  padding: 16px;
  width: min(332px, 100vw - 36px);
}
.settings-panel h2 {
  font-size: 15px;
  font-weight: 600;
  margin: 0;
}
.group {
  margin-top: 14px;
  padding-top: 12px;
  border-top: 1px solid var(--saier-color-border);
}
.group p {
  font-size: 12px;
  margin-bottom: 8px;
}
.group h3 {
  margin: 0 0 8px;
  font-size: 12px;
  font-weight: 600;
  color: var(--saier-color-text-muted);
}
.themes {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
  margin-bottom: 10px;
}
.themes button {
  position: relative;
  display: grid;
  place-items: center;
  gap: 6px;
  padding: 10px 0;
  font-size: 13px;
  font-weight: 500;
  background: var(--saier-color-surface);
  border: 1px solid var(--saier-color-border);
}
.themes button[aria-pressed='true'] {
  color: var(--saier-color-selected-text);
  border-color: var(--saier-color-accent);
  background: var(--saier-color-active);
  box-shadow: inset 0 0 0 1px var(--saier-color-accent);
}
.themes span {
  font-size: 20px;
}
.themes .selected {
  position: absolute;
  top: 6px;
  right: 6px;
  font-size: 12px;
}
.toggle-row {
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  text-align: left;
  padding: 6px 0;
  font-size: 13px;
  font-weight: 550;
}
.toggle-row:disabled {
  opacity: 1;
}
.toggle-row small {
  display: block;
  margin-top: 2px;
  font-size: var(--saier-font-size-caption);
  font-weight: 400;
  color: var(--saier-color-text-muted);
}
.segmented-field {
  margin-top: 10px;
}
.field-label {
  display: block;
  font-size: 12px;
  font-weight: 550;
  margin-bottom: 6px;
}
.segmented {
  display: grid;
  grid-auto-flow: column;
  grid-auto-columns: 1fr;
  gap: 4px;
  padding: 3px;
  border-radius: 10px;
  background: color-mix(in srgb, var(--saier-color-text) 6%, transparent);
}
.segmented button {
  padding: 5px 8px;
  font-size: 12px;
  font-weight: 500;
  border-radius: 7px;
  color: var(--saier-color-text-muted);
}
.segmented button[aria-pressed='true'] {
  color: var(--saier-color-selected-text);
  background: var(--saier-color-surface);
  box-shadow: 0 1px 2px rgb(0 0 0 / 0.12);
  font-weight: 600;
}
.footer {
  margin-top: 14px;
  padding-top: 10px;
  border-top: 1px solid var(--saier-color-border);
  display: flex;
  justify-content: flex-end;
}
.reset-button {
  padding: 6px 10px;
  font-size: 12px;
  font-weight: 500;
  color: var(--saier-color-text-muted);
  border: 1px solid var(--saier-color-border);
  background: var(--saier-color-surface);
  border-radius: 8px;
}
.reset-button:hover {
  color: var(--saier-color-text);
}
</style>
