import Foundation

struct APIError: LocalizedError {
    let status: Int
    let code: String
    let message: String
    /// For `second_factor_required`: whether an authenticator code is an accepted second step.
    var totp: Bool? = nil
    var errorDescription: String? { message }
    static let signedOut = APIError(status: 401, code: "signed_out", message: "You are signed out.")
    static let sessionExpired = APIError(status: 401, code: "session_expired", message: "Your session ended. Please sign in again.")
}

/// Holds the access + refresh tokens and renews them. Refresh tokens are single use and the server ends a sign-in
/// if one is replayed, so every renewal goes through here and concurrent requests share one in-flight refresh.
actor TokenSession {
    struct Stored: Codable { var access: String; var refresh: String; var accessExp: Date }
    private static let key = "tokens"
    private var tokens: Stored?
    private var inflight: Task<String, Error>?
    private var baseURL: URL

    init(baseURL: URL) {
        self.baseURL = baseURL
        if let d = Keychain.get(Self.key), let s = try? JSONDecoder().decode(Stored.self, from: d) { tokens = s }
    }

    var isSignedIn: Bool { tokens != nil }
    var refreshToken: String? { tokens?.refresh }

    func store(_ pair: TokenPair) {
        let s = Stored(access: pair.accessToken, refresh: pair.refreshToken, accessExp: Date().addingTimeInterval(TimeInterval(pair.expiresIn)))
        tokens = s
        if let d = try? JSONEncoder().encode(s) { Keychain.set(d, for: Self.key) }
    }

    func clear() {
        tokens = nil
        inflight?.cancel(); inflight = nil
        Keychain.remove(Self.key)
    }

    /// A usable access token. Pass the one that just failed as `stale` to force a refresh (unless someone already did).
    func accessToken(stale: String? = nil) async throws -> String {
        if let t = inflight { return try await t.value }
        guard let cur = tokens else { throw APIError.signedOut }
        if let s = stale { if cur.access != s { return cur.access } }
        else if cur.accessExp.timeIntervalSinceNow > 45 { return cur.access }
        let task = Task { try await self.refresh(using: cur.refresh) }
        inflight = task
        defer { inflight = nil }
        return try await task.value
    }

    private func refresh(using refreshToken: String) async throws -> String {
        var req = URLRequest(url: baseURL.appendingPathComponent("api/v1/auth/refresh"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: ["refresh_token": refreshToken])
        req.timeoutInterval = 20
        let (data, resp) = try await URLSession.shared.data(for: req)
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        if status == 200 {
            let d = JSONDecoder(); d.keyDecodingStrategy = .convertFromSnakeCase
            let pair = try d.decode(TokenPair.self, from: data)
            store(pair)
            return pair.accessToken
        }
        // Only a definite "no" from the server ends the sign-in; a flaky network must not log anyone out.
        if status == 401 { clear(); throw APIError.sessionExpired }
        throw APIError.parse(data, status)
    }
}

extension APIError {
    static func parse(_ data: Data, _ status: Int) -> APIError {
        let j = (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
        return APIError(status: status, code: j?["error"] as? String ?? "error", message: j?["message"] as? String ?? HTTPURLResponse.localizedString(forStatusCode: status).capitalized, totp: j?["totp"] as? Bool)
    }
}

final class API: @unchecked Sendable {
    let baseURL: URL
    let tokens: TokenSession
    private let session: URLSession
    private let decoder: JSONDecoder = { let d = JSONDecoder(); d.keyDecodingStrategy = .convertFromSnakeCase; return d }()

    init(baseURL: URL) {
        self.baseURL = baseURL
        self.tokens = TokenSession(baseURL: baseURL)
        let c = URLSessionConfiguration.default
        c.timeoutIntervalForRequest = 30
        c.waitsForConnectivity = true
        session = URLSession(configuration: c)
    }

    private func url(_ path: String, _ query: [String: String?] = [:]) -> URL {
        var comps = URLComponents(url: baseURL.appendingPathComponent("api/v1" + path), resolvingAgainstBaseURL: false)!
        let items = query.compactMap { k, v in v.map { URLQueryItem(name: k, value: $0) } }.sorted { $0.name < $1.name }
        if !items.isEmpty { comps.queryItems = items }
        return comps.url!
    }

    /// Runs `op` with a bearer token and, if the server says 401, once more with a freshly refreshed one.
    private func withAuth<T>(_ op: (String) async throws -> T) async throws -> T {
        let tok = try await tokens.accessToken()
        do { return try await op(tok) }
        catch let e as APIError where e.status == 401 && e.code != "second_factor_required" {
            let fresh = try await tokens.accessToken(stale: tok)
            return try await op(fresh)
        }
    }

    private func check(_ data: Data, _ resp: URLResponse) throws {
        let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
        if !(200..<300).contains(status) { throw APIError.parse(data, status) }
    }

    @discardableResult
    func raw(_ method: String, _ path: String, query: [String: String?] = [:], body: [String: Any]? = nil) async throws -> Data {
        try await withAuth { tok in
            var req = URLRequest(url: url(path, query))
            req.httpMethod = method
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            if let body { req.setValue("application/json", forHTTPHeaderField: "Content-Type"); req.httpBody = try JSONSerialization.data(withJSONObject: body) }
            let (data, resp) = try await session.data(for: req)
            try check(data, resp)
            return data
        }
    }

    func get<T: Decodable>(_ path: String, query: [String: String?] = [:]) async throws -> T {
        try decoder.decode(T.self, from: await raw("GET", path, query: query))
    }
    func post<T: Decodable>(_ path: String, body: [String: Any] = [:]) async throws -> T {
        try decoder.decode(T.self, from: await raw("POST", path, body: body))
    }
    func send(_ method: String, _ path: String, body: [String: Any]? = nil) async throws { try await raw(method, path, body: body) }

    // MARK: sign in (no token needed)

    func login(name: String, password: String, totp: String?) async throws -> TokenPair {
        var req = URLRequest(url: url("/auth/login"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        var body: [String: Any] = ["name": name, "password": password, "tokens": true]
        if let totp, !totp.isEmpty { body["totp"] = totp }
        req.httpBody = try JSONSerialization.data(withJSONObject: body)
        let (data, resp) = try await session.data(for: req)
        try check(data, resp)
        return try decoder.decode(TokenPair.self, from: data)
    }

    /// Redeems the one-time code from a browser sign-in (see `BrowserAuth`).
    func exchange(code: String, verifier: String) async throws -> TokenPair {
        var req = URLRequest(url: url("/auth/app-token"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try JSONSerialization.data(withJSONObject: ["code": code, "code_verifier": verifier])
        let (data, resp) = try await session.data(for: req)
        try check(data, resp)
        return try decoder.decode(TokenPair.self, from: data)
    }

    /// Streaming URL for a file; needs the bearer header (see the media player).
    func contentURL(_ path: String) -> URL { url("/files/content", ["path": path]) }

    func revoke(refreshToken: String) async {
        var req = URLRequest(url: url("/auth/revoke"))
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.httpBody = try? JSONSerialization.data(withJSONObject: ["refresh_token": refreshToken])
        _ = try? await session.data(for: req)
    }

    // MARK: files

    func list(_ path: String, sort: String, order: String, cursor: String? = nil) async throws -> Listing {
        try await get("/files", query: ["path": path, "sort": sort, "order": order, "limit": "200", "cursor": cursor])
    }

    func data(_ path: String, query: [String: String?]) async throws -> Data {
        try await withAuth { tok in
            var req = URLRequest(url: url(path, query))
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            let (data, resp) = try await session.data(for: req)
            try check(data, resp)
            return data
        }
    }

    /// Downloads a file to a temporary location, keeping its name so Quick Look and the share sheet show it properly.
    func download(_ entry: Entry) async throws -> URL {
        try await withAuth { tok in
            var req = URLRequest(url: url("/files/content", ["path": entry.path, "download": "1"]))
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            req.timeoutInterval = 600
            let (tmp, resp) = try await session.download(for: req)
            let status = (resp as? HTTPURLResponse)?.statusCode ?? 0
            if !(200..<300).contains(status) { throw APIError.parse((try? Data(contentsOf: tmp)) ?? Data(), status) }
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("dl-\(UUID().uuidString)")
            try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let dest = dir.appendingPathComponent(entry.name)
            try FileManager.default.moveItem(at: tmp, to: dest)
            return dest
        }
    }

    /// Streams a local file to the server straight from disk (no loading it into memory).
    func upload(file: URL, to path: String) async throws {
        try await withAuth { tok in
            var req = URLRequest(url: url("/files/content", ["path": path, "overwrite": "false"]))
            req.httpMethod = "PUT"
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            req.timeoutInterval = 3600
            let (data, resp) = try await session.upload(for: req, fromFile: file)
            try check(data, resp)
        }
    }
}
