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

/// Identity of a proposal whose preview was decoded at the advertised revision.
struct RemoteProposalReview: Encodable, Equatable, Sendable {
    let proposalId: String
    let expectedRevision: UInt64
    let connectionGeneration: Int

    enum CodingKeys: String, CodingKey {
        case proposalId = "proposal_id"
        case expectedRevision = "expected_revision"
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
            guard endpointURL != oldValue else { return }
            disconnect()
            defaults.set(endpointURL, forKey: Self.endpointDefaultsKey)
        }
    }

    var bearerToken: String {
        didSet {
            if bearerToken != oldValue { disconnect() }
        }
    }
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
    private(set) var status: RemoteNodeStatus?
    private(set) var previewImage: NSImage?
    private(set) var reviewedProposal: RemoteProposalReview?
    var statusMessage: String = ""
    var errorMessage: String?

    private var watchTask: Task<Void, Never>?

    private let defaults: UserDefaults
    private let send: @MainActor (URLRequest) async throws -> (Data, URLResponse)
    private var connectionGeneration = 0

    init(
        defaults: UserDefaults = .standard,
        send: @escaping @MainActor (URLRequest) async throws -> (Data, URLResponse) = {
            try await URLSession.shared.data(for: $0)
        }
    ) {
        self.defaults = defaults
        self.send = send
        let saved = defaults.string(forKey: Self.endpointDefaultsKey)?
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
        var request = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData, timeoutInterval: 20)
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

    private func clearPreview() {
        previewImage = nil
        reviewedProposal = nil
    }

    func disconnect() {
        connectionGeneration += 1
        autoWatch = false
        connected = false
        status = nil
        clearPreview()
        errorMessage = nil
        statusMessage = ""
    }

    func connectAndRefresh(isZh: Bool, forcePreview: Bool = false) async {
        guard !isBusy else { return }
        isBusy = true
        defer { isBusy = false }
        await refresh(isZh: isZh, forcePreview: forcePreview)
    }

    private func refresh(isZh: Bool, forcePreview: Bool) async {
        guard let req = makeRequest(path: "/v1/status") else {
            errorMessage = L10n.pick(isZh, "无效的节点地址（需 http:// 或 https://）", "Invalid node URL (use http:// or https://)")
            return
        }
        let generation = connectionGeneration
        errorMessage = nil
        do {
            let (data, resp) = try await send(req)
            guard generation == connectionGeneration else { return }
            guard let http = resp as? HTTPURLResponse else { throw URLError(.badServerResponse) }
            guard (200...299).contains(http.statusCode) else {
                connected = false
                clearPreview()
                errorMessage = extractErrorMessage(data: data, response: http)
                return
            }
            let decoded = try JSONDecoder().decode(RemoteNodeStatus.self, from: data)
            let needsPreview = forcePreview || previewImage == nil || status?.revision != decoded.revision
                || status?.activeProposalId != decoded.activeProposalId || status?.hasActiveProposal != decoded.hasActiveProposal
            status = decoded
            connected = true
            statusMessage = L10n.pick(
                isZh,
                "已连接 \(decoded.os)/\(decoded.arch) · \(decoded.gpuBackend)",
                "Connected \(decoded.os)/\(decoded.arch) · \(decoded.gpuBackend)"
            )
            guard needsPreview else { return }

            clearPreview()
            let branch = decoded.hasActiveProposal ? "proposal" : "main"
            guard let previewRequest = makeRequest(path: "/v1/preview?max_dim=512&branch=\(branch)") else { return }
            let (png, response) = try await send(previewRequest)
            guard generation == connectionGeneration else { return }
            guard let http = response as? HTTPURLResponse, (200...299).contains(http.statusCode),
                  let header = http.value(forHTTPHeaderField: "X-Saier-Revision"),
                  UInt64(header) == decoded.revision,
                  let image = NSImage(data: png), image.isValid
            else {
                errorMessage = L10n.pick(isZh, "远端预览已变化或不可用，请刷新后重试。", "Remote preview changed or is unavailable. Refresh and try again.")
                return
            }
            previewImage = image
            if decoded.hasActiveProposal, let id = decoded.activeProposalId,
               !id.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
                reviewedProposal = RemoteProposalReview(
                    proposalId: id, expectedRevision: decoded.revision, connectionGeneration: generation
                )
            }
        } catch {
            guard generation == connectionGeneration else { return }
            connected = false
            clearPreview()
            errorMessage = error.localizedDescription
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
        guard !isBusy else { return }
        let generation = connectionGeneration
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
            clearPreview()
            var req = reqBase
            req.httpBody = bytes
            let (data, resp) = try await send(req)
            guard generation == connectionGeneration else { return }
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
                if let http = resp as? HTTPURLResponse {
                    errorMessage = extractErrorMessage(data: data, response: http)
                } else {
                    errorMessage = L10n.pick(isZh, "推送失败", "Push failed")
                }
                return
            }
            statusMessage = L10n.pick(isZh, "已推送当前画布到远端节点", "Pushed active canvas to remote node")
            await refresh(isZh: isZh, forcePreview: true)
        } catch {
            guard generation == connectionGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    func pullRemoteCanvasToNewTab(model: StudioModel) async {
        guard !isBusy else { return }
        let generation = connectionGeneration
        let isZh = model.isZh
        guard let req = makeRequest(path: "/v1/project", method: "GET") else {
            errorMessage = L10n.pick(isZh, "无效的节点地址", "Invalid node URL")
            return
        }
        isBusy = true
        defer { isBusy = false }
        errorMessage = nil

        do {
            let (data, resp) = try await send(req)
            guard generation == connectionGeneration else { return }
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
            guard generation == connectionGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    func acceptProposal(_ review: RemoteProposalReview, isZh: Bool) async {
        await sendProposalAction(review, path: "/v1/proposal/accept", isZh: isZh, okZh: "已采纳远端 Proposal", okEn: "Accepted remote proposal")
    }

    func discardProposal(_ review: RemoteProposalReview, isZh: Bool) async {
        await sendProposalAction(review, path: "/v1/proposal/discard", isZh: isZh, okZh: "已丢弃远端 Proposal", okEn: "Discarded remote proposal")
    }

    private func sendProposalAction(_ review: RemoteProposalReview, path: String, isZh: Bool, okZh: String, okEn: String) async {
        guard !isBusy, reviewedProposal == review,
              let body = try? JSONEncoder().encode(review),
              let req = makeRequest(path: path, method: "POST", contentType: "application/json", body: body)
        else { return }
        let generation = connectionGeneration
        clearPreview()
        isBusy = true
        defer { isBusy = false }
        errorMessage = nil

        do {
            let (data, resp) = try await send(req)
            guard generation == connectionGeneration else { return }
            guard let http = resp as? HTTPURLResponse, (200...299).contains(http.statusCode) else {
                if let http = resp as? HTTPURLResponse {
                    errorMessage = extractErrorMessage(data: data, response: http)
                }
                return
            }
            statusMessage = L10n.pick(isZh, okZh, okEn)
            await refresh(isZh: isZh, forcePreview: true)
        } catch {
            guard generation == connectionGeneration else { return }
            errorMessage = error.localizedDescription
        }
    }

    private func exportedErrorFallback(isZh: Bool) -> String {
        L10n.pick(isZh, "导出当前画布快照失败", "Failed to export active canvas snapshot")
    }
}
