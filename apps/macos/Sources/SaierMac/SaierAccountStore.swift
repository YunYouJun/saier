import AppKit
import Observation
import Security
import YunleAuth
import YunleAuthBrowser

/// One session owner for the entire application. Credentials never enter the document model.
@MainActor @Observable
final class SaierAccountStore {
    enum Phase { case idle, restoring, authorizing, cancelling, exchanging, signingOut }
    enum Issue { case build, network, storage, verification, inactive, signOut }

    static let configuration = YunleAuthConfig(
        clientID: "saier-macos",
        redirect: .https(URL(string: "https://saier.yunle.fun/auth/macos/callback")!),
        resource: "https://api.yunle.fun",
        scopes: ["openid", "profile", "offline_access"],
        storageNamespace: "saier.production.macos.platform",
        useDataProtectionKeychain: true
    )

    private let client: YunleAuthClient
    private let defaults: UserDefaults
    private let signOutPendingKey = "saier.account.pendingLocalSignOut"
    private let canAuthenticate: Bool
    private var initialized = false
    private var restoreID: UUID?
    private var browserTask: Task<URL, Error>?
    private(set) var status: AuthStatus = .guest
    private(set) var displayName: String?
    private(set) var phase: Phase = .idle
    private(set) var issue: Issue?

    convenience init() {
        let task = SecTaskCreateFromSelf(nil)
        let domains = task.flatMap {
            SecTaskCopyValueForEntitlement($0, "com.apple.developer.associated-domains" as CFString, nil) as? [String]
        }
        self.init(
            client: YunleAuthClient(config: Self.configuration, loadOnInit: false),
            defaults: .standard,
            canAuthenticate: domains?.contains("webcredentials:saier.yunle.fun") == true
        )
    }

    init(client: YunleAuthClient, defaults: UserDefaults, canAuthenticate: Bool) {
        self.client = client
        self.defaults = defaults
        self.canAuthenticate = canAuthenticate
        if !canAuthenticate { issue = .build }
    }

    /// Restore once even if several document windows appear together.
    func initialize() async {
        guard !initialized else { return }
        initialized = true
        await restore()
    }

    func restore() async {
        guard canAuthenticate, phase == .idle else { return }
        if defaults.bool(forKey: signOutPendingKey) {
            await signOut()
            return
        }
        phase = .restoring
        let operation = UUID()
        restoreID = operation
        defer {
            if restoreID == operation {
                restoreID = nil
                phase = .idle
            }
        }
        issue = nil
        let saved = await client.initialize()
        guard restoreID == operation else { return }
        apply(saved)
        if saved.status == .reauthRequired && saved.uid == nil {
            issue = .storage
        }
        guard saved.status == .authenticated, let uid = saved.uid, let id = saved.sessionID else { return }
        let result: Issue?
        do {
            // Resolve invalid_grant separately from transient UserInfo failures on SDK 0.5.
            _ = try await client.getAccessToken(expectedUID: uid, expectedSessionID: id)
            guard restoreID == operation else { return }
            switch await client.refreshProfileIfNeeded(force: true) {
            case .subjectMismatch, .inactiveAccount:
                await client.markReauthRequired(expectedUID: uid, expectedSessionID: id)
                result = .inactive
            case .preservedOnTransientError:
                result = .network
            case .updated, .skipped:
                result = nil
            }
        } catch {
            result = Self.classify(error)
        }
        let snapshot = await client.currentSnapshot()
        guard restoreID == operation else { return }
        issue = result
        apply(snapshot)
    }

    func signIn() async {
        await signIn { request in
            guard let anchor = NSApp.keyWindow else { throw YunleAuthError.browserStartFailed }
            let browser = YunleWebAuthSession()
            return try await browser.authenticate(request: request, anchor: anchor)
        }
    }

    func signIn(using authenticate: @escaping @MainActor (PendingSignInRequest) async throws -> URL) async {
        guard canAuthenticate, phase == .idle, !defaults.bool(forKey: signOutPendingKey) else { return }
        phase = .authorizing
        issue = nil
        defer {
            browserTask = nil
            phase = .idle
        }
        var attempt: UUID?
        do {
            let request = try await client.beginSignIn(mode: status == .guest ? .standard : .switchAccount)
            attempt = request.attemptID
            guard phase == .authorizing else { throw CancellationError() }
            let task = Task {
                try Task.checkCancellation()
                return try await authenticate(request)
            }
            browserTask = task
            let url = try await task.value
            guard !task.isCancelled else { throw CancellationError() }
            phase = .exchanging
            let result = await client.completeCallback(url: url, attemptID: request.attemptID)
            apply(try result.get())
        } catch {
            if let attempt { await client.cancelSignIn(attemptID: attempt) }
            issue = Self.classify(error)
        }
    }

    func cancelSignIn() {
        guard phase == .authorizing else { return }
        phase = .cancelling
        browserTask?.cancel()
    }

    func signOut() async {
        guard phase == .idle || phase == .restoring else { return }
        restoreID = nil
        phase = .signingOut
        defer { phase = .idle }
        // A locked Keychain must not resurrect the previous account on the next launch.
        defaults.set(true, forKey: signOutPendingKey)
        displayName = nil
        status = .guest
        guard await client.signOut(revokeRemote: false) else {
            issue = .signOut
            return
        }
        defaults.removeObject(forKey: signOutPendingKey)
        issue = canAuthenticate ? nil : .build
    }

    private func apply(_ snapshot: AuthSnapshot) {
        status = snapshot.status
        displayName = snapshot.displayName
    }

    // Never render arbitrary server error text or callback parameters.
    private static func classify(_ error: Error) -> Issue? {
        switch error {
        case is CancellationError, YunleAuthError.cancelled, YunleAuthError.reauthRequired:
            nil
        case YunleAuthError.providerError(code: "access_denied", description: _):
            nil
        case is URLError, YunleAuthError.timeout:
            .network
        case YunleAuthError.storageUnavailable, YunleAuthError.storageCorrupted:
            .storage
        case YunleAuthError.inactiveAccount, YunleAuthError.subjectMismatch:
            .inactive
        default:
            .verification
        }
    }
}
