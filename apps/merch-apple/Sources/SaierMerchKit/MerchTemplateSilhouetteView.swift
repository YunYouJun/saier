import SwiftUI

/// Compact vector thumbnail illustrating the real geometric silhouette of a print template
/// (circle, heart, standee with slot, keychain with punch hole, book spread with spine, or aspect-accurate card).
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
            if spec.shape == "circle" {
                Circle()
                    .fill(fillColor)
                    .overlay(Circle().strokeBorder(strokeColor, lineWidth: 1.4))
                    .overlay(
                        Circle()
                            .strokeBorder(strokeColor.opacity(0.45), style: StrokeStyle(lineWidth: 0.8, dash: [2, 1.5]))
                            .padding(3.5)
                    )
                    .padding(3)
            } else if spec.shape == "heart" {
                HeartSilhouetteShape()
                    .fill(fillColor)
                    .overlay(HeartSilhouetteShape().stroke(strokeColor, lineWidth: 1.4))
                    .padding(3)
            } else if spec.standee_slot_mm != nil {
                StandeeSilhouetteView(fillColor: fillColor, strokeColor: strokeColor)
            } else if spec.punch_hole_mm != nil {
                KeychainSilhouetteView(aspect: aspectRatio, fillColor: fillColor, strokeColor: strokeColor)
            } else if spec.spine_width_mm != nil {
                BookSpreadSilhouetteView(fillColor: fillColor, strokeColor: strokeColor)
            } else {
                let box = fittedRectSize(in: CGSize(width: 22, height: 22), aspect: aspectRatio)
                let radius: CGFloat = spec.shape == "rounded_rect" ? 4.0 : 1.8
                RoundedRectangle(cornerRadius: radius)
                    .fill(fillColor)
                    .overlay(RoundedRectangle(cornerRadius: radius).strokeBorder(strokeColor, lineWidth: 1.4))
                    .frame(width: box.width, height: box.height)
            }
        }
        .frame(width: 28, height: 28)
        .accessibilityHidden(true)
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
    let fillColor: Color
    let strokeColor: Color

    var body: some View {
        VStack(spacing: 1) {
            ZStack(alignment: .bottom) {
                RoundedRectangle(cornerRadius: 6)
                    .fill(fillColor)
                    .overlay(RoundedRectangle(cornerRadius: 6).strokeBorder(strokeColor, lineWidth: 1.4))
                    .frame(width: 16, height: 19)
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
    let aspect: CGFloat
    let fillColor: Color
    let strokeColor: Color

    var body: some View {
        let width = min(19.0, max(13.0, 17.0 * sqrt(aspect)))
        VStack(spacing: 0) {
            Circle()
                .strokeBorder(strokeColor, lineWidth: 1.3)
                .frame(width: 6, height: 6)
                .offset(y: 2)
            RoundedRectangle(cornerRadius: 5)
                .fill(fillColor)
                .overlay(RoundedRectangle(cornerRadius: 5).strokeBorder(strokeColor, lineWidth: 1.4))
                .frame(width: width, height: 19)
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
