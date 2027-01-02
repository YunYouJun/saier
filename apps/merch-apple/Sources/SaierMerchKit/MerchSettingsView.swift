import SwiftUI

/// Native cross-platform preferences view for YunMerch (`Settings` window on macOS, sheet on iOS).
///
/// - macOS: a classic toolbar-tab Settings window (`⌘,`). Each tab declares its own height so the
///   window resizes per tab like Finder / Xcode Settings. The selected tab lives in
///   `MerchPreferencesStore.settingsTab`, so other surfaces (e.g. the AI assistant) can deep-link.
/// - iOS / iPadOS: a single grouped `Form` in a sheet that scrolls to the requested section.
public struct MerchSettingsView: View {
    @Bindable public var bridge: MerchEngineBridge
    public var onReplayHelpGuide: (() -> Void)?

    @Environment(\.dismiss) private var dismiss
    @State private var apiKey = ""
    @State private var baseURL = MerchAIKeychain.defaultBaseURL
    @State private var modelName = MerchAIKeychain.defaultModel
    @State private var hasStoredKey = false
    @State private var statusMessage: String?
    @State private var statusIsError = false
    @State private var showResetConfirmation = false

    #if os(macOS)
    private static let paneWidth: CGFloat = 560
    #endif

    public init(
        bridge: MerchEngineBridge,
        onReplayHelpGuide: (() -> Void)? = nil
    ) {
        self.bridge = bridge
        self.onReplayHelpGuide = onReplayHelpGuide
    }

    private var appVersion: String {
        let info = Bundle.main.infoDictionary
        let short = info?["CFBundleShortVersionString"] as? String ?? "0.1"
        if let build = info?["CFBundleVersion"] as? String, build != short {
            return "\(short) (\(build))"
        }
        return short
    }

    public var body: some View {
        #if os(macOS)
        TabView(selection: Binding(
            get: { bridge.preferences.settingsTab },
            set: { bridge.preferences.settingsTab = $0 }
        )) {
            settingsPane(height: 500) {
                appearanceSection
                feedbackSection
                guidesSection
                aboutSection
                resetSection
            }
            .tabItem { Label(MerchSettingsTab.general.titleZh, systemImage: MerchSettingsTab.general.systemImage) }
            .tag(MerchSettingsTab.general)

            settingsPane(height: 420) {
                preflightSection
                importDefaultsSection
                videoExportSection
            }
            .tabItem { Label(MerchSettingsTab.export.titleZh, systemImage: MerchSettingsTab.export.systemImage) }
            .tag(MerchSettingsTab.export)

            settingsPane(height: 440) {
                aiCloudSection
            }
            .tabItem { Label(MerchSettingsTab.ai.titleZh, systemImage: MerchSettingsTab.ai.systemImage) }
            .tag(MerchSettingsTab.ai)
        }
        .onAppear(perform: reloadAICredentials)
        .confirmationDialog("恢复所有默认设置？", isPresented: $showResetConfirmation) {
            resetConfirmationActions
        } message: {
            resetConfirmationMessage
        }
        #else
        NavigationStack {
            ScrollViewReader { proxy in
                Form {
                    appearanceSection.id(MerchSettingsTab.general)
                    feedbackSection
                    guidesSection
                    preflightSection.id(MerchSettingsTab.export)
                    importDefaultsSection
                    videoExportSection
                    aiCloudSection.id(MerchSettingsTab.ai)
                    aboutSection
                    resetSection
                }
                .onAppear {
                    let target = bridge.preferences.settingsTab
                    guard target != .general else { return }
                    Task { @MainActor in
                        withAnimation { proxy.scrollTo(target, anchor: .top) }
                    }
                }
                .onDisappear {
                    // iOS uses the tab only as a one-shot scroll anchor; the gear opens at the top.
                    bridge.preferences.settingsTab = .general
                }
            }
            .navigationTitle("设置")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                }
            }
        }
        .preferredColorScheme(bridge.preferredColorScheme)
        .onAppear(perform: reloadAICredentials)
        .confirmationDialog("恢复所有默认设置？", isPresented: $showResetConfirmation, titleVisibility: .visible) {
            resetConfirmationActions
        } message: {
            resetConfirmationMessage
        }
        #endif
    }

    #if os(macOS)
    /// One grouped-form pane with a fixed height: the Settings window animates to each tab's size,
    /// and only rubber-bands when content actually overflows.
    private func settingsPane(height: CGFloat, @ViewBuilder content: () -> some View) -> some View {
        Form(content: content)
            .formStyle(.grouped)
            .scrollBounceBehavior(.basedOnSize)
            .frame(width: Self.paneWidth, height: height)
    }
    #endif

    // MARK: - General & Appearance

    private var appearanceSection: some View {
        Section {
            Picker("界面外观", selection: Binding(
                get: { bridge.appearanceMode },
                set: { bridge.setAppearanceMode($0) }
            )) {
                ForEach(MerchAppearanceMode.allCases) { mode in
                    Text(mode.shortLabelZh).tag(mode)
                }
            }
            .pickerStyle(.segmented)
        } header: {
            Text("外观")
        } footer: {
            Text("跟随系统时自动在雾白工作台与夜间灯箱之间切换；也可以固定为浅色或深色。")
        }
    }

    private var feedbackSection: some View {
        Section {
            Toggle("互动音效", isOn: Binding(
                get: { bridge.preferences.soundFeedbackEnabled },
                set: { bridge.setSoundFeedbackEnabled($0) }
            ))
            #if os(iOS)
            Toggle("触感反馈", isOn: Binding(
                get: { bridge.preferences.hapticsFeedbackEnabled },
                set: { bridge.setHapticsFeedbackEnabled($0) }
            ))
            #endif
        } header: {
            Text("互动反馈")
        } footer: {
            #if os(iOS)
            Text("拨动吧唧、摇摇乐与撕膜等动态试玩时播放材质音效与触感。")
            #else
            Text("拨动吧唧、摇摇乐与撕膜等动态试玩时播放材质音效。")
            #endif
        }
    }

    private var guidesSection: some View {
        Section {
            Toggle("显示操作手势提示气泡", isOn: Binding(
                get: { bridge.preferences.showGestureGuides },
                set: { bridge.preferences.showGestureGuides = $0 }
            ))

            LabeledContent {
                Button("重置") {
                    bridge.preferences.resetGuides()
                }
                .disabled(bridge.preferences.learnedGuideKeys.isEmpty)
            } label: {
                Text("已学会的提示")
                Text(bridge.preferences.learnedGuideKeys.isEmpty
                    ? "暂无，所有提示都会再次出现"
                    : "已隐藏 \(bridge.preferences.learnedGuideKeys.count) 项，重置后会再次出现")
            }

            LabeledContent {
                Button("播放") { replayHelpGuide() }
            } label: {
                Text("30 秒送印引导")
                Text("选模板 → 导图 → 预览 → 送印")
            }
        } header: {
            Text("提示与引导")
        }
    }

    private var aboutSection: some View {
        Section("关于云打样") {
            LabeledContent("应用", value: "云打样 · YunMerch")
            LabeledContent("版本", value: appVersion)
        }
    }

    private var resetSection: some View {
        Section {
            Button("恢复默认设置…", role: .destructive) {
                showResetConfirmation = true
            }
        } footer: {
            Text("恢复外观、反馈、提示与导出相关的默认值；不会清除钥匙串中的 AI 凭据。")
        }
    }

    @ViewBuilder
    private var resetConfirmationActions: some View {
        Button("恢复默认设置", role: .destructive) {
            bridge.resetPreferencesToDefaults()
        }
        Button("取消", role: .cancel) {}
    }

    private var resetConfirmationMessage: Text {
        Text("外观将恢复为「跟随系统」，已学会的提示会重新出现。")
    }

    private func replayHelpGuide() {
        if let onReplayHelpGuide {
            onReplayHelpGuide()
            return
        }
        #if os(macOS)
        // Close the Settings window so the guide sheet on the workspace window is front & key.
        dismiss()
        #endif
        bridge.openHelpGuide()
    }

    // MARK: - Print & Export

    private var preflightSection: some View {
        Section {
            Toggle("导出印刷稿前检查提醒", isOn: Binding(
                get: { bridge.preferences.preflightGateOnPrintExport },
                set: { bridge.preferences.preflightGateOnPrintExport = $0 }
            ))
        } header: {
            Text("印前保护")
        } footer: {
            Text("开启后，当分辨率、出血或安全区存在提醒项时，导出印刷稿 PNG（含 ⌘E）前会先弹出印前检查确认。")
        }
    }

    private var importDefaultsSection: some View {
        Section {
            Picker("构图适配", selection: Binding(
                get: { bridge.preferences.defaultImportFitMode },
                set: { bridge.preferences.defaultImportFitMode = $0 }
            )) {
                ForEach(MerchImportFitMode.allCases) { mode in
                    Text(mode.labelZh).tag(mode)
                }
            }

            Picker("自动补出血", selection: Binding(
                get: { bridge.preferences.defaultBleedFillMode },
                set: { bridge.preferences.defaultBleedFillMode = $0 }
            )) {
                ForEach(MerchDefaultBleedFill.allCases) { mode in
                    Text(mode.labelZh).tag(mode)
                }
            }
        } header: {
            Text("导入图片默认行为")
        } footer: {
            Text("仅对之后新导入的图片生效，不会改动当前稿件。")
        }
    }

    private var videoExportSection: some View {
        Section {
            Toggle("动态视频附带合成音效轨", isOn: Binding(
                get: { bridge.preferences.includeAudioInVideoExport },
                set: { bridge.preferences.includeAudioInVideoExport = $0 }
            ))
        } header: {
            Text("视频导出")
        } footer: {
            Text("为 6 秒互动动态 MP4 合成 48 kHz AAC 材质音效。")
        }
    }

    // MARK: - AI Assistant

    private var aiCloudSection: some View {
        Section {
            LabeledContent("当前模式") {
                HStack(spacing: 6) {
                    Circle()
                        .fill(hasStoredKey ? Color.green : Color.secondary.opacity(0.45))
                        .frame(width: 8, height: 8)
                    Text(hasStoredKey ? "云端模型 + 本地规则" : "仅本地离线规则")
                }
            }

            LabeledContent("快速填入") {
                HStack(spacing: 8) {
                    Button("DeepSeek") {
                        applyPreset(baseURL: "https://api.deepseek.com/chat/completions", model: "deepseek-chat", name: "DeepSeek")
                    }
                    Button("OpenAI") {
                        applyPreset(baseURL: "https://api.openai.com/v1/chat/completions", model: "gpt-4o-mini", name: "OpenAI")
                    }
                }
                #if os(macOS)
                .controlSize(.small)
                #endif
            }

            SecureField("API Key", text: $apiKey, prompt: Text(hasStoredKey ? "已保存（输入新 Key 可覆盖）" : "sk-…"))
                .autocorrectionDisabled()
            TextField("服务地址", text: $baseURL, prompt: Text(MerchAIKeychain.defaultBaseURL))
                .autocorrectionDisabled()
                #if os(iOS)
                .textContentType(.URL)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                #endif
            TextField("模型", text: $modelName, prompt: Text(MerchAIKeychain.defaultModel))
                .autocorrectionDisabled()
                #if os(iOS)
                .textInputAutocapitalization(.never)
                #endif

            HStack {
                if let statusMessage {
                    Label(statusMessage, systemImage: statusIsError ? "exclamationmark.triangle.fill" : "checkmark.circle")
                        .font(.caption)
                        .foregroundStyle(statusIsError ? Color.orange : Color.secondary)
                        .lineLimit(2)
                }
                Spacer()
                if hasStoredKey {
                    Button("清除 Key", role: .destructive) {
                        clearAICredentials()
                    }
                }
                Button("保存到钥匙串") {
                    saveAICredentials()
                }
                .buttonStyle(.borderedProminent)
                #if os(macOS)
                .keyboardShortcut(.defaultAction)
                #endif
            }
        } header: {
            Text("云端模型配置（可选）")
        } footer: {
            Text("不配置 API Key 也可正常使用本地离线规则引擎。凭据仅保存在系统钥匙串（Keychain）中，支持 DeepSeek 与 OpenAI 兼容接口。")
        }
    }

    private func applyPreset(baseURL: String, model: String, name: String) {
        self.baseURL = baseURL
        modelName = model
        statusIsError = false
        statusMessage = "已填入 \(name) 默认配置，点击「保存到钥匙串」生效。"
    }

    private func reloadAICredentials() {
        hasStoredKey = (MerchAIKeychain.read(account: "api_key") ?? "").isEmpty == false
        baseURL = MerchAIKeychain.read(account: "base_url") ?? MerchAIKeychain.defaultBaseURL
        modelName = MerchAIKeychain.read(account: "model") ?? MerchAIKeychain.defaultModel
    }

    private func saveAICredentials() {
        let trimmedKey = apiKey.trimmingCharacters(in: .whitespacesAndNewlines)
        let trimmedURL = baseURL.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedURL = trimmedURL.isEmpty ? MerchAIKeychain.defaultBaseURL : trimmedURL
        let trimmedModel = modelName.trimmingCharacters(in: .whitespacesAndNewlines)
        let resolvedModel = trimmedModel.isEmpty ? MerchAIKeychain.defaultModel : trimmedModel

        guard let url = URL(string: resolvedURL),
              let scheme = url.scheme?.lowercased(), scheme == "https" || scheme == "http",
              url.host?.isEmpty == false else {
            statusIsError = true
            statusMessage = "服务地址无效，请填写完整的 https:// 接口地址。"
            return
        }

        var ok = true
        if !trimmedKey.isEmpty {
            ok = MerchAIKeychain.save(account: "api_key", value: trimmedKey) && ok
        }
        ok = MerchAIKeychain.save(account: "base_url", value: resolvedURL) && ok
        ok = MerchAIKeychain.save(account: "model", value: resolvedModel) && ok

        baseURL = resolvedURL
        modelName = resolvedModel
        if ok { apiKey = "" }
        hasStoredKey = (MerchAIKeychain.read(account: "api_key") ?? "").isEmpty == false
        statusIsError = !ok
        statusMessage = if !ok {
            "写入钥匙串失败，请检查系统钥匙串权限后重试。"
        } else if hasStoredKey {
            "已保存到系统钥匙串。"
        } else {
            "已保存服务地址与模型（尚未写入 API Key）。"
        }
        NotificationCenter.default.post(name: .merchAIConfigDidChange, object: nil)
    }

    private func clearAICredentials() {
        _ = MerchAIKeychain.remove(account: "api_key")
        apiKey = ""
        hasStoredKey = false
        statusIsError = false
        statusMessage = "已清除云端 API Key，切换回仅本地离线规则模式。"
        NotificationCenter.default.post(name: .merchAIConfigDidChange, object: nil)
    }
}
