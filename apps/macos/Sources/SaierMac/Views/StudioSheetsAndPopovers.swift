import SwiftUI

struct BlenderBridgePopoverView: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let bridge = model.snapshot.blenderBridge

        VStack(alignment: .leading, spacing: MacSpacing.md) {
            HStack(spacing: 6) {
                Circle()
                    .fill(bridge.blenderDetected ? MacSurfaceRole.statusPositive : Color.orange)
                    .frame(width: 8, height: 8)
                Text(
                    bridge.blenderDetected
                        ? "\(L10n.pick(isZh, "Blender 就绪", "Blender Ready")) \(bridge.blenderVersion ?? "")"
                        : L10n.pick(isZh, "未检测到本地 Blender", "Local Blender Not Found")
                )
                .font(MacTypography.controlCompact.weight(.semibold))
                Spacer()
                Button(L10n.pick(isZh, "检测", "Scan")) {
                    model.refreshBlenderDetection()
                }
                .controlSize(.mini)
            }

            if let path = bridge.blenderPath {
                Text(path)
                    .font(MacTypography.monoCode)
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            } else {
                Text(
                    L10n.pick(
                        isZh,
                        "支持一键按需下载独立版 Blender LTS 到应用目录（无需管理员权限），或手动指定本地安装。",
                        "Install standalone Blender LTS on demand (no admin needed), or pick a local install."
                    )
                )
                .font(MacTypography.caption)
                .foregroundStyle(.secondary)
            }

            if bridge.installInProgress {
                HStack(spacing: 8) {
                    ProgressView()
                        .controlSize(.small)
                    Text(L10n.pick(isZh, "正在后台下载/安装 Blender 组件…", "Installing Blender component…"))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                }
            } else {
                HStack(spacing: MacSpacing.xs) {
                    if !bridge.blenderDetected {
                        Button(L10n.pick(isZh, "一键按需安装", "Install Blender")) {
                            model.installBlenderOnDemand()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    } else {
                        Button(L10n.pick(isZh, "打开 Blender 联动", "Launch + Sync")) {
                            model.launchBlenderWithBridge()
                        }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)

                        Button(L10n.pick(isZh, "打开 .blend…", "Open .blend…")) {
                            model.openBlendSceneWithBridgePanel()
                        }
                        .controlSize(.small)

                        Button(
                            bridge.extensionInstalled
                                ? L10n.pick(isZh, "更新插件", "Update Add-on")
                                : L10n.pick(isZh, "安装插件", "Install Add-on")
                        ) {
                            model.installBlenderBridgeExtension()
                        }
                        .controlSize(.small)
                    }

                    Button(L10n.pick(isZh, "路径…", "Locate…")) {
                        model.chooseCustomBlenderPathPanel()
                    }
                    .controlSize(.small)
                }
            }

            Divider()

            HStack {
                Circle()
                    .fill(bridge.running ? MacSurfaceRole.statusPositive : Color.secondary.opacity(0.5))
                    .frame(width: 8, height: 8)
                Text(bridge.statusNote)
                    .font(MacTypography.controlCompact)
                Spacer()
            }

            if bridge.port > 0 {
                Text("127.0.0.1:\(bridge.port) · \(L10n.pick(isZh, "已同步", "Synced")) \(bridge.syncCount)")
                    .font(MacTypography.monoCode)
                    .foregroundStyle(.secondary)
            }

            if bridge.hasDepthPass {
                ScrubbableSliderRow(
                    title: L10n.pick(isZh, "Blender 深度前后切分", "Blender Depth Slice"),
                    value: Double(bridge.depthSplitT) * 100.0,
                    range: 5.0...95.0,
                    unit: "%",
                    decimals: 0,
                    isZh: isZh
                ) { next in
                    model.splitBlenderByDepth(Float(next / 100.0))
                }
            }

            HStack(spacing: 4) {
                Text(L10n.pick(isZh, "白膜色调:", "Map:"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                ForEach([
                    ("gradient_map_cyber_blue", "赛博蓝", "Cyber"),
                    ("gradient_map_retro_warm", "胶片红", "Retro"),
                    ("gradient_map_angel_cyan", "青柠", "Cyan"),
                    ("gradient_map_acid_pop", "霓虹", "Acid"),
                ], id: \.0) { item in
                    Button(L10n.pick(isZh, item.1, item.2)) {
                        model.applyPosterGradientMapPreset(item.0)
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
                }
            }

            HStack(spacing: MacSpacing.sm) {
                Button(bridge.running ? L10n.pick(isZh, "暂停桥接", "Pause") : L10n.pick(isZh, "启动桥接", "Start")) {
                    model.toggleBridgeServer()
                }
                .controlSize(.small)

                Button(L10n.pick(isZh, "冻结图层", "Freeze Layers")) {
                    model.freezeBlenderLayers()
                }
                .controlSize(.small)

                Button(L10n.pick(isZh, "清空", "Clear")) {
                    model.clearBlenderLayers()
                }
                .controlSize(.small)
            }

            Text(
                L10n.pick(
                    isZh,
                    "在 Blender 按 N → Saier 点「Pull」可将 2D 角色卡片放进 3D 场景调整前后遮挡；推回 Holdout 集合/深度/阴影/自发光后自动夹住 2D 图层。",
                    "In Blender (N -> Saier), Pull places your 2D art card inside the 3D scene; Push sends Holdout collections, Depth, Shadow/AO & Emission back around your 2D layers."
                )
            )
            .font(MacTypography.caption)
            .foregroundStyle(.secondary)
        }
        .padding(14)
        .frame(width: 340)
    }
}

/// Non-modal live-preview panel content hosted inside an independent floating `NSPanel`.
struct FilterAdjustmentsPanelContent: View {
    var model: StudioModel

    @State private var selectedMode = 0
    @State private var livePreview = false

    @State private var hueDeg: Double = 0
    @State private var satDelta: Double = 0
    @State private var lightDelta: Double = 0
    @State private var brightness: Double = 0
    @State private var contrast: Double = 0
    @State private var blurRadius: Double = 3.0
    @State private var levelsBlack: Double = 0.0
    @State private var levelsGamma: Double = 1.0
    @State private var levelsWhite: Double = 1.0
    @State private var outlineWidth: Double = 2.0
    @State private var outlineColor: Color = .black
    @State private var shadowOffsetX: Double = 8.0
    @State private var shadowOffsetY: Double = 8.0
    @State private var shadowBlur: Double = 4.0
    @State private var shadowColor: Color = .black
    @State private var grainAmount: Double = 0.12
    @State private var grainMonochrome: Bool = true
    @State private var aberrationShift: Double = 3.0
    @State private var aberrationRadial: Bool = false
    @State private var halftoneCell: Double = 6.0
    @State private var halftoneContrast: Double = 0.75
    @State private var halftoneAngle: Double = 30.0
    @State private var curvePoints: [CGPoint] = [
        CGPoint(x: 0.0, y: 0.0),
        CGPoint(x: 0.35, y: 0.35),
        CGPoint(x: 0.70, y: 0.70),
        CGPoint(x: 1.0, y: 1.0),
    ]
    @State private var activeCurveDrag: Int? = nil
    @State private var gradientStops = MacGradientStop.neutral

    private static let gradientMode = 11

    private let filterModes: [(Int, String, String, String)] = [
        (0, "色相/饱和", "Hue/Sat", "paintpalette"),
        (1, "亮度/对比", "Bright", "sun.max"),
        (2, "色调曲线", "Curves", "point.topleft.down.to.point.bottomright.curvepath"),
        (3, "色阶", "Levels", "slider.vertical.3"),
        (4, "高斯模糊", "Blur", "drop.halffull"),
        (5, "轮廓描边", "Outline", "square.dashed"),
        (6, "颜色反转", "Invert", "circle.lefthalf.filled"),
        (7, "投影", "Shadow", "shadow"),
        (8, "纸纹噪点", "Grain", "sparkles"),
        (9, "色散", "Aberration", "camera.filters"),
        (10, "半调网点", "Halftone", "circle.grid.3x3"),
        (Self.gradientMode, "渐变映射", "Gradient Map", "rectangle.lefthalf.inset.filled"),
    ]

    private func clearPreviewIfNeeded() {
        model.clearFilterPreview()
    }

    private func applyCurrentFilter() {
        switch selectedMode {
        case 0:
            model.applyHueSaturation(hueDeg: Float(hueDeg), satDelta: Float(satDelta), lightDelta: Float(lightDelta))
        case 1:
            model.applyBrightnessContrast(brightness: Float(brightness), contrast: Float(contrast))
        case 2:
            model.applyToneCurves(curvePoints.map { [Float($0.x), Float($0.y)] })
        case 3:
            model.applyLevels(black: Float(levelsBlack), gamma: Float(levelsGamma), white: Float(levelsWhite))
        case 4:
            model.applyGaussianBlur(radius: Float(blurRadius))
        case 5:
            model.applyOutlineStroke(widthPx: Float(outlineWidth), color: outlineColor)
        case 6:
            model.applyInvertColors()
        case 7:
            model.applyDropShadow(offsetX: Float(shadowOffsetX), offsetY: Float(shadowOffsetY), blurRadius: Float(shadowBlur), color: shadowColor)
        case 8:
            model.applyFilmGrain(amount: Float(grainAmount), monochrome: grainMonochrome)
        case 9:
            model.applyChromaticAberration(shiftPx: Float(aberrationShift), radial: aberrationRadial)
        case Self.gradientMode:
            model.applyGradientMap(gradientStops)
        default:
            model.applyHalftoneDots(cellSize: Float(halftoneCell), contrast: Float(halftoneContrast), angleDeg: Float(halftoneAngle))
        }
    }

    private func previewCurrentFilter() {
        switch selectedMode {
        case 0:
            model.previewHueSaturation(hueDeg: Float(hueDeg), satDelta: Float(satDelta), lightDelta: Float(lightDelta))
        case 1:
            model.previewBrightnessContrast(brightness: Float(brightness), contrast: Float(contrast))
        case 2:
            model.previewToneCurves(curvePoints.map { [Float($0.x), Float($0.y)] })
        case 3:
            model.previewLevels(black: Float(levelsBlack), gamma: Float(levelsGamma), white: Float(levelsWhite))
        case 4:
            model.previewGaussianBlur(radius: Float(blurRadius))
        case 5:
            model.previewOutlineStroke(widthPx: Float(outlineWidth), color: outlineColor)
        case 6:
            model.previewInvertColors()
        case 7:
            model.previewDropShadow(offsetX: Float(shadowOffsetX), offsetY: Float(shadowOffsetY), blurRadius: Float(shadowBlur), color: shadowColor)
        case 8:
            model.previewFilmGrain(amount: Float(grainAmount), monochrome: grainMonochrome)
        case 9:
            model.previewChromaticAberration(shiftPx: Float(aberrationShift), radial: aberrationRadial)
        case Self.gradientMode:
            model.previewGradientMap(gradientStops)
        default:
            model.previewHalftoneDots(cellSize: Float(halftoneCell), contrast: Float(halftoneContrast), angleDeg: Float(halftoneAngle))
        }
    }

    private func refreshLivePreviewIfEnabled() {
        guard livePreview, model.showFilterPanel else { return }
        previewCurrentFilter()
    }

    private func resetCurrentMode() {
        switch selectedMode {
        case 0:
            hueDeg = 0; satDelta = 0; lightDelta = 0
        case 1:
            brightness = 0; contrast = 0
        case 2:
            curvePoints = [
                CGPoint(x: 0.0, y: 0.0),
                CGPoint(x: 0.35, y: 0.35),
                CGPoint(x: 0.70, y: 0.70),
                CGPoint(x: 1.0, y: 1.0),
            ]
        case 3:
            levelsBlack = 0.0; levelsGamma = 1.0; levelsWhite = 1.0
        case 4:
            blurRadius = 3.0
        case 5:
            outlineWidth = 2.0; outlineColor = .black
        case 7:
            shadowOffsetX = 8.0; shadowOffsetY = 8.0; shadowBlur = 4.0; shadowColor = .black
        case 8:
            grainAmount = 0.12; grainMonochrome = true
        case 9:
            aberrationShift = 3.0; aberrationRadial = false
        case 10:
            halftoneCell = 6.0; halftoneContrast = 0.75; halftoneAngle = 30.0
        case Self.gradientMode:
            gradientStops = MacGradientStop.neutral
        default:
            break
        }
        refreshLivePreviewIfEnabled()
    }

    var body: some View {
        let isZh = model.isZh
        let activeLayer = model.snapshot.layers.first(where: \.isActive)
        let canFilter = activeLayer?.kindId == "raster" && activeLayer?.locked == false
        let isGradientMode = selectedMode == Self.gradientMode

        VStack(alignment: .leading, spacing: MacSpacing.md) {
            HStack(alignment: .top, spacing: MacSpacing.md) {
                ScrollView {
                    VStack(alignment: .leading, spacing: 3) {
                        ForEach(filterModes, id: \.0) { mode in
                            let selected = selectedMode == mode.0
                            Button {
                                clearPreviewIfNeeded()
                                selectedMode = mode.0
                                refreshLivePreviewIfEnabled()
                            } label: {
                                HStack(spacing: MacSpacing.xs) {
                                    Image(systemName: mode.3)
                                        .font(.system(size: 11))
                                        .foregroundStyle(selected ? Color.accentColor : .secondary)
                                        .frame(width: 14)
                                    Text(L10n.pick(isZh, mode.1, mode.2))
                                        .font(selected ? MacTypography.captionMedium : MacTypography.caption)
                                    Spacer(minLength: 0)
                                }
                                .padding(.horizontal, MacSpacing.sm)
                                .padding(.vertical, 5)
                                .background(
                                    RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous)
                                        .fill(selected ? Color.accentColor.opacity(0.14) : Color.clear)
                                )
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(selected ? [.isSelected] : [])
                        }
                    }
                }
                .frame(width: 118)

                Divider()

                ScrollView {
                    VStack(alignment: .leading, spacing: 10) {
                        switch selectedMode {
                        case 0:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "色相", "Hue"), value: hueDeg, range: -180...180, unit: "°", isZh: isZh) {
                                hueDeg = $0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "饱和度", "Saturation"), value: satDelta * 100, range: -100...100, unit: "%", isZh: isZh) {
                                satDelta = $0 / 100.0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "明度", "Lightness"), value: lightDelta * 100, range: -100...100, unit: "%", isZh: isZh) {
                                lightDelta = $0 / 100.0; refreshLivePreviewIfEnabled()
                            }
                        case 1:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "亮度", "Brightness"), value: brightness * 100, range: -100...100, unit: "%", isZh: isZh) {
                                brightness = $0 / 100.0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "对比度", "Contrast"), value: contrast * 100, range: -100...100, unit: "%", isZh: isZh) {
                                contrast = $0 / 100.0; refreshLivePreviewIfEnabled()
                            }
                        case 2:
                            GeometryReader { geo in
                                let w = geo.size.width
                                let h = geo.size.height
                                ZStack {
                                    RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                                        .fill(MacSurfaceRole.textWellBackground)
                                    Canvas { context, size in
                                        var grid = Path()
                                        for i in 1..<4 {
                                            let t = CGFloat(i) / 4.0
                                            grid.move(to: CGPoint(x: size.width * t, y: 0))
                                            grid.addLine(to: CGPoint(x: size.width * t, y: size.height))
                                            grid.move(to: CGPoint(x: 0, y: size.height * t))
                                            grid.addLine(to: CGPoint(x: size.width, y: size.height * t))
                                        }
                                        context.stroke(grid, with: .color(.primary.opacity(0.08)), lineWidth: 0.75)

                                        let pts = curvePoints.map { CGPoint(x: $0.x * size.width, y: (1.0 - $0.y) * size.height) }
                                        if pts.count >= 2 {
                                            var p = Path()
                                            p.move(to: pts[0])
                                            for pt in pts.dropFirst() {
                                                p.addLine(to: pt)
                                            }
                                            context.stroke(p, with: .color(Color.accentColor), lineWidth: 2)
                                            for pt in pts {
                                                let dot = Path(ellipseIn: CGRect(x: pt.x - 4.5, y: pt.y - 4.5, width: 9, height: 9))
                                                context.fill(dot, with: .color(.white))
                                                context.stroke(dot, with: .color(Color.accentColor), lineWidth: 1.8)
                                            }
                                        }
                                    }
                                }
                                .overlay(
                                    RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                                        .strokeBorder(.primary.opacity(0.14), lineWidth: 0.5)
                                )
                                .contentShape(Rectangle())
                                .gesture(
                                    DragGesture(minimumDistance: 0)
                                        .onChanged { val in
                                            let nx = min(1.0, max(0.0, val.location.x / max(1, w)))
                                            let ny = min(1.0, max(0.0, 1.0 - val.location.y / max(1, h)))
                                            if activeCurveDrag == nil {
                                                var best = 0
                                                var bestD = CGFloat.infinity
                                                for (i, p) in curvePoints.enumerated() {
                                                    let d = hypot(p.x - nx, p.y - ny)
                                                    if d < bestD {
                                                        bestD = d
                                                        best = i
                                                    }
                                                }
                                                activeCurveDrag = best
                                            }
                                            guard let idx = activeCurveDrag else { return }
                                            if idx == 0 {
                                                curvePoints[0] = CGPoint(x: 0, y: ny)
                                            } else if idx == curvePoints.count - 1 {
                                                curvePoints[idx] = CGPoint(x: 1, y: ny)
                                            } else {
                                                let lo = curvePoints[idx - 1].x + 0.04
                                                let hi = curvePoints[idx + 1].x - 0.04
                                                curvePoints[idx] = CGPoint(x: min(hi, max(lo, nx)), y: ny)
                                            }
                                        }
                                        .onEnded { _ in
                                            activeCurveDrag = nil
                                            refreshLivePreviewIfEnabled()
                                        }
                                )
                            }
                            .frame(height: 150)
                            .accessibilityLabel(L10n.pick(isZh, "色调曲线编辑器", "Tone Curve Editor"))
                        case 3:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "黑场", "Black"), value: levelsBlack, range: 0...0.85, decimals: 2, isZh: isZh) {
                                levelsBlack = $0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "灰场 Gamma", "Gamma"), value: levelsGamma, range: 0.2...3.0, decimals: 2, isZh: isZh) {
                                levelsGamma = $0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "白场", "White"), value: levelsWhite, range: max(levelsBlack + 0.05, 0.15)...1.0, decimals: 2, isZh: isZh) {
                                levelsWhite = $0; refreshLivePreviewIfEnabled()
                            }
                        case 4:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "模糊半径", "Blur Radius"), value: blurRadius, range: 0.5...24.0, unit: " px", decimals: 1, isZh: isZh) {
                                blurRadius = $0; refreshLivePreviewIfEnabled()
                            }
                        case 5:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "描边宽度", "Outline Width"), value: outlineWidth, range: 1...24, unit: " px", decimals: 0, isZh: isZh) {
                                outlineWidth = $0; refreshLivePreviewIfEnabled()
                            }
                            ColorPicker(L10n.pick(isZh, "描边颜色", "Outline Color"), selection: $outlineColor, supportsOpacity: false)
                                .font(MacTypography.controlCompact)
                                .onChange(of: outlineColor) { _, _ in refreshLivePreviewIfEnabled() }
                        case 6:
                            Text(L10n.pick(isZh, "将当前栅格图层颜色反转（受选区限制）。", "Inverts colors on the active raster layer (respects selection)."))
                                .font(MacTypography.controlCompact)
                                .foregroundStyle(.secondary)
                                .padding(.vertical, MacSpacing.sm)
                        case 7:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "水平偏移", "Offset X"), value: shadowOffsetX, range: -32...32, unit: " px", decimals: 0, isZh: isZh) {
                                shadowOffsetX = $0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "垂直偏移", "Offset Y"), value: shadowOffsetY, range: -32...32, unit: " px", decimals: 0, isZh: isZh) {
                                shadowOffsetY = $0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "柔边模糊", "Blur"), value: shadowBlur, range: 0...24, unit: " px", decimals: 1, isZh: isZh) {
                                shadowBlur = $0; refreshLivePreviewIfEnabled()
                            }
                            ColorPicker(L10n.pick(isZh, "投影颜色", "Shadow Color"), selection: $shadowColor, supportsOpacity: false)
                                .font(MacTypography.controlCompact)
                                .onChange(of: shadowColor) { _, _ in refreshLivePreviewIfEnabled() }
                        case 8:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "颗粒强度", "Grain"), value: grainAmount * 100, range: 1...40, unit: "%", decimals: 0, isZh: isZh) {
                                grainAmount = $0 / 100.0; refreshLivePreviewIfEnabled()
                            }
                            Toggle(L10n.pick(isZh, "单色纸纹", "Monochrome"), isOn: $grainMonochrome)
                                .font(MacTypography.controlCompact)
                                .onChange(of: grainMonochrome) { _, _ in refreshLivePreviewIfEnabled() }
                        case 9:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "红蓝错位", "Shift"), value: aberrationShift, range: -16...16, unit: " px", decimals: 1, isZh: isZh) {
                                aberrationShift = $0; refreshLivePreviewIfEnabled()
                            }
                            Toggle(L10n.pick(isZh, "径向色散", "Radial"), isOn: $aberrationRadial)
                                .font(MacTypography.controlCompact)
                                .onChange(of: aberrationRadial) { _, _ in refreshLivePreviewIfEnabled() }
                        case Self.gradientMode:
                            GradientMapEditorView(
                                stops: gradientStops,
                                presets: model.snapshot.gradientMapPresets ?? [],
                                isZh: isZh,
                                onPreview: { stops in
                                    if livePreview, model.showFilterPanel {
                                        model.previewGradientMap(stops)
                                    }
                                },
                                onCancelPreview: refreshLivePreviewIfEnabled,
                                onCommit: { stops in
                                    gradientStops = stops
                                    refreshLivePreviewIfEnabled()
                                }
                            )
                            Button(L10n.pick(isZh, "新建渐变映射调整层", "New Gradient Map Layer")) {
                                clearPreviewIfNeeded()
                                model.addGradientMapLayer(gradientStops)
                                model.setShowFilterPanel(false)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.small)
                        default:
                            ScrubbableSliderRow(title: L10n.pick(isZh, "网点大小", "Cell Size"), value: halftoneCell, range: 3...24, unit: " px", decimals: 1, isZh: isZh) {
                                halftoneCell = $0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "网点对比", "Contrast"), value: halftoneContrast * 100, range: 10...100, unit: "%", decimals: 0, isZh: isZh) {
                                halftoneContrast = $0 / 100.0; refreshLivePreviewIfEnabled()
                            }
                            ScrubbableSliderRow(title: L10n.pick(isZh, "网屏角度", "Angle"), value: halftoneAngle, range: 0...90, unit: "°", decimals: 0, isZh: isZh) {
                                halftoneAngle = $0; refreshLivePreviewIfEnabled()
                            }
                        }
                        Spacer(minLength: 0)
                    }
                    .frame(maxWidth: .infinity, alignment: .leading)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }

            Divider()

            HStack(spacing: MacSpacing.xs) {
                Toggle(
                    L10n.pick(isZh, "实时预览", "Live Preview"),
                    isOn: $livePreview
                )
                .toggleStyle(.checkbox)
                .controlSize(.small)
                .font(MacTypography.caption)
                .disabled(isGradientMode && !canFilter)
                .onChange(of: livePreview) { _, enabled in
                    if enabled {
                        refreshLivePreviewIfEnabled()
                    } else {
                        clearPreviewIfNeeded()
                    }
                }

                Button(L10n.reset(isZh: isZh)) {
                    resetCurrentMode()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                Spacer()

                Button(L10n.cancel(isZh: isZh), role: .cancel) {
                    clearPreviewIfNeeded()
                    model.setShowFilterPanel(false)
                }
                .buttonStyle(.bordered)
                .controlSize(.small)
                .keyboardShortcut(.cancelAction)

                Button(isGradientMode ? L10n.pick(isZh, "应用到图层", "Apply to Layer") : L10n.apply(isZh: isZh)) {
                    applyCurrentFilter()
                    model.setShowFilterPanel(false)
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(isGradientMode && !canFilter)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(MacSpacing.md)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .onDisappear {
            clearPreviewIfNeeded()
        }
        .onChange(of: model.showFilterPanel) { _, visible in
            if visible {
                refreshLivePreviewIfEnabled()
            } else {
                clearPreviewIfNeeded()
            }
        }
        .onChange(of: activeLayer?.id) { _, _ in
            guard model.showFilterPanel else { return }
            clearPreviewIfNeeded()
            if !isGradientMode || canFilter {
                refreshLivePreviewIfEnabled()
            }
        }
    }
}

struct CanvasResizeSheet: View {
    var model: StudioModel
    @Environment(\.dismiss) private var dismiss

    @State private var widthText: String = "1024"
    @State private var heightText: String = "1024"
    @State private var anchorCenter: Bool = true

    var body: some View {
        let isZh = model.isZh

        VStack(alignment: .leading, spacing: 14) {
            Text(L10n.pick(isZh, "调整画布尺寸", "Resize Canvas"))
                .font(.headline)

            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: MacSpacing.xxs) {
                    Text(L10n.pick(isZh, "宽度 (px)", "Width (px)"))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                    TextField("Width", text: $widthText)
                        .textFieldStyle(.roundedBorder)
                        .monospacedDigit()
                        .accessibilityLabel(L10n.pick(isZh, "画布宽度（像素）", "Canvas Width in Pixels"))
                }

                VStack(alignment: .leading, spacing: MacSpacing.xxs) {
                    Text(L10n.pick(isZh, "高度 (px)", "Height (px)"))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                    TextField("Height", text: $heightText)
                        .textFieldStyle(.roundedBorder)
                        .monospacedDigit()
                        .accessibilityLabel(L10n.pick(isZh, "画布高度（像素）", "Canvas Height in Pixels"))
                }
            }

            HStack(spacing: MacSpacing.xs) {
                ForEach([(1024, 1024), (2048, 2048), (1920, 1080), (2480, 3508)], id: \.0) { preset in
                    Button("\(preset.0)×\(preset.1)") {
                        widthText = "\(preset.0)"
                        heightText = "\(preset.1)"
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
            }

            Toggle(L10n.pick(isZh, "以画布中心锚定裁剪/扩展", "Anchor around center"), isOn: $anchorCenter)
                .controlSize(.small)

            HStack {
                Spacer()
                Button(L10n.cancel(isZh: isZh), role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button(L10n.pick(isZh, "确定", "Resize")) {
                    let w = UInt32(widthText.trimmingCharacters(in: .whitespaces)) ?? model.snapshot.canvasWidth
                    let h = UInt32(heightText.trimmingCharacters(in: .whitespaces)) ?? model.snapshot.canvasHeight
                    model.resizeCanvas(width: max(64, min(8192, w)), height: max(64, min(8192, h)), anchorCenter: anchorCenter)
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
        }
        .padding(18)
        .frame(width: 360)
        .onAppear {
            widthText = "\(model.snapshot.canvasWidth)"
            heightText = "\(model.snapshot.canvasHeight)"
        }
    }
}

struct AiCleanupSheet: View {
    var model: StudioModel
    @Environment(\.dismiss) private var dismiss

    @State private var promptText: String = ""
    @State private var selectedStyle: String = "cel_closed"
    @State private var privacyConfirmed: Bool = false

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let needsKey = snap.aiProvider == "gemini" && snap.aiGeminiKeySource == "none"
        let canRun = !snap.aiCleanupRunning && (snap.aiPrivacyAcknowledged || privacyConfirmed) && !needsKey

        VStack(alignment: .leading, spacing: 14) {
            HStack(spacing: MacSpacing.sm) {
                Label(
                    L10n.pick(isZh, "AI 清稿勾线", "AI Lineart Cleanup"),
                    systemImage: "sparkles"
                )
                .font(MacTypography.panelTitle)

                Spacer()

                Text(snap.aiProvider == "codex" ? "Codex CLI" : "Gemini")
                    .font(MacTypography.captionMedium)
                    .foregroundStyle(Color.accentColor)
                    .padding(.horizontal, 8)
                    .padding(.vertical, 3)
                    .background(Color.accentColor.opacity(0.14), in: Capsule())
            }

            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                HStack(spacing: MacSpacing.sm) {
                    Text(L10n.pick(isZh, "处理范围", "ROI Scope"))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    if snap.hasSelection {
                        let sizeLabel = snap.activeSelectionSizeDoc.map { "\($0[0])×\($0[1]) px" } ?? ""
                        Label(
                            L10n.pick(isZh, "当前选区 \(sizeLabel)", "Selection ROI \(sizeLabel)"),
                            systemImage: "selection.pin.in.out"
                        )
                        .font(MacTypography.captionMedium)
                    } else {
                        Label(
                            L10n.pick(isZh, "草稿图层有效内容边界", "Draft Layer Bounds"),
                            systemImage: "square.dashed"
                        )
                        .font(MacTypography.captionMedium)
                    }
                }

                HStack(spacing: MacSpacing.sm) {
                    Text(L10n.pick(isZh, "当前笔刷", "Active Brush"))
                        .font(MacTypography.caption)
                        .foregroundStyle(.secondary)
                    Spacer()
                    Circle()
                        .fill(model.primaryColor)
                        .frame(width: 10, height: 10)
                        .overlay(Circle().strokeBorder(.primary.opacity(0.25), lineWidth: 0.5))
                    Text("\(snap.tool) · \(String(format: "%.1f", snap.brushRadius)) px")
                        .font(MacTypography.monoCode)
                }
            }
            .padding(MacSpacing.sm)
            .background(.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous))

            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                Text(L10n.pick(isZh, "线稿风格", "Line Style"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                Picker(
                    L10n.pick(isZh, "线稿风格", "Line Style"),
                    selection: $selectedStyle
                ) {
                    Text(L10n.pick(isZh, "赛璐璐闭合线", "Cel Closed")).tag("cel_closed")
                    Text(L10n.pick(isZh, "日漫张力线", "Manga Dynamic")).tag("manga_dynamic")
                    Text(L10n.pick(isZh, "铅笔素描感", "Sketch Pencil")).tag("sketch_pencil")
                    Text(L10n.pick(isZh, "保留手绘笔触", "Keep Hand-Drawn")).tag("keep_hand_drawn")
                }
                .pickerStyle(.segmented)
                .labelsHidden()
            }

            VStack(alignment: .leading, spacing: MacSpacing.xs) {
                Text(L10n.pick(isZh, "补充提示词（可选）", "Custom Prompt (Optional)"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                TextField(
                    L10n.pick(isZh, "例如：闭合外轮廓、保留睫毛细节、减少杂线…", "e.g., clean closed outer contour, keep eyelash detail…"),
                    text: $promptText
                )
                .textFieldStyle(.roundedBorder)
            }

            if needsKey {
                HStack(spacing: MacSpacing.xs) {
                    Image(systemName: "key.slash")
                        .foregroundStyle(.orange)
                    Text(
                        L10n.pick(
                            isZh,
                            "未检测到 Gemini API 密钥。请先在「设置 → AI 协同」中存入钥匙串或设置环境变量。",
                            "No Gemini API key found. Configure it in Settings → AI Assist or via environment variable."
                        )
                    )
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                }
                .padding(MacSpacing.sm)
                .background(Color.orange.opacity(0.10), in: RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
            }

            if !snap.aiPrivacyAcknowledged {
                VStack(alignment: .leading, spacing: MacSpacing.xs) {
                    Toggle(
                        isOn: $privacyConfirmed
                    ) {
                        Text(
                            L10n.pick(
                                isZh,
                                "确认将当前 ROI 草稿区域图像（及同 ROI 内可见参考线稿，如有；隐藏图层与隐藏分组绝不上传）发送至所选 AI 服务方进行清稿（结果将以非破坏性分支提案返回）。",
                                "Confirm sending the current ROI draft image (and any visible reference lineart in the same ROI; hidden layers/groups are never uploaded) to the selected AI provider for cleanup (returned as a non-destructive branch proposal)."
                            )
                        )
                        .font(MacTypography.caption)
                    }
                    .controlSize(.small)
                }
                .padding(MacSpacing.sm)
                .background(Color.accentColor.opacity(0.08), in: RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
            }

            if let err = snap.aiCleanupError, !err.isEmpty {
                HStack(alignment: .top, spacing: MacSpacing.xs) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(.red)
                    Text(err)
                        .font(MacTypography.caption)
                        .foregroundStyle(.red)
                        .lineLimit(4)
                }
                .padding(MacSpacing.sm)
                .background(Color.red.opacity(0.10), in: RoundedRectangle(cornerRadius: MacRadius.sm, style: .continuous))
            }

            HStack {
                Spacer()
                Button(L10n.cancel(isZh: isZh), role: .cancel) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)

                Button(L10n.pick(isZh, "开始清稿", "Run Cleanup")) {
                    if !snap.aiPrivacyAcknowledged && privacyConfirmed {
                        model.acknowledgeAiPrivacy()
                    }
                    model.setAiLineStyle(selectedStyle)
                    model.startAiLineartCleanup(
                        prompt: promptText.trimmingCharacters(in: .whitespacesAndNewlines),
                        style: selectedStyle,
                        provider: nil
                    )
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(!canRun)
            }
        }
        .padding(18)
        .frame(width: 440)
        .onAppear {
            selectedStyle = snap.aiLineStyle
            privacyConfirmed = snap.aiPrivacyAcknowledged
        }
    }
}
