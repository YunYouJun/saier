import { Buffer } from 'node:buffer'
import { execFileSync, spawnSync } from 'node:child_process'
import { closeSync, existsSync, openSync, readdirSync, readFileSync, readSync, statSync } from 'node:fs'
import { extname, join, relative } from 'node:path'
import process from 'node:process'
import { DatabaseSync } from 'node:sqlite'
import { pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'

export interface ParityMetrics {
  live_vs_replay_mae: number
  live_vs_replay_fg_mae: number
  foreground_ratio: number
}

export interface AuditReport {
  run_dir: string
  passed: boolean
  fair_play_ok: boolean
  fair_play_scope: 'static_heuristic' | 'static_heuristic_plus_mcp_logs'
  scanned_scripts: string[]
  violations: string[]
  missing_files: string[]
  artifact_errors: string[]
  dropped_frames: number | null
  parity: ParityMetrics | null
  parity_error: string | null
}

export const PAINT_SCRIPT_CANDIDATES = ['paint.ts', 'paint.mjs', 'paint.py'] as const

export const REQUIRED_ARTIFACT_FILES = [
  'study.saier',
  'final-canvas.png',
  'replay-100.png',
  'trajectory-replay.mp4',
  'timelapse.mp4',
  'recording-status.json',
  'meta.json',
] as const

const FORBIDDEN_TS_IMPORTS = new Set([
  'sharp',
  'jimp',
  'canvas',
  '@napi-rs/canvas',
  'pngjs',
  'jpeg-js',
  'get-pixels',
  'opencv4nodejs',
])

const FORBIDDEN_PY_IMPORTS = new Set([
  'PIL',
  'Pillow',
  'cv2',
  'imageio',
  'skimage',
  'matplotlib',
  'scipy',
])

const FORBIDDEN_LITERALS = ['raster_apply_patch'] as const
const FORBIDDEN_REF_NAMES = ['ref.jpg', 'ref-grid.png'] as const

function stripJsComments(source: string): string {
  // Replace // and /* */ comments with spaces/newlines while keeping string & template literals intact.
  let out = ''
  let i = 0
  const n = source.length
  let quote: string | null = null
  let lineComment = false
  let blockComment = false

  while (i < n) {
    const ch = source[i]
    const next = source[i + 1] ?? ''
    if (lineComment) {
      if (ch === '\n') {
        lineComment = false
        out += '\n'
      }
      i++
      continue
    }
    if (blockComment) {
      if (ch === '*' && next === '/') {
        blockComment = false
        i += 2
      }
      else {
        if (ch === '\n')
          out += '\n'
        i++
      }
      continue
    }
    if (quote) {
      out += ch
      if (ch === '\\' && i + 1 < n) {
        out += next
        i += 2
        continue
      }
      if (ch === quote)
        quote = null
      i++
      continue
    }
    if (ch === '/' && next === '/') {
      lineComment = true
      i += 2
      continue
    }
    if (ch === '/' && next === '*') {
      blockComment = true
      i += 2
      continue
    }
    if (ch === '\'' || ch === '"' || ch === '`')
      quote = ch
    out += ch
    i++
  }
  return out
}

function stripPythonCommentsAndDocstrings(source: string): string {
  // Strip # comments and standalone triple-quoted docstring statements while preserving code strings.
  const out: string[] = []
  let i = 0
  const n = source.length
  let atStatementStart = true

  while (i < n) {
    const ch = source[i]
    if (ch === ' ' || ch === '\t') {
      out.push(ch)
      i++
      continue
    }
    if (ch === '\n') {
      out.push('\n')
      atStatementStart = true
      i++
      continue
    }
    if (ch === '#') {
      while (i < n && source[i] !== '\n')
        i++
      continue
    }

    const tri = source.slice(i, i + 3)
    if (tri === '"""' || tri === '\'\'\'') {
      const end = source.indexOf(tri, i + 3)
      const closeIdx = end === -1 ? n : end + 3
      const raw = source.slice(i, closeIdx)
      // Check if trailing content on closing line is only whitespace/comment
      let trailing = closeIdx
      while (trailing < n && (source[trailing] === ' ' || source[trailing] === '\t'))
        trailing++
      const isDocstring = atStatementStart && (trailing >= n || source[trailing] === '\n' || source[trailing] === '#')
      if (isDocstring) {
        out.push(raw.replace(/[^\n]/g, ' '))
      }
      else {
        out.push(raw)
      }
      atStatementStart = false
      i = closeIdx
      continue
    }

    if (ch === '"' || ch === '\'') {
      const q = ch
      out.push(ch)
      i++
      while (i < n) {
        const c = source[i]
        out.push(c)
        if (c === '\\' && i + 1 < n) {
          out.push(source[i + 1])
          i += 2
          continue
        }
        i++
        if (c === q)
          break
      }
      atStatementStart = false
      continue
    }

    out.push(ch)
    if (ch !== ':')
      atStatementStart = false
    i++
  }
  return out.join('')
}

/** Audit a paint script (`paint.ts`, `paint.mjs`, or legacy `paint.py`) for fair-play violations. */
export function auditPaintScript(paintPath: string): string[] {
  const source = readFileSync(paintPath, 'utf8')
  const ext = extname(paintPath).toLowerCase()
  const isPython = ext === '.py'
  const stripped = isPython ? stripPythonCommentsAndDocstrings(source) : stripJsComments(source)
  const lines = stripped.split('\n')
  const violations: string[] = []

  lines.forEach((line, idx) => {
    const lineNo = idx + 1
    if (isPython) {
      const imp = line.match(/^\s*(?:from\s+([\w.]+)|import\s+(.+))/)
      if (imp) {
        const rawMods = imp[1] ? [imp[1]] : imp[2].split(',')
        for (const rawMod of rawMods) {
          const clean = rawMod.trim().split(/\s+as\s+/)[0]?.trim()
          const root = clean?.split('.')[0]
          if (root && FORBIDDEN_PY_IMPORTS.has(root))
            violations.push(`line ${lineNo}: forbidden import \`${clean}\``)
        }
      }
    }
    else {
      const esm = line.match(/(?:\bfrom\s+|\bimport\s+)['"]([^'"]+)['"]|(?:\bimport|\brequire)\(\s*['"]([^'"]+)['"]/)
      if (esm) {
        const pkg = esm[1] ?? esm[2]
        const root = pkg.startsWith('@') ? pkg.split('/').slice(0, 2).join('/') : pkg.split('/')[0]
        if (FORBIDDEN_TS_IMPORTS.has(root))
          violations.push(`line ${lineNo}: forbidden import \`${pkg}\``)
      }
    }

    for (const tok of FORBIDDEN_LITERALS) {
      if (line.includes(tok))
        violations.push(`line ${lineNo}: forbidden tool string \`${tok}\``)
    }
    for (const ref of FORBIDDEN_REF_NAMES) {
      if (line.includes(ref))
        violations.push(`line ${lineNo}: references target image \`${ref}\``)
    }
  })

  return violations
}

const mediaBinCache = new Map<string, string>()

/** Resolve ffmpeg / ffprobe from env override, PATH, or Homebrew fallback without hardcoding macOS paths. */
export function resolveMediaBin(envVar: 'FFMPEG_BIN' | 'FFPROBE_BIN', defaultCmd: string, homebrewFallback: string): string {
  const override = process.env[envVar]
  if (override)
    return override
  const cacheKey = `${envVar}:${defaultCmd}`
  const cached = mediaBinCache.get(cacheKey)
  if (cached)
    return cached

  const probe = spawnSync(defaultCmd, ['-version'], { stdio: 'ignore' })
  if (!probe.error && probe.status === 0) {
    mediaBinCache.set(cacheKey, defaultCmd)
    return defaultCmd
  }
  if (existsSync(homebrewFallback)) {
    mediaBinCache.set(cacheKey, homebrewFallback)
    return homebrewFallback
  }
  mediaBinCache.set(cacheKey, defaultCmd)
  return defaultCmd
}

function decodePngRgbOverWhite(pngPath: string, size = 768): Buffer {
  const ffmpegBin = resolveMediaBin('FFMPEG_BIN', 'ffmpeg', '/opt/homebrew/bin/ffmpeg')
  return execFileSync(
    ffmpegBin,
    [
      '-v',
      'error',
      '-f',
      'lavfi',
      '-i',
      `color=c=white:s=${size}x${size}`,
      '-i',
      pngPath,
      '-filter_complex',
      `[1:v]scale=${size}:${size}:flags=lanczos[fg];[0:v][fg]overlay=0:0:shortest=1,format=rgb24`,
      '-frames:v',
      '1',
      '-f',
      'rawvideo',
      '-pix_fmt',
      'rgb24',
      '-',
    ],
    { maxBuffer: size * size * 4 },
  )
}

/** Compare live final-canvas.png and replay-100.png (full-frame & foreground MAE). */
export function computeParityMetrics(livePng: string, replayPng: string): ParityMetrics {
  const a = decodePngRgbOverWhite(livePng)
  const b = decodePngRgbOverWhite(replayPng)
  if (a.length !== b.length || a.length === 0)
    throw new Error(`Pixel buffer mismatch: ${a.length} vs ${b.length}`)

  let totalDiff = 0
  let fgDiff = 0
  let fgChannels = 0

  for (let i = 0; i < a.length; i += 3) {
    const dr = Math.abs(a[i] - b[i])
    const dg = Math.abs(a[i + 1] - b[i + 1])
    const db = Math.abs(a[i + 2] - b[i + 2])
    totalDiff += dr + dg + db
    if (
      a[i] < 247 || a[i + 1] < 247 || a[i + 2] < 247
      || b[i] < 247 || b[i + 1] < 247 || b[i + 2] < 247
    ) {
      fgDiff += dr + dg + db
      fgChannels += 3
    }
  }

  return {
    live_vs_replay_mae: Number((totalDiff / a.length).toFixed(4)),
    live_vs_replay_fg_mae: fgChannels ? Number((fgDiff / fgChannels).toFixed(4)) : 0,
    foreground_ratio: Number((fgChannels / a.length).toFixed(4)),
  }
}

const SCRIPT_EXTS = new Set(['.ts', '.mts', '.js', '.mjs', '.cjs', '.py'])

function collectScriptFiles(rootDir: string): string[] {
  const out: string[] = []
  const walk = (dir: string): void => {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      if (entry.name.startsWith('.') || entry.name === 'node_modules')
        continue
      const full = join(dir, entry.name)
      if (entry.isDirectory()) {
        walk(full)
      }
      else if (entry.isFile() && SCRIPT_EXTS.has(extname(entry.name).toLowerCase())) {
        out.push(full)
      }
    }
  }
  if (existsSync(rootDir))
    walk(rootDir)
  out.sort()
  return out
}

function readHeaderBytes(filePath: string, length: number): Buffer {
  const buf = Buffer.alloc(length)
  const fd = openSync(filePath, 'r')
  try {
    const n = readSync(fd, buf, 0, length, 0)
    return buf.subarray(0, n)
  }
  finally {
    closeSync(fd)
  }
}

export function readPngDimensions(pngPath: string): { width: number, height: number } | null {
  try {
    if (statSync(pngPath).size < 24)
      return null
    const hdr = readHeaderBytes(pngPath, 24)
    const sig = Buffer.from([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A])
    if (hdr.length < 24 || !hdr.subarray(0, 8).equals(sig))
      return null
    if (hdr.subarray(12, 16).toString('ascii') !== 'IHDR')
      return null
    return {
      width: hdr.readUInt32BE(16),
      height: hdr.readUInt32BE(20),
    }
  }
  catch {
    return null
  }
}

function isNonNegInt(v: unknown): v is number {
  return typeof v === 'number' && Number.isFinite(v) && Number.isInteger(v) && v >= 0
}

function isValidSaierSqlite(filePath: string): boolean {
  try {
    if (statSync(filePath).size < 100)
      return false
    const hdr = readHeaderBytes(filePath, 16)
    if (hdr.toString('ascii') !== 'SQLite format 3\0')
      return false
    const db = new DatabaseSync(filePath, { readOnly: true })
    try {
      const check = db.prepare('PRAGMA quick_check').get() as Record<string, unknown> | undefined
      const checkVal = check ? Object.values(check)[0] : null
      if (checkVal !== 'ok')
        return false
      const tables = db.prepare('SELECT name FROM sqlite_master WHERE type = \'table\'').all() as Array<{ name: string }>
      const names = new Set(tables.map(t => t.name))
      if (!names.has('meta') || !names.has('tiles') || !names.has('history'))
        return false
      const row = db.prepare('SELECT ((SELECT count(*) FROM tiles) + (SELECT count(*) FROM history)) AS cnt').get() as { cnt: number }
      return Number(row?.cnt ?? 0) > 0
    }
    finally {
      db.close()
    }
  }
  catch {
    return false
  }
}

function hasValidVideoStream(filePath: string, checkStreams: boolean): boolean {
  try {
    if (statSync(filePath).size < 12)
      return false
    const hdr = readHeaderBytes(filePath, 12)
    const box = hdr.subarray(4, 8).toString('ascii')
    if (box !== 'ftyp' && box !== 'moov' && box !== 'mdat' && box !== 'wide')
      return false
    if (!checkStreams)
      return true
    const ffprobeBin = resolveMediaBin('FFPROBE_BIN', 'ffprobe', '/opt/homebrew/bin/ffprobe')
    const out = execFileSync(ffprobeBin, [
      '-v',
      'error',
      '-select_streams',
      'v:0',
      '-show_entries',
      'stream=codec_type,width,height',
      '-of',
      'json',
      filePath,
    ], { encoding: 'utf8' })
    const parsed = JSON.parse(out) as { streams?: Array<{ codec_type?: string, width?: number, height?: number }> }
    const stream = parsed.streams?.[0]
    return Boolean(
      stream
      && stream.codec_type === 'video'
      && typeof stream.width === 'number'
      && stream.width > 0
      && typeof stream.height === 'number'
      && stream.height > 0,
    )
  }
  catch {
    return false
  }
}

function isToolCallEvent(parsed: unknown): boolean {
  if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))
    return false
  const obj = parsed as Record<string, unknown>
  if (typeof obj.tool === 'string' || typeof obj.name === 'string' || typeof obj.method === 'string') {
    const t = String(obj.type ?? '')
    if (!t || t.includes('tool') || obj.method === 'tools/call')
      return true
  }
  return false
}

function containsToolInvocation(node: unknown, targetTool: string): boolean {
  if (typeof node === 'string') {
    const trimmed = node.trim()
    if ((trimmed.startsWith('{') || trimmed.startsWith('[')) && trimmed.includes(targetTool)) {
      try {
        return containsToolInvocation(JSON.parse(trimmed), targetTool)
      }
      catch {
        // non-json string
      }
    }
    return false
  }
  if (Array.isArray(node))
    return node.some(item => containsToolInvocation(item, targetTool))
  if (node && typeof node === 'object') {
    const obj = node as Record<string, unknown>
    for (const key of ['tool', 'name', 'method']) {
      const val = obj[key]
      if (typeof val === 'string' && (val === targetTool || val.endsWith(`__${targetTool}`) || val.endsWith(`/${targetTool}`)))
        return true
    }
    return Object.values(obj).some(v => containsToolInvocation(v, targetTool))
  }
  return false
}

export function auditMcpLogs(runDir: string): { checked: boolean, violations: string[] } {
  const logNames = ['dsh-events.jsonl', 'mcp-calls.jsonl']
  let checked = false
  const violations: string[] = []
  for (const name of logNames) {
    const p = join(runDir, name)
    if (!existsSync(p))
      continue
    const lines = readFileSync(p, 'utf8').split('\n')
    lines.forEach((line, idx) => {
      if (!line.trim())
        return
      try {
        const parsed = JSON.parse(line) as unknown
        if (isToolCallEvent(parsed))
          checked = true
        if (line.includes('raster_apply_patch') && containsToolInvocation(parsed, 'raster_apply_patch'))
          violations.push(`${name}:${idx + 1}: MCP invocation referenced \`raster_apply_patch\``)
      }
      catch {
        // ignore unparseable log line
      }
    })
  }
  return { checked, violations }
}

/** Run all fair-play heuristic, artifact completeness, and parity checks on a single RUN_DIR. */
export function auditRunDir(
  runDir: string,
  options: { checkParity?: boolean, verifyVideoStreams?: boolean, expectedSize?: number } = {},
): AuditReport {
  const checkParity = options.checkParity ?? true
  const verifyVideoStreams = options.verifyVideoStreams ?? checkParity
  const expectedSize = options.expectedSize ?? 768
  const entryScript = PAINT_SCRIPT_CANDIDATES.find(name => existsSync(join(runDir, name))) ?? null
  const missing: string[] = []
  if (!entryScript)
    missing.push('paint.ts|paint.py')
  for (const name of REQUIRED_ARTIFACT_FILES) {
    if (!existsSync(join(runDir, name)))
      missing.push(name)
  }

  const scriptFiles = collectScriptFiles(runDir)
  const scannedScripts = scriptFiles.map(p => relative(runDir, p))
  const violations: string[] = []
  if (!entryScript) {
    violations.push('missing paint script')
  }
  for (const scriptPath of scriptFiles) {
    const rel = relative(runDir, scriptPath)
    for (const v of auditPaintScript(scriptPath))
      violations.push(`${rel}: ${v}`)
  }

  const mcpAudit = auditMcpLogs(runDir)
  violations.push(...mcpAudit.violations)

  const artifactErrors: string[] = []
  const livePng = join(runDir, 'final-canvas.png')
  const replayPng = join(runDir, 'replay-100.png')
  if (existsSync(livePng)) {
    const dims = readPngDimensions(livePng)
    if (!dims || dims.width !== expectedSize || dims.height !== expectedSize)
      artifactErrors.push(`final-canvas.png must be ${expectedSize}x${expectedSize} PNG (got ${dims ? `${dims.width}x${dims.height}` : 'invalid'})`)
  }
  if (existsSync(replayPng)) {
    const dims = readPngDimensions(replayPng)
    if (!dims || dims.width !== expectedSize || dims.height !== expectedSize)
      artifactErrors.push(`replay-100.png must be ${expectedSize}x${expectedSize} PNG (got ${dims ? `${dims.width}x${dims.height}` : 'invalid'})`)
  }

  const saierPath = join(runDir, 'study.saier')
  if (existsSync(saierPath) && !isValidSaierSqlite(saierPath))
    artifactErrors.push('study.saier is invalid or contains no recorded tiles/history')

  for (const mp4Name of ['trajectory-replay.mp4', 'timelapse.mp4']) {
    const mp4Path = join(runDir, mp4Name)
    if (existsSync(mp4Path) && !hasValidVideoStream(mp4Path, verifyVideoStreams))
      artifactErrors.push(`${mp4Name} is not a playable MP4 video stream`)
  }

  const metaPath = join(runDir, 'meta.json')
  if (existsSync(metaPath)) {
    try {
      const meta = JSON.parse(readFileSync(metaPath, 'utf8')) as Record<string, unknown>
      if (!meta || typeof meta !== 'object' || typeof meta.model_id !== 'string' || !meta.model_id.trim())
        artifactErrors.push('meta.json is missing non-empty model_id')
      if (!meta || typeof meta !== 'object' || typeof meta.model_label !== 'string' || !meta.model_label.trim())
        artifactErrors.push('meta.json is missing non-empty model_label')
    }
    catch {
      artifactErrors.push('meta.json is invalid JSON')
    }
  }

  let parity: ParityMetrics | null = null
  let parityError: string | null = null
  if (checkParity && existsSync(livePng) && existsSync(replayPng)) {
    try {
      parity = computeParityMetrics(livePng, replayPng)
      if (parity.foreground_ratio < 0.005)
        artifactErrors.push(`blank/nearly-empty canvas captures (foreground_ratio=${parity.foreground_ratio})`)
    }
    catch (err) {
      parityError = err instanceof Error ? err.message : String(err)
      artifactErrors.push(`parity check failed: ${parityError}`)
    }
  }

  let droppedFrames: number | null = null
  const recPath = join(runDir, 'recording-status.json')
  if (existsSync(recPath)) {
    try {
      const rec = JSON.parse(readFileSync(recPath, 'utf8')) as {
        trajectory?: { stroke_count?: unknown, total_points?: unknown }
        timelapse?: { dropped_frames?: unknown, frame_count?: unknown }
      }
      if (isNonNegInt(rec.timelapse?.dropped_frames))
        droppedFrames = rec.timelapse.dropped_frames
      const strokes = isNonNegInt(rec.trajectory?.stroke_count) ? rec.trajectory.stroke_count : null
      const points = isNonNegInt(rec.trajectory?.total_points) ? rec.trajectory.total_points : null
      const frames = isNonNegInt(rec.timelapse?.frame_count) ? rec.timelapse.frame_count : null
      if (rec.trajectory?.stroke_count !== undefined && strokes === null)
        artifactErrors.push('invalid trajectory.stroke_count in recording-status.json')
      if (rec.trajectory?.total_points !== undefined && points === null)
        artifactErrors.push('invalid trajectory.total_points in recording-status.json')
      if ((strokes ?? 0) <= 0 && (points ?? 0) <= 0 && (frames ?? 0) <= 0)
        artifactErrors.push('no valid recorded painting operations in recording-status.json')
    }
    catch {
      artifactErrors.push('recording-status.json is invalid JSON')
    }
  }

  const fairPlayOk = violations.length === 0
  const parityOk = parity !== null
    && parity.foreground_ratio >= 0.005
    && parity.live_vs_replay_mae <= 3
    && parity.live_vs_replay_fg_mae <= 8
  const passed = fairPlayOk && missing.length === 0 && artifactErrors.length === 0 && (checkParity ? parityOk : true)

  return {
    run_dir: runDir,
    passed,
    fair_play_ok: fairPlayOk,
    fair_play_scope: mcpAudit.checked ? 'static_heuristic_plus_mcp_logs' : 'static_heuristic',
    scanned_scripts: scannedScripts,
    violations,
    missing_files: missing,
    artifact_errors: artifactErrors,
    dropped_frames: droppedFrames,
    parity,
    parity_error: parityError,
  }
}

function main(): void {
  const rawArgs = process.argv.slice(2)
  const { values } = parseArgs({
    args: rawArgs[0] === '--' ? rawArgs.slice(1) : rawArgs,
    options: {
      'run-dir': { type: 'string' },
      'no-parity': { type: 'boolean', default: false },
    },
  })
  if (!values['run-dir'])
    throw new Error('Provide --run-dir <path>')
  const report = auditRunDir(values['run-dir'], { checkParity: !values['no-parity'] })
  process.stdout.write(`${JSON.stringify(report, null, 2)}\n`)
  process.exitCode = report.passed ? 0 : 1
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href)
  main()
