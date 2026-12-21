import AppKit
import SwiftUI
import YunleFeedback

struct SaierFeedbackSheet: View {
    private static let productId = "saier"
    private static let source = "saier-macos"

    @Environment(\.dismiss) private var dismiss
    let model: StudioModel

    @State private var category = "problem"
    @State private var message = ""
    @State private var contactChannel = "none"
    @State private var contactValue = ""
    @State private var attachDiagnostics = true
    @State private var diagnosticsJson = ""
    @State private var supportSession: SupportFeedbackAccess?
    @State private var receipt: SupportFeedbackReceipt?
    @State private var diagnosticsUploaded = false
    @State private var idempotencyKey = UUID().uuidString
    @State private var lastFingerprint = ""
    @State private var busy = false
    @State private var statusMessage: String?
    @State private var statusIsError = false
    @State private var copiedLink = false

    private let service = SupportFeedbackClient()

    private var isZh: Bool { model.isZh }
    private var appVersion: String {
        let snapVer = model.snapshot.update.currentVersion
        if !snapVer.isEmpty {
            return snapVer.trimmingCharacters(in: CharacterSet(charactersIn: "v"))
        }
        return (Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String) ?? "0.1.0"
    }
    private var canSubmit: Bool {
        let count = message.trimmingCharacters(in: .whitespacesAndNewlines).utf16.count
        return !busy && receipt == nil && (5...4000).contains(count)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text(model.feedbackPresetCrash ? L10n.pick(isZh, "反馈崩溃问题", "Report Crash") : L10n.pick(isZh, "反馈问题 / 联系支持中心", "Feedback & Support"))
                    .font(.headline)
                Spacer()
                Button(L10n.pick(isZh, "关闭", "Close")) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
            }

            if let receipt {
                VStack(alignment: .leading, spacing: 10) {
                    Label(L10n.pick(isZh, "反馈已提交至云乐坊支持中心", "Submitted to YunLeFun Support"), systemImage: "checkmark.circle.fill")
                        .font(.title3.weight(.semibold))
                        .foregroundStyle(.green)

                    Text(L10n.pick(isZh, "工单编号：\(receipt.ticketId ?? receipt.id)", "Ticket ID: \(receipt.ticketId ?? receipt.id)"))
                        .font(.system(.body, design: .monospaced))
                        .textSelection(.enabled)

                    if let url = SupportFeedbackClient.ticketURL(receipt, requiringGuestAccess: true) {
                        HStack(spacing: 10) {
                            Link(L10n.pick(isZh, "打开私密工单", "Open Private Ticket"), destination: url)
                                .buttonStyle(.borderedProminent)
                            Button(copiedLink ? L10n.pick(isZh, "已复制", "Copied") : L10n.pick(isZh, "复制链接", "Copy Link")) {
                                NSPasteboard.general.clearContents()
                                NSPasteboard.general.setString(url.absoluteString, forType: .string)
                                copiedLink = true
                            }
                            .buttonStyle(.bordered)
                        }
                        Text(L10n.pick(isZh, "请保存此私密工单链接以查看回复。任何持有链接的人都可以查看该工单，请勿公开转发。", "Save this private link to check replies. Anyone with the link can view this ticket."))
                            .font(.footnote)
                            .foregroundStyle(.secondary)
                    }

                    if attachDiagnostics && !diagnosticsUploaded && receipt.ticketId != nil {
                        Button(L10n.pick(isZh, "重试上传诊断日志", "Retry Diagnostics Upload")) {
                            Task { await retryDiagnosticsOnly() }
                        }
                        .disabled(busy)
                    }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .padding(.vertical, 8)
            } else {
                Form {
                    Picker(L10n.pick(isZh, "反馈类型", "Category"), selection: $category) {
                        Text(L10n.pick(isZh, "遇到问题（Bug / 崩溃 / 压感异常）", "Problem (Bug / Crash / Stylus)")).tag("problem")
                        Text(L10n.pick(isZh, "功能建议", "Feature Request")).tag("suggestion")
                        Text(L10n.pick(isZh, "其他", "Other")).tag("other")
                    }
                    .onChange(of: category) { _, next in
                        attachDiagnostics = (next == "problem")
                    }

                    VStack(alignment: .leading, spacing: 4) {
                        Text(L10n.pick(isZh, "问题描述（5–4000 字）", "Description (5–4000 chars)"))
                            .font(.subheadline)
                        TextEditor(text: $message)
                            .font(.body)
                            .frame(minHeight: 110, maxHeight: 180)
                            .overlay(RoundedRectangle(cornerRadius: 6).stroke(Color.secondary.opacity(0.25)))
                        HStack {
                            Spacer()
                            Text("\(message.trimmingCharacters(in: .whitespacesAndNewlines).count) / 4000")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                    }

                    HStack(spacing: 8) {
                        Picker(L10n.pick(isZh, "联系方式（选填）", "Contact (Optional)"), selection: $contactChannel) {
                            Text(L10n.pick(isZh, "不留联系方式", "None")).tag("none")
                            Text(L10n.pick(isZh, "邮箱", "Email")).tag("email")
                            Text(L10n.pick(isZh, "微信", "WeChat")).tag("wechat")
                        }
                        .frame(maxWidth: 210)
                        if contactChannel != "none" {
                            TextField(L10n.pick(isZh, "用于回访处理进展", "For follow-up replies"), text: $contactValue)
                        }
                    }

                    Toggle(L10n.pick(isZh, "自动附带脱敏后的应用错误日志与设备诊断（不含画作内容）", "Attach redacted error logs & device diagnostics (no artwork data)"), isOn: $attachDiagnostics)

                    if attachDiagnostics && !diagnosticsJson.isEmpty {
                        DisclosureGroup(L10n.pick(isZh, "查看即将附带的诊断信息预览", "Preview Diagnostics Payload")) {
                            ScrollView {
                                Text(diagnosticsJson)
                                    .font(.system(.caption2, design: .monospaced))
                                    .textSelection(.enabled)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                            }
                            .frame(maxHeight: 130)
                        }
                    }
                }
                .formStyle(.grouped)

                HStack {
                    Link(
                        L10n.pick(isZh, "改用网页支持中心", "Open Support Website"),
                        destination: SupportFeedbackClient.webSupportURL(
                            product: Self.productId,
                            intent: "ticket",
                            source: Self.source,
                            appVersion: appVersion,
                            errorCode: model.feedbackPresetCrash ? "desktop_crash" : nil
                        )
                    )
                    .font(.footnote)

                    Spacer()

                    if busy {
                        ProgressView()
                            .controlSize(.small)
                    }

                    Button(L10n.pick(isZh, "提交反馈", "Submit Feedback")) {
                        Task { await submit() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(!canSubmit)
                }
            }

            if let statusMessage {
                Text(statusMessage)
                    .font(.footnote)
                    .foregroundStyle(statusIsError ? Color.red : Color.secondary)
            }
        }
        .padding(18)
        .frame(width: 540, height: 520)
        .onAppear {
            diagnosticsJson = model.collectDiagnosticsV2Json(version: appVersion)
            if model.feedbackPresetCrash, let summary = model.snapshot.pendingCrashSummary, !summary.isEmpty, message.isEmpty {
                message = L10n.pick(isZh, "软件上次异常退出：\n\(summary)\n\n操作步骤：\n", "Previous session crashed:\n\(summary)\n\nSteps:\n")
            }
        }
    }

    @MainActor
    private func submit() async {
        busy = true
        statusMessage = nil
        statusIsError = false
        defer { busy = false }

        do {
            let trimmed = message.trimmingCharacters(in: .whitespacesAndNewlines)
            let trimmedContact = contactValue.trimmingCharacters(in: .whitespacesAndNewlines)
            let contact: SupportFeedbackSubmission.Contact? = (contactChannel != "none" && !trimmedContact.isEmpty)
                ? SupportFeedbackSubmission.Contact(channel: contactChannel, value: trimmedContact)
                : nil
            let fingerprint = "\(category)|\(trimmed)|\(contactChannel)|\(trimmedContact)"
            if lastFingerprint != fingerprint {
                idempotencyKey = UUID().uuidString
                lastFingerprint = fingerprint
            }
            if supportSession == nil {
                supportSession = try await service.connectGuest()
            }
            guard let supportSession else { return }

            let payload = SupportFeedbackSubmission(
                product: Self.productId,
                category: category,
                description: trimmed,
                contact: contact,
                context: .init(source: Self.source, version: appVersion)
            )
            let created = try await service.submit(payload, key: idempotencyKey, access: supportSession)
            receipt = created
            if model.feedbackPresetCrash {
                model.dismissCrashNotice()
            }

            if attachDiagnostics, let ticketId = created.ticketId, !diagnosticsJson.isEmpty {
                do {
                    try await service.attachDiagnosticsJSON(Data(diagnosticsJson.utf8), ticketID: ticketId, access: supportSession)
                    diagnosticsUploaded = true
                    statusMessage = L10n.pick(isZh, "反馈与脱敏诊断日志已成功发送。", "Feedback and diagnostics submitted.")
                } catch {
                    statusIsError = true
                    statusMessage = L10n.pick(isZh, "工单已创建，但诊断日志上传未完成，可点击「重试上传诊断日志」。", "Ticket created, but diagnostics upload failed. You can retry.")
                }
            }
        } catch {
            statusIsError = true
            statusMessage = error.localizedDescription
            model.recordLog(level: "warn", source: "support.submit", message: error.localizedDescription)
        }
    }

    @MainActor
    private func retryDiagnosticsOnly() async {
        guard let supportSession, let ticketId = receipt?.ticketId, !diagnosticsJson.isEmpty else { return }
        busy = true
        statusMessage = nil
        statusIsError = false
        defer { busy = false }
        do {
            try await service.attachDiagnosticsJSON(Data(diagnosticsJson.utf8), ticketID: ticketId, access: supportSession)
            diagnosticsUploaded = true
            statusMessage = L10n.pick(isZh, "诊断日志已附带至工单。", "Diagnostics attached to ticket.")
        } catch {
            statusIsError = true
            statusMessage = error.localizedDescription
        }
    }
}
