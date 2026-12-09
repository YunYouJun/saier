import { Buffer } from 'node:buffer'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { mkdirSync, mkdtempSync, readFileSync, rmSync, symlinkSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join } from 'node:path'
import process from 'node:process'
import { DatabaseSync } from 'node:sqlite'
import { deflateSync } from 'node:zlib'
import { describe, expect, it } from 'vitest'
import { auditMcpLogs, auditPaintScript, auditRunDir, resolveMediaBin } from '../scripts/painting-benchmark/audit.ts'
import { validateComposeCliOptions, validateComposeRunCount } from '../scripts/painting-benchmark/compose.ts'
import { SaierMcpClient } from '../scripts/painting-benchmark/mcp-client.ts'
import { computeCost, formatCost, formatTokens, loadPricingTable } from '../scripts/painting-benchmark/pricing.ts'
import {
  ensureReferenceAssets,
  parseDshUsage,
  prepareFreshRunDir,
  resolveTaskDir,
  validateRunCliOptions,
} from '../scripts/painting-benchmark/run.ts'

function hasMediaTools(): boolean {
  const ffmpeg = resolveMediaBin('FFMPEG_BIN', 'ffmpeg', '/opt/homebrew/bin/ffmpeg')
  const ffprobe = resolveMediaBin('FFPROBE_BIN', 'ffprobe', '/opt/homebrew/bin/ffprobe')
  const a = spawnSync(ffmpeg, ['-version'], { stdio: 'ignore' })
  const b = spawnSync(ffprobe, ['-version'], { stdio: 'ignore' })
  return !a.error && a.status === 0 && !b.error && b.status === 0
}

function sha256File(path: string): string {
  return createHash('sha256').update(readFileSync(path)).digest('hex')
}

function crc32(buf: Buffer): number {
  let c = 0xFFFFFFFF
  for (const byte of buf) {
    c ^= byte
    for (let k = 0; k < 8; k++)
      c = (c >>> 1) ^ ((c & 1) ? 0xEDB88320 : 0)
  }
  return (c ^ 0xFFFFFFFF) >>> 0
}

function pngChunk(type: string, data: Buffer): Buffer {
  const len = Buffer.alloc(4)
  len.writeUInt32BE(data.length, 0)
  const tag = Buffer.from(type, 'ascii')
  const crcBuf = Buffer.concat([tag, data])
  const crc = Buffer.alloc(4)
  crc.writeUInt32BE(crc32(crcBuf), 0)
  return Buffer.concat([len, tag, data, crc])
}

function makeSolidPatchPng(size: number, blank: boolean, rgb: [number, number, number] = [24, 84, 196]): Buffer {
  const ihdr = Buffer.alloc(13)
  ihdr.writeUInt32BE(size, 0)
  ihdr.writeUInt32BE(size, 4)
  ihdr[8] = 8
  ihdr[9] = 2
  const rowStride = 1 + size * 3
  const raw = Buffer.alloc(rowStride * size, 255)
  for (let y = 0; y < size; y++) {
    const rowOff = y * rowStride
    raw[rowOff] = 0
    if (!blank && y >= size / 4 && y < (size * 3) / 4) {
      for (let x = Math.floor(size / 4); x < Math.floor((size * 3) / 4); x++) {
        const px = rowOff + 1 + x * 3
        raw[px] = rgb[0]
        raw[px + 1] = rgb[1]
        raw[px + 2] = rgb[2]
      }
    }
  }
  const idat = deflateSync(raw)
  return Buffer.concat([
    Buffer.from([0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A]),
    pngChunk('IHDR', ihdr),
    pngChunk('IDAT', idat),
    pngChunk('IEND', Buffer.alloc(0)),
  ])
}

function writeRealSaierSqlite(filePath: string): void {
  const db = new DatabaseSync(filePath)
  try {
    db.exec(`
      CREATE TABLE meta (key TEXT PRIMARY KEY, value BLOB NOT NULL);
      CREATE TABLE tiles (hash TEXT PRIMARY KEY, data BLOB NOT NULL);
      CREATE TABLE history (seq INTEGER PRIMARY KEY, commit_json BLOB NOT NULL);
      INSERT INTO meta (key, value) VALUES ('format_version', X'7361696572');
      INSERT INTO history (seq, commit_json) VALUES (1, X'7B7D');
    `)
  }
  finally {
    db.close()
  }
}

function makeHeaderOnlyMp4(): Buffer {
  const buf = Buffer.alloc(24)
  buf.writeUInt32BE(24, 0)
  buf.write('ftypisom', 4, 'ascii')
  buf.write('isom', 16, 'ascii')
  return buf
}

function writeRealOneFrameMp4(pngPath: string, mp4Path: string): void {
  const ffmpeg = resolveMediaBin('FFMPEG_BIN', 'ffmpeg', '/opt/homebrew/bin/ffmpeg')
  execFileSync(ffmpeg, [
    '-y',
    '-v',
    'error',
    '-loop',
    '1',
    '-i',
    pngPath,
    '-t',
    '0.1',
    '-r',
    '10',
    '-c:v',
    'libx264',
    '-pix_fmt',
    'yuv420p',
    mp4Path,
  ])
}

function writeSyntheticRun(
  dir: string,
  options: {
    blankPng?: boolean
    pngSize?: number
    strokeCount?: unknown
    headerOnlySqlite?: boolean
    realVideo?: boolean
  } = {},
): void {
  const pngSize = options.pngSize ?? 768
  const blankPng = options.blankPng ?? false
  const strokeCount = options.strokeCount !== undefined ? options.strokeCount : 12
  mkdirSync(dir, { recursive: true })
  writeFileSync(join(dir, 'paint.ts'), 'const strokes = [{ keypoints: [[10, 10], [80, 80]] }]\n', 'utf8')
  const png = makeSolidPatchPng(pngSize, blankPng)
  const livePng = join(dir, 'final-canvas.png')
  writeFileSync(livePng, png)
  writeFileSync(join(dir, 'replay-100.png'), png)
  const saierPath = join(dir, 'study.saier')
  if (options.headerOnlySqlite) {
    const stub = Buffer.alloc(128)
    Buffer.from('SQLite format 3\0', 'ascii').copy(stub, 0)
    writeFileSync(saierPath, stub)
  }
  else {
    writeRealSaierSqlite(saierPath)
  }
  if (options.realVideo) {
    writeRealOneFrameMp4(livePng, join(dir, 'trajectory-replay.mp4'))
    writeRealOneFrameMp4(livePng, join(dir, 'timelapse.mp4'))
  }
  else {
    writeFileSync(join(dir, 'trajectory-replay.mp4'), makeHeaderOnlyMp4())
    writeFileSync(join(dir, 'timelapse.mp4'), makeHeaderOnlyMp4())
  }
  writeFileSync(
    join(dir, 'recording-status.json'),
    JSON.stringify({ trajectory: { stroke_count: strokeCount, total_points: 120 }, timelapse: { dropped_frames: 0 } }),
    'utf8',
  )
  writeFileSync(
    join(dir, 'meta.json'),
    JSON.stringify({ model_id: 'test-model', model_label: 'Test Model' }),
    'utf8',
  )
}

describe('painting-benchmark pricing', () => {
  it('computes non-overlapping unrounded USD and CNY estimates including non-zero cache_write', () => {
    const table = loadPricingTable()
    // workbuddy/kimi-k3.1-pro: input $2.00, cache_read $0.20, cache_write $2.00, output $10.00 per 1M
    const res = computeCost(
      'workbuddy/kimi-k3.1-pro',
      {
        input_tokens: 12_345,
        cache_read_tokens: 54_321,
        cache_write_tokens: 23_456,
        output_tokens: 6_789,
        total_tokens: 96_911,
      },
      table,
    )
    const expectedUsd = (12_345 * 2.0 + 54_321 * 0.2 + 23_456 * 2.0 + 6_789 * 10.0) / 1_000_000
    expect(res.cost_basis).toBe('estimated_public_api')
    expect(res.est_cost_usd).toBeCloseTo(expectedUsd, 10)
    // Verify sub-cent precision is not prematurely rounded (0.1503562 !== 0.15).
    expect(res.est_cost_usd).not.toBe(0.15)
    expect(res.est_cost_cny).toBeCloseTo(expectedUsd * res.fx_rate, 10)
    expect(formatTokens(2_240_662)).toBe('2.24M')
  })

  it('returns null estimates with explicit reasons when pricing, breakdown, or counts are invalid', () => {
    const table = loadPricingTable()

    const hy = computeCost(
      'workbuddy/hy4std',
      { input_tokens: 75_141, cache_read_tokens: 1_224_768, cache_write_tokens: 0, output_tokens: 32_927, total_tokens: 1_332_836 },
      table,
    )
    expect(hy.est_cost_usd).toBeNull()
    expect(hy.cost_basis).toBe('pricing_unavailable')
    expect(formatCost(hy.est_cost_usd, 'cny')).toBe('N/A')

    const missingCache = computeCost(
      'workbuddy/kimi-k3.1-pro',
      { input_tokens: 1000, cache_read_tokens: null, cache_write_tokens: 0, output_tokens: 500, total_tokens: 1500 },
      table,
    )
    expect(missingCache.est_cost_usd).toBeNull()
    expect(missingCache.cost_basis).toBe('partial_total_only')
    expect(missingCache.missing_reason).toBe('missing_token_breakdown')

    const negCount = computeCost(
      'workbuddy/kimi-k3.1-pro',
      { input_tokens: -1, cache_read_tokens: 0, cache_write_tokens: 0, output_tokens: 10, total_tokens: 9 },
      table,
    )
    expect(negCount.est_cost_usd).toBeNull()
    expect(negCount.cost_basis).toBe('unavailable')
    expect(negCount.missing_reason).toBe('invalid_token_counts')

    const codexLegacy = computeCost('codex/gpt-6.2-sol', { total_tokens: 72_459 }, table)
    expect(codexLegacy.est_cost_usd).toBeNull()
    expect(codexLegacy.cost_basis).toBe('partial_total_only')

    const agyLegacy = computeCost('google/models/gemini-4-neon', null, table)
    expect(agyLegacy.est_cost_usd).toBeNull()
    expect(agyLegacy.cost_basis).toBe('unavailable')
  })

  it('preserves missing DSH counters across multi-step logs and ignores null JSON lines', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-bench-dsh-'))
    try {
      const eventsPath = join(dir, 'dsh-events.jsonl')
      writeFileSync(
        eventsPath,
        [
          'null',
          JSON.stringify({ type: 'status', phase: 'step_end', usage: { inputTokens: 60, cacheReadTokens: 10, cacheWriteTokens: 0, outputTokens: 30, totalTokens: 100 } }),
          JSON.stringify({ type: 'status', phase: 'step_end', usage: { inputTokens: 40, cacheReadTokens: 20, cacheWriteTokens: 0, outputTokens: 40 } }),
        ].join('\n'),
        'utf8',
      )
      const parsed = parseDshUsage(eventsPath, 'workbuddy/kimi-k3.1-pro', Date.now(), Date.now())
      // Step 2 omitted totalTokens, so total_tokens must recompute from all 4 complete buckets (200), NEVER 100.
      expect(parsed?.input_tokens).toBe(100)
      expect(parsed?.total_tokens).toBe(200)

      const partialBucketsPath = join(dir, 'dsh-partial.jsonl')
      writeFileSync(
        partialBucketsPath,
        [
          JSON.stringify({ type: 'status', phase: 'step_end', usage: { inputTokens: 50, outputTokens: 50, totalTokens: 100 } }),
          JSON.stringify({ type: 'status', phase: 'step_end', usage: { inputTokens: 50, outputTokens: 50 } }),
        ].join('\n'),
        'utf8',
      )
      const parsedPartial = parseDshUsage(partialBucketsPath, 'workbuddy/kimi-k3.1-pro', Date.now(), Date.now())
      expect(parsedPartial?.cache_read_tokens).toBeNull()
      expect(parsedPartial?.cache_write_tokens).toBeNull()
      expect(parsedPartial?.total_tokens).toBeNull()
    }
    finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})

describe('painting-benchmark audit and runner validation', () => {
  it('rejects header-only SQLite, non-numeric stroke_count, helper scripts, and empty log claims', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-bench-audit-'))
    try {
      const sideEffectTs = join(dir, 'side-effect.ts')
      writeFileSync(sideEffectTs, 'import \'sharp\'\n', 'utf8')
      expect(auditPaintScript(sideEffectTs).some(v => v.includes('sharp'))).toBe(true)

      // Empty dsh-events.jsonl must NOT earn static_heuristic_plus_mcp_logs.
      const emptyLogDir = join(dir, 'empty-log-run')
      writeSyntheticRun(emptyLogDir)
      writeFileSync(join(emptyLogDir, 'dsh-events.jsonl'), '\n', 'utf8')
      const emptyLogReport = auditRunDir(emptyLogDir, { checkParity: false, verifyVideoStreams: false })
      expect(emptyLogReport.fair_play_scope).toBe('static_heuristic')

      // Header-only SQLite stub is rejected.
      const stubSqliteDir = join(dir, 'stub-sqlite-run')
      writeSyntheticRun(stubSqliteDir, { headerOnlySqlite: true })
      const stubSqliteReport = auditRunDir(stubSqliteDir, { checkParity: false, verifyVideoStreams: false })
      expect(stubSqliteReport.passed).toBe(false)
      expect(stubSqliteReport.artifact_errors.some(e => e.includes('study.saier'))).toBe(true)

      // String "unknown" stroke_count must not coerce to NaN and bypass zero-op check.
      const nanCountDir = join(dir, 'nan-count-run')
      writeSyntheticRun(nanCountDir, { strokeCount: 'unknown' })
      const nanCountReport = auditRunDir(nanCountDir, { checkParity: false, verifyVideoStreams: false })
      expect(nanCountReport.passed).toBe(false)
      expect(nanCountReport.artifact_errors.some(e => e.includes('recording-status.json'))).toBe(true)

      // Helper module + nested batch_execute in dsh-events.jsonl are flagged.
      const badHelperDir = join(dir, 'helper-run')
      writeSyntheticRun(badHelperDir)
      writeFileSync(join(badHelperDir, 'helper.ts'), 'import \'sharp\'\nexport const x = 1\n', 'utf8')
      writeFileSync(
        join(badHelperDir, 'dsh-events.jsonl'),
        `${JSON.stringify({
          type: 'tool_call',
          name: 'batch_execute',
          arguments: { ops: [{ tool: 'raster_apply_patch', arguments: {} }] },
        })}\n`,
        'utf8',
      )
      const helperReport = auditRunDir(badHelperDir, { checkParity: false, verifyVideoStreams: false })
      expect(helperReport.passed).toBe(false)
      expect(helperReport.fair_play_scope).toBe('static_heuristic_plus_mcp_logs')
      expect(helperReport.violations.some(v => v.includes('helper.ts'))).toBe(true)
      expect(helperReport.violations.some(v => v.includes('dsh-events.jsonl'))).toBe(true)
    }
    finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it.skipIf(!hasMediaTools())('verifies playable MP4 streams, rejects blank or stub MP4s, and passes valid media run', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-bench-media-'))
    try {
      const stubVideoDir = join(dir, 'stub-video-run')
      writeSyntheticRun(stubVideoDir, { realVideo: false })
      const stubReport = auditRunDir(stubVideoDir, { checkParity: true })
      expect(stubReport.passed).toBe(false)
      expect(stubReport.artifact_errors.some(e => e.includes('.mp4'))).toBe(true)

      const blankDir = join(dir, 'blank-run')
      writeSyntheticRun(blankDir, { blankPng: true, realVideo: true })
      const blankReport = auditRunDir(blankDir, { checkParity: true })
      expect(blankReport.passed).toBe(false)
      expect(blankReport.artifact_errors.some(e => e.includes('blank'))).toBe(true)

      const validDir = join(dir, 'valid-run')
      writeSyntheticRun(validDir, { realVideo: true })
      const okReport = auditRunDir(validDir, { checkParity: true })
      expect(okReport.passed).toBe(true)
      expect(okReport.artifact_errors).toEqual([])
    }
    finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it('rejects traversal and symlinked tasks, fractional timeouts, atomic dir reuse, and invalid compose args', () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-bench-runner-'))
    try {
      expect(() => resolveTaskDir('../..')).toThrow(/Unknown|escapes/)
      const outsideTask = join(dir, 'outside-task')
      mkdirSync(outsideTask, { recursive: true })
      writeFileSync(join(outsideTask, 'PROMPT.md'), 'test', 'utf8')
      writeFileSync(join(outsideTask, 'ref.jpg'), 'test', 'utf8')
      const tasksRoot = join(dir, 'tasks')
      mkdirSync(tasksRoot, { recursive: true })
      symlinkSync(outsideTask, join(tasksRoot, 'linked-task'))
      expect(() => resolveTaskDir('linked-task', tasksRoot)).toThrow(/escapes/)

      expect(() => validateRunCliOptions({ runner: 'typo', timeoutSecs: 100 })).toThrow(/Invalid --runner/)
      expect(() => validateRunCliOptions({ runner: 'dsh', timeoutSecs: 0 })).toThrow(/Invalid --timeout/)
      expect(() => validateRunCliOptions({ runner: 'dsh', timeoutSecs: '0.0205' })).toThrow(/Invalid --timeout/)

      expect(() => validateComposeRunCount('2x4', 4)).toThrow(/exactly 6/)
      expect(() => validateComposeRunCount('2x5', 10)).toThrow(/exactly 9/)
      expect(() => validateComposeCliOptions({ layout: 'bad', currency: 'usd', extraHold: 3, runCount: 6 })).toThrow(/Invalid --layout/)
      expect(() => validateComposeCliOptions({ layout: '2x4', currency: 'eur', extraHold: 3, runCount: 6 })).toThrow(/Invalid --currency/)
      expect(() => validateComposeCliOptions({ layout: '2x4', currency: 'usd', extraHold: Number.NaN, runCount: 6 })).toThrow(/Invalid --extra-hold/)

      const claimPath = join(dir, 'atomic-run')
      prepareFreshRunDir(claimPath)
      expect(() => prepareFreshRunDir(claimPath)).toThrow(/Refusing to reuse/)
    }
    finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it.skipIf(!hasMediaTools())('isolates reference assets across separate runs and regenerates distinct ref-grid.png hashes', async () => {
    const dir = mkdtempSync(join(tmpdir(), 'saier-bench-ref-'))
    try {
      const taskDir = resolveTaskDir('avatar-chibi-v1')
      const run1 = prepareFreshRunDir(join(dir, 'run-1'))
      const run2 = prepareFreshRunDir(join(dir, 'run-2'))

      const overrideImg = join(dir, 'override.png')
      writeFileSync(overrideImg, makeSolidPatchPng(128, false, [210, 40, 40]))

      const a1 = await ensureReferenceAssets(taskDir, run1)
      const a2 = await ensureReferenceAssets(taskDir, run2, overrideImg)
      expect(a1.refPath).toBe(join(run1, 'ref.jpg'))
      expect(a2.refPath).toBe(join(run2, 'ref.jpg'))
      expect(a1.refSha256).not.toBe(a2.refSha256)
      expect(sha256File(a1.gridPath)).not.toBe(sha256File(a2.gridPath))
    }
    finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })

  it('rejects missing binary, initialize JSON-RPC errors, unresponsive timeouts, and logs MCP calls', async () => {
    const missingClient = new SaierMcpClient({
      bin: '/nonexistent/saier-studio-missing-bin',
      projectPath: '/tmp/nonexistent.saier',
      timeoutMs: 1000,
    })
    await expect(missingClient.init()).rejects.toThrow(/spawn|exited/i)
    await missingClient.close()

    const dir = mkdtempSync(join(tmpdir(), 'saier-bench-mcp-'))
    try {
      const errScript = join(dir, 'init-error.mjs')
      writeFileSync(
        errScript,
        `process.stdin.on('data', d => { const m = JSON.parse(d.toString().trim()); process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: m.id, error: { code: -32600, message: 'bad init' } }) + '\\n'); })\n`,
        'utf8',
      )
      const errWrapper = join(dir, 'init-error.sh')
      writeFileSync(errWrapper, `#!/bin/sh\nexec "${process.execPath}" "${errScript}"\n`, { mode: 0o755 })
      const errClient = new SaierMcpClient({
        bin: errWrapper,
        projectPath: join(dir, 'p1.saier'),
        timeoutMs: 1000,
      })
      await expect(errClient.init()).rejects.toThrow(/initialize failed/i)
      await errClient.close()

      const okScript = join(dir, 'ok-server.mjs')
      writeFileSync(
        okScript,
        `let buf = ''; process.stdin.on('data', chunk => { buf += chunk; const lines = buf.split('\\n'); buf = lines.pop() ?? ''; for (const line of lines) { if (!line.trim()) continue; const m = JSON.parse(line); if (m.id != null) { const result = m.method === 'initialize' ? {} : { content: [{ text: JSON.stringify({ ok: true }) }] }; process.stdout.write(JSON.stringify({ jsonrpc: '2.0', id: m.id, result }) + '\\n'); } } })\n`,
        'utf8',
      )
      const okWrapper = join(dir, 'ok-server.sh')
      writeFileSync(okWrapper, `#!/bin/sh\nexec "${process.execPath}" "${okScript}"\n`, { mode: 0o755 })
      const runDir = join(dir, 'logged-run')
      mkdirSync(runDir, { recursive: true })
      const okClient = new SaierMcpClient({
        bin: okWrapper,
        projectPath: join(runDir, 'study.saier'),
        timeoutMs: 1000,
      })
      await okClient.init()
      const res = await okClient.call('batch_execute', { ops: [{ tool: 'raster_apply_patch' }] })
      expect(res.ok).toBe(true)
      await okClient.close()
      const mcpCheck = auditMcpLogs(runDir)
      expect(mcpCheck.checked).toBe(true)
      expect(mcpCheck.violations.some(v => v.includes('mcp-calls.jsonl'))).toBe(true)

      const sleeper = join(dir, 'sleeper.mjs')
      writeFileSync(sleeper, 'setInterval(() => {}, 1000)\n', 'utf8')
      const shWrapper = join(dir, 'sleeper.sh')
      writeFileSync(shWrapper, `#!/bin/sh\nexec "${process.execPath}" "${sleeper}"\n`, { mode: 0o755 })
      const slowClient = new SaierMcpClient({
        bin: shWrapper,
        projectPath: join(dir, 'p2.saier'),
        timeoutMs: 120,
      })
      await expect(slowClient.init()).rejects.toThrow(/timeout/i)
      await slowClient.close()
    }
    finally {
      rmSync(dir, { recursive: true, force: true })
    }
  })
})
