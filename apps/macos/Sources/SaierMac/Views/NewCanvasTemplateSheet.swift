import SwiftUI

/// Native macOS Sheet for creating canvases from print & merchandise templates
/// (can badges, doujinshi books/covers with spine, acrylic standees/keychains, paper goods).
struct NewCanvasTemplateSheet: View {
    var model: StudioModel

    @Environment(\.dismiss) private var dismiss

    @State private var selectedCategory: String = "badge"
    @State private var selectedPresetId: String = "badge_58_circle"
    @State private var customTitle: String = ""
    @State private var trimWidthMm: Double = 58
    @State private var trimHeightMm: Double = 58
    @State private var bleedMm: Double = 6
    @State private var safeMarginMm: Double = 5
    @State private var spineWidthMm: Double = 0
    @State private var hasSpine: Bool = false
    @State private var dpi: Double = 350
    @State private var transparentBg: Bool = false
    @State private var enableSoftProof: Bool = true
    @State private var showTrimMask: Bool = true
    @State private var loaded: Bool = false

    private let categories: [(id: String, zh: String, en: String, icon: String)] = [
        ("badge", "吧唧徽章", "Badges", "circle.circle"),
        ("book", "本子印刷", "Books", "book"),
        ("acrylic", "立牌挂件", "Acrylic", "sparkles.rectangle.stack"),
        ("paper", "纸品票根", "Paper", "rectangle.portrait"),
    ]

    private var filteredPresets: [MacPrintTemplatePreset] {
        model.printTemplatePresets.filter { $0.spec.category == selectedCategory }
    }

    private var activePreset: MacPrintTemplatePreset? {
        model.printTemplatePresets.first { $0.spec.id == selectedPresetId }
            ?? filteredPresets.first
            ?? model.printTemplatePresets.first
    }

    private var draftSpec: MacPrintTemplateSpec {
        let base = activePreset?.spec ?? MacPrintTemplateSpec.fallbackBadge58
        return MacPrintTemplateSpec(
            schema: base.schema,
            id: base.id,
            nameZh: base.nameZh,
            nameEn: base.nameEn,
            noteZh: base.noteZh,
            noteEn: base.noteEn,
            category: base.category,
            shape: base.shape,
            trimWidthMm: Float(max(5, trimWidthMm)),
            trimHeightMm: Float(max(5, trimHeightMm)),
            bleedMm: Float(max(0, bleedMm)),
            safeMarginMm: Float(max(0, safeMarginMm)),
            safeMarginBottomMm: base.safeMarginBottomMm,
            cornerRadiusMm: base.cornerRadiusMm,
            spineWidthMm: hasSpine ? Float(max(0.5, spineWidthMm)) : nil,
            punchHoleMm: base.punchHoleMm,
            standeeSlotMm: base.standeeSlotMm,
            dpi: Float(max(72, dpi)),
            transparentBackground: transparentBg,
            recommendedSoftProof: base.recommendedSoftProof,
            visible: true,
            showTrimMask: showTrimMask,
            maskOpacity: 0.42
        )
    }

    private var resolvedPixels: (width: UInt32, height: UInt32) {
        let s = draftSpec
        let totalW = (s.spineWidthMm ?? 0) > 0 ? (s.trimWidthMm * 2 + (s.spineWidthMm ?? 0) + s.bleedMm * 2) : (s.trimWidthMm + s.bleedMm * 2)
        let totalH = s.trimHeightMm + s.bleedMm * 2
        let w = max(64, min(16384, Int((totalW * s.dpi / 25.4).rounded())))
        let h = max(64, min(16384, Int((totalH * s.dpi / 25.4).rounded())))
        return (UInt32(w), UInt32(h))
    }

    var body: some View {
        let isZh = model.isZh
        VStack(alignment: .leading, spacing: 0) {
            HStack {
                Text(L10n.pick(isZh, "新建制品模板画布", "New Print & Merch Canvas"))
                    .font(MacTypography.panelTitle)
                Spacer()
                Text(L10n.pick(isZh, "辅助线与遮罩仅用于预览，导出默认不写入像素", "Guides & mask are display-only (excluded from exports)"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
            }
            .padding(.horizontal, MacSpacing.lg)
            .padding(.top, MacSpacing.lg)
            .padding(.bottom, MacSpacing.sm)

            Divider()

            HStack(alignment: .top, spacing: 0) {
                // Left column: category pills + preset list
                VStack(alignment: .leading, spacing: MacSpacing.sm) {
                    Picker("", selection: $selectedCategory) {
                        ForEach(categories, id: \.id) { cat in
                            Text(L10n.pick(isZh, cat.zh, cat.en)).tag(cat.id)
                        }
                    }
                    .pickerStyle(.segmented)
                    .labelsHidden()
                    .onChange(of: selectedCategory) { _, _ in
                        if let first = filteredPresets.first {
                            applyPreset(first)
                        }
                    }

                    ScrollView {
                        VStack(spacing: 6) {
                            ForEach(filteredPresets, id: \.spec.id) { preset in
                                let isSelected = preset.spec.id == selectedPresetId
                                Button {
                                    applyPreset(preset)
                                } label: {
                                    HStack(alignment: .top, spacing: 8) {
                                        VStack(alignment: .leading, spacing: 2) {
                                            Text(L10n.pick(isZh, preset.spec.nameZh, preset.spec.nameEn))
                                                .font(MacTypography.controlStrong)
                                                .foregroundStyle(.primary)
                                                .lineLimit(1)
                                            Text(L10n.pick(isZh, preset.spec.noteZh ?? "", preset.spec.noteEn ?? ""))
                                                .font(MacTypography.caption)
                                                .foregroundStyle(.secondary)
                                                .lineLimit(2)
                                        }
                                        Spacer(minLength: 4)
                                        Text("\(Int(preset.spec.dpi)) DPI")
                                            .font(MacTypography.micro)
                                            .foregroundStyle(.secondary)
                                            .padding(.horizontal, 5)
                                            .padding(.vertical, 2)
                                            .background(.quaternary.opacity(0.6), in: Capsule())
                                    }
                                    .padding(8)
                                    .frame(maxWidth: .infinity, alignment: .leading)
                                    .background(
                                        isSelected ? Color.accentColor.opacity(0.14) : MacSurfaceRole.cardWellBackground,
                                        in: RoundedRectangle(cornerRadius: MacRadius.sm)
                                    )
                                    .overlay(
                                        RoundedRectangle(cornerRadius: MacRadius.sm)
                                            .strokeBorder(isSelected ? Color.accentColor.opacity(0.65) : Color.clear, lineWidth: 1)
                                    )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                    }
                }
                .padding(MacSpacing.md)
                .frame(width: 310)

                Divider()

                // Right column: preview + numeric parameters
                VStack(alignment: .leading, spacing: MacSpacing.md) {
                    PrintTemplatePreviewBox(spec: draftSpec, transparentBg: transparentBg)
                        .frame(height: 180)
                        .frame(maxWidth: .infinity)
                        .background(MacSurfaceRole.cardWellBackground, in: RoundedRectangle(cornerRadius: MacRadius.sm))

                    let px = resolvedPixels
                    HStack {
                        Text("\(px.width) × \(px.height) px")
                            .font(MacTypography.monoValue)
                        Spacer()
                        Text(String(format: "%.1f × %.1f mm", draftSpec.totalWidthMm, draftSpec.totalHeightMm))
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                    }

                    Grid(alignment: .leading, horizontalSpacing: 10, verticalSpacing: 8) {
                        GridRow {
                            Text(L10n.pick(isZh, "成品宽 (mm)", "Trim W (mm)")).font(MacTypography.caption).foregroundStyle(.secondary)
                            TextField("", value: $trimWidthMm, format: .number).textFieldStyle(.roundedBorder)
                            Text(L10n.pick(isZh, "成品高 (mm)", "Trim H (mm)")).font(MacTypography.caption).foregroundStyle(.secondary)
                            TextField("", value: $trimHeightMm, format: .number).textFieldStyle(.roundedBorder)
                        }
                        GridRow {
                            Text(L10n.pick(isZh, "出血 (mm)", "Bleed (mm)")).font(MacTypography.caption).foregroundStyle(.secondary)
                            TextField("", value: $bleedMm, format: .number).textFieldStyle(.roundedBorder)
                            Text(L10n.pick(isZh, "安全区 (mm)", "Safe (mm)")).font(MacTypography.caption).foregroundStyle(.secondary)
                            TextField("", value: $safeMarginMm, format: .number).textFieldStyle(.roundedBorder)
                        }
                        if hasSpine {
                            GridRow {
                                Text(L10n.pick(isZh, "书脊厚 (mm)", "Spine (mm)")).font(MacTypography.caption).foregroundStyle(.secondary)
                                TextField("", value: $spineWidthMm, format: .number).textFieldStyle(.roundedBorder)
                                Color.clear.frame(height: 1)
                                Color.clear.frame(height: 1)
                            }
                        }
                    }

                    HStack(spacing: 8) {
                        Text("DPI").font(MacTypography.caption).foregroundStyle(.secondary)
                        ForEach([300.0, 350.0, 600.0], id: \.self) { val in
                            Button("\(Int(val))") { dpi = val }
                                .buttonStyle(.bordered)
                                .tint(abs(dpi - val) < 1 ? .accentColor : .secondary)
                                .controlSize(.mini)
                        }
                        Spacer()
                    }

                    VStack(alignment: .leading, spacing: 6) {
                        Toggle(L10n.pick(isZh, "透明背景（适合立牌 / 挂件 / 透卡）", "Transparent background (acrylic / clear card)"), isOn: $transparentBg)
                        Toggle(L10n.pick(isZh, "开启成品外围遮罩预览（压暗裁切外圈）", "Dim area outside trim contour"), isOn: $showTrimMask)
                        Toggle(L10n.pick(isZh, "同时开启 CMYK 软打样 (Japan Color 2001)", "Enable CMYK soft proof preview"), isOn: $enableSoftProof)
                    }
                    .font(MacTypography.controlCompact)

                    Spacer(minLength: 0)
                }
                .padding(MacSpacing.md)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(height: 440)

            Divider()

            HStack {
                HStack(spacing: 12) {
                    legendDot(Color(red: 0.94, green: 0.27, blue: 0.27), L10n.pick(isZh, "出血", "Bleed"))
                    legendDot(Color(red: 0.02, green: 0.71, blue: 0.83), L10n.pick(isZh, "裁切/成品", "Trim"))
                    legendDot(Color(red: 0.13, green: 0.77, blue: 0.37), L10n.pick(isZh, "安全区", "Safe"))
                    legendDot(Color(red: 0.96, green: 0.62, blue: 0.04), L10n.pick(isZh, "书脊折线", "Fold"))
                    legendDot(Color(red: 0.66, green: 0.33, blue: 0.97), L10n.pick(isZh, "孔位/插槽", "Hole/Slot"))
                }
                Spacer()
                Button(L10n.pick(isZh, "取消", "Cancel")) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                Button(L10n.pick(isZh, "创建画布", "Create Canvas")) {
                    let spec = draftSpec
                    let px = resolvedPixels
                    let title = customTitle.trimmingCharacters(in: .whitespacesAndNewlines)
                    let finalTitle = title.isEmpty ? L10n.pick(isZh, spec.nameZh, spec.nameEn) : title
                    model.newDocumentTabWithTemplate(
                        width: px.width,
                        height: px.height,
                        dpi: spec.dpi,
                        transparentBg: transparentBg,
                        printTemplate: spec,
                        enableSoftProof: enableSoftProof,
                        title: finalTitle
                    )
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
            }
            .padding(MacSpacing.md)
        }
        .frame(width: 720)
        .preferredColorScheme(model.preferredColorScheme)
        .onAppear {
            guard !loaded else { return }
            loaded = true
            if let first = model.printTemplatePresets.first(where: { $0.spec.category == selectedCategory }) ?? model.printTemplatePresets.first {
                selectedCategory = first.spec.category
                applyPreset(first)
            }
        }
    }

    private func applyPreset(_ preset: MacPrintTemplatePreset) {
        let s = preset.spec
        selectedPresetId = s.id
        trimWidthMm = Double(s.trimWidthMm)
        trimHeightMm = Double(s.trimHeightMm)
        bleedMm = Double(s.bleedMm)
        safeMarginMm = Double(s.safeMarginMm)
        if let sp = s.spineWidthMm, sp > 0 {
            hasSpine = true
            spineWidthMm = Double(sp)
        } else {
            hasSpine = false
            spineWidthMm = 0
        }
        dpi = Double(s.dpi)
        transparentBg = s.transparentBackground
        enableSoftProof = s.recommendedSoftProof != "off"
        showTrimMask = s.showTrimMask
    }

    private func legendDot(_ color: Color, _ label: String) -> some View {
        HStack(spacing: 4) {
            Circle().fill(color).frame(width: 7, height: 7)
            Text(label).font(MacTypography.micro).foregroundStyle(.secondary)
        }
    }
}

private struct PrintTemplatePreviewBox: View {
    let spec: MacPrintTemplateSpec
    let transparentBg: Bool

    var body: some View {
        Canvas { context, size in
            let totalW = max(1, CGFloat(spec.totalWidthMm))
            let totalH = max(1, CGFloat(spec.totalHeightMm))
            let pad: CGFloat = 18
            let scale = min((size.width - pad * 2) / totalW, (size.height - pad * 2) / totalH)
            let dw = totalW * scale
            let dh = totalH * scale
            let ox = (size.width - dw) * 0.5
            let oy = (size.height - dh) * 0.5
            let canvasRect = CGRect(x: ox, y: oy, width: dw, height: dh)

            // Paper / transparent checker fill
            if transparentBg {
                context.fill(Path(canvasRect), with: .color(Color.gray.opacity(0.18)))
                let step: CGFloat = 8
                var y = canvasRect.minY
                var row = 0
                while y < canvasRect.maxY {
                    var x = canvasRect.minX
                    var col = row % 2
                    while x < canvasRect.maxX {
                        if col % 2 == 0 {
                            let cw = min(step, canvasRect.maxX - x)
                            let ch = min(step, canvasRect.maxY - y)
                            context.fill(Path(CGRect(x: x, y: y, width: cw, height: ch)), with: .color(.white.opacity(0.45)))
                        }
                        x += step
                        col += 1
                    }
                    y += step
                    row += 1
                }
            } else {
                context.fill(Path(canvasRect), with: .color(Color(red: 0.985, green: 0.98, blue: 0.968)))
            }

            let bx = CGFloat(spec.bleedMm) * scale
            let trimRect = canvasRect.insetBy(dx: bx, dy: bx)
            let cornerR = CGFloat(spec.cornerRadiusMm) * scale
            let trimPath = shapePath(in: trimRect, shape: spec.shape, cornerRadius: cornerR)

            if spec.showTrimMask {
                var mask = Path()
                mask.addRect(canvasRect)
                mask.addPath(trimPath)
                context.fill(mask, with: .color(.black.opacity(0.36)), style: FillStyle(eoFill: true))
            }

            let bleedPath = shapePath(in: canvasRect, shape: spec.shape, cornerRadius: cornerR + bx)
            context.stroke(bleedPath, with: .color(Color(red: 0.94, green: 0.27, blue: 0.27)), style: StrokeStyle(lineWidth: 1.1, dash: [4, 3]))
            context.stroke(trimPath, with: .color(Color(red: 0.02, green: 0.71, blue: 0.83)), lineWidth: 1.5)

            if let spine = spec.spineWidthMm, spine > 0 {
                let pageW = CGFloat(spec.trimWidthMm) * scale
                let spineW = CGFloat(spine) * scale
                let leftX = trimRect.minX + pageW
                let rightX = leftX + spineW
                var fp = Path()
                fp.move(to: CGPoint(x: leftX, y: canvasRect.minY))
                fp.addLine(to: CGPoint(x: leftX, y: canvasRect.maxY))
                fp.move(to: CGPoint(x: rightX, y: canvasRect.minY))
                fp.addLine(to: CGPoint(x: rightX, y: canvasRect.maxY))
                context.stroke(fp, with: .color(Color(red: 0.96, green: 0.62, blue: 0.04)), style: StrokeStyle(lineWidth: 1.2, dash: [4, 3]))

                let sm = CGFloat(spec.safeMarginMm) * scale
                let backRect = CGRect(x: trimRect.minX + sm, y: trimRect.minY + sm, width: max(1, pageW - sm * 2), height: max(1, trimRect.height - sm * 2))
                let frontRect = CGRect(x: rightX + sm, y: trimRect.minY + sm, width: max(1, pageW - sm * 2), height: max(1, trimRect.height - sm * 2))
                context.stroke(Path(backRect), with: .color(Color(red: 0.13, green: 0.77, blue: 0.37)), style: StrokeStyle(lineWidth: 1.0, dash: [4, 3]))
                context.stroke(Path(frontRect), with: .color(Color(red: 0.13, green: 0.77, blue: 0.37)), style: StrokeStyle(lineWidth: 1.0, dash: [4, 3]))
            } else {
                let sm = CGFloat(spec.safeMarginMm) * scale
                let smb = CGFloat(spec.safeMarginBottomMm ?? spec.safeMarginMm) * scale
                let safeRect = CGRect(
                    x: trimRect.minX + sm,
                    y: trimRect.minY + sm,
                    width: max(1, trimRect.width - sm * 2),
                    height: max(1, trimRect.height - sm - smb)
                )
                let sp = shapePath(in: safeRect, shape: spec.shape, cornerRadius: max(0, cornerR - sm))
                context.stroke(sp, with: .color(Color(red: 0.13, green: 0.77, blue: 0.37)), style: StrokeStyle(lineWidth: 1.0, dash: [4, 3]))
            }

            if let punch = spec.punchHoleMm {
                let r = max(2, CGFloat(punch.diameterMm * 0.5) * scale)
                let cx = trimRect.midX
                let cy = trimRect.minY + CGFloat(punch.offsetTopMm) * scale
                context.stroke(
                    Path(ellipseIn: CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2)),
                    with: .color(Color(red: 0.66, green: 0.33, blue: 0.97)),
                    style: StrokeStyle(lineWidth: 1.1, dash: [3, 2])
                )
            }

            if let slot = spec.standeeSlotMm {
                let sw = CGFloat(slot.widthMm) * scale
                let sh = max(2, CGFloat(slot.heightMm) * scale)
                let sr = CGRect(x: trimRect.midX - sw * 0.5, y: trimRect.maxY - sh, width: sw, height: sh)
                context.stroke(
                    Path(sr),
                    with: .color(Color(red: 0.66, green: 0.33, blue: 0.97)),
                    style: StrokeStyle(lineWidth: 1.1, dash: [3, 2])
                )
            }
        }
    }

    private func shapePath(in rect: CGRect, shape: String, cornerRadius: CGFloat) -> Path {
        switch shape {
        case "circle":
            return Path(ellipseIn: rect)
        case "rounded_rect":
            let r = min(cornerRadius, min(rect.width, rect.height) * 0.5)
            return Path(roundedRect: rect, cornerRadius: r)
        case "heart":
            var raw: [CGPoint] = []
            var minX = CGFloat.infinity, maxX = -CGFloat.infinity
            var minY = CGFloat.infinity, maxY = -CGFloat.infinity
            let n = 80
            for i in 0..<n {
                let t = Double(i) / Double(n) * 2.0 * .pi
                let rx = CGFloat(16.0 * pow(sin(t), 3))
                let ry = CGFloat(-(13.0 * cos(t) - 5.0 * cos(2 * t) - 2.0 * cos(3 * t) - cos(4 * t)))
                minX = min(minX, rx); maxX = max(maxX, rx)
                minY = min(minY, ry); maxY = max(maxY, ry)
                raw.append(CGPoint(x: rx, y: ry))
            }
            let rw = max(1e-4, maxX - minX)
            let rh = max(1e-4, maxY - minY)
            var p = Path()
            for (i, pt) in raw.enumerated() {
                let mapped = CGPoint(
                    x: rect.minX + (pt.x - minX) / rw * rect.width,
                    y: rect.minY + (pt.y - minY) / rh * rect.height
                )
                if i == 0 { p.move(to: mapped) } else { p.addLine(to: mapped) }
            }
            p.closeSubpath()
            return p
        default:
            return Path(rect)
        }
    }
}
