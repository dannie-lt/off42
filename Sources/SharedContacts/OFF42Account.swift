import AppKit
import Combine
import CryptoKit
import Foundation
import Network
import SwiftUI

/// Unified Dannie / OFF42 ID account model shared across ALL OFF42 applications (COM42, EML42, CAL42, NOT42).
/// Integrates with `dannie-login` OIDC (`https://login.dannie.cc/realms/projects`, multi-identifier: email / E.164 phone / DN-XXXXXX)
/// and `https://api.dnn.cc/api` (`dnn-identity`).
/// Persisted once at `~/Library/Application Support/OFF42/account.json` so signing in once unlocks all OFF42 apps.
struct OFF42Account: Codable, Equatable {
    var userId: String = ""           // OIDC `sub` (immutable UUID)
    var dnccId: String = ""           // Short ID `DNN-XXXXXXXXXX` (DNN + 10 digits) from `dncc_id` / `dnn_id` claim
    var sessionToken: String = ""     // OIDC / DNN access_token
    var refreshToken: String = ""     // OIDC refresh_token
    var displayName: String = NSFullUserName().isEmpty ? "User" : NSFullUserName()
    var firstName: String = ""
    var lastName: String = ""
    var username: String = ""
    var primaryEmail: String = ""
    var emailVerified: Bool = false
    var secondaryEmails: [String] = []
    var phone: String = ""            // Normalized E.164 (`phone_number` claim)
    var phoneVerified: Bool = false   // `phone_number_verified` claim
    var callsAllowed: Bool = true     // `calls_allowed` OIDC claim (false in call-restricted jurisdictions)
    var subscriptionTier: String = "free"
    var provider: String = "login.dannie.cc"

    init() {}

    init(from decoder: Decoder) throws {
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

    var isSignedIn: Bool { !userId.isEmpty && !sessionToken.isEmpty }
    var displayIdentifier: String {
        if !dnccId.isEmpty { return dnccId }
        if !primaryEmail.isEmpty { return primaryEmail }
        if !phone.isEmpty { return phone }
        return userId
    }
    var allEmails: [String] { (primaryEmail.isEmpty ? [] : [primaryEmail]) + secondaryEmails }
}

final class OFF42AccountStore: ObservableObject {
    static let shared = OFF42AccountStore()

    @Published var account = OFF42Account()
    @Published var statusMessage: String? = nil
    @Published var errorMessage: String? = nil
    @Published var busy = false

    let oidcIssuer = "https://login.dannie.cc/realms/projects"
    let oidcClientId = "off42"
    let dnnAPIBase = "https://api.dnn.cc/api"
    var relayBaseURL = "https://com.off42.cc"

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

    init() {
        load()
    }

    func load() {
        guard let d = try? Data(contentsOf: fileURL),
              let acc = try? JSONDecoder().decode(OFF42Account.self, from: d) else { return }
        account = acc
    }

    func save() {
        if let d = try? JSONEncoder().encode(account) {
            try? d.write(to: fileURL, options: .atomic)
        }
    }

    func signOutLocally() {
        let tok = account.sessionToken
        account = OFF42Account()
        try? FileManager.default.removeItem(at: fileURL)
        statusMessage = "Вы вышли из единого аккаунта Dannie ID"
        if !tok.isEmpty, let url = URL(string: "\(dnnAPIBase)/auth/logout") {
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            URLSession.shared.dataTask(with: req).resume()
        }
    }

    func cancelOIDCLogin(message: String? = nil) {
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

    func reopenPendingBrowserAuth() {
        if let url = pendingAuthURL {
            NSWorkspace.shared.open(url)
        }
    }

    // MARK: - Unified OIDC PKCE Sign-In (login.dannie.cc — Email / Phone / DN-XXXXXX / Google)

    func startOIDCLogin(passportAction: Bool = false, completion: @escaping (Bool) -> Void) {
        cancelOIDCLogin()
        errorMessage = nil
        statusMessage = "Открываю единый вход login.dannie.cc…"
        busy = true

        // Auto-cancel if user closes browser tab without signing in (3 min).
        let timeout = DispatchWorkItem { [weak self] in
            self?.cancelOIDCLogin(message: "Время ожидания входа истекло. Попробуйте ещё раз.")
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
                        let redirectURI = "http://127.0.0.1:\(port)/callback"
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
                        if passportAction {
                            items.append(URLQueryItem(name: "kc_action", value: "dncc-passport"))
                        }
                        comps.queryItems = items
                        if let authURL = comps.url {
                            self.pendingAuthURL = authURL
                            DispatchQueue.main.async { NSWorkspace.shared.open(authURL) }
                        }
                    }
                case .failed(let err):
                    self.cancelOIDCLogin(message: "Не удалось запустить локальный callback: \(err.localizedDescription)")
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

                    let html = "<html><body style='font-family:-apple-system;text-align:center;padding:48px;background:#141416;color:#f2f2f5'><h2>Вход выполнен</h2><p>Можете вернуться в приложение OFF42.</p></body></html>"
                    let resp = "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nConnection: close\r\n\r\n\(html)"
                    conn.send(content: resp.data(using: .utf8), completion: .contentProcessed { _ in })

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
                            self.errorMessage = "Вход отменён или неверный state"
                            completion(false)
                        }
                    }
                }
            }
            listener.start(queue: .global(qos: .userInitiated))
        } catch {
            busy = false
            errorMessage = "Не удалось запустить локальный callback: \(error.localizedDescription)"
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
                    self.errorMessage = self.extractError(data, fallback: "Не удалось обменять код OIDC")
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
                self.statusMessage = "Вход выполнен через login.dannie.cc"
                completion(true)
            }
        }.resume()
    }

    static func decodeJWTPayload(_ jwt: String) -> [String: Any]? {
        let parts = jwt.split(separator: ".")
        guard parts.count >= 2 else { return nil }
        var b64 = String(parts[1])
            .replacingOccurrences(of: "-", with: "+")
            .replacingOccurrences(of: "_", with: "/")
        while b64.count % 4 != 0 { b64 += "=" }
        guard let data = Data(base64Encoded: b64) else { return nil }
        return (try? JSONSerialization.jsonObject(with: data)) as? [String: Any]
    }

    func openClientPassport() {
        if account.provider == "login.dannie.cc" {
            startOIDCLogin(passportAction: true) { _ in }
        } else if let url = URL(string: "\(oidcIssuer)/account") {
            NSWorkspace.shared.open(url)
        }
    }

    // MARK: - Direct DNN Gateway Auth (https://api.dnn.cc/api)

    private func makeDNNReq(_ path: String, method: String = "GET", body: [String: Any]? = nil) -> URLRequest? {
        guard let url = URL(string: "\(dnnAPIBase)\(path)") else { return nil }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.setValue("OFF42/1.0", forHTTPHeaderField: "User-Agent")
        if !account.sessionToken.isEmpty {
            req.setValue("Bearer \(account.sessionToken)", forHTTPHeaderField: "Authorization")
        }
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        return req
    }

    private func extractError(_ data: Data?, fallback: String) -> String {
        guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return fallback }
        if let errs = obj["errors"] as? [[String: Any]], let first = errs.first?["message"] as? String { return first }
        if let desc = obj["error_description"] as? String, !desc.isEmpty { return desc }
        if let msg = obj["message"] as? String, !msg.isEmpty { return msg }
        if let err = obj["error"] as? String, !err.isEmpty { return err }
        return fallback
    }

    private func parseDNNUser(_ raw: [String: Any], token: String?) {
        let root = (raw["data"] as? [String: Any]) ?? raw
        let user = (root["user"] as? [String: Any]) ?? root
        let accessToken = token
            ?? (root["accessToken"] as? String)
            ?? (root["access_token"] as? String)
            ?? (root["token"] as? String)
            ?? account.sessionToken

        let uid = (user["id"] as? String) ?? (user["sub"] as? String) ?? (user["userId"] as? String) ?? account.userId
        let fn = (user["firstName"] as? String) ?? ""
        let ln = (user["lastName"] as? String) ?? ""
        let full = [fn, ln].filter { !$0.isEmpty }.joined(separator: " ")
        let email = (user["email"] as? String) ?? account.primaryEmail

        account.userId = uid.isEmpty ? ("dnn-" + email.lowercased()) : uid
        account.dnccId = (user["dnn_id"] as? String) ?? (user["dnnId"] as? String) ?? (user["dncc_id"] as? String) ?? (user["dnccId"] as? String) ?? account.dnccId
        account.sessionToken = accessToken
        account.firstName = fn
        account.lastName = ln
        account.displayName = full.isEmpty ? ((user["name"] as? String) ?? email.split(separator: "@").first.map(String.init) ?? account.displayName) : full
        account.primaryEmail = email.lowercased()
        if let ph = user["phoneNumber"] as? String ?? user["phone_number"] as? String { account.phone = ph }
        if let pv = user["phoneVerified"] as? Bool ?? user["phone_number_verified"] as? Bool { account.phoneVerified = pv }
        account.provider = "api.dnn.cc"
        save()
        syncIdentityToRelay()
    }

    func syncIdentityToRelay() {
        guard account.isSignedIn else { return }
        let base = relayBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)/api/users/sync-dnn") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("OFF42/1.0", forHTTPHeaderField: "User-Agent")
        let payload: [String: Any] = [
            "userId": account.userId,
            "dnccId": account.dnccId,
            "primaryEmail": account.primaryEmail,
            "displayName": account.displayName,
            "phone": account.phone,
            "secondaryEmails": account.secondaryEmails,
        ]
        req.httpBody = try? JSONSerialization.data(withJSONObject: payload)
        URLSession.shared.dataTask(with: req).resume()
    }

    func loginWithDNN(email: String, password: String, completion: @escaping (Bool) -> Void) {
        errorMessage = nil; statusMessage = nil; busy = true
        guard let req = makeDNNReq("/auth/login", method: "POST", body: [
            "email": email.trimmingCharacters(in: .whitespacesAndNewlines),
            "password": password,
        ]) else { busy = false; completion(false); return }
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, err in
            DispatchQueue.main.async {
                guard let self else { return }
                self.busy = false
                if let err { self.errorMessage = err.localizedDescription; completion(false); return }
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 500
                guard code < 300, let data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                    self.errorMessage = self.extractError(data, fallback: "Неверный email или пароль (\(code))")
                    completion(false)
                    return
                }
                self.parseDNNUser(obj, token: nil)
                self.statusMessage = "Вход выполнен через dnn.cc"
                self.refreshProfile()
                completion(true)
            }
        }.resume()
    }

    func signupWithDNN(email: String, password: String, firstName: String, lastName: String, completion: @escaping (Bool) -> Void) {
        errorMessage = nil; statusMessage = nil; busy = true
        guard let req = makeDNNReq("/auth/signup", method: "POST", body: [
            "email": email.trimmingCharacters(in: .whitespacesAndNewlines),
            "password": password,
            "confirmPassword": password,
            "firstName": firstName.trimmingCharacters(in: .whitespacesAndNewlines),
            "lastName": lastName.trimmingCharacters(in: .whitespacesAndNewlines),
        ]) else { busy = false; completion(false); return }
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, err in
            DispatchQueue.main.async {
                guard let self else { return }
                self.busy = false
                if let err { self.errorMessage = err.localizedDescription; completion(false); return }
                let code = (resp as? HTTPURLResponse)?.statusCode ?? 500
                guard code < 300, let data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else {
                    self.errorMessage = self.extractError(data, fallback: "Ошибка регистрации (\(code))")
                    completion(false)
                    return
                }
                self.parseDNNUser(obj, token: nil)
                if self.account.sessionToken.isEmpty {
                    self.statusMessage = "Аккаунт создан! Подтвердите email и войдите."
                    completion(false)
                } else {
                    self.statusMessage = "Добро пожаловать в Dannie / OFF42!"
                    completion(true)
                }
            }
        }.resume()
    }

    func refreshProfile() {
        guard !account.sessionToken.isEmpty, account.provider == "api.dnn.cc", let req = makeDNNReq("/users/me") else { return }
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, _ in
            guard let self, ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300,
                  let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
            DispatchQueue.main.async { self.parseDNNUser(obj, token: self.account.sessionToken) }
        }.resume()
    }

    func deleteAccountLocallyAndRelay(completion: @escaping (Bool) -> Void) {
        let uid = account.userId
        let base = relayBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        if !uid.isEmpty, let url = URL(string: "\(base)/api/users/unlink-dnn") {
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: ["userId": uid])
            URLSession.shared.dataTask(with: req).resume()
        }
        signOutLocally()
        completion(true)
    }
}

// MARK: - Unified Single-Click Dannie / OFF42 Sign-In (RFC 8252 Browser OIDC PKCE)

struct OFF42SignInCard: View {
    @ObservedObject var store = OFF42AccountStore.shared
    var onSignedIn: (() -> Void)? = nil

    var body: some View {
        VStack(spacing: 14) {
            Image(systemName: "person.badge.shield.checkmark.fill")
                .font(.system(size: 36))
                .foregroundStyle(Color(red: 0.31, green: 0.27, blue: 0.90))

            VStack(spacing: 4) {
                Text("Dannie / OFF42 ID").font(.system(size: 20, weight: .bold))
                Text("Один вход для COM42, почты, календаря, заметок и AI-агента")
                    .font(.caption).foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
            }

            Button {
                store.startOIDCLogin(passportAction: false) { ok in
                    if ok { onSignedIn?() }
                }
            } label: {
                HStack(spacing: 8) {
                    Image(systemName: "safari.fill")
                    Text(store.busy ? "Ожидание входа в браузере…" : "Войти через login.dannie.cc")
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
                    Button("Открыть браузер ещё раз") {
                        store.reopenPendingBrowserAuth()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)

                    Button("Отмена") {
                        store.cancelOIDCLogin()
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .keyboardShortcut(.cancelAction)
                }
            }

            Text("Откроется единая страница входа (Email, телефон, ID или Google). После входа приложение получит токен автоматически.")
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

struct OFF42AccountSheet: View {
    @Environment(\.dismiss) var dismiss
    @ObservedObject var store = OFF42AccountStore.shared
    var onChanged: (() -> Void)? = nil

    @State private var showDeleteConfirm = false

    var body: some View {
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
                    Button("Выйти") { store.signOutLocally(); onChanged?() }
                    Button("Удалить локально…", role: .destructive) { showDeleteConfirm = true }
                }
                Spacer()
                Button("Закрыть") { dismiss() }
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
        .alert("Выйти и удалить профиль с устройства?", isPresented: $showDeleteConfirm) {
            Button("Отмена", role: .cancel) {}
            Button("Удалить", role: .destructive) {
                store.deleteAccountLocallyAndRelay { ok in if ok { onChanged?(); dismiss() } }
            }
        } message: {
            Text("Вы выйдете из всех приложений OFF42 на этом Mac, а профиль будет удалён из каталога COM42.")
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
                Button("Копировать ID") {
                    let id = store.account.dnccId.isEmpty ? store.account.userId : store.account.dnccId
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(id, forType: .string)
                    store.statusMessage = "ID скопирован: \(id)"
                }
                .buttonStyle(.bordered).controlSize(.mini)
            }
            .padding(10)
            .background(Color.secondary.opacity(0.08))
            .clipShape(RoundedRectangle(cornerRadius: 8))

            GroupBox("Контакты и Паспорт аккаунта") {
                VStack(alignment: .leading, spacing: 6) {
                    if !store.account.primaryEmail.isEmpty {
                        HStack {
                            Text("Email:").foregroundStyle(.secondary)
                            Text(store.account.primaryEmail).fontWeight(.medium)
                            if store.account.emailVerified {
                                Image(systemName: "checkmark.seal.fill").foregroundStyle(.green).font(.caption)
                            }
                        }.font(.caption)
                    }
                    if !store.account.phone.isEmpty {
                        HStack {
                            Text("Телефон:").foregroundStyle(.secondary)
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
                        Label("Аккаунт и контакты (email, телефон, ID)", systemImage: "arrow.up.right.square")
                            .font(.caption)
                    }
                    .buttonStyle(.bordered)
                }
                .padding(6)
            }

            HStack(spacing: 6) {
                Image(systemName: store.account.callsAllowed ? "sparkles" : "phone.down.fill")
                    .foregroundStyle(store.account.callsAllowed ? .indigo : .orange)
                Text(store.account.callsAllowed
                     ? "Доступны: мессенджер COM42, видеозвонки и AI-агент (в рамках подписки)."
                     : "Сервис звонков недоступен в вашей локации. Все остальные сервисы работают без ограничений.")
                    .font(.caption).foregroundStyle(.secondary)
            }
        }
    }
}

/// Drop-in unified Dannie / OFF42 ID sidebar footer button for offline apps (EML42, CAL42, NOT42).
struct OFF42AccountSidebarFooter: View {
    @ObservedObject var store = OFF42AccountStore.shared
    @State private var showSheet = false

    var body: some View {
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
                    Text(store.account.isSignedIn ? store.account.displayName : "Войти в Dannie ID")
                        .font(.system(size: 11.5, weight: .medium))
                        .lineLimit(1)
                    Text(store.account.isSignedIn ? store.account.displayIdentifier : "Офлайн-режим · вход для AI и COM42")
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
