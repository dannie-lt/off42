import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// MARK: - Observable Mail State

final class MailAppState: ObservableObject {
    static let shared = MailAppState()

    @Published var accounts: [MailAccount] = []
    @Published var messages: [MailMessage] = []
    @Published var selectedMailbox: MailboxKind = .inbox
    @Published var selectedMessageId: String? = nil
    @Published var searchText = ""
    @Published var unreadOnly = false
    @Published var isSyncing = false
    @Published var statusText = "Офлайн-кэш готов"
    @Published var showAddAccountSheet = false
    @Published var composeContext: ComposeContext? = nil

    struct ComposeContext: Identifiable {
        let id = UUID()
        let replyTo: MailMessage?
        let forward: Bool
    }

    init() { syncFromStore() }

    func syncFromStore() {
        accounts = MailStore.shared.accounts
        messages = MailStore.shared.messages
        if selectedMessageId == nil { selectedMessageId = visibleMessages.first?.id }
    }

    var visibleMessages: [MailMessage] {
        MailStore.shared.messages(in: selectedMailbox, query: searchText, unreadOnly: unreadOnly)
    }

    var selectedMessage: MailMessage? {
        messages.first(where: { $0.id == selectedMessageId }) ?? visibleMessages.first
    }

    func markRead(_ msg: MailMessage) {
        if !msg.isRead, let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) {
            MailStore.shared.messages[i].isRead = true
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
        syncFromStore()
        statusText = "Аккаунт \(acc.email) удалён"
    }

    func syncAll() {
        guard !MailStore.shared.accounts.isEmpty else { showAddAccountSheet = true; return }
        isSyncing = true
        statusText = "Синхронизация IMAP…"
        let accs = MailStore.shared.accounts
        Task {
            var imported = 0, sent = 0
            var errMsg: String?
            let outbox = await MainActor.run { MailStore.shared.messages(in: .outbox) }
            for msg in outbox {
                if let acc = accs.first(where: { $0.id == msg.accountId }) ?? accs.first,
                   let pwd = MailKeychain.loadPassword(accountId: acc.id) {
                    do {
                        try await SMTPSender.send(message: msg, account: acc, password: pwd)
                        sent += 1
                        await MainActor.run {
                            if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) { MailStore.shared.messages[i].mailbox = .sent }
                        }
                    } catch { errMsg = error.localizedDescription }
                }
            }
            for acc in accs {
                guard let pwd = MailKeychain.loadPassword(accountId: acc.id) else { continue }
                do {
                    let fetched = try await IMAPSync.syncInbox(account: acc, password: pwd, limit: 25)
                    await MainActor.run {
                        for m in fetched {
                            let c = MailStore.shared.messages.count
                            MailStore.shared.addMessage(m)
                            if MailStore.shared.messages.count > c { imported += 1 }
                        }
                    }
                } catch { errMsg = error.localizedDescription }
            }
            await MainActor.run {
                MailStore.shared.save()
                self.isSyncing = false
                self.statusText = errMsg ?? "Синхронизировано (+\(imported), отпр. \(sent))"
                self.syncFromStore()
            }
        }
    }
}

// MARK: - Safe HTML Reader

private struct MailHTMLView: NSViewRepresentable {
    let html: String

    final class Coordinator {
        var lastHTML: String = ""
    }

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.defaultWebpagePreferences.allowsContentJavaScript = false
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.setValue(false, forKey: "drawsBackground")
        return wv
    }
    func updateNSView(_ nsView: WKWebView, context: Context) {
        guard context.coordinator.lastHTML != html else { return }
        context.coordinator.lastHTML = html
        nsView.loadHTMLString(html, baseURL: nil)
    }
}

// MARK: - Spark / Apple Mail Quality SwiftUI Root View

struct MailRootView: View {
    @ObservedObject var state = MailAppState.shared
    @State private var hoveredMsgId: String? = nil

    private let accent = Color(red: 0.11, green: 0.31, blue: 0.85)

    var body: some View {
        NavigationSplitView {
            List(selection: $state.selectedMailbox) {
                Section("ЯЩИКИ") {
                    ForEach(MailboxKind.allCases, id: \.self) { box in
                        HStack {
                            Label(box.title, systemImage: box.symbol)
                                .foregroundStyle(box == .starred ? Color.orange : accent)
                            Spacer()
                            let unread = MailStore.shared.unreadCount(in: box)
                            if unread > 0 {
                                Text("\(unread)")
                                    .font(.system(size: 11, weight: .bold))
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 2)
                                    .background(accent.opacity(0.15), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                                    .foregroundStyle(accent)
                            }
                        }
                        .tag(box)
                    }
                }
                Section("АККАУНТЫ") {
                    if state.accounts.isEmpty {
                        Button("+ Подключить почту…") { state.showAddAccountSheet = true }
                            .buttonStyle(.plain)
                            .foregroundStyle(accent)
                    } else {
                        ForEach(state.accounts, id: \.id) { acc in
                            HStack(spacing: 6) {
                                Label(acc.email, systemImage: "at").font(.caption).lineLimit(1)
                                Spacer()
                                Button {
                                    state.removeAccount(acc)
                                } label: {
                                    Image(systemName: "xmark").font(.system(size: 10)).foregroundStyle(.secondary)
                                }
                                .buttonStyle(.plain)
                                .help("Удалить аккаунт")
                            }
                            .contextMenu {
                                Button("Удалить аккаунт", role: .destructive) { state.removeAccount(acc) }
                            }
                        }
                        Button("+ Добавить ещё…") { state.showAddAccountSheet = true }
                            .buttonStyle(.plain)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                    }
                }
            }
            .listStyle(.sidebar)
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
            .navigationSplitViewColumnWidth(min: 200, ideal: 225, max: 270)
        } content: {
            VStack(spacing: 0) {
                HStack {
                    Toggle("Непрочитанные", isOn: $state.unreadOnly)
                        .toggleStyle(.button)
                        .controlSize(.small)
                    Spacer()
                    Text("\(state.visibleMessages.count) писем")
                        .font(.caption).foregroundStyle(.secondary)
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(.bar)

                Divider()

                List(selection: $state.selectedMessageId) {
                    ForEach(state.visibleMessages, id: \.id) { msg in
                        messageRow(msg).tag(msg.id)
                    }
                }
                .listStyle(.inset)
                .onChange(of: state.selectedMessageId) { _, newId in
                    if let id = newId, let m = state.messages.first(where: { $0.id == id }) {
                        state.markRead(m)
                    }
                }
            }
            .searchable(text: $state.searchText, prompt: "Поиск писем…")
            .navigationSplitViewColumnWidth(min: 300, ideal: 340, max: 430)
        } detail: {
            if let msg = state.selectedMessage {
                readingPane(msg)
            } else {
                ContentUnavailableView("Выберите письмо", systemImage: "envelope.open", description: Text("Нажмите ⌘N чтобы написать новое письмо или подключите свой ящик."))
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
                if let msg = state.selectedMessage {
                    OFF42ToolbarIconButton(glyph: .reply, helpText: "Ответить") {
                        state.composeContext = .init(replyTo: msg, forward: false)
                    }
                    OFF42ToolbarIconButton(glyph: .forward, helpText: "Переслать") {
                        state.composeContext = .init(replyTo: msg, forward: true)
                    }
                    OFF42ToolbarIconButton(glyph: .archive, helpText: "В архив") {
                        state.move(msg, to: .archive)
                    }
                    OFF42ToolbarIconButton(glyph: .trash, helpText: "Удалить", tint: .red) {
                        state.move(msg, to: .trash)
                    }
                }
            }
        }
        .sheet(isPresented: $state.showAddAccountSheet) { AddAccountSheet() }
        .sheet(item: $state.composeContext) { ctx in ComposeSheet(replyTo: ctx.replyTo, forward: ctx.forward) }
    }

    @ViewBuilder
    private func messageRow(_ msg: MailMessage) -> some View {
        HStack(alignment: .top, spacing: 10) {
            Circle()
                .fill(accent.opacity(0.85))
                .frame(width: 30, height: 30)
                .overlay(Text(String(msg.senderDisplayName.prefix(2)).uppercased()).font(.system(size: 11, weight: .semibold)).foregroundStyle(.white))

            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 5) {
                    if !msg.isRead { Circle().fill(accent).frame(width: 7, height: 7) }
                    Text(msg.senderDisplayName)
                        .font(.system(size: 13.5, weight: msg.isRead ? .medium : .bold))
                        .lineLimit(1)
                    Spacer()
                    if hoveredMsgId == msg.id {
                        Button { state.toggleStar(msg) } label: { Image(systemName: msg.isStarred ? "star.fill" : "star").foregroundStyle(.orange) }.buttonStyle(.plain)
                        Button { state.move(msg, to: .archive) } label: { Image(systemName: "archivebox") }.buttonStyle(.plain)
                        Button { state.move(msg, to: .trash) } label: { Image(systemName: "trash").foregroundStyle(.red) }.buttonStyle(.plain)
                    } else if msg.isStarred {
                        Image(systemName: "star.fill").font(.caption).foregroundStyle(.orange)
                    }
                }
                Text(msg.subject)
                    .font(.system(size: 13, weight: .medium))
                    .lineLimit(1)
                Text(msg.snippet)
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 6)
        .onHover { inside in hoveredMsgId = inside ? msg.id : nil }
    }

    @ViewBuilder
    private func readingPane(_ msg: MailMessage) -> some View {
        VStack(spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                HStack(alignment: .top) {
                    Text(msg.subject).font(.system(size: 20, weight: .bold))
                    Spacer()
                    Button {
                        let slug = msg.senderDisplayName.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
                        let room = slug.isEmpty ? "mail-\(Int.random(in: 1000...9999))" : "call-\(String(slug.prefix(20)))"
                        if let u = URL(string: "com42://join/\(room)") { NSWorkspace.shared.open(u) }
                    } label: {
                        Label("Позвонить в COM42", systemImage: "video.fill")
                            .font(.caption.weight(.semibold))
                    }
                    .buttonStyle(.borderedProminent).tint(.indigo)
                }
                HStack {
                    Text("От: \(msg.from)").font(.subheadline).foregroundStyle(.secondary)
                    Spacer()
                    Text(msg.dateISO).font(.caption).foregroundStyle(.tertiary)
                }
                if !msg.attachments.isEmpty {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            ForEach(Array(msg.attachments.enumerated()), id: \.offset) { _, att in
                                Button { openAttachment(att) } label: {
                                    Label("\(att.filename) (\(max(1, att.sizeBytes / 1024)) КБ)", systemImage: "paperclip")
                                        .font(.caption)
                                }
                                .buttonStyle(.bordered)
                            }
                        }
                    }
                }
            }
            .padding(20)
            .background(Color(NSColor.controlBackgroundColor))

            Divider()

            MailHTMLView(html: wrappedHTML(for: msg))
        }
    }

    private func wrappedHTML(for msg: MailMessage) -> String {
        let body: String
        if let h = msg.htmlBody, !h.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { body = h }
        else {
            let esc = msg.textBody.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;").replacingOccurrences(of: ">", with: "&gt;").replacingOccurrences(of: "\n", with: "<br>")
            body = "<div style='font-size:14.5px;line-height:1.65;'>\(esc)</div>"
        }
        return "<!doctype html><html><head><meta charset='utf-8'><style>:root{color-scheme:light dark;}body{margin:22px 26px;font-family:-apple-system,sans-serif;color:#1d1d1f;background:transparent;}@media(prefers-color-scheme:dark){body{color:#f5f5f7;}a{color:#60a5fa;}}</style></head><body>\(body)</body></html>"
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
}

// MARK: - Sheets

private struct AddAccountSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var email = ""
    @State private var password = ""
    @State private var showAdvanced = false
    @State private var imapHost = ""
    @State private var smtpHost = ""
    @State private var testStatus = ""
    @State private var isTesting = false

    private var detected: (provider: String, imapHost: String, imapPort: UInt16, smtpHost: String, smtpPort: UInt16, helpURL: String?) {
        MailAccount.autoDetect(email: email)
    }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Быстрое подключение почты").font(.title3.bold())
            Text("Просто введите email — EML42 сам определит серверы IMAP/SMTP. Пароль хранится в macOS Keychain.")
                .font(.caption).foregroundStyle(.secondary)

            TextField("Ваш email (например: name@gmail.com или @yandex.ru)", text: $email)
                .textFieldStyle(.roundedBorder)
                .onChange(of: email) { _, val in
                    let d = MailAccount.autoDetect(email: val)
                    imapHost = d.imapHost
                    smtpHost = d.smtpHost
                }

            if email.contains("@") {
                HStack(spacing: 8) {
                    Image(systemName: "checkmark.seal.fill").foregroundStyle(.green)
                    Text("Определён: \(detected.provider) (\(imapHost.isEmpty ? detected.imapHost : imapHost))")
                        .font(.caption.weight(.medium))
                    Spacer()
                    if let help = detected.helpURL, let u = URL(string: help) {
                        Button("Получить пароль →") { NSWorkspace.shared.open(u) }
                            .buttonStyle(.link).font(.caption)
                    }
                }
            }

            SecureField("Пароль или пароль приложения", text: $password)
                .textFieldStyle(.roundedBorder)

            DisclosureGroup("Настройки серверов (автоматически)", isExpanded: $showAdvanced) {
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
                Button(isTesting ? "Проверка…" : "Проверить связь") {
                    testConnection()
                }
                .disabled(email.isEmpty || password.isEmpty || isTesting)
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Подключить") {
                    let e = email.trimmingCharacters(in: .whitespacesAndNewlines)
                    guard !e.isEmpty else { return }
                    let d = MailAccount.autoDetect(email: e)
                    var acc = MailAccount(id: "acc-\(e.lowercased())", displayName: e, email: e, provider: d.provider,
                                          imapHost: imapHost.isEmpty ? d.imapHost : imapHost, imapPort: d.imapPort,
                                          smtpHost: smtpHost.isEmpty ? d.smtpHost : smtpHost, smtpPort: d.smtpPort, username: e)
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
        .frame(width: 460)
    }

    private func testConnection() {
        isTesting = true
        testStatus = "Подключение к IMAP…"
        let e = email.trimmingCharacters(in: .whitespacesAndNewlines)
        let d = MailAccount.autoDetect(email: e)
        let acc = MailAccount(id: "test", displayName: e, email: e, provider: d.provider,
                              imapHost: imapHost.isEmpty ? d.imapHost : imapHost, imapPort: d.imapPort,
                              smtpHost: smtpHost.isEmpty ? d.smtpHost : smtpHost, smtpPort: d.smtpPort, username: e)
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

private struct ComposeSheet: View {
    @Environment(\.dismiss) var dismiss
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    let replyTo: MailMessage?
    let forward: Bool
    @State private var to = ""
    @State private var cc = ""
    @State private var subject = ""
    @State private var bodyText = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(replyTo == nil ? "Новое письмо" : (forward ? "Переслать" : "Ответить")).font(.title3.bold())
            HStack {
                TextField("Кому", text: $to).textFieldStyle(.roundedBorder)
                Menu("Контакты") {
                    ForEach(contactStore.contacts) { c in
                        Button("\(c.name) <\(c.email)>") { to = c.email.isEmpty ? c.name : c.email }
                    }
                    Divider()
                    Button("Импорт из Контактов macOS…") { contactStore.importFromMacOSContacts() }
                }
                .menuStyle(.borderlessButton)
                .frame(width: 90)
            }
            TextField("Копия (Cc)", text: $cc).textFieldStyle(.roundedBorder)
            TextField("Тема", text: $subject).textFieldStyle(.roundedBorder)
            TextEditor(text: $bodyText)
                .font(.system(size: 14))
                .frame(minHeight: 220)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.12), lineWidth: 1))
            HStack {
                Button("В черновики") { saveAndClose(mailbox: .drafts) }
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Отправить") { saveAndClose(mailbox: .outbox) }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.return, modifiers: .command)
            }
        }
        .padding(22)
        .frame(width: 600, height: 480)
        .onAppear {
            if let orig = replyTo {
                if forward {
                    subject = "Fwd: \(orig.subject)"
                    bodyText = "\n\n--- Пересланное сообщение ---\nОт: \(orig.from)\n\n\(orig.textBody)"
                } else {
                    to = orig.from
                    subject = orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)"
                    bodyText = "\n\n> " + orig.textBody.replacingOccurrences(of: "\n", with: "\n> ")
                }
            }
        }
    }

    private func saveAndClose(mailbox: MailboxKind) {
        let acc = MailStore.shared.accounts.first
        let msg = MailMessage(id: UUID().uuidString, accountId: acc?.id ?? "local", mailbox: mailbox, uid: nil,
            messageId: "<\(UUID().uuidString)@eml42.off42>", inReplyTo: replyTo?.messageId, from: acc?.email ?? "me@local.off42",
            to: to, cc: cc, subject: subject.isEmpty ? "(Без темы)" : subject,
            dateISO: DateFormatter.localizedString(from: Date(), dateStyle: .medium, timeStyle: .short),
            textBody: bodyText, htmlBody: nil, attachments: [], isRead: true, isStarred: false)
        MailStore.shared.addMessage(msg)
        MailAppState.shared.syncFromStore()
        if mailbox == .outbox && !MailStore.shared.accounts.isEmpty { MailAppState.shared.syncAll() }
        dismiss()
    }
}

// MARK: - Window Controller Wrapper

final class MailWindowController: NSWindowController {
    init() {
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1240, height: 760),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "EML42"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 880, height: 560)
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
