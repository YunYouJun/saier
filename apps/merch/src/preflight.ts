import type { PrintPreflight } from '@saier/print'
import type { Design, MobilePanel } from './workshop'
import { preflightPrint, specAllowsAlphaDieCut } from '@saier/print'
import { sampleArtwork, sheetContour } from './render'

export interface CheckRow {
  name: string
  value: string
  advice: string
  warning: boolean
  panel: Exclude<MobilePanel, 'templates'>
  field?: string
}

export interface Inspection {
  rows: CheckRow[]
  count: number
  summary: string
  confirmSvg: boolean
  automatic: boolean
  canAutoFixBleed: boolean
}

function describe({ resolution, bleed, safe, cut }: PrintPreflight, design: Design): Inspection {
  const { spec } = design
  const { effectivePpi, targetDpi, recommendedDpi, requiredPixels } = resolution
  const cutKind = { automatic: '自动刀模', template: '模板轮廓', fallback: '已回退' }
  const tab = cut.tabWidthMm && spec.standee_slot_mm
    ? `插脚中段约 ${Number(cut.tabWidthMm.toFixed(2))} mm，槽宽 ${spec.standee_slot_mm.width_mm} mm。`
    : ''
  const cutSummary = specAllowsAlphaDieCut(spec) && !design.dieCut
    ? '自动刀模已关闭，将沿模板外框裁切。'
    : '轮廓闭合，未发现自交或越界。'
  const notes = {
    'upsampled': `低于 ${targetDpi} DPI 输出目标。按当前构图，建议换用至少 ${requiredPixels.join(' × ')} px 的原图。`,
    'low-output-dpi': `当前输出 ${targetDpi} DPI，模板建议 ${recommendedDpi} DPI。`,
    'no-contour': '未提取到有效刀线，已回退到模板外框。请使用有透明留边的图片。',
    'invalid': '刀线自交或面积无效。请简化图案轮廓后重试。',
    'outside-sheet': '刀线超出稿件范围。请缩小图案或将图案移回中央。',
    'outside-trim': '刀线超过成品规格框，成品图可能裁掉边缘。请核对留边。',
    'hole': '挂孔触及或超出外轮廓。请缩小孔径或调整孔心距顶。',
    'slot': tab ? `${tab}宽度不匹配，请核对插槽尺寸。` : '插槽超出成品范围或缺少对应插脚。请核对插槽尺寸。',
    'overlap': `图案与${spec.punch_hole_mm ? '挂孔' : '插槽'}重叠，请确认是否需要避让。`,
  }
  const bleedNotes = {
    'missing': `未设置出血，模板建议每侧 ${bleed.recommendedMm} mm。`,
    'small': `模板建议每侧至少 ${bleed.recommendedMm} mm。`,
    'uncovered': '背景未铺满出血线，裁切可能露白。请在图片调整中选择「铺满」。',
    'transparent-edge': '出血线有透明区域。若需满版，请延伸背景。',
    'empty': '成品范围内未检测到有效图案。请检查图片位置和透明度。',
  }
  const safeNotes = {
    'missing': `未留出有效安全区，模板建议 ${safe.recommendedMm} mm。`,
    'small': `模板建议至少 ${safe.recommendedMm} mm。`,
    'small-bottom': `底部建议保留 ${safe.recommendedBottomMm} mm。`,
    'outside': '部分图案超出绿色安全线，请确认主体没有被裁切。',
  }
  // Take the user to the first issue in each row. Fixing a missing margin
  // changes the sheet size, so it takes priority over adjusting the artwork.
  const bleedIssue = bleed.issues[0]
  const adjustCover = bleedIssue === 'uncovered'
  const adjustImage = adjustCover || bleedIssue === 'transparent-edge' || bleedIssue === 'empty'
  const adjustSubject = safe.issues[0] === 'outside'
  const rows: CheckRow[] = [
    {
      name: '有效分辨率',
      value: `${Math.round(effectivePpi)} PPI`,
      advice: resolution.issues.map(code => notes[code]).join('') || `原图像素足够，输出目标为 ${targetDpi} DPI。`,
      warning: !!resolution.issues.length,
      panel: resolution.issues.includes('upsampled') ? 'image' : 'spec',
      field: resolution.issues.includes('upsampled') ? '缩放' : '分辨率',
    },
    {
      name: '出血',
      value: `${bleed.mm} mm`,
      advice: bleed.issues.map(code => bleedNotes[code]).join('')
        || (design.bleedFill !== 'none' && bleed.fullBleed
          ? `已开启${design.bleedFill === 'mirror' ? '镜像' : '边缘'}自动补出血，出血区将自动延展填满。`
          : (bleed.fullBleed ? '背景已覆盖红色出血线。' : '按透明制品检查留边，允许背景留空。')),
      warning: !!bleed.issues.length,
      panel: adjustImage ? 'image' : 'spec',
      field: adjustCover ? '铺满' : adjustImage ? '缩放' : '出血',
    },
    {
      name: '安全边距',
      value: `${safe.mm} mm${spec.safe_margin_bottom_mm == null ? '' : ` · 底部 ${safe.bottomMm} mm`}`,
      advice: safe.issues.map(code => safeNotes[code]).join('') || (safe.checkedSilhouette
        ? '检测到的图案位于绿色安全线内。'
        : '边距符合模板。请确认文字和人脸在绿色安全线内。'),
      warning: !!safe.issues.length,
      panel: adjustSubject ? 'image' : 'spec',
      field: adjustSubject ? '缩放' : safe.issues[0] === 'small-bottom' ? '底部安全边距' : '安全边距',
    },
    {
      name: '刀线',
      value: cutKind[cut.kind],
      advice: cut.issues.map(code => notes[code]).join('') || (tab ? `${tab}请核对加工公差。` : cutSummary),
      warning: !!cut.issues.length,
      panel: cut.issues.some(code => code === 'hole' || code === 'slot') ? 'spec' : 'guides',
      field: cut.issues.includes('hole') ? '孔心距顶' : cut.issues.includes('slot') ? '插槽宽度' : '自动刀模边',
    },
  ]
  const warnings = rows.filter(item => item.warning)
  const first = warnings[0]
  const summary = first ? `${first.name} ${first.value}${warnings.length === 1 ? '' : ` · ${warnings.slice(1).map(i => i.name).join('、')}`}` : '分辨率、出血、安全边距与刀线'
  const canAutoFixBleed = !spec.transparent_background
    && spec.bleed_mm > 0
    && design.bleedFill === 'none'
    && (bleed.issues.includes('uncovered') || bleed.issues.includes('transparent-edge'))
  return {
    rows,
    count: warnings.length,
    automatic: cut.kind === 'automatic',
    summary,
    confirmSvg: !!(cut.issues.length || bleed.issues.includes('missing') || bleed.issues.includes('small')
      || safe.issues.some(i => i !== 'outside')),
    canAutoFixBleed,
  }
}

/** Only called when the export menu is open. Never allocate the full print bitmap. */
export function inspectDesign(design: Design): Inspection {
  try {
    const sample = sampleArtwork(design)
    const report = preflightPrint({
      spec: design.spec,
      transform: design.transform,
      source: design.artwork!.size,
      sample,
      contour: sheetContour(design, sample),
      bleedFill: design.bleedFill,
    })
    return describe(report, design)
  }
  catch {
    const summary = '无法读取预检画布，请手动核对'
    return {
      rows: [{ name: '检查未完成', value: '', advice: summary, warning: true, panel: 'guides' }],
      summary,
      count: 1,
      automatic: false,
      confirmSvg: true,
      canAutoFixBleed: false,
    }
  }
}
