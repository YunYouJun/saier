import AppKit

/// Standardized macOS HIG confirmation alerts for unsaved document changes.
///
/// Follows Apple Human Interface Guidelines for macOS alerts and document lifecycle:
/// - Uses `.informational` style (clean app icon without a warning badge overlay) for routine save prompts
/// - Vertical button stack ordered from primary to safe escape hatch:
///   1. Primary save/review action (`Return`)
///   2. Destructive discard action (`hasDestructiveAction = true`, `⌘⌫`)
///   3. Cancel (`Esc` explicitly bound so localized "取消" also responds to Escape)
/// - Attaches non-blocking window sheets (`beginSheetModal(for:)`) whenever an unobstructed window exists
@MainActor
enum UnsavedChangesPrompt {
    enum Action: Equatable {
        case save
        case dontSave
        case cancel
    }

    enum MultiDocumentQuitAction: Equatable {
        case reviewChanges
        case discardChanges
        case cancel
    }

    enum Context: Equatable {
        case closeTab(title: String)
        case closeWindow(title: String, dirtyTabCount: Int)
        case replaceForNewCanvas(title: String)
        case replaceForOpen(title: String)
        case quitSingle(title: String, dirtyTabCount: Int)
    }

    static let escapeKeyEquivalent = "\u{1b}"
    static let deleteKeyEquivalent = "\u{08}"

    static func makeAlert(for context: Context, isZh: Bool) -> NSAlert {
        let alert = NSAlert()
        alert.alertStyle = .informational

        let primaryTitle: String
        switch context {
        case let .closeTab(title):
            alert.messageText = L10n.pick(
                isZh,
                "关闭前是否保存「\(title)」？",
                "Do you want to save the changes made to \"\(title)\"?"
            )
            alert.informativeText = L10n.pick(
                isZh,
                "如果不保存，此标签页的更改将会丢失。",
                "Your changes in this tab will be lost if you don't save them."
            )
            primaryTitle = L10n.save(isZh: isZh)

        case let .closeWindow(title, dirtyTabCount):
            if dirtyTabCount > 1 {
                alert.messageText = L10n.pick(
                    isZh,
                    "关闭前是否保存此窗口中的 \(dirtyTabCount) 个未保存标签页？",
                    "Do you want to save changes to \(dirtyTabCount) unsaved tabs before closing?"
                )
                alert.informativeText = L10n.pick(
                    isZh,
                    "如果不保存，这些标签页的更改将会丢失。",
                    "Your changes in these tabs will be lost if you don't save them."
                )
                primaryTitle = L10n.saveAll(isZh: isZh)
            } else {
                alert.messageText = L10n.pick(
                    isZh,
                    "关闭前是否保存「\(title)」？",
                    "Do you want to save the changes made to \"\(title)\"?"
                )
                alert.informativeText = L10n.pick(
                    isZh,
                    "如果不保存，自上次保存以来的更改将会丢失。",
                    "Your changes will be lost if you don't save them."
                )
                primaryTitle = L10n.save(isZh: isZh)
            }

        case let .replaceForNewCanvas(title):
            alert.messageText = L10n.pick(
                isZh,
                "新建画布前是否保存「\(title)」？",
                "Do you want to save \"\(title)\" before creating a new canvas?"
            )
            alert.informativeText = L10n.pick(
                isZh,
                "在当前标签页新建画布将替换现有内容，未保存的更改将会丢失。",
                "Creating a new canvas replaces the active tab. Your changes will be lost if you don't save them."
            )
            primaryTitle = L10n.save(isZh: isZh)

        case let .replaceForOpen(title):
            alert.messageText = L10n.pick(
                isZh,
                "打开项目前是否保存「\(title)」？",
                "Do you want to save \"\(title)\" before opening another document?"
            )
            alert.informativeText = L10n.pick(
                isZh,
                "打开该文档将替换当前标签页，未保存的更改将会丢失。",
                "Opening this document replaces the active tab. Your changes will be lost if you don't save them."
            )
            primaryTitle = L10n.save(isZh: isZh)

        case let .quitSingle(title, dirtyTabCount):
            if dirtyTabCount > 1 {
                alert.messageText = L10n.pick(
                    isZh,
                    "退出前是否保存 \(dirtyTabCount) 个未保存标签页？",
                    "Do you want to save changes to \(dirtyTabCount) unsaved tabs before quitting?"
                )
                alert.informativeText = L10n.pick(
                    isZh,
                    "如果不保存，这些标签页的更改将会丢失。",
                    "Your changes in these tabs will be lost if you don't save them."
                )
                primaryTitle = L10n.saveAll(isZh: isZh)
            } else {
                alert.messageText = L10n.pick(
                    isZh,
                    "退出前是否保存「\(title)」？",
                    "Do you want to save the changes made to \"\(title)\"?"
                )
                alert.informativeText = L10n.pick(
                    isZh,
                    "如果不保存，自上次保存以来的更改将会丢失。",
                    "Your changes will be lost if you don't save them."
                )
                primaryTitle = L10n.save(isZh: isZh)
            }
        }

        configureThreeButtonStack(
            alert: alert,
            primaryTitle: primaryTitle,
            destructiveTitle: L10n.dontSave(isZh: isZh),
            cancelTitle: L10n.cancel(isZh: isZh)
        )
        return alert
    }

    static func makeMultiDocumentQuitAlert(documentCount: Int, isZh: Bool) -> NSAlert {
        let alert = NSAlert()
        alert.alertStyle = .informational
        alert.messageText = L10n.pick(
            isZh,
            "有 \(documentCount) 个文档存在未保存的更改，退出前是否检查？",
            "You have \(documentCount) documents with unsaved changes. Do you want to review these changes before quitting?"
        )
        alert.informativeText = L10n.pick(
            isZh,
            "如果不检查，所有未保存的更改将会丢失。",
            "If you don't review your documents, all your changes will be lost."
        )
        configureThreeButtonStack(
            alert: alert,
            primaryTitle: L10n.reviewChanges(isZh: isZh),
            destructiveTitle: L10n.discardChanges(isZh: isZh),
            cancelTitle: L10n.cancel(isZh: isZh)
        )
        return alert
    }

    static func mapAction(_ response: NSApplication.ModalResponse) -> Action {
        switch response {
        case .alertFirstButtonReturn:
            return .save
        case .alertSecondButtonReturn:
            return .dontSave
        default:
            return .cancel
        }
    }

    static func mapMultiDocumentQuitAction(_ response: NSApplication.ModalResponse) -> MultiDocumentQuitAction {
        switch response {
        case .alertFirstButtonReturn:
            return .reviewChanges
        case .alertSecondButtonReturn:
            return .discardChanges
        default:
            return .cancel
        }
    }

    static func present(
        context: Context,
        isZh: Bool,
        window: NSWindow?,
        completion: @escaping @MainActor (Action) -> Void
    ) {
        let alert = makeAlert(for: context, isZh: isZh)
        if let window, window.isVisible, window.attachedSheet == nil {
            alert.beginSheetModal(for: window) { response in
                Task { @MainActor in
                    completion(mapAction(response))
                }
            }
        } else {
            completion(mapAction(alert.runModal()))
        }
    }

    static func presentMultiDocumentQuit(
        documentCount: Int,
        isZh: Bool,
        anchorWindow: NSWindow?,
        completion: @escaping @MainActor (MultiDocumentQuitAction) -> Void
    ) {
        let alert = makeMultiDocumentQuitAlert(documentCount: documentCount, isZh: isZh)
        if let anchorWindow, anchorWindow.isVisible, anchorWindow.attachedSheet == nil {
            alert.beginSheetModal(for: anchorWindow) { response in
                Task { @MainActor in
                    completion(mapMultiDocumentQuitAction(response))
                }
            }
        } else {
            completion(mapMultiDocumentQuitAction(alert.runModal()))
        }
    }

    private static func configureThreeButtonStack(
        alert: NSAlert,
        primaryTitle: String,
        destructiveTitle: String,
        cancelTitle: String
    ) {
        let primaryBtn = alert.addButton(withTitle: primaryTitle)
        primaryBtn.keyEquivalent = "\r"

        let destructiveBtn = alert.addButton(withTitle: destructiveTitle)
        destructiveBtn.hasDestructiveAction = true
        destructiveBtn.keyEquivalent = deleteKeyEquivalent
        destructiveBtn.keyEquivalentModifierMask = [.command]

        let cancelBtn = alert.addButton(withTitle: cancelTitle)
        cancelBtn.keyEquivalent = escapeKeyEquivalent
    }
}
