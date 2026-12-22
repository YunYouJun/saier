import CSaierStudioFFI
import Foundation
import XCTest
@testable import SaierMac

@MainActor
final class WorkspaceLayoutTests: XCTestCase {
    private func withIsolatedEnvironment(_ body: () throws -> Void) throws {
        let rootDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-swift-workspace-\(UUID().uuidString)")
        let appDataDir = rootDir.appendingPathComponent("app-data")
        try FileManager.default.createDirectory(at: appDataDir, withIntermediateDirectories: true)

        let prevDataDir = ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"]
        let prevDisablePrefs = ProcessInfo.processInfo.environment["SAIER_DISABLE_PREFS"]
        setenv("SAIER_APP_DATA_DIR", appDataDir.path, 1)
        setenv("SAIER_DISABLE_PREFS", "1", 1)

        defer {
            if let prevDataDir {
                setenv("SAIER_APP_DATA_DIR", prevDataDir, 1)
            } else {
                unsetenv("SAIER_APP_DATA_DIR")
            }
            if let prevDisablePrefs {
                setenv("SAIER_DISABLE_PREFS", prevDisablePrefs, 1)
            } else {
                unsetenv("SAIER_DISABLE_PREFS")
            }
            try? FileManager.default.removeItem(at: rootDir)
        }

        try body()
    }

    func testWorkspaceLayoutDecodesFromFFIAndFallsBackOnLegacySnapshot() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            guard let handle = model.activeHandle else {
                XCTFail("Expected active studio handle")
                return
            }
            guard let cStr = saier_studio_copy_state_json(handle) else {
                XCTFail("Expected non-null snapshot JSON")
                return
            }
            defer { saier_studio_free_string(cStr) }
            let rawData = Data(String(cString: cStr).utf8)

            // Full FFI snapshot decode
            let decodedFull = try JSONDecoder().decode(MacStudioSnapshot.self, from: rawData)
            XCTAssertEqual(decodedFull.workspaceLayout.preset, "sai2_classic")
            XCTAssertEqual(decodedFull.workspaceLayout.toolStripSide, "left")
            XCTAssertTrue(decodedFull.workspaceLayout.showLeftDock)
            XCTAssertTrue(decodedFull.workspaceLayout.showRightDock)
            XCTAssertEqual(decodedFull.workspaceLayout.panels.count, 4)

            // Legacy snapshot without workspace_layout key falls back cleanly to defaultLayout
            var dict = try XCTUnwrap(JSONSerialization.jsonObject(with: rawData) as? [String: Any])
            dict.removeValue(forKey: "workspace_layout")
            let legacyData = try JSONSerialization.data(withJSONObject: dict)
            let decodedLegacy = try JSONDecoder().decode(MacStudioSnapshot.self, from: legacyData)
            XCTAssertEqual(decodedLegacy.workspaceLayout, MacWorkspaceLayout.defaultLayout)
        }
    }

    func testLayerWatercolorFringeRoundTripAndUndo() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let layer = try XCTUnwrap(model.snapshot.layers.first(where: { $0.isActive }))
            model.setLayerWatercolorFringe(layer.id, fringe: 0.75)
            XCTAssertEqual(model.snapshot.layers.first(where: { $0.id == layer.id })?.watercolorFringe, 0.75)
            model.setLayerWatercolorFringeRadius(layer.id, radius: 9.5)
            XCTAssertEqual(model.snapshot.layers.first(where: { $0.id == layer.id })?.watercolorFringeRadius ?? 0, 9.5, accuracy: 0.001)
            model.setLayerPaperTexture(layer.id, kind: "watercolor", strength: 0.55, scale: 2.2)
            let textured = try XCTUnwrap(model.snapshot.layers.first(where: { $0.id == layer.id }))
            XCTAssertEqual(textured.paperTextureKind, "watercolor")
            XCTAssertEqual(textured.paperTextureStrength, 0.55, accuracy: 0.001)
            XCTAssertEqual(textured.paperTextureScale, 2.2, accuracy: 0.001)
            model.undo()
            model.undo()
            XCTAssertEqual(model.snapshot.layers.first(where: { $0.id == layer.id })?.watercolorFringeRadius ?? 0, layer.watercolorFringeRadius, accuracy: 0.001)
            model.undo()
            XCTAssertEqual(model.snapshot.layers.first(where: { $0.id == layer.id })?.watercolorFringe, layer.watercolorFringe)
        }
    }

    func testDefaultWatercolorUsesCalibratedTabletPressure() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            model.selectTool("watercolor")
            let handle = try XCTUnwrap(model.activeHandle)
            let mix = try XCTUnwrap(model.snapshot.brushPressureMix)
            XCTAssertEqual(mix.colorLoad, 1)
            XCTAssertEqual(mix.blending, 0.75)
            XCTAssertEqual(mix.dilution, 0.45)
            model.applyPressureCurvePreset("linear")
            XCTAssertEqual(saier_studio_map_pen_pressure(handle, 0), 0)
            XCTAssertEqual(saier_studio_map_pen_pressure(handle, 1 / 8191), 1 / 8191, accuracy: 0.000001)
            model.applyPressureCurvePreset("soft")
            XCTAssertEqual(saier_studio_map_pen_pressure(handle, 0.25), 0.45, accuracy: 0.001)
            model.applyPressureCurvePreset("firm")
            XCTAssertEqual(saier_studio_map_pen_pressure(handle, 0.42), 0.16, accuracy: 0.001)
        }
    }

    func testPressureMixInspectorRoundTrip() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            model.selectBuiltinBrushPreset("sai_watercolor_blend")
            let initial = try XCTUnwrap(model.snapshot.brushPressureMix)
            XCTAssertEqual(initial.strength, 0.65, accuracy: 0.0001)
            XCTAssertFalse(initial.custom)
            model.setBrushPressureMix(colorLoad: 0.3, blending: 0.8, dilution: 0.1)
            let custom = try XCTUnwrap(model.snapshot.brushPressureMix)
            XCTAssertTrue(custom.custom)
            XCTAssertEqual(custom.colorLoad, 0.3)
            XCTAssertEqual(custom.blending, 0.8)
            XCTAssertEqual(custom.dilution, 0.1)
            model.selectTool("smudge")
            XCTAssertNil(model.snapshot.brushPressureMix)
            model.selectTool("watercolor")
            XCTAssertEqual(model.snapshot.brushPressureMix, custom)
            model.setBrushPressureMixSimple(0.6)
            let linked = try XCTUnwrap(model.snapshot.brushPressureMix)
            XCTAssertFalse(linked.custom)
            XCTAssertEqual(linked.colorLoad, 0.6, accuracy: 0.0001)
            XCTAssertEqual(linked.blending, 0.45, accuracy: 0.0001)
            XCTAssertEqual(linked.dilution, 0.27, accuracy: 0.0001)
        }
    }

    func testWorkspacePresetsPanelsMetricsCustomWorkspacesAndLayerOpacityRoundtrip() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }

            // Default SAI2 Classic
            XCTAssertEqual(model.workspaceLayout.preset, "sai2_classic")
            XCTAssertEqual(model.dockedPanels(on: "left").map(\.id), ["color_wheel", "brush_props"])
            XCTAssertEqual(model.dockedPanels(on: "right").map(\.id), ["navigator", "layers"])

            // Switch to CSP Dual Left
            model.setWorkspacePreset(.cspDualLeft)
            XCTAssertEqual(model.workspaceLayout.preset, "csp_dual_left")
            XCTAssertEqual(model.dockedPanels(on: "left").map(\.id), ["color_wheel", "brush_props", "layers"])
            XCTAssertFalse(model.workspaceLayout.showRightDock)

            // Switch to Left-Handed
            model.setWorkspacePreset(.leftHanded)
            XCTAssertEqual(model.workspaceLayout.preset, "left_handed")
            XCTAssertEqual(model.workspaceLayout.toolStripSide, "right")

            // Switch to Minimal Focus
            model.setWorkspacePreset(.minimalFocus)
            XCTAssertEqual(model.workspaceLayout.preset, "minimal_focus")
            XCTAssertFalse(model.workspaceLayout.showLeftDock)
            XCTAssertFalse(model.workspaceLayout.showRightDock)

            // Reset back to SAI2 Classic
            model.resetWorkspaceLayout()
            XCTAssertEqual(model.workspaceLayout.preset, "sai2_classic")
            XCTAssertTrue(model.workspaceLayout.showLeftDock)
            XCTAssertTrue(model.workspaceLayout.showRightDock)

            // Float, hide, unhide/focus, and dock back
            model.togglePanelFloating(.colorWheel)
            XCTAssertTrue(model.panelState(.colorWheel).floating)
            XCTAssertEqual(model.floatingPanels.map(\.id), ["color_wheel"])

            model.setPanelHidden(.colorWheel, hidden: true)
            XCTAssertTrue(model.panelState(.colorWheel).hidden)
            XCTAssertTrue(model.floatingPanels.isEmpty)

            model.focusPanel(.colorWheel)
            XCTAssertFalse(model.panelState(.colorWheel).hidden)

            model.dockPanel(.colorWheel, to: "right")
            XCTAssertFalse(model.panelState(.colorWheel).floating)
            XCTAssertEqual(model.panelState(.colorWheel).side, "right")

            // Collapse & expand
            model.togglePanelCollapsed(.navigator)
            XCTAssertTrue(model.panelState(.navigator).collapsed)
            model.focusPanel(.navigator)
            XCTAssertFalse(model.panelState(.navigator).collapsed)

            // Dock metrics update
            model.setDockMetrics(leftWidth: 310, rightWidth: 324, leftSplitRatio: 0.55, rightSplitRatio: 0.35)
            XCTAssertEqual(model.workspaceLayout.leftDockWidth, 310, accuracy: 0.5)
            XCTAssertEqual(model.workspaceLayout.rightDockWidth, 324, accuracy: 0.5)
            XCTAssertEqual(model.workspaceLayout.leftSplitRatio, 0.55, accuracy: 0.01)
            XCTAssertEqual(model.workspaceLayout.rightSplitRatio, 0.35, accuracy: 0.01)

            // Custom workspaces save / apply / delete
            model.saveCustomWorkspace(name: "Inking Setup")
            XCTAssertTrue(model.workspaceLayout.customWorkspaces.contains("Inking Setup"))
            XCTAssertEqual(model.workspaceLayout.activeCustomWorkspace, "Inking Setup")

            model.setWorkspacePreset(.minimalFocus)
            XCTAssertNil(model.workspaceLayout.activeCustomWorkspace)

            model.applyCustomWorkspace(name: "Inking Setup")
            XCTAssertEqual(model.workspaceLayout.activeCustomWorkspace, "Inking Setup")
            XCTAssertEqual(model.workspaceLayout.leftDockWidth, 310, accuracy: 0.5)

            model.deleteCustomWorkspace(name: "Inking Setup")
            XCTAssertFalse(model.workspaceLayout.customWorkspaces.contains("Inking Setup"))

            // Select layer opacity
            if let activeLayer = model.snapshot.layers.first(where: { $0.isActive }) {
                model.selectLayerOpacity(activeLayer.id)
            } else {
                XCTFail("Expected an active layer")
            }
        }
    }

    func testM1202ToolRailStabilizerDisplayAndCommandsRoundTrip() throws {
        XCTAssertEqual(ToolDescriptor.railTools.count, 26)
        XCTAssertEqual(ToolDescriptor.brushFamilyTools.count, 9)
        XCTAssertEqual(StabilizerDisplay.label(for: 0), "0")
        XCTAssertEqual(StabilizerDisplay.label(for: 15), "15")
        XCTAssertEqual(StabilizerDisplay.label(for: 16), "S-1")
        XCTAssertEqual(StabilizerDisplay.label(for: 20), "S-5")
        XCTAssertEqual(StabilizerDisplay.label(for: 22), "S-7")
        XCTAssertEqual(StabilizerDisplay.modeLabel(for: 0, isZh: false), "Off")
        XCTAssertEqual(StabilizerDisplay.modeLabel(for: 15, isZh: false), "Smooth")
        XCTAssertEqual(StabilizerDisplay.modeLabel(for: 20, isZh: false), "Pull-String")
        XCTAssertEqual(StabilizerDisplay.modeLabel(for: 20, isZh: true), "牵引绳")

        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)

            model.setFillExpand(-2)
            model.setFillSampleMode("all_visible")
            model.setWandTolerance(0.25)
            model.setLiquifyMode("twirl_cw")
            model.setGradientRadial(true)
            model.setVectorEraseMode("segment")
            model.setStabilizerLevel(20)

            XCTAssertEqual(model.snapshot.fillExpandPx, -2)
            XCTAssertEqual(model.snapshot.fillSampleMode, "all_visible")
            XCTAssertEqual(model.snapshot.wandTolerance, 0.25, accuracy: 0.001)
            XCTAssertEqual(model.snapshot.liquifyMode, "twirl_cw")
            XCTAssertTrue(model.snapshot.gradientRadial)
            XCTAssertEqual(model.snapshot.vectorEraseMode, "segment")
            XCTAssertEqual(model.snapshot.stabilizerLabel, "S-5")

            var vp = SaierViewportState()
            saier_studio_set_rotation(handle, Float.pi / 6.0)
            XCTAssertTrue(saier_studio_get_viewport_state(handle, &vp))
            XCTAssertEqual(vp.rotation_deg, 30.0, accuracy: 0.25)
        }
    }

    func testExitingImmersiveModeViaDockAndLayoutActions() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }

            model.toggleImmersive()
            XCTAssertTrue(model.isImmersive)
            model.toggleLeftDock()
            XCTAssertFalse(model.isImmersive)
            XCTAssertTrue(model.workspaceLayout.showLeftDock)

            model.toggleImmersive()
            XCTAssertTrue(model.isImmersive)
            model.toggleRightDock()
            XCTAssertFalse(model.isImmersive)
            XCTAssertTrue(model.workspaceLayout.showRightDock)

            model.toggleImmersive()
            XCTAssertTrue(model.isImmersive)
            model.setWorkspacePreset(.sai2Classic)
            XCTAssertFalse(model.isImmersive)
            XCTAssertTrue(model.workspaceLayout.showLeftDock)
            XCTAssertTrue(model.workspaceLayout.showRightDock)

            model.toggleImmersive()
            XCTAssertTrue(model.isImmersive)
            model.resetWorkspaceLayout()
            XCTAssertFalse(model.isImmersive)
            XCTAssertTrue(model.workspaceLayout.showLeftDock)
            XCTAssertTrue(model.workspaceLayout.showRightDock)

            model.setPanelHidden(.layers, hidden: true)
            model.toggleImmersive()
            XCTAssertTrue(model.isImmersive)
            model.focusPanel(.layers)
            XCTAssertFalse(model.isImmersive)
            XCTAssertFalse(model.panelState(.layers).hidden)
        }
    }
}
