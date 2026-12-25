<script setup lang="ts">
import type { SiteLocale, SiteLocaleOption } from '~/composables/useSiteI18n'

withDefaults(defineProps<{
  compact?: boolean
  currentLocaleLabel: string
  languageLabel: string
  locale: SiteLocale
  localeOptions: readonly SiteLocaleOption[]
}>(), {
  compact: false,
})

const emit = defineEmits<{
  setLocale: [locale: SiteLocale]
}>()

function selectLocale(event: MouseEvent, locale: SiteLocale): void {
  emit('setLocale', locale)
  const details = (event.currentTarget as HTMLElement).closest('details')
  details?.removeAttribute('open')
}
</script>

<template>
  <details class="site-locale-menu" :class="{ 'is-compact': compact }">
    <summary class="site-locale-menu__trigger" :aria-label="languageLabel">
      <span class="site-locale-menu__label">{{ languageLabel }}</span>
      <strong class="site-locale-menu__code">{{ currentLocaleLabel }}</strong>
      <span class="i-ph-caret-down" aria-hidden="true" />
    </summary>
    <div class="site-locale-menu__options" role="menu">
      <button
        v-for="option in localeOptions"
        :key="option.code"
        type="button"
        class="site-locale-menu__option"
        :class="{ 'is-active': option.code === locale }"
        :aria-checked="option.code === locale"
        role="menuitemradio"
        @click="selectLocale($event, option.code)"
      >
        <span class="site-locale-menu__check i-ph-check" aria-hidden="true" />
        <span>{{ option.label }}</span>
      </button>
    </div>
  </details>
</template>

<style scoped>
.site-locale-menu {
  position: relative;
  flex: 0 0 auto;
}

.site-locale-menu__trigger {
  display: inline-flex;
  height: var(--saier-control-size);
  align-items: center;
  gap: 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control);
  background: transparent;
  color: var(--saier-color-text);
  cursor: pointer;
  font-size: var(--saier-font-size-control);
  list-style: none;
  padding-inline: 12px;
}

.site-locale-menu.is-compact .site-locale-menu__trigger {
  height: 32px;
  gap: 6px;
  border-radius: 7px;
  background: var(--saier-color-surface);
  font-size: var(--saier-font-size-caption);
  padding-inline: 9px;
}

.site-locale-menu__trigger::-webkit-details-marker {
  display: none;
}

.site-locale-menu[open] .site-locale-menu__trigger {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-surface-hover);
}

.site-locale-menu__trigger:focus-visible,
.site-locale-menu__option:focus-visible {
  outline: 2px solid var(--saier-color-focus);
  outline-offset: 1px;
}

.site-locale-menu__code {
  font-weight: 650;
}

.site-locale-menu__options {
  position: absolute;
  z-index: var(--saier-z-popover, 80);
  top: calc(100% + 6px);
  right: 0;
  display: grid;
  min-width: 136px;
  gap: 2px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-panel);
  background: var(--saier-color-panel-raised);
  box-shadow: var(--saier-shadow-panel);
  padding: 4px;
}

.site-locale-menu.is-compact .site-locale-menu__options {
  min-width: 128px;
}

.site-locale-menu__option {
  display: grid;
  height: 30px;
  grid-template-columns: 18px minmax(0, 1fr);
  align-items: center;
  gap: 6px;
  border: 0;
  border-radius: 5px;
  background: transparent;
  color: var(--saier-color-text-muted);
  font-size: var(--saier-font-size-control);
  padding: 0 8px;
  text-align: left;
  cursor: pointer;
}

.site-locale-menu__option:hover,
.site-locale-menu__option.is-active {
  background: var(--saier-color-surface-hover);
  color: var(--saier-color-text);
}

.site-locale-menu__check {
  visibility: hidden;
}

.site-locale-menu__option.is-active .site-locale-menu__check {
  visibility: visible;
}

@media (max-width: 640px) {
  .site-locale-menu:not(.is-compact) .site-locale-menu__label {
    display: none;
  }
}

@media (max-width: 420px) {
  .site-locale-menu.is-compact .site-locale-menu__label {
    display: none;
  }
}
</style>
