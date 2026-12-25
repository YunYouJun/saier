import AppKit
import Foundation
import Observation

struct RemoteNodeStatus: Decodable, Equatable, Sendable {
    let ok: Bool
    let protocolVersion: String
    let version: String
    let os: String
    let arch: String
    let gpuBackend: String
    let gpuAdapter: String
    let revision: UInt64
    let canvasWidth: UInt32
    let canvasHeight: UInt32
    let layerCount: Int
    let hasActiveProposal: Bool
    let activeProposalId: String?
    let projectPath: String?
    let trajectoryStrokeCount: Int

    enum CodingKeys: String, CodingKey {
        case ok
        case protocolVersion = "protocol"
        case version
        case os
        case arch
        case gpuBackend = "gpu_backend"
        case gpuAdapter = "gpu_adapter"
        case revision
        case canvasWidth = "canvas_width"
        case canvasHeight = "canvas_height"
        case layerCount = "layer_count"
        case hasActiveProposal = "has_active_proposal"
        case activeProposalId = "active_proposal_id"
        case projectPath = "project_path"
        case trajectoryStrokeCount = "trajectory_stroke_count"
    }
}

private struct RemoteNodeErrorPayload: Decodable {
    let error: String?
}

@Observable
@MainActor
final class RemoteHeadlessClient {
    static let shared = RemoteHeadlessClient()

    private static let endpointDefaultsKey = "saier.remoteHeadless.endpointURL"

    var endpointURL: String {
        didSet {
            UserDefaults.standard.set(endpointURL, forKey: Self.endpointDefaultsKey)
        }
    }

    var bearerToken: String
    var connected: Bool = false
    var isBusy: Bool = false
    var autoWatch: Bool = false {
        didSet {
            if autoWatch {
                startAutoWatch()
            } else {
                stopAutoWatch()
            }
        }
    }
    var status: RemoteNodeStatus?
    var previewImage: NSImage?
    var lastPreviewRevision: UInt64 = 0
    var statusMessage: String = ""
    var errorMessage: String?

    private var watchTask: Task<Void, Never>?

    private init() {
        let saved = UserDefaults.standard.string(forKey: Self.endpointDefaultsKey)?
            .trimmingCharacters(in: .whitespacesAndNewlines)
        self.endpointURL = (saved?.isEmpty == false ? saved! : "http://127.0.0.1:47393")
        self.bearerToken = ProcessInfo.processInfo.environment["SAIER_REMOTE_TOKEN"] ?? ""
    }

    private func normalizedBaseURL() -> URL? {
        var raw = endpointURL.trimmingCharacters(in: .whitespacesAndNewlines)
        while raw.hasSuffix("/") {
            raw.removeLast()
        }
        guard !raw.isEmpty, let url = URL(string: raw),
              let scheme = url.scheme?.lowercased(),
              scheme == "http" || scheme == "https"
        else {
            return nil
        }
        return url
    }

    private func makeRequest(path: String, method: String = "GET", contentType: String? = nil, body: Data? = nil) -> URLRequest? {
        guard let base = normalizedBaseURL(),
              let url = URL(string: base.absoluteString + path)
        else {
            return nil
        }
        var request = URLRequest(url: url, timeoutInterval: 20)
        request.httpMethod = method
        let token = bearerToken.trimmingCharacters(in: .whitespacesAndNewlines)
        if !token.isEmpty {
            request.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        }
        if let contentType {
            request.setValue(contentType, forHTTPHeaderField: "Content-Type")
        }
        request.httpBody = body
        return request
    }

    private func extractErrorMessage(data: Data, response: HTTPURLResponse) -> String {
        if let decoded = try? JSONDecoder().decode(RemoteNodeErrorPayload.self, from: data),
           let msg = decoded.error, !msg.isEmpty {
            return msg
        }
        return "HTTP \(response.statusCode)"
    }

    func disconnect() {
        autoWatch = false
        stopAutoWatch()
        connected = false
        status = nil
        previewImage = nil
        lastPreviewRevision = 0
        errorMessage = nil
        statusMessage = ""
    }

    func connectAndRefresh(isZh: Bool, forcePreview: Bool = false) async {
        guard let req = makeRequest(path: "/v1/status") else {
            errorMessage = L10n.pick(isZh, "无效的节点地址（需 http:// 或 https://）", "Invalid node URL (use http:// or https://)")
            return
        }
        isBusy = true
        defer { isBusy = false }
        errorMessage = nil

        do {
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse else {
                errorMessage = L10n.pick(isZh, "无效的服务响应", "Invalid server response")
                return
            }
            guard (200...299).contains(http.statusCode) else {
                connected = false
                errorMessage = extractErrorMessage(data: data, response: http)
                return
            }
            let decoded = try JSONDecoder().decode(RemoteNodeStatus.self, from: data)
            status = decoded
            connected = true
            statusMessage = L10n.pick(
                isZh,
                "已连接 \(decoded.os)/\(decoded.arch) · \(decoded.gpuBackend)",
                "Connected \(decoded.os)/\(decoded.arch) · \(decoded.gpuBackend)"
            )
            if forcePreview || previewImage == nil || decoded.revision != lastPreviewRevision {
                await fetchPreview(expectedRevision: decoded.revision, branch: decoded.hasActiveProposal ? "proposal" : "main")
            }
        } catch {
            connected = false
            errorMessage = error.localizedDescription
        }
    }

    private func fetchPreview(expectedRevision: UInt64, branch: String) async {
        guard let req = makeRequest(path: "/v1/preview?max_dim=512&branch=\(branch)") else { return }
        do {
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode),
                  let image = NSImage(data: data)
            else {
                return
            }
            previewImage = image
            if let revHeader = http.value(forHTTPHeaderField: "X-Saier-Revision"),
               let parsed = UInt64(revHeader) {
                lastPreviewRevision = parsed
            } else {
                lastPreviewRevision = expectedRevision
            }
        } catch {
            // Keep previous preview image on transient poll errors.
        }
    }

    func startAutoWatch() {
        watchTask?.cancel()
        watchTask = Task { [weak self] in
            while let self, !Task.isCancelled, self.autoWatch {
                if !self.isBusy {
                    await self.connectAndRefresh(isZh: Locale.preferredLanguages.first?.hasPrefix("zh") ?? true)
                }
                try? await Task.sleep(for: .milliseconds(1500))
            }
        }
    }

    func stopAutoWatch() {
        watchTask?.cancel()
        watchTask = nil
    }

    func pushActiveCanvas(model: StudioModel) async {
        let isZh = model.isZh
        guard let reqBase = makeRequest(path: "/v1/project", method: "POST", contentType: "application/octet-stream") else {
            errorMessage = L10n.pick(isZh, "无效的节点地址", "Invalid node URL")
            return
        }
        isBusy = true
        defer { isBusy = false }
        errorMessage = nil

        guard let exported = model.exportCloudSnapshot(includeTimelapse: false), exported.ok else {
            errorMessage = exportedErrorFallback(isZh: isZh)
            return
        }
        let stagingDir = URL(fileURLWithPath: exported.stagingDir)
        let stagingFile = URL(fileURLWithPath: exported.stagingPath)
        defer {
            try? FileManager.default.removeItem(at: stagingDir)
        }

        do {
            let bytes = try Data(contentsOf: stagingFile)
            var req = reqBase
            req.httpBody = bytes
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
                if let http = resp as? HTTPURLResponse {
                    errorMessage = extractErrorMessage(data: data, response: http)
                } else {
                    errorMessage = L10n.pick(isZh, "推送失败", "Push failed")
                }
                return
            }
            statusMessage = L10n.pick(isZh, "已推送当前画布到远端节点", "Pushed active canvas to remote node")
            await connectAndRefresh(isZh: isZh, forcePreview: true)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func pullRemoteCanvasToNewTab(model: StudioModel) async {
        let isZh = model.isZh
        guard let req = makeRequest(path: "/v1/project", method: "GET") else {
            errorMessage = L10n.pick(isZh, "无效的节点地址", "Invalid node URL")
            return
        }
        isBusy = true
        defer { isBusy = false }
        errorMessage = nil

        do {
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
                if let http = resp as? HTTPURLResponse {
                    errorMessage = extractErrorMessage(data: data, response: http)
                } else {
                    errorMessage = L10n.pick(isZh, "拉取失败", "Pull failed")
                }
                return
            }
            let tempURL = FileManager.default.temporaryDirectory
                .appendingPathComponent("saier-remote-\(UUID().uuidString).saier")
            try data.write(to: tempURL, options: .atomic)
            defer {
                try? FileManager.default.removeItem(at: tempURL)
            }
            let ok = model.openCloudProjectSnapshot(
                at: tempURL,
                title: L10n.pick(isZh, "远端无头工程.saier", "Remote Headless.saier"),
                openInNewTab: true
            )
            if ok {
                statusMessage = L10n.pick(isZh, "已拉取远端工程到新标签页", "Pulled remote project into new tab")
            } else {
                errorMessage = L10n.pick(isZh, "无法在新标签页打开远端工程", "Failed to open remote project in new tab")
            }
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    func acceptProposal(isZh: Bool) async {
        await sendProposalAction(path: "/v1/proposal/accept", isZh: isZh, okZh: "已采纳远端 Proposal", okEn: "Accepted remote proposal")
    }

    func discardProposal(isZh: Bool) async {
        await sendProposalAction(path: "/v1/proposal/discard", isZh: isZh, okZh: "已丢弃远端 Proposal", okEn: "Discarded remote proposal")
    }

    private func sendProposalAction(path: String, isZh: Bool, okZh: String, okEn: String) async {
        guard let req = makeRequest(path: path, method: "POST", contentType: "application/json", body: Data("{}".utf8)) else {
            return
        }
        isBusy = true
        defer { isBusy = false }
        errorMessage = nil

        do {
            let (data, resp) = try await URLSession.shared.data(for: req)
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
                if let http = resp as? HTTPURLResponse {
                    errorMessage = extractErrorMessage(data: data, response: http)
                }
                return
            }
            statusMessage = L10n.pick(isZh, okZh, okEn)
            await connectAndRefresh(isZh: isZh, forcePreview: true)
        } catch {
            errorMessage = error.localizedDescription
        }
    }

    private func exportedErrorFallback(isZh: Bool) -> String {
        L10n.pick(isZh, "导出当前画布快照失败", "Failed to export active canvas snapshot")
    }
}
