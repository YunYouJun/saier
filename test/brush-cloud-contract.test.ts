import { readFileSync } from 'node:fs'
import { dirname, resolve } from 'node:path'
import { fileURLToPath } from 'node:url'
import { describe, expect, it } from 'vitest'

const rootDir = resolve(dirname(fileURLToPath(import.meta.url)), '..')

function readRepoFile(path: string): string {
  return readFileSync(resolve(rootDir, path), 'utf8')
}

describe('brush cloud storage contract', () => {
  it('keeps brush sync on generic HTTP storage API actions', () => {
    const composable = readRepoFile('site/app/composables/useYunlefunBrushLibrary.ts')

    expect(composable).toContain('useStorageAccount()')
    expect(composable).toContain('callStorageApi(\'listStorageFiles\'')
    expect(composable).toContain('callStorageApi(\'reserveStorageUpload\'')
    expect(composable).toContain('callStorageApi(\'finalizeStorageUpload\'')
    expect(composable).toContain('kind: BRUSH_LIBRARY_KIND')
    expect(composable).toContain('slotKey: BRUSH_LIBRARY_SLOT_KEY')

    expect(composable).not.toContain('getBrushLibraryFile')
    expect(composable).not.toContain('reserveBrushLibraryUpload')
    expect(composable).not.toContain('finalizeBrushLibraryUpload')
  })

  it('keeps project sync on the same HTTP storage API boundary', () => {
    const composable = readRepoFile('site/app/composables/useYunlefunCloudFiles.ts')

    expect(composable).toContain('useStorageAccount()')
    expect(composable).toContain('callStorageApi(\'getStorageQuota\'')
    expect(composable).toContain('callStorageApi(\'listStorageFiles\'')
    expect(composable).toContain('callStorageApi(\'reserveStorageUpload\'')
    expect(composable).toContain('callStorageApi(\'finalizeStorageUpload\'')
    expect(composable).toContain('callStorageApi(\'deleteStorageFile\'')
    expect(composable).toContain('callStorageApi(\'renameStorageFile\'')
    expect(composable).toContain('kind: \'project\'')
  })

  it('documents app/kind policy on storage.yunle.fun instead of brush-specific backend actions', () => {
    const task = readRepoFile('docs/design/tasks/P10-01-brush-cloud-sync.md')

    expect(task).toContain('storage.yunle.fun')
    expect(task).toContain('kind: \'brush-library\'')
    expect(task).toContain('slotKey: \'default\'')
    expect(task).toContain('singletonBy')
    expect(task).toContain('不解析 `saier.brush-library.v1`')

    expect(task).not.toContain('getBrushLibraryFile')
    expect(task).not.toContain('reserveBrushLibraryUpload')
    expect(task).not.toContain('finalizeBrushLibraryUpload')
  })
})
