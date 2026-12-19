import Foundation
import XCTest
import YunleAuth
import YunleAuthBrowser
@testable import SaierMac

@MainActor
final class SaierCloudArtworkStoreTests: XCTestCase {
    private enum TestError: Error {
        case locked
    }

    private final actor StorageAuthProvider {
        private var nextAccessToken = 1
        private var refreshCount = 0

        func respond(_ request: URLRequest) throws -> (Data, URLResponse) {
            let url = request.url ?? URL(string: "https://auth.yunle.fun")!
            let path = url.path

            let response = HTTPURLResponse(
                url: url,
                statusCode: 200,
                httpVersion: "HTTP/1.1",
                headerFields: ["Content-Type": "application/json"]
            )!

            if path.hasSuffix("/oauth2/token") {
                let body = String(data: request.httpBody ?? Data(), encoding: .utf8) ?? ""
                if body.contains("grant_type=refresh_token") {
                    refreshCount += 1
                }
                let idx = nextAccessToken
                nextAccessToken += 1
                return (
                    SaierCloudArtworkStoreTests.jsonData([
                        "access_token": "storage-at-\(idx)",
                        "refresh_token": "storage-rt-\(idx)",
                        "token_type": "Bearer",
                        "expires_in": 3600,
                    ]),
                    response
                )
            }

            if path.hasSuffix("/oauth2/userinfo") {
                return (SaierCloudArtworkStoreTests.jsonData(["sub": "uid-A", "name": "Artist A"]), response)
            }

            if path.hasSuffix("/oauth2/revoke") {
                return (Data(), response)
            }

            let notFound = HTTPURLResponse(url: url, statusCode: 404, httpVersion: "HTTP/1.1", headerFields: nil)!
            return (Data(), notFound)
        }

        func refreshes() -> Int {
            refreshCount
        }
    }

    private actor MockGateway: YunleStorageGatewayTransport {
        struct CallRecord: Sendable {
            let action: String
            let payloadJSON: Data
            let accessToken: String
        }

        private var handlers: [String: @Sendable (CallRecord) async throws -> (Int, Data)] = [:]
        private var scriptQueue: [(Int, Data)] = []
        private(set) var calls: [CallRecord] = []

        func on(_ action: String, handler: @escaping @Sendable (CallRecord) async throws -> (Int, Data)) {
            handlers[action] = handler
        }

        func enqueueStatus(_ status: Int, body: Data = Data(#"{"error":"scripted"}"#.utf8)) {
            scriptQueue.append((status, body))
        }

        func call(action: String, payloadJSON: Data, accessToken: String) async throws -> (Int, Data) {
            let rec = CallRecord(action: action, payloadJSON: payloadJSON, accessToken: accessToken)
            calls.append(rec)
            if !scriptQueue.isEmpty {
                return scriptQueue.removeFirst()
            }
            if let handler = handlers[action] {
                return try await handler(rec)
            }
            return (404, Data(#"{"error":"unhandled_action"}"#.utf8))
        }

        func recordedActions() -> [String] {
            calls.map(\.action)
        }

        func clearCalls() {
            calls.removeAll()
        }
    }

    private actor MockPresignedTransport: YunlePresignedTransferTransport {
        var uploadedBytesByURL: [String: Data] = [:]
        var uploadedHeaders: [[String: String]] = []
        private var pausedUpload = false
        private var heldUploadWaiting = false
        private var uploadStartedContinuation: CheckedContinuation<Void, Never>?
        private var uploadResumeContinuation: CheckedContinuation<Void, Error>?
        private var downloadOverride: (@Sendable (URL, URL, Int64) async throws -> Int64)?

        func holdNextUpload() {
            pausedUpload = true
            heldUploadWaiting = false
        }

        func waitUntilHeldUploadStarts() async {
            if heldUploadWaiting { return }
            await withCheckedContinuation { cont in
                uploadStartedContinuation = cont
            }
        }

        func resumeHeldUpload() {
            heldUploadWaiting = false
            uploadResumeContinuation?.resume()
            uploadResumeContinuation = nil
        }

        func setDownloadOverride(_ handler: @escaping @Sendable (URL, URL, Int64) async throws -> Int64) {
            downloadOverride = handler
        }

        func clearDownloadOverride() {
            downloadOverride = nil
        }

        func uploadFile(
            from fileURL: URL,
            to remoteURL: URL,
            headers: [String: String],
            onProgress: @escaping @Sendable (Double) -> Void
        ) async throws {
            uploadedHeaders.append(headers)

            if pausedUpload {
                pausedUpload = false
                try await withTaskCancellationHandler {
                    try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
                        uploadResumeContinuation = cont
                        heldUploadWaiting = true
                        uploadStartedContinuation?.resume()
                        uploadStartedContinuation = nil
                    }
                } onCancel: {
                    Task { await self.cancelHeldUpload() }
                }
            } else {
                uploadStartedContinuation?.resume()
                uploadStartedContinuation = nil
            }

            try Task.checkCancellation()
            let data = try Data(contentsOf: fileURL)
            uploadedBytesByURL[remoteURL.absoluteString] = data
            onProgress(1.0)
        }

        private func cancelHeldUpload() {
            heldUploadWaiting = false
            uploadResumeContinuation?.resume(throwing: CancellationError())
            uploadResumeContinuation = nil
        }

        func downloadFile(
            from remoteURL: URL,
            to destinationURL: URL,
            maxBytes: Int64,
            onProgress: @escaping @Sendable (Double) -> Void
        ) async throws -> Int64 {
            if let downloadOverride {
                return try await downloadOverride(remoteURL, destinationURL, maxBytes)
            }
            let key = remoteURL.absoluteString.replacingOccurrences(of: "/download", with: "/upload")
            let data = uploadedBytesByURL[key] ?? Data("SQLite format 3\0dummy-payload".utf8)
            if Int64(data.count) > maxBytes {
                throw YunleStorageError.tooLarge
            }
            try data.write(to: destinationURL, options: .atomic)
            onProgress(1.0)
            return Int64(data.count)
        }
    }

    private actor MockGoogleDriveCredentials: GoogleDriveCredentialStore {
        nonisolated let isConfigured: Bool = true
        private(set) var session: GoogleDriveSession?
        private(set) var connectCalls = 0
        private(set) var disconnectCalls = 0
        private(set) var refreshCalls = 0
        private var nextTokenIndex = 1

        func seedSession(ownerUID: String) {
            session = GoogleDriveSession(
                ownerPlatformUID: ownerUID,
                accountID: "gperm-1",
                accessToken: "gdrive-at-\(nextTokenIndex)",
                refreshToken: "gdrive-rt-1",
                expiresAt: Date().addingTimeInterval(3600)
            )
        }

        func currentSession(forPlatformUID platformUID: String) async -> GoogleDriveSession? {
            guard let session, session.ownerPlatformUID == platformUID else { return nil }
            return session
        }

        func connect(
            forPlatformUID platformUID: String,
            authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
        ) async throws -> GoogleDriveSession {
            connectCalls += 1
            nextTokenIndex = 1
            let created = GoogleDriveSession(
                ownerPlatformUID: platformUID,
                accountID: "gperm-1",
                accessToken: "gdrive-at-1",
                refreshToken: "gdrive-rt-1",
                expiresAt: Date().addingTimeInterval(3600)
            )
            session = created
            return created
        }

        func cancelConnect() async {}

        func accessToken(forPlatformUID platformUID: String, forceRefresh: Bool) async throws -> String {
            guard var session, session.ownerPlatformUID == platformUID else {
                throw YunleStorageError.notConnected
            }
            if forceRefresh {
                refreshCalls += 1
                nextTokenIndex += 1
                session = GoogleDriveSession(
                    ownerPlatformUID: session.ownerPlatformUID,
                    accountID: session.accountID,
                    accessToken: "gdrive-at-\(nextTokenIndex)",
                    refreshToken: session.refreshToken,
                    expiresAt: Date().addingTimeInterval(3600)
                )
                self.session = session
            }
            return session.accessToken
        }

        func disconnect() async -> Bool {
            disconnectCalls += 1
            session = nil
            return true
        }
    }

    private actor MockGoogleDriveTransport: GoogleDriveAPITransport {
        private(set) var authHeaders: [String] = []
        private(set) var performMethods: [String] = []
        private(set) var uploadSessionRequests: [URLRequest] = []
        private var files: [String: (name: String, data: Data)] = [:]
        private var pendingResumableNames: [String: String] = [:]
        private var nextID = 1
        private var failNextDownload401 = false
        private var corruptDownloadBytes = false

        func setFailNextDownload401(_ flag: Bool) {
            failNextDownload401 = flag
        }

        func setCorruptDownloadBytes(_ flag: Bool) {
            corruptDownloadBytes = flag
        }

        func perform(request: URLRequest) async throws -> GoogleDriveHTTPResponse {
            if let auth = request.value(forHTTPHeaderField: "Authorization") {
                authHeaders.append(auth)
            }
            let url = request.url!
            let path = url.path
            let method = request.httpMethod ?? "GET"
            performMethods.append(method)

            if method == "GET" && path.hasSuffix("/about") {
                let data = SaierCloudArtworkStoreTests.jsonData([
                    "user": ["emailAddress": "artist@gmail.com", "permissionId": "gperm-1"],
                    "storageQuota": ["limit": "16106127360", "usage": "2048"],
                ])
                return GoogleDriveHTTPResponse(statusCode: 200, data: data)
            }

            if method == "GET" && path.hasSuffix("/files") {
                let items = files.map { id, entry in
                    [
                        "id": id,
                        "name": entry.name,
                        "mimeType": "application/vnd.saier.project",
                        "size": "\(entry.data.count)",
                        "createdTime": "2026-12-18T10:00:00Z",
                        "modifiedTime": "2026-12-18T10:05:00Z",
                        "trashed": false,
                        "appProperties": ["saierApp": "saier", "saierKind": "studio-project"],
                    ] as [String: Any]
                }
                return GoogleDriveHTTPResponse(statusCode: 200, data: SaierCloudArtworkStoreTests.jsonData(["files": items]))
            }

            if method == "POST" && path.hasSuffix("/files") {
                uploadSessionRequests.append(request)
                let components = URLComponents(url: url, resolvingAgainstBaseURL: false)
                let uploadType = components?.queryItems?.first(where: { $0.name == "uploadType" })?.value
                guard uploadType == "resumable" else {
                    return GoogleDriveHTTPResponse(statusCode: 400, data: Data(#"{"error":"expected_resumable"}"#.utf8))
                }
                let body = request.httpBody ?? Data()
                var extractedName = "Uploaded.saier"
                if let meta = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
                   let name = meta["name"] as? String
                {
                    extractedName = name
                }
                let sessionToken = "session-\(nextID)"
                nextID += 1
                pendingResumableNames[sessionToken] = extractedName
                return GoogleDriveHTTPResponse(
                    statusCode: 200,
                    headers: ["Location": "https://upload.googleapis.com/resumable/\(sessionToken)"],
                    data: Data()
                )
            }

            if method == "PATCH" && path.contains("/files/") {
                let id = url.lastPathComponent
                guard var entry = files[id],
                      let body = request.httpBody,
                      let obj = try? JSONSerialization.jsonObject(with: body) as? [String: Any],
                      let newName = obj["name"] as? String
                else {
                    return GoogleDriveHTTPResponse(statusCode: 404, data: Data())
                }
                entry.name = newName
                files[id] = entry
                let resp = SaierCloudArtworkStoreTests.jsonData([
                    "id": id,
                    "name": newName,
                    "mimeType": "application/vnd.saier.project",
                    "size": "\(entry.data.count)",
                    "createdTime": "2026-12-18T10:00:00Z",
                    "modifiedTime": "2026-12-18T10:06:00Z",
                    "trashed": false,
                    "appProperties": ["saierApp": "saier", "saierKind": "studio-project"],
                ])
                return GoogleDriveHTTPResponse(statusCode: 200, data: resp)
            }

            if method == "DELETE" && path.contains("/files/") {
                let id = url.lastPathComponent
                files.removeValue(forKey: id)
                return GoogleDriveHTTPResponse(statusCode: 204, data: Data())
            }

            return GoogleDriveHTTPResponse(statusCode: 404, data: Data())
        }

        func uploadFile(
            request: URLRequest,
            fromFile fileURL: URL,
            onProgress: @escaping @Sendable (Double) -> Void
        ) async throws -> GoogleDriveHTTPResponse {
            let sessionToken = request.url?.lastPathComponent ?? ""
            guard let name = pendingResumableNames.removeValue(forKey: sessionToken) else {
                return GoogleDriveHTTPResponse(statusCode: 404, data: Data())
            }
            let payload = try Data(contentsOf: fileURL)
            let id = "gd-\(sessionToken)"
            files[id] = (name, payload)
            onProgress(1.0)
            let resp = SaierCloudArtworkStoreTests.jsonData([
                "id": id,
                "name": name,
                "mimeType": "application/vnd.saier.project",
                "size": "\(payload.count)",
                "createdTime": "2026-12-18T10:00:00Z",
                "modifiedTime": "2026-12-18T10:05:00Z",
                "trashed": false,
                "appProperties": ["saierApp": "saier", "saierKind": "studio-project"],
            ])
            return GoogleDriveHTTPResponse(statusCode: 200, data: resp)
        }

        func download(
            request: URLRequest,
            to destinationURL: URL,
            maxBytes: Int64?,
            onProgress: @escaping @Sendable (Double) -> Void
        ) async throws -> Int64 {
            if let auth = request.value(forHTTPHeaderField: "Authorization") {
                authHeaders.append(auth)
            }
            if failNextDownload401 {
                failNextDownload401 = false
                throw YunleStorageError.httpFailure(status: 401, message: "google_drive_unauthorized")
            }
            let id = request.url!.lastPathComponent
            guard let entry = files[id] else {
                throw YunleStorageError.httpFailure(status: 404, message: "not_found")
            }
            if let maxBytes, Int64(entry.data.count) > maxBytes {
                throw YunleStorageError.tooLarge
            }
            let writtenData = corruptDownloadBytes ? Data(entry.data.dropLast(1)) : entry.data
            try writtenData.write(to: destinationURL, options: .atomic)
            onProgress(1.0)
            return Int64(writtenData.count)
        }
    }

    private func makeHarness(
        canAuthenticate: Bool = true,
        googleDriveBackend: (any CloudArtworkProviderBackend)? = nil,
        now: @escaping @Sendable () -> Date = { Date() }
    ) -> (
        store: SaierCloudArtworkStore,
        authStorage: InMemoryAuthStorage,
        authProvider: StorageAuthProvider,
        gateway: MockGateway,
        presigned: MockPresignedTransport,
        defaults: UserDefaults
    ) {
        let suite = "saier.cloud.tests.\(UUID().uuidString)"
        let defaults = UserDefaults(suiteName: suite)!
        addTeardownBlock { [suite] in
            UserDefaults(suiteName: suite)?.removePersistentDomain(forName: suite)
        }
        let authStorage = InMemoryAuthStorage()
        let authProvider = StorageAuthProvider()
        let gateway = MockGateway()
        let presigned = MockPresignedTransport()
        let subjectBox = YunleExpectedSubjectBox()

        let client = YunleAuthClient(
            config: SaierCloudArtworkStore.storageConfiguration,
            storage: authStorage,
            transport: { request in try await authProvider.respond(request) },
            subjectValidator: SaierCloudArtworkStore.makeSubjectValidator(gateway: gateway, expectedSubject: subjectBox),
            loadOnInit: false
        )
        let store = SaierCloudArtworkStore(
            client: client,
            gateway: gateway,
            presigned: presigned,
            defaults: defaults,
            canAuthenticate: canAuthenticate,
            expectedSubjectBox: subjectBox,
            googleDriveBackend: googleDriveBackend ?? GoogleDriveArtworkProvider(
                credentials: KeychainGoogleDriveCredentialStore(config: nil),
                transport: LiveGoogleDriveAPITransport(),
                now: now
            ),
            now: now
        )
        return (store, authStorage, authProvider, gateway, presigned, defaults)
    }

    private func callbackURL(for req: PendingSignInRequest, code: String = "code_1") -> URL {
        var components = URLComponents(string: "https://saier.yunle.fun/auth/macos/callback")!
        components.queryItems = [
            URLQueryItem(name: "code", value: code),
            URLQueryItem(name: "state", value: req.state),
            URLQueryItem(name: "iss", value: SaierCloudArtworkStore.storageConfiguration.issuerURL),
        ]
        return components.url!
    }

    nonisolated private static func jsonData(_ dict: [String: Any]) -> Data {
        try! JSONSerialization.data(withJSONObject: dict)
    }

    nonisolated private static func quotaDict(
        userId: String = "uid-A",
        availableBytes: Int64 = 1_000_000_000,
        singleFileLimitBytes: Int64 = 209_715_200,
        usedBytes: Int64 = 0
    ) -> [String: Any] {
        [
            "quotaBytes": 1_000_000_000,
            "baseQuotaBytes": 1_000_000_000,
            "addonQuotaBytes": 0,
            "bonusQuotaBytes": 0,
            "usedBytes": usedBytes,
            "reservedBytes": 0,
            "availableBytes": availableBytes,
            "singleFileLimitBytes": singleFileLimitBytes,
            "isOverQuota": false,
            "membership": [
                "isActive": true,
                "level": "pro",
                "expireAt": 1_798_761_600,
            ],
            "updatedAt": "2026-12-18T10:00:00Z",
            "userId": userId,
        ]
    }

    nonisolated private static func itemDict(
        id: String = "f-1",
        appId: String = "saier",
        kind: String = "studio-project",
        status: String = "active",
        userId: String = "uid-A",
        fileName: String = "Artwork.saier",
        contentType: String = "application/vnd.saier.project",
        sizeBytes: Int64 = 1024,
        updatedAt: String = "2026-12-18T10:00:00Z"
    ) -> [String: Any] {
        [
            "id": id,
            "appId": appId,
            "fileId": "file-\(id)",
            "reservationId": "res-\(id)",
            "storageKey": "users/\(userId)/saier/\(id).saier",
            "fileName": fileName,
            "kind": kind,
            "contentType": contentType,
            "sizeBytes": sizeBytes,
            "status": status,
            "createdAt": "2026-12-18T09:00:00Z",
            "updatedAt": updatedAt,
            "userId": userId,
        ]
    }

    private func connectUIDA(
        store: SaierCloudArtworkStore,
        gateway: MockGateway,
        initialItems: [[String: Any]] = []
    ) async {
        let quotaData = Self.jsonData(Self.quotaDict(userId: "uid-A"))
        let listData = Self.jsonData(["items": initialItems])
        await gateway.on("getStorageQuota") { _ in
            (200, quotaData)
        }
        await gateway.on("listStorageFiles") { _ in
            (200, listData)
        }
        store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 1)
        await store.awaitReconcileForTests()
        await store.connectStorage { req in self.callbackURL(for: req) }
    }

    private func writeTempSQLiteFile(in dir: URL, name: String = "sketch.saier") throws -> URL {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(name)
        var bytes = Data("SQLite format 3\0".utf8)
        bytes.append(Data(repeating: 0x42, count: 256))
        try bytes.write(to: url)
        return url
    }

    private func withIsolatedStudioEnv(_ body: () async throws -> Void) async throws {
        let rootDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-swift-cloud-env-\(UUID().uuidString)")
        let appDataDir = rootDir.appendingPathComponent("app-data")
        try FileManager.default.createDirectory(at: appDataDir, withIntermediateDirectories: true)

        let prevDataDir = ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"]
        let prevDisablePrefs = ProcessInfo.processInfo.environment["SAIER_DISABLE_PREFS"]
        setenv("SAIER_APP_DATA_DIR", appDataDir.path, 1)
        setenv("SAIER_DISABLE_PREFS", "1", 1)

        defer {
            if let prevDataDir {
                setenv("SAIER_APP_DATA_DIR", prevDataDir, 1)
            } else {
                unsetenv("SAIER_APP_DATA_DIR")
            }
            if let prevDisablePrefs {
                setenv("SAIER_DISABLE_PREFS", prevDisablePrefs, 1)
            } else {
                unsetenv("SAIER_DISABLE_PREFS")
            }
            try? FileManager.default.removeItem(at: rootDir)
        }

        try await body()
    }

    // MARK: - Tests

    func testConnectStorageRejectsCrossAccountSubjectBeforeKeychainWrite() async throws {
        let h = makeHarness()
        let otherQuotaData = Self.jsonData(Self.quotaDict(userId: "uid-OTHER"))
        await h.gateway.on("getStorageQuota") { _ in
            (200, otherQuotaData)
        }

        h.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 1)
        await h.store.awaitReconcileForTests()
        await h.store.connectStorage { req in self.callbackURL(for: req) }

        XCTAssertFalse(h.store.isConnected)
        XCTAssertEqual(h.store.failure, .accountMismatch)
        let persisted = try h.authStorage.readSession(namespace: SaierCloudArtworkStore.storageConfiguration.storageNamespace)
        XCTAssertNil(persisted)
    }

    func testConnectStorageCancellationIsSilentAndMatchPersists() async throws {
        let h = makeHarness()
        h.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 1)
        await h.store.awaitReconcileForTests()

        await h.store.connectStorage { _ in throw CancellationError() }
        XCTAssertFalse(h.store.isConnected)
        XCTAssertNil(h.store.failure)
        XCTAssertEqual(h.store.phase, .idle)

        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [Self.itemDict(id: "one", fileName: "Cloud One.saier")])
        XCTAssertTrue(h.store.isConnected)
        XCTAssertNil(h.store.failure)
        XCTAssertEqual(h.store.files.map(\.name), ["Cloud One"])
        let persisted = try h.authStorage.readSession(namespace: SaierCloudArtworkStore.storageConfiguration.storageNamespace)
        XCTAssertEqual(persisted?.uid, "uid-A")
    }

    func testAccountSwitchSignOutCancelledSwitchAndLockedDisconnect() async throws {
        let h = makeHarness()
        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [Self.itemDict(id: "a1", fileName: "A1.saier")])
        XCTAssertTrue(h.store.isConnected)

        // Cancelled switch pauses transfers and preserves A's session on resume.
        h.store.pauseForAccountSwitch()
        XCTAssertTrue(h.store.isPausedForAccountSwitch)
        let pausedUpload = await h.store.uploadArtwork(
            from: CloudSnapshotExportDTO(stagingDir: "/tmp", stagingPath: "/tmp/nonexistent", sizeBytes: 128),
            displayName: "Blocked"
        )
        XCTAssertFalse(pausedUpload)
        XCTAssertEqual(h.store.failure, .pausedForAccountSwitch)

        h.store.resumeAfterCancelledAccountSwitch()
        XCTAssertFalse(h.store.isPausedForAccountSwitch)
        XCTAssertNil(h.store.failure)
        XCTAssertTrue(h.store.isConnected)
        XCTAssertNotNil(try h.authStorage.readSession(namespace: SaierCloudArtworkStore.storageConfiguration.storageNamespace))

        // Account switch A -> B clears storage Keychain and state.
        h.store.handleAccountChange(platformUID: "uid-B", sessionGeneration: 2)
        await h.store.awaitReconcileForTests()
        XCTAssertFalse(h.store.isConnected)
        XCTAssertTrue(h.store.files.isEmpty)
        XCTAssertNil(h.store.quota)
        XCTAssertNil(try h.authStorage.readSession(namespace: SaierCloudArtworkStore.storageConfiguration.storageNamespace))

        // Reconnect as A and test locked Keychain during disconnectStorage() cannot resurrect A.
        await connectUIDA(store: h.store, gateway: h.gateway)
        XCTAssertTrue(h.store.isConnected)
        h.authStorage.writeError = TestError.locked
        await h.store.disconnectStorage()
        XCTAssertEqual(h.store.failure, .signOutFailed)
        XCTAssertFalse(h.store.isConnected)
        XCTAssertTrue(h.defaults.bool(forKey: "saier.storage.pendingLocalSignOut"))

        // Reconciling while Keychain is still locked fails disconnect again without re-connecting A.
        h.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 3)
        await h.store.awaitReconcileForTests()
        XCTAssertFalse(h.store.isConnected)

        // Once unlocked, pending disconnect wipes the storage session cleanly.
        h.authStorage.writeError = nil
        h.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 4)
        await h.store.awaitReconcileForTests()
        XCTAssertFalse(h.store.isConnected)
        XCTAssertFalse(h.defaults.bool(forKey: "saier.storage.pendingLocalSignOut"))
        XCTAssertNil(try h.authStorage.readSession(namespace: SaierCloudArtworkStore.storageConfiguration.storageNamespace))
    }

    func testUploadPrechecksFullLifecycleAndCancellation() async throws {
        let h = makeHarness()
        await connectUIDA(store: h.store, gateway: h.gateway)
        await h.gateway.clearCalls()

        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("saier-upload-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let fileURL = try writeTempSQLiteFile(in: tempDir)

        // 1. > 200 MiB rejected before reserveStorageUpload
        let hugeDTO = CloudSnapshotExportDTO(
            stagingDir: tempDir.path,
            stagingPath: fileURL.path,
            sizeBytes: UInt64(SaierCloudArtworkStore.maxSingleFileBytes + 1)
        )
        let hugeOk = await h.store.uploadArtwork(from: hugeDTO, displayName: "Huge")
        XCTAssertFalse(hugeOk)
        XCTAssertEqual(h.store.failure, .tooLarge)
        var actions = await h.gateway.recordedActions()
        XCTAssertTrue(actions.isEmpty)

        // 2. > quota.availableBytes rejected before reserveStorageUpload
        let smallQuotaData = Self.jsonData(Self.quotaDict(userId: "uid-A", availableBytes: 500))
        await h.gateway.on("getStorageQuota") { _ in
            (200, smallQuotaData)
        }
        let refreshedSmall = await h.store.refreshFiles()
        XCTAssertTrue(refreshedSmall)
        await h.gateway.clearCalls()

        let overQuotaDTO = CloudSnapshotExportDTO(
            stagingDir: tempDir.path,
            stagingPath: fileURL.path,
            sizeBytes: 600
        )
        let overQuotaOk = await h.store.uploadArtwork(from: overQuotaDTO, displayName: "OverQuota")
        XCTAssertFalse(overQuotaOk)
        XCTAssertEqual(h.store.failure, .quotaExceeded)
        actions = await h.gateway.recordedActions()
        XCTAssertTrue(actions.isEmpty)

        // Restore large quota for upload tests
        let largeQuotaData = Self.jsonData(Self.quotaDict(userId: "uid-A", availableBytes: 50_000_000))
        await h.gateway.on("getStorageQuota") { _ in
            (200, largeQuotaData)
        }
        let refreshedLarge = await h.store.refreshFiles()
        XCTAssertTrue(refreshedLarge)
        await h.gateway.clearCalls()

        // 3. Reject Authorization header in presigned upload instructions
        let leakReserveData = Self.jsonData([
            "file": Self.itemDict(id: "bad-hdr", status: "pending", sizeBytes: 272),
            "quota": Self.quotaDict(userId: "uid-A"),
            "upload": [
                "method": "PUT",
                "url": "https://r2.yunle.fun/upload/bad",
                "headers": ["Authorization": "Bearer leak"],
            ],
        ])
        await h.gateway.on("reserveStorageUpload") { _ in
            (200, leakReserveData)
        }
        let validDTO = CloudSnapshotExportDTO(
            stagingDir: tempDir.path,
            stagingPath: fileURL.path,
            sizeBytes: 272
        )
        let leakOk = await h.store.uploadArtwork(from: validDTO, displayName: "LeakCheck")
        XCTAssertFalse(leakOk)
        XCTAssertEqual(h.store.failure, .storageUnavailable)

        // 4. Reject non-HTTPS presigned URL
        let insecureReserveData = Self.jsonData([
            "file": Self.itemDict(id: "http-url", status: "pending", sizeBytes: 272),
            "quota": Self.quotaDict(userId: "uid-A"),
            "upload": [
                "method": "PUT",
                "url": "http://insecure.yunle.fun/upload/bad",
                "headers": ["Content-Type": "application/vnd.saier.project"],
            ],
        ])
        await h.gateway.on("reserveStorageUpload") { _ in
            (200, insecureReserveData)
        }
        let insecureOk = await h.store.uploadArtwork(from: validDTO, displayName: "InsecureCheck")
        XCTAssertFalse(insecureOk)
        XCTAssertEqual(h.store.failure, .storageUnavailable)

        // 5. Full valid reserve -> presigned PUT (no Auth header) -> finalize
        let validReserveData = Self.jsonData([
            "file": Self.itemDict(id: "up-1", status: "pending", fileName: "My_Sketch.saier", sizeBytes: 272),
            "quota": Self.quotaDict(userId: "uid-A", availableBytes: 49_999_728, usedBytes: 272),
            "upload": [
                "method": "PUT",
                "url": "https://r2.yunle.fun/object/up-1/upload",
                "headers": ["Content-Type": "application/vnd.saier.project"],
            ],
        ])
        let validFinalizeData = Self.jsonData([
            "file": Self.itemDict(id: "up-1", status: "active", fileName: "My_Sketch.saier", sizeBytes: 272),
            "quota": Self.quotaDict(userId: "uid-A", availableBytes: 49_999_728, usedBytes: 272),
        ])
        await h.gateway.on("reserveStorageUpload") { rec in
            let body = try JSONSerialization.jsonObject(with: rec.payloadJSON) as? [String: Any]
            guard body?["appId"] as? String == "saier",
                  body?["kind"] as? String == "studio-project",
                  body?["contentType"] as? String == "application/vnd.saier.project",
                  body?["fileName"] as? String == "My_Sketch.saier"
            else {
                return (400, Data(#"{"error":"unexpected_reserve_payload"}"#.utf8))
            }
            return (200, validReserveData)
        }
        await h.gateway.on("finalizeStorageUpload") { _ in
            (200, validFinalizeData)
        }
        await h.gateway.clearCalls()
        let uploadOk = await h.store.uploadArtwork(from: validDTO, displayName: "My/Sketch")
        XCTAssertTrue(uploadOk)
        XCTAssertEqual(h.store.uploadProgress, 1.0)
        XCTAssertEqual(h.store.files.first?.id, "up-1")
        XCTAssertEqual(h.store.files.first?.name, "My_Sketch")
        let recordedHeaders = await h.presigned.uploadedHeaders
        XCTAssertEqual(recordedHeaders.last?["Content-Type"], "application/vnd.saier.project")
        XCTAssertNil(recordedHeaders.last?["Authorization"])
        let flowActions = await h.gateway.recordedActions()
        XCTAssertEqual(flowActions, ["reserveStorageUpload", "finalizeStorageUpload"])

        // 6. Cancel mid-upload does not call finalizeStorageUpload
        let cancelReserveData = Self.jsonData([
            "file": Self.itemDict(id: "cancel-1", status: "pending", fileName: "CancelMe.saier", sizeBytes: 272),
            "quota": Self.quotaDict(userId: "uid-A"),
            "upload": [
                "method": "PUT",
                "url": "https://r2.yunle.fun/object/cancel-1/upload",
                "headers": ["Content-Type": "application/vnd.saier.project"],
            ],
        ])
        await h.gateway.on("reserveStorageUpload") { _ in
            (200, cancelReserveData)
        }
        await h.gateway.clearCalls()
        await h.presigned.holdNextUpload()
        let uploadTask = Task { @MainActor in
            await h.store.uploadArtwork(from: validDTO, displayName: "CancelMe")
        }
        await h.presigned.waitUntilHeldUploadStarts()
        h.store.cancelActiveTransfer()
        let cancelOk = await uploadTask.value
        XCTAssertFalse(cancelOk)
        XCTAssertEqual(h.store.failure, .cancelled)
        let cancelActions = await h.gateway.recordedActions()
        XCTAssertEqual(cancelActions, ["reserveStorageUpload"])
    }

    func testRefreshFilesFiltersOutWebProjectsAndForeignItems() async {
        let h = makeHarness()
        let mixed: [[String: Any]] = [
            Self.itemDict(id: "valid", appId: "saier", kind: "studio-project", status: "active", userId: "uid-A", fileName: "Valid.saier"),
            Self.itemDict(id: "web-proj", appId: "saier", kind: "project", status: "active", userId: "uid-A", fileName: "Web.saier.project.json", contentType: "application/json"),
            Self.itemDict(id: "brush", appId: "saier", kind: "brush-library", status: "active", userId: "uid-A", fileName: "Brushes.saier-brushes.json", contentType: "application/json"),
            Self.itemDict(id: "pending", appId: "saier", kind: "studio-project", status: "pending", userId: "uid-A", fileName: "Pending.saier"),
            Self.itemDict(id: "foreign", appId: "saier", kind: "studio-project", status: "active", userId: "uid-B", fileName: "Other.saier"),
            Self.itemDict(id: "oversize", appId: "saier", kind: "studio-project", status: "active", userId: "uid-A", fileName: "Huge.saier", sizeBytes: 250_000_000),
        ]
        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: mixed)
        // Oversized active studio-project items remain listed (e.g. post-downgrade) so users can still inspect or delete them.
        XCTAssertEqual(h.store.files.map(\.id), ["valid", "oversize"])
    }

    func testDownloadGuardsAndEndToEndRustFFISnapshotRoundTrip() async throws {
        try await withIsolatedStudioEnv {
            let h = makeHarness()
            let model = StudioModel()
            defer { model.shutdown() }

            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            XCTAssertTrue(model.snapshot.hasUnsavedChanges)
            XCTAssertNil(model.snapshot.currentProjectPath)
            let prevDirty = model.snapshot.hasUnsavedChanges

            let export = try XCTUnwrap(model.exportCloudSnapshot(includeTimelapse: false))
            defer { try? FileManager.default.removeItem(atPath: export.stagingDir) }

            XCTAssertTrue(export.ok)
            XCTAssertFalse(export.includedTimelapse)
            XCTAssertFalse(export.sha256.isEmpty)
            XCTAssertGreaterThan(export.sizeBytes, 0)
            // Exporting a cloud snapshot must not mutate editor state or recents.
            XCTAssertNil(model.snapshot.currentProjectPath)
            XCTAssertEqual(model.snapshot.hasUnsavedChanges, prevDirty)
            XCTAssertTrue(model.snapshot.recentArtworks.isEmpty)

            let snapshotSize = Int64(export.sizeBytes)
            let exportedItem = Self.itemDict(
                id: "ffi-1",
                fileName: "Sunset_Study.saier",
                contentType: "application/vnd.saier.project",
                sizeBytes: snapshotSize
            )
            let reserveData = Self.jsonData([
                "file": exportedItem,
                "quota": Self.quotaDict(userId: "uid-A"),
                "upload": [
                    "method": "PUT",
                    "url": "https://r2.yunle.fun/object/ffi-1/upload",
                ],
            ])
            let finalizeData = Self.jsonData([
                "file": exportedItem,
                "quota": Self.quotaDict(userId: "uid-A"),
            ])

            await connectUIDA(store: h.store, gateway: h.gateway)
            await h.gateway.on("reserveStorageUpload") { _ in
                (200, reserveData)
            }
            await h.gateway.on("finalizeStorageUpload") { _ in
                (200, finalizeData)
            }
            let uploadOk = await h.store.uploadArtwork(from: export, displayName: "Sunset/Study.saier")
            XCTAssertTrue(uploadOk)
            let item = try XCTUnwrap(h.store.files.first)

            // Guard 1: Non-HTTPS download URL rejected
            let insecureDlData = Self.jsonData([
                "downloadUrl": "http://r2.yunle.fun/object/ffi-1/download",
                "file": exportedItem,
                "quota": Self.quotaDict(userId: "uid-A"),
            ])
            await h.gateway.on("downloadStorageFile") { _ in
                (200, insecureDlData)
            }
            do {
                _ = try await h.store.downloadArtwork(item)
                XCTFail("Expected non-HTTPS URL rejection")
            } catch {}
            XCTAssertEqual(h.store.failure, .downloadFailed)

            // Guard 2: Non-SQLite magic bytes rejected
            let httpsDlData = Self.jsonData([
                "downloadUrl": "https://r2.yunle.fun/object/ffi-1/download",
                "file": exportedItem,
                "quota": Self.quotaDict(userId: "uid-A"),
            ])
            await h.gateway.on("downloadStorageFile") { _ in
                (200, httpsDlData)
            }
            await h.presigned.setDownloadOverride { _, destURL, _ in
                let bad = Data(repeating: 0x5A, count: Int(snapshotSize))
                try bad.write(to: destURL)
                return snapshotSize
            }
            do {
                _ = try await h.store.downloadArtwork(item)
                XCTFail("Expected SQLite magic rejection")
            } catch {}
            XCTAssertEqual(h.store.failure, .invalidProject)

            // Guard 3: Oversize stream rejected
            await h.presigned.setDownloadOverride { _, _, _ in
                throw YunleStorageError.tooLarge
            }
            do {
                _ = try await h.store.downloadArtwork(item)
                XCTFail("Expected oversize rejection")
            } catch {}
            XCTAssertEqual(h.store.failure, .tooLarge)

            // Full happy round-trip: download real uploaded SQLite bytes -> open in detached tab
            await h.presigned.clearDownloadOverride()
            let downloadedURL = try await h.store.downloadArtwork(item)
            defer { try? FileManager.default.removeItem(at: downloadedURL.deletingLastPathComponent()) }
            XCTAssertTrue(SaierCloudArtworkStore.hasValidSQLiteHeader(at: downloadedURL))

            XCTAssertTrue(model.openCloudProjectSnapshot(at: downloadedURL, title: "Sunset Study", openInNewTab: true))
            XCTAssertEqual(model.snapshot.tabs.count, 2)
            XCTAssertEqual(model.snapshot.tabs.first(where: \.active)?.title, "Sunset Study")
            XCTAssertNil(model.snapshot.currentProjectPath)
            XCTAssertFalse(model.snapshot.hasUnsavedChanges)
            XCTAssertTrue(model.snapshot.recentArtworks.isEmpty)
        }
    }

    func testRenameDeleteAnd401SingleRefreshRetry() async throws {
        let h = makeHarness()
        let initial = Self.itemDict(id: "item-1", fileName: "Old Name.saier")
        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [initial])
        let item = try XCTUnwrap(h.store.files.first)

        // Rename with 401 -> refresh -> retry 200
        await h.gateway.clearCalls()
        await h.gateway.enqueueStatus(401, body: Data(#"{"error":"expired"}"#.utf8))
        let renamedData = Self.jsonData([
            "file": Self.itemDict(id: "item-1", fileName: "Cloud V2.saier"),
            "quota": Self.quotaDict(userId: "uid-A"),
        ])
        await h.gateway.on("renameStorageFile") { rec in
            let body = try JSONSerialization.jsonObject(with: rec.payloadJSON) as? [String: Any]
            guard body?["fileName"] as? String == "Cloud V2.saier" else {
                return (400, Data(#"{"error":"bad_rename_payload"}"#.utf8))
            }
            return (200, renamedData)
        }
        let renameOk = await h.store.renameArtwork(item, newName: "Cloud V2")
        XCTAssertTrue(renameOk)
        XCTAssertEqual(h.store.files.first?.name, "Cloud V2")
        let refreshCount = await h.authProvider.refreshes()
        XCTAssertEqual(refreshCount, 1)

        // Delete updates files and quota
        let deletedData = Self.jsonData(["quota": Self.quotaDict(userId: "uid-A", usedBytes: 0)])
        await h.gateway.on("deleteStorageFile") { _ in
            (200, deletedData)
        }
        let renamedItem = try XCTUnwrap(h.store.files.first)
        let deleteOk = await h.store.deleteArtwork(renamedItem)
        XCTAssertTrue(deleteOk)
        XCTAssertTrue(h.store.files.isEmpty)

        // Double 401 across both concurrent refreshFiles() calls marks needsReauth and disconnects
        await h.gateway.enqueueStatus(401, body: Data(#"{"error":"expired_1"}"#.utf8))
        await h.gateway.enqueueStatus(401, body: Data(#"{"error":"expired_2"}"#.utf8))
        await h.gateway.enqueueStatus(401, body: Data(#"{"error":"expired_3"}"#.utf8))
        await h.gateway.enqueueStatus(401, body: Data(#"{"error":"expired_4"}"#.utf8))
        let double401Ok = await h.store.refreshFiles()
        XCTAssertFalse(double401Ok)
        XCTAssertFalse(h.store.isConnected)
        XCTAssertTrue(h.store.needsReauth)
        XCTAssertEqual(h.store.failure, .reauthRequired)
    }

    func testSingleClientIDAndUniversalMembershipQuotaExceeding200MiB() async throws {
        // Reuses single saier-macos clientID & callback URI with strict resource & namespace isolation.
        XCTAssertEqual(SaierCloudArtworkStore.storageConfiguration.clientID, "saier-macos")
        XCTAssertEqual(SaierCloudArtworkStore.storageConfiguration.clientID, SaierAccountStore.configuration.clientID)
        XCTAssertEqual(SaierCloudArtworkStore.storageConfiguration.redirect.uriString, "https://saier.yunle.fun/auth/macos/callback")
        XCTAssertEqual(SaierCloudArtworkStore.storageConfiguration.resource, "https://storage.yunle.fun")
        XCTAssertEqual(SaierCloudArtworkStore.storageConfiguration.storageNamespace, "saier.production.macos.storage")
        XCTAssertNotEqual(SaierCloudArtworkStore.storageConfiguration.storageNamespace, SaierAccountStore.configuration.storageNamespace)

        let h = makeHarness()
        let limit512MiB: Int64 = 512 * 1024 * 1024
        let size300MiB: Int64 = 300 * 1024 * 1024
        let size513MiB: Int64 = 513 * 1024 * 1024

        let initialQuota = Self.jsonData(Self.quotaDict(
            userId: "uid-A",
            availableBytes: 2_000_000_000,
            singleFileLimitBytes: limit512MiB
        ))
        let largeItemData = Self.jsonData([
            "items": [
                Self.itemDict(id: "big-1", fileName: "Large Canvas.saier", sizeBytes: size300MiB),
            ],
        ])

        await h.gateway.on("getStorageQuota") { _ in (200, initialQuota) }
        await h.gateway.on("listStorageFiles") { _ in (200, largeItemData) }

        h.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 1)
        await h.store.awaitReconcileForTests()
        await h.store.connectStorage { req in self.callbackURL(for: req) }

        // Server universal singleFileLimitBytes (512 MiB) is honored without 200 MiB client clamping.
        XCTAssertEqual(h.store.effectiveMaxBytes, limit512MiB)
        XCTAssertEqual(h.store.files.map(\.id), ["big-1"])
        XCTAssertEqual(h.store.files.first?.sizeBytes, size300MiB)

        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("saier-large-precheck-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let fileURL = try writeTempSQLiteFile(in: tempDir)

        // Precheck rejects 513 MiB (> 512 MiB), but allows 300 MiB (< 512 MiB).
        let overServerDTO = CloudSnapshotExportDTO(stagingDir: tempDir.path, stagingPath: fileURL.path, sizeBytes: UInt64(size513MiB))
        let overOk = await h.store.uploadArtwork(from: overServerDTO, displayName: "TooBig513")
        XCTAssertFalse(overOk)
        XCTAssertEqual(h.store.failure, .tooLarge)

        let upload300Reserve = Self.jsonData([
            "file": Self.itemDict(id: "big-2", status: "pending", fileName: "Big300.saier", sizeBytes: size300MiB),
            "quota": Self.quotaDict(userId: "uid-A", availableBytes: 2_000_000_000, singleFileLimitBytes: limit512MiB),
            "upload": ["method": "PUT", "url": "https://r2.yunle.fun/object/big-2/upload"],
        ])
        let upload300Finalize = Self.jsonData([
            "file": Self.itemDict(id: "big-2", status: "active", fileName: "Big300.saier", sizeBytes: size300MiB),
            "quota": Self.quotaDict(userId: "uid-A", availableBytes: 1_700_000_000, singleFileLimitBytes: limit512MiB, usedBytes: size300MiB),
        ])
        await h.gateway.on("reserveStorageUpload") { _ in (200, upload300Reserve) }
        await h.gateway.on("finalizeStorageUpload") { _ in (200, upload300Finalize) }

        let allowed300DTO = CloudSnapshotExportDTO(stagingDir: tempDir.path, stagingPath: fileURL.path, sizeBytes: UInt64(size300MiB))
        let allowedOk = await h.store.uploadArtwork(from: allowed300DTO, displayName: "Big300")
        XCTAssertTrue(allowedOk)
        XCTAssertTrue(h.store.files.contains(where: { $0.id == "big-2" && $0.sizeBytes == size300MiB }))
    }

    func testAbstractProviderGoogleDriveMemberGateIsolationAndLifecycle() async throws {
        // 1. Unconfigured connector starts in .membershipChecking, then reports .requiresActiveMembership for non-members and .notConfigured for members.
        let unconfiguredHarness = makeHarness()
        unconfiguredHarness.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 1)
        await unconfiguredHarness.store.awaitReconcileForTests()
        XCTAssertEqual(unconfiguredHarness.store.availability(for: .googleDrive), .membershipChecking)

        unconfiguredHarness.store.handleMembershipChange(isActive: false)
        await unconfiguredHarness.store.awaitReconcileForTests()
        XCTAssertEqual(unconfiguredHarness.store.availability(for: .googleDrive), .requiresActiveMembership)

        unconfiguredHarness.store.handleMembershipChange(isActive: true)
        await unconfiguredHarness.store.awaitReconcileForTests()
        XCTAssertEqual(unconfiguredHarness.store.availability(for: .googleDrive), .notConfigured)

        // 2. Configured Google Drive provider gated strictly on active YunLeFun membership.
        let driveCredentials = MockGoogleDriveCredentials()
        let driveTransport = MockGoogleDriveTransport()
        let driveBackend = GoogleDriveArtworkProvider(credentials: driveCredentials, transport: driveTransport)
        let h = makeHarness(googleDriveBackend: driveBackend)

        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [Self.itemDict(id: "cos-1", fileName: "COS File.saier")])
        XCTAssertTrue(h.store.isProviderConnected(.yunlefunStorage))
        XCTAssertEqual(h.store.availability(for: .googleDrive), .membershipChecking)
        h.store.handleMembershipChange(isActive: false)
        await h.store.awaitReconcileForTests()
        XCTAssertEqual(h.store.availability(for: .googleDrive), .requiresActiveMembership)

        // Non-member attempting Google Drive connect is blocked cleanly without hitting Drive.
        h.store.selectProvider(.googleDrive)
        await h.store.connectStorage()
        XCTAssertFalse(h.store.isConnected)
        XCTAssertEqual(h.store.failure, .membershipRequired)
        let connectCountNonMember = await driveCredentials.connectCalls
        XCTAssertEqual(connectCountNonMember, 0)

        // Activate membership -> Google Drive unlocks and connects independently.
        h.store.handleMembershipChange(isActive: true)
        await h.store.awaitReconcileForTests()
        XCTAssertEqual(h.store.availability(for: .googleDrive), .available)

        await h.store.connectStorage()
        XCTAssertTrue(h.store.isConnected)
        XCTAssertTrue(h.store.isProviderConnected(.googleDrive))
        XCTAssertTrue(h.store.isProviderConnected(.yunlefunStorage))
        XCTAssertEqual(h.store.quotaSummary?.isUniversalYunlefunQuota, false)

        // Upload -> list -> download -> rename -> delete on Google Drive
        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("saier-gdrive-test-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let sqliteURL = try writeTempSQLiteFile(in: tempDir, name: "drive-work.saier")
        let dto = CloudSnapshotExportDTO(stagingDir: tempDir.path, stagingPath: sqliteURL.path, sizeBytes: 272)

        let upOk = await h.store.uploadArtwork(from: dto, displayName: "Drive Sketch")
        XCTAssertTrue(upOk)
        let driveItem = try XCTUnwrap(h.store.files.first)
        XCTAssertEqual(driveItem.providerID, .googleDrive)
        XCTAssertEqual(driveItem.name, "Drive Sketch")

        let downloadedURL = try await h.store.downloadArtwork(driveItem)
        defer { try? FileManager.default.removeItem(at: downloadedURL.deletingLastPathComponent()) }
        XCTAssertTrue(SaierCloudArtworkStore.hasValidSQLiteHeader(at: downloadedURL))

        let renameOk = await h.store.renameArtwork(driveItem, newName: "Drive Renamed")
        XCTAssertTrue(renameOk)
        XCTAssertEqual(h.store.files.first?.name, "Drive Renamed")

        let refreshOk = await h.store.refreshFiles()
        XCTAssertTrue(refreshOk)
        XCTAssertEqual(h.store.files.first?.name, "Drive Renamed")

        // Google API traffic must carry ONLY Google tokens, never YunLeFun storage/platform tokens.
        let headers = await driveTransport.authHeaders
        XCTAssertFalse(headers.isEmpty)
        XCTAssertTrue(headers.allSatisfy { $0 == "Bearer gdrive-at-1" })

        // Expiring membership clears & disconnects Google Drive while preserving COS intact!
        h.store.handleMembershipChange(isActive: false)
        await h.store.awaitReconcileForTests()
        XCTAssertFalse(h.store.isProviderConnected(.googleDrive))
        XCTAssertTrue(h.store.files.isEmpty)
        XCTAssertEqual(h.store.failure, .membershipRequired)

        h.store.selectProvider(.yunlefunStorage)
        XCTAssertTrue(h.store.isConnected)
        XCTAssertEqual(h.store.files.map(\.id), ["cos-1"])

        // Delete back on COS works after switching provider, and account signOut wipes all providers.
        h.store.handleMembershipChange(isActive: true)
        await h.store.awaitReconcileForTests()
        h.store.selectProvider(.googleDrive)
        await h.store.connectStorage()
        let reconnectedDriveItem = try XCTUnwrap(h.store.files.first)
        let delOk = await h.store.deleteArtwork(reconnectedDriveItem)
        XCTAssertTrue(delOk)
        XCTAssertTrue(h.store.files.isEmpty)

        h.store.handleAccountChange(platformUID: nil, sessionGeneration: 2)
        await h.store.awaitReconcileForTests()
        XCTAssertFalse(h.store.isProviderConnected(.googleDrive))
        XCTAssertFalse(h.store.isProviderConnected(.yunlefunStorage))
    }

    // MARK: - Hardened Auth, Eligibility, Drive PKCE/Resumable, Concurrency & Quota Regressions

    private final class MutableClock: @unchecked Sendable {
        private let lock = NSLock()
        private var current: Date

        init(_ initial: Date = Date(timeIntervalSince1970: 1_750_000_000)) {
            self.current = initial
        }

        func now() -> Date {
            lock.withLock { current }
        }

        func advance(by seconds: TimeInterval) {
            lock.withLock { current = current.addingTimeInterval(seconds) }
        }
    }

    private final class InMemoryDriveKeychain: GoogleDriveKeychainBacking, @unchecked Sendable {
        private let lock = NSLock()
        private var storage: [String: Data] = [:]
        private(set) var deleteCount = 0

        func load(namespace: String) -> Data? {
            lock.withLock { storage[namespace] }
        }

        func save(_ data: Data, namespace: String) -> Bool {
            lock.withLock {
                storage[namespace] = data
                return true
            }
        }

        func delete(namespace: String) -> Bool {
            lock.withLock {
                deleteCount += 1
                storage.removeValue(forKey: namespace)
                return true
            }
        }
    }

    func testReauthRequiredSuspendsCOSAndDriveWithoutWipingDriveCredentials() async throws {
        let driveCredentials = MockGoogleDriveCredentials()
        let driveTransport = MockGoogleDriveTransport()
        let driveBackend = GoogleDriveArtworkProvider(credentials: driveCredentials, transport: driveTransport)
        let h = makeHarness(googleDriveBackend: driveBackend)

        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [Self.itemDict(id: "cos-1", fileName: "A.saier")])
        h.store.handleMembershipSnapshot(SaierMembershipSnapshot(status: .active, level: "pro"))
        await h.store.awaitReconcileForTests()
        h.store.selectProvider(.googleDrive)
        await h.store.connectStorage()
        XCTAssertTrue(h.store.isProviderConnected(.yunlefunStorage))
        XCTAssertTrue(h.store.isProviderConnected(.googleDrive))

        // Transition platform session to reauthRequired keeping uid-A unchanged:
        // must suspend BOTH providers without deleting Drive credentials from Keychain.
        h.store.handleAuthContextChange(SaierPlatformAuthContext(status: .reauthRequired, uid: "uid-A", sessionID: "sess-1", generation: 2))
        await h.store.awaitReconcileForTests()

        XCTAssertFalse(h.store.isProviderConnected(.yunlefunStorage))
        XCTAssertFalse(h.store.isProviderConnected(.googleDrive))
        XCTAssertTrue(h.store.providerNeedsReauth(.yunlefunStorage))
        XCTAssertTrue(h.store.providerNeedsReauth(.googleDrive))
        let disconnectCountAfterReauth = await driveCredentials.disconnectCalls
        XCTAssertEqual(disconnectCountAfterReauth, 0)

        let refreshBlocked = await h.store.refreshFiles()
        XCTAssertFalse(refreshBlocked)
        XCTAssertEqual(h.store.failure, .platformSignInRequired)

        // Restoring platform .authenticated restores Drive automatically from preserved Keychain session.
        h.store.handleAuthContextChange(SaierPlatformAuthContext(status: .authenticated, uid: "uid-A", sessionID: "sess-1", generation: 3))
        await h.store.awaitReconcileForTests()
        XCTAssertTrue(h.store.isProviderConnected(.yunlefunStorage))
        XCTAssertTrue(h.store.isProviderConnected(.googleDrive))
    }

    func testMembershipEligibilityPreservesDriveDuringColdStartAndOutageAndWipesOnExpiration() async throws {
        let clock = MutableClock()
        let driveCredentials = MockGoogleDriveCredentials()
        let driveTransport = MockGoogleDriveTransport()
        let driveBackend = GoogleDriveArtworkProvider(
            credentials: driveCredentials,
            transport: driveTransport,
            now: { clock.now() }
        )
        let h = makeHarness(googleDriveBackend: driveBackend, now: { clock.now() })
        await driveCredentials.seedSession(ownerUID: "uid-A")

        // 1. Cold start (.unknown -> .checking): Drive stays blocked in .membershipChecking, creds NOT wiped.
        h.store.handleAuthContextChange(SaierPlatformAuthContext(status: .authenticated, uid: "uid-A", sessionID: "s1", generation: 1))
        await h.store.awaitReconcileForTests()
        XCTAssertEqual(h.store.availability(for: .googleDrive), .membershipChecking)
        XCTAssertFalse(h.store.isProviderConnected(.googleDrive))
        let disconnectsAtChecking = await driveCredentials.disconnectCalls
        XCTAssertEqual(disconnectsAtChecking, 0)

        // 2. Transient outage (.unavailable): preserves Keychain creds while blocking operations.
        h.store.handleMembershipSnapshot(SaierMembershipSnapshot(status: .unavailable, level: "pro"))
        await h.store.awaitReconcileForTests()
        XCTAssertEqual(h.store.availability(for: .googleDrive), .membershipUnavailable)
        XCTAssertFalse(h.store.isProviderConnected(.googleDrive))
        let disconnectsAtUnavailable = await driveCredentials.disconnectCalls
        XCTAssertEqual(disconnectsAtUnavailable, 0)

        // 3. Recovery to active with future expireAt: restores connection seamlessly!
        let futureExpire = clock.now().addingTimeInterval(600)
        h.store.handleMembershipSnapshot(SaierMembershipSnapshot(status: .active, level: "pro", expireAt: futureExpire))
        await h.store.awaitReconcileForTests()
        XCTAssertEqual(h.store.availability(for: .googleDrive), .available)
        XCTAssertTrue(h.store.isProviderConnected(.googleDrive))

        // 4. Clock advances past expireAt: delivery of stale active snapshot OR confirmed .expired wipes Drive creds.
        clock.advance(by: 700)
        h.store.handleMembershipSnapshot(SaierMembershipSnapshot(status: .active, level: "pro", expireAt: futureExpire))
        await h.store.awaitReconcileForTests()
        XCTAssertEqual(h.store.availability(for: .googleDrive), .requiresActiveMembership)
        XCTAssertFalse(h.store.isProviderConnected(.googleDrive))
        let disconnectsAtExpiry = await driveCredentials.disconnectCalls
        XCTAssertEqual(disconnectsAtExpiry, 1)
    }

    func testKeychainGoogleDriveCredentialStorePKCEExchangeRefreshCancelAndWipe() async throws {
        let clock = MutableClock()
        let keychain = InMemoryDriveKeychain()
        let config = GoogleDriveOAuthConfiguration(
            clientID: "test-gdrive-client.apps.googleusercontent.com",
            redirectURI: "com.googleusercontent.apps.test-gdrive-client:/oauth2redirect/google"
        )
        let httpState = LockIsolatedCounter()
        let credStore = KeychainGoogleDriveCredentialStore(
            config: config,
            useDataProtectionKeychain: false,
            keychain: keychain,
            http: { req in
                let path = req.url?.path ?? ""
                if path.hasSuffix("/token") {
                    let body = String(data: req.httpBody ?? Data(), encoding: .utf8) ?? ""
                    let step = httpState.next()
                    if body.contains("grant_type=authorization_code") {
                        XCTAssertTrue(body.contains("code_verifier="))
                        XCTAssertTrue(body.contains("code=auth-code-1"))
                        return (200, Data(#"{"access_token":"at-initial","refresh_token":"rt-1","expires_in":120}"#.utf8))
                    }
                    if body.contains("grant_type=refresh_token") {
                        XCTAssertTrue(body.contains("refresh_token=rt-1"))
                        if step >= 4 {
                            return (400, Data(#"{"error":"invalid_grant"}"#.utf8))
                        }
                        return (200, Data(#"{"access_token":"at-refreshed","expires_in":3600}"#.utf8))
                    }
                }
                if path.hasSuffix("/about") {
                    return (200, Data(#"{"user":{"permissionId":"gperm-pkce"}}"#.utf8))
                }
                return (404, Data())
            },
            now: { clock.now() }
        )

        // State mismatch rejected
        do {
            _ = try await credStore.connect(forPlatformUID: "uid-A") { _ in
                URL(string: "com.googleusercontent.apps.test-gdrive-client:/oauth2redirect/google?code=bad&state=wrong")!
            }
            XCTFail("Expected state mismatch failure")
        } catch let err as YunleStorageError {
            XCTAssertEqual(err, .reauthRequired)
        }

        // Valid PKCE S256 connect exchanges code_verifier and persists to Keychain
        let session = try await credStore.connect(forPlatformUID: "uid-A") { req in
            let items = URLComponents(url: req.authorizationURL, resolvingAgainstBaseURL: false)?.queryItems ?? []
            XCTAssertEqual(items.first(where: { $0.name == "code_challenge_method" })?.value, "S256")
            XCTAssertNotNil(items.first(where: { $0.name == "code_challenge" })?.value)
            return URL(string: "com.googleusercontent.apps.test-gdrive-client:/oauth2redirect/google?code=auth-code-1&state=\(req.state)")!
        }
        XCTAssertEqual(session.accountID, "gperm-pkce")
        XCTAssertEqual(session.accessToken, "at-initial")
        XCTAssertNotNil(keychain.load(namespace: config.storageNamespace))

        // Token near/past expiry refreshes and persists rotated access token while keeping refreshToken
        clock.advance(by: 100)
        let refreshed = try await credStore.accessToken(forPlatformUID: "uid-A", forceRefresh: false)
        XCTAssertEqual(refreshed, "at-refreshed")

        // Cross-account session check deletes uid-A token instead of leaking across uid-B
        let crossSession = await credStore.currentSession(forPlatformUID: "uid-B")
        XCTAssertNil(crossSession)
        XCTAssertNil(keychain.load(namespace: config.storageNamespace))

        // Reconnect and test 400 invalid_grant wipe + reauthRequired
        _ = try await credStore.connect(forPlatformUID: "uid-A") { req in
            URL(string: "com.googleusercontent.apps.test-gdrive-client:/oauth2redirect/google?code=auth-code-1&state=\(req.state)")!
        }
        clock.advance(by: 5000)
        do {
            _ = try await credStore.accessToken(forPlatformUID: "uid-A", forceRefresh: false)
            XCTFail("Expected invalid_grant reauthRequired")
        } catch let err as YunleStorageError {
            XCTAssertEqual(err, .reauthRequired)
        }
        XCTAssertNil(keychain.load(namespace: config.storageNamespace))

        // Cancellation during interactive auth
        let cancelTask = Task {
            try await credStore.connect(forPlatformUID: "uid-A") { _ in
                try await Task.sleep(for: .seconds(5))
                return URL(string: "https://example.com")!
            }
        }
        try await Task.sleep(for: .milliseconds(20))
        await credStore.cancelConnect()
        do {
            _ = try await cancelTask.value
            XCTFail("Expected cancelled error")
        } catch let err as YunleStorageError {
            XCTAssertEqual(err, .cancelled)
        }
    }

    func testGoogleDriveResumableUploadAndDownload401RetryAndSizeVerification() async throws {
        let driveCredentials = MockGoogleDriveCredentials()
        let driveTransport = MockGoogleDriveTransport()
        let driveBackend = GoogleDriveArtworkProvider(credentials: driveCredentials, transport: driveTransport)
        let h = makeHarness(googleDriveBackend: driveBackend)

        await connectUIDA(store: h.store, gateway: h.gateway)
        h.store.handleMembershipSnapshot(SaierMembershipSnapshot(status: .active, level: "pro"))
        await h.store.awaitReconcileForTests()
        h.store.selectProvider(.googleDrive)
        await h.store.connectStorage()

        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("saier-resumable-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let sqliteURL = try writeTempSQLiteFile(in: tempDir, name: "resumable.saier")
        let dto = CloudSnapshotExportDTO(stagingDir: tempDir.path, stagingPath: sqliteURL.path, sizeBytes: 272)

        let upOk = await h.store.uploadArtwork(from: dto, displayName: "Resumable")
        XCTAssertTrue(upOk)
        let initReqs = await driveTransport.uploadSessionRequests
        XCTAssertEqual(initReqs.count, 1)
        XCTAssertEqual(initReqs[0].value(forHTTPHeaderField: "X-Upload-Content-Length"), "272")
        // Metadata initiate body must stay tiny JSON, never embedding file bytes in memory.
        XCTAssertLessThan(initReqs[0].httpBody?.count ?? 0, 256)

        // Download 401 -> forceRefresh retry -> 200 success
        let item = try XCTUnwrap(h.store.files.first)
        await driveTransport.setFailNextDownload401(true)
        let dlURL = try await h.store.downloadArtwork(item)
        defer { try? FileManager.default.removeItem(at: dlURL.deletingLastPathComponent()) }
        XCTAssertTrue(SaierCloudArtworkStore.hasValidSQLiteHeader(at: dlURL))
        let refreshes = await driveCredentials.refreshCalls
        XCTAssertEqual(refreshes, 1)

        // Corrupted byte count rejected with .invalidProject
        await driveTransport.setCorruptDownloadBytes(true)
        do {
            _ = try await h.store.downloadArtwork(item)
            XCTFail("Expected truncated download rejection")
        } catch {}
        XCTAssertEqual(h.store.failure, .invalidProject)
    }

    func testLockedTransferTaskBoxCancelsImmediatelyWhenCancelledBeforeInstall() {
        let box = LockedTransferTaskBox()
        box.cancel()
        XCTAssertTrue(box.isAlreadyCancelled)
        let session = URLSession(configuration: .ephemeral)
        defer { session.finishTasksAndInvalidate() }
        let task = session.dataTask(with: URL(string: "https://storage.yunle.fun/test")!)
        let installed = box.install(task)
        XCTAssertFalse(installed)
        XCTAssertNil(box.taskIdentifier)
    }

    func testConcurrentStoreOperationsDoNotOverlap() async throws {
        let h = makeHarness()
        let initial = Self.itemDict(id: "item-lock", fileName: "Lock.saier")
        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [initial])
        let item = try XCTUnwrap(h.store.files.first)

        let gate = AsyncGate()
        let initialListData = Self.jsonData(["items": [initial]])
        await h.gateway.on("listStorageFiles") { _ in
            await gate.arriveAndWait()
            return (200, initialListData)
        }
        await h.gateway.clearCalls()

        let firstTask = Task { @MainActor in
            await h.store.refreshFiles()
        }
        await gate.waitUntilArrived()
        XCTAssertTrue(h.store.phase.isBusy)

        // Overlapping operation rejected synchronously before mutating phase or hitting gateway.
        let overlappedOk = await h.store.renameArtwork(item, newName: "Blocked")
        XCTAssertFalse(overlappedOk)
        let actionsDuringBusy = await h.gateway.recordedActions()
        XCTAssertFalse(actionsDuringBusy.contains("renameStorageFile"))

        await gate.release()
        let firstOk = await firstTask.value
        XCTAssertTrue(firstOk)
        XCTAssertEqual(h.store.phase, .idle)
    }

    func testPostDowngradeRetainsOversizedCOSFilesAndPreUploadFetchesMissingQuota() async throws {
        let h = makeHarness()
        let size300MiB: Int64 = 300 * 1024 * 1024
        let size200MiB: Int64 = 200 * 1024 * 1024
        let size512MiB: Int64 = 512 * 1024 * 1024
        let oversizedItem = Self.itemDict(id: "legacy-big", fileName: "LegacyBig.saier", sizeBytes: size300MiB)

        // 1. After downgrade (singleFileLimitBytes drops to 200 MiB), existing 300 MiB file remains visible & deletable.
        await connectUIDA(store: h.store, gateway: h.gateway, initialItems: [oversizedItem])
        XCTAssertEqual(h.store.files.map(\.id), ["legacy-big"])

        let afterDeleteQuotaData = Self.jsonData(["quota": Self.quotaDict(userId: "uid-A", singleFileLimitBytes: size200MiB, usedBytes: 0)])
        await h.gateway.on("deleteStorageFile") { _ in
            (200, afterDeleteQuotaData)
        }
        let target = try XCTUnwrap(h.store.files.first)
        let deleted = await h.store.deleteArtwork(target)
        XCTAssertTrue(deleted)
        XCTAssertTrue(h.store.files.isEmpty)

        // 2. When quotaSummary is still nil (e.g. initial list failed), upload >200 MiB fetches quota first instead of false .tooLarge.
        let h2 = makeHarness()
        let tempDir = FileManager.default.temporaryDirectory.appendingPathComponent("saier-prequota-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: tempDir) }
        let fileURL = try writeTempSQLiteFile(in: tempDir)
        let bigDTO = CloudSnapshotExportDTO(stagingDir: tempDir.path, stagingPath: fileURL.path, sizeBytes: UInt64(size300MiB))

        let listCounter = LockIsolatedCounter()
        await h2.gateway.on("getStorageQuota") { _ in
            (200, Self.jsonData(Self.quotaDict(userId: "uid-A", availableBytes: 2_000_000_000, singleFileLimitBytes: size512MiB)))
        }
        await h2.gateway.on("listStorageFiles") { _ in
            if listCounter.next() == 1 {
                return (500, Data(#"{"error":"transient"}"#.utf8))
            }
            return (200, Self.jsonData(["items": []]))
        }
        await h2.gateway.on("reserveStorageUpload") { _ in
            (200, Self.jsonData([
                "file": Self.itemDict(id: "vip-300", status: "pending", fileName: "VIP.saier", sizeBytes: size300MiB),
                "quota": Self.quotaDict(userId: "uid-A", availableBytes: 2_000_000_000, singleFileLimitBytes: size512MiB),
                "upload": ["method": "PUT", "url": "https://r2.yunle.fun/object/vip-300/upload"],
            ]))
        }
        await h2.gateway.on("finalizeStorageUpload") { _ in
            (200, Self.jsonData([
                "file": Self.itemDict(id: "vip-300", status: "active", fileName: "VIP.saier", sizeBytes: size300MiB),
                "quota": Self.quotaDict(userId: "uid-A", availableBytes: 1_700_000_000, singleFileLimitBytes: size512MiB, usedBytes: size300MiB),
            ]))
        }

        h2.store.handleAccountChange(platformUID: "uid-A", sessionGeneration: 1)
        await h2.store.awaitReconcileForTests()
        await h2.store.connectStorage { req in self.callbackURL(for: req) }
        XCTAssertTrue(h2.store.isConnected)
        XCTAssertNil(h2.store.quotaSummary)

        let uploadedBig = await h2.store.uploadArtwork(from: bigDTO, displayName: "VIP")
        XCTAssertTrue(uploadedBig)
        XCTAssertEqual(h2.store.quotaSummary?.singleFileLimitBytes, size512MiB)
        XCTAssertTrue(h2.store.files.contains(where: { $0.id == "vip-300" }))
    }
}

private final class LockIsolatedCounter: @unchecked Sendable {
    private let lock = NSLock()
    private var count = 0

    func next() -> Int {
        lock.withLock {
            count += 1
            return count
        }
    }
}

private actor AsyncGate {
    private var arrived = false
    private var waitArrival: CheckedContinuation<Void, Never>?
    private var waitRelease: CheckedContinuation<Void, Never>?

    func arriveAndWait() async {
        arrived = true
        waitArrival?.resume()
        waitArrival = nil
        await withCheckedContinuation { cont in
            waitRelease = cont
        }
    }

    func waitUntilArrived() async {
        if arrived { return }
        await withCheckedContinuation { cont in
            waitArrival = cont
        }
    }

    func release() {
        waitRelease?.resume()
        waitRelease = nil
    }
}
