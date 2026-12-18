import AppKit
import WebKit

private extension NSColor {
    static let comAccent = NSColor(srgbRed: 0x4F / 255.0, green: 0x46 / 255.0, blue: 0xE5 / 255.0, alpha: 1)
    static let comAccentSoft = NSColor(srgbRed: 0x63 / 255.0, green: 0x66 / 255.0, blue: 0xF1 / 255.0, alpha: 0.14)
}

private func makeAvatarBadge(name: String, size: CGFloat = 32) -> NSView {
    let v = NSView()
    v.wantsLayer = true
    let palette: [NSColor] = [
        NSColor(srgbRed: 0.31, green: 0.27, blue: 0.90, alpha: 1),
        NSColor(srgbRed: 0.06, green: 0.52, blue: 0.92, alpha: 1),
        NSColor(srgbRed: 0.05, green: 0.58, blue: 0.42, alpha: 1),
        NSColor(srgbRed: 0.88, green: 0.24, blue: 0.36, alpha: 1),
        NSColor(srgbRed: 0.85, green: 0.47, blue: 0.02, alpha: 1),
    ]
    let hash = abs(name.unicodeScalars.reduce(0) { $0 &* 31 &+ Int($1.value) })
    v.layer?.backgroundColor = palette[hash % palette.count].cgColor
    v.layer?.cornerRadius = size / 2
    v.translatesAutoresizingMaskIntoConstraints = false
    v.widthAnchor.constraint(equalToConstant: size).isActive = true
    v.heightAnchor.constraint(equalToConstant: size).isActive = true

    let parts = name.split(separator: " ")
    let initials: String = if parts.count >= 2 {
        String(parts[0].prefix(1) + parts[1].prefix(1)).uppercased()
    } else {
        String(name.prefix(2)).uppercased()
    }
    let lbl = NSTextField(labelWithString: initials.isEmpty ? "C" : initials)
    lbl.font = .systemFont(ofSize: size * 0.38, weight: .bold)
    lbl.textColor = .white
    lbl.alignment = .center
    lbl.translatesAutoresizingMaskIntoConstraints = false
    v.addSubview(lbl)
    NSLayoutConstraint.activate([
        lbl.centerXAnchor.constraint(equalTo: v.centerXAnchor),
        lbl.centerYAnchor.constraint(equalTo: v.centerYAnchor),
    ])
    return v
}

final class ComWindowController: NSWindowController, NSWindowDelegate, NSToolbarDelegate, NSTableViewDataSource, NSTableViewDelegate, WKUIDelegate {
    private let store = ComStore.shared
    private var selectedRoom: ComRoom?
    private var callActive = false
    private var isReloading = false

    private let splitVC = NSSplitViewController()
    private let roomsTable = NSTableView()
    private let messagesTable = NSTableView()
    private let roomTitleLabel = NSTextField(labelWithString: "Select a Room")
    private let inviteURLLabel = NSTextField(labelWithString: "")
    private let serverStatusPill = NSTextField(labelWithString: "● Ready")
    private let callBtn = NSButton(title: "Start Call", target: nil, action: nil)
    private let chatInput = NSTextField()

    private let callStageContainer = NSView()
    private var callStageHeightConstraint: NSLayoutConstraint!
    private var callWebView: WKWebView?

    private enum TB {
        static let newRoom = NSToolbarItem.Identifier("newRoom")
        static let joinLink = NSToolbarItem.Identifier("joinLink")
        static let copyLink = NSToolbarItem.Identifier("copyLink")
        static let browser = NSToolbarItem.Identifier("browser")
        static let settings = NSToolbarItem.Identifier("settings")
    }

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1120, height: 740),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "COM42"
        win.subtitle = "Chat & Instant Browser Calls"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 820, height: 540)
        win.center()
        super.init(window: win)
        win.delegate = self

        let tb = NSToolbar(identifier: "COM42Toolbar")
        tb.delegate = self
        tb.displayMode = .iconOnly
        win.toolbar = tb

        buildSplitLayout()
        win.contentViewController = splitVC

        store.onChange = { [weak self] in self?.reloadAll() }
        selectedRoom = store.rooms.first
        reloadAll()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    // MARK: - NSToolbar

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.toggleSidebar, .sidebarTrackingSeparator, TB.newRoom, TB.joinLink, .flexibleSpace, TB.copyLink, TB.browser, TB.settings]
    }

    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        toolbarDefaultItemIdentifiers(toolbar)
    }

    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier itemIdentifier: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let item = NSToolbarItem(itemIdentifier: itemIdentifier)
        switch itemIdentifier {
        case TB.newRoom:
            item.label = "New Room"
            item.toolTip = "Create a new meeting or chat room (⌘N)"
            item.image = NSImage(systemSymbolName: "square.and.pencil", accessibilityDescription: "New Room")
            item.target = self; item.action = #selector(newRoomAction)
        case TB.joinLink:
            item.label = "Join Link"
            item.toolTip = "Join a meeting by invite link (⌘J)"
            item.image = NSImage(systemSymbolName: "link.badge.plus", accessibilityDescription: "Join Link")
            item.target = self; item.action = #selector(joinByLinkAction)
        case TB.copyLink:
            item.label = "Copy Invite"
            item.toolTip = "Copy browser guest invite link"
            item.image = NSImage(systemSymbolName: "doc.on.doc", accessibilityDescription: "Copy Invite")
            item.target = self; item.action = #selector(copyInviteAction)
        case TB.browser:
            item.label = "Open Browser"
            item.toolTip = "Open guest call link in browser"
            item.image = NSImage(systemSymbolName: "safari", accessibilityDescription: "Open in Browser")
            item.target = self; item.action = #selector(openInBrowserAction)
        case TB.settings:
            item.label = "Server"
            item.toolTip = "Configure relay / LiveKit SFU server (⌘,)"
            item.image = NSImage(systemSymbolName: "gearshape", accessibilityDescription: "Server Settings")
            item.target = self; item.action = #selector(serverSettingsAction)
        default: return nil
        }
        return item
    }

    // MARK: - Split Layout

    private func buildSplitLayout() {
        // Sidebar VC
        let sideVC = NSViewController()
        let sideView = NSView()
        sideVC.view = sideView

        let colRoom = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("room"))
        colRoom.width = 210
        roomsTable.addTableColumn(colRoom)
        roomsTable.headerView = nil
        roomsTable.style = .sourceList
        roomsTable.rowHeight = 36
        roomsTable.dataSource = self
        roomsTable.delegate = self

        let sideScroll = NSScrollView()
        sideScroll.documentView = roomsTable
        sideScroll.drawsBackground = false
        sideScroll.hasVerticalScroller = true
        sideScroll.translatesAutoresizingMaskIntoConstraints = false

        serverStatusPill.font = .systemFont(ofSize: 11, weight: .medium)
        serverStatusPill.textColor = .systemGreen
        serverStatusPill.translatesAutoresizingMaskIntoConstraints = false

        sideView.addSubview(sideScroll)
        sideView.addSubview(serverStatusPill)
        NSLayoutConstraint.activate([
            sideScroll.topAnchor.constraint(equalTo: sideView.topAnchor),
            sideScroll.leadingAnchor.constraint(equalTo: sideView.leadingAnchor),
            sideScroll.trailingAnchor.constraint(equalTo: sideView.trailingAnchor),
            sideScroll.bottomAnchor.constraint(equalTo: serverStatusPill.topAnchor, constant: -8),
            serverStatusPill.leadingAnchor.constraint(equalTo: sideView.leadingAnchor, constant: 16),
            serverStatusPill.trailingAnchor.constraint(equalTo: sideView.trailingAnchor, constant: -12),
            serverStatusPill.bottomAnchor.constraint(equalTo: sideView.bottomAnchor, constant: -12),
        ])

        // Main Workspace VC
        let mainVC = NSViewController()
        let mainView = NSView()
        mainView.wantsLayer = true
        mainVC.view = mainView

        // Clean Room Header Card
        let headerCard = NSView()
        headerCard.wantsLayer = true
        headerCard.layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
        headerCard.translatesAutoresizingMaskIntoConstraints = false

        roomTitleLabel.font = .systemFont(ofSize: 17, weight: .bold)
        inviteURLLabel.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        inviteURLLabel.textColor = .secondaryLabelColor
        inviteURLLabel.lineBreakMode = .byTruncatingMiddle

        let titleCol = NSStackView(views: [roomTitleLabel, inviteURLLabel])
        titleCol.orientation = .vertical
        titleCol.alignment = .leading
        titleCol.spacing = 2

        callBtn.bezelStyle = .rounded
        callBtn.contentTintColor = .white
        callBtn.bezelColor = .comAccent
        callBtn.image = NSImage(systemSymbolName: "video.fill", accessibilityDescription: "Call")
        callBtn.imagePosition = .imageLeading
        callBtn.target = self
        callBtn.action = #selector(toggleCallAction)

        let copyPill = NSButton(title: "Copy Invite Link", image: NSImage(systemSymbolName: "link", accessibilityDescription: "Copy") ?? NSImage(), target: self, action: #selector(copyInviteAction))
        copyPill.bezelStyle = .rounded
        copyPill.imagePosition = .imageLeading

        let headerRow = NSStackView(views: [titleCol, NSView(), copyPill, callBtn])
        headerRow.orientation = .horizontal
        headerRow.spacing = 10
        headerRow.alignment = .centerY
        headerRow.translatesAutoresizingMaskIntoConstraints = false
        headerCard.addSubview(headerRow)

        let headerSep = NSBox()
        headerSep.boxType = .separator
        headerSep.translatesAutoresizingMaskIntoConstraints = false

        // Collapsible Call Stage
        callStageContainer.wantsLayer = true
        callStageContainer.layer?.backgroundColor = NSColor(white: 0.08, alpha: 1).cgColor
        callStageContainer.translatesAutoresizingMaskIntoConstraints = false
        callStageHeightConstraint = callStageContainer.heightAnchor.constraint(equalToConstant: 0)

        // Messages Stream
        let colMsg = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("msg"))
        colMsg.width = 720
        messagesTable.addTableColumn(colMsg)
        messagesTable.headerView = nil
        messagesTable.usesAutomaticRowHeights = true
        messagesTable.selectionHighlightStyle = .none
        messagesTable.intercellSpacing = NSSize(width: 0, height: 8)
        messagesTable.backgroundColor = .clear
        messagesTable.dataSource = self
        messagesTable.delegate = self

        let msgScroll = NSScrollView()
        msgScroll.documentView = messagesTable
        msgScroll.hasVerticalScroller = true
        msgScroll.drawsBackground = false
        msgScroll.contentInsets = NSEdgeInsets(top: 12, left: 0, bottom: 12, right: 0)
        msgScroll.translatesAutoresizingMaskIntoConstraints = false

        // Rounded Composer Bar
        let composerBar = NSView()
        composerBar.wantsLayer = true
        composerBar.layer?.backgroundColor = NSColor.controlBackgroundColor.cgColor
        composerBar.layer?.cornerRadius = 12
        composerBar.layer?.borderWidth = 1
        composerBar.layer?.borderColor = NSColor.separatorColor.cgColor
        composerBar.translatesAutoresizingMaskIntoConstraints = false

        chatInput.isBordered = false
        chatInput.drawsBackground = false
        chatInput.focusRingType = .none
        chatInput.font = .systemFont(ofSize: 13.5)
        chatInput.placeholderString = "Write a message to room… (Enter to send)"
        chatInput.target = self
        chatInput.action = #selector(sendMessageAction)
        chatInput.translatesAutoresizingMaskIntoConstraints = false

        let sendBtn = NSButton(image: NSImage(systemSymbolName: "arrow.up.circle.fill", accessibilityDescription: "Send") ?? NSImage(), target: self, action: #selector(sendMessageAction))
        sendBtn.isBordered = false
        sendBtn.contentTintColor = .comAccent
        sendBtn.symbolConfiguration = .init(pointSize: 22, weight: .semibold)
        sendBtn.translatesAutoresizingMaskIntoConstraints = false

        composerBar.addSubview(chatInput)
        composerBar.addSubview(sendBtn)
        NSLayoutConstraint.activate([
            chatInput.leadingAnchor.constraint(equalTo: composerBar.leadingAnchor, constant: 14),
            chatInput.trailingAnchor.constraint(equalTo: sendBtn.leadingAnchor, constant: -8),
            chatInput.centerYAnchor.constraint(equalTo: composerBar.centerYAnchor),
            sendBtn.trailingAnchor.constraint(equalTo: composerBar.trailingAnchor, constant: -8),
            sendBtn.centerYAnchor.constraint(equalTo: composerBar.centerYAnchor),
            composerBar.heightAnchor.constraint(equalToConstant: 44),
        ])

        mainView.addSubview(headerCard)
        mainView.addSubview(headerSep)
        mainView.addSubview(callStageContainer)
        mainView.addSubview(msgScroll)
        mainView.addSubview(composerBar)

        NSLayoutConstraint.activate([
            headerCard.topAnchor.constraint(equalTo: mainView.safeAreaLayoutGuide.topAnchor),
            headerCard.leadingAnchor.constraint(equalTo: mainView.leadingAnchor),
            headerCard.trailingAnchor.constraint(equalTo: mainView.trailingAnchor),
            headerCard.heightAnchor.constraint(equalToConstant: 62),
            headerRow.leadingAnchor.constraint(equalTo: headerCard.leadingAnchor, constant: 20),
            headerRow.trailingAnchor.constraint(equalTo: headerCard.trailingAnchor, constant: -20),
            headerRow.centerYAnchor.constraint(equalTo: headerCard.centerYAnchor),

            headerSep.topAnchor.constraint(equalTo: headerCard.bottomAnchor),
            headerSep.leadingAnchor.constraint(equalTo: mainView.leadingAnchor),
            headerSep.trailingAnchor.constraint(equalTo: mainView.trailingAnchor),

            callStageContainer.topAnchor.constraint(equalTo: headerSep.bottomAnchor),
            callStageContainer.leadingAnchor.constraint(equalTo: mainView.leadingAnchor),
            callStageContainer.trailingAnchor.constraint(equalTo: mainView.trailingAnchor),
            callStageHeightConstraint,

            msgScroll.topAnchor.constraint(equalTo: callStageContainer.bottomAnchor),
            msgScroll.leadingAnchor.constraint(equalTo: mainView.leadingAnchor),
            msgScroll.trailingAnchor.constraint(equalTo: mainView.trailingAnchor),
            msgScroll.bottomAnchor.constraint(equalTo: composerBar.topAnchor, constant: -10),

            composerBar.leadingAnchor.constraint(equalTo: mainView.leadingAnchor, constant: 18),
            composerBar.trailingAnchor.constraint(equalTo: mainView.trailingAnchor, constant: -18),
            composerBar.bottomAnchor.constraint(equalTo: mainView.bottomAnchor, constant: -14),
        ])

        let sideItem = NSSplitViewItem(sidebarWithViewController: sideVC)
        sideItem.minimumThickness = 210
        sideItem.maximumThickness = 270
        let mainItem = NSSplitViewItem(viewController: mainVC)
        mainItem.minimumThickness = 520
        splitVC.addSplitViewItem(sideItem)
        splitVC.addSplitViewItem(mainItem)
    }

    // MARK: - Reload (Recursion-Safe!)

    func joinRoom(slug: String, autoStartCall: Bool = true) {
        let room = store.ensureRoom(slug: slug)
        selectedRoom = room
        reloadAll()
        if autoStartCall && !callActive { toggleCallAction() }
    }

    func reloadAll() {
        guard !isReloading else { return }
        isReloading = true
        defer { isReloading = false }

        roomsTable.reloadData()
        if let r = selectedRoom, let idx = store.rooms.firstIndex(where: { $0.id == r.id }) {
            if roomsTable.selectedRow != idx {
                roomsTable.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false)
            }
            roomTitleLabel.stringValue = r.title
            inviteURLLabel.stringValue = store.inviteLink(for: r)
        }
        serverStatusPill.stringValue = LocalCallServer.shared.isRunning ? "● Local Relay :4280" : "● Offline Ready"
        messagesTable.reloadData()
        let count = currentMessages().count
        if count > 0 { messagesTable.scrollRowToVisible(count - 1) }
    }

    private func currentMessages() -> [ComChatMessage] {
        guard let r = selectedRoom else { return [] }
        return store.messages(for: r.id)
    }

    // MARK: - Actions

    func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
        decisionHandler(.grant)
    }

    @objc private func toggleCallAction() {
        guard let r = selectedRoom else { return }
        callActive.toggle()
        if callActive {
            callBtn.title = "End Call"
            callBtn.bezelColor = .systemRed
            callStageHeightConstraint.constant = 340
            if callWebView == nil {
                let cfg = WKWebViewConfiguration()
                cfg.mediaTypesRequiringUserActionForPlayback = []
                let wv = WKWebView(frame: .zero, configuration: cfg)
                wv.uiDelegate = self
                wv.translatesAutoresizingMaskIntoConstraints = false
                callStageContainer.addSubview(wv)
                NSLayoutConstraint.activate([
                    wv.topAnchor.constraint(equalTo: callStageContainer.topAnchor),
                    wv.bottomAnchor.constraint(equalTo: callStageContainer.bottomAnchor),
                    wv.leadingAnchor.constraint(equalTo: callStageContainer.leadingAnchor),
                    wv.trailingAnchor.constraint(equalTo: callStageContainer.trailingAnchor),
                ])
                callWebView = wv
            }
            if let url = URL(string: store.inviteLink(for: r)) {
                callWebView?.load(URLRequest(url: url))
            }
            store.addMessage(roomSlug: r.slug, sender: "COM42", body: "\(store.config.displayName) started a call", isSystem: true)
        } else {
            callBtn.title = "Start Call"
            callBtn.bezelColor = .comAccent
            callStageHeightConstraint.constant = 0
            callWebView?.loadHTMLString("", baseURL: nil)
        }
    }

    @objc private func copyInviteAction() {
        guard let r = selectedRoom else { return }
        let link = store.inviteLink(for: r)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        inviteURLLabel.stringValue = "Copied ✓  \(link)"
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
        alert.messageText = "New Meeting or Room"
        alert.informativeText = "An instant browser guest invite link will be generated automatically."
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
        alert.informativeText = "Use http://localhost:4280 locally, or enter your relay/LiveKit server URL for 3+ internet calls."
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
        sfuF.placeholderString = "LiveKit SFU WebSocket URL (wss://...)"
        [nameF, baseF, sfuF].forEach(box.addSubview)
        alert.accessoryView = box
        guard alert.runModal() == .alertFirstButtonReturn else { return }
        if !nameF.stringValue.trimmingCharacters(in: .whitespaces).isEmpty { store.config.displayName = nameF.stringValue }
        if !baseF.stringValue.trimmingCharacters(in: .whitespaces).isEmpty { store.config.publicBaseURL = baseF.stringValue }
        store.config.sfuWSURL = sfuF.stringValue.trimmingCharacters(in: .whitespaces)
        store.save()
        reloadAll()
    }

    // MARK: - Tables

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === roomsTable ? store.rooms.count : currentMessages().count
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if tableView === roomsTable {
            let r = store.rooms[row]
            let cell = NSTableCellView()
            let sym = r.kind == .meeting ? "video.fill" : "number"
            let icon = NSImageView(image: NSImage(systemSymbolName: sym, accessibilityDescription: r.title) ?? NSImage())
            icon.contentTintColor = .comAccent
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

        let m = currentMessages()[row]
        let cell = NSTableCellView()
        let avatar = makeAvatarBadge(name: m.sender, size: 32)
        let senderLbl = NSTextField(labelWithString: m.sender)
        senderLbl.font = .systemFont(ofSize: 13, weight: .semibold)
        let timeLbl = NSTextField(labelWithString: m.timestampISO)
        timeLbl.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        timeLbl.textColor = .tertiaryLabelColor
        let topRow = NSStackView(views: [senderLbl, timeLbl])
        topRow.orientation = .horizontal
        topRow.spacing = 6
        topRow.alignment = .firstBaseline

        let bodyLbl = NSTextField(wrappingLabelWithString: m.body)
        bodyLbl.font = .systemFont(ofSize: 13.5)
        bodyLbl.textColor = m.isSystem ? .secondaryLabelColor : .labelColor

        let textCol = NSStackView(views: [topRow, bodyLbl])
        textCol.orientation = .vertical
        textCol.alignment = .leading
        textCol.spacing = 3

        let card = NSView()
        card.wantsLayer = true
        if m.isSystem {
            card.layer?.backgroundColor = NSColor.comAccentSoft.cgColor
            card.layer?.cornerRadius = 10
        }
        card.translatesAutoresizingMaskIntoConstraints = false

        let rowStack = NSStackView(views: [avatar, textCol])
        rowStack.orientation = .horizontal
        rowStack.alignment = .top
        rowStack.spacing = 12
        rowStack.translatesAutoresizingMaskIntoConstraints = false
        card.addSubview(rowStack)
        cell.addSubview(card)

        NSLayoutConstraint.activate([
            card.topAnchor.constraint(equalTo: cell.topAnchor, constant: 2),
            card.bottomAnchor.constraint(equalTo: cell.bottomAnchor, constant: -2),
            card.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 16),
            card.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -16),
            rowStack.topAnchor.constraint(equalTo: card.topAnchor, constant: 8),
            rowStack.bottomAnchor.constraint(equalTo: card.bottomAnchor, constant: -8),
            rowStack.leadingAnchor.constraint(equalTo: card.leadingAnchor, constant: 10),
            rowStack.trailingAnchor.constraint(equalTo: card.trailingAnchor, constant: -10),
        ])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !isReloading, (notification.object as? NSTableView) === roomsTable else { return }
        let row = roomsTable.selectedRow
        guard store.rooms.indices.contains(row) else { return }
        selectedRoom = store.rooms[row]
        reloadAll()
    }
}
