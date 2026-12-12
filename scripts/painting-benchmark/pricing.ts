import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

export interface ModelRates {
  input: number
  cache_read: number
  cache_write: number
  output: number
}

export interface PricingModelEntry {
  display_name: string
  source: string
  rates: ModelRates | null
  missing_reason?: string
}

export interface PricingTable {
  version: string
  effective_date: string
  currency: string
  usd_to_cny: number
  unit: string
  notes?: string
  models: Record<string, PricingModelEntry>
}

export interface TokenUsage {
  steps?: number
  input_tokens?: number | null
  cache_read_tokens?: number | null
  cache_write_tokens?: number | null
  output_tokens?: number | null
  reasoning_tokens?: number | null
  total_tokens?: number | null
  source?: string
}

export interface CostResult {
  pricing_key: string | null
  pricing_date: string
  fx_rate: number
  est_cost_usd: number | null
  est_cost_cny: number | null
  cost_basis: 'estimated_public_api' | 'pricing_unavailable' | 'partial_total_only' | 'unavailable'
  missing_reason: string | null
}

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = resolve(SCRIPT_DIR, '../..')
export const DEFAULT_PRICING_PATH = resolve(REPO_ROOT, 'docs/design/painting-benchmark/pricing.v1.json')

export const MODEL_ALIASES: Record<string, string> = {
  'deepseek-v4.1-flash': 'workbuddy/deepseek-v4.1-flash',
  'deepseek-v4-pro': 'workbuddy/deepseek-v4-pro-ioa',
  'hy4': 'workbuddy/hy4std',
  'hy4-flash': 'workbuddy/hy4flash',
  'glm-5.4': 'workbuddy/glm-5.4',
  'kimi-k3.1-pro': 'workbuddy/kimi-k3.1-pro',
  'minimax-m4': 'workbuddy/minimax-m4',
  'mimo-v2.6-pro': 'workbuddy/mimo-v2.6-pro',
  'gpt-6.2-sol': 'codex/gpt-6.2-sol',
  'gpt-6.2-astra': 'codex/gpt-6.2-astra',
  'claude-opus-5-5': 'claude/claude-opus-5-5',
  'gemini-4-hydrogen': 'google/models/gemini-4-hydrogen',
  'gemini-4-carbon': 'google/models/gemini-4-carbon',
  'gemini-4-neon': 'google/models/gemini-4-neon',
}

/** Load the versioned public API pricing snapshot. */
export function loadPricingTable(path: string = DEFAULT_PRICING_PATH): PricingTable {
  return JSON.parse(readFileSync(path, 'utf8')) as PricingTable
}

/** Resolve an exact catalog SKU or known alias against pricingTable. */
export function resolveModelKey(modelKey: string, pricingTable: PricingTable): string | null {
  const models = pricingTable.models ?? {}
  if (modelKey in models)
    return modelKey
  const aliased = MODEL_ALIASES[modelKey]
  if (aliased && aliased in models)
    return aliased
  return null
}

/** Validate that a token count is a finite non-negative integer. */
export function isValidTokenCount(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && Number.isInteger(v) && v >= 0
}

/** Compute unrounded USD and CNY estimates from non-overlapping token buckets. */
export function computeCost(
  modelKey: string,
  usage: TokenUsage | null | undefined,
  pricingTable: PricingTable = loadPricingTable(),
): CostResult {
  const fxRate = Number(pricingTable.usd_to_cny ?? 7.0)
  const pricingDate = pricingTable.effective_date ?? 'unknown'
  const resolved = resolveModelKey(modelKey, pricingTable)
  const entry = resolved ? pricingTable.models[resolved] : undefined

  const base = {
    pricing_key: resolved,
    pricing_date: pricingDate,
    fx_rate: fxRate,
    est_cost_usd: null,
    est_cost_cny: null,
  }

  if (!usage) {
    return { ...base, cost_basis: 'unavailable', missing_reason: 'usage_not_recorded' }
  }

  const bucketFields = [
    usage.input_tokens,
    usage.cache_read_tokens,
    usage.cache_write_tokens,
    usage.output_tokens,
    usage.total_tokens,
  ]
  if (bucketFields.some(v => v != null && !isValidTokenCount(v))) {
    return { ...base, cost_basis: 'unavailable', missing_reason: 'invalid_token_counts' }
  }

  const hasFullBreakdown = usage.input_tokens != null
    && usage.cache_read_tokens != null
    && usage.cache_write_tokens != null
    && usage.output_tokens != null
  if (!hasFullBreakdown) {
    return {
      ...base,
      cost_basis: usage.total_tokens ? 'partial_total_only' : 'unavailable',
      missing_reason: 'missing_token_breakdown',
    }
  }

  if (!entry?.rates) {
    return {
      ...base,
      cost_basis: 'pricing_unavailable',
      missing_reason: entry?.missing_reason ?? 'pricing_unavailable',
    }
  }

  const rates = entry.rates
  const inp = usage.input_tokens!
  const cr = usage.cache_read_tokens!
  const cw = usage.cache_write_tokens!
  const out = usage.output_tokens!

  const usd = (
    inp * Number(rates.input ?? 0)
    + cr * Number(rates.cache_read ?? 0)
    + cw * Number(rates.cache_write ?? 0)
    + out * Number(rates.output ?? 0)
  ) / 1_000_000

  if (!Number.isFinite(usd) || !Number.isFinite(fxRate)) {
    return { ...base, cost_basis: 'unavailable', missing_reason: 'invalid_token_counts' }
  }

  return {
    ...base,
    est_cost_usd: usd,
    est_cost_cny: usd * fxRate,
    cost_basis: 'estimated_public_api',
    missing_reason: null,
  }
}

/** Format an unrounded USD estimate once for display in USD or CNY. */
export function formatCost(
  estCostUsd: number | null | undefined,
  currency: 'usd' | 'cny' = 'usd',
  fxRate: number = 7.0,
): string {
  if (estCostUsd == null)
    return 'N/A'
  if (currency === 'cny') {
    const val = estCostUsd * fxRate
    return val >= 0.01 ? `~¥${val.toFixed(2)}` : `~¥${val.toFixed(3)}`
  }
  return estCostUsd >= 0.01 ? `~$${estCostUsd.toFixed(2)}` : `~$${estCostUsd.toFixed(3)}`
}

/** Compact human-readable token count (e.g. 2.24M, 72.5k). */
export function formatTokens(totalTokens: number | null | undefined): string {
  if (!totalTokens)
    return 'N/A'
  if (totalTokens >= 1_000_000)
    return `${(totalTokens / 1_000_000).toFixed(2)}M`
  if (totalTokens >= 1_000)
    return `${(totalTokens / 1_000).toFixed(1)}k`
  return String(totalTokens)
}

function parseNonNegIntArg(flag: string, raw: string | undefined): number {
  const trimmed = (raw ?? '').trim()
  if (!/^\d+$/.test(trimmed))
    throw new Error(`Invalid --${flag} token count (expected non-negative integer): ${raw}`)
  const parsed = Number(trimmed)
  if (!Number.isSafeInteger(parsed))
    throw new TypeError(`--${flag} exceeds safe integer range: ${raw}`)
  return parsed
}

function main(): void {
  const rawArgs = process.argv.slice(2)
  const { values } = parseArgs({
    args: rawArgs[0] === '--' ? rawArgs.slice(1) : rawArgs,
    options: {
      'model': { type: 'string' },
      'input': { type: 'string', default: '0' },
      'cache-read': { type: 'string', default: '0' },
      'cache-write': { type: 'string', default: '0' },
      'output': { type: 'string', default: '0' },
    },
  })
  if (!values.model)
    throw new Error('Provide --model <sku-or-alias>')

  const inp = parseNonNegIntArg('input', values.input)
  const cr = parseNonNegIntArg('cache-read', values['cache-read'])
  const cw = parseNonNegIntArg('cache-write', values['cache-write'])
  const out = parseNonNegIntArg('output', values.output)
  const res = computeCost(values.model, {
    input_tokens: inp,
    cache_read_tokens: cr,
    cache_write_tokens: cw,
    output_tokens: out,
    total_tokens: inp + cr + cw + out,
  })
  process.stdout.write(`${JSON.stringify(res, null, 2)}\n`)
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  main()
