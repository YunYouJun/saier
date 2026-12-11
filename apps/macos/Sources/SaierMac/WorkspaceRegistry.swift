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

    @ObservationIgnored var openNewWorkspaceWindow: (() -> Void)?
    @ObservationIgnored private var pendingOpenedURLs: [URL] = []
    @ObservationIgnored lazy var floatingPanels = FloatingPanelManager(registry: self)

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
        windowOrder.removeAll { $0 == id }
        removed.shutdown()
        if activeWindowID == id {
            activeWindowID = windowOrder.last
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
