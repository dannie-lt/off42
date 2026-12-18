import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// MARK: - Observable State Bridge

enum MailListFilter: String, CaseIterable {
    case all = "Все"
    case unread = "Непрочитанные"
    case attachments = "Вложения"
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
    @Published var statusText: String = "Готово"
    @Published var isSyncing: Bool = false
    @Published var messages: [MailMessage] = []
    @Published var accounts: [MailAccount] = []
    @Published var showAddAccountSheet = false
    @Published var composeContext: ComposeContext? = nil

    struct ComposeContext: Identifiable {
        let id = UUID()
        var replyTo: MailMessage?
        var forward: Bool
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

    func move(_ msg: MailMessage, to box: MailboxKind) {
        if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) {
            if box == .trash && MailStore.shared.messages[i].mailbox == .trash {
                MailStore.shared.messages.remove(at: i)
            } else {
                MailStore.shared.messages[i].mailbox = box
            }
            MailStore.shared.save()
            if selectedMessageId == msg.id { selectedMessageId = nil }
            syncFromStore()
        }
    }

    func removeAccount(_ acc: MailAccount) {
        MailStore.shared.accounts.removeAll { $0.id == acc.id }
        MailStore.shared.save()
        if selectedAccountId == acc.id { selectedAccountId = nil }
        syncFromStore()
        statusText = "Аккаунт \(acc.email) удалён"
    }

    func sendQuickReply(to orig: MailMessage, body: String) {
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
            cc: "",
            subject: orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)",
            dateISO: Self.nowDateString(),
            textBody: quoted,
            htmlBody: nil,
            attachments: [],
            isRead: true,
            isStarred: false
        )
        MailStore.shared.addMessage(msg)
        syncFromStore()
        if !MailStore.shared.accounts.isEmpty {
            syncAll()
        } else {
            statusText = "Ответ сохранён в «Исходящие» (подключите почту для отправки)"
        }
    }

    static func nowDateString() -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "ru_RU")
        f.dateFormat = "d MMM, HH:mm"
        return f.string(from: Date())
    }

    func syncAll() {
        guard !MailStore.shared.accounts.isEmpty else { showAddAccountSheet = true; return }
        isSyncing = true
        statusText = "Синхронизация…"
        let accs = MailStore.shared.accounts
        Task {
            var importedCount = 0
            var sentCount = 0
            var lastError: String? = nil

            let outbox = await MainActor.run { MailStore.shared.messages(in: .outbox) }
            for msg in outbox {
                if let acc = accs.first(where: { $0.id == msg.accountId }) ?? accs.first,
                   let pwd = MailKeychain.loadPassword(accountId: acc.id) {
                    do {
                        try await SMTPSender.send(message: msg, account: acc, password: pwd)
                        sentCount += 1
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
            let finalSent = sentCount
            let finalErr = lastError
            await MainActor.run {
                MailStore.shared.save()
                self.isSyncing = false
                self.statusText = finalErr ?? "Синхронизировано (+\(finalImported), отпр. \(finalSent))"
                self.syncFromStore()
            }
        }
    }
}

// MARK: - Safe HTML Reader (Zero hover reload flicker + opens links in system browser!)

private struct MailHTMLView: NSViewRepresentable {
    let html: String

    final class Coordinator: NSObject, WKNavigationDelegate {
        var lastHTML: String = ""

        func webView(_ webView: WKWebView, decidePolicyFor navigationAction: WKNavigationAction, decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            if navigationAction.navigationType == .linkActivated, let url = navigationAction.request.url {
                NSWorkspace.shared.open(url)
                decisionHandler(.cancel)
                return
            }
            decisionHandler(.allow)
        }
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.defaultWebpagePreferences.allowsContentJavaScript = false
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.navigationDelegate = context.coordinator
        wv.setValue(false, forKey: "drawsBackground")
        return wv
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {
        guard context.coordinator.lastHTML != html else { return }
        context.coordinator.lastHTML = html
        nsView.loadHTMLString(html, baseURL: nil)
    }
}

// MARK: - Deterministic Tasteful Sender Avatar Color

private func senderAvatarColor(for name: String) -> Color {
    let palette: [Color] = [
        Color(red: 0.16, green: 0.42, blue: 0.85),
        Color(red: 0.08, green: 0.56, blue: 0.46),
        Color(red: 0.78, green: 0.36, blue: 0.12),
        Color(red: 0.48, green: 0.28, blue: 0.78),
        Color(red: 0.76, green: 0.18, blue: 0.36),
        Color(red: 0.22, green: 0.50, blue: 0.62)
    ]
    var h = 5381
    for b in name.lowercased().utf8 { h = ((h << 5) &+ h) &+ Int(b) }
    return palette[abs(h) % palette.count]
}

private func senderInitials(for name: String) -> String {
    let parts = name.split(whereSeparator: { $0.isWhitespace || $0 == "@" || $0 == "." })
    if parts.count >= 2, let a = parts[0].first, let b = parts[1].first {
        return "\(a)\(b)".uppercased()
    }
    return String(name.prefix(2)).uppercased()
}

// MARK: - Flagship Executive SwiftUI Root View (Zero Pills!)

struct MailRootView: View {
    @ObservedObject var state = MailAppState.shared
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    @State private var hoveredMsgId: String? = nil
    @State private var quickReplyText: String = ""
    @State private var contactSearch: String = ""
    @State private var showAddContactSheet = false
    @State private var newContactName = ""
    @State private var newContactEmail = ""
    @State private var newContactPhone = ""
    @State private var newContactCompany = ""

    private let accent = Color(red: 0.11, green: 0.35, blue: 0.86)

    var body: some View {
        NavigationSplitView {
            List(selection: $state.selectedMailbox) {
                Section("ЯЩИКИ") {
                    ForEach(MailboxKind.allCases, id: \.self) { box in
                        HStack(spacing: 8) {
                            Image(systemName: box.symbol)
                                .font(.system(size: 13))
                                .foregroundStyle(box == .starred ? Color.orange : accent)
                                .frame(width: 18)
                            Text(box.title)
                                .font(.system(size: 13, weight: state.selectedMailbox == box ? .semibold : .regular))
                            Spacer()
                            let unread = MailStore.shared.unreadCount(in: box)
                            if unread > 0 {
                                Text("\(unread)")
                                    .font(.system(size: 11, weight: .bold).monospacedDigit())
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 2)
                                    .background(accent.opacity(0.14), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                                    .foregroundStyle(accent)
                            }
                        }
                        .padding(.vertical, 1)
                        .tag(box)
                    }
                }

                Section("КОНТАКТЫ (ОБЩИЕ С COM42)") {
                    Button {
                        contactStore.load()
                        state.showContactsView = true
                        if state.selectedContactId == nil {
                            state.selectedContactId = contactStore.contacts.first?.id
                        }
                    } label: {
                        HStack(spacing: 8) {
                            Image(systemName: "person.2.fill")
                                .font(.system(size: 13))
                                .foregroundStyle(state.showContactsView ? accent : .secondary)
                                .frame(width: 18)
                            Text("Контакты OFF42")
                                .font(.system(size: 13, weight: state.showContactsView ? .semibold : .regular))
                            Spacer()
                            if !contactStore.contacts.isEmpty {
                                Text("\(contactStore.contacts.count)")
                                    .font(.system(size: 11, weight: .medium).monospacedDigit())
                                    .foregroundStyle(.secondary)
                            }
                        }
                        .padding(.vertical, 2)
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                }

                Section("АККАУНТЫ") {
                    if state.accounts.isEmpty {
                        Button {
                            state.showAddAccountSheet = true
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: "plus.square")
                                Text("Подключить почту…")
                            }
                            .font(.system(size: 12.5, weight: .medium))
                            .foregroundStyle(accent)
                        }
                        .buttonStyle(.plain)
                    } else {
                        Button {
                            state.selectedAccountId = nil
                            state.syncFromStore()
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: "tray.2").font(.caption)
                                Text("Все ящики").font(.system(size: 12.5, weight: state.selectedAccountId == nil ? .semibold : .regular))
                                Spacer()
                                if state.selectedAccountId == nil {
                                    Image(systemName: "checkmark").font(.system(size: 10, weight: .bold)).foregroundStyle(accent)
                                }
                            }
                        }
                        .buttonStyle(.plain)

                        ForEach(state.accounts, id: \.id) { acc in
                            HStack(spacing: 6) {
                                Button {
                                    state.selectedAccountId = (state.selectedAccountId == acc.id) ? nil : acc.id
                                    state.syncFromStore()
                                } label: {
                                    HStack(spacing: 6) {
                                        RoundedRectangle(cornerRadius: 2.5)
                                            .fill(senderAvatarColor(for: acc.email))
                                            .frame(width: 8, height: 8)
                                        Text(acc.email)
                                            .font(.system(size: 12, weight: state.selectedAccountId == acc.id ? .semibold : .regular))
                                            .lineLimit(1)
                                    }
                                }
                                .buttonStyle(.plain)
                                Spacer()
                                Button {
                                    state.removeAccount(acc)
                                } label: {
                                    Image(systemName: "xmark").font(.system(size: 9.5)).foregroundStyle(.secondary)
                                }
                                .buttonStyle(.plain)
                                .help("Удалить аккаунт")
                            }
                            .contextMenu {
                                Button("Удалить аккаунт", role: .destructive) { state.removeAccount(acc) }
                            }
                        }

                        Button {
                            state.showAddAccountSheet = true
                        } label: {
                            Label("Добавить ещё…", systemImage: "plus")
                                .font(.caption)
                                .foregroundStyle(.secondary)
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
            .listStyle(.sidebar)
            .onChange(of: state.selectedMailbox) { _, _ in
                state.showContactsView = false
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 0) {
                    Divider()
                    OFF42AccountSidebarFooter()
                    Divider()
                    HStack(spacing: 8) {
                        if state.isSyncing { ProgressView().controlSize(.small) }
                        Text(state.statusText).font(.caption).foregroundStyle(.secondary).lineLimit(1)
                        Spacer()
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 7)
                }
                .background(.ultraThinMaterial)
            }
            .navigationSplitViewColumnWidth(min: 175, ideal: 190, max: 225)
        } content: {
            if state.showContactsView {
                contactsListPane
                    .navigationSplitViewColumnWidth(min: 255, ideal: 285, max: 340)
            } else {
            VStack(spacing: 0) {
                // Crisp Flat Filter Bar (ZERO pills!)
                HStack(spacing: 6) {
                    HStack(spacing: 2) {
                        ForEach(MailListFilter.allCases, id: \.self) { f in
                            Button {
                                state.listFilter = f
                            } label: {
                                Text(f.rawValue)
                                    .font(.system(size: 11.5, weight: state.listFilter == f ? .semibold : .medium))
                                    .foregroundStyle(state.listFilter == f ? Color.primary : Color.secondary)
                                    .padding(.horizontal, 8)
                                    .padding(.vertical, 4)
                                    .background(
                                        RoundedRectangle(cornerRadius: 5, style: .continuous)
                                            .fill(state.listFilter == f ? Color(NSColor.controlBackgroundColor) : Color.clear)
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(2)
                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7, style: .continuous))

                    Spacer()

                    Text("\(state.visibleMessages.count)")
                        .font(.system(size: 11, weight: .medium).monospacedDigit())
                        .foregroundStyle(.secondary)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(.bar)

                Divider()

                if state.visibleMessages.isEmpty {
                    VStack(spacing: 12) {
                        Image(systemName: state.selectedMailbox.symbol)
                            .font(.system(size: 28))
                            .foregroundStyle(.tertiary)
                        Text(state.searchText.isEmpty ? "В папке «\(state.selectedMailbox.title)» пусто" : "Ничего не найдено")
                            .font(.system(size: 13.5, weight: .medium))
                            .foregroundStyle(.secondary)
                        if state.accounts.isEmpty && state.selectedMailbox == .inbox {
                            Button("Подключить почтовый ящик") { state.showAddAccountSheet = true }
                                .buttonStyle(.borderedProminent)
                                .controlSize(.small)
                        }
                    }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                } else {
                    List(selection: $state.selectedMessageId) {
                        ForEach(state.visibleMessages, id: \.id) { msg in
                            messageRow(msg)
                                .tag(msg.id)
                                .contextMenu {
                                    Button("Ответить") { state.composeContext = .init(replyTo: msg, forward: false) }
                                    Button("Переслать") { state.composeContext = .init(replyTo: msg, forward: true) }
                                    Divider()
                                    Button(msg.isRead ? "Отметить непрочитанным" : "Отметить прочитанным") {
                                        state.markRead(msg, read: !msg.isRead)
                                    }
                                    Button(msg.isStarred ? "Снять звезду" : "В избранные") { state.toggleStar(msg) }
                                    Divider()
                                    Button("В архив") { state.move(msg, to: .archive) }
                                    Button("Удалить", role: .destructive) { state.move(msg, to: .trash) }
                                }
                        }
                    }
                    .listStyle(.inset)
                    .onChange(of: state.selectedMessageId) { _, newId in
                        quickReplyText = ""
                        if let id = newId, let m = state.messages.first(where: { $0.id == id }) {
                            state.markRead(m, read: true)
                        }
                    }
                }
            }
            .searchable(text: $state.searchText, prompt: "Поиск писем…")
            .navigationSplitViewColumnWidth(min: 255, ideal: 285, max: 340)
            }
        } detail: {
            if state.showContactsView {
                contactDetailPane
                    .frame(minWidth: 460)
            } else if let msg = state.selectedMessage {
                readingPane(msg)
                    .frame(minWidth: 460)
            } else {
                emptyDetailView
                    .frame(minWidth: 460)
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                OFF42ToolbarIconButton(glyph: .compose, helpText: "Написать письмо (⌘N)") {
                    state.composeContext = .init(replyTo: nil, forward: false)
                }
                .keyboardShortcut("n", modifiers: .command)
                OFF42ToolbarIconButton(glyph: .refresh, helpText: "Обновить почту (⌘R)") {
                    state.syncAll()
                }
                .keyboardShortcut("r", modifiers: .command)
            }
        }
        .sheet(isPresented: $state.showAddAccountSheet) { AddAccountSheet() }
        .sheet(isPresented: $showAddContactSheet) { addContactSheet }
        .sheet(item: $state.composeContext) { ctx in
            ComposeSheet(replyTo: ctx.replyTo, forward: ctx.forward, editingDraft: ctx.editingDraft, initialBody: ctx.initialBody, initialTo: ctx.initialTo)
        }
    }

    // MARK: - Shared OFF42 Contacts Workspace (Unified with COM42 & CAL42)

    private var contactsListPane: some View {
        let items = contactStore.search(contactSearch)
        return VStack(spacing: 0) {
            HStack(spacing: 6) {
                Text("Контакты OFF42")
                    .font(.system(size: 12.5, weight: .semibold))
                Spacer()
                Button {
                    newContactName = ""; newContactEmail = ""; newContactPhone = ""; newContactCompany = ""
                    showAddContactSheet = true
                } label: {
                    Image(systemName: "plus").font(.system(size: 12, weight: .semibold))
                }
                .buttonStyle(.plain)
                .help("Добавить контакт")

                Button {
                    contactStore.importFromMacOSContacts()
                } label: {
                    Image(systemName: "arrow.down.circle").font(.system(size: 12))
                }
                .buttonStyle(.plain)
                .help("Импорт из Контактов macOS")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
            .background(.bar)

            Divider()

            if items.isEmpty {
                VStack(spacing: 10) {
                    Image(systemName: "person.2").font(.system(size: 28)).foregroundStyle(.tertiary)
                    Text("Контактов пока нет").font(.system(size: 13, weight: .medium)).foregroundStyle(.secondary)
                    Text("Контакты общие с COM42 и CAL42.")
                        .font(.caption).foregroundStyle(.tertiary).multilineTextAlignment(.center)
                    HStack(spacing: 8) {
                        Button("Добавить") { showAddContactSheet = true }
                            .buttonStyle(.borderedProminent).controlSize(.small)
                        Button("Из macOS") { contactStore.importFromMacOSContacts() }
                            .buttonStyle(.bordered).controlSize(.small)
                    }
                }
                .padding(20)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                List(selection: $state.selectedContactId) {
                    ForEach(items) { c in
                        let col = senderAvatarColor(for: c.name.isEmpty ? c.email : c.name)
                        HStack(spacing: 9) {
                            RoundedRectangle(cornerRadius: 7, style: .continuous)
                                .fill(col.opacity(0.16))
                                .frame(width: 30, height: 30)
                                .overlay(
                                    Text(c.displayInitials)
                                        .font(.system(size: 11, weight: .bold))
                                        .foregroundStyle(col)
                                )
                            VStack(alignment: .leading, spacing: 2) {
                                HStack(spacing: 5) {
                                    Text(c.name.isEmpty ? c.email : c.name)
                                        .font(.system(size: 13, weight: .semibold))
                                        .lineLimit(1)
                                    if c.isRegisteredInCOM42 {
                                        Text("COM42")
                                            .font(.system(size: 9.5, weight: .semibold))
                                            .foregroundStyle(.indigo)
                                            .padding(.horizontal, 4)
                                            .padding(.vertical, 1)
                                            .background(Color.indigo.opacity(0.12), in: RoundedRectangle(cornerRadius: 3))
                                    }
                                }
                                Text(!c.email.isEmpty ? c.email : c.phone)
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                            Spacer()
                        }
                        .padding(.vertical, 3)
                        .tag(c.id)
                    }
                }
                .listStyle(.inset)
            }
        }
        .searchable(text: $contactSearch, prompt: "Поиск контактов…")
    }

    @ViewBuilder
    private var contactDetailPane: some View {
        if let cid = state.selectedContactId, let c = contactStore.contacts.first(where: { $0.id == cid }) {
            let col = senderAvatarColor(for: c.name.isEmpty ? c.email : c.name)
            let related = state.messages.filter {
                !c.email.isEmpty && ($0.from.localizedCaseInsensitiveContains(c.email) || $0.to.localizedCaseInsensitiveContains(c.email))
            }
            ScrollView {
                VStack(alignment: .leading, spacing: 18) {
                    HStack(spacing: 14) {
                        RoundedRectangle(cornerRadius: 10, style: .continuous)
                            .fill(col.opacity(0.16))
                            .frame(width: 54, height: 54)
                            .overlay(
                                Text(c.displayInitials)
                                    .font(.system(size: 20, weight: .bold))
                                    .foregroundStyle(col)
                            )
                        VStack(alignment: .leading, spacing: 4) {
                            HStack(spacing: 8) {
                                Text(c.name.isEmpty ? c.email : c.name).font(.system(size: 20, weight: .bold))
                                if c.isRegisteredInCOM42 {
                                    Text("В COM42")
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundStyle(.indigo)
                                        .padding(.horizontal, 7)
                                        .padding(.vertical, 2)
                                        .background(Color.indigo.opacity(0.12), in: RoundedRectangle(cornerRadius: 5))
                                }
                            }
                            if !c.company.isEmpty {
                                Text(c.company).font(.system(size: 13)).foregroundStyle(.secondary)
                            }
                        }
                        Spacer()
                    }

                    HStack(spacing: 8) {
                        Button {
                            state.composeContext = .init(replyTo: nil, forward: false, initialTo: c.email)
                        } label: {
                            Label("Написать письмо", systemImage: "square.and.pencil")
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(c.email.isEmpty)

                        Button {
                            if let u = URL(string: "com42://join/\(c.directCallSlug)") {
                                NSWorkspace.shared.open(u)
                            }
                        } label: {
                            Label("Позвонить в COM42", systemImage: "video")
                        }
                        .buttonStyle(.bordered)

                        Spacer()

                        Button(role: .destructive) {
                            contactStore.delete(c.id)
                            state.selectedContactId = contactStore.contacts.first?.id
                        } label: {
                            Label("Удалить", systemImage: "trash")
                        }
                        .buttonStyle(.bordered)
                    }

                    Divider()

                    VStack(alignment: .leading, spacing: 8) {
                        if !c.email.isEmpty {
                            HStack {
                                Text("Почта").font(.caption).foregroundStyle(.secondary).frame(width: 80, alignment: .leading)
                                Text(c.email).textSelection(.enabled)
                            }
                        }
                        if !c.phone.isEmpty {
                            HStack {
                                Text("Телефон").font(.caption).foregroundStyle(.secondary).frame(width: 80, alignment: .leading)
                                Text(c.phone).textSelection(.enabled)
                            }
                        }
                        HStack {
                            Text("Источник").font(.caption).foregroundStyle(.secondary).frame(width: 80, alignment: .leading)
                            Text(c.source == "macos" ? "Контакты macOS (общие с COM42)" : "Контакты OFF42 (общие с COM42)")
                                .foregroundStyle(.secondary)
                        }
                    }

                    if !related.isEmpty {
                        Divider()
                        Text("Переписка (\(related.count))").font(.headline)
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
                                    Text(shortDate(m.dateISO)).font(.caption).foregroundStyle(.tertiary)
                                }
                                .padding(9)
                                .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                            }
                            .buttonStyle(.plain)
                        }
                    }
                }
                .padding(24)
            }
        } else {
            VStack(spacing: 12) {
                Image(systemName: "person.2").font(.system(size: 36, weight: .light)).foregroundStyle(.tertiary)
                Text("Общие контакты OFF42").font(.system(size: 16, weight: .semibold))
                Text("Единая адресная книга для EML42, COM42 и CAL42.")
                    .font(.system(size: 13)).foregroundStyle(.secondary)
                Button("Добавить контакт") { showAddContactSheet = true }
                    .buttonStyle(.borderedProminent)
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
        }
    }

    private var addContactSheet: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text("Новый контакт OFF42").font(.title3.bold())
            Text("Контакт автоматически появится в EML42, COM42 и CAL42.").font(.caption).foregroundStyle(.secondary)
            TextField("Имя", text: $newContactName).textFieldStyle(.roundedBorder)
            TextField("Email", text: $newContactEmail).textFieldStyle(.roundedBorder)
            TextField("Телефон", text: $newContactPhone).textFieldStyle(.roundedBorder)
            TextField("Компания (необязательно)", text: $newContactCompany).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("Отмена") { showAddContactSheet = false }
                Button("Сохранить") {
                    let c = OFF42Contact(
                        id: UUID().uuidString,
                        name: newContactName.trimmingCharacters(in: .whitespacesAndNewlines),
                        email: newContactEmail.trimmingCharacters(in: .whitespacesAndNewlines),
                        phone: newContactPhone.trimmingCharacters(in: .whitespacesAndNewlines),
                        company: newContactCompany.trimmingCharacters(in: .whitespacesAndNewlines),
                        com42Slug: "",
                        favorite: false,
                        source: "local"
                    )
                    contactStore.upsert(c)
                    state.selectedContactId = c.id
                    showAddContactSheet = false
                }
                .buttonStyle(.borderedProminent)
                .disabled(newContactName.trimmingCharacters(in: .whitespaces).isEmpty && newContactEmail.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 400)
    }

    private var emptyDetailView: some View {
        VStack(spacing: 14) {
            Image(systemName: "envelope.open")
                .font(.system(size: 38, weight: .light))
                .foregroundStyle(.tertiary)
            Text(state.accounts.isEmpty ? "Подключите свою почту" : "Выберите письмо")
                .font(.system(size: 17, weight: .semibold))
            Text(state.accounts.isEmpty
                 ? "Gmail, Яндекс, Mail.ru, iCloud, Outlook или любой IMAP/SMTP — все письма хранятся локально."
                 : "Нажмите ⌘N, чтобы написать новое письмо, или выберите сообщение в списке.")
                .font(.system(size: 13))
                .foregroundStyle(.secondary)
                .multilineTextAlignment(.center)
                .frame(maxWidth: 360)
            HStack(spacing: 10) {
                if state.accounts.isEmpty {
                    Button("Подключить ящик") { state.showAddAccountSheet = true }
                        .buttonStyle(.borderedProminent)
                }
                Button("Новое письмо (⌘N)") { state.composeContext = .init(replyTo: nil, forward: false) }
                    .buttonStyle(.bordered)
            }
            .padding(.top, 4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    @ViewBuilder
    private func messageRow(_ msg: MailMessage) -> some View {
        let avColor = senderAvatarColor(for: msg.senderDisplayName)
        let isSelected = state.selectedMessageId == msg.id
        HStack(alignment: .top, spacing: 10) {
            ZStack(alignment: .topLeading) {
                RoundedRectangle(cornerRadius: 7, style: .continuous)
                    .fill(isSelected ? Color.white.opacity(0.22) : avColor.opacity(0.16))
                    .frame(width: 32, height: 32)
                    .overlay(
                        Text(senderInitials(for: msg.senderDisplayName))
                            .font(.system(size: 11.5, weight: .bold))
                            .foregroundStyle(isSelected ? Color.white : avColor)
                    )
                if !msg.isRead {
                    RoundedRectangle(cornerRadius: 2)
                        .fill(isSelected ? Color.white : accent)
                        .frame(width: 7, height: 7)
                        .offset(x: -2, y: -2)
                }
            }

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 5) {
                    Text(msg.senderDisplayName)
                        .font(.system(size: 13.5, weight: msg.isRead ? .medium : .bold))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    if hoveredMsgId == msg.id {
                        HStack(spacing: 7) {
                            Button { state.toggleStar(msg) } label: {
                                Image(systemName: msg.isStarred ? "star.fill" : "star")
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(msg.isStarred ? .orange : .secondary)
                            }.buttonStyle(.plain)
                            Button { state.markRead(msg, read: !msg.isRead) } label: {
                                Image(systemName: msg.isRead ? "envelope.badge" : "envelope.open")
                                    .font(.system(size: 11.5))
                                    .foregroundStyle(.secondary)
                            }.buttonStyle(.plain)
                            Button { state.move(msg, to: .archive) } label: {
                                Image(systemName: "archivebox").font(.system(size: 11.5)).foregroundStyle(.secondary)
                            }.buttonStyle(.plain)
                            Button { state.move(msg, to: .trash) } label: {
                                Image(systemName: "trash").font(.system(size: 11.5)).foregroundStyle(.red.opacity(0.85))
                            }.buttonStyle(.plain)
                        }
                    } else {
                        HStack(spacing: 4) {
                            if !msg.attachments.isEmpty {
                                Image(systemName: "paperclip").font(.system(size: 10)).foregroundStyle(.secondary)
                            }
                            if msg.isStarred {
                                Image(systemName: "star.fill").font(.system(size: 10)).foregroundStyle(.orange)
                            }
                            Text(shortDate(msg.dateISO))
                                .font(.system(size: 11))
                                .foregroundStyle(.tertiary)
                                .lineLimit(1)
                        }
                    }
                }
                Text(msg.subject)
                    .font(.system(size: 12.5, weight: msg.isRead ? .regular : .semibold))
                    .foregroundStyle(Color.primary.opacity(msg.isRead ? 0.88 : 1.0))
                    .lineLimit(1)
                Text(msg.snippet)
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 6)
        .onHover { inside in hoveredMsgId = inside ? msg.id : nil }
    }

    private func shortDate(_ iso: String) -> String {
        if let comma = iso.firstIndex(of: ",") {
            return String(iso[..<comma])
        }
        let parts = iso.split(separator: " ")
        if parts.count >= 2 { return "\(parts[0]) \(parts[1])" }
        return String(iso.prefix(12))
    }

    @ViewBuilder
    private func readingPane(_ msg: MailMessage) -> some View {
        let avColor = senderAvatarColor(for: msg.senderDisplayName)
        VStack(spacing: 0) {
            // Draft Banner
            if msg.mailbox == .drafts {
                HStack(spacing: 10) {
                    Image(systemName: "doc.text").foregroundStyle(.orange)
                    Text("Это черновик — вы можете продолжить редактирование и отправить его.")
                        .font(.system(size: 12.5))
                    Spacer()
                    Button("Редактировать") {
                        state.composeContext = .init(replyTo: nil, forward: false, editingDraft: msg)
                    }
                    .buttonStyle(.borderedProminent)
                    .controlSize(.small)
                }
                .padding(.horizontal, 20)
                .padding(.vertical, 9)
                .background(Color.orange.opacity(0.10))
                Divider()
            }

            // Crisp Reading Header (Subject full-width on Row 1, Sender on Row 2, Actions on Row 3 — NEVER squeezes!)
            VStack(alignment: .leading, spacing: 10) {
                Text(msg.subject)
                    .font(.system(size: 19, weight: .bold))
                    .fixedSize(horizontal: false, vertical: true)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .textSelection(.enabled)

                HStack(alignment: .center, spacing: 10) {
                    RoundedRectangle(cornerRadius: 7, style: .continuous)
                        .fill(avColor.opacity(0.16))
                        .frame(width: 34, height: 34)
                        .overlay(
                            Text(senderInitials(for: msg.senderDisplayName))
                                .font(.system(size: 12, weight: .bold))
                                .foregroundStyle(avColor)
                        )
                    VStack(alignment: .leading, spacing: 2) {
                        HStack(spacing: 6) {
                            Text(msg.senderDisplayName)
                                .font(.system(size: 13.5, weight: .semibold))
                                .lineLimit(1)
                            Text(msg.from)
                                .font(.system(size: 12))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                        if !msg.to.isEmpty {
                            Text("Кому: \(msg.to)" + (msg.cc.isEmpty ? "" : " · Копия: \(msg.cc)"))
                                .font(.system(size: 11.5))
                                .foregroundStyle(.tertiary)
                                .lineLimit(1)
                        }
                    }
                    Spacer(minLength: 8)
                    Text(msg.dateISO)
                        .font(.system(size: 11.5))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .fixedSize()
                }

                // Clean Single-Row Action Strip (every button fixedSize, zero vertical wrapping!)
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        headerActionButton("Ответить", icon: "arrowshape.turn.up.left") {
                            state.composeContext = .init(replyTo: msg, forward: false)
                        }
                        headerActionButton("Переслать", icon: "arrowshape.turn.up.right") {
                            state.composeContext = .init(replyTo: msg, forward: true)
                        }
                        headerActionButton(msg.isStarred ? "В избранных" : "Звезда", icon: msg.isStarred ? "star.fill" : "star", tint: msg.isStarred ? .orange : .primary) {
                            state.toggleStar(msg)
                        }
                        headerActionButton("Непрочитано", icon: "envelope.badge") {
                            state.markRead(msg, read: false)
                        }
                        headerActionButton("В архив", icon: "archivebox") {
                            state.move(msg, to: .archive)
                        }
                        headerActionButton("Удалить", icon: "trash", tint: .red) {
                            state.move(msg, to: .trash)
                        }
                        headerActionButton("Сохранить .eml", icon: "square.and.arrow.down") {
                            saveAsEML(msg)
                        }
                        headerActionButton("Позвонить", icon: "video", tint: .indigo) {
                            let slug = msg.senderDisplayName.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
                            let room = slug.isEmpty ? "mail-\(Int.random(in: 1000...9999))" : "call-\(String(slug.prefix(20)))"
                            if let u = URL(string: "com42://join/\(room)") { NSWorkspace.shared.open(u) }
                        }
                    }
                }

                // Attachments Row (native icons + Open & Save)
                if !msg.attachments.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(Array(msg.attachments.enumerated()), id: \.offset) { _, att in
                                HStack(spacing: 8) {
                                    Image(nsImage: iconForFilename(att.filename))
                                        .resizable()
                                        .frame(width: 22, height: 22)
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(att.filename).font(.system(size: 12, weight: .medium)).lineLimit(1)
                                        Text(ByteCountFormatter.string(fromByteCount: Int64(att.sizeBytes), countStyle: .file))
                                            .font(.system(size: 10.5)).foregroundStyle(.secondary)
                                    }
                                    Button("Открыть") { openAttachment(att) }
                                        .buttonStyle(.plain)
                                        .font(.system(size: 11, weight: .semibold))
                                        .foregroundStyle(accent)
                                    Button { saveAttachment(att) } label: {
                                        Image(systemName: "arrow.down.to.line").font(.system(size: 11)).foregroundStyle(.secondary)
                                    }
                                    .buttonStyle(.plain)
                                    .help("Сохранить файл…")
                                }
                                .padding(.horizontal, 10)
                                .padding(.vertical, 6)
                                .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(Color.primary.opacity(0.08), lineWidth: 1))
                            }
                        }
                    }
                }
            }
            .padding(.horizontal, 22)
            .padding(.vertical, 16)
            .background(Color(NSColor.controlBackgroundColor))

            Divider()

            MailHTMLView(html: wrappedHTML(for: msg))

            Divider()

            // Inline Quick Reply Bar (Spark / Superhuman style!)
            HStack(spacing: 8) {
                TextField("Быстрый ответ \(msg.senderDisplayName)…", text: $quickReplyText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13))
                    .onSubmit {
                        state.sendQuickReply(to: msg, body: quickReplyText)
                        quickReplyText = ""
                    }

                Button {
                    let draft = quickReplyText
                    quickReplyText = ""
                    state.composeContext = .init(replyTo: msg, forward: false, initialBody: draft)
                } label: {
                    Image(systemName: "arrow.up.left.and.arrow.down.right")
                        .font(.system(size: 11.5))
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help("Открыть полный редактор ответа")

                Button("Отправить") {
                    state.sendQuickReply(to: msg, body: quickReplyText)
                    quickReplyText = ""
                }
                .buttonStyle(.borderedProminent)
                .controlSize(.small)
                .disabled(quickReplyText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Color(NSColor.textBackgroundColor))
            .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(Color.primary.opacity(0.10), lineWidth: 1))
            .padding(.horizontal, 18)
            .padding(.vertical, 10)
            .background(Color(NSColor.controlBackgroundColor))
        }
    }

    @ViewBuilder
    private func headerActionButton(_ title: String, icon: String, tint: Color = .primary, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: icon).font(.system(size: 11.5))
                Text(title).font(.system(size: 11.5, weight: .medium)).lineLimit(1)
            }
            .foregroundStyle(tint)
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
            .fixedSize()
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private func headerIconButton(_ icon: String, help: String, tint: Color = .secondary, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(systemName: icon)
                .font(.system(size: 12))
                .foregroundStyle(tint)
                .frame(width: 26, height: 24)
                .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
        }
        .buttonStyle(.plain)
        .help(help)
    }

    private func iconForFilename(_ name: String) -> NSImage {
        let ext = (name as NSString).pathExtension
        if let ut = UTType(filenameExtension: ext) {
            return NSWorkspace.shared.icon(for: ut)
        }
        return NSWorkspace.shared.icon(for: .data)
    }

    private func wrappedHTML(for msg: MailMessage) -> String {
        let body: String
        if let h = msg.htmlBody, !h.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { body = h }
        else {
            let esc = msg.textBody.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;").replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\n", with: "<br>")
            body = "<div style='font-size:14.5px;line-height:1.68;max-width:740px;'>\(esc)</div>"
        }
        return "<!doctype html><html><head><meta charset='utf-8'><style>:root{color-scheme:light dark;}body{margin:24px 28px;font-family:-apple-system,BlinkMacSystemFont,sans-serif;color:#1d1d1f;background:transparent;}img{max-width:100%;height:auto;border-radius:6px;}blockquote{border-left:3px solid #cbd5e1;margin:8px 0;padding-left:12px;color:#64748b;}@media(prefers-color-scheme:dark){body{color:#f5f5f7;}a{color:#60a5fa;}blockquote{border-left-color:#475569;color:#94a3b8;}}</style></head><body>\(body)</body></html>"
    }

    private func openAttachment(_ att: MailAttachment) {
        guard let b64 = att.dataBase64, let data = Data(base64Encoded: b64) else { return }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(att.filename)
        try? data.write(to: tmp)
        let ext = tmp.pathExtension.lowercased()
        let app: String? = ["doc","docx","md","txt","rtf"].contains(ext) ? "DOC42.app"
            : ["xls","xlsx","csv"].contains(ext) ? "XLS42.app"
            : ["ppt","pptx"].contains(ext) ? "PPT42.app"
            : ext == "pdf" ? "PDF42.app"
            : ["png","jpg","jpeg","webp","heic","mp4","mov"].contains(ext) ? "IMG42.app" : nil
        if let a = app, FileManager.default.fileExists(atPath: "/Applications/\(a)") {
            NSWorkspace.shared.open([tmp], withApplicationAt: URL(fileURLWithPath: "/Applications/\(a)"), configuration: NSWorkspace.OpenConfiguration())
            return
        }
        NSWorkspace.shared.open(tmp)
    }

    private func saveAttachment(_ att: MailAttachment) {
        guard let b64 = att.dataBase64, let data = Data(base64Encoded: b64) else { return }
        let p = NSSavePanel()
        p.nameFieldStringValue = att.filename
        if p.runModal() == .OK, let u = p.url {
            try? data.write(to: u)
        }
    }

    private func saveAsEML(_ msg: MailMessage) {
        let p = NSSavePanel()
        let clean = msg.subject.replacingOccurrences(of: "/", with: "-")
        p.nameFieldStringValue = (clean.isEmpty ? "message" : String(clean.prefix(40))) + ".eml"
        if p.runModal() == .OK, let u = p.url {
            try? EMLCodec.compose(msg).write(to: u)
        }
    }
}

// MARK: - Quick 1-Click Provider Account Sheet

private struct AddAccountSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var email = ""
    @State private var password = ""
    @State private var showAdvanced = false
    @State private var imapHost = ""
    @State private var smtpHost = ""
    @State private var testStatus = ""
    @State private var isTesting = false

    private let quickProviders: [(name: String, domain: String, color: Color)] = [
        ("Gmail", "gmail.com", .red),
        ("Яндекс", "yandex.ru", .orange),
        ("Mail.ru", "mail.ru", .blue),
        ("iCloud", "icloud.com", .cyan),
        ("Outlook", "outlook.com", .indigo),
        ("Fastmail", "fastmail.com", .purple)
    ]

    private var detected: (provider: String, imapHost: String, imapPort: UInt16, smtpHost: String, smtpPort: UInt16, helpURL: String?) {
        MailAccount.autoDetect(email: email)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Подключение почты").font(.title3.bold())
            Text("Выберите провайдера или введите ваш email — серверы IMAP/SMTP определятся автоматически. Пароль хранится в macOS Keychain.")
                .font(.caption).foregroundStyle(.secondary)

            // Quick Provider Buttons (rectangular, zero pills!)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 6), count: 3), spacing: 6) {
                ForEach(quickProviders, id: \.name) { p in
                    Button {
                        if !email.contains("@") {
                            let user = email.trimmingCharacters(in: .whitespacesAndNewlines)
                            email = (user.isEmpty ? "name" : user) + "@\(p.domain)"
                        } else {
                            let user = email.split(separator: "@").first.map(String.init) ?? "name"
                            email = "\(user)@\(p.domain)"
                        }
                        let d = MailAccount.autoDetect(email: email)
                        imapHost = d.imapHost
                        smtpHost = d.smtpHost
                    } label: {
                        HStack(spacing: 6) {
                            RoundedRectangle(cornerRadius: 2.5).fill(p.color).frame(width: 8, height: 8)
                            Text(p.name).font(.system(size: 12, weight: .medium))
                            Spacer()
                        }
                        .padding(.horizontal, 10)
                        .padding(.vertical, 7)
                        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                    }
                    .buttonStyle(.plain)
                }
            }

            TextField("Ваш email (например: name@gmail.com)", text: $email)
                .textFieldStyle(.roundedBorder)
                .onChange(of: email) { _, val in
                    let d = MailAccount.autoDetect(email: val)
                    imapHost = d.imapHost
                    smtpHost = d.smtpHost
                }

            if email.contains("@") {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.seal.fill").foregroundStyle(.green)
                    Text("\(detected.provider) · \(imapHost.isEmpty ? detected.imapHost : imapHost)")
                        .font(.caption.weight(.medium))
                    Spacer()
                    if let help = detected.helpURL, let u = URL(string: help) {
                        Button("Пароль приложения →") { NSWorkspace.shared.open(u) }
                            .buttonStyle(.link).font(.caption)
                    }
                }
            }

            SecureField("Пароль или пароль приложения", text: $password)
                .textFieldStyle(.roundedBorder)

            DisclosureGroup("Серверы IMAP / SMTP", isExpanded: $showAdvanced) {
                VStack(spacing: 8) {
                    TextField("IMAP хост", text: $imapHost).textFieldStyle(.roundedBorder)
                    TextField("SMTP хост", text: $smtpHost).textFieldStyle(.roundedBorder)
                }
                .padding(.top, 6)
            }
            .font(.caption)

            if !testStatus.isEmpty {
                Text(testStatus).font(.caption).foregroundStyle(testStatus.hasPrefix("✓") ? .green : .orange)
            }

            HStack {
                Button(isTesting ? "Проверка…" : "Проверить связь") { testConnection() }
                    .disabled(email.isEmpty || password.isEmpty || isTesting)
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Подключить") {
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
                .disabled(email.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 470)
    }

    private func testConnection() {
        isTesting = true
        testStatus = "Подключение к IMAP…"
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
                await MainActor.run { isTesting = false; testStatus = "✓ Подключение успешно! Можно сохранять." }
            } catch {
                await MainActor.run { isTesting = false; testStatus = "Ошибка: \(error.localizedDescription)" }
            }
        }
    }
}

// MARK: - Full Compose Sheet (Any-File Attachments + From Picker + Draft Editing + COM42 Invite)

private struct ComposeSheet: View {
    @Environment(\.dismiss) var dismiss
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    let replyTo: MailMessage?
    let forward: Bool
    let editingDraft: MailMessage?
    let initialBody: String
    let initialTo: String

    @State private var selectedAccountId: String = ""
    @State private var to = ""
    @State private var cc = ""
    @State private var subject = ""
    @State private var bodyText = ""
    @State private var attachments: [MailAttachment] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 11) {
            HStack {
                Text(editingDraft != nil ? "Черновик" : (replyTo == nil ? "Новое письмо" : (forward ? "Переслать" : "Ответить")))
                    .font(.title3.bold())
                Spacer()
                if MailStore.shared.accounts.count > 1 {
                    Picker("От:", selection: $selectedAccountId) {
                        ForEach(MailStore.shared.accounts, id: \.id) { acc in
                            Text(acc.email).tag(acc.id)
                        }
                    }
                    .frame(maxWidth: 240)
                }
            }

            HStack(spacing: 6) {
                TextField("Кому", text: $to).textFieldStyle(.roundedBorder)
                Menu("Контакты") {
                    ForEach(contactStore.contacts) { c in
                        Button("\(c.name) <\(c.email)>") {
                            let addr = c.email.isEmpty ? c.name : c.email
                            to = to.trimmingCharacters(in: .whitespaces).isEmpty ? addr : "\(to), \(addr)"
                        }
                    }
                    Divider()
                    Button("Импорт из Контактов macOS…") { contactStore.importFromMacOSContacts() }
                }
                .menuStyle(.borderlessButton)
                .frame(width: 90)
            }
            TextField("Копия (CC)", text: $cc).textFieldStyle(.roundedBorder)
            TextField("Тема", text: $subject).textFieldStyle(.roundedBorder)

            TextEditor(text: $bodyText)
                .font(.system(size: 14))
                .frame(minHeight: 210)
                .overlay(RoundedRectangle(cornerRadius: 7, style: .continuous).stroke(Color.primary.opacity(0.12), lineWidth: 1))

            // Attached files list
            if !attachments.isEmpty {
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        ForEach(Array(attachments.enumerated()), id: \.offset) { idx, att in
                            HStack(spacing: 6) {
                                Image(systemName: "paperclip").font(.caption2).foregroundStyle(.secondary)
                                Text("\(att.filename) (\(ByteCountFormatter.string(fromByteCount: Int64(att.sizeBytes), countStyle: .file)))")
                                    .font(.caption)
                                    .lineLimit(1)
                                Button {
                                    attachments.remove(at: idx)
                                } label: {
                                    Image(systemName: "xmark").font(.system(size: 9.5)).foregroundStyle(.secondary)
                                }
                                .buttonStyle(.plain)
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                        }
                    }
                }
            }

            HStack(spacing: 8) {
                Button { pickAttachments() } label: {
                    Label("Прикрепить файл", systemImage: "paperclip")
                }
                Button {
                    let code = String(UUID().uuidString.prefix(6)).lowercased()
                    bodyText += "\nПрисоединиться к звонку COM42: https://com.off42.cc/join/mail-\(code)\n"
                } label: {
                    Label("Ссылка COM42", systemImage: "video")
                }
                Spacer()
                Button("В черновики") { saveAndClose(mailbox: .drafts) }
                Button("Отмена") { dismiss() }
                Button("Отправить") { saveAndClose(mailbox: .outbox) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.return, modifiers: .command)
            }
        }
        .padding(22)
        .frame(width: 640, height: 520)
        .onAppear {
            selectedAccountId = MailStore.shared.accounts.first?.id ?? "local"
            if !initialTo.isEmpty { to = initialTo }
            if let draft = editingDraft {
                selectedAccountId = draft.accountId
                to = draft.to
                cc = draft.cc
                subject = draft.subject
                bodyText = draft.textBody
                attachments = draft.attachments
            } else if let orig = replyTo {
                if forward {
                    subject = "Fwd: \(orig.subject)"
                    bodyText = initialBody + "\n\n--- Пересланное сообщение ---\nОт: \(orig.from)\n\n\(orig.textBody)"
                    attachments = orig.attachments
                } else {
                    to = orig.from
                    subject = orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)"
                    bodyText = initialBody + "\n\n> " + orig.textBody.replacingOccurrences(of: "\n", with: "\n> ")
                }
            }
        }
    }

    private func pickAttachments() {
        let p = NSOpenPanel()
        p.title = "Прикрепить файлы к письму"
        p.canChooseFiles = true
        p.allowsMultipleSelection = true
        if p.runModal() == .OK {
            for u in p.urls {
                guard let data = try? Data(contentsOf: u) else { continue }
                let ext = u.pathExtension.lowercased()
                let mime = UTType(filenameExtension: ext)?.preferredMIMEType ?? "application/octet-stream"
                attachments.append(MailAttachment(
                    filename: u.lastPathComponent,
                    mimeType: mime,
                    sizeBytes: data.count,
                    dataBase64: data.base64EncodedString()
                ))
            }
        }
    }

    private func saveAndClose(mailbox: MailboxKind) {
        let acc = MailStore.shared.accounts.first(where: { $0.id == selectedAccountId }) ?? MailStore.shared.accounts.first
        if let draft = editingDraft {
            MailStore.shared.messages.removeAll { $0.id == draft.id }
        }
        let msg = MailMessage(
            id: UUID().uuidString,
            accountId: acc?.id ?? "local",
            mailbox: mailbox,
            uid: nil,
            messageId: "<\(UUID().uuidString)@eml42.off42>",
            inReplyTo: replyTo?.messageId,
            from: acc?.email ?? "me@local.off42",
            to: to,
            cc: cc,
            subject: subject.isEmpty ? "(Без темы)" : subject,
            dateISO: MailAppState.nowDateString(),
            textBody: bodyText,
            htmlBody: nil,
            attachments: attachments,
            isRead: true,
            isStarred: false
        )
        MailStore.shared.addMessage(msg)
        MailAppState.shared.syncFromStore()
        if mailbox == .outbox && !MailStore.shared.accounts.isEmpty { MailAppState.shared.syncAll() }
        dismiss()
    }
}

// MARK: - Window Controller Wrapper

final class MailWindowController: NSWindowController {
    init() {
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1260, height: 780),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "EML42"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 960, height: 600)
        win.contentViewController = NSHostingController(rootView: MailRootView())
        win.center()
        super.init(window: win)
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
    @objc func composeAction() { MailAppState.shared.composeContext = .init(replyTo: nil, forward: false) }
    @objc func openEMLAction() {
        let p = NSOpenPanel(); p.allowedContentTypes = [UTType(filenameExtension: "eml") ?? .data]
        if p.runModal() == .OK, let u = p.url { openEMLFile(u) }
    }
    @objc func addAccountAction() { MailAppState.shared.showAddAccountSheet = true }
    @objc func syncAllAction() { MailAppState.shared.syncAll() }
}
