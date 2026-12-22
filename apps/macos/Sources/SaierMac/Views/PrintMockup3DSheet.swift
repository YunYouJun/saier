import AppKit
import SwiftUI

struct PrintMockup3DSheet: View {
    var model: StudioModel
    @Environment(\.dismiss) private var dismiss

    @State private var preset: String = "round_badge"
    @State private var finish: String = "foil"
    @State private var spineMm: Double = 8.0
    @State private var softProof: Bool = false
    @State private var yaw: Double = -0.34
    @State private var pitch: Double = 0.18
    @State private var dragBaseYaw: Double = -0.34
    @State private var dragBasePitch: Double = 0.18
    @State private var previewImage: CGImage? = nil
    @State private var renderError: String? = nil

    private var isZh: Bool { model.snapshot.locale == "zh" }
    private var isDark: Bool { model.snapshot.darkTheme }

    private var presets: [(id: String, zh: String, en: String)] {
        [
            ("round_badge", "58mm 圆吧唧", "58mm Round"),
            ("heart_badge", "心形吧唧", "Heart Badge"),
            ("book_cover", "B5 封面书脊", "B5 Cover"),
            ("acrylic_standee", "15cm 立牌", "15cm Standee"),
        ]
    }

    private var finishes: [(id: String, zh: String, en: String)] {
        [
            ("glossy", "亮膜", "Glossy"),
            ("foil", "烫金", "Gold Foil"),
            ("glitter", "双闪细闪", "Glitter"),
            ("holo", "镭射", "Holo"),
        ]
    }

    var body: some View {
        VStack(spacing: 0) {
            // Header
            HStack {
                Label(
                    L10n.pick(isZh, "3D 实物样机预览（原生 wgpu PBR）", "3D Print Mockup Preview (Native wgpu PBR)"),
                    systemImage: "cube.transparent"
                )
                .font(.headline)
                Spacer()
                Button(L10n.pick(isZh, "Blender 高清导出", "Blender Render")) {
                    model.runPluginAction(
                        pluginId: "saier_print_mockup",
                        actionId: "render_blender_mockup",
                        params: ["template": preset]
                    )
                    dismiss()
                }
                .controlSize(.small)
                Button(L10n.pick(isZh, "关闭", "Close")) {
                    dismiss()
                }
                .keyboardShortcut(.cancelAction)
                .controlSize(.small)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 12)

            Divider()

            // Controls bar
            HStack(spacing: 12) {
                Picker(L10n.pick(isZh, "样机", "Preset"), selection: $preset) {
                    ForEach(presets, id: \.id) { item in
                        Text(isZh ? item.zh : item.en).tag(item.id)
                    }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .frame(maxWidth: 360)

                Picker(L10n.pick(isZh, "工艺", "Finish"), selection: $finish) {
                    ForEach(finishes, id: \.id) { item in
                        Text(isZh ? item.zh : item.en).tag(item.id)
                    }
                }
                .labelsHidden()
                .pickerStyle(.segmented)
                .frame(maxWidth: 260)

                if preset == "book_cover" {
                    HStack(spacing: 6) {
                        Text("\(L10n.pick(isZh, "书脊", "Spine")) \(spineMm, specifier: "%.1f")mm")
                            .font(.caption.monospacedDigit())
                        Slider(value: $spineMm, in: 2...20, step: 0.5)
                            .frame(width: 90)
                    }
                }

                Spacer()

                Toggle(L10n.pick(isZh, "CMYK 校样", "CMYK"), isOn: $softProof)
                    .toggleStyle(.checkbox)
                    .font(.caption)

                Button(L10n.pick(isZh, "重置视角", "Reset")) {
                    yaw = preset == "book_cover" ? -0.46 : -0.34
                    pitch = preset == "acrylic_standee" ? 0.12 : 0.18
                    dragBaseYaw = yaw
                    dragBasePitch = pitch
                    rerender()
                }
                .controlSize(.small)
            }
            .padding(.horizontal, 16)
            .padding(.vertical, 10)

            Divider()

            // Interactive 3D GPU Stage
            ZStack {
                (isDark ? Color(red: 0.043, green: 0.063, blue: 0.106) : Color(red: 0.88, green: 0.90, blue: 0.93))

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
                    Text(L10n.pick(isZh, "拖拽 360° 旋转查看金属卷边、凹凸烫金、双闪细闪与背面 3D 别针", "Drag 360° to inspect metallic rim, foil, glitter & safety pin"))
                        .font(.caption2)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 4)
                        .background(.ultraThinMaterial, in: Capsule())
                        .padding(.bottom, 10)
                }
            }
            .frame(minWidth: 760, minHeight: 440)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { value in
                        yaw = dragBaseYaw + Double(value.translation.width) * 0.011
                        pitch = max(-0.95, min(0.95, dragBasePitch + Double(value.translation.height) * 0.009))
                        rerender()
                    }
                    .onEnded { _ in
                        dragBaseYaw = yaw
                        dragBasePitch = pitch
                    }
            )
        }
        .frame(minWidth: 820, minHeight: 540)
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
            rerender()
        }
        .onChange(of: preset) { _, _ in
            yaw = preset == "book_cover" ? -0.46 : -0.34
            pitch = preset == "acrylic_standee" ? 0.12 : 0.18
            dragBaseYaw = yaw
            dragBasePitch = pitch
            rerender()
        }
        .onChange(of: finish) { _, _ in rerender() }
        .onChange(of: spineMm) { _, _ in rerender() }
        .onChange(of: softProof) { _, _ in rerender() }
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
            width: 960,
            height: 540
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
