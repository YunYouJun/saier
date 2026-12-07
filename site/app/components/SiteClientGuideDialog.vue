<script setup lang="ts">
import { computed, nextTick, shallowRef, watch } from 'vue'
import { useAppRelease } from '~/composables/useAppRelease'
import { formatAssetSize } from '~/utils/appReleaseManifest'
import Logos from './Logos.vue'

export interface SiteClientGuideRow {
  feature: string
  native: string
  web: string
}

export interface SiteClientGuideLabels {
  close: string
  continueWeb: string
  downloadCta: string
  eyebrow: string
  nativeColumn: string
  releasesLink?: string
  rows: SiteClientGuideRow[]
  summary: string
  title: string
  webColumn: string
}

const props = defineProps<{
  downloadHref: string
  labels: SiteClientGuideLabels
  open: boolean
  releasesHref?: string
}>()

const emit = defineEmits<{
  close: []
}>()

const closeButton = shallowRef<HTMLButtonElement>()
let returnFocus: HTMLElement | null = null

const { load: loadReleaseManifest, manifest, versionLabel } = useAppRelease({
  repo: 'YunYouJun/saier',
  file: 'studio-latest.json',
})

const releaseSummaryLine = computed(() => {
  const m = manifest.value
  if (!m)
    return ''
  const parts = [versionLabel.value]
  if (m.assets.macosArm64Dmg)
    parts.push(`macOS ${formatAssetSize(m.assets.macosArm64Dmg.size)}`)
  if (m.assets.windowsX64Zip)
    parts.push(`Windows ${formatAssetSize(m.assets.windowsX64Zip.size)}`)
  return parts.join(' · ')
})

watch(
  () => props.open,
  async (open) => {
    if (open) {
      void loadReleaseManifest()
      returnFocus = document.activeElement instanceof HTMLElement
        ? document.activeElement
        : null
      await nextTick()
      closeButton.value?.focus()
      return
    }

    returnFocus?.focus()
    returnFocus = null
  },
  { immediate: true },
)
</script>

<template>
  <div
    v-if="open"
    class="site-client-guide"
    role="dialog"
    aria-modal="true"
    :aria-label="labels.title"
    @click.self="emit('close')"
    @keydown.esc.stop.prevent="emit('close')"
  >
    <section class="site-client-guide__panel">
      <button
        ref="closeButton"
        type="button"
        class="site-client-guide__icon-button"
        :aria-label="labels.close"
        :title="labels.close"
        @click="emit('close')"
      >
        <span class="i-ph-x" aria-hidden="true" />
      </button>

      <header class="site-client-guide__header">
        <Logos class="site-client-guide__logo" :size="44" />
        <div class="site-client-guide__heading">
          <span class="site-client-guide__eyebrow">{{ labels.eyebrow }}</span>
          <h2 class="site-client-guide__title">
            {{ labels.title }}
          </h2>
        </div>
      </header>

      <p class="site-client-guide__summary">
        {{ labels.summary }}
      </p>

      <p v-if="releaseSummaryLine" class="site-client-guide__release-meta">
        {{ releaseSummaryLine }}
      </p>

      <div class="site-client-guide__table-wrap">
        <table class="site-client-guide__table">
          <thead>
            <tr>
              <th scope="col" />
              <th scope="col" class="is-native">
                {{ labels.nativeColumn }}
              </th>
              <th scope="col">
                {{ labels.webColumn }}
              </th>
            </tr>
          </thead>
          <tbody>
            <tr v-for="row in labels.rows" :key="row.feature">
              <th scope="row">
                {{ row.feature }}
              </th>
              <td class="is-native">
                {{ row.native }}
              </td>
              <td>{{ row.web }}</td>
            </tr>
          </tbody>
        </table>
      </div>

      <footer class="site-client-guide__footer">
        <a
          v-if="releasesHref"
          class="site-client-guide__releases"
          :href="releasesHref"
          rel="noopener noreferrer"
          target="_blank"
        >
          {{ labels.releasesLink ?? 'GitHub Releases' }}
        </a>
        <div class="site-client-guide__actions">
          <button
            type="button"
            class="site-client-guide__secondary"
            @click="emit('close')"
          >
            {{ labels.continueWeb }}
          </button>
          <a
            class="site-client-guide__primary"
            :href="downloadHref"
            rel="noopener noreferrer"
            target="_blank"
          >
            <span class="i-ph-download-simple" aria-hidden="true" />
            {{ labels.downloadCta }}
          </a>
        </div>
      </footer>
    </section>
  </div>
</template>

<style scoped>
.site-client-guide {
  --saier-guide-surface: #fffdf9;
  box-sizing: border-box;
  position: absolute;
  z-index: 48;
  inset: 0;
  display: grid;
  place-items: center;
  overflow: auto;
  padding: var(--saier-space-4);
  background: var(--saier-color-scrim);
}

:global(.dark .site-client-guide),
:global([data-saier-theme='dark'] .site-client-guide) {
  --saier-guide-surface: var(--saier-color-panel);
}

.site-client-guide__panel {
  box-sizing: border-box;
  position: relative;
  display: grid;
  width: min(620px, 100%);
  gap: 16px;
  padding: 24px 24px 20px;
  border: 1px solid var(--saier-color-border);
  border-radius: 12px;
  background: var(--saier-guide-surface);
  box-shadow: var(--saier-shadow-dialog);
  color: var(--saier-color-text);
}

.site-client-guide__icon-button {
  position: absolute;
  top: 10px;
  right: 10px;
  display: grid;
  width: 32px;
  height: 32px;
  place-items: center;
  border: 1px solid transparent;
  border-radius: 6px;
  background: transparent;
  color: var(--saier-color-text-muted);
  cursor: pointer;
}

.site-client-guide__icon-button:hover {
  border-color: var(--saier-color-border);
  background: var(--saier-color-surface-hover);
  color: var(--saier-color-text);
}

.site-client-guide__header {
  display: flex;
  align-items: center;
  gap: 12px;
  padding-right: 32px;
}

.site-client-guide__heading {
  display: grid;
  gap: 3px;
}

.site-client-guide__eyebrow {
  color: var(--saier-color-accent);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.02em;
}

.site-client-guide__title {
  margin: 0;
  font-size: 18px;
  font-weight: 650;
}

.site-client-guide__summary {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.6;
}

.site-client-guide__release-meta {
  display: inline-flex;
  align-items: center;
  justify-self: start;
  margin: -6px 0 0;
  padding: 4px 10px;
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
}

.site-client-guide__table-wrap {
  overflow-x: auto;
  border: 1px solid var(--saier-color-border);
  border-radius: 8px;
}

.site-client-guide__table {
  width: 100%;
  border-collapse: collapse;
  font-size: 12px;
  text-align: left;
}

.site-client-guide__table th,
.site-client-guide__table td {
  padding: 9px 11px;
  border-bottom: 1px solid var(--saier-color-border);
  vertical-align: top;
  line-height: 1.45;
}

.site-client-guide__table tr:last-child th,
.site-client-guide__table tr:last-child td {
  border-bottom: none;
}

.site-client-guide__table thead th {
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text-muted);
  font-weight: 600;
}

.site-client-guide__table tbody th {
  width: 120px;
  color: var(--saier-color-text);
  font-weight: 600;
}

.site-client-guide__table .is-native {
  color: var(--saier-color-accent);
  font-weight: 500;
}

.site-client-guide__footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding-top: 4px;
}

.site-client-guide__actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  margin-left: auto;
}

.site-client-guide__releases {
  color: var(--saier-color-text-muted);
  font-size: 12px;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-client-guide__releases:hover {
  color: var(--saier-color-text);
}

.site-client-guide__secondary,
.site-client-guide__primary {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 8px 14px;
  border-radius: 8px;
  font-size: 12.5px;
  font-weight: 550;
  text-decoration: none;
  cursor: pointer;
}

.site-client-guide__secondary {
  border: 1px solid var(--saier-color-border);
  background: transparent;
  color: var(--saier-color-text);
}

.site-client-guide__secondary:hover {
  background: var(--saier-color-surface-hover);
}

.site-client-guide__primary {
  border: 1px solid var(--saier-color-accent);
  background: var(--saier-color-accent);
  color: #fff;
}

.site-client-guide__primary:hover {
  filter: brightness(1.06);
}
</style>
