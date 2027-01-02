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
    @State private var showHelpGuide = false
    @State private var showSettings = false
    /// iOS can't present a sheet while another is dismissing; chain them via `onDismiss`.
    @State private var openSettingsAfterAIDismiss = false
    @State private var openHelpGuideAfterSettingsDismiss = false
    @State private var helpGuideStep = 0
    @State private var helpGuidePlaying = true
    @State private var showAIAssistant = false
    @State private var templateSearch = ""
    @FocusState private var isSearchFocused: Bool
    @State private var expandedFamilyIds: Set<String> = []
    @State private var lastVariantByFamily: [String: String] = [:]
    @State private var selectedPhotoItem: PhotosPickerItem?
    @State private var selectedFoilItem: PhotosPickerItem?
    @State private var errorAlertMessage: String?
    @State private var toastMessage: String?
    @State private var toastUndoSteps = 0
    @State private var toastActionTitle: String?
    @State private var toastAction: (() -> Void)?
    @State private var toastTask: Task<Void, Never>?
    @State private var activeGuideKey: String?
    @State private var guideDismissTask: Task<Void, Never>?
    @State private var isExportingVideo = false
    @State private var videoExportProgress: Double = 0
    @State private var isDropTargeted = false
    @State private var showShareSheet = false
    @State private var shareURL: URL?
    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var systemColorScheme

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
        .preferredColorScheme(bridge.preferredColorScheme)
        .sheet(isPresented: $showPreflight) {
            preflightSheet
        }
        .sheet(isPresented: $showHelpGuide) {
            helpGuideSheet
        }
        .sheet(isPresented: $showAIAssistant, onDismiss: {
            if openSettingsAfterAIDismiss {
                openSettingsAfterAIDismiss = false
                showSettings = true
            }
        }) {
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
                onOpenSettings: {
                    // Only reached on iOS; macOS opens the Settings window directly.
                    openSettingsAfterAIDismiss = true
                    showAIAssistant = false
                },
                onRecordExecuted: { record in
                    showToast(record.summary, undoSteps: record.undoStepsCount)
                }
            )
        }
        #if os(iOS)
        .sheet(isPresented: $showSettings, onDismiss: {
            if openHelpGuideAfterSettingsDismiss {
                openHelpGuideAfterSettingsDismiss = false
                openHelpGuide()
            }
        }) {
            MerchSettingsView(
                bridge: bridge,
                onReplayHelpGuide: {
                    openHelpGuideAfterSettingsDismiss = true
                    showSettings = false
                }
            )
        }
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
            bridge.onOpenHelpGuide = {
                openHelpGuide()
            }
            bridge.onRequestExport = { kind in
                handleAIExport(kind: kind)
            }
            bridge.onStageInteraction = {
                dismissGestureGuide(markLearned: true)
            }
            bridge.startAppearanceObservation()
            bridge.syncSystemColorScheme(systemColorScheme)
            showGestureGuideIfNeeded()
        }
        .onChange(of: systemColorScheme) { _, next in
            bridge.syncSystemColorScheme(next)
        }
        .onChange(of: bridge.preferences.showGestureGuides) { _, _ in
            showGestureGuideIfNeeded()
        }
        .onChange(of: bridge.state.viewMode) { _, _ in
            showGestureGuideIfNeeded()
        }
        .onChange(of: bridge.state.motion.action) { _, _ in
            if bridge.state.viewMode == .motion {
                showGestureGuideIfNeeded()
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
        .onKeyPress(.space) {
            if bridge.state.viewMode == .mockup3d {
                bridge.setTurntablePlaying(!bridge.state.turntablePlaying)
                return .handled
            }
            return .ignored
        }
    }

    // MARK: - 3-Column Desktop / iPadOS Layout

    private var stageBackdropColor: Color {
        let isDark = bridge.state.theme == .dark
        if bridge.state.viewMode == .motion && bridge.state.motion.action == .shaker {
            return isDark
                ? Color(.sRGB, red: 14.0 / 255.0, green: 15.0 / 255.0, blue: 19.0 / 255.0, opacity: 1.0)
                : Color(.sRGB, red: 0.962, green: 0.958, blue: 0.954, opacity: 1.0)
        }
        if isDark {
            return Color(.sRGB, red: 16.0 / 255.0, green: 21.0 / 255.0, blue: 32.0 / 255.0, opacity: 1.0)
        }
        switch bridge.state.viewMode {
        case .booth, .motion:
            switch bridge.state.poster.palette {
            case .sakura: return Color(.sRGB, red: 0.96, green: 0.92, blue: 0.95, opacity: 1.0)
            case .sky: return Color(.sRGB, red: 0.90, green: 0.94, blue: 0.98, opacity: 1.0)
            case .oat: return Color(.sRGB, red: 0.97, green: 0.93, blue: 0.87, opacity: 1.0)
            }
        default:
            return Color(.sRGB, red: 220.0 / 255.0, green: 223.0 / 255.0, blue: 230.0 / 255.0, opacity: 1.0)
        }
    }

    private var regularLayout: some View {
        let splitView = NavigationSplitView(columnVisibility: $columnVisibility) {
            templateLibrarySidebar
                .navigationSplitViewColumnWidth(min: 236, ideal: 264, max: 312)
        } detail: {
            stageContainer
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .navigationTitle("云打样")
                #if os(macOS)
                .navigationSubtitle("\(bridge.state.spec.name_zh) · \(Int(bridge.state.spec.trim_width_mm))×\(Int(bridge.state.spec.trim_height_mm)) mm · \(Int(bridge.state.spec.dpi)) DPI")
                .toolbarBackgroundVisibility(.hidden, for: .windowToolbar)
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
                            openHelpGuide()
                        } label: {
                            Label("新手引导", systemImage: "play.circle")
                        }
                        .help("30 秒看懂怎么送印")

                        // macOS: Settings lives in the app menu (云打样 → 设置… ⌘,) per HIG, keeping the
                        // toolbar for document actions. iPadOS has no app menu, so keep a gear there.
                        #if os(iOS)
                        Button {
                            showSettings = true
                        } label: {
                            Label("设置", systemImage: "gearshape")
                        }
                        .help("设置")
                        #endif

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
        .background {
            Button {
                if !isCompact && columnVisibility == .detailOnly {
                    withAnimation(.easeInOut(duration: 0.18)) {
                        columnVisibility = .all
                    }
                }
                DispatchQueue.main.async {
                    isSearchFocused = true
                }
            } label: {
                EmptyView()
            }
            .keyboardShortcut("f", modifiers: .command)
            .opacity(0)
            .frame(width: 0, height: 0)
            .accessibilityHidden(true)
        }
        #if os(macOS)
        return splitView.containerBackground(stageBackdropColor, for: .window)
        #else
        return splitView
        #endif
    }

    // MARK: - Left Template Library Sidebar

    private var templateSearchPlaceholder: String {
        bridge.templates.isEmpty ? "搜索制品模板 / 钥匙扣 / 尺寸" : "搜索 \(bridge.templates.count) 套模板 / 钥匙扣 / 尺寸"
    }

    private var activePreset: MerchTemplatePreset? {
        bridge.templates.first(where: { $0.id == bridge.state.spec.id })
    }

    private var activeFamily: MerchTemplateFamily? {
        guard let fid = activePreset?.catalog?.family_id else { return nil }
        return MerchTemplateCatalogHelper.groupByFamily(bridge.templates).first(where: { $0.familyId == fid })
    }

    private var filteredFamiliesByCategory: [(MerchCategory, [MerchTemplateFamily])] {
        Self.sidebarCategoryOrder.compactMap { cat in
            let fams = MerchTemplateCatalogHelper.groupByFamily(bridge.templates, category: cat)
            return fams.isEmpty ? nil : (cat, fams)
        }
    }

    private var filteredSearchMatches: [MerchTemplateSearchMatch] {
        MerchTemplateCatalogHelper.search(bridge.templates, query: templateSearch)
    }

    private var searchMotionHint: MerchTemplateMotionHint? {
        MerchTemplateCatalogHelper.motionHint(for: templateSearch)
    }

    private func selectTemplateVariant(_ preset: MerchTemplatePreset, closesSheet: Bool = false) {
        guard !isExportingVideo else { return }
        if preset.id == bridge.state.spec.id {
            if closesSheet { mobileSheetTab = .params }
            return
        }
        let revBefore = bridge.state.stateRevision
        bridge.selectTemplate(id: preset.id)
        if let fid = preset.catalog?.family_id {
            expandedFamilyIds.insert(fid)
            lastVariantByFamily[fid] = preset.id
        }
        if closesSheet {
            mobileSheetTab = .params
        }
        if bridge.state.stateRevision != revBefore {
            let w = Int((preset.spec.spine_width_mm.map { preset.spec.trim_width_mm * 2 + $0 } ?? preset.spec.trim_width_mm).rounded())
            let h = Int(preset.spec.trim_height_mm.rounded())
            let canCompare = bridge.state.viewMode != .compare
            showToast(
                "已切换至 \(preset.spec.name_zh) · \(w)×\(h) mm",
                actionTitle: canCompare ? "看看实际大小" : nil,
                action: canCompare ? { bridge.setViewMode(.compare) } : nil
            )
        }
    }

    private var templateLibrarySidebar: some View {
        VStack(spacing: 0) {
            HStack(spacing: 6) {
                Image(systemName: "magnifyingglass")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                TextField(templateSearchPlaceholder, text: $templateSearch)
                    .textFieldStyle(.plain)
                    .font(.callout)
                    .focused($isSearchFocused)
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
            .padding(.vertical, 7)
            .background(Color.primary.opacity(0.06), in: Capsule())
            .overlay(Capsule().strokeBorder(Color.primary.opacity(0.08), lineWidth: 0.5))
            .padding(.horizontal, 10)
            #if os(macOS)
            .padding(.top, 2)
            #else
            .padding(.top, 10)
            #endif
            .padding(.bottom, 4)

            templateListView(selectionClosesSheet: false)
                .frame(maxWidth: .infinity, maxHeight: .infinity)

            sidebarFooter
        }
    }

    private func templateListView(selectionClosesSheet: Bool) -> some View {
        let queryTrimmed = templateSearch.trimmingCharacters(in: .whitespacesAndNewlines)
        let isSearching = !queryTrimmed.isEmpty
        return ScrollViewReader { scrollProxy in
            ScrollView(.vertical) {
                LazyVStack(alignment: .leading, spacing: 2) {
                    if isSearching {
                        if let hint = searchMotionHint {
                            Button {
                                guard !isExportingVideo else { return }
                                var m = bridge.state.motion
                                m.action = hint.action
                                bridge.setMotion(m)
                                bridge.setViewMode(.motion)
                                if selectionClosesSheet {
                                    showMobileSheet = false
                                }
                            } label: {
                                HStack(spacing: 8) {
                                    Image(systemName: hint.action.symbolName)
                                        .font(.caption.weight(.semibold))
                                        .foregroundStyle(Color.accentColor)
                                        .frame(width: 24, height: 24)
                                        .background(Color.accentColor.opacity(0.14), in: Circle())
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(hint.labelZh)
                                            .font(.caption.weight(.semibold))
                                            .foregroundStyle(.primary)
                                        Text(hint.hintZh)
                                            .font(.caption2)
                                            .foregroundStyle(.secondary)
                                    }
                                    Spacer(minLength: 4)
                                    Image(systemName: "chevron.right")
                                        .font(.caption2.weight(.semibold))
                                        .foregroundStyle(.tertiary)
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 8)
                                .background(Color.accentColor.opacity(0.08), in: RoundedRectangle(cornerRadius: MerchRadius.md))
                                .overlay(
                                    RoundedRectangle(cornerRadius: MerchRadius.md)
                                        .strokeBorder(Color.accentColor.opacity(0.24), lineWidth: 0.6)
                                )
                            }
                            .buttonStyle(.plain)
                            .padding(.bottom, 6)
                        }

                        let matches = filteredSearchMatches
                        if matches.isEmpty && searchMotionHint == nil {
                            Text("未找到匹配的制品模板")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.vertical, 24)
                        } else {
                            ForEach(matches) { match in
                                SidebarTemplateRow(
                                    preset: match.preset,
                                    isSelected: bridge.state.spec.id == match.preset.id,
                                    matchedTag: match.matchedTag
                                ) {
                                    selectTemplateVariant(match.preset, closesSheet: selectionClosesSheet)
                                }
                                .disabled(isExportingVideo)
                                .id(match.preset.id)
                            }
                        }
                    } else {
                        ForEach(Array(filteredFamiliesByCategory.enumerated()), id: \.element.0.id) { index, group in
                            let (category, families) = group
                            let totalCount = families.reduce(0) { $0 + $1.variants.count }
                            HStack(spacing: 6) {
                                Image(systemName: categorySymbol(category))
                                    .font(.caption2.weight(.semibold))
                                    .frame(width: 14, alignment: .center)
                                Text(category.shortLabelZh)
                                    .font(.caption.weight(.semibold))
                                Spacer(minLength: 4)
                                Text(families.count == totalCount ? "\(totalCount)" : "\(families.count) 系列 · \(totalCount) 款")
                                    .font(.caption2.monospacedDigit())
                                    .foregroundStyle(.tertiary)
                            }
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 8)
                            .padding(.top, index == 0 ? 4 : 14)
                            .padding(.bottom, 4)

                            ForEach(families) { family in
                                if family.variants.count <= 1 {
                                    let preset = family.defaultPreset
                                    SidebarTemplateRow(
                                        preset: preset,
                                        isSelected: bridge.state.spec.id == preset.id
                                    ) {
                                        selectTemplateVariant(preset, closesSheet: selectionClosesSheet)
                                    }
                                    .disabled(isExportingVideo)
                                    .id(preset.id)
                                } else {
                                    let containsActive = family.variants.contains { $0.id == bridge.state.spec.id }
                                    let isExpanded = expandedFamilyIds.contains(family.familyId) || containsActive
                                    let remembered = lastVariantByFamily[family.familyId].flatMap { rid in
                                        family.variants.first { $0.id == rid }
                                    }
                                    let displayPreset = family.variants.first(where: { $0.id == bridge.state.spec.id })
                                        ?? remembered
                                        ?? family.defaultPreset

                                    SidebarFamilySection(
                                        family: family,
                                        displayPreset: displayPreset,
                                        activeId: bridge.state.spec.id,
                                        isExpanded: isExpanded,
                                        isDisabled: isExportingVideo,
                                        onToggleExpand: {
                                            withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.16)) {
                                                if expandedFamilyIds.contains(family.familyId) && !containsActive {
                                                    expandedFamilyIds.remove(family.familyId)
                                                } else {
                                                    expandedFamilyIds.insert(family.familyId)
                                                }
                                            }
                                        },
                                        onSelectVariant: { preset in
                                            selectTemplateVariant(preset, closesSheet: selectionClosesSheet)
                                        }
                                    )
                                    .id(family.familyId)
                                }
                            }
                        }
                    }
                }
                .padding(.horizontal, 10)
                .padding(.top, 2)
                .padding(.bottom, 16)
            }
            .verticalScrollEdgeFade(top: 22, bottom: 48)
            .onChange(of: bridge.state.spec.id) { _, newId in
                if let fid = bridge.templates.first(where: { $0.id == newId })?.catalog?.family_id {
                    expandedFamilyIds.insert(fid)
                    lastVariantByFamily[fid] = newId
                    guard templateSearch.isEmpty else { return }
                    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) {
                        scrollProxy.scrollTo(fid)
                    }
                } else {
                    guard templateSearch.isEmpty else { return }
                    withAnimation(reduceMotion ? nil : .easeInOut(duration: 0.2)) {
                        scrollProxy.scrollTo(newId)
                    }
                }
            }
        }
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
        let artworkDisplayName = bridge.state.artworkName.isEmpty ? "未导入图稿" : bridge.state.artworkName
        let count = bridge.state.preflight?.totalIssueCount ?? 0
        let ppi = Int((bridge.state.preflight?.resolution.effectivePpi ?? 0).rounded())
        let bleed = bridge.state.preflight?.bleed.mm ?? bridge.state.spec.bleed_mm
        return VStack(spacing: 8) {
            // Active Artwork Row
            HStack(spacing: 8) {
                Image(systemName: bridge.isDemoMode ? "wand.and.stars" : "photo")
                    .font(.caption)
                    .foregroundStyle(bridge.isDemoMode ? Color.accentColor : Color.secondary)
                    .frame(width: 20, alignment: .center)
                VStack(alignment: .leading, spacing: 1) {
                    Text(artworkDisplayName)
                        .font(.caption.weight(.medium))
                        .lineLimit(1)
                        .truncationMode(.middle)
                        .help(artworkDisplayName)
                    Text(bridge.isDemoMode ? "小云示例模式" : "\(bridge.state.artworkSize[0])×\(bridge.state.artworkSize[1]) px")
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 4)
                compactImportTrigger
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 8)
            .background(Color.primary.opacity(0.055), in: RoundedRectangle(cornerRadius: MerchRadius.md))
            .overlay(
                RoundedRectangle(cornerRadius: MerchRadius.md)
                    .strokeBorder(Color.primary.opacity(0.07), lineWidth: 0.5)
            )

            // Interactive Preflight Health Card
            SidebarPreflightCard(
                issueCount: count,
                subtitle: bridge.state.preflight == nil
                    ? "点击查看完整检查项"
                    : "\(ppi) PPI · 出血 \(String(format: "%.1f", bleed)) mm"
            ) {
                showPreflight = true
            }
        }
        .padding(.horizontal, 10)
        .padding(.top, 4)
        .padding(.bottom, 10)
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
            .navigationTitle("云打样")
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
                            showSettings = true
                        } label: {
                            Image(systemName: "gearshape")
                        }
                        .accessibilityLabel("设置")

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
                            TextField(templateSearchPlaceholder, text: $templateSearch)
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
            stageBackdropColor
                .ignoresSafeArea()
                .merchBackgroundExtension()

            #if os(macOS)
            MetalStageView(bridge: bridge)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .ignoresSafeArea(.container, edges: .top)
            #else
            MetalStageView(bridge: bridge)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            #endif

            if let toastMessage {
                VStack {
                    HStack(spacing: MerchSpacing.sm) {
                        Image(systemName: "checkmark.circle.fill")
                            .foregroundStyle(.green)
                        Text(toastMessage)
                            .font(.caption.weight(.medium))
                        if let toastActionTitle, let toastAction {
                            Button(toastActionTitle) {
                                toastAction()
                                self.toastMessage = nil
                                self.toastUndoSteps = 0
                                self.toastActionTitle = nil
                                self.toastAction = nil
                            }
                            .font(.caption.weight(.semibold))
                            .buttonStyle(.borderedProminent)
                            .controlSize(.mini)
                        }
                        if toastUndoSteps > 0 {
                            Button("撤销") {
                                MerchAIAgent.undoLast(steps: toastUndoSteps, on: bridge)
                                self.toastMessage = nil
                                self.toastUndoSteps = 0
                                self.toastActionTitle = nil
                                self.toastAction = nil
                            }
                            .font(.caption.weight(.semibold))
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                        }
                    }
                    .padding(.horizontal, 14)
                    .padding(.vertical, 8)
                    .merchGlassSurface(in: Capsule(), interactive: toastUndoSteps > 0 || toastAction != nil)
                    .padding(.top, MerchSpacing.md)
                    Spacer()
                }
                .transition(.move(edge: .top).combined(with: .opacity))
            } else if activeGuideKey == currentGuideKey {
                VStack {
                    StageGestureGuidePill(
                        mode: bridge.state.viewMode,
                        motionAction: bridge.state.motion.action
                    )
                    .padding(.top, MerchSpacing.md)
                    Spacer()
                }
                .allowsHitTesting(false)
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
                    cameraPresetPill("正面", yaw: 0, pitch: 0)
                    cameraPresetPill("斜侧", yaw: -0.45, pitch: 0.18)
                    cameraPresetPill("侧面", yaw: -1.24, pitch: 0.10)
                    cameraPresetPill("背面", yaw: Float.pi - 0.25, pitch: 0.08)
                    Divider()
                        .frame(height: 14)
                    Button {
                        bridge.setTurntablePlaying(!bridge.state.turntablePlaying)
                        dismissGestureGuide(markLearned: true)
                    } label: {
                        Image(systemName: bridge.state.turntablePlaying ? "pause.fill" : "play.fill")
                            .font(.caption.weight(.semibold))
                            .frame(width: 24, height: 22)
                            .foregroundStyle(bridge.state.turntablePlaying ? Color.accentColor : Color.primary)
                            .background(bridge.state.turntablePlaying ? Color.accentColor.opacity(0.18) : Color.clear, in: Capsule())
                    }
                    .buttonStyle(.plain)
                    .help(bridge.state.turntablePlaying ? "暂停自动旋转 (Space)" : "自动旋转 (Space)")
                    .accessibilityLabel(bridge.state.turntablePlaying ? "暂停自动旋转" : "自动旋转")
                }
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 6)
            .merchGlassSurface(in: Capsule(), interactive: true)
        }
    }

    private func cameraPresetPill(_ title: String, yaw: Float, pitch: Float) -> some View {
        let diff = abs(atan2(sin(bridge.state.cameraYaw - yaw), cos(bridge.state.cameraYaw - yaw)))
        let active = !bridge.state.turntablePlaying && diff < 0.25
        return Button(title) {
            bridge.animateCameraTo(yawRad: yaw, pitchRad: pitch, zoom: 1.0, animated: !reduceMotion)
            dismissGestureGuide(markLearned: true)
        }
        .font(.caption.weight(active ? .semibold : .medium))
        .padding(.horizontal, 8)
        .padding(.vertical, 5)
        .foregroundStyle(active ? Color.accentColor : Color.primary)
        .background(active ? Color.accentColor.opacity(0.16) : Color.clear, in: Capsule())
        .contentShape(Capsule())
        .buttonStyle(.plain)
    }

    private var currentGuideKey: String {
        if bridge.state.viewMode == .motion {
            return "motion:\(bridge.state.motion.action.rawValue)"
        }
        return bridge.state.viewMode.rawValue
    }

    private func showGestureGuideIfNeeded() {
        let key = currentGuideKey
        guard bridge.preferences.showGestureGuides,
              !bridge.preferences.learnedGuideKeys.contains(key) else {
            guideDismissTask?.cancel()
            activeGuideKey = nil
            return
        }
        guideDismissTask?.cancel()
        withAnimation(.spring(response: 0.32, dampingFraction: 0.86)) {
            activeGuideKey = key
        }
        guideDismissTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(5.5))
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.28)) {
                if activeGuideKey == key {
                    activeGuideKey = nil
                }
            }
        }
    }

    private func dismissGestureGuide(markLearned: Bool) {
        let key = currentGuideKey
        let needsMark = markLearned && !bridge.preferences.learnedGuideKeys.contains(key)
        guard activeGuideKey != nil || needsMark else { return }
        guideDismissTask?.cancel()
        guideDismissTask = nil
        if needsMark {
            bridge.preferences.markGuideLearned(key)
        }
        guard activeGuideKey != nil else { return }
        withAnimation(.easeOut(duration: 0.22)) {
            activeGuideKey = nil
        }
    }

    private func openHelpGuide() {
        helpGuideStep = 0
        helpGuidePlaying = !reduceMotion
        showHelpGuide = true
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

                MotionScrubSlider(
                    bridge: bridge,
                    isSpring: bridge.state.motion.action.isSpringPhysics,
                    width: isCompact ? 136 : 180
                )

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
                        .disabled(isExportingVideo)
                case .showcase, .mockup3d:
                    inspectorSectionHeader("工艺与材质", symbol: "sparkles")
                    craftSection
                    if bridge.state.viewMode == .mockup3d {
                        Divider()
                        inspectorSectionHeader("3D 自动旋转与视频", symbol: "rotate.3d")
                        turntableSection
                    }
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
                in: 0.2...4.0,
                onEditingChanged: { editing in
                    if !editing {
                        bridge.setTransform(bridge.state.transform, live: false)
                    }
                }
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
                in: -180...180,
                onEditingChanged: { editing in
                    if !editing {
                        bridge.setTransform(bridge.state.transform, live: false)
                    }
                }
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
        let isCustomized = MerchTemplateCatalogHelper.isSpecCustomized(bridge.state.spec, comparedTo: activePreset)
        let recommendedMotion = MerchTemplateCatalogHelper.motionAction(from: activePreset?.catalog?.recommended_motion)
        return VStack(alignment: .leading, spacing: 8) {
            if let family = activeFamily, family.variants.count > 1 {
                VStack(alignment: .leading, spacing: 5) {
                    Text("同系列规格")
                        .font(.caption2.weight(.semibold))
                        .foregroundStyle(.secondary)
                    WrappingPillLayout(spacing: 5, lineSpacing: 5) {
                        ForEach(family.variants) { preset in
                            let selected = preset.id == bridge.state.spec.id
                            Button {
                                selectTemplateVariant(preset)
                            } label: {
                                Text(preset.catalog?.variant_label_zh ?? preset.spec.name_zh)
                                    .font(.caption2.weight(selected ? .semibold : .regular))
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .foregroundStyle(selected ? Color.accentColor : Color.primary)
                                    .background(
                                        selected ? Color.accentColor.opacity(0.16) : Color.primary.opacity(0.06),
                                        in: Capsule()
                                    )
                                    .overlay(
                                        Capsule()
                                            .strokeBorder(selected ? Color.accentColor.opacity(0.45) : Color.clear, lineWidth: 0.7)
                                    )
                            }
                            .buttonStyle(.plain)
                            .disabled(isExportingVideo)
                            .accessibilityLabel(preset.spec.name_zh)
                        }
                    }
                }
                .padding(.bottom, 2)
            }

            if let recommendedMotion, bridge.state.viewMode != .motion {
                Button {
                    var m = bridge.state.motion
                    m.action = recommendedMotion
                    bridge.setMotion(m)
                    bridge.setViewMode(.motion)
                } label: {
                    HStack(spacing: 5) {
                        Image(systemName: recommendedMotion.symbolName)
                            .font(.caption2)
                        Text("试试「\(recommendedMotion.labelZh)」")
                            .font(.caption2.weight(.medium))
                        Image(systemName: "chevron.right")
                            .font(.system(size: 9, weight: .semibold))
                            .foregroundStyle(.tertiary)
                    }
                    .padding(.horizontal, 8)
                    .padding(.vertical, 4)
                    .background(Color.accentColor.opacity(0.10), in: Capsule())
                    .foregroundStyle(Color.accentColor)
                }
                .buttonStyle(.plain)
                .disabled(isExportingVideo)
            }

            HStack {
                if isCustomized {
                    Text("已调整")
                        .font(.caption2.weight(.medium))
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Color.orange.opacity(0.15), in: Capsule())
                        .foregroundStyle(.orange)
                }
                Spacer()
                Button("重置规格") { bridge.resetSpec() }
                    .font(.caption)
                    .disabled(isExportingVideo)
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

            if bridge.state.spec.bleed_mm > 0 && !bridge.state.spec.transparent_background && !bridge.state.spec.allowsAlphaDieCut {
                Picker("自动补出血", selection: Binding(
                    get: { bridge.state.bleedFill ?? "none" },
                    set: { bridge.setBleedFill($0) }
                )) {
                    Text("关闭").tag("none")
                    Text("镜像").tag("mirror")
                    Text("边缘").tag("edge")
                }
                .pickerStyle(.segmented)
                .font(.caption)
            }

            if bridge.state.spec.isDieCutSticker {
                Picker("贴纸白边", selection: Binding<Double>(
                    get: {
                        let mm = bridge.state.spec.cut_policy?.margin_mm ?? 2.0
                        if mm <= 1.5 { return 1.0 }
                        if mm >= 2.5 { return 3.0 }
                        return 2.0
                    },
                    set: { mm in
                        bridge.updateSpec([
                            "cut_policy": [
                                "default_mode": "alpha",
                                "allow_alpha": true,
                                "margin_mm": mm,
                            ],
                        ])
                    }
                )) {
                    Text("1 mm").tag(1.0)
                    Text("2 mm").tag(2.0)
                    Text("3 mm").tag(3.0)
                }
                .pickerStyle(.segmented)
                .font(.caption)
            }

            if bridge.state.spec.allowsAlphaDieCut {
                Toggle("自动提取刀模线", isOn: Binding(
                    get: { bridge.state.dieCutEnabled },
                    set: { bridge.setDieCut(enabled: $0) }
                ))
                .font(.caption)
            }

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

    private var turntableSection: some View {
        VStack(alignment: .leading, spacing: 10) {
            HStack {
                Button {
                    bridge.setTurntablePlaying(!bridge.state.turntablePlaying)
                    dismissGestureGuide(markLearned: true)
                } label: {
                    Label(
                        bridge.state.turntablePlaying ? "暂停旋转" : "开始自动旋转",
                        systemImage: bridge.state.turntablePlaying ? "pause.fill" : "play.fill"
                    )
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

                Text("\(Int(bridge.state.turntable.speed.durationSeconds)) 秒无缝循环")
                    .font(.caption2.monospacedDigit())
                    .foregroundStyle(.secondary)
                    .fixedSize()
            }

            LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 6) {
                ForEach(MerchTurntablePreset.allCases) { preset in
                    let active = bridge.state.turntable.preset == preset
                    Button {
                        var t = bridge.state.turntable
                        t.preset = preset
                        bridge.setTurntable(t, autoplay: true)
                        dismissGestureGuide(markLearned: true)
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: preset.symbolName)
                                .font(.caption)
                            Text(preset.labelZh)
                                .font(.caption.weight(active ? .semibold : .medium))
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 6)
                        .padding(.horizontal, 6)
                        .foregroundStyle(active ? Color.accentColor : Color.primary)
                        .background(
                            active ? Color.accentColor.opacity(0.14) : Color.secondary.opacity(0.08),
                            in: RoundedRectangle(cornerRadius: MerchRadius.md)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: MerchRadius.md)
                                .strokeBorder(active ? Color.accentColor.opacity(0.45) : Color.clear, lineWidth: 1)
                        )
                    }
                    .buttonStyle(.plain)
                }
            }

            Picker("速度", selection: Binding(
                get: { bridge.state.turntable.speed },
                set: { val in
                    var t = bridge.state.turntable
                    t.speed = val
                    bridge.setTurntable(t, autoplay: false)
                }
            )) {
                ForEach(MerchTurntableSpeed.allCases) { s in
                    Text(s.labelZh).tag(s)
                }
            }
            .pickerStyle(.segmented)

            Picker("视频画幅", selection: Binding(
                get: { bridge.state.turntable.videoShape },
                set: { val in
                    var t = bridge.state.turntable
                    t.videoShape = val
                    bridge.setTurntable(t, autoplay: false)
                }
            )) {
                ForEach(MerchVideoShape.allCases) { s in
                    Text(s.labelZh).tag(s)
                }
            }

            Button {
                exportTurntableVideo()
            } label: {
                Label(
                    isExportingVideo
                        ? "正在导出 MP4… \(Int((videoExportProgress * 100).rounded()))%"
                        : "导出 3D 展示视频 MP4",
                    systemImage: "film"
                )
                .frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
            .disabled(isExportingVideo)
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

    private func motionActionCard(_ action: MerchMotionAction, prominent: Bool = false) -> some View {
        let active = bridge.state.motion.action == action
        return Button {
            guard bridge.state.motion.action != action else { return }
            var m = bridge.state.motion
            m.action = action
            bridge.setMotion(m)
        } label: {
            HStack(spacing: 6) {
                Image(systemName: action.symbolName)
                    .font(prominent ? Font.callout.weight(.semibold) : Font.caption)
                    .symbolRenderingMode(prominent ? SymbolRenderingMode.multicolor : SymbolRenderingMode.monochrome)
                Text(action.labelZh)
                    .font(.caption.weight(active || prominent ? .semibold : .medium))
            }
            .frame(maxWidth: .infinity)
            .padding(.vertical, prominent ? 8 : 6)
            .padding(.horizontal, 6)
            .foregroundStyle(active ? Color.accentColor : Color.primary)
            .background(
                active
                    ? Color.accentColor.opacity(0.14)
                    : (prominent ? Color.pink.opacity(0.08) : Color.secondary.opacity(0.08)),
                in: RoundedRectangle(cornerRadius: MerchRadius.md)
            )
            .overlay(
                RoundedRectangle(cornerRadius: MerchRadius.md)
                    .strokeBorder(
                        active
                            ? Color.accentColor.opacity(0.45)
                            : (prominent ? Color.pink.opacity(0.28) : Color.clear),
                        lineWidth: 1
                    )
            )
            .contentShape(RoundedRectangle(cornerRadius: MerchRadius.md))
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(active ? AccessibilityTraits.isSelected : [])
    }

    private var motionSection: some View {
        VStack(alignment: .leading, spacing: 8) {
            VStack(spacing: 6) {
                LazyVGrid(columns: [GridItem(.flexible()), GridItem(.flexible())], spacing: 6) {
                    ForEach(MerchMotionAction.allCases.filter { $0 != .shaker }) { action in
                        motionActionCard(action)
                    }
                }
                motionActionCard(.shaker, prominent: true)
            }
            .accessibilityElement(children: .contain)
            .accessibilityLabel("玩法")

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

            Toggle("互动音效与触感", isOn: Binding(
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

    private func showToast(
        _ message: String,
        undoSteps: Int = 0,
        actionTitle: String? = nil,
        action: (() -> Void)? = nil
    ) {
        toastTask?.cancel()
        withAnimation(.easeOut(duration: 0.18)) {
            toastMessage = message
            toastUndoSteps = undoSteps
            toastActionTitle = actionTitle
            toastAction = action
        }
        toastTask = Task {
            try? await Task.sleep(nanoseconds: 4_000_000_000)
            guard !Task.isCancelled else { return }
            withAnimation(.easeOut(duration: 0.22)) {
                toastMessage = nil
                toastUndoSteps = 0
                toastActionTitle = nil
                toastAction = nil
            }
        }
    }

    private func handleAIExport(kind: String) {
        showAIAssistant = false
        switch kind {
        case "print", "trim", "proof": exportPNG(kind: kind)
        case "mockup3d": exportMockupPNG()
        case "turntable_video": exportTurntableVideo()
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
            Button("印刷稿 PNG（含出血·直接送印）") { exportPNG(kind: "print") }
            Button("送印打包 ZIP（含说明/刀线/白墨）") { exportPrintBundleZIP() }
            Button("成品图 PNG（已裁切）") { exportPNG(kind: "trim") }
            Button("校对图 PNG（含遮罩）") { exportPNG(kind: "proof") }
            Button("模板线稿 SVG") { exportSVG() }
            Menu("更多印厂格式") {
                Button("印厂 PDF (RGB)") { exportPrintPDF(cmyk: false) }
                Button("印厂 PDF (CMYK)") { exportPrintPDF(cmyk: true) }
                Button("分层 PSD (RGB)") { exportPrintPSD(cmyk: false) }
                Button("分层 PSD (CMYK)") { exportPrintPSD(cmyk: true) }
            }
            Divider()
            Button("3D 样机图 PNG") { exportMockupPNG() }
            Button(isExportingVideo ? "正在导出 MP4…" : "导出 3D 旋转展示视频 MP4") {
                exportTurntableVideo()
            }
            .disabled(isExportingVideo)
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
        if kind == "print",
           bridge.preferences.preflightGateOnPrintExport,
           (bridge.state.preflight?.totalIssueCount ?? 0) > 0 {
            showPreflightGateAlert = true
            return
        }
        performExportPNG(kind: kind)
    }

    private var helpGuideSheet: some View {
        let steps: [(title: String, desc: String, icon: String)] = [
            ("1. 选模板", "先选制品（吧唧、亚克力、明信片或本子），画布会按真实毫米与出血自动建好。", "square.stack.3d.up"),
            ("2. 导图调构图", "导入图片并缩放定位；原图没画出血时可开启「镜像 / 边缘」自动补出血。", "photo.badge.plus"),
            ("3. 预览确认效果", "在实物预览、3D 样机或同人摊位确认反光、厚度和最终裁切范围。", "sparkles"),
            ("4. 一键保存送印", "导出「印刷稿 PNG」或「送印打包 ZIP」，自动裁切为准确尺寸并写入 DPI。", "printer.fill"),
        ]
        let cur = steps[min(max(0, helpGuideStep), steps.count - 1)]
        return NavigationStack {
            VStack(spacing: 18) {
                Image(systemName: cur.icon)
                    .font(.system(size: 52, weight: .semibold))
                    .foregroundStyle(.tint)
                    .frame(height: 110)
                    .frame(maxWidth: .infinity)
                    .background(.quaternary.opacity(0.4), in: RoundedRectangle(cornerRadius: 16))
                    .symbolEffect(.pulse, isActive: helpGuidePlaying)
                Text(cur.title).font(.title3.weight(.semibold))
                Text(cur.desc).font(.callout).foregroundStyle(.secondary).multilineTextAlignment(.center)
                HStack(spacing: 12) {
                    Button { helpGuideStep = (helpGuideStep + steps.count - 1) % steps.count } label: {
                        Image(systemName: "chevron.left")
                    }
                    Button(helpGuidePlaying ? "暂停" : "播放") { helpGuidePlaying.toggle() }
                    Button { helpGuideStep = (helpGuideStep + 1) % steps.count } label: {
                        Image(systemName: "chevron.right")
                    }
                }
                HStack(spacing: 6) {
                    ForEach(0..<steps.count, id: \.self) { idx in
                        Capsule()
                            .fill(idx == helpGuideStep ? Color.accentColor : Color.secondary.opacity(0.3))
                            .frame(width: idx == helpGuideStep ? 28 : 10, height: 5)
                            .onTapGesture { helpGuideStep = idx }
                    }
                }
            }
            .padding(24)
            .navigationTitle("30 秒送印引导")
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("开始使用") { showHelpGuide = false }
                }
            }
            .task(id: helpGuidePlaying) {
                guard helpGuidePlaying else { return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(3.2))
                    if Task.isCancelled || !helpGuidePlaying { break }
                    helpGuideStep = (helpGuideStep + 1) % steps.count
                }
            }
        }
        .frame(minWidth: 420, minHeight: 360)
    }

    private func performExportPNG(kind: String) {
        guard let data = bridge.exportSheetPNG(kind: kind) else {
            errorAlertMessage = bridge.lastError ?? "PNG 导出失败。"
            return
        }
        let name = bridge.deliveryFilename(kind: kind)
        saveFile(defaultName: name, contentType: .png, data: data)
    }

    private func exportPrintBundleZIP() {
        guard let data = bridge.exportPrintBundleZIP() else {
            errorAlertMessage = bridge.lastError ?? "送印打包 ZIP 导出失败。"
            return
        }
        saveFile(defaultName: bridge.deliveryFilename(kind: "bundle"), contentType: .zip, data: data)
    }

    private func exportPrintPDF(cmyk: Bool) {
        guard let data = bridge.exportPrintPDF(cmyk: cmyk) else {
            errorAlertMessage = bridge.lastError ?? "PDF 导出失败。"
            return
        }
        saveFile(defaultName: bridge.deliveryFilename(kind: cmyk ? "pdf_cmyk" : "pdf"), contentType: .pdf, data: data)
    }

    private func exportPrintPSD(cmyk: Bool) {
        guard let data = bridge.exportPrintPSD(cmyk: cmyk) else {
            errorAlertMessage = bridge.lastError ?? "PSD 导出失败。"
            return
        }
        let psdType = UTType(filenameExtension: "psd") ?? .data
        saveFile(defaultName: bridge.deliveryFilename(kind: cmyk ? "psd_cmyk" : "psd"), contentType: psdType, data: data)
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
        saveFile(defaultName: bridge.deliveryFilename(kind: "svg"), contentType: .svg, data: data)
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
        videoExportProgress = 0
        let shape = bridge.state.motion.videoShape
        let includeAudio = bridge.preferences.includeAudioInVideoExport
        Task {
            defer {
                isExportingVideo = false
                videoExportProgress = 0
            }
            do {
                try await MerchVideoExporter.exportMotionMP4(
                    bridge: bridge,
                    to: dest,
                    shape: shape,
                    includeAudio: includeAudio,
                    onProgress: { p in videoExportProgress = p }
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

    private func exportTurntableVideo() {
        let preset = bridge.state.turntable.preset.rawValue
        let defaultName = "saier-\(bridge.state.spec.id)-3d-\(preset).mp4"
        #if os(macOS)
        let panel = NSSavePanel()
        panel.nameFieldStringValue = defaultName
        panel.allowedContentTypes = [.mpeg4Movie]
        guard panel.runModal() == .OK, let dest = panel.url else { return }
        #else
        let dest = FileManager.default.temporaryDirectory.appendingPathComponent(defaultName)
        #endif
        if bridge.state.turntablePlaying {
            bridge.setTurntablePlaying(false)
        }
        isExportingVideo = true
        videoExportProgress = 0
        let shape = bridge.state.turntable.videoShape
        let duration = bridge.state.turntable.speed.durationSeconds
        Task {
            defer {
                isExportingVideo = false
                videoExportProgress = 0
            }
            do {
                try await MerchVideoExporter.exportTurntableMP4(
                    bridge: bridge,
                    to: dest,
                    shape: shape,
                    durationSeconds: duration,
                    onProgress: { p in videoExportProgress = p }
                )
                #if os(macOS)
                showToast("3D 展示视频已导出：\(dest.lastPathComponent)")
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

private struct MotionScrubSlider: View {
    let bridge: MerchEngineBridge
    let isSpring: Bool
    let width: CGFloat

    var body: some View {
        Slider(
            value: Binding(
                get: {
                    let amt = bridge.liveMotionProgress.amount
                    return isSpring ? (amt + 1.0) * 0.5 : amt
                },
                set: { v in
                    let mapped = isSpring ? v * 2.0 - 1.0 : v
                    bridge.scrubMotion(amount: mapped, angle: bridge.liveMotionAngle, side: bridge.liveMotionSide)
                }
            ),
            in: 0...1
        )
        .frame(width: width)
    }
}

private struct WrappingPillLayout: Layout {
    var spacing: CGFloat = 5
    var lineSpacing: CGFloat = 5

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let maxWidth = proposal.width ?? .infinity
        var x: CGFloat = 0
        var y: CGFloat = 0
        var rowHeight: CGFloat = 0
        var usedWidth: CGFloat = 0

        for sub in subviews {
            let size = sub.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > maxWidth {
                x = 0
                y += rowHeight + lineSpacing
                rowHeight = 0
            }
            x += size.width + spacing
            usedWidth = max(usedWidth, x - spacing)
            rowHeight = max(rowHeight, size.height)
        }
        return CGSize(width: usedWidth, height: y + rowHeight)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX
        var y = bounds.minY
        var rowHeight: CGFloat = 0

        for sub in subviews {
            let size = sub.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX {
                x = bounds.minX
                y += rowHeight + lineSpacing
                rowHeight = 0
            }
            sub.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            rowHeight = max(rowHeight, size.height)
        }
    }
}

private struct SidebarFamilySection: View {
    let family: MerchTemplateFamily
    let displayPreset: MerchTemplatePreset
    let activeId: String
    let isExpanded: Bool
    let isDisabled: Bool
    let onToggleExpand: () -> Void
    let onSelectVariant: (MerchTemplatePreset) -> Void
    @State private var isHovered = false

    var body: some View {
        let containsActive = family.variants.contains { $0.id == activeId }
        let sizeText = "\(Int(displayPreset.spec.trim_width_mm.rounded()))×\(Int(displayPreset.spec.trim_height_mm.rounded())) mm"
        VStack(alignment: .leading, spacing: 4) {
            Button(action: onToggleExpand) {
                HStack(spacing: 10) {
                    MerchTemplateSilhouetteView(spec: displayPreset.spec, isSelected: containsActive)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(family.familyNameZh)
                            .font(.callout.weight(containsActive ? .semibold : .regular))
                            .foregroundStyle(containsActive ? Color.accentColor : Color.primary)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        Text(sizeText)
                            .font(.caption2.monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                    Spacer(minLength: 4)
                    Text("\(family.variants.count) 款")
                        .font(.system(size: 10, weight: .medium))
                        .foregroundStyle(containsActive ? Color.accentColor : .secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(
                            containsActive ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.06),
                            in: Capsule()
                        )
                    Image(systemName: isExpanded ? "chevron.down" : "chevron.right")
                        .font(.system(size: 9, weight: .semibold))
                        .foregroundStyle(.tertiary)
                }
                .padding(.vertical, 5)
                .padding(.horizontal, 8)
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(RoundedRectangle(cornerRadius: MerchRadius.md))
                .background(
                    containsActive ? Color.accentColor.opacity(0.10) : (isHovered ? Color.primary.opacity(0.055) : Color.clear),
                    in: RoundedRectangle(cornerRadius: MerchRadius.md)
                )
            }
            .buttonStyle(.plain)
            .onHover { isHovered = $0 }
            .accessibilityLabel("\(family.familyNameZh)，\(family.variants.count) 种规格，\(isExpanded ? "已展开" : "点击展开")")

            if isExpanded {
                WrappingPillLayout(spacing: 5, lineSpacing: 5) {
                    ForEach(family.variants) { preset in
                        let selected = preset.id == activeId
                        Button {
                            onSelectVariant(preset)
                        } label: {
                            HStack(spacing: 3) {
                                if selected {
                                    Image(systemName: "checkmark")
                                        .font(.system(size: 8.5, weight: .bold))
                                }
                                Text(preset.catalog?.variant_label_zh ?? preset.spec.name_zh)
                                    .font(.caption2.weight(selected ? .semibold : .regular))
                                    .lineLimit(1)
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .foregroundStyle(selected ? Color.accentColor : Color.primary)
                            .background(
                                selected ? Color.accentColor.opacity(0.16) : Color.primary.opacity(0.055),
                                in: Capsule()
                            )
                            .overlay(
                                Capsule()
                                    .strokeBorder(selected ? Color.accentColor.opacity(0.45) : Color.primary.opacity(0.08), lineWidth: 0.6)
                            )
                        }
                        .buttonStyle(.plain)
                        .disabled(isDisabled)
                        .accessibilityLabel(preset.spec.name_zh)
                        .accessibilityAddTraits(selected ? .isSelected : [])
                        .help("\(preset.spec.name_zh) · \(Int(preset.spec.trim_width_mm.rounded()))×\(Int(preset.spec.trim_height_mm.rounded())) mm")
                    }
                }
                .padding(.leading, 44)
                .padding(.trailing, 6)
                .padding(.bottom, 4)
            }
        }
    }
}

private struct SidebarTemplateRow: View {
    let preset: MerchTemplatePreset
    let isSelected: Bool
    var matchedTag: String? = nil
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        let sizeText = "\(Int(preset.spec.trim_width_mm.rounded()))×\(Int(preset.spec.trim_height_mm.rounded())) mm"
        Button(action: action) {
            HStack(spacing: 10) {
                MerchTemplateSilhouetteView(spec: preset.spec, isSelected: isSelected)
                VStack(alignment: .leading, spacing: 2) {
                    Text(preset.spec.name_zh)
                        .font(.callout.weight(isSelected ? .semibold : .regular))
                        .foregroundStyle(isSelected ? Color.accentColor : Color.primary)
                        .lineLimit(1)
                        .truncationMode(.tail)
                    Text(sizeText)
                        .font(.caption2.monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 4)
                if let matchedTag, !matchedTag.isEmpty {
                    Text(matchedTag)
                        .font(.system(size: 9.5, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 2)
                        .background(Color.primary.opacity(0.07), in: Capsule())
                        .lineLimit(1)
                }
                if isSelected {
                    Image(systemName: "checkmark.circle.fill")
                        .font(.caption)
                        .foregroundStyle(Color.accentColor)
                }
            }
            .padding(.vertical, 5)
            .padding(.horizontal, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .contentShape(RoundedRectangle(cornerRadius: MerchRadius.md))
            .background(
                isSelected ? Color.accentColor.opacity(0.14) : (isHovered ? Color.primary.opacity(0.055) : Color.clear),
                in: RoundedRectangle(cornerRadius: MerchRadius.md)
            )
            .overlay(
                RoundedRectangle(cornerRadius: MerchRadius.md)
                    .strokeBorder(isSelected ? Color.accentColor.opacity(0.28) : Color.clear, lineWidth: 0.6)
            )
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        .help("\(preset.spec.name_zh) · \(sizeText)")
    }
}

private struct SidebarPreflightCard: View {
    let issueCount: Int
    let subtitle: String
    let action: () -> Void
    @State private var isHovered = false

    var body: some View {
        let tint: Color = issueCount == 0 ? .green : .orange
        Button(action: action) {
            HStack(spacing: 8) {
                Image(systemName: issueCount == 0 ? "checkmark.shield.fill" : "exclamationmark.triangle.fill")
                    .font(.callout)
                    .foregroundStyle(tint)
                    .frame(width: 20, alignment: .center)
                VStack(alignment: .leading, spacing: 1) {
                    Text(issueCount == 0 ? "印前体检通过" : "印前提醒 · \(issueCount) 项")
                        .font(.caption.weight(.semibold))
                        .foregroundStyle(.primary)
                    Text(subtitle)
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
            .contentShape(RoundedRectangle(cornerRadius: MerchRadius.md))
            .background(
                tint.opacity(isHovered ? 0.16 : 0.10),
                in: RoundedRectangle(cornerRadius: MerchRadius.md)
            )
            .overlay(
                RoundedRectangle(cornerRadius: MerchRadius.md)
                    .strokeBorder(tint.opacity(isHovered ? 0.36 : 0.22), lineWidth: 0.6)
            )
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
    }
}

private struct StageGestureGuidePill: View {
    let mode: MerchViewMode
    let motionAction: MerchMotionAction

    @Environment(\.accessibilityReduceMotion) private var reduceMotion
    @Environment(\.colorScheme) private var systemColorScheme
    @State private var animate = false

    private var guideSpec: (symbol: String, text: String, dx: CGFloat, dy: CGFloat, deg: Double, duration: Double) {
        switch mode {
        case .flat:
            return ("hand.draw", "拖动排版 · 滚轮缩放 · 方向键微调", 5, 2, 0, 1.15)
        case .showcase:
            return ("arrow.left.and.right", "左右拖动查看反光角度", 5, 0, 0, 1.0)
        case .mockup3d:
            return ("rotate.3d", "拖动 360° 旋转 · 点下方播放自动转盘", 4, 0, 10, 1.25)
        case .booth:
            return ("arrow.left.and.right", "左右拖动微调光影 · 右侧可改宣图文案", 5, 0, 0, 1.1)
        case .compare:
            return ("arrow.up.and.down", "上下拖动切换倾角，对比实测厚度", 0, 4, 0, 0.95)
        case .motion:
            switch motionAction {
            case .peel:
                return ("hand.point.up.left", "从边角向内拖动揭开贴纸 · 点下方播放演示", 5, -3, -6, 0.95)
            case .open:
                return ("hand.draw", "左右拖动拆开封装袋 · 点下方播放演示", 5, 2, 0, 0.95)
            case .tear:
                return ("arrow.left.and.right", "左右拖动沿虚线撕开 · 点下方播放演示", 6, 0, 0, 0.95)
            case .swing:
                return ("arrow.left.and.right", "左右拖动晃动挂件，松手自然回摆", 0, 0, 16, 0.85)
            case .shaker:
                return ("sparkles", "左右晃动摇摇乐，看胶囊星星碰撞 · 点下方播放导出", 6, 0, 14, 0.85)
            }
        }
    }

    var body: some View {
        let spec = guideSpec
        let active = animate && !reduceMotion
        HStack(spacing: 8) {
            ZStack {
                Circle()
                    .fill(Color.accentColor.opacity(0.16))
                    .frame(width: 24, height: 24)
                Image(systemName: spec.symbol)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(Color.accentColor)
                    .offset(x: active ? spec.dx : -spec.dx * 0.5, y: active ? spec.dy : -spec.dy * 0.5)
                    .rotationEffect(.degrees(active ? spec.deg : -spec.deg))
            }
            Text(spec.text)
                .font(.caption.weight(.medium))
                .foregroundStyle(.primary.opacity(0.9))
        }
        .padding(.leading, 7)
        .padding(.trailing, 13)
        .padding(.vertical, 6)
        .merchGlassSurface(in: Capsule())
        .task(id: "\(mode.rawValue):\(motionAction.rawValue)") {
            animate = false
            guard !reduceMotion else { return }
            withAnimation(.easeInOut(duration: spec.duration).repeatForever(autoreverses: true)) {
                animate = true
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
