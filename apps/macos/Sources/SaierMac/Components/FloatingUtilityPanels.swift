import AppKit
import SwiftUI
import UniformTypeIdentifiers

/// Native AppKit non-activating utility panel (`NSPanel`) that floats above document windows,
/// can be dragged onto secondary displays, and never steals key-window focus from the canvas.
@MainActor
final class FloatingUtilityPanel: NSPanel {
    private(set) var didRestoreSavedFrame: Bool = false

    var isAlwaysOnTop: Bool = true {
        didSet {
            isFloatingPanel = isAlwaysOnTop
            level = isAlwaysOnTop ? .floating : .normal
        }
    }

    init(
        title: String,
        defaultSize: NSSize,
        minSize: NSSize,
        autosaveName: String
    ) {
        super.init(
            contentRect: NSRect(origin: .zero, size: defaultSize),
            styleMask: [.titled, .closable, .resizable, .utilityWindow, .nonactivatingPanel],
            backing: .buffered,
            defer: false
        )
        self.title = title
        self.minSize = minSize
        self.isFloatingPanel = true
        self.level = .floating
        self.hidesOnDeactivate = true
        self.becomesKeyOnlyIfNeeded = true
        self.isReleasedWhenClosed = false
        self.collectionBehavior = [.fullScreenAuxiliary, .moveToActiveSpace]
        self.isMovableByWindowBackground = true
        self.titleVisibility = .visible
        self.didRestoreSavedFrame = self.setFrameUsingName(autosaveName)
        self.setFrameAutosaveName(autosaveName)
    }

    override var canBecomeKey: Bool { true }
    override var canBecomeMain: Bool { false }
}

/// Manages independent floating `NSPanel` utility windows (Reference Image, Split/Mirror Preview,
/// and Live Filters & Adjustments) synchronized with the active document window.
@MainActor
final class FloatingPanelManager: NSObject, NSWindowDelegate {
    private unowned let registry: WorkspaceRegistry

    private var referencePanel: FloatingUtilityPanel?
    private var splitPreviewPanel: FloatingUtilityPanel?
    private var filterPanel: FloatingUtilityPanel?

    private var didPositionReference = false
    private var didPositionSplit = false
    private var didPositionFilter = false

    init(registry: WorkspaceRegistry) {
        self.registry = registry
        super.init()
    }

    func hideAll() {
        referencePanel?.orderOut(nil)
        splitPreviewPanel?.orderOut(nil)
        filterPanel?.orderOut(nil)
    }

    func syncWithActiveModel() {
        guard let model = registry.activeModel, !model.isImmersive else {
            hideAll()
            return
        }

        let isZh = model.isZh
        let snap = model.snapshot
        let appearance: NSAppearance? = switch snap.themeMode {
        case "dark": NSAppearance(named: .darkAqua)
        case "light": NSAppearance(named: .aqua)
        default: nil
        }

        // 1. Reference Image Panel
        if snap.refImage.visible {
            let panel = ensureReferencePanel()
            panel.title = L10n.pick(isZh, "参考图", "Reference Image")
            panel.appearance = appearance
            if !didPositionReference {
                didPositionReference = true
                positionPanelIfDefault(panel, relativeTo: model.hostWindow, yOffset: 0, onLeft: false)
            }
            if !panel.isVisible {
                panel.orderFront(nil)
            }
        } else {
            referencePanel?.orderOut(nil)
        }

        // 2. Split / Mirror Preview Panel
        if snap.splitPreview.mode != "off" {
            let panel = ensureSplitPreviewPanel()
            panel.title = snap.splitPreview.mode == "canvas_mirror"
                ? L10n.pick(isZh, "镜像校型预览", "Mirror Check Preview")
                : L10n.pick(isZh, "整图分屏预览", "Canvas Preview")
            panel.appearance = appearance
            if !didPositionSplit {
                didPositionSplit = true
                positionPanelIfDefault(panel, relativeTo: model.hostWindow, yOffset: 340, onLeft: false)
            }
            if !panel.isVisible {
                panel.orderFront(nil)
            }
        } else {
            splitPreviewPanel?.orderOut(nil)
        }

        // 3. Filters & Live Adjustments Panel
        if model.showFilterPanel {
            let panel = ensureFilterPanel()
            panel.title = L10n.pick(isZh, "图层滤镜与调色", "Filters & Adjustments")
            panel.appearance = appearance
            if !didPositionFilter {
                didPositionFilter = true
                positionPanelIfDefault(panel, relativeTo: model.hostWindow, yOffset: 40, onLeft: true)
            }
            if !panel.isVisible {
                panel.orderFront(nil)
            }
        } else {
            filterPanel?.orderOut(nil)
        }
    }

    private func positionPanelIfDefault(
        _ panel: FloatingUtilityPanel,
        relativeTo host: NSWindow?,
        yOffset: CGFloat,
        onLeft: Bool
    ) {
        guard !panel.didRestoreSavedFrame, let host else { return }
        let frame = panel.frame
        let hostFrame = host.frame
        let visible = (host.screen ?? NSScreen.main)?.visibleFrame ?? hostFrame
        let margin: CGFloat = 12
        let rawX: CGFloat = onLeft
            ? hostFrame.minX + 68
            : hostFrame.maxX - frame.width - 300
        let rawY = hostFrame.maxY - frame.height - 84 - yOffset
        let minX = visible.minX + margin
        let maxX = max(minX, visible.maxX - frame.width - margin)
        let minY = visible.minY + margin
        let maxY = max(minY, visible.maxY - frame.height - margin)
        let clampedX = min(max(rawX, minX), maxX)
        let clampedY = min(max(rawY, minY), maxY)
        panel.setFrameOrigin(NSPoint(x: clampedX, y: clampedY))
    }

    private func ensureReferencePanel() -> FloatingUtilityPanel {
        if let existing = referencePanel { return existing }
        let panel = FloatingUtilityPanel(
            title: "Reference Image",
            defaultSize: NSSize(width: 280, height: 320),
            minSize: NSSize(width: 220, height: 220),
            autosaveName: "SaierMac.ReferenceImagePanel"
        )
        panel.delegate = self
        let host = NSHostingView(rootView: ReferenceImagePanelHost(registry: registry, panel: panel))
        panel.contentView = host
        referencePanel = panel
        return panel
    }

    private func ensureSplitPreviewPanel() -> FloatingUtilityPanel {
        if let existing = splitPreviewPanel { return existing }
        let panel = FloatingUtilityPanel(
            title: "Canvas Preview",
            defaultSize: NSSize(width: 272, height: 250),
            minSize: NSSize(width: 210, height: 200),
            autosaveName: "SaierMac.SplitPreviewPanel"
        )
        panel.delegate = self
        let host = NSHostingView(rootView: SplitPreviewPanelHost(registry: registry, panel: panel))
        panel.contentView = host
        splitPreviewPanel = panel
        return panel
    }

    private func ensureFilterPanel() -> FloatingUtilityPanel {
        if let existing = filterPanel { return existing }
        let panel = FloatingUtilityPanel(
            title: "Filters & Adjustments",
            defaultSize: NSSize(width: 440, height: 296),
            minSize: NSSize(width: 390, height: 268),
            autosaveName: "SaierMac.FilterAdjustmentsPanel"
        )
        panel.delegate = self
        let host = NSHostingView(rootView: FilterAdjustmentsPanelHost(registry: registry))
        panel.contentView = host
        filterPanel = panel
        return panel
    }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        sender.orderOut(nil)
        guard let model = registry.activeModel else { return false }
        if sender === referencePanel, model.snapshot.refImage.visible {
            model.toggleReferenceWindow()
        } else if sender === splitPreviewPanel, model.snapshot.splitPreview.mode != "off" {
            model.setSplitViewMode("off")
        } else if sender === filterPanel, model.showFilterPanel {
            model.setShowFilterPanel(false)
        }
        return false
    }
}

// MARK: - Panel SwiftUI Hosts

private struct ReferenceImagePanelHost: View {
    var registry: WorkspaceRegistry
    weak var panel: FloatingUtilityPanel?
    @State private var alwaysOnTop = true

    var body: some View {
        if let model = registry.activeModel {
            let isZh = model.isZh
            let ref = model.snapshot.refImage
            VStack(spacing: MacSpacing.sm) {
                HStack(spacing: MacSpacing.xs) {
                    Button {
                        model.loadReferenceImagePanel()
                    } label: {
                        Label(L10n.pick(isZh, "载入", "Load"), systemImage: "folder")
                            .font(MacTypography.caption)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .accessibilityLabel(L10n.pick(isZh, "载入参考图", "Load Reference Image"))

                    Spacer()

                    Button {
                        model.toggleReferenceFlipH()
                    } label: {
                        Image(systemName: "arrow.left.and.right.righttriangle.left.righttriangle.right")
                            .font(.system(size: 11))
                            .foregroundStyle(ref.flipH ? Color.accentColor : .secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "水平镜像", "Flip Horizontal"))
                    .accessibilityLabel(L10n.pick(isZh, "水平镜像参考图", "Flip Reference Horizontal"))

                    Button {
                        model.toggleReferenceGrayscale()
                    } label: {
                        Image(systemName: "circle.lefthalf.filled")
                            .font(.system(size: 11))
                            .foregroundStyle(ref.grayscale ? Color.accentColor : .secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "黑白灰阶", "Grayscale"))
                    .accessibilityLabel(L10n.pick(isZh, "参考图黑白灰阶", "Toggle Reference Grayscale"))

                    Button {
                        alwaysOnTop.toggle()
                        panel?.isAlwaysOnTop = alwaysOnTop
                    } label: {
                        Image(systemName: alwaysOnTop ? "pin.fill" : "pin")
                            .font(.system(size: 11))
                            .foregroundStyle(alwaysOnTop ? Color.accentColor : .secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "置顶悬浮", "Always on Top"))
                    .accessibilityLabel(L10n.pick(isZh, "窗口置顶悬浮", "Keep Panel Always on Top"))

                    if ref.loaded {
                        Button {
                            model.clearReferenceImage()
                        } label: {
                            Image(systemName: "trash")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(.borderless)
                        .help(L10n.pick(isZh, "清空参考图", "Clear Reference"))
                        .accessibilityLabel(L10n.pick(isZh, "清空参考图", "Clear Reference Image"))
                    }
                }

                if let img = model.referenceImage, ref.width > 0, ref.height > 0 {
                    GeometryReader { geo in
                        ZStack {
                            CheckerboardBackground(cellSize: 6)
                                .clipShape(RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
                            Image(decorative: img, scale: 1.0)
                                .resizable()
                                .aspectRatio(contentMode: .fit)
                                .frame(width: geo.size.width, height: geo.size.height)
                                .clipShape(RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
                        }
                        .contentShape(Rectangle())
                        .onTapGesture { location in
                            let aspect = CGFloat(ref.width) / CGFloat(ref.height)
                            let boxAspect = geo.size.width / max(1, geo.size.height)
                            let drawnSize: CGSize
                            if aspect > boxAspect {
                                drawnSize = CGSize(width: geo.size.width, height: geo.size.width / aspect)
                            } else {
                                drawnSize = CGSize(width: geo.size.height * aspect, height: geo.size.height)
                            }
                            let originX = (geo.size.width - drawnSize.width) * 0.5
                            let originY = (geo.size.height - drawnSize.height) * 0.5
                            let nx = (location.x - originX) / max(1, drawnSize.width)
                            let ny = (location.y - originY) / max(1, drawnSize.height)
                            guard nx >= 0, nx <= 1, ny >= 0, ny <= 1 else { return }
                            let mappedX = ref.flipH ? (1.0 - nx) : nx
                            let px = UInt32(min(Double(ref.width - 1), max(0, Double(mappedX) * Double(ref.width))))
                            let py = UInt32(min(Double(ref.height - 1), max(0, Double(ny) * Double(ref.height))))
                            model.pickReferenceColor(x: px, y: py)
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .help(L10n.pick(isZh, "点击参考图直接吸色，可拖出到副屏", "Click to sample color; drag panel to any display"))
                    .accessibilityLabel(L10n.pick(isZh, "参考图内容，点击可直接吸色", "Reference image, click to sample color"))
                } else {
                    Button {
                        model.loadReferenceImagePanel()
                    } label: {
                        VStack(spacing: MacSpacing.xs) {
                            Image(systemName: "photo.badge.plus")
                                .font(.system(size: 24))
                                .foregroundStyle(.secondary)
                            Text(L10n.pick(isZh, "点击或拖入参考图片", "Click or drop a reference image"))
                                .font(MacTypography.caption)
                                .foregroundStyle(.secondary)
                        }
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .background(.quaternary.opacity(0.35), in: RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous))
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.pick(isZh, "点击载入参考图", "Load Reference Image"))
                }
            }
            .padding(MacSpacing.sm)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .preferredColorScheme(model.preferredColorScheme)
            .onDrop(of: [.fileURL], isTargeted: nil) { providers in
                guard let first = providers.first else { return false }
                _ = first.loadObject(ofClass: URL.self) { url, _ in
                    guard let url else { return }
                    Task { @MainActor in
                        model.dispatch(["type": "load_reference_image", "path": url.path])
                    }
                }
                return true
            }
        }
    }
}

private struct SplitPreviewPanelHost: View {
    var registry: WorkspaceRegistry
    weak var panel: FloatingUtilityPanel?
    @State private var alwaysOnTop = true

    var body: some View {
        if let model = registry.activeModel {
            let isZh = model.isZh
            let sp = model.snapshot.splitPreview
            VStack(spacing: MacSpacing.sm) {
                HStack(spacing: MacSpacing.xs) {
                    Text(sp.mode == "canvas_mirror" ? L10n.pick(isZh, "水平镜像", "Mirrored") : L10n.pick(isZh, "整图导航", "Full Canvas"))
                        .font(MacTypography.captionMedium)
                        .foregroundStyle(.secondary)
                    Spacer()

                    Button {
                        model.setSplitViewMode(sp.mode == "canvas_mirror" ? "canvas_preview" : "canvas_mirror")
                    } label: {
                        Image(systemName: "arrow.left.and.right.righttriangle.left.righttriangle.right")
                            .font(.system(size: 11))
                            .foregroundStyle(sp.mode == "canvas_mirror" ? Color.accentColor : .secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "切换镜像预览", "Toggle Mirror"))
                    .accessibilityLabel(L10n.pick(isZh, "切换镜像预览", "Toggle Mirror Preview"))

                    Button {
                        model.toggleSplitGrayscale()
                    } label: {
                        Image(systemName: "circle.lefthalf.filled")
                            .font(.system(size: 11))
                            .foregroundStyle(sp.grayscale ? Color.accentColor : .secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "灰阶素描关系检查", "Grayscale Value Check"))
                    .accessibilityLabel(L10n.pick(isZh, "灰阶素描关系检查", "Grayscale Value Check"))

                    Button {
                        alwaysOnTop.toggle()
                        panel?.isAlwaysOnTop = alwaysOnTop
                    } label: {
                        Image(systemName: alwaysOnTop ? "pin.fill" : "pin")
                            .font(.system(size: 11))
                            .foregroundStyle(alwaysOnTop ? Color.accentColor : .secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "置顶悬浮", "Always on Top"))
                    .accessibilityLabel(L10n.pick(isZh, "窗口置顶悬浮", "Keep Panel Always on Top"))
                }

                ZStack {
                    CheckerboardBackground(cellSize: 6)
                        .clipShape(RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
                    if let img = model.splitPreviewImage {
                        Image(decorative: img, scale: 1.0)
                            .resizable()
                            .aspectRatio(contentMode: .fit)
                            .scaleEffect(x: sp.mode == "canvas_mirror" ? -1 : 1, y: 1)
                            .clipShape(RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous))
                            .padding(MacSpacing.xxs)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                        .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
                )
            }
            .padding(MacSpacing.sm)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .preferredColorScheme(model.preferredColorScheme)
        }
    }
}

private struct FilterAdjustmentsPanelHost: View {
    var registry: WorkspaceRegistry

    var body: some View {
        if let model = registry.activeModel {
            FilterAdjustmentsPanelContent(model: model)
                .preferredColorScheme(model.preferredColorScheme)
        }
    }
}
