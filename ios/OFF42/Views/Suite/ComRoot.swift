import SwiftUI

/// COM42 — chats and voice/video calls on com.off42.cc, as the Mac app (iPhone and iPad, Apple design system).
/// iPad: a split view (Chats / Contacts / Calls beside the conversation); iPhone: the same as a stack. A call covers
/// the whole screen and can be minimised to a bar over the chats while its audio and video keep running.
struct ComRoot: View {
    @StateObject private var state = ComAppState.shared
    @ObservedObject private var contacts = ComContactStore.shared
    @State private var compactColumn: NavigationSplitViewColumn = .sidebar
    @State private var columns: NavigationSplitViewVisibility = .all
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(AppModel.self) private var model

    /// The COM42 app owns its navigation; inside the combined OFF42 app the screens sit in that app's stack.
    private static let standalone = (Bundle.main.object(forInfoDictionaryKey: "OFF42Sections") as? [String])?.count == 1

    var body: some View {
        ZStack(alignment: .top) {
            // A minimised call is a bar above the app (as the iPhone's call bar): the screens move down under it.
            VStack(spacing: 0) {
                if state.callRoom != nil && state.callCollapsed {
                    ComCallCapsule(state: state).padding(.top, 4).padding(.bottom, 2)
                        .transition(.move(edge: .top).combined(with: .opacity))
                }
                navigation
            }

            if state.callRoom != nil {
                // The call keeps running while minimised: its web view stays in the hierarchy, out of sight and touch.
                ComCallScreen(state: state)
                    .opacity(state.callCollapsed ? 0.001 : 1)
                    .allowsHitTesting(!state.callCollapsed)
                    .accessibilityHidden(state.callCollapsed)
                    .frame(width: state.callCollapsed ? 1 : nil, height: state.callCollapsed ? 1 : nil)
                    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                    .transition(.opacity)
                    .zIndex(10)
            }
            if let ring = state.incomingCall {
                ComIncomingBanner(state: state, call: ring).padding(.top, 8)
                    .transition(.move(edge: .top).combined(with: .opacity)).zIndex(30)
            }
            if let toast = state.toast {
                VStack { Spacer(); KitToast(text: toast, identifier: "com-toast").padding(.bottom, 90) }
                    .transition(.move(edge: .bottom).combined(with: .opacity)).zIndex(40).allowsHitTesting(false)
            }
        }
        .animation(.spring(duration: 0.3), value: state.callRoom?.id)
        .animation(.spring(duration: 0.3), value: state.callCollapsed)
        // Inside the combined OFF42 app its navigation bar sits above this view: hidden while a call fills the screen.
        .toolbar(state.callRoom != nil && !state.callCollapsed ? .hidden : .automatic, for: .navigationBar)
        .onChange(of: state.selectedRoomId) { _, id in if id != nil { compactColumn = .detail } }
        // com42:// links, contact cards, invitations and shared files: routed here by AppModel.open(url:).
        .onAppear { if let url = model.takeIncoming(for: .com) { state.handleIncoming(url: url) } }
        .onChange(of: model.suiteIncoming) { _, _ in if let url = model.takeIncoming(for: .com) { state.handleIncoming(url: url) } }
        .onContinueUserActivity(NSUserActivityTypeBrowsingWeb) { activity in
            if let url = activity.webpageURL { state.handleIncoming(url: url) }
        }
        .sheet(item: $state.pendingShare) { share in ComShareToChatSheet(state: state, share: share) }
        .sheet(isPresented: $state.showNewMeeting) { ComNewMeetingSheet(state: state) }
        .sheet(isPresented: $state.showJoinLink) { ComJoinLinkSheet(state: state) }
        .sheet(isPresented: $state.showAddContact) { ComAddContactSheet(state: state) }
        .sheet(isPresented: $state.showSettings) { ComSettingsSheet(state: state) }
        .modifier(ComSafetyPresenter(state: state))
        .sheet(isPresented: $state.showTerms) { ComTermsSheet(state: state) }
        .background { ComShortcuts(state: state) }
    }
}

extension ComRoot {
    /// iPad (regular width): the sidebar beside the conversation. iPhone: a stack, the chat pushed over the lists.
    @ViewBuilder var navigation: some View {
        if sizeClass == .regular && Self.standalone {
            NavigationSplitView(columnVisibility: $columns, preferredCompactColumn: $compactColumn) {
                ComSidebar(state: state, contacts: contacts)
                    .navigationSplitViewColumnWidth(min: 300, ideal: 340, max: 420)
            } detail: {
                NavigationStack {
                    if let room = state.selectedRoom {
                        ComChatView(state: state, room: room).id(room.id)
                    } else {
                        ComWelcome(state: state)
                    }
                }
            }
        } else if Self.standalone {
            NavigationStack { compactLists }
        } else if let room = state.selectedRoom {
            // Inside the combined OFF42 app (its own stack around this screen): the chat replaces the lists in place,
            // so the call layer above stays on top of it.
            ComChatView(state: state, room: room).id(room.id)
                .navigationBarBackButtonHidden(true)
                .toolbar {
                    ToolbarItem(placement: .topBarLeading) {
                        Button { state.selectedRoomId = nil } label: { KitIcon(name: "back", side: 22) }
                            .accessibilityLabel(tr("com_chats"))
                            .accessibilityIdentifier("com-chat-back")
                    }
                }
        } else {
            ComSidebar(state: state, contacts: contacts)
        }
    }

    private var compactLists: some View {
        ComSidebar(state: state, contacts: contacts)
            .navigationDestination(item: $state.selectedRoomId) { id in
                if let room = state.rooms.first(where: { $0.id == id }) { ComChatView(state: state, room: room).id(room.id) }
            }
    }
}

/// iPad keyboard shortcuts (the Mac's File menu): ⌘N New Meeting, ⌘J Join by Link, ⌘, Settings.
private struct ComShortcuts: View {
    @ObservedObject var state: ComAppState

    var body: some View {
        Group {
            Button(tr("com_new_meeting")) { state.showNewMeeting = true }.keyboardShortcut("n", modifiers: .command)
            Button(tr("com_join_by_link")) { state.showJoinLink = true }.keyboardShortcut("j", modifiers: .command)
            Button(tr("com_settings")) { state.showSettings = true }.keyboardShortcut(",", modifiers: .command)
        }
        .opacity(0)
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
    }
}

// MARK: - Sidebar: Chats | Contacts | Calls

struct ComSidebar: View {
    @ObservedObject var state: ComAppState
    @ObservedObject var contacts: ComContactStore
    @State private var search = ""

    var body: some View {
        List(selection: $state.selectedRoomId) {
            Section {
                KitSegments(items: ComTab.allCases.map { ($0, $0.title) }, selection: $state.tab, identifier: "com-tabs",
                            segmentIdentifiers: ComTab.allCases.map { "com-tab-\($0.rawValue)" })
                    .listRowInsets(EdgeInsets(top: 4, leading: 16, bottom: 8, trailing: 16))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
            }
            switch state.tab {
            case .chats: chats
            case .contacts: contactsList
            case .calls: calls
            }
        }
        .listStyle(.sidebar)
        .searchable(text: $search, placement: .navigationBarDrawer(displayMode: .automatic), prompt: tr("com_search"))
        .navigationTitle(state.tab.title)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button { state.showSettings = true } label: { KitIcon(name: "settings", side: 22) }
                    .accessibilityLabel(tr("com_settings"))
                    .accessibilityIdentifier("com-settings")
            }
            ToolbarItem(placement: .topBarTrailing) { newMenu }
        }
    }

    private var newMenu: some View {
        Menu {
            Button { state.showAddContact = true } label: { Label(tr("com_new_chat"), suite: "comment") }
            Button { startQuickMeeting(audioOnly: false) } label: { Label(tr("com_meeting_by_link"), suite: "video") }
                .accessibilityIdentifier("com-new-quick-meeting")
            Button { state.showNewMeeting = true } label: { Label(tr("com_new_meeting_ellipsis"), suite: "video.badge.plus") }
            Divider()
            Button { state.showJoinLink = true } label: { Label(tr("com_join_by_link_ellipsis"), suite: "link") }
                .accessibilityIdentifier("com-join-link")
        } label: {
            KitIcon(name: "plus", side: 22)
        }
        .accessibilityLabel(tr("com_new_chat_or_call"))
        .accessibilityIdentifier("com-new-menu")
    }

    private func startQuickMeeting(audioOnly: Bool) {
        state.startQuickMeeting(audioOnly: audioOnly)
    }

    private var query: String { search.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() }

    private func matches(_ room: ComRoom) -> Bool {
        query.isEmpty || room.title.lowercased().contains(query) || room.slug.contains(query)
            || (room.lastMessagePreview ?? "").lowercased().contains(query)
    }

    // MARK: Chats

    @ViewBuilder private var chats: some View {
        Section {
            Button { state.openSavedMessages() } label: {
                HStack(spacing: 12) {
                    ComAvatar(kind: .saved, title: "", size: 44)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(tr("com_saved_messages")).font(.body.weight(.semibold)).foregroundStyle(Theme.text)
                        Text(tr("com_saved_messages_detail")).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                }
            }
            .accessibilityIdentifier("com-saved-messages")
            let rooms = state.rooms.filter { $0.kind != .saved && matches($0) }
            ForEach(rooms) { room in
                ComRoomRow(state: state, room: room).tag(room.id)
                    .swipeActions {
                        Button(role: .destructive) { state.deleteRoom(room) } label: { Label(tr("com_delete_chat"), suite: "trash") }
                    }
                    .contextMenu {
                        if room.kind != .direct {
                            Button { state.copyInvite(for: room) } label: { Label(tr("com_copy_link"), suite: "link") }
                        }
                        Button(role: .destructive) { state.deleteRoom(room) } label: { Label(tr("com_delete_chat"), suite: "trash") }
                    }
            }
        }
        if state.rooms.filter({ $0.kind != .saved }).isEmpty {
            Section {
                ComEmptyState(symbol: "comment", title: tr("com_no_chats"), detail: tr("com_no_chats_detail"))
                    .frame(maxWidth: .infinity)
                    .listRowBackground(Color.clear)
            }
        }
    }

    // MARK: Contacts

    @ViewBuilder private var contactsList: some View {
        let found = contacts.search(search)
        let registered = found.filter(\.isRegisteredInCOM42)
        let others = found.filter { !$0.isRegisteredInCOM42 }
        Section {
            ComContactsExchangeMenu(state: state, contacts: contacts)
            Button { state.showAddContact = true } label: {
                Label { Text(tr("com_add_by_phone")) } icon: { KitIcon(name: "person", side: 20) }
            }
            .accessibilityIdentifier("com-add-contact")
        }
        if !registered.isEmpty {
            Section(tr("com_on_com42")) {
                ForEach(registered) { c in ComContactRow(state: state, contact: c, registered: true) }
            }
        }
        if !others.isEmpty {
            Section(tr("com_invite_from_contacts")) {
                ForEach(others) { c in
                    ComContactRow(state: state, contact: c, registered: false)
                        .swipeActions {
                            Button(role: .destructive) { contacts.delete(c.id) } label: { Label(tr("com_delete"), suite: "trash") }
                        }
                }
            }
        } else if registered.isEmpty {
            Section {
                Text(tr("com_contacts_hint")).font(.footnote).foregroundStyle(Theme.sub)
            }
        }
    }

    // MARK: Calls (new and recent)

    @ViewBuilder private var calls: some View {
        Section {
            Button { startQuickMeeting(audioOnly: false) } label: {
                Label { Text(tr("com_new_call_by_link")).fontWeight(.semibold) } icon: { KitIcon(name: "video", side: 20) }
            }
            .accessibilityIdentifier("com-calls-new")
            Button { startQuickMeeting(audioOnly: true) } label: {
                Label { Text(tr("com_new_voice_call_by_link")) } icon: { KitIcon(name: "phone", side: 20) }
            }
            .accessibilityIdentifier("com-calls-new-voice")
            Button { state.showJoinLink = true } label: {
                Label { Text(tr("com_join_by_link_ellipsis")) } icon: { KitIcon(name: "link", side: 20) }
            }
            .accessibilityIdentifier("com-calls-join")
            Button { state.scheduleNewCall() } label: {
                Label { Text(tr("com_schedule_call")) } icon: { KitIcon(name: "calendar", side: 20) }
            }
            .accessibilityIdentifier("com-calls-schedule")
        }
        let log = state.callLog.filter { matches($0.room) }
        if !log.isEmpty {
            Section(tr("com_recent")) {
                ForEach(log) { entry in ComCallLogRow(state: state, entry: entry) }
            }
        }
        let rooms = state.rooms.filter { $0.kind == .meeting && matches($0) }
        if !rooms.isEmpty {
            Section(tr("com_call_rooms")) {
                ForEach(rooms) { room in ComRoomRow(state: state, room: room).tag(room.id) }
            }
        }
    }
}

// MARK: - Rows

struct ComRoomRow: View {
    @ObservedObject var state: ComAppState
    let room: ComRoom

    var body: some View {
        let live = (state.activeCounts[room.slug] ?? 0) > 0 || state.callRoom?.slug == room.slug
        HStack(spacing: 12) {
            ZStack(alignment: .bottomTrailing) {
                ComAvatar(kind: room.kind, title: room.title, size: 44, tint: live ? .green : Theme.accent)
                if room.kind == .direct && state.isPeerOnline(room.peerUserId) {
                    Circle().fill(Color.green).frame(width: 11, height: 11)
                        .overlay(Circle().stroke(Theme.background, lineWidth: 2))
                        .accessibilityLabel(tr("com_online"))
                }
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack(alignment: .firstTextBaseline) {
                    Text(room.title).font(.body.weight(.semibold)).lineLimit(1)
                    Spacer(minLength: 4)
                    if let t = room.lastMessageTime, !t.isEmpty {
                        Text(t).font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                    }
                }
                if live {
                    Text(tr("com_call_in_progress", max(1, state.activeCounts[room.slug] ?? 1)))
                        .font(.subheadline.weight(.medium)).foregroundStyle(.green).lineLimit(1)
                } else if let prev = room.lastMessagePreview, !prev.isEmpty {
                    Text(ComSystemText.display(prev)).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(2)
                } else {
                    Text(verbatim: "/join/\(room.slug)").font(.subheadline).foregroundStyle(Theme.dim).lineLimit(1)
                }
            }
        }
        .padding(.vertical, 2)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("com-room-\(room.slug)")
    }
}

struct ComContactRow: View {
    @ObservedObject var state: ComAppState
    let contact: ComContact
    let registered: Bool

    var body: some View {
        HStack(spacing: 12) {
            ZStack(alignment: .bottomTrailing) {
                ComAvatar(kind: .direct, title: contact.name, size: 40, tint: registered ? Theme.accent : Theme.sub)
                if registered && !ComBlockList.shared.isBlocked(id: contact.registeredUserId)
                    && (contact.isOnline == true || state.isPeerOnline(contact.registeredUserId)) {
                    Circle().fill(Color.green).frame(width: 10, height: 10).overlay(Circle().stroke(Theme.background, lineWidth: 2))
                }
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(contact.name).font(.body.weight(.medium)).lineLimit(1)
                if !contact.subtitle.isEmpty { Text(contact.subtitle).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1) }
            }
            Spacer(minLength: 4)
            if registered {
                rowButton("comment", tr("com_message"), "com-contact-message") { state.openChat(with: contact) }
                rowButton("phone", tr("com_voice_call"), "com-contact-voice") { state.openChat(with: contact, startCall: true, audioOnly: true) }
                rowButton("video", tr("com_video_call"), "com-contact-video") { state.openChat(with: contact, startCall: true, audioOnly: false) }
            } else {
                ShareLink(item: state.appInvite(for: contact)) { Text(tr("com_invite")) }
                    .buttonStyle(ComCardButtonStyle(primary: false))
                    .accessibilityIdentifier("com-contact-invite")
            }
        }
        .contentShape(Rectangle())
        .onTapGesture { if registered { state.openChat(with: contact) } }
        .contextMenu {
            Button { ComSystemUI.shared.addToContacts(contact) } label: {
                Label(tr("com_add_to_contacts"), systemImage: "person.crop.circle.badge.plus")
            }
            if let file = ComVCard.file(for: [contact]) {
                ShareLink(item: file) { Label(tr("com_share_contact"), systemImage: "square.and.arrow.up") }
            }
            if registered && !ComBlockList.shared.isBlocked(id: contact.registeredUserId) {
                Button { state.scheduleCall(in: state.store.openDirectChat(with: contact)) } label: {
                    Label(tr("com_schedule_call"), systemImage: "calendar.badge.plus")
                }
            }
            if let person = ComPeople.contact(contact) {
                Divider()
                ComPersonMenuItems(state: state, person: person)
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-contact-\(contact.id)")
    }

    private func rowButton(_ symbol: String, _ label: String, _ id: String, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            KitIcon(name: symbol, side: 20).foregroundStyle(Theme.accentText)
                .frame(width: 36, height: 36)
                .background(Theme.accent.opacity(0.12), in: Circle())
        }
        .buttonStyle(.borderless)
        .accessibilityLabel(label)
        .accessibilityIdentifier(id)
    }
}

struct ComCallLogRow: View {
    @ObservedObject var state: ComAppState
    let entry: ComCallLogEntry

    var body: some View {
        HStack(spacing: 12) {
            ComAvatar(kind: entry.room.kind, title: entry.room.title, size: 40, tint: entry.isMissed ? .red : Theme.accent)
            VStack(alignment: .leading, spacing: 1) {
                Text(entry.room.title).font(.body.weight(.medium)).foregroundStyle(entry.isMissed ? Color.red : Theme.text).lineLimit(1)
                HStack(spacing: 4) {
                    Image(suite: icon, side: 13)
                    Text(entry.text).lineLimit(1)
                }
                .font(.subheadline).foregroundStyle(Theme.sub)
            }
            Spacer(minLength: 4)
            Text(entry.time).font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
            Button { state.startCall(in: entry.room, audioOnly: entry.kind == .missedVoice) } label: {
                KitIcon(name: entry.kind == .missedVoice ? "phone" : "video", side: 20).foregroundStyle(Theme.accentText)
                    .frame(width: 36, height: 36)
            }
            .buttonStyle(.borderless)
            .accessibilityLabel(tr("com_call_back"))
            .accessibilityIdentifier("com-log-call")
        }
        .contentShape(Rectangle())
        .onTapGesture { state.selectedRoomId = entry.room.id }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-log-\(entry.id)")
    }

    private var icon: String {
        switch entry.kind {
        case .missedVoice: return "phone.arrow.down.left"
        case .missedVideo: return "video"
        case .joined: return "phone.arrow.up.right"
        default: return "phone.down"
        }
    }
}

// MARK: - Welcome (no chat selected, iPad)

struct ComWelcome: View {
    @ObservedObject var state: ComAppState

    var body: some View {
        VStack(spacing: 18) {
            ComEmptyState(symbol: "comment", title: "COM42", detail: tr("com_welcome_detail"))
            HStack(spacing: 10) {
                Button { state.startQuickMeeting() } label: { Label(tr("com_meeting_by_link"), suite: "video.fill") }
                    .buttonStyle(ComCardButtonStyle(primary: true))
                    .accessibilityIdentifier("com-welcome-meeting")
                Button { state.showJoinLink = true } label: { Label(tr("com_join_by_link_ellipsis"), suite: "link") }
                    .buttonStyle(ComCardButtonStyle(primary: false))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Theme.grouped)
    }
}
