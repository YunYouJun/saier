import { computed, onUnmounted, shallowRef, watch } from 'vue'

export type Theme = 'system' | 'light' | 'dark'
export type ImportFitMode = 'cover' | 'contain'
export type DefaultBleedFill = 'none' | 'mirror' | 'edge'

function media(query: string) {
  const list = window.matchMedia(query)
  const matches = shallowRef(list.matches)
  function update(): void {
    matches.value = list.matches
  }
  list.addEventListener('change', update)
  onUnmounted(() => list.removeEventListener('change', update))
  return matches
}

function preference<T extends string>(key: string, options: readonly [T, ...T[]]) {
  const value = shallowRef<T>(options[0])
  try {
    const saved = localStorage.getItem(key)
    value.value = options.find(option => option === saved) ?? value.value
  }
  catch {
    // A sandboxed embed may disallow storage.
  }
  watch(value, (next) => {
    try {
      localStorage.setItem(key, next)
    }
    catch {
      // Keep the current session usable when storage is unavailable.
    }
  })
  return value
}

/** Keep interface preferences separate from the artwork and its undo history. */
export function useAppearance() {
  const theme = preference('saier.merch.theme', ['system', 'light', 'dark'])
  const material = preference('saier.merch.material', ['acrylic', 'solid'])
  const systemDark = media('(prefers-color-scheme: dark)')
  const reduce = media('(prefers-reduced-transparency: reduce), (prefers-contrast: more), (forced-colors: active)')
  const supported = CSS.supports('backdrop-filter', 'blur(1px)') || CSS.supports('-webkit-backdrop-filter', 'blur(1px)')
  const dark = computed(() => theme.value === 'system' ? systemDark.value : theme.value === 'dark')
  const disabledReason = computed(() => {
    if (reduce.value)
      return '已根据系统的辅助功能设置使用纯色。'
    return supported ? '' : '当前浏览器不支持背景模糊，已使用纯色。'
  })
  const acrylic = computed({
    get: () => !disabledReason.value && material.value === 'acrylic',
    set: (enabled: boolean) => { material.value = enabled ? 'acrylic' : 'solid' },
  })
  return { theme, dark, acrylic, disabledReason }
}

/** Cross-document preferences for appearance, import defaults, and preflight checks. */
export function usePreferences() {
  const appearance = useAppearance()
  const preflightGateRaw = preference('saier.merch.preflightGate', ['true', 'false'])
  const importFit = preference<ImportFitMode>('saier.merch.importFit', ['cover', 'contain'])
  const defaultBleedFill = preference<DefaultBleedFill>('saier.merch.defaultBleedFill', ['none', 'mirror', 'edge'])

  const preflightGate = computed({
    get: () => preflightGateRaw.value === 'true',
    set: (enabled: boolean) => { preflightGateRaw.value = enabled ? 'true' : 'false' },
  })

  function resetDefaults(): void {
    appearance.theme.value = 'system'
    appearance.acrylic.value = true
    preflightGate.value = true
    importFit.value = 'cover'
    defaultBleedFill.value = 'none'
  }

  return {
    ...appearance,
    preflightGate,
    importFit,
    defaultBleedFill,
    resetDefaults,
  }
}
