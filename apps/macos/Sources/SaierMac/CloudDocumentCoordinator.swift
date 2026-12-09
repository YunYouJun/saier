import Foundation

/// Classification of a file URL for iCloud / cloud-drive safe coordination.
enum CloudItemState: Equatable, Sendable {
    /// Regular local file not backed by a File Provider / iCloud ubiquitous item.
    case local(URL)
    /// Ubiquitous iCloud item whose contents are currently materialized locally.
    case ubiquitousLocal(URL)
    /// Modern dataless APFS / File Provider placeholder (logical path exists, `.notDownloaded`).
    case evictedDataless(URL)
    /// Legacy Finder / iCloud stub (`.<filename>.icloud`), mapped back to its logical destination URL.
    case evictedStub(stubURL: URL, logicalURL: URL)

    var logicalURL: URL {
        switch self {
        case let .local(url), let .ubiquitousLocal(url), let .evictedDataless(url):
            return url
        case let .evictedStub(_, logicalURL):
            return logicalURL
        }
    }

    var triggerURL: URL {
        switch self {
        case let .local(url), let .ubiquitousLocal(url), let .evictedDataless(url):
            return url
        case let .evictedStub(stubURL, _):
            return stubURL
        }
    }

    var isEvicted: Bool {
        switch self {
        case .evictedDataless, .evictedStub:
            return true
        case .local, .ubiquitousLocal:
            return false
        }
    }

    var requiresCoordination: Bool {
        switch self {
        case .local:
            return false
        case .ubiquitousLocal, .evictedDataless, .evictedStub:
            return true
        }
    }
}

/// Result of a coordinated read: for cloud-backed files, bytes are staged inside `NSFileCoordinator`'s
/// reading accessor into `stagedURL` so File Provider eviction/moves cannot race with Rust opening.
struct CoordinatedReadPayload: Equatable, Sendable {
    let logicalURL: URL
    let stagedURL: URL?
}

private struct UncheckedSendable<T>: @unchecked Sendable {
    let value: T
}

/// Active iCloud download or coordination status surfaced in the canvas overlay.
struct CloudTransferStatus: Equatable, Sendable {
    enum Kind: Equatable, Sendable {
        case downloadingDocument
        case coordinatingDocument
        case coordinatingSave
        case hydratingLibrary
    }

    let requestID: UUID
    let displayName: String
    let kind: Kind
}

/// Thread-safe cancellation token wrapping an `NSFileCoordinator` or background scan loop.
final class CloudCoordinateCancellable: @unchecked Sendable {
    private let lock = NSLock()
    private var cancelled = false
    private var onCancel: (@Sendable () -> Void)?

    init(onCancel: (@Sendable () -> Void)? = nil) {
        self.onCancel = onCancel
    }

    var isCancelled: Bool {
        lock.withLock { cancelled }
    }

    func setCancelHandler(_ handler: @escaping @Sendable () -> Void) {
        let shouldFireImmediately: Bool = lock.withLock {
            if cancelled {
                return true
            }
            onCancel = handler
            return false
        }
        if shouldFireImmediately {
            handler()
        }
    }

    func cancel() {
        let handler: (@Sendable () -> Void)? = lock.withLock {
            guard !cancelled else { return nil }
            cancelled = true
            let h = onCancel
            onCancel = nil
            return h
        }
        handler?()
    }
}

/// Handle representing an active `NSFilePresenter` registration.
protocol CloudFilePresenterToken: Sendable {
    func stop()
}

/// Abstraction for iCloud / File Provider coordination so unit tests can run deterministically.
protocol CloudDocumentCoordinating: Sendable {
    func inspect(_ url: URL) -> CloudItemState
    func logicalExtension(for url: URL) -> String
    func coordinateRead(
        for state: CloudItemState,
        completion: @escaping @Sendable (Result<CoordinatedReadPayload, Error>) -> Void
    ) -> CloudCoordinateCancellable
    func coordinateWrite(
        to destURL: URL,
        presenter: (any CloudFilePresenterToken)?,
        writer: @escaping @Sendable (URL) -> Result<Data, Error>,
        completion: @escaping @Sendable (Result<Data, Error>) -> Void
    ) -> CloudCoordinateCancellable
    func hydrateUbiquitousLibrary(
        in directoryURL: URL,
        completion: @escaping @Sendable (Int) -> Void
    ) -> CloudCoordinateCancellable
    func makeFilePresenter(
        for url: URL,
        watchSubitems: Bool,
        onChange: @escaping @Sendable () -> Void
    ) -> any CloudFilePresenterToken
}

enum CloudCoordinatorError: LocalizedError {
    case stillEvictedAfterCoordination(URL)

    var errorDescription: String? {
        switch self {
        case let .stillEvictedAfterCoordination(url):
            return "The cloud file could not be downloaded: \(url.lastPathComponent)"
        }
    }
}

/// Live AppKit/Foundation coordinator using `NSFileCoordinator`, `FileManager.startDownloadingUbiquitousItem`,
/// and `NSFilePresenter` on dedicated background queues.
final class LiveCloudDocumentCoordinator: CloudDocumentCoordinating, @unchecked Sendable {
    private let queue = DispatchQueue(
        label: "app.saier.cloud-coordinator",
        qos: .userInitiated,
        attributes: .concurrent
    )

    static func parseLegacyICloudStub(url: URL) -> URL? {
        let name = url.lastPathComponent
        guard name.hasPrefix("."),
              name.hasSuffix(".icloud"),
              name.count > ".a.icloud".count - 1
        else {
            return nil
        }
        let start = name.index(after: name.startIndex)
        let end = name.index(name.endIndex, offsetBy: -".icloud".count)
        guard start < end else { return nil }
        let inner = String(name[start..<end])
        guard !inner.isEmpty,
              inner != ".",
              inner != "..",
              !inner.contains("/")
        else {
            return nil
        }
        return url.deletingLastPathComponent().appendingPathComponent(inner, isDirectory: false)
    }

    static func siblingLegacyICloudStub(for url: URL) -> URL? {
        let name = url.lastPathComponent
        guard !name.isEmpty, !(name.hasPrefix(".") && name.hasSuffix(".icloud")) else {
            return nil
        }
        let stubURL = url.deletingLastPathComponent()
            .appendingPathComponent(".\(name).icloud", isDirectory: false)
        return FileManager.default.fileExists(atPath: stubURL.path) ? stubURL : nil
    }

    func inspect(_ url: URL) -> CloudItemState {
        if let logicalURL = Self.parseLegacyICloudStub(url: url) {
            if FileManager.default.fileExists(atPath: logicalURL.path) {
                return inspectNonStub(logicalURL)
            }
            return .evictedStub(stubURL: url, logicalURL: logicalURL)
        }

        if !FileManager.default.fileExists(atPath: url.path),
           let stubURL = Self.siblingLegacyICloudStub(for: url)
        {
            return .evictedStub(stubURL: stubURL, logicalURL: url)
        }

        return inspectNonStub(url)
    }

    private func inspectNonStub(_ url: URL) -> CloudItemState {
        let keys: Set<URLResourceKey> = [
            .isUbiquitousItemKey,
            .ubiquitousItemDownloadingStatusKey,
        ]
        guard let values = try? url.resourceValues(forKeys: keys),
              values.isUbiquitousItem == true
        else {
            return .local(url)
        }

        if values.ubiquitousItemDownloadingStatus == .notDownloaded {
            return .evictedDataless(url)
        }
        return .ubiquitousLocal(url)
    }

    func logicalExtension(for url: URL) -> String {
        inspect(url).logicalURL.pathExtension.lowercased()
    }

    func coordinateRead(
        for state: CloudItemState,
        completion: @escaping @Sendable (Result<CoordinatedReadPayload, Error>) -> Void
    ) -> CloudCoordinateCancellable {
        let token = CloudCoordinateCancellable()
        queue.async {
            if token.isCancelled {
                completion(.failure(CancellationError()))
                return
            }

            if state.isEvicted {
                try? FileManager.default.startDownloadingUbiquitousItem(at: state.triggerURL)
            }

            let coordinatorBox = UncheckedSendable(value: NSFileCoordinator(filePresenter: nil))
            token.setCancelHandler {
                coordinatorBox.value.cancel()
            }

            var coordError: NSError?
            var accessedResult: Result<CoordinatedReadPayload, Error>?
            let targetURL = state.triggerURL

            coordinatorBox.value.coordinate(readingItemAt: targetURL, options: [], error: &coordError) { newURL in
                if token.isCancelled {
                    accessedResult = .failure(CancellationError())
                    return
                }

                let resolvedURL: URL
                if let logical = Self.parseLegacyICloudStub(url: newURL),
                   FileManager.default.fileExists(atPath: logical.path)
                {
                    resolvedURL = logical
                } else if newURL == state.triggerURL,
                          case let .evictedStub(_, logicalURL) = state,
                          FileManager.default.fileExists(atPath: logicalURL.path)
                {
                    resolvedURL = logicalURL
                } else {
                    resolvedURL = newURL
                }

                if Self.parseLegacyICloudStub(url: resolvedURL) != nil {
                    accessedResult = .failure(CloudCoordinatorError.stillEvictedAfterCoordination(state.logicalURL))
                    return
                }

                let keys: Set<URLResourceKey> = [
                    .isUbiquitousItemKey,
                    .ubiquitousItemDownloadingStatusKey,
                ]
                if let values = try? resolvedURL.resourceValues(forKeys: keys),
                   values.isUbiquitousItem == true,
                   values.ubiquitousItemDownloadingStatus == .notDownloaded
                {
                    accessedResult = .failure(CloudCoordinatorError.stillEvictedAfterCoordination(resolvedURL))
                    return
                }

                // Stage a snapshot while inside the coordination accessor so a subsequent File Provider
                // eviction or move cannot race with Rust opening the file.
                if !state.requiresCoordination {
                    accessedResult = .success(CoordinatedReadPayload(logicalURL: resolvedURL, stagedURL: nil))
                    return
                }

                let fm = FileManager.default
                let stageDir = fm.temporaryDirectory
                    .appendingPathComponent("saier-coord-read-\(UUID().uuidString)", isDirectory: true)
                let ext = resolvedURL.pathExtension.isEmpty ? "saier" : resolvedURL.pathExtension
                let stagedFile = stageDir.appendingPathComponent("project.\(ext)", isDirectory: false)
                do {
                    try fm.createDirectory(at: stageDir, withIntermediateDirectories: true)
                    try fm.copyItem(at: resolvedURL, to: stagedFile)
                    let walSource = URL(fileURLWithPath: resolvedURL.path + "-wal")
                    if fm.fileExists(atPath: walSource.path) {
                        let walStage = URL(fileURLWithPath: stagedFile.path + "-wal")
                        try fm.copyItem(at: walSource, to: walStage)
                    }
                    accessedResult = .success(
                        CoordinatedReadPayload(logicalURL: state.logicalURL, stagedURL: stagedFile)
                    )
                } catch {
                    try? fm.removeItem(at: stageDir)
                    accessedResult = .failure(error)
                }
            }

            if token.isCancelled {
                if case let .success(payload) = accessedResult, let staged = payload.stagedURL {
                    try? FileManager.default.removeItem(at: staged.deletingLastPathComponent())
                }
                completion(.failure(CancellationError()))
            } else if let coordError {
                if case let .success(payload) = accessedResult, let staged = payload.stagedURL {
                    try? FileManager.default.removeItem(at: staged.deletingLastPathComponent())
                }
                completion(.failure(coordError))
            } else if let accessedResult {
                completion(accessedResult)
            } else {
                completion(.failure(CocoaError(.fileReadUnknown)))
            }
        }
        return token
    }

    func coordinateWrite(
        to destURL: URL,
        presenter: (any CloudFilePresenterToken)?,
        writer: @escaping @Sendable (URL) -> Result<Data, Error>,
        completion: @escaping @Sendable (Result<Data, Error>) -> Void
    ) -> CloudCoordinateCancellable {
        let token = CloudCoordinateCancellable()
        let filePresenterBox = UncheckedSendable(value: presenter as? NSFilePresenter)
        queue.async {
            if token.isCancelled {
                completion(.failure(CancellationError()))
                return
            }

            let coordinatorBox = UncheckedSendable(value: NSFileCoordinator(filePresenter: filePresenterBox.value))
            token.setCancelHandler {
                coordinatorBox.value.cancel()
            }

            var coordError: NSError?
            var writeResult: Result<Data, Error>?
            coordinatorBox.value.coordinate(writingItemAt: destURL, options: .forReplacing, error: &coordError) { newURL in
                if token.isCancelled {
                    writeResult = .failure(CancellationError())
                    return
                }
                writeResult = writer(newURL)
            }

            if let writeResult {
                completion(writeResult)
            } else if token.isCancelled {
                completion(.failure(CancellationError()))
            } else if let coordError {
                completion(.failure(coordError))
            } else {
                completion(.failure(CocoaError(.fileWriteUnknown)))
            }
        }
        return token
    }

    func hydrateUbiquitousLibrary(
        in directoryURL: URL,
        completion: @escaping @Sendable (Int) -> Void
    ) -> CloudCoordinateCancellable {
        let token = CloudCoordinateCancellable()
        queue.async { [weak self] in
            guard let self, !token.isCancelled else {
                completion(0)
                return
            }

            let fm = FileManager.default
            let devicesDir = directoryURL.appendingPathComponent("devices", isDirectory: true)
            let deviceEntries = (try? fm.contentsOfDirectory(
                at: devicesDir,
                includingPropertiesForKeys: [.isDirectoryKey, .isSymbolicLinkKey],
                options: [.skipsHiddenFiles]
            )) ?? []

            var evictedTargets: [CloudItemState] = []
            for deviceURL in deviceEntries {
                if token.isCancelled || evictedTargets.count >= 256 { break }
                let devVals = try? deviceURL.resourceValues(forKeys: [.isDirectoryKey, .isSymbolicLinkKey])
                if devVals?.isSymbolicLink == true || devVals?.isDirectory != true {
                    continue
                }

                let fileEntries = (try? fm.contentsOfDirectory(
                    at: deviceURL,
                    includingPropertiesForKeys: [.isSymbolicLinkKey],
                    options: []
                )) ?? []

                for fileURL in fileEntries {
                    if token.isCancelled || evictedTargets.count >= 256 { break }
                    let fileVals = try? fileURL.resourceValues(forKeys: [.isSymbolicLinkKey])
                    if fileVals?.isSymbolicLink == true {
                        continue
                    }
                    let state = self.inspect(fileURL)
                    guard state.isEvicted,
                          state.logicalURL.lastPathComponent.hasSuffix(".v1.json")
                    else {
                        continue
                    }
                    evictedTargets.append(state)
                }
            }

            var hydratedCount = 0
            for target in evictedTargets {
                if token.isCancelled { break }
                try? fm.startDownloadingUbiquitousItem(at: target.triggerURL)
                let coordinatorBox = UncheckedSendable(value: NSFileCoordinator(filePresenter: nil))
                token.setCancelHandler {
                    coordinatorBox.value.cancel()
                }
                var coordError: NSError?
                var didHydrate = false
                coordinatorBox.value.coordinate(readingItemAt: target.triggerURL, options: [], error: &coordError) { newURL in
                    let resolved = Self.parseLegacyICloudStub(url: newURL) ?? newURL
                    if fm.fileExists(atPath: resolved.path) {
                        didHydrate = true
                    }
                }
                if coordError == nil && didHydrate {
                    hydratedCount += 1
                }
            }

            completion(token.isCancelled ? 0 : hydratedCount)
        }
        return token
    }

    func makeFilePresenter(
        for url: URL,
        watchSubitems: Bool,
        onChange: @escaping @Sendable () -> Void
    ) -> any CloudFilePresenterToken {
        LiveCloudFilePresenter(url: url, watchSubitems: watchSubitems, onChange: onChange)
    }
}

/// Debounced background `NSFilePresenter` running on its own serial `OperationQueue` (never main queue).
final class LiveCloudFilePresenter: NSObject, NSFilePresenter, CloudFilePresenterToken, @unchecked Sendable {
    let presentedItemURL: URL?
    let presentedItemOperationQueue: OperationQueue

    private let watchSubitems: Bool
    private let onChange: @Sendable () -> Void
    private let debounceQueue = DispatchQueue(label: "app.saier.cloud-presenter-debounce")
    private let stateLock = NSLock()
    private var pendingWork: DispatchWorkItem?
    private var stopped = false

    init(url: URL, watchSubitems: Bool, onChange: @escaping @Sendable () -> Void) {
        self.presentedItemURL = url
        let opQueue = OperationQueue()
        opQueue.name = "app.saier.cloud-file-presenter"
        opQueue.maxConcurrentOperationCount = 1
        opQueue.qualityOfService = .utility
        self.presentedItemOperationQueue = opQueue
        self.watchSubitems = watchSubitems
        self.onChange = onChange
        super.init()
        NSFileCoordinator.addFilePresenter(self)
    }

    deinit {
        stop()
    }

    func stop() {
        let shouldRemove: Bool = stateLock.withLock {
            guard !stopped else { return false }
            stopped = true
            pendingWork?.cancel()
            pendingWork = nil
            return true
        }
        if shouldRemove {
            NSFileCoordinator.removeFilePresenter(self)
        }
    }

    private func scheduleDebouncedNotify() {
        let callback = onChange
        stateLock.withLock {
            guard !stopped else { return }
            pendingWork?.cancel()
            let item = DispatchWorkItem { [weak self] in
                guard let self else { return }
                let active = self.stateLock.withLock { !self.stopped }
                if active {
                    callback()
                }
            }
            pendingWork = item
            debounceQueue.asyncAfter(deadline: .now() + 0.25, execute: item)
        }
    }

    func presentedItemDidChange() {
        scheduleDebouncedNotify()
    }

    func presentedSubitemDidChange(at url: URL) {
        guard watchSubitems else { return }
        scheduleDebouncedNotify()
    }

    func presentedSubitemDidAppear(at url: URL) {
        guard watchSubitems else { return }
        scheduleDebouncedNotify()
    }

    func presentedSubitem(at oldURL: URL, didMoveTo newURL: URL) {
        guard watchSubitems else { return }
        scheduleDebouncedNotify()
    }
}
