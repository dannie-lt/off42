import AppKit
import Combine
import CryptoKit
import Foundation
import Network
import Shared
import SwiftUI

/// Unified Dannie / OFF42 ID account model shared across ALL OFF42 applications (COM42, EML42, CAL42, NOT42).
/// Sign-in, account and contact management go only through `dannie-login` (`https://login.dannie.cc/realms/projects`,
/// browser OIDC Authorization Code + PKCE, RFC 8252 loopback redirect; email / E.164 phone / DN-XXXXXXXXXX). The apps
/// have no password, email or phone forms of their own: "Account & contacts" is `kc_action=dncc-passport`, deleting the
/// account `kc_action=zp-delete-account`. The profile is kept at `~/Library/Application Support/OFF42/account.json`
/// (no tokens); the tokens are in the keychain. Signing in once unlocks all OFF42 apps.
package struct OFF42Account: Codable, Equatable {
    package var userId: String = ""           // OIDC `sub` (immutable UUID)
    package var dnccId: String = ""           // Dannie ID `DN-XXXXXXXXXX` from the `dncc_id` claim
    package var sessionToken: String = ""     // login.dannie.cc access token (kept in the keychain, not in account.json)
    package var refreshToken: String = ""     // OIDC refresh_token
    package var displayName: String = NSFullUserName().isEmpty ? "User" : NSFullUserName()
    package var firstName: String = ""
    package var lastName: String = ""
    package var username: String = ""
    package var primaryEmail: String = ""
    package var emailVerified: Bool = false
    package var secondaryEmails: [String] = []
    package var phone: String = ""            // Normalized E.164 (`phone_number` claim)
    package var phoneVerified: Bool = false   // `phone_number_verified` claim
    package var callsAllowed: Bool = true     // `calls_allowed` OIDC claim (false in call-restricted jurisdictions)
    package var subscriptionTier: String = "free"
    package var provider: String = "login.dannie.cc"

    package init() {}

    package init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        userId = try c.decodeIfPresent(String.self, forKey: .userId) ?? ""
        dnccId = try c.decodeIfPresent(String.self, forKey: .dnccId) ?? ""
        sessionToken = try c.decodeIfPresent(String.self, forKey: .sessionToken) ?? ""
        refreshToken = try c.decodeIfPresent(String.self, forKey: .refreshToken) ?? ""
        displayName = try c.decodeIfPresent(String.self, forKey: .displayName) ?? (NSFullUserName().isEmpty ? "User" : NSFullUserName())
        firstName = try c.decodeIfPresent(String.self, forKey: .firstName) ?? ""
        lastName = try c.decodeIfPresent(String.self, forKey: .lastName) ?? ""
        username = try c.decodeIfPresent(String.self, forKey: .username) ?? ""
        primaryEmail = try c.decodeIfPresent(String.self, forKey: .primaryEmail) ?? ""
        emailVerified = try c.decodeIfPresent(Bool.self, forKey: .emailVerified) ?? false
        secondaryEmails = try c.decodeIfPresent([String].self, forKey: .secondaryEmails) ?? []
        phone = try c.decodeIfPresent(String.self, forKey: .phone) ?? ""
        phoneVerified = try c.decodeIfPresent(Bool.self, forKey: .phoneVerified) ?? false
        callsAllowed = try c.decodeIfPresent(Bool.self, forKey: .callsAllowed) ?? true
        subscriptionTier = try c.decodeIfPresent(String.self, forKey: .subscriptionTier) ?? "free"
        provider = try c.decodeIfPresent(String.self, forKey: .provider) ?? "login.dannie.cc"
    }

    package var isSignedIn: Bool { !userId.isEmpty && !sessionToken.isEmpty }
    package var displayIdentifier: String {
        if !dnccId.isEmpty { return dnccId }
        if !primaryEmail.isEmpty { return primaryEmail }
        if !phone.isEmpty { return phone }
        return userId
    }
    package var allEmails: [String] { (primaryEmail.isEmpty ? [] : [primaryEmail]) + secondaryEmails }
}

package final class OFF42AccountStore: ObservableObject {
    package static let shared = OFF42AccountStore()

    @Published package var account = OFF42Account()
    @Published package var statusMessage: String? = nil
    @Published package var errorMessage: String? = nil
    @Published package var busy = false

    package let oidcIssuer = "https://login.dannie.cc/realms/projects"
    package let oidcClientId = "off42"
    package var relayBaseURL = "https://com.off42.cc"

    private var loopbackListener: NWListener?
    private var loginTimeoutWork: DispatchWorkItem?
    private var pendingAuthURL: URL?
    private var pendingVerifier: String?
    private var pendingState: String?
    private var pendingRedirectURI: String?

    private let fileURL: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("OFF42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("account.json")
    }()

    package init() {
        _ = sharedContactsStringsRegistered
        load()
    }

    package func load() {
        guard let d = try? Data(contentsOf: fileURL),
              var acc = try? JSONDecoder().decode(OFF42Account.self, from: d) else { return }
        let needsMigration = !acc.sessionToken.isEmpty
        if !needsMigration, !acc.userId.isEmpty, let tokens = OFF42TokenKeychain.read() {
            acc.sessionToken = tokens.access
            acc.refreshToken = tokens.refresh
        }
        account = acc
        // Reading a saved session must never recreate its Keychain item.
        if needsMigration { save() }
    }

    package func save() {
        var stored = account
        stored.sessionToken = ""
        stored.refreshToken = ""
        // An unavailable keychain is not a logout. Only signOutLocally deletes credentials.
        if !account.sessionToken.isEmpty {
            let status = OFF42TokenKeychain.write(access: account.sessionToken, refresh: account.refreshToken)
            guard status == errSecSuccess else {
                errorMessage = (SecCopyErrorMessageString(status, nil) as String?) ?? NSError(domain: NSOSStatusErrorDomain, code: Int(status)).localizedDescription
                return
            }
        }
        if let d = try? JSONEncoder().encode(stored) {
            try? d.write(to: fileURL, options: .atomic)
        }
    }

    package func signOutLocally() {
        let refresh = account.refreshToken
        account = OFF42Account()
        try? FileManager.default.removeItem(at: fileURL)
        OFF42TokenKeychain.delete()
        statusMessage = L("You signed out of Dannie ID")
        // Ends the login.dannie.cc session of this sign-in (OIDC back-channel logout with the refresh token).
        if !refresh.isEmpty, let url = URL(string: "\(oidcIssuer)/protocol/openid-connect/logout") {
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
            var form = URLComponents()
            form.queryItems = [URLQueryItem(name: "client_id", value: oidcClientId), URLQueryItem(name: "refresh_token", value: refresh)]
            req.httpBody = form.percentEncodedQuery?.data(using: .utf8)
            URLSession.shared.dataTask(with: req).resume()
        }
    }

    package func cancelOIDCLogin(message: String? = nil) {
        loginTimeoutWork?.cancel()
        loginTimeoutWork = nil
        loopbackListener?.cancel()
        loopbackListener = nil
        pendingVerifier = nil
        pendingState = nil
        pendingRedirectURI = nil
        pendingAuthURL = nil
        let reset = {
            self.busy = false
            self.statusMessage = nil
            if let message { self.errorMessage = message }
        }
        if Thread.isMainThread { reset() } else { DispatchQueue.main.async(execute: reset) }
    }

    package func reopenPendingBrowserAuth() {
        if let url = pendingAuthURL {
            NSWorkspace.shared.open(url)
        }
    }

    // MARK: - Unified OIDC PKCE Sign-In (login.dannie.cc — Email / Phone / DN-XXXXXX / Google)

    package func startOIDCLogin(passportAction: Bool = false, completion: @escaping (Bool) -> Void) {
        startOIDCLogin(action: passportAction ? "dncc-passport" : nil, completion: completion)
    }

    /// `action`: a Keycloak application-initiated action — `dncc-passport` (Account & contacts) or
    /// `zp-delete-account` (delete the account).
    package func startOIDCLogin(action: String?, completion: @escaping (Bool) -> Void) {
        cancelOIDCLogin()
        errorMessage = nil
        statusMessage = L("Opening login.dannie.cc…")
        busy = true

        // Auto-cancel if user closes browser tab without signing in (3 min).
        let timeout = DispatchWorkItem { [weak self] in
            self?.cancelOIDCLogin(message: L("Sign-in timed out. Try again."))
            completion(false)
        }
        loginTimeoutWork = timeout
        DispatchQueue.main.asyncAfter(deadline: .now() + 180, execute: timeout)

        // Generate PKCE S256 verifier + challenge
        var bytes = [UInt8](repeating: 0, count: 32)
        _ = SecRandomCopyBytes(kSecRandomDefault, bytes.count, &bytes)
        let verifier = Data(bytes).base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        let challengeData = Data(SHA256.hash(data: Data(verifier.utf8)))
        let challenge = challengeData.base64EncodedString()
            .replacingOccurrences(of: "+", with: "-")
            .replacingOccurrences(of: "/", with: "_")
            .replacingOccurrences(of: "=", with: "")
        let state = UUID().uuidString.replacingOccurrences(of: "-", with: "")

        pendingVerifier = verifier
        pendingState = state

        // Start ephemeral loopback HTTP listener on 127.0.0.1 for OAuth redirect
        loopbackListener?.cancel()
        do {
            let params = NWParameters.tcp
            let listener = try NWListener(using: params, on: .any)
            loopbackListener = listener

            listener.stateUpdateHandler = { [weak self] st in
                guard let self else { return }
                switch st {
                case .ready:
                    if let port = listener.port?.rawValue {
                        let redirectURI = "http://localhost:\(port)/callback"
                        self.pendingRedirectURI = redirectURI
                        var comps = URLComponents(string: "\(self.oidcIssuer)/protocol/openid-connect/auth")!
                        var items = [
                            URLQueryItem(name: "client_id", value: self.oidcClientId),
                            URLQueryItem(name: "redirect_uri", value: redirectURI),
                            URLQueryItem(name: "response_type", value: "code"),
                            URLQueryItem(name: "scope", value: "openid profile email"),
                            URLQueryItem(name: "code_challenge", value: challenge),
                            URLQueryItem(name: "code_challenge_method", value: "S256"),
                            URLQueryItem(name: "state", value: state),
                        ]
                        if let action {
                            items.append(URLQueryItem(name: "kc_action", value: action))
                        }
                        comps.queryItems = items
                        if let authURL = comps.url {
                            self.pendingAuthURL = authURL
                            DispatchQueue.main.async { NSWorkspace.shared.open(authURL) }
                        }
                    }
                case .failed(let err):
                    self.cancelOIDCLogin(message: String(format: L("Couldn't start the local callback: %@"), err.localizedDescription))
                    completion(false)
                default:
                    break
                }
            }

            listener.newConnectionHandler = { [weak self] conn in
                conn.start(queue: .global(qos: .userInitiated))
                conn.receive(minimumIncompleteLength: 1, maximumLength: 8192) { data, _, _, _ in
                    defer { conn.cancel() }
                    guard let self, let data, let raw = String(data: data, encoding: .utf8) else { return }
                    let firstLine = raw.split(separator: "\r\n").first.map(String.init) ?? ""
                    let pathPart = firstLine.split(separator: " ").dropFirst().first.map(String.init) ?? ""
                    guard pathPart.hasPrefix("/callback") else {
                        let notFound = "HTTP/1.1 404 Not Found\r\nConnection: close\r\n\r\n"
                        conn.send(content: notFound.data(using: .utf8), completion: .contentProcessed { _ in })
                        return
                    }
                    let comps = URLComponents(string: "http://127.0.0.1\(pathPart)")
                    let code = comps?.queryItems?.first(where: { $0.name == "code" })?.value
                    let retState = comps?.queryItems?.first(where: { $0.name == "state" })?.value

                    let html = """
                    <!doctype html><html lang="\(Language.current.rawValue)"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1">
                    <title>\(L("Signed in · OFF42"))</title>
                    <style>
                    *{box-sizing:border-box}body{margin:0;min-height:100vh;display:flex;align-items:center;justify-content:center;background:#f3f5f7;color:#18212e;font-family:-apple-system,BlinkMacSystemFont,'Segoe UI',Roboto,Inter,sans-serif;padding:24px}
                    .card{background:#fff;border:1px solid #e1e6ec;border-radius:16px;padding:36px 32px;max-width:400px;width:100%;text-align:center;box-shadow:0 8px 28px rgba(16,24,40,.06)}
                    .icon{width:48px;height:48px;border-radius:999px;background:#e6f6ec;color:#166534;display:inline-flex;align-items:center;justify-content:center;margin-bottom:16px}
                    h1{margin:0 0 8px;font-size:21px;font-weight:700;letter-spacing:-.02em}
                    p{margin:0;font-size:14px;line-height:1.5;color:#526071}
                    </style></head><body><main class="card">
                    <div class="icon" aria-hidden="true"><svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.2" stroke-linecap="round" stroke-linejoin="round"><path d="M20 6 9 17l-5-5"/></svg></div>
                    <h1>\(L("Signed in"))</h1>
                    <p>\(L("You're signed in to OFF42. You can close this tab and return to the app."))</p>
                    </main><script>try{history.replaceState(null,'','/callback')}catch(e){}</script></body></html>
                    """
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n\(html)"
                    conn.send(content: resp.data(using: .utf8), completion: .contentProcessed { _ in })
                    DispatchQueue.main.async { NSApp.activate(ignoringOtherApps: true) }

                    self.loginTimeoutWork?.cancel()
                    self.loginTimeoutWork = nil
                    self.loopbackListener?.cancel()
                    self.loopbackListener = nil
                    self.pendingAuthURL = nil

                    if let code, retState == self.pendingState {
                        self.exchangeOIDCCode(code: code, completion: completion)
                    } else {
                        DispatchQueue.main.async {
                            self.busy = false
                            self.errorMessage = L("Sign-in was canceled or the state didn't match")
                            completion(false)
                        }
                    }
                }
            }
            listener.start(queue: .global(qos: .userInitiated))
        } catch {
            busy = false
            errorMessage = String(format: L("Couldn't start the local callback: %@"), error.localizedDescription)
            completion(false)
        }
    }

    private func exchangeOIDCCode(code: String, completion: @escaping (Bool) -> Void) {
        guard let url = URL(string: "\(oidcIssuer)/protocol/openid-connect/token"),
              let verifier = pendingVerifier,
              let redirectURI = pendingRedirectURI else {
            DispatchQueue.main.async { self.busy = false; completion(false) }
            return
        }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        var comps = URLComponents()
        comps.queryItems = [
            URLQueryItem(name: "grant_type", value: "authorization_code"),
            URLQueryItem(name: "client_id", value: oidcClientId),
            URLQueryItem(name: "code", value: code),
            URLQueryItem(name: "redirect_uri", value: redirectURI),
            URLQueryItem(name: "code_verifier", value: verifier),
        ]
        req.httpBody = comps.percentEncodedQuery?.data(using: .utf8)

        URLSession.shared.dataTask(with: req) { [weak self] data, resp, err in
            DispatchQueue.main.async {
                guard let self else { return }
                self.busy = false
                if let err { self.errorMessage = err.localizedDescription; completion(false); return }
                guard let data,
                      ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                      let access = obj["access_token"] as? String else {
                    self.errorMessage = self.extractError(data, fallback: L("Couldn't exchange the OIDC code"))
                    completion(false)
                    return
                }
                let idToken = (obj["id_token"] as? String) ?? access
                let claims = Self.decodeJWTPayload(idToken) ?? Self.decodeJWTPayload(access) ?? [:]
                self.account.userId = (claims["sub"] as? String) ?? self.account.userId
                self.account.dnccId = (claims["dnn_id"] as? String) ?? (claims["dncc_id"] as? String) ?? ""
                self.account.sessionToken = access
                self.account.refreshToken = (obj["refresh_token"] as? String) ?? ""
                self.account.primaryEmail = ((claims["email"] as? String) ?? "").lowercased()
                self.account.emailVerified = (claims["email_verified"] as? Bool) ?? false
                self.account.phone = (claims["phone_number"] as? String) ?? ""
                self.account.phoneVerified = (claims["phone_number_verified"] as? Bool) ?? false
                self.account.callsAllowed = (claims["calls_allowed"] as? Bool) ?? true
                let fn = (claims["given_name"] as? String) ?? ""
                let ln = (claims["family_name"] as? String) ?? ""
                let full = (claims["name"] as? String) ?? [fn, ln].filter { !$0.isEmpty }.joined(separator: " ")
                self.account.firstName = fn
                self.account.lastName = ln
                self.account.displayName = full.isEmpty ? self.account.displayIdentifier : full
                self.account.provider = "login.dannie.cc"
                self.save()
                self.syncIdentityToRelay()
                self.statusMessage = L("Signed in via login.dannie.cc")
                completion(true)
            }
        }.resume()
    }

    package static func decodeJWTPayload(_ jwt: String) -> [String: Any]? {
        let parts = jwt.split(separator: ".")
        guard parts.count >= 2 else { return nil }
        var b64 = String(parts[1])
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        while b64.count % 4 != 0 { b64 += "=" }
        guard let data = Data(base64Encoded: b64) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    package func openClientPassport() {
        startOIDCLogin(action: "dncc-passport") { _ in }
    }

    private func extractError(_ data: Data?, fallback: String) -> String {
        guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return fallback }
        if let errs = obj["errors"] as? [[String: Any]], let first = errs.first?["message"] as? String { return first }
        if let desc = obj["error_description"] as? String, !desc.isEmpty { return desc }
        if let msg = obj["message"] as? String, !msg.isEmpty { return msg }
        if let err = obj["error"] as? String, !err.isEmpty { return err }
        return fallback
    }

    private var refreshWaiters: [(String?) -> Void] = []

    /// Seconds until the token's `exp` (0 when unreadable).
    package static func secondsLeft(_ jwt: String, now: Date = Date()) -> TimeInterval {
        guard let exp = (decodeJWTPayload(jwt)?["exp"] as? NSNumber)?.doubleValue else { return 0 }
        return exp - now.timeIntervalSince1970
    }

    /// The access token for the COM42 relay. login.dannie.cc access tokens live five minutes: a minute before expiry
    /// it is renewed with the refresh token (one request for all waiting callers; a new refresh token replaces the
    /// old one in the keychain). `nil` when not signed in or the renewal failed. Calls back on the main queue.
    package func withFreshToken(_ completion: @escaping (String?) -> Void) {
        guard Thread.isMainThread else { DispatchQueue.main.async { self.withFreshToken(completion) }; return }
        guard account.isSignedIn else { completion(nil); return }
        if Self.secondsLeft(account.sessionToken) > 60 { completion(account.sessionToken); return }
        guard !account.refreshToken.isEmpty, let url = URL(string: "\(oidcIssuer)/protocol/openid-connect/token") else {
            completion(nil)
            return
        }
        let session = account.refreshToken
        refreshWaiters.append(completion)
        guard refreshWaiters.count == 1 else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/x-www-form-urlencoded", forHTTPHeaderField: "Content-Type")
        var form = URLComponents()
        form.queryItems = [
            URLQueryItem(name: "grant_type", value: "refresh_token"),
            URLQueryItem(name: "client_id", value: oidcClientId),
            URLQueryItem(name: "refresh_token", value: account.refreshToken),
        ]
        req.httpBody = form.percentEncodedQuery?.data(using: .utf8)
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, _ in
            DispatchQueue.main.async {
                guard let self else { return }
                var token: String?
                if self.account.refreshToken == session, let data, ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300,
                   let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                   let access = obj["access_token"] as? String {
                    self.account.sessionToken = access
                    if let refresh = obj["refresh_token"] as? String, !refresh.isEmpty { self.account.refreshToken = refresh }
                    let claims = Self.decodeJWTPayload(access) ?? [:]
                    if let calls = claims["calls_allowed"] as? Bool { self.account.callsAllowed = calls }
                    self.save()
                    token = access
                }
                let waiters = self.refreshWaiters
                self.refreshWaiters = []
                waiters.forEach { $0(token) }
            }
        }.resume()
    }

    /// Creates or refreshes this account's COM42 directory entry. The relay takes `sub`, `dncc_id` and the name from
    /// the verified access token; the body only offers a display name for tokens without one. Email and phone stay
    /// with login.dannie.cc.
    package func syncIdentityToRelay() {
        guard account.isSignedIn else { return }
        let base = relayBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)/api/users/sync-dnn") else { return }
        let payload: [String: Any] = ["displayName": account.displayName]
        withFreshToken { token in
            guard let token else { return }
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue("OFF42/1.0", forHTTPHeaderField: "User-Agent")
            req.setValue("Bearer \(token)", forHTTPHeaderField: "Authorization")
            req.httpBody = try? JSONSerialization.data(withJSONObject: payload)
            URLSession.shared.dataTask(with: req).resume()
        }
    }

    /// The profile comes from the login.dannie.cc tokens; there is nothing to fetch between sign-ins.
    package func refreshProfile() {}

    /// Deletes the Dannie account on login.dannie.cc (its own confirmation page), then signs out here.
    package func deleteAccountOnline() {
        startOIDCLogin(action: "zp-delete-account") { [weak self] _ in self?.deleteAccountLocallyAndRelay { _ in } }
    }

    /// Removes this account's COM42 directory entry (the relay identifies it by the access token alone), then signs out.
    package func deleteAccountLocallyAndRelay(completion: @escaping (Bool) -> Void) {
        let base = relayBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard account.isSignedIn, let url = URL(string: "\(base)/api/users/unlink-dnn") else {
            signOutLocally()
            completion(true)
            return
        }
        let current = account.sessionToken
        withFreshToken { [weak self] token in
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.setValue("Bearer \(token ?? current)", forHTTPHeaderField: "Authorization")
            req.httpBody = Data("{}".utf8)
            URLSession.shared.dataTask(with: req).resume()
            self?.signOutLocally()
            completion(true)
        }
    }
}

// MARK: - Unified Single-Click Dannie / OFF42 Sign-In (RFC 8252 Browser OIDC PKCE)

package struct OFF42SignInCard: View {
    @ObservedObject package var store = OFF42AccountStore.shared
    package var onSignedIn: (() -> Void)? = nil

    package init(onSignedIn: (() -> Void)? = nil) { self.onSignedIn = onSignedIn }

    package var body: some View {
        VStack(spacing: 14) {
            AppleIconView("person.badge.shield.checkmark.fill", side: 40, solid: true)
                .foregroundStyle(Color(red: 0.31, green: 0.27, blue: 0.90))

            VStack(spacing: 4) {
                Text("Dannie / OFF42 ID").font(.system(size: 20, weight: .bold))
                Text(L("One sign-in for COM42, mail, calendar, notes and the AI agent"))
                    .font(.caption).foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }

            Button {
                store.startOIDCLogin(passportAction: false) { ok in
                    if ok { onSignedIn?() }
                }
            } label: {
                HStack(spacing: 8) {
                    AppleIconView("safari.fill", side: 16, solid: true)
                    Text(store.busy ? L("Waiting for sign-in in the browser…") : L("Sign in with login.dannie.cc"))
                        .fontWeight(.semibold)
                }
                .frame(maxWidth: .infinity)
                .padding(.vertical, 5)
            }
            .buttonStyle(.borderedProminent)
            .tint(Color(red: 0.31, green: 0.27, blue: 0.90))
            .controlSize(.large)
            .disabled(store.busy)

            if store.busy {
                HStack(spacing: 12) {
                    Button(L("Open browser again")) {
                        store.reopenPendingBrowserAuth()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Button(L("Cancel")) {
                        store.cancelOIDCLogin()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .keyboardShortcut(.cancelAction)
                }
            }

            Text(L("The sign-in page opens in your browser (email, phone, ID or Google). The app receives the token automatically after you sign in."))
                .font(.caption)
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)

            if let msg = store.statusMessage {
                Text(msg).font(.caption).foregroundStyle(.green).multilineTextAlignment(.center)
            }
            if let err = store.errorMessage {
                Text(err).font(.caption).foregroundStyle(.red).multilineTextAlignment(.center)
            }
        }
        .frame(width: 370)
    }
}

// MARK: - Unified Dannie / OFF42 ID Account Sheet

package struct OFF42AccountSheet: View {
    @Environment(\.dismiss) package var dismiss
    @ObservedObject package var store = OFF42AccountStore.shared
    package var onChanged: (() -> Void)? = nil

    package init(onChanged: (() -> Void)? = nil) { self.onChanged = onChanged }

    @State private var showDeleteConfirm = false

    package var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            if !store.account.isSignedIn {
                OFF42SignInCard(onSignedIn: {
                    onChanged?()
                    dismiss()
                })
            } else {
                manageView
            }

            HStack {
                if store.account.isSignedIn {
                    Button(L("Sign Out")) { store.signOutLocally(); onChanged?() }
                    Button(L("Remove from this Mac…"), role: .destructive) { showDeleteConfirm = true }
                    Button(L("Delete Account…"), role: .destructive) { store.deleteAccountOnline() }
                }
                Spacer()
                Button(L("Close")) { dismiss() }
            }
        }
        .padding(22)
        .frame(width: store.account.isSignedIn ? 460 : 420)
        .onAppear {
            store.errorMessage = nil; store.statusMessage = nil
            if store.account.isSignedIn { store.refreshProfile() }
        }
        .onDisappear {
            if store.busy { store.cancelOIDCLogin() }
        }
        .alert(L("Sign out and remove the profile from this Mac?"), isPresented: $showDeleteConfirm) {
            Button(L("Cancel"), role: .cancel) {}
            Button(L("Remove"), role: .destructive) {
                store.deleteAccountLocallyAndRelay { ok in if ok { onChanged?(); dismiss() } }
            }
        } message: {
            Text(L("You'll be signed out of all OFF42 apps on this Mac, and your profile will be removed from the COM42 directory."))
        }
    }

    private var manageView: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                VStack(alignment: .leading, spacing: 3) {
                    Text(store.account.displayName).font(.system(size: 14, weight: .semibold))
                    if !store.account.dnccId.isEmpty {
                        Text("Dannie ID: \(store.account.dnccId)").font(.system(size: 12, weight: .medium, design: .monospaced))
                    } else {
                        Text("ID: \(store.account.userId)").font(.system(size: 11, design: .monospaced)).foregroundStyle(.secondary)
                    }
                }
                Spacer()
                Button(L("Copy ID")) {
                    let id = store.account.dnccId.isEmpty ? store.account.userId : store.account.dnccId
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(id, forType: .string)
                    store.statusMessage = String(format: L("ID copied: %@"), id)
                }
                .buttonStyle(.bordered).controlSize(.mini)
            }
            .padding(10)
            .background(Color.secondary.opacity(0.08))
            .clipShape(RoundedRectangle(cornerRadius: 8))

            GroupBox(L("Account & contacts")) {
                VStack(alignment: .leading, spacing: 6) {
                    if !store.account.primaryEmail.isEmpty {
                        HStack {
                            Text(L("Email:")).foregroundStyle(.secondary)
                            Text(store.account.primaryEmail).fontWeight(.medium)
                            if store.account.emailVerified {
                                Image(systemName: "checkmark.seal.fill").foregroundStyle(.green).font(.caption)
                            }
                        }.font(.caption)
                    }
                    if !store.account.phone.isEmpty {
                        HStack {
                            Text(L("Phone:")).foregroundStyle(.secondary)
                            Text(store.account.phone).fontWeight(.medium)
                            if store.account.phoneVerified {
                                Image(systemName: "checkmark.seal.fill").foregroundStyle(.green).font(.caption)
                            }
                        }.font(.caption)
                    }
                    Divider()
                    Button {
                        store.openClientPassport()
                    } label: {
                        Label { Text(L("Account & contacts (email, phone, ID)")) } icon: { AppleIconView("arrow.up.right.square", side: 14) }
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                }
                .padding(6)
            }

            HStack(spacing: 6) {
                Group {
                    if store.account.callsAllowed { Image(systemName: "sparkles") }
                    else { AppleIconView("phone.down.fill", side: 15, solid: true) }
                }
                    .foregroundStyle(store.account.callsAllowed ? .indigo : .orange)
                Text(store.account.callsAllowed
                     ? L("Available: COM42 messenger, video calls and the AI agent (as your plan allows).")
                     : L("Calls aren't available in your location. All other services work without restrictions."))
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}

/// Drop-in unified Dannie / OFF42 ID sidebar footer button for offline apps (EML42, CAL42, NOT42).
package struct OFF42AccountSidebarFooter: View {
    @ObservedObject package var store = OFF42AccountStore.shared

    package init() {}
    @State private var showSheet = false

    package var body: some View {
        Button {
            if store.account.isSignedIn {
                showSheet = true
            } else {
                store.startOIDCLogin(passportAction: false) { _ in }
            }
        } label: {
            HStack(spacing: 8) {
                Circle()
                    .fill(store.account.isSignedIn ? Color.green.opacity(0.2) : Color.accentColor.opacity(0.16))
                    .frame(width: 24, height: 24)
                    .overlay(
                        Image(systemName: store.account.isSignedIn ? "person.fill.checkmark" : "person.crop.circle")
                            .font(.system(size: 11))
                            .foregroundStyle(store.account.isSignedIn ? Color.green : Color.accentColor)
                    )
                VStack(alignment: .leading, spacing: 1) {
                    Text(store.account.isSignedIn ? store.account.displayName : L("Sign in to Dannie ID"))
                        .font(.system(size: 11.5, weight: .medium))
                        .lineLimit(1)
                    Text(store.account.isSignedIn ? store.account.displayIdentifier : L("Offline · sign in for AI and COM42"))
                        .font(.system(size: 9.5))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                Spacer()
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 8)
        }
        .buttonStyle(.plain)
        .sheet(isPresented: $showSheet) { OFF42AccountSheet() }
    }
}

// MARK: - Unified OFF42 Thin Vector Toolbar Icons (24×24 grid, 1.6pt round stroke)

package enum OFF42Glyph {
    case compose, refresh, reply, forward, archive, trash, plus, importDoc, exportDoc, sidebarRight, globe
}

package struct OFF42ThinIcon: View {
    package let glyph: OFF42Glyph
    package var size: CGFloat = 16.5

    package init(glyph: OFF42Glyph, size: CGFloat = 16.5) { self.glyph = glyph; self.size = size }

    package var body: some View {
        Canvas { ctx, sz in
            let s = min(sz.width, sz.height) / 24.0
            var t = CGAffineTransform(scaleX: s, y: s)
            let p = CGMutablePath()
            switch glyph {
            case .compose:
                p.move(to: CGPoint(x: 11, y: 4.5)); p.addLine(to: CGPoint(x: 5.5, y: 4.5))
                p.addQuadCurve(to: CGPoint(x: 4, y: 6), control: CGPoint(x: 4, y: 4.5))
                p.addLine(to: CGPoint(x: 4, y: 18.5))
                p.addQuadCurve(to: CGPoint(x: 5.5, y: 20), control: CGPoint(x: 4, y: 20))
                p.addLine(to: CGPoint(x: 18, y: 20))
                p.addQuadCurve(to: CGPoint(x: 19.5, y: 18.5), control: CGPoint(x: 19.5, y: 20))
                p.addLine(to: CGPoint(x: 19.5, y: 13))
                p.move(to: CGPoint(x: 16.5, y: 3.8)); p.addLine(to: CGPoint(x: 20.2, y: 7.5))
                p.addLine(to: CGPoint(x: 11.5, y: 16.2)); p.addLine(to: CGPoint(x: 8, y: 16.5))
                p.addLine(to: CGPoint(x: 8.3, y: 13)); p.closeSubpath()
            case .refresh:
                p.addArc(center: CGPoint(x: 12, y: 12), radius: 7.2, startAngle: -.pi * 0.2, endAngle: .pi * 1.45, clockwise: false)
                p.move(to: CGPoint(x: 19.2, y: 5.5)); p.addLine(to: CGPoint(x: 19.2, y: 10)); p.addLine(to: CGPoint(x: 14.8, y: 10))
            case .reply:
                p.move(to: CGPoint(x: 9, y: 7)); p.addLine(to: CGPoint(x: 4, y: 11.5)); p.addLine(to: CGPoint(x: 9, y: 16))
                p.move(to: CGPoint(x: 4.5, y: 11.5)); p.addLine(to: CGPoint(x: 14.5, y: 11.5))
                p.addQuadCurve(to: CGPoint(x: 20, y: 17.5), control: CGPoint(x: 20, y: 11.5))
            case .forward:
                p.move(to: CGPoint(x: 15, y: 7)); p.addLine(to: CGPoint(x: 20, y: 11.5)); p.addLine(to: CGPoint(x: 15, y: 16))
                p.move(to: CGPoint(x: 19.5, y: 11.5)); p.addLine(to: CGPoint(x: 9.5, y: 11.5))
                p.addQuadCurve(to: CGPoint(x: 4, y: 17.5), control: CGPoint(x: 4, y: 11.5))
            case .archive:
                p.addRoundedRect(in: CGRect(x: 3.5, y: 4.5, width: 17, height: 4), cornerWidth: 1.2, cornerHeight: 1.2)
                p.move(to: CGPoint(x: 5, y: 8.5)); p.addLine(to: CGPoint(x: 5, y: 18.5))
                p.addQuadCurve(to: CGPoint(x: 6.5, y: 20), control: CGPoint(x: 5, y: 20))
                p.addLine(to: CGPoint(x: 17.5, y: 20))
                p.addQuadCurve(to: CGPoint(x: 19, y: 18.5), control: CGPoint(x: 19, y: 20))
                p.addLine(to: CGPoint(x: 19, y: 8.5))
                p.move(to: CGPoint(x: 9.5, y: 13)); p.addLine(to: CGPoint(x: 14.5, y: 13))
            case .trash:
                p.move(to: CGPoint(x: 4.5, y: 6.5)); p.addLine(to: CGPoint(x: 19.5, y: 6.5))
                p.move(to: CGPoint(x: 9.5, y: 6.5)); p.addLine(to: CGPoint(x: 9.5, y: 4.2)); p.addLine(to: CGPoint(x: 14.5, y: 4.2)); p.addLine(to: CGPoint(x: 14.5, y: 6.5))
                p.move(to: CGPoint(x: 6.5, y: 6.5)); p.addLine(to: CGPoint(x: 7.4, y: 19.5)); p.addLine(to: CGPoint(x: 16.6, y: 19.5)); p.addLine(to: CGPoint(x: 17.5, y: 6.5))
                p.move(to: CGPoint(x: 10.2, y: 10.5)); p.addLine(to: CGPoint(x: 10.2, y: 16))
                p.move(to: CGPoint(x: 13.8, y: 10.5)); p.addLine(to: CGPoint(x: 13.8, y: 16))
            case .plus:
                p.move(to: CGPoint(x: 12, y: 5)); p.addLine(to: CGPoint(x: 12, y: 19))
                p.move(to: CGPoint(x: 5, y: 12)); p.addLine(to: CGPoint(x: 19, y: 12))
            case .importDoc:
                p.move(to: CGPoint(x: 12, y: 4)); p.addLine(to: CGPoint(x: 12, y: 15))
                p.move(to: CGPoint(x: 8.2, y: 11.2)); p.addLine(to: CGPoint(x: 12, y: 15)); p.addLine(to: CGPoint(x: 15.8, y: 11.2))
                p.move(to: CGPoint(x: 4.5, y: 16)); p.addLine(to: CGPoint(x: 4.5, y: 19.5)); p.addLine(to: CGPoint(x: 19.5, y: 19.5)); p.addLine(to: CGPoint(x: 19.5, y: 16))
            case .exportDoc:
                p.move(to: CGPoint(x: 12, y: 15)); p.addLine(to: CGPoint(x: 12, y: 4))
                p.move(to: CGPoint(x: 8.2, y: 7.8)); p.addLine(to: CGPoint(x: 12, y: 4)); p.addLine(to: CGPoint(x: 15.8, y: 7.8))
                p.move(to: CGPoint(x: 4.5, y: 16)); p.addLine(to: CGPoint(x: 4.5, y: 19.5)); p.addLine(to: CGPoint(x: 19.5, y: 19.5)); p.addLine(to: CGPoint(x: 19.5, y: 16))
            case .sidebarRight:
                p.addRoundedRect(in: CGRect(x: 3.5, y: 4.5, width: 17, height: 15), cornerWidth: 2.2, cornerHeight: 2.2)
                p.move(to: CGPoint(x: 15, y: 4.5)); p.addLine(to: CGPoint(x: 15, y: 19.5))
            case .globe:
                p.addEllipse(in: CGRect(x: 4, y: 4, width: 16, height: 16))
                p.move(to: CGPoint(x: 4, y: 12)); p.addLine(to: CGPoint(x: 20, y: 12))
                p.addEllipse(in: CGRect(x: 8.2, y: 4, width: 7.6, height: 16))
            }
            if let scaled = p.copy(using: &t) {
                ctx.stroke(Path(scaled), with: .foreground, style: StrokeStyle(lineWidth: max(1.35, 1.65 * s), lineCap: .round, lineJoin: .round))
            }
        }
        .frame(width: size, height: size)
    }
}

package struct OFF42ToolbarIconButton: View {
    package let glyph: OFF42Glyph
    package let helpText: String
    package var tint: Color = .primary
    package var action: () -> Void

    package init(glyph: OFF42Glyph, helpText: String, tint: Color = .primary, action: @escaping () -> Void) {
        self.glyph = glyph; self.helpText = helpText; self.tint = tint; self.action = action
    }
    @State private var hovered = false

    package var body: some View {
        Button(action: action) {
            OFF42ThinIcon(glyph: glyph)
                .foregroundStyle(hovered ? tint : tint.opacity(0.82))
                .frame(width: 30, height: 28)
                .background(
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(hovered ? Color.primary.opacity(0.08) : Color.clear)
                )
                .contentShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(helpText)
    }
}

// MARK: - Tokens in the keychain

enum OFF42TokenKeychain {
    private static let service = "cc.off42.account"

    private static var query: [String: Any] {
        [kSecClass as String: kSecClassGenericPassword,
         kSecAttrService as String: service,
         kSecAttrAccount as String: "login.dannie.cc"]
    }

    static func write(access: String, refresh: String) -> OSStatus {
        guard let data = try? JSONEncoder().encode([access, refresh]) else { return errSecParam }
        let value = [kSecValueData as String: data]
        let status = SecItemUpdate(query as CFDictionary, value as CFDictionary)
        guard status == errSecItemNotFound else { return status }
        var item = query
        item[kSecValueData as String] = data
        item[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        let added = SecItemAdd(item as CFDictionary, nil)
        return added == errSecDuplicateItem ? SecItemUpdate(query as CFDictionary, value as CFDictionary) : added
    }

    static func read() -> (access: String, refresh: String)? {
        var request = query
        request[kSecReturnData as String] = true
        request[kSecMatchLimit as String] = kSecMatchLimitOne
        var item: CFTypeRef?
        guard SecItemCopyMatching(request as CFDictionary, &item) == errSecSuccess, let data = item as? Data,
              let pair = try? JSONDecoder().decode([String].self, from: data), pair.count == 2 else { return nil }
        return (pair[0], pair[1])
    }

    static func delete() {
        SecItemDelete(query as CFDictionary)
    }
}
