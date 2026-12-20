import AVFoundation
import Contacts
import SwiftUI
import UIKit

enum ComTab: String, CaseIterable, Hashable {
    case chats, contacts, calls

    var title: String {
        switch self {
        case .chats: return tr("com_chats")
        case .contacts: return tr("com_contacts")
        case .calls: return tr("com_calls")
        }
    }
}

/// One participant of the call as the call page reports it.
struct ComCallPeer: Identifiable, Equatable {
    var id: String
    var name: String
    var mic: Bool
    var cam: Bool
    var screen: Bool
    var me: Bool
}

/// The call page's state (polled from the relay's page in the web view; the native controls follow it).
struct ComCallSnapshot: Equatable {
    var joined = false
    var waiting = false
    var muted = false
    var camOff = false
    var sharing = false
    var canShare = false
    var drawMode = false
    var canDraw = false
    var isHost = false
    var elapsed = 0
    var facingUser = true
    var hasRemoteVideo = false
    var peers: [ComCallPeer] = []
    var waitingList: [ComCallPeer] = []

    var others: [ComCallPeer] { peers.filter { !$0.me } }
    var someoneSharing: Bool { peers.contains { $0.screen } }

    static func parse(_ json: String) -> ComCallSnapshot? {
        guard let obj = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any], obj["error"] == nil else { return nil }
        func peers(_ key: String) -> [ComCallPeer] {
            ((obj[key] as? [[String: Any]]) ?? []).map {
                ComCallPeer(id: ($0["id"] as? String) ?? UUID().uuidString, name: ($0["name"] as? String) ?? "",
                            mic: ($0["mic"] as? Bool) ?? false, cam: ($0["cam"] as? Bool) ?? false,
                            screen: ($0["screen"] as? Bool) ?? false, me: ($0["me"] as? Bool) ?? false)
            }
        }
        var s = ComCallSnapshot()
        s.joined = (obj["joined"] as? Bool) ?? false
        s.waiting = (obj["waiting"] as? Bool) ?? false
        s.muted = (obj["muted"] as? Bool) ?? false
        s.camOff = (obj["camOff"] as? Bool) ?? false
        s.sharing = (obj["sharing"] as? Bool) ?? false
        s.canShare = (obj["canShare"] as? Bool) ?? false
        s.drawMode = (obj["drawMode"] as? Bool) ?? false
        s.canDraw = (obj["canDraw"] as? Bool) ?? false
        s.isHost = (obj["host"] as? Bool) ?? false
        s.elapsed = (obj["elapsed"] as? Int) ?? 0
        s.facingUser = ((obj["facing"] as? String) ?? "user") == "user"
        s.hasRemoteVideo = (obj["hasRemoteVideo"] as? Bool) ?? false
        s.peers = peers("peers")
        s.waitingList = peers("waitingList")
        return s
    }
}

final class ComAppState: ObservableObject {
    static let shared = ComAppState()

    @Published var tab: ComTab = .chats
    @Published var rooms: [ComRoom] = []
    @Published var messages: [ComChatMessage] = []
    @Published var selectedRoomId: String?
    @Published var activeCounts: [String: Int] = [:]
    @Published var onlineUserIds: Set<String> = []

    // Call
    @Published var callRoom: ComRoom?
    @Published var callAudioOnly = false
    @Published var callCallingName: String?
    @Published var callCollapsed = false
    @Published var call = ComCallSnapshot()
    @Published var incomingCall: ComIncomingCall?

    // Sheets and messages
    @Published var showNewMeeting = false
    @Published var showJoinLink = false
    @Published var showAddContact = false
    @Published var showSettings = false
    @Published var replyingTo: ComChatMessage?
    @Published var toast: String?

    // Blocking and reporting (ComSafety.swift)
    @Published var blockedPeople: [ComBlockedPerson] = []
    @Published var pendingBlock: ComPersonRef?
    @Published var reportTarget: ComReportTarget?
    @Published var revealedMessageIds: Set<String> = []
    private var declinedCallIds: Set<String> = []

    // Terms of use (ComTerms.swift): asked once per version before the first message, file, reaction, room or call.
    let terms = ComTermsGate(root: ComStore.shared.dataRoot)
    @Published var showTerms = false
    @Published var termsAcceptance: ComTermsAcceptance?

    let webView = ComCallWebController()
    private var timers: [Timer] = []
    private var outgoingRingTimer: Timer?
    var activeOutgoingCallId: String?
    var activeOutgoingTargetId: String?

    var store: ComStore { ComStore.shared }
    var displayName: String { store.config.displayName }
    var isSignedIn: Bool { ComAccount.shared.isSignedIn && !store.config.myUserId.isEmpty }

    init() {
        ComDemo.seedIfRequested()
        // UI tests of other features start with the terms accepted (sample data only; the gate has its own test).
        if ComEnvironment.isSample && ComEnvironment.env["COM42_TERMS"] == "accepted" && !terms.isAccepted { terms.accept() }
        termsAcceptance = terms.acceptance
        terms.onAsk = { [weak self] in self?.presentTerms() }
        // The user id comes only from the Dannie ID sign-in (login.dannie.cc); without it the app works by link.
        if !ComEnvironment.isOffline {
            let account = ComAccount.shared
            let uid = account.isSignedIn ? account.profile.userId : ""
            if store.config.myUserId != uid { store.config.myUserId = uid; store.save() }
            account.syncIdentityToRelay()
        }
        blockedPeople = ComBlockList.shared.people
        ComBlockList.shared.onChange = { [weak self] in
            guard let self else { return }
            self.blockedPeople = ComBlockList.shared.people
            self.refreshPresence()
            self.webView.screenBlocked()
        }
        syncFromStore()
        ComStore.shared.onChange = { [weak self] in self?.syncFromStore() }
        startBackgroundSync()
    }

    func syncFromStore() {
        // One blocked list per Dannie ID account ("local" when signed out).
        ComBlockList.shared.use(account: store.config.myUserId)
        rooms = store.rooms
        messages = store.messages
    }

    // MARK: Blocking and reporting

    /// Account ids this device knows as COM42 people (contacts, direct chats).
    var knownAccounts: Set<String> {
        Set(ComContactStore.shared.contacts.compactMap(\.registeredUserId) + store.rooms.compactMap(\.peerUserId))
    }

    func sender(of msg: ComChatMessage, in room: ComRoom) -> ComPersonRef? {
        ComPeople.sender(of: msg, in: room, myUserId: store.config.myUserId, myName: displayName, knownAccounts: knownAccounts)
    }

    func isFromBlocked(_ msg: ComChatMessage, in room: ComRoom) -> Bool {
        !blockedPeople.isEmpty && ComBlockList.shared.isBlocked(sender(of: msg, in: room))
    }

    func block(_ ref: ComPersonRef, toast: Bool = true) {
        ComBlockList.shared.block(ref)
        if let ring = incomingCall, ComBlockList.shared.isBlocked(id: ring.fromUserId) { declineIncomingCall() }
        store.refreshPreviews()
        syncFromStore()
        if toast { showToast(tr("com_blocked_toast", ref.name)) }
    }

    func unblock(_ person: ComBlockedPerson) {
        ComBlockList.shared.unblock(person)
        store.refreshPreviews()
        syncFromStore()
        showToast(tr("com_unblocked_toast", person.name.isEmpty ? person.id : person.name))
    }

    /// Blocked people cannot be written to, called or added to a room from this device.
    private func refuseIfBlocked(_ userId: String?, name: String) -> Bool {
        guard ComBlockList.shared.isBlocked(id: userId) else { return false }
        showToast(tr("com_blocked_cannot_contact", name))
        return true
    }

    /// The host removes someone from the call (the call page's moderation; the relay checks the host role).
    func removeFromCall(_ peer: ComCallPeer) {
        webView.moderate(peer.id, action: "kick")
        showToast(tr("com_removed_toast", peer.name))
    }

    var selectedRoom: ComRoom? { rooms.first { $0.id == selectedRoomId } }

    func messages(for room: ComRoom) -> [ComChatMessage] { messages.filter { $0.roomId == room.id } }

    var callLog: [ComCallLogEntry] { ComCallLogEntry.build(rooms: rooms, messages: messages) }

    // MARK: Relay polling (as on the Mac: the open chat every 2 s, the directory every 30 s)

    private func startBackgroundSync() {
        guard !ComEnvironment.isOffline else { return }
        timers.append(Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            guard let self, self.callRoom == nil, let room = self.selectedRoom, room.kind != .saved else { return }
            ComRelayClient.shared.syncChat(room: room) { peers in self.activeCounts[room.slug] = peers }
        })
        timers.append(Timer.scheduledTimer(withTimeInterval: 30.0, repeats: true) { _ in
            ComRelayClient.shared.sendHeartbeat()
        })
        timers.append(Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            self?.pollCallEvents()
        })
        if ComDeviceContacts.syncEnabled { importDeviceContacts(quiet: true) }
        refreshPresence()
    }

    func refreshPresence() {
        var ids = store.rooms.compactMap(\.peerUserId)
        ids += ComContactStore.shared.contacts.compactMap(\.registeredUserId)
        // Blocked people's presence is neither asked for nor shown.
        ids.removeAll { ComBlockList.shared.isBlocked(id: $0) }
        ComRelayClient.shared.fetchPresence(userIds: ids) { [weak self] map in
            self?.onlineUserIds = ComPeople.visiblePresence(map, blocked: ComBlockList.shared)
        }
    }

    func isPeerOnline(_ userId: String?) -> Bool {
        guard let uid = userId, !uid.isEmpty, !ComBlockList.shared.isBlocked(id: uid) else { return false }
        return onlineUserIds.contains(uid)
    }

    func isPeerOnline(for room: ComRoom) -> Bool {
        if room.kind == .saved { return true }
        if room.kind == .direct && ComBlockList.shared.isBlocked(id: room.peerUserId) { return false }
        if (activeCounts[room.slug] ?? 0) > 0 { return true }
        if isPeerOnline(room.peerUserId) { return true }
        if let uid = room.peerUserId, let c = ComContactStore.shared.contacts.first(where: { $0.registeredUserId == uid }) {
            return c.isOnline == true
        }
        return false
    }

    private var presenceTick = 0
    /// Incoming direct calls (needs an OFF42 user id; without push notifications only while the app is open).
    private func pollCallEvents() {
        guard isSignedIn else { return }
        presenceTick += 1
        if presenceTick % 5 == 0 { refreshPresence() }
        ComRelayClient.shared.pollCallEvents(inCallRoom: callRoom?.slug) { [weak self] allEvents in
            guard let self else { return }
            // Blocked people's invites are declined at once, without a ring or banner.
            let screened = ComCallScreening.split(allEvents, blocked: ComBlockList.shared)
            for d in screened.decline where !self.declinedCallIds.contains(d.callId) {
                self.declinedCallIds.insert(d.callId)
                ComRelayClient.shared.respondToCall(callId: d.callId, toUserId: d.fromUserId, roomSlug: d.roomSlug, action: "decline")
            }
            let events = screened.keep
            var ring: ComIncomingCall?
            for ev in events {
                let type = (ev["type"] as? String) ?? "", cid = (ev["id"] as? String) ?? "", slug = (ev["roomSlug"] as? String) ?? ""
                switch type {
                case "call_ring" where self.callRoom?.slug != slug:
                    ring = ComIncomingCall(id: cid, fromUserId: (ev["fromUserId"] as? String) ?? "",
                                           fromName: (ev["fromName"] as? String) ?? tr("com_contact"), roomSlug: slug,
                                           audioOnly: (ev["audioOnly"] as? Bool) ?? true)
                case "call_decline" where self.activeOutgoingCallId == cid:
                    let qt = (ev["quickText"] as? String) ?? ""
                    self.showToast(qt.isEmpty ? tr("com_call_declined") : tr("com_reply_text", qt))
                    self.endCall(sendCancel: false)
                case "call_accept" where self.activeOutgoingCallId == cid:
                    self.outgoingRingTimer?.invalidate()
                    self.activeOutgoingCallId = nil
                case "call_cancel" where self.incomingCall?.id == cid:
                    self.incomingCall = nil
                default: break
                }
            }
            if let ring, self.incomingCall?.id != ring.id {
                self.incomingCall = ring
                UINotificationFeedbackGenerator().notificationOccurred(.warning)
            } else if let current = self.incomingCall, Date().timeIntervalSince(current.receivedAt) > 38 {
                self.incomingCall = nil
            }
        }
    }

    // MARK: Calls

    func startCall(in room: ComRoom, audioOnly: Bool) {
        if room.kind == .direct, refuseIfBlocked(room.peerUserId, name: room.title) { return }
        guard termsAccepted(orRetry: { [weak self] in self?.startCall(in: room, audioOnly: audioOnly) }) else { return }
        syncFromStore()
        selectedRoomId = room.id
        callAudioOnly = audioOnly
        callCallingName = room.kind == .direct ? room.title : nil
        callCollapsed = false
        call = ComCallSnapshot(muted: false, camOff: audioOnly)
        callRoom = room
        webView.start(room: room, audioOnly: audioOnly, callingName: callCallingName)
        ComRelayClient.shared.setInCall(roomSlug: room.slug)

        if room.kind == .direct {
            let token = room.hostToken ?? UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
            store.registerRoomOnRelay(slug: room.slug, hostToken: token, waitingRoom: false)
        }
        guard let peerUid = room.peerUserId, !peerUid.isEmpty, isSignedIn else { return }
        ComRelayClient.shared.sendCallInvite(toUserId: peerUid, roomSlug: room.slug, audioOnly: audioOnly) { [weak self] callId, online, busy in
            guard let self else { return }
            self.activeOutgoingCallId = callId
            self.activeOutgoingTargetId = peerUid
            if busy {
                self.showToast(tr("com_peer_busy", room.title))
            } else if !online {
                self.showToast(tr("com_peer_offline_invited", room.title))
                let kind = audioOnly ? tr("com_voice_call") : tr("com_video_call")
                let m = self.store.addMessage(roomSlug: room.slug, sender: self.displayName, body: "📞 \(kind): \(self.store.inviteLink(for: room))")
                ComRelayClient.shared.sendMessage(room: room, messageId: m.id, body: m.body)
            } else {
                self.outgoingRingTimer?.invalidate()
                self.outgoingRingTimer = Timer.scheduledTimer(withTimeInterval: 35, repeats: false) { [weak self] _ in
                    guard let self, self.activeOutgoingCallId == callId, self.call.others.isEmpty else { return }
                    self.showToast(tr("com_no_answer", room.title))
                    let m = self.store.addMessage(roomSlug: room.slug, sender: "COM42",
                                                  body: tr(audioOnly ? "com_missed_voice" : "com_missed_video"), isSystem: true)
                    ComRelayClient.shared.sendMessage(room: room, messageId: m.id, body: m.body)
                    self.endCall(sendCancel: true)
                }
            }
        }
    }

    func acceptIncomingCall(withVideo: Bool) {
        guard let c = incomingCall else { return }
        guard termsAccepted(orRetry: { [weak self] in
            guard let self, self.incomingCall?.id == c.id else { return }
            self.acceptIncomingCall(withVideo: withVideo)
        }) else { return }
        incomingCall = nil
        ComRelayClient.shared.respondToCall(callId: c.id, toUserId: c.fromUserId, roomSlug: c.roomSlug, action: "accept")
        let room = store.ensureRoom(slug: c.roomSlug, title: c.fromName, kind: .direct, asHost: false)
        startCall(in: room, audioOnly: !withVideo)
        callCallingName = nil
    }

    func declineIncomingCall(quickText: String? = nil) {
        guard let c = incomingCall else { return }
        // A quick reply is a message: it needs the terms (a plain decline does not).
        if let qt = quickText, !qt.isEmpty, !termsAccepted(orRetry: { [weak self] in
            guard let self, self.incomingCall?.id == c.id else { return }
            self.declineIncomingCall(quickText: qt)
        }) { return }
        incomingCall = nil
        ComRelayClient.shared.respondToCall(callId: c.id, toUserId: c.fromUserId, roomSlug: c.roomSlug, action: "decline", quickText: quickText)
        if let qt = quickText, !qt.isEmpty {
            let room = store.ensureRoom(slug: c.roomSlug, title: c.fromName, kind: .direct, asHost: false)
            let m = store.addMessage(roomSlug: room.slug, sender: displayName, body: qt)
            ComRelayClient.shared.sendMessage(room: room, messageId: m.id, body: qt)
        }
    }

    /// Leaves the call (the page tells the relay; `endForAll` closes it for everyone when the user hosts it).
    func hangUp(endForAll: Bool = false) {
        webView.leave(endForAll: endForAll)
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in
            if self?.callRoom != nil { self?.endCall(sendCancel: true) }
        }
    }

    func endCall(sendCancel: Bool = true) {
        outgoingRingTimer?.invalidate()
        outgoingRingTimer = nil
        if sendCancel, let cid = activeOutgoingCallId, let tid = activeOutgoingTargetId, let slug = callRoom?.slug {
            ComRelayClient.shared.respondToCall(callId: cid, toUserId: tid, roomSlug: slug, action: "cancel")
        }
        webView.stop()
        activeOutgoingCallId = nil
        activeOutgoingTargetId = nil
        callRoom = nil
        callCallingName = nil
        callCollapsed = false
        call = ComCallSnapshot()
        ComRelayClient.shared.setInCall(roomSlug: nil)
    }

    // MARK: Chats

    func showToast(_ text: String) {
        withAnimation { toast = text }
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.6) { [weak self] in
            if self?.toast == text { withAnimation { self?.toast = nil } }
        }
    }

    func copyInvite(for room: ComRoom) {
        let link = store.inviteLink(for: room)
        UIPasteboard.general.string = link
        showToast(tr("com_link_copied", link))
    }

    func appInvite(for contact: ComContact) -> String {
        tr("com_app_invite", contact.name, store.config.publicBaseURL)
    }

    @discardableResult
    func openSavedMessages() -> ComRoom {
        let r = store.ensureSavedMessagesRoom()
        syncFromStore()
        tab = .chats
        selectedRoomId = r.id
        return r
    }

    func openChat(with contact: ComContact, startCall start: Bool = false, audioOnly: Bool = false) {
        if refuseIfBlocked(contact.registeredUserId, name: contact.name) { return }
        let r = store.openDirectChat(with: contact)
        syncFromStore()
        tab = .chats
        selectedRoomId = r.id
        if start { startCall(in: r, audioOnly: audioOnly) }
    }

    func deleteRoom(_ room: ComRoom) {
        if callRoom?.slug == room.slug { endCall(sendCancel: true) }
        store.deleteRoom(room)
        if selectedRoomId == room.id { selectedRoomId = nil }
        syncFromStore()
    }

    /// Opens a link from outside (https://com.off42.cc/join/…, com42://join/…): joins that room's call.
    func handle(url: URL) {
        guard let slug = ComStore.parseInviteSlug(url.absoluteString) else { return }
        let room = store.ensureRoom(slug: slug, asHost: false)
        syncFromStore()
        startCall(in: room, audioOnly: url.absoluteString.contains("audioOnly=1"))
    }

    /// Runs `action` now when the terms are accepted, else after "I Agree" (nothing on Cancel).
    func withTerms(_ action: @escaping () -> Void) {
        if termsAccepted(orRetry: action) { action() }
    }

    /// "New Call by Link" / "Meeting by Link": a new room, its call and the link copied.
    func startQuickMeeting(audioOnly: Bool = false) {
        withTerms { [weak self] in
            guard let self else { return }
            let r = self.store.createQuickMeeting()
            self.syncFromStore()
            self.startCall(in: r, audioOnly: audioOnly)
            self.copyInvite(for: r)
        }
    }

    func sendText(_ text: String, in room: ComRoom) {
        let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        guard room.kind == .saved || termsAccepted(orRetry: { [weak self] in self?.sendText(t, in: room) }) else { return }
        let rep = replyingTo
        replyingTo = nil
        let msg = store.addMessage(roomSlug: room.slug, sender: displayName, body: t, replyToId: rep?.id,
                                   replyPreview: rep.map { "\($0.sender): \($0.body.prefix(80))" },
                                   deliveryStatus: room.kind == .saved ? .read : .pending)
        syncFromStore()
        if room.kind != .saved { ComRelayClient.shared.sendMessage(room: room, messageId: msg.id, body: t, replyTo: rep) }
    }

    func sendMeetingInvite(in room: ComRoom) {
        guard termsAccepted(orRetry: { [weak self] in self?.sendMeetingInvite(in: room) }) else { return }
        let meet = store.createQuickMeeting()
        let link = store.inviteLink(for: meet)
        UIPasteboard.general.string = link
        let text = tr("com_meeting_invite_text") + "\n\(link)"
        let msg = store.addMessage(roomSlug: room.slug, sender: displayName, body: text, deliveryStatus: .pending)
        ComRelayClient.shared.sendMessage(room: room, messageId: msg.id, body: text)
        syncFromStore()
        showToast(tr("com_meeting_link_sent"))
    }

    func deleteMessage(_ msg: ComChatMessage, in room: ComRoom) {
        ComRelayClient.shared.deleteMessage(room: room, messageId: msg.id)
        store.deleteMessage(msg.id)
        syncFromStore()
    }

    func react(_ emoji: String, to msg: ComChatMessage, in room: ComRoom) {
        guard room.kind == .saved || termsAccepted(orRetry: { [weak self] in self?.react(emoji, to: msg, in: room) }) else { return }
        // Shown at once; the relay's next poll brings everyone's reactions.
        if let i = store.messages.firstIndex(where: { $0.id == msg.id }) {
            var r = store.messages[i].reactions ?? [:]
            var who = r[emoji] ?? []
            if let k = who.firstIndex(of: displayName) { who.remove(at: k) } else { who.append(displayName) }
            r[emoji] = who.isEmpty ? nil : who
            store.messages[i].reactions = r
            store.save()
            syncFromStore()
        }
        ComRelayClient.shared.react(room: room, messageId: msg.id, emoji: emoji)
    }

    enum FileSendResult: Equatable { case sent, tooLarge, needsRelayConsent, waitingForTerms }

    /// Sends a picked file or a voice message with the Mac's rules: 8 MB relay limit, and consent before storing a
    /// file on the server for an offline recipient (unless "Always relay" was chosen).
    func sendFile(_ url: URL, to room: ComRoom, forceRelay: Bool = false) -> FileSendResult {
        let fid = UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
        if room.kind == .saved {
            let saved = store.saveLocalFileCopy(from: url, fileId: fid)
            store.addMessage(roomSlug: room.slug, sender: displayName, body: "", attachmentName: url.lastPathComponent, fileId: fid,
                             fileSize: saved?.size, localFilePath: saved?.localPath, deliveryStatus: .read)
            syncFromStore()
            return .sent
        }
        guard termsAccepted(orRetry: { [weak self] in _ = self?.sendFile(url, to: room, forceRelay: forceRelay) }) else {
            return .waitingForTerms
        }
        let scoped = url.startAccessingSecurityScopedResource()
        let size = (try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize) ?? 0
        if scoped { url.stopAccessingSecurityScopedResource() }
        if size > ComRelayClient.relayFileLimit { return .tooLarge }
        if !forceRelay && !isPeerOnline(for: room) && !store.config.alwaysRelayWhenOffline { return .needsRelayConsent }
        guard let saved = store.saveLocalFileCopy(from: url, fileId: fid) else { return .sent }
        let name = url.lastPathComponent
        let msg = store.addMessage(roomSlug: room.slug, sender: displayName, body: "", attachmentName: name, fileId: fid,
                                   fileSize: saved.size, localFilePath: saved.localPath, deliveryStatus: .pending)
        syncFromStore()
        showToast(tr("com_sending_file", name))
        ComRelayClient.shared.uploadFile(room: room, fileId: fid, localURL: URL(fileURLWithPath: saved.localPath)) { [weak self] res in
            switch res {
            case .success(let sz):
                ComRelayClient.shared.sendMessage(room: room, messageId: msg.id, body: "", attachmentName: name, fileId: fid, fileSize: sz) { ok in
                    if ok { self?.showToast(tr("com_file_sent")) }
                }
            case .failure(let err):
                self?.showToast(err.localizedDescription)
            }
        }
        return .sent
    }

    /// The attachment as a local file (downloaded first when it only exists on the relay).
    func withLocalFile(_ msg: ComChatMessage, in room: ComRoom, then use: @escaping (URL) -> Void) {
        if let lp = msg.localFilePath, FileManager.default.fileExists(atPath: lp) {
            use(URL(fileURLWithPath: lp))
        } else if let fid = msg.fileId, let att = msg.attachmentName {
            showToast(tr("com_downloading", att))
            ComRelayClient.shared.downloadFile(room: room, fileId: fid, fileName: att) { [weak self] path in
                if let path {
                    self?.store.setLocalFilePath(path, for: msg.id)
                    use(URL(fileURLWithPath: path))
                } else {
                    self?.showToast(tr("com_file_gone"))
                }
            }
        }
    }

    // MARK: Contacts

    @Published var contactSyncMessage: String?

    /// Reads the device's contacts (only when "Keep in sync with Contacts" is on, or on request). They stay on this
    /// device: nothing from the address book is sent to the relay.
    func importDeviceContacts(quiet: Bool = false) {
        guard Bundle.main.object(forInfoDictionaryKey: "NSContactsUsageDescription") != nil else {
            if !quiet { showToast(tr("com_contacts_unavailable")) }
            return
        }
        if !quiet { contactSyncMessage = tr("com_syncing_contacts") }
        ComDeviceContacts.readAll { [weak self] imported in
            guard let self else { return }
            guard let imported else {
                self.contactSyncMessage = nil
                if !quiet { self.showToast(tr("com_contacts_denied")) }
                return
            }
            ComContactStore.shared.merge(imported)
            self.contactSyncMessage = quiet ? nil : tr("com_contacts_updated")
            DispatchQueue.main.asyncAfter(deadline: .now() + 3) { self.contactSyncMessage = nil }
        }
    }

    /// Contacts from a vCard file (Files, Open In, a chat attachment).
    @discardableResult
    func importVCard(at url: URL) -> Int {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url) else { showToast(tr("com_vcard_none")); return 0 }
        let found = ComVCard.contacts(from: data)
        guard !found.isEmpty else { showToast(tr("com_vcard_none")); return 0 }
        ComContactStore.shared.merge(found)
        tab = .contacts
        showToast(tr("com_vcard_imported", found.count))
        return found.count
    }

    // MARK: Sharing into COM42

    /// A file or link opened in COM42 from another app, waiting for the chat to send it to.
    @Published var pendingShare: ComPendingShare?

    /// Sends what was shared into COM42 to a chat and opens that chat.
    func deliverPendingShare(to room: ComRoom) {
        guard let share = pendingShare else { return }
        pendingShare = nil
        switch share {
        case .file(let url):
            let result = sendFile(url, to: room, forceRelay: true)
            if result == .tooLarge { showToast(tr("com_too_large_title")) }
        case .text(let text):
            sendText(text, in: room)
        }
        openChat(room)
    }
}

// MARK: - Sample conversation (the Mac's ComDemo, for screenshots and UI tests)

enum ComDemo {
    static func seedIfRequested(store: ComStore = .shared, contacts: ComContactStore = .shared) {
        guard ComEnvironment.isSample, !store.rooms.contains(where: { $0.slug == "dm-demo" }) else { return }
        let peer = "Irina Sokolova"
        store.config.displayName = tr("com_default_name")
        store.rooms.insert(ComRoom(id: "room-dm-demo", slug: "dm-demo", title: peer, kind: .direct,
                                   participants: [store.config.displayName, peer], peerUserId: "u-irina"), at: 0)
        store.rooms.insert(ComRoom(id: "room-expo-team", slug: "expo-team", title: "Expo 2027", kind: .meeting,
                                   participants: [], lastMessagePreview: "Stand approved", lastMessageTime: "11:20"), at: 1)
        let files = store.filesDirURL
        let doc = files.appendingPathComponent("Contract_17_edits.docx")
        try? Data(count: 188_416).write(to: doc)
        let ics = files.appendingPathComponent("Project call.ics")
        try? "BEGIN:VCALENDAR\nBEGIN:VEVENT\nSUMMARY:Project call\nDTSTART:20270114T150000\nDTEND:20270114T160000\nEND:VEVENT\nEND:VCALENDAR\n"
            .write(to: ics, atomically: true, encoding: .utf8)
        store.addMessage(roomSlug: "expo-team", sender: "Marta", body: "Stand approved", time: "11:20")
        store.addMessage(roomSlug: "expo-team", sender: "COM42", body: tr("com_joined_call", "Marta"), isSystem: true, time: "11:24")
        store.addMessage(roomSlug: "expo-team", sender: "COM42", body: tr("com_call_ended_all_left"), isSystem: true, time: "11:51")
        store.addMessage(roomSlug: "dm-demo", sender: peer, body: "Hi! Have a look at the contract edits, I changed the date in 3.1.", time: "09:12")
        store.addMessage(roomSlug: "dm-demo", sender: peer, body: "", attachmentName: doc.lastPathComponent, fileId: "demo1",
                         fileSize: 188_416, localFilePath: doc.path, time: "09:12")
        store.addMessage(roomSlug: "dm-demo", sender: store.config.displayName,
                         body: "Got it, 20 January works. Shall we talk it over on Thursday?", deliveryStatus: .read, time: "09:30")
        store.addMessage(roomSlug: "dm-demo", sender: peer, body: "", attachmentName: ics.lastPathComponent, fileId: "demo2",
                         fileSize: 220, localFilePath: ics.path, time: "09:34")
        store.addMessage(roomSlug: "dm-demo", sender: "COM42", body: tr("com_missed_voice"), isSystem: true, time: "10:05")
        store.save()
        contacts.upsert(ComContact(id: "u-irina", name: peer, email: "irina@example.com", phone: "+370 612 34567", company: "Expo",
                                   com42Slug: "", favorite: true, source: "local", registeredUserId: "u-irina", username: "irina", isOnline: true),
                        persist: false)
        contacts.upsert(ComContact(id: "c-marta", name: "Marta Jankowska", email: "marta@example.com", phone: "+48 501 234 567",
                                   company: "", com42Slug: "", favorite: false, source: "local"), persist: false)
        contacts.save()
    }
}
