import AppKit
import SwiftUI

struct GradientMapEditorView: View {
    var stops: [MacGradientStop]
    var presets: [MacGradientMapPreset]
    var isZh: Bool
    var coalesceColorEdits = false
    var onPreview: (([MacGradientStop]) -> Void)? = nil
    var onCancelPreview: (() -> Void)? = nil
    var onCommit: ([MacGradientStop]) -> Void

    private static let stopLimit = 64
    private let handleInset: CGFloat = 8
    private let stripHeight: CGFloat = 22
    @State private var selectedIndex = 0
    @State private var drag: StopDrag?
    @State private var pendingColor: [MacGradientStop]?
    @State private var colorCommitTask: Task<Void, Never>?
    @State private var pendingPreview: [MacGradientStop]?
    @State private var previewTask: Task<Void, Never>?

    private struct StopDrag {
        let index: Int
        var position: Float
    }

    private var orderedStops: [MacGradientStop] {
        if let pendingColor { return pendingColor }
        switch stops.count {
        case 0:
            return MacGradientStop.neutral
        case 1:
            return [MacGradientStop(position: 0, color: stops[0].color),
             MacGradientStop(position: 1, color: stops[0].color)]
        default:
            return stops.sorted { $0.position < $1.position }
        }
    }

    var body: some View {
        let ordered = orderedStops
        let index = min(selectedIndex, ordered.count - 1)

        VStack(alignment: .leading, spacing: MacSpacing.sm) {
            gradientStrip(ordered, selectedIndex: index)

            HStack(spacing: MacSpacing.xs) {
                Picker(L10n.pick(isZh, "色标", "Stop"), selection: Binding(
                    get: { index },
                    set: { selectedIndex = $0 }
                )) {
                    ForEach(ordered.indices, id: \.self) { i in
                        Text(L10n.pick(isZh, "色标 \(i + 1)", "Stop \(i + 1)")).tag(i)
                    }
                }
                .labelsHidden()
                .controlSize(.small)

                ColorPicker(L10n.pick(isZh, "色标颜色", "Stop Color"), selection: Binding(
                    get: { color(ordered[index]) },
                    set: { next in
                        guard let rgb = NSColor(next).usingColorSpace(.sRGB) else { return }
                        var changed = ordered
                        changed[index].color = [Float(rgb.redComponent), Float(rgb.greenComponent), Float(rgb.blueComponent), 1]
                        stageColor(changed)
                    }
                ), supportsOpacity: false)
                .labelsHidden()

                Button {
                    addStop(at: midpointOfLargestGap(ordered), to: ordered)
                } label: {
                    Image(systemName: "plus")
                }
                .disabled(ordered.count >= Self.stopLimit)
                .help(L10n.pick(isZh, "新增色标", "Add Stop"))
                .accessibilityLabel(L10n.pick(isZh, "新增色标", "Add Stop"))

                Button {
                    var changed = ordered
                    changed.remove(at: index)
                    selectedIndex = min(index, changed.count - 1)
                    commit(changed)
                } label: {
                    Image(systemName: "minus")
                }
                .disabled(ordered.count <= 2)
                .help(L10n.pick(isZh, "删除色标", "Delete Stop"))
                .accessibilityLabel(L10n.pick(isZh, "删除色标", "Delete Stop"))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            Stepper(value: Binding(
                get: { Double(ordered[index].position) },
                set: { moveStop(index, to: Float($0), in: ordered) }
            ), in: 0...1, step: 0.01) {
                Text(L10n.pick(isZh, "位置", "Position"))
                    .foregroundStyle(.secondary)
                Text(Double(ordered[index].position).formatted(.percent.precision(.fractionLength(0))))
                    .font(MacTypography.monoValue)
            }
            .controlSize(.small)

            HStack(spacing: MacSpacing.xs) {
                Menu(L10n.pick(isZh, "渐变预设", "Presets")) {
                    ForEach(presets) { preset in
                        Button(preset.label) {
                            selectedIndex = 0
                            commit(preset.stops)
                        }
                    }
                }
                .disabled(presets.isEmpty)

                Button(L10n.pick(isZh, "反转", "Reverse")) {
                    selectedIndex = ordered.count - 1 - index
                    commit(ordered.reversed().map { MacGradientStop(position: 1 - $0.position, color: $0.color) })
                }
                .buttonStyle(.bordered)
            }
            .controlSize(.small)
        }
        .onDisappear {
            if let pendingColor {
                commit(pendingColor)
            } else if drag != nil {
                cancelPreview()
                onCancelPreview?()
            }
        }
    }

    private func gradientStrip(_ ordered: [MacGradientStop], selectedIndex: Int) -> some View {
        let displayed = drag.map { d in
            var result = ordered
            if result.indices.contains(d.index) {
                result[d.index].position = d.position
            }
            return result
        } ?? ordered

        return GeometryReader { geometry in
            let width = max(1, geometry.size.width - 2 * handleInset)
            let gradient = Gradient(stops: displayed.sorted { $0.position < $1.position }.map {
                .init(color: color($0), location: CGFloat($0.position))
            })

            ZStack(alignment: .topLeading) {
                RoundedRectangle(cornerRadius: MacRadius.xs)
                    .fill(LinearGradient(gradient: gradient, startPoint: .leading, endPoint: .trailing))
                    .overlay(RoundedRectangle(cornerRadius: MacRadius.xs).strokeBorder(.primary.opacity(0.2)))
                    .frame(width: width, height: stripHeight)
                    .offset(x: handleInset)

                ForEach(displayed.indices, id: \.self) { i in
                    let selected = i == selectedIndex
                    RoundedRectangle(cornerRadius: MacRadius.xs)
                        .fill(color(displayed[i]))
                        .overlay(RoundedRectangle(cornerRadius: MacRadius.xs).strokeBorder(
                            selected ? Color.accentColor : Color.primary.opacity(0.45),
                            lineWidth: selected ? 2 : 1
                        ))
                        .frame(width: 14, height: 14)
                        .position(x: handleInset + CGFloat(displayed[i].position) * width, y: stripHeight + 9)
                        .zIndex(selected ? 1 : 0)
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
            .contentShape(Rectangle())
            .gesture(
                DragGesture(minimumDistance: 0)
                    .onChanged { event in
                        guard event.startLocation.y >= stripHeight else { return }
                        if drag == nil {
                            let hit = hitStop(at: event.startLocation.x, width: width, stops: ordered, selectedIndex: selectedIndex)
                            guard let hit else { return }
                            colorCommitTask?.cancel()
                            colorCommitTask = nil
                            self.selectedIndex = hit
                            drag = StopDrag(index: hit, position: ordered[hit].position)
                        }
                        guard let drag, ordered.indices.contains(drag.index) else { return }
                        let position = min(1, max(0, ordered[drag.index].position + Float(event.translation.width / width)))
                        if position != drag.position {
                            self.drag?.position = position
                            schedulePreview(repositionedStop(drag.index, to: position, in: ordered).stops)
                        }
                    }
                    .onEnded { event in
                        if let drag, ordered.indices.contains(drag.index) {
                            self.drag = nil
                            if drag.position != ordered[drag.index].position {
                                moveStop(drag.index, to: drag.position, in: ordered)
                            } else if let pendingColor {
                                commit(pendingColor)
                            } else if pendingPreview != nil {
                                cancelPreview()
                                onCancelPreview?()
                            }
                        } else if event.startLocation.y < stripHeight,
                                  hypot(event.translation.width, event.translation.height) < 4 {
                            let position = min(1, max(0, Float((event.location.x - handleInset) / width)))
                            addStop(at: position, to: ordered)
                        }
                    }
            )
            .accessibilityHidden(true)
            .help(L10n.pick(isZh, "点按色条新增，拖动下方色标移动", "Click the bar to add a stop. Drag a stop to move it."))
        }
        .frame(height: stripHeight + 18)
    }

    private func hitStop(at x: CGFloat, width: CGFloat, stops: [MacGradientStop], selectedIndex: Int) -> Int? {
        let distance = { (index: Int) in abs(x - handleInset - CGFloat(stops[index].position) * width) }
        if distance(selectedIndex) <= 7 { return selectedIndex }
        return stops.indices.min { distance($0) < distance($1) }.flatMap { distance($0) <= 7 ? $0 : nil }
    }

    private func repositionedStop(_ index: Int, to position: Float, in stops: [MacGradientStop]) -> (stops: [MacGradientStop], index: Int) {
        var updated = stops
        let color = updated.remove(at: index).color
        let insertion = updated.firstIndex { $0.position > position } ?? updated.endIndex
        updated.insert(MacGradientStop(position: position, color: color), at: insertion)
        return (updated, insertion)
    }

    private func moveStop(_ index: Int, to position: Float, in stops: [MacGradientStop]) {
        let result = repositionedStop(index, to: position, in: stops)
        selectedIndex = result.index
        commit(result.stops)
    }

    private func addStop(at position: Float, to stops: [MacGradientStop]) {
        guard stops.count < Self.stopLimit else { return }
        let insertion = stops.firstIndex { $0.position > position } ?? stops.endIndex
        let rgba: [Float]
        if insertion == stops.startIndex {
            rgba = stops[0].color
        } else if insertion == stops.endIndex {
            rgba = stops[insertion - 1].color
        } else {
            let left = stops[insertion - 1]
            let right = stops[insertion]
            let t = (position - left.position) / max(right.position - left.position, 0.00001)
            rgba = zip(left.color, right.color).map { $0 + ($1 - $0) * t }
        }
        var updated = stops
        updated.insert(MacGradientStop(position: position, color: rgba), at: insertion)
        selectedIndex = insertion
        commit(updated)
    }

    private func midpointOfLargestGap(_ stops: [MacGradientStop]) -> Float {
        let positions = [Float(0)] + stops.map(\.position) + [Float(1)]
        let gap = zip(positions, positions.dropFirst()).max { $0.1 - $0.0 < $1.1 - $1.0 }
        return gap.map { ($0.0 + $0.1) * 0.5 } ?? 0.5
    }

    private func commit(_ next: [MacGradientStop]) {
        colorCommitTask?.cancel()
        colorCommitTask = nil
        pendingColor = nil
        cancelPreview()
        if next != stops {
            onCommit(next)
        } else {
            onCancelPreview?()
        }
    }

    private func stageColor(_ next: [MacGradientStop]) {
        guard coalesceColorEdits else {
            commit(next)
            return
        }
        pendingColor = next
        schedulePreview(next)
        colorCommitTask?.cancel()
        colorCommitTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(180))
            guard !Task.isCancelled, let pendingColor else { return }
            commit(pendingColor)
        }
    }

    private func schedulePreview(_ next: [MacGradientStop]) {
        guard let onPreview else { return }
        pendingPreview = next
        guard previewTask == nil else { return }
        previewTask = Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(40))
            guard !Task.isCancelled else { return }
            previewTask = nil
            if let pendingPreview {
                onPreview(pendingPreview)
            }
        }
    }

    private func cancelPreview() {
        previewTask?.cancel()
        previewTask = nil
        pendingPreview = nil
    }

    private func color(_ stop: MacGradientStop) -> Color {
        guard stop.color.count >= 3 else { return .black }
        return Color(.sRGB, red: Double(stop.color[0]), green: Double(stop.color[1]), blue: Double(stop.color[2]))
    }
}
