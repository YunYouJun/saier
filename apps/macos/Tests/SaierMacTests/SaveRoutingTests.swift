import Foundation
import XCTest
@testable import SaierMac

@MainActor
final class SaveRoutingTests: XCTestCase {
    private func withIsolatedEnvironment(_ body: (URL, URL) throws -> Void) throws {
        let rootDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-swift-save-routing-\(UUID().uuidString)")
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

        try body(rootDir, appDataDir)
    }

    func testPendingSavePanelSavesOriginatingTabAfterTabSwitch() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            let model = StudioModel()
            defer { model.shutdown() }

            // Tab 0 starts clean; dirty it with a new layer.
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            guard let tab0Id = model.snapshot.tabs.first?.id else {
                XCTFail("Missing initial tab")
                return
            }
            XCTAssertTrue(model.snapshot.tabs[0].dirty)

            // Create and dirty Tab 1, then switch back to Tab 0 so Tab 0 is active when Save As starts.
            model.newDocumentTab(width: 256, height: 256)
            XCTAssertEqual(model.snapshot.tabs.count, 2)
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            guard let tab1Id = model.snapshot.tabs.last?.id, tab1Id != tab0Id else {
                XCTFail("Missing second tab")
                return
            }
            XCTAssertTrue(model.snapshot.tabs[1].dirty)

            model.switchDocumentTab(0)
            XCTAssertTrue(model.snapshot.tabs[0].active)

            var pendingComplete: (@MainActor (URL) -> Void)?
            var callbackResult: (Bool, Set<String>)?
            model.panelPresenter = { _, _, onComplete in
                pendingComplete = onComplete
            }

            // Open Save As panel while Tab 0 is active, then switch to Tab 1 before the panel completes.
            model.saveProjectAsPanel(avoidingDestinations: []) { ok, keys in
                callbackResult = (ok, keys)
            }
            XCTAssertNotNil(pendingComplete)

            model.switchDocumentTab(1)
            XCTAssertTrue(model.snapshot.tabs[1].active)

            let saveDest = tmpDir.appendingPathComponent("tab0-saved.saier")
            pendingComplete?(saveDest)

            XCTAssertEqual(callbackResult?.0, true)
            XCTAssertTrue(FileManager.default.fileExists(atPath: saveDest.path))

            // Originating Tab 0 was saved and marked clean; newly active Tab 1 remains dirty & active.
            let tab0After = try XCTUnwrap(model.snapshot.tabs.first(where: { $0.id == tab0Id }))
            let tab1After = try XCTUnwrap(model.snapshot.tabs.first(where: { $0.id == tab1Id }))
            XCTAssertFalse(tab0After.dirty)
            XCTAssertTrue(tab1After.dirty)
            XCTAssertTrue(tab1After.active)
        }
    }

    func testPendingSavePanelAbortsWhenSameTabDocumentIsReplaced() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            let model = StudioModel()
            defer { model.shutdown() }

            // Create a replacement project on disk first, then reset back to a clean untitled Tab 0.
            let replacementPath = tmpDir.appendingPathComponent("replacement.saier")
            XCTAssertTrue(model.dispatch(["type": "new_canvas", "width": 128, "height": 128]))
            XCTAssertTrue(model.dispatch(["type": "save_project_as", "path": replacementPath.path]))
            XCTAssertTrue(model.dispatch(["type": "new_canvas", "width": 256, "height": 256]))

            let origTab = try XCTUnwrap(model.snapshot.tabs.first)
            XCTAssertFalse(origTab.dirty)

            var pendingComplete: (@MainActor (URL) -> Void)?
            var callbackResult: (Bool, Set<String>)?
            model.panelPresenter = { _, _, onComplete in
                pendingComplete = onComplete
            }

            // Start Save As for the clean document in Tab 0.
            model.saveProjectAsPanel(avoidingDestinations: []) { ok, keys in
                callbackResult = (ok, keys)
            }
            XCTAssertNotNil(pendingComplete)

            // Simulate a native Open Files event replacing the clean document in the SAME tab (same tab id, new generation).
            model.openProjectSafely(path: replacementPath.path)
            let replacedTab = try XCTUnwrap(model.snapshot.tabs.first)
            XCTAssertEqual(replacedTab.id, origTab.id)
            XCTAssertNotEqual(replacedTab.documentGeneration, origTab.documentGeneration)

            let saveDest = tmpDir.appendingPathComponent("should-not-write.saier")
            pendingComplete?(saveDest)

            XCTAssertEqual(callbackResult?.0, false)
            XCTAssertFalse(FileManager.default.fileExists(atPath: saveDest.path))
        }
    }

    func testRejectedSaveAsOnCleanTabReturnsFalse() throws {
        try withIsolatedEnvironment { _, appDataDir in
            let model = StudioModel()
            defer { model.shutdown() }

            let cleanTab = try XCTUnwrap(model.snapshot.tabs.first)
            XCTAssertFalse(cleanTab.dirty)

            var pendingComplete: (@MainActor (URL) -> Void)?
            var callbackResult: (Bool, Set<String>)?
            model.panelPresenter = { _, _, onComplete in
                pendingComplete = onComplete
            }

            model.saveProjectAsPanel(avoidingDestinations: []) { ok, keys in
                callbackResult = (ok, keys)
            }
            XCTAssertNotNil(pendingComplete)

            let forbiddenDest = appDataDir
                .appendingPathComponent("autosaves")
                .appendingPathComponent("blocked.saier")
            pendingComplete?(forbiddenDest)

            XCTAssertEqual(callbackResult?.0, false)
            XCTAssertFalse(FileManager.default.fileExists(atPath: forbiddenDest.path))
        }
    }
}
