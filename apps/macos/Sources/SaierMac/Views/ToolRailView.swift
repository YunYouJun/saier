import SwiftUI

struct ToolRailView: View {
    var model: StudioModel

    private var sections: [[ToolDescriptor]] {
        let grouped = Dictionary(grouping: ToolDescriptor.railTools, by: \.section)
        return grouped.keys.sorted().compactMap { grouped[$0] }
    }

    var body: some View {
        let isZh = model.isZh
        VStack(spacing: 0) {
            ScrollView(.vertical, showsIndicators: false) {
                VStack(spacing: 3) {
                    ForEach(Array(sections.enumerated()), id: \.offset) { idx, items in
                        if idx > 0 {
                            Divider()
                                .padding(.horizontal, 10)
                                .padding(.vertical, MacSpacing.xxs)
                        }
                        ForEach(items) { tool in
                            ToolRailButton(
                                tool: tool,
                                shortcutLabel: model.shortcutLabel(for: tool),
                                isSelected: model.snapshot.tool == tool.id,
                                isZh: isZh
                            ) {
                                model.selectTool(tool.id)
                            }
                        }
                    }
                }
                .padding(.vertical, MacSpacing.sm)
                .padding(.horizontal, MacSpacing.xs)
            }

            Spacer(minLength: MacSpacing.xxs)

            Divider()
                .padding(.horizontal, 10)

            // Foreground / Background color wells + transparent erase toggle
            VStack(spacing: MacSpacing.sm) {
                Button {
                    model.inspectorTab = .color
                    model.isInspectorPresented = true
                } label: {
                    ZStack(alignment: .bottomTrailing) {
                        Circle()
                            .fill(model.secondaryColor)
                            .frame(width: 18, height: 18)
                            .overlay(
                                Circle()
                                    .strokeBorder(.primary.opacity(0.22), lineWidth: 0.75)
                            )
                            .offset(x: 4, y: 4)

                        ZStack {
                            if model.snapshot.transparentEraseMode {
                                CheckerboardBackground(cellSize: 4)
                                    .clipShape(Circle())
                            } else {
                                Circle()
                                    .fill(model.primaryColor)
                            }
                        }
                        .frame(width: 24, height: 24)
                        .overlay(
                            Circle()
                                .strokeBorder(.primary.opacity(0.26), lineWidth: 1)
                        )
                        .offset(x: -3, y: -3)
                    }
                    .frame(width: 34, height: 34)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .help(L10n.pick(isZh, "点击打开色彩检查器", "Open Color Inspector"))
                .accessibilityLabel(L10n.pick(isZh, "前景色与背景色", "Foreground and Background Colors"))
                .accessibilityValue(
                    model.snapshot.transparentEraseMode
                        ? L10n.pick(isZh, "透明色擦除已启用", "Transparent erase active")
                        : L10n.pick(isZh, "正常取色模式", "Color active")
                )
                .accessibilityHint(L10n.pick(isZh, "打开色彩检查器", "Opens the Color Inspector"))

                HStack(spacing: MacSpacing.xs) {
                    Button {
                        model.swapColors()
                    } label: {
                        Image(systemName: "arrow.triangle.2.circlepath")
                            .font(.system(size: 11, weight: .medium))
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "交换前景色/背景色 (X)", "Swap FG/BG (X)"))
                    .accessibilityLabel(L10n.pick(isZh, "交换前景色和背景色", "Swap Foreground and Background Colors"))

                    Button {
                        model.toggleTransparentErase()
                    } label: {
                        Image(systemName: model.snapshot.transparentEraseMode ? "eraser.fill" : "square.dashed")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(model.snapshot.transparentEraseMode ? Color.accentColor : Color.secondary)
                    }
                    .buttonStyle(.borderless)
                    .help(L10n.pick(isZh, "透明色擦除 (C)", "Transparent Color Erase (C)"))
                    .accessibilityLabel(L10n.pick(isZh, "透明色擦除", "Transparent Color Erase"))
                    .accessibilityAddTraits(model.snapshot.transparentEraseMode ? [.isSelected] : [])
                }
            }
            .padding(.vertical, 10)
        }
        .frame(width: 48)
        .background(MacSurfaceRole.railBackground)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L10n.pick(isZh, "工具栏", "Tool Rail"))
    }
}

private struct ToolRailButton: View {
    let tool: ToolDescriptor
    let shortcutLabel: String
    let isSelected: Bool
    let isZh: Bool
    let action: () -> Void

    @Environment(\.colorSchemeContrast) private var contrast
    @State private var isHovered = false

    var body: some View {
        Button(action: action) {
            Image(systemName: tool.symbol)
                .font(.system(size: 14, weight: isSelected ? .semibold : .regular))
                .foregroundStyle(isSelected ? Color.accentColor : Color.primary.opacity(0.84))
                .frame(width: 34, height: 30)
                .background(
                    RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                        .fill(
                            isSelected
                                ? Color.accentColor.opacity(0.16)
                                : (isHovered ? Color.primary.opacity(0.06) : Color.clear)
                        )
                )
                .overlay(
                    RoundedRectangle(cornerRadius: MacRadius.md, style: .continuous)
                        .strokeBorder(
                            isSelected ? Color.accentColor.opacity(contrast == .increased ? 0.85 : 0.35) : .clear,
                            lineWidth: contrast == .increased ? 1.0 : 0.75
                        )
                )
        }
        .buttonStyle(.plain)
        .onHover { isHovered = $0 }
        .help("\(tool.label(isZh: isZh)) (\(shortcutLabel))")
        .accessibilityLabel(tool.label(isZh: isZh))
        .accessibilityHint(L10n.pick(isZh, "快捷键 \(shortcutLabel)", "Shortcut \(shortcutLabel)"))
        .accessibilityAddTraits(isSelected ? [.isSelected] : [])
    }
}
