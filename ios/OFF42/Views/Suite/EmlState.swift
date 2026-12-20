import Combine
import Foundation
import SwiftUI
import UIKit

// EML42 on iPhone and iPad: the observable state of the mail screens (the Mac's MailAppState), over an EmlStore.

enum EmlListFilter: String, CaseIterable {
    case all, unread, attachments

    var title: String {
        switch self {
        case .all: return tr("eml_filter_all")
        case .unread: return tr("eml_filter_unread")
        case .attachments: return tr("eml_filter_attachments")
        }
    }
}

/// What the first column shows: a mailbox (of all accounts), one account's Inbox, or the shared contacts.
enum EmlSidebarItem: Hashable {
    case box(EmlMailboxKind)
    case account(String)
    case contacts
}

struct EmlComposeContext: Identifiable {
    let id = UUID()
    var replyTo: EmlMessage? = nil
    var forward = false
    var replyAll = false
    var editingDraft: EmlMessage? = nil
    var initialBody = ""
    var initialTo = ""
}

/// A transient notice at the bottom (archived, sent, …) with an optional action (Undo).
struct EmlToast: Identifiable {
    let id = UUID()
    var text: String
    var action: String? = nil
    var perform: (() -> Void)? = nil
    /// Long enough to reach Undo after the pop back to the list (and with VoiceOver reading it out).
    var seconds: Double = 10
}

@MainActor
final class EmlAppState: ObservableObject {
    static let shared = EmlAppState()

    let store: EmlStore
    @Published var sidebar: EmlSidebarItem? = .box(.inbox)
    @Published var selectedMessageId: String? = nil
    @Published var selectedContactId: String? = nil
    @Published var searchText = ""
    @Published var listFilter: EmlListFilter = .all
    @Published var statusText = ""
    @Published var lastSync: Date? = nil
    @Published var errorText: String? = nil
    @Published var isSyncing = false
    @Published var messages: [EmlMessage] = []
    @Published var accounts: [EmlAccount] = []
    @Published var quickReplyText = ""
    @Published var pendingSendId: String? = nil
    @Published var compose: EmlComposeContext? = nil
    @Published var showSettings = false
    @Published var showAddAccount = false
    @Published var showEMLImporter = false
    @Published var toast: EmlToast? = nil
    /// iPhone (compact width): the list does not pre-select a message, and acting on the open message returns to the list.
    var isCompact = true
    weak var undoManager: UndoManager?

    private var pendingSendWork: DispatchWorkItem?
    private var pendingDraftText = ""
    private var toastWork: DispatchWorkItem?
    /// Temporary files written for attachments and .eml exports (written once per message).
    private var fileCache: [String: URL] = [:]
    static var undoSendSeconds: Double = 10

    init(store: EmlStore = EmlStore()) {
        self.store = store
        syncFromStore()
    }

    // MARK: Lists

    var selectedMailbox: EmlMailboxKind {
        if case .box(let b) = sidebar { return b }
        return .inbox
    }

    var selectedAccountId: String? {
        if case .account(let id) = sidebar { return id }
        return nil
    }

    var showsContacts: Bool { sidebar == .contacts }

    var listTitle: String {
        if let id = selectedAccountId, let acc = accounts.first(where: { $0.id == id }) {
            return acc.displayName.isEmpty ? acc.email : acc.displayName
        }
        return selectedMailbox.title
    }

    var visibleMessages: [EmlMessage] {
        var list = store.messages(in: selectedMailbox, query: searchText)
        if let accId = selectedAccountId { list = list.filter { $0.accountId == accId } }
        switch listFilter {
        case .all: break
        case .unread: list = list.filter { !$0.isRead }
        case .attachments: list = list.filter { !$0.attachments.isEmpty }
        }
        return list
    }

    var listSubtitle: String {
        let list = visibleMessages
        let unread = list.filter { !$0.isRead }.count
        if unread > 0 { return tr("eml_n_unread", unread) }
        return list.count == 1 ? tr("eml_one_message") : tr("eml_n_messages", list.count)
    }

    var selectedMessage: EmlMessage? {
        guard let id = selectedMessageId else { return nil }
        return messages.first { $0.id == id }
    }

    func unreadCount(_ box: EmlMailboxKind) -> Int { store.unreadCount(in: box) }

    func unreadCount(account id: String) -> Int {
        store.messages.filter { $0.accountId == id && $0.mailbox == .inbox && !$0.isRead }.count
    }

    var sidebarBoxes: [EmlMailboxKind] {
        EmlMailboxKind.sidebarOrder.filter { $0 != .outbox || !store.messages(in: .outbox).isEmpty }
    }

    func syncFromStore() {
        accounts = store.accounts
        messages = store.messages
        let visible = visibleMessages
        if let sid = selectedMessageId, !visible.contains(where: { $0.id == sid }), !messages.contains(where: { $0.id == sid }) {
            selectedMessageId = isCompact ? nil : visible.first?.id
        } else if selectedMessageId == nil && !isCompact && !showsContacts {
            selectedMessageId = visible.first?.id
        }
    }

    func select(_ item: EmlSidebarItem?) {
        sidebar = item
        selectedMessageId = nil
        if item == .contacts, selectedContactId == nil, !isCompact {
            selectedContactId = EmlContactStore.shared.contacts.first?.id
        }
        syncFromStore()
    }

    // MARK: Message operations

    func markRead(_ msg: EmlMessage, read: Bool = true) {
        guard let i = store.messages.firstIndex(where: { $0.id == msg.id }), store.messages[i].isRead != read else { return }
        store.messages[i].isRead = read
        store.save()
        syncFromStore()
    }

    func toggleStar(_ msg: EmlMessage) {
        guard let i = store.messages.firstIndex(where: { $0.id == msg.id }) else { return }
        store.messages[i].isStarred.toggle()
        store.save()
        syncFromStore()
    }

    /// Archive or Delete (Delete in Trash removes the message). Undo (toast or ⌘Z) puts it back where it was.
    func move(_ msg: EmlMessage, to box: EmlMailboxKind) {
        guard let i = store.messages.firstIndex(where: { $0.id == msg.id }) else { return }
        let before = store.messages[i]
        let list = visibleMessages
        let nextId: String? = {
            guard let k = list.firstIndex(where: { $0.id == msg.id }) else { return nil }
            if k + 1 < list.count { return list[k + 1].id }
            return k > 0 ? list[k - 1].id : nil
        }()
        let removed = box == .trash && before.mailbox == .trash
        if removed { store.messages.remove(at: i) } else { store.messages[i].mailbox = box }
        store.save()
        if selectedMessageId == msg.id { selectedMessageId = isCompact ? nil : nextId }
        syncFromStore()
        let label = box == .archive ? tr("eml_archived") : (removed ? tr("eml_deleted_forever") : tr("eml_moved_to_trash"))
        undoManager?.registerUndo(withTarget: self) { state in Task { @MainActor in state.restore(before) } }
        undoManager?.setActionName(box == .archive ? tr("eml_move_to_archive") : tr("eml_delete"))
        show(EmlToast(text: label, action: tr("eml_undo"), perform: { [weak self] in self?.restore(before) }))
    }

    func restore(_ msg: EmlMessage) {
        if let i = store.messages.firstIndex(where: { $0.id == msg.id }) {
            store.messages[i] = msg
        } else {
            store.messages.insert(msg, at: 0)
        }
        store.save()
        if case .box(let b) = sidebar, b != msg.mailbox, b != .starred { sidebar = .box(msg.mailbox) }
        if !isCompact { selectedMessageId = msg.id }
        toast = nil
        syncFromStore()
    }

    func archiveSelected() { if let m = selectedMessage { move(m, to: .archive) } }
    func deleteSelected() { if let m = selectedMessage { move(m, to: .trash) } }

    // MARK: Accounts

    func addAccount(_ acc: EmlAccount, password: String) {
        store.accounts.removeAll { $0.id == acc.id }
        store.accounts.append(acc)
        store.save()
        if !password.isEmpty { EmlKeychain.savePassword(password, accountId: acc.id) }
        syncFromStore()
    }

    func removeAccount(_ acc: EmlAccount) {
        store.accounts.removeAll { $0.id == acc.id }
        store.save()
        EmlKeychain.deletePassword(accountId: acc.id)
        if selectedAccountId == acc.id { sidebar = .box(.inbox) }
        syncFromStore()
        show(EmlToast(text: tr("eml_removed", acc.email)))
    }

    // MARK: Sending (Undo Send, as on the Mac)

    /// The reply typed in the bar under a message: "Re:" subject, the original quoted, sent after the Undo Send delay.
    nonisolated static func quickReply(to orig: EmlMessage, body: String, replyAll: Bool, account acc: EmlAccount?) -> EmlMessage {
        let trimmed = body.trimmingCharacters(in: .whitespacesAndNewlines)
        let mine = Set([acc?.email.lowercased()].compactMap { $0 })
        let cc = replyAll ? [orig.to, orig.cc].joined(separator: ",").split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty && !mine.contains(emlAddress($0).lowercased()) }
            .joined(separator: ", ") : ""
        return EmlMessage(id: UUID().uuidString, accountId: acc?.id ?? "local", mailbox: .outbox, uid: nil,
                          messageId: "<\(UUID().uuidString)@eml42.off42>", inReplyTo: orig.messageId,
                          from: acc?.email ?? "me@local.off42", to: orig.from, cc: cc,
                          subject: replySubject(orig.subject), dateISO: EmlDates.rfc(Date()),
                          textBody: trimmed + "\n\n> " + orig.quotableText.replacingOccurrences(of: "\n", with: "\n> "),
                          htmlBody: nil, attachments: [], isRead: true, isStarred: false)
    }

    nonisolated static func replySubject(_ s: String) -> String { s.lowercased().hasPrefix("re:") ? s : "Re: \(s)" }
    nonisolated static func forwardSubject(_ s: String) -> String { s.lowercased().hasPrefix("fwd:") ? s : "Fwd: \(s)" }

    func account(for msg: EmlMessage) -> EmlAccount? {
        store.accounts.first(where: { $0.id == msg.accountId }) ?? store.accounts.first
    }

    func sendQuickReply(to orig: EmlMessage, replyAll: Bool = false) {
        let body = quickReplyText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !body.isEmpty else { return }
        let msg = Self.quickReply(to: orig, body: body, replyAll: replyAll, account: account(for: orig))
        quickReplyText = ""
        queueSend(msg, draftText: body)
    }

    /// Puts a message in Outbox and hands it to SMTP after `undoSendSeconds` unless Undo is pressed.
    func queueSend(_ msg: EmlMessage, draftText: String = "") {
        flushPendingSend()
        store.addMessage(msg)
        pendingSendId = msg.id
        pendingDraftText = draftText
        syncFromStore()
        let work = DispatchWorkItem { [weak self] in Task { @MainActor in self?.flushPendingSend() } }
        pendingSendWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.undoSendSeconds, execute: work)
        show(EmlToast(text: tr("eml_sending"), action: tr("eml_undo"), perform: { [weak self] in self?.undoSend() },
                      seconds: Self.undoSendSeconds))
    }

    func undoSend() {
        guard let id = pendingSendId else { return }
        pendingSendWork?.cancel()
        pendingSendWork = nil
        pendingSendId = nil
        let msg = store.messages.first { $0.id == id }
        store.messages.removeAll { $0.id == id }
        store.save()
        if !pendingDraftText.isEmpty {
            quickReplyText = pendingDraftText
            toast = nil
        } else if var m = msg {
            // A message from the compose sheet goes back to Drafts.
            m.mailbox = .drafts
            store.addMessage(m)
            show(EmlToast(text: tr("eml_moved_to_drafts")))
        }
        pendingDraftText = ""
        syncFromStore()
    }

    func flushPendingSend() {
        guard pendingSendId != nil else { return }
        pendingSendWork?.cancel()
        pendingSendWork = nil
        pendingSendId = nil
        pendingDraftText = ""
        if store.accounts.isEmpty {
            show(EmlToast(text: tr("eml_saved_in_outbox")))
        } else {
            syncAll()
        }
    }

    /// Saves the compose sheet's message to Drafts or sends it (Outbox, Undo Send).
    func finishCompose(_ msg: EmlMessage, replacing draft: EmlMessage?, send: Bool) {
        if let draft { store.messages.removeAll { $0.id == draft.id } }
        if send {
            queueSend(msg)
        } else {
            store.addMessage(msg)
            syncFromStore()
            show(EmlToast(text: tr("eml_saved_to_drafts")))
        }
    }

    // MARK: Sync

    var syncLine: String {
        if isSyncing { return tr("eml_checking") }
        if !statusText.isEmpty { return statusText }
        if accounts.isEmpty { return tr("eml_offline_connect") }
        guard let t = lastSync else { return tr("eml_not_updated") }
        if Date().timeIntervalSince(t) < 60 { return tr("eml_updated_now") }
        return tr("eml_updated_at", EmlDates.format(t, "jmm"))
    }

    func syncAll() {
        Task { await syncAllNow() }
    }

    /// Sends Outbox, then fetches each account's newest Inbox mail (pull to refresh, Get New Mail, ⇧⌘N).
    func syncAllNow() async {
        guard !store.accounts.isEmpty else { showAddAccount = true; showSettings = true; return }
        guard !isSyncing else { return }
        isSyncing = true
        statusText = ""
        let accs = store.accounts
        var imported = 0
        var lastError: String? = nil
        for msg in store.messages(in: .outbox) where msg.id != pendingSendId {
            guard let acc = accs.first(where: { $0.id == msg.accountId }) ?? accs.first,
                  let pwd = EmlKeychain.loadPassword(accountId: acc.id) else { continue }
            do {
                try await EmlSMTP.send(message: msg, account: acc, password: pwd)
                if let i = store.messages.firstIndex(where: { $0.id == msg.id }) { store.messages[i].mailbox = .sent }
            } catch {
                lastError = error.localizedDescription
            }
        }
        for acc in accs {
            guard let pwd = EmlKeychain.loadPassword(accountId: acc.id) else { continue }
            do {
                let fetched = try await EmlIMAP.syncInbox(account: acc, password: pwd, limit: 30)
                for m in fetched where store.addMessage(m) { imported += 1 }
            } catch {
                lastError = error.localizedDescription
            }
        }
        store.save()
        isSyncing = false
        errorText = lastError
        if lastError == nil { lastSync = Date() }
        statusText = imported == 1 ? tr("eml_one_new") : (imported > 0 ? tr("eml_n_new", imported) : "")
        syncFromStore()
    }

    // MARK: .eml files

    /// Opens an .eml file: the message goes to Inbox (once per Message-ID) and is shown.
    @discardableResult
    func openEML(_ url: URL) -> Bool {
        let access = url.startAccessingSecurityScopedResource()
        defer { if access { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url), !data.isEmpty else {
            show(EmlToast(text: tr("eml_open_failed", url.lastPathComponent)))
            return false
        }
        var msg = EmlCodec.parse(data: data, accountId: "local", mailbox: .inbox)
        if let existing = store.messages.first(where: { $0.messageId == msg.messageId && $0.accountId == "local" }) {
            msg = existing
        } else {
            store.addMessage(msg)
        }
        sidebar = .box(msg.mailbox)
        searchText = ""
        listFilter = .all
        selectedMessageId = msg.id
        syncFromStore()
        return true
    }

    /// Imports .eml and .mbox files (Files picker with several files, Open In / Share, drag and drop on iPad).
    /// Duplicates (same Message-ID) are skipped. Opens the message when exactly one file with one message came in.
    @discardableResult
    func importMailFiles(_ urls: [URL]) -> Int {
        if urls.count == 1, let u = urls.first, Self.isEML(u) { return openEML(u) ? 1 : 0 }
        var added: [EmlMessage] = []
        var failed: [String] = []
        for url in urls {
            let access = url.startAccessingSecurityScopedResource()
            defer { if access { url.stopAccessingSecurityScopedResource() } }
            guard let data = try? Data(contentsOf: url), !data.isEmpty else { failed.append(url.lastPathComponent); continue }
            let raws: [Data]
            if let box = EmlMbox.split(data) { raws = box } else if Self.looksLikeMessage(data) { raws = [data] } else {
                failed.append(url.lastPathComponent); continue
            }
            for raw in raws {
                var msg = EmlCodec.parse(data: raw, accountId: "local", mailbox: .inbox)
                msg.isRead = Self.statusSaysRead(raw)
                if !store.messages.contains(where: { $0.messageId == msg.messageId && $0.accountId == "local" }),
                   !added.contains(where: { $0.messageId == msg.messageId }) {
                    added.append(msg)
                }
            }
        }
        // Oldest first: each is put on top, so the newest imported message ends up first in the list.
        added.sort { (EmlDates.parse($0.dateISO) ?? .distantPast) < (EmlDates.parse($1.dateISO) ?? .distantPast) }
        let n = store.addMessages(added)
        sidebar = .box(.inbox)
        searchText = ""
        listFilter = .all
        syncFromStore()
        if let bad = failed.first, n == 0 {
            show(EmlToast(text: tr("eml_open_failed", bad)))
        } else {
            show(EmlToast(text: tr("eml_imported_n", n)))
        }
        return n
    }

    nonisolated static func isEML(_ url: URL) -> Bool { url.pathExtension.lowercased() == "eml" }

    /// An RFC 5322 message starts with header lines ("Name: value").
    nonisolated static func looksLikeMessage(_ data: Data) -> Bool {
        let head = String(decoding: data.prefix(2048), as: UTF8.self)
        guard let first = head.split(separator: "\n", maxSplits: 1).first else { return false }
        return first.range(of: "^[A-Za-z][A-Za-z0-9-]*:", options: .regularExpression) != nil
    }

    /// mbox writers keep the read state in "Status: RO" (Thunderbird, mutt) or "X-Mozilla-Status" (bit 0x0001).
    nonisolated static func statusSaysRead(_ raw: Data) -> Bool {
        let text = String(decoding: raw.prefix(16_384), as: UTF8.self).replacingOccurrences(of: "\r\n", with: "\n")
        let header = text.components(separatedBy: "\n\n").first ?? ""
        let h = EmlCodec.parseHeaders(header)
        if let st = h["status"], st.contains("R") { return true }
        if let moz = h["x-mozilla-status"], let v = Int(moz.trimmingCharacters(in: .whitespaces), radix: 16) { return v & 1 == 1 }
        return false
    }

    /// Messages as one mboxrd file in the temporary folder (a folder or a selection; Share, Save to Files).
    func mboxFile(for msgs: [EmlMessage], name: String) -> URL? {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("EML42-export", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(Self.safeFileName(name.isEmpty ? "Mail" : name) + ".mbox")
        let data = EmlMbox.join(msgs.map { (EmlCodec.compose($0), $0.from, EmlDates.parse($0.dateISO) ?? Date()) })
        guard (try? data.write(to: url, options: .atomic)) != nil else { return nil }
        return url
    }

    /// The message as a PDF in the temporary folder (Share as PDF).
    func pdfFile(for msg: EmlMessage) -> URL? {
        let key = "pdf|\(msg.id)|\(msg.subject)"
        if let u = fileCache[key], FileManager.default.fileExists(atPath: u.path) { return u }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("EML42-export", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(Self.safeFileName(msg.subject.isEmpty ? "message" : msg.subject) + ".pdf")
        guard (try? EmlPDF.render(msg).write(to: url, options: .atomic)) != nil else { return nil }
        fileCache[key] = url
        return url
    }

    /// The message as an .eml file in the temporary folder (Share, Save to Files).
    func emlFile(for msg: EmlMessage) -> URL? {
        let key = "eml|\(msg.id)|\(msg.subject)"
        if let u = fileCache[key], FileManager.default.fileExists(atPath: u.path) { return u }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("EML42-export", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(Self.safeFileName(msg.subject.isEmpty ? "message" : msg.subject) + ".eml")
        guard (try? EmlCodec.compose(msg).write(to: url, options: .atomic)) != nil else { return nil }
        fileCache[key] = url
        return url
    }

    /// An attachment written to a temporary file (Quick Look, Share, Save to Files).
    func attachmentFile(_ att: EmlAttachment, of msg: EmlMessage) -> URL? {
        let key = "att|\(msg.id)|\(att.filename)|\(att.sizeBytes)"
        if let u = fileCache[key], FileManager.default.fileExists(atPath: u.path) { return u }
        guard let data = att.data else { return nil }
        let folder = String(msg.id.filter { $0.isLetter || $0.isNumber }.prefix(40))
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("EML42-attachments/\(folder)", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(Self.safeFileName(att.filename))
        guard (try? data.write(to: url, options: .atomic)) != nil else { return nil }
        fileCache[key] = url
        return url
    }

    nonisolated static func safeFileName(_ s: String) -> String {
        let cleaned = s.replacingOccurrences(of: "[/\\\\:\\x00-\\x1F]", with: "_", options: .regularExpression)
            .trimmingCharacters(in: .whitespacesAndNewlines)
        let name = cleaned.hasPrefix(".") ? "_" + cleaned.dropFirst() : cleaned
        return name.isEmpty ? "attachment" : String(name.prefix(120))
    }

    // MARK: Toasts

    func show(_ t: EmlToast) {
        toastWork?.cancel()
        toast = t
        let id = t.id
        let work = DispatchWorkItem { [weak self] in Task { @MainActor in if self?.toast?.id == id { self?.toast = nil } } }
        toastWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + t.seconds, execute: work)
    }

    // MARK: People (COM42 call, CAL42 meeting)

    nonisolated static func callURL(name: String, slug: String) -> (app: URL?, web: URL?) {
        let s = slug.isEmpty ? "call-\(String(name.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }.prefix(20)))" : slug
        return (URL(string: "com42://join/\(s)"), URL(string: "https://com.off42.cc/join/\(s)"))
    }

    nonisolated static func meetingURL(name: String, email: String) -> URL? {
        var c = URLComponents()
        c.scheme = "cal42"; c.host = "new"
        c.queryItems = [URLQueryItem(name: "title", value: tr("eml_meeting_with", name)),
                        URLQueryItem(name: "attendee", value: email.isEmpty ? name : "\(name) <\(email)>")]
        return c.url
    }

    /// Calls in COM42: the app when installed, otherwise the call page on com.off42.cc.
    func call(name: String, slug: String) {
        let urls = Self.callURL(name: name, slug: slug)
        guard let app = urls.app else { return }
        UIApplication.shared.open(app) { ok in
            if !ok, let web = urls.web { UIApplication.shared.open(web) }
        }
    }

    func meeting(name: String, email: String) {
        guard let url = Self.meetingURL(name: name, email: email) else { return }
        UIApplication.shared.open(url) { [weak self] ok in
            if !ok { Task { @MainActor in self?.show(EmlToast(text: tr("eml_cal_missing"))) } }
        }
    }
}
