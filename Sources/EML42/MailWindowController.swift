import AppKit
import UniformTypeIdentifiers
import WebKit

// MARK: - Main 3-Pane Mail Window Controller

final class MailWindowController: NSWindowController, NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    private let store = MailStore.shared
    private var selectedMailbox: MailboxKind = .inbox
    private var visibleMessages: [MailMessage] = []
    private var selectedMessage: MailMessage?
    private var unreadOnly = false

    // Top Toolbar Strip
    private let toolbarView = NSVisualEffectView()
    private let statusLabel = NSTextField(labelWithString: "Offline Ready")
    private let syncSpinner = NSProgressIndicator()

    // Left Sidebar
    private let sidebarTable = NSTableView()
    private let accountsLabel = NSTextField(wrappingLabelWithString: "No IMAP accounts yet")

    // Middle List
    private let searchField = NSSearchField()
    private let unreadFilterBtn = NSButton(title: "Unread", target: nil, action: nil)
    private let messageTable = NSTableView()

    // Right Reading Pane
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

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1240, height: 780),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "EML42 — Mail"
        win.minSize = NSSize(width: 860, height: 540)
        win.center()
        super.init(window: win)
        win.delegate = self

        buildUI()
        reloadAll()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    private func buildUI() {
        guard let root = window?.contentView else { return }

        // Top Action Bar
        toolbarView.material = .headerView
        toolbarView.blendingMode = .withinWindow
        toolbarView.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(toolbarView)

        let composeBtn = makeToolbarBtn("Compose", symbol: "square.and.pencil", action: #selector(composeAction))
        let syncBtn = makeToolbarBtn("Sync", symbol: "arrow.triangle.2.circlepath", action: #selector(syncAllAction))
        let openEmlBtn = makeToolbarBtn("Open .eml", symbol: "envelope.open", action: #selector(openEMLAction))
        let replyBtn = makeToolbarBtn("Reply", symbol: "arrowshape.turn.up.left", action: #selector(replyAction))
        let fwdBtn = makeToolbarBtn("Forward", symbol: "arrowshape.turn.up.right", action: #selector(forwardAction))
        let starBtn = makeToolbarBtn("Star", symbol: "star", action: #selector(toggleStarAction))
        let archBtn = makeToolbarBtn("Archive", symbol: "archivebox", action: #selector(archiveAction))
        let delBtn = makeToolbarBtn("Trash", symbol: "trash", action: #selector(deleteAction))

        syncSpinner.style = .spinning
        syncSpinner.controlSize = .small
        syncSpinner.isDisplayedWhenStopped = false
        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.textColor = .secondaryLabelColor

        let barStack = NSStackView(views: [composeBtn, syncBtn, openEmlBtn, NSView(), replyBtn, fwdBtn, starBtn, archBtn, delBtn, NSView(), syncSpinner, statusLabel])
        barStack.orientation = .horizontal
        barStack.spacing = 6
        barStack.alignment = .centerY
        barStack.translatesAutoresizingMaskIntoConstraints = false
        toolbarView.addSubview(barStack)

        // 3-Pane SplitView
        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(split)

        // Pane 1: Sidebar
        let sidebarPane = NSVisualEffectView()
        sidebarPane.material = .sidebar
        sidebarPane.blendingMode = .behindWindow
        let colBox = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("box"))
        colBox.width = 190
        sidebarTable.addTableColumn(colBox)
        sidebarTable.headerView = nil
        sidebarTable.rowHeight = 30
        sidebarTable.backgroundColor = .clear
        sidebarTable.dataSource = self
        sidebarTable.delegate = self
        let sideScroll = NSScrollView()
        sideScroll.documentView = sidebarTable
        sideScroll.drawsBackground = false
        sideScroll.hasVerticalScroller = true
        sideScroll.translatesAutoresizingMaskIntoConstraints = false

        let addAccBtn = NSButton(title: "+ Add Account…", target: self, action: #selector(addAccountAction))
        addAccBtn.bezelStyle = .rounded
        addAccBtn.translatesAutoresizingMaskIntoConstraints = false

        accountsLabel.font = .systemFont(ofSize: 11)
        accountsLabel.textColor = .secondaryLabelColor
        accountsLabel.translatesAutoresizingMaskIntoConstraints = false

        sidebarPane.addSubview(sideScroll)
        sidebarPane.addSubview(accountsLabel)
        sidebarPane.addSubview(addAccBtn)
        NSLayoutConstraint.activate([
            sideScroll.topAnchor.constraint(equalTo: sidebarPane.topAnchor, constant: 8),
            sideScroll.leadingAnchor.constraint(equalTo: sidebarPane.leadingAnchor, constant: 6),
            sideScroll.trailingAnchor.constraint(equalTo: sidebarPane.trailingAnchor, constant: -6),
            sideScroll.bottomAnchor.constraint(equalTo: accountsLabel.topAnchor, constant: -8),
            accountsLabel.leadingAnchor.constraint(equalTo: sidebarPane.leadingAnchor, constant: 12),
            accountsLabel.trailingAnchor.constraint(equalTo: sidebarPane.trailingAnchor, constant: -12),
            accountsLabel.bottomAnchor.constraint(equalTo: addAccBtn.topAnchor, constant: -8),
            addAccBtn.leadingAnchor.constraint(equalTo: sidebarPane.leadingAnchor, constant: 12),
            addAccBtn.trailingAnchor.constraint(equalTo: sidebarPane.trailingAnchor, constant: -12),
            addAccBtn.bottomAnchor.constraint(equalTo: sidebarPane.bottomAnchor, constant: -12),
            sidebarPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 190),
            sidebarPane.widthAnchor.constraint(lessThanOrEqualToConstant: 250),
        ])

        // Pane 2: Message List
        let listPane = NSView()
        searchField.placeholderString = "Search mail…"
        searchField.delegate = self
        unreadFilterBtn.setButtonType(.pushOnPushOff)
        unreadFilterBtn.bezelStyle = .rounded
        unreadFilterBtn.target = self
        unreadFilterBtn.action = #selector(toggleUnreadFilter)
        let searchRow = NSStackView(views: [searchField, unreadFilterBtn])
        searchRow.orientation = .horizontal
        searchRow.spacing = 6
        searchRow.translatesAutoresizingMaskIntoConstraints = false

        let colMsg = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("msg"))
        colMsg.width = 300
        messageTable.addTableColumn(colMsg)
        messageTable.headerView = nil
        messageTable.rowHeight = 66
        messageTable.dataSource = self
        messageTable.delegate = self
        let listScroll = NSScrollView()
        listScroll.documentView = messageTable
        listScroll.hasVerticalScroller = true
        listScroll.translatesAutoresizingMaskIntoConstraints = false

        listPane.addSubview(searchRow)
        listPane.addSubview(listScroll)
        NSLayoutConstraint.activate([
            searchRow.topAnchor.constraint(equalTo: listPane.topAnchor, constant: 8),
            searchRow.leadingAnchor.constraint(equalTo: listPane.leadingAnchor, constant: 8),
            searchRow.trailingAnchor.constraint(equalTo: listPane.trailingAnchor, constant: -8),
            listScroll.topAnchor.constraint(equalTo: searchRow.bottomAnchor, constant: 8),
            listScroll.leadingAnchor.constraint(equalTo: listPane.leadingAnchor),
            listScroll.trailingAnchor.constraint(equalTo: listPane.trailingAnchor),
            listScroll.bottomAnchor.constraint(equalTo: listPane.bottomAnchor),
            listPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 280),
        ])

        // Pane 3: Reading Pane
        let readPane = NSView()
        subjectLabel.font = .systemFont(ofSize: 18, weight: .bold)
        metaLabel.font = .systemFont(ofSize: 12)
        metaLabel.textColor = .secondaryLabelColor
        attachmentsStack.orientation = .horizontal
        attachmentsStack.spacing = 6
        attachmentsStack.alignment = .centerY

        let headerStack = NSStackView(views: [subjectLabel, metaLabel, attachmentsStack])
        headerStack.orientation = .vertical
        headerStack.alignment = .leading
        headerStack.spacing = 4
        headerStack.translatesAutoresizingMaskIntoConstraints = false

        let sep = NSBox()
        sep.boxType = .separator
        sep.translatesAutoresizingMaskIntoConstraints = false

        webView.translatesAutoresizingMaskIntoConstraints = false

        readPane.addSubview(headerStack)
        readPane.addSubview(sep)
        readPane.addSubview(webView)
        NSLayoutConstraint.activate([
            headerStack.topAnchor.constraint(equalTo: readPane.topAnchor, constant: 14),
            headerStack.leadingAnchor.constraint(equalTo: readPane.leadingAnchor, constant: 18),
            headerStack.trailingAnchor.constraint(equalTo: readPane.trailingAnchor, constant: -18),
            subjectLabel.widthAnchor.constraint(equalTo: headerStack.widthAnchor),
            metaLabel.widthAnchor.constraint(equalTo: headerStack.widthAnchor),
            sep.topAnchor.constraint(equalTo: headerStack.bottomAnchor, constant: 10),
            sep.leadingAnchor.constraint(equalTo: readPane.leadingAnchor, constant: 14),
            sep.trailingAnchor.constraint(equalTo: readPane.trailingAnchor, constant: -14),
            webView.topAnchor.constraint(equalTo: sep.bottomAnchor, constant: 4),
            webView.leadingAnchor.constraint(equalTo: readPane.leadingAnchor),
            webView.trailingAnchor.constraint(equalTo: readPane.trailingAnchor),
            webView.bottomAnchor.constraint(equalTo: readPane.bottomAnchor),
            readPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 380),
        ])

        split.addArrangedSubview(sidebarPane)
        split.addArrangedSubview(listPane)
        split.addArrangedSubview(readPane)
        split.setHoldingPriority(.defaultHigh, forSubviewAt: 0)
        split.setHoldingPriority(.defaultLow, forSubviewAt: 2)

        NSLayoutConstraint.activate([
            toolbarView.topAnchor.constraint(equalTo: root.topAnchor, constant: 28),
            toolbarView.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            toolbarView.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            toolbarView.heightAnchor.constraint(equalToConstant: 42),

            barStack.leadingAnchor.constraint(equalTo: toolbarView.leadingAnchor, constant: 12),
            barStack.trailingAnchor.constraint(equalTo: toolbarView.trailingAnchor, constant: -12),
            barStack.centerYAnchor.constraint(equalTo: toolbarView.centerYAnchor),

            split.topAnchor.constraint(equalTo: toolbarView.bottomAnchor),
            split.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            split.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            split.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])
    }

    private func makeToolbarBtn(_ title: String, symbol: String, action: Selector) -> NSButton {
        let b = NSButton(title: title, image: NSImage(systemSymbolName: symbol, accessibilityDescription: title) ?? NSImage(), target: self, action: action)
        b.bezelStyle = .rounded
        b.imagePosition = .imageLeading
        return b
    }

    // MARK: - Reload & Display

    func reloadAll() {
        visibleMessages = store.messages(in: selectedMailbox, query: searchField.stringValue, unreadOnly: unreadOnly)
        sidebarTable.reloadData()
        if let boxIdx = MailboxKind.allCases.firstIndex(of: selectedMailbox) {
            sidebarTable.selectRowIndexes(IndexSet(integer: boxIdx), byExtendingSelection: false)
        }
        messageTable.reloadData()
        if store.accounts.isEmpty {
            accountsLabel.stringValue = "Offline mode (0 IMAP accounts)"
        } else {
            accountsLabel.stringValue = store.accounts.map { "• \($0.email)" }.joined(separator: "\n")
        }
        if let cur = selectedMessage, let idx = visibleMessages.firstIndex(where: { $0.id == cur.id }) {
            messageTable.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false)
            renderMessage(visibleMessages[idx])
        } else if let first = visibleMessages.first {
            messageTable.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            renderMessage(first)
        } else {
            selectedMessage = nil
            subjectLabel.stringValue = "No messages in \(selectedMailbox.title)"
            metaLabel.stringValue = ""
            attachmentsStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
            webView.loadHTMLString("", baseURL: nil)
        }
    }

    private func renderMessage(_ msg: MailMessage) {
        selectedMessage = msg
        subjectLabel.stringValue = msg.subject
        var meta = "From: \(msg.from)   •   To: \(msg.to)"
        if !msg.cc.isEmpty { meta += "   •   Cc: \(msg.cc)" }
        meta += "\nDate: \(msg.dateISO)"
        metaLabel.stringValue = meta

        attachmentsStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        for (i, att) in msg.attachments.enumerated() {
            let kb = max(1, att.sizeBytes / 1024)
            let b = NSButton(title: "📎 \(att.filename) (\(kb) KB)", target: self, action: #selector(openAttachmentClicked(_:)))
            b.tag = i
            b.bezelStyle = .rounded
            b.controlSize = .small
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
            bodyHTML = "<div style='font-family:-apple-system,sans-serif;font-size:14px;line-height:1.6;white-space:normal;'>\(escaped)</div>"
        }
        let wrapped = """
        <!doctype html><html><head><meta charset="utf-8"><style>
        :root { color-scheme: light dark; }
        body { margin: 16px 20px; font-family: -apple-system, BlinkMacSystemFont, sans-serif; color: #1d1d1f; background: transparent; word-wrap: break-word; }
        @media (prefers-color-scheme: dark) { body { color: #f5f5f7; } a { color: #64b5ff; } }
        </style></head><body>\(bodyHTML)</body></html>
        """
        webView.loadHTMLString(wrapped, baseURL: nil)

        if !msg.isRead, let idx = store.messages.firstIndex(where: { $0.id == msg.id }) {
            store.messages[idx].isRead = true
            store.save()
            sidebarTable.reloadData()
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

    @objc func composeAction() {
        ComposeWindowController.open(replyTo: nil, forward: false) { [weak self] in self?.reloadAll() }
    }

    @objc func replyAction() {
        guard let msg = selectedMessage else { return }
        ComposeWindowController.open(replyTo: msg, forward: false) { [weak self] in self?.reloadAll() }
    }

    @objc func forwardAction() {
        guard let msg = selectedMessage else { return }
        ComposeWindowController.open(replyTo: msg, forward: true) { [weak self] in self?.reloadAll() }
    }

    @objc func toggleStarAction() {
        guard let msg = selectedMessage, let idx = store.messages.firstIndex(where: { $0.id == msg.id }) else { return }
        store.messages[idx].isStarred.toggle()
        store.save()
        reloadAll()
    }

    @objc func archiveAction() {
        moveSelected(to: .archive)
    }

    @objc func deleteAction() {
        guard let msg = selectedMessage, let idx = store.messages.firstIndex(where: { $0.id == msg.id }) else { return }
        if store.messages[idx].mailbox == .trash {
            store.messages.remove(at: idx)
        } else {
            store.messages[idx].mailbox = .trash
        }
        store.save()
        selectedMessage = nil
        reloadAll()
    }

    private func moveSelected(to box: MailboxKind) {
        guard let msg = selectedMessage, let idx = store.messages.firstIndex(where: { $0.id == msg.id }) else { return }
        store.messages[idx].mailbox = box
        store.save()
        selectedMessage = nil
        reloadAll()
    }

    @objc func openEMLAction() {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [UTType(filenameExtension: "eml") ?? .data]
        panel.allowsMultipleSelection = true
        if panel.runModal() == .OK {
            panel.urls.forEach(openEMLFile)
        }
    }

    @objc private func openAttachmentClicked(_ sender: NSButton) {
        guard let msg = selectedMessage, msg.attachments.indices.contains(sender.tag) else { return }
        let att = msg.attachments[sender.tag]
        guard let b64 = att.dataBase64, let data = Data(base64Encoded: b64) else { return }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent(att.filename)
        try? data.write(to: tmp)
        // Prefer matching OFF42 app if installed!
        let ext = tmp.pathExtension.lowercased()
        let appName: String?
        if ["doc", "docx", "rtf", "md", "txt", "odt"].contains(ext) { appName = "DOC42.app" }
        else if ["xls", "xlsx", "csv", "ods"].contains(ext) { appName = "XLS42.app" }
        else if ["ppt", "pptx", "odp"].contains(ext) { appName = "PPT42.app" }
        else if ext == "pdf" { appName = "PDF42.app" }
        else if ["png", "jpg", "jpeg", "webp", "heic", "gif", "mp4", "mov", "mkv"].contains(ext) { appName = "IMG42.app" }
        else { appName = nil }

        if let name = appName {
            let appURL = URL(fileURLWithPath: "/Applications/\(name)")
            if FileManager.default.fileExists(atPath: appURL.path) {
                NSWorkspace.shared.open([tmp], withApplicationAt: appURL, configuration: NSWorkspace.OpenConfiguration())
                return
            }
        }
        NSWorkspace.shared.open(tmp)
    }

    @objc private func toggleUnreadFilter() {
        unreadOnly = (unreadFilterBtn.state == .on)
        reloadAll()
    }

    @objc func syncAllAction() {
        guard !store.accounts.isEmpty else {
            addAccountAction()
            return
        }
        syncSpinner.startAnimation(nil)
        statusLabel.stringValue = "Syncing IMAP & Outbox…"
        let accounts = store.accounts

        Task {
            var imported = 0
            var sentOutbox = 0
            var lastErr: String? = nil

            // 1. Flush Outbox first
            let outboxMsgs = await MainActor.run { self.store.messages(in: .outbox) }
            for msg in outboxMsgs {
                if let acc = accounts.first(where: { $0.id == msg.accountId }) ?? accounts.first,
                   let pwd = MailKeychain.loadPassword(accountId: acc.id) {
                    do {
                        try await SMTPSender.send(message: msg, account: acc, password: pwd)
                        sentOutbox += 1
                        await MainActor.run {
                            if let idx = self.store.messages.firstIndex(where: { $0.id == msg.id }) {
                                self.store.messages[idx].mailbox = .sent
                            }
                        }
                    } catch {
                        lastErr = error.localizedDescription
                    }
                }
            }

            // 2. Fetch Inbox via IMAP TLS
            for acc in accounts {
                guard let pwd = MailKeychain.loadPassword(accountId: acc.id) else { continue }
                do {
                    let msgs = try await IMAPSync.syncInbox(account: acc, password: pwd, limit: 25)
                    await MainActor.run {
                        for m in msgs {
                            let before = self.store.messages.count
                            self.store.addMessage(m)
                            if self.store.messages.count > before { imported += 1 }
                        }
                    }
                } catch {
                    lastErr = error.localizedDescription
                }
            }

            await MainActor.run {
                self.store.save()
                self.syncSpinner.stopAnimation(nil)
                if let err = lastErr {
                    self.statusLabel.stringValue = "Sync error: \(err)"
                } else {
                    self.statusLabel.stringValue = "Synced (+\(imported) new, \(sentOutbox) sent)"
                }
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
        let emailField = NSTextField(frame: NSRect(x: 0, y: 116, width: 340, height: 24))
        emailField.placeholderString = "you@gmail.com"
        let passField = NSSecureTextField(frame: NSRect(x: 0, y: 84, width: 340, height: 24))
        passField.placeholderString = "App Password"
        let imapField = NSTextField(frame: NSRect(x: 0, y: 44, width: 340, height: 24))
        imapField.placeholderString = "Custom IMAP host (optional, e.g. imap.domain.com)"
        let smtpField = NSTextField(frame: NSRect(x: 0, y: 10, width: 340, height: 24))
        smtpField.placeholderString = "Custom SMTP host (optional, e.g. smtp.domain.com)"

        [providerPop, emailField, passField, imapField, smtpField].forEach(container.addSubview)
        alert.accessoryView = container

        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let email = emailField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let pwd = passField.stringValue
        guard !email.isEmpty else { return }

        let prov = providerPop.titleOfSelectedItem ?? "Gmail"
        var acc = MailAccount.preset(provider: prov, email: email, displayName: email)
        if !imapField.stringValue.trimmingCharacters(in: .whitespaces).isEmpty {
            acc.imapHost = imapField.stringValue.trimmingCharacters(in: .whitespaces)
        }
        if !smtpField.stringValue.trimmingCharacters(in: .whitespaces).isEmpty {
            acc.smtpHost = smtpField.stringValue.trimmingCharacters(in: .whitespaces)
        }
        store.accounts.removeAll { $0.id == acc.id }
        store.accounts.append(acc)
        store.save()
        if !pwd.isEmpty { MailKeychain.savePassword(pwd, accountId: acc.id) }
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
            img.contentTintColor = box == .starred ? .systemYellow : .controlAccentColor
            let title = NSTextField(labelWithString: box.title)
            title.font = .systemFont(ofSize: 13, weight: .medium)
            let badge = NSTextField(labelWithString: unread > 0 ? "\(unread)" : "")
            badge.font = .monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
            badge.textColor = .secondaryLabelColor
            let rowStack = NSStackView(views: [img, title, NSView(), badge])
            rowStack.orientation = .horizontal
            rowStack.spacing = 8
            rowStack.translatesAutoresizingMaskIntoConstraints = false
            cell.addSubview(rowStack)
            NSLayoutConstraint.activate([
                rowStack.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 6),
                rowStack.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -8),
                rowStack.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            ])
            return cell
        }

        let msg = visibleMessages[row]
        let cell = NSTableCellView()
        let dot = msg.isRead ? "   " : "● "
        let star = msg.isStarred ? " ★" : ""
        let clip = msg.attachments.isEmpty ? "" : " 📎"
        let sender = NSTextField(labelWithString: "\(dot)\(msg.senderDisplayName)\(star)\(clip)")
        sender.font = .systemFont(ofSize: 13, weight: msg.isRead ? .regular : .bold)
        sender.lineBreakMode = .byTruncatingTail

        let subj = NSTextField(labelWithString: msg.subject)
        subj.font = .systemFont(ofSize: 12, weight: .medium)
        subj.lineBreakMode = .byTruncatingTail

        let snip = NSTextField(labelWithString: msg.snippet)
        snip.font = .systemFont(ofSize: 11)
        snip.textColor = .secondaryLabelColor
        snip.lineBreakMode = .byTruncatingTail

        let stack = NSStackView(views: [sender, subj, snip])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 2
        stack.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 8),
            stack.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -8),
            stack.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard let tv = notification.object as? NSTableView else { return }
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

    private let toField = NSTextField()
    private let ccField = NSTextField()
    private let subjectField = NSTextField()
    private let bodyView = NSTextView()
    private let attachLabel = NSTextField(labelWithString: "")
    private var attachments: [MailAttachment] = []
    private let inReplyTo: String?
    private let onDone: () -> Void

    static func open(replyTo: MailMessage?, forward: Bool, onDone: @escaping () -> Void) {
        let vc = ComposeWindowController(replyTo: replyTo, forward: forward, onDone: onDone)
        openComposers.append(vc)
        vc.showWindow(nil)
    }

    init(replyTo: MailMessage?, forward: Bool, onDone: @escaping () -> Void) {
        self.inReplyTo = replyTo?.messageId
        self.onDone = onDone
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 680, height: 520),
            styleMask: [.titled, .closable, .resizable],
            backing: .buffered,
            defer: false
        )
        win.title = replyTo == nil ? "New Message" : (forward ? "Forward" : "Reply")
        win.center()
        super.init(window: win)
        win.delegate = self

        buildUI()
        if let orig = replyTo {
            if forward {
                subjectField.stringValue = "Fwd: \(orig.subject)"
                bodyView.string = "\n\n--- Forwarded message ---\nFrom: \(orig.from)\nDate: \(orig.dateISO)\n\n\(orig.textBody)"
            } else {
                toField.stringValue = orig.from
                subjectField.stringValue = orig.subject.lowercased().hasPrefix("re:") ? orig.subject : "Re: \(orig.subject)"
                bodyView.string = "\n\n> " + orig.textBody.replacingOccurrences(of: "\n", with: "\n> ")
            }
        }
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func windowWillClose(_ notification: Notification) {
        ComposeWindowController.openComposers.removeAll { $0 === self }
    }

    private func buildUI() {
        guard let root = window?.contentView else { return }
        toField.placeholderString = "To: recipient@example.com"
        ccField.placeholderString = "Cc: (optional)"
        subjectField.placeholderString = "Subject"

        bodyView.isRichText = false
        bodyView.font = .systemFont(ofSize: 14)
        bodyView.autoresizingMask = [.width]
        let scroll = NSScrollView()
        scroll.documentView = bodyView
        scroll.hasVerticalScroller = true
        scroll.borderType = .bezelBorder

        let attachBtn = NSButton(title: "Attach…", target: self, action: #selector(attachAction))
        let draftBtn = NSButton(title: "Save Draft", target: self, action: #selector(saveDraftAction))
        let sendBtn = NSButton(title: "Send", target: self, action: #selector(sendAction))
        sendBtn.keyEquivalent = "\r"
        sendBtn.keyEquivalentModifierMask = [.command]
        [attachBtn, draftBtn, sendBtn].forEach { $0.bezelStyle = .rounded }

        attachLabel.font = .systemFont(ofSize: 11)
        attachLabel.textColor = .secondaryLabelColor

        let bottomRow = NSStackView(views: [attachBtn, attachLabel, NSView(), draftBtn, sendBtn])
        bottomRow.orientation = .horizontal
        bottomRow.spacing = 8

        let stack = NSStackView(views: [toField, ccField, subjectField, scroll, bottomRow])
        stack.orientation = .vertical
        stack.spacing = 8
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)

        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: root.topAnchor, constant: 12),
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -12),
            stack.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -12),
            toField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            ccField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            subjectField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            scroll.widthAnchor.constraint(equalTo: stack.widthAnchor),
            bottomRow.widthAnchor.constraint(equalTo: stack.widthAnchor),
        ])
    }

    @objc private func attachAction() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        guard panel.runModal() == .OK else { return }
        for url in panel.urls {
            guard let data = try? Data(contentsOf: url) else { continue }
            let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "application/octet-stream"
            attachments.append(MailAttachment(
                filename: url.lastPathComponent,
                mimeType: mime,
                sizeBytes: data.count,
                dataBase64: data.base64EncodedString()
            ))
        }
        attachLabel.stringValue = "\(attachments.count) attachment(s)"
    }

    private func buildMessage(mailbox: MailboxKind) -> MailMessage {
        let acc = MailStore.shared.accounts.first
        return MailMessage(
            id: UUID().uuidString,
            accountId: acc?.id ?? "local",
            mailbox: mailbox,
            uid: nil,
            messageId: "<\(UUID().uuidString)@eml42.off42>",
            inReplyTo: inReplyTo,
            from: acc?.email ?? "me@local.off42",
            to: toField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines),
            cc: ccField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines),
            subject: subjectField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? "(No Subject)" : subjectField.stringValue,
            dateISO: DateFormatter.localizedString(from: Date(), dateStyle: .medium, timeStyle: .short),
            textBody: bodyView.string,
            htmlBody: nil,
            attachments: attachments,
            isRead: true,
            isStarred: false
        )
    }

    @objc private func saveDraftAction() {
        MailStore.shared.addMessage(buildMessage(mailbox: .drafts))
        onDone()
        close()
    }

    @objc private func sendAction() {
        let msg = buildMessage(mailbox: .outbox)
        MailStore.shared.addMessage(msg)
        if let acc = MailStore.shared.accounts.first,
           let pwd = MailKeychain.loadPassword(accountId: acc.id) {
            Task {
                do {
                    try await SMTPSender.send(message: msg, account: acc, password: pwd)
                    await MainActor.run {
                        if let idx = MailStore.shared.messages.firstIndex(where: { $0.id == msg.id }) {
                            MailStore.shared.messages[idx].mailbox = .sent
                            MailStore.shared.save()
                        }
                        self.onDone()
                    }
                } catch {
                    await MainActor.run {
                        self.onDone()
                    }
                }
            }
        } else {
            onDone()
        }
        close()
    }
}
