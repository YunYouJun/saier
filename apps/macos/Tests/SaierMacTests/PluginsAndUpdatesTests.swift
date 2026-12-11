import CSaierStudioFFI
import Foundation
import XCTest
@testable import SaierMac

@MainActor
final class PluginsAndUpdatesTests: XCTestCase {
    private func withIsolatedEnvironment(
        disablePrefs: Bool = true,
        _ body: () throws -> Void
    ) throws {
        let rootDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-swift-plugins-updates-\(UUID().uuidString)")
        let appDataDir = rootDir.appendingPathComponent("app-data")
        try FileManager.default.createDirectory(at: appDataDir, withIntermediateDirectories: true)

        let prevDataDir = ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"]
        let prevDisablePrefs = ProcessInfo.processInfo.environment["SAIER_DISABLE_PREFS"]
        let prevDisableUpdate = ProcessInfo.processInfo.environment["SAIER_DISABLE_AUTO_UPDATE"]
        setenv("SAIER_APP_DATA_DIR", appDataDir.path, 1)
        if disablePrefs {
            setenv("SAIER_DISABLE_PREFS", "1", 1)
        } else {
            unsetenv("SAIER_DISABLE_PREFS")
        }
        setenv("SAIER_DISABLE_AUTO_UPDATE", "1", 1)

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
            if let prevDisableUpdate {
                setenv("SAIER_DISABLE_AUTO_UPDATE", prevDisableUpdate, 1)
            } else {
                unsetenv("SAIER_DISABLE_AUTO_UPDATE")
            }
            try? FileManager.default.removeItem(at: rootDir)
        }

        try body()
    }

    func testPluginsAndUpdateSnapshotDecodeAndLegacyFallback() throws {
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

            let decodedFull = try JSONDecoder().decode(MacStudioSnapshot.self, from: rawData)
            XCTAssertTrue(decodedFull.plugins.contains(where: {
                $0.id == "sai2_line_extract"
                    && $0.enabled
                    && $0.actions.contains(where: { $0.id == "luminance_to_alpha" })
            }))
            XCTAssertEqual(decodedFull.update.status, "idle")
            XCTAssertTrue(decodedFull.update.autoCheckUpdates)
            XCTAssertFalse(decodedFull.update.showBanner)

            // Legacy snapshot without plugins/update keys decodes cleanly with defaults
            var dict = try XCTUnwrap(JSONSerialization.jsonObject(with: rawData) as? [String: Any])
            dict.removeValue(forKey: "plugins")
            dict.removeValue(forKey: "update")
            let legacyData = try JSONSerialization.data(withJSONObject: dict)
            let decodedLegacy = try JSONDecoder().decode(MacStudioSnapshot.self, from: legacyData)
            XCTAssertTrue(decodedLegacy.plugins.isEmpty)
            XCTAssertEqual(decodedLegacy.update.status, "idle")
        }
    }

    func testAutoUpdatePreferencePersistsAcrossModelsAndSyncsAcrossRegistryWindows() throws {
        try withIsolatedEnvironment(disablePrefs: false) {
            let registry = WorkspaceRegistry()
            let winA = UUID()
            let winB = UUID()
            let modelA = StudioModel()
            let modelB = StudioModel()
            registry.register(id: winA, model: modelA)
            registry.register(id: winB, model: modelB)
            defer {
                registry.unregister(id: winA)
                registry.unregister(id: winB)
            }

            // Toggle plugin enabled state
            XCTAssertTrue(modelA.snapshot.plugins.first(where: { $0.id == "sai2_line_extract" })?.enabled == true)
            modelA.togglePluginEnabled("sai2_line_extract")
            XCTAssertEqual(modelA.snapshot.plugins.first(where: { $0.id == "sai2_line_extract" })?.enabled, false)
            modelA.togglePluginEnabled("sai2_line_extract")
            XCTAssertEqual(modelA.snapshot.plugins.first(where: { $0.id == "sai2_line_extract" })?.enabled, true)

            // Broadcast auto-update preference across all windows and verify persistence on disk
            XCTAssertTrue(modelA.snapshot.update.autoCheckUpdates)
            XCTAssertTrue(modelB.snapshot.update.autoCheckUpdates)
            registry.setAutoCheckUpdatesAll(false)
            XCTAssertFalse(modelA.snapshot.update.autoCheckUpdates)
            XCTAssertFalse(modelB.snapshot.update.autoCheckUpdates)

            // Reopen a brand-new StudioModel against the same isolated SAIER_APP_DATA_DIR
            let reopened = StudioModel()
            defer { reopened.shutdown() }
            XCTAssertFalse(
                reopened.snapshot.update.autoCheckUpdates,
                "auto_check_updates=false must persist across relaunch"
            )
        }
    }

    func testLassoFillOverlayAndSpringKeyDispatch() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)
            model.selectTool("pen")

            XCTAssertTrue(model.triggerKeyChord(code: "e", timestampMs: 100))
            XCTAssertEqual(model.snapshot.tool, "eraser")
            XCTAssertFalse(model.keyUpCode("e", timestampMs: 180))
            XCTAssertEqual(model.snapshot.tool, "eraser")

            XCTAssertTrue(model.triggerKeyChord(code: "g", shift: true, timestampMs: 200))
            XCTAssertEqual(model.snapshot.tool, "lasso_fill")
            model.setLassoFillFeather(7)
            XCTAssertEqual(model.snapshot.lassoFillFeatherPx, 7)

            saier_studio_pointer_begin(handle, 600, 400, 1, 210)
            saier_studio_pointer_move(handle, 660, 400, 1, 216)
            saier_studio_pointer_move(handle, 660, 460, 1, 225)
            XCTAssertTrue(model.syncSelectionOverlayFromEngine(force: true))
            XCTAssertTrue(model.selectionOverlay.activeLassoFillMode)
            XCTAssertEqual(model.selectionOverlay.activeLassoPreviewScreen.count, 3)

            XCTAssertFalse(model.keyUpCode("g", timestampMs: 230))
            XCTAssertEqual(model.snapshot.tool, "lasso_fill")
            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: true)
            XCTAssertFalse(model.selectionOverlay.activeLassoFillMode)
            XCTAssertEqual(model.snapshot.tool, "eraser")

            XCTAssertTrue(model.triggerKeyChord(code: "g", shift: true, timestampMs: 250))
            XCTAssertTrue(model.releaseSpringTool())
            XCTAssertEqual(model.snapshot.tool, "eraser")
        }
    }

    func testGradientMapLayerAndLegacyPayloadDecode() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)
            let presets = try XCTUnwrap(model.snapshot.gradientMapPresets)
            XCTAssertEqual(presets.count, 10)
            let original = try XCTUnwrap(presets.first?.stops)
            let replacement = try XCTUnwrap(presets.last?.stops)
            XCTAssertNotEqual(original, replacement)

            model.addGradientMapLayer(original)
            let layer = try XCTUnwrap(model.snapshot.layers.first(where: \.isActive))
            XCTAssertEqual(layer.gradientMapStops, original)
            model.previewGradientMapLayer(layer.id, stops: replacement)
            XCTAssertEqual(model.snapshot.layers.first(where: \.isActive)?.gradientMapStops, original)
            model.updateGradientMapLayer(layer.id, stops: replacement)
            XCTAssertEqual(model.snapshot.layers.first(where: \.isActive)?.gradientMapStops, replacement)
            model.undo()
            XCTAssertEqual(model.snapshot.layers.first(where: { $0.id == layer.id })?.gradientMapStops, original)

            let rawSnapshot = try XCTUnwrap(saier_studio_copy_state_json(handle))
            defer { saier_studio_free_string(rawSnapshot) }
            let data = Data(String(cString: rawSnapshot).utf8)
            var legacy = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
            legacy.removeValue(forKey: "gradient_map_presets")
            legacy.removeValue(forKey: "active_lasso_fill_mode")
            legacy.removeValue(forKey: "lasso_fill_feather_px")
            var layers = try XCTUnwrap(legacy["layers"] as? [[String: Any]])
            for index in layers.indices {
                layers[index].removeValue(forKey: "gradient_map_stops")
            }
            legacy["layers"] = layers
            let decoded = try JSONDecoder().decode(MacStudioSnapshot.self, from: JSONSerialization.data(withJSONObject: legacy))
            XCTAssertNil(decoded.gradientMapPresets)
            XCTAssertNil(decoded.activeLassoFillMode)
            XCTAssertNil(decoded.lassoFillFeatherPx)
            XCTAssertTrue(decoded.layers.allSatisfy { $0.gradientMapStops == nil })
        }
    }
}
