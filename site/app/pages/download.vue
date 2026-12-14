<script setup lang="ts">
import type { SiteLocale } from '~/composables/useSiteI18n'
import { computed, onMounted, onUnmounted, shallowRef } from 'vue'
import { useHead } from '#imports'
import Logos from '~/components/Logos.vue'
import SiteThemeSwitcher from '~/components/SiteThemeSwitcher.vue'
import { useAppRelease } from '~/composables/useAppRelease'
import { useSiteI18n } from '~/composables/useSiteI18n'
import { useSiteTheme } from '~/composables/useSiteTheme'
import {
  formatAssetSize,
  listReleaseDownloads,
  SAIER_HOMEPAGE_URL,
  SAIER_RELEASE_BASE_URL,
  SAIER_RELEASE_FILE,
  SAIER_RELEASE_REPO,
  SAIER_RELEASES_URL,
} from '~/utils/appReleaseManifest'

const {
  currentLocaleOption,
  locale,
  localeOptions,
  setLocale,
  text,
} = useSiteI18n()

const {
  preference: themePreference,
  setThemePreference,
} = useSiteTheme()

useHead({
  title: computed(() => text.value.downloadPage.title),
})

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
})

const copiedSha = shallowRef<string | null>(null)
let copiedTimer: ReturnType<typeof setTimeout> | null = null

onMounted(() => {
  void loadReleaseManifest()
})

onUnmounted(() => {
  if (copiedTimer) {
    clearTimeout(copiedTimer)
    copiedTimer = null
  }
})

const downloads = computed(() =>
  manifest.value ? listReleaseDownloads(manifest.value) : null,
)

const isZh = computed(() => locale.value === 'zh')

const primaryCtaHref = computed(() =>
  recommendedAsset.value?.url ?? SAIER_RELEASES_URL,
)

const primaryCtaLabel = computed(() => {
  const asset = recommendedAsset.value
  if (!asset)
    return text.value.clientGuide.downloadCta

  const lowerName = asset.name.toLowerCase()
  const isNativeMacAsset = lowerName.includes('saier-native-macos')
  const platformName = platform === 'macos'
    ? (isNativeMacAsset ? 'macOS 15+' : 'macOS')
    : platform === 'windows'
      ? 'Windows'
      : platform === 'linux'
        ? 'Linux'
        : isNativeMacAsset
          ? 'macOS 15+'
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
  return isZh.value
    ? `下载 ${platformName} 客户端 (${ext} · ${formatAssetSize(asset.size)})`
    : `Download for ${platformName} (${ext} · ${formatAssetSize(asset.size)})`
})

const publishedDate = computed(() => {
  const raw = manifest.value?.publishedAt
  if (!raw)
    return ''
  return raw.slice(0, 10)
})

const desktopCards = computed(() => {
  if (!downloads.value)
    return []

  return downloads.value.desktop.map((entry) => {
    const isMac = entry.platform === 'macos'
    const isMacSdlAlt = entry.key === 'macosSdlArm64'
    const macTitle = isMacSdlAlt
      ? (isZh.value ? 'macOS 跨平台壳 (SDL3 / egui)' : 'macOS Cross-Platform Shell (SDL3 / egui)')
      : entry.shell === 'native'
        ? (isZh.value ? 'macOS 原生旗舰版 (Apple Silicon · macOS 15+)' : 'macOS Native Flagship (Apple Silicon · macOS 15+)')
        : text.value.clientGuide.macosLabel
    const macSubtitle = entry.shell === 'native'
      ? (isZh.value ? '旗舰原生 Saier.app（SwiftUI + Metal · 需 macOS 15+）' : 'Flagship native Saier.app (SwiftUI + Metal · macOS 15+)')
      : text.value.clientGuide.macosSubtitle
    return {
      ...entry,
      title: isMac ? macTitle : text.value.clientGuide.windowsLabel,
      subtitle: isMac ? macSubtitle : text.value.clientGuide.windowsSubtitle,
      icon: isMac ? 'i-ph-apple-logo' : 'i-ph-windows-logo',
      recommended: entry.platform === platform && !isMacSdlAlt,
    }
  })
})

const extraCards = computed(() => {
  if (!downloads.value)
    return []

  return downloads.value.extras.map((entry) => {
    let title = entry.asset.name
    let icon = 'i-ph-terminal-window'
    if (entry.key === 'macosSdlArm64') {
      title = isZh.value ? `macOS 跨平台壳 (SDL3 / egui · ${entry.format})` : `macOS Cross-Platform Shell (SDL3 / egui · ${entry.format})`
      icon = 'i-ph-apple-logo'
    }
    else if (entry.key === 'macosSdlArm64Zip') {
      title = isZh.value ? 'macOS 跨平台壳 (SDL3 / egui · ZIP)' : 'macOS Cross-Platform Shell (SDL3 / egui · ZIP)'
      icon = 'i-ph-apple-logo'
    }
    else if (entry.key === 'linuxX64Cli') {
      title = text.value.clientGuide.linuxCliLabel
    }
    else if (entry.key === 'windowsX64Cli') {
      title = text.value.clientGuide.windowsCliLabel
    }
    else if (entry.key === 'blenderExtension') {
      title = text.value.clientGuide.blenderBridgeLabel
      icon = 'i-ph-cube'
    }
    return {
      ...entry,
      title,
      icon,
    }
  })
})

function selectLocale(event: MouseEvent, code: SiteLocale): void {
  setLocale(code)
  const details = (event.currentTarget as HTMLElement).closest('details')
  details?.removeAttribute('open')
}

async function copySha256(sha: string): Promise<void> {
  try {
    await navigator.clipboard?.writeText(sha)
    copiedSha.value = sha
    if (copiedTimer)
      clearTimeout(copiedTimer)
    copiedTimer = setTimeout(() => {
      copiedSha.value = null
    }, 1800)
  }
  catch {
    // Clipboard access may be unavailable in restricted contexts.
  }
}
</script>

<template>
  <div class="site-download-page">
    <header class="site-download-page__header">
      <div class="site-download-page__header-inner">
        <NuxtLink class="site-download-page__brand" to="/">
          <Logos :size="32" />
          <div class="site-download-page__brand-copy">
            <strong>{{ text.appName }} · Saier Studio</strong>
            <span>{{ text.tagline }}</span>
          </div>
        </NuxtLink>

        <div class="site-download-page__header-actions">
          <NuxtLink class="site-download-page__nav-link" to="/">
            <span class="i-ph-paint-brush" aria-hidden="true" />
            <span>{{ text.downloadPage.backToCanvas }}</span>
          </NuxtLink>

          <SiteThemeSwitcher
            :appearance-label="text.menu.appearance"
            :dark-label="text.menu.themeDark"
            :light-label="text.menu.themeLight"
            :preference="themePreference"
            :system-label="text.menu.themeSystem"
            @set-theme-preference="setThemePreference"
          />

          <details class="site-download-page__locale-menu">
            <summary class="site-download-page__locale-trigger" :aria-label="text.language">
              <strong>{{ currentLocaleOption.shortLabel }}</strong>
              <span class="i-ph-caret-down" aria-hidden="true" />
            </summary>
            <div class="site-download-page__locale-options" role="menu">
              <button
                v-for="option in localeOptions"
                :key="option.code"
                type="button"
                class="site-download-page__locale-option"
                :class="{ 'is-active': option.code === locale }"
                :aria-checked="option.code === locale"
                role="menuitemradio"
                @click="selectLocale($event, option.code)"
              >
                <span>{{ option.label }}</span>
              </button>
            </div>
          </details>
        </div>
      </div>
    </header>

    <main class="site-download-page__main">
      <section class="site-download-page__hero">
        <div class="site-download-page__hero-eyebrow">
          <span class="i-ph-desktop" aria-hidden="true" />
          <span>{{ text.downloadPage.eyebrow }}</span>
          <span v-if="manifest" class="site-download-page__version-pill">
            {{ versionLabel }}
            <template v-if="publishedDate"> · {{ publishedDate }}</template>
          </span>
        </div>

        <h1 class="site-download-page__hero-title">
          {{ text.downloadPage.heroTitle }}
        </h1>
        <p class="site-download-page__hero-sub">
          {{ text.downloadPage.heroSubtitle }}
        </p>

        <div class="site-download-page__hero-cta">
          <a
            class="site-download-page__primary-btn"
            :href="primaryCtaHref"
            rel="noopener noreferrer"
            target="_blank"
          >
            <span class="i-ph-download-simple" aria-hidden="true" />
            <span>{{ primaryCtaLabel }}</span>
          </a>

          <NuxtLink class="site-download-page__secondary-btn" to="/">
            <span class="i-ph-browser" aria-hidden="true" />
            <span>{{ text.downloadPage.openWebPreview }}</span>
          </NuxtLink>

          <a
            class="site-download-page__ghost-link"
            :href="manifest?.releaseUrl ?? SAIER_RELEASES_URL"
            rel="noopener noreferrer"
            target="_blank"
          >
            <span>{{ text.downloadPage.releaseNotesLink }}</span>
            <span class="i-ph-arrow-square-out" aria-hidden="true" />
          </a>

          <a
            class="site-download-page__ghost-link"
            href="https://docs.saier.yunle.fun/guide/download"
            rel="noopener noreferrer"
            target="_blank"
          >
            <span>{{ text.downloadPage.docsLink }}</span>
            <span class="i-ph-arrow-square-out" aria-hidden="true" />
          </a>
        </div>
      </section>

      <section class="site-download-page__section">
        <div class="site-download-page__section-head">
          <h2>{{ text.downloadPage.allPlatformsTitle }}</h2>
          <div class="site-download-page__section-links">
            <a
              v-if="manifest"
              :href="manifest.checksumsUrl"
              rel="noopener noreferrer"
              target="_blank"
            >
              {{ text.clientGuide.checksumsLink }}
            </a>
            <a
              :href="SAIER_HOMEPAGE_URL"
              rel="noopener noreferrer"
              target="_blank"
            >
              {{ text.clientGuide.homepageLink }}
            </a>
          </div>
        </div>

        <p v-if="releaseLoading && !manifest" class="site-download-page__note">
          {{ text.clientGuide.loadingRelease }}
        </p>

        <div v-else-if="manifest && desktopCards.length > 0" class="site-download-page__grid">
          <article
            v-for="card in desktopCards"
            :key="card.key"
            class="site-download-page__card"
            :class="{ 'is-recommended': card.recommended }"
          >
            <div class="site-download-page__card-head">
              <div class="site-download-page__card-title">
                <span :class="card.icon" aria-hidden="true" />
                <h3>{{ card.title }}</h3>
              </div>
              <span v-if="card.recommended" class="site-download-page__badge">
                {{ text.clientGuide.recommendedTag }}
              </span>
            </div>

            <p class="site-download-page__card-sub">
              {{ card.subtitle }}
            </p>

            <div class="site-download-page__card-actions">
              <a
                class="site-download-page__asset-btn"
                :href="card.asset.url"
                rel="noopener noreferrer"
                target="_blank"
              >
                <span class="i-ph-download-simple" aria-hidden="true" />
                <span>{{ card.asset.name }} ({{ formatAssetSize(card.asset.size) }})</span>
              </a>

              <a
                v-if="card.secondaryAsset"
                class="site-download-page__asset-secondary"
                :href="card.secondaryAsset.url"
                rel="noopener noreferrer"
                target="_blank"
              >
                {{ card.secondaryAsset.name }} ({{ formatAssetSize(card.secondaryAsset.size) }})
              </a>
            </div>

            <div class="site-download-page__sha-row">
              <code>{{ text.downloadPage.sha256Label }}: {{ card.asset.sha256.slice(0, 16) }}…</code>
              <button
                type="button"
                class="site-download-page__copy-btn"
                @click="copySha256(card.asset.sha256)"
              >
                {{ copiedSha === card.asset.sha256 ? text.clientGuide.copiedSha256 : text.clientGuide.copySha256 }}
              </button>
            </div>
          </article>
        </div>

        <div v-else class="site-download-page__fallback">
          <p>{{ text.clientGuide.manifestFallbackHint }}</p>
          <div class="site-download-page__fallback-links">
            <a :href="SAIER_RELEASES_URL" rel="noopener noreferrer" target="_blank">
              {{ text.clientGuide.releasesLink }}
            </a>
            <a :href="SAIER_HOMEPAGE_URL" rel="noopener noreferrer" target="_blank">
              {{ text.clientGuide.homepageLink }}
            </a>
          </div>
        </div>
      </section>

      <section v-if="extraCards.length > 0" class="site-download-page__section">
        <div class="site-download-page__section-head">
          <h2>{{ text.downloadPage.developerSectionTitle }}</h2>
        </div>

        <div class="site-download-page__extras-grid">
          <a
            v-for="extra in extraCards"
            :key="extra.key"
            class="site-download-page__extra-card"
            :href="extra.asset.url"
            rel="noopener noreferrer"
            target="_blank"
          >
            <div class="site-download-page__extra-head">
              <span :class="extra.icon" aria-hidden="true" />
              <strong>{{ extra.title }}</strong>
            </div>
            <span class="site-download-page__extra-meta">
              {{ extra.asset.name }} · {{ formatAssetSize(extra.asset.size) }}
            </span>
          </a>
        </div>
      </section>

      <section class="site-download-page__section site-download-page__tips">
        <h2>{{ text.downloadPage.firstLaunchTitle }}</h2>
        <p class="site-download-page__note">
          {{ text.downloadPage.firstLaunchSubtitle }}
        </p>
        <ul>
          <li>{{ text.clientGuide.macosGatekeeperTip }}</li>
          <li>{{ text.clientGuide.windowsSmartScreenTip }}</li>
        </ul>
        <div class="site-download-page__section-links">
          <a href="https://github.com/YunYouJun/saier/blob/main/CODE_SIGNING.md" target="_blank" rel="noopener noreferrer">
            {{ isZh ? '代码签名政策 · Code signing policy' : 'Code signing policy' }}
          </a>
          <a v-if="manifest?.tag === 'studio-v0.4.0'" href="https://github.com/YunYouJun/saier/attestations/80811321" target="_blank" rel="noopener noreferrer">
            {{ isZh ? 'Windows 0.4.0 签名核验记录' : 'Windows 0.4.0 verification record' }}
          </a>
        </div>
      </section>

      <section class="site-download-page__section">
        <h2>{{ text.downloadPage.compareTitle }}</h2>
        <div class="site-download-page__table-wrap">
          <table class="site-download-page__table">
            <thead>
              <tr>
                <th scope="col" />
                <th scope="col" class="is-native">
                  {{ text.clientGuide.nativeColumn }}
                </th>
                <th scope="col">
                  {{ text.clientGuide.webColumn }}
                </th>
              </tr>
            </thead>
            <tbody>
              <tr v-for="row in text.clientGuide.rows" :key="row.feature">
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
      </section>
    </main>
  </div>
</template>

<style scoped>
.site-download-page {
  min-height: 100dvh;
  background: var(--saier-color-app-background);
  color: var(--saier-color-text);
}

.site-download-page__header {
  position: sticky;
  top: 0;
  z-index: 10;
  border-bottom: 1px solid var(--saier-color-border);
  background: var(--saier-color-chrome);
}

.site-download-page__header-inner {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 16px;
  max-width: 980px;
  margin-inline: auto;
  padding: 12px 20px;
}

.site-download-page__brand {
  display: inline-flex;
  align-items: center;
  gap: 10px;
  color: inherit;
  text-decoration: none;
}

.site-download-page__brand-copy {
  display: grid;
  gap: 1px;
}

.site-download-page__brand-copy strong {
  font-size: 14px;
  font-weight: 650;
}

.site-download-page__brand-copy span {
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
}

.site-download-page__header-actions {
  display: flex;
  align-items: center;
  gap: 8px;
}

.site-download-page__nav-link {
  display: inline-flex;
  height: var(--saier-control-size);
  align-items: center;
  gap: 6px;
  padding-inline: 10px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control);
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text);
  font-size: 12px;
  font-weight: 550;
  text-decoration: none;
}

.site-download-page__nav-link:hover {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-surface-hover);
}

.site-download-page__locale-menu {
  position: relative;
}

.site-download-page__locale-trigger {
  display: inline-flex;
  height: var(--saier-control-size);
  align-items: center;
  gap: 5px;
  padding-inline: 9px;
  border: 1px solid var(--saier-color-border);
  border-radius: var(--saier-radius-control);
  background: transparent;
  color: var(--saier-color-text);
  cursor: pointer;
  font-size: 12px;
  list-style: none;
}

.site-download-page__locale-trigger::-webkit-details-marker {
  display: none;
}

.site-download-page__locale-options {
  position: absolute;
  top: calc(100% + 6px);
  right: 0;
  z-index: 20;
  display: grid;
  min-width: 116px;
  padding: 4px;
  border: 1px solid var(--saier-color-border);
  border-radius: 8px;
  background: var(--saier-color-panel-raised);
  box-shadow: var(--saier-shadow-menu);
}

.site-download-page__locale-option {
  padding: 6px 10px;
  border: none;
  border-radius: 6px;
  background: transparent;
  color: var(--saier-color-text);
  cursor: pointer;
  font-size: 12.5px;
  text-align: left;
}

.site-download-page__locale-option:hover,
.site-download-page__locale-option.is-active {
  background: var(--saier-color-accent-soft);
  color: var(--saier-color-accent-text);
}

.site-download-page__main {
  display: grid;
  gap: 28px;
  max-width: 980px;
  margin-inline: auto;
  padding: 28px 20px 56px;
}

.site-download-page__hero {
  display: grid;
  gap: 12px;
  padding: 24px;
  border: 1px solid var(--saier-color-border);
  border-radius: 12px;
  background: var(--saier-color-panel);
}

.site-download-page__hero-eyebrow {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 8px;
  color: var(--saier-color-accent-text);
  font-size: 12px;
  font-weight: 600;
}

.site-download-page__version-pill {
  padding: 2px 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: 999px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text-muted);
  font-size: 11px;
  font-variant-numeric: tabular-nums;
}

.site-download-page__hero-title {
  margin: 0;
  font-size: 28px;
  font-weight: 700;
  letter-spacing: -0.02em;
}

.site-download-page__hero-sub {
  margin: 0;
  max-width: 72ch;
  color: var(--saier-color-text-muted);
  font-size: 14px;
  line-height: 1.65;
}

.site-download-page__hero-cta {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
  padding-top: 6px;
}

.site-download-page__primary-btn,
.site-download-page__secondary-btn {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  padding: 9px 16px;
  border-radius: 8px;
  font-size: 13px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  text-decoration: none;
}

.site-download-page__primary-btn {
  border: 1px solid var(--saier-color-accent-border);
  background: var(--saier-color-accent);
  color: var(--saier-color-on-accent);
}

.site-download-page__primary-btn:hover {
  background: var(--saier-color-accent-hover);
}

.site-download-page__secondary-btn {
  border: 1px solid var(--saier-color-border);
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text);
}

.site-download-page__secondary-btn:hover {
  background: var(--saier-color-surface-hover);
}

.site-download-page__ghost-link {
  display: inline-flex;
  align-items: center;
  gap: 4px;
  padding: 6px 8px;
  color: var(--saier-color-text-muted);
  font-size: 12.5px;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-download-page__ghost-link:hover {
  color: var(--saier-color-text);
}

.site-download-page__section {
  display: grid;
  gap: 12px;
}

.site-download-page__section h2 {
  margin: 0;
  font-size: 16px;
  font-weight: 650;
}

.site-download-page__section-head {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 10px;
}

.site-download-page__section-links {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
}

.site-download-page__section-links a {
  color: var(--saier-color-accent-text);
  font-size: 12.5px;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-download-page__note {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 13px;
  line-height: 1.5;
}

.site-download-page__grid {
  display: grid;
  grid-template-columns: repeat(2, minmax(0, 1fr));
  gap: 14px;
}

.site-download-page__card {
  display: grid;
  gap: 10px;
  padding: 16px;
  border: 1px solid var(--saier-color-border);
  border-radius: 10px;
  background: var(--saier-color-panel);
}

.site-download-page__card.is-recommended {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-accent-soft);
}

.site-download-page__card-head {
  display: flex;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
}

.site-download-page__card-title {
  display: inline-flex;
  align-items: center;
  gap: 8px;
}

.site-download-page__card-title h3 {
  margin: 0;
  font-size: 15px;
  font-weight: 650;
}

.site-download-page__badge {
  padding: 2px 8px;
  border: 1px solid var(--saier-color-accent-border);
  border-radius: 999px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-accent-text);
  font-size: 11px;
  font-weight: 600;
}

.site-download-page__card-sub {
  margin: 0;
  color: var(--saier-color-text-muted);
  font-size: 12.5px;
  line-height: 1.5;
}

.site-download-page__card-actions {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  gap: 10px;
}

.site-download-page__asset-btn {
  display: inline-flex;
  align-items: center;
  gap: 6px;
  padding: 7px 12px;
  border: 1px solid var(--saier-color-accent-border);
  border-radius: 7px;
  background: var(--saier-color-accent);
  color: var(--saier-color-on-accent);
  font-size: 12.5px;
  font-weight: 600;
  font-variant-numeric: tabular-nums;
  text-decoration: none;
}

.site-download-page__asset-btn:hover {
  background: var(--saier-color-accent-hover);
}

.site-download-page__asset-secondary {
  color: var(--saier-color-accent-text);
  font-size: 12px;
  font-variant-numeric: tabular-nums;
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-download-page__sha-row {
  display: flex;
  flex-wrap: wrap;
  align-items: center;
  justify-content: space-between;
  gap: 8px;
  padding-top: 6px;
  border-top: 1px solid var(--saier-color-border);
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
}

.site-download-page__sha-row code {
  font-family: var(--saier-font-mono);
}

.site-download-page__copy-btn {
  padding: 2px 8px;
  border: 1px solid var(--saier-color-border);
  border-radius: 5px;
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text);
  cursor: pointer;
  font-size: 11px;
}

.site-download-page__copy-btn:hover {
  background: var(--saier-color-surface-hover);
}

.site-download-page__fallback {
  display: grid;
  gap: 8px;
  padding: 16px;
  border: 1px solid var(--saier-color-border);
  border-radius: 10px;
  background: var(--saier-color-panel);
  color: var(--saier-color-text-muted);
  font-size: 13px;
}

.site-download-page__fallback p {
  margin: 0;
}

.site-download-page__fallback-links {
  display: flex;
  flex-wrap: wrap;
  gap: 14px;
}

.site-download-page__fallback-links a {
  color: var(--saier-color-accent-text);
  text-decoration: underline;
  text-underline-offset: 2px;
}

.site-download-page__extras-grid {
  display: grid;
  grid-template-columns: repeat(3, minmax(0, 1fr));
  gap: 12px;
}

.site-download-page__extra-card {
  display: grid;
  gap: 6px;
  padding: 12px 14px;
  border: 1px solid var(--saier-color-border);
  border-radius: 9px;
  background: var(--saier-color-panel);
  color: var(--saier-color-text);
  text-decoration: none;
}

.site-download-page__extra-card:hover {
  border-color: var(--saier-color-accent-border);
  background: var(--saier-color-surface-hover);
}

.site-download-page__extra-head {
  display: inline-flex;
  align-items: center;
  gap: 7px;
  font-size: 13px;
}

.site-download-page__extra-meta {
  color: var(--saier-color-text-muted);
  font-size: 11.5px;
  font-variant-numeric: tabular-nums;
  overflow-wrap: anywhere;
}

.site-download-page__tips {
  padding: 16px 18px;
  border: 1px solid var(--saier-color-border);
  border-radius: 10px;
  background: var(--saier-color-panel);
}

.site-download-page__tips ul {
  display: grid;
  gap: 6px;
  margin: 0;
  padding-left: 18px;
  color: var(--saier-color-text-muted);
  font-size: 12.5px;
  line-height: 1.55;
}

.site-download-page__table-wrap {
  overflow-x: auto;
  border: 1px solid var(--saier-color-border);
  border-radius: 10px;
  background: var(--saier-color-panel);
}

.site-download-page__table {
  width: 100%;
  border-collapse: collapse;
  font-size: 13px;
  text-align: left;
}

.site-download-page__table th,
.site-download-page__table td {
  padding: 11px 14px;
  border-bottom: 1px solid var(--saier-color-border);
  vertical-align: top;
  line-height: 1.5;
}

.site-download-page__table tr:last-child th,
.site-download-page__table tr:last-child td {
  border-bottom: none;
}

.site-download-page__table thead th {
  background: var(--saier-color-panel-raised);
  color: var(--saier-color-text-muted);
  font-weight: 600;
}

.site-download-page__table tbody th {
  width: 150px;
  font-weight: 600;
}

.site-download-page__table .is-native {
  color: var(--saier-color-accent-text);
  font-weight: 500;
}

@media (max-width: 720px) {
  .site-download-page__grid,
  .site-download-page__extras-grid {
    grid-template-columns: 1fr;
  }

  .site-download-page__brand-copy span {
    display: none;
  }
}
</style>
