import CSaierStudioFFI
import Foundation
import XCTest
@testable import SaierMac

@MainActor
final class ViewportSyncTests: XCTestCase {
    private func withIsolatedEnvironment(_ body: () throws -> Void) throws {
        let rootDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-swift-viewport-sync-\(UUID().uuidString)")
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

    func testInteractiveViewportNavigationSkipsJsonDecodeAndImageCopies() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            guard let handle = model.activeHandle else {
                XCTFail("Missing engine handle")
                return
            }

            let initialDecodes = model.debugSnapshotDecodeCount
            let initialImages = model.debugImageRefreshCount
            let initialZoom = model.viewportHud.zoom

            // Simulate 30 rapid trackpad pinch/pan/rotate events.
            for _ in 0..<10 {
                saier_studio_zoom_at(handle, 400, 300, 1.05)
                saier_studio_pan_by(handle, 6, -4)
                saier_studio_rotate_by(handle, 0.02)
            }

            // Frame-paced lightweight sync updates HUD with zero JSON decode or CGImage rebuild.
            let vp = model.syncViewportFromEngine(force: false)
            XCTAssertTrue(vp.changed)
            XCTAssertFalse(vp.hasOverlays)
            XCTAssertGreaterThan(model.viewportHud.zoom, initialZoom)
            XCTAssertGreaterThan(abs(model.viewportHud.rotationDeg), 5.0)

            model.syncFromEngine(force: false)
            XCTAssertEqual(model.debugSnapshotDecodeCount, initialDecodes)
            XCTAssertEqual(model.debugImageRefreshCount, initialImages)

            // Even an explicit force snapshot sync (e.g. gesture settle) must not re-copy unchanged images.
            model.syncFromEngine(force: true, refreshImages: true)
            XCTAssertEqual(model.debugSnapshotDecodeCount, initialDecodes + 1)
            XCTAssertEqual(model.debugImageRefreshCount, initialImages)
        }
    }

    func testSkippedImageRefreshRetriesOnNextSync() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            guard let handle = model.activeHandle else {
                XCTFail("Missing engine handle")
                return
            }

            // Paint a stroke directly via FFI so layer/navigator thumbnail revisions advance.
            saier_studio_pointer_begin(handle, 300, 200, 0.9, 10.0)
            saier_studio_pointer_move(handle, 340, 240, 0.9, 26.0)
            saier_studio_pointer_end(handle)

            let imagesBefore = model.debugImageRefreshCount
            let decodesBefore = model.debugSnapshotDecodeCount

            // Overlay-only sync skips image copies without marking image revisions consumed.
            model.syncFromEngine(force: true, refreshImages: false)
            XCTAssertEqual(model.debugSnapshotDecodeCount, decodesBefore + 1)
            XCTAssertEqual(model.debugImageRefreshCount, imagesBefore)

            // Next normal sync retries pending images without needing another JSON decode.
            model.syncFromEngine(force: false, refreshImages: true)
            XCTAssertEqual(model.debugSnapshotDecodeCount, decodesBefore + 1)
            XCTAssertGreaterThan(model.debugImageRefreshCount, imagesBefore)
        }
    }

    func testAssistantResetRotationPreservesViewAndDocumentState() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            let handle = try XCTUnwrap(model.activeHandle)
            saier_studio_zoom_at(handle, 400, 300, 1.4)
            saier_studio_pan_by(handle, 60, -40)
            model.rotateByDeg(37)
            model.toggleFlipHorizontal()
            let zoom = model.viewportHud.zoom
            let panX = model.viewportHud.panX
            let panY = model.viewportHud.panY
            let canUndo = model.snapshot.canUndo
            let tabs = model.snapshot.tabs
            XCTAssertEqual(model.viewportHud.rotationDeg, 37, accuracy: 0.01)
            XCTAssertTrue(model.viewportHud.flipH)

            let topic = try XCTUnwrap(OperationHelpTopic.search("画布旋转了，怎么回正").first)
            let execute = try XCTUnwrap(topic.execute)
            XCTAssertTrue(execute(model))
            XCTAssertEqual(model.viewportHud.rotationDeg, 0, accuracy: 0.01)
            XCTAssertEqual(model.viewportHud.zoom, zoom)
            XCTAssertEqual(model.viewportHud.panX, panX)
            XCTAssertEqual(model.viewportHud.panY, panY)
            XCTAssertTrue(model.viewportHud.flipH)
            XCTAssertEqual(model.snapshot.canUndo, canUndo)
            XCTAssertEqual(model.snapshot.tabs, tabs)
        }
    }

    func testTabSwitchWithIdenticalDimensionsRefreshesDocumentImagesAndViewport() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            guard let handle = model.activeHandle else {
                XCTFail("Missing engine handle")
                return
            }

            let w = model.snapshot.canvasWidth
            let h = model.snapshot.canvasHeight

            // Zoom tab 0 distinctly.
            saier_studio_zoom_at(handle, 400, 300, 2.0)
            _ = model.syncViewportFromEngine(force: false)
            let tab0Zoom = model.viewportHud.zoom

            // Create tab 1 with identical canvas dimensions.
            model.newDocumentTab(width: w, height: h)
            let tab1Zoom = model.viewportHud.zoom
            XCTAssertNotEqual(tab0Zoom, tab1Zoom, accuracy: 0.05)

            let imagesBeforeSwitch = model.debugImageRefreshCount
            model.switchDocumentTab(0)
            XCTAssertGreaterThan(
                model.debugImageRefreshCount,
                imagesBeforeSwitch,
                "Switching to an equal-sized tab must invalidate document-owned image caches"
            )
            XCTAssertEqual(model.viewportHud.zoom, tab0Zoom, accuracy: 0.01)
        }
    }

    func testViewportHudSanitizesNonFiniteInputs() {
        let hud = ViewportHudState()
        hud.update(zoom: .nan, rotationDeg: .infinity, panX: -.infinity, panY: .nan, flipH: true)
        XCTAssertEqual(hud.zoomPercent, 100)
        XCTAssertEqual(hud.rotationWholeDeg, 0)
        XCTAssertEqual(hud.panX, 0.0)
        XCTAssertEqual(hud.panY, 0.0)
        XCTAssertTrue(hud.flipH)
    }

    func testLegacySnapshotWithoutAdditiveSelectionFieldsDecodesCleanly() throws {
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
            var dict = try XCTUnwrap(
                JSONSerialization.jsonObject(with: rawData) as? [String: Any]
            )
            // Simulate an older FFI snapshot missing the new additive selection keys.
            dict.removeValue(forKey: "selection_op")
            dict.removeValue(forKey: "selection_drag_active")
            dict.removeValue(forKey: "selection_loops_screen")
            dict.removeValue(forKey: "active_lasso_preview_screen")
            dict.removeValue(forKey: "active_selection_preview_closed")
            dict.removeValue(forKey: "active_selection_drag_op")
            dict.removeValue(forKey: "active_selection_size_doc")
            dict["has_selection"] = true
            dict["selection_segments_screen"] = [[10.0, 10.0, 50.0, 10.0]]

            let legacyData = try JSONSerialization.data(withJSONObject: dict)
            let decoded = try JSONDecoder().decode(MacStudioSnapshot.self, from: legacyData)
            XCTAssertTrue(decoded.hasSelection)
            XCTAssertEqual(decoded.resolvedSelectionOp, "replace")
            XCTAssertFalse(decoded.isSelectionDragActive)
            XCTAssertTrue(decoded.resolvedSelectionLoopsScreen.isEmpty)
            XCTAssertEqual(decoded.selectionSegmentsScreen.count, 1)
            XCTAssertTrue(decoded.resolvedActiveLassoPreviewScreen.isEmpty)
            XCTAssertFalse(decoded.isActiveSelectionPreviewClosed)
        }
    }

    func testSelectionDragUpdatesLightweightOverlayWithoutFullSnapshotDecode() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            guard let handle = model.activeHandle else {
                XCTFail("Expected active studio handle")
                return
            }
            saier_studio_resize_viewport(handle, 1280, 800, 1280, 800)
            model.selectTool("select_rect")

            let decodesBefore = model.debugSnapshotDecodeCount
            saier_studio_pointer_begin(handle, 300, 220, 1.0, 10)
            XCTAssertTrue(model.syncSelectionOverlayFromEngine(force: false))
            XCTAssertTrue(model.selectionOverlay.selectionDragActive)

            saier_studio_pointer_move(handle, 480, 340, 1.0, 26)
            XCTAssertTrue(model.syncSelectionOverlayFromEngine(force: false))
            XCTAssertNotNil(model.selectionOverlay.activeRectPreviewScreen)
            XCTAssertEqual(
                model.debugSnapshotDecodeCount,
                decodesBefore,
                "Interactive selection drag must NOT decode full MacStudioSnapshot"
            )

            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: true)
            XCTAssertTrue(model.selectionOverlay.hasSelection)
            XCTAssertTrue(model.selectionOverlay.hasCommittedPath)
            XCTAssertFalse(model.selectionOverlay.selectionDragActive)
        }
    }
}
