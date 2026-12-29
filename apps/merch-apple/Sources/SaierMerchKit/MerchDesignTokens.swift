import SwiftUI

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Spacing tokens aligned with Apple Pro Apps & macOS/iOS 26 compact studio density.
public enum MerchSpacing {
    public static let xxs: CGFloat = 4
    public static let xs: CGFloat = 6
    public static let sm: CGFloat = 8
    public static let md: CGFloat = 12
    public static let lg: CGFloat = 16
}

/// Corner radius scale for floating glass bars, cards, and controls.
public enum MerchRadius {
    public static let sm: CGFloat = 6
    public static let md: CGFloat = 10
    public static let lg: CGFloat = 14
}

/// Floating Liquid Glass surface modifier for HUDs, floating docks, pills, and toasts.
///
/// Never apply to the main Metal artwork canvas or opaque inspector body — strictly floating chrome.
/// Honors `Reduce Transparency` by falling back to an opaque semantic surface with a hairline border.
public struct MerchGlassSurfaceModifier<S: InsettableShape>: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    public let shape: S
    public let interactive: Bool

    public init(shape: S, interactive: Bool = false) {
        self.shape = shape
        self.interactive = interactive
    }

    private var opaqueBackground: Color {
        #if os(macOS)
        Color(nsColor: .windowBackgroundColor)
        #else
        Color(uiColor: .secondarySystemBackground)
        #endif
    }

    @ViewBuilder
    public func body(content: Content) -> some View {
        if reduceTransparency {
            content
                .background(opaqueBackground, in: shape)
                .overlay(
                    shape.strokeBorder(
                        .primary.opacity(contrast == .increased ? 0.36 : 0.14),
                        lineWidth: contrast == .increased ? 1.0 : 0.6
                    )
                )
                .shadow(color: .black.opacity(0.14), radius: 10, y: 3)
        } else {
            #if compiler(>=6.2)
            if #available(macOS 26.0, iOS 26.0, *) {
                content
                    .glassEffect(interactive ? .regular.interactive() : .regular, in: shape)
                    .overlay(
                        shape.strokeBorder(
                            .primary.opacity(contrast == .increased ? 0.30 : 0.06),
                            lineWidth: contrast == .increased ? 1.0 : 0.5
                        )
                    )
                    .shadow(color: .black.opacity(0.10), radius: 12, y: 4)
            } else {
                materialFallback(content)
            }
            #else
            materialFallback(content)
            #endif
        }
    }

    @ViewBuilder
    private func materialFallback(_ content: Content) -> some View {
        content
            .background(.regularMaterial, in: shape)
            .overlay(
                shape.strokeBorder(
                    .primary.opacity(contrast == .increased ? 0.34 : 0.12),
                    lineWidth: contrast == .increased ? 1.0 : 0.5
                )
            )
            .shadow(color: .black.opacity(0.14), radius: 10, y: 3)
    }
}

/// Groups sibling Liquid Glass elements inside a `GlassEffectContainer` on macOS/iOS 26+.
public struct MerchGlassGroup<Content: View>: View {
    public let spacing: CGFloat
    private let content: () -> Content

    public init(spacing: CGFloat = 10, @ViewBuilder content: @escaping () -> Content) {
        self.spacing = spacing
        self.content = content
    }

    @ViewBuilder
    public var body: some View {
        #if compiler(>=6.2)
        if #available(macOS 26.0, iOS 26.0, *) {
            GlassEffectContainer(spacing: spacing) {
                content()
            }
        } else {
            content()
        }
        #else
        content()
        #endif
    }
}

/// Dynamic 32pt right-edge linear fade mask on horizontal scroll views when more content lies to the right.
public struct RightScrollEdgeFadeModifier: ViewModifier {
    public let fadeWidth: CGFloat
    @State private var canScrollRight = false

    public init(fadeWidth: CGFloat = 32) {
        self.fadeWidth = fadeWidth
    }

    public func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: Bool.self) { geo in
                geo.contentSize.width + geo.contentInsets.trailing - geo.containerSize.width - geo.contentOffset.x > 1.0
            } action: { _, next in
                canScrollRight = next
            }
            .mask {
                GeometryReader { proxy in
                    if canScrollRight && proxy.size.width > fadeWidth {
                        let stop = max(0.0, min(1.0, (proxy.size.width - fadeWidth) / proxy.size.width))
                        LinearGradient(
                            stops: [
                                .init(color: .black, location: 0.0),
                                .init(color: .black, location: stop),
                                .init(color: .clear, location: 1.0),
                            ],
                            startPoint: .leading,
                            endPoint: .trailing
                        )
                    } else {
                        Color.black
                    }
                }
            }
    }
}

/// Overflow state for vertical scroll edge alpha masks.
public struct VerticalScrollEdgeFadeState: Equatable, Sendable {
    public let canScrollUp: Bool
    public let canScrollDown: Bool

    public init(canScrollUp: Bool, canScrollDown: Bool) {
        self.canScrollUp = canScrollUp
        self.canScrollDown = canScrollDown
    }

    public static func compute(
        contentOffsetY: CGFloat,
        contentHeight: CGFloat,
        containerHeight: CGFloat,
        topInset: CGFloat = 0,
        bottomInset: CGFloat = 0,
        tolerance: CGFloat = 1.0
    ) -> Self {
        guard containerHeight > 0 else {
            return Self(canScrollUp: false, canScrollDown: false)
        }
        let canUp = contentOffsetY + topInset > tolerance
        let canDown = contentHeight + bottomInset - (contentOffsetY + containerHeight) > tolerance
        return Self(canScrollUp: canUp, canScrollDown: canDown)
    }

    public static func compute(for geometry: ScrollGeometry, tolerance: CGFloat = 1.0) -> Self {
        compute(
            contentOffsetY: geometry.contentOffset.y,
            contentHeight: geometry.contentSize.height,
            containerHeight: geometry.containerSize.height,
            topInset: geometry.contentInsets.top,
            bottomInset: geometry.contentInsets.bottom,
            tolerance: tolerance
        )
    }
}

/// Dynamic top/bottom alpha fade mask on vertical scroll views when hidden content exists in that direction.
public struct VerticalScrollEdgeFadeModifier: ViewModifier {
    public let topFadeHeight: CGFloat
    public let bottomFadeHeight: CGFloat
    @State private var edgeState = VerticalScrollEdgeFadeState(canScrollUp: false, canScrollDown: false)

    public init(topFadeHeight: CGFloat = 22, bottomFadeHeight: CGFloat = 48) {
        self.topFadeHeight = topFadeHeight
        self.bottomFadeHeight = bottomFadeHeight
    }

    public static func gradientStops(
        height: CGFloat,
        state: VerticalScrollEdgeFadeState,
        topFadeHeight: CGFloat,
        bottomFadeHeight: CGFloat
    ) -> [Gradient.Stop] {
        guard height > 1, state.canScrollUp || state.canScrollDown else {
            return [
                .init(color: .black, location: 0.0),
                .init(color: .black, location: 1.0),
            ]
        }

        let effectiveTop = state.canScrollUp ? min(topFadeHeight, height * 0.35) : 0
        let effectiveBottom = state.canScrollDown ? min(bottomFadeHeight, height * 0.35) : 0
        let topEnd = max(0.0, min(0.5, effectiveTop / height))

        var stops: [Gradient.Stop]
        if effectiveTop > 0 {
            let ramp: [(CGFloat, Color)] = [
                (0.00, .clear),
                (0.12, .black.opacity(0.02)),
                (0.35, .black.opacity(0.14)),
                (0.65, .black.opacity(0.50)),
                (1.00, .black),
            ]
            stops = ramp.map { t, color in
                .init(color: color, location: topEnd * t)
            }
        } else {
            stops = [.init(color: .black, location: 0.0)]
        }

        if effectiveBottom > 0 {
            let bottomStart = max(topEnd, min(1.0, 1.0 - effectiveBottom / height))
            let span = 1.0 - bottomStart
            stops.append(contentsOf: [
                .init(color: .black, location: bottomStart),
                .init(color: .black.opacity(0.50), location: bottomStart + span * 0.35),
                .init(color: .black.opacity(0.14), location: bottomStart + span * 0.65),
                .init(color: .black.opacity(0.02), location: bottomStart + span * 0.88),
                .init(color: .clear, location: 1.0),
            ])
        } else {
            stops.append(.init(color: .black, location: 1.0))
        }
        return stops
    }

    public func body(content: Content) -> some View {
        content
            .onScrollGeometryChange(for: VerticalScrollEdgeFadeState.self) { geo in
                VerticalScrollEdgeFadeState.compute(for: geo)
            } action: { _, next in
                edgeState = next
            }
            .mask {
                GeometryReader { proxy in
                    if (edgeState.canScrollUp || edgeState.canScrollDown) && proxy.size.height > 1 {
                        LinearGradient(
                            stops: Self.gradientStops(
                                height: proxy.size.height,
                                state: edgeState,
                                topFadeHeight: topFadeHeight,
                                bottomFadeHeight: bottomFadeHeight
                            ),
                            startPoint: .top,
                            endPoint: .bottom
                        )
                    } else {
                        Color.black
                    }
                }
            }
    }
}

public extension View {
    /// Applies macOS/iOS 26 Liquid Glass surface styling to floating chrome, with accessible fallbacks.
    func merchGlassSurface<S: InsettableShape>(in shape: S, interactive: Bool = false) -> some View {
        modifier(MerchGlassSurfaceModifier(shape: shape, interactive: interactive))
    }

    /// Adds a dynamic right-edge alpha fade mask to horizontal `ScrollView`s when overflowing right.
    func rightScrollEdgeFade(width: CGFloat = 32) -> some View {
        modifier(RightScrollEdgeFadeModifier(fadeWidth: width))
    }

    /// Adds dynamic top/bottom alpha fade masks to vertical `ScrollView`s when overflowing in that direction.
    func verticalScrollEdgeFade(top: CGFloat = 22, bottom: CGFloat = 48) -> some View {
        modifier(VerticalScrollEdgeFadeModifier(topFadeHeight: top, bottomFadeHeight: bottom))
    }

    /// Extends a solid/SwiftUI backdrop cleanly beneath macOS/iOS 26 floating Liquid Glass sidebars.
    @ViewBuilder
    func merchBackgroundExtension() -> some View {
        #if compiler(>=6.2)
        if #available(macOS 26.0, iOS 26.0, *) {
            self.backgroundExtensionEffect()
        } else {
            self
        }
        #else
        self
        #endif
    }
}
