import type { BrushMarketplaceEntry, BrushPreset } from '@saier/core'
import type { Painter } from 'saier'
import type { ComputedRef, ShallowRef } from 'vue'
import type { SiteNoticeItem } from './useSiteNotices'
import type { SitePlatformAdapter } from '~/types/platform-adapter'
import {
  decodeBrushSharePayload,
  DEFAULT_BRUSH_PRESETS,
  installBrushPackage,
  parseBrushPackage,
} from '@saier/core'
import { computed, shallowRef, watch } from 'vue'
import {
  isBrushPresetImportError,
  parseBrushPresetImportBytes,
} from '~/utils/brushImport'
import {
  createOpenSourceBrushMarketplaceProvider,
  formatMarketplaceContributionJson,
} from '~/utils/brushMarketplace'
import { renderBrushShareCardPng } from '~/utils/brushShareCard'

export interface UseSiteBrushWorkflowOptions {
  painter: ShallowRef<Painter | undefined>
  locale: ComputedRef<'zh' | 'en'> | ShallowRef<'zh' | 'en'>
  platformAdapter: SitePlatformAdapter
  marketAccountUid: () => string | undefined
  getRuntimeAccessToken: () => Promise<string>
  saveBrushLibraryNow: (painter: Painter) => Promise<{ ok: boolean }>
  brushLibraryFailureMessage: () => string | undefined
  notices: () => {
    brushImportFailed: string
    brushImportSucceeded: string
    brushImportSavedLocally: string
    brushImportUnsupported: string
    brushImportInvalidAbr: string
    brushImportInvalidMyPaint: string
    brushImportInvalidPngCard: string
    brushImportInvalidSaierBrush: string
    brushImportUnsupportedSai: string
    brushShareLinkCopied: string
    brushMarketplacePrCopied: string
  }
  showNotice: (type: SiteNoticeItem['type'], title: string, message?: string) => void
  errorMessage: (error: unknown) => string | undefined
}

export function downloadTextAsFile(content: string, fileName: string, mime = 'application/json'): void {
  if (typeof document === 'undefined')
    return
  const blob = new Blob([content], { type: mime })
  const url = URL.createObjectURL(blob)
  const link = document.createElement('a')
  link.href = url
  link.download = fileName
  link.click()
  URL.revokeObjectURL(url)
}

export function useSiteBrushWorkflow(options: UseSiteBrushWorkflowOptions) {
  const studioOpen = shallowRef(false)
  const studioPreset = shallowRef<BrushPreset>({ ...DEFAULT_BRUSH_PRESETS[0]! })
  const marketplaceOpen = shallowRef(false)
  const marketDraft = shallowRef<BrushPreset>()

  const marketplaceProvider = createOpenSourceBrushMarketplaceProvider({
    uid: options.marketAccountUid,
    token: options.getRuntimeAccessToken,
  })

  // Only enumerate full presets while the marketplace dialog is open.
  const userPresets = computed(() => {
    if (!marketplaceOpen.value || !options.painter.value)
      return []
    return options.painter.value.brush.listPresets().filter(item => item.custom)
  })
  const installedPresetIds = computed(() => {
    if (!marketplaceOpen.value || !options.painter.value)
      return []
    return options.painter.value.brush.listPresets().map(item => item.id)
  })

  function importFailureMessage(error: unknown): string | undefined {
    const n = options.notices()
    if (!isBrushPresetImportError(error))
      return options.errorMessage(error)
    switch (error.reason) {
      case 'empty_file':
      case 'unsupported_format':
        return n.brushImportUnsupported
      case 'invalid_abr':
        return n.brushImportInvalidAbr
      case 'invalid_mypaint':
        return n.brushImportInvalidMyPaint
      case 'invalid_png_card':
        return n.brushImportInvalidPngCard
      case 'invalid_saierbrush':
        return n.brushImportInvalidSaierBrush
      case 'unsupported_sai':
        return n.brushImportUnsupportedSai
    }
  }

  async function importBrushFile(file: { name: string, arrayBuffer: () => Promise<ArrayBuffer> }): Promise<void> {
    const p = options.painter.value
    if (!p)
      return
    const n = options.notices()

    let registeredName = ''
    try {
      const bytes = new Uint8Array(await file.arrayBuffer())
      const imported = parseBrushPresetImportBytes(bytes, {
        existingIds: p.brush.listPresets().map(preset => preset.id),
        fileName: file.name,
      })
      imported.presets.forEach((item, index) => {
        const registered = p.brush.registerPreset(item, { select: index === 0 })
        if (index === 0)
          registeredName = registered.name
      })
      p.useTool('brush')
    }
    catch (error) {
      console.error('Failed to import brush preset file.', error)
      options.showNotice('error', n.brushImportFailed, importFailureMessage(error))
      return
    }

    try {
      const result = await options.saveBrushLibraryNow(p)
      if (result.ok)
        options.showNotice('info', n.brushImportSucceeded, registeredName)
      else
        options.showNotice('warning', n.brushImportSavedLocally, options.brushLibraryFailureMessage())
    }
    catch (error) {
      console.error('Failed to save imported brush preset.', error)
      options.showNotice('warning', n.brushImportSavedLocally, options.errorMessage(error))
    }
  }

  async function importBrushPreset(): Promise<void> {
    const file = await options.platformAdapter.openFile({
      accept: '.saierbrush,.saierbrushes,.json,.myb,.abr,.png,image/png,application/json,text/plain',
    })
    if (file)
      await importBrushFile(file)
  }

  function openStudio(preset?: BrushPreset): void {
    const p = options.painter.value
    if (preset) {
      studioPreset.value = preset
    }
    else if (p) {
      const brushState = p.controller.getState().brush
      const current = p.brush.listPresets().find(item => item.id === brushState.presetId) ?? DEFAULT_BRUSH_PRESETS[0]!
      studioPreset.value = {
        ...current,
        size: brushState.size,
        opacity: brushState.opacity,
        spacing: brushState.spacing,
        hardness: brushState.hardness,
        flow: brushState.flow,
        smudge: brushState.smudge,
        colorAmount: brushState.colorAmount,
        dilution: brushState.dilution,
        persistence: brushState.persistence,
        wetEdge: brushState.wetEdge,
        density: brushState.density,
        paperTextureId: brushState.paperTextureId,
        paperTextureStrength: brushState.paperTextureStrength,
        ...(brushState.tipId ? { tipId: brushState.tipId } : {}),
        ...(brushState.roundness !== undefined ? { roundness: brushState.roundness } : {}),
        ...(brushState.rotation !== undefined ? { rotation: brushState.rotation } : {}),
        ...(brushState.angleFollow !== undefined ? { angleFollow: brushState.angleFollow } : {}),
        ...(brushState.scatter !== undefined ? { scatter: brushState.scatter } : {}),
        ...(brushState.sizeJitter !== undefined ? { sizeJitter: brushState.sizeJitter } : {}),
        ...(brushState.opacityJitter !== undefined ? { opacityJitter: brushState.opacityJitter } : {}),
        ...(brushState.angleJitter !== undefined ? { angleJitter: brushState.angleJitter } : {}),
        ...(brushState.hueJitter !== undefined ? { hueJitter: brushState.hueJitter } : {}),
        ...(brushState.paperTextureScale !== undefined ? { paperTextureScale: brushState.paperTextureScale } : {}),
      }
    }
    studioOpen.value = true
  }

  function openMarketplace(): void {
    marketDraft.value = undefined
    marketplaceOpen.value = true
  }

  async function applyStudioPreset(preset: BrushPreset, asNew: boolean): Promise<void> {
    const p = options.painter.value
    if (!p)
      return

    const next: BrushPreset = {
      ...preset,
      custom: asNew ? true : preset.custom,
      source: asNew ? 'custom' : (preset.source ?? 'custom'),
    }
    if (asNew) {
      const used = new Set(p.brush.listPresets().map(item => item.id))
      let id = next.id.startsWith('custom-') ? next.id : `custom-${next.id}`
      let i = 2
      while (used.has(id)) {
        id = `custom-${next.id}-${i}`
        i += 1
      }
      next.id = id
    }
    p.brush.registerPreset(next, { select: true })
    p.useTool('brush')
    studioOpen.value = false
    await options.saveBrushLibraryNow(p)
  }

  async function installMarketplaceEntry(entry: BrushMarketplaceEntry): Promise<void> {
    const p = options.painter.value
    if (!p)
      return

    const parsed = parseBrushPackage(entry.package)
    const result = installBrushPackage(parsed, {
      existingPresetIds: p.brush.listPresets().map(item => item.id),
      markAsMarketplace: true,
      selectFirst: true,
      onRegisterPreset: (preset, select) => {
        p.brush.registerPreset(preset, { select })
      },
    })
    p.useTool('brush')
    marketplaceOpen.value = false
    await options.saveBrushLibraryNow(p)
    void marketplaceProvider.recordInstall?.(entry.slug).catch(() => {})
    options.showNotice('info', options.notices().brushImportSucceeded, result.presets[0]?.name ?? entry.name)
  }

  function remixMarketplacePreset(preset: BrushPreset): void {
    marketplaceOpen.value = false
    openStudio(preset)
  }

  async function exportShareCard(preset: BrushPreset): Promise<void> {
    const pngBytes = await renderBrushShareCardPng(preset, {
      locale: options.locale.value,
      shareUrl: typeof window !== 'undefined' ? window.location.origin : 'https://saier.yunle.fun',
    })
    const slug = preset.name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-') || 'brush'
    if (typeof document === 'undefined')
      return
    const blob = new Blob([new Uint8Array(pngBytes)], { type: 'image/png' })
    const url = URL.createObjectURL(blob)
    const link = document.createElement('a')
    link.href = url
    link.download = `${slug}-card.png`
    link.click()
    URL.revokeObjectURL(url)
  }

  async function copyShareLink(payload: string): Promise<void> {
    if (typeof window === 'undefined' || typeof navigator === 'undefined' || !navigator.clipboard)
      return
    const url = new URL(window.location.href)
    url.searchParams.delete('brush')
    url.searchParams.set('tryBrush', payload)
    await navigator.clipboard.writeText(url.toString())
    options.showNotice('info', options.notices().brushShareLinkCopied)
  }

  function publishFromStudio(preset: BrushPreset): void {
    marketDraft.value = preset
    studioOpen.value = false
    marketplaceOpen.value = true
  }

  async function copyMarketplacePrJson(entry: BrushMarketplaceEntry): Promise<void> {
    if (typeof navigator === 'undefined' || !navigator.clipboard)
      return
    await navigator.clipboard.writeText(formatMarketplaceContributionJson(entry))
    options.showNotice('info', options.notices().brushMarketplacePrCopied)
  }

  async function detectSharedDeepLink(): Promise<void> {
    if (typeof window === 'undefined')
      return
    const params = new URLSearchParams(window.location.search)
    const tryBrush = params.get('tryBrush')
    const brushSlug = params.get('brush')
    if (!tryBrush && !brushSlug)
      return

    const waitPainter = () => new Promise<Painter | undefined>((resolve) => {
      if (options.painter.value)
        return resolve(options.painter.value)
      const stop = watch(options.painter, (p) => {
        if (p) {
          stop()
          resolve(p)
        }
      })
      setTimeout(() => {
        stop()
        resolve(options.painter.value)
      }, 3000)
    })
    const p = await waitPainter()
    if (!p)
      return

    const n = options.notices()
    if (tryBrush) {
      try {
        const parsed = decodeBrushSharePayload(tryBrush)
        const installed = installBrushPackage(parsed, {
          existingPresetIds: p.brush.listPresets().map(item => item.id),
          selectFirst: true,
          onRegisterPreset: (preset, select) => p.brush.registerPreset(preset, { select }),
        })
        p.useTool('brush')
        options.showNotice('info', n.brushImportSucceeded, installed.presets[0]?.name)
      }
      catch {
        options.showNotice('error', n.brushImportFailed, n.brushImportInvalidSaierBrush)
      }
    }
    else if (brushSlug) {
      const entry = await marketplaceProvider.getEntry(brushSlug)
      if (entry)
        await installMarketplaceEntry(entry)
      else
        openMarketplace()
    }
  }

  return {
    applyStudioPreset,
    copyMarketplacePrJson,
    copyShareLink,
    detectSharedDeepLink,
    exportShareCard,
    importBrushFile,
    importBrushPreset,
    installMarketplaceEntry,
    installedPresetIds,
    marketDraft,
    marketplaceOpen,
    marketplaceProvider,
    openMarketplace,
    openStudio,
    publishFromStudio,
    remixMarketplacePreset,
    studioOpen,
    studioPreset,
    userPresets,
  }
}
