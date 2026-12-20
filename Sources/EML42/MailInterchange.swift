import AppKit
import Foundation
import Shared
import SharedContacts
import UniformTypeIdentifiers

// MARK: - mbox (mboxrd): Apple Mail, Thunderbird and Google Takeout exchange mailboxes this way

enum MboxCodec {
    /// Splits an mbox into raw messages. Each message starts after a "From " line; ">From " lines (any number of ">")
    /// lose one ">" (mboxrd). CRLF files are accepted.
    static func split(_ data: Data) -> [Data] {
        let lf = UInt8(ascii: "\n")
        var messages: [Data] = []
        var cur = Data()
        var started = false
        var prevBlank = true
        var lines = data.split(separator: lf, omittingEmptySubsequences: false)
        if lines.last?.isEmpty == true { lines.removeLast() } // the newline that ends the file
        for var line in lines {
            if line.last == UInt8(ascii: "\r") { line = line.dropLast() }
            let isFrom = line.starts(with: Array("From ".utf8))
            if isFrom && (prevBlank || !started) {
                if started { messages.append(trimTrailingBlank(cur)) }
                cur = Data(); started = true; prevBlank = false
                continue
            }
            guard started else { continue }
            var l = Data(line)
            if l.first == UInt8(ascii: ">") {
                let quotes = l.prefix { $0 == UInt8(ascii: ">") }.count
                if l.dropFirst(quotes).starts(with: Array("From ".utf8)) { l.removeFirst() }
            }
            cur.append(l)
            cur.append(lf)
            prevBlank = line.isEmpty
        }
        if started { messages.append(trimTrailingBlank(cur)) }
        return messages.filter { !$0.isEmpty }
    }

    private static func trimTrailingBlank(_ d: Data) -> Data {
        var d = d
        // The separator adds one blank line after every message.
        if d.suffix(2) == Data("\n\n".utf8) { d.removeLast() }
        return d
    }

    /// Joins raw messages into an mboxrd file.
    static func join(_ messages: [(raw: Data, sender: String, date: Date)]) -> Data {
        var out = Data()
        let lf = UInt8(ascii: "\n")
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "EEE MMM d HH:mm:ss yyyy"
        for m in messages {
            let sender = m.sender.isEmpty ? "MAILER-DAEMON" : m.sender.replacingOccurrences(of: " ", with: "")
            out.append(Data("From \(sender) \(f.string(from: m.date))\n".utf8))
            var lines = m.raw.split(separator: lf, omittingEmptySubsequences: false)
            if lines.last?.isEmpty == true { lines.removeLast() }
            for var line in lines {
                if line.last == UInt8(ascii: "\r") { line = line.dropLast() }
                let quotes = line.prefix { $0 == UInt8(ascii: ">") }.count
                if line.dropFirst(quotes).starts(with: Array("From ".utf8)) { out.append(UInt8(ascii: ">")) }
                out.append(Data(line))
                out.append(lf)
            }
            if out.suffix(1) != Data([lf]) { out.append(lf) }
            out.append(lf)
        }
        return out
    }

    /// An `.mbox` file, or an Apple Mail `.mbox` package (a folder with an `mbox` file inside).
    static func read(_ url: URL) -> Data? {
        var isDir: ObjCBool = false
        guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) else { return nil }
        return try? Data(contentsOf: isDir.boolValue ? url.appendingPathComponent("mbox") : url)
    }
}

// MARK: - File menu actions

enum MailFiles {
    @discardableResult
    static func importMbox(_ url: URL, into mailbox: MailboxKind = .inbox) -> Int {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = MboxCodec.read(url) else { return 0 }
        var added = 0
        let before = MailStore.shared.messages.count
        for raw in MboxCodec.split(data) {
            var msg = EMLCodec.parse(data: raw, accountId: "local", mailbox: mailbox)
            msg.isRead = true
            MailStore.shared.addMessage(msg)
        }
        added = MailStore.shared.messages.count - before
        MailAppState.shared.selectedMailbox = mailbox
        MailAppState.shared.syncFromStore()
        return added
    }

    static func runImportPanel() {
        let p = NSOpenPanel()
        p.title = L("Import Mailbox")
        p.allowedContentTypes = [UTType(filenameExtension: "mbox") ?? .data, UTType(filenameExtension: "eml") ?? .data, .folder]
        p.canChooseDirectories = true
        p.allowsMultipleSelection = true
        p.treatsFilePackagesAsDirectories = false
        guard p.runModal() == .OK else { return }
        for u in p.urls {
            if u.pathExtension.lowercased() == "eml", let d = try? Data(contentsOf: u) {
                MailStore.shared.addMessage(EMLCodec.parse(data: d, accountId: "local", mailbox: .inbox))
            } else {
                importMbox(u)
            }
        }
        MailAppState.shared.syncFromStore()
    }

    static func mbox(for messages: [MailMessage]) -> Data {
        MboxCodec.join(messages.map { m in
            (EMLCodec.compose(m), mailAddress(m.from), MailDates.parse(m.dateISO) ?? Date())
        })
    }

    static func exportMailbox(_ kind: MailboxKind) {
        let msgs = MailStore.shared.messages(in: kind)
        guard !msgs.isEmpty else { return }
        let p = NSSavePanel()
        p.allowedContentTypes = [UTType(filenameExtension: "mbox") ?? .data]
        p.nameFieldStringValue = OFF42PDF.sanitizedFileName(kind.title) + ".mbox"
        if p.runModal() == .OK, let u = p.url { try? mbox(for: msgs).write(to: u) }
    }

    /// The message with its header lines, as it reads on screen (HTML keeps its formatting).
    static func pdfDocument(_ m: MailMessage) -> NSAttributedString {
        var header = [L("From: %@", m.from), L("To: %@", m.to)]
        if !m.cc.isEmpty { header.append(L("Cc: %@", m.cc)) }
        header.append(L("Date: %@", m.dateISO))
        if !m.attachments.isEmpty { header.append(L("Attachments: %@", m.attachments.map(\.filename).joined(separator: ", "))) }
        let doc = NSMutableAttributedString(attributedString: OFF42PDF.document(title: m.subject, subtitle: header.joined(separator: "\n"), body: ""))
        if m.textBody.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty, let html = m.htmlBody,
           let rich = NSAttributedString(html: Data(html.utf8), options: [.characterEncoding: String.Encoding.utf8.rawValue],
                                         documentAttributes: nil) {
            doc.append(rich)
        } else {
            doc.append(OFF42PDF.document(title: "", body: m.textBody))
        }
        return doc
    }

    static func exportPDF(_ m: MailMessage) {
        OFF42PDF.save(pdfDocument(m), suggestedName: m.subject.isEmpty ? "Message" : m.subject, title: m.subject)
    }

    /// Message ▸ Add Sender to Contacts: into the OFF42 address book, then to Contacts on this Mac
    /// (directly with Mac Contacts sync on, otherwise Contacts asks to confirm).
    static func addSenderToContacts(_ m: MailMessage) {
        let email = mailAddress(m.from)
        let store = OFF42ContactStore.shared
        var c = store.contacts.first { $0.allEmails.contains { $0.lowercased() == email.lowercased() } }
            ?? OFF42Contact(id: UUID().uuidString, name: m.senderDisplayName, email: email, phone: "", company: "",
                            com42Slug: "", favorite: false, source: "local")
        store.upsert(c)
        c = store.contacts.first { $0.id == c.id } ?? c
        if c.systemID == nil { OFF42SystemContactsSync.shared.addToSystem(c) }
    }
}

// MARK: - Self-test (temporary data only)

enum MailInterchangeSelfTest {
    static func run(_ check: (Bool, String) -> Void) {
        // Fixture messages, not interface text.
        let a = Data("From: Irina <irina@example.com>\r\nSubject: Test\r\n\r\nFrom the start of a line.\r\n>From quoted already\r\n>>From twice\r\nFromage is not a separator\r\n".utf8)
        let b = Data("From: Max <max@example.com>\nSubject: =?UTF-8?B?0J/RgNC40LLQtdGC?=\n\nПривет!\n\nFrom here too\n".utf8)
        let box = MboxCodec.join([(a, "irina@example.com", Date(timeIntervalSince1970: 1_800_000_000)),
                                  (b, "max@example.com", Date(timeIntervalSince1970: 1_800_000_100))])
        let text = String(decoding: box, as: UTF8.self)
        check(text.hasPrefix("From irina@example.com ") && text.contains("\n>From the start") && text.contains("\n>>From quoted")
              && text.contains("\n>>>From twice") && text.contains("\nFromage is") && text.contains("\n>From here too"),
              "mbox: From lines are escaped the mboxrd way (one more >)")
        let parts = MboxCodec.split(box)
        let lf = { (d: Data) in String(decoding: d, as: UTF8.self).replacingOccurrences(of: "\r\n", with: "\n") }
        check(parts.count == 2 && String(decoding: parts[0], as: UTF8.self) == lf(a) && String(decoding: parts[1], as: UTF8.self) == lf(b),
              "mbox: split restores both messages byte for byte (CRLF → LF)")
        let parsed = parts.map { EMLCodec.parse(data: $0) }
        check(parsed.count == 2 && parsed[1].subject == "Привет" && parsed[1].textBody.contains("From here too"),
              "mbox: messages parse after the round trip (encoded subject, body line starting with From)")
        // Apple Mail export: Inbox.mbox/mbox
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("eml42-mbox-\(getpid())/Inbox.mbox", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir.deletingLastPathComponent()) }
        try? box.write(to: dir.appendingPathComponent("mbox"))
        check(MboxCodec.read(dir).map(MboxCodec.split)?.count == 2, "mbox: Apple Mail .mbox packages are read")
        let crlf = Data(String(decoding: box, as: UTF8.self).replacingOccurrences(of: "\n", with: "\r\n").utf8)
        check(MboxCodec.split(crlf).count == 2, "mbox: CRLF mbox files split the same way")
    }
}
