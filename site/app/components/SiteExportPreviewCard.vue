<script setup lang="ts">
import PainterIconButton from '@saier/vue/components/PainterIconButton.vue'
import PainterPanelHeader from '@saier/vue/components/PainterPanelHeader.vue'

withDefaults(defineProps<{
  closeLabel: string
  compact?: boolean
  label: string
  src: string
}>(), {
  compact: false,
})

const emit = defineEmits<{
  close: []
}>()
</script>

<template>
  <aside class="site-export-preview" :class="{ 'is-compact': compact }">
    <PainterPanelHeader :title="label">
      <template #actions>
        <PainterIconButton size="sm" :title="closeLabel" icon="i-ph-x" @click="emit('close')" />
      </template>
    </PainterPanelHeader>
    <img class="site-export-preview__image" :src="src" :alt="label">
  </aside>
</template>

<style scoped>
.site-export-preview {
  position: absolute;
  z-index: var(--saier-z-canvas-overlay, 10);
  right: 12px;
  bottom: 12px;
  display: grid;
  width: min(280px, calc(100vw - 24px));
  overflow: hidden;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-panel);
  background: var(--saier-color-panel);
  box-shadow: var(--saier-shadow-panel);
}

.site-export-preview.is-compact {
  z-index: calc(var(--saier-z-sheet, 50) - 5);
  top: 12px;
  right: 10px;
  bottom: auto;
  width: min(172px, calc(100vw - 20px));
  background: var(--saier-color-chrome);
}

.site-export-preview__image {
  display: block;
  width: 100%;
  max-height: 220px;
  object-fit: contain;
  background: var(--saier-color-canvas-paper);
}
</style>
