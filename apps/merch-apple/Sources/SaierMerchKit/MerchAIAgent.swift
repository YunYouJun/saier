import Foundation
import Security

/// Typed action emitted by the local offline planner for immediate execution via `MerchEngineBridge`.
public enum MerchAIAction: Sendable, Equatable {
    case selectTemplate(id: String, label: String)
    case setViewMode(MerchViewMode)
    case setFinish(MerchFinish)
    case setFoil(MerchFoil)
    case setYaw(Double)
    case setGloss(Double)
    case setShadow(Bool)
    case setRing(Bool)
    case resetStyling
    case fitArtwork(mode: String, label: String)
    case setScale(Double)
    case scaleBy(Double)
    case setRotation(Double)
    case setSpecField(key: String, doubleValue: Double, label: String)
    case setTransparentBackground(Bool)
    case setDieCut(Bool)
    case setSoftProof(Bool)
    case toggleGuide(role: String, label: String)
    case setPosterScene(MerchPosterScene)
    case setPosterPalette(MerchPalette)
    case setPosterShape(MerchPosterShape)
    case setPosterTitle(String)
    case setPosterAuthor(String)
    case setCompare(ref: MerchCompareReference, angle: MerchCompareAngle?)
    case setCompareTilt(Double)
    case setThickness(Double)
    case resetThickness
    case setMotionAction(MerchMotionAction)
    case setMotionCutout(Bool)
    case setMotionPlaying(Bool)
    case resetMotion
    case setFeedback(Bool)
    case setTheme(MerchTheme)
    case undo
    case redo
    case openPreflight
    case exportFile(kind: String, label: String)
}

/// Receipt recorded after executing an AI operation batch.
public struct MerchAIExecutionRecord: Identifiable, Sendable, Equatable {
    public let id = UUID()
    public let timestamp = Date()
    public let prompt: String
    public let summary: String
    public let steps: [String]
    public let undoStepsCount: Int
    public let preflightSummary: String?
    public let usedCloudLLM: Bool
}

/// Keychain storage for optional OpenAI-compatible / DeepSeek credentials.
public enum MerchAIKeychain {
    private static let service = "fun.yunle.saier.merch.ai"
    public static let defaultBaseURL = "https://api.deepseek.com/chat/completions"
    public static let defaultModel = "deepseek-chat"

    private static func query(account: String) -> [String: Any] {
        [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
        ]
    }

    public static func read(account: String) -> String? {
        var q = query(account: account)
        q[kSecReturnData as String] = true
        q[kSecMatchLimit as String] = kSecMatchLimitOne
        var value: CFTypeRef?
        guard SecItemCopyMatching(q as CFDictionary, &value) == errSecSuccess,
              let data = value as? Data
        else { return nil }
        return String(data: data, encoding: .utf8)
    }

    @discardableResult
    public static func save(account: String, value: String) -> Bool {
        let trimmed = value.trimmingCharacters(in: .whitespacesAndNewlines)
        if trimmed.isEmpty {
            return remove(account: account)
        }
        let attrs: [String: Any] = [kSecValueData as String: Data(trimmed.utf8)]
        let q = query(account: account)
        let status = SecItemUpdate(q as CFDictionary, attrs as CFDictionary)
        if status == errSecSuccess { return true }
        guard status == errSecItemNotFound else { return false }
        var insert = q
        insert[kSecValueData as String] = Data(trimmed.utf8)
        return SecItemAdd(insert as CFDictionary, nil) == errSecSuccess
    }

    @discardableResult
    public static func remove(account: String) -> Bool {
        let status = SecItemDelete(query(account: account) as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }
}

/// Hybrid AI operations engine: instant offline Chinese/English intent planner +
/// optional cloud OpenAI-compatible / DeepSeek command planner.
public enum MerchAIAgent {
    public struct QuickPrompt: Identifiable, Sendable {
        public let id: String
        public let title: String
        public let prompt: String
        public let symbol: String

        public init(id: String, title: String, prompt: String, symbol: String) {
            self.id = id
            self.title = title
            self.prompt = prompt
            self.symbol = symbol
        }
    }

    public static let quickPrompts: [QuickPrompt] = [
        .init(id: "standee3d", title: "15cm 镭射立牌 + 3D", prompt: "换成15cm立牌，开启镭射烫金，切到3D样机", symbol: "cube"),
        .init(id: "heartbadge", title: "心形磨砂烫金吧唧", prompt: "换成心形吧唧，磨砂表面，烫金，切到实物预览", symbol: "heart"),
        .init(id: "booth", title: "一键同人摊位图", prompt: "一键配好同人摊位图", symbol: "sparkles.rectangle.stack"),
        .init(id: "compare", title: "硬币对比尺寸", prompt: "切到尺寸对比，使用新版硬币", symbol: "ruler"),
        .init(id: "preflight", title: "诊断印前问题", prompt: "检查印前问题", symbol: "checkmark.shield"),
        .init(id: "motion", title: "撕贴纸动态试玩", prompt: "切到动态试玩，撕贴纸，播放", symbol: "play.circle"),
    ]

    public static let allowedCommands: Set<String> = [
        "select_template",
        "set_view_mode",
        "set_transform",
        "fit_artwork",
        "set_styling",
        "reset_styling",
        "set_poster",
        "set_motion",
        "set_motion_playing",
        "reset_motion",
        "set_compare",
        "set_compare_tilt",
        "set_thickness",
        "reset_thickness",
        "set_theme",
        "set_soft_proof",
        "set_die_cut",
        "toggle_guide",
        "update_spec",
        "reset_spec",
        "undo",
        "redo",
    ]

    // MARK: - Local Offline Planner

    public static func planLocally(
        prompt: String,
        state: MerchStateSnapshot,
        templates: [MerchTemplatePreset]
    ) -> [MerchAIAction] {
        let trimmed = prompt.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return [] }

        var actions: [MerchAIAction] = []
        let lowered = trimmed.lowercased()

        // High-level macro workflows
        if lowered.contains("一键") && (lowered.contains("摊位") || lowered.contains("海报") || lowered.contains("宣传")) {
            actions.append(.setPosterScene(.bag))
            actions.append(.setPosterPalette(lowered.contains("蓝") || lowered.contains("sky") ? .sky : (lowered.contains("燕麦") ? .oat : .sakura)))
            actions.append(.setPosterShape(.portrait))
            if state.poster.title.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                actions.append(.setPosterTitle("小云的晴天"))
            }
            actions.append(.setViewMode(.booth))
        }

        // Split compound clauses preserving order.
        let clauses = splitClauses(trimmed)
        for clause in clauses {
            let c = clause.trimmingCharacters(in: .whitespacesAndNewlines)
            if c.isEmpty { continue }
            let lc = c.lowercased()

            // Explicit title / author assignments first so quoted strings don't trigger unrelated keywords.
            if let title = extractNamedValue(from: c, prefixes: ["标题改成", "标题设为", "标题改为", "标题叫", "标题是", "标题:", "标题："]) {
                actions.append(.setPosterTitle(title))
                continue
            }
            if let author = extractNamedValue(from: c, prefixes: ["署名改成", "署名设为", "作者改成", "作者设为", "署名:", "署名：", "作者:", "作者："]) {
                actions.append(.setPosterAuthor(author))
                continue
            }

            // Template matching
            if let tpl = matchTemplate(clause: lc, templates: templates) {
                actions.append(.selectTemplate(id: tpl.id, label: tpl.spec.name_zh))
            }

            // View mode matching
            if lc.contains("3d") || lc.contains("样机") || lc.contains("立体") || lc.contains("mockup") {
                actions.append(.setViewMode(.mockup3d))
            } else if lc.contains("实物") || lc.contains("预览") && !lc.contains("打印") || lc.contains("showcase") {
                actions.append(.setViewMode(.showcase))
            } else if lc.contains("摊位") || lc.contains("海报") || lc.contains("展示图") || lc.contains("booth") {
                actions.append(.setViewMode(.booth))
            } else if lc.contains("对比") || lc.contains("比大小") || lc.contains("compare") {
                actions.append(.setViewMode(.compare))
            } else if lc.contains("动态") || lc.contains("试玩") || lc.contains("动效") || lc.contains("motion") {
                actions.append(.setViewMode(.motion))
            } else if lc.contains("平面") || lc.contains("flat") {
                actions.append(.setViewMode(.flat))
            }

            // Finish & foil
            if lc.contains("镭射") || lc.contains("全息") || lc.contains("holo") {
                actions.append(.setFinish(.holo))
            } else if lc.contains("磨砂") || lc.contains("哑光") || lc.contains("matte") {
                actions.append(.setFinish(.matte))
            } else if lc.contains("光面") || lc.contains("亮面") || lc.contains("gloss") && !lc.contains("高光") {
                actions.append(.setFinish(.gloss))
            }

            if lc.contains("取消烫印") || lc.contains("不要烫印") || lc.contains("无烫印") || lc.contains("移除烫印") {
                actions.append(.setFoil(.none))
            } else if lc.contains("玫瑰金") || lc.contains("rose") {
                actions.append(.setFoil(.rose))
            } else if lc.contains("烫银") || lc.contains("银箔") || lc.contains("silver") {
                actions.append(.setFoil(.silver))
            } else if lc.contains("烫金") || lc.contains("金箔") || lc.contains("gold") {
                actions.append(.setFoil(.gold))
            }

            if lc.contains("重置工艺") {
                actions.append(.resetStyling)
            }
            if lc.contains("关闭阴影") || lc.contains("无阴影") {
                actions.append(.setShadow(false))
            } else if lc.contains("开启阴影") || lc.contains("打开阴影") {
                actions.append(.setShadow(true))
            }
            if lc.contains("关闭扣环") || lc.contains("无扣环") || lc.contains("去掉扣环") {
                actions.append(.setRing(false))
            } else if lc.contains("开启扣环") || lc.contains("打开扣环") || lc.contains("加扣环") {
                actions.append(.setRing(true))
            }

            if lc.contains("关闭软打样") || lc.contains("取消软打样") {
                actions.append(.setSoftProof(false))
            } else if lc.contains("软打样") || lc.contains("cmyk") {
                actions.append(.setSoftProof(true))
            }

            if let yaw = extractNumber(in: lc, pattern: #"(?:光线|光照|光影|yaw)\D{0,4}(-?\d+(?:\.\d+)?)"#) {
                actions.append(.setYaw(max(-45, min(45, yaw))))
            }
            if let gloss = extractNumber(in: lc, pattern: #"(?:高光|光泽)\D{0,4}(\d+(?:\.\d+)?)"#) {
                actions.append(.setGloss(max(0, min(100, gloss))))
            }

            // Transform / fit
            if lc.contains("铺满") || lc.contains("cover") {
                actions.append(.fitArtwork(mode: "cover", label: "铺满画布"))
            } else if lc.contains("适应") || lc.contains("contain") {
                actions.append(.fitArtwork(mode: "contain", label: "适应画布"))
            } else if lc.contains("居中") || lc.contains("center") {
                actions.append(.fitArtwork(mode: "center", label: "居中"))
            } else if lc.contains("重置图片") || lc.contains("重置位置") {
                actions.append(.fitArtwork(mode: "reset", label: "重置图片变换"))
            }

            if let scalePct = extractNumber(in: lc, pattern: #"(?:缩放|大小|尺寸)\D{0,3}(\d+(?:\.\d+)?)\s*%"#) {
                actions.append(.setScale(max(0.2, min(4.0, scalePct / 100.0))))
            } else if lc.contains("放大") {
                actions.append(.scaleBy(1.18))
            } else if lc.contains("缩小") {
                actions.append(.scaleBy(0.84))
            }

            if let rot = extractNumber(in: lc, pattern: #"(?:旋转|rotate)\D{0,3}(-?\d+(?:\.\d+)?)"#) {
                actions.append(.setRotation(max(-180, min(180, rot))))
            }

            // Specs & guides
            if let w = extractNumber(in: lc, pattern: #"(?:成品宽|宽度|宽)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setSpecField(key: "trim_width_mm", doubleValue: max(5, w), label: "宽度"))
            }
            if let h = extractNumber(in: lc, pattern: #"(?:成品高|高度|高)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setSpecField(key: "trim_height_mm", doubleValue: max(5, h), label: "高度"))
            }
            if let bleed = extractNumber(in: lc, pattern: #"(?:出血)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setSpecField(key: "bleed_mm", doubleValue: max(0, bleed), label: "出血"))
            }
            if let safe = extractNumber(in: lc, pattern: #"(?:安全区|安全边距)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setSpecField(key: "safe_margin_mm", doubleValue: max(0, safe), label: "安全区"))
            }
            if let rad = extractNumber(in: lc, pattern: #"(?:圆角)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setSpecField(key: "corner_radius_mm", doubleValue: max(0, rad), label: "圆角"))
            }
            if let dpi = extractNumber(in: lc, pattern: #"(?:dpi)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setSpecField(key: "dpi", doubleValue: max(72, min(600, dpi.rounded())), label: "DPI"))
            }
            if let thick = extractNumber(in: lc, pattern: #"(?:厚度)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setThickness(max(0.1, min(10.0, thick))))
            } else if lc.contains("恢复厚度") {
                actions.append(.resetThickness)
            }

            if lc.contains("取消透明背景") || lc.contains("白底") {
                actions.append(.setTransparentBackground(false))
            } else if lc.contains("透明背景") {
                actions.append(.setTransparentBackground(true))
            }
            if lc.contains("关闭刀线") || lc.contains("关闭刀模") {
                actions.append(.setDieCut(false))
            } else if lc.contains("开启刀线") || lc.contains("自动刀线") || lc.contains("自动刀模") {
                actions.append(.setDieCut(true))
            }

            for (role, keyword, label) in [
                ("bleed", "出血线", "出血线"),
                ("trim", "裁切线", "裁切线"),
                ("safe", "安全线", "安全线"),
                ("fold", "折线", "折线"),
                ("punch", "挂孔", "挂孔"),
                ("slot", "插槽", "插槽"),
            ] {
                if lc.contains("切换\(keyword)") || lc.contains("隐藏\(keyword)") || lc.contains("显示\(keyword)") {
                    actions.append(.toggleGuide(role: role, label: label))
                }
            }

            // Poster scene / palette / shape
            if lc.contains("痛包") || lc.contains("帆布包") || lc.contains("包包") {
                actions.append(.setPosterScene(.bag))
            } else if lc.contains("背卡") || lc.contains("陈列") || lc.contains("桌面") {
                actions.append(.setPosterScene(.card))
            }
            if lc.contains("樱花") || lc.contains("粉") {
                actions.append(.setPosterPalette(.sakura))
            } else if lc.contains("星空") || lc.contains("天蓝") || lc.contains("蓝") {
                actions.append(.setPosterPalette(.sky))
            } else if lc.contains("燕麦") || lc.contains("奶茶") {
                actions.append(.setPosterPalette(.oat))
            }
            if lc.contains("竖版") || lc.contains("竖图") {
                actions.append(.setPosterShape(.portrait))
            } else if lc.contains("方图") || lc.contains("正方形") {
                actions.append(.setPosterShape(.square))
            }

            // Compare reference / angle
            if lc.contains("旧版硬币") || lc.contains("1999") {
                actions.append(.setCompare(ref: .coin1999, angle: nil))
            } else if lc.contains("新版硬币") || lc.contains("2019") || lc.contains("硬币") {
                actions.append(.setCompare(ref: .coin2019, angle: nil))
            } else if lc.contains("银行卡") || lc.contains("信用卡") {
                actions.append(.setCompare(ref: .bank_card, angle: nil))
            }
            if lc.contains("正面") || lc.contains("平放") {
                actions.append(.setCompare(ref: state.compareRef, angle: .front))
            } else if lc.contains("侧面") {
                actions.append(.setCompare(ref: state.compareRef, angle: .side))
            } else if lc.contains("倾斜") || lc.contains("斜视") {
                actions.append(.setCompare(ref: state.compareRef, angle: .tilted))
            }
            if let tilt = extractNumber(in: lc, pattern: #"(?:视角|俯角|倾角)\D{0,3}(\d+(?:\.\d+)?)"#) {
                actions.append(.setCompareTilt(max(0, min(90, tilt))))
            }

            // Motion actions
            if lc.contains("撕贴纸") || lc.contains("剥离") || lc.contains("peel") {
                actions.append(.setMotionAction(.peel))
            } else if lc.contains("拆包装") || lc.contains("撕袋") || lc.contains("开袋") || lc.contains("open") {
                actions.append(.setMotionAction(.open))
            } else if lc.contains("撕票") || lc.contains("tear") {
                actions.append(.setMotionAction(.tear))
            } else if lc.contains("摇摇乐") || lc.contains("流沙") || lc.contains("胶囊") || lc.contains("爱心摇") || lc.contains("shaker") {
                actions.append(.setMotionAction(.shaker))
            } else if lc.contains("晃动") || lc.contains("摇晃") || lc.contains("swing") {
                actions.append(.setMotionAction(.swing))
            }
            if lc.contains("关闭随形") || lc.contains("矩形轮廓") {
                actions.append(.setMotionCutout(false))
            } else if lc.contains("随形轮廓") || lc.contains("开启随形") {
                actions.append(.setMotionCutout(true))
            }
            if lc.contains("暂停") {
                actions.append(.setMotionPlaying(false))
            } else if lc.contains("播放") {
                actions.append(.setMotionPlaying(true))
            }
            if lc.contains("重置动画") {
                actions.append(.resetMotion)
            }
            if lc.contains("关闭音效") || lc.contains("静音") {
                actions.append(.setFeedback(false))
            } else if lc.contains("开启音效") || lc.contains("打开音效") {
                actions.append(.setFeedback(true))
            }

            // Theme
            if lc.contains("暗色") || lc.contains("深色") || lc.contains("夜间") || lc.contains("dark") {
                actions.append(.setTheme(.dark))
            } else if lc.contains("浅色") || lc.contains("亮色") || lc.contains("雾白") || lc.contains("light") {
                actions.append(.setTheme(.light))
            }

            // Undo / Redo
            if lc.contains("重做") || lc.contains("redo") {
                actions.append(.redo)
            } else if lc.contains("撤销") || lc.contains("undo") {
                actions.append(.undo)
            }

            // Preflight
            if lc.contains("印前") || lc.contains("诊断") || lc.contains("体检") || (lc.contains("检查") && !lc.contains("对比")) {
                actions.append(.openPreflight)
            }

            // Exports
            if lc.contains("导出") || lc.contains("保存") {
                if lc.contains("3d") || lc.contains("样机") {
                    actions.append(.exportFile(kind: "mockup3d", label: "3D 样机图 PNG"))
                } else if lc.contains("展示图") || lc.contains("海报") || lc.contains("摊位") {
                    actions.append(.exportFile(kind: "poster", label: "同人摊位展示图 PNG"))
                } else if lc.contains("svg") || lc.contains("线稿") {
                    actions.append(.exportFile(kind: "svg", label: "模板线稿 SVG"))
                } else if lc.contains("成品") || lc.contains("裁切") {
                    actions.append(.exportFile(kind: "trim", label: "成品图 PNG"))
                } else if lc.contains("校对") {
                    actions.append(.exportFile(kind: "proof", label: "校对图 PNG"))
                } else if lc.contains("mp4") || lc.contains("视频") {
                    actions.append(.exportFile(kind: "video", label: "动态视频 MP4"))
                } else if lc.contains("工程") || lc.contains("saiermerch") {
                    actions.append(.exportFile(kind: "project", label: "工程文件 .saiermerch"))
                } else {
                    actions.append(.exportFile(kind: "print", label: "印刷稿 PNG"))
                }
            }
        }

        return deduplicate(actions)
    }

    // MARK: - Executor

    @MainActor
    public static func execute(
        prompt: String,
        actions: [MerchAIAction],
        on bridge: MerchEngineBridge,
        onExport: ((String) -> Void)? = nil,
        onOpenPreflight: (() -> Void)? = nil
    ) -> MerchAIExecutionRecord {
        var steps: [String] = []
        var undoSteps = 0
        var shouldReportPreflight = false

        for action in actions {
            switch action {
            case let .selectTemplate(id, label):
                let wasDemo = bridge.isDemoMode
                let revBefore = bridge.state.stateRevision
                bridge.selectTemplate(id: id)
                steps.append("切换模板为「\(label)」")
                // In demo mode, swapping the demo sample resets the undo stack (followed by demo transform).
                // When re-selecting the active template ID, revision is unchanged -> do not increment undoSteps.
                if wasDemo {
                    undoSteps = 0
                } else if bridge.state.stateRevision != revBefore && bridge.state.canUndo {
                    undoSteps += 1
                }
            case let .setViewMode(mode):
                bridge.setViewMode(mode)
                steps.append("切换视图为「\(mode.labelZh)」")
            case let .setFinish(finish):
                var s = bridge.state.styling
                s.finish = finish
                bridge.setStyling(s)
                steps.append("表面工艺设为「\(finish.labelZh)」")
            case let .setFoil(foil):
                var s = bridge.state.styling
                s.foil = foil
                bridge.setStyling(s)
                steps.append("烫印工艺设为「\(foil.labelZh)」")
            case let .setYaw(deg):
                var s = bridge.state.styling
                s.yaw = deg
                bridge.setStyling(s)
                steps.append("光线角度设为 \(Int(deg.rounded()))°")
            case let .setGloss(val):
                var s = bridge.state.styling
                s.gloss = val
                bridge.setStyling(s)
                steps.append("高光强度设为 \(Int(val.rounded()))%")
            case let .setShadow(enabled):
                var s = bridge.state.styling
                s.shadow = enabled
                bridge.setStyling(s)
                steps.append(enabled ? "开启投影阴影" : "关闭投影阴影")
            case let .setRing(enabled):
                var s = bridge.state.styling
                s.ring = enabled
                bridge.setStyling(s)
                steps.append(enabled ? "显示金属扣环" : "隐藏金属扣环")
            case .resetStyling:
                bridge.resetStyling()
                steps.append("重置工艺与材质")
            case let .fitArtwork(mode, label):
                bridge.fitArtwork(mode: mode)
                steps.append("图片\(label)")
                undoSteps += 1
            case let .setScale(scale):
                var t = bridge.state.transform
                t.scale = scale
                bridge.setTransform(t, live: false)
                steps.append("图片缩放至 \(Int((scale * 100).rounded()))%")
                undoSteps += 1
            case let .scaleBy(factor):
                bridge.zoomArtwork(factor: factor)
                bridge.commitGesture()
                steps.append(factor >= 1 ? "放大图片" : "缩小图片")
                undoSteps += 1
            case let .setRotation(deg):
                var t = bridge.state.transform
                t.rotation = deg
                bridge.setTransform(t, live: false)
                steps.append("图片旋转至 \(Int(deg.rounded()))°")
                undoSteps += 1
            case let .setSpecField(key, doubleValue, label):
                bridge.updateSpec([key: doubleValue])
                steps.append("\(label)设为 \(String(format: "%.1f", doubleValue))")
                undoSteps += 1
            case let .setTransparentBackground(enabled):
                bridge.updateSpec(["transparent_background": enabled])
                steps.append(enabled ? "开启透明背景" : "关闭透明背景")
                undoSteps += 1
            case let .setDieCut(enabled):
                bridge.setDieCut(enabled: enabled)
                steps.append(enabled ? "开启自动刀模线" : "关闭自动刀模线")
                undoSteps += 1
            case let .setSoftProof(enabled):
                bridge.setSoftProof(enabled: enabled)
                steps.append(enabled ? "开启 CMYK 软打样" : "关闭 CMYK 软打样")
            case let .toggleGuide(role, label):
                bridge.toggleGuide(role)
                steps.append("切换\(label)显示")
                undoSteps += 1
            case let .setPosterScene(scene):
                var p = bridge.state.poster
                p.scene = scene
                bridge.setPoster(p)
                steps.append("摊位场景设为「\(scene.labelZh)」")
            case let .setPosterPalette(palette):
                var p = bridge.state.poster
                p.palette = palette
                bridge.setPoster(p)
                steps.append("摊位配色设为「\(palette.labelZh)」")
            case let .setPosterShape(shape):
                var p = bridge.state.poster
                p.shape = shape
                bridge.setPoster(p)
                steps.append("展示画幅设为「\(shape.labelZh)」")
            case let .setPosterTitle(title):
                var p = bridge.state.poster
                p.title = title
                bridge.setPoster(p)
                steps.append("标题设为「\(title)」")
            case let .setPosterAuthor(author):
                var p = bridge.state.poster
                p.author = author
                bridge.setPoster(p)
                steps.append("署名设为「\(author)」")
            case let .setCompare(ref, angle):
                bridge.setCompare(reference: ref, angle: angle ?? bridge.state.compareAngle)
                steps.append("对比参照物设为「\(ref.labelZh)」")
            case let .setCompareTilt(deg):
                bridge.setCompareTilt(degrees: deg)
                steps.append("对比视角设为 \(Int(deg.rounded()))°")
            case let .setThickness(mm):
                bridge.setThickness(mm: mm)
                steps.append("厚度设为 \(String(format: "%.2f", mm)) mm")
            case .resetThickness:
                bridge.resetThickness()
                steps.append("恢复示例厚度")
            case let .setMotionAction(motionAction):
                var m = bridge.state.motion
                m.action = motionAction
                bridge.setMotion(m)
                steps.append("互动玩法设为「\(motionAction.labelZh)」")
            case let .setMotionCutout(cutout):
                var m = bridge.state.motion
                m.cutout = cutout
                bridge.setMotion(m)
                steps.append(cutout ? "启用随形轮廓" : "使用模板外框轮廓")
            case let .setMotionPlaying(playing):
                bridge.setMotionPlaying(playing)
                steps.append(playing ? "开始播放动态" : "暂停播放动态")
            case .resetMotion:
                bridge.resetMotion()
                steps.append("重置动态试玩")
            case let .setFeedback(enabled):
                bridge.feedbackEnabled = enabled
                steps.append(enabled ? "开启音效与触感" : "关闭音效与触感")
            case let .setTheme(theme):
                bridge.setTheme(theme)
                steps.append("外观切换为「\(theme == .dark ? "夜间" : "雾白")」")
            case .undo:
                bridge.undo()
                steps.append("撤销上一步")
            case .redo:
                bridge.redo()
                steps.append("重做下一步")
            case .openPreflight:
                shouldReportPreflight = true
                onOpenPreflight?()
                steps.append("已打开印前检查报告")
            case let .exportFile(kind, label):
                onExport?(kind)
                steps.append("触发导出：\(label)")
            }
        }

        let preflightText: String? = if shouldReportPreflight || bridge.state.preflight != nil {
            formatPreflightSummary(bridge.state.preflight)
        } else {
            nil
        }

        let summary = steps.isEmpty
            ? "未识别到可执行指令，请尝试更具体的描述或配置云端模型。"
            : "已执行 \(steps.count) 项操作"

        return MerchAIExecutionRecord(
            prompt: prompt,
            summary: summary,
            steps: steps,
            undoStepsCount: undoSteps,
            preflightSummary: preflightText,
            usedCloudLLM: false
        )
    }

    @MainActor
    public static func undoLast(steps: Int, on bridge: MerchEngineBridge) {
        guard steps > 0 else { return }
        for _ in 0..<steps {
            if bridge.state.canUndo {
                bridge.undo()
            }
        }
    }

    public static func formatPreflightSummary(_ preflight: MerchPreflightReport?) -> String {
        guard let p = preflight else { return "暂无印前检查数据" }
        if p.totalIssueCount == 0 {
            return "印前通过（\(Int(p.resolution.effectivePpi.rounded())) PPI / 出血 \(String(format: "%.1f", p.bleed.mm)) mm）"
        }
        return "发现 \(p.totalIssueCount) 项提醒（\(Int(p.resolution.effectivePpi.rounded())) PPI / 出血 \(String(format: "%.1f", p.bleed.mm)) mm）"
    }

    // MARK: - Optional Cloud LLM Planner (OpenAI-compatible / DeepSeek)

    public enum CloudError: LocalizedError {
        case invalidURL
        case httpStatus(Int)
        case invalidPayload

        public var errorDescription: String? {
            switch self {
            case .invalidURL: "云端 API 地址无效。"
            case let .httpStatus(code): "云端模型返回错误状态码：\(code)。"
            case .invalidPayload: "云端模型返回格式无法解析。"
            }
        }
    }

    private struct LLMResponse: Decodable {
        struct Choice: Decodable {
            struct Message: Decodable { let content: String? }
            let message: Message
        }
        let choices: [Choice]
    }

    @MainActor
    public static func planWithLLM(
        prompt: String,
        bridge: MerchEngineBridge,
        apiKey: String,
        baseURL: String = MerchAIKeychain.defaultBaseURL,
        model: String = MerchAIKeychain.defaultModel
    ) async throws -> (summary: String, commands: [[String: Any]]) {
        guard let url = URL(string: baseURL.trimmingCharacters(in: .whitespacesAndNewlines)) else {
            throw CloudError.invalidURL
        }
        let tplLines = bridge.templates.map { "\($0.id): \($0.spec.name_zh)" }.joined(separator: "\n")
        let stateJSON = bridge.rawStateJSON() ?? "{}"

        let systemPrompt = """
        你是「云打样 (YunMerch)」的 AI 操作助手。根据用户指令，输出严格 JSON 对象：
        {"summary":"简短中文总结","commands":[{"cmd":"..."}]}

        允许的 cmd 与参数：
        - {"cmd":"select_template","id":"<template_id>"}
        - {"cmd":"set_view_mode","mode":"flat|showcase|mockup3d|booth|compare|motion"}
        - {"cmd":"fit_artwork","mode":"cover|contain|center|reset"}
        - {"cmd":"set_transform","transform":{"offsetX":0,"offsetY":0,"scale":1,"rotation":0},"live":false}
        - {"cmd":"set_styling","styling":{"finish":"gloss|matte|holo","foil":"none|gold|silver|rose","yaw":0,"gloss":50,"shadow":true,"ring":true}}
        - {"cmd":"reset_styling"}
        - {"cmd":"set_poster","poster":{"scene":"card|bag","palette":"sakura|sky|oat","shape":"square|portrait","title":"","author":""}}
        - {"cmd":"set_motion","motion":{"action":"peel|open|tear|swing|shaker","cutout":true,"videoShape":"square|portrait|story"}}
        - {"cmd":"set_motion_playing","playing":true}
        - {"cmd":"reset_motion"}
        - {"cmd":"set_compare","reference":"coin2019|coin1999|bank_card","angle":"front|tilted|side"}
        - {"cmd":"set_compare_tilt","degrees":60}
        - {"cmd":"set_thickness","mm":3.0}
        - {"cmd":"reset_thickness"}
        - {"cmd":"set_theme","theme":"light|dark"}
        - {"cmd":"set_soft_proof","enabled":true}
        - {"cmd":"set_die_cut","enabled":true}
        - {"cmd":"toggle_guide","role":"bleed|trim|safe|fold|punch|slot"}
        - {"cmd":"update_spec","patch":{"trim_width_mm":58,"trim_height_mm":58,"bleed_mm":6,"safe_margin_mm":5,"dpi":350}}
        - {"cmd":"reset_spec"}
        - {"cmd":"undo"} / {"cmd":"redo"}

        可用模板：
        \(tplLines)

        当前状态：
        \(stateJSON)
        """

        let body: [String: Any] = [
            "model": model.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? MerchAIKeychain.defaultModel : model,
            "temperature": 0,
            "response_format": ["type": "json_object"],
            "messages": [
                ["role": "system", "content": systemPrompt],
                ["role": "user", "content": prompt],
            ],
        ]

        var request = URLRequest(url: url, timeoutInterval: 25)
        request.httpMethod = "POST"
        request.setValue("Bearer \(apiKey)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try JSONSerialization.data(withJSONObject: body)

        let (data, response) = try await URLSession.shared.data(for: request)
        guard let http = response as? HTTPURLResponse else { throw CloudError.invalidPayload }
        guard http.statusCode == 200 else { throw CloudError.httpStatus(http.statusCode) }

        let decoded = try JSONDecoder().decode(LLMResponse.self, from: data)
        guard let content = decoded.choices.first?.message.content,
              let jsonData = content.data(using: .utf8),
              let obj = try JSONSerialization.jsonObject(with: jsonData) as? [String: Any],
              let rawCommands = obj["commands"] as? [[String: Any]]
        else {
            throw CloudError.invalidPayload
        }

        let summary = (obj["summary"] as? String) ?? "已完成云端指令规划"
        let validCommands = rawCommands.filter { dict in
            guard let cmd = dict["cmd"] as? String else { return false }
            return allowedCommands.contains(cmd)
        }
        return (summary, validCommands)
    }

    @MainActor
    public static func executeValidatedCommands(
        prompt: String,
        summary: String,
        commands: [[String: Any]],
        on bridge: MerchEngineBridge
    ) -> MerchAIExecutionRecord {
        var steps: [String] = []
        var undoSteps = 0
        for cmdDict in commands {
            guard let cmd = cmdDict["cmd"] as? String, allowedCommands.contains(cmd) else { continue }
            let revBefore = bridge.state.stateRevision
            if bridge.dispatch(cmdDict) {
                steps.append(label(for: cmd, payload: cmdDict))
                let changed = bridge.state.stateRevision != revBefore
                if changed, ["select_template", "fit_artwork", "set_transform", "update_spec", "reset_spec", "set_die_cut", "toggle_guide"].contains(cmd) {
                    undoSteps += 1
                }
            }
        }
        return MerchAIExecutionRecord(
            prompt: prompt,
            summary: steps.isEmpty ? "云端未返回可执行的有效指令" : summary,
            steps: steps,
            undoStepsCount: undoSteps,
            preflightSummary: formatPreflightSummary(bridge.state.preflight),
            usedCloudLLM: true
        )
    }

    // MARK: - Helpers

    private static func label(for cmd: String, payload: [String: Any]) -> String {
        switch cmd {
        case "select_template": "切换模板为「\(payload["id"] as? String ?? "")」"
        case "set_view_mode": "切换视图为「\(payload["mode"] as? String ?? "")」"
        case "fit_artwork": "图片适配「\(payload["mode"] as? String ?? "")」"
        case "set_transform": "调整图片位置/缩放/旋转"
        case "set_styling": "更新材质与烫印工艺"
        case "reset_styling": "重置材质工艺"
        case "set_poster": "更新摊位海报设置"
        case "set_motion": "更新互动试玩设置"
        case "set_motion_playing": (payload["playing"] as? Bool ?? false) ? "播放动态" : "暂停动态"
        case "reset_motion": "重置动态试玩"
        case "set_compare": "更新尺寸对比参照"
        case "set_compare_tilt": "调整对比视角"
        case "set_thickness": "调整制品厚度"
        case "reset_thickness": "恢复示例厚度"
        case "set_theme": "切换主题外观"
        case "set_soft_proof": "切换 CMYK 软打样"
        case "set_die_cut": "切换自动刀模线"
        case "toggle_guide": "切换参考线"
        case "update_spec": "更新印刷规格"
        case "reset_spec": "重置印刷规格"
        case "undo": "撤销"
        case "redo": "重做"
        default: cmd
        }
    }

    private static func splitClauses(_ text: String) -> [String] {
        var result: [String] = [text]
        let separators = ["，", ",", "。", "；", ";", "、", "然后", "并且", "同时", "并", "再", " then ", " and "]
        for sep in separators {
            result = result.flatMap { $0.components(separatedBy: sep) }
        }
        return result
    }

    private static func extractNamedValue(from clause: String, prefixes: [String]) -> String? {
        for prefix in prefixes {
            if let range = clause.range(of: prefix, options: .caseInsensitive) {
                var val = String(clause[range.upperBound...]).trimmingCharacters(in: .whitespacesAndNewlines)
                let trimChars = CharacterSet(charactersIn: "\"'“”‘’「」『』")
                val = val.trimmingCharacters(in: trimChars)
                if !val.isEmpty { return val }
            }
        }
        return nil
    }

    private static func extractNumber(in text: String, pattern: String) -> Double? {
        guard let regex = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return nil }
        let nsRange = NSRange(text.startIndex..<text.endIndex, in: text)
        guard let match = regex.firstMatch(in: text, options: [], range: nsRange),
              match.numberOfRanges >= 2,
              let numRange = Range(match.range(at: 1), in: text)
        else { return nil }
        return Double(text[numRange])
    }

    private static func matchTemplate(clause: String, templates: [MerchTemplatePreset]) -> MerchTemplatePreset? {
        let norm = MerchTemplateCatalogHelper.normalize(clause)
        // Guard against motion-action clauses accidentally switching templates (e.g. "撕贴纸", "摇摇乐").
        let isPureMotionAction = norm.contains("撕贴纸") || norm.contains("揭贴纸") || norm.contains("拆包装")
            || norm.contains("撕袋") || norm.contains("撕票") || norm.contains("摇摇乐") || norm.contains("流沙")
        if isPureMotionAction && !norm.contains("切换") && !norm.contains("换成") && !norm.contains("改成") {
            return nil
        }

        // Exact full-name or ID match wins immediately.
        if let exact = templates.first(where: {
            norm.contains(MerchTemplateCatalogHelper.normalize($0.spec.name_zh))
                || norm.contains(MerchTemplateCatalogHelper.normalize($0.spec.name_en))
                || norm.contains($0.id.lowercased())
        }) {
            return exact
        }

        let hasNumber = { (pattern: String) -> Bool in
            guard let rx = try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]) else { return false }
            return rx.firstMatch(in: norm, range: NSRange(norm.startIndex..<norm.endIndex, in: norm)) != nil
        }

        // Disambiguate category + size / shape / craft using scored candidate matching.
        let wantsSticker = norm.contains("模切贴纸") || norm.contains("不干胶") || norm.contains("sticker")
            || (norm.contains("贴纸") && !norm.contains("揭贴纸") && !norm.contains("撕贴纸"))
        let wantsKeychain = norm.contains("挂件") || norm.contains("钥匙扣") || norm.contains("挂饰") || norm.contains("吊坠") || norm.contains("keychain") || norm.contains("charm")
        let wantsStandee = norm.contains("立牌") || norm.contains("standee")
        let wantsBadge = norm.contains("吧唧") || norm.contains("徽章") || norm.contains("badge")
        let isPosterOrVideoShapeClause = norm.contains("海报") || norm.contains("展示图") || norm.contains("视频")
            || norm.contains("1:1") || norm.contains("方图") || norm.contains("竖图")
        let wantsSquare = norm.contains("方吧唧") || norm.contains("方章")
            || ((!isPosterOrVideoShapeClause || wantsBadge) && (norm.contains("方形") || norm.contains("square")))
        let wantsRect = norm.contains("长方") || norm.contains("矩形") || norm.contains("65x40") || norm.contains("rect")
        let wantsHeart = norm.contains("心形") || norm.contains("爱心") || norm.contains("heart")
        let wantsPhotocard = norm.contains("饭制小卡") || norm.contains("55x85") || norm.contains("photocard")
        let wantsPolaroid = norm.contains("拍立得") || norm.contains("54x86") || norm.contains("polaroid")
        let wantsClearCard = norm.contains("透卡") || norm.contains("63x88") || norm.contains("clear card")

        let wants5cm = hasNumber(#"(?<![\d.])5\s*(?:cm|厘米)(?![\d.%])"#)
        let wants6cm = hasNumber(#"(?<![\d.])6\s*(?:cm|厘米)(?![\d.%])"#)
        let wants8cm = hasNumber(#"(?<![\d.])8\s*(?:cm|厘米)(?![\d.%])"#)
        let wants10cm = hasNumber(#"(?<![\d.])10\s*(?:cm|厘米)(?![\d.%])"#)
        let wants15cm = hasNumber(#"(?<![\d.])15\s*(?:cm|厘米)(?![\d.%])"#)
        let wants18cm = hasNumber(#"(?<![\d.])18\s*(?:cm|厘米)(?![\d.%])"#)
        let wants44 = hasNumber(#"(?<![\d.])44\s*(?:mm|毫米)?(?![\d.%])"#)
        let wants58 = hasNumber(#"(?<![\d.])58\s*(?:mm|毫米)?(?![\d.%])"#)
        let wants75 = hasNumber(#"(?<![\d.])75\s*(?:mm|毫米)?(?![\d.%])"#)

        func byId(_ id: String) -> MerchTemplatePreset? {
            templates.first { $0.id == id }
        }

        let compact = norm.replacingOccurrences(of: " ", with: "")
        let hasEditKeyword = ["旋转", "角度", "度", "缩放", "放大", "缩小", "宽度", "高度", "出血", "安全", "圆角", "书脊", "孔径", "孔心", "槽宽", "厚度", "dpi", "ppi"].contains { norm.contains($0) }
        let hasTemplateSwitchIntent = ["切换", "换成", "改成", "做个", "做一个", "要一个"].contains { norm.contains($0) }

        // 1. Explicit product + size combinations first.
        if wantsSticker {
            if wants5cm { return byId("paper_sticker_5cm") }
            return byId("paper_sticker_7cm")
        }
        if wantsKeychain {
            if wants5cm { return byId("acrylic_keychain_5cm") }
            if wants8cm { return byId("acrylic_keychain_8cm") }
            return byId("acrylic_keychain_6cm")
        }
        if wantsStandee {
            if wants10cm || norm.contains("小立牌") { return byId("acrylic_standee_10cm") }
            if wants18cm || norm.contains("大立牌") { return byId("acrylic_standee_18cm") }
            return byId("acrylic_standee_15cm")
        }

        // 2. Explicit paper & book products.
        if wantsPhotocard { return byId("paper_photocard_55x85") }
        if wantsClearCard { return byId("paper_clear_card") }
        if wantsPolaroid || norm.contains("小卡") { return byId("paper_polaroid") }
        if norm.contains("激光票") || norm.contains("镭射票") || norm.contains("票根") || norm.contains("ticket") {
            return byId("paper_laser_ticket")
        }
        if norm.contains("长色纸") || norm.contains("长条色纸") { return byId("paper_shikishi_long") }
        if norm.contains("色纸") || norm.contains("小色纸") || norm.contains("shikishi") { return byId("paper_shikishi_small") }
        if norm.contains("明信片") || norm.contains("postcard") { return byId("paper_postcard") }
        if compact.contains("b5封面") || compact.contains("b5封") || compact.contains("b5展开") { return byId("book_b5_cover_spread") }
        if compact.contains("b5黑白") || compact.contains("b5漫画") || compact.contains("600dpi") { return byId("book_b5_manga_600") }
        if compact.contains("b5") { return byId("book_b5_color_page") }
        if compact.contains("a5封面") || compact.contains("a5封") || compact.contains("a5展开") { return byId("book_a5_cover_spread") }
        if compact.contains("a5") || norm.contains("同人本") { return byId("book_a5_page") }
        if compact.contains("a4") || norm.contains("画集") || norm.contains("artbook") { return byId("book_a4_artbook") }
        if compact.contains("16k") || compact.contains("16开") { return byId("book_16k_page") }

        // 3. Badge shape / size rules.
        if wantsHeart { return byId("badge_57x52_heart") }
        if wantsRect { return byId("badge_65x40_rect") }
        if wantsSquare { return byId("badge_58_square") }
        let allowBareBadgeSize = !hasEditKeyword && (wantsBadge || hasTemplateSwitchIntent || norm.contains("mm") || norm.contains("毫米"))
        if allowBareBadgeSize && wants44 { return byId("badge_44_circle") }
        if allowBareBadgeSize && wants75 { return byId("badge_75_circle") }
        if allowBareBadgeSize && wants58 { return byId("badge_58_circle") }
        if wantsBadge { return byId("badge_58_circle") }

        // 4. Bare size fallbacks last.
        if !hasEditKeyword {
            if wants18cm { return byId("acrylic_standee_18cm") }
            if wants15cm { return byId("acrylic_standee_15cm") }
            if wants10cm { return byId("acrylic_standee_10cm") }
            if wants8cm { return byId("acrylic_keychain_8cm") }
            if wants6cm { return byId("acrylic_keychain_6cm") }
            if wants5cm { return byId("acrylic_keychain_5cm") }
        }

        // Final fallback: reuse catalog synonym search only when unambiguous.
        let hits = MerchTemplateCatalogHelper.search(templates, query: clause)
        if let first = hits.first, hits.count == 1 || first.score >= (hits.dropFirst().first?.score ?? 0) + 40 {
            return first.preset
        }
        return nil
    }

    private static func deduplicate(_ actions: [MerchAIAction]) -> [MerchAIAction] {
        var out: [MerchAIAction] = []
        for a in actions {
            if out.last != a {
                out.append(a)
            }
        }
        return out
    }
}
