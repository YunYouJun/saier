#!/usr/bin/env node
import type { ReleaseChange } from './release-notes-zh.ts'
import { execFileSync } from 'node:child_process'
import { appendFileSync, readFileSync } from 'node:fs'
import { resolve } from 'node:path'
import process from 'node:process'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'
import { compareSemVer, parseSemVer } from './generate-release-manifest.ts'
import { describeChange, formatChanges } from './release-notes-zh.ts'

type Platform = 'macos' | 'windows'
type Product = 'studio' | 'merch'

interface Track {
  tag: string
  product: Product
  platforms: Platform[]
  preview: boolean
}

interface Options {
  tag: string
  ref?: string
  cwd?: string
  publishedTags: readonly string[]
}

interface Notes {
  previous: Partial<Record<Platform, string>>
  markdown: string
}

function track(tag: string): Track {
  const match = /^(studio|merch(?:-(macos|windows))?)-v\d\S*$/.exec(tag)
  if (!match || match[0] !== tag)
    throw new Error('Expected studio-v*, merch-v*, merch-macos-v* or merch-windows-v*')
  return {
    tag,
    product: match[1] === 'studio' ? 'studio' : 'merch',
    platforms: match[2] ? [match[2] as Platform] : ['macos', 'windows'],
    preview: parseSemVer(tag).prerelease.length > 0,
  }
}

function git(cwd: string, ...args: string[]): string {
  return execFileSync('git', args, { cwd, encoding: 'utf8', maxBuffer: 16 * 1024 * 1024 }).trimEnd()
}

// Git tags can precede a failed build. Only published releases are baselines.
// A combined release supersedes each OS; a platform hotfix only advances that OS.
function baselines(cwd: string, sha: string, current: Track, published: readonly string[]) {
  const local = new Set(git(cwd, 'tag', '--list').split('\n'))
  const candidates: Track[] = []
  for (const tag of published) {
    if (!local.has(tag) || !tag.startsWith(`${current.product}-`))
      continue
    let candidate: Track
    try {
      candidate = track(tag)
    }
    catch {
      continue // Ignore other tag namespaces and historical non-SemVer tags.
    }
    if ((current.preview || !candidate.preview) && compareSemVer(tag, current.tag) < 0)
      candidates.push(candidate)
  }

  // Some early Studio releases predate a history rewrite. Never use an unrelated
  // branch as a range boundary; an identical complete tree in this history is safe.
  const history = new Set<string>()
  const trees = new Map<string, string>()
  for (const row of git(cwd, 'log', '--format=%H %T', sha).split('\n')) {
    const [commit, tree] = row.split(' ')
    history.add(commit)
    if (!trees.has(tree))
      trees.set(tree, commit)
  }
  const result = new Map<Platform, { tag: string, commit: string }>()
  for (const candidate of candidates.sort((a, b) => compareSemVer(b.tag, a.tag))) {
    const platforms = candidate.platforms.filter(p => current.platforms.includes(p) && !result.has(p))
    if (!platforms.length)
      continue
    const ref = `refs/tags/${candidate.tag}`
    const [id, tree] = git(cwd, 'rev-parse', `${ref}^{commit}`, `${ref}^{tree}`).split('\n')
    const commit = history.has(id) ? id : trees.get(tree)
    if (!commit)
      continue
    for (const platform of platforms)
      result.set(platform, { tag: candidate.tag, commit })
    if (result.size === current.platforms.length)
      break
  }
  return result
}

function paths(product: Product, platform: Platform): string[] {
  const common = product === 'merch'
    ? ['crates/saier-merch-core', 'crates/saier-merch-ffi', 'crates/saier-merch-render', 'crates/saier-merch-mcp']
    : [
        'crates/saier-studio',
        'crates/saier-studio-ffi',
        'crates/saier-gpu',
        'crates/saier-brush',
        'crates/saier-scene',
        'crates/saier-command',
        'crates/saier-storage',
        'crates/saier-timelapse',
        'crates/saier-mcp',
        'addons/blender-saier-bridge',
      ]
  const native = product === 'merch'
    ? (platform === 'macos' ? 'apps/merch-apple' : 'apps/merch-windows')
    : `apps/${platform}`
  return [
    native,
    ...common,
    ':(exclude,glob)**/*.md',
    ':(exclude,glob)**/tests/**',
    ':(exclude,glob)**/Tests/**',
    ':(exclude,glob)**/*.Tests/**',
    ':(exclude,glob)**/*Tests.cs',
    ':(exclude,glob)**/benches/**',
    ':(exclude)apps/merch-apple/Sources/SaierMerchIOSApp',
  ]
}

/** Generate a Chinese section without publishing anything or reading the working tree. */
export function generateReleaseNotes(options: Options): Notes {
  const { tag, ref = `refs/tags/${tag}`, cwd = process.cwd(), publishedTags } = options
  const current = track(tag)
  if (git(cwd, 'rev-parse', '--is-shallow-repository') !== 'false')
    throw new Error('Release notes need complete history and tags (fetch-depth: 0)')
  const sha = git(cwd, 'rev-parse', '--verify', '--end-of-options', `${ref}^{commit}`)
  const bases = baselines(cwd, sha, current, publishedTags)
  const previous: Notes['previous'] = {}
  const items = new Map<string, { change: ReleaseChange, platforms: Set<Platform> }>()

  for (const platform of current.platforms) {
    const base = bases.get(platform)
    if (base)
      previous[platform] = base.tag
    const range = base ? `${base.commit}..${sha}` : sha
    const records = git(cwd, 'log', '--topo-order', '--no-merges', '--no-renames', '-z', '--format=%H%x00%B', range, '--', ...paths(current.product, platform)).split('\0')
    const reverted = new Set<string>()
    for (let i = 0; i + 1 < records.length; i += 2) {
      if (reverted.has(records[i]))
        continue
      const message = records[i + 1]
      const revert = /^This reverts commit ([a-f0-9]{40,64})\.$/m.exec(message)
      if (revert) {
        reverted.add(revert[1])
        continue
      }
      for (const change of describeChange(message, current.product, platform)) {
        const item = items.get(change.text) ?? { change, platforms: new Set<Platform>() }
        if (change.priority < item.change.priority)
          item.change = change
        item.platforms.add(platform)
        items.set(change.text, item)
      }
    }
  }

  const changes = [...items].map(([text, item]) => {
    const os = item.platforms.has('windows') ? 'Windows' : 'macOS'
    const prefix = item.platforms.size < current.platforms.length && !text.includes(os) ? `（${os}）` : ''
    return { ...item.change, text: prefix + text }
  })
  return { previous, markdown: formatChanges(changes) }
}

function block(name: string, body: string): string {
  return `<!-- saier-${name}:start -->\n\n${body.trim()}\n\n<!-- saier-${name}:end -->`
}

/** Refresh generated sections without overwriting editorial notes on a retry. */
export function composeReleaseBody(changes: string, downloads: string, existing = ''): string {
  const manual = existing.replaceAll('\r\n', '\n')
    .replace(/<!-- saier-(changelog|downloads):start -->[\s\S]*?<!-- saier-\1:end -->/g, '')
    .trim()
  // Releases made before managed blocks consisted of just the downloads template.
  const retained = manual.replace(downloads.trim(), '').trim()
  const includeChanges = changes && !/^#{2,3}\s+更新内容\s*$/m.test(retained)
  return [
    includeChanges ? block('changelog', changes) : '',
    retained,
    block('downloads', downloads),
  ].filter(Boolean).join('\n\n')
}

function main(): void {
  const { values } = parseArgs({
    options: {
      'tag': { type: 'string' },
      'ref': { type: 'string' },
      'published-tags': { type: 'string' },
      'downloads': { type: 'string' },
      'existing': { type: 'string' },
    },
  })
  const tag = values.tag
  if (!tag)
    throw new Error('Usage: pnpm release:notes --tag <release tag> [--ref HEAD] [--published-tags <file>]')
  const target = track(tag)
  const raw = values['published-tags']
    ? readFileSync(values['published-tags'], 'utf8')
    : execFileSync('gh', [
        'api',
        '--paginate',
        'repos/{owner}/{repo}/releases?per_page=100',
        '--jq',
        `.[] | select(.draft == false and .published_at != null${
          target.preview ? '' : ' and .prerelease == false'}) | .tag_name`,
      ], { encoding: 'utf8', timeout: 30_000 })
  const { previous, markdown } = generateReleaseNotes({ tag, ref: values.ref, publishedTags: raw.trim().split(/\r?\n/) })
  const ranges = target.platforms.map(p => `${p} ${previous[p] ?? '首次发布'} → ${tag}`).join(' / ')
  console.error(ranges)
  if (process.env.GITHUB_STEP_SUMMARY)
    appendFileSync(process.env.GITHUB_STEP_SUMMARY, `${ranges}\n\n${markdown || '没有可单独列出的用户可见改动。'}\n`)
  const existing = values.existing ? readFileSync(values.existing, 'utf8') : ''
  console.log(values.downloads ? composeReleaseBody(markdown, values.downloads, existing) : markdown)
}

if (process.argv[1] && import.meta.url === pathToFileURL(resolve(process.argv[1])).href)
  main()
