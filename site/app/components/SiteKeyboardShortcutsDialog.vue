<script setup lang="ts">
import type { SiteKeyboardShortcutRow } from '~/types/painter-app'
import PainterButton from '@saier/vue/components/PainterButton.vue'
import PainterDialog from '@saier/vue/components/PainterDialog.vue'
import { computed, shallowRef, watch } from 'vue'

interface SiteKeyboardShortcutsDialogLabels {
  title: string
  search: string
  searchPlaceholder: string
  resetDefaults: string
  close: string
  category: string
  command: string
  shortcut: string
  noResults: string
}

const props = defineProps<{
  labels: SiteKeyboardShortcutsDialogLabels
  open: boolean
  rows: readonly SiteKeyboardShortcutRow[]
}>()

const emit = defineEmits<{
  close: []
  resetDefaults: []
}>()

const query = shallowRef('')

const visibleRows = computed(() => {
  const normalizedQuery = query.value.trim().toLowerCase()
  if (!normalizedQuery)
    return props.rows

  return props.rows.filter(row =>
    row.label.toLowerCase().includes(normalizedQuery)
    || row.categoryLabel.toLowerCase().includes(normalizedQuery)
    || row.shortcutLabel.toLowerCase().includes(normalizedQuery),
  )
})

watch(
  () => props.open,
  (open) => {
    if (open)
      query.value = ''
  },
)
</script>

<template>
  <PainterDialog
    :open="open"
    :title="labels.title"
    :close-label="labels.close"
    size="lg"
    :close-on-backdrop="false"
    body-class="site-shortcuts__body"
    @close="emit('close')"
  >
    <div class="site-shortcuts__toolbar">
      <label class="site-shortcuts__search">
        <span class="site-shortcuts__search-label">{{ labels.search }}</span>
        <span class="site-shortcuts__search-box">
          <span class="i-ph-magnifying-glass" />
          <input
            v-model="query"
            class="site-shortcuts__input"
            type="search"
            :placeholder="labels.searchPlaceholder"
            autocomplete="off"
          >
        </span>
      </label>
      <PainterButton icon="i-ph-arrow-counter-clockwise" @click="emit('resetDefaults')">
        {{ labels.resetDefaults }}
      </PainterButton>
    </div>

    <div class="site-shortcuts__table" role="table">
      <div class="site-shortcuts__row site-shortcuts__row--head" role="row">
        <span role="columnheader">{{ labels.category }}</span>
        <span role="columnheader">{{ labels.command }}</span>
        <span role="columnheader">{{ labels.shortcut }}</span>
      </div>
      <div v-if="visibleRows.length === 0" class="site-shortcuts__empty">
        {{ labels.noResults }}
      </div>
      <div
        v-for="row in visibleRows"
        :key="row.id"
        class="site-shortcuts__row"
        role="row"
      >
        <span class="site-shortcuts__category" role="cell">{{ row.categoryLabel }}</span>
        <span class="site-shortcuts__command" role="cell">{{ row.label }}</span>
        <kbd class="site-shortcuts__key" role="cell">{{ row.shortcutLabel }}</kbd>
      </div>
    </div>
  </PainterDialog>
</template>

<style scoped>
:deep(.site-shortcuts__body) {
  display: flex;
  flex-direction: column;
  min-height: 0;
  overflow: hidden;
  padding: 12px;
}

.site-shortcuts__toolbar {
  min-width: 0;
  justify-content: space-between;
  margin-bottom: 12px;
}

.site-shortcuts__search {
  display: grid;
  min-width: 0;
  flex: 1 1 auto;
  gap: 5px;
  color: var(--saier-color-text-muted);
  font-size: 12px;
}

.site-shortcuts__search-box {
  display: flex;
  min-width: 0;
  height: 34px;
  align-items: center;
  gap: 7px;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-subtle);
  padding: 0 9px;
}

.site-shortcuts__input {
  width: 100%;
  min-width: 0;
  border: 0;
  background: transparent;
  color: var(--saier-color-text);
  font-size: 13px;
  outline: none;
}

.site-shortcuts__input::placeholder {
  color: var(--saier-color-text-disabled);
}

.site-shortcuts__search-box:focus-within {
  border-color: var(--saier-color-accent-border);
  box-shadow: 0 0 0 2px var(--saier-color-accent-soft);
}

.site-shortcuts__button {
  display: inline-flex;
  height: 34px;
  flex: 0 0 auto;
  align-items: center;
  gap: 7px;
  font-size: 13px;
  padding: 0 10px;
}

.site-shortcuts__table {
  flex: 1 1 auto;
  min-height: 0;
  overflow: auto;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
}

.site-shortcuts__row {
  display: grid;
  grid-template-columns: minmax(92px, 0.8fr) minmax(160px, 1.4fr) minmax(96px, 0.9fr);
  min-height: 34px;
  align-items: center;
  gap: 12px;
  border-top: 1px solid var(--saier-color-border);
  color: var(--saier-color-text-muted);
  font-size: 13px;
  padding: 7px 10px;
}

.site-shortcuts__row:first-child {
  border-top: 0;
}

.site-shortcuts__row--head {
  position: sticky;
  z-index: 1;
  top: 0;
  min-height: 30px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text-subtle);
  font-size: 11px;
  font-weight: 700;
  text-transform: uppercase;
}

.site-shortcuts__category,
.site-shortcuts__command {
  min-width: 0;
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-shortcuts__command {
  color: var(--saier-color-text);
}

.site-shortcuts__key {
  justify-self: start;
  min-width: 0;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text);
  font-family: inherit;
  font-size: 12px;
  line-height: 1;
  padding: 5px 7px;
}

.site-shortcuts__empty {
  padding: 18px 10px;
  color: var(--saier-color-text-subtle);
  font-size: 13px;
  text-align: center;
}

@media (max-width: 640px) {
  .site-shortcuts__toolbar {
    display: grid;
  }

  .site-shortcuts__button {
    justify-content: center;
  }

  .site-shortcuts__row {
    grid-template-columns: minmax(72px, 0.7fr) minmax(120px, 1.1fr) minmax(72px, 0.8fr);
    gap: 8px;
    padding-inline: 8px;
  }
}
</style>
