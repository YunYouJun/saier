import type { Checks, Run } from '../e2e/market-flow'
import { describe, expect, it, vi } from 'vitest'
import { exercise } from '../e2e/market-flow'

function fixture() {
  const run: Run = { id: '20261219-ba7327388f7a2ea6', owner: 'a', keys: [] }
  const calls: string[] = []
  const state = { count: 0, bytes: 0, revision: 0, stop: false, fail: '', readers: 1 }
  const checks: Checks = {
    interrupted: () => state.stop,
    persist: vi.fn(),
    async probe() {
      return {
        catalog: state,
        rows: state.revision
          ? [{
              slug: `community-${'a'.repeat(36)}`,
              key: `user-storage/saier-market/${String(state.revision).repeat(36)}.saierbrush`,
              revision: state.revision,
              size: 1200,
              readers: state.readers,
            }]
          : [],
        reactions: state.revision ? ['install', 'like', 'save'] : [],
        remaining: [],
      }
    },
    async action(mode) {
      calls.push(mode)
      if (mode === 'publish' || mode === 'update')
        state.revision++
      if (mode === 'remove')
        state.revision = 0
      if (state.fail === mode)
        throw new Error('response lost')
    },
  }
  return { state, checks, calls, run }
}

describe('market release orchestration without production access', () => {
  it('uses one upload unless a revision was explicitly requested', async () => {
    const { run, checks, calls } = fixture()
    await exercise(run, checks, false, false)
    expect(calls).toEqual(['publish', 'reader', 'remove', 'absent'])
    expect(run.keys).toHaveLength(1)
  })

  it.each(['publish', 'reader', 'update'])('withdraws after %s failure without repeating writes', async (mode) => {
    const { state, run, checks, calls } = fixture()
    state.fail = mode
    await expect(exercise(run, checks, true, false)).rejects.toThrow('response lost')
    expect(calls.at(-1)).toBe('remove')
    expect(calls.filter(c => c === 'publish')).toHaveLength(1)
    expect(run.keys).toHaveLength(mode === 'update' ? 2 : 1)
    expect(state.revision).toBe(0)
  })

  it('attempts owner withdrawal even if the verification host becomes unavailable', async () => {
    const { run, checks, calls } = fixture()
    const probe = checks.probe
    checks.probe = () => calls.length ? Promise.reject(new Error('offline')) : probe()
    await expect(exercise(run, checks, false, false)).rejects.toThrow()
    expect(calls).toEqual(['publish', 'remove'])
  })

  it('rejects same-account activity and still cleans up', async () => {
    const { state, run, checks, calls } = fixture()
    state.readers = 0
    await expect(exercise(run, checks, false, false)).rejects.toThrow()
    expect(calls.at(-1)).toBe('remove')
  })

  it('drains an interrupted publish before withdrawal', async () => {
    const { run, checks, calls } = fixture()
    checks.interrupted = () => calls.includes('publish')
    await expect(exercise(run, checks, true, false)).rejects.toThrow()
    expect(calls).toEqual(['publish', 'remove'])
  })

  it.each([{ count: 11 }, { bytes: 131073 }, { revision: 1 }])('rejects unsafe preflight %o without a market request', async (patch) => {
    const { state, run, checks, calls } = fixture()
    Object.assign(state, patch)
    await expect(exercise(run, checks, false, false)).rejects.toThrow()
    expect(calls).toEqual([])
    expect(checks.persist).not.toHaveBeenCalled()
  })

  it('can resume cleanup even over budget, and never removes a different slug', async () => {
    const { state, run, checks, calls } = fixture()
    state.revision = 1
    state.count = 100
    run.slug = `community-${'b'.repeat(36)}`
    await expect(exercise(run, checks, false, true)).rejects.toThrow()
    expect(calls).toEqual([])
    run.slug = undefined
    await exercise(run, checks, false, true)
    await exercise(run, checks, false, true)
    expect(calls).toEqual(['remove'])
  })
})
