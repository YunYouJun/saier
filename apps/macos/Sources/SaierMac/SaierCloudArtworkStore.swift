import Foundation
import Observation
import YunleAuth
import YunleAuthBrowser

enum SaierCloudArtworkFailure: Equatable, Sendable {
    case build
    case platformSignInRequired
    case storageNotConnected
    case accountMismatch
    case reauthRequired
    case membershipRequired
    case providerNotConfigured
    case pausedForAccountSwitch
    case quotaExceeded
    case tooLarge
    case network
    case storageUnavailable
    case invalidProject
    case downloadFailed
    case renameFailed
    case deleteFailed
    case signOutFailed
    case cancelled
}

enum SaierCloudTransferPhase: Equatable, Sendable {
    case idle
    case connecting
    case exchanging
    case loading
    case uploading
    case finalizing
    case downloading
    case renaming
    case deleting
    case disconnecting

    var isBusy: Bool {
        self != .idle
    }
}

enum SaierCloudDownloadError: Error, Sendable {
    case failed(SaierCloudArtworkFailure)
}

@MainActor @Observable
final class SaierCloudArtworkStore {
    nonisolated static let storageConfiguration = YunleStorageClient.makeAuthConfig(
        clientID: SaierAccountStore.configuration.clientID,
        redirectURL: URL(string: "https://saier.yunle.fun/auth/macos/callback")!,
        storageNamespace: "saier.production.macos.storage",
        useDataProtectionKeychain: true
    )

    nonisolated static let storageEndpoint = YunleStorageClient.defaultEndpoint
    nonisolated static let appId = YunlefunCOSArtworkProvider.appId
    nonisolated static let artworkKind = YunlefunCOSArtworkProvider.artworkKind
    nonisolated static let artworkContentType = YunlefunCOSArtworkProvider.artworkContentType
    nonisolated static let acceptedDownloadContentTypes = YunlefunCOSArtworkProvider.acceptedDownloadContentTypes
    nonisolated static let fallbackSingleFileLimitBytes = YunlefunCOSArtworkProvider.fallbackSingleFileLimitBytes
    nonisolated static let maxSingleFileBytes = YunlefunCOSArtworkProvider.fallbackSingleFileLimitBytes
    nonisolated static let googleDriveFallbackMaxBytes: Int64 = 2 * 1024 * 1024 * 1024
    nonisolated static let sqliteMagic = Data("SQLite format 3\0".utf8)

    private struct ProviderRuntimeState {
        var isConnected = false
        var needsReauth = false
        var files: [CloudArtworkItem] = []
        var quotaSummary: CloudArtworkQuotaSummary?
    }

    private let backends: [CloudArtworkProviderID: any CloudArtworkProviderBackend]
    private let providerOrder: [CloudArtworkProviderID]
    private let expectedSubjectBox: YunleExpectedSubjectBox
    private let defaults: UserDefaults
    private let canAuthenticate: Bool
    private let now: @Sendable () -> Date
    private let pendingDisconnectKey = "saier.storage.pendingLocalSignOut"

    private var sessionVersions: [CloudArtworkProviderID: UInt64] = [
        .yunlefunStorage: 0,
        .googleDrive: 0,
    ]
    private var providerStates: [CloudArtworkProviderID: ProviderRuntimeState] = [
        .yunlefunStorage: ProviderRuntimeState(),
        .googleDrive: ProviderRuntimeState(),
    ]

    private(set) var authContext = SaierPlatformAuthContext(status: .guest, uid: nil, sessionID: nil, generation: 0)
    private(set) var membershipEligibility: SaierMembershipEligibility = .checking
    private var activeOperationID: UUID?
    private var connectTask: Task<CloudProviderConnectionState, Error>?
    private var activeConnectProviderID: CloudArtworkProviderID?
    private var activeTransferCancel: (@MainActor () -> Void)?
    private var activeTransferProviderID: CloudArtworkProviderID?
    private var reconcileTask: Task<Void, Never>?
    private var membershipSyncTask: Task<Void, Never>?

    private(set) var selectedProviderID: CloudArtworkProviderID = .yunlefunStorage
    private(set) var isPausedForAccountSwitch: Bool = false
    private(set) var phase: SaierCloudTransferPhase = .idle
    private(set) var uploadProgress: Double = 0
    private(set) var downloadProgress: Double = 0
    private(set) var failure: SaierCloudArtworkFailure? = nil

    var membershipIsActive: Bool {
        membershipEligibility.isActive(at: now())
    }

    private var expectedPlatformUID: String? {
        authContext.authenticatedUID
    }

    private var platformGeneration: UInt64 {
        authContext.generation
    }

    var providers: [CloudArtworkProviderDescriptor] {
        providerOrder.compactMap { backends[$0]?.descriptor }
    }

    var selectedProvider: CloudArtworkProviderDescriptor {
        backend(for: selectedProviderID).descriptor
    }

    var isConnected: Bool {
        providerStates[selectedProviderID]?.isConnected ?? false
    }

    var needsReauth: Bool {
        providerStates[selectedProviderID]?.needsReauth ?? false
    }

    var files: [CloudArtworkItem] {
        providerStates[selectedProviderID]?.files ?? []
    }

    var quotaSummary: CloudArtworkQuotaSummary? {
        providerStates[selectedProviderID]?.quotaSummary
    }

    var quota: YunleStorageQuota? {
        providerStates[.yunlefunStorage]?.quotaSummary?.yunleQuota
    }

    var effectiveMaxBytes: Int64 {
        if let serverLimit = quotaSummary?.singleFileLimitBytes, serverLimit > 0 {
            return serverLimit
        }
        switch selectedProviderID {
        case .yunlefunStorage:
            return Self.fallbackSingleFileLimitBytes
        case .googleDrive:
            return Self.googleDriveFallbackMaxBytes
        }
    }

    convenience init() {
        let task = SecTaskCreateFromSelf(nil)
        let domains = task.flatMap {
            SecTaskCopyValueForEntitlement($0, "com.apple.developer.associated-domains" as CFString, nil) as? [String]
        }
        let storageClient = YunleStorageClient.makeProductionClient(
            clientID: Self.storageConfiguration.clientID,
            redirectURL: URL(string: Self.storageConfiguration.redirect.uriString)!,
            storageNamespace: Self.storageConfiguration.storageNamespace,
            endpoint: Self.storageEndpoint,
            useDataProtectionKeychain: Self.storageConfiguration.useDataProtectionKeychain
        )
        self.init(
            backends: [
                .yunlefunStorage: YunlefunCOSArtworkProvider(storageClient: storageClient),
                .googleDrive: GoogleDriveArtworkProvider(),
            ],
            providerOrder: [.yunlefunStorage, .googleDrive],
            expectedSubjectBox: storageClient.expectedSubjectBox,
            defaults: .standard,
            canAuthenticate: domains?.contains("webcredentials:saier.yunle.fun") == true
        )
    }

    convenience init(
        client: YunleAuthClient,
        gateway: any YunleStorageGatewayTransport,
        presigned: any YunlePresignedTransferTransport,
        defaults: UserDefaults,
        canAuthenticate: Bool,
        expectedSubjectBox: YunleExpectedSubjectBox,
        googleDriveBackend: any CloudArtworkProviderBackend = GoogleDriveArtworkProvider(),
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        let storageClient = YunleStorageClient(
            authClient: client,
            gateway: gateway,
            presigned: presigned,
            expectedSubjectBox: expectedSubjectBox
        )
        self.init(
            backends: [
                .yunlefunStorage: YunlefunCOSArtworkProvider(storageClient: storageClient),
                .googleDrive: googleDriveBackend,
            ],
            providerOrder: [.yunlefunStorage, .googleDrive],
            expectedSubjectBox: expectedSubjectBox,
            defaults: defaults,
            canAuthenticate: canAuthenticate,
            now: now
        )
    }

    convenience init(
        cosBackend: YunlefunCOSArtworkProvider,
        googleDriveBackend: any CloudArtworkProviderBackend = GoogleDriveArtworkProvider(),
        defaults: UserDefaults,
        canAuthenticate: Bool,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.init(
            backends: [
                .yunlefunStorage: cosBackend,
                .googleDrive: googleDriveBackend,
            ],
            providerOrder: [.yunlefunStorage, .googleDrive],
            expectedSubjectBox: cosBackend.storageClient.expectedSubjectBox,
            defaults: defaults,
            canAuthenticate: canAuthenticate,
            now: now
        )
    }

    init(
        backends: [CloudArtworkProviderID: any CloudArtworkProviderBackend],
        providerOrder: [CloudArtworkProviderID] = [.yunlefunStorage, .googleDrive],
        expectedSubjectBox: YunleExpectedSubjectBox = YunleExpectedSubjectBox(),
        defaults: UserDefaults,
        canAuthenticate: Bool,
        now: @escaping @Sendable () -> Date = { Date() }
    ) {
        self.backends = backends
        self.providerOrder = providerOrder
        self.expectedSubjectBox = expectedSubjectBox
        self.defaults = defaults
        self.canAuthenticate = canAuthenticate
        self.now = now
        if !canAuthenticate {
            self.failure = .build
        }
    }

    nonisolated static func makeSubjectValidator(
        gateway: any YunleStorageGatewayTransport,
        expectedSubject: YunleExpectedSubjectBox
    ) -> SubjectValidator {
        YunleStorageClient.makeSubjectValidator(gateway: gateway, expectedSubject: expectedSubject)
    }

    // MARK: - Provider Selection & Availability

    func isProviderConnected(_ id: CloudArtworkProviderID) -> Bool {
        providerStates[id]?.isConnected ?? false
    }

    func providerNeedsReauth(_ id: CloudArtworkProviderID) -> Bool {
        providerStates[id]?.needsReauth ?? false
    }

    func providerQuotaSummary(_ id: CloudArtworkProviderID) -> CloudArtworkQuotaSummary? {
        providerStates[id]?.quotaSummary
    }

    func availability(for id: CloudArtworkProviderID) -> CloudProviderAvailability {
        backend(for: id).availability(
            canAuthenticate: canAuthenticate,
            authContext: authContext,
            membership: membershipEligibility,
            now: now()
        )
    }

    func selectProvider(_ id: CloudArtworkProviderID) {
        guard selectedProviderID != id, !phase.isBusy else { return }
        selectedProviderID = id
        clearFailure()
    }

    // MARK: - Platform Account & Membership Lifecycle

    func handleAccountChange(platformUID: String?, sessionGeneration: UInt64) {
        let normalizedUID = platformUID?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveUID = (normalizedUID?.isEmpty == false) ? normalizedUID : nil
        let legacyContext = SaierPlatformAuthContext(
            status: effectiveUID == nil ? .guest : .authenticated,
            uid: effectiveUID,
            sessionID: effectiveUID.map { "legacy-\($0)" },
            generation: sessionGeneration
        )
        handleAuthContextChange(legacyContext)
    }

    func handleAuthContextChange(_ context: SaierPlatformAuthContext) {
        let normalizedUID = context.uid?.trimmingCharacters(in: .whitespacesAndNewlines)
        let effectiveUID = (normalizedUID?.isEmpty == false) ? normalizedUID : nil
        let nextContext = SaierPlatformAuthContext(
            status: context.status,
            uid: effectiveUID,
            sessionID: context.sessionID,
            generation: context.generation
        )
        let previous = authContext
        authContext = nextContext
        expectedSubjectBox.set(nextContext.authenticatedUID)
        isPausedForAccountSwitch = false

        let shouldInvalidate = (previous.uid != nextContext.uid)
            || (previous.status != nextContext.status)
            || (nextContext.status != .authenticated)
        if shouldInvalidate {
            cancelPendingActivities()
            clearAllInMemoryStates()
            for id in providerOrder {
                bumpSessionVersion(for: id)
            }
        }

        let targetVersions = Dictionary(uniqueKeysWithValues: providerOrder.map { ($0, version(for: $0)) })
        reconcileTask?.cancel()
        reconcileTask = Task { [weak self] in
            await self?.reconcileAllProviders(
                context: nextContext,
                targetVersions: targetVersions
            )
        }
    }

    func handleMembershipChange(isActive: Bool) {
        let snapshot = SaierMembershipSnapshot(status: isActive ? .active : .none)
        handleMembershipSnapshot(snapshot)
    }

    func handleMembershipSnapshot(_ snapshot: SaierMembershipSnapshot) {
        let currentTime = now()
        let nextEligibility = snapshot.eligibility(at: currentTime)
        membershipEligibility = nextEligibility

        let contextSnapshot = authContext
        let targetVersions = Dictionary(
            uniqueKeysWithValues: providerOrder
                .filter { backend(for: $0).descriptor.requiresActiveMembership }
                .map { ($0, version(for: $0)) }
        )

        let prevTask = membershipSyncTask
        membershipSyncTask = Task { [weak self] in
            _ = await prevTask?.value
            guard let self else { return }
            let evalTime = self.now()
            for id in self.providerOrder where self.backend(for: id).descriptor.requiresActiveMembership {
                guard let targetVer = targetVersions[id] else { continue }
                let state = await self.backend(for: id).applyAuthContext(
                    contextSnapshot,
                    membership: nextEligibility,
                    now: evalTime
                )
                guard !Task.isCancelled, self.version(for: id) == targetVer else { continue }
                self.applyConnectionState(state, for: id)
            }
        }

        if !nextEligibility.isActive(at: currentTime) {
            for id in providerOrder where backend(for: id).descriptor.requiresActiveMembership {
                if activeTransferProviderID == id {
                    activeTransferCancel?()
                    activeTransferCancel = nil
                    activeTransferProviderID = nil
                }
                if activeConnectProviderID == id {
                    connectTask?.cancel()
                    connectTask = nil
                    activeConnectProviderID = nil
                }
                if activeOperationID != nil && (activeTransferProviderID == nil && activeConnectProviderID == nil && selectedProviderID == id) {
                    activeOperationID = nil
                    if phase.isBusy {
                        phase = .idle
                    }
                }
                bumpSessionVersion(for: id)
                clearInMemoryState(for: id)
            }
            if nextEligibility.isConfirmedInactive(at: currentTime),
               backend(for: selectedProviderID).descriptor.requiresActiveMembership,
               failure == nil
            {
                failure = .membershipRequired
            }
        } else if failure == .membershipRequired {
            clearFailure()
        }
    }

    func pauseForAccountSwitch() {
        isPausedForAccountSwitch = true
        cancelPendingActivities()
    }

    func resumeAfterCancelledAccountSwitch() {
        isPausedForAccountSwitch = false
        if failure == .pausedForAccountSwitch {
            clearFailure()
        }
    }

    func awaitReconcileForTests() async {
        await reconcileTask?.value
        await membershipSyncTask?.value
    }

    private func reconcileAllProviders(
        context: SaierPlatformAuthContext,
        targetVersions: [CloudArtworkProviderID: UInt64]
    ) async {
        await membershipSyncTask?.value
        guard canAuthenticate else { return }

        let evalTime = now()
        for id in providerOrder {
            let targetVer = targetVersions[id] ?? 0
            if id == .yunlefunStorage && defaults.bool(forKey: pendingDisconnectKey) {
                await performLocalDisconnect(for: .yunlefunStorage, clearFailure: context.status == .guest)
                guard !Task.isCancelled, version(for: .yunlefunStorage) == targetVer else { return }
                if defaults.bool(forKey: pendingDisconnectKey) {
                    continue
                }
            }

            let state = await backend(for: id).applyAuthContext(
                context,
                membership: membershipEligibility,
                now: evalTime
            )
            guard !Task.isCancelled, version(for: id) == targetVer else { return }
            applyConnectionState(state, for: id)
        }
    }

    private func applyConnectionState(_ state: CloudProviderConnectionState, for id: CloudArtworkProviderID) {
        var runtime = providerStates[id] ?? ProviderRuntimeState()
        switch state {
        case .connected:
            runtime.isConnected = true
            runtime.needsReauth = false
        case .disconnected(let needsReauth, let hadStorageFailure):
            runtime.isConnected = false
            runtime.needsReauth = needsReauth
            if hadStorageFailure && selectedProviderID == id {
                failure = .storageUnavailable
            }
        }
        providerStates[id] = runtime
    }

    // MARK: - Connection & Disconnection

    func connectStorage() async {
        await connectStorage(using: nil)
    }

    func connectStorage(
        using authenticate: (@MainActor @Sendable (PendingSignInRequest) async throws -> URL)?
    ) async {
        let providerID = selectedProviderID
        guard ensureProviderAvailableForAction(providerID) else { return }
        if providerID == .yunlefunStorage && defaults.bool(forKey: pendingDisconnectKey) {
            return
        }
        guard let opID = beginOperation(.connecting) else { return }
        defer { endOperation(opID) }

        await membershipSyncTask?.value
        guard ensureProviderAvailableForAction(providerID) else { return }

        let targetUID = expectedPlatformUID
        let startPlatformGen = platformGeneration
        let eligibility = membershipEligibility
        let evalTime = now()
        let backend = backend(for: providerID)

        activeConnectProviderID = providerID
        failure = nil

        do {
            let task = Task<CloudProviderConnectionState, Error> {
                try Task.checkCancellation()
                return try await backend.connect(
                    expectedPlatformUID: targetUID,
                    membership: eligibility,
                    now: evalTime,
                    authenticate: authenticate
                )
            }
            connectTask = task
            let connState = try await withTaskCancellationHandler {
                try await task.value
            } onCancel: {
                Task { await backend.cancelConnect() }
                task.cancel()
            }

            guard platformGeneration == startPlatformGen,
                  expectedPlatformUID == targetUID,
                  authContext.status == .authenticated,
                  !isPausedForAccountSwitch
            else {
                throw YunleStorageError.cancelled
            }

            bumpSessionVersion(for: providerID)
            applyConnectionState(connState, for: providerID)
            endOperation(opID)
            if isProviderConnected(providerID), selectedProviderID == providerID {
                _ = await refreshFiles()
            }
        } catch {
            await backend.cancelConnect()
            guard platformGeneration == startPlatformGen else { return }
            failure = Self.mapConnectError(error)
        }
    }

    func cancelConnectStorage() {
        guard phase == .connecting else { return }
        let providerID = activeConnectProviderID ?? selectedProviderID
        let backend = backend(for: providerID)
        connectTask?.cancel()
        Task { await backend.cancelConnect() }
    }

    func disconnectStorage() async {
        cancelPendingActivities()
        for id in providerOrder {
            bumpSessionVersion(for: id)
        }
        await performLocalDisconnect(for: .yunlefunStorage, clearFailure: true)
        for id in providerOrder where id != .yunlefunStorage {
            _ = await backend(for: id).disconnect()
            clearInMemoryState(for: id)
        }
    }

    func disconnectProvider(_ providerID: CloudArtworkProviderID) async {
        if activeTransferProviderID == providerID {
            cancelActiveTransfer()
        }
        bumpSessionVersion(for: providerID)
        await performLocalDisconnect(for: providerID, clearFailure: true)
    }

    private func performLocalDisconnect(for providerID: CloudArtworkProviderID, clearFailure clearErr: Bool) async {
        let prevPhase = phase
        phase = .disconnecting
        defer {
            phase = prevPhase == .disconnecting ? .idle : (phase == .disconnecting ? .idle : prevPhase)
        }

        if providerID == .yunlefunStorage {
            defaults.set(true, forKey: pendingDisconnectKey)
        }
        clearInMemoryState(for: providerID)

        let cleared = await backend(for: providerID).disconnect()
        guard cleared else {
            failure = .signOutFailed
            return
        }

        if providerID == .yunlefunStorage {
            defaults.removeObject(forKey: pendingDisconnectKey)
        }
        if clearErr {
            failure = canAuthenticate ? nil : .build
        }
    }

    // MARK: - File CRUD

    @discardableResult
    func refreshFiles() async -> Bool {
        let providerID = selectedProviderID
        guard canUseSelectedProvider(providerID) else { return false }
        guard let opID = beginOperation(.loading) else { return false }
        defer { endOperation(opID) }

        await membershipSyncTask?.value
        guard canUseSelectedProvider(providerID) else { return false }

        let startVersion = version(for: providerID)
        let targetUID = expectedPlatformUID
        let backend = backend(for: providerID)
        failure = nil

        do {
            let result = try await backend.listArtworksAndQuota(expectedPlatformUID: targetUID)
            guard version(for: providerID) == startVersion,
                  !isPausedForAccountSwitch,
                  !requiresMembershipBlock(providerID)
            else {
                return false
            }

            var runtime = providerStates[providerID] ?? ProviderRuntimeState()
            runtime.quotaSummary = result.quota
            runtime.files = result.files.sorted { $0.updatedAt > $1.updatedAt }
            providerStates[providerID] = runtime
            return true
        } catch {
            guard version(for: providerID) == startVersion else { return false }
            await applyOperationError(error, for: providerID, fallback: .storageUnavailable)
            return false
        }
    }

    @discardableResult
    func uploadArtwork(from snapshot: CloudSnapshotExportDTO, displayName: String) async -> Bool {
        let providerID = selectedProviderID
        guard canUseSelectedProvider(providerID) else { return false }
        guard let opID = beginOperation(.uploading) else { return false }
        defer { endOperation(opID) }

        await membershipSyncTask?.value
        guard canUseSelectedProvider(providerID) else { return false }
        guard snapshot.ok, !snapshot.stagingPath.isEmpty, snapshot.sizeBytes > 0 else {
            failure = .invalidProject
            return false
        }

        let sizeBytes = Int64(snapshot.sizeBytes)
        let startVersion = version(for: providerID)
        let targetUID = expectedPlatformUID
        let fileName = Self.safeArtworkFileName(displayName)
        let sourceURL = URL(fileURLWithPath: snapshot.stagingPath)
        let backend = backend(for: providerID)

        uploadProgress = 0
        failure = nil

        do {
            if providerQuotaSummary(providerID) == nil,
               backend.descriptor.usesUniversalYunlefunQuota,
               sizeBytes > Self.fallbackSingleFileLimitBytes
            {
                let refreshed = try await backend.listArtworksAndQuota(expectedPlatformUID: targetUID)
                guard version(for: providerID) == startVersion,
                      !isPausedForAccountSwitch,
                      !requiresMembershipBlock(providerID)
                else {
                    return false
                }
                var runtime = providerStates[providerID] ?? ProviderRuntimeState()
                runtime.quotaSummary = refreshed.quota
                runtime.files = refreshed.files.sorted { $0.updatedAt > $1.updatedAt }
                providerStates[providerID] = runtime
            }

            if sizeBytes > effectiveMaxBytes {
                failure = .tooLarge
                return false
            }
            if let quota = providerQuotaSummary(providerID),
               quota.quotaBytes > 0,
               sizeBytes > quota.availableBytes
            {
                failure = .quotaExceeded
                return false
            }

            let onUploadProgress: @Sendable (Double) -> Void = { [weak self] progress in
                Task { @MainActor [weak self] in
                    guard let self, self.version(for: providerID) == startVersion else { return }
                    self.uploadProgress = progress
                }
            }
            let uploadTask = Task {
                try await backend.uploadArtwork(
                    from: sourceURL,
                    fileName: fileName,
                    contentType: Self.artworkContentType,
                    sizeBytes: sizeBytes,
                    expectedPlatformUID: targetUID,
                    onProgress: onUploadProgress
                )
            }
            activeTransferProviderID = providerID
            activeTransferCancel = { uploadTask.cancel() }

            let (item, updatedQuota) = try await withTaskCancellationHandler {
                try await uploadTask.value
            } onCancel: {
                uploadTask.cancel()
            }

            guard version(for: providerID) == startVersion,
                  !isPausedForAccountSwitch,
                  !requiresMembershipBlock(providerID)
            else {
                return false
            }

            var runtime = providerStates[providerID] ?? ProviderRuntimeState()
            if let updatedQuota {
                runtime.quotaSummary = updatedQuota
            }
            runtime.files = ([item] + runtime.files.filter { $0.id != item.id })
                .sorted { $0.updatedAt > $1.updatedAt }
            providerStates[providerID] = runtime
            uploadProgress = 1.0
            return true
        } catch {
            guard version(for: providerID) == startVersion else { return false }
            await applyOperationError(error, for: providerID, fallback: .storageUnavailable)
            return false
        }
    }

    func downloadArtwork(_ item: CloudArtworkItem) async throws -> URL {
        let providerID = item.providerID
        guard providerID == selectedProviderID else {
            failure = .downloadFailed
            throw SaierCloudDownloadError.failed(.downloadFailed)
        }
        guard canUseSelectedProvider(providerID) else {
            throw SaierCloudDownloadError.failed(failure ?? .storageNotConnected)
        }
        guard let opID = beginOperation(.downloading) else {
            throw SaierCloudDownloadError.failed(.cancelled)
        }
        defer { endOperation(opID) }

        await membershipSyncTask?.value
        guard canUseSelectedProvider(providerID) else {
            throw SaierCloudDownloadError.failed(failure ?? .storageNotConnected)
        }
        guard item.appId == Self.appId,
              item.kind == Self.artworkKind,
              item.userId == expectedPlatformUID,
              item.sizeBytes > 0,
              item.sizeBytes <= effectiveMaxBytes
        else {
            failure = .downloadFailed
            throw SaierCloudDownloadError.failed(.downloadFailed)
        }

        let startVersion = version(for: providerID)
        let targetUID = expectedPlatformUID
        let maxAllowed = effectiveMaxBytes
        let backend = backend(for: providerID)

        downloadProgress = 0
        failure = nil

        let tempDir = try Self.makePrivateTempDir()
        var transferredFile = false
        defer {
            if !transferredFile {
                try? FileManager.default.removeItem(at: tempDir)
            }
        }

        let destURL = tempDir.appendingPathComponent("artwork.saier", isDirectory: false)
        do {
            let onDownloadProgress: @Sendable (Double) -> Void = { [weak self] progress in
                Task { @MainActor [weak self] in
                    guard let self, self.version(for: providerID) == startVersion else { return }
                    self.downloadProgress = progress
                }
            }
            let dlTask = Task {
                try await backend.downloadArtwork(
                    item,
                    to: destURL,
                    maxBytes: maxAllowed,
                    expectedPlatformUID: targetUID,
                    onProgress: onDownloadProgress
                )
            }
            activeTransferProviderID = providerID
            activeTransferCancel = { dlTask.cancel() }

            let (receivedBytes, updatedQuota) = try await withTaskCancellationHandler {
                try await dlTask.value
            } onCancel: {
                dlTask.cancel()
            }

            guard version(for: providerID) == startVersion,
                  !isPausedForAccountSwitch,
                  !requiresMembershipBlock(providerID)
            else {
                throw CancellationError()
            }

            if let updatedQuota {
                var runtime = providerStates[providerID] ?? ProviderRuntimeState()
                runtime.quotaSummary = updatedQuota
                providerStates[providerID] = runtime
            }

            guard receivedBytes > 0, Self.hasValidSQLiteHeader(at: destURL) else {
                failure = .invalidProject
                throw SaierCloudDownloadError.failed(.invalidProject)
            }

            downloadProgress = 1.0
            transferredFile = true
            return destURL
        } catch let err as SaierCloudDownloadError {
            throw err
        } catch is CancellationError {
            if version(for: providerID) == startVersion {
                failure = .cancelled
            }
            throw SaierCloudDownloadError.failed(.cancelled)
        } catch {
            if version(for: providerID) == startVersion {
                let fallback: SaierCloudArtworkFailure = (error as? YunleStorageError == .invalidResponse) ? .invalidProject : .downloadFailed
                await applyOperationError(error, for: providerID, fallback: fallback)
            }
            throw SaierCloudDownloadError.failed(failure ?? .downloadFailed)
        }
    }

    @discardableResult
    func renameArtwork(_ item: CloudArtworkItem, newName: String) async -> Bool {
        let providerID = item.providerID
        guard providerID == selectedProviderID, canUseSelectedProvider(providerID) else { return false }
        guard let opID = beginOperation(.renaming) else { return false }
        defer { endOperation(opID) }

        await membershipSyncTask?.value
        guard canUseSelectedProvider(providerID) else { return false }
        guard item.userId == expectedPlatformUID else {
            failure = .renameFailed
            return false
        }

        let startVersion = version(for: providerID)
        let targetUID = expectedPlatformUID
        let fileName = Self.safeArtworkFileName(newName)
        let backend = backend(for: providerID)
        failure = nil

        do {
            let (updatedItem, updatedQuota) = try await backend.renameArtwork(
                item,
                newFileName: fileName,
                expectedPlatformUID: targetUID
            )
            guard version(for: providerID) == startVersion,
                  !isPausedForAccountSwitch,
                  !requiresMembershipBlock(providerID)
            else {
                return false
            }

            var runtime = providerStates[providerID] ?? ProviderRuntimeState()
            if let updatedQuota {
                runtime.quotaSummary = updatedQuota
            }
            runtime.files = runtime.files
                .map { $0.id == updatedItem.id ? updatedItem : $0 }
                .sorted { $0.updatedAt > $1.updatedAt }
            providerStates[providerID] = runtime
            return true
        } catch {
            guard version(for: providerID) == startVersion else { return false }
            await applyOperationError(error, for: providerID, fallback: .renameFailed)
            return false
        }
    }

    @discardableResult
    func deleteArtwork(_ item: CloudArtworkItem) async -> Bool {
        let providerID = item.providerID
        guard providerID == selectedProviderID, canUseSelectedProvider(providerID) else { return false }
        guard let opID = beginOperation(.deleting) else { return false }
        defer { endOperation(opID) }

        await membershipSyncTask?.value
        guard canUseSelectedProvider(providerID) else { return false }
        guard item.userId == expectedPlatformUID else {
            failure = .deleteFailed
            return false
        }

        let startVersion = version(for: providerID)
        let targetUID = expectedPlatformUID
        let backend = backend(for: providerID)
        failure = nil
        do {
            let updatedQuota = try await backend.deleteArtwork(item, expectedPlatformUID: targetUID)
            guard version(for: providerID) == startVersion,
                  !isPausedForAccountSwitch,
                  !requiresMembershipBlock(providerID)
            else {
                return false
            }

            var runtime = providerStates[providerID] ?? ProviderRuntimeState()
            if let updatedQuota {
                runtime.quotaSummary = updatedQuota
            }
            runtime.files.removeAll { $0.id == item.id }
            providerStates[providerID] = runtime
            return true
        } catch {
            guard version(for: providerID) == startVersion else { return false }
            await applyOperationError(error, for: providerID, fallback: .deleteFailed)
            return false
        }
    }

    func cancelActiveTransfer() {
        activeTransferCancel?()
        activeTransferCancel = nil
        activeTransferProviderID = nil
    }

    func clearFailure() {
        failure = canAuthenticate ? nil : .build
    }

    // MARK: - Internal Helpers

    private func beginOperation(_ nextPhase: SaierCloudTransferPhase) -> UUID? {
        guard activeOperationID == nil, !phase.isBusy else { return nil }
        let id = UUID()
        activeOperationID = id
        phase = nextPhase
        return id
    }

    private func endOperation(_ id: UUID) {
        guard activeOperationID == id else { return }
        activeOperationID = nil
        connectTask = nil
        activeConnectProviderID = nil
        activeTransferCancel = nil
        activeTransferProviderID = nil
        if phase.isBusy {
            phase = .idle
        }
    }

    private func backend(for id: CloudArtworkProviderID) -> any CloudArtworkProviderBackend {
        backends[id]!
    }

    private func version(for id: CloudArtworkProviderID) -> UInt64 {
        sessionVersions[id] ?? 0
    }

    private func bumpSessionVersion(for id: CloudArtworkProviderID) {
        sessionVersions[id] = (sessionVersions[id] ?? 0) &+ 1
    }

    private func requiresMembershipBlock(_ id: CloudArtworkProviderID) -> Bool {
        backend(for: id).descriptor.requiresActiveMembership && !membershipEligibility.isActive(at: now())
    }

    private func ensureProviderAvailableForAction(_ id: CloudArtworkProviderID) -> Bool {
        switch availability(for: id) {
        case .available:
            return !isPausedForAccountSwitch || {
                failure = .pausedForAccountSwitch
                return false
            }()
        case .requiresBuildEntitlement:
            failure = .build
            return false
        case .requiresPlatformSignIn:
            failure = .platformSignInRequired
            return false
        case .membershipChecking:
            return false
        case .membershipUnavailable:
            failure = .storageUnavailable
            return false
        case .requiresActiveMembership:
            failure = .membershipRequired
            return false
        case .notConfigured:
            failure = .providerNotConfigured
            return false
        }
    }

    private func canUseSelectedProvider(_ id: CloudArtworkProviderID) -> Bool {
        guard ensureProviderAvailableForAction(id) else { return false }
        let runtime = providerStates[id] ?? ProviderRuntimeState()
        guard runtime.isConnected else {
            failure = runtime.needsReauth ? .reauthRequired : .storageNotConnected
            return false
        }
        return true
    }

    private func cancelPendingActivities() {
        connectTask?.cancel()
        connectTask = nil
        activeConnectProviderID = nil
        activeTransferCancel?()
        activeTransferCancel = nil
        activeTransferProviderID = nil
        activeOperationID = nil
        if phase.isBusy {
            phase = .idle
        }
    }

    private func clearAllInMemoryStates() {
        for id in providerOrder {
            providerStates[id] = ProviderRuntimeState()
        }
        uploadProgress = 0
        downloadProgress = 0
    }

    private func clearInMemoryState(for id: CloudArtworkProviderID) {
        providerStates[id] = ProviderRuntimeState()
        if selectedProviderID == id {
            uploadProgress = 0
            downloadProgress = 0
        }
    }

    private func applyOperationError(
        _ error: Error,
        for id: CloudArtworkProviderID,
        fallback: SaierCloudArtworkFailure
    ) async {
        let resolved = Self.mapStorageError(error, fallback: fallback)
        if resolved == .reauthRequired {
            var runtime = providerStates[id] ?? ProviderRuntimeState()
            runtime.isConnected = false
            runtime.needsReauth = true
            providerStates[id] = runtime
        }
        failure = resolved
    }

    private static func mapConnectError(_ error: Error) -> SaierCloudArtworkFailure? {
        if let storageErr = error as? YunleStorageError {
            switch storageErr {
            case .cancelled:
                return nil
            case .accountMismatch:
                return .accountMismatch
            case .reauthRequired:
                return .reauthRequired
            case .membershipRequired:
                return .membershipRequired
            case .providerNotConfigured:
                return .providerNotConfigured
            case .network:
                return .network
            case .storageUnavailable:
                return .storageUnavailable
            default:
                return .reauthRequired
            }
        }
        switch error {
        case is CancellationError, YunleAuthError.cancelled:
            return nil
        case YunleAuthError.providerError(code: "access_denied", description: _):
            return nil
        case YunleAuthError.subjectMismatch, YunleAuthError.inactiveAccount:
            return .accountMismatch
        case YunleAuthError.reauthRequired:
            return .reauthRequired
        case is URLError, YunleAuthError.timeout:
            return .network
        case YunleAuthError.storageUnavailable, YunleAuthError.storageCorrupted:
            return .storageUnavailable
        default:
            return .reauthRequired
        }
    }

    private static func mapStorageError(
        _ error: Error,
        fallback: SaierCloudArtworkFailure
    ) -> SaierCloudArtworkFailure {
        if error is CancellationError {
            return .cancelled
        }
        if let storageErr = error as? YunleStorageError {
            switch storageErr {
            case .cancelled:
                return .cancelled
            case .tooLarge:
                return .tooLarge
            case .quotaExceeded:
                return .quotaExceeded
            case .reauthRequired:
                return .reauthRequired
            case .accountMismatch:
                return .accountMismatch
            case .membershipRequired:
                return .membershipRequired
            case .providerNotConfigured:
                return .providerNotConfigured
            case .network:
                return .network
            case .storageUnavailable:
                return .storageUnavailable
            case .signOutFailed:
                return .signOutFailed
            case .notConnected:
                return .storageNotConnected
            case .invalidURL, .forbiddenHeader:
                return .storageUnavailable
            case .invalidResponse:
                return fallback
            case .httpFailure(let status, let msg):
                if msg.contains("quota") || msg.contains("配额") || status == 507 {
                    return .quotaExceeded
                }
                if msg.contains("too_large") || msg.contains("too large") || status == 413 {
                    return .tooLarge
                }
                if status == 429 || status >= 500 {
                    return .storageUnavailable
                }
                return fallback
            }
        }
        if let authError = error as? YunleAuthError {
            return mapConnectError(authError) ?? fallback
        }
        if let urlError = error as? URLError {
            return urlError.code == .cancelled ? .cancelled : .network
        }
        return fallback
    }

    nonisolated static func validatePresignedURL(_ url: URL) -> Bool {
        YunleStorageClient.validatePresignedURL(url)
    }

    nonisolated static func hasValidSQLiteHeader(at fileURL: URL) -> Bool {
        guard let handle = try? FileHandle(forReadingFrom: fileURL) else { return false }
        defer { try? handle.close() }
        guard let prefix = try? handle.read(upToCount: sqliteMagic.count),
              prefix.count == sqliteMagic.count
        else {
            return false
        }
        return prefix == sqliteMagic
    }

    nonisolated static func safeArtworkFileName(_ rawTitle: String) -> String {
        CloudArtworkNamePolicy.safeArtworkFileName(rawTitle)
    }

    nonisolated static func displayArtworkName(_ fileName: String) -> String {
        CloudArtworkNamePolicy.displayName(fileName)
    }

    private static func makePrivateTempDir() throws -> URL {
        let dir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-cloud-dl-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(
            at: dir,
            withIntermediateDirectories: true,
            attributes: [.posixPermissions: 0o700]
        )
        return dir
    }
}
