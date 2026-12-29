import SwiftUI

/// Composable vector thumbnail illustrating the real geometric silhouette of a print template
/// as Base Shape (`circle`, `heart`, `rounded_rect`, `rect`) + Attachment Overlay
/// (top punch ring, standee slot base, or book spine fold lines).
public struct MerchTemplateSilhouetteView: View {
    public let spec: MerchTemplateSpec
    public let isSelected: Bool

    public init(spec: MerchTemplateSpec, isSelected: Bool) {
        self.spec = spec
        self.isSelected = isSelected
    }

    private var strokeColor: Color {
        isSelected ? .accentColor : .secondary
    }

    private var fillColor: Color {
        isSelected ? Color.accentColor.opacity(0.16) : Color.secondary.opacity(0.10)
    }

    public var body: some View {
        ZStack {
            if spec.isDieCutSticker {
                StickerSilhouetteView(fillColor: fillColor, strokeColor: strokeColor)
            } else if spec.standee_slot_mm != nil {
                StandeeSilhouetteView(shape: spec.shape, fillColor: fillColor, strokeColor: strokeColor)
            } else if spec.punch_hole_mm != nil {
                KeychainSilhouetteView(shape: spec.shape, aspect: aspectRatio, fillColor: fillColor, strokeColor: strokeColor)
            } else if spec.spine_width_mm != nil {
                BookSpreadSilhouetteView(fillColor: fillColor, strokeColor: strokeColor)
            } else {
                baseShapeView(size: fittedRectSize(in: CGSize(width: 22, height: 22), aspect: aspectRatio), showSafeRing: true)
            }
        }
        .frame(width: 28, height: 28)
        .accessibilityHidden(true)
    }

    @ViewBuilder
    private func baseShapeView(size: CGSize, showSafeRing: Bool) -> some View {
        if spec.shape == "circle" {
            Circle()
                .fill(fillColor)
                .overlay(Circle().strokeBorder(strokeColor, lineWidth: 1.4))
                .overlay {
                    if showSafeRing {
                        Circle()
                            .strokeBorder(strokeColor.opacity(0.45), style: StrokeStyle(lineWidth: 0.8, dash: [2, 1.5]))
                            .padding(3.5)
                    }
                }
                .frame(width: min(size.width, size.height), height: min(size.width, size.height))
        } else if spec.shape == "heart" {
            HeartSilhouetteShape()
                .fill(fillColor)
                .overlay(HeartSilhouetteShape().stroke(strokeColor, lineWidth: 1.4))
                .frame(width: size.width, height: size.height)
        } else {
            let radius: CGFloat = spec.shape == "rounded_rect" ? 4.0 : 1.8
            RoundedRectangle(cornerRadius: radius)
                .fill(fillColor)
                .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(strokeColor, lineWidth: 1.4))
                .frame(width: size.width, height: size.height)
        }
    }

    private var aspectRatio: CGFloat {
        let w = max(1.0, spec.trim_width_mm)
        let h = max(1.0, spec.trim_height_mm)
        return CGFloat(w / h)
    }

    private func fittedRectSize(in container: CGSize, aspect: CGFloat) -> CGSize {
        let clamped = min(2.2, max(0.45, aspect))
        if clamped >= 1.0 {
            return CGSize(width: container.width, height: max(9, container.width / clamped))
        }
        return CGSize(width: max(9, container.height * clamped), height: container.height)
    }
}

private struct HeartSilhouetteShape: Shape {
    func path(in rect: CGRect) -> Path {
        let w = rect.width
        let h = rect.height
        var path = Path()
        path.move(to: CGPoint(x: rect.midX, y: rect.minY + h * 0.90))
        path.addCurve(
            to: CGPoint(x: rect.minX + w * 0.06, y: rect.minY + h * 0.34),
            control1: CGPoint(x: rect.midX - w * 0.42, y: rect.minY + h * 0.68),
            control2: CGPoint(x: rect.minX + w * 0.06, y: rect.minY + h * 0.56)
        )
        path.addCurve(
            to: CGPoint(x: rect.midX, y: rect.minY + h * 0.25),
            control1: CGPoint(x: rect.minX + w * 0.06, y: rect.minY + h * 0.04),
            control2: CGPoint(x: rect.midX - w * 0.14, y: rect.minY + h * 0.04)
        )
        path.addCurve(
            to: CGPoint(x: rect.maxX - w * 0.06, y: rect.minY + h * 0.34),
            control1: CGPoint(x: rect.midX + w * 0.14, y: rect.minY + h * 0.04),
            control2: CGPoint(x: rect.maxX - w * 0.06, y: rect.minY + h * 0.04)
        )
        path.addCurve(
            to: CGPoint(x: rect.midX, y: rect.minY + h * 0.90),
            control1: CGPoint(x: rect.maxX - w * 0.06, y: rect.minY + h * 0.56),
            control2: CGPoint(x: rect.midX + w * 0.42, y: rect.minY + h * 0.68)
        )
        path.closeSubpath()
        return path
    }
}

private struct StandeeSilhouetteView: View {
    let shape: String
    let fillColor: Color
    let strokeColor: Color

    var body: some View {
        VStack(spacing: 1) {
            ZStack(alignment: .bottom) {
                if shape == "heart" {
                    HeartSilhouetteShape()
                        .fill(fillColor)
                        .overlay(HeartSilhouetteShape().stroke(strokeColor, lineWidth: 1.4))
                        .frame(width: 18, height: 18)
                } else {
                    RoundedRectangle(cornerRadius: shape == "circle" ? 9 : 6)
                        .fill(fillColor)
                        .overlay(RoundedRectangle(cornerRadius: shape == "circle" ? 9 : 6).strokeBorder(strokeColor, lineWidth: 1.4))
                        .frame(width: 16, height: 19)
                }
                Rectangle()
                    .fill(strokeColor)
                    .frame(width: 6, height: 2.2)
                    .offset(y: 1.6)
            }
            Capsule()
                .fill(strokeColor.opacity(0.65))
                .frame(width: 22, height: 2.4)
        }
    }
}

private struct KeychainSilhouetteView: View {
    let shape: String
    let aspect: CGFloat
    let fillColor: Color
    let strokeColor: Color

    var body: some View {
        let width = min(19.0, max(13.0, 17.0 * sqrt(aspect)))
        VStack(spacing: 0) {
            Circle()
                .strokeBorder(strokeColor, lineWidth: 1.3)
                .frame(width: 6, height: 6)
                .offset(y: shape == "heart" ? 3.5 : 2)
            if shape == "heart" {
                HeartSilhouetteShape()
                    .fill(fillColor)
                    .overlay(HeartSilhouetteShape().stroke(strokeColor, lineWidth: 1.4))
                    .frame(width: 19, height: 18)
            } else if shape == "circle" {
                Circle()
                    .fill(fillColor)
                    .overlay(Circle().strokeBorder(strokeColor, lineWidth: 1.4))
                    .frame(width: 17, height: 17)
            } else {
                RoundedRectangle(cornerRadius: shape == "rounded_rect" ? 5 : 2)
                    .fill(fillColor)
                    .overlay(RoundedRectangle(cornerRadius: shape == "rounded_rect" ? 5 : 2).strokeBorder(strokeColor, lineWidth: 1.4))
                    .frame(width: width, height: 19)
            }
        }
    }
}

private struct BookSpreadSilhouetteView: View {
    let fillColor: Color
    let strokeColor: Color

    var body: some View {
        ZStack {
            RoundedRectangle(cornerRadius: 2.2)
                .fill(fillColor)
                .overlay(RoundedRectangle(cornerRadius: 2.2).strokeBorder(strokeColor, lineWidth: 1.4))
                .frame(width: 23, height: 17)
            HStack(spacing: 2.5) {
                Rectangle()
                    .fill(strokeColor.opacity(0.75))
                    .frame(width: 0.9, height: 15)
                Rectangle()
                    .fill(strokeColor.opacity(0.75))
                    .frame(width: 0.9, height: 15)
            }
        }
    }
}

private struct StickerSilhouetteView: View {
    let fillColor: Color
    let strokeColor: Color

    var body: some View {
        ZStack {
            StickerCornerBody()
                .fill(fillColor)
                .overlay(StickerCornerBody().stroke(strokeColor, lineWidth: 1.4))
            StickerPeelFlap()
                .fill(strokeColor.opacity(0.28))
                .overlay(StickerPeelFlap().stroke(strokeColor, lineWidth: 1.1))
        }
        .frame(width: 20, height: 20)
    }
}

private struct StickerCornerBody: Shape {
    func path(in rect: CGRect) -> Path {
        let w = rect.width
        let fold = w * 0.34
        let r: CGFloat = 4.0
        var p = Path()
        p.move(to: CGPoint(x: rect.minX + r, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX - r, y: rect.minY))
        p.addQuadCurve(to: CGPoint(x: rect.maxX, y: rect.minY + r), control: CGPoint(x: rect.maxX, y: rect.minY))
        p.addLine(to: CGPoint(x: rect.maxX, y: rect.maxY - fold))
        p.addLine(to: CGPoint(x: rect.maxX - fold, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.minX + r, y: rect.maxY))
        p.addQuadCurve(to: CGPoint(x: rect.minX, y: rect.maxY - r), control: CGPoint(x: rect.minX, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.minX, y: rect.minY + r))
        p.addQuadCurve(to: CGPoint(x: rect.minX + r, y: rect.minY), control: CGPoint(x: rect.minX, y: rect.minY))
        p.closeSubpath()
        return p
    }
}

private struct StickerPeelFlap: Shape {
    func path(in rect: CGRect) -> Path {
        let fold = rect.width * 0.34
        var p = Path()
        p.move(to: CGPoint(x: rect.maxX - fold, y: rect.maxY))
        p.addLine(to: CGPoint(x: rect.maxX - fold, y: rect.maxY - fold + 1.5))
        p.addQuadCurve(
            to: CGPoint(x: rect.maxX, y: rect.maxY - fold),
            control: CGPoint(x: rect.maxX - fold + 1.5, y: rect.maxY - fold)
        )
        p.closeSubpath()
        return p
    }
}
