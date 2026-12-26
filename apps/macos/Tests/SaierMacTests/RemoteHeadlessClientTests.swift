import AppKit
import Foundation
import XCTest
@testable import SaierMac

@MainActor
final class RemoteHeadlessClientTests: XCTestCase {
    @MainActor
    private final class Node {
        var proposalId = "proposal/alpha"
        var revision: UInt64 = 17
        var previewRevision: String? = "17"
        var preview: Data
        var onPreview: (() -> Void)?
        var actions: [URLRequest] = []
        var conflict = false

        init() throws {
            let image = try XCTUnwrap(NSBitmapImageRep(
                bitmapDataPlanes: nil, pixelsWide: 2, pixelsHigh: 2,
                bitsPerSample: 8, samplesPerPixel: 4, hasAlpha: true, isPlanar: false,
                colorSpaceName: .deviceRGB, bytesPerRow: 0, bitsPerPixel: 0
            ))
            preview = try XCTUnwrap(image.representation(using: .png, properties: [:]))
        }

        func respond(_ request: URLRequest) async throws -> (Data, URLResponse) {
            let url = try XCTUnwrap(request.url)
            var headers: [String: String] = [:]
            var code = 200
            let data: Data
            switch url.path {
            case "/v1/status":
                data = try JSONSerialization.data(withJSONObject: [
                    "ok": true, "protocol": "saier.remote-headless.v1",
                    "version": "test", "os": "linux", "arch": "x86_64",
                    "gpu_backend": "cpu", "gpu_adapter": "none", "revision": revision,
                    "canvas_width": 96, "canvas_height": 80, "layer_count": 1,
                    "has_active_proposal": !proposalId.isEmpty, "active_proposal_id": proposalId,
                    "trajectory_stroke_count": 0,
                ])
            case "/v1/preview":
                onPreview?()
                headers["X-Saier-Revision"] = previewRevision
                data = preview
            case "/v1/proposal/accept", "/v1/proposal/discard":
                actions.append(request)
                if conflict {
                    code = 409
                    data = Data(#"{"error":"Refresh the preview"}"#.utf8)
                } else {
                    proposalId = ""
                    revision += 1
                    previewRevision = String(revision)
                    data = Data("{}".utf8)
                }
            default:
                throw URLError(.badURL)
            }
            return (data, try XCTUnwrap(HTTPURLResponse(
                url: url, statusCode: code, httpVersion: "HTTP/1.1", headerFields: headers
            )))
        }
    }

    private func makeClient(_ node: Node) -> RemoteHeadlessClient {
        let defaults = UserDefaults(suiteName: "saier.remote.tests.\(UUID().uuidString)")!
        return RemoteHeadlessClient(defaults: defaults, send: node.respond)
    }

    func testAcceptAndDiscardSendOnlyTheDisplayedProposalAndRevision() async throws {
        for accept in [true, false] {
            let node = try Node()
            let client = makeClient(node)
            await client.connectAndRefresh(isZh: false)
            XCTAssertNotNil(client.previewImage)
            let review = try XCTUnwrap(client.reviewedProposal)
            if accept {
                await client.acceptProposal(review, isZh: false)
            } else {
                await client.discardProposal(review, isZh: false)
            }
            await client.acceptProposal(review, isZh: false)
            XCTAssertEqual(node.actions.count, 1)
            let request = try XCTUnwrap(node.actions.first)
            XCTAssertEqual(request.url?.path, accept ? "/v1/proposal/accept" : "/v1/proposal/discard")
            let body = try XCTUnwrap(request.httpBody)
            let json = try XCTUnwrap(JSONSerialization.jsonObject(with: body) as? [String: Any])
            XCTAssertEqual(Set(json.keys), ["proposal_id", "expected_revision"])
            XCTAssertEqual(json["proposal_id"] as? String, "proposal/alpha")
            XCTAssertEqual(json["expected_revision"] as? UInt64, 17)
            XCTAssertNil(client.reviewedProposal)
        }
    }

    func testUnverifiedOrChangedPreviewsInvalidateEarlierActions() async throws {
        let node = try Node()
        let client = makeClient(node)
        await client.connectAndRefresh(isZh: false)
        let original = try XCTUnwrap(client.reviewedProposal)
        node.proposalId = "proposal/beta"
        for header in ["18", nil, "invalid"] {
            node.previewRevision = header
            await client.connectAndRefresh(isZh: false, forcePreview: true)
            XCTAssertNil(client.reviewedProposal)
            XCTAssertNil(client.previewImage)
        }
        node.previewRevision = "17"
        await client.connectAndRefresh(isZh: false)
        let current = try XCTUnwrap(client.reviewedProposal)
        await client.discardProposal(original, isZh: false)
        XCTAssertTrue(node.actions.isEmpty)
        node.conflict = true
        await client.acceptProposal(current, isZh: true)
        XCTAssertEqual(client.errorMessage, "Refresh the preview")
        XCTAssertNil(client.reviewedProposal)
        node.preview = Data()
        await client.connectAndRefresh(isZh: false)
        XCTAssertNil(client.reviewedProposal)
    }

    func testConnectionChangeDuringPreviewDoesNotRestoreAnOldReview() async throws {
        let node = try Node()
        let client = makeClient(node)
        await client.connectAndRefresh(isZh: false)
        let original = try XCTUnwrap(client.reviewedProposal)
        node.onPreview = { [weak client] in client?.bearerToken = UUID().uuidString }
        await client.connectAndRefresh(isZh: false, forcePreview: true)
        XCTAssertFalse(client.connected)
        XCTAssertNil(client.reviewedProposal)
        XCTAssertNil(client.status)
        node.onPreview = nil
        await client.connectAndRefresh(isZh: false)
        XCTAssertNotNil(client.reviewedProposal)
        await client.acceptProposal(original, isZh: false)
        XCTAssertTrue(node.actions.isEmpty)
        client.disconnect()
        XCTAssertNil(client.reviewedProposal)
    }
}
