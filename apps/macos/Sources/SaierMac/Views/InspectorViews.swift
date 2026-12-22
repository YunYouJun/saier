import AppKit
import SwiftUI

// MARK: - Standalone Panel Views (Docked & Floating)

struct BrushPanelView: View {
    var model: StudioModel

    var body: some View {
        ScrollView(.vertical, showsIndicators: true) {
            BrushInspectorView(model: model)
                .padding(MacSpacing.md)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct ColorPanelView: View {
    var model: StudioModel

    var body: some View {
        ScrollView(.vertical, showsIndicators: true) {
            ColorInspectorView(model: model)
                .padding(MacSpacing.md)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct NavigatorPanelView: View {
    var model: StudioModel

    /// Maps a local point inside the navigator preview container to clamped document coordinates
    /// accounting for `.aspectRatio(contentMode: .fit)` letterboxing.
    static func docPoint(
        for location: CGPoint,
        in containerSize: CGSize,
        canvasSize: CGSize
    ) -> (x: Float, y: Float)? {
        guard containerSize.width > 1, containerSize.height > 1,
              canvasSize.width > 0, canvasSize.height > 0
        else {
            return nil
        }
        let scale = min(containerSize.width / canvasSize.width, containerSize.height / canvasSize.height)
        let fitW = canvasSize.width * scale
        let fitH = canvasSize.height * scale
        let originX = (containerSize.width - fitW) * 0.5
        let originY = (containerSize.height - fitH) * 0.5
        let nx = min(1.0, max(0.0, (location.x - originX) / max(1.0, fitW)))
        let ny = min(1.0, max(0.0, (location.y - originY) / max(1.0, fitH)))
        return (Float(nx * canvasSize.width), Float(ny * canvasSize.height))
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            HStack {
                Text(L10n.pick(isZh, "画布导航", "Canvas Navigator"))
                    .font(MacTypography.sectionHeader)
                    .foregroundStyle(.secondary)
                Spacer()
                Text("\(snap.canvasWidth)×\(snap.canvasHeight)")
                    .font(MacTypography.monoValue)
                    .foregroundStyle(.tertiary)
            }

            GeometryReader { geo in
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
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            let pad: CGFloat = MacSpacing.xs
                            let innerSize = CGSize(
                                width: max(1, geo.size.width - pad * 2),
                                height: max(1, geo.size.height - pad * 2)
                            )
                            let local = CGPoint(x: value.location.x - pad, y: value.location.y - pad)
                            if let pt = Self.docPoint(
                                for: local,
                                in: innerSize,
                                canvasSize: CGSize(width: CGFloat(snap.canvasWidth), height: CGFloat(snap.canvasHeight))
                            ) {
                                model.panToDocPoint(x: pt.x, y: pt.y)
                            }
                        }
                )
            }
            .frame(minHeight: 96, maxHeight: .infinity)
            .overlay(
                RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                    .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
            )
            .help(L10n.pick(isZh, "点击或拖拽缩略图快速平移画布视野", "Click or drag preview to pan viewport"))
            .accessibilityLabel(L10n.pick(isZh, "画布导航缩略图", "Canvas Navigator Preview"))

            HStack(spacing: MacSpacing.xs) {
                Button {
                    model.zoomBy(0.8)
                } label: {
                    Image(systemName: "minus.magnifyingglass")
                        .font(.system(size: 11))
                }
                .buttonStyle(.borderless)
                .help(L10n.pick(isZh, "缩小 (⌘-)", "Zoom Out (⌘-)"))
                .accessibilityLabel(L10n.pick(isZh, "缩小", "Zoom Out"))

                NavigatorZoomReadout(viewportHud: model.viewportHud)

                Button {
                    model.zoomBy(1.25)
                } label: {
                    Image(systemName: "plus.magnifyingglass")
                        .font(.system(size: 11))
                }
                .buttonStyle(.borderless)
                .help(L10n.pick(isZh, "放大 (⌘+)", "Zoom In (⌘+)"))
                .accessibilityLabel(L10n.pick(isZh, "放大", "Zoom In"))

                Button {
                    model.zoomActualPixels()
                } label: {
                    Text("100%")
                        .font(MacTypography.micro)
                        .padding(.horizontal, 4)
                        .padding(.vertical, 1)
                }
                .buttonStyle(.bordered)
                .controlSize(.mini)
                .help(L10n.pick(isZh, "实际像素 (⌘0)", "Actual Pixels (⌘0)"))
                .accessibilityLabel(L10n.pick(isZh, "实际像素 100%", "Actual Pixels 100%"))

                Spacer(minLength: 2)

                Button {
                    model.resetView()
                } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .font(.system(size: 11))
                }
                .buttonStyle(.borderless)
                .help(L10n.pick(isZh, "适应屏幕 (⌘1)", "Fit to Window (⌘1)"))
                .accessibilityLabel(L10n.pick(isZh, "适应屏幕居中", "Fit to Window"))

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
                    model.resetRotation()
                } label: {
                    Text("0°")
                        .font(MacTypography.micro)
                        .foregroundStyle(abs(model.viewportHud.rotationDeg) > 0.5 ? Color.accentColor : .secondary)
                }
                .buttonStyle(.borderless)
                .help(L10n.pick(isZh, "重置画布旋转", "Reset Rotation (0°)"))
                .accessibilityLabel(L10n.pick(isZh, "重置画布旋转", "Reset Canvas Rotation"))
            }
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

struct LayersPanelView: View {
    var model: StudioModel

    var body: some View {
        LayersInspectorView(model: model)
            .frame(maxWidth: .infinity, maxHeight: .infinity)
    }
}

// MARK: - Brush Inspector

private struct BrushInspectorView: View {
    var model: StudioModel
    @State private var builtinPresetsExpanded = true
    @State private var wetMixPro = false
    @State private var lastOpticalPigmentMix: Float = 1.0
    @State private var renamePresetText = ""
    @State private var renamePresetTargetId: String? = nil
    @State private var groupEditPresetId: String? = nil
    @State private var groupEditText = ""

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

            if snap.tool == "lasso_fill" {
                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "羽化", "Feather"),
                    value: Double(snap.lassoFillFeatherPx ?? 0),
                    range: 0...32,
                    unit: " px",
                    isZh: isZh
                ) { model.setLassoFillFeather(Float($0)) }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "不透明度", "Opacity"),
                    value: Double(snap.brushOpacity * 100),
                    range: 5...100,
                    unit: "%",
                    isZh: isZh
                ) { model.setBrushOpacity(Float($0 / 100)) }

                Toggle(L10n.pick(isZh, "透明擦除", "Transparent Erase"), isOn: Binding(
                    get: { snap.transparentEraseMode },
                    set: { _ in model.toggleTransparentErase() }
                ))
                .toggleStyle(.checkbox)
                .controlSize(.small)
                .font(MacTypography.caption)
            } else if snap.tool == "flood_fill" {
                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "容差", "Tolerance"),
                    value: Double(snap.fillTolerance * 100),
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { model.setFillTolerance(Float($0 / 100.0)) }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "缺口封闭", "Close Gap"),
                    value: Double(snap.fillCloseGapPx),
                    range: 0...12,
                    unit: " px",
                    decimals: 0,
                    isZh: isZh
                ) { model.setFillCloseGap(UInt32($0.rounded())) }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "区域扩张", "Expand"),
                    value: Double(snap.fillExpandPx),
                    range: -16...16,
                    unit: " px",
                    decimals: 0,
                    isZh: isZh
                ) { model.setFillExpand(Int32($0.rounded())) }

                Picker(
                    L10n.pick(isZh, "参考来源", "Reference"),
                    selection: Binding(
                        get: { snap.fillSampleMode },
                        set: { model.setFillSampleMode($0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "线稿层", "Line Art")).tag("line_art")
                    Text(L10n.pick(isZh, "全部可见层", "Visible")).tag("all_visible")
                    Text(L10n.pick(isZh, "当前图层", "Current Layer")).tag("active_layer")
                }
                .font(MacTypography.caption)
            } else if snap.tool == "magic_wand" {
                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "容差", "Tolerance"),
                    value: Double(snap.wandTolerance * 100),
                    range: 0...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { model.setWandTolerance(Float($0 / 100.0)) }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "缺口封闭", "Close Gap"),
                    value: Double(snap.wandCloseGapPx),
                    range: 0...12,
                    unit: " px",
                    decimals: 0,
                    isZh: isZh
                ) { model.setWandCloseGap(UInt32($0.rounded())) }

                Toggle(
                    L10n.pick(isZh, "仅连续区域", "Contiguous"),
                    isOn: Binding(
                        get: { snap.wandContiguous },
                        set: { model.setWandContiguous($0) }
                    )
                )
                .toggleStyle(.checkbox)
                .controlSize(.small)
                .font(MacTypography.caption)

                Picker(
                    L10n.pick(isZh, "参考来源", "Reference"),
                    selection: Binding(
                        get: { snap.wandSampleMode },
                        set: { model.setWandSampleMode($0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "线稿层", "Line Art")).tag("line_art")
                    Text(L10n.pick(isZh, "全部可见层", "Visible")).tag("all_visible")
                    Text(L10n.pick(isZh, "当前图层", "Current Layer")).tag("active_layer")
                }
                .font(MacTypography.caption)
            } else if snap.tool == "liquify" {
                Picker(
                    L10n.pick(isZh, "液化模式", "Mode"),
                    selection: Binding(
                        get: { snap.liquifyMode },
                        set: { model.setLiquifyMode($0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "推移", "Push")).tag("push")
                    Text(L10n.pick(isZh, "膨胀", "Bloat")).tag("bloat")
                    Text(L10n.pick(isZh, "捏缩", "Pinch")).tag("pinch")
                    Text(L10n.pick(isZh, "顺时针旋涡", "Twirl CW")).tag("twirl_cw")
                    Text(L10n.pick(isZh, "逆时针旋涡", "Twirl CCW")).tag("twirl_ccw")
                }
                .font(MacTypography.caption)

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "液化强度", "Strength"),
                    value: Double(snap.liquifyStrength * 100),
                    range: 5...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { model.setLiquifyStrength(Float($0 / 100.0)) }

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "直径", "Size"),
                    value: Double(snap.brushRadius * 2.0),
                    range: 2...512,
                    unit: " px",
                    decimals: 0,
                    isZh: isZh
                ) { model.setBrushRadius(Float($0 * 0.5)) }
            } else if snap.tool == "gradient" {
                Toggle(
                    L10n.pick(isZh, "径向渐变", "Radial Gradient"),
                    isOn: Binding(
                        get: { snap.gradientRadial },
                        set: { model.setGradientRadial($0) }
                    )
                )
                .toggleStyle(.checkbox)
                .controlSize(.small)
                .font(MacTypography.caption)

                Toggle(
                    L10n.pick(isZh, "前景色到透明", "Foreground to Transparent"),
                    isOn: Binding(
                        get: { snap.gradientToTransparent },
                        set: { model.setGradientToTransparent($0) }
                    )
                )
                .toggleStyle(.checkbox)
                .controlSize(.small)
                .font(MacTypography.caption)
            } else if snap.tool == "vector_eraser" {
                Picker(
                    L10n.pick(isZh, "矢量擦除模式", "Erase Mode"),
                    selection: Binding(
                        get: { snap.vectorEraseMode },
                        set: { model.setVectorEraseMode($0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "交点擦除", "Intersection")).tag("up_to_intersection")
                    Text(L10n.pick(isZh, "单段擦除", "Segment")).tag("segment")
                    Text(L10n.pick(isZh, "整条擦除", "Whole Stroke")).tag("whole_stroke")
                }
                .font(MacTypography.caption)

                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "擦除直径", "Size"),
                    value: Double(snap.brushRadius * 2.0),
                    range: 1...512,
                    unit: " px",
                    decimals: 0,
                    isZh: isZh
                ) { model.setBrushRadius(Float($0 * 0.5)) }
            } else {
                brushControls(snap, isZh: isZh)
            }
        }
    }

    @ViewBuilder
    private func paperTextureControls(_ snap: MacStudioSnapshot, isZh: Bool) -> some View {
        let customTextures = snap.customTextures ?? []
        let selectionBinding = Binding<String>(
            get: {
                if let customId = snap.activeCustomTextureId, !customId.isEmpty {
                    return "custom:\(customId)"
                }
                return snap.brushTexture
            },
            set: { tag in
                if tag.hasPrefix("custom:") {
                    model.selectCustomBrushTexture(String(tag.dropFirst("custom:".count)))
                } else {
                    model.setBrushTexture(tag)
                }
            }
        )
        Picker(L10n.pick(isZh, "纸张纹理", "Texture"), selection: selectionBinding) {
            Text(L10n.pick(isZh, "无纹理", "None")).tag("none")
            Text(L10n.pick(isZh, "素描纸纹", "Paper Grain")).tag("paper_grain")
            Text(L10n.pick(isZh, "冷压水彩纸", "Cold Press")).tag("watercolor_cold_press")
            Text(L10n.pick(isZh, "油画布纹", "Canvas Weave")).tag("canvas_weave")
            Text(L10n.pick(isZh, "木炭粗粒", "Charcoal")).tag("charcoal_grain")
            ForEach(customTextures) { tex in
                Text("\(L10n.pick(isZh, "导入", "Custom")): \(tex.name)").tag("custom:\(tex.id)")
            }
            if let activeTexId = snap.activeCustomTextureId,
               !activeTexId.isEmpty,
               !customTextures.contains(where: { $0.id == activeTexId })
            {
                Text(activeTexId).tag("custom:\(activeTexId)")
            }
        }
        .controlSize(.small)

        if snap.brushTexture != "none" || snap.activeCustomTextureId != nil {
            ScrubbableSliderRow(
                title: L10n.pick(isZh, "纹理强度", "Texture Depth"),
                value: Double(snap.brushTextureStrength * 100.0),
                range: 0...100,
                unit: "%",
                isZh: isZh
            ) { model.setBrushTextureStrength(Float($0 / 100.0)) }
        }
    }

    private func wetMixingControls(_ snap: MacStudioSnapshot, isZh: Bool, compactOnly: Bool = false) -> some View {
        func percent(_ zh: String, _ en: String, _ value: Float, _ change: @escaping (Float) -> Void) -> some View {
            ScrubbableSliderRow(
                title: L10n.pick(isZh, zh, en),
                value: Double(value * 100),
                range: 0...100,
                unit: "%",
                isZh: isZh
            ) { change(Float($0 / 100)) }
        }

        return VStack(alignment: .leading, spacing: MacSpacing.sm) {
            HStack {
                Text(L10n.pick(isZh, "水彩混色", "Wet Mixing"))
                    .font(MacTypography.sectionHeader)
                    .foregroundStyle(.secondary)
                Spacer(minLength: MacSpacing.xxs)
                if !compactOnly {
                    Picker(L10n.pick(isZh, "混色设置", "Mixing controls"), selection: $wetMixPro) {
                        Text(L10n.pick(isZh, "极简", "Simple")).tag(false)
                        Text(L10n.pick(isZh, "专业", "Pro")).tag(true)
                    }
                    .pickerStyle(.segmented)
                    .controlSize(.small)
                    .labelsHidden()
                    .fixedSize()
                }
            }
            if snap.tool != "smudge" {
                percent("混色", "Blending", snap.brushBlending, model.setBrushBlending)
                percent("水分", "Dilution", snap.watercolorDilution, model.setWatercolorDilution)
            }
            percent("色延伸", "Persistence", snap.watercolorPersistence, model.setWatercolorPersistence)

            let currentMixMode: String = snap.brushPigmentMix > 0.0001
                ? "optical"
                : (snap.brushColorMixSpace == "srgb" ? "srgb" : "linear")
            HStack(spacing: MacSpacing.xs) {
                Text(L10n.pick(isZh, "混色模式", "Mix Mode"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                Spacer(minLength: MacSpacing.xxs)
                Picker(
                    L10n.pick(isZh, "混色模式", "Mix Mode"),
                    selection: Binding(
                        get: { currentMixMode },
                        set: { mode in
                            switch mode {
                            case "srgb":
                                model.setBrushPigmentMix(0)
                                model.setBrushColorMixSpace("srgb")
                            case "optical":
                                model.setBrushPigmentMix(max(0.15, min(1.0, lastOpticalPigmentMix)))
                            default:
                                model.setBrushPigmentMix(0)
                                model.setBrushColorMixSpace("linear")
                            }
                        }
                    )
                ) {
                    Text(L10n.pick(isZh, "SAI2 经典", "SAI2")).tag("srgb")
                    Text(L10n.pick(isZh, "线性", "Linear")).tag("linear")
                    Text(L10n.pick(isZh, "光学", "Optical")).tag("optical")
                }
                .pickerStyle(.segmented)
                .controlSize(.small)
                .labelsHidden()
                .fixedSize()
            }
            if snap.brushPigmentMix > 0.0001 {
                percent("光学强度", "Optical Mix", snap.brushPigmentMix) { v in
                    if v > 0.0001 { lastOpticalPigmentMix = max(0.15, min(1.0, v)) }
                    model.setBrushPigmentMix(v)
                }
            }

            if compactOnly {
                Toggle(
                    L10n.pick(isZh, "保持不透明度", "Keep Opacity"),
                    isOn: Binding(
                        get: { snap.brushKeepOpacity },
                        set: { model.setBrushKeepOpacity($0) }
                    )
                )
            } else {
                if let mix = snap.brushPressureMix {
                    if wetMixPro {
                        percent("压感 → 上色量", "Pressure → Paint", mix.colorLoad) {
                            model.setBrushPressureMix(colorLoad: $0, blending: mix.blending, dilution: mix.dilution)
                        }
                        percent("压感 → 混色", "Pressure → Blending", mix.blending) {
                            model.setBrushPressureMix(colorLoad: mix.colorLoad, blending: $0, dilution: mix.dilution)
                        }
                        percent("压感 → 水分", "Pressure → Dilution", mix.dilution) {
                            model.setBrushPressureMix(colorLoad: mix.colorLoad, blending: mix.blending, dilution: $0)
                        }
                    } else {
                        percent(
                            mix.custom ? "轻压混色 · 自定义" : "轻压混色",
                            mix.custom ? "Pressure Mix · Custom" : "Pressure Mix",
                            mix.strength, model.setBrushPressureMixSimple
                        )
                        .help(L10n.pick(isZh, "轻压时减少上色并增加混色和水分。调整此项会联动三项压感设置。", "Use less paint and pick up more color at light pressure. Editing links all three pressure settings."))
                    }
                }
                if wetMixPro {
                    if snap.tool == "watercolor" {
                        percent("湿边沉淀", "Wet Edge", snap.watercolorWetEdge, model.setWatercolorWetEdge)
                    }
                    Toggle(
                        L10n.pick(isZh, "保持不透明度", "Keep Opacity"),
                        isOn: Binding(
                            get: { snap.brushKeepOpacity },
                            set: { model.setBrushKeepOpacity($0) }
                        )
                    )
                    Toggle(
                        L10n.pick(isZh, "采样所有可见图层", "Sample visible layers"),
                        isOn: Binding(
                            get: { snap.smudgeSampleAllLayers },
                            set: { model.setSmudgeSampleAllLayers($0) }
                        )
                    )
                    if snap.brushPigmentMix > 0.0001 {
                        percent("光学亮度保持", "Pigment Luminance", snap.brushPigmentLuminancePreserve, model.setBrushPigmentLuminancePreserve)
                    }
                    DisclosureGroup(L10n.pick(isZh, "水彩物理 (纸面扩散)", "Watercolor Physics")) {
                        VStack(alignment: .leading, spacing: MacSpacing.xs) {
                            percent("含水量", "Water Amount", snap.brushWaterAmount, model.setBrushWaterAmount)
                            percent("纸面扩散", "Water Diffusion", snap.brushWaterDiffusion, model.setBrushWaterDiffusion)
                            percent("纸纹沉淀", "Paper Granulation", snap.brushGranulation, model.setBrushGranulation)
                            percent("水痕回流", "Backrun", snap.brushBackrunStrength, model.setBrushBackrunStrength)
                        }
                        .padding(.top, MacSpacing.xxs)
                    }
                }
            }
        }
        .toggleStyle(.switch)
        .controlSize(.small)
        .font(MacTypography.caption)
    }

    private func brushControls(_ snap: MacStudioSnapshot, isZh: Bool) -> some View {
        VStack(alignment: .leading, spacing: 14) {
            BrushSizePresetDotsGrid(
                currentDiameter: Double(snap.brushRadius * 2.0),
                isZh: isZh
            ) { diameter in
                model.setBrushRadius(Float(diameter * 0.5))
            }

            Divider()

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

            DisclosureGroup(L10n.pick(isZh, "笔刷架", "Brush Shelf"), isExpanded: $builtinPresetsExpanded) {
                Sai2BrushShelfView(model: model)
                    .padding(.top, MacSpacing.xs)
            }
            .font(MacTypography.sectionHeader)

            Divider()

            VStack(alignment: .leading, spacing: 10) {
                let isCompact = snap.sai2CompactBrushPanel ?? false
                HStack(spacing: MacSpacing.xs) {
                    Text(L10n.pick(isZh, "笔触参数", "Stroke Parameters"))
                        .font(MacTypography.sectionHeader)
                        .foregroundStyle(.secondary)
                    Spacer(minLength: 4)
                    Button {
                        model.resetActiveBrushToDefault()
                    } label: {
                        Image(systemName: "arrow.counterclockwise")
                            .font(.system(size: 11))
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                    .help(L10n.pick(isZh, "重置笔刷默认参数", "Reset brush to defaults"))
                    .accessibilityLabel(L10n.pick(isZh, "重置笔刷", "Reset Brush"))

                    Button {
                        model.setSai2CompactBrushPanel(!isCompact)
                    } label: {
                        Text(isCompact ? L10n.pick(isZh, "SAI2 精简", "SAI2 Compact") : L10n.pick(isZh, "完整", "Full"))
                            .font(.system(size: 10, weight: .medium))
                    }
                    .buttonStyle(.bordered)
                    .tint(isCompact ? .accentColor : nil)
                    .controlSize(.mini)
                    .accessibilityLabel(L10n.pick(isZh, "切换 SAI2 精简笔刷面板", "Toggle SAI2 Compact Brush Panel"))
                }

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
                    title: L10n.pick(isZh, "不透明度", "Opacity"),
                    value: Double(snap.brushOpacity * 100.0),
                    range: 1...100,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.setBrushOpacity(Float(next / 100.0))
                }

                if !isCompact {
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

                if isCompact && ["pen", "pencil", "marker", "watercolor", "airbrush", "smudge"].contains(snap.tool) {
                    Divider()
                    wetMixingControls(snap, isZh: isZh, compactOnly: true)
                    if snap.tool != "smudge" {
                        paperTextureControls(snap, isZh: isZh)
                    }
                }

                VStack(alignment: .leading, spacing: MacSpacing.xs) {
                    HStack(spacing: MacSpacing.xs) {
                        Text(StabilizerDisplay.modeLabel(for: snap.stabilizerLevel, isZh: isZh))
                            .font(MacTypography.captionMedium)
                            .foregroundStyle(.secondary)
                        Spacer()
                        Text(snap.stabilizerLabel)
                            .font(MacTypography.monoValue)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(Color.accentColor.opacity(0.14), in: Capsule())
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

                    HStack(spacing: 4) {
                        ForEach(StabilizerDisplay.quickLevels, id: \.self) { lvl in
                            let selected = snap.stabilizerLevel == lvl
                            Button(StabilizerDisplay.label(for: lvl)) {
                                model.setStabilizerLevel(lvl)
                            }
                            .buttonStyle(.bordered)
                            .tint(selected ? .accentColor : nil)
                            .controlSize(.mini)
                        }
                    }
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

            if !(snap.sai2CompactBrushPanel ?? false) && (snap.tool == "watercolor" || snap.tool == "smudge") {
                wetMixingControls(snap, isZh: isZh)
                Divider()
            }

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
                        Text(L10n.pick(isZh, "星散斑点", "Speckle")).tag("speckle")
                        Text(L10n.pick(isZh, "粗糙炭笔", "Charcoal Rough")).tag("charcoal_rough")
                    }
                    .controlSize(.small)

                    paperTextureControls(snap, isZh: isZh)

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
                        if snap.tool != "watercolor" && snap.tool != "smudge" {
                            wetMixingControls(snap, isZh: isZh)
                        }

                        DisclosureGroup(L10n.pick(isZh, "厚涂浮雕 (油画/刮刀)", "Impasto Relief")) {
                            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "厚涂堆积", "Impasto Depth"),
                                    value: Double(snap.brushImpastoDepth * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushImpastoDepth(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "颜料光泽", "Paint Gloss"),
                                    value: Double(snap.brushImpastoGloss * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushImpastoGloss(Float($0 / 100.0)) }
                            }
                            .padding(.top, MacSpacing.xxs)
                        }
                        .font(MacTypography.caption)

                        DisclosureGroup(L10n.pick(isZh, "色彩动力学", "Color Dynamics")) {
                            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "色相抖动", "Hue Jitter"),
                                    value: Double(snap.brushHueJitter * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushHueJitter(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "饱和度抖动", "Saturation Jitter"),
                                    value: Double(snap.brushSaturationJitter * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushSaturationJitter(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "明度抖动", "Lightness Jitter"),
                                    value: Double(snap.brushLightnessJitter * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushLightnessJitter(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "前背景色抖动", "FG/BG Mix Jitter"),
                                    value: Double(snap.brushFgBgJitter * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushFgBgJitter(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "压感色彩偏移", "Pressure Color Shift"),
                                    value: Double(snap.brushColorPressureShift * 100.0),
                                    range: -100...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushColorPressureShift(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "速度色彩偏移", "Velocity Color Shift"),
                                    value: Double(snap.brushColorVelocityShift * 100.0),
                                    range: -100...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushColorVelocityShift(Float($0 / 100.0)) }
                            }
                            .padding(.top, MacSpacing.xxs)
                        }
                        .font(MacTypography.caption)

                        DisclosureGroup(L10n.pick(isZh, "双笔刷", "Dual Brush")) {
                            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                                Picker(
                                    L10n.pick(isZh, "副笔尖", "Secondary Tip"),
                                    selection: Binding(
                                        get: { snap.brushDualTipId ?? "" },
                                        set: { model.setBrushDualTipId($0.isEmpty ? nil : $0) }
                                    )
                                ) {
                                    Text(L10n.pick(isZh, "无", "None")).tag("")
                                    Text(L10n.pick(isZh, "刚毛", "Bristle")).tag("bristle")
                                    Text(L10n.pick(isZh, "平头刚毛", "Flat Bristle")).tag("flat_bristle")
                                    Text(L10n.pick(isZh, "星散斑点", "Speckle")).tag("speckle")
                                    Text(L10n.pick(isZh, "粗糙炭笔", "Charcoal Rough")).tag("charcoal_rough")
                                    ForEach(
                                        snap.customTips.filter {
                                            !["bristle", "flat_bristle", "speckle", "charcoal_rough"]
                                                .contains($0.id)
                                        }
                                    ) { tip in
                                        Text(tip.name).tag(tip.id)
                                    }
                                    if let activeId = snap.brushDualTipId,
                                       !activeId.isEmpty,
                                       !["bristle", "flat_bristle", "speckle", "charcoal_rough"]
                                        .contains(activeId),
                                       !snap.customTips.contains(where: { $0.id == activeId })
                                    {
                                        Text(activeId).tag(activeId)
                                    }
                                }
                                .controlSize(.small)

                                Picker(
                                    L10n.pick(isZh, "混合模式", "Blend Mode"),
                                    selection: Binding(
                                        get: { snap.brushDualTipBlend },
                                        set: { model.setBrushDualTipBlend($0) }
                                    )
                                ) {
                                    Text(L10n.pick(isZh, "正片叠底", "Multiply")).tag("multiply")
                                    Text(L10n.pick(isZh, "减去", "Subtract")).tag("subtract")
                                    Text(L10n.pick(isZh, "取暗", "Min")).tag("min")
                                    Text(L10n.pick(isZh, "叠加", "Overlay")).tag("overlay")
                                }
                                .controlSize(.small)

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "双笔刷强度", "Dual Strength"),
                                    value: Double(snap.brushDualTipStrength * 100.0),
                                    range: 0...100,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushDualTipStrength(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "副笔尖缩放", "Dual Scale"),
                                    value: Double(snap.brushDualTipScale),
                                    range: 0.1...4.0,
                                    unit: "x",
                                    isZh: isZh
                                ) { model.setBrushDualTipScale(Float($0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "副笔尖散射", "Dual Scatter"),
                                    value: Double(snap.brushDualTipScatter * 100.0),
                                    range: 0...200,
                                    unit: "%",
                                    isZh: isZh
                                ) { model.setBrushDualTipScatter(Float($0 / 100.0)) }

                                ScrubbableSliderRow(
                                    title: L10n.pick(isZh, "副笔尖旋转", "Dual Rotation"),
                                    value: Double(snap.brushDualTipRotation) * 180.0 / Double.pi,
                                    range: -180...180,
                                    unit: "°",
                                    isZh: isZh
                                ) { model.setBrushDualTipRotation(Float($0 * Double.pi / 180.0)) }
                            }
                            .padding(.top, MacSpacing.xxs)
                        }
                        .font(MacTypography.caption)
                    }
                }
                .padding(.top, MacSpacing.xs)
            }
            .font(MacTypography.sectionHeader)

            DisclosureGroup(L10n.pick(isZh, "自定义笔刷预设", "Brush Presets")) {
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    LazyVGrid(columns: columns, spacing: MacSpacing.xs) {
                        Button {
                            model.saveCustomBrushPreset()
                        } label: {
                            Label(L10n.pick(isZh, "存为预设", "Save Preset"), systemImage: "plus")
                                .font(MacTypography.caption)
                                .frame(maxWidth: .infinity)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "导入笔刷…", "Import Brush…")) {
                            model.presentImportBrushPanel()
                        }
                        .font(MacTypography.caption)
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "SAI2 目录…", "SAI2 Folder…")) {
                            model.presentImportSai2FolderPanel()
                        }
                        .font(MacTypography.caption)
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "笔刷市场…", "Marketplace…")) {
                            model.showBrushMarketplaceSheet = true
                        }
                        .font(MacTypography.caption)
                        .buttonStyle(.bordered)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "导出…", "Export…")) {
                            model.presentExportBrushPanel()
                        }
                        .font(MacTypography.caption)
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                    }

                    if snap.customPresets.isEmpty {
                        Text(L10n.pick(isZh, "暂无自定义预设，可点击存为预设，或导入 .saierbrush / .saierbrushes / .abr / SAI2 目录。", "No custom presets yet. Save current or import .saierbrush / .saierbrushes / .abr / SAI2."))
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                    } else {
                        let indexed = Array(snap.customPresets.enumerated())
                        let groupedOrder: [String?] = indexed.reduce(into: [String?]()) { order, pair in
                            if !order.contains(pair.element.group) {
                                order.append(pair.element.group)
                            }
                        }
                        ForEach(groupedOrder, id: \.self) { groupKey in
                            let groupItems = Array(snap.customPresets.filter { $0.group == groupKey }.enumerated())
                            VStack(alignment: .leading, spacing: MacSpacing.xxs) {
                                Text(groupKey ?? L10n.pick(isZh, "未分组", "Ungrouped"))
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(.secondary)
                                    .padding(.top, 2)

                                ForEach(groupItems, id: \.element.id) { groupPos, preset in
                                    let isCurrent = snap.activeCustomPresetId == preset.id
                                    HStack(spacing: 3) {
                                        Button {
                                            model.selectCustomBrushPreset(preset.id)
                                            renamePresetTargetId = preset.id
                                            renamePresetText = preset.name
                                        } label: {
                                            HStack(spacing: 4) {
                                                Text(preset.name)
                                                    .font(isCurrent ? MacTypography.captionMedium : MacTypography.caption)
                                                    .lineLimit(1)
                                                if preset.binaryMode {
                                                    Text(L10n.pick(isZh, "二值", "AA-Off"))
                                                        .font(.system(size: 8.5, weight: .medium))
                                                        .padding(.horizontal, 4)
                                                        .padding(.vertical, 1)
                                                        .background(Color.accentColor.opacity(0.14), in: Capsule())
                                                }
                                                Spacer(minLength: 2)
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
                                        .contextMenu {
                                            Button(L10n.pick(isZh, "复制预设", "Duplicate")) {
                                                model.duplicateCustomBrushPreset(preset.id)
                                            }
                                            Button(L10n.pick(isZh, "上移", "Move Up")) {
                                                model.reorderCustomBrushPreset(preset.id, delta: -1)
                                            }
                                            .disabled(groupPos == 0)
                                            Button(L10n.pick(isZh, "下移", "Move Down")) {
                                                model.reorderCustomBrushPreset(preset.id, delta: 1)
                                            }
                                            .disabled(groupPos + 1 >= groupItems.count)
                                            Button(L10n.pick(isZh, "设置分组…", "Set Group…")) {
                                                groupEditPresetId = preset.id
                                                groupEditText = preset.group ?? ""
                                            }
                                            Divider()
                                            Button(role: .destructive) {
                                                model.deleteCustomBrushPreset(preset.id)
                                            } label: {
                                                Text(L10n.pick(isZh, "删除", "Delete"))
                                            }
                                        }

                                        Button {
                                            model.reorderCustomBrushPreset(preset.id, delta: -1)
                                        } label: {
                                            Image(systemName: "chevron.up")
                                                .font(.system(size: 9))
                                        }
                                        .buttonStyle(.borderless)
                                        .disabled(groupPos == 0)

                                        Button {
                                            model.reorderCustomBrushPreset(preset.id, delta: 1)
                                        } label: {
                                            Image(systemName: "chevron.down")
                                                .font(.system(size: 9))
                                        }
                                        .buttonStyle(.borderless)
                                        .disabled(groupPos + 1 >= groupItems.count)

                                        Button {
                                            model.duplicateCustomBrushPreset(preset.id)
                                        } label: {
                                            Image(systemName: "doc.on.doc")
                                                .font(.system(size: 9.5))
                                        }
                                        .buttonStyle(.borderless)
                                        .help(L10n.pick(isZh, "复制预设", "Duplicate"))

                                        Button {
                                            groupEditPresetId = preset.id
                                            groupEditText = preset.group ?? ""
                                        } label: {
                                            Image(systemName: "folder")
                                                .font(.system(size: 9.5))
                                        }
                                        .buttonStyle(.borderless)
                                        .help(L10n.pick(isZh, "编辑分组", "Edit Group"))

                                        Button(role: .destructive) {
                                            model.deleteCustomBrushPreset(preset.id)
                                        } label: {
                                            Image(systemName: "trash")
                                                .font(.system(size: 10))
                                                .foregroundStyle(.secondary)
                                        }
                                        .buttonStyle(.borderless)
                                        .accessibilityLabel(L10n.pick(isZh, "删除预设 \(preset.name)", "Delete preset \(preset.name)"))
                                    }
                                }
                            }
                        }

                        if let activeId = snap.activeCustomPresetId,
                           let activePreset = snap.customPresets.first(where: { $0.id == activeId })
                        {
                            HStack(spacing: MacSpacing.xs) {
                                TextField(
                                    L10n.pick(isZh, "重命名预设", "Rename preset"),
                                    text: $renamePresetText
                                )
                                .textFieldStyle(.roundedBorder)
                                .controlSize(.small)
                                .onAppear {
                                    if renamePresetTargetId != activeId {
                                        renamePresetTargetId = activeId
                                        renamePresetText = activePreset.name
                                    }
                                }
                                .onChange(of: snap.activeCustomPresetId) { _, nextId in
                                    if let nextId, let found = snap.customPresets.first(where: { $0.id == nextId }) {
                                        renamePresetTargetId = nextId
                                        renamePresetText = found.name
                                    }
                                }

                                Button(L10n.pick(isZh, "改名", "Rename")) {
                                    model.renameCustomBrushPreset(activeId, name: renamePresetText)
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)
                            }
                            .padding(.top, 4)
                        }

                        if let editingGroupId = groupEditPresetId,
                           snap.customPresets.contains(where: { $0.id == editingGroupId })
                        {
                            HStack(spacing: MacSpacing.xs) {
                                TextField(
                                    L10n.pick(isZh, "分组名称（留空移至未分组）", "Group name (blank = none)"),
                                    text: $groupEditText
                                )
                                .textFieldStyle(.roundedBorder)
                                .controlSize(.small)

                                Button(L10n.pick(isZh, "设分组", "Group")) {
                                    model.setCustomBrushPresetGroup(editingGroupId, group: groupEditText.isEmpty ? nil : groupEditText)
                                    groupEditPresetId = nil
                                }
                                .buttonStyle(.bordered)
                                .controlSize(.small)

                                Button(L10n.pick(isZh, "取消", "Cancel")) {
                                    groupEditPresetId = nil
                                }
                                .buttonStyle(.borderless)
                                .controlSize(.small)
                            }
                            .padding(.top, 2)
                        }
                    }
                }
                .padding(.top, MacSpacing.xs)
            }
            .font(MacTypography.sectionHeader)
        }
    }
}

private struct Sai2BrushShelfView: View {
    var model: StudioModel

    @State private var activeTab = "classic"
    @State private var measuredWidth: CGFloat = 216
    @State private var dragShelfHeight: CGFloat? = nil
    @State private var dragStartHeight: CGFloat? = nil
    @State private var resizeHandleHovered = false
    @State private var targetedSlot: Int? = nil
    @State private var targetedTabId: String? = nil
    @State private var lastSyncedBuiltin: String? = nil
    @State private var lastSyncedCustom: String? = nil
    @State private var pendingSelectNewestTab = false
    @State private var showTabAlert = false
    @State private var editingTabId: String? = nil
    @State private var editingTabName = ""

    private static let minShelfHeight: CGFloat = 76
    private static let maxShelfHeight: CGFloat = 420
    private static let defaultShelfHeight: CGFloat = 128
    private static let cellHeight: CGFloat = 44
    private static let gridGap: CGFloat = 3
    private static let minCellWidth: CGFloat = 58
    private static let maxSlots = 256
    private static let maxTabs = 16

    private enum BrushSlotRef: Equatable {
        case builtin(String)
        case custom(String)

        var canonical: String {
            switch self {
            case .builtin(let id): return "builtin:\(id)"
            case .custom(let id): return "custom:\(id)"
            }
        }
    }

    private typealias Preset = (id: String, zh: String, en: String, symbol: String)
    private static let builtinGroups: [(key: String, shortZh: String, shortEn: String, presets: [Preset])] = [
        ("classic", "经典", "Classic", [
            ("sai_gpen", "赛璐璐 G 笔", "Cel G-Pen", "scribble.variable"),
            ("sai2_pencil", "SAI2 铅笔", "SAI2 Pencil", "pencil"),
            ("sai2_watercolor", "压感水彩", "Pressure Watercolor", "drop.fill"),
            ("sai_watercolor_blend", "柔边水彩混色", "Soft Blend", "drop.halffull"),
            ("sai2_marker", "SAI2 马克笔", "SAI2 Marker", "highlighter"),
            ("sai2_airbrush", "SAI2 喷枪", "SAI2 Airbrush", "aqi.medium"),
            ("sai2_blur", "SAI2 模糊笔", "SAI2 Blur", "circle.dotted"),
            ("binary_pen", "二值笔", "Binary Pen", "square.grid.2x2.fill"),
        ]),
        ("sketch", "线稿", "Sketch", [
            ("sketch_pencil", "软铅起稿笔", "Soft Sketch Pencil", "pencil.line"),
            ("sai_gpen", "赛璐璐 G 笔", "Cel G-Pen", "scribble.variable"),
            ("charcoal", "炭笔", "Charcoal", "paintbrush.pointed"),
            ("crayon", "蜡笔", "Crayon", "pencil.tip"),
        ]),
        ("watercolor", "水彩", "Water", [
            ("sai2_watercolor", "压感水彩", "Pressure Watercolor", "drop.fill"),
            ("sai_watercolor_blend", "柔边水彩混色", "Soft Blend", "drop.halffull"),
            ("watercolor", "纸纹水彩", "Watercolor", "drop"),
            ("pigment_watercolor", "光学水彩", "Pigment Watercolor", "drop.circle"),
            ("wet_watercolor", "湿水彩晕染", "Wet Watercolor", "humidity"),
        ]),
        ("impasto", "厚涂", "Paint", [
            ("square_gouache", "方头水粉", "Square Gouache", "rectangle.fill"),
            ("pigment_oil", "光学油画", "Pigment Oil", "paintbrush.fill"),
            ("impasto_oil", "厚涂油画", "Impasto Oil", "paintbrush.pointed.fill"),
            ("palette_knife", "油画刮刀", "Palette Knife", "skew"),
            ("bristle", "鬃毛刷", "Bristle", "line.3.horizontal"),
            ("flat_bristle", "扁头鬃毛刷", "Flat Bristle", "rectangle.split.3x1"),
        ]),
        ("effects", "特效", "FX", [
            ("dry_ink_brush", "枯笔飞白", "Dry Ink Brush", "scribble"),
            ("dual_chalk", "双笔刷粉笔", "Dual Chalk", "sparkles"),
            ("foliage_dynamics", "彩叶动力学", "Foliage", "leaf.fill"),
        ]),
        ("custom", "自定", "Custom", []),
    ]

    private static let allBuiltinPresets: [Preset] = {
        var seen = Set<String>()
        var result: [Preset] = []
        for group in builtinGroups {
            for preset in group.presets where seen.insert(preset.id).inserted {
                result.append(preset)
            }
        }
        return result
    }()

    private static func findBuiltinPreset(_ id: String) -> Preset? {
        allBuiltinPresets.first(where: { $0.id == id })
    }

    private static func defaultTabs(isZh: Bool) -> [MacBrushShelfTab] {
        builtinGroups.map {
            MacBrushShelfTab(id: $0.key, name: L10n.pick(isZh, $0.shortZh, $0.shortEn))
        }
    }

    private static func parseBrushSlotRef(tabId: String, raw: String) -> BrushSlotRef {
        if raw.hasPrefix("builtin:") {
            return .builtin(String(raw.dropFirst("builtin:".count)))
        }
        if raw.hasPrefix("custom:") {
            return .custom(String(raw.dropFirst("custom:".count)))
        }
        if tabId == "custom" {
            return .custom(raw)
        }
        if findBuiltinPreset(raw) != nil {
            return .builtin(raw)
        }
        return .custom(raw)
    }

    private static func defaultSlotsForTab(tabId: String, customPresets: [MacCustomBrushPreset]) -> [String?] {
        if tabId == "custom" {
            return customPresets.map { Optional("custom:\($0.id)") }
        }
        if let group = builtinGroups.first(where: { $0.key == tabId }) {
            return group.presets.map { Optional("builtin:\($0.id)") }
        }
        return []
    }

    private static func resolvedSlots(
        tabId: String,
        snap: MacStudioSnapshot
    ) -> [String?] {
        if let saved = snap.brushShelfSlots?[tabId] {
            return saved
        }
        return defaultSlotsForTab(tabId: tabId, customPresets: snap.customPresets)
    }

    private var adaptiveColumns: Int {
        guard measuredWidth.isFinite, measuredWidth > 0 else { return 2 }
        let raw = Int(floor((measuredWidth + Self.gridGap) / (Self.minCellWidth + Self.gridGap)))
        return min(6, max(2, raw))
    }

    private func displaySlotCount(resolvedLen: Int, cols: Int, shelfHeight: CGFloat) -> Int {
        let safeCols = max(1, cols)
        let occupiedRows = resolvedLen <= 0 ? 1 : (resolvedLen + safeCols - 1) / safeCols
        let step = max(1, Self.cellHeight + Self.gridGap)
        let visibleRows = max(1, Int(ceil((shelfHeight + Self.gridGap) / step)))
        let totalRows = max(3, max(occupiedRows + 1, visibleRows))
        return min(Self.maxSlots, totalRows * safeCols)
    }

    private func parseDragPayload(_ payload: String) -> (tab: String, slot: Int, brushRef: String?)? {
        let parts = payload.split(separator: ":", maxSplits: 3, omittingEmptySubsequences: false)
        guard parts.count >= 3,
              parts[0] == "saier-brush-slot",
              let slot = Int(parts[2])
        else {
            return nil
        }
        let ref = parts.count >= 4 && !parts[3].isEmpty ? String(parts[3]) : nil
        return (String(parts[1]), slot, ref)
    }

    private func parseDragSlot(_ payload: String, expectedTab: String) -> Int? {
        guard let parsed = parseDragPayload(payload), parsed.tab == expectedTab else {
            return nil
        }
        return parsed.slot
    }

    @ViewBuilder
    private func addToTabMenu(
        tabs: [MacBrushShelfTab],
        activeTab: String,
        brushRef: String,
        isZh: Bool
    ) -> some View {
        let targets = tabs.filter { $0.id != activeTab }
        if !targets.isEmpty {
            Menu(L10n.pick(isZh, "添加到标签页", "Add to Tab")) {
                ForEach(targets) { target in
                    Button(target.name) {
                        model.addBrushToShelfTab(tab: target.id, brushRef: brushRef, slot: nil)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func placeExistingBrushMenu(
        activeTab: String,
        slotIdx: Int,
        customPresets: [MacCustomBrushPreset],
        isZh: Bool
    ) -> some View {
        Menu(L10n.pick(isZh, "放入现有笔刷", "Place Existing Brush")) {
            ForEach(Self.builtinGroups.filter { !$0.presets.isEmpty }, id: \.key) { group in
                Menu(L10n.pick(isZh, group.shortZh, group.shortEn)) {
                    ForEach(group.presets, id: \.id) { preset in
                        Button(L10n.pick(isZh, preset.zh, preset.en)) {
                            model.addBrushToShelfTab(
                                tab: activeTab,
                                brushRef: "builtin:\(preset.id)",
                                slot: slotIdx
                            )
                        }
                    }
                }
            }
            if !customPresets.isEmpty {
                Divider()
                Menu(L10n.pick(isZh, "自定义笔刷", "Custom Brushes")) {
                    ForEach(customPresets) { preset in
                        Button(preset.name) {
                            model.addBrushToShelfTab(
                                tab: activeTab,
                                brushRef: "custom:\(preset.id)",
                                slot: slotIdx
                            )
                        }
                    }
                }
            }
        }
    }

    private func syncActiveTab(
        for targetRef: BrushSlotRef,
        tabs: [MacBrushShelfTab],
        snap: MacStudioSnapshot
    ) {
        let current = tabs.contains(where: { $0.id == activeTab }) ? activeTab : (tabs.first?.id ?? "classic")
        let currentSlots = Self.resolvedSlots(tabId: current, snap: snap)
        if currentSlots.compactMap({ $0 }).contains(where: {
            Self.parseBrushSlotRef(tabId: current, raw: $0) == targetRef
        }) {
            return
        }
        if let match = tabs.first(where: { tab in
            let slots = Self.resolvedSlots(tabId: tab.id, snap: snap)
            return slots.compactMap({ $0 }).contains(where: {
                Self.parseBrushSlotRef(tabId: tab.id, raw: $0) == targetRef
            })
        }) {
            activeTab = match.id
        }
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let resolvedTabs: [MacBrushShelfTab] = {
            if let serverTabs = snap.brushShelfTabs, !serverTabs.isEmpty {
                return serverTabs
            }
            return Self.defaultTabs(isZh: isZh)
        }()
        let effectiveActiveTab = resolvedTabs.contains(where: { $0.id == activeTab })
            ? activeTab
            : (resolvedTabs.first?.id ?? "classic")
        let isBuiltinTab = Self.builtinGroups.contains(where: { $0.key == effectiveActiveTab })
        let shelfHeight = min(
            Self.maxShelfHeight,
            max(Self.minShelfHeight, dragShelfHeight ?? CGFloat(snap.workspaceLayout.resolvedBrushShelfHeight))
        )
        let currentSlots = Self.resolvedSlots(tabId: effectiveActiveTab, snap: snap)
        let cols = adaptiveColumns
        let totalSlots = displaySlotCount(resolvedLen: currentSlots.count, cols: cols, shelfHeight: shelfHeight)
        let gridCols = Array(repeating: GridItem(.flexible(minimum: 48), spacing: Self.gridGap), count: cols)

        VStack(alignment: .leading, spacing: 4) {
            HStack(spacing: 2) {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 2) {
                        ForEach(Array(resolvedTabs.enumerated()), id: \.element.id) { idx, tab in
                            let selected = tab.id == effectiveActiveTab
                            let isDropTargeted = targetedTabId == tab.id
                            Button {
                                activeTab = tab.id
                            } label: {
                                Text(tab.name)
                                    .font(.system(size: 10, weight: selected ? .semibold : .regular))
                                    .lineLimit(1)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 3)
                                    .background(
                                        RoundedRectangle(cornerRadius: 4, style: .continuous)
                                            .fill(
                                                isDropTargeted
                                                    ? Color.accentColor.opacity(0.28)
                                                    : (selected ? Color.accentColor.opacity(0.18) : Color.clear)
                                            )
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: 4, style: .continuous)
                                            .strokeBorder(
                                                isDropTargeted ? Color.accentColor : .clear,
                                                lineWidth: 1
                                            )
                                    )
                                    .foregroundStyle(selected || isDropTargeted ? Color.accentColor : .secondary)
                            }
                            .buttonStyle(.plain)
                            .dropDestination(for: String.self) { items, _ in
                                guard let payload = items.first,
                                      let parsed = parseDragPayload(payload),
                                      let brushRef = parsed.brushRef,
                                      parsed.tab != tab.id
                                else {
                                    return false
                                }
                                model.addBrushToShelfTab(tab: tab.id, brushRef: brushRef, slot: nil)
                                return true
                            } isTargeted: { targeted in
                                targetedTabId = targeted ? tab.id : (targetedTabId == tab.id ? nil : targetedTabId)
                            }
                            .contextMenu {
                                Button(L10n.pick(isZh, "重命名…", "Rename…")) {
                                    editingTabId = tab.id
                                    editingTabName = tab.name
                                    showTabAlert = true
                                }
                                Button(L10n.pick(isZh, "向左移动", "Move Left")) {
                                    model.reorderBrushShelfTab(tab.id, delta: -1)
                                }
                                .disabled(idx == 0)
                                Button(L10n.pick(isZh, "向右移动", "Move Right")) {
                                    model.reorderBrushShelfTab(tab.id, delta: 1)
                                }
                                .disabled(idx + 1 >= resolvedTabs.count)
                                Divider()
                                Button(L10n.pick(isZh, "紧缩空位", "Compact Gaps")) {
                                    model.compactBrushShelfTab(tab.id)
                                }
                                Button(
                                    Self.builtinGroups.contains(where: { $0.key == tab.id })
                                        ? L10n.pick(isZh, "重置排列", "Reset Tab Layout")
                                        : L10n.pick(isZh, "清空标签页", "Clear Tab")
                                ) {
                                    model.resetBrushShelfTab(tab.id)
                                }
                                Divider()
                                Button(role: .destructive) {
                                    model.deleteBrushShelfTab(tab.id)
                                } label: {
                                    Text(L10n.pick(isZh, "删除标签页", "Delete Tab"))
                                }
                                .disabled(resolvedTabs.count <= 1)
                                Button(L10n.pick(isZh, "恢复默认笔刷标签页", "Reset All Default Tabs")) {
                                    model.resetAllBrushShelfTabs()
                                }
                            }
                        }
                    }
                }

                Button {
                    editingTabId = nil
                    editingTabName = ""
                    showTabAlert = true
                } label: {
                    Image(systemName: "plus")
                        .font(.system(size: 10, weight: .semibold))
                        .frame(width: 20, height: 20)
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .disabled(resolvedTabs.count >= Self.maxTabs)
                .help(L10n.pick(isZh, "新建笔刷标签页", "New Brush Tab"))
                .accessibilityLabel(L10n.pick(isZh, "新建笔刷标签页", "New Brush Tab"))
            }
            .padding(2)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Color.primary.opacity(0.05))
            )

            ScrollView(.vertical, showsIndicators: true) {
                LazyVGrid(columns: gridCols, spacing: Self.gridGap) {
                    ForEach(0..<totalSlots, id: \.self) { slotIdx in
                        let rawSlot = slotIdx < currentSlots.count ? currentSlots[slotIdx] : nil
                        let parsedRef = rawSlot.map { Self.parseBrushSlotRef(tabId: effectiveActiveTab, raw: $0) }
                        let builtin: Preset? = {
                            if case .builtin(let id) = parsedRef {
                                return Self.findBuiltinPreset(id)
                            }
                            return nil
                        }()
                        let custom: MacCustomBrushPreset? = {
                            if case .custom(let id) = parsedRef {
                                return snap.customPresets.first(where: { $0.id == id })
                            }
                            return nil
                        }()
                        let isTargeted = targetedSlot == slotIdx

                        if let builtin {
                            let label = L10n.pick(isZh, builtin.zh, builtin.en)
                            let selected = snap.activeCustomPresetId == nil && snap.activeBuiltinPresetId == builtin.id
                            let brushRef = BrushSlotRef.builtin(builtin.id).canonical
                            ZStack {
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .fill(selected ? Color.accentColor.opacity(0.18) : Color.primary.opacity(0.05))
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(
                                        isTargeted ? Color.accentColor : (selected ? Color.accentColor.opacity(0.65) : Color.primary.opacity(0.12)),
                                        lineWidth: isTargeted ? 1.5 : 0.75
                                    )
                                VStack(spacing: 0) {
                                    HStack {
                                        Text(label)
                                            .font(.system(size: 10, weight: selected ? .semibold : .regular))
                                            .lineLimit(1)
                                            .truncationMode(.tail)
                                        Spacer(minLength: 0)
                                    }
                                    Spacer(minLength: 0)
                                    HStack {
                                        Spacer(minLength: 0)
                                        Image(systemName: builtin.symbol)
                                            .font(.system(size: 12))
                                            .foregroundStyle(selected ? Color.accentColor : .secondary)
                                    }
                                }
                                .padding(4)
                            }
                            .frame(height: Self.cellHeight)
                            .contentShape(Rectangle())
                            .onTapGesture {
                                model.selectBuiltinBrushPreset(builtin.id)
                            }
                            .draggable("saier-brush-slot:\(effectiveActiveTab):\(slotIdx):\(brushRef)")
                            .dropDestination(for: String.self) { items, _ in
                                guard let payload = items.first,
                                      let fromSlot = parseDragSlot(payload, expectedTab: effectiveActiveTab),
                                      fromSlot != slotIdx
                                else {
                                    return false
                                }
                                model.moveBrushShelfSlot(tab: effectiveActiveTab, fromSlot: fromSlot, toSlot: slotIdx)
                                return true
                            } isTargeted: { targeted in
                                targetedSlot = targeted ? slotIdx : (targetedSlot == slotIdx ? nil : targetedSlot)
                            }
                            .help(label)
                            .contextMenu {
                                Button(L10n.pick(isZh, "启用此笔刷", "Select")) {
                                    model.selectBuiltinBrushPreset(builtin.id)
                                }
                                Button(L10n.pick(isZh, "存为自定义预设", "Save as Custom Preset")) {
                                    model.saveCustomBrushPreset()
                                }
                                Button(L10n.pick(isZh, "重置默认参数", "Reset Defaults")) {
                                    model.resetActiveBrushToDefault()
                                }
                                addToTabMenu(tabs: resolvedTabs, activeTab: effectiveActiveTab, brushRef: brushRef, isZh: isZh)
                                Divider()
                                Button(L10n.pick(isZh, "在此前插入空位", "Insert Blank Before")) {
                                    model.insertBrushShelfBlankSlot(tab: effectiveActiveTab, slot: slotIdx)
                                }
                                Button(L10n.pick(isZh, "从此标签页移出", "Remove from Tab")) {
                                    model.removeBrushFromShelfTab(tab: effectiveActiveTab, slot: slotIdx)
                                }
                                Button(L10n.pick(isZh, "紧缩空位", "Compact Gaps")) {
                                    model.compactBrushShelfTab(effectiveActiveTab)
                                }
                                Button(
                                    isBuiltinTab
                                        ? L10n.pick(isZh, "重置排列", "Reset Tab Layout")
                                        : L10n.pick(isZh, "清空标签页", "Clear Tab")
                                ) {
                                    model.resetBrushShelfTab(effectiveActiveTab)
                                }
                            }
                        } else if let custom {
                            let selected = snap.activeCustomPresetId == custom.id
                            let brushRef = BrushSlotRef.custom(custom.id).canonical
                            ZStack {
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .fill(selected ? Color.accentColor.opacity(0.18) : Color.primary.opacity(0.05))
                                RoundedRectangle(cornerRadius: 5, style: .continuous)
                                    .strokeBorder(
                                        isTargeted ? Color.accentColor : (selected ? Color.accentColor.opacity(0.65) : Color.primary.opacity(0.12)),
                                        lineWidth: isTargeted ? 1.5 : 0.75
                                    )
                                VStack(spacing: 0) {
                                    HStack {
                                        Text(custom.name)
                                            .font(.system(size: 10, weight: selected ? .semibold : .regular))
                                            .lineLimit(1)
                                            .truncationMode(.tail)
                                        Spacer(minLength: 0)
                                    }
                                    Spacer(minLength: 0)
                                    HStack {
                                        Spacer(minLength: 0)
                                        Image(systemName: custom.binaryMode ? "square.grid.2x2.fill" : "paintbrush.pointed.fill")
                                            .font(.system(size: 12))
                                            .foregroundStyle(selected ? Color.accentColor : .secondary)
                                    }
                                }
                                .padding(4)
                            }
                            .frame(height: Self.cellHeight)
                            .contentShape(Rectangle())
                            .onTapGesture {
                                model.selectCustomBrushPreset(custom.id)
                            }
                            .draggable("saier-brush-slot:\(effectiveActiveTab):\(slotIdx):\(brushRef)")
                            .dropDestination(for: String.self) { items, _ in
                                guard let payload = items.first,
                                      let fromSlot = parseDragSlot(payload, expectedTab: effectiveActiveTab),
                                      fromSlot != slotIdx
                                else {
                                    return false
                                }
                                model.moveBrushShelfSlot(tab: effectiveActiveTab, fromSlot: fromSlot, toSlot: slotIdx)
                                return true
                            } isTargeted: { targeted in
                                targetedSlot = targeted ? slotIdx : (targetedSlot == slotIdx ? nil : targetedSlot)
                            }
                            .help("\(custom.name) · \(Int((custom.radius * 2).rounded()))px")
                            .contextMenu {
                                Button(L10n.pick(isZh, "启用此笔刷", "Select")) {
                                    model.selectCustomBrushPreset(custom.id)
                                }
                                Button(L10n.pick(isZh, "复制预设", "Duplicate")) {
                                    model.duplicateCustomBrushPreset(custom.id)
                                }
                                Button(L10n.pick(isZh, "上移", "Move Up")) {
                                    model.reorderCustomBrushPreset(custom.id, delta: -1)
                                }
                                Button(L10n.pick(isZh, "下移", "Move Down")) {
                                    model.reorderCustomBrushPreset(custom.id, delta: 1)
                                }
                                addToTabMenu(tabs: resolvedTabs, activeTab: effectiveActiveTab, brushRef: brushRef, isZh: isZh)
                                Divider()
                                Button(L10n.pick(isZh, "在此前插入空位", "Insert Blank Before")) {
                                    model.insertBrushShelfBlankSlot(tab: effectiveActiveTab, slot: slotIdx)
                                }
                                Button(L10n.pick(isZh, "从此标签页移出", "Remove from Tab")) {
                                    model.removeBrushFromShelfTab(tab: effectiveActiveTab, slot: slotIdx)
                                }
                                Button(L10n.pick(isZh, "紧缩空位", "Compact Gaps")) {
                                    model.compactBrushShelfTab(effectiveActiveTab)
                                }
                                Button(
                                    isBuiltinTab
                                        ? L10n.pick(isZh, "重置排列", "Reset Tab Layout")
                                        : L10n.pick(isZh, "清空标签页", "Clear Tab")
                                ) {
                                    model.resetBrushShelfTab(effectiveActiveTab)
                                }
                                Divider()
                                Button(role: .destructive) {
                                    model.deleteCustomBrushPreset(custom.id)
                                } label: {
                                    Text(L10n.pick(isZh, "删除预设", "Delete Preset"))
                                }
                            }
                        } else {
                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                .fill(isTargeted ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.02))
                                .overlay(
                                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                                        .strokeBorder(
                                            isTargeted ? Color.accentColor : Color.primary.opacity(0.08),
                                            lineWidth: isTargeted ? 1.5 : 0.75
                                        )
                                )
                                .frame(height: Self.cellHeight)
                                .contentShape(Rectangle())
                                .dropDestination(for: String.self) { items, _ in
                                    guard let payload = items.first,
                                          let fromSlot = parseDragSlot(payload, expectedTab: effectiveActiveTab),
                                          fromSlot != slotIdx
                                    else {
                                        return false
                                    }
                                    model.moveBrushShelfSlot(tab: effectiveActiveTab, fromSlot: fromSlot, toSlot: slotIdx)
                                    return true
                                } isTargeted: { targeted in
                                    targetedSlot = targeted ? slotIdx : (targetedSlot == slotIdx ? nil : targetedSlot)
                                }
                                .contextMenu {
                                    placeExistingBrushMenu(
                                        activeTab: effectiveActiveTab,
                                        slotIdx: slotIdx,
                                        customPresets: snap.customPresets,
                                        isZh: isZh
                                    )
                                    Button(L10n.pick(isZh, "保存当前笔刷至此格", "Save Current Brush Here")) {
                                        model.saveCustomBrushPresetAtSlot(slotIdx, tab: effectiveActiveTab)
                                    }
                                    if slotIdx < currentSlots.count {
                                        Button(L10n.pick(isZh, "移除此空位", "Remove Blank Slot")) {
                                            model.removeBrushShelfBlankSlot(tab: effectiveActiveTab, slot: slotIdx)
                                        }
                                    }
                                    Divider()
                                    Button(L10n.pick(isZh, "紧缩空位", "Compact Gaps")) {
                                        model.compactBrushShelfTab(effectiveActiveTab)
                                    }
                                    Button(
                                        isBuiltinTab
                                            ? L10n.pick(isZh, "重置排列", "Reset Tab Layout")
                                            : L10n.pick(isZh, "清空标签页", "Clear Tab")
                                    ) {
                                        model.resetBrushShelfTab(effectiveActiveTab)
                                    }
                                }
                        }
                    }
                }
                .padding(3)
                .onGeometryChange(for: CGFloat.self) { proxy in
                    proxy.size.width
                } action: { newWidth in
                    measuredWidth = newWidth
                }
            }
            .frame(height: shelfHeight)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(Color.primary.opacity(0.03))
            )
            .overlay(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .strokeBorder(Color.primary.opacity(0.12), lineWidth: 0.75)
            )

            // SAI2-style bottom horizontal resize handle
            ZStack {
                Color.clear
                Capsule()
                    .fill(dragShelfHeight != nil ? Color.accentColor : Color.primary.opacity(0.28))
                    .frame(width: 28, height: 3)
            }
            .frame(maxWidth: .infinity)
            .frame(height: 10)
            .contentShape(Rectangle())
            .onHover { hovering in
                if hovering && !resizeHandleHovered {
                    resizeHandleHovered = true
                    NSCursor.resizeUpDown.push()
                } else if !hovering && resizeHandleHovered {
                    resizeHandleHovered = false
                    NSCursor.pop()
                }
            }
            .onDisappear {
                if resizeHandleHovered {
                    resizeHandleHovered = false
                    NSCursor.pop()
                }
            }
            .gesture(
                DragGesture(minimumDistance: 1)
                    .onChanged { value in
                        let base = dragStartHeight ?? CGFloat(snap.workspaceLayout.resolvedBrushShelfHeight)
                        if dragStartHeight == nil {
                            dragStartHeight = base
                        }
                        dragShelfHeight = min(Self.maxShelfHeight, max(Self.minShelfHeight, base + value.translation.height))
                    }
                    .onEnded { _ in
                        if let finalH = dragShelfHeight {
                            model.setBrushShelfHeight(Float(finalH))
                        }
                        dragShelfHeight = nil
                        dragStartHeight = nil
                    }
            )
            .onTapGesture(count: 2) {
                dragShelfHeight = nil
                dragStartHeight = nil
                model.setBrushShelfHeight(Float(Self.defaultShelfHeight))
            }
            .help(L10n.pick(isZh, "拖拽调整笔刷区高度（双击重置）", "Drag to resize brush shelf height (double-click to reset)"))
        }
        .alert(
            editingTabId == nil
                ? L10n.pick(isZh, "新建笔刷标签页", "New Brush Tab")
                : L10n.pick(isZh, "重命名笔刷标签页", "Rename Brush Tab"),
            isPresented: $showTabAlert
        ) {
            TextField(L10n.pick(isZh, "标签名称", "Tab Name"), text: $editingTabName)
            Button(L10n.pick(isZh, "取消", "Cancel"), role: .cancel) {
                editingTabId = nil
                editingTabName = ""
            }
            Button(editingTabId == nil ? L10n.pick(isZh, "创建", "Create") : L10n.pick(isZh, "保存", "Save")) {
                let trimmed = editingTabName.trimmingCharacters(in: .whitespacesAndNewlines)
                if let tabId = editingTabId {
                    if !trimmed.isEmpty {
                        model.renameBrushShelfTab(tabId, name: trimmed)
                    }
                } else {
                    pendingSelectNewestTab = true
                    model.createBrushShelfTab(trimmed)
                }
                editingTabId = nil
                editingTabName = ""
            }
        }
        .onChange(of: snap.brushShelfTabs) { _, nextTabs in
            if pendingSelectNewestTab, let newest = nextTabs?.last {
                pendingSelectNewestTab = false
                activeTab = newest.id
            } else if let nextTabs, !nextTabs.contains(where: { $0.id == activeTab }), let first = nextTabs.first {
                activeTab = first.id
            }
        }
        .onChange(of: snap.activeCustomPresetId, initial: true) { _, next in
            if next != lastSyncedCustom {
                lastSyncedCustom = next
                if let next {
                    syncActiveTab(for: .custom(next), tabs: resolvedTabs, snap: snap)
                }
            }
        }
        .onChange(of: snap.activeBuiltinPresetId, initial: true) { _, next in
            if next != lastSyncedBuiltin {
                lastSyncedBuiltin = next
                if let next {
                    syncActiveTab(for: .builtin(next), tabs: resolvedTabs, snap: snap)
                }
            }
        }
    }
}

private struct BrushSizePresetDotsGrid: View {
    let currentDiameter: Double
    let isZh: Bool
    let onSelectDiameter: (Double) -> Void

    private let presets: [Double] = [1, 2, 3, 6, 10, 16, 24, 40, 64, 120]
    private let columns = Array(repeating: GridItem(.flexible(), spacing: MacSpacing.xxs), count: 5)

    private var closestPreset: Double? {
        presets.min(by: { abs($0 - currentDiameter) < abs($1 - currentDiameter) })
    }

    private func dotDiameter(for px: Double) -> CGFloat {
        // Log-scaled proportional indicator between 3pt and 20pt.
        let t = (log2(px) - log2(3.0)) / (log2(160.0) - log2(3.0))
        return CGFloat(3.0 + max(0, min(1, t)) * 17.0)
    }

    var body: some View {
        let activePreset = closestPreset
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            HStack {
                Text(L10n.pick(isZh, "笔刷尺寸预设", "Size Presets"))
                    .font(MacTypography.sectionHeader)
                    .foregroundStyle(.secondary)
                Spacer()
                Text("\(Int(currentDiameter.rounded())) px")
                    .font(MacTypography.monoValue)
                    .foregroundStyle(.secondary)
            }

            LazyVGrid(columns: columns, spacing: MacSpacing.xxs) {
                ForEach(presets, id: \.self) { size in
                    let isSelected = activePreset == size && abs(currentDiameter - size) <= max(1.5, size * 0.22)
                    Button {
                        onSelectDiameter(size)
                    } label: {
                        VStack(spacing: 2) {
                            ZStack {
                                Circle()
                                    .fill(isSelected ? Color.accentColor : Color.primary.opacity(0.72))
                                    .frame(width: dotDiameter(for: size), height: dotDiameter(for: size))
                            }
                            .frame(height: 22)

                            Text("\(Int(size))")
                                .font(.system(size: 9.5, weight: isSelected ? .semibold : .regular).monospacedDigit())
                                .foregroundStyle(isSelected ? Color.accentColor : .secondary)
                        }
                        .frame(maxWidth: .infinity)
                        .padding(.vertical, 3)
                        .background(
                            RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                                .fill(isSelected ? Color.accentColor.opacity(0.14) : Color.primary.opacity(0.04))
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                                .strokeBorder(isSelected ? Color.accentColor.opacity(0.4) : .clear, lineWidth: 0.75)
                        )
                    }
                    .buttonStyle(.plain)
                    .help("\(Int(size)) px")
                    .accessibilityLabel(L10n.pick(isZh, "笔刷尺寸 \(Int(size)) 像素", "Brush size \(Int(size)) px"))
                    .accessibilityAddTraits(isSelected ? [.isSelected] : [])
                }
            }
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
        let curNS = NSColor(hue: CGFloat(hue), saturation: CGFloat(sat), brightness: CGFloat(bri), alpha: 1.0)
        if let curSRGB = curNS.usingColorSpace(.sRGB) {
            let eps = 1.5 / 255.0
            if abs(Double(curSRGB.redComponent) - Double(c[0])) <= eps
                && abs(Double(curSRGB.greenComponent) - Double(c[1])) <= eps
                && abs(Double(curSRGB.blueComponent) - Double(c[2])) <= eps
            {
                return
            }
        }
        let ns = NSColor(srgbRed: CGFloat(c[0]), green: CGFloat(c[1]), blue: CGFloat(c[2]), alpha: 1.0)
        var h: CGFloat = 0
        var s: CGFloat = 0
        var b: CGFloat = 0
        var a: CGFloat = 0
        ns.getHue(&h, saturation: &s, brightness: &b, alpha: &a)
        if s > 0.001 && b > 0.001 { hue = Double(h) }
        if b > 0.001 { sat = Double(s) }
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

            Picker(
                L10n.pick(isZh, "色轮样式", "Wheel Style"),
                selection: Binding(
                    get: { snap.resolvedColorWheelStyle },
                    set: { model.setColorWheelStyle($0) }
                )
            ) {
                Text(L10n.pick(isZh, "方块", "Square")).tag("sai2_square")
                Text(L10n.pick(isZh, "圆盘", "Disc")).tag("procreate_disc")
                Text(L10n.pick(isZh, "三角", "Triangle")).tag("triangle")
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.small)

            HSBColorWheel(
                style: snap.resolvedColorWheelStyle,
                hue: hue,
                saturation: sat,
                brightness: bri,
                isZh: isZh,
                hex: currentHex
            ) { nh, ns, nb in
                pushHSB(h: nh, s: ns, b: nb)
            }
            .frame(width: 212, height: 212)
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
                    colors: Array(snap.recentColors.prefix(12)),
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

            IntermediateColorMixerSection(model: model)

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
    let style: String
    let hue: Double
    let saturation: Double
    let brightness: Double
    let isZh: Bool
    let hex: String
    let onChange: (Double, Double, Double) -> Void

    @State private var draggingRing = false
    @State private var draggingSV = false
    @State private var dragIgnored = false
    @State private var lastDragPoint: CGPoint? = nil

    private static let hueOffsetRad: Double = -5.0 * .pi / 6.0
    private static let outerRatio: CGFloat = 0.485
    private static let innerRatio: CGFloat = 0.382
    private static let squareHalfRatio: CGFloat = 0.256
    private static let discRadiusRatio: CGFloat = 0.340
    private static let triRadiusRatio: CGFloat = 0.352

    private func hueToAngle(_ h: Double) -> Double {
        h * 2.0 * .pi + Self.hueOffsetRad
    }

    private func angleToHue(_ angle: Double) -> Double {
        var norm = (angle - Self.hueOffsetRad) / (2.0 * .pi)
        norm = norm.truncatingRemainder(dividingBy: 1.0)
        if norm < 0 { norm += 1.0 }
        return norm
    }

    private func wrapPi(_ a: Double) -> Double {
        var v = (a + .pi).truncatingRemainder(dividingBy: 2.0 * .pi)
        if v < 0 { v += 2.0 * .pi }
        return v - .pi
    }

    private func hsvToRGB(h: Double, s: Double, v: Double) -> (Double, Double, Double) {
        let hh = ((h.truncatingRemainder(dividingBy: 1.0)) + 1.0).truncatingRemainder(dividingBy: 1.0) * 6.0
        let i = Int(floor(hh))
        let f = hh - Double(i)
        let p = v * (1.0 - s)
        let q = v * (1.0 - f * s)
        let t = v * (1.0 - (1.0 - f) * s)
        switch i % 6 {
        case 0: return (v, t, p)
        case 1: return (q, v, p)
        case 2: return (p, v, t)
        case 3: return (p, q, v)
        case 4: return (t, p, v)
        default: return (v, p, q)
        }
    }

    private func triangleVertices(h: Double, radius: CGFloat, center: CGPoint) -> (CGPoint, CGPoint, CGPoint) {
        let a0 = hueToAngle(h)
        let a1 = a0 + 2.0 * .pi / 3.0
        let a2 = a0 + 4.0 * .pi / 3.0
        let ph = CGPoint(x: center.x + CGFloat(cos(a0)) * radius, y: center.y + CGFloat(sin(a0)) * radius)
        let pw = CGPoint(x: center.x + CGFloat(cos(a1)) * radius, y: center.y + CGFloat(sin(a1)) * radius)
        let pk = CGPoint(x: center.x + CGFloat(cos(a2)) * radius, y: center.y + CGFloat(sin(a2)) * radius)
        return (ph, pw, pk)
    }

    private func barycentric(_ p: CGPoint, _ a: CGPoint, _ b: CGPoint, _ c: CGPoint) -> (Double, Double, Double) {
        let v0x = Double(b.x - a.x), v0y = Double(b.y - a.y)
        let v1x = Double(c.x - a.x), v1y = Double(c.y - a.y)
        let denom = v0x * v1y - v1x * v0y
        if abs(denom) < 1e-8 { return (1, 0, 0) }
        let v2x = Double(p.x - a.x), v2y = Double(p.y - a.y)
        let wb = (v2x * v1y - v1x * v2y) / denom
        let wc = (v0x * v2y - v2x * v0y) / denom
        return (1.0 - wb - wc, wb, wc)
    }

    private func closestPointOnSegment(_ p: CGPoint, _ a: CGPoint, _ b: CGPoint) -> CGPoint {
        let abx = b.x - a.x, aby = b.y - a.y
        let lenSq = abx * abx + aby * aby
        if lenSq < 1e-6 { return a }
        let t = min(1.0, max(0.0, ((p.x - a.x) * abx + (p.y - a.y) * aby) / lenSq))
        return CGPoint(x: a.x + abx * t, y: a.y + aby * t)
    }

    private func svPoint(side: CGFloat, center: CGPoint) -> CGPoint {
        if style == "procreate_disc" {
            let discR = side * Self.discRadiusRatio
            let ny = 1.0 - 2.0 * brightness
            let chord = sqrt(max(0.0, 1.0 - ny * ny))
            let nx = (2.0 * saturation - 1.0) * chord
            return CGPoint(x: center.x + CGFloat(nx) * discR, y: center.y + CGFloat(ny) * discR)
        } else if style == "triangle" {
            let triR = side * Self.triRadiusRatio
            let (ph, pw, pk) = triangleVertices(h: hue, radius: triR, center: center)
            let wh = CGFloat(saturation * brightness)
            let ww = CGFloat((1.0 - saturation) * brightness)
            let wk = CGFloat(1.0 - brightness)
            return CGPoint(
                x: wh * ph.x + ww * pw.x + wk * pk.x,
                y: wh * ph.y + ww * pw.y + wk * pk.y
            )
        } else {
            let sqHalf = side * Self.squareHalfRatio
            let sqSize = sqHalf * 2.0
            return CGPoint(
                x: (center.x - sqHalf) + CGFloat(saturation) * sqSize,
                y: (center.y - sqHalf) + CGFloat(1.0 - brightness) * sqSize
            )
        }
    }

    private func pointToSV(_ pt: CGPoint, side: CGFloat, center: CGPoint) -> (Double, Double) {
        if style == "procreate_disc" {
            let discR = side * Self.discRadiusRatio
            let dx = pt.x - center.x
            let dy = pt.y - center.y
            let r = hypot(dx, dy)
            let scale = r > discR && r > 1e-4 ? discR / r : 1.0
            let nx = min(1.0, max(-1.0, Double((dx * scale) / discR)))
            let ny = min(1.0, max(-1.0, Double((dy * scale) / discR)))
            let v = min(1.0, max(0.0, (1.0 - ny) * 0.5))
            let chord = sqrt(max(1e-4, 1.0 - ny * ny))
            let s = min(1.0, max(0.0, (nx / chord) * 0.5 + 0.5))
            return (s, v)
        } else if style == "triangle" {
            let triR = side * Self.triRadiusRatio
            let (ph, pw, pk) = triangleVertices(h: hue, radius: triR, center: center)
            let (wa, wb, wc) = barycentric(pt, ph, pw, pk)
            let q: CGPoint
            if wa >= 0 && wb >= 0 && wc >= 0 {
                q = pt
            } else {
                let c0 = closestPointOnSegment(pt, ph, pw)
                let c1 = closestPointOnSegment(pt, pw, pk)
                let c2 = closestPointOnSegment(pt, pk, ph)
                let d0 = hypot(pt.x - c0.x, pt.y - c0.y)
                let d1 = hypot(pt.x - c1.x, pt.y - c1.y)
                let d2 = hypot(pt.x - c2.x, pt.y - c2.y)
                q = (d0 <= d1 && d0 <= d2) ? c0 : (d1 <= d2 ? c1 : c2)
            }
            let (wh0, ww0, wk0) = barycentric(q, ph, pw, pk)
            let wh = max(0.0, wh0), ww = max(0.0, ww0), wk = max(0.0, wk0)
            let sum = max(1e-6, wh + ww + wk)
            let nh = wh / sum, nw = ww / sum
            let v = min(1.0, max(0.0, nh + nw))
            let s = v > 1e-4 ? min(1.0, max(0.0, nh / v)) : saturation
            return (s, v)
        } else {
            let sqHalf = side * Self.squareHalfRatio
            let sqSize = max(1.0, sqHalf * 2.0)
            let ns = min(1.0, max(0.0, Double((pt.x - (center.x - sqHalf)) / sqSize)))
            let nb = min(1.0, max(0.0, 1.0 - Double((pt.y - (center.y - sqHalf)) / sqSize)))
            return (ns, nb)
        }
    }

    @ViewBuilder
    private func hollowReticle(rgb: (Double, Double, Double), baseSize: CGFloat, active: Bool) -> some View {
        let luma = 0.299 * rgb.0 + 0.587 * rgb.1 + 0.114 * rgb.2
        let isLight = luma >= 0.54
        let size = baseSize + (active ? 2.5 : 0.0)
        ZStack {
            Circle()
                .strokeBorder(isLight ? Color.white.opacity(0.78) : Color.black.opacity(0.68), lineWidth: 1.1)
                .frame(width: size + 2.2, height: size + 2.2)
            Circle()
                .strokeBorder(isLight ? Color(red: 0.09, green: 0.10, blue: 0.12) : .white, lineWidth: 1.8)
                .frame(width: size, height: size)
        }
    }

    var body: some View {
        GeometryReader { geo in
            let side = min(geo.size.width, geo.size.height)
            let center = CGPoint(x: side * 0.5, y: side * 0.5)
            let outerR = side * Self.outerRatio
            let innerR = side * Self.innerRatio
            let ringMidR = (outerR + innerR) * 0.5
            let ringThickness = outerR - innerR
            let sqSide = side * Self.squareHalfRatio * 2.0
            let discR = side * Self.discRadiusRatio
            let triR = side * Self.triRadiusRatio

            ZStack {
                // SAI2-aligned hue ring (Red at 10 o'clock, Yellow at 12 o'clock)
                Circle()
                    .strokeBorder(
                        AngularGradient(
                            gradient: Gradient(colors: stride(from: 0.0, through: 1.0, by: 1.0 / 12.0).map {
                                Color(hue: $0, saturation: 1, brightness: 1)
                            }),
                            center: .center,
                            startAngle: .degrees(-150),
                            endAngle: .degrees(210)
                        ),
                        lineWidth: ringThickness
                    )
                    .frame(width: outerR * 2.0, height: outerR * 2.0)
                    .overlay(
                        Circle()
                            .strokeBorder(.primary.opacity(0.22), lineWidth: 0.75)
                            .frame(width: outerR * 2.0, height: outerR * 2.0)
                    )
                    .overlay(
                        Circle()
                            .strokeBorder(.primary.opacity(0.18), lineWidth: 0.75)
                            .frame(width: innerR * 2.0, height: innerR * 2.0)
                    )

                if style == "procreate_disc" {
                    Canvas { ctx, _ in
                        let step: CGFloat = 2.0
                        let yMin = center.y - discR
                        let yMax = center.y + discR
                        let xMin = center.x - discR
                        let xMax = center.x + discR
                        var py = yMin
                        while py < yMax {
                            let ny = min(1.0, max(-1.0, Double((py + step * 0.5 - center.y) / discR)))
                            let v = min(1.0, max(0.0, (1.0 - ny) * 0.5))
                            let chord = sqrt(max(1e-4, 1.0 - ny * ny))
                            var px = xMin
                            while px < xMax {
                                let cx = px + step * 0.5
                                let cy = py + step * 0.5
                                if hypot(cx - center.x, cy - center.y) <= discR {
                                    let nx = min(1.0, max(-1.0, Double((cx - center.x) / discR)))
                                    let s = min(1.0, max(0.0, (nx / chord) * 0.5 + 0.5))
                                    let rgb = hsvToRGB(h: hue, s: s, v: v)
                                    ctx.fill(
                                        Path(CGRect(x: px, y: py, width: step + 0.5, height: step + 0.5)),
                                        with: .color(Color(.sRGB, red: rgb.0, green: rgb.1, blue: rgb.2, opacity: 1.0))
                                    )
                                }
                                px += step
                            }
                            py += step
                        }
                    }
                    .clipShape(Circle().inset(by: (side * 0.5) - discR))
                    .overlay(
                        Circle()
                            .strokeBorder(.primary.opacity(0.18), lineWidth: 0.75)
                            .frame(width: discR * 2.0, height: discR * 2.0)
                    )
                } else if style == "triangle" {
                    let (ph, pw, pk) = triangleVertices(h: hue, radius: triR, center: center)
                    Canvas { ctx, _ in
                        var triPath = Path()
                        triPath.move(to: ph)
                        triPath.addLine(to: pw)
                        triPath.addLine(to: pk)
                        triPath.closeSubpath()
                        ctx.clip(to: triPath)
                        let pure = hsvToRGB(h: hue, s: 1.0, v: 1.0)
                        ctx.fill(triPath, with: .color(.black))
                        ctx.fill(
                            triPath,
                            with: .linearGradient(
                                Gradient(colors: [Color(.sRGB, red: pure.0, green: pure.1, blue: pure.2, opacity: 1.0), .clear]),
                                startPoint: ph,
                                endPoint: CGPoint(x: (pw.x + pk.x) * 0.5, y: (pw.y + pk.y) * 0.5)
                            )
                        )
                        ctx.blendMode = .plusLighter
                        ctx.fill(
                            triPath,
                            with: .linearGradient(
                                Gradient(colors: [.white, .clear]),
                                startPoint: pw,
                                endPoint: CGPoint(x: (ph.x + pk.x) * 0.5, y: (ph.y + pk.y) * 0.5)
                            )
                        )
                    }
                    .overlay(
                        Path { p in
                            p.move(to: ph)
                            p.addLine(to: pw)
                            p.addLine(to: pk)
                            p.closeSubpath()
                        }
                        .stroke(.primary.opacity(0.22), lineWidth: 0.75)
                    )
                } else {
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
                    .frame(width: sqSide, height: sqSide)
                    .overlay(
                        Rectangle()
                            .strokeBorder(.primary.opacity(0.22), lineWidth: 0.75)
                    )
                }

                let ringAngle = hueToAngle(hue)
                let pureRGB = hsvToRGB(h: hue, s: 1.0, v: 1.0)
                hollowReticle(rgb: pureRGB, baseSize: 11, active: draggingRing)
                    .position(
                        x: center.x + CGFloat(cos(ringAngle)) * ringMidR,
                        y: center.y + CGFloat(sin(ringAngle)) * ringMidR
                    )

                let curPt = svPoint(side: side, center: center)
                let curRGB = hsvToRGB(h: hue, s: saturation, v: brightness)
                hollowReticle(rgb: curRGB, baseSize: 11, active: draggingSV)
                    .position(curPt)
            }
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        let pt = value.location
                        let dx = pt.x - center.x
                        let dy = pt.y - center.y
                        let dist = hypot(dx, dy)
                        let shiftHeld = NSEvent.modifierFlags.contains(.shift)

                        if !draggingRing && !draggingSV && !dragIgnored {
                            if dist > outerR + side * 0.035 {
                                dragIgnored = true
                                return
                            }
                            if style == "procreate_disc" {
                                if dist <= discR + side * 0.015 {
                                    draggingSV = true
                                } else if dist >= innerR - side * 0.02 || dist >= (innerR + discR) * 0.5 {
                                    draggingRing = true
                                } else {
                                    draggingSV = true
                                }
                            } else if style == "triangle" {
                                if dist < innerR - side * 0.015 {
                                    draggingSV = true
                                } else {
                                    draggingRing = true
                                }
                            } else {
                                let sqHalf = side * Self.squareHalfRatio
                                if abs(dx) <= sqHalf && abs(dy) <= sqHalf {
                                    draggingSV = true
                                } else if dist >= innerR - side * 0.025 {
                                    draggingRing = true
                                } else {
                                    draggingSV = true
                                }
                            }
                            lastDragPoint = pt
                        }

                        if dragIgnored { return }

                        if draggingRing {
                            if shiftHeld, let prev = lastDragPoint {
                                let curA = atan2(Double(dy), Double(dx))
                                let prevA = atan2(Double(prev.y - center.y), Double(prev.x - center.x))
                                var nextH = (hue + (wrapPi(curA - prevA) * 0.25) / (2.0 * .pi))
                                    .truncatingRemainder(dividingBy: 1.0)
                                if nextH < 0 { nextH += 1.0 }
                                onChange(nextH, saturation, brightness)
                            } else {
                                let nextH = angleToHue(atan2(Double(dy), Double(dx)))
                                onChange(nextH, saturation, brightness)
                            }
                        } else if draggingSV {
                            if shiftHeld, let prev = lastDragPoint {
                                let curPt = svPoint(side: side, center: center)
                                let nextPt = CGPoint(
                                    x: curPt.x + (pt.x - prev.x) * 0.25,
                                    y: curPt.y + (pt.y - prev.y) * 0.25
                                )
                                let (ns, nb) = pointToSV(nextPt, side: side, center: center)
                                onChange(hue, ns, nb)
                            } else {
                                let (ns, nb) = pointToSV(pt, side: side, center: center)
                                onChange(hue, ns, nb)
                            }
                        }
                        lastDragPoint = pt
                    }
                    .onEnded { _ in
                        draggingRing = false
                        draggingSV = false
                        dragIgnored = false
                        lastDragPoint = nil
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

private struct IntermediateColorMixerSection: View {
    var model: StudioModel
    @State private var corners: [[Float]] = [
        [0.92, 0.24, 0.24, 1.0],
        [0.96, 0.80, 0.22, 1.0],
        [0.18, 0.38, 0.88, 1.0],
        [0.97, 0.97, 0.98, 1.0],
    ]

    private func colorFromRGBA(_ rgba: [Float]) -> Color {
        guard rgba.count >= 3 else { return .black }
        return Color(.sRGB, red: Double(rgba[0]), green: Double(rgba[1]), blue: Double(rgba[2]), opacity: 1.0)
    }

    private func mixedRGBA(row: Int, col: Int) -> [Float] {
        let u = Float(col) / 4.0
        let v = Float(row) / 4.0
        let tl = corners[0]
        let tr = corners[1]
        let bl = corners[2]
        let br = corners[3]
        func lerp(_ a: Float, _ b: Float, _ t: Float) -> Float { a + (b - a) * t }
        let r = lerp(lerp(tl[0], tr[0], u), lerp(bl[0], br[0], u), v)
        let g = lerp(lerp(tl[1], tr[1], u), lerp(bl[1], br[1], u), v)
        let b = lerp(lerp(tl[2], tr[2], u), lerp(bl[2], br[2], u), v)
        return [r, g, b, 1.0]
    }

    private func captureActiveColor(into index: Int) {
        let c = model.snapshot.color
        guard c.count >= 3 else { return }
        corners[index] = [c[0], c[1], c[2], 1.0]
    }

    var body: some View {
        let isZh = model.isZh
        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            HStack {
                Text(L10n.pick(isZh, "中间色混合器", "Intermediate Color Mixer"))
                    .font(MacTypography.sectionHeader)
                    .foregroundStyle(.secondary)
                Spacer()
                Text(L10n.pick(isZh, "点击格子取色", "Click cell to pick"))
                    .font(MacTypography.micro)
                    .foregroundStyle(.tertiary)
            }

            HStack(spacing: MacSpacing.xs) {
                VStack(spacing: 0) {
                    cornerButton(index: 0, isZh: isZh)
                    Spacer(minLength: 4)
                    cornerButton(index: 2, isZh: isZh)
                }

                VStack(spacing: 2) {
                    ForEach(0..<5, id: \.self) { row in
                        HStack(spacing: 2) {
                            ForEach(0..<5, id: \.self) { col in
                                let rgba = mixedRGBA(row: row, col: col)
                                Button {
                                    model.setColorRGBA(rgba)
                                } label: {
                                    RoundedRectangle(cornerRadius: 2, style: .continuous)
                                        .fill(colorFromRGBA(rgba))
                                        .frame(height: 16)
                                }
                                .buttonStyle(.plain)
                                .accessibilityLabel(L10n.pick(isZh, "混合色格 \(row + 1)-\(col + 1)", "Mixed color cell \(row + 1)-\(col + 1)"))
                            }
                        }
                    }
                }
                .padding(3)
                .background(
                    RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                        .fill(MacSurfaceRole.controlWellBackground)
                )
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                        .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
                )

                VStack(spacing: 0) {
                    cornerButton(index: 1, isZh: isZh)
                    Spacer(minLength: 4)
                    cornerButton(index: 3, isZh: isZh)
                }
            }
        }
    }

    private func cornerButton(index: Int, isZh: Bool) -> some View {
        VStack(spacing: 2) {
            Button {
                model.setColorRGBA(corners[index])
            } label: {
                RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                    .fill(colorFromRGBA(corners[index]))
                    .frame(width: 20, height: 20)
                    .overlay(
                        RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                            .strokeBorder(.primary.opacity(0.22), lineWidth: 0.75)
                    )
            }
            .buttonStyle(.plain)
            .help(L10n.pick(isZh, "使用角点颜色", "Use corner color"))

            Button {
                captureActiveColor(into: index)
            } label: {
                Image(systemName: "eyedropper")
                    .font(.system(size: 8.5, weight: .semibold))
                    .foregroundStyle(.secondary)
                    .frame(width: 20, height: 14)
            }
            .buttonStyle(.plain)
            .help(L10n.pick(isZh, "将当前前景色设为该角点", "Set corner to active color"))
            .accessibilityLabel(L10n.pick(isZh, "设置角点 \(index + 1) 颜色", "Set corner \(index + 1) color"))
        }
    }
}

// MARK: - Layers Inspector

private struct LayersInspectorView: View {
    var model: StudioModel
    @State private var headerContentHeight: CGFloat = 320

    var body: some View {
        GeometryReader { geo in
            // Guarantee generous visible height for the native layer outline while keeping
            // controls tightly fitted when few sections are expanded.
            let minListAndFooterHeight: CGFloat = 216
            let maxHeaderHeight = max(160, geo.size.height - minListAndFooterHeight)
            let clampedHeaderHeight = min(headerContentHeight, maxHeaderHeight)

            VStack(spacing: 0) {
                ScrollView(.vertical, showsIndicators: true) {
                    LayersInspectorControlsSection(model: model)
                        .padding(MacSpacing.md)
                        .onGeometryChange(for: CGFloat.self) { proxy in
                            proxy.size.height
                        } action: { newHeight in
                            if abs(newHeight - headerContentHeight) > 0.5 {
                                headerContentHeight = newHeight
                            }
                        }
                }
                .frame(height: clampedHeaderHeight)

                Divider()

                NativeLayerOutlineSection(model: model)
                    .frame(maxWidth: .infinity, maxHeight: .infinity)

                Divider()

                LayersInspectorFooterBar(model: model)
            }
        }
    }
}

private struct LayersInspectorControlsSection: View {
    private struct LayerEditorID: Hashable {
        let tabID: UInt64
        let documentGeneration: UInt64
        let layerID: UInt64
    }

    @Bindable var model: StudioModel
    @State private var draftRulerAngle: (UInt64, Float)? = nil
    @State private var isEditingRulerAngle = false
    @State private var isEditingImpastoLighting = false
    @State private var draftRulerGridDensity: (UInt64, UInt8)? = nil
    @State private var isEditingRulerGrid = false

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let activeLayer = snap.layers.first(where: { $0.isActive })
        let activeTab = snap.tabs.first(where: \.active)

        VStack(alignment: .leading, spacing: MacSpacing.md) {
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

            // Compact Layer Search / Filter Field
            HStack(spacing: MacSpacing.xs) {
                Image(systemName: "magnifyingglass")
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
                TextField(
                    L10n.pick(isZh, "搜索图层…", "Filter layers…"),
                    text: $model.layerSearchQuery
                )
                .textFieldStyle(.plain)
                .font(MacTypography.caption)
                if !model.layerSearchQuery.isEmpty {
                    Button {
                        model.layerSearchQuery = ""
                    } label: {
                        Image(systemName: "xmark.circle.fill")
                            .font(.system(size: 11))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(L10n.pick(isZh, "清除图层搜索", "Clear layer filter"))
                }
            }
            .padding(.horizontal, MacSpacing.sm)
            .padding(.vertical, 5)
            .background(
                RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                    .fill(MacSurfaceRole.controlWellBackground)
            )
            .overlay(
                RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                    .strokeBorder(.primary.opacity(0.10), lineWidth: 0.5)
            )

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

                    if !layer.isAdjustment, layer.kindId != "ruler", let activeTab {
                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "水彩边缘", "Watercolor Edge"),
                            value: Double(layer.watercolorFringe) * 100,
                            range: 0...100,
                            unit: "%",
                            isZh: isZh,
                            commitOnRelease: true
                        ) { next in
                            model.setLayerWatercolorFringe(layer.id, fringe: Float(next / 100))
                        }
                        .id(LayerEditorID(
                            tabID: activeTab.id,
                            documentGeneration: activeTab.documentGeneration,
                            layerID: layer.id
                        ))

                        if layer.watercolorFringe > 0.001 {
                            ScrubbableSliderRow(
                                title: L10n.pick(isZh, "边缘宽度", "Edge Width"),
                                value: Double(layer.watercolorFringeRadius),
                                range: 1...15,
                                unit: "px",
                                decimals: 1,
                                isZh: isZh,
                                commitOnRelease: true
                            ) { next in
                                model.setLayerWatercolorFringeRadius(layer.id, radius: Float(next))
                            }
                            .id(LayerEditorID(
                                tabID: activeTab.id,
                                documentGeneration: activeTab.documentGeneration,
                                layerID: layer.id
                            ))
                        }
                    }

                    if let stops = layer.gradientMapStops, let activeTab {
                        let isCurrentDocument = {
                            let currentTab = model.snapshot.tabs.first(where: \.active)
                            return currentTab?.id == activeTab.id
                                && currentTab?.documentGeneration == activeTab.documentGeneration
                        }
                        VStack(alignment: .leading, spacing: MacSpacing.sm) {
                            Text(L10n.pick(isZh, "渐变映射", "Gradient Map"))
                                .font(MacTypography.sectionHeader)
                            GradientMapEditorView(
                                stops: stops,
                                presets: snap.gradientMapPresets ?? [],
                                isZh: isZh,
                                coalesceColorEdits: true,
                                onPreview: { next in
                                    guard isCurrentDocument() else { return }
                                    model.previewGradientMapLayer(layer.id, stops: next)
                                },
                                onCancelPreview: {
                                    guard isCurrentDocument() else { return }
                                    model.clearFilterPreview()
                                },
                                onCommit: { next in
                                    guard isCurrentDocument() else { return }
                                    model.updateGradientMapLayer(layer.id, stops: next)
                                }
                            )
                            .disabled(layer.locked)
                        }
                        .id(LayerEditorID(
                            tabID: activeTab.id,
                            documentGeneration: activeTab.documentGeneration,
                            layerID: layer.id
                        ))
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
                                    model.setLayerPaperTexture(
                                        layer.id,
                                        kind: next,
                                        strength: max(layer.paperTextureStrength, 0.3),
                                        scale: layer.paperTextureScale
                                    )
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

                    if let paperKind = layer.paperTextureKind, !paperKind.isEmpty, paperKind != "none", let activeTab {
                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "纸纹强度", "Paper Str"),
                            value: Double(layer.paperTextureStrength) * 100,
                            range: 0...100,
                            unit: "%",
                            isZh: isZh,
                            commitOnRelease: true
                        ) { next in
                            model.setLayerPaperTexture(
                                layer.id,
                                kind: paperKind,
                                strength: Float(next / 100),
                                scale: layer.paperTextureScale
                            )
                        }
                        .id(LayerEditorID(
                            tabID: activeTab.id,
                            documentGeneration: activeTab.documentGeneration,
                            layerID: layer.id
                        ))

                        ScrubbableSliderRow(
                            title: L10n.pick(isZh, "纸纹缩放", "Paper Scale"),
                            value: Double(layer.paperTextureScale) * 100,
                            range: 10...1000,
                            unit: "%",
                            isZh: isZh,
                            commitOnRelease: true
                        ) { next in
                            model.setLayerPaperTexture(
                                layer.id,
                                kind: paperKind,
                                strength: layer.paperTextureStrength,
                                scale: Float(next / 100)
                            )
                        }
                        .id(LayerEditorID(
                            tabID: activeTab.id,
                            documentGeneration: activeTab.documentGeneration,
                            layerID: layer.id
                        ))
                    }

                    HStack(spacing: MacSpacing.xs) {
                        Button {
                            model.dryActiveLayer()
                        } label: {
                            Label(L10n.pick(isZh, "吹干图层", "Dry Layer"), systemImage: "wind")
                                .font(MacTypography.caption)
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.small)
                        .disabled(!layer.hasWetMedia)
                        .help(L10n.pick(isZh, "吹干当前图层的水彩湿度（保留厚涂凹凸）", "Dry wet watercolor on the active layer (preserves impasto height)"))

                        if layer.hasWetMedia {
                            Text(L10n.pick(isZh, "未干水彩", "Wet"))
                                .font(MacTypography.micro)
                                .foregroundStyle(.tint)
                        }
                        if layer.hasImpastoMedia {
                            Text(L10n.pick(isZh, "含厚涂浮雕", "Impasto"))
                                .font(MacTypography.micro)
                                .foregroundStyle(.secondary)
                        }
                    }

                    DisclosureGroup(L10n.pick(isZh, "厚涂光照", "Impasto Lighting")) {
                        VStack(alignment: .leading, spacing: MacSpacing.xs) {
                            Toggle(
                                L10n.pick(isZh, "厚涂浮雕光照", "Impasto Relief Shading"),
                                isOn: Binding(
                                    get: { snap.impastoLightingEnabled },
                                    set: {
                                        model.setImpastoLighting(
                                            enabled: $0,
                                            azimuthDeg: snap.impastoLightingAzimuthDeg,
                                            elevationDeg: snap.impastoLightingElevationDeg,
                                            strength: snap.impastoLightingStrength,
                                            specular: snap.impastoLightingSpecular
                                        )
                                    }
                                )
                            )
                            .toggleStyle(.switch)
                            .controlSize(.small)
                            .font(MacTypography.caption)

                            VStack(alignment: .leading, spacing: 2) {
                                HStack {
                                    Text(L10n.pick(isZh, "光照方位角", "Light Azimuth"))
                                        .font(MacTypography.caption)
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(Int(snap.impastoLightingAzimuthDeg.rounded()))°")
                                        .font(MacTypography.caption.monospacedDigit())
                                        .foregroundStyle(.primary)
                                }
                                Slider(
                                    value: Binding(
                                        get: { Double(snap.impastoLightingAzimuthDeg) },
                                        set: { nextVal in
                                            model.previewImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: Float(nextVal),
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: snap.impastoLightingStrength,
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    ),
                                    in: 0...360,
                                    onEditingChanged: { editing in
                                        isEditingImpastoLighting = editing
                                        if !editing {
                                            model.setImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: snap.impastoLightingStrength,
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    }
                                )
                                .controlSize(.small)
                            }

                            VStack(alignment: .leading, spacing: 2) {
                                HStack {
                                    Text(L10n.pick(isZh, "光照仰角", "Light Elevation"))
                                        .font(MacTypography.caption)
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(Int(snap.impastoLightingElevationDeg.rounded()))°")
                                        .font(MacTypography.caption.monospacedDigit())
                                        .foregroundStyle(.primary)
                                }
                                Slider(
                                    value: Binding(
                                        get: { Double(snap.impastoLightingElevationDeg) },
                                        set: { nextVal in
                                            model.previewImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: Float(nextVal),
                                                strength: snap.impastoLightingStrength,
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    ),
                                    in: 10...85,
                                    onEditingChanged: { editing in
                                        isEditingImpastoLighting = editing
                                        if !editing {
                                            model.setImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: snap.impastoLightingStrength,
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    }
                                )
                                .controlSize(.small)
                            }

                            VStack(alignment: .leading, spacing: 2) {
                                HStack {
                                    Text(L10n.pick(isZh, "浮雕强度", "Relief Strength"))
                                        .font(MacTypography.caption)
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(Int((snap.impastoLightingStrength * 100.0).rounded()))%")
                                        .font(MacTypography.caption.monospacedDigit())
                                        .foregroundStyle(.primary)
                                }
                                Slider(
                                    value: Binding(
                                        get: { Double(snap.impastoLightingStrength * 100.0) },
                                        set: { nextVal in
                                            model.previewImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: Float(nextVal / 100.0),
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    ),
                                    in: 0...300,
                                    onEditingChanged: { editing in
                                        isEditingImpastoLighting = editing
                                        if !editing {
                                            model.setImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: snap.impastoLightingStrength,
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    }
                                )
                                .controlSize(.small)
                            }

                            VStack(alignment: .leading, spacing: 2) {
                                HStack {
                                    Text(L10n.pick(isZh, "高光强度", "Specular"))
                                        .font(MacTypography.caption)
                                        .foregroundStyle(.secondary)
                                    Spacer()
                                    Text("\(Int((snap.impastoLightingSpecular * 100.0).rounded()))%")
                                        .font(MacTypography.caption.monospacedDigit())
                                        .foregroundStyle(.primary)
                                }
                                Slider(
                                    value: Binding(
                                        get: { Double(snap.impastoLightingSpecular * 100.0) },
                                        set: { nextVal in
                                            model.previewImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: snap.impastoLightingStrength,
                                                specular: Float(nextVal / 100.0)
                                            )
                                        }
                                    ),
                                    in: 0...200,
                                    onEditingChanged: { editing in
                                        isEditingImpastoLighting = editing
                                        if !editing {
                                            model.setImpastoLighting(
                                                enabled: snap.impastoLightingEnabled,
                                                azimuthDeg: snap.impastoLightingAzimuthDeg,
                                                elevationDeg: snap.impastoLightingElevationDeg,
                                                strength: snap.impastoLightingStrength,
                                                specular: snap.impastoLightingSpecular
                                            )
                                        }
                                    }
                                )
                                .controlSize(.small)
                            }
                        }
                        .padding(.top, MacSpacing.xxs)
                    }
                    .font(MacTypography.caption)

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

                            if snap.isVectorCurveActive {
                                Button(L10n.pick(isZh, "确认路径", "Commit")) {
                                    model.commitActiveVectorCurve()
                                }
                                .buttonStyle(.borderedProminent)
                                .controlSize(.small)
                            }
                        }

                        if !snap.selectedVectorStrokeIds.isEmpty || snap.selectedVectorAnchor != nil {
                            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                                if let strokeW = snap.selectedVectorStrokeWidth {
                                    Text(
                                        L10n.pick(
                                            isZh,
                                            String(format: "选中线宽: %.1f px", strokeW),
                                            String(format: "Selected Width: %.1f px", strokeW)
                                        )
                                    )
                                    .font(MacTypography.caption)
                                    .foregroundStyle(.secondary)
                                }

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

                                    Button(L10n.pick(isZh, "删除路径", "Delete")) {
                                        model.deleteSelectedVectorStrokes()
                                    }
                                    .buttonStyle(.bordered)
                                    .controlSize(.small)
                                }

                                HStack(spacing: MacSpacing.xs) {
                                    Menu {
                                        ForEach([
                                            ("pen", L10n.pick(isZh, "钢笔", "Pen")),
                                            ("pencil", L10n.pick(isZh, "铅笔", "Pencil")),
                                            ("marker", L10n.pick(isZh, "马克笔", "Marker")),
                                            ("airbrush", L10n.pick(isZh, "喷枪", "Airbrush")),
                                            ("binary_pen", L10n.pick(isZh, "二值笔", "Binary Pen")),
                                        ], id: \.0) { presetId, title in
                                            Button {
                                                model.setSelectedVectorStrokesBrushPreset(presetId)
                                            } label: {
                                                if snap.selectedVectorStrokePreset == presetId {
                                                    Label(title, systemImage: "checkmark")
                                                } else {
                                                    Text(title)
                                                }
                                            }
                                        }
                                    } label: {
                                        Text(
                                            snap.selectedVectorStrokePreset.map {
                                                L10n.pick(isZh, "笔刷: \($0)", "Brush: \($0)")
                                            } ?? L10n.pick(isZh, "路径笔刷", "Stroke Brush")
                                        )
                                    }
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
                    }

                    if let textVal = layer.textContent {
                        let availableFonts = model.resolvedSystemFonts
                        let fontVal = layer.textFontFamily ?? (availableFonts.first ?? "Default")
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
                                    ForEach(availableFonts.isEmpty ? ["Default"] : availableFonts, id: \.self) { font in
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
        }
    }
}

private struct NativeLayerOutlineSection: View {
    var model: StudioModel

    var body: some View {
        NativeLayerOutlineView(
            state: model.layerListState,
            actions: LayerOutlineActions(
                onSelect: { model.selectLayer($0) },
                onSelectOpacity: { model.selectLayerOpacity($0) },
                onToggleVisible: { model.setLayerVisible($0, visible: $1) },
                onToggleMultiSelect: { model.selectLayerMulti($0, additive: true, range: false) },
                onToggleLocked: { model.setLayerLocked($0, locked: $1) },
                onToggleGroupCollapsed: { model.toggleGroupCollapsed($0) },
                onRename: { model.renameLayer($0, name: $1) },
                onReorder: { model.reorderLayer(draggedId: $0, targetId: $1, placeAbove: $2) },
                onMoveIntoGroup: { model.moveLayerIntoGroup(layerId: $0, groupId: $1) },
                onMoveOutOfGroup: { model.moveLayerOutOfGroup($0) },
                onDuplicate: { model.duplicateLayer($0) },
                onMergeDown: { model.mergeLayerDown($0) },
                onClear: { model.clearLayer($0) },
                onDelete: { model.deleteLayer($0) }
            )
        )
        .padding(.vertical, MacSpacing.xxs)
    }
}

private struct LayersInspectorFooterBar: View {
    var model: StudioModel

    var body: some View {
        let layerState = model.layerListState
        let isZh = layerState.isZh
        let activeLayer = layerState.layers.first(where: { $0.isActive })

        HStack(spacing: MacSpacing.xs) {
            Button {
                if let id = activeLayer?.id { model.moveLayerUp(id) }
            } label: {
                Image(systemName: "arrow.up")
                    .frame(width: 22, height: 22)
            }
            .disabled(activeLayer == nil)
            .help(L10n.pick(isZh, "上移图层", "Move Up"))
            .accessibilityLabel(L10n.pick(isZh, "上移当前图层", "Move Layer Up"))

            Button {
                if let id = activeLayer?.id { model.moveLayerDown(id) }
            } label: {
                Image(systemName: "arrow.down")
                    .frame(width: 22, height: 22)
            }
            .disabled(activeLayer == nil)
            .help(L10n.pick(isZh, "下移图层", "Move Down"))
            .accessibilityLabel(L10n.pick(isZh, "下移当前图层", "Move Layer Down"))

            Button {
                if let id = activeLayer?.id { model.duplicateLayer(id) }
            } label: {
                Image(systemName: "plus.square.on.square")
                    .frame(width: 22, height: 22)
            }
            .disabled(activeLayer == nil)
            .help(L10n.pick(isZh, "复制图层", "Duplicate"))
            .accessibilityLabel(L10n.pick(isZh, "复制当前图层", "Duplicate Layer"))

            Button {
                if let id = activeLayer?.id { model.mergeLayerDown(id) }
            } label: {
                Image(systemName: "square.stack.3d.down.right")
                    .frame(width: 22, height: 22)
            }
            .disabled(activeLayer == nil)
            .help(L10n.pick(isZh, "向下合并", "Merge Down"))
            .accessibilityLabel(L10n.pick(isZh, "向下合并图层", "Merge Layer Down"))

            Spacer()

            Button(role: .destructive) {
                if let id = activeLayer?.id { model.deleteLayer(id) }
            } label: {
                Image(systemName: "trash")
                    .frame(width: 22, height: 22)
            }
            .disabled(activeLayer == nil)
            .help(L10n.pick(isZh, "删除图层", "Delete Layer"))
            .accessibilityLabel(L10n.pick(isZh, "删除当前图层", "Delete Layer"))
        }
        .buttonStyle(.borderless)
        .font(.system(size: 12))
        .foregroundStyle(.secondary)
        .padding(.horizontal, MacSpacing.sm)
        .padding(.vertical, MacSpacing.xxs)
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
