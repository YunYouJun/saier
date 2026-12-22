import AppKit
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
            XCTAssertTrue(decodedFull.plugins.contains(where: { plugin in
                plugin.id == "saier_watermark"
                    && plugin.enabled
                    && plugin.actions.contains(where: { action in
                        action.id == "quick_visible_watermark"
                            && action.params.contains(where: { $0.id == "text" && $0.kind == "text" && $0.defaultString == "© Saier" })
                    })
                    && plugin.actions.contains(where: { $0.id == "embed_invisible_watermark" })
                    && plugin.actions.contains(where: { $0.id == "extract_invisible_watermark" })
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
            XCTAssertTrue(model.snapshot.isSpringLoadedActive)
            XCTAssertNotNil(model.snapshot.springLoadedLabel)
            XCTAssertFalse(model.keyUpCode("e", timestampMs: 180))
            XCTAssertEqual(model.snapshot.tool, "eraser")
            XCTAssertFalse(model.snapshot.isSpringLoadedActive)
            XCTAssertNil(model.snapshot.springLoadedLabel)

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
            legacy.removeValue(forKey: "pending_export_psd_panel")
            legacy.removeValue(forKey: "export_psd_shortcut")
            legacy.removeValue(forKey: "gradient_preview_screen")
            legacy.removeValue(forKey: "has_active_vector_curve")
            let decoded = try JSONDecoder().decode(MacStudioSnapshot.self, from: JSONSerialization.data(withJSONObject: legacy))
            XCTAssertNil(decoded.gradientMapPresets)
            XCTAssertNil(decoded.activeLassoFillMode)
            XCTAssertNil(decoded.lassoFillFeatherPx)
            XCTAssertFalse(decoded.isPendingExportPsdPanel)
            XCTAssertNil(decoded.exportPsdShortcut)
            XCTAssertNil(decoded.gradientPreviewScreen)
            XCTAssertFalse(decoded.isVectorCurveActive)
            XCTAssertTrue(decoded.layers.allSatisfy { $0.gradientMapStops == nil })
        }
    }

    func testReboundExportPsdShortcutAndVectorCurveActiveState() throws {
        try withIsolatedEnvironment(disablePrefs: false) {
            let appDataDir = URL(
                fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"])
            )
            let prefsJson = """
            {
              "keymap_overrides": [
                {
                  "command": "ExportPsd",
                  "chord": {
                    "code": "P",
                    "cmd_or_ctrl": false,
                    "shift": true,
                    "alt": false
                  }
                }
              ]
            }
            """
            try Data(prefsJson.utf8).write(to: appDataDir.appendingPathComponent("preferences.json"))

            let defaultPsdUrl = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
                .appendingPathComponent("saier-studio-export.psd")
            let psdExistedBefore = FileManager.default.fileExists(atPath: defaultPsdUrl.path)

            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)

            var exportPanelRequests = 0
            model.onExportPsdPanelRequested = {
                exportPanelRequests += 1
            }
            XCTAssertTrue(model.triggerKeyChord(code: "p", shift: true, timestampMs: 100))
            XCTAssertEqual(exportPanelRequests, 1)
            XCTAssertFalse(model.snapshot.isPendingExportPsdPanel)
            XCTAssertEqual(FileManager.default.fileExists(atPath: defaultPsdUrl.path), psdExistedBefore)

            model.addVectorLayer()
            model.selectTool("vector_curve")
            XCTAssertFalse(model.snapshot.isVectorCurveActive)

            saier_studio_pointer_begin(handle, 500, 350, 1, 200)
            saier_studio_pointer_end(handle)
            saier_studio_pointer_begin(handle, 620, 350, 1, 220)
            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: true)
            XCTAssertTrue(model.snapshot.isVectorCurveActive)
        }
    }

    func testModifiedExportPsdShortcutRoutesFromCanvasWithoutWritingFile() throws {
        try withIsolatedEnvironment(disablePrefs: false) {
            let appDataDir = URL(
                fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"])
            )
            let prefsJson = """
            {
              "keymap_overrides": [
                {
                  "command": "ExportPsd",
                  "chord": {
                    "code": "P",
                    "cmd_or_ctrl": true,
                    "shift": true,
                    "alt": false
                  }
                }
              ]
            }
            """
            try Data(prefsJson.utf8).write(to: appDataDir.appendingPathComponent("preferences.json"))

            let defaultPsdUrl = URL(fileURLWithPath: FileManager.default.currentDirectoryPath)
                .appendingPathComponent("saier-studio-export.psd")
            let psdExistedBefore = FileManager.default.fileExists(atPath: defaultPsdUrl.path)

            let model = StudioModel()
            defer { model.shutdown() }
            let expected = MacKeyChord(code: "p", cmd: true, shift: true, alt: false)
            XCTAssertEqual(model.snapshot.exportPsdShortcut, expected)
            XCTAssertNotNil(expected.swiftUIKeyboardShortcut)

            var exportPanelRequests = 0
            model.onExportPsdPanelRequested = {
                exportPanelRequests += 1
            }
            let canvasView = MetalCanvasNSView(model: model)
            let keyEvent = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown,
                location: .zero,
                modifierFlags: [.command, .shift],
                timestamp: 0,
                windowNumber: 0,
                context: nil,
                characters: "P",
                charactersIgnoringModifiers: "p",
                isARepeat: false,
                keyCode: 35
            ))
            XCTAssertTrue(canvasView.handleModifiedExportPsdShortcutEvent(keyEvent))
            XCTAssertEqual(exportPanelRequests, 1)
            XCTAssertFalse(model.snapshot.isPendingExportPsdPanel)
            XCTAssertEqual(FileManager.default.fileExists(atPath: defaultPsdUrl.path), psdExistedBefore)
        }
    }

    func testGradientPreviewScreenAndFunctionKeyExportPsdShortcut() throws {
        try withIsolatedEnvironment(disablePrefs: false) {
            let appDataDir = URL(
                fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"])
            )
            let prefsJson = """
            {
              "keymap_overrides": [
                {
                  "command": "ExportPsd",
                  "chord": {
                    "code": "F6",
                    "cmd_or_ctrl": true,
                    "shift": false,
                    "alt": false
                  }
                }
              ]
            }
            """
            try Data(prefsJson.utf8).write(to: appDataDir.appendingPathComponent("preferences.json"))

            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)

            let expected = MacKeyChord(code: "f6", cmd: true, shift: false, alt: false)
            XCTAssertEqual(model.snapshot.exportPsdShortcut, expected)
            XCTAssertNotNil(expected.swiftUIKeyboardShortcut)

            var exportPanelRequests = 0
            model.onExportPsdPanelRequested = {
                exportPanelRequests += 1
            }
            let canvasView = MetalCanvasNSView(model: model)
            let f6Chars = String(UnicodeScalar(NSF1FunctionKey + 5)!)
            let f6Event = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown,
                location: .zero,
                modifierFlags: [.command],
                timestamp: 0,
                windowNumber: 0,
                context: nil,
                characters: f6Chars,
                charactersIgnoringModifiers: f6Chars,
                isARepeat: false,
                keyCode: 97
            ))
            XCTAssertTrue(canvasView.handleModifiedExportPsdShortcutEvent(f6Event))
            XCTAssertEqual(exportPanelRequests, 1)

            // Gradient drag must surface `gradient_preview_screen` immediately and clear on pen-up.
            model.selectTool("gradient")
            saier_studio_pointer_begin(handle, 400, 300, 1, 10)
            saier_studio_pointer_move(handle, 520, 360, 1, 20)
            model.syncFromEngine(force: false, refreshImages: false)
            let preview = try XCTUnwrap(model.snapshot.gradientPreviewScreen)
            XCTAssertEqual(preview.count, 2)
            XCTAssertNotEqual(preview[0], preview[1])

            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: true)
            XCTAssertNil(model.snapshot.gradientPreviewScreen)
        }
    }

    func testPsdExportWarningAlertScrollsAndReservedKeyShortcutPreemptsCanvasHandler() throws {
        try withIsolatedEnvironment(disablePrefs: false) {
            let appDataDir = URL(
                fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"])
            )
            let prefsJson = """
            {
              "keymap_overrides": [
                {
                  "command": "ExportPsd",
                  "chord": {
                    "code": "Tab",
                    "cmd_or_ctrl": false,
                    "shift": false,
                    "alt": false
                  }
                }
              ]
            }
            """
            try Data(prefsJson.utf8).write(to: appDataDir.appendingPathComponent("preferences.json"))

            let model = StudioModel()
            defer { model.shutdown() }

            // 1. Long PSD warning list renders inside a height-bounded vertical NSScrollView accessory.
            let warnings = (0..<40).map { i in
                "Group 'FX \(i)' has watercolor fringe / paper texture (\(i) hidden child omitted)."
            }
            let alert = model.makePsdExportWarningAlert(warnings: warnings)
            XCTAssertFalse(alert.informativeText.contains("FX 39"))
            let scroll = try XCTUnwrap(alert.accessoryView as? NSScrollView)
            XCTAssertTrue(scroll.hasVerticalScroller)
            XCTAssertLessThanOrEqual(scroll.frame.height, 260.0)
            let textView = try XCTUnwrap(scroll.documentView as? NSTextView)
            XCTAssertTrue(textView.string.contains("FX 0"))
            XCTAssertTrue(textView.string.contains("FX 39"))

            // 2. Rebound plain `Tab` shortcut opens Export PSD instead of toggling immersive mode.
            var exportPanelRequests = 0
            model.onExportPsdPanelRequested = {
                exportPanelRequests += 1
            }
            XCTAssertFalse(model.isImmersive)
            let canvasView = MetalCanvasNSView(model: model)
            let tabEvent = try XCTUnwrap(NSEvent.keyEvent(
                with: .keyDown,
                location: .zero,
                modifierFlags: [],
                timestamp: 0,
                windowNumber: 0,
                context: nil,
                characters: "\t",
                charactersIgnoringModifiers: "\t",
                isARepeat: false,
                keyCode: 48
            ))
            canvasView.keyDown(with: tabEvent)
            XCTAssertEqual(exportPanelRequests, 1)
            XCTAssertFalse(model.isImmersive)
        }
    }

    func testVectorPressureDragUpdatesSnapshotAndBadgeLabel() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)

            XCTAssertEqual(CanvasOverlayView.vectorPressureBadgeText(0.75), "75%")
            XCTAssertEqual(CanvasOverlayView.vectorPressureBadgeText(1.5), "150%")
            XCTAssertTrue(MetalCanvasNSView.shouldSyncSnapshotOnMouseDown(tool: "vector_pressure"))
            XCTAssertTrue(MetalCanvasNSView.shouldSyncSnapshotOnDrag(tool: "vector_pressure"))

            model.addVectorLayer()
            model.selectTool("pen")
            saier_studio_pointer_begin(handle, 400, 300, 1.0, 10)
            saier_studio_pointer_move(handle, 560, 300, 1.0, 20)
            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: true)

            model.selectTool("vector_pressure")
            let target = try XCTUnwrap(model.snapshot.vectorControlPointsScreen.last, "expected vector anchor")
            XCTAssertEqual(target.count, 4)
            let startPressure = target[2]

            saier_studio_pointer_begin(handle, target[0], target[1], 1.0, 30)
            model.syncFromEngine(force: false)
            saier_studio_pointer_move(handle, target[0], target[1] - 40, 1.0, 40)
            model.syncFromEngine(force: false, refreshImages: false)

            let selectedDuringDrag = model.snapshot.vectorControlPointsScreen.first { $0.count == 4 && $0[3] > 0.5 }
            let dragged = try XCTUnwrap(selectedDuringDrag, "expected selected vector anchor during drag")
            XCTAssertGreaterThan(dragged[2], startPressure + 0.1)

            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: true)
        }
    }

    func testExportPsdShortcutPreemptsConflictingStaticMenuShortcuts() {
        let cmdShiftS = MacKeyChord(code: "s", cmd: true, shift: true, alt: false)
        XCTAssertNotNil(SaierMenuShortcuts.resolvedExportPsdShortcut(cmdShiftS))
        XCTAssertNil(
            SaierMenuShortcuts.resolvedStaticShortcut(
                code: "s",
                key: "s",
                modifiers: [.command, .shift],
                exportPsdShortcut: cmdShiftS
            )
        )
        XCTAssertNotNil(
            SaierMenuShortcuts.resolvedStaticShortcut(
                code: "e",
                key: "e",
                modifiers: [.command, .shift],
                exportPsdShortcut: cmdShiftS
            )
        )

        let cmdShiftE = MacKeyChord(code: "e", cmd: true, shift: true, alt: false)
        XCTAssertNil(
            SaierMenuShortcuts.resolvedStaticShortcut(
                code: "e",
                key: "e",
                modifiers: [.command, .shift],
                exportPsdShortcut: cmdShiftE
            )
        )
        XCTAssertNotNil(
            SaierMenuShortcuts.resolvedStaticShortcut(
                code: "s",
                key: "s",
                modifiers: [.command, .shift],
                exportPsdShortcut: cmdShiftE
            )
        )

        // KeyEquivalent equality also resolves punctuation / symbol chords.
        let cmdEquals = MacKeyChord(code: "equals", cmd: true, shift: false, alt: false)
        XCTAssertNil(
            SaierMenuShortcuts.resolvedStaticShortcut(
                code: "equals",
                key: "=",
                modifiers: [.command],
                exportPsdShortcut: cmdEquals
            )
        )
    }

    func testLegacySnapshotWithoutD20ExtensionAndParityFieldsDecodesCleanly() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)
            let cStr = try XCTUnwrap(saier_studio_copy_state_json(handle))
            defer { saier_studio_free_string(cStr) }
            let rawData = Data(String(cString: cStr).utf8)
            var dict = try XCTUnwrap(JSONSerialization.jsonObject(with: rawData) as? [String: Any])
            for key in [
                "plugin_errors",
                "plugins_dir",
                "components",
                "components_dir",
                "available_themes",
                "active_theme_canvas_backdrop",
            ] {
                dict.removeValue(forKey: key)
            }
            if var plugins = dict["plugins"] as? [[String: Any]] {
                for i in plugins.indices {
                    plugins[i].removeValue(forKey: "source")
                    plugins[i].removeValue(forKey: "install_path")
                    plugins[i].removeValue(forKey: "sha256")
                    plugins[i].removeValue(forKey: "theme_ids")
                    plugins[i].removeValue(forKey: "brush_count")
                    plugins[i].removeValue(forKey: "texture_count")
                    if var actions = plugins[i]["actions"] as? [[String: Any]] {
                        for j in actions.indices {
                            actions[j].removeValue(forKey: "category")
                            actions[j].removeValue(forKey: "params")
                        }
                        plugins[i]["actions"] = actions
                    }
                }
                dict["plugins"] = plugins
            }
            if var recent = dict["recent_artworks"] as? [[String: Any]] {
                for i in recent.indices {
                    recent[i].removeValue(forKey: "parent_dir")
                    recent[i].removeValue(forKey: "parent_exists")
                }
                dict["recent_artworks"] = recent
            }
            let legacyData = try JSONSerialization.data(withJSONObject: dict)
            let decoded = try JSONDecoder().decode(MacStudioSnapshot.self, from: legacyData)
            XCTAssertTrue(decoded.pluginErrors.isEmpty)
            XCTAssertTrue(decoded.components.isEmpty)
            XCTAssertTrue(decoded.availableThemes.isEmpty)
            XCTAssertNil(decoded.activeThemeCanvasBackdrop)
            XCTAssertTrue(decoded.plugins.allSatisfy { $0.source == "builtin" })
        }
    }

    func testExtensionInstallRunMacroThemeRollbackAndPersistAcrossRelaunch() throws {
        try withIsolatedEnvironment(disablePrefs: false) {
            let appDataDir = URL(
                fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"])
            )
            let starterURL = appDataDir.appendingPathComponent("starter.saierext")

            let model = StudioModel()
            model.exportStarterPlugin(to: starterURL.path)
            XCTAssertTrue(FileManager.default.fileExists(atPath: starterURL.path))

            model.installPluginFromPath(starterURL.path)
            XCTAssertTrue(model.snapshot.plugins.contains(where: {
                $0.id == "community.starter-pack" && $0.isUserInstalled
            }))
            XCTAssertTrue(model.snapshot.availableThemes.contains(where: {
                $0.id == "community_mist_slate"
            }))

            // Run parameterized built-in macro and verify single-step undo.
            let initialLayerCount = model.snapshot.layers.count
            model.runPluginAction(
                pluginId: "saier_workflow_macros",
                actionId: "setup_lineart_color_stack",
                params: ["shadow_opacity": 0.4]
            )
            XCTAssertEqual(model.snapshot.layers.count, initialLayerCount + 3)
            model.undo()
            XCTAssertEqual(model.snapshot.layers.count, initialLayerCount)

            // Select plugin theme, toggle plugin off across windows -> falls back cleanly and persists across relaunch.
            let registry = WorkspaceRegistry()
            let winA = UUID()
            let winB = UUID()
            let sibling = StudioModel()
            registry.register(id: winA, model: model)
            registry.register(id: winB, model: sibling)
            sibling.reloadPlugins()

            model.selectTheme("community_mist_slate")
            XCTAssertEqual(model.snapshot.activeThemeId, "community_mist_slate")
            registry.togglePluginEnabledAll("community.starter-pack")
            XCTAssertEqual(model.snapshot.activeThemeId, "saier_dark")
            XCTAssertEqual(
                sibling.snapshot.plugins.first(where: { $0.id == "community.starter-pack" })?.enabled,
                false,
                "sibling window must pick up persisted disabled_plugins on reload"
            )
            registry.unregister(id: winA)
            registry.unregister(id: winB)

            let reopened = StudioModel()
            defer { reopened.shutdown() }
            let ext = try XCTUnwrap(reopened.snapshot.plugins.first(where: {
                $0.id == "community.starter-pack"
            }))
            XCTAssertFalse(ext.enabled, "disabled plugin state must persist across relaunch")

            reopened.uninstallPlugin("community.starter-pack")
            XCTAssertFalse(reopened.snapshot.plugins.contains(where: {
                $0.id == "community.starter-pack"
            }))
        }
    }

    func testComponentLifecycleAndWinUIParityMethodsOnMac() throws {
        try withIsolatedEnvironment {
            let appDataDir = URL(
                fileURLWithPath: try XCTUnwrap(ProcessInfo.processInfo.environment["SAIER_APP_DATA_DIR"])
            )
            let v1 = appDataDir.appendingPathComponent("ff1")
            let v2 = appDataDir.appendingPathComponent("ff2")
            try Data("ff-v1".utf8).write(to: v1)
            try Data("ff-v2".utf8).write(to: v2)

            let model = StudioModel()
            defer { model.shutdown() }

            model.installComponentFromPath(componentId: "ffmpeg", path: v1.path, version: "7.0.0")
            model.installComponentFromPath(componentId: "ffmpeg", path: v2.path, version: "7.1.0")
            var ff = try XCTUnwrap(model.snapshot.components.first(where: { $0.id == "ffmpeg" }))
            XCTAssertEqual(ff.version, "7.1.0")
            XCTAssertTrue(ff.canRollback)

            model.rollbackComponent("ffmpeg")
            ff = try XCTUnwrap(model.snapshot.components.first(where: { $0.id == "ffmpeg" }))
            XCTAssertEqual(ff.version, "7.0.0")

            model.uninstallComponent("ffmpeg")
            ff = try XCTUnwrap(model.snapshot.components.first(where: { $0.id == "ffmpeg" }))
            XCTAssertFalse(ff.managed)

            // Verify origin/main parity methods & Navigator coordinate mapping helper.
            model.setToolStripSide("right")
            XCTAssertEqual(model.snapshot.workspaceLayout.toolStripSide, "right")
            model.setToolStripSide("left")
            XCTAssertEqual(model.snapshot.workspaceLayout.toolStripSide, "left")

            let oldFile = appDataDir.appendingPathComponent("old.saier")
            let newFile = appDataDir.appendingPathComponent("moved.saier")
            try Data("saier".utf8).write(to: newFile)
            model.saveProject(to: oldFile.path)
            try? FileManager.default.removeItem(at: oldFile)
            model.syncFromEngine(force: true)
            model.relocateRecentArtwork(oldPath: oldFile.path, newPath: newFile.path)
            XCTAssertTrue(model.snapshot.recentArtworks.contains(where: {
                $0.path == newFile.path && $0.exists
            }))

            let wBefore = model.snapshot.canvasWidth
            let hBefore = model.snapshot.canvasHeight
            model.resizeCanvas(width: 400, height: 200, anchorCenter: true)
            model.rotateCanvasDocument90Cw()
            XCTAssertEqual(model.snapshot.canvasWidth, 200)
            XCTAssertEqual(model.snapshot.canvasHeight, 400)
            model.undo()
            XCTAssertEqual(model.snapshot.canvasWidth, 400)
            XCTAssertEqual(model.snapshot.canvasHeight, 200)
            model.undo()
            XCTAssertEqual(model.snapshot.canvasWidth, wBefore)
            XCTAssertEqual(model.snapshot.canvasHeight, hBefore)

            // Navigator letterboxed fit coordinate mapping.
            let mapped = try XCTUnwrap(
                NavigatorPanelView.docPoint(
                    for: CGPoint(x: 100, y: 50),
                    in: CGSize(width: 200, height: 100),
                    canvasSize: CGSize(width: 1000, height: 1000)
                )
            )
            XCTAssertEqual(mapped.x, 500, accuracy: 0.5)
            XCTAssertEqual(mapped.y, 500, accuracy: 0.5)
            model.panToDocPoint(x: mapped.x, y: mapped.y)
        }
    }
}
