import type { OutputKind } from './render'
import type { Design } from './workshop'
import {
  createZipStore,
  encodeLayeredPsd,
  encodePrintPdf,
  printDeliveryFilename,
  printDeliverySummary,
  printSpecReadme,
  setPrintPngDpi,
} from '@saier/print'
import {
  guideSvg,
  outputSize,
  renderGuidesOnlyCanvas,
  renderSheet,
  renderWhiteInkCanvas,
  sheetContour,
} from './render'

export const formats = {
  print: { label: '印刷稿 PNG', hint: '自动裁切含出血，不含参考线和遮罩', icon: 'i-ph-printer' },
  bundle: { label: '送印打包 ZIP', hint: '一键打包印刷稿、成品图、刀线 SVG 与说明', icon: 'i-ph-package' },
  trim: { label: '成品图 PNG', hint: '按成品轮廓裁切，去除出血', icon: 'i-ph-selection' },
  proof: { label: '校对图 PNG', hint: '保留当前参考线与遮罩', icon: 'i-ph-ruler' },
  svg: { label: '模板线稿 SVG', hint: '全部参考线，不含图片', icon: 'i-ph-bezier-curve' },
  mockup: { label: '样机图 PNG', hint: '保存当前角度与工艺效果', icon: 'i-ph-cube' },
  pdf: { label: '印厂 PDF (RGB)', hint: '含物理出血/成品框，亚克力附刀线页', icon: 'i-ph-file-pdf' },
  pdf_cmyk: { label: '印厂 PDF (CMYK)', hint: 'GCR 300% TAC 分色与物理裁切框', icon: 'i-ph-file-pdf' },
  psd: { label: '分层 PSD (RGB)', hint: '印刷稿 / 白墨 / 隐藏刀模参考层', icon: 'i-ph-stack' },
  psd_cmyk: { label: '分层 PSD (CMYK)', hint: 'CMYK 四色分层，方便印厂微调', icon: 'i-ph-stack' },
} satisfies Record<OutputKind, { label: string, hint: string, icon: string }>

export interface ExportReceipt {
  filename: string
  message: string
}

/** Applied before the preflight prompt and again at the allocation boundary. */
export function sheetSizeWarning(design: Design, kind: 'print' | 'trim' | 'proof'): string {
  const [w, h] = outputSize(design, kind)
  if (Math.max(w, h) > 8192 || w * h > 32 * 1024 * 1024)
    return `当前尺寸为 ${w} × ${h} px。请降低 DPI 或缩小成品，单边需在 8192 px 内且总像素不超过 3355 万。`
  return ''
}

async function canvasToDpiPngBytes(canvas: HTMLCanvasElement, dpi: number): Promise<Uint8Array<ArrayBuffer>> {
  const png = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/png'))
  if (!png)
    throw new Error('当前设备无法导出此尺寸，请降低 DPI 后重试。')
  return setPrintPngDpi(new Uint8Array(await png.arrayBuffer()), dpi)
}

async function sheetPngBytes(design: Design, kind: 'print' | 'trim' | 'proof'): Promise<Uint8Array<ArrayBuffer>> {
  const warning = sheetSizeWarning(design, kind)
  if (warning)
    throw new Error(warning)
  const canvas = document.createElement('canvas')
  try {
    renderSheet(canvas, design, kind)
    return await canvasToDpiPngBytes(canvas, design.spec.dpi)
  }
  finally {
    canvas.width = canvas.height = 1
  }
}

async function sheetPng(design: Design, kind: 'print' | 'trim' | 'proof'): Promise<Blob> {
  return new Blob([await sheetPngBytes(design, kind)], { type: 'image/png' })
}

function captureCanvasRgba(design: Design, kind: 'print'): { width: number, height: number, data: Uint8ClampedArray } {
  const warning = sheetSizeWarning(design, kind)
  if (warning)
    throw new Error(warning)
  const canvas = document.createElement('canvas')
  try {
    renderSheet(canvas, design, kind)
    const ctx = canvas.getContext('2d')
    if (!ctx)
      throw new Error('画布空间不足，请降低分辨率后重试。')
    const img = ctx.getImageData(0, 0, canvas.width, canvas.height)
    return { width: canvas.width, height: canvas.height, data: img.data }
  }
  finally {
    canvas.width = canvas.height = 1
  }
}

function readCanvasRgba(canvas: HTMLCanvasElement): Uint8ClampedArray {
  try {
    const ctx = canvas.getContext('2d')
    if (!ctx)
      throw new Error('画布空间不足，请降低分辨率后重试。')
    return ctx.getImageData(0, 0, canvas.width, canvas.height).data
  }
  finally {
    canvas.width = canvas.height = 1
  }
}

/** Browser download adapter. Only render pixels once the user selects an output. */
export async function downloadDesign(design: Design, kind: OutputKind, capture: () => string | null): Promise<ExportReceipt> {
  const stem = design.artwork?.name.replace(/\.[^.]+$/, '') || 'saier'
  const filename = printDeliveryFilename(stem, design.spec, kind)
  const summary = printDeliverySummary(design.spec)

  if (kind === 'mockup') {
    const data = capture()
    if (!data)
      throw new Error('样机尚未准备好，请稍后重试。')
    download(filename, data)
    return { filename, message: `已保存 3D 样机图：${filename}` }
  }

  if (kind === 'svg') {
    download(filename, new Blob([guideSvg(design)], { type: 'image/svg+xml' }))
    return { filename, message: `已保存刀模参考线（${summary.totalLabel}）：${filename}` }
  }

  if (kind === 'bundle') {
    const warning = sheetSizeWarning(design, 'print')
    if (warning)
      throw new Error(warning)
    const printBytes = await sheetPngBytes(design, 'print')
    const trimBytes = await sheetPngBytes(design, 'trim')
    const svgText = guideSvg(design)
    const svgBytes = new TextEncoder().encode(svgText)
    const printName = printDeliveryFilename(stem, design.spec, 'print')
    const trimName = printDeliveryFilename(stem, design.spec, 'trim')
    const svgName = printDeliveryFilename(stem, design.spec, 'svg')
    const entries: { name: string, data: Uint8Array }[] = [
      { name: printName, data: printBytes },
      { name: trimName, data: trimBytes },
      { name: svgName, data: svgBytes },
    ]
    const includeWhiteInk = design.spec.category === 'acrylic' && Boolean(design.artwork?.hasTransparency)
    if (includeWhiteInk) {
      const whiteCanvas = renderWhiteInkCanvas(design)
      try {
        const whiteBytes = await canvasToDpiPngBytes(whiteCanvas, design.spec.dpi)
        entries.push({ name: printDeliveryFilename(stem, design.spec, 'white_ink'), data: whiteBytes })
      }
      finally {
        whiteCanvas.width = whiteCanvas.height = 1
      }
    }
    const readmeName = '送印说明.txt'
    const hasContour = Boolean(sheetContour(design))
    const readme = printSpecReadme(design.spec, {
      bleedFill: design.bleedFill,
      hasWhiteInk: includeWhiteInk,
      hasContour,
      files: [...entries.map(e => e.name), readmeName],
    })
    entries.push({ name: readmeName, data: new TextEncoder().encode(readme) })
    download(filename, new Blob([createZipStore(entries)], { type: 'application/zip' }))
    return {
      filename,
      message: `已保存送印包（${summary.totalLabel} · ${summary.pixelLabel} · ${summary.dpiLabel}${includeWhiteInk ? ' · 含白墨层' : ''}）`,
    }
  }

  if (kind === 'pdf' || kind === 'pdf_cmyk') {
    const colorMode = kind === 'pdf_cmyk' ? 'cmyk' : 'rgb'
    const { width, height, data } = captureCanvasRgba(design, 'print')
    const contour = sheetContour(design)
    const bytes = await encodePrintPdf({
      spec: design.spec,
      width,
      height,
      rgba: data,
      colorMode,
      contourPointsNorm: contour?.pointsNorm ?? null,
    })
    download(filename, new Blob([bytes], { type: 'application/pdf' }))
    return {
      filename,
      message: `已保存印厂 ${colorMode.toUpperCase()} PDF（${summary.totalLabel} · ${summary.dpiLabel}）`,
    }
  }

  if (kind === 'psd' || kind === 'psd_cmyk') {
    const colorMode = kind === 'psd_cmyk' ? 'cmyk' : 'rgb'
    const { width, height, data: printRgba } = captureCanvasRgba(design, 'print')
    const layers: { name: string, rgba: Uint8ClampedArray, visible: boolean }[] = [
      { name: '印刷稿（含出血）', rgba: printRgba, visible: true },
    ]
    if (design.spec.category === 'acrylic' && design.artwork?.hasTransparency)
      layers.push({ name: '白墨层（自动生成）', rgba: readCanvasRgba(renderWhiteInkCanvas(design)), visible: true })
    layers.push({ name: '刀模与裁切参考', rgba: readCanvasRgba(renderGuidesOnlyCanvas(design)), visible: false })
    const bytes = encodeLayeredPsd({
      width,
      height,
      dpi: design.spec.dpi,
      colorMode,
      layers,
      compositeRgba: printRgba,
    })
    download(filename, new Blob([bytes], { type: 'image/vnd.adobe.photoshop' }))
    return {
      filename,
      message: `已保存分层 ${colorMode.toUpperCase()} PSD（${layers.length} 个图层 · ${summary.totalLabel} · ${summary.dpiLabel}）`,
    }
  }

  const blob = await sheetPng(design, kind)
  download(filename, blob)
  if (kind === 'print') {
    return {
      filename,
      message: `已保存送印稿（已自动裁切为 ${summary.totalLabel} · ${summary.pixelLabel} · ${summary.dpiLabel}），可直接发给印厂`,
    }
  }
  if (kind === 'trim') {
    return {
      filename,
      message: `已保存成品图（${summary.trimLabel} · ${summary.trimPixels.join(' × ')} px · ${summary.dpiLabel}）`,
    }
  }
  return { filename, message: `已保存校对图（${summary.totalLabel} · ${summary.dpiLabel}）` }
}

/** Load the encoder on demand from the entry bundle so the player doesn't preload that bundle again. */
export function loadMovieEncoder(): Promise<typeof import('./motion/video')> {
  return import('./motion/video')
}

export function loadMockupVideoEncoder(): Promise<typeof import('./mockup3d/video')> {
  return import('./mockup3d/video')
}

/** Save a local asset and give the browser time to start reading its object URL. */
export function download(name: string, data: string | Blob): void {
  const link = document.createElement('a')
  link.download = name
  link.href = typeof data === 'string' ? data : URL.createObjectURL(data)
  if (typeof data !== 'string')
    setTimeout(() => URL.revokeObjectURL(link.href), 30000)
  link.click()
}
