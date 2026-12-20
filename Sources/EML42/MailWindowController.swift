import AppKit
import Combine
import Shared
import SharedContacts
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// MARK: - Observable State Bridge

enum MailListFilter: CaseIterable {
    case all, unread, attachments

    var title: String {
        switch self {
        case .all: return L("All")
        case .unread: return L("Unread")
        case .attachments: return L("Attachments")
        }
    }
}

let mailAccent = Color(red: 0.012, green: 0.412, blue: 0.631) // #0369A1

/// Accent-coloured text: the accent itself in light mode, a lighter blue on dark backgrounds (contrast).
func mailInk(_ scheme: ColorScheme) -> Color {
    scheme == .dark ? Color(red: 0.42, green: 0.71, blue: 0.95) : mailAccent
}

final class MailAppState: ObservableObject {
    static let shared = MailAppState()

    @Published var selectedMailbox: MailboxKind = .inbox
    @Published var showContactsView: Bool = false
    @Published var selectedContactId: String? = nil
    @Published var selectedAccountId: String? = nil // nil = all accounts
    @Published var selectedMessageId: String? = nil
    @Published var searchText: String = ""
    @Published var listFilter: MailListFilter = .all
    @Published var statusText: String = ""
    @Published var lastSync: Date? = nil
    @Published var errorText: String? = nil
    @Published var isSyncing: Bool = false
    @Published var messages: [MailMessage] = []
    @Published var accounts: [MailAccount] = []
    @Published var showAddAccountSheet = false
    @Published var quickReplyText: String = ""
    /// Undo Send: the message waits in Outbox this long before it is handed to SMTP.
    @Published var pendingSendId: String? = nil
    @Published var senderCardOpen = false
    @Published var focusSearch = false
    weak var undoManager: UndoManager?
    private var pendingSendWork: DispatchWorkItem?
    static let undoSendSeconds: Double = 10

    struct ComposeContext: Identifiable {
        let id = UUID()
        var replyTo: MailMessage?
        var forward: Bool
        var replyAll: Bool = false
        var editingDraft: MailMessage? = nil
        var initialBody: String = ""
        var initialTo: String = ""
    }

    init() { syncFromStore() }

    func syncFromStore() {
        accounts = MailStore.shared.accounts
        messages = MailStore.shared.messages
        if let sid = selectedMessageId, !visibleMessages.contains(where: { $0.id == sid }) {
            selectedMessageId = visibleMessages.first?.id
        } else if selectedMessageId == nil {
            selectedMessageId = visibleMessages.first?.id
        }
    }

    var visibleMessages: [MailMessage] {
        var list = MailStore.shared.messages(in: selectedMailbox, query: searchText)
        if let accId = selectedAccountId {
            list = list.filter { $0.accountId == accId }
        }
        switch listFilter {
        case .all: break
        case .unread: list = list.filter { !$0.isRead }
        case .attachments: list = list.filter { !$0.attachments.isEmpty }
        }
        return list
    }

    var selectedMessage: MailMessage? {
        guard let id = selectedMessageId else { return nil }
        return messages.first(where: { $0.id == id })
    }

    /// Full compose, reply or forward opens in its own window (not a sheet over the mailbox).
    func compose(_ ctx: ComposeContext) { ComposeWindows.open(ctx) }

    func markRead(_ msg: MailMessage, read: Bool = true) {
        if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }), MailStore.shared.messages[i].isRead != read {
            MailStore.shared.messages[i].isRead = read
            MailStore.shared.save()
            syncFromStore()
        }
    }

    func toggleStar(_ msg: MailMessage) {
        if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) {
            MailStore.shared.messages[i].isStarred.toggle()
            MailStore.shared.save()
            syncFromStore()
        }
    }

    /// Moves a message (Archive ⌃⌘A, Delete ⌘⌫). ⌘Z puts it back where it was and selects it again.
    func move(_ msg: MailMessage, to box: MailboxKind) {
        guard let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) else { return }
        let before = MailStore.shared.messages[i]
        let list = visibleMessages
        let nextId: String? = {
            guard let k = list.firstIndex(where: { $0.id == msg.id }) else { return nil }
            if k + 1 < list.count { return list[k + 1].id }
            return k > 0 ? list[k - 1].id : nil
        }()
        if box == .trash && before.mailbox == .trash {
            MailStore.shared.messages.remove(at: i)
        } else {
            MailStore.shared.messages[i].mailbox = box
        }
        MailStore.shared.save()
        if selectedMessageId == msg.id { selectedMessageId = nextId }
        syncFromStore()
        undoManager?.registerUndo(withTarget: self) { state in state.restore(before) }
        undoManager?.setActionName(box == .archive ? L("Move to Archive") : L("Delete"))
    }

    private func restore(_ msg: MailMessage) {
        let current = MailStore.shared.messages.first { $0.id == msg.id }
        if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) {
            MailStore.shared.messages[i] = msg
        } else {
            MailStore.shared.messages.insert(msg, at: 0)
        }
        MailStore.shared.save()
        if let current { undoManager?.registerUndo(withTarget: self) { $0.restore(current) } }
        if selectedMailbox != msg.mailbox && msg.mailbox != .starred { selectedMailbox = msg.mailbox }
        selectedMessageId = msg.id
        syncFromStore()
    }

    func archiveSelected() { if let m = selectedMessage { move(m, to: .archive) } }
    func deleteSelected() { if let m = selectedMessage { move(m, to: .trash) } }

    func removeAccount(_ acc: MailAccount) {
        MailStore.shared.accounts.removeAll { $0.id == acc.id }
        MailStore.shared.save()
        if selectedAccountId == acc.id { selectedAccountId = nil }
        syncFromStore()
        statusText = L("Removed %@", acc.email)
    }

    /// Return in the reply field under the message (or ⇧⌘D): sends after the Undo Send delay.
    func sendQuickReply(to orig: MailMessage, body: String, replyAll: Bool = false) {
        let trimmed = body.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return }
        let acc = MailStore.shared.accounts.first(where: { $0.id == orig.accountId }) ?? MailStore.shared.accounts.first
        let quoted = trimmed + "\n\n> " + orig.textBody.replacingOccurrences(of: "\n", with: "\n> ")
        let msg = MailMessage(
            id: UUID().uuidString,
            accountId: acc?.id ?? "local",
            mailbox: .outbox,
            uid: nil,
            messageId: "<\(UUID().uuidString)@eml42.off42>",
            inReplyTo: orig.messageId,
            from: acc?.email ?? "me@local.off42",
            to: orig.from,
            cc: replyAll ? [orig.to, orig.cc].filter { !$0.isEmpty }.joined(separator: ", ") : "",
            subject: orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)",
            dateISO: Self.nowDateString(),
            textBody: quoted,
            htmlBody: nil,
            attachments: [],
            isRead: true,
            isStarred: false
        )
        quickReplyText = ""
        queueSend(msg, draftText: trimmed)
    }

    private var pendingDraftText = ""

    /// Puts a message in Outbox and hands it to SMTP after `undoSendSeconds` unless Undo Send is pressed.
    func queueSend(_ msg: MailMessage, draftText: String = "") {
        flushPendingSend()
        MailStore.shared.addMessage(msg)
        pendingSendId = msg.id
        pendingDraftText = draftText
        syncFromStore()
        let work = DispatchWorkItem { [weak self] in self?.flushPendingSend() }
        pendingSendWork = work
        DispatchQueue.main.asyncAfter(deadline: .now() + Self.undoSendSeconds, execute: work)
    }

    func undoSend() {
        guard let id = pendingSendId else { return }
        pendingSendWork?.cancel()
        pendingSendWork = nil
        pendingSendId = nil
        let msg = MailStore.shared.messages.first { $0.id == id }
        MailStore.shared.messages.removeAll { $0.id == id }
        MailStore.shared.save()
        if !pendingDraftText.isEmpty {
            quickReplyText = pendingDraftText
        } else if var m = msg {
            // A message from the compose window goes back to Drafts.
            m.mailbox = .drafts
            MailStore.shared.addMessage(m)
            statusText = L("Moved to Drafts")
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
        if MailStore.shared.accounts.isEmpty {
            statusText = L("Saved in Outbox. Connect a mailbox to send.")
        } else {
            syncAll()
        }
    }

    static func nowDateString() -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "EEE, d MMM yyyy HH:mm:ss Z"
        return f.string(from: Date())
    }

    func syncAll() {
        guard !MailStore.shared.accounts.isEmpty else { MailSettingsWindow.show(addAccount: true); return }
        isSyncing = true
        statusText = L("Checking for mail…")
        let accs = MailStore.shared.accounts
        Task {
            var importedCount = 0
            var lastError: String? = nil

            let outbox = await MainActor.run { MailStore.shared.messages(in: .outbox) }
            for msg in outbox {
                if let acc = accs.first(where: { $0.id == msg.accountId }) ?? accs.first,
                   let pwd = MailKeychain.loadPassword(accountId: acc.id) {
                    do {
                        try await SMTPSender.send(message: msg, account: acc, password: pwd)
                        await MainActor.run {
                            if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) {
                                MailStore.shared.messages[i].mailbox = .sent
                            }
                        }
                    } catch {
                        lastError = error.localizedDescription
                    }
                }
            }
            for acc in accs {
                guard let pwd = MailKeychain.loadPassword(accountId: acc.id) else { continue }
                do {
                    let fetched = try await IMAPSync.syncInbox(account: acc, password: pwd, limit: 30)
                    let added = await MainActor.run { () -> Int in
                        var delta = 0
                        for m in fetched {
                            let c = MailStore.shared.messages.count
                            MailStore.shared.addMessage(m)
                            if MailStore.shared.messages.count > c { delta += 1 }
                        }
                        return delta
                    }
                    importedCount += added
                } catch {
                    lastError = error.localizedDescription
                }
            }
            let finalImported = importedCount
            let finalErr = lastError
            await MainActor.run {
                MailStore.shared.save()
                self.isSyncing = false
                self.errorText = finalErr
                if finalErr == nil { self.lastSync = Date() }
                self.statusText = finalImported == 1 ? L("1 new message") : (finalImported > 0 ? L("%d new messages", finalImported) : "")
                self.syncFromStore()
            }
        }
    }
}

// MARK: - Safe HTML Reader (no reload flicker; links open in the browser)

/// Remote content in HTML mail (the iPhone and iPad EmlHTML rules): blocked by a Content-Security-Policy unless the
/// user loads it for that message, so tracking pixels and remote style sheets make no request when a message opens.
enum MailHTML {
    /// Whether a message's HTML asks for anything from the network (images, styles, frames, fonts).
    static func hasRemoteContent(_ html: String) -> Bool {
        // Links (<a href>) are not loads; sources, backgrounds, style sheets and CSS url() are.
        html.range(of: "(src|background|srcset)\\s*=\\s*[\"']?\\s*(https?:)?//|<link[^>]*href\\s*=\\s*[\"']?\\s*(https?:)?//|url\\(\\s*[\"']?\\s*(https?:)?//",
                   options: [.regularExpression, .caseInsensitive]) != nil
    }

    /// The page's Content-Security-Policy: without `allowRemote` every network load is refused (data: images still show).
    static func policy(allowRemote: Bool) -> String {
        let csp = allowRemote
            ? "default-src 'none'; img-src * data: cid:; style-src 'unsafe-inline' *; font-src * data:; media-src *"
            : "default-src 'none'; img-src data: cid:; style-src 'unsafe-inline'; font-src data:"
        return "<meta http-equiv='Content-Security-Policy' content=\"\(csp)\">"
    }

    /// Removes scripts, inline event handlers and the message's own meta refresh/CSP (scripts are also disabled).
    static func stripActive(_ html: String) -> String {
        html.replacingOccurrences(of: "<script[\\s\\S]*?</script\\s*>", with: "", options: [.regularExpression, .caseInsensitive])
            .replacingOccurrences(of: "\\son[a-z]+\\s*=\\s*(\"[^\"]*\"|'[^']*'|[^\\s>]+)", with: "", options: [.regularExpression, .caseInsensitive])
            .replacingOccurrences(of: "<meta[^>]*http-equiv[^>]*>", with: "", options: [.regularExpression, .caseInsensitive])
    }
}

/// The web view is as tall as the message, so attachments follow the text directly. Wheel events go to the
/// surrounding scroll view (the whole message scrolls as one sheet).
private final class MailWebView: WKWebView {
    var onWidthChange: (() -> Void)?
    private var lastWidth: CGFloat = 0

    override func setFrameSize(_ newSize: NSSize) {
        super.setFrameSize(newSize)
        if abs(newSize.width - lastWidth) > 0.5 { lastWidth = newSize.width; onWidthChange?() }
    }

    override func scrollWheel(with event: NSEvent) { nextResponder?.scrollWheel(with: event) }
}

private struct MailHTMLView: NSViewRepresentable {
    let html: String
    @Binding var height: CGFloat

    final class Coordinator: NSObject, WKNavigationDelegate {
        var lastHTML: String = ""
        var height: Binding<CGFloat>

        init(height: Binding<CGFloat>) { self.height = height }

        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            if navigationAction.navigationType == .linkActivated, let url = navigationAction.request.url {
                NSWorkspace.shared.open(url)
                decisionHandler(.cancel)
                return
            }
            decisionHandler(.allow)
        }

        func webView(_ webView: WKWebView, didFinish navigation: WKNavigation!) {
            measure(webView)
            // Images may arrive after the document has finished loading.
            for delay in [0.4, 1.2, 3.0] {
                DispatchQueue.main.asyncAfter(deadline: .now() + delay) { [weak self, weak webView] in
                    if let webView { self?.measure(webView) }
                }
            }
        }

        /// Script run by the app (page scripts stay disabled).
        func measure(_ webView: WKWebView) {
            webView.evaluateJavaScript("Math.ceil(document.getElementById('eml42-body').getBoundingClientRect().height)") { [weak self] value, _ in
                guard let self, let h = (value as? NSNumber).map({ CGFloat($0.doubleValue) }), h > 0 else { return }
                if abs(self.height.wrappedValue - h) > 1 { self.height.wrappedValue = h }
            }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(height: $height) }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.defaultWebpagePreferences.allowsContentJavaScript = false
        let wv = MailWebView(frame: .zero, configuration: cfg)
        wv.navigationDelegate = context.coordinator
        wv.setValue(false, forKey: "drawsBackground")
        let coordinator = context.coordinator
        wv.onWidthChange = { [weak wv] in if let wv { coordinator.measure(wv) } }
        return wv
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {
        context.coordinator.height = $height
        guard context.coordinator.lastHTML != html else { return }
        context.coordinator.lastHTML = html
        nsView.loadHTMLString(html, baseURL: nil)
    }
}

// MARK: - Layout probes (selftest checks where the list title, body, attachments and reply bar end up)

struct MailFramesKey: PreferenceKey {
    static let defaultValue: [String: CGRect] = [:]
    static func reduce(value: inout [String: CGRect], nextValue: () -> [String: CGRect]) {
        value.merge(nextValue()) { _, new in new }
    }
}

enum MailLayoutProbe {
    static var frames: [String: CGRect] = [:]
}

extension View {
    /// Reports this view's frame in the named coordinate space `space` to `MailLayoutProbe`.
    func mailProbe(_ name: String, in space: String) -> some View {
        background(GeometryReader { g in
            Color.clear.preference(key: MailFramesKey.self, value: [name: g.frame(in: .named(space))])
        })
    }

    func mailProbeRoot(_ space: String) -> some View {
        coordinateSpace(name: space)
            .onPreferenceChange(MailFramesKey.self) { frames in MailLayoutProbe.frames.merge(frames) { _, new in new } }
    }
}

// MARK: - Toolbar search (a compact native field next to the message actions)

struct MailSearchField: NSViewRepresentable {
    @Binding var text: String
    /// Edit › Search Mail (⌥⌘F, ⌘K) sets this to focus the field.
    @Binding var focus: Bool
    let prompt: String

    final class Coordinator: NSObject, NSSearchFieldDelegate {
        var parent: MailSearchField
        init(_ parent: MailSearchField) { self.parent = parent }

        func controlTextDidChange(_ obj: Notification) {
            if let f = obj.object as? NSSearchField, parent.text != f.stringValue { parent.text = f.stringValue }
        }

        @objc func changed(_ sender: NSSearchField) {
            if parent.text != sender.stringValue { parent.text = sender.stringValue }
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSSearchField {
        let f = NSSearchField()
        f.placeholderString = prompt
        f.setAccessibilityLabel(prompt)
        f.delegate = context.coordinator
        f.target = context.coordinator
        f.action = #selector(Coordinator.changed(_:))
        f.sendsSearchStringImmediately = true
        return f
    }

    func updateNSView(_ nsView: NSSearchField, context: Context) {
        context.coordinator.parent = self
        if nsView.stringValue != text { nsView.stringValue = text }
        if focus {
            DispatchQueue.main.async {
                nsView.window?.makeFirstResponder(nsView)
                focus = false
            }
        }
    }
}

// MARK: - List header: mailbox name, count and the All / Unread / Attachments switch

/// A rounded-rect tab switch (OFF42 Apple shapes: radius 10, 13 pt, the selected tab tinted with the accent).
struct MailTabSwitch: View {
    @Binding var selection: MailListFilter
    @Environment(\.colorScheme) private var scheme

    var body: some View {
        HStack(spacing: 2) {
            ForEach(MailListFilter.allCases, id: \.self) { f in
                let on = f == selection
                Button { selection = f } label: {
                    Text(f.title)
                        .font(.system(size: 13, weight: on ? .semibold : .regular))
                        .foregroundStyle(on ? mailInk(scheme) : Color.secondary)
                        .lineLimit(1)
                        .minimumScaleFactor(0.8)
                        .padding(.horizontal, 10)
                        .padding(.vertical, 4)
                        .background(RoundedRectangle(cornerRadius: Stage42.buttonRadius - 2, style: .continuous)
                            .fill(on ? mailAccent.opacity(scheme == .dark ? 0.32 : 0.14) : Color.clear))
                        .contentShape(RoundedRectangle(cornerRadius: Stage42.buttonRadius - 2, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(on ? [.isSelected] : [])
            }
        }
        .padding(2)
        .background(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous).fill(Color.primary.opacity(0.05)))
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("Show"))
    }
}

/// One row when the column is wide enough; otherwise the title stays on top and the switch goes under it,
/// so the mailbox name never disappears in a narrow window.
struct MailListHeader: View {
    let title: String
    let subtitle: String
    @Binding var filter: MailListFilter

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 1) {
                    Text(title).font(.system(size: 13.5, weight: .semibold)).lineLimit(1)
                    Text(subtitle).font(.system(size: 11.5)).foregroundStyle(.secondary).lineLimit(1)
                }
                .fixedSize()
                .mailProbe("listTitle", in: "mailList")
                Spacer(minLength: 8)
                MailTabSwitch(selection: $filter).fixedSize().mailProbe("listTabs", in: "mailList")
            }
            VStack(alignment: .leading, spacing: 7) {
                HStack(alignment: .firstTextBaseline, spacing: 6) {
                    Text(title).font(.system(size: 13.5, weight: .semibold)).lineLimit(1).layoutPriority(1)
                    Text(subtitle).font(.system(size: 11.5)).foregroundStyle(.secondary).lineLimit(1)
                    Spacer(minLength: 0)
                }
                .mailProbe("listTitle", in: "mailList")
                MailTabSwitch(selection: $filter).mailProbe("listTabs", in: "mailList")
            }
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 9)
        .frame(minHeight: 52)
        .mailProbeRoot("mailList")
    }
}

// MARK: - Reading: the message as a clean sheet; attachments right under the text; reply field pinned below

struct MailReadingPane: View {
    let msg: MailMessage
    @ObservedObject var state = MailAppState.shared
    @Environment(\.colorScheme) private var scheme
    @State private var htmlHeight: CGFloat = 40
    /// Remote images, style sheets and fonts load only when asked, per message (as on iPhone and iPad).
    @State private var allowRemote = false
    private let accent = mailAccent

    var body: some View {
        VStack(spacing: 0) {
            if msg.mailbox == .drafts {
                HStack(spacing: 10) {
                    Text(L("This is a draft.")).font(.system(size: 12.5))
                    Spacer()
                    Button(L("Continue Editing")) { state.compose(.init(replyTo: nil, forward: false, editingDraft: msg)) }
                        .controlSize(.small)
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 8)
                .background(Color.orange.opacity(0.10))
            }

            ScrollView(.vertical) {
                VStack(alignment: .leading, spacing: 0) {
                    header
                    messageBody
                        .padding(.top, 20)
                        .mailProbe("body", in: "mailPane")
                    if !msg.attachments.isEmpty {
                        LazyVGrid(columns: [GridItem(.adaptive(minimum: 250, maximum: 330), spacing: 10, alignment: .leading)],
                                  alignment: .leading, spacing: 10) {
                            ForEach(Array(msg.attachments.enumerated()), id: \.offset) { _, att in attachmentCard(att) }
                        }
                        .padding(.top, 22)
                        .mailProbe("attachments", in: "mailPane")
                    }
                }
                .padding(.horizontal, 48)
                .padding(.top, 28)
                .padding(.bottom, 24)
                .frame(maxWidth: .infinity, alignment: .leading)
            }

            if state.pendingSendId != nil {
                HStack(spacing: 10) {
                    ProgressView().controlSize(.small)
                    Text(L("Sending…")).font(.system(size: 12.5))
                    Spacer()
                    Button(L("Undo Send")) { state.undoSend() }
                        .keyboardShortcut("z", modifiers: .command)
                    Button(L("Send Now")) { state.flushPendingSend() }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
                .padding(.horizontal, 40)
                .padding(.bottom, 6)
            }

            QuickReplyField(message: msg)
                .padding(.horizontal, 40)
                .padding(.bottom, 20)
                .padding(.top, 6)
                .mailProbe("reply", in: "mailPane")
        }
        .mailProbeRoot("mailPane")
    }

    private var header: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(msg.subject)
                .font(.system(size: 22, weight: .bold))
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: .infinity, alignment: .leading)
                .textSelection(.enabled)
                .accessibilityAddTraits(.isHeader)

            HStack(alignment: .center, spacing: 10) {
                MailAvatar(name: msg.senderDisplayName, side: 36)
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Button { state.senderCardOpen = true } label: {
                            Text(msg.senderDisplayName).font(.system(size: 13, weight: .semibold)).foregroundStyle(.primary).lineLimit(1)
                        }
                        .buttonStyle(.plain)
                        .help(L("Contact card of %@", msg.senderDisplayName))
                        // A labelled button, not a bare "· card" link: opens call / write / meeting for the sender.
                        Button { state.senderCardOpen = true } label: {
                            HStack(spacing: 4) {
                                MailIcon(name: "person", side: 12)
                                Text(L("Contact"))
                            }
                            .font(.system(size: 11.5, weight: .medium))
                            .foregroundStyle(mailInk(scheme))
                            .padding(.horizontal, 7)
                            .padding(.vertical, 2)
                            .background(accent.opacity(scheme == .dark ? 0.28 : 0.10), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(L("Contact card of %@", msg.senderDisplayName) + " — " + L("Call, write or schedule a meeting"))
                        .accessibilityLabel(L("Contact card of %@", msg.senderDisplayName))
                    }
                    .popover(isPresented: $state.senderCardOpen, arrowEdge: .bottom) { SenderCard(message: msg) }
                    Text(recipientLine)
                        .font(.system(size: 12.5))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
                Spacer()
            }
        }
    }

    @ViewBuilder
    private var messageBody: some View {
        if let h = msg.htmlBody, !h.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            VStack(alignment: .leading, spacing: 12) {
                if !allowRemote && MailHTML.hasRemoteContent(h) {
                    HStack(spacing: 8) {
                        MailIcon(name: "eyeOff", side: 14).foregroundStyle(.secondary)
                        Text(L("Remote content is hidden to protect your privacy."))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                        Spacer(minLength: 8)
                        Button(L("Load Remote Content")) { allowRemote = true }
                            .controlSize(.small)
                            .accessibilityIdentifier("eml-load-remote")
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                    .background(Color.secondary.opacity(0.10), in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("eml-remote-banner")
                }
                MailHTMLView(html: wrappedHTML(h), height: $htmlHeight)
                    .frame(height: htmlHeight)
                    .frame(maxWidth: .infinity)
            }
        } else {
            Text(msg.textBody)
                .font(.system(size: 14))
                .lineSpacing(5)
                .textSelection(.enabled)
                .fixedSize(horizontal: false, vertical: true)
                .frame(maxWidth: 640, alignment: .leading)
        }
    }

    private var recipientLine: String {
        let mine = Set(state.accounts.map { $0.email.lowercased() })
        let names = (msg.to + (msg.cc.isEmpty ? "" : ", " + msg.cc))
            .split(separator: ",")
            .map { $0.trimmingCharacters(in: .whitespaces) }
            .filter { !$0.isEmpty }
            .map { r -> String in
                if mine.contains(mailAddress(r).lowercased()) || r == "Вы" || r == "You" { return L("me") }
                if let lt = r.firstIndex(of: "<") {
                    let n = r[..<lt].trimmingCharacters(in: CharacterSet(charactersIn: " \""))
                    if !n.isEmpty { return n }
                }
                return r
            }
        let to = names.isEmpty ? "" : L("to %@", names.joined(separator: ", ")) + " · "
        return to + MailDates.long(msg.dateISO)
    }

    private func attachmentCard(_ att: MailAttachment) -> some View {
        let info = MailApps.app(for: att.filename)
        let size = ByteCountFormatter.string(fromByteCount: Int64(att.sizeBytes), countStyle: .file)
        return Button { openAttachment(att) } label: {
            HStack(spacing: 12) {
                Text(verbatim: info.code)
                    .font(.system(size: 10, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 36, height: 44)
                    .background(info.color, in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(att.filename).font(.system(size: 13, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                    Text(info.app.map { size + " · " + L("open in %@", $0) } ?? size)
                        .font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                }
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 10)
            .frame(maxWidth: 330)
            .overlay(RoundedRectangle(cornerRadius: Stage42.primaryRadius, style: .continuous).strokeBorder(Color.primary.opacity(0.12)))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(info.app.map { L("Open in %@", $0) } ?? L("Open"))
        .contextMenu {
            Button(info.app.map { L("Open in %@", $0) } ?? L("Open")) { openAttachment(att) }
            Button(L("Save Attachment…")) { saveAttachment(att) }
        }
    }

    private func wrappedHTML(_ body: String) -> String {
        "<!doctype html><html><head><meta charset='utf-8'>\(MailHTML.policy(allowRemote: allowRemote))<style>:root{color-scheme:light dark;}html,body{margin:0;padding:0;}body{font-family:-apple-system,BlinkMacSystemFont,sans-serif;font-size:14px;line-height:1.6;color:#1d1d1f;background:transparent;overflow:hidden;}#eml42-body{display:flow-root;}img{max-width:100%;height:auto;border-radius:6px;}blockquote{border-left:3px solid #cbd5e1;margin:8px 0;padding-left:12px;color:#64748b;}@media(prefers-color-scheme:dark){body{color:#f5f5f7;}a{color:#60a5fa;}blockquote{border-left-color:#475569;color:#94a3b8;}}</style></head><body><div id='eml42-body'>\(MailHTML.stripActive(body))</div></body></html>"
    }

    private func openAttachment(_ att: MailAttachment) {
        guard let b64 = att.dataBase64, let data = Data(base64Encoded: b64) else { return }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(att.filename)
        try? data.write(to: tmp)
        if let name = MailApps.app(for: att.filename).app, let appURL = MailApps.appURL(name) {
            NSWorkspace.shared.open([tmp], withApplicationAt: appURL, configuration: NSWorkspace.OpenConfiguration())
            return
        }
        NSWorkspace.shared.open(tmp)
    }

    private func saveAttachment(_ att: MailAttachment) {
        guard let b64 = att.dataBase64, let data = Data(base64Encoded: b64) else { return }
        let p = NSSavePanel()
        p.nameFieldStringValue = att.filename
        if p.runModal() == .OK, let u = p.url { try? data.write(to: u) }
    }
}

// MARK: - Small shared pieces

/// An icon from OFF42's Apple set when it has one, otherwise the SF Symbol.
struct MailIcon: View {
    let name: String
    var side: CGFloat = 16
    var solid = false

    var body: some View {
        let mapped = SuiteIcon.name(forSymbol: name) ?? name
        if AppleIcon.has(mapped) {
            AppleIconView(mapped, side: side, solid: solid)
        } else {
            Image(systemName: name).font(.system(size: side * 0.78))
        }
    }
}

func senderAvatarColor(for name: String) -> Color {
    let palette: [Color] = [
        Color(red: 0.745, green: 0.094, blue: 0.365),
        Color(red: 0.07, green: 0.478, blue: 0.243),
        Color(red: 0.427, green: 0.247, blue: 0.839),
        Color(red: 0.278, green: 0.333, blue: 0.412),
        Color(red: 0.055, green: 0.486, blue: 0.525),
        Color(red: 0.012, green: 0.412, blue: 0.631)
    ]
    var h = 5381
    for b in name.lowercased().utf8 { h = ((h << 5) &+ h) &+ Int(b) }
    return palette[abs(h) % palette.count]
}

func senderInitials(for name: String) -> String {
    let parts = name.split(whereSeparator: { $0.isWhitespace || $0 == "@" || $0 == "." })
    if parts.count >= 2, let a = parts[0].first, let b = parts[1].first {
        return "\(a)\(b)".uppercased()
    }
    return String(name.prefix(2)).uppercased()
}

/// A person: a filled circle with initials (avatars are the one place for full circles).
struct MailAvatar: View {
    let name: String
    var side: CGFloat = 32

    var body: some View {
        Text(senderInitials(for: name))
            .font(.system(size: side * 0.36, weight: .semibold))
            .foregroundStyle(.white)
            .frame(width: side, height: side)
            .background(senderAvatarColor(for: name), in: Circle())
            .accessibilityHidden(true)
    }
}

/// The address inside "Name <address>".
func mailAddress(_ raw: String) -> String {
    if let lt = raw.firstIndex(of: "<"), let gt = raw.lastIndex(of: ">"), lt < gt {
        return String(raw[raw.index(after: lt)..<gt]).trimmingCharacters(in: .whitespaces)
    }
    return raw.trimmingCharacters(in: .whitespaces)
}

enum MailDates {
    private static let parsers: [DateFormatter] = {
        ["EEE, d MMM yyyy HH:mm:ss Z", "d MMM yyyy HH:mm:ss Z", "EEE, d MMM yyyy HH:mm Z", "EEE, d MMM yyyy HH:mm:ss zzz"].map {
            let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = $0; return f
        } + ["d MMM, HH:mm", "d MMM yyyy, HH:mm"].map {
            let f = DateFormatter(); f.locale = Locale(identifier: "ru_RU"); f.dateFormat = $0; f.defaultDate = Date(); return f
        }
    }()

    static func parse(_ s: String) -> Date? {
        let cleaned = s.replacingOccurrences(of: "\\s*\\([^)]*\\)$", with: "", options: .regularExpression)
        for p in parsers { if let d = p.date(from: cleaned) { return d } }
        return nil
    }

    static func format(_ d: Date, _ template: String) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: Language.current.rawValue)
        f.setLocalizedDateFormatFromTemplate(template)
        return f.string(from: d)
    }

    /// The list: time today, "Yesterday", weekday this week, date otherwise.
    static func short(_ iso: String) -> String {
        guard let d = parse(iso) else {
            if let comma = iso.firstIndex(of: ",") { return String(iso[..<comma]) }
            return String(iso.prefix(12))
        }
        let cal = Calendar.current
        if cal.isDateInToday(d) { return format(d, "jmm") }
        if cal.isDateInYesterday(d) { return L("Yesterday") }
        if let days = cal.dateComponents([.day], from: d, to: Date()).day, days < 6 { return format(d, "EEE") }
        return format(d, "dMMM")
    }

    /// The reading view: "today, 10:42" / "Dec 17, 10:42".
    static func long(_ iso: String) -> String {
        guard let d = parse(iso) else { return iso }
        if Calendar.current.isDateInToday(d) { return L("today, %@", format(d, "jmm")) }
        return format(d, "dMMMjmm")
    }
}

/// Which OFF42 app opens an attachment, by extension.
enum MailApps {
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

    static func appURL(_ name: String) -> URL? {
        let ids = ["DOC42": "com.sfzorin.doc42", "XLS42": "com.sfzorin.xls42", "PPT42": "com.sfzorin.ppt42",
                   "PDF42": "com.sfzorin.pdf42", "IMG42": "com.sfzorin.img42", "CAL42": "com.sfzorin.cal42"]
        if let id = ids[name], let u = NSWorkspace.shared.urlForApplication(withBundleIdentifier: id) { return u }
        let path = "/Applications/\(name).app"
        return FileManager.default.fileExists(atPath: path) ? URL(fileURLWithPath: path) : nil
    }
}

/// The next CAL42 event shared with a person (read-only look at CAL42's local calendar).
enum SharedMeetings {
    private struct Event: Decodable { var title: String; var startDate: Date; var attendees: [String]? }

    static func next(with email: String) -> (title: String, date: Date)? {
        guard !email.isEmpty else { return nil }
        let base = ProcessInfo.processInfo.environment["K42_CAL_DATA_DIR"].map { URL(fileURLWithPath: $0) }
            ?? FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!.appendingPathComponent("CAL42")
        guard let data = try? Data(contentsOf: base.appendingPathComponent("calendar.json")),
              let events = try? JSONDecoder().decode([Event].self, from: data) else { return nil }
        let e = email.lowercased()
        return events.filter { $0.startDate > Date() && ($0.attendees ?? []).contains { $0.lowercased().contains(e) } }
            .min { $0.startDate < $1.startDate }
            .map { ($0.title, $0.startDate) }
    }
}

// MARK: - Root view: mailboxes · list · message

struct MailRootView: View {
    @ObservedObject var state = MailAppState.shared
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    @State private var hoveredMsgId: String? = nil
    @State private var contactSearch: String = ""
    @State private var showAddContactSheet = false
    @State private var newContactName = ""
    @State private var newContactEmail = ""
    @State private var newContactPhone = ""
    @State private var newContactCompany = ""
    /// The contact being edited in the contact sheet (nil: a new contact).
    @State private var editingContactId: String? = nil
    @ObservedObject private var contactSync = OFF42SystemContactsSync.shared

    private let accent = mailAccent

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 190, ideal: 220, max: 260)
        } content: {
            Group {
                if state.showContactsView { contactsListPane } else { messageListPane }
            }
            .navigationSplitViewColumnWidth(min: 280, ideal: 340, max: 420)
        } detail: {
            VStack(spacing: 0) {
                if let err = state.errorText { errorBar(err) }
                Group {
                    if state.showContactsView {
                        contactDetailPane
                    } else if let msg = state.selectedMessage {
                        MailReadingPane(msg: msg).id(msg.id)
                    } else {
                        emptyDetailView
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
            .frame(minWidth: 480)
            .background(Color(NSColor.textBackgroundColor))
            .toolbar {
                // Message actions, search and Compose sit together over the message they act on (sketch marker 5).
                ToolbarItemGroup(placement: .automatic) {
                    Spacer()
                    if let msg = state.selectedMessage, !state.showContactsView {
                        Button { state.move(msg, to: .archive) } label: { MailIcon(name: "archive", side: 18) }
                            .help(L("Archive (⌃⌘A)")).accessibilityLabel(L("Move to Archive"))
                        Button { state.move(msg, to: .trash) } label: { MailIcon(name: "trash", side: 18) }
                            .help(L("Delete (⌘⌫)")).accessibilityLabel(L("Delete"))
                        Button { state.toggleStar(msg) } label: { MailIcon(name: "star", side: 18, solid: msg.isStarred) }
                            .help(msg.isStarred ? L("Remove from Important") : L("Mark as Important"))
                            .accessibilityLabel(msg.isStarred ? L("Remove from Important") : L("Mark as Important"))
                    }
                    MailSearchField(text: $state.searchText, focus: $state.focusSearch, prompt: L("Search mail"))
                        .frame(width: 190)
                    // The one primary button: accent fill, radius 12 (toolbars ignore .borderedProminent).
                    Button { state.compose(.init(replyTo: nil, forward: false)) } label: {
                        HStack(spacing: 5) {
                            MailIcon(name: "rename", side: 14)
                            Text(L("Compose")).font(.system(size: 13, weight: .semibold))
                        }
                        .foregroundStyle(.white)
                        .padding(.horizontal, 12)
                        .frame(height: 28)
                        .background(accent, in: RoundedRectangle(cornerRadius: Stage42.primaryRadius - 3, style: .continuous))
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .help(L("New message (⌘N)"))
                    .accessibilityLabel(L("Compose"))
                }
            }
        }
        .onChange(of: state.searchText) { _, _ in state.syncFromStore() }
        .onChange(of: state.listFilter) { _, _ in state.syncFromStore() }
        .sheet(isPresented: $showAddContactSheet) { addContactSheet }
        .tint(accent)
    }

    // MARK: Sidebar

    private static let folderOrder: [MailboxKind] = [.inbox, .starred, .sent, .drafts, .archive, .outbox, .trash]

    private var sidebar: some View {
        VStack(spacing: 0) {
            List(selection: Binding<MailboxKind?>(
                get: { state.showContactsView ? nil : state.selectedMailbox },
                set: { if let b = $0 { state.showContactsView = false; state.selectedMailbox = b; state.selectedMessageId = nil; state.syncFromStore() } }
            )) {
                ForEach(Self.folderOrder.filter { $0 != .outbox || !MailStore.shared.messages(in: .outbox).isEmpty }, id: \.self) { box in
                    HStack(spacing: 8) {
                        MailIcon(name: box.symbol, side: 16)
                            .foregroundStyle(accent)
                            .frame(width: 18)
                        Text(box.title)
                        Spacer()
                        let unread = MailStore.shared.unreadCount(in: box)
                        if unread > 0 {
                            Text(verbatim: "\(unread)").font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                        }
                    }
                    .tag(box)
                }

                if !state.accounts.isEmpty {
                    Section(L("Mailboxes")) {
                        ForEach(state.accounts, id: \.id) { acc in
                            Button {
                                state.selectedAccountId = (state.selectedAccountId == acc.id) ? nil : acc.id
                                state.syncFromStore()
                            } label: {
                                HStack(spacing: 8) {
                                    Circle().fill(senderAvatarColor(for: acc.email)).frame(width: 8, height: 8).frame(width: 18)
                                    Text(acc.displayName.isEmpty ? acc.email : acc.displayName)
                                        .fontWeight(state.selectedAccountId == acc.id ? .semibold : .regular)
                                        .lineLimit(1)
                                    Spacer()
                                    let unread = MailStore.shared.messages.filter { $0.accountId == acc.id && $0.mailbox == .inbox && !$0.isRead }.count
                                    if unread > 0 {
                                        Text(verbatim: "\(unread)").font(.system(size: 12).monospacedDigit()).foregroundStyle(.secondary)
                                    }
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .help(state.selectedAccountId == acc.id ? L("Show all mailboxes") : L("Show only %@", acc.email))
                            .contextMenu {
                                Button(L("Mailbox Settings…")) { MailSettingsWindow.show() }
                            }
                        }
                    }
                }
            }
            .listStyle(.sidebar)

            Button { if !state.isSyncing { state.syncAll() } } label: {
                HStack(spacing: 8) {
                    if state.isSyncing {
                        ProgressView().controlSize(.mini)
                    } else {
                        Circle().fill(state.errorText != nil ? Color.orange : (state.lastSync == nil ? Color.secondary.opacity(0.5) : Color(red: 0.19, green: 0.82, blue: 0.35)))
                            .frame(width: 8, height: 8)
                    }
                    Text(syncLine).lineLimit(1)
                    Spacer(minLength: 0)
                }
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(state.accounts.isEmpty ? L("Connect a mailbox in Settings (⌘,)") : L("Get new mail (⇧⌘N)"))

            Divider()
            OFF42AccountSidebarFooter()
        }
    }

    private var syncLine: String {
        if state.isSyncing { return L("Checking for mail…") }
        if !state.statusText.isEmpty { return state.statusText }
        if state.accounts.isEmpty { return L("Offline · connect a mailbox") }
        guard let t = state.lastSync else { return L("Not updated yet") }
        if Date().timeIntervalSince(t) < 60 { return L("Updated just now") }
        return L("Updated at %@", MailDates.format(t, "jmm"))
    }

    // MARK: Message list

    private var listSubtitle: String {
        let unread = state.visibleMessages.filter { !$0.isRead }.count
        let count = state.visibleMessages.count
        return unread > 0 ? L("%d unread", unread) : (count == 1 ? L("1 message") : L("%d messages", count))
    }

    private var messageListPane: some View {
        VStack(spacing: 0) {
            MailListHeader(title: state.selectedMailbox.title, subtitle: listSubtitle, filter: $state.listFilter)
            Divider()

            if state.visibleMessages.isEmpty {
                VStack(spacing: 10) {
                    MailIcon(name: state.selectedMailbox.symbol, side: 28).foregroundStyle(.tertiary)
                    Text(state.searchText.isEmpty ? L("No messages") : L("Nothing found"))
                        .font(.system(size: 13.5, weight: .medium))
                        .foregroundStyle(.secondary)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(selection: $state.selectedMessageId) {
                    ForEach(state.visibleMessages, id: \.id) { msg in
                        messageRow(msg)
                            .tag(msg.id)
                            .contextMenu {
                                Button(L("Reply")) { state.compose(.init(replyTo: msg, forward: false)) }
                                Button(L("Reply All")) { state.compose(.init(replyTo: msg, forward: false, replyAll: true)) }
                                Button(L("Forward")) { state.compose(.init(replyTo: msg, forward: true)) }
                                Divider()
                                Button(msg.isRead ? L("Mark as Unread") : L("Mark as Read")) { state.markRead(msg, read: !msg.isRead) }
                                Button(msg.isStarred ? L("Remove from Important") : L("Mark as Important")) { state.toggleStar(msg) }
                                Divider()
                                Button(L("Move to Archive")) { state.move(msg, to: .archive) }
                                Button(L("Delete"), role: .destructive) { state.move(msg, to: .trash) }
                            }
                    }
                }
                .listStyle(.inset)
                .onChange(of: state.selectedMessageId) { _, newId in
                    state.quickReplyText = ""
                    if let id = newId, let m = state.messages.first(where: { $0.id == id }) {
                        state.markRead(m, read: true)
                    }
                }
            }
        }
    }

    @ViewBuilder
    private func messageRow(_ msg: MailMessage) -> some View {
        HStack(alignment: .top, spacing: 10) {
            MailAvatar(name: msg.senderDisplayName, side: 32)
                .overlay(alignment: .topLeading) {
                    if !msg.isRead {
                        Circle().fill(accent).frame(width: 8, height: 8)
                            .overlay(Circle().strokeBorder(Color(NSColor.textBackgroundColor), lineWidth: 1.5))
                            .offset(x: -3, y: -2)
                            .accessibilityLabel(L("Unread"))
                    }
                }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 5) {
                    Text(msg.senderDisplayName)
                        .font(.system(size: 13, weight: msg.isRead ? .regular : .bold))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    if hoveredMsgId == msg.id {
                        HStack(spacing: 8) {
                            Button { state.move(msg, to: .archive) } label: { MailIcon(name: "archive", side: 14) }
                                .buttonStyle(.plain).help(L("Move to Archive")).accessibilityLabel(L("Move to Archive"))
                            Button { state.move(msg, to: .trash) } label: { MailIcon(name: "trash", side: 14) }
                                .buttonStyle(.plain).help(L("Delete")).accessibilityLabel(L("Delete"))
                        }
                        .foregroundStyle(.secondary)
                    } else {
                        HStack(spacing: 4) {
                            if !msg.attachments.isEmpty { MailIcon(name: "attach", side: 12).foregroundStyle(.secondary) }
                            if msg.isStarred { MailIcon(name: "star", side: 12, solid: true).foregroundStyle(.orange) }
                            Text(MailDates.short(msg.dateISO))
                                .font(.system(size: 12))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                }
                Text(msg.subject)
                    .font(.system(size: 13, weight: msg.isRead ? .regular : .semibold))
                    .lineLimit(1)
                Text(msg.snippet)
                    .font(.system(size: 12.5))
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 6)
        .onHover { inside in hoveredMsgId = inside ? msg.id : nil }
    }

    private func errorBar(_ text: String) -> some View {
        HStack(spacing: 10) {
            MailIcon(name: "warn", side: 15).foregroundStyle(.orange)
            Text(text).font(.system(size: 12.5)).lineLimit(2)
            Spacer()
            Button(L("Try Again")) { state.errorText = nil; state.syncAll() }
            Button { state.errorText = nil } label: { MailIcon(name: "xmark", side: 12) }
                .buttonStyle(.borderless).accessibilityLabel(L("Dismiss"))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 8)
        .background(Color.orange.opacity(0.10))
    }

    // MARK: Empty state: three labelled actions

    private var emptyDetailView: some View {
        VStack(spacing: 18) {
            Text(state.accounts.isEmpty ? L("Connect your mail") : L("No message selected"))
                .font(.system(size: 17, weight: .semibold))
            HStack(spacing: 12) {
                emptyAction(L("New Message"), icon: "rename") { state.compose(.init(replyTo: nil, forward: false)) }
                emptyAction(L("Connect Mailbox"), icon: "envelope") { MailSettingsWindow.show(addAccount: true) }
                emptyAction(L("Open .eml File"), icon: "open") { MailWindowController.openEMLPanel() }
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    private func emptyAction(_ title: String, icon: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 8) {
                MailIcon(name: icon, side: 22).foregroundStyle(accent)
                Text(title).font(.system(size: 12.5, weight: .medium))
            }
            .frame(width: 130, height: 84)
            .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
    }

    // MARK: Contacts (View › Contacts; shared with COM42 and CAL42)

    private var contactsListPane: some View {
        let items = contactStore.search(contactSearch)
        return VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text(L("Contacts")).font(.system(size: 13.5, weight: .semibold))
                Spacer()
                Button {
                    newContactName = ""; newContactEmail = ""; newContactPhone = ""; newContactCompany = ""
                    editingContactId = nil
                    showAddContactSheet = true
                } label: { MailIcon(name: "plus", side: 15) }
                .buttonStyle(.borderless)
                .help(L("Add Contact"))
                .accessibilityLabel(L("Add Contact"))
                Menu {
                    Button(L("Import from Mac Contacts")) { contactStore.importFromMacOSContacts() }
                    Button(OFF42ContactFiles.importTitle) { OFF42ContactFiles.runImportPanel() }
                    Divider()
                    Button(OFF42ContactFiles.exportTitle) { OFF42ContactFiles.runExportPanel(contacts: contactStore.contacts) }
                        .disabled(contactStore.contacts.isEmpty)
                } label: { MailIcon(name: "download", side: 15) }
                    .menuStyle(.borderlessButton)
                    .menuIndicator(.hidden)
                    .fixedSize()
                    .help(L("Import and export contacts"))
                    .accessibilityLabel(L("Import and export contacts"))
            }
            .padding(.horizontal, 14)
            .frame(height: 52)
            TextField(L("Search contacts"), text: $contactSearch)
                .textFieldStyle(.roundedBorder)
                .padding(.horizontal, 12)
                .padding(.bottom, 8)
            Divider()

            if items.isEmpty {
                VStack(spacing: 10) {
                    Text(L("No contacts yet")).font(.system(size: 13, weight: .medium)).foregroundStyle(.secondary)
                    Text(L("Contacts are shared with COM42 and CAL42.")).font(.caption).foregroundStyle(.tertiary)
                    HStack(spacing: 8) {
                        Button(L("Add Contact")) { editingContactId = nil; showAddContactSheet = true }
                        Button(L("Import from Mac Contacts")) { contactStore.importFromMacOSContacts() }
                        Button(OFF42ContactFiles.importTitle) { OFF42ContactFiles.runImportPanel() }
                    }
                    .controlSize(.small)
                }
                .padding(20)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(selection: $state.selectedContactId) {
                    ForEach(items) { c in
                        HStack(spacing: 9) {
                            MailAvatar(name: c.name.isEmpty ? c.email : c.name, side: 30)
                            VStack(alignment: .leading, spacing: 2) {
                                Text(c.name.isEmpty ? c.email : c.name).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                                Text(!c.email.isEmpty ? c.email : c.phone).font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1)
                            }
                            Spacer()
                            if c.isRegisteredInCOM42 {
                                Text(verbatim: "COM42").font(.system(size: 10, weight: .semibold)).foregroundStyle(.indigo)
                                    .padding(.horizontal, 5).padding(.vertical, 1)
                                    .background(Color.indigo.opacity(0.12), in: RoundedRectangle(cornerRadius: Stage42.tagRadius))
                            }
                        }
                        .padding(.vertical, 3)
                        .tag(c.id)
                        .onDrag { OFF42ContactFiles.itemProvider(for: c) }
                    }
                }
                .listStyle(.inset)
            }
        }
        .onDrop(of: [.fileURL, .vCard], isTargeted: nil) { OFF42ContactFiles.handleDrop($0) }
    }

    @ViewBuilder
    private var contactDetailPane: some View {
        if let cid = state.selectedContactId, let c = contactStore.contacts.first(where: { $0.id == cid }) {
            let related = state.messages.filter {
                !c.email.isEmpty && ($0.from.localizedCaseInsensitiveContains(c.email) || $0.to.localizedCaseInsensitiveContains(c.email))
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    HStack(spacing: 14) {
                        MailAvatar(name: c.name.isEmpty ? c.email : c.name, side: 54)
                        VStack(alignment: .leading, spacing: 4) {
                            Text(c.name.isEmpty ? c.email : c.name).font(.system(size: 20, weight: .bold))
                            if !c.company.isEmpty { Text(c.company).font(.system(size: 13)).foregroundStyle(.secondary) }
                        }
                        Spacer()
                    }
                    PersonActions(name: c.name.isEmpty ? c.email : c.name, email: c.email, callSlug: c.directCallSlug)
                        .frame(maxWidth: 360)
                    Divider()
                    VStack(alignment: .leading, spacing: 10) {
                        ForEach(c.allEmails, id: \.self) { labelled(L("Email"), $0) }
                        ForEach(c.allPhones, id: \.self) { labelled(L("Phone"), $0) }
                        if let n = c.note, !n.isEmpty { labelled(L("Note"), n) }
                        labelled(L("Source"), c.source == "macos" ? L("Mac Contacts") : L("OFF42 contacts"))
                    }
                    if !related.isEmpty {
                        Divider()
                        Text(L("Messages (%d)", related.count)).font(.headline)
                        ForEach(related.prefix(8), id: \.id) { m in
                            Button {
                                state.showContactsView = false
                                state.selectedMailbox = m.mailbox
                                state.selectedMessageId = m.id
                            } label: {
                                HStack {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(m.subject).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                                        Text(m.snippet).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                                    }
                                    Spacer()
                                    Text(MailDates.short(m.dateISO)).font(.caption).foregroundStyle(.tertiary)
                                }
                                .padding(9)
                                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    HStack {
                        Button(L("Edit Contact…")) {
                            editingContactId = c.id
                            newContactName = c.name; newContactEmail = c.allEmails.joined(separator: ", ")
                            newContactPhone = c.allPhones.joined(separator: ", "); newContactCompany = c.company
                            showAddContactSheet = true
                        }
                        if c.systemID == nil {
                            Button(OFF42ContactFiles.addToContactsTitle) { OFF42SystemContactsSync.shared.addToSystem(c) }
                                .help(L("Add this person to Contacts on this Mac"))
                        }
                        Spacer()
                        Button(L("Delete Contact"), role: .destructive) {
                            contactStore.delete(c.id)
                            state.selectedContactId = contactStore.contacts.first?.id
                        }
                    }
                }
                .padding(28)
            }
        } else {
            VStack(spacing: 12) {
                Text(L("Contacts")).font(.system(size: 16, weight: .semibold))
                Text(L("One address book for EML42, COM42 and CAL42.")).font(.system(size: 13)).foregroundStyle(.secondary)
                Button(L("Add Contact")) { editingContactId = nil; showAddContactSheet = true }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private func labelled(_ label: String, _ value: String) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text(label).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
            Text(value).textSelection(.enabled)
        }
    }

    private var addContactSheet: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(editingContactId == nil ? L("New Contact") : L("Edit Contact")).font(.title3.bold())
            Text(L("The contact appears in EML42, COM42 and CAL42.")).font(.caption).foregroundStyle(.secondary)
            labelledField(L("Name"), $newContactName)
            labelledField(L("Email"), $newContactEmail)
            labelledField(L("Phone"), $newContactPhone)
            labelledField(L("Company"), $newContactCompany)
            HStack {
                Spacer()
                Button(L("Cancel")) { editingContactId = nil; showAddContactSheet = false }.keyboardShortcut(.cancelAction)
                Button(L("Save")) {
                    let list: (String) -> [String] = { $0.split(separator: ",").map { $0.trimmingCharacters(in: .whitespacesAndNewlines) } }
                    var c = contactStore.contacts.first { $0.id == editingContactId } ?? OFF42Contact(
                        id: UUID().uuidString, name: "", email: "", phone: "", company: "", com42Slug: "", favorite: false, source: "local")
                    c.name = newContactName.trimmingCharacters(in: .whitespacesAndNewlines)
                    c.allEmails = list(newContactEmail)
                    c.allPhones = list(newContactPhone)
                    c.company = newContactCompany.trimmingCharacters(in: .whitespacesAndNewlines)
                    // With Mac Contacts sync on, the edit also goes to the card this contact came from.
                    OFF42SystemContactsSync.shared.saveUserEdit(c)
                    state.selectedContactId = c.id
                    editingContactId = nil
                    showAddContactSheet = false
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(newContactName.trimmingCharacters(in: .whitespaces).isEmpty && newContactEmail.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            .padding(.top, 4)
        }
        .padding(22)
        .frame(width: 400)
    }

    private func labelledField(_ label: String, _ text: Binding<String>) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
            TextField(label, text: text).textFieldStyle(.roundedBorder).labelsHidden()
        }
    }
}

// MARK: - Quick reply under the message (Return or ⇧⌘D sends; ⌘R opens the full reply)

private struct QuickReplyField: View {
    let message: MailMessage
    @ObservedObject var state = MailAppState.shared
    @FocusState private var focused: Bool

    private var firstName: String {
        String(message.senderDisplayName.split(separator: " ").first ?? Substring(message.senderDisplayName))
    }

    var body: some View {
        // Text links when there is room; icons in a narrow window, so the field keeps its width.
        ViewThatFits(in: .horizontal) {
            row(compact: false)
            row(compact: true)
        }
        .padding(.leading, 16)
        .padding(6)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).strokeBorder(Color.primary.opacity(0.1)))
        .shadow(color: .black.opacity(0.10), radius: 12, y: 6)
    }

    private func row(compact: Bool) -> some View {
        let empty = state.quickReplyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return HStack(spacing: 8) {
            TextField(L("Reply to %@…", firstName), text: $state.quickReplyText, axis: .vertical)
                .textFieldStyle(.plain)
                .font(.system(size: 13.5))
                .lineLimit(1...6)
                .focused($focused)
                .onSubmit { state.sendQuickReply(to: message, body: state.quickReplyText) }
                .accessibilityLabel(L("Quick reply"))
                .frame(minWidth: 150, idealWidth: 240, maxWidth: .infinity)
            if !compact {
                HStack(spacing: 8) {
                    Button(L("Reply All")) { replyAll() }
                        .buttonStyle(.plain).font(.system(size: 12)).foregroundStyle(.secondary).fixedSize()
                    Text(verbatim: "·").font(.system(size: 12)).foregroundStyle(.tertiary)
                    Button(L("Forward")) { forward() }
                        .buttonStyle(.plain).font(.system(size: 12)).foregroundStyle(.secondary).fixedSize()
                }
                .padding(.trailing, 4)
            } else {
                HStack(spacing: 2) {
                    Button { replyAll() } label: { MailIcon(name: "replyAll", side: 16).frame(width: 28, height: 30) }
                        .buttonStyle(.borderless).help(L("Reply All")).accessibilityLabel(L("Reply All"))
                    Button { forward() } label: { MailIcon(name: "forward", side: 16).frame(width: 28, height: 30) }
                        .buttonStyle(.borderless).help(L("Forward")).accessibilityLabel(L("Forward"))
                }
                .foregroundStyle(.secondary)
            }
            Button {
                let draft = state.quickReplyText; state.quickReplyText = ""
                state.compose(.init(replyTo: message, forward: false, initialBody: draft))
            } label: { MailIcon(name: "expand", side: 16).frame(width: 30, height: 30) }
            .buttonStyle(.borderless)
            .help(L("Open full reply (⌘R)"))
            .accessibilityLabel(L("Open full reply"))
            Button { state.sendQuickReply(to: message, body: state.quickReplyText) } label: {
                MailIcon(name: "up", side: 16)
                    .foregroundStyle(.white)
                    .frame(width: 36, height: 36)
                    .background(mailAccent.opacity(empty ? 0.45 : 1), in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .disabled(empty)
            .keyboardShortcut("d", modifiers: [.command, .shift])
            .help(L("Send (⇧⌘D)"))
            .accessibilityLabel(L("Send"))
        }
    }

    private func replyAll() {
        let draft = state.quickReplyText; state.quickReplyText = ""
        state.compose(.init(replyTo: message, forward: false, replyAll: true, initialBody: draft))
    }

    private func forward() {
        let draft = state.quickReplyText; state.quickReplyText = ""
        state.compose(.init(replyTo: message, forward: true, initialBody: draft))
    }
}

// MARK: - Person card: call in COM42, write, meeting in CAL42

struct PersonActions: View {
    let name: String
    let email: String
    let callSlug: String

    var body: some View {
        HStack(spacing: 6) {
            Button { call() } label: {
                Text(L("Call")).fixedSize().frame(maxWidth: .infinity)
            }
            .buttonStyle(.borderedProminent)
            .tint(.indigo)
            .help(L("Call in COM42"))
            Button { MailAppState.shared.compose(.init(replyTo: nil, forward: false, initialTo: email)) } label: {
                Text(L("Write")).fixedSize().frame(maxWidth: .infinity)
            }
            .disabled(email.isEmpty)
            Button { meeting() } label: {
                Text(L("Meeting")).fixedSize().frame(maxWidth: .infinity)
            }
            .help(L("Schedule in CAL42"))
        }
        .controlSize(.large)
    }

    private func call() {
        let slug = callSlug.isEmpty ? "call-\(String(name.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }.prefix(20)))" : callSlug
        if let u = URL(string: "com42://join/\(slug)") { NSWorkspace.shared.open(u) }
    }

    private func meeting() {
        var c = URLComponents()
        c.scheme = "cal42"; c.host = "new"
        c.queryItems = [URLQueryItem(name: "title", value: L("Meeting with %@", name)),
                        URLQueryItem(name: "attendee", value: email.isEmpty ? name : "\(name) <\(email)>")]
        if let u = c.url, NSWorkspace.shared.urlForApplication(toOpen: u) != nil {
            NSWorkspace.shared.open(u)
        } else if let app = MailApps.appURL("CAL42") {
            NSWorkspace.shared.openApplication(at: app, configuration: NSWorkspace.OpenConfiguration())
        } else {
            MailAppState.shared.errorText = L("CAL42 is not installed.")
        }
    }
}

private struct SenderCard: View {
    let message: MailMessage
    @ObservedObject private var contacts = OFF42ContactStore.shared

    var body: some View {
        let email = mailAddress(message.from)
        let contact = contacts.contacts.first { !$0.email.isEmpty && $0.email.lowercased() == email.lowercased() }
        let others = MailAppState.shared.messages.filter { $0.id != message.id && $0.from.localizedCaseInsensitiveContains(email) }.count
        let meeting = SharedMeetings.next(with: email)
        VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                MailAvatar(name: message.senderDisplayName, side: 40)
                VStack(alignment: .leading, spacing: 1) {
                    Text(message.senderDisplayName).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                    Text(contact?.isRegisteredInCOM42 == true ? email + " · " + L("in COM42") : email)
                        .font(.system(size: 12)).foregroundStyle(.secondary).lineLimit(1).textSelection(.enabled)
                }
            }
            PersonActions(name: message.senderDisplayName, email: email, callSlug: contact?.directCallSlug ?? "")
            let parts = [others > 0 ? L("%d more messages", others) : nil,
                         meeting.map { L("meeting %@", MailDates.format($0.date, "EEEjmm")) }].compactMap { $0 }
            if !parts.isEmpty {
                Text(parts.joined(separator: " · ")).font(.system(size: 12)).foregroundStyle(.secondary)
            }
            if contact == nil {
                Button(L("Add to Contacts")) {
                    contacts.upsert(OFF42Contact(id: UUID().uuidString, name: message.senderDisplayName, email: email, phone: "",
                                                 company: "", com42Slug: "", favorite: false, source: "local"))
                }
                .buttonStyle(.link)
                .font(.system(size: 12))
            }
        }
        .padding(14)
        .frame(minWidth: 280, alignment: .leading)
    }
}

// MARK: - Settings: mailboxes (connecting accounts lives here, not in the sidebar)

struct MailSettingsView: View {
    @ObservedObject var state = MailAppState.shared
    @State var showAdd: Bool

    var body: some View {
        Form {
            Section {
                if state.accounts.isEmpty {
                    Text(L("No mailboxes yet. Mail you open from .eml files is kept on this Mac.")).foregroundStyle(.secondary)
                }
                ForEach(state.accounts, id: \.id) { acc in
                    HStack {
                        Circle().fill(senderAvatarColor(for: acc.email)).frame(width: 8, height: 8)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(acc.email)
                            Text(verbatim: "\(acc.provider) · \(acc.imapHost)").font(.system(size: 11.5)).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button(L("Remove…")) { confirmRemove(acc) }
                    }
                }
                HStack {
                    Button(L("Add Mailbox…")) { showAdd = true }
                    Spacer()
                    if !state.accounts.isEmpty { Button(L("Get New Mail")) { state.syncAll() } }
                }
            } header: { Text(L("Mailboxes")) } footer: {
                Text(L("Passwords are kept in the macOS keychain.")).font(.system(size: 11.5)).foregroundStyle(.secondary)
            }
            OFF42ContactsSyncSection()
        }
        .formStyle(.grouped)
        .frame(width: 500)
        .frame(minHeight: 300)
        .sheet(isPresented: $showAdd) { AddAccountSheet() }
    }

    private func confirmRemove(_ acc: MailAccount) {
        let alert = NSAlert()
        alert.messageText = L("Remove %@?", acc.email)
        alert.informativeText = L("Messages already downloaded stay on this Mac.")
        alert.addButton(withTitle: L("Remove"))
        alert.addButton(withTitle: L("Cancel"))
        if alert.runModal() == .alertFirstButtonReturn { state.removeAccount(acc) }
    }
}

enum MailSettingsWindow {
    private static var window: NSWindow?

    static func show(addAccount: Bool = false) {
        window?.close()
        let w = NSWindow(contentViewController: NSHostingController(rootView: MailSettingsView(showAdd: addAccount)))
        w.title = L("EML42 Settings")
        w.styleMask = [.titled, .closable]
        w.isReleasedWhenClosed = false
        w.center()
        window = w
        w.makeKeyAndOrderFront(nil)
    }
}

// MARK: - Connect a mailbox

private struct AddAccountSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var email = ""
    @State private var password = ""
    @State private var showAdvanced = false
    @State private var imapHost = ""
    @State private var smtpHost = ""
    @State private var testStatus = ""
    @State private var testOK = false
    @State private var isTesting = false

    private let quickProviders: [(name: String, domain: String)] = [
        ("Gmail", "gmail.com"), ("iCloud", "icloud.com"), ("Outlook", "outlook.com"),
        ("Yahoo", "yahoo.com"), ("Fastmail", "fastmail.com"), ("Zoho", "zoho.com")
    ]

    private var detected: (provider: String, imapHost: String, imapPort: UInt16, smtpHost: String, smtpPort: UInt16, helpURL: String?) {
        MailAccount.autoDetect(email: email)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L("Add Mailbox")).font(.title3.bold())
            Text(L("Enter your address; the IMAP and SMTP servers are found automatically. The password is kept in the macOS keychain."))
                .font(.caption).foregroundStyle(.secondary)

            Picker(L("Provider"), selection: Binding(get: { "" }, set: { domain in
                let user = email.split(separator: "@").first.map(String.init) ?? ""
                email = (user.isEmpty ? "name" : user) + "@\(domain)"
            })) {
                Text(L("Provider…")).tag("")
                ForEach(quickProviders, id: \.name) { Text($0.name).tag($0.domain) }
            }
            .fixedSize()

            VStack(alignment: .leading, spacing: 3) {
                Text(L("Email")).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
                TextField("name@example.com", text: $email)
                    .textFieldStyle(.roundedBorder)
                    .onChange(of: email) { _, val in
                        let d = MailAccount.autoDetect(email: val)
                        imapHost = d.imapHost
                        smtpHost = d.smtpHost
                    }
            }
            if email.contains("@") {
                HStack(spacing: 8) {
                    Text(verbatim: "\(detected.provider) · \(imapHost.isEmpty ? detected.imapHost : imapHost)")
                        .font(.caption).foregroundStyle(.secondary)
                    Spacer()
                    if let help = detected.helpURL, let u = URL(string: help) {
                        Button(L("Create an app password")) { NSWorkspace.shared.open(u) }
                            .buttonStyle(.link).font(.caption)
                    }
                }
            }
            VStack(alignment: .leading, spacing: 3) {
                Text(L("Password or app password")).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
                SecureField(L("Password or app password"), text: $password).textFieldStyle(.roundedBorder).labelsHidden()
            }

            DisclosureGroup(L("Servers"), isExpanded: $showAdvanced) {
                VStack(alignment: .leading, spacing: 6) {
                    Text(L("IMAP server")).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
                    TextField(L("IMAP server"), text: $imapHost).textFieldStyle(.roundedBorder).labelsHidden()
                    Text(L("SMTP server")).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
                    TextField(L("SMTP server"), text: $smtpHost).textFieldStyle(.roundedBorder).labelsHidden()
                }
                .padding(.top, 6)
            }
            .font(.caption)

            if !testStatus.isEmpty {
                Text(testStatus).font(.caption).foregroundStyle(testOK ? .green : .orange)
            }

            HStack {
                Button(isTesting ? L("Checking…") : L("Test Connection")) { testConnection() }
                    .disabled(email.isEmpty || password.isEmpty || isTesting)
                Spacer()
                Button(L("Cancel")) { dismiss() }.keyboardShortcut(.cancelAction)
                Button(L("Add")) {
                    let e = email.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !e.isEmpty else { return }
                    let d = MailAccount.autoDetect(email: e)
                    let acc = MailAccount(
                        id: "acc-\(e.lowercased())", displayName: e, email: e, provider: d.provider,
                        imapHost: imapHost.isEmpty ? d.imapHost : imapHost, imapPort: d.imapPort,
                        smtpHost: smtpHost.isEmpty ? d.smtpHost : smtpHost, smtpPort: d.smtpPort, username: e
                    )
                    MailStore.shared.accounts.removeAll { $0.id == acc.id }
                    MailStore.shared.accounts.append(acc)
                    MailStore.shared.save()
                    if !password.isEmpty { MailKeychain.savePassword(password, accountId: acc.id) }
                    MailAppState.shared.syncFromStore()
                    MailAppState.shared.syncAll()
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .keyboardShortcut(.defaultAction)
                .disabled(email.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 460)
    }

    private func testConnection() {
        isTesting = true
        testOK = false
        testStatus = L("Connecting…")
        let e = email.trimmingCharacters(in: .whitespacesAndNewlines)
        let d = MailAccount.autoDetect(email: e)
        let acc = MailAccount(
            id: "test", displayName: e, email: e, provider: d.provider,
            imapHost: imapHost.isEmpty ? d.imapHost : imapHost, imapPort: d.imapPort,
            smtpHost: smtpHost.isEmpty ? d.smtpHost : smtpHost, smtpPort: d.smtpPort, username: e
        )
        let pwd = password
        Task {
            do {
                _ = try await IMAPSync.syncInbox(account: acc, password: pwd, limit: 1)
                await MainActor.run { isTesting = false; testOK = true; testStatus = L("Connected. You can add the mailbox.") }
            } catch {
                await MainActor.run { isTesting = false; testStatus = error.localizedDescription }
            }
        }
    }
}

// MARK: - Full compose window (new message, full reply ⌘R, forward, drafts)

enum ComposeWindows {
    private static var open: [NSWindow] = []

    static func open(_ ctx: MailAppState.ComposeContext) {
        var window: NSWindow?
        let view = ComposeView(ctx: ctx) { window?.close() }
        let w = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 680, height: 560),
                         styleMask: [.titled, .closable, .miniaturizable, .resizable], backing: .buffered, defer: false)
        let host = NSHostingController(rootView: view)
        host.sizingOptions = [.minSize] // open at 680 × 560, not shrunk to the minimum
        w.contentViewController = host
        w.setContentSize(NSSize(width: 680, height: 560))
        w.title = ctx.editingDraft != nil ? L("Draft") : (ctx.replyTo == nil ? L("New Message") : (ctx.forward ? L("Forward") : L("Reply")))
        w.isReleasedWhenClosed = false
        w.minSize = NSSize(width: 520, height: 420)
        if let main = NSApp.mainWindow {
            w.setFrameTopLeftPoint(NSPoint(x: main.frame.midX - 340, y: main.frame.maxY - 60))
        } else {
            w.center()
        }
        window = w
        open.append(w)
        NotificationCenter.default.addObserver(forName: NSWindow.willCloseNotification, object: w, queue: .main) { _ in
            open.removeAll { $0 === w }
        }
        w.makeKeyAndOrderFront(nil)
    }
}

private struct ComposeView: View {
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    let ctx: MailAppState.ComposeContext
    let close: () -> Void

    @State private var selectedAccountId: String = ""
    @State private var to = ""
    @State private var cc = ""
    @State private var subject = ""
    @State private var bodyText = ""
    @State private var attachments: [MailAttachment] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            VStack(spacing: 0) {
                if MailStore.shared.accounts.count > 1 {
                    headerRow(L("From")) {
                        Picker(L("From"), selection: $selectedAccountId) {
                            ForEach(MailStore.shared.accounts, id: \.id) { Text($0.email).tag($0.id) }
                        }
                        .labelsHidden()
                        .fixedSize()
                        Spacer()
                    }
                }
                headerRow(L("To")) {
                    TextField("", text: $to).textFieldStyle(.plain)
                    Menu {
                        ForEach(contactStore.contacts) { c in
                            Button(c.email.isEmpty ? c.name : "\(c.name) <\(c.email)>") {
                                let addr = c.email.isEmpty ? c.name : c.email
                                to = to.trimmingCharacters(in: .whitespaces).isEmpty ? addr : "\(to), \(addr)"
                            }
                        }
                        if !contactStore.contacts.isEmpty { Divider() }
                        Button(L("Import from Mac Contacts")) { contactStore.importFromMacOSContacts() }
                    } label: { MailIcon(name: "person", side: 15) }
                    .menuStyle(.borderlessButton)
                    .fixedSize()
                    .help(L("Add from Contacts"))
                }
                headerRow(L("Cc")) { TextField("", text: $cc).textFieldStyle(.plain) }
                headerRow(L("Subject")) { TextField("", text: $subject).textFieldStyle(.plain).font(.system(size: 13, weight: .semibold)) }
            }

            TextEditor(text: $bodyText)
                .font(.system(size: 14))
                .scrollContentBackground(.hidden)
                .padding(.horizontal, 14)
                .padding(.vertical, 10)

            if !attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(Array(attachments.enumerated()), id: \.offset) { idx, att in
                            HStack(spacing: 6) {
                                Text(MailApps.app(for: att.filename).code).font(.system(size: 9, weight: .bold)).foregroundStyle(.white)
                                    .padding(.horizontal, 4).padding(.vertical, 2)
                                    .background(MailApps.app(for: att.filename).color, in: RoundedRectangle(cornerRadius: 4))
                                Text(verbatim: "\(att.filename) · \(ByteCountFormatter.string(fromByteCount: Int64(att.sizeBytes), countStyle: .file))")
                                    .font(.caption).lineLimit(1)
                                Button { attachments.remove(at: idx) } label: { MailIcon(name: "xmark", side: 11) }
                                    .buttonStyle(.plain)
                                    .accessibilityLabel(L("Remove %@", att.filename))
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 5)
                            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
                        }
                    }
                    .padding(.horizontal, 16)
                }
                .padding(.bottom, 6)
            }

            Divider()
            HStack(spacing: 8) {
                Button { pickAttachments() } label: {
                    HStack(spacing: 4) { MailIcon(name: "attach", side: 14); Text(L("Attach")) }
                }
                .fixedSize()
                Button {
                    let code = String(UUID().uuidString.prefix(6)).lowercased()
                    bodyText += "\n" + L("Join the COM42 call: %@", "https://com.off42.cc/join/mail-\(code)") + "\n"
                } label: { Text(L("Add COM42 Call")) }
                .fixedSize()
                Spacer()
                Button(L("Save Draft")) { saveAndClose(mailbox: .drafts) }
                    .keyboardShortcut("s", modifiers: .command)
                    .fixedSize()
                Button(L("Send")) { saveAndClose(mailbox: .outbox) }
                    .buttonStyle(.borderedProminent)
                    .tint(mailAccent)
                    .keyboardShortcut("d", modifiers: [.command, .shift])
                    .help(L("Send (⇧⌘D)"))
                    .fixedSize()
            }
            .padding(12)
        }
        .frame(minWidth: 520, idealWidth: 680, minHeight: 420, idealHeight: 560)
        .onAppear(perform: fill)
    }

    private func headerRow<C: View>(_ label: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                Text(label).font(.system(size: 13)).foregroundStyle(.secondary).frame(width: 62, alignment: .trailing)
                content()
            }
            .padding(.horizontal, 12)
            .frame(height: 34)
            Divider().padding(.leading, 12)
        }
    }

    private func fill() {
        selectedAccountId = MailStore.shared.accounts.first?.id ?? "local"
        if !ctx.initialTo.isEmpty { to = ctx.initialTo }
        if let draft = ctx.editingDraft {
            selectedAccountId = draft.accountId
            to = draft.to; cc = draft.cc; subject = draft.subject; bodyText = draft.textBody; attachments = draft.attachments
        } else if let orig = ctx.replyTo {
            if ctx.forward {
                subject = "Fwd: \(orig.subject)"
                bodyText = ctx.initialBody + "\n\n" + L("--- Forwarded message ---") + "\n" + L("From: %@", orig.from) + "\n\n\(orig.textBody)"
                attachments = orig.attachments
            } else {
                to = orig.from
                if ctx.replyAll {
                    let mine = Set(MailStore.shared.accounts.map { $0.email.lowercased() })
                    cc = [orig.to, orig.cc].joined(separator: ",").split(separator: ",")
                        .map { $0.trimmingCharacters(in: .whitespaces) }
                        .filter { !$0.isEmpty && !mine.contains(mailAddress($0).lowercased()) }
                        .joined(separator: ", ")
                }
                subject = orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)"
                bodyText = ctx.initialBody + "\n\n> " + orig.textBody.replacingOccurrences(of: "\n", with: "\n> ")
            }
        }
    }

    private func pickAttachments() {
        let p = NSOpenPanel()
        p.title = L("Attach Files")
        p.canChooseFiles = true
        p.allowsMultipleSelection = true
        if p.runModal() == .OK {
            for u in p.urls {
                guard let data = try? Data(contentsOf: u) else { continue }
                let mime = UTType(filenameExtension: u.pathExtension.lowercased())?.preferredMIMEType ?? "application/octet-stream"
                attachments.append(MailAttachment(filename: u.lastPathComponent, mimeType: mime, sizeBytes: data.count,
                                                  dataBase64: data.base64EncodedString()))
            }
        }
    }

    private func saveAndClose(mailbox: MailboxKind) {
        let acc = MailStore.shared.accounts.first(where: { $0.id == selectedAccountId }) ?? MailStore.shared.accounts.first
        if let draft = ctx.editingDraft {
            MailStore.shared.messages.removeAll { $0.id == draft.id }
        }
        let msg = MailMessage(
            id: UUID().uuidString,
            accountId: acc?.id ?? "local",
            mailbox: mailbox,
            uid: nil,
            messageId: "<\(UUID().uuidString)@eml42.off42>",
            inReplyTo: ctx.replyTo?.messageId,
            from: acc?.email ?? "me@local.off42",
            to: to,
            cc: cc,
            subject: subject.isEmpty ? L("(No subject)") : subject,
            dateISO: MailAppState.nowDateString(),
            textBody: bodyText,
            htmlBody: nil,
            attachments: attachments,
            isRead: true,
            isStarred: false
        )
        if mailbox == .outbox {
            MailAppState.shared.queueSend(msg)
        } else {
            MailStore.shared.addMessage(msg)
            MailAppState.shared.syncFromStore()
        }
        close()
    }
}

// MARK: - Window Controller Wrapper

final class MailWindowController: NSWindowController {
    init() {
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "EML42"
        win.titleVisibility = .hidden
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 960, height: 600)
        win.contentViewController = NSHostingController(rootView: MailRootView())
        win.center()
        super.init(window: win)
        MailAppState.shared.undoManager = win.undoManager
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func openEMLFile(_ url: URL) {
        guard let d = try? Data(contentsOf: url) else { return }
        let msg = EMLCodec.parse(data: d, accountId: "local", mailbox: .inbox)
        MailStore.shared.addMessage(msg)
        MailAppState.shared.selectedMailbox = .inbox
        MailAppState.shared.selectedMessageId = msg.id
        MailAppState.shared.syncFromStore()
    }

    static func openEMLPanel() {
        let p = NSOpenPanel(); p.allowedContentTypes = [UTType(filenameExtension: "eml") ?? .data]
        if p.runModal() == .OK, let u = p.url,
           let c = NSApp.windows.compactMap({ $0.windowController as? MailWindowController }).first {
            c.openEMLFile(u)
        }
    }

    @objc func composeAction() { MailAppState.shared.compose(.init(replyTo: nil, forward: false)) }
    @objc func openEMLAction() { Self.openEMLPanel() }
    @objc func addAccountAction() { MailSettingsWindow.show(addAccount: true) }
    @objc func syncAllAction() { MailAppState.shared.syncAll() }
}
