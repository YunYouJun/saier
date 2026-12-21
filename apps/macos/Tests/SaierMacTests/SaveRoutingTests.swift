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

    func testCancelledSecondWindowKeepsBothDrafts() throws {
        try withIsolatedEnvironment { _, dataDir in
            let registry = WorkspaceRegistry()
            defer { registry.shutdownAll() }
            let models = [StudioModel(), StudioModel()]
            for model in models {
                registry.register(id: UUID(), model: model)
                XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            }
            registry.flushAutosaveAllDirtySync()
            let drafts = dataDir.appendingPathComponent("autosaves")
            func files() throws -> Set<String> {
                Set(try FileManager.default.contentsOfDirectory(atPath: drafts.path)
                    .filter { $0.hasSuffix(".saier") })
            }
            let before = try files()
            XCTAssertEqual(before.count, 2)
            let delegate = AppDelegate()
            delegate.registry = registry
            var replies: [Bool] = []
            delegate.replyToTermination = { replies.append($0) }
            var choices: [UnsavedChangesPrompt.Action] = [.dontSave, .cancel, .dontSave, .dontSave]
            delegate.presentTerminationPrompt = { _, _, _, reply in
                XCTAssertEqual(try? files(), before)
                reply(choices.removeFirst())
            }
            delegate.reviewDirtyModelsForTermination(models, usedDestinations: [])
            XCTAssertEqual(replies, [false])
            XCTAssertEqual(try files(), before)
            delegate.reviewDirtyModelsForTermination(models, usedDestinations: [])
            XCTAssertEqual(replies, [false, true])
            registry.flushAutosaveAllDirtySync()
            XCTAssertTrue(try files().isEmpty)
        }
    }

    func testWorkspaceAutosavePollingAndDiscardOnTermination() throws {
        try withIsolatedEnvironment { _, dataDir in
            let registry = WorkspaceRegistry()
            defer { registry.shutdownAll() }
            let first = StudioModel()
            let second = StudioModel()
            for model in [first, second] {
                registry.register(id: UUID(), model: model)
                XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            }
            registry.requestAutosaveAllDirty()
            first.syncFromEngine(force: true)
            XCTAssertTrue(first.snapshot.autosaveInFlight)
            drainMainRunLoop(until: { !first.snapshot.autosaveInFlight })
            XCTAssertFalse(first.snapshot.autosaveInFlight)
            first.discardOwnedAutosaves()
            registry.flushAutosaveAllDirtySync()
            let files = try FileManager.default.contentsOfDirectory(
                at: dataDir.appendingPathComponent("autosaves"), includingPropertiesForKeys: nil
            )
            XCTAssertEqual(files.filter { $0.pathExtension == "saier" }.count, 1)
            second.discardOwnedAutosaves()
        }
    }

    func testAutosaveCompatibilityAndRecovery() throws {
        try withIsolatedEnvironment { _, dataDir in
            let legacy = try JSONDecoder().decode(MacStudioSnapshot.self, from: JSONEncoder().encode(MacStudioSnapshot()))
            XCTAssertTrue(legacy.recoveryItems.isEmpty)
            XCTAssertFalse(legacy.autosaveInFlight)

            let model = StudioModel()
            defer { model.shutdown() }
            let drafts = dataDir.appendingPathComponent("autosaves")
            func bundles() throws -> [URL] {
                try FileManager.default.contentsOfDirectory(at: drafts, includingPropertiesForKeys: nil)
                    .filter { $0.pathExtension == "saier" }
            }
            model.newCanvas(width: 96, height: 64)
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            model.requestAutosaveIfDirty()
            model.syncFromEngine(force: true)
            XCTAssertTrue(model.snapshot.autosaveInFlight)
            model.flushAutosaveSync()
            XCTAssertFalse(model.snapshot.autosaveInFlight)
            XCTAssertEqual(try bundles().count, 1)
            model.discardOwnedAutosaves()
            model.flushAutosaveSync()
            XCTAssertTrue(try bundles().isEmpty)
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            model.flushAutosaveSync()
            let source = try XCTUnwrap(bundles().first)
            for i in 1...4 {
                try FileManager.default.copyItem(at: source, to: drafts.appendingPathComponent("session-0-\(i).saier"))
            }
            model.discardOwnedAutosaves()
            unsetenv("SAIER_DISABLE_PREFS")
            let recovery = StudioModel()
            defer { recovery.shutdown() }
            let items = recovery.snapshot.recoveryItems
            guard items.count == 4 else { return XCTFail("Expected four recovery items") }
            recovery.restoreRecoveryItem(id: items[0].id)
            XCTAssertNil(recovery.autosaveRecoveryError)
            XCTAssertEqual(recovery.snapshot.canvasWidth, 96)
            recovery.discardRecoveryItem(id: items[1].id)
            XCTAssertEqual(recovery.snapshot.recoveryItems.count, 2)
            recovery.restoreAllRecoveryItems()
            XCTAssertEqual(recovery.snapshot.tabs.count, 3)
            XCTAssertTrue(recovery.snapshot.recoveryItems.isEmpty)
            recovery.discardOwnedAutosaves()
            XCTAssertTrue(try bundles().isEmpty)
        }
    }

    func testOpeningProjectsKeepsExistingTabsAndFocusesAnAlreadyOpenProject() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            let writer = StudioModel()
            defer { writer.shutdown() }
            let first = tmpDir.appendingPathComponent("first.saier")
            let second = tmpDir.appendingPathComponent("second.saier")
            writer.newCanvas(width: 96, height: 64)
            XCTAssertTrue(writer.dispatch(["type": "save_project_as", "path": first.path]))
            writer.newCanvas(width: 128, height: 80)
            XCTAssertTrue(writer.dispatch(["type": "save_project_as", "path": second.path]))

            let model = StudioModel()
            defer { model.shutdown() }
            model.openDocumentURLs([first])
            XCTAssertEqual(model.snapshot.tabs.count, 1)
            let firstID = try XCTUnwrap(model.snapshot.tabs.first?.id)
            XCTAssertEqual(model.snapshot.currentProjectPath, first.path)
            model.openDocumentURLs([second])
            guard model.snapshot.tabs.count == 2 else {
                return XCTFail("Opening a second project should keep the first tab")
            }
            XCTAssertEqual(model.snapshot.canvasWidth, 128)
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))

            model.openDocumentURLs([first])
            XCTAssertEqual(model.snapshot.tabs.count, 2)
            XCTAssertEqual(model.snapshot.tabs.first(where: \.active)?.id, firstID)
            XCTAssertEqual(model.snapshot.canvasWidth, 96)
            XCTAssertTrue(model.snapshot.tabs.contains { $0.title == "second" && $0.dirty })

            let damaged = tmpDir.appendingPathComponent("damaged.saier")
            try Data("invalid project".utf8).write(to: damaged)
            model.openDocumentURLs([damaged])
            XCTAssertEqual(model.snapshot.tabs.count, 2)
            XCTAssertEqual(model.snapshot.currentProjectPath, first.path)

            let image = tmpDir.appendingPathComponent("reference.png")
            XCTAssertTrue(writer.dispatch(["type": "export_png_to", "path": image.path]))
            model.openDocumentURLs([image])
            XCTAssertEqual(model.snapshot.tabs.count, 3)
            XCTAssertEqual(model.snapshot.tabs.first(where: \.active)?.title, "reference")
            XCTAssertEqual(model.snapshot.canvasWidth, 128)
        }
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
            model.openDocumentURLs([replacementPath])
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

    func testExternalConflictSnapshotAndResolutionCommands() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            let projPath = tmpDir.appendingPathComponent("shared.saier")

            // Create initial project via writer1.
            let writer1 = StudioModel()
            defer { writer1.shutdown() }
            XCTAssertTrue(writer1.dispatch(["type": "new_canvas", "width": 128, "height": 128]))
            XCTAssertTrue(writer1.dispatch(["type": "save_project_as", "path": projPath.path]))

            // Open in model under test.
            let model = StudioModel()
            defer { model.shutdown() }
            XCTAssertTrue(model.dispatch(["type": "load_project_from", "path": projPath.path]))
            XCTAssertNil(model.snapshot.externalConflictPath)

            // Modify on disk via writer1.
            XCTAssertTrue(writer1.dispatch(["type": "add_raster_layer"]))
            XCTAssertTrue(writer1.dispatch(["type": "save_project"]))

            // Focus check surfaces external conflict path in SwiftUI snapshot.
            model.checkExternalFileChanges()
            XCTAssertEqual(
                URL(fileURLWithPath: try XCTUnwrap(model.snapshot.externalConflictPath)).lastPathComponent,
                "shared.saier"
            )

            // Save conflict copy clears conflict and switches currentProjectPath to the new copy.
            XCTAssertTrue(model.dispatch(["type": "add_vector_layer"]))
            model.resolveConflictSaveCopy()
            XCTAssertNil(model.snapshot.externalConflictPath)
            let copyPath = try XCTUnwrap(model.snapshot.currentProjectPath)
            XCTAssertTrue(copyPath.contains(" (conflict "))
            XCTAssertTrue(FileManager.default.fileExists(atPath: copyPath))
        }
    }

    func testSyncLibraryFolderRoundtripAcrossTwoModels() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            let syncDir = tmpDir.appendingPathComponent("CloudDrive/SaierLibrary")
            try FileManager.default.createDirectory(at: syncDir, withIntermediateDirectories: true)

            let modelA = StudioModel()
            defer { modelA.shutdown() }
            modelA.setSyncLibraryDir(syncDir.path)
            XCTAssertEqual(modelA.snapshot.syncLibraryDir, syncDir.path)

            // Create a custom brush preset, user swatch, and keymap on Device A.
            XCTAssertTrue(modelA.dispatch(["type": "save_custom_brush_preset"]))
            let brushId = try XCTUnwrap(modelA.snapshot.activeCustomPresetId)
            XCTAssertTrue(modelA.dispatch(["type": "add_user_swatch", "rgba": [0.9, 0.25, 0.3, 1.0]]))
            modelA.setKeymapPreset("csp")

            // Point a second model to the same shared library directory and verify convergence.
            let modelB = StudioModel()
            defer { modelB.shutdown() }
            modelB.setSyncLibraryDir(syncDir.path)
            modelB.syncLibraryNow()

            XCTAssertEqual(modelB.snapshot.syncLibraryDir, syncDir.path)
            XCTAssertTrue(modelB.snapshot.customPresets.contains(where: { $0.id == brushId }))
            XCTAssertEqual(modelB.snapshot.keymapPreset, "csp")
            XCTAssertTrue(
                modelB.snapshot.userSwatches.contains(where: { rgba in
                    rgba.count == 4 && abs(rgba[0] - 0.9) < 0.01 && abs(rgba[1] - 0.25) < 0.01
                })
            )
        }
    }

    func testCloudCoordinatorInspectsLocalAndLegacyICloudStubs() throws {
        let tmpDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-cloud-inspect-\(UUID().uuidString)")
        try FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmpDir) }

        let coordinator = LiveCloudDocumentCoordinator()

        let localFile = tmpDir.appendingPathComponent("local.saier")
        try Data("sqlite".utf8).write(to: localFile)
        XCTAssertEqual(coordinator.inspect(localFile), .local(localFile))
        XCTAssertEqual(coordinator.logicalExtension(for: localFile), "saier")

        // Evicted legacy `.name.saier.icloud` stub opened directly or via logical path.
        let stubOnly = tmpDir.appendingPathComponent(".sketch.saier.icloud")
        let logicalSketch = tmpDir.appendingPathComponent("sketch.saier")
        try Data("stub".utf8).write(to: stubOnly)
        XCTAssertEqual(
            coordinator.inspect(stubOnly),
            .evictedStub(stubURL: stubOnly, logicalURL: logicalSketch)
        )
        XCTAssertEqual(
            coordinator.inspect(logicalSketch),
            .evictedStub(stubURL: stubOnly, logicalURL: logicalSketch)
        )
        XCTAssertEqual(coordinator.logicalExtension(for: stubOnly), "saier")

        // Malformed `.icloud` / `..icloud` names must not be parsed as hidden traversal targets.
        XCTAssertNil(LiveCloudDocumentCoordinator.parseLegacyICloudStub(url: tmpDir.appendingPathComponent(".icloud")))
        XCTAssertNil(LiveCloudDocumentCoordinator.parseLegacyICloudStub(url: tmpDir.appendingPathComponent("..icloud")))
        XCTAssertNil(LiveCloudDocumentCoordinator.parseLegacyICloudStub(url: tmpDir.appendingPathComponent("...icloud")))

        // Coordinated read of a local file returns on background queue.
        let exp = expectation(description: "coordinated local read")
        let resultBox = SendableBox<Result<CoordinatedReadPayload, Error>?>(nil)
        _ = coordinator.coordinateRead(for: .local(localFile)) { res in
            resultBox.set(res)
            exp.fulfill()
        }
        wait(for: [exp], timeout: 3.0)
        let payload = try resultBox.get()?.get()
        XCTAssertEqual(payload?.logicalURL, localFile)
        XCTAssertNil(payload?.stagedURL)
    }

    func testEvictedCloudDocumentHydratesAsynchronouslyAndRespectsCancelAndDirtyTab() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            // 1. Create a real `.saier` file to supply upon simulated iCloud materialization.
            let cloudProj = tmpDir.appendingPathComponent("evicted_canvas.saier")
            let writer = StudioModel()
            defer { writer.shutdown() }
            XCTAssertTrue(writer.dispatch(["type": "new_canvas", "width": 320, "height": 240]))
            XCTAssertTrue(writer.dispatch(["type": "save_project_as", "path": cloudProj.path]))

            let stubURL = tmpDir.appendingPathComponent(".evicted_canvas.saier.icloud")
            try Data("stub".utf8).write(to: stubURL)

            let mock = MockCloudDocumentCoordinator(delegate: LiveCloudDocumentCoordinator())
            mock.stubbedEvictedLogical[stubURL.path] = cloudProj
            mock.stubbedEvictedLogical[cloudProj.path] = cloudProj

            let model = StudioModel()
            defer { model.shutdown() }
            model.cloudCoordinator = mock
            XCTAssertTrue(model.dispatch(["type": "new_canvas", "width": 512, "height": 512]))

            // 2. Open evicted stub: canvas must NOT switch until coordination completes.
            model.openDocumentURLs([stubURL])
            XCTAssertEqual(model.cloudTransferStatus?.displayName, "evicted_canvas.saier")
            XCTAssertEqual(model.cloudTransferStatus?.kind, .downloadingDocument)
            XCTAssertEqual(model.snapshot.canvasWidth, 512)

            // Complete first coordination with staged snapshot -> canvas loads 320x240 project
            // and binds currentProjectPath to logical path.
            let stagedURL1 = try mock.makeStagedCopy(from: cloudProj, tmpDir: tmpDir)
            mock.completePendingRead(with: .success(CoordinatedReadPayload(logicalURL: cloudProj, stagedURL: stagedURL1)))
            drainMainRunLoop(until: { model.cloudTransferStatus == nil && model.snapshot.canvasWidth == 320 })
            XCTAssertEqual(model.snapshot.canvasWidth, 320)
            XCTAssertEqual(model.snapshot.canvasHeight, 240)
            XCTAssertEqual(model.snapshot.currentProjectPath, cloudProj.path)
            XCTAssertFalse(FileManager.default.fileExists(atPath: stagedURL1.path))

            // 3. Cancel in-flight download -> status clears and late completion is ignored.
            XCTAssertTrue(model.dispatch(["type": "new_canvas", "width": 640, "height": 480]))
            model.openDocumentURLs([stubURL])
            XCTAssertNotNil(model.cloudTransferStatus)
            model.cancelCloudTransfer()
            XCTAssertNil(model.cloudTransferStatus)
            XCTAssertEqual(mock.cancelCount, 1)
            let stagedURL2 = try mock.makeStagedCopy(from: cloudProj, tmpDir: tmpDir)
            mock.completePendingRead(with: .success(CoordinatedReadPayload(logicalURL: cloudProj, stagedURL: stagedURL2)))
            drainMainRunLoop(seconds: 0.08)
            XCTAssertEqual(model.snapshot.canvasWidth, 640)
            XCTAssertFalse(FileManager.default.fileExists(atPath: stagedURL2.path))

            // 4. If tab becomes dirty while downloading, completion opens into a NEW tab instead of overwriting.
            model.openDocumentURLs([stubURL])
            let tabsBefore = model.snapshot.tabs.count
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            XCTAssertTrue(model.snapshot.hasUnsavedChanges)
            let stagedURL3 = try mock.makeStagedCopy(from: cloudProj, tmpDir: tmpDir)
            mock.completePendingRead(with: .success(CoordinatedReadPayload(logicalURL: cloudProj, stagedURL: stagedURL3)))
            drainMainRunLoop(until: { model.cloudTransferStatus == nil && model.snapshot.tabs.count == tabsBefore + 1 })
            XCTAssertEqual(model.snapshot.tabs.count, tabsBefore + 1)
            XCTAssertEqual(model.snapshot.canvasWidth, 320)
        }
    }

    func testCloudLibraryHydrationTriggersSyncLibraryRefresh() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            // Prepare remote device replica in an isolated staging dir FIRST so `syncDir` only has an evicted stub.
            let prepDir = tmpDir.appendingPathComponent("PrepRemoteLib")
            let syncDir = tmpDir.appendingPathComponent("iCloudDrive/SaierLibrary")
            let stubDir = syncDir.appendingPathComponent("devices/dev-remote-ipad")
            try FileManager.default.createDirectory(at: stubDir, withIntermediateDirectories: true)

            let modelA = StudioModel()
            defer { modelA.shutdown() }
            modelA.setSyncLibraryDir(prepDir.path)
            XCTAssertTrue(modelA.dispatch(["type": "save_custom_brush_preset"]))
            let brushId = try XCTUnwrap(modelA.snapshot.activeCustomPresetId)

            // Copy remote replica into an unreachable staging location and place an evicted stub in syncDir.
            let deviceEntries = try FileManager.default.contentsOfDirectory(
                at: prepDir.appendingPathComponent("devices"),
                includingPropertiesForKeys: nil
            )
            let remoteJsonSrc = try XCTUnwrap(deviceEntries.first).appendingPathComponent("brushes.v1.json")
            let remoteJsonDest = stubDir.appendingPathComponent("brushes.v1.json")
            try Data("stub".utf8).write(to: stubDir.appendingPathComponent(".brushes.v1.json.icloud"))

            let mock = MockCloudDocumentCoordinator(delegate: LiveCloudDocumentCoordinator())
            mock.onLibraryHydrate = { dir in
                if dir.path == syncDir.path, !FileManager.default.fileExists(atPath: remoteJsonDest.path) {
                    try? FileManager.default.copyItem(at: remoteJsonSrc, to: remoteJsonDest)
                    return 1
                }
                return 0
            }
            mock.libraryHydrateDelay = 0.03

            let modelB = StudioModel()
            defer { modelB.shutdown() }
            modelB.cloudCoordinator = mock
            modelB.setSyncLibraryDir(syncDir.path)

            // Brush must NOT exist synchronously before mock hydration materializes `brushes.v1.json`.
            XCTAssertFalse(modelB.snapshot.customPresets.contains(where: { $0.id == brushId }))

            drainMainRunLoop(until: {
                modelB.snapshot.customPresets.contains(where: { $0.id == brushId })
            })
            XCTAssertTrue(modelB.snapshot.customPresets.contains(where: { $0.id == brushId }))
            XCTAssertGreaterThanOrEqual(mock.libraryHydrateCalls, 1)
        }
    }

    func testCoordinatedSaveAndMultiFileDropCancellation() throws {
        try withIsolatedEnvironment { tmpDir, _ in
            let cloudProj = tmpDir.appendingPathComponent("coordinated_save.saier")
            let writer = StudioModel()
            defer { writer.shutdown() }
            XCTAssertTrue(writer.dispatch(["type": "new_canvas", "width": 200, "height": 200]))
            XCTAssertTrue(writer.dispatch(["type": "save_project_as", "path": cloudProj.path]))

            let mock = MockCloudDocumentCoordinator(delegate: LiveCloudDocumentCoordinator())
            mock.stubbedCoordinatedPaths.insert(cloudProj.path)

            let model = StudioModel()
            defer { model.shutdown() }
            model.cloudCoordinator = mock

            XCTAssertTrue(model.dispatch(["type": "load_project_from", "path": cloudProj.path]))
            XCTAssertTrue(model.dispatch(["type": "add_raster_layer"]))
            XCTAssertTrue(model.snapshot.hasUnsavedChanges)

            // Asynchronous coordinated save writes via `NSFileCoordinator` path and marks tab clean.
            let saveBox = SendableBox<Bool?>(nil)
            model.saveProject { ok in
                saveBox.set(ok)
            }
            XCTAssertGreaterThanOrEqual(mock.coordinateWriteCalls, 1)
            drainMainRunLoop(until: { saveBox.get() != nil })
            XCTAssertEqual(saveBox.get(), true)
            XCTAssertFalse(model.snapshot.hasUnsavedChanges)
            XCTAssertEqual(model.snapshot.currentProjectPath, cloudProj.path)

            // Multi-file drop where items require coordination tracks every request through cancellation.
            let dropA = tmpDir.appendingPathComponent("dropA.saier")
            let dropB = tmpDir.appendingPathComponent("dropB.saier")
            try FileManager.default.copyItem(at: cloudProj, to: dropA)
            try FileManager.default.copyItem(at: cloudProj, to: dropB)
            mock.stubbedEvictedLogical[dropA.path] = dropA
            mock.stubbedEvictedLogical[dropB.path] = dropB

            let tabsBefore = model.snapshot.tabs.count
            model.handleDroppedURLs([dropA, dropB])
            XCTAssertEqual(mock.pendingReadCount, 2)
            model.cancelCloudTransfer()
            XCTAssertEqual(mock.cancelCount, 2)

            // Late completions for either dropped file must be ignored.
            mock.completePendingRead(with: .success(CoordinatedReadPayload(logicalURL: dropA, stagedURL: nil)))
            mock.completePendingRead(with: .success(CoordinatedReadPayload(logicalURL: dropB, stagedURL: nil)))
            drainMainRunLoop(seconds: 0.08)
            XCTAssertEqual(model.snapshot.tabs.count, tabsBefore)
        }
    }

    private func drainMainRunLoop(seconds: TimeInterval = 0.2) {
        let deadline = Date().addingTimeInterval(seconds)
        while Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
    }

    func testM12_05BrushAssetsCompactPanelAndLegacySnapshotDecoding() throws {
        // 1. Verify backward-compatible decoding when new M12-05 keys are omitted.
        let legacyPresetJson = Data(#"{"id":"legacy-1","name":"Legacy Pen","radius":4.0,"opacity":0.85}"#.utf8)
        let decodedPreset = try JSONDecoder().decode(MacCustomBrushPreset.self, from: legacyPresetJson)
        XCTAssertEqual(decodedPreset.id, "legacy-1")
        XCTAssertNil(decodedPreset.group)
        XCTAssertEqual(decodedPreset.sortOrder, 0)
        XCTAssertFalse(decodedPreset.binaryMode)

        var baseSnap = MacStudioSnapshot()
        baseSnap.customPresets = [decodedPreset]
        baseSnap.workspaceLayout = .defaultLayout
        let baseData = try JSONEncoder().encode(baseSnap)
        var rawObj = try XCTUnwrap(JSONSerialization.jsonObject(with: baseData) as? [String: Any])
        rawObj.removeValue(forKey: "custom_textures")
        rawObj.removeValue(forKey: "active_custom_texture_id")
        rawObj.removeValue(forKey: "sai2_compact_brush_panel")
        rawObj.removeValue(forKey: "brush_shelf_tabs")
        rawObj.removeValue(forKey: "brush_shelf_slots")
        rawObj.removeValue(forKey: "color_wheel_style")
        var layoutObj = try XCTUnwrap(rawObj["workspace_layout"] as? [String: Any])
        layoutObj.removeValue(forKey: "brush_shelf_height")
        rawObj["workspace_layout"] = layoutObj
        let legacySnapData = try JSONSerialization.data(withJSONObject: rawObj)
        let decodedSnap = try JSONDecoder().decode(MacStudioSnapshot.self, from: legacySnapData)
        XCTAssertNil(decodedSnap.customTextures)
        XCTAssertNil(decodedSnap.activeCustomTextureId)
        XCTAssertNil(decodedSnap.sai2CompactBrushPanel)
        XCTAssertNil(decodedSnap.brushShelfTabs)
        XCTAssertNil(decodedSnap.brushShelfSlots)
        XCTAssertNil(decodedSnap.workspaceLayout.brushShelfHeight)
        XCTAssertEqual(decodedSnap.workspaceLayout.resolvedBrushShelfHeight, 128)
        XCTAssertNil(decodedSnap.colorWheelStyle)
        XCTAssertEqual(decodedSnap.resolvedColorWheelStyle, "sai2_square")
        XCTAssertEqual(decodedSnap.customPresets.first?.id, "legacy-1")

        // 2. Verify full FFI roundtrip for SAI2 compact panel, duplicate, group, reorder & reset.
        try withIsolatedEnvironment { tmpDir, _ in
            let model = StudioModel()
            defer { model.shutdown() }

            model.setSai2CompactBrushPanel(true)
            XCTAssertEqual(model.snapshot.sai2CompactBrushPanel, true)

            model.saveCustomBrushPreset()
            let firstId = try XCTUnwrap(model.snapshot.activeCustomPresetId)
            model.duplicateCustomBrushPreset(firstId)
            let secondId = try XCTUnwrap(model.snapshot.activeCustomPresetId)
            XCTAssertNotEqual(firstId, secondId)
            XCTAssertEqual(model.snapshot.customPresets.count, 2)

            model.reorderCustomBrushPreset(secondId, delta: -1)
            model.setCustomBrushPresetGroup(secondId, group: "Lineart")
            XCTAssertEqual(model.snapshot.customPresets.first?.id, secondId)
            XCTAssertEqual(model.snapshot.customPresets.first?.group, "Lineart")
            XCTAssertEqual(model.snapshot.customPresets.first?.sortOrder, 0)

            let savedRadius = try XCTUnwrap(model.snapshot.customPresets.first?.radius)
            model.setBrushRadius(42.0)
            model.resetActiveBrushToDefault()
            XCTAssertLessThan(abs(model.snapshot.brushRadius - savedRadius), 0.001)

            let exportUrl = tmpDir.appendingPathComponent("roundtrip.saierbrush")
            model.exportBrushPackageToPath(exportUrl.path)
            XCTAssertTrue(FileManager.default.fileExists(atPath: exportUrl.path))

            // 3. Verify brush shelf height & sparse slot roundtrip.
            model.setBrushShelfHeight(196.0)
            XCTAssertLessThan(abs(model.snapshot.workspaceLayout.resolvedBrushShelfHeight - 196.0), 0.1)
            model.moveBrushShelfSlot(tab: "classic", fromSlot: 0, toSlot: 9)
            let movedClassic = try XCTUnwrap(model.snapshot.brushShelfSlots?["classic"])
            XCTAssertNil(movedClassic[0])
            model.insertBrushShelfBlankSlot(tab: "classic", slot: 1)
            let insertedClassic = try XCTUnwrap(model.snapshot.brushShelfSlots?["classic"])
            XCTAssertNil(insertedClassic[1])
            model.compactBrushShelfTab("classic")
            model.resetBrushShelfTab("classic")
            model.saveCustomBrushPresetAtSlot(6)
            let customSlots = try XCTUnwrap(model.snapshot.brushShelfSlots?["custom"])
            XCTAssertEqual(customSlots.count, 7)
            XCTAssertEqual(customSlots[6], model.snapshot.activeCustomPresetId)

            // 4. Verify dynamic brush shelf tabs & quick-add FFI roundtrip.
            let defaultTabCount = model.snapshot.brushShelfTabs?.count ?? 0
            model.createBrushShelfTab("My Favs")
            let createdTabs = try XCTUnwrap(model.snapshot.brushShelfTabs)
            XCTAssertEqual(createdTabs.count, defaultTabCount + 1)
            let newTab = try XCTUnwrap(createdTabs.last)
            XCTAssertEqual(newTab.name, "My Favs")

            model.renameBrushShelfTab(newTab.id, name: "Favorites")
            XCTAssertEqual(model.snapshot.brushShelfTabs?.first(where: { $0.id == newTab.id })?.name, "Favorites")

            model.reorderBrushShelfTab(newTab.id, delta: -1)
            XCTAssertEqual(model.snapshot.brushShelfTabs?[createdTabs.count - 2].id, newTab.id)

            model.addBrushToShelfTab(tab: newTab.id, brushRef: "builtin:sai_gpen", slot: nil)
            let activeCustomId = try XCTUnwrap(model.snapshot.activeCustomPresetId)
            model.addBrushToShelfTab(tab: newTab.id, brushRef: "custom:\(activeCustomId)", slot: 2)
            let favSlots = try XCTUnwrap(model.snapshot.brushShelfSlots?[newTab.id])
            XCTAssertEqual(favSlots[0], "builtin:sai_gpen")
            XCTAssertEqual(favSlots[2], "custom:\(activeCustomId)")

            model.removeBrushFromShelfTab(tab: newTab.id, slot: 0)
            XCTAssertNil(model.snapshot.brushShelfSlots?[newTab.id]?[0])
            XCTAssertTrue(model.snapshot.customPresets.contains(where: { $0.id == activeCustomId }))

            model.deleteBrushShelfTab(newTab.id)
            XCTAssertFalse(model.snapshot.brushShelfTabs?.contains(where: { $0.id == newTab.id }) ?? false)

            model.renameBrushShelfTab("classic", name: "Renamed Classic")
            model.resetAllBrushShelfTabs()
            XCTAssertEqual(model.snapshot.brushShelfTabs?.first?.id, "classic")
            XCTAssertNotEqual(model.snapshot.brushShelfTabs?.first?.name, "Renamed Classic")
            XCTAssertTrue(model.snapshot.customPresets.contains(where: { $0.id == activeCustomId }))
        }
    }

    private func drainMainRunLoop(timeout: TimeInterval = 2.0, until condition: () -> Bool) {
        let deadline = Date().addingTimeInterval(timeout)
        while !condition() && Date() < deadline {
            RunLoop.main.run(mode: .default, before: Date().addingTimeInterval(0.01))
        }
    }
}

private final class SendableBox<T>: @unchecked Sendable {
    private let lock = NSLock()
    private var value: T

    init(_ value: T) {
        self.value = value
    }

    func set(_ newValue: T) {
        lock.withLock { value = newValue }
    }

    func get() -> T {
        lock.withLock { value }
    }
}

private final class MockNoopPresenterToken: CloudFilePresenterToken, @unchecked Sendable {
    func stop() {}
}

private final class MockCloudDocumentCoordinator: CloudDocumentCoordinating, @unchecked Sendable {
    private let delegate: LiveCloudDocumentCoordinator
    private let lock = NSLock()

    var stubbedEvictedLogical: [String: URL] = [:]
    var stubbedCoordinatedPaths: Set<String> = []
    var libraryHydrateDelay: TimeInterval = 0.0
    var onLibraryHydrate: (@Sendable (URL) -> Int)?
    private(set) var libraryHydrateCalls: Int = 0
    private(set) var coordinateWriteCalls: Int = 0
    private(set) var cancelCount: Int = 0
    private var pendingCompletions: [@Sendable (Result<CoordinatedReadPayload, Error>) -> Void] = []

    var pendingReadCount: Int {
        lock.withLock { pendingCompletions.count }
    }

    init(delegate: LiveCloudDocumentCoordinator) {
        self.delegate = delegate
    }

    func makeStagedCopy(from src: URL, tmpDir: URL) throws -> URL {
        let dir = tmpDir.appendingPathComponent("stage-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let dest = dir.appendingPathComponent("project.saier")
        try FileManager.default.copyItem(at: src, to: dest)
        return dest
    }

    func inspect(_ url: URL) -> CloudItemState {
        let (evictedLogical, isCoord) = lock.withLock {
            (stubbedEvictedLogical[url.path], stubbedCoordinatedPaths.contains(url.path))
        }
        if let logical = evictedLogical {
            let stubURL = URL(fileURLWithPath: url.path)
            return .evictedStub(stubURL: stubURL, logicalURL: logical)
        }
        if isCoord {
            return .ubiquitousLocal(url)
        }
        return delegate.inspect(url)
    }

    func logicalExtension(for url: URL) -> String {
        inspect(url).logicalURL.pathExtension.lowercased()
    }

    func coordinateRead(
        for state: CloudItemState,
        completion: @escaping @Sendable (Result<CoordinatedReadPayload, Error>) -> Void
    ) -> CloudCoordinateCancellable {
        let token = CloudCoordinateCancellable { [weak self] in
            self?.lock.withLock {
                self?.cancelCount += 1
            }
        }
        lock.withLock {
            pendingCompletions.append(completion)
        }
        return token
    }

    func completePendingRead(with result: Result<CoordinatedReadPayload, Error>) {
        let handler: (@Sendable (Result<CoordinatedReadPayload, Error>) -> Void)? = lock.withLock {
            pendingCompletions.isEmpty ? nil : pendingCompletions.removeFirst()
        }
        handler?(result)
    }

    func coordinateWrite(
        to destURL: URL,
        presenter: (any CloudFilePresenterToken)?,
        writer: @escaping @Sendable (URL) -> Result<Data, Error>,
        completion: @escaping @Sendable (Result<Data, Error>) -> Void
    ) -> CloudCoordinateCancellable {
        lock.withLock { coordinateWriteCalls += 1 }
        let token = CloudCoordinateCancellable()
        DispatchQueue.global(qos: .userInitiated).async {
            if token.isCancelled {
                completion(.failure(CancellationError()))
                return
            }
            completion(writer(destURL))
        }
        return token
    }

    func hydrateUbiquitousLibrary(
        in directoryURL: URL,
        completion: @escaping @Sendable (Int) -> Void
    ) -> CloudCoordinateCancellable {
        let (delay, hook) = lock.withLock { () -> (TimeInterval, (@Sendable (URL) -> Int)?) in
            libraryHydrateCalls += 1
            return (libraryHydrateDelay, onLibraryHydrate)
        }
        let token = CloudCoordinateCancellable()
        DispatchQueue.global(qos: .userInitiated).asyncAfter(deadline: .now() + delay) {
            if !token.isCancelled {
                let hydrated = hook?(directoryURL) ?? 0
                completion(hydrated)
            }
        }
        return token
    }

    func makeFilePresenter(
        for url: URL,
        watchSubitems: Bool,
        onChange: @escaping @Sendable () -> Void
    ) -> any CloudFilePresenterToken {
        MockNoopPresenterToken()
    }
}
