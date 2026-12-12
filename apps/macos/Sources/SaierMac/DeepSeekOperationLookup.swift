import Foundation
import Security

enum DeepSeekOperationLookup {
    enum LookupError: Error, Equatable {
        case rejected(Int)
        case invalidResponse
    }

    private struct CatalogEntry: Encodable {
        let id: String
        let title: String
        let details: String
    }

    private struct Request: Encodable {
        struct Message: Encodable {
            let role: String
            let content: String
        }

        let model = "deepseek-flash"
        let thinking = ["type": "disabled"]
        let response_format = ["type": "json_object"]
        let max_tokens = 128
        let temperature = 0
        let messages: [Message]
    }

    private struct Response: Decodable {
        struct Choice: Decodable {
            struct Message: Decodable { let content: String? }
            let message: Message
            let finish_reason: String
        }
        let choices: [Choice]
    }

    private struct Selection: Decodable { let ids: [String] }

    private final class NoRedirects: NSObject, URLSessionTaskDelegate {
        func urlSession(_ session: URLSession, task: URLSessionTask, willPerformHTTPRedirection response: HTTPURLResponse,
                        newRequest request: URLRequest) async -> URLRequest? { nil }
    }

    private static let session = URLSession(configuration: .ephemeral)

    static func suggestions(for question: String, key: String, isZh: Bool) async throws -> [OperationHelpTopic] {
        let (data, response) = try await session.data(for: request(for: question, key: key, isZh: isZh), delegate: NoRedirects())
        guard let response = response as? HTTPURLResponse else { throw LookupError.invalidResponse }
        guard response.statusCode == 200 else { throw LookupError.rejected(response.statusCode) }
        return try topics(from: data)
    }

    static func request(for question: String, key: String, isZh: Bool) throws -> URLRequest {
        let catalog = OperationHelpTopic.catalog.map { topic in
            CatalogEntry(id: topic.id, title: topic.menuPath(isZh: isZh), details: topic.copy(isZh: isZh).details)
        }
        let encoder = JSONEncoder()
        let knowledge = String(decoding: try encoder.encode(catalog), as: UTF8.self)
        let body = Request(messages: [
            .init(role: "system", content: """
                Match the user's question or requested operation to the help catalog for Saier macOS.
                Output JSON only, for example {"ids":["reset_rotation"]}.
                Use up to three directly relevant catalog IDs, most relevant first. Use {"ids":[]} for unsupported requests.
                Match view rotation, view mirroring, window fit, and pixel zoom as separate intents.
                Catalog: \(knowledge)
                """),
            .init(role: "user", content: question),
        ])
        var request = URLRequest(url: URL(string: "https://api.deepseek.com/chat/completions")!, timeoutInterval: 20)
        request.httpMethod = "POST"
        request.setValue("Bearer \(key)", forHTTPHeaderField: "Authorization")
        request.setValue("application/json", forHTTPHeaderField: "Content-Type")
        request.httpBody = try encoder.encode(body)
        return request
    }

    static func topics(from data: Data) throws -> [OperationHelpTopic] {
        let decoder = JSONDecoder()
        guard let reply = try? decoder.decode(Response.self, from: data).choices.first,
              reply.finish_reason == "stop", let content = reply.message.content,
              let selection = try? decoder.decode(Selection.self, from: Data(content.utf8)) else {
            throw LookupError.invalidResponse
        }

        var seen = Set<String>()
        return Array(selection.ids
            .compactMap { id in OperationHelpTopic.catalog.first { $0.id == id } }
            .filter { seen.insert($0.id).inserted }
            .prefix(3))
    }
}

enum DeepSeekKeychain {
    private static var item: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: "fun.yunle.saier.operation-assistant",
         kSecAttrAccount as String: "deepseek"]
    }

    static func read() -> String? {
        var query = item
        query[kSecReturnData as String] = true
        query[kSecMatchLimit as String] = kSecMatchLimitOne
        var value: CFTypeRef?
        guard SecItemCopyMatching(query as CFDictionary, &value) == errSecSuccess,
              let data = value as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func save(_ key: String) -> Bool {
        let attributes: [String: Any] = [kSecValueData as String: Data(key.utf8)]
        let status = SecItemUpdate(item as CFDictionary, attributes as CFDictionary)
        if status == errSecSuccess { return true }
        guard status == errSecItemNotFound else { return false }
        return SecItemAdd(item.merging(attributes) { _, new in new } as CFDictionary, nil) == errSecSuccess
    }

    static func remove() -> Bool {
        let status = SecItemDelete(item as CFDictionary)
        return status == errSecSuccess || status == errSecItemNotFound
    }
}
