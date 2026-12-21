import Foundation

struct SaierSupportReceipt: Codable, Sendable, Equatable {
    let id: String
    let productId: String
    let status: String
    let createdAt: String
    let ticketId: String?
    let ticketUrl: String?
}

struct SaierSupportSession: Sendable {
    let kind: String
    let csrfToken: String
    let cookies: [HTTPCookie]
}

struct SaierSupportContact: Encodable, Sendable {
    let channel: String
    let value: String
}

struct SaierSupportContext: Encodable, Sendable {
    let source: String
    let version: String
}

struct SaierSupportSubmission: Encodable, Sendable {
    let productId: String
    let category: String
    let description: String
    let contact: SaierSupportContact?
    let context: SaierSupportContext
}

enum SaierSupportError: LocalizedError, Sendable {
    case invalidInput
    case unauthorized
    case throttled
    case invalidResponse
    case unavailable

    var errorDescription: String? {
        switch self {
        case .invalidInput: return "请检查问题描述（5–4000 字）及联系方式格式。"
        case .unauthorized: return "支持中心会话校验失败，请重新打开反馈窗口。"
        case .throttled: return "操作有些频繁，请稍后再试。"
        case .invalidResponse: return "提交结果尚未确认，请重试。"
        case .unavailable: return "暂时无法连接云乐坊支持中心，请重试或改用网页反馈。"
        }
    }
}

/// Ephemeral direct client for YunLeFun Support private tickets and schema v2 diagnostics.
struct SaierSupportFeedbackService: Sendable {
    static let origin = URL(string: "https://support.yunle.fun")!
    static let productId = "saier"
    static let source = "saier-macos"
    static let guestCookieName = "__Host-ylf-support-guest"

    private let session: URLSession

    init() {
        let config = URLSessionConfiguration.ephemeral
        config.httpShouldSetCookies = false
        config.httpCookieAcceptPolicy = .never
        config.httpCookieStorage = nil
        config.urlCredentialStorage = nil
        config.urlCache = nil
        config.timeoutIntervalForRequest = 20
        config.timeoutIntervalForResource = 30
        self.session = URLSession(configuration: config, delegate: SaierSupportNoRedirect(), delegateQueue: nil)
    }

    static func webSupportURL(version: String?, errorCode: String? = nil) -> URL {
        var comps = URLComponents(url: origin.appendingPathComponent("contact"), resolvingAgainstBaseURL: false)!
        var items = [
            URLQueryItem(name: "v", value: "1"),
            URLQueryItem(name: "product", value: productId),
            URLQueryItem(name: "type", value: "ticket"),
            URLQueryItem(name: "source", value: source),
        ]
        if let version, !version.trimmingCharacters(in: .whitespaces).isEmpty {
            items.append(URLQueryItem(name: "appVersion", value: version.trimmingCharacters(in: .whitespaces)))
        }
        if let errorCode, !errorCode.trimmingCharacters(in: .whitespaces).isEmpty {
            items.append(URLQueryItem(name: "errorCode", value: errorCode))
        }
        comps.queryItems = items
        return comps.url ?? origin
    }

    static func safeTicketURL(_ raw: String?) -> URL? {
        guard let raw, raw.utf8.count <= 8192, let url = URL(string: raw),
              url.scheme == "https", url.host == origin.host,
              url.path.hasPrefix("/tickets/"), url.user == nil, url.password == nil, url.query == nil else {
            return nil
        }
        return url
    }

    func connectGuest() async throws -> SaierSupportSession {
        struct GuestReply: Decodable {
            let kind: String
            let csrfToken: String
        }
        let (reply, cookies): (GuestReply, [HTTPCookie]) = try await post(
            path: "api/v1/feedback/guest",
            body: Data("{}".utf8)
        )
        let guestCookies = cookies.filter { $0.name == Self.guestCookieName }
        guard reply.kind == "guest", !reply.csrfToken.isEmpty, !guestCookies.isEmpty else {
            throw SaierSupportError.invalidResponse
        }
        return SaierSupportSession(kind: reply.kind, csrfToken: reply.csrfToken, cookies: guestCookies)
    }

    func submit(_ submission: SaierSupportSubmission, idempotencyKey: String, session: SaierSupportSession) async throws -> SaierSupportReceipt {
        struct Wrapper: Decodable {
            let receipt: SaierSupportReceipt
        }
        let body = try JSONEncoder().encode(submission)
        let (wrapper, _): (Wrapper, [HTTPCookie]) = try await post(
            path: "api/v1/private-feedback",
            body: body,
            supportSession: session,
            idempotencyKey: idempotencyKey
        )
        guard !wrapper.receipt.id.isEmpty, wrapper.receipt.productId == submission.productId else {
            throw SaierSupportError.invalidResponse
        }
        return wrapper.receipt
    }

    func attachDiagnostics(_ diagnosticsJson: String, ticketId: String, session: SaierSupportSession) async throws {
        struct Ack: Decodable {
            let ok: Bool
        }
        guard let data = diagnosticsJson.data(using: .utf8), !data.isEmpty else {
            throw SaierSupportError.invalidInput
        }
        let (ack, _): (Ack, [HTTPCookie]) = try await post(
            path: "api/v1/tickets/\(ticketId)/diagnostics",
            body: data,
            supportSession: session
        )
        guard ack.ok else {
            throw SaierSupportError.invalidResponse
        }
    }

    private func post<T: Decodable>(
        path: String,
        body: Data,
        supportSession: SaierSupportSession? = nil,
        idempotencyKey: String? = nil
    ) async throws -> (T, [HTTPCookie]) {
        let url = Self.origin.appendingPathComponent(path)
        var req = URLRequest(url: url, cachePolicy: .reloadIgnoringLocalCacheData)
        req.httpMethod = "POST"
        req.httpBody = body
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("application/json", forHTTPHeaderField: "Accept")
        req.setValue(Self.origin.absoluteString, forHTTPHeaderField: "Origin")
        if let supportSession {
            if let cookieHeader = HTTPCookie.requestHeaderFields(with: supportSession.cookies)["Cookie"] {
                req.setValue(cookieHeader, forHTTPHeaderField: "Cookie")
            }
            req.setValue(supportSession.csrfToken, forHTTPHeaderField: "x-csrf-token")
        }
        if let idempotencyKey {
            req.setValue(idempotencyKey, forHTTPHeaderField: "idempotency-key")
        }
        let (data, response) = try await session.data(for: req)
        guard let http = response as? HTTPURLResponse else {
            throw SaierSupportError.invalidResponse
        }
        switch http.statusCode {
        case 200..<300: break
        case 400: throw SaierSupportError.invalidInput
        case 401, 403: throw SaierSupportError.unauthorized
        case 429: throw SaierSupportError.throttled
        default: throw SaierSupportError.unavailable
        }
        guard let decoded = try? JSONDecoder().decode(T.self, from: data) else {
            throw SaierSupportError.invalidResponse
        }
        var headers: [String: String] = [:]
        for (k, v) in http.allHeaderFields {
            if let ks = k as? String, let vs = v as? String {
                headers[ks] = vs
            }
        }
        let cookies = HTTPCookie.cookies(withResponseHeaderFields: headers, for: url).filter {
            $0.domain == Self.origin.host && $0.path == "/" && $0.isSecure && $0.isHTTPOnly
                && $0.name == Self.guestCookieName
        }
        return (decoded, cookies)
    }
}

private final class SaierSupportNoRedirect: NSObject, URLSessionTaskDelegate, Sendable {
    func urlSession(
        _ session: URLSession,
        task: URLSessionTask,
        willPerformHTTPRedirection response: HTTPURLResponse,
        newRequest request: URLRequest,
        completionHandler: @escaping (URLRequest?) -> Void
    ) {
        completionHandler(nil)
    }
}
