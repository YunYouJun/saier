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
}
