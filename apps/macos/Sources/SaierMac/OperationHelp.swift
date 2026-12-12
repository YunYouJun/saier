import Foundation

struct OperationHelpTopic: Identifiable, Sendable {
    struct Copy: Encodable {
        let title: String
        let details: String
        let aliases: [String]
    }

    enum Menu {
        case view, file

        func title(isZh: Bool) -> String {
            switch self {
            case .view: L10n.pick(isZh, "视图", "View")
            case .file: L10n.pick(isZh, "文件", "File")
            }
        }
    }

    let id: String
    let menu: Menu
    let zh: Copy
    let en: Copy
    var execute: (@MainActor @Sendable (StudioModel) -> Bool)? = nil
    var actionLabel: (@MainActor @Sendable (StudioModel) -> String)? = nil

    func copy(isZh: Bool) -> Copy { isZh ? zh : en }
    func menuPath(isZh: Bool) -> String { "\(menu.title(isZh: isZh)) → \(copy(isZh: isZh).title)" }

    static let resetRotation = Self(
        id: "reset_rotation", menu: .view,
        zh: Copy(title: "重置旋转角度", details: "也可以点导航器里的 0°，或在画布上按默认快捷键 R。仅把视图角度归零。",
                 aliases: ["回正", "旋转归零", "画布转歪了", "角度复位", "重置画布旋转", "0°", "R"]),
        en: Copy(title: "Reset Rotation", details: "Click 0° in the Navigator or press the default key R on the canvas. This resets the view angle to zero.",
                 aliases: ["canvas is tilted", "canvas is crooked", "straighten canvas", "reset canvas rotation", "upright", "0°", "R"]),
        execute: { $0.resetRotation() }
    )

    static let fitToWindow = Self(
        id: "fit_to_window", menu: .view,
        zh: Copy(title: "适应窗口居中", details: "按 ⌘1 将整张画布缩放到窗口并居中，同时复位旋转和镜像预览。",
                 aliases: ["画布居中", "重置视图", "看全画布", "画布移出屏幕", "适合屏幕", "缩放到合适大小", "⌘1"]),
        en: Copy(title: "Fit to Window", details: "Press ⌘1 to fit and center the whole canvas and reset view rotation and mirroring.",
                 aliases: ["fit canvas", "center canvas", "reset view", "canvas is offscreen", "show whole canvas", "⌘1"]),
        execute: { $0.resetView() }
    )

    static let actualPixels = Self(
        id: "actual_pixels", menu: .view,
        zh: Copy(title: "实际像素 (100%)", details: "按 ⌘0 或点导航器里的 100%，按实际像素查看画布。",
                 aliases: ["原始大小", "原始比例", "实际大小", "百分百缩放", "100%", "⌘0"]),
        en: Copy(title: "Actual Pixels (100%)", details: "Press ⌘0 or click 100% in the Navigator to see the canvas at actual pixel size.",
                 aliases: ["actual size", "original size", "zoom to 100%", "100%", "⌘0"]),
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
        zh: Copy(title: "显示/隐藏参考网格", details: "用工具栏的网格按钮或 ⌘' 切换参考网格。",
                 aliases: ["显示网格", "隐藏网格", "去掉格子", "方格线", "参考线格子"]),
        en: Copy(title: "Toggle Grid", details: "Use the toolbar’s grid button or ⌘' to show or hide the reference grid.",
                 aliases: ["show grid", "hide grid", "turn off grid", "grid lines", "square guides"]),
        execute: { $0.toggleGrid() },
        actionLabel: { model in
            model.snapshot.showGrid ? L10n.pick(model.isZh, "隐藏网格", "Hide Grid") : L10n.pick(model.isZh, "显示网格", "Show Grid")
        }
    )

    static let exportPNG = Self(
        id: "export_png", menu: .file,
        zh: Copy(title: "导出 PNG…", details: "按 ⇧⌘E，然后选择 PNG 的名称和保存位置。",
                 aliases: ["保存为图片", "导出图片", "存成图片", "导出成品", "PNG"]),
        en: Copy(title: "Export PNG…", details: "Press ⇧⌘E, then choose a name and location for the PNG.",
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
        let query = normalize(question)
        guard !query.isEmpty else { return [] }
        let queryTerms = terms(query)

        return index.compactMap { entry -> (topic: Self, score: Int)? in
            let phraseScore = entry.phrases.map { phrase in
                if phrase == query { return 100 + min(phrase.count, 30) }
                let embedded = phrase.utf8.allSatisfy { $0 < 128 }
                    ? " \(query) ".contains(" \(phrase) ")
                    : query.contains(phrase)
                return phrase.count > 1 && embedded ? 60 + min(phrase.count, 30) : 0
            }.max() ?? 0
            let termScore = queryTerms.intersection(entry.terms).count * 4
            let score = phraseScore + termScore
            return score > 0 ? (entry.topic, score) : nil
        }
        .sorted { $0.score > $1.score }
        .prefix(4)
        .map(\.topic)
    }

    private struct IndexEntry {
        let topic: OperationHelpTopic
        let phrases: [String]
        let terms: Set<String>
    }

    private static let index = catalog.map { topic in
        let phrases = ([topic.zh.title, topic.en.title] + topic.zh.aliases + topic.en.aliases)
            .map(normalize).filter { !$0.isEmpty }
        return IndexEntry(topic: topic, phrases: phrases, terms: Set(phrases.flatMap { terms($0) }))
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
