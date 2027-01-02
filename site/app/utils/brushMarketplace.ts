import type {
  BrushAuthor,
  BrushCreatorDashboard,
  BrushDistributionMode,
  BrushLicense,
  BrushMarketplaceCatalog,
  BrushMarketplaceEntry,
  BrushMarketplaceFilter,
  BrushMarketplaceProvider,
  BrushOrderSummary,
  BrushPreset,
  BrushRefundResult,
  BrushReviewStatus,
  BrushSupportLink,
  BrushTip,
  PaperTexture,
  SaierBrushPackageV1,
} from '@saier/core'
import {
  computeBrushPackageDigest,
  createBrushPackage,
  filterMarketplaceEntries,
  normalizeSupportLinks,
  parseBrushPackage,
  sanitizeExternalHttpsUrl,
  serializeBrushPackage,
} from '@saier/core'

export const CURATED_OPEN_SOURCE_CATALOG_URL = '/brushes/catalog.json'

function buildLeafBitmapTip(): BrushTip {
  const size = 40
  const alpha = new Uint8Array(size * size)
  for (let y = 0; y < size; y++) {
    const ny = (y / (size - 1)) * 2 - 1
    for (let x = 0; x < size; x++) {
      const nx = (x / (size - 1)) * 2 - 1
      // Almond leaf silhouette with central vein
      const u = nx * 1.05
      const v = ny * 1.45
      const arch = Math.sqrt(Math.max(0, 1 - u * u))
      const inside = Math.abs(v) <= arch * 0.92
      if (!inside)
        continue
      const distEdge = (arch * 0.92 - Math.abs(v)) / Math.max(0.05, arch * 0.92)
      const vein = Math.abs(ny) < 0.06 ? 0.78 : 1
      const tipTaper = 1 - Math.abs(nx) ** 2.4 * 0.35
      const val = Math.min(1, Math.sqrt(distEdge) * vein * tipTaper)
      alpha[y * size + x] = Math.round(val * 255)
    }
  }
  return {
    id: 'oss-tip-leaf',
    name: 'Botanical Leaf',
    shape: 'bitmap',
    hardness: 0,
    width: size,
    height: size,
    alpha,
    custom: true,
  }
}

function buildSparkleBitmapTip(): BrushTip {
  const size = 40
  const alpha = new Uint8Array(size * size)
  const mid = (size - 1) / 2
  for (let y = 0; y < size; y++) {
    const dy = (y - mid) / mid
    for (let x = 0; x < size; x++) {
      const dx = (x - mid) / mid
      const r = Math.hypot(dx, dy)
      if (r > 1)
        continue
      const core = Math.exp(-r * r * 14)
      const flareX = Math.exp(-Math.abs(dy) * 14) * Math.max(0, 1 - Math.abs(dx))
      const flareY = Math.exp(-Math.abs(dx) * 14) * Math.max(0, 1 - Math.abs(dy))
      const val = Math.min(1, core + (flareX + flareY) * 0.85)
      alpha[y * size + x] = Math.round(val * 255)
    }
  }
  return {
    id: 'oss-tip-sparkle',
    name: 'Starlight Four-Point',
    shape: 'bitmap',
    hardness: 0,
    width: size,
    height: size,
    alpha,
    custom: true,
  }
}

function buildScreentonePaper(): PaperTexture {
  const size = 24
  const alpha = new Uint8Array(size * size)
  const half = size / 2
  for (let y = 0; y < size; y++) {
    for (let x = 0; x < size; x++) {
      // Staggered comic halftone dot grid
      const d1 = Math.hypot((x % half) - half / 2, (y % half) - half / 2)
      const d2 = Math.hypot(((x + half / 2) % half) - half / 2, ((y + half / 2) % half) - half / 2)
      const d = Math.min(d1, d2) / (half * 0.52)
      const dot = d < 0.72 ? 1 : Math.max(0.18, 1 - (d - 0.72) * 2.2)
      alpha[y * size + x] = Math.round(dot * 255)
    }
  }
  return {
    id: 'oss-paper-screentone',
    name: 'Comic Screentone 60L',
    seed: 60,
    scale: 1,
    contrast: 0.8,
    min: 0.15,
    width: size,
    height: size,
    alpha,
    custom: true,
  }
}

function buildCuratedEntry(spec: {
  slug: string
  name: string
  nameZh: string
  description: string
  descriptionZh: string
  category: BrushMarketplaceEntry['category']
  tags: string[]
  author: BrushAuthor
  license: BrushLicense
  downloads: number
  likes: number
  featured?: boolean
  preset: BrushPreset
  tips?: BrushTip[]
  textures?: PaperTexture[]
}): BrushMarketplaceEntry {
  const now = 1796600000000
  const pkg = createBrushPackage([spec.preset], {
    packageId: spec.slug,
    name: spec.name,
    description: spec.description,
    author: spec.author,
    license: spec.license,
    createdAt: now,
    updatedAt: now,
    tips: spec.tips,
    textures: spec.textures,
  })
  return {
    slug: spec.slug,
    name: spec.name,
    nameZh: spec.nameZh,
    description: spec.description,
    descriptionZh: spec.descriptionZh,
    category: spec.category,
    tags: spec.tags,
    author: spec.author,
    license: spec.license,
    downloads: spec.downloads,
    likes: spec.likes,
    createdAt: now,
    updatedAt: now,
    featured: spec.featured,
    package: pkg,
  }
}

export function createBuiltInOpenSourceCatalog(): BrushMarketplaceCatalog {
  const leafTip = buildLeafBitmapTip()
  const sparkleTip = buildSparkleBitmapTip()
  const screentonePaper = buildScreentonePaper()
  const saierAuthor: BrushAuthor = {
    name: 'Saier Community',
    handle: '@saier',
    url: 'https://github.com/YunYouJun/saier',
  }

  const entries: BrushMarketplaceEntry[] = [
    buildCuratedEntry({
      slug: 'g-pen-crisp-ink',
      name: 'G-Pen Crisp Ink',
      nameZh: 'G笔 · 锐利漫画勾线',
      description: 'High-contrast manga inking pen with responsive pressure taper and crisp edges.',
      descriptionZh: '高对比日漫 G 笔勾线，灵敏压感粗细变化与自然出锋。',
      category: 'lineart',
      tags: ['manga', 'inking', 'lineart', 'taper'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 4820,
      likes: 912,
      featured: true,
      preset: {
        id: 'oss-g-pen',
        name: 'G-Pen Crisp Ink',
        group: 'Inking',
        source: 'marketplace',
        custom: true,
        tags: ['manga', 'lineart'],
        description: 'High-contrast manga inking pen with responsive pressure taper.',
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'simple',
        tipId: 'round-hard',
        size: 12,
        opacity: 1,
        spacing: 0.14,
        hardness: 0.02,
        minSizeRatio: 0.08,
        maxSizeRatio: 1,
        minOpacity: 0.92,
        maxOpacity: 1,
        sizeCurve: 'ease-in',
        taperIn: 8,
        taperOut: 12,
        taperMinFactor: 0.08,
      },
    }),
    buildCuratedEntry({
      slug: 'graphite-2b-sketch',
      name: '2B Graphite Sketch',
      nameZh: '2B 石墨速写铅笔',
      description: 'Organic sketchy 2B graphite pencil with subtle paper tooth and tilt-like grain.',
      descriptionZh: '自然纸齿感的 2B 速写铅笔，适合起稿与叠色排线。',
      category: 'sketch',
      tags: ['pencil', 'sketch', 'graphite'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 3910,
      likes: 740,
      featured: true,
      preset: {
        id: 'oss-2b-graphite',
        name: '2B Graphite Sketch',
        group: 'Sketching',
        source: 'marketplace',
        custom: true,
        tags: ['pencil', 'sketch'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'simple',
        tipId: 'pencil-grain',
        size: 16,
        opacity: 0.74,
        spacing: 0.24,
        hardness: 0.34,
        roundness: 0.82,
        angleFollow: true,
        angleJitter: 0.15,
        opacityJitter: 0.12,
        minSizeRatio: 0.3,
        maxSizeRatio: 1,
        minOpacity: 0.16,
        maxOpacity: 0.68,
        paperTextureId: 'rough',
        paperTextureStrength: 0.42,
        paperTextureScale: 0.9,
      },
    }),
    buildCuratedEntry({
      slug: 'impasto-flat-oil',
      name: 'Impasto Flat Oil',
      nameZh: '厚涂平头油画刷',
      description: 'Bristled flat brush following stroke direction on woven canvas grain.',
      descriptionZh: '带猪鬃毛刷痕且跟随行笔方向旋转的厚涂油画平刷。',
      category: 'painting',
      tags: ['oil', 'impasto', 'bristle', 'thick-paint'],
      author: saierAuthor,
      license: 'CC-BY-4.0',
      downloads: 3150,
      likes: 645,
      featured: true,
      preset: {
        id: 'oss-impasto-oil',
        name: 'Impasto Flat Oil',
        group: 'Painting',
        source: 'marketplace',
        custom: true,
        tags: ['oil', 'painting'],
        author: saierAuthor,
        license: 'CC-BY-4.0',
        engine: 'simple',
        tipId: 'flat-bristle',
        size: 30,
        opacity: 0.94,
        spacing: 0.12,
        hardness: 0.2,
        roundness: 0.64,
        angleFollow: true,
        angleJitter: 0.05,
        sizeJitter: 0.05,
        minSizeRatio: 0.58,
        maxSizeRatio: 1,
        minOpacity: 0.72,
        maxOpacity: 1,
        paperTextureId: 'canvas-weave',
        paperTextureStrength: 0.34,
        paperTextureScale: 1.1,
      },
    }),
    buildCuratedEntry({
      slug: 'wet-cotton-watercolor',
      name: 'Wet Cotton Watercolor',
      nameZh: '棉浆湿水彩（混色）',
      description: 'Rich wet-edge watercolor wash with cotton paper bloom and pigment drag.',
      descriptionZh: '带有水痕边缘沉积与棉浆纸纹的真实混色湿水彩。',
      category: 'watercolor',
      tags: ['watercolor', 'wet-edge', 'mixing', 'smudge'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 3640,
      likes: 820,
      featured: true,
      preset: {
        id: 'oss-wet-watercolor',
        name: 'Wet Cotton Watercolor',
        group: 'Painting',
        source: 'marketplace',
        custom: true,
        tags: ['watercolor', 'mixing'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'smudge',
        tipId: 'round-soft',
        size: 38,
        opacity: 0.82,
        spacing: 0.16,
        hardness: 0.78,
        smudge: 0.62,
        colorAmount: 0.44,
        persistence: 0.74,
        density: 0.65,
        dilution: 0.38,
        wetEdge: 0.8,
        paperTextureId: 'watercolor-cotton',
        paperTextureStrength: 0.52,
        paperTextureScale: 1,
      },
    }),
    buildCuratedEntry({
      slug: 'silk-color-blender',
      name: 'Silk Color Blender',
      nameZh: '丝滑柔边混色指擦',
      description: 'Pure soft smudge blender for smooth skin shading and atmospheric transitions.',
      descriptionZh: '零加色纯涂抹混色刷，适合皮肤明暗过渡与空气感晕染。',
      category: 'painting',
      tags: ['smudge', 'blender', 'shading'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 2790,
      likes: 510,
      preset: {
        id: 'oss-silk-blender',
        name: 'Silk Color Blender',
        group: 'Blending',
        source: 'marketplace',
        custom: true,
        tags: ['smudge', 'blender'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'smudge',
        tipId: 'round-soft',
        size: 34,
        opacity: 0.9,
        spacing: 0.16,
        hardness: 0.84,
        smudge: 0.95,
        colorAmount: 0,
        persistence: 0.88,
        density: 0.72,
        dilution: 0.2,
      },
    }),
    buildCuratedEntry({
      slug: 'dry-charcoal-stick',
      name: 'Dry Charcoal Stick',
      nameZh: '干炭条肌理笔',
      description: 'Rough broken-edge charcoal stick ideal for expressive gesture drawing.',
      descriptionZh: '粗粝断触感的炭条画笔，适合素描大关系与结构表现。',
      category: 'sketch',
      tags: ['charcoal', 'rough', 'sketch'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 2140,
      likes: 412,
      preset: {
        id: 'oss-dry-charcoal',
        name: 'Dry Charcoal Stick',
        group: 'Sketching',
        source: 'marketplace',
        custom: true,
        tags: ['charcoal', 'texture'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'simple',
        tipId: 'charcoal-rough',
        size: 26,
        opacity: 0.82,
        spacing: 0.18,
        hardness: 0.36,
        roundness: 0.78,
        angleFollow: true,
        angleJitter: 0.25,
        opacityJitter: 0.16,
        paperTextureId: 'rough',
        paperTextureStrength: 0.64,
        paperTextureScale: 1.25,
      },
    }),
    buildCuratedEntry({
      slug: 'botanical-leaf-canopy',
      name: 'Botanical Leaf Canopy',
      nameZh: '植物树叶散布（自定义笔尖）',
      description: 'Custom grayscale bitmap leaf tip with scatter, angle jitter, and subtle hue variation.',
      descriptionZh: '内置矢量级灰度树叶位图笔尖，带自动旋转、散布与微色相抖动。',
      category: 'fx',
      tags: ['foliage', 'leaf', 'bitmap-tip', 'scatter', 'color-jitter'],
      author: saierAuthor,
      license: 'CC-BY-4.0',
      downloads: 3420,
      likes: 790,
      featured: true,
      tips: [leafTip],
      preset: {
        id: 'oss-leaf-canopy',
        name: 'Botanical Leaf Canopy',
        group: 'Texture',
        source: 'marketplace',
        custom: true,
        tags: ['foliage', 'bitmap-tip'],
        author: saierAuthor,
        license: 'CC-BY-4.0',
        engine: 'simple',
        tipId: leafTip.id,
        size: 34,
        opacity: 0.92,
        spacing: 0.52,
        hardness: 0.08,
        roundness: 0.88,
        angleFollow: true,
        scatter: 0.92,
        scatterAlong: 0.35,
        sizeJitter: 0.42,
        opacityJitter: 0.2,
        angleJitter: 0.75,
        hueJitter: 0.09,
        saturationJitter: 0.12,
        lightnessJitter: 0.16,
        seed: 7711,
        minSizeRatio: 0.48,
        maxSizeRatio: 1,
        minOpacity: 0.65,
        maxOpacity: 1,
      },
    }),
    buildCuratedEntry({
      slug: 'starlight-sparkle-fx',
      name: 'Starlight Sparkle',
      nameZh: '星芒高光点缀',
      description: 'Custom 4-point star bitmap tip with playful scatter and bright lightness jitter.',
      descriptionZh: '四角星芒自定义位图笔尖，适合魔法特效、高光与插画氛围点缀。',
      category: 'fx',
      tags: ['sparkle', 'stars', 'fx', 'bitmap-tip'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 2980,
      likes: 688,
      tips: [sparkleTip],
      preset: {
        id: 'oss-starlight-fx',
        name: 'Starlight Sparkle',
        group: 'Texture',
        source: 'marketplace',
        custom: true,
        tags: ['sparkle', 'fx'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'simple',
        tipId: sparkleTip.id,
        size: 30,
        opacity: 0.95,
        spacing: 0.85,
        hardness: 0,
        scatter: 1.25,
        sizeJitter: 0.58,
        opacityJitter: 0.35,
        angleJitter: 0.2,
        hueJitter: 0.06,
        lightnessJitter: 0.18,
        seed: 9931,
        minSizeRatio: 0.35,
        maxSizeRatio: 1,
        minOpacity: 0.6,
        maxOpacity: 1,
      },
    }),
    buildCuratedEntry({
      slug: 'comic-screentone-halftone',
      name: 'Comic Screentone 60L',
      nameZh: '黑白网点纸填充刷',
      description: 'Tileable custom halftone screentone paper grain for manga shadow blocking.',
      descriptionZh: '内置自定义可平铺网点纸纹理，涂抹即得均匀漫画网点阴影。',
      category: 'texture',
      tags: ['manga', 'screentone', 'halftone', 'paper'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 2560,
      likes: 590,
      textures: [screentonePaper],
      preset: {
        id: 'oss-comic-screentone',
        name: 'Comic Screentone 60L',
        group: 'Texture',
        source: 'marketplace',
        custom: true,
        tags: ['screentone', 'manga'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'simple',
        tipId: 'round-hard',
        size: 36,
        opacity: 0.85,
        spacing: 0.15,
        hardness: 0.05,
        blendMode: 'max-alpha',
        minSizeRatio: 0.85,
        maxSizeRatio: 1,
        minOpacity: 0.85,
        maxOpacity: 0.85,
        paperTextureId: screentonePaper.id,
        paperTextureStrength: 0.92,
        paperTextureScale: 1,
      },
    }),
    buildCuratedEntry({
      slug: 'sumi-ink-calligraphy',
      name: 'Sumi Expressive Brush',
      nameZh: '兼毫水墨书法笔',
      description: 'Velocity-sensitive sumi calligraphy brush for expressive ink strokes and bold sweeps.',
      descriptionZh: '速度敏感的东方水墨兼毫笔，快拖出锋锐利、慢走墨韵饱满。',
      category: 'lineart',
      tags: ['calligraphy', 'sumi', 'ink'],
      author: saierAuthor,
      license: 'CC0-1.0',
      downloads: 2340,
      likes: 530,
      preset: {
        id: 'oss-sumi-brush',
        name: 'Sumi Expressive Brush',
        group: 'Inking',
        source: 'marketplace',
        custom: true,
        tags: ['calligraphy', 'sumi'],
        author: saierAuthor,
        license: 'CC0-1.0',
        engine: 'calligraphy',
        tipId: 'calligraphy-round',
        size: 28,
        opacity: 1,
        spacing: 0.25,
        hardness: 0.24,
        minSizeRatio: 0.14,
        maxSizeRatio: 1,
        minOpacity: 0.45,
        maxOpacity: 1,
      },
    }),
  ]

  return {
    format: 'saier.brush-marketplace.v1',
    version: 1,
    updatedAt: 1796600000000,
    entries,
  }
}

interface MarketSession {
  uid: () => string | undefined
  token: () => Promise<string>
}

/** Anonymous catalog reads and account-bound writes use the YunLeFun storage service. */
export function createOpenSourceBrushMarketplaceProvider(session?: MarketSession): BrushMarketplaceProvider {
  let staticCatalogPromise: Promise<BrushMarketplaceCatalog> | null = null

  const loadStaticCatalog = async (): Promise<BrushMarketplaceCatalog> => {
    if (staticCatalogPromise)
      return staticCatalogPromise

    staticCatalogPromise = (async () => {
      if (typeof fetch === 'function' && typeof window !== 'undefined') {
        try {
          const res = await fetch(CURATED_OPEN_SOURCE_CATALOG_URL)
          if (res.ok) {
            const json = await res.json() as Partial<BrushMarketplaceCatalog>
            if (json.format === 'saier.brush-marketplace.v1' && Array.isArray(json.entries) && json.entries.length > 0)
              return json as BrushMarketplaceCatalog
          }
        }
        catch {
          // Fall back cleanly to inline curated catalog
        }
      }
      return createBuiltInOpenSourceCatalog()
    })()

    return staticCatalogPromise
  }

  async function request<T>(body: Record<string, unknown>): Promise<T> {
    if (!session)
      throw new Error('offline')
    const expectedUid = session.uid()
    if (!expectedUid && body.action !== 'list')
      throw new Error('401')
    const headers: Record<string, string> = { 'Content-Type': 'application/json' }
    if (expectedUid)
      headers.Authorization = `Bearer ${await session.token().catch(() => { throw new Error('401') })}`
    if (session.uid() !== expectedUid)
      throw new Error('401')
    const response = await fetch('https://api.yunle.fun/v1/storage/brush-market', {
      method: 'POST',
      headers,
      redirect: 'error',
      credentials: 'omit',
      signal: AbortSignal.timeout(15000),
      body: JSON.stringify({ ...body, expectedUid }),
    })
    if (!response.ok)
      throw new Error(String(response.status))
    const value = await response.json()
    if (session.uid() !== expectedUid)
      throw new Error('401')
    return value
  }

  const provider: BrushMarketplaceProvider = {
    async listEntries(filter?: BrushMarketplaceFilter) {
      const base = await loadStaticCatalog()
      let entries = base.entries.map(item => ({ ...item, downloads: 0, likes: 0 }))
      try {
        let cursor: string | null = null
        do {
          const page: { entries: BrushMarketplaceEntry[], next: string | null, curated: Record<string, Partial<BrushMarketplaceEntry>> } = await request({ action: 'list', cursor })
          if (!cursor)
            entries = entries.map(item => ({ ...item, ...page.curated[item.slug] }))
          for (const item of page.entries) {
            try {
              if (item.package.integrity?.digest !== computeBrushPackageDigest(item.package))
                continue
              parseBrushPackage(JSON.stringify(item.package))
              entries.push(item)
            }
            catch {
              // An incompatible contribution must not prevent browsing other packages.
            }
          }
          if (page.next && page.next === cursor)
            throw new Error('invalid_cursor')
          cursor = page.next
        } while (cursor)
        provider.offline = false
        provider.needsLogin = false
      }
      catch (error) {
        provider.needsLogin = error instanceof Error && error.message === '401'
        provider.offline = true
        entries = base.entries.map(item => ({ ...item, downloads: 0, likes: 0 }))
      }
      return filterMarketplaceEntries(entries, filter)
    },
    async getEntry(slug) {
      return (await provider.listEntries()).find(entry => entry.slug === slug)
    },
    async publishEntry(entry) {
      const result = await request<BrushMarketplaceEntry>({
        action: 'publish',
        slug: entry.revision ? entry.slug : '',
        revision: entry.revision,
        entry: { package: entry.package, category: entry.category },
      })
      if (!result.revision || !result.mine)
        throw new Error('invalid_response')
      return result
    },
    async change(action, entry, enabled) {
      await request({ action, slug: entry.slug, revision: entry.revision, enabled })
    },
    async recordInstall(slug) {
      if (session?.uid())
        await request({ action: 'install', slug })
    },
    async purchaseEntry(entry, options) {
      if (!session?.uid())
        throw new Error('401')
      const expectedUid = session.uid()
      const idempotencyKey = options?.idempotencyKey
        ?? (typeof crypto !== 'undefined' && typeof crypto.randomUUID === 'function'
          ? crypto.randomUUID()
          : `${Date.now()}-${Math.random().toString(16).slice(2)}`)
      const token = await session.token().catch(() => {
        throw new Error('401')
      })
      if (session.uid() !== expectedUid)
        throw new Error('401')
      const response = await fetch('https://api.yunle.fun/v1/storage/brush-market', {
        method: 'POST',
        headers: {
          'Content-Type': 'application/json',
          'Authorization': `Bearer ${token}`,
        },
        redirect: 'error',
        credentials: 'omit',
        signal: AbortSignal.timeout(15000),
        body: JSON.stringify({
          action: 'purchase',
          slug: entry.slug,
          expectedPriceCoins: entry.priceCoins,
          idempotencyKey,
          expectedUid,
        }),
      })
      const data = await response.json().catch(() => ({}))
      if (response.status === 402 && data?.code === 'insufficient_coins') {
        return {
          ok: false as const,
          code: 'insufficient_coins' as const,
          requiredCoins: Number(data.requiredCoins ?? entry.priceCoins ?? 0),
          balance: Number(data.balance ?? 0),
          deficitCoins: Number(data.deficitCoins ?? 0),
        }
      }
      if (!response.ok)
        throw new Error(String(response.status))
      if (session.uid() !== expectedUid)
        throw new Error('401')
      return data
    },
    async downloadPaidPackage(slug) {
      const result = await request<{ package: SaierBrushPackageV1 }>({ action: 'download', slug })
      if (!result?.package || result.package.integrity?.digest !== computeBrushPackageDigest(result.package))
        throw new Error('invalid_package')
      parseBrushPackage(JSON.stringify(result.package))
      return result.package
    },
    async listMyPurchases() {
      const result = await request<{ purchases: Array<{ slug: string, orderId: string, purchasedRevision: number, grantedAt: string, metadata: Record<string, unknown>, listingAvailable: boolean }> }>({
        action: 'my_purchases',
      })
      return Array.isArray(result?.purchases) ? result.purchases : []
    },
    async listMyOrders() {
      const result = await request<{ orders: BrushOrderSummary[] }>({ action: 'my_orders' })
      return Array.isArray(result?.orders) ? result.orders : []
    },
    async getCreatorDashboard() {
      const result = await request<BrushCreatorDashboard>({ action: 'creator_dashboard' })
      return result
    },
    async requestRefund(orderId, reason) {
      return await request<BrushRefundResult>({
        action: 'refund',
        orderId,
        ...(reason ? { reason } : {}),
      })
    },
    async setReviewStatus(slug, reviewStatus: BrushReviewStatus, riskReason) {
      await request({
        action: 'set_review_status',
        slug,
        reviewStatus,
        ...(riskReason ? { riskReason } : {}),
      })
    },
  }
  return provider
}

export function createMarketplaceEntryFromPreset(
  preset: BrushPreset,
  options: {
    category?: BrushMarketplaceEntry['category']
    description?: string
    author?: BrushAuthor
    license?: BrushLicense
    distribution?: BrushDistributionMode
    fullPackUrl?: string
    fullPackLabel?: string
    supportLinks?: readonly (BrushSupportLink | string)[]
    pkg?: SaierBrushPackageV1
  } = {},
): BrushMarketplaceEntry {
  const now = Date.now()
  const author = options.author ?? preset.author ?? { name: 'Saier Artist' }
  const license = options.license ?? preset.license ?? 'CC0-1.0'
  const supportLinks = normalizeSupportLinks([
    ...(options.supportLinks ?? []),
    ...(author.supportLinks ?? []),
  ])
  const fullPackUrl = sanitizeExternalHttpsUrl(options.fullPackUrl)
  const fullPackLabel = fullPackUrl && options.fullPackLabel?.trim()
    ? options.fullPackLabel.trim().slice(0, 80)
    : undefined
  const distribution: BrushDistributionMode | undefined
    = options.distribution === 'sample' || Boolean(fullPackUrl)
      ? 'sample'
      : options.distribution === 'free'
        ? 'free'
        : undefined
  const pkg = options.pkg ?? createBrushPackage([preset], {
    name: preset.name,
    description: options.description ?? preset.description,
    author,
    license,
    ...(distribution ? { distribution } : {}),
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    ...(supportLinks.length > 0 ? { supportLinks } : {}),
    createdAt: now,
    updatedAt: now,
  })
  const slug = `${slugifyName(preset.name)}-${pkg.integrity?.digest.slice(0, 6) ?? 'oss'}`
  return {
    slug,
    name: preset.name,
    description: options.description ?? preset.description ?? `${preset.name} custom brush`,
    category: options.category ?? 'community',
    tags: preset.tags?.length ? [...preset.tags] : ['community'],
    author,
    license,
    ...(distribution ? { distribution } : {}),
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    ...(supportLinks.length > 0 ? { supportLinks } : {}),
    downloads: 0,
    likes: 0,
    createdAt: now,
    updatedAt: now,
    package: pkg,
  }
}

export function formatMarketplaceContributionJson(entry: BrushMarketplaceEntry): string {
  // Validate package integrity before exporting PR snippet
  parseBrushPackage(serializeBrushPackage(entry.package))
  return JSON.stringify(entry, null, 2)
}

function slugifyName(name: string): string {
  return name.trim().toLowerCase().replace(/[^a-z0-9]+/g, '-').replace(/^-+|-+$/g, '') || 'brush'
}
