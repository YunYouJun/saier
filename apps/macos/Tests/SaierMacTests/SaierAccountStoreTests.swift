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

    private func store(enabled: Bool = true) -> SaierAccountStore {
        let client = YunleAuthClient(
            config: SaierAccountStore.configuration,
            storage: storage,
            transport: { [provider] request in try await provider.respond(request) },
            loadOnInit: false
        )
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock { [suite] in UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite) }
        return SaierAccountStore(client: client, defaults: defaults, canAuthenticate: enabled)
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
}
