import { execFile } from 'node:child_process'
import { readFile, writeFile } from 'node:fs/promises'
import os from 'node:os'
import { dirname, resolve } from 'node:path'
import process from 'node:process'
import { fileURLToPath } from 'node:url'
import { promisify } from 'node:util'

const execFileAsync = promisify(execFile)

const __dirname = dirname(fileURLToPath(import.meta.url))
const REPO_ROOT = resolve(__dirname, '..')
const DEFAULT_DATA_PATH = resolve(REPO_ROOT, 'docs/design/performance-baseline/memory-comparison.json')
const DEFAULT_REPORT_PATH = resolve(REPO_ROOT, 'docs/design/performance-baseline/memory-report.md')

const VALID_SCENARIOS = [
  'S1-idle-4k',
  'S2-active-4k-10layers',
  'S3-sustained-4k-20layers',
]

function printHelp() {
  console.log(`Saier Memory Benchmark & Comparison Harness

Usage:
  pnpm perf:memory [options]

Actions:
  --report                     Generate Markdown report from memory-comparison.json (default)
  --sample-process <pid|name>  Sample live process RSS / Working Set over time
  --run-saier-self-check       Run saier-studio self-check to capture peak RSS / Working Set (macOS/Linux/Windows)
  -h, --help                   Show this help text

Options for --sample-process:
  --app <label>                Display name for the measured app (required)
  --scenario <id>              One of: ${VALID_SCENARIOS.join(', ')} (required)
  --duration <seconds>         Sampling window in seconds (default: 10)
  --interval <ms>              Sampling interval in milliseconds (default: 500)
  --notes <text>               Optional run notes
  --save                       Append measurement to memory-comparison.json and regenerate report

Options for --run-saier-self-check:
  --bin <path>                 Path to prebuilt saier-studio binary (otherwise build before measuring)
  --notes <text>               Optional run notes
  --save                       Append measurement to memory-comparison.json and regenerate report

Examples:
  pnpm perf:memory --report
  pnpm perf:memory --sample-process saier-studio --app "Saier Studio" --scenario S1-idle-4k --duration 10 --save
  pnpm perf:memory --sample-process "Clip Studio Paint" --app "CSP" --scenario S2-active-4k-10layers --save
  pnpm perf:memory --run-saier-self-check --save`)
}

function parseArgs(argv) {
  const opts = {
    action: 'report',
    duration: 10,
    interval: 500,
    save: false,
  }

  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i]
    switch (arg) {
      case '-h':
      case '--help':
        opts.action = 'help'
        break
      case '--report':
        opts.action = 'report'
        break
      case '--sample-process':
        opts.action = 'sample-process'
        opts.target = argv[++i]
        break
      case '--run-saier-self-check':
        opts.action = 'self-check'
        break
      case '--app':
        opts.app = argv[++i]
        break
      case '--scenario':
        opts.scenario = argv[++i]
        break
      case '--duration':
        opts.duration = Number(argv[++i])
        break
      case '--interval':
        opts.interval = Number(argv[++i])
        break
      case '--bin':
        opts.bin = argv[++i]
        break
      case '--notes':
        opts.notes = argv[++i]
        break
      case '--save':
        opts.save = true
        break
      default:
        throw new Error(`Unknown argument: ${arg}. Pass --help for usage.`)
    }
  }

  return opts
}

function round2(n) {
  return Math.round(n * 100) / 100
}

function computeMedian(values) {
  if (values.length === 0)
    return 0
  const sorted = [...values].sort((a, b) => a - b)
  const mid = Math.floor(sorted.length / 2)
  if (sorted.length % 2 === 0)
    return (sorted[mid - 1] + sorted[mid]) / 2
  return sorted[mid]
}

function getMachineMeta() {
  const cpus = os.cpus()
  return {
    platform: `${os.platform()} ${os.release()} (${os.arch()})`,
    cpuModel: cpus[0]?.model?.trim() || 'unknown',
    totalRamGiB: round2(os.totalmem() / (1024 ** 3)),
  }
}

async function sampleUnixRssMiB(target) {
  const isNumericPid = /^\d+$/.test(target)
  if (isNumericPid) {
    const { stdout } = await execFileAsync('ps', ['-o', 'rss=', '-p', target])
    const kb = Number.parseFloat(stdout.trim())
    if (!Number.isFinite(kb))
      throw new TypeError(`Process PID ${target} not found or exited.`)
    return { totalMiB: round2(kb / 1024), processCount: 1 }
  }

  const { stdout } = await execFileAsync('ps', ['-axo', 'pid=,rss=,comm=,args='])
  const needle = target.toLowerCase()
  let totalKb = 0
  let count = 0

  for (const line of stdout.split('\n')) {
    const trimmed = line.trim()
    if (!trimmed)
      continue
    const match = /^(\d+)\s+(\d+)\s+/.exec(trimmed)
    if (!match)
      continue
    const pid = Number(match[1])
    if (pid === process.pid)
      continue
    const rssKb = Number(match[2])
    const cmdline = trimmed.slice(match[0].length).toLowerCase()
    if (cmdline.includes('memory-benchmark.mjs'))
      continue
    if (cmdline.includes(needle)) {
      totalKb += rssKb
      count += 1
    }
  }

  if (count === 0)
    throw new Error(`No running process matched "${target}".`)

  return { totalMiB: round2(totalKb / 1024), processCount: count }
}

async function sampleWindowsWorkingSetMiB(target) {
  const isNumericPid = /^\d+$/.test(target)
  const psScript = isNumericPid
    ? `$p = Get-Process -Id ${target} -ErrorAction Stop; "1 $($p.WorkingSet64)"`
    : `$procs = @(Get-Process | Where-Object { $_.ProcessName -like '*${target.replace(/'/g, '\'\'')}*' }); if ($procs.Count -eq 0) { exit 2 }; $sum = ($procs | Measure-Object -Property WorkingSet64 -Sum).Sum; "$($procs.Count) $sum"`

  const { stdout } = await execFileAsync('powershell', ['-NoProfile', '-Command', psScript])
  const [countRaw, bytesRaw] = stdout.trim().split(/\s+/)
  const processCount = Number.parseInt(countRaw, 10)
  const bytes = Number.parseFloat(bytesRaw)
  if (!Number.isFinite(processCount) || processCount <= 0 || !Number.isFinite(bytes))
    throw new Error(`Unable to read WorkingSet64 for "${target}".`)
  return { totalMiB: round2(bytes / (1024 * 1024)), processCount }
}

async function sampleProcessOnce(target) {
  if (process.platform === 'win32')
    return sampleWindowsWorkingSetMiB(target)
  return sampleUnixRssMiB(target)
}

function sleep(ms) {
  return new Promise(resolveSleep => setTimeout(resolveSleep, ms))
}

async function runSampleProcess(opts) {
  if (!opts.target)
    throw new Error('--sample-process requires a PID or process name.')
  if (!opts.app)
    throw new Error('--app <label> is required with --sample-process.')
  if (!opts.scenario || !VALID_SCENARIOS.includes(opts.scenario))
    throw new Error(`--scenario must be one of: ${VALID_SCENARIOS.join(', ')}`)
  if (!Number.isFinite(opts.duration) || opts.duration <= 0)
    throw new Error('--duration must be a positive number of seconds.')
  if (!Number.isFinite(opts.interval) || opts.interval < 50)
    throw new Error('--interval must be at least 50 ms.')

  const samples = []
  const processCounts = []
  const deadline = Date.now() + opts.duration * 1000

  while (Date.now() <= deadline || samples.length === 0) {
    const { totalMiB, processCount } = await sampleProcessOnce(opts.target)
    samples.push(totalMiB)
    processCounts.push(processCount)
    if (Date.now() >= deadline)
      break
    await sleep(opts.interval)
  }

  const minMiB = round2(Math.min(...samples))
  const peakMiB = round2(Math.max(...samples))
  const medianMiB = round2(computeMedian(samples))
  const machine = getMachineMeta()
  const nowIso = new Date().toISOString()

  return {
    id: `${opts.app.toLowerCase().replace(/[^a-z0-9]+/g, '-')}-${opts.scenario}-${nowIso.slice(0, 10)}`,
    app: opts.app,
    scenario: opts.scenario,
    sourceType: 'measured-process-rss',
    capturedAt: nowIso,
    platform: machine.platform,
    cpuModel: machine.cpuModel,
    totalRamGiB: machine.totalRamGiB,
    target: opts.target,
    sampleCount: samples.length,
    matchedProcesses: Math.max(...processCounts),
    minMiB,
    medianMiB,
    peakMiB,
    notes: opts.notes || `Sampled RSS for "${opts.target}" over ${opts.duration}s (${opts.interval}ms interval).`,
  }
}

async function resolveSelfCheckBinary(binary) {
  if (binary)
    return resolve(REPO_ROOT, binary)

  const { stdout } = await execFileAsync(
    'cargo',
    ['build', '--release', '-p', 'saier-studio', '--bin', 'saier-studio', '--message-format=json-render-diagnostics'],
    { cwd: REPO_ROOT, maxBuffer: 10 * 1024 * 1024 },
  )
  const messages = stdout.trim().split('\n').map(line => JSON.parse(line))
  const artifact = messages.findLast(message => (
    message.reason === 'compiler-artifact' && message.target.name === 'saier-studio' && message.executable
  ))
  if (!artifact)
    throw new Error('Cargo did not report a saier-studio executable.')
  return artifact.executable
}

async function runSaierSelfCheckWindows(binPath) {
  const psScript = [
    '$ErrorActionPreference = \'Stop\'',
    'Add-Type -TypeDefinition @"',
    'using System;',
    'using System.Runtime.InteropServices;',
    'public static class SaierWinMem {',
    '  [StructLayout(LayoutKind.Sequential)]',
    '  public struct PROCESS_MEMORY_COUNTERS {',
    '    public uint cb;',
    '    public uint PageFaultCount;',
    '    public UIntPtr PeakWorkingSetSize;',
    '    public UIntPtr WorkingSetSize;',
    '    public UIntPtr QuotaPeakPagedPoolUsage;',
    '    public UIntPtr QuotaPagedPoolUsage;',
    '    public UIntPtr QuotaPeakNonPagedPoolUsage;',
    '    public UIntPtr QuotaNonPagedPoolUsage;',
    '    public UIntPtr PagefileUsage;',
    '    public UIntPtr PeakPagefileUsage;',
    '  }',
    '  [DllImport("kernel32.dll", SetLastError = true)]',
    '  public static extern bool K32GetProcessMemoryInfo(IntPtr hProcess, out PROCESS_MEMORY_COUNTERS ppsmemCounters, uint cb);',
    '}',
    '"@',
    '$psi = [System.Diagnostics.ProcessStartInfo]::new($env:SAIER_BENCH_BIN, \'self-check\')',
    '$psi.WorkingDirectory = $env:SAIER_BENCH_CWD',
    '$psi.UseShellExecute = $false',
    '$psi.RedirectStandardOutput = $true',
    '$psi.RedirectStandardError = $true',
    '$p = [System.Diagnostics.Process]::Start($psi)',
    'try {',
    '  $outTask = $p.StandardOutput.ReadToEndAsync()',
    '  $errTask = $p.StandardError.ReadToEndAsync()',
    '  $p.WaitForExit()',
    '  $stdout = $outTask.GetAwaiter().GetResult()',
    '  $stderr = $errTask.GetAwaiter().GetResult()',
    '  $pmc = New-Object SaierWinMem+PROCESS_MEMORY_COUNTERS',
    '  $pmc.cb = [uint32][System.Runtime.InteropServices.Marshal]::SizeOf($pmc)',
    '  $ok = [SaierWinMem]::K32GetProcessMemoryInfo($p.Handle, [ref]$pmc, $pmc.cb)',
    '  if (-not $ok) { throw "K32GetProcessMemoryInfo failed with Win32 error $([System.Runtime.InteropServices.Marshal]::GetLastWin32Error())" }',
    '  [pscustomobject]@{',
    '    exitCode = $p.ExitCode',
    '    peakBytes = $pmc.PeakWorkingSetSize.ToUInt64()',
    '    stdout = $stdout',
    '    stderr = $stderr',
    '  } | ConvertTo-Json -Compress',
    '} finally {',
    '  $p.Dispose()',
    '}',
  ].join('\n')

  const startedAt = Date.now()
  const { stdout: psStdout } = await execFileAsync(
    'powershell',
    ['-NoProfile', '-Command', psScript],
    {
      cwd: REPO_ROOT,
      env: {
        ...process.env,
        SAIER_BENCH_BIN: binPath,
        SAIER_BENCH_CWD: REPO_ROOT,
      },
      maxBuffer: 10 * 1024 * 1024,
    },
  )
  const wallMs = Date.now() - startedAt
  const parsed = JSON.parse(psStdout.trim())
  if (parsed.exitCode !== 0)
    throw new Error(`saier-studio self-check exited with code ${parsed.exitCode}:\n${parsed.stderr || parsed.stdout}`)

  const peakBytes = Number(parsed.peakBytes)
  if (!Number.isFinite(peakBytes) || peakBytes <= 0)
    throw new Error(`Invalid PeakWorkingSetSize from K32GetProcessMemoryInfo: ${psStdout}`)

  return {
    stdout: parsed.stdout,
    peakMiB: round2(peakBytes / (1024 * 1024)),
    wallMs,
    method: 'Win32 K32GetProcessMemoryInfo PeakWorkingSetSize',
  }
}

async function runSaierSelfCheckUnix(binPath) {
  const timeFlag = process.platform === 'darwin' ? '-l' : '-v'
  const startedAt = Date.now()
  const { stdout, stderr } = await execFileAsync('/usr/bin/time', [timeFlag, binPath, 'self-check'], {
    cwd: REPO_ROOT,
    maxBuffer: 10 * 1024 * 1024,
  })
  const wallMs = Date.now() - startedAt

  let peakMiB = null
  if (process.platform === 'darwin') {
    const match = stderr.match(/(\d+)\s+maximum resident set size/i)
    if (match)
      peakMiB = round2(Number(match[1]) / (1024 * 1024))
  }
  else {
    const match = stderr.match(/Maximum resident set size \(kbytes\):\s*(\d+)/i)
    if (match)
      peakMiB = round2(Number(match[1]) / 1024)
  }

  if (peakMiB === null)
    throw new Error(`Could not parse maximum resident set size from /usr/bin/time output:\n${stderr}`)

  return { stdout, peakMiB, wallMs, method: `/usr/bin/time ${timeFlag}` }
}

async function runSaierSelfCheck(opts) {
  if (!['darwin', 'linux', 'win32'].includes(process.platform))
    throw new Error('--run-saier-self-check supports macOS, Linux, and Windows.')

  const binary = await resolveSelfCheckBinary(opts.bin)
  const { stdout, peakMiB, wallMs, method } = await (process.platform === 'win32'
    ? runSaierSelfCheckWindows(binary)
    : runSaierSelfCheckUnix(binary))
  const report = JSON.parse(stdout)
  const [width, height] = report.canvas_size
  if (width !== 8192 || height !== 8192 || report.status !== 'ok')
    throw new Error('Expected a successful 8192×8192 headless self-check.')

  const machine = getMachineMeta()
  const nowIso = new Date().toISOString()
  const details = `8192×8192, ${report.gpu_backend}, ${report.gpu_adapter}`
  const notes = [`Measured via ${method} (${details}).`, opts.notes].filter(Boolean).join(' ')

  return {
    id: `saier-studio-self-check-${process.platform}-${nowIso.slice(0, 10)}`,
    app: 'Saier Studio (headless self-check)',
    scenario: 'headless-self-check-8k',
    sourceType: 'measured-process-rss',
    capturedAt: nowIso,
    platform: machine.platform,
    cpuModel: machine.cpuModel,
    totalRamGiB: machine.totalRamGiB,
    peakMiB,
    wallMs,
    notes,
  }
}

function formatMeasuredMemoryCell(entry) {
  if (entry.peakMiB != null && entry.medianMiB != null)
    return `${entry.medianMiB.toFixed(2)} MiB median / ${entry.peakMiB.toFixed(2)} MiB peak`
  if (entry.peakMiB != null)
    return `${entry.peakMiB.toFixed(2)} MiB peak`
  if (entry.engineTotalMiB != null)
    return `${entry.engineTotalMiB.toFixed(1)} MiB engine (${entry.browserBytesMiB?.toFixed(2) ?? 'n/a'} MiB browserBytes)`
  return 'n/a'
}

function formatMarkdownTable(headers, rows) {
  const colWidths = headers.map((h, idx) => {
    const maxRowWidth = rows.reduce((max, row) => Math.max(max, String(row[idx] ?? '').length), 0)
    return Math.max(3, h.length, maxRowWidth)
  })
  const formatRow = cells => `| ${cells.map((cell, idx) => String(cell ?? '').padEnd(colWidths[idx])).join(' | ')} |`
  const separator = `| ${colWidths.map(w => '-'.repeat(w)).join(' | ')} |`
  return [
    formatRow(headers),
    separator,
    ...rows.map(formatRow),
  ]
}

function generateMarkdownReport(data) {
  const scenarioRows = data.methodology.scenarios.map(s => [
    `\`${s.id}\``,
    s.label,
    s.canvas,
    String(s.layers ?? 'Varies'),
    s.description,
  ])

  const communityRows = data.communityReference.map(item => [
    item.app,
    item.platform,
    item.installerSize,
    item.s1Idle4kMiB,
    item.s2Active4kMiB,
    item.s3Sustained4kMiB,
    item.notes,
  ])

  const measuredRows = data.measured.map(entry => [
    `\`${entry.id}\``,
    entry.app,
    `\`${entry.scenario}\``,
    `\`${entry.sourceType}\``,
    entry.capturedAt,
    entry.platform,
    formatMeasuredMemoryCell(entry),
    entry.notes || '',
  ])

  const lines = [
    '---',
    'title: Memory Comparison & Benchmark Report',
    '---',
    '',
    '# Memory Comparison & Benchmark Report',
    '',
    `> Source data: [\`memory-comparison.json\`](./memory-comparison.json) · Generated by \`pnpm perf:memory --report\``,
    '',
    '## Methodology & Scenarios',
    '',
    data.methodology.description,
    '',
    `- **Metric**: ${data.methodology.metricDefinition}`,
    ...data.methodology.caveats.map(c => `- **Caveat**: ${c}`),
    '',
    ...formatMarkdownTable(['Scenario ID', 'Label', 'Canvas', 'Layers', 'Description'], scenarioRows),
    '',
    '## Community Rough Reference Ranges',
    '',
    '> These figures are **rough community-reported ranges** (`community-estimate`), not same-machine benchmarks. Use `pnpm perf:memory --sample-process ... --save` to record side-by-side RSS measurements on your own hardware.',
    '',
    ...formatMarkdownTable(
      ['App', 'Platform', 'Installer Size', 'S1 Blank 4K', 'S2 Active 4K (10L)', 'S3 Sustained 4K (20L)', 'Notes'],
      communityRows,
    ),
    '',
    '## Saier Architectural Reference',
    '',
    `- **${data.saierReference.studioDesktop.app}**: Installer \`${data.saierReference.studioDesktop.installerSize}\` · Tile format: ${data.saierReference.studioDesktop.tileFormat} · Status: ${data.saierReference.studioDesktop.status}`,
    `- **${data.saierReference.webCore.app}**: Tile format: ${data.saierReference.webCore.tileFormat} · Baseline: [\`latest.json\`](./latest.json)`,
    '',
    '## Recorded Measurements',
    '',
    ...formatMarkdownTable(
      ['ID', 'App', 'Scenario', 'Source Type', 'Captured At', 'Platform', 'Memory', 'Notes'],
      measuredRows,
    ),
    '',
    '## Record Your Own Measurements',
    '',
    '```bash',
    '# Regenerate this report from memory-comparison.json',
    'pnpm perf:memory --report',
    '',
    '# Sample a running app RSS / Working Set and save to JSON + report',
    'pnpm perf:memory --sample-process saier-studio --app "Saier Studio" --scenario S1-idle-4k --duration 10 --save',
    'pnpm perf:memory --sample-process "Clip Studio Paint" --app "CSP" --scenario S2-active-4k-10layers --duration 10 --save',
    '',
    '# Measure Saier Studio headless self-check peak RSS / Working Set',
    'pnpm perf:memory --run-saier-self-check --save',
    '```',
  ]

  return `${lines.join('\n')}\n`
}

async function loadComparisonData() {
  const raw = await readFile(DEFAULT_DATA_PATH, 'utf8')
  return JSON.parse(raw)
}

async function writeReport(data) {
  const markdown = generateMarkdownReport(data)
  await writeFile(DEFAULT_REPORT_PATH, markdown, 'utf8')
}

function printSummary(data) {
  console.log('\nCommunity Reference Ranges (non-exact):')
  for (const ref of data.communityReference) {
    console.log(`  - ${ref.app.padEnd(26)} S1: ${ref.s1Idle4kMiB.padEnd(14)} S2: ${ref.s2Active4kMiB.padEnd(16)} Installer: ${ref.installerSize}`)
  }

  console.log('\nRecorded Measurements:')
  for (const item of data.measured) {
    console.log(`  - [${item.sourceType}] ${item.app} (${item.scenario}): ${formatMeasuredMemoryCell(item)}`)
  }
  console.log(`\nReport written to: ${DEFAULT_REPORT_PATH}`)
}

async function main() {
  const opts = parseArgs(process.argv.slice(2))

  if (opts.action === 'help') {
    printHelp()
    return
  }

  const data = await loadComparisonData()

  if (opts.action === 'report') {
    await writeReport(data)
    printSummary(data)
    return
  }

  let result
  if (opts.action === 'sample-process') {
    result = await runSampleProcess(opts)
  }
  else if (opts.action === 'self-check') {
    result = await runSaierSelfCheck(opts)
  }

  console.log(JSON.stringify(result, null, 2))

  if (opts.save) {
    data.measured.push(result)
    await writeFile(DEFAULT_DATA_PATH, `${JSON.stringify(data, null, 2)}\n`, 'utf8')
    await writeReport(data)
    console.log(`Saved entry "${result.id}" and updated ${DEFAULT_REPORT_PATH}`)
  }
  else {
    console.log('Dry run complete. Pass --save to append this entry to memory-comparison.json and regenerate memory-report.md.')
  }
}

main().catch((error) => {
  console.error(error instanceof Error ? error.message : String(error))
  process.exitCode = 1
})
