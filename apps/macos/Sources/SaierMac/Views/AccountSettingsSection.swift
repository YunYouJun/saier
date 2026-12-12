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
        case .authenticated: L10n.pick(isZh, "已登录。登录不会自动上传作品。", "Signed in. Your work stays local.")
        case .reauthRequired: L10n.pick(isZh, "请重新验证账号。", "Please verify your account again.")
        }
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
