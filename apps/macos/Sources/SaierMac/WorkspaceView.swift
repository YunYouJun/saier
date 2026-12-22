import SwiftUI

struct WorkspaceView: View {
    let windowID: UUID
    var registry: WorkspaceRegistry
    @Bindable var model: StudioModel
    var account: SaierAccountStore
    var cloudArtworks: SaierCloudArtworkStore
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @State private var liveLeftDockWidth: CGFloat? = nil
    @State private var liveRightDockWidth: CGFloat? = nil

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let layout = snap.workspaceLayout
        let leftDockWidth = liveLeftDockWidth ?? CGFloat(min(360, max(220, layout.leftDockWidth)))
        let rightDockWidth = liveRightDockWidth ?? CGFloat(min(380, max(240, layout.rightDockWidth)))

        VStack(spacing: 0) {
            if !model.isImmersive && !snap.tabs.isEmpty {
                DocumentTabStrip(model: model, tabs: snap.tabs)
                Divider()
            }

            HStack(spacing: 0) {
                if !model.isImmersive && layout.toolStripSide != "right" {
                    ToolRailView(model: model)
                    Divider()
                }

                if !model.isImmersive && layout.showLeftDock {
                    StudioDockColumn(model: model, side: "left")
                        .frame(width: leftDockWidth)
                    StudioDockResizeDivider(
                        side: "left",
                        width: leftDockWidth,
                        minWidth: 220,
                        maxWidth: 360,
                        onLiveChange: { liveLeftDockWidth = $0 },
                        onCommit: { finalWidth in
                            liveLeftDockWidth = nil
                            model.setDockMetrics(leftWidth: Float(finalWidth))
                        }
                    )
                }

                VStack(spacing: 0) {
                    ZStack {
                        MetalCanvasView(model: model)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)

                        CanvasOverlayView(model: model)

                        SelectionOverlayCanvas(
                            overlay: model.selectionOverlay,
                            lassoFillColor: model.snapshot.transparentEraseMode ? MacSurfaceRole.statusDanger : model.primaryColor
                        )
                            .allowsHitTesting(false)
                            .accessibilityHidden(true)

                        if let springLabel = snap.springLoadedLabel {
                            VStack {
                                Text(springLabel)
                                    .font(MacTypography.captionMedium)
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 6)
                                    .macFloatingSurface(in: Capsule())
                                    .padding(.top, 12)
                                Spacer()
                            }
                            .allowsHitTesting(false)
                            .accessibilityElement(children: .ignore)
                            .accessibilityLabel(springLabel)
                        }

                        if model.isImmersive {
                            VStack {
                                ImmersiveExitPill(
                                    isZh: isZh,
                                    isDrawing: model.isCanvasPointerActive || snap.isDrawing,
                                    reduceMotion: reduceMotion
                                ) {
                                    model.toggleImmersive()
                                }
                                .padding(.top, snap.springLoadedLabel != nil ? 44 : 12)
                                Spacer()
                            }
                        }

                        if snap.autosaveAvailable || snap.pendingCrashSummary != nil || snap.externalConflictPath != nil || snap.backgroundJobLabel != nil || model.cloudTransferStatus != nil || model.cloudTransferError != nil || registry.currentUpdateState.showBanner {
                            VStack {
                                HStack {
                                    VStack(alignment: .leading, spacing: MacSpacing.sm) {
                                        if registry.currentUpdateState.showBanner {
                                            UpdateBannerView(registry: registry, isZh: model.isZh)
                                        }
                                        if snap.autosaveAvailable || snap.pendingCrashSummary != nil || snap.externalConflictPath != nil {
                                            RecoveryBannerView(model: model)
                                        }
                                        if let cloudStatus = model.cloudTransferStatus {
                                            HStack(spacing: MacSpacing.xs) {
                                                ProgressView()
                                                    .controlSize(.small)
                                                Text(
                                                    L10n.pick(
                                                        isZh,
                                                        cloudStatus.kind == .downloadingDocument
                                                            ? "正在从 iCloud 下载「\(cloudStatus.displayName)」..."
                                                            : (cloudStatus.kind == .coordinatingDocument
                                                                ? "正在准备云端文档「\(cloudStatus.displayName)」..."
                                                                : (cloudStatus.kind == .coordinatingSave
                                                                    ? "正在安全写入云端文档「\(cloudStatus.displayName)」..."
                                                                    : "正在同步云端资源库...")),
                                                        cloudStatus.kind == .downloadingDocument
                                                            ? "Downloading \"\(cloudStatus.displayName)\" from iCloud..."
                                                            : (cloudStatus.kind == .coordinatingDocument
                                                                ? "Coordinating \"\(cloudStatus.displayName)\"..."
                                                                : (cloudStatus.kind == .coordinatingSave
                                                                    ? "Saving \"\(cloudStatus.displayName)\" cleanly..."
                                                                    : "Hydrating cloud library..."))
                                                    )
                                                )
                                                .font(MacTypography.captionMedium)
                                                Button(L10n.cancel(isZh: isZh)) {
                                                    model.cancelCloudTransfer()
                                                }
                                                .buttonStyle(.borderless)
                                                .font(MacTypography.captionMedium)
                                            }
                                            .padding(.horizontal, MacSpacing.md)
                                            .padding(.vertical, MacSpacing.xs)
                                            .macFloatingSurface(in: Capsule())
                                        }
                                        if let cloudError = model.cloudTransferError {
                                            HStack(spacing: MacSpacing.xs) {
                                                Image(systemName: "icloud.slash")
                                                    .foregroundStyle(.orange)
                                                Text(cloudError)
                                                    .font(MacTypography.captionMedium)
                                                Button {
                                                    model.dismissCloudTransferError()
                                                } label: {
                                                    Image(systemName: "xmark")
                                                        .font(.system(size: 10, weight: .semibold))
                                                }
                                                .buttonStyle(.borderless)
                                            }
                                            .padding(.horizontal, MacSpacing.md)
                                            .padding(.vertical, MacSpacing.xs)
                                            .macFloatingSurface(in: Capsule())
                                        }
                                        if let jobLabel = snap.backgroundJobLabel {
                                            HStack(spacing: MacSpacing.xs) {
                                                ProgressView()
                                                    .controlSize(.small)
                                                Text(jobLabel)
                                                    .font(MacTypography.captionMedium)
                                            }
                                            .padding(.horizontal, MacSpacing.md)
                                            .padding(.vertical, MacSpacing.xs)
                                            .macFloatingSurface(in: Capsule())
                                            .accessibilityElement(children: .combine)
                                            .accessibilityLabel(jobLabel)
                                        }
                                        if snap.aiCleanupRunning {
                                            AiCleanupProgressPill(model: model)
                                        }
                                    }
                                    Spacer()
                                }
                                Spacer()
                            }
                            .padding(14)
                        }

                        if snap.freeTransformActive || snap.textEditOverlay != nil || snap.hasSelection || snap.activeProposalId != nil || snap.replayMode || snap.animation.enabled {
                            VStack(spacing: MacSpacing.sm) {
                                Spacer()
                                if snap.freeTransformActive {
                                    FreeTransformFloatingBar(model: model)
                                }
                                if snap.textEditOverlay != nil {
                                    TextEditFloatingBar(model: model)
                                }
                                if snap.hasSelection && !snap.freeTransformActive && snap.textEditOverlay == nil {
                                    SelectionFloatingBar(model: model)
                                }
                                if snap.activeProposalId != nil {
                                    AiProposalFloatingBar(model: model)
                                }
                                if snap.replayMode {
                                    ReplayFloatingBar(model: model)
                                }
                                if snap.animation.enabled {
                                    AnimationTimelineFloatingBar(model: model)
                                }
                            }
                            .padding(.bottom, MacSpacing.lg)
                        }

                        if model.showQuickAccessMenu {
                            QuickAccessRadialMenu(model: model)
                        }
                    }

                    if !model.isImmersive {
                        Divider()
                        StatusFooterBar(model: model)
                    }
                }

                if !model.isImmersive && layout.showRightDock {
                    StudioDockResizeDivider(
                        side: "right",
                        width: rightDockWidth,
                        minWidth: 240,
                        maxWidth: 380,
                        onLiveChange: { liveRightDockWidth = $0 },
                        onCommit: { finalWidth in
                            liveRightDockWidth = nil
                            model.setDockMetrics(rightWidth: Float(finalWidth))
                        }
                    )
                    StudioDockColumn(model: model, side: "right")
                        .frame(width: rightDockWidth)
                }

                if !model.isImmersive && layout.toolStripSide == "right" {
                    Divider()
                    ToolRailView(model: model)
                }
            }
        }
        .background(
            WindowChromeBridge(
                windowID: windowID,
                registry: registry,
                model: model,
                isDocumentEdited: model.hasAnyUnsavedChanges,
                projectPath: snap.currentProjectPath
            )
        )
        .navigationTitle(model.documentTitle)
        .navigationSubtitle(model.documentSubtitle)
        .toolbar {
            if !model.isImmersive {
                ToolbarItemGroup(placement: .navigation) {
                    Button {
                        model.undo()
                    } label: {
                        Image(systemName: "arrow.uturn.backward")
                    }
                    .disabled(!snap.canUndo)
                    .help(L10n.pick(isZh, "撤销 (⌘Z)", "Undo (⌘Z)"))
                    .accessibilityLabel(L10n.pick(isZh, "撤销", "Undo"))

                    Button {
                        model.redo()
                    } label: {
                        Image(systemName: "arrow.uturn.forward")
                    }
                    .disabled(!snap.canRedo)
                    .help(L10n.pick(isZh, "重做 (⇧⌘Z)", "Redo (⇧⌘Z)"))
                    .accessibilityLabel(L10n.pick(isZh, "重做", "Redo"))
                }

                ToolbarItemGroup(placement: .principal) {
                    Menu {
                        Button {
                            model.setStabilizerLevel(0)
                        } label: {
                            if snap.stabilizerLevel == 0 {
                                Label(L10n.pick(isZh, "0 · 关闭", "0 · Off"), systemImage: "checkmark")
                            } else {
                                Text(L10n.pick(isZh, "0 · 关闭", "0 · Off"))
                            }
                        }

                        Section(L10n.pick(isZh, "平滑修正 (1–15)", "Smooth (1–15)")) {
                            ForEach(UInt8(1)...UInt8(15), id: \.self) { lvl in
                                Button {
                                    model.setStabilizerLevel(lvl)
                                } label: {
                                    if snap.stabilizerLevel == lvl {
                                        Label("\(lvl)", systemImage: "checkmark")
                                    } else {
                                        Text("\(lvl)")
                                    }
                                }
                            }
                        }

                        Section(L10n.pick(isZh, "SAI2 牵引绳 (S-1..S-7)", "Pull-String (S-1..S-7)")) {
                            ForEach(UInt8(16)...UInt8(22), id: \.self) { lvl in
                                let label = StabilizerDisplay.label(for: lvl)
                                Button {
                                    model.setStabilizerLevel(lvl)
                                } label: {
                                    if snap.stabilizerLevel == lvl {
                                        Label(label, systemImage: "checkmark")
                                    } else {
                                        Text(label)
                                    }
                                }
                            }
                        }
                    } label: {
                        Label(
                            "\(L10n.pick(isZh, "防抖", "Stab")) \(snap.stabilizerLabel)",
                            systemImage: "scribble"
                        )
                        .font(MacTypography.controlCompact)
                    }
                    .help(L10n.pick(isZh, "手抖修正等级（0=关闭 / 1–15=平滑 / S-1–S-7=牵引绳）", "Stroke Stabilizer (0=Off, 1–15=Smooth, S-1–S-7=Pull-String)"))
                    .accessibilityLabel(L10n.pick(isZh, "手抖修正等级", "Stroke Stabilizer"))
                    .accessibilityValue(snap.stabilizerLabel)

                    Divider()

                    Button {
                        model.zoomBy(0.8)
                    } label: {
                        Image(systemName: "minus.magnifyingglass")
                    }
                    .help(L10n.pick(isZh, "缩小 (⌘-)", "Zoom Out (⌘-)"))
                    .accessibilityLabel(L10n.pick(isZh, "缩小画布", "Zoom Out"))

                    ToolbarZoomResetButton(
                        model: model,
                        viewportHud: model.viewportHud,
                        isZh: isZh
                    )

                    Button {
                        model.zoomBy(1.25)
                    } label: {
                        Image(systemName: "plus.magnifyingglass")
                    }
                    .help(L10n.pick(isZh, "放大 (⌘+)", "Zoom In (⌘+)"))
                    .accessibilityLabel(L10n.pick(isZh, "放大画布", "Zoom In"))

                    Toggle(
                        isOn: Binding(
                            get: { snap.flipH },
                            set: { _ in model.toggleFlipHorizontal() }
                        )
                    ) {
                        Image(systemName: "arrow.left.and.right.righttriangle.left.righttriangle.right")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "水平镜像 (H)", "Flip Horizontal (H)"))
                    .accessibilityLabel(L10n.pick(isZh, "水平镜像预览", "Flip View Horizontal"))

                    Toggle(
                        isOn: Binding(
                            get: { snap.showGrid },
                            set: { _ in model.toggleGrid() }
                        )
                    ) {
                        Image(systemName: "grid")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "参考网格 (⌘')", "Reference Grid (⌘')"))
                    .accessibilityLabel(L10n.pick(isZh, "参考网格", "Reference Grid"))
                }

                ToolbarItemGroup(placement: .primaryAction) {
                    Button {
                        model.openOperationAssistant()
                    } label: {
                        Image(systemName: "questionmark.circle")
                    }
                    .help(L10n.pick(isZh, "操作助手 (⌘K)", "Operation Assistant (⌘K)"))
                    .accessibilityLabel(OperationAssistantView.title(isZh: isZh))

                    Toggle(
                        isOn: $model.showFilterPanel
                    ) {
                        Image(systemName: "camera.filters")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "滤镜与实时调色浮窗 (⌘U)", "Filters & Adjustments Panel (⌘U)"))
                    .accessibilityLabel(L10n.pick(isZh, "滤镜与实时调色浮窗", "Filters and Adjustments Panel"))

                    Menu {
                        Button(L10n.pick(isZh, "整图分屏浮窗", "Canvas Preview Panel")) {
                            model.setSplitViewMode(snap.splitPreview.mode == "canvas_preview" ? "off" : "canvas_preview")
                        }
                        Button(L10n.pick(isZh, "水平镜像校型浮窗", "Mirror Check Panel")) {
                            model.setSplitViewMode(snap.splitPreview.mode == "canvas_mirror" ? "off" : "canvas_mirror")
                        }
                        Toggle(
                            L10n.pick(isZh, "灰阶素描检查", "Grayscale Value Check"),
                            isOn: Binding(
                                get: { snap.splitPreview.grayscale },
                                set: { _ in model.toggleSplitGrayscale() }
                            )
                        )
                        Divider()
                        Button(L10n.pick(isZh, "逐帧动画时间轴", "Animation Timeline")) {
                            model.toggleAnimationTimeline()
                        }
                    } label: {
                        Image(systemName: "rectangle.split.2x1")
                            .foregroundStyle((snap.splitPreview.mode != "off" || snap.animation.enabled) ? Color.accentColor : Color.primary)
                    }
                    .help(L10n.pick(isZh, "分屏校型浮窗与动画", "Split Preview Panel & Animation"))
                    .accessibilityLabel(L10n.pick(isZh, "分屏校型与动画", "Split Preview and Animation"))

                    Toggle(
                        isOn: Binding(
                            get: { snap.refImage.visible },
                            set: { _ in model.toggleReferenceWindow() }
                        )
                    ) {
                        Image(systemName: "photo.on.rectangle")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "独立参考图浮窗 (⌥⌘R)", "Reference Image Panel (⌥⌘R)"))
                    .accessibilityLabel(L10n.pick(isZh, "独立参考图浮窗", "Reference Image Panel"))

                    Button {
                        model.showBlenderPopover.toggle()
                    } label: {
                        Image(systemName: "cube.transparent")
                            .foregroundStyle(snap.blenderBridge.running ? Color.accentColor : Color.primary)
                    }
                    .help(L10n.pick(isZh, "Blender 3D 联动与层级融合", "Blender 3D Bridge & Interleaving"))
                    .accessibilityLabel(L10n.pick(isZh, "Blender 3D 联动", "Blender 3D Bridge"))
                    .popover(isPresented: $model.showBlenderPopover, arrowEdge: .bottom) {
                        BlenderBridgePopoverView(model: model)
                    }

                    Menu {
                        Toggle(
                            L10n.pick(isZh, "录制绘画过程", "Record Process"),
                            isOn: Binding(
                                get: { snap.timelapseRecording },
                                set: { _ in model.toggleTimelapseRecording() }
                            )
                        )
                        Toggle(
                            L10n.pick(isZh, "包含抬笔移动轨迹", "Include Pen-Up Travel"),
                            isOn: Binding(
                                get: { snap.hoverTrajectoryEnabled },
                                set: { _ in model.toggleHoverTrajectory() }
                            )
                        )
                        .disabled(!snap.timelapseRecording)
                        Button(L10n.pick(isZh, "画布内回放", "Replay in Canvas")) {
                            model.toggleReplayMode()
                        }
                        Divider()
                        Button(L10n.pick(isZh, "导出 30 秒延时 MP4…", "Export 30s Timelapse MP4…")) {
                            model.exportTimelapseMp4Panel(targetSecs: 30)
                        }
                        Button(L10n.pick(isZh, "导出完整延时 MP4…", "Export Full Timelapse MP4…")) {
                            model.exportTimelapseMp4Panel(targetSecs: nil)
                        }
                        Button(L10n.pick(isZh, "导出逐笔轨迹 MP4…", "Export Stroke Trajectory MP4…")) {
                            model.exportTrajectoryMp4Panel()
                        }
                        Divider()
                        Button(L10n.pick(isZh, "导出轨迹 JSON…", "Export Trajectory JSON…")) {
                            model.exportTrajectoryJsonPanel()
                        }
                        Button(L10n.pick(isZh, "载入轨迹回放…", "Load Trajectory Replay…")) {
                            model.importTrajectoryJsonForReplayPanel()
                        }
                        Button(L10n.pick(isZh, "导入轨迹并重绘到画布…", "Import & Redraw Trajectory…")) {
                            model.importTrajectoryJsonRedrawPanel()
                        }
                        Divider()
                        Button(L10n.pick(isZh, "清空录制缓存", "Clear Recording"), role: .destructive) {
                            model.clearTimelapseRecording()
                        }
                    } label: {
                        Image(systemName: snap.timelapseRecording ? "record.circle.fill" : "record.circle")
                            .foregroundStyle(snap.timelapseRecording ? MacSurfaceRole.recordingIndicator : Color.primary)
                    }
                    .help(L10n.pick(isZh, "默认同步录制延时帧与完整运笔轨迹，可在回放条切换查看或导出", "Records timelapse and full brush travel automatically; switch modes in replay bar"))
                    .accessibilityLabel(L10n.pick(isZh, "延时录制与回放", "Timelapse and Replay"))
                    .accessibilityValue(snap.timelapseRecording ? L10n.pick(isZh, "录制中", "Recording") : L10n.pick(isZh, "已暂停", "Paused"))

                    Menu {
                        Button(L10n.pick(isZh, "保存工程 (⌘S)", "Save Project (⌘S)")) {
                            model.saveProject()
                        }
                        Button(L10n.pick(isZh, "云端画稿库…", "Cloud Artworks…")) {
                            model.showCloudArtworksSheet = true
                        }
                        Divider()
                        Button(L10n.pick(isZh, "导出 PNG…", "Export PNG…")) {
                            model.exportPngPanel()
                        }
                        Button(L10n.pick(isZh, "导出 PSD…", "Export PSD…")) {
                            model.exportPsdPanel()
                        }
                        Divider()
                        Button(L10n.pick(isZh, "打开 / 导入…", "Open / Import…")) {
                            model.openProjectPanel()
                        }
                    } label: {
                        Image(systemName: "square.and.arrow.up")
                    }
                    .help(L10n.pick(isZh, "保存与导出", "Save & Export"))
                    .accessibilityLabel(L10n.pick(isZh, "保存与导出", "Save and Export"))

                    Menu {
                        ForEach(["system", "light", "dark"], id: \.self) { mode in
                            Button {
                                registry.setThemeModeAll(mode)
                            } label: {
                                if snap.themeMode == mode {
                                    Label(L10n.appearanceLabel(isZh: isZh, mode: mode), systemImage: "checkmark")
                                } else {
                                    Text(L10n.appearanceLabel(isZh: isZh, mode: mode))
                                }
                            }
                        }
                    } label: {
                        Image(systemName: snap.themeMode == "system" ? "circle.lefthalf.filled" : (snap.darkTheme ? "moon.fill" : "sun.max"))
                    }
                    .help(L10n.pick(isZh, "外观模式（跟随系统 / 浅色 / 深色）", "Appearance (System / Light / Dark)"))
                    .accessibilityLabel(L10n.pick(isZh, "外观模式", "Appearance"))
                    .accessibilityValue(L10n.appearanceLabel(isZh: isZh, mode: snap.themeMode))

                    Toggle(
                        isOn: Binding(
                            get: { layout.showLeftDock },
                            set: { _ in model.toggleLeftDock() }
                        )
                    ) {
                        Image(systemName: "sidebar.leading")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "显示/隐藏左侧停靠栏 (⌥⌘1)", "Toggle Left Dock (⌥⌘1)"))
                    .accessibilityLabel(L10n.pick(isZh, "显示或隐藏左侧停靠栏", "Toggle Left Dock"))
                    .accessibilityValue(layout.showLeftDock ? L10n.pick(isZh, "已展开", "Shown") : L10n.pick(isZh, "已收起", "Hidden"))

                    Menu {
                        Section(L10n.pick(isZh, "工作区预设", "Workspace Presets")) {
                            ForEach(WorkspacePresetID.allCases) { preset in
                                Button {
                                    model.setWorkspacePreset(preset)
                                } label: {
                                    if layout.preset == preset.rawValue && layout.activeCustomWorkspace == nil {
                                        Label(preset.title(isZh: isZh), systemImage: "checkmark")
                                    } else {
                                        Text(preset.title(isZh: isZh))
                                    }
                                }
                            }
                        }

                        if !layout.customWorkspaces.isEmpty {
                            Divider()
                            Section(L10n.pick(isZh, "自定义工作区", "Custom Workspaces")) {
                                ForEach(layout.customWorkspaces, id: \.self) { name in
                                    Menu {
                                        Button(L10n.pick(isZh, "应用", "Apply")) {
                                            model.applyCustomWorkspace(name: name)
                                        }
                                        Button(L10n.pick(isZh, "删除", "Delete"), role: .destructive) {
                                            model.deleteCustomWorkspace(name: name)
                                        }
                                    } label: {
                                        if layout.activeCustomWorkspace == name {
                                            Label(name, systemImage: "checkmark")
                                        } else {
                                            Text(name)
                                        }
                                    }
                                }
                            }
                        }

                        Divider()

                        Button(L10n.pick(isZh, "保存当前工作区…", "Save Current Workspace…")) {
                            model.showSaveWorkspaceSheet = true
                        }

                        Button(L10n.pick(isZh, "重置工作区布局", "Reset Workspace Layout")) {
                            model.resetWorkspaceLayout()
                        }

                        Divider()

                        Picker(
                            L10n.pick(isZh, "工具栏位置", "Tool Rail Side"),
                            selection: Binding(
                                get: { layout.toolStripSide },
                                set: { model.setToolStripSide($0) }
                            )
                        ) {
                            Text(L10n.pick(isZh, "左侧", "Left")).tag("left")
                            Text(L10n.pick(isZh, "右侧", "Right")).tag("right")
                        }

                        Divider()

                        Section(L10n.pick(isZh, "面板", "Panels")) {
                            ForEach(StudioPanelID.allCases) { panelId in
                                let st = model.panelState(panelId)
                                Menu(panelId.title(isZh: isZh)) {
                                    Button(
                                        st.hidden
                                            ? L10n.pick(isZh, "显示面板", "Show Panel")
                                            : L10n.pick(isZh, "隐藏面板", "Hide Panel")
                                    ) {
                                        model.togglePanelHidden(panelId)
                                    }
                                    Button(
                                        st.floating
                                            ? L10n.pick(isZh, "停靠回侧栏", "Dock to Sidebar")
                                            : L10n.pick(isZh, "弹出为浮窗", "Pop Out Floating")
                                    ) {
                                        model.togglePanelFloating(panelId)
                                    }
                                    if !st.floating {
                                        Button(
                                            st.side == "left"
                                                ? L10n.pick(isZh, "移至右侧停靠栏", "Move to Right Dock")
                                                : L10n.pick(isZh, "移至左侧停靠栏", "Move to Left Dock")
                                        ) {
                                            model.togglePanelSide(panelId)
                                        }
                                    }
                                }
                            }
                        }
                    } label: {
                        Image(systemName: "rectangle.3.group")
                    }
                    .help(L10n.pick(isZh, "工作区布局与面板管理", "Workspace Layout & Panels"))
                    .accessibilityLabel(L10n.pick(isZh, "工作区布局", "Workspace Layout"))

                    Toggle(isOn: $model.showQuickAccessMenu) {
                        Image(systemName: "dial.medium")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "快捷轮盘菜单 (⇧⌘K)", "Quick Access Menu (⇧⌘K)"))
                    .accessibilityLabel(L10n.pick(isZh, "快捷轮盘菜单", "Quick Access Menu"))

                    Toggle(
                        isOn: Binding(
                            get: { layout.showRightDock },
                            set: { _ in model.toggleRightDock() }
                        )
                    ) {
                        Image(systemName: "sidebar.trailing")
                    }
                    .toggleStyle(.button)
                    .help(L10n.pick(isZh, "显示/隐藏右侧停靠栏 (⌥⌘2)", "Toggle Right Dock (⌥⌘2)"))
                    .accessibilityLabel(L10n.pick(isZh, "显示或隐藏右侧停靠栏", "Toggle Right Dock"))
                    .accessibilityValue(layout.showRightDock ? L10n.pick(isZh, "已展开", "Shown") : L10n.pick(isZh, "已收起", "Hidden"))
                }
            }
        }
        .sheet(isPresented: $model.showResizeSheet) {
            CanvasResizeSheet(model: model)
        }
        .sheet(isPresented: $model.showSaveWorkspaceSheet) {
            SaveCustomWorkspaceSheet(model: model)
        }
        .sheet(isPresented: $model.showAiCleanupSheet) {
            AiCleanupSheet(model: model)
        }
        .sheet(isPresented: $model.showOperationAssistant, onDismiss: model.finishOperationAssistant) {
            OperationAssistantView(model: model)
        }
        .sheet(item: $model.pendingPluginAction) { pending in
            PluginActionParameterSheet(model: model, pending: pending)
        }
        .sheet(isPresented: $model.showWelcomeHubSheet) {
            WelcomeHubSheet(model: model)
        }
        .sheet(isPresented: $model.showNewCanvasTemplateSheet) {
            NewCanvasTemplateSheet(model: model)
        }
        .sheet(isPresented: $model.showPrintMockup3DSheet) {
            PrintMockup3DSheet(model: model)
        }
        .sheet(isPresented: $model.showBrushMarketplaceSheet) {
            BrushMarketplaceSheet(model: model, account: account)
        }
        .sheet(isPresented: $model.showShortcutsSheet) {
            ShortcutsReferenceSheet(registry: registry, model: model)
        }
        .sheet(isPresented: $model.showFeedbackSheet) {
            SaierFeedbackSheet(model: model)
        }
        .sheet(
            isPresented: Binding(
                get: { model.showCloudArtworksSheet },
                set: { model.showCloudArtworksSheet = $0 }
            )
        ) {
            CloudArtworksSheet(model: model, account: account, cloudArtworks: cloudArtworks)
        }
        .onChange(of: snap.workspaceLayout) { _, _ in
            if registry.activeModel === model {
                registry.floatingPanels.syncWithActiveModel()
            }
        }
        .preferredColorScheme(model.preferredColorScheme)
        .macMotionAnimation(model.isImmersive, reduceMotion: reduceMotion)
    }
}

private struct DocumentTabStrip: View {
    var model: StudioModel
    let tabs: [MacDocumentTab]
    @State private var hoveredTabId: UInt64? = nil

    var body: some View {
        let isZh = model.isZh
        HStack(spacing: 0) {
            ScrollViewReader { scroll in
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: MacSpacing.xxs) {
                        ForEach(tabs) { tab in
                            let isHovered = hoveredTabId == tab.id
                            HStack(spacing: MacSpacing.xs) {
                                Button {
                                    model.switchDocumentTab(tab.index)
                                } label: {
                                    HStack(spacing: MacSpacing.xxs) {
                                        Text(tab.title)
                                            .font(tab.active ? MacTypography.captionMedium : MacTypography.caption)
                                            .lineLimit(1)
                                            .frame(maxWidth: 220, alignment: .leading)
                                    }
                                }
                                .buttonStyle(.plain)
                                .help(tab.title)

                                if tab.active || isHovered || tab.dirty {
                                    Button {
                                        model.closeDocumentTabWithConfirmation(tab.index)
                                    } label: {
                                        Group {
                                            if tab.dirty && !isHovered {
                                                Circle()
                                                    .fill(Color.accentColor)
                                                    .frame(width: 6, height: 6)
                                            } else {
                                                Image(systemName: "xmark")
                                                    .font(.system(size: 9, weight: .semibold))
                                                    .foregroundStyle(.secondary)
                                            }
                                        }
                                        .frame(width: 14, height: 14)
                                    }
                                    .buttonStyle(.plain)
                                    .help(L10n.pick(isZh, "关闭标签页", "Close Tab"))
                                }
                            }
                            .padding(.horizontal, 10)
                            .padding(.vertical, 4)
                            .background(
                                RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                                    .fill(
                                        tab.active
                                            ? MacSurfaceRole.controlWellBackground
                                            : (isHovered ? Color.primary.opacity(0.05) : Color.clear)
                                    )
                            )
                            .overlay(
                                RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                                    .strokeBorder(tab.active ? Color.primary.opacity(0.12) : .clear, lineWidth: 0.5)
                            )
                            .onHover { hovering in
                                hoveredTabId = hovering ? tab.id : (hoveredTabId == tab.id ? nil : hoveredTabId)
                            }
                            .accessibilityElement(children: .combine)
                            .accessibilityLabel(tab.title)
                            .accessibilityValue(tab.dirty ? L10n.pick(isZh, "未保存", "Unsaved") : "")
                            .accessibilityAddTraits(tab.active ? [.isButton, .isSelected] : [.isButton])
                            .accessibilityAction(named: L10n.pick(isZh, "关闭标签", "Close Tab")) {
                                model.closeDocumentTabWithConfirmation(tab.index)
                            }
                        }
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                }
                .onChange(of: tabs.first(where: \.active)?.id, initial: true) { _, activeID in
                    if let activeID {
                        scroll.scrollTo(activeID, anchor: .center)
                    }
                }
            }

            Divider()
                .padding(.vertical, MacSpacing.xs)

            Button {
                model.newDocumentTab()
            } label: {
                Image(systemName: "plus")
                    .font(.system(size: 11, weight: .medium))
                    .foregroundStyle(.secondary)
                    .frame(width: 24, height: 22)
            }
            .buttonStyle(.plain)
            .help(L10n.pick(isZh, "新建画布标签 (⌘T)", "New Tab (⌘T)"))
            .accessibilityLabel(L10n.pick(isZh, "新建画布标签", "New Canvas Tab"))
            .padding(.horizontal, MacSpacing.xs)
        }
        .frame(height: 30)
        .background(MacSurfaceRole.tabStripBackground)
    }
}

private struct StatusFooterBar: View {
    var model: StudioModel
    @State private var showSai2DiagnosticsPopover = false

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let activeToolLabel = ToolDescriptor.byId(snap.tool)?.label(isZh: isZh) ?? snap.tool
        let gamutShort: String = switch snap.documentGamut {
        case "display_p3": "P3"
        case "adobe_rgb": "AdobeRGB"
        case "rec2020": "Rec.2020"
        default: "sRGB"
        }
        let proofActive = snap.softProofProfile != "off"
        let warningActive = snap.softProofGamutWarning
        let proofLabel: String = if proofActive {
            warningActive ? "\(gamutShort) · CMYK ⚠" : "\(gamutShort) · CMYK"
        } else if warningActive {
            "\(gamutShort) · ⚠"
        } else {
            gamutShort
        }

        HStack(spacing: MacSpacing.md) {
            if !snap.statusMessage.isEmpty {
                Text(snap.statusMessage)
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .truncationMode(.tail)
            }
            if !snap.lastSai2ImportDiagnostics.isEmpty {
                Button {
                    showSai2DiagnosticsPopover.toggle()
                } label: {
                    HStack(spacing: 4) {
                        Image(systemName: "exclamationmark.triangle.fill")
                            .font(.system(size: 10))
                        Text("SAI2 (\(snap.lastSai2ImportDiagnostics.count))")
                            .font(MacTypography.caption)
                    }
                    .foregroundStyle(.orange)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(Color.orange.opacity(0.12), in: Capsule())
                }
                .buttonStyle(.plain)
                .help(L10n.pick(isZh, "查看 SAI2 导入兼容性明细", "View SAI2 import compatibility report"))
                .popover(isPresented: $showSai2DiagnosticsPopover, arrowEdge: .top) {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(L10n.pick(isZh, "SAI2 导入兼容性报告", "SAI2 Import Compatibility Report"))
                            .font(.headline)
                        Divider()
                        ScrollView {
                            VStack(alignment: .leading, spacing: 6) {
                                ForEach(Array(snap.lastSai2ImportDiagnostics.enumerated()), id: \.offset) { _, line in
                                    Text(line)
                                        .font(.caption)
                                        .textSelection(.enabled)
                                        .frame(maxWidth: .infinity, alignment: .leading)
                                }
                            }
                        }
                        .frame(maxHeight: 240)
                    }
                    .padding(12)
                    .frame(width: 380)
                }
            }

            Spacer(minLength: MacSpacing.sm)

            HStack(spacing: 10) {
                if snap.timelapseRecording && snap.timelapseFrames > 0 {
                    Text("REC \(snap.timelapseFrames)f")
                        .foregroundStyle(MacSurfaceRole.recordingIndicator)
                }
                if let pos = snap.cursorDocPos, pos.count == 2 {
                    Text("\(Int(pos[0].rounded())), \(Int(pos[1].rounded()))")
                        .foregroundStyle(.tertiary)
                    Text("·")
                        .foregroundStyle(.quaternary)
                }
                Button {
                    model.toggleSoftProof()
                } label: {
                    Text(proofLabel)
                        .foregroundStyle((proofActive || warningActive) ? Color.accentColor : Color.secondary)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(
                            (proofActive || warningActive) ? Color.accentColor.opacity(0.12) : Color.clear,
                            in: Capsule()
                        )
                }
                .buttonStyle(.plain)
                .help(L10n.pick(
                    isZh,
                    "点击开关 CMYK 软打样（完整配置请见 视图 → 色彩管理与校样）",
                    "Click to toggle CMYK Soft Proofing (View -> Color Management)"
                ))
                Text("·")
                    .foregroundStyle(.quaternary)
                Text("\(L10n.pick(isZh, "防抖", "Stab")) \(snap.stabilizerLabel)")
                Text("·")
                    .foregroundStyle(.quaternary)
                Text("\(snap.canvasWidth)×\(snap.canvasHeight)")
                Text("·")
                    .foregroundStyle(.quaternary)
                StatusFooterViewportReadout(viewportHud: model.viewportHud)
                Text("·")
                    .foregroundStyle(.quaternary)
                Text(activeToolLabel)
            }
            .font(MacTypography.monoValue)
            .foregroundStyle(.secondary)
        }
        .padding(.horizontal, MacSpacing.md)
        .frame(height: 22)
        .background(MacSurfaceRole.statusBarBackground)
        .accessibilityElement(children: .combine)
        .accessibilityLabel(
            L10n.pick(
                isZh,
                "状态栏：\(snap.canvasWidth)×\(snap.canvasHeight)，缩放 \(model.viewportHud.zoomPercent)%，当前工具 \(activeToolLabel)",
                "Status: \(snap.canvasWidth)×\(snap.canvasHeight), Zoom \(model.viewportHud.zoomPercent)%, Tool \(activeToolLabel)"
            )
        )
    }
}

private struct ToolbarZoomResetButton: View {
    var model: StudioModel
    var viewportHud: ViewportHudState
    let isZh: Bool

    var body: some View {
        let pct = viewportHud.zoomPercent
        Button {
            model.resetView()
        } label: {
            Text("\(pct)%")
                .font(MacTypography.monoValue)
                .frame(minWidth: 42)
        }
        .help(L10n.pick(isZh, "重置视图居中 (⌘1)", "Fit to Window (⌘1)"))
        .accessibilityLabel(L10n.pick(isZh, "画布缩放比例，点击重置居中", "Canvas Zoom, click to fit window"))
        .accessibilityValue("\(pct)%")
    }
}

private struct StatusFooterViewportReadout: View {
    var viewportHud: ViewportHudState

    var body: some View {
        HStack(spacing: 10) {
            Text("\(viewportHud.zoomPercent)%")
            Text("·")
                .foregroundStyle(.quaternary)
            Text("\(viewportHud.rotationWholeDeg)°")
        }
    }
}

private struct ImmersiveExitPill: View {
    let isZh: Bool
    let isDrawing: Bool
    let reduceMotion: Bool
    let onExit: () -> Void

    @State private var showFullIntro: Bool = true
    @State private var isHovered: Bool = false

    private var isExpanded: Bool {
        !isDrawing && (showFullIntro || isHovered)
    }

    var body: some View {
        Button(action: onExit) {
            HStack(spacing: isExpanded ? 6 : 0) {
                Image(systemName: "arrow.down.right.and.arrow.up.left")
                    .font(MacTypography.captionMedium)
                if isExpanded {
                    Text(L10n.pick(isZh, "退出专注模式 (Tab / Esc)", "Exit Focus Mode (Tab / Esc)"))
                        .font(MacTypography.captionMedium)
                        .lineLimit(1)
                }
            }
            .padding(.horizontal, isExpanded ? 11 : 8)
            .padding(.vertical, isExpanded ? 6 : 5)
            .contentShape(Capsule())
        }
        .buttonStyle(.plain)
        .macFloatingSurface(in: Capsule())
        .opacity(isDrawing ? 0.16 : (isExpanded ? 1.0 : 0.30))
        .onHover { hovering in
            isHovered = hovering
        }
        .allowsHitTesting(!isDrawing)
        .accessibilityLabel(L10n.pick(isZh, "退出专注模式", "Exit Focus Mode"))
        .help(L10n.pick(isZh, "退出专注模式 (Tab / Esc)", "Exit Focus Mode (Tab / Esc)"))
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.2), value: isExpanded)
        .animation(reduceMotion ? nil : .easeInOut(duration: 0.15), value: isDrawing)
        .task {
            showFullIntro = true
            try? await Task.sleep(nanoseconds: 2_500_000_000)
            showFullIntro = false
        }
    }
}
