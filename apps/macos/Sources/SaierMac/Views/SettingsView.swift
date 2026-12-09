import SwiftUI

struct SettingsView: View {
    var registry: WorkspaceRegistry

    var body: some View {
        if let model = registry.activeModel {
            let isZh = model.isZh

            TabView {
                StylusSettingsTab(model: model)
                    .tabItem {
                        Label(L10n.pick(isZh, "数位笔与压感", "Stylus & Pressure"), systemImage: "pencil.tip.crop.circle")
                    }

                GeneralSettingsTab(registry: registry, model: model)
                    .tabItem {
                        Label(L10n.pick(isZh, "快捷键与通用", "Keymap & General"), systemImage: "keyboard")
                    }

                SyncLibrarySettingsTab(registry: registry, model: model)
                    .tabItem {
                        Label(L10n.pick(isZh, "同步与资源库", "Sync & Library"), systemImage: "icloud")
                    }
            }
            .frame(width: 520, height: 470)
            .padding(MacSpacing.lg)
            .preferredColorScheme(model.preferredColorScheme)
        } else {
            let isZh = registry.isZh
            VStack(spacing: MacSpacing.md) {
                Image(systemName: "slider.horizontal.3")
                    .font(.system(size: 28))
                    .foregroundStyle(.secondary)
                Text(L10n.pick(isZh, "请先打开或新建一个画布窗口以调整工作台设置", "Open or create a document window to configure workspace settings."))
                    .font(MacTypography.control)
                    .foregroundStyle(.secondary)
                Button(L10n.pick(isZh, "新建文档窗口", "New Document Window")) {
                    registry.openNewWorkspaceWindow?()
                }
                .buttonStyle(.borderedProminent)
            }
            .frame(width: 420, height: 220)
            .padding(MacSpacing.lg)
        }
    }
}

private struct StylusSettingsTab: View {
    var model: StudioModel
    @State private var localPoints: [CGPoint] = [
        CGPoint(x: 0.0, y: 0.0),
        CGPoint(x: 0.33, y: 0.33),
        CGPoint(x: 0.67, y: 0.67),
        CGPoint(x: 1.0, y: 1.0),
    ]
    @State private var activeDragIdx: Int? = nil

    private let presets: [(String, String, String)] = [
        ("linear", "线性", "Linear"),
        ("soft", "轻手柔和", "Soft"),
        ("firm", "重手硬朗", "Firm"),
        ("fine_ink", "勾线 S 曲线", "Fine Ink"),
    ]

    private func syncFromModel() {
        let pts = model.snapshot.pressureCurvePoints
        guard pts.count == 4 else { return }
        localPoints = pts.map { p in
            CGPoint(x: CGFloat(p.count > 0 ? p[0] : 0), y: CGFloat(p.count > 1 ? p[1] : 0))
        }
    }

    private func commitPoints() {
        let raw = localPoints.map { [Float($0.x), Float($0.y)] }
        model.setGlobalPressureCurve(raw)
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        VStack(alignment: .leading, spacing: 14) {
            Text(L10n.pick(isZh, "全局数位笔压感曲线", "Global Stylus Pressure Curve"))
                .font(MacTypography.panelTitle)

            HStack(alignment: .top, spacing: MacSpacing.lg) {
                GeometryReader { geo in
                    let w = geo.size.width
                    let h = geo.size.height

                    ZStack {
                        RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                            .fill(MacSurfaceRole.textWellBackground)

                        Canvas { context, size in
                            var grid = Path()
                            for i in 1..<4 {
                                let t = CGFloat(i) / 4.0
                                grid.move(to: CGPoint(x: size.width * t, y: 0))
                                grid.addLine(to: CGPoint(x: size.width * t, y: size.height))
                                grid.move(to: CGPoint(x: 0, y: size.height * t))
                                grid.addLine(to: CGPoint(x: size.width, y: size.height * t))
                            }
                            context.stroke(grid, with: .color(.primary.opacity(0.08)), lineWidth: 0.75)

                            var diag = Path()
                            diag.move(to: CGPoint(x: 0, y: size.height))
                            diag.addLine(to: CGPoint(x: size.width, y: 0))
                            context.stroke(
                                diag,
                                with: .color(.secondary.opacity(0.35)),
                                style: StrokeStyle(lineWidth: 1, dash: [4, 3])
                            )

                            let screenPts = localPoints.map {
                                CGPoint(x: $0.x * size.width, y: (1.0 - $0.y) * size.height)
                            }
                            if screenPts.count == 4 {
                                var curve = Path()
                                curve.move(to: screenPts[0])
                                curve.addCurve(to: screenPts[3], control1: screenPts[1], control2: screenPts[2])
                                context.stroke(curve, with: .color(Color.accentColor), lineWidth: 2.2)

                                var handleLines = Path()
                                handleLines.move(to: screenPts[0])
                                handleLines.addLine(to: screenPts[1])
                                handleLines.move(to: screenPts[3])
                                handleLines.addLine(to: screenPts[2])
                                context.stroke(handleLines, with: .color(Color.accentColor.opacity(0.45)), lineWidth: 1)

                                for (idx, pt) in screenPts.enumerated() {
                                    let r: CGFloat = activeDragIdx == idx ? 6.5 : 5.0
                                    let circle = Path(ellipseIn: CGRect(x: pt.x - r, y: pt.y - r, width: r * 2, height: r * 2))
                                    context.fill(circle, with: .color(.white))
                                    context.stroke(circle, with: .color(Color.accentColor), lineWidth: 2)
                                }
                            }
                        }
                    }
                    .overlay(
                        RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                            .strokeBorder(.primary.opacity(0.14), lineWidth: 0.5)
                    )
                    .contentShape(Rectangle())
                    .gesture(
                        DragGesture(minimumDistance: 0)
                            .onChanged { value in
                                let nx = min(1.0, max(0.0, value.location.x / max(1, w)))
                                let ny = min(1.0, max(0.0, 1.0 - value.location.y / max(1, h)))
                                if activeDragIdx == nil {
                                    var bestIdx = 0
                                    var bestDist = CGFloat.infinity
                                    for (idx, p) in localPoints.enumerated() {
                                        let d = hypot(p.x - nx, p.y - ny)
                                        if d < bestDist {
                                            bestDist = d
                                            bestIdx = idx
                                        }
                                    }
                                    activeDragIdx = bestIdx
                                }
                                guard let idx = activeDragIdx, idx < localPoints.count else { return }
                                switch idx {
                                case 0:
                                    localPoints[0] = CGPoint(x: 0, y: min(0.5, max(0.0, ny)))
                                case 1:
                                    let maxX = max(0.06, localPoints[2].x - 0.04)
                                    localPoints[1] = CGPoint(x: min(maxX, max(0.05, nx)), y: ny)
                                case 2:
                                    let minX = min(0.94, localPoints[1].x + 0.04)
                                    localPoints[2] = CGPoint(x: min(0.95, max(minX, nx)), y: ny)
                                default:
                                    localPoints[3] = CGPoint(x: 1, y: min(1.0, max(0.5, ny)))
                                }
                            }
                            .onEnded { _ in
                                activeDragIdx = nil
                                commitPoints()
                            }
                    )
                }
                .frame(width: 220, height: 220)
                .accessibilityElement()
                .accessibilityLabel(L10n.pick(isZh, "压感响应贝塞尔曲线编辑器", "Pressure Response Curve Editor"))
                .accessibilityHint(L10n.pick(isZh, "拖动控制点或使用右侧预设调整压感手感", "Drag control points or pick a preset to calibrate pressure"))

                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    Text(L10n.pick(isZh, "预设曲线", "Presets"))
                        .font(MacTypography.sectionHeader)
                        .foregroundStyle(.secondary)

                    ForEach(presets, id: \.0) { preset in
                        Button(L10n.pick(isZh, preset.1, preset.2)) {
                            model.applyPressureCurvePreset(preset.0)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }

                    Spacer()

                    Toggle(
                        L10n.pick(isZh, "压感控制粗细", "Pressure → Size"),
                        isOn: Binding(
                            get: { snap.pressureAffectsSize },
                            set: { model.setPressureAffectsSize($0) }
                        )
                    )
                    .controlSize(.small)

                    Toggle(
                        L10n.pick(isZh, "压感控制透明度", "Pressure → Opacity"),
                        isOn: Binding(
                            get: { snap.pressureAffectsOpacity },
                            set: { model.setPressureAffectsOpacity($0) }
                        )
                    )
                    .controlSize(.small)
                }
            }

            Text(L10n.pick(isZh, "拖动控制点可校准轻手/重手的笔压输出映射，设置自动持久化。", "Drag control points to calibrate pen pressure response."))
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
        }
        .padding(.top, MacSpacing.sm)
        .onAppear { syncFromModel() }
        .onChange(of: snap.pressureCurvePoints) { _, _ in
            if activeDragIdx == nil {
                syncFromModel()
            }
        }
    }
}

private struct GeneralSettingsTab: View {
    var registry: WorkspaceRegistry
    var model: StudioModel

    private let keymaps: [(String, String, String)] = [
        ("saier", "云绘默认 (Saier)", "Saier Default"),
        ("sai2", "PaintTool SAI 2", "PaintTool SAI 2"),
        ("csp", "Clip Studio Paint", "Clip Studio Paint"),
        ("photoshop", "Adobe Photoshop", "Adobe Photoshop"),
    ]

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        Form {
            Section(L10n.pick(isZh, "外观与语言", "Appearance & Language")) {
                Picker(
                    L10n.pick(isZh, "外观模式", "Appearance"),
                    selection: Binding(
                        get: { snap.themeMode },
                        set: { registry.setThemeModeAll($0) }
                    )
                ) {
                    Text(L10n.appearanceLabel(isZh: isZh, mode: "system")).tag("system")
                    Text(L10n.appearanceLabel(isZh: isZh, mode: "light")).tag("light")
                    Text(L10n.appearanceLabel(isZh: isZh, mode: "dark")).tag("dark")
                }
                .pickerStyle(.segmented)

                Picker(
                    L10n.pick(isZh, "界面语言", "Language"),
                    selection: Binding(
                        get: { isZh ? "zh-CN" : "en-US" },
                        set: { registry.setLocaleAll($0) }
                    )
                ) {
                    Text("简体中文").tag("zh-CN")
                    Text("English").tag("en-US")
                }
            }

            Section(L10n.pick(isZh, "快捷键方案", "Keyboard Shortcuts")) {
                Picker(
                    L10n.pick(isZh, "预设方案", "Keymap Preset"),
                    selection: Binding(
                        get: { snap.keymapPreset },
                        set: { registry.setKeymapPresetAll($0) }
                    )
                ) {
                    ForEach(keymaps, id: \.0) { item in
                        Text(L10n.pick(isZh, item.1, item.2)).tag(item.0)
                    }
                }

                LazyVGrid(
                    columns: [
                        GridItem(.flexible(), spacing: MacSpacing.sm),
                        GridItem(.flexible(), spacing: MacSpacing.sm),
                        GridItem(.flexible(), spacing: MacSpacing.sm),
                    ],
                    spacing: MacSpacing.xs
                ) {
                    ForEach(ToolDescriptor.railTools) { tool in
                        HStack {
                            Text(tool.label(isZh: isZh))
                                .font(MacTypography.caption)
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                            Spacer(minLength: 4)
                            Text(model.shortcutLabel(for: tool))
                                .font(MacTypography.monoCode)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 1)
                                .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: MacRadius.xs))
                        }
                    }
                }
                .padding(.vertical, MacSpacing.xxs)
            }
        }
        .formStyle(.grouped)
    }
}

private struct SyncLibrarySettingsTab: View {
    var registry: WorkspaceRegistry
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        Form {
            Section(L10n.pick(isZh, "同步资源库文件夹", "Syncable Artist Library Folder")) {
                LabeledContent(L10n.pick(isZh, "当前位置", "Current Folder")) {
                    Text(
                        snap.syncLibraryDir
                            ?? L10n.pick(isZh, "本地默认目录（未启用云同步）", "Local Default (Not Synced)")
                    )
                    .font(MacTypography.monoCode)
                    .foregroundStyle(snap.syncLibraryDir == nil ? .secondary : .primary)
                    .lineLimit(2)
                    .multilineTextAlignment(.trailing)
                    .textSelection(.enabled)
                }

                if !snap.syncLibraryStatus.isEmpty {
                    LabeledContent(L10n.pick(isZh, "同步状态", "Status")) {
                        Text(snap.syncLibraryStatus)
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                            .multilineTextAlignment(.trailing)
                    }
                }

                HStack(spacing: MacSpacing.sm) {
                    if let provider = snap.suggestedCloudProvider,
                       let suggestedDir = snap.suggestedCloudLibraryDir,
                       snap.syncLibraryDir != suggestedDir
                    {
                        Button(
                            L10n.pick(isZh, "一键启用 \(provider)", "Use \(provider)")
                        ) {
                            registry.setSyncLibraryDirAll(suggestedDir)
                        }
                        .buttonStyle(.borderedProminent)
                    }

                    Button(L10n.pick(isZh, "选择同步文件夹...", "Choose Folder...")) {
                        model.chooseSyncLibraryFolderPanel { path in
                            registry.setSyncLibraryDirAll(path)
                        }
                    }

                    Button(L10n.pick(isZh, "立即刷新", "Refresh Now")) {
                        registry.syncLibraryAll()
                    }

                    Button(L10n.pick(isZh, "在 Finder 中显示", "Reveal")) {
                        model.revealSyncLibraryDir()
                    }
                }

                if snap.syncLibraryDir != nil {
                    Button(L10n.pick(isZh, "切回本地默认目录", "Use Local Default"), role: .destructive) {
                        registry.setSyncLibraryDirAll(nil)
                    }
                }
            }

            Section(L10n.pick(isZh, "当前已合并资产", "Merged Artist Assets")) {
                LabeledContent(L10n.pick(isZh, "自定义笔刷", "Custom Brushes")) {
                    Text("\(snap.customPresets.count)")
                        .font(MacTypography.monoCode)
                }
                LabeledContent(L10n.pick(isZh, "用户色板", "User Swatches")) {
                    Text("\(snap.userSwatches.count)")
                        .font(MacTypography.monoCode)
                }
                LabeledContent(L10n.pick(isZh, "快捷键方案", "Keymap Preset")) {
                    Text(snap.keymapPreset)
                        .font(MacTypography.monoCode)
                }
            }

            Section(L10n.pick(isZh, "iCloud Drive / 网盘最佳实践说明", "iCloud Drive & Cloud Sync Notes")) {
                Text(
                    L10n.pick(
                        isZh,
                        "资源库会按设备编号拆分为独立 CRDT 增量文件（devices/<device_id>/*.v1.json），多台设备离线编辑笔刷、色板、快捷键和压感曲线也会自动合并，不会相互覆写。\n画布项目 (.saier) 建议直接保存在 iCloud Drive 或 OneDrive 文件夹中：写入前会先检查外部版本与文件锁，如遇多端同时编辑会提示保留冲突副本或覆盖。",
                        "Your artist library writes per-device CRDT replica files (devices/<device_id>/*.v1.json), so brushes, swatches, keymaps, and pressure curves edited offline across Macs/devices merge without clobbering.\nSave .saier projects directly into iCloud Drive / OneDrive / Dropbox: Saier checks external timestamps and file locks before saving and offers conflict-copy resolution if two devices edited the same canvas."
                    )
                )
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
    }
}
