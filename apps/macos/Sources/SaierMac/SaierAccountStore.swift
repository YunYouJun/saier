import AppKit
import Foundation
import Observation
import Security
import YunleAuth
import YunleAuthBrowser

enum SaierMembershipStatus: String, Sendable, Equatable {
    case unknown
    case none
    case active
    case expired
    case forbidden
    case unavailable
}

struct SaierMembershipSnapshot: Equatable, Sendable {
    var status: SaierMembershipStatus = .unknown
    var level: String? = nil
    var expireAt: Date? = nil
    var updatedAt: Date? = nil
}

struct SaierPlatformAuthContext: Equatable, Sendable {
    let status: AuthStatus
    let uid: String?
    let sessionID: String?
    let generation: UInt64

    var authenticatedUID: String? {
        status == .authenticated ? uid : nil
    }
}

private final class NoRedirectDelegate: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}

/// Shared ephemeral `URLSession` that never follows HTTP redirects, never stores cookies,
/// and never caches responses containing bearer tokens or presigned URLs.
final class SaierNoRedirectURLSession: Sendable {
    static let shared = SaierNoRedirectURLSession()

    private let noRedirectSession: URLSession

    private init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 300
        let delegateQueue = OperationQueue()
        delegateQueue.name = "fun.yunle.saier.no-redirect"
        self.noRedirectSession = URLSession(configuration: config, delegate: NoRedirectDelegate(), delegateQueue: delegateQueue)
    }

    func data(for request: URLRequest) async throws -> (Data, URLResponse) {
        try await noRedirectSession.data(for: request)
    }

    func upload(for request: URLRequest, fromFile fileURL: URL) async throws -> (Data, URLResponse) {
        try await noRedirectSession.upload(for: request, fromFile: fileURL)
    }
}

/// One session owner for the entire application. Credentials never enter the document model.
@MainActor @Observable
final class SaierAccountStore {
    enum Phase { case idle, restoring, authorizing, cancelling, exchanging, signingOut }
    enum Issue { case build, network, storage, verification, inactive, signOut }

    typealias MembershipTransport = @Sendable (URLRequest) async throws -> (Data, URLResponse)

    nonisolated static let configuration = YunleAuthConfig(
        clientID: "saier-macos",
        redirect: .https(URL(string: "https://saier.yunle.fun/auth/macos/callback")!),
        resource: "https://api.yunle.fun",
        scopes: ["openid", "profile", "offline_access"],
        storageNamespace: "saier.production.macos.platform",
        useDataProtectionKeychain: true
    )

    nonisolated static let membershipEndpoint = URL(string: "https://api.yunle.fun/v1/account/membership")!

    private let client: YunleAuthClient
    private let defaults: UserDefaults
    private let signOutPendingKey = "saier.account.pendingLocalSignOut"
    private let canAuthenticate: Bool
    private let membershipTransport: MembershipTransport?
    private var initialized = false
    private var restoreID: UUID?
    private var browserTask: Task<URL, Error>?
    private(set) var status: AuthStatus = .guest
    private(set) var uid: String?
    private(set) var sessionID: String?
    private(set) var sessionGeneration: UInt64 = 0
    private(set) var displayName: String?
    private(set) var phase: Phase = .idle
    private(set) var issue: Issue?
    private(set) var membership = SaierMembershipSnapshot()
    private(set) var isRefreshingMembership = false
    private var activeMembershipRefreshID: UUID?
    private var membershipRefreshGeneration: UInt64?

    @ObservationIgnored var onAuthContextChange: (@MainActor (_ context: SaierPlatformAuthContext) -> Void)?
    @ObservationIgnored var onAccountChange: (@MainActor (_ uid: String?, _ sessionID: String?, _ generation: UInt64) -> Void)?
    @ObservationIgnored var onSwitchAccountWillBegin: (@MainActor () -> Void)?
    @ObservationIgnored var onSwitchAccountDidCancel: (@MainActor () -> Void)?
    @ObservationIgnored var onSignOutRequested: (@MainActor () async -> Void)?
    @ObservationIgnored var onMembershipChange: (@MainActor (_ snapshot: SaierMembershipSnapshot) -> Void)?

    convenience init() {
        let task = SecTaskCreateFromSelf(nil)
        let domains = task.flatMap {
            SecTaskCopyValueForEntitlement($0, "com.apple.developer.associated-domains" as CFString, nil) as? [String]
        }
        self.init(
            client: YunleAuthClient(config: Self.configuration, loadOnInit: false),
            defaults: .standard,
            canAuthenticate: domains?.contains("webcredentials:saier.yunle.fun") == true,
            membershipTransport: { request in
                try await SaierNoRedirectURLSession.shared.data(for: request)
            }
        )
    }

    init(
        client: YunleAuthClient,
        defaults: UserDefaults,
        canAuthenticate: Bool,
        membershipTransport: MembershipTransport? = nil
    ) {
        self.client = client
        self.defaults = defaults
        self.canAuthenticate = canAuthenticate
        self.membershipTransport = membershipTransport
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
        if snapshot.status == .authenticated && result == nil {
            await refreshMembership()
        }
    }

    func bearerTokenIfSignedIn() async -> (token: String, uid: String)? {
        guard status == .authenticated, let targetUID = uid, let targetSessionID = sessionID else {
            return nil
        }
        let targetGen = sessionGeneration
        guard let token = try? await client.getAccessToken(
            expectedUID: targetUID,
            expectedSessionID: targetSessionID
        ), sessionGeneration == targetGen, uid == targetUID, sessionID == targetSessionID else {
            return nil
        }
        return (token, targetUID)
    }

    func refreshMembership() async {
        guard canAuthenticate,
              status == .authenticated,
              let targetUID = uid,
              let targetSessionID = sessionID,
              let transport = membershipTransport,
              !(activeMembershipRefreshID != nil && membershipRefreshGeneration == sessionGeneration)
        else { return }

        let refreshID = UUID()
        let targetGen = sessionGeneration
        activeMembershipRefreshID = refreshID
        membershipRefreshGeneration = targetGen
        isRefreshingMembership = true
        defer {
            if activeMembershipRefreshID == refreshID {
                activeMembershipRefreshID = nil
                membershipRefreshGeneration = nil
                isRefreshingMembership = false
            }
        }

        do {
            let firstToken = try await client.getAccessToken(
                expectedUID: targetUID,
                expectedSessionID: targetSessionID
            )
            guard sessionGeneration == targetGen, uid == targetUID, sessionID == targetSessionID else { return }

            var (data, response) = try await fetchMembership(token: firstToken, using: transport)
            guard sessionGeneration == targetGen, uid == targetUID, sessionID == targetSessionID else { return }

            var statusCode = (response as? HTTPURLResponse)?.statusCode ?? 0
            if statusCode == 401 {
                let refreshedToken = try await client.getAccessToken(
                    forceRefresh: true,
                    expectedUID: targetUID,
                    expectedSessionID: targetSessionID
                )
                guard sessionGeneration == targetGen, uid == targetUID, sessionID == targetSessionID else { return }
                (data, response) = try await fetchMembership(token: refreshedToken, using: transport)
                guard sessionGeneration == targetGen, uid == targetUID, sessionID == targetSessionID else { return }
                statusCode = (response as? HTTPURLResponse)?.statusCode ?? 0
            }

            switch statusCode {
            case 200..<300:
                if let parsed = Self.parseMembership(from: data) {
                    updateMembership(parsed)
                } else {
                    updateMembership(SaierMembershipSnapshot(
                        status: .unavailable,
                        level: membership.level,
                        expireAt: membership.expireAt,
                        updatedAt: Date()
                    ))
                }
            case 401:
                await client.markReauthRequired(expectedUID: targetUID, expectedSessionID: targetSessionID)
                let snap = await client.currentSnapshot()
                guard sessionGeneration == targetGen else { return }
                apply(snap)
                updateMembership(SaierMembershipSnapshot(status: .unknown, updatedAt: Date()))
            case 403:
                if Self.isInactiveAccountError(data: data) {
                    await client.markReauthRequired(expectedUID: targetUID, expectedSessionID: targetSessionID)
                    let snap = await client.currentSnapshot()
                    guard sessionGeneration == targetGen else { return }
                    issue = .inactive
                    apply(snap)
                } else {
                    updateMembership(SaierMembershipSnapshot(
                        status: .forbidden,
                        level: membership.level,
                        expireAt: membership.expireAt,
                        updatedAt: Date()
                    ))
                }
            default:
                updateMembership(SaierMembershipSnapshot(
                    status: .unavailable,
                    level: membership.level,
                    expireAt: membership.expireAt,
                    updatedAt: Date()
                ))
            }
        } catch {
            guard sessionGeneration == targetGen, uid == targetUID, sessionID == targetSessionID else { return }
            if let authErr = error as? YunleAuthError {
                switch authErr {
                case .sessionSwitched:
                    return
                case .reauthRequired:
                    let snap = await client.currentSnapshot()
                    guard sessionGeneration == targetGen else { return }
                    apply(snap)
                    return
                case .inactiveAccount, .subjectMismatch:
                    let snap = await client.currentSnapshot()
                    guard sessionGeneration == targetGen else { return }
                    issue = .inactive
                    apply(snap)
                    return
                default:
                    break
                }
            }
            updateMembership(SaierMembershipSnapshot(
                status: .unavailable,
                level: membership.level,
                expireAt: membership.expireAt,
                updatedAt: Date()
            ))
        }
    }

    private func fetchMembership(token: String, using transport: MembershipTransport) async throws -> (Data, URLResponse) {
        var req = URLRequest(url: Self.membershipEndpoint)
        req.httpMethod = "GET"
        req.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        return try await transport(req)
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
        let switchingFromAccount = (status != .guest)
        let prevUID = uid
        let prevSessionID = sessionID
        if switchingFromAccount {
            onSwitchAccountWillBegin?()
        }
        phase = .authorizing
        issue = nil
        var didCommitNewSession = false
        defer {
            browserTask = nil
            phase = .idle
            if switchingFromAccount && !didCommitNewSession {
                onSwitchAccountDidCancel?()
            }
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
            let snapshot = try result.get()
            didCommitNewSession = (snapshot.uid != prevUID) || (snapshot.sessionID != prevSessionID)
            apply(snapshot)
            if snapshot.status == .authenticated {
                await refreshMembership()
            }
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
        uid = nil
        sessionID = nil
        sessionGeneration &+= 1
        activeMembershipRefreshID = nil
        membershipRefreshGeneration = nil
        isRefreshingMembership = false
        updateMembership(SaierMembershipSnapshot())
        onAuthContextChange?(SaierPlatformAuthContext(status: .guest, uid: nil, sessionID: nil, generation: sessionGeneration))
        onAccountChange?(nil, nil, sessionGeneration)
        await onSignOutRequested?()
        guard await client.signOut(revokeRemote: false) else {
            issue = .signOut
            return
        }
        defaults.removeObject(forKey: signOutPendingKey)
        issue = canAuthenticate ? nil : .build
    }

    private func apply(_ snapshot: AuthSnapshot) {
        let oldUID = uid
        let oldSessionID = sessionID
        let oldStatus = status
        let nextUID = snapshot.status == .guest ? nil : snapshot.uid
        let nextSessionID = snapshot.status == .guest ? nil : snapshot.sessionID
        status = snapshot.status
        displayName = snapshot.displayName
        uid = nextUID
        sessionID = nextSessionID
        if oldUID != nextUID || oldSessionID != nextSessionID || oldStatus != snapshot.status {
            sessionGeneration &+= 1
            activeMembershipRefreshID = nil
            membershipRefreshGeneration = nil
            isRefreshingMembership = false
            updateMembership(SaierMembershipSnapshot())
            let context = SaierPlatformAuthContext(
                status: status,
                uid: nextUID,
                sessionID: nextSessionID,
                generation: sessionGeneration
            )
            onAuthContextChange?(context)
            let activeUID = status == .authenticated ? nextUID : nil
            let activeSession = status == .authenticated ? nextSessionID : nil
            onAccountChange?(activeUID, activeSession, sessionGeneration)
        }
    }

    private func updateMembership(_ next: SaierMembershipSnapshot) {
        membership = next
        onMembershipChange?(next)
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

    private struct MembershipEnvelopeDTO: Decodable {
        let membership: MembershipBodyDTO?
        let data: MembershipBodyDTO?
        let isActive: Bool?
        let active: Bool?
        let status: String?
        let level: String?
        let tier: String?
        let plan: String?
        let expireAt: FlexibleTimestamp?
        let expireAtSnake: FlexibleTimestamp?
        let expiresAt: FlexibleTimestamp?
        let expiresAtSnake: FlexibleTimestamp?

        enum CodingKeys: String, CodingKey {
            case membership, data, isActive, active, status, level, tier, plan
            case expireAt
            case expireAtSnake = "expire_at"
            case expiresAt
            case expiresAtSnake = "expires_at"
        }

        var resolvedBody: MembershipBodyDTO {
            membership ?? data ?? MembershipBodyDTO(
                isActive: isActive,
                active: active,
                status: status,
                level: level,
                tier: tier,
                plan: plan,
                expireAt: expireAt,
                expireAtSnake: expireAtSnake,
                expiresAt: expiresAt,
                expiresAtSnake: expiresAtSnake
            )
        }
    }

    private struct MembershipBodyDTO: Decodable {
        let isActive: Bool?
        let active: Bool?
        let status: String?
        let level: String?
        let tier: String?
        let plan: String?
        let expireAt: FlexibleTimestamp?
        let expireAtSnake: FlexibleTimestamp?
        let expiresAt: FlexibleTimestamp?
        let expiresAtSnake: FlexibleTimestamp?

        enum CodingKeys: String, CodingKey {
            case isActive, active, status, level, tier, plan
            case expireAt
            case expireAtSnake = "expire_at"
            case expiresAt
            case expiresAtSnake = "expires_at"
        }
    }

    private struct ErrorBodyDTO: Decodable {
        let code: String?
        let error: String?
    }

    private static func parseMembership(from data: Data) -> SaierMembershipSnapshot? {
        guard let envelope = try? JSONDecoder().decode(MembershipEnvelopeDTO.self, from: data) else {
            return nil
        }
        let body = envelope.resolvedBody
        let level = nonEmptyString(body.level)
            ?? nonEmptyString(body.tier)
            ?? nonEmptyString(body.plan)
        let expireAt = (body.expireAt ?? body.expireAtSnake ?? body.expiresAt ?? body.expiresAtSnake)?.date
        let rawStatus = nonEmptyString(body.status)?.lowercased()
        let isActive = body.isActive ?? body.active ?? (rawStatus == "active")

        let status: SaierMembershipStatus
        if isActive {
            status = .active
        } else if rawStatus == "expired" || expireAt != nil {
            status = .expired
        } else {
            status = .none
        }

        return SaierMembershipSnapshot(
            status: status,
            level: level,
            expireAt: expireAt,
            updatedAt: Date()
        )
    }

    private static func isInactiveAccountError(data: Data) -> Bool {
        guard let dto = try? JSONDecoder().decode(ErrorBodyDTO.self, from: data) else {
            return false
        }
        let code = (nonEmptyString(dto.code) ?? nonEmptyString(dto.error) ?? "").lowercased()
        return code.contains("inactive") || code.contains("banned") || code.contains("disabled") || code.contains("deleted") || code.contains("suspended")
    }

    private static func nonEmptyString(_ raw: String?) -> String? {
        guard let text = raw?.trimmingCharacters(in: .whitespacesAndNewlines), !text.isEmpty else {
            return nil
        }
        return text
    }
}

struct FlexibleTimestamp: Decodable, Sendable, Equatable {
    let date: Date

    init(date: Date) {
        self.date = date
    }

    init(from decoder: Decoder) throws {
        let container = try decoder.singleValueContainer()
        if let intVal = try? container.decode(Int64.self), intVal > 0 {
            let seconds = intVal > 10_000_000_000 ? Double(intVal) / 1000.0 : Double(intVal)
            self.date = Date(timeIntervalSince1970: seconds)
            return
        }
        if let doubleVal = try? container.decode(Double.self), doubleVal.isFinite, doubleVal > 0 {
            let seconds = doubleVal > 10_000_000_000 ? doubleVal / 1000.0 : doubleVal
            self.date = Date(timeIntervalSince1970: seconds)
            return
        }
        if let strVal = try? container.decode(String.self) {
            let trimmed = strVal.trimmingCharacters(in: .whitespacesAndNewlines)
            if !trimmed.isEmpty {
                if let numeric = Double(trimmed), numeric.isFinite, numeric > 0 {
                    let seconds = numeric > 10_000_000_000 ? numeric / 1000.0 : numeric
                    self.date = Date(timeIntervalSince1970: seconds)
                    return
                }
                let iso = ISO8601DateFormatter()
                iso.formatOptions = [.withInternetDateTime, .withFractionalSeconds]
                if let parsed = iso.date(from: trimmed) {
                    self.date = parsed
                    return
                }
                iso.formatOptions = [.withInternetDateTime]
                if let parsed = iso.date(from: trimmed) {
                    self.date = parsed
                    return
                }
            }
        }
        throw DecodingError.dataCorruptedError(in: container, debugDescription: "Invalid timestamp")
    }
}
