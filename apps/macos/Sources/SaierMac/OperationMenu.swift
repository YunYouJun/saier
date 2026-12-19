import AppKit

/// Only paths survive the sheet. SwiftUI can rebuild menus and their targets while it is open.
struct OperationMenu: Equatable, Sendable {
    let path: [String]
    let shortcut: String
    let enabled: Bool

    var id: String { "menu." + path.joined(separator: "\u{1f}") }

    var requiresConfirmation: Bool {
        guard let title = path.last else { return true }
        let destructive = [
            "删除", "清空", "清除", "合并", "剪切", "裁剪", "栅格化", "吹干", "重置工作区",
            "Delete", "Clear", "Merge", "Cut", "Crop", "Rasterize", "Dry Layer", "Dry All", "Reset Workspace",
        ]
        let replacing = ["在当前窗口新建画布", "New Canvas in Window", "转换工作色域...", "Convert Working Profile"]
        return destructive.contains(where: title.contains) || path.contains(where: replacing.contains)
    }

    @MainActor
    static func read(_ main: NSMenu) -> [Self] {
        var commands: [Self] = []
        let excluded = ["打开最近使用的项目", "Open Recent", "扩展与线稿动作", "Plugin Actions"]
        let tools = Set(ToolDescriptor.railTools.flatMap { [$0.nameZh, $0.nameEn] })

        func collect(_ menu: NSMenu, path: [String], enabled: Bool) {
            for item in menu.items where !item.isHidden && !item.isSeparatorItem && !item.title.isEmpty {
                let title = item.title
                guard !excluded.contains(title) else { continue }
                let next = path + [title]
                if let submenu = item.submenu {
                    refresh(submenu)
                    collect(submenu, path: next, enabled: enabled && item.isEnabled)
                } else if item.action != nil, !tools.contains(title.components(separatedBy: " (")[0]) {
                    commands.append(Self(path: next, shortcut: shortcut(for: item), enabled: enabled && item.isEnabled))
                }
            }
        }

        for root in main.items where !root.isHidden {
            guard let menu = root.submenu else { continue }
            // File and Edit can use the OS language even when the studio uses a different one.
            refresh(menu)
            let studioMenus = ["图像", "Image", "图层", "Layer", "选择", "Select", "滤镜", "Filter",
                               "视图", "View", "工具与协同", "Tools & Studio"]
            let markers = ["导出 PNG…", "Export PNG…", "切换透明色擦除", "Toggle Transparent Color"]
            guard studioMenus.contains(root.title) || menu.items.contains(where: { markers.contains($0.title) }) else { continue }
            collect(menu, path: [root.title], enabled: root.isEnabled)
        }
        let counts = Dictionary(grouping: commands, by: \.path)
        return commands.filter { counts[$0.path]?.count == 1 }
    }

    // SwiftUI materializes commands and their targets lazily, including on first use.
    @MainActor
    private static func refresh(_ menu: NSMenu) {
        menu.delegate?.menuNeedsUpdate?(menu)
        menu.update()
    }

    @MainActor
    private static func shortcut(for item: NSMenuItem) -> String {
        guard !item.keyEquivalent.isEmpty else { return "" }
        let flags = item.keyEquivalentModifierMask
        var label = ""
        if flags.contains(.control) { label += "⌃" }
        if flags.contains(.option) { label += "⌥" }
        if flags.contains(.shift) || item.keyEquivalent.first?.isUppercase == true { label += "⇧" }
        if flags.contains(.command) { label += "⌘" }
        return label + (item.keyEquivalent == "\t" ? "Tab" : item.keyEquivalent.uppercased())
    }

    @MainActor
    func perform(in main: NSMenu) -> Bool {
        guard enabled else { return false }
        var menu = main
        for (depth, title) in path.enumerated() {
            if depth > 0 { Self.refresh(menu) }
            var matches = menu.items.filter { !$0.isHidden && $0.title == title }
            // AppKit can also install an empty system View menu beside the studio View menu.
            if matches.count > 1 && depth + 1 < path.count {
                matches = matches.filter { item in
                    guard let child = item.submenu else { return false }
                    Self.refresh(child)
                    return child.items.contains { !$0.isHidden && $0.title == path[depth + 1] }
                }
            }
            guard matches.count == 1, let item = matches.first, item.isEnabled else { return false }
            if depth == path.count - 1 {
                guard item.action != nil, item.submenu == nil else { return false }
                menu.performActionForItem(at: menu.index(of: item))
                return true
            }
            guard let submenu = item.submenu else { return false }
            menu = submenu
        }
        return false
    }
}

extension StudioModel {
    func openOperationAssistant() {
        guard !showOperationAssistant else { return }
        let commands = NSApp.mainMenu.map(OperationMenu.read) ?? []
        operationIndex = OperationIndex(commands: commands, shortcuts: snapshot.toolShortcuts)
        showOperationAssistant = true
    }

    func finishOperationAssistant() {
        operationIndex = nil
        guard let command = pendingOperation else { return }
        pendingOperation = nil
        // Let AppKit restore the document's responder chain before dispatching.
        DispatchQueue.main.async { [weak self] in
            guard let self, let window = self.hostWindow, window.isKeyWindow,
                  WorkspaceRegistry.shared.activeModel === self,
                  let menu = NSApp.mainMenu, command.perform(in: menu) else {
                NSSound.beep()
                return
            }
            RecentOperations.record(command.id)
        }
    }
}
