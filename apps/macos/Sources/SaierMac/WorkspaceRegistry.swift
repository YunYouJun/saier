import AppKit
import Foundation
import Observation

/// Central coordinator for multi-window document workspaces, active-window tracking,
/// global preference broadcast, and floating utility `NSPanel` synchronization.
@MainActor
@Observable
final class WorkspaceRegistry {
    static let shared = WorkspaceRegistry()

    var windows: [UUID: StudioModel] = [:]
    var windowOrder: [UUID] = []
    var activeWindowID: UUID?
    var updateOwnerWindowID: UUID?
    /// Preserves completed update check / verified download state when the originating window closes.
    var preservedUpdateState: MacUpdateView?

    @ObservationIgnored var openNewWorkspaceWindow: (() -> Void)?
    @ObservationIgnored private var pendingOpenedURLs: [URL] = []
    @ObservationIgnored private var hasTriggeredStartupUpdateCheck = false
    @ObservationIgnored lazy var floatingPanels = FloatingPanelManager(registry: self)

    /// Single app-level coordinator owning update checks, downloads, and status across all windows.
    var updateCoordinator: StudioModel? {
        if let updateOwnerWindowID, let owner = windows[updateOwnerWindowID] {
            return owner
        }
        return activeModel
    }

    var currentUpdateState: MacUpdateView {
        if let owner = updateCoordinator {
            let live = owner.snapshot.update
            if live.status != "idle" {
                return live
            }
            if var preserved = preservedUpdateState {
                preserved.autoCheckUpdates = live.autoCheckUpdates
                preserved.currentVersion = live.currentVersion
                return preserved
            }
            return live
        }
        return preservedUpdateState ?? MacUpdateView()
    }

    func triggerStartupUpdateCheckIfNeeded(using model: StudioModel, windowID: UUID) {
        if updateOwnerWindowID == nil || windows[updateOwnerWindowID!] == nil {
            updateOwnerWindowID = windowID
        }
        guard !hasTriggeredStartupUpdateCheck else { return }
        hasTriggeredStartupUpdateCheck = true
        updateCoordinator?.maybeStartStartupUpdateCheck()
    }

    func setAutoCheckUpdatesAll(_ enabled: Bool) {
        let primary = updateCoordinator
        primary?.setAutoCheckUpdates(enabled, persist: true)
        for id in windowOrder {
            if let model = windows[id], model !== primary {
                model.setAutoCheckUpdates(enabled, persist: false)
            }
        }
        preservedUpdateState?.autoCheckUpdates = enabled
    }

    func checkForUpdates() {
        guard let coord = updateCoordinator, !currentUpdateState.isBusy else { return }
        preservedUpdateState = nil
        coord.checkForUpdates()
    }

    func downloadUpdate() {
        guard let coord = updateCoordinator, !currentUpdateState.isBusy else { return }
        if coord.snapshot.update.status == "available" {
            preservedUpdateState = nil
            coord.downloadUpdate()
        } else {
            // Re-run check on surviving coordinator when state came from a closed window.
            preservedUpdateState = nil
            coord.checkForUpdates()
        }
    }

    func launchDownloadedUpdate() {
        if let coord = updateCoordinator, coord.snapshot.update.status == "ready_to_install" {
            coord.launchDownloadedUpdate()
            return
        }
        if let path = preservedUpdateState?.installerPath,
           FileManager.default.fileExists(atPath: path)
        {
            let url = URL(fileURLWithPath: path)
            if url.pathExtension.lowercased() == "dmg" {
                NSWorkspace.shared.open(url)
            } else {
                NSWorkspace.shared.activateFileViewerSelecting([url])
            }
        }
    }

    func dismissUpdateBanner() {
        preservedUpdateState?.showBanner = false
        updateCoordinator?.dismissUpdateBanner()
    }

    func skipUpdateVersion(_ version: String) {
        preservedUpdateState?.showBanner = false
        let primary = updateCoordinator
        primary?.skipUpdateVersion(version, persist: true)
        for id in windowOrder {
            if let model = windows[id], model !== primary {
                model.skipUpdateVersion(version, persist: false)
            }
        }
    }

    var activeModel: StudioModel? {
        if let activeWindowID, let model = windows[activeWindowID] {
            return model
        }
        for id in windowOrder {
            if let model = windows[id] {
                return model
            }
        }
        return nil
    }

    var isZh: Bool {
        activeModel?.isZh ?? Locale.preferredLanguages.first?.lowercased().hasPrefix("zh") ?? false
    }

    func register(id: UUID, model: StudioModel) {
        let alreadyRegistered = windows[id] != nil
        windows[id] = model
        if !windowOrder.contains(id) {
            windowOrder.append(id)
        }
        model.onStateChanged = { [weak self, weak model] in
            guard let self, let model else { return }
            if self.activeModel === model {
                self.floatingPanels.syncWithActiveModel()
            }
        }
        model.onFocusFloatingPanel = { [weak self, weak model] panelId in
            guard let self, let model, self.activeModel === model else { return }
            self.floatingPanels.focusFloatingPanel(panelId)
        }
        if activeWindowID == nil || !alreadyRegistered {
            activeWindowID = id
        }
        if !pendingOpenedURLs.isEmpty {
            let urls = pendingOpenedURLs
            pendingOpenedURLs.removeAll()
            model.handleDroppedURLs(urls)
        }
        floatingPanels.syncWithActiveModel()
    }

    func activate(id: UUID) {
        guard windows[id] != nil else { return }
        if activeWindowID != id {
            activeWindowID = id
        }
        floatingPanels.syncWithActiveModel()
    }

    func unregister(id: UUID) {
        guard let removed = windows.removeValue(forKey: id) else { return }
        let removedWasUpdateOwner = (updateOwnerWindowID == id)
        let removedUpdateState = removed.snapshot.update
        windowOrder.removeAll { $0 == id }
        removed.shutdown()
        if activeWindowID == id {
            activeWindowID = windowOrder.last
        }
        if removedWasUpdateOwner {
            updateOwnerWindowID = activeWindowID ?? windowOrder.last
            if removedUpdateState.isBusy {
                hasTriggeredStartupUpdateCheck = false
                if let nextOwnerID = updateOwnerWindowID, let nextOwner = windows[nextOwnerID] {
                    triggerStartupUpdateCheckIfNeeded(using: nextOwner, windowID: nextOwnerID)
                }
            } else if removedUpdateState.status != "idle" {
                preservedUpdateState = removedUpdateState
            }
        }
        floatingPanels.syncWithActiveModel()
    }

    func setThemeModeAll(_ mode: String) {
        for id in windowOrder {
            windows[id]?.setThemeMode(mode)
        }
        floatingPanels.syncWithActiveModel()
    }

    func setLocaleAll(_ tag: String) {
        for id in windowOrder {
            windows[id]?.setLocale(tag)
        }
        floatingPanels.syncWithActiveModel()
    }

    func setKeymapPresetAll(_ preset: String) {
        for id in windowOrder {
            windows[id]?.setKeymapPreset(preset)
        }
    }

    func setSyncLibraryDirAll(_ path: String?) {
        // Persist in one window (writes shared library/prefs), then update siblings without overwriting prefs.
        var iterator = windowOrder.makeIterator()
        guard let firstId = iterator.next(), let first = windows[firstId] else { return }
        first.setSyncLibraryDir(path, persistPrefs: true)
        while let id = iterator.next() {
            windows[id]?.setSyncLibraryDir(path, persistPrefs: false)
        }
    }

    func syncLibraryAll() {
        for id in windowOrder {
            windows[id]?.syncLibraryNow()
        }
    }

    func dirtyModels() -> [StudioModel] {
        windowOrder.compactMap { id in
            guard let model = windows[id], model.hasAnyUnsavedChanges else { return nil }
            return model
        }
    }

    func anyUnsavedChanges() -> Bool {
        !dirtyModels().isEmpty
    }

    func saveAllDirtyModels(
        _ models: [StudioModel],
        usedDestinations: Set<String> = [],
        completion: @escaping @MainActor (Bool) -> Void
    ) {
        guard let first = models.first else {
            completion(!anyUnsavedChanges())
            return
        }
        first.hostWindow?.makeKeyAndOrderFront(nil)
        first.saveAllDirtyTabs(usedDestinations: usedDestinations) { [weak self] saved, nextDestinations in
            guard let self, saved else {
                completion(false)
                return
            }
            self.saveAllDirtyModels(
                Array(models.dropFirst()),
                usedDestinations: nextDestinations,
                completion: completion
            )
        }
    }

    func routeOpenedURLs(_ urls: [URL]) {
        guard !urls.isEmpty else { return }
        if let active = activeModel, active.hostWindow?.attachedSheet == nil {
            active.handleDroppedURLs(urls)
            active.hostWindow?.makeKeyAndOrderFront(nil)
            return
        }
        if let available = windowOrder.compactMap({ windows[$0] }).first(where: { $0.hostWindow?.attachedSheet == nil }) {
            available.handleDroppedURLs(urls)
            available.hostWindow?.makeKeyAndOrderFront(nil)
            return
        }
        pendingOpenedURLs.append(contentsOf: urls)
        openNewWorkspaceWindow?()
    }

    func shutdownAll() {
        floatingPanels.hideAll()
        let ids = windowOrder
        windowOrder.removeAll()
        activeWindowID = nil
        for id in ids {
            windows.removeValue(forKey: id)?.shutdown()
        }
    }
}
