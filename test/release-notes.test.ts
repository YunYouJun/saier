import { execFileSync } from 'node:child_process'
import { mkdirSync, mkdtempSync, rmSync, writeFileSync } from 'node:fs'
import { tmpdir } from 'node:os'
import { dirname, join, resolve } from 'node:path'
import process from 'node:process'
import { afterEach, describe, expect, it } from 'vitest'
import { composeReleaseBody, generateReleaseNotes } from '../scripts/generate-release-notes.ts'
import { describeChange } from '../scripts/release-notes-zh.ts'

const script = resolve(import.meta.dirname, '../scripts/generate-release-notes.ts')
const dirs: string[] = []
afterEach(() => {
  for (const dir of dirs.splice(0))
    rmSync(dir, { recursive: true, force: true })
})

function repository() {
  const cwd = mkdtempSync(join(tmpdir(), 'saier-notes-'))
  dirs.push(cwd)
  const git = (...args: string[]) => execFileSync('git', args, { cwd, encoding: 'utf8' }).trim()
  git('init', '-q', '-b', 'main')
  git('config', 'user.email', 'test@example.com')
  git('config', 'user.name', 'Test')
  git('config', 'commit.gpgsign', 'false')
  git('config', 'tag.gpgsign', 'false')
  let revision = 0
  const publishedTags: string[] = []
  function commit(message: string, ...paths: string[]) {
    for (const path of paths) {
      mkdirSync(dirname(join(cwd, path)), { recursive: true })
      writeFileSync(join(cwd, path), String(++revision))
    }
    git('add', '--', ...paths)
    git('commit', '-qm', message)
  }
  function publish(tag: string) {
    git('tag', '-a', tag, '-m', tag)
    publishedTags.push(tag)
  }
  const generate = (tag: string) => generateReleaseNotes({ cwd, tag, ref: 'HEAD', publishedTags })
  return { cwd, git, commit, publish, generate, publishedTags }
}

const mac = 'apps/merch-apple/Sources/App.swift'
const win = 'apps/merch-windows/MainWindow.cs'
const core = 'crates/saier-merch-core/src/lib.rs'
const studio = 'crates/saier-studio/src/controller.rs'

describe('chinese release wording', () => {
  it('translates file actions and suppresses ambiguous, internal or negated changes', () => {
    const describe = (message: string) => describeChange(message, 'studio', 'macos').map(item => item.text)
    expect(describe('feat(studio): add SVG import')).toEqual(['支持导入 SVG 文件。'])
    expect(describe('fix(studio): prevent a crash when exporting WebP')).toEqual(['修复了导出 WebP 文件时可能闪退的问题。'])
    expect(describe('perf(studio): speed up PNG exports')).toEqual(['提高了 PNG 文件的导出速度。'])
    expect(describe('修复旋转画布时的闪烁')).toEqual(['修复旋转画布时的闪烁。'])
    expect(describe('feat: brand native clients as 云绘 (Saier)')).toEqual([])
    expect(describe('feat(studio): remove automatic saving')).toEqual([])
    expect(describe('fix(studio): 修复编译时的导出错误')).toEqual([])
    expect(describe('feat(studio): add unknown feature')).toEqual([])
    expect(describe('feat(studio): 新增自定义工具\n\nRelease-Note: none')).toEqual([])
    expect(describe('修复编译脚本')).toEqual([])
    expect(describe('feat(studio): add auto-save\n\nRelease-Note: none\nRelease-Note: 自动保存。')).toEqual([])
    expect(describe('feat(studio): add something\n\nRelease-Note: 可以使用快捷键。\nRelease-Note: 也可随时关闭。'))
      .toEqual(['可以使用快捷键。', '也可随时关闭。'])
  })

  it('separates the actual change from checks and improvements to existing features', () => {
    const preview = describeChange('perf(studio): accelerate large-canvas timelapse previews and verify draft recovery', 'studio', 'macos')
    expect(preview).toMatchObject([{ category: 'improvement', text: expect.stringContaining('延时绘画预览') }])
    expect(preview[0]?.text).not.toContain('恢复')
    expect(describeChange('feat(studio): verify SVG export', 'studio', 'macos')).toEqual([])
    expect(describeChange('feat(studio): improve autosave on large canvases', 'studio', 'windows'))
      .toMatchObject([{ category: 'improvement' }])
    expect(describeChange('fix(studio): reopen one workspace and reuse untitled numbers', 'studio', 'macos'))
      .toMatchObject([{ category: 'fix', text: expect.stringContaining('空白工作区') }])
  })

  it('does not describe Windows software rendering fixes as macOS changes', () => {
    const subject = 'fix(merch-render): poll GPU readback in a bounded loop to prevent WARP deadlock'
    expect(describeChange(subject, 'merch', 'macos')).toEqual([])
    expect(describeChange(subject, 'merch', 'windows')[0]?.text).toContain('卡住')
    expect(describeChange('perf(gpu): improve preview of mesh warp', 'studio', 'macos')).not.toEqual([])
  })
})

// These integration tests spawn Git processes and build real commit graphs.
describe('desktop release history', { timeout: 30_000 }, () => {
  it('groups changes by user impact and honors explicit categories across mixed commits', () => {
    const { commit, generate } = repository()
    commit('feature(studio): add SVG import', studio)
    commit('bug(studio): 修复文字错位', studio)
    commit('feat(studio): 优化画笔预览', studio)
    commit('feat(studio): rework layers\n\nRelease-Note: [fix] 拖动图层后不再闪退。\nRelease-Note: [perf] 大画布缩放更流畅。', studio)
    expect(generate('studio-v1.0.0').markdown).toBe([
      '### 更新内容',
      '#### ✨ 新功能',
      '- 支持导入 SVG 文件。',
      '#### ⚡ 体验优化',
      '- 大画布缩放更流畅。\n- 优化画笔预览。',
      '#### 🐛 问题修复',
      '- 拖动图层后不再闪退。\n- 修复文字错位。',
    ].join('\n\n'))
  })

  it('uses the last published build per OS, skipping tag-only builds and deduplicating shared changes', () => {
    const { commit, publish, generate, git } = repository()
    commit('feat(merch): 添加最初的模板', core)
    publish('merch-windows-v0.1.1')
    commit('fix(merch): 修复图案偏移', core)
    publish('merch-macos-v0.1.1')
    commit('feat(merch): add catalog search, family variants, and die-cut paper stickers across Web/Apple/Windows', mac, win, core, studio)
    git('tag', 'merch-v0.2.0')
    commit('fix(merch-windows): 修复导出透明背景时出现黑边的问题', win)
    commit('feat(merch-apple): 支持触控板预览', mac)
    commit('feat(studio): 支持自定义画笔', studio)
    commit('feat(merch): 只改了网页版', 'apps/merch/src/App.vue')
    publish('merch-v0.2.1')

    const notes = generate('merch-v0.2.1')
    expect(notes.previous).toEqual({ windows: 'merch-windows-v0.1.1', macos: 'merch-macos-v0.1.1' })
    expect(notes.markdown).toMatch(/^### 更新内容\n\n#### ✨ 新功能\n\n- /)
    expect(notes.markdown.match(/搜索/g)).toHaveLength(1)
    expect(notes.markdown).toContain('贴纸')
    expect(notes.markdown).toMatch(/Windows.*图案偏移/)
    expect(notes.markdown).toMatch(/Windows.*黑边/)
    expect(notes.markdown).toMatch(/macOS.*触控板/)
    expect(notes.markdown).not.toMatch(/最初|画笔|网页|feat\(|catalog/)
    const single = generate('merch-macos-v0.2.1').markdown
    expect(single).toContain('触控板')
    expect(single).not.toMatch(/图案偏移|黑边|Windows/)
    expect(generate('studio-v0.1.0').markdown).toContain('自定义画笔')
    expect(generate('studio-v0.1.0').markdown).not.toContain('贴纸')
    expect(generate('merch-windows-v0.2.2').previous).toEqual({ windows: 'merch-v0.2.1' })
  })

  it('compares stable releases against stable history and previews against the preceding candidate', () => {
    const { commit, publish, generate } = repository()
    commit('feat(studio): 旧版功能', studio)
    publish('studio-v0.9.0')
    commit('feat(studio): improve focus mode exit discoverability and auto-dim peek UX', studio)
    publish('studio-v0.10.0-rc.1')
    commit('feat(studio): add Blender 3D print mockup plugin and per-platform latest LTS installer', studio)
    publish('merch-v0.9.8')
    publish('v0.9.9')
    const stable = generate('studio-v0.10.0+build-9')
    expect(stable.markdown).toContain('退出专注模式')
    expect(stable.markdown).toContain('Blender')
    expect(stable.markdown).not.toMatch(/旧版|LTS|mockup|installer/)
    expect(generate('studio-v0.10.0-rc.2').markdown).not.toContain('专注模式')
  })

  it('ignores unrelated branches but recognizes the same shipped tree after a history rewrite', () => {
    const { commit, publish, generate, git } = repository()
    commit('feat(studio): 旧版功能', studio)
    publish('studio-v1.0.0')
    git('commit', '--amend', '-qm', 'feat(studio): 旧版功能修改提交说明')
    git('switch', '-qc', 'other')
    commit('feat(studio): 仅在其他分支', studio)
    publish('studio-v1.2.0')
    git('switch', '-q', 'main')
    commit('feat(studio): 新版功能', studio)
    const result = generate('studio-v1.3.0')
    expect(result.markdown).toBe('### 更新内容\n\n#### ✨ 新功能\n\n- 新版功能。')
  })

  it('keeps reviewed Chinese notes, handles reverts, and leaves internal-only releases without invented claims', () => {
    const { commit, generate, git } = repository()
    commit('ci: 修改打包配置', studio)
    commit('fix(windows): resolve C# compile errors in export handlers', 'apps/windows/Editor.cs')
    commit('feat(studio): 修改测试样例', 'crates/saier-studio/tests/editor.rs')
    commit('feat(studio): 文档更新', 'apps/macos/README.md')
    commit('feat(studio): 新增试验工具\n\nRelease-Note: none', studio)
    commit('feat(studio): 暂时新增水彩工具', studio)
    git('revert', '--no-edit', 'HEAD')
    expect(generate('studio-v1.0.0').markdown).toBe('')
    commit('feat(studio): new feature\n\nRelease-Note: 可以用方向键调整选区位置。', studio)
    commit('fix(studio): 修复显示错误 (#45)', studio)
    commit('fix(studio): 修复显示错误', studio)
    commit('feat(studio): 新增内容 <script> @someone https://example.org', studio)
    expect(generate('studio-v1.0.0').markdown).toBe('### 更新内容\n\n#### ✨ 新功能\n\n- 可以用方向键调整选区位置。\n\n#### 🐛 问题修复\n\n- 修复显示错误。')
  })

  it('supports a read-only local CLI preview and stops at the selected tag even if HEAD moves', () => {
    const { cwd, commit, publish, generate, git } = repository()
    commit('feat(merch): 支持多张图片排版', core)
    publish('merch-v1.0.0')
    commit('feat(merch): 以后再发的功能', core)
    writeFileSync(join(cwd, 'tags.txt'), 'merch-v1.0.0\n')
    const before = git('status', '--porcelain')
    const text = execFileSync(process.execPath, [script, '--tag', 'merch-v1.0.0', '--published-tags', 'tags.txt'], { cwd, encoding: 'utf8' })
    expect(text.trim()).toBe('### 更新内容\n\n#### ✨ 新功能\n\n- 支持多张图片排版。')
    expect(git('status', '--porcelain')).toBe(before)
    expect(() => generate('v1.0.0')).toThrow()
    expect(() => generate('studio-v1.2.3\nbad')).toThrow()
  })

  it('limits the public feed to ten bullets and keeps reviewed wording first', () => {
    const { commit, generate } = repository()
    commit('feat(studio): support selection nudging\n\nRelease-Note: 可以用方向键微调选区。', studio)
    commit('fix(studio): prevent startup crashes', studio)
    commit('feat(studio): add keyboard navigation, app icon, HiDPI input, font discovery, remote node clients and automatic saving', studio)
    commit('feat(studio): add invisible watermark, dual brush, brush stabilizer, print templates and on-canvas text editing', studio)
    const { markdown } = generate('studio-v1.0.0')
    expect(markdown.match(/^- /gm)).toHaveLength(10)
    expect(markdown).toContain('#### 🐛 问题修复\n\n- 修复了应用启动时可能闪退的问题。')
    expect(markdown).toContain('#### ⚡ 体验优化')
    expect(markdown.split('\n')[4]).toBe('- 可以用方向键微调选区。')
  })
})

describe('gitHub release body', () => {
  const changes = '### 更新内容\n\n#### ✨ 新功能\n\n- 支持拖动图层。'
  const downloads = '### Saier Studio Desktop & CLI Downloads\n\n- **Windows (x86_64)**: setup.exe\n\n### First-Launch Notes\n\n- 安装说明'
  it('puts changes before downloads, refreshes only managed blocks and preserves manual content on retry', () => {
    const first = composeReleaseBody(changes, downloads, '手写说明')
    expect(first.indexOf('### 更新内容')).toBeLessThan(first.indexOf('### Saier'))
    expect(composeReleaseBody(changes, downloads, first)).toBe(first)
    const next = composeReleaseBody(changes.replace('拖动', '合并'), downloads.replace('setup.exe', 'new.exe'), first)
    expect(next.match(/更新内容/g)).toHaveLength(1)
    expect(next).toContain('手写说明')
    expect(next).toContain('合并图层')
    expect(next).not.toMatch(/拖动|setup\.exe/)
    expect(next).toContain('First-Launch Notes')
    expect(composeReleaseBody('', downloads)).not.toContain('更新内容')
  })

  it('respects an existing hand-written section and upgrades the old installation template once', () => {
    const result = composeReleaseBody(changes, downloads, `### 更新内容\n\n#### ✨ 新功能\n\n- 手工校对的说明。\n\n${downloads}`)
    expect(result).toContain('手工校对的说明')
    expect(result).not.toContain('拖动图层')
    expect(result.match(/First-Launch Notes/g)).toHaveLength(1)
  })
})
