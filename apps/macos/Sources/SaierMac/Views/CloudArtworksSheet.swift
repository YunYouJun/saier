import Foundation
import SwiftUI

struct CloudArtworksSheet: View {
    var model: StudioModel
    var account: SaierAccountStore
    var cloudArtworks: SaierCloudArtworkStore
    @Environment(\.dismiss) private var dismiss

    @State private var uploadTitleDraft: String = ""
    @State private var includeTimelapse: Bool = false
    @State private var pendingRenameID: String? = nil
    @State private var renameDraft: String = ""
    @State private var pendingDeleteID: String? = nil
    @State private var openingItemID: String? = nil
    @State private var localValidationError: String? = nil

    var body: some View {
        let isZh = model.isZh

        VStack(alignment: .leading, spacing: MacSpacing.md) {
            header(isZh: isZh)
            providerSelector(isZh: isZh)
            Divider()

            let availability = cloudArtworks.availability(for: cloudArtworks.selectedProviderID)
            switch availability {
            case .requiresBuildEntitlement:
                buildUnavailableCard(isZh: isZh)
            case .requiresPlatformSignIn:
                signInPromptCard(isZh: isZh)
            case .membershipChecking:
                membershipCheckingCard(isZh: isZh)
            case .membershipUnavailable:
                membershipUnavailableCard(isZh: isZh)
            case .requiresActiveMembership:
                membershipRequiredCard(isZh: isZh)
            case .notConfigured:
                providerNotConfiguredCard(isZh: isZh)
            case .available:
                if !cloudArtworks.isConnected {
                    connectStorageCard(isZh: isZh)
                } else {
                    connectedContent(isZh: isZh)
                }
            }

            if let errorText = resolvedErrorText(isZh: isZh) {
                HStack(spacing: MacSpacing.xs) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    Text(errorText)
                        .font(MacTypography.caption)
                        .foregroundStyle(.primary)
                        .fixedSize(horizontal: false, vertical: true)
                    Spacer()
                    Button(L10n.pick(isZh, "忽略", "Dismiss")) {
                        localValidationError = nil
                        cloudArtworks.clearFailure()
                    }
                    .controlSize(.small)
                }
                .padding(MacSpacing.sm)
                .background(MacSurfaceRole.statusWarning.opacity(0.12), in: RoundedRectangle(cornerRadius: MacRadius.md))
            }

            Spacer(minLength: 0)
        }
        .padding(MacSpacing.lg)
        .frame(width: 660, height: 560)
        .preferredColorScheme(model.preferredColorScheme)
        .onAppear {
            if uploadTitleDraft.isEmpty {
                let raw = model.snapshot.tabs.first(where: { $0.active })?.title ?? model.documentTitle
                uploadTitleDraft = SaierCloudArtworkStore.displayArtworkName(raw)
            }
            if account.status == .authenticated && cloudArtworks.isConnected && !cloudArtworks.phase.isBusy {
                Task { await cloudArtworks.refreshFiles() }
            }
        }
    }

    private func header(isZh: Bool) -> some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                Text(L10n.pick(isZh, "云端画稿库 (.saier)", "Cloud Artworks (.saier)"))
                    .font(MacTypography.panelTitle)
                Text(L10n.pick(
                    isZh,
                    "主动上传当前画布的紧凑单文件 .saier 快照，或在新标签页打开云端画稿。",
                    "Manually upload a compact single-file .saier snapshot, or open a cloud artwork in a new tab."
                ))
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
            }
            Spacer()
            Button(L10n.close(isZh: isZh)) {
                dismiss()
            }
            .keyboardShortcut(.cancelAction)
        }
    }

    private func providerSelector(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            Picker(
                L10n.pick(isZh, "云存储服务", "Cloud Provider"),
                selection: Binding(
                    get: { cloudArtworks.selectedProviderID },
                    set: { next in
                        cloudArtworks.selectProvider(next)
                        if cloudArtworks.availability(for: next) == .available,
                           cloudArtworks.isProviderConnected(next),
                           cloudArtworks.files.isEmpty,
                           !cloudArtworks.phase.isBusy
                        {
                            Task { await cloudArtworks.refreshFiles() }
                        }
                    }
                )
            ) {
                ForEach(cloudArtworks.providers) { provider in
                    let label = isZh ? provider.zhName : provider.enName
                    let suffix = provider.requiresActiveMembership
                        ? " · \(L10n.pick(isZh, "会员", "Member"))"
                        : ""
                    Text(label + suffix).tag(provider.id)
                }
            }
            .pickerStyle(.segmented)
            .disabled(cloudArtworks.phase.isBusy)

            Text(isZh ? cloudArtworks.selectedProvider.zhSubtitle : cloudArtworks.selectedProvider.enSubtitle)
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
        }
    }

    private func buildUnavailableCard(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            Text(L10n.pick(isZh, "当前构建未启用云乐坊登录与云空间", "YunLeFun sign-in and cloud storage are unavailable in this build"))
                .font(MacTypography.controlStrong)
            Text(L10n.pick(
                isZh,
                "未配置 webcredentials:saier.yunle.fun 关联域名的本地构建保留纯本地绘画与磁盘保存功能；请使用正式签名版使用云画稿同步。",
                "Builds without the webcredentials:saier.yunle.fun Associated Domains entitlement run strictly offline. Use a signed release build to connect cloud storage."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func signInPromptCard(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            Text(L10n.pick(isZh, "登录云乐坊账号后可使用云画稿空间", "Sign in with YunLeFun to access Cloud Artworks"))
                .font(MacTypography.controlStrong)
            Text(L10n.pick(
                isZh,
                "登录后系统仅确认您的身份；云端文件访问还需单独授权。",
                "Signing in identifies your account; cloud file storage requires its own explicit authorization."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            HStack {
                if account.phase == .authorizing {
                    Button(L10n.pick(isZh, "取消登录", "Cancel Sign In")) {
                        account.cancelSignIn()
                    }
                } else {
                    Button(L10n.pick(isZh, "登录云乐坊", "Sign In with YunLeFun")) {
                        Task { await account.signIn() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(account.phase != .idle)
                }
            }
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func membershipRequiredCard(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            Text(L10n.pick(isZh, "连接外部云盘需要有效云乐坊会员", "Active YunLeFun Membership Required"))
                .font(MacTypography.controlStrong)
            Text(L10n.pick(
                isZh,
                "Google Drive 等外部云盘仅对云乐坊有效会员开放；您仍可免费使用「云乐坊云盘 (COS)」通用配额，或开通/续费后刷新会员状态。",
                "External providers like Google Drive are available exclusively to active YunLeFun members. YunLeFun Cloud (COS) remains available with your universal quota."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            HStack(spacing: MacSpacing.sm) {
                Button {
                    Task { await account.refreshMembership() }
                } label: {
                    Label(L10n.pick(isZh, "刷新会员状态", "Refresh Membership"), systemImage: "arrow.clockwise")
                }
                .buttonStyle(.borderedProminent)
                .disabled(account.isRefreshingMembership)

                Button(L10n.pick(isZh, "切换到云乐坊云盘", "Switch to YunLeFun Cloud")) {
                    cloudArtworks.selectProvider(.yunlefunStorage)
                }
                .disabled(cloudArtworks.phase.isBusy)
            }
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func membershipCheckingCard(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            HStack(spacing: MacSpacing.xs) {
                ProgressView().controlSize(.small)
                Text(L10n.pick(isZh, "正在核验云乐坊会员状态…", "Verifying YunLeFun membership…"))
                    .font(MacTypography.controlStrong)
            }
            Text(L10n.pick(
                isZh,
                "外部云盘连接需确认会员有效性；若您之前已连接，本地凭据将被安全保留。",
                "External cloud access waits for membership verification; any existing credentials remain safely preserved."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            Button(L10n.pick(isZh, "切换到云乐坊云盘", "Switch to YunLeFun Cloud")) {
                cloudArtworks.selectProvider(.yunlefunStorage)
            }
            .disabled(cloudArtworks.phase.isBusy)
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func membershipUnavailableCard(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            Text(L10n.pick(isZh, "暂时无法验证云乐坊会员状态", "Unable to verify YunLeFun membership right now"))
                .font(MacTypography.controlStrong)
            Text(L10n.pick(
                isZh,
                "网络异常或服务端繁忙时我们不会清除您的外部云盘授权；请重试刷新，或先使用「云乐坊云盘 (COS)」。",
                "Your external cloud authorization is preserved during transient outages. Retry verification or use YunLeFun Cloud (COS) meanwhile."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            HStack(spacing: MacSpacing.sm) {
                Button {
                    Task { await account.refreshMembership() }
                } label: {
                    Label(L10n.pick(isZh, "重试刷新会员状态", "Retry Verification"), systemImage: "arrow.clockwise")
                }
                .buttonStyle(.borderedProminent)
                .disabled(account.isRefreshingMembership)

                Button(L10n.pick(isZh, "切换到云乐坊云盘", "Switch to YunLeFun Cloud")) {
                    cloudArtworks.selectProvider(.yunlefunStorage)
                }
                .disabled(cloudArtworks.phase.isBusy)
            }
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func providerNotConfiguredCard(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            Text(L10n.pick(isZh, "当前构建尚未配置此外部云盘连接器", "External Cloud Connector Not Configured"))
                .font(MacTypography.controlStrong)
            Text(L10n.pick(
                isZh,
                "会员资格已就绪，但当前应用构建未填入 Google Drive OAuth 客户端配置；您可以先使用「云乐坊云盘 (COS)」同步画稿。",
                "Your membership is active, but Google Drive OAuth client settings are not bundled in this build. Use YunLeFun Cloud (COS) in the meantime."
            ))
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            Button(L10n.pick(isZh, "使用云乐坊云盘 (COS)", "Use YunLeFun Cloud (COS)")) {
                cloudArtworks.selectProvider(.yunlefunStorage)
            }
            .buttonStyle(.borderedProminent)
            .disabled(cloudArtworks.phase.isBusy)
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func connectStorageCard(isZh: Bool) -> some View {
        let isCOS = cloudArtworks.selectedProviderID == .yunlefunStorage
        return VStack(alignment: .leading, spacing: MacSpacing.sm) {
            Text(
                cloudArtworks.needsReauth
                    ? L10n.pick(isZh, "云空间授权已过期，请重新授权", "Cloud storage authorization expired")
                    : (isCOS
                        ? L10n.pick(isZh, "尚未授权云乐坊云盘 (COS)", "YunLeFun Cloud (COS) Not Connected")
                        : L10n.pick(isZh, "尚未连接 Google Drive", "Google Drive Not Connected"))
            )
            .font(MacTypography.controlStrong)

            Text(
                isCOS
                    ? L10n.pick(
                        isZh,
                        "复用同一云乐坊客户端进行独立存储授权，走您的云乐坊通用会员云盘额度（支持服务端配额动态上限）。",
                        "Uses your saier-macos client for isolated storage authorization and your universal YunLeFun membership quota."
                    )
                    : L10n.pick(
                        isZh,
                        "使用独立的 Google OAuth（drive.file 最小权限），仅访问云绘创建的 .saier 文件，不与云乐坊令牌混用。",
                        "Uses isolated Google OAuth (drive.file scope) limited to .saier artworks created by Saier."
                    )
            )
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)

            HStack(spacing: MacSpacing.sm) {
                if cloudArtworks.phase == .connecting {
                    ProgressView().controlSize(.small)
                    Button(L10n.cancel(isZh: isZh)) {
                        cloudArtworks.cancelConnectStorage()
                    }
                } else {
                    Button(
                        cloudArtworks.needsReauth
                            ? L10n.pick(isZh, "重新授权云空间", "Reconnect Cloud Storage")
                            : (isCOS
                                ? L10n.pick(isZh, "连接云乐坊云盘", "Connect YunLeFun Cloud")
                                : L10n.pick(isZh, "连接 Google Drive", "Connect Google Drive"))
                    ) {
                        Task { await cloudArtworks.connectStorage() }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(cloudArtworks.phase.isBusy || cloudArtworks.isPausedForAccountSwitch)
                }
            }
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    @ViewBuilder
    private func connectedContent(isZh: Bool) -> some View {
        quotaToolbar(isZh: isZh)
        uploadSection(isZh: isZh)
        artworksListSection(isZh: isZh)
    }

    private func quotaToolbar(isZh: Bool) -> some View {
        let isCOS = cloudArtworks.selectedProviderID == .yunlefunStorage
        return HStack(spacing: MacSpacing.sm) {
            VStack(alignment: .leading, spacing: 4) {
                if let q = cloudArtworks.quotaSummary {
                    let planLabel: String = {
                        if q.isUniversalYunlefunQuota {
                            return q.membershipIsActive
                                ? L10n.pick(isZh, "云乐坊通用会员额度", "Universal Member Quota")
                                : L10n.pick(isZh, "云乐坊通用云盘额度", "Universal Cloud Quota")
                        }
                        return isZh ? cloudArtworks.selectedProvider.zhName : cloudArtworks.selectedProvider.enName
                    }()
                    let limitNote = q.singleFileLimitBytes.map { " · \(L10n.pick(isZh, "单文件上限", "Max File")) \(Self.formatBytes($0))" } ?? ""
                    if q.quotaBytes > 0 {
                        Text("\(planLabel) · \(L10n.pick(isZh, "已用", "Used")) \(Self.formatBytes(q.usedBytes)) / \(Self.formatBytes(q.quotaBytes)) · \(L10n.pick(isZh, "可用", "Available")) \(Self.formatBytes(q.availableBytes))\(limitNote)")
                            .font(MacTypography.captionMedium)
                        ProgressView(
                            value: min(1.0, Double(q.usedBytes) / Double(q.quotaBytes))
                        )
                        .controlSize(.small)
                    } else {
                        Text("\(planLabel) · \(L10n.pick(isZh, "已用", "Used")) \(Self.formatBytes(q.usedBytes))\(limitNote)")
                            .font(MacTypography.captionMedium)
                    }
                } else {
                    let subtitle = isCOS
                        ? L10n.pick(
                            isZh,
                            "云乐坊通用空间 · 点击刷新同步配额与单文件上限",
                            "Universal YunLeFun Quota · Refresh to load limits"
                        )
                        : L10n.pick(
                            isZh,
                            "Google Drive · 点击刷新加载云端画稿",
                            "Google Drive · Refresh to load artworks"
                        )
                    Text(subtitle)
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                }
            }
            Spacer()
            Button {
                Task { await cloudArtworks.refreshFiles() }
            } label: {
                Label(L10n.pick(isZh, "刷新", "Refresh"), systemImage: "arrow.clockwise")
            }
            .disabled(cloudArtworks.phase.isBusy)

            Button(L10n.pick(isZh, "断开授权", "Disconnect")) {
                Task { await cloudArtworks.disconnectProvider(cloudArtworks.selectedProviderID) }
            }
            .disabled(cloudArtworks.phase.isBusy)
        }
        .padding(MacSpacing.sm)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func uploadSection(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            HStack(spacing: MacSpacing.sm) {
                TextField(
                    L10n.pick(isZh, "云端画稿名称", "Cloud Artwork Name"),
                    text: $uploadTitleDraft
                )
                .textFieldStyle(.roundedBorder)
                .disabled(cloudArtworks.phase.isBusy)

                Button {
                    Task { await performUploadCurrentCanvas(isZh: isZh) }
                } label: {
                    Label(
                        cloudArtworks.phase == .uploading || cloudArtworks.phase == .finalizing
                            ? L10n.pick(isZh, "正在上传…", "Uploading…")
                            : L10n.pick(isZh, "上传当前画稿", "Upload Current"),
                        systemImage: "icloud.and.arrow.up"
                    )
                }
                .buttonStyle(.borderedProminent)
                .disabled(cloudArtworks.phase.isBusy)
            }

            HStack {
                Toggle(
                    L10n.pick(isZh, "包含延时摄影与运笔轨迹（体积更大）", "Include timelapse & stroke trajectory (larger file)"),
                    isOn: Binding(
                        get: { includeTimelapse },
                        set: { includeTimelapse = $0 }
                    )
                )
                .controlSize(.small)
                .font(MacTypography.caption)
                .disabled(cloudArtworks.phase.isBusy)

                Spacer()

                if cloudArtworks.phase == .uploading {
                    ProgressView(value: cloudArtworks.uploadProgress)
                        .frame(width: 90)
                        .controlSize(.small)
                    Button(L10n.cancel(isZh: isZh)) {
                        cloudArtworks.cancelActiveTransfer()
                    }
                    .controlSize(.small)
                } else if cloudArtworks.phase == .downloading {
                    ProgressView(value: cloudArtworks.downloadProgress)
                        .frame(width: 90)
                        .controlSize(.small)
                    Button(L10n.cancel(isZh: isZh)) {
                        cloudArtworks.cancelActiveTransfer()
                    }
                    .controlSize(.small)
                }
            }
        }
        .padding(MacSpacing.sm)
        .background(MacSurfaceRole.controlWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
    }

    private func artworksListSection(isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            Text(L10n.pick(isZh, "最近云端画稿", "Recent Cloud Artworks"))
                .font(MacTypography.sectionHeader)
                .foregroundStyle(.secondary)

            if cloudArtworks.files.isEmpty {
                VStack(spacing: MacSpacing.xs) {
                    Image(systemName: "icloud")
                        .font(.system(size: 24))
                        .foregroundStyle(.secondary)
                    Text(
                        cloudArtworks.phase == .loading
                            ? L10n.pick(isZh, "正在加载云端画稿…", "Loading cloud artworks…")
                            : L10n.pick(isZh, "暂无云端画稿", "No cloud artworks yet")
                    )
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, minHeight: 170)
                .background(MacSurfaceRole.textWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
            } else {
                ScrollView {
                    LazyVStack(spacing: 0) {
                        ForEach(cloudArtworks.files) { item in
                            artworkRow(item, isZh: isZh)
                            Divider()
                        }
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: 240)
                .background(MacSurfaceRole.textWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.md))
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.md)
                        .strokeBorder(.primary.opacity(0.1), lineWidth: 0.5)
                )
            }
        }
    }

    private func artworkRow(_ item: SaierCloudArtworkItem, isZh: Bool) -> some View {
        HStack(spacing: MacSpacing.sm) {
            Image(systemName: "doc.richtext")
                .foregroundStyle(.secondary)

            VStack(alignment: .leading, spacing: 2) {
                if pendingRenameID == item.id {
                    TextField(
                        L10n.pick(isZh, "画稿名称", "Artwork Name"),
                        text: $renameDraft
                    )
                    .textFieldStyle(.roundedBorder)
                    .onSubmit {
                        submitRename(item)
                    }
                    .onExitCommand {
                        pendingRenameID = nil
                        renameDraft = ""
                    }
                } else {
                    Text(item.name)
                        .font(MacTypography.controlCompact)
                        .lineLimit(1)
                }
                Text("\(Self.formatBytes(item.sizeBytes)) · \(Self.formatDate(item.updatedAt))")
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
            }

            Spacer()

            if pendingRenameID == item.id {
                Button(L10n.save(isZh: isZh)) {
                    submitRename(item)
                }
                .controlSize(.small)
                .disabled(cloudArtworks.phase.isBusy)

                Button(L10n.cancel(isZh: isZh)) {
                    pendingRenameID = nil
                    renameDraft = ""
                }
                .controlSize(.small)
            } else {
                Button(L10n.pick(isZh, "重命名", "Rename")) {
                    pendingDeleteID = nil
                    pendingRenameID = item.id
                    renameDraft = item.name
                }
                .controlSize(.small)
                .disabled(cloudArtworks.phase.isBusy)

                Button {
                    Task { await openArtwork(item, isZh: isZh) }
                } label: {
                    if openingItemID == item.id {
                        ProgressView().controlSize(.small)
                    } else {
                        Text(L10n.pick(isZh, "打开", "Open"))
                    }
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(cloudArtworks.phase.isBusy)

                if pendingDeleteID == item.id {
                    Button(L10n.pick(isZh, "确认删除", "Confirm Delete"), role: .destructive) {
                        pendingDeleteID = nil
                        Task { await cloudArtworks.deleteArtwork(item) }
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(.red)
                    .controlSize(.small)
                    .disabled(cloudArtworks.phase.isBusy)
                } else {
                    Button(L10n.pick(isZh, "删除", "Delete"), role: .destructive) {
                        pendingRenameID = nil
                        pendingDeleteID = item.id
                    }
                    .controlSize(.small)
                    .disabled(cloudArtworks.phase.isBusy)
                }
            }
        }
        .padding(.horizontal, MacSpacing.sm)
        .padding(.vertical, MacSpacing.xs)
    }

    private func submitRename(_ item: SaierCloudArtworkItem) {
        let next = renameDraft.trimmingCharacters(in: .whitespacesAndNewlines)
        pendingRenameID = nil
        renameDraft = ""
        guard !next.isEmpty, next != item.name else { return }
        Task { await cloudArtworks.renameArtwork(item, newName: next) }
    }

    private func performUploadCurrentCanvas(isZh: Bool) async {
        localValidationError = nil
        guard let export = model.exportCloudSnapshot(includeTimelapse: includeTimelapse) else {
            localValidationError = L10n.pick(isZh, "导出当前画布快照失败。", "Failed to export current canvas snapshot.")
            return
        }
        defer {
            if !export.stagingDir.isEmpty {
                try? FileManager.default.removeItem(atPath: export.stagingDir)
            }
        }
        guard export.ok else {
            localValidationError = export.error ?? L10n.pick(isZh, "导出当前画布快照失败。", "Failed to export current canvas snapshot.")
            return
        }
        let targetName = uploadTitleDraft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
            ? export.suggestedTitle
            : uploadTitleDraft
        _ = await cloudArtworks.uploadArtwork(from: export, displayName: targetName)
    }

    private func openArtwork(_ item: SaierCloudArtworkItem, isZh: Bool) async {
        localValidationError = nil
        openingItemID = item.id
        defer { openingItemID = nil }
        do {
            let tempURL = try await cloudArtworks.downloadArtwork(item)
            defer {
                try? FileManager.default.removeItem(at: tempURL.deletingLastPathComponent())
            }
            if model.openCloudProjectSnapshot(at: tempURL, title: item.name, openInNewTab: true) {
                dismiss()
            } else {
                localValidationError = L10n.pick(isZh, "云端画稿文件格式不受支持或已损坏。", "The cloud artwork file is invalid or unsupported.")
            }
        } catch {
            // Store already captures `cloudArtworks.failure`.
        }
    }

    private func resolvedErrorText(isZh: Bool) -> String? {
        if let localValidationError, !localValidationError.isEmpty {
            return localValidationError
        }
        guard let failure = cloudArtworks.failure else { return nil }
        switch failure {
        case .build:
            return L10n.pick(isZh, "当前构建未配置关联域名，无法使用云画稿空间。", "This build lacks Associated Domains for cloud storage.")
        case .platformSignInRequired:
            return L10n.pick(isZh, "请先登录云乐坊账号。", "Please sign in with your YunLeFun account first.")
        case .storageNotConnected:
            return L10n.pick(isZh, "请先连接云乐坊云画稿空间。", "Please connect YunLeFun Cloud Storage first.")
        case .accountMismatch:
            return L10n.pick(isZh, "授权的文件账号与当前登录账号不一致，已拒绝保存授权；请使用同一账号重新授权。", "Authorized storage account does not match your signed-in account. Please authorize with the same account.")
        case .reauthRequired:
            return L10n.pick(isZh, "云画稿空间授权已失效，请重新授权。", "Cloud storage authorization expired. Please reconnect.")
        case .membershipRequired:
            return L10n.pick(isZh, "该外部云盘服务仅限云乐坊有效会员使用。", "This external cloud provider requires an active YunLeFun membership.")
        case .providerNotConfigured:
            return L10n.pick(isZh, "当前构建尚未配置此外部云盘连接器，请先使用云乐坊云盘 (COS)。", "This external cloud connector is not configured in this build. Please use YunLeFun Cloud (COS).")
        case .pausedForAccountSwitch:
            return L10n.pick(isZh, "正在切换账号，云端同步已暂停。", "Cloud sync is paused while switching accounts.")
        case .quotaExceeded:
            return L10n.pick(isZh, "云空间剩余容量不足，请清理旧画稿或升级会员空间。", "Insufficient cloud storage quota.")
        case .tooLarge:
            return L10n.pick(
                isZh,
                "画稿超过当前单文件上限（\(Self.formatBytes(cloudArtworks.effectiveMaxBytes))）；可尝试取消勾选延时摄影与轨迹后再上传。",
                "Artwork exceeds the \(Self.formatBytes(cloudArtworks.effectiveMaxBytes)) single-file limit. Try disabling timelapse & trajectory."
            )
        case .network:
            return L10n.pick(isZh, "网络连接失败，请稍后重试。", "Network request failed. Please try again.")
        case .storageUnavailable:
            return L10n.pick(isZh, "云画稿服务暂时不可用，请稍后重试。", "Cloud artwork storage is temporarily unavailable.")
        case .invalidProject:
            return L10n.pick(isZh, "画稿文件格式校验失败，未导入画布。", "Artwork file validation failed.")
        case .downloadFailed:
            return L10n.pick(isZh, "下载云端画稿失败，请重试。", "Failed to download cloud artwork.")
        case .renameFailed:
            return L10n.pick(isZh, "重命名云端画稿失败。", "Failed to rename cloud artwork.")
        case .deleteFailed:
            return L10n.pick(isZh, "删除云端画稿失败。", "Failed to delete cloud artwork.")
        case .signOutFailed:
            return L10n.pick(isZh, "本机云存储凭据尚未清除，请解锁钥匙串后重试。", "Storage credentials remain on this Mac. Unlock Keychain and retry.")
        case .cancelled:
            return L10n.pick(isZh, "已取消本次传输。", "Transfer cancelled.")
        }
    }

    static func formatDate(_ date: Date) -> String {
        let fmt = DateFormatter()
        fmt.dateStyle = .medium
        fmt.timeStyle = .short
        return fmt.string(from: date)
    }

    static func formatBytes(_ bytes: Int64) -> String {
        if bytes < 1024 {
            return "\(bytes) B"
        }
        let units = ["KiB", "MiB", "GiB"]
        var value = Double(bytes) / 1024.0
        var unit = units[0]
        for idx in 1..<units.count where value >= 1024.0 {
            value /= 1024.0
            unit = units[idx]
        }
        return value >= 10 ? "\(Int(value.rounded())) \(unit)" : String(format: "%.1f %@", value, unit)
    }
}
