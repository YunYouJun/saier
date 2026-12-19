import SwiftUI

struct OperationAssistantView: View {
    var model: StudioModel
    @Environment(\.dismiss) private var dismiss
    @State private var confirmation: OperationMenu?
    @State private var selectedID: String?
    @State private var recentIDs = RecentOperations.read()
    @State private var question = ""
    @State private var suggestions: [OperationHelpTopic] = []
    @State private var feedback: String?
    @State private var lookup: Task<Void, Never>?
    @State private var hasKey = false
    @State private var keyInput = ""
    @State private var keyError: String?

    static func title(isZh: Bool) -> String { L10n.pick(isZh, "操作助手", "Operation Assistant") }

    private var isZh: Bool { model.isZh }
    private var query: String { question.trimmingCharacters(in: .whitespacesAndNewlines) }

    private func dispatchMenu(_ command: OperationMenu) {
        model.pendingOperation = command
        dismiss()
    }

    private func run(_ topic: OperationHelpTopic) {
        guard topic.canRun else { return }
        cancelLookup()
        if let execute = topic.execute {
            let operation = topic.actionLabel?(model) ?? topic.copy(isZh: isZh).title
            if execute(model) {
                RecentOperations.record(topic.id)
                recentIDs = RecentOperations.read()
                selectedID = topic.id
                feedback = L10n.pick(isZh, "已执行「\(operation)」。", "Ran \(operation).")
            } else {
                feedback = L10n.pick(isZh, "当前无法执行该操作。", "This operation is currently unavailable.")
            }
        } else if let command = topic.command {
            if command.requiresConfirmation {
                confirmation = command
            } else {
                dispatchMenu(command)
            }
        }
    }

    var body: some View {
        let index = model.operationIndex ?? .standard
        let recent = query.isEmpty ? index.recent(recentIDs) : []
        let topics = recent.isEmpty ? index.search(query, suggestions: suggestions) : recent
        let selected = topics.selection(from: selectedID)
        VStack(alignment: .leading, spacing: MacSpacing.md) {
            Text(Self.title(isZh: isZh))
                .font(MacTypography.panelTitle)
                .accessibilityAddTraits(.isHeader)

            OperationSearchField(
                text: $question,
                placeholder: L10n.pick(isZh, "例如：画布旋转了，怎么回正？", "Try: How do I straighten my canvas?"),
                label: L10n.pick(isZh, "搜索操作", "Search operations"),
                move: { selectedID = topics.selection(from: selectedID, moving: $0)?.id },
                submit: { if let selected { run(selected) } },
                cancel: { dismiss() }
            )

            if !recent.isEmpty {
                Text(L10n.pick(isZh, "最近使用", "Recently Used"))
                    .font(MacTypography.captionMedium)
            }
            ScrollViewReader { proxy in
                ScrollView {
                    LazyVStack(alignment: .leading, spacing: MacSpacing.md) {
                        if OperationIndex.requestsGridDrawing(query) {
                            Text(L10n.pick(isZh, "参考网格只用于预览。助手暂不支持将网格画入图层。", "The reference grid is a preview. Drawing it onto a layer is currently unsupported."))
                                .foregroundStyle(.secondary)
                        } else if topics.isEmpty {
                            Text(L10n.pick(isZh, "没有找到相关操作。可以换个关键词，或问 DeepSeek。", "No matching operations. Try a different keyword or ask DeepSeek."))
                                .foregroundStyle(.secondary)
                        }
                        ForEach(topics) { topic in
                            resultRow(topic)
                                .padding(MacSpacing.xs)
                                .background(selected?.id == topic.id ? Color.accentColor.opacity(0.14) : .clear,
                                            in: RoundedRectangle(cornerRadius: MacRadius.sm))
                                .accessibilityAddTraits(selected?.id == topic.id ? .isSelected : [])
                                .id(topic.id)
                            Divider()
                        }
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.trailing, MacSpacing.xs)
                }
                .onChange(of: selected?.id) { _, id in
                    if let id { proxy.scrollTo(id) }
                }
            }
            .frame(height: 224)
            .id(query)

            if let feedback {
                Text(feedback)
                    .font(MacTypography.captionMedium)
            }

            providerSettings

            HStack {
                if lookup != nil {
                    ProgressView().controlSize(.small)
                    Button(L10n.pick(isZh, "停止查询", "Stop Lookup")) { cancelLookup() }
                } else {
                    Button(L10n.pick(isZh, "问 DeepSeek", "Ask DeepSeek")) { askDeepSeek() }
                        .disabled(!hasKey || query.isEmpty)
                }
                Spacer()
                Button(L10n.pick(isZh, "关闭", "Close")) { dismiss() }
                    .keyboardShortcut(.cancelAction)
            }
        }
        .padding(MacSpacing.lg)
        .frame(width: 520)
        .onAppear {
            hasKey = DeepSeekKeychain.read() != nil
        }
        .onChange(of: question) { _, _ in
            selectedID = nil
            cancelLookup()
            suggestions = []
            feedback = nil
        }
        .alert(confirmation?.path.joined(separator: " → ") ?? "",
               isPresented: Binding(get: { confirmation != nil }, set: { if !$0 { confirmation = nil } }),
               presenting: confirmation) { command in
            Button(L10n.pick(isZh, "取消", "Cancel"), role: .cancel) {}
            Button(L10n.pick(isZh, "确认执行", "Confirm"), role: .destructive) {
                dispatchMenu(command)
            }
        }
        .onDisappear { cancelLookup() }
    }

    private func resultRow(_ topic: OperationHelpTopic) -> some View {
        HStack(alignment: .top, spacing: MacSpacing.md) {
            VStack(alignment: .leading, spacing: MacSpacing.xxs) {
                Text(topic.menuPath(isZh: isZh))
                    .font(MacTypography.captionMedium)
                if !topic.copy(isZh: isZh).details.isEmpty {
                    Text(topic.copy(isZh: isZh).details)
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)

            if !topic.shortcut.isEmpty {
                Text(topic.shortcut).font(MacTypography.monoValue)
            }
            if topic.execute != nil || topic.command != nil {
                let label = topic.actionLabel?(model) ?? L10n.pick(isZh, "执行", "Run")
                Button(label) { run(topic) }
                    .disabled(topic.command?.enabled == false)
                    .accessibilityLabel("\(label) \(topic.copy(isZh: isZh).title)")
            }
        }
    }

    private var providerSettings: some View {
        DisclosureGroup(L10n.pick(isZh, "配置 DeepSeek", "Configure DeepSeek")) {
            VStack(alignment: .leading, spacing: MacSpacing.sm) {
                Text(L10n.pick(isZh, "点击「问 DeepSeek」会向 DeepSeek Flash 发送问题和内置操作条目。API Key 存在系统钥匙串。", "Ask DeepSeek sends your question and the built-in operation entries to DeepSeek Flash. The API key is stored in Keychain."))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                HStack {
                    SecureField(hasKey ? L10n.pick(isZh, "输入新 API Key", "Enter a new API key") : "DeepSeek API Key", text: $keyInput)
                        .textFieldStyle(.roundedBorder)
                    Button(L10n.pick(isZh, "存入钥匙串", "Save to Keychain")) {
                        let key = keyInput.trimmingCharacters(in: .whitespacesAndNewlines)
                        if !key.contains(where: \.isWhitespace), DeepSeekKeychain.save(key) {
                            hasKey = true
                            keyInput = ""
                            keyError = nil
                        } else {
                            keyError = L10n.pick(isZh, "无法保存 API Key，请检查密钥和钥匙串访问权限。", "Could not save the API key. Check the key and Keychain access.")
                        }
                    }
                    .disabled(keyInput.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)

                    if hasKey {
                        Button(L10n.pick(isZh, "移除密钥", "Remove Key")) {
                            if DeepSeekKeychain.remove() {
                                cancelLookup()
                                hasKey = false
                                keyInput = ""
                                keyError = nil
                            } else {
                                keyError = L10n.pick(isZh, "无法从钥匙串移除 API Key。", "Could not remove the API key from Keychain.")
                            }
                        }
                    }
                }
                if let keyError {
                    Text(keyError)
                        .font(MacTypography.caption)
                        .foregroundStyle(MacSurfaceRole.statusDanger)
                }
            }
            .padding(.top, MacSpacing.xs)
        }
    }

    private func cancelLookup() {
        lookup?.cancel()
        lookup = nil
    }

    private func askDeepSeek() {
        let submitted = query
        guard !submitted.isEmpty, lookup == nil else { return }
        guard submitted.utf8.count <= 2000 else {
            feedback = L10n.pick(isZh, "请缩短问题再试。", "Shorten your question and try again.")
            return
        }
        guard let key = DeepSeekKeychain.read() else {
            hasKey = false
            feedback = L10n.pick(isZh, "请在「配置 DeepSeek」中保存 API Key。", "Save your API key under Configure DeepSeek.")
            return
        }

        feedback = nil
        lookup = Task {
            defer { if !Task.isCancelled { lookup = nil } }
            do {
                let suggested = try await DeepSeekOperationLookup.suggestions(for: submitted, key: key, isZh: isZh)
                guard !Task.isCancelled, query == submitted else { return }
                suggestions = suggested
                feedback = suggested.isEmpty
                    ? L10n.pick(isZh, "DeepSeek 没有找到对应的内置操作。", "DeepSeek found no matching built-in operation.")
                    : nil
            } catch {
                guard !Task.isCancelled, query == submitted else { return }
                switch error as? DeepSeekOperationLookup.LookupError {
                case .rejected(401), .rejected(403):
                    feedback = L10n.pick(isZh, "DeepSeek 拒绝了请求，请检查 API Key。", "DeepSeek rejected the request. Check your API key.")
                case .rejected(402):
                    feedback = L10n.pick(isZh, "DeepSeek 账户余额不足。", "The DeepSeek account has insufficient balance.")
                case .rejected(429):
                    feedback = L10n.pick(isZh, "DeepSeek 请求过于频繁，请稍后再试。", "DeepSeek is rate-limiting requests. Try again shortly.")
                default:
                    feedback = L10n.pick(isZh, "DeepSeek 查询失败，仍可使用本地搜索。", "DeepSeek lookup failed. Local search is still available.")
                }
            }
        }
    }
}

// Handle editing commands after the input method has had a chance to consume the key.
private struct OperationSearchField: NSViewRepresentable {
    @Binding var text: String
    let placeholder: String
    let label: String
    let move: (Int) -> Void
    let submit: () -> Void
    let cancel: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSTextField {
        let field = NSTextField()
        field.bezelStyle = .roundedBezel
        field.usesSingleLineMode = true
        field.delegate = context.coordinator
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        DispatchQueue.main.async { [weak field] in
            field?.window?.makeFirstResponder(field)
        }
        return field
    }

    func updateNSView(_ field: NSTextField, context: Context) {
        context.coordinator.parent = self
        field.placeholderString = placeholder
        field.setAccessibilityLabel(label)
        if field.stringValue != text && field.currentEditor() == nil {
            field.stringValue = text
        }
    }

    final class Coordinator: NSObject, NSTextFieldDelegate {
        var parent: OperationSearchField

        init(_ parent: OperationSearchField) { self.parent = parent }

        func controlTextDidChange(_ notification: Notification) {
            guard let field = notification.object as? NSTextField else { return }
            parent.text = field.stringValue
        }

        func control(_ control: NSControl, textView: NSTextView, doCommandBy command: Selector) -> Bool {
            guard !textView.hasMarkedText() else { return false }
            switch command {
            case #selector(NSResponder.moveUp(_:)): parent.move(-1)
            case #selector(NSResponder.moveDown(_:)): parent.move(1)
            case #selector(NSResponder.insertNewline(_:)): parent.submit()
            case #selector(NSResponder.cancelOperation(_:)): parent.cancel()
            default: return false
            }
            return true
        }
    }
}
