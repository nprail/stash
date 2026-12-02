import Foundation
import Observation

@Observable @MainActor
final class AppModel {
    enum Phase { case launching, signedOut, signedIn }
    var phase: Phase = .launching
    var me: Me?
    private(set) var api: API?
    var serverURL: URL? { didSet { UserDefaults.standard.set(serverURL?.absoluteString, forKey: "server") } }

    init() {
        if let s = UserDefaults.standard.string(forKey: "server"), let u = URL(string: s) { serverURL = u; api = API(baseURL: u) }
    }

    func restore() async {
        guard let api, await api.tokens.isSignedIn else { phase = .signedOut; return }
        do {
            me = try await api.get("/auth/me")
            phase = .signedIn
        } catch let e as APIError where e.status == 401 {
            await signOut(revoke: false)
        } catch {
            // Offline at launch: keep the session and let screens show their own errors.
            phase = .signedIn
        }
    }

    /// "nas.local:8080" -> http://nas.local:8080 ; "files.example.com" -> https://files.example.com
    static func normalize(_ input: String) -> URL? {
        var s = input.trimmingCharacters(in: .whitespacesAndNewlines)
        while s.hasSuffix("/") { s.removeLast() }
        if s.isEmpty { return nil }
        if !s.contains("://") {
            let host = s.split(separator: "/").first.map(String.init) ?? s
            let h = host.split(separator: ":").first.map(String.init) ?? host
            let local = h == "localhost" || h.hasSuffix(".local") || h.hasSuffix(".lan") || h.hasSuffix(".home") || !h.contains(".") || h.split(separator: ".").allSatisfy { Int($0) != nil }
            s = (local ? "http://" : "https://") + s
        }
        guard let u = URL(string: s), u.host != nil else { return nil }
        return u
    }

    func signIn(server: String, name: String, password: String, totp: String?) async throws {
        guard let url = Self.normalize(server) else { throw APIError(status: 0, code: "bad_url", message: "That doesn't look like a server address.") }
        let api = API(baseURL: url)
        try await finish(api, url, try await api.login(name: name, password: password, totp: totp))
    }

    /// Passkeys, and anything else the web sign-in page supports, through a secure browser sheet.
    func signInWithBrowser(server: String) async throws {
        guard let url = Self.normalize(server) else { throw APIError(status: 0, code: "bad_url", message: "That doesn't look like a server address.") }
        let (code, verifier) = try await BrowserAuth().authorize(server: url)
        let api = API(baseURL: url)
        try await finish(api, url, try await api.exchange(code: code, verifier: verifier))
    }

    private func finish(_ api: API, _ url: URL, _ pair: TokenPair) async throws {
        await api.tokens.store(pair)
        self.api = api
        serverURL = url
        me = try await api.get("/auth/me")
        phase = .signedIn
    }

    func signOut(revoke: Bool = true) async {
        if let api {
            if revoke, let r = await api.tokens.refreshToken { await api.revoke(refreshToken: r) }
            await api.tokens.clear()
        }
        me = nil
        phase = .signedOut
    }
}
