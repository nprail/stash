import AuthenticationServices
import CryptoKit
import UIKit

/// "Sign in with the browser": opens the server's own sign-in page in a secure system sheet, so passkeys, passwords and
/// any second factor all work exactly as on the web (no associated-domain setup or paid developer account needed).
/// The server hands back a one-time code through the `stash://` link; PKCE ties it to this app run.
@MainActor
final class BrowserAuth: NSObject, ASWebAuthenticationPresentationContextProviding {
    private var session: ASWebAuthenticationSession?

    static func randomURLSafe(_ bytes: Int) -> String {
        var b = [UInt8](repeating: 0, count: bytes)
        _ = SecRandomCopyBytes(kSecRandomDefault, bytes, &b)
        return Data(b).base64URL
    }

    func authorize(server: URL) async throws -> (code: String, verifier: String) {
        let verifier = Self.randomURLSafe(32)
        let challenge = Data(SHA256.hash(data: Data(verifier.utf8))).base64URL
        var comps = URLComponents(url: server.appendingPathComponent("app-signin"), resolvingAgainstBaseURL: false)!
        comps.queryItems = [URLQueryItem(name: "challenge", value: challenge)]
        let callback: URL = try await withCheckedThrowingContinuation { cont in
            let s = ASWebAuthenticationSession(url: comps.url!, callbackURLScheme: "stash") { url, error in
                if let url { cont.resume(returning: url) } else { cont.resume(throwing: error ?? APIError(status: 0, code: "cancelled", message: "Sign-in was cancelled.")) }
            }
            s.presentationContextProvider = self
            s.prefersEphemeralWebBrowserSession = true // don't borrow or leave Safari's cookies
            session = s
            if !s.start() { cont.resume(throwing: APIError(status: 0, code: "no_session", message: "Couldn't open the sign-in page.")) }
        }
        guard let code = URLComponents(url: callback, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "code" })?.value else {
            throw APIError(status: 0, code: "no_code", message: "The server didn't return a sign-in code.")
        }
        return (code, verifier)
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }.flatMap(\.windows).first { $0.isKeyWindow } ?? ASPresentationAnchor()
    }
}

extension Data {
    var base64URL: String { base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_").replacingOccurrences(of: "=", with: "") }
}
