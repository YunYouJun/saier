import Foundation
import YunleAuth

// MARK: - Generic YunLeFun Storage Models (designed for extraction into YunLeFun/ylf)

struct YunleStorageQuota: Equatable, Sendable {
    let quotaBytes: Int64
    let baseQuotaBytes: Int64
    let addonQuotaBytes: Int64
    let bonusQuotaBytes: Int64
    let usedBytes: Int64
    let reservedBytes: Int64
    let availableBytes: Int64
    let singleFileLimitBytes: Int64
    let isOverQuota: Bool
    let membershipIsActive: Bool
    let membershipLevel: String?
    let membershipExpireAt: Date?
    let updatedAt: Date?
    let userId: String
}

struct YunleStorageFileSummary: Identifiable, Equatable, Sendable {
    let id: String
    let appId: String
    let fileId: String?
    let reservationId: String
    let storageKey: String
    let fileName: String
    let kind: String?
    let contentType: String
    let sizeBytes: Int64
    let status: String
    let createdAt: Date?
    let updatedAt: Date?
    let finalizedAt: Date?
    let userId: String
}

struct YunleStorageUploadInstruction: Equatable, Sendable {
    let method: String
    let url: String
    let headers: [String: String]?
}

struct YunleStorageReservation: Equatable, Sendable {
    let file: YunleStorageFileSummary
    let quota: YunleStorageQuota
    let upload: YunleStorageUploadInstruction
}

struct YunleStorageDownloadTicket: Equatable, Sendable {
    let downloadUrl: String?
    let file: YunleStorageFileSummary
    let quota: YunleStorageQuota
}

enum YunleStorageError: Error, Equatable, Sendable {
    case invalidURL
    case forbiddenHeader
    case httpFailure(status: Int, message: String)
    case tooLarge
    case quotaExceeded
    case reauthRequired
    case accountMismatch
    case network
    case storageUnavailable
    case cancelled
    case signOutFailed
    case notConnected
    case membershipRequired
    case providerNotConfigured
    case invalidResponse
}

protocol YunleStorageGatewayTransport: Sendable {
    func call(action: String, payloadJSON: Data, accessToken: String) async throws -> (Int, Data)
}

protocol YunlePresignedTransferTransport: Sendable {
    func uploadFile(
        from fileURL: URL,
        to remoteURL: URL,
        headers: [String: String],
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws

    func downloadFile(
        from remoteURL: URL,
        to destinationURL: URL,
        maxBytes: Int64,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> Int64
}

final class YunleExpectedSubjectBox: @unchecked Sendable {
    private let lock = NSLock()
    private var uid: String?

    func set(_ next: String?) {
        lock.withLock { uid = next }
    }

    func get() -> String? {
        lock.withLock { uid }
    }
}

// MARK: - Ephemeral No-Redirect Transports

private final class YunleNoRedirectDelegate: NSObject, URLSessionTaskDelegate, Sendable {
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

private final class YunleUploadProgressDelegate: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
    private let lock = NSLock()
    private var progressHandlers: [Int: @Sendable (Double) -> Void] = [:]

    func register(taskIdentifier: Int, handler: @escaping @Sendable (Double) -> Void) {
        lock.withLock { progressHandlers[taskIdentifier] = handler }
    }

    func unregister(taskIdentifier: Int) {
        _ = lock.withLock { progressHandlers.removeValue(forKey: taskIdentifier) }
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }

    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        didSendBodyData bytesSent: Int64,
        totalBytesSent: Int64,
        totalBytesExpectedToSend: Int64
    ) {
        guard totalBytesExpectedToSend > 0 else { return }
        let fraction = min(1.0, max(0.0, Double(totalBytesSent) / Double(totalBytesExpectedToSend)))
        let handler = lock.withLock { progressHandlers[task.taskIdentifier] }
        handler?(fraction)
    }
}

final class LockedTransferTaskBox: @unchecked Sendable {
    private let lock = NSLock()
    private var task: URLSessionTask?
    private var _taskIdentifier: Int?
    private var isCancelled = false

    var taskIdentifier: Int? {
        lock.withLock { _taskIdentifier }
    }

    var isAlreadyCancelled: Bool {
        lock.withLock { isCancelled }
    }

    @discardableResult
    func install(_ task: URLSessionTask) -> Bool {
        let shouldCancelNow: Bool = lock.withLock {
            if isCancelled {
                return true
            }
            self.task = task
            self._taskIdentifier = task.taskIdentifier
            return false
        }
        if shouldCancelNow {
            task.cancel()
            return false
        }
        return true
    }

    func cancel() {
        let target: URLSessionTask? = lock.withLock {
            isCancelled = true
            let current = task
            task = nil
            return current
        }
        target?.cancel()
    }
}

final class LockedOnceContinuation<T: Sendable>: @unchecked Sendable {
    private let lock = NSLock()
    private let continuation: CheckedContinuation<T, Error>
    private var resumed = false

    init(_ continuation: CheckedContinuation<T, Error>) {
        self.continuation = continuation
    }

    func resume(returning value: T) {
        let shouldResume: Bool = lock.withLock {
            guard !resumed else { return false }
            resumed = true
            return true
        }
        if shouldResume {
            continuation.resume(returning: value)
        }
    }

    func resume(throwing error: Error) {
        let shouldResume: Bool = lock.withLock {
            guard !resumed else { return false }
            resumed = true
            return true
        }
        if shouldResume {
            continuation.resume(throwing: error)
        }
    }
}

final class LiveYunleStorageGatewayTransport: YunleStorageGatewayTransport, @unchecked Sendable {
    private let endpoint: URL
    private let session: URLSession

    init(endpoint: URL = YunleStorageClient.defaultEndpoint) {
        self.endpoint = endpoint
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 300
        let queue = OperationQueue()
        queue.name = "fun.yunle.storage.gateway"
        self.session = URLSession(configuration: config, delegate: YunleNoRedirectDelegate(), delegateQueue: queue)
    }

    deinit {
        session.finishTasksAndInvalidate()
    }

    func call(action: String, payloadJSON: Data, accessToken: String) async throws -> (Int, Data) {
        var bodyObj = (try? JSONSerialization.jsonObject(with: payloadJSON) as? [String: Any]) ?? [:]
        bodyObj["action"] = action
        let encoded = try JSONSerialization.data(withJSONObject: bodyObj)

        var req = URLRequest(url: endpoint)
        req.httpMethod = "POST"
        req.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue("Bearer \(accessToken)", forHTTPHeaderField: "Authorization")
        req.httpBody = encoded

        let (data, response) = try await session.data(for: req)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        return (status, data)
    }
}

final class LiveYunlePresignedTransferTransport: YunlePresignedTransferTransport, @unchecked Sendable {
    private let uploadDelegate = YunleUploadProgressDelegate()
    private let uploadSession: URLSession

    init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 60
        config.timeoutIntervalForResource = 600
        let queue = OperationQueue()
        queue.name = "fun.yunle.storage.presigned-upload"
        self.uploadSession = URLSession(configuration: config, delegate: uploadDelegate, delegateQueue: queue)
    }

    deinit {
        uploadSession.finishTasksAndInvalidate()
    }

    func uploadFile(
        from fileURL: URL,
        to remoteURL: URL,
        headers: [String: String],
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws {
        guard YunleStorageClient.validatePresignedURL(remoteURL) else {
            throw YunleStorageError.invalidURL
        }
        try Task.checkCancellation()

        var req = URLRequest(url: remoteURL)
        req.httpMethod = "PUT"
        req.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        for (key, value) in headers {
            if key.caseInsensitiveCompare("Authorization") == .orderedSame {
                throw YunleStorageError.forbiddenHeader
            }
            req.setValue(value, forHTTPHeaderField: key)
        }

        let box = LockedTransferTaskBox()
        try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
                let once = LockedOnceContinuation(continuation)
                if box.isAlreadyCancelled {
                    once.resume(throwing: CancellationError())
                    return
                }

                let task = uploadSession.uploadTask(with: req, fromFile: fileURL) { [weak uploadDelegate] _, response, error in
                    if let taskID = box.taskIdentifier {
                        uploadDelegate?.unregister(taskIdentifier: taskID)
                    }
                    if let error {
                        if let urlErr = error as? URLError, urlErr.code == .cancelled {
                            once.resume(throwing: CancellationError())
                        } else {
                            once.resume(throwing: error)
                        }
                        return
                    }
                    guard let http = response as? HTTPURLResponse,
                          (200..<300).contains(http.statusCode)
                    else {
                        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
                        once.resume(throwing: YunleStorageError.httpFailure(status: status, message: "presigned_upload_failed"))
                        return
                    }
                    onProgress(1.0)
                    once.resume(returning: ())
                }
                uploadDelegate.register(taskIdentifier: task.taskIdentifier, handler: onProgress)
                if box.install(task) {
                    task.resume()
                } else {
                    uploadDelegate.unregister(taskIdentifier: task.taskIdentifier)
                    once.resume(throwing: CancellationError())
                }
            }
        } onCancel: {
            box.cancel()
        }
    }

    func downloadFile(
        from remoteURL: URL,
        to destinationURL: URL,
        maxBytes: Int64,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> Int64 {
        guard YunleStorageClient.validatePresignedURL(remoteURL) else {
            throw YunleStorageError.invalidURL
        }
        try Task.checkCancellation()

        var req = URLRequest(url: remoteURL)
        req.httpMethod = "GET"
        req.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData

        let noRedirectConfig = URLSessionConfiguration.ephemeral
        noRedirectConfig.httpCookieStorage = nil
        noRedirectConfig.httpShouldSetCookies = false
        noRedirectConfig.urlCache = nil
        noRedirectConfig.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        noRedirectConfig.waitsForConnectivity = false
        noRedirectConfig.timeoutIntervalForRequest = 60
        noRedirectConfig.timeoutIntervalForResource = 600
        let streamSession = URLSession(configuration: noRedirectConfig, delegate: YunleNoRedirectDelegate(), delegateQueue: nil)
        defer { streamSession.finishTasksAndInvalidate() }

        let (asyncBytes, response) = try await streamSession.bytes(for: req)
        guard let http = response as? HTTPURLResponse,
              (200..<300).contains(http.statusCode)
        else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            throw YunleStorageError.httpFailure(status: status, message: "presigned_download_failed")
        }

        let expectedLen = http.expectedContentLength
        if expectedLen > 0 && expectedLen > maxBytes {
            throw YunleStorageError.tooLarge
        }

        FileManager.default.createFile(
            atPath: destinationURL.path,
            contents: nil,
            attributes: [.posixPermissions: 0o600]
        )
        let handle = try FileHandle(forWritingTo: destinationURL)
        defer { try? handle.close() }

        var totalWritten: Int64 = 0
        var chunk = Data()
        chunk.reserveCapacity(65_536)

        for try await byte in asyncBytes {
            try Task.checkCancellation()
            totalWritten += 1
            if totalWritten > maxBytes {
                throw YunleStorageError.tooLarge
            }
            chunk.append(byte)
            if chunk.count >= 65_536 {
                try handle.write(contentsOf: chunk)
                chunk.removeAll(keepingCapacity: true)
                if expectedLen > 0 {
                    onProgress(min(1.0, Double(totalWritten) / Double(expectedLen)))
                }
            }
        }
        if !chunk.isEmpty {
            try handle.write(contentsOf: chunk)
        }
        if expectedLen > 0 {
            onProgress(1.0)
        }
        return totalWritten
    }
}

// MARK: - Generic YunleStorageClient

final class YunleStorageClient: Sendable {
    nonisolated static let defaultEndpoint = URL(string: "https://api.yunle.fun/v1/storage")!
    nonisolated static let storageResource = "https://storage.yunle.fun"
    nonisolated static let defaultScopes = ["openid", "offline_access", "storage:read", "storage:write"]

    let authClient: YunleAuthClient
    let gateway: any YunleStorageGatewayTransport
    let presigned: any YunlePresignedTransferTransport
    let expectedSubjectBox: YunleExpectedSubjectBox

    init(
        authClient: YunleAuthClient,
        gateway: any YunleStorageGatewayTransport = LiveYunleStorageGatewayTransport(),
        presigned: any YunlePresignedTransferTransport = LiveYunlePresignedTransferTransport(),
        expectedSubjectBox: YunleExpectedSubjectBox = YunleExpectedSubjectBox()
    ) {
        self.authClient = authClient
        self.gateway = gateway
        self.presigned = presigned
        self.expectedSubjectBox = expectedSubjectBox
    }

    nonisolated static func makeAuthConfig(
        clientID: String,
        redirectURL: URL,
        storageNamespace: String,
        useDataProtectionKeychain: Bool = true
    ) -> YunleAuthConfig {
        YunleAuthConfig(
            clientID: clientID,
            redirect: .https(redirectURL),
            resource: storageResource,
            scopes: defaultScopes,
            storageNamespace: storageNamespace,
            promptPolicy: .explicitConsent,
            useDataProtectionKeychain: useDataProtectionKeychain
        )
    }

    nonisolated static func makeSubjectValidator(
        gateway: any YunleStorageGatewayTransport,
        expectedSubject: YunleExpectedSubjectBox
    ) -> SubjectValidator {
        return { tokens in
            let payload = Data("{}".utf8)
            let (status, data) = try await gateway.call(
                action: "getStorageQuota",
                payloadJSON: payload,
                accessToken: tokens.accessToken
            )
            guard (200..<300).contains(status),
                  let quotaDTO = try? JSONDecoder().decode(QuotaSnapshotDTO.self, from: data)
            else {
                throw YunleAuthError.storageUnavailable("Unable to verify cloud storage account.")
            }
            let actualUID = quotaDTO.userId.trimmingCharacters(in: .whitespacesAndNewlines)
            guard !actualUID.isEmpty,
                  let expected = expectedSubject.get(),
                  actualUID == expected
            else {
                throw YunleAuthError.subjectMismatch
            }
            return actualUID
        }
    }

    nonisolated static func makeProductionClient(
        clientID: String,
        redirectURL: URL,
        storageNamespace: String,
        endpoint: URL = defaultEndpoint,
        useDataProtectionKeychain: Bool = true
    ) -> YunleStorageClient {
        let subjectBox = YunleExpectedSubjectBox()
        let gateway = LiveYunleStorageGatewayTransport(endpoint: endpoint)
        let authClient = YunleAuthClient(
            config: makeAuthConfig(
                clientID: clientID,
                redirectURL: redirectURL,
                storageNamespace: storageNamespace,
                useDataProtectionKeychain: useDataProtectionKeychain
            ),
            subjectValidator: makeSubjectValidator(gateway: gateway, expectedSubject: subjectBox),
            loadOnInit: false
        )
        return YunleStorageClient(
            authClient: authClient,
            gateway: gateway,
            presigned: LiveYunlePresignedTransferTransport(),
            expectedSubjectBox: subjectBox
        )
    }

    nonisolated static func validatePresignedURL(_ url: URL) -> Bool {
        guard let components = URLComponents(url: url, resolvingAgainstBaseURL: false),
              components.scheme?.lowercased() == "https",
              let host = components.host, !host.isEmpty,
              components.user == nil,
              components.password == nil,
              components.fragment == nil
        else {
            return false
        }
        return true
    }

    func setExpectedSubject(_ uid: String?) {
        expectedSubjectBox.set(uid)
    }

    func initializeSession() async -> AuthSnapshot {
        await authClient.initialize()
    }

    func beginSignIn() async throws -> PendingSignInRequest {
        try await authClient.beginSignIn(mode: .standard)
    }

    func completeCallback(url: URL, attemptID: UUID) async -> AuthSnapshot? {
        let result = await authClient.completeCallback(url: url, attemptID: attemptID)
        return try? result.get()
    }

    func completeCallbackResult(url: URL, attemptID: UUID) async -> Result<AuthSnapshot, Error> {
        do {
            let result = await authClient.completeCallback(url: url, attemptID: attemptID)
            return .success(try result.get())
        } catch {
            return .failure(error)
        }
    }

    func cancelSignIn(attemptID: UUID) async {
        await authClient.cancelSignIn(attemptID: attemptID)
    }

    func signOutLocal() async -> Bool {
        await authClient.signOut(revokeRemote: false)
    }

    func getQuota(uid: String, sessionID: String) async throws -> YunleStorageQuota {
        let data = try await callGateway(
            action: "getStorageQuota",
            payload: EmptyPayload(),
            uid: uid,
            sessionID: sessionID
        )
        return try decode(QuotaSnapshotDTO.self, from: data).toDomain()
    }

    func listFiles(
        appId: String,
        kind: String,
        limit: Int = 100,
        uid: String,
        sessionID: String
    ) async throws -> [YunleStorageFileSummary] {
        let data = try await callGateway(
            action: "listStorageFiles",
            payload: ListFilesRequest(appId: appId, kind: kind, limit: limit),
            uid: uid,
            sessionID: sessionID
        )
        return try decode(ListStorageFilesDTO.self, from: data).items.map { $0.toDomain() }
    }

    func reserveUpload(
        appId: String,
        kind: String,
        fileName: String,
        contentType: String,
        sizeBytes: Int64,
        uid: String,
        sessionID: String
    ) async throws -> YunleStorageReservation {
        let data = try await callGateway(
            action: "reserveStorageUpload",
            payload: ReserveUploadRequest(
                appId: appId,
                kind: kind,
                fileName: fileName,
                contentType: contentType,
                sizeBytes: sizeBytes
            ),
            uid: uid,
            sessionID: sessionID
        )
        let dto = try decode(ReserveUploadResultDTO.self, from: data)
        return YunleStorageReservation(
            file: dto.file.toDomain(),
            quota: dto.quota.toDomain(),
            upload: dto.upload.toDomain()
        )
    }

    func uploadPresigned(
        from fileURL: URL,
        using instruction: YunleStorageUploadInstruction,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws {
        guard instruction.method == "PUT",
              let uploadURL = URL(string: instruction.url),
              Self.validatePresignedURL(uploadURL)
        else {
            throw YunleStorageError.invalidURL
        }
        let headers = instruction.headers ?? [:]
        if headers.keys.contains(where: { $0.caseInsensitiveCompare("Authorization") == .orderedSame }) {
            throw YunleStorageError.forbiddenHeader
        }
        do {
            try await presigned.uploadFile(
                from: fileURL,
                to: uploadURL,
                headers: headers,
                onProgress: onProgress
            )
        } catch is CancellationError {
            throw YunleStorageError.cancelled
        } catch let storageError as YunleStorageError {
            throw storageError
        } catch let urlError as URLError where urlError.code == .cancelled {
            throw YunleStorageError.cancelled
        } catch is URLError {
            throw YunleStorageError.network
        } catch {
            throw YunleStorageError.storageUnavailable
        }
    }

    func finalizeUpload(
        reservationId: String,
        storageKey: String,
        uid: String,
        sessionID: String
    ) async throws -> (YunleStorageFileSummary, YunleStorageQuota) {
        let data = try await callGateway(
            action: "finalizeStorageUpload",
            payload: FinalizeUploadRequest(reservationId: reservationId, storageKey: storageKey),
            uid: uid,
            sessionID: sessionID
        )
        let dto = try decode(FinalizeUploadResultDTO.self, from: data)
        return (dto.file.toDomain(), dto.quota.toDomain())
    }

    func requestDownload(
        reservationId: String,
        maxBytes: Int64,
        uid: String,
        sessionID: String
    ) async throws -> YunleStorageDownloadTicket {
        let data = try await callGateway(
            action: "downloadStorageFile",
            payload: DownloadFileRequest(reservationId: reservationId, maxBytes: maxBytes),
            uid: uid,
            sessionID: sessionID
        )
        let dto = try decode(DownloadFileResultDTO.self, from: data)
        return YunleStorageDownloadTicket(
            downloadUrl: dto.downloadUrl,
            file: dto.file.toDomain(),
            quota: dto.quota.toDomain()
        )
    }

    func downloadPresigned(
        from remoteURL: URL,
        to destinationURL: URL,
        maxBytes: Int64,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> Int64 {
        guard Self.validatePresignedURL(remoteURL) else {
            throw YunleStorageError.invalidURL
        }
        do {
            return try await presigned.downloadFile(
                from: remoteURL,
                to: destinationURL,
                maxBytes: maxBytes,
                onProgress: onProgress
            )
        } catch is CancellationError {
            throw YunleStorageError.cancelled
        } catch let storageError as YunleStorageError {
            throw storageError
        } catch let urlError as URLError where urlError.code == .cancelled {
            throw YunleStorageError.cancelled
        } catch is URLError {
            throw YunleStorageError.network
        } catch {
            throw YunleStorageError.storageUnavailable
        }
    }

    func renameFile(
        appId: String,
        kind: String,
        reservationId: String,
        fileName: String,
        uid: String,
        sessionID: String
    ) async throws -> (YunleStorageFileSummary, YunleStorageQuota) {
        let data = try await callGateway(
            action: "renameStorageFile",
            payload: RenameFileRequest(
                appId: appId,
                kind: kind,
                reservationId: reservationId,
                fileName: fileName
            ),
            uid: uid,
            sessionID: sessionID
        )
        let dto = try decode(RenameFileResultDTO.self, from: data)
        return (dto.file.toDomain(), dto.quota.toDomain())
    }

    func deleteFile(
        reservationId: String,
        uid: String,
        sessionID: String
    ) async throws -> YunleStorageQuota {
        let data = try await callGateway(
            action: "deleteStorageFile",
            payload: DeleteFileRequest(reservationId: reservationId),
            uid: uid,
            sessionID: sessionID
        )
        return try decode(DeleteFileResultDTO.self, from: data).quota.toDomain()
    }

    // MARK: - Private Gateway Call & Error Translation

    private func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        do {
            return try JSONDecoder().decode(type, from: data)
        } catch {
            throw YunleStorageError.invalidResponse
        }
    }

    private func callGateway<P: Encodable>(
        action: String,
        payload: P,
        uid: String,
        sessionID: String
    ) async throws -> Data {
        let encodedPayload = try JSONEncoder().encode(payload)
        let token: String
        do {
            token = try await authClient.getAccessToken(
                expectedUID: uid,
                expectedSessionID: sessionID
            )
        } catch {
            throw Self.mapAuthError(error)
        }

        try Task.checkCancellation()
        var (status, data): (Int, Data)
        do {
            (status, data) = try await gateway.call(
                action: action,
                payloadJSON: encodedPayload,
                accessToken: token
            )
        } catch is CancellationError {
            throw YunleStorageError.cancelled
        } catch is URLError {
            throw YunleStorageError.network
        } catch let storageErr as YunleStorageError {
            throw storageErr
        } catch {
            throw YunleStorageError.storageUnavailable
        }

        if status == 401 {
            try Task.checkCancellation()
            let refreshedToken: String
            do {
                refreshedToken = try await authClient.getAccessToken(
                    forceRefresh: true,
                    expectedUID: uid,
                    expectedSessionID: sessionID
                )
            } catch {
                throw Self.mapAuthError(error)
            }
            try Task.checkCancellation()
            do {
                (status, data) = try await gateway.call(
                    action: action,
                    payloadJSON: encodedPayload,
                    accessToken: refreshedToken
                )
            } catch is CancellationError {
                throw YunleStorageError.cancelled
            } catch is URLError {
                throw YunleStorageError.network
            } catch let storageErr as YunleStorageError {
                throw storageErr
            } catch {
                throw YunleStorageError.storageUnavailable
            }
        }

        if (200..<300).contains(status) {
            return data
        }

        if status == 401 {
            await authClient.markReauthRequired(expectedUID: uid, expectedSessionID: sessionID)
            throw YunleStorageError.reauthRequired
        }

        let errDTO = try? JSONDecoder().decode(GatewayErrorDTO.self, from: data)
        let serverError = (errDTO?.error ?? errDTO?.code ?? "").lowercased()
        if status == 403 && (serverError.contains("auth") || serverError.contains("token") || serverError.contains("inactive")) {
            await authClient.markReauthRequired(expectedUID: uid, expectedSessionID: sessionID)
            throw YunleStorageError.reauthRequired
        }

        if serverError.contains("quota") || serverError.contains("配额") || status == 507 {
            throw YunleStorageError.quotaExceeded
        }
        if serverError.contains("too_large") || serverError.contains("too large") || status == 413 {
            throw YunleStorageError.tooLarge
        }
        if status == 429 || status >= 500 {
            throw YunleStorageError.storageUnavailable
        }
        throw YunleStorageError.httpFailure(status: status, message: serverError)
    }

    nonisolated static func mapAuthError(_ error: Error) -> YunleStorageError {
        if error is CancellationError {
            return .cancelled
        }
        if let storageErr = error as? YunleStorageError {
            return storageErr
        }
        if let authError = error as? YunleAuthError {
            switch authError {
            case .cancelled:
                return .cancelled
            case .providerError(code: "access_denied", description: _):
                return .cancelled
            case .subjectMismatch, .inactiveAccount:
                return .accountMismatch
            case .reauthRequired:
                return .reauthRequired
            case .timeout:
                return .network
            case .storageUnavailable, .storageCorrupted:
                return .storageUnavailable
            default:
                return .reauthRequired
            }
        }
        if error is URLError {
            return .network
        }
        return .storageUnavailable
    }

    // MARK: - Wire DTOs

    private struct EmptyPayload: Encodable {}

    private struct ListFilesRequest: Encodable {
        let appId: String
        let kind: String
        let limit: Int
    }

    private struct ReserveUploadRequest: Encodable {
        let appId: String
        let kind: String
        let fileName: String
        let contentType: String
        let sizeBytes: Int64
    }

    private struct FinalizeUploadRequest: Encodable {
        let reservationId: String
        let storageKey: String
    }

    private struct DownloadFileRequest: Encodable {
        let reservationId: String
        let maxBytes: Int64
    }

    private struct RenameFileRequest: Encodable {
        let appId: String
        let kind: String
        let reservationId: String
        let fileName: String
    }

    private struct DeleteFileRequest: Encodable {
        let reservationId: String
    }

    private struct GatewayErrorDTO: Decodable {
        let error: String?
        let code: String?
    }

    private struct QuotaMembershipDTO: Decodable {
        let expireAt: YunleStorageTimestamp?
        let isActive: Bool
        let level: String?
    }

    private struct QuotaSnapshotDTO: Decodable {
        let quotaBytes: Int64
        let baseQuotaBytes: Int64
        let addonQuotaBytes: Int64
        let bonusQuotaBytes: Int64
        let usedBytes: Int64
        let reservedBytes: Int64
        let availableBytes: Int64
        let singleFileLimitBytes: Int64
        let isOverQuota: Bool?
        let membership: QuotaMembershipDTO
        let updatedAt: YunleStorageTimestamp?
        let userId: String

        func toDomain() -> YunleStorageQuota {
            YunleStorageQuota(
                quotaBytes: quotaBytes,
                baseQuotaBytes: baseQuotaBytes,
                addonQuotaBytes: addonQuotaBytes,
                bonusQuotaBytes: bonusQuotaBytes,
                usedBytes: usedBytes,
                reservedBytes: reservedBytes,
                availableBytes: availableBytes,
                singleFileLimitBytes: singleFileLimitBytes,
                isOverQuota: isOverQuota ?? false,
                membershipIsActive: membership.isActive,
                membershipLevel: membership.level,
                membershipExpireAt: membership.expireAt?.date,
                updatedAt: updatedAt?.date,
                userId: userId
            )
        }
    }

    private struct StorageFileSummaryDTO: Decodable {
        let appId: String
        let contentType: String
        let createdAt: YunleStorageTimestamp?
        let fileId: String?
        let fileName: String
        let finalizedAt: YunleStorageTimestamp?
        let id: String
        let kind: String?
        let reservationId: String
        let sizeBytes: Int64
        let status: String
        let storageKey: String
        let updatedAt: YunleStorageTimestamp?
        let userId: String

        func toDomain() -> YunleStorageFileSummary {
            YunleStorageFileSummary(
                id: id,
                appId: appId,
                fileId: fileId,
                reservationId: reservationId,
                storageKey: storageKey,
                fileName: fileName,
                kind: kind,
                contentType: contentType,
                sizeBytes: sizeBytes,
                status: status,
                createdAt: createdAt?.date,
                updatedAt: updatedAt?.date,
                finalizedAt: finalizedAt?.date,
                userId: userId
            )
        }
    }

    private struct UploadInstructionDTO: Decodable {
        let method: String
        let url: String
        let headers: [String: String]?

        func toDomain() -> YunleStorageUploadInstruction {
            YunleStorageUploadInstruction(method: method, url: url, headers: headers)
        }
    }

    private struct ListStorageFilesDTO: Decodable {
        let items: [StorageFileSummaryDTO]
    }

    private struct ReserveUploadResultDTO: Decodable {
        let file: StorageFileSummaryDTO
        let quota: QuotaSnapshotDTO
        let upload: UploadInstructionDTO
    }

    private struct FinalizeUploadResultDTO: Decodable {
        let file: StorageFileSummaryDTO
        let quota: QuotaSnapshotDTO
    }

    private struct DownloadFileResultDTO: Decodable {
        let downloadUrl: String?
        let file: StorageFileSummaryDTO
        let quota: QuotaSnapshotDTO
    }

    private struct RenameFileResultDTO: Decodable {
        let file: StorageFileSummaryDTO
        let quota: QuotaSnapshotDTO
    }

    private struct DeleteFileResultDTO: Decodable {
        let quota: QuotaSnapshotDTO
    }
}

struct YunleStorageTimestamp: Decodable, Sendable, Equatable {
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
