import AppKit
import CoreGraphics
import Foundation
import SwiftUI

struct MacBrushSupportLink: Codable, Equatable, Hashable, Sendable {
    let platform: String
    let url: String
    let label: String?

    func displayLabel(isZh: Bool) -> String {
        if let label, !label.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            return label
        }
        switch platform {
        case "afdian": return isZh ? "爱发电" : "Afdian"
        case "kofi": return "Ko-fi"
        case "gumroad": return "Gumroad"
        case "booth": return "BOOTH"
        case "patreon": return "Patreon"
        case "github-sponsors": return "GitHub Sponsors"
        default:
            if let host = URL(string: url)?.host?.lowercased() {
                return host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
            }
            return isZh ? "外链" : "Website"
        }
    }
}

struct MacBrushMarketplaceItem: Identifiable, Codable, Equatable, Sendable {
    let slug: String
    let name: String
    let nameZh: String?
    let description: String
    let descriptionZh: String?
    let category: String
    let tags: [String]
    let authorName: String
    let authorHandle: String?
    let authorUrl: String?
    let license: String
    let downloads: UInt64
    let likes: UInt64
    let updatedAt: UInt64
    let revision: UInt64
    let featured: Bool
    let distribution: String
    let fullPackUrl: String?
    let fullPackLabel: String?
    let supportLinks: [MacBrushSupportLink]
    let presetIds: [String]
    let packageJson: String

    var id: String { slug }
    var isSample: Bool { distribution == "sample" || fullPackUrl != nil }

    func localizedName(isZh: Bool) -> String {
        if isZh, let nameZh, !nameZh.isEmpty { return nameZh }
        return name
    }

    func localizedDescription(isZh: Bool) -> String {
        if isZh, let descriptionZh, !descriptionZh.isEmpty { return descriptionZh }
        return description
    }

    func fullPackButtonLabel(isZh: Bool) -> String {
        let hostLabel: String
        if let fullPackUrl, let parsed = URL(string: fullPackUrl), let host = parsed.host?.lowercased() {
            if host == "afdian.com" || host.hasSuffix(".afdian.com") || host == "afdian.net" || host.hasSuffix(".afdian.net") {
                hostLabel = isZh ? "爱发电" : "Afdian"
            } else if host == "ko-fi.com" || host.hasSuffix(".ko-fi.com") {
                hostLabel = "Ko-fi"
            } else if host == "gumroad.com" || host.hasSuffix(".gumroad.com") {
                hostLabel = "Gumroad"
            } else if host == "booth.pm" || host.hasSuffix(".booth.pm") {
                hostLabel = "BOOTH"
            } else if host == "patreon.com" || host.hasSuffix(".patreon.com") {
                hostLabel = "Patreon"
            } else {
                hostLabel = host.hasPrefix("www.") ? String(host.dropFirst(4)) : host
            }
        } else {
            hostLabel = isZh ? "商店" : "Store"
        }
        if let fullPackLabel, !fullPackLabel.isEmpty {
            return "\(fullPackLabel) · \(hostLabel)"
        }
        return isZh ? "完整包 · \(hostLabel)" : "Full Pack · \(hostLabel)"
    }
}

struct MacBrushMarketplaceResponse: Codable, Sendable {
    let entries: [MacBrushMarketplaceItem]
    let offline: Bool
    let needsLogin: Bool
    let error: String?
}

struct BrushMarketplaceSheet: View {
    var model: StudioModel
    var account: SaierAccountStore
    @Environment(\.dismiss) private var dismiss
    @Environment(\.colorScheme) private var colorScheme

    @State private var entries: [MacBrushMarketplaceItem] = []
    @State private var offline: Bool = false
    @State private var isLoading: Bool = false
    @State private var query: String = ""
    @State private var selectedCategory: String = "all"
    @State private var selectedEdition: String = "all"
    @State private var selectedSort: String = "popular"
    @State private var previewImages: [String: CGImage] = [:]
    @State private var installedSlugs: Set<String> = []

    private var isZh: Bool { model.isZh }
    private var isDark: Bool {
        switch model.preferredColorScheme {
        case .dark: return true
        case .light: return false
        default: return colorScheme == .dark
        }
    }

    private var categories: [(id: String, label: String)] {
        [
            ("all", L10n.pick(isZh, "全部", "All")),
            ("lineart", L10n.pick(isZh, "勾线", "Lineart")),
            ("sketch", L10n.pick(isZh, "草稿", "Sketch")),
            ("painting", L10n.pick(isZh, "厚涂", "Painting")),
            ("watercolor", L10n.pick(isZh, "水彩", "Watercolor")),
            ("texture", L10n.pick(isZh, "肌理", "Texture")),
            ("fx", L10n.pick(isZh, "特效", "FX")),
            ("community", L10n.pick(isZh, "社区", "Community")),
        ]
    }

    private var filteredEntries: [MacBrushMarketplaceItem] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let filtered = entries.filter { item in
            if selectedCategory != "all" && item.category != selectedCategory { return false }
            if selectedEdition == "free" && item.isSample { return false }
            if selectedEdition == "sample" && !item.isSample { return false }
            if q.isEmpty { return true }
            let haystack = ([
                item.name,
                item.nameZh ?? "",
                item.description,
                item.descriptionZh ?? "",
                item.authorName,
            ] + item.tags).joined(separator: " ").lowercased()
            return haystack.contains(q)
        }
        return filtered.sorted { a, b in
            switch selectedSort {
            case "newest":
                return a.updatedAt > b.updatedAt
            case "name":
                return a.localizedName(isZh: isZh).localizedCaseInsensitiveCompare(b.localizedName(isZh: isZh)) == .orderedAscending
            default:
                let sa = (a.featured ? 10_000 : 0) + a.downloads + a.likes * 3
                let sb = (b.featured ? 10_000 : 0) + b.downloads + b.likes * 3
                return sa > sb
            }
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MacSpacing.md) {
            header
            filters
            categoryBar
            if offline {
                HStack(spacing: MacSpacing.xs) {
                    Image(systemName: "wifi.slash")
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    Text(L10n.pick(isZh, "社区暂不可用，当前显示内置开源精选笔刷目录。", "Community unavailable. Showing built-in curated open-source brushes."))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, MacSpacing.sm)
                .padding(.vertical, MacSpacing.xs)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background(MacSurfaceRole.statusWarning.opacity(0.1), in: RoundedRectangle(cornerRadius: MacRadius.sm))
            }
            Divider()
            ScrollView {
                if filteredEntries.isEmpty {
                    Text(L10n.pick(isZh, "没有找到匹配的笔刷。", "No matching brushes found."))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, minHeight: 160)
                } else {
                    LazyVGrid(
                        columns: [
                            GridItem(.flexible(minimum: 280), spacing: MacSpacing.md),
                            GridItem(.flexible(minimum: 280), spacing: MacSpacing.md),
                        ],
                        spacing: MacSpacing.md
                    ) {
                        ForEach(filteredEntries) { item in
                            marketplaceCard(item)
                        }
                    }
                    .padding(.vertical, MacSpacing.xxs)
                }
            }
        }
        .padding(MacSpacing.lg)
        .frame(width: 780, height: 620)
        .preferredColorScheme(model.preferredColorScheme)
        .onAppear {
            if entries.isEmpty {
                entries = StudioModel.loadCuratedBrushMarketplace().entries
                schedulePreviews(for: entries)
            }
            Task { await refreshLiveCatalog() }
        }
        .onChange(of: isDark) { _, _ in
            previewImages.removeAll()
            schedulePreviews(for: entries)
        }
    }

    private var header: some View {
        HStack {
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: MacSpacing.xs) {
                    Image(systemName: "storefront")
                    Text(L10n.pick(isZh, "开源笔刷市场", "Open-Source Brush Marketplace"))
                        .font(MacTypography.panelTitle)
                }
                Text(L10n.pick(
                    isZh,
                    "原生引擎实时渲染预览，支持画布真压感试画、一键安装及创作者打赏/完整包外链。",
                    "Authentic native previews with live canvas trial, 1-click install, and creator support links."
                ))
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
            }
            Spacer()
            Button {
                Task { await refreshLiveCatalog() }
            } label: {
                if isLoading {
                    ProgressView().controlSize(.small)
                } else {
                    Label(L10n.pick(isZh, "刷新", "Refresh"), systemImage: "arrow.clockwise")
                }
            }
            .disabled(isLoading)

            Button(L10n.close(isZh: isZh)) {
                dismiss()
            }
            .keyboardShortcut(.cancelAction)
        }
    }

    private var filters: some View {
        HStack(spacing: MacSpacing.sm) {
            TextField(L10n.pick(isZh, "搜索笔刷名、作者或标签…", "Search brushes, authors, tags…"), text: $query)
                .textFieldStyle(.roundedBorder)

            Picker("", selection: $selectedEdition) {
                Text(L10n.pick(isZh, "全部版本", "All editions")).tag("all")
                Text(L10n.pick(isZh, "纯开源免费", "Free OSS")).tag("free")
                Text(L10n.pick(isZh, "免费试画版", "Sample (+ Full)")).tag("sample")
            }
            .labelsHidden()
            .frame(width: 132)

            Picker("", selection: $selectedSort) {
                Text(L10n.pick(isZh, "最热门", "Popular")).tag("popular")
                Text(L10n.pick(isZh, "最新", "Newest")).tag("newest")
                Text(L10n.pick(isZh, "名称", "Name")).tag("name")
            }
            .labelsHidden()
            .frame(width: 100)
        }
    }

    private var categoryBar: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: MacSpacing.xs) {
                ForEach(categories, id: \.id) { cat in
                    let active = selectedCategory == cat.id
                    Button(cat.label) {
                        selectedCategory = cat.id
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .tint(active ? .accentColor : nil)
                }
            }
        }
    }

    private func marketplaceCard(_ item: MacBrushMarketplaceItem) -> some View {
        let previewKey = "\(item.slug):\(item.revision):\(isDark)"
        let alreadyInstalled = installedSlugs.contains(item.slug)
            || item.presetIds.contains(where: { pid in model.snapshot.customPresets.contains(where: { $0.id == pid }) })
        return VStack(alignment: .leading, spacing: MacSpacing.xs) {
            ZStack {
                RoundedRectangle(cornerRadius: MacRadius.sm)
                    .fill(isDark ? Color.black.opacity(0.32) : Color.black.opacity(0.05))
                if let img = previewImages[previewKey] {
                    Image(decorative: img, scale: 2.0)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                        .padding(4)
                } else {
                    ProgressView().controlSize(.mini)
                }
            }
            .frame(height: 58)

            HStack(spacing: 4) {
                Text(item.localizedName(isZh: isZh))
                    .font(.system(size: 12.5, weight: .semibold))
                    .lineLimit(1)
                Spacer(minLength: 4)
                if item.isSample {
                    Text(L10n.pick(isZh, "试画版", "Sample"))
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(Color.accentColor)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 2)
                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                }
                Text(item.license)
                    .font(.system(size: 9.5, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 5)
                    .padding(.vertical, 2)
                    .background(Color.secondary.opacity(0.12), in: RoundedRectangle(cornerRadius: 4))
            }

            Text(item.localizedDescription(isZh: isZh))
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
                .lineLimit(2)
                .frame(minHeight: 28, alignment: .topLeading)

            HStack {
                Text(item.authorName)
                    .font(.system(size: 10.5))
                    .foregroundStyle(.secondary)
                Spacer()
                Text("\(item.downloads) \(L10n.pick(isZh, "次安装", "installs"))")
                    .font(.system(size: 10, design: .monospaced))
                    .foregroundStyle(.secondary)
            }

            if item.fullPackUrl != nil || !item.supportLinks.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 4) {
                        if let fullUrl = item.fullPackUrl {
                            Button {
                                openSafeHttpsURL(fullUrl)
                            } label: {
                                Label(item.fullPackButtonLabel(isZh: isZh), systemImage: "arrow.up.right.square")
                                    .font(.system(size: 10, weight: .medium))
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                            .tint(.accentColor)
                            .help(fullUrl)
                        }
                        ForEach(item.supportLinks, id: \.url) { link in
                            Button {
                                openSafeHttpsURL(link.url)
                            } label: {
                                Label(link.displayLabel(isZh: isZh), systemImage: "heart")
                                    .font(.system(size: 10))
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                            .help(link.url)
                        }
                    }
                }
            }

            HStack(spacing: MacSpacing.xs) {
                Button(L10n.pick(isZh, "画布试画", "Try on Canvas")) {
                    model.tryBrushPackageJson(item.packageJson)
                    dismiss()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                Spacer()

                Button {
                    model.importBrushPackageJson(item.packageJson)
                    installedSlugs.insert(item.slug)
                } label: {
                    Text(alreadyInstalled
                        ? L10n.pick(isZh, "已安装", "Installed")
                        : L10n.pick(isZh, "一键安装", "Install"))
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
            .padding(.top, 2)
        }
        .padding(MacSpacing.sm)
        .background(Color.secondary.opacity(0.06), in: RoundedRectangle(cornerRadius: MacRadius.md))
        .overlay(
            RoundedRectangle(cornerRadius: MacRadius.md)
                .stroke(Color.secondary.opacity(0.16), lineWidth: 1)
        )
    }

    private func openSafeHttpsURL(_ raw: String) {
        guard let url = URL(string: raw),
              url.scheme?.lowercased() == "https",
              url.user == nil,
              url.password == nil,
              let host = url.host,
              !host.isEmpty
        else { return }
        NSWorkspace.shared.open(url)
    }

    private func refreshLiveCatalog() async {
        isLoading = true
        defer { isLoading = false }
        let creds = await account.bearerTokenIfSignedIn()
        let result = await Task.detached(priority: .userInitiated) {
            StudioModel.fetchBrushMarketplace(bearerToken: creds?.token, expectedUID: creds?.uid)
        }.value
        entries = result.entries
        offline = result.offline
        schedulePreviews(for: result.entries)
    }

    private func schedulePreviews(for items: [MacBrushMarketplaceItem]) {
        let dark = isDark
        for item in items {
            let key = "\(item.slug):\(item.revision):\(dark)"
            if previewImages[key] != nil { continue }
            let pkgJson = item.packageJson
            Task.detached(priority: .utility) {
                guard let image = StudioModel.renderBrushPackagePreviewImage(
                    packageJson: pkgJson,
                    width: 240,
                    height: 60,
                    darkMode: dark
                ) else { return }
                await MainActor.run {
                    previewImages[key] = image
                }
            }
        }
    }
}
