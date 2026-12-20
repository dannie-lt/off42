import AuthenticationServices
import CryptoKit
import Foundation
import Network
import Security
import UIKit

/// Dannie ID sign-in for COM42 on iPhone and iPad: the same browser OIDC Authorization Code + PKCE (S256) flow as the
/// Mac (RFC 8252) on `https://login.dannie.cc/realms/projects`, client `off42`. The login page opens in
/// ASWebAuthenticationSession and returns to a loopback redirect `http://localhost:<port>/callback` answered by this app
/// while the sheet is in front, the redirect the Mac registers. No password, email or phone forms here:
/// "Account & contacts" is `kc_action=dncc-passport`, deleting the account `kc_action=zp-delete-account`, both on
/// login.dannie.cc. Tokens are kept in the Keychain; the profile file holds only `sub`, `dncc_id` and the name.
/// Rooms and calls by link work without signing in.
final class ComAccount: NSObject, ObservableObject, ASWebAuthenticationPresentationContextProviding {
    static let shared = ComAccount()

    static let issuer = "https://login.dannie.cc/realms/projects"
    static let clientId = "off42"

    struct Profile: Codable, Equatable {
        var userId = ""        // OIDC `sub`
        var dnccId = ""        // `dncc_id`, DN-XXXXXXXXXX
        var displayName = ""
        var callsAllowed = true
    }

    @Published private(set) var profile = Profile()
    @Published private(set) var busy = false
    @Published var error: String?
    private(set) var accessToken = ""
    private var refreshToken = ""

    private var session: ASWebAuthenticationSession?
    private var listener: NWListener?
    private var verifier = ""
    private var state = ""
    private var redirectURI = ""
    private var finished: ((Bool) -> Void)?

    var isSignedIn: Bool { !profile.userId.isEmpty && !accessToken.isEmpty }

    private var fileURL: URL { ComStore.shared.dataRoot.appendingPathComponent("account.json") }

    override init() {
        super.init()
        if ComEnvironment.isOffline { return }   // sample data and unit tests never use the account
        if let data = try? Data(contentsOf: fileURL), let p = try? JSONDecoder().decode(Profile.self, from: data),
           let tokens = ComTokenKeychain.read() {
            profile = p
            accessToken = tokens.access
            refreshToken = tokens.refresh
        }
    }

    // MARK: Browser flow

    /// Signs in, or with `action` opens a login.dannie.cc account page (`dncc-passport`, `zp-delete-account`).
    func start(action: String? = nil, completion: @escaping (Bool) -> Void = { _ in }) {
        guard !busy else { return }
        busy = true
        error = nil
        finished = completion
        verifier = Self.randomURLSafe(32)
        state = Self.randomURLSafe(16)
        let challenge = Self.base64URL(Data(SHA256.hash(data: Data(verifier.utf8))))
        do {
            let l = try NWListener(using: .tcp, on: .any)
            listener = l
            l.newConnectionHandler = { [weak self] conn in self?.serve(conn) }
            l.stateUpdateHandler = { [weak self] st in
                guard let self else { return }
                switch st {
                case .ready:
                    guard let port = l.port?.rawValue else { return }
                    DispatchQueue.main.async { self.openBrowser(port: port, challenge: challenge, action: action) }
                case .failed(let e):
                    DispatchQueue.main.async { self.finish(false, message: e.localizedDescription) }
                default: break
                }
            }
            l.start(queue: .main)
        } catch {
            finish(false, message: error.localizedDescription)
        }
    }

    private func openBrowser(port: UInt16, challenge: String, action: String?) {
        redirectURI = "http://localhost:\(port)/callback"
        var comps = URLComponents(string: "\(Self.issuer)/protocol/openid-connect/auth")!
        var items = [
            URLQueryItem(name: "client_id", value: Self.clientId),
            URLQueryItem(name: "redirect_uri", value: redirectURI),
            URLQueryItem(name: "response_type", value: "code"),
            URLQueryItem(name: "scope", value: "openid profile"),
            URLQueryItem(name: "code_challenge", value: challenge),
            URLQueryItem(name: "code_challenge_method", value: "S256"),
            URLQueryItem(name: "state", value: state),
        ]
        if let action { items.append(URLQueryItem(name: "kc_action", value: action)) }
        comps.queryItems = items
        guard let url = comps.url else { finish(false, message: nil); return }
        // The loopback page answers the redirect; the session's own callback scheme is never reached.
        let s = ASWebAuthenticationSession(url: url, callbackURLScheme: "com42") { [weak self] _, err in
            guard let self, self.busy else { return }
            if let err = err as? ASWebAuthenticationSessionError, err.code == .canceledLogin { self.finish(false, message: nil) }
            else { self.finish(false, message: err?.localizedDescription) }
        }
        s.presentationContextProvider = self
        s.prefersEphemeralWebBrowserSession = false
        session = s
        if !s.start() { finish(false, message: nil) }
    }

    /// The one HTTP request of the redirect: `GET /callback?code=…&state=…`.
    private func serve(_ conn: NWConnection) {
        conn.start(queue: .main)
        conn.receive(minimumIncompleteLength: 1, maximumLength: 16_384) { [weak self] data, _, _, _ in
            guard let self else { conn.cancel(); return }
            let line = data.flatMap { String(data: $0, encoding: .utf8) }?.split(separator: "\r\n").first.map(String.init) ?? ""
            let parts = line.split(separator: " ")
            let target = parts.count > 1 ? String(parts[1]) : ""
            let comps = URLComponents(string: "http://localhost\(target)")
            let query = Dictionary((comps?.queryItems ?? []).map { ($0.name, $0.value ?? "") }, uniquingKeysWith: { a, _ in a })
            let ok = comps?.path == "/callback" && query["state"] == self.state && !(query["code"] ?? "").isEmpty
            let body = "<!doctype html><meta name=viewport content='width=device-width'><body style='font:17px -apple-system;"
                + "text-align:center;padding-top:30vh'>COM42 ✓</body>"
            let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: \(body.utf8.count)\r\n"
                + "Connection: close\r\n\r\n" + body
            conn.send(content: Data(resp.utf8), completion: .contentProcessed { _ in conn.cancel() })
            guard comps?.path == "/callback" else { return }
            self.session?.cancel()
            if ok, let code = query["code"] { self.exchange(code: code) }
            else { self.finish(false, message: query["error_description"] ?? query["error"]) }
        }
    }

    private func exchange(code: String) {
        var form = URLComponents()
        form.queryItems = [
            URLQueryItem(name: "grant_type", value: "authorization_code"),
            URLQueryItem(name: "client_id", value: Self.clientId),
            URLQueryItem(name: "code", value: code),
            URLQueryItem(name: "redirect_uri", value: redirectURI),
            URLQueryItem(name: "code_verifier", value: verifier),
        ]
        tokenRequest(form, syncToRelay: true) { [weak self] ok in self?.finish(ok, message: ok ? nil : tr("com_sign_in_failed")) }
    }

    private var refreshWaiters: [(String?) -> Void] = []

    /// The access token for relay requests. login.dannie.cc access tokens live five minutes: a minute before expiry
    /// it is renewed with the refresh token (one request for all waiting callers). `nil` when not signed in or the
    /// renewal failed. Calls back on the main queue.
    func withFreshToken(_ completion: @escaping (String?) -> Void) {
        guard Thread.isMainThread else { DispatchQueue.main.async { self.withFreshToken(completion) }; return }
        guard isSignedIn, !ComEnvironment.isOffline else { completion(nil); return }
        if Self.secondsLeft(accessToken) > 60 { completion(accessToken); return }
        guard !refreshToken.isEmpty else { completion(nil); return }
        refreshWaiters.append(completion)
        guard refreshWaiters.count == 1 else { return }
        var form = URLComponents()
        form.queryItems = [
            URLQueryItem(name: "grant_type", value: "refresh_token"),
            URLQueryItem(name: "client_id", value: Self.clientId),
            URLQueryItem(name: "refresh_token", value: refreshToken),
        ]
        tokenRequest(form, syncToRelay: false) { [weak self] ok in
            guard let self else { return }
            let waiters = self.refreshWaiters
            self.refreshWaiters = []
            waiters.forEach { $0(ok ? self.accessToken : nil) }
        }
    }

    /// Seconds until the token's `exp` (0 when unreadable).
    static func secondsLeft(_ jwt: String, now: Date = Date()) -> TimeInterval {
        guard let exp = (claims(jwt)?["exp"] as? NSNumber)?.doubleValue else { return 0 }
        return exp - now.timeIntervalSince1970
    }

    private func tokenRequest(_ form: URLComponents, syncToRelay: Bool, completion: @escaping (Bool) -> Void) {
        var req = URLRequest(url: URL(string: "\(Self.issuer)/protocol/openid-connect/token")!)
        req.httpMethod = "POST"
        req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        req.httpBody = form.percentEncodedQuery?.data(using: .utf8)
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, _ in
            DispatchQueue.main.async {
                guard let self, let data, ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let access = obj["access_token"] as? String else { completion(false); return }
                self.apply(access: access, refresh: obj["refresh_token"] as? String ?? self.refreshToken,
                           idToken: obj["id_token"] as? String, syncToRelay: syncToRelay)
                completion(true)
            }
        }.resume()
    }

    /// Reads the profile from the ID token. Email and phone stay with login.dannie.cc and are not stored here.
    func apply(access: String, refresh: String, idToken: String?, syncToRelay: Bool = true) {
        let claims = Self.claims(idToken ?? access) ?? Self.claims(access) ?? [:]
        var p = profile
        p.userId = claims["sub"] as? String ?? p.userId
        p.dnccId = claims["dncc_id"] as? String ?? p.dnccId
        p.callsAllowed = claims["calls_allowed"] as? Bool ?? true
        let given = claims["given_name"] as? String ?? "", family = claims["family_name"] as? String ?? ""
        let name = claims["name"] as? String ?? [given, family].filter { !$0.isEmpty }.joined(separator: " ")
        if !name.isEmpty { p.displayName = name } else if p.displayName.isEmpty { p.displayName = p.dnccId }
        profile = p
        accessToken = access
        refreshToken = refresh
        persist()
        let store = ComStore.shared
        store.config.myUserId = p.userId
        if store.config.displayName.isEmpty || store.config.displayName == tr("com_default_name") {
            store.config.displayName = p.displayName
        }
        store.save()
        if syncToRelay { syncIdentityToRelay() }
    }

    private func finish(_ ok: Bool, message: String?) {
        listener?.cancel()
        listener = nil
        session = nil
        guard busy else { return }
        busy = false
        if !ok, let message, !message.isEmpty { error = message }
        let done = finished
        finished = nil
        done?(ok)
    }

    // MARK: Account pages, sign-out

    func openAccountAndContacts() { start(action: "dncc-passport") }

    /// Account deletion is confirmed on login.dannie.cc; afterwards this device removes its COM42 directory entry
    /// (`/api/users/unlink-dnn`, as the Mac's `deleteAccountLocallyAndRelay`) and signs out. The relay identifies the
    /// entry by the access token alone.
    func deleteAccount() {
        start(action: "zp-delete-account") { [weak self] _ in
            self?.unlinkFromRelay()
            self?.signOut()
        }
    }

    /// Removes this account's entry (its `sub`, Dannie ID and name) from the COM42 relay directory.
    func unlinkFromRelay() {
        guard !ComEnvironment.isOffline else { return }
        let current = accessToken
        withFreshToken { token in
            guard let req = Self.unlinkRequest(base: ComStore.shared.config.publicBaseURL, token: token ?? current) else { return }
            URLSession.shared.dataTask(with: req).resume()
        }
    }

    static func unlinkRequest(base: String, token: String) -> URLRequest? {
        guard !token.isEmpty,
              let url = URL(string: base.trimmingCharacters(in: CharacterSet(charactersIn: "/")) + "/api/users/unlink-dnn") else { return nil }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
        req.httpBody = Data("{}".utf8)
        return req
    }

    func signOut() {
        let refresh = refreshToken
        profile = Profile()
        accessToken = ""
        refreshToken = ""
        try? FileManager.default.removeItem(at: fileURL)
        ComTokenKeychain.delete()
        ComStore.shared.config.myUserId = ""
        ComStore.shared.save()
        guard !refresh.isEmpty, let url = URL(string: "\(Self.issuer)/protocol/openid-connect/logout") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        var form = URLComponents()
        form.queryItems = [URLQueryItem(name: "client_id", value: Self.clientId), URLQueryItem(name: "refresh_token", value: refresh)]
        req.httpBody = form.percentEncodedQuery?.data(using: .utf8)
        URLSession.shared.dataTask(with: req).resume()
    }

    /// Tells the COM42 directory who this is. The relay reads `sub`, `dncc_id` and the name from the verified access
    /// token; the body only offers a display name for tokens without one. Email and phone are never sent.
    func syncIdentityToRelay() {
        guard isSignedIn, !ComEnvironment.isOffline,
              let url = URL(string: ComStore.shared.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
                            + "/api/users/sync-dnn") else { return }
        let body = Self.relayIdentity(profile)
        withFreshToken { token in
            guard let token else { return }
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
            URLSession.shared.dataTask(with: req).resume()
        }
    }

    static func relayIdentity(_ p: Profile) -> [String: String] {
        ["displayName": p.displayName]
    }

    private func persist() {
        try? FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        if let data = try? JSONEncoder().encode(profile) { try? data.write(to: fileURL, options: [.atomic, .completeFileProtection]) }
        ComTokenKeychain.write(access: accessToken, refresh: refreshToken)
    }

    func presentationAnchor(for session: ASWebAuthenticationSession) -> ASPresentationAnchor {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        return scenes.flatMap(\.windows).first(where: \.isKeyWindow) ?? ASPresentationAnchor()
    }

    // MARK: Helpers

    static func claims(_ jwt: String) -> [String: Any]? {
        let parts = jwt.split(separator: ".")
        guard parts.count >= 2 else { return nil }
        var b64 = String(parts[1]).replacingOccurrences(of: "-", with: "+").replacingOccurrences(of: "_", with: "/")
        while b64.count % 4 != 0 { b64 += "=" }
        return Data(base64Encoded: b64).flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }

    static func base64URL(_ data: Data) -> String {
        data.base64EncodedString().replacingOccurrences(of: "+", with: "-").replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
    }

    private static func randomURLSafe(_ count: Int) -> String {
        var bytes = [UInt8](repeating: 0, count: count)
        _ = SecRandomCopyBytes(kSecRandomDefault, count, &bytes)
        return base64URL(Data(bytes))
    }
}

/// Access and refresh tokens in the Keychain (this device only), as the Mac's `cc.off42.account` item.
enum ComTokenKeychain {
    private static let service = "cc.off42.account"
    private static let account = "login.dannie.cc"

    static func write(access: String, refresh: String) {
        delete()
        guard !access.isEmpty, let data = try? JSONEncoder().encode([access, refresh]) else { return }
        SecItemAdd([
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecValueData as String: data,
            kSecAttrAccessible as String: kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly,
        ] as CFDictionary, nil)
    }

    static func read() -> (access: String, refresh: String)? {
        var item: CFTypeRef?
        guard SecItemCopyMatching([
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: account,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne,
        ] as CFDictionary, &item) == errSecSuccess, let data = item as? Data,
              let pair = try? JSONDecoder().decode([String].self, from: data), pair.count == 2 else { return nil }
        return (pair[0], pair[1])
    }

    static func delete() {
        SecItemDelete([kSecClass as String: kSecClassGenericPassword, kSecAttrService as String: service] as CFDictionary)
    }
}
