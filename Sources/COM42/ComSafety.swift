import AppKit
import Foundation
import Shared
import SharedContacts
import SwiftUI

// MARK: - Blocking and reporting (on this device; the relay is not changed)
//
// A blocked person is stored in `blocked-<account>.json` beside comstore.json, one list per signed-in account
// ("local" when signed out). People are identified by what the relay gives: a COM42/Dannie account's user id
// (OIDC `sub`: chat `senderId`, call invites' `fromUserId`, contacts' `registeredUserId`), or, for a guest who joined a
// room by link without an account, the participant id the call page uses in that room (it is also their chat
// `senderId`). Messages without a usable sender id (older ones, or sent while signed out, `senderId` "local") are
// matched by the sender's name, and only in their room. The iPhone and iPad app (ios/OFF42/Views/Suite/ComSafety.swift)
// keeps the same file and rules.

struct ComBlockedPerson: Codable, Equatable, Hashable, Identifiable {
    var id: String
    var name: String
    /// The room a guest was blocked in (also where an account was met; nil for a contact or a direct chat).
    var roomSlug: String?
    var isAccount: Bool
    var blockedAt: Date = Date()

    var key: String { "\(id)|\(roomSlug ?? "")" }
}

/// Who a message, a call participant, a contact or a caller is.
struct ComPersonRef: Equatable, Hashable {
    var id: String
    var name: String
    var roomSlug: String?
    var isAccount: Bool

    /// A sender known only by name: matched in that room only.
    var byName: Bool { id.hasPrefix("name:") }
}

final class ComBlockList {
    static let shared = ComBlockList(root: ComStore.dataRoot)

    let root: URL
    private(set) var account: String
    private(set) var people: [ComBlockedPerson] = []
    var onChange: (() -> Void)?

    init(root: URL, account: String = "") {
        self.root = root
        self.account = account
        load()
    }

    static func fileName(for account: String) -> String {
        let safe = account.filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-" || $0 == "_") }
        return "blocked-\(safe.isEmpty ? "local" : String(safe.prefix(80))).json"
    }

    var fileURL: URL { root.appendingPathComponent(Self.fileName(for: account)) }

    /// Switches to the list of another account (sign-in, sign-out).
    func use(account newAccount: String) {
        guard newAccount != account else { return }
        account = newAccount
        load()
        onChange?()
    }

    func load() {
        guard let data = try? Data(contentsOf: fileURL),
              let list = try? JSONDecoder().decode([ComBlockedPerson].self, from: data) else { people = []; return }
        people = list
    }

    private func save() {
        try? FileManager.default.createDirectory(at: root, withIntermediateDirectories: true)
        if let data = try? JSONEncoder().encode(people) { try? data.write(to: fileURL, options: .atomic) }
    }

    func entry(for ref: ComPersonRef) -> ComBlockedPerson? {
        people.first { $0.id == ref.id && (!ref.byName || $0.roomSlug == ref.roomSlug) }
    }

    func isBlocked(_ ref: ComPersonRef?) -> Bool { ref.map { entry(for: $0) != nil } ?? false }

    /// An account or participant id (call invites, presence, contacts, call participants).
    func isBlocked(id: String?) -> Bool {
        guard let id, !id.isEmpty else { return false }
        return people.contains { $0.id == id && !$0.id.hasPrefix("name:") }
    }

    func block(_ ref: ComPersonRef) {
        guard !isBlocked(ref) else { return }
        people.append(ComBlockedPerson(id: ref.id, name: ref.name, roomSlug: ref.roomSlug, isAccount: ref.isAccount))
        save()
        onChange?()
    }

    func unblock(_ person: ComBlockedPerson) {
        people.removeAll { $0.key == person.key }
        save()
        onChange?()
    }
}

enum ComPeople {
    static func isMine(_ msg: ComChatMessage, myUserId: String, myName: String) -> Bool {
        !msg.isSystem && (msg.sender == myName || (!myUserId.isEmpty && msg.senderId == myUserId))
    }

    /// The person who wrote a message (nil for system lines and the user's own messages).
    static func sender(of msg: ComChatMessage, in room: ComRoom, myUserId: String, myName: String,
                       knownAccounts: Set<String>) -> ComPersonRef? {
        guard !msg.isSystem, !isMine(msg, myUserId: myUserId, myName: myName) else { return nil }
        let sid = (msg.senderId ?? "").trimmingCharacters(in: .whitespaces)
        if !sid.isEmpty && sid != "local" {
            let account = room.kind == .direct || knownAccounts.contains(sid)
            return ComPersonRef(id: sid, name: msg.sender, roomSlug: account ? nil : room.slug, isAccount: account)
        }
        if room.kind == .direct, let peer = room.peerUserId, !peer.isEmpty {
            return ComPersonRef(id: peer, name: msg.sender, roomSlug: nil, isAccount: true)
        }
        return ComPersonRef(id: "name:\(msg.sender)", name: msg.sender, roomSlug: room.slug, isAccount: false)
    }

    static func contact(_ c: OFF42Contact) -> ComPersonRef? {
        guard let uid = c.registeredUserId, !uid.isEmpty else { return nil }
        return ComPersonRef(id: uid, name: c.name, roomSlug: nil, isAccount: true)
    }

    static func directPeer(of room: ComRoom) -> ComPersonRef? {
        guard room.kind == .direct, let uid = room.peerUserId, !uid.isEmpty else { return nil }
        return ComPersonRef(id: uid, name: room.title, roomSlug: nil, isAccount: true)
    }

    static func callPeer(id: String, name: String, roomSlug: String) -> ComPersonRef {
        ComPersonRef(id: id, name: name, roomSlug: roomSlug, isAccount: false)
    }

    /// The message a chat row previews: the last one not from a blocked person.
    static func previewMessage(_ messages: [ComChatMessage], room: ComRoom, isBlocked: (ComChatMessage) -> Bool) -> ComChatMessage? {
        messages.last { $0.roomId == room.id && !isBlocked($0) }
    }

    /// Presence without blocked people.
    static func visiblePresence(_ map: [String: Bool], blocked: ComBlockList) -> Set<String> {
        Set(map.filter { $0.value && !blocked.isBlocked(id: $0.key) }.keys)
    }
}

/// Incoming direct calls from blocked people are declined at once: no ring, no banner, no notification.
enum ComCallScreening {
    struct Declined: Equatable { var callId: String; var fromUserId: String; var roomSlug: String }

    static func split(_ events: [[String: Any]], blocked: ComBlockList) -> (keep: [[String: Any]], decline: [Declined]) {
        var keep: [[String: Any]] = [], decline: [Declined] = []
        for ev in events {
            let from = (ev["fromUserId"] as? String) ?? ""
            if (ev["type"] as? String) == "call_ring" && blocked.isBlocked(id: from) {
                decline.append(Declined(callId: (ev["id"] as? String) ?? "", fromUserId: from, roomSlug: (ev["roomSlug"] as? String) ?? ""))
            } else {
                keep.append(ev)
            }
        }
        return (keep, decline)
    }
}

// MARK: - Reports (an email the user reviews and sends; nothing is sent automatically)

enum ComReportReason: String, CaseIterable, Identifiable {
    case spam, harassment, sexual, violence, illegal, other
    var id: String { rawValue }

    var title: String {
        switch self {
        case .spam: return L("Spam")
        case .harassment: return L("Harassment or hate")
        case .sexual: return L("Sexual content")
        case .violence: return L("Violence or threats")
        case .illegal: return L("Illegal content")
        case .other: return L("Something else")
        }
    }
}

struct ComReport {
    // The report's address, subject and field names are a fixed format for the support team, not interface text.
    static let address = "info@dnn.cc"
    static let subject = "COM42 report"

    var reason: ComReportReason
    var details: String = ""
    var reporterDnccId: String
    var reporterUserId: String
    var person: ComPersonRef
    var roomSlug: String?
    var message: ComChatMessage?
    var platform: String
    var date: Date = Date()

    var body: String {
        let iso = ISO8601DateFormatter()
        var lines = ["COM42 report", "", "Reason: \(reason.rawValue)"]
        let text = details.trimmingCharacters(in: .whitespacesAndNewlines)
        if !text.isEmpty { lines.append("Details: \(text)") }
        lines.append("")
        if reporterUserId.isEmpty && reporterDnccId.isEmpty {
            lines.append("Reporter: not signed in")
        } else {
            lines.append("Reporter Dannie ID: \(reporterDnccId.isEmpty ? "-" : reporterDnccId)")
            lines.append("Reporter account: \(reporterUserId.isEmpty ? "-" : reporterUserId)")
        }
        lines.append("Reported person: \(person.name)")
        if person.byName {
            lines.append("Reported person ID: none (matched by name)")
        } else {
            lines.append("Reported person ID: \(person.id) (\(person.isAccount ? "COM42 account" : "guest participant"))")
        }
        lines.append("Room: \(roomSlug ?? person.roomSlug ?? "-")")
        if let m = message {
            lines.append("Message ID: \(m.id)")
            lines.append("Message time: \(m.timestampISO)")
            if let att = m.attachmentName, !att.isEmpty { lines.append("Attachment: \(att)") }
            lines.append("Message text:")
            lines.append(m.body.isEmpty ? "-" : m.body)
        }
        lines.append("")
        lines.append("Reported at: \(iso.string(from: date))")
        lines.append("App: \(platform)")
        return lines.joined(separator: "\n")
    }

    /// RFC 6068 mailto: every reserved character percent-encoded (a "+" would read as a space in some clients).
    var mailtoURL: URL? {
        var allowed = CharacterSet.alphanumerics
        allowed.insert(charactersIn: "-._~")
        func enc(_ s: String) -> String { s.addingPercentEncoding(withAllowedCharacters: allowed) ?? "" }
        return URL(string: "mailto:\(Self.address)?subject=\(enc(Self.subject))&body=\(enc(body))")
    }

    static var macPlatform: String {
        let v = Bundle.main.object(forInfoDictionaryKey: "CFBundleShortVersionString") as? String ?? "dev"
        let os = ProcessInfo.processInfo.operatingSystemVersion
        return "COM42 \(v), macOS \(os.majorVersion).\(os.minorVersion)"
    }

    /// Opens the user's mail app with the report filled in: Mail's compose window, else any mailto handler, else the
    /// report is copied. Returns false when it was only copied.
    @discardableResult
    func compose() -> Bool {
        if let service = NSSharingService(named: .composeEmail), service.canPerform(withItems: [body]) {
            service.recipients = [Self.address]
            service.subject = Self.subject
            service.perform(withItems: [body])
            return true
        }
        if let url = mailtoURL, NSWorkspace.shared.urlForApplication(toOpen: url) != nil, NSWorkspace.shared.open(url) {
            return true
        }
        NSPasteboard.general.clearContents()
        NSPasteboard.general.setString(body, forType: .string)
        return false
    }
}

/// What the report sheet is about: a person, and the message when reporting one.
struct ComReportTarget: Identifiable {
    var id = UUID()
    var person: ComPersonRef
    var roomSlug: String?
    var message: ComChatMessage?
}

/// One person in the call, as the call page reports them.
struct ComCallPeerInfo: Identifiable, Equatable {
    var id: String
    var name: String
    var me: Bool
    var host: Bool
}

enum ComCallPage {
    /// The page's participants (globals of web/com42-guest/index.html).
    static let snapshotScript = """
    (function(){try{return JSON.stringify({host:canModerate(),hostId:hostPeerId,me:myPeerId,\
    peers:latestPeers.map(function(p){return {id:p.peerId,name:p.name};})});}catch(e){return '';}})()
    """

    /// Hides blocked participants' tiles and silences their tracks on this device; restores them when unblocked.
    static func screeningScript(blockedIds: [String]) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: blockedIds)) ?? Data("[]".utf8)
        let list = String(decoding: data, as: UTF8.self)
        return """
        (function(b){try{peers.forEach(function(e,id){var hide=b.indexOf(id)>=0;if(!hide&&!e.com42Hidden)return;\
        e.com42Hidden=hide;e.tileEl.style.display=hide?'none':'';e.videoEl.muted=hide;\
        var s=e.videoEl.srcObject;if(s&&s.getTracks)s.getTracks().forEach(function(t){t.enabled=!hide;});});}catch(x){}})(\(list))
        """
    }

    static func parse(_ json: String) -> (peers: [ComCallPeerInfo], isHost: Bool)? {
        guard let obj = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
        let me = obj["me"] as? String ?? ""
        let hostId = obj["hostId"] as? String
        let peers = ((obj["peers"] as? [[String: Any]]) ?? []).compactMap { p -> ComCallPeerInfo? in
            guard let id = p["id"] as? String else { return nil }
            return ComCallPeerInfo(id: id, name: (p["name"] as? String) ?? "", me: id == me, host: id == hostId)
        }
        return (peers, (obj["host"] as? Bool) ?? false)
    }

    static func kickScript(_ peerId: String) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: [peerId])) ?? Data("[\"\"]".utf8)
        let arg = String(String(decoding: data, as: UTF8.self).dropFirst().dropLast())
        return "try{moderatePeer(\(arg),'kick')}catch(e){}"
    }
}

// MARK: - Sheets

struct ComReportSheet: View {
    let target: ComReportTarget
    @Environment(\.dismiss) private var dismiss
    @State private var reason: ComReportReason = .spam
    @State private var details = ""
    @State private var alsoBlock = true

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            Text(target.message == nil ? L("Report %@", target.person.name) : L("Report Message"))
                .font(.title3.bold())
            if let m = target.message, !m.body.isEmpty {
                Text(m.body)
                    .font(.system(size: 12))
                    .foregroundStyle(.secondary)
                    .lineLimit(3)
                    .padding(8)
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .background(Color.secondary.opacity(0.10), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
            }
            Text(L("What’s wrong?")).font(.headline)
            Picker("", selection: $reason) {
                ForEach(ComReportReason.allCases) { r in Text(r.title).tag(r) }
            }
            .pickerStyle(.radioGroup)
            .labelsHidden()
            .accessibilityIdentifier("com-report-reason")
            TextField(L("Details (optional)"), text: $details, axis: .vertical)
                .lineLimit(2...5)
                .textFieldStyle(.roundedBorder)
                .accessibilityIdentifier("com-report-details")
            if !ComBlockList.shared.isBlocked(target.person) {
                Toggle(L("Also block this person"), isOn: $alsoBlock)
                    .accessibilityIdentifier("com-report-block")
            }
            Text(L("The report opens as an email to %@ for you to review and send. It contains the reason, your Dannie ID, the person’s name and ID, the room and the message with its time.", ComReport.address))
                .font(.caption)
                .foregroundStyle(.secondary)
                .fixedSize(horizontal: false, vertical: true)
            HStack {
                Spacer()
                Button(L("Cancel")) { dismiss() }
                    .keyboardShortcut(.cancelAction)
                Button(L("Continue in Mail")) { send() }
                    .buttonStyle(.borderedProminent)
                    .keyboardShortcut(.defaultAction)
                    .accessibilityIdentifier("com-report-send")
            }
        }
        .padding(22)
        .frame(width: 440)
    }

    private func send() {
        let acc = OFF42AccountStore.shared.account
        let report = ComReport(reason: reason, details: details, reporterDnccId: acc.isSignedIn ? acc.dnccId : "",
                               reporterUserId: acc.isSignedIn ? acc.userId : "", person: target.person,
                               roomSlug: target.roomSlug, message: target.message, platform: ComReport.macPlatform)
        let state = ComAppState.shared
        if alsoBlock && !ComBlockList.shared.isBlocked(target.person) { state.block(target.person, toast: false) }
        dismiss()
        if !report.compose() { state.showToast(L("No email account is set up. The report was copied: paste it into an email to %@.", ComReport.address)) }
    }
}

/// "Blocked People" in COM42 settings.
struct ComBlockedPeopleSection: View {
    @ObservedObject private var state = ComAppState.shared

    var body: some View {
        Section(L("Blocked People")) {
            if state.blockedPeople.isEmpty {
                Text(L("No one is blocked.")).foregroundStyle(.secondary)
            }
            ForEach(state.blockedPeople) { p in
                HStack(spacing: 8) {
                    AppleIconView("xCircle", side: 15).foregroundStyle(.secondary)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.name.isEmpty ? p.id : p.name).lineLimit(1)
                        Text(p.isAccount || p.roomSlug == nil ? p.id : L("Guest in %@", p.roomSlug ?? ""))
                            .font(.caption)
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                            .textSelection(.enabled)
                    }
                    Spacer()
                    Button(L("Unblock")) { state.unblock(p) }
                        .controlSize(.small)
                        .accessibilityIdentifier("com-unblock-\(p.id)")
                }
            }
        }
    }
}

/// The call's participants (native, over the call page): Remove from Call for the host, Block and Report for everyone.
struct ComCallPeopleButton: View {
    let room: ComRoom
    @ObservedObject private var state = ComAppState.shared
    @State private var open = false
    @State private var confirmRemove: ComCallPeerInfo?
    private var hidden: Bool { state.callControlsHidden && !open }

    var body: some View {
        Button { open.toggle() } label: {
            HStack(spacing: 6) {
                AppleIconView("person.2", side: 14)
                Text(L("Participants")).font(.system(size: 12, weight: .medium))
                Text("\(max(1, state.callPeers.count))").font(.system(size: 11).monospacedDigit()).foregroundStyle(.secondary)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 5)
            .background(.ultraThinMaterial, in: Capsule())
        }
        .buttonStyle(.plain)
        .opacity(hidden ? 0 : 1)
        .allowsHitTesting(!hidden)
        .animation(.easeOut(duration: 0.2), value: hidden)
        .accessibilityIdentifier("com-call-people")
        .popover(isPresented: $open, arrowEdge: .bottom) {
            List {
                ForEach(state.callPeers) { p in
                    HStack(spacing: 8) {
                        Text(p.me ? L("%@ (you)", p.name) : p.name).lineLimit(1)
                        if p.host {
                            Text(L("Host")).font(.caption2).foregroundStyle(.secondary)
                        }
                        if ComBlockList.shared.isBlocked(id: p.id) {
                            Text(L("Blocked")).font(.caption2).foregroundStyle(.red)
                        }
                        Spacer()
                        if !p.me {
                            Menu {
                                if state.callIsHost {
                                    Button(L("Remove from Call")) { confirmRemove = p }
                                    Divider()
                                }
                                Button(L("Report…")) {
                                    state.reportTarget = ComReportTarget(person: ComPeople.callPeer(id: p.id, name: p.name, roomSlug: room.slug),
                                                                         roomSlug: room.slug)
                                }
                                if ComBlockList.shared.isBlocked(id: p.id) {
                                    Button(L("Unblock")) {
                                        if let e = state.blockedPeople.first(where: { $0.id == p.id }) { state.unblock(e) }
                                    }
                                } else {
                                    Button(L("Block…")) { state.pendingBlock = ComPeople.callPeer(id: p.id, name: p.name, roomSlug: room.slug) }
                                }
                            } label: {
                                AppleIconView("more", side: 14)
                            }
                            .menuStyle(.borderlessButton)
                            .menuIndicator(.hidden)
                            .fixedSize()
                            .accessibilityLabel(L("More"))
                        }
                    }
                }
            }
            .frame(width: 300, height: 260)
            .alert(L("Remove %@ from the call?", confirmRemove?.name ?? ""), isPresented: Binding(
                get: { confirmRemove != nil }, set: { if !$0 { confirmRemove = nil } })) {
                Button(L("Remove from Call"), role: .destructive) {
                    if let p = confirmRemove { state.removeFromCall(p) }
                    confirmRemove = nil
                }
                Button(L("Cancel"), role: .cancel) { confirmRemove = nil }
            } message: {
                Text(L("They can join again with the room link. With the waiting room on, you decide who comes in."))
            }
        }
    }
}

// MARK: - Self-test

enum ComSafetySelfTest {
    static func run(_ check: (Bool, String) -> Void) {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("com42-safety-\(UUID().uuidString)", isDirectory: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        // Fixture people and rooms (test data, not interface text).
        let me = "u-me", myName = "Sergey", teamName = "Team", peerName = "Irina", otherName = "Other"
        let team = ComRoom(id: "room-team", slug: "team", title: teamName, kind: .meeting, participants: [])
        let dm = ComRoom(id: "room-dm", slug: "dm-x", title: peerName, kind: .direct, participants: [], peerUserId: "u-irina")
        func msg(_ id: String, _ room: ComRoom, _ sender: String, _ senderId: String?, _ body: String) -> ComChatMessage {
            ComChatMessage(id: id, roomId: room.id, sender: sender, senderId: senderId, body: body, timestampISO: "10:15", isSystem: false)
        }
        let known: Set<String> = ["u-irina"]
        let list = ComBlockList(root: folder, account: me)
        let spam = msg("m1", team, "Spammer", "peer-77", "Buy now")
        let ref = ComPeople.sender(of: spam, in: team, myUserId: me, myName: myName, knownAccounts: known)
        check(ref?.id == "peer-77" && ref?.isAccount == false && ref?.roomSlug == "team", "A guest in a room is identified by their participant id")
        list.block(ref!)
        func hidden(_ m: ComChatMessage, _ r: ComRoom) -> Bool {
            list.isBlocked(ComPeople.sender(of: m, in: r, myUserId: me, myName: myName, knownAccounts: known))
        }
        check(hidden(msg("m2", team, "Spammer", "peer-77", "again"), team), "A blocked guest's next message is hidden")
        check(!hidden(msg("m3", team, "Marta", "peer-12", "hi"), team), "Other people's messages stay visible")
        check(!hidden(msg("m4", team, myName, me, "mine"), team) && ComPeople.sender(of: msg("m4", team, myName, me, "x"), in: team,
              myUserId: me, myName: myName, knownAccounts: known) == nil, "The user's own messages are never hidden")
        // Account blocked from a direct chat: hidden everywhere, invites declined, presence not shown.
        let dmRef = ComPeople.sender(of: msg("m5", dm, "Irina", "u-irina", "hey"), in: dm, myUserId: me, myName: myName, knownAccounts: known)
        check(dmRef?.isAccount == true && dmRef?.roomSlug == nil, "A direct chat's peer is identified by their account id")
        list.block(dmRef!)
        check(hidden(msg("m6", team, "Irina", "u-irina", "in the team room"), team), "A blocked account is hidden in every room")
        // Sent while signed out ("local") or older messages: by name, only in that room.
        let local = msg("m7", team, "Anon", "local", "x")
        list.block(ComPeople.sender(of: local, in: team, myUserId: me, myName: myName, knownAccounts: known)!)
        let other = ComRoom(id: "room-other", slug: "other", title: otherName, kind: .meeting, participants: [])
        check(hidden(msg("m8", team, "Anon", nil, "y"), team) && !hidden(msg("m9", other, "Anon", nil, "y"), other),
              "A sender known only by name is blocked in that room only")
        let rows = [msg("a", team, "Marta", "peer-12", "hello"), msg("b", team, "Spammer", "peer-77", "Buy now")]
        check(ComPeople.previewMessage(rows, room: team, isBlocked: { hidden($0, team) })?.id == "a", "The chat list previews the last visible message")
        // Invites from blocked people are declined, others ring.
        let events: [[String: Any]] = [
            ["type": "call_ring", "id": "c1", "fromUserId": "u-irina", "roomSlug": "dm-x"],
            ["type": "call_ring", "id": "c2", "fromUserId": "u-ok", "roomSlug": "dm-y"],
            ["type": "call_cancel", "id": "c3", "fromUserId": "u-irina"],
        ]
        let screened = ComCallScreening.split(events, blocked: list)
        check(screened.decline == [ComCallScreening.Declined(callId: "c1", fromUserId: "u-irina", roomSlug: "dm-x")]
              && screened.keep.count == 2 && !screened.keep.contains { ($0["id"] as? String) == "c1" },
              "A blocked person's call invite is declined without ringing")
        check(ComPeople.visiblePresence(["u-irina": true, "u-ok": true, "u-off": false], blocked: list) == ["u-ok"],
              "A blocked person's presence is not shown")
        // Persistence, per account.
        let reopened = ComBlockList(root: folder, account: me)
        check(reopened.people.count == 3 && reopened.isBlocked(id: "u-irina") && reopened.isBlocked(id: "peer-77"),
              "The blocked list is saved and read back")
        let otherAccount = ComBlockList(root: folder, account: "u-someone")
        check(otherAccount.people.isEmpty && ComBlockList.fileName(for: "") == "blocked-local.json", "Each account has its own blocked list")
        reopened.unblock(reopened.people.first { $0.id == "u-irina" }!)
        check(!ComBlockList(root: folder, account: me).isBlocked(id: "u-irina"), "Unblocking is saved")
        // The report email.
        var spamMsg = spam
        spamMsg.body = "Buy now: 50% off & free + more"
        let report = ComReport(reason: .harassment, details: "Keeps writing", reporterDnccId: "DN-1234567890", reporterUserId: me,
                               person: ref!, roomSlug: "team", message: spamMsg, platform: "COM42 test",
                               date: Date(timeIntervalSince1970: 1_800_000_000))
        let body = report.body
        check(["Reason: harassment", "Details: Keeps writing", "Reporter Dannie ID: DN-1234567890", "Reporter account: u-me",
               "Reported person: Spammer", "Reported person ID: peer-77 (guest participant)", "Room: team", "Message ID: m1",
               "Message time: 10:15", "Buy now: 50% off & free + more", "Reported at: 2027-01-15T08:00:00Z"].allSatisfy(body.contains),
              "The report email lists the reason, both people, the room and the message")
        let url = report.mailtoURL
        let comps = url.flatMap { URLComponents(url: $0, resolvingAgainstBaseURL: false) }
        check(url?.scheme == "mailto" && comps?.path == "info@dnn.cc"
              && comps?.queryItems?.first { $0.name == "subject" }?.value == "COM42 report"
              && comps?.queryItems?.first { $0.name == "body" }?.value == body
              && !(url?.absoluteString.contains("+") ?? true),
              "The report opens as a mailto to info@dnn.cc with the subject and body intact")
        let anon = ComReport(reason: .spam, reporterDnccId: "", reporterUserId: "", person: ref!, roomSlug: nil, message: nil, platform: "t")
        check(anon.body.contains("Reporter: not signed in") && !anon.body.contains("Message ID"), "A report without an account or message says so")
        // The call page bridge.
        let parsed = ComCallPage.parse(#"{"host":true,"hostId":"p1","me":"p1","peers":[{"id":"p1","name":"Sergey"},{"id":"p2","name":"Guest"}]}"#)
        check(parsed?.isHost == true && parsed?.peers.count == 2 && parsed?.peers[0].me == true && parsed?.peers[0].host == true
              && parsed?.peers[1].me == false, "Call participants and the host role are read from the page")
        check(ComCallPage.kickScript("p'2").contains(#"moderatePeer("p'2",'kick')"#)
              && ComCallPage.screeningScript(blockedIds: ["p2"]).hasSuffix(#"(["p2"])"#),
              "Removing and hiding call participants pass their ids safely")
    }
}
