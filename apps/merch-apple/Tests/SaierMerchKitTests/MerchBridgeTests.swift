import AVFoundation
import Foundation
@testable import SaierMerchKit
import SwiftUI
import Testing

@MainActor
@Test func bridgeLoadsDemoArtSwitchesModesExportsAndRoundTripsProject() {
    let bridge = MerchEngineBridge()
    #expect(bridge.templates.count == 28)
    #expect(bridge.templates.first?.id == "badge_58_circle")
    #expect(bridge.state.hasArtwork == true)
    #expect(bridge.isDemoMode == true)
    #expect(bridge.state.poster.title == "小云的晴天")

    // Switch through all 6 stage modes.
    for mode in MerchViewMode.allCases {
        bridge.setViewMode(mode)
        #expect(bridge.state.viewMode == mode)
    }

    // Select acrylic keychain and verify demo image & CoreText overlay.
    bridge.selectTemplate(id: "acrylic_keychain_6cm")
    #expect(bridge.state.spec.id == "acrylic_keychain_6cm")
    #expect(bridge.state.artworkName == "小云点赞.png")
    #expect(bridge.state.hasTextOverlay == true)

    // Foil mask upload & clear round-trip using a valid PNG.
    bridge.updateSpec(["dpi": 72.0])
    let png = bridge.exportSheetPNG(kind: "print")
    #expect(png != nil)
    #expect(png!.prefix(8) == Data([137, 80, 78, 71, 13, 10, 26, 10]))
    #expect(bridge.importFoilMaskData(png!) == true)
    #expect(bridge.state.hasFoilMask == true)
    bridge.clearFoilMask()
    #expect(bridge.state.hasFoilMask == false)

    // Export guide SVG, mockup 3D PNG, and booth poster PNG.
    let svg = bridge.exportGuideSVG()
    #expect(svg?.contains("data-role=\"punch\"") == true)

    let mockupPng = bridge.exportStagePNG(mode: "mockup3d", width: 256, height: 256)
    #expect(mockupPng?.prefix(8) == Data([137, 80, 78, 71, 13, 10, 26, 10]))

    let boothPng = bridge.exportStagePNG(mode: "booth", width: 240, height: 320)
    #expect(boothPng?.prefix(8) == Data([137, 80, 78, 71, 13, 10, 26, 10]))

    // Compare tilt & example thickness reset.
    bridge.setCompareTilt(degrees: 35)
    #expect(Int((bridge.state.compareTiltDeg ?? 0).rounded()) == 35)
    bridge.setThickness(mm: 4.5)
    #expect(bridge.state.exampleThickness == false)
    bridge.resetThickness()
    #expect(bridge.state.exampleThickness == true)

    // 3D camera sync & motion scrub pose sync + live shadow commit.
    bridge.setCamera(yawRad: 0.5, pitchRad: 0.25, zoom: 1.4)
    #expect(abs(bridge.state.cameraYaw - 0.5) < 0.001)
    #expect(abs(bridge.state.zoom - 1.4) < 0.001)
    bridge.setCamera(yawRad: 1.1, pitchRad: -0.2, zoom: 1.6, live: true)
    #expect(abs(bridge.liveCameraYaw - 1.1) < 0.001)
    #expect(abs(bridge.state.cameraYaw - 0.5) < 0.001)
    bridge.setStylingYawLive(22.5)
    bridge.setCompareTiltLive(48.0)
    bridge.commitLiveStageInteraction()
    #expect(abs(bridge.state.cameraYaw - 1.1) < 0.001)
    #expect(abs(bridge.state.styling.yaw - 22.5) < 0.1)
    #expect(abs(Double(bridge.state.compareTiltDeg ?? 0) - 48.0) < 0.1)
    bridge.scrubMotion(amount: 0.65)
    #expect(abs(bridge.state.motionPose.amount - 0.65) < 0.001)
    bridge.scrubMotion(amount: 0.4, angle: 2.35, side: 1.0, live: true)
    #expect(abs(bridge.liveMotionAngle - 2.35) < 0.001)
    #expect(abs(bridge.liveMotionSide - 1.0) < 0.001)
    bridge.commitLiveStageInteraction()
    #expect(abs(bridge.state.motionPose.amount - 0.4) < 0.001)
    #expect(abs(bridge.state.motionPose.angle - 2.35) < 0.001)
    #expect(abs(bridge.state.motionPose.side - 1.0) < 0.001)

    // 3D turntable presets, smooth camera transition, and seamless loop frame check.
    bridge.setViewMode(.mockup3d)
    bridge.setTurntable(MerchTurntablePrefs(preset: .flip, speed: .fast, videoShape: .square), autoplay: true)
    #expect(bridge.state.turntable.preset == .flip)
    #expect(bridge.state.turntable.speed == .fast)
    #expect(bridge.state.turntable.videoShape == .square)
    #expect(bridge.state.turntablePlaying == true)
    let yawBeforeTick = bridge.liveCameraYaw
    bridge.tickTurntable(dtSecs: 0.08)
    #expect(bridge.liveCameraYaw != yawBeforeTick || bridge.liveTurntablePlaying == true)
    bridge.setTurntablePlaying(false)
    #expect(bridge.state.turntablePlaying == false)

    bridge.animateCameraTo(yawRad: 0.0, pitchRad: 0.0, zoom: 1.0, animated: true, duration: 0.2)
    #expect(bridge.hasActiveCameraTransition == true)
    bridge.stepCameraTransition(dtSecs: 0.1)
    #expect(bridge.hasActiveCameraTransition == true)
    bridge.stepCameraTransition(dtSecs: 0.2)
    #expect(bridge.hasActiveCameraTransition == false)
    #expect(abs(bridge.state.cameraYaw) < 0.001)

    let tt0 = bridge.renderTurntableFrameRGBA(phase: 0.0, width: 120, height: 160)
    let tt25 = bridge.renderTurntableFrameRGBA(phase: 0.25, width: 120, height: 160)
    let tt100 = bridge.renderTurntableFrameRGBA(phase: 1.0, width: 120, height: 160)
    #expect(tt0 != nil)
    #expect(tt0 == tt100)
    #expect(tt0 != tt25)

    // Procedural soundtrack synthesis (48 kHz * 6s).
    let pcm = bridge.synthesizeSoundtrackPCM()
    #expect(pcm.count == 48_000 * 6)

    // 5th interactive motion action: 摇摇乐 (shaker) spring physics + bead clink soundtrack.
    #expect(MerchMotionAction.allCases.count == 5)
    #expect(MerchMotionAction.shaker.labelZh == "摇摇乐")
    #expect(MerchMotionAction.shaker.isSpringPhysics == true)
    #expect(MerchMotionAction.swing.isSpringPhysics == true)
    #expect(MerchMotionAction.peel.isSpringPhysics == false)
    bridge.setViewMode(.motion)
    let originalMotionAction = bridge.state.motion.action
    var shakerPrefs = bridge.state.motion
    shakerPrefs.action = .shaker
    bridge.setMotion(shakerPrefs)
    #expect(bridge.state.motion.action == .shaker)
    bridge.setMotionDragging(true)
    bridge.scrubMotion(amount: 0.6, live: true)
    #expect(bridge.isMotionActive == true)
    bridge.tickMotion(dtSecs: 0.05)
    #expect(abs(bridge.liveMotionAmount - 0.6) < 0.001)
    bridge.setMotionDragging(false)
    for _ in 0..<420 {
        bridge.tickMotion(dtSecs: 1.0 / 60.0)
    }
    #expect(bridge.isMotionActive == false)
    bridge.scrubMotion(amount: -0.5)
    #expect(bridge.state.motionPose.amount.isFinite)
    #expect(bridge.state.motionPose.amount >= -1.0 && bridge.state.motionPose.amount <= 1.0)
    bridge.tickMotion(dtSecs: 0.05)
    #expect(bridge.state.motionPose.amount.isFinite)
    #expect(bridge.state.motionPose.velocity.isFinite)
    let shakerPcm = bridge.synthesizeSoundtrackPCM()
    #expect(shakerPcm.count == 48_000 * 6)
    #expect(shakerPcm.contains { abs($0) > 1e-4 })
    let shakerPlan = MerchAIAgent.planLocally(prompt: "切到摇摇乐", state: bridge.state, templates: bridge.templates)
    #expect(shakerPlan.contains(.setMotionAction(.shaker)))
    var restoredPrefs = bridge.state.motion
    restoredPrefs.action = originalMotionAction
    bridge.setMotion(restoredPrefs)
    #expect(bridge.state.motion.action == originalMotionAction)

    // Round-trip .saiermerch project archive.
    let archive = bridge.saveProjectData()
    #expect(archive != nil)

    let bridge2 = MerchEngineBridge()
    #expect(bridge2.loadProjectData(archive!) == true)
    #expect(bridge2.state.spec.id == "acrylic_keychain_6cm")
    #expect(bridge2.state.spec.dpi == 72.0)
    #expect(bridge2.state.poster.title == "小云的晴天")
    #expect(bridge2.state.turntable.preset == .flip)
    #expect(bridge2.state.turntable.speed == .fast)
    #expect(bridge2.state.turntable.videoShape == .square)

    // Verify offscreen Metal frame rendering through the Swift -> Rust FFI bridge.
    let frame = bridge.renderMotionFrameRGBA(timeSecs: 1.5, width: 120, height: 160)
    #expect(frame != nil)
    #expect(frame!.0.count == 120 * 160 * 4)
}

@MainActor
@Test func videoExporterProducesValidMP4WithAudio() async throws {
    let bridge = MerchEngineBridge()
    let tempURL = FileManager.default.temporaryDirectory
        .appendingPathComponent("saier-merch-av-test-\(UUID().uuidString).mp4")
    defer { try? FileManager.default.removeItem(at: tempURL) }

    try await MerchVideoExporter.exportMotionMP4(
        bridge: bridge,
        to: tempURL,
        shape: .square,
        durationSeconds: 0.4,
        fps: 10,
        includeAudio: true
    )

    let attrs = try FileManager.default.attributesOfItem(atPath: tempURL.path)
    let fileSize = (attrs[.size] as? NSNumber)?.intValue ?? 0
    #expect(fileSize > 1024)

    let asset = AVURLAsset(url: tempURL)
    let videoTracks = try await asset.loadTracks(withMediaType: .video)
    let audioTracks = try await asset.loadTracks(withMediaType: .audio)
    #expect(!videoTracks.isEmpty)
    #expect(!audioTracks.isEmpty)
}

@MainActor
@Test func videoExporterProducesValid3DTurntableMP4() async throws {
    let bridge = MerchEngineBridge()
    bridge.setViewMode(.mockup3d)
    bridge.setTurntable(MerchTurntablePrefs(preset: .orbit, speed: .fast, videoShape: .square), autoplay: false)
    let tempURL = FileManager.default.temporaryDirectory
        .appendingPathComponent("saier-merch-3d-test-\(UUID().uuidString).mp4")
    defer { try? FileManager.default.removeItem(at: tempURL) }

    try await MerchVideoExporter.exportTurntableMP4(
        bridge: bridge,
        to: tempURL,
        shape: .square,
        durationSeconds: 0.4,
        fps: 10
    )

    let attrs = try FileManager.default.attributesOfItem(atPath: tempURL.path)
    let fileSize = (attrs[.size] as? NSNumber)?.intValue ?? 0
    #expect(fileSize > 1024)

    let asset = AVURLAsset(url: tempURL)
    let videoTracks = try await asset.loadTracks(withMediaType: .video)
    #expect(!videoTracks.isEmpty)
}

@MainActor
@Test func aiAgentPlansExecutesAndUndoesCompoundPrompt() {
    let bridge = MerchEngineBridge()
    // Demo mode: multi-step template + craft + view mode execution.
    let demoPrompt = "换成15cm立牌，开启镭射烫金，切到3D样机"
    let demoActions = MerchAIAgent.planLocally(prompt: demoPrompt, state: bridge.state, templates: bridge.templates)
    #expect(!demoActions.isEmpty)

    let demoRecord = MerchAIAgent.execute(prompt: demoPrompt, actions: demoActions, on: bridge)
    #expect(demoRecord.steps.count >= 4)
    #expect(demoRecord.undoStepsCount == 0)
    #expect(bridge.state.spec.id == "acrylic_standee_15cm")
    #expect(bridge.state.styling.finish == .holo)
    #expect(bridge.state.styling.foil == .gold)
    #expect(bridge.state.viewMode == .mockup3d)

    // User artwork mode: template switches are fully undoable.
    let solidRGBA = [UInt8](repeating: 220, count: 64 * 64 * 4)
    #expect(bridge.setArtworkRGBA(solidRGBA, width: 64, height: 64, name: "user.png") == true)
    let userPrompt = "换成心形吧唧，磨砂表面"
    let userActions = MerchAIAgent.planLocally(prompt: userPrompt, state: bridge.state, templates: bridge.templates)
    let userRecord = MerchAIAgent.execute(prompt: userPrompt, actions: userActions, on: bridge)
    #expect(bridge.state.spec.id == "badge_57x52_heart")
    #expect(bridge.state.styling.finish == .matte)
    #expect(userRecord.undoStepsCount >= 1)

    MerchAIAgent.undoLast(steps: userRecord.undoStepsCount, on: bridge)
    #expect(bridge.state.spec.id == "acrylic_standee_15cm")
}

@MainActor
@Test func verticalScrollEdgeFadeTracksOverflowAndEdges() {
    // Non-overflowing content: no fades on either edge, solid black mask.
    let fits = VerticalScrollEdgeFadeState.compute(
        contentOffsetY: 0,
        contentHeight: 300,
        containerHeight: 400
    )
    #expect(fits == VerticalScrollEdgeFadeState(canScrollUp: false, canScrollDown: false))
    let fitStops = VerticalScrollEdgeFadeModifier.gradientStops(
        height: 400,
        state: fits,
        topFadeHeight: 16,
        bottomFadeHeight: 28
    )
    #expect(fitStops.count == 2)
    #expect(fitStops[0] == .init(color: .black, location: 0.0))
    #expect(fitStops[1] == .init(color: .black, location: 1.0))

    // Overflowing content at top: only bottom fade is active.
    let atTop = VerticalScrollEdgeFadeState.compute(
        contentOffsetY: 0,
        contentHeight: 1000,
        containerHeight: 400
    )
    #expect(atTop == VerticalScrollEdgeFadeState(canScrollUp: false, canScrollDown: true))
    let topStops = VerticalScrollEdgeFadeModifier.gradientStops(
        height: 400,
        state: atTop,
        topFadeHeight: 16,
        bottomFadeHeight: 28
    )
    #expect(topStops.count == 6)
    #expect(topStops.first == .init(color: .black, location: 0.0))
    #expect(topStops.last == .init(color: .clear, location: 1.0))
    for idx in 1..<topStops.count {
        #expect(topStops[idx].location >= topStops[idx - 1].location)
        #expect(topStops[idx].location >= 0.0 && topStops[idx].location <= 1.0)
    }

    // Overflowing content in middle: both top and bottom fades active, monotonic locations.
    let middle = VerticalScrollEdgeFadeState.compute(
        contentOffsetY: 200,
        contentHeight: 1000,
        containerHeight: 400
    )
    #expect(middle == VerticalScrollEdgeFadeState(canScrollUp: true, canScrollDown: true))
    let midStops = VerticalScrollEdgeFadeModifier.gradientStops(
        height: 400,
        state: middle,
        topFadeHeight: 16,
        bottomFadeHeight: 28
    )
    #expect(midStops.count == 10)
    #expect(midStops.first == .init(color: .clear, location: 0.0))
    #expect(midStops.last == .init(color: .clear, location: 1.0))
    #expect(midStops.contains { $0.color == .black })
    for idx in 1..<midStops.count {
        #expect(midStops[idx].location >= midStops[idx - 1].location)
        #expect(midStops[idx].location >= 0.0 && midStops[idx].location <= 1.0)
    }

    // Overflowing content at bottom (and within 1.0pt tolerance): only top fade active.
    let atBottom = VerticalScrollEdgeFadeState.compute(
        contentOffsetY: 599.2,
        contentHeight: 1000,
        containerHeight: 400
    )
    #expect(atBottom == VerticalScrollEdgeFadeState(canScrollUp: true, canScrollDown: false))
    let bottomStops = VerticalScrollEdgeFadeModifier.gradientStops(
        height: 400,
        state: atBottom,
        topFadeHeight: 16,
        bottomFadeHeight: 28
    )
    #expect(bottomStops.count == 6)
    #expect(bottomStops.first == .init(color: .clear, location: 0.0))
    #expect(bottomStops.last == .init(color: .black, location: 1.0))
    for idx in 1..<bottomStops.count {
        #expect(bottomStops[idx].location >= bottomStops[idx - 1].location)
        #expect(bottomStops[idx].location >= 0.0 && bottomStops[idx].location <= 1.0)
    }

    // Small container height edge case: fade heights capped cleanly without overlap/inversion.
    let compactStops = VerticalScrollEdgeFadeModifier.gradientStops(
        height: 30,
        state: VerticalScrollEdgeFadeState(canScrollUp: true, canScrollDown: true),
        topFadeHeight: 22,
        bottomFadeHeight: 48
    )
    #expect(compactStops.count == 10)
    #expect(compactStops.first == .init(color: .clear, location: 0.0))
    #expect(compactStops.last == .init(color: .clear, location: 1.0))
    for idx in 1..<compactStops.count {
        #expect(compactStops[idx].location >= compactStops[idx - 1].location)
        #expect(compactStops[idx].location >= 0.0 && compactStops[idx].location <= 1.0)
    }

    // Non-zero contentInsets: resting top and resting bottom report no false overflow.
    let insetTop = VerticalScrollEdgeFadeState.compute(
        for: ScrollGeometry(
            contentOffset: CGPoint(x: 0, y: -16),
            contentSize: CGSize(width: 240, height: 1000),
            contentInsets: EdgeInsets(top: 16, leading: 0, bottom: 20, trailing: 0),
            containerSize: CGSize(width: 240, height: 400)
        )
    )
    #expect(insetTop == VerticalScrollEdgeFadeState(canScrollUp: false, canScrollDown: true))

    let insetBottom = VerticalScrollEdgeFadeState.compute(
        for: ScrollGeometry(
            contentOffset: CGPoint(x: 0, y: 1000 + 20 - 400),
            contentSize: CGSize(width: 240, height: 1000),
            contentInsets: EdgeInsets(top: 16, leading: 0, bottom: 20, trailing: 0),
            containerSize: CGSize(width: 240, height: 400)
        )
    )
    #expect(insetBottom == VerticalScrollEdgeFadeState(canScrollUp: true, canScrollDown: false))
}

@MainActor
@Test func appearanceModeDefaultsToSystemAndResolvesThemes() {
    #expect(MerchEngineBridge.resolvedTheme(for: .system, systemTheme: .light) == .light)
    #expect(MerchEngineBridge.resolvedTheme(for: .system, systemTheme: .dark) == .dark)
    #expect(MerchEngineBridge.resolvedTheme(for: .light, systemTheme: .dark) == .light)
    #expect(MerchEngineBridge.resolvedTheme(for: .dark, systemTheme: .light) == .dark)

    #if os(macOS)
    #expect(MerchEngineBridge.resolvedNSAppearance(for: .system) == nil)
    #expect(MerchEngineBridge.resolvedNSAppearance(for: .light)?.name == .aqua)
    #expect(MerchEngineBridge.resolvedNSAppearance(for: .dark)?.name == .darkAqua)
    #endif

    let suiteName = "fun.yunle.saier.merch.tests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suiteName)!
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let bridge = MerchEngineBridge(preferences: MerchPreferencesStore(defaults: defaults))
    #expect(bridge.appearanceMode == .system)
    bridge.setAppearanceMode(.light)
    #expect(bridge.appearanceMode == .light)
    #expect(bridge.preferredColorScheme == .light)
    #expect(bridge.state.theme == .light)

    bridge.setAppearanceMode(.dark)
    #expect(bridge.appearanceMode == .dark)
    #expect(bridge.preferredColorScheme == .dark)
    #expect(bridge.state.theme == .dark)

    bridge.setAppearanceMode(.system)
    #expect(bridge.appearanceMode == .system)
    #expect(bridge.preferredColorScheme == nil)
    bridge.syncSystemColorScheme(.dark)
    #expect(bridge.state.theme == .dark)
    bridge.syncSystemColorScheme(.light)
    #expect(bridge.state.theme == .light)

    bridge.setTheme(.dark)
    #expect(bridge.state.theme == .dark)
    #expect(bridge.appearanceMode == .dark)
    bridge.setTheme(.light)
    #expect(bridge.state.theme == .light)
    #expect(bridge.appearanceMode == .light)

    // AI `setTheme` persists like the Settings picker, so it survives relaunch.
    bridge.setTheme(.dark)
    #expect(MerchPreferencesStore(defaults: defaults).appearanceMode == .dark)
}

@MainActor
@Test func appearanceModePersistsViaLegacyKeyAndResetsWithPreferences() {
    let suiteName = "fun.yunle.saier.merch.tests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suiteName)!
    defer { defaults.removePersistentDomain(forName: suiteName) }

    // Existing installs stored the mode under this key before MerchPreferencesStore owned it.
    defaults.set("dark", forKey: "fun.yunle.saier.merch.appearanceMode")
    let prefs = MerchPreferencesStore(defaults: defaults)
    #expect(prefs.appearanceMode == .dark)
    #expect(prefs.settingsTab == .general)

    let bridge = MerchEngineBridge(preferences: prefs)
    #expect(bridge.appearanceMode == .dark)
    #expect(bridge.state.theme == .dark)

    prefs.settingsTab = .ai
    bridge.setSoundFeedbackEnabled(true)
    bridge.setHapticsFeedbackEnabled(true)
    prefs.markGuideLearned("mockup3d")
    #expect(MerchPreferencesStore(defaults: defaults).settingsTab == .ai)

    bridge.resetPreferencesToDefaults()
    #expect(bridge.appearanceMode == .system)
    #expect(bridge.sound.isEnabled == false)
    #expect(bridge.haptics.isEnabled == false)
    #expect(prefs.learnedGuideKeys.isEmpty)
    // UI navigation state is not a preference and survives a reset.
    #expect(prefs.settingsTab == .ai)

    let reloaded = MerchPreferencesStore(defaults: defaults)
    #expect(reloaded.appearanceMode == .system)
    #expect(reloaded.soundFeedbackEnabled == false)
}

@MainActor
@Test func requestExportRoutesThroughWorkspaceHandler() {
    let suiteName = "fun.yunle.saier.merch.tests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suiteName)!
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let bridge = MerchEngineBridge(preferences: MerchPreferencesStore(defaults: defaults))
    #expect(bridge.requestExport(kind: "print") == false)

    var routed: [String] = []
    bridge.onRequestExport = { routed.append($0) }
    #expect(bridge.requestExport(kind: "print") == true)
    #expect(routed == ["print"])
}

@MainActor
@Test func preferencesStorePersistsAndResetsCleanly() {
    let suiteName = "fun.yunle.saier.merch.tests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suiteName)!
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let store = MerchPreferencesStore(defaults: defaults)
    #expect(store.soundFeedbackEnabled == false)
    #expect(store.hapticsFeedbackEnabled == false)
    #expect(store.showGestureGuides == true)
    #expect(store.learnedGuideKeys.isEmpty)
    #expect(store.preflightGateOnPrintExport == true)
    #expect(store.defaultImportFitMode == .cover)
    #expect(store.defaultBleedFillMode == .none)
    #expect(store.includeAudioInVideoExport == true)

    store.soundFeedbackEnabled = true
    store.hapticsFeedbackEnabled = true
    store.showGestureGuides = false
    store.markGuideLearned("mockup3d")
    store.markGuideLearned("motion:shaker")
    store.preflightGateOnPrintExport = false
    store.defaultImportFitMode = .contain
    store.defaultBleedFillMode = .mirror
    store.includeAudioInVideoExport = false

    let reloaded = MerchPreferencesStore(defaults: defaults)
    #expect(reloaded.soundFeedbackEnabled == true)
    #expect(reloaded.hapticsFeedbackEnabled == true)
    #expect(reloaded.showGestureGuides == false)
    #expect(reloaded.learnedGuideKeys == Set(["mockup3d", "motion:shaker"]))
    #expect(reloaded.preflightGateOnPrintExport == false)
    #expect(reloaded.defaultImportFitMode == .contain)
    #expect(reloaded.defaultBleedFillMode == .mirror)
    #expect(reloaded.includeAudioInVideoExport == false)

    reloaded.resetGuides()
    #expect(reloaded.learnedGuideKeys.isEmpty)
    #expect(reloaded.showGestureGuides == true)

    reloaded.resetAllToDefaults()
    let afterReset = MerchPreferencesStore(defaults: defaults)
    #expect(afterReset.soundFeedbackEnabled == false)
    #expect(afterReset.hapticsFeedbackEnabled == false)
    #expect(afterReset.showGestureGuides == true)
    #expect(afterReset.learnedGuideKeys.isEmpty)
    #expect(afterReset.preflightGateOnPrintExport == true)
    #expect(afterReset.defaultImportFitMode == .cover)
    #expect(afterReset.defaultBleedFillMode == .none)
    #expect(afterReset.includeAudioInVideoExport == true)
}

@MainActor
@Test func bridgeSyncsFeedbackAndImportDefaultsFromPreferences() {
    let suiteName = "fun.yunle.saier.merch.tests.\(UUID().uuidString)"
    let defaults = UserDefaults(suiteName: suiteName)!
    defer { defaults.removePersistentDomain(forName: suiteName) }

    let prefs = MerchPreferencesStore(defaults: defaults)
    prefs.soundFeedbackEnabled = true
    prefs.hapticsFeedbackEnabled = false
    prefs.defaultBleedFillMode = .mirror
    prefs.defaultImportFitMode = .contain

    let bridge = MerchEngineBridge(preferences: prefs)
    #expect(bridge.sound.isEnabled == true)
    #expect(bridge.haptics.isEnabled == false)
    #expect(bridge.feedbackEnabled == true)
    // Demo mode must stay untouched by user-import defaults.
    #expect(bridge.isDemoMode == true)
    #expect(bridge.state.bleedFill == "none")

    bridge.setHapticsFeedbackEnabled(true)
    #expect(bridge.haptics.isEnabled == true)
    #expect(prefs.hapticsFeedbackEnabled == true)

    bridge.feedbackEnabled = false
    #expect(bridge.sound.isEnabled == false)
    #expect(bridge.haptics.isEnabled == false)
    #expect(prefs.soundFeedbackEnabled == false)
    #expect(prefs.hapticsFeedbackEnabled == false)

    // User import applies defaultBleedFillMode and defaultImportFitMode.
    let pixels = [UInt8](repeating: 255, count: 64 * 32 * 4)
    #expect(bridge.setArtworkRGBA(pixels, width: 64, height: 32, name: "user-import.png") == true)
    #expect(bridge.isDemoMode == false)
    #expect(bridge.state.bleedFill == "mirror")
}

@MainActor
@Test func catalogSearchFamiliesSameIdNoopAndAIDisambiguation() {
    let bridge = MerchEngineBridge()
    #expect(bridge.templates.count == 28)
    #expect(bridge.templates.allSatisfy { $0.catalog != nil })

    let families = MerchTemplateCatalogHelper.groupByFamily(bridge.templates)
    #expect(families.count == 12)

    let kc = MerchTemplateCatalogHelper.search(bridge.templates, query: "钥匙扣")
    #expect(kc.map(\.preset.id) == ["acrylic_keychain_5cm", "acrylic_keychain_6cm", "acrylic_keychain_8cm"])
    #expect(kc.first?.matchedTag == nil)

    let charm = MerchTemplateCatalogHelper.search(bridge.templates, query: "吊坠")
    #expect(charm.count == 3)
    #expect(charm.first?.matchedTag == "吊坠")

    #expect(MerchTemplateCatalogHelper.search(bridge.templates, query: "钥匙扣8cm").first?.preset.id == "acrylic_keychain_8cm")
    #expect(MerchTemplateCatalogHelper.search(bridge.templates, query: "5*6cm").first?.preset.id == "acrylic_keychain_6cm")
    #expect(MerchTemplateCatalogHelper.search(bridge.templates, query: "吧唧 58 方").first?.preset.id == "badge_58_square")
    let fiveCmIds = MerchTemplateCatalogHelper.search(bridge.templates, query: "5cm").map(\.preset.id)
    #expect(fiveCmIds.contains("acrylic_keychain_5cm"))
    #expect(!fiveCmIds.contains("acrylic_standee_15cm"))
    #expect(MerchTemplateCatalogHelper.motionHint(for: "摇摇乐")?.action == .shaker)
    #expect(MerchTemplateCatalogHelper.motionHint(for: "模切贴纸")?.action == .peel)

    // Same-ID re-selection preserves custom DPI and does not bump revision.
    bridge.selectTemplate(id: "acrylic_keychain_6cm")
    bridge.updateSpec(["dpi": 300.0])
    let revBefore = bridge.state.stateRevision
    bridge.dispatch(["cmd": "select_template", "id": "acrylic_keychain_6cm"])
    #expect(Int(bridge.state.spec.dpi.rounded()) == 300)
    #expect(bridge.state.stateRevision == revBefore)

    // Upgraded AI disambiguation
    let plan8 = MerchAIAgent.planLocally(prompt: "换成8cm钥匙扣", state: bridge.state, templates: bridge.templates)
    #expect(plan8.contains(.selectTemplate(id: "acrylic_keychain_8cm", label: "8cm 大亚克力挂件")))
    let planSq = MerchAIAgent.planLocally(prompt: "58mm方形吧唧", state: bridge.state, templates: bridge.templates)
    #expect(planSq.contains(.selectTemplate(id: "badge_58_square", label: "58×58mm 方形吧唧")))
    let planPc = MerchAIAgent.planLocally(prompt: "55×85小卡", state: bridge.state, templates: bridge.templates)
    #expect(planPc.contains(.selectTemplate(id: "paper_photocard_55x85", label: "饭制小卡 (55×85mm)")))
    let planPeel = MerchAIAgent.planLocally(prompt: "撕贴纸", state: bridge.state, templates: bridge.templates)
    #expect(!planPeel.contains(where: {
        if case .selectTemplate = $0 { return true }
        return false
    }))

    // Die-cut sticker white-border update & SVG contour export + clear-card non-regression
    bridge.selectTemplate(id: "paper_sticker_7cm")
    #expect(bridge.state.spec.isDieCutSticker == true)
    #expect(bridge.state.preflight?.cut.kind == "automatic")
    #expect(bridge.exportGuideSVG()?.contains("data-role=\"contour\"") == true)
    bridge.updateSpec(["cut_policy": ["default_mode": "alpha", "allow_alpha": true, "margin_mm": 3.0]])
    #expect(bridge.state.spec.cut_policy?.margin_mm == 3.0)
    let planSt5 = MerchAIAgent.planLocally(prompt: "换成5cm模切贴纸", state: bridge.state, templates: bridge.templates)
    #expect(planSt5.contains(.selectTemplate(id: "paper_sticker_5cm", label: "5cm 模切贴纸")))
    let planBigStandee = MerchAIAgent.planLocally(prompt: "换成大立牌", state: bridge.state, templates: bridge.templates)
    #expect(planBigStandee.contains(.selectTemplate(id: "acrylic_standee_18cm", label: "18cm 大立牌")))
    let planSmallStandee = MerchAIAgent.planLocally(prompt: "换成小立牌", state: bridge.state, templates: bridge.templates)
    #expect(planSmallStandee.contains(.selectTemplate(id: "acrylic_standee_10cm", label: "10cm 亚克力立牌")))
    let planPosterSquare = MerchAIAgent.planLocally(prompt: "海报改成正方形", state: bridge.state, templates: bridge.templates)
    #expect(!planPosterSquare.contains(where: {
        if case .selectTemplate = $0 { return true }
        return false
    }))
    let planRotate44 = MerchAIAgent.planLocally(prompt: "旋转44度", state: bridge.state, templates: bridge.templates)
    #expect(!planRotate44.contains(where: {
        if case .selectTemplate = $0 { return true }
        return false
    }))
    let planWidth44 = MerchAIAgent.planLocally(prompt: "宽度44mm", state: bridge.state, templates: bridge.templates)
    #expect(!planWidth44.contains(where: {
        if case .selectTemplate = $0 { return true }
        return false
    }))
    let planB5CoverSpaced = MerchAIAgent.planLocally(prompt: "换成 B5 封面", state: bridge.state, templates: bridge.templates)
    #expect(planB5CoverSpaced.contains(.selectTemplate(id: "book_b5_cover_spread", label: "B5 封面展开（含书脊）")))
    #expect(!MerchTemplateCatalogHelper.search(bridge.templates, query: "4.5x5cm").isEmpty)
    #expect(MerchTemplateCatalogHelper.search(bridge.templates, query: "4.5x5cm").first?.id == "acrylic_keychain_5cm")
    #expect(MerchTemplateCatalogHelper.search(bridge.templates, query: "5.5×8.5cm").first?.id == "paper_photocard_55x85")
    #expect(MerchTemplateCatalogHelper.search(bridge.templates, query: "1000000000000000000cm").isEmpty)

    bridge.selectTemplate(id: "paper_clear_card")
    #expect(bridge.state.spec.allowsAlphaDieCut == false)
    #expect(bridge.state.preflight?.cut.kind == "template")
    #expect(bridge.exportGuideSVG()?.contains("data-role=\"contour\"") == false)
}
