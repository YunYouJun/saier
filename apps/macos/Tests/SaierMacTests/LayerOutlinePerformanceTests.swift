import AppKit
import CSaierStudioFFI
import Foundation
import SwiftUI
import XCTest
@testable import SaierMac

@MainActor
final class LayerOutlinePerformanceTests: XCTestCase {
    private func withIsolatedEnvironment(_ body: () throws -> Void) throws {
        let rootDir = FileManager.default.temporaryDirectory
            .appendingPathComponent("saier-swift-layer-perf-\(UUID().uuidString)")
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

    func testStrokeUpdatesOnlyActiveLayerThumbnailInO1() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            guard let handle = model.activeHandle else {
                XCTFail("Missing engine handle")
                return
            }

            // Add 4 extra raster layers so there are at least 6 layers total.
            for _ in 0..<4 {
                model.addRasterLayer()
            }
            model.resetView()
            XCTAssertGreaterThanOrEqual(model.layerListState.layers.count, 5)
            guard let activeLayer = model.layerListState.layers.first(where: { $0.isActive }) else {
                XCTFail("Missing active layer")
                return
            }

            let inactiveLayersBefore = model.layerListState.layers.filter { $0.id != activeLayer.id }
            let inactiveImagesBefore = Dictionary(
                uniqueKeysWithValues: inactiveLayersBefore.compactMap { layer in
                    model.layerListState.thumbnails[layer.id].map { (layer.id, $0) }
                }
            )
            let copyCountBefore = model.debugLayerThumbnailCopyCount

            let activeRevBefore = activeLayer.thumbnailRev
            let thumbsRevBefore = model.snapshot.thumbnailsRev

            // Paint a stroke right in the center of the 1200x800 viewport on the active layer only.
            saier_studio_pointer_begin(handle, 600, 400, 0.9, 10.0)
            saier_studio_pointer_move(handle, 660, 450, 0.9, 26.0)
            saier_studio_pointer_end(handle)
            model.syncFromEngine(force: false, refreshImages: true)

            let activeRevAfter = model.layerListState.layers.first(where: { $0.id == activeLayer.id })?.thumbnailRev ?? 0
            XCTAssertGreaterThan(model.snapshot.thumbnailsRev, thumbsRevBefore, "global thumbnailsRev should advance")
            XCTAssertGreaterThan(activeRevAfter, activeRevBefore, "active layer thumbnailRev should advance")

            let copiesAfterStroke = model.debugLayerThumbnailCopyCount - copyCountBefore
            XCTAssertEqual(
                copiesAfterStroke,
                1,
                "Painting on one layer must incrementally copy only that active layer's thumbnail"
            )

            // Every untouched layer must retain the exact same CGImage instance.
            for (layerId, prevImg) in inactiveImagesBefore {
                let currentImg = model.layerListState.thumbnails[layerId]
                XCTAssertTrue(
                    currentImg === prevImg,
                    "Untouched layer \(layerId) should reuse its cached CGImage instance"
                )
            }
        }
    }

    func testUnrelatedBrushAndColorChangesDoNotInvalidateLayerListState() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }

            let genBefore = model.layerListState.updateGeneration
            model.setBrushRadius(24.0)
            model.setBrushOpacity(0.65)
            model.setBrushHardness(0.5)
            model.setColorRGBA([0.8, 0.2, 0.3, 1.0])

            XCTAssertEqual(
                model.layerListState.updateGeneration,
                genBefore,
                "Unrelated brush/color edits must not dirty LayerListState"
            )

            guard let active = model.layerListState.layers.first(where: { $0.isActive }) else {
                XCTFail("Missing active layer")
                return
            }
            model.renameLayer(active.id, name: "Sketch Renamed")
            XCTAssertGreaterThan(model.layerListState.updateGeneration, genBefore)
        }
    }

    func testSystemFontsOmittedForNonTextLayersAndPopulatedForTextLayers() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }

            XCTAssertTrue(
                model.snapshot.systemFonts.isEmpty,
                "Non-text snapshots should omit system_fonts payload to keep JSON sync fast"
            )

            model.addTextLayer()
            XCTAssertFalse(
                model.resolvedSystemFonts.isEmpty,
                "Activating a text layer should populate cached system fonts"
            )
        }
    }

    func testCheckerboardPatternCacheReusesCachedTiles() {
        let darkA = CheckerboardPatternCache.cgImage(cellSize: 4, isDark: true)
        let darkB = CheckerboardPatternCache.cgImage(cellSize: 4, isDark: true)
        let lightA = CheckerboardPatternCache.cgImage(cellSize: 4, isDark: false)

        XCTAssertNotNil(darkA)
        XCTAssertTrue(darkA === darkB, "Repeated requests must reuse the exact cached CGImage tile")
        XCTAssertFalse(darkA === lightA, "Dark and light appearances must use distinct cached tiles")
    }

    func testNativeLayerOutlineFollowsMacHIGFocusAndSelectionRules() throws {
        try withIsolatedEnvironment {
            let model = StudioModel()
            defer { model.shutdown() }
            model.addRasterLayer()

            let view = NativeLayerOutlineView(
                state: model.layerListState,
                actions: LayerOutlineActions(
                    onSelect: { model.selectLayer($0) },
                    onToggleVisible: { model.setLayerVisible($0, visible: $1) },
                    onToggleGroupCollapsed: { model.toggleGroupCollapsed($0) },
                    onRename: { model.renameLayer($0, name: $1) },
                    onReorder: { model.reorderLayer(draggedId: $0, targetId: $1, placeAbove: $2) },
                    onDuplicate: { model.duplicateLayer($0) },
                    onMergeDown: { model.mergeLayerDown($0) },
                    onClear: { model.clearLayer($0) },
                    onDelete: { model.deleteLayer($0) }
                )
            )

            let hosting = NSHostingView(rootView: view)
            hosting.frame = NSRect(x: 0, y: 0, width: 260, height: 240)
            hosting.layoutSubtreeIfNeeded()

            @MainActor
            func findScrollView(in root: NSView) -> NSScrollView? {
                if let sv = root as? NSScrollView { return sv }
                for sub in root.subviews {
                    if let found = findScrollView(in: sub) { return found }
                }
                return nil
            }

            guard let scrollView = findScrollView(in: hosting),
                  let tableView = scrollView.documentView as? LayerOutlineTableView else {
                XCTFail("Expected NativeLayerOutlineView to host an NSScrollView with LayerOutlineTableView")
                return
            }

            XCTAssertEqual(scrollView.focusRingType, .none)
            XCTAssertEqual(tableView.focusRingType, .none)
            XCTAssertEqual(tableView.style, .inset)
            XCTAssertEqual(tableView.selectionHighlightStyle, .regular)
            XCTAssertEqual(tableView.numberOfRows, model.layerListState.layers.count)

            let expectedActiveRow = model.layerListState.layers.firstIndex(where: { $0.isActive })
            XCTAssertEqual(tableView.selectedRow, expectedActiveRow)
        }
    }
}
