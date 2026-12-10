import type { AppReleaseFetchOptions, AppReleaseManifestV1 } from '~/utils/appReleaseManifest'
import { computed, shallowRef } from 'vue'
import {
  detectDesktopPlatform,
  fetchAppReleaseManifest,
  pickRecommendedAsset,
} from '~/utils/appReleaseManifest'

export interface UseAppReleaseOptions extends AppReleaseFetchOptions {
  maxAgeMs?: number
}

export interface LoadAppReleaseOptions {
  force?: boolean
}

const DEFAULT_MAX_AGE_MS = 5 * 60_000

export function useAppRelease(options: UseAppReleaseOptions) {
  const manifest = shallowRef<AppReleaseManifestV1 | null>(null)
  const loading = shallowRef(false)
  const loaded = shallowRef(false)
  const platform = detectDesktopPlatform()
  const maxAgeMs = options.maxAgeMs ?? DEFAULT_MAX_AGE_MS

  const recommendedAsset = computed(() =>
    manifest.value ? pickRecommendedAsset(manifest.value, platform) : null,
  )
  const versionLabel = computed(() =>
    manifest.value ? `v${manifest.value.version}` : '',
  )

  let inFlight: Promise<AppReleaseManifestV1 | null> | null = null
  let lastLoadedAt = 0

  async function load(loadOptions?: LoadAppReleaseOptions): Promise<AppReleaseManifestV1 | null> {
    const isExpired = maxAgeMs <= 0 || Date.now() - lastLoadedAt >= maxAgeMs
    if (loaded.value && !loadOptions?.force && !isExpired)
      return manifest.value
    if (inFlight)
      return inFlight

    loading.value = true
    inFlight = fetchAppReleaseManifest(options)
      .then((res) => {
        if (res) {
          manifest.value = res
          loaded.value = true
          lastLoadedAt = Date.now()
        }
        return res
      })
      .finally(() => {
        loading.value = false
        inFlight = null
      })

    return inFlight
  }

  return {
    load,
    loaded,
    loading,
    manifest,
    platform,
    recommendedAsset,
    versionLabel,
  }
}
