import AppKit
import Combine
import Foundation
import SwiftUI

/// Unified DNN / OFF42 ID account model shared across ALL OFF42 applications (COM42, EML42, CAL42, NOT42).
/// Authenticates against `https://api.dnn.cc/api` (`dnn-identity`) and mirrors contact-discovery metadata to `com.off42.cc`.
/// Persisted locally at `~/Library/Application Support/OFF42/account.json` so signing in once signs into all OFF42 apps.
struct OFF42Account: Codable, Equatable {
    var userId: String = ""
    var sessionToken: String = ""     // DNN JWT accessToken from https://api.dnn.cc/api
    var relayToken: String = ""       // Optional com.off42.cc secondary-email/relay token
    var displayName: String = NSFullUserName().isEmpty ? "User" : NSFullUserName()
    var firstName: String = ""
    var lastName: String = ""
    var username: String = ""
    var primaryEmail: String = ""
    var secondaryEmails: [String] = []
    var phone: String = ""
    var phoneVerified: Bool = false
    var provider: String = "dnn.cc"

    var isSignedIn: Bool { !userId.isEmpty && !sessionToken.isEmpty }
    var allEmails: [String] { (primaryEmail.isEmpty ? [] : [primaryEmail]) + secondaryEmails }
}

final class OFF42AccountStore: ObservableObject {
    static let shared = OFF42AccountStore()

    @Published var account = OFF42Account()
    @Published var smsAvailable = false
    @Published var statusMessage: String? = nil
    @Published var errorMessage: String? = nil
    @Published var busy = false

    let dnnAPIBase = "https://api.dnn.cc/api"
    var relayBaseURL = "https://com.off42.cc"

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
        statusMessage = "Вы вышли из аккаунта DNN / OFF42"
        if !tok.isEmpty, let url = URL(string: "\(dnnAPIBase)/auth/logout") {
            var req = URLRequest(url: url)
            req.httpMethod = "POST"
            req.setValue("Bearer \(tok)", forHTTPHeaderField: "Authorization")
            URLSession.shared.dataTask(with: req).resume()
        }
    }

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
        if let errs = obj["errors"] as? [[String: Any]], let first = errs.first?["message"] as? String {
            return first
        }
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

        let uid = (user["id"] as? String)
            ?? (user["sub"] as? String)
            ?? (user["userId"] as? String)
            ?? account.userId
        let fn = (user["firstName"] as? String) ?? ""
        let ln = (user["lastName"] as? String) ?? ""
        let full = [fn, ln].filter { !$0.isEmpty }.joined(separator: " ")
        let email = (user["email"] as? String) ?? account.primaryEmail

        account.userId = uid.isEmpty ? ("dnn-" + email.lowercased()) : uid
        account.sessionToken = accessToken
        account.firstName = fn
        account.lastName = ln
        account.displayName = full.isEmpty ? ((user["name"] as? String) ?? email.split(separator: "@").first.map(String.init) ?? account.displayName) : full
        account.primaryEmail = email.lowercased()
        account.provider = "dnn.cc"
        save()
        syncIdentityToRelay()
    }

    /// Mirrors the authenticated DNN userId + primaryEmail to `com.off42.cc` directory for COM42 contact lookup.
    func syncIdentityToRelay() {
        guard account.isSignedIn, !account.primaryEmail.isEmpty else { return }
        let base = relayBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)/api/users/sync-dnn") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("OFF42/1.0", forHTTPHeaderField: "User-Agent")
        let payload: [String: Any] = [
            "userId": account.userId,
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
                    // Some signup endpoints require email confirmation before issuing accessToken
                    self.statusMessage = "Аккаунт создан в dnn.cc! Проверьте почту для подтверждения и войдите."
                    completion(false)
                } else {
                    self.statusMessage = "Добро пожаловать в DNN / OFF42!"
                    completion(true)
                }
            }
        }.resume()
    }

    func refreshProfile() {
        guard !account.sessionToken.isEmpty, let req = makeDNNReq("/users/me") else { return }
        URLSession.shared.dataTask(with: req) { [weak self] data, resp, _ in
            guard let self, ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300,
                  let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
            DispatchQueue.main.async {
                self.parseDNNUser(obj, token: self.account.sessionToken)
            }
        }.resume()
    }

    func addLocalSecondaryEmail(_ email: String) {
        let e = email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard e.contains("@"), e != account.primaryEmail, !account.secondaryEmails.contains(e) else { return }
        account.secondaryEmails.append(e)
        save()
        syncIdentityToRelay()
        statusMessage = "Дополнительный email \(e) привязан к профилю"
    }

    func removeSecondaryEmail(_ email: String) {
        account.secondaryEmails.removeAll { $0 == email }
        save()
        syncIdentityToRelay()
        statusMessage = "Email \(email) отвязан"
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
        statusMessage = "Данные аккаунта удалены с устройства и из каталога COM42"
        completion(true)
    }
}

// MARK: - Unified DNN / OFF42 ID Account Sheet (Shared Across COM42, EML42, CAL42, NOT42)

struct OFF42AccountSheet: View {
    @Environment(\.dismiss) var dismiss
    @ObservedObject var store = OFF42AccountStore.shared
    var onChanged: (() -> Void)? = nil

    @State private var mode = 0 // 0 = Вход, 1 = Регистрация
    @State private var email = ""
    @State private var password = ""
    @State private var firstName = ""
    @State private var lastName = ""
    @State private var newSecondaryEmail = ""
    @State private var showDeleteConfirm = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text("DNN / OFF42 ID").font(.title3.bold())
                    Text("Единый аккаунт для всех приложений dnn.cc и OFF42")
                        .font(.caption).foregroundStyle(.secondary)
                }
                Spacer()
                Text("api.dnn.cc")
                    .font(.system(size: 10.5, design: .monospaced))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 7).padding(.vertical, 3)
                    .background(Color.secondary.opacity(0.12))
                    .clipShape(Capsule())
            }

            if !store.account.isSignedIn {
                authView
            } else {
                manageAccountView
            }

            if let msg = store.statusMessage {
                Text(msg).font(.caption).foregroundStyle(.green)
            }
            if let err = store.errorMessage {
                Text(err).font(.caption).foregroundStyle(.red)
            }

            HStack {
                if store.account.isSignedIn {
                    Button("Выйти") {
                        store.signOutLocally()
                        onChanged?()
                    }
                    Button("Удалить аккаунт…", role: .destructive) {
                        showDeleteConfirm = true
                    }
                }
                Spacer()
                Button("Закрыть") { dismiss() }
            }
        }
        .padding(22)
        .frame(width: 470)
        .onAppear {
            store.errorMessage = nil
            store.statusMessage = nil
            if store.account.isSignedIn { store.refreshProfile() }
        }
        .alert("Удалить аккаунт?", isPresented: $showDeleteConfirm) {
            Button("Отмена", role: .cancel) {}
            Button("Удалить", role: .destructive) {
                store.deleteAccountLocallyAndRelay { ok in
                    if ok { onChanged?(); dismiss() }
                }
            }
        } message: {
            Text("Вы выйдете из всех приложений OFF42 на этом Mac, и ваш профиль будет удалён из каталога COM42. Полное удаление учётной записи dnn.cc также доступно в кабинете dnn.cc.")
        }
    }

    private var authView: some View {
        VStack(alignment: .leading, spacing: 12) {
            Picker("", selection: $mode) {
                Text("Вход в dnn.cc").tag(0)
                Text("Регистрация").tag(1)
            }
            .pickerStyle(.segmented)

            Form {
                TextField("Основной email", text: $email)
                SecureField("Пароль", text: $password)
                if mode == 1 {
                    TextField("Имя (латиницей, мин. 2 символа)", text: $firstName)
                    TextField("Фамилия (латиницей, мин. 2 символа)", text: $lastName)
                }
            }
            .formStyle(.grouped)

            if mode == 1 {
                Text("Пароль: минимум 8 символов, заглавная и строчная буква, цифра и спецсимвол.")
                    .font(.caption2).foregroundStyle(.secondary)
            }

            HStack {
                if mode == 0 {
                    Button(store.busy ? "Вход…" : "Войти") {
                        store.loginWithDNN(email: email, password: password) { ok in
                            if ok { onChanged?(); dismiss() }
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.busy || !email.contains("@") || password.isEmpty)
                } else {
                    Button(store.busy ? "Регистрация…" : "Создать аккаунт dnn.cc") {
                        store.signupWithDNN(email: email, password: password, firstName: firstName, lastName: lastName) { ok in
                            if ok { onChanged?(); dismiss() }
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.busy || !email.contains("@") || password.count < 8 || firstName.count < 2 || lastName.count < 2)
                }

                Spacer()

                Button("Войти через Google") {
                    if let u = URL(string: "https://api.dnn.cc/api/auth/google") {
                        NSWorkspace.shared.open(u)
                    }
                }
                .buttonStyle(.bordered)
            }
        }
    }

    private var manageAccountView: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                VStack(alignment: .leading, spacing: 2) {
                    Text(store.account.displayName).font(.system(size: 14, weight: .semibold))
                    Text("ID: \(store.account.userId)").font(.system(size: 11, design: .monospaced)).foregroundStyle(.secondary)
                }
                Spacer()
                Button("Копировать ID") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(store.account.userId, forType: .string)
                    store.statusMessage = "ID скопирован: \(store.account.userId)"
                }
                .buttonStyle(.bordered).controlSize(.mini)
            }
            .padding(10)
            .background(Color.secondary.opacity(0.08))
            .clipShape(RoundedRectangle(cornerRadius: 8))

            GroupBox("Email адреса (вход по основному)") {
                VStack(alignment: .leading, spacing: 8) {
                    HStack {
                        Text(store.account.primaryEmail).font(.system(size: 13, weight: .semibold))
                        Text("Основной (dnn.cc)").font(.caption2).padding(.horizontal, 6).padding(.vertical, 2)
                            .background(Color.accentColor.opacity(0.18)).clipShape(Capsule())
                        Spacer()
                    }
                    ForEach(store.account.secondaryEmails, id: \.self) { sec in
                        HStack {
                            Text(sec).font(.system(size: 12.5))
                            Spacer()
                            Button("Удалить", role: .destructive) {
                                store.removeSecondaryEmail(sec)
                                onChanged?()
                            }
                            .buttonStyle(.borderless).font(.caption)
                        }
                    }
                    Divider()
                    HStack(spacing: 6) {
                        TextField("Дополнительный email…", text: $newSecondaryEmail).textFieldStyle(.roundedBorder)
                        Button("Добавить") {
                            store.addLocalSecondaryEmail(newSecondaryEmail)
                            newSecondaryEmail = ""
                            onChanged?()
                        }
                        .disabled(!newSecondaryEmail.contains("@"))
                    }
                }
                .padding(6)
            }

            GroupBox("Телефон (SMS-вход)") {
                HStack {
                    Text("Регистрация и вход по телефону появятся сразу после добавления SMS-шлюза в dnn-identity.")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                }
                .padding(6)
            }
        }
    }
}

/// Drop-in unified DNN / OFF42 ID sidebar footer button for EML42, CAL42, NOT42.
struct OFF42AccountSidebarFooter: View {
    @ObservedObject var store = OFF42AccountStore.shared
    @State private var showSheet = false

    var body: some View {
        Button { showSheet = true } label: {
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
                    Text(store.account.isSignedIn ? store.account.displayName : "Войти в DNN / OFF42")
                        .font(.system(size: 11.5, weight: .medium))
                        .lineLimit(1)
                    Text(store.account.isSignedIn ? store.account.primaryEmail : "Единый аккаунт dnn.cc")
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
