import { execFileSync } from 'node:child_process'
import { mkdtempSync, readFileSync, rmSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { join, resolve } from 'node:path'
import process from 'node:process'

const PUBLIC_PACKAGE_DIRS = [
  'packages/print',
  'packages/print-web',
  'packages/core',
  'packages/pixi',
  'packages/saier',
  'packages/vue',
]

const EXPECTED_LICENSE = 'MPL-2.0'

function collectExportTargets(value, out = new Set()) {
  if (typeof value === 'string') {
    out.add(value)
    return out
  }
  if (value && typeof value === 'object') {
    for (const entry of Object.values(value))
      collectExportTargets(entry, out)
  }
  return out
}

function normalizePackPath(specifier) {
  return specifier.replace(/^\.\//, '')
}

function matchesPackEntry(target, files) {
  const normalized = normalizePackPath(target)
  if (!normalized.includes('*'))
    return files.has(normalized)
  const [prefix, suffix] = normalized.split('*')
  for (const file of files) {
    if (file.startsWith(prefix) && file.endsWith(suffix))
      return true
  }
  return false
}

const tempRoot = mkdtempSync(join(tmpdir(), 'saier-pack-check-'))
const versions = new Map()
const errors = []

try {
  for (const relDir of PUBLIC_PACKAGE_DIRS) {
    const absDir = resolve(relDir)
    const sourceManifest = JSON.parse(readFileSync(join(absDir, 'package.json'), 'utf8'))
    const name = sourceManifest.name

    versions.set(name, sourceManifest.version)

    if (sourceManifest.license !== EXPECTED_LICENSE)
      errors.push(`${name}: expected license "${EXPECTED_LICENSE}", got "${sourceManifest.license}"`)

    const packOutDir = join(tempRoot, relDir.replaceAll('/', '__'))
    const packOutput = execFileSync(
      'pnpm',
      ['--dir', absDir, 'pack', '--pack-destination', packOutDir],
      {
        encoding: 'utf8',
        env: { ...process.env, CI: 'true' },
      },
    ).trim()

    const tgzPath = packOutput.split('\n').map(line => line.trim()).filter(Boolean).at(-1)
    if (!tgzPath || !tgzPath.endsWith('.tgz')) {
      errors.push(`${name}: failed to locate generated tarball from pnpm pack output`)
      continue
    }

    const tarEntries = execFileSync('tar', ['-tzf', tgzPath], { encoding: 'utf8' })
      .split('\n')
      .map(line => line.trim().replace(/^package\//, ''))
      .filter(Boolean)
    const fileSet = new Set(tarEntries)

    const packedPkgRaw = execFileSync('tar', ['-xOzf', tgzPath, 'package/package.json'], { encoding: 'utf8' })
    const packedPkg = JSON.parse(packedPkgRaw)

    for (const section of ['dependencies', 'peerDependencies', 'optionalDependencies']) {
      for (const [dep, range] of Object.entries(packedPkg[section] || {})) {
        if (typeof range === 'string' && (range.startsWith('workspace:') || range.startsWith('catalog:')))
          errors.push(`${name}: packed ${section}.${dep} leaked unresolved protocol "${range}"`)
      }
    }

    const targets = new Set()
    collectExportTargets(packedPkg.exports, targets)
    for (const field of ['main', 'module', 'types']) {
      if (typeof packedPkg[field] === 'string')
        targets.add(packedPkg[field])
    }

    for (const target of targets) {
      if (!matchesPackEntry(target, fileSet))
        errors.push(`${name}: export/entry target "${target}" is missing from packed tarball`)
    }

    if (!fileSet.has('LICENSE'))
      errors.push(`${name}: LICENSE file is missing from packed tarball`)

    console.log(`✔ ${name}@${packedPkg.version} (${fileSet.size} files verified)`)
  }

  const uniqueVersions = new Set(versions.values())
  if (uniqueVersions.size > 1) {
    const summary = [...versions.entries()].map(([name, ver]) => `${name}@${ver}`).join(', ')
    errors.push(`Public package versions are out of sync: ${summary}`)
  }
}
finally {
  rmSync(tempRoot, { recursive: true, force: true })
}

if (errors.length > 0) {
  console.error('\nPackage verification failed:')
  for (const err of errors)
    console.error(`  - ${err}`)
  process.exit(1)
}
