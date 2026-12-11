import AppKit
import XCTest
@testable import SaierMac

@MainActor
final class UnsavedChangesPromptTests: XCTestCase {
    func testSingleDocumentQuitAlertMatchesMacOSHIGInChineseAndEnglish() {
        let zhAlert = UnsavedChangesPrompt.makeAlert(
            for: .quitSingle(title: "练习画布(1)", dirtyTabCount: 1),
            isZh: true
        )
        XCTAssertEqual(zhAlert.alertStyle, .informational)
        XCTAssertTrue(zhAlert.messageText.contains("练习画布(1)"))
        XCTAssertEqual(zhAlert.buttons.count, 3)

        // Button 0: Primary Save (Return)
        XCTAssertEqual(zhAlert.buttons[0].title, "保存")
        XCTAssertEqual(zhAlert.buttons[0].keyEquivalent, "\r")
        XCTAssertFalse(zhAlert.buttons[0].hasDestructiveAction)

        // Button 1: Destructive Don't Save (⌘⌫)
        XCTAssertEqual(zhAlert.buttons[1].title, "不保存")
        XCTAssertTrue(zhAlert.buttons[1].hasDestructiveAction)
        XCTAssertEqual(zhAlert.buttons[1].keyEquivalent, UnsavedChangesPrompt.deleteKeyEquivalent)
        XCTAssertEqual(zhAlert.buttons[1].keyEquivalentModifierMask, [.command])

        // Button 2: Cancel explicitly bound to Esc even in localized Chinese
        XCTAssertEqual(zhAlert.buttons[2].title, "取消")
        XCTAssertEqual(zhAlert.buttons[2].keyEquivalent, UnsavedChangesPrompt.escapeKeyEquivalent)
        XCTAssertFalse(zhAlert.buttons[2].hasDestructiveAction)

        let enAlert = UnsavedChangesPrompt.makeAlert(
            for: .closeWindow(title: "Sketch", dirtyTabCount: 1),
            isZh: false
        )
        XCTAssertEqual(enAlert.alertStyle, .informational)
        XCTAssertEqual(enAlert.buttons[0].title, "Save")
        XCTAssertEqual(enAlert.buttons[1].title, "Don't Save")
        XCTAssertTrue(enAlert.buttons[1].hasDestructiveAction)
        XCTAssertEqual(enAlert.buttons[2].title, "Cancel")
        XCTAssertEqual(enAlert.buttons[2].keyEquivalent, UnsavedChangesPrompt.escapeKeyEquivalent)
    }

    func testMultiTabWindowAlertUsesSaveAllPrimaryTitle() {
        let zhClose = UnsavedChangesPrompt.makeAlert(
            for: .closeWindow(title: "Canvas", dirtyTabCount: 3),
            isZh: true
        )
        XCTAssertEqual(zhClose.buttons[0].title, "全部保存")
        XCTAssertTrue(zhClose.messageText.contains("3"))

        let enQuit = UnsavedChangesPrompt.makeAlert(
            for: .quitSingle(title: "Canvas", dirtyTabCount: 2),
            isZh: false
        )
        XCTAssertEqual(enQuit.buttons[0].title, "Save All")
        XCTAssertTrue(enQuit.messageText.contains("2"))
    }

    func testMultiDocumentQuitAlertFollowsReviewChangesPattern() {
        let zhAlert = UnsavedChangesPrompt.makeMultiDocumentQuitAlert(documentCount: 4, isZh: true)
        XCTAssertEqual(zhAlert.alertStyle, .informational)
        XCTAssertTrue(zhAlert.messageText.contains("4"))
        XCTAssertEqual(zhAlert.buttons.count, 3)
        XCTAssertEqual(zhAlert.buttons[0].title, "检查更改…")
        XCTAssertEqual(zhAlert.buttons[0].keyEquivalent, "\r")
        XCTAssertEqual(zhAlert.buttons[1].title, "放弃更改")
        XCTAssertTrue(zhAlert.buttons[1].hasDestructiveAction)
        XCTAssertEqual(zhAlert.buttons[1].keyEquivalent, UnsavedChangesPrompt.deleteKeyEquivalent)
        XCTAssertEqual(zhAlert.buttons[1].keyEquivalentModifierMask, [.command])
        XCTAssertEqual(zhAlert.buttons[2].title, "取消")
        XCTAssertEqual(zhAlert.buttons[2].keyEquivalent, UnsavedChangesPrompt.escapeKeyEquivalent)

        let enAlert = UnsavedChangesPrompt.makeMultiDocumentQuitAlert(documentCount: 2, isZh: false)
        XCTAssertEqual(enAlert.buttons[0].title, "Review Changes…")
        XCTAssertEqual(enAlert.buttons[1].title, "Discard Changes")
        XCTAssertEqual(enAlert.buttons[2].title, "Cancel")
    }

    func testModalResponseMappingsMatchStackedButtonOrder() {
        XCTAssertEqual(UnsavedChangesPrompt.mapAction(.alertFirstButtonReturn), .save)
        XCTAssertEqual(UnsavedChangesPrompt.mapAction(.alertSecondButtonReturn), .dontSave)
        XCTAssertEqual(UnsavedChangesPrompt.mapAction(.alertThirdButtonReturn), .cancel)
        XCTAssertEqual(UnsavedChangesPrompt.mapAction(.cancel), .cancel)

        XCTAssertEqual(UnsavedChangesPrompt.mapMultiDocumentQuitAction(.alertFirstButtonReturn), .reviewChanges)
        XCTAssertEqual(UnsavedChangesPrompt.mapMultiDocumentQuitAction(.alertSecondButtonReturn), .discardChanges)
        XCTAssertEqual(UnsavedChangesPrompt.mapMultiDocumentQuitAction(.alertThirdButtonReturn), .cancel)
        XCTAssertEqual(UnsavedChangesPrompt.mapMultiDocumentQuitAction(.abort), .cancel)
    }

    func testResolvedNSAppearanceTracksThemeMode() {
        XCTAssertNil(StudioModel.resolvedNSAppearance(for: "system"))
        XCTAssertEqual(StudioModel.resolvedNSAppearance(for: "dark")?.name, .darkAqua)
        XCTAssertEqual(StudioModel.resolvedNSAppearance(for: "light")?.name, .aqua)
    }
}
