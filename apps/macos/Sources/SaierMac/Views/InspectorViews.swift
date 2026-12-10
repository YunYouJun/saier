import AppKit
import SwiftUI

struct InspectorContainerView: View {
    @Bindable var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        VStack(spacing: 0) {
            Picker("", selection: $model.inspectorTab) {
                ForEach(InspectorTab.allCases) { tab in
                    Text(tab.title(isZh: isZh)).tag(tab)
                }
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .padding(.horizontal, MacSpacing.md)
            .padding(.top, 10)
            .padding(.bottom, MacSpacing.sm)
            .accessibilityLabel(L10n.pick(isZh, "检查器标签", "Inspector Tabs"))

            Divider()

            ScrollView(.vertical, showsIndicators: true) {
                VStack(alignment: .leading, spacing: 14) {
                    switch model.inspectorTab {
                    case .brush:
                        BrushInspectorView(model: model)
                    case .color:
                        ColorInspectorView(model: model)
                    case .layers:
                        LayersInspectorView(model: model)
                    }
                }
                .padding(MacSpacing.md)
            }
        }
        .frame(minWidth: 256, idealWidth: 272, maxWidth: 320)
        .background(MacSurfaceRole.railBackground)
    }
}

// MARK: - Brush Inspector

private struct BrushInspectorView: View {
    var model: StudioModel

    private let columns = [
        GridItem(.flexible(), spacing: MacSpacing.xs),
        GridItem(.flexible(), spacing: MacSpacing.xs),
    ]

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let activeDesc = ToolDescriptor.byId(snap.tool)

        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Label(
                    activeDesc?.label(isZh: isZh) ?? snap.tool,
                    systemImage: activeDesc?.symbol ?? "paintbrush.pointed"
                )
                .font(MacTypography.panelTitle)
                Spacer()
                if let activeDesc {
                    let sc = model.shortcutLabel(for: activeDesc)
                    Text(sc)
                        .font(MacTypography.monoCode)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(.quaternary.opacity(0.6), in: RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous))
                        .accessibilityLabel(L10n.pick(isZh, "快捷键 \(sc)", "Shortcut \(sc)"))
                }
            }

            let honorsSelectionOp = ["select_rect", "select_ellipse", "select_lasso", "magic_wand"].contains(snap.tool)
            let isSelectionContext = honorsSelectionOp || snap.tool == "selection_pen" || snap.tool == "selection_eraser" || snap.hasSelection
            if isSelectionContext {
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    Text(L10n.pick(isZh, "选区操作", "Selection"))
                        .font(MacTypography.sectionHeader)
                        .foregroundStyle(.secondary)

                    if honorsSelectionOp {
                        Picker(
                            "",
                            selection: Binding(
                                get: { snap.resolvedSelectionOp },
                                set: { model.setSelectionOp($0) }
                            )
                        ) {
                            Text(L10n.pick(isZh, "替换", "Replace")).tag("replace")
                            Text(L10n.pick(isZh, "加选", "Add")).tag("add")
                            Text(L10n.pick(isZh, "减选", "Subtract")).tag("subtract")
                        }
                        .pickerStyle(.segmented)
                        .labelsHidden()
                        .controlSize(.small)
                    }

                    HStack(spacing: MacSpacing.xs) {
                        Button(L10n.pick(isZh, "全选", "All")) { model.selectAll() }
                        Button(L10n.pick(isZh, "反选", "Invert")) { model.invertSelection() }
                            .disabled(!snap.hasSelection)
                        Button(L10n.pick(isZh, "取消", "Clear")) { model.deselect() }
                            .disabled(!snap.hasSelection)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    if snap.hasSelection {
                        HStack(spacing: MacSpacing.xs) {
                            Button(L10n.pick(isZh, "剪切", "Cut")) { model.cutSelection() }
                            Button(L10n.pick(isZh, "复制", "Copy")) { model.copySelection() }
                            Button(L10n.pick(isZh, "粘贴", "Paste")) { model.pasteClipboard() }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        HStack(spacing: MacSpacing.xs) {
                            Button(L10n.pick(isZh, "填充", "Fill")) { model.fillSelection() }
                            Button(L10n.pick(isZh, "描边", "Stroke")) { model.strokeSelection() }
                            Button(L10n.pick(isZh, "变换", "Transform")) {
                                model.beginFreeTransform()
                            }
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }

                    let selectionHint: String? = switch snap.tool {
                    case "select_rect", "select_ellipse":
                        L10n.pick(isZh, "拖拽：⇧ 加选/等比 · ⌥ 减选/中心 · 空格 平移选框 · Esc 取消", "Drag: ⇧ Add/1:1 · ⌥ Subtract/Center · Space Move · Esc Cancel")
                    case "select_lasso":
                        L10n.pick(isZh, "拖拽：⇧ 加选 · ⌥ 减选 · Esc 取消", "Drag: ⇧ Add · ⌥ Subtract · Esc Cancel")
                    case "magic_wand":
                        L10n.pick(isZh, "点击：⇧ 加选 · ⌥ 减选", "Click: ⇧ Add · ⌥ Subtract")
                    case "selection_pen":
                        L10n.pick(isZh, "直接涂抹增加选区区域", "Paint directly to add to the selection")
                    case "selection_eraser":
                        L10n.pick(isZh, "直接涂抹擦除选区区域", "Paint directly to erase from the selection")
                    default:
                        nil
                    }
                    if let selectionHint {
                        Text(selectionHint)
                            .font(.system(size: 10))
                            .foregroundStyle(.secondary)
                            .fixedSize(horizontal: false, vertical: true)
                    }
                }

                Divider()
            }

            LazyVGrid(columns: columns, spacing: MacSpacing.xs) {
                ForEach(ToolDescriptor.brushFamilyTools) { tool in
                    let active = snap.tool == tool.id
                    let sc = model.shortcutLabel(for: tool)
                    Button {
                        model.selectTool(tool.id)
                    } label: {
                        HStack(spacing: MacSpacing.xs) {
                            Image(systemName: tool.symbol)
                                .font(.system(size: 12))
                                .foregroundStyle(active ? Color.accentColor : .secondary)
                            Text(tool.label(isZh: isZh))
                                .font(active ? MacTypography.captionMedium : MacTypography.caption)
                                .lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .padding(.horizontal, MacSpacing.sm)
                        .padding(.vertical, MacSpacing.xs)
                        .background(
                            RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                                .fill(active ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.045))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                                .strokeBorder(active ? Color.accentColor.opacity(0.35) : .clear, lineWidth: 0.75)
                        )
                    }
                    .buttonStyle(.plain)
                    .help("\(tool.label(isZh: isZh)) (\(sc))")
                    .accessibilityLabel(tool.label(isZh: isZh))
                    .accessibilityHint(L10n.pick(isZh, "快捷键 \(sc)", "Shortcut \(sc)"))
                    .accessibilityAddTraits(active ? [.isSelected] : [])
                }
            }

            Divider()

            VStack(alignment: .leading, spacing: 10) {
                Text(L10n.pick(isZh, "笔触参数", "Stroke Parameters"))
                    .font(MacTypography.sectionHeader)
                    .foregroundStyle(.secondary)

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "尺寸", "Size"),
                    value: Double(snap.brushRadius * 2.0),
                    range: 1...512,
                    unit: " px",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setBrushRadius(Float(next * 0.5))
                }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "不透明度", "Opacity"),
                    value: Double(snap.brushOpacity * 100.0),
                    range: 1...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setBrushOpacity(Float(next / 100.0))
                }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "边缘硬度", "Hardness"),
                    value: Double(snap.brushHardness * 100.0),
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setBrushHardness(Float(next / 100.0))
                }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "最小直径", "Min Size"),
                    value: Double(snap.brushMinSize * 100.0),
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setBrushMinSize(Float(next / 100.0))
                }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "最小浓度", "Min Density"),
                    value: Double(snap.brushMinDensity * 100.0),
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setBrushMinDensity(Float(next / 100.0))
                }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "手抖修正", "Stabilizer"),
                    value: Double(snap.stabilizerLevel),
                    range: 0...22,
                    unit: "",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setStabilizerLevel(UInt8(next.rounded()))
                }
            }

            Divider()

            VStack(alignment: .leading, spacing: MacSpacing.sm) {
                Text(L10n.pick(isZh, "数位笔压感", "Stylus Pressure"))
                    .font(MacTypography.sectionHeader)
                    .foregroundStyle(.secondary)

                Toggle(
                    L10n.pick(isZh, "压感控制粗细", "Pressure controls size"),
                    isOn: Binding(
                        get: { snap.pressureAffectsSize },
                        set: { model.setPressureAffectsSize($0) }
                    )
                )
                .toggleStyle(.switch)
                .controlSize(.small)
                .font(MacTypography.controlCompact)

                Toggle(
                    L10n.pick(isZh, "压感控制透明度", "Pressure controls opacity"),
                    isOn: Binding(
                        get: { snap.pressureAffectsOpacity },
                        set: { model.setPressureAffectsOpacity($0) }
                    )
                )
                .toggleStyle(.switch)
                .controlSize(.small)
                .font(MacTypography.controlCompact)
            }

            Divider()

            DisclosureGroup(L10n.pick(isZh, "绘画辅助", "Drawing Guides")) {
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    Picker(
                        L10n.pick(isZh, "对称", "Symmetry"),
                        selection: Binding(
                            get: { snap.symmetryMode },
                            set: { model.setSymmetryMode($0) }
                        )
                    ) {
                        Text(L10n.pick(isZh, "关闭", "Off")).tag("none")
                        Text(L10n.pick(isZh, "垂直镜像", "Vertical")).tag("vertical")
                        Text(L10n.pick(isZh, "水平镜像", "Horizontal")).tag("horizontal")
                        Text(L10n.pick(isZh, "四象限", "Quad")).tag("quad")
                        Text(L10n.pick(isZh, "放射万花筒", "Radial")).tag("radial")
                    }
                    .controlSize(.small)

                    if snap.symmetryMode == "radial" {
                        Stepper(
                            "\(L10n.pick(isZh, "放射瓣数", "Radial")): \(snap.symmetryRadialCount)",
                            value: Binding(
                                get: { Int(snap.symmetryRadialCount) },
                                set: { model.setSymmetryRadialCount(UInt8(max(2, min(16, $0)))) }
                            ),
                            in: 2...16
                        )
                        .font(MacTypography.caption)
                        .controlSize(.small)
                    }

                    Picker(
                        L10n.pick(isZh, "尺规", "Ruler"),
                        selection: Binding(
                            get: { snap.rulerMode },
                            set: { model.setRulerMode($0) }
                        )
                    ) {
                        Text(L10n.pick(isZh, "无", "None")).tag("none")
                        Text(L10n.pick(isZh, "直线", "Straight")).tag("straight")
                        Text(L10n.pick(isZh, "椭圆", "Ellipse")).tag("ellipse")
                        Text(L10n.pick(isZh, "透视吸附", "Perspective")).tag("perspective")
                    }
                    .controlSize(.small)
                }
                .padding(.top, MacSpacing.xs)
            }
            .font(MacTypography.sectionHeader)

            DisclosureGroup(L10n.pick(isZh, "高级笔刷与水彩", "Brush Dynamics & Wet")) {
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    Picker(
                        L10n.pick(isZh, "笔尖形状", "Tip"),
                        selection: Binding(
                            get: { snap.activeTipId },
                            set: { model.selectBuiltinBrushTip($0) }
                        )
                    ) {
                        Text(L10n.pick(isZh, "圆头", "Round")).tag("round-hard")
                        Text(L10n.pick(isZh, "鬃毛", "Bristle")).tag("bristle")
                        Text(L10n.pick(isZh, "扁平鬃毛", "Flat Bristle")).tag("flat_bristle")
                    }
                    .controlSize(.small)

                    Picker(
                        L10n.pick(isZh, "纸张纹理", "Texture"),
                        selection: Binding(
                            get: { snap.brushTexture },
                            set: { model.setBrushTexture($0) }
                        )
                    ) {
                        Text(L10n.pick(isZh, "无纹理", "None")).tag("none")
                        Text(L10n.pick(isZh, "素描纸纹", "Paper Grain")).tag("paper_grain")
                        Text(L10n.pick(isZh, "冷压水彩纸", "Cold Press")).tag("watercolor_cold_press")
                        Text(L10n.pick(isZh, "油画布纹", "Canvas Weave")).tag("canvas_weave")
                        Text(L10n.pick(isZh, "木炭粗粒", "Charcoal")).tag("charcoal_grain")
                    }
                    .controlSize(.small)

                    if snap.brushTexture != "none" {
                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "纹理强度", "Texture Depth"),
                            value: Double(snap.brushTextureStrength * 100.0),
                            range: 0...100,
                            unit: "%",
                            isZh: isZh
                        ) { model.setBrushTextureStrength(Float($0 / 100.0)) }
                    }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "笔尖圆度", "Roundness"),
                        value: Double(snap.brushRoundness * 100.0),
                        range: 10...100,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushRoundness(Float($0 / 100.0)) }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "散布", "Scatter"),
                        value: Double(snap.brushScatter * 100.0),
                        range: 0...100,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushScatter(Float($0 / 100.0)) }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "大小抖动", "Size Jitter"),
                        value: Double(snap.brushSizeJitter * 100.0),
                        range: 0...100,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushSizeJitter(Float($0 / 100.0)) }

                    Toggle(
                        L10n.pick(isZh, "笔尖跟随运笔方向", "Follow stroke angle"),
                        isOn: Binding(
                            get: { snap.brushAngleFollow },
                            set: { model.setBrushAngleFollow($0) }
                        )
                    )
                    .toggleStyle(.switch)
                    .controlSize(.small)
                    .font(MacTypography.caption)

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "倾斜铺宽", "Tilt Size"),
                        value: Double(snap.brushTiltSize * 100.0),
                        range: 0...200,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushTiltSize(Float($0 / 100.0)) }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "侧锋扁率", "Tilt Flatten"),
                        value: Double(snap.brushTiltRoundness * 100.0),
                        range: 0...100,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushTiltRoundness(Float($0 / 100.0)) }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "方位角跟随", "Tilt Azimuth"),
                        value: Double(snap.brushTiltAngleFollow * 100.0),
                        range: 0...100,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushTiltAngleFollow(Float($0 / 100.0)) }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "倾斜散布", "Tilt Scatter"),
                        value: Double(snap.brushTiltScatter * 100.0),
                        range: 0...200,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushTiltScatter(Float($0 / 100.0)) }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "倾斜纸纹浓度", "Tilt Texture"),
                        value: Double(snap.brushTiltTextureDensity * 100.0),
                        range: 0...100,
                        unit: "%",
                        isZh: isZh
                    ) { model.setBrushTiltTextureDensity(Float($0 / 100.0)) }

                    if ["pen", "pencil", "marker", "watercolor", "airbrush", "smudge"].contains(snap.tool) {
                        Divider()
                        if snap.tool != "smudge" {
                            ScrubbableSliderRow(
                                title: L10n.pick(isZh, "混色", "Blending"),
                                value: Double(snap.brushBlending * 100.0),
                                range: 0...100,
                                unit: "%",
                                isZh: isZh
                            ) { model.setBrushBlending(Float($0 / 100.0)) }
                        }
                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "水分稀释", "Dilution"),
                            value: Double(snap.watercolorDilution * 100.0),
                            range: 0...100,
                            unit: "%",
                            isZh: isZh
                        ) { model.setWatercolorDilution(Float($0 / 100.0)) }

                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "颜料延展", "Persistence"),
                            value: Double(snap.watercolorPersistence * 100.0),
                            range: 0...100,
                            unit: "%",
                            isZh: isZh
                        ) { model.setWatercolorPersistence(Float($0 / 100.0)) }

                        if snap.tool == "watercolor" {
                            ScrubbableSliderRow(
                                title: L10n.pick(isZh, "湿边沉淀", "Wet Edge"),
                                value: Double(snap.watercolorWetEdge * 100.0),
                                range: 0...100,
                                unit: "%",
                                isZh: isZh
                            ) { model.setWatercolorWetEdge(Float($0 / 100.0)) }
                        }

                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "光学颜料混色 (KM)", "Optical Pigment Mix (KM)"),
                            value: Double(snap.brushPigmentMix * 100.0),
                            range: 0...100,
                            unit: "%",
                            isZh: isZh
                        ) { model.setBrushPigmentMix(Float($0 / 100.0)) }

                        if snap.brushPigmentMix > 0.0001 {
                            ScrubbableSliderRow(
                                title: L10n.pick(isZh, "光学亮度保持", "Pigment Luminance"),
                                value: Double(snap.brushPigmentLuminancePreserve * 100.0),
                                range: 0...100,
                                unit: "%",
                                isZh: isZh
                            ) { model.setBrushPigmentLuminancePreserve(Float($0 / 100.0)) }
                        }

                        Toggle(
                            L10n.pick(isZh, "保持不透明度", "Keep Opacity"),
                            isOn: Binding(
                                get: { snap.brushKeepOpacity },
                                set: { model.setBrushKeepOpacity($0) }
                            )
                        )
                        .toggleStyle(.switch)
                        .controlSize(.small)
                        .font(MacTypography.caption)

                        Toggle(
                            L10n.pick(isZh, "混色采样所有可见图层", "Sample all visible layers"),
                            isOn: Binding(
                                get: { snap.smudgeSampleAllLayers },
                                set: { model.setSmudgeSampleAllLayers($0) }
                            )
                        )
                        .toggleStyle(.switch)
                        .controlSize(.small)
                        .font(MacTypography.caption)
                    }
                }
                .padding(.top, MacSpacing.xs)
            }
            .font(MacTypography.sectionHeader)

            DisclosureGroup(L10n.pick(isZh, "自定义笔刷预设", "Brush Presets")) {
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    HStack(spacing: MacSpacing.xs) {
                        Button {
                            model.saveCustomBrushPreset()
                        } label: {
                            Label(L10n.pick(isZh, "存为预设", "Save Preset"), systemImage: "plus")
                                .font(MacTypography.caption)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "导入", "Import")) {
                            model.importBrushPackage()
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "导出", "Export")) {
                            model.exportBrushPackage()
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }

                    if snap.customPresets.isEmpty {
                        Text(L10n.pick(isZh, "暂无自定义预设，调整好笔刷参数后可点击保存。", "No custom presets yet."))
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                    } else {
                        ForEach(snap.customPresets) { preset in
                            let isCurrent = snap.activeCustomPresetId == preset.id
                            HStack(spacing: MacSpacing.xs) {
                                Button {
                                    model.selectCustomBrushPreset(preset.id)
                                } label: {
                                    HStack {
                                        Text(preset.name)
                                            .font(isCurrent ? MacTypography.captionMedium : MacTypography.caption)
                                            .lineLimit(1)
                                        Spacer()
                                        Text("\(Int((preset.radius * 2).rounded()))px")
                                            .font(MacTypography.monoValue)
                                            .foregroundStyle(.secondary)
                                    }
                                    .padding(.horizontal, MacSpacing.sm)
                                    .padding(.vertical, 5)
                                    .background(
                                        RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                                            .fill(isCurrent ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.04))
                                    )
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(preset.name)
                                .accessibilityValue("\(Int((preset.radius * 2).rounded()))px")
                                .accessibilityAddTraits(isCurrent ? [.isSelected] : [])

                                Button(role: .destructive) {
                                    model.deleteCustomBrushPreset(preset.id)
                                } label: {
                                    Image(systemName: "trash")
                                        .font(.system(size: 10.5))
                                        .foregroundStyle(.secondary)
                                }
                                .buttonStyle(.borderless)
                                .accessibilityLabel(L10n.pick(isZh, "删除预设 \(preset.name)", "Delete preset \(preset.name)"))
                            }
                        }
                    }
                }
                .padding(.top, MacSpacing.xs)
            }
            .font(MacTypography.sectionHeader)
        }
    }
}

// MARK: - Color Inspector

private struct ColorInspectorView: View {
    var model: StudioModel

    @State private var hue: Double = 0.62
    @State private var sat: Double = 0.6
    @State private var bri: Double = 0.35
    @State private var copiedHexFeedback = false

    private var currentHex: String {
        let c = model.snapshot.color
        guard c.count >= 3 else { return "#000000" }
        let r = Int((max(0, min(1, c[0])) * 255).rounded())
        let g = Int((max(0, min(1, c[1])) * 255).rounded())
        let b = Int((max(0, min(1, c[2])) * 255).rounded())
        return String(format: "#%02X%02X%02X", r, g, b)
    }

    private func syncHSBFromModel() {
        let c = model.snapshot.color
        guard c.count >= 3 else { return }
        let ns = NSColor(srgbRed: CGFloat(c[0]), green: CGFloat(c[1]), blue: CGFloat(c[2]), alpha: 1.0)
        var h: CGFloat = 0
        var s: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        ns.getHue(&h, saturation: &s, brightness: &b, alpha: &a)
        if s > 0.001 { hue = Double(h) }
        sat = Double(s)
        bri = Double(b)
    }

    private func pushHSB(h: Double, s: Double, b: Double) {
        hue = h
        sat = s
        bri = b
        let ns = NSColor(hue: CGFloat(h), saturation: CGFloat(s), brightness: CGFloat(b), alpha: 1.0)
        if let srgb = ns.usingColorSpace(.sRGB) {
            model.setColorRGBA([
                Float(srgb.redComponent),
                Float(srgb.greenComponent),
                Float(srgb.blueComponent),
                1.0,
            ])
        }
    }

    private func copyHexToClipboard() {
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(currentHex, forType: .string)
        copiedHexFeedback = true
        Task { @MainActor in
            try? await Task.sleep(for: .seconds(1.2))
            copiedHexFeedback = false
        }
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text(L10n.pick(isZh, "色彩轮", "Color Wheel"))
                    .font(MacTypography.panelTitle)
                Spacer()
                Button {
                    copyHexToClipboard()
                } label: {
                    HStack(spacing: 4) {
                        Text(copiedHexFeedback ? L10n.pick(isZh, "已复制", "Copied") : currentHex)
                            .font(MacTypography.monoCode)
                        Image(systemName: copiedHexFeedback ? "checkmark" : "doc.on.doc")
                            .font(.system(size: 9.5))
                    }
                    .foregroundStyle(copiedHexFeedback ? Color.accentColor : .secondary)
                    .padding(.horizontal, 6)
                    .padding(.vertical, 2)
                    .background(
                        MacSurfaceRole.controlWellBackground,
                        in: RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                    )
                }
                .buttonStyle(.plain)
                .help(L10n.pick(isZh, "点击复制十六进制色值", "Click to copy hex color"))
                .accessibilityLabel(L10n.pick(isZh, "复制色值 \(currentHex)", "Copy color \(currentHex)"))
            }

            HSBColorWheel(hue: hue, saturation: sat, brightness: bri, isZh: isZh, hex: currentHex) { nh, ns, nb in
                pushHSB(h: nh, s: ns, b: nb)
            }
            .frame(width: 210, height: 210)
            .frame(maxWidth: .infinity)

            HStack(spacing: 10) {
                ColorPicker(
                    L10n.pick(isZh, "系统拾色器", "System Picker"),
                    selection: Binding(
                        get: { model.primaryColor },
                        set: { model.setColor($0) }
                    ),
                    supportsOpacity: false
                )
                .font(MacTypography.controlCompact)

                Spacer()

                Button {
                    model.addCurrentColorSwatch()
                } label: {
                    Label(L10n.pick(isZh, "存色板", "Save"), systemImage: "plus")
                        .font(MacTypography.caption)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityLabel(L10n.pick(isZh, "保存当前颜色到常用色板", "Save current color to swatches"))
            }

            VStack(alignment: .leading, spacing: MacSpacing.sm) {
                ScrubbableSliderRow(
                    title: "H",
                    value: hue * 360.0,
                    range: 0...360,
                    unit: "°",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    pushHSB(h: next / 360.0, s: sat, b: bri)
                }

                ScrubbableSliderRow(
                    title: "S",
                    value: sat * 100.0,
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    pushHSB(h: hue, s: next / 100.0, b: bri)
                }

                ScrubbableSliderRow(
                    title: "B",
                    value: bri * 100.0,
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    pushHSB(h: hue, s: sat, b: next / 100.0)
                }
            }

            if !snap.recentColors.isEmpty {
                Divider()
                SwatchGridSection(
                    title: L10n.pick(isZh, "最近使用", "Recent Colors"),
                    colors: snap.recentColors,
                    isZh: isZh
                ) { rgba in
                    model.setColorRGBA(rgba)
                }
            }

            if !snap.userSwatches.isEmpty {
                SwatchGridSection(
                    title: L10n.pick(isZh, "常用色板", "Swatches"),
                    colors: snap.userSwatches,
                    isZh: isZh
                ) { rgba in
                    model.setColorRGBA(rgba)
                }
            }

            Divider()

            ColorScratchpadSection(model: model)
        }
        .onAppear { syncHSBFromModel() }
        .onChange(of: snap.color) { _, _ in syncHSBFromModel() }
    }
}

private struct ScratchStroke: Identifiable {
    let id = UUID()
    var points: [CGPoint]
    let color: Color
    let width: CGFloat
}

private struct ColorScratchpadSection: View {
    var model: StudioModel
    @State private var strokes: [ScratchStroke] = []
    @State private var currentStroke: ScratchStroke? = nil

    var body: some View {
        let isZh = model.isZh
        DisclosureGroup(L10n.pick(isZh, "混色草稿纸", "Color Scratchpad")) {
            VStack(spacing: MacSpacing.xs) {
                HStack {
                    Text(L10n.pick(isZh, "随手试笔与调色", "Quick test pad"))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Button(L10n.pick(isZh, "清空", "Clear")) {
                        strokes.removeAll()
                        currentStroke = nil
                    }
                    .buttonStyle(.borderless)
                    .font(MacTypography.caption)
                    .accessibilityLabel(L10n.pick(isZh, "清空混色草稿纸", "Clear Color Scratchpad"))
                }

                ZStack {
                    RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                        .fill(MacSurfaceRole.textWellBackground)

                    Canvas { context, _ in
                        for s in strokes {
                            drawStroke(s, into: &context)
                        }
                        if let cur = currentStroke {
                            drawStroke(cur, into: &context)
                        }
                    }
                }
                .frame(height: 96)
                .clipShape(RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                        .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
                )
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { val in
                            let pt = val.location
                            if currentStroke == nil {
                                currentStroke = ScratchStroke(
                                    points: [pt],
                                    color: model.primaryColor.opacity(Double(model.snapshot.brushOpacity)),
                                    width: CGFloat(max(2.0, min(18.0, model.snapshot.brushRadius * 0.6)))
                                )
                            } else {
                                currentStroke?.points.append(pt)
                            }
                        }
                        .onEnded { _ in
                            if let cur = currentStroke {
                                strokes.append(cur)
                                currentStroke = nil
                            }
                        }
                )
                .accessibilityLabel(L10n.pick(isZh, "混色试笔草稿纸", "Color Mixing Scratchpad"))
            }
            .padding(.top, MacSpacing.xs)
        }
        .font(MacTypography.sectionHeader)
    }

    private func drawStroke(_ stroke: ScratchStroke, into context: inout GraphicsContext) {
        guard let first = stroke.points.first else { return }
        var path = Path()
        path.move(to: first)
        for p in stroke.points.dropFirst() {
            path.addLine(to: p)
        }
        context.stroke(
            path,
            with: .color(stroke.color),
            style: StrokeStyle(lineWidth: stroke.width, lineCap: .round, lineJoin: .round)
        )
    }
}

private struct HSBColorWheel: View {
    let hue: Double
    let saturation: Double
    let brightness: Double
    let isZh: Bool
    let hex: String
    let onChange: (Double, Double, Double) -> Void

    @State private var draggingRing = false
    @State private var draggingSquare = false

    var body: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height)
            let center = CGPoint(x: side * 0.5, y: side * 0.5)
            let outerR = side * 0.48
            let innerR = side * 0.35
            let ringMidR = (outerR + innerR) * 0.5
            let ringThickness = outerR - innerR
            let squareSide = floor(innerR * sqrt(2.0) * 0.86)
            let squareRect = CGRect(
                x: center.x - squareSide * 0.5,
                y: center.y - squareSide * 0.5,
                width: squareSide,
                height: squareSide
            )

            ZStack {
                Circle()
                    .strokeBorder(
                        AngularGradient(
                            gradient: Gradient(colors: stride(from: 0.0, through: 1.0, by: 0.1).map {
                                Color(hue: $0, saturation: 1, brightness: 1)
                            }),
                            center: .center
                        ),
                        lineWidth: ringThickness
                    )
                    .frame(width: outerR * 2.0, height: outerR * 2.0)

                ZStack {
                    Color(hue: hue, saturation: 1, brightness: 1)
                    LinearGradient(
                        colors: [.white, .clear],
                        startPoint: .leading,
                        endPoint: .trailing
                    )
                    LinearGradient(
                        colors: [.clear, .black],
                        startPoint: .top,
                        endPoint: .bottom
                    )
                }
                .frame(width: squareSide, height: squareSide)
                .clipShape(RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous))
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                        .strokeBorder(.primary.opacity(0.14), lineWidth: 0.5)
                )

                let angle = hue * 2.0 * .pi - (.pi * 0.5)
                Circle()
                    .strokeBorder(.white, lineWidth: 2)
                    .background(Circle().fill(Color(hue: hue, saturation: 1, brightness: 1)))
                    .shadow(color: .black.opacity(0.35), radius: 2, y: 1)
                    .frame(width: 12, height: 12)
                    .position(
                        x: center.x + cos(angle) * ringMidR,
                        y: center.y + sin(angle) * ringMidR
                    )

                Circle()
                    .strokeBorder(.white, lineWidth: 2)
                    .background(Circle().fill(Color(hue: hue, saturation: saturation, brightness: brightness)))
                    .shadow(color: .black.opacity(0.4), radius: 2, y: 1)
                    .frame(width: 12, height: 12)
                    .position(
                        x: squareRect.minX + saturation * squareRect.width,
                        y: squareRect.minY + (1.0 - brightness) * squareRect.height
                    )
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        let pt = value.location
                        let dx = pt.x - center.x
                        let dy = pt.y - center.y
                        let dist = hypot(dx, dy)

                        if !draggingRing && !draggingSquare {
                            if dist >= innerR * 0.92 {
                                draggingRing = true
                            } else {
                                draggingSquare = true
                            }
                        }

                        if draggingRing {
                            var a = atan2(dy, dx) + (.pi * 0.5)
                            if a < 0 { a += 2.0 * .pi }
                            let nextH = (a / (2.0 * .pi)).truncatingRemainder(dividingBy: 1.0)
                            onChange(nextH, saturation, brightness)
                        } else if draggingSquare {
                            let ns = min(1.0, max(0.0, (pt.x - squareRect.minX) / max(1.0, squareRect.width)))
                            let nb = min(1.0, max(0.0, 1.0 - (pt.y - squareRect.minY) / max(1.0, squareRect.height)))
                            onChange(hue, ns, nb)
                        }
                    }
                    .onEnded { _ in
                        draggingRing = false
                        draggingSquare = false
                    }
            )
            .accessibilityElement()
            .accessibilityLabel(L10n.pick(isZh, "HSB 色彩轮", "HSB Color Wheel"))
            .accessibilityValue(
                L10n.pick(
                    isZh,
                    "\(hex)，色相 \(Int((hue * 360).rounded()))°，饱和度 \(Int((saturation * 100).rounded()))%，明度 \(Int((brightness * 100).rounded()))%",
                    "\(hex), Hue \(Int((hue * 360).rounded()))°, Saturation \(Int((saturation * 100).rounded()))%, Brightness \(Int((brightness * 100).rounded()))%"
                )
            )
            .accessibilityHint(L10n.pick(isZh, "上下调整明度，或使用下方 HSB 滑块精确控制", "Adjusts brightness, or use the H, S, B sliders below"))
            .accessibilityAdjustableAction { direction in
                switch direction {
                case .increment:
                    onChange(hue, saturation, min(1.0, brightness + 0.05))
                case .decrement:
                    onChange(hue, saturation, max(0.0, brightness - 0.05))
                @unknown default:
                    break
                }
            }
        }
    }
}

private struct SwatchGridSection: View {
    let title: String
    let colors: [[Float]]
    let isZh: Bool
    let onSelect: ([Float]) -> Void

    private func hexLabel(_ rgba: [Float]) -> String {
        guard rgba.count >= 3 else { return "#000000" }
        let r = Int((max(0, min(1, rgba[0])) * 255).rounded())
        let g = Int((max(0, min(1, rgba[1])) * 255).rounded())
        let b = Int((max(0, min(1, rgba[2])) * 255).rounded())
        return String(format: "#%02X%02X%02X", r, g, b)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            Text(title)
                .font(MacTypography.sectionHeader)
                .foregroundStyle(.secondary)

            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: MacSpacing.xs), count: 7), spacing: MacSpacing.xs) {
                ForEach(Array(colors.prefix(14).enumerated()), id: \.offset) { _, rgba in
                    let col = rgba.count >= 3
                        ? Color(.sRGB, red: Double(rgba[0]), green: Double(rgba[1]), blue: Double(rgba[2]), opacity: 1.0)
                        : Color.black
                    let hex = hexLabel(rgba)
                    Button {
                        onSelect(rgba)
                    } label: {
                        Circle()
                            .fill(col)
                            .frame(width: 20, height: 20)
                            .overlay(
                                Circle()
                                    .strokeBorder(.primary.opacity(0.18), lineWidth: 0.5)
                            )
                    }
                    .buttonStyle(.plain)
                    .help(hex)
                    .accessibilityLabel(L10n.pick(isZh, "颜色 \(hex)", "Color \(hex)"))
                }
            }
        }
    }
}

// MARK: - Layers Inspector

private struct LayersInspectorView: View {
    var model: StudioModel
    @State private var navigatorExpanded = true
    @State private var renamingLayerId: UInt64? = nil
    @State private var renameText: String = ""
    @State private var dropTargetId: UInt64? = nil
    @State private var dropPlaceAbove: Bool = true
    @State private var draftRulerAngle: (UInt64, Float)? = nil
    @State private var isEditingRulerAngle = false
    @State private var draftRulerGridDensity: (UInt64, UInt8)? = nil
    @State private var isEditingRulerGrid = false
    @FocusState private var layerStackFocused: Bool

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let activeLayer = snap.layers.first(where: { $0.isActive })

        VStack(alignment: .leading, spacing: MacSpacing.md) {
            // Navigator preview
            DisclosureGroup(isExpanded: $navigatorExpanded) {
                VStack(spacing: MacSpacing.sm) {
                    ZStack {
                        CheckerboardBackground(cellSize: 6)
                            .clipShape(RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
                        if let nav = model.navigatorImage {
                            Image(decorative: nav, scale: 1.0)
                                .resizable()
                                .aspectRatio(contentMode: .fit)
                                .clipShape(RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous))
                                .padding(MacSpacing.xs)
                        }
                    }
                    .frame(height: 112)
                    .overlay(
                        RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                            .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
                    )
                    .accessibilityLabel(L10n.pick(isZh, "画布导航缩略图", "Canvas Navigator Preview"))

                    HStack(spacing: MacSpacing.xs) {
                        Button {
                            model.zoomBy(0.8)
                        } label: {
                            Image(systemName: "minus.magnifyingglass")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(L10n.pick(isZh, "缩小", "Zoom Out"))

                        NavigatorZoomReadout(viewportHud: model.viewportHud)

                        Button {
                            model.zoomBy(1.25)
                        } label: {
                            Image(systemName: "plus.magnifyingglass")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(.borderless)
                        .accessibilityLabel(L10n.pick(isZh, "放大", "Zoom In"))

                        Spacer()

                        Button {
                            model.toggleFlipHorizontal()
                        } label: {
                            Image(systemName: "arrow.left.and.right.righttriangle.left.righttriangle.right")
                                .font(.system(size: 11))
                                .foregroundStyle(snap.flipH ? Color.accentColor : .secondary)
                        }
                        .buttonStyle(.borderless)
                        .help(L10n.pick(isZh, "水平镜像 (H)", "Flip Horizontal (H)"))
                        .accessibilityLabel(L10n.pick(isZh, "水平镜像预览", "Flip View Horizontal"))

                        Button {
                            model.resetView()
                        } label: {
                            Image(systemName: "arrow.up.left.and.arrow.down.right")
                                .font(.system(size: 11))
                        }
                        .buttonStyle(.borderless)
                        .help(L10n.pick(isZh, "适应屏幕", "Fit View"))
                        .accessibilityLabel(L10n.pick(isZh, "适应屏幕居中", "Fit to Window"))
                    }
                }
                .padding(.top, MacSpacing.xs)
            } label: {
                HStack {
                    Text(L10n.pick(isZh, "导航器", "Navigator"))
                        .font(MacTypography.sectionHeader)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Text("\(snap.canvasWidth)×\(snap.canvasHeight)")
                        .font(MacTypography.monoValue)
                        .foregroundStyle(.tertiary)
                }
            }

            Divider()

            // Layer Creation Bar
            HStack(spacing: MacSpacing.xs) {
                Text(L10n.pick(isZh, "图层", "Layers"))
                    .font(MacTypography.panelTitle)
                Spacer()

                Button {
                    model.addRasterLayer()
                } label: {
                    Label(L10n.pick(isZh, "栅格", "Raster"), systemImage: "plus")
                        .font(MacTypography.caption)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .accessibilityLabel(L10n.pick(isZh, "新建栅格图层", "New Raster Layer"))

                Button {
                    model.addVectorLayer()
                } label: {
                    Image(systemName: "scribble.variable")
                        .font(.system(size: 11))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help(L10n.pick(isZh, "新建矢量图层", "New Vector Layer"))
                .accessibilityLabel(L10n.pick(isZh, "新建矢量图层", "New Vector Layer"))

                Button {
                    model.addTextLayer()
                } label: {
                    Image(systemName: "textformat")
                        .font(.system(size: 11))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help(L10n.pick(isZh, "新建文字图层", "New Text Layer"))
                .accessibilityLabel(L10n.pick(isZh, "新建文字图层", "New Text Layer"))

                Button {
                    model.addRulerLayer(kind: "perspective_2p")
                } label: {
                    Image(systemName: "ruler")
                        .font(.system(size: 11))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help(L10n.pick(isZh, "新建透视尺规图层", "New Ruler Layer"))
                .accessibilityLabel(L10n.pick(isZh, "新建透视尺规图层", "New Ruler Layer"))

                Button {
                    model.addGroupLayer()
                } label: {
                    Image(systemName: "folder.badge.plus")
                        .font(.system(size: 11))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .help(L10n.pick(isZh, "新建图层组", "New Group"))
                .accessibilityLabel(L10n.pick(isZh, "新建图层组", "New Layer Group"))
            }

            // Active Layer Properties
            if let layer = activeLayer {
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    HStack(spacing: MacSpacing.sm) {
                        Text(L10n.pick(isZh, "混合", "Blend"))
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)

                        Picker(
                            "",
                            selection: Binding(
                                get: { layer.blendMode },
                                set: { model.setLayerBlendMode(layer.id, mode: $0) }
                            )
                        ) {
                            ForEach(BlendModeOption.all) { mode in
                                Text(mode.label(isZh: isZh)).tag(mode.id)
                            }
                        }
                        .labelsHidden()
                        .controlSize(.small)
                        .accessibilityLabel(L10n.pick(isZh, "图层混合模式", "Layer Blend Mode"))
                    }

                    ScrubbableSliderRow(
                        title: L10n.pick(isZh, "图层不透明度", "Layer Opacity"),
                        value: Double(layer.opacity * 100.0),
                        range: 0...100,
                        unit: "%",
                        decimals: 0,
                        isZh: isZh
                    ) { next in
                        model.setLayerOpacity(layer.id, opacity: Float(next / 100.0))
                    }

                    HStack(spacing: MacSpacing.sm) {
                        Toggle(
                            L10n.pick(isZh, "保护透明", "Alpha Lock"),
                            isOn: Binding(
                                get: { layer.lockAlpha },
                                set: { model.setLayerLockAlpha(layer.id, locked: $0) }
                            )
                        )
                        .toggleStyle(.checkbox)
                        .controlSize(.small)
                        .font(MacTypography.caption)

                        Toggle(
                            L10n.pick(isZh, "剪贴蒙版", "Clip"),
                            isOn: Binding(
                                get: { layer.clippingMask },
                                set: { model.setLayerClipping(layer.id, clipping: $0) }
                            )
                        )
                        .toggleStyle(.checkbox)
                        .controlSize(.small)
                        .font(MacTypography.caption)

                        Toggle(
                            L10n.pick(isZh, "锁定", "Lock"),
                            isOn: Binding(
                                get: { layer.locked },
                                set: { model.setLayerLocked(layer.id, locked: $0) }
                            )
                        )
                        .toggleStyle(.checkbox)
                        .controlSize(.small)
                        .font(MacTypography.caption)

                        Toggle(
                            L10n.pick(isZh, "选区源", "SelSrc"),
                            isOn: Binding(
                                get: { layer.selectionSource },
                                set: { model.setLayerSelectionSource(layer.id, selectionSource: $0) }
                            )
                        )
                        .toggleStyle(.checkbox)
                        .controlSize(.small)
                        .font(MacTypography.caption)
                    }

                    HStack(spacing: MacSpacing.xs) {
                        Text(L10n.pick(isZh, "画纸", "Paper"))
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                        Picker(
                            "",
                            selection: Binding(
                                get: { layer.paperTextureKind ?? "none" },
                                set: {
                                    let next = $0 == "none" ? nil : $0
                                    model.setLayerPaperTexture(layer.id, kind: next, strength: max(layer.paperTextureStrength, 0.3))
                                }
                            )
                        ) {
                            Text(L10n.pick(isZh, "无", "None")).tag("none")
                            Text(L10n.pick(isZh, "画布", "Canvas")).tag("canvas")
                            Text(L10n.pick(isZh, "水彩纸", "Watercolor")).tag("watercolor")
                            Text(L10n.pick(isZh, "和纸", "Paper")).tag("paper")
                            Text(L10n.pick(isZh, "细砂", "Grain")).tag("noise")
                        }
                        .labelsHidden()
                        .controlSize(.small)
                    }

                    HStack(spacing: MacSpacing.xs) {
                        if !layer.hasMask {
                            Button {
                                model.addLayerMask(layer.id)
                            } label: {
                                Label(L10n.pick(isZh, "添加蒙版", "Add Mask"), systemImage: "rectangle.on.rectangle.angled")
                                    .font(MacTypography.caption)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        } else {
                            Button(layer.maskEnabled ? L10n.pick(isZh, "停用蒙版", "Disable Mask") : L10n.pick(isZh, "启用蒙版", "Enable Mask")) {
                                model.toggleLayerMaskEnabled(layer.id)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)

                            Button {
                                model.toggleEditLayerMask(layer.id)
                            } label: {
                                Text(L10n.pick(isZh, "编辑蒙版", "Edit Mask"))
                                    .foregroundStyle(layer.editingMask ? Color.accentColor : Color.primary)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            .accessibilityAddTraits(layer.editingMask ? [.isSelected] : [])

                            Button(role: .destructive) {
                                model.deleteLayerMask(layer.id)
                            } label: {
                                Image(systemName: "trash")
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                            .help(L10n.pick(isZh, "删除蒙版", "Delete Mask"))
                            .accessibilityLabel(L10n.pick(isZh, "删除图层蒙版", "Delete Layer Mask"))
                        }
                    }

                    if layer.kindId == "vector" {
                        HStack(spacing: MacSpacing.xs) {
                            Button(L10n.pick(isZh, "改线色", "Recolor")) {
                                model.recolorActiveVectorLayer(color: snap.color)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)

                            Button(L10n.pick(isZh, "栅格化", "Rasterize")) {
                                model.rasterizeVectorLayer(layer.id)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)

                            if !snap.vectorCurvePreviewScreen.isEmpty {
                                Button(L10n.pick(isZh, "确认路径", "Commit")) {
                                    model.commitActiveVectorCurve()
                                }
                                .buttonStyle(.borderedProminent)
                                .controlSize(.small)
                            }
                        }

                        if !snap.selectedVectorStrokeIds.isEmpty || snap.selectedVectorAnchor != nil {
                            HStack(spacing: MacSpacing.xs) {
                                Button(L10n.pick(isZh, "改选色", "Color Sel")) {
                                    model.setSelectedVectorStrokesColor(snap.color)
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)

                                Button(L10n.pick(isZh, "应用笔宽", "Set Width")) {
                                    model.setSelectedVectorStrokesWidth(snap.brushRadius * 2.0)
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)

                                if snap.selectedVectorAnchor != nil {
                                    Button(snap.selectedVectorAnchorCorner == true ? L10n.pick(isZh, "平滑", "Smooth") : L10n.pick(isZh, "尖角", "Corner")) {
                                        model.toggleSelectedVectorAnchorCorner()
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)

                                    Button(L10n.pick(isZh, "拆分", "Split")) {
                                        model.splitSelectedVectorStroke()
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                }

                                if snap.selectedVectorStrokeIds.count >= 2 {
                                    Button(L10n.pick(isZh, "合并", "Join")) {
                                        model.joinSelectedVectorStrokes()
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                }
                            }
                        }
                    }

                    if let textVal = layer.textContent {
                        let fontVal = layer.textFontFamily ?? (snap.systemFonts.first ?? "Default")
                        let sizeVal = layer.textFontSize ?? 42.0
                        let vertVal = layer.textVertical
                        let outlineVal = layer.textOutlineWidth
                        VStack(alignment: .leading, spacing: MacSpacing.xs) {
                            TextField(
                                L10n.pick(isZh, "文字内容", "Text"),
                                text: Binding(
                                    get: { textVal },
                                    set: {
                                        model.updateTextLayer(
                                            layer.id,
                                            text: $0,
                                            fontFamily: fontVal,
                                            fontSize: sizeVal,
                                            vertical: vertVal,
                                            outlineWidth: outlineVal
                                        )
                                    }
                                )
                            )
                            .textFieldStyle(.roundedBorder)
                            .controlSize(.small)

                            HStack(spacing: MacSpacing.xs) {
                                Picker(
                                    "",
                                    selection: Binding(
                                        get: { fontVal },
                                        set: {
                                            model.updateTextLayer(
                                                layer.id,
                                                text: textVal,
                                                fontFamily: $0,
                                                fontSize: sizeVal,
                                                vertical: vertVal,
                                                outlineWidth: outlineVal
                                            )
                                        }
                                    )
                                ) {
                                    ForEach(snap.systemFonts.isEmpty ? ["Default"] : snap.systemFonts, id: \.self) { font in
                                        Text(font).tag(font)
                                    }
                                }
                                .labelsHidden()
                                .controlSize(.small)

                                Toggle(
                                    L10n.pick(isZh, "竖排", "Vert"),
                                    isOn: Binding(
                                        get: { vertVal },
                                        set: {
                                            model.updateTextLayer(
                                                layer.id,
                                                text: textVal,
                                                fontFamily: fontVal,
                                                fontSize: sizeVal,
                                                vertical: $0,
                                                outlineWidth: outlineVal
                                            )
                                        }
                                    )
                                )
                                .toggleStyle(.checkbox)
                                .controlSize(.small)
                                .font(MacTypography.caption)

                                Button(L10n.pick(isZh, "栅格化", "Rasterize")) {
                                    model.rasterizeTextLayer(layer.id)
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                            }

                            ScrubbableSliderRow(
                                title: L10n.pick(isZh, "字号", "Font Size"),
                                value: Double(sizeVal),
                                range: 8...200,
                                unit: "pt",
                                decimals: 0,
                                isZh: isZh
                            ) { next in
                                model.updateTextLayer(
                                    layer.id,
                                    text: textVal,
                                    fontFamily: fontVal,
                                    fontSize: Float(next),
                                    vertical: vertVal,
                                    outlineWidth: outlineVal
                                )
                            }

                            ScrubbableSliderRow(
                                title: L10n.pick(isZh, "描边", "Outline"),
                                value: Double(outlineVal),
                                range: 0...16,
                                unit: "px",
                                decimals: 1,
                                isZh: isZh
                            ) { next in
                                model.updateTextLayer(
                                    layer.id,
                                    text: textVal,
                                    fontFamily: fontVal,
                                    fontSize: sizeVal,
                                    vertical: vertVal,
                                    outlineWidth: Float(next)
                                )
                            }
                        }
                    }

                    if let rKind = layer.rulerKind {
                        VStack(alignment: .leading, spacing: MacSpacing.xs) {
                            HStack(spacing: MacSpacing.xs) {
                                Text(L10n.pick(isZh, "尺规", "Ruler"))
                                    .font(MacTypography.caption)
                                    .foregroundStyle(.secondary)
                                Picker(
                                    "",
                                    selection: Binding(
                                        get: { rKind },
                                        set: {
                                            model.updateRulerLayer(
                                                layer.id,
                                                kind: $0,
                                                snapEnabled: layer.rulerSnapEnabled,
                                                snapVertical: layer.rulerSnapVertical
                                            )
                                        }
                                    )
                                ) {
                                    Text(L10n.pick(isZh, "平行线", "Parallel")).tag("parallel")
                                    Text(L10n.pick(isZh, "椭圆", "Ellipse")).tag("ellipse")
                                    Text(L10n.pick(isZh, "同心圆", "Concentric")).tag("concentric")
                                    Text(L10n.pick(isZh, "放射线", "Radial")).tag("radial")
                                    Text(L10n.pick(isZh, "一点透视", "1P")).tag("perspective_1p")
                                    Text(L10n.pick(isZh, "两点透视", "2P")).tag("perspective_2p")
                                    Text(L10n.pick(isZh, "三点透视", "3P")).tag("perspective_3p")
                                }
                                .labelsHidden()
                                .controlSize(.small)
                            }
                            HStack(spacing: MacSpacing.sm) {
                                Toggle(
                                    L10n.pick(isZh, "吸附笔画", "Snap"),
                                    isOn: Binding(
                                        get: { layer.rulerSnapEnabled },
                                        set: {
                                            model.updateRulerLayer(
                                                layer.id,
                                                kind: rKind,
                                                snapEnabled: $0,
                                                snapVertical: layer.rulerSnapVertical
                                            )
                                        }
                                    )
                                )
                                .toggleStyle(.checkbox)
                                .controlSize(.small)
                                .font(MacTypography.caption)

                                Toggle(
                                    L10n.pick(isZh, "垂直吸附", "Vert Snap"),
                                    isOn: Binding(
                                        get: { layer.rulerSnapVertical },
                                        set: {
                                            model.updateRulerLayer(
                                                layer.id,
                                                kind: rKind,
                                                snapEnabled: layer.rulerSnapEnabled,
                                                snapVertical: $0
                                            )
                                        }
                                    )
                                )
                                .toggleStyle(.checkbox)
                                .controlSize(.small)
                                .font(MacTypography.caption)
                            }
                            if rKind == "parallel" || rKind == "ellipse" || rKind == "perspective_1p" {
                                let shownAngle = draftRulerAngle?.0 == layer.id ? draftRulerAngle!.1 : layer.rulerAngleDeg
                                HStack(spacing: MacSpacing.xs) {
                                    Text(L10n.pick(isZh, "角度", "Angle"))
                                        .font(MacTypography.caption)
                                        .foregroundStyle(.secondary)
                                    Slider(
                                        value: Binding(
                                            get: { Double(shownAngle) },
                                            set: { nextVal in
                                                let deg = Float(nextVal)
                                                if isEditingRulerAngle {
                                                    draftRulerAngle = (layer.id, deg)
                                                }
                                                model.updateRulerLayer(
                                                    layer.id,
                                                    kind: rKind,
                                                    snapEnabled: layer.rulerSnapEnabled,
                                                    snapVertical: layer.rulerSnapVertical,
                                                    angleDeg: deg,
                                                    previewOnly: isEditingRulerAngle
                                                )
                                            }
                                        ),
                                        in: -180...180,
                                        onEditingChanged: { editing in
                                            isEditingRulerAngle = editing
                                            if !editing, let draft = draftRulerAngle, draft.0 == layer.id {
                                                draftRulerAngle = nil
                                                model.updateRulerLayer(
                                                    layer.id,
                                                    kind: rKind,
                                                    snapEnabled: layer.rulerSnapEnabled,
                                                    snapVertical: layer.rulerSnapVertical,
                                                    angleDeg: draft.1,
                                                    previewOnly: false
                                                )
                                            }
                                        }
                                    )
                                    .controlSize(.small)
                                    Text("\(Int(shownAngle.rounded()))°")
                                        .font(MacTypography.caption)
                                        .monospacedDigit()
                                        .frame(width: 38, alignment: .trailing)
                                }
                            }
                            if rKind == "parallel" || rKind == "radial" || rKind.hasPrefix("perspective_") {
                                let shownDensity = draftRulerGridDensity?.0 == layer.id ? draftRulerGridDensity!.1 : layer.rulerGridDensity
                                HStack(spacing: MacSpacing.xs) {
                                    Text(L10n.pick(isZh, "网格密度", "Grid"))
                                        .font(MacTypography.caption)
                                        .foregroundStyle(.secondary)
                                    Slider(
                                        value: Binding(
                                            get: { Double(shownDensity) },
                                            set: { nextVal in
                                                let d = UInt8(nextVal.rounded())
                                                if isEditingRulerGrid {
                                                    draftRulerGridDensity = (layer.id, d)
                                                }
                                                model.updateRulerLayer(
                                                    layer.id,
                                                    kind: rKind,
                                                    snapEnabled: layer.rulerSnapEnabled,
                                                    snapVertical: layer.rulerSnapVertical,
                                                    gridDensity: d,
                                                    previewOnly: isEditingRulerGrid
                                                )
                                            }
                                        ),
                                        in: 2...32,
                                        step: 1,
                                        onEditingChanged: { editing in
                                            isEditingRulerGrid = editing
                                            if !editing, let draft = draftRulerGridDensity, draft.0 == layer.id {
                                                draftRulerGridDensity = nil
                                                model.updateRulerLayer(
                                                    layer.id,
                                                    kind: rKind,
                                                    snapEnabled: layer.rulerSnapEnabled,
                                                    snapVertical: layer.rulerSnapVertical,
                                                    gridDensity: draft.1,
                                                    previewOnly: false
                                                )
                                            }
                                        }
                                    )
                                    .controlSize(.small)
                                    Text("\(shownDensity)")
                                        .font(MacTypography.caption)
                                        .monospacedDigit()
                                        .frame(width: 24, alignment: .trailing)
                                }
                            }
                            if rKind.hasPrefix("perspective_") || snap.rulerLayers.count > 1 {
                                HStack(spacing: MacSpacing.xs) {
                                    if rKind.hasPrefix("perspective_") {
                                        Button(L10n.pick(isZh, "水平归零", "Level Horizon")) {
                                            model.updateRulerLayer(
                                                layer.id,
                                                kind: rKind,
                                                snapEnabled: layer.rulerSnapEnabled,
                                                snapVertical: layer.rulerSnapVertical,
                                                levelHorizon: true
                                            )
                                        }
                                        .buttonStyle(.bordered)
                                        .controlSize(.small)
                                    }
                                    if snap.rulerLayers.count > 1 {
                                        Button(
                                            layer.rulerIsFocused
                                                ? L10n.pick(isZh, "当前焦点", "Focused")
                                                : L10n.pick(isZh, "设为焦点", "Focus")
                                        ) {
                                            model.focusRulerLayer(layer.id)
                                        }
                                        .buttonStyle(.bordered)
                                        .tint(layer.rulerIsFocused ? .accentColor : nil)
                                        .controlSize(.small)
                                    }
                                }
                            }
                        }
                    }
                }
            }

            // Layer Stack (draggable reorder + inline double-click rename + arrow key navigation)
            VStack(spacing: 3) {
                ForEach(snap.layers) { layer in
                    LayerRowView(
                        layer: layer,
                        thumbnail: model.layerThumbnails[layer.id],
                        isZh: isZh,
                        isRenaming: renamingLayerId == layer.id,
                        renameText: $renameText,
                        dropHighlightTop: dropTargetId == layer.id && dropPlaceAbove,
                        dropHighlightBottom: dropTargetId == layer.id && !dropPlaceAbove,
                        onSelect: {
                            layerStackFocused = true
                            model.selectLayer(layer.id)
                        },
                        onToggleVisible: { model.setLayerVisible(layer.id, visible: !layer.visible) },
                        onToggleGroupCollapsed: { model.toggleGroupCollapsed(layer.id) },
                        onBeginRename: {
                            renamingLayerId = layer.id
                            renameText = layer.name
                        },
                        onCommitRename: {
                            let trimmed = renameText.trimmingCharacters(in: .whitespacesAndNewlines)
                            if !trimmed.isEmpty && trimmed != layer.name {
                                model.renameLayer(layer.id, name: trimmed)
                            }
                            renamingLayerId = nil
                        },
                        onCancelRename: {
                            renamingLayerId = nil
                        },
                        onDuplicate: { model.duplicateLayer(layer.id) },
                        onMergeDown: { model.mergeLayerDown(layer.id) },
                        onClear: { model.clearLayer(layer.id) },
                        onDelete: { model.deleteLayer(layer.id) }
                    )
                    .draggable(String(layer.id))
                    .dropDestination(for: String.self) { items, location in
                        dropTargetId = nil
                        guard let raw = items.first, let draggedId = UInt64(raw), draggedId != layer.id else {
                            return false
                        }
                        let above = location.y < 23.0
                        return model.reorderLayer(draggedId: draggedId, targetId: layer.id, placeAbove: above)
                    } isTargeted: { targeted in
                        if targeted {
                            dropTargetId = layer.id
                            dropPlaceAbove = true
                        } else if dropTargetId == layer.id {
                            dropTargetId = nil
                        }
                    }
                }
            }
            .focusable()
            .focused($layerStackFocused)
            .onKeyPress(.upArrow) {
                moveActiveLayerSelection(delta: -1, layers: snap.layers)
            }
            .onKeyPress(.downArrow) {
                moveActiveLayerSelection(delta: 1, layers: snap.layers)
            }

            if let layer = activeLayer {
                HStack(spacing: MacSpacing.xxs) {
                    Button { model.moveLayerUp(layer.id) } label: {
                        Image(systemName: "arrow.up")
                    }
                    .help(L10n.pick(isZh, "上移图层", "Move Up"))
                    .accessibilityLabel(L10n.pick(isZh, "上移当前图层", "Move Layer Up"))

                    Button { model.moveLayerDown(layer.id) } label: {
                        Image(systemName: "arrow.down")
                    }
                    .help(L10n.pick(isZh, "下移图层", "Move Down"))
                    .accessibilityLabel(L10n.pick(isZh, "下移当前图层", "Move Layer Down"))

                    Button { model.duplicateLayer(layer.id) } label: {
                        Image(systemName: "plus.square.on.square")
                    }
                    .help(L10n.pick(isZh, "复制图层", "Duplicate"))
                    .accessibilityLabel(L10n.pick(isZh, "复制当前图层", "Duplicate Layer"))

                    Button { model.mergeLayerDown(layer.id) } label: {
                        Image(systemName: "square.stack.3d.down.right")
                    }
                    .help(L10n.pick(isZh, "向下合并", "Merge Down"))
                    .accessibilityLabel(L10n.pick(isZh, "向下合并图层", "Merge Layer Down"))

                    Spacer()

                    Button(role: .destructive) {
                        model.deleteLayer(layer.id)
                    } label: {
                        Image(systemName: "trash")
                    }
                    .help(L10n.pick(isZh, "删除图层", "Delete Layer"))
                    .accessibilityLabel(L10n.pick(isZh, "删除当前图层", "Delete Layer"))
                }
                .buttonStyle(.borderless)
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .padding(.top, 2)
            }
        }
    }

    private func moveActiveLayerSelection(delta: Int, layers: [MacLayerItem]) -> KeyPress.Result {
        guard renamingLayerId == nil,
              let idx = layers.firstIndex(where: { $0.isActive }) else {
            return .ignored
        }
        let targetIdx = idx + delta
        guard layers.indices.contains(targetIdx) else { return .ignored }
        model.selectLayer(layers[targetIdx].id)
        return .handled
    }
}

private struct LayerRowView: View {
    let layer: MacLayerItem
    let thumbnail: CGImage?
    let isZh: Bool
    let isRenaming: Bool
    @Binding var renameText: String
    let dropHighlightTop: Bool
    let dropHighlightBottom: Bool
    let onSelect: () -> Void
    let onToggleVisible: () -> Void
    let onToggleGroupCollapsed: () -> Void
    let onBeginRename: () -> Void
    let onCommitRename: () -> Void
    let onCancelRename: () -> Void
    let onDuplicate: () -> Void
    let onMergeDown: () -> Void
    let onClear: () -> Void
    let onDelete: () -> Void

    @State private var isHovered = false
    @FocusState private var renameFieldFocused: Bool

    private var accessibilityStatusSummary: String {
        var parts: [String] = [
            layer.kind,
            "\(Int((layer.opacity * 100.0).rounded()))%",
        ]
        if !layer.visible {
            parts.append(L10n.pick(isZh, "已隐藏", "Hidden"))
        }
        if layer.lockAlpha {
            parts.append(L10n.pick(isZh, "保护透明", "Alpha Locked"))
        }
        if layer.clippingMask {
            parts.append(L10n.pick(isZh, "剪贴蒙版", "Clipped"))
        }
        if layer.editingMask {
            parts.append(L10n.pick(isZh, "正在编辑蒙版", "Editing Mask"))
        }
        return parts.joined(separator: ", ")
    }

    var body: some View {
        HStack(spacing: MacSpacing.sm) {
            if layer.depth > 0 {
                Color.clear.frame(width: CGFloat(layer.depth) * 12.0)
            }

            if layer.isGroup {
                Button(action: onToggleGroupCollapsed) {
                    Image(systemName: layer.collapsed ? "chevron.right" : "chevron.down")
                        .font(.system(size: 9.5, weight: .semibold))
                        .foregroundStyle(.secondary)
                        .frame(width: 14, height: 14)
                }
                .buttonStyle(.plain)
            } else if layer.clippingMask {
                Image(systemName: "arrow.turn.down.right")
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
            }

            // Thumbnail with transparency checkerboard
            ZStack {
                CheckerboardBackground(cellSize: 4)
                    .clipShape(RoundedRectangle(cornerRadius: 5, style: .continuous))
                if let thumbnail {
                    Image(decorative: thumbnail, scale: 1.0)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                        .clipShape(RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous))
                } else if layer.isGroup {
                    Image(systemName: "folder")
                        .font(.system(size: 13))
                        .foregroundStyle(.secondary)
                } else if layer.isAdjustment {
                    Image(systemName: "slider.horizontal.3")
                        .font(.system(size: 13))
                        .foregroundStyle(.secondary)
                }
            }
            .frame(width: 34, height: 34)
            .overlay(
                RoundedRectangle(cornerRadius: 5, style: .continuous)
                    .strokeBorder(.primary.opacity(0.14), lineWidth: 0.5)
            )

            VStack(alignment: .leading, spacing: 2) {
                if isRenaming {
                    TextField(L10n.pick(isZh, "图层名称", "Layer name"), text: $renameText)
                        .textFieldStyle(.roundedBorder)
                        .font(MacTypography.controlCompact)
                        .focused($renameFieldFocused)
                        .onAppear { renameFieldFocused = true }
                        .onSubmit { onCommitRename() }
                        .onExitCommand { onCancelRename() }
                        .onChange(of: renameFieldFocused) { _, focused in
                            if !focused && isRenaming {
                                onCommitRename()
                            }
                        }
                } else {
                    HStack(spacing: MacSpacing.xxs) {
                        Text(layer.name)
                            .font(layer.isActive ? MacTypography.controlStrong : MacTypography.controlCompact)
                            .lineLimit(1)
                            .truncationMode(.tail)
                        if layer.lockAlpha {
                            Image(systemName: "lock.fill")
                                .font(.system(size: 9))
                                .foregroundStyle(.secondary)
                        }
                        if layer.hasMask {
                            Image(systemName: layer.editingMask ? "square.dashed.inset.filled" : "circle.square")
                                .font(.system(size: 9.5))
                                .foregroundStyle(layer.editingMask ? Color.accentColor : .secondary)
                        }
                    }
                    Text("\(Int((layer.opacity * 100.0).rounded()))% · \(layer.kind)")
                        .font(MacTypography.micro)
                        .foregroundStyle(.secondary)
                        .monospacedDigit()
                        .lineLimit(1)
                }
            }

            Spacer(minLength: MacSpacing.xxs)

            Button(action: onToggleVisible) {
                Image(systemName: layer.visible ? "eye" : "eye.slash")
                    .font(.system(size: 11.5))
                    .foregroundStyle(layer.visible ? Color.primary.opacity(0.75) : Color.secondary.opacity(0.45))
                    .frame(width: 24, height: 24)
            }
            .buttonStyle(.plain)
            .help(layer.visible ? L10n.pick(isZh, "隐藏图层", "Hide Layer") : L10n.pick(isZh, "显示图层", "Show Layer"))
        }
        .padding(.horizontal, MacSpacing.sm)
        .padding(.vertical, MacSpacing.xs)
        .background(
            RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                .fill(
                    layer.isActive
                        ? Color.accentColor.opacity(0.16)
                        : (isHovered ? Color.primary.opacity(0.05) : Color.clear)
                )
        )
        .overlay(alignment: .top) {
            if dropHighlightTop {
                Capsule()
                    .fill(Color.accentColor)
                    .frame(height: 2)
            }
        }
        .overlay(alignment: .bottom) {
            if dropHighlightBottom {
                Capsule()
                    .fill(Color.accentColor)
                    .frame(height: 2)
            }
        }
        .contentShape(RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous))
        .onTapGesture(count: 2, perform: onBeginRename)
        .onTapGesture(count: 1, perform: onSelect)
        .onHover { isHovered = $0 }
        .contextMenu {
            Button(L10n.pick(isZh, "重命名", "Rename"), action: onBeginRename)
            Button(L10n.pick(isZh, "复制图层", "Duplicate Layer"), action: onDuplicate)
            Button(L10n.pick(isZh, "向下合并", "Merge Down"), action: onMergeDown)
            Button(L10n.pick(isZh, "清空图层", "Clear Layer"), action: onClear)
            Divider()
            Button(L10n.pick(isZh, "删除图层", "Delete Layer"), role: .destructive, action: onDelete)
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(layer.name)
        .accessibilityValue(accessibilityStatusSummary)
        .accessibilityAddTraits(layer.isActive ? [.isButton, .isSelected] : [.isButton])
        .accessibilityAction(named: layer.visible ? L10n.pick(isZh, "隐藏图层", "Hide Layer") : L10n.pick(isZh, "显示图层", "Show Layer"), onToggleVisible)
        .accessibilityAction(named: L10n.pick(isZh, "重命名", "Rename"), onBeginRename)
        .accessibilityAction(named: L10n.pick(isZh, "复制图层", "Duplicate Layer"), onDuplicate)
        .accessibilityAction(named: L10n.pick(isZh, "删除图层", "Delete Layer"), onDelete)
    }
}

private struct NavigatorZoomReadout: View {
    var viewportHud: ViewportHudState

    var body: some View {
        Text("\(viewportHud.zoomPercent)%")
            .font(MacTypography.monoValue)
            .frame(minWidth: 40)
    }
}
