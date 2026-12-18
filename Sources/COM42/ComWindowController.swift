import AppKit
import WebKit

final class ComWindowController: NSWindowController, NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate, WKUIDelegate {
    private let store = ComStore.shared
    private var selectedRoom: ComRoom?
    private var callActive = false

    private let roomsTable = NSTableView()
    private let messagesTable = NSTableView()
    private let roomTitleLabel = NSTextField(labelWithString: "Select a room")
    private let inviteURLLabel = NSTextField(labelWithString: "")
    private let callBtn = NSButton(title: "Start Call", target: nil, action: nil)
    private let chatInput = NSTextField()

    private let callStageContainer = NSView()
    private var callStageHeightConstraint: NSLayoutConstraint!
    private let callWebView: WKWebView = {
        let cfg = WKWebViewConfiguration()
        cfg.mediaTypesRequiringUserActionForPlayback = []
        let wv = WKWebView(frame: .zero, configuration: cfg)
        return wv
    }()

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1180, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "COM42 — Chat & Calls"
        win.minSize = NSSize(width: 820, height: 520)
        win.center()
        super.init(window: win)
        win.delegate = self

        callWebView.uiDelegate = self
        buildUI()
        store.onChange = { [weak self] in self?.reloadAll() }
        selectedRoom = store.rooms.first
        reloadAll()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    // Allow camera/mic permission inside WKWebView call stage
    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
        decisionHandler(.grant)
    }

    private func buildUI() {
        guard let root = window?.contentView else { return }

        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(split)

        // Sidebar
        let sidebar = NSVisualEffectView()
        sidebar.material = .sidebar
        sidebar.blendingMode = .behindWindow
        let colRoom = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("room"))
        colRoom.width = 210
        roomsTable.addTableColumn(colRoom)
        roomsTable.headerView = nil
        roomsTable.rowHeight = 36
        roomsTable.backgroundColor = .clear
        roomsTable.dataSource = self
        roomsTable.delegate = self
        let sideScroll = NSScrollView()
        sideScroll.documentView = roomsTable
        sideScroll.drawsBackground = false
        sideScroll.hasVerticalScroller = true
        sideScroll.translatesAutoresizingMaskIntoConstraints = false

        let newRoomBtn = NSButton(title: "+ New Meeting / Room", target: self, action: #selector(newRoomAction))
        let joinLinkBtn = NSButton(title: "Join by Invite Link…", target: self, action: #selector(joinByLinkAction))
        let settingsBtn = NSButton(title: "Server Settings…", target: self, action: #selector(serverSettingsAction))
        [newRoomBtn, joinLinkBtn, settingsBtn].forEach { $0.bezelStyle = .rounded }

        let btnStack = NSStackView(views: [newRoomBtn, joinLinkBtn, settingsBtn])
        btnStack.orientation = .vertical
        btnStack.spacing = 6
        btnStack.translatesAutoresizingMaskIntoConstraints = false

        sidebar.addSubview(sideScroll)
        sidebar.addSubview(btnStack)
        NSLayoutConstraint.activate([
            sideScroll.topAnchor.constraint(equalTo: sidebar.topAnchor, constant: 34),
            sideScroll.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor, constant: 8),
            sideScroll.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor, constant: -8),
            sideScroll.bottomAnchor.constraint(equalTo: btnStack.topAnchor, constant: -10),
            btnStack.leadingAnchor.constraint(equalTo: sidebar.leadingAnchor, constant: 12),
            btnStack.trailingAnchor.constraint(equalTo: sidebar.trailingAnchor, constant: -12),
            btnStack.bottomAnchor.constraint(equalTo: sidebar.bottomAnchor, constant: -12),
            newRoomBtn.widthAnchor.constraint(equalTo: btnStack.widthAnchor),
            joinLinkBtn.widthAnchor.constraint(equalTo: btnStack.widthAnchor),
            settingsBtn.widthAnchor.constraint(equalTo: btnStack.widthAnchor),
            sidebar.widthAnchor.constraint(greaterThanOrEqualToConstant: 210),
            sidebar.widthAnchor.constraint(lessThanOrEqualToConstant: 260),
        ])

        // Main Area (Header + Collapsible Call Stage + Chat)
        let mainPane = NSView()
        let header = NSVisualEffectView()
        header.material = .headerView
        header.translatesAutoresizingMaskIntoConstraints = false

        roomTitleLabel.font = .systemFont(ofSize: 16, weight: .bold)
        inviteURLLabel.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        inviteURLLabel.textColor = .secondaryLabelColor
        inviteURLLabel.lineBreakMode = .byTruncatingMiddle

        let titleCol = NSStackView(views: [roomTitleLabel, inviteURLLabel])
        titleCol.orientation = .vertical
        titleCol.alignment = .leading
        titleCol.spacing = 2

        callBtn.bezelStyle = .rounded
        callBtn.image = NSImage(systemSymbolName: "video.fill", accessibilityDescription: "Call")
        callBtn.imagePosition = .imageLeading
        callBtn.target = self
        callBtn.action = #selector(toggleCallAction)

        let copyBtn = NSButton(title: "Copy Invite Link", image: NSImage(systemSymbolName: "link", accessibilityDescription: "Copy") ?? NSImage(), target: self, action: #selector(copyInviteAction))
        copyBtn.bezelStyle = .rounded
        copyBtn.imagePosition = .imageLeading

        let openBrowserBtn = NSButton(title: "Open in Browser", target: self, action: #selector(openInBrowserAction))
        openBrowserBtn.bezelStyle = .rounded

        let headerRow = NSStackView(views: [titleCol, NSView(), copyBtn, openBrowserBtn, callBtn])
        headerRow.orientation = .horizontal
        headerRow.spacing = 8
        headerRow.alignment = .centerY
        headerRow.translatesAutoresizingMaskIntoConstraints = false
        header.addSubview(headerRow)

        callStageContainer.wantsLayer = true
        callStageContainer.layer?.backgroundColor = NSColor(white: 0.07, alpha: 1).cgColor
        callStageContainer.translatesAutoresizingMaskIntoConstraints = false
        callWebView.translatesAutoresizingMaskIntoConstraints = false
        callStageContainer.addSubview(callWebView)
        callStageHeightConstraint = callStageContainer.heightAnchor.constraint(equalToConstant: 0)

        let colMsg = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("msg"))
        colMsg.width = 680
        messagesTable.addTableColumn(colMsg)
        messagesTable.headerView = nil
        messagesTable.rowHeight = 52
        messagesTable.dataSource = self
        messagesTable.delegate = self
        let msgScroll = NSScrollView()
        msgScroll.documentView = messagesTable
        msgScroll.hasVerticalScroller = true
        msgScroll.translatesAutoresizingMaskIntoConstraints = false

        chatInput.placeholderString = "Write a message to room… (Enter to send)"
        chatInput.target = self
        chatInput.action = #selector(sendMessageAction)
        let sendBtn = NSButton(title: "Send", target: self, action: #selector(sendMessageAction))
        sendBtn.bezelStyle = .rounded
        let inputRow = NSStackView(views: [chatInput, sendBtn])
        inputRow.orientation = .horizontal
        inputRow.spacing = 8
        inputRow.translatesAutoresizingMaskIntoConstraints = false

        mainPane.addSubview(header)
        mainPane.addSubview(callStageContainer)
        mainPane.addSubview(msgScroll)
        mainPane.addSubview(inputRow)

        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: mainPane.topAnchor, constant: 28),
            header.leadingAnchor.constraint(equalTo: mainPane.leadingAnchor),
            header.trailingAnchor.constraint(equalTo: mainPane.trailingAnchor),
            header.heightAnchor.constraint(equalToConstant: 56),
            headerRow.leadingAnchor.constraint(equalTo: header.leadingAnchor, constant: 14),
            headerRow.trailingAnchor.constraint(equalTo: header.trailingAnchor, constant: -14),
            headerRow.centerYAnchor.constraint(equalTo: header.centerYAnchor),

            callStageContainer.topAnchor.constraint(equalTo: header.bottomAnchor),
            callStageContainer.leadingAnchor.constraint(equalTo: mainPane.leadingAnchor),
            callStageContainer.trailingAnchor.constraint(equalTo: mainPane.trailingAnchor),
            callStageHeightConstraint,
            callWebView.topAnchor.constraint(equalTo: callStageContainer.topAnchor),
            callWebView.bottomAnchor.constraint(equalTo: callStageContainer.bottomAnchor),
            callWebView.leadingAnchor.constraint(equalTo: callStageContainer.leadingAnchor),
            callWebView.trailingAnchor.constraint(equalTo: callStageContainer.trailingAnchor),

            msgScroll.topAnchor.constraint(equalTo: callStageContainer.bottomAnchor),
            msgScroll.leadingAnchor.constraint(equalTo: mainPane.leadingAnchor),
            msgScroll.trailingAnchor.constraint(equalTo: mainPane.trailingAnchor),
            msgScroll.bottomAnchor.constraint(equalTo: inputRow.topAnchor, constant: -8),

            inputRow.leadingAnchor.constraint(equalTo: mainPane.leadingAnchor, constant: 12),
            inputRow.trailingAnchor.constraint(equalTo: mainPane.trailingAnchor, constant: -12),
            inputRow.bottomAnchor.constraint(equalTo: mainPane.bottomAnchor, constant: -12),
        ])

        split.addArrangedSubview(sidebar)
        split.addArrangedSubview(mainPane)
        split.setHoldingPriority(.defaultHigh, forSubviewAt: 0)

        NSLayoutConstraint.activate([
            split.topAnchor.constraint(equalTo: root.topAnchor),
            split.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            split.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            split.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        ])
    }

    func joinRoom(slug: String, autoStartCall: Bool = true) {
        let room = store.ensureRoom(slug: slug)
        selectedRoom = room
        reloadAll()
        if autoStartCall && !callActive {
            toggleCallAction()
        }
    }

    func reloadAll() {
        roomsTable.reloadData()
        if let r = selectedRoom, let idx = store.rooms.firstIndex(where: { $0.id == r.id }) {
            roomsTable.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false)
            roomTitleLabel.stringValue = r.title
            inviteURLLabel.stringValue = store.inviteLink(for: r)
        }
        messagesTable.reloadData()
        let count = currentMessages().count
        if count > 0 { messagesTable.scrollRowToVisible(count - 1) }
    }

    private func currentMessages() -> [ComChatMessage] {
        guard let r = selectedRoom else { return [] }
        return store.messages(for: r.id)
    }

    // MARK: - Actions

    @objc private func toggleCallAction() {
        guard let r = selectedRoom else { return }
        callActive.toggle()
        if callActive {
            callBtn.title = "End Call"
            callStageHeightConstraint.constant = 340
            if let url = URL(string: store.inviteLink(for: r)) {
                callWebView.load(URLRequest(url: url))
            }
            store.addMessage(roomSlug: r.slug, sender: "COM42", body: "\(store.config.displayName) started a call", isSystem: true)
        } else {
            callBtn.title = "Start Call"
            callStageHeightConstraint.constant = 0
            callWebView.loadHTMLString("", baseURL: nil)
        }
    }

    @objc private func copyInviteAction() {
        guard let r = selectedRoom else { return }
        let link = store.inviteLink(for: r)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        inviteURLLabel.stringValue = "Copied: \(link)"
    }

    @objc private func openInBrowserAction() {
        guard let r = selectedRoom, let url = URL(string: store.inviteLink(for: r)) else { return }
        NSWorkspace.shared.open(url)
    }

    @objc private func sendMessageAction() {
        guard let r = selectedRoom else { return }
        let text = chatInput.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !text.isEmpty else { return }
        chatInput.stringValue = ""
        store.addMessage(roomSlug: r.slug, sender: store.config.displayName, body: text)
    }

    @objc func newRoomAction() {
        let alert = NSAlert()
        alert.messageText = "New Meeting / Chat Room"
        alert.informativeText = "Enter a room name. An instant browser invite link will be generated."
        alert.addButton(withTitle: "Create")
        alert.addButton(withTitle: "Cancel")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 280, height: 24))
        field.placeholderString = "e.g. Design Review"
        alert.accessoryView = field
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        let title = field.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        let slug = store.sanitizeSlug(title.isEmpty ? "call-\(Int.random(in: 100...999))" : title.replacingOccurrences(of: " ", with: "-"))
        selectedRoom = store.ensureRoom(slug: slug, title: title.isEmpty ? slug : title, kind: .meeting)
        reloadAll()
    }

    @objc func joinByLinkAction() {
        let alert = NSAlert()
        alert.messageText = "Join by Invite Link"
        alert.informativeText = "Paste a COM42 invite link (https://…/join/room or com42://join/room)."
        alert.addButton(withTitle: "Join")
        alert.addButton(withTitle: "Cancel")
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 320, height: 24))
        field.placeholderString = "https://meet.off42.app/join/daily-standup"
        alert.accessoryView = field
        guard alert.runModal() == .alertFirstButtonReturn,
              let slug = ComStore.parseInviteSlug(field.stringValue) else { return }
        joinRoom(slug: slug, autoStartCall: true)
    }

    @objc func serverSettingsAction() {
        let alert = NSAlert()
        alert.messageText = "COM42 Server & Identity"
        alert.informativeText = "Use http://localhost:4280 for local testing, or enter your relay/LiveKit server URL for 3+ internet calls."
        alert.addButton(withTitle: "Save")
        alert.addButton(withTitle: "Cancel")
        let box = NSView(frame: NSRect(x: 0, y: 0, width: 340, height: 110))
        let nameF = NSTextField(frame: NSRect(x: 0, y: 80, width: 340, height: 24))
        nameF.stringValue = store.config.displayName
        nameF.placeholderString = "Your Display Name"
        let baseF = NSTextField(frame: NSRect(x: 0, y: 44, width: 340, height: 24))
        baseF.stringValue = store.config.publicBaseURL
        baseF.placeholderString = "Invite Base URL (e.g. https://meet.yourdomain.com)"
        let sfuF = NSTextField(frame: NSRect(x: 0, y: 8, width: 340, height: 24))
        sfuF.stringValue = store.config.sfuWSURL
        sfuF.placeholderString = "LiveKit SFU WebSocket URL (optional, wss://...)"
        [nameF, baseF, sfuF].forEach(box.addSubview)
        alert.accessoryView = box
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        if !nameF.stringValue.trimmingCharacters(in: .whitespaces).isEmpty { store.config.displayName = nameF.stringValue }
        if !baseF.stringValue.trimmingCharacters(in: .whitespaces).isEmpty { store.config.publicBaseURL = baseF.stringValue }
        store.config.sfuWSURL = sfuF.stringValue.trimmingCharacters(in: .whitespaces)
        store.save()
        reloadAll()
    }

    // MARK: - Table DataSource / Delegate

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === roomsTable ? store.rooms.count : currentMessages().count
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if tableView === roomsTable {
            let r = store.rooms[row]
            let cell = NSTableCellView()
            let sym = r.kind == .meeting ? "video.fill" : "number"
            let icon = NSImageView(image: NSImage(systemSymbolName: sym, accessibilityDescription: r.title) ?? NSImage())
            icon.contentTintColor = .controlAccentColor
            let title = NSTextField(labelWithString: r.title)
            title.font = .systemFont(ofSize: 13, weight: .medium)
            let st = NSStackView(views: [icon, title])
            st.orientation = .horizontal
            st.spacing = 8
            st.translatesAutoresizingMaskIntoConstraints = false
            cell.addSubview(st)
            NSLayoutConstraint.activate([
                st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 6),
                st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -6),
                st.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
            ])
            return cell
        }

        let msgs = currentMessages()
        let m = msgs[row]
        let cell = NSTableCellView()
        let head = NSTextField(labelWithString: "\(m.sender)  •  \(m.timestampISO)")
        head.font = .systemFont(ofSize: 11, weight: .semibold)
        head.textColor = m.isSystem ? .systemBlue : .secondaryLabelColor
        let body = NSTextField(wrappingLabelWithString: m.body)
        body.font = .systemFont(ofSize: 13)
        let st = NSStackView(views: [head, body])
        st.orientation = .vertical
        st.alignment = .leading
        st.spacing = 2
        st.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(st)
        NSLayoutConstraint.activate([
            st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 12),
            st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -12),
            st.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard (notification.object as? NSTableView) === roomsTable else { return }
        let row = roomsTable.selectedRow
        guard store.rooms.indices.contains(row) else { return }
        selectedRoom = store.rooms[row]
        reloadAll()
    }
}
