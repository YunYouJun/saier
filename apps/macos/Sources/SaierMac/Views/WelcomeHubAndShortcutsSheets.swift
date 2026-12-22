import AppKit
import SwiftUI

/// Native macOS Welcome Hub sheet migrating WinUI 3 WelcomeHubDialog parity:
/// quick canvas presets, crash recovery, searchable recent artworks, missing-file relocate, and reveal folder.
struct WelcomeHubSheet: View {
    var model: StudioModel

    @Environment(\.dismiss) private var dismiss
    @State private var searchText = ""

    private let presets: [(String, String, UInt32, UInt32)] = [
        ("1024×1024", "1024×1024", 1024, 1024),
        ("2048×2048", "2048×2048", 2048, 2048),
        ("A4 竖版", "A4 Portrait", 2480, 3508),
        ("2K 横版", "2K Landscape", 2560, 1440),
    ]

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filteredRecent = snap.recentArtworks.filter { item in
            query.isEmpty
                || item.title.lowercased().contains(query)
                || item.path.lowercased().contains(query)
        }

        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(L10n.pick(isZh, "欢迎中心与最近画稿", "Welcome Hub & Recent Artworks"))
                    .font(MacTypography.panelTitle)
                Spacer()
                Button(L10n.pick(isZh, "打开本地文件…", "Open File…")) {
                    dismiss()
                    model.openProjectPanel()
                }
                .controlSize(.small)
            }
            .padding(.horizontal, MacSpacing.lg)
            .padding(.top, MacSpacing.lg)
            .padding(.bottom, MacSpacing.sm)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: MacSpacing.md) {
                    VStack(alignment: .leading, spacing: MacSpacing.xs) {
                        Text(L10n.pick(isZh, "快速新建画布", "Quick Start Canvas"))
                            .font(MacTypography.sectionHeader)
                            .foregroundStyle(.secondary)
                        HStack(spacing: MacSpacing.xs) {
                            ForEach(presets, id: \.1) { preset in
                                Button(L10n.pick(isZh, preset.0, preset.1)) {
                                    model.newDocumentTab(width: preset.2, height: preset.3)
                                    dismiss()
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                            }
                            Spacer()
                            Button(L10n.pick(isZh, "制品模板…", "Print Templates…")) {
                                dismiss()
                                model.showNewCanvasTemplateSheet = true
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.small)
                        }
                    }

                    if !snap.recoveryItems.isEmpty {
                        VStack(alignment: .leading, spacing: MacSpacing.xs) {
                            Text(L10n.pick(isZh, "发现可恢复草稿", "Crash Recovery Drafts"))
                                .font(MacTypography.sectionHeader)
                                .foregroundStyle(MacSurfaceRole.statusWarning)
                            ForEach(snap.recoveryItems) { item in
                                HStack(spacing: MacSpacing.sm) {
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(item.title)
                                            .font(MacTypography.controlStrong)
                                        Text("\(item.canvasWidth)×\(item.canvasHeight)")
                                            .font(MacTypography.monoValue)
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer()
                                    Button(L10n.pick(isZh, "丢弃", "Discard"), role: .destructive) {
                                        model.discardRecoveryItem(id: item.id)
                                    }
                                    .controlSize(.small)
                                    Button(L10n.pick(isZh, "恢复", "Restore")) {
                                        model.restoreRecoveryItem(id: item.id)
                                        dismiss()
                                    }
                                    .buttonStyle(.borderedProminent)
                                    .controlSize(.small)
                                }
                                .padding(MacSpacing.sm)
                                .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.sm))
                            }
                        }
                    }

                    VStack(alignment: .leading, spacing: MacSpacing.xs) {
                        HStack {
                            Text("\(L10n.pick(isZh, "最近画稿", "Recent Artworks")) (\(snap.recentArtworks.count))")
                                .font(MacTypography.sectionHeader)
                                .foregroundStyle(.secondary)
                            Spacer()
                            if snap.recentArtworks.contains(where: { !$0.exists }) {
                                Button(L10n.pick(isZh, "清理失效", "Prune Missing")) {
                                    model.pruneMissingRecentArtworks()
                                }
                                .controlSize(.mini)
                            }
                            if snap.recentArtworks.contains(where: { !$0.pinned }) {
                                Button(L10n.pick(isZh, "清空未置顶", "Clear Unpinned")) {
                                    model.clearRecentArtworks()
                                }
                                .controlSize(.mini)
                            }
                        }

                        TextField(
                            L10n.pick(isZh, "搜索画稿标题或路径…", "Search title or path…"),
                            text: $searchText
                        )
                        .textFieldStyle(.roundedBorder)

                        if filteredRecent.isEmpty {
                            Text(L10n.pick(isZh, "暂无匹配的画稿记录", "No matching recent artworks"))
                                .font(MacTypography.caption)
                                .foregroundStyle(.secondary)
                                .padding(.vertical, MacSpacing.md)
                        } else {
                            ForEach(filteredRecent) { entry in
                                recentArtworkRow(entry: entry, isZh: isZh)
                            }
                        }
                    }
                }
                .padding(MacSpacing.lg)
            }
            .frame(maxHeight: 460)

            Divider()

            HStack {
                Spacer()
                Button(L10n.pick(isZh, "关闭", "Close")) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
            }
            .padding(MacSpacing.md)
        }
        .frame(width: 560)
        .preferredColorScheme(model.preferredColorScheme)
    }

    @ViewBuilder
    private func recentArtworkRow(entry: MacRecentArtwork, isZh: Bool) -> some View {
        HStack(spacing: MacSpacing.sm) {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: MacSpacing.xs) {
                    Text(entry.exists
                         ? entry.title
                         : "\(entry.title) (\(L10n.pick(isZh, "文件已移动", "Missing")))")
                        .font(MacTypography.controlStrong)
                        .foregroundStyle(entry.exists ? Color.primary : MacSurfaceRole.statusWarning)
                        .lineLimit(1)
                    Text(entry.formatBadge)
                        .font(MacTypography.micro)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(.quaternary.opacity(0.6), in: Capsule())
                }
                Text(entry.path)
                    .font(MacTypography.monoCode)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.middle)
            }

            Spacer(minLength: 4)

            if entry.exists {
                Button(L10n.pick(isZh, "显示", "Reveal")) {
                    NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: entry.path)])
                }
                .controlSize(.small)
                Button(L10n.pick(isZh, "打开", "Open")) {
                    model.openRecentArtwork(path: entry.path)
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            } else {
                if let parentDir = entry.parentDir, entry.parentExists == true {
                    Button(L10n.pick(isZh, "打开目录", "Open Folder")) {
                        NSWorkspace.shared.open(URL(fileURLWithPath: parentDir))
                    }
                    .controlSize(.small)
                }
                Button(L10n.pick(isZh, "重新定位…", "Relocate…")) {
                    model.relocateRecentArtworkPanel(entry: entry)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }
        }
        .padding(MacSpacing.sm)
        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.sm))
    }
}

/// Native macOS searchable Keyboard Shortcuts Reference sheet migrating WinUI 3 ShortcutsDialog parity.
struct ShortcutsReferenceSheet: View {
    var registry: WorkspaceRegistry
    var model: StudioModel

    @Environment(\.dismiss) private var dismiss
    @State private var searchText = ""

    private let keymaps: [(String, String, String)] = [
        ("saier", "云绘默认 (Saier)", "Saier Default"),
        ("sai2", "PaintTool SAI 2", "PaintTool SAI 2"),
        ("csp", "Clip Studio Paint", "Clip Studio Paint"),
        ("photoshop", "Adobe Photoshop", "Adobe Photoshop"),
    ]

    private var coreCommands: [(String, String, String)] {
        [
            ("撤销", "Undo", "⌘Z"),
            ("重做", "Redo", "⇧⌘Z"),
            ("新建画布", "New Canvas", "⌘N"),
            ("打开 / 导入", "Open / Import", "⌘O"),
            ("保存工程", "Save Project", "⌘S"),
            ("导出 PSD", "Export PSD", "⇧⌘E"),
            ("自由变换", "Free Transform", "⌘T"),
            ("全选", "Select All", "⌘A"),
            ("取消选区", "Deselect", "⌘D"),
            ("操作助手", "Operation Assistant", "⌘K"),
            ("滤镜与调色", "Filters & Adjustments", "⌘U"),
            ("放大 / 缩小", "Zoom In / Out", "⌘+ / ⌘-"),
            ("实际像素 100%", "Actual Pixels (100%)", "⌘0"),
            ("适应屏幕居中", "Fit to Window", "⌘1"),
            ("水平镜像预览", "Flip View Horizontal", "H"),
            ("参考网格", "Toggle Grid", "⌘'"),
            ("专注模式", "Immersive Focus", "Tab / Esc"),
            ("参考图浮窗", "Reference Panel", "⌥⌘R"),
            ("左 / 右停靠栏", "Left / Right Dock", "⌥⌘1 / ⌥⌘2"),
        ]
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let query = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filteredTools = ToolDescriptor.railTools.filter { tool in
            query.isEmpty
                || tool.nameZh.lowercased().contains(query)
                || tool.nameEn.lowercased().contains(query)
                || model.shortcutLabel(for: tool).lowercased().contains(query)
        }
        let filteredCommands = coreCommands.filter { item in
            query.isEmpty
                || item.0.lowercased().contains(query)
                || item.1.lowercased().contains(query)
                || item.2.lowercased().contains(query)
        }

        VStack(alignment: .leading, spacing: 0) {
            HStack(spacing: MacSpacing.sm) {
                Text(L10n.pick(isZh, "快捷键速查", "Keyboard Shortcuts"))
                    .font(MacTypography.panelTitle)
                Spacer()
                Picker(
                    L10n.pick(isZh, "方案", "Preset"),
                    selection: Binding(
                        get: { snap.keymapPreset },
                        set: { registry.setKeymapPresetAll($0) }
                    )
                ) {
                    ForEach(keymaps, id: \.0) { item in
                        Text(L10n.pick(isZh, item.1, item.2)).tag(item.0)
                    }
                }
                .labelsHidden()
                .frame(width: 170)
            }
            .padding(.horizontal, MacSpacing.lg)
            .padding(.top, MacSpacing.lg)
            .padding(.bottom, MacSpacing.sm)

            TextField(
                L10n.pick(isZh, "搜索工具、命令或键位…", "Search tool, command, or key…"),
                text: $searchText
            )
            .textFieldStyle(.roundedBorder)
            .padding(.horizontal, MacSpacing.lg)
            .padding(.bottom, MacSpacing.sm)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: MacSpacing.md) {
                    if !filteredTools.isEmpty {
                        Text(L10n.pick(isZh, "绘画工具", "Tools"))
                            .font(MacTypography.sectionHeader)
                            .foregroundStyle(.secondary)
                        LazyVGrid(
                            columns: [
                                GridItem(.flexible(), spacing: MacSpacing.md),
                                GridItem(.flexible(), spacing: MacSpacing.md),
                            ],
                            spacing: MacSpacing.xs
                        ) {
                            ForEach(filteredTools) { tool in
                                shortcutRow(title: tool.label(isZh: isZh), keycap: model.shortcutLabel(for: tool))
                            }
                        }
                    }

                    if !filteredCommands.isEmpty {
                        Text(L10n.pick(isZh, "常用命令", "Commands"))
                            .font(MacTypography.sectionHeader)
                            .foregroundStyle(.secondary)
                        LazyVGrid(
                            columns: [
                                GridItem(.flexible(), spacing: MacSpacing.md),
                                GridItem(.flexible(), spacing: MacSpacing.md),
                            ],
                            spacing: MacSpacing.xs
                        ) {
                            ForEach(filteredCommands, id: \.1) { item in
                                shortcutRow(title: L10n.pick(isZh, item.0, item.1), keycap: item.2)
                            }
                        }
                    }
                }
                .padding(MacSpacing.lg)
            }
            .frame(maxHeight: 440)

            Divider()

            HStack {
                Spacer()
                Button(L10n.pick(isZh, "关闭", "Close")) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
            }
            .padding(MacSpacing.md)
        }
        .frame(width: 560)
        .preferredColorScheme(model.preferredColorScheme)
    }

    @ViewBuilder
    private func shortcutRow(title: String, keycap: String) -> some View {
        HStack {
            Text(title)
                .font(MacTypography.controlCompact)
                .lineLimit(1)
            Spacer(minLength: 6)
            Text(keycap)
                .font(MacTypography.monoCode)
                .padding(.horizontal, 6)
                .padding(.vertical, 2)
                .background(MacSurfaceRole.controlWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.xs))
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.xs)
                        .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
                )
        }
    }
}
