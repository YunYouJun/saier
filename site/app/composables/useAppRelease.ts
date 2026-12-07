import type { AppReleaseFetchOptions, AppReleaseManifestV1 } from '~/utils/appReleaseManifest'
import { computed, shallowRef } from 'vue'
import {
  detectDesktopPlatform,
  fetchAppReleaseManifest,
  pickRecommendedAsset,
} from '~/utils/appReleaseManifest'

export function useAppRelease(options: AppReleaseFetchOptions) {
  const manifest = shallowRef<AppReleaseManifestV1 | null>(null)
  const loading = shallowRef(false)
  const loaded = shallowRef(false)
  const platform = detectDesktopPlatform()

  const recommendedAsset = computed(() =>
    manifest.value ? pickRecommendedAsset(manifest.value, platform) : null,
  )
  const versionLabel = computed(() =>
    manifest.value ? `v${manifest.value.version}` : '',
  )

  let inFlight: Promise<AppReleaseManifestV1 | null> | null = null

  async function load(): Promise<AppReleaseManifestV1 | null> {
    if (loaded.value)
      return manifest.value
    if (inFlight)
      return inFlight

    loading.value = true
    inFlight = fetchAppReleaseManifest(options)
      .then((res) => {
        if (res) {
          manifest.value = res
          loaded.value = true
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
