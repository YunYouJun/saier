import AppKit
import SwiftUI

struct SettingsView: View {
    var registry: WorkspaceRegistry
    let account: SaierAccountStore
    let cloudArtworks: SaierCloudArtworkStore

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

                SyncLibrarySettingsTab(registry: registry, model: model, account: account, cloudArtworks: cloudArtworks)
                    .tabItem {
                        Label(L10n.pick(isZh, "账号与同步", "Account & Sync"), systemImage: "person.crop.circle")
                    }

                AiAssistSettingsTab(model: model)
                    .tabItem {
                        Label(L10n.pick(isZh, "AI 协同", "AI Assist"), systemImage: "sparkles")
                    }

                ExtensionsAndUpdatesSettingsTab(registry: registry, model: model)
                    .tabItem {
                        Label(L10n.pick(isZh, "扩展与更新", "Extensions & Updates"), systemImage: "puzzlepiece.extension")
                    }
            }
            .frame(width: 580, height: 520)
            .padding(MacSpacing.lg)
            .preferredColorScheme(model.preferredColorScheme)
        } else {
            let isZh = registry.isZh
            VStack(spacing: MacSpacing.md) {
                Form {
                    AccountSettingsSection(account: account, isZh: isZh)
                    CloudArtworksSettingsSection(account: account, cloudArtworks: cloudArtworks, model: nil, isZh: isZh)
                }
                .formStyle(.grouped)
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
            .frame(width: 480, height: 460)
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

                if !snap.availableThemes.isEmpty {
                    Picker(
                        L10n.pick(isZh, "工作室皮肤", "Studio Theme Skin"),
                        selection: Binding(
                            get: { snap.activeThemeId },
                            set: { registry.selectThemeAll($0) }
                        )
                    ) {
                        ForEach(snap.availableThemes) { theme in
                            Text(theme.name).tag(theme.id)
                        }
                    }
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
    let account: SaierAccountStore
    let cloudArtworks: SaierCloudArtworkStore

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        Form {
            AccountSettingsSection(account: account, isZh: isZh)
            CloudArtworksSettingsSection(account: account, cloudArtworks: cloudArtworks, model: model, isZh: isZh)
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

private struct CloudArtworksSettingsSection: View {
    let account: SaierAccountStore
    let cloudArtworks: SaierCloudArtworkStore
    let model: StudioModel?
    let isZh: Bool

    var body: some View {
        let cosConnected = cloudArtworks.isProviderConnected(.yunlefunStorage)
        let cosQuota = cloudArtworks.providerQuotaSummary(.yunlefunStorage)
        let driveAvailability = cloudArtworks.availability(for: .googleDrive)
        let driveConnected = cloudArtworks.isProviderConnected(.googleDrive)

        Section(L10n.pick(isZh, "云端画稿与存储提供方 (.saier)", "Cloud Artworks & Providers (.saier)")) {
            LabeledContent(L10n.pick(isZh, "云乐坊云盘 (COS)", "YunLeFun Cloud (COS)")) {
                Text(cosStatusText(cosConnected: cosConnected))
                    .font(MacTypography.captionMedium)
                    .foregroundStyle(cosStatusColor(cosConnected: cosConnected))
            }

            if let cosQuota {
                LabeledContent(L10n.pick(isZh, "通用会员配额", "Universal Quota")) {
                    Text("\(CloudArtworksSheet.formatBytes(cosQuota.usedBytes)) / \(CloudArtworksSheet.formatBytes(cosQuota.quotaBytes))")
                        .font(MacTypography.monoValue)
                }
            }

            LabeledContent("Google Drive") {
                Text(driveStatusText(availability: driveAvailability, driveConnected: driveConnected))
                    .font(MacTypography.captionMedium)
                    .foregroundStyle(driveConnected ? MacSurfaceRole.statusPositive : .secondary)
            }

            if account.issue != .build {
                HStack(spacing: MacSpacing.sm) {
                    if account.status != .authenticated {
                        Text(L10n.pick(isZh, "请先在上方登录云乐坊账号", "Sign in with YunLeFun above first"))
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                    } else if cloudArtworks.phase == .connecting {
                        Button(L10n.pick(isZh, "取消授权", "Cancel")) {
                            cloudArtworks.cancelConnectStorage()
                        }
                    } else {
                        if let model {
                            Button(L10n.pick(isZh, "管理云画稿与存储…", "Manage Cloud Artworks…")) {
                                model.showCloudArtworksSheet = true
                            }
                            .buttonStyle(.borderedProminent)
                        }
                        if cosConnected {
                            Button(L10n.pick(isZh, "刷新", "Refresh")) {
                                Task { await cloudArtworks.refreshFiles() }
                            }
                            .disabled(cloudArtworks.phase.isBusy)

                            Spacer()

                            Button(L10n.pick(isZh, "断开云盘授权", "Disconnect COS")) {
                                Task { await cloudArtworks.disconnectProvider(.yunlefunStorage) }
                            }
                            .disabled(cloudArtworks.phase.isBusy)
                        } else {
                            Button(L10n.pick(isZh, "连接云乐坊云盘", "Connect COS")) {
                                cloudArtworks.selectProvider(.yunlefunStorage)
                                Task { await cloudArtworks.connectStorage() }
                            }
                            .disabled(cloudArtworks.phase.isBusy || cloudArtworks.isPausedForAccountSwitch)
                        }
                    }
                }
            }

            Text(L10n.pick(
                isZh,
                "云乐坊云盘复用单客户端多资源授权并共享通用会员空间配额；有效会员还可接入 Google Drive 等外部云盘（独立隔离凭据，互不覆盖本地/iCloud 与 Web 工程）。",
                "YunLeFun Cloud reuses your saier-macos client across resources with universal membership quota; active members may also connect external providers like Google Drive with isolated credentials."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)
        }
    }

    private func cosStatusText(cosConnected: Bool) -> String {
        if account.issue == .build {
            return L10n.pick(isZh, "此构建未配置关联域名", "Unavailable in unsigned build")
        }
        if cloudArtworks.isPausedForAccountSwitch {
            return L10n.pick(isZh, "切换账号暂停中", "Paused during account switch")
        }
        if cloudArtworks.providerNeedsReauth(.yunlefunStorage) {
            return L10n.pick(isZh, "需要重新授权", "Re-authorization required")
        }
        if cosConnected {
            return L10n.pick(isZh, "已连接", "Connected")
        }
        return L10n.pick(isZh, "未连接", "Not connected")
    }

    private func cosStatusColor(cosConnected: Bool) -> Color {
        if cloudArtworks.providerNeedsReauth(.yunlefunStorage) {
            return MacSurfaceRole.statusWarning
        }
        if cosConnected {
            return MacSurfaceRole.statusPositive
        }
        return .secondary
    }

    private func driveStatusText(availability: CloudProviderAvailability, driveConnected: Bool) -> String {
        if driveConnected {
            return L10n.pick(isZh, "已连接", "Connected")
        }
        switch availability {
        case .requiresBuildEntitlement:
            return L10n.pick(isZh, "需正式签名构建", "Requires signed build")
        case .requiresPlatformSignIn:
            return L10n.pick(isZh, "请先登录账号", "Sign in first")
        case .membershipChecking:
            return L10n.pick(isZh, "核验会员中…", "Checking membership…")
        case .membershipUnavailable:
            return L10n.pick(isZh, "会员核验暂不可用", "Membership check unavailable")
        case .requiresActiveMembership:
            return L10n.pick(isZh, "需云乐坊会员", "Member only")
        case .notConfigured:
            return L10n.pick(isZh, "会员可用（待配置连接器）", "Member eligible (connector unconfigured)")
        case .available:
            return L10n.pick(isZh, "已解锁 · 未连接", "Unlocked · Not connected")
        }
    }
}

private struct AiAssistSettingsTab: View {
    var model: StudioModel

    @State private var geminiModelDraft: String = ""
    @State private var geminiBaseUrlDraft: String = ""
    @State private var geminiApiKeyDraft: String = ""
    @State private var codexModelDraft: String = ""
    @State private var codexExecDraft: String = ""

    private let geminiPresets: [String] = [
        "gemini-nano-banana-3",
        "gemini-2.5-flash-image",
        "gemini-3-pro-image-preview",
    ]

    private func syncDrafts() {
        let snap = model.snapshot
        if geminiModelDraft.isEmpty || geminiModelDraft != snap.aiGeminiModel {
            geminiModelDraft = snap.aiGeminiModel
        }
        if geminiBaseUrlDraft.isEmpty || geminiBaseUrlDraft != snap.aiGeminiBaseUrl {
            geminiBaseUrlDraft = snap.aiGeminiBaseUrl
        }
        if codexModelDraft != snap.aiCodexModel {
            codexModelDraft = snap.aiCodexModel
        }
        if codexExecDraft != snap.aiCodexExecutable {
            codexExecDraft = snap.aiCodexExecutable
        }
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        Form {
            Section {
                Toggle(
                    L10n.pick(isZh, "启用 AI 清稿勾线协同", "Enable AI Lineart Assist"),
                    isOn: Binding(
                        get: { snap.aiAssistEnabled },
                        set: { model.setAiAssistEnabled($0) }
                    )
                )

                if !snap.aiAssistEnabled {
                    Text(
                        L10n.pick(
                            isZh,
                            "默认关闭。开启后可使用 Gemini 或本地 Codex CLI 对草稿选区进行非破坏性清稿勾线，并将结果作为分支提案对比、微调或转为矢量笔刷重绘。所有离线功能（含「矢量化栅格图层」）始终可用。",
                            "Off by default. When enabled, use Gemini or local Codex CLI for non-destructive lineart cleanup on your draft ROI, then compare, nudge, or re-ink as vector strokes. Offline tools (including Vectorize Raster Layer) are always available."
                        )
                    )
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                }
            }

            if snap.aiAssistEnabled {
                Section(L10n.pick(isZh, "模型提供方", "Provider")) {
                    Picker(
                        L10n.pick(isZh, "提供方", "Provider"),
                        selection: Binding(
                            get: { snap.aiProvider },
                            set: { model.setAiCleanupProvider($0) }
                        )
                    ) {
                        Text("Gemini (Nano Banana 3)").tag("gemini")
                        Text("Codex CLI").tag("codex")
                    }

                    if snap.aiProvider == "gemini" {
                        Picker(
                            L10n.pick(isZh, "预设模型", "Preset Model"),
                            selection: Binding(
                                get: { geminiPresets.contains(snap.aiGeminiModel) ? snap.aiGeminiModel : "__custom__" },
                                set: { next in
                                    if next != "__custom__" {
                                        geminiModelDraft = next
                                        model.setAiGeminiModel(next)
                                    }
                                }
                            )
                        ) {
                            ForEach(geminiPresets, id: \.self) { m in
                                Text(m).tag(m)
                            }
                            Text(L10n.pick(isZh, "自定义…", "Custom…")).tag("__custom__")
                        }

                        HStack(spacing: MacSpacing.xs) {
                            TextField(
                                L10n.pick(isZh, "模型 ID", "Model ID"),
                                text: $geminiModelDraft
                            )
                            .textFieldStyle(.roundedBorder)
                            .onSubmit {
                                model.setAiGeminiModel(geminiModelDraft)
                            }
                            if geminiModelDraft != snap.aiGeminiModel {
                                Button(L10n.pick(isZh, "应用", "Apply")) {
                                    model.setAiGeminiModel(geminiModelDraft)
                                }
                                .controlSize(.small)
                            }
                        }

                        Picker(
                            L10n.pick(isZh, "输出分辨率", "Output Size"),
                            selection: Binding(
                                get: { snap.aiGeminiImageSize },
                                set: { model.setAiGeminiImageSize($0) }
                            )
                        ) {
                            Text("1K").tag("1K")
                            Text("2K").tag("2K")
                            Text("4K").tag("4K")
                        }
                        .pickerStyle(.segmented)

                        Toggle(
                            L10n.pick(isZh, "视觉思考 (Medium / 关闭为 Minimal)", "Visual Thinking (Medium; off = Minimal)"),
                            isOn: Binding(
                                get: { snap.aiGeminiThinking },
                                set: { model.setAiGeminiThinking($0) }
                            )
                        )

                        HStack(spacing: MacSpacing.xs) {
                            TextField(
                                L10n.pick(isZh, "Base URL", "Base URL"),
                                text: $geminiBaseUrlDraft
                            )
                            .textFieldStyle(.roundedBorder)
                            .onSubmit {
                                model.setAiGeminiBaseUrl(geminiBaseUrlDraft)
                            }
                            if geminiBaseUrlDraft != snap.aiGeminiBaseUrl {
                                Button(L10n.pick(isZh, "应用", "Apply")) {
                                    model.setAiGeminiBaseUrl(geminiBaseUrlDraft)
                                }
                                .controlSize(.small)
                            }
                        }

                        VStack(alignment: .leading, spacing: MacSpacing.xs) {
                            HStack {
                                Text(L10n.pick(isZh, "Gemini API 密钥", "Gemini API Key"))
                                Spacer()
                                keySourceBadge(source: snap.aiGeminiKeySource, isZh: isZh)
                            }

                            HStack(spacing: MacSpacing.xs) {
                                SecureField(
                                    L10n.pick(isZh, "输入 API Key 存入钥匙串…", "Enter API Key to store in Keychain…"),
                                    text: $geminiApiKeyDraft
                                )
                                .textFieldStyle(.roundedBorder)

                                Button(L10n.pick(isZh, "存入钥匙串", "Save to Keychain")) {
                                    let trimmed = geminiApiKeyDraft.trimmingCharacters(in: .whitespacesAndNewlines)
                                    guard !trimmed.isEmpty else { return }
                                    model.saveGeminiApiKey(trimmed)
                                    geminiApiKeyDraft = ""
                                }
                                .buttonStyle(.borderedProminent)
                                .controlSize(.small)
                                .disabled(geminiApiKeyDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                                if snap.aiGeminiKeySource == "keychain" {
                                    Button(L10n.pick(isZh, "移除", "Remove"), role: .destructive) {
                                        model.deleteGeminiApiKey()
                                    }
                                    .controlSize(.small)
                                }
                            }
                        }
                    } else {
                        HStack(spacing: MacSpacing.xs) {
                            TextField(
                                L10n.pick(isZh, "Codex 模型（留空使用默认）", "Codex Model (empty = default)"),
                                text: $codexModelDraft
                            )
                            .textFieldStyle(.roundedBorder)
                            .onSubmit {
                                model.setAiCodexModel(codexModelDraft)
                            }
                            if codexModelDraft != snap.aiCodexModel {
                                Button(L10n.pick(isZh, "应用", "Apply")) {
                                    model.setAiCodexModel(codexModelDraft)
                                }
                                .controlSize(.small)
                            }
                        }

                        HStack(spacing: MacSpacing.xs) {
                            TextField(
                                L10n.pick(isZh, "Codex 可执行文件路径（留空走 PATH）", "Codex Executable (empty = PATH)"),
                                text: $codexExecDraft
                            )
                            .textFieldStyle(.roundedBorder)
                            .onSubmit {
                                model.setAiCodexExecutable(codexExecDraft)
                            }
                            if codexExecDraft != snap.aiCodexExecutable {
                                Button(L10n.pick(isZh, "应用", "Apply")) {
                                    model.setAiCodexExecutable(codexExecDraft)
                                }
                                .controlSize(.small)
                            }
                        }
                    }
                }

                Section(L10n.pick(isZh, "清稿与预览选项", "Cleanup & Preview")) {
                    Picker(
                        L10n.pick(isZh, "默认线稿风格", "Default Line Style"),
                        selection: Binding(
                            get: { snap.aiLineStyle },
                            set: { model.setAiLineStyle($0) }
                        )
                    ) {
                        Text(L10n.pick(isZh, "赛璐璐闭合线 (Cel)", "Cel Closed")).tag("cel_closed")
                        Text(L10n.pick(isZh, "日漫张力线 (Manga)", "Manga Dynamic")).tag("manga_dynamic")
                        Text(L10n.pick(isZh, "铅笔素描感 (Sketch)", "Sketch Pencil")).tag("sketch_pencil")
                        Text(L10n.pick(isZh, "忠实保留手绘笔触", "Keep Hand-Drawn")).tag("keep_hand_drawn")
                    }

                    Toggle(
                        L10n.pick(isZh, "自动对齐偏移补偿 (Anti-Drift)", "Auto-Align Anti-Drift"),
                        isOn: Binding(
                            get: { snap.aiAutoAlign },
                            set: { model.setAiAutoAlign($0) }
                        )
                    )

                    Toggle(
                        L10n.pick(isZh, "矢量化后播放逐笔勾线动画", "Animate Stroke-by-Stroke Inking"),
                        isOn: Binding(
                            get: { snap.aiShowInkingAnimation },
                            set: { model.setAiShowInkingAnimation($0) }
                        )
                    )

                    Toggle(
                        L10n.pick(isZh, "采纳矢量结果时记录延时轨迹", "Record Vector Strokes in Timelapse"),
                        isOn: Binding(
                            get: { snap.aiTimelapseRecordStrokes },
                            set: { model.setAiTimelapseRecordStrokes($0) }
                        )
                    )
                }
            }

            RemoteHeadlessSettingsSection(model: model)
        }
        .formStyle(.grouped)
        .onAppear {
            syncDrafts()
            model.refreshAiCredentialStatus()
        }
        .onChange(of: snap.aiGeminiModel) { _, _ in syncDrafts() }
        .onChange(of: snap.aiGeminiBaseUrl) { _, _ in syncDrafts() }
        .onChange(of: snap.aiCodexModel) { _, _ in syncDrafts() }
        .onChange(of: snap.aiCodexExecutable) { _, _ in syncDrafts() }
    }

    @ViewBuilder
    private func keySourceBadge(source: String, isZh: Bool) -> some View {
        let (label, color): (String, Color) = switch source {
        case "keychain":
            (L10n.pick(isZh, "钥匙串已配置", "Keychain"), MacSurfaceRole.statusPositive)
        case "environment":
            (L10n.pick(isZh, "环境变量", "Environment"), .blue)
        default:
            (L10n.pick(isZh, "未配置", "Not Set"), .orange)
        }
        Text(label)
            .font(MacTypography.captionMedium)
            .foregroundStyle(color)
            .padding(.horizontal, 7)
            .padding(.vertical, 2)
            .background(color.opacity(0.14), in: Capsule())
    }
}

private struct RemoteHeadlessSettingsSection: View {
    var model: StudioModel
    @Bindable private var client = RemoteHeadlessClient.shared

    var body: some View {
        let isZh = model.isZh

        Section(L10n.pick(isZh, "Linux 无头远端节点（saier-studio serve）", "Linux Headless Node (saier-studio serve)")) {
            TextField(L10n.pick(isZh, "节点地址", "Endpoint URL"), text: $client.endpointURL)
                .textFieldStyle(.roundedBorder)
                .font(MacTypography.monoCode)

            SecureField(L10n.pick(isZh, "Bearer 令牌（留空则无鉴权）", "Bearer Token (optional on loopback)"), text: $client.bearerToken)
                .textFieldStyle(.roundedBorder)

            Text(
                L10n.pick(
                    isZh,
                    "推荐经 SSH 隧道连接：ssh -L 47393:127.0.0.1:47393 user@linux-host（绘画保持本地 Metal 零延迟）",
                    "Recommended via SSH tunnel: ssh -L 47393:127.0.0.1:47393 user@linux-host (local Metal painting stays zero-latency)"
                )
            )
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            HStack(spacing: MacSpacing.xs) {
                Button(
                    client.connected
                        ? L10n.pick(isZh, "刷新", "Refresh")
                        : L10n.pick(isZh, "连接", "Connect")
                ) {
                    Task { await client.connectAndRefresh(isZh: isZh, forcePreview: true) }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(client.isBusy)

                if client.connected {
                    Button(L10n.pick(isZh, "断开", "Disconnect")) {
                        client.disconnect()
                    }
                    .controlSize(.small)
                }

                Toggle(L10n.pick(isZh, "自动监听", "Auto-watch"), isOn: $client.autoWatch)
                    .toggleStyle(.checkbox)
                    .controlSize(.small)

                if client.isBusy {
                    ProgressView()
                        .controlSize(.small)
                }
            }

            if let error = client.errorMessage, !error.isEmpty {
                Text(error)
                    .font(MacTypography.caption)
                    .foregroundStyle(.red)
            } else if !client.statusMessage.isEmpty {
                Text(client.statusMessage)
                    .font(MacTypography.caption)
                    .foregroundStyle(client.connected ? MacSurfaceRole.statusPositive : .secondary)
            }

            if let st = client.status {
                Text(
                    "\(st.os)/\(st.arch) · \(st.gpuBackend) (\(st.gpuAdapter)) · \(st.canvasWidth)×\(st.canvasHeight) · \(st.layerCount)L · rev \(st.revision) · \(st.trajectoryStrokeCount) strokes"
                )
                .font(MacTypography.monoCode)
                .foregroundStyle(.secondary)

                if let preview = client.previewImage {
                    Image(nsImage: preview)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                        .frame(maxHeight: 140)
                        .clipShape(RoundedRectangle(cornerRadius: MacRadius.xs))
                        .overlay(
                            RoundedRectangle(cornerRadius: MacRadius.xs)
                                .strokeBorder(.quaternary, lineWidth: 1)
                        )
                }

                HStack(spacing: MacSpacing.xs) {
                    Button(L10n.pick(isZh, "推送当前画布到远端", "Push Canvas")) {
                        Task { await client.pushActiveCanvas(model: model) }
                    }
                    .controlSize(.small)
                    .disabled(client.isBusy)

                    Button(L10n.pick(isZh, "拉取远端到新标签页", "Pull to New Tab")) {
                        Task { await client.pullRemoteCanvasToNewTab(model: model) }
                    }
                    .controlSize(.small)
                    .disabled(client.isBusy)

                    if let review = client.reviewedProposal {
                        Button(L10n.pick(isZh, "采纳 Proposal", "Accept Proposal")) {
                            Task { await client.acceptProposal(review, isZh: isZh) }
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                        .disabled(client.isBusy)

                        Button(L10n.pick(isZh, "丢弃", "Discard")) {
                            Task { await client.discardProposal(review, isZh: isZh) }
                        }
                        .controlSize(.small)
                        .disabled(client.isBusy)
                    }
                }
            }
        }
    }
}

private struct ExtensionsAndUpdatesSettingsTab: View {
    var registry: WorkspaceRegistry
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let upd = registry.currentUpdateState

        Form {
            Section(L10n.pick(isZh, "软件更新", "Software Updates")) {
                LabeledContent(L10n.pick(isZh, "当前版本", "Current Version")) {
                    Text("v\(upd.currentVersion)")
                        .font(MacTypography.monoCode)
                }

                Toggle(
                    L10n.pick(isZh, "启动时自动检查更新", "Automatically check for updates on launch"),
                    isOn: Binding(
                        get: { upd.autoCheckUpdates },
                        set: { registry.setAutoCheckUpdatesAll($0) }
                    )
                )

                LabeledContent(L10n.pick(isZh, "更新状态", "Status")) {
                    updateStatusView(upd: upd, isZh: isZh)
                }

                if let err = upd.error, !err.isEmpty {
                    Text(err)
                        .font(MacTypography.caption)
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                        .textSelection(.enabled)
                }

                HStack(spacing: MacSpacing.sm) {
                    Button(L10n.pick(isZh, "检查更新", "Check Now")) {
                        registry.checkForUpdates()
                    }
                    .disabled(upd.isBusy)

                    UpdateActionButtons(registry: registry, update: upd, isZh: isZh)
                }
            }

            ExtensionsAndComponentsSettingsSection(registry: registry, model: model)
        }
        .formStyle(.grouped)
    }

    @ViewBuilder
    private func updateStatusView(upd: MacUpdateView, isZh: Bool) -> some View {
        switch upd.status {
        case "checking":
            HStack(spacing: MacSpacing.xs) {
                ProgressView()
                    .controlSize(.small)
                Text(L10n.pick(isZh, "正在检查更新…", "Checking for updates…"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
            }
        case "downloading", "verifying":
            UpdateDownloadProgressView(update: upd, isZh: isZh)
        case "up_to_date":
            Text(L10n.pick(isZh, "已是最新版本", "Up to date"))
                .font(MacTypography.captionMedium)
                .foregroundStyle(MacSurfaceRole.statusPositive)
        case "available":
            Text(upd.availableLabel(isZh: isZh))
                .font(MacTypography.captionMedium)
                .foregroundStyle(Color.accentColor)
        case "ready_to_install":
            Text(L10n.pick(isZh, "安装包已就绪", "Installer ready"))
                .font(MacTypography.captionMedium)
                .foregroundStyle(MacSurfaceRole.statusPositive)
        case "download_failed":
            Text(L10n.pick(isZh, "更新下载失败", "Update download failed"))
                .font(MacTypography.captionMedium)
                .foregroundStyle(MacSurfaceRole.statusWarning)
        case "failed":
            Text(L10n.pick(isZh, "检查更新失败", "Update check failed"))
                .font(MacTypography.captionMedium)
                .foregroundStyle(MacSurfaceRole.statusWarning)
        default:
            Text(L10n.pick(isZh, "就绪（旗舰 macOS 原生更新通道）", "Ready (Native macOS release channel)"))
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
        }
    }
}
