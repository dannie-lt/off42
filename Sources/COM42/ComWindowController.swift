import AppKit
import Combine
import SwiftUI
import WebKit

// MARK: - Observable State for SwiftUI

final class ComAppState: ObservableObject {
    static let shared = ComAppState()

    @Published var rooms: [ComRoom] = []
    @Published var selectedRoomId: String?
    @Published var messages: [ComChatMessage] = []
    @Published var activeCounts: [String: Int] = [:]
    @Published var inCallRoomSlug: String? = nil
    @Published var showLeaveWarning = false
    @Published var showNewRoomSheet = false
    @Published var showJoinLinkSheet = false
    @Published var showSettingsSheet = false
    @Published var copiedToast: String? = nil

    init() {
        syncFromStore()
        ComStore.shared.onChange = { [weak self] in
            DispatchQueue.main.async { self?.syncFromStore() }
        }
        LocalCallServer.shared.onActiveCallsChanged = { [weak self] counts in
            DispatchQueue.main.async {
                self?.activeCounts = counts
                // If the call we were in just auto-closed (0 peers left), close local stage too
                if let slug = self?.inCallRoomSlug, (counts[slug] ?? 0) == 0 {
                    // Keep stage open only while user is in lobby; actual auto-close happens on leave
                }
            }
        }
    }

    func syncFromStore() {
        rooms = ComStore.shared.rooms
        messages = ComStore.shared.messages
        if selectedRoomId == nil { selectedRoomId = rooms.first?.id }
    }

    var selectedRoom: ComRoom? {
        rooms.first(where: { $0.id == selectedRoomId }) ?? rooms.first
    }

    func messagesForSelected() -> [ComChatMessage] {
        guard let id = selectedRoom?.id else { return [] }
        return messages.filter { $0.roomId == id }
    }

    func copyInvite(for room: ComRoom) {
        let link = ComStore.shared.inviteLink(for: room)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        copiedToast = "Ссылка скопирована: \(link)"
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.2) { [weak self] in
            if self?.copiedToast?.contains(link) == true { self?.copiedToast = nil }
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
}

// MARK: - Embedded Call Stage WebView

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

// MARK: - Main SwiftUI View (Teams / Meet / Linear Quality)

struct ComRootView: View {
    @ObservedObject var state = ComAppState.shared
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    @State private var draftText = ""
    @State private var searchText = ""
    @State private var hoveredRoomId: String? = nil

    private let accent = Color(red: 0.31, green: 0.27, blue: 0.90)

    var filteredRooms: [ComRoom] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if q.isEmpty { return state.rooms }
        return state.rooms.filter { $0.title.lowercased().contains(q) || $0.slug.lowercased().contains(q) }
    }

    var activeRooms: [ComRoom] {
        filteredRooms.filter { (state.activeCounts[$0.slug] ?? 0) > 0 || state.inCallRoomSlug == $0.slug }
    }

    var body: some View {
        Group {
            if let slug = state.inCallRoomSlug,
               let room = state.rooms.first(where: { $0.slug == slug }),
               let url = ComStore.shared.embedCallURL(for: room) {
                // Pure 100% Full-Window Cinema Call — zero sidebar, zero duplicate white header!
                CallWebView(url: url, onCallEnded: {
                    state.inCallRoomSlug = nil
                })
                .ignoresSafeArea()
            } else {
                NavigationSplitView {
            List(selection: $state.selectedRoomId) {
                if !activeRooms.isEmpty {
                    Section("ИДУТ СЕЙЧАС") {
                        ForEach(activeRooms, id: \.id) { room in
                            roomRow(room, isLive: true)
                                .tag(room.id)
                        }
                    }
                }
                if !filteredRooms.isEmpty {
                    Section("МОИ ЗВОНКИ") {
                        ForEach(filteredRooms, id: \.id) { room in
                            roomRow(room, isLive: (state.activeCounts[room.slug] ?? 0) > 0)
                                .tag(room.id)
                        }
                    }
                }
                if !contactStore.contacts.isEmpty {
                    Section("КОНТАКТЫ") {
                        ForEach(contactStore.search(searchText)) { c in
                            HStack(spacing: 8) {
                                Circle()
                                    .fill(accent.opacity(0.18))
                                    .frame(width: 26, height: 26)
                                    .overlay(Text(c.displayInitials).font(.system(size: 10, weight: .bold)).foregroundStyle(accent))
                                VStack(alignment: .leading, spacing: 1) {
                                    Text(c.name).font(.system(size: 12.5, weight: .medium)).lineLimit(1)
                                    if !c.email.isEmpty {
                                        Text(c.email).font(.system(size: 10.5)).foregroundStyle(.secondary).lineLimit(1)
                                    }
                                }
                                Spacer()
                                Button {
                                    let r = ComStore.shared.ensureRoom(slug: c.directCallSlug, title: c.name, kind: .meeting)
                                    state.selectedRoomId = r.id
                                    state.inCallRoomSlug = r.slug
                                    state.copyInvite(for: r)
                                } label: {
                                    Image(systemName: "video.fill").font(.system(size: 11)).foregroundStyle(accent)
                                }
                                .buttonStyle(.borderless)
                                .help("Позвонить \(c.name)")
                            }
                            .padding(.vertical, 2)
                        }
                    }
                }
            }
            .listStyle(.sidebar)
            .searchable(text: $searchText, placement: .sidebar, prompt: "Поиск комнат")
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 8) {
                    Divider()
                    HStack {
                        Circle()
                            .fill(LocalCallServer.shared.isRunning ? Color.green : Color.orange)
                            .frame(width: 8, height: 8)
                        Text(ComStore.shared.config.publicBaseURL.replacingOccurrences(of: "https://", with: ""))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                        Spacer()
                        Button { state.showSettingsSheet = true } label: {
                            Image(systemName: "gearshape")
                        }
                        .buttonStyle(.borderless)
                        .help("Настройки сервера (LiveKit / Relay)")
                    }
                    .padding(.horizontal, 14)
                    .padding(.bottom, 10)
                }
                .background(.ultraThinMaterial)
            }
            .navigationSplitViewColumnWidth(min: 220, ideal: 250, max: 300)
        } detail: {
            if let room = state.selectedRoom {
                roomDetail(room)
            } else {
                VStack(spacing: 16) {
                    Image(systemName: "video.fill")
                        .font(.system(size: 38))
                        .foregroundStyle(accent)
                    Text("COM42")
                        .font(.system(size: 22, weight: .bold))
                    Text("Создайте звонок и отправьте ссылку собеседнику — он подключится прямо в браузере без установки.")
                        .font(.subheadline)
                        .foregroundStyle(.secondary)
                        .multilineTextAlignment(.center)
                        .frame(maxWidth: 360)
                    HStack(spacing: 10) {
                        Button {
                            let r = ComStore.shared.createQuickMeeting()
                            state.selectedRoomId = r.id
                            state.inCallRoomSlug = r.slug
                            state.copyInvite(for: r)
                        } label: {
                            Label("Создать звонок", systemImage: "video.fill")
                                .fontWeight(.semibold)
                        }
                        .buttonStyle(.borderedProminent)
                        .tint(accent)
                        .controlSize(.large)

                        Button { state.showJoinLinkSheet = true } label: {
                            Label("Войти по ссылке", systemImage: "link")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.large)
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                if state.inCallRoomSlug == nil {
                    Button { state.showNewRoomSheet = true } label: {
                        Label("Новая встреча", systemImage: "plus.circle.fill")
                    }
                    Button { state.showJoinLinkSheet = true } label: {
                        Label("Войти по ссылке", systemImage: "link.badge.plus")
                    }
                }
            }
        }
            }
        }
        .sheet(isPresented: $state.showNewRoomSheet) { NewRoomSheet() }
        .sheet(isPresented: $state.showJoinLinkSheet) { JoinLinkSheet() }
        .sheet(isPresented: $state.showSettingsSheet) { ServerSettingsSheet() }
        .alert("Завершить участие в конференции?", isPresented: $state.showLeaveWarning) {
            Button("Остаться", role: .cancel) {}
            Button("Выйти и закрыть", role: .destructive) {
                if let slug = state.inCallRoomSlug {
                    state.inCallRoomSlug = nil
                    ComStore.shared.addMessage(roomSlug: slug, sender: "COM42", body: "Вы вышли из звонка. Если участников больше нет, конференция закрывается автоматически.", isSystem: true)
                }
            }
        } message: {
            let cnt = state.inCallRoomSlug.flatMap { state.activeCounts[$0] } ?? 0
            Text(cnt <= 1
                 ? "Вы последний участник этой конференции. После выхода она закроется автоматически."
                 : "Вы выйдете из видеозвонка. Конференция закроется автоматически, когда выйдут все остальные участники.")
        }
    }

    @ViewBuilder
    private func roomRow(_ room: ComRoom, isLive: Bool) -> some View {
        HStack(spacing: 10) {
            ZStack {
                RoundedRectangle(cornerRadius: 8)
                    .fill(isLive ? Color.green.opacity(0.18) : accent.opacity(0.14))
                    .frame(width: 30, height: 30)
                Image(systemName: room.kind == .meeting ? "video.fill" : "number")
                    .font(.system(size: 13, weight: .semibold))
                    .foregroundStyle(isLive ? Color.green : accent)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(room.title)
                    .font(.system(size: 13, weight: .semibold))
                    .lineLimit(1)
                if isLive {
                    let c = max(1, state.activeCounts[room.slug] ?? 1)
                    Text("● В эфире: \(c) участн.")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.green)
                } else {
                    Text("/join/\(room.slug)")
                        .font(.system(size: 11))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                }
            }
            Spacer()
            if hoveredRoomId == room.id {
                Button { state.copyInvite(for: room) } label: {
                    Image(systemName: "link")
                        .font(.system(size: 11))
                }
                .buttonStyle(.borderless)
                .help("Скопировать ссылку")

                Button(role: .destructive) { state.deleteRoom(room) } label: {
                    Image(systemName: "trash")
                        .font(.system(size: 11))
                }
                .buttonStyle(.borderless)
                .help("Удалить комнату")
            }
        }
        .padding(.vertical, 3)
        .onHover { inside in hoveredRoomId = inside ? room.id : nil }
    }

    @ViewBuilder
    private func roomDetail(_ room: ComRoom) -> some View {
        let isThisCallOpen = (state.inCallRoomSlug == room.slug)
        VStack(spacing: 0) {
            // Modern Header Bar
            HStack(spacing: 14) {
                VStack(alignment: .leading, spacing: 3) {
                    HStack(spacing: 8) {
                        Text(room.title)
                            .font(.system(size: 18, weight: .bold))
                        if (state.activeCounts[room.slug] ?? 0) > 0 {
                            Text("● LIVE \(state.activeCounts[room.slug] ?? 1)")
                                .font(.system(size: 11, weight: .bold))
                                .padding(.horizontal, 8)
                                .padding(.vertical, 3)
                                .background(Color.green.opacity(0.18))
                                .foregroundStyle(.green)
                                .clipShape(Capsule())
                        }
                    }
                    Text(state.copiedToast ?? ComStore.shared.inviteLink(for: room))
                        .font(.system(size: 11.5, design: .monospaced))
                        .foregroundStyle(state.copiedToast != nil ? Color.green : .secondary)
                        .lineLimit(1)
                }
                Spacer()
                Button { state.copyInvite(for: room) } label: {
                    Label("Ссылка", systemImage: "doc.on.doc")
                }
                .buttonStyle(.bordered)

                Button {
                    if let u = URL(string: ComStore.shared.inviteLink(for: room)) { NSWorkspace.shared.open(u) }
                } label: {
                    Label("В браузере", systemImage: "safari")
                }
                .buttonStyle(.bordered)

                Button {
                    if isThisCallOpen {
                        state.showLeaveWarning = true
                    } else {
                        state.inCallRoomSlug = room.slug
                    }
                } label: {
                    Label(isThisCallOpen ? "Выйти" : "Начать звонок", systemImage: isThisCallOpen ? "phone.down.fill" : "video.fill")
                        .fontWeight(.semibold)
                }
                .buttonStyle(.borderedProminent)
                .tint(isThisCallOpen ? .red : accent)
            }
            .padding(.horizontal, 20)
            .padding(.vertical, 14)
            .background(.bar)

            Divider()

            // Live Video Stage (Full Teams/Meet Cinema View when in call)
            if isThisCallOpen, let url = ComStore.shared.embedCallURL(for: room) {
                CallWebView(url: url)
                    .frame(minHeight: 380, maxHeight: .infinity)
            } else {
                // Clean Chat Feed when not in full-stage call
                ScrollViewReader { proxy in
                    ScrollView {
                        LazyVStack(alignment: .leading, spacing: 12) {
                            ForEach(state.messagesForSelected(), id: \.id) { msg in
                                messageRow(msg).id(msg.id)
                            }
                        }
                        .padding(20)
                    }
                    .onChange(of: state.messages.count) { _, _ in
                        if let last = state.messagesForSelected().last {
                            withAnimation { proxy.scrollTo(last.id, anchor: .bottom) }
                        }
                    }
                }

                // Floating Rounded Message Composer
                HStack(spacing: 10) {
                    TextField("Написать сообщение в \(room.title)…", text: $draftText)
                        .textFieldStyle(.plain)
                        .font(.system(size: 14))
                        .onSubmit { sendDraft(room: room) }
                    Button { sendDraft(room: room) } label: {
                        Image(systemName: "arrow.up.circle.fill")
                            .font(.system(size: 24))
                            .foregroundStyle(draftText.trimmingCharacters(in: .whitespaces).isEmpty ? Color.secondary.opacity(0.4) : accent)
                    }
                    .buttonStyle(.plain)
                    .disabled(draftText.trimmingCharacters(in: .whitespaces).isEmpty)
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(Color(NSColor.controlBackgroundColor), in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(Color.primary.opacity(0.10), lineWidth: 1))
                .padding(.horizontal, 16)
                .padding(.bottom, 14)
            }
        }
    }

    @ViewBuilder
    private func messageRow(_ msg: ComChatMessage) -> some View {
        if msg.isSystem {
            HStack {
                Spacer()
                Text("\(msg.body)  •  \(msg.timestampISO)")
                    .font(.system(size: 11.5, weight: .medium))
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 5)
                    .background(Color.primary.opacity(0.05), in: Capsule())
                Spacer()
            }
        } else {
            HStack(alignment: .top, spacing: 12) {
                Circle()
                    .fill(accent.opacity(0.85))
                    .frame(width: 30, height: 30)
                    .overlay(Text(String(msg.sender.prefix(2)).uppercased()).font(.system(size: 11, weight: .semibold)).foregroundStyle(.white))
                VStack(alignment: .leading, spacing: 4) {
                    HStack(alignment: .firstTextBaseline, spacing: 8) {
                        Text(msg.sender).font(.system(size: 13.5, weight: .semibold))
                        Text(msg.timestampISO).font(.system(size: 11)).foregroundStyle(.tertiary)
                    }
                    Text(msg.body)
                        .font(.system(size: 14))
                        .textSelection(.enabled)
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                        .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                }
                Spacer(minLength: 40)
            }
        }
    }

    private func sendDraft(room: ComRoom) {
        let t = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        draftText = ""
        ComStore.shared.addMessage(roomSlug: room.slug, sender: ComStore.shared.config.displayName, body: t)
    }
}

// MARK: - Clean Sheets

private struct NewRoomSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var title = ""
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text("Новая встреча или комната").font(.title3.bold())
            Text("Сразу создастся ссылка-приглашение для браузера без установки.").font(.caption).foregroundStyle(.secondary)
            TextField("Название (например: Планерка)", text: $title).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button("Отмена") { dismiss() }
                Button("Создать и открыть") {
                    let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
                    let slug = ComStore.shared.sanitizeSlug(clean.isEmpty ? "meet-\(Int.random(in: 100...999))" : clean.replacingOccurrences(of: " ", with: "-"))
                    let r = ComStore.shared.ensureRoom(slug: slug, title: clean.isEmpty ? slug : clean, kind: .meeting)
                    ComAppState.shared.selectedRoomId = r.id
                    ComAppState.shared.inCallRoomSlug = r.slug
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
            Text("Для интернета (3+ участников) укажите ваш домен проброса и LiveKit SFU.").font(.caption).foregroundStyle(.secondary)
            Form {
                TextField("Ваше имя", text: $name)
                TextField("Адрес приглашений", text: $baseURL)
                TextField("LiveKit SFU (wss://…)", text: $sfuURL)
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
        .frame(width: 440)
    }
}

// MARK: - Window Controller Wrapper

final class ComWindowController: NSWindowController {
    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1180, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "COM42"
        win.titlebarAppearsTransparent = true
        win.titleVisibility = .hidden
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 860, height: 560)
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
