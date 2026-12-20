import QuickLook
import SwiftUI
import UniformTypeIdentifiers

/// A conversation (the Mac's chat): bubbles, the Mac's cards (file, calendar invitation, meeting link, missed call with
/// Call Back), reactions and replies, and the composer (attach, text, voice message or send). Voice and video call
/// buttons in the navigation bar.
struct ComChatView: View {
    @ObservedObject var state: ComAppState
    let room: ComRoom
    @Environment(\.openURL) private var openURL
    @StateObject private var recorder = ComVoiceRecorder()
    @State private var draft = ""
    @State private var picking = false
    @State private var preview: URL?
    @State private var pendingRelay: URL?
    @State private var tooLargeName: String?
    @FocusState private var composerFocused: Bool

    private var messages: [ComChatMessage] { state.messages(for: room) }
    private var livePeers: Int { state.activeCounts[room.slug] ?? 0 }

    var body: some View {
        ScrollViewReader { proxy in
            ScrollView {
                LazyVStack(spacing: 8) {
                    if messages.isEmpty {
                        ComEmptyState(symbol: room.kind == .saved ? "bookmark" : "comment",
                                      title: room.kind == .saved ? tr("com_saved_empty") : tr("com_no_messages"),
                                      detail: room.kind == .saved ? tr("com_saved_empty_detail") : tr("com_no_messages_detail"))
                            .padding(.top, 60)
                    }
                    ForEach(messages) { msg in
                        ComMessageRow(state: state, room: room, msg: msg, draft: $draft, preview: $preview).id(msg.id)
                    }
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 12)
            }
            .scrollDismissesKeyboard(.interactively)
            .defaultScrollAnchor(.bottom)
            .onChange(of: messages.count) { _, _ in
                if let last = messages.last { withAnimation { proxy.scrollTo(last.id, anchor: .bottom) } }
            }
        }
        .background(Theme.background)
        .safeAreaInset(edge: .top, spacing: 0) { if livePeers > 0 && room.kind != .saved && state.callRoom == nil { liveBanner } }
        .safeAreaInset(edge: .bottom, spacing: 0) { composer }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .principal) { header }
            if room.kind != .saved {
                ToolbarItemGroup(placement: .topBarTrailing) {
                    Button { state.startCall(in: room, audioOnly: true) } label: { KitIcon(name: "phone", side: 22) }
                        .accessibilityLabel(tr("com_voice_call"))
                        .accessibilityIdentifier("com-chat-voice")
                    Button { state.startCall(in: room, audioOnly: false) } label: { KitIcon(name: "video", side: 22) }
                        .accessibilityLabel(livePeers > 0 ? tr("com_join_with_video") : tr("com_video_call"))
                        .accessibilityIdentifier("com-chat-video")
                }
            }
            ToolbarItem(placement: .topBarTrailing) {
                Menu {
                    if room.kind != .saved {
                        Button { state.scheduleCall(in: room) } label: { Label(tr("com_schedule_call"), systemImage: "calendar.badge.plus") }
                            .accessibilityIdentifier("com-chat-schedule")
                        Divider()
                    }
                    Button { state.exportChat(room, pdf: false) } label: { Label(tr("com_export_text"), systemImage: "doc.plaintext") }
                        .accessibilityIdentifier("com-chat-export-text")
                    Button { state.exportChat(room, pdf: true) } label: { Label(tr("com_export_pdf"), systemImage: "doc.richtext") }
                        .accessibilityIdentifier("com-chat-export-pdf")
                    if let peer = ComPeople.directPeer(of: room) {
                        Divider()
                        ComPersonMenuItems(state: state, person: peer, roomSlug: room.slug)
                    }
                } label: { KitIcon(name: "more", side: 22) }
                .accessibilityLabel(tr("com_more"))
                .accessibilityIdentifier("com-chat-more")
            }
        }
        .fileImporter(isPresented: $picking, allowedContentTypes: [.item]) { result in
            if case .success(let url) = result { send(url) }
        }
        .quickLookPreview($preview)
        .alert(tr("com_too_large_title"), isPresented: Binding(get: { tooLargeName != nil }, set: { if !$0 { tooLargeName = nil } })) {
            Button(tr("com_ok"), role: .cancel) {}
        } message: {
            Text(tr("com_too_large_detail", tooLargeName ?? ""))
        }
        .alert(tr("com_recipient_offline"), isPresented: Binding(get: { pendingRelay != nil }, set: { if !$0 { pendingRelay = nil } })) {
            Button(tr("com_relay_through_server")) { if let u = pendingRelay { _ = state.sendFile(u, to: room, forceRelay: true) }; pendingRelay = nil }
            Button(tr("com_always_relay")) {
                ComStore.shared.config.alwaysRelayWhenOffline = true
                ComStore.shared.save()
                if let u = pendingRelay { _ = state.sendFile(u, to: room, forceRelay: true) }
                pendingRelay = nil
            }
            Button(tr("com_dont_send"), role: .cancel) { pendingRelay = nil }
        } message: {
            Text(tr("com_relay_question", pendingRelay?.lastPathComponent ?? ""))
        }
    }

    private var header: some View {
        HStack(spacing: 8) {
            ComAvatar(kind: room.kind, title: room.title, size: 30)
            VStack(alignment: .leading, spacing: 0) {
                Text(room.title).font(.headline).lineLimit(1)
                Text(subtitle).font(.caption).foregroundStyle(livePeers > 0 ? Color.green : Theme.sub).lineLimit(1)
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("com-chat-title")
    }

    private var subtitle: String {
        if livePeers > 0 { return tr("com_call_in_progress", livePeers) }
        switch room.kind {
        case .saved: return tr("com_saved_messages_detail")
        case .direct: return state.isPeerOnline(for: room) ? tr("com_online") : tr("com_offline")
        default: return ComStore.shared.inviteLink(for: room).replacingOccurrences(of: "https://", with: "")
        }
    }

    private var liveBanner: some View {
        HStack(spacing: 10) {
            Circle().fill(Color.green).frame(width: 8, height: 8)
            Text(tr("com_call_here", livePeers)).font(.subheadline.weight(.medium)).lineLimit(2)
            Spacer()
            Button(tr("com_join")) { state.startCall(in: room, audioOnly: false) }
                .buttonStyle(ComCardButtonStyle(primary: true, tint: .green))
        }
        .padding(.horizontal, 16).padding(.vertical, 8)
        .background(Color.green.opacity(0.12))
    }

    // MARK: Composer

    private var composer: some View {
        let empty = draft.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        return VStack(spacing: 6) {
            if let rep = state.replyingTo {
                HStack(spacing: 8) {
                    RoundedRectangle(cornerRadius: 1.5).fill(Theme.accent).frame(width: 3, height: 30)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(tr("com_reply_to", rep.sender)).font(.caption.weight(.semibold)).foregroundStyle(Theme.accentText)
                        Text(rep.body).font(.caption).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                    Spacer()
                    Button { state.replyingTo = nil } label: { KitIcon(name: "close", side: 16).foregroundStyle(Theme.sub).frame(width: 32, height: 32) }
                        .accessibilityLabel(tr("com_cancel_reply"))
                }
                .padding(.horizontal, 6)
            }
            HStack(alignment: .bottom, spacing: 6) {
                Menu {
                    Button { picking = true } label: { Label(tr("com_attach_file"), suite: "attach") }
                    if room.kind != .saved {
                        Button { state.sendMeetingInvite(in: room) } label: { Label(tr("com_send_meeting_link"), suite: "video") }
                    }
                } label: {
                    KitIcon(name: "plus", side: 22).foregroundStyle(Theme.sub).frame(width: 36, height: 36)
                }
                .accessibilityLabel(tr("com_attach"))
                .accessibilityIdentifier("com-attach")

                if recorder.isRecording {
                    HStack(spacing: 8) {
                        Circle().fill(Color.red).frame(width: 8, height: 8)
                        Text(tr("com_recording", recorder.elapsedText)).font(.body.monospacedDigit())
                        Spacer()
                        Button(tr("cancel")) { recorder.cancel() }
                    }
                    .frame(minHeight: 36)
                } else {
                    TextField(room.kind == .direct ? tr("com_message_to", room.title) : tr("com_message"), text: $draft, axis: .vertical)
                        .lineLimit(1...6)
                        .padding(.vertical, 8)
                        .focused($composerFocused)
                        .submitLabel(.send)
                        .onSubmit(sendDraft)
                        .accessibilityIdentifier("com-composer")
                }

                if recorder.isRecording {
                    sendButton(tr("com_send_voice")) { if let url = recorder.stop() { send(url) } }
                } else if empty {
                    Button {
                        recorder.start { ok in if !ok { state.showToast(tr("com_mic_unavailable")) } }
                    } label: {
                        KitIcon(name: "waveform", side: 22).foregroundStyle(Theme.sub).frame(width: 36, height: 36)
                    }
                    .accessibilityLabel(tr("com_record_voice"))
                    .accessibilityIdentifier("com-record")
                } else {
                    sendButton(tr("com_send"), action: sendDraft).keyboardShortcut(.return, modifiers: .command)
                }
            }
            .padding(.horizontal, 6).padding(.vertical, 2)
            .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.cardRadius + 6, style: .continuous))
        }
        .padding(.horizontal, 10).padding(.top, 6).padding(.bottom, 8)
        .background(.bar)
    }

    private func sendButton(_ label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            KitIcon(name: "up", side: 18).foregroundStyle(.white)
                .frame(width: 32, height: 32)
                .background(Theme.accent, in: Circle())
                .frame(width: 36, height: 36)
        }
        .accessibilityLabel(label)
        .accessibilityIdentifier("com-send")
    }

    private func sendDraft() {
        // The draft stays in the field until the terms are accepted (Cancel keeps it).
        guard room.kind == .saved || state.termsAccepted(orRetry: { sendDraft() }) else { return }
        let text = draft
        draft = ""
        state.sendText(text, in: room)
    }

    private func send(_ url: URL) {
        guard room.kind == .saved || state.termsAccepted(orRetry: { send(url) }) else { return }
        switch state.sendFile(url, to: room) {
        case .sent, .waitingForTerms: break
        case .tooLarge: tooLargeName = url.lastPathComponent
        case .needsRelayConsent: pendingRelay = url
        }
    }
}

// MARK: - One message

struct ComMessageRow: View {
    @ObservedObject var state: ComAppState
    let room: ComRoom
    let msg: ComChatMessage
    @Binding var draft: String
    @Binding var preview: URL?
    @Environment(\.openURL) private var openURL

    private var isMine: Bool {
        let cfg = ComStore.shared.config
        return !msg.isSystem && (msg.sender == cfg.displayName || (!cfg.myUserId.isEmpty && msg.senderId == cfg.myUserId))
    }

    var body: some View {
        if msg.isSystem, let voice = ComSystemText.missedCall(msg.body) {
            missedCall(voice: voice)
        } else if msg.isSystem {
            Text(ComSystemText.display(msg.body)).font(.footnote).foregroundStyle(Theme.sub)
                .frame(maxWidth: .infinity).multilineTextAlignment(.center).padding(.vertical, 2)
        } else if !isMine && !state.revealedMessageIds.contains(msg.id) && state.isFromBlocked(msg, in: room) {
            // A blocked person's message: one quiet line, shown on request.
            HStack(spacing: 8) {
                Image(suite: "eyeOff", side: 18).foregroundStyle(Theme.sub)
                Text(tr("com_blocked_message")).font(.footnote).foregroundStyle(Theme.sub)
                Button(tr("com_show")) { state.revealedMessageIds.insert(msg.id) }
                    .font(.footnote.weight(.medium))
                    .accessibilityIdentifier("com-blocked-show")
                Spacer(minLength: 0)
            }
            .padding(.vertical, 4)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("com-blocked-message")
        } else {
            HStack(alignment: .bottom, spacing: 0) {
                if isMine { Spacer(minLength: 48) }
                VStack(alignment: isMine ? .trailing : .leading, spacing: 4) {
                    if let att = msg.attachmentName, !att.isEmpty {
                        if att.lowercased().hasSuffix(".ics") { inviteCard(att) } else { fileCard(att) }
                    }
                    if !msg.body.isEmpty || (msg.attachmentName ?? "").isEmpty {
                        bubble
                    } else {
                        timeLine
                    }
                    reactions
                }
                .contextMenu { actions }
                if !isMine { Spacer(minLength: 48) }
            }
        }
    }

    /// A missed call is one line with a way to call back.
    private func missedCall(voice: Bool) -> some View {
        VStack(spacing: 8) {
            HStack(spacing: 6) {
                Image(suite: voice ? "phone.arrow.down.left" : "video", side: 16).foregroundStyle(.red)
                Text(ComSystemText.display(msg.body)).font(.subheadline.weight(.medium))
                Text(msg.timestampISO).font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
            }
            Button(tr("com_call_back")) { state.startCall(in: room, audioOnly: voice) }
                .buttonStyle(ComCardButtonStyle(primary: false))
                .accessibilityIdentifier("com-call-back")
        }
        .padding(12)
        .frame(maxWidth: .infinity)
        .background(Color.red.opacity(0.07), in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .padding(.vertical, 2)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-missed-call")
    }

    private var bubble: some View {
        VStack(alignment: .leading, spacing: 4) {
            if !isMine && room.kind != .direct {
                Text(msg.sender).font(.caption.weight(.semibold)).foregroundStyle(Theme.accentText)
            }
            if let rep = msg.replyPreview, !rep.isEmpty {
                HStack(spacing: 6) {
                    RoundedRectangle(cornerRadius: 1).fill(Theme.accent).frame(width: 2)
                    Text(rep).font(.caption).foregroundStyle(Theme.sub).lineLimit(1)
                }
                .padding(.vertical, 2)
            }
            if !msg.body.isEmpty {
                Text(msg.body).font(.body).textSelection(.enabled)
                if let link = ComStore.meetingLink(in: msg.body) { meetingCard(link) }
            }
            timeLine.frame(maxWidth: .infinity, alignment: .trailing)
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(RoundedRectangle(cornerRadius: Theme.cardRadius + 4, style: .continuous)
            .fill(isMine ? Theme.accent.opacity(0.18) : Theme.surface))
        .frame(maxWidth: 560, alignment: isMine ? .trailing : .leading)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier("com-message")
    }

    private var timeLine: some View {
        HStack(spacing: 4) {
            Text(msg.timestampISO).font(.caption2.monospacedDigit()).foregroundStyle(Theme.sub)
            if isMine { ComDeliveryMark(status: msg.deliveryStatus ?? .sent) }
        }
    }

    @ViewBuilder private var reactions: some View {
        if let reacts = msg.reactions, !reacts.isEmpty {
            HStack(spacing: 4) {
                ForEach(reacts.keys.sorted(), id: \.self) { emoji in
                    if let n = reacts[emoji]?.count, n > 0 {
                        Button { state.react(emoji, to: msg, in: room) } label: {
                            Text(verbatim: "\(emoji) \(n)").font(.caption)
                                .padding(.horizontal, 7).padding(.vertical, 3)
                                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    @ViewBuilder private var actions: some View {
        ControlGroup {
            ForEach(["👍", "❤️", "🔥"], id: \.self) { em in Button(em) { state.react(em, to: msg, in: room) } }
        }
        Button { state.replyingTo = msg } label: { Label(tr("com_reply"), suite: "reply") }
        if !msg.body.isEmpty {
            Button { UIPasteboard.general.string = msg.body } label: { Label(tr("com_copy"), suite: "copy") }
        }
        if let att = msg.attachmentName, !att.isEmpty {
            Button { state.withLocalFile(msg, in: room) { ComSystemUI.shared.saveToFiles($0) } } label: {
                Label(tr("com_save_to_files"), systemImage: "folder")
            }
            Button { state.withLocalFile(msg, in: room) { ComSystemUI.shared.share([$0]) } } label: {
                Label(tr("com_open_in_other_app"), systemImage: "square.and.arrow.up")
            }
            if ["vcf", "vcard"].contains((att as NSString).pathExtension.lowercased()) {
                Button { state.withLocalFile(msg, in: room) { state.importVCard(at: $0) } } label: {
                    Label(tr("com_vcard_add"), systemImage: "person.crop.circle.badge.plus")
                }
            }
        }
        if isMine {
            Button(role: .destructive) { state.deleteMessage(msg, in: room) } label: { Label(tr("com_delete_message"), suite: "trash") }
        } else if let person = state.sender(of: msg, in: room) {
            Divider()
            ComPersonMenuItems(state: state, person: person, roomSlug: room.slug, message: msg)
        }
    }

    // MARK: Cards

    private func cardBackground<V: View>(_ content: V) -> some View {
        content
            .padding(12)
            .frame(maxWidth: 320, alignment: .leading)
            .background(Theme.card, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
    }

    private func meetingCard(_ link: URL) -> some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous).fill(Color.green.opacity(0.16))
                .frame(width: 34, height: 34)
                .overlay(Image(suite: "video", side: 18).foregroundStyle(.green))
            VStack(alignment: .leading, spacing: 1) {
                Text(tr("com_meeting_by_link")).font(.subheadline.weight(.semibold))
                Text(ComStore.parseInviteSlug(link.absoluteString) ?? link.host ?? "").font(.caption).foregroundStyle(Theme.sub).lineLimit(1)
            }
            Spacer(minLength: 8)
            Button(tr("com_join")) {
                if let slug = ComStore.parseInviteSlug(link.absoluteString) {
                    let r = ComStore.shared.ensureRoom(slug: slug, asHost: false)
                    state.syncFromStore()
                    state.startCall(in: r, audioOnly: false)
                }
            }
            .buttonStyle(ComCardButtonStyle(primary: true, tint: .green))
            .accessibilityIdentifier("com-meeting-join")
        }
        .padding(8)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
    }

    /// A file as a card: what it is, which OFF42 app opens it, Open (Quick Look) and Share (Open In…).
    private func fileCard(_ att: String) -> some View {
        let ext = (att as NSString).pathExtension
        let app = ComOff42Apps.app(for: ext)
        let localURL = msg.localFilePath.flatMap { FileManager.default.fileExists(atPath: $0) ? URL(fileURLWithPath: $0) : nil }
        let size = msg.fileSize.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) }
        let detail = [size, app.map { tr("com_opens_in", $0.name) }].compactMap { $0 }.joined(separator: " · ")
        let color = Color(uiColor: app?.color ?? .systemGray)
        return cardBackground(VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous).fill(color.opacity(0.16))
                    .frame(width: 40, height: 40)
                    .overlay(Text(verbatim: app?.badge ?? String(ext.uppercased().prefix(4))).font(.caption2.weight(.bold)).foregroundStyle(color))
                VStack(alignment: .leading, spacing: 2) {
                    Text(att).font(.subheadline.weight(.semibold)).lineLimit(1).truncationMode(.middle)
                    if !detail.isEmpty { Text(detail).font(.caption).foregroundStyle(Theme.sub).lineLimit(1) }
                }
            }
            HStack(spacing: 8) {
                Button(localURL == nil ? tr("com_download_open") : tr("com_open")) {
                    state.withLocalFile(msg, in: room) { preview = $0 }
                }
                .buttonStyle(ComCardButtonStyle(primary: true))
                .accessibilityIdentifier("com-file-open")
                if let localURL {
                    ShareLink(item: localURL) { Text(tr("com_share")) }
                        .buttonStyle(ComCardButtonStyle(primary: false))
                        .accessibilityIdentifier("com-file-share")
                }
            }
        })
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-file-card")
    }

    /// A calendar invitation as a card: date, title, time; Open in CAL42 (the event's link, or the .ics through Open In)
    /// and Suggest Another Time.
    private func inviteCard(_ att: String) -> some View {
        let localURL = msg.localFilePath.flatMap { FileManager.default.fileExists(atPath: $0) ? URL(fileURLWithPath: $0) : nil }
        let event = localURL.flatMap { ComICSSummary.read($0) }
        let join = localURL.flatMap { ComICSSummary.joinLink(at: $0) }
        let start = event?.start
        let weekday = start.map { Self.format("EEE", $0).uppercased() } ?? "CAL"
        let day = start.map { Self.format("d", $0) } ?? "–"
        let time: String = {
            guard let s = start else { return "CAL42" }
            let from = Self.format("jjmm", s)
            return (event?.end.map { "\(from)–\(Self.format("jjmm", $0))" } ?? from) + " · CAL42"
        }()
        let title = event?.title ?? (att as NSString).deletingPathExtension
        return cardBackground(VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                VStack(spacing: 0) {
                    Text(weekday).font(.caption2.weight(.bold)).foregroundStyle(.red)
                    Text(day).font(.title3.weight(.semibold))
                }
                .frame(width: 46, height: 46)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.subheadline.weight(.semibold)).lineLimit(2)
                    Text(time).font(.caption).foregroundStyle(Theme.sub)
                }
            }
            ComButtonRow {
                if let join {
                    // An invitation to a COM42 call: join it here.
                    Button(tr("com_join_call")) { state.handle(url: join) }
                        .buttonStyle(ComCardButtonStyle(primary: true, tint: .green))
                        .accessibilityIdentifier("com-invite-join")
                }
                if let url = event?.url, url != join {
                    Button(tr("com_open_in_cal42")) { openURL(url) }
                        .buttonStyle(ComCardButtonStyle(primary: true))
                        .accessibilityIdentifier("com-invite-open")
                } else if let localURL {
                    ShareLink(item: localURL) { Text(tr("com_open_in_cal42")) }
                        .buttonStyle(ComCardButtonStyle(primary: true))
                        .accessibilityIdentifier("com-invite-open")
                } else {
                    Button(tr("com_download_open")) { state.withLocalFile(msg, in: room) { preview = $0 } }
                        .buttonStyle(ComCardButtonStyle(primary: true))
                        .accessibilityIdentifier("com-invite-open")
                }
                Button(tr("com_suggest_time")) { draft = tr("com_suggest_time_text", title) }
                    .buttonStyle(ComCardButtonStyle(primary: false))
                    .accessibilityIdentifier("com-invite-suggest")
            }
        })
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-invite-card")
    }

    static func format(_ template: String, _ date: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale.current
        f.setLocalizedDateFormatFromTemplate(template)
        return f.string(from: date)
    }
}

/// Card buttons side by side, or one under the other when they do not fit (long names in some languages).
struct ComButtonRow<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        ViewThatFits(in: .horizontal) {
            HStack(spacing: 8) { content() }.fixedSize(horizontal: true, vertical: false)
            VStack(alignment: .leading, spacing: 8) { content() }
        }
    }
}
