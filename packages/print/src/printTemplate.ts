import type { PrintTemplateCatalogMeta } from './printCatalog'
import { BUILTIN_PRINT_CATALOG } from './printCatalog'

/**
 * Cross-platform print & merchandise template specification and deterministic
 * geometry helpers. Mirrors `schemas/print-template.v1.json` and
 * `crates/saier-scene/src/print_template.rs`.
 */

export const PRINT_TEMPLATE_SCHEMA = 'saier.print-template.v1' as const
export const MM_PER_INCH = 25.4

export type PrintTemplateCategory = 'badge' | 'book' | 'acrylic' | 'paper'
export type PrintTemplateShape = 'rect' | 'rounded_rect' | 'circle' | 'heart'
export type PrintGuideRole = 'bleed' | 'trim' | 'safe' | 'fold' | 'punch' | 'slot'
export type PrintCutMode = 'fixed' | 'alpha'
export interface PrintCutPolicy {
  default_mode: PrintCutMode
  allow_alpha: boolean
  margin_mm?: number | null
}
export type PrintSoftProofProfile
  = | 'off'
    | 'japan_color_2001_coated'
    | 'fogra39_coated'
    | 'swop_v2_coated'
    | 'uncoated_newsprint'

export interface PunchHoleSpec {
  offset_top_mm: number
  diameter_mm: number
}

export interface StandeeSlotSpec {
  width_mm: number
  height_mm: number
}

export interface PrintTemplateSpec {
  schema: typeof PRINT_TEMPLATE_SCHEMA
  id: string
  name_zh: string
  name_en: string
  note_zh?: string
  note_en?: string
  category: PrintTemplateCategory
  shape: PrintTemplateShape
  trim_width_mm: number
  trim_height_mm: number
  bleed_mm: number
  safe_margin_mm: number
  safe_margin_bottom_mm?: number | null
  corner_radius_mm: number
  spine_width_mm?: number | null
  punch_hole_mm?: PunchHoleSpec | null
  standee_slot_mm?: StandeeSlotSpec | null
  cut_policy?: PrintCutPolicy | null
  dpi: number
  transparent_background: boolean
  recommended_soft_proof: PrintSoftProofProfile
  visible: boolean
  show_trim_mask: boolean
  mask_opacity: number
}

export interface PrintTemplatePreset {
  spec: PrintTemplateSpec
  recommended_width_px: number
  recommended_height_px: number
  /** Optional catalog-only grouping/search metadata (never serialized inside `spec`). */
  catalog?: PrintTemplateCatalogMeta
}

export interface PrintGuidePath {
  role: PrintGuideRole
  closed: boolean
  points_doc: Array<[number, number]>
}

export interface PrintTemplateGeometry {
  canvas_size: [number, number]
  trim_mask_loop_doc: Array<[number, number]>
  guides: PrintGuidePath[]
}

const VALID_SOFT_PROOF: readonly PrintSoftProofProfile[] = [
  'off',
  'japan_color_2001_coated',
  'fogra39_coated',
  'swop_v2_coated',
  'uncoated_newsprint',
]

function clampFinite(value: number, min: number, max: number, fallback: number): number {
  if (!Number.isFinite(value))
    return fallback
  return Math.min(max, Math.max(min, value))
}

export function mmToPx(mm: number, dpi: number): number {
  if (!Number.isFinite(mm) || !Number.isFinite(dpi) || dpi <= 0)
    return 0
  return (mm * dpi) / MM_PER_INCH
}

export function printTemplateTotalWidthMm(spec: PrintTemplateSpec): number {
  const spine = spec.spine_width_mm && spec.spine_width_mm > 0 ? spec.spine_width_mm : 0
  const contentW = spine > 0 ? spec.trim_width_mm * 2 + spine : spec.trim_width_mm
  return contentW + spec.bleed_mm * 2
}

export function printTemplateTotalHeightMm(spec: PrintTemplateSpec): number {
  return spec.trim_height_mm + spec.bleed_mm * 2
}

/**
 * Resolve the effective cut policy for `spec`, defaulting legacy acrylic specs to alpha die-cut
 * and all other categories (including `paper_clear_card`) to fixed template trim.
 */
export function effectivePrintCutPolicy(spec: PrintTemplateSpec): PrintCutPolicy {
  if (spec.cut_policy) {
    const margin = spec.cut_policy.margin_mm != null && Number.isFinite(spec.cut_policy.margin_mm)
      ? clampFinite(spec.cut_policy.margin_mm, 0.5, 20, 2)
      : undefined
    return {
      default_mode: spec.cut_policy.default_mode === 'alpha' ? 'alpha' : 'fixed',
      allow_alpha: Boolean(spec.cut_policy.allow_alpha),
      ...(margin !== undefined ? { margin_mm: margin } : {}),
    }
  }
  if (spec.category === 'acrylic') {
    return { default_mode: 'alpha', allow_alpha: true }
  }
  return { default_mode: 'fixed', allow_alpha: false }
}

/** Returns `true` if `spec` permits automatic alpha-silhouette die-cut contour extraction. */
export function specAllowsAlphaDieCut(spec: PrintTemplateSpec): boolean {
  return effectivePrintCutPolicy(spec).allow_alpha
}

/** Returns `true` if `spec` is a white-border die-cut paper sticker. */
export function isDieCutSticker(spec: PrintTemplateSpec): boolean {
  return spec.category === 'paper' && specAllowsAlphaDieCut(spec)
}

export function sanitizePrintTemplateSpec(spec: PrintTemplateSpec): PrintTemplateSpec {
  const trimW = clampFinite(spec.trim_width_mm, 5, 2000, 58)
  const trimH = clampFinite(spec.trim_height_mm, 5, 2000, 58)
  const bleed = clampFinite(spec.bleed_mm, 0, 100, 0)
  const safeMax = Math.max(0, Math.min(trimW, trimH) * 0.45)
  const safe = clampFinite(spec.safe_margin_mm, 0, safeMax, 0)
  const safeBottom = spec.safe_margin_bottom_mm != null
    ? clampFinite(spec.safe_margin_bottom_mm, 0, Math.max(0, trimH * 0.45), safe)
    : undefined
  const cornerMax = Math.max(0, Math.min(trimW, trimH) * 0.5)
  const corner = clampFinite(spec.corner_radius_mm, 0, cornerMax, 0)
  const spine = spec.spine_width_mm != null && Number.isFinite(spec.spine_width_mm) && spec.spine_width_mm > 0
    ? clampFinite(spec.spine_width_mm, 0.5, 200, 5)
    : undefined
  const punch = spec.punch_hole_mm
    ? {
        offset_top_mm: clampFinite(spec.punch_hole_mm.offset_top_mm, 0, trimH * 0.5, 4),
        diameter_mm: clampFinite(spec.punch_hole_mm.diameter_mm, 0.5, 100, 3),
      }
    : undefined
  const slot = spec.standee_slot_mm
    ? {
        width_mm: clampFinite(spec.standee_slot_mm.width_mm, 1, trimW, 30),
        height_mm: clampFinite(spec.standee_slot_mm.height_mm, 0.5, 100, 3),
      }
    : undefined
  const cutPolicy = spec.cut_policy
    ? {
        default_mode: (spec.cut_policy.default_mode === 'alpha' ? 'alpha' : 'fixed') as PrintCutMode,
        allow_alpha: Boolean(spec.cut_policy.allow_alpha),
        ...(spec.cut_policy.margin_mm != null && Number.isFinite(spec.cut_policy.margin_mm)
          ? { margin_mm: clampFinite(spec.cut_policy.margin_mm, 0.5, 20, 2) }
          : {}),
      }
    : undefined
  const dpi = clampFinite(spec.dpi, 72, 2400, 350)
  const maskOpacity = clampFinite(spec.mask_opacity, 0, 0.95, 0.42)
  const rawProof = spec.recommended_soft_proof as string
  const normalizedProof = rawProof === 'japan_color2001_coated' ? 'japan_color_2001_coated' : spec.recommended_soft_proof
  const proof = VALID_SOFT_PROOF.includes(normalizedProof)
    ? normalizedProof
    : 'japan_color_2001_coated'

  return {
    schema: PRINT_TEMPLATE_SCHEMA,
    id: spec.id.trim() || 'custom_print',
    name_zh: spec.name_zh.trim() || '自定义制品',
    name_en: spec.name_en.trim() || 'Custom Print',
    ...(spec.note_zh ? { note_zh: spec.note_zh.trim() } : {}),
    ...(spec.note_en ? { note_en: spec.note_en.trim() } : {}),
    category: spec.category,
    shape: spec.shape,
    trim_width_mm: trimW,
    trim_height_mm: trimH,
    bleed_mm: bleed,
    safe_margin_mm: safe,
    ...(safeBottom !== undefined ? { safe_margin_bottom_mm: safeBottom } : {}),
    corner_radius_mm: corner,
    ...(spine !== undefined ? { spine_width_mm: spine } : {}),
    ...(punch !== undefined ? { punch_hole_mm: punch } : {}),
    ...(slot !== undefined ? { standee_slot_mm: slot } : {}),
    ...(cutPolicy !== undefined ? { cut_policy: cutPolicy } : {}),
    dpi,
    transparent_background: Boolean(spec.transparent_background),
    recommended_soft_proof: proof,
    visible: Boolean(spec.visible),
    show_trim_mask: Boolean(spec.show_trim_mask),
    mask_opacity: maskOpacity,
  }
}

export function resolvePrintTemplateCanvasSize(
  spec: PrintTemplateSpec,
  maxDim = 8192,
): [number, number] {
  const s = sanitizePrintTemplateSpec(spec)
  const limit = Math.max(64, maxDim)
  const w = Math.round(clampFinite(mmToPx(printTemplateTotalWidthMm(s), s.dpi), 64, limit, 1024))
  const h = Math.round(clampFinite(mmToPx(printTemplateTotalHeightMm(s), s.dpi), 64, limit, 1024))
  return [w, h]
}

function makePreset(input: Omit<PrintTemplateSpec, 'schema' | 'visible' | 'mask_opacity'>): PrintTemplatePreset {
  const spec = sanitizePrintTemplateSpec({
    ...input,
    schema: PRINT_TEMPLATE_SCHEMA,
    visible: true,
    mask_opacity: 0.42,
  })
  const [recommended_width_px, recommended_height_px] = resolvePrintTemplateCanvasSize(spec, 16384)
  const catalog = BUILTIN_PRINT_CATALOG[spec.id]
  return catalog
    ? { spec, recommended_width_px, recommended_height_px, catalog }
    : { spec, recommended_width_px, recommended_height_px }
}

/**
 * Canonical 28 built-in merchandise/print templates mirroring Rust `builtin_print_templates()`.
 */
export const BUILTIN_PRINT_TEMPLATES: readonly PrintTemplatePreset[] = [
  // === 1. Badge / Can Badge (6) ===
  makePreset({
    id: 'badge_58_circle',
    name_zh: '58mm 圆形吧唧',
    name_en: '58mm Round Badge',
    note_zh: '含 6mm 卷边出血与 5mm 安全区，适合头像/半身',
    note_en: '6mm wrap bleed + 5mm inner safe zone',
    category: 'badge',
    shape: 'circle',
    trim_width_mm: 58,
    trim_height_mm: 58,
    bleed_mm: 6,
    safe_margin_mm: 5,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  makePreset({
    id: 'badge_44_circle',
    name_zh: '44mm 小圆吧唧',
    name_en: '44mm Mini Round Badge',
    note_zh: '小巧马口铁圆章，含 5.5mm 卷边出血与 4mm 安全区',
    note_en: 'Compact round badge, 5.5mm wrap bleed + 4mm safe zone',
    category: 'badge',
    shape: 'circle',
    trim_width_mm: 44,
    trim_height_mm: 44,
    bleed_mm: 5.5,
    safe_margin_mm: 4,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  makePreset({
    id: 'badge_75_circle',
    name_zh: '75mm 大圆吧唧',
    name_en: '75mm Round Badge',
    note_zh: '含 6.5mm 卷边出血与 6mm 安全区，大尺寸双人/精致柄',
    note_en: '6.5mm wrap bleed + 6mm inner safe zone',
    category: 'badge',
    shape: 'circle',
    trim_width_mm: 75,
    trim_height_mm: 75,
    bleed_mm: 6.5,
    safe_margin_mm: 6,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  makePreset({
    id: 'badge_65x40_rect',
    name_zh: '65×40mm 长方吧唧',
    name_en: '65×40mm Rect Badge',
    note_zh: '圆角矩形徽章，含 6mm 包边出血与 4mm 安全区',
    note_en: 'Rounded rectangle badge, 6mm wrap + 4mm safe',
    category: 'badge',
    shape: 'rounded_rect',
    trim_width_mm: 65,
    trim_height_mm: 40,
    bleed_mm: 6,
    safe_margin_mm: 4,
    corner_radius_mm: 4,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  makePreset({
    id: 'badge_58_square',
    name_zh: '58×58mm 方形吧唧',
    name_en: '58×58mm Square Badge',
    note_zh: '圆角方形徽章，含 6mm 包边出血与 5mm 安全区',
    note_en: 'Rounded square badge, 6mm wrap + 5mm safe',
    category: 'badge',
    shape: 'rounded_rect',
    trim_width_mm: 58,
    trim_height_mm: 58,
    bleed_mm: 6,
    safe_margin_mm: 5,
    corner_radius_mm: 5,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  makePreset({
    id: 'badge_57x52_heart',
    name_zh: '57×52mm 心形吧唧',
    name_en: '57×52mm Heart Badge',
    note_zh: '含 6mm 包边出血与 5mm 内缩安全区，建议居中构图',
    note_en: 'Heart wrap bleed 6mm + 5mm safe contour',
    category: 'badge',
    shape: 'heart',
    trim_width_mm: 57,
    trim_height_mm: 52,
    bleed_mm: 6,
    safe_margin_mm: 5,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  // === 2. Book / Doujinshi (7) ===
  makePreset({
    id: 'book_b5_color_page',
    name_zh: 'B5 彩页单页',
    name_en: 'B5 Color Page',
    note_zh: 'JIS B5 182×257mm + 3mm 出血，350 DPI 彩印',
    note_en: 'JIS B5 182×257mm + 3mm bleed at 350 DPI',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 182,
    trim_height_mm: 257,
    bleed_mm: 3,
    safe_margin_mm: 12,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'book_b5_manga_600',
    name_zh: 'B5 漫画黑白内页',
    name_en: 'B5 Manga Page (600 DPI)',
    note_zh: 'JIS B5 600 DPI 线稿/网点规格，含 15mm 版心安全区',
    note_en: 'JIS B5 600 DPI for crisp inks & screentones',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 182,
    trim_height_mm: 257,
    bleed_mm: 3,
    safe_margin_mm: 15,
    corner_radius_mm: 0,
    dpi: 600,
    transparent_background: false,
    recommended_soft_proof: 'off',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'book_b5_cover_spread',
    name_zh: 'B5 封面展开（含书脊）',
    name_en: 'B5 Cover Spread',
    note_zh: '封底 + 可调书脊(默认 5mm) + 封面 + 3mm 出血',
    note_en: 'Back + adjustable spine (5mm) + Front + 3mm bleed',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 182,
    trim_height_mm: 257,
    bleed_mm: 3,
    safe_margin_mm: 10,
    corner_radius_mm: 0,
    spine_width_mm: 5,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'book_a5_page',
    name_zh: 'A5 内页单页',
    name_en: 'A5 Inner Page',
    note_zh: 'ISO A5 148×210mm + 3mm 出血，轻小说/小册子常用',
    note_en: 'ISO A5 148×210mm + 3mm bleed at 350 DPI',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 148,
    trim_height_mm: 210,
    bleed_mm: 3,
    safe_margin_mm: 10,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'book_a5_cover_spread',
    name_zh: 'A5 封面展开（含书脊）',
    name_en: 'A5 Cover Spread',
    note_zh: '封底 + 可调书脊(默认 5mm) + 封面 + 3mm 出血',
    note_en: 'Back + adjustable spine (5mm) + Front + 3mm bleed',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 148,
    trim_height_mm: 210,
    bleed_mm: 3,
    safe_margin_mm: 10,
    corner_radius_mm: 0,
    spine_width_mm: 5,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'book_a4_artbook',
    name_zh: 'A4 画集单页',
    name_en: 'A4 Artbook Page',
    note_zh: 'ISO A4 210×297mm + 3mm 出血，350 DPI 高清画册',
    note_en: 'ISO A4 210×297mm + 3mm bleed at 350 DPI',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 210,
    trim_height_mm: 297,
    bleed_mm: 3,
    safe_margin_mm: 12,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'book_16k_page',
    name_zh: '16开 内页单页',
    name_en: '16K Inner Page',
    note_zh: '国内常见 16开 185×260mm + 3mm 出血',
    note_en: '16K 185×260mm + 3mm bleed at 350 DPI',
    category: 'book',
    shape: 'rect',
    trim_width_mm: 185,
    trim_height_mm: 260,
    bleed_mm: 3,
    safe_margin_mm: 12,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  // === 3. Acrylic Standees & Keychains (4) ===
  makePreset({
    id: 'acrylic_standee_10cm',
    name_zh: '10cm 亚克力立牌',
    name_en: '10cm Acrylic Standee',
    note_zh: '默认透明底，70×100mm 比例框 + 底部插槽参考',
    note_en: 'Transparent BG, 70×100mm + bottom slot guide',
    category: 'acrylic',
    shape: 'rect',
    trim_width_mm: 70,
    trim_height_mm: 100,
    bleed_mm: 4,
    safe_margin_mm: 3,
    corner_radius_mm: 0,
    standee_slot_mm: { width_mm: 24, height_mm: 3 },
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'acrylic_standee_15cm',
    name_zh: '15cm 亚克力立牌',
    name_en: '15cm Acrylic Standee',
    note_zh: '默认透明底，100×150mm 比例框 + 底部插槽参考',
    note_en: 'Transparent BG, 100×150mm + bottom slot guide',
    category: 'acrylic',
    shape: 'rect',
    trim_width_mm: 100,
    trim_height_mm: 150,
    bleed_mm: 5,
    safe_margin_mm: 4,
    corner_radius_mm: 0,
    standee_slot_mm: { width_mm: 30, height_mm: 3.5 },
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'acrylic_standee_18cm',
    name_zh: '18cm 大立牌',
    name_en: '18cm Acrylic Standee',
    note_zh: '默认透明底，120×180mm 大尺寸比例框 + 底部插槽',
    note_en: 'Transparent BG, 120×180mm + bottom slot guide',
    category: 'acrylic',
    shape: 'rect',
    trim_width_mm: 120,
    trim_height_mm: 180,
    bleed_mm: 5,
    safe_margin_mm: 5,
    corner_radius_mm: 0,
    standee_slot_mm: { width_mm: 36, height_mm: 4 },
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'acrylic_keychain_5cm',
    name_zh: '5cm 亚克力挂件',
    name_en: '5cm Acrylic Keychain',
    note_zh: '默认透明底，45×50mm + 顶部 Ø3mm 挂孔参考（适配自动刀模）',
    note_en: 'Transparent BG, 45×50mm + top Ø3mm punch hole',
    category: 'acrylic',
    shape: 'rounded_rect',
    trim_width_mm: 45,
    trim_height_mm: 50,
    bleed_mm: 3,
    safe_margin_mm: 3,
    corner_radius_mm: 4,
    punch_hole_mm: { offset_top_mm: 6.5, diameter_mm: 3 },
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'acrylic_keychain_6cm',
    name_zh: '6cm 亚克力挂件',
    name_en: '6cm Acrylic Keychain',
    note_zh: '默认透明底，50×60mm + 顶部 Ø3mm 挂孔参考',
    note_en: 'Transparent BG, 50×60mm + top Ø3mm punch hole',
    category: 'acrylic',
    shape: 'rounded_rect',
    trim_width_mm: 50,
    trim_height_mm: 60,
    bleed_mm: 4,
    safe_margin_mm: 3,
    corner_radius_mm: 4,
    punch_hole_mm: { offset_top_mm: 4.5, diameter_mm: 3 },
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'acrylic_keychain_8cm',
    name_zh: '8cm 大亚克力挂件',
    name_en: '8cm Large Acrylic Keychain',
    note_zh: '默认透明底，65×80mm + 顶部 Ø3mm 挂孔参考（适配自动刀模）',
    note_en: 'Transparent BG, 65×80mm + top Ø3mm punch hole',
    category: 'acrylic',
    shape: 'rounded_rect',
    trim_width_mm: 65,
    trim_height_mm: 80,
    bleed_mm: 4,
    safe_margin_mm: 4,
    corner_radius_mm: 5,
    punch_hole_mm: { offset_top_mm: 8, diameter_mm: 3 },
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  // === 4. Paper Goods / Cards / Tickets (7) ===
  makePreset({
    id: 'paper_postcard',
    name_zh: '明信片 (100×148mm)',
    name_en: 'Postcard (100×148mm)',
    note_zh: '标准日规/常见明信片，3mm 出血 + 5mm 安全区',
    note_en: 'Standard 100×148mm postcard, 3mm bleed',
    category: 'paper',
    shape: 'rect',
    trim_width_mm: 100,
    trim_height_mm: 148,
    bleed_mm: 3,
    safe_margin_mm: 5,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_shikishi_small',
    name_zh: '小色纸 (120×135mm)',
    name_en: 'Mini Shikishi (120×135mm)',
    note_zh: '常见包边色纸尺寸，含 3mm 出血与 6mm 安全区',
    note_en: 'Mini shikishi board, 3mm bleed + 6mm safe',
    category: 'paper',
    shape: 'rect',
    trim_width_mm: 120,
    trim_height_mm: 135,
    bleed_mm: 3,
    safe_margin_mm: 6,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_shikishi_long',
    name_zh: '长条色纸 (140×210mm)',
    name_en: 'Long Shikishi (140×210mm)',
    note_zh: '竖幅展示色纸，含 3mm 出血与 6mm 安全区',
    note_en: 'Long shikishi board, 3mm bleed + 6mm safe',
    category: 'paper',
    shape: 'rect',
    trim_width_mm: 140,
    trim_height_mm: 210,
    bleed_mm: 3,
    safe_margin_mm: 6,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_polaroid',
    name_zh: '拍立得相卡 (54×86mm)',
    name_en: 'Polaroid Card (54×86mm)',
    note_zh: '圆角拍立得比例，含底部 16mm 宽白边安全参考',
    note_en: '54×86mm with 16mm Polaroid bottom border guide',
    category: 'paper',
    shape: 'rounded_rect',
    trim_width_mm: 54,
    trim_height_mm: 86,
    bleed_mm: 2,
    safe_margin_mm: 4,
    safe_margin_bottom_mm: 16,
    corner_radius_mm: 2,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_photocard_55x85',
    name_zh: '饭制小卡 (55×85mm)',
    name_en: 'Photocard (55×85mm)',
    note_zh: '标准圆角饭制小卡，含 2mm 出血与 4mm 安全区',
    note_en: '55×85mm rounded photocard, 2mm bleed + 4mm safe',
    category: 'paper',
    shape: 'rounded_rect',
    trim_width_mm: 55,
    trim_height_mm: 85,
    bleed_mm: 2,
    safe_margin_mm: 4,
    corner_radius_mm: 3,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_clear_card',
    name_zh: '圆角透卡 (63×88mm)',
    name_en: 'Clear Card (63×88mm)',
    note_zh: '默认透明底，标准圆角卡牌比例 + 外围裁切遮罩',
    note_en: 'Transparent BG, 63×88mm rounded card + mask',
    category: 'paper',
    shape: 'rounded_rect',
    trim_width_mm: 63,
    trim_height_mm: 88,
    bleed_mm: 2,
    safe_margin_mm: 4,
    corner_radius_mm: 3,
    dpi: 350,
    transparent_background: true,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: true,
  }),
  makePreset({
    id: 'paper_laser_ticket',
    name_zh: '镭射票 / 票根 (70×200mm)',
    name_en: 'Laser Ticket (70×200mm)',
    note_zh: '长条票根规格，含 3mm 出血与 5mm 安全区',
    note_en: 'Long ticket 70×200mm, 3mm bleed + 5mm safe',
    category: 'paper',
    shape: 'rect',
    trim_width_mm: 70,
    trim_height_mm: 200,
    bleed_mm: 3,
    safe_margin_mm: 5,
    corner_radius_mm: 0,
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_sticker_5cm',
    name_zh: '5cm 模切贴纸',
    name_en: '5cm Die-Cut Sticker',
    note_zh: '白底随形模切贴纸，50×50mm，默认 2mm 等宽白边（支持 1/2/3mm）',
    note_en: 'White vinyl die-cut sticker, 50×50mm, uniform 2mm border',
    category: 'paper',
    shape: 'rounded_rect',
    trim_width_mm: 50,
    trim_height_mm: 50,
    bleed_mm: 2,
    safe_margin_mm: 3,
    corner_radius_mm: 4,
    cut_policy: { default_mode: 'alpha', allow_alpha: true, margin_mm: 2 },
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
  makePreset({
    id: 'paper_sticker_7cm',
    name_zh: '7cm 模切贴纸',
    name_en: '7cm Die-Cut Sticker',
    note_zh: '白底随形模切贴纸，70×70mm，默认 2mm 等宽白边（支持 1/2/3mm）',
    note_en: 'White vinyl die-cut sticker, 70×70mm, uniform 2mm border',
    category: 'paper',
    shape: 'rounded_rect',
    trim_width_mm: 70,
    trim_height_mm: 70,
    bleed_mm: 2,
    safe_margin_mm: 4,
    corner_radius_mm: 5,
    cut_policy: { default_mode: 'alpha', allow_alpha: true, margin_mm: 2 },
    dpi: 350,
    transparent_background: false,
    recommended_soft_proof: 'japan_color_2001_coated',
    show_trim_mask: false,
  }),
]

export function buildPrintTemplateGeometry(
  spec: PrintTemplateSpec,
  canvasSize: [number, number],
): PrintTemplateGeometry {
  const s = sanitizePrintTemplateSpec(spec)
  const w = Math.max(1, canvasSize[0])
  const h = Math.max(1, canvasSize[1])
  const totalW = Math.max(1, printTemplateTotalWidthMm(s))
  const totalH = Math.max(1, printTemplateTotalHeightMm(s))
  const sx = w / totalW
  const sy = h / totalH
  const px = (mm: number) => mm * sx
  const py = (mm: number) => mm * sy

  const bleedX = px(s.bleed_mm)
  const bleedY = py(s.bleed_mm)
  const trimX = bleedX
  const trimY = bleedY
  const trimW = Math.max(1, w - bleedX * 2)
  const trimH = Math.max(1, h - bleedY * 2)
  const cornerRx = px(s.corner_radius_mm)
  const cornerRy = py(s.corner_radius_mm)

  const shapeLoop = (
    x: number,
    y: number,
    rw: number,
    rh: number,
    rx: number,
    ry: number,
  ): Array<[number, number]> => {
    switch (s.shape) {
      case 'rect':
        return rectLoop(x, y, rw, rh)
      case 'rounded_rect':
        return roundedRectLoop(x, y, rw, rh, rx, ry, 12)
      case 'circle':
        return ellipseLoop(x + rw * 0.5, y + rh * 0.5, rw * 0.5, rh * 0.5, 64)
      case 'heart':
        return heartLoop(x, y, rw, rh, 96)
    }
  }

  const guides: PrintGuidePath[] = [
    {
      role: 'bleed',
      closed: true,
      points_doc: shapeLoop(0, 0, w, h, cornerRx + bleedX, cornerRy + bleedY),
    },
  ]

  const trimLoop = shapeLoop(trimX, trimY, trimW, trimH, cornerRx, cornerRy)
  guides.push({
    role: 'trim',
    closed: true,
    points_doc: trimLoop,
  })

  if (s.spine_width_mm && s.spine_width_mm > 0) {
    const singlePageW = px(s.trim_width_mm)
    const spineW = px(s.spine_width_mm)
    const foldLeft = trimX + singlePageW
    const foldRight = foldLeft + spineW
    const foldCenter = (foldLeft + foldRight) * 0.5

    guides.push({ role: 'fold', closed: false, points_doc: [[foldLeft, 0], [foldLeft, h]] })
    guides.push({ role: 'fold', closed: false, points_doc: [[foldRight, 0], [foldRight, h]] })
    guides.push({ role: 'fold', closed: false, points_doc: [[foldCenter, 0], [foldCenter, h]] })

    const safeX = px(s.safe_margin_mm)
    const safeTop = py(s.safe_margin_mm)
    const safeBottom = py(s.safe_margin_bottom_mm ?? s.safe_margin_mm)
    const leftW = Math.max(1, singlePageW - safeX * 2)
    const safeH = Math.max(1, trimH - safeTop - safeBottom)
    if (leftW > 2 && safeH > 2) {
      guides.push({ role: 'safe', closed: true, points_doc: rectLoop(trimX + safeX, trimY + safeTop, leftW, safeH) })
      guides.push({ role: 'safe', closed: true, points_doc: rectLoop(foldRight + safeX, trimY + safeTop, leftW, safeH) })
    }
  }
  else if (s.safe_margin_mm > 0 || (s.safe_margin_bottom_mm ?? 0) > 0) {
    const safeX = px(s.safe_margin_mm)
    const safeTop = py(s.safe_margin_mm)
    const safeBottom = py(s.safe_margin_bottom_mm ?? s.safe_margin_mm)
    const safeW = trimW - safeX * 2
    const safeH = trimH - safeTop - safeBottom
    if (safeW > 2 && safeH > 2) {
      guides.push({
        role: 'safe',
        closed: true,
        points_doc: shapeLoop(
          trimX + safeX,
          trimY + safeTop,
          safeW,
          safeH,
          Math.max(0, cornerRx - safeX),
          Math.max(0, cornerRy - safeTop),
        ),
      })
    }
  }

  if (s.punch_hole_mm) {
    const cx = trimX + trimW * 0.5
    const cy = trimY + py(s.punch_hole_mm.offset_top_mm)
    guides.push({
      role: 'punch',
      closed: true,
      points_doc: ellipseLoop(
        cx,
        cy,
        Math.max(1, px(s.punch_hole_mm.diameter_mm * 0.5)),
        Math.max(1, py(s.punch_hole_mm.diameter_mm * 0.5)),
        32,
      ),
    })
  }

  if (s.standee_slot_mm) {
    const sw = Math.max(2, px(s.standee_slot_mm.width_mm))
    const sh = Math.max(2, py(s.standee_slot_mm.height_mm))
    guides.push({
      role: 'slot',
      closed: true,
      points_doc: rectLoop(trimX + (trimW - sw) * 0.5, trimY + trimH - sh, sw, sh),
    })
  }

  return {
    canvas_size: [w, h],
    trim_mask_loop_doc: trimLoop,
    guides,
  }
}

export function pointsToSvgPath(points: ReadonlyArray<[number, number]>, closed: boolean): string {
  if (!points.length)
    return ''
  const [first, ...rest] = points
  const cmds = [`M ${first![0].toFixed(2)} ${first![1].toFixed(2)}`]
  for (const pt of rest)
    cmds.push(`L ${pt[0].toFixed(2)} ${pt[1].toFixed(2)}`)
  if (closed)
    cmds.push('Z')
  return cmds.join(' ')
}

export function buildPrintTemplateSvgData(
  spec: PrintTemplateSpec,
  canvasSize: [number, number],
): {
  maskPath: string
  guides: Array<{ role: PrintGuideRole, d: string }>
} {
  const geom = buildPrintTemplateGeometry(spec, canvasSize)
  const [w, h] = geom.canvas_size
  const outer = pointsToSvgPath(rectLoop(0, 0, w, h), true)
  const inner = pointsToSvgPath(geom.trim_mask_loop_doc, true)
  return {
    maskPath: `${outer} ${inner}`,
    guides: geom.guides.map(g => ({
      role: g.role,
      d: pointsToSvgPath(g.points_doc, g.closed),
    })),
  }
}

function rectLoop(x: number, y: number, w: number, h: number): Array<[number, number]> {
  return [[x, y], [x + w, y], [x + w, y + h], [x, y + h]]
}

function roundedRectLoop(
  x: number,
  y: number,
  w: number,
  h: number,
  rxIn: number,
  ryIn: number,
  segsPerCorner: number,
): Array<[number, number]> {
  const rx = Math.min(Math.max(0, rxIn), w * 0.5)
  const ry = Math.min(Math.max(0, ryIn), h * 0.5)
  if (rx <= 0.1 || ry <= 0.1)
    return rectLoop(x, y, w, h)
  const corners: Array<[number, number, number, number]> = [
    [x + w - rx, y + ry, -Math.PI * 0.5, 0],
    [x + w - rx, y + h - ry, 0, Math.PI * 0.5],
    [x + rx, y + h - ry, Math.PI * 0.5, Math.PI],
    [x + rx, y + ry, Math.PI, Math.PI * 1.5],
  ]
  const pts: Array<[number, number]> = []
  for (const [cx, cy, a0, a1] of corners) {
    for (let i = 0; i <= segsPerCorner; i++) {
      const a = a0 + ((a1 - a0) * i) / segsPerCorner
      pts.push([cx + rx * Math.cos(a), cy + ry * Math.sin(a)])
    }
  }
  return pts
}

function ellipseLoop(
  cx: number,
  cy: number,
  rx: number,
  ry: number,
  segs: number,
): Array<[number, number]> {
  const n = Math.max(8, segs)
  const pts: Array<[number, number]> = []
  for (let i = 0; i < n; i++) {
    const a = (i / n) * Math.PI * 2 - Math.PI * 0.5
    pts.push([cx + rx * Math.cos(a), cy + ry * Math.sin(a)])
  }
  return pts
}

function heartLoop(
  x: number,
  y: number,
  w: number,
  h: number,
  segs: number,
): Array<[number, number]> {
  const n = Math.max(24, segs)
  const raw: Array<[number, number]> = []
  let minX = Infinity
  let maxX = -Infinity
  let minY = Infinity
  let maxY = -Infinity
  for (let i = 0; i < n; i++) {
    const t = (i / n) * Math.PI * 2
    const rx = 16 * Math.sin(t) ** 3
    const ry = -(13 * Math.cos(t) - 5 * Math.cos(2 * t) - 2 * Math.cos(3 * t) - Math.cos(4 * t))
    minX = Math.min(minX, rx)
    maxX = Math.max(maxX, rx)
    minY = Math.min(minY, ry)
    maxY = Math.max(maxY, ry)
    raw.push([rx, ry])
  }
  const rw = Math.max(1e-4, maxX - minX)
  const rh = Math.max(1e-4, maxY - minY)
  return raw.map(([rx, ry]) => [x + ((rx - minX) / rw) * w, y + ((ry - minY) / rh) * h])
}
