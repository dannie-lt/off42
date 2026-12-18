import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers
import WebKit

// MARK: - Observable State for SwiftUI

enum ComSidebarTab: String, CaseIterable {
    case chats = "Чаты"
    case contacts = "Контакты"
    case calls = "Звонки"
}

final class ComAppState: ObservableObject {
    static let shared = ComAppState()

    @Published var sidebarTab: ComSidebarTab = .chats
    @Published var rooms: [ComRoom] = []
    @Published var selectedRoomId: String?
    @Published var messages: [ComChatMessage] = []
    @Published var activeCounts: [String: Int] = [:]
    @Published var inCallRoomSlug: String? = nil
    @Published var showNewRoomSheet = false
    @Published var showJoinLinkSheet = false
    @Published var showProfileSheet = false
    @Published var showAddContactSheet = false
    @Published var showSettingsSheet = false
    @Published var replyingTo: ComChatMessage? = nil
    @Published var pendingOfflineFile: (room: ComRoom, url: URL)? = nil
    @Published var showOfflineRelayAlert = false
    @Published var showFileTooLargeAlert = false
    @Published var tooLargeFileName = ""
    @Published var copiedToast: String? = nil
    @Published var contactSyncMessage: String? = nil
    @Published var isRegistered: Bool = false
    @Published var myPhone: String = ""
    @Published var myDisplayName: String = ""

    private var chatSyncTimer: Timer?
    private var directoryTimer: Timer?

    init() {
        syncFromStore()
        ComStore.shared.onChange = { [weak self] in
            DispatchQueue.main.async { self?.syncFromStore() }
        }
        LocalCallServer.shared.onActiveCallsChanged = { [weak self] counts in
            DispatchQueue.main.async {
                for (k, v) in counts { self?.activeCounts[k] = v }
            }
        }
        startBackgroundSync()
    }

    private func startBackgroundSync() {
        chatSyncTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            guard let self, self.inCallRoomSlug == nil, let room = self.selectedRoom else { return }
            ComRelayClient.shared.syncChat(room: room) { activePeers in
                self.activeCounts[room.slug] = activePeers
            }
        }
        directoryTimer = Timer.scheduledTimer(withTimeInterval: 30.0, repeats: true) { [weak self] _ in
            guard self != nil else { return }
            ComRelayClient.shared.sendHeartbeat()
            ComRelayClient.shared.matchContacts()
        }
        ComRelayClient.shared.sendHeartbeat()
        ComRelayClient.shared.matchContacts()
    }

    func syncFromStore() {
        let acc = OFF42AccountStore.shared.account
        if acc.isSignedIn {
            ComStore.shared.config.myUserId = acc.userId
            ComStore.shared.config.displayName = acc.displayName
            ComStore.shared.config.myUsername = acc.username
            if !acc.phone.isEmpty { ComStore.shared.config.myPhone = acc.phone }
        }
        rooms = ComStore.shared.rooms
        messages = ComStore.shared.messages
        isRegistered = acc.isSignedIn || ComStore.shared.config.isRegistered
        myPhone = acc.isSignedIn ? acc.primaryEmail : ComStore.shared.config.myPhone
        myDisplayName = acc.isSignedIn ? acc.displayName : ComStore.shared.config.displayName
        if selectedRoomId == nil { selectedRoomId = rooms.first?.id }
    }

    var selectedRoom: ComRoom? {
        rooms.first(where: { $0.id == selectedRoomId }) ?? rooms.first
    }

    func messagesForSelected() -> [ComChatMessage] {
        guard let id = selectedRoom?.id else { return [] }
        return messages.filter { $0.roomId == id }
    }

    func showToast(_ text: String) {
        copiedToast = text
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.4) { [weak self] in
            if self?.copiedToast == text { self?.copiedToast = nil }
        }
    }

    func copyInvite(for room: ComRoom) {
        let link = ComStore.shared.inviteLink(for: room)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        showToast("Ссылка скопирована: \(link)")
    }

    func copyAppInvite(for contact: OFF42Contact) {
        let base = ComStore.shared.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let text = "Привет, \(contact.name)! Присоединяйся к COM42: \(base)"
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        showToast("Приглашение для \(contact.name) скопировано")
    }

    func openSavedMessages() {
        let r = ComStore.shared.ensureSavedMessagesRoom()
        sidebarTab = .chats
        selectedRoomId = r.id
    }

    func openChat(with contact: OFF42Contact, startCall: Bool = false) {
        let r = ComStore.shared.openDirectChat(with: contact)
        sidebarTab = .chats
        selectedRoomId = r.id
        if startCall {
            inCallRoomSlug = r.slug
        }
    }

    func deleteRoom(_ room: ComRoom) {
        if inCallRoomSlug == room.slug { inCallRoomSlug = nil }
        ComStore.shared.rooms.removeAll { $0.id == room.id }
        ComStore.shared.messages.removeAll { $0.roomId == room.id }
        ComStore.shared.save()
        if selectedRoomId == room.id { selectedRoomId = ComStore.shared.rooms.first?.id }
        syncFromStore()
    }

    func syncAddressBookAndMatch() {
        contactSyncMessage = "Синхронизация записной книжки…"
        OFF42ContactStore.shared.importFromMacOSContacts()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
            ComRelayClient.shared.matchContacts { found in
                self.contactSyncMessage = found > 0
                    ? "Найдено в COM42: \(found)"
                    : "Контакты обновлены"
                DispatchQueue.main.asyncAfter(deadline: .now() + 3.0) {
                    self.contactSyncMessage = nil
                }
            }
        }
    }
}

// MARK: - Embedded Full-Window Cinema Call WebView

struct CallWebView: NSViewRepresentable {
    let url: URL
    var onCallEnded: (() -> Void)? = nil

    final class Coordinator: NSObject, WKUIDelegate, WKScriptMessageHandler {
        var onCallEnded: (() -> Void)?
        func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
            decisionHandler(.grant)
        }
        func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
            if let dict = message.body as? [String: Any], (dict["type"] as? String) == "call_ended" {
                DispatchQueue.main.async { self.onCallEnded?() }
            }
        }
    }

    func makeCoordinator() -> Coordinator {
        let c = Coordinator()
        c.onCallEnded = onCallEnded
        return c
    }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.mediaTypesRequiringUserActionForPlayback = []
        cfg.userContentController.add(context.coordinator, name: "com42")
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.uiDelegate = context.coordinator
        wv.load(URLRequest(url: url))
        return wv
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {
        context.coordinator.onCallEnded = onCallEnded
        if nsView.url != url {
            nsView.load(URLRequest(url: url))
        }
    }
}

// MARK: - Cozy Native Telegram-Style Chat Wallpaper (Light & Dark, Retina Vector)

private struct TelegramWallpaperView: View {
    @Environment(\.colorScheme) var scheme

    var body: some View {
        ZStack {
            if scheme == .dark {
                LinearGradient(
                    colors: [
                        Color(red: 0.055, green: 0.086, blue: 0.129),
                        Color(red: 0.078, green: 0.118, blue: 0.176),
                        Color(red: 0.051, green: 0.082, blue: 0.122),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            } else {
                LinearGradient(
                    colors: [
                        Color(red: 0.855, green: 0.918, blue: 0.835),
                        Color(red: 0.902, green: 0.937, blue: 0.875),
                        Color(red: 0.824, green: 0.894, blue: 0.855),
                    ],
                    startPoint: .topLeading,
                    endPoint: .bottomTrailing
                )
            }

            // Subtle crisp geometric & chat motif pattern
            Canvas { ctx, size in
                let step: CGFloat = 76
                let cols = Int(size.width / step) + 2
                let rows = Int(size.height / step) + 2
                let strokeColor = scheme == .dark
                    ? Color.white.opacity(0.04)
                    : Color(red: 0.25, green: 0.42, blue: 0.30).opacity(0.075)
                for r in 0..<rows {
                    for c in 0..<cols {
                        let x = CGFloat(c) * step + (r % 2 == 0 ? 0 : step * 0.5)
                        let y = CGFloat(r) * step
                        let kind = (r * 7 + c * 3) % 4
                        var p = Path()
                        switch kind {
                        case 0: // Chat bubble
                            p.addRoundedRect(in: CGRect(x: x - 9, y: y - 7, width: 18, height: 13), cornerSize: CGSize(width: 4, height: 4))
                        case 1: // Sparkle / star
                            p.move(to: CGPoint(x: x, y: y - 8)); p.addLine(to: CGPoint(x: x, y: y + 8))
                            p.move(to: CGPoint(x: x - 8, y: y)); p.addLine(to: CGPoint(x: x + 8, y: y))
                        case 2: // Paper plane triangle
                            p.move(to: CGPoint(x: x - 8, y: y + 4))
                            p.addLine(to: CGPoint(x: x + 9, y: y - 4))
                            p.addLine(to: CGPoint(x: x - 2, y: y + 8))
                            p.closeSubpath()
                        default: // Soft circle
                            p.addEllipse(in: CGRect(x: x - 6, y: y - 6, width: 12, height: 12))
                        }
                        ctx.stroke(p, with: .color(strokeColor), lineWidth: 1.2)
                    }
                }
            }
        }
    }
}

// MARK: - Main SwiftUI View (Telegram-class Messenger + Cinema-First Calls)

struct ComRootView: View {
    @Environment(\.colorScheme) private var colorScheme
    @ObservedObject var state = ComAppState.shared
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    @State private var draftText = ""
    @State private var searchText = ""
    @State private var hoveredRoomId: String? = nil
    @State private var hoveredMsgId: String? = nil

    private let accent = Color(red: 0.31, green: 0.27, blue: 0.90)

    var filteredRooms: [ComRoom] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return state.rooms }
        return state.rooms.filter { $0.title.lowercased().contains(q) || $0.slug.lowercased().contains(q) }
    }

    var callRooms: [ComRoom] {
        filteredRooms.filter { $0.kind == .meeting }
    }

    var registeredContacts: [OFF42Contact] {
        contactStore.search(searchText).filter(\.isRegisteredInCOM42)
    }

    var inviteContacts: [OFF42Contact] {
        contactStore.search(searchText).filter { !$0.isRegisteredInCOM42 }
    }

    @ObservedObject private var accountStore = OFF42AccountStore.shared

    var body: some View {
        Group {
            if !accountStore.account.isSignedIn {
                // Online apps (Messenger & Calls) require unified Dannie ID; offline OFF42 apps work without login.
                ZStack {
                    TelegramWallpaperView().ignoresSafeArea()
                    VStack(spacing: 16) {
                        Image(systemName: "person.badge.shield.checkmark.fill")
                            .font(.system(size: 42))
                            .foregroundStyle(accent)
                        Text("Вход в COM42")
                            .font(.system(size: 22, weight: .bold))
                        Text("Офлайн-приложения OFF42 работают без регистрации. Для мессенджера, видеозвонков и AI-агента войдите в единый Dannie ID (по email, телефону или DNN ID).")
                            .font(.subheadline)
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                            .frame(maxWidth: 410)
                        HStack(spacing: 10) {
                            Button {
                                accountStore.startOIDCLogin(passportAction: false) { ok in
                                    if ok { state.syncFromStore(); ComRelayClient.shared.matchContacts() }
                                }
                            } label: {
                                Label(accountStore.busy ? "Ожидание браузера…" : "Войти через login.dannie.cc", systemImage: "arrow.up.right.square.fill")
                                    .fontWeight(.semibold)
                            }
                            .buttonStyle(.borderedProminent)
                            .tint(accent)
                            .controlSize(.large)
                            .disabled(accountStore.busy)

                            Button { state.showProfileSheet = true } label: {
                                Label("Email и пароль", systemImage: "envelope.fill")
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.large)
                        }
                        if let err = accountStore.errorMessage {
                            Text(err).font(.caption).foregroundStyle(.red)
                        }
                    }
                    .padding(30)
                    .background(.ultraThinMaterial)
                    .clipShape(RoundedRectangle(cornerRadius: 16))
                    .shadow(color: .black.opacity(0.12), radius: 16, y: 4)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else if let slug = state.inCallRoomSlug,
               let room = state.rooms.first(where: { $0.slug == slug }),
               let url = ComStore.shared.embedCallURL(for: room) {
                // Pure 100% Full-Window Cinema Call — zero sidebar, zero duplicate white header!
                CallWebView(url: url, onCallEnded: {
                    state.inCallRoomSlug = nil
                })
                .ignoresSafeArea()
            } else {
                NavigationSplitView {
                    sidebarView
                        .navigationSplitViewColumnWidth(min: 250, ideal: 280, max: 340)
                } detail: {
                    if let room = state.selectedRoom {
                        chatDetailView(room)
                    } else {
                        welcomeView
                    }
                }
                .toolbar {
                    ToolbarItemGroup(placement: .primaryAction) {
                        Button {
                            let r = ComStore.shared.createQuickMeeting()
                            state.selectedRoomId = r.id
                            state.inCallRoomSlug = r.slug
                            state.copyInvite(for: r)
                        } label: {
                            Label("Быстрый звонок", systemImage: "video.badge.plus")
                        }
                        .help("Создать звонок по ссылке")

                        Button { state.showJoinLinkSheet = true } label: {
                            Label("Войти по ссылке", systemImage: "link")
                        }
                        .help("Войти по ссылке-приглашению")

                        Button { state.showAddContactSheet = true } label: {
                            Label("Новый контакт", systemImage: "person.badge.plus")
                        }
                        .help("Найти или добавить контакт")
                    }
                }
            }
        }
        .sheet(isPresented: $state.showNewRoomSheet) { NewRoomSheet() }
        .sheet(isPresented: $state.showJoinLinkSheet) { JoinLinkSheet() }
        .sheet(isPresented: $state.showProfileSheet) {
            OFF42AccountSheet(onChanged: {
                state.syncFromStore()
                ComRelayClient.shared.matchContacts()
            })
        }
        .sheet(isPresented: $state.showAddContactSheet) { AddContactSheet() }
        .sheet(isPresented: $state.showSettingsSheet) { ServerSettingsSheet() }
        .alert("Файл слишком большой для пересылки через сервер", isPresented: $state.showFileTooLargeAlert) {
            Button("Понятно", role: .cancel) {}
        } message: {
            Text("«\(state.tooLargeFileName)» превышает лимит 8 МБ для временного хранения на сервере. Дождитесь, пока получатель будет онлайн для прямой передачи.")
        }
        .alert("Получатель сейчас не в сети", isPresented: $state.showOfflineRelayAlert) {
            Button("Переслать через сервер") {
                if let pending = state.pendingOfflineFile {
                    executeFileUpload(url: pending.url, to: pending.room)
                }
                state.pendingOfflineFile = nil
            }
            Button("Всегда пересылать") {
                ComStore.shared.config.alwaysRelayWhenOffline = true
                ComStore.shared.save()
                if let pending = state.pendingOfflineFile {
                    executeFileUpload(url: pending.url, to: pending.room)
                }
                state.pendingOfflineFile = nil
            }
            Button("Не отправлять", role: .cancel) {
                state.pendingOfflineFile = nil
            }
        } message: {
            let fname = state.pendingOfflineFile?.url.lastPathComponent ?? "файл"
            Text("Временно разместить «\(fname)» на сервере, чтобы получатель скачал его при входе? После доставки файл автоматически удалится с сервера.")
        }
    }

    // MARK: - Telegram-style Sidebar (Чаты | Контакты | Звонки)

    private var sidebarView: some View {
        VStack(spacing: 0) {
            // Segmented Tabs
            Picker("", selection: $state.sidebarTab) {
                ForEach(ComSidebarTab.allCases, id: \.self) { tab in
                    Text(tab.rawValue).tag(tab)
                }
            }
            .pickerStyle(.segmented)
            .padding(.horizontal, 12)
            .padding(.top, 8)
            .padding(.bottom, 8)

            // Tab Body
            switch state.sidebarTab {
            case .chats:
                chatsListView
            case .contacts:
                contactsListView
            case .calls:
                callsListView
            }
        }
        .searchable(text: $searchText, placement: .sidebar, prompt: "Поиск")
        .safeAreaInset(edge: .bottom) {
            profileFooter
        }
    }

    private var chatsListView: some View {
        List(selection: $state.selectedRoomId) {
            // Pinned Saved Messages ("Избранное") — like Telegram
            Button { state.openSavedMessages() } label: {
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: 8)
                        .fill(accent.opacity(0.16))
                        .frame(width: 34, height: 34)
                        .overlay(Image(systemName: "bookmark.fill").font(.system(size: 13)).foregroundStyle(accent))
                    VStack(alignment: .leading, spacing: 2) {
                        Text("Избранное").font(.system(size: 13, weight: .semibold))
                        Text("Личные заметки и файлы").font(.system(size: 11)).foregroundStyle(.secondary)
                    }
                    Spacer()
                }
                .padding(.vertical, 2)
            }
            .buttonStyle(.plain)

            if !filteredRooms.isEmpty {
                Section("СООБЩЕНИЯ И КОМНАТЫ") {
                    ForEach(filteredRooms.filter { $0.kind != .saved }, id: \.id) { room in
                        roomRow(room, isLive: (state.activeCounts[room.slug] ?? 0) > 0)
                            .tag(room.id)
                    }
                }
            }
        }
        .listStyle(.sidebar)
    }

    private var contactsListView: some View {
        List {
            Section {
                Button { state.syncAddressBookAndMatch() } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "arrow.triangle.2.circlepath.circle.fill")
                            .foregroundStyle(accent)
                        Text(state.contactSyncMessage ?? "Синхронизировать записную книжку Mac")
                            .font(.system(size: 12.5, weight: .medium))
                    }
                }
                .buttonStyle(.plain)

                Button { state.showAddContactSheet = true } label: {
                    HStack(spacing: 8) {
                        Image(systemName: "person.badge.plus")
                            .foregroundStyle(.secondary)
                        Text("Добавить по телефону или @имени…")
                            .font(.system(size: 12.5))
                    }
                }
                .buttonStyle(.plain)
            }

            if !registeredContacts.isEmpty {
                Section("В COM42 (\(registeredContacts.count))") {
                    ForEach(registeredContacts) { c in
                        contactRow(c, registered: true)
                    }
                }
            }

            if !inviteContacts.isEmpty {
                Section("ПРИГЛАСИТЬ ИЗ ЗАПИСНОЙ КНИЖКИ (\(inviteContacts.count))") {
                    ForEach(inviteContacts) { c in
                        contactRow(c, registered: false)
                    }
                }
            } else if registeredContacts.isEmpty {
                Text("Нажмите «Синхронизировать записную книжку Mac», чтобы найти знакомых, которые уже в COM42.")
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .padding(.vertical, 8)
            }
        }
        .listStyle(.sidebar)
    }

    private var callsListView: some View {
        List(selection: $state.selectedRoomId) {
            Section {
                Button {
                    let r = ComStore.shared.createQuickMeeting()
                    state.selectedRoomId = r.id
                    state.inCallRoomSlug = r.slug
                    state.copyInvite(for: r)
                } label: {
                    Label("Создать звонок по ссылке", systemImage: "video.fill")
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(accent)
                }
                .buttonStyle(.plain)

                Button { state.showJoinLinkSheet = true } label: {
                    Label("Войти по ссылке…", systemImage: "link")
                        .font(.system(size: 13))
                }
                .buttonStyle(.plain)
            }

            if !callRooms.isEmpty {
                Section("КОМНАТЫ ЗВОНКОВ") {
                    ForEach(callRooms, id: \.id) { room in
                        roomRow(room, isLive: (state.activeCounts[room.slug] ?? 0) > 0)
                            .tag(room.id)
                    }
                }
            }
        }
        .listStyle(.sidebar)
    }

    @ViewBuilder
    private func contactRow(_ c: OFF42Contact, registered: Bool) -> some View {
        HStack(spacing: 9) {
            ZStack(alignment: .bottomTrailing) {
                Circle()
                    .fill(registered ? accent.opacity(0.18) : Color.secondary.opacity(0.14))
                    .frame(width: 30, height: 30)
                    .overlay(Text(c.displayInitials).font(.system(size: 11, weight: .semibold)).foregroundStyle(registered ? accent : .secondary))
                if registered && c.isOnline == true {
                    Circle().fill(Color.green).frame(width: 8, height: 8)
                        .overlay(Circle().stroke(Color(nsColor: .windowBackgroundColor), lineWidth: 1.5))
                }
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(c.name).font(.system(size: 12.5, weight: .medium)).lineLimit(1)
                let sub = c.username.map { $0.isEmpty ? c.phone : "@\($0)" } ?? (c.phone.isEmpty ? c.email : c.phone)
                if !sub.isEmpty {
                    Text(sub).font(.system(size: 10.5)).foregroundStyle(.secondary).lineLimit(1)
                }
            }
            Spacer()
            if registered {
                Button { state.openChat(with: c, startCall: false) } label: {
                    Image(systemName: "message.fill").font(.system(size: 11.5)).foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .help("Написать")

                Button { state.openChat(with: c, startCall: true) } label: {
                    Image(systemName: "video.fill").font(.system(size: 11.5)).foregroundStyle(accent)
                }
                .buttonStyle(.borderless)
                .help("Видеозвонок")
            } else {
                Button("Пригласить") { state.copyAppInvite(for: c) }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
            }
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
        .onTapGesture {
            if registered { state.openChat(with: c, startCall: false) }
        }
    }

    private var profileFooter: some View {
        VStack(spacing: 0) {
            Divider()
            HStack(spacing: 8) {
                Button { state.showProfileSheet = true } label: {
                    HStack(spacing: 8) {
                        Circle()
                            .fill(state.isRegistered ? Color.green.opacity(0.2) : accent.opacity(0.16))
                            .frame(width: 26, height: 26)
                            .overlay(
                                Image(systemName: state.isRegistered ? "person.fill.checkmark" : "phone.badge.plus")
                                    .font(.system(size: 11))
                                    .foregroundStyle(state.isRegistered ? Color.green : accent)
                            )
                        VStack(alignment: .leading, spacing: 1) {
                            Text(state.isRegistered ? state.myDisplayName : "Войти в OFF42 ID")
                                .font(.system(size: 12, weight: .medium))
                                .lineLimit(1)
                            Text(state.isRegistered ? state.myPhone : "Email · единый аккаунт")
                                .font(.system(size: 10))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                }
                .buttonStyle(.plain)
                Spacer()
                Button { state.showSettingsSheet = true } label: {
                    Image(systemName: "gearshape")
                }
                .buttonStyle(.borderless)
                .help("Настройки сервера")
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
        }
        .background(.ultraThinMaterial)
    }

    @ViewBuilder
    private func roomRow(_ room: ComRoom, isLive: Bool) -> some View {
        HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 8)
                    .fill(isLive ? Color.green.opacity(0.18) : accent.opacity(0.14))
                    .frame(width: 34, height: 34)
                Image(systemName: room.kind == .direct ? "person.fill" : (room.kind == .saved ? "bookmark.fill" : "video.fill"))
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(isLive ? Color.green : accent)
            }
            VStack(alignment: .leading, spacing: 2) {
                HStack {
                    Text(room.title)
                        .font(.system(size: 13, weight: .semibold))
                        .lineLimit(1)
                    Spacer()
                    if let t = room.lastMessageTime, !t.isEmpty {
                        Text(t).font(.system(size: 10.5)).foregroundStyle(.tertiary)
                    }
                }
                if isLive {
                    let c = max(1, state.activeCounts[room.slug] ?? 1)
                    Text("● Идёт звонок (\(c))")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.green)
                } else if let prev = room.lastMessagePreview, !prev.isEmpty {
                    Text(prev)
                        .font(.system(size: 11.5))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                } else {
                    Text("/join/\(room.slug)")
                        .font(.system(size: 11))
                        .foregroundStyle(.tertiary)
                        .lineLimit(1)
                }
            }
            if hoveredRoomId == room.id {
                Button(role: .destructive) { state.deleteRoom(room) } label: {
                    Image(systemName: "trash").font(.system(size: 11))
                }
                .buttonStyle(.borderless)
                .help("Удалить чат")
            }
        }
        .padding(.vertical, 3)
        .onHover { inside in hoveredRoomId = inside ? room.id : nil }
    }

    // MARK: - Welcome Empty State

    private var welcomeView: some View {
        ZStack {
            TelegramWallpaperView()
                .ignoresSafeArea()
            VStack(spacing: 16) {
                Image(systemName: "bubble.left.and.video.fill")
                    .font(.system(size: 38))
                    .foregroundStyle(accent)
                Text("COM42")
                    .font(.system(size: 22, weight: .bold))
                Text("Мессенджер и видеозвонки в одном окне. Войдите по телефону, чтобы найти контакты из записной книжки, или создайте встречу по ссылке для гостей без регистрации.")
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
                HStack(spacing: 10) {
                    Button {
                        let r = ComStore.shared.createQuickMeeting()
                        state.selectedRoomId = r.id
                        state.inCallRoomSlug = r.slug
                        state.copyInvite(for: r)
                    } label: {
                        Label("Встреча по ссылке", systemImage: "video.fill").fontWeight(.semibold)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(accent)
                    .controlSize(.large)

                    if !state.isRegistered {
                        Button { state.showProfileSheet = true } label: {
                            Label("Войти в OFF42 ID", systemImage: "person.crop.circle")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.large)
                    } else {
                        Button {
                            state.sidebarTab = .contacts
                            state.syncAddressBookAndMatch()
                        } label: {
                            Label("Найти контакты", systemImage: "person.2.fill")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.large)
                    }
                }
            }
            .padding(28)
            .background(.ultraThinMaterial)
            .clipShape(RoundedRectangle(cornerRadius: 16))
            .shadow(color: .black.opacity(0.10), radius: 14, y: 4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Telegram-style Chat Detail + 1-Click Cinema Video Call

    @ViewBuilder
    private func chatDetailView(_ room: ComRoom) -> some View {
        let livePeers = state.activeCounts[room.slug] ?? 0
        VStack(spacing: 0) {
            // Clean Chat Header
            HStack(spacing: 12) {
                RoundedRectangle(cornerRadius: 8)
                    .fill(accent.opacity(0.15))
                    .frame(width: 34, height: 34)
                    .overlay(
                        Image(systemName: room.kind == .saved ? "bookmark.fill" : (room.kind == .direct ? "person.fill" : "video.fill"))
                            .font(.system(size: 14, weight: .semibold))
                            .foregroundStyle(accent)
                    )
                VStack(alignment: .leading, spacing: 2) {
                    Text(room.title)
                        .font(.system(size: 15, weight: .bold))
                    Text(state.copiedToast ?? (livePeers > 0 ? "● Идёт звонок (\(livePeers))" : (room.kind == .saved ? "Личные заметки и файлы" : ComStore.shared.inviteLink(for: room))))
                        .font(.system(size: 11.5))
                        .foregroundStyle(state.copiedToast != nil || livePeers > 0 ? Color.green : .secondary)
                        .lineLimit(1)
                }
                Spacer()

                if room.kind != .saved {
                    Button { state.copyInvite(for: room) } label: {
                        Label("Ссылка", systemImage: "doc.on.doc")
                    }
                    .buttonStyle(.bordered)

                    Button {
                        state.inCallRoomSlug = room.slug
                    } label: {
                        Label(livePeers > 0 ? "Присоединиться" : "Видеозвонок", systemImage: "video.fill")
                            .fontWeight(.semibold)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(livePeers > 0 ? .green : accent)
                }
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 11)
            .background(.bar)

            Divider()

            // Live Call Banner if peer started a call in this chat
            if livePeers > 0 && room.kind != .saved {
                HStack(spacing: 10) {
                    Circle().fill(Color.green).frame(width: 8, height: 8)
                    Text("В этом чате идёт видеозвонок (\(livePeers) участн.)")
                        .font(.system(size: 12.5, weight: .medium))
                    Spacer()
                    Button("Присоединиться") { state.inCallRoomSlug = room.slug }
                        .buttonStyle(.borderedProminent)
                        .tint(.green)
                        .controlSize(.small)
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 8)
                .background(Color.green.opacity(0.10))
                Divider()
            }

            // Messages Feed over Cozy Telegram-Style Wallpaper
            ZStack {
                TelegramWallpaperView()
                    .ignoresSafeArea(.container, edges: .horizontal)

                if state.messagesForSelected().isEmpty {
                    VStack(spacing: 8) {
                        Text(room.kind == .saved ? "Здесь можно хранить заметки и файлы" : "Сообщений пока нет")
                            .font(.system(size: 13, weight: .semibold))
                        Text(room.kind == .saved
                             ? "Перетащите файл или напишите сообщение — всё сохранится локально."
                             : "Напишите сообщение или нажмите «Видеозвонок», чтобы позвать собеседника.")
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                    }
                    .padding(.horizontal, 18)
                    .padding(.vertical, 14)
                    .frame(maxWidth: 320)
                    .background(.ultraThinMaterial)
                    .clipShape(RoundedRectangle(cornerRadius: 12))
                    .shadow(color: .black.opacity(0.08), radius: 8, y: 2)
                } else {
                    ScrollViewReader { proxy in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 6) {
                                HStack {
                                    Spacer()
                                    Text("Сегодня")
                                        .font(.system(size: 11, weight: .medium))
                                        .foregroundStyle(colorScheme == .dark ? Color.white.opacity(0.85) : Color.primary.opacity(0.75))
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 3)
                                        .background(.ultraThinMaterial)
                                        .clipShape(Capsule())
                                    Spacer()
                                }
                                .padding(.bottom, 6)

                                ForEach(state.messagesForSelected(), id: \.id) { msg in
                                    messageBubble(msg, in: room).id(msg.id)
                                }
                            }
                            .padding(.horizontal, 18)
                            .padding(.vertical, 14)
                        }
                        .onChange(of: state.messages.count) { _, _ in
                            if let last = state.messagesForSelected().last {
                                withAnimation { proxy.scrollTo(last.id, anchor: .bottom) }
                            }
                        }
                    }
                }
            }

            Divider()

            // Reply Preview Strip
            if let rep = state.replyingTo {
                HStack(spacing: 8) {
                    Rectangle().fill(accent).frame(width: 2.5, height: 26)
                    VStack(alignment: .leading, spacing: 1) {
                        Text("Ответ \(rep.sender)").font(.system(size: 11, weight: .semibold)).foregroundStyle(accent)
                        Text(rep.body).font(.system(size: 11.5)).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    Button { state.replyingTo = nil } label: {
                        Image(systemName: "xmark").font(.system(size: 11))
                    }
                    .buttonStyle(.borderless)
                }
                .padding(.horizontal, 16)
                .padding(.vertical, 6)
                .background(Color(nsColor: .controlBackgroundColor))
            }

            // Clean Composer
            HStack(spacing: 8) {
                Button { attachFile(to: room) } label: {
                    Image(systemName: "paperclip")
                        .font(.system(size: 15))
                        .foregroundStyle(.secondary)
                }
                .buttonStyle(.borderless)
                .help("Прикрепить файл (до 8 МБ через сервер)")

                if room.kind != .saved {
                    Button { sendQuickMeetingInvite(in: room) } label: {
                        Image(systemName: "video.badge.plus")
                            .font(.system(size: 15))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.borderless)
                    .help("Создать и отправить ссылку на встречу (для гостей без регистрации)")
                }

                TextField("Написать сообщение…", text: $draftText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13.5))
                    .onSubmit { sendDraft(in: room) }

                Button { sendDraft(in: room) } label: {
                    Image(systemName: "arrow.up.circle.fill")
                        .font(.system(size: 22))
                        .foregroundStyle(draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? Color.secondary.opacity(0.4) : accent)
                }
                .buttonStyle(.borderless)
                .disabled(draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty)
            }
            .padding(.horizontal, 14)
            .padding(.vertical, 9)
            .background(Color(nsColor: .textBackgroundColor))
            .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.10), lineWidth: 1))
            .padding(12)
        }
    }

    @ViewBuilder
    private func messageBubble(_ msg: ComChatMessage, in room: ComRoom) -> some View {
        let isMine = !msg.isSystem && (msg.sender == ComStore.shared.config.displayName || (!ComStore.shared.config.myUserId.isEmpty && msg.senderId == ComStore.shared.config.myUserId))
        if msg.isSystem {
            HStack {
                Spacer()
                Text(msg.body)
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 10)
                    .padding(.vertical, 4)
                    .background(Color.secondary.opacity(0.10))
                    .clipShape(Capsule())
                Spacer()
            }
            .padding(.vertical, 2)
        } else {
            HStack(alignment: .bottom, spacing: 8) {
                if isMine { Spacer(minLength: 60) }
                VStack(alignment: isMine ? .trailing : .leading, spacing: 4) {
                    VStack(alignment: .leading, spacing: 4) {
                        if !isMine {
                            Text(msg.sender)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(accent)
                        }
                        if let rep = msg.replyPreview, !rep.isEmpty {
                            HStack(spacing: 6) {
                                Rectangle().fill(isMine ? Color.white.opacity(0.6) : accent).frame(width: 2)
                                Text(rep).font(.system(size: 11)).opacity(0.85).lineLimit(1)
                            }
                            .padding(.vertical, 2)
                        }
                        if let att = msg.attachmentName, !att.isEmpty {
                            Button {
                                if let lp = msg.localFilePath, FileManager.default.fileExists(atPath: lp) {
                                    NSWorkspace.shared.open(URL(fileURLWithPath: lp))
                                } else if let fid = msg.fileId {
                                    state.showToast("Скачивание \(att)…")
                                    ComRelayClient.shared.downloadFile(room: room, fileId: fid, fileName: att) { path in
                                        if let path {
                                            ComStore.shared.setLocalFilePath(path, for: msg.id)
                                            NSWorkspace.shared.open(URL(fileURLWithPath: path))
                                        } else {
                                            state.showToast("Файл уже удалён с сервера")
                                        }
                                    }
                                }
                            } label: {
                                HStack(spacing: 7) {
                                    Image(systemName: msg.localFilePath != nil ? "doc.fill" : "arrow.down.doc.fill")
                                    VStack(alignment: .leading, spacing: 1) {
                                        Text(att).font(.system(size: 12.5, weight: .medium)).lineLimit(1)
                                        if let sz = msg.fileSize, sz > 0 {
                                            Text(ByteCountFormatter.string(fromByteCount: Int64(sz), countStyle: .file))
                                                .font(.system(size: 10)).opacity(0.75)
                                        }
                                    }
                                }
                                .padding(.horizontal, 9)
                                .padding(.vertical, 6)
                                .background(Color.black.opacity(0.14))
                                .clipShape(RoundedRectangle(cornerRadius: 7))
                            }
                            .buttonStyle(.plain)
                        }
                        if !msg.body.isEmpty {
                            Text(msg.body)
                                .font(.system(size: 13.5))
                                .textSelection(.enabled)
                        }
                        HStack(spacing: 4) {
                            Spacer()
                            Text(msg.timestampISO)
                                .font(.system(size: 10))
                                .opacity(0.65)
                            if isMine {
                                deliveryCheckmark(msg.deliveryStatus ?? .sent)
                            }
                        }
                    }
                    .padding(.horizontal, 11)
                    .padding(.vertical, 7)
                    .background(
                        isMine
                            ? (colorScheme == .dark ? Color(red: 0.169, green: 0.322, blue: 0.471) : Color(red: 0.937, green: 0.992, blue: 0.871))
                            : (colorScheme == .dark ? Color(red: 0.094, green: 0.145, blue: 0.200) : Color.white)
                    )
                    .foregroundStyle(colorScheme == .dark ? Color.white : Color.primary)
                    .clipShape(RoundedRectangle(cornerRadius: 12))
                    .shadow(color: .black.opacity(colorScheme == .dark ? 0.18 : 0.07), radius: 2, y: 1)

                    // Reactions row
                    if let reacts = msg.reactions, !reacts.isEmpty {
                        HStack(spacing: 4) {
                            ForEach(reacts.keys.sorted(), id: \.self) { emoji in
                                let cnt = reacts[emoji]?.count ?? 0
                                if cnt > 0 {
                                    Button {
                                        ComRelayClient.shared.react(room: room, messageId: msg.id, emoji: emoji)
                                    } label: {
                                        Text("\(emoji) \(cnt)")
                                            .font(.system(size: 11))
                                            .padding(.horizontal, 6)
                                            .padding(.vertical, 2)
                                            .background(Color.secondary.opacity(0.14))
                                            .clipShape(Capsule())
                                    }
                                    .buttonStyle(.plain)
                                }
                            }
                        }
                    }
                }
                .overlay(alignment: isMine ? .topLeading : .topTrailing) {
                    if hoveredMsgId == msg.id {
                        HStack(spacing: 4) {
                            ForEach(["👍", "❤️", "🔥"], id: \.self) { em in
                                Button(em) { ComRelayClient.shared.react(room: room, messageId: msg.id, emoji: em) }
                                    .buttonStyle(.plain).font(.system(size: 11))
                            }
                            Button { state.replyingTo = msg } label: {
                                Image(systemName: "arrowshape.turn.up.left").font(.system(size: 10.5))
                            }
                            .buttonStyle(.borderless)
                            .help("Ответить")
                            if isMine {
                                Button {
                                    ComRelayClient.shared.deleteMessage(room: room, messageId: msg.id)
                                    ComStore.shared.messages.removeAll { $0.id == msg.id }
                                    ComStore.shared.save()
                                    state.syncFromStore()
                                } label: {
                                    Image(systemName: "trash").font(.system(size: 10.5)).foregroundStyle(.red)
                                }
                                .buttonStyle(.borderless)
                            }
                        }
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(.ultraThickMaterial)
                        .clipShape(Capsule())
                        .shadow(radius: 3)
                        .offset(y: -14)
                    }
                }
                .onHover { inside in hoveredMsgId = inside ? msg.id : nil }
                if !isMine { Spacer(minLength: 60) }
            }
        }
    }

    @ViewBuilder
    private func deliveryCheckmark(_ status: ComDeliveryStatus) -> some View {
        let readColor = colorScheme == .dark ? Color(red: 0.45, green: 0.85, blue: 1.0) : Color(red: 0.18, green: 0.62, blue: 0.28)
        let sentColor = colorScheme == .dark ? Color.white.opacity(0.65) : Color(red: 0.28, green: 0.52, blue: 0.32).opacity(0.75)
        switch status {
        case .pending:
            Text("⏱").font(.system(size: 10)).foregroundStyle(sentColor).help("Ожидает отправки")
        case .sent:
            Text("✓").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(sentColor).help("Отправлено на сервер")
        case .delivered:
            Text("✓✓").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(sentColor).help("Доставлено получателю (удалено с сервера)")
        case .read:
            Text("✓✓").font(.system(size: 10.5, weight: .bold)).foregroundStyle(readColor).help("Прочитано")
        }
    }

    private func sendQuickMeetingInvite(in room: ComRoom) {
        let meet = ComStore.shared.createQuickMeeting()
        let link = ComStore.shared.inviteLink(for: meet)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        let text = "Приглашаю на видеовстречу COM42 (вход в браузере без регистрации):\n\(link)"
        let msg = ComStore.shared.addMessage(
            roomSlug: room.slug,
            sender: ComStore.shared.config.displayName,
            body: text,
            deliveryStatus: .pending
        )
        ComRelayClient.shared.sendMessage(room: room, messageId: msg.id, body: text)
        state.showToast("Ссылка на встречу отправлена и скопирована")
    }

    private func sendDraft(in room: ComRoom) {
        let t = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        let rep = state.replyingTo
        draftText = ""
        state.replyingTo = nil
        let msg = ComStore.shared.addMessage(
            roomSlug: room.slug,
            sender: ComStore.shared.config.displayName,
            body: t,
            replyToId: rep?.id,
            replyPreview: rep.map { "\($0.sender): \($0.body.prefix(80))" },
            deliveryStatus: room.kind == .saved ? .read : .pending
        )
        if room.kind != .saved {
            ComRelayClient.shared.sendMessage(room: room, messageId: msg.id, body: t, replyTo: rep)
        }
    }

    private func isPeerOnline(for room: ComRoom) -> Bool {
        if room.kind == .saved { return true }
        if (state.activeCounts[room.slug] ?? 0) > 0 { return true }
        if let peerUid = room.peerUserId,
           let c = OFF42ContactStore.shared.contacts.first(where: { $0.registeredUserId == peerUid }) {
            return c.isOnline == true
        }
        return false
    }

    private func attachFile(to room: ComRoom) {
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }

        if room.kind == .saved {
            let fid = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
            let saved = ComStore.shared.saveLocalFileCopy(from: url, fileId: fid)
            ComStore.shared.addMessage(
                roomSlug: room.slug,
                sender: ComStore.shared.config.displayName,
                body: "",
                attachmentName: url.lastPathComponent,
                fileId: fid,
                fileSize: saved?.size,
                localFilePath: saved?.localPath,
                deliveryStatus: .read
            )
            return
        }

        // Enforce 8 MB ephemeral server relay limit up front
        let fileSize = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
        if fileSize > 8 * 1024 * 1024 {
            state.tooLargeFileName = url.lastPathComponent
            state.showFileTooLargeAlert = true
            return
        }

        if !isPeerOnline(for: room) && !ComStore.shared.config.alwaysRelayWhenOffline {
            state.pendingOfflineFile = (room, url)
            state.showOfflineRelayAlert = true
            return
        }
        executeFileUpload(url: url, to: room)
    }

    private func executeFileUpload(url: URL, to room: ComRoom) {
        let fid = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        let saved = ComStore.shared.saveLocalFileCopy(from: url, fileId: fid)
        let msg = ComStore.shared.addMessage(
            roomSlug: room.slug,
            sender: ComStore.shared.config.displayName,
            body: "",
            attachmentName: url.lastPathComponent,
            fileId: fid,
            fileSize: saved?.size,
            localFilePath: saved?.localPath,
            deliveryStatus: .pending
        )
        state.showToast("Отправка файла \(url.lastPathComponent)…")
        ComRelayClient.shared.uploadFile(room: room, fileId: fid, localURL: url) { res in
            switch res {
            case .success(let sz):
                ComRelayClient.shared.sendMessage(
                    room: room,
                    messageId: msg.id,
                    body: "",
                    attachmentName: url.lastPathComponent,
                    fileId: fid,
                    fileSize: sz
                ) { ok in
                    if ok { state.showToast("Файл отправлен (удалится с сервера после доставки)") }
                }
            case .failure(let err):
                state.showToast(err.localizedDescription)
            }
        }
    }
}

// MARK: - Sheets (Phone Registration, Add Contact, New Room, Join Link, Settings)

private struct ProfileRegisterSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var name = ComStore.shared.config.displayName
    @State private var phone = ComStore.shared.config.myPhone
    @State private var username = ComStore.shared.config.myUsername
    @State private var errorMsg: String? = nil
    @State private var busy = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Профиль COM42").font(.title3.bold())
            Text("Укажите номер телефона — ваши знакомые из записной книжки автоматически найдут вас в COM42 (передаётся только SHA-256 хэш номера).").font(.caption).foregroundStyle(.secondary)
            Form {
                TextField("Ваше имя", text: $name)
                TextField("Телефон (например +7 999 123-45-67)", text: $phone)
                TextField("@username (необязательно)", text: $username)
            }
            .formStyle(.grouped)
            if let errorMsg {
                Text(errorMsg).font(.caption).foregroundStyle(.red)
            }
            HStack {
                Spacer()
                Button("Отмена") { dismiss() }
                Button(busy ? "Сохранение…" : "Сохранить и войти") {
                    busy = true; errorMsg = nil
                    ComRelayClient.shared.register(phone: phone, displayName: name, username: username) { res in
                        busy = false
                        switch res {
                        case .success:
                            ComAppState.shared.syncFromStore()
                            ComRelayClient.shared.matchContacts()
                            dismiss()
                        case .failure(let err):
                            errorMsg = err.localizedDescription
                        }
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(busy || phone.filter(\.isNumber).count < 7)
            }
        }
        .padding(22)
        .frame(width: 430)
    }
}

private struct AddContactSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var name = ""
    @State private var phoneOrUser = ""
    @State private var foundMatches: [[String: Any]] = []
    @State private var searched = false

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Добавить контакт").font(.title3.bold())
            Text("Найти пользователя можно тремя способами: по DNN ID (DNN + 10 цифр), по номеру телефона или по основному email.").font(.caption).foregroundStyle(.secondary)
            TextField("Имя контакта (необязательно)", text: $name).textFieldStyle(.roundedBorder)
            HStack {
                TextField("DNN-1234567890, телефон или основной email", text: $phoneOrUser).textFieldStyle(.roundedBorder)
                Button("Найти") {
                    ComRelayClient.shared.lookupUser(phoneOrUser) { arr in
                        foundMatches = arr
                        searched = true
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(phoneOrUser.trimmingCharacters(in: .whitespaces).isEmpty)
            }
            if !foundMatches.isEmpty {
                ForEach(0..<foundMatches.count, id: \.self) { i in
                    let m = foundMatches[i]
                    let dn = (m["displayName"] as? String) ?? "Пользователь"
                    let pe = (m["primaryEmail"] as? String) ?? ""
                    let uid = (m["userId"] as? String) ?? ""
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(dn).fontWeight(.semibold)
                            Text(pe.isEmpty ? uid : "\(pe) · \(uid)")
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        Spacer()
                        Button("Добавить в список") {
                            let c = OFF42Contact(
                                id: "u-\(uid)",
                                name: name.isEmpty ? dn : name,
                                email: pe,
                                phone: OFF42Contact.normalizePhone(phoneOrUser),
                                company: "",
                                com42Slug: "",
                                favorite: false,
                                source: "local",
                                registeredUserId: uid,
                                username: m["username"] as? String,
                                isOnline: m["online"] as? Bool
                            )
                            OFF42ContactStore.shared.upsert(c)
                            ComAppState.shared.openChat(with: c, startCall: false)
                            dismiss()
                        }
                        .buttonStyle(.borderedProminent)
                    }
                    .padding(8)
                    .background(Color.green.opacity(0.10))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                }
            } else if searched {
                Text("Пока не зарегистрирован в COM42 — можно сохранить в записную книжку, и он автоматически появится, когда войдёт со своим телефоном.")
                    .font(.caption).foregroundStyle(.secondary)
            }
            HStack {
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Сохранить контакт") {
                    let norm = OFF42Contact.normalizePhone(phoneOrUser)
                    let c = OFF42Contact(
                        id: UUID().uuidString,
                        name: name.isEmpty ? phoneOrUser : name,
                        email: "",
                        phone: norm.isEmpty ? phoneOrUser : norm,
                        company: "",
                        com42Slug: "",
                        favorite: false,
                        source: "local"
                    )
                    OFF42ContactStore.shared.upsert(c)
                    ComRelayClient.shared.matchContacts()
                    ComAppState.shared.sidebarTab = .contacts
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
                .disabled(phoneOrUser.trimmingCharacters(in: .whitespaces).isEmpty)
            }
        }
        .padding(22)
        .frame(width: 430)
    }
}

private struct NewRoomSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var title = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Новая видеовстреча").font(.title3.bold())
            TextField("Название комнаты (например, Планёрка)", text: $title).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Создать и начать") {
                    let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
                    let slug = ComStore.shared.sanitizeSlug(clean.isEmpty ? "meet-\(Int.random(in: 100...999))" : clean)
                    let r = ComStore.shared.ensureRoom(slug: slug, title: clean.isEmpty ? slug : clean, kind: .meeting, asHost: true)
                    ComAppState.shared.selectedRoomId = r.id
                    ComAppState.shared.inCallRoomSlug = r.slug
                    ComAppState.shared.copyInvite(for: r)
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(22)
        .frame(width: 380)
    }
}

private struct JoinLinkSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var link = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Войти по приглашению").font(.title3.bold())
            TextField("https://com.off42.cc/join/… или com42://join/…", text: $link).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Подключиться") {
                    if let slug = ComStore.parseInviteSlug(link) {
                        let r = ComStore.shared.ensureRoom(slug: slug, asHost: false)
                        ComAppState.shared.selectedRoomId = r.id
                        ComAppState.shared.inCallRoomSlug = r.slug
                    }
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(22)
        .frame(width: 400)
    }
}

private struct ServerSettingsSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var name = ComStore.shared.config.displayName
    @State private var baseURL = ComStore.shared.config.publicBaseURL
    @State private var sfuURL = ComStore.shared.config.sfuWSURL
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Настройки сервера COM42").font(.title3.bold())
            Form {
                TextField("Ваше имя", text: $name)
                TextField("Адрес сервера", text: $baseURL)
                TextField("WebSocket / SFU", text: $sfuURL)
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Сохранить") {
                    ComStore.shared.config.displayName = name
                    ComStore.shared.config.publicBaseURL = baseURL
                    ComStore.shared.config.sfuWSURL = sfuURL
                    ComStore.shared.save()
                    ComAppState.shared.syncFromStore()
                    dismiss()
                }
                .buttonStyle(.borderedProminent)
            }
        }
        .padding(22)
        .frame(width: 430)
    }
}

// MARK: - Window Controller Wrapper

final class ComWindowController: NSWindowController {
    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1160, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "COM42"
        win.titlebarAppearsTransparent = true
        win.titleVisibility = .hidden
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 820, height: 540)
        win.contentViewController = NSHostingController(rootView: ComRootView())
        win.center()
        super.init(window: win)
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func joinRoom(slug: String, autoStartCall: Bool = true) {
        let r = ComStore.shared.ensureRoom(slug: slug, asHost: false)
        ComAppState.shared.selectedRoomId = r.id
        if autoStartCall { ComAppState.shared.inCallRoomSlug = r.slug }
    }
    @objc func newRoomAction() { ComAppState.shared.showNewRoomSheet = true }
    @objc func joinByLinkAction() { ComAppState.shared.showJoinLinkSheet = true }
    @objc func serverSettingsAction() { ComAppState.shared.showSettingsSheet = true }
}
