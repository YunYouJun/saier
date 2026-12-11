<script setup lang="ts">
import { computed, nextTick, shallowRef, watch } from 'vue'
import { useAppRelease } from '~/composables/useAppRelease'
import {
  formatAssetSize,
  listReleaseDownloads,
  SAIER_RELEASE_BASE_URL,
  SAIER_RELEASE_FILE,
  SAIER_RELEASE_REPO,
} from '~/utils/appReleaseManifest'
import Logos from './Logos.vue'

export interface SiteClientGuideRow {
  feature: string
  native: string
  web: string
}

export interface SiteClientGuideLabels {
  blenderBridgeLabel?: string
  checksumsLink?: string
  cliAndAddonsTitle?: string
  close: string
  continueWeb: string
  copiedSha256?: string
  copySha256?: string
  directDownloadsTitle?: string
  downloadCta: string
  downloadPageLink?: string
  eyebrow: string
  firstLaunchTitle?: string
  homepageLink?: string
  linuxCliLabel?: string
  loadingRelease?: string
  macosGatekeeperTip?: string
  macosLabel?: string
  macosSubtitle?: string
  manifestFallbackHint?: string
  nativeColumn: string
  publishedAtLabel?: string
  recommendedTag?: string
  releasesLink?: string
  rows: SiteClientGuideRow[]
  summary: string
  title: string
  versionPrefix?: string
  webColumn: string
  windowsCliLabel?: string
  windowsLabel?: string
  windowsSmartScreenTip?: string
  windowsSubtitle?: string
}

const props = defineProps<{
  downloadHref: string
  downloadPageHref?: string
  fetchImpl?: typeof fetch
  labels: SiteClientGuideLabels
  open: boolean
  releasesHref?: string
}>()

const emit = defineEmits<{
  close: []
}>()

const closeButton = shallowRef<HTMLButtonElement>()
let returnFocus: HTMLElement | null = null

const {
  load: loadReleaseManifest,
  loading: releaseLoading,
  manifest,
  platform,
  recommendedAsset,
  versionLabel,
} = useAppRelease({
  baseUrl: SAIER_RELEASE_BASE_URL,
  repo: SAIER_RELEASE_REPO,
  file: SAIER_RELEASE_FILE,
  fetchImpl: props.fetchImpl,
})

const downloads = computed(() =>
  manifest.value ? listReleaseDownloads(manifest.value) : null,
)

const isZh = computed(() =>
  props.labels.downloadCta.startsWith('前往') || props.labels.downloadCta.startsWith('下载'),
)

const primaryCtaHref = computed(() =>
  recommendedAsset.value?.url ?? props.downloadHref,
)

const primaryCtaLabel = computed(() => {
  const asset = recommendedAsset.value
  if (!asset)
    return props.labels.downloadCta

  const lowerName = asset.name.toLowerCase()
  const platformName = platform === 'macos'
    ? 'macOS'
    : platform === 'windows'
      ? 'Windows'
      : platform === 'linux'
        ? 'Linux'
        : lowerName.includes('macos') || lowerName.endsWith('.dmg')
          ? 'macOS'
          : lowerName.includes('windows')
            ? 'Windows'
            : lowerName.includes('linux')
              ? 'Linux'
              : 'Desktop'
  const ext = asset.name.endsWith('.tar.gz')
    ? '.tar.gz'
    : `.${asset.name.split('.').pop() ?? 'zip'}`
  const verb = isZh.value ? '下载' : 'Download'
  return `${verb} ${platformName} (${ext} · ${formatAssetSize(asset.size)})`
})

const desktopCards = computed(() => {
  if (!downloads.value)
    return []

  return downloads.value.desktop.map((entry) => {
    const isMac = entry.platform === 'macos'
    const isMacSdlAlt = entry.key === 'macosSdlArm64'
    const macTitle = isMacSdlAlt
      ? (isZh.value ? 'macOS 跨平台壳 (SDL3 / egui)' : 'macOS Cross-Platform (SDL3 / egui)')
      : entry.shell === 'native'
        ? (isZh.value ? 'macOS 原生旗舰版 (macOS 15+)' : 'macOS Native Flagship (macOS 15+)')
        : (props.labels.macosLabel ?? 'macOS (Apple Silicon)')
    const macSubtitle = entry.shell === 'native'
      ? (isZh.value ? '旗舰原生 Saier.app（SwiftUI + Metal · macOS 15+）' : 'Flagship native Saier.app (SwiftUI + Metal · macOS 15+)')
      : (props.labels.macosSubtitle ?? 'Self-contained Saier.app (Rust + wgpu Metal + bundled SDL3)')
    return {
      ...entry,
      title: isMac
        ? macTitle
        : (props.labels.windowsLabel ?? 'Windows (x86_64)'),
      subtitle: isMac
        ? macSubtitle
        : (props.labels.windowsSubtitle ?? 'Portable desktop archive (saier-studio.exe + SDL3.dll)'),
      icon: isMac ? 'i-ph-apple-logo' : 'i-ph-windows-logo',
      recommended: entry.platform === platform && !isMacSdlAlt,
    }
  })
})

const extraLinks = computed(() => {
  if (!downloads.value)
    return []

  return downloads.value.extras.map((entry) => {
    let label = entry.asset.name
    if (entry.key === 'macosSdlArm64')
      label = isZh.value ? `macOS SDL3 / egui (${entry.format})` : `macOS SDL3 / egui (${entry.format})`
    else if (entry.key === 'macosSdlArm64Zip')
      label = isZh.value ? 'macOS SDL3 / egui (ZIP)' : 'macOS SDL3 / egui (ZIP)'
    else if (entry.key === 'linuxX64Cli')
      label = props.labels.linuxCliLabel ?? 'Linux x64 CLI / MCP'
    else if (entry.key === 'windowsX64Cli')
      label = props.labels.windowsCliLabel ?? 'Windows x64 CLI / MCP'
    else if (entry.key === 'blenderExtension')
      label = props.labels.blenderBridgeLabel ?? 'Blender 5.2 Bridge'

    return {
      ...entry,
      label,
    }
  })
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
      <header class="site-client-guide__header">
        <Logos class="site-client-guide__logo" :size="44" />
        <div class="site-client-guide__heading">
          <span class="site-client-guide__eyebrow">{{ labels.eyebrow }}</span>
          <h2 class="site-client-guide__title">
            {{ labels.title }}
          </h2>
        </div>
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
      </header>

      <div class="site-client-guide__body">
        <p class="site-client-guide__summary">
          {{ labels.summary }}
        </p>

        <section class="site-client-guide__downloads" :aria-label="labels.directDownloadsTitle ?? 'Direct Native Downloads'">
          <div class="site-client-guide__downloads-head">
            <h3 class="site-client-guide__section-title">
              {{ labels.directDownloadsTitle ?? 'Direct Native Downloads' }}
            </h3>
            <div v-if="manifest" class="site-client-guide__meta-links">
              <span class="site-client-guide__release-badge">
                {{ versionLabel }}
              </span>
              <a
                class="site-client-guide__meta-link"
                :href="manifest.checksumsUrl"
                rel="noopener noreferrer"
                target="_blank"
              >
                {{ labels.checksumsLink ?? 'SHA256SUMS.txt' }}
              </a>
            </div>
          </div>

          <p v-if="releaseLoading && !manifest" class="site-client-guide__status-note">
            {{ labels.loadingRelease ?? 'Fetching latest release manifest…' }}
          </p>

          <div v-else-if="manifest && desktopCards.length > 0" class="site-client-guide__cards">
            <div
              v-for="card in desktopCards"
              :key="card.key"
              class="site-client-guide__card"
              :class="{ 'is-recommended': card.recommended }"
            >
              <div class="site-client-guide__card-top">
                <span class="site-client-guide__card-platform">
                  <span :class="card.icon" aria-hidden="true" />
                  <span>{{ card.title }}</span>
                </span>
                <span v-if="card.recommended" class="site-client-guide__badge">
                  {{ labels.recommendedTag ?? 'Recommended' }}
                </span>
              </div>
              <p class="site-client-guide__card-sub">
                {{ card.subtitle }}
              </p>
              <div class="site-client-guide__card-actions">
                <a
                  class="site-client-guide__asset-link"
                  :href="card.asset.url"
                  rel="noopener noreferrer"
                  target="_blank"
                >
                  <span class="i-ph-download-simple" aria-hidden="true" />
                  <span>{{ card.format }} · {{ formatAssetSize(card.asset.size) }}</span>
                </a>
                <a
                  v-if="card.secondaryAsset"
                  class="site-client-guide__asset-alt"
                  :href="card.secondaryAsset.url"
                  rel="noopener noreferrer"
                  target="_blank"
                >
                  .zip ({{ formatAssetSize(card.secondaryAsset.size) }})
                </a>
              </div>
            </div>
          </div>

          <p v-else class="site-client-guide__status-note">
            {{ labels.manifestFallbackHint ?? 'Could not load the live release manifest right now. Use the links below to download.' }}
          </p>

          <div v-if="extraLinks.length > 0" class="site-client-guide__extras">
            <span class="site-client-guide__extras-label">
              {{ labels.cliAndAddonsTitle ?? 'CLI / MCP & Blender' }}
            </span>
            <div class="site-client-guide__extras-list">
              <a
                v-for="extra in extraLinks"
                :key="extra.key"
                class="site-client-guide__extra-chip"
                :href="extra.asset.url"
                rel="noopener noreferrer"
                target="_blank"
              >
                <span>{{ extra.label }}</span>
                <span class="site-client-guide__extra-size">{{ formatAssetSize(extra.asset.size) }}</span>
              </a>
            </div>
          </div>

          <details v-if="labels.macosGatekeeperTip || labels.windowsSmartScreenTip" class="site-client-guide__tips">
            <summary>{{ labels.firstLaunchTitle ?? 'First-launch note (Unsigned MVP build)' }}</summary>
            <ul>
              <li v-if="labels.macosGatekeeperTip">
                {{ labels.macosGatekeeperTip }}
              </li>
              <li v-if="labels.windowsSmartScreenTip">
                {{ labels.windowsSmartScreenTip }}
              </li>
            </ul>
          </details>
        </section>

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
      </div>

      <footer class="site-client-guide__footer">
        <div class="site-client-guide__links">
          <a
            v-if="downloadPageHref"
            class="site-client-guide__releases"
            :href="downloadPageHref"
          >
            {{ labels.downloadPageLink ?? 'All Platforms' }}
          </a>
          <a
            class="site-client-guide__releases"
            :href="downloadHref"
            rel="noopener noreferrer"
            target="_blank"
          >
            {{ labels.homepageLink ?? 'Homepage' }}
          </a>
          <a
            v-if="releasesHref"
            class="site-client-guide__releases"
            :href="manifest?.releaseUrl ?? releasesHref"
            rel="noopener noreferrer"
            target="_blank"
          >
            {{ labels.releasesLink ?? 'GitHub Releases' }}
          </a>
        </div>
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
            :href="primaryCtaHref"
            rel="noopener noreferrer"
            target="_blank"
          >
            <span class="i-ph-download-simple" aria-hidden="true" />
            {{ primaryCtaLabel }}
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
  grid-template-rows: auto minmax(0, 1fr) auto;
  width: min(680px, 100%);
  max-height: min(680px, calc(100dvh - 32px));
  overflow: hidden;
  border: 1px solid var(--saier-color-border);
  border-radius: 12px;
  background: var(--saier-guide-surface);
  box-shadow: var(--saier-shadow-dialog);
  color: var(--saier-color-text);
}

.site-client-guide__header {
  position: relative;
  display: flex;
  align-items: center;
  gap: 12px;
  padding: 20px 52px 14px 24px;
  border-bottom: 1px solid var(--saier-color-border);
}

.site-client-guide__icon-button {
  position: absolute;
  top: 12px;
  right: 12px;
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

.site-client-guide__heading {
  display: grid;
  gap: 3px;
}

.site-client-guide__eyebrow {
  color: var(--saier-color-accent-text);
  font-size: 11px;
  font-weight: 600;
  letter-spacing: 0.02em;
}

.site-client-guide__title {
  margin: 0;
  font-size: 18px;
  font-weight: 650;
}

.site-client-guide__body {
  display: grid;
  gap: 14px;
  min-height: 0;
  overflow-y: auto;
  padding: 16px 24px;
  align-content: start;
}

.site-client-guide__summary {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.6;
}

.site-client-guide__downloads {
  display: grid;
  gap: 10px;
  padding: 12px 14px;
  border: 1px solid var(--saier-color-border);
  border-radius: 10px;
  background: var(--saier-color-panel-raised);
}

.site-client-guide__downloads-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.site-client-guide__section-title {
  margin: 0;
  font-size: 12.5px;
  font-weight: 650;
}

.site-client-guide__meta-links {
  display: inline-flex;
  align-items: center;
  gap: 10px;
}

.site-client-guide__release-badge {
  display: inline-flex;
  align-items: center;
  padding: 2px 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: var(--saier-color-surface);
  color: var(--saier-color-text-muted);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.site-client-guide__meta-link {
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-client-guide__meta-link:hover {
  color: var(--saier-color-text);
}

.site-client-guide__status-note {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 12px;
  line-height: 1.5;
}

.site-client-guide__cards {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 10px;
}

.site-client-guide__card {
  display: grid;
  gap: 6px;
  padding: 10px 12px;
  border: 1px solid var(--saier-color-border);
  border-radius: 8px;
  background: var(--saier-guide-surface);
}

.site-client-guide__card.is-recommended {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
}

.site-client-guide__card-top {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 6px;
}

.site-client-guide__card-platform {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  font-size: 12.5px;
  font-weight: 650;
}

.site-client-guide__badge {
  padding: 1px 6px;
  border: 1px solid var(--saier-color-accent-border);
  border-radius: 999px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-accent-text);
  font-size: 10.5px;
  font-weight: 600;
  white-space: nowrap;
}

.site-client-guide__card-sub {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
  line-height: 1.4;
}

.site-client-guide__card-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  margin-top: 2px;
}

.site-client-guide__asset-link {
  display: inline-flex;
  align-items: center;
  gap: 5px;
  padding: 5px 10px;
  border: 1px solid var(--saier-color-accent-border);
  border-radius: 6px;
  background: var(--saier-color-accent);
  color: var(--saier-color-on-accent);
  font-size: 11.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  text-decoration: none;
}

.site-client-guide__asset-link:hover {
  background: var(--saier-color-accent-hover);
}

.site-client-guide__asset-alt {
  color: var(--saier-color-accent-text);
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-client-guide__extras {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  padding-top: 4px;
  border-top: 1px solid var(--saier-color-border);
}

.site-client-guide__extras-label {
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
  font-weight: 550;
}

.site-client-guide__extras-list {
  display: flex;
  flex-wrap: wrap;
  gap: 6px;
}

.site-client-guide__extra-chip {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 3px 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: 6px;
  background: var(--saier-guide-surface);
  color: var(--saier-color-text);
  font-size: 11px;
  text-decoration: none;
}

.site-client-guide__extra-chip:hover {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-surface-hover);
}

.site-client-guide__extra-size {
  color: var(--saier-color-text-muted);
  font-variant-numeric: tabular-nums;
}

.site-client-guide__tips {
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
}

.site-client-guide__tips summary {
  cursor: pointer;
  font-weight: 550;
}

.site-client-guide__tips ul {
  display: grid;
  gap: 4px;
  margin: 6px 0 0;
  padding-left: 16px;
  line-height: 1.45;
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
  color: var(--saier-color-accent-text);
  font-weight: 500;
}

.site-client-guide__footer {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
  padding: 14px 24px 18px;
  border-top: 1px solid var(--saier-color-border);
}

.site-client-guide__links {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 12px;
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
  border: 1px solid var(--saier-color-accent-border);
  background: var(--saier-color-accent);
  color: var(--saier-color-on-accent);
}

.site-client-guide__primary:hover {
  background: var(--saier-color-accent-hover);
}

@media (max-width: 580px) {
  .site-client-guide__cards {
    grid-template-columns: 1fr;
  }
}
</style>
