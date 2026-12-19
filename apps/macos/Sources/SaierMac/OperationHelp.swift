import Foundation

struct OperationHelpTopic: Identifiable, Sendable {
    struct Copy: Encodable {
        let title: String
        let details: String
        let aliases: [String]
    }

    enum Menu {
        case view, file, tools, native

        func title(isZh: Bool) -> String {
            switch self {
            case .native: ""
            case .view: L10n.pick(isZh, "视图", "View")
            case .tools: L10n.pick(isZh, "工具与协同", "Tools & Studio")
            case .file: L10n.pick(isZh, "文件", "File")
            }
        }
    }

    let id: String
    let menu: Menu
    let zh: Copy
    let en: Copy
    var command: OperationMenu?
    var shortcut = ""
    var execute: (@MainActor @Sendable (StudioModel) -> Bool)? = nil
    var actionLabel: (@MainActor @Sendable (StudioModel) -> String)? = nil

    var canRun: Bool {
        command?.enabled ?? (execute != nil)
    }

    func copy(isZh: Bool) -> Copy { isZh ? zh : en }
    func menuPath(isZh: Bool) -> String {
        if let command { return command.path.joined(separator: " → ") }
        return "\(menu.title(isZh: isZh)) → \(copy(isZh: isZh).title)"
    }

    static let resetRotation = Self(
        id: "reset_rotation", menu: .view,
        zh: Copy(title: "重置旋转角度", details: "也可以点导航器里的 0°，或在画布上按默认快捷键 R。仅把视图角度归零。",
                 aliases: ["回正", "摆正", "转正", "斜了", "歪了", "扶正", "旋转归零", "画布转歪了", "角度复位", "重置画布旋转", "0°", "R"]),
        en: Copy(title: "Reset Rotation", details: "Click 0° in the Navigator or press the default key R on the canvas. This resets the view angle to zero.",
                 aliases: ["canvas is tilted", "canvas is crooked", "straighten canvas", "reset canvas rotation", "upright", "0°", "R"]),
        execute: { $0.resetRotation() }
    )

    static let fitToWindow = Self(
        id: "fit_to_window", menu: .view,
        zh: Copy(title: "适应窗口居中", details: "将整张画布缩放到窗口并居中，同时复位旋转和镜像预览。",
                 aliases: ["画布居中", "重置视图", "看全画布", "画布移出屏幕", "适合屏幕", "缩放到合适大小", "居中"]),
        en: Copy(title: "Fit to Window", details: "Fit and center the whole canvas and reset view rotation and mirroring.",
                 aliases: ["fit canvas", "center canvas", "reset view", "canvas is offscreen", "show whole canvas"]),
        execute: { $0.resetView() }
    )

    static let actualPixels = Self(
        id: "actual_pixels", menu: .view,
        zh: Copy(title: "实际像素 (100%)", details: "点导航器里的 100%，按实际像素查看画布。",
                 aliases: ["原始大小", "原始比例", "实际大小", "百分百缩放", "100%"]),
        en: Copy(title: "Actual Pixels (100%)", details: "Click 100% in the Navigator to see the canvas at actual pixel size.",
                 aliases: ["actual size", "original size", "zoom to 100%", "100%"]),
        execute: { $0.zoomActualPixels() }
    )

    static let mirror = Self(
        id: "mirror_view", menu: .view,
        zh: Copy(title: "水平镜像预览", details: "切换左右镜像预览。默认快捷键是 H，再按一次可以恢复原来的方向。",
                 aliases: ["左右反了", "字反了", "左右翻转预览", "取消镜像", "镜像画布", "H"]),
        en: Copy(title: "Flip View Horizontal", details: "Toggle the mirrored preview. The default shortcut is H. Press it again to restore the previous orientation.",
                 aliases: ["mirror canvas", "canvas is backwards", "unmirror", "mirrored view", "flip preview", "H"]),
        execute: { $0.toggleFlipHorizontal() },
        actionLabel: { model in
            model.snapshot.flipH ? L10n.pick(model.isZh, "关闭镜像", "Turn Off Mirroring") : L10n.pick(model.isZh, "开启镜像", "Turn On Mirroring")
        }
    )

    static let grid = Self(
        id: "toggle_grid", menu: .view,
        zh: Copy(title: "显示/隐藏参考网格", details: "用工具栏的网格按钮切换参考网格。",
                 aliases: ["显示网格", "隐藏网格", "去掉格子", "方格线", "参考线格子"]),
        en: Copy(title: "Toggle Grid", details: "Use the toolbar’s grid button to show or hide the reference grid.",
                 aliases: ["show grid", "hide grid", "turn off grid", "grid lines", "square guides"]),
        execute: { $0.toggleGrid() },
        actionLabel: { model in
            model.snapshot.showGrid ? L10n.pick(model.isZh, "隐藏网格", "Hide Grid") : L10n.pick(model.isZh, "显示网格", "Show Grid")
        }
    )

    static let exportPNG = Self(
        id: "export_png", menu: .file,
        zh: Copy(title: "导出 PNG…", details: "选择 PNG 的名称和保存位置。",
                 aliases: ["保存为图片", "导出图片", "存成图片", "导出成品", "PNG"]),
        en: Copy(title: "Export PNG…", details: "Choose a name and location for the PNG.",
                 aliases: ["save as an image", "export picture", "download image", "PNG"])
    )

    static let exportPSD = Self(
        id: "export_psd", menu: .file,
        zh: Copy(title: "导出 PSD…", details: "选择名称和保存位置，即可导出供 Photoshop 等应用继续编辑的带图层文件。",
                 aliases: ["导出带图层", "保存图层文件", "导出到 Photoshop", "PSD"]),
        en: Copy(title: "Export PSD…", details: "Choose a name and location to export a layered file for Photoshop and other editors.",
                 aliases: ["keep layers when exporting", "layered export", "export to Photoshop", "PSD"])
    )

    static let importImage = Self(
        id: "import_image_as_layer", menu: .file,
        zh: Copy(title: "导入图片为图层…", details: "在当前画布选择一张图片，云绘会把它放进一个新图层。",
                 aliases: ["插入图片", "加一张图进来", "图片新图层", "导入图像"]),
        en: Copy(title: "Import Image as Layer…", details: "Choose an image to add it as a new layer in the current canvas.",
                 aliases: ["insert picture", "add image to canvas", "place image", "import photo"])
    )

    static let catalog: [Self] = [
        resetRotation, fitToWindow, actualPixels, mirror, grid, exportPNG, exportPSD, importImage,
    ]

    static func search(_ question: String) -> [Self] {
        OperationIndex.standard.search(question)
    }
}

struct OperationIndex: Sendable {
    typealias Topic = OperationHelpTopic
    static let standard = OperationIndex(commands: [], shortcuts: [:])
    private let entries: [IndexEntry]

    private static let toolAliases: [String: [String]] = [
        "eyedropper": ["取色", "吸色", "pick color", "colour picker"],
        "eraser": ["橡皮擦", "擦掉", "rubber"],
        "flood_fill": ["填充", "倒色", "paint bucket"],
        "select_lasso": ["圈选", "自由选区"],
        "pen": ["画笔", "勾线", "brush"],
    ]

    private static let menuAliases: [String: [String]] = [
        "新建栅格图层": ["新建图层", "加一层", "new layer"],
        "向下合并图层": ["合并图层", "merge down"],
        "撤销": ["撤回", "上一步", "undo"],
        "锁定透明像素": ["锁透明", "透明度锁定", "lock alpha"],
        "New Raster Layer": ["new layer", "新建图层"],
        "Merge Down": ["合并图层", "merge layers"],
        "Undo": ["撤回", "撤销"],
        "Lock Alpha": ["锁透明", "锁定透明像素"],
    ]

    init(commands: [OperationMenu], shortcuts: [String: String]) {
        var topics = Topic.catalog
        for tool in ToolDescriptor.railTools {
            let zh = Topic.Copy(title: tool.nameZh, details: "", aliases: Self.toolAliases[tool.id] ?? [])
            let en = Topic.Copy(title: tool.nameEn, details: "", aliases: [])
            topics.append(Topic(id: "tool." + tool.id, menu: .tools, zh: zh, en: en,
                                shortcut: shortcuts[tool.id] ?? tool.shortcut,
                                execute: { $0.selectTool(tool.id) }))
        }
        for command in commands {
            guard let title = command.path.last else { continue }
            if let i = Topic.catalog.firstIndex(where: { $0.zh.title == title || $0.en.title == title }) {
                topics[i].command = command
                topics[i].shortcut = command.shortcut
                continue
            }
            let copy = Topic.Copy(title: title, details: "", aliases: Self.menuAliases[title] ?? [])
            topics.append(Topic(id: command.id,
                                menu: .native, zh: copy, en: copy, command: command, shortcut: command.shortcut))
        }
        entries = topics.map(IndexEntry.init)
    }

    private struct IndexEntry: Sendable {
        let topic: Topic
        let phrases: Set<String>
        let terms: Set<String>
        let context: String
        let shortcut: String

        init(_ topic: Topic) {
            self.topic = topic
            shortcut = shortcutKey(topic.shortcut)
            phrases = Set(([topic.zh.title, topic.en.title] + topic.zh.aliases + topic.en.aliases)
                .map(normalize).filter { !$0.isEmpty })
            terms = Set(phrases.flatMap { OperationIndex.terms($0) })
            context = normalize(topic.command?.path.dropLast().joined(separator: " ") ?? "")
        }
    }

    private static func shortcutKey(_ text: String) -> String {
        var key = text.lowercased().filter { !$0.isWhitespace }
        for (name, symbol) in [("command", "⌘"), ("cmd", "⌘"), ("shift", "⇧"), ("option", "⌥"), ("alt", "⌥"), ("ctrl", "⌃")] {
            key = key.replacingOccurrences(of: name + "+", with: symbol)
        }
        let modifiers = "⌃⌥⇧⌘"
        return String(modifiers.filter { key.contains($0) }) + key.filter { !modifiers.contains($0) }
    }

    static func requestsGridDrawing(_ question: String) -> Bool {
        let text = question.lowercased()
        return (text.contains("网格") || text.contains("grid"))
            && ["画进", "画到", "写入", "绘制", "图层", "layer", "bake", "draw grid"].contains(where: text.contains)
    }

    func recent(_ ids: [String]) -> [Topic] {
        let available = ids.compactMap { id in
            entries.first { ($0.topic.execute == nil ? $0.topic.command?.id : $0.topic.id) == id && $0.topic.canRun }?.topic
        }
        return Array(available.prefix(4))
    }

    func search(_ question: String, suggestions: [Topic] = []) -> [Topic] {
        let text = String(question.prefix(500)).lowercased()
        if text.isEmpty { return entries.prefix(4).map(\.topic) }
        let key = Self.shortcutKey(text)
        let exact = entries.filter { !key.isEmpty && $0.shortcut == key }
        if !exact.isEmpty { return exact.map(\.topic) }
        if key.count == 1 && key.first?.isASCII == true {
            return entries.filter { $0.phrases.contains(key) }.map(\.topic)
        }
        if key.contains(where: { "⌃⌥⇧⌘".contains($0) }) { return [] }

        let clauses = text.replacingOccurrences(of: #"(不是要|不要|别|只想|只要|不改变|保持|without |do not |don't )"#,
                                               with: "，$1", options: .regularExpression)
            .split(whereSeparator: { "，,。；;".contains($0) })
        let positive = clauses.filter { clause in
            !["不是要", "不要", "别", "不改变", "保持", "without ", "do not ", "don't "].contains { clause.trimmingCharacters(in: .whitespaces).hasPrefix($0) }
        }
        let query = Self.normalize(positive.joined(separator: " "))
        guard !query.isEmpty else { return [] }
        if Self.requestsGridDrawing(text) { return [] }
        let queryTerms = Self.terms(query)
        let constrained = clauses.count != positive.count
        let preserveView = constrained && ["缩放", "位置", "放大", "居中", "zoom", "position", "center"].contains(where: text.contains)
        let ranked = entries.compactMap { entry -> (topic: Topic, score: Int)? in
            let topic = entry.topic
            if preserveView && topic.id == "fit_to_window" { return nil }
            var score = 0
            for phrase in entry.phrases {
                if phrase == query {
                    score = 200
                    break
                }
                guard phrase.count > 1 else { continue }
                let embedded = phrase.allSatisfy(\.isASCII) ? " \(query) ".contains(" \(phrase) ") : query.contains(phrase)
                if embedded { score = max(score, 80 + phrase.count) }
                if phrase.contains(query) { score = max(score, 50) }
                if query.count >= 5, query.count <= 40, abs(query.count - phrase.count) <= 1,
                   query.difference(from: phrase).count <= 2 {
                    score = max(score, 40)
                }
            }
            score += min(30, queryTerms.intersection(entry.terms).count * 5)
            if !constrained, let rank = suggestions.firstIndex(where: { $0.id == topic.id }) {
                score += 130 - rank
            }
            if entry.context.contains(query) { score += 3 }
            if !entry.context.isEmpty, query.contains(entry.context), score > 0 { score += 10 }
            return score > 0 ? (topic, score) : nil
        }.sorted { $0.score > $1.score }
        let threshold = min(40, ranked.first?.score ?? 0)
        return ranked.prefix { $0.score >= threshold }.map(\.topic)
    }

    private static func normalize(_ text: String) -> String {
        text.folding(options: [.caseInsensitive, .diacriticInsensitive, .widthInsensitive], locale: Locale(identifier: "en_US_POSIX"))
            .split { !($0.isLetter || $0.isNumber || "⌘°%".contains($0)) }
            .joined(separator: " ")
    }

    private static func terms(_ text: String) -> Set<String> {
        let words = text.split { !$0.isASCII || $0.isWhitespace }
            .filter { $0.count >= 3 }.map(String.init)
        let ideographs = text.split { !$0.unicodeScalars.contains { $0.properties.isIdeographic } }
        let pairs = ideographs.flatMap { zip($0, $0.dropFirst()).map { String([$0.0, $0.1]) } }
        return Set(words + pairs).subtracting([
            "画布", "视图", "重置", "显示", "隐藏", "怎么", "如何", "图层", "保存", "导出", "导入", "图片",
            "the", "how", "can", "please", "canvas", "view", "reset", "show", "hide", "layer", "layers", "export", "save", "image", "picture",
        ])
    }
}

enum RecentOperations {
    private static let key = "saier.operationAssistant.recent.v1"

    static func read(from defaults: UserDefaults = .standard) -> [String] {
        defaults.stringArray(forKey: key) ?? []
    }

    static func record(_ id: String, in defaults: UserDefaults = .standard) {
        let previous = read(from: defaults).filter { $0 != id }
        defaults.set([id] + previous.prefix(9), forKey: key)
    }
}

extension Array where Element == OperationHelpTopic {
    func selection(from id: String?, moving offset: Int = 0) -> Element? {
        let available = filter(\.canRun)
        guard !available.isEmpty else { return nil }
        let current = available.firstIndex { $0.id == id } ?? 0
        return available[(current + offset + available.count) % available.count]
    }
}
