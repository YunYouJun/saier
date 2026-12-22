import AppKit
import SwiftUI

/// Bounded native macOS parameter form sheet for declarative plugin actions (ADR D20 Red Line #4).
struct PluginActionParameterSheet: View {
    var model: StudioModel
    let pending: PendingPluginAction

    @Environment(\.dismiss) private var dismiss
    @State private var doubleValues: [String: Double] = [:]
    @State private var intValues: [String: Int] = [:]
    @State private var boolValues: [String: Bool] = [:]
    @State private var stringValues: [String: String] = [:]
    @State private var colorValues: [String: Color] = [:]

    private func loadDefaults() {
        doubleValues.removeAll()
        intValues.removeAll()
        boolValues.removeAll()
        stringValues.removeAll()
        colorValues.removeAll()
        for param in pending.action.params {
            switch param.kind {
            case "number":
                doubleValues[param.id] = param.defaultNumber ?? param.min ?? 0.0
            case "int":
                intValues[param.id] = param.defaultInt ?? Int((param.min ?? 0.0).rounded())
            case "bool":
                boolValues[param.id] = param.defaultBool ?? false
            case "enum":
                stringValues[param.id] = param.defaultString ?? param.options.first?.value ?? ""
            case "color":
                let rgba = param.defaultColorRGBA ?? [1.0, 1.0, 1.0, 1.0]
                colorValues[param.id] = Color(.sRGB, red: rgba[0], green: rgba[1], blue: rgba[2], opacity: rgba[3])
            case "text":
                stringValues[param.id] = param.defaultString ?? ""
            default:
                break
            }
        }
    }

    private func buildParamsPayload() -> [String: Any] {
        var out: [String: Any] = [:]
        for param in pending.action.params {
            switch param.kind {
            case "number":
                out[param.id] = doubleValues[param.id] ?? param.defaultNumber ?? 0.0
            case "int":
                out[param.id] = intValues[param.id] ?? param.defaultInt ?? 0
            case "bool":
                out[param.id] = boolValues[param.id] ?? param.defaultBool ?? false
            case "enum":
                out[param.id] = stringValues[param.id] ?? param.defaultString ?? ""
            case "color":
                let col = colorValues[param.id] ?? .white
                let ns = NSColor(col).usingColorSpace(.sRGB) ?? .white
                out[param.id] = [
                    Double(ns.redComponent),
                    Double(ns.greenComponent),
                    Double(ns.blueComponent),
                    Double(ns.alphaComponent),
                ]
            case "text":
                out[param.id] = stringValues[param.id] ?? param.defaultString ?? ""
            default:
                break
            }
        }
        return out
    }

    var body: some View {
        let isZh = model.isZh

        VStack(alignment: .leading, spacing: 0) {
            VStack(alignment: .leading, spacing: 2) {
                Text(pending.action.label)
                    .font(MacTypography.panelTitle)
                Text(pending.plugin.name)
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, MacSpacing.lg)
            .padding(.top, MacSpacing.lg)
            .padding(.bottom, MacSpacing.sm)

            Divider()

            ScrollView {
                VStack(alignment: .leading, spacing: MacSpacing.md) {
                    if !pending.action.description.isEmpty {
                        Text(pending.action.description)
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                    }

                    ForEach(pending.action.params) { param in
                        parameterRow(param)
                    }
                }
                .padding(MacSpacing.lg)
            }
            .frame(maxHeight: 420)

            Divider()

            HStack {
                Button(L10n.pick(isZh, "重置默认", "Reset Defaults")) {
                    loadDefaults()
                }
                .buttonStyle(.borderless)

                Spacer()

                Button(L10n.pick(isZh, "取消", "Cancel")) {
                    model.pendingPluginAction = nil
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button(L10n.pick(isZh, "运行", "Run")) {
                    model.runPluginAction(
                        pluginId: pending.plugin.id,
                        actionId: pending.action.id,
                        params: buildParamsPayload()
                    )
                    model.pendingPluginAction = nil
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
            .padding(MacSpacing.lg)
        }
        .frame(width: 420)
        .onAppear { loadDefaults() }
        .preferredColorScheme(model.preferredColorScheme)
    }

    @ViewBuilder
    private func parameterRow(_ param: MacPluginParamView) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.xxs) {
            switch param.kind {
            case "number":
                let lo = param.min ?? 0.0
                let hi = param.max ?? 1.0
                let step = param.step ?? ((hi - lo) / 100.0)
                let val = doubleValues[param.id] ?? param.defaultNumber ?? lo
                HStack {
                    Text(param.label)
                        .font(MacTypography.controlCompact)
                    Spacer()
                    let unit = param.unit ?? ""
                    Text(String(format: step >= 1 ? "%.0f%@" : "%.2f%@", val, unit))
                        .font(MacTypography.monoValue)
                        .foregroundStyle(.secondary)
                }
                Slider(
                    value: Binding(
                        get: { doubleValues[param.id] ?? param.defaultNumber ?? lo },
                        set: { doubleValues[param.id] = $0 }
                    ),
                    in: lo...max(lo + 0.001, hi),
                    step: max(0.001, step)
                )
            case "int":
                let lo = Int((param.min ?? 0.0).rounded())
                let hi = Int((param.max ?? 100.0).rounded())
                let unit = param.unit ?? ""
                HStack {
                    Text(param.label)
                        .font(MacTypography.controlCompact)
                    Spacer()
                    Text("\(intValues[param.id] ?? param.defaultInt ?? lo)\(unit)")
                        .font(MacTypography.monoValue)
                        .foregroundStyle(.secondary)
                }
                Slider(
                    value: Binding(
                        get: { Double(intValues[param.id] ?? param.defaultInt ?? lo) },
                        set: { intValues[param.id] = Int($0.rounded()) }
                    ),
                    in: Double(lo)...Double(max(lo + 1, hi)),
                    step: 1
                )
            case "bool":
                Toggle(
                    param.label,
                    isOn: Binding(
                        get: { boolValues[param.id] ?? param.defaultBool ?? false },
                        set: { boolValues[param.id] = $0 }
                    )
                )
                .font(MacTypography.controlCompact)
            case "enum":
                Picker(
                    param.label,
                    selection: Binding(
                        get: { stringValues[param.id] ?? param.defaultString ?? param.options.first?.value ?? "" },
                        set: { stringValues[param.id] = $0 }
                    )
                ) {
                    ForEach(param.options, id: \.value) { opt in
                        Text(opt.label).tag(opt.value)
                    }
                }
                .font(MacTypography.controlCompact)
            case "color":
                ColorPicker(
                    param.label,
                    selection: Binding(
                        get: { colorValues[param.id] ?? .white },
                        set: { colorValues[param.id] = $0 }
                    ),
                    supportsOpacity: true
                )
                .font(MacTypography.controlCompact)
            case "text":
                let maxChars = max(1, Int((param.max ?? 128.0).rounded()))
                VStack(alignment: .leading, spacing: 2) {
                    Text(param.label)
                        .font(MacTypography.controlCompact)
                    TextField(
                        param.label,
                        text: Binding(
                            get: { stringValues[param.id] ?? param.defaultString ?? "" },
                            set: { stringValues[param.id] = String($0.prefix(maxChars)) }
                        )
                    )
                    .textFieldStyle(.roundedBorder)
                    .font(MacTypography.controlCompact)
                }
            default:
                EmptyView()
            }

            if !param.description.isEmpty {
                Text(param.description)
                    .font(MacTypography.micro)
                    .foregroundStyle(.secondary)
            }
        }
    }
}

/// Declarative extensions (`.saierext`) and first-party on-demand components management sections.
struct ExtensionsAndComponentsSettingsSection: View {
    var registry: WorkspaceRegistry
    var model: StudioModel

    @State private var confirmUninstallPlugin: MacPluginView? = nil

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        Section(L10n.pick(isZh, "扩展插件 (.saierext)", "Extensions (.saierext)")) {
            HStack(spacing: MacSpacing.xs) {
                Button(L10n.pick(isZh, "安装扩展…", "Install…")) {
                    model.installPluginPanel()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)

                Button(L10n.pick(isZh, "重载", "Reload")) {
                    registry.reloadPluginsAll()
                }
                .controlSize(.small)

                Button(L10n.pick(isZh, "打开目录", "Open Folder")) {
                    model.revealPluginsDir()
                }
                .controlSize(.small)

                Spacer(minLength: 4)

                Button(L10n.pick(isZh, "导出模板…", "Starter…")) {
                    model.exportStarterPluginPanel()
                }
                .controlSize(.small)
            }

            if !snap.pluginErrors.isEmpty {
                VStack(alignment: .leading, spacing: 4) {
                    Text(L10n.pick(isZh, "扩展加载异常", "Extension Load Errors"))
                        .font(MacTypography.captionMedium)
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    ForEach(snap.pluginErrors) { err in
                        Text("\(err.path): \(err.message)")
                            .font(MacTypography.micro)
                            .foregroundStyle(.secondary)
                            .textSelection(.enabled)
                    }
                }
                .padding(.vertical, 2)
            }

            if snap.plugins.isEmpty {
                Text(L10n.pick(isZh, "暂无可用扩展", "No extensions registered"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
            } else {
                ForEach(snap.plugins) { plugin in
                    pluginCard(plugin: plugin, isZh: isZh)
                }
            }
        }
        .confirmationDialog(
            L10n.pick(isZh, "卸载扩展插件", "Uninstall Extension"),
            isPresented: Binding(
                get: { confirmUninstallPlugin != nil },
                set: { if !$0 { confirmUninstallPlugin = nil } }
            ),
            presenting: confirmUninstallPlugin
        ) { plugin in
            Button(L10n.pick(isZh, "卸载「\(plugin.name)」", "Uninstall \"\(plugin.name)\""), role: .destructive) {
                model.uninstallPlugin(plugin.id)
                registry.reloadPluginsAll()
                confirmUninstallPlugin = nil
            }
            Button(L10n.pick(isZh, "取消", "Cancel"), role: .cancel) {
                confirmUninstallPlugin = nil
            }
        } message: { plugin in
            Text(L10n.pick(
                isZh,
                "卸载后将移除扩展文件及其注册的主题皮肤，已有画布工程不受影响。",
                "Removes the extension package and its themes. Existing artwork projects remain unaffected."
            ))
        }

        Section(L10n.pick(isZh, "按需组件 (FFmpeg / Blender)", "On-Demand Components")) {
            HStack(spacing: MacSpacing.xs) {
                Button(L10n.pick(isZh, "刷新状态", "Refresh")) {
                    registry.refreshComponentsAll()
                }
                .controlSize(.small)

                Button(L10n.pick(isZh, "打开目录", "Open Folder")) {
                    model.revealComponentsDir()
                }
                .controlSize(.small)
            }

            ForEach(snap.components) { comp in
                componentRow(comp: comp, isZh: isZh)
            }
        }
    }

    @ViewBuilder
    private func pluginCard(plugin: MacPluginView, isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            HStack(alignment: .center, spacing: MacSpacing.sm) {
                VStack(alignment: .leading, spacing: 2) {
                    HStack(spacing: MacSpacing.xs) {
                        Text(plugin.name)
                            .font(MacTypography.controlStrong)
                        Text("v\(plugin.version)")
                            .font(MacTypography.monoCode)
                            .foregroundStyle(.secondary)
                        Text(plugin.isUserInstalled
                             ? L10n.pick(isZh, "已安装", "Installed")
                             : L10n.pick(isZh, "内置", "Built-in"))
                            .font(MacTypography.micro)
                            .padding(.horizontal, 5)
                            .padding(.vertical, 1)
                            .background(.quaternary.opacity(0.6), in: Capsule())
                    }
                    if !plugin.description.isEmpty {
                        Text(plugin.description)
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                    }
                    if let sha = plugin.sha256, !sha.isEmpty {
                        Text("SHA-256: \(String(sha.prefix(16)))…")
                            .font(MacTypography.monoCode)
                            .foregroundStyle(.tertiary)
                    }
                }
                Spacer(minLength: 8)
                if plugin.isUserInstalled {
                    Button {
                        confirmUninstallPlugin = plugin
                    } label: {
                        Image(systemName: "trash")
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "卸载扩展", "Uninstall Extension"))
                    .accessibilityLabel(L10n.pick(isZh, "卸载 \(plugin.name)", "Uninstall \(plugin.name)"))
                }
                Toggle(
                    plugin.name,
                    isOn: Binding(
                        get: { plugin.enabled },
                        set: { _ in registry.togglePluginEnabledAll(plugin.id) }
                    )
                )
                .labelsHidden()
                .toggleStyle(.switch)
                .accessibilityLabel(plugin.name)
            }

            if !plugin.capabilities.isEmpty {
                HStack(spacing: 4) {
                    ForEach(plugin.capabilities, id: \.self) { cap in
                        Text(capabilityLabel(cap, isZh: isZh))
                            .font(MacTypography.micro)
                            .foregroundStyle(.secondary)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 1)
                            .background(MacSurfaceRole.controlWellBackground, in: Capsule())
                    }
                }
            }

            if !plugin.actions.isEmpty {
                LazyVGrid(
                    columns: [GridItem(.adaptive(minimum: 150), spacing: MacSpacing.xs, alignment: .leading)],
                    alignment: .leading,
                    spacing: MacSpacing.xs
                ) {
                    ForEach(plugin.actions) { action in
                        Button(action.hasParameters ? "\(action.label)…" : action.label) {
                            model.triggerPluginAction(plugin: plugin, action: action)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .disabled(!plugin.enabled)
                        .help(action.description)
                    }
                }
                .padding(.top, 2)
            }
        }
        .padding(.vertical, 3)
    }

    @ViewBuilder
    private func componentRow(comp: MacComponentView, isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: MacSpacing.xs) {
                Text(comp.name)
                    .font(MacTypography.controlStrong)
                if let version = comp.version, !version.isEmpty {
                    Text("v\(version)")
                        .font(MacTypography.monoCode)
                        .foregroundStyle(.secondary)
                }
                Spacer()
                componentStateBadge(comp.state, isZh: isZh)
            }

            if !comp.description.isEmpty {
                Text(comp.description)
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
            }

            if let path = comp.resolvedPath, !path.isEmpty {
                Text(path)
                    .font(MacTypography.monoCode)
                    .foregroundStyle(.tertiary)
                    .lineLimit(1)
                    .truncationMode(.middle)
                    .textSelection(.enabled)
            }

            if let err = comp.error, !err.isEmpty {
                Text(err)
                    .font(MacTypography.caption)
                    .foregroundStyle(MacSurfaceRole.statusWarning)
                    .textSelection(.enabled)
            }

            let isInstalling = comp.state == "installing"
                || (comp.id == "blender" && model.snapshot.blenderBridge.installInProgress)
            if isInstalling {
                HStack(spacing: MacSpacing.sm) {
                    if let done = comp.progressBytes, let total = comp.totalBytes, total > 0 {
                        ProgressView(value: Double(done), total: Double(total))
                            .controlSize(.small)
                    } else {
                        ProgressView()
                            .controlSize(.small)
                    }
                    if comp.state == "installing" {
                        Button(L10n.pick(isZh, "取消", "Cancel")) {
                            model.cancelComponentJob()
                        }
                        .controlSize(.small)
                    }
                }
            } else {
                HStack(spacing: MacSpacing.xs) {
                    if comp.id == "blender" && (comp.state == "not_installed" || comp.state == "failed") {
                        Button(L10n.pick(isZh, "一键下载安装 LTS", "Install Blender LTS")) {
                            model.installBlenderOnDemand()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    }

                    Button(L10n.pick(isZh, "安装本地包…", "Install File…")) {
                        model.installComponentFromPathPanel(componentId: comp.id)
                    }
                    .controlSize(.small)

                    if comp.canRollback {
                        Button(L10n.pick(isZh, "回滚上版", "Rollback")) {
                            model.rollbackComponent(comp.id)
                        }
                        .controlSize(.small)
                    }

                    if comp.managed {
                        Button(L10n.pick(isZh, "卸载", "Uninstall"), role: .destructive) {
                            model.uninstallComponent(comp.id)
                        }
                        .controlSize(.small)
                    }
                }
            }
        }
        .padding(.vertical, 3)
    }

    @ViewBuilder
    private func componentStateBadge(_ state: String, isZh: Bool) -> some View {
        let (label, color): (String, Color) = switch state {
        case "installed":
            (L10n.pick(isZh, "已托管安装", "Managed"), MacSurfaceRole.statusPositive)
        case "system_available":
            (L10n.pick(isZh, "已检测系统版", "System"), .blue)
        case "installing":
            (L10n.pick(isZh, "安装中…", "Installing…"), .orange)
        case "failed":
            (L10n.pick(isZh, "失败", "Failed"), MacSurfaceRole.statusWarning)
        default:
            (L10n.pick(isZh, "未安装", "Not Installed"), .secondary)
        }
        Text(label)
            .font(MacTypography.micro)
            .foregroundStyle(color)
            .padding(.horizontal, 6)
            .padding(.vertical, 2)
            .background(color.opacity(0.14), in: Capsule())
    }

    private func capabilityLabel(_ cap: String, isZh: Bool) -> String {
        switch cap {
        case "raster_filter": return L10n.pick(isZh, "滤镜", "Filter")
        case "brush_pack": return L10n.pick(isZh, "笔刷", "Brush")
        case "theme_pack": return L10n.pick(isZh, "皮肤", "Theme")
        case "command_macro": return L10n.pick(isZh, "宏", "Macro")
        case "texture_pack": return L10n.pick(isZh, "纸纹", "Texture")
        default: return cap
        }
    }
}
