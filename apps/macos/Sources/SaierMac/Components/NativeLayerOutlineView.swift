import AppKit
import SwiftUI

private extension NSPasteboard.PasteboardType {
    static let saierLayerId = NSPasteboard.PasteboardType("fun.yunle.saier.layer-id")
}

/// Callback surface for `NativeLayerOutlineView`.
struct LayerOutlineActions {
    let onSelect: (UInt64) -> Void
    let onSelectOpacity: (UInt64) -> Void
    let onToggleVisible: (UInt64, Bool) -> Void
    let onToggleMultiSelect: (UInt64) -> Void
    let onToggleLocked: (UInt64, Bool) -> Void
    let onToggleGroupCollapsed: (UInt64) -> Void
    let onRename: (UInt64, String) -> Void
    let onReorder: (UInt64, UInt64, Bool) -> Bool
    let onMoveIntoGroup: (UInt64, UInt64) -> Bool
    let onMoveOutOfGroup: (UInt64) -> Bool
    let onDuplicate: (UInt64) -> Void
    let onMergeDown: (UInt64) -> Void
    let onClear: (UInt64) -> Void
    let onDelete: (UInt64) -> Void

    init(
        onSelect: @escaping (UInt64) -> Void,
        onSelectOpacity: @escaping (UInt64) -> Void = { _ in },
        onToggleVisible: @escaping (UInt64, Bool) -> Void,
        onToggleMultiSelect: @escaping (UInt64) -> Void = { _ in },
        onToggleLocked: @escaping (UInt64, Bool) -> Void = { _, _ in },
        onToggleGroupCollapsed: @escaping (UInt64) -> Void,
        onRename: @escaping (UInt64, String) -> Void,
        onReorder: @escaping (UInt64, UInt64, Bool) -> Bool,
        onMoveIntoGroup: @escaping (UInt64, UInt64) -> Bool = { _, _ in false },
        onMoveOutOfGroup: @escaping (UInt64) -> Bool = { _ in false },
        onDuplicate: @escaping (UInt64) -> Void,
        onMergeDown: @escaping (UInt64) -> Void,
        onClear: @escaping (UInt64) -> Void,
        onDelete: @escaping (UInt64) -> Void
    ) {
        self.onSelect = onSelect
        self.onSelectOpacity = onSelectOpacity
        self.onToggleVisible = onToggleVisible
        self.onToggleMultiSelect = onToggleMultiSelect
        self.onToggleLocked = onToggleLocked
        self.onToggleGroupCollapsed = onToggleGroupCollapsed
        self.onRename = onRename
        self.onReorder = onReorder
        self.onMoveIntoGroup = onMoveIntoGroup
        self.onMoveOutOfGroup = onMoveOutOfGroup
        self.onDuplicate = onDuplicate
        self.onMergeDown = onMergeDown
        self.onClear = onClear
        self.onDelete = onDelete
    }
}

/// High-performance native AppKit layer outline backed by a pooled `NSTableView` (`.inset` style).
///
/// Follows Apple HIG / Pro Apps conventions:
/// - No outer focus ring box around the list (`focusRingType = .none`).
/// - Emphasized vs. unemphasized selection state handled natively by AppKit.
/// - Zero-delay single-click selection; inline rename via double-click, Return key, or context menu.
/// - Native cell reuse pool, hardware-composited `CALayer` thumbnails, and diffed row updates.
struct NativeLayerOutlineView: NSViewRepresentable {
    var state: LayerListState
    let actions: LayerOutlineActions

    func makeCoordinator() -> Coordinator {
        Coordinator(actions: actions)
    }

    func makeNSView(context: Context) -> NSScrollView {
        let scrollView = NSScrollView()
        scrollView.drawsBackground = false
        scrollView.borderType = .noBorder
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = false
        scrollView.autohidesScrollers = true
        scrollView.focusRingType = .none
        scrollView.scrollerStyle = .overlay

        let tableView = LayerOutlineTableView()
        tableView.style = .inset
        tableView.backgroundColor = .clear
        tableView.headerView = nil
        tableView.rowHeight = 44
        tableView.intercellSpacing = NSSize(width: 0, height: 2)
        tableView.usesAutomaticRowHeights = false
        tableView.allowsMultipleSelection = false
        tableView.allowsEmptySelection = false
        tableView.allowsColumnReordering = false
        tableView.allowsColumnResizing = false
        tableView.allowsTypeSelect = false
        tableView.selectionHighlightStyle = .regular
        tableView.focusRingType = .none
        tableView.columnAutoresizingStyle = .firstColumnOnlyAutoresizingStyle
        tableView.registerForDraggedTypes([.saierLayerId])
        tableView.setDraggingSourceOperationMask(.move, forLocal: true)

        let column = NSTableColumn(identifier: LayerTableCellView.columnIdentifier)
        column.resizingMask = .autoresizingMask
        tableView.addTableColumn(column)

        let coordinator = context.coordinator
        coordinator.tableView = tableView
        tableView.delegate = coordinator
        tableView.dataSource = coordinator
        tableView.coordinator = coordinator
        tableView.target = coordinator
        tableView.doubleAction = #selector(Coordinator.handleDoubleClick(_:))

        scrollView.documentView = tableView

        coordinator.isFiltered = !state.filterQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        coordinator.apply(
            layers: state.layers,
            thumbnails: state.thumbnails,
            thumbnailRevs: state.thumbnailRevs,
            isZh: state.isZh
        )
        return scrollView
    }

    func updateNSView(_ nsView: NSScrollView, context: Context) {
        // Reading `updateGeneration` establishes an isolated Observation dependency on `LayerListState`.
        _ = state.updateGeneration
        let coordinator = context.coordinator
        coordinator.actions = actions
        coordinator.isFiltered = !state.filterQuery.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        coordinator.apply(
            layers: state.layers,
            thumbnails: state.thumbnails,
            thumbnailRevs: state.thumbnailRevs,
            isZh: state.isZh
        )
    }

    // MARK: - Coordinator

    @MainActor
    final class Coordinator: NSObject, NSTableViewDataSource, NSTableViewDelegate {
        var actions: LayerOutlineActions
        var isFiltered: Bool = false
        weak var tableView: LayerOutlineTableView?

        private(set) var layers: [MacLayerItem] = []
        private var thumbnails: [UInt64: CGImage] = [:]
        private var thumbnailRevs: [UInt64: UInt64] = [:]
        private var isZh: Bool = true
        private var isSyncingSelection = false
        private var renamingLayerId: UInt64? = nil

        init(actions: LayerOutlineActions) {
            self.actions = actions
        }

        func apply(
            layers nextLayers: [MacLayerItem],
            thumbnails nextThumbnails: [UInt64: CGImage],
            thumbnailRevs nextRevs: [UInt64: UInt64],
            isZh nextIsZh: Bool
        ) {
            guard let tableView else {
                self.layers = nextLayers
                self.thumbnails = nextThumbnails
                self.thumbnailRevs = nextRevs
                self.isZh = nextIsZh
                return
            }

            let prevLayers = self.layers
            let prevThumbnails = self.thumbnails
            let prevRevs = self.thumbnailRevs
            let prevIsZh = self.isZh
            let sameStructure = prevLayers.count == nextLayers.count
                && zip(prevLayers, nextLayers).allSatisfy { $0.id == $1.id }

            self.layers = nextLayers
            self.thumbnails = nextThumbnails
            self.thumbnailRevs = nextRevs
            self.isZh = nextIsZh

            if !sameStructure {
                if let renamingId = renamingLayerId, !nextLayers.contains(where: { $0.id == renamingId }) {
                    renamingLayerId = nil
                }
                tableView.reloadData()
            } else {
                // Fast incremental path: update only visible cells whose model or thumbnail rev changed.
                let visibleRows = tableView.rows(in: tableView.visibleRect)
                if visibleRows.length > 0 {
                    let start = max(0, visibleRows.location)
                    let end = min(nextLayers.count, visibleRows.location + visibleRows.length)
                    for row in start..<end {
                        let item = nextLayers[row]
                        let oldItem = prevLayers[row]
                        let thumbChanged = prevRevs[item.id] != nextRevs[item.id]
                            || (nextThumbnails[item.id] == nil) != (prevThumbnails[item.id] == nil)
                        if item != oldItem || thumbChanged || prevIsZh != nextIsZh {
                            if let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: false) as? LayerTableCellView {
                                // Do not disrupt an in-flight inline rename text editor on the same row.
                                let preserveRename = (renamingLayerId == item.id && cell.isRenaming)
                                cell.configure(
                                    layer: item,
                                    thumbnail: nextThumbnails[item.id],
                                    thumbnailRev: nextRevs[item.id] ?? 0,
                                    isZh: nextIsZh,
                                    preserveRenameField: preserveRename,
                                    onToggleVisible: { [weak self] id, visible in
                                        self?.actions.onToggleVisible(id, visible)
                                    },
                                    onToggleMultiSelect: { [weak self] id in
                                        self?.actions.onToggleMultiSelect(id)
                                    },
                                    onToggleLocked: { [weak self] id, locked in
                                        self?.actions.onToggleLocked(id, locked)
                                    },
                                    onToggleGroupCollapsed: { [weak self] id in
                                        self?.actions.onToggleGroupCollapsed(id)
                                    },
                                    onCommitRename: { [weak self] id, newName in
                                        self?.finishRename(layerId: id, newName: newName)
                                    },
                                    onCancelRename: { [weak self] id in
                                        self?.cancelRename(layerId: id)
                                    }
                                )
                            }
                        }
                    }
                }
            }

            syncSelection(tableView: tableView)
        }

        private func syncSelection(tableView: NSTableView) {
            let activeRow = layers.firstIndex(where: { $0.isActive })
            let targetSet = activeRow.map { IndexSet(integer: $0) } ?? IndexSet()
            if tableView.selectedRowIndexes != targetSet {
                isSyncingSelection = true
                tableView.selectRowIndexes(targetSet, byExtendingSelection: false)
                isSyncingSelection = false
            }
        }

        // MARK: - NSTableViewDataSource

        func numberOfRows(in tableView: NSTableView) -> Int {
            layers.count
        }

        func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> (any NSPasteboardWriting)? {
            guard !isFiltered, layers.indices.contains(row) else { return nil }
            let item = NSPasteboardItem()
            item.setString(String(layers[row].id), forType: .saierLayerId)
            return item
        }

        private func isDescendant(_ candidateId: UInt64, of ancestorId: UInt64) -> Bool {
            var current: UInt64? = candidateId
            var guardCount = 0
            while let id = current, guardCount < 64 {
                guardCount += 1
                if id == ancestorId { return true }
                guard let item = layers.first(where: { $0.id == id }) else { break }
                current = item.parentId
            }
            return false
        }

        func tableView(
            _ tableView: NSTableView,
            validateDrop info: any NSDraggingInfo,
            proposedRow row: Int,
            proposedDropOperation dropOperation: NSTableView.DropOperation
        ) -> NSDragOperation {
            guard !isFiltered,
                  let raw = info.draggingPasteboard.string(forType: .saierLayerId),
                  let draggedId = UInt64(raw) else {
                return []
            }
            if dropOperation == .on, layers.indices.contains(row), layers[row].isGroup {
                let target = layers[row]
                if target.id == draggedId || isDescendant(target.id, of: draggedId) {
                    return []
                }
                return .move
            }
            // Otherwise present crisp insertion line above a row (or below the final row).
            if dropOperation != .above {
                tableView.setDropRow(row, dropOperation: .above)
            }
            if layers.indices.contains(row), isDescendant(layers[row].id, of: draggedId) {
                return []
            }
            return .move
        }

        func tableView(
            _ tableView: NSTableView,
            acceptDrop info: any NSDraggingInfo,
            row: Int,
            dropOperation: NSTableView.DropOperation
        ) -> Bool {
            guard let raw = info.draggingPasteboard.string(forType: .saierLayerId),
                  let draggedId = UInt64(raw),
                  !layers.isEmpty else {
                return false
            }
            if dropOperation == .on,
               layers.indices.contains(row),
               layers[row].isGroup {
                let target = layers[row]
                guard target.id != draggedId, !isDescendant(target.id, of: draggedId) else { return false }
                return actions.onMoveIntoGroup(draggedId, target.id)
            }
            if row < layers.count {
                let targetId = layers[row].id
                guard targetId != draggedId, !isDescendant(targetId, of: draggedId) else { return false }
                return actions.onReorder(draggedId, targetId, true)
            } else if let last = layers.last {
                guard last.id != draggedId, !isDescendant(last.id, of: draggedId) else { return false }
                return actions.onReorder(draggedId, last.id, false)
            }
            return false
        }

        // MARK: - NSTableViewDelegate

        func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
            guard layers.indices.contains(row) else { return nil }
            let item = layers[row]
            let cell = (tableView.makeView(withIdentifier: LayerTableCellView.cellIdentifier, owner: nil) as? LayerTableCellView)
                ?? LayerTableCellView()
            cell.identifier = LayerTableCellView.cellIdentifier
            cell.configure(
                layer: item,
                thumbnail: thumbnails[item.id],
                thumbnailRev: thumbnailRevs[item.id] ?? 0,
                isZh: isZh,
                preserveRenameField: false,
                onToggleVisible: { [weak self] id, visible in
                    self?.actions.onToggleVisible(id, visible)
                },
                onToggleMultiSelect: { [weak self] id in
                    self?.actions.onToggleMultiSelect(id)
                },
                onToggleLocked: { [weak self] id, locked in
                    self?.actions.onToggleLocked(id, locked)
                },
                onToggleGroupCollapsed: { [weak self] id in
                    self?.actions.onToggleGroupCollapsed(id)
                },
                onCommitRename: { [weak self] id, newName in
                    self?.finishRename(layerId: id, newName: newName)
                },
                onCancelRename: { [weak self] id in
                    self?.cancelRename(layerId: id)
                }
            )
            return cell
        }

        func tableViewSelectionDidChange(_ notification: Notification) {
            guard !isSyncingSelection, let tableView else { return }
            let row = tableView.selectedRow
            guard layers.indices.contains(row) else { return }
            let item = layers[row]
            if !item.isActive {
                actions.onSelect(item.id)
            }
        }

        // MARK: - Inline Rename & Context Menu

        @objc func handleDoubleClick(_ sender: Any?) {
            guard let tableView else { return }
            let clickedRow = tableView.clickedRow
            guard layers.indices.contains(clickedRow) else { return }

            // Ignore double-clicks on trailing visibility button or disclosure chevron.
            if let event = NSApp.currentEvent,
               let cell = tableView.view(atColumn: 0, row: clickedRow, makeIfNecessary: false) as? LayerTableCellView {
                let pt = cell.convert(event.locationInWindow, from: nil)
                if cell.isControlHit(at: pt) {
                    return
                }
            }
            beginRename(atRow: clickedRow)
        }

        func beginRenameSelectedRow() {
            guard let tableView else { return }
            let row = tableView.selectedRow
            if layers.indices.contains(row) {
                beginRename(atRow: row)
            }
        }

        func beginRename(atRow row: Int) {
            guard let tableView, layers.indices.contains(row) else { return }
            let item = layers[row]
            renamingLayerId = item.id
            tableView.scrollRowToVisible(row)
            if let cell = tableView.view(atColumn: 0, row: row, makeIfNecessary: true) as? LayerTableCellView {
                cell.beginInlineRename()
            }
        }

        private func finishRename(layerId: UInt64, newName: String) {
            if renamingLayerId == layerId {
                renamingLayerId = nil
            }
            let trimmed = newName.trimmingCharacters(in: .whitespacesAndNewlines)
            if let current = layers.first(where: { $0.id == layerId }),
               !trimmed.isEmpty,
               trimmed != current.name {
                actions.onRename(layerId, trimmed)
            }
        }

        private func cancelRename(layerId: UInt64) {
            if renamingLayerId == layerId {
                renamingLayerId = nil
            }
        }

        func handleCommandClick(atRow row: Int) {
            guard layers.indices.contains(row) else { return }
            actions.onSelectOpacity(layers[row].id)
        }

        func makeContextMenu(forRow row: Int) -> NSMenu? {
            guard layers.indices.contains(row) else { return nil }
            let item = layers[row]
            let menu = NSMenu()
            menu.autoenablesItems = false

            let selectOpacityItem = NSMenuItem(
                title: L10n.pick(isZh, "载入透明选区 (⌘点击)", "Select Layer Opacity (⌘Click)"),
                action: #selector(contextSelectOpacity(_:)),
                keyEquivalent: ""
            )
            selectOpacityItem.target = self
            selectOpacityItem.representedObject = item.id
            menu.addItem(selectOpacityItem)

            menu.addItem(.separator())

            let renameItem = NSMenuItem(
                title: L10n.pick(isZh, "重命名", "Rename"),
                action: #selector(contextRename(_:)),
                keyEquivalent: ""
            )
            renameItem.target = self
            renameItem.representedObject = row
            menu.addItem(renameItem)

            let dupItem = NSMenuItem(
                title: L10n.pick(isZh, "复制图层", "Duplicate Layer"),
                action: #selector(contextDuplicate(_:)),
                keyEquivalent: ""
            )
            dupItem.target = self
            dupItem.representedObject = item.id
            menu.addItem(dupItem)

            let mergeItem = NSMenuItem(
                title: L10n.pick(isZh, "向下合并", "Merge Down"),
                action: #selector(contextMergeDown(_:)),
                keyEquivalent: ""
            )
            mergeItem.target = self
            mergeItem.representedObject = item.id
            menu.addItem(mergeItem)

            let clearItem = NSMenuItem(
                title: L10n.pick(isZh, "清空图层", "Clear Layer"),
                action: #selector(contextClear(_:)),
                keyEquivalent: ""
            )
            clearItem.target = self
            clearItem.representedObject = item.id
            menu.addItem(clearItem)

            var addedGroupSection = false
            if item.depth > 0 {
                menu.addItem(.separator())
                let unnestItem = NSMenuItem(
                    title: L10n.pick(isZh, "移出图层组", "Move Out of Group"),
                    action: #selector(contextMoveOutOfGroup(_:)),
                    keyEquivalent: ""
                )
                unnestItem.target = self
                unnestItem.representedObject = item.id
                menu.addItem(unnestItem)
                addedGroupSection = true
            }

            let eligibleGroups = layers.filter { grp in
                grp.isGroup && grp.id != item.id && item.parentId != grp.id && !isDescendant(grp.id, of: item.id)
            }
            if eligibleGroups.count == 1, let grp = eligibleGroups.first {
                if !addedGroupSection {
                    menu.addItem(.separator())
                }
                let nestItem = NSMenuItem(
                    title: L10n.pick(isZh, "移入图层组「\(grp.name)」", "Move Into Group \"\(grp.name)\""),
                    action: #selector(contextMoveIntoGroup(_:)),
                    keyEquivalent: ""
                )
                nestItem.target = self
                nestItem.representedObject = (item.id, grp.id)
                menu.addItem(nestItem)
            } else if eligibleGroups.count > 1 {
                if !addedGroupSection {
                    menu.addItem(.separator())
                }
                let nestParentItem = NSMenuItem(
                    title: L10n.pick(isZh, "移入图层组", "Move Into Group"),
                    action: nil,
                    keyEquivalent: ""
                )
                let submenu = NSMenu()
                submenu.autoenablesItems = false
                for grp in eligibleGroups {
                    let grpItem = NSMenuItem(
                        title: grp.name,
                        action: #selector(contextMoveIntoGroup(_:)),
                        keyEquivalent: ""
                    )
                    grpItem.target = self
                    grpItem.representedObject = (item.id, grp.id)
                    submenu.addItem(grpItem)
                }
                nestParentItem.submenu = submenu
                menu.addItem(nestParentItem)
            }

            menu.addItem(.separator())

            let deleteItem = NSMenuItem(
                title: L10n.pick(isZh, "删除图层", "Delete Layer"),
                action: #selector(contextDelete(_:)),
                keyEquivalent: ""
            )
            deleteItem.target = self
            deleteItem.representedObject = item.id
            menu.addItem(deleteItem)

            return menu
        }

        @objc private func contextSelectOpacity(_ sender: NSMenuItem) {
            if let id = sender.representedObject as? UInt64 {
                actions.onSelectOpacity(id)
            }
        }

        @objc private func contextRename(_ sender: NSMenuItem) {
            if let row = sender.representedObject as? Int {
                beginRename(atRow: row)
            }
        }

        @objc private func contextDuplicate(_ sender: NSMenuItem) {
            if let id = sender.representedObject as? UInt64 {
                actions.onDuplicate(id)
            }
        }

        @objc private func contextMergeDown(_ sender: NSMenuItem) {
            if let id = sender.representedObject as? UInt64 {
                actions.onMergeDown(id)
            }
        }

        @objc private func contextClear(_ sender: NSMenuItem) {
            if let id = sender.representedObject as? UInt64 {
                actions.onClear(id)
            }
        }

        @objc private func contextMoveOutOfGroup(_ sender: NSMenuItem) {
            if let id = sender.representedObject as? UInt64 {
                _ = actions.onMoveOutOfGroup(id)
            }
        }

        @objc private func contextMoveIntoGroup(_ sender: NSMenuItem) {
            if let pair = sender.representedObject as? (UInt64, UInt64) {
                _ = actions.onMoveIntoGroup(pair.0, pair.1)
            }
        }

        @objc private func contextDelete(_ sender: NSMenuItem) {
            if let id = sender.representedObject as? UInt64 {
                actions.onDelete(id)
            }
        }
    }
}

// MARK: - NSTableView Subclass (Keyboard & Context Menu)

@MainActor
final class LayerOutlineTableView: NSTableView {
    weak var coordinator: NativeLayerOutlineView.Coordinator?

    override func mouseDown(with event: NSEvent) {
        if event.modifierFlags.contains(.command) {
            let pt = convert(event.locationInWindow, from: nil)
            let row = self.row(at: pt)
            if row >= 0, let coordinator {
                coordinator.handleCommandClick(atRow: row)
                return
            }
        }
        super.mouseDown(with: event)
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        let pt = convert(event.locationInWindow, from: nil)
        let row = self.row(at: pt)
        guard row >= 0 else { return nil }
        return coordinator?.makeContextMenu(forRow: row)
    }

    override func keyDown(with event: NSEvent) {
        // Return / Enter starts inline rename for the active layer.
        if event.keyCode == 36 || event.keyCode == 76 {
            coordinator?.beginRenameSelectedRow()
            return
        }
        // Escape yields focus cleanly back to the window/canvas so painting shortcuts work immediately.
        if event.keyCode == 53 {
            window?.makeFirstResponder(nil)
            return
        }
        super.keyDown(with: event)
    }
}

// MARK: - GPU-Composited Layer Thumbnail View

@MainActor
private final class LayerThumbnailView: NSView {
    private let imageLayer = CALayer()
    private let symbolView = NSImageView()
    private var lastThumbnailRev: UInt64 = .max
    private var lastPlaceholderSymbol: String? = nil

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.cornerRadius = 5
        layer?.cornerCurve = .continuous
        layer?.masksToBounds = true
        layer?.borderWidth = 0.5

        imageLayer.contentsGravity = .resizeAspect
        imageLayer.magnificationFilter = .linear
        imageLayer.minificationFilter = .trilinear
        imageLayer.actions = [
            "contents": NSNull(),
            "bounds": NSNull(),
            "position": NSNull(),
        ]
        layer?.addSublayer(imageLayer)

        symbolView.translatesAutoresizingMaskIntoConstraints = false
        symbolView.imageScaling = .scaleProportionallyDown
        symbolView.isHidden = true
        addSubview(symbolView)
        NSLayoutConstraint.activate([
            symbolView.centerXAnchor.constraint(equalTo: centerXAnchor),
            symbolView.centerYAnchor.constraint(equalTo: centerYAnchor),
            symbolView.widthAnchor.constraint(equalToConstant: 15),
            symbolView.heightAnchor.constraint(equalToConstant: 15),
        ])

        updateAppearanceColors(emphasized: false)
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    override func layout() {
        super.layout()
        imageLayer.frame = bounds
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        updateAppearanceColors(emphasized: currentEmphasized)
    }

    private var currentEmphasized = false

    func updateAppearanceColors(emphasized: Bool) {
        currentEmphasized = emphasized
        let isDark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
        layer?.backgroundColor = CheckerboardPatternCache.nsColor(cellSize: 4, isDark: isDark).cgColor
        layer?.borderColor = (emphasized
            ? NSColor.white.withAlphaComponent(0.28)
            : NSColor.labelColor.withAlphaComponent(0.14)).cgColor
        symbolView.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(0.88)
            : .secondaryLabelColor
    }

    func update(thumbnail: CGImage?, thumbnailRev: UInt64, placeholderSymbol: String?) {
        if let thumbnail {
            if lastThumbnailRev != thumbnailRev || imageLayer.contents == nil {
                imageLayer.contents = thumbnail
                lastThumbnailRev = thumbnailRev
            }
            imageLayer.isHidden = false
            symbolView.isHidden = true
            lastPlaceholderSymbol = nil
        } else {
            imageLayer.contents = nil
            imageLayer.isHidden = true
            lastThumbnailRev = .max
            if let placeholderSymbol {
                if lastPlaceholderSymbol != placeholderSymbol {
                    let config = NSImage.SymbolConfiguration(pointSize: 12.5, weight: .regular)
                    symbolView.image = NSImage(systemSymbolName: placeholderSymbol, accessibilityDescription: nil)?
                        .withSymbolConfiguration(config)
                    lastPlaceholderSymbol = placeholderSymbol
                }
                symbolView.isHidden = false
            } else {
                symbolView.isHidden = true
                lastPlaceholderSymbol = nil
            }
        }
    }
}

// MARK: - Pooled Pure-AppKit Layer Cell

@MainActor
private final class LayerTableCellView: NSTableCellView, NSTextFieldDelegate {
    static let columnIdentifier = NSUserInterfaceItemIdentifier("saier.layer.column")
    static let cellIdentifier = NSUserInterfaceItemIdentifier("saier.layer.cell")

    private let contentStack = NSStackView()
    private let indentSpacer = NSView()
    private var indentWidthConstraint: NSLayoutConstraint!
    private let indentGuideView = NSView()
    private let disclosureButton = NSButton()
    private let clippingIcon = NSImageView()
    private let thumbnailView = LayerThumbnailView()

    private let textColumn = NSStackView()
    private let titleRow = NSStackView()
    private let nameField = NSTextField(labelWithString: "")
    private let lockBadge = NSImageView()
    private let maskBadge = NSImageView()
    private let wetBadge = NSImageView()
    private let impastoBadge = NSImageView()
    private let detailField = NSTextField(labelWithString: "")
    private let toggleStack = NSStackView()
    private let visibilityButton = NSButton()
    private let targetToggleButton = NSButton()

    private var layerId: UInt64 = 0
    private var layerVisible: Bool = true
    private var layerLocked: Bool = false
    private var layerIsActive: Bool = false
    private var layerIsSelected: Bool = false
    private var layerIsGroup: Bool = false
    private var layerBlendMode: String = "normal"
    private var layerOpacity: Float = 1.0
    private var layerKind: String = ""
    private var layerIsZh: Bool = true
    private var layerEditingMask: Bool = false
    private var layerOriginalName: String = ""
    private(set) var isRenaming: Bool = false
    private var cancellingRename: Bool = false

    private var onToggleVisible: ((UInt64, Bool) -> Void)?
    private var onToggleMultiSelect: ((UInt64) -> Void)?
    private var onToggleLocked: ((UInt64, Bool) -> Void)?
    private var onToggleGroupCollapsed: ((UInt64) -> Void)?
    private var onCommitRename: ((UInt64, String) -> Void)?
    private var onCancelRename: ((UInt64) -> Void)?

    private static let regularNameFont = NSFont.systemFont(ofSize: 12.5, weight: .regular)
    private static let activeNameFont = NSFont.systemFont(ofSize: 12.5, weight: .semibold)
    private static let detailFont = NSFont.monospacedDigitSystemFont(ofSize: 10.5, weight: .regular)

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setupHierarchy()
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) is not supported")
    }

    private func setupHierarchy() {
        indentSpacer.translatesAutoresizingMaskIntoConstraints = false
        indentWidthConstraint = indentSpacer.widthAnchor.constraint(equalToConstant: 0)
        indentWidthConstraint.isActive = true

        indentGuideView.translatesAutoresizingMaskIntoConstraints = false
        indentGuideView.wantsLayer = true
        indentGuideView.layer?.cornerRadius = 0.75
        indentGuideView.isHidden = true
        NSLayoutConstraint.activate([
            indentGuideView.widthAnchor.constraint(equalToConstant: 1.5),
            indentGuideView.heightAnchor.constraint(equalToConstant: 28),
        ])

        wantsLayer = true
        layer?.cornerRadius = 5

        disclosureButton.translatesAutoresizingMaskIntoConstraints = false
        disclosureButton.isBordered = false
        disclosureButton.bezelStyle = .inline
        disclosureButton.imagePosition = .imageOnly
        disclosureButton.focusRingType = .none
        disclosureButton.target = self
        disclosureButton.action = #selector(handleDisclosureClick)
        NSLayoutConstraint.activate([
            disclosureButton.widthAnchor.constraint(equalToConstant: 14),
            disclosureButton.heightAnchor.constraint(equalToConstant: 16),
        ])

        clippingIcon.translatesAutoresizingMaskIntoConstraints = false
        clippingIcon.image = NSImage(
            systemSymbolName: "arrow.turn.down.right",
            accessibilityDescription: nil
        )?.withSymbolConfiguration(.init(pointSize: 10, weight: .medium))
        NSLayoutConstraint.activate([
            clippingIcon.widthAnchor.constraint(equalToConstant: 12),
            clippingIcon.heightAnchor.constraint(equalToConstant: 12),
        ])

        thumbnailView.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            thumbnailView.widthAnchor.constraint(equalToConstant: 32),
            thumbnailView.heightAnchor.constraint(equalToConstant: 32),
        ])

        nameField.translatesAutoresizingMaskIntoConstraints = false
        nameField.font = Self.regularNameFont
        nameField.lineBreakMode = .byTruncatingTail
        nameField.maximumNumberOfLines = 1
        nameField.cell?.usesSingleLineMode = true
        nameField.isEditable = false
        nameField.isSelectable = false
        nameField.isBezeled = false
        nameField.drawsBackground = false
        nameField.focusRingType = .default
        nameField.delegate = self
        nameField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        nameField.setContentHuggingPriority(.defaultHigh, for: .horizontal)

        configureBadge(lockBadge, symbol: "lock.fill", pointSize: 9)
        configureBadge(maskBadge, symbol: "circle.square", pointSize: 9.5)
        configureBadge(wetBadge, symbol: "drop.fill", pointSize: 8.5)
        configureBadge(impastoBadge, symbol: "square.stack.3d.up.fill", pointSize: 8.5)

        let titleTrailingSpacer = NSView()
        titleTrailingSpacer.translatesAutoresizingMaskIntoConstraints = false
        titleTrailingSpacer.setContentHuggingPriority(.fittingSizeCompression, for: .horizontal)
        titleTrailingSpacer.setContentCompressionResistancePriority(.fittingSizeCompression, for: .horizontal)

        titleRow.orientation = .horizontal
        titleRow.alignment = .centerY
        titleRow.spacing = 4
        titleRow.addArrangedSubview(nameField)
        titleRow.addArrangedSubview(lockBadge)
        titleRow.addArrangedSubview(maskBadge)
        titleRow.addArrangedSubview(wetBadge)
        titleRow.addArrangedSubview(impastoBadge)
        titleRow.addArrangedSubview(titleTrailingSpacer)

        detailField.translatesAutoresizingMaskIntoConstraints = false
        detailField.font = Self.detailFont
        detailField.lineBreakMode = .byTruncatingTail
        detailField.maximumNumberOfLines = 1
        detailField.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)

        textColumn.orientation = .vertical
        textColumn.alignment = .leading
        textColumn.spacing = 1.5
        textColumn.translatesAutoresizingMaskIntoConstraints = false
        textColumn.addArrangedSubview(titleRow)
        textColumn.addArrangedSubview(detailField)
        textColumn.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        textColumn.setContentHuggingPriority(.defaultLow, for: .horizontal)

        visibilityButton.translatesAutoresizingMaskIntoConstraints = false
        visibilityButton.isBordered = false
        visibilityButton.bezelStyle = .inline
        visibilityButton.imagePosition = .imageOnly
        visibilityButton.focusRingType = .none
        visibilityButton.wantsLayer = true
        visibilityButton.layer?.cornerRadius = 3
        visibilityButton.layer?.borderWidth = 0.75
        visibilityButton.target = self
        visibilityButton.action = #selector(handleVisibilityClick)
        NSLayoutConstraint.activate([
            visibilityButton.widthAnchor.constraint(equalToConstant: 18),
            visibilityButton.heightAnchor.constraint(equalToConstant: 17),
        ])

        targetToggleButton.translatesAutoresizingMaskIntoConstraints = false
        targetToggleButton.isBordered = false
        targetToggleButton.bezelStyle = .inline
        targetToggleButton.imagePosition = .imageOnly
        targetToggleButton.focusRingType = .none
        targetToggleButton.wantsLayer = true
        targetToggleButton.layer?.cornerRadius = 3
        targetToggleButton.layer?.borderWidth = 0.75
        targetToggleButton.target = self
        targetToggleButton.action = #selector(handleTargetToggleClick)
        NSLayoutConstraint.activate([
            targetToggleButton.widthAnchor.constraint(equalToConstant: 18),
            targetToggleButton.heightAnchor.constraint(equalToConstant: 17),
        ])

        toggleStack.orientation = .vertical
        toggleStack.alignment = .centerX
        toggleStack.spacing = 2
        toggleStack.translatesAutoresizingMaskIntoConstraints = false
        toggleStack.addArrangedSubview(visibilityButton)
        toggleStack.addArrangedSubview(targetToggleButton)

        contentStack.orientation = .horizontal
        contentStack.alignment = .centerY
        contentStack.spacing = 6
        contentStack.translatesAutoresizingMaskIntoConstraints = false
        contentStack.addArrangedSubview(indentSpacer)
        contentStack.addArrangedSubview(indentGuideView)
        contentStack.addArrangedSubview(toggleStack)
        contentStack.addArrangedSubview(disclosureButton)
        contentStack.addArrangedSubview(clippingIcon)
        contentStack.addArrangedSubview(thumbnailView)
        contentStack.addArrangedSubview(textColumn)

        addSubview(contentStack)

        NSLayoutConstraint.activate([
            contentStack.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4),
            contentStack.centerYAnchor.constraint(equalTo: centerYAnchor),
            contentStack.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
        ])
    }

    private func configureBadge(_ view: NSImageView, symbol: String, pointSize: CGFloat) {
        view.translatesAutoresizingMaskIntoConstraints = false
        view.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
            .withSymbolConfiguration(.init(pointSize: pointSize, weight: .medium))
        view.isHidden = true
        view.setContentHuggingPriority(.required, for: .horizontal)
        view.setContentCompressionResistancePriority(.required, for: .horizontal)
    }

    override var backgroundStyle: NSView.BackgroundStyle {
        didSet {
            applyAppearanceForBackgroundStyle()
        }
    }

    func isControlHit(at pointInCell: NSPoint) -> Bool {
        let visRect = visibilityButton.convert(visibilityButton.bounds, to: self)
        if visRect.insetBy(dx: -3, dy: -2).contains(pointInCell) {
            return true
        }
        let tgtRect = targetToggleButton.convert(targetToggleButton.bounds, to: self)
        if tgtRect.insetBy(dx: -3, dy: -2).contains(pointInCell) {
            return true
        }
        if !disclosureButton.isHidden {
            let rect = disclosureButton.convert(disclosureButton.bounds, to: self)
            if rect.insetBy(dx: -4, dy: -4).contains(pointInCell) {
                return true
            }
        }
        return false
    }

    func configure(
        layer: MacLayerItem,
        thumbnail: CGImage?,
        thumbnailRev: UInt64,
        isZh: Bool,
        preserveRenameField: Bool,
        onToggleVisible: @escaping (UInt64, Bool) -> Void,
        onToggleMultiSelect: @escaping (UInt64) -> Void,
        onToggleLocked: @escaping (UInt64, Bool) -> Void,
        onToggleGroupCollapsed: @escaping (UInt64) -> Void,
        onCommitRename: @escaping (UInt64, String) -> Void,
        onCancelRename: @escaping (UInt64) -> Void
    ) {
        layerId = layer.id
        layerVisible = layer.visible
        layerLocked = layer.locked
        layerIsActive = layer.isActive
        layerIsSelected = layer.isSelected
        layerIsGroup = layer.isGroup
        layerBlendMode = layer.blendMode
        layerOpacity = layer.opacity
        layerKind = layer.kind
        layerIsZh = isZh
        layerEditingMask = layer.editingMask
        layerOriginalName = layer.name
        self.onToggleVisible = onToggleVisible
        self.onToggleMultiSelect = onToggleMultiSelect
        self.onToggleLocked = onToggleLocked
        self.onToggleGroupCollapsed = onToggleGroupCollapsed
        self.onCommitRename = onCommitRename
        self.onCancelRename = onCancelRename

        let indent = CGFloat(layer.depth) * 14.0
        indentWidthConstraint.constant = indent
        indentSpacer.isHidden = (layer.depth == 0)
        indentGuideView.isHidden = (layer.depth == 0)

        if layer.isGroup {
            disclosureButton.isHidden = false
            clippingIcon.isHidden = true
            let symbol = layer.collapsed ? "chevron.right" : "chevron.down"
            disclosureButton.image = NSImage(systemSymbolName: symbol, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 9.5, weight: .semibold))
        } else if layer.clippingMask {
            disclosureButton.isHidden = true
            clippingIcon.isHidden = false
        } else {
            disclosureButton.isHidden = true
            clippingIcon.isHidden = true
        }

        let placeholderSymbol: String? = if layer.isGroup {
            "folder"
        } else if layer.isAdjustment {
            "slider.horizontal.3"
        } else if layer.kindId == "ruler" {
            "ruler"
        } else {
            nil
        }
        thumbnailView.update(thumbnail: thumbnail, thumbnailRev: thumbnailRev, placeholderSymbol: placeholderSymbol)

        if !preserveRenameField {
            if isRenaming {
                exitRenamePresentation(restoreOriginal: false)
            }
            if nameField.stringValue != layer.name {
                nameField.stringValue = layer.name
            }
        }
        nameField.font = (layer.isActive || layer.isGroup) ? Self.activeNameFont : Self.regularNameFont
        nameField.toolTip = layer.name

        lockBadge.isHidden = !layer.lockAlpha
        maskBadge.isHidden = !layer.hasMask
        if layer.hasMask {
            let maskSym = layer.editingMask ? "square.dashed.inset.filled" : "circle.square"
            maskBadge.image = NSImage(systemSymbolName: maskSym, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 9.5, weight: .medium))
        }
        wetBadge.isHidden = !layer.hasWetMedia
        wetBadge.toolTip = L10n.pick(isZh, "未干水彩", "Wet")
        impastoBadge.isHidden = !layer.hasImpastoMedia
        impastoBadge.toolTip = L10n.pick(isZh, "含厚涂浮雕", "Impasto")

        let pct = Int((layer.opacity * 100.0).rounded())
        let detailText = "\(Self.localizedBlendMode(layer.blendMode, isZh: isZh)) · \(pct)% · \(layer.kind)"
        if detailField.stringValue != detailText {
            detailField.stringValue = detailText
        }

        visibilityButton.image = layer.visible
            ? NSImage(systemSymbolName: "eye", accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 9.5, weight: .regular))
            : nil
        visibilityButton.toolTip = layer.visible
            ? L10n.pick(isZh, "隐藏图层", "Hide Layer")
            : L10n.pick(isZh, "显示图层", "Show Layer")
        visibilityButton.setAccessibilityLabel(visibilityButton.toolTip)

        let targetSymbol: String? = if layer.locked {
            "lock.fill"
        } else if layer.isActive {
            "pencil"
        } else if layer.isSelected {
            "checkmark"
        } else {
            nil
        }
        targetToggleButton.image = targetSymbol.flatMap {
            NSImage(systemSymbolName: $0, accessibilityDescription: nil)?
                .withSymbolConfiguration(.init(pointSize: 9.0, weight: .medium))
        }
        targetToggleButton.toolTip = if layer.locked {
            L10n.pick(isZh, "已锁定 · 点击解锁", "Locked · Click to unlock")
        } else if layer.isActive {
            L10n.pick(isZh, "当前编辑图层（点击切换多选）", "Active edit layer (click to toggle multi-select)")
        } else if layer.isSelected {
            L10n.pick(isZh, "已多选 · 点击取消", "Multi-selected · Click to remove")
        } else {
            L10n.pick(isZh, "点击加入多选图层", "Click to add to multi-selection")
        }
        targetToggleButton.setAccessibilityLabel(targetToggleButton.toolTip)

        // Subtly dim hidden row content while keeping the dual icon toggles crisp and accessible.
        let dimAlpha: CGFloat = layer.visible ? 1.0 : 0.48
        thumbnailView.alphaValue = dimAlpha
        textColumn.alphaValue = dimAlpha
        contentStack.alphaValue = 1.0

        setAccessibilityElement(false)
        nameField.setAccessibilityLabel(layer.name)
        detailField.setAccessibilityLabel(detailText)

        applyAppearanceForBackgroundStyle()
    }

    private static func localizedBlendMode(_ mode: String, isZh: Bool) -> String {
        switch mode {
        case "normal": return isZh ? "正常" : "Normal"
        case "multiply": return isZh ? "正片叠底" : "Multiply"
        case "screen": return isZh ? "滤色" : "Screen"
        case "overlay": return isZh ? "叠加" : "Overlay"
        case "add_glow": return isZh ? "发光" : "Add (Glow)"
        case "darken": return isZh ? "变暗" : "Darken"
        case "lighten": return isZh ? "变亮" : "Lighten"
        default: return mode
        }
    }

    private func applyAppearanceForBackgroundStyle() {
        let emphasized = (backgroundStyle == .emphasized)
        layer?.backgroundColor = (layerIsGroup && !emphasized)
            ? NSColor.quaternaryLabelColor.withAlphaComponent(0.18).cgColor
            : NSColor.clear.cgColor
        indentGuideView.layer?.backgroundColor = emphasized
            ? NSColor.white.withAlphaComponent(0.35).cgColor
            : NSColor.separatorColor.withAlphaComponent(0.75).cgColor

        if !isRenaming {
            nameField.textColor = emphasized ? .white : .labelColor
        } else {
            nameField.textColor = .labelColor
        }

        let mutedColor = emphasized
            ? NSColor.white.withAlphaComponent(0.78)
            : .secondaryLabelColor
        let blendColor: NSColor = if layerBlendMode != "normal" {
            emphasized ? NSColor.white.withAlphaComponent(0.95) : .systemPurple
        } else {
            mutedColor
        }
        let opacityColor: NSColor = if layerOpacity < 0.995 {
            emphasized ? NSColor.white.withAlphaComponent(0.95) : .systemTeal
        } else {
            mutedColor
        }
        let pct = Int((layerOpacity * 100.0).rounded())
        let detailAttr = NSMutableAttributedString()
        detailAttr.append(NSAttributedString(
            string: Self.localizedBlendMode(layerBlendMode, isZh: layerIsZh),
            attributes: [.font: Self.detailFont, .foregroundColor: blendColor]
        ))
        detailAttr.append(NSAttributedString(
            string: " · ",
            attributes: [.font: Self.detailFont, .foregroundColor: mutedColor]
        ))
        detailAttr.append(NSAttributedString(
            string: "\(pct)%",
            attributes: [.font: Self.detailFont, .foregroundColor: opacityColor]
        ))
        detailAttr.append(NSAttributedString(
            string: " · \(layerKind)",
            attributes: [.font: Self.detailFont, .foregroundColor: mutedColor]
        ))
        detailField.attributedStringValue = detailAttr
        disclosureButton.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(0.85)
            : .secondaryLabelColor
        clippingIcon.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(0.82)
            : .secondaryLabelColor
        lockBadge.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(0.85)
            : .secondaryLabelColor
        maskBadge.contentTintColor = emphasized
            ? .white
            : (layerEditingMask ? .controlAccentColor : .secondaryLabelColor)
        wetBadge.contentTintColor = emphasized ? .white : .controlAccentColor
        impastoBadge.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(0.85)
            : .secondaryLabelColor
        let boxBorder = emphasized
            ? NSColor.white.withAlphaComponent(0.38).cgColor
            : NSColor.separatorColor.withAlphaComponent(0.85).cgColor
        let boxBg = emphasized
            ? NSColor.white.withAlphaComponent(0.14).cgColor
            : NSColor.controlBackgroundColor.withAlphaComponent(0.8).cgColor
        visibilityButton.layer?.borderColor = boxBorder
        visibilityButton.layer?.backgroundColor = boxBg
        targetToggleButton.layer?.borderColor = boxBorder
        targetToggleButton.layer?.backgroundColor = (layerIsActive || layerIsSelected) && !layerLocked && !emphasized
            ? NSColor.controlAccentColor.withAlphaComponent(0.18).cgColor
            : boxBg
        visibilityButton.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(layerVisible ? 0.94 : 0.58)
            : (layerVisible
                ? NSColor.labelColor.withAlphaComponent(0.82)
                : NSColor.secondaryLabelColor.withAlphaComponent(0.42))
        targetToggleButton.contentTintColor = emphasized
            ? NSColor.white.withAlphaComponent(0.94)
            : (layerLocked ? NSColor.labelColor.withAlphaComponent(0.82) : NSColor.controlAccentColor)
        thumbnailView.updateAppearanceColors(emphasized: emphasized)
    }

    // MARK: - Inline Rename

    func beginInlineRename() {
        guard !isRenaming else { return }
        isRenaming = true
        cancellingRename = false
        nameField.setContentHuggingPriority(.defaultLow, for: .horizontal)
        nameField.isEditable = true
        nameField.isSelectable = true
        nameField.isBezeled = true
        nameField.bezelStyle = .roundedBezel
        nameField.drawsBackground = true
        nameField.backgroundColor = .textBackgroundColor
        nameField.textColor = .labelColor
        nameField.stringValue = layerOriginalName
        window?.makeFirstResponder(nameField)
        nameField.currentEditor()?.selectAll(nil)
    }

    private func exitRenamePresentation(restoreOriginal: Bool) {
        isRenaming = false
        nameField.setContentHuggingPriority(.defaultHigh, for: .horizontal)
        nameField.isEditable = false
        nameField.isSelectable = false
        nameField.isBezeled = false
        nameField.drawsBackground = false
        if restoreOriginal {
            nameField.stringValue = layerOriginalName
        }
        applyAppearanceForBackgroundStyle()
    }

    func control(_ control: NSControl, textView: NSTextView, doCommandBy commandSelector: Selector) -> Bool {
        if commandSelector == #selector(NSResponder.cancelOperation(_:)) {
            cancellingRename = true
            exitRenamePresentation(restoreOriginal: true)
            onCancelRename?(layerId)
            window?.makeFirstResponder(enclosingTableView())
            return true
        }
        if commandSelector == #selector(NSResponder.insertNewline(_:)) {
            let committed = nameField.stringValue
            exitRenamePresentation(restoreOriginal: false)
            onCommitRename?(layerId, committed)
            window?.makeFirstResponder(enclosingTableView())
            return true
        }
        return false
    }

    func controlTextDidEndEditing(_ obj: Notification) {
        guard isRenaming else { return }
        if cancellingRename {
            cancellingRename = false
            return
        }
        let committed = nameField.stringValue
        exitRenamePresentation(restoreOriginal: false)
        onCommitRename?(layerId, committed)
    }

    private func enclosingTableView() -> NSTableView? {
        var cur = superview
        while let v = cur {
            if let tv = v as? NSTableView { return tv }
            cur = v.superview
        }
        return nil
    }

    // MARK: - Control Actions

    @objc private func handleVisibilityClick() {
        onToggleVisible?(layerId, !layerVisible)
    }

    @objc private func handleTargetToggleClick() {
        if layerLocked {
            onToggleLocked?(layerId, false)
        } else {
            onToggleMultiSelect?(layerId)
        }
    }

    @objc private func handleDisclosureClick() {
        onToggleGroupCollapsed?(layerId)
    }
}
