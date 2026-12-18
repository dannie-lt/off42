import AppKit
import UniformTypeIdentifiers
import WebKit

private extension NSColor {
    static let emlAccent = NSColor(srgbRed: 0x1D / 255.0, green: 0x4E / 255.0, blue: 0xD8 / 255.0, alpha: 1)
}

private func makeMailAvatar(name: String, size: CGFloat = 34) -> NSView {
    let v = NSView()
    v.wantsLayer = true
    let palette: [NSColor] = [
        NSColor(srgbRed: 0.11, green: 0.31, blue: 0.85, alpha: 1),
        NSColor(srgbRed: 0.05, green: 0.58, blue: 0.42, alpha: 1),
        NSColor(srgbRed: 0.48, green: 0.23, blue: 0.93, alpha: 1),
        NSColor(srgbRed: 0.88, green: 0.24, blue: 0.36, alpha: 1),
        NSColor(srgbRed: 0.85, green: 0.47, blue: 0.02, alpha: 1),
    ]
    let hash = abs(name.unicodeScalars.reduce(0) { $0 &* 31 &+ Int($1.value) })
    v.layer?.backgroundColor = palette[hash % palette.count].cgColor
    v.layer?.cornerRadius = size / 2
    v.translatesAutoresizingMaskIntoConstraints = false
    v.widthAnchor.constraint(equalToConstant: size).isActive = true
    v.heightAnchor.constraint(equalToConstant: size).isActive = true
    let initials = String(name.split(separator: " ").prefix(2).compactMap(\.first)).uppercased()
    let lbl = NSTextField(labelWithString: initials.isEmpty ? "M" : initials)
    lbl.font = .systemFont(ofSize: size * 0.38, weight: .bold)
    lbl.textColor = .white
    lbl.translatesAutoresizingMaskIntoConstraints = false
    v.addSubview(lbl)
    NSLayoutConstraint.activate([
        lbl.centerXAnchor.constraint(equalTo: v.centerXAnchor),
        lbl.centerYAnchor.constraint(equalTo: v.centerYAnchor),
    ])
    return v
}

// MARK: - Main 3-Pane Mail Window Controller (Native macOS Unified Toolbar + SourceList)

final class MailWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    private let store = MailStore.shared
    private var selectedMailbox: MailboxKind = .inbox
    private var visibleMessages: [MailMessage] = []
    private var selectedMessage: MailMessage?
    private var unreadOnly = false
    private var isReloading = false

    private let splitVC = NSSplitViewController()
    private let sidebarTable = NSTableView()
    private let accountsLabel = NSTextField(wrappingLabelWithString: "")
    private let statusLabel = NSTextField(labelWithString: "Offline Ready")
    private let syncSpinner = NSProgressIndicator()

    private let searchField = NSSearchField()
    private let unreadFilterBtn = NSButton(title: "Unread", target: nil, action: nil)
    private let messageTable = NSTableView()

    private let subjectLabel = NSTextField(wrappingLabelWithString: "Select a message")
    private let metaLabel = NSTextField(wrappingLabelWithString: "")
    private let attachmentsStack = NSStackView()
    private let webView: WKWebView = {
        let cfg = WKWebViewConfiguration()
        cfg.defaultWebpagePreferences.allowsContentJavaScript = false
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.setValue(false, forKey: "drawsBackground")
        return wv
    }()

    private enum TB {
        static let compose = NSToolbarItem.Identifier("compose")
        static let sync = NSToolbarItem.Identifier("sync")
        static let openEml = NSToolbarItem.Identifier("openEml")
        static let reply = NSToolbarItem.Identifier("reply")
        static let forward = NSToolbarItem.Identifier("forward")
        static let star = NSToolbarItem.Identifier("star")
        static let archive = NSToolbarItem.Identifier("archive")
        static let trash = NSToolbarItem.Identifier("trash")
    }

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1220, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "EML42"
        win.subtitle = "Inbox"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 860, height: 540)
        win.center()
        super.init(window: win)
        win.delegate = self

        let tb = NSToolbar(identifier: "EML42Toolbar")
        tb.delegate = self
        tb.displayMode = .iconOnly
        win.toolbar = tb

        buildSplitLayout()
        win.contentViewController = splitVC
        reloadAll()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    // MARK: - NSToolbar

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.toggleSidebar, .sidebarTrackingSeparator, TB.compose, TB.sync, TB.openEml, .flexibleSpace, TB.reply, TB.forward, TB.star, TB.archive, TB.trash]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let item = NSToolbarItem(itemIdentifier: id)
        switch id {
        case TB.compose:
            item.label = "Compose"; item.toolTip = "New Message (⌘N)"
            item.image = NSImage(systemSymbolName: "square.and.pencil", accessibilityDescription: "Compose")
            item.target = self; item.action = #selector(composeAction)
        case TB.sync:
            item.label = "Sync"; item.toolTip = "Sync IMAP & Outbox (⌘R)"
            item.image = NSImage(systemSymbolName: "arrow.triangle.2.circlepath", accessibilityDescription: "Sync")
            item.target = self; item.action = #selector(syncAllAction)
        case TB.openEml:
            item.label = "Open .eml"; item.toolTip = "Open .eml file (⌘O)"
            item.image = NSImage(systemSymbolName: "envelope.open", accessibilityDescription: "Open .eml")
            item.target = self; item.action = #selector(openEMLAction)
        case TB.reply:
            item.label = "Reply"; item.toolTip = "Reply"
            item.image = NSImage(systemSymbolName: "arrowshape.turn.up.left", accessibilityDescription: "Reply")
            item.target = self; item.action = #selector(replyAction)
        case TB.forward:
            item.label = "Forward"; item.toolTip = "Forward"
            item.image = NSImage(systemSymbolName: "arrowshape.turn.up.right", accessibilityDescription: "Forward")
            item.target = self; item.action = #selector(forwardAction)
        case TB.star:
            item.label = "Star"; item.toolTip = "Toggle Star"
            item.image = NSImage(systemSymbolName: "star", accessibilityDescription: "Star")
            item.target = self; item.action = #selector(toggleStarAction)
        case TB.archive:
            item.label = "Archive"; item.toolTip = "Archive"
            item.image = NSImage(systemSymbolName: "archivebox", accessibilityDescription: "Archive")
            item.target = self; item.action = #selector(archiveAction)
        case TB.trash:
            item.label = "Delete"; item.toolTip = "Move to Trash"
            item.image = NSImage(systemSymbolName: "trash", accessibilityDescription: "Trash")
            item.target = self; item.action = #selector(deleteAction)
        default: return nil
        }
        return item
    }

    // MARK: - Split Layout

    private func buildSplitLayout() {
        // 1. Sidebar VC
        let sideVC = NSViewController()
        let sideView = NSView()
        sideVC.view = sideView

        let colBox = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("box"))
        colBox.width = 185
        sidebarTable.addTableColumn(colBox)
        sidebarTable.headerView = nil
        sidebarTable.style = .sourceList
        sidebarTable.rowHeight = 32
        sidebarTable.dataSource = self
        sidebarTable.delegate = self

        let sideScroll = NSScrollView()
        sideScroll.documentView = sidebarTable
        sideScroll.drawsBackground = false
        sideScroll.hasVerticalScroller = true
        sideScroll.translatesAutoresizingMaskIntoConstraints = false

        accountsLabel.font = .systemFont(ofSize: 11)
        accountsLabel.textColor = .secondaryLabelColor
        accountsLabel.translatesAutoresizingMaskIntoConstraints = false

        let addAccBtn = NSButton(title: "+ Add Account…", target: self, action: #selector(addAccountAction))
        addAccBtn.bezelStyle = .rounded
        addAccBtn.translatesAutoresizingMaskIntoConstraints = false

        syncSpinner.style = .spinning
        syncSpinner.controlSize = .small
        syncSpinner.isDisplayedWhenStopped = false
        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.textColor = .tertiaryLabelColor
        let statusRow = NSStackView(views: [syncSpinner, statusLabel])
        statusRow.orientation = .horizontal
        statusRow.spacing = 6
        statusRow.translatesAutoresizingMaskIntoConstraints = false

        sideView.addSubview(sideScroll)
        sideView.addSubview(accountsLabel)
        sideView.addSubview(addAccBtn)
        sideView.addSubview(statusRow)
        NSLayoutConstraint.activate([
            sideScroll.topAnchor.constraint(equalTo: sideView.topAnchor),
            sideScroll.leadingAnchor.constraint(equalTo: sideView.leadingAnchor),
            sideScroll.trailingAnchor.constraint(equalTo: sideView.trailingAnchor),
            sideScroll.bottomAnchor.constraint(equalTo: accountsLabel.topAnchor, constant: -8),
            accountsLabel.leadingAnchor.constraint(equalTo: sideView.leadingAnchor, constant: 14),
            accountsLabel.trailingAnchor.constraint(equalTo: sideView.trailingAnchor, constant: -14),
            accountsLabel.bottomAnchor.constraint(equalTo: addAccBtn.topAnchor, constant: -8),
            addAccBtn.leadingAnchor.constraint(equalTo: sideView.leadingAnchor, constant: 14),
            addAccBtn.trailingAnchor.constraint(equalTo: sideView.trailingAnchor, constant: -14),
            addAccBtn.bottomAnchor.constraint(equalTo: statusRow.topAnchor, constant: -8),
            statusRow.leadingAnchor.constraint(equalTo: sideView.leadingAnchor, constant: 14),
            statusRow.trailingAnchor.constraint(equalTo: sideView.trailingAnchor, constant: -14),
            statusRow.bottomAnchor.constraint(equalTo: sideView.bottomAnchor, constant: -12),
        ])

        // 2. Message List VC
        let listVC = NSViewController()
        let listView = NSView()
        listVC.view = listView

        searchField.placeholderString = "Search mail…"
        searchField.delegate = self
        unreadFilterBtn.setButtonType(.pushOnPushOff)
        unreadFilterBtn.bezelStyle = .rounded
        unreadFilterBtn.controlSize = .small
        unreadFilterBtn.target = self
        unreadFilterBtn.action = #selector(toggleUnreadFilter)
        let searchRow = NSStackView(views: [searchField, unreadFilterBtn])
        searchRow.orientation = .horizontal
        searchRow.spacing = 6
        searchRow.translatesAutoresizingMaskIntoConstraints = false

        let colMsg = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("msg"))
        colMsg.width = 310
        messageTable.addTableColumn(colMsg)
        messageTable.headerView = nil
        messageTable.rowHeight = 76
        messageTable.gridStyleMask = .solidHorizontalGridLineMask
        messageTable.gridColor = NSColor.separatorColor.withAlphaComponent(0.35)
        messageTable.dataSource = self
        messageTable.delegate = self

        let listScroll = NSScrollView()
        listScroll.documentView = messageTable
        listScroll.hasVerticalScroller = true
        listScroll.translatesAutoresizingMaskIntoConstraints = false

        listView.addSubview(searchRow)
        listView.addSubview(listScroll)
        NSLayoutConstraint.activate([
            searchRow.topAnchor.constraint(equalTo: listView.safeAreaLayoutGuide.topAnchor, constant: 10),
            searchRow.leadingAnchor.constraint(equalTo: listView.leadingAnchor, constant: 10),
            searchRow.trailingAnchor.constraint(equalTo: listView.trailingAnchor, constant: -10),
            listScroll.topAnchor.constraint(equalTo: searchRow.bottomAnchor, constant: 10),
            listScroll.leadingAnchor.constraint(equalTo: listView.leadingAnchor),
            listScroll.trailingAnchor.constraint(equalTo: listView.trailingAnchor),
            listScroll.bottomAnchor.constraint(equalTo: listView.bottomAnchor),
        ])

        // 3. Reading Pane VC
        let readVC = NSViewController()
        let readView = NSView()
        readVC.view = readView

        let headerCard = NSView()
        headerCard.wantsLayer = true
        headerCard.layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
        headerCard.translatesAutoresizingMaskIntoConstraints = false

        subjectLabel.font = .systemFont(ofSize: 19, weight: .bold)
        metaLabel.font = .systemFont(ofSize: 12.5)
        metaLabel.textColor = .secondaryLabelColor
        attachmentsStack.orientation = .horizontal
        attachmentsStack.spacing = 6
        attachmentsStack.alignment = .centerY

        let headerStack = NSStackView(views: [subjectLabel, metaLabel, attachmentsStack])
        headerStack.orientation = .vertical
        headerStack.alignment = .leading
        headerStack.spacing = 6
        headerStack.translatesAutoresizingMaskIntoConstraints = false
        headerCard.addSubview(headerStack)

        let sep = NSBox()
        sep.boxType = .separator
        sep.translatesAutoresizingMaskIntoConstraints = false

        webView.translatesAutoresizingMaskIntoConstraints = false

        readView.addSubview(headerCard)
        readView.addSubview(sep)
        readView.addSubview(webView)
        NSLayoutConstraint.activate([
            headerCard.topAnchor.constraint(equalTo: readView.safeAreaLayoutGuide.topAnchor),
            headerCard.leadingAnchor.constraint(equalTo: readView.leadingAnchor),
            headerCard.trailingAnchor.constraint(equalTo: readView.trailingAnchor),
            headerStack.topAnchor.constraint(equalTo: headerCard.topAnchor, constant: 16),
            headerStack.bottomAnchor.constraint(equalTo: headerCard.bottomAnchor, constant: -14),
            headerStack.leadingAnchor.constraint(equalTo: headerCard.leadingAnchor, constant: 22),
            headerStack.trailingAnchor.constraint(equalTo: headerCard.trailingAnchor, constant: -22),
            subjectLabel.widthAnchor.constraint(equalTo: headerStack.widthAnchor),
            metaLabel.widthAnchor.constraint(equalTo: headerStack.widthAnchor),

            sep.topAnchor.constraint(equalTo: headerCard.bottomAnchor),
            sep.leadingAnchor.constraint(equalTo: readView.leadingAnchor),
            sep.trailingAnchor.constraint(equalTo: readView.trailingAnchor),

            webView.topAnchor.constraint(equalTo: sep.bottomAnchor),
            webView.leadingAnchor.constraint(equalTo: readView.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: readView.trailingAnchor),
            webView.bottomAnchor.constraint(equalTo: readView.bottomAnchor),
        ])

        let sideItem = NSSplitViewItem(sidebarWithViewController: sideVC)
        sideItem.minimumThickness = 195
        sideItem.maximumThickness = 250
        let listItem = NSSplitViewItem(contentListWithViewController: listVC)
        listItem.minimumThickness = 290
        listItem.maximumThickness = 400
        let readItem = NSSplitViewItem(viewController: readVC)
        readItem.minimumThickness = 400

        splitVC.addSplitViewItem(sideItem)
        splitVC.addSplitViewItem(listItem)
        splitVC.addSplitViewItem(readItem)
    }

    // MARK: - Reload & Render (Recursion-Safe)

    func reloadAll() {
        guard !isReloading else { return }
        isReloading = true
        defer { isReloading = false }

        window?.subtitle = selectedMailbox.title
        visibleMessages = store.messages(in: selectedMailbox, query: searchField.stringValue, unreadOnly: unreadOnly)
        sidebarTable.reloadData()
        if let boxIdx = MailboxKind.allCases.firstIndex(of: selectedMailbox), sidebarTable.selectedRow != boxIdx {
            sidebarTable.selectRowIndexes(IndexSet(integer: boxIdx), byExtendingSelection: false)
        }
        messageTable.reloadData()
        accountsLabel.stringValue = store.accounts.isEmpty
            ? "Offline Mode • 0 IMAP Accounts"
            : store.accounts.map { "• \($0.email)" }.joined(separator: "\n")

        if let cur = selectedMessage, let idx = visibleMessages.firstIndex(where: { $0.id == cur.id }) {
            if messageTable.selectedRow != idx {
                messageTable.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false)
            }
            renderMessage(visibleMessages[idx])
        } else if let first = visibleMessages.first {
            if messageTable.selectedRow != 0 {
                messageTable.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            }
            renderMessage(first)
        } else {
            selectedMessage = nil
            subjectLabel.stringValue = "No messages in \(selectedMailbox.title)"
            metaLabel.stringValue = "Connect an IMAP account or press ⌘N to compose."
            attachmentsStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
            webView.loadHTMLString("", baseURL: nil)
        }
    }

    private func renderMessage(_ msg: MailMessage) {
        selectedMessage = msg
        subjectLabel.stringValue = msg.subject
        var meta = "From: \(msg.from)   •   To: \(msg.to)"
        if !msg.cc.isEmpty { meta += "   •   Cc: \(msg.cc)" }
        meta += "\n\(msg.dateISO)"
        metaLabel.stringValue = meta

        attachmentsStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for (i, att) in msg.attachments.enumerated() {
            let kb = max(1, att.sizeBytes / 1024)
            let b = NSButton(title: "📎 \(att.filename) (\(kb) KB)", target: self, action: #selector(openAttachmentClicked(_:)))
            b.tag = i; b.bezelStyle = .rounded; b.controlSize = .small
            attachmentsStack.addArrangedSubview(b)
        }

        let bodyHTML: String
        if let html = msg.htmlBody, !html.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty {
            bodyHTML = html
        } else {
            let escaped = msg.textBody
                .replacingOccurrences(of: "&", with: "&amp;")
                .replacingOccurrences(of: "<", with: "&lt;")
                .replacingOccurrences(of: ">", with: "&gt;")
                .replacingOccurrences(of: "\n", with: "<br>")
            bodyHTML = "<div style='font-size:14.5px;line-height:1.65;'>\(escaped)</div>"
        }
        let wrapped = """
        <!doctype html><html><head><meta charset="utf-8"><style>
        :root { color-scheme: light dark; }
        body { margin: 20px 24px; font-family: -apple-system, BlinkMacSystemFont, sans-serif; color: #1d1d1f; background: transparent; word-wrap: break-word; }
        @media (prefers-color-scheme: dark) { body { color: #f5f5f7; } a { color: #60a5fa; } }
        </style></head><body>\(bodyHTML)</body></html>
        """
        webView.loadHTMLString(wrapped, baseURL: nil)

        if !msg.isRead, let idx = store.messages.firstIndex(where: { $0.id == msg.id }) {
            store.messages[idx].isRead = true
            store.save()
        }
    }

    func openEMLFile(_ url: URL) {
        guard let data = try? Data(contentsOf: url) else { return }
        let msg = EMLCodec.parse(data: data, accountId: "local", mailbox: .inbox)
        store.addMessage(msg)
        selectedMailbox = .inbox
        selectedMessage = msg
        reloadAll()
        statusLabel.stringValue = "Opened \(url.lastPathComponent)"
    }

    // MARK: - Actions

    @objc func composeAction() { ComposeWindowController.open(replyTo: nil, forward: false) { [weak self] in self?.reloadAll() } }
    @objc func replyAction() { guard let m = selectedMessage else { return }; ComposeWindowController.open(replyTo: m, forward: false) { [weak self] in self?.reloadAll() } }
    @objc func forwardAction() { guard let m = selectedMessage else { return }; ComposeWindowController.open(replyTo: m, forward: true) { [weak self] in self?.reloadAll() } }
    @objc func toggleStarAction() {
        guard let m = selectedMessage, let i = store.messages.firstIndex(where: { $0.id == m.id }) else { return }
        store.messages[i].isStarred.toggle(); store.save(); reloadAll()
    }
    @objc func archiveAction() { moveSelected(to: .archive) }
    @objc func deleteAction() {
        guard let m = selectedMessage, let i = store.messages.firstIndex(where: { $0.id == m.id }) else { return }
        if store.messages[i].mailbox == .trash { store.messages.remove(at: i) } else { store.messages[i].mailbox = .trash }
        store.save(); selectedMessage = nil; reloadAll()
    }
    private func moveSelected(to box: MailboxKind) {
        guard let m = selectedMessage, let i = store.messages.firstIndex(where: { $0.id == m.id }) else { return }
        store.messages[i].mailbox = box; store.save(); selectedMessage = nil; reloadAll()
    }
    @objc func openEMLAction() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [UTType(filenameExtension: "eml") ?? .data]
        p.allowsMultipleSelection = true
        if p.runModal() == .OK { p.urls.forEach(openEMLFile) }
    }
    @objc private func openAttachmentClicked(_ sender: NSButton) {
        guard let m = selectedMessage, m.attachments.indices.contains(sender.tag) else { return }
        let att = m.attachments[sender.tag]
        guard let b64 = att.dataBase64, let data = Data(base64Encoded: b64) else { return }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(att.filename)
        try? data.write(to: tmp)
        let ext = tmp.pathExtension.lowercased()
        let appName: String? =
            ["doc", "docx", "rtf", "md", "txt", "odt"].contains(ext) ? "DOC42.app" :
            ["xls", "xlsx", "csv", "ods"].contains(ext) ? "XLS42.app" :
            ["ppt", "pptx", "odp"].contains(ext) ? "PPT42.app" :
            ext == "pdf" ? "PDF42.app" :
            ["png", "jpg", "jpeg", "webp", "heic", "gif", "mp4", "mov", "mkv"].contains(ext) ? "IMG42.app" : nil
        if let name = appName, FileManager.default.fileExists(atPath: "/Applications/\(name)") {
            NSWorkspace.shared.open([tmp], withApplicationAt: URL(fileURLWithPath: "/Applications/\(name)"), configuration: NSWorkspace.OpenConfiguration())
            return
        }
        NSWorkspace.shared.open(tmp)
    }
    @objc private func toggleUnreadFilter() { unreadOnly = (unreadFilterBtn.state == .on); reloadAll() }

    @objc func syncAllAction() {
        guard !store.accounts.isEmpty else { addAccountAction(); return }
        syncSpinner.startAnimation(nil)
        statusLabel.stringValue = "Syncing…"
        let accounts = store.accounts
        Task {
            var imported = 0, sent = 0
            var lastErr: String?
            let outbox = await MainActor.run { self.store.messages(in: .outbox) }
            for msg in outbox {
                if let acc = accounts.first(where: { $0.id == msg.accountId }) ?? accounts.first,
                   let pwd = MailKeychain.loadPassword(accountId: acc.id) {
                    do {
                        try await SMTPSender.send(message: msg, account: acc, password: pwd)
                        sent += 1
                        await MainActor.run {
                            if let idx = self.store.messages.firstIndex(where: { $0.id == msg.id }) { self.store.messages[idx].mailbox = .sent }
                        }
                    } catch { lastErr = error.localizedDescription }
                }
            }
            for acc in accounts {
                guard let pwd = MailKeychain.loadPassword(accountId: acc.id) else { continue }
                do {
                    let msgs = try await IMAPSync.syncInbox(account: acc, password: pwd, limit: 25)
                    await MainActor.run {
                        for m in msgs {
                            let c = self.store.messages.count
                            self.store.addMessage(m)
                            if self.store.messages.count > c { imported += 1 }
                        }
                    }
                } catch { lastErr = error.localizedDescription }
            }
            await MainActor.run {
                self.store.save()
                self.syncSpinner.stopAnimation(nil)
                self.statusLabel.stringValue = lastErr ?? "Synced (+\(imported), \(sent) sent)"
                self.reloadAll()
            }
        }
    }

    @objc func addAccountAction() {
        let alert = NSAlert()
        alert.messageText = "Add Email Account (IMAP / SMTP)"
        alert.informativeText = "For Gmail/iCloud/Yandex, use an App Password. Stored securely in macOS Keychain."
        alert.addButton(withTitle: "Add & Sync")
        alert.addButton(withTitle: "Cancel")
        let container = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: 180))
        let providerPop = NSPopUpButton(frame: NSRect(x: 0, y: 150, width: 340, height: 26), pullsDown: false)
        providerPop.addItems(withTitles: ["Gmail", "iCloud", "Outlook", "Yandex", "Fastmail", "Custom"])
        let emailField = NSTextField(frame: NSRect(x: 0, y: 116, width: 340, height: 24)); emailField.placeholderString = "you@gmail.com"
        let passField = NSSecureTextField(frame: NSRect(x: 0, y: 84, width: 340, height: 24)); passField.placeholderString = "App Password"
        let imapField = NSTextField(frame: NSRect(x: 0, y: 44, width: 340, height: 24)); imapField.placeholderString = "Custom IMAP host (optional)"
        let smtpField = NSTextField(frame: NSRect(x: 0, y: 10, width: 340, height: 24)); smtpField.placeholderString = "Custom SMTP host (optional)"
        [providerPop, emailField, passField, imapField, smtpField].forEach(container.addSubview)
        alert.accessoryView = container
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let email = emailField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !email.isEmpty else { return }
        var acc = MailAccount.preset(provider: providerPop.titleOfSelectedItem ?? "Gmail", email: email, displayName: email)
        if !imapField.stringValue.trimmingCharacters(in: .whitespaces).isEmpty { acc.imapHost = imapField.stringValue.trimmingCharacters(in: .whitespaces) }
        if !smtpField.stringValue.trimmingCharacters(in: .whitespaces).isEmpty { acc.smtpHost = smtpField.stringValue.trimmingCharacters(in: .whitespaces) }
        store.accounts.removeAll { $0.id == acc.id }
        store.accounts.append(acc)
        store.save()
        if !passField.stringValue.isEmpty { MailKeychain.savePassword(passField.stringValue, accountId: acc.id) }
        reloadAll()
        syncAllAction()
    }

    // MARK: - Search & Tables

    func controlTextDidChange(_ obj: Notification) {
        if (obj.object as? NSSearchField) === searchField { reloadAll() }
    }

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === sidebarTable ? MailboxKind.allCases.count : visibleMessages.count
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if tableView === sidebarTable {
            let box = MailboxKind.allCases[row]
            let unread = store.unreadCount(in: box)
            let cell = NSTableCellView()
            let img = NSImageView(image: NSImage(systemSymbolName: box.symbol, accessibilityDescription: box.title) ?? NSImage())
            img.contentTintColor = box == .starred ? .systemYellow : .emlAccent
            let title = NSTextField(labelWithString: box.title)
            title.font = .systemFont(ofSize: 13, weight: .medium)
            let badge = NSTextField(labelWithString: unread > 0 ? "\(unread)" : "")
            badge.font = .monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
            badge.textColor = .secondaryLabelColor
            let st = NSStackView(views: [img, title, NSView(), badge])
            st.orientation = .horizontal; st.spacing = 8; st.translatesAutoresizingMaskIntoConstraints = false
            cell.addSubview(st)
            NSLayoutConstraint.activate([
                st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 6),
                st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -8),
                st.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            ])
            return cell
        }

        let msg = visibleMessages[row]
        let cell = NSTableCellView()
        let avatar = makeMailAvatar(name: msg.senderDisplayName, size: 32)
        let dot = msg.isRead ? "" : "● "
        let star = msg.isStarred ? " ★" : ""
        let clip = msg.attachments.isEmpty ? "" : " 📎"
        let sender = NSTextField(labelWithString: "\(dot)\(msg.senderDisplayName)\(star)\(clip)")
        sender.font = .systemFont(ofSize: 13, weight: msg.isRead ? .medium : .bold)
        sender.lineBreakMode = .byTruncatingTail
        let subj = NSTextField(labelWithString: msg.subject)
        subj.font = .systemFont(ofSize: 12.5, weight: .regular)
        subj.lineBreakMode = .byTruncatingTail
        let snip = NSTextField(labelWithString: msg.snippet)
        snip.font = .systemFont(ofSize: 11.5)
        snip.textColor = .secondaryLabelColor
        snip.lineBreakMode = .byTruncatingTail

        let textCol = NSStackView(views: [sender, subj, snip])
        textCol.orientation = .vertical; textCol.alignment = .leading; textCol.spacing = 2
        let rowStack = NSStackView(views: [avatar, textCol])
        rowStack.orientation = .horizontal; rowStack.alignment = .centerY; rowStack.spacing = 10
        rowStack.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(rowStack)
        NSLayoutConstraint.activate([
            rowStack.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 10),
            rowStack.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -10),
            rowStack.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !isReloading, let tv = notification.object as? NSTableView else { return }
        let row = tv.selectedRow
        if tv === sidebarTable, MailboxKind.allCases.indices.contains(row) {
            selectedMailbox = MailboxKind.allCases[row]
            selectedMessage = nil
            reloadAll()
        } else if tv === messageTable, visibleMessages.indices.contains(row) {
            renderMessage(visibleMessages[row])
        }
    }
}

// MARK: - Compose Window

final class ComposeWindowController: NSWindowController, NSWindowDelegate {
    private static var openComposers: [ComposeWindowController] = []
    private let toField = NSTextField(), ccField = NSTextField(), subjectField = NSTextField()
    private let bodyView = NSTextView()
    private let attachLabel = NSTextField(labelWithString: "")
    private var attachments: [MailAttachment] = []
    private let inReplyTo: String?
    private let onDone: () -> Void

    static func open(replyTo: MailMessage?, forward: Bool, onDone: @escaping () -> Void) {
        let vc = ComposeWindowController(replyTo: replyTo, forward: forward, onDone: onDone)
        openComposers.append(vc); vc.showWindow(nil)
    }

    init(replyTo: MailMessage?, forward: Bool, onDone: @escaping () -> Void) {
        self.inReplyTo = replyTo?.messageId; self.onDone = onDone
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 680, height: 520), styleMask: [.titled, .closable, .resizable], backing: .buffered, defer: false)
        win.title = replyTo == nil ? "New Message" : (forward ? "Forward" : "Reply")
        win.center()
        super.init(window: win)
        win.delegate = self
        buildUI()
        if let orig = replyTo {
            if forward {
                subjectField.stringValue = "Fwd: \(orig.subject)"
                bodyView.string = "\n\n--- Forwarded ---\nFrom: \(orig.from)\n\n\(orig.textBody)"
            } else {
                toField.stringValue = orig.from
                subjectField.stringValue = orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)"
                bodyView.string = "\n\n> " + orig.textBody.replacingOccurrences(of: "\n", with: "\n> ")
            }
        }
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }
    func windowWillClose(_ notification: Notification) { ComposeWindowController.openComposers.removeAll { $0 === self } }

    private func buildUI() {
        guard let root = window?.contentView else { return }
        toField.placeholderString = "To: recipient@example.com"
        ccField.placeholderString = "Cc: (optional)"
        subjectField.placeholderString = "Subject"
        bodyView.isRichText = false; bodyView.font = .systemFont(ofSize: 14); bodyView.textContainerInset = NSSize(width: 10, height: 10)
        let scroll = NSScrollView(); scroll.documentView = bodyView; scroll.hasVerticalScroller = true; scroll.borderType = .bezelBorder
        let attachBtn = NSButton(title: "Attach…", target: self, action: #selector(attachAction))
        let draftBtn = NSButton(title: "Save Draft", target: self, action: #selector(saveDraftAction))
        let sendBtn = NSButton(title: "Send", target: self, action: #selector(sendAction))
        sendBtn.bezelColor = .emlAccent; sendBtn.contentTintColor = .white; sendBtn.keyEquivalent = "\r"; sendBtn.keyEquivalentModifierMask = [.command]
        [attachBtn, draftBtn, sendBtn].forEach { $0.bezelStyle = .rounded }
        attachLabel.font = .systemFont(ofSize: 11); attachLabel.textColor = .secondaryLabelColor
        let bottom = NSStackView(views: [attachBtn, attachLabel, NSView(), draftBtn, sendBtn]); bottom.orientation = .horizontal; bottom.spacing = 8
        let stack = NSStackView(views: [toField, ccField, subjectField, scroll, bottom]); stack.orientation = .vertical; stack.spacing = 10; stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: root.topAnchor, constant: 14),
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            stack.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -14),
            stack.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -14),
            toField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            ccField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            subjectField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            scroll.widthAnchor.constraint(equalTo: stack.widthAnchor),
            bottom.widthAnchor.constraint(equalTo: stack.widthAnchor),
        ])
    }

    @objc private func attachAction() {
        let p = NSOpenPanel(); p.allowsMultipleSelection = true
        guard p.runModal() == .OK else { return }
        for u in p.urls {
            guard let d = try? Data(contentsOf: u) else { continue }
            let mime = UTType(filenameExtension: u.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
            attachments.append(MailAttachment(filename: u.lastPathComponent, mimeType: mime, sizeBytes: d.count, dataBase64: d.base64EncodedString()))
        }
        attachLabel.stringValue = "\(attachments.count) attachment(s)"
    }

    private func buildMessage(mailbox: MailboxKind) -> MailMessage {
        let acc = MailStore.shared.accounts.first
        return MailMessage(id: UUID().uuidString, accountId: acc?.id ?? "local", mailbox: mailbox, uid: nil,
            messageId: "<\(UUID().uuidString)@eml42.off42>", inReplyTo: inReplyTo, from: acc?.email ?? "me@local.off42",
            to: toField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines), cc: ccField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines),
            subject: subjectField.stringValue.isEmpty ? "(No Subject)" : subjectField.stringValue,
            dateISO: DateFormatter.localizedString(from: Date(), dateStyle: .medium, timeStyle: .short),
            textBody: bodyView.string, htmlBody: nil, attachments: attachments, isRead: true, isStarred: false)
    }

    @objc private func saveDraftAction() { MailStore.shared.addMessage(buildMessage(mailbox: .drafts)); onDone(); close() }
    @objc private func sendAction() {
        let msg = buildMessage(mailbox: .outbox); MailStore.shared.addMessage(msg)
        if let acc = MailStore.shared.accounts.first, let pwd = MailKeychain.loadPassword(accountId: acc.id) {
            Task {
                if (try? await SMTPSender.send(message: msg, account: acc, password: pwd)) != nil {
                    await MainActor.run {
                        if let i = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) { MailStore.shared.messages[i].mailbox = .sent; MailStore.shared.save() }
                        self.onDone()
                    }
                } else { await MainActor.run { self.onDone() } }
            }
        } else { onDone() }
        close()
    }
}
