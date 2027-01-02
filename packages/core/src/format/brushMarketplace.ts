import type { BrushAuthor, BrushDistributionMode, BrushLicense, BrushPreset, BrushSupportLink } from '../brush'
import type { SaierBrushPackageV1 } from './brushPackage'
import { clonePreset, inferBrushCapabilities } from '../brush'
import { normalizeSupportLinks, sanitizeExternalHttpsUrl } from './brushPackage'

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
export type BrushSaleMode = 'free' | 'paid'
export type BrushReviewStatus = 'pending_review' | 'approved' | 'suspended'
export type BrushMarketplaceDistributionFilter = 'all' | 'free' | 'sample' | 'paid'

export interface BrushOrderSummary {
  orderId: string
  slug: string
  revision: number
  priceCoins: number
  status: 'pending' | 'paid' | 'refund_pending' | 'refunded' | 'failed'
  createdAt: string | null
  paidAt: string | null
  firstDownloadedAt: string | null
  downloadState?: 'not_downloaded' | 'downloaded' | 'legacy_unknown'
  retryRefund?: boolean
  refundable: boolean
}

export interface BrushCreatorLedgerEntry {
  entryId: string
  orderId: string | null
  kind: 'sale' | 'refund_reversal' | 'payout'
  amountCoins: number
  settleAfter: string | null
  payoutRef?: string | null
  note: string | null
  createdAt: string | null
}

export interface BrushCreatorDashboard {
  summary: {
    totalGrossCoins: number
    totalFeeCoins: number
    totalNetCoins: number
    frozenCoins: number
    settleableCoins: number
    settledCoins: number
    availablePayoutCoins: number
  }
  orders: Array<{
    orderId: string
    slug: string
    revision: number
    priceCoins: number
    platformFeeCoins: number
    sellerNetCoins: number
    status: string
    createdAt: string | null
    paidAt: string | null
  }>
  ledger: BrushCreatorLedgerEntry[]
}

export interface BrushRefundResult {
  ok: true
  orderId: string
  slug: string
  refundedCoins: number
  status: 'refunded'
  balance?: number
}

export type BrushPurchaseResult
  = | {
    ok: true
    orderId: string
    slug: string
    purchasedRevision: number
    alreadyOwned?: boolean
    priceCoins?: number
    balance?: number
  }
  | {
    ok: false
    code: 'insufficient_coins'
    requiredCoins: number
    balance: number
    deficitCoins: number
  }

export interface BrushPurchaseEntitlement {
  slug: string
  orderId: string
  purchasedRevision: number
  grantedAt: string
  metadata: Record<string, unknown>
  listingAvailable: boolean
}

export interface ResolvedMarketplaceEntryMeta {
  distribution: BrushDistributionMode
  fullPackUrl?: string
  fullPackLabel?: string
  supportLinks: BrushSupportLink[]
}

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
  distribution?: BrushDistributionMode
  fullPackUrl?: string
  fullPackLabel?: string
  supportLinks?: BrushSupportLink[]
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
  saleMode?: BrushSaleMode
  priceCoins?: number
  owned?: boolean
  reviewStatus?: BrushReviewStatus
  riskReason?: string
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
  distribution?: BrushMarketplaceDistributionFilter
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
  purchaseEntry?: (entry: BrushMarketplaceEntry, options?: { idempotencyKey?: string }) => Promise<BrushPurchaseResult>
  downloadPaidPackage?: (slug: string) => Promise<SaierBrushPackageV1>
  listMyPurchases?: () => Promise<BrushPurchaseEntitlement[]>
  listMyOrders?: () => Promise<BrushOrderSummary[]>
  getCreatorDashboard?: () => Promise<BrushCreatorDashboard>
  requestRefund?: (orderId: string, reason?: string) => Promise<BrushRefundResult>
  setReviewStatus?: (slug: string, reviewStatus: BrushReviewStatus, riskReason?: string) => Promise<void>
}

export interface CreateRemixPresetOptions {
  name?: string
  author?: BrushAuthor
  license?: BrushLicense
  packageHash?: string
}

/**
 * Resolves distribution edition, external full-pack store URL, and deduplicated
 * creator support links from both top-level package fields (preserved by the
 * live community server) and author metadata.
 */
export function resolveMarketplaceEntryMeta(entry: BrushMarketplaceEntry): ResolvedMarketplaceEntryMeta {
  const fullPackUrl = sanitizeExternalHttpsUrl(entry.package.fullPackUrl ?? entry.fullPackUrl)
  const rawLabel = entry.package.fullPackLabel ?? entry.fullPackLabel
  const fullPackLabel = fullPackUrl && typeof rawLabel === 'string' && rawLabel.trim().length > 0
    ? rawLabel.trim().slice(0, 80)
    : undefined
  const distribution: BrushDistributionMode
    = entry.package.distribution === 'sample' || entry.distribution === 'sample' || Boolean(fullPackUrl)
      ? 'sample'
      : 'free'
  const supportLinks = normalizeSupportLinks([
    ...(entry.package.supportLinks ?? []),
    ...(entry.supportLinks ?? []),
    ...(entry.package.author?.supportLinks ?? []),
    ...(entry.author.supportLinks ?? []),
  ])
  return {
    distribution,
    ...(fullPackUrl ? { fullPackUrl } : {}),
    ...(fullPackLabel ? { fullPackLabel } : {}),
    supportLinks,
  }
}

export function filterMarketplaceEntries(
  entries: readonly BrushMarketplaceEntry[],
  filter: BrushMarketplaceFilter = {},
): BrushMarketplaceEntry[] {
  const query = filter.query?.trim().toLowerCase() ?? ''
  const category = filter.category ?? 'all'
  const license = filter.license ?? 'all'
  const distribution = filter.distribution ?? 'all'
  const sort = filter.sort ?? 'popular'

  const filtered = entries.filter((entry) => {
    if (category !== 'all' && entry.category !== category)
      return false
    if (license !== 'all' && entry.license !== license)
      return false
    if (distribution === 'paid') {
      if (entry.saleMode !== 'paid')
        return false
    }
    else if (distribution === 'free') {
      if (entry.saleMode === 'paid' || resolveMarketplaceEntryMeta(entry).distribution !== 'free')
        return false
    }
    else if (distribution === 'sample') {
      if (resolveMarketplaceEntryMeta(entry).distribution !== 'sample')
        return false
    }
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
