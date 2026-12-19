import type { BrushAuthor, BrushLicense, BrushPreset } from '../brush'
import type { SaierBrushPackageV1 } from './brushPackage'
import { clonePreset, inferBrushCapabilities } from '../brush'

export type BrushMarketplaceCategory
  = | 'all'
    | 'lineart'
    | 'sketch'
    | 'painting'
    | 'watercolor'
    | 'texture'
    | 'fx'
    | 'community'

export type BrushMarketplaceSort = 'popular' | 'newest' | 'name'

export interface BrushMarketplaceEntry {
  slug: string
  name: string
  nameZh?: string
  description: string
  descriptionZh?: string
  category: Exclude<BrushMarketplaceCategory, 'all'>
  tags: string[]
  author: BrushAuthor
  license: BrushLicense
  downloads: number
  likes: number
  createdAt: number
  updatedAt: number
  publisherId?: string
  revision?: number
  mine?: boolean
  liked?: number
  saved?: number
  reported?: number
  moderator?: boolean
  hidden?: boolean
  reports?: number
  featured?: boolean
  package: SaierBrushPackageV1
}

export interface BrushMarketplaceCatalog {
  format: 'saier.brush-marketplace.v1'
  version: 1
  updatedAt: number
  entries: BrushMarketplaceEntry[]
}

export interface BrushMarketplaceFilter {
  query?: string
  category?: BrushMarketplaceCategory
  license?: BrushLicense | 'all'
  sort?: BrushMarketplaceSort
}

export interface BrushMarketplaceProvider {
  listEntries: (filter?: BrushMarketplaceFilter) => Promise<BrushMarketplaceEntry[]>
  getEntry: (slug: string) => Promise<BrushMarketplaceEntry | undefined>
  publishEntry?: (entry: BrushMarketplaceEntry) => Promise<BrushMarketplaceEntry>
  needsLogin?: boolean
  offline?: boolean
  change?: (action: 'like' | 'save' | 'report' | 'remove' | 'hide' | 'restore', entry: BrushMarketplaceEntry, enabled?: boolean) => Promise<void>
  recordInstall?: (slug: string) => Promise<void>
}

export interface CreateRemixPresetOptions {
  name?: string
  author?: BrushAuthor
  license?: BrushLicense
  packageHash?: string
}

export function filterMarketplaceEntries(
  entries: readonly BrushMarketplaceEntry[],
  filter: BrushMarketplaceFilter = {},
): BrushMarketplaceEntry[] {
  const query = filter.query?.trim().toLowerCase() ?? ''
  const category = filter.category ?? 'all'
  const license = filter.license ?? 'all'
  const sort = filter.sort ?? 'popular'

  const filtered = entries.filter((entry) => {
    if (category !== 'all' && entry.category !== category)
      return false
    if (license !== 'all' && entry.license !== license)
      return false
    if (!query)
      return true

    const haystack = [
      entry.name,
      entry.nameZh ?? '',
      entry.description,
      entry.descriptionZh ?? '',
      entry.author.name,
      entry.author.handle ?? '',
      ...entry.tags,
      ...entry.package.presets.map(preset => preset.name),
    ].join(' ').toLowerCase()
    return haystack.includes(query)
  })

  return [...filtered].sort((a, b) => {
    if (sort === 'newest')
      return b.updatedAt - a.updatedAt
    if (sort === 'name')
      return a.name.localeCompare(b.name)
    // popular
    const scoreA = (a.featured ? 10000 : 0) + a.downloads + a.likes * 3
    const scoreB = (b.featured ? 10000 : 0) + b.downloads + b.likes * 3
    return scoreB - scoreA
  })
}

export function createRemixPreset(
  source: BrushPreset,
  options: CreateRemixPresetOptions = {},
): BrushPreset {
  const copy = clonePreset(source)
  copy.id = `${source.id}-remix`
  copy.name = options.name?.trim() || `${source.name} Remix`
  copy.group = 'Custom'
  copy.source = 'remix'
  copy.custom = true
  copy.remixedFrom = {
    presetId: source.id,
    name: source.name,
    ...(source.author?.name ? { author: source.author.name } : {}),
    ...(options.packageHash ? { packageHash: options.packageHash } : {}),
  }
  if (options.author)
    copy.author = { ...options.author }
  if (options.license)
    copy.license = options.license
  copy.capabilities = inferBrushCapabilities(copy)
  copy.tags = [...new Set([...(copy.tags ?? []), 'remix'])]
  return copy
}
