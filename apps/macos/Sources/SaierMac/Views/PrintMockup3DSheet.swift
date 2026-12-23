import AppKit
import SwiftUI

private enum MockupCameraPreset: String, CaseIterable, Identifiable {
    case front
    case hero
    case side
    case back

    var id: String { rawValue }

    func label(isZh: Bool) -> String {
        switch self {
        case .front: return isZh ? "正面" : "Front"
        case .hero: return "3/4"
        case .side: return isZh ? "侧厚" : "Edge"
        case .back: return isZh ? "背面" : "Back"
        }
    }
}

struct PrintMockup3DSheet: View {
    var model: StudioModel
    @Environment(\.dismiss) private var dismiss

    @State private var preset: String = "round_badge"
    @State private var finish: String = "foil"
    @State private var spineMm: Double = 8.0
    @State private var acrylicDieCut: Bool = true
    @State private var acrylicPrintMode: UInt32 = 0
    @State private var acrylicGlare: Bool = true
    @State private var acrylicMarginMm: Double = 3.5
    @State private var softProof: Bool = false
    @State private var activeCameraPreset: MockupCameraPreset? = .hero
    @State private var yaw: Double = -0.34
    @State private var pitch: Double = 0.18
    @State private var dragBaseYaw: Double = -0.34
    @State private var dragBasePitch: Double = 0.18
    @State private var previewImage: CGImage? = nil
    @State private var renderError: String? = nil

    private var isZh: Bool { model.snapshot.locale == "zh" }
    private var isDark: Bool { model.snapshot.darkTheme }

    private var presets: [(id: String, zh: String, en: String, symbol: String)] {
        [
            ("round_badge", "58mm 圆吧唧", "58mm Round", "circle"),
            ("heart_badge", "心形吧唧", "Heart Badge", "heart"),
            ("book_cover", "B5 封面书脊", "B5 Cover", "book"),
            ("acrylic_standee", "15cm 立牌", "15cm Standee", "cube.transparent"),
        ]
    }

    private var finishes: [(id: String, zh: String, en: String)] {
        [
            ("glossy", "亮膜", "Glossy"),
            ("foil", "烫金", "Foil"),
            ("glitter", "双闪", "Glitter"),
            ("holo", "镭射", "Holo"),
        ]
    }

    private var stageBackground: Color {
        isDark
            ? Color(red: 0.043, green: 0.063, blue: 0.106)
            : Color(red: 0.847, green: 0.863, blue: 0.890)
    }

    var body: some View {
        VStack(spacing: 0) {
            // Header chrome (44pt)
            HStack(spacing: 10) {
                HStack(spacing: 8) {
                    Image(systemName: "cube.transparent")
                        .font(.system(size: 14, weight: .medium))
                        .foregroundStyle(.secondary)
                    Text(L10n.pick(isZh, "3D 实物样机预览", "3D Print Mockup"))
                        .font(.system(size: 13, weight: .semibold))
                    Text("wgpu · PBR")
                        .font(.system(size: 10, weight: .medium, design: .monospaced))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 7)
                        .padding(.vertical, 2)
                        .background(
                            Capsule()
                                .fill(Color.primary.opacity(0.06))
                                .overlay(Capsule().strokeBorder(Color.primary.opacity(0.10), lineWidth: 1))
                        )
                }

                Spacer()

                Button {
                    model.runPluginAction(
                        pluginId: "saier_print_mockup",
                        actionId: "render_blender_mockup",
                        params: ["template": preset]
                    )
                    dismiss()
                } label: {
                    Label(L10n.pick(isZh, "Blender 高清导出", "Blender Render"), systemImage: "sparkles")
                }
                .controlSize(.small)

                Button(L10n.pick(isZh, "关闭", "Close")) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                .controlSize(.small)
            }
            .padding(.horizontal, 16)
            .frame(height: 44)
            .background(Color(nsColor: .windowBackgroundColor))

            Divider()

            // Studio split body: full-height stage + 268pt Pro Inspector
            HStack(spacing: 0) {
                // Left 3D Stage + Floating Camera HUD
                ZStack {
                    stageBackground

                    if let cg = previewImage {
                        Image(decorative: cg, scale: 2.0)
                            .resizable()
                            .aspectRatio(contentMode: .fit)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                    } else {
                        VStack(spacing: 8) {
                            Image(systemName: "cube")
                                .font(.system(size: 30))
                                .foregroundStyle(.secondary)
                            Text(
                                renderError
                                    ?? L10n.pick(isZh, "正在准备原生 GPU 3D 样机…", "Preparing native GPU 3D mockup…")
                            )
                            .font(.callout)
                            .foregroundStyle(.secondary)
                        }
                    }

                    VStack {
                        Spacer()
                        cameraHud
                            .padding(.bottom, 14)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .clipped()
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(minimumDistance: 0)
                        .onChanged { value in
                            activeCameraPreset = nil
                            yaw = dragBaseYaw + Double(value.translation.width) * 0.011
                            pitch = max(-0.95, min(0.95, dragBasePitch + Double(value.translation.height) * 0.009))
                            rerender()
                        }
                        .onEnded { _ in
                            dragBaseYaw = yaw
                            dragBasePitch = pitch
                        }
                )

                Divider()

                // Right 268pt Pro Inspector
                ScrollView(.vertical) {
                    VStack(alignment: .leading, spacing: 0) {
                        inspectorSection(title: L10n.pick(isZh, "制品模板", "Product")) {
                            LazyVGrid(
                                columns: [
                                    GridItem(.flexible(), spacing: 6),
                                    GridItem(.flexible(), spacing: 6),
                                ],
                                spacing: 6
                            ) {
                                ForEach(presets, id: \.id) { item in
                                    let isActive = preset == item.id
                                    Button {
                                        preset = item.id
                                    } label: {
                                        VStack(alignment: .leading, spacing: 5) {
                                            Image(systemName: item.symbol)
                                                .font(.system(size: 13, weight: .medium))
                                            Text(isZh ? item.zh : item.en)
                                                .font(.system(size: 11.5, weight: .medium))
                                                .lineLimit(1)
                                        }
                                        .frame(maxWidth: .infinity, minHeight: 40, alignment: .leading)
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 8)
                                        .foregroundStyle(isActive ? Color.accentColor : Color.primary.opacity(0.78))
                                        .background(
                                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                                .fill(isActive ? Color.accentColor.opacity(isDark ? 0.18 : 0.11) : Color.primary.opacity(0.04))
                                        )
                                        .overlay(
                                            RoundedRectangle(cornerRadius: 8, style: .continuous)
                                                .strokeBorder(
                                                    isActive ? Color.accentColor.opacity(0.55) : Color.primary.opacity(0.10),
                                                    lineWidth: 1
                                                )
                                        )
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }

                        Divider()

                        inspectorSection(title: L10n.pick(isZh, "表面工艺", "Finish")) {
                            Picker(L10n.pick(isZh, "表面工艺", "Finish"), selection: $finish) {
                                ForEach(finishes, id: \.id) { item in
                                    Text(isZh ? item.zh : item.en).tag(item.id)
                                }
                            }
                            .labelsHidden()
                            .pickerStyle(.segmented)
                        }

                        if preset == "acrylic_standee" {
                            Divider()

                            inspectorSection(title: L10n.pick(isZh, "亚克力工艺", "Acrylic Craft")) {
                                Picker(L10n.pick(isZh, "印刷工艺", "Print Mode"), selection: $acrylicPrintMode) {
                                    Text(L10n.pick(isZh, "双面夹层", "Double")).tag(UInt32(0))
                                    Text(L10n.pick(isZh, "白墨背印", "White")).tag(UInt32(1))
                                    Text(L10n.pick(isZh, "全透", "Clear")).tag(UInt32(2))
                                }
                                .labelsHidden()
                                .pickerStyle(.segmented)

                                switchRow(
                                    label: L10n.pick(isZh, "异形刀模", "Silhouette Die-Cut"),
                                    isOn: $acrylicDieCut
                                )

                                if acrylicDieCut {
                                    sliderBlock(
                                        label: L10n.pick(isZh, "刀模留边", "Die-Cut Margin"),
                                        value: $acrylicMarginMm,
                                        range: 2...8,
                                        step: 0.5,
                                        accessibilityLabel: L10n.pick(isZh, "亚克力留边宽度", "Acrylic die-cut margin")
                                    )
                                }

                                switchRow(
                                    label: L10n.pick(isZh, "炫彩折射光", "Prismatic Glare"),
                                    isOn: $acrylicGlare
                                )
                            }
                        }

                        if preset == "book_cover" {
                            Divider()

                            inspectorSection(title: L10n.pick(isZh, "装帧参数", "Binding")) {
                                sliderBlock(
                                    label: L10n.pick(isZh, "书脊厚度", "Spine Width"),
                                    value: $spineMm,
                                    range: 2...20,
                                    step: 0.5,
                                    accessibilityLabel: L10n.pick(isZh, "书脊厚度", "Spine width")
                                )
                            }
                        }

                        Divider()

                        inspectorSection(title: L10n.pick(isZh, "画布与校样", "Source & Proof")) {
                            switchRow(
                                label: L10n.pick(isZh, "CMYK 软打样", "CMYK Soft Proof"),
                                isOn: $softProof
                            )
                        }

                        Text(
                            L10n.pick(
                                isZh,
                                "拖拽画布可 360° 自由旋转查看材质细节",
                                "Drag canvas to orbit 360° and inspect details"
                            )
                        )
                        .font(.system(size: 11))
                        .foregroundStyle(.tertiary)
                        .padding(.horizontal, 16)
                        .padding(.vertical, 14)
                    }
                }
                .frame(width: 268)
                .background(Color(nsColor: .controlBackgroundColor))
            }
        }
        .frame(minWidth: 880, idealWidth: 960, minHeight: 580, idealHeight: 640)
        .onAppear {
            if let tpl = model.snapshot.printTemplate {
                if tpl.shape == "heart" || tpl.id.contains("heart") {
                    preset = "heart_badge"
                } else if tpl.category == "acrylic" || tpl.id.contains("standee") {
                    preset = "acrylic_standee"
                } else if tpl.category == "book" || (tpl.spineWidthMm ?? 0) > 0 {
                    preset = "book_cover"
                } else {
                    preset = "round_badge"
                }
                if let sp = tpl.spineWidthMm, sp > 0 {
                    spineMm = max(2.0, min(20.0, Double(sp)))
                }
            }
            softProof = model.snapshot.softProofProfile != "off"
            applyCameraPreset(.hero)
        }
        .onChange(of: preset) { _, _ in
            applyCameraPreset(.hero)
        }
        .onChange(of: finish) { _, _ in rerender() }
        .onChange(of: spineMm) { _, _ in rerender() }
        .onChange(of: acrylicDieCut) { _, _ in rerender() }
        .onChange(of: acrylicPrintMode) { _, _ in rerender() }
        .onChange(of: acrylicGlare) { _, _ in rerender() }
        .onChange(of: acrylicMarginMm) { _, _ in rerender() }
        .onChange(of: softProof) { _, _ in rerender() }
    }

    private var cameraHud: some View {
        HStack(spacing: 2) {
            ForEach(MockupCameraPreset.allCases) { cam in
                let isActive = activeCameraPreset == cam
                Button {
                    applyCameraPreset(cam)
                } label: {
                    Text(cam.label(isZh: isZh))
                        .font(.system(size: 11, weight: .medium))
                        .padding(.horizontal, 11)
                        .frame(height: 24)
                        .foregroundStyle(isActive ? Color.primary : Color.secondary)
                        .background(
                            Capsule()
                                .fill(isActive ? (isDark ? Color.white.opacity(0.18) : Color.white.opacity(0.92)) : Color.clear)
                                .shadow(color: isActive ? Color.black.opacity(isDark ? 0.35 : 0.12) : .clear, radius: 2, y: 1)
                        )
                }
                .buttonStyle(.plain)
            }

            Rectangle()
                .fill(Color.primary.opacity(0.14))
                .frame(width: 1, height: 14)
                .padding(.horizontal, 3)

            Button {
                applyCameraPreset(.hero)
            } label: {
                Image(systemName: "arrow.counterclockwise")
                    .font(.system(size: 11, weight: .medium))
                    .frame(width: 24, height: 24)
                    .foregroundStyle(.secondary)
            }
            .buttonStyle(.plain)
            .help(L10n.pick(isZh, "重置视角", "Reset View"))
            .accessibilityLabel(L10n.pick(isZh, "重置视角", "Reset View"))
        }
        .padding(3)
        .background(.ultraThinMaterial, in: Capsule())
        .overlay(
            Capsule()
                .strokeBorder(Color.primary.opacity(isDark ? 0.16 : 0.12), lineWidth: 1)
        )
        .shadow(color: Color.black.opacity(isDark ? 0.36 : 0.14), radius: 12, y: 4)
    }

    private func inspectorSection<Content: View>(
        title: String,
        @ViewBuilder content: () -> Content
    ) -> some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(title)
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(.secondary)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 16)
        .padding(.vertical, 14)
    }

    private func switchRow(label: String, isOn: Binding<Bool>) -> some View {
        HStack {
            Text(label)
                .font(.system(size: 12))
                .foregroundStyle(.primary)
            Spacer()
            Toggle(label, isOn: isOn)
                .labelsHidden()
                .toggleStyle(.switch)
                .controlSize(.mini)
        }
    }

    private func sliderBlock(
        label: String,
        value: Binding<Double>,
        range: ClosedRange<Double>,
        step: Double,
        accessibilityLabel: String
    ) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            HStack {
                Text(label)
                    .font(.system(size: 12))
                    .foregroundStyle(.primary)
                Spacer()
                Text("\(value.wrappedValue, specifier: "%.1f") mm")
                    .font(.system(size: 11.5, weight: .medium, design: .monospaced))
                    .monospacedDigit()
                    .foregroundStyle(.secondary)
            }
            Slider(value: value, in: range, step: step)
                .controlSize(.small)
                .accessibilityLabel(accessibilityLabel)
        }
    }

    private func applyCameraPreset(_ cam: MockupCameraPreset) {
        activeCameraPreset = cam
        switch cam {
        case .front:
            yaw = 0
            pitch = 0.08
        case .hero:
            yaw = preset == "book_cover" ? -0.46 : (preset == "acrylic_standee" ? -0.44 : -0.34)
            pitch = preset == "acrylic_standee" ? 0.14 : 0.18
        case .side:
            yaw = -1.04
            pitch = 0.12
        case .back:
            yaw = preset == "acrylic_standee" ? 2.70 : 2.80
            pitch = 0.14
        }
        dragBaseYaw = yaw
        dragBasePitch = pitch
        rerender()
    }

    private func rerender() {
        let img = model.renderPrintMockup3DImage(
            preset: preset,
            finish: finish,
            yaw: Float(yaw),
            pitch: Float(pitch),
            spineMm: Float(spineMm),
            softProof: softProof,
            darkMode: isDark,
            acrylicDieCut: acrylicDieCut,
            acrylicPrintMode: acrylicPrintMode,
            acrylicGlare: acrylicGlare,
            acrylicMarginMm: Float(acrylicMarginMm),
            width: 1120,
            height: 920
        )
        if let img {
            previewImage = img
            renderError = nil
        } else {
            renderError = L10n.pick(
                isZh,
                "原生 GPU 视口尚未就绪，请先打开画布后重试。",
                "Native GPU surface not ready yet. Open a canvas and retry."
            )
        }
    }
}
