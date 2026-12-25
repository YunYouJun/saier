<script setup lang="ts">
import type { SitePainterPanelId } from '~/types/painter-app'
import type { SitePainterShellEmits, SitePainterShellProps } from '~/types/painter-shell'
import { computed, shallowRef, watch } from 'vue'
import { CORE_PAINTER_PANEL_ITEMS } from '~/constants/painterShell'
import Logos from './Logos.vue'
import SiteExportPreviewCard from './SiteExportPreviewCard.vue'
import SiteLocaleMenu from './SiteLocaleMenu.vue'

const props = defineProps<SitePainterShellProps>()
const emit = defineEmits<SitePainterShellEmits>()

const activePanelId = shallowRef<SitePainterPanelId>('options')
const sheetOpen = shallowRef(false)

const allPanels = computed(() => [...CORE_PAINTER_PANEL_ITEMS, ...(props.extensionPanels ?? [])])
const mobilePanels = computed(() =>
  allPanels.value.filter(panel => props.availablePanels.includes(panel.id)),
)
const activePanel = computed(() =>
  mobilePanels.value.find(panel => panel.id === activePanelId.value) ?? mobilePanels.value[0],
)

watch(
  mobilePanels,
  (panels) => {
    if (panels.length === 0) {
      sheetOpen.value = false
      return
    }

    if (!panels.some(panel => panel.id === activePanelId.value))
      activePanelId.value = panels[0]!.id
  },
  { immediate: true },
)

watch(() => props.extensionPanels?.map(panel => panel.id) ?? [], (panels, previous) => {
  const added = panels.find(id => !previous?.includes(id))
  if (added)
    openPanel(added)
}, { immediate: true })

function closeSheet(): void {
  sheetOpen.value = false
}

function isPanelAvailable(panelId: SitePainterPanelId): boolean {
  return props.availablePanels.includes(panelId)
}

function openPanel(panelId: SitePainterPanelId): void {
  activePanelId.value = panelId
  sheetOpen.value = true

  if (!props.panelVisibility[panelId])
    emit('setPanelVisible', panelId, true)
}

function panelPaneId(panelId: SitePainterPanelId): string {
  return `site-mobile-painter-panel-pane-${panelId}`
}

function panelTabId(panelId: SitePainterPanelId): string {
  return `site-mobile-painter-panel-tab-${panelId}`
}

function togglePanel(panelId: SitePainterPanelId): void {
  if (sheetOpen.value && activePanelId.value === panelId) {
    closeSheet()
    return
  }

  openPanel(panelId)
}
</script>

<template>
  <div class="site-mobile-painter" :class="{ 'is-activity': workspaceKind === 'activity' }">
    <header class="site-mobile-painter__topbar">
      <div class="site-mobile-painter__brand">
        <Logos class="site-mobile-painter__logo" />
        <div class="site-mobile-painter__brand-copy">
          <h1 class="site-mobile-painter__title">
            {{ appName }}
          </h1>
          <p class="site-mobile-painter__status">
            {{ statusLabel }}
          </p>
        </div>
      </div>

      <div class="site-mobile-painter__actions">
        <div class="site-mobile-painter__account">
          <slot name="account" />
        </div>
        <div class="site-mobile-painter__theme">
          <slot name="theme" />
        </div>
        <SiteLocaleMenu
          compact
          :current-locale-label="currentLocaleLabel"
          :language-label="languageLabel"
          :locale="locale"
          :locale-options="localeOptions"
          @set-locale="emit('setLocale', $event)"
        />
      </div>
    </header>

    <div class="site-mobile-painter__documents">
      <slot name="documents" />
    </div>

    <div class="site-mobile-painter__menu">
      <slot name="menubar" />
    </div>

    <main class="site-mobile-painter__workspace">
      <div class="site-mobile-painter__canvas-host">
        <slot name="canvas" />
      </div>

      <div v-if="loading" class="site-mobile-painter__loading">
        {{ loadingLabel }}
      </div>

      <SiteExportPreviewCard
        v-if="exportPreview"
        compact
        :close-label="closePreviewLabel"
        :label="exportPreviewLabel"
        :src="exportPreview"
        @close="emit('closePreview')"
      />

      <section
        v-if="workspaceKind === 'document' && sheetOpen && activePanel"
        class="site-mobile-painter__sheet"
        :aria-label="panelLabels[activePanel.id]"
      >
        <header class="site-mobile-painter__sheet-header">
          <div class="site-mobile-painter__sheet-tabs" role="tablist">
            <button
              v-for="panel in mobilePanels"
              :id="panelTabId(panel.id)"
              :key="panel.id"
              type="button"
              class="site-mobile-painter__sheet-tab"
              :class="{ 'is-active': activePanel.id === panel.id }"
              :aria-controls="panelPaneId(panel.id)"
              :aria-selected="activePanel.id === panel.id"
              role="tab"
              @click="openPanel(panel.id)"
            >
              <span :class="panel.icon" aria-hidden="true" />
              <span>{{ panelLabels[panel.id] }}</span>
            </button>
          </div>

          <button
            type="button"
            class="site-mobile-painter__sheet-close"
            :title="panelActionLabels.hide"
            @click="closeSheet"
          >
            <span class="i-ph-x" />
          </button>
        </header>

        <div class="site-mobile-painter__sheet-body">
          <template v-for="panel in allPanels" :key="panel.id">
            <div
              v-if="isPanelAvailable(panel.id)"
              v-show="activePanel.id === panel.id"
              :id="panelPaneId(panel.id)"
              class="site-mobile-painter__panel-pane"
              role="tabpanel"
              :aria-labelledby="panelTabId(panel.id)"
            >
              <slot :name="panel.id" />
            </div>
          </template>
        </div>
      </section>
    </main>

    <footer v-if="workspaceKind === 'document'" class="site-mobile-painter__dock">
      <div class="site-mobile-painter__toolbar">
        <slot name="toolbar" />
      </div>

      <nav class="site-mobile-painter__panel-nav" :aria-label="tagline">
        <button
          v-for="panel in mobilePanels"
          :key="panel.id"
          type="button"
          class="site-mobile-painter__panel-button"
          :class="{ 'is-active': sheetOpen && activePanel && activePanel.id === panel.id }"
          :aria-pressed="sheetOpen && activePanel && activePanel.id === panel.id"
          :title="panelLabels[panel.id]"
          @click="togglePanel(panel.id)"
        >
          <span :class="panel.icon" aria-hidden="true" />
          <span>{{ panelLabels[panel.id] }}</span>
        </button>
      </nav>
    </footer>
  </div>
</template>

<style scoped>
.site-mobile-painter {
  display: grid;
  height: 100dvh;
  min-height: 0;
  grid-template-rows: auto auto auto minmax(0, 1fr) auto;
  overflow: hidden;
  background: var(--saier-color-app-background);
  color: var(--saier-color-text);
}

.site-mobile-painter.is-activity {
  grid-template-rows: auto auto auto minmax(0, 1fr);
}

.site-mobile-painter__topbar {
  display: flex;
  min-width: 0;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: calc(env(safe-area-inset-top) + 8px) 10px 8px;
  border-bottom: 1px solid var(--saier-color-border);
  background: var(--saier-color-chrome);
}

.site-mobile-painter__brand {
  display: flex;
  min-width: 0;
  align-items: center;
  gap: 9px;
}

.site-mobile-painter__logo {
  width: 26px;
  height: 26px;
  flex: 0 0 auto;
}

.site-mobile-painter__brand-copy {
  display: grid;
  min-width: 0;
  gap: 1px;
}

.site-mobile-painter__title {
  font-family: var(--saier-font-brand);
  overflow: hidden;
  margin: 0;
  font-size: 14px;
  font-weight: 700;
  line-height: 17px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-mobile-painter__status {
  overflow: hidden;
  max-width: min(58vw, 360px);
  margin: 0;
  color: var(--saier-color-text-subtle);
  font-size: 11px;
  line-height: 14px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-mobile-painter__actions {
  display: flex;
  min-width: 0;
  flex: 0 0 auto;
  align-items: center;
  gap: 6px;
}

.site-mobile-painter__account {
  min-width: 0;
}

.site-mobile-painter__theme {
  display: inline-flex;
  flex: 0 0 auto;
}

.site-mobile-painter__account:empty,
.site-mobile-painter__theme:empty {
  display: none;
}

.site-mobile-painter__documents,
.site-mobile-painter__menu {
  min-width: 0;
  overflow-x: auto;
  border-bottom: 1px solid var(--saier-color-border);
  background: var(--saier-color-panel);
  scrollbar-width: none;
}

.site-mobile-painter__documents {
  padding: 6px 8px;
}

.site-mobile-painter__menu {
  padding: 4px 8px 5px;
}

.site-mobile-painter__documents::-webkit-scrollbar,
.site-mobile-painter__menu::-webkit-scrollbar {
  display: none;
}

.site-mobile-painter__workspace {
  position: relative;
  min-width: 0;
  min-height: 0;
  overflow: hidden;
}

.site-mobile-painter__canvas-host,
.site-mobile-painter__canvas-host :slotted(canvas) {
  display: block;
  width: 100%;
  height: 100%;
}

.site-mobile-painter__canvas-host :slotted(canvas) {
  background: var(--saier-color-workspace);
}

.site-mobile-painter__canvas-host :slotted(.site-stroke-replay-canvas) {
  position: absolute;
  z-index: var(--saier-z-replay, 30);
  inset: 0;
}

.site-mobile-painter__loading {
  position: absolute;
  z-index: calc(var(--saier-z-sheet, 50) - 10);
  inset: 0;
  display: grid;
  place-items: center;
  background: color-mix(in srgb, var(--saier-color-panel) 70%, transparent);
  color: var(--saier-color-text-muted);
  font-size: 13px;
}

.site-mobile-painter__sheet-close {
  display: grid;
  width: 28px;
  height: 28px;
  flex: 0 0 auto;
  place-items: center;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-muted);
  font-size: 15px;
}

.site-mobile-painter__sheet {
  position: absolute;
  z-index: var(--saier-z-sheet, 50);
  right: 8px;
  bottom: 8px;
  left: 8px;
  display: grid;
  max-height: min(62dvh, 520px);
  min-height: 168px;
  grid-template-rows: auto minmax(0, 1fr);
  overflow: hidden;
  border: 1px solid var(--saier-color-border);
  border-radius: 8px;
  background: var(--saier-color-panel-raised);
  box-shadow: var(--saier-shadow-dialog);
}

.site-mobile-painter__sheet-header {
  display: flex;
  min-width: 0;
  align-items: center;
  gap: 8px;
  padding: 8px 8px 6px;
  border-bottom: 1px solid var(--saier-color-border);
}

.site-mobile-painter__sheet-tabs {
  display: flex;
  min-width: 0;
  flex: 1 1 auto;
  align-items: center;
  gap: 5px;
  overflow-x: auto;
  scrollbar-width: none;
}

.site-mobile-painter__sheet-tabs::-webkit-scrollbar {
  display: none;
}

.site-mobile-painter__sheet-tab {
  display: inline-flex;
  height: 30px;
  max-width: 132px;
  flex: 0 0 auto;
  align-items: center;
  gap: 6px;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-muted);
  font-size: 12px;
  padding-inline: 9px;
}

.site-mobile-painter__sheet-tab span:last-child {
  overflow: hidden;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-mobile-painter__sheet-tab.is-active {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
  color: var(--saier-color-text);
}

.site-mobile-painter__sheet-body,
.site-mobile-painter__panel-pane {
  min-width: 0;
  min-height: 0;
}

.site-mobile-painter__sheet-body {
  overflow: hidden;
}

.site-mobile-painter__panel-pane {
  height: 100%;
  overflow: auto;
  padding: 8px;
}

.site-mobile-painter__dock {
  display: grid;
  min-width: 0;
  gap: 6px;
  padding: 6px 8px calc(env(safe-area-inset-bottom) + 8px);
  border-top: 1px solid var(--saier-color-border);
  background: var(--saier-color-chrome);
}

.site-mobile-painter__toolbar {
  min-width: 0;
  overflow-x: auto;
  scrollbar-width: none;
}

.site-mobile-painter__toolbar::-webkit-scrollbar {
  display: none;
}

.site-mobile-painter__toolbar :deep(.site-toolbar) {
  width: max-content;
  max-width: none;
}

.site-mobile-painter__panel-nav {
  display: grid;
  min-width: 0;
  grid-template-columns: repeat(auto-fit, minmax(58px, 1fr));
  gap: 6px;
}

.site-mobile-painter__panel-button {
  display: grid;
  height: 44px;
  min-width: 0;
  place-items: center;
  grid-template-rows: 18px 13px;
  gap: 3px;
  border: 1px solid var(--saier-color-border);
  border-radius: 7px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-muted);
  padding: 5px 4px;
}

.site-mobile-painter__panel-button span:first-child {
  font-size: 18px;
}

.site-mobile-painter__panel-button span:last-child {
  max-width: 100%;
  overflow: hidden;
  font-size: 10px;
  line-height: 12px;
  text-overflow: ellipsis;
  white-space: nowrap;
}

.site-mobile-painter__panel-button.is-active {
  border-color: var(--saier-color-success-border);
  background: var(--saier-color-success-soft);
  color: var(--saier-color-text);
}

@media (max-width: 420px) {
  .site-mobile-painter__status {
    max-width: 42vw;
  }

  .site-mobile-painter__panel-nav {
    grid-template-columns: repeat(auto-fit, minmax(50px, 1fr));
  }

  .site-mobile-painter__panel-button {
    height: 42px;
  }
}
</style>
