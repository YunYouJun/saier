import AVFoundation
import Foundation
@testable import SaierMerchKit
import Testing

@MainActor
@Test func bridgeLoadsDemoArtSwitchesModesExportsAndRoundTripsProject() {
    let bridge = MerchEngineBridge()
    #expect(bridge.templates.count == 21)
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

    // Procedural soundtrack synthesis (48 kHz * 6s).
    let pcm = bridge.synthesizeSoundtrackPCM()
    #expect(pcm.count == 48_000 * 6)

    // Round-trip .saiermerch project archive.
    let archive = bridge.saveProjectData()
    #expect(archive != nil)

    let bridge2 = MerchEngineBridge()
    #expect(bridge2.loadProjectData(archive!) == true)
    #expect(bridge2.state.spec.id == "acrylic_keychain_6cm")
    #expect(bridge2.state.spec.dpi == 72.0)
    #expect(bridge2.state.poster.title == "小云的晴天")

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
