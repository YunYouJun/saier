import AppKit
import SwiftUI

/// Spacing tokens aligned with Apple Pro Apps compact studio density.
enum MacSpacing {
    static let xxs: CGFloat = 4
    static let xs: CGFloat = 6
    static let sm: CGFloat = 8
    static let md: CGFloat = 12
    static let lg: CGFloat = 16
    static let xl: CGFloat = 20
}

/// Corner radius scale for studio controls, cards, and floating bars.
enum MacRadius {
    static let xs: CGFloat = 4
    static let sm: CGFloat = 6
    static let md: CGFloat = 8
    static let lg: CGFloat = 12
    static let panel: CGFloat = 14
}

/// Semantic typography scale using native macOS system fonts and Dynamic Type styles.
enum MacTypography {
    static let panelTitle: Font = .system(.subheadline, weight: .semibold)
    static let sectionHeader: Font = .system(.caption, weight: .semibold)
    static let control: Font = .system(.callout)
    static let controlCompact: Font = .system(.subheadline)
    static let controlStrong: Font = .system(.subheadline, weight: .semibold)
    static let caption: Font = .system(.caption)
    static let captionMedium: Font = .system(.caption, weight: .medium)
    static let micro: Font = .system(.caption2)
    static let monoValue: Font = .system(.caption).monospacedDigit()
    static let monoCode: Font = .system(.caption, design: .monospaced)
}

/// Neutral surface roles obeying Apple HIG Deference (never color-tinting the canvas or inspector).
enum MacSurfaceRole {
    static var railBackground: Color {
        Color(nsColor: .windowBackgroundColor)
    }

    static var tabStripBackground: Color {
        Color(nsColor: .underPageBackgroundColor).opacity(0.65)
    }

    static var statusBarBackground: Color {
        Color(nsColor: .windowBackgroundColor)
    }

    static var cardWellBackground: Color {
        Color(nsColor: .underPageBackgroundColor)
    }

    static var controlWellBackground: Color {
        Color(nsColor: .controlBackgroundColor)
    }

    static var textWellBackground: Color {
        Color(nsColor: .textBackgroundColor)
    }

    static func hairlineOpacity(contrast: ColorSchemeContrast) -> Double {
        contrast == .increased ? 0.34 : 0.12
    }

    static var recordingIndicator: Color {
        Color(nsColor: .systemRed)
    }

    static var statusPositive: Color {
        Color(nsColor: .systemGreen)
    }

    static var statusWarning: Color {
        Color(nsColor: .systemOrange)
    }

    static var statusDanger: Color {
        Color(nsColor: .systemRed)
    }
}

/// Floating chrome surface modifier:
/// - Honors `Reduce Transparency` by falling back to opaque `windowBackgroundColor`.
/// - Uses macOS 26 Liquid Glass (`.glassEffect`) on floating bars/cards only (never on main canvas or inspector).
/// - Falls back cleanly to `.regularMaterial` on macOS 15.
struct MacFloatingSurfaceModifier<S: InsettableShape>: ViewModifier {
    @Environment(\.accessibilityReduceTransparency) private var reduceTransparency
    @Environment(\.colorSchemeContrast) private var contrast
    let shape: S

    @ViewBuilder
    func body(content: Content) -> some View {
        if reduceTransparency {
            content
                .background(Color(nsColor: .windowBackgroundColor), in: shape)
                .overlay(
                    shape.strokeBorder(
                        .primary.opacity(MacSurfaceRole.hairlineOpacity(contrast: contrast)),
                        lineWidth: contrast == .increased ? 1.0 : 0.6
                    )
                )
                .shadow(color: .black.opacity(0.18), radius: 12, y: 4)
        } else {
            #if compiler(>=6.2)
            if #available(macOS 26.0, *) {
                content
                    .glassEffect(.regular, in: shape)
                    .overlay(
                        shape.strokeBorder(
                            .primary.opacity(contrast == .increased ? 0.32 : 0.08),
                            lineWidth: contrast == .increased ? 1.0 : 0.5
                        )
                    )
                    .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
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
                    .primary.opacity(MacSurfaceRole.hairlineOpacity(contrast: contrast)),
                    lineWidth: contrast == .increased ? 1.0 : 0.5
                )
            )
            .shadow(color: .black.opacity(0.18), radius: 12, y: 4)
    }
}

extension View {
    func macFloatingSurface<S: InsettableShape>(in shape: S) -> some View {
        modifier(MacFloatingSurfaceModifier(shape: shape))
    }

    /// Applies subtle UI transitions only when `Reduce Motion` is disabled.
    func macMotionAnimation<V: Equatable>(_ value: V, reduceMotion: Bool) -> some View {
        animation(reduceMotion ? nil : .easeOut(duration: 0.14), value: value)
    }
}

/// Cached 2x Retina checkerboard tile images for GPU-friendly tiled rendering (zero per-frame Canvas Path loops).
@MainActor
enum CheckerboardPatternCache {
    private struct Key: Hashable {
        let cellPx: Int
        let isDark: Bool
    }

    private static var cgCache: [Key: CGImage] = [:]
    private static var nsColorCache: [Key: NSColor] = [:]

    static func cgImage(cellSize: CGFloat, isDark: Bool) -> CGImage? {
        let clamped = max(2, Int((cellSize * 2.0).rounded()))
        let key = Key(cellPx: clamped, isDark: isDark)
        if let existing = cgCache[key] {
            return existing
        }
        let side = clamped * 2
        let bytesPerRow = side * 4
        var pixels = [UInt8](repeating: 0, count: side * bytesPerRow)

        // Subtle neutral studio checkerboard tuned for light & dark appearances.
        let lightRGBA: (UInt8, UInt8, UInt8, UInt8) = isDark
            ? (46, 47, 50, 255)
            : (247, 248, 250, 255)
        let darkRGBA: (UInt8, UInt8, UInt8, UInt8) = isDark
            ? (35, 36, 39, 255)
            : (228, 230, 234, 255)

        for y in 0..<side {
            let rowOdd = (y / clamped) & 1
            let rowOffset = y * bytesPerRow
            for x in 0..<side {
                let colOdd = (x / clamped) & 1
                let c = (rowOdd ^ colOdd) == 0 ? lightRGBA : darkRGBA
                let idx = rowOffset + x * 4
                pixels[idx] = c.0
                pixels[idx + 1] = c.1
                pixels[idx + 2] = c.2
                pixels[idx + 3] = c.3
            }
        }

        let data = Data(pixels)
        guard let provider = CGDataProvider(data: data as CFData) else { return nil }
        let bitmapInfo = CGBitmapInfo(rawValue: CGImageAlphaInfo.premultipliedLast.rawValue)
        guard let image = CGImage(
            width: side,
            height: side,
            bitsPerComponent: 8,
            bitsPerPixel: 32,
            bytesPerRow: bytesPerRow,
            space: CGColorSpaceCreateDeviceRGB(),
            bitmapInfo: bitmapInfo,
            provider: provider,
            decode: nil,
            shouldInterpolate: false,
            intent: .defaultIntent
        ) else {
            return nil
        }
        cgCache[key] = image
        return image
    }

    static func nsColor(cellSize: CGFloat, isDark: Bool) -> NSColor {
        let clamped = max(2, Int((cellSize * 2.0).rounded()))
        let key = Key(cellPx: clamped, isDark: isDark)
        if let existing = nsColorCache[key] {
            return existing
        }
        guard let cg = cgImage(cellSize: cellSize, isDark: isDark) else {
            return .textBackgroundColor
        }
        let ptSide = CGFloat(clamped)
        let nsImage = NSImage(cgImage: cg, size: NSSize(width: ptSide, height: ptSide))
        let color = NSColor(patternImage: nsImage)
        nsColorCache[key] = color
        return color
    }
}

/// Subtle transparency checkerboard pattern for layer thumbnails and transparent erase indicators.
struct CheckerboardBackground: View {
    @Environment(\.colorScheme) private var colorScheme
    var cellSize: CGFloat = 5

    var body: some View {
        if let tile = CheckerboardPatternCache.cgImage(cellSize: cellSize, isDark: colorScheme == .dark) {
            Image(decorative: tile, scale: 2.0)
                .resizable(resizingMode: .tile)
                .allowsHitTesting(false)
        } else {
            MacSurfaceRole.textWellBackground
                .allowsHitTesting(false)
        }
    }
}
