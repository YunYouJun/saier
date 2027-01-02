import type { PrintTemplateSpec } from './printTemplate'
import { printTemplatePixelSize } from './artwork'
import { printTemplateTotalHeightMm, printTemplateTotalWidthMm } from './printTemplate'

/** Optional automatic bleed extension applied before export/preview. */
export type BleedFillMode = 'none' | 'mirror' | 'edge'

/** All supported flat/delivery/prepress export kinds across Web and native shells. */
export type PrintDeliveryKind
  = | 'print'
    | 'trim'
    | 'proof'
    | 'svg'
    | 'mockup'
    | 'bundle'
    | 'pdf'
    | 'pdf_cmyk'
    | 'psd'
    | 'psd_cmyk'
    | 'white_ink'

/** Human-readable physical and pixel summary for a template's print-ready output. */
export interface PrintDeliverySummary {
  trimWidthMm: number
  trimHeightMm: number
  totalWidthMm: number
  totalHeightMm: number
  bleedMm: number
  dpi: number
  printPixels: [number, number]
  trimPixels: [number, number]
  trimLabel: string
  totalLabel: string
  pixelLabel: string
  dpiLabel: string
  bleedLabel: string
  isAcrylic: boolean
}

function fmtMm(value: number): string {
  const rounded = Math.round(value * 100) / 100
  return Number.isInteger(rounded) ? String(rounded) : String(rounded)
}

function sanitizeSegment(raw: string, fallback: string): string {
  const cleaned = raw
    .trim()
    .replace(/[\\/:*?"<>|]/g, '_')
    .replace(/\s+/g, '')
    .replace(/\.+$/g, '')
    .replace(/_+/g, '_')
  return cleaned || fallback
}

function shortTemplateName(spec: PrintTemplateSpec): string {
  const base = spec.name_zh.split(' (')[0] ?? spec.name_zh
  return sanitizeSegment(base, spec.id)
}

/** Compute exact physical mm and pixel dimensions for print delivery copy & filenames. */
export function printDeliverySummary(spec: PrintTemplateSpec): PrintDeliverySummary {
  const totalWidthMm = printTemplateTotalWidthMm(spec)
  const totalHeightMm = printTemplateTotalHeightMm(spec)
  const spine = spec.spine_width_mm && spec.spine_width_mm > 0 ? spec.spine_width_mm : 0
  const trimWidthMm = spine > 0 ? spec.trim_width_mm * 2 + spine : spec.trim_width_mm
  const trimHeightMm = spec.trim_height_mm
  const printPixels = printTemplatePixelSize(spec)
  const trimPixels = printTemplatePixelSize({ ...spec, bleed_mm: 0 })
  const dpi = Math.round(spec.dpi)
  return {
    trimWidthMm,
    trimHeightMm,
    totalWidthMm,
    totalHeightMm,
    bleedMm: spec.bleed_mm,
    dpi,
    printPixels,
    trimPixels,
    trimLabel: `${fmtMm(trimWidthMm)} × ${fmtMm(trimHeightMm)} mm`,
    totalLabel: `${fmtMm(totalWidthMm)} × ${fmtMm(totalHeightMm)} mm`,
    pixelLabel: `${printPixels[0]} × ${printPixels[1]} px`,
    dpiLabel: `${dpi} DPI`,
    bleedLabel: spec.bleed_mm > 0 ? `含 ${fmtMm(spec.bleed_mm)} mm 出血` : '无出血',
    isAcrylic: spec.category === 'acrylic',
  }
}

/** Build a print-shop-friendly filename that communicates size, bleed, and DPI at a glance. */
export function printDeliveryFilename(
  stem: string,
  spec: PrintTemplateSpec,
  kind: PrintDeliveryKind,
): string {
  const safeStem = sanitizeSegment(stem.replace(/\.[^.]+$/, ''), 'saier')
  const name = shortTemplateName(spec)
  const s = printDeliverySummary(spec)
  const totalTag = `${fmtMm(s.totalWidthMm)}x${fmtMm(s.totalHeightMm)}mm`
  const trimTag = `${fmtMm(s.trimWidthMm)}x${fmtMm(s.trimHeightMm)}mm`
  const bleedTag = s.bleedMm > 0 ? '含出血' : '无出血'

  switch (kind) {
    case 'print':
      return `${safeStem}-${name}-送印稿-${bleedTag}-${totalTag}-${s.dpi}DPI.png`
    case 'trim':
      return `${safeStem}-${name}-成品图-${trimTag}-${s.dpi}DPI.png`
    case 'proof':
      return `${safeStem}-${name}-校对图-${totalTag}-${s.dpi}DPI.png`
    case 'svg':
      return `${safeStem}-${name}-刀模参考线-${totalTag}.svg`
    case 'mockup':
      return `${safeStem}-${name}-3D样机.png`
    case 'bundle':
      return `${safeStem}-${name}-送印包-${totalTag}-${s.dpi}DPI.zip`
    case 'pdf':
      return `${safeStem}-${name}-送印稿-RGB-${totalTag}-${s.dpi}DPI.pdf`
    case 'pdf_cmyk':
      return `${safeStem}-${name}-送印稿-CMYK-${totalTag}-${s.dpi}DPI.pdf`
    case 'psd':
      return `${safeStem}-${name}-分层送印稿-RGB-${totalTag}-${s.dpi}DPI.psd`
    case 'psd_cmyk':
      return `${safeStem}-${name}-分层送印稿-CMYK-${totalTag}-${s.dpi}DPI.psd`
    case 'white_ink':
      return `${safeStem}-${name}-白墨层-${totalTag}-${s.dpi}DPI.png`
  }
}

export interface PrintSpecReadmeOptions {
  bleedFill?: BleedFillMode
  hasWhiteInk?: boolean
  hasContour?: boolean
  files?: readonly string[]
}

/** Generate a UTF-8 BOM Chinese specification note bundled inside the delivery ZIP for print shops. */
export function printSpecReadme(
  spec: PrintTemplateSpec,
  options: PrintSpecReadmeOptions = {},
): string {
  const s = printDeliverySummary(spec)
  const bleedFillLabel = options.bleedFill === 'mirror'
    ? '已启用镜像自动补出血'
    : options.bleedFill === 'edge'
      ? '已启用边缘自动补出血'
      : '未启用（按原图构图裁切）'

  const lines: string[] = [
    '云打样制品工坊 · 送印规格说明',
    '================================',
    `制品模板：${spec.name_zh}（${spec.id}）`,
    `成品尺寸：${s.trimLabel}`,
    `出血设置：${s.bleedMm > 0 ? `每侧 ${fmtMm(s.bleedMm)} mm` : '无出血'}`,
    `含出血总尺寸：${s.totalLabel}`,
    `送印像素尺寸：${s.pixelLabel}`,
    `分辨率元数据：${s.dpiLabel}（已写入 PNG pHYs）`,
    `色彩空间：sRGB（如需 CMYK 印刷，请按印厂 ICC 复核或导出 CMYK PDF/PSD）`,
    `背景模式：${spec.transparent_background ? '透明背景' : '白色不透明背景'}`,
    `自动补出血：${bleedFillLabel}`,
  ]
  if (options.hasWhiteInk)
    lines.push('白墨说明：已附带自动内缩约 0.15 mm 的白墨参考层 PNG，请印厂按工艺复核。')
  if (options.hasContour)
    lines.push('刀线说明：SVG 文件内含物理毫米尺寸的参考线与透明轮廓刀模线（data-role="contour"）。')
  if (options.files?.length) {
    lines.push('', '压缩包文件清单：')
    for (const file of options.files)
      lines.push(`- ${file}`)
  }
  lines.push('', '提示：送印前请与印厂确认裁切误差、材质厚度、挂孔/插槽公差与专色白墨规范。')
  return `\uFEFF${lines.join('\r\n')}\r\n`
}
