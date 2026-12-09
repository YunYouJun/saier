import type { AuditReport } from './audit.ts'
import type { CostResult, PricingTable, TokenUsage } from './pricing.ts'
import { execFileSync } from 'node:child_process'
import { existsSync, mkdirSync, mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'
import { auditRunDir, resolveMediaBin } from './audit.ts'
import { computeCost, formatCost, formatTokens, loadPricingTable } from './pricing.ts'

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = resolve(SCRIPT_DIR, '../..')
export const BENCH_DIR = resolve(REPO_ROOT, 'docs/design/painting-benchmark')
const FFMPEG = resolveMediaBin('FFMPEG_BIN', 'ffmpeg', '/opt/homebrew/bin/ffmpeg')
const FFPROBE = resolveMediaBin('FFPROBE_BIN', 'ffprobe', '/opt/homebrew/bin/ffprobe')

interface ManifestRunItem {
  id: string
  dir: string
  label?: string
  cohort?: string
  runner?: string
  pricing_key?: string
  usage?: TokenUsage | null
  accent_hex?: string
  update_meta?: boolean
}

interface CohortManifest {
  ref_path?: string
  footer?: string
  douyin_title?: string
  douyin_subtitle?: string
  runs: ManifestRunItem[]
}

interface LoadedRun {
  id: string
  label: string
  effort: string | null
  runner: string
  cli_model: string
  elapsed_secs: number
  timed_out: boolean
  batches: number
  fills: number
  strokes: number
  ops: number
  total_points: number
  layers: number
  usage: TokenUsage | null
  cost: CostResult
  dir: string
  accent_hex: string | null
  duration: number
}

const SWIFT_BANNER = String.raw`
import AppKit
import Foundation

struct Cell: Decodable {
    let x: CGFloat
    let w: CGFloat
    let title: String
    let subtitle: String
    let accentHex: String?
}

func hexColor(_ hex: String) -> NSColor {
    let clean = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
    guard clean.count == 6, let val = UInt64(clean, radix: 16) else {
        return NSColor(calibratedRed: 0.94, green: 0.96, blue: 0.99, alpha: 1.0)
    }
    return NSColor(
        calibratedRed: CGFloat((val >> 16) & 0xff) / 255.0,
        green: CGFloat((val >> 8) & 0xff) / 255.0,
        blue: CGFloat(val & 0xff) / 255.0,
        alpha: 1.0
    )
}

let args = CommandLine.arguments
let outPath = args[1]
let width = Int(args[2])!
let height = Int(args[3])!
let cells = try JSONDecoder().decode([Cell].self, from: args[4].data(using: .utf8)!)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
hexColor("#161B22").setFill()
NSRect(x: 0, y: 0, width: width, height: height).fill()

let titleFont = NSFont.systemFont(ofSize: width >= 1900 && cells.count >= 5 ? 16.0 : 17.5, weight: .bold)
let subFont = NSFont.monospacedSystemFont(ofSize: width >= 1900 && cells.count >= 5 ? 10.2 : 11.2, weight: .medium)
let para = NSMutableParagraphStyle()
para.alignment = .center

for c in cells {
    let tc = c.accentHex.map(hexColor) ?? hexColor("#F0F6FC")
    let sc = hexColor("#8B949E")
    NSAttributedString(string: c.title, attributes: [
        .font: titleFont, .foregroundColor: tc, .paragraphStyle: para,
    ]).draw(in: NSRect(x: c.x, y: CGFloat(height) - 27, width: c.w, height: 23))
    if !c.subtitle.isEmpty {
        NSAttributedString(string: c.subtitle, attributes: [
            .font: subFont, .foregroundColor: sc, .paragraphStyle: para,
        ]).draw(in: NSRect(x: c.x, y: 6, width: c.w, height: 17))
    }
}
NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: outPath))
`

const SWIFT_INFO_CARD = String.raw`
import AppKit
import Foundation

func hexColor(_ hex: String) -> NSColor {
    let clean = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
    guard clean.count == 6, let val = UInt64(clean, radix: 16) else { return .white }
    return NSColor(
        calibratedRed: CGFloat((val >> 16) & 0xff) / 255.0,
        green: CGFloat((val >> 8) & 0xff) / 255.0,
        blue: CGFloat(val & 0xff) / 255.0,
        alpha: 1.0
    )
}

let args = CommandLine.arguments
let outPath = args[1]
let size = Int(args[2])!
let heading = args[3]
let lines = try JSONDecoder().decode([String].self, from: args[4].data(using: .utf8)!)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: size, pixelsHigh: size,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
hexColor("#0D1117").setFill()
NSRect(x: 0, y: 0, width: size, height: size).fill()

hexColor("#30363D").setStroke()
let border = NSBezierPath(roundedRect: NSRect(x: 16, y: 16, width: size - 32, height: size - 32), xRadius: 14, yRadius: 14)
border.lineWidth = 1.5
border.stroke()

NSAttributedString(string: heading, attributes: [
    .font: NSFont.systemFont(ofSize: 22, weight: .bold),
    .foregroundColor: hexColor("#58A6FF"),
]).draw(at: NSPoint(x: 34, y: CGFloat(size) - 66))

NSAttributedString(string: "Rust + wgpu + Headless MCP", attributes: [
    .font: NSFont.monospacedSystemFont(ofSize: 13.5, weight: .medium),
    .foregroundColor: hexColor("#8B949E"),
]).draw(at: NSPoint(x: 34, y: CGFloat(size) - 92))

var y = CGFloat(size) - 144
for line in lines {
    NSAttributedString(string: line, attributes: [
        .font: NSFont.systemFont(ofSize: 15.0, weight: .regular),
        .foregroundColor: hexColor("#E6EDF3"),
    ]).draw(at: NSPoint(x: 34, y: y))
    y -= 36
}
NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: outPath))
`

const SWIFT_FOOTER = String.raw`
import AppKit
import Foundation

let args = CommandLine.arguments
let outPath = args[1]
let width = Int(args[2])!
let height = Int(args[3])!
let text = args[4]

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: width, pixelsHigh: height,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
NSColor(calibratedRed: 15.0/255.0, green: 20.0/255.0, blue: 27.0/255.0, alpha: 1.0).setFill()
NSRect(x: 0, y: 0, width: width, height: height).fill()
let para = NSMutableParagraphStyle()
para.alignment = .center
NSAttributedString(string: text, attributes: [
    .font: NSFont.monospacedSystemFont(ofSize: width <= 1100 ? 12.5 : 13.0, weight: .medium),
    .foregroundColor: NSColor(calibratedRed: 148.0/255.0, green: 168.0/255.0, blue: 192.0/255.0, alpha: 1.0),
    .paragraphStyle: para,
]).draw(in: NSRect(x: 8, y: (CGFloat(height) - 18) * 0.5, width: CGFloat(width - 16), height: 18))
NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: outPath))
`

const SWIFT_DY_TOP = String.raw`
import AppKit
import Foundation

let args = CommandLine.arguments
let outPath = args[1]
let w = Int(args[2])!
let h = Int(args[3])!
let title = args[4]
let sub = args[5]

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
NSColor(calibratedRed: 13.0/255.0, green: 17.0/255.0, blue: 23.0/255.0, alpha: 1.0).setFill()
NSRect(x: 0, y: 0, width: w, height: h).fill()

let para = NSMutableParagraphStyle()
para.alignment = .center
NSAttributedString(string: title, attributes: [
    .font: NSFont.systemFont(ofSize: 32, weight: .bold),
    .foregroundColor: NSColor(calibratedRed: 240.0/255.0, green: 246.0/255.0, blue: 252.0/255.0, alpha: 1.0),
    .paragraphStyle: para,
]).draw(in: NSRect(x: 20, y: 44, width: CGFloat(w - 40), height: 42))

NSAttributedString(string: sub, attributes: [
    .font: NSFont.systemFont(ofSize: 16.5, weight: .medium),
    .foregroundColor: NSColor(calibratedRed: 88.0/255.0, green: 166.0/255.0, blue: 255.0/255.0, alpha: 1.0),
    .paragraphStyle: para,
]).draw(in: NSRect(x: 20, y: 12, width: CGFloat(w - 40), height: 26))

NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: outPath))
`

const SWIFT_DY_HERO = String.raw`
import AppKit
import Foundation

let args = CommandLine.arguments
let outPath = args[1]
let refPath = args[2]
let w = Int(args[3])!
let h = Int(args[4])!

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
let ctx = NSGraphicsContext(bitmapImageRep: rep)!
ctx.imageInterpolation = .high
NSGraphicsContext.current = ctx

NSColor(calibratedRed: 22.0/255.0, green: 27.0/255.0, blue: 34.0/255.0, alpha: 1.0).setFill()
NSRect(x: 0, y: 0, width: w, height: h).fill()

if let img = NSImage(contentsOfFile: refPath) {
    let imgRect = NSRect(x: 36, y: 10, width: 184, height: 184)
    let path = NSBezierPath(roundedRect: imgRect, xRadius: 12, yRadius: 12)
    NSGraphicsContext.saveGraphicsState()
    path.addClip()
    img.draw(in: imgRect)
    NSGraphicsContext.restoreGraphicsState()
    NSColor(calibratedRed: 88.0/255.0, green: 166.0/255.0, blue: 255.0/255.0, alpha: 0.7).setStroke()
    path.lineWidth = 2.0
    path.stroke()
}

let cardRect = NSRect(x: 244, y: 10, width: w - 280, height: 184)
NSColor(calibratedRed: 13.0/255.0, green: 17.0/255.0, blue: 23.0/255.0, alpha: 1.0).setFill()
let cardPath = NSBezierPath(roundedRect: cardRect, xRadius: 12, yRadius: 12)
cardPath.fill()
NSColor(calibratedRed: 48.0/255.0, green: 54.0/255.0, blue: 61.0/255.0, alpha: 1.0).setStroke()
cardPath.lineWidth = 1.5
cardPath.stroke()

NSAttributedString(string: "原图参考  ·  Pilot (N=1) 公平基准规则", attributes: [
    .font: NSFont.systemFont(ofSize: 20.5, weight: .bold),
    .foregroundColor: NSColor(calibratedRed: 126.0/255.0, green: 231.0/255.0, blue: 135.0/255.0, alpha: 1.0),
]).draw(at: NSPoint(x: 266, y: 156))

let bullets = [
    "• 统一 768×768 画布，共享同一份画师工作流 Skill",
    "• 禁用文生图、禁用 apply_patch 贴图、禁用像素提取",
    "• 手写坐标与压感笔刷：线稿起型 → 铺色 → 剪贴阴影 → 高光",
    "• API 成本按公开单价估算（汇率 1 USD = 7.00 CNY）",
]
var by: CGFloat = 122
for b in bullets {
    NSAttributedString(string: b, attributes: [
        .font: NSFont.systemFont(ofSize: 16.5, weight: .regular),
        .foregroundColor: NSColor(calibratedRed: 230.0/255.0, green: 237.0/255.0, blue: 243.0/255.0, alpha: 1.0),
    ]).draw(at: NSPoint(x: 266, y: by))
    by -= 30
}

NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: outPath))
`

const SWIFT_DY_ROW_HDR = String.raw`
import AppKit
import Foundation

struct Col: Decodable {
    let x: CGFloat
    let w: CGFloat
    let title: String
    let subtitle: String
}

let args = CommandLine.arguments
let outPath = args[1]
let w = Int(args[2])!
let h = Int(args[3])!
let cols = try JSONDecoder().decode([Col].self, from: args[4].data(using: .utf8)!)

let rep = NSBitmapImageRep(
    bitmapDataPlanes: nil, pixelsWide: w, pixelsHigh: h,
    bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
    colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
)!
NSGraphicsContext.saveGraphicsState()
NSGraphicsContext.current = NSGraphicsContext(bitmapImageRep: rep)!
NSColor(calibratedRed: 22.0/255.0, green: 27.0/255.0, blue: 34.0/255.0, alpha: 1.0).setFill()
NSRect(x: 0, y: 0, width: w, height: h).fill()

let para = NSMutableParagraphStyle()
para.alignment = .center
for c in cols {
    let text = c.subtitle.isEmpty ? c.title : "\(c.title)  ·  \(c.subtitle)"
    NSAttributedString(string: text, attributes: [
        .font: NSFont.monospacedSystemFont(ofSize: 11.5, weight: .bold),
        .foregroundColor: NSColor(calibratedRed: 240.0/255.0, green: 246.0/255.0, blue: 252.0/255.0, alpha: 1.0),
        .paragraphStyle: para,
    ]).draw(in: NSRect(x: c.x + 2, y: 6, width: c.w - 4, height: 20))
}

NSGraphicsContext.restoreGraphicsState()
try rep.representation(using: .png, properties: [:])!.write(to: URL(fileURLWithPath: outPath))
`

function runFfmpeg(args: string[]): void {
  execFileSync(FFMPEG, ['-y', '-v', 'error', ...args])
}

function runSwift(script: string, args: string[]): void {
  execFileSync('swift', ['-e', script, ...args])
}

function probeDuration(path: string): number {
  const out = execFileSync(FFPROBE, [
    '-v',
    'error',
    '-show_entries',
    'format=duration',
    '-of',
    'default=noprint_wrappers=1:nokey=1',
    path,
  ], { encoding: 'utf8' })
  return Number.parseFloat(out.trim())
}

function formatSubtitle(entry: LoadedRun, currency: 'usd' | 'cny', fxRate: number): string {
  const estUsd = entry.cost.est_cost_usd
  const totTok = entry.usage?.total_tokens
  if (estUsd != null)
    return `${entry.elapsed_secs.toFixed(0)}s | ${entry.ops} ops | ${formatTokens(totTok)} (${formatCost(estUsd, currency, fxRate)})`
  if (totTok != null && entry.usage?.input_tokens != null)
    return `${entry.elapsed_secs.toFixed(0)}s | ${entry.ops} ops | ${formatTokens(totTok)} (N/A)`
  if (totTok != null)
    return `${entry.elapsed_secs.toFixed(0)}s | ${entry.ops} ops | ${formatTokens(totTok)} | ${entry.layers}L`
  return `${entry.elapsed_secs.toFixed(0)}s | ${entry.ops} ops (${entry.total_points.toLocaleString('en-US')} pts) | ${entry.layers}L`
}

function loadRunEntry(runDir: string, override: ManifestRunItem, pricingTable: PricingTable): LoadedRun {
  const meta = JSON.parse(readFileSync(join(runDir, 'meta.json'), 'utf8')) as Record<string, unknown>
  const stPath = join(runDir, 'recording-status.json')
  const traj = existsSync(stPath)
    ? ((JSON.parse(readFileSync(stPath, 'utf8')) as { trajectory?: Record<string, unknown> }).trajectory ?? {})
    : {}

  const fills = Number(meta.fills ?? 0)
  const strokes = Number(meta.strokes ?? 0)
  const ops = Number(traj.stroke_count ?? fills + strokes)
  const pts = Number(traj.total_points ?? 0)
  const layers = Number(meta.layers ?? 0)
  const elapsed = Number(meta.elapsed_secs ?? 0)
  let label = String(override.label ?? meta.model_label ?? meta.model_id ?? runDir)
  const effort = typeof meta.effort === 'string' ? meta.effort : null
  if (effort && !label.includes(`(${effort})`))
    label = `${label} (${effort})`

  const modelKey = String(override.pricing_key ?? meta.cli_model ?? meta.model_id ?? override.id)
  const usage = (override.usage !== undefined ? override.usage : (meta.usage as TokenUsage | null | undefined)) ?? null
  const cost = computeCost(modelKey, usage, pricingTable)
  const mp4 = join(runDir, 'trajectory-replay.mp4')

  return {
    id: String(meta.model_id ?? override.id),
    label,
    effort,
    runner: String(override.runner ?? meta.runner ?? 'unknown'),
    cli_model: modelKey,
    elapsed_secs: elapsed,
    timed_out: Boolean(meta.timed_out),
    batches: Number(meta.batches ?? 0),
    fills,
    strokes,
    ops,
    total_points: pts,
    layers,
    usage,
    cost,
    dir: runDir,
    accent_hex: override.accent_hex ?? null,
    duration: existsSync(mp4) ? probeDuration(mp4) : 13.5,
  }
}

export const VALID_COMPOSE_LAYOUTS = ['2x4', '2x5', 'douyin-9x16'] as const
export type ComposeLayout = (typeof VALID_COMPOSE_LAYOUTS)[number]
export const VALID_COMPOSE_CURRENCIES = ['usd', 'cny'] as const
export type ComposeCurrency = (typeof VALID_COMPOSE_CURRENCIES)[number]

/** Validate that manifest run count matches the target layout slots. */
export function validateComposeRunCount(layout: ComposeLayout, runCount: number): void {
  const expected = layout === '2x5' ? 9 : 6
  if (runCount !== expected)
    throw new Error(`${layout} layout requires exactly ${expected} runs, got ${runCount}`)
}

/** Validate compose CLI layout, currency, extraHold, and manifest runCount before probing media. */
export function validateComposeCliOptions(opts: {
  layout: string
  currency: string
  extraHold: number
  runCount: number
}): { layout: ComposeLayout, currency: ComposeCurrency, extraHold: number } {
  if (!(VALID_COMPOSE_LAYOUTS as readonly string[]).includes(opts.layout))
    throw new Error(`Invalid --layout "${opts.layout}". Expected: ${VALID_COMPOSE_LAYOUTS.join(', ')}`)
  if (!(VALID_COMPOSE_CURRENCIES as readonly string[]).includes(opts.currency))
    throw new Error(`Invalid --currency "${opts.currency}". Expected: ${VALID_COMPOSE_CURRENCIES.join(', ')}`)
  if (!Number.isFinite(opts.extraHold) || opts.extraHold < 0 || opts.extraHold > 60)
    throw new Error(`Invalid --extra-hold "${opts.extraHold}". Expected finite seconds in [0, 60]`)
  const layout = opts.layout as ComposeLayout
  validateComposeRunCount(layout, opts.runCount)
  return {
    layout,
    currency: opts.currency as ComposeCurrency,
    extraHold: opts.extraHold,
  }
}

function renderLandscape(
  manifest: CohortManifest,
  runs: LoadedRun[],
  options: { layout: '2x4' | '2x5', currency: 'usd' | 'cny', fxRate: number, outDir: string, noVideo: boolean, extraHold: number },
): void {
  const { layout, currency, fxRate, outDir, noVideo, extraHold } = options
  validateComposeRunCount(layout, runs.length)
  mkdirSync(outDir, { recursive: true })
  const refPath = manifest.ref_path ? resolve(REPO_ROOT, manifest.ref_path) : join(BENCH_DIR, 'tasks/avatar-chibi-v1/ref.jpg')
  const gap = layout === '2x4' ? 8 : 10
  const cols = layout === '2x4' ? 4 : 5
  const panel = layout === '2x4' ? 474 : 376
  const totalW = panel * cols + gap * (cols - 1)
  const headerH = 44
  const footerH = 36
  const padTo1080 = layout === '2x5' ? ',pad=1920:1080:0:(oh-ih)/2:color=#0D1117' : ''

  const scratchDir = mkdtempSync(join(tmpdir(), 'saier-bench-compose-'))
  try {
    const topHdr = join(scratchDir, 'hdr-top.png')
    const botHdr = join(scratchDir, 'hdr-bot.png')
    const infoCard = join(scratchDir, 'info-card.png')
    const footer = join(scratchDir, 'footer.png')
    const xs = Array.from({ length: cols }, (_, i) => i * (panel + gap))

    let topItems: Array<LoadedRun | 'ref' | 'info'>
    let botItems: Array<LoadedRun | 'ref' | 'info'>
    if (layout === '2x4') {
      topItems = ['ref', ...runs.slice(0, 3)]
      botItems = ['info', ...runs.slice(3, 6)]
      runSwift(SWIFT_INFO_CARD, [
        infoCard,
        String(panel),
        'Saier Avatar Arena',
        JSON.stringify([
          '• Cohort: Pilot (N=1) • 768x768 canvas',
          '• Max CLI effort per model',
          '• Shared saier-painting skill',
          '• Zero diffusion / apply_patch / tracing',
          `• Est. API Cost (${currency.toUpperCase()}, 1 USD=${fxRate.toFixed(2)} CNY)`,
          '• Output: 100% editable .saier file',
        ]),
      ])
    }
    else {
      topItems = ['ref', ...runs.slice(0, 4)]
      botItems = runs.slice(4, 9)
    }

    const makeCells = (items: Array<LoadedRun | 'ref' | 'info'>) => items.map((item, i) => {
      if (item === 'ref')
        return { x: xs[i], w: panel, title: 'Reference', subtitle: '768x768 Target Avatar', accentHex: '#58A6FF' }
      if (item === 'info')
        return { x: xs[i], w: panel, title: 'Benchmark Setup', subtitle: 'Pilot (N=1) • Open-Source Engine', accentHex: '#7EE787' }
      return {
        x: xs[i],
        w: panel,
        title: item.label,
        subtitle: formatSubtitle(item, currency, fxRate),
        accentHex: item.accent_hex ?? '#F0F6FC',
      }
    })

    runSwift(SWIFT_BANNER, [topHdr, String(totalW), String(headerH), JSON.stringify(makeCells(topItems))])
    runSwift(SWIFT_BANNER, [botHdr, String(totalW), String(headerH), JSON.stringify(makeCells(botItems))])
    const footerTxt = manifest.footer ?? `Saier Engine (Rust + wgpu + MCP)  •  Pilot (N=1)  •  Est. API Cost (${currency.toUpperCase()})`
    runSwift(SWIFT_FOOTER, [footer, String(totalW), String(footerH), footerTxt])

    const imgOf = (item: LoadedRun | 'ref' | 'info'): string => {
      if (item === 'ref')
        return refPath
      if (item === 'info')
        return infoCard
      return join(item.dir, 'final-canvas.png')
    }

    const allItems = [...topItems, ...botItems]
    const inputs: string[] = ['-i', topHdr, '-i', botHdr, '-i', footer]
    for (const it of allItems)
      inputs.push('-i', imgOf(it))
    inputs.push('-f', 'lavfi', '-i', `color=c=#30363D:s=${gap}x${panel}`)
    inputs.push('-f', 'lavfi', '-i', `color=c=#30363D:s=${totalW}x${gap}`)

    const dvIdx = 3 + allItems.length
    const dhIdx = dvIdx + 1
    const nDv = (cols - 1) * 2
    const scales = allItems.map((_, i) => `[${3 + i}:v]scale=${panel}:${panel}:flags=lanczos[s${i}]`)
    scales.push(`[${dvIdx}:v]trim=end_frame=1,split=${nDv}${Array.from({ length: nDv }, (_, i) => `[dv${i}]`).join('')}`)
    scales.push(`[${dhIdx}:v]trim=end_frame=1[dh]`)

    const r1Parts = Array.from({ length: cols }, (_, i) => (i < cols - 1 ? `[s${i}][dv${i}]` : `[s${i}]`)).join('')
    const r2Parts = Array.from({ length: cols }, (_, i) => (i < cols - 1 ? `[s${cols + i}][dv${(cols - 1) + i}]` : `[s${cols + i}]`)).join('')
    const fc = [
      ...scales,
      `${r1Parts}hstack=inputs=${2 * cols - 1}[r1]`,
      `${r2Parts}hstack=inputs=${2 * cols - 1}[r2]`,
      `[0:v][r1][dh][1:v][r2][2:v]vstack=inputs=6${padTo1080}`,
    ].join(';')

    runFfmpeg([...inputs, '-filter_complex', fc, '-frames:v', '1', join(outDir, `comparison-${layout}-${currency}.png`)])

    if (!noVideo) {
      const maxDur = Math.max(...allItems.filter((it): it is LoadedRun => typeof it === 'object').map(it => it.duration))
      const finalDur = maxDur + Math.max(0, extraHold)
      const vInputs: string[] = [
        '-loop',
        '1',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        topHdr,
        '-loop',
        '1',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        botHdr,
        '-loop',
        '1',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        footer,
      ]
      const vFilters: string[] = []
      allItems.forEach((it, idx) => {
        const inIdx = 3 + idx
        if (typeof it === 'object') {
          vInputs.push('-i', join(it.dir, 'trajectory-replay.mp4'))
          const pad = Math.max(0.05, finalDur - it.duration + 0.05)
          vFilters.push(`[${inIdx}:v]scale=${panel}:${panel}:flags=lanczos,tpad=stop_mode=clone:stop_duration=${pad.toFixed(2)}[v${idx}]`)
        }
        else {
          vInputs.push('-loop', '1', '-t', finalDur.toFixed(3), '-r', '30', '-i', imgOf(it))
          vFilters.push(`[${inIdx}:v]scale=${panel}:${panel}:flags=lanczos[v${idx}]`)
        }
      })
      vInputs.push(
        '-f',
        'lavfi',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        `color=c=#30363D:s=${gap}x${panel}:r=30`,
        '-f',
        'lavfi',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        `color=c=#30363D:s=${totalW}x${gap}:r=30`,
      )
      vFilters.push(`[${dvIdx}:v]split=${nDv}${Array.from({ length: nDv }, (_, i) => `[dv${i}]`).join('')}`)
      const vr1 = Array.from({ length: cols }, (_, i) => (i < cols - 1 ? `[v${i}][dv${i}]` : `[v${i}]`)).join('')
      const vr2 = Array.from({ length: cols }, (_, i) => (i < cols - 1 ? `[v${cols + i}][dv${(cols - 1) + i}]` : `[v${cols + i}]`)).join('')
      const vFc = [
        ...vFilters,
        `${vr1}hstack=inputs=${2 * cols - 1}[r1]`,
        `${vr2}hstack=inputs=${2 * cols - 1}[r2]`,
        `[0:v][r1][${dhIdx}:v][1:v][r2][2:v]vstack=inputs=6${padTo1080},format=yuv420p[outv]`,
      ].join(';')
      runFfmpeg([
        ...vInputs,
        '-filter_complex',
        vFc,
        '-map',
        '[outv]',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-c:v',
        'libx264',
        '-crf',
        '18',
        '-preset',
        'medium',
        '-movflags',
        '+faststart',
        join(outDir, `showcase-${layout}-${currency}.mp4`),
      ])
    }
  }
  finally {
    rmSync(scratchDir, { recursive: true, force: true })
  }
}

function renderDouyin9x16(
  manifest: CohortManifest,
  runs: LoadedRun[],
  options: { currency: 'usd' | 'cny', fxRate: number, outDir: string, noVideo: boolean, extraHold: number },
): void {
  validateComposeRunCount('douyin-9x16', runs.length)
  const { currency, fxRate, outDir, noVideo, extraHold } = options
  mkdirSync(outDir, { recursive: true })
  const refPath = manifest.ref_path ? resolve(REPO_ROOT, manifest.ref_path) : join(BENCH_DIR, 'tasks/avatar-chibi-v1/ref.jpg')
  const [w, panel, marginX, gapX, hdrH, gapY] = [1080, 488, 36, 32, 32, 8]

  const scratchDir = mkdtempSync(join(tmpdir(), 'saier-bench-douyin-'))
  try {
    const topP = join(scratchDir, 'dy-top.png')
    const heroP = join(scratchDir, 'dy-hero.png')
    const ftrP = join(scratchDir, 'dy-ftr.png')
    const rowHdrs = [0, 1, 2].map(i => join(scratchDir, `dy-r${i}.png`))

    const title = manifest.douyin_title ?? '禁用AI生图！6大模型一笔一画临摹头像'
    const sub = manifest.douyin_subtitle ?? `Saier 开源画板引擎 · Pilot (N=1) · 公开API估算 (${currency.toUpperCase()})`
    const ftrTxt = manifest.footer ?? 'GitHub: YunYouJun/saier  ·  100% 可编辑 .saier 工程  ·  Est. API Cost'
    runSwift(SWIFT_DY_TOP, [topP, String(w), '96', title, sub])
    runSwift(SWIFT_DY_HERO, [heroP, refPath, String(w), '204'])
    runSwift(SWIFT_FOOTER, [ftrP, String(w), '36', ftrTxt])

    const pairs: Array<[LoadedRun, LoadedRun]> = [[runs[0], runs[1]], [runs[2], runs[3]], [runs[4], runs[5]]]
    pairs.forEach(([rl, rr], idx) => {
      const cols = [
        { x: marginX, w: panel, title: rl.label, subtitle: formatSubtitle(rl, currency, fxRate) },
        { x: marginX + panel + gapX, w: panel, title: rr.label, subtitle: formatSubtitle(rr, currency, fxRate) },
      ]
      runSwift(SWIFT_DY_ROW_HDR, [rowHdrs[idx], String(w), String(hdrH), JSON.stringify(cols)])
    })

    const sInputs: string[] = ['-i', topP, '-i', heroP, '-i', ftrP, ...rowHdrs.flatMap(rh => ['-i', rh])]
    for (const r of runs.slice(0, 6))
      sInputs.push('-i', join(r.dir, 'final-canvas.png'))
    sInputs.push(
      '-f',
      'lavfi',
      '-i',
      `color=c=#0D1117:s=${marginX}x${panel}`,
      '-f',
      'lavfi',
      '-i',
      `color=c=#30363D:s=${gapX}x${panel}`,
      '-f',
      'lavfi',
      '-i',
      `color=c=#30363D:s=${w}x${gapY}`,
    )
    const sFilters: string[] = [
      ...Array.from({ length: 6 }, (_, i) => `[${6 + i}:v]scale=${panel}:${panel}:flags=lanczos[v${i}]`),
      '[12:v]trim=end_frame=1,split=6[ml0][mr0][ml1][mr1][ml2][mr2]',
      '[13:v]trim=end_frame=1,split=3[gx0][gx1][gx2]',
      '[14:v]trim=end_frame=1,split=3[gy0][gy1][gy2]',
      ...[0, 1, 2].map(row => `[ml${row}][v${row * 2}][gx${row}][v${row * 2 + 1}][mr${row}]hstack=inputs=5[row${row}]`),
      '[0:v][1:v][gy0][3:v][row0][gy1][4:v][row1][gy2][5:v][row2][2:v]vstack=inputs=12',
    ]
    runFfmpeg([...sInputs, '-filter_complex', sFilters.join(';'), '-frames:v', '1', join(outDir, `comparison-douyin-9x16-${currency}.png`)])

    if (!noVideo) {
      const maxDur = Math.max(...runs.slice(0, 6).map(r => r.duration))
      const finalDur = maxDur + Math.max(0, extraHold)
      const vInputs: string[] = [
        '-loop',
        '1',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        topP,
        '-loop',
        '1',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        heroP,
        '-loop',
        '1',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        ftrP,
        ...rowHdrs.flatMap(rh => ['-loop', '1', '-t', finalDur.toFixed(3), '-r', '30', '-i', rh]),
      ]
      const vFilters: string[] = []
      runs.slice(0, 6).forEach((r, i) => {
        const pad = Math.max(0.05, finalDur - r.duration + 0.05)
        vInputs.push('-i', join(r.dir, 'trajectory-replay.mp4'))
        vFilters.push(`[${6 + i}:v]scale=${panel}:${panel}:flags=lanczos,tpad=stop_mode=clone:stop_duration=${pad.toFixed(2)}[v${i}]`)
      })
      vInputs.push(
        '-f',
        'lavfi',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        `color=c=#0D1117:s=${marginX}x${panel}:r=30`,
        '-f',
        'lavfi',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        `color=c=#30363D:s=${gapX}x${panel}:r=30`,
        '-f',
        'lavfi',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-i',
        `color=c=#30363D:s=${w}x${gapY}:r=30`,
      )
      vFilters.push(
        '[12:v]split=6[ml0][mr0][ml1][mr1][ml2][mr2]',
        '[13:v]split=3[gx0][gx1][gx2]',
        '[14:v]split=3[gy0][gy1][gy2]',
        ...[0, 1, 2].map(row => `[ml${row}][v${row * 2}][gx${row}][v${row * 2 + 1}][mr${row}]hstack=inputs=5[row${row}]`),
        '[0:v][1:v][gy0][3:v][row0][gy1][4:v][row1][gy2][5:v][row2][2:v]vstack=inputs=12,format=yuv420p[outv]',
      )
      runFfmpeg([
        ...vInputs,
        '-filter_complex',
        vFilters.join(';'),
        '-map',
        '[outv]',
        '-t',
        finalDur.toFixed(3),
        '-r',
        '30',
        '-c:v',
        'libx264',
        '-crf',
        '18',
        '-preset',
        'medium',
        '-movflags',
        '+faststart',
        join(outDir, `showcase-douyin-9x16-${currency}.mp4`),
      ])
    }
  }
  finally {
    rmSync(scratchDir, { recursive: true, force: true })
  }
}

function syncSummary(manifestPath: string, writeDshMeta: boolean): void {
  const manifest = JSON.parse(readFileSync(manifestPath, 'utf8')) as CohortManifest
  const pricing = loadPricingTable()
  const fxRate = Number(pricing.usd_to_cny ?? 7.0)

  interface SummaryRow {
    id: string
    label: string
    effort: string | null
    cohort: string
    runner: string
    cli_model: string
    elapsed_secs: number
    timed_out: boolean
    batches: number
    fills: number
    strokes: number
    ops: number
    total_points: number
    layers: number
    usage: TokenUsage | null
    cost: CostResult
    audit: Omit<AuditReport, 'run_dir' | 'parity_error'>
  }

  const records: SummaryRow[] = []
  for (const item of manifest.runs) {
    const entry = loadRunEntry(item.dir, item, pricing)
    const audit = auditRunDir(item.dir, { checkParity: true })
    const cleanAudit: Omit<AuditReport, 'run_dir' | 'parity_error'> = {
      passed: audit.passed,
      fair_play_ok: audit.fair_play_ok,
      fair_play_scope: audit.fair_play_scope,
      scanned_scripts: audit.scanned_scripts,
      violations: audit.violations,
      missing_files: audit.missing_files,
      artifact_errors: audit.artifact_errors,
      dropped_frames: audit.dropped_frames,
      parity: audit.parity,
    }

    if (writeDshMeta && item.update_meta) {
      const metaPath = join(item.dir, 'meta.json')
      const meta = JSON.parse(readFileSync(metaPath, 'utf8')) as Record<string, unknown>
      if (entry.usage)
        meta.usage = entry.usage
      meta.cost = entry.cost
      meta.audit = cleanAudit
      writeFileSync(metaPath, `${JSON.stringify(meta, null, 2)}\n`, 'utf8')
    }

    records.push({
      id: entry.id,
      label: entry.label,
      effort: entry.effort,
      cohort: item.cohort ?? 'unknown',
      runner: entry.runner,
      cli_model: entry.cli_model,
      elapsed_secs: entry.elapsed_secs,
      timed_out: entry.timed_out,
      batches: entry.batches,
      fills: entry.fills,
      strokes: entry.strokes,
      ops: entry.ops,
      total_points: entry.total_points,
      layers: entry.layers,
      usage: entry.usage,
      cost: entry.cost,
      audit: cleanAudit,
    })
  }

  const summary = {
    benchmark: 'saier-painting-benchmark',
    task: 'avatar-chibi-v1',
    protocol_tier: 'pilot-n1-showcase',
    effective_date: pricing.effective_date,
    usd_to_cny: fxRate,
    runs: records,
  }
  writeFileSync(join(BENCH_DIR, 'latest.json'), `${JSON.stringify(summary, null, 2)}\n`, 'utf8')

  const lines = [
    '# Saier Painting Benchmark — Latest Summary (`avatar-chibi-v1`, Pilot `N=1`)',
    '',
    `- **Pricing Snapshot**: \`${pricing.effective_date}\` (\`1 USD = ${fxRate.toFixed(2)} CNY\`)`,
    '- **Cohort Note**: Round 1 (`codex` / `agy`) and Round 2+ (`dsh + magpie`) are labeled by harness; legacy runs without token breakdowns show `N/A` rather than fabricated costs.',
    '',
    '| Model | Cohort / Harness | Time | Ops (Pts) | Layers | Tokens | Est. USD (X) | Est. CNY (Douyin) | Live vs Replay MAE (Full / FG) | Audit |',
    '| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: | :---: |',
  ]

  for (const r of [...records].sort((a, b) => a.elapsed_secs - b.elapsed_secs)) {
    const p = r.audit.parity
    const maeStr = p ? `${p.live_vs_replay_mae.toFixed(2)} / ${p.live_vs_replay_fg_mae.toFixed(2)}` : 'N/A'
    let tokStr = formatTokens(r.usage?.total_tokens)
    if (r.usage?.total_tokens && r.usage.input_tokens == null)
      tokStr += ' (total)'
    const usdStr = formatCost(r.cost.est_cost_usd, 'usd', fxRate)
    const cnyStr = formatCost(r.cost.est_cost_usd, 'cny', fxRate)
    const auditOk = r.audit.passed ? (r.timed_out ? '✅ PASS (timeout)' : '✅ PASS') : (r.timed_out ? '❌ FAIL (timeout)' : '❌ FAIL')
    lines.push(
      `| **${r.label}** | \`${r.cohort}\` (\`${r.runner}\`) | ${r.elapsed_secs.toFixed(0)}s | ${r.ops} (${r.total_points.toLocaleString('en-US')}) | ${r.layers}L | ${tokStr} | ${usdStr} | ${cnyStr} | ${maeStr} | ${auditOk} |`,
    )
  }

  writeFileSync(join(BENCH_DIR, 'latest.md'), `${lines.join('\n')}\n`, 'utf8')
  process.stdout.write(`${JSON.stringify({ synced: records.length, latest_json: join(BENCH_DIR, 'latest.json') }, null, 2)}\n`)
}

function main(): void {
  const rawArgs = process.argv.slice(2)
  const { values } = parseArgs({
    args: rawArgs[0] === '--' ? rawArgs.slice(1) : rawArgs,
    options: {
      'manifest': { type: 'string' },
      'layout': { type: 'string', default: '2x4' },
      'currency': { type: 'string', default: 'usd' },
      'out-dir': { type: 'string' },
      'extra-hold': { type: 'string', default: '3.0' },
      'no-video': { type: 'boolean', default: false },
      'sync-summary': { type: 'boolean', default: false },
      'no-update-meta': { type: 'boolean', default: false },
    },
  })

  if (!values.manifest)
    throw new Error('Provide --manifest <path>')

  if (values['sync-summary']) {
    syncSummary(values.manifest, !values['no-update-meta'])
    return
  }

  if (!values['out-dir'])
    throw new Error('Provide --out-dir or --sync-summary')

  const manifest = JSON.parse(readFileSync(values.manifest, 'utf8')) as CohortManifest
  const { layout, currency, extraHold } = validateComposeCliOptions({
    layout: values.layout,
    currency: values.currency,
    extraHold: Number(values['extra-hold']),
    runCount: manifest.runs.length,
  })
  const pricing = loadPricingTable()
  const fxRate = Number(pricing.usd_to_cny ?? 7.0)
  const runs = manifest.runs.map(item => loadRunEntry(item.dir, item, pricing))

  if (layout === 'douyin-9x16')
    renderDouyin9x16(manifest, runs, { currency, fxRate, outDir: values['out-dir'], noVideo: values['no-video'], extraHold })
  else
    renderLandscape(manifest, runs, { layout, currency, fxRate, outDir: values['out-dir'], noVideo: values['no-video'], extraHold })
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  main()
