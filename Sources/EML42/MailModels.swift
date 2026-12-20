import AppKit
import Foundation
import Security
import Shared

enum MailboxKind: String, CaseIterable, Codable {
    case inbox, starred, sent, drafts, outbox, archive, trash

    var title: String {
        switch self {
        case .inbox: return L("Inbox")
        case .starred: return L("Important")
        case .sent: return L("Sent")
        case .drafts: return L("Drafts")
        case .outbox: return L("Outbox")
        case .archive: return L("Archive")
        case .trash: return L("Trash")
        }
    }

    var symbol: String {
        switch self {
        case .inbox: return "tray"
        case .starred: return "star"
        case .sent: return "paperplane"
        case .drafts: return "doc.text"
        case .outbox: return "tray.and.arrow.up"
        case .archive: return "archivebox"
        case .trash: return "trash"
        }
    }
}

struct MailAttachment: Codable, Equatable {
    var filename: String
    var mimeType: String
    var sizeBytes: Int
    var dataBase64: String?
}

struct MailMessage: Codable, Equatable {
    var id: String
    var accountId: String
    var mailbox: MailboxKind
    var uid: UInt32?
    var messageId: String
    var inReplyTo: String?
    var from: String
    var to: String
    var cc: String
    var subject: String
    var dateISO: String
    var textBody: String
    var htmlBody: String?
    var attachments: [MailAttachment]
    var isRead: Bool
    var isStarred: Bool

    var snippet: String {
        let src = textBody.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? (htmlBody ?? "") : textBody
        let stripped = src.replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
            .replacingOccurrences(of: "\\s+", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return String(stripped.prefix(120))
    }

    var senderDisplayName: String {
        if let lt = from.firstIndex(of: "<") {
            let name = from[..<lt].trimmingCharacters(in: CharacterSet(charactersIn: " \""))
            if !name.isEmpty { return name }
        }
        return from.isEmpty ? L("No sender") : from
    }
}

struct MailAccount: Codable, Equatable {
    var id: String
    var displayName: String
    var email: String
    var provider: String
    var imapHost: String
    var imapPort: UInt16
    var smtpHost: String
    var smtpPort: UInt16
    var username: String

    static func autoDetect(email rawEmail: String) -> (provider: String, imapHost: String, imapPort: UInt16, smtpHost: String, smtpPort: UInt16, helpURL: String?) {
        let domain = rawEmail.trimmingCharacters(in: .whitespacesAndNewlines).lowercased().split(separator: "@").last.map(String.init) ?? ""
        switch domain {
        case "gmail.com", "googlemail.com":
            return ("Gmail", "imap.gmail.com", 993, "smtp.gmail.com", 465, "https://myaccount.google.com/apppasswords")
        case "icloud.com", "me.com", "mac.com":
            return ("iCloud", "imap.mail.me.com", 993, "smtp.mail.me.com", 587, "https://appleid.apple.com/account/manage")
        case "outlook.com", "hotmail.com", "live.com", "msn.com":
            return ("Outlook", "outlook.office365.com", 993, "smtp.office365.com", 587, "https://account.live.com/proofs/manage/additional")
        case "yandex.ru", "yandex.com", "ya.ru":
            return ("Yandex", "imap.yandex.ru", 993, "smtp.yandex.ru", 465, "https://id.yandex.ru/security/app-passwords")
        case "mail.ru", "inbox.ru", "list.ru", "bk.ru":
            return ("Mail.ru", "imap.mail.ru", 993, "smtp.mail.ru", 465, "https://account.mail.ru/user/2-step-auth/passwords/")
        case "rambler.ru":
            return ("Rambler", "imap.rambler.ru", 993, "smtp.rambler.ru", 465, nil)
        case "fastmail.com", "fastmail.fm":
            return ("Fastmail", "imap.fastmail.com", 993, "smtp.fastmail.com", 465, "https://app.fastmail.com/settings/security/tokens")
        case "yahoo.com":
            return ("Yahoo", "imap.mail.yahoo.com", 993, "smtp.mail.yahoo.com", 465, nil)
        case "zoho.com":
            return ("Zoho", "imap.zoho.com", 993, "smtp.zoho.com", 465, nil)
        default:
            let host = domain.isEmpty ? "example.com" : domain
            return (L("Own server (%@)", host), "imap.\(host)", 993, "smtp.\(host)", 465, nil)
        }
    }

    static func preset(provider: String, email: String, displayName: String) -> MailAccount {
        let (ih, ip, sh, sp): (String, UInt16, String, UInt16)
        switch provider.lowercased() {
        case "gmail": (ih, ip, sh, sp) = ("imap.gmail.com", 993, "smtp.gmail.com", 465)
        case "icloud": (ih, ip, sh, sp) = ("imap.mail.me.com", 993, "smtp.mail.me.com", 587)
        case "outlook": (ih, ip, sh, sp) = ("outlook.office365.com", 993, "smtp.office365.com", 587)
        case "yandex": (ih, ip, sh, sp) = ("imap.yandex.com", 993, "smtp.yandex.com", 465)
        case "fastmail": (ih, ip, sh, sp) = ("imap.fastmail.com", 993, "smtp.fastmail.com", 465)
        default: (ih, ip, sh, sp) = ("imap.example.com", 993, "smtp.example.com", 465)
        }
        return MailAccount(
            id: "acc-\(email.lowercased())",
            displayName: displayName.isEmpty ? email : displayName,
            email: email,
            provider: provider,
            imapHost: ih,
            imapPort: ip,
            smtpHost: sh,
            smtpPort: sp,
            username: email
        )
    }
}

// MARK: - macOS Keychain for Account Passwords

enum MailKeychain {
    private static let service = "com.sfzorin.eml42.mail"

    static func savePassword(_ password: String, accountId: String) {
        let data = Data(password.utf8)
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: accountId
        ]
        SecItemDelete(query as CFDictionary)
        var add = query
        add[kSecValueData as String] = data
        SecItemAdd(add as CFDictionary, nil)
    }

    static func loadPassword(accountId: String) -> String? {
        let query: [String: Any] = [
            kSecClass as String: kSecClassGenericPassword,
            kSecAttrService as String: service,
            kSecAttrAccount as String: accountId,
            kSecReturnData as String: true,
            kSecMatchLimit as String: kSecMatchLimitOne
        ]
        var out: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess,
              let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }
}

// MARK: - RFC 5322 / MIME `.eml` Parser & Composer

enum EMLCodec {
    static func parse(data: Data, accountId: String = "local", mailbox: MailboxKind = .inbox, uid: UInt32? = nil) -> MailMessage {
        let raw = (String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? "")
            .replacingOccurrences(of: "\r\n", with: "\n")
        let parts = raw.components(separatedBy: "\n\n")
        let headerBlock = parts.first ?? ""
        let bodyBlock = parts.dropFirst().joined(separator: "\n\n")
        let headers = parseHeaders(headerBlock)

        let from = decodeRFC2047(headers["from"] ?? "")
        let to = decodeRFC2047(headers["to"] ?? "")
        let cc = decodeRFC2047(headers["cc"] ?? "")
        let subject = decodeRFC2047(headers["subject"] ?? "(No Subject)")
        let date = headers["date"] ?? ISO8601DateFormatter().string(from: Date())
        let msgId = headers["message-id"] ?? "<\(UUID().uuidString)@eml42>"
        let inReplyTo = headers["in-reply-to"]

        let ct = headers["content-type"] ?? "text/plain; charset=utf-8"
        let enc = headers["content-transfer-encoding"] ?? "7bit"

        var textBody = ""
        var htmlBody: String? = nil
        var attachments: [MailAttachment] = []

        if let boundary = extractParam(ct, name: "boundary") {
            parseMultipart(bodyBlock, boundary: boundary, text: &textBody, html: &htmlBody, attachments: &attachments)
        } else {
            let decoded = decodeBody(bodyBlock, encoding: enc)
            let str = String(data: decoded, encoding: .utf8) ?? String(data: decoded, encoding: .isoLatin1) ?? ""
            if ct.lowercased().contains("text/html") { htmlBody = str } else { textBody = str }
        }

        return MailMessage(
            id: UUID().uuidString,
            accountId: accountId,
            mailbox: mailbox,
            uid: uid,
            messageId: msgId,
            inReplyTo: inReplyTo,
            from: from,
            to: to,
            cc: cc,
            subject: subject,
            dateISO: date,
            textBody: textBody,
            htmlBody: htmlBody,
            attachments: attachments,
            isRead: false,
            isStarred: false
        )
    }

    static func compose(_ msg: MailMessage) -> Data {
        var out = ""
        out += "From: \(msg.from)\r\n"
        out += "To: \(msg.to)\r\n"
        if !msg.cc.trimmingCharacters(in: .whitespaces).isEmpty { out += "Cc: \(msg.cc)\r\n" }
        let subjB64 = Data(msg.subject.utf8).base64EncodedString()
        out += "Subject: =?UTF-8?B?\(subjB64)?=\r\n"
        out += "Message-ID: \(msg.messageId)\r\n"
        if let r = msg.inReplyTo, !r.isEmpty { out += "In-Reply-To: \(r)\r\n" }
        out += "Date: \(msg.dateISO)\r\n"
        out += "MIME-Version: 1.0\r\n"

        if msg.attachments.isEmpty {
            out += "Content-Type: text/plain; charset=UTF-8\r\n"
            out += "Content-Transfer-Encoding: base64\r\n\r\n"
            out += Data(msg.textBody.utf8).base64EncodedString() + "\r\n"
        } else {
            let bnd = "----=_EML42_\(UUID().uuidString.replacingOccurrences(of: "-", with: ""))"
            out += "Content-Type: multipart/mixed; boundary=\"\(bnd)\"\r\n\r\n"
            out += "--\(bnd)\r\n"
            out += "Content-Type: text/plain; charset=UTF-8\r\n"
            out += "Content-Transfer-Encoding: base64\r\n\r\n"
            out += Data(msg.textBody.utf8).base64EncodedString() + "\r\n"
            for att in msg.attachments {
                out += "--\(bnd)\r\n"
                out += "Content-Type: \(att.mimeType); name=\"\(att.filename)\"\r\n"
                out += "Content-Disposition: attachment; filename=\"\(att.filename)\"\r\n"
                out += "Content-Transfer-Encoding: base64\r\n\r\n"
                if let b64 = att.dataBase64 { out += b64 + "\r\n" }
            }
            out += "--\(bnd)--\r\n"
        }
        return Data(out.utf8)
    }

    private static func parseHeaders(_ block: String) -> [String: String] {
        var map: [String: String] = [:]
        var curKey: String? = nil
        for line in block.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) {
            if line.hasPrefix(" ") || line.hasPrefix("\t") {
                if let k = curKey { map[k, default: ""] += " " + line.trimmingCharacters(in: .whitespaces) }
            } else if let colon = line.firstIndex(of: ":") {
                let k = line[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
                let v = line[line.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                map[k] = v
                curKey = k
            }
        }
        return map
    }

    private static func extractParam(_ header: String, name: String) -> String? {
        let lower = header.lowercased()
        guard let range = lower.range(of: "\(name.lowercased())=") else { return nil }
        let rest = header[range.upperBound...].trimmingCharacters(in: .whitespaces)
        if rest.hasPrefix("\"") {
            let after = rest.dropFirst()
            return after.split(separator: "\"", maxSplits: 1).first.map(String.init)
        }
        return rest.split(separator: ";", maxSplits: 1).first.map { $0.trimmingCharacters(in: .whitespaces) }
    }

    private static func parseMultipart(_ body: String, boundary: String, text: inout String, html: inout String?, attachments: inout [MailAttachment]) {
        let delim = "--\(boundary)"
        for rawPart in body.components(separatedBy: delim).dropFirst() {
            if rawPart.hasPrefix("--") { break }
            let trimmed = rawPart.drop(while: { $0 == "\n" || $0 == "\r" })
            let comps = String(trimmed).components(separatedBy: "\n\n")
            guard comps.count >= 2 else { continue }
            let headers = parseHeaders(comps[0])
            let bBlock = comps.dropFirst().joined(separator: "\n\n")
            let ct = headers["content-type"] ?? "text/plain"
            let cd = headers["content-disposition"] ?? ""
            let enc = headers["content-transfer-encoding"] ?? "7bit"
            if let nested = extractParam(ct, name: "boundary") {
                parseMultipart(bBlock, boundary: nested, text: &text, html: &html, attachments: &attachments)
                continue
            }
            let decoded = decodeBody(bBlock, encoding: enc)
            let fname = extractParam(cd, name: "filename") ?? extractParam(ct, name: "name")
            if cd.lowercased().contains("attachment") || fname != nil {
                let mime = ct.split(separator: ";").first.map { $0.trimmingCharacters(in: .whitespaces) } ?? "application/octet-stream"
                attachments.append(MailAttachment(
                    filename: decodeRFC2047(fname ?? "attachment.bin"),
                    mimeType: mime,
                    sizeBytes: decoded.count,
                    dataBase64: decoded.base64EncodedString()
                ))
            } else if ct.lowercased().contains("text/html") {
                html = String(data: decoded, encoding: .utf8) ?? String(data: decoded, encoding: .isoLatin1)
            } else if ct.lowercased().contains("text/plain") && text.isEmpty {
                text = String(data: decoded, encoding: .utf8) ?? String(data: decoded, encoding: .isoLatin1) ?? ""
            }
        }
    }

    private static func decodeBody(_ body: String, encoding: String) -> Data {
        switch encoding.trimmingCharacters(in: .whitespaces).lowercased() {
        case "base64":
            let clean = body.filter { !$0.isWhitespace }
            return Data(base64Encoded: clean) ?? Data(body.utf8)
        case "quoted-printable":
            return decodeQP(body, underscoreSpace: false)
        default:
            return Data(body.utf8)
        }
    }

    static func decodeRFC2047(_ input: String) -> String {
        var out = ""
        var rest = input[...]
        while let start = rest.range(of: "=?") {
            out += rest[..<start.lowerBound]
            let after = rest[start.upperBound...]
            guard let end = after.range(of: "?=") else {
                out += rest[start.lowerBound...]
                return out
            }
            let token = String(after[..<end.lowerBound])
            let segs = token.split(separator: "?", maxSplits: 2, omittingEmptySubsequences: false).map(String.init)
            if segs.count == 3 {
                let enc = segs[1].uppercased()
                let data: Data
                if enc == "B" { data = Data(base64Encoded: segs[2]) ?? Data(segs[2].utf8) }
                else if enc == "Q" { data = decodeQP(segs[2], underscoreSpace: true) }
                else { data = Data(segs[2].utf8) }
                out += String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? segs[2]
            } else {
                out += rest[start.lowerBound..<end.upperBound]
            }
            rest = after[end.upperBound...]
        }
        out += rest
        return out
    }

    private static func decodeQP(_ input: String, underscoreSpace: Bool) -> Data {
        let bytes = Array(input.utf8)
        var out: [UInt8] = []
        var i = 0
        while i < bytes.count {
            if bytes[i] == 0x3D { // '='
                if i + 1 < bytes.count && bytes[i + 1] == 0x0A { i += 2; continue }
                if i + 2 < bytes.count,
                   let hi = hexVal(bytes[i + 1]), let lo = hexVal(bytes[i + 2]) {
                    out.append((hi << 4) | lo)
                    i += 3
                    continue
                }
            }
            if underscoreSpace && bytes[i] == 0x5F { out.append(0x20) }
            else { out.append(bytes[i]) }
            i += 1
        }
        return Data(out)
    }

    private static func hexVal(_ b: UInt8) -> UInt8? {
        switch b {
        case 0x30...0x39: return b - 0x30
        case 0x61...0x66: return b - 0x61 + 10
        case 0x41...0x46: return b - 0x41 + 10
        default: return nil
        }
    }
}

// MARK: - Persistent Local Offline Store

final class MailStore {
    static let shared = MailStore()

    var accounts: [MailAccount] = []
    var messages: [MailMessage] = []

    /// `K42_DATA_DIR` keeps debug and snapshot runs out of the user's mail.
    private let storeURL: URL = {
        let dir: URL
        if let custom = ProcessInfo.processInfo.environment["K42_DATA_DIR"] {
            dir = URL(fileURLWithPath: custom, isDirectory: true)
        } else {
            let appSup = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            dir = appSup.appendingPathComponent("EML42", isDirectory: true)
        }
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("mailstore.json")
    }()

    private struct DiskPayload: Codable {
        var accounts: [MailAccount]
        var messages: [MailMessage]
    }

    init() {
        load()
        if ProcessInfo.processInfo.environment["K42_SAMPLE"] == "1" {
            seedSampleMessages()
        } else if messages.isEmpty && accounts.isEmpty {
            seedWelcomeMessages()
        }
    }

    func load() {
        guard let data = try? Data(contentsOf: storeURL),
              let payload = try? JSONDecoder().decode(DiskPayload.self, from: data) else { return }
        accounts = payload.accounts
        messages = payload.messages
    }

    func save() {
        let payload = DiskPayload(accounts: accounts, messages: messages)
        if let data = try? JSONEncoder().encode(payload) {
            try? data.write(to: storeURL, options: .atomic)
        }
    }

    func addMessage(_ msg: MailMessage) {
        if !messages.contains(where: { $0.messageId == msg.messageId && $0.accountId == msg.accountId }) {
            messages.insert(msg, at: 0)
            save()
        }
    }

    func messages(in mailbox: MailboxKind, query: String = "", unreadOnly: Bool = false) -> [MailMessage] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return messages.filter { m in
            let inBox: Bool = (mailbox == .starred) ? (m.isStarred && m.mailbox != .trash) : (m.mailbox == mailbox)
            guard inBox else { return false }
            if unreadOnly && m.isRead { return false }
            guard !q.isEmpty else { return true }
            return m.subject.lowercased().contains(q)
                || m.from.lowercased().contains(q)
                || m.to.lowercased().contains(q)
                || m.textBody.lowercased().contains(q)
        }
    }

    func unreadCount(in mailbox: MailboxKind) -> Int {
        messages(in: mailbox, unreadOnly: true).count
    }

    private static func rfcDate(_ d: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "EEE, d MMM yyyy HH:mm:ss Z"
        return f.string(from: d)
    }

    private func seedWelcomeMessages() {
        messages = [
            MailMessage(
                id: "welcome-1",
                accountId: "local",
                mailbox: .inbox,
                uid: nil,
                messageId: "<welcome-1@eml42.off42>",
                inReplyTo: nil,
                from: "OFF42 Suite <hello@off42.app>",
                to: "You",
                cc: "",
                subject: L("Welcome to EML42"),
                dateISO: Self.rfcDate(Date()),
                textBody: L("Hello! EML42 is the mail app of OFF42.") + "\n\n" + [
                    L("Connect any IMAP/SMTP mailbox in Settings (⌘,). Passwords stay in the macOS keychain."),
                    L("Mail is kept on this Mac: reading, search and drafts work offline. Messages written offline wait in Outbox."),
                    L("Reply in the field under a message; ⌘R opens the full reply. Archive with ⌃⌘A, undo with ⌘Z."),
                    L("Attachments open in DOC42, XLS42, PPT42, PDF42 and IMG42."),
                ].map { "• " + $0 }.joined(separator: "\n"),
                htmlBody: nil,
                attachments: [],
                isRead: false,
                isStarred: true
            )
        ]
        save()
    }

    /// `K42_SAMPLE=1`: the inbox from the sketch, for snapshots (written to `K42_DATA_DIR` only).
    private func seedSampleMessages() {
        let now = Date()
        func ago(_ h: Double) -> String { Self.rfcDate(now.addingTimeInterval(-h * 3600)) }
        func m(_ id: String, _ from: String, _ subject: String, _ body: String, _ h: Double, read: Bool,
               att: [MailAttachment] = [], to: String = "Me <me@example.com>, Alexey Kim <alexey@example.com>") -> MailMessage {
            MailMessage(id: id, accountId: "acc-me@example.com", mailbox: .inbox, uid: nil, messageId: "<\(id)@sample>",
                        inReplyTo: nil, from: from, to: to, cc: "", subject: subject, dateISO: ago(h), textBody: body,
                        htmlBody: nil, attachments: att, isRead: read, isStarred: false)
        }
        let doc = MailAttachment(filename: "Contract_17_changes.docx", mimeType: "application/vnd.openxmlformats-officedocument.wordprocessingml.document",
                                 sizeBytes: 188_416, dataBase64: Data("sample".utf8).base64EncodedString())
        if Language.current == .ru {
            // The Russian sample matches the sketch, so Russian snapshots show a Russian mailbox.
            let docRU = MailAttachment(filename: "Договор_17_правки.docx", mimeType: doc.mimeType, sizeBytes: 188_416, dataBase64: doc.dataBase64)
            let toRU = "Me <me@example.com>, Алексей Ким <alexey@example.com>"
            accounts = [MailAccount.preset(provider: "Gmail", email: "me@example.com", displayName: "Работа")]
            messages = [
                m("s1", "Ирина Соколова <irina@example.com>", "Договор поставки №17 — правки",
                  "Добрый день!\n\nПосмотрела договор. По п. 3.1 предлагаю перенести срок поставки на 20 января: склад закрыт на праздники. Остальные правки внесла режимом исправлений.\n\nЕсли удобно, обсудим в четверг на звонке.",
                  0.5, read: false, att: [docRU], to: toRU),
                m("s2", "Алексей Ким <alexey@example.com>", "Бюджет 2027 — финальная версия", "Во вложении таблица, маркетинг увеличили до 1 млн.", 2, read: false, to: toRU),
                m("s3", "Ольга Титова <olga@example.com>", "Фото с выставки", "Отобрала 9 лучших, остальные в архиве.", 26, read: true, to: toRU),
                m("s4", "Бухгалтерия <accounts@example.com>", "Акт сверки за ноябрь", "Просим подписать до 25 декабря.", 28, read: true, to: toRU),
                m("s5", "Максим Петров <max@example.com>", "Созвон по проекту", "Давай в четверг в 15:00, ссылку пришлю.", 100, read: true, to: toRU),
            ]
            return
        }
        accounts = [MailAccount.preset(provider: "Gmail", email: "me@example.com", displayName: "Work")]
        messages = [
            m("s1", "Irina Sokolova <irina@example.com>", "Supply contract No. 17 — changes",
              "Good afternoon!\n\nI went through the contract. In 3.1 I suggest moving the delivery date to January 20: the warehouse is closed for the holidays. The other changes are in tracked changes.\n\nIf it suits you, let's discuss it on Thursday's call.",
              0.5, read: false, att: [doc]),
            m("s2", "Alexey Kim <alexey@example.com>", "Budget 2027 — final version", "The spreadsheet is attached; marketing went up to 1 million.", 2, read: false),
            m("s3", "Olga Titova <olga@example.com>", "Photos from the exhibition", "I picked the 9 best, the rest are in the archive.", 26, read: true),
            m("s4", "Accounting <accounts@example.com>", "November reconciliation", "Please sign by December 25.", 28, read: true),
            m("s5", "Max Petrov <max@example.com>", "Project call", "Let's do Thursday at 15:00, I'll send the link.", 100, read: true),
        ]
    }
}
