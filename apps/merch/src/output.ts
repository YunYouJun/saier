import type { OutputKind } from './render'
import type { Design } from './workshop'
import { setPrintPngDpi } from '@saier/print'
import { guideSvg, outputSize, renderSheet } from './render'

export const formats = {
  print: { label: '印刷稿 PNG', hint: '含出血，不含参考线和遮罩', icon: 'i-ph-printer' },
  trim: { label: '成品图 PNG', hint: '按成品轮廓裁切，去除出血', icon: 'i-ph-selection' },
  proof: { label: '校对图 PNG', hint: '保留当前参考线与遮罩', icon: 'i-ph-ruler' },
  svg: { label: '模板线稿 SVG', hint: '全部参考线，不含图片', icon: 'i-ph-bezier-curve' },
  mockup: { label: '样机图 PNG', hint: '保存当前角度与工艺效果', icon: 'i-ph-cube' },
}

/** Applied before the preflight prompt and again at the allocation boundary. */
export function sheetSizeWarning(design: Design, kind: 'print' | 'trim' | 'proof'): string {
  const [w, h] = outputSize(design, kind)
  if (Math.max(w, h) > 8192 || w * h > 32 * 1024 * 1024)
    return `当前尺寸为 ${w} × ${h} px。请降低 DPI 或缩小成品，单边需在 8192 px 内且总像素不超过 3355 万。`
  return ''
}

async function sheetPng(design: Design, kind: 'print' | 'trim' | 'proof'): Promise<Blob> {
  const warning = sheetSizeWarning(design, kind)
  if (warning)
    throw new Error(warning)
  const canvas = document.createElement('canvas')
  try {
    renderSheet(canvas, design, kind)
    const png = await new Promise<Blob | null>(resolve => canvas.toBlob(resolve, 'image/png'))
    if (!png)
      throw new Error('当前设备无法导出此尺寸，请降低 DPI 后重试。')
    const encoded = setPrintPngDpi(new Uint8Array(await png.arrayBuffer()), design.spec.dpi)
    return new Blob([encoded], { type: 'image/png' })
  }
  finally {
    canvas.width = canvas.height = 1
  }
}

/** Browser download adapter. Only render pixels once the user selects an output. */
export async function downloadDesign(design: Design, kind: OutputKind, capture: () => string | null): Promise<void> {
  const stem = design.artwork?.name.replace(/\.[^.]+$/, '') || 'saier'
  const name = `${stem}-${design.spec.id}-${kind}.${kind === 'svg' ? 'svg' : 'png'}`
  if (kind === 'mockup') {
    const data = capture()
    if (!data)
      throw new Error('样机尚未准备好，请稍后重试。')
    download(name, data)
  }
  else {
    const blob = kind === 'svg'
      ? new Blob([guideSvg(design)], { type: 'image/svg+xml' })
      : await sheetPng(design, kind)
    download(name, blob)
  }
}

/** Load the encoder on demand from the entry bundle so the player doesn't preload that bundle again. */
export function loadMovieEncoder(): Promise<typeof import('./motion/video')> {
  return import('./motion/video')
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
