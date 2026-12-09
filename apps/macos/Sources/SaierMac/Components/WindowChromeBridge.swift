import AppKit
import SwiftUI

/// Bridges each SwiftUI document window to AppKit window chrome & `WorkspaceRegistry`:
/// - Enables native macOS window tabbing (`tabbingMode = .preferred`) for drag-out / merge-all-windows
/// - Tracks active key window & cleanup on close via NotificationCenter (without clobbering SwiftUI's delegate)
/// - Captures `hostWindow` for non-blocking `beginSheetModal` panels
/// - Syncs `isDocumentEdited` and `representedURL`
struct WindowChromeBridge: NSViewRepresentable {
    let windowID: UUID
    var registry: WorkspaceRegistry
    var model: StudioModel
    let isDocumentEdited: Bool
    let projectPath: String?

    func makeNSView(context: Context) -> BridgeNSView {
        let view = BridgeNSView()
        view.configure(windowID: windowID, registry: registry, model: model)
        return view
    }

    func updateNSView(_ nsView: BridgeNSView, context: Context) {
        nsView.configure(windowID: windowID, registry: registry, model: model)
        if let window = nsView.window {
            model.hostWindow = window
            Self.applyChrome(window: window, edited: isDocumentEdited, path: projectPath)
        }
    }

    static func dismantleNSView(_ nsView: BridgeNSView, coordinator: ()) {
        nsView.tearDownObservers()
    }

    @MainActor
    private static func applyChrome(window: NSWindow?, edited: Bool, path: String?) {
        guard let window else { return }
        if window.tabbingMode != .preferred {
            window.tabbingMode = .preferred
        }
        if window.tabbingIdentifier != "fun.yunle.saier.workspace" {
            window.tabbingIdentifier = "fun.yunle.saier.workspace"
        }
        if window.isDocumentEdited != edited {
            window.isDocumentEdited = edited
        }
        let targetURL = path.map { URL(fileURLWithPath: $0) }
        if window.representedURL != targetURL {
            window.representedURL = targetURL
        }
    }

    @MainActor
    final class BridgeNSView: NSView {
        private var windowID: UUID?
        private weak var registry: WorkspaceRegistry?
        private weak var model: StudioModel?
        private weak var observedWindow: NSWindow?
        private var keyObserver: NSObjectProtocol?
        private var closeObserver: NSObjectProtocol?
        private weak var hookedCloseButton: NSButton?
        private weak var originalCloseTarget: AnyObject?
        private var originalCloseAction: Selector?

        func configure(windowID: UUID, registry: WorkspaceRegistry, model: StudioModel) {
            self.windowID = windowID
            self.registry = registry
            self.model = model
        }

        @objc private func handleWindowCloseButton(_ sender: Any?) {
            if let model {
                model.closeCurrentWindowWithConfirmation()
            } else {
                observedWindow?.close()
            }
        }

        override func viewDidMoveToWindow() {
            super.viewDidMoveToWindow()
            if observedWindow !== window {
                tearDownObservers()
                observedWindow = window
                if let window {
                    model?.hostWindow = window
                    if let windowID, let model {
                        registry?.register(id: windowID, model: model)
                    }
                    WindowChromeBridge.applyChrome(
                        window: window,
                        edited: model?.hasAnyUnsavedChanges ?? false,
                        path: model?.snapshot.currentProjectPath
                    )
                    if let closeBtn = window.standardWindowButton(.closeButton) {
                        hookedCloseButton = closeBtn
                        originalCloseTarget = closeBtn.target
                        originalCloseAction = closeBtn.action
                        closeBtn.target = self
                        closeBtn.action = #selector(handleWindowCloseButton(_:))
                    }
                    keyObserver = NotificationCenter.default.addObserver(
                        forName: NSWindow.didBecomeKeyNotification,
                        object: window,
                        queue: .main
                    ) { [weak self] _ in
                        Task { @MainActor [weak self] in
                            guard let self, let id = self.windowID else { return }
                            self.registry?.activate(id: id)
                            self.model?.checkExternalFileChanges()
                        }
                    }
                    closeObserver = NotificationCenter.default.addObserver(
                        forName: NSWindow.willCloseNotification,
                        object: window,
                        queue: .main
                    ) { [weak self] _ in
                        Task { @MainActor [weak self] in
                            guard let self, let id = self.windowID else { return }
                            self.registry?.unregister(id: id)
                        }
                    }
                }
            }
        }

        func tearDownObservers() {
            if let hookedCloseButton {
                hookedCloseButton.target = originalCloseTarget
                hookedCloseButton.action = originalCloseAction
                self.hookedCloseButton = nil
                self.originalCloseTarget = nil
                self.originalCloseAction = nil
            }
            if let keyObserver {
                NotificationCenter.default.removeObserver(keyObserver)
                self.keyObserver = nil
            }
            if let closeObserver {
                NotificationCenter.default.removeObserver(closeObserver)
                self.closeObserver = nil
            }
            observedWindow = nil
        }
    }
}
