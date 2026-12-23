import AppKit
import Shared
import SharedContacts
import Combine
import SwiftUI
import UniformTypeIdentifiers
import UserNotifications
import WebKit
import AVFoundation

private enum ComNotifications {
    static var hasBundle: Bool { Bundle.main.bundleIdentifier != nil }

    static func requestPermission() {
        guard hasBundle else { return }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound, .badge]) { _, _ in }
    }

    static func post(title: String, body: String) {
        guard hasBundle, !NSApp.isActive else { return }
        let content = UNMutableNotificationContent()
        content.title = title
        content.body = body
        content.sound = .default
        let req = UNNotificationRequest(identifier: UUID().uuidString, content: content, trigger: nil)
        UNUserNotificationCenter.current().add(req)
    }
}

// MARK: - Observable State for SwiftUI

enum ComSidebarTab: String, CaseIterable {
    case chats, contacts, calls

    var title: String {
        switch self {
        case .chats: return L("Chats")
        case .contacts: return L("Contacts")
        case .calls: return L("Calls")
        }
    }
}

final class ComAppState: ObservableObject {
    static let shared = ComAppState()

    @Published var sidebarTab: ComSidebarTab = .chats
    @Published var rooms: [ComRoom] = []
    @Published var selectedRoomId: String?
    @Published var messages: [ComChatMessage] = []
    @Published var activeCounts: [String: Int] = [:]
    @Published var inCallRoomSlug: String? = nil
    @Published var activeCallRoom: ComRoom? = nil
    @Published var inCallAudioOnly: Bool = false
    @Published var inCallCallingName: String? = nil
    @Published var isCallCollapsed: Bool = false
    @Published var callMicMuted: Bool = false
    @Published var callIsAcoustic: Bool = true
    @Published var callPeerCount: Int = 1
    @Published var incomingCall: ComIncomingCall? = nil
    @Published var onlineUserIds: Set<String> = []
    @Published var guestMode: Bool = true
    @Published var showNewRoomSheet = false
    @Published var showJoinLinkSheet = false
    @Published var showProfileSheet = false
    @Published var showAddContactSheet = false
    @Published var showSettingsSheet = false
    /// The call page's controls are at rest, so the app's own button over the call rests too.
    @Published var callControlsHidden = false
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
    // Blocking and reporting (ComSafety.swift)
    @Published var blockedPeople: [ComBlockedPerson] = []
    @Published var pendingBlock: ComPersonRef? = nil
    @Published var reportTarget: ComReportTarget? = nil
    @Published var revealedMessageIds: Set<String> = []
    @Published var callPeers: [ComCallPeerInfo] = []
    @Published var callIsHost = false
    // Terms of use (ComTerms.swift): asked once per version before the first message, file, reaction, room or call.
    let terms = ComTermsGate(root: ComStore.dataRoot)
    @Published var showTerms = false
    @Published var termsAcceptance: ComTermsAcceptance?
    private var callPageTimer: Timer?

    private var chatSyncTimer: Timer?
    private var directoryTimer: Timer?
    private var presenceTimer: Timer?
    private var outgoingRingTimer: Timer?
    var activeOutgoingCallId: String? = nil
    var activeOutgoingTargetId: String? = nil
    weak var activeCallWebView: WKWebView? = nil

    init() {
        termsAcceptance = terms.acceptance
        terms.onAsk = { [weak self] in self?.presentTerms() }
        blockedPeople = ComBlockList.shared.people
        ComBlockList.shared.onChange = { [weak self] in
            guard let self else { return }
            self.blockedPeople = ComBlockList.shared.people
            self.refreshOnlinePresence()
            self.screenCallPage()
        }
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
        // Screenshot runs with demo data stay offline.
        if ProcessInfo.processInfo.environment["K42_COM42_DEMO"] == "1" { return }
        chatSyncTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            guard let self, self.inCallRoomSlug == nil, let room = self.selectedRoom else { return }
            ComRelayClient.shared.syncChat(room: room) { activePeers in
                self.activeCounts[room.slug] = activePeers
            }
        }
        directoryTimer = Timer.scheduledTimer(withTimeInterval: 30.0, repeats: true) { [weak self] _ in
            guard self != nil else { return }
            ComRelayClient.shared.sendHeartbeat()
        }
        presenceTimer = Timer.scheduledTimer(withTimeInterval: 2.0, repeats: true) { [weak self] _ in
            self?.pollPresenceAndCalls()
        }
        ComRelayClient.shared.sendHeartbeat()
        refreshOnlinePresence()
        ComNotifications.requestPermission()
    }

    private var presenceTick = 0
    private var declinedCallIds: Set<String> = []
    private func pollPresenceAndCalls() {
        guard !ComStore.shared.config.myUserId.isEmpty else { return }
        presenceTick += 1
        if presenceTick % 5 == 0 { refreshOnlinePresence() }
        ComRelayClient.shared.pollCallEvents(inCallRoom: inCallRoomSlug) { [weak self] allEvents in
            guard let self else { return }
            // Blocked people's invites are declined at once, without a ring, banner or notification.
            let screened = ComCallScreening.split(allEvents, blocked: ComBlockList.shared)
            for d in screened.decline where !self.declinedCallIds.contains(d.callId) {
                self.declinedCallIds.insert(d.callId)
                ComRelayClient.shared.respondToCall(callId: d.callId, toUserId: d.fromUserId, roomSlug: d.roomSlug, action: "decline")
            }
            if let current = self.incomingCall, ComBlockList.shared.isBlocked(id: current.fromUserId) { self.incomingCall = nil }
            let events = screened.keep
            var foundRing: ComIncomingCall? = nil
            for ev in events {
                let type = (ev["type"] as? String) ?? ""
                let cid = (ev["id"] as? String) ?? ""
                let slug = (ev["roomSlug"] as? String) ?? ""
                if type == "call_ring" {
                    let fromId = (ev["fromUserId"] as? String) ?? ""
                    let fromName = (ev["fromName"] as? String) ?? L("Contact")
                    let audioOnly = (ev["audioOnly"] as? Bool) ?? true
                    if self.inCallRoomSlug == slug { continue }
                    foundRing = ComIncomingCall(id: cid, fromUserId: fromId, fromName: fromName, roomSlug: slug, audioOnly: audioOnly)
                } else if type == "call_decline" {
                    if self.activeOutgoingCallId == cid {
                        let qt = (ev["quickText"] as? String) ?? ""
                        self.showToast(qt.isEmpty ? L("The call was declined") : L("Reply: %@", qt))
                        self.endActiveCall(sendCancel: false)
                    }
                } else if type == "call_accept" {
                    if self.activeOutgoingCallId == cid {
                        self.outgoingRingTimer?.invalidate()
                        self.activeOutgoingCallId = nil
                    }
                } else if type == "call_cancel" {
                    if self.incomingCall?.id == cid {
                        self.incomingCall = nil
                    }
                }
            }
            if let ring = foundRing {
                if self.incomingCall?.id != ring.id {
                    self.incomingCall = ring
                    NSSound(named: "Glass")?.play()
                    NSApp.requestUserAttention(.informationalRequest)
                    ComNotifications.post(
                        title: ring.fromName,
                        body: ring.audioOnly ? L("Incoming voice call") : L("Incoming video call")
                    )
                }
            } else if self.incomingCall != nil {
                if Date().timeIntervalSince(self.incomingCall!.receivedAt) > 38 {
                    self.incomingCall = nil
                }
            }
        }
    }

    func refreshOnlinePresence() {
        var ids = ComStore.shared.rooms.compactMap(\.peerUserId)
        ids.append(contentsOf: OFF42ContactStore.shared.contacts.compactMap(\.registeredUserId))
        // Blocked people's presence is neither asked for nor shown.
        ids.removeAll { ComBlockList.shared.isBlocked(id: $0) }
        ComRelayClient.shared.fetchPresence(userIds: ids) { [weak self] map in
            guard let self else { return }
            self.onlineUserIds = ComPeople.visiblePresence(map, blocked: ComBlockList.shared)
        }
    }

    func isPeerOnline(_ userId: String?) -> Bool {
        guard let uid = userId, !uid.isEmpty, !ComBlockList.shared.isBlocked(id: uid) else { return false }
        return onlineUserIds.contains(uid)
    }

    // MARK: Terms of use

    /// True when the current terms are accepted; otherwise asks for them and runs `retry` after "I Agree".
    func termsAccepted(orRetry retry: @escaping () -> Void) -> Bool {
        if terms.isAccepted { return true }
        terms.require(retry)
        return false
    }

    /// Shows the terms once no other sheet is on the window (a sheet that started the action may still be closing).
    private func presentTerms(attempt: Int = 0) {
        let sheetOpen = NSApp.windows.contains { $0.attachedSheet?.isVisible == true }
        if sheetOpen && attempt < 12 {
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.15) { [weak self] in self?.presentTerms(attempt: attempt + 1) }
        } else {
            showTerms = true
        }
    }

    func agreeToTerms() {
        showTerms = false
        // The waiting action runs after the sheet has closed (it may open the call or another sheet).
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3) { [weak self] in
            guard let self else { return }
            self.terms.agree()
            self.termsAcceptance = self.terms.acceptance
        }
    }

    func cancelTerms() {
        showTerms = false
        terms.cancel()
    }

    /// "New Call by Link" / "Meeting by Link": a new room, its call and the link copied.
    func startQuickMeeting() {
        guard termsAccepted(orRetry: { [weak self] in self?.startQuickMeeting() }) else { return }
        let r = ComStore.shared.createQuickMeeting()
        startCall(in: r, audioOnly: false)
        copyInvite(for: r)
    }

    func react(_ emoji: String, to msg: ComChatMessage, in room: ComRoom) {
        guard termsAccepted(orRetry: { [weak self] in self?.react(emoji, to: msg, in: room) }) else { return }
        ComRelayClient.shared.react(room: room, messageId: msg.id, emoji: emoji)
    }

    // MARK: Blocking and reporting

    /// Account ids this device knows as COM42 people (contacts, direct chats).
    var knownAccounts: Set<String> {
        Set(OFF42ContactStore.shared.contacts.compactMap(\.registeredUserId) + ComStore.shared.rooms.compactMap(\.peerUserId))
    }

    func sender(of msg: ComChatMessage, in room: ComRoom) -> ComPersonRef? {
        ComPeople.sender(of: msg, in: room, myUserId: ComStore.shared.config.myUserId,
                         myName: ComStore.shared.config.displayName, knownAccounts: knownAccounts)
    }

    func isFromBlocked(_ msg: ComChatMessage, in room: ComRoom) -> Bool {
        !blockedPeople.isEmpty && ComBlockList.shared.isBlocked(sender(of: msg, in: room))
    }

    func block(_ ref: ComPersonRef, toast: Bool = true) {
        ComBlockList.shared.block(ref)
        if incomingCall.map({ ComBlockList.shared.isBlocked(id: $0.fromUserId) }) == true { declineIncomingCall() }
        ComStore.shared.refreshPreviews()
        if toast { showToast(L("%@ is blocked", ref.name)) }
    }

    func unblock(_ person: ComBlockedPerson) {
        ComBlockList.shared.unblock(person)
        ComStore.shared.refreshPreviews()
        showToast(L("%@ is unblocked", person.name.isEmpty ? person.id : person.name))
    }

    /// Blocked people cannot be written to, called or added to a room from this device.
    private func refuseIfBlocked(_ userId: String?, name: String) -> Bool {
        guard ComBlockList.shared.isBlocked(id: userId) else { return false }
        showToast(L("You blocked %@. Unblock them in Settings to write or call.", name))
        return true
    }

    func removeFromCall(_ peer: ComCallPeerInfo) {
        activeCallWebView?.evaluateJavaScript(ComCallPage.kickScript(peer.id))
        showToast(L("%@ was removed from the call", peer.name))
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.6) { [weak self] in self?.pollCallPage() }
    }

    /// Reads the call page's participants and hides blocked ones in it (every 1.5 s while a call is open).
    private func startCallPagePolling() {
        callPageTimer?.invalidate()
        callPageTimer = Timer.scheduledTimer(withTimeInterval: 1.5, repeats: true) { [weak self] _ in self?.pollCallPage() }
    }

    private func pollCallPage() {
        guard let wv = activeCallWebView, inCallRoomSlug != nil else { return }
        wv.evaluateJavaScript(ComCallPage.snapshotScript) { [weak self] result, _ in
            guard let self, let json = result as? String, let snap = ComCallPage.parse(json) else { return }
            if self.callPeers != snap.peers { self.callPeers = snap.peers }
            if self.callIsHost != snap.isHost { self.callIsHost = snap.isHost }
        }
        screenCallPage()
    }

    func screenCallPage() {
        guard let wv = activeCallWebView, inCallRoomSlug != nil else { return }
        let ids = ComBlockList.shared.people.map(\.id).filter { !$0.hasPrefix("name:") }
        wv.evaluateJavaScript(ComCallPage.screeningScript(blockedIds: ids))
    }

    func startCall(in room: ComRoom, audioOnly: Bool) {
        if room.kind == .direct, refuseIfBlocked(room.peerUserId, name: room.title) { return }
        guard termsAccepted(orRetry: { [weak self] in self?.startCall(in: room, audioOnly: audioOnly) }) else { return }
        syncFromStore()
        selectedRoomId = room.id
        activeCallRoom = room
        inCallAudioOnly = audioOnly
        inCallCallingName = (room.kind == .direct) ? room.title : nil
        isCallCollapsed = false
        callIsAcoustic = audioOnly
        callMicMuted = false
        inCallRoomSlug = room.slug
        ComRelayClient.shared.setInCall(roomSlug: room.slug)
        startCallPagePolling()

        if room.kind == .direct {
            let token = room.hostToken ?? UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased()
            ComStore.shared.registerRoomOnRelay(slug: room.slug, hostToken: token, waitingRoom: false)
        }
        if let peerUid = room.peerUserId, !peerUid.isEmpty {
            ComRelayClient.shared.sendCallInvite(toUserId: peerUid, roomSlug: room.slug, audioOnly: audioOnly) { [weak self] callId, online, busy in
                guard let self else { return }
                self.activeOutgoingCallId = callId
                self.activeOutgoingTargetId = peerUid
                if busy {
                    self.showToast(L("%@ is in another call", room.title))
                } else if !online {
                    self.showToast(L("%@ is offline. An invitation was sent to the chat.", room.title))
                    let kindLabel = audioOnly ? L("Voice call") : L("Video call")
                    let link = ComStore.shared.inviteLink(for: room)
                    let m = ComStore.shared.addMessage(roomSlug: room.slug, sender: ComStore.shared.config.displayName, body: "📞 \(kindLabel): \(link)")
                    ComRelayClient.shared.sendMessage(room: room, messageId: m.id, body: m.body)
                } else {
                    NSSound(named: "Tink")?.play()
                    self.outgoingRingTimer?.invalidate()
                    self.outgoingRingTimer = Timer.scheduledTimer(withTimeInterval: 35.0, repeats: false) { [weak self] _ in
                        guard let self, self.activeOutgoingCallId == callId, self.callPeerCount <= 1 else { return }
                        self.showToast(L("%@ does not answer", room.title))
                        let m = ComStore.shared.addMessage(roomSlug: room.slug, sender: "COM42", body: (audioOnly ? L("Missed voice call") : L("Missed video call")), isSystem: true)
                        ComRelayClient.shared.sendMessage(room: room, messageId: m.id, body: m.body)
                        self.endActiveCall(sendCancel: true)
                    }
                }
            }
        }
    }

    func acceptIncomingCall(withVideo: Bool) {
        guard let call = incomingCall else { return }
        guard termsAccepted(orRetry: { [weak self] in
            guard let self, self.incomingCall?.id == call.id else { return }
            self.acceptIncomingCall(withVideo: withVideo)
        }) else { return }
        incomingCall = nil
        ComRelayClient.shared.respondToCall(callId: call.id, toUserId: call.fromUserId, roomSlug: call.roomSlug, action: "accept")
        let room = ComStore.shared.ensureRoom(slug: call.roomSlug, title: call.fromName, kind: .direct, asHost: false)
        syncFromStore()
        selectedRoomId = room.id
        activeCallRoom = room
        inCallAudioOnly = !withVideo
        inCallCallingName = nil
        isCallCollapsed = false
        callIsAcoustic = !withVideo
        callMicMuted = false
        inCallRoomSlug = room.slug
        ComRelayClient.shared.setInCall(roomSlug: room.slug)
        startCallPagePolling()
    }

    func declineIncomingCall(quickText: String? = nil) {
        guard let call = incomingCall else { return }
        // A quick reply is a message: it needs the terms (a plain decline does not).
        if let qt = quickText, !qt.isEmpty, !termsAccepted(orRetry: { [weak self] in
            guard let self, self.incomingCall?.id == call.id else { return }
            self.declineIncomingCall(quickText: qt)
        }) { return }
        incomingCall = nil
        ComRelayClient.shared.respondToCall(callId: call.id, toUserId: call.fromUserId, roomSlug: call.roomSlug, action: "decline", quickText: quickText)
        if let qt = quickText, !qt.isEmpty {
            let room = ComStore.shared.ensureRoom(slug: call.roomSlug, title: call.fromName, kind: .direct, asHost: false)
            let m = ComStore.shared.addMessage(roomSlug: room.slug, sender: ComStore.shared.config.displayName, body: qt)
            ComRelayClient.shared.sendMessage(room: room, messageId: m.id, body: qt)
        }
    }

    func endActiveCall(sendCancel: Bool = true) {
        outgoingRingTimer?.invalidate()
        outgoingRingTimer = nil
        if sendCancel, let cid = activeOutgoingCallId, let tid = activeOutgoingTargetId, let slug = inCallRoomSlug {
            ComRelayClient.shared.respondToCall(callId: cid, toUserId: tid, roomSlug: slug, action: "cancel")
        }
        if let wv = activeCallWebView {
            wv.evaluateJavaScript("window.com42Leave && window.com42Leave()")
            wv.stopLoading()
            wv.loadHTMLString("", baseURL: nil)
        }
        activeOutgoingCallId = nil
        activeOutgoingTargetId = nil
        inCallRoomSlug = nil
        activeCallRoom = nil
        inCallCallingName = nil
        isCallCollapsed = false
        activeCallWebView = nil
        callPageTimer?.invalidate()
        callPageTimer = nil
        callPeers = []
        callIsHost = false
        ComRelayClient.shared.setInCall(roomSlug: nil)
    }

    func toggleCallMicFromCapsule() {
        activeCallWebView?.evaluateJavaScript("window.com42ToggleMic && window.com42ToggleMic()")
    }

    func leaveCallFromCapsule() {
        guard let view = activeCallWebView else { endActiveCall(); return }
        view.callAsyncJavaScript("await window.com42Leave?.()", arguments: [:], in: nil, in: .page) { [weak self, weak view] _ in
            guard let self, let view, self.activeCallWebView === view else { return }
            self.endActiveCall()
        }
    }

    func syncFromStore() {
        let acc = OFF42AccountStore.shared.account
        if acc.isSignedIn {
            ComStore.shared.config.myUserId = acc.userId
            ComStore.shared.config.displayName = acc.displayName
            ComStore.shared.config.myUsername = acc.username
            if !acc.phone.isEmpty { ComStore.shared.config.myPhone = acc.phone }
        }
        ComBlockList.shared.use(account: acc.isSignedIn ? acc.userId : ComStore.shared.config.myUserId)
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
        showToast(L("Link copied: %@", link))
    }

    func copyAppInvite(for contact: OFF42Contact) {
        let base = ComStore.shared.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let text = L("Hi %@! Join me on COM42: %@", contact.name, base)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(text, forType: .string)
        showToast(L("Invitation for %@ copied", contact.name))
    }

    func openSavedMessages() {
        let r = ComStore.shared.ensureSavedMessagesRoom()
        sidebarTab = .chats
        selectedRoomId = r.id
    }

    func openChat(with contact: OFF42Contact, startCall: Bool = false, audioOnly: Bool = false) {
        if refuseIfBlocked(contact.registeredUserId, name: contact.name) { return }
        let r = ComStore.shared.openDirectChat(with: contact)
        sidebarTab = .chats
        selectedRoomId = r.id
        if startCall {
            self.startCall(in: r, audioOnly: audioOnly)
        }
    }

    func deleteRoom(_ room: ComRoom) {
        if inCallRoomSlug == room.slug { endActiveCall(sendCancel: true) }
        ComStore.shared.rooms.removeAll { $0.id == room.id }
        ComStore.shared.messages.removeAll { $0.roomId == room.id }
        ComStore.shared.save()
        if selectedRoomId == room.id { selectedRoomId = ComStore.shared.rooms.first?.id }
        syncFromStore()
    }

    func syncAddressBookAndMatch() {
        contactSyncMessage = L("Syncing contacts…")
        // Mac Contacts stay on this Mac: they are never sent to the relay (people are found only by Dannie ID).
        OFF42ContactStore.shared.importFromMacOSContacts()
        DispatchQueue.main.asyncAfter(deadline: .now() + 1.0) {
            self.contactSyncMessage = L("Contacts updated")
            DispatchQueue.main.asyncAfter(deadline: .now() + 3.0) {
                self.contactSyncMessage = nil
            }
        }
    }
}

// MARK: - Embedded Full-Window Cinema Call WebView

struct CallWebView: NSViewRepresentable {
    let url: URL
    var onCallEnded: (() -> Void)? = nil
    var onCollapseCapsule: (() -> Void)? = nil
    var onCallState: ((Bool, Bool, Int) -> Void)? = nil

    final class Coordinator: NSObject, WKUIDelegate, WKScriptMessageHandler {
        let callMenu = ComCallMenu()
        var onCallEnded: (() -> Void)?
        var onCollapseCapsule: (() -> Void)?
        var onCallState: ((Bool, Bool, Int) -> Void)?
        var loadedURL: URL?

        func webView(_ webView: WKWebView, requestMediaCapturePermissionFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo, type: WKMediaCaptureType, decisionHandler: @escaping (WKPermissionDecision) -> Void) {
            guard frame.isMainFrame, origin.protocol == "https", origin.host == "com.off42.cc",
                  origin.port == 0 || origin.port == 443 else { decisionHandler(.deny); return }
            let devices: [AVMediaType]
            switch type {
            case .camera: devices = [.video]
            case .microphone: devices = [.audio]
            case .cameraAndMicrophone: devices = [.audio, .video]
            @unknown default: decisionHandler(.deny); return
            }
            Task { @MainActor in
                for device in devices {
                    switch AVCaptureDevice.authorizationStatus(for: device) {
                    case .authorized: continue
                    case .notDetermined:
                        guard await AVCaptureDevice.requestAccess(for: device) else { decisionHandler(.deny); return }
                    default: decisionHandler(.deny); return
                    }
                }
                decisionHandler(.grant)
            }
        }
        /// The paperclip in the call's chat. Without this answer a web view on the Mac opens nothing.
        func webView(_ webView: WKWebView, runOpenPanelWith parameters: WKOpenPanelParameters, initiatedByFrame frame: WKFrameInfo,
                     completionHandler: @escaping ([URL]?) -> Void) {
            guard ComRecording.isCallPage(frame), let window = webView.window else { completionHandler(nil); return }
            let panel = NSOpenPanel()
            panel.allowsMultipleSelection = parameters.allowsMultipleSelection
            panel.canChooseDirectories = false
            panel.beginSheetModal(for: window) { completionHandler($0 == .OK ? panel.urls : nil) }
        }

        /// What the page is about to share: "monitor" for the whole screen, anything else for a window.
        var shareSurface = ""

        #if !APP_STORE
        /// Without an answer WebKit offers windows only. The question has no public API, so the App Store variant leaves
        /// it out and the page does not show "Entire screen" there. 0 refuses, 1 offers screens, 2 offers windows; the
        /// system still asks the user which one.
        @objc(_webView:requestDisplayCapturePermissionForOrigin:initiatedByFrame:withSystemAudio:decisionHandler:)
        func webView(_ webView: WKWebView, requestDisplayCaptureFor origin: WKSecurityOrigin, initiatedByFrame frame: WKFrameInfo,
                     withSystemAudio audio: Bool, decisionHandler: @escaping (Int) -> Void) {
            guard frame.isMainFrame, origin.protocol == "https", origin.host == "com.off42.cc",
                  origin.port == 0 || origin.port == 443 else { decisionHandler(0); return }
            decisionHandler(shareSurface == "monitor" ? 1 : 2)
        }
        static let sharesScreens = true
        #else
        static let sharesScreens = false
        #endif

        func userContentController(_ userContentController: WKUserContentController, didReceive message: WKScriptMessage) {
            guard message.frameInfo.isMainFrame, message.webView === callMenu.webView,
                  let dict = message.body as? [String: Any], let type = dict["type"] as? String else { return }
            // At once, not on the next turn: the question about the screen follows this message immediately.
            if type == "share_source" { shareSurface = dict["surface"] as? String ?? ""; return }
            DispatchQueue.main.async {
                guard self.callMenu.webView != nil else { return }
                if type == "call_ended" {
                    self.callMenu.remove()
                    self.onCallEnded?()
                } else if type == "hide_call" {
                    self.callMenu.hideCall()
                } else if type == "controls" {
                    ComAppState.shared.callControlsHidden = dict["hidden"] as? Bool == true
                } else if type == "collapse_capsule" {
                    self.onCollapseCapsule?()
                } else if type == "call_state" {
                    let muted = (dict["muted"] as? Bool) ?? false
                    let acoustic = (dict["acoustic"] as? Bool) ?? true
                    let peers = (dict["peers"] as? Int) ?? 1
                    self.callMenu.update(sharing: dict["sharing"] as? Bool == true, source: dict["source"] as? String ?? "", muted: muted)
                    self.onCallState?(muted, acoustic, peers)
                }
            }
        }
    }

    func makeCoordinator() -> Coordinator {
        let c = Coordinator()
        c.onCallEnded = onCallEnded
        c.onCollapseCapsule = onCollapseCapsule
        c.onCallState = onCallState
        return c
    }

    /// Signed in, the page receives the account's access token as `window.COM42_BEARER` (never in the URL) and
    /// exchanges it for a room token, so direct-message rooms — open only to their two accounts — admit the call.
    static func bearerScript(_ token: String) -> String? {
        guard !token.isEmpty, let data = try? JSONSerialization.data(withJSONObject: [token]),
              let list = String(data: data, encoding: .utf8) else { return nil }
        return "window.COM42_BEARER=\(list.dropFirst().dropLast());"
    }

    static func installBearer(in ucc: WKUserContentController) {
        ucc.removeAllUserScripts()
        ucc.addUserScript(WKUserScript(source: "window.COM42_MENU_BAR = true; window.COM42_SCREENS = \(Coordinator.sharesScreens);", injectionTime: .atDocumentStart, forMainFrameOnly: true))
        let acc = OFF42AccountStore.shared.account
        guard acc.isSignedIn, OFF42AccountStore.secondsLeft(acc.sessionToken) > 20,
              let js = bearerScript(acc.sessionToken) else { return }
        ucc.addUserScript(WKUserScript(source: "if (location.origin === 'https://com.off42.cc') { window.COM42_KEEPS_CHAT = true; " + js + " }", injectionTime: .atDocumentStart, forMainFrameOnly: true))
    }

    func makeNSView(context: Context) -> WKWebView {
        let cfg = WKWebViewConfiguration()
        cfg.websiteDataStore = .default()
        cfg.mediaTypesRequiringUserActionForPlayback = []
        cfg.preferences.isElementFullscreenEnabled = true
        if #available(macOS 14.0, *) { cfg.preferences.inactiveSchedulingPolicy = .none }
        cfg.userContentController.add(context.coordinator, name: "com42")
        cfg.userContentController.addScriptMessageHandler(ComRecording(), contentWorld: .page, name: "com42Recording")
        cfg.userContentController.addScriptMessageHandler(ComFileSaver(), contentWorld: .page, name: "com42Files")
        cfg.userContentController.addScriptMessageHandler(ComSpeechBridge(), contentWorld: .page, name: "com42Speech")
        Self.installBearer(in: cfg.userContentController)
        let wv = WKWebView(frame: .zero, configuration: cfg)
        wv.uiDelegate = context.coordinator
        context.coordinator.callMenu.webView = wv
        context.coordinator.loadedURL = url
        ComAppState.shared.activeCallWebView = wv
        wv.load(URLRequest(url: url))
        return wv
    }

    func updateNSView(_ nsView: WKWebView, context: Context) {
        context.coordinator.onCallEnded = onCallEnded
        context.coordinator.onCollapseCapsule = onCollapseCapsule
        context.coordinator.onCallState = onCallState
        ComAppState.shared.activeCallWebView = nsView
        if context.coordinator.loadedURL != url {
            context.coordinator.loadedURL = url
            Self.installBearer(in: nsView.configuration.userContentController)
            nsView.load(URLRequest(url: url))
        }
    }

    static func dismantleNSView(_ nsView: WKWebView, coordinator: Coordinator) {
        coordinator.callMenu.remove()
        coordinator.callMenu.webView = nil
        nsView.stopLoading()
        nsView.loadHTMLString("", baseURL: nil)
        nsView.configuration.userContentController.removeScriptMessageHandler(forName: "com42")
        nsView.configuration.userContentController.removeScriptMessageHandler(forName: "com42Recording", contentWorld: .page)
        nsView.configuration.userContentController.removeScriptMessageHandler(forName: "com42Files", contentWorld: .page)
        nsView.configuration.userContentController.removeScriptMessageHandler(forName: "com42Speech", contentWorld: .page)
        nsView.uiDelegate = nil
        if ComAppState.shared.activeCallWebView === nsView {
            ComAppState.shared.activeCallWebView = nil
        }
    }
}

// MARK: - Chat backdrop (calm, flat; the conversation is the content)

private struct ChatBackdropView: View {
    @Environment(\.colorScheme) var scheme

    var body: some View {
        // A quiet neutral one step off the window background, so message cards read as cards.
        scheme == .dark
            ? Color(red: 0.105, green: 0.110, blue: 0.122)
            : Color(red: 0.955, green: 0.957, blue: 0.965)
    }
}

// MARK: - Unified OFF42 Thin Vector Icons (24×24 grid, 1.6pt round stroke — matches SuiteIcon & Call HUD)

enum ComGlyph {
    case voice, video, link, addPerson, copy, chat, attach, settings, send
}

struct ComIcon: View {
    let glyph: ComGlyph
    var size: CGFloat = 17

    /// The Apple-set icon for the glyph, when the set has one. Calls use the SF names the shared Apple set maps
    /// to a phone handset and a video camera ("phone", "video"), never the smartphone or photo-camera icons.
    private var appleName: String? { Self.appleName(for: glyph) }

    static func appleName(for glyph: ComGlyph) -> String? {
        switch glyph {
        case .voice: return "phone"
        case .video: return "video"
        case .link: return "link"
        case .copy: return "copy"
        case .chat: return "comment"
        case .attach: return "attach"
        case .settings: return "settings"
        case .addPerson, .send: return nil
        }
    }

    var body: some View {
        if let name = appleName, AppleIcon.has(SuiteIcon.name(forSymbol: name) ?? name) {
            AppleIconView(name, side: size)
        } else {
            drawn
        }
    }

    private var drawn: some View {
        Canvas { ctx, sz in
            let s = min(sz.width, sz.height) / 24.0
            var t = CGAffineTransform(scaleX: s, y: s)
            let p = CGMutablePath()
            switch glyph {
            case .voice:
                // Clean studio soundwave (5 balanced vertical bars)
                for (x, y1, y2) in [(4.0, 10.0, 14.0), (8.0, 6.5, 17.5), (12.0, 3.5, 20.5), (16.0, 6.5, 17.5), (20.0, 10.0, 14.0)] {
                    p.move(to: CGPoint(x: x, y: y1)); p.addLine(to: CGPoint(x: x, y: y2))
                }
            case .video:
                p.addRoundedRect(in: CGRect(x: 3, y: 6.5, width: 12.5, height: 11), cornerWidth: 2.4, cornerHeight: 2.4)
                p.move(to: CGPoint(x: 15.5, y: 10.2))
                p.addLine(to: CGPoint(x: 20.8, y: 7.2))
                p.addLine(to: CGPoint(x: 20.8, y: 16.8))
                p.addLine(to: CGPoint(x: 15.5, y: 13.8))
                p.closeSubpath()
            case .link:
                p.move(to: CGPoint(x: 10, y: 14))
                p.addLine(to: CGPoint(x: 14, y: 10))
                p.move(to: CGPoint(x: 11, y: 7))
                p.addLine(to: CGPoint(x: 13.5, y: 4.5))
                p.addArc(center: CGPoint(x: 16.5, y: 7.5), radius: 4.2, startAngle: -.pi * 0.75, endAngle: .pi * 0.25, clockwise: false)
                p.addLine(to: CGPoint(x: 17, y: 13))
                p.move(to: CGPoint(x: 13, y: 17))
                p.addLine(to: CGPoint(x: 10.5, y: 19.5))
                p.addArc(center: CGPoint(x: 7.5, y: 16.5), radius: 4.2, startAngle: .pi * 0.25, endAngle: -.pi * 0.75, clockwise: false)
                p.addLine(to: CGPoint(x: 7, y: 11))
            case .addPerson:
                p.addEllipse(in: CGRect(x: 6.5, y: 4.5, width: 6.5, height: 6.5))
                p.move(to: CGPoint(x: 3.5, y: 19.5))
                p.addQuadCurve(to: CGPoint(x: 16, y: 19.5), control: CGPoint(x: 9.75, y: 12.5))
                p.move(to: CGPoint(x: 19, y: 8.5)); p.addLine(to: CGPoint(x: 19, y: 14.5))
                p.move(to: CGPoint(x: 16, y: 11.5)); p.addLine(to: CGPoint(x: 22, y: 11.5))
            case .copy:
                p.addRoundedRect(in: CGRect(x: 8.5, y: 8.5, width: 11, height: 11.5), cornerWidth: 2, cornerHeight: 2)
                p.move(to: CGPoint(x: 15.5, y: 8.5))
                p.addLine(to: CGPoint(x: 15.5, y: 6))
                p.addQuadCurve(to: CGPoint(x: 13.5, y: 4), control: CGPoint(x: 15.5, y: 4))
                p.addLine(to: CGPoint(x: 6.5, y: 4))
                p.addQuadCurve(to: CGPoint(x: 4.5, y: 6), control: CGPoint(x: 4.5, y: 4))
                p.addLine(to: CGPoint(x: 4.5, y: 14))
                p.addQuadCurve(to: CGPoint(x: 6.5, y: 16), control: CGPoint(x: 4.5, y: 16))
                p.addLine(to: CGPoint(x: 8.5, y: 16))
            case .chat:
                p.move(to: CGPoint(x: 5, y: 5.5))
                p.addLine(to: CGPoint(x: 19, y: 5.5))
                p.addQuadCurve(to: CGPoint(x: 21, y: 7.5), control: CGPoint(x: 21, y: 5.5))
                p.addLine(to: CGPoint(x: 21, y: 14.5))
                p.addQuadCurve(to: CGPoint(x: 19, y: 16.5), control: CGPoint(x: 21, y: 16.5))
                p.addLine(to: CGPoint(x: 10.5, y: 16.5))
                p.addLine(to: CGPoint(x: 6, y: 20))
                p.addLine(to: CGPoint(x: 6, y: 16.5))
                p.addLine(to: CGPoint(x: 5, y: 16.5))
                p.addQuadCurve(to: CGPoint(x: 3, y: 14.5), control: CGPoint(x: 3, y: 16.5))
                p.addLine(to: CGPoint(x: 3, y: 7.5))
                p.addQuadCurve(to: CGPoint(x: 5, y: 5.5), control: CGPoint(x: 3, y: 5.5))
            case .attach:
                p.move(to: CGPoint(x: 18.5, y: 11.5))
                p.addLine(to: CGPoint(x: 11, y: 19))
                p.addArc(center: CGPoint(x: 8.2, y: 16.2), radius: 3.9, startAngle: .pi * 0.25, endAngle: .pi * 1.25, clockwise: false)
                p.addLine(to: CGPoint(x: 14.5, y: 6.2))
                p.addArc(center: CGPoint(x: 16.3, y: 8.0), radius: 2.5, startAngle: -.pi * 0.75, endAngle: .pi * 0.25, clockwise: false)
                p.addLine(to: CGPoint(x: 10.5, y: 16.2))
            case .settings:
                p.addEllipse(in: CGRect(x: 9, y: 9, width: 6, height: 6))
                p.addEllipse(in: CGRect(x: 4.5, y: 4.5, width: 15, height: 15))
            case .send:
                p.move(to: CGPoint(x: 4, y: 12))
                p.addLine(to: CGPoint(x: 20, y: 5))
                p.addLine(to: CGPoint(x: 14.5, y: 20))
                p.addLine(to: CGPoint(x: 11.5, y: 13.5))
                p.closeSubpath()
            }
            if let scaled = p.copy(using: &t) {
                ctx.stroke(Path(scaled), with: .foreground, style: StrokeStyle(lineWidth: max(1.35, 1.65 * s), lineCap: .round, lineJoin: .round))
            }
        }
        .frame(width: size, height: size)
    }
}

/// A room avatar that keeps its contrast on a selected sidebar row: on the accent selection it turns into a white
/// tint with white initials instead of accent-on-accent.
struct ComRoomAvatar: View {
    let kind: ComRoomKind
    let initials: String
    let size: CGFloat
    let tint: Color
    @Environment(\.backgroundProminence) private var prominence
    @Environment(\.colorScheme) private var scheme

    static func colors(tint: Color, onSelection: Bool, scheme: ColorScheme = .light) -> (fill: Color, ink: Color) {
        onSelection ? (Color.white.opacity(0.24), Color.white)
            : (tint.opacity(scheme == .dark ? 0.26 : 0.16), tint.comInk(scheme))
    }

    var body: some View {
        let c = Self.colors(tint: tint, onSelection: prominence == .increased, scheme: scheme)
        if kind == .direct {
            Circle()
                .fill(c.fill)
                .frame(width: size, height: size)
                .overlay(Text(initials).font(.system(size: size * 0.36, weight: .semibold)).foregroundStyle(c.ink))
        } else {
            RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
                .fill(c.fill)
                .frame(width: size, height: size)
                .overlay(Group {
                    if kind == .saved {
                        AppleIconView("bookmark", side: size * 0.46, solid: true)
                    } else {
                        ComIcon(glyph: .video, size: size * 0.46)
                    }
                }.foregroundStyle(c.ink))
        }
    }
}

private struct ComCleanIconButton: View {
    let glyph: ComGlyph
    let helpText: String
    var tint: Color = .primary
    var isEmphasized: Bool = false
    var action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            ComIcon(glyph: glyph, size: 16.5)
                .foregroundStyle(isEmphasized ? Color.white : (hovered ? tint : tint.opacity(0.82)))
                .frame(width: 30, height: 28)
                .background(
                    RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
                        .fill(isEmphasized ? Color.green : (hovered ? Color.primary.opacity(0.08) : Color.clear))
                )
                .contentShape(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(helpText)
        .accessibilityLabel(helpText)
    }
}

/// Round call button, as on the call screen (circles are kept for call controls and avatars only).
private struct ComCallButton: View {
    let glyph: ComGlyph
    let helpText: String
    var live: Bool = false
    var action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            ComIcon(glyph: glyph, size: 17)
                .foregroundStyle(live ? Color.white : Color.primary)
                .frame(width: 30, height: 30)
                .background(Circle().fill(live ? Color.green : Color.primary.opacity(hovered ? 0.13 : 0.08)))
                .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(helpText)
        .accessibilityLabel(helpText)
    }
}

// MARK: - Main SwiftUI View (messages and calls)

struct ComRootView: View {
    @Environment(\.colorScheme) private var colorScheme
    @ObservedObject var state = ComAppState.shared
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    @State private var draftText = ""
    @State private var searchText = ""
    @State private var hoveredRoomId: String? = nil
    @State private var hoveredMsgId: String? = nil
    @StateObject private var recorder = VoiceRecorder()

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
            if !accountStore.account.isSignedIn && !state.guestMode && state.inCallRoomSlug == nil {
                // Single-screen sign-in right over the wallpaper — with guest bypass for invite links!
                ZStack {
                    ChatBackdropView().ignoresSafeArea()
                    VStack(spacing: 14) {
                        OFF42SignInCard(onSignedIn: {
                            state.guestMode = false
                            state.syncFromStore()
                        })

                        Divider()

                        VStack(spacing: 8) {
                            Button {
                                OFF42AccountStore.shared.cancelOIDCLogin()
                                state.guestMode = true
                                state.sidebarTab = .calls
                                state.showJoinLinkSheet = true
                            } label: {
                                Label(L("Join a Meeting by Link Without an Account"), systemImage: "link")
                                    .frame(maxWidth: .infinity)
                            }
                            .buttonStyle(.bordered)
                            .controlSize(.regular)

                            Button(L("Continue as Guest")) {
                                OFF42AccountStore.shared.cancelOIDCLogin()
                                state.guestMode = true
                                state.sidebarTab = .calls
                            }
                            .buttonStyle(.plain)
                            .font(.caption)
                            .foregroundStyle(.secondary)
                        }
                        .frame(width: 370)
                    }
                    .padding(28)
                    .background(.ultraThinMaterial)
                    .clipShape(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
                    .shadow(color: .black.opacity(0.12), radius: 16, y: 4)
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
            } else {
                ZStack(alignment: .top) {
                    if state.inCallRoomSlug == nil || state.isCallCollapsed {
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
                    }

                    // Keep CallWebView alive when collapsed so WebRTC audio NEVER drops!
                    if let slug = state.inCallRoomSlug,
                       let room = state.activeCallRoom ?? state.rooms.first(where: { $0.slug == slug }) ?? ComStore.shared.rooms.first(where: { $0.slug == slug }),
                       let url = ComStore.shared.embedCallURL(for: room, audioOnly: state.inCallAudioOnly, callingName: state.inCallCallingName) {
                        CallWebView(
                            url: url,
                            onCallEnded: { state.endActiveCall(sendCancel: true) },
                            onCollapseCapsule: { withAnimation(.spring(duration: 0.28)) { state.isCallCollapsed = true } },
                            onCallState: { muted, acoustic, peers in
                                state.callMicMuted = muted
                                state.callIsAcoustic = acoustic
                                state.callPeerCount = peers
                                if peers > 1 { state.activeOutgoingCallId = nil }
                            }
                        )
                        .ignoresSafeArea()
                        .frame(maxWidth: state.isCallCollapsed ? 1 : .infinity, maxHeight: state.isCallCollapsed ? 1 : .infinity)
                        .opacity(state.isCallCollapsed ? 0.001 : 1)
                        .allowsHitTesting(!state.isCallCollapsed)

                        if !state.isCallCollapsed {
                            ComCallPeopleButton(room: room)
                                .padding(.top, 10)
                                .padding(.leading, 84)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .zIndex(15)
                        }

                        if state.isCallCollapsed {
                            floatingCallCapsule(room: room)
                                .padding(.top, 12)
                                .transition(.move(edge: .top).combined(with: .opacity))
                                .zIndex(20)
                        }
                    }

                    // Non-intrusive Frosted Glass Incoming Call Capsule
                    if let call = state.incomingCall {
                        incomingCallCapsule(call)
                            .padding(.top, 12)
                            .transition(.move(edge: .top).combined(with: .opacity))
                            .zIndex(30)
                    }
                }
                .frame(minWidth: 680, maxWidth: .infinity, minHeight: 460, maxHeight: .infinity)
            }
        }
        .sheet(isPresented: $state.showNewRoomSheet) { NewRoomSheet() }
        .sheet(isPresented: $state.showJoinLinkSheet) { JoinLinkSheet() }
        .sheet(isPresented: $state.showProfileSheet) {
            OFF42AccountSheet(onChanged: {
                state.syncFromStore()
            })
        }
        .sheet(isPresented: $state.showAddContactSheet) { AddContactSheet() }
        .sheet(isPresented: $state.showSettingsSheet) { ServerSettingsSheet() }
        .sheet(item: $state.reportTarget) { target in ComReportSheet(target: target) }
        .sheet(isPresented: $state.showTerms) {
            ComTermsSheet(changed: state.terms.acceptedOlderVersion, agree: { state.agreeToTerms() }, cancel: { state.cancelTerms() })
        }
        .alert(L("Block %@?", state.pendingBlock?.name ?? ""), isPresented: Binding(
            get: { state.pendingBlock != nil }, set: { if !$0 { state.pendingBlock = nil } })) {
            Button(L("Block"), role: .destructive) {
                if let ref = state.pendingBlock { state.block(ref) }
                state.pendingBlock = nil
            }
            Button(L("Cancel"), role: .cancel) { state.pendingBlock = nil }
        } message: {
            if let ref = state.pendingBlock, !ref.isAccount, let slug = ref.roomSlug {
                Text(L("You won’t see their messages or when they’re online, and their calls are declined without ringing. They aren’t told. This applies to COM42 on this device.")
                     + "\n\n" + L("This guest joined without an account, so they are blocked only in “%@”.", state.rooms.first { $0.slug == slug }?.title ?? slug))
            } else {
                Text(L("You won’t see their messages or when they’re online, and their calls are declined without ringing. They aren’t told. This applies to COM42 on this device."))
            }
        }
        .alert(L("The file is too large to relay through the server"), isPresented: $state.showFileTooLargeAlert) {
            Button(L("OK"), role: .cancel) {}
        } message: {
            Text(L("“%@” is over the 8 MB limit for temporary storage on the server. Wait until the recipient is online to send it directly.", state.tooLargeFileName))
        }
        .alert(L("The recipient is offline"), isPresented: $state.showOfflineRelayAlert) {
            Button(L("Relay Through Server")) {
                if let pending = state.pendingOfflineFile {
                    executeFileUpload(url: pending.url, to: pending.room)
                }
                state.pendingOfflineFile = nil
            }
            Button(L("Always Relay")) {
                ComStore.shared.config.alwaysRelayWhenOffline = true
                ComStore.shared.save()
                if let pending = state.pendingOfflineFile {
                    executeFileUpload(url: pending.url, to: pending.room)
                }
                state.pendingOfflineFile = nil
            }
            Button(L("Don’t Send"), role: .cancel) {
                state.pendingOfflineFile = nil
            }
        } message: {
            let fname = state.pendingOfflineFile?.url.lastPathComponent ?? L("file")
            Text(L("Store “%@” on the server until the recipient comes online? It is deleted from the server once delivered.", fname))
        }
    }

    // MARK: - Sidebar (Chats | Contacts | Calls)

    private var newMenu: some View {
        Menu {
            Button(L("New Chat…")) { state.showAddContactSheet = true }
            Button(L("New Call by Link")) {
                state.startQuickMeeting()
            }
            .disabled(!accountStore.account.callsAllowed)
            Button(L("New Meeting…")) { state.showNewRoomSheet = true }
                .disabled(!accountStore.account.callsAllowed)
            Divider()
            Button(L("Join by Link…")) { state.showJoinLinkSheet = true }
                .disabled(!accountStore.account.callsAllowed)
        } label: {
            AppleIconView("plus", side: 16)
        }
        .menuStyle(.borderlessButton)
        .menuIndicator(.hidden)
        .fixedSize()
        .help(L("New chat or call"))
        .accessibilityLabel(L("New chat or call"))
    }

    private var sidebarView: some View {
        VStack(spacing: 0) {
            HStack(spacing: 8) {
                ComTabSwitch(selection: $state.sidebarTab, accent: accent)
                newMenu
            }
            .padding(.horizontal, 12)
            .padding(.top, 8)
            .padding(.bottom, 8)

            switch state.sidebarTab {
            case .chats:
                chatsListView
            case .contacts:
                contactsListView
            case .calls:
                callsListView
            }
        }
        .searchable(text: $searchText, placement: .sidebar, prompt: L("Search"))
        .safeAreaInset(edge: .bottom) {
            profileFooter
        }
    }

    private var chatsListView: some View {
        List(selection: $state.selectedRoomId) {
            Button { state.openSavedMessages() } label: {
                HStack(spacing: 10) {
                    RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
                        .fill(accent.opacity(0.16))
                        .frame(width: 34, height: 34)
                        .overlay(AppleIconView("bookmark", side: 16, solid: true).foregroundStyle(accent))
                    VStack(alignment: .leading, spacing: 2) {
                        Text(L("Saved Messages")).font(.system(size: 13, weight: .semibold))
                        Text(L("Notes and files for yourself")).font(.system(size: 11)).foregroundStyle(.secondary)
                    }
                    Spacer()
                }
                .padding(.vertical, 2)
            }
            .buttonStyle(.plain)

            if !filteredRooms.isEmpty {
                Section(L("Chats")) {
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
                        AppleIconView("refresh", side: 16)
                            .foregroundStyle(accent)
                        Text(state.contactSyncMessage ?? L("Sync Mac Contacts"))
                            .font(.system(size: 12.5, weight: .medium))
                    }
                }
                .buttonStyle(.plain)

                Button { state.showAddContactSheet = true } label: {
                    HStack(spacing: 8) {
                        AppleIconView("person", side: 16)
                            .foregroundStyle(.secondary)
                        Text(L("Add by Dannie ID…"))
                            .font(.system(size: 12.5))
                    }
                }
                .buttonStyle(.plain)
            }

            if !registeredContacts.isEmpty {
                Section(L("On COM42")) {
                    ForEach(registeredContacts) { c in
                        contactRow(c, registered: true)
                    }
                }
            }

            if !inviteContacts.isEmpty {
                Section(L("Invite from Contacts")) {
                    ForEach(inviteContacts) { c in
                        contactRow(c, registered: false)
                    }
                }
            } else if registeredContacts.isEmpty {
                Text(L("Add people by their Dannie ID to call and message them in COM42."))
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
                    state.startQuickMeeting()
                } label: {
                    Label { Text(L("New Call by Link")) } icon: { ComIcon(glyph: .video, size: 16) }
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(accent)
                }
                .buttonStyle(.plain)

                Button { state.showJoinLinkSheet = true } label: {
                    Label { Text(L("Join by Link…")) } icon: { AppleIconView("link", side: 16) }
                        .font(.system(size: 13))
                }
                .buttonStyle(.plain)
            }

            if !callRooms.isEmpty {
                Section(L("Call Rooms")) {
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
                if registered && !ComBlockList.shared.isBlocked(id: c.registeredUserId)
                    && (c.isOnline == true || state.isPeerOnline(c.registeredUserId)) {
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
                ComCleanIconButton(glyph: .chat, helpText: L("Message"), tint: .secondary) {
                    state.openChat(with: c, startCall: false)
                }
                ComCleanIconButton(glyph: .voice, helpText: L("Voice call")) {
                    state.openChat(with: c, startCall: true, audioOnly: true)
                }
                ComCleanIconButton(glyph: .video, helpText: L("Video call")) {
                    state.openChat(with: c, startCall: true, audioOnly: false)
                }
            } else {
                Button(L("Invite")) { state.copyAppInvite(for: c) }
                    .buttonStyle(.bordered)
                    .controlSize(.mini)
            }
        }
        .padding(.vertical, 2)
        .contentShape(Rectangle())
        .onTapGesture {
            if registered { state.openChat(with: c, startCall: false) }
        }
        .contextMenu {
            if let ref = ComPeople.contact(c) { personMenuItems(ref, roomSlug: nil) }
        }
    }

    /// Report and Block/Unblock for a person (contact, direct chat, message sender).
    @ViewBuilder
    private func personMenuItems(_ ref: ComPersonRef, roomSlug: String?, message: ComChatMessage? = nil) -> some View {
        Button(L("Report…")) { state.reportTarget = ComReportTarget(person: ref, roomSlug: roomSlug, message: message) }
        if let entry = ComBlockList.shared.entry(for: ref) {
            Button(L("Unblock")) { state.unblock(entry) }
        } else {
            Button(L("Block…")) { state.pendingBlock = ref }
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
                                AppleIconView(state.isRegistered ? "checkmark" : "phone.fill", side: 12,
                                              solid: true)
                                    .foregroundStyle(state.isRegistered ? Color.green : accent)
                            )
                        VStack(alignment: .leading, spacing: 1) {
                            Text(state.isRegistered ? state.myDisplayName : L("Sign In to OFF42 ID"))
                                .font(.system(size: 12, weight: .medium))
                                .lineLimit(1)
                            Text(state.isRegistered ? state.myPhone : L("One account for all OFF42 apps"))
                                .font(.system(size: 10))
                                .foregroundStyle(.secondary)
                                .lineLimit(1)
                        }
                    }
                }
                .buttonStyle(.plain)
                Spacer()
                Button { state.showSettingsSheet = true } label: {
                    AppleIconView("settings", side: 16)
                }
                .buttonStyle(.borderless)
                .help(L("Server Settings"))
            }
            .padding(.horizontal, 12)
            .padding(.vertical, 9)
        }
        .background(.ultraThinMaterial)
    }

    @ViewBuilder
    private func roomRow(_ room: ComRoom, isLive: Bool) -> some View {
        HStack(spacing: 10) {
            ZStack(alignment: .bottomTrailing) {
                roomAvatar(room, size: 34, live: isLive)
                if room.kind == .direct && state.isPeerOnline(room.peerUserId) {
                    Circle().fill(Color.green).frame(width: 9, height: 9)
                        .overlay(Circle().stroke(Color(nsColor: .windowBackgroundColor), lineWidth: 1.5))
                        .offset(x: 2, y: 2)
                }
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
                    Text(L("Call in progress (%d)", c))
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.green)
                } else if let prev = room.lastMessagePreview, !prev.isEmpty {
                    Text(ComSystemText.display(prev))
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
                    AppleIconView("trash", side: 14)
                }
                .buttonStyle(.borderless)
                .help(L("Delete Chat"))
            }
        }
        .padding(.vertical, 3)
        .onHover { inside in hoveredRoomId = inside ? room.id : nil }
    }

    // MARK: - Floating Acoustic Capsule (Over Chat) & Incoming Call Glass Capsule

    @ViewBuilder
    private func floatingCallCapsule(room: ComRoom) -> some View {
        HStack(spacing: 12) {
            ZStack {
                Circle()
                    .fill(LinearGradient(colors: [.cyan, .green], startPoint: .topLeading, endPoint: .bottomTrailing))
                    .frame(width: 32, height: 32)
                AppleIconView(state.callIsAcoustic ? "phone.fill" : "video.fill", side: 15, solid: true, weight: .semibold)
                    .foregroundStyle(.white)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(room.title)
                    .font(.system(size: 12.5, weight: .semibold))
                    .fixedSize(horizontal: false, vertical: true)
                Text(state.callMicMuted ? L("Microphone off · %d people", state.callPeerCount) : (state.callIsAcoustic ? L("Voice · %d people", state.callPeerCount) : L("Video · %d people", state.callPeerCount)))
                    .font(.system(size: 11))
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            Button { state.toggleCallMicFromCapsule() } label: {
                Image(systemName: state.callMicMuted ? "mic.slash.fill" : "mic.fill")
                    .font(.system(size: 12.5, weight: .semibold))
                    .foregroundStyle(state.callMicMuted ? .red : .primary)
                    .frame(width: 30, height: 30)
                    .background(state.callMicMuted ? Color.red.opacity(0.18) : Color.primary.opacity(0.08))
                    .clipShape(Circle())
            }
            .buttonStyle(.plain)
            .help(state.callMicMuted ? L("Turn Microphone On") : L("Turn Microphone Off"))

            Button {
                withAnimation(.spring(duration: 0.28)) { state.isCallCollapsed = false }
            } label: {
                Image(systemName: "arrow.up.left.and.arrow.down.right")
                    .font(.system(size: 12, weight: .semibold))
                    .frame(width: 30, height: 30)
                    .background(Color.primary.opacity(0.08))
                    .clipShape(Circle())
            }
            .buttonStyle(.plain)
            .help(L("Expand Call"))

            Button { state.leaveCallFromCapsule() } label: {
                AppleIconView("phone.down.fill", side: 15, solid: true, weight: .semibold)
                    .foregroundStyle(.white)
                    .frame(width: 30, height: 30)
                    .background(Color.red)
                    .clipShape(Circle())
            }
            .buttonStyle(.plain)
            .help(L("End Call"))
        }
        .padding(.horizontal, 14)
        .padding(.vertical, 8)
        .frame(maxWidth: 420)
        .background(.ultraThinMaterial)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(Color.white.opacity(0.16), lineWidth: 1))
        .shadow(color: .black.opacity(0.28), radius: 18, y: 8)
    }

    @ViewBuilder
    private func incomingCallCapsule(_ call: ComIncomingCall) -> some View {
        HStack(spacing: 12) {
            ZStack {
                Circle()
                    .fill(LinearGradient(colors: [.cyan, accent], startPoint: .topLeading, endPoint: .bottomTrailing))
                    .frame(width: 38, height: 38)
                AppleIconView(call.audioOnly ? "phone.fill" : "video.fill", side: 17, solid: true, weight: .semibold)
                    .foregroundStyle(.white)
            }
            VStack(alignment: .leading, spacing: 2) {
                Text(call.fromName)
                    .font(.system(size: 13.5, weight: .bold))
                    .lineLimit(1)
                Text(call.audioOnly ? L("Voice call · COM42") : L("Video call · COM42"))
                    .font(.system(size: 11.5))
                    .foregroundStyle(.secondary)
            }
            Spacer(minLength: 10)
            Button { state.acceptIncomingCall(withVideo: false) } label: {
                Label { Text(L("Voice")) } icon: { AppleIconView("phone.fill", side: 13, solid: true) }
                    .font(.system(size: 12, weight: .semibold))
            }
            .buttonStyle(.borderedProminent)
            .tint(.green)
            .controlSize(.small)

            Button { state.acceptIncomingCall(withVideo: true) } label: {
                AppleIconView("video.fill", side: 14, solid: true, weight: .semibold)
            }
            .buttonStyle(.borderedProminent)
            .tint(accent)
            .controlSize(.small)
            .help(L("Answer with Video"))

            Button { state.declineIncomingCall(quickText: L("I’m busy right now, I’ll call you back soon")) } label: {
                Text(L("Busy"))
                    .font(.system(size: 11.5))
            }
            .buttonStyle(.bordered)
            .controlSize(.small)

            Button { state.declineIncomingCall(quickText: nil) } label: {
                Image(systemName: "xmark")
                    .font(.system(size: 11.5, weight: .bold))
                    .foregroundStyle(.white)
                    .frame(width: 26, height: 26)
                    .background(Color.red)
                    .clipShape(Circle())
            }
            .buttonStyle(.plain)
            .help(L("Decline"))
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(maxWidth: 520)
        .background(.ultraThinMaterial)
        .clipShape(RoundedRectangle(cornerRadius: 10, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(Color.cyan.opacity(0.45), lineWidth: 1.2))
        .shadow(color: .black.opacity(0.32), radius: 22, y: 10)
    }

    // MARK: - Welcome Empty State

    private var welcomeView: some View {
        ZStack {
            ChatBackdropView()
                .ignoresSafeArea()
            VStack(spacing: 16) {
                ComIcon(glyph: .chat, size: 40)
                    .foregroundStyle(accent)
                Text("COM42")
                    .font(.system(size: 22, weight: .bold))
                Text(L("Messages and calls in one window. Sign in to call and message people by their Dannie ID, or start a meeting by link that guests join without an account."))
                    .font(.subheadline)
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 380)
                HStack(spacing: 10) {
                    Button {
                        state.startQuickMeeting()
                    } label: {
                        Label { Text(L("Meeting by Link")) } icon: { AppleIconView("video.fill", side: 15, solid: true) }
                            .fontWeight(.semibold)
                    }
                    .buttonStyle(.borderedProminent)
                    .tint(accent)
                    .controlSize(.large)

                    if !state.isRegistered {
                        Button { state.showProfileSheet = true } label: {
                            Label(L("Sign In to OFF42 ID"), systemImage: "person.crop.circle")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.large)
                    } else {
                        Button {
                            state.sidebarTab = .contacts
                            state.syncAddressBookAndMatch()
                        } label: {
                            Label(L("Find Contacts"), systemImage: "person.2.fill")
                        }
                        .buttonStyle(.bordered)
                        .controlSize(.large)
                    }
                }
            }
            .padding(28)
            .background(.ultraThinMaterial)
            .clipShape(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
            .shadow(color: .black.opacity(0.10), radius: 14, y: 4)
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity)
    }

    // MARK: - Chat (same language as the call screen: round call buttons, cards, a quiet backdrop)

    private func initials(_ name: String) -> String {
        let parts = name.split(separator: " ").prefix(2)
        let s = parts.compactMap { $0.first.map(String.init) }.joined()
        return s.isEmpty ? "?" : s.uppercased()
    }

    /// People get a round avatar; rooms and saved messages a rounded square.
    private func roomAvatar(_ room: ComRoom, size: CGFloat, live: Bool = false) -> some View {
        ComRoomAvatar(kind: room.kind, initials: initials(room.title), size: size, tint: live ? Color.green : accent)
    }

    @ViewBuilder
    private func chatDetailView(_ room: ComRoom) -> some View {
        let livePeers = state.activeCounts[room.slug] ?? 0
        VStack(spacing: 0) {
            if livePeers > 0 && room.kind != .saved {
                HStack(spacing: 10) {
                    Circle().fill(Color.green).frame(width: 8, height: 8)
                    Text(L("A call is in progress in this chat (%d people)", livePeers))
                        .font(.system(size: 12.5, weight: .medium))
                    Spacer()
                    Button(L("Join")) { state.startCall(in: room, audioOnly: false) }
                        .buttonStyle(.borderedProminent)
                        .tint(.green)
                        .controlSize(.small)
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 8)
                .background(Color.green.opacity(0.10))
                Divider()
            }

            ZStack {
                ChatBackdropView()
                    .ignoresSafeArea(.container, edges: .horizontal)

                if state.messagesForSelected().isEmpty {
                    VStack(spacing: 8) {
                        Text(room.kind == .saved ? L("Keep notes and files here") : L("No messages yet"))
                            .font(.system(size: 13, weight: .semibold))
                        Text(room.kind == .saved
                             ? L("Write a message or attach a file. Everything stays on this Mac.")
                             : L("Write a message, or call with the buttons above."))
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .multilineTextAlignment(.center)
                    }
                    .frame(maxWidth: 320)
                } else {
                    ScrollViewReader { proxy in
                        ScrollView {
                            LazyVStack(alignment: .leading, spacing: 8) {
                                Text(L("Today"))
                                    .font(.system(size: 11, weight: .medium))
                                    .foregroundStyle(.secondary)
                                    .frame(maxWidth: .infinity)
                                    .padding(.bottom, 4)

                                ForEach(state.messagesForSelected(), id: \.id) { msg in
                                    messageBubble(msg, in: room).id(msg.id)
                                }
                            }
                            .padding(.horizontal, 20)
                            .padding(.vertical, 14)
                        }
                        .onChange(of: state.messages.count) { _, _ in
                            if let last = state.messagesForSelected().last {
                                withAnimation { proxy.scrollTo(last.id, anchor: .bottom) }
                            }
                        }
                        .onAppear {
                            if let last = state.messagesForSelected().last { proxy.scrollTo(last.id, anchor: .bottom) }
                        }
                    }
                }
            }
            .safeAreaInset(edge: .bottom, spacing: 0) {
                composer(room)
            }
        }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                HStack(spacing: 10) {
                    roomAvatar(room, size: 28)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(room.title)
                            .font(.system(size: 13.5, weight: .semibold))
                            .lineLimit(2)
                            .help(room.title)
                        Text(state.copiedToast ?? (livePeers > 0 ? L("Call in progress (%d)", livePeers)
                            : (room.kind == .saved ? L("Notes and files for yourself")
                            : (room.kind == .direct ? (isPeerOnline(for: room) ? L("online") : L("offline")) : room.slug))))
                            .font(.system(size: 11))
                            .foregroundStyle(state.copiedToast != nil || livePeers > 0 ? Color.green : .secondary)
                            .lineLimit(1)
                    }
                }
                .frame(maxWidth: 330, alignment: .leading)
            }
            ToolbarItem(placement: .principal) { Spacer() }
            if room.kind != .saved {
                ToolbarItemGroup(placement: .primaryAction) {
                    if room.kind != .direct {
                        ComCleanIconButton(glyph: .copy, helpText: L("Copy Room Link")) {
                            state.copyInvite(for: room)
                        }
                    }
                    ComCallButton(glyph: .voice, helpText: L("Voice call"), live: livePeers > 0) {
                        state.startCall(in: room, audioOnly: true)
                    }
                    .disabled(!accountStore.account.callsAllowed)
                    ComCallButton(glyph: .video, helpText: livePeers > 0 ? L("Join with Video") : L("Video call")) {
                        state.startCall(in: room, audioOnly: false)
                    }
                    .disabled(!accountStore.account.callsAllowed)
                    if let peer = ComPeople.directPeer(of: room) {
                        Menu {
                            personMenuItems(peer, roomSlug: room.slug)
                        } label: {
                            AppleIconView("more", side: 16)
                        }
                        .menuStyle(.borderlessButton)
                        .menuIndicator(.hidden)
                        .fixedSize()
                        .help(L("More"))
                        .accessibilityLabel(L("More"))
                        .accessibilityIdentifier("com-chat-more")
                    }
                }
            }
        }
    }

    // MARK: Composer: one rounded field with attach, text, and voice or send

    @ViewBuilder
    private func composer(_ room: ComRoom) -> some View {
        let empty = draftText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
        VStack(spacing: 6) {
            if let rep = state.replyingTo {
                HStack(spacing: 8) {
                    RoundedRectangle(cornerRadius: 1.5).fill(accent).frame(width: 3, height: 26)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(L("Reply to %@", rep.sender)).font(.system(size: 11, weight: .semibold)).foregroundStyle(accent)
                        Text(rep.body).font(.system(size: 11.5)).foregroundStyle(.secondary).lineLimit(1)
                    }
                    Spacer()
                    Button { state.replyingTo = nil } label: { AppleIconView("close", side: 14) }
                        .buttonStyle(.borderless)
                        .help(L("Cancel Reply"))
                }
                .padding(.horizontal, 12)
            }

            HStack(alignment: .bottom, spacing: 6) {
                Menu {
                    Button(L("Attach File…")) { attachFile(to: room) }
                    if room.kind != .saved {
                        Button(L("Send Meeting Link")) { sendQuickMeetingInvite(in: room) }
                    }
                } label: {
                    ComIcon(glyph: .attach, size: 18).foregroundStyle(.secondary)
                } primaryAction: {
                    attachFile(to: room)
                }
                .menuStyle(.borderlessButton)
                .menuIndicator(.hidden)
                .fixedSize()
                .frame(width: 30, height: 30)
                .help(L("Attach a file (up to 8 MB through the server)"))
                .accessibilityLabel(L("Attach File"))

                if recorder.isRecording {
                    HStack(spacing: 8) {
                        Circle().fill(Color.red).frame(width: 8, height: 8)
                        Text(L("Recording %@", recorder.elapsedText))
                            .font(.system(size: 13).monospacedDigit())
                        Spacer()
                        Button(L("Cancel")) { recorder.cancel() }
                            .buttonStyle(.borderless)
                    }
                    .frame(minHeight: 30)
                } else {
                    TextField(room.kind == .direct ? L("Message %@", room.title) : L("Message"), text: $draftText, axis: .vertical)
                        .textFieldStyle(.plain)
                        .font(.system(size: 13.5))
                        .lineLimit(1...6)
                        .padding(.vertical, 6)
                        .onSubmit { sendDraft(in: room) }
                }

                if recorder.isRecording {
                    composerAction(icon: "up", help: L("Send Voice Message"), prominent: true) {
                        if let url = recorder.stop() { sendFile(url, to: room) }
                    }
                } else if empty {
                    composerAction(icon: "wave", help: L("Record Voice Message"), prominent: false) {
                        recorder.start { ok in if !ok { state.showToast(L("Microphone access is off for COM42")) } }
                    }
                } else {
                    composerAction(icon: "up", help: L("Send"), prominent: true) { sendDraft(in: room) }
                        .keyboardShortcut(.return, modifiers: .command)
                }
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .background(Color(nsColor: .textBackgroundColor), in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).stroke(Color.primary.opacity(0.12), lineWidth: 0.5))
            .shadow(color: .black.opacity(0.06), radius: 6, y: 2)
        }
        .padding(.horizontal, 16)
        .padding(.top, 6)
        .padding(.bottom, 14)
    }

    private func composerAction(icon: String, help: String, prominent: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            AppleIconView(icon, side: 16, weight: .semibold)
                .foregroundStyle(prominent ? Color.white : Color.secondary)
                .frame(width: 30, height: 30)
                .background(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
                    .fill(prominent ? accent : Color.clear))
                .contentShape(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .help(help)
        .accessibilityLabel(help)
    }

    // MARK: Messages and cards

    private func isMissedCall(_ msg: ComChatMessage) -> Bool? { ComSystemText.missedCall(msg.body) }

    @ViewBuilder
    private func messageBubble(_ msg: ComChatMessage, in room: ComRoom) -> some View {
        let isMine = !msg.isSystem && (msg.sender == ComStore.shared.config.displayName || (!ComStore.shared.config.myUserId.isEmpty && msg.senderId == ComStore.shared.config.myUserId))
        if msg.isSystem, let voice = isMissedCall(msg) {
            // A missed call is one line with a way to call back.
            HStack(spacing: 8) {
                Spacer()
                ComIcon(glyph: voice ? .voice : .video, size: 15).foregroundStyle(.red)
                Text(ComSystemText.display(msg.body)).font(.system(size: 12.5, weight: .medium))
                Text(msg.timestampISO).font(.system(size: 11)).foregroundStyle(.secondary)
                Button(L("Call Back")) { state.startCall(in: room, audioOnly: voice) }
                    .buttonStyle(ComCardButtonStyle(primary: false, accent: accent))
                    .disabled(!accountStore.account.callsAllowed)
                Spacer()
            }
            .padding(.vertical, 2)
        } else if msg.isSystem {
            Text(ComSystemText.display(msg.body))
                .font(.system(size: 11.5))
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 2)
        } else if !isMine && !state.revealedMessageIds.contains(msg.id) && state.isFromBlocked(msg, in: room) {
            // A blocked person's message: one quiet line, shown on request.
            HStack(spacing: 8) {
                AppleIconView("eyeOff", side: 14).foregroundStyle(.secondary)
                Text(L("Message from a blocked person"))
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                Button(L("Show")) { state.revealedMessageIds.insert(msg.id) }
                    .buttonStyle(.link)
                    .font(.system(size: 12))
                    .accessibilityIdentifier("com-blocked-show")
                Spacer()
            }
            .padding(.vertical, 2)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("com-blocked-message")
        } else {
            HStack(alignment: .bottom, spacing: 8) {
                if isMine { Spacer(minLength: 80) }
                VStack(alignment: isMine ? .trailing : .leading, spacing: 4) {
                    if let att = msg.attachmentName, !att.isEmpty {
                        if att.lowercased().hasSuffix(".ics") {
                            inviteCard(msg, att, in: room)
                        } else {
                            fileCard(msg, att, in: room)
                        }
                    }
                    if !msg.body.isEmpty || (msg.attachmentName ?? "").isEmpty {
                        textBubble(msg, isMine: isMine, room: room)
                    } else {
                        HStack(spacing: 4) {
                            Text(msg.timestampISO).font(.system(size: 10)).foregroundStyle(.secondary)
                            if isMine { deliveryCheckmark(msg.deliveryStatus ?? .sent) }
                        }
                    }
                    reactionsRow(msg, in: room)
                }
                .overlay(alignment: isMine ? .topLeading : .topTrailing) {
                    if hoveredMsgId == msg.id { hoverActions(msg, isMine: isMine, in: room) }
                }
                .onHover { inside in hoveredMsgId = inside ? msg.id : nil }
                .contextMenu {
                    Button(L("Reply")) { state.replyingTo = msg }
                    if !msg.body.isEmpty {
                        Button(L("Copy")) {
                            NSPasteboard.general.clearContents()
                            NSPasteboard.general.setString(msg.body, forType: .string)
                        }
                    }
                    if !isMine, let ref = state.sender(of: msg, in: room) {
                        Divider()
                        personMenuItems(ref, roomSlug: room.slug, message: msg)
                    }
                }
                if !isMine { Spacer(minLength: 80) }
            }
        }
    }

    private func textBubble(_ msg: ComChatMessage, isMine: Bool, room: ComRoom) -> some View {
        VStack(alignment: .leading, spacing: 4) {
            if !isMine && room.kind != .direct {
                Text(msg.sender)
                    .font(.system(size: 11.5, weight: .semibold))
                    .foregroundStyle(accent)
            }
            if let rep = msg.replyPreview, !rep.isEmpty {
                HStack(spacing: 6) {
                    RoundedRectangle(cornerRadius: 1).fill(accent).frame(width: 2)
                    Text(rep).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
                }
                .padding(.vertical, 2)
            }
            if !msg.body.isEmpty {
                Text(msg.body)
                    .font(.system(size: 13.5))
                    .textSelection(.enabled)
                if let link = Self.meetingLink(in: msg.body) {
                    meetingCard(link)
                }
            }
            HStack(spacing: 4) {
                Spacer(minLength: 0)
                Text(msg.timestampISO)
                    .font(.system(size: 10))
                    .foregroundStyle(.secondary)
                if isMine { deliveryCheckmark(msg.deliveryStatus ?? .sent) }
            }
        }
        .padding(.horizontal, 12)
        .padding(.vertical, 8)
        .background(
            RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous)
                .fill(isMine ? accent.opacity(colorScheme == .dark ? 0.32 : 0.13) : Color(nsColor: .controlBackgroundColor))
        )
        .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).stroke(Color.primary.opacity(isMine ? 0 : 0.08), lineWidth: 0.5))
        .frame(maxWidth: 520, alignment: isMine ? .trailing : .leading)
    }

    static func meetingLink(in body: String) -> URL? {
        for word in body.split(whereSeparator: { $0 == " " || $0 == "\n" }) {
            let w = String(word)
            if (w.hasPrefix("https://") || w.hasPrefix("com42://")) && w.contains("/join/"), let u = URL(string: w) { return u }
        }
        return nil
    }

    private func meetingCard(_ link: URL) -> some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous)
                .fill(Color.green.opacity(0.16))
                .frame(width: 32, height: 32)
                .overlay(ComIcon(glyph: .video, size: 16).foregroundStyle(.green))
            VStack(alignment: .leading, spacing: 1) {
                Text(L("Meeting by Link")).font(.system(size: 12.5, weight: .semibold))
                Text(ComStore.parseInviteTitle(link.absoluteString) ?? ComStore.parseInviteSlug(link.absoluteString) ?? link.host ?? "").font(.system(size: 11)).foregroundStyle(.secondary)
            }
            Spacer(minLength: 8)
            Button(L("Join")) {
                if let slug = ComStore.parseInviteSlug(link.absoluteString) {
                    state.startCall(in: ComStore.shared.ensureRoom(slug: slug, title: ComStore.parseInviteTitle(link.absoluteString), asHost: false), audioOnly: false)
                }
            }
            .buttonStyle(.borderedProminent)
            .tint(.green)
            .controlSize(.small)
            .disabled(!accountStore.account.callsAllowed)
        }
        .padding(8)
        .background(Color.primary.opacity(0.04), in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
    }

    /// Opens an attachment (downloading it first when it only exists on the relay).
    private func withLocalFile(_ msg: ComChatMessage, _ att: String, in room: ComRoom, then use: @escaping (URL) -> Void) {
        if let lp = msg.localFilePath, FileManager.default.fileExists(atPath: lp) {
            use(URL(fileURLWithPath: lp))
        } else if let fid = msg.fileId {
            state.showToast(L("Downloading %@…", att))
            ComRelayClient.shared.downloadFile(room: room, fileId: fid, fileName: att) { path in
                if let path {
                    ComStore.shared.setLocalFilePath(path, for: msg.id)
                    use(URL(fileURLWithPath: path))
                } else {
                    state.showToast(L("The file is no longer on the server"))
                }
            }
        }
    }

    /// A file from the chat as a card: what it is, which OFF42 app opens it, and the actions.
    private func fileCard(_ msg: ComChatMessage, _ att: String, in room: ComRoom) -> some View {
        let app = Off42Apps.app(for: (att as NSString).pathExtension)
        let local = msg.localFilePath.map { FileManager.default.fileExists(atPath: $0) } ?? false
        let size = msg.fileSize.map { ByteCountFormatter.string(fromByteCount: Int64($0), countStyle: .file) }
        let detail = [size, app.map { L("opens in %@", $0.name) }].compactMap { $0 }.joined(separator: " · ")
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 10) {
                RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous)
                    .fill((app?.color ?? .gray).opacity(0.16))
                    .frame(width: 38, height: 38)
                    .overlay(Text(app?.badge ?? ((att as NSString).pathExtension.uppercased().prefix(4).description))
                        .font(.system(size: 9.5, weight: .bold))
                        .foregroundStyle(app?.color ?? .secondary))
                VStack(alignment: .leading, spacing: 2) {
                    Text(att).font(.system(size: 13, weight: .semibold)).lineLimit(1).truncationMode(.middle)
                    if !detail.isEmpty {
                        Text(detail).font(.system(size: 11)).foregroundStyle(.secondary).lineLimit(1)
                    }
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 8) {
                Button(local ? L("Open") : L("Download and Open")) {
                    withLocalFile(msg, att, in: room) { Off42Apps.open($0) }
                }
                .buttonStyle(ComCardButtonStyle(primary: true, accent: accent))
                if local, let lp = msg.localFilePath {
                    Button(L("Show in Finder")) {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: lp)])
                    }
                    .buttonStyle(ComCardButtonStyle(primary: false, accent: accent))
                }
            }
        }
        .padding(12)
        .frame(width: 300, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).stroke(Color.primary.opacity(0.08), lineWidth: 0.5))
    }

    /// A calendar invitation (.ics) as a card: date, title, time and one-click accept into CAL42.
    private func inviteCard(_ msg: ComChatMessage, _ att: String, in room: ComRoom) -> some View {
        let event = msg.localFilePath.flatMap { ICSSummary.read(URL(fileURLWithPath: $0)) }
        let start = event?.start
        let weekday = start.map { Self.dayFormatter("EEE").string(from: $0).uppercased() } ?? "CAL"
        let day = start.map { Self.dayFormatter("d").string(from: $0) } ?? "–"
        let time: String = {
            guard let s = start else { return "CAL42" }
            let t = Self.dayFormatter("HH:mm")
            return (event?.end.map { "\(t.string(from: s))–\(t.string(from: $0))" } ?? t.string(from: s)) + " · CAL42"
        }()
        let title = event?.title ?? (att as NSString).deletingPathExtension
        return VStack(alignment: .leading, spacing: 10) {
            HStack(spacing: 12) {
                VStack(spacing: 0) {
                    Text(weekday).font(.system(size: 9.5, weight: .bold)).foregroundStyle(.red)
                    Text(day).font(.system(size: 18, weight: .semibold))
                }
                .frame(width: 42, height: 42)
                .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.system(size: 13, weight: .semibold)).lineLimit(2)
                    Text(time).font(.system(size: 11)).foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            HStack(spacing: 8) {
                Button(L("Accept")) {
                    withLocalFile(msg, att, in: room) { Off42Apps.open($0) }
                }
                .buttonStyle(ComCardButtonStyle(primary: true, accent: accent))
                .help(L("Add the event to CAL42"))
                Button(L("Suggest Another Time")) {
                    draftText = L("Could we find another time for “%@”?", title)
                }
                .buttonStyle(ComCardButtonStyle(primary: false, accent: accent))
            }
        }
        .padding(12)
        .frame(width: 300, alignment: .leading)
        .background(Color(nsColor: .controlBackgroundColor), in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).stroke(Color.primary.opacity(0.08), lineWidth: 0.5))
    }

    static func dayFormatter(_ template: String) -> DateFormatter {
        let f = DateFormatter()
        f.locale = Locale(identifier: Language.current.rawValue)
        f.setLocalizedDateFormatFromTemplate(template)
        return f
    }

    @ViewBuilder
    private func reactionsRow(_ msg: ComChatMessage, in room: ComRoom) -> some View {
        if let reacts = msg.reactions, !reacts.isEmpty {
            HStack(spacing: 4) {
                ForEach(reacts.keys.sorted(), id: \.self) { emoji in
                    let cnt = reacts[emoji]?.count ?? 0
                    if cnt > 0 {
                        Button {
                            state.react(emoji, to: msg, in: room)
                        } label: {
                            Text("\(emoji) \(cnt)")
                                .font(.system(size: 11))
                                .padding(.horizontal, 6)
                                .padding(.vertical, 2)
                                .background(Color.secondary.opacity(0.14), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
                        }
                        .buttonStyle(.plain)
                    }
                }
            }
        }
    }

    private func hoverActions(_ msg: ComChatMessage, isMine: Bool, in room: ComRoom) -> some View {
        HStack(spacing: 4) {
            ForEach(["👍", "❤️", "🔥"], id: \.self) { em in
                Button(em) { state.react(em, to: msg, in: room) }
                    .buttonStyle(.plain).font(.system(size: 11))
            }
            Button { state.replyingTo = msg } label: {
                AppleIconView("undo", side: 13)
            }
            .buttonStyle(.borderless)
            .help(L("Reply"))
            if isMine {
                Button {
                    ComRelayClient.shared.deleteMessage(room: room, messageId: msg.id)
                    ComStore.shared.messages.removeAll { $0.id == msg.id }
                    ComStore.shared.save()
                    state.syncFromStore()
                } label: {
                    AppleIconView("trash", side: 13).foregroundStyle(.red)
                }
                .buttonStyle(.borderless)
                .help(L("Delete Message"))
            }
        }
        .padding(.horizontal, 7)
        .padding(.vertical, 3)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
        .shadow(radius: 3)
        .offset(y: -14)
    }

    @ViewBuilder
    private func deliveryCheckmark(_ status: ComDeliveryStatus) -> some View {
        let readColor = colorScheme == .dark ? Color(red: 0.45, green: 0.85, blue: 1.0) : Color(red: 0.18, green: 0.62, blue: 0.28)
        let sentColor = colorScheme == .dark ? Color.white.opacity(0.65) : Color(red: 0.28, green: 0.52, blue: 0.32).opacity(0.75)
        switch status {
        case .pending:
            Text("⏱").font(.system(size: 10)).foregroundStyle(sentColor).help(L("Waiting to be sent"))
        case .sent:
            Text("✓").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(sentColor).help(L("Sent to the server"))
        case .delivered:
            Text("✓✓").font(.system(size: 10.5, weight: .semibold)).foregroundStyle(sentColor).help(L("Delivered (removed from the server)"))
        case .read:
            Text("✓✓").font(.system(size: 10.5, weight: .bold)).foregroundStyle(readColor).help(L("Seen"))
        }
    }

    private func sendQuickMeetingInvite(in room: ComRoom) {
        guard state.termsAccepted(orRetry: { sendQuickMeetingInvite(in: room) }) else { return }
        let meet = ComStore.shared.createQuickMeeting()
        let link = ComStore.shared.inviteLink(for: meet)
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(link, forType: .string)
        let text = L("Join my COM42 meeting (in the browser, no account needed):") + "\n\(link)"
        let msg = ComStore.shared.addMessage(
            roomSlug: room.slug,
            sender: ComStore.shared.config.displayName,
            body: text,
            deliveryStatus: .pending
        )
        ComRelayClient.shared.sendMessage(room: room, messageId: msg.id, body: text)
        state.showToast(L("Meeting link sent and copied"))
    }

    private func sendDraft(in room: ComRoom) {
        let t = draftText.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        // The draft stays in the field until the terms are accepted (Cancel keeps it).
        guard room.kind == .saved || state.termsAccepted(orRetry: { sendDraft(in: room) }) else { return }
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
        guard room.kind == .saved || state.termsAccepted(orRetry: { attachFile(to: room) }) else { return }
        let panel = NSOpenPanel()
        panel.canChooseFiles = true
        panel.allowsMultipleSelection = false
        guard panel.runModal() == .OK, let url = panel.url else { return }
        sendFile(url, to: room)
    }

    /// Sends a file (picked, or a recorded voice message) with the relay rules for offline recipients.
    private func sendFile(_ url: URL, to room: ComRoom) {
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
        guard state.termsAccepted(orRetry: { sendFile(url, to: room) }) else { return }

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
        state.showToast(L("Sending %@…", url.lastPathComponent))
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
                    if ok { state.showToast(L("File sent (removed from the server once delivered)")) }
                }
            case .failure(let err):
                state.showToast(err.localizedDescription)
            }
        }
    }
}

// MARK: - Sheets (Phone Registration, Add Contact, New Room, Join Link, Settings)

private struct AddContactSheet: View {
    @Environment(\.dismiss) var dismiss
    @State private var name = ""
    @State private var dnccId = ""
    @State private var foundMatches: [[String: Any]] = []
    @State private var searched = false

    /// People are found only by their exact Dannie ID; the relay answers the account, the Dannie ID and the name —
    /// never an email or phone number.
    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(L("Add Contact")).font(.title3.bold())
            Text(L("Find a person by their Dannie ID (DN- and ten digits).")).font(.caption).foregroundStyle(.secondary)
            TextField(L("Contact name (optional)"), text: $name).textFieldStyle(.roundedBorder)
            HStack {
                TextField("DN-1234567890", text: $dnccId).textFieldStyle(.roundedBorder)
                Button(L("Find")) {
                    ComRelayClient.shared.lookupUser(dnccId) { arr in
                        foundMatches = arr
                        searched = true
                    }
                }
                .buttonStyle(.borderedProminent)
                .disabled(ComRelayClient.lookupQuery(dnccId) == nil)
            }
            if !foundMatches.isEmpty {
                ForEach(0..<foundMatches.count, id: \.self) { i in
                    let m = foundMatches[i]
                    let dn = (m["displayName"] as? String) ?? L("User")
                    let dnId = (m["dnccId"] as? String) ?? ""
                    let uid = (m["userId"] as? String) ?? ""
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(dn.isEmpty ? dnId : dn).fontWeight(.semibold)
                            Text(dnId).font(.caption.monospaced()).foregroundStyle(.secondary)
                        }
                        Spacer()
                        if ComBlockList.shared.isBlocked(id: uid) {
                            Text(L("Blocked")).font(.caption).foregroundStyle(.red)
                        }
                        Button(L("Add")) {
                            let c = OFF42Contact(
                                id: "u-\(uid)",
                                name: name.isEmpty ? (dn.isEmpty ? dnId : dn) : name,
                                email: "",
                                phone: "",
                                company: "",
                                com42Slug: "",
                                favorite: false,
                                source: "com42",
                                registeredUserId: uid,
                                username: nil,
                                isOnline: m["online"] as? Bool
                            )
                            OFF42ContactStore.shared.upsert(c)
                            ComAppState.shared.openChat(with: c, startCall: false)
                            dismiss()
                        }
                        .buttonStyle(.borderedProminent)
                        .disabled(ComBlockList.shared.isBlocked(id: uid))
                    }
                    .padding(8)
                    .background(Color.green.opacity(0.10))
                    .clipShape(RoundedRectangle(cornerRadius: 8))
                }
            } else if searched {
                Text(L("No one with this Dannie ID uses COM42 yet."))
                    .font(.caption).foregroundStyle(.secondary)
            }
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }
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
            Text(L("New Meeting")).font(.title3.bold())
            TextField(L("Room name (for example, Stand-up)"), text: $title).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }
                Button(L("Create and Start")) {
                    let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
                    let slug = ComStore.meetingSlug(for: clean.isEmpty ? "meet-\(Int.random(in: 100...999))" : clean)
                    let r = ComStore.shared.ensureRoom(slug: slug, title: clean.isEmpty ? slug : clean, kind: .meeting, asHost: true)
                    ComAppState.shared.startCall(in: r, audioOnly: false)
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
            Text(L("Join by Invitation")).font(.title3.bold())
            TextField(L("https://com.off42.cc/join/… or com42://join/…"), text: $link).textFieldStyle(.roundedBorder)
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }
                Button(L("Join")) {
                    if let slug = ComStore.parseInviteSlug(link) {
                        let r = ComStore.shared.ensureRoom(slug: slug, title: ComStore.parseInviteTitle(link), asHost: false)
                        let audioOnly = link.contains("audioOnly=1")
                        ComAppState.shared.startCall(in: r, audioOnly: audioOnly)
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
            Text(L("COM42 Server Settings")).font(.title3.bold())
            Form {
                TextField(L("Your name"), text: $name)
                TextField(L("Server address"), text: $baseURL)
                TextField("WebSocket / SFU", text: $sfuURL)
                OFF42ContactsSyncSection()
                ComBlockedPeopleSection()
                ComTermsSection()
            }
            .formStyle(.grouped)
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }
                Button(L("Save")) {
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
        .frame(width: 430, height: 560)
    }
}

// MARK: - Window Controller Wrapper

final class ComWindowController: NSWindowController, NSWindowDelegate {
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
        win.delegate = self
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        if ComAppState.shared.inCallRoomSlug != nil {
            ComAppState.shared.endActiveCall(sendCancel: true)
        }
        return true
    }

    func windowWillClose(_ notification: Notification) {
        if ComAppState.shared.inCallRoomSlug != nil {
            ComAppState.shared.endActiveCall(sendCancel: true)
        }
    }

    func joinRoom(slug: String, title: String? = nil, autoStartCall: Bool = true) {
        let r = ComStore.shared.ensureRoom(slug: slug, title: title, asHost: false)
        if autoStartCall { ComAppState.shared.startCall(in: r, audioOnly: false) }
        else { ComAppState.shared.selectedRoomId = r.id }
    }
    @objc func newRoomAction() { ComAppState.shared.showNewRoomSheet = true }
    @objc func joinByLinkAction() { ComAppState.shared.showJoinLinkSheet = true }
    @objc func serverSettingsAction() { ComAppState.shared.showSettingsSheet = true }
}
