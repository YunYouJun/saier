import type { PrintTemplateCategory, PrintTemplatePreset } from './printTemplate'

export type PrintMotionHintAction = 'peel' | 'open' | 'tear' | 'swing' | 'shaker'

/** Catalog-only UI/search metadata attached to built-in presets (never persisted inside `PrintTemplateSpec`). */
export interface PrintTemplateCatalogMeta {
  family_id: string
  family_name_zh: string
  family_name_en: string
  variant_label_zh: string
  variant_label_en: string
  tags: readonly string[]
  sort_order: number
  is_family_default?: boolean
  recommended_motion?: PrintMotionHintAction
}

/** Grouped product family row containing one or more preset variants. */
export interface PrintTemplateFamily {
  family_id: string
  category: PrintTemplateCategory
  family_name_zh: string
  family_name_en: string
  default_preset: PrintTemplatePreset
  variants: PrintTemplatePreset[]
  sort_order: number
}

/** Search match paired with deterministic score and optional non-redundant matched tag explanation. */
export interface TemplateSearchMatch {
  preset: PrintTemplatePreset
  score: number
  matchedTag?: string
}

/** Contextual shortcut into interactive motion preview triggered by search terms like 摇摇乐 / 贴纸. */
export interface TemplateMotionHint {
  action: PrintMotionHintAction
  labelZh: string
  hintZh: string
}

export const PRINT_TEMPLATE_CATALOG_SCHEMA = 'saier.print-template-catalog.v1' as const

/** Canonical catalog metadata mirroring `schemas/print-template-catalog.v1.json`. */
export const BUILTIN_PRINT_CATALOG: Readonly<Record<string, PrintTemplateCatalogMeta>> = {
  badge_58_circle: {
    family_id: 'badge_round',
    family_name_zh: '圆形吧唧',
    family_name_en: 'Round Badge',
    variant_label_zh: '58mm 标准',
    variant_label_en: '58mm Standard',
    tags: ['吧唧', '徽章', '马口铁', '铁底', '圆章', '圆形吧唧', '胸针', '谷子', '58mm', '58x58', 'badge', 'can badge', 'button', 'round', 'pin'],
    sort_order: 20,
    is_family_default: true,
  },
  badge_44_circle: {
    family_id: 'badge_round',
    family_name_zh: '圆形吧唧',
    family_name_en: 'Round Badge',
    variant_label_zh: '44mm 小圆',
    variant_label_en: '44mm Mini',
    tags: ['吧唧', '徽章', '马口铁', '铁底', '圆章', '小圆吧唧', '小徽章', '胸针', '谷子', '44mm', '44x44', 'badge', 'can badge', 'button', 'mini', 'round', 'pin'],
    sort_order: 10,
  },
  badge_75_circle: {
    family_id: 'badge_round',
    family_name_zh: '圆形吧唧',
    family_name_en: 'Round Badge',
    variant_label_zh: '75mm 大圆',
    variant_label_en: '75mm Large',
    tags: ['吧唧', '徽章', '马口铁', '铁底', '圆章', '大圆吧唧', '大吧唧', '谷子', '75mm', '75x75', 'badge', 'can badge', 'button', 'large', 'round'],
    sort_order: 30,
  },
  badge_65x40_rect: {
    family_id: 'badge_shaped',
    family_name_zh: '异形吧唧',
    family_name_en: 'Shaped Badge',
    variant_label_zh: '长方 65×40',
    variant_label_en: 'Rect 65×40',
    tags: ['吧唧', '徽章', '马口铁', '长方吧唧', '长方形吧唧', '矩形吧唧', '异形吧唧', '谷子', '65x40', '65mm', 'badge', 'rectangle', 'rect', 'shaped'],
    sort_order: 40,
    is_family_default: true,
  },
  badge_58_square: {
    family_id: 'badge_shaped',
    family_name_zh: '异形吧唧',
    family_name_en: 'Shaped Badge',
    variant_label_zh: '方形 58×58',
    variant_label_en: 'Square 58×58',
    tags: ['吧唧', '徽章', '马口铁', '方吧唧', '方形吧唧', '圆角方章', '方章', '异形吧唧', '谷子', '58mm', '58x58', 'badge', 'square', 'shaped'],
    sort_order: 50,
  },
  badge_57x52_heart: {
    family_id: 'badge_shaped',
    family_name_zh: '异形吧唧',
    family_name_en: 'Shaped Badge',
    variant_label_zh: '心形 57×52',
    variant_label_en: 'Heart 57×52',
    tags: ['吧唧', '徽章', '马口铁', '心形吧唧', '爱心吧唧', '桃心吧唧', '异形吧唧', '谷子', '57x52', 'badge', 'heart', 'shaped'],
    sort_order: 60,
  },
  acrylic_standee_10cm: {
    family_id: 'acrylic_standee',
    family_name_zh: '亚克力立牌',
    family_name_en: 'Acrylic Standee',
    variant_label_zh: '10cm 小立牌',
    variant_label_en: '10cm Mini',
    tags: ['亚克力', '立牌', '小立牌', '桌面摆件', '立绘立牌', '底座', '插槽', '谷子', '10cm', '100mm', '70x100', 'acrylic', 'standee', 'stand'],
    sort_order: 10,
  },
  acrylic_standee_15cm: {
    family_id: 'acrylic_standee',
    family_name_zh: '亚克力立牌',
    family_name_en: 'Acrylic Standee',
    variant_label_zh: '15cm 标准',
    variant_label_en: '15cm Standard',
    tags: ['亚克力', '立牌', '桌面摆件', '立绘立牌', '底座', '插槽', '谷子', '15cm', '150mm', '100x150', 'acrylic', 'standee', 'stand'],
    sort_order: 20,
    is_family_default: true,
  },
  acrylic_standee_18cm: {
    family_id: 'acrylic_standee',
    family_name_zh: '亚克力立牌',
    family_name_en: 'Acrylic Standee',
    variant_label_zh: '18cm 大立牌',
    variant_label_en: '18cm Large',
    tags: ['亚克力', '立牌', '大立牌', '桌面摆件', '立绘立牌', '底座', '插槽', '谷子', '18cm', '180mm', '120x180', 'acrylic', 'standee', 'stand', 'large'],
    sort_order: 30,
  },
  acrylic_keychain_5cm: {
    family_id: 'acrylic_keychain',
    family_name_zh: '亚克力钥匙扣 / 挂件',
    family_name_en: 'Acrylic Keychain',
    variant_label_zh: '5cm 小挂件',
    variant_label_en: '5cm Mini',
    tags: ['钥匙扣', '挂件', '挂饰', '吊坠', '珠链', '亚克力扣', '包挂', '亚克力挂件', '亚克力钥匙扣', '小挂件', '谷子', '5cm', '50mm', '45x50', 'keychain', 'charm', 'pendant', 'keyring', 'acrylic'],
    sort_order: 40,
    recommended_motion: 'swing',
  },
  acrylic_keychain_6cm: {
    family_id: 'acrylic_keychain',
    family_name_zh: '亚克力钥匙扣 / 挂件',
    family_name_en: 'Acrylic Keychain',
    variant_label_zh: '6cm 标准',
    variant_label_en: '6cm Standard',
    tags: ['钥匙扣', '挂件', '挂饰', '吊坠', '珠链', '亚克力扣', '包挂', '亚克力挂件', '亚克力钥匙扣', '谷子', '6cm', '60mm', '50x60', 'keychain', 'charm', 'pendant', 'keyring', 'acrylic'],
    sort_order: 50,
    is_family_default: true,
    recommended_motion: 'swing',
  },
  acrylic_keychain_8cm: {
    family_id: 'acrylic_keychain',
    family_name_zh: '亚克力钥匙扣 / 挂件',
    family_name_en: 'Acrylic Keychain',
    variant_label_zh: '8cm 大挂件',
    variant_label_en: '8cm Large',
    tags: ['钥匙扣', '挂件', '挂饰', '吊坠', '珠链', '亚克力扣', '包挂', '亚克力挂件', '亚克力钥匙扣', '大挂件', '谷子', '8cm', '80mm', '65x80', 'keychain', 'charm', 'pendant', 'keyring', 'acrylic', 'large'],
    sort_order: 60,
    recommended_motion: 'swing',
  },
  paper_postcard: {
    family_id: 'paper_postcard',
    family_name_zh: '明信片',
    family_name_en: 'Postcard',
    variant_label_zh: '100×148',
    variant_label_en: '100×148',
    tags: ['明信片', '无料', '卡片', '纸品', '贺卡', '日规明信片', '100x148', 'postcard', 'card'],
    sort_order: 10,
    is_family_default: true,
  },
  paper_shikishi_small: {
    family_id: 'paper_shikishi',
    family_name_zh: '色纸 / 签绘板',
    family_name_en: 'Shikishi Board',
    variant_label_zh: '小色纸 120×135',
    variant_label_en: 'Mini 120×135',
    tags: ['色纸', '小色纸', '签绘板', '包边色纸', '纸品', '谷子', '120x135', 'shikishi', 'board'],
    sort_order: 20,
    is_family_default: true,
  },
  paper_shikishi_long: {
    family_id: 'paper_shikishi',
    family_name_zh: '色纸 / 签绘板',
    family_name_en: 'Shikishi Board',
    variant_label_zh: '长条 140×210',
    variant_label_en: 'Long 140×210',
    tags: ['色纸', '长条色纸', '长色纸', '签绘板', '展示色纸', '纸品', '谷子', '140x210', 'shikishi', 'long'],
    sort_order: 30,
  },
  paper_polaroid: {
    family_id: 'paper_card',
    family_name_zh: '相卡 / 小卡',
    family_name_en: 'Photo & Clear Cards',
    variant_label_zh: '拍立得 54×86',
    variant_label_en: 'Polaroid 54×86',
    tags: ['拍立得', '相卡', '小卡', '吧唧小卡', '白边卡', '拍立得相卡', '纸品', '谷子', '54x86', 'polaroid', 'instax', 'photocard', 'card'],
    sort_order: 40,
    is_family_default: true,
  },
  paper_photocard_55x85: {
    family_id: 'paper_card',
    family_name_zh: '相卡 / 小卡',
    family_name_en: 'Photo & Clear Cards',
    variant_label_zh: '饭制小卡 55×85',
    variant_label_en: 'Photocard 55×85',
    tags: ['小卡', '饭制小卡', '圆角小卡', '相卡', '卡片', '自印小卡', '应援小卡', '谷子', '55x85', 'photocard', 'card', 'kpop'],
    sort_order: 50,
  },
  paper_clear_card: {
    family_id: 'paper_card',
    family_name_zh: '相卡 / 小卡',
    family_name_en: 'Photo & Clear Cards',
    variant_label_zh: '圆角透卡 63×88',
    variant_label_en: 'Clear Card 63×88',
    tags: ['透卡', '透明卡', '圆角透卡', '小卡', '卡牌', 'pvc透卡', '谷子', '63x88', 'clear card', 'transparent card', 'card'],
    sort_order: 60,
  },
  paper_laser_ticket: {
    family_id: 'paper_laser_ticket',
    family_name_zh: '镭射票 / 票根',
    family_name_en: 'Laser Ticket',
    variant_label_zh: '70×200',
    variant_label_en: '70×200',
    tags: ['镭射票', '激光票', '票根', '纪念票', '流沙票', '门票', '谷子', '70x200', 'laser ticket', 'ticket', 'foil ticket'],
    sort_order: 70,
    is_family_default: true,
    recommended_motion: 'tear',
  },
  paper_sticker_5cm: {
    family_id: 'paper_sticker',
    family_name_zh: '模切贴纸',
    family_name_en: 'Die-Cut Sticker',
    variant_label_zh: '5cm 小贴纸',
    variant_label_en: '5cm Mini',
    tags: ['贴纸', '模切贴纸', '异形贴纸', '不干胶', '防水贴纸', '手账贴纸', '无料贴纸', '谷子', '5cm', '50mm', '50x50', 'sticker', 'die cut', 'vinyl sticker'],
    sort_order: 80,
    recommended_motion: 'peel',
  },
  paper_sticker_7cm: {
    family_id: 'paper_sticker',
    family_name_zh: '模切贴纸',
    family_name_en: 'Die-Cut Sticker',
    variant_label_zh: '7cm 标准',
    variant_label_en: '7cm Standard',
    tags: ['贴纸', '模切贴纸', '异形贴纸', '不干胶', '防水贴纸', '手账贴纸', '无料贴纸', '谷子', '7cm', '70mm', '70x70', 'sticker', 'die cut', 'vinyl sticker'],
    sort_order: 90,
    is_family_default: true,
    recommended_motion: 'peel',
  },
  book_b5_color_page: {
    family_id: 'book_b5',
    family_name_zh: 'B5 同人本',
    family_name_en: 'B5 Doujinshi',
    variant_label_zh: '彩页 350dpi',
    variant_label_en: 'Color 350dpi',
    tags: ['b5', '同人本', '彩页', '本子', '插画集', '单页', '350dpi', '182x257', 'doujinshi', 'book', 'color'],
    sort_order: 10,
    is_family_default: true,
  },
  book_b5_manga_600: {
    family_id: 'book_b5',
    family_name_zh: 'B5 同人本',
    family_name_en: 'B5 Doujinshi',
    variant_label_zh: '漫画 600dpi',
    variant_label_en: 'Manga 600dpi',
    tags: ['b5', '同人本', '漫画', '黑白', '网点', '内页', '本子', '600dpi', '182x257', 'manga', 'doujinshi', 'book'],
    sort_order: 20,
  },
  book_b5_cover_spread: {
    family_id: 'book_b5',
    family_name_zh: 'B5 同人本',
    family_name_en: 'B5 Doujinshi',
    variant_label_zh: '展开封面',
    variant_label_en: 'Cover Spread',
    tags: ['b5', '同人本', '封面', '封底', '书脊', '展开', '封面展开', '本子', '182x257', 'cover', 'spread', 'spine', 'doujinshi'],
    sort_order: 30,
  },
  book_a5_page: {
    family_id: 'book_a5',
    family_name_zh: 'A5 同人本',
    family_name_en: 'A5 Booklet',
    variant_label_zh: '内页单页',
    variant_label_en: 'Inner Page',
    tags: ['a5', '同人本', '小册子', '轻小说', '内页', '单页', '本子', '148x210', 'booklet', 'doujinshi', 'book'],
    sort_order: 40,
    is_family_default: true,
  },
  book_a5_cover_spread: {
    family_id: 'book_a5',
    family_name_zh: 'A5 同人本',
    family_name_en: 'A5 Booklet',
    variant_label_zh: '展开封面',
    variant_label_en: 'Cover Spread',
    tags: ['a5', '同人本', '封面', '封底', '书脊', '展开', '封面展开', '本子', '148x210', 'cover', 'spread', 'spine', 'booklet'],
    sort_order: 50,
  },
  book_a4_artbook: {
    family_id: 'book_artbook',
    family_name_zh: '画集 / 16开',
    family_name_en: 'Artbook & 16K',
    variant_label_zh: 'A4 画集',
    variant_label_en: 'A4 Artbook',
    tags: ['a4', '画集', '画册', '作品集', '单页', '本子', '210x297', 'artbook', 'book'],
    sort_order: 60,
    is_family_default: true,
  },
  book_16k_page: {
    family_id: 'book_artbook',
    family_name_zh: '画集 / 16开',
    family_name_en: 'Artbook & 16K',
    variant_label_zh: '16开 内页',
    variant_label_en: '16K Page',
    tags: ['16k', '16开', '内页', '杂志', '画册', '本子', '185x260', 'book'],
    sort_order: 70,
  },
}

/** Lookup catalog metadata for a built-in template ID. */
export function getPrintTemplateCatalog(id: string): PrintTemplateCatalogMeta | undefined {
  return BUILTIN_PRINT_CATALOG[id]
}

/** Normalize search query text (NFKC, lowercase, `×`/`*` -> `x`, trim whitespace). */
export function normalizeSearchText(raw: string): string {
  return raw
    .normalize('NFKC')
    .toLowerCase()
    .replace(/[×*✕✖]/g, 'x')
    .replace(/\s+/g, ' ')
    .trim()
}

const SHORT_CJK_SYNONYMS: readonly [string, string][] = [
  ['方', '方形'],
  ['圆', '圆形'],
  ['心', '心形'],
]

function tokenizeQuery(raw: string): string[] {
  const norm = normalizeSearchText(raw)
  if (!norm)
    return []
  // Normalize `5 x 6 cm` -> `5x6cm`, `50 x 60 mm` -> `50x60mm`
  const compactDims = norm
    .replace(/(\d+(?:\.\d+)?)\s*x\s*(\d+(?:\.\d+)?)\s*(cm|mm)?/g, '$1x$2$3')
    .replace(/(\d+(?:\.\d+)?)\s+(cm|mm|dpi|k|开)\b/g, '$1$2')
  // Split on spaces and script/unit boundaries so `钥匙扣8cm` or `吧唧58方` become separate tokens.
  const out: string[] = []
  for (const part of compactDims.split(/\s+/)) {
    if (!part)
      continue
    const subParts = part.match(/\d+(?:\.\d+)?x\d+(?:\.\d+)?(?:cm|mm)?|[ab][45](?!\d)|\d+(?:\.\d+)?(?:cm|mm|dpi|k|开)?|[\u4E00-\u9FFF]+|[a-z]+/g)
    if (subParts && subParts.length > 0) {
      out.push(...subParts)
    }
    else {
      out.push(part)
    }
  }
  return out
}

function hasNumericBoundary(haystack: string, needle: string): boolean {
  let idx = haystack.indexOf(needle)
  while (idx !== -1) {
    const prev = idx > 0 ? haystack[idx - 1]! : ''
    const next = idx + needle.length < haystack.length ? haystack[idx + needle.length]! : ''
    const startsDigit = /^\d/.test(needle)
    const endsDigit = /\d$/.test(needle)
    const prevOk = !startsDigit || !/\d/.test(prev)
    const nextOk = !endsDigit || !/\d/.test(next)
    if (prevOk && nextOk)
      return true
    idx = haystack.indexOf(needle, idx + 1)
  }
  return false
}

function safeRoundedInt(v: number): number | null {
  if (!Number.isFinite(v) || v < 0 || v > 1_000_000)
    return null
  return Math.round(v)
}

function expandDimensionToken(token: string): string[] {
  const candidates = [token]
  // Pair in cm, e.g. `5x6cm` -> `50x60`
  const cmPair = token.match(/^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)cm$/)
  if (cmPair) {
    const w = safeRoundedInt(Number(cmPair[1]) * 10)
    const h = safeRoundedInt(Number(cmPair[2]) * 10)
    if (w !== null && h !== null)
      candidates.push(`${w}x${h}`, `${w}x${h}mm`)
    return candidates
  }
  // Single cm, e.g. `5cm` -> `50mm`
  const cmSingle = token.match(/^(\d+(?:\.\d+)?)cm$/)
  if (cmSingle) {
    const mm = safeRoundedInt(Number(cmSingle[1]) * 10)
    if (mm !== null)
      candidates.push(`${mm}mm`)
    return candidates
  }
  // Single mm, e.g. `50mm` -> `5cm`
  const mmSingle = token.match(/^(\d+(?:\.\d+)?)mm$/)
  if (mmSingle) {
    const n = Number(mmSingle[1])
    if (Number.isFinite(n) && n >= 10 && n <= 1_000_000 && n % 10 === 0)
      candidates.push(`${n / 10}cm`)
    return candidates
  }
  // Strip trailing mm for bare pair matching like `50x60mm` -> `50x60`
  const mmPair = token.match(/^(\d+(?:\.\d+)?)x(\d+(?:\.\d+)?)mm$/)
  if (mmPair) {
    candidates.push(`${mmPair[1]}x${mmPair[2]}`)
  }
  return candidates
}

function matchesField(field: string, token: string): boolean {
  if (!field)
    return false
  const variants = expandDimensionToken(token)
  for (const v of variants) {
    if (/\d/.test(v)) {
      if (hasNumericBoundary(field, v))
        return true
    }
    else if (field.includes(v)) {
      return true
    }
  }
  for (const [shortForm, fullForm] of SHORT_CJK_SYNONYMS) {
    if (token === shortForm && field.includes(fullForm))
      return true
  }
  return false
}

/** Group presets by `catalog.family_id` (falling back to single-item groups when absent). */
export function groupPrintTemplatesByFamily(
  presets: readonly PrintTemplatePreset[],
  category?: PrintTemplateCategory,
): PrintTemplateFamily[] {
  const map = new Map<string, PrintTemplatePreset[]>()
  for (const preset of presets) {
    if (category && preset.spec.category !== category)
      continue
    const meta = preset.catalog ?? getPrintTemplateCatalog(preset.spec.id)
    const fid = meta?.family_id ?? preset.spec.id
    const list = map.get(fid)
    if (list)
      list.push(preset)
    else
      map.set(fid, [preset])
  }

  const families: PrintTemplateFamily[] = []
  for (const [family_id, list] of map.entries()) {
    const variants = [...list].sort((a, b) => {
      const ma = a.catalog ?? getPrintTemplateCatalog(a.spec.id)
      const mb = b.catalog ?? getPrintTemplateCatalog(b.spec.id)
      return (ma?.sort_order ?? 999) - (mb?.sort_order ?? 999)
    })
    const defaultPreset = variants.find(p => (p.catalog ?? getPrintTemplateCatalog(p.spec.id))?.is_family_default) ?? variants[0]!
    const defMeta = defaultPreset.catalog ?? getPrintTemplateCatalog(defaultPreset.spec.id)
    const minSort = Math.min(...variants.map(p => (p.catalog ?? getPrintTemplateCatalog(p.spec.id))?.sort_order ?? 999))
    families.push({
      family_id,
      category: defaultPreset.spec.category,
      family_name_zh: defMeta?.family_name_zh ?? defaultPreset.spec.name_zh,
      family_name_en: defMeta?.family_name_en ?? defaultPreset.spec.name_en,
      default_preset: defaultPreset,
      variants,
      sort_order: minSort,
    })
  }
  return families.sort((a, b) => a.sort_order - b.sort_order)
}

/**
 * Search presets with normalized AND multi-token matching and deterministic tier ranking.
 * Omitted `matchedTag` when the hit term already appears verbatim in `name_zh`.
 */
export function searchPrintTemplates(
  presets: readonly PrintTemplatePreset[],
  query: string,
  category?: PrintTemplateCategory,
): TemplateSearchMatch[] {
  const normQuery = normalizeSearchText(query)
  const tokens = tokenizeQuery(query)
  const scoped = category ? presets.filter(p => p.spec.category === category) : presets
  if (tokens.length === 0)
    return scoped.map((preset, i) => ({ preset, score: 1000 - i }))

  const results: TemplateSearchMatch[] = []
  for (const preset of scoped) {
    const s = preset.spec
    const meta = preset.catalog ?? getPrintTemplateCatalog(s.id)
    const idNorm = normalizeSearchText(s.id)
    const nameZh = normalizeSearchText(s.name_zh)
    const nameEn = normalizeSearchText(s.name_en)
    const familyZh = normalizeSearchText(meta?.family_name_zh ?? '')
    const familyEn = normalizeSearchText(meta?.family_name_en ?? '')
    const variantZh = normalizeSearchText(meta?.variant_label_zh ?? '')
    const variantEn = normalizeSearchText(meta?.variant_label_en ?? '')
    const noteZh = normalizeSearchText(s.note_zh ?? '')
    const noteEn = normalizeSearchText(s.note_en ?? '')
    const dims = `${Math.round(s.trim_width_mm)}x${Math.round(s.trim_height_mm)} ${Math.round(s.trim_width_mm)}x${Math.round(s.trim_height_mm)}mm ${Math.round(s.dpi)}dpi`
    const tags = meta?.tags ?? []
    const tagsNorm = tags.map(t => normalizeSearchText(t))

    let score = 0
    let matchedAll = true
    let matchedTag: string | undefined

    if (idNorm === normQuery) {
      score += 1000
    }
    else if (nameZh === normQuery || nameEn === normQuery) {
      score += 800
    }

    for (const token of tokens) {
      let tokenScore = 0
      if (matchesField(nameZh, token) || matchesField(nameEn, token)) {
        tokenScore = 100
      }
      else if (matchesField(variantZh, token) || matchesField(variantEn, token)) {
        tokenScore = 90
      }
      else if (matchesField(dims, token)) {
        tokenScore = 85
      }
      else if (matchesField(familyZh, token) || matchesField(familyEn, token)) {
        tokenScore = 75
      }
      else {
        const tagIdx = tagsNorm.findIndex(t => matchesField(t, token))
        if (tagIdx !== -1) {
          tokenScore = 60
          const rawTag = tags[tagIdx]!
          if (!matchedTag && !nameZh.includes(normalizeSearchText(rawTag)) && !familyZh.includes(normalizeSearchText(rawTag))) {
            matchedTag = rawTag
          }
        }
        else if (matchesField(idNorm, token)) {
          tokenScore = 40
        }
        else if (matchesField(noteZh, token) || matchesField(noteEn, token)) {
          tokenScore = 15
        }
      }

      if (tokenScore === 0) {
        matchedAll = false
        break
      }
      score += tokenScore
    }

    if (matchedAll) {
      results.push({ preset, score, matchedTag })
    }
  }

  return results.sort((a, b) => {
    if (b.score !== a.score)
      return b.score - a.score
    const ma = a.preset.catalog ?? getPrintTemplateCatalog(a.preset.spec.id)
    const mb = b.preset.catalog ?? getPrintTemplateCatalog(b.preset.spec.id)
    return (ma?.sort_order ?? 999) - (mb?.sort_order ?? 999)
  })
}

/** Suggest an interactive motion showcase when searching for non-template effects like 摇摇乐 or 贴纸. */
export function findTemplateMotionHint(query: string): TemplateMotionHint | undefined {
  const norm = normalizeSearchText(query)
  if (!norm)
    return undefined
  if (norm.includes('摇摇乐') || norm.includes('流沙') || norm.includes('shaker')) {
    return {
      action: 'shaker',
      labelZh: '进入互动试玩 · 水晶心形摇摇乐',
      hintZh: '当前为互动展示效果，可倾斜摇晃体验珠粒碰撞',
    }
  }
  if (norm.includes('揭贴纸') || norm.includes('撕贴纸') || norm.includes('贴纸') || norm.includes('sticker')) {
    return {
      action: 'peel',
      labelZh: '直接体验「揭贴纸」互动试玩',
      hintZh: '选中上方模切贴纸模板后，可拖动体验揭起卷边效果',
    }
  }
  return undefined
}
