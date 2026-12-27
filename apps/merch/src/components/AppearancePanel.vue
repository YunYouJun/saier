<script setup lang="ts">
import type { Theme } from '../useAppearance'

defineProps<{ disabledReason: string }>()
const theme = defineModel<Theme>('theme', { required: true })
const acrylic = defineModel<boolean>('acrylic', { required: true })
const choices = [
  { id: 'system', label: '跟随系统', icon: 'i-ph-desktop' },
  { id: 'light', label: '浅色', icon: 'i-ph-sun' },
  { id: 'dark', label: '深色', icon: 'i-ph-moon' },
] as const
</script>

<template>
  <section class="popover appearance-panel acrylic" aria-labelledby="appearance-title">
    <h2 id="appearance-title">
      界面外观
    </h2>
    <div class="themes" role="group" aria-label="色彩模式">
      <button
        v-for="choice in choices" :key="choice.id"
        :aria-pressed="theme === choice.id" @click="theme = choice.id"
      >
        <span :class="choice.icon" />{{ choice.label }}
        <span v-if="theme === choice.id" class="i-ph-check-bold selected" aria-hidden="true" />
      </button>
    </div>
    <button
      class="material" role="switch" aria-label="亚克力毛玻璃" aria-describedby="material-description"
      :aria-checked="acrylic" :disabled="!!disabledReason" @click="acrylic = !acrylic"
    >
      <span>
        亚克力毛玻璃
        <small id="material-description">{{ disabledReason || '为浮动工具栏和菜单添加磨砂质感' }}</small>
      </span>
      <span class="switch" aria-hidden="true" />
    </button>
  </section>
</template>

<style scoped>
.appearance-panel {
  padding: 16px;
}
.themes {
  display: grid;
  grid-template-columns: repeat(3, 1fr);
  gap: 6px;
  margin: 12px 0;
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
  font-size: 22px;
}
.themes .selected {
  position: absolute;
  top: 6px;
  right: 6px;
  font-size: 12px;
}
.material {
  display: flex;
  width: 100%;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  text-align: left;
  padding: 8px 0 2px;
  font-weight: 550;
}
.material:disabled {
  opacity: 1;
}
.material small {
  display: block;
  margin-top: 3px;
  font-size: var(--saier-font-size-caption);
  font-weight: 400;
  color: var(--saier-color-text-muted);
}
</style>
