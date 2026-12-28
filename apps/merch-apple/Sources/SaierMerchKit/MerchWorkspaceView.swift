import PhotosUI
import SwiftUI
import UniformTypeIdentifiers

#if os(macOS)
import AppKit
#else
import UIKit
#endif

private enum MobileSheetTab: String, CaseIterable, Identifiable {
    case params
    case templates
    case preflight

    var id: String { rawValue }
    var labelZh: String {
        switch self {
        case .params: "当前参数"
        case .templates: "制品模板"
        case .preflight: "印前体检"
        }
    }
}

/// Flagship 3-column Apple HIG / macOS 26 & iOS 26 Liquid Glass workspace:
/// - macOS / iPadOS: `NavigationSplitView` Left Template Library Sidebar + Unobstructed Metal Stage
///   with contextual floating glass HUDs + Context-Focused Right `.inspector`.
/// - iPhone: Full-bleed stage + floating Liquid Glass bottom dock (with 32pt right-edge fade) +
///   3-tab inspector drawer (`当前参数 / 制品模板 / 印前体检`).
public struct MerchWorkspaceView: View {
    @Bindable public var bridge: MerchEngineBridge
    @State private var columnVisibility: NavigationSplitViewVisibility = .all
    @State private var showInspector = true
    @State private var showMobileSheet = false
    @State private var mobileSheetTab: MobileSheetTab = .params
    @State private var showPreflight = false
    @State private var showPreflightGateAlert = false
    @State private var showAIAssistant = false
    @State private var templateSearch = ""
    @State private var selectedPhotoItem: PhotosPickerItem?
    @State private var selectedFoilItem: PhotosPickerItem?
    @State private var errorAlertMessage: String?
    @State private var toastMessage: String?
    @State private var toastUndoSteps = 0
    @State private var toastTask: Task<Void, Never>?
    @State private var isExportingVideo = false
    @State private var isDropTargeted = false
    @State private var showShareSheet = false
    @State private var shareURL: URL?

    private static let sidebarCategoryOrder: [MerchCategory] = [.badge, .acrylic, .paper, .book]

    #if os(iOS)
    @Environment(\.horizontalSizeClass) private var sizeClass
    #endif

    public init(bridge: MerchEngineBridge) {
        self.bridge = bridge
    }

    private var isCompact: Bool {
        #if os(iOS)
        return sizeClass == .compact
        #else
        return false
        #endif
    }

    public var body: some View {
        Group {
            if isCompact {
                compactLayout
            } else {
                regularLayout
            }
        }
        .preferredColorScheme(bridge.state.theme == .dark ? .dark : .light)
        .sheet(isPresented: $showPreflight) {
            preflightSheet
        }
        .sheet(isPresented: $showAIAssistant) {
            MerchAIAssistantView(
                bridge: bridge,
                onExport: { kind in
                    handleAIExport(kind: kind)
                },
                onOpenPreflight: {
                    showAIAssistant = false
                    if isCompact {
                        mobileSheetTab = .preflight
                        showMobileSheet = true
                    } else {
                        showPreflight = true
                    }
                },
                onRecordExecuted: { record in
                    showToast(record.summary, undoSteps: record.undoStepsCount)
                }
            )
        }
        #if os(iOS)
        .sheet(isPresented: $showShareSheet) {
            if let shareURL {
                ActivityShareSheet(items: [shareURL])
            }
        }
        #endif
        .onAppear {
            bridge.onOpenAIAssistant = { showAIAssistant = true }
            bridge.onToggleInspector = {
                if isCompact {
                    showMobileSheet.toggle()
                } else {
                    withAnimation(.easeInOut(duration: 0.18)) {
                        showInspector.toggle()
                    }
                }
            }
            bridge.onToggleSidebar = {
                if !isCompact {
                    withAnimation(.easeInOut(duration: 0.18)) {
                        columnVisibility = columnVisibility == .detailOnly ? .all : .detailOnly
                    }
                }
            }
            bridge.onOpenPreflight = {
                if isCompact {
                    mobileSheetTab = .preflight
                    showMobileSheet = true
                } else {
                    showPreflight = true
                }
            }
        }
        .onChange(of: selectedPhotoItem) { _, item in
            guard let item else { return }
            Task {
                if let data = try? await item.loadTransferable(type: Data.self) {
                    if bridge.importImageData(data, name: "photo.png") {
                        showToast("已导入图片")
                    } else {
                        errorAlertMessage = bridge.lastError ?? "无法导入所选图片。"
                    }
                }
            }
        }
        .onChange(of: selectedFoilItem) { _, item in
            guard let item else { return }
            Task {
                if let data = try? await item.loadTransferable(type: Data.self) {
                    if bridge.importFoilMaskData(data) {
                        showToast("已导入局部烫印图层")
                    } else {
                        errorAlertMessage = bridge.lastError ?? "烫印图层导入失败。"
                    }
                }
            }
        }
        .alert("印前检查提醒", isPresented: $showPreflightGateAlert) {
            Button("查看检查报告") {
                if isCompact {
                    mobileSheetTab = .preflight
                    showMobileSheet = true
                } else {
                    showPreflight = true
                }
            }
            Button("仍要导出印刷稿", role: .destructive) { performExportPNG(kind: "print") }
            Button("取消", role: .cancel) {}
        } message: {
            let count = bridge.state.preflight?.totalIssueCount ?? 0
            Text("当前稿件存在 \(count) 项印前提醒，建议先核对分辨率、出血、安全区或刀线。")
        }
        .alert("操作提示", isPresented: Binding(
            get: { errorAlertMessage != nil },
            set: { if !$0 { errorAlertMessage = nil } }
        )) {
            Button("确定", role: .cancel) { errorAlertMessage = nil }
        } message: {
            Text(errorAlertMessage ?? "")
        }
        .onKeyPress("f") {
            if isCompact {
                showMobileSheet.toggle()
            } else {
                withAnimation(.easeInOut(duration: 0.18)) {
                    showInspector.toggle()
                }
            }
            return .handled
        }
        .onKeyPress(.escape) {
            if bridge.state.viewMode != .flat {
                bridge.setViewMode(.flat)
                return .handled
            }
            return .ignored
        }
    }

    // MARK: - 3-Column Desktop / iPadOS Layout

    private var regularLayout: some View {
        NavigationSplitView(columnVisibility: $columnVisibility) {
            templateLibrarySidebar
                .navigationSplitViewColumnWidth(min: 228, ideal: 256, max: 300)
        } detail: {
            stageContainer
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .navigationTitle("云造")
                #if os(macOS)
                .navigationSubtitle("\(bridge.state.spec.name_zh) · \(Int(bridge.state.spec.trim_width_mm))×\(Int(bridge.state.spec.trim_height_mm)) mm · \(Int(bridge.state.spec.dpi)) DPI")
                #endif
                .inspector(isPresented: $showInspector) {
                    focusedInspectorScroll
                        .inspectorColumnWidth(min: 272, ideal: 304, max: 360)
                        #if os(macOS)
                        .controlSize(.small)
                        #endif
                }
                .toolbar {
                    ToolbarItem(placement: .principal) {
                        Picker("视图模式", selection: Binding(
                            get: { bridge.state.viewMode },
                            set: { bridge.setViewMode($0) }
                        )) {
                            ForEach(MerchViewMode.allCases) { mode in
                                Text(mode.shortLabelZh).tag(mode)
                            }
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .frame(minWidth: 280, maxWidth: 420)
                    }

                    ToolbarItemGroup(placement: .primaryAction) {
                        importArtworkButton

                        Button {
                            showAIAssistant = true
                        } label: {
                            Label("AI 操作", systemImage: "sparkles")
                        }
                        .help("AI 操作助手 (⌘K)")

                        exportMenu

                        Button {
                            bridge.setTheme(bridge.state.theme == .light ? .dark : .light)
                        } label: {
                            Label("外观", systemImage: bridge.state.theme == .light ? "moon" : "sun.max")
                        }
                        .help("切换外观")

                        Button {
                            withAnimation(.easeInOut(duration: 0.18)) {
                                showInspector.toggle()
                            }
                        } label: {
                            Label("检查器", systemImage: "sidebar.right")
                        }
                        .help("显示/隐藏检查器 (⌥⌘I / F)")
                    }
                }
        }
    }

    // MARK: - Left Template Library Sidebar

    private var filteredTemplatesByCategory: [(MerchCategory, [MerchTemplatePreset])] {
        let q = templateSearch.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return Self.sidebarCategoryOrder.compactMap { cat in
            let items = bridge.templates.filter { preset in
                guard preset.spec.category == cat else { return false }
                if q.isEmpty { return true }
                return preset.spec.name_zh.lowercased().contains(q)
                    || preset.spec.name_en.lowercased().contains(q)
                    || preset.id.lowercased().contains(q)
                    || "\(Int(preset.spec.trim_width_mm))x\(Int(preset.spec.trim_height_mm))".contains(q)
            }
            return items.isEmpty ? nil : (cat, items)
        }
    }

    private var templateLibrarySidebar: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                TextField("搜索 21 套制品模板", text: $templateSearch)
                    .textFieldStyle(.plain)
                    .font(.callout)
                if !templateSearch.isEmpty {
                    Button {
                        templateSearch = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .background(Color.secondary.opacity(0.10), in: Capsule())
            .padding(.horizontal, 12)
            .padding(.top, 10)
            .padding(.bottom, 6)

            templateListView(selectionClosesSheet: false)
                .frame(maxWidth: .infinity, maxHeight: .infinity)

            sidebarFooter
        }
    }

    private func templateListView(selectionClosesSheet: Bool) -> some View {
        ScrollView(.vertical) {
            LazyVStack(alignment: .leading, spacing: 2) {
                if filteredTemplatesByCategory.isEmpty {
                    Text("未找到匹配的制品模板")
                        .font(.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 24)
                } else {
                    ForEach(Array(filteredTemplatesByCategory.enumerated()), id: \.element.0.id) { index, group in
                        let (category, items) = group
                        Label(category.shortLabelZh, systemImage: categorySymbol(category))
                            .font(.caption.weight(.semibold))
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 6)
                            .padding(.top, index == 0 ? 4 : 12)
                            .padding(.bottom, 4)

                        ForEach(items) { preset in
                            let isSelected = bridge.state.spec.id == preset.id
                            Button {
                                bridge.selectTemplate(id: preset.id)
                                if selectionClosesSheet {
                                    mobileSheetTab = .params
                                }
                            } label: {
                                HStack(spacing: 10) {
                                    MerchTemplateSilhouetteView(spec: preset.spec, isSelected: isSelected)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(preset.spec.name_zh)
                                            .font(.callout.weight(isSelected ? .semibold : .regular))
                                            .foregroundStyle(isSelected ? Color.accentColor : Color.primary)
                                            .lineLimit(1)
                                        Text("\(Int(preset.spec.trim_width_mm))×\(Int(preset.spec.trim_height_mm)) mm")
                                            .font(.caption2.monospacedDigit())
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer(minLength: 4)
                                    if isSelected {
                                        Image(systemName: "checkmark.circle.fill")
                                            .font(.caption)
                                            .foregroundStyle(Color.accentColor)
                                    }
                                }
                                .padding(.vertical, 5)
                                .padding(.horizontal, 8)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .contentShape(RoundedRectangle(cornerRadius: 8))
                                .background(
                                    isSelected ? Color.accentColor.opacity(0.12) : Color.clear,
                                    in: RoundedRectangle(cornerRadius: 8)
                                )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
            }
            .padding(.horizontal, 12)
            .padding(.top, 2)
            .padding(.bottom, 12)
        }
        .verticalScrollEdgeFade(top: 16, bottom: 28)
    }

    private func categorySymbol(_ cat: MerchCategory) -> String {
        switch cat {
        case .badge: "circle.circle"
        case .acrylic: "sparkles.rectangle.stack"
        case .paper: "doc.plaintext"
        case .book: "book.closed"
        }
    }

    private var sidebarFooter: some View {
        VStack(spacing: 0) {
            Divider()

            VStack(spacing: 8) {
                // Active Artwork Row
                HStack(spacing: 8) {
                    Image(systemName: bridge.isDemoMode ? "wand.and.stars" : "photo")
                        .font(.caption)
                        .foregroundStyle(bridge.isDemoMode ? Color.accentColor : Color.secondary)
                        .frame(width: 20)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(bridge.state.artworkName.isEmpty ? "未导入图稿" : bridge.state.artworkName)
                            .font(.caption.weight(.medium))
                            .lineLimit(1)
                        Text(bridge.isDemoMode ? "小云示例模式" : "\(bridge.state.artworkSize[0])×\(bridge.state.artworkSize[1]) px")
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 4)
                    compactImportTrigger
                }
                .padding(.horizontal, 10)
                .padding(.vertical, 7)
                .background(Color.secondary.opacity(0.08), in: RoundedRectangle(cornerRadius: MerchRadius.sm))

                // Interactive Preflight Health Card
                Button {
                    showPreflight = true
                } label: {
                    let count = bridge.state.preflight?.totalIssueCount ?? 0
                    let ppi = Int((bridge.state.preflight?.resolution.effectivePpi ?? 0).rounded())
                    let bleed = bridge.state.preflight?.bleed.mm ?? bridge.state.spec.bleed_mm
                    HStack(spacing: 8) {
                        Image(systemName: count == 0 ? "checkmark.shield.fill" : "exclamationmark.triangle.fill")
                            .foregroundStyle(count == 0 ? Color.green : Color.orange)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(count == 0 ? "印前体检通过" : "印前提醒 · \(count) 项")
                                .font(.caption.weight(.semibold))
                                .foregroundStyle(.primary)
                            Text(bridge.state.preflight == nil
                                ? "点击查看完整检查项"
                                : "\(ppi) PPI · 出血 \(String(format: "%.1f", bleed)) mm")
                                .font(.caption2.monospacedDigit())
                                .foregroundStyle(.secondary)
                        }
                        Spacer()
                        Image(systemName: "chevron.right")
                            .font(.caption2)
                            .foregroundStyle(.tertiary)
                    }
                    .padding(.horizontal, 10)
                    .padding(.vertical, 8)
                    .background(
                        (count == 0 ? Color.green : Color.orange).opacity(0.10),
                        in: RoundedRectangle(cornerRadius: MerchRadius.sm)
                    )
                }
                .buttonStyle(.plain)
            }
            .padding(.horizontal, 12)
            .padding(.top, 10)
            .padding(.bottom, 10)
        }
    }

    @ViewBuilder
    private var compactImportTrigger: some View {
        #if os(macOS)
        Button("更换") {
            presentMacImportPanel()
        }
        .font(.caption2.weight(.medium))
        .buttonStyle(.bordered)
        .controlSize(.mini)
        #else
        PhotosPicker(selection: $selectedPhotoItem, matching: .images) {
            Text("更换")
                .font(.caption2.weight(.medium))
        }
        .buttonStyle(.bordered)
        .controlSize(.mini)
        #endif
    }

    // MARK: - iPhone Compact Layout

    private var compactLayout: some View {
        NavigationStack {
            ZStack(alignment: .bottom) {
                stageContainer
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                    .ignoresSafeArea(edges: .bottom)

                floatingCompactDock
                    .padding(.horizontal, MerchSpacing.md)
                    .padding(.bottom, MerchSpacing.sm)
            }
            .navigationTitle("云造")
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                #if os(iOS)
                ToolbarItem(placement: .topBarLeading) {
                    PhotosPicker(selection: $selectedPhotoItem, matching: .images) {
                        Image(systemName: "photo.badge.plus")
                    }
                }
                ToolbarItem(placement: .topBarTrailing) {
                    HStack(spacing: 12) {
                        Button {
                            showAIAssistant = true
                        } label: {
                            Image(systemName: "sparkles")
                        }
                        .accessibilityLabel("AI 操作助手")

                        Button {
                            bridge.setTheme(bridge.state.theme == .light ? .dark : .light)
                        } label: {
                            Image(systemName: bridge.state.theme == .light ? "moon" : "sun.max")
                        }

                        Button {
                            mobileSheetTab = .preflight
                            showMobileSheet = true
                        } label: {
                            let count = bridge.state.preflight?.totalIssueCount ?? 0
                            Image(systemName: count == 0 ? "checkmark.shield" : "exclamationmark.shield")
                                .foregroundStyle(count == 0 ? Color.primary : Color.orange)
                        }

                        exportMenu
                    }
                }
                #endif
            }
            .sheet(isPresented: $showMobileSheet) {
                compactInspectorSheet
            }
        }
    }

    private var compactInspectorSheet: some View {
        NavigationStack {
            VStack(spacing: 0) {
                Picker("面板", selection: $mobileSheetTab) {
                    ForEach(MobileSheetTab.allCases) { tab in
                        Text(tab.labelZh).tag(tab)
                    }
                }
                .pickerStyle(.segmented)
                .padding(.horizontal, 14)
                .padding(.vertical, 8)

                Divider()

                switch mobileSheetTab {
                case .params:
                    focusedInspectorScroll
                case .templates:
                    VStack(spacing: 0) {
                        HStack(spacing: 6) {
                            Image(systemName: "magnifyingglass")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                            TextField("搜索 21 套制品模板", text: $templateSearch)
                                .textFieldStyle(.plain)
                                .font(.callout)
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(Color.secondary.opacity(0.10), in: Capsule())
                        .padding(.horizontal, 14)
                        .padding(.vertical, 8)
                        templateListView(selectionClosesSheet: true)
                    }
                case .preflight:
                    preflightListView
                }
            }
            .navigationTitle(mobileSheetTab.labelZh)
            #if os(iOS)
            .navigationBarTitleDisplayMode(.inline)
            #endif
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("完成") { showMobileSheet = false }
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    // MARK: - Stage & Contextual Floating Liquid Glass HUDs

    private var stageContainer: some View {
        ZStack {
            MetalStageView(bridge: bridge)
                .frame(maxWidth: .infinity, maxHeight: .infinity)

            if let toastMessage {
                VStack {
                    HStack(spacing: MerchSpacing.sm) {
                        Image(systemName: "checkmark.circle.fill")
                            .foregroundStyle(.green)
                        Text(toastMessage)
                            .font(.caption.weight(.medium))
                        if toastUndoSteps > 0 {
                            Button("撤销") {
                                MerchAIAgent.undoLast(steps: toastUndoSteps, on: bridge)
                                self.toastMessage = nil
                                self.toastUndoSteps = 0
                            }
                            .font(.caption.weight(.semibold))
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                        }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .merchGlassSurface(in: Capsule(), interactive: toastUndoSteps > 0)
                    .padding(.top, MerchSpacing.md)
                    Spacer()
                }
                .transition(.move(edge: .top).combined(with: .opacity))
            }

            VStack {
                Spacer()
                contextualStageHUD
                    .padding(.bottom, isCompact ? 102 : 18)
            }

            if isDropTargeted {
                RoundedRectangle(cornerRadius: 14)
                    .strokeBorder(Color.accentColor, style: StrokeStyle(lineWidth: 2.5, dash: [8, 5]))
                    .background(Color.accentColor.opacity(0.08), in: RoundedRectangle(cornerRadius: 14))
                    .overlay {
                        Label("松手导入图片或 .saiermerch 工程", systemImage: "arrow.down.doc")
                            .font(.headline)
                            .padding(.horizontal, 18)
                            .padding(.vertical, 10)
                            .merchGlassSurface(in: Capsule())
                    }
                    .padding(14)
                    .allowsHitTesting(false)
            }
        }
        .onDrop(of: [.fileURL], isTargeted: $isDropTargeted) { providers in
            guard let provider = providers.first else { return false }
            _ = provider.loadObject(ofClass: URL.self) { url, _ in
                guard let url else { return }
                Task { @MainActor in
                    if bridge.importFileURL(url) {
                        showToast("已导入 \(url.lastPathComponent)")
                    } else {
                        errorAlertMessage = bridge.lastError ?? "无法导入该文件。"
                    }
                }
            }
            return true
        }
    }

    @ViewBuilder
    private var contextualStageHUD: some View {
        switch bridge.state.viewMode {
        case .flat:
            flatQuickFitHUD
        case .showcase, .mockup3d:
            craftQuickFinishHUD
        case .booth:
            boothQuickPaletteHUD
        case .compare:
            compareOverlayBar
        case .motion:
            motionOverlayControls
        }
    }

    private var flatQuickFitHUD: some View {
        MerchGlassGroup(spacing: 6) {
            HStack(spacing: 6) {
                hudPillButton("铺满") { bridge.fitArtwork(mode: "cover") }
                hudPillButton("适应") { bridge.fitArtwork(mode: "contain") }
                hudPillButton("居中") { bridge.fitArtwork(mode: "center") }
                hudPillButton("重置") { bridge.fitArtwork(mode: "reset") }
                Divider()
                    .frame(height: 14)
                Text(String(format: "%.0f%%", bridge.state.transform.scale * 100))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 38)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .merchGlassSurface(in: Capsule(), interactive: true)
        }
    }

    private var craftQuickFinishHUD: some View {
        MerchGlassGroup(spacing: 6) {
            HStack(spacing: 6) {
                ForEach(MerchFinish.allCases) { finish in
                    let active = bridge.state.styling.finish == finish
                    Button(finish.labelZh) {
                        var s = bridge.state.styling
                        s.finish = finish
                        bridge.setStyling(s)
                    }
                    .font(.caption.weight(active ? .semibold : .medium))
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .foregroundStyle(active ? Color.accentColor : Color.primary)
                    .background(active ? Color.accentColor.opacity(0.16) : Color.clear, in: Capsule())
                    .buttonStyle(.plain)
                }
                if bridge.state.viewMode == .mockup3d {
                    Divider()
                        .frame(height: 14)
                    hudPillButton("重置视角") {
                        bridge.setCamera(yawRad: -0.45, pitchRad: 0.18, zoom: 1.0)
                    }
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .merchGlassSurface(in: Capsule(), interactive: true)
        }
    }

    private var boothQuickPaletteHUD: some View {
        MerchGlassGroup(spacing: 8) {
            HStack(spacing: 8) {
                ForEach(MerchPalette.allCases) { palette in
                    let active = bridge.state.poster.palette == palette
                    Button {
                        var p = bridge.state.poster
                        p.palette = palette
                        bridge.setPoster(p)
                    } label: {
                        HStack(spacing: 5) {
                            Circle()
                                .fill(paletteSwatch(palette))
                                .frame(width: 11, height: 11)
                                .overlay(Circle().strokeBorder(.primary.opacity(active ? 0.65 : 0.18), lineWidth: active ? 1.2 : 0.6))
                            Text(palette.labelZh)
                                .font(.caption.weight(active ? .semibold : .medium))
                        }
                        .padding(.horizontal, 8)
                        .padding(.vertical, 5)
                        .background(active ? Color.accentColor.opacity(0.14) : Color.clear, in: Capsule())
                    }
                    .buttonStyle(.plain)
                }
                Divider()
                    .frame(height: 14)
                Button {
                    exportPosterPNG()
                } label: {
                    Label("导出展示图", systemImage: "square.and.arrow.up")
                        .font(.caption.weight(.semibold))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.mini)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .merchGlassSurface(in: Capsule(), interactive: true)
        }
    }

    private func paletteSwatch(_ palette: MerchPalette) -> Color {
        switch palette {
        case .sakura: Color(red: 0.93, green: 0.72, blue: 0.78)
        case .sky: Color(red: 0.60, green: 0.78, blue: 0.90)
        case .oat: Color(red: 0.86, green: 0.76, blue: 0.62)
        }
    }

    private func hudPillButton(_ title: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .font(.caption.weight(.medium))
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .contentShape(Capsule())
            .buttonStyle(.plain)
    }

    private var floatingCompactDock: some View {
        MerchGlassGroup(spacing: 10) {
            HStack(spacing: 10) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        ForEach(MerchViewMode.allCases) { mode in
                            let active = bridge.state.viewMode == mode
                            Button {
                                bridge.setViewMode(mode)
                            } label: {
                                Label(mode.shortLabelZh, systemImage: mode.symbolName)
                                    .font(.caption.weight(active ? .semibold : .medium))
                                    .padding(.horizontal, 11)
                                    .padding(.vertical, 8)
                                    .foregroundStyle(active ? Color.accentColor : Color.primary)
                                    .background(
                                        active ? Color.accentColor.opacity(0.16) : Color.clear,
                                        in: Capsule()
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(.horizontal, 6)
                    .padding(.vertical, 5)
                }
                .rightScrollEdgeFade(width: 32)
                .merchGlassSurface(in: Capsule(), interactive: true)

                Button {
                    mobileSheetTab = .params
                    showMobileSheet = true
                } label: {
                    Image(systemName: "slider.horizontal.3")
                        .font(.body.weight(.semibold))
                        .frame(width: 44, height: 44)
                        .foregroundStyle(.white)
                        .background(Color.accentColor, in: Circle())
                }
                .buttonStyle(.plain)
                .shadow(color: Color.accentColor.opacity(0.28), radius: 8, y: 3)
                .accessibilityLabel("打开参数面板")
            }
        }
    }

    private var compareOverlayBar: some View {
        MerchGlassGroup(spacing: 8) {
            HStack(spacing: 8) {
                ForEach(MerchCompareAngle.allCases) { angle in
                    let active = bridge.state.compareAngle == angle
                    Button(angle.labelZh) {
                        bridge.setCompare(reference: bridge.state.compareRef, angle: angle)
                    }
                    .font(.caption.weight(active ? .semibold : .medium))
                    .padding(.horizontal, 10)
                    .padding(.vertical, 5)
                    .foregroundStyle(active ? Color.accentColor : Color.primary)
                    .background(active ? Color.accentColor.opacity(0.15) : Color.clear, in: Capsule())
                    .buttonStyle(.plain)
                }
                Divider()
                    .frame(height: 16)
                Text("\(Int((bridge.state.compareTiltDeg ?? 60).rounded()))°")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .frame(minWidth: 32)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 7)
            .merchGlassSurface(in: Capsule(), interactive: true)
        }
    }

    private var motionOverlayControls: some View {
        MerchGlassGroup(spacing: 8) {
            HStack(spacing: 12) {
                Button {
                    bridge.setMotionPlaying(!bridge.state.motionPlaying)
                } label: {
                    Image(systemName: bridge.state.motionPlaying ? "pause.fill" : "play.fill")
                        .frame(width: 28, height: 28)
                }
                .buttonStyle(.borderedProminent)
                .clipShape(Circle())

                Slider(
                    value: Binding(
                        get: {
                            bridge.state.motion.action == .swing
                                ? (bridge.state.motionPose.amount + 1.0) * 0.5
                                : bridge.state.motionPose.amount
                        },
                        set: { v in
                            let mapped = bridge.state.motion.action == .swing ? v * 2.0 - 1.0 : v
                            bridge.scrubMotion(amount: mapped)
                        }
                    ),
                    in: 0...1
                )
                .frame(width: isCompact ? 136 : 180)

                Button {
                    bridge.resetMotion()
                } label: {
                    Image(systemName: "arrow.counterclockwise")
                }
                .buttonStyle(.bordered)
                .clipShape(Circle())
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 8)
            .merchGlassSurface(in: Capsule(), interactive: true)
        }
    }

    // MARK: - Context-Focused Right Inspector

    private var focusedInspectorScroll: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 16) {
                // Active view mode header
                HStack(spacing: 8) {
                    Image(systemName: bridge.state.viewMode.symbolName)
                        .foregroundStyle(Color.accentColor)
                    Text(bridge.state.viewMode.labelZh)
                        .font(.headline)
                    Spacer()
                }

                Divider()

                switch bridge.state.viewMode {
                case .flat:
                    inspectorSectionHeader("图片调整", symbol: "photo")
                    imageTransformSection
                    Divider()
                    inspectorSectionHeader("尺寸、规格与参考线", symbol: "ruler")
                    specAndGuidesSection
                case .showcase, .mockup3d:
                    inspectorSectionHeader("工艺与材质", symbol: "sparkles")
                    craftSection
                    Divider()
                    inspectorSectionHeader("厚度与软打样", symbol: "square.stack.3d.up")
                    thicknessAndProofSection
                case .booth:
                    inspectorSectionHeader("同人摊位展示", symbol: "storefront")
                    posterSection
                    Divider()
                    inspectorSectionHeader("快捷表面与烫印", symbol: "sparkles")
                    quickCraftPickers
                case .compare:
                    inspectorSectionHeader("尺寸对比", symbol: "arrow.left.and.right.square")
                    compareSection
                case .motion:
                    inspectorSectionHeader("互动试玩", symbol: "play.circle")
                    motionSection
                }
            }
            .padding(14)
        }
    }

    private func inspectorSectionHeader(_ title: String, symbol: String) -> some View {
        Label(title, systemImage: symbol)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(.primary)
    }

    private var imageTransformSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text("缩放")
                    .font(.caption)
                Spacer()
                Text(String(format: "%.0f%%", bridge.state.transform.scale * 100))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { bridge.state.transform.scale },
                    set: { val in
                        var t = bridge.state.transform
                        t.scale = val
                        bridge.setTransform(t, live: true)
                    }
                ),
                in: 0.2...4.0
            )

            HStack {
                Text("旋转")
                    .font(.caption)
                Spacer()
                Text(String(format: "%.0f°", bridge.state.transform.rotation))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { bridge.state.transform.rotation },
                    set: { val in
                        var t = bridge.state.transform
                        t.rotation = val.rounded()
                        bridge.setTransform(t, live: true)
                    }
                ),
                in: -180...180
            )

            HStack(spacing: 6) {
                Button("铺满") { bridge.fitArtwork(mode: "cover") }
                Button("适应") { bridge.fitArtwork(mode: "contain") }
                Button("居中") { bridge.fitArtwork(mode: "center") }
                Button("重置") { bridge.fitArtwork(mode: "reset") }
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
        }
    }

    private var specAndGuidesSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Spacer()
                Button("重置规格") { bridge.resetSpec() }
                    .font(.caption)
            }

            HStack(spacing: 8) {
                numberRow("成品宽", unit: "mm", value: bridge.state.spec.trim_width_mm) {
                    bridge.updateSpec(["trim_width_mm": $0])
                }
                numberRow("成品高", unit: "mm", value: bridge.state.spec.trim_height_mm) {
                    bridge.updateSpec(["trim_height_mm": $0])
                }
            }
            HStack(spacing: 8) {
                numberRow("出血", unit: "mm", value: bridge.state.spec.bleed_mm) {
                    bridge.updateSpec(["bleed_mm": $0])
                }
                numberRow("安全区", unit: "mm", value: bridge.state.spec.safe_margin_mm) {
                    bridge.updateSpec(["safe_margin_mm": $0])
                }
            }
            if bridge.state.spec.shape == "rounded_rect" {
                numberRow("圆角", unit: "mm", value: bridge.state.spec.corner_radius_mm) {
                    bridge.updateSpec(["corner_radius_mm": $0])
                }
            }
            if let spine = bridge.state.spec.spine_width_mm {
                numberRow("书脊宽度", unit: "mm", value: spine) {
                    bridge.updateSpec(["spine_width_mm": max(0.5, $0)])
                }
            }
            if let bottom = bridge.state.spec.safe_margin_bottom_mm {
                numberRow("底部安全区", unit: "mm", value: bottom) {
                    bridge.updateSpec(["safe_margin_bottom_mm": $0])
                }
            }
            if let hole = bridge.state.spec.punch_hole_mm {
                HStack(spacing: 8) {
                    numberRow("挂孔距顶", unit: "mm", value: hole.offset_top_mm) {
                        bridge.updateSpec(["punch_hole_mm": ["offset_top_mm": $0, "diameter_mm": hole.diameter_mm]])
                    }
                    numberRow("孔径", unit: "mm", value: hole.diameter_mm) {
                        bridge.updateSpec(["punch_hole_mm": ["offset_top_mm": hole.offset_top_mm, "diameter_mm": $0]])
                    }
                }
            }
            if let slot = bridge.state.spec.standee_slot_mm {
                HStack(spacing: 8) {
                    numberRow("插槽宽", unit: "mm", value: slot.width_mm) {
                        bridge.updateSpec(["standee_slot_mm": ["width_mm": $0, "height_mm": slot.height_mm]])
                    }
                    numberRow("插槽高", unit: "mm", value: slot.height_mm) {
                        bridge.updateSpec(["standee_slot_mm": ["width_mm": slot.width_mm, "height_mm": $0]])
                    }
                }
            }

            HStack {
                Text("输出 DPI")
                    .font(.caption)
                Spacer()
                Text("\(Int(bridge.state.spec.dpi))")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { bridge.state.spec.dpi },
                    set: { bridge.updateSpec(["dpi": $0.rounded()]) }
                ),
                in: 72...600,
                step: 10
            )

            Toggle("保留透明背景", isOn: Binding(
                get: { bridge.state.spec.transparent_background },
                set: { bridge.updateSpec(["transparent_background": $0]) }
            ))
            .font(.caption)

            Toggle("自动提取刀模线（亚克力）", isOn: Binding(
                get: { bridge.state.dieCutEnabled },
                set: { bridge.setDieCut(enabled: $0) }
            ))
            .font(.caption)

            Toggle("显示成品裁切遮罩", isOn: Binding(
                get: { bridge.state.spec.show_trim_mask },
                set: { bridge.updateSpec(["show_trim_mask": $0]) }
            ))
            .font(.caption)

            Toggle("显示全部参考线", isOn: Binding(
                get: { bridge.state.spec.visible },
                set: { bridge.updateSpec(["visible": $0]) }
            ))
            .font(.caption)

            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible()), GridItem(.flexible())], spacing: 6) {
                ForEach([("bleed", "出血线"), ("trim", "裁切线"), ("safe", "安全线"), ("fold", "折线"), ("punch", "挂孔"), ("slot", "插槽")], id: \.0) { role, label in
                    let isShown = !bridge.state.hiddenGuides.contains(role)
                    Button(label) { bridge.toggleGuide(role) }
                        .font(.caption2)
                        .buttonStyle(.bordered)
                        .tint(isShown ? .accentColor : .secondary)
                        .controlSize(.mini)
                }
            }

            Toggle("CMYK 软打样模拟", isOn: Binding(
                get: { bridge.state.softProof },
                set: { bridge.setSoftProof(enabled: $0) }
            ))
            .font(.caption)
        }
    }

    private func numberRow(_ label: String, unit: String, value: Double, onCommit: @escaping (Double) -> Void) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text("\(label) (\(unit))")
                .font(.caption2)
                .foregroundStyle(.secondary)
            TextField(label, value: Binding(
                get: { value },
                set: { onCommit($0) }
            ), format: .number.precision(.fractionLength(0...2)))
            .textFieldStyle(.roundedBorder)
            .font(.caption.monospacedDigit())
        }
    }

    private var quickCraftPickers: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("表面", selection: Binding(
                get: { bridge.state.styling.finish },
                set: { val in
                    var s = bridge.state.styling
                    s.finish = val
                    bridge.setStyling(s)
                }
            )) {
                ForEach(MerchFinish.allCases) { f in Text(f.labelZh).tag(f) }
            }
            .pickerStyle(.segmented)

            Picker("烫印", selection: Binding(
                get: { bridge.state.styling.foil },
                set: { val in
                    var s = bridge.state.styling
                    s.foil = val
                    bridge.setStyling(s)
                }
            )) {
                ForEach(MerchFoil.allCases) { f in Text(f.labelZh).tag(f) }
            }
            .pickerStyle(.segmented)
        }
    }

    private var craftSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Spacer()
                Button("重置工艺") { bridge.resetStyling() }
                    .font(.caption)
            }
            quickCraftPickers

            HStack {
                Text("光线角度")
                    .font(.caption)
                Spacer()
                Text(String(format: "%.0f°", bridge.state.styling.yaw))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { bridge.state.styling.yaw },
                    set: { val in
                        var s = bridge.state.styling
                        s.yaw = val
                        bridge.setStyling(s)
                    }
                ),
                in: -45...45
            )

            HStack {
                Text("高光强度")
                    .font(.caption)
                Spacer()
                Text(String(format: "%.0f%%", bridge.state.styling.gloss))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { bridge.state.styling.gloss },
                    set: { val in
                        var s = bridge.state.styling
                        s.gloss = val
                        bridge.setStyling(s)
                    }
                ),
                in: 0...100
            )

            Toggle("阴影", isOn: Binding(
                get: { bridge.state.styling.shadow },
                set: { val in
                    var s = bridge.state.styling
                    s.shadow = val
                    bridge.setStyling(s)
                }
            ))
            .font(.caption)
            Toggle("金属扣环", isOn: Binding(
                get: { bridge.state.styling.ring },
                set: { val in
                    var s = bridge.state.styling
                    s.ring = val
                    bridge.setStyling(s)
                }
            ))
            .font(.caption)

            HStack(spacing: 8) {
                #if os(macOS)
                Button("导入烫印图层") {
                    let panel = NSOpenPanel()
                    panel.allowedContentTypes = [.png]
                    panel.allowsMultipleSelection = false
                    if panel.runModal() == .OK, let url = panel.url,
                       let data = try? Data(contentsOf: url) {
                        if bridge.importFoilMaskData(data) {
                            showToast("已导入局部烫印图层")
                        } else {
                            errorAlertMessage = bridge.lastError ?? "烫印图层导入失败。"
                        }
                    }
                }
                #else
                PhotosPicker(selection: $selectedFoilItem, matching: .images) {
                    Text("导入烫印图层")
                }
                #endif
                if bridge.state.hasFoilMask {
                    Button("移除") { bridge.clearFoilMask() }
                }
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
        }
    }

    private var thicknessAndProofSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text((bridge.state.exampleThickness ?? true) ? "示例厚度" : "制品厚度")
                    .font(.caption)
                Spacer()
                Text(String(format: "%.2f mm", bridge.state.thicknessMm))
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
                if !(bridge.state.exampleThickness ?? true) {
                    Button("恢复") { bridge.resetThickness() }
                        .font(.caption2)
                }
            }
            Slider(
                value: Binding(
                    get: { bridge.state.thicknessMm },
                    set: { bridge.setThickness(mm: $0) }
                ),
                in: 0.1...10.0,
                step: 0.05
            )
            Toggle("CMYK 软打样模拟", isOn: Binding(
                get: { bridge.state.softProof },
                set: { bridge.setSoftProof(enabled: $0) }
            ))
            .font(.caption)
        }
    }

    private var posterSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("场景", selection: Binding(
                get: { bridge.state.poster.scene },
                set: { val in
                    var p = bridge.state.poster
                    p.scene = val
                    bridge.setPoster(p)
                }
            )) {
                ForEach(MerchPosterScene.allCases) { s in Text(s.labelZh).tag(s) }
            }
            .pickerStyle(.segmented)

            if bridge.state.poster.scene == .bag && bridge.state.spec.id != "acrylic_keychain_6cm" {
                Button("换成 6cm 亚克力挂件") {
                    bridge.selectTemplate(id: "acrylic_keychain_6cm")
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
            }

            Picker("配色", selection: Binding(
                get: { bridge.state.poster.palette },
                set: { val in
                    var p = bridge.state.poster
                    p.palette = val
                    bridge.setPoster(p)
                }
            )) {
                ForEach(MerchPalette.allCases) { p in Text(p.labelZh).tag(p) }
            }
            .pickerStyle(.segmented)

            Picker("画幅", selection: Binding(
                get: { bridge.state.poster.shape },
                set: { val in
                    var p = bridge.state.poster
                    p.shape = val
                    bridge.setPoster(p)
                }
            )) {
                ForEach(MerchPosterShape.allCases) { s in Text(s.labelZh).tag(s) }
            }
            .pickerStyle(.segmented)

            TextField("展示标题", text: Binding(
                get: { bridge.state.poster.title },
                set: { val in
                    var p = bridge.state.poster
                    p.title = val
                    bridge.setPoster(p)
                }
            ))
            .textFieldStyle(.roundedBorder)

            TextField("署名（可选）", text: Binding(
                get: { bridge.state.poster.author },
                set: { val in
                    var p = bridge.state.poster
                    p.author = val
                    bridge.setPoster(p)
                }
            ))
            .textFieldStyle(.roundedBorder)

            Button {
                exportPosterPNG()
            } label: {
                Label("导出展示图 PNG", systemImage: "photo.on.rectangle.angled")
                    .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        }
    }

    private var compareSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("参照物", selection: Binding(
                get: { bridge.state.compareRef },
                set: { bridge.setCompare(reference: $0, angle: bridge.state.compareAngle) }
            )) {
                ForEach(MerchCompareReference.allCases) { r in Text(r.labelZh).tag(r) }
            }
            Picker("角度", selection: Binding(
                get: { bridge.state.compareAngle },
                set: { bridge.setCompare(reference: bridge.state.compareRef, angle: $0) }
            )) {
                ForEach(MerchCompareAngle.allCases) { a in Text(a.labelZh).tag(a) }
            }
            .pickerStyle(.segmented)

            HStack {
                Text("连续俯角")
                    .font(.caption)
                Spacer()
                Text("\(Int((bridge.state.compareTiltDeg ?? 60).rounded()))°")
                    .font(.caption.monospacedDigit())
                    .foregroundStyle(.secondary)
            }
            Slider(
                value: Binding(
                    get: { Double(bridge.state.compareTiltDeg ?? 60) },
                    set: { bridge.setCompareTilt(degrees: $0) }
                ),
                in: 0...90
            )

            thicknessAndProofSection
        }
    }

    private var motionSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            Picker("玩法", selection: Binding(
                get: { bridge.state.motion.action },
                set: { val in
                    var m = bridge.state.motion
                    m.action = val
                    bridge.setMotion(m)
                }
            )) {
                ForEach(MerchMotionAction.allCases) { a in Text(a.labelZh).tag(a) }
            }
            .pickerStyle(.segmented)

            Toggle("随形轮廓（取消则按模板外框）", isOn: Binding(
                get: { bridge.state.motion.cutout },
                set: { val in
                    var m = bridge.state.motion
                    m.cutout = val
                    bridge.setMotion(m)
                }
            ))
            .font(.caption)

            Picker("视频画幅", selection: Binding(
                get: { bridge.state.motion.videoShape },
                set: { val in
                    var m = bridge.state.motion
                    m.videoShape = val
                    bridge.setMotion(m)
                }
            )) {
                ForEach(MerchVideoShape.allCases) { s in Text(s.labelZh).tag(s) }
            }

            Toggle("音效与触感（同时写入导出视频）", isOn: Binding(
                get: { bridge.feedbackEnabled },
                set: { bridge.feedbackEnabled = $0 }
            ))
            .font(.caption)

            Button {
                exportMotionVideo()
            } label: {
                Label(
                    isExportingVideo ? "正在导出 MP4…" : "导出 6 秒动态视频 MP4",
                    systemImage: "film"
                )
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
            .disabled(isExportingVideo)
        }
    }

    // MARK: - Actions, Toasts & Sheets

    private func showToast(_ message: String, undoSteps: Int = 0) {
        toastTask?.cancel()
        withAnimation(.easeOut(duration: 0.18)) {
            toastMessage = message
            toastUndoSteps = undoSteps
        }
        toastTask = Task {
            try? await Task.sleep(nanoseconds: 3_500_000_000)
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.22)) {
                toastMessage = nil
                toastUndoSteps = 0
            }
        }
    }

    private func handleAIExport(kind: String) {
        showAIAssistant = false
        switch kind {
        case "print", "trim", "proof": exportPNG(kind: kind)
        case "mockup3d": exportMockupPNG()
        case "poster": exportPosterPNG()
        case "svg": exportSVG()
        case "video": exportMotionVideo()
        case "project": exportProject()
        default: exportPNG(kind: "print")
        }
    }

    #if os(macOS)
    private func presentMacImportPanel() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.png, .jpeg, .webP, .tiff]
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url,
           let data = try? Data(contentsOf: url) {
            if bridge.importImageData(data, name: url.lastPathComponent) {
                showToast("已导入 \(url.lastPathComponent)")
            } else {
                errorAlertMessage = bridge.lastError ?? "无法解码所选图片。"
            }
        }
    }
    #endif

    @ViewBuilder
    private var importArtworkButton: some View {
        #if os(macOS)
        Button {
            presentMacImportPanel()
        } label: {
            Label("导入图片", systemImage: "photo.badge.plus")
        }
        .help("导入图片 (⌘O)")
        #else
        PhotosPicker(selection: $selectedPhotoItem, matching: .images) {
            Label("导入图片", systemImage: "photo.badge.plus")
        }
        #endif
    }

    private var exportMenu: some View {
        Menu {
            Button("印刷稿 PNG（含出血）") { exportPNG(kind: "print") }
            Button("成品图 PNG（已裁切）") { exportPNG(kind: "trim") }
            Button("校对图 PNG（含遮罩）") { exportPNG(kind: "proof") }
            Button("模板线稿 SVG") { exportSVG() }
            Divider()
            Button("3D 样机图 PNG") { exportMockupPNG() }
            Button("同人摊位展示图 PNG") { exportPosterPNG() }
            Button(isExportingVideo ? "正在导出 MP4…" : "导出 6 秒动态视频 MP4") {
                exportMotionVideo()
            }
            .disabled(isExportingVideo)
            Divider()
            #if os(macOS)
            Button("打开工程 (.saiermerch)…") { openProjectPanel() }
            #endif
            Button("保存工程 (.saiermerch)") { exportProject() }
        } label: {
            Label("导出", systemImage: "square.and.arrow.up")
        }
    }

    #if os(macOS)
    private func openProjectPanel() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.saierMerchProject, .zip]
        panel.allowsMultipleSelection = false
        if panel.runModal() == .OK, let url = panel.url {
            if bridge.importFileURL(url) {
                showToast("已打开 \(url.lastPathComponent)")
            } else {
                errorAlertMessage = bridge.lastError ?? "工程打开失败。"
            }
        }
    }
    #endif

    private var preflightListView: some View {
        List {
            if let p = bridge.state.preflight {
                Section("分辨率") {
                    LabeledContent("有效 PPI", value: String(format: "%.0f PPI", p.resolution.effectivePpi))
                    LabeledContent("导出 DPI", value: "\(Int(p.resolution.targetDpi))")
                    LabeledContent("状态", value: p.resolution.issues.isEmpty ? "通过" : p.resolution.issues.joined(separator: ", "))
                }
                Section("出血") {
                    LabeledContent("当前出血", value: String(format: "%.1f mm (建议 %.1f mm)", p.bleed.mm, p.bleed.recommendedMm))
                    LabeledContent("状态", value: p.bleed.issues.isEmpty ? "通过" : p.bleed.issues.joined(separator: ", "))
                }
                Section("安全边距") {
                    LabeledContent("边距", value: String(format: "%.1f mm", p.safe.mm))
                    LabeledContent("状态", value: p.safe.issues.isEmpty ? "通过" : p.safe.issues.joined(separator: ", "))
                }
                Section("刀线") {
                    LabeledContent("类型", value: p.cut.kind)
                    LabeledContent("状态", value: p.cut.issues.isEmpty ? "通过" : p.cut.issues.joined(separator: ", "))
                }
            } else {
                Text("请先导入图片以运行印前检查。")
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var preflightSheet: some View {
        NavigationStack {
            preflightListView
                .navigationTitle("印前检查")
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button("关闭") { showPreflight = false }
                    }
                }
        }
        .frame(minWidth: 360, minHeight: 380)
    }

    private func saveFile(defaultName: String, contentType: UTType, data: Data) {
        #if os(macOS)
        let panel = NSSavePanel()
        panel.nameFieldStringValue = defaultName
        panel.allowedContentTypes = [contentType]
        if panel.runModal() == .OK, let url = panel.url {
            do {
                try data.write(to: url)
                showToast("已保存至 \(url.lastPathComponent)")
            } catch {
                errorAlertMessage = "保存失败：\(error.localizedDescription)"
            }
        }
        #else
        let url = FileManager.default.temporaryDirectory.appendingPathComponent(defaultName)
        do {
            try data.write(to: url)
            shareURL = url
            showShareSheet = true
        } catch {
            errorAlertMessage = "导出失败：\(error.localizedDescription)"
        }
        #endif
    }

    private func exportPNG(kind: String) {
        if kind == "print", (bridge.state.preflight?.totalIssueCount ?? 0) > 0 {
            showPreflightGateAlert = true
            return
        }
        performExportPNG(kind: kind)
    }

    private func performExportPNG(kind: String) {
        guard let data = bridge.exportSheetPNG(kind: kind) else {
            errorAlertMessage = bridge.lastError ?? "PNG 导出失败。"
            return
        }
        saveFile(defaultName: "saier-\(bridge.state.spec.id)-\(kind).png", contentType: .png, data: data)
    }

    private func exportMockupPNG() {
        guard let data = bridge.exportStagePNG(mode: "mockup3d", width: 1440, height: 1440) else {
            errorAlertMessage = bridge.lastError ?? "样机图导出失败。"
            return
        }
        saveFile(defaultName: "saier-\(bridge.state.spec.id)-mockup.png", contentType: .png, data: data)
    }

    private func exportPosterPNG() {
        let (w, h): (UInt32, UInt32) = bridge.state.poster.shape == .portrait ? (1536, 2048) : (1800, 1800)
        guard let data = bridge.exportStagePNG(mode: "booth", width: w, height: h) else {
            errorAlertMessage = bridge.lastError ?? "展示图导出失败。"
            return
        }
        saveFile(defaultName: "saier-\(bridge.state.spec.id)-poster.png", contentType: .png, data: data)
    }

    private func exportSVG() {
        guard let svg = bridge.exportGuideSVG(), let data = svg.data(using: .utf8) else { return }
        saveFile(defaultName: "saier-\(bridge.state.spec.id)-guides.svg", contentType: .svg, data: data)
    }

    private func exportProject() {
        guard let data = bridge.saveProjectData() else {
            errorAlertMessage = bridge.lastError ?? "工程保存失败。"
            return
        }
        saveFile(defaultName: "saier-\(bridge.state.spec.id).saiermerch", contentType: .saierMerchProject, data: data)
    }

    private func exportMotionVideo() {
        let defaultName = "saier-\(bridge.state.spec.id)-motion.mp4"
        #if os(macOS)
        let panel = NSSavePanel()
        panel.nameFieldStringValue = defaultName
        panel.allowedContentTypes = [.mpeg4Movie]
        guard panel.runModal() == .OK, let dest = panel.url else { return }
        #else
        let dest = FileManager.default.temporaryDirectory.appendingPathComponent(defaultName)
        #endif
        isExportingVideo = true
        let shape = bridge.state.motion.videoShape
        let includeAudio = bridge.feedbackEnabled
        Task {
            defer { isExportingVideo = false }
            do {
                try await MerchVideoExporter.exportMotionMP4(
                    bridge: bridge,
                    to: dest,
                    shape: shape,
                    includeAudio: includeAudio
                )
                #if os(macOS)
                showToast("动态视频已导出：\(dest.lastPathComponent)")
                #else
                shareURL = dest
                showShareSheet = true
                #endif
            } catch {
                errorAlertMessage = "视频导出失败：\(error.localizedDescription)"
            }
        }
    }
}

#if os(iOS)
private struct ActivityShareSheet: UIViewControllerRepresentable {
    let items: [Any]

    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: items, applicationActivities: nil)
    }

    func updateUIViewController(_ uiViewController: UIActivityViewController, context: Context) {}
}
#endif
