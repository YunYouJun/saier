import AppKit
import CryptoKit
import Foundation
import Security
import YunleAuth
import YunleAuthBrowser

// MARK: - Abstract Cloud Artwork Provider Contracts

enum CloudArtworkProviderID: String, CaseIterable, Identifiable, Sendable, Codable {
    case yunlefunStorage = "yunlefun-storage"
    case googleDrive = "google-drive"

    var id: String { rawValue }
}

struct CloudArtworkProviderDescriptor: Identifiable, Equatable, Sendable {
    let id: CloudArtworkProviderID
    let zhName: String
    let enName: String
    let zhSubtitle: String
    let enSubtitle: String
    let systemImage: String
    let requiresActiveMembership: Bool
    let usesUniversalYunlefunQuota: Bool
}

enum CloudProviderAvailability: Equatable, Sendable {
    case available
    case requiresBuildEntitlement
    case requiresPlatformSignIn
    case membershipChecking
    case membershipUnavailable
    case requiresActiveMembership
    case notConfigured
}

enum SaierMembershipEligibility: Equatable, Sendable {
    case checking
    case active(expireAt: Date?)
    case transientlyUnavailable
    case inactive

    func isActive(at now: Date) -> Bool {
        guard case .active(let expireAt) = self else { return false }
        if let expireAt {
            return expireAt > now
        }
        return true
    }

    func isConfirmedInactive(at now: Date) -> Bool {
        switch self {
        case .inactive:
            return true
        case .active(let expireAt):
            if let expireAt {
                return expireAt <= now
            }
            return false
        case .checking, .transientlyUnavailable:
            return false
        }
    }
}

extension SaierMembershipSnapshot {
    func eligibility(at now: Date) -> SaierMembershipEligibility {
        switch status {
        case .unknown:
            return .checking
        case .unavailable:
            return .transientlyUnavailable
        case .active:
            if let expireAt, expireAt <= now {
                return .inactive
            }
            return .active(expireAt: expireAt)
        case .none, .expired, .forbidden:
            return .inactive
        }
    }
}

struct CloudArtworkQuotaSummary: Equatable, Sendable {
    let usedBytes: Int64
    let quotaBytes: Int64
    let availableBytes: Int64
    let singleFileLimitBytes: Int64?
    let isUniversalYunlefunQuota: Bool
    let membershipIsActive: Bool
    let membershipLevel: String?
    let membershipExpireAt: Date?
    let updatedAt: Date?
    let ownerID: String?
    let yunleQuota: YunleStorageQuota?
}

struct CloudArtworkItem: Identifiable, Equatable, Sendable {
    let id: String
    let providerID: CloudArtworkProviderID
    let appId: String
    let fileId: String
    let reservationId: String
    let storageKey: String
    let name: String
    let fileName: String
    let kind: String
    let contentType: String
    let sizeBytes: Int64
    let createdAt: Date
    let updatedAt: Date
    let userId: String
}

typealias SaierCloudArtworkItem = CloudArtworkItem
typealias SaierCloudQuota = YunleStorageQuota

struct CloudArtworkListResult: Equatable, Sendable {
    let quota: CloudArtworkQuotaSummary?
    let files: [CloudArtworkItem]
}

enum CloudProviderConnectionState: Equatable, Sendable {
    case disconnected(needsReauth: Bool, hadStorageFailure: Bool)
    case connected(ownerUID: String?, sessionID: String?)
}

protocol CloudArtworkProviderBackend: Sendable {
    var descriptor: CloudArtworkProviderDescriptor { get }
    var isConfigured: Bool { get }

    func availability(
        canAuthenticate: Bool,
        authContext: SaierPlatformAuthContext,
        membership: SaierMembershipEligibility,
        now: Date
    ) -> CloudProviderAvailability
    func applyAuthContext(
        _ context: SaierPlatformAuthContext,
        membership: SaierMembershipEligibility,
        now: Date
    ) async -> CloudProviderConnectionState
    func restoreConnection(expectedPlatformUID: String?) async -> CloudProviderConnectionState
    func connect(
        expectedPlatformUID: String?,
        membership: SaierMembershipEligibility,
        now: Date,
        authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
    ) async throws -> CloudProviderConnectionState
    func cancelConnect() async
    func disconnect() async -> Bool
    func handleAccountChange(expectedPlatformUID: String?) async -> CloudProviderConnectionState

    func listArtworksAndQuota(expectedPlatformUID: String?) async throws -> CloudArtworkListResult
    func uploadArtwork(
        from fileURL: URL,
        fileName: String,
        contentType: String,
        sizeBytes: Int64,
        expectedPlatformUID: String?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> (CloudArtworkItem, CloudArtworkQuotaSummary?)
    func downloadArtwork(
        _ item: CloudArtworkItem,
        to destinationURL: URL,
        maxBytes: Int64?,
        expectedPlatformUID: String?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> (Int64, CloudArtworkQuotaSummary?)
    func renameArtwork(
        _ item: CloudArtworkItem,
        newFileName: String,
        expectedPlatformUID: String?
    ) async throws -> (CloudArtworkItem, CloudArtworkQuotaSummary?)
    func deleteArtwork(
        _ item: CloudArtworkItem,
        expectedPlatformUID: String?
    ) async throws -> CloudArtworkQuotaSummary?
}

// MARK: - YunLeFun COS Public Storage Provider (Default)

actor YunlefunCOSArtworkProvider: CloudArtworkProviderBackend {
    nonisolated let descriptor = CloudArtworkProviderDescriptor(
        id: .yunlefunStorage,
        zhName: "云乐坊云盘 (COS)",
        enName: "YunLeFun Cloud (COS)",
        zhSubtitle: "复用云乐坊通用会员云盘额度",
        enSubtitle: "Uses your universal YunLeFun membership cloud quota",
        systemImage: "icloud",
        requiresActiveMembership: false,
        usesUniversalYunlefunQuota: true
    )

    nonisolated static let appId = "saier"
    nonisolated static let artworkKind = "studio-project"
    nonisolated static let artworkContentType = "application/vnd.saier.project"
    nonisolated static let acceptedDownloadContentTypes: Set<String> = [
        "application/vnd.saier.project",
        "application/octet-stream",
    ]
    nonisolated static let fallbackSingleFileLimitBytes: Int64 = 200 * 1024 * 1024

    nonisolated let storageClient: YunleStorageClient
    nonisolated var isConfigured: Bool { true }

    private var connectedUID: String?
    private var connectedSessionID: String?
    private var pendingAttemptID: UUID?

    init(storageClient: YunleStorageClient) {
        self.storageClient = storageClient
    }

    nonisolated func availability(
        canAuthenticate: Bool,
        authContext: SaierPlatformAuthContext,
        membership: SaierMembershipEligibility,
        now: Date
    ) -> CloudProviderAvailability {
        guard canAuthenticate else { return .requiresBuildEntitlement }
        guard authContext.status == .authenticated,
              let uid = authContext.authenticatedUID,
              !uid.isEmpty
        else {
            return .requiresPlatformSignIn
        }
        return .available
    }

    func applyAuthContext(
        _ context: SaierPlatformAuthContext,
        membership: SaierMembershipEligibility,
        now: Date
    ) async -> CloudProviderConnectionState {
        switch context.status {
        case .guest:
            storageClient.setExpectedSubject(nil)
            let saved = await storageClient.initializeSession()
            if saved.uid != nil || saved.status != .guest {
                _ = await storageClient.signOutLocal()
            }
            connectedUID = nil
            connectedSessionID = nil
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        case .reauthRequired:
            storageClient.setExpectedSubject(nil)
            connectedUID = nil
            connectedSessionID = nil
            return .disconnected(needsReauth: true, hadStorageFailure: false)
        case .authenticated:
            return await restoreConnection(expectedPlatformUID: context.authenticatedUID)
        }
    }

    func restoreConnection(expectedPlatformUID: String?) async -> CloudProviderConnectionState {
        storageClient.setExpectedSubject(expectedPlatformUID)
        guard let expectedPlatformUID, !expectedPlatformUID.isEmpty else {
            let saved = await storageClient.initializeSession()
            if saved.uid != nil || saved.status != .guest {
                _ = await storageClient.signOutLocal()
            }
            connectedUID = nil
            connectedSessionID = nil
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        }

        let saved = await storageClient.initializeSession()
        if let savedUID = saved.uid, savedUID != expectedPlatformUID {
            _ = await storageClient.signOutLocal()
            connectedUID = nil
            connectedSessionID = nil
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        }

        switch saved.status {
        case .authenticated:
            connectedUID = saved.uid
            connectedSessionID = saved.sessionID
            return .connected(ownerUID: saved.uid, sessionID: saved.sessionID)
        case .reauthRequired:
            connectedUID = saved.uid
            connectedSessionID = saved.sessionID
            return .disconnected(needsReauth: saved.uid != nil, hadStorageFailure: saved.uid == nil)
        case .guest:
            connectedUID = nil
            connectedSessionID = nil
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        }
    }

    func connect(
        expectedPlatformUID: String?,
        membership: SaierMembershipEligibility,
        now: Date,
        authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
    ) async throws -> CloudProviderConnectionState {
        guard let targetUID = expectedPlatformUID, !targetUID.isEmpty else {
            throw YunleStorageError.notConnected
        }
        storageClient.setExpectedSubject(targetUID)

        let request = try await storageClient.beginSignIn()
        pendingAttemptID = request.attemptID
        defer { pendingAttemptID = nil }

        do {
            let callbackURL: URL
            if let authenticate {
                callbackURL = try await authenticate(request)
            } else {
                callbackURL = try await Self.authenticateInBrowser(request)
            }

            let snapshot = try await storageClient.completeCallbackResult(
                url: callbackURL,
                attemptID: request.attemptID
            ).get()

            guard snapshot.uid == targetUID else {
                _ = await storageClient.signOutLocal()
                throw YunleAuthError.subjectMismatch
            }

            connectedUID = snapshot.uid
            connectedSessionID = snapshot.sessionID
            if snapshot.status == .authenticated {
                return .connected(ownerUID: snapshot.uid, sessionID: snapshot.sessionID)
            }
            return .disconnected(needsReauth: snapshot.status == .reauthRequired, hadStorageFailure: false)
        } catch {
            await storageClient.cancelSignIn(attemptID: request.attemptID)
            throw YunleStorageClient.mapAuthError(error)
        }
    }

    func cancelConnect() async {
        if let id = pendingAttemptID {
            await storageClient.cancelSignIn(attemptID: id)
            pendingAttemptID = nil
        }
    }

    @MainActor
    private static func authenticateInBrowser(_ request: PendingSignInRequest) async throws -> URL {
        guard let anchor = NSApp.keyWindow else { throw YunleAuthError.browserStartFailed }
        return try await YunleWebAuthSession().authenticate(request: request, anchor: anchor)
    }

    func disconnect() async -> Bool {
        connectedUID = nil
        connectedSessionID = nil
        return await storageClient.signOutLocal()
    }

    func handleAccountChange(expectedPlatformUID: String?) async -> CloudProviderConnectionState {
        await restoreConnection(expectedPlatformUID: expectedPlatformUID)
    }

    func listArtworksAndQuota(expectedPlatformUID: String?) async throws -> CloudArtworkListResult {
        let (uid, sessionID) = try requireConnectedSession(expectedPlatformUID: expectedPlatformUID)
        async let quotaFetch = storageClient.getQuota(uid: uid, sessionID: sessionID)
        async let filesFetch = storageClient.listFiles(
            appId: Self.appId,
            kind: Self.artworkKind,
            limit: 100,
            uid: uid,
            sessionID: sessionID
        )
        let (rawQuota, rawFiles) = try await (quotaFetch, filesFetch)
        let quotaSummary = Self.makeQuotaSummary(from: rawQuota)
        let filtered = rawFiles
            .compactMap { Self.mapArtworkItem($0, expectedUserId: uid) }
            .sorted { $0.updatedAt > $1.updatedAt }
        return CloudArtworkListResult(quota: quotaSummary, files: filtered)
    }

    func uploadArtwork(
        from fileURL: URL,
        fileName: String,
        contentType: String,
        sizeBytes: Int64,
        expectedPlatformUID: String?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> (CloudArtworkItem, CloudArtworkQuotaSummary?) {
        let (uid, sessionID) = try requireConnectedSession(expectedPlatformUID: expectedPlatformUID)
        let reserved = try await storageClient.reserveUpload(
            appId: Self.appId,
            kind: Self.artworkKind,
            fileName: fileName,
            contentType: contentType,
            sizeBytes: sizeBytes,
            uid: uid,
            sessionID: sessionID
        )
        guard reserved.file.appId == Self.appId,
              reserved.file.kind == Self.artworkKind,
              reserved.file.userId == uid,
              !reserved.file.reservationId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              !reserved.file.storageKey.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else {
            throw YunleStorageError.invalidResponse
        }
        do {
            try await storageClient.uploadPresigned(from: fileURL, using: reserved.upload, onProgress: onProgress)
        } catch YunleStorageError.invalidURL, YunleStorageError.forbiddenHeader {
            throw YunleStorageError.storageUnavailable
        }

        let (finalFile, finalQuota) = try await storageClient.finalizeUpload(
            reservationId: reserved.file.reservationId,
            storageKey: reserved.file.storageKey,
            uid: uid,
            sessionID: sessionID
        )
        let quotaSummary = Self.makeQuotaSummary(from: finalQuota)
        guard finalFile.reservationId == reserved.file.reservationId,
              let mapped = Self.mapArtworkItem(finalFile, expectedUserId: uid)
        else {
            throw YunleStorageError.invalidResponse
        }
        return (mapped, quotaSummary)
    }

    func downloadArtwork(
        _ item: CloudArtworkItem,
        to destinationURL: URL,
        maxBytes: Int64?,
        expectedPlatformUID: String?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> (Int64, CloudArtworkQuotaSummary?) {
        let (uid, sessionID) = try requireConnectedSession(expectedPlatformUID: expectedPlatformUID)
        guard item.providerID == .yunlefunStorage,
              item.appId == Self.appId,
              item.kind == Self.artworkKind,
              Self.acceptedDownloadContentTypes.contains(item.contentType),
              item.userId == uid,
              item.sizeBytes > 0
        else {
            throw YunleStorageError.httpFailure(status: 400, message: "invalid_item")
        }

        let requestLimit = maxBytes ?? Self.fallbackSingleFileLimitBytes
        let ticket = try await storageClient.requestDownload(
            reservationId: item.reservationId,
            maxBytes: requestLimit,
            uid: uid,
            sessionID: sessionID
        )
        let quotaSummary = Self.makeQuotaSummary(from: ticket.quota)
        let authoritativeLimit = quotaSummary.singleFileLimitBytes ?? requestLimit

        guard ticket.file.reservationId == item.reservationId,
              ticket.file.appId == Self.appId,
              ticket.file.kind == Self.artworkKind,
              ticket.file.userId == uid,
              Self.acceptedDownloadContentTypes.contains(ticket.file.contentType),
              ticket.file.sizeBytes > 0,
              ticket.file.sizeBytes <= authoritativeLimit,
              let urlStr = ticket.downloadUrl,
              let downloadURL = URL(string: urlStr),
              YunleStorageClient.validatePresignedURL(downloadURL)
        else {
            throw YunleStorageError.httpFailure(status: 400, message: "invalid_download_ticket")
        }

        let receivedBytes = try await storageClient.downloadPresigned(
            from: downloadURL,
            to: destinationURL,
            maxBytes: min(ticket.file.sizeBytes, authoritativeLimit),
            onProgress: onProgress
        )
        guard receivedBytes > 0, receivedBytes == ticket.file.sizeBytes else {
            throw YunleStorageError.invalidResponse
        }
        return (receivedBytes, quotaSummary)
    }

    func renameArtwork(
        _ item: CloudArtworkItem,
        newFileName: String,
        expectedPlatformUID: String?
    ) async throws -> (CloudArtworkItem, CloudArtworkQuotaSummary?) {
        let (uid, sessionID) = try requireConnectedSession(expectedPlatformUID: expectedPlatformUID)
        guard item.userId == uid else {
            throw YunleStorageError.accountMismatch
        }
        let (updatedFile, updatedQuota) = try await storageClient.renameFile(
            appId: Self.appId,
            kind: Self.artworkKind,
            reservationId: item.reservationId,
            fileName: newFileName,
            uid: uid,
            sessionID: sessionID
        )
        let quotaSummary = Self.makeQuotaSummary(from: updatedQuota)
        guard let mapped = Self.mapArtworkItem(updatedFile, expectedUserId: uid) else {
            throw YunleStorageError.invalidResponse
        }
        return (mapped, quotaSummary)
    }

    func deleteArtwork(
        _ item: CloudArtworkItem,
        expectedPlatformUID: String?
    ) async throws -> CloudArtworkQuotaSummary? {
        let (uid, sessionID) = try requireConnectedSession(expectedPlatformUID: expectedPlatformUID)
        guard item.userId == uid else {
            throw YunleStorageError.accountMismatch
        }
        let updatedQuota = try await storageClient.deleteFile(
            reservationId: item.reservationId,
            uid: uid,
            sessionID: sessionID
        )
        return Self.makeQuotaSummary(from: updatedQuota)
    }

    private func requireConnectedSession(expectedPlatformUID: String?) throws -> (String, String) {
        guard let expectedPlatformUID,
              !expectedPlatformUID.isEmpty,
              let uid = connectedUID,
              let sessionID = connectedSessionID,
              uid == expectedPlatformUID
        else {
            throw YunleStorageError.notConnected
        }
        return (uid, sessionID)
    }

    nonisolated static func makeQuotaSummary(from quota: YunleStorageQuota) -> CloudArtworkQuotaSummary {
        let limit: Int64? = quota.singleFileLimitBytes > 0 ? quota.singleFileLimitBytes : nil
        return CloudArtworkQuotaSummary(
            usedBytes: quota.usedBytes,
            quotaBytes: quota.quotaBytes,
            availableBytes: quota.availableBytes,
            singleFileLimitBytes: limit,
            isUniversalYunlefunQuota: true,
            membershipIsActive: quota.membershipIsActive,
            membershipLevel: quota.membershipLevel,
            membershipExpireAt: quota.membershipExpireAt,
            updatedAt: quota.updatedAt,
            ownerID: quota.userId,
            yunleQuota: quota
        )
    }

    nonisolated static func mapArtworkItem(
        _ summary: YunleStorageFileSummary,
        expectedUserId: String
    ) -> CloudArtworkItem? {
        let resolvedCreated = summary.createdAt ?? summary.updatedAt ?? summary.finalizedAt
        let resolvedUpdated = summary.updatedAt ?? summary.finalizedAt ?? summary.createdAt
        guard summary.appId == appId,
              summary.kind == artworkKind,
              summary.status == "active",
              summary.userId == expectedUserId,
              summary.sizeBytes > 0,
              !summary.reservationId.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
              acceptedDownloadContentTypes.contains(summary.contentType),
              let resolvedFileId = summary.fileId?.trimmingCharacters(in: .whitespacesAndNewlines),
              !resolvedFileId.isEmpty,
              let resolvedCreated,
              let resolvedUpdated
        else {
            return nil
        }
        return CloudArtworkItem(
            id: summary.id,
            providerID: .yunlefunStorage,
            appId: summary.appId,
            fileId: resolvedFileId,
            reservationId: summary.reservationId,
            storageKey: summary.storageKey,
            name: CloudArtworkNamePolicy.displayName(summary.fileName),
            fileName: summary.fileName,
            kind: artworkKind,
            contentType: summary.contentType,
            sizeBytes: summary.sizeBytes,
            createdAt: resolvedCreated,
            updatedAt: resolvedUpdated,
            userId: summary.userId
        )
    }
}

// MARK: - Member-Gated Google Drive Provider

struct GoogleDriveOAuthConfiguration: Equatable, Sendable {
    let clientID: String
    let redirectURI: String
    let authorizeEndpoint: URL
    let tokenEndpoint: URL
    let scopes: [String]
    let storageNamespace: String

    nonisolated static let driveFileScope = "https://www.googleapis.com/auth/drive.file"

    init(
        clientID: String,
        redirectURI: String,
        authorizeEndpoint: URL = URL(string: "https://accounts.google.com/o/oauth2/v2/auth")!,
        tokenEndpoint: URL = URL(string: "https://oauth2.googleapis.com/token")!,
        scopes: [String] = [Self.driveFileScope],
        storageNamespace: String = "saier.production.macos.provider.google-drive"
    ) {
        self.clientID = clientID
        self.redirectURI = redirectURI
        self.authorizeEndpoint = authorizeEndpoint
        self.tokenEndpoint = tokenEndpoint
        self.scopes = scopes
        self.storageNamespace = storageNamespace
    }

    nonisolated static func fromBundleInfo(_ bundle: Bundle = .main) -> GoogleDriveOAuthConfiguration? {
        guard let rawClientID = bundle.object(forInfoDictionaryKey: "SaierGoogleDriveClientID") as? String,
              let rawRedirect = bundle.object(forInfoDictionaryKey: "SaierGoogleDriveRedirectURI") as? String
        else {
            return nil
        }
        let clientID = rawClientID.trimmingCharacters(in: .whitespacesAndNewlines)
        let redirect = rawRedirect.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clientID.isEmpty, !redirect.isEmpty else {
            return nil
        }
        return GoogleDriveOAuthConfiguration(clientID: clientID, redirectURI: redirect)
    }
}

struct GoogleDriveSession: Codable, Equatable, Sendable {
    let ownerPlatformUID: String
    let accountID: String
    let accessToken: String
    let refreshToken: String?
    let expiresAt: Date
}

protocol GoogleDriveCredentialStore: Sendable {
    var isConfigured: Bool { get }

    func currentSession(forPlatformUID platformUID: String) async -> GoogleDriveSession?
    func connect(
        forPlatformUID platformUID: String,
        authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
    ) async throws -> GoogleDriveSession
    func cancelConnect() async
    func accessToken(forPlatformUID platformUID: String, forceRefresh: Bool) async throws -> String
    func disconnect() async -> Bool
}

struct GoogleDriveHTTPResponse: Sendable, Equatable {
    let statusCode: Int
    let headers: [String: String]
    let data: Data

    init(statusCode: Int, headers: [String: String] = [:], data: Data = Data()) {
        self.statusCode = statusCode
        self.headers = headers
        self.data = data
    }

    func headerValue(_ name: String) -> String? {
        for (key, value) in headers {
            if key.caseInsensitiveCompare(name) == .orderedSame {
                return value
            }
        }
        return nil
    }
}

protocol GoogleDriveAPITransport: Sendable {
    func perform(request: URLRequest) async throws -> GoogleDriveHTTPResponse
    func uploadFile(
        request: URLRequest,
        fromFile fileURL: URL,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> GoogleDriveHTTPResponse
    func download(
        request: URLRequest,
        to destinationURL: URL,
        maxBytes: Int64?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> Int64
}

protocol GoogleDriveKeychainBacking: Sendable {
    func load(namespace: String) -> Data?
    func save(_ data: Data, namespace: String) -> Bool
    func delete(namespace: String) -> Bool
}

struct SystemGoogleDriveKeychainBacking: GoogleDriveKeychainBacking {
    let useDataProtectionKeychain: Bool

    init(useDataProtectionKeychain: Bool = true) {
        self.useDataProtectionKeychain = useDataProtectionKeychain
    }

    func load(namespace: String) -> Data? {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: namespace,
            kSecAttrAccount as String: "session",
            kSecReturnData as String: true,
        ]
        if useDataProtectionKeychain {
            query[kSecUseDataProtectionKeychain as String] = true
        }
        var item: CFTypeRef?
        let status = SecItemCopyMatching(query as CFDictionary, &item)
        guard status == errSecSuccess, let data = item as? Data else {
            return nil
        }
        return data
    }

    func save(_ data: Data, namespace: String) -> Bool {
        _ = delete(namespace: namespace)
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: namespace,
            kSecAttrAccount as String: "session",
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
            kSecValueData as String: data,
        ]
        if useDataProtectionKeychain {
            query[kSecUseDataProtectionKeychain as String] = true
        }
        let status = SecItemAdd(query as CFDictionary, nil)
        return status == errSecSuccess
    }

    func delete(namespace: String) -> Bool {
        var query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: namespace,
            kSecAttrAccount as String: "session",
        ]
        if useDataProtectionKeychain {
            query[kSecUseDataProtectionKeychain as String] = true
        }
        let status = SecItemDelete(query as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }
}

private final class GoogleDriveNoRedirectDelegate: NSObject, URLSessionTaskDelegate, Sendable {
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

private final class GoogleDriveUploadProgressDelegate: NSObject, URLSessionTaskDelegate, @unchecked Sendable {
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

final class LiveGoogleDriveAPITransport: GoogleDriveAPITransport, @unchecked Sendable {
    private let apiSession: URLSession
    private let uploadDelegate = GoogleDriveUploadProgressDelegate()
    private let uploadSession: URLSession

    init() {
        let apiConfig = URLSessionConfiguration.ephemeral
        apiConfig.httpCookieStorage = nil
        apiConfig.httpShouldSetCookies = false
        apiConfig.urlCache = nil
        apiConfig.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        apiConfig.waitsForConnectivity = false
        apiConfig.timeoutIntervalForRequest = 30
        apiConfig.timeoutIntervalForResource = 300
        let apiQueue = OperationQueue()
        apiQueue.name = "fun.yunle.saier.gdrive.api"
        self.apiSession = URLSession(configuration: apiConfig, delegate: GoogleDriveNoRedirectDelegate(), delegateQueue: apiQueue)

        let uploadConfig = URLSessionConfiguration.ephemeral
        uploadConfig.httpCookieStorage = nil
        uploadConfig.httpShouldSetCookies = false
        uploadConfig.urlCache = nil
        uploadConfig.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        uploadConfig.waitsForConnectivity = false
        uploadConfig.timeoutIntervalForRequest = 60
        uploadConfig.timeoutIntervalForResource = 600
        let uploadQueue = OperationQueue()
        uploadQueue.name = "fun.yunle.saier.gdrive.upload"
        self.uploadSession = URLSession(configuration: uploadConfig, delegate: uploadDelegate, delegateQueue: uploadQueue)
    }

    deinit {
        apiSession.finishTasksAndInvalidate()
        uploadSession.finishTasksAndInvalidate()
    }

    private static func convertHeaders(_ http: HTTPURLResponse?) -> [String: String] {
        guard let fields = http?.allHeaderFields else { return [:] }
        var result: [String: String] = [:]
        for (key, value) in fields {
            if let k = key as? String, let v = value as? String {
                result[k] = v
            }
        }
        return result
    }

    func perform(request: URLRequest) async throws -> GoogleDriveHTTPResponse {
        let (data, response) = try await apiSession.data(for: request)
        let http = response as? HTTPURLResponse
        return GoogleDriveHTTPResponse(
            statusCode: http?.statusCode ?? 0,
            headers: Self.convertHeaders(http),
            data: data
        )
    }

    func uploadFile(
        request: URLRequest,
        fromFile fileURL: URL,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> GoogleDriveHTTPResponse {
        guard let url = request.url, YunleStorageClient.validatePresignedURL(url) else {
            throw YunleStorageError.invalidURL
        }
        try Task.checkCancellation()

        let box = LockedTransferTaskBox()
        return try await withTaskCancellationHandler {
            try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<GoogleDriveHTTPResponse, Error>) in
                let once = LockedOnceContinuation(continuation)
                if box.isAlreadyCancelled {
                    once.resume(throwing: CancellationError())
                    return
                }

                let task = uploadSession.uploadTask(with: request, fromFile: fileURL) { [weak uploadDelegate] data, response, error in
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
                    let http = response as? HTTPURLResponse
                    let resp = GoogleDriveHTTPResponse(
                        statusCode: http?.statusCode ?? 0,
                        headers: Self.convertHeaders(http),
                        data: data ?? Data()
                    )
                    if (200..<300).contains(resp.statusCode) {
                        onProgress(1.0)
                    }
                    once.resume(returning: resp)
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

    func download(
        request: URLRequest,
        to destinationURL: URL,
        maxBytes: Int64?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> Int64 {
        guard let url = request.url, YunleStorageClient.validatePresignedURL(url) else {
            throw YunleStorageError.invalidURL
        }
        try Task.checkCancellation()
        let cap = maxBytes ?? Int64(2 * 1024 * 1024 * 1024)
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 60
        config.timeoutIntervalForResource = 600

        let session = URLSession(configuration: config, delegate: GoogleDriveNoRedirectDelegate(), delegateQueue: nil)
        defer { session.finishTasksAndInvalidate() }

        let (asyncBytes, response) = try await session.bytes(for: request)
        guard let http = response as? HTTPURLResponse,
              (200..<300).contains(http.statusCode)
        else {
            let status = (response as? HTTPURLResponse)?.statusCode ?? 0
            if status == 401 {
                throw YunleStorageError.httpFailure(status: 401, message: "google_drive_unauthorized")
            }
            throw YunleStorageError.httpFailure(status: status, message: "google_drive_download_failed")
        }

        let expectedLen = http.expectedContentLength
        if expectedLen > 0 && expectedLen > cap {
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
            if totalWritten > cap {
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

private final class GoogleDriveOAuthHTTPSession: Sendable {
    static let shared = GoogleDriveOAuthHTTPSession()
    private let session: URLSession

    private init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpCookieStorage = nil
        config.httpShouldSetCookies = false
        config.urlCache = nil
        config.requestCachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        config.waitsForConnectivity = false
        config.timeoutIntervalForRequest = 30
        config.timeoutIntervalForResource = 60
        self.session = URLSession(configuration: config, delegate: GoogleDriveNoRedirectDelegate(), delegateQueue: nil)
    }

    func send(_ request: URLRequest) async throws -> (Int, Data) {
        let (data, response) = try await session.data(for: request)
        let status = (response as? HTTPURLResponse)?.statusCode ?? 0
        return (status, data)
    }
}

typealias GoogleDriveOAuthHTTPTransport = @Sendable (URLRequest) async throws -> (Int, Data)

actor KeychainGoogleDriveCredentialStore: GoogleDriveCredentialStore {
    nonisolated let config: GoogleDriveOAuthConfiguration?
    nonisolated var isConfigured: Bool { config != nil }

    private let keychain: any GoogleDriveKeychainBacking
    private let http: GoogleDriveOAuthHTTPTransport
    private let now: @Sendable () -> Date
    private var inMemorySession: GoogleDriveSession?
    private var pendingConnectTask: Task<URL, Error>?

    init(
        config: GoogleDriveOAuthConfiguration? = GoogleDriveOAuthConfiguration.fromBundleInfo(),
        useDataProtectionKeychain: Bool = true,
        keychain: (any GoogleDriveKeychainBacking)? = nil,
        http: GoogleDriveOAuthHTTPTransport? = nil,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.config = config
        self.keychain = keychain ?? SystemGoogleDriveKeychainBacking(useDataProtectionKeychain: useDataProtectionKeychain)
        self.http = http ?? { req in
            try await GoogleDriveOAuthHTTPSession.shared.send(req)
        }
        self.now = now
    }

    func currentSession(forPlatformUID platformUID: String) async -> GoogleDriveSession? {
        guard let config else { return nil }
        if let inMemorySession {
            if inMemorySession.ownerPlatformUID == platformUID {
                return inMemorySession
            }
            self.inMemorySession = nil
            _ = keychain.delete(namespace: config.storageNamespace)
            return nil
        }
        guard let data = keychain.load(namespace: config.storageNamespace),
              let loaded = try? JSONDecoder().decode(GoogleDriveSession.self, from: data)
        else {
            return nil
        }
        guard loaded.ownerPlatformUID == platformUID else {
            _ = keychain.delete(namespace: config.storageNamespace)
            return nil
        }
        inMemorySession = loaded
        return loaded
    }

    func connect(
        forPlatformUID platformUID: String,
        authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
    ) async throws -> GoogleDriveSession {
        guard let config,
              let authRedirect = Self.parseRedirect(config.redirectURI)
        else {
            throw YunleStorageError.providerNotConfigured
        }
        try Task.checkCancellation()

        let codeVerifier = try Self.randomBase64URLString(byteCount: 32)
        let codeChallenge = Self.base64URLEncoded(Data(SHA256.hash(data: Data(codeVerifier.utf8))))
        let state = try Self.randomBase64URLString(byteCount: 24)

        guard var authComponents = URLComponents(url: config.authorizeEndpoint, resolvingAgainstBaseURL: false) else {
            throw YunleStorageError.providerNotConfigured
        }
        authComponents.queryItems = [
            URLQueryItem(name: "client_id", value: config.clientID),
            URLQueryItem(name: "redirect_uri", value: config.redirectURI),
            URLQueryItem(name: "response_type", value: "code"),
            URLQueryItem(name: "scope", value: config.scopes.joined(separator: " ")),
            URLQueryItem(name: "access_type", value: "offline"),
            URLQueryItem(name: "prompt", value: "consent"),
            URLQueryItem(name: "code_challenge", value: codeChallenge),
            URLQueryItem(name: "code_challenge_method", value: "S256"),
            URLQueryItem(name: "state", value: state),
        ]
        guard let authURL = authComponents.url else {
            throw YunleStorageError.providerNotConfigured
        }

        let request = PendingSignInRequest(
            attemptID: UUID(),
            authorizationURL: authURL,
            redirect: authRedirect,
            state: state
        )

        let authTask = Task<URL, Error> {
            try Task.checkCancellation()
            if let authenticate {
                return try await authenticate(request)
            }
            return try await Self.authenticateInBrowser(request)
        }
        pendingConnectTask = authTask
        defer { pendingConnectTask = nil }

        let callbackURL: URL
        do {
            callbackURL = try await withTaskCancellationHandler {
                try await authTask.value
            } onCancel: {
                authTask.cancel()
            }
        } catch is CancellationError {
            throw YunleStorageError.cancelled
        } catch YunleAuthError.cancelled {
            throw YunleStorageError.cancelled
        } catch YunleAuthError.providerError(code: "access_denied", description: _) {
            throw YunleStorageError.cancelled
        } catch let storageErr as YunleStorageError {
            throw storageErr
        } catch {
            throw YunleStorageError.reauthRequired
        }

        let queryItems = URLComponents(url: callbackURL, resolvingAgainstBaseURL: false)?.queryItems ?? []
        if let errParam = queryItems.first(where: { $0.name == "error" })?.value {
            if errParam == "access_denied" {
                throw YunleStorageError.cancelled
            }
            throw YunleStorageError.reauthRequired
        }
        let callbackState = queryItems.first(where: { $0.name == "state" })?.value
        let code = queryItems.first(where: { $0.name == "code" })?.value
        guard callbackState == state,
              let code, !code.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        else {
            throw YunleStorageError.reauthRequired
        }

        let tokenDTO = try await exchangeToken(
            endpoint: config.tokenEndpoint,
            formParams: [
                ("grant_type", "authorization_code"),
                ("code", code),
                ("code_verifier", codeVerifier),
                ("client_id", config.clientID),
                ("redirect_uri", config.redirectURI),
            ]
        )
        guard !tokenDTO.accessToken.isEmpty else {
            throw YunleStorageError.reauthRequired
        }

        let expiresAt = now().addingTimeInterval(TimeInterval(max(60, tokenDTO.expiresIn ?? 3600)))
        let accountID = await fetchAccountID(accessToken: tokenDTO.accessToken) ?? "google-drive:\(platformUID)"
        let session = GoogleDriveSession(
            ownerPlatformUID: platformUID,
            accountID: accountID,
            accessToken: tokenDTO.accessToken,
            refreshToken: tokenDTO.refreshToken,
            expiresAt: expiresAt
        )
        guard let encoded = try? JSONEncoder().encode(session),
              keychain.save(encoded, namespace: config.storageNamespace)
        else {
            throw YunleStorageError.storageUnavailable
        }
        inMemorySession = session
        return session
    }

    func cancelConnect() async {
        pendingConnectTask?.cancel()
        pendingConnectTask = nil
    }

    func accessToken(forPlatformUID platformUID: String, forceRefresh: Bool) async throws -> String {
        guard let config else {
            throw YunleStorageError.providerNotConfigured
        }
        guard let session = await currentSession(forPlatformUID: platformUID) else {
            throw YunleStorageError.notConnected
        }
        if !forceRefresh, session.expiresAt > now().addingTimeInterval(30) {
            return session.accessToken
        }
        guard let refreshToken = session.refreshToken, !refreshToken.isEmpty else {
            _ = await disconnect()
            throw YunleStorageError.reauthRequired
        }

        let tokenDTO: TokenResponseDTO
        do {
            tokenDTO = try await exchangeToken(
                endpoint: config.tokenEndpoint,
                formParams: [
                    ("grant_type", "refresh_token"),
                    ("refresh_token", refreshToken),
                    ("client_id", config.clientID),
                ]
            )
        } catch YunleStorageError.reauthRequired {
            _ = await disconnect()
            throw YunleStorageError.reauthRequired
        }

        guard !tokenDTO.accessToken.isEmpty else {
            _ = await disconnect()
            throw YunleStorageError.reauthRequired
        }

        let expiresAt = now().addingTimeInterval(TimeInterval(max(60, tokenDTO.expiresIn ?? 3600)))
        let updatedSession = GoogleDriveSession(
            ownerPlatformUID: session.ownerPlatformUID,
            accountID: session.accountID,
            accessToken: tokenDTO.accessToken,
            refreshToken: tokenDTO.refreshToken ?? session.refreshToken,
            expiresAt: expiresAt
        )
        guard let encoded = try? JSONEncoder().encode(updatedSession),
              keychain.save(encoded, namespace: config.storageNamespace)
        else {
            throw YunleStorageError.storageUnavailable
        }
        inMemorySession = updatedSession
        return updatedSession.accessToken
    }

    func disconnect() async -> Bool {
        inMemorySession = nil
        guard let config else { return true }
        return keychain.delete(namespace: config.storageNamespace)
    }

    // MARK: - OAuth Helpers

    @MainActor
    private static func authenticateInBrowser(_ request: PendingSignInRequest) async throws -> URL {
        guard let anchor = NSApp.keyWindow else { throw YunleAuthError.browserStartFailed }
        return try await YunleWebAuthSession().authenticate(request: request, anchor: anchor)
    }

    private func exchangeToken(endpoint: URL, formParams: [(String, String)]) async throws -> TokenResponseDTO {
        var req = URLRequest(url: endpoint)
        req.httpMethod = "POST"
        req.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        let bodyString = formParams
            .map { "\(Self.formURLEncode($0.0))=\(Self.formURLEncode($0.1))" }
            .joined(separator: "&")
        req.httpBody = Data(bodyString.utf8)

        let (status, data): (Int, Data)
        do {
            (status, data) = try await http(req)
        } catch is CancellationError {
            throw YunleStorageError.cancelled
        } catch is URLError {
            throw YunleStorageError.network
        } catch let storageErr as YunleStorageError {
            throw storageErr
        } catch {
            throw YunleStorageError.storageUnavailable
        }

        if (200..<300).contains(status) {
            guard let dto = try? JSONDecoder().decode(TokenResponseDTO.self, from: data) else {
                throw YunleStorageError.invalidResponse
            }
            return dto
        }
        if status == 400 || status == 401 {
            throw YunleStorageError.reauthRequired
        }
        if status == 429 || status >= 500 {
            throw YunleStorageError.storageUnavailable
        }
        throw YunleStorageError.httpFailure(status: status, message: "google_oauth_error_\(status)")
    }

    private func fetchAccountID(accessToken: String) async -> String? {
        var components = URLComponents(
            url: GoogleDriveArtworkProvider.apiBaseURL.appendingPathComponent("about"),
            resolvingAgainstBaseURL: false
        )
        components?.queryItems = [URLQueryItem(name: "fields", value: "user(permissionId,emailAddress)")]
        guard let url = components?.url else { return nil }
        var req = URLRequest(url: url)
        req.httpMethod = "GET"
        req.cachePolicy = .reloadIgnoringLocalAndRemoteCacheData
        req.setValue("Bearer \(accessToken)", forHTTPHeaderField: "Authorization")
        guard let (status, data) = try? await http(req),
              (200..<300).contains(status),
              let about = try? JSONDecoder().decode(AboutUserResponseDTO.self, from: data)
        else {
            return nil
        }
        return about.user?.permissionId ?? about.user?.emailAddress
    }

    private struct TokenResponseDTO: Decodable {
        let accessToken: String
        let refreshToken: String?
        let expiresIn: Int?

        enum CodingKeys: String, CodingKey {
            case accessToken = "access_token"
            case refreshToken = "refresh_token"
            case expiresIn = "expires_in"
        }
    }

    private struct AboutUserResponseDTO: Decodable {
        struct UserDTO: Decodable {
            let permissionId: String?
            let emailAddress: String?
        }

        let user: UserDTO?
    }

    nonisolated static func parseRedirect(_ redirectURI: String) -> AuthRedirect? {
        guard let components = URLComponents(string: redirectURI),
              let scheme = components.scheme?.lowercased(),
              !scheme.isEmpty
        else {
            return nil
        }
        if scheme == "https" {
            guard let url = URL(string: redirectURI),
                  let host = components.host, !host.isEmpty
            else {
                return nil
            }
            return .https(url)
        }
        let rawPath = components.path
        let normalizedPath = rawPath.isEmpty ? "/" : (rawPath.hasPrefix("/") ? rawPath : "/\(rawPath)")
        return .customScheme(scheme: scheme, path: normalizedPath)
    }

    nonisolated private static func formURLEncode(_ value: String) -> String {
        let allowed = CharacterSet.alphanumerics.union(CharacterSet(charactersIn: "-._~"))
        return value.addingPercentEncoding(withAllowedCharacters: allowed) ?? value
    }

    nonisolated private static func randomBase64URLString(byteCount: Int) throws -> String {
        var bytes = [UInt8](repeating: 0, count: byteCount)
        let status = SecRandomCopyBytes(kSecRandomDefault, byteCount, &bytes)
        guard status == errSecSuccess else {
            throw YunleStorageError.storageUnavailable
        }
        return base64URLEncoded(Data(bytes))
    }

    nonisolated private static func base64URLEncoded(_ data: Data) -> String {
        data.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }
}

actor GoogleDriveArtworkProvider: CloudArtworkProviderBackend {
    nonisolated let descriptor = CloudArtworkProviderDescriptor(
        id: .googleDrive,
        zhName: "Google Drive",
        enName: "Google Drive",
        zhSubtitle: "云乐坊会员专属外部云盘（仅授权应用文件）",
        enSubtitle: "YunLeFun Member external cloud (app-scoped drive.file)",
        systemImage: "externaldrive.badge.icloud",
        requiresActiveMembership: true,
        usesUniversalYunlefunQuota: false
    )

    nonisolated static let apiBaseURL = URL(string: "https://www.googleapis.com/drive/v3")!
    nonisolated static let uploadBaseURL = URL(string: "https://www.googleapis.com/upload/drive/v3")!
    nonisolated static let artworkContentType = "application/vnd.saier.project"

    private let credentials: any GoogleDriveCredentialStore
    private let transport: any GoogleDriveAPITransport
    private let now: @Sendable () -> Date
    private var membershipEligibility: SaierMembershipEligibility = .checking

    nonisolated var isConfigured: Bool { credentials.isConfigured }

    init(
        credentials: any GoogleDriveCredentialStore = KeychainGoogleDriveCredentialStore(),
        transport: any GoogleDriveAPITransport = LiveGoogleDriveAPITransport(),
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.credentials = credentials
        self.transport = transport
        self.now = now
    }

    nonisolated func availability(
        canAuthenticate: Bool,
        authContext: SaierPlatformAuthContext,
        membership: SaierMembershipEligibility,
        now: Date
    ) -> CloudProviderAvailability {
        guard canAuthenticate else { return .requiresBuildEntitlement }
        guard authContext.status == .authenticated,
              let uid = authContext.authenticatedUID,
              !uid.isEmpty
        else {
            return .requiresPlatformSignIn
        }
        switch membership {
        case .checking:
            return .membershipChecking
        case .transientlyUnavailable:
            return .membershipUnavailable
        case .inactive:
            return .requiresActiveMembership
        case .active(let expireAt):
            if let expireAt, expireAt <= now {
                return .requiresActiveMembership
            }
            return isConfigured ? .available : .notConfigured
        }
    }

    func applyAuthContext(
        _ context: SaierPlatformAuthContext,
        membership: SaierMembershipEligibility,
        now: Date
    ) async -> CloudProviderConnectionState {
        membershipEligibility = membership
        switch context.status {
        case .guest:
            _ = await credentials.disconnect()
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        case .reauthRequired:
            return .disconnected(needsReauth: true, hadStorageFailure: false)
        case .authenticated:
            guard let uid = context.authenticatedUID, !uid.isEmpty else {
                _ = await credentials.disconnect()
                return .disconnected(needsReauth: false, hadStorageFailure: false)
            }
            if membership.isConfirmedInactive(at: now) {
                _ = await credentials.disconnect()
                return .disconnected(needsReauth: false, hadStorageFailure: false)
            }
            guard membership.isActive(at: now) else {
                // Preserve persisted credentials during cold start (.checking) or transient outages (.unavailable).
                _ = await credentials.currentSession(forPlatformUID: uid)
                return .disconnected(needsReauth: false, hadStorageFailure: false)
            }
            return await restoreConnection(expectedPlatformUID: uid)
        }
    }

    func restoreConnection(expectedPlatformUID: String?) async -> CloudProviderConnectionState {
        guard let expectedPlatformUID, !expectedPlatformUID.isEmpty else {
            _ = await credentials.disconnect()
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        }
        guard isConfigured,
              let session = await credentials.currentSession(forPlatformUID: expectedPlatformUID)
        else {
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        }
        return .connected(ownerUID: session.ownerPlatformUID, sessionID: session.accountID)
    }

    func connect(
        expectedPlatformUID: String?,
        membership: SaierMembershipEligibility,
        now: Date,
        authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
    ) async throws -> CloudProviderConnectionState {
        membershipEligibility = membership
        guard let uid = expectedPlatformUID, !uid.isEmpty else {
            throw YunleStorageError.notConnected
        }
        guard membership.isActive(at: now) else {
            throw YunleStorageError.membershipRequired
        }
        guard isConfigured else {
            throw YunleStorageError.providerNotConfigured
        }
        let session = try await credentials.connect(forPlatformUID: uid, authenticate: authenticate)
        return .connected(ownerUID: session.ownerPlatformUID, sessionID: session.accountID)
    }

    func cancelConnect() async {
        await credentials.cancelConnect()
    }

    func disconnect() async -> Bool {
        await credentials.disconnect()
    }

    func handleAccountChange(expectedPlatformUID: String?) async -> CloudProviderConnectionState {
        if expectedPlatformUID == nil {
            _ = await credentials.disconnect()
            return .disconnected(needsReauth: false, hadStorageFailure: false)
        }
        return await restoreConnection(expectedPlatformUID: expectedPlatformUID)
    }

    func listArtworksAndQuota(expectedPlatformUID: String?) async throws -> CloudArtworkListResult {
        let uid = try requireMemberAndOwner(expectedPlatformUID: expectedPlatformUID)
        async let quotaTask = fetchDriveQuota(platformUID: uid)
        async let filesTask = fetchDriveFiles(platformUID: uid)
        let (quota, files) = try await (quotaTask, filesTask)
        return CloudArtworkListResult(quota: quota, files: files.sorted { $0.updatedAt > $1.updatedAt })
    }

    func uploadArtwork(
        from fileURL: URL,
        fileName: String,
        contentType: String,
        sizeBytes: Int64,
        expectedPlatformUID: String?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> (CloudArtworkItem, CloudArtworkQuotaSummary?) {
        let uid = try requireMemberAndOwner(expectedPlatformUID: expectedPlatformUID)
        let metadata: [String: Any] = [
            "name": fileName,
            "mimeType": contentType,
            "appProperties": [
                "saierApp": "saier",
                "saierKind": "studio-project",
            ],
        ]
        let metaDataBytes = try JSONSerialization.data(withJSONObject: metadata)

        var components = URLComponents(url: Self.uploadBaseURL.appendingPathComponent("files"), resolvingAgainstBaseURL: false)!
        components.queryItems = [
            URLQueryItem(name: "uploadType", value: "resumable"),
            URLQueryItem(name: "fields", value: "id,name,mimeType,size,createdTime,modifiedTime,trashed,appProperties"),
        ]
        var initReq = URLRequest(url: components.url!)
        initReq.httpMethod = "POST"
        initReq.setValue("application/json; charset=UTF-8", forHTTPHeaderField: "Content-Type")
        initReq.setValue(contentType, forHTTPHeaderField: "X-Upload-Content-Type")
        initReq.setValue(String(sizeBytes), forHTTPHeaderField: "X-Upload-Content-Length")
        initReq.httpBody = metaDataBytes

        let initResponse = try await sendAuthenticatedResponse(initReq, platformUID: uid)
        guard let location = initResponse.headerValue("Location"),
              let sessionURL = URL(string: location),
              YunleStorageClient.validatePresignedURL(sessionURL)
        else {
            throw YunleStorageError.invalidResponse
        }

        var uploadReq = URLRequest(url: sessionURL)
        uploadReq.httpMethod = "PUT"
        uploadReq.setValue(contentType, forHTTPHeaderField: "Content-Type")
        uploadReq.setValue(String(sizeBytes), forHTTPHeaderField: "Content-Length")

        let uploadResp: GoogleDriveHTTPResponse
        do {
            uploadResp = try await transport.uploadFile(request: uploadReq, fromFile: fileURL, onProgress: onProgress)
        } catch is CancellationError {
            throw YunleStorageError.cancelled
        } catch is URLError {
            throw YunleStorageError.network
        } catch let storageErr as YunleStorageError {
            throw storageErr
        } catch {
            throw YunleStorageError.storageUnavailable
        }

        guard (200..<300).contains(uploadResp.statusCode) else {
            if uploadResp.statusCode == 401 {
                throw YunleStorageError.reauthRequired
            }
            if uploadResp.statusCode == 429 || uploadResp.statusCode >= 500 {
                throw YunleStorageError.storageUnavailable
            }
            throw YunleStorageError.httpFailure(status: uploadResp.statusCode, message: "google_drive_error_\(uploadResp.statusCode)")
        }

        onProgress(1.0)
        let dto = try decode(DriveFileDTO.self, from: uploadResp.data)
        guard let mapped = dto.toDomain(ownerUID: uid, fallbackSizeBytes: sizeBytes, now: now()) else {
            throw YunleStorageError.invalidResponse
        }
        let quota = try? await fetchDriveQuota(platformUID: uid)
        return (mapped, quota)
    }

    func downloadArtwork(
        _ item: CloudArtworkItem,
        to destinationURL: URL,
        maxBytes: Int64?,
        expectedPlatformUID: String?,
        onProgress: @escaping @Sendable (Double) -> Void
    ) async throws -> (Int64, CloudArtworkQuotaSummary?) {
        let uid = try requireMemberAndOwner(expectedPlatformUID: expectedPlatformUID)
        guard item.providerID == .googleDrive, item.userId == uid else {
            throw YunleStorageError.accountMismatch
        }
        var components = URLComponents(url: Self.apiBaseURL.appendingPathComponent("files/\(item.remoteID)"), resolvingAgainstBaseURL: false)!
        components.queryItems = [URLQueryItem(name: "alt", value: "media")]
        var req = URLRequest(url: components.url!)
        req.httpMethod = "GET"

        var token = try await credentials.accessToken(forPlatformUID: uid, forceRefresh: false)
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")

        let bytes: Int64
        do {
            bytes = try await transport.download(request: req, to: destinationURL, maxBytes: maxBytes, onProgress: onProgress)
        } catch YunleStorageError.httpFailure(status: 401, _) {
            try? FileManager.default.removeItem(at: destinationURL)
            token = try await credentials.accessToken(forPlatformUID: uid, forceRefresh: true)
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            do {
                bytes = try await transport.download(request: req, to: destinationURL, maxBytes: maxBytes, onProgress: onProgress)
            } catch YunleStorageError.httpFailure(status: 401, _) {
                try? FileManager.default.removeItem(at: destinationURL)
                throw YunleStorageError.reauthRequired
            }
        }

        guard bytes > 0, (item.sizeBytes <= 0 || bytes == item.sizeBytes) else {
            try? FileManager.default.removeItem(at: destinationURL)
            throw YunleStorageError.invalidResponse
        }
        return (bytes, nil)
    }

    func renameArtwork(
        _ item: CloudArtworkItem,
        newFileName: String,
        expectedPlatformUID: String?
    ) async throws -> (CloudArtworkItem, CloudArtworkQuotaSummary?) {
        let uid = try requireMemberAndOwner(expectedPlatformUID: expectedPlatformUID)
        guard item.providerID == .googleDrive, item.userId == uid else {
            throw YunleStorageError.accountMismatch
        }
        var components = URLComponents(url: Self.apiBaseURL.appendingPathComponent("files/\(item.remoteID)"), resolvingAgainstBaseURL: false)!
        components.queryItems = [
            URLQueryItem(name: "fields", value: "id,name,mimeType,size,createdTime,modifiedTime,trashed,appProperties"),
        ]
        var req = URLRequest(url: components.url!)
        req.httpMethod = "PATCH"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: ["name": newFileName])

        let data = try await sendAuthenticated(req, platformUID: uid)
        let dto = try decode(DriveFileDTO.self, from: data)
        guard let mapped = dto.toDomain(ownerUID: uid, fallbackSizeBytes: item.sizeBytes, now: now()) else {
            throw YunleStorageError.invalidResponse
        }
        return (mapped, nil)
    }

    func deleteArtwork(
        _ item: CloudArtworkItem,
        expectedPlatformUID: String?
    ) async throws -> CloudArtworkQuotaSummary? {
        let uid = try requireMemberAndOwner(expectedPlatformUID: expectedPlatformUID)
        guard item.providerID == .googleDrive, item.userId == uid else {
            throw YunleStorageError.accountMismatch
        }
        var req = URLRequest(url: Self.apiBaseURL.appendingPathComponent("files/\(item.remoteID)"))
        req.httpMethod = "DELETE"
        _ = try await sendAuthenticated(req, platformUID: uid)
        return try? await fetchDriveQuota(platformUID: uid)
    }

    // MARK: - Helpers

    private func requireMemberAndOwner(expectedPlatformUID: String?) throws -> String {
        guard membershipEligibility.isActive(at: now()) else {
            throw YunleStorageError.membershipRequired
        }
        guard isConfigured else {
            throw YunleStorageError.providerNotConfigured
        }
        guard let uid = expectedPlatformUID, !uid.isEmpty else {
            throw YunleStorageError.notConnected
        }
        return uid
    }

    private func fetchDriveQuota(platformUID: String) async throws -> CloudArtworkQuotaSummary {
        var components = URLComponents(url: Self.apiBaseURL.appendingPathComponent("about"), resolvingAgainstBaseURL: false)!
        components.queryItems = [
            URLQueryItem(name: "fields", value: "user(emailAddress,permissionId),storageQuota(limit,usage,usageInDrive)"),
        ]
        var req = URLRequest(url: components.url!)
        req.httpMethod = "GET"
        let data = try await sendAuthenticated(req, platformUID: platformUID)
        let about = try decode(DriveAboutDTO.self, from: data)
        let limit = about.storageQuota?.limit.flatMap { Int64($0) } ?? 0
        let usage = about.storageQuota?.usage.flatMap { Int64($0) } ?? 0
        let available = limit > 0 ? max(0, limit - usage) : Int64.max / 2
        return CloudArtworkQuotaSummary(
            usedBytes: usage,
            quotaBytes: limit,
            availableBytes: available,
            singleFileLimitBytes: nil,
            isUniversalYunlefunQuota: false,
            membershipIsActive: membershipEligibility.isActive(at: now()),
            membershipLevel: nil,
            membershipExpireAt: nil,
            updatedAt: now(),
            ownerID: about.user?.permissionId ?? about.user?.emailAddress,
            yunleQuota: nil
        )
    }

    private func fetchDriveFiles(platformUID: String) async throws -> [CloudArtworkItem] {
        var components = URLComponents(url: Self.apiBaseURL.appendingPathComponent("files"), resolvingAgainstBaseURL: false)!
        components.queryItems = [
            URLQueryItem(
                name: "q",
                value: "trashed = false and appProperties has { key='saierApp' and value='saier' } and appProperties has { key='saierKind' and value='studio-project' }"
            ),
            URLQueryItem(name: "pageSize", value: "100"),
            URLQueryItem(name: "fields", value: "files(id,name,mimeType,size,createdTime,modifiedTime,trashed,appProperties)"),
        ]
        var req = URLRequest(url: components.url!)
        req.httpMethod = "GET"
        let data = try await sendAuthenticated(req, platformUID: platformUID)
        let list = try decode(DriveFilesListDTO.self, from: data)
        let currentNow = now()
        return list.files.compactMap { $0.toDomain(ownerUID: platformUID, now: currentNow) }
    }

    private func sendAuthenticated(_ baseRequest: URLRequest, platformUID: String) async throws -> Data {
        try await sendAuthenticatedResponse(baseRequest, platformUID: platformUID).data
    }

    private func sendAuthenticatedResponse(
        _ baseRequest: URLRequest,
        platformUID: String
    ) async throws -> GoogleDriveHTTPResponse {
        let token = try await credentials.accessToken(forPlatformUID: platformUID, forceRefresh: false)
        var req = baseRequest
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")

        var response = try await performTransport(req)
        if response.statusCode == 401 {
            let refreshed = try await credentials.accessToken(forPlatformUID: platformUID, forceRefresh: true)
            req.setValue("Bearer \(refreshed)", forHTTPHeaderField: "Authorization")
            response = try await performTransport(req)
        }
        if (200..<300).contains(response.statusCode) {
            return response
        }
        if response.statusCode == 401 {
            throw YunleStorageError.reauthRequired
        }
        if response.statusCode == 429 || response.statusCode >= 500 {
            throw YunleStorageError.storageUnavailable
        }
        throw YunleStorageError.httpFailure(status: response.statusCode, message: "google_drive_error_\(response.statusCode)")
    }

    private func performTransport(_ req: URLRequest) async throws -> GoogleDriveHTTPResponse {
        do {
            return try await transport.perform(request: req)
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

    private func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
        do {
            return try JSONDecoder().decode(type, from: data)
        } catch {
            throw YunleStorageError.invalidResponse
        }
    }

    private struct DriveAboutDTO: Decodable {
        struct UserDTO: Decodable {
            let emailAddress: String?
            let permissionId: String?
        }

        struct QuotaDTO: Decodable {
            let limit: String?
            let usage: String?
            let usageInDrive: String?
        }

        let user: UserDTO?
        let storageQuota: QuotaDTO?
    }

    private struct DriveFilesListDTO: Decodable {
        let files: [DriveFileDTO]
    }

    private struct DriveFileDTO: Decodable {
        let id: String
        let name: String
        let mimeType: String?
        let size: String?
        let createdTime: FlexibleTimestamp?
        let modifiedTime: FlexibleTimestamp?
        let trashed: Bool?
        let appProperties: [String: String]?

        func toDomain(ownerUID: String, fallbackSizeBytes: Int64 = 0, now: Date) -> CloudArtworkItem? {
            guard trashed != true,
                  appProperties?["saierApp"] == "saier",
                  appProperties?["saierKind"] == "studio-project"
            else {
                return nil
            }
            let parsedSize = size.flatMap { Int64($0) } ?? fallbackSizeBytes
            guard parsedSize > 0 else { return nil }
            let created = createdTime?.date ?? modifiedTime?.date ?? now
            let updated = modifiedTime?.date ?? createdTime?.date ?? now
            return CloudArtworkItem(
                id: id,
                providerID: .googleDrive,
                appId: "saier",
                fileId: id,
                reservationId: id,
                storageKey: "gdrive://\(id)",
                name: CloudArtworkNamePolicy.displayName(name),
                fileName: name,
                kind: "studio-project",
                contentType: mimeType ?? GoogleDriveArtworkProvider.artworkContentType,
                sizeBytes: parsedSize,
                createdAt: created,
                updatedAt: updated,
                userId: ownerUID
            )
        }
    }
}

extension CloudArtworkItem {
    var remoteID: String { reservationId }
}

// MARK: - Filename Sanitization Helper

enum CloudArtworkNamePolicy {
    nonisolated static func safeArtworkFileName(_ rawTitle: String) -> String {
        let strippedExt = stripSaierExtension(rawTitle)
        let mappedScalars = strippedExt.unicodeScalars.map { scalar -> UnicodeScalar in
            if scalar == "/" || scalar == "\\" || scalar.value < 0x20 || scalar.value == 0x7F {
                return "_"
            }
            return scalar
        }
        var stem = String(String.UnicodeScalarView(mappedScalars))
            .trimmingCharacters(in: CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: ".")))
        if stem.isEmpty {
            stem = "Untitled"
        }
        let maxStemCount = 120 - ".saier".count
        if stem.count > maxStemCount {
            stem = String(stem.prefix(maxStemCount))
                .trimmingCharacters(in: .whitespacesAndNewlines)
            if stem.isEmpty {
                stem = "Untitled"
            }
        }
        return "\(stem).saier"
    }

    nonisolated static func displayName(_ fileName: String) -> String {
        let stripped = stripSaierExtension(fileName)
        return stripped.isEmpty ? "Artwork" : stripped
    }

    nonisolated private static func stripSaierExtension(_ raw: String) -> String {
        var trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        while trimmed.lowercased().hasSuffix(".saier") {
            trimmed = String(trimmed.dropLast(".saier".count))
                .trimmingCharacters(in: .whitespacesAndNewlines)
        }
        return trimmed
    }
}
