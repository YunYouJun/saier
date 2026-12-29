import SwiftUI

/// Native Liquid Glass AI Operations command palette (`⌘K`) supporting instant offline
/// natural-language control and optional DeepSeek / OpenAI-compatible cloud planning.
public struct MerchAIAssistantView: View {
    @Bindable public var bridge: MerchEngineBridge
    public var onExport: ((String) -> Void)?
    public var onOpenPreflight: (() -> Void)?
    public var onOpenSettings: (() -> Void)?
    public var onRecordExecuted: ((MerchAIExecutionRecord) -> Void)?

    @Environment(\.dismiss) private var dismiss
    #if os(macOS)
    @Environment(\.openSettings) private var openSettings
    #endif
    @State private var promptText = ""
    @State private var records: [MerchAIExecutionRecord] = []
    @State private var isThinking = false
    @State private var errorMessage: String?
    @State private var baseURL = MerchAIKeychain.defaultBaseURL
    @State private var modelName = MerchAIKeychain.defaultModel
    @State private var hasStoredKey = false

    public init(
        bridge: MerchEngineBridge,
        onExport: ((String) -> Void)? = nil,
        onOpenPreflight: (() -> Void)? = nil,
        onOpenSettings: (() -> Void)? = nil,
        onRecordExecuted: ((MerchAIExecutionRecord) -> Void)? = nil
    ) {
        self.bridge = bridge
        self.onExport = onExport
        self.onOpenPreflight = onOpenPreflight
        self.onOpenSettings = onOpenSettings
        self.onRecordExecuted = onRecordExecuted
    }

    public var body: some View {
        NavigationStack {
            VStack(alignment: .leading, spacing: MerchSpacing.md) {
                promptInputBar
                quickPromptStrip

                Divider()

                resultsArea

                Divider()

                aiSettingsFooter
            }
            .padding(MerchSpacing.lg)
            .navigationTitle("AI 操作助手")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { dismiss() }
                }
            }
        }
        #if os(macOS)
        .frame(minWidth: 500, idealWidth: 540, minHeight: 420, idealHeight: 500)
        #endif
        .onAppear(perform: reloadAIConfig)
        .onReceive(NotificationCenter.default.publisher(for: .merchAIConfigDidChange)) { _ in
            reloadAIConfig()
        }
    }

    private var promptInputBar: some View {
        HStack(spacing: MerchSpacing.sm) {
            Image(systemName: "sparkles")
                .foregroundStyle(.tint)
                .font(.body.weight(.semibold))

            TextField("例如：换成15cm立牌，开启镭射烫金，切到3D样机", text: $promptText)
                .textFieldStyle(.plain)
                .onSubmit { runLocalOrCloud() }

            if !promptText.isEmpty {
                Button {
                    promptText = ""
                } label: {
                    Image(systemName: "xmark.circle.fill")
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
            }

            if isThinking {
                ProgressView()
                    .controlSize(.small)
            } else {
                Button {
                    runLocalOrCloud()
                } label: {
                    Image(systemName: "arrow.up.circle.fill")
                        .font(.title3)
                }
                .buttonStyle(.plain)
                .foregroundStyle(promptText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? .secondary : Color.accentColor)
                .disabled(promptText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
        }
        .padding(.horizontal, MerchSpacing.md)
        .padding(.vertical, 10)
        .merchGlassSurface(in: Capsule(), interactive: true)
    }

    private var quickPromptStrip: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: MerchSpacing.xs) {
                ForEach(MerchAIAgent.quickPrompts) { qp in
                    Button {
                        promptText = qp.prompt
                        runLocal(prompt: qp.prompt)
                    } label: {
                        Label(qp.title, systemImage: qp.symbol)
                            .font(.caption.weight(.medium))
                            .padding(.horizontal, 10)
                            .padding(.vertical, 6)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
            }
        }
        .rightScrollEdgeFade(width: 28)
    }

    private var resultsArea: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: MerchSpacing.sm) {
                if let errorMessage {
                    HStack(spacing: MerchSpacing.xs) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .foregroundStyle(.orange)
                        Text(errorMessage)
                            .font(.caption)
                    }
                    .padding(MerchSpacing.sm)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: MerchRadius.sm))
                }

                if records.isEmpty {
                    VStack(alignment: .leading, spacing: MerchSpacing.xs) {
                        Text("本地离线引擎已就绪")
                            .font(.subheadline.weight(.semibold))
                        Text("无需联网即可组合执行模板切换、尺寸规格、烫印/镭射工艺、图片缩放旋转、摊位海报、印前诊断与导出；配置 DeepSeek / OpenAI 兼容 API Key 后可处理更自由的表达。")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    .padding(.vertical, MerchSpacing.sm)
                } else {
                    ForEach(records) { record in
                        recordCard(record)
                    }
                }

                if hasStoredKey && !promptText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty && !isThinking {
                    Button {
                        Task { await runCloud(prompt: promptText) }
                    } label: {
                        Label("用云端模型解析当前指令", systemImage: "cloud.bolt")
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
        }
    }

    private func recordCard(_ record: MerchAIExecutionRecord) -> some View {
        VStack(alignment: .leading, spacing: MerchSpacing.xs) {
            HStack {
                Text(record.prompt)
                    .font(.caption.weight(.semibold))
                    .lineLimit(2)
                Spacer()
                Text(record.usedCloudLLM ? "云端模型" : "本地解析")
                    .font(.caption2)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.accentColor.opacity(0.12), in: Capsule())
            }

            if record.steps.isEmpty {
                Text(record.summary)
                    .font(.caption)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(Array(record.steps.enumerated()), id: \.offset) { _, step in
                    HStack(spacing: 6) {
                        Image(systemName: "checkmark.circle.fill")
                            .font(.caption2)
                            .foregroundStyle(.green)
                        Text(step)
                            .font(.caption)
                    }
                }
            }

            HStack {
                if let pf = record.preflightSummary {
                    Text(pf)
                        .font(.caption2)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                if record.undoStepsCount > 0 {
                    Button("撤销本次操作") {
                        MerchAIAgent.undoLast(steps: record.undoStepsCount, on: bridge)
                    }
                    .font(.caption2)
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                }
            }
        }
        .padding(MerchSpacing.sm)
        .background(Color.secondary.opacity(0.07), in: RoundedRectangle(cornerRadius: MerchRadius.md))
    }

    private var aiSettingsFooter: some View {
        HStack(spacing: MerchSpacing.sm) {
            Circle()
                .fill(hasStoredKey ? Color.green : Color.secondary.opacity(0.45))
                .frame(width: 7, height: 7)
            Text(hasStoredKey ? "已配置云端模型（\(modelName)）" : "本地离线规则模式")
                .font(.caption)
                .foregroundStyle(.secondary)
                .lineLimit(1)
            Spacer()
            Button {
                openAISettings()
            } label: {
                Label("前往设置配置…", systemImage: "gearshape")
            }
            #if os(macOS)
            .buttonStyle(.link)
            .help("在设置窗口的「AI 助手」标签中配置云端模型 (⌘,)")
            #endif
            .font(.caption)
        }
    }

    /// Deep-links to the AI tab of Settings.
    /// - macOS: keeps this sheet (and the typed prompt) open and brings the Settings window to front;
    ///   the footer refreshes via `.merchAIConfigDidChange` once credentials are saved.
    /// - iOS: dismisses this sheet, then the workspace presents the Settings sheet scrolled to AI.
    private func openAISettings() {
        bridge.preferences.settingsTab = .ai
        #if os(macOS)
        openSettings()
        #else
        if let onOpenSettings {
            onOpenSettings()
        } else {
            dismiss()
        }
        #endif
    }

    private func reloadAIConfig() {
        hasStoredKey = (MerchAIKeychain.read(account: "api_key") ?? "").isEmpty == false
        baseURL = MerchAIKeychain.read(account: "base_url") ?? MerchAIKeychain.defaultBaseURL
        modelName = MerchAIKeychain.read(account: "model") ?? MerchAIKeychain.defaultModel
    }

    // MARK: - Execution

    private func runLocalOrCloud() {
        let p = promptText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !p.isEmpty else { return }
        errorMessage = nil

        let actions = MerchAIAgent.planLocally(prompt: p, state: bridge.state, templates: bridge.templates)
        if !actions.isEmpty {
            let record = MerchAIAgent.execute(
                prompt: p,
                actions: actions,
                on: bridge,
                onExport: onExport,
                onOpenPreflight: onOpenPreflight
            )
            records.insert(record, at: 0)
            onRecordExecuted?(record)
            promptText = ""
        } else if hasStoredKey {
            Task { await runCloud(prompt: p) }
        } else {
            let record = MerchAIAgent.execute(prompt: p, actions: [], on: bridge)
            records.insert(record, at: 0)
        }
    }

    private func runLocal(prompt: String) {
        errorMessage = nil
        let actions = MerchAIAgent.planLocally(prompt: prompt, state: bridge.state, templates: bridge.templates)
        let record = MerchAIAgent.execute(
            prompt: prompt,
            actions: actions,
            on: bridge,
            onExport: onExport,
            onOpenPreflight: onOpenPreflight
        )
        records.insert(record, at: 0)
        onRecordExecuted?(record)
        promptText = ""
    }

    private func runCloud(prompt: String) async {
        guard let key = MerchAIKeychain.read(account: "api_key"), !key.isEmpty else {
            errorMessage = "尚未配置云端 API Key。"
            return
        }
        isThinking = true
        errorMessage = nil
        defer { isThinking = false }

        do {
            let (summary, commands) = try await MerchAIAgent.planWithLLM(
                prompt: prompt,
                bridge: bridge,
                apiKey: key,
                baseURL: baseURL,
                model: modelName
            )
            let record = MerchAIAgent.executeValidatedCommands(
                prompt: prompt,
                summary: summary,
                commands: commands,
                on: bridge
            )
            records.insert(record, at: 0)
            onRecordExecuted?(record)
            promptText = ""
        } catch {
            errorMessage = error.localizedDescription
        }
    }
}
