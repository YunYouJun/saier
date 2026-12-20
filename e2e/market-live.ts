import type { Page } from '@playwright/test'
import type { Checks, Run } from './market-flow.ts'
import assert from 'node:assert/strict'
import { execFile, execFileSync } from 'node:child_process'
import { randomBytes } from 'node:crypto'
import { existsSync, mkdirSync, readFileSync, renameSync, unlinkSync, writeFileSync } from 'node:fs'
import { homedir } from 'node:os'
import { join, resolve } from 'node:path'
import process from 'node:process'
import { setTimeout as delay } from 'node:timers/promises'
import { parseArgs, promisify } from 'node:util'
import { chromium } from '@playwright/test'
import { exercise } from './market-flow.ts'
import { marketAction } from './market-release.ts'

function log(...items: unknown[]): void {
  process.stdout.write(`${items.join(' ')}\n`)
}

const exec = promisify(execFile)
const state = join(homedir(), '.local/state/saier')
const journal = join(state, 'market-live.json')
const admin = resolve(process.env.YUNLEFUN_ADMIN_DIR || '../../YunLeFun/admin')
const sessions = new Set<string>()
let stopped = false
let step = 'arguments'
const origin = 'https://saier.yunle.fun'

async function agent(session: string, ...args: string[]): Promise<string> {
  const { stdout } = await exec('agent-browser', ['--session', session, ...args], {
    timeout: 45000,
    env: { ...process.env, AGENT_BROWSER_IDLE_TIMEOUT: '10m' },
  })
  return stdout.trim()
}

async function login(id: string): Promise<Page> {
  assert(/^production-[a-z0-9-]+$/.test(id))
  const session = `saier-${randomBytes(10).toString('hex')}`
  const managed = join(homedir(), '.config/yunlefun', `managed-${id}.json`)
  const args = ['--environment=production', '--tag=zero-balance', `--id=${id}`]
  if (existsSync(managed))
    args.push(`--file=${managed}`)
  const cli = (cmd: string, ...flags: string[]) => exec(process.execPath, ['scripts/test-accounts.mjs', cmd, ...args, ...flags], { cwd: admin, timeout: 90000 })
  step = 'metadata'
  await cli('check')
  sessions.add(session)
  step = 'open Saier'
  await agent(session, 'open', origin)
  step = 'start SSO'
  await agent(session, 'wait', 'button.site-account-button:not(:disabled)')
  await agent(session, 'click', 'button.site-account-button')
  step = 'login form'
  await agent(session, 'wait', 'input[name=identifier]')
  step = 'issuer'
  const url = new URL(await agent(session, 'get', 'url'))
  assert.equal(url.origin, 'https://auth.yunle.fun')
  assert.equal(url.pathname, '/login')
  step = 'managed login'
  await cli('login', `--session=${session}`, `--url=${url.href}`, `--expect-url=${origin}/**`)
  step = 'browser session'
  const endpoint = await agent(session, 'get', 'cdp-url')
  assert.equal(new URL(endpoint).hostname, '127.0.0.1')
  step = 'Playwright connection'
  const browser = await chromium.connectOverCDP(endpoint, { timeout: 15000 })
  step = 'account indicator'
  const page = browser.contexts().flatMap(c => c.pages()).find(p => p.url().startsWith(`${origin}/`))
  assert(page)
  page.setDefaultTimeout(25000)
  await page.locator('.site-account-button--signed-in').waitFor()
  return page
}

function inspect(run: Run, keys: string[] = []): Awaited<ReturnType<Checks['probe']>> {
  // ssh joins command arguments into a shell string. Only allow generated identifiers.
  assert(/^\d{8}-[a-f0-9]{16}$/.test(run.id))
  assert(!run.slug || /^community-[a-f0-9-]{36}$/.test(run.slug))
  assert(keys.every(k => /^user-storage\/saier-market\/[a-f0-9-]{36}\.saierbrush$/.test(k)))
  const output = execFileSync('ssh', [
    '-T',
    '-oBatchMode=yes',
    '-oStrictHostKeyChecking=yes',
    'yunlefun-prod',
    'sudo',
    '-n',
    'docker',
    'exec',
    '-i',
    'yunlefun-storage',
    'node',
    '--input-type=module',
    '-',
    run.id,
    run.slug || 'none',
    ...keys,
  ], { input: readFileSync(new URL('./market-probe.mjs', import.meta.url)), encoding: 'utf8', timeout: 30000, stdio: 'pipe' })
  return JSON.parse(output)
}

async function closeSessions(): Promise<void> {
  await Promise.all([...sessions].map(async (session) => {
    await agent(session, 'close')
    sessions.delete(session)
  }))
}

// The journal survives a killed runner. Only reclaim the local lock if the OS
// confirms that its owner is gone. Presence of a journal still blocks publishing.
function acquire(lock: string): void {
  if (existsSync(lock)) {
    const pid = Number(readFileSync(lock, 'utf8'))
    assert(Number.isSafeInteger(pid) && pid > 0)
    try {
      process.kill(pid, 0)
    }
    catch (error) {
      if ((error as NodeJS.ErrnoException).code === 'ESRCH')
        unlinkSync(lock)
    }
  }
  writeFileSync(lock, String(process.pid), { flag: 'wx', mode: 0o600 })
}

async function main(): Promise<void> {
  const { values } = parseArgs({ options: { production: { type: 'boolean' }, update: { type: 'boolean' }, cleanup: { type: 'boolean' } } })
  if (!values.production || (values.cleanup && values.update) || process.env.CI) {
    console.error('Run locally with --production and either --update or --cleanup if needed.')
    throw new Error('Explicit local production run required')
  }
  const recovery = !!values.cleanup
  const owner = process.env.SAIER_MARKET_OWNER
  const reader = process.env.SAIER_MARKET_READER
  if (!owner || (!recovery && (!reader || reader === owner))) {
    console.error('Set SAIER_MARKET_OWNER and a distinct SAIER_MARKET_READER to authorized account IDs.')
    process.exitCode = 1
    return
  }
  mkdirSync(state, { recursive: true, mode: 0o700 })
  const lock = join(state, 'market-live.lock')
  step = 'local lock'
  acquire(lock)
  try {
    step = 'recovery journal'
    assert.equal(existsSync(journal), recovery)
    const run: Run = recovery
      ? JSON.parse(readFileSync(journal, 'utf8'))
      : { id: `${new Date().toISOString().slice(0, 10).replaceAll('-', '')}-${randomBytes(8).toString('hex')}`, owner, keys: [] }
    assert.equal(run.owner, owner)
    log('Saier QA', run.id)
    let a: Page | undefined
    let b: Page | undefined
    if (!recovery) {
      a = await login(owner)
      b = await login(reader!)
    }
    let failed = false
    try {
      step = 'catalog budget'
      await exercise(run, {
        probe: async keys => inspect(run, keys),
        persist() {
          writeFileSync(`${journal}.tmp`, JSON.stringify(run), { mode: 0o600 })
          renameSync(`${journal}.tmp`, journal)
        },
        interrupted: () => stopped,
        async action(mode, revision) {
          step = mode
          log(mode, revision ?? '')
          if (mode === 'remove' && (!a || a.isClosed()))
            a = await login(owner)
          const page = mode === 'reader' || mode === 'absent' ? b : a
          assert(page)
          await marketAction(page, mode, run.id, revision)
        },
      }, !!values.update, recovery)
    }
    catch (error) {
      console.error('Flow failed at', step, error instanceof Error ? error.name : 'error')
      failed = true
    }
    finally {
      await closeSessions()
    }
    if (existsSync(journal)) {
      step = 'PostgreSQL and COS cleanup'
      let remaining = run.keys
      for (let i = 0; i < 5; i++) {
        const snapshot = inspect(run, remaining)
        assert(!snapshot.rows.length && !snapshot.reactions.length)
        remaining = snapshot.remaining
        if (!remaining.length)
          break
        if (i < 4 && !stopped)
          await delay(90000)
        else
          throw new Error('COS cleanup pending')
      }
      unlinkSync(journal)
      log('No listing or reactions remain. COS objects removed:', run.keys.length)
    }
    if (failed || stopped)
      process.exitCode = 1
    else
      log(recovery ? 'Recovery complete' : 'Cross-account acceptance passed')
  }
  finally {
    unlinkSync(lock)
  }
}

for (const signal of ['SIGINT', 'SIGTERM'] as const) {
  process.on(signal, () => {
    stopped = true
  })
}

main().catch((error) => {
  console.error('Stopped at', step, error instanceof Error ? error.name : 'error')
  process.exitCode = 1
}).finally(async () => {
  if (existsSync(journal))
    console.error('Pending cleanup: pnpm test:market:live --production --cleanup')
  await closeSessions().catch(() => {
    process.exitCode = 1
  })
})
