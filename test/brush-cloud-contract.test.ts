import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')

function readRepoFile(path: string): string {
  return readFileSync(resolve(rootDir, path), 'utf8')
}

describe('brush cloud storage contract', () => {
  it('keeps brush sync on generic HTTP storage API actions without CloudBase fallback', () => {
    const composable = readRepoFile('site/app/composables/useYunlefunBrushLibrary.ts')

    expect(composable).toContain('useStorageAccount()')
    expect(composable).toContain('callStorageApi(\'listStorageFiles\'')
    expect(composable).toContain('callStorageApi(\'reserveStorageUpload\'')
    expect(composable).toContain('callStorageApi(\'finalizeStorageUpload\'')
    expect(composable).toContain('kind: BRUSH_LIBRARY_KIND')
    expect(composable).toContain('slotKey: BRUSH_LIBRARY_SLOT_KEY')

    expect(composable).not.toContain('user-storage-api')
    expect(composable).not.toContain('getCloudbaseApp')
    expect(composable).not.toContain('callFunction')
    expect(composable).not.toContain('account-api')
    expect(composable).not.toContain('callAccountApi')
    expect(composable).not.toContain('getBrushLibraryFile')
    expect(composable).not.toContain('reserveBrushLibraryUpload')
    expect(composable).not.toContain('finalizeBrushLibraryUpload')
  })

  it('keeps project sync on the same HTTP storage API boundary without CloudBase fallback', () => {
    const composable = readRepoFile('site/app/composables/useYunlefunCloudFiles.ts')

    expect(composable).toContain('useStorageAccount()')
    expect(composable).toContain('callStorageApi(\'getStorageQuota\'')
    expect(composable).toContain('callStorageApi(\'listStorageFiles\'')
    expect(composable).toContain('callStorageApi(\'reserveStorageUpload\'')
    expect(composable).toContain('callStorageApi(\'finalizeStorageUpload\'')
    expect(composable).toContain('callStorageApi(\'deleteStorageFile\'')
    expect(composable).toContain('callStorageApi(\'renameStorageFile\'')
    expect(composable).toContain('kind: \'project\'')

    expect(composable).not.toContain('user-storage-api')
    expect(composable).not.toContain('getCloudbaseApp')
    expect(composable).not.toContain('callFunction')
    expect(composable).not.toContain('account-api')
    expect(composable).not.toContain('callAccountApi')
  })

  it('documents app/kind policy on storage.yunle.fun instead of brush-specific backend actions', () => {
    const task = readRepoFile('docs/design/tasks/P10-01-brush-cloud-sync.md')
    const migration = readRepoFile('docs/design/cloudbase-migration.md')
    const combined = `${task}\n${migration}`

    expect(combined).toContain('storage.yunle.fun')
    expect(combined).toContain('kind: \'brush-library\'')
    expect(combined).toContain('slotKey: \'default\'')
    expect(combined).toContain('singletonBy')
    expect(combined).toContain('不解析 `saier.brush-library.v1`')

    expect(combined).not.toContain('getBrushLibraryFile')
    expect(combined).not.toContain('reserveBrushLibraryUpload')
    expect(combined).not.toContain('finalizeBrushLibraryUpload')
  })
})
