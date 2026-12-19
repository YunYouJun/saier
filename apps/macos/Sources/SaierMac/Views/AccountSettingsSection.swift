import SwiftUI
import YunleAccountUI
import YunleAuth

struct AccountSettingsSection: View {
    let account: SaierAccountStore
    let isZh: Bool

    var body: some View {
        Section(L10n.pick(isZh, "云乐坊账号", "YunLeFun Account")) {
            YunleAccountSummaryRow(
                title: account.displayName ?? (account.status == .guest
                    ? L10n.pick(isZh, "游客", "Guest")
                    : L10n.pick(isZh, "云乐坊用户", "YunLeFun User")),
                subtitle: subtitle,
                isAuthenticated: account.status == .authenticated,
                isBusy: account.phase != .idle
            )
            if let issue = account.issue {
                Text(message(for: issue))
                    .foregroundStyle(.secondary)
                    .font(MacTypography.caption)
                    .fixedSize(horizontal: false, vertical: true)
            }
            if account.phase == .authorizing {
                Button(L10n.pick(isZh, "取消登录", "Cancel Sign In")) { account.cancelSignIn() }
            } else if account.issue == .signOut {
                Button(L10n.pick(isZh, "重试退出本机", "Retry Local Sign Out")) {
                    Task { await account.signOut() }
                }
                .disabled(account.phase != .idle)
            } else if account.issue != .build {
                HStack {
                    Button(signInTitle) { Task { await account.signIn() } }
                        .buttonStyle(.borderedProminent)
                        .disabled(account.phase != .idle)
                    if account.status == .authenticated || account.issue == .storage {
                        Button(L10n.pick(isZh, "刷新", "Refresh")) { Task { await account.restore() } }
                            .disabled(account.phase != .idle)
                    }
                    Spacer()
                    if account.status != .guest {
                        Button(L10n.pick(isZh, "退出本机", "Sign Out on This Mac")) {
                            Task { await account.signOut() }
                        }
                        .disabled(account.phase != .idle && account.phase != .restoring)
                    }
                }
            }

            if account.status == .authenticated {
                Divider()
                LabeledContent(L10n.pick(isZh, "会员权益", "Membership")) {
                    HStack(spacing: MacSpacing.xs) {
                        Text(membershipBadgeLabel)
                            .font(MacTypography.captionMedium)
                            .foregroundStyle(membershipColor)
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(membershipColor.opacity(0.14), in: Capsule())

                        if account.isRefreshingMembership {
                            ProgressView()
                                .controlSize(.small)
                        } else {
                            Button(L10n.pick(isZh, "刷新权益", "Refresh")) {
                                Task { await account.refreshMembership() }
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        }
                    }
                }

                if let detail = membershipDetailText {
                    Text(detail)
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                        .fixedSize(horizontal: false, vertical: true)
                }
            }
        }
    }

    private var signInTitle: String {
        switch account.status {
        case .guest: L10n.pick(isZh, "登录云乐坊", "Sign In with YunLeFun")
        case .authenticated: L10n.pick(isZh, "切换账号", "Switch Account")
        case .reauthRequired: L10n.pick(isZh, "重新登录", "Sign In Again")
        }
    }

    private var subtitle: String {
        if account.phase == .restoring {
            return L10n.pick(isZh, "正在检查登录状态…", "Checking sign-in status…")
        }
        if account.issue == .network && account.status == .authenticated {
            return L10n.pick(isZh, "当前显示本机保存的账号资料。", "Showing the profile saved on this Mac.")
        }
        return switch account.status {
        case .guest: L10n.pick(isZh, "无需登录即可绘画和保存本地作品。", "Paint and save locally without an account.")
        case .authenticated: L10n.pick(isZh, "已登录。作品默认保存在本机，可按需手动同步。", "Signed in. Your work stays local unless you sync.")
        case .reauthRequired: L10n.pick(isZh, "请重新验证账号。", "Please verify your account again.")
        }
    }

    private var membershipBadgeLabel: String {
        let m = account.membership
        switch m.status {
        case .active:
            if let level = m.level, !level.isEmpty {
                return L10n.pick(isZh, "会员有效 · \(level)", "Active · \(level)")
            }
            return L10n.pick(isZh, "会员有效", "Active Member")
        case .expired:
            return L10n.pick(isZh, "会员已到期", "Expired")
        case .none:
            return L10n.pick(isZh, "普通账号", "Free Plan")
        case .forbidden:
            return L10n.pick(isZh, "暂未开放查询", "Access Restricted")
        case .unavailable:
            return L10n.pick(isZh, "查询暂不可用", "Unavailable")
        case .unknown:
            return L10n.pick(isZh, "未查询", "Unknown")
        }
    }

    private var membershipColor: Color {
        switch account.membership.status {
        case .active: MacSurfaceRole.statusPositive
        case .expired, .forbidden, .unavailable: MacSurfaceRole.statusWarning
        case .none, .unknown: .secondary
        }
    }

    private var membershipDetailText: String? {
        let m = account.membership
        let fmt = DateFormatter()
        fmt.dateStyle = .medium
        fmt.timeStyle = .short
        var parts: [String] = []
        if let expireAt = m.expireAt {
            let label = m.status == .active
                ? L10n.pick(isZh, "有效期至", "Expires")
                : L10n.pick(isZh, "到期时间", "Expired")
            parts.append("\(label): \(fmt.string(from: expireAt))")
        }
        if let updatedAt = m.updatedAt {
            parts.append("\(L10n.pick(isZh, "更新于", "Updated")): \(fmt.string(from: updatedAt))")
        }
        return parts.isEmpty ? nil : parts.joined(separator: " · ")
    }

    private func message(for issue: SaierAccountStore.Issue) -> String {
        switch issue {
        case .build:
            L10n.pick(isZh, "此构建未配置云乐坊登录所需的关联域名。", "This build lacks the associated domain required for sign-in.")
        case .network:
            L10n.pick(isZh, "暂时无法连接云乐坊，请稍后重试。", "Unable to reach YunLeFun. Try again later.")
        case .storage:
            L10n.pick(isZh, "无法访问登录凭据，请检查钥匙串后重试。", "Check Keychain access and try again.")
        case .verification:
            L10n.pick(isZh, "无法验证登录结果，请重新登录。", "Could not verify sign-in. Please try again.")
        case .inactive:
            L10n.pick(isZh, "当前账号不可用，请重新登录或切换账号。", "Account unavailable. Sign in again or switch accounts.")
        case .signOut:
            L10n.pick(isZh, "本机凭据尚未清除，请解锁钥匙串并重试。", "Credentials remain on this Mac. Unlock Keychain and retry.")
        }
    }
}
