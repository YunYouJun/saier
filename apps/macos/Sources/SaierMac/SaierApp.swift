import AppKit
import CSaierStudioFFI
import SwiftUI

@main
struct SaierApp: App {
    @NSApplicationDelegateAdaptor(AppDelegate.self) private var appDelegate
    @State private var registry = WorkspaceRegistry.shared
    @State private var account = SaierAccountStore()
    @State private var cloudArtworks = SaierCloudArtworkStore()

    var body: some Scene {
        WindowGroup(registry.isZh ? "云绘" : "Saier", id: "workspace") {
            DocumentWindowRootView(
                registry: registry,
                appDelegate: appDelegate,
                account: account,
                cloudArtworks: cloudArtworks
            )
            .task {
                wireAccountStores()
                await account.initialize()
            }
        }
        .windowStyle(.titleBar)
        .windowToolbarStyle(.unified(showsTitle: true))
        .defaultSize(width: 1400, height: 880)
        .commands {
            WorkspaceCommands(registry: registry)
        }

        Settings {
            SettingsView(registry: registry, account: account, cloudArtworks: cloudArtworks)
                .task {
                    wireAccountStores()
                    await account.initialize()
                }
        }
    }

    private func wireAccountStores() {
        account.onAuthContextChange = { context in
            cloudArtworks.handleAuthContextChange(context)
        }
        account.onMembershipChange = { snapshot in
            cloudArtworks.handleMembershipSnapshot(snapshot)
        }
        account.onSwitchAccountWillBegin = {
            cloudArtworks.pauseForAccountSwitch()
        }
        account.onSwitchAccountDidCancel = {
            cloudArtworks.resumeAfterCancelledAccountSwitch()
        }
        account.onSignOutRequested = {
            await cloudArtworks.disconnectStorage()
        }
    }
}

private struct DocumentWindowRootView: View {
    var registry: WorkspaceRegistry
    var appDelegate: AppDelegate
    var account: SaierAccountStore
    var cloudArtworks: SaierCloudArtworkStore

    @Environment(\.openWindow) private var openWindow
    @State private var windowID = UUID()
    @State private var model: StudioModel? = nil

    var body: some View {
        Group {
            if let model {
                WorkspaceView(
                    windowID: windowID,
                    registry: registry,
                    model: model,
                    account: account,
                    cloudArtworks: cloudArtworks
                )
            } else {
                Color.clear
                    .frame(minWidth: 960, minHeight: 620)
            }
        }
        .onAppear {
            appDelegate.registry = registry
            registry.openNewWorkspaceWindow = {
                openWindow(id: "workspace")
            }
            let activeModel: StudioModel
            if let existing = model {
                activeModel = existing
            } else {
                let created = StudioModel()
                model = created
                activeModel = created
            }
            registry.register(id: windowID, model: activeModel)
            activeModel.startAppearanceObservation()
            registry.triggerStartupUpdateCheckIfNeeded(using: activeModel, windowID: windowID)
        }
    }
}

private struct WorkspaceCommands: Commands {
    var registry: WorkspaceRegistry
    @Environment(\.openWindow) private var openWindow

    var body: some Commands {
        let model = registry.activeModel
        let isZh = model?.isZh ?? registry.isZh
        let snap = model?.snapshot ?? MacStudioSnapshot()

        CommandGroup(after: .appInfo) {
            Divider()
            Button(L10n.pick(isZh, "检查更新…", "Check for Updates…")) {
                registry.checkForUpdates()
            }
            .disabled(registry.updateCoordinator == nil || registry.currentUpdateState.isBusy)
        }

        fileCommands(model: model, isZh: isZh, snap: snap)
        editCommands(model: model, isZh: isZh, snap: snap)
        documentCommands(model: model, isZh: isZh, snap: snap)
        filterCommands(model: model, isZh: isZh, snap: snap)
        viewCommands(model: model, isZh: isZh, snap: snap)
        studioCommands(model: model, isZh: isZh, snap: snap)

        CommandGroup(after: .help) {
            Button(OperationAssistantView.title(isZh: isZh)) {
                model?.openOperationAssistant()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "k", key: "k", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "快捷键速查…", "Keyboard Shortcuts Reference…")) {
                model?.showShortcutsSheet = true
            }
            .disabled(model == nil)

            Divider()

            Button(L10n.pick(isZh, "在线使用文档…", "Documentation…")) {
                if let url = URL(string: "https://docs.saier.yunle.fun/guide/getting-started") {
                    NSWorkspace.shared.open(url)
                }
            }

            Button(L10n.pick(isZh, "反馈问题 / 联系支持中心…", "Report Issue / Support…")) {
                model?.openFeedbackSheet(isCrash: false)
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "导出诊断日志…", "Export Diagnostics Log…")) {
                model?.exportDiagnosticsWithPanel()
            }
            .disabled(model == nil)
        }
    }

    private func fileCommands(model: StudioModel?, isZh: Bool, snap: MacStudioSnapshot) -> some Commands {
        CommandGroup(replacing: .newItem) {
            Button(L10n.pick(isZh, "新建文档窗口", "New Document Window")) {
                openWindow(id: "workspace")
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "n", key: "n", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))

            Button(L10n.pick(isZh, "新建画布标签 (2048×2048)", "New Tab (2048×2048)")) {
                model?.newDocumentTab(width: 2048, height: 2048)
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "t", key: "t", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "新建制品模板画布…", "New Print & Merch Canvas…")) {
                model?.showNewCanvasTemplateSheet = true
            }
            .keyboardShortcut("n", modifiers: [.command, .shift])
            .disabled(model == nil)

            Menu(L10n.pick(isZh, "在当前窗口新建画布", "New Canvas in Window")) {
                Button(L10n.pick(isZh, "2048×2048 (标准)", "2048×2048 (Standard)")) {
                    model?.newCanvasSafely(width: 2048, height: 2048)
                }
                Button(L10n.pick(isZh, "1024×1024 (轻量草图)", "1024×1024 (Draft)")) {
                    model?.newCanvasSafely(width: 1024, height: 1024)
                }
            }
            .disabled(model == nil)

            Divider()

            Button(L10n.pick(isZh, "打开工程或图片…", "Open Project or Image…")) {
                if let model {
                    model.openProjectPanel()
                } else {
                    openWindow(id: "workspace")
                }
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "o", key: "o", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))

            Button(L10n.pick(isZh, "云端画稿库…", "Cloud Artworks…")) {
                model?.showCloudArtworksSheet = true
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "开源笔刷市场…", "Brush Marketplace…")) {
                model?.showBrushMarketplaceSheet = true
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "导入 PaintTool SAI 2 (.sai2)…", "Import PaintTool SAI 2 (.sai2)…")) {
                model?.importSai2Panel()
            }
            .disabled(model == nil)

            Button(OperationHelpTopic.importImage.copy(isZh: isZh).title) {
                model?.importImageAsLayerPanel()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "欢迎中心与最近画稿…", "Welcome Hub & Recent Artworks…")) {
                model?.showWelcomeHubSheet = true
            }
            .disabled(model == nil)

            Menu(L10n.pick(isZh, "打开最近使用的项目", "Open Recent")) {
                if snap.recentArtworks.isEmpty {
                    Text(L10n.pick(isZh, "暂无最近项目", "No Recent Items"))
                } else {
                    ForEach(snap.recentArtworks) { entry in
                        Button {
                            if entry.exists {
                                model?.openRecentArtwork(path: entry.path)
                            } else {
                                model?.relocateRecentArtworkPanel(entry: entry)
                            }
                        } label: {
                            let suffix = entry.exists ? "" : (isZh ? " (重新定位…)" : " (Relocate…)")
                            Text("\(entry.title) [\(entry.formatBadge)]\(suffix)")
                        }
                        .disabled(model == nil)
                    }
                    Divider()
                    Button(L10n.pick(isZh, "清理失效记录", "Prune Missing Items")) {
                        model?.pruneMissingRecentArtworks()
                    }
                    Button(L10n.pick(isZh, "清空最近列表", "Clear Menu")) {
                        model?.clearRecentArtworks()
                    }
                }
            }
            .disabled(model == nil)

            Divider()

            Button(
                snap.tabs.count > 1
                    ? L10n.pick(isZh, "关闭当前画布标签", "Close Current Tab")
                    : L10n.pick(isZh, "关闭窗口", "Close Window")
            ) {
                guard let model else { return }
                if snap.tabs.count > 1 {
                    model.closeDocumentTabWithConfirmation(snap.activeTabIndex)
                } else {
                    model.closeCurrentWindowWithConfirmation()
                }
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "w", key: "w", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Divider()

            Button(L10n.save(isZh: isZh)) {
                model?.saveProject()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "s", key: "s", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "保存当前窗口的全部画布", "Save All Canvases in Window")) {
                model?.saveAllDirtyTabs { _ in }
            }
            .disabled(model?.hasAnyUnsavedChanges != true)

            Button(L10n.pick(isZh, "另存为…", "Save As…")) {
                model?.saveProjectAsPanel()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "s", key: "s", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Divider()

            Button(OperationHelpTopic.exportPNG.copy(isZh: isZh).title) {
                model?.exportPngPanel()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "e", key: "e", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(OperationHelpTopic.exportPSD.copy(isZh: isZh).title) {
                model?.exportPsdPanel()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedExportPsdShortcut(snap.exportPsdShortcut))
            .disabled(model == nil)

            Menu(L10n.pick(isZh, "导出延时视频", "Export Timelapse")) {
                Button(L10n.pick(isZh, "导出 30 秒延时 MP4…", "Export 30s Timelapse MP4…")) {
                    model?.exportTimelapseMp4Panel(targetSecs: 30)
                }
                Button(L10n.pick(isZh, "导出完整延时 MP4…", "Export Full Timelapse MP4…")) {
                    model?.exportTimelapseMp4Panel(targetSecs: nil)
                }
                Button(L10n.pick(isZh, "导出逐笔轨迹 MP4…", "Export Stroke Trajectory MP4…")) {
                    model?.exportTrajectoryMp4Panel()
                }
                Divider()
                Button(L10n.pick(isZh, "导出轨迹 JSON…", "Export Trajectory JSON…")) {
                    model?.exportTrajectoryJsonPanel()
                }
                Button(L10n.pick(isZh, "载入轨迹回放…", "Load Trajectory Replay…")) {
                    model?.importTrajectoryJsonForReplayPanel()
                }
                Button(L10n.pick(isZh, "导入轨迹并重绘到画布…", "Import & Redraw Trajectory…")) {
                    model?.importTrajectoryJsonRedrawPanel()
                }
            }
            .disabled(model == nil)
        }
    }

    @CommandsBuilder
    private func editCommands(model: StudioModel?, isZh: Bool, snap: MacStudioSnapshot) -> some Commands {
        CommandGroup(replacing: .undoRedo) {
            Button(L10n.pick(isZh, "撤销", "Undo")) {
                model?.undo()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "z", key: "z", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(!(model?.snapshot.canUndo ?? false))

            Button(L10n.pick(isZh, "重做", "Redo")) {
                model?.redo()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "z", key: "z", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(!(model?.snapshot.canRedo ?? false))
        }

        CommandGroup(replacing: .pasteboard) {
            Button(L10n.pick(isZh, "剪切选区", "Cut")) {
                model?.cutSelection()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "x", key: "x", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "拷贝选区", "Copy")) {
                model?.copySelection()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "c", key: "c", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "粘贴为新图层", "Paste")) {
                model?.pasteClipboard()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "v", key: "v", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            if snap.activeLayerId != nil {
                let clearLabel: String = if !snap.selectedVectorStrokeIds.isEmpty {
                    L10n.pick(isZh, "删除选中矢量路径", "Delete Selected Vector Paths")
                } else if snap.hasSelection {
                    L10n.pick(isZh, "清除选区内容", "Clear Selection")
                } else {
                    L10n.pick(isZh, "清空当前图层", "Clear Layer")
                }
                Button(clearLabel) {
                    model?.clearActiveLayerOrSelection()
                }
                .disabled(model == nil)
            }
        }

        CommandGroup(after: .pasteboard) {
            Divider()

            Button(L10n.pick(isZh, "自由变换", "Free Transform")) {
                guard let model else { return }
                if model.snapshot.freeTransformActive {
                    model.commitFreeTransform()
                } else {
                    model.beginFreeTransform()
                }
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "t", key: "t", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "交换前景色/背景色", "Swap Foreground/Background")) {
                model?.swapColors()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "切换透明色擦除", "Toggle Transparent Color")) {
                model?.toggleTransparentErase()
            }
            .disabled(model == nil)
        }
    }

    @CommandsBuilder
    private func documentCommands(model: StudioModel?, isZh: Bool, snap: MacStudioSnapshot) -> some Commands {
        CommandMenu(L10n.pick(isZh, "图像", "Image")) {
            Button(L10n.pick(isZh, "调整画布尺寸…", "Resize Canvas…")) {
                model?.showResizeSheet = true
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "裁剪到选区", "Crop to Selection")) {
                model?.cropToSelection()
            }
            .disabled(!(model?.snapshot.hasSelection ?? false))

            Divider()

            Button(L10n.pick(isZh, "水平翻转画布文档", "Flip Document Horizontal")) {
                model?.flipCanvasDocumentHorizontal()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "垂直翻转画布文档", "Flip Document Vertical")) {
                model?.flipCanvasDocumentVertical()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "顺时针旋转画布 90°", "Rotate Document 90° CW")) {
                model?.rotateCanvasDocument90Cw()
            }
            .disabled(model == nil)
        }

        CommandMenu(L10n.pick(isZh, "图层", "Layer")) {
            Button(L10n.pick(isZh, "新建栅格图层", "New Raster Layer")) {
                model?.addRasterLayer()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "n", key: "n", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "新建矢量图层", "New Vector Layer")) {
                model?.addVectorLayer()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "新建图层组", "New Group")) {
                model?.addGroupLayer()
            }
            .disabled(model == nil)

            Menu(L10n.pick(isZh, "新建调整图层", "New Adjustment Layer")) {
                Button(L10n.pick(isZh, "色相 / 饱和度", "Hue / Saturation")) {
                    model?.addAdjustmentLayer(kind: "hue_saturation")
                }
                Button(L10n.pick(isZh, "亮度 / 对比度", "Brightness / Contrast")) {
                    model?.addAdjustmentLayer(kind: "brightness_contrast")
                }
                Button(L10n.pick(isZh, "色阶", "Levels")) {
                    model?.addAdjustmentLayer(kind: "levels")
                }
                Button(L10n.pick(isZh, "色调曲线", "Tone Curves")) {
                    model?.addAdjustmentLayer(kind: "curves")
                }
                Button(L10n.pick(isZh, "色彩平衡", "Color Balance")) {
                    model?.addAdjustmentLayer(kind: "color_balance")
                }
                Divider()
                Button(L10n.pick(isZh, "渐变映射", "Gradient Map")) {
                    model?.addGradientMapLayer(MacGradientStop.neutral)
                }
                Button(L10n.pick(isZh, "渐变映射 · 赛博蓝", "Gradient Map · Cyber Blue")) {
                    model?.applyPosterGradientMapPreset("gradient_map_cyber_blue")
                }
                Button(L10n.pick(isZh, "渐变映射 · 暖红胶片", "Gradient Map · Retro Warm")) {
                    model?.applyPosterGradientMapPreset("gradient_map_retro_warm")
                }
                Button(L10n.pick(isZh, "渐变映射 · 天使青柠", "Gradient Map · Angel Cyan")) {
                    model?.applyPosterGradientMapPreset("gradient_map_angel_cyan")
                }
                Button(L10n.pick(isZh, "渐变映射 · 黑白印刷", "Gradient Map · Mono Print")) {
                    model?.applyPosterGradientMapPreset("gradient_map_mono_print")
                }
                Button(L10n.pick(isZh, "渐变映射 · 酸性波普", "Gradient Map · Acid Pop")) {
                    model?.applyPosterGradientMapPreset("gradient_map_acid_pop")
                }
            }
            .disabled(model == nil)

            if let activeId = snap.activeLayerId {
                Divider()

                Button(L10n.pick(isZh, "复制当前图层", "Duplicate Layer")) {
                    model?.duplicateLayer(activeId)
                }
                .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "j", key: "j", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))

                Button(L10n.pick(isZh, "向下合并图层", "Merge Down")) {
                    model?.mergeLayerDown(activeId)
                }
                .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "e", key: "e", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))

                let activeLayer = snap.layers.first(where: { $0.id == activeId })
                if let activeLayer, activeLayer.kindId == "raster" {
                    Button(activeLayer.lockAlpha
                        ? L10n.pick(isZh, "解锁透明像素", "Unlock Alpha")
                        : L10n.pick(isZh, "锁定透明像素", "Lock Alpha")) {
                        model?.setLayerLockAlpha(activeId, locked: !activeLayer.lockAlpha)
                    }
                }
                if activeLayer?.kindId == "vector" {
                    Button(L10n.pick(isZh, "栅格化矢量图层", "Rasterize Vector Layer")) {
                        model?.rasterizeVectorLayer(activeId)
                    }
                }
                Button(L10n.pick(isZh, "矢量化栅格图层（当前笔刷重绘）", "Vectorize Raster Layer (Re-ink)")) {
                    model?.vectorizeActiveLayer()
                }
                .disabled(activeLayer?.kindId != "raster")

                Button(L10n.pick(isZh, "添加图层蒙版", "Add Layer Mask")) {
                    model?.addLayerMask(activeId)
                }

                Button(L10n.pick(isZh, "吹干图层", "Dry Layer")) {
                    model?.dryActiveLayer()
                }
                .disabled(!(snap.layers.first(where: { $0.id == activeId })?.hasWetMedia ?? false))

                Button(L10n.pick(isZh, "吹干全部图层", "Dry All Layers")) {
                    model?.dryAllLayers()
                }
                .disabled(!snap.hasDryableWetMedia)

                Button(L10n.pick(isZh, "清空当前图层", "Clear Layer")) {
                    model?.clearLayer(activeId)
                }

                Button(L10n.pick(isZh, "删除当前图层", "Delete Layer")) {
                    model?.deleteLayer(activeId)
                }
            }
        }

        CommandMenu(L10n.pick(isZh, "选择", "Select")) {
            Button(L10n.pick(isZh, "全选", "Select All")) {
                model?.selectAll()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "a", key: "a", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "取消选区", "Deselect")) {
                model?.deselect()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "d", key: "d", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(!(model?.snapshot.hasSelection ?? false))

            Button(L10n.pick(isZh, "反选", "Invert Selection")) {
                model?.invertSelection()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "i", key: "i", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Divider()

            Button(L10n.pick(isZh, "扩展选区 (+2px)", "Expand Selection (+2px)")) {
                model?.expandSelection(px: 2)
            }
            .disabled(!(model?.snapshot.hasSelection ?? false))

            Button(L10n.pick(isZh, "收缩选区 (-2px)", "Contract Selection (-2px)")) {
                model?.contractSelection(px: 2)
            }
            .disabled(!(model?.snapshot.hasSelection ?? false))

            Button(L10n.pick(isZh, "羽化选区 (4px)", "Feather Selection (4px)")) {
                model?.featherSelection(px: 4)
            }
            .disabled(!(model?.snapshot.hasSelection ?? false))

            if let activeId = snap.activeLayerId {
                Divider()
                Button(L10n.pick(isZh, "载入图层不透明度选区", "Select Layer Opacity")) {
                    model?.selectLayerOpacity(activeId)
                }
            }
        }
    }

    private func filterCommands(model: StudioModel?, isZh: Bool, snap: MacStudioSnapshot) -> some Commands {
        CommandMenu(L10n.pick(isZh, "滤镜", "Filter")) {
            Button(L10n.pick(isZh, "滤镜与实时调色浮窗…", "Filters & Live Adjustments Panel…")) {
                model?.showFilterPanel.toggle()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "u", key: "u", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Divider()

            Button(L10n.pick(isZh, "快速反色", "Invert Colors")) {
                model?.applyInvertColors()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "快速高斯模糊 (3px)", "Quick Gaussian Blur (3px)")) {
                model?.applyGaussianBlur(radius: 3.0)
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "快速描边 (2px)", "Quick Outline Stroke (2px)")) {
                model?.applyOutlineStroke(widthPx: 2.0, color: .black)
            }
            .disabled(model == nil)

            if !snap.plugins.isEmpty {
                Divider()
                Menu(L10n.pick(isZh, "扩展与线稿动作", "Plugin Actions")) {
                    Button(L10n.pick(isZh, "安装扩展 (.saierext)…", "Install Extension (.saierext)…")) {
                        model?.installPluginPanel()
                    }
                    .disabled(model == nil)

                    Button(L10n.pick(isZh, "重新加载扩展", "Reload Extensions")) {
                        registry.reloadPluginsAll()
                    }
                    .disabled(model == nil)

                    Divider()

                    ForEach(snap.plugins) { plugin in
                        Section(plugin.name) {
                            ForEach(plugin.actions) { action in
                                Button(action.hasParameters ? "\(action.label)…" : action.label) {
                                    model?.triggerPluginAction(plugin: plugin, action: action)
                                }
                                .disabled(model == nil || !plugin.enabled)
                            }
                        }
                    }
                }
                .disabled(model == nil)
            }
        }
    }

    private func viewCommands(model: StudioModel?, isZh: Bool, snap: MacStudioSnapshot) -> some Commands {
        CommandMenu(OperationHelpTopic.Menu.view.title(isZh: isZh)) {
            Button(L10n.pick(isZh, "放大", "Zoom In")) {
                model?.zoomBy(1.25)
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "equals", key: "=", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "缩小", "Zoom Out")) {
                model?.zoomBy(0.8)
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "minus", key: "-", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(OperationHelpTopic.actualPixels.copy(isZh: isZh).title) {
                model?.zoomActualPixels()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "0", key: "0", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(OperationHelpTopic.fitToWindow.copy(isZh: isZh).title) {
                model?.resetView()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "1", key: "1", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Divider()

            Button(OperationHelpTopic.mirror.copy(isZh: isZh).title) {
                model?.toggleFlipHorizontal()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "独立分屏校型浮窗", "Split Canvas Floating Panel")) {
                let next = snap.splitPreview.mode == "off" ? "canvas_mirror" : "off"
                model?.setSplitViewMode(next)
            }
            .disabled(model == nil)

            Button(OperationHelpTopic.resetRotation.copy(isZh: isZh).title) {
                model?.resetRotation()
            }
            .disabled(model == nil)

            Button(OperationHelpTopic.grid.copy(isZh: isZh).title) {
                model?.toggleGrid()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "apostrophe", key: "'", modifiers: [.command], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Divider()

            Menu(L10n.pick(isZh, "色彩管理与校样", "Color Management")) {
                let gamutOptions: [(id: String, label: String)] = [
                    ("srgb", "sRGB IEC61966-2.1"),
                    ("display_p3", "Display P3"),
                    ("adobe_rgb", "Adobe RGB (1998)"),
                    ("rec2020", "ITU-R BT.2020"),
                ]
                Menu(L10n.pick(isZh, "转换工作色域...", "Convert Working Profile")) {
                    ForEach(gamutOptions, id: \.id) { option in
                        Button {
                            model?.setDocumentColorGamut(option.id, convertPixels: true)
                        } label: {
                            if snap.documentGamut == option.id {
                                Label(option.label, systemImage: "checkmark")
                            } else {
                                Text(option.label)
                            }
                        }
                    }
                }

                Menu(L10n.pick(isZh, "指定配置文件 (不改像素)", "Assign Profile (No Convert)")) {
                    ForEach(gamutOptions, id: \.id) { option in
                        Button {
                            model?.setDocumentColorGamut(option.id, convertPixels: false)
                        } label: {
                            if snap.documentGamut == option.id {
                                Label(option.label, systemImage: "checkmark")
                            } else {
                                Text(option.label)
                            }
                        }
                    }
                }

                Divider()

                let proofOptions: [(id: String, label: String)] = [
                    ("off", L10n.pick(isZh, "关闭", "Off")),
                    ("japan_color_2001", "Japan Color 2001 Coated"),
                    ("fogra39", "FOGRA39 (ISO Coated v2)"),
                    ("swop_v2", "US Web Coated (SWOP v2)"),
                    ("uncoated_newsprint", L10n.pick(isZh, "未涂布新闻纸", "Uncoated Newsprint")),
                ]
                Menu(L10n.pick(isZh, "CMYK 软打样配置", "CMYK Soft Proofing")) {
                    ForEach(proofOptions, id: \.id) { option in
                        Button {
                            model?.setSoftProofProfile(option.id)
                        } label: {
                            if snap.softProofProfile == option.id {
                                Label(option.label, systemImage: "checkmark")
                            } else {
                                Text(option.label)
                            }
                        }
                    }
                }

                Button {
                    model?.toggleGamutWarning()
                } label: {
                    let title = L10n.pick(isZh, "色域溢出警告", "Gamut Warning")
                    if snap.softProofGamutWarning {
                        Label(title, systemImage: "checkmark")
                    } else {
                        Text(title)
                    }
                }

                if let tpl = snap.printTemplate {
                    Divider()
                    Menu(L10n.pick(isZh, "制品模板参考线", "Print Template Guides")) {
                        Button {
                            model?.togglePrintTemplateGuides()
                        } label: {
                            let title = L10n.pick(isZh, "显示参考线", "Show Print Guides")
                            if tpl.visible {
                                Label(title, systemImage: "checkmark")
                            } else {
                                Text(title)
                            }
                        }
                        Button {
                            model?.togglePrintTemplateMask()
                        } label: {
                            let title = L10n.pick(isZh, "成品外围遮罩预览", "Trim Mask Preview")
                            if tpl.showTrimMask {
                                Label(title, systemImage: "checkmark")
                            } else {
                                Text(title)
                            }
                        }
                        Divider()
                        Button(L10n.pick(isZh, "3D 实物样机预览…", "3D Print Mockup Preview…")) {
                            model?.showPrintMockup3DSheet = true
                        }
                        Button(L10n.pick(isZh, "清除制品模板", "Clear Print Template")) {
                            model?.clearPrintTemplate()
                        }
                    }
                } else {
                    Button(L10n.pick(isZh, "3D 实物样机预览…", "3D Print Mockup Preview…")) {
                        model?.showPrintMockup3DSheet = true
                    }
                }

                Button {
                    model?.toggleSimulatePaperWhite()
                } label: {
                    let title = L10n.pick(isZh, "模拟纸白", "Simulate Paper White")
                    if snap.softProofSimulatePaperWhite {
                        Label(title, systemImage: "checkmark")
                    } else {
                        Text(title)
                    }
                }

                let intentOptions: [(id: String, label: String)] = [
                    ("relative_colorimetric", L10n.pick(isZh, "相对比色", "Relative Colorimetric")),
                    ("perceptual", L10n.pick(isZh, "感知 (Perceptual)", "Perceptual")),
                ]
                Menu(L10n.pick(isZh, "渲染意图", "Rendering Intent")) {
                    ForEach(intentOptions, id: \.id) { option in
                        Button {
                            model?.setProofRenderingIntent(option.id)
                        } label: {
                            if snap.softProofRenderingIntent == option.id {
                                Label(option.label, systemImage: "checkmark")
                            } else {
                                Text(option.label)
                            }
                        }
                    }
                }
            }
            .disabled(model == nil)

            Divider()

            Button {
                model?.setImpastoLighting(
                    enabled: !snap.impastoLightingEnabled,
                    azimuthDeg: snap.impastoLightingAzimuthDeg,
                    elevationDeg: snap.impastoLightingElevationDeg,
                    strength: snap.impastoLightingStrength,
                    specular: snap.impastoLightingSpecular
                )
            } label: {
                let title = L10n.pick(isZh, "厚涂浮雕光照", "Impasto Relief Shading")
                if snap.impastoLightingEnabled {
                    Label(title, systemImage: "checkmark")
                } else {
                    Text(title)
                }
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "显示/隐藏左侧停靠栏", "Toggle Left Dock")) {
                model?.toggleLeftDock()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "1", key: "1", modifiers: [.command, .option], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "显示/隐藏右侧停靠栏", "Toggle Right Dock")) {
                model?.toggleRightDock()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "2", key: "2", modifiers: [.command, .option], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "快捷轮盘菜单", "Quick Access Menu")) {
                model?.showQuickAccessMenu.toggle()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "k", key: "k", modifiers: [.command, .shift], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Menu(L10n.pick(isZh, "工作区布局", "Workspace")) {
                let layout = snap.workspaceLayout
                Section(L10n.pick(isZh, "预设", "Presets")) {
                    ForEach(WorkspacePresetID.allCases) { preset in
                        Button {
                            model?.setWorkspacePreset(preset)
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
                                    model?.applyCustomWorkspace(name: name)
                                }
                                Button(L10n.pick(isZh, "删除", "Delete"), role: .destructive) {
                                    model?.deleteCustomWorkspace(name: name)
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
                    model?.showSaveWorkspaceSheet = true
                }

                Divider()

                Picker(
                    L10n.pick(isZh, "工具栏位置", "Tool Rail Side"),
                    selection: Binding(
                        get: { layout.toolStripSide },
                        set: { model?.setToolStripSide($0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "左侧", "Left")).tag("left")
                    Text(L10n.pick(isZh, "右侧", "Right")).tag("right")
                }

                Button(L10n.pick(isZh, "重置工作区布局", "Reset Workspace Layout")) {
                    model?.resetWorkspaceLayout()
                }
            }
            .disabled(model == nil)

            Menu(L10n.pick(isZh, "面板", "Panels")) {
                ForEach(StudioPanelID.allCases) { panelId in
                    let st = model?.panelState(panelId)
                    Menu(panelId.title(isZh: isZh)) {
                        Button(
                            (st?.hidden ?? false)
                                ? L10n.pick(isZh, "显示", "Show")
                                : L10n.pick(isZh, "隐藏", "Hide")
                        ) {
                            model?.togglePanelHidden(panelId)
                        }
                        Button(
                            (st?.floating ?? false)
                                ? L10n.pick(isZh, "停靠回侧栏", "Dock to Sidebar")
                                : L10n.pick(isZh, "弹出为浮窗", "Pop Out Floating")
                        ) {
                            model?.togglePanelFloating(panelId)
                        }
                        if !(st?.floating ?? false) {
                            Button(
                                (st?.side ?? "left") == "left"
                                    ? L10n.pick(isZh, "移至右侧停靠栏", "Move to Right Dock")
                                    : L10n.pick(isZh, "移至左侧停靠栏", "Move to Left Dock")
                            ) {
                                model?.togglePanelSide(panelId)
                            }
                        }
                    }
                }
            }
            .disabled(model == nil)

            Button {
                model?.toggleImmersive()
            } label: {
                if model?.isImmersive == true {
                    Label(L10n.pick(isZh, "专注模式 (Tab)", "Focus Mode (Tab)"), systemImage: "checkmark")
                } else {
                    Text(L10n.pick(isZh, "专注模式 (Tab)", "Focus Mode (Tab)"))
                }
            }
            .disabled(model == nil)

            if snap.tabs.count > 1 {
                Divider()
                Button(L10n.pick(isZh, "上一个画布标签", "Show Previous Tab")) {
                    let prev = (snap.activeTabIndex - 1 + snap.tabs.count) % snap.tabs.count
                    model?.switchDocumentTab(prev)
                }
                .keyboardShortcut(.tab, modifiers: [.control, .shift])

                Button(L10n.pick(isZh, "下一个画布标签", "Show Next Tab")) {
                    let next = (snap.activeTabIndex + 1) % snap.tabs.count
                    model?.switchDocumentTab(next)
                }
                .keyboardShortcut(.tab, modifiers: [.control])
            }

            Divider()

            Menu(L10n.pick(isZh, "外观模式", "Appearance")) {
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
            }

            Menu(L10n.pick(isZh, "界面语言", "Language")) {
                Button {
                    registry.setLocaleAll("zh-CN")
                } label: {
                    if isZh {
                        Label("简体中文", systemImage: "checkmark")
                    } else {
                        Text("简体中文")
                    }
                }
                Button {
                    registry.setLocaleAll("en-US")
                } label: {
                    if !isZh {
                        Label("English", systemImage: "checkmark")
                    } else {
                        Text("English")
                    }
                }
            }
        }
    }

    @CommandsBuilder
    private func studioCommands(model: StudioModel?, isZh: Bool, snap: MacStudioSnapshot) -> some Commands {
        CommandMenu(L10n.pick(isZh, "工具与协同", "Tools & Studio")) {
            ForEach(ToolDescriptor.railTools) { tool in
                let sc = model?.shortcutLabel(for: tool) ?? tool.shortcut
                Button("\(tool.label(isZh: isZh)) (\(sc))") {
                    model?.selectTool(tool.id)
                }
                .disabled(model == nil)
            }

            Divider()

            Button(L10n.pick(isZh, "独立参考图浮窗", "Reference Image Panel")) {
                model?.toggleReferenceWindow()
            }
            .optionalKeyboardShortcut(SaierMenuShortcuts.resolvedStaticShortcut(code: "r", key: "r", modifiers: [.command, .option], exportPsdShortcut: snap.exportPsdShortcut))
            .disabled(model == nil)

            Button(L10n.pick(isZh, "Blender 3D 联动", "Blender 3D Bridge")) {
                model?.showBlenderPopover = true
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "逐帧动画时间轴", "Animation Timeline")) {
                model?.toggleAnimationTimeline()
            }
            .disabled(model == nil)

            if snap.aiAssistEnabled {
                Button(L10n.pick(isZh, "AI 清稿勾线…", "AI Lineart Cleanup…")) {
                    model?.showAiCleanupSheet = true
                }
                .disabled(model == nil || snap.aiCleanupRunning)
            }

            Button(L10n.pick(isZh, "AI 提案分支对比演示", "Demo AI Proposal Branch")) {
                model?.triggerDemoAiProposal()
            }
            .disabled(model == nil)

            Divider()

            Button(L10n.pick(isZh, "画布内延时回放", "Replay in Canvas")) {
                model?.toggleReplayMode()
            }
            .disabled(model == nil)
        }

        CommandGroup(after: .windowArrangement) {
            Divider()

            Button(L10n.pick(isZh, "参考图浮动窗口", "Reference Image Panel")) {
                model?.toggleReferenceWindow()
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "分屏校型浮动窗口", "Split Preview Panel")) {
                let next = snap.splitPreview.mode == "off" ? "canvas_mirror" : "off"
                model?.setSplitViewMode(next)
            }
            .disabled(model == nil)

            Button(L10n.pick(isZh, "滤镜与实时调色浮动窗口", "Filters & Adjustments Panel")) {
                model?.showFilterPanel.toggle()
            }
            .disabled(model == nil)
        }
    }
}

@MainActor
final class AppDelegate: NSObject, NSApplicationDelegate {
    var registry: WorkspaceRegistry = WorkspaceRegistry.shared
    private var isReviewingTermination = false
    private var pendingDiscardModels: [StudioModel] = []
    var presentTerminationPrompt = UnsavedChangesPrompt.present
    var replyToTermination: @MainActor (Bool) -> Void = { NSApp.reply(toApplicationShouldTerminate: $0) }

    func applicationWillResignActive(_ notification: Notification) {
        registry.requestAutosaveAllDirty()
    }

    func applicationWillHide(_ notification: Notification) {
        registry.requestAutosaveAllDirty()
    }

    @objc private func workspaceWillSleepOrPowerOff(_ notification: Notification) {
        registry.flushAutosaveAllDirtySync()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        saier_studio_install_panic_hook()
        for name in [NSWorkspace.willSleepNotification, NSWorkspace.willPowerOffNotification] {
            NSWorkspace.shared.notificationCenter.addObserver(
                self, selector: #selector(workspaceWillSleepOrPowerOff(_:)), name: name, object: nil
            )
        }
        NSApp.setActivationPolicy(.regular)
        NSApp.activate(ignoringOtherApps: true)
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        registry.routeOpenedURLs(urls)
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        guard !flag, let openWindow = registry.openNewWorkspaceWindow else { return true }
        openWindow()
        // SwiftUI would otherwise open a second workspace for the same reopen event.
        return false
    }

    func applicationShouldTerminate(_ sender: NSApplication) -> NSApplication.TerminateReply {
        if isReviewingTermination {
            return .terminateLater
        }
        let dirty = registry.dirtyModels()
        guard !dirty.isEmpty else {
            return .terminateNow
        }

        isReviewingTermination = true
        NSApp.activate(ignoringOtherApps: true)

        if dirty.count == 1, let single = dirty.first {
            reviewDirtyModelsForTermination([single], usedDestinations: [])
            return .terminateLater
        }

        let isZh = registry.isZh
        let totalUnsavedDocs = dirty.reduce(0) { $0 + max($1.dirtyTabCount, 1) }
        let anchorWindow = registry.activeModel?.hostWindow ?? dirty.first?.hostWindow ?? NSApp.keyWindow
        if let anchorWindow {
            if anchorWindow.isMiniaturized {
                anchorWindow.deminiaturize(nil)
            }
            anchorWindow.makeKeyAndOrderFront(nil)
        }

        UnsavedChangesPrompt.presentMultiDocumentQuit(
            documentCount: totalUnsavedDocs,
            isZh: isZh,
            anchorWindow: anchorWindow
        ) { [weak self] action in
            guard let self else { return }
            switch action {
            case .reviewChanges:
                self.reviewDirtyModelsForTermination(dirty, usedDestinations: [])
            case .discardChanges:
                self.pendingDiscardModels = dirty
                self.finishTermination(true)
            case .cancel:
                self.finishTermination(false)
            }
        }
        return .terminateLater
    }

    func reviewDirtyModelsForTermination(
        _ remaining: [StudioModel],
        usedDestinations: Set<String>
    ) {
        guard let current = remaining.first else {
            finishTermination(true)
            return
        }
        let tail = Array(remaining.dropFirst())
        guard current.hasAnyUnsavedChanges else {
            reviewDirtyModelsForTermination(tail, usedDestinations: usedDestinations)
            return
        }

        let window = current.hostWindow ?? NSApp.keyWindow
        if let window {
            if window.isMiniaturized {
                window.deminiaturize(nil)
            }
            window.makeKeyAndOrderFront(nil)
        }

        presentTerminationPrompt(
            .quitSingle(title: current.documentTitle, dirtyTabCount: current.dirtyTabCount),
            current.isZh,
            window
        ) { [weak self] action in
            guard let self else { return }
            switch action {
            case .save:
                current.saveAllDirtyTabs(usedDestinations: usedDestinations) { [weak self] saved, nextDestinations in
                    guard let self else { return }
                    if saved {
                        self.reviewDirtyModelsForTermination(tail, usedDestinations: nextDestinations)
                    } else {
                        self.finishTermination(false)
                    }
                }
            case .dontSave:
                self.pendingDiscardModels.append(current)
                self.reviewDirtyModelsForTermination(tail, usedDestinations: usedDestinations)
            case .cancel:
                self.finishTermination(false)
            }
        }
    }

    private func finishTermination(_ shouldTerminate: Bool) {
        if shouldTerminate {
            for model in pendingDiscardModels { model.discardOwnedAutosaves() }
        } else {
            registry.requestAutosaveAllDirty()
        }
        pendingDiscardModels.removeAll()
        isReviewingTermination = false
        replyToTermination(shouldTerminate)
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        false
    }

    func applicationWillTerminate(_ notification: Notification) {
        NSWorkspace.shared.notificationCenter.removeObserver(self)
        registry.flushAutosaveAllDirtySync()
        registry.shutdownAll()
    }
}

private extension View {
    @ViewBuilder
    func optionalKeyboardShortcut(_ shortcut: KeyboardShortcut?) -> some View {
        if let shortcut {
            keyboardShortcut(shortcut)
        } else {
            self
        }
    }
}
