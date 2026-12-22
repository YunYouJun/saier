import AppKit
import QuartzCore
import SwiftUI

struct CanvasOverlayView: View {
    var model: StudioModel

    static func vectorPressureBadgeText(_ pressure: Float) -> String {
        String(format: "%.0f%%", max(0, pressure) * 100.0)
    }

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

            // 1b. Independent Ruler Layer Guides
            for ruler in snap.rulerLayers where ruler.visible {
                guard ruler.originScreen.count == 2,
                      ruler.radiiScreen.count == 2,
                      ruler.vpAScreen.count == 2,
                      ruler.vpBScreen.count == 2,
                      ruler.vpCScreen.count == 2 else { continue }
                let ox = CGFloat(ruler.originScreen[0])
                let oy = CGFloat(ruler.originScreen[1])
                let cR = ruler.guideColor.count >= 3 ? Double(ruler.guideColor[0]) : 0.24
                let cG = ruler.guideColor.count >= 3 ? Double(ruler.guideColor[1]) : 0.56
                let cB = ruler.guideColor.count >= 3 ? Double(ruler.guideColor[2]) : 0.96
                let alpha = min(max(Double(ruler.guideOpacity), 0.1), 1.0) * (ruler.isFocused ? 0.85 : 0.45)
                let gColor = Color(red: cR, green: cG, blue: cB, opacity: alpha)
                let rayAlpha = alpha * 0.72
                let lineW: CGFloat = ruler.isFocused ? 1.5 : 1.0

                for ray in ruler.raysScreen where ray.count == 5 {
                    let axis = Int(ray[0].rounded())
                    let rayColor: Color = switch axis {
                    case 1:
                        Color(red: 0.024, green: 0.714, blue: 0.831, opacity: rayAlpha)
                    case 2:
                        Color(red: 0.659, green: 0.333, blue: 0.969, opacity: rayAlpha)
                    default:
                        Color(red: cR, green: cG, blue: cB, opacity: rayAlpha)
                    }
                    var rp = Path()
                    rp.move(to: CGPoint(x: CGFloat(ray[1]), y: CGFloat(ray[2])))
                    rp.addLine(to: CGPoint(x: CGFloat(ray[3]), y: CGFloat(ray[4])))
                    context.stroke(rp, with: .color(rayColor), lineWidth: 1.0)
                }

                if let horizon = ruler.horizonScreen, horizon.count == 2,
                   horizon[0].count == 2, horizon[1].count == 2 {
                    var hp = Path()
                    hp.move(to: CGPoint(x: CGFloat(horizon[0][0]), y: CGFloat(horizon[0][1])))
                    hp.addLine(to: CGPoint(x: CGFloat(horizon[1][0]), y: CGFloat(horizon[1][1])))
                    context.stroke(hp, with: .color(.black.opacity(alpha * 0.45)), lineWidth: 3.0)
                    context.stroke(
                        hp,
                        with: .color(Color(red: 0.96, green: 0.62, blue: 0.04, opacity: alpha)),
                        lineWidth: ruler.isFocused ? 1.75 : 1.1
                    )
                }

                switch ruler.kind {
                case "ellipse":
                    let rx = max(0.5, CGFloat(ruler.radiiScreen[0]))
                    let ry = max(0.5, CGFloat(ruler.radiiScreen[1]))
                    let as_ = CGFloat(sin(Double(ruler.angleRad)))
                    let ac = CGFloat(cos(Double(ruler.angleRad)))
                    let rotRad = Double(snap.rotationDeg) * .pi / 180.0
                    let rs = CGFloat(sin(rotRad))
                    let rc = CGFloat(cos(rotRad))
                    let fx: CGFloat = snap.flipH ? -1.0 : 1.0
                    let xform = { (vx: CGFloat, vy: CGFloat) -> CGVector in
                        let mvx = vx * fx
                        return CGVector(dx: mvx * rc - vy * rs, dy: mvx * rs + vy * rc)
                    }
                    let ux = xform(rx * ac, rx * as_)
                    let uy = xform(-ry * as_, ry * ac)
                    var p = Path()
                    for i in 0...64 {
                        let t = (Double(i) / 64.0) * 2.0 * .pi
                        let ct = CGFloat(cos(t))
                        let st = CGFloat(sin(t))
                        let pt = CGPoint(x: ox + ux.dx * ct + uy.dx * st, y: oy + ux.dy * ct + uy.dy * st)
                        if i == 0 { p.move(to: pt) } else { p.addLine(to: pt) }
                    }
                    context.stroke(p, with: .color(gColor), lineWidth: lineW)
                    if ruler.isFocused {
                        var axes = Path()
                        axes.move(to: CGPoint(x: ox - ux.dx, y: oy - ux.dy))
                        axes.addLine(to: CGPoint(x: ox + ux.dx, y: oy + ux.dy))
                        axes.move(to: CGPoint(x: ox - uy.dx, y: oy - uy.dy))
                        axes.addLine(to: CGPoint(x: ox + uy.dx, y: oy + uy.dy))
                        context.stroke(
                            axes,
                            with: .color(Color(red: cR, green: cG, blue: cB, opacity: alpha * 0.45)),
                            lineWidth: 1.0
                        )
                        if let rotH = ruler.handles.first(where: { $0.kind == "rotate" }),
                           rotH.posScreen.count == 2 {
                            var stem = Path()
                            stem.move(to: CGPoint(x: ox - uy.dx, y: oy - uy.dy))
                            stem.addLine(to: CGPoint(x: CGFloat(rotH.posScreen[0]), y: CGFloat(rotH.posScreen[1])))
                            context.stroke(stem, with: .color(gColor), lineWidth: 1.2)
                        }
                    }

                case "concentric":
                    let baseR = max(16.0, CGFloat(ruler.radiiScreen[0]))
                    for k in 1...3 {
                        let r = baseR * CGFloat(k) * 0.5
                        let circle = Path(ellipseIn: CGRect(x: ox - r, y: oy - r, width: r * 2, height: r * 2))
                        context.stroke(circle, with: .color(gColor), lineWidth: lineW)
                    }

                default:
                    break
                }

                if let hMove = ruler.handles.first(where: { $0.kind == "horizon_move" }),
                   let hRot = ruler.handles.first(where: { $0.kind == "horizon_rotate" }),
                   hMove.posScreen.count == 2,
                   hRot.posScreen.count == 2 {
                    var hArm = Path()
                    hArm.move(to: CGPoint(x: CGFloat(hMove.posScreen[0]), y: CGFloat(hMove.posScreen[1])))
                    hArm.addLine(to: CGPoint(x: CGFloat(hRot.posScreen[0]), y: CGFloat(hRot.posScreen[1])))
                    context.stroke(
                        hArm,
                        with: .color(Color(red: 0.96, green: 0.62, blue: 0.04, opacity: alpha)),
                        lineWidth: 1.25
                    )
                }

                for h in ruler.handles where h.posScreen.count == 2 {
                    let hx = CGFloat(h.posScreen[0])
                    let hy = CGFloat(h.posScreen[1])
                    let r: CGFloat = (h.active || h.hovered) ? 6.5 : 5.0
                    let fillColor: Color = if h.active {
                        Color.accentColor
                    } else if h.hovered || h.kind == "horizon_move" || h.kind == "horizon_rotate" {
                        Color(red: 0.96, green: 0.62, blue: 0.04)
                    } else {
                        Color(red: cR, green: cG, blue: cB)
                    }
                    let shapePath: Path = if h.kind == "horizon_move" || h.kind == "horizon_rotate" {
                        {
                            var dp = Path()
                            dp.move(to: CGPoint(x: hx, y: hy - r))
                            dp.addLine(to: CGPoint(x: hx + r, y: hy))
                            dp.addLine(to: CGPoint(x: hx, y: hy + r))
                            dp.addLine(to: CGPoint(x: hx - r, y: hy))
                            dp.closeSubpath()
                            return dp
                        }()
                    } else {
                        Path(ellipseIn: CGRect(x: hx - r, y: hy - r, width: r * 2, height: r * 2))
                    }
                    context.fill(shapePath, with: .color(fillColor))
                    context.stroke(shapePath, with: .color(.white.opacity(0.95)), lineWidth: 1.4)
                    if ruler.isFocused && !h.label.isEmpty {
                        let txt = Text(h.label)
                            .font(.system(size: 9.5, weight: .semibold))
                            .foregroundColor(.white)
                        context.draw(
                            context.resolve(txt),
                            at: CGPoint(x: hx + 9, y: hy - 9),
                            anchor: .bottomLeading
                        )
                    }
                }
            }

            // 1c. Non-destructive Print & Merchandise Template Overlay
            if let printOv = snap.printTemplateOverlay, printOv.visible {
                if printOv.showTrimMask, printOv.maskOpacity > 0.01,
                   printOv.canvasQuadScreen.count == 4, printOv.trimMaskScreen.count >= 3 {
                    var maskPath = Path()
                    for (idx, pt) in printOv.canvasQuadScreen.enumerated() where pt.count == 2 {
                        let p = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                        if idx == 0 { maskPath.move(to: p) } else { maskPath.addLine(to: p) }
                    }
                    maskPath.closeSubpath()
                    for (idx, pt) in printOv.trimMaskScreen.enumerated() where pt.count == 2 {
                        let p = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                        if idx == 0 { maskPath.move(to: p) } else { maskPath.addLine(to: p) }
                    }
                    maskPath.closeSubpath()
                    context.fill(
                        maskPath,
                        with: .color(.black.opacity(Double(min(max(printOv.maskOpacity, 0), 0.95)))),
                        style: FillStyle(eoFill: true)
                    )
                }

                for guide in printOv.guides where guide.pointsScreen.count >= 2 {
                    var gp = Path()
                    for (idx, pt) in guide.pointsScreen.enumerated() where pt.count == 2 {
                        let p = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                        if idx == 0 { gp.move(to: p) } else { gp.addLine(to: p) }
                    }
                    if guide.closed { gp.closeSubpath() }
                    let (color, lineW, dash): (Color, CGFloat, [CGFloat]) = switch guide.role {
                    case "bleed":
                        (Color(red: 0.937, green: 0.267, blue: 0.267, opacity: 0.85), 1.3, [6, 4])
                    case "trim":
                        (Color(red: 0.024, green: 0.714, blue: 0.831, opacity: 0.92), 1.6, [])
                    case "safe":
                        (Color(red: 0.133, green: 0.773, blue: 0.369, opacity: 0.82), 1.2, [6, 4])
                    case "fold":
                        (Color(red: 0.961, green: 0.620, blue: 0.043, opacity: 0.88), 1.3, [6, 4])
                    default:
                        (Color(red: 0.659, green: 0.333, blue: 0.969, opacity: 0.88), 1.3, [4, 3])
                    }
                    context.stroke(
                        gp,
                        with: .color(color),
                        style: StrokeStyle(lineWidth: lineW, dash: dash)
                    )
                }
            }

            // 2. Selection segments & active previews are rendered by SelectionOverlayCanvas below.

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

            // 3b. Gradient drag direction & radial preview guide
            if let grad = snap.gradientPreviewScreen, grad.count == 2,
               grad[0].count == 2, grad[1].count == 2 {
                let a = CGPoint(x: CGFloat(grad[0][0]), y: CGFloat(grad[0][1]))
                let b = CGPoint(x: CGFloat(grad[1][0]), y: CGFloat(grad[1][1]))
                var line = Path()
                line.move(to: a)
                line.addLine(to: b)
                context.stroke(line, with: .color(Color.accentColor), lineWidth: 2.0)

                if snap.gradientRadial {
                    let radius = hypot(b.x - a.x, b.y - a.y)
                    if radius > 0.5 {
                        let ring = Path(
                            ellipseIn: CGRect(x: a.x - radius, y: a.y - radius, width: radius * 2, height: radius * 2)
                        )
                        context.stroke(
                            ring,
                            with: .color(Color.accentColor.opacity(0.65)),
                            style: StrokeStyle(lineWidth: 1.25, dash: [5, 4])
                        )
                    }
                }

                let startDot = Path(ellipseIn: CGRect(x: a.x - 4, y: a.y - 4, width: 8, height: 8))
                context.fill(startDot, with: .color(Color.accentColor))

                let endRing = Path(ellipseIn: CGRect(x: b.x - 4, y: b.y - 4, width: 8, height: 8))
                context.stroke(endRing, with: .color(.black.opacity(0.6)), lineWidth: 3.0)
                context.stroke(endRing, with: .color(.white), lineWidth: 1.5)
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
                if snap.tool == "vector_pressure" && selected {
                    let label = Text(Self.vectorPressureBadgeText(pt[2]))
                        .font(.system(size: 10, weight: .semibold, design: .monospaced))
                        .foregroundColor(.white)
                    let resolved = context.resolve(label)
                    let measured = resolved.measure(in: CGSize(width: 80, height: 24))
                    let origin = CGPoint(x: cx + 8, y: cy - measured.height - 10)
                    let pill = Path(
                        roundedRect: CGRect(
                            x: origin.x - 4,
                            y: origin.y - 2,
                            width: measured.width + 8,
                            height: measured.height + 4
                        ),
                        cornerRadius: 4
                    )
                    context.fill(pill, with: .color(Color.black.opacity(0.72)))
                    context.draw(resolved, at: origin, anchor: .topLeading)
                }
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

            // 7. On-Canvas Text Edit Overlay (box, handles, selection, IME preedit, caret)
            if let textOv = snap.textEditOverlay, textOv.boxCornersScreen.count == 4 {
                for quad in textOv.selectionQuadsScreen where quad.count == 4 {
                    var q = Path()
                    for (i, pt) in quad.enumerated() where pt.count == 2 {
                        let p = CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                        if i == 0 { q.move(to: p) } else { q.addLine(to: p) }
                    }
                    q.closeSubpath()
                    context.fill(q, with: .color(Color.accentColor.opacity(0.28)))
                }

                for quad in textOv.preeditQuadsScreen where quad.count == 4 {
                    let pts = quad.compactMap { pt -> CGPoint? in
                        guard pt.count == 2 else { return nil }
                        return CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                    }
                    if pts.count == 4 {
                        var q = Path()
                        q.move(to: pts[0]); q.addLine(to: pts[1]); q.addLine(to: pts[2]); q.addLine(to: pts[3])
                        q.closeSubpath()
                        context.fill(q, with: .color(Color.accentColor.opacity(0.14)))
                        var ul = Path()
                        ul.move(to: pts[3]); ul.addLine(to: pts[2])
                        context.stroke(ul, with: .color(Color.accentColor), lineWidth: 2.0)
                    }
                }

                let cgCorners = textOv.boxCornersScreen.compactMap { pt -> CGPoint? in
                    guard pt.count == 2 else { return nil }
                    return CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
                }
                if cgCorners.count == 4 {
                    var box = Path()
                    box.move(to: cgCorners[0]); box.addLine(to: cgCorners[1]); box.addLine(to: cgCorners[2]); box.addLine(to: cgCorners[3])
                    box.closeSubpath()
                    context.stroke(box, with: .color(Color.accentColor), lineWidth: 1.5)

                    if textOv.rotateKnobScreen.count == 2 {
                        let topMid = CGPoint(x: (cgCorners[0].x + cgCorners[1].x) * 0.5, y: (cgCorners[0].y + cgCorners[1].y) * 0.5)
                        let knob = CGPoint(x: CGFloat(textOv.rotateKnobScreen[0]), y: CGFloat(textOv.rotateKnobScreen[1]))
                        var stem = Path()
                        stem.move(to: topMid); stem.addLine(to: knob)
                        context.stroke(stem, with: .color(Color.accentColor), lineWidth: 1.4)
                        let kc = Path(ellipseIn: CGRect(x: knob.x - 5, y: knob.y - 5, width: 10, height: 10))
                        context.fill(kc, with: .color(.white))
                        context.stroke(kc, with: .color(Color.accentColor), lineWidth: 1.6)
                    }
                    for c in cgCorners {
                        let hr = Path(roundedRect: CGRect(x: c.x - 4, y: c.y - 4, width: 8, height: 8), cornerRadius: 2)
                        context.fill(hr, with: .color(.white))
                        context.stroke(hr, with: .color(Color.accentColor), lineWidth: 1.5)
                    }
                }

                if textOv.caretScreen.count == 2,
                   textOv.caretScreen[0].count == 2,
                   textOv.caretScreen[1].count == 2 {
                    var caretPath = Path()
                    caretPath.move(to: CGPoint(x: CGFloat(textOv.caretScreen[0][0]), y: CGFloat(textOv.caretScreen[0][1])))
                    caretPath.addLine(to: CGPoint(x: CGFloat(textOv.caretScreen[1][0]), y: CGFloat(textOv.caretScreen[1][1])))
                    context.stroke(caretPath, with: .color(.white.opacity(0.8)), lineWidth: 3.0)
                    context.stroke(caretPath, with: .color(Color.accentColor), lineWidth: 1.8)
                }
            }

            // 8. AI Lineart Cleanup ROI highlight
            if snap.aiCleanupRunning,
               let roiCorners = snap.aiCleanupRoiScreen,
               roiCorners.count == 4,
               roiCorners.allSatisfy({ $0.count == 2 }) {
                var roiPath = Path()
                roiPath.move(to: CGPoint(x: CGFloat(roiCorners[0][0]), y: CGFloat(roiCorners[0][1])))
                roiPath.addLine(to: CGPoint(x: CGFloat(roiCorners[1][0]), y: CGFloat(roiCorners[1][1])))
                roiPath.addLine(to: CGPoint(x: CGFloat(roiCorners[2][0]), y: CGFloat(roiCorners[2][1])))
                roiPath.addLine(to: CGPoint(x: CGFloat(roiCorners[3][0]), y: CGFloat(roiCorners[3][1])))
                roiPath.closeSubpath()

                context.fill(roiPath, with: .color(Color.cyan.opacity(0.06)))
                context.stroke(
                    roiPath,
                    with: .color(Color.cyan.opacity(0.85)),
                    style: StrokeStyle(lineWidth: 1.5, dash: [6, 4])
                )
            }
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }
}

/// Native AppKit click-through overlay (`hitTest` always returns `nil`) rendering committed
/// marching-ants selection contours and 120Hz real-time drag previews via CoreGraphics without
/// SwiftUI `TimelineView` hit-testing interference over `MetalCanvasView`.
struct SelectionOverlayCanvas: NSViewRepresentable {
    var overlay: SelectionOverlayState
    var lassoFillColor: Color
    @Environment(\.accessibilityReduceMotion) private var reduceMotion

    func makeNSView(context: Context) -> SelectionOverlayNSView {
        SelectionOverlayNSView()
    }

    func updateNSView(_ nsView: SelectionOverlayNSView, context: Context) {
        // Track lightweight SelectionOverlayState updates directly (never touches StudioModel.snapshot).
        let _ = overlay.geometryTick
        nsView.update(overlay: overlay, lassoFillColor: NSColor(lassoFillColor), reduceMotion: reduceMotion)
    }

    static func dismantleNSView(_ nsView: SelectionOverlayNSView, coordinator: ()) {
        nsView.stopAnimation()
    }
}

@MainActor
final class SelectionOverlayNSView: NSView {
    private var committedPath: CGPath = CGMutablePath()
    private var rectQuad: [[Float]]? = nil
    private var lassoPts: [[Float]] = []
    private var isClosedPreview: Bool = false
    private var lassoFillPreview: CGColor?
    private var dragOp: String? = nil
    private var sizeDoc: [UInt32]? = nil
    private var selectionDragActive: Bool = false
    private var stabilizerGuide: [[Float]]? = nil
    private var reduceMotion: Bool = false
    private var antsTimer: Timer?

    override var isFlipped: Bool { true }
    override var isOpaque: Bool { false }

    // 100% AppKit-guaranteed click-through: never intercepts mouse, tablet, or scroll events.
    override func hitTest(_ point: NSPoint) -> NSView? {
        nil
    }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
        layer?.backgroundColor = NSColor.clear.cgColor
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) {
        fatalError("init(coder:) has not been implemented")
    }

    func update(overlay: SelectionOverlayState, lassoFillColor: NSColor, reduceMotion: Bool) {
        committedPath = overlay.committedCGPath
        rectQuad = overlay.activeRectPreviewScreen
        lassoPts = overlay.activeLassoPreviewScreen
        isClosedPreview = overlay.activeSelectionPreviewClosed
        lassoFillPreview = overlay.activeLassoFillMode ? lassoFillColor.withAlphaComponent(0.28).cgColor : nil
        dragOp = overlay.activeSelectionDragOp
        sizeDoc = overlay.activeSelectionSizeDoc
        selectionDragActive = overlay.selectionDragActive
        stabilizerGuide = overlay.stabilizerGuideScreen
        self.reduceMotion = reduceMotion

        let shouldAnimateAnts = !committedPath.isEmpty && !selectionDragActive && !reduceMotion
        if shouldAnimateAnts {
            if antsTimer == nil {
                let timer = Timer(timeInterval: 0.1, repeats: true) { [weak self] _ in
                    Task { @MainActor [weak self] in
                        self?.needsDisplay = true
                    }
                }
                RunLoop.main.add(timer, forMode: .common)
                antsTimer = timer
            }
        } else {
            stopAnimation()
        }

        needsDisplay = true
    }

    func stopAnimation() {
        antsTimer?.invalidate()
        antsTimer = nil
    }

    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        if window == nil {
            stopAnimation()
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let hasCommitted = !committedPath.isEmpty
        let hasRect = rectQuad != nil
        let hasLasso = lassoPts.count >= 2
        let hasStabGuide = stabilizerGuide?.count == 2
        guard hasCommitted || hasRect || hasLasso || hasStabGuide else { return }
        guard let ctx = NSGraphicsContext.current?.cgContext else { return }

        let now = reduceMotion ? 0.0 : CACurrentMediaTime()
        let committedPhase = CGFloat(-((now * 16.0).truncatingRemainder(dividingBy: 10.0)))
        let previewPhase = CGFloat(-((now * 18.0).truncatingRemainder(dividingBy: 9.0)))

        // 1. Committed selection marching ants (pre-built continuous closed contour loops)
        if hasCommitted {
            ctx.saveGState()
            ctx.addPath(committedPath)
            ctx.setStrokeColor(NSColor.black.withAlphaComponent(0.76).cgColor)
            ctx.setLineWidth(1.15)
            ctx.strokePath()

            ctx.addPath(committedPath)
            ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.96).cgColor)
            ctx.setLineWidth(1.0)
            ctx.setLineDash(phase: committedPhase, lengths: [5.0, 5.0])
            ctx.strokePath()
            ctx.restoreGState()
        }

        // 2. Real-time drag preview (Rect, Ellipse, Lasso) with dual-contrast dashed outline
        let isSubtract = dragOp == "subtract"
        let accentCG = NSColor.controlAccentColor.usingColorSpace(.sRGB) ?? NSColor.systemBlue
        let fillColor: CGColor = isSubtract
            ? NSColor(srgbRed: 0.94, green: 0.32, blue: 0.28, alpha: 0.10).cgColor
            : accentCG.withAlphaComponent(0.08).cgColor
        var hudAnchor: CGPoint?

        if let quad = rectQuad, quad.count == 4 {
            let cgPts = quad.compactMap { pt -> CGPoint? in
                guard pt.count == 2 else { return nil }
                return CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
            }
            if cgPts.count == 4 {
                let path = CGMutablePath()
                path.move(to: cgPts[0])
                path.addLine(to: cgPts[1])
                path.addLine(to: cgPts[2])
                path.addLine(to: cgPts[3])
                path.closeSubpath()

                ctx.saveGState()
                ctx.addPath(path)
                ctx.setFillColor(fillColor)
                ctx.fillPath()

                ctx.addPath(path)
                ctx.setStrokeColor(NSColor.black.withAlphaComponent(0.72).cgColor)
                ctx.setLineWidth(1.2)
                ctx.strokePath()

                ctx.addPath(path)
                ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.96).cgColor)
                ctx.setLineWidth(1.0)
                ctx.setLineDash(phase: previewPhase, lengths: [5.0, 4.0])
                ctx.strokePath()
                ctx.restoreGState()
                hudAnchor = cgPts[2]
            }
        }

        if hasLasso {
            let cgPts = lassoPts.compactMap { pt -> CGPoint? in
                guard pt.count == 2 else { return nil }
                return CGPoint(x: CGFloat(pt[0]), y: CGFloat(pt[1]))
            }
            if cgPts.count >= 2 {
                if isClosedPreview {
                    let path = CGMutablePath()
                    path.move(to: cgPts[0])
                    for pt in cgPts.dropFirst() {
                        path.addLine(to: pt)
                    }
                    path.closeSubpath()

                    ctx.saveGState()
                    if lassoFillPreview != nil && hasCommitted {
                        ctx.addPath(committedPath)
                        ctx.clip(using: .evenOdd)
                    }
                    ctx.addPath(path)
                    ctx.setFillColor(lassoFillPreview ?? fillColor)
                    ctx.drawPath(using: .eoFill)
                    ctx.restoreGState()

                    ctx.saveGState()
                    ctx.addPath(path)
                    ctx.setStrokeColor(NSColor.black.withAlphaComponent(0.72).cgColor)
                    ctx.setLineWidth(1.2)
                    ctx.strokePath()

                    ctx.addPath(path)
                    ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.96).cgColor)
                    ctx.setLineWidth(1.0)
                    ctx.setLineDash(phase: previewPhase, lengths: [5.0, 4.0])
                    ctx.strokePath()
                    ctx.restoreGState()

                    if let maxX = cgPts.map(\.x).max(), let maxY = cgPts.map(\.y).max() {
                        hudAnchor = CGPoint(x: maxX, y: maxY)
                    }
                } else {
                    ctx.saveGState()
                    if cgPts.count >= 3 {
                        let closedFill = CGMutablePath()
                        closedFill.move(to: cgPts[0])
                        for pt in cgPts.dropFirst() {
                            closedFill.addLine(to: pt)
                        }
                        closedFill.closeSubpath()
                        ctx.addPath(closedFill)
                        ctx.setFillColor(
                            isSubtract
                                ? NSColor(srgbRed: 0.94, green: 0.32, blue: 0.28, alpha: 0.08).cgColor
                                : accentCG.withAlphaComponent(0.07).cgColor
                        )
                        ctx.fillPath(using: .evenOdd)
                    }

                    // Subtle dashed closing chord
                    ctx.move(to: cgPts[cgPts.count - 1])
                    ctx.addLine(to: cgPts[0])
                    ctx.setStrokeColor(NSColor.black.withAlphaComponent(0.38).cgColor)
                    ctx.setLineWidth(1.0)
                    ctx.setLineDash(phase: 0.0, lengths: [3.0, 4.0])
                    ctx.strokePath()

                    ctx.move(to: cgPts[cgPts.count - 1])
                    ctx.addLine(to: cgPts[0])
                    ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.65).cgColor)
                    ctx.setLineWidth(1.0)
                    ctx.setLineDash(phase: 1.5, lengths: [3.0, 4.0])
                    ctx.strokePath()

                    // Active drawn lasso path
                    let openPath = CGMutablePath()
                    openPath.move(to: cgPts[0])
                    for pt in cgPts.dropFirst() {
                        openPath.addLine(to: pt)
                    }
                    ctx.setLineDash(phase: 0.0, lengths: [])
                    ctx.addPath(openPath)
                    ctx.setStrokeColor(NSColor.black.withAlphaComponent(0.72).cgColor)
                    ctx.setLineWidth(1.2)
                    ctx.strokePath()

                    ctx.addPath(openPath)
                    ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.96).cgColor)
                    ctx.setLineWidth(1.0)
                    ctx.setLineDash(phase: previewPhase, lengths: [5.0, 4.0])
                    ctx.strokePath()

                    // Origin anchor dot
                    let start = cgPts[0]
                    let dotRect = CGRect(x: start.x - 3, y: start.y - 3, width: 6, height: 6)
                    ctx.setLineDash(phase: 0.0, lengths: [])
                    ctx.setFillColor(NSColor.white.withAlphaComponent(0.95).cgColor)
                    ctx.fillEllipse(in: dotRect)
                    ctx.setStrokeColor(NSColor.black.withAlphaComponent(0.78).cgColor)
                    ctx.setLineWidth(1.2)
                    ctx.strokeEllipse(in: dotRect)
                    ctx.restoreGState()

                    hudAnchor = cgPts[cgPts.count - 1]
                }
            }
        }

        // 3. Compact live dimensions / operation HUD pill while dragging
        if let dim = sizeDoc,
           dim.count == 2,
           (dim[0] > 0 || dim[1] > 0),
           let anchor = hudAnchor {
            let prefix: String = switch dragOp {
            case "add": "+ "
            case "subtract": "− "
            default: ""
            }
            let text = "\(prefix)\(dim[0]) × \(dim[1]) px" as NSString
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.monospacedSystemFont(ofSize: 11, weight: .medium),
                .foregroundColor: NSColor.white.withAlphaComponent(0.96),
            ]
            let textSize = text.size(withAttributes: attrs)
            let padX: CGFloat = 7
            let padY: CGFloat = 3.5
            let pillW = textSize.width + padX * 2
            let pillH = textSize.height + padY * 2
            let minX: CGFloat = 8
            let minY: CGFloat = 8
            let maxX = max(minX, bounds.width - pillW - 8)
            let maxY = max(minY, bounds.height - pillH - 8)
            let px = min(max(anchor.x + 12, minX), maxX)
            let py = min(max(anchor.y + 12, minY), maxY)
            let pillRect = CGRect(x: px, y: py, width: pillW, height: pillH)
            let pillPath = CGPath(roundedRect: pillRect, cornerWidth: 6, cornerHeight: 6, transform: nil)

            ctx.saveGState()
            ctx.addPath(pillPath)
            ctx.setFillColor(NSColor.black.withAlphaComponent(0.76).cgColor)
            ctx.fillPath()
            ctx.addPath(pillPath)
            ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.20).cgColor)
            ctx.setLineWidth(1.0)
            ctx.strokePath()
            ctx.restoreGState()

            text.draw(at: CGPoint(x: px + padX, y: py + padY), withAttributes: attrs)
        }

        // 4. 120Hz SAI2 pull-string stabilizer tether (guide[0] = ink dot, guide[1] = cursor ring)
        if let guide = stabilizerGuide, guide.count == 2,
           guide[0].count == 2, guide[1].count == 2 {
            let inkPt = CGPoint(x: CGFloat(guide[0][0]), y: CGFloat(guide[0][1]))
            let rawPt = CGPoint(x: CGFloat(guide[1][0]), y: CGFloat(guide[1][1]))
            ctx.saveGState()
            ctx.move(to: inkPt)
            ctx.addLine(to: rawPt)
            ctx.setStrokeColor(accentCG.withAlphaComponent(0.85).cgColor)
            ctx.setLineWidth(1.2)
            ctx.strokePath()

            let inkRect = CGRect(x: inkPt.x - 3.5, y: inkPt.y - 3.5, width: 7.0, height: 7.0)
            ctx.setFillColor(accentCG.cgColor)
            ctx.fillEllipse(in: inkRect)
            ctx.setStrokeColor(NSColor.white.withAlphaComponent(0.95).cgColor)
            ctx.setLineWidth(1.2)
            ctx.strokeEllipse(in: inkRect)

            let rawRect = CGRect(x: rawPt.x - 5.0, y: rawPt.y - 5.0, width: 10.0, height: 10.0)
            ctx.setStrokeColor(accentCG.withAlphaComponent(0.90).cgColor)
            ctx.setLineWidth(1.2)
            ctx.strokeEllipse(in: rawRect)
            ctx.restoreGState()
        }
    }
}

struct SelectionFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        HStack(spacing: 6) {
            Label(
                L10n.pick(isZh, "选区中", "Selection"),
                systemImage: "selection.pin.in.out"
            )
            .font(MacTypography.captionMedium)
            .foregroundStyle(.secondary)
            .padding(.trailing, 2)

            Button(L10n.pick(isZh, "剪切", "Cut")) {
                model.cutSelection()
            }
            .help(L10n.pick(isZh, "剪切选区 (⌘X)", "Cut Selection (⌘X)"))

            Button(L10n.pick(isZh, "复制", "Copy")) {
                model.copySelection()
            }
            .help(L10n.pick(isZh, "拷贝选区 (⌘C)", "Copy Selection (⌘C)"))

            Button(L10n.pick(isZh, "填充", "Fill")) {
                model.fillSelection()
            }

            Button(L10n.pick(isZh, "变换", "Transform")) {
                model.beginFreeTransform()
            }
            .help(L10n.pick(isZh, "自由变换 (⇧⌘T)", "Free Transform (⇧⌘T)"))

            Divider()
                .frame(height: 14)

            Button(L10n.pick(isZh, "取消选区", "Deselect")) {
                model.deselect()
            }
            .help(L10n.pick(isZh, "取消选区 (⌘D / Esc)", "Deselect (⌘D / Esc)"))
        }
        .buttonStyle(.bordered)
        .controlSize(.small)
        .padding(.horizontal, 10)
        .padding(.vertical, 6)
        .macFloatingSurface(in: Capsule())
    }
}

struct TextEditFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        if let ov = model.snapshot.textEditOverlay {
            HStack(spacing: 8) {
                Button {
                    model.updateActiveTextEditSpec(fontWeight: ov.fontWeight >= 600 ? 400 : 700)
                } label: {
                    Text("B").font(.system(size: 12, weight: .bold))
                }
                .buttonStyle(.bordered)
                .tint(ov.fontWeight >= 600 ? .accentColor : .secondary)
                .controlSize(.small)

                Button {
                    model.updateActiveTextEditSpec(italic: !ov.italic)
                } label: {
                    Text("I").font(.system(size: 12).italic())
                }
                .buttonStyle(.bordered)
                .tint(ov.italic ? .accentColor : .secondary)
                .controlSize(.small)

                Picker(
                    "",
                    selection: Binding(
                        get: { ov.align },
                        set: { model.updateActiveTextEditSpec(align: $0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "左", "L")).tag("left")
                    Text(L10n.pick(isZh, "中", "C")).tag("center")
                    Text(L10n.pick(isZh, "右", "R")).tag("right")
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .controlSize(.small)
                .frame(width: 112)

                Button {
                    model.updateActiveTextEditSpec(vertical: !ov.vertical)
                } label: {
                    Text(ov.vertical ? L10n.pick(isZh, "竖", "V") : L10n.pick(isZh, "横", "H"))
                        .font(.system(size: 11, weight: .medium))
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                Divider().frame(height: 16)

                Button(L10n.pick(isZh, "取消", "Cancel")) {
                    model.cancelTextEdit()
                }
                .buttonStyle(.bordered)
                .controlSize(.small)

                Button(L10n.pick(isZh, "完成", "Done")) {
                    model.commitTextEdit()
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
            }
            .padding(.horizontal, MacSpacing.md)
            .padding(.vertical, MacSpacing.sm)
            .macFloatingSurface(in: Capsule())
        }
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

struct UpdateBannerView: View {
    var registry: WorkspaceRegistry
    var isZh: Bool

    var body: some View {
        let update = registry.currentUpdateState
        if update.showBanner {
            ViewThatFits(in: .horizontal) {
                HStack(spacing: MacSpacing.sm) {
                    status(update)
                    actions(update)
                }
                VStack(alignment: .leading, spacing: MacSpacing.xs) {
                    status(update)
                    actions(update)
                }
            }
            .padding(.horizontal, MacSpacing.md)
            .padding(.vertical, MacSpacing.sm)
            .macFloatingSurface(in: RoundedRectangle(cornerRadius: MacRadius.panel))
        }
    }

    @ViewBuilder
    private func status(_ update: MacUpdateView) -> some View {
        if update.isDownloading {
            UpdateDownloadProgressView(update: update, isZh: isZh)
        } else {
            HStack(spacing: MacSpacing.xs) {
                switch update.status {
                case "ready_to_install":
                    Image(systemName: "checkmark.circle.fill")
                        .foregroundStyle(MacSurfaceRole.statusPositive)
                    let version = update.latestVersion ?? ""
                    Text(L10n.pick(isZh, "更新 v\(version) 已下载并通过校验", "Update v\(version) downloaded and verified"))
                case "failed", "download_failed":
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    let message = update.status == "download_failed"
                        ? L10n.pick(isZh, "更新下载失败", "Update download failed")
                        : L10n.pick(isZh, "检查更新失败", "Update check failed")
                    Text(message)
                        .help(update.error ?? message)
                default:
                    Image(systemName: "arrow.down.circle.fill")
                        .foregroundStyle(Color.accentColor)
                    Text(update.availableLabel(isZh: isZh))
                }
            }
            .font(MacTypography.captionMedium)
        }
    }

    private func actions(_ update: MacUpdateView) -> some View {
        HStack(spacing: MacSpacing.xs) {
            UpdateActionButtons(registry: registry, update: update, isZh: isZh)
            if update.status == "failed" {
                Button(L10n.pick(isZh, "重试检查", "Retry Check")) {
                    registry.checkForUpdates()
                }
                .buttonStyle(.bordered)
            }
            if update.isDownloading {
                Button(L10n.pick(isZh, "隐藏到后台", "Hide Download")) {
                    registry.dismissUpdateBanner()
                }
                .buttonStyle(.bordered)
            } else {
                Button {
                    registry.dismissUpdateBanner()
                } label: {
                    Image(systemName: "xmark")
                        .font(.system(size: 10, weight: .semibold))
                }
                .buttonStyle(.borderless)
                .foregroundStyle(.secondary)
                .help(L10n.pick(isZh, "关闭提示", "Dismiss"))
                .accessibilityLabel(L10n.pick(isZh, "关闭提示", "Dismiss"))
            }
        }
        .controlSize(.small)
    }
}

struct UpdateActionButtons: View {
    var registry: WorkspaceRegistry
    var update: MacUpdateView
    var isZh: Bool

    var body: some View {
        switch update.status {
        case "available", "download_failed":
            if let version = update.latestVersion {
                Button(L10n.pick(isZh, "跳过此版本", "Skip This Version")) {
                    registry.skipUpdateVersion(version)
                }
                .buttonStyle(.bordered)
            }
            if let urlString = update.releaseUrl, let url = URL(string: urlString) {
                Button(update.assetName == nil
                    ? L10n.pick(isZh, "查看发布页", "View Release")
                    : L10n.pick(isZh, "更新日志", "Release Notes")) {
                    NSWorkspace.shared.open(url)
                }
                .buttonStyle(.bordered)
            }
            if update.assetName != nil {
                Button(update.status == "download_failed"
                    ? L10n.pick(isZh, "重试下载", "Retry Download")
                    : L10n.pick(isZh, "后台下载", "Download in Background")) {
                    registry.downloadUpdate()
                }
                .buttonStyle(.borderedProminent)
            }
        case "ready_to_install":
            Button(L10n.pick(isZh, "在访达中显示", "Show in Finder")) {
                registry.revealDownloadedUpdate()
            }
            .buttonStyle(.bordered)
            Button(L10n.pick(isZh, "打开安装包", "Open Installer")) {
                registry.launchDownloadedUpdate()
            }
            .buttonStyle(.borderedProminent)
        default:
            EmptyView()
        }
    }
}

struct UpdateDownloadProgressView: View {
    var update: MacUpdateView
    var isZh: Bool

    var body: some View {
        let version = update.latestVersion ?? ""
        if update.status == "verifying" {
            HStack(spacing: MacSpacing.xs) {
                ProgressView()
                    .controlSize(.small)
                Text(L10n.pick(isZh, "正在校验安装包…", "Verifying update…"))
                    .font(MacTypography.caption)
            }
        } else {
            let received = update.downloadedBytes ?? 0
            let receivedLabel = Self.byteLabel(received)
            let title = L10n.pick(isZh, "正在下载 v\(version)", "Downloading v\(version)")
            if let total = update.downloadTotalBytes, total > 0 {
                let progressLabel = "\(receivedLabel) / \(Self.byteLabel(total))"
                ProgressView(value: Double(min(received, total)), total: Double(total)) {
                    Text(title)
                } currentValueLabel: {
                    Text(progressLabel)
                        .monospacedDigit()
                }
                .font(MacTypography.caption)
                .controlSize(.small)
                .frame(width: 200)
            } else {
                HStack(spacing: MacSpacing.xs) {
                    ProgressView()
                        .controlSize(.small)
                    Text("\(title) · \(receivedLabel)")
                        .font(MacTypography.caption)
                        .monospacedDigit()
                }
            }
        }
    }

    private static func byteLabel(_ bytes: UInt64) -> String {
        ByteCountFormatter.string(fromByteCount: Int64(clamping: bytes), countStyle: .file)
    }
}

extension MacUpdateView {
    func availableLabel(isZh: Bool) -> String {
        let version = latestVersion ?? ""
        if assetName == nil {
            return L10n.pick(isZh, "发现 v\(version)，暂未提供原生版安装包", "v\(version) available · Native installer pending")
        }
        let size = assetSizeLabel.map { " (\($0))" } ?? ""
        return L10n.pick(isZh, "发现新版本 v\(version)\(size)", "Update v\(version) available\(size)")
    }
}

struct RecoveryBannerView: View {
    var model: StudioModel

    private func draftLabel(_ item: MacRecoveryItem) -> some View {
        HStack(spacing: MacSpacing.sm) {
            Text(item.title).font(MacTypography.captionMedium).help(item.title)
            if item.canvasWidth > 0 && item.canvasHeight > 0 {
                Text("\(item.canvasWidth)×\(item.canvasHeight)").font(MacTypography.caption)
            }
            if let path = item.originalPath {
                Text(path).font(MacTypography.caption).foregroundStyle(.secondary)
                    .truncationMode(.head).frame(maxWidth: 190, alignment: .leading).help(path)
            }
        }
        .lineLimit(1)
    }

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        VStack(alignment: .leading, spacing: MacSpacing.xs) {
            if snap.recoveryItems.count > 1 {
                VStack(spacing: MacSpacing.sm) {
                    HStack {
                        Label(L10n.pick(isZh, "恢复草稿", "Recover drafts") + " (\(snap.recoveryItems.count))",
                              systemImage: "clock.arrow.circlepath")
                        Spacer()
                        Button(L10n.pick(isZh, "全部恢复", "Restore All")) { model.restoreAllRecoveryItems() }
                            .buttonStyle(.borderedProminent)
                        Button(L10n.pick(isZh, "全部丢弃", "Discard All")) { model.discardAutosave() }
                    }
                    Divider()
                    ScrollView {
                        VStack(spacing: MacSpacing.xs) {
                            ForEach(snap.recoveryItems) { item in
                                HStack {
                                    draftLabel(item)
                                    Spacer()
                                    Button(L10n.pick(isZh, "恢复", "Restore")) { model.restoreRecoveryItem(id: item.id) }
                                    Button(L10n.pick(isZh, "丢弃", "Discard")) { model.discardRecoveryItem(id: item.id) }
                                }
                                .frame(height: 28)
                            }
                        }
                    }
                    .frame(height: CGFloat(min(5, snap.recoveryItems.count)) * (28 + MacSpacing.xs))
                }
                .controlSize(.small)
                .frame(maxWidth: 620)
                .padding(MacSpacing.md)
                .macFloatingSurface(in: RoundedRectangle(cornerRadius: MacRadius.panel))
            } else if snap.autosaveAvailable || !snap.recoveryItems.isEmpty {
                HStack(spacing: MacSpacing.sm) {
                    Image(systemName: "clock.arrow.circlepath")
                        .foregroundStyle(Color.accentColor)
                    if let item = snap.recoveryItems.first {
                        draftLabel(item)
                    } else {
                        Text(L10n.pick(isZh, "检测到上次未保存的自动恢复工程", "Unsaved autosave recovery found"))
                            .font(MacTypography.captionMedium)
                    }
                    Button(L10n.pick(isZh, "恢复", "Restore")) {
                        if let item = snap.recoveryItems.first {
                            model.restoreRecoveryItem(id: item.id)
                        } else {
                            model.restoreAutosave()
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    Button(L10n.pick(isZh, "丢弃", "Discard")) {
                        if let item = snap.recoveryItems.first {
                            model.discardRecoveryItem(id: item.id)
                        } else {
                            model.discardAutosave()
                        }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                }
                .padding(.horizontal, MacSpacing.md)
                .padding(.vertical, MacSpacing.sm)
                .macFloatingSurface(in: Capsule())
            }

            if snap.autosaveAvailable, let error = model.autosaveRecoveryError {
                Label(error, systemImage: "exclamationmark.triangle")
                    .font(MacTypography.caption)
                    .foregroundStyle(MacSurfaceRole.statusWarning)
                    .padding(.horizontal, MacSpacing.md)
                    .padding(.vertical, MacSpacing.sm)
                    .macFloatingSurface(in: RoundedRectangle(cornerRadius: MacRadius.panel))
            }

            if let crashSummary = snap.pendingCrashSummary {
                HStack(spacing: MacSpacing.sm) {
                    Image(systemName: "exclamationmark.triangle.fill")
                        .foregroundStyle(MacSurfaceRole.statusWarning)
                    Text(crashSummary)
                        .font(MacTypography.caption)
                        .lineLimit(1)
                    Button(L10n.pick(isZh, "一键反馈", "Report")) {
                        model.openFeedbackSheet(isCrash: true)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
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

struct AiCleanupProgressPill: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot
        let statusText = snap.aiCleanupStatusText
            ?? L10n.pick(isZh, "正在执行 AI 清稿…", "Running AI lineart cleanup…")

        HStack(spacing: MacSpacing.sm) {
            ProgressView()
                .controlSize(.small)
            Text(statusText)
                .font(MacTypography.captionMedium)
                .lineLimit(1)
            Button(L10n.cancel(isZh: isZh)) {
                model.cancelAiLineartCleanup()
            }
            .buttonStyle(.borderless)
            .font(MacTypography.captionMedium)
            .foregroundStyle(.secondary)
        }
        .padding(.horizontal, MacSpacing.md)
        .padding(.vertical, MacSpacing.xs)
        .macFloatingSurface(in: Capsule())
        .accessibilityElement(children: .combine)
        .accessibilityLabel(statusText)
    }
}

struct AiProposalFloatingBar: View {
    var model: StudioModel

    var body: some View {
        let isZh = model.isZh
        let snap = model.snapshot

        VStack(spacing: 6) {
            HStack(spacing: 8) {
                Label(
                    snap.proposalIsVector
                        ? L10n.pick(isZh, "矢量提案", "Vector Proposal")
                        : L10n.pick(isZh, "AI 提案预览", "AI Proposal"),
                    systemImage: "sparkles"
                )
                .font(MacTypography.captionMedium)
                .foregroundStyle(Color.accentColor)

                Divider()
                    .frame(height: 16)

                Picker(
                    L10n.pick(isZh, "对比模式", "Compare"),
                    selection: Binding(
                        get: { snap.proposalCompareMode },
                        set: { model.setProposalCompareMode($0) }
                    )
                ) {
                    Text(L10n.pick(isZh, "红蓝", "Red/Blue")).tag("red_blue")
                    Text(L10n.pick(isZh, "叠加", "Overlay")).tag("overlay")
                    Text(L10n.pick(isZh, "卷帘", "Split")).tag("split")
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .controlSize(.small)
                .frame(width: 146)

                if snap.proposalCompareMode == "split" {
                    Slider(
                        value: Binding(
                            get: { Double(snap.proposalSplitX) },
                            set: { model.setProposalSplitX(Float($0)) }
                        ),
                        in: 0.05...0.95
                    )
                    .controlSize(.small)
                    .frame(width: 72)
                    .accessibilityLabel(L10n.pick(isZh, "卷帘分割位置", "Split Divider Position"))
                } else {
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
                        .frame(width: 68)
                        .accessibilityLabel(L10n.pick(isZh, "AI 提案叠加透明度", "AI Proposal Opacity"))
                    }
                }

                Divider()
                    .frame(height: 16)

                if snap.proposalIsAiCleanup && !snap.proposalIsVector {
                    Button {
                        model.vectorizeProposalWithCurrentBrush()
                    } label: {
                        Label(
                            L10n.pick(isZh, "转矢量重绘", "Vectorize"),
                            systemImage: "scribble.variable"
                        )
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                    .tint(.indigo)
                }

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

            if snap.proposalIsAiCleanup {
                HStack(spacing: 8) {
                    if !snap.proposalIsVector {
                        HStack(spacing: 2) {
                            Text(L10n.pick(isZh, "微调", "Nudge"))
                                .font(MacTypography.caption)
                                .foregroundStyle(.secondary)
                            Button { model.nudgeProposalOffset(dx: -1, dy: 0) } label: {
                                Image(systemName: "arrow.left")
                            }
                            .buttonStyle(.borderless)
                            .controlSize(.mini)
                            Button { model.nudgeProposalOffset(dx: 0, dy: -1) } label: {
                                Image(systemName: "arrow.up")
                            }
                            .buttonStyle(.borderless)
                            .controlSize(.mini)
                            Button { model.nudgeProposalOffset(dx: 0, dy: 1) } label: {
                                Image(systemName: "arrow.down")
                            }
                            .buttonStyle(.borderless)
                            .controlSize(.mini)
                            Button { model.nudgeProposalOffset(dx: 1, dy: 0) } label: {
                                Image(systemName: "arrow.right")
                            }
                            .buttonStyle(.borderless)
                            .controlSize(.mini)

                            Text("(\(snap.proposalNudgeX), \(snap.proposalNudgeY))")
                                .font(MacTypography.monoCode)
                                .foregroundStyle(.secondary)
                            if snap.proposalNudgeX != 0 || snap.proposalNudgeY != 0 {
                                Button(L10n.pick(isZh, "归零", "Reset")) {
                                    model.resetProposalOffset()
                                }
                                .buttonStyle(.borderless)
                                .controlSize(.mini)
                            }
                        }

                        Divider()
                            .frame(height: 12)

                        Toggle(
                            L10n.pick(isZh, "去白底", "Remove White BG"),
                            isOn: Binding(
                                get: { snap.proposalForceLumaAlpha },
                                set: { model.setProposalForceLumaAlpha($0) }
                            )
                        )
                        .toggleStyle(.checkbox)
                        .controlSize(.mini)
                        .font(MacTypography.caption)
                    } else {
                        Text(
                            L10n.pick(
                                isZh,
                                "\(snap.proposalVectorStrokeCount) 笔矢量",
                                "\(snap.proposalVectorStrokeCount) vector strokes"
                            )
                        )
                        .font(MacTypography.captionMedium)
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(.primary.opacity(0.08), in: Capsule())

                        if let animProgress = snap.proposalInkingAnimProgress {
                            ProgressView(value: Double(animProgress))
                                .frame(width: 72)
                                .controlSize(.small)
                            Button(L10n.pick(isZh, "跳过动画", "Skip")) {
                                model.skipProposalInkingAnimation()
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                        } else if snap.proposalVectorStrokeCount > 0 {
                            Button {
                                model.replayProposalInkingAnimation()
                            } label: {
                                Label(
                                    L10n.pick(isZh, "重播勾线", "Replay Inking"),
                                    systemImage: "play.fill"
                                )
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.mini)
                        }
                    }

                    if let notes = snap.proposalNotes, !notes.isEmpty {
                        Divider()
                            .frame(height: 12)
                        Text(notes)
                            .font(MacTypography.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }
                }
            }
        }
        .padding(.horizontal, MacSpacing.md)
        .padding(.vertical, MacSpacing.sm)
        .macFloatingSurface(in: RoundedRectangle(cornerRadius: 16, style: .continuous))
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
