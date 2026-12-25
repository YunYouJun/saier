import type { PrintTemplateSpec } from '@saier/core'
import type { Painter, PainterViewportSnapshot } from 'saier'
import type { ComputedRef, ShallowRef } from 'vue'
import { onBeforeUnmount, shallowRef, watch } from 'vue'

export interface UseSitePrintWorkflowOptions {
  painter: ShallowRef<Painter | undefined>
  activePrintTemplate: ComputedRef<PrintTemplateSpec | null>
  activeTransparentBackground: ComputedRef<boolean>
  navigatorThumbnail: ShallowRef<string>
  viewport: ShallowRef<PainterViewportSnapshot | undefined>
  updatePrintTemplateDisplay: (
    patch: Partial<Pick<PrintTemplateSpec, 'visible' | 'show_trim_mask' | 'mask_opacity'>>,
  ) => void
  setPrintTemplate: (template: PrintTemplateSpec | null) => void
}

export function useSitePrintWorkflow(options: UseSitePrintWorkflowOptions) {
  const softProofEnabled = shallowRef(false)
  const mockup3dOpen = shallowRef(false)
  const acrylicDieCutEnabled = shallowRef(true)
  const acrylicDieCutPath = shallowRef<string | null>(null)
  let dieCutTimer: ReturnType<typeof setTimeout> | undefined
  let dieCutSeq = 0
  let dieCutScratchCanvas: HTMLCanvasElement | null = null

  function toggleGuides(): void {
    const tpl = options.activePrintTemplate.value
    if (tpl)
      options.updatePrintTemplateDisplay({ visible: !tpl.visible })
  }

  function toggleMask(): void {
    const tpl = options.activePrintTemplate.value
    if (tpl)
      options.updatePrintTemplateDisplay({ show_trim_mask: !tpl.show_trim_mask })
  }

  function toggleSoftProof(): void {
    softProofEnabled.value = !softProofEnabled.value
  }

  function toggleAcrylicDieCut(): void {
    acrylicDieCutEnabled.value = !acrylicDieCutEnabled.value
  }

  function openMockup3d(): void {
    mockup3dOpen.value = true
  }

  function closeMockup3d(): void {
    mockup3dOpen.value = false
  }

  function clearTemplate(): void {
    options.setPrintTemplate(null)
  }

  async function captureMockupArtwork(): Promise<HTMLCanvasElement | null> {
    const p = options.painter.value
    if (!p)
      return null
    const mode = options.activeTransparentBackground.value ? 'content' : 'preview'
    const extracted = await p.extractCanvas('canvas', { mode })
    return extracted instanceof HTMLCanvasElement ? extracted : null
  }

  async function refreshAcrylicDieCutPath(): Promise<void> {
    const tpl = options.activePrintTemplate.value
    const vp = options.viewport.value
    if (!tpl || tpl.category !== 'acrylic' || !acrylicDieCutEnabled.value || !vp || !options.painter.value) {
      acrylicDieCutPath.value = null
      return
    }
    const seq = ++dieCutSeq
    try {
      const [artwork, core] = await Promise.all([
        captureMockupArtwork(),
        import('@saier/core'),
      ])
      if (seq !== dieCutSeq || !artwork || artwork.width <= 0 || artwork.height <= 0) {
        if (seq === dieCutSeq)
          acrylicDieCutPath.value = null
        return
      }
      const maxDim = 160
      const scale = Math.min(1, maxDim / Math.max(artwork.width, artwork.height))
      const sw = Math.max(8, Math.round(artwork.width * scale))
      const sh = Math.max(8, Math.round(artwork.height * scale))
      if (!dieCutScratchCanvas)
        dieCutScratchCanvas = document.createElement('canvas')
      dieCutScratchCanvas.width = sw
      dieCutScratchCanvas.height = sh
      const ctx = dieCutScratchCanvas.getContext('2d', { willReadFrequently: true })
      if (!ctx)
        return
      ctx.clearRect(0, 0, sw, sh)
      ctx.drawImage(artwork, 0, 0, sw, sh)
      const pixels = ctx.getImageData(0, 0, sw, sh).data
      const totalH = Math.max(1, core.printTemplateTotalHeightMm(tpl))
      const totalW = Math.max(1, core.printTemplateTotalWidthMm(tpl))
      const marginRatio = Math.max(0.02, Math.min(0.12, (tpl.bleed_mm || 3.5) / totalH))
      const punchHole = tpl.punch_hole_mm
        ? {
            cxNorm: 0.5,
            cyNorm: (tpl.bleed_mm + tpl.punch_hole_mm.offset_top_mm) / totalH,
            radiusNorm: Math.max(tpl.punch_hole_mm.diameter_mm, 3) / Math.min(totalW, totalH),
          }
        : null
      const extracted = core.extractDieCutContour(pixels, sw, sh, {
        marginRatio,
        gridSize: 128,
        includeStandeeTab: Boolean(tpl.standee_slot_mm),
        tabWidthRatio: tpl.standee_slot_mm ? Math.max(0.18, Math.min(0.55, tpl.standee_slot_mm.width_mm / totalW)) : 0.36,
        punchHole,
      })
      if (seq !== dieCutSeq)
        return
      acrylicDieCutPath.value = extracted
        ? core.buildDieCutSvgPath(extracted.pointsNorm, [vp.documentWidth, vp.documentHeight])
        : null
    }
    catch {
      if (seq === dieCutSeq)
        acrylicDieCutPath.value = null
    }
  }

  watch(
    [
      options.activePrintTemplate,
      options.navigatorThumbnail,
      acrylicDieCutEnabled,
      () => options.viewport.value?.documentWidth,
      () => options.viewport.value?.documentHeight,
    ],
    () => {
      dieCutSeq += 1
      if (dieCutTimer !== undefined) {
        clearTimeout(dieCutTimer)
        dieCutTimer = undefined
      }
      const tpl = options.activePrintTemplate.value
      if (!tpl || tpl.category !== 'acrylic' || !acrylicDieCutEnabled.value) {
        acrylicDieCutPath.value = null
        return
      }
      dieCutTimer = setTimeout(() => {
        dieCutTimer = undefined
        void refreshAcrylicDieCutPath()
      }, 200)
    },
  )

  onBeforeUnmount(() => {
    dieCutSeq += 1
    if (dieCutTimer !== undefined) {
      clearTimeout(dieCutTimer)
      dieCutTimer = undefined
    }
    dieCutScratchCanvas = null
  })

  return {
    acrylicDieCutEnabled,
    acrylicDieCutPath,
    captureMockupArtwork,
    clearTemplate,
    closeMockup3d,
    mockup3dOpen,
    openMockup3d,
    softProofEnabled,
    toggleAcrylicDieCut,
    toggleGuides,
    toggleMask,
    toggleSoftProof,
  }
}
