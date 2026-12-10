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
}
