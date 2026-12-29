import CoreGraphics
import CoreText
import CSaierMerchFFI
import Foundation
import ImageIO
import Observation
import SwiftUI

#if os(macOS)
import AppKit
#else
import UIKit
#endif

/// Isolated observable scalar so the tiny motion scrubber updates without invalidating the whole workspace.
@MainActor
@Observable
public final class MerchLiveMotionProgress {
    public var amount: Double = 0.0
    public init() {}
}

/// Main-actor bridge owning a single `SaierMerchHandle*` backed by `saier-merch-core` & `saier-merch-render`.
@MainActor
@Observable
public final class MerchEngineBridge {
    private nonisolated let handleBits: UInt
    private var handle: OpaquePointer? { OpaquePointer(bitPattern: handleBits) }
    private let encoder = JSONEncoder()
    private let decoder = JSONDecoder()

    private struct DecodedSample {
        let name: String
        let width: UInt32
        let height: UInt32
        let rgba: [UInt8]
    }

    private enum SampleKind {
        case avatar
        case chibi
        case portrait
    }

    private var demoSamples: [SampleKind: DecodedSample] = [:]
    public private(set) var isDemoMode: Bool = false

    /// Single source of truth lives in `preferences` (persisted, injectable for tests).
    public var appearanceMode: MerchAppearanceMode { preferences.appearanceMode }
    @ObservationIgnored private var lastKnownSystemTheme: MerchTheme?
    #if os(macOS)
    @ObservationIgnored nonisolated(unsafe) private var appearanceObserver: NSKeyValueObservation?
    #endif

    public private(set) var templates: [MerchTemplatePreset] = []
    public private(set) var state: MerchStateSnapshot {
        didSet {
            syncLiveShadowsFromState()
        }
    }
    public var lastError: String?

    // Hot-path shadow scalars mutated at 120Hz+ during drag/inertia without invalidating SwiftUI.
    @ObservationIgnored public private(set) var liveCameraYaw: Float = -0.45
    @ObservationIgnored public private(set) var liveCameraPitch: Float = 0.18
    @ObservationIgnored public private(set) var liveZoom: Float = 1.0
    @ObservationIgnored public private(set) var liveStylingYaw: Double = -12.0
    @ObservationIgnored public private(set) var liveCompareTiltDeg: Double = 60.0
    @ObservationIgnored public private(set) var liveMotionAmount: Double = 0.0
    @ObservationIgnored private var liveMotionVelocity: Double = 0.0
    @ObservationIgnored public private(set) var liveMotionAngle: Double = 0.72
    @ObservationIgnored public private(set) var liveMotionSide: Double = 1.0
    @ObservationIgnored public private(set) var liveTurntablePlaying: Bool = false
    @ObservationIgnored private var hasPendingLiveSync = false
    public let liveMotionProgress = MerchLiveMotionProgress()

    // Smooth camera preset transition state (0 SwiftUI invalidations per frame).
    @ObservationIgnored private var camTransActive = false
    @ObservationIgnored private var camTransStartYaw: Float = 0
    @ObservationIgnored private var camTransStartPitch: Float = 0
    @ObservationIgnored private var camTransStartZoom: Float = 1
    @ObservationIgnored private var camTransTargetYaw: Float = 0
    @ObservationIgnored private var camTransTargetPitch: Float = 0
    @ObservationIgnored private var camTransTargetZoom: Float = 1
    @ObservationIgnored private var camTransElapsed: Double = 0
    @ObservationIgnored private var camTransDuration: Double = 0.38

    public var hasActiveCameraTransition: Bool { camTransActive }

    private func syncLiveShadowsFromState() {
        liveCameraYaw = state.cameraYaw
        liveCameraPitch = state.cameraPitch
        liveZoom = state.zoom
        liveStylingYaw = state.styling.yaw
        liveCompareTiltDeg = Double(state.compareTiltDeg ?? 60)
        liveMotionAmount = state.motionPose.amount
        liveMotionVelocity = state.motionPose.velocity
        liveMotionAngle = state.motionPose.angle
        liveMotionSide = state.motionPose.side
        if abs(liveMotionProgress.amount - state.motionPose.amount) > 1e-6 {
            liveMotionProgress.amount = state.motionPose.amount
        }
        liveTurntablePlaying = state.turntablePlaying
        hasPendingLiveSync = false
    }
    public let preferences: MerchPreferencesStore
    public let haptics = HapticsEngine()
    public let sound = SoundEngine()

    public func setSoundFeedbackEnabled(_ enabled: Bool) {
        sound.isEnabled = enabled
        preferences.soundFeedbackEnabled = enabled
    }

    public func setHapticsFeedbackEnabled(_ enabled: Bool) {
        haptics.isEnabled = enabled
        preferences.hapticsFeedbackEnabled = enabled
    }

    public var feedbackEnabled: Bool {
        get { sound.isEnabled || haptics.isEnabled }
        set {
            setSoundFeedbackEnabled(newValue)
            setHapticsFeedbackEnabled(newValue)
        }
    }

    /// Restores all global preferences (appearance, feedback, guides, export/import defaults)
    /// and re-applies their live side effects to the sound/haptics engines and app appearance.
    public func resetPreferencesToDefaults() {
        preferences.resetAllToDefaults()
        sound.isEnabled = preferences.soundFeedbackEnabled
        haptics.isEnabled = preferences.hapticsFeedbackEnabled
        applyCurrentAppearance()
    }

    public var needsRedraw: (() -> Void)?
    public var onOpenAIAssistant: (() -> Void)?
    /// Workspace-provided export router (runs the preflight gate + save panel / share sheet).
    public var onRequestExport: ((String) -> Void)?
    public var onToggleInspector: (() -> Void)?
    public var onToggleSidebar: (() -> Void)?
    public var onOpenPreflight: (() -> Void)?
    public var onOpenHelpGuide: (() -> Void)?
    public var onStageInteraction: (() -> Void)?

    public func notifyStageInteraction() {
        onStageInteraction?()
    }

    public func openAIAssistant() {
        onOpenAIAssistant?()
    }

    /// Routes an export request (e.g. menu `⌘E`) through the workspace so user preferences such as
    /// `preflightGateOnPrintExport` apply. Returns `false` when no workspace handler is attached.
    @discardableResult
    public func requestExport(kind: String) -> Bool {
        guard let onRequestExport else { return false }
        onRequestExport(kind)
        return true
    }

    public func toggleInspector() {
        onToggleInspector?()
    }

    public func toggleSidebar() {
        onToggleSidebar?()
    }

    public func openPreflight() {
        onOpenPreflight?()
    }

    public func openHelpGuide() {
        onOpenHelpGuide?()
    }

    public func rawStateJSON() -> String? {
        guard let handle, let ptr = merch_copy_state_json(handle) else { return nil }
        defer { merch_free_string(ptr) }
        return String(cString: ptr)
    }

    public init(preferences: MerchPreferencesStore = MerchPreferencesStore()) {
        self.preferences = preferences
        let raw = merch_engine_create()
        self.handleBits = raw.map { UInt(bitPattern: $0) } ?? 0
        self.sound.isEnabled = preferences.soundFeedbackEnabled
        self.haptics.isEnabled = preferences.hapticsFeedbackEnabled

        if let tplPtr = merch_copy_templates_json() {
            defer { merch_free_string(tplPtr) }
            if let data = String(cString: tplPtr).data(using: .utf8),
               let parsed = try? decoder.decode([MerchTemplatePreset].self, from: data) {
                self.templates = parsed
            }
        }

        self.state = MerchEngineBridge.readState(handle: OpaquePointer(bitPattern: handleBits), decoder: decoder)
            ?? MerchEngineBridge.fallbackState()
        syncLiveShadowsFromState()

        applyCurrentAppearance()

        loadBundledDemoSamples()
        if !demoSamples.isEmpty {
            isDemoMode = true
            applyDemoArtwork(for: state.spec)
            var p = state.poster
            p.title = "小云的晴天"
            p.author = ""
            setPoster(p)
        } else {
            uploadFallbackGradientArtwork()
        }
    }

    deinit {
        #if os(macOS)
        appearanceObserver?.invalidate()
        appearanceObserver = nil
        #endif
        if let raw = OpaquePointer(bitPattern: handleBits) {
            merch_detach_surface(raw)
            merch_engine_destroy(raw)
        }
    }

    private static func readState(handle: OpaquePointer?, decoder: JSONDecoder) -> MerchStateSnapshot? {
        guard let handle, let ptr = merch_copy_state_json(handle) else { return nil }
        defer { merch_free_string(ptr) }
        guard let data = String(cString: ptr).data(using: .utf8) else { return nil }
        return try? decoder.decode(MerchStateSnapshot.self, from: data)
    }

    private static func fallbackState() -> MerchStateSnapshot {
        MerchStateSnapshot(
            stateRevision: 0,
            spec: MerchTemplateSpec(
                schema: "saier.print-template.v1",
                id: "badge_58_circle",
                name_zh: "58mm 圆形吧唧",
                name_en: "58mm Round Badge",
                category: .badge,
                shape: "circle",
                trim_width_mm: 58,
                trim_height_mm: 58,
                bleed_mm: 6,
                safe_margin_mm: 5,
                corner_radius_mm: 0,
                dpi: 350,
                transparent_background: false,
                recommended_soft_proof: "japan_color_2001_coated",
                visible: true,
                show_trim_mask: true,
                mask_opacity: 0.42
            ),
            pixelSize: [965, 965],
            transform: MerchArtworkTransform(offsetX: 0, offsetY: 0, scale: 1, rotation: 0),
            hiddenGuides: [],
            dieCutEnabled: true,
            bleedFill: "none",
            canUndo: false,
            canRedo: false,
            hasArtwork: false,
            artworkName: "",
            artworkSize: [0, 0],
            artworkHasTransparency: false,
            hasFoilMask: false,
            hasTextOverlay: false,
            thicknessMm: 3,
            exampleThickness: true,
            viewMode: .flat,
            theme: .light,
            styling: MerchStyling(finish: .gloss, foil: .none, shadow: true, ring: true, yaw: -12, gloss: 68),
            poster: MerchPosterSettings(scene: .card, palette: .sakura, shape: .portrait, title: "", author: ""),
            motion: MerchMotionPrefs(action: .peel, cutout: true, videoShape: .portrait),
            motionPlaying: false,
            motionPose: MerchMotionPose(amount: 0, velocity: 0, angle: 0.72, side: 1, time: 0),
            turntable: MerchTurntablePrefs(preset: .turntable, speed: .medium, videoShape: .portrait),
            turntablePlaying: false,
            turntablePhase: 0,
            compareRef: .coin2019,
            compareAngle: .tilted,
            compareTiltDeg: 60,
            softProof: false,
            cameraYaw: -0.45,
            cameraPitch: 0.18,
            zoom: 1,
            preflight: nil
        )
    }

    // MARK: - Demo Art (matching apps/merch/src/workshop.ts)

    private static func findResourceURL(name: String, ext: String) -> URL? {
        #if SWIFT_PACKAGE
        if let url = Bundle.module.url(forResource: name, withExtension: ext, subdirectory: "DemoArt") {
            return url
        }
        if let url = Bundle.module.url(forResource: name, withExtension: ext) {
            return url
        }
        #endif
        if let url = Bundle.main.url(forResource: name, withExtension: ext, subdirectory: "DemoArt") {
            return url
        }
        return Bundle.main.url(forResource: name, withExtension: ext)
    }

    private func loadBundledDemoSamples() {
        let specs: [(SampleKind, String, String, String)] = [
            (.avatar, "yun-good-with-bg", "jpg", "云游君头像.jpg"),
            (.chibi, "yun-good-alpha-compressed", "png", "小云点赞.png"),
            (.portrait, "yun-alpha-compressed", "webp", "小云立绘.webp"),
        ]
        for (kind, base, ext, displayName) in specs {
            guard let url = Self.findResourceURL(name: base, ext: ext),
                  let data = try? Data(contentsOf: url),
                  let decoded = decodeImageDataToStraightRGBA(data)
            else { continue }
            demoSamples[kind] = DecodedSample(
                name: displayName,
                width: decoded.width,
                height: decoded.height,
                rgba: decoded.bytes
            )
        }
    }

    private func sampleKind(for spec: MerchTemplateSpec) -> SampleKind {
        if spec.standee_slot_mm != nil || spec.spine_width_mm != nil || spec.id == "paper_laser_ticket" {
            return .portrait
        }
        return (spec.category == .acrylic || spec.isDieCutSticker) ? .chibi : .avatar
    }

    private func demoInitialTransform(for spec: MerchTemplateSpec, kind: SampleKind) -> MerchArtworkTransform {
        if kind == .avatar && spec.category == .badge && spec.shape != "circle" {
            return MerchArtworkTransform(offsetX: 0, offsetY: spec.shape == "heart" ? -0.11 : -0.16, scale: 1, rotation: 0)
        }
        if kind == .portrait && spec.id == "paper_laser_ticket" {
            return MerchArtworkTransform(offsetX: -0.01, offsetY: 0, scale: 0.78, rotation: 0)
        }
        if kind == .portrait && spec.spine_width_mm != nil {
            return MerchArtworkTransform(offsetX: 0.25, offsetY: 0, scale: 0.9, rotation: 0)
        }
        if kind == .portrait && spec.standee_slot_mm != nil {
            return MerchArtworkTransform(offsetX: 0, offsetY: -0.015, scale: 0.9, rotation: 0)
        }
        if spec.category == .acrylic || spec.isDieCutSticker {
            return MerchArtworkTransform(offsetX: 0, offsetY: spec.standee_slot_mm != nil ? 0.12 : 0, scale: 0.82, rotation: 0)
        }
        return MerchArtworkTransform(offsetX: 0, offsetY: 0, scale: 1, rotation: 0)
    }

    private func applyDemoArtwork(for spec: MerchTemplateSpec) {
        let preferred = sampleKind(for: spec)
        let sample = demoSamples[preferred]
            ?? demoSamples[.avatar]
            ?? demoSamples[.chibi]
            ?? demoSamples[.portrait]
        guard let sample else { return }
        _ = setArtworkRGBAInternal(sample.rgba, width: sample.width, height: sample.height, name: sample.name, markUserImport: false)
        let t = demoInitialTransform(for: spec, kind: preferred)
        dispatch([
            "cmd": "set_transform",
            "transform": [
                "offsetX": t.offsetX,
                "offsetY": t.offsetY,
                "scale": t.scale,
                "rotation": t.rotation,
            ],
            "live": false,
        ])
    }

    private func uploadFallbackGradientArtwork() {
        let w = 256
        let h = 256
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        for y in 0..<h {
            for x in 0..<w {
                let fx = Double(x) / Double(w - 1)
                let fy = Double(y) / Double(h - 1)
                var r = 0.56 * (1 - fy) + 0.96 * fy
                var g = 0.78 * (1 - fy) + 0.78 * fy
                var b = 0.96 * (1 - fy) + 0.86 * fy
                let dx = fx - 0.5
                let dy = fy - 0.48
                if sqrt(dx * dx + dy * dy) < 0.24 {
                    r = r * 0.35 + 0.65
                    g = g * 0.35 + 0.98 * 0.65
                    b = b * 0.35 + 0.99 * 0.65
                }
                let off = (y * w + x) * 4
                rgba[off] = UInt8((min(1, max(0, r)) * 255).rounded())
                rgba[off + 1] = UInt8((min(1, max(0, g)) * 255).rounded())
                rgba[off + 2] = UInt8((min(1, max(0, b)) * 255).rounded())
                rgba[off + 3] = 255
            }
        }
        _ = setArtworkRGBAInternal(rgba, width: UInt32(w), height: UInt32(h), name: "saier-demo.png", markUserImport: false)
    }

    // MARK: - Surface Attachment

    public func attachMetalLayer(_ layerPtr: UnsafeMutableRawPointer, pixelWidth: UInt32, pixelHeight: UInt32) -> Bool {
        guard let handle else { return false }
        let ok = merch_attach_metal_layer(handle, layerPtr, pixelWidth, pixelHeight)
        if ok {
            uploadPosterTextOverlay()
            _ = renderFrame()
        }
        return ok
    }

    public func detachSurface() {
        guard let handle else { return }
        merch_detach_surface(handle)
    }

    public func resizeViewport(pixelWidth: UInt32, pixelHeight: UInt32) {
        guard let handle else { return }
        merch_resize_viewport(handle, pixelWidth, pixelHeight)
    }

    @discardableResult
    public func renderFrame() -> Bool {
        guard let handle else { return false }
        return merch_render_frame(handle)
    }

    public var presentedFrames: UInt64 {
        guard let handle else { return 0 }
        return merch_get_presented_frames(handle)
    }

    // MARK: - Commands

    @discardableResult
    public func dispatch(_ payload: [String: Any]) -> Bool {
        guard let handle,
              let jsonData = try? JSONSerialization.data(withJSONObject: payload),
              let jsonStr = String(data: jsonData, encoding: .utf8)
        else {
            lastError = "无法序列化引擎指令。"
            return false
        }

        let resPtr = jsonStr.withCString { merch_dispatch_command_json(handle, $0) }
        guard let resPtr else {
            lastError = "引擎指令执行失败。"
            return false
        }
        defer { merch_free_string(resPtr) }

        let resStr = String(cString: resPtr)
        guard let resData = resStr.data(using: .utf8) else { return false }
        if let decoded = try? decoder.decode(MerchStateSnapshot.self, from: resData) {
            self.state = decoded
            self.lastError = nil
            needsRedraw?()
            return true
        }
        if let errObj = try? JSONSerialization.jsonObject(with: resData) as? [String: Any],
           let errMsg = errObj["error"] as? String {
            self.lastError = errMsg
        }
        return false
    }

    public func selectTemplate(id: String) {
        let revBefore = state.stateRevision
        guard dispatch(["cmd": "select_template", "id": id]) else { return }
        if isDemoMode && state.stateRevision != revBefore {
            applyDemoArtwork(for: state.spec)
        }
    }

    public func updateSpec(_ patch: [String: Any]) {
        dispatch(["cmd": "update_spec", "patch": patch])
    }

    public func resetSpec() {
        dispatch(["cmd": "reset_spec"])
    }

    public func setTransform(_ transform: MerchArtworkTransform, live: Bool = false) {
        dispatch([
            "cmd": "set_transform",
            "transform": [
                "offsetX": transform.offsetX,
                "offsetY": transform.offsetY,
                "scale": transform.scale,
                "rotation": transform.rotation,
            ],
            "live": live,
        ])
    }

    public func fitArtwork(mode: String) {
        if mode == "reset" && isDemoMode {
            applyDemoArtwork(for: state.spec)
            return
        }
        dispatch(["cmd": "fit_artwork", "mode": mode])
    }

    public func toggleGuide(_ role: String) {
        dispatch(["cmd": "toggle_guide", "role": role])
    }

    public func setDieCut(enabled: Bool) {
        dispatch(["cmd": "set_die_cut", "enabled": enabled])
    }

    public func setBleedFill(_ mode: String) {
        dispatch(["cmd": "set_bleed_fill", "mode": mode])
    }

    public func undo() {
        dispatch(["cmd": "undo"])
    }

    public func redo() {
        dispatch(["cmd": "redo"])
    }

    public func setViewMode(_ mode: MerchViewMode) {
        dispatch(["cmd": "set_view_mode", "mode": mode.rawValue])
        if mode == .booth {
            uploadPosterTextOverlay()
        }
    }

    public var preferredColorScheme: ColorScheme? {
        switch appearanceMode {
        case .system: nil
        case .light: .light
        case .dark: .dark
        }
    }

    public static func resolvedTheme(for mode: MerchAppearanceMode, systemTheme: MerchTheme) -> MerchTheme {
        switch mode {
        case .system: systemTheme
        case .light: .light
        case .dark: .dark
        }
    }

    #if os(macOS)
    public static func resolvedNSAppearance(for mode: MerchAppearanceMode) -> NSAppearance? {
        switch mode {
        case .system: nil
        case .light: NSAppearance(named: .aqua)
        case .dark: NSAppearance(named: .darkAqua)
        }
    }

    public static func systemThemeFromEffectiveAppearance() -> MerchTheme {
        guard let app = NSApp else { return .light }
        return app.effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? .dark : .light
    }
    #endif

    /// Sets and persists the app-wide appearance mode (Settings → 通用 → 外观).
    public func setAppearanceMode(_ mode: MerchAppearanceMode) {
        if preferences.appearanceMode != mode {
            preferences.appearanceMode = mode
        }
        applyCurrentAppearance()
    }

    public func syncSystemColorScheme(_ colorScheme: ColorScheme) {
        lastKnownSystemTheme = (colorScheme == .dark ? .dark : .light)
        if appearanceMode == .system {
            applyResolvedTheme(Self.resolvedTheme(for: .system, systemTheme: lastKnownSystemTheme ?? state.theme))
        }
    }

    public func startAppearanceObservation() {
        applyCurrentAppearance()
        #if os(macOS)
        if NSApp != nil && appearanceObserver == nil {
            appearanceObserver = NSApplication.shared.observe(\.effectiveAppearance, options: [.new]) { [weak self] _, _ in
                Task { @MainActor [weak self] in
                    guard let self, self.appearanceMode == .system else { return }
                    self.applyResolvedTheme(Self.systemThemeFromEffectiveAppearance())
                }
            }
        }
        #endif
    }

    private func applyCurrentAppearance() {
        #if os(macOS)
        if let app = NSApp {
            let target = Self.resolvedNSAppearance(for: appearanceMode)
            if app.appearance?.name != target?.name {
                app.appearance = target
            }
            for window in app.windows where window.appearance != nil {
                window.appearance = nil
            }
        }
        let systemTheme = NSApp != nil ? Self.systemThemeFromEffectiveAppearance() : (lastKnownSystemTheme ?? state.theme)
        #else
        let systemTheme = lastKnownSystemTheme ?? state.theme
        #endif
        applyResolvedTheme(Self.resolvedTheme(for: appearanceMode, systemTheme: systemTheme))
    }

    private func applyResolvedTheme(_ theme: MerchTheme) {
        if state.theme != theme {
            dispatch(["cmd": "set_theme", "theme": theme.rawValue])
        }
    }

    /// Pins the appearance to an explicit light/dark theme (AI command / legacy callers).
    /// Persists like the Settings picker so the choice survives relaunch.
    public func setTheme(_ theme: MerchTheme) {
        setAppearanceMode(theme == .dark ? .dark : .light)
    }

    public func setThickness(mm: Double) {
        dispatch(["cmd": "set_thickness", "mm": mm])
    }

    public func resetThickness() {
        dispatch(["cmd": "reset_thickness"])
    }

    public func setSoftProof(enabled: Bool) {
        dispatch(["cmd": "set_soft_proof", "enabled": enabled])
    }

    public func setStyling(_ styling: MerchStyling) {
        if let data = try? encoder.encode(styling),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_styling", "styling": obj])
        }
    }

    public func resetStyling() {
        dispatch(["cmd": "reset_styling"])
    }

    public func setPoster(_ poster: MerchPosterSettings) {
        if let data = try? encoder.encode(poster),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_poster", "poster": obj])
            uploadPosterTextOverlay()
        }
    }

    public func setMotion(_ motion: MerchMotionPrefs) {
        if let data = try? encoder.encode(motion),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_motion", "motion": obj])
        }
    }

    public func setMotionPlaying(_ playing: Bool) {
        dispatch(["cmd": "set_motion_playing", "playing": playing])
    }

    public func resetMotion() {
        dispatch(["cmd": "reset_motion"])
    }

    public func setTurntable(_ prefs: MerchTurntablePrefs, autoplay: Bool = false) {
        if autoplay {
            cancelCameraTransition()
        }
        if let data = try? encoder.encode(prefs),
           let obj = try? JSONSerialization.jsonObject(with: data) {
            dispatch(["cmd": "set_turntable", "turntable": obj, "autoplay": autoplay])
        }
    }

    public func setTurntablePlaying(_ playing: Bool) {
        if playing {
            cancelCameraTransition()
        }
        liveTurntablePlaying = playing
        dispatch(["cmd": "set_turntable_playing", "playing": playing])
    }

    public func tickTurntable(dtSecs: Double) {
        guard let handle else { return }
        let pose = merch_turntable_tick(handle, dtSecs)
        liveCameraYaw = pose.yaw_rad
        liveCameraPitch = pose.pitch_rad
        liveZoom = pose.zoom
        liveTurntablePlaying = pose.playing
        hasPendingLiveSync = true
        needsRedraw?()
    }

    public func animateCameraTo(yawRad: Float, pitchRad: Float, zoom: Float = 1.0, animated: Bool = true, duration: Double = 0.38) {
        if liveTurntablePlaying {
            setTurntablePlaying(false)
        }
        if !animated || duration <= 0.001 {
            cancelCameraTransition()
            setCamera(yawRad: yawRad, pitchRad: pitchRad, zoom: zoom, live: false)
            return
        }
        camTransStartYaw = liveCameraYaw
        camTransStartPitch = liveCameraPitch
        camTransStartZoom = liveZoom
        camTransTargetYaw = yawRad
        camTransTargetPitch = min(1.4, max(-1.4, pitchRad))
        camTransTargetZoom = min(4.0, max(0.25, zoom))
        camTransElapsed = 0
        camTransDuration = duration
        camTransActive = true
        needsRedraw?()
    }

    public func cancelCameraTransition() {
        camTransActive = false
    }

    public func stepCameraTransition(dtSecs: Double) {
        guard camTransActive else { return }
        camTransElapsed += max(0, dtSecs)
        let rawT = min(1.0, camTransElapsed / max(0.001, camTransDuration))
        let eased = Float(1.0 - pow(1.0 - rawT, 3.0))
        let deltaYaw = atan2(sin(camTransTargetYaw - camTransStartYaw), cos(camTransTargetYaw - camTransStartYaw))
        let nextYaw = camTransStartYaw + deltaYaw * eased
        let nextPitch = camTransStartPitch + (camTransTargetPitch - camTransStartPitch) * eased
        let nextZoom = camTransStartZoom + (camTransTargetZoom - camTransStartZoom) * eased
        let finished = rawT >= 1.0
        setCamera(yawRad: nextYaw, pitchRad: nextPitch, zoom: nextZoom, live: !finished)
        if finished {
            camTransActive = false
            commitLiveStageInteraction()
        }
    }

    public func setCompare(reference: MerchCompareReference, angle: MerchCompareAngle) {
        dispatch(["cmd": "set_compare", "reference": reference.rawValue, "angle": angle.rawValue])
    }

    public func setCompareTilt(degrees: Double) {
        dispatch(["cmd": "set_compare_tilt", "degrees": max(0, min(90, degrees))])
    }

    // MARK: - Hot-path Gestures & Nudge

    public func panArtwork(dxFrac: Double, dyFrac: Double) {
        guard let handle else { return }
        merch_pan_artwork(handle, dxFrac, dyFrac)
        needsRedraw?()
    }

    public func nudgeArtworkPixels(dxPx: Double, dyPx: Double) {
        let w = max(1.0, Double(state.pixelSize.first ?? 1000))
        let h = max(1.0, Double(state.pixelSize.last ?? 1000))
        panArtwork(dxFrac: dxPx / w, dyFrac: dyPx / h)
        commitGesture()
    }

    public func zoomArtwork(factor: Double) {
        guard let handle else { return }
        merch_zoom_artwork(handle, factor)
        needsRedraw?()
    }

    public func rotateArtwork(deltaDeg: Double) {
        guard let handle else { return }
        merch_rotate_artwork(handle, deltaDeg)
        needsRedraw?()
    }

    public func commitGesture() {
        guard let handle else { return }
        merch_commit_gesture(handle)
        if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
        }
        needsRedraw?()
    }

    public func setCamera(yawRad: Float, pitchRad: Float, zoom: Float, live: Bool = false) {
        guard let handle else { return }
        let tau = Float.pi * 2
        let wrappedYaw = ((yawRad + Float.pi).truncatingRemainder(dividingBy: tau) + tau).truncatingRemainder(dividingBy: tau) - Float.pi
        let clampedPitch = min(1.4, max(-1.4, pitchRad))
        let clampedZoom = min(4.0, max(0.25, zoom))
        liveCameraYaw = wrappedYaw
        liveCameraPitch = clampedPitch
        liveZoom = clampedZoom
        merch_set_camera(handle, wrappedYaw, clampedPitch, clampedZoom)
        if live {
            hasPendingLiveSync = true
        } else {
            state.cameraYaw = wrappedYaw
            state.cameraPitch = clampedPitch
            state.zoom = clampedZoom
        }
        needsRedraw?()
    }

    public func setStylingYawLive(_ yawDeg: Double) {
        guard let handle else { return }
        let clamped = min(45.0, max(-45.0, yawDeg))
        liveStylingYaw = clamped
        hasPendingLiveSync = true
        merch_set_styling_yaw(handle, clamped)
        needsRedraw?()
    }

    public func setCompareTiltLive(_ degrees: Double) {
        guard let handle else { return }
        let clamped = min(90.0, max(0.0, degrees))
        liveCompareTiltDeg = clamped
        hasPendingLiveSync = true
        merch_set_compare_tilt(handle, Float(clamped))
        needsRedraw?()
    }

    /// Flush accumulated live hot-path shadow scalars into `@Observable state` once per gesture end.
    public func commitLiveStageInteraction() {
        guard hasPendingLiveSync else { return }
        let yaw = liveCameraYaw
        let pitch = liveCameraPitch
        let z = liveZoom
        let sYaw = liveStylingYaw
        let tilt = liveCompareTiltDeg
        let mAmt = liveMotionAmount
        let mVel = liveMotionVelocity
        let mAngle = liveMotionAngle
        let mSide = liveMotionSide
        var next = state
        next.cameraYaw = yaw
        next.cameraPitch = pitch
        next.zoom = z
        next.styling.yaw = sYaw
        next.compareTiltDeg = Float(tilt)
        next.compareAngle = tilt < 15.0 ? .front : (tilt > 78.0 ? .side : .tilted)
        next.motionPose.amount = mAmt
        next.motionPose.velocity = mVel
        next.motionPose.angle = mAngle
        next.motionPose.side = mSide
        state = next
    }

    public func scrubMotion(amount: Double, angle: Double = 0.72, side: Double = 1.0, live: Bool = false) {
        guard let handle else { return }
        if angle.isFinite {
            liveMotionAngle = angle
        }
        if side.isFinite && side != 0 {
            liveMotionSide = side > 0 ? 1.0 : -1.0
        }
        let ev = merch_motion_scrub(handle, amount, liveMotionAngle, liveMotionSide)
        handleMotionEvents(ev, live: live)
        needsRedraw?()
    }

    public func setMotionDragging(_ dragging: Bool) {
        guard let handle else { return }
        merch_motion_set_dragging(handle, dragging)
        if dragging {
            hasPendingLiveSync = true
        }
    }

    public var isMotionActive: Bool {
        guard let handle else { return false }
        return merch_motion_is_active(handle)
    }

    public func tickMotion(dtSecs: Double) {
        guard let handle else { return }
        let ev = merch_motion_tick(handle, dtSecs)
        handleMotionEvents(ev, live: true)
        needsRedraw?()
    }

    private func handleMotionEvents(_ ev: SaierMerchFrameEvents, live: Bool) {
        liveMotionAmount = ev.pose_amount
        liveMotionVelocity = ev.pose_velocity
        if !live || abs(ev.pose_amount - liveMotionProgress.amount) >= 0.008 {
            liveMotionProgress.amount = ev.pose_amount
        }
        if live {
            hasPendingLiveSync = true
        } else {
            state.motionPose.amount = ev.pose_amount
            state.motionPose.velocity = ev.pose_velocity
            state.motionPose.angle = liveMotionAngle
            state.motionPose.side = liveMotionSide
        }
        if ev.audio_cue > 0 {
            sound.playCue(ev.audio_cue, amount: ev.pose_amount)
        }
        if ev.star_impact_triggered {
            haptics.playStarImpact()
        } else if state.motion.action != .swing && state.motion.action != .shaker && ev.peel_delta > 0.008 {
            haptics.playProgressTick(delta: ev.peel_delta, action: state.motion.action)
        }
    }

    // MARK: - Image, Foil Mask & CoreText Overlay Uploads

    private func setArtworkRGBAInternal(
        _ bytes: [UInt8],
        width: UInt32,
        height: UInt32,
        name: String,
        markUserImport: Bool
    ) -> Bool {
        guard let handle else { return false }
        let ok = bytes.withUnsafeBufferPointer { buf in
            name.withCString { cName in
                merch_set_artwork_rgba(handle, buf.baseAddress, width, height, cName)
            }
        }
        if ok, let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
            self.lastError = nil
            if markUserImport {
                self.isDemoMode = false
                var p = updated.poster
                p.title = ""
                p.author = ""
                setPoster(p)
                if preferences.defaultImportFitMode == .contain {
                    fitArtwork(mode: "contain")
                }
                if preferences.defaultBleedFillMode != .none,
                   !updated.spec.transparent_background,
                   updated.spec.bleed_mm > 0,
                   !updated.spec.allowsAlphaDieCut {
                    setBleedFill(preferences.defaultBleedFillMode.rawValue)
                }
            }
            needsRedraw?()
        }
        return ok
    }

    public func setArtworkRGBA(_ bytes: [UInt8], width: UInt32, height: UInt32, name: String) -> Bool {
        setArtworkRGBAInternal(bytes, width: width, height: height, name: name, markUserImport: true)
    }

    public func importImageData(_ data: Data, name: String) -> Bool {
        guard let rgba = decodeImageDataToStraightRGBA(data) else {
            lastError = "无法解码所选图片。"
            return false
        }
        return setArtworkRGBA(rgba.bytes, width: rgba.width, height: rgba.height, name: name)
    }

    public func importFoilMaskData(_ data: Data) -> Bool {
        guard let handle, let rgba = decodeImageDataToStraightRGBA(data) else {
            lastError = "无法解码局部烫印图层。"
            return false
        }
        let ok = rgba.bytes.withUnsafeBufferPointer { buf in
            merch_set_foil_mask_rgba(handle, buf.baseAddress, rgba.width, rgba.height)
        }
        if ok, let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
            self.lastError = nil
            needsRedraw?()
        }
        return ok
    }

    public func clearFoilMask() {
        guard let handle else { return }
        merch_clear_foil_mask(handle)
        if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
            needsRedraw?()
        }
    }

    public func importFileURL(_ url: URL) -> Bool {
        let accessed = url.startAccessingSecurityScopedResource()
        defer { if accessed { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else {
            lastError = "无法读取文件：\(url.lastPathComponent)"
            return false
        }
        if url.pathExtension.lowercased() == "saiermerch" {
            return loadProjectData(data)
        }
        return importImageData(data, name: url.lastPathComponent)
    }

    private func decodeImageDataToStraightRGBA(_ data: Data) -> (bytes: [UInt8], width: UInt32, height: UInt32)? {
        guard let src = CGImageSourceCreateWithData(data as CFData, nil),
              let cgImage = CGImageSourceCreateImageAtIndex(src, 0, nil)
        else { return nil }
        return decodeCGImageToStraightRGBA(cgImage)
    }

    private func decodeCGImageToStraightRGBA(_ cgImage: CGImage) -> (bytes: [UInt8], width: UInt32, height: UInt32)? {
        let w = cgImage.width
        let h = cgImage.height
        guard w > 0, h > 0 else { return nil }
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        guard let ctx = CGContext(
            data: &rgba,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else { return nil }
        ctx.draw(cgImage, in: CGRect(x: 0, y: 0, width: w, height: h))
        for i in stride(from: 0, to: rgba.count, by: 4) {
            let a = Int(rgba[i + 3])
            if a > 0 && a < 255 {
                rgba[i] = UInt8(min(255, (Int(rgba[i]) * 255 + a / 2) / a))
                rgba[i + 1] = UInt8(min(255, (Int(rgba[i + 1]) * 255 + a / 2) / a))
                rgba[i + 2] = UInt8(min(255, (Int(rgba[i + 2]) * 255 + a / 2) / a))
            }
        }
        return (rgba, UInt32(w), UInt32(h))
    }

    /// Rasterize booth poster title & signature with native CoreText (full CJK & system font support).
    public func uploadPosterTextOverlay() {
        guard let handle else { return }
        let title = state.poster.title.trimmingCharacters(in: .whitespacesAndNewlines)
        let author = state.poster.author.trimmingCharacters(in: .whitespacesAndNewlines)
        if title.isEmpty && author.isEmpty {
            merch_clear_text_overlay(handle)
            if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
                self.state = updated
            }
            return
        }

        let w = 960
        let h = 240
        var rgba = [UInt8](repeating: 0, count: w * h * 4)
        let colorSpace = CGColorSpaceCreateDeviceRGB()
        let bitmapInfo = CGImageAlphaInfo.premultipliedLast.rawValue | CGBitmapInfo.byteOrder32Big.rawValue
        guard let ctx = CGContext(
            data: &rgba,
            width: w,
            height: h,
            bitsPerComponent: 8,
            bytesPerRow: w * 4,
            space: colorSpace,
            bitmapInfo: bitmapInfo
        ) else { return }

        ctx.clear(CGRect(x: 0, y: 0, width: w, height: h))
        ctx.textMatrix = .identity

        let drawCentered: (String, CGFloat, CGFloat, CGFloat) -> Void = { text, fontSize, yPos, alpha in
            guard !text.isEmpty else { return }
            let font = CTFontCreateWithName("PingFangSC-Semibold" as CFString, fontSize, nil)
            let color = CGColor(colorSpace: colorSpace, components: [0.16, 0.18, 0.22, alpha])!
            let attrs: [NSAttributedString.Key: Any] = [
                NSAttributedString.Key(kCTFontAttributeName as String): font,
                NSAttributedString.Key(kCTForegroundColorAttributeName as String): color,
            ]
            let attrStr = NSAttributedString(string: text, attributes: attrs)
            let line = CTLineCreateWithAttributedString(attrStr)
            let bounds = CTLineGetBoundsWithOptions(line, .useOpticalBounds)
            let xPos = (CGFloat(w) - bounds.width) * 0.5
            ctx.textPosition = CGPoint(x: xPos, y: yPos)
            CTLineDraw(line, ctx)
        }

        drawCentered(title, 56, 122, 0.92)
        drawCentered(author, 30, 62, 0.68)

        // Convert premultiplied CoreGraphics buffer to straight RGBA8 expected by the GPU shader.
        for i in stride(from: 0, to: rgba.count, by: 4) {
            let a = Int(rgba[i + 3])
            if a > 0 && a < 255 {
                rgba[i] = UInt8(min(255, (Int(rgba[i]) * 255 + a / 2) / a))
                rgba[i + 1] = UInt8(min(255, (Int(rgba[i + 1]) * 255 + a / 2) / a))
                rgba[i + 2] = UInt8(min(255, (Int(rgba[i + 2]) * 255 + a / 2) / a))
            }
        }

        _ = rgba.withUnsafeBufferPointer { buf in
            merch_set_text_overlay_rgba(handle, buf.baseAddress, UInt32(w), UInt32(h))
        }
        if let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.state = updated
        }
        needsRedraw?()
    }

    // MARK: - Exports, Audio Synthesis & Project Persistence

    public func exportSheetPNG(kind: String) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = kind.withCString { merch_export_sheet_png(handle, $0, &ptr, &len) }
        guard ok, let ptr else {
            lastError = "PNG 导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func exportStagePNG(mode: String, width: UInt32, height: UInt32) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = mode.withCString { merch_export_stage_png(handle, $0, width, height, &ptr, &len) }
        guard ok, let ptr else {
            lastError = "舞台图片导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func exportGuideSVG() -> String? {
        guard let handle, let ptr = merch_export_guide_svg(handle) else { return nil }
        defer { merch_free_string(ptr) }
        return String(cString: ptr)
    }

    public func exportPrintBundleZIP() -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        guard merch_export_print_bundle_zip(handle, &ptr, &len), let ptr else {
            lastError = "送印打包 ZIP 导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func exportPrintPDF(cmyk: Bool) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        guard merch_export_print_pdf(handle, cmyk, &ptr, &len), let ptr else {
            lastError = "PDF 导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func exportPrintPSD(cmyk: Bool) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        guard merch_export_print_psd(handle, cmyk, &ptr, &len), let ptr else {
            lastError = "PSD 导出失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func deliveryFilename(kind: String) -> String {
        guard let handle, let ptr = kind.withCString({ merch_copy_delivery_filename(handle, $0) }) else {
            return "saier-\(state.spec.id)-\(kind)"
        }
        defer { merch_free_string(ptr) }
        return String(cString: ptr)
    }

    public func synthesizeSoundtrackPCM() -> [Float] {
        guard let handle else { return [] }
        var ptr: UnsafeMutablePointer<Float>?
        var len: Int = 0
        guard merch_synthesize_soundtrack_pcm(handle, &ptr, &len), let ptr, len > 0 else { return [] }
        defer { merch_free_f32(ptr, len) }
        return Array(UnsafeBufferPointer(start: ptr, count: len))
    }

    public func saveProjectData() -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = merch_save_project_bytes(handle, &ptr, &len)
        guard ok, let ptr else {
            lastError = "工程保存失败。"
            return nil
        }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }

    public func loadProjectData(_ data: Data) -> Bool {
        guard let handle else { return false }
        let ok = data.withUnsafeBytes { raw in
            guard let base = raw.bindMemory(to: UInt8.self).baseAddress else { return false }
            return merch_load_project_bytes(handle, base, data.count)
        }
        if ok, let updated = MerchEngineBridge.readState(handle: handle, decoder: decoder) {
            self.isDemoMode = false
            self.state = updated
            uploadPosterTextOverlay()
            needsRedraw?()
        } else {
            lastError = "工程文件损坏或格式不兼容。"
        }
        return ok
    }

    public func renderMotionFrameRGBA(timeSecs: Double, width: UInt32, height: UInt32) -> (Data, SaierMerchFrameEvents)? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        var ev = SaierMerchFrameEvents()
        let ok = merch_render_motion_frame_rgba(handle, timeSecs, width, height, &ptr, &len, &ev)
        guard ok, let ptr else { return nil }
        defer { merch_free_bytes(ptr, len) }
        return (Data(bytes: ptr, count: len), ev)
    }

    public func renderTurntableFrameRGBA(phase: Double, width: UInt32, height: UInt32) -> Data? {
        guard let handle else { return nil }
        var ptr: UnsafeMutablePointer<UInt8>?
        var len: Int = 0
        let ok = merch_render_turntable_frame_rgba(handle, phase, width, height, &ptr, &len)
        guard ok, let ptr else { return nil }
        defer { merch_free_bytes(ptr, len) }
        return Data(bytes: ptr, count: len)
    }
}
