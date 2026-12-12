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
