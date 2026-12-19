import AppKit
import XCTest
@testable import SaierMac

final class OperationHelpTests: XCTestCase {
    func testSearchFindsSpecificOperationsInBothLanguages() {
        let examples = [
            ("画布旋转了，怎么回正？", "reset_rotation"),
            ("How do I straighten a crooked canvas?", "reset_rotation"),
            ("0°", "reset_rotation"),
            ("画布移出屏幕，怎么找回来？", "fit_to_window"),
            ("100％", "actual_pixels"),
            ("画布上的字反了", "mirror_view"),
            ("隐藏网格", "toggle_grid"),
            ("怎么导出 PSD？", "export_psd"),
        ]
        for (question, firstID) in examples {
            XCTAssertEqual(OperationHelpTopic.search(question).first?.id, firstID, question)
        }
        XCTAssertTrue(OperationHelpTopic.search("如何合并图层？").isEmpty)
    }

    func testDeepSeekResponseCanOnlySelectCatalogEntries() throws {
        let response = #"{"choices":[{"finish_reason":"stop","message":{"content":"{\"ids\":[\"delete_layer\",\"reset_rotation\",\"reset_rotation\",\"export_psd\",\"actual_pixels\",\"toggle_grid\"]}"}}]}"#
        let topics = try DeepSeekOperationLookup.topics(from: Data(response.utf8))
        XCTAssertEqual(topics.map(\.id), ["reset_rotation", "export_psd", "actual_pixels"])
        XCTAssertNil(topics[1].execute)
    }

    func testDeepSeekRejectsEmptyAndTruncatedReplies() {
        let empty = #"{"choices":[{"finish_reason":"stop","message":{"content":" "}}]}"#
        let truncated = #"{"choices":[{"finish_reason":"length","message":{"content":"{\"ids\":[\"reset_rotation\"]}"}}]}"#
        for response in [empty, truncated] {
            XCTAssertThrowsError(try DeepSeekOperationLookup.topics(from: Data(response.utf8))) { error in
                XCTAssertEqual(error as? DeepSeekOperationLookup.LookupError, .invalidResponse)
            }
        }
    }

    func testDeepSeekRequestUsesFlashAndKeepsCredentialOutOfPrompt() throws {
        let question = "画布歪了怎么弄回来？"
        let request = try DeepSeekOperationLookup.request(for: question, key: "test-key", isZh: true)
        let data = try XCTUnwrap(request.httpBody)
        let payload = try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
        let messages = try XCTUnwrap(payload["messages"] as? [[String: String]])
        XCTAssertEqual(request.url?.host, "api.deepseek.com")
        XCTAssertEqual(request.value(forHTTPHeaderField: "Authorization"), "Bearer test-key")
        XCTAssertEqual(payload["model"] as? String, "deepseek-flash")
        XCTAssertEqual(payload["thinking"] as? [String: String], ["type": "disabled"])
        XCTAssertEqual(messages.map { $0["role"] }, ["system", "user"])
        XCTAssertEqual(messages.last?["content"], question)
        XCTAssertTrue(messages.first?["content"]?.contains("reset_rotation") == true)
        XCTAssertFalse(String(decoding: data, as: UTF8.self).contains("test-key"))
    }
}

@MainActor
final class OperationIndexTests: XCTestCase {
    private var runs = 0

    @objc private func runCommand(_ sender: NSMenuItem) {
        runs += 1
    }

    private final class LazyMenu: NSObject, NSMenuDelegate {
        func menuNeedsUpdate(_ menu: NSMenu) {
            guard menu.items.isEmpty else { return }
            menu.addItem(withTitle: "New Adjustment", action: #selector(OperationIndexTests.runCommand(_:)), keyEquivalent: "")
        }
    }

    func testUnopenedMenuIsIndexed() {
        _ = NSApplication.shared
        let main = NSMenu()
        let menu = NSMenu(title: "Layer")
        let delegate = LazyMenu()
        menu.delegate = delegate
        main.addItem(withTitle: "Layer", action: nil, keyEquivalent: "").submenu = menu
        withExtendedLifetime(delegate) {
            XCTAssertEqual(OperationMenu.read(main).first?.path, ["Layer", "New Adjustment"])
        }
    }

    func testDynamicMenuLookupAndRevalidation() throws {
        _ = NSApplication.shared
        let main = NSMenu()
        func submenu(_ title: String, in parent: NSMenu) -> NSMenu {
            parent.autoenablesItems = false
            let item = parent.addItem(withTitle: title, action: nil, keyEquivalent: "")
            let child = NSMenu(title: title)
            child.autoenablesItems = false
            item.submenu = child
            return child
        }
        _ = submenu("图层", in: main)
        let layer = submenu("图层", in: main)
        let adjustments = submenu("新建调整图层", in: layer)
        let item = adjustments.addItem(withTitle: "色调曲线", action: #selector(runCommand(_:)), keyEquivalent: "m")
        item.target = self
        item.keyEquivalentModifierMask = [.command, .shift]
        let index = OperationIndex(commands: OperationMenu.read(main), shortcuts: [:])
        let command = try XCTUnwrap(index.search("曲线").first(where: { $0.command != nil })?.command)
        XCTAssertEqual(command.path, ["图层", "新建调整图层", "色调曲线"])
        XCTAssertEqual(index.search("cmd+shift+m").first?.command, command)
        XCTAssertTrue(command.perform(in: main))
        XCTAssertEqual(runs, 1)
        item.isEnabled = false
        XCTAssertFalse(command.perform(in: main))
        XCTAssertEqual(OperationMenu.read(main).first?.enabled, false)
        item.isEnabled = true
        item.title = "新功能"
        XCTAssertFalse(command.perform(in: main))
        XCTAssertEqual(runs, 1)
        XCTAssertEqual(OperationMenu.read(main).first?.path.last, "新功能")
    }

    func testRailToolsAndShortcutOverrides() {
        let index = OperationIndex(commands: [], shortcuts: ["eraser": "⌥E"])
        for tool in ToolDescriptor.railTools {
            for name in [tool.nameZh, tool.nameEn] {
                let topic = index.search(name).first
                XCTAssertEqual(topic?.id, "tool." + tool.id, name)
                XCTAssertNotNil(topic?.execute)
            }
        }
        XCTAssertEqual(index.search("⌥E").first?.id, "tool.eraser")
        XCTAssertNotEqual(index.search("E").first?.id, "tool.eraser")
        XCTAssertEqual(index.search("取色").first?.id, "tool.eyedropper")
        XCTAssertEqual(index.search("eyedroppr").first?.id, "tool.eyedropper")
    }

    func testRespectExplicitConstraints() {
        for query in ["画面斜了，别动我放大的那一块", "不是要画布居中，我只想把画面摆正", "只回正画面，不改变缩放和位置"] {
            XCTAssertEqual(OperationIndex.standard.search(query, suggestions: [.fitToWindow]).map(\.id), ["reset_rotation"])
        }
        XCTAssertTrue(OperationIndex.standard.search("帮我把网格画进图层", suggestions: [.grid]).isEmpty)
    }
}

final class OperationExperienceTests: XCTestCase {
    func testKeyboardSkipsDisabledAndWraps() {
        let disabled = OperationMenu(path: ["Edit", "Undo"], shortcut: "⌘Z", enabled: false)
        let index = OperationIndex(commands: [disabled], shortcuts: [:])
        let results = [OperationHelpTopic.grid] + index.search("⌘Z") + [.resetRotation]
        XCTAssertEqual(results.selection(from: nil)?.id, "toggle_grid")
        XCTAssertEqual(results.selection(from: "toggle_grid", moving: 1)?.id, "reset_rotation")
        XCTAssertEqual(results.selection(from: "toggle_grid", moving: -1)?.id, "reset_rotation")
        XCTAssertEqual(results.selection(from: "reset_rotation", moving: 1)?.id, "toggle_grid")
        XCTAssertNil(index.search("⌘Z").selection(from: nil))
        XCTAssertNil([OperationHelpTopic]().selection(from: nil))
    }

    func testRecentOperationsRespectCurrentAvailability() throws {
        let suite = "saier.recent.tests." + UUID().uuidString
        let defaults = try XCTUnwrap(UserDefaults(suiteName: suite))
        defer { defaults.removePersistentDomain(forName: suite) }
        let export = OperationMenu(path: ["File", "Export PNG…"], shortcut: "⇧⌘E", enabled: true)
        let disabled = OperationMenu(path: ["Edit", "Undo"], shortcut: "⌘Z", enabled: false)
        let index = OperationIndex(commands: [disabled, export], shortcuts: [:])
        for id in ["tool.pen", "reset_rotation", export.id, "missing", disabled.id, "tool.pen"] {
            RecentOperations.record(id, in: defaults)
        }
        let ids = RecentOperations.read(from: defaults)
        XCTAssertEqual(ids.count, 5)
        XCTAssertEqual(index.recent(ids).map(\.id), ["tool.pen", "export_png", "reset_rotation"])
        for tool in ToolDescriptor.railTools {
            RecentOperations.record("tool." + tool.id, in: defaults)
        }
        XCTAssertEqual(RecentOperations.read(from: defaults).count, 10)
        XCTAssertEqual(index.recent(RecentOperations.read(from: defaults)).count, 4)
    }

    func testDestructiveMenuConfirmation() {
        for title in ["删除当前图层", "清空当前图层", "向下合并图层", "Delete Layer", "Clear Selection", "Merge Down", "Crop to Selection"] {
            XCTAssertTrue(OperationMenu(path: ["Layer", title], shortcut: "", enabled: true).requiresConfirmation, title)
        }
        for title in ["新建栅格图层", "撤销", "New Group", "Export PNG…"] {
            XCTAssertFalse(OperationMenu(path: ["Layer", title], shortcut: "", enabled: true).requiresConfirmation, title)
        }
    }
}
