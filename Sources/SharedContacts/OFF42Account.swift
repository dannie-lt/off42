import Combine
import Foundation
import SwiftUI

/// Unified OFF42 ID account model shared across all OFF42 applications (COM42, EML42, CAL42, NOT42).
/// Persisted locally at `~/Library/Application Support/OFF42/account.json`.
struct OFF42Account: Codable, Equatable {
    var userId: String = ""
    var sessionToken: String = ""
    var displayName: String = NSFullUserName().isEmpty ? "User" : NSFullUserName()
    var username: String = ""
    var primaryEmail: String = ""
    var secondaryEmails: [String] = []
    var phone: String = ""
    var phoneVerified: Bool = false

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

    var baseURL: String = "https://com.off42.cc"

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
        account = OFF42Account()
        try? FileManager.default.removeItem(at: fileURL)
        statusMessage = "Вы вышли из аккаунта OFF42 ID"
    }

    private func makeReq(_ path: String, method: String = "GET", body: [String: Any]? = nil) -> URLRequest? {
        let base = baseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)\(path)") else { return nil }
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

    private func applyUserDict(_ u: [String: Any], token: String? = nil) {
        account.userId = (u["userId"] as? String) ?? account.userId
        if let token, !token.isEmpty { account.sessionToken = token }
        account.displayName = (u["displayName"] as? String) ?? account.displayName
        account.username = (u["username"] as? String) ?? ""
        account.primaryEmail = (u["primaryEmail"] as? String) ?? ""
        account.secondaryEmails = (u["secondaryEmails"] as? [String]) ?? []
        account.phone = (u["phone"] as? String) ?? ""
        account.phoneVerified = (u["phoneVerified"] as? Bool) ?? false
        save()
    }

    func refreshProfile() {
        guard account.isSignedIn, let req = makeReq("/api/account/me") else { return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
            guard let self, let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  (obj["ok"] as? Bool) == true,
                  let u = obj["user"] as? [String: Any] else { return }
            DispatchQueue.main.async {
                self.smsAvailable = (obj["smsAvailable"] as? Bool) ?? false
                self.applyUserDict(u)
            }
        }.resume()
    }

    func requestEmailCode(email: String, purpose: String = "login", completion: @escaping (Result<String?, Error>) -> Void) {
        errorMessage = nil; statusMessage = nil; busy = true
        guard let req = makeReq("/api/auth/request-email-code", method: "POST", body: [
            "email": email,
            "purpose": purpose,
        ]) else { busy = false; return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, err in
            DispatchQueue.main.async {
                self?.busy = false
                if let err { self?.errorMessage = err.localizedDescription; completion(.failure(err)); return }
                guard let data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
                if (obj["ok"] as? Bool) == true {
                    let preview = obj["devPreviewCode"] as? String
                    self?.statusMessage = preview != nil
                        ? "Код подтверждения (тест без SMTP): \(preview!)"
                        : "6-значный код отправлен на \(email)"
                    completion(.success(preview))
                } else {
                    let msg = (obj["error"] as? String) ?? "Не удалось отправить код"
                    self?.errorMessage = msg
                    completion(.failure(NSError(domain: "OFF42ID", code: 1, userInfo: [NSLocalizedDescriptionKey: msg])))
                }
            }
        }.resume()
    }

    func verifyEmailLogin(email: String, code: String, displayName: String, username: String, completion: @escaping (Bool) -> Void) {
        errorMessage = nil; busy = true
        guard let req = makeReq("/api/auth/verify-email-code", method: "POST", body: [
            "email": email,
            "code": code,
            "displayName": displayName,
            "username": username,
        ]) else { busy = false; completion(false); return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, err in
            DispatchQueue.main.async {
                self?.busy = false
                if let err { self?.errorMessage = err.localizedDescription; completion(false); return }
                guard let data,
                      let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { completion(false); return }
                if (obj["ok"] as? Bool) == true,
                   let tok = obj["sessionToken"] as? String,
                   let u = obj["user"] as? [String: Any] {
                    self?.applyUserDict(u, token: tok)
                    self?.statusMessage = "Вход выполнен"
                    completion(true)
                } else {
                    self?.errorMessage = (obj["error"] as? String) ?? "Неверный код"
                    completion(false)
                }
            }
        }.resume()
    }

    func addSecondaryEmail(email: String, code: String, makePrimary: Bool = false, completion: @escaping (Bool) -> Void) {
        errorMessage = nil; busy = true
        guard let req = makeReq("/api/account/email/add", method: "POST", body: [
            "email": email,
            "code": code,
            "makePrimary": makePrimary,
        ]) else { busy = false; completion(false); return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
            DispatchQueue.main.async {
                self?.busy = false
                guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { completion(false); return }
                if (obj["ok"] as? Bool) == true, let u = obj["user"] as? [String: Any] {
                    self?.applyUserDict(u)
                    self?.statusMessage = "Email \(email) подтверждён и привязан"
                    completion(true)
                } else {
                    self?.errorMessage = (obj["error"] as? String) ?? "Ошибка привязки email"
                    completion(false)
                }
            }
        }.resume()
    }

    func setPrimaryEmail(_ email: String) {
        errorMessage = nil; busy = true
        guard let req = makeReq("/api/account/email/set-primary", method: "POST", body: ["email": email]) else { busy = false; return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
            DispatchQueue.main.async {
                self?.busy = false
                guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
                if (obj["ok"] as? Bool) == true, let u = obj["user"] as? [String: Any] {
                    self?.applyUserDict(u)
                    self?.statusMessage = "\(email) теперь основной email для входа"
                } else {
                    self?.errorMessage = (obj["error"] as? String) ?? "Ошибка"
                }
            }
        }.resume()
    }

    func removeEmail(_ email: String) {
        errorMessage = nil; busy = true
        guard let req = makeReq("/api/account/email/remove", method: "POST", body: ["email": email]) else { busy = false; return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
            DispatchQueue.main.async {
                self?.busy = false
                guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
                if (obj["ok"] as? Bool) == true, let u = obj["user"] as? [String: Any] {
                    self?.applyUserDict(u)
                    self?.statusMessage = "Email \(email) удалён из аккаунта"
                } else {
                    self?.errorMessage = (obj["error"] as? String) ?? "Нельзя удалить email"
                }
            }
        }.resume()
    }

    func removePhone() {
        errorMessage = nil; busy = true
        guard let req = makeReq("/api/account/phone/remove", method: "POST", body: [:]) else { busy = false; return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
            DispatchQueue.main.async {
                self?.busy = false
                guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
                if (obj["ok"] as? Bool) == true, let u = obj["user"] as? [String: Any] {
                    self?.applyUserDict(u)
                    self?.statusMessage = "Телефон отвязан"
                } else {
                    self?.errorMessage = (obj["error"] as? String) ?? "Нельзя удалить телефон"
                }
            }
        }.resume()
    }

    func deleteAccount(completion: @escaping (Bool) -> Void) {
        errorMessage = nil; busy = true
        guard let req = makeReq("/api/account/delete", method: "POST", body: [:]) else { busy = false; completion(false); return }
        URLSession.shared.dataTask(with: req) { [weak self] data, _, _ in
            DispatchQueue.main.async {
                self?.busy = false
                guard let data, let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { completion(false); return }
                if (obj["ok"] as? Bool) == true {
                    self?.signOutLocally()
                    self?.statusMessage = "Аккаунт OFF42 ID полностью удалён"
                    completion(true)
                } else {
                    self?.errorMessage = (obj["error"] as? String) ?? "Ошибка удаления аккаунта"
                    completion(false)
                }
            }
        }.resume()
    }
}

// MARK: - Shared OFF42 ID Login & Account Management Sheet (Reusable in COM42, EML42, CAL42, NOT42)

struct OFF42AccountSheet: View {
    @Environment(\.dismiss) var dismiss
    @ObservedObject var store = OFF42AccountStore.shared
    var onChanged: (() -> Void)? = nil

    @State private var loginEmail = ""
    @State private var loginName = NSFullUserName()
    @State private var loginUsername = ""
    @State private var loginCode = ""
    @State private var awaitingLoginCode = false

    @State private var newEmail = ""
    @State private var newEmailCode = ""
    @State private var awaitingNewEmailCode = false
    @State private var showDeleteConfirm = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Text("OFF42 ID").font(.title3.bold())
                Spacer()
                if store.account.isSignedIn {
                    Text("Единый аккаунт OFF42").font(.caption).foregroundStyle(.secondary)
                }
            }

            if !store.account.isSignedIn {
                signInView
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
        .alert("Удалить аккаунт OFF42 ID навсегда?", isPresented: $showDeleteConfirm) {
            Button("Отмена", role: .cancel) {}
            Button("Удалить навсегда", role: .destructive) {
                store.deleteAccount { ok in
                    if ok { onChanged?(); dismiss() }
                }
            }
        } message: {
            Text("Ваш OFF42 ID, все привязанные email и телефон будут безвозвратно удалены с сервера.")
        }
    }

    private var signInView: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text("Войдите или зарегистрируйтесь по основному email. Вход по телефону с SMS-подтверждением будет доступен сразу после подключения SMS-шлюза.")
                .font(.caption)
                .foregroundStyle(.secondary)

            Form {
                TextField("Основной email", text: $loginEmail)
                if !awaitingLoginCode {
                    TextField("Ваше имя", text: $loginName)
                    TextField("@username (необязательно)", text: $loginUsername)
                } else {
                    TextField("6-значный код из письма", text: $loginCode)
                }
            }
            .formStyle(.grouped)

            HStack {
                if !awaitingLoginCode {
                    Button(store.busy ? "Отправка…" : "Получить код на email") {
                        store.requestEmailCode(email: loginEmail, purpose: "login") { res in
                            if case .success = res { awaitingLoginCode = true }
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.busy || !loginEmail.contains("@"))
                } else {
                    Button("Изменить email") { awaitingLoginCode = false; loginCode = "" }
                    Button(store.busy ? "Проверка…" : "Подтвердить и войти") {
                        store.verifyEmailLogin(email: loginEmail, code: loginCode, displayName: loginName, username: loginUsername) { ok in
                            if ok { onChanged?(); dismiss() }
                        }
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(store.busy || loginCode.trimmingCharacters(in: .whitespaces).count < 6)
                }
            }
        }
    }

    private var manageAccountView: some View {
        VStack(alignment: .leading, spacing: 12) {
            HStack {
                Text("Ваш OFF42 ID:").font(.caption).foregroundStyle(.secondary)
                Text(store.account.userId).font(.system(size: 12, design: .monospaced)).textSelection(.enabled)
                Spacer()
                Button("Копировать ID") {
                    NSPasteboard.general.clearContents()
                    NSPasteboard.general.setString(store.account.userId, forType: .string)
                    store.statusMessage = "OFF42 ID скопирован: \(store.account.userId)"
                }
                .buttonStyle(.bordered).controlSize(.mini)
            }
            .padding(.horizontal, 8).padding(.vertical, 6)
            .background(Color.secondary.opacity(0.08))
            .clipShape(RoundedRectangle(cornerRadius: 8))

            // Primary + Secondary Emails
            GroupBox("Email адреса (вход по основному)") {
                VStack(alignment: .leading, spacing: 8) {
                    if !store.account.primaryEmail.isEmpty {
                        HStack {
                            Text(store.account.primaryEmail).font(.system(size: 13, weight: .semibold))
                            Text("Основной").font(.caption2).padding(.horizontal, 6).padding(.vertical, 2)
                                .background(Color.accentColor.opacity(0.18)).clipShape(Capsule())
                            Spacer()
                            if !store.account.secondaryEmails.isEmpty || store.account.phoneVerified {
                                Button("Удалить", role: .destructive) {
                                    store.removeEmail(store.account.primaryEmail)
                                    onChanged?()
                                }
                                .buttonStyle(.borderless).font(.caption)
                            }
                        }
                    }
                    ForEach(store.account.secondaryEmails, id: \.self) { sec in
                        HStack {
                            Text(sec).font(.system(size: 12.5))
                            Spacer()
                            Button("Сделать основным") {
                                store.setPrimaryEmail(sec)
                                onChanged?()
                            }
                            .buttonStyle(.bordered).controlSize(.mini)
                            Button("Удалить", role: .destructive) {
                                store.removeEmail(sec)
                                onChanged?()
                            }
                            .buttonStyle(.borderless).font(.caption)
                        }
                    }

                    Divider()

                    HStack(spacing: 6) {
                        TextField("Добавить дополнительный email…", text: $newEmail).textFieldStyle(.roundedBorder)
                        if !awaitingNewEmailCode {
                            Button("Код") {
                                store.requestEmailCode(email: newEmail, purpose: "add_email") { res in
                                    if case .success = res { awaitingNewEmailCode = true }
                                }
                            }
                            .disabled(store.busy || !newEmail.contains("@"))
                        }
                    }
                    if awaitingNewEmailCode {
                        HStack(spacing: 6) {
                            TextField("6-значный код", text: $newEmailCode).textFieldStyle(.roundedBorder)
                            Button("Привязать") {
                                store.addSecondaryEmail(email: newEmail, code: newEmailCode) { ok in
                                    if ok { newEmail = ""; newEmailCode = ""; awaitingNewEmailCode = false; onChanged?() }
                                }
                            }
                            .buttonStyle(.borderedProminent)
                            .disabled(store.busy || newEmailCode.count < 6)
                        }
                    }
                }
                .padding(6)
            }

            // Phone slot (SMS-ready)
            GroupBox("Телефон (подтверждение по SMS)") {
                HStack {
                    if !store.account.phone.isEmpty && store.account.phoneVerified {
                        Text(store.account.phone).font(.system(size: 13, weight: .medium))
                        Text("Подтверждён").font(.caption2).foregroundStyle(.green)
                        Spacer()
                        if !store.account.primaryEmail.isEmpty {
                            Button("Отвязать", role: .destructive) {
                                store.removePhone()
                                onChanged?()
                            }
                            .buttonStyle(.borderless).font(.caption)
                        }
                    } else {
                        Text("Привязка и вход по телефону станут доступны сразу после подключения SMS-шлюза.")
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
                .padding(6)
            }
        }
    }
}
