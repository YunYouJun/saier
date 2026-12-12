import AppKit
import SwiftUI

struct ScrubbableSliderRow: View {
    let title: String
    let value: Double
    let range: ClosedRange<Double>
    let unit: String
    let decimals: Int
    let isZh: Bool
    let commitOnRelease: Bool
    let onChange: (Double) -> Void

    @State private var draftValue: Double?
    @State private var isTracking = false

    @State private var dragStartValue: Double? = nil
    @State private var isEditingText = false
    @State private var draftText = ""
    @State private var cursorPushed = false
    @FocusState private var textFieldFocused: Bool

    init(
        title: String,
        value: Double,
        range: ClosedRange<Double>,
        unit: String = "",
        decimals: Int = 0,
        isZh: Bool = false,
        commitOnRelease: Bool = false,
        onChange: @escaping (Double) -> Void
    ) {
        self.title = title
        self.value = value
        self.range = range
        self.unit = unit
        self.decimals = decimals
        self.isZh = isZh
        self.commitOnRelease = commitOnRelease
        self.onChange = onChange
    }

    private func finishDrag() {
        if let draftValue, draftValue != value {
            onChange(draftValue)
        }
        draftValue = nil
    }

    private var formattedNumber: String {
        String(format: "%.\(decimals)f", draftValue ?? value)
    }

    private var formattedValue: String {
        unit.isEmpty ? formattedNumber : "\(formattedNumber)\(unit)"
    }

    private func beginTextEdit() {
        popScrubCursorIfNeeded()
        draftText = formattedNumber
        isEditingText = true
        textFieldFocused = true
    }

    private func commitTextEdit() {
        let cleaned = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        if let parsed = Double(cleaned) {
            let clamped = min(range.upperBound, max(range.lowerBound, parsed))
            onChange(clamped)
        }
        isEditingText = false
        textFieldFocused = false
    }

    private func cancelTextEdit() {
        isEditingText = false
        textFieldFocused = false
    }

    private func popScrubCursorIfNeeded() {
        if cursorPushed {
            NSCursor.pop()
            cursorPushed = false
        }
    }

    var body: some View {
        VStack(alignment: .leading, spacing: MacSpacing.xxs) {
            HStack(spacing: MacSpacing.xs) {
                Text(title)
                    .font(MacTypography.captionMedium)
                    .foregroundStyle(.secondary)
                Spacer(minLength: MacSpacing.xxs)

                if isEditingText {
                    TextField("", text: $draftText)
                        .textFieldStyle(.roundedBorder)
                        .font(MacTypography.monoValue)
                        .multilineTextAlignment(.trailing)
                        .frame(width: 64)
                        .focused($textFieldFocused)
                        .onSubmit { commitTextEdit() }
                        .onExitCommand { cancelTextEdit() }
                        .onChange(of: textFieldFocused) { _, focused in
                            if !focused && isEditingText {
                                commitTextEdit()
                            }
                        }
                        .accessibilityLabel(title)
                } else {
                    Text(formattedValue)
                        .font(MacTypography.monoValue)
                        .foregroundStyle(.primary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 1.5)
                        .background(
                            MacSurfaceRole.controlWellBackground,
                            in: RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                        )
                        .overlay(
                            RoundedRectangle(cornerRadius: MacRadius.xs, style: .continuous)
                                .strokeBorder(.primary.opacity(0.12), lineWidth: 0.5)
                        )
                        .onHover { hovering in
                            if hovering {
                                if !cursorPushed {
                                    NSCursor.resizeLeftRight.push()
                                    cursorPushed = true
                                }
                            } else {
                                popScrubCursorIfNeeded()
                            }
                        }
                        .onTapGesture {
                            beginTextEdit()
                        }
                        .gesture(
                            DragGesture(minimumDistance: 2)
                                .onChanged { gesture in
                                    let base = dragStartValue ?? value
                                    if dragStartValue == nil {
                                        dragStartValue = value
                                    }
                                    let span = range.upperBound - range.lowerBound
                                    let delta = (gesture.translation.width / 140.0) * span
                                    let next = min(range.upperBound, max(range.lowerBound, base + delta))
                                    if commitOnRelease { draftValue = next } else { onChange(next) }
                                }
                                .onEnded { _ in
                                    finishDrag()
                                    dragStartValue = nil
                                }
                        )
                        .help(L10n.scrubTooltip(isZh: isZh))
                        .accessibilityLabel(L10n.pick(isZh, "\(title) 数值输入", "\(title) numeric value"))
                        .accessibilityValue(formattedValue)
                        .accessibilityHint(L10n.pick(isZh, "双击或轻点直接输入数值", "Click to enter exact value"))
                }
            }

            Slider(
                value: Binding(
                    get: { draftValue ?? min(range.upperBound, max(range.lowerBound, value)) },
                    set: { next in
                        if isTracking { draftValue = next } else { onChange(next) }
                    }
                ),
                in: range,
                onEditingChanged: { editing in
                    guard commitOnRelease else { return }
                    isTracking = editing
                    if !editing { finishDrag() }
                }
            )
            .controlSize(.small)
            .accessibilityLabel(title)
            .accessibilityValue(formattedValue)
        }
        .onDisappear {
            popScrubCursorIfNeeded()
        }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(title)
        .accessibilityValue(formattedValue)
        .accessibilityAdjustableAction { direction in
            let span = range.upperBound - range.lowerBound
            let step = decimals > 0 ? max(0.01, span * 0.05) : max(1.0, (span * 0.05).rounded())
            switch direction {
            case .increment:
                onChange(min(range.upperBound, value + step))
            case .decrement:
                onChange(max(range.lowerBound, value - step))
            @unknown default:
                break
            }
        }
    }
}
