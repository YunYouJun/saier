import type { TokenUsage } from './pricing.ts'
import { Buffer } from 'node:buffer'
import { execFileSync, spawnSync } from 'node:child_process'
import { createHash } from 'node:crypto'
import { copyFileSync, existsSync, mkdirSync, readFileSync, realpathSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { dirname, isAbsolute, join, relative, resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath, pathToFileURL } from 'node:url'
import { parseArgs } from 'node:util'
import { auditRunDir, resolveMediaBin } from './audit.ts'
import { computeCost, isValidTokenCount, loadPricingTable } from './pricing.ts'

const SCRIPT_DIR = dirname(fileURLToPath(import.meta.url))
export const REPO_ROOT = resolve(SCRIPT_DIR, '../..')
export const TASKS_DIR = resolve(REPO_ROOT, 'docs/design/painting-benchmark/tasks')
export const VALID_RUNNERS = ['dsh', 'codex', 'agy'] as const
export type BenchmarkRunner = (typeof VALID_RUNNERS)[number]
export const MAX_TIMEOUT_SECS = 7200

const DSH_BIN = process.env.SAIER_DSH_BIN ?? '/Applications/DeepSeek Harness.app/Contents/Resources/runtime/cli/bin/dsh'
const CODEX_BIN = process.env.SAIER_CODEX_BIN ?? '/opt/homebrew/bin/codex'
const AGY_BIN = process.env.SAIER_AGY_BIN ?? '/Users/yunyou/.local/bin/agy'
const SAIER_STUDIO_BIN = process.env.SAIER_STUDIO_BIN ?? '/Users/yunyou/.cargo/bin/saier-studio'
const MAGPIE_USAGE_PATH = join(homedir(), '.config/magpie/usage.jsonl')

/** Resolve a task directory under tasksRoot via realpath and reject symlinks/traversal outside it. */
export function resolveTaskDir(taskName: string, tasksRoot: string = TASKS_DIR): string {
  const root = realpathSync(resolve(tasksRoot))
  const lexicalCandidate = resolve(root, taskName)
  if (!existsSync(lexicalCandidate))
    throw new Error(`Unknown task directory: ${lexicalCandidate}`)
  const realCandidate = realpathSync(lexicalCandidate)
  const rel = relative(root, realCandidate)
  if (!rel || rel.startsWith('..') || isAbsolute(rel))
    throw new Error(`Invalid task path (escapes tasks directory): ${taskName}`)
  if (!existsSync(join(realCandidate, 'PROMPT.md')) || !existsSync(join(realCandidate, 'ref.jpg')))
    throw new Error(`Incomplete task directory (requires PROMPT.md & ref.jpg): ${realCandidate}`)
  return realCandidate
}

/** Validate CLI runner selection and integer seconds timeout before creating artifacts or running a model. */
export function validateRunCliOptions(opts: { runner: string, timeoutSecs: number | string }): {
  runner: BenchmarkRunner
  timeoutSecs: number
} {
  if (!(VALID_RUNNERS as readonly string[]).includes(opts.runner))
    throw new Error(`Invalid --runner "${opts.runner}". Expected one of: ${VALID_RUNNERS.join(', ')}`)
  const parsed = typeof opts.timeoutSecs === 'string'
    ? (/^\d+$/.test(opts.timeoutSecs.trim()) ? Number(opts.timeoutSecs.trim()) : Number.NaN)
    : opts.timeoutSecs
  if (!Number.isInteger(parsed) || parsed < 1 || parsed > MAX_TIMEOUT_SECS)
    throw new Error(`Invalid --timeout "${opts.timeoutSecs}". Expected integer seconds in [1, ${MAX_TIMEOUT_SECS}]`)
  return {
    runner: opts.runner as BenchmarkRunner,
    timeoutSecs: parsed,
  }
}

/** Atomically claim a brand-new RUN_DIR so concurrent or prior runs cannot collide or reuse stale outputs. */
export function prepareFreshRunDir(outDir: string): string {
  const runDir = resolve(outDir)
  mkdirSync(dirname(runDir), { recursive: true })
  try {
    mkdirSync(runDir)
  }
  catch (err) {
    if ((err as NodeJS.ErrnoException)?.code === 'EEXIST')
      throw new Error(`Refusing to reuse existing RUN_DIR: ${runDir}`)
    throw err
  }
  return runDir
}

/** Materialize isolated per-run ref.jpg and regenerate 96px ref-grid.png inside runDir. */
export async function ensureReferenceAssets(
  taskDir: string,
  runDir: string,
  refOverride?: string,
): Promise<{ refPath: string, gridPath: string, refSha256: string }> {
  const resolvedRunDir = resolve(runDir)
  mkdirSync(resolvedRunDir, { recursive: true })
  const refPath = join(resolvedRunDir, 'ref.jpg')
  if (refOverride) {
    if (refOverride.startsWith('http://') || refOverride.startsWith('https://')) {
      const resp = await fetch(refOverride)
      if (!resp.ok)
        throw new Error(`Failed to fetch ref URL (${resp.status}): ${refOverride}`)
      writeFileSync(refPath, Buffer.from(await resp.arrayBuffer()))
    }
    else {
      copyFileSync(resolve(refOverride), refPath)
    }
  }
  else {
    copyFileSync(join(taskDir, 'ref.jpg'), refPath)
  }

  const gridPath = join(resolvedRunDir, 'ref-grid.png')
  const ffmpegBin = resolveMediaBin('FFMPEG_BIN', 'ffmpeg', '/opt/homebrew/bin/ffmpeg')
  execFileSync(ffmpegBin, [
    '-y',
    '-v',
    'error',
    '-i',
    refPath,
    '-vf',
    'scale=768:768:flags=lanczos,drawgrid=w=96:h=96:t=1:c=0x3366CC@0.45',
    '-frames:v',
    '1',
    gridPath,
  ])

  const refSha256 = createHash('sha256').update(readFileSync(refPath)).digest('hex')
  return { refPath, gridPath, refSha256 }
}

/** Build the standardized benchmark prompt from the frozen task protocol. */
export function buildPrompt(params: {
  modelId: string
  modelLabel: string
  effort: string
  runDir: string
  refPath: string
  gridPath: string
  protocolPath: string
}): string {
  const protocol = readFileSync(params.protocolPath, 'utf8')
    .replaceAll('<REPO_ROOT>', REPO_ROOT)
    .replaceAll('<SAIER_STUDIO_BIN>', SAIER_STUDIO_BIN)

  return [
    `You are participating as \`${params.modelId}\` (\`${params.modelLabel}\`) in the Saier Painting Benchmark (\`N=1\` showcase).`,
    `Your dedicated RUN_DIR is: \`${params.runDir}\``,
    'The target reference images (read BOTH with your vision/read_file tool right after reading the skill docs) are:',
    `- \`${params.refPath}\``,
    `- \`${params.gridPath}\``,
    '',
    `Work strictly inside \`${params.runDir}\` (never modify git repo files). Follow every rule in the protocol verbatim.`,
    `Set \`"model_id": "${params.modelId}"\`, \`"model_label": "${params.modelLabel}"\`, and \`"effort": "${params.effort}"\` in \`${params.runDir}/meta.json\` with accurate \`batches\`, \`fills\`, \`strokes\`, \`layers\`.`,
    '',
    protocol,
    '',
  ].join('\n')
}

function writeDshPatch(patchPath: string, model: string, effort: string): void {
  const yaml = [
    '- id: agent-default-model',
    '  config:',
    '    provider: magpie',
    `    model: ${model}`,
    `    reasoningEffort: ${effort}`,
    '',
  ].join('\n')
  writeFileSync(patchPath, yaml, 'utf8')
}

function runDshPreflight(patchPath: string, refPath: string, runDir: string): void {
  const prompt = `Read ${refPath} and reply in one sentence describing the character's hair color, eye expression, and hand gesture. Do not write any files.`
  const res = spawnSync(
    DSH_BIN,
    [
      '--profile',
      'headless',
      '--patch',
      patchPath,
      '--permission-mode',
      'workspace-write',
      '--approval-policy',
      'never',
      prompt,
    ],
    { cwd: runDir, encoding: 'utf8', timeout: 60_000 },
  )
  if (res.status !== 0)
    throw new Error(`dsh preflight failed (rc=${res.status}): ${res.stderr || res.stdout}`)
  const out = res.stdout.trim()
  if (!out)
    throw new Error('dsh preflight returned empty stdout')
  const lastLine = out.split('\n').at(-1) ?? out
  process.stdout.write(`[preflight ok] ${lastLine}\n`)
}

/** Aggregate exact non-overlapping token usage from dsh-events.jsonl (+ Magpie reasoning breakdown). */
export function parseDshUsage(
  eventsPath: string,
  model: string,
  startedMs: number,
  endedMs: number,
): TokenUsage | null {
  if (!existsSync(eventsPath))
    return null

  let inp = 0
  let out = 0
  let cr = 0
  let cw = 0
  let tot = 0
  let steps = 0
  let inpOk = true
  let outOk = true
  let crOk = true
  let cwOk = true
  let totOk = true
  let anyTot = false

  for (const line of readFileSync(eventsPath, 'utf8').split('\n')) {
    if (!line.trim())
      continue
    let raw: unknown
    try {
      raw = JSON.parse(line)
    }
    catch {
      continue
    }
    if (!raw || typeof raw !== 'object' || Array.isArray(raw))
      continue
    const obj = raw as Record<string, unknown>
    if (obj.type === 'status' && obj.phase === 'step_end' && obj.usage && typeof obj.usage === 'object') {
      const u = obj.usage as Record<string, unknown>
      steps++
      if (isValidTokenCount(u.inputTokens))
        inp += u.inputTokens
      else
        inpOk = false

      if (isValidTokenCount(u.outputTokens))
        out += u.outputTokens
      else
        outOk = false

      if (isValidTokenCount(u.cacheReadTokens))
        cr += u.cacheReadTokens
      else
        crOk = false

      if (isValidTokenCount(u.cacheWriteTokens))
        cw += u.cacheWriteTokens
      else
        cwOk = false

      if (isValidTokenCount(u.totalTokens)) {
        anyTot = true
        tot += u.totalTokens
      }
      else {
        totOk = false
      }
    }
  }

  if (steps === 0)
    return null

  let reasoningTokens = 0
  if (existsSync(MAGPIE_USAGE_PATH)) {
    const tail = readFileSync(MAGPIE_USAGE_PATH, 'utf8').split('\n').slice(-1000)
    for (const line of tail) {
      if (!line.trim())
        continue
      let recRaw: unknown
      try {
        recRaw = JSON.parse(line)
      }
      catch {
        continue
      }
      if (!recRaw || typeof recRaw !== 'object' || Array.isArray(recRaw))
        continue
      const rec = recRaw as Record<string, unknown>
      if (rec.req !== model || typeof rec.t !== 'string')
        continue
      const ts = Date.parse(rec.t)
      if (!Number.isFinite(ts))
        continue
      if (ts >= startedMs - 2000 && ts <= endedMs + 2000 && isValidTokenCount(rec.reasoning))
        reasoningTokens += rec.reasoning
    }
  }

  const derivedTotal = inpOk && outOk && crOk && cwOk ? inp + cr + cw + out : null
  const totalTokens = (anyTot && totOk) ? tot : derivedTotal

  return {
    steps,
    input_tokens: inpOk ? inp : null,
    cache_read_tokens: crOk ? cr : null,
    cache_write_tokens: cwOk ? cw : null,
    output_tokens: outOk ? out : null,
    reasoning_tokens: reasoningTokens > 0 ? reasoningTokens : null,
    total_tokens: totalTokens,
    source: 'dsh-events.jsonl',
  }
}

async function main(): Promise<void> {
  const rawArgs = process.argv.slice(2)
  const { values } = parseArgs({
    args: rawArgs[0] === '--' ? rawArgs.slice(1) : rawArgs,
    options: {
      'runner': { type: 'string', default: 'dsh' },
      'id': { type: 'string' },
      'model': { type: 'string' },
      'label': { type: 'string' },
      'effort': { type: 'string', default: 'high' },
      'task': { type: 'string', default: 'avatar-chibi-v1' },
      'ref': { type: 'string' },
      'out-dir': { type: 'string' },
      'timeout': { type: 'string', default: '720' },
      'preflight-only': { type: 'boolean', default: false },
      'skip-preflight': { type: 'boolean', default: false },
    },
  })

  if (!values.id || !values.model || !values.label || !values['out-dir'])
    throw new Error('Required flags: --id, --model, --label, --out-dir')

  const { runner, timeoutSecs } = validateRunCliOptions({
    runner: values.runner,
    timeoutSecs: values.timeout,
  })
  const taskDir = resolveTaskDir(values.task)
  const runDir = prepareFreshRunDir(values['out-dir'])
  const { refPath, gridPath, refSha256 } = await ensureReferenceAssets(taskDir, runDir, values.ref)

  const patchPath = join(runDir, 'dsh-patch.yml')
  if (runner === 'dsh') {
    writeDshPatch(patchPath, values.model, values.effort)
    if (!values['skip-preflight'])
      runDshPreflight(patchPath, refPath, runDir)
  }
  if (values['preflight-only'])
    return

  const prompt = buildPrompt({
    modelId: values.id,
    modelLabel: values.label,
    effort: values.effort,
    runDir,
    refPath,
    gridPath,
    protocolPath: join(taskDir, 'PROMPT.md'),
  })

  const t0 = Date.now()
  let rc = 0
  let timedOut = false

  if (runner === 'dsh') {
    const res = spawnSync(
      DSH_BIN,
      [
        '--profile',
        'headless',
        '--patch',
        patchPath,
        '--permission-mode',
        'workspace-write',
        '--approval-policy',
        'never',
        '--json',
        '-',
      ],
      { cwd: runDir, input: prompt, encoding: 'utf8', timeout: timeoutSecs * 1000, maxBuffer: 64 * 1024 * 1024 },
    )
    writeFileSync(join(runDir, 'dsh-events.jsonl'), res.stdout ?? '', 'utf8')
    writeFileSync(join(runDir, 'dsh-stderr.log'), res.stderr ?? '', 'utf8')
    if (res.error && (res.error as NodeJS.ErrnoException).code === 'ETIMEDOUT') {
      timedOut = true
      rc = 124
    }
    else {
      rc = res.status ?? 1
    }
  }
  else if (runner === 'codex') {
    const res = spawnSync(
      CODEX_BIN,
      [
        'exec',
        '-m',
        values.model,
        '-c',
        `model_reasoning_effort="${values.effort}"`,
        '-C',
        runDir,
        '--skip-git-repo-check',
        '-s',
        'workspace-write',
        '--ephemeral',
        '-i',
        refPath,
        '-i',
        gridPath,
        '-',
      ],
      { cwd: runDir, input: prompt, stdio: ['pipe', 'inherit', 'inherit'], encoding: 'utf8', timeout: timeoutSecs * 1000 },
    )
    if (res.error && (res.error as NodeJS.ErrnoException).code === 'ETIMEDOUT') {
      timedOut = true
      rc = 124
    }
    else {
      rc = res.status ?? 1
    }
  }
  else {
    const res = spawnSync(
      AGY_BIN,
      [
        '--sandbox',
        '--disable-slash-commands',
        '--mode',
        'accept-edits',
        '--model',
        values.model,
        '--print-timeout',
        `${timeoutSecs}s`,
        '--add-dir',
        runDir,
        `--print=${prompt}`,
      ],
      { cwd: runDir, stdio: 'inherit', encoding: 'utf8', timeout: (timeoutSecs + 15) * 1000 },
    )
    if (res.error && (res.error as NodeJS.ErrnoException).code === 'ETIMEDOUT') {
      timedOut = true
      rc = 124
    }
    else {
      rc = res.status ?? 1
    }
  }

  const t1 = Date.now()
  const elapsed = Number(((t1 - t0) / 1000).toFixed(2))
  const metaPath = join(runDir, 'meta.json')
  const meta: Record<string, unknown> = existsSync(metaPath)
    ? (JSON.parse(readFileSync(metaPath, 'utf8')) as Record<string, unknown>)
    : {}

  if (!('script_elapsed_secs' in meta) && 'elapsed_secs' in meta)
    meta.script_elapsed_secs = meta.elapsed_secs

  meta.model_id = values.id
  meta.model_label = values.label
  meta.effort = values.effort
  meta.task = values.task
  meta.runner = runner
  meta.cli_model = values.model
  meta.ref_sha256 = refSha256
  meta.elapsed_secs = elapsed
  if (timedOut)
    meta.timed_out = true

  const usage = runner === 'dsh' ? parseDshUsage(join(runDir, 'dsh-events.jsonl'), values.model, t0, t1) : null
  if (usage)
    meta.usage = usage
  meta.cost = computeCost(values.model, usage, loadPricingTable())
  writeFileSync(metaPath, `${JSON.stringify(meta, null, 2)}\n`, 'utf8')

  const audit = auditRunDir(runDir, { checkParity: true })
  meta.audit = {
    passed: audit.passed,
    fair_play_ok: audit.fair_play_ok,
    fair_play_scope: audit.fair_play_scope,
    scanned_scripts: audit.scanned_scripts,
    violations: audit.violations,
    missing_files: audit.missing_files,
    artifact_errors: audit.artifact_errors,
    parity: audit.parity,
  }
  writeFileSync(metaPath, `${JSON.stringify(meta, null, 2)}\n`, 'utf8')

  process.stdout.write(
    `${JSON.stringify(
      {
        id: values.id,
        rc,
        timed_out: timedOut,
        elapsed_secs: elapsed,
        audit_passed: audit.passed,
        missing: audit.missing_files,
        cost: meta.cost,
      },
      null,
      2,
    )}\n`,
  )
  process.exitCode = audit.passed ? rc : 1
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  main().catch((err) => {
    process.stderr.write(`${err instanceof Error ? err.stack ?? err.message : String(err)}\n`)
    process.exitCode = 1
  })
}
