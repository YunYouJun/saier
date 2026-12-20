import assert from 'node:assert/strict'

export interface Run {
  id: string
  owner: string
  slug?: string
  keys: string[]
}

interface Snapshot {
  catalog: { count: number, bytes: number }
  rows: { slug: string, key: string, revision: number, size: number, readers: number }[]
  reactions: string[]
  remaining: string[]
}

export interface Checks {
  probe: (keys?: string[]) => Promise<Snapshot>
  action: (mode: 'publish' | 'reader' | 'update' | 'remove' | 'absent', revision?: number) => Promise<void>
  persist: () => void
  interrupted: () => boolean
}

/** Bound catalog fan-out before opening the market. Never prohibit cleanup on cost grounds. */
export function checkBudget(snapshot: Snapshot): void {
  assert.equal(snapshot.rows.length, 0, 'Run marker already exists')
  assert(snapshot.catalog.count <= 10 && snapshot.catalog.bytes <= 128 * 1024, 'Live catalog exceeds the test budget')
}

/** Record only the exact run, including new object keys from a partially completed update. */
export function capture(run: Run, snapshot: Snapshot): void {
  assert(snapshot.rows.length <= 1, 'Ambiguous run marker')
  const row = snapshot.rows[0]
  if (!row)
    return
  assert(/^community-[a-f0-9-]{36}$/.test(row.slug) && (!run.slug || run.slug === row.slug))
  assert(/^user-storage\/saier-market\/[a-f0-9-]{36}\.saierbrush$/.test(row.key))
  run.slug = row.slug
  if (!run.keys.includes(row.key))
    run.keys.push(row.key)
}

/** Publish exactly once. The caller handles eventual object GC after the UI has closed. */
export async function exercise(run: Run, checks: Checks, update: boolean, recovery: boolean): Promise<void> {
  const { action, probe, interrupted, persist } = checks
  if (!recovery) {
    checkBudget(await probe())
    assert(!interrupted())
    persist()
  }
  try {
    if (!recovery) {
      for (const revision of update ? [1, 2] : [1]) {
        assert(!interrupted())
        await action(revision === 1 ? 'publish' : 'update')
        const published = await probe()
        capture(run, published)
        persist()
        assert.equal(published.rows[0]?.revision, revision)
        assert.equal(run.keys.length, revision)
        assert(published.rows[0].size > 0 && published.rows[0].size <= 16 * 1024)
        assert(!interrupted())
        await action('reader', revision)
        const read = await probe()
        assert.equal(read.rows[0]?.readers, 1)
        assert.deepEqual(read.reactions, ['install', 'like', 'save'])
      }
    }
  }
  finally {
    // A lost SSH connection must not prevent a UI withdrawal. The UI requires
    // one exact marker, the owner's Remove control and a matching confirmation.
    const current = await probe().catch(() => undefined)
    if (current) {
      capture(run, current)
      persist()
    }
    if (!current || current.rows.length)
      await action('remove')
    assert(current, 'Could not record final object keys')
    const clean = await probe()
    assert.equal(clean.rows.length, 0)
    assert.deepEqual(clean.reactions, [])
  }
  if (!recovery && !interrupted())
    await action('absent')
}
