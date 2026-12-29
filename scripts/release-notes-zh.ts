const labels = {
  feature: '✨ 新功能',
  improvement: '⚡ 体验优化',
  fix: '🐛 问题修复',
} as const

type Category = keyof typeof labels

/** One reviewed or inferred Chinese release note before deduplication. */
export interface ReleaseChange {
  category: Category
  text: string
  priority: number
}

function categoryOf(text: string, type?: string): Category {
  if (/^(?:修复|修正|解决|纠正)/.test(text))
    return 'fix'
  if (/^(?:优化|改进|改善|调整|提升|提高|加快|加强|更新了|移除|退出专注模式|列表边缘)/.test(text))
    return 'improvement'
  if (/^(?:新增|添加|支持)/.test(text))
    return 'feature'
  return type === 'feat' ? 'feature' : type === 'fix' ? 'fix' : 'improvement'
}

/** Group the selected notes in a stable reading order, omitting empty sections. */
export function formatChanges(changes: ReleaseChange[]): string {
  const ranked = [...changes].sort((a, b) => a.priority - b.priority)
  const categories = Object.keys(labels) as Category[]
  // Reserve one line per category so a feature-heavy release still lists fixes.
  const selected = new Set<ReleaseChange>()
  for (const category of categories) {
    const first = ranked.find(item => item.category === category)
    if (first)
      selected.add(first)
  }
  for (const item of ranked) {
    if (selected.size >= 10)
      break
    selected.add(item)
  }

  const sections: string[] = []
  for (const category of categories) {
    const bullets = ranked.filter(item => selected.has(item) && item.category === category)
      .map(item => `- ${item.text}`)
    if (bullets.length)
      sections.push(`#### ${labels[category]}\n\n${bullets.join('\n')}`)
  }
  return sections.length ? `### 更新内容\n\n${sections.join('\n\n')}` : ''
}

type Rule = readonly [RegExp, string]

// Keep capability wording specific to features. A fix mentioning a tool
// does not introduce it.
const features: Rule[] = [
  [/\btimelapse video export\b/i, '可以将绘画过程导出为延时视频。'],
  [/\b3D reference\b/i, '绘画时可以对照 3D 模型。'],
  [/\b(?:customizable|customisable) workspaces?\b/i, '可以按自己的习惯调整工作区布局。'],
  [/\b(?:support tickets?|feedback tickets?)\b/i, '可以在应用内提交问题反馈。'],
  [/\bcatalog search\b/i, '可以搜索模板，快速找到想制作的款式。'],
  [/\bfamily variants\b/i, '同系列模板可以直接切换款式。'],
  [/\bdie[- ]cut (?:paper )?stickers?\b/i, '新增异形纸贴纸模板，可沿图案轮廓裁切。'],
  [/\bprint delivery formats?\b/i, '可以导出印厂用的 PDF，或把送印文件打包成 ZIP。'],
  [/\b3D turntable\b/i, '3D 样机可以自动旋转，方便从各个角度检查成品。'],
  [/\bshaker physics\b/i, '预览摇摇乐时，可以看到内部配件随晃动碰撞的效果。'],
  [/\b(?:Blender .*print mockup|print mockup.*Blender)\b/i, '可以用 Blender 渲染 3D 印刷样机，预览作品的实物效果。'],
  [/\bBlender\b.+\bLTS installer\b/i, '可以直接安装适合当前系统的 Blender 长期支持版。'],
  [/\bfocus mode\b.+\bexit\b/i, '退出专注模式更方便了，按 Tab 或 Esc 即可返回。'],
  [/\bscroll edge fade\b/i, '列表边缘的渐隐效果会提示还有内容可以滚动查看。'],
  [/\bAI(?:\/MCP)? (?:clients?|assistants?)\b/i, '可以在桌面端使用 AI 助手。'],
  [/\bapp icon\b/i, '更新了应用图标。'],
  [/\bprint templates?\b/i, '新增印刷模板，可以按成品尺寸开始设计。'],
  [/\bacrylic die-cut standee\b/i, '可以预览异形亚克力立牌的立体效果。'],
  [/\b(?:cloud artwork sync|sync artworks?)\b/i, '可以将作品同步到云端。'],
  [/\binvisible watermark\b/i, '可以为作品添加隐形水印。'],
  [/\bpressure[- ]sensitive watercolor\b/i, '画水彩时，可以通过下笔的轻重控制混色效果。'],
  [/\bkeyboard navigation\b/i, '可以用键盘在界面中导航。'],
  [/\bHiDPI input\b/i, '改进了高分辨率屏幕上的绘画输入。'],
  [/\bfont discovery\b/i, '改进了对本机已安装字体的识别。'],
  [/\bcrash-proof persistence\b/i, '加强了应用意外退出时对作品的保护。'],
  [/\b(?:brush publishing|publish brushes)\b/i, '可以在笔刷市场发布自己的笔刷。'],
  [/\b(?:dual brush|double brush)\b/i, '新增双重笔刷，可以叠加两种笔触效果。'],
  [/\b(?:on-canvas text editing|edit text on (?:the )?canvas)\b/i, '可以直接在画布上编辑文字。'],
  [/\b(?:dragging|drag) layers? .*groups?\b/i, '可以拖动图层移入或移出图层组。'],
  [/\b(?:single-instance launch|single-instance routing)\b/i, '再次打开应用时，会回到已打开的窗口。'],
  [/\b(?:brush )?stabili[sz]er\b/i, '新增笔画防抖功能，方便画出平滑的线条。'],
  [/\b(?:auto[- ]?save|automatic saving)\b/i, '支持自动保存作品。'],
  [/\bremote node clients?\b/i, '可以从桌面端连接远程绘画节点。'],
]

// Use a conservative topic summary for other English commits instead of
// copying commit subjects, hashes, or internal class names into a public feed.
const topics: Rule[] = [
  [/\b(?:template|catalog)s?\b/i, '模板'],
  [/\b(?:PSD|Photoshop)\b/i, 'PSD 文件'],
  [/\b(?:export|exports|exporting)\b/i, '文件导出'],
  [/\b(?:import|imports|importing)\b/i, '文件导入'],
  [/\b(?:save|saving|autosave|recovery)\b/i, '作品保存与恢复'],
  [/\b(?:sign[- ]?in|login)\b/i, '登录'],
  [/\b(?:sync|syncing|synchronization)\b/i, '同步'],
  [/\b(?:mockups?|previews?|rendering)\b/i, '画面预览'],
  [/\b(?:undo|redo)\b/i, '撤销与重做'],
  [/\b(?:brush(?:es)?|strokes?|watercolou?r|drawing|painting)\b/i, '笔刷绘制'],
  [/\b(?:tablet|stylus|pressure)\b/i, '压感笔输入'],
  [/\b(?:layer|layers)\b/i, '图层操作'],
  [/\b(?:canvas|zoom|pan|gestures?)\b/i, '画布操作'],
  [/\b(?:colour|color|palette|pigment)\b/i, '选色与调色'],
  [/\b(?:shortcuts?|hotkeys?)\b/i, '快捷键'],
  [/\b(?:sidebars?|panels?|dock|dialogs?|toolbars?|menus?)\b/i, '界面布局'],
  [/\b(?:settings|preferences)\b/i, '设置'],
  [/\b(?:plugins?|extensions?)\b/i, '插件'],
  [/\b(?:feedback|support tickets?)\b/i, '问题反馈'],
  [/\b(?:startup|launch|start-up)\b/i, '启动'],
  [/\b(?:package size|installer|installation)\b/i, '安装'],
]

function chineseLine(raw: string): string | undefined {
  const line = raw.replace(/\s+\(#\d+\)$/, '').trim()
  const han = line.match(/\p{Script=Han}/gu)?.length ?? 0
  if (line.length > 100 || han < 2 || han * 4 < line.length || /[<>\x60@#[\]_*|\\\p{C}]|:\/\//u.test(line))
    return
  return /[。！？]$/.test(line) ? line : `${line}。`
}

function fileOperation(text: string, type: string): string | undefined {
  const format = /\b(PNG|JPEG|JPG|WebP|TIFF|SVG|PSD|PDF|GIF|MP4|SAI2|ZIP)\b/i.exec(text)?.[1]
  const [verb] = text.match(/\b(?:import|export)(?:ing|s)?\b/gi) ?? []
  if (!format || !verb)
    return
  const operation = /^import/i.test(verb) ? '导入' : '导出'
  const label = /^webp$/i.test(format) ? 'WebP' : format.toUpperCase()
  if (type === 'fix') {
    const problem = /\bcrash/i.test(text) ? '可能闪退' : /\b(?:hang|freez)/i.test(text) ? '可能卡住' : '出现异常'
    return `修复了${operation} ${label} 文件时${problem}的问题。`
  }
  if (type === 'perf')
    return `提高了 ${label} 文件的${operation}速度。`
  if (type === 'feat' && /^(?:add|support|enable|implement)\b/i.test(text))
    return `支持${operation} ${label} 文件。`
}

/** Return user-visible notes in editorial order, with no raw English fallback. */
export function describeChange(message: string, product: 'studio' | 'merch', platform: 'macos' | 'windows'): ReleaseChange[] {
  const subject = message.split('\n', 1)[0].trim()
  const match = /^([a-z]+)(?:\(([^)]+)\))?!?:\s*(\S.*)$/i.exec(subject)
  const rawType = match?.[1].toLowerCase()
  const type = rawType === 'bug' ? 'fix' : rawType === 'feature' ? 'feat' : rawType
  const scope = match?.[2]?.toLowerCase() ?? ''
  // A verification clause describes what was tested, not another product change.
  const text = (match?.[3] ?? subject).replace(/(?:,\s*|\s+and\s+)(?:verify|validate|test|benchmark)\b.*$/i, '')
  const scopes = scope.split(',').map(s => s.trim())
  if (product === 'studio' && scopes.some(s => /^merch(?:-|$)/.test(s)) && !scopes.includes('studio'))
    return []
  if (product === 'merch' && scopes.includes('studio') && !scopes.some(s => /^merch(?:-|$)/.test(s)))
    return []
  const labels = `${scope} ${text}`
  const windows = /\b(?:windows|winui|win32)\b/i.test(labels) || /\bWARP\b/.test(labels)
  const mac = /\b(?:macos|apple|appkit)\b/i.test(labels)
  if (windows !== mac && windows !== (platform === 'windows'))
    return []

  const priority = type === 'feat' ? 1 : type === 'fix' ? 3 : 2
  const note = (text: string, rank = priority, category = categoryOf(text, type)): ReleaseChange => ({
    text,
    priority: rank,
    category,
  })

  // Explicit trailers let an author supply precise wording or suppress a change.
  const notes = [...message.matchAll(/^Release-Note:[ \t]*(\S.*)$/gim)]
  if (notes.length) {
    if (notes.some(([, raw]) => raw.trim().toLowerCase() === 'none'))
      return []
    return notes.flatMap(([, raw]) => {
      const override = /^\[(feat|feature|fix|bug|perf|improvement)\]\s*/i.exec(raw)
      const line = chineseLine(raw.slice(override?.[0].length ?? 0))
      const key = override?.[1].toLowerCase()
      const category = !key ? undefined : key.startsWith('feat') ? 'feature' : /^(?:fix|bug)$/.test(key) ? 'fix' : 'improvement'
      return line ? [note(line, 0, category)] : []
    })
  }
  if (scopes.every(s => /^(?:ci|test|tests|build|docs|deps|release|web|site|ios|ipad)$/.test(s))
    || /\b(?:compile errors?|clippy|smoke tests?|CI workflow|analyzer warnings?|test fixtures?|lint|unit tests?)\b/i.test(text)
    || /^(?:verify|validate|test|benchmark)\b/i.test(text)
    || /^(?:更新依赖|调整构建|修复编译|修复测试|修复构建|修复 CI)/i.test(text)) {
    return []
  }
  if (!type && /^(?:新增|支持|优化|改进|修复|解决|修正|移除)/.test(text)) {
    const line = chineseLine(text)
    return line ? [note(line)] : []
  }
  if (!type || !['feat', 'fix', 'perf', 'style'].includes(type))
    return []

  const chinese = chineseLine(text)
  if (chinese)
    return [note(chinese)]

  if (/\b(?:remove|disable|drop|retire|revert|deprecate)\b/i.test(text) && type === 'feat')
    return []
  if (type === 'feat') {
    const improves = /^(?:improve|refine|polish|optimi[sz]e|tune|speed up)\b/i.test(text)
    const items = features.filter(([pattern]) => pattern.test(text))
      .map(([, line]) => note(line))
      .filter(item => !improves || item.category !== 'feature')
    if (items.length)
      return items
  }
  const operation = fileOperation(text, type)
  if (operation)
    return [note(operation)]
  if (type === 'perf' && /\btimelapse previews?\b/i.test(text))
    return [note('加快了延时绘画预览，回看绘制过程时等待更短。')]
  if (type === 'perf' && /\blive gestures\b/i.test(text))
    return [note('拖动和缩放时，预览画面更新更流畅。')]
  if (type === 'fix' && /\b(?:startup crash|crash(?:es)? (?:on|at) (?:startup|launch))/i.test(text))
    return [note('修复了应用启动时可能闪退的问题。')]
  if (type === 'fix' && /\breopen one workspace\b/i.test(text))
    return [note('修复了重新打开应用时出现多个空白工作区的问题。')]
  if (type === 'fix' && /\blayer list\b.+\bflicker\b/i.test(text))
    return [note('修复了绘画时图层列表闪烁的问题。')]
  if (type === 'fix' && /\bshutdown race\b/i.test(text))
    return [note('修复了退出应用时可能发生的异常。')]
  if (type === 'fix' && /\bstartup error dialog\b/i.test(text))
    return [note('启动失败时会显示错误提示，方便排查原因。')]
  if (type === 'fix' && /\b(?:GPU readback|rendering)\b.+\b(?:deadlock|hang|freeze)\b/i.test(text))
    return [note('修复了渲染时画面可能卡住的问题。')]
  if (type === 'fix' && /\brestore canvas focus\b/i.test(text))
    return [note('下笔时会自动收起下拉菜单，焦点回到画布。')]
  if (type === 'fix' && /\bdragging layers? .*groups?\b/i.test(text))
    return [note('修复了图层无法拖入或移出图层组的问题。')]
  if (type === 'fix' && /\bpreserve the autosave target\b/i.test(text))
    return [note('修复了传输项目后自动保存位置可能改变的问题。')]
  if (type === 'fix' && /\bpreserve print templates\b/i.test(text))
    return [note('修复了部分安装包中印刷模板缺失的问题。')]

  const topic = topics.find(([pattern]) => pattern.test(text))?.[1]
  if (!topic)
    return []
  if (type === 'fix')
    return [note(`修复了${topic}相关的问题。`)]
  if (type === 'perf')
    return [note(`优化了${topic}的性能。`)]
  return [note(`改进了${topic}体验。`, 4)]
}
