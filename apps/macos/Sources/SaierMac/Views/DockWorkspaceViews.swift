import AppKit
import SwiftUI

// MARK: - Studio Dock Column

struct StudioDockColumn: View {
    var model: StudioModel
    let side: String

    @State private var dragSplitRatio: CGFloat? = nil

    private var defaultRatio: Float {
        side == "left" ? 0.42 : 0.28
    }

    private var minRatio: CGFloat {
        side == "left" ? 0.18 : 0.16
    }

    private var maxRatio: CGFloat {
        side == "left" ? 0.82 : 0.78
    }

    private var currentRatio: CGFloat {
        let raw = side == "left" ? model.workspaceLayout.leftSplitRatio : model.workspaceLayout.rightSplitRatio
        return CGFloat(min(Float(maxRatio), max(Float(minRatio), raw)))
    }

    private func commitRatio(_ ratio: Float) {
        if side == "left" {
            model.setDockMetrics(leftSplitRatio: ratio)
        } else {
            model.setDockMetrics(rightSplitRatio: ratio)
        }
    }

    var body: some View {
        let isZh = model.isZh
        let panels = model.dockedPanels(on: side)

        Group {
            if panels.isEmpty {
                emptyDockView(isZh: isZh)
            } else if panels.count == 1, let single = panels.first {
                VStack(spacing: 0) {
                    StudioPanelHeader(model: model, panelState: single)
                    Divider()
                    if !single.collapsed {
                        StudioPanelBody(model: model, panelIdRaw: single.id)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        Spacer(minLength: 0)
                    }
                }
            } else if panels.count == 2 {
                twoPanelSplit(top: panels[0], bottom: panels[1])
            } else {
                multiPanelSplit(panels: panels)
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(MacSurfaceRole.railBackground)
    }

    @ViewBuilder
    private func emptyDockView(isZh: Bool) -> some View {
        VStack(spacing: MacSpacing.sm) {
            Spacer()
            Image(systemName: side == "left" ? "sidebar.left" : "sidebar.right")
                .font(.system(size: 24, weight: .light))
                .foregroundStyle(.tertiary)
            Text(L10n.pick(isZh, "此停靠栏暂无面板", "No Docked Panels"))
                .font(MacTypography.captionMedium)
                .foregroundStyle(.secondary)
            Button(L10n.pick(isZh, "恢复 SAI2 经典布局", "Reset to SAI2 Classic")) {
                model.setWorkspacePreset(.sai2Classic)
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            Spacer()
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder
    private func twoPanelSplit(top: MacPanelState, bottom: MacPanelState) -> some View {
        GeometryReader { geo in
            let headerHeight: CGFloat = 28
            let splitterHeight: CGFloat = 5
            let totalH = max(120, geo.size.height)
            let activeRatio = dragSplitRatio ?? currentRatio

            if top.collapsed && bottom.collapsed {
                VStack(spacing: 0) {
                    StudioPanelHeader(model: model, panelState: top)
                    Divider()
                    StudioPanelHeader(model: model, panelState: bottom)
                    Divider()
                    Spacer(minLength: 0)
                }
            } else if top.collapsed {
                VStack(spacing: 0) {
                    StudioPanelHeader(model: model, panelState: top)
                    Divider()
                    StudioPanelHeader(model: model, panelState: bottom)
                    Divider()
                    StudioPanelBody(model: model, panelIdRaw: bottom.id)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            } else if bottom.collapsed {
                VStack(spacing: 0) {
                    StudioPanelHeader(model: model, panelState: top)
                    Divider()
                    StudioPanelBody(model: model, panelIdRaw: top.id)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                    Divider()
                    StudioPanelHeader(model: model, panelState: bottom)
                }
            } else {
                let available = max(headerHeight * 2, totalH - splitterHeight)
                let minTop = min(CGFloat(140), available * 0.45)
                let minBottom = min(CGFloat(160), available * 0.45)
                let topHeight = min(max(minTop, available * activeRatio), available - minBottom)

                VStack(spacing: 0) {
                    VStack(spacing: 0) {
                        StudioPanelHeader(model: model, panelState: top)
                        Divider()
                        StudioPanelBody(model: model, panelIdRaw: top.id)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    .frame(height: max(headerHeight, topHeight))

                    HorizontalSplitHandle(
                        totalHeight: available,
                        currentTopHeight: topHeight,
                        minRatio: minRatio,
                        maxRatio: maxRatio,
                        onDrag: { nextRatio in
                            dragSplitRatio = nextRatio
                        },
                        onCommit: { finalRatio in
                            dragSplitRatio = nil
                            commitRatio(Float(finalRatio))
                        },
                        onReset: {
                            dragSplitRatio = nil
                            commitRatio(defaultRatio)
                        }
                    )

                    VStack(spacing: 0) {
                        StudioPanelHeader(model: model, panelState: bottom)
                        Divider()
                        StudioPanelBody(model: model, panelIdRaw: bottom.id)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
    }

    @ViewBuilder
    private func multiPanelSplit(panels: [MacPanelState]) -> some View {
        let top = panels[0]
        let remaining = Array(panels.dropFirst())

        GeometryReader { geo in
            let totalH = max(160, geo.size.height)
            let splitterHeight: CGFloat = 5
            let activeRatio = dragSplitRatio ?? currentRatio
            let available = max(CGFloat(56), totalH - splitterHeight)
            let minTop = min(CGFloat(140), available * 0.45)
            let minBottom = min(CGFloat(180), available * 0.45)
            let topHeight = top.collapsed ? CGFloat(28) : min(max(minTop, available * activeRatio), available - minBottom)

            VStack(spacing: 0) {
                VStack(spacing: 0) {
                    StudioPanelHeader(model: model, panelState: top)
                    Divider()
                    if !top.collapsed {
                        StudioPanelBody(model: model, panelIdRaw: top.id)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    }
                }
                .frame(height: topHeight)

                if !top.collapsed {
                    HorizontalSplitHandle(
                        totalHeight: available,
                        currentTopHeight: topHeight,
                        minRatio: minRatio,
                        maxRatio: maxRatio,
                        onDrag: { nextRatio in
                            dragSplitRatio = nextRatio
                        },
                        onCommit: { finalRatio in
                            dragSplitRatio = nil
                            commitRatio(Float(finalRatio))
                        },
                        onReset: {
                            dragSplitRatio = nil
                            commitRatio(defaultRatio)
                        }
                    )
                } else {
                    Divider()
                }

                VStack(spacing: 0) {
                    ForEach(remaining) { panel in
                        VStack(spacing: 0) {
                            StudioPanelHeader(model: model, panelState: panel)
                            Divider()
                            if !panel.collapsed {
                                StudioPanelBody(model: model, panelIdRaw: panel.id)
                                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                            }
                        }
                        .frame(height: panel.collapsed ? 28 : nil)
                        .frame(maxHeight: panel.collapsed ? nil : .infinity)
                    }
                    if remaining.allSatisfy({ $0.collapsed }) {
                        Spacer(minLength: 0)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
    }
}

// MARK: - Panel Body Router

struct StudioPanelBody: View {
    var model: StudioModel
    let panelIdRaw: String

    var body: some View {
        switch StudioPanelID(rawValue: panelIdRaw) {
        case .colorWheel:
            ColorPanelView(model: model)
        case .brushProps:
            BrushPanelView(model: model)
        case .navigator:
            NavigatorPanelView(model: model)
        case .layers:
            LayersPanelView(model: model)
        case .none:
            EmptyView()
        }
    }
}

// MARK: - Compact 28pt Panel Header

struct StudioPanelHeader: View {
    var model: StudioModel
    let panelState: MacPanelState

    var body: some View {
        let isZh = model.isZh
        let panelId = StudioPanelID(rawValue: panelState.id)
        let title = panelId?.title(isZh: isZh) ?? panelState.id
        let symbol = panelId?.symbol ?? "square"
        let oppositeSide = panelState.side == "left" ? "right" : "left"

        HStack(spacing: MacSpacing.xs) {
            if let panelId {
                Button {
                    model.togglePanelCollapsed(panelId)
                } label: {
                    Image(systemName: panelState.collapsed ? "chevron.right" : "chevron.down")
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 14, height: 14)
                }
                .buttonStyle(.plain)
                .help(panelState.collapsed ? L10n.pick(isZh, "展开面板", "Expand Panel") : L10n.pick(isZh, "折叠面板", "Collapse Panel"))
            }

            Image(systemName: symbol)
                .font(.system(size: 11, weight: .medium))
                .foregroundStyle(.secondary)

            Text(title)
                .font(MacTypography.sectionHeader)
                .foregroundStyle(.primary)
                .lineLimit(1)

            Spacer(minLength: 0)

            if let panelId {
                HStack(spacing: 4) {
                    Button {
                        model.togglePanelSide(panelId)
                    } label: {
                        Image(systemName: oppositeSide == "left" ? "sidebar.left" : "sidebar.right")
                            .font(.system(size: 10.5))
                            .foregroundStyle(.secondary)
                            .frame(width: 18, height: 18)
                    }
                    .buttonStyle(.borderless)
                    .help(
                        oppositeSide == "left"
                            ? L10n.pick(isZh, "移至左侧停靠栏", "Move to Left Dock")
                            : L10n.pick(isZh, "移至右侧停靠栏", "Move to Right Dock")
                    )

                    Button {
                        model.togglePanelFloating(panelId)
                    } label: {
                        Image(systemName: "arrow.up.forward.square")
                            .font(.system(size: 10.5))
                            .foregroundStyle(.secondary)
                            .frame(width: 18, height: 18)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "弹出为独立浮窗", "Pop Out to Floating Window"))

                    Button {
                        model.setPanelHidden(panelId, hidden: true)
                    } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundStyle(.secondary)
                            .frame(width: 16, height: 16)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "隐藏面板", "Hide Panel"))
                }
            }
        }
        .padding(.horizontal, MacSpacing.sm)
        .frame(height: 28)
        .background(MacSurfaceRole.tabStripBackground)
    }
}

// MARK: - Split & Dock Resize Handles

private struct HorizontalSplitHandle: View {
    let totalHeight: CGFloat
    let currentTopHeight: CGFloat
    let minRatio: CGFloat
    let maxRatio: CGFloat
    let onDrag: (CGFloat) -> Void
    let onCommit: (CGFloat) -> Void
    let onReset: () -> Void

    @State private var dragStartTopHeight: CGFloat? = nil
    @State private var isHovering = false

    var body: some View {
        ZStack {
            Rectangle()
                .fill(isHovering ? Color.accentColor.opacity(0.45) : Color.primary.opacity(0.12))
                .frame(height: isHovering ? 2 : 1)
        }
        .frame(height: 5)
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .onHover { hovering in
            guard hovering != isHovering else { return }
            isHovering = hovering
            if hovering {
                NSCursor.resizeUpDown.push()
            } else {
                NSCursor.pop()
            }
        }
        .onDisappear {
            if isHovering {
                isHovering = false
                NSCursor.pop()
            }
        }
        .onTapGesture(count: 2) {
            onReset()
        }
        .gesture(
            DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .onChanged { value in
                    let base = dragStartTopHeight ?? currentTopHeight
                    if dragStartTopHeight == nil {
                        dragStartTopHeight = currentTopHeight
                    }
                    let nextTop = base + value.translation.height
                    let ratio = min(maxRatio, max(minRatio, nextTop / max(1, totalHeight)))
                    onDrag(ratio)
                }
                .onEnded { value in
                    let base = dragStartTopHeight ?? currentTopHeight
                    dragStartTopHeight = nil
                    let nextTop = base + value.translation.height
                    let ratio = min(maxRatio, max(minRatio, nextTop / max(1, totalHeight)))
                    onCommit(ratio)
                }
        )
    }
}

struct StudioDockResizeDivider: View {
    let side: String
    let width: CGFloat
    let minWidth: CGFloat
    let maxWidth: CGFloat
    let onLiveChange: (CGFloat) -> Void
    let onCommit: (CGFloat) -> Void

    @State private var dragStartWidth: CGFloat? = nil
    @State private var isHovering = false

    var body: some View {
        ZStack {
            Rectangle()
                .fill(isHovering ? Color.accentColor.opacity(0.45) : Color.primary.opacity(0.12))
                .frame(width: isHovering ? 2 : 1)
        }
        .frame(width: 5)
        .frame(maxHeight: .infinity)
        .contentShape(Rectangle())
        .onHover { hovering in
            guard hovering != isHovering else { return }
            isHovering = hovering
            if hovering {
                NSCursor.resizeLeftRight.push()
            } else {
                NSCursor.pop()
            }
        }
        .onDisappear {
            if isHovering {
                isHovering = false
                NSCursor.pop()
            }
        }
        .gesture(
            DragGesture(minimumDistance: 1, coordinateSpace: .global)
                .onChanged { value in
                    let base = dragStartWidth ?? width
                    if dragStartWidth == nil {
                        dragStartWidth = width
                    }
                    let delta = side == "left" ? value.translation.width : -value.translation.width
                    let clamped = min(maxWidth, max(minWidth, base + delta))
                    onLiveChange(clamped)
                }
                .onEnded { value in
                    let base = dragStartWidth ?? width
                    dragStartWidth = nil
                    let delta = side == "left" ? value.translation.width : -value.translation.width
                    let clamped = min(maxWidth, max(minWidth, base + delta))
                    onCommit(clamped)
                }
        )
    }
}

// MARK: - Quick Access Radial / Grid Menu

struct QuickAccessRadialMenu: View {
    var model: StudioModel

    private struct QuickActionItem: Identifiable {
        let id: String
        let titleZh: String
        let titleEn: String
        let shortcut: String
        let symbol: String
        let isActive: Bool
        let action: () -> Void
    }

    private func actions() -> [QuickActionItem] {
        let snap = model.snapshot
        return [
            QuickActionItem(id: "flip", titleZh: "水平镜像", titleEn: "Flip H", shortcut: "H", symbol: "arrow.left.and.right.righttriangle.left.righttriangle.right", isActive: snap.flipH) {
                model.toggleFlipHorizontal()
            },
            QuickActionItem(id: "eraser", titleZh: "橡皮擦", titleEn: "Eraser", shortcut: "E", symbol: "eraser", isActive: snap.tool == "eraser") {
                model.selectTool("eraser")
            },
            QuickActionItem(id: "eyedropper", titleZh: "吸管", titleEn: "Eyedropper", shortcut: "I", symbol: "eyedropper", isActive: snap.tool == "eyedropper") {
                model.selectTool("eyedropper")
            },
            QuickActionItem(id: "new_layer", titleZh: "新建图层", titleEn: "New Layer", shortcut: "⇧⌘N", symbol: "plus.square.on.square", isActive: false) {
                model.addRasterLayer()
            },
            QuickActionItem(id: "transform", titleZh: "自由变换", titleEn: "Transform", shortcut: "⌘T", symbol: "arrow.up.left.and.down.right.magnifyingglass", isActive: snap.freeTransformActive) {
                model.beginFreeTransform()
            },
            QuickActionItem(id: "deselect", titleZh: "取消选区", titleEn: "Deselect", shortcut: "⌘D", symbol: "selection.pin.in.out", isActive: false) {
                model.deselect()
            },
            QuickActionItem(id: "fit_view", titleZh: "适应屏幕", titleEn: "Fit View", shortcut: "⌘1", symbol: "arrow.up.left.and.arrow.down.right", isActive: false) {
                model.resetView()
            },
            QuickActionItem(id: "immersive", titleZh: "沉浸画布", titleEn: "Immersive", shortcut: "Tab", symbol: "arrow.up.left.and.arrow.down.right.and.arrow.up.right.and.arrow.down.left", isActive: model.isImmersive) {
                model.toggleImmersive()
            },
        ]
    }

    private let columns = Array(repeating: GridItem(.fixed(96), spacing: MacSpacing.sm), count: 4)

    var body: some View {
        let isZh = model.isZh

        ZStack {
            Color.black.opacity(0.18)
                .contentShape(Rectangle())
                .onTapGesture {
                    model.showQuickAccessMenu = false
                }

            VStack(spacing: MacSpacing.md) {
                HStack {
                    Label(L10n.pick(isZh, "快捷轮盘", "Quick Access"), systemImage: "dial.medium")
                        .font(MacTypography.panelTitle)
                    Spacer()
                    Button {
                        model.showQuickAccessMenu = false
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut(.escape, modifiers: [])
                }

                LazyVGrid(columns: columns, spacing: MacSpacing.sm) {
                    ForEach(actions()) { item in
                        Button {
                            item.action()
                            model.showQuickAccessMenu = false
                        } label: {
                            VStack(spacing: MacSpacing.xs) {
                                Image(systemName: item.symbol)
                                    .font(.system(size: 18, weight: .medium))
                                    .foregroundStyle(item.isActive ? Color.accentColor : Color.primary)
                                Text(L10n.pick(isZh, item.titleZh, item.titleEn))
                                    .font(MacTypography.captionMedium)
                                    .lineLimit(1)
                                Text(item.shortcut)
                                    .font(MacTypography.micro)
                                    .foregroundStyle(.secondary)
                            }
                            .frame(maxWidth: .infinity)
                            .padding(.vertical, MacSpacing.sm)
                            .padding(.horizontal, MacSpacing.xs)
                            .background(
                                RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                                    .fill(item.isActive ? Color.accentColor.opacity(0.16) : Color.primary.opacity(0.06))
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                                    .strokeBorder(item.isActive ? Color.accentColor.opacity(0.45) : .clear, lineWidth: 0.75)
                            )
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .padding(MacSpacing.lg)
            .macFloatingSurface(in: RoundedRectangle(cornerRadius: MacRadius.panel, style: .continuous))
            .frame(maxWidth: 448)
        }
    }
}

// MARK: - Save Custom Workspace Sheet

struct SaveCustomWorkspaceSheet: View {
    var model: StudioModel
    @Environment(\.dismiss) private var dismiss
    @State private var name: String = ""

    var body: some View {
        let isZh = model.isZh
        VStack(alignment: .leading, spacing: MacSpacing.md) {
            Text(L10n.pick(isZh, "保存自定义工作区", "Save Custom Workspace"))
                .font(.headline)

            Text(L10n.pick(isZh, "为当前面板停靠位置、宽度与浮窗状态命名保存。", "Save current panel layout, dock widths, and floating states under a custom name."))
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)

            TextField(
                L10n.pick(isZh, "例如：线稿精修 / 厚涂上色", "e.g., Line Art / Colorist"),
                text: $name
            )
            .textFieldStyle(.roundedBorder)
            .onSubmit {
                submit()
            }

            HStack {
                Spacer()
                Button(L10n.cancel(isZh: isZh)) {
                    dismiss()
                }
                .keyboardShortcut(.escape, modifiers: [])

                Button(L10n.save(isZh: isZh)) {
                    submit()
                }
                .buttonStyle(.borderedProminent)
                .disabled(name.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
                .keyboardShortcut(.return, modifiers: [])
            }
        }
        .padding(MacSpacing.lg)
        .frame(width: 340)
    }

    private func submit() {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        model.saveCustomWorkspace(name: trimmed)
        dismiss()
    }
}
