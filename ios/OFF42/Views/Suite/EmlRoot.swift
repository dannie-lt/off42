import SwiftUI
import UniformTypeIdentifiers

/// EML42 — mail (IMAP/SMTP, .eml) on iPhone and iPad in the Apple design system, as the Mac app: mailboxes · list ·
/// message. iPad: three columns (NavigationSplitView). iPhone: the same split view collapsed into a stack that opens on
/// Inbox (back goes to Mailboxes), with a bottom toolbar under the message.
struct EmlRoot: View {
    @StateObject private var state = EmlAppState.shared
    @StateObject private var contacts = EmlContactStore.shared
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.undoManager) private var undoManager
    @Environment(AppModel.self) private var model
    @State private var column: NavigationSplitViewColumn = .content
    @State private var visibility: NavigationSplitViewVisibility = .all

    /// In the combined OFF42 app the mail sits inside the app's own navigation stack: no split view of its own there
    /// (a split view inside a stack does not navigate); the list pushes the message, the title menu picks the mailbox.
    private var embedded: Bool { model.sections.count > 1 }

    var body: some View {
        Group {
            if embedded { embeddedBody } else { splitBody }
        }
        .tint(Theme.accent)
        .environment(\.emlPhone, sizeClass == .compact)
        .sheet(item: $state.compose) { ctx in EmlComposeView(state: state, contacts: contacts, ctx: ctx) }
        .sheet(isPresented: $state.showSettings) { EmlSettingsView(state: state, contacts: contacts) }
        .fileImporter(isPresented: $state.showEMLImporter, allowedContentTypes: EmlRoot.emlTypes, allowsMultipleSelection: true) { result in
            if case .success(let urls) = result, !urls.isEmpty { state.importMailFiles(urls) }
        }
        .overlay(alignment: .bottom) { toast }
        .background { EmlShortcuts(state: state) }
        .onAppear {
            state.isCompact = sizeClass == .compact
            state.undoManager = undoManager
            state.syncFromStore()
        }
        // .eml and .mbox files opened with the app ("Open in", Files): routed here by AppModel.open(url:).
        .onAppear { takeIncoming() }
        .onChange(of: model.suiteIncoming) { _, _ in takeIncoming() }
        .onChange(of: sizeClass) { _, new in
            state.isCompact = new == .compact
            state.syncFromStore()
        }
        .onChange(of: state.selectedMessageId) { _, id in
            state.quickReplyText = ""
            if let id, let m = state.messages.first(where: { $0.id == id }) { state.markRead(m) }
        }
        .onChange(of: state.searchText) { _, _ in state.syncFromStore() }
        .onChange(of: state.listFilter) { _, _ in state.syncFromStore() }
    }

    private func takeIncoming() {
        guard let url = model.takeIncoming(for: .mail) else { return }
        let ext = url.pathExtension.lowercased()
        guard url.isFileURL, ext == "eml" || ext == "mbox" else { return }
        if state.importMailFiles([url]) > 0, ext == "eml" { column = .detail }
    }

    private var splitBody: some View {
        NavigationSplitView(columnVisibility: $visibility, preferredCompactColumn: $column) {
            EmlSidebar(state: state)
                .navigationSplitViewColumnWidth(min: 220, ideal: 260, max: 320)
        } content: {
            listColumn
                .navigationSplitViewColumnWidth(min: 300, ideal: 360, max: 460)
        } detail: {
            NavigationStack { detailColumn }
        }
    }

    @ViewBuilder
    private var listColumn: some View {
        if state.showsContacts { EmlContactList(state: state, contacts: contacts) } else { EmlMessageList(state: state) }
    }

    @ViewBuilder
    private var detailColumn: some View {
        if state.showsContacts {
            if let id = state.selectedContactId, let c = contacts.contacts.first(where: { $0.id == id }) {
                EmlContactDetail(state: state, contacts: contacts, contact: c).id(c.id)
            } else {
                EmlEmptyDetail(state: state, contactsMode: true)
            }
        } else if let msg = state.selectedMessage {
            EmlReadingView(state: state, message: msg).id(msg.id)
        } else {
            EmlEmptyDetail(state: state, contactsMode: false)
        }
    }

    @ViewBuilder
    private var embeddedBody: some View {
        if sizeClass == .compact {
            listColumn
                .toolbarTitleMenu { EmlMailboxMenu(state: state) }
                .toolbar { ToolbarItem(placement: .topBarTrailing) { mailboxesButton } }
                .navigationDestination(item: $state.selectedMessageId) { id in
                    // A pushed screen covers the list and its overlay: the toast (Undo, Undo Send) goes on top of it too.
                    EmlPushedMessage(state: state, id: id).overlay(alignment: .bottom) { toast }
                }
                .navigationDestination(item: $state.selectedContactId) { id in
                    EmlPushedContact(state: state, contacts: contacts, id: id)
                }
        } else {
            HStack(spacing: 0) {
                listColumn.frame(width: 360)
                Divider()
                detailColumn.frame(maxWidth: .infinity).environment(\.emlInlineDetail, true)
            }
            .toolbarTitleMenu { EmlMailboxMenu(state: state) }
            .toolbar { ToolbarItem(placement: .topBarLeading) { mailboxesButton } }
        }
    }

    /// Mailboxes, accounts and contacts where there is no sidebar column (the combined app).
    private var mailboxesButton: some View {
        Menu { EmlMailboxMenu(state: state) } label: { KitIcon(name: "tray", side: 22).frame(width: 30, height: 30) }
            .accessibilityLabel(tr("eml_mailboxes"))
            .accessibilityIdentifier("eml-mailboxes-menu")
    }

    static var emlTypes: [UTType] {
        var types: [UTType] = [.emailMessage]
        if let eml = UTType(filenameExtension: "eml"), eml != .emailMessage { types.append(eml) }
        types.append(.emlMbox)
        return types
    }

    @ViewBuilder
    private var toast: some View {
        if let t = state.toast {
            KitToast(text: t.text, action: t.action, identifier: "eml-toast") {
                let perform = t.perform
                state.toast = nil
                perform?()
            }
            .frame(maxWidth: 520)
            // Above the bottom toolbar and the reply bar on iPhone; above the home indicator on iPad.
            .padding(.bottom, sizeClass == .compact ? 120 : 24)
            .transition(.move(edge: .bottom).combined(with: .opacity))
            .animation(.snappy, value: t.id)
        }
    }
}

// MARK: - Keyboard shortcuts (iPad with a keyboard: the Mac's)

private struct EmlShortcuts: View {
    @ObservedObject var state: EmlAppState

    var body: some View {
        ZStack {
            Button(tr("eml_compose")) { state.compose = EmlComposeContext() }.keyboardShortcut("n", modifiers: .command)
            Button(tr("eml_get_new_mail")) { state.syncAll() }.keyboardShortcut("n", modifiers: [.command, .shift])
            Button(tr("eml_move_to_archive")) { state.archiveSelected() }.keyboardShortcut("a", modifiers: [.command, .control])
            Button(tr("eml_delete")) { state.deleteSelected() }.keyboardShortcut(.delete, modifiers: .command)
            Button(tr("eml_reply")) {
                if let m = state.selectedMessage { state.compose = EmlComposeContext(replyTo: m, initialBody: state.quickReplyText) }
            }.keyboardShortcut("r", modifiers: .command)
            Button(tr("eml_reply_all")) {
                if let m = state.selectedMessage { state.compose = EmlComposeContext(replyTo: m, replyAll: true) }
            }.keyboardShortcut("r", modifiers: [.command, .shift])
            Button(tr("eml_forward")) {
                if let m = state.selectedMessage { state.compose = EmlComposeContext(replyTo: m, forward: true) }
            }.keyboardShortcut("f", modifiers: [.command, .shift])
            Button(tr("eml_mark_important")) { if let m = state.selectedMessage { state.toggleStar(m) } }
                .keyboardShortcut("l", modifiers: [.command, .shift])
            Button(tr("eml_mark_unread")) { if let m = state.selectedMessage { state.markRead(m, read: !m.isRead) } }
                .keyboardShortcut("u", modifiers: [.command, .shift])
            Button(tr("eml_import_mail")) { state.showEMLImporter = true }.keyboardShortcut("o", modifiers: .command)
            Button(tr("eml_settings")) { state.showSettings = true }.keyboardShortcut(",", modifiers: .command)
        }
        .opacity(0)
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
    }
}

/// A message pushed onto the combined app's stack. The destination closure is not re-run when the store changes, so
/// this view observes the state and looks the message up itself (read/Important changes show at once).
struct EmlPushedMessage: View {
    @ObservedObject var state: EmlAppState
    let id: String

    var body: some View {
        if let msg = state.messages.first(where: { $0.id == id }) { EmlReadingView(state: state, message: msg).id(id) }
    }
}

struct EmlPushedContact: View {
    @ObservedObject var state: EmlAppState
    @ObservedObject var contacts: EmlContactStore
    let id: String

    var body: some View {
        if let c = contacts.contacts.first(where: { $0.id == id }) { EmlContactDetail(state: state, contacts: contacts, contact: c) }
    }
}

/// The mailboxes as a menu (the title menu of the list where there is no sidebar column).
struct EmlMailboxMenu: View {
    @ObservedObject var state: EmlAppState

    var body: some View {
        ForEach(state.sidebarBoxes, id: \.self) { box in
            Button { state.select(.box(box)) } label: { Label(box.title, suite: box.icon) }
        }
        ForEach(state.accounts) { acc in
            Button { state.select(.account(acc.id)) } label: { Label(acc.displayName.isEmpty ? acc.email : acc.displayName, suite: "envelope") }
        }
        Button { state.select(.contacts) } label: { Label(tr("eml_contacts"), suite: "person") }
        Divider()
        Button { state.syncAll() } label: { Label(tr("eml_get_new_mail"), suite: "refresh") }
        Button { state.showEMLImporter = true } label: { Label(tr("eml_import_mail"), suite: "open") }
        Button { state.showSettings = true } label: { Label(tr("eml_settings"), suite: "settings") }
    }
}

// MARK: - Sidebar: mailboxes, accounts, contacts

struct EmlSidebar: View {
    @ObservedObject var state: EmlAppState
    @Environment(\.emlPhone) private var phone

    var body: some View {
        List(selection: Binding(get: { state.sidebar }, set: { state.select($0) })) {
            Section {
                ForEach(state.sidebarBoxes, id: \.self) { box in
                    row(icon: box.icon, title: box.title, count: state.unreadCount(box), item: .box(box))
                        .tag(EmlSidebarItem.box(box))
                        .accessibilityIdentifier("eml-box-\(box.rawValue)")
                }
            }
            if !state.accounts.isEmpty {
                Section(tr("eml_mailboxes")) {
                    ForEach(state.accounts) { acc in
                        HStack(spacing: 12) {
                            Circle().fill(emlAvatarColor(for: acc.email)).frame(width: 9, height: 9).frame(width: 24)
                            Text(acc.displayName.isEmpty ? acc.email : acc.displayName).lineLimit(1)
                            Spacer()
                            count(state.unreadCount(account: acc.id))
                        }
                        .tag(EmlSidebarItem.account(acc.id))
                        .accessibilityIdentifier("eml-account-\(acc.email)")
                    }
                }
            }
            Section {
                row(icon: "person", title: tr("eml_contacts"), count: 0, item: .contacts)
                    .tag(EmlSidebarItem.contacts)
                    .accessibilityIdentifier("eml-box-contacts")
            }
        }
        .listStyle(.sidebar)
        .navigationTitle(tr("section_mail"))
        .toolbar {
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    Button { state.compose = EmlComposeContext() } label: { Label(tr("eml_new_message"), suite: "rename") }
                    Button { state.syncAll() } label: { Label(tr("eml_get_new_mail"), suite: "refresh") }
                    Button { state.showEMLImporter = true } label: { Label(tr("eml_import_mail"), suite: "open") }
                    Divider()
                    Button { state.showSettings = true } label: { Label(tr("eml_settings"), suite: "settings") }
                } label: {
                    KitIcon(name: "dotsH", side: 22)
                }
                .accessibilityLabel(tr("mob_more"))
                .accessibilityIdentifier("eml-sidebar-more")
            }
        }
        .safeAreaInset(edge: .bottom) { syncFooter }
    }

    private func row(icon: String, title: String, count n: Int, item: EmlSidebarItem) -> some View {
        // The selected row of the iPad sidebar is filled with the accent: its icon turns white with the text.
        let selected = !phone && state.sidebar == item
        return HStack(spacing: 12) {
            KitIcon(name: icon, side: 22).foregroundStyle(selected ? Color.white : Theme.accent).frame(width: 24)
            Text(title).lineLimit(1)
            Spacer()
            count(n)
        }
    }

    @ViewBuilder
    private func count(_ n: Int) -> some View {
        if n > 0 { Text(verbatim: "\(n)").font(.subheadline.monospacedDigit()).foregroundStyle(.secondary) }
    }

    /// The Mac's sync line: a status dot and "Updated just now"; tapping it gets new mail (or connects a mailbox).
    private var syncFooter: some View {
        Button { if !state.isSyncing { state.syncAll() } } label: {
            HStack(spacing: 8) {
                if state.isSyncing {
                    ProgressView().controlSize(.mini)
                } else {
                    Circle().fill(state.errorText != nil ? Color.orange : (state.lastSync == nil ? Theme.dim : Color.green))
                        .frame(width: 8, height: 8)
                }
                Text(state.syncLine).lineLimit(1)
                Spacer(minLength: 0)
            }
            .font(.footnote)
            .foregroundStyle(Theme.sub)
            .padding(.horizontal, 20).padding(.vertical, 10)
            .frame(maxWidth: .infinity)
            .background(.bar)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("eml-sync")
    }
}

// MARK: - Message list

struct EmlMessageList: View {
    @ObservedObject var state: EmlAppState
    @Environment(\.emlPhone) private var phone
    /// Select mode: several messages are picked for Export (.mbox), Archive or Delete.
    @State private var selecting = false
    @State private var picked = Set<String>()
    @State private var exportURL: URL? = nil
    @State private var exporting = false
    @State private var dropTargeted = false

    var body: some View {
        let list = state.visibleMessages
        Group {
            if selecting {
                List(selection: $picked) { rows(list) }
                    .environment(\.editMode, .constant(.active))
            } else {
                List(selection: $state.selectedMessageId) { rows(list) }
            }
        }
        .listStyle(.plain)
        .accessibilityIdentifier("eml-list")
        .overlay { if list.isEmpty { emptyList } }
        .overlay {
            if dropTargeted {
                RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous)
                    .strokeBorder(Theme.accent, style: StrokeStyle(lineWidth: 2, dash: [6, 4]))
                    .padding(8)
                    .allowsHitTesting(false)
            }
        }
        // iPad: .eml and .mbox files dragged in from Files or another app are imported.
        .dropDestination(for: EmlDroppedFile.self) { files, _ in
            state.importMailFiles(files.map(\.url)) > 0
        } isTargeted: { dropTargeted = $0 }
        .fileExporter(isPresented: $exporting, document: exportURL.flatMap { try? Data(contentsOf: $0) }.map(EmlExportFile.init(data:)),
                      contentType: .emlMbox, defaultFilename: exportURL?.deletingPathExtension().lastPathComponent ?? "Mail") { result in
            if case .success = result { state.show(EmlToast(text: tr("eml_saved_to_files"))) }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            VStack(alignment: .leading, spacing: 8) {
                Text(state.listSubtitle).font(.footnote).foregroundStyle(Theme.sub).accessibilityIdentifier("eml-list-subtitle")
                EmlTabSwitch(selection: $state.listFilter).frame(maxWidth: 420, alignment: .leading)
            }
            .padding(.horizontal, 16).padding(.top, 2).padding(.bottom, 8)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.bar)
        }
        .searchable(text: $state.searchText, prompt: tr("eml_search_mail"))
        .refreshable { await state.syncAllNow() }
        .navigationTitle(selecting ? tr("eml_selected_n", picked.count) : state.listTitle)
        .navigationBarTitleDisplayMode(phone ? .large : .inline)
        .toolbar {
            if selecting {
                ToolbarItem(placement: .topBarTrailing) {
                    Button(tr("done")) { endSelecting() }.accessibilityIdentifier("eml-select-done")
                }
                ToolbarItemGroup(placement: .bottomBar) { selectionActions }
            } else if phone {
                ToolbarItem(placement: .topBarTrailing) { listMenu }
                ToolbarItem(placement: .bottomBar) { Spacer() }
                if #available(iOS 26.0, *) {
                    // Status text, not a button: no glass behind it.
                    ToolbarItem(placement: .bottomBar) { statusLine }.sharedBackgroundVisibility(.hidden)
                } else {
                    ToolbarItem(placement: .bottomBar) { statusLine }
                }
                ToolbarItem(placement: .bottomBar) { Spacer() }
                ToolbarItem(placement: .bottomBar) { composeButton }
            } else {
                ToolbarItem(placement: .topBarTrailing) { listMenu }
                ToolbarItem(placement: .topBarTrailing) { composeButton }
            }
        }
        .onChange(of: state.sidebar) { _, _ in endSelecting() }
    }

    private func endSelecting() {
        selecting = false
        picked = []
    }

    private var pickedMessages: [EmlMessage] { state.visibleMessages.filter { picked.contains($0.id) } }

    /// The list menu: select messages, export the mailbox as .mbox (share or Save to Files), import mail files.
    private var listMenu: some View {
        Menu {
            Button { selecting = true } label: { Label(tr("eml_select_messages"), suite: "check") }
                .accessibilityIdentifier("eml-select")
            if !state.visibleMessages.isEmpty, let url = state.mboxFile(for: state.visibleMessages, name: state.listTitle) {
                ShareLink(item: url) { Label(tr("eml_export_mbox"), suite: "share") }
                    .accessibilityIdentifier("eml-export-mbox")
                Button { exportURL = url; exporting = true } label: { Label(tr("eml_save_mbox_files"), suite: "download") }
                    .accessibilityIdentifier("eml-save-mbox")
            }
            Divider()
            Button { state.showEMLImporter = true } label: { Label(tr("eml_import_mail"), suite: "open") }
                .accessibilityIdentifier("eml-import")
        } label: { KitIcon(name: "dotsH", side: 22).frame(width: 30, height: 30) }
        .accessibilityLabel(tr("mob_more"))
        .accessibilityIdentifier("eml-list-more")
    }

    @ViewBuilder
    private var selectionActions: some View {
        let msgs = pickedMessages
        if !msgs.isEmpty, let url = state.mboxFile(for: msgs, name: tr("eml_selected_mbox_name")) {
            ShareLink(item: url) { KitIcon(name: "share", side: 22) }
                .accessibilityLabel(tr("eml_export_mbox"))
                .accessibilityIdentifier("eml-selection-export")
        } else {
            Button {} label: { KitIcon(name: "share", side: 22) }.disabled(true)
                .accessibilityLabel(tr("eml_export_mbox"))
                .accessibilityIdentifier("eml-selection-export")
        }
        Spacer()
        Button { msgs.forEach { state.move($0, to: .archive) }; endSelecting() } label: { KitIcon(name: "archive", side: 22) }
            .disabled(msgs.isEmpty)
            .accessibilityLabel(tr("eml_archive"))
            .accessibilityIdentifier("eml-selection-archive")
        Spacer()
        Button(role: .destructive) { msgs.forEach { state.move($0, to: .trash) }; endSelecting() } label: { KitIcon(name: "trash", side: 22) }
            .disabled(msgs.isEmpty)
            .accessibilityLabel(tr("eml_delete"))
            .accessibilityIdentifier("eml-selection-delete")
    }

    @ViewBuilder
    private func rows(_ list: [EmlMessage]) -> some View {
            if let err = state.errorText { errorRow(err) }
            ForEach(list) { msg in
                EmlMessageRow(message: msg)
                    .tag(msg.id)
                    .accessibilityIdentifier("eml-row-\(msg.id)")
                    .swipeActions(edge: .leading, allowsFullSwipe: true) {
                        Button { state.markRead(msg, read: !msg.isRead) } label: {
                            Label(msg.isRead ? tr("eml_unread_short") : tr("eml_read_short"), suite: "envelope")
                        }
                        .tint(Theme.accent)
                    }
                    .swipeActions(edge: .trailing, allowsFullSwipe: true) {
                        Button(role: .destructive) { state.move(msg, to: .trash) } label: { Label(tr("eml_delete"), suite: "trash") }
                            .accessibilityIdentifier("eml-swipe-delete")
                        if msg.mailbox != .archive {
                            Button { state.move(msg, to: .archive) } label: { Label(tr("eml_archive"), suite: "archive") }
                                .tint(.indigo)
                        }
                        Button { state.toggleStar(msg) } label: {
                            Label(msg.isStarred ? tr("eml_unflag_short") : tr("eml_flag_short"), suite: "star")
                        }
                        .tint(.orange)
                    }
                    .contextMenu { EmlMessageMenu(state: state, message: msg) }
            }
    }

    private var statusLine: some View {
        Text(state.syncLine).font(.caption).foregroundStyle(Theme.sub).lineLimit(1).accessibilityIdentifier("eml-status")
    }

    private var composeButton: some View {
        Button { state.compose = EmlComposeContext() } label: { KitIcon(name: "rename", side: 22) }
            .accessibilityLabel(tr("eml_compose"))
            .accessibilityIdentifier("eml-compose")
    }

    private var emptyList: some View {
        VStack(spacing: 10) {
            KitIcon(name: state.searchText.isEmpty ? state.selectedMailbox.icon : "search", side: 34).foregroundStyle(Theme.dim)
            Text(state.searchText.isEmpty ? tr("eml_no_messages") : tr("eml_nothing_found"))
                .font(.headline).foregroundStyle(Theme.sub)
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("eml-empty-list")
    }

    private func errorRow(_ text: String) -> some View {
        HStack(alignment: .top, spacing: 10) {
            KitIcon(name: "warn", side: 18).foregroundStyle(.orange)
            Text(text).font(.footnote).lineLimit(3)
            Spacer(minLength: 0)
            Button(tr("eml_try_again")) { state.errorText = nil; state.syncAll() }.font(.footnote.weight(.semibold))
        }
        .padding(12)
        .background(Color.orange.opacity(0.12), in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .listRowSeparator(.hidden)
        .swipeActions { Button(tr("eml_dismiss")) { state.errorText = nil } }
        .accessibilityIdentifier("eml-error")
    }
}

/// One message in the list: avatar with the unread dot, sender, time, subject, two lines of text.
struct EmlMessageRow: View {
    let message: EmlMessage

    var body: some View {
        HStack(alignment: .top, spacing: 12) {
            EmlAvatar(name: message.senderDisplayName, side: 40)
                .overlay(alignment: .topLeading) {
                    if !message.isRead {
                        Circle().fill(Theme.accent).frame(width: 10, height: 10)
                            .overlay(Circle().strokeBorder(Theme.background, lineWidth: 2))
                            .offset(x: -3, y: -2)
                    }
                }
            VStack(alignment: .leading, spacing: 2) {
                HStack(spacing: 6) {
                    Text(message.senderDisplayName)
                        .font(.body.weight(message.isRead ? .regular : .semibold))
                        .lineLimit(1)
                    Spacer(minLength: 4)
                    if !message.attachments.isEmpty { KitIcon(name: "attach", side: 14).foregroundStyle(Theme.sub) }
                    if message.isStarred { Image(suite: "star", side: 14, solid: true).foregroundStyle(.orange) }
                    Text(EmlDates.short(message.dateISO)).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1)
                }
                Text(message.subject)
                    .font(.subheadline.weight(message.isRead ? .regular : .semibold))
                    .lineLimit(1)
                Text(message.snippet)
                    .font(.subheadline)
                    .foregroundStyle(Theme.sub)
                    .lineLimit(2)
            }
        }
        .padding(.vertical, 4)
        .accessibilityElement(children: .combine)
        .accessibilityLabel([message.isRead ? nil : tr("eml_filter_unread"), message.senderDisplayName, message.subject,
                             EmlDates.short(message.dateISO), message.attachments.isEmpty ? nil : tr("eml_filter_attachments")]
            .compactMap { $0 }.joined(separator: ", "))
    }
}

/// The message commands of the list's context menu and the reader's More menu.
struct EmlMessageMenu: View {
    @ObservedObject var state: EmlAppState
    let message: EmlMessage

    var body: some View {
        Button { state.compose = EmlComposeContext(replyTo: message) } label: { Label(tr("eml_reply"), suite: "arrowshape.turn.up.backward") }
        Button { state.compose = EmlComposeContext(replyTo: message, replyAll: true) } label: { Label(tr("eml_reply_all"), suite: "arrowshape.turn.up.backward.2") }
        Button { state.compose = EmlComposeContext(replyTo: message, forward: true) } label: { Label(tr("eml_forward"), suite: "arrowshape.turn.up.forward") }
        Divider()
        Button { state.markRead(message, read: !message.isRead) } label: {
            Label(message.isRead ? tr("eml_mark_unread") : tr("eml_mark_read"), suite: "envelope")
        }
        Button { state.toggleStar(message) } label: {
            Label(message.isStarred ? tr("eml_remove_important") : tr("eml_mark_important"), suite: "star")
        }
        Divider()
        if message.mailbox != .archive {
            Button { state.move(message, to: .archive) } label: { Label(tr("eml_move_to_archive"), suite: "archive") }
        }
        Button(role: .destructive) { state.move(message, to: .trash) } label: { Label(tr("eml_delete"), suite: "trash") }
    }
}

// MARK: - Nothing selected

struct EmlEmptyDetail: View {
    @ObservedObject var state: EmlAppState
    let contactsMode: Bool

    var body: some View {
        VStack(spacing: 20) {
            if contactsMode {
                Text(tr("eml_contacts")).font(.title3.weight(.semibold))
                Text(tr("eml_contacts_one_book")).font(.subheadline).foregroundStyle(Theme.sub).multilineTextAlignment(.center)
            } else {
                Text(state.accounts.isEmpty ? tr("eml_connect_your_mail") : tr("eml_no_message_selected"))
                    .font(.title3.weight(.semibold))
                    .multilineTextAlignment(.center)
                HStack(spacing: 12) {
                    action(tr("eml_new_message"), icon: "rename", id: "eml-empty-compose") { state.compose = EmlComposeContext() }
                    action(tr("eml_connect_mailbox"), icon: "envelope", id: "eml-empty-connect") {
                        state.showAddAccount = true; state.showSettings = true
                    }
                    action(tr("eml_import_mail"), icon: "open", id: "eml-empty-open") { state.showEMLImporter = true }
                }
            }
        }
        .padding(24)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.background)
    }

    private func action(_ title: String, icon: String, id: String, _ perform: @escaping () -> Void) -> some View {
        Button(action: perform) {
            VStack(spacing: 8) {
                KitIcon(name: icon, side: 26).foregroundStyle(Theme.accent)
                Text(title).font(.footnote.weight(.medium)).multilineTextAlignment(.center).lineLimit(2).minimumScaleFactor(0.8)
            }
            .padding(10)
            .frame(width: 128, height: 96)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
    }
}
