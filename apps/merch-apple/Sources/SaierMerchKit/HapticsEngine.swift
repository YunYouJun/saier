import Foundation

#if os(iOS)
import CoreHaptics
import UIKit
#endif

/// Native tactile feedback driver: uses CoreHaptics on iOS/iPadOS (respecting Reduce Motion)
/// and cleanly no-ops on macOS.
@MainActor
public final class HapticsEngine {
    public var isEnabled: Bool = true

    #if os(iOS)
    private var engine: CHHapticEngine?
    private var lastContinuousTime: TimeInterval = 0
    #endif

    public init() {
        #if os(iOS)
        guard CHHapticEngine.capabilitiesForHardware().supportsHaptics else { return }
        do {
            let eng = try CHHapticEngine()
            eng.playsHapticsOnly = true
            eng.isAutoShutdownEnabled = true
            try eng.start()
            self.engine = eng
        } catch {
            self.engine = nil
        }
        #endif
    }

    /// Crisp metallic impact when the trailing star charm bumps the keychain link.
    public func playStarImpact() {
        #if os(iOS)
        guard isEnabled, !UIAccessibility.isReduceMotionEnabled, let engine else { return }
        let intensity = CHHapticEventParameter(parameterID: .hapticIntensity, value: 0.78)
        let sharpness = CHHapticEventParameter(parameterID: .hapticSharpness, value: 0.92)
        let event = CHHapticEvent(eventType: .hapticTransient, parameters: [intensity, sharpness], relativeTime: 0)
        try? engine.start()
        if let pattern = try? CHHapticPattern(events: [event], parameters: []),
           let player = try? engine.makePlayer(with: pattern) {
            try? player.start(atTime: 0)
        }
        #endif
    }

    /// Subtle textured micro-vibration while peeling a sticker, opening a wrapper, or tearing a ticket.
    public func playProgressTick(delta: Double, action: MerchMotionAction) {
        #if os(iOS)
        guard isEnabled, !UIAccessibility.isReduceMotionEnabled, delta > 0.008, let engine else { return }
        let now = ProcessInfo.processInfo.systemUptime
        guard now - lastContinuousTime > 0.045 else { return }
        lastContinuousTime = now

        let sharpnessVal: Float = switch action {
        case .peel: 0.35
        case .open: 0.65
        case .tear: 0.88
        case .swing: 0.50
        case .shaker: 0.82
        }
        let intensityVal = Float(min(0.65, max(0.18, delta * 9.0)))
        let intensity = CHHapticEventParameter(parameterID: .hapticIntensity, value: intensityVal)
        let sharpness = CHHapticEventParameter(parameterID: .hapticSharpness, value: sharpnessVal)
        let event = CHHapticEvent(eventType: .hapticTransient, parameters: [intensity, sharpness], relativeTime: 0)
        try? engine.start()
        if let pattern = try? CHHapticPattern(events: [event], parameters: []),
           let player = try? engine.makePlayer(with: pattern) {
            try? player.start(atTime: 0)
        }
        #else
        _ = (delta, action)
        #endif
    }
}
