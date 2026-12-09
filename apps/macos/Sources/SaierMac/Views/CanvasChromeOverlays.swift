import SwiftUI

struct CanvasOverlayView: View {
    var model: StudioModel

    var body: some View {
        let snap = model.snapshot
        Canvas { context, size in
            // 1. Symmetry guide lines
            if snap.symmetryMode != "none" && snap.symmetryAxisScreen.count == 2 {
                let ax = CGFloat(snap.symmetryAxisScreen[0])
                let ay = CGFloat(snap.symmetryAxisScreen[1])
                let guideStyle = StrokeStyle(lineWidth: 1, dash: [5, 4])
                let guideColor = Color.accentColor.opacity(0.55)

                switch snap.symmetryMode {
                case "vertical":
                    var p = Path()
                    p.move(to: CGPoint(x: ax, y: 0))
                    p.addLine(to: CGPoint(x: ax, y: size.height))
                    context.stroke(p, with: .color(guideColor), style: guideStyle)
                case "horizontal":
                    var p = Path()
                    p.move(to: CGPoint(x: 0, y: ay))
                    p.addLine(to: CGPoint(x: size.width, y: ay))
                    context.stroke(p, with: .color(guideColor), style: guideStyle)
                case "quad":
                    var p = Path()
                    p.move(to: CGPoint(x: ax, y: 0))
                    p.addLine(to: CGPoint(x: ax, y: size.height))
                    p.move(to: CGPoint(x: 0, y: ay))
                    p.addLine(to: CGPoint(x: size.width, y: ay))
                    context.stroke(p, with: .color(guideColor), style: guideStyle)
                case "radial":
                    let count = max(2, Int(snap.symmetryRadialCount))
                    let radius = hypot(size.width, size.height)
                    var p = Path()
                    for i in 0..<count {
                        let angle = (Double(i) / Double(count)) * .pi
                        let dx = cos(angle) * radius
                        let dy = sin(angle) * radius
                        p.move(to: CGPoint(x: ax - dx, y: ay - dy))
                        p.addLine(to: CGPoint(x: ax + dx, y: ay + dy))
                    }
                    context.stroke(p, with: .color(guideColor), style: guideStyle)
                default:
                    break
                }
            }

            // 2. Selection segments & active rect preview
            if !snap.selectionSegmentsScreen.isEmpty {
                var path = Path()
                for seg in snap.selectionSegmentsScreen where seg.count == 4 {
                    path.move(to: CGPoint(x: CGFloat(seg[0]), y: CGFloat(seg[1])))
                    path.addLine(to: CGPoint(x: CGFloat(seg[2]), y: CGFloat(seg[3])))
                }
                context.stroke(path, with: .color(.black.opacity(0.65)), lineWidth: 1.5)
                context.stroke(
                    path,
                    with: .color(.white.opacity(0.95)),
                    style: StrokeStyle(lineWidth: 1, dash: [4, 4])
                )
            }

            if let quad = snap.activeRectPreviewScreen, quad.count == 4 {
                var path = Path()
                for (i, pt) in quad.enumerated() where pt.count == 2 {
                    let cgPt = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                    if i == 0 {
                        path.move(to: cgPt)
                    } else {
                        path.addLine(to: cgPt)
                    }
                }
                path.closeSubpath()
                context.stroke(path, with: .color(Color.accentColor), style: StrokeStyle(lineWidth: 1.25, dash: [4, 3]))
            }

            // 3. Shift straight-line preview & stabilizer guide
            if let line = snap.straightLinePreviewScreen, line.count == 2,
               line[0].count == 2, line[1].count == 2 {
                var p = Path()
                p.move(to: CGPoint(x: CGFloat(line[0][0]), y: CGFloat(line[0][1])))
                p.addLine(to: CGPoint(x: CGFloat(line[1][0]), y: CGFloat(line[1][1])))
                context.stroke(
                    p,
                    with: .color(Color.accentColor.opacity(0.75)),
                    style: StrokeStyle(lineWidth: 1.25, dash: [5, 4])
                )
            }

            if let guide = snap.stabilizerGuideScreen, guide.count == 2,
               guide[0].count == 2, guide[1].count == 2 {
                var p = Path()
                p.move(to: CGPoint(x: CGFloat(guide[0][0]), y: CGFloat(guide[0][1])))
                p.addLine(to: CGPoint(x: CGFloat(guide[1][0]), y: CGFloat(guide[1][1])))
                context.stroke(p, with: .color(Color.accentColor.opacity(0.85)), lineWidth: 1.2)
            }

            // 4. Vector control points & curve preview
            if snap.vectorCurvePreviewScreen.count >= 2 {
                var curve = Path()
                for (i, pt) in snap.vectorCurvePreviewScreen.enumerated() where pt.count == 2 {
                    let cg = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                    if i == 0 {
                        curve.move(to: cg)
                    } else {
                        curve.addLine(to: cg)
                    }
                }
                context.stroke(curve, with: .color(Color.accentColor), lineWidth: 1.5)
            }
            for pt in snap.vectorControlPointsScreen where pt.count == 4 {
                let cx = CGFloat(pt[0])
                let cy = CGFloat(pt[1])
                let selected = pt[3] > 0.5
                let r: CGFloat = selected ? 5.0 : 3.5
                let dot = Path(ellipseIn: CGRect(x: cx - r, y: cy - r, width: r * 2, height: r * 2))
                context.fill(dot, with: .color(selected ? Color.accentColor : .white))
                context.stroke(dot, with: .color(Color.accentColor), lineWidth: 1.4)
            }

            // 5. Free Transform wireframe, corners, rotation knob, and 4x4 mesh warp handles
            if snap.freeTransformActive {
                if let corners = snap.transformCornersScreen, corners.count == 4 {
                    let cgCorners = corners.compactMap { pt -> CGPoint? in
                        guard pt.count == 2 else { return nil }
                        return CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                    }
                    if cgCorners.count == 4 {
                        var box = Path()
                        box.move(to: cgCorners[0])
                        box.addLine(to: cgCorners[1])
                        box.addLine(to: cgCorners[2])
                        box.addLine(to: cgCorners[3])
                        box.closeSubpath()
                        context.stroke(box, with: .color(.white.opacity(0.85)), lineWidth: 2.2)
                        context.stroke(box, with: .color(Color.accentColor), lineWidth: 1.25)

                        if snap.transformMode != "mesh_warp" {
                            if let knob = snap.transformRotateKnobScreen, knob.count == 2 {
                                let topMid = CGPoint(
                                    x: (cgCorners[0].x + cgCorners[1].x) * 0.5,
                                    y: (cgCorners[0].y + cgCorners[1].y) * 0.5
                                )
                                let knobPt = CGPoint(x: CGFloat(knob[0]), y: CGFloat(knob[1]))
                                var stem = Path()
                                stem.move(to: topMid)
                                stem.addLine(to: knobPt)
                                context.stroke(stem, with: .color(Color.accentColor), lineWidth: 1.25)
                                let knobCircle = Path(ellipseIn: CGRect(x: knobPt.x - 5.5, y: knobPt.y - 5.5, width: 11, height: 11))
                                context.fill(knobCircle, with: .color(.white))
                                context.stroke(knobCircle, with: .color(Color.accentColor), lineWidth: 1.8)
                            }
                            for c in cgCorners {
                                let rect = CGRect(x: c.x - 4.5, y: c.y - 4.5, width: 9, height: 9)
                                let handle = Path(roundedRect: rect, cornerRadius: 2)
                                context.fill(handle, with: .color(.white))
                                context.stroke(handle, with: .color(Color.accentColor), lineWidth: 1.6)
                            }
                        }
                    }
                }

                if snap.transformMode == "mesh_warp", !snap.transformMeshPointsScreen.isEmpty {
                    let mesh = snap.transformMeshPointsScreen.compactMap { pt -> CGPoint? in
                        guard pt.count == 2 else { return nil }
                        return CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                    }
                    if mesh.count == 16 {
                        var grid = Path()
                        for r in 0..<4 {
                            for c in 0..<4 {
                                let idx = r * 4 + c
                                if c < 3 {
                                    grid.move(to: mesh[idx])
                                    grid.addLine(to: mesh[idx + 1])
                                }
                                if r < 3 {
                                    grid.move(to: mesh[idx])
                                    grid.addLine(to: mesh[idx + 4])
                                }
                            }
                        }
                        context.stroke(grid, with: .color(Color.accentColor.opacity(0.6)), lineWidth: 1)
                    }
                    for pt in mesh {
                        let dot = Path(ellipseIn: CGRect(x: pt.x - 4.5, y: pt.y - 4.5, width: 9, height: 9))
                        context.fill(dot, with: .color(.white))
                        context.stroke(dot, with: .color(Color.accentColor), lineWidth: 1.6)
                    }
                }
            }

            // 6. Procreate/Pixelmator-style Eyedropper Dual-Color Loupe Ring
            if let pos = snap.eyedropperLoupePos, pos.count == 2,
               let sampled = snap.eyedropperLoupeColor, sampled.count >= 3 {
                let cx = CGFloat(pos[0])
                let cy = max(40.0, CGFloat(pos[1]) - 42.0)
                let outerR: CGFloat = 24.0
                let innerR: CGFloat = 15.0
                let newCol = Color(.sRGB, red: Double(sampled[0]), green: Double(sampled[1]), blue: Double(sampled[2]), opacity: 1.0)
                let cmp = snap.eyedropperCompareColor ?? snap.color
                let oldCol = cmp.count >= 3
                    ? Color(.sRGB, red: Double(cmp[0]), green: Double(cmp[1]), blue: Double(cmp[2]), opacity: 1.0)
                    : newCol

                var topArc = Path()
                topArc.addArc(center: CGPoint(x: cx, y: cy), radius: (outerR + innerR) * 0.5, startAngle: .degrees(180), endAngle: .degrees(360), clockwise: false)
                context.stroke(topArc, with: .color(newCol), lineWidth: outerR - innerR)

                var bottomArc = Path()
                bottomArc.addArc(center: CGPoint(x: cx, y: cy), radius: (outerR + innerR) * 0.5, startAngle: .degrees(0), endAngle: .degrees(180), clockwise: false)
                context.stroke(bottomArc, with: .color(oldCol), lineWidth: outerR - innerR)

                let outerBorder = Path(ellipseIn: CGRect(x: cx - outerR, y: cy - outerR, width: outerR * 2, height: outerR * 2))
                context.stroke(outerBorder, with: .color(.white.opacity(0.92)), lineWidth: 1.5)
                let innerBorder = Path(ellipseIn: CGRect(x: cx - innerR, y: cy - innerR, width: innerR * 2, height: innerR * 2))
                context.stroke(innerBorder, with: .color(.black.opacity(0.35)), lineWidth: 1.0)
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

struct FreeTransformFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        HStack(spacing: 10) {
            Picker(
                "",
                selection: Binding(
                    get: { snap.transformMode },
                    set: { model.setTransformMode($0) }
                )
            ) {
                Text(L10n.pick(isZh, "缩放旋转", "Scale/Rotate")).tag("scale_rotate")
                Text(L10n.pick(isZh, "透视扭曲", "Perspective")).tag("perspective")
                Text(L10n.pick(isZh, "网格变形", "Mesh Warp")).tag("mesh_warp")
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.small)
            .frame(width: 224)
            .accessibilityLabel(L10n.pick(isZh, "自由变换模式", "Transform Mode"))

            if let summary = snap.transformSummary {
                Text(summary)
                    .font(MacTypography.monoValue)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }

            Divider()
                .frame(height: 16)

            Button {
                model.flipTransformHorizontal()
            } label: {
                Image(systemName: "arrow.left.and.right.righttriangle.left.righttriangle.right")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .help(L10n.pick(isZh, "水平翻转选区", "Flip Horizontal"))
            .accessibilityLabel(L10n.pick(isZh, "水平翻转变换内容", "Flip Horizontal"))

            Button {
                model.flipTransformVertical()
            } label: {
                Image(systemName: "arrow.up.and.down.righttriangle.up.righttriangle.down")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .help(L10n.pick(isZh, "垂直翻转选区", "Flip Vertical"))
            .accessibilityLabel(L10n.pick(isZh, "垂直翻转变换内容", "Flip Vertical"))

            Button {
                model.transformRotateByDeg(90)
            } label: {
                Image(systemName: "rotate.right")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .help(L10n.pick(isZh, "顺时针旋转 90°", "Rotate 90° CW"))
            .accessibilityLabel(L10n.pick(isZh, "顺时针旋转 90°", "Rotate 90° CW"))

            Divider()
                .frame(height: 16)

            Button(L10n.cancel(isZh: isZh), role: .cancel) {
                model.cancelFreeTransform()
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            Button(L10n.apply(isZh: isZh)) {
                model.commitFreeTransform()
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        }
        .padding(.horizontal, MacSpacing.md)
        .padding(.vertical, MacSpacing.sm)
        .macFloatingSurface(in: Capsule())
    }
}

struct AnimationTimelineFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let anim = model.snapshot.animation

        HStack(spacing: 10) {
            Button {
                model.toggleAnimationPlayback()
            } label: {
                Image(systemName: anim.playing ? "pause.fill" : "play.fill")
                    .font(.system(size: 11.5))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .accessibilityLabel(anim.playing ? L10n.pick(isZh, "暂停播放", "Pause") : L10n.pick(isZh, "播放动画", "Play"))

            Stepper(
                "\(Int(anim.fps.rounded())) FPS",
                value: Binding(
                    get: { Int(anim.fps.rounded()) },
                    set: { model.setAnimationFps(Float(max(1, min(60, $0)))) }
                ),
                in: 1...60
            )
            .font(MacTypography.monoValue)
            .controlSize(.small)

            Divider()
                .frame(height: 16)

            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: MacSpacing.xxs) {
                    ForEach(0..<max(0, anim.frameCount), id: \.self) { idx in
                        let selected = idx == anim.currentFrame
                        Button {
                            model.selectAnimationFrame(idx)
                        } label: {
                            Text("\(idx + 1)")
                                .font(selected ? MacTypography.captionMedium : MacTypography.caption)
                                .monospacedDigit()
                                .frame(minWidth: 24, minHeight: 22)
                                .background(
                                    RoundedRectangle(cornerRadius: 5, style: .continuous)
                                        .fill(selected ? Color.accentColor : Color.primary.opacity(0.08))
                                )
                                .foregroundStyle(selected ? Color.white : Color.primary)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(L10n.pick(isZh, "第 \(idx + 1) 帧", "Frame \(idx + 1)"))
                        .accessibilityAddTraits(selected ? [.isSelected] : [])
                    }
                }
            }
            .frame(maxWidth: 240, maxHeight: 26)

            Button {
                model.addAnimationFrame()
            } label: {
                Image(systemName: "plus")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .help(L10n.pick(isZh, "新建动画帧", "Add Frame"))
            .accessibilityLabel(L10n.pick(isZh, "新建动画帧", "Add Animation Frame"))

            Button {
                model.duplicateAnimationFrame()
            } label: {
                Image(systemName: "plus.square.on.square")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .help(L10n.pick(isZh, "复制当前帧", "Duplicate Frame"))
            .accessibilityLabel(L10n.pick(isZh, "复制当前动画帧", "Duplicate Frame"))

            Button {
                model.deleteAnimationFrame()
            } label: {
                Image(systemName: "trash")
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .help(L10n.pick(isZh, "删除当前帧", "Delete Frame"))
            .accessibilityLabel(L10n.pick(isZh, "删除当前动画帧", "Delete Frame"))

            Toggle(
                L10n.pick(isZh, "洋葱皮", "Onion"),
                isOn: Binding(
                    get: { anim.onionSkinEnabled },
                    set: { _ in model.toggleOnionSkin() }
                )
            )
            .toggleStyle(.button)
            .controlSize(.small)
            .font(MacTypography.caption)

            Button {
                model.toggleAnimationTimeline()
            } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 10.5, weight: .semibold))
            }
            .buttonStyle(.borderless)
            .help(L10n.pick(isZh, "关闭时间轴", "Close Timeline"))
            .accessibilityLabel(L10n.pick(isZh, "关闭动画时间轴", "Close Animation Timeline"))
        }
        .padding(.horizontal, MacSpacing.md)
        .padding(.vertical, MacSpacing.sm)
        .macFloatingSurface(in: RoundedRectangle(cornerRadius: MacRadius.lg, style: .continuous))
    }
}

struct RecoveryBannerView: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            if snap.autosaveAvailable {
                HStack(spacing: MacSpacing.sm) {
                    Image(systemName: "clock.arrow.circlepath")
                        .foregroundStyle(Color.accentColor)
                    Text(L10n.pick(isZh, "检测到上次未保存的自动恢复工程", "Unsaved autosave recovery found"))
                        .font(MacTypography.captionMedium)
                    Button(L10n.pick(isZh, "恢复", "Restore")) {
                        model.restoreAutosave()
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    Button(L10n.pick(isZh, "忽略", "Discard")) {
                        model.discardAutosave()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .padding(.horizontal, MacSpacing.md)
                .padding(.vertical, MacSpacing.sm)
                .macFloatingSurface(in: Capsule())
            }

            if let crashSummary = snap.pendingCrashSummary {
                HStack(spacing: MacSpacing.sm) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    Text(crashSummary)
                        .font(MacTypography.caption)
                        .lineLimit(1)
                    Button(L10n.pick(isZh, "知道了", "Dismiss")) {
                        model.dismissCrashNotice()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .padding(.horizontal, MacSpacing.md)
                .padding(.vertical, MacSpacing.sm)
                .macFloatingSurface(in: Capsule())
            }

            if let conflictPath = snap.externalConflictPath {
                let fileName = URL(fileURLWithPath: conflictPath).lastPathComponent
                HStack(spacing: MacSpacing.sm) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    Text(
                        L10n.pick(
                            isZh,
                            "磁盘上的工程已被外部修改 (\(fileName))",
                            "Project changed on disk (\(fileName))"
                        )
                    )
                    .font(MacTypography.captionMedium)
                    .lineLimit(1)
                    .help(conflictPath)
                    Button(L10n.pick(isZh, "另存冲突副本", "Save Conflict Copy")) {
                        model.resolveConflictSaveCopy()
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    Button(L10n.pick(isZh, "重新加载", "Reload")) {
                        model.resolveConflictReload()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    Button(L10n.pick(isZh, "覆盖磁盘", "Overwrite")) {
                        model.resolveConflictOverwrite()
                    }
                    .buttonStyle(.bordered)
                    .tint(.red)
                    .controlSize(.small)
                    Button(L10n.pick(isZh, "忽略", "Dismiss")) {
                        model.dismissExternalConflict()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .padding(.horizontal, MacSpacing.md)
                .padding(.vertical, MacSpacing.sm)
                .macFloatingSurface(in: Capsule())
            }
        }
    }
}

struct AiProposalFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        HStack(spacing: 10) {
            Label(L10n.pick(isZh, "AI 提案预览", "AI Proposal"), systemImage: "sparkles")
                .font(MacTypography.captionMedium)
                .foregroundStyle(Color.accentColor)

            Divider()
                .frame(height: 16)

            HStack(spacing: MacSpacing.xs) {
                Text(L10n.pick(isZh, "透明度", "Opacity"))
                    .font(MacTypography.caption)
                    .foregroundStyle(.secondary)
                Slider(
                    value: Binding(
                        get: { Double(snap.proposalOpacity) },
                        set: { model.setProposalOpacity(Float($0)) }
                    ),
                    in: 0...1
                )
                .controlSize(.small)
                .frame(width: 76)
                .accessibilityLabel(L10n.pick(isZh, "AI 提案叠加透明度", "AI Proposal Opacity"))
            }

            Toggle(
                L10n.pick(isZh, "分屏", "Split"),
                isOn: Binding(
                    get: { snap.proposalSplitMode },
                    set: { model.setProposalSplitMode($0) }
                )
            )
            .toggleStyle(.button)
            .controlSize(.small)
            .font(MacTypography.caption)

            if snap.proposalSplitMode {
                Slider(
                    value: Binding(
                        get: { Double(snap.proposalSplitX) },
                        set: { model.setProposalSplitX(Float($0)) }
                    ),
                    in: 0.05...0.95
                )
                .controlSize(.small)
                .frame(width: 72)
                .accessibilityLabel(L10n.pick(isZh, "分屏分割位置", "Split Divider Position"))
            }

            Divider()
                .frame(height: 16)

            Button(L10n.pick(isZh, "采纳", "Accept")) {
                model.acceptProposal()
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)

            Button(L10n.pick(isZh, "分叉层", "Fork")) {
                model.forkProposal()
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            Button(L10n.pick(isZh, "拒绝", "Reject"), role: .destructive) {
                model.rejectProposal()
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
        }
        .padding(.horizontal, MacSpacing.md)
        .padding(.vertical, MacSpacing.sm)
        .macFloatingSurface(in: Capsule())
    }
}

struct ReplayFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        HStack(spacing: 10) {
            Picker(
                L10n.pick(isZh, "回放模式", "Replay Mode"),
                selection: Binding(
                    get: { snap.replaySource },
                    set: { model.setReplaySource($0) }
                )
            ) {
                Text(L10n.pick(isZh, "成片延时", "Timelapse")).tag("timelapse")
                Text(L10n.pick(isZh, "逐笔轨迹", "Trajectory")).tag("trajectory")
            }
            .pickerStyle(.segmented)
            .labelsHidden()
            .controlSize(.small)
            .frame(width: 148)
            .help(L10n.pick(isZh, "成片延时按提交步骤呈现完整画布；逐笔轨迹按运笔顺序重放并支持显示笔尖移动", "Timelapse shows per-commit canvas frames; Trajectory replays stroke order with optional brush cursor"))

            if snap.replaySource == "trajectory" {
                Toggle(
                    isOn: Binding(
                        get: { snap.replayShowCursor },
                        set: { _ in model.toggleReplayShowCursor() }
                    )
                ) {
                    Label(
                        L10n.pick(isZh, "显示笔尖", "Cursor"),
                        systemImage: snap.replayShowCursor ? "cursorarrow.motionlines" : "cursorarrow"
                    )
                    .font(.system(size: 11, weight: .medium))
                }
                .toggleStyle(.button)
                .controlSize(.small)
                .help(L10n.pick(isZh, "在逐笔回放和导出的轨迹视频中显示移动中的画笔圆环与运笔尾迹", "Show moving brush cursor and motion trail during replay and trajectory video export"))
            }

            Button {
                model.toggleReplayPlaying()
            } label: {
                Image(systemName: snap.replayPlaying ? "pause.fill" : "play.fill")
                    .font(.system(size: 12))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)
            .accessibilityLabel(snap.replayPlaying ? L10n.pick(isZh, "暂停回放", "Pause Replay") : L10n.pick(isZh, "播放回放", "Play Replay"))

            Slider(
                value: Binding(
                    get: { Double(snap.replayProgress) },
                    set: { model.setReplayProgress(Float($0)) }
                ),
                in: 0...1
            )
            .controlSize(.small)
            .frame(width: 180)
            .accessibilityLabel(L10n.pick(isZh, "回放进度", "Replay Progress"))

            Text("\(Int((snap.replayProgress * 100.0).rounded()))%")
                .font(MacTypography.monoValue)
                .foregroundStyle(.secondary)
                .frame(width: 36, alignment: .trailing)

            Button(L10n.pick(isZh, "退出回放", "Done")) {
                model.toggleReplayMode()
            }
            .buttonStyle(.borderedProminent)
            .controlSize(.small)
        }
        .padding(.horizontal, MacSpacing.md)
        .padding(.vertical, MacSpacing.sm)
        .macFloatingSurface(in: Capsule())
    }
}
