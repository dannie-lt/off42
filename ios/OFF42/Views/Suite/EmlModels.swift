import Foundation
import Security
import SwiftUI

// EML42 on iPhone and iPad: the Mac app's data model (Sources/EML42/MailModels.swift), ported unchanged in its
// stored shape so a mailstore.json means the same thing on both. AppKit pieces are replaced by UIKit/SwiftUI ones;
// the Mac's L("…") strings are tr("eml_…") keys.

enum EmlMailboxKind: String, CaseIterable, Codable {
    case inbox, starred, sent, drafts, outbox, archive, trash

    var title: String {
        switch self {
        case .inbox: return tr("eml_inbox")
        case .starred: return tr("eml_important")
        case .sent: return tr("eml_sent")
        case .drafts: return tr("eml_drafts")
        case .outbox: return tr("eml_outbox")
        case .archive: return tr("eml_archive")
        case .trash: return tr("eml_trash")
        }
    }

    /// OFF42's Apple icon for the mailbox.
    var icon: String {
        switch self {
        case .inbox: return "tray"
        case .starred: return "star"
        case .sent: return "paperplane"
        case .drafts: return "file"
        case .outbox: return "upload"
        case .archive: return "archive"
        case .trash: return "trash"
        }
    }

    /// The sidebar order of the Mac app (Outbox only while it holds mail).
    static let sidebarOrder: [EmlMailboxKind] = [.inbox, .starred, .sent, .drafts, .archive, .outbox, .trash]
}

struct EmlAttachment: Codable, Equatable {
    var filename: String
    var mimeType: String
    var sizeBytes: Int
    var dataBase64: String?

    var data: Data? { dataBase64.flatMap { Data(base64Encoded: $0) } }
}

struct EmlMessage: Codable, Equatable, Identifiable {
    var id: String
    var accountId: String
    var mailbox: EmlMailboxKind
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
    var attachments: [EmlAttachment]
    var isRead: Bool
    var isStarred: Bool

    var snippet: String {
        let src = textBody.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? (htmlBody ?? "") : textBody
        let stripped = src.replacingOccurrences(of: "<style[^>]*>[\\s\\S]*?</style>", with: " ", options: [.regularExpression, .caseInsensitive])
            .replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
            .replacingOccurrences(of: "\\s+", with: " ", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        return String(stripped.prefix(120))
    }

    var senderDisplayName: String {
        if let lt = from.firstIndex(of: "<") {
            let name = from[..<lt].trimmingCharacters(in: CharacterSet(charactersIn: " \""))
            if !name.isEmpty { return name }
        }
        return from.isEmpty ? tr("eml_no_sender") : from
    }

    /// The text quoted under a reply ("> " lines), from the plain text or, for HTML-only mail, its visible text.
    var quotableText: String {
        let t = textBody.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? EmlHTML.plainText(htmlBody ?? "") : textBody
        return t
    }
}

struct EmlAccount: Codable, Equatable, Identifiable {
    var id: String
    var displayName: String
    var email: String
    var provider: String
    var imapHost: String
    var imapPort: UInt16
    var smtpHost: String
    var smtpPort: UInt16
    var username: String

    struct Detected: Equatable {
        var provider: String
        var imapHost: String
        var imapPort: UInt16
        var smtpHost: String
        var smtpPort: UInt16
        var helpURL: String?
    }

    /// The servers of well-known providers by the address's domain (the Mac's table); others get imap./smtp.<domain>.
    static func autoDetect(email rawEmail: String) -> Detected {
        let domain = rawEmail.trimmingCharacters(in: .whitespacesAndNewlines).lowercased().split(separator: "@").last.map(String.init) ?? ""
        switch domain {
        case "gmail.com", "googlemail.com":
            return Detected(provider: "Gmail", imapHost: "imap.gmail.com", imapPort: 993, smtpHost: "smtp.gmail.com", smtpPort: 465, helpURL: "https://myaccount.google.com/apppasswords")
        case "icloud.com", "me.com", "mac.com":
            return Detected(provider: "iCloud", imapHost: "imap.mail.me.com", imapPort: 993, smtpHost: "smtp.mail.me.com", smtpPort: 587, helpURL: "https://appleid.apple.com/account/manage")
        case "outlook.com", "hotmail.com", "live.com", "msn.com":
            return Detected(provider: "Outlook", imapHost: "outlook.office365.com", imapPort: 993, smtpHost: "smtp.office365.com", smtpPort: 587, helpURL: "https://account.live.com/proofs/manage/additional")
        case "yandex.ru", "yandex.com", "ya.ru":
            return Detected(provider: "Yandex", imapHost: "imap.yandex.ru", imapPort: 993, smtpHost: "smtp.yandex.ru", smtpPort: 465, helpURL: "https://id.yandex.ru/security/app-passwords")
        case "mail.ru", "inbox.ru", "list.ru", "bk.ru":
            return Detected(provider: "Mail.ru", imapHost: "imap.mail.ru", imapPort: 993, smtpHost: "smtp.mail.ru", smtpPort: 465, helpURL: "https://account.mail.ru/user/2-step-auth/passwords/")
        case "rambler.ru":
            return Detected(provider: "Rambler", imapHost: "imap.rambler.ru", imapPort: 993, smtpHost: "smtp.rambler.ru", smtpPort: 465, helpURL: nil)
        case "fastmail.com", "fastmail.fm":
            return Detected(provider: "Fastmail", imapHost: "imap.fastmail.com", imapPort: 993, smtpHost: "smtp.fastmail.com", smtpPort: 465, helpURL: "https://app.fastmail.com/settings/security/tokens")
        case "yahoo.com":
            return Detected(provider: "Yahoo", imapHost: "imap.mail.yahoo.com", imapPort: 993, smtpHost: "smtp.mail.yahoo.com", smtpPort: 465, helpURL: nil)
        case "zoho.com":
            return Detected(provider: "Zoho", imapHost: "imap.zoho.com", imapPort: 993, smtpHost: "smtp.zoho.com", smtpPort: 465, helpURL: nil)
        default:
            let host = domain.isEmpty ? "example.com" : domain
            return Detected(provider: tr("eml_own_server", host), imapHost: "imap.\(host)", imapPort: 993, smtpHost: "smtp.\(host)", smtpPort: 465, helpURL: nil)
        }
    }

    static func preset(provider: String, email: String, displayName: String) -> EmlAccount {
        let (ih, ip, sh, sp): (String, UInt16, String, UInt16)
        switch provider.lowercased() {
        case "gmail": (ih, ip, sh, sp) = ("imap.gmail.com", 993, "smtp.gmail.com", 465)
        case "icloud": (ih, ip, sh, sp) = ("imap.mail.me.com", 993, "smtp.mail.me.com", 587)
        case "outlook": (ih, ip, sh, sp) = ("outlook.office365.com", 993, "smtp.office365.com", 587)
        case "yandex": (ih, ip, sh, sp) = ("imap.yandex.com", 993, "smtp.yandex.com", 465)
        case "fastmail": (ih, ip, sh, sp) = ("imap.fastmail.com", 993, "smtp.fastmail.com", 465)
        default: (ih, ip, sh, sp) = ("imap.example.com", 993, "smtp.example.com", 465)
        }
        return EmlAccount(id: "acc-\(email.lowercased())", displayName: displayName.isEmpty ? email : displayName, email: email,
                          provider: provider, imapHost: ih, imapPort: ip, smtpHost: sh, smtpPort: sp, username: email)
    }
}

// MARK: - Keychain for account passwords (never in UserDefaults or files)

enum EmlKeychain {
    /// The Mac app's service name, so the two apps read the same item where a keychain is shared.
    static var service = "com.sfzorin.eml42.mail"

    @discardableResult
    static func savePassword(_ password: String, accountId: String) -> Bool {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                    kSecAttrService as String: service,
                                    kSecAttrAccount as String: accountId]
        SecItemDelete(query as CFDictionary)
        var add = query
        add[kSecValueData as String] = Data(password.utf8)
        add[kSecAttrAccessible as String] = kSecAttrAccessibleAfterFirstUnlockThisDeviceOnly
        return SecItemAdd(add as CFDictionary, nil) == errSecSuccess
    }

    static func loadPassword(accountId: String) -> String? {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                    kSecAttrService as String: service,
                                    kSecAttrAccount as String: accountId,
                                    kSecReturnData as String: true,
                                    kSecMatchLimit as String: kSecMatchLimitOne]
        var out: AnyObject?
        guard SecItemCopyMatching(query as CFDictionary, &out) == errSecSuccess, let data = out as? Data else { return nil }
        return String(data: data, encoding: .utf8)
    }

    static func deletePassword(accountId: String) {
        let query: [String: Any] = [kSecClass as String: kSecClassGenericPassword,
                                    kSecAttrService as String: service,
                                    kSecAttrAccount as String: accountId]
        SecItemDelete(query as CFDictionary)
    }
}

// MARK: - RFC 5322 / MIME `.eml` parser and composer (the Mac's EMLCodec)

enum EmlCodec {
    static func parse(data: Data, accountId: String = "local", mailbox: EmlMailboxKind = .inbox, uid: UInt32? = nil) -> EmlMessage {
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
        let date = headers["date"] ?? EmlDates.rfc(Date())
        let msgId = headers["message-id"] ?? "<\(UUID().uuidString)@eml42>"
        let inReplyTo = headers["in-reply-to"]

        let ct = headers["content-type"] ?? "text/plain; charset=utf-8"
        let enc = headers["content-transfer-encoding"] ?? "7bit"

        var textBody = ""
        var htmlBody: String? = nil
        var attachments: [EmlAttachment] = []

        if let boundary = extractParam(ct, name: "boundary") {
            parseMultipart(bodyBlock, boundary: boundary, text: &textBody, html: &htmlBody, attachments: &attachments)
        } else {
            let decoded = decodeBody(bodyBlock, encoding: enc)
            let str = String(data: decoded, encoding: .utf8) ?? String(data: decoded, encoding: .isoLatin1) ?? ""
            if ct.lowercased().contains("text/html") { htmlBody = str } else { textBody = str }
        }

        return EmlMessage(id: UUID().uuidString, accountId: accountId, mailbox: mailbox, uid: uid, messageId: msgId,
                          inReplyTo: inReplyTo, from: from, to: to, cc: cc, subject: subject, dateISO: date,
                          textBody: textBody, htmlBody: htmlBody, attachments: attachments, isRead: false, isStarred: false)
    }

    static func compose(_ msg: EmlMessage) -> Data {
        var out = ""
        out += "From: \(msg.from)\r\n"
        out += "To: \(msg.to)\r\n"
        if !msg.cc.trimmingCharacters(in: .whitespaces).isEmpty { out += "Cc: \(msg.cc)\r\n" }
        out += "Subject: =?UTF-8?B?\(Data(msg.subject.utf8).base64EncodedString())?=\r\n"
        out += "Message-ID: \(msg.messageId)\r\n"
        if let r = msg.inReplyTo, !r.isEmpty { out += "In-Reply-To: \(r)\r\n" }
        out += "Date: \(msg.dateISO)\r\n"
        out += "MIME-Version: 1.0\r\n"

        // Base64 in 76-character lines (RFC 2045): other apps and mbox tools reject lines over 998 characters.
        func b64(_ d: Data) -> String { d.base64EncodedString(options: [.lineLength76Characters, .endLineWithCarriageReturn, .endLineWithLineFeed]) }
        let textPart = "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n" + b64(Data(msg.textBody.utf8)) + "\r\n"
        // An HTML message keeps both versions (multipart/alternative), so an exported .eml shows as it was received.
        func bodyPart() -> String {
            guard let html = msg.htmlBody, !html.isEmpty else { return textPart }
            let alt = "----=_EML42_alt_\(UUID().uuidString.replacingOccurrences(of: "-", with: ""))"
            return "Content-Type: multipart/alternative; boundary=\"\(alt)\"\r\n\r\n"
                + "--\(alt)\r\n" + textPart
                + "--\(alt)\r\nContent-Type: text/html; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n" + b64(Data(html.utf8)) + "\r\n"
                + "--\(alt)--\r\n"
        }
        if msg.attachments.isEmpty {
            out += bodyPart()
        } else {
            let bnd = "----=_EML42_\(UUID().uuidString.replacingOccurrences(of: "-", with: ""))"
            out += "Content-Type: multipart/mixed; boundary=\"\(bnd)\"\r\n\r\n"
            out += "--\(bnd)\r\n"
            out += bodyPart()
            for att in msg.attachments {
                out += "--\(bnd)\r\n"
                out += "Content-Type: \(att.mimeType); name=\"\(att.filename)\"\r\n"
                out += "Content-Disposition: attachment; filename=\"\(att.filename)\"\r\n"
                out += "Content-Transfer-Encoding: base64\r\n\r\n"
                if let raw = att.data { out += b64(raw) + "\r\n" }
            }
            out += "--\(bnd)--\r\n"
        }
        return Data(out.utf8)
    }

    static func parseHeaders(_ block: String) -> [String: String] {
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

    static func extractParam(_ header: String, name: String) -> String? {
        let lower = header.lowercased()
        guard let range = lower.range(of: "\(name.lowercased())=") else { return nil }
        let rest = header[range.upperBound...].trimmingCharacters(in: .whitespaces)
        if rest.hasPrefix("\"") {
            return rest.dropFirst().split(separator: "\"", maxSplits: 1).first.map(String.init)
        }
        return rest.split(separator: ";", maxSplits: 1).first.map { $0.trimmingCharacters(in: .whitespaces) }
    }

    private static func parseMultipart(_ body: String, boundary: String, text: inout String, html: inout String?, attachments: inout [EmlAttachment]) {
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
                attachments.append(EmlAttachment(filename: decodeRFC2047(fname ?? "attachment.bin"), mimeType: mime,
                                                 sizeBytes: decoded.count, dataBase64: decoded.base64EncodedString()))
            } else if ct.lowercased().contains("text/html") {
                html = String(data: decoded, encoding: .utf8) ?? String(data: decoded, encoding: .isoLatin1)
            } else if ct.lowercased().contains("text/plain") && text.isEmpty {
                text = String(data: decoded, encoding: .utf8) ?? String(data: decoded, encoding: .isoLatin1) ?? ""
            }
        }
    }

    static func decodeBody(_ body: String, encoding: String) -> Data {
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

    static func decodeQP(_ input: String, underscoreSpace: Bool) -> Data {
        let bytes = Array(input.utf8)
        var out: [UInt8] = []
        var i = 0
        while i < bytes.count {
            if bytes[i] == 0x3D { // '='
                if i + 1 < bytes.count && bytes[i + 1] == 0x0A { i += 2; continue }
                if i + 2 < bytes.count, let hi = hexVal(bytes[i + 1]), let lo = hexVal(bytes[i + 2]) {
                    out.append((hi << 4) | lo)
                    i += 3
                    continue
                }
            }
            if underscoreSpace && bytes[i] == 0x5F { out.append(0x20) } else { out.append(bytes[i]) }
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

// MARK: - Local offline store (Application Support/EML42/mailstore.json, the Mac's layout)

final class EmlStore {
    var accounts: [EmlAccount] = []
    var messages: [EmlMessage] = []
    let storeURL: URL

    private struct DiskPayload: Codable {
        var accounts: [EmlAccount]
        var messages: [EmlMessage]
    }

    /// The app's store. `K42_DATA_DIR` keeps debug and snapshot runs out of the user's mail; `K42_SAMPLE=1` without it
    /// uses a temporary folder, so the sample inbox never replaces real mail.
    static func defaultDirectory(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        if let custom = environment["K42_DATA_DIR"], !custom.isEmpty { return URL(fileURLWithPath: custom, isDirectory: true) }
        if environment["K42_SAMPLE"] == "1" {
            return FileManager.default.temporaryDirectory.appendingPathComponent("EML42-sample", isDirectory: true)
        }
        let appSup = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        return appSup.appendingPathComponent("EML42", isDirectory: true)
    }

    init(directory: URL = EmlStore.defaultDirectory(), sample: Bool = ProcessInfo.processInfo.environment["K42_SAMPLE"] == "1",
         russian: Bool = EmlStore.prefersRussian) {
        try? FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
        storeURL = directory.appendingPathComponent("mailstore.json")
        load()
        if sample {
            seedSampleMessages(russian: russian)
        } else if messages.isEmpty && accounts.isEmpty && !FileManager.default.fileExists(atPath: storeURL.path) {
            seedWelcomeMessages()
        }
    }

    static var prefersRussian: Bool { Bundle.main.preferredLocalizations.first?.hasPrefix("ru") == true }

    func load() {
        guard let data = try? Data(contentsOf: storeURL),
              let payload = try? JSONDecoder().decode(DiskPayload.self, from: data) else { return }
        accounts = payload.accounts
        messages = payload.messages
    }

    func save() {
        let payload = DiskPayload(accounts: accounts, messages: messages)
        if let data = try? JSONEncoder().encode(payload) {
            try? data.write(to: storeURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }
    }

    /// Adds several messages with one save (mbox import); skips Message-IDs already in the store. Returns the count.
    @discardableResult
    func addMessages(_ msgs: [EmlMessage]) -> Int {
        var n = 0
        for m in msgs where !messages.contains(where: { $0.messageId == m.messageId && $0.accountId == m.accountId }) {
            messages.insert(m, at: 0)
            n += 1
        }
        if n > 0 { save() }
        return n
    }

    /// Adds a message unless the same Message-ID of the same account is already there (IMAP re-syncs, re-opened .eml).
    @discardableResult
    func addMessage(_ msg: EmlMessage) -> Bool {
        guard !messages.contains(where: { $0.messageId == msg.messageId && $0.accountId == msg.accountId }) else { return false }
        messages.insert(msg, at: 0)
        save()
        return true
    }

    func messages(in mailbox: EmlMailboxKind, query: String = "", unreadOnly: Bool = false) -> [EmlMessage] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return messages.filter { m in
            let inBox: Bool = (mailbox == .starred) ? (m.isStarred && m.mailbox != .trash) : (m.mailbox == mailbox)
            guard inBox else { return false }
            if unreadOnly && m.isRead { return false }
            guard !q.isEmpty else { return true }
            return m.subject.lowercased().contains(q) || m.from.lowercased().contains(q)
                || m.to.lowercased().contains(q) || m.textBody.lowercased().contains(q)
        }
    }

    func unreadCount(in mailbox: EmlMailboxKind) -> Int { messages(in: mailbox, unreadOnly: true).count }

    private func seedWelcomeMessages() {
        messages = [
            EmlMessage(id: "welcome-1", accountId: "local", mailbox: .inbox, uid: nil, messageId: "<welcome-1@eml42.off42>",
                       inReplyTo: nil, from: "OFF42 Suite <hello@off42.app>", to: "You", cc: "",
                       subject: tr("eml_welcome_subject"), dateISO: EmlDates.rfc(Date()),
                       textBody: tr("eml_welcome_hello") + "\n\n" + [tr("eml_welcome_connect"), tr("eml_welcome_offline"),
                                                                     tr("eml_welcome_reply"), tr("eml_welcome_attachments")]
                        .map { "• " + $0 }.joined(separator: "\n"),
                       htmlBody: nil, attachments: [], isRead: false, isStarred: true)
        ]
        save()
    }

    /// `K42_SAMPLE=1`: the Mac's sample inbox, for screenshots (Russian when the app runs in Russian).
    private func seedSampleMessages(russian: Bool) {
        let now = Date()
        func ago(_ h: Double) -> String { EmlDates.rfc(now.addingTimeInterval(-h * 3600)) }
        func m(_ id: String, _ from: String, _ subject: String, _ body: String, _ h: Double, read: Bool,
               att: [EmlAttachment] = [], to: String) -> EmlMessage {
            EmlMessage(id: id, accountId: "acc-me@example.com", mailbox: .inbox, uid: nil, messageId: "<\(id)@sample>",
                       inReplyTo: nil, from: from, to: to, cc: "", subject: subject, dateISO: ago(h), textBody: body,
                       htmlBody: nil, attachments: att, isRead: read, isStarred: false)
        }
        let docMime = "application/vnd.openxmlformats-officedocument.wordprocessingml.document"
        let sampleData = Data("sample".utf8).base64EncodedString()
        if russian {
            let to = "Me <me@example.com>, Алексей Ким <alexey@example.com>"
            accounts = [EmlAccount.preset(provider: "Gmail", email: "me@example.com", displayName: "Работа")]
            messages = [
                m("s1", "Ирина Соколова <irina@example.com>", "Договор поставки №17 — правки",
                  "Добрый день!\n\nПосмотрела договор. По п. 3.1 предлагаю перенести срок поставки на 20 января: склад закрыт на праздники. Остальные правки внесла режимом исправлений.\n\nЕсли удобно, обсудим в четверг на звонке.",
                  0.5, read: false, att: [EmlAttachment(filename: "Договор_17_правки.docx", mimeType: docMime, sizeBytes: 188_416, dataBase64: sampleData)], to: to),
                m("s2", "Алексей Ким <alexey@example.com>", "Бюджет 2027 — финальная версия", "Во вложении таблица, маркетинг увеличили до 1 млн.", 2, read: false, to: to),
                m("s3", "Ольга Титова <olga@example.com>", "Фото с выставки", "Отобрала 9 лучших, остальные в архиве.", 26, read: true, to: to),
                m("s4", "Бухгалтерия <accounts@example.com>", "Акт сверки за ноябрь", "Просим подписать до 25 декабря.", 28, read: true, to: to),
                m("s5", "Максим Петров <max@example.com>", "Созвон по проекту", "Давай в четверг в 15:00, ссылку пришлю.", 100, read: true, to: to),
            ]
        } else {
            let to = "Me <me@example.com>, Alexey Kim <alexey@example.com>"
            accounts = [EmlAccount.preset(provider: "Gmail", email: "me@example.com", displayName: "Work")]
            messages = [
                m("s1", "Irina Sokolova <irina@example.com>", "Supply contract No. 17 — changes",
                  "Good afternoon!\n\nI went through the contract. In 3.1 I suggest moving the delivery date to January 20: the warehouse is closed for the holidays. The other changes are in tracked changes.\n\nIf it suits you, let's discuss it on Thursday's call.",
                  0.5, read: false, att: [EmlAttachment(filename: "Contract_17_changes.docx", mimeType: docMime, sizeBytes: 188_416, dataBase64: sampleData)], to: to),
                m("s2", "Alexey Kim <alexey@example.com>", "Budget 2027 — final version", "The spreadsheet is attached; marketing went up to 1 million.", 2, read: false, to: to),
                m("s3", "Olga Titova <olga@example.com>", "Photos from the exhibition", "I picked the 9 best, the rest are in the archive.", 26, read: true, to: to),
                m("s4", "Accounting <accounts@example.com>", "November reconciliation", "Please sign by December 25.", 28, read: true, to: to),
                m("s5", "Max Petrov <max@example.com>", "Project call", "Let's do Thursday at 15:00, I'll send the link.", 100, read: true, to: to),
            ]
        }
    }
}

// MARK: - Dates, addresses, attachment apps

enum EmlDates {
    private static let parsers: [DateFormatter] = {
        ["EEE, d MMM yyyy HH:mm:ss Z", "d MMM yyyy HH:mm:ss Z", "EEE, d MMM yyyy HH:mm Z", "EEE, d MMM yyyy HH:mm:ss zzz"].map {
            let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = $0; return f
        } + ["d MMM, HH:mm", "d MMM yyyy, HH:mm"].map {
            let f = DateFormatter(); f.locale = Locale(identifier: "ru_RU"); f.dateFormat = $0; f.defaultDate = Date(); return f
        }
    }()

    private static let rfcFormatter: DateFormatter = {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "EEE, d MMM yyyy HH:mm:ss Z"
        return f
    }()

    /// RFC 5322 date, as the Mac writes it.
    static func rfc(_ d: Date) -> String { rfcFormatter.string(from: d) }

    static func parse(_ s: String) -> Date? {
        let cleaned = s.replacingOccurrences(of: "\\s*\\([^)]*\\)$", with: "", options: .regularExpression)
        for p in parsers { if let d = p.date(from: cleaned) { return d } }
        if let d = ISO8601DateFormatter().date(from: cleaned) { return d }
        return nil
    }

    static func format(_ d: Date, _ template: String) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: Bundle.main.preferredLocalizations.first ?? "en")
        f.setLocalizedDateFormatFromTemplate(template)
        return f.string(from: d)
    }

    /// The list: time today, "Yesterday", weekday this week, date otherwise.
    static func short(_ iso: String, now: Date = Date()) -> String {
        guard let d = parse(iso) else {
            if let comma = iso.firstIndex(of: ",") { return String(iso[..<comma]) }
            return String(iso.prefix(12))
        }
        let cal = Calendar.current
        if cal.isDate(d, inSameDayAs: now) { return format(d, "jmm") }
        if let y = cal.date(byAdding: .day, value: -1, to: now), cal.isDate(d, inSameDayAs: y) { return tr("eml_yesterday") }
        if let days = cal.dateComponents([.day], from: d, to: now).day, days < 6 { return format(d, "EEE") }
        return format(d, "dMMM")
    }

    /// The reading view: "today, 10:42" / "Dec 17, 10:42".
    static func long(_ iso: String) -> String {
        guard let d = parse(iso) else { return iso }
        if Calendar.current.isDateInToday(d) { return tr("eml_today_at", format(d, "jmm")) }
        return format(d, "dMMMjmm")
    }
}

/// The address inside "Name <address>".
func emlAddress(_ raw: String) -> String {
    if let lt = raw.firstIndex(of: "<"), let gt = raw.lastIndex(of: ">"), lt < gt {
        return String(raw[raw.index(after: lt)..<gt]).trimmingCharacters(in: .whitespaces)
    }
    return raw.trimmingCharacters(in: .whitespaces)
}

/// The name of "Name <address>", or the address.
func emlDisplayName(_ raw: String) -> String {
    if let lt = raw.firstIndex(of: "<") {
        let n = raw[..<lt].trimmingCharacters(in: CharacterSet(charactersIn: " \""))
        if !n.isEmpty { return n }
    }
    return raw.trimmingCharacters(in: .whitespaces)
}

/// Which OFF42 app opens an attachment, by extension (the Mac's table and colours).
enum EmlApps {
    static func app(for filename: String) -> (code: String, app: String?, color: Color) {
        let ext = (filename as NSString).pathExtension.lowercased()
        switch ext {
        case "doc", "docx", "odt", "rtf", "md", "txt": return ("DOC", "DOC42", Color(red: 0.043, green: 0.361, blue: 0.835))
        case "xls", "xlsx", "ods", "csv", "tsv": return ("XLS", "XLS42", Color(red: 0.07, green: 0.478, blue: 0.243))
        case "ppt", "pptx", "odp", "key": return ("PPT", "PPT42", Color(red: 0.78, green: 0.36, blue: 0.12))
        case "pdf": return ("PDF", "PDF42", Color(red: 0.75, green: 0.11, blue: 0.16))
        case "png", "jpg", "jpeg", "webp", "heic", "gif", "tiff", "bmp": return ("IMG", "IMG42", Color(red: 0.427, green: 0.247, blue: 0.839))
        case "ics": return ("CAL", "CAL42", Color(red: 0.745, green: 0.094, blue: 0.365))
        default: return (ext.isEmpty ? "FILE" : String(ext.prefix(4)).uppercased(), nil, Color(red: 0.42, green: 0.45, blue: 0.5))
        }
    }
}

func emlAvatarColor(for name: String) -> Color {
    let palette: [Color] = [Color(red: 0.745, green: 0.094, blue: 0.365), Color(red: 0.07, green: 0.478, blue: 0.243),
                            Color(red: 0.427, green: 0.247, blue: 0.839), Color(red: 0.278, green: 0.333, blue: 0.412),
                            Color(red: 0.055, green: 0.486, blue: 0.525), Color(red: 0.012, green: 0.412, blue: 0.631)]
    var h = 5381
    for b in name.lowercased().utf8 { h = ((h << 5) &+ h) &+ Int(b) }
    return palette[abs(h) % palette.count]
}

func emlInitials(for name: String) -> String {
    let parts = name.split(whereSeparator: { $0.isWhitespace || $0 == "@" || $0 == "." })
    if parts.count >= 2, let a = parts[0].first, let b = parts[1].first { return "\(a)\(b)".uppercased() }
    return String(name.prefix(2)).uppercased()
}

// MARK: - HTML mail: safe page (no scripts, no remote content unless asked)

enum EmlHTML {
    /// Whether a message's HTML asks for anything from the network (images, styles, frames, fonts).
    static func hasRemoteContent(_ html: String) -> Bool {
        // Links (<a href>) are not loads; sources, backgrounds, style sheets and CSS url() are.
        html.range(of: "(src|background|srcset)\\s*=\\s*[\"']?\\s*(https?:)?//|<link[^>]*href\\s*=\\s*[\"']?\\s*(https?:)?//|url\\(\\s*[\"']?\\s*(https?:)?//",
                   options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// The page the reader loads: the body in a styled wrapper. `allowRemote` false adds a Content-Security-Policy that
    /// blocks every network load (tracking pixels included); data: and cid-less inline images still show.
    static func page(_ body: String, allowRemote: Bool) -> String {
        let csp = allowRemote
            ? "default-src 'none'; img-src * data:; style-src 'unsafe-inline' *; font-src * data:; media-src *"
            : "default-src 'none'; img-src data:; style-src 'unsafe-inline'; font-src data:"
        return "<!doctype html><html><head><meta charset='utf-8'><meta http-equiv='Content-Security-Policy' content=\"\(csp)\">"
            + "<meta name='viewport' content='width=device-width,initial-scale=1'>"
            + "<style>:root{color-scheme:light dark;}html,body{margin:0;padding:0;}body{font:-apple-system-body;font-family:-apple-system,sans-serif;"
            + "line-height:1.5;color:#1d1d1f;background:transparent;overflow-wrap:anywhere;-webkit-text-size-adjust:100%;}#eml42-body{display:flow-root;}"
            + "img{max-width:100%;height:auto;border-radius:6px;}table{max-width:100%;}pre{white-space:pre-wrap;}"
            + "blockquote{border-left:3px solid #cbd5e1;margin:8px 0;padding-left:12px;color:#64748b;}"
            + "@media(prefers-color-scheme:dark){body{color:#f5f5f7;}a{color:#93b4ff;}blockquote{border-left-color:#475569;color:#94a3b8;}}</style>"
            + "</head><body><div id='eml42-body'>\(stripActive(body))</div></body></html>"
    }

    /// Removes scripts and inline event handlers (scripts are also disabled in the web view; this keeps the source clean).
    static func stripActive(_ html: String) -> String {
        html.replacingOccurrences(of: "<script[\\s\\S]*?</script\\s*>", with: "", options: [.regularExpression, .caseInsensitive])
            .replacingOccurrences(of: "\\son[a-z]+\\s*=\\s*(\"[^\"]*\"|'[^']*'|[^\\s>]+)", with: "", options: [.regularExpression, .caseInsensitive])
            .replacingOccurrences(of: "<meta[^>]*http-equiv[^>]*>", with: "", options: [.regularExpression, .caseInsensitive])
    }

    /// The visible text of an HTML body (for snippets and quoting).
    static func plainText(_ html: String) -> String {
        var s = html.replacingOccurrences(of: "<(style|script)[^>]*>[\\s\\S]*?</\\1\\s*>", with: "", options: [.regularExpression, .caseInsensitive])
        s = s.replacingOccurrences(of: "<br\\s*/?>|</p>|</div>|</li>|</tr>|</h[1-6]>", with: "\n", options: [.regularExpression, .caseInsensitive])
        s = s.replacingOccurrences(of: "<[^>]+>", with: "", options: .regularExpression)
        for (e, c) in [("&nbsp;", " "), ("&lt;", "<"), ("&gt;", ">"), ("&quot;", "\""), ("&#39;", "'"), ("&amp;", "&")] {
            s = s.replacingOccurrences(of: e, with: c)
        }
        s = s.replacingOccurrences(of: "[ \\t]+", with: " ", options: .regularExpression)
            .replacingOccurrences(of: "\\n\\s*\\n\\s*\\n+", with: "\n\n", options: .regularExpression)
        return s.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
