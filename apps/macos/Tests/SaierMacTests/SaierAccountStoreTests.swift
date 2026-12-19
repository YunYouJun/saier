import XCTest
import YunleAuth
@testable import SaierMac

/// Exercise the real SDK callback parser, PKCE and rotating session code without Keychain or a network.
@MainActor
final class SaierAccountStoreTests: XCTestCase {
    private actor Provider {
        var refreshes = 0
        var requests = 0
        var user = "A"
        var offline = false
        var revoked = false
        var onRefresh: (@Sendable () async -> Void)?

        func setOffline(_ flag: Bool) { offline = flag }
        func revoke() { revoked = true }
        func beforeRefreshResponse(_ action: @escaping @Sendable () async -> Void) { onRefresh = action }
        func changeSubject() { user = "B" }

        func respond(_ request: URLRequest) async throws -> (Data, URLResponse) {
            requests += 1
            guard !offline else { throw URLError(.notConnectedToInternet) }
            let url = try XCTUnwrap(request.url)
            XCTAssertEqual(url.host, "auth.yunle.fun")
            var status = 200
            let payload: [String: Any]
            if url.path.hasSuffix("/oauth2/token") {
                let form = String(decoding: try XCTUnwrap(request.httpBody), as: UTF8.self)
                XCTAssertTrue(form.contains("client_id=saier-macos"))
                XCTAssertFalse(form.contains("client_secret"))
                if form.contains("grant_type=refresh_token") {
                    refreshes += 1
                    let action = onRefresh
                    onRefresh = nil
                    await action?()
                } else {
                    XCTAssertTrue(form.contains("code_verifier="))
                    user = form.contains("code=second") ? "B" : "A"
                }
                if revoked {
                    status = 400
                    payload = ["error": "invalid_grant"]
                } else {
                    payload = ["access_token": "access-\(user)", "refresh_token": "rotate-\(refreshes)", "expires_in": 300]
                }
            } else {
                XCTAssertEqual(url.path, "/api/auth/oauth2/userinfo")
                XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer access-\(user)")
                payload = ["sub": user, "name": "Artist \(user)"]
            }
            return (
                try JSONSerialization.data(withJSONObject: payload),
                try XCTUnwrap(HTTPURLResponse(url: url, statusCode: status, httpVersion: nil, headerFields: nil))
            )
        }
    }

    private let provider = Provider()
    private let storage = InMemoryAuthStorage()
    private let suite = "saier.account.tests.\(UUID().uuidString)"

    private func store(
        enabled: Bool = true,
        membershipTransport: SaierAccountStore.MembershipTransport? = nil
    ) -> SaierAccountStore {
        let client = YunleAuthClient(
            config: SaierAccountStore.configuration,
            storage: storage,
            transport: { [provider] request in try await provider.respond(request) },
            loadOnInit: false
        )
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock { [suite] in UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        return SaierAccountStore(
            client: client,
            defaults: defaults,
            canAuthenticate: enabled,
            membershipTransport: membershipTransport
        )
    }

    private func callback(_ request: PendingSignInRequest, code: String = "first") throws -> URL {
        let params = try XCTUnwrap(URLComponents(url: request.authorizationURL, resolvingAgainstBaseURL: false)?.queryItems)
        func value(_ name: String) -> String? { params.first { $0.name == name }?.value }
        XCTAssertEqual(value("code_challenge_method"), "S256")
        XCTAssertEqual(value("client_id"), "saier-macos")
        XCTAssertEqual(value("resource"), "https://api.yunle.fun")
        XCTAssertEqual(value("redirect_uri"), "https://saier.yunle.fun/auth/macos/callback")
        XCTAssertEqual(Set((value("scope") ?? "").split(separator: " ")), ["openid", "profile", "offline_access"])
        if code == "second" { XCTAssertEqual(value("prompt"), "login select_account") }
        return try XCTUnwrap(URL(string: "https://saier.yunle.fun/auth/macos/callback?code=\(code)&state=\(request.state)&iss=https%3A%2F%2Fauth.yunle.fun%2Fapi%2Fauth"))
    }

    func testSignInRestoreAcrossWindowsSwitchAndLocalSignOut() async throws {
        let first = store()
        await first.initialize()
        XCTAssertEqual(first.status, .guest)
        await first.signIn { try self.callback($0) }
        XCTAssertEqual(first.displayName, "Artist A")
        let restored = store()
        async let one: Void = restored.initialize()
        async let two: Void = restored.initialize()
        _ = await (one, two)
        let refreshes = await provider.refreshes
        XCTAssertEqual(refreshes, 1)
        XCTAssertEqual(restored.status, .authenticated)
        XCTAssertEqual(restored.displayName, "Artist A")
        await restored.signIn { _ in throw YunleAuthError.cancelled }
        XCTAssertNil(restored.issue)
        XCTAssertEqual(restored.displayName, "Artist A")
        await restored.signIn { request in
            URL(string: "https://saier.yunle.fun/auth/macos/callback?error=access_denied&state=\(request.state)&iss=https%3A%2F%2Fauth.yunle.fun%2Fapi%2Fauth")!
        }
        XCTAssertNil(restored.issue)
        XCTAssertEqual(restored.displayName, "Artist A")
        await restored.signIn { try self.callback($0, code: "second") }
        XCTAssertEqual(restored.displayName, "Artist B")
        await restored.signOut()
        XCTAssertEqual(restored.status, .guest)
        XCTAssertNil(try storage.readSession(namespace: SaierAccountStore.configuration.storageNamespace))
    }

    func testInvalidCallbackAndUnavailableBuildDoNotExchangeCode() async {
        let unsigned = store(enabled: false)
        await unsigned.signIn { _ in XCTFail("Unexpected browser"); throw CancellationError() }
        XCTAssertEqual(unsigned.issue, .build)
        let signed = store()
        await signed.signIn { request in
            URL(string: "https://saier.yunle.fun/auth/callback?code=c&state=\(request.state)&iss=https%3A%2F%2Fauth.yunle.fun%2Fapi%2Fauth")!
        }
        XCTAssertEqual(signed.issue, .verification)
        XCTAssertEqual(signed.status, .guest)
        let requests = await provider.requests
        XCTAssertEqual(requests, 0)
    }

    func testCancelDiscardsEvenALateSuccessfulCallback() async {
        let account = store()
        await account.signIn { request in
            account.cancelSignIn()
            return try self.callback(request)
        }
        XCTAssertEqual(account.status, .guest)
        XCTAssertEqual(account.phase, .idle)
        XCTAssertNil(account.issue)
        let requests = await provider.requests
        XCTAssertEqual(requests, 0)
    }

    func testOfflinePreservesCachedAccountAndRevocationRequiresSignIn() async {
        await store().signIn { try self.callback($0) }
        await provider.setOffline(true)
        let next = store()
        await next.initialize()
        XCTAssertEqual(next.issue, .network)
        XCTAssertEqual(next.displayName, "Artist A")
        await provider.setOffline(false)
        await provider.revoke()
        await next.restore()
        XCTAssertEqual(next.status, .reauthRequired)
    }

    func testFailedKeychainRemovalDoesNotRestoreOldUser() async throws {
        let account = store()
        await account.signIn { try self.callback($0) }
        storage.writeError = YunleAuthError.storageUnavailable("locked")
        await account.signOut()
        XCTAssertEqual(account.issue, .signOut)
        XCTAssertNil(account.displayName)
        let next = store()
        await next.initialize()
        XCTAssertEqual(next.issue, .signOut)
        XCTAssertEqual(next.status, .guest)
        storage.writeError = nil
        await next.signOut()
        XCTAssertNil(next.issue)
        XCTAssertNil(try storage.readSession(namespace: SaierAccountStore.configuration.storageNamespace))
    }

    func testLocalSignOutWinsOverPendingRefresh() async throws {
        await store().signIn { try self.callback($0) }
        let next = store()
        await provider.beforeRefreshResponse { await next.signOut() }
        await next.initialize()
        XCTAssertEqual(next.status, .guest)
        XCTAssertNil(next.displayName)
        XCTAssertNil(next.issue)
        XCTAssertEqual(next.phase, .idle)
        XCTAssertNil(try storage.readSession(namespace: SaierAccountStore.configuration.storageNamespace))
    }

    func testSubjectMismatchRequiresNewAuthorization() async {
        await store().signIn { try self.callback($0) }
        await provider.changeSubject()
        let next = store()
        await next.initialize()
        XCTAssertEqual(next.issue, .inactive)
        XCTAssertEqual(next.status, .reauthRequired)
        XCTAssertEqual(next.displayName, "Artist A")
    }

    // MARK: - Membership

    private actor MembershipMock {
        enum Action: Sendable {
            case json(Int, String)
            case error(Error)
        }

        private var queue: [Action]
        private(set) var requests: [URLRequest] = []
        private var pauseContinuation: CheckedContinuation<Void, Never>?
        private var startedContinuation: CheckedContinuation<Void, Never>?
        private var holdNextRequest = false
        private var heldRequestWaiting = false

        init(_ actions: [Action]) {
            self.queue = actions
        }

        func holdNext() {
            holdNextRequest = true
            heldRequestWaiting = false
        }

        func waitUntilHeldRequestStarts() async {
            if heldRequestWaiting { return }
            await withCheckedContinuation { cont in
                startedContinuation = cont
            }
        }

        func resumeHeldRequest() {
            heldRequestWaiting = false
            pauseContinuation?.resume()
            pauseContinuation = nil
        }

        func handle(_ request: URLRequest) async throws -> (Data, URLResponse) {
            requests.append(request)
            let next = queue.isEmpty ? .json(200, #"{"isActive":false,"status":"none"}"#) : queue.removeFirst()
            if holdNextRequest {
                holdNextRequest = false
                await withCheckedContinuation { cont in
                    pauseContinuation = cont
                    heldRequestWaiting = true
                    startedContinuation?.resume()
                    startedContinuation = nil
                }
            } else {
                startedContinuation?.resume()
                startedContinuation = nil
            }
            switch next {
            case .error(let err):
                throw err
            case .json(let code, let body):
                let url = request.url ?? SaierAccountStore.membershipEndpoint
                let response = HTTPURLResponse(url: url, statusCode: code, httpVersion: nil, headerFields: ["Content-Type": "application/json"])!
                return (Data(body.utf8), response)
            }
        }

        func authHeaders() -> [String] {
            requests.map { $0.value(forHTTPHeaderField: "Authorization") ?? "" }
        }
    }

    func testMembershipStatesActiveNoneExpiredAndForbidden() async {
        let activeMock = MembershipMock([
            .json(200, #"{"membership":{"isActive":true,"level":"pro","expireAt":1798761600}}"#)
        ])
        let s1 = store(membershipTransport: { req in try await activeMock.handle(req) })
        await s1.signIn { try self.callback($0) }
        XCTAssertEqual(s1.status, .authenticated)
        XCTAssertEqual(s1.membership.status, .active)
        XCTAssertEqual(s1.membership.level, "pro")
        XCTAssertNotNil(s1.membership.expireAt)

        let noneMock = MembershipMock([
            .json(200, #"{"isActive":false,"status":"none"}"#)
        ])
        let s2 = store(membershipTransport: { req in try await noneMock.handle(req) })
        await s2.initialize()
        XCTAssertEqual(s2.membership.status, .none)
        XCTAssertNil(s2.membership.level)

        let expiredMock = MembershipMock([
            .json(200, #"{"membership":{"active":false,"status":"expired","tier":"plus","expire_at":"2025-01-01T00:00:00Z"}}"#)
        ])
        let s3 = store(membershipTransport: { req in try await expiredMock.handle(req) })
        await s3.initialize()
        XCTAssertEqual(s3.membership.status, .expired)
        XCTAssertEqual(s3.membership.level, "plus")
        XCTAssertNotNil(s3.membership.expireAt)

        let forbiddenMock = MembershipMock([
            .json(403, #"{"error":"membership_forbidden"}"#)
        ])
        let s4 = store(membershipTransport: { req in try await forbiddenMock.handle(req) })
        await s4.initialize()
        XCTAssertEqual(s4.status, .authenticated)
        XCTAssertEqual(s4.membership.status, .forbidden)
    }

    func testMembership401SingleRefreshRetryAndDouble401MarksReauthRequired() async {
        let initialRefreshes = await provider.refreshes
        let retryMock = MembershipMock([
            .json(401, #"{"error":"expired_token"}"#),
            .json(200, #"{"isActive":true,"plan":"creator"}"#),
        ])
        let s1 = store(membershipTransport: { req in try await retryMock.handle(req) })
        await s1.signIn { try self.callback($0) }
        XCTAssertEqual(s1.status, .authenticated)
        XCTAssertEqual(s1.membership.status, .active)
        XCTAssertEqual(s1.membership.level, "creator")
        let headers = await retryMock.authHeaders()
        XCTAssertEqual(headers.count, 2)
        XCTAssertTrue(headers[0].hasPrefix("Bearer "))
        XCTAssertTrue(headers[1].hasPrefix("Bearer "))
        let afterRetryRefreshes = await provider.refreshes
        XCTAssertEqual(afterRetryRefreshes, initialRefreshes + 1)

        let double401Mock = MembershipMock([
            .json(401, #"{"error":"expired_token"}"#),
            .json(401, #"{"error":"still_unauthorized"}"#),
        ])
        let s2 = store(membershipTransport: { req in try await double401Mock.handle(req) })
        await s2.initialize()
        XCTAssertEqual(s2.status, .reauthRequired)
        XCTAssertEqual(s2.membership.status, .unknown)
        let doubleHeaders = await double401Mock.authHeaders()
        XCTAssertEqual(doubleHeaders.count, 2)
        let afterDoubleRefreshes = await provider.refreshes
        // +1 for cold-start session restore (access token is memory-only) and +1 for single 401 retry.
        XCTAssertEqual(afterDoubleRefreshes, afterRetryRefreshes + 2)
    }

    func testMembershipTransientErrorAndStaleResponseAfterSignOut() async {
        let initialMock = MembershipMock([
            .json(200, #"{"isActive":true,"level":"pro"}"#),
            .error(URLError(.timedOut)),
        ])
        let s = store(membershipTransport: { req in try await initialMock.handle(req) })
        var observedStatuses: [SaierMembershipStatus] = []
        s.onMembershipChange = { snap in
            observedStatuses.append(snap.status)
        }
        await s.signIn { try self.callback($0) }
        XCTAssertEqual(s.membership.status, .active)
        XCTAssertEqual(s.membership.level, "pro")

        await s.refreshMembership()
        XCTAssertEqual(s.status, .authenticated)
        XCTAssertEqual(s.membership.status, .unavailable)
        XCTAssertEqual(s.membership.level, "pro")
        XCTAssertEqual(observedStatuses, [.unknown, .active, .unavailable])

        let staleMock = MembershipMock([
            .json(200, #"{"isActive":false,"status":"none"}"#),
            .json(200, #"{"isActive":true,"level":"ultra"}"#),
        ])
        let s2 = store(membershipTransport: { req in try await staleMock.handle(req) })
        var s2Observed: [SaierMembershipStatus] = []
        s2.onMembershipChange = { snap in
            s2Observed.append(snap.status)
        }
        await s2.signIn { try self.callback($0) }
        XCTAssertEqual(s2.membership.status, .none)
        await staleMock.holdNext()
        let refreshTask = Task { @MainActor in
            await s2.refreshMembership()
        }
        await staleMock.waitUntilHeldRequestStarts()
        await s2.signOut()
        await staleMock.resumeHeldRequest()
        await refreshTask.value
        XCTAssertEqual(s2.status, .guest)
        XCTAssertEqual(s2.membership.status, .unknown)
        XCTAssertNil(s2.membership.level)
        XCTAssertEqual(s2Observed, [.unknown, .none, .unknown])
    }

    func testReauthTransitionWithoutUIDChangeInvalidatesCloudSubscribers() async {
        let m = MembershipMock([
            .json(200, #"{"isActive":true,"level":"pro"}"#),
            .json(401, #"{"error":"expired_token"}"#),
            .json(401, #"{"error":"still_unauthorized"}"#),
        ])
        let s = store(membershipTransport: { req in try await m.handle(req) })
        var authContexts: [SaierPlatformAuthContext] = []
        var legacyChanges: [(String?, String?, UInt64)] = []
        s.onAuthContextChange = { ctx in
            authContexts.append(ctx)
        }
        s.onAccountChange = { uid, sid, gen in
            legacyChanges.append((uid, sid, gen))
        }

        await s.signIn { try self.callback($0) }
        XCTAssertEqual(s.status, .authenticated)
        let uidBefore = s.uid
        let sidBefore = s.sessionID
        let genBefore = s.sessionGeneration

        await s.refreshMembership()
        XCTAssertEqual(s.status, .reauthRequired)
        XCTAssertEqual(s.uid, uidBefore)
        XCTAssertEqual(s.sessionID, sidBefore)
        XCTAssertGreaterThan(s.sessionGeneration, genBefore)
        XCTAssertEqual(s.membership.status, .unknown)
        XCTAssertEqual(authContexts.last?.status, .reauthRequired)
        XCTAssertNil(authContexts.last?.authenticatedUID)
        XCTAssertNil(legacyChanges.last?.0)
        XCTAssertNil(legacyChanges.last?.1)
    }

    func testAccountSwitchDuringInFlightMembershipRefreshDoesNotSkipNewAccountRefresh() async {
        let m = MembershipMock([
            .json(200, #"{"isActive":false,"status":"none"}"#),
            .json(200, #"{"isActive":true,"level":"stale-a"}"#),
            .json(200, #"{"isActive":true,"level":"ultra-b"}"#),
        ])
        let s = store(membershipTransport: { req in try await m.handle(req) })
        await s.signIn { try self.callback($0, code: "first") }
        XCTAssertEqual(s.membership.level, nil)

        await m.holdNext()
        let taskA = Task { @MainActor in
            await s.refreshMembership()
        }
        await m.waitUntilHeldRequestStarts()

        await s.signIn { try self.callback($0, code: "second") }
        XCTAssertEqual(s.uid, "B")
        XCTAssertEqual(s.membership.status, .active)
        XCTAssertEqual(s.membership.level, "ultra-b")

        await m.resumeHeldRequest()
        await taskA.value
        XCTAssertEqual(s.uid, "B")
        XCTAssertEqual(s.membership.level, "ultra-b")
    }
}
