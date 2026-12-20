import MessageUI
import SwiftUI
import UIKit

// MARK: - Blocking and reporting (the Mac's Sources/COM42/ComSafety.swift; the relay is not changed)
//
// A blocked person is stored in `blocked-<account>.json` beside comstore.json, one list per signed-in Dannie ID
// account ("local" when signed out). People are identified by what the relay gives: an account's user id (OIDC `sub`:
// chat `senderId`, call invites' `fromUserId`, contacts' `registeredUserId`), or, for a guest who joined a room by link
// without an account, the participant id the call page uses in that room (also their chat `senderId`). Messages
// without a usable sender id (older ones, or sent while signed out: `senderId` "local") are matched by the sender's
// name, only in their room.

struct ComBlockedPerson: Codable, Equatable, Hashable, Identifiable {
    var id: String
    var name: String
    /// The room a guest was blocked in (nil for a contact or a direct chat).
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
    static let shared = ComBlockList(root: ComStore.shared.dataRoot)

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
        if let data = try? JSONEncoder().encode(people) {
            try? data.write(to: fileURL, options: [.atomic, .completeFileProtectionUntilFirstUserAuthentication])
        }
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

    static func contact(_ c: ComContact) -> ComPersonRef? {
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

/// Incoming direct calls from blocked people are declined at once: no ring, no banner.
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

    /// Hides blocked participants' tiles in the call page and silences their tracks; restores them when unblocked.
    static func pageScript(blockedIds: [String]) -> String {
        let data = (try? JSONSerialization.data(withJSONObject: blockedIds)) ?? Data("[]".utf8)
        let list = String(decoding: data, as: UTF8.self)
        return """
        (function(b){try{peers.forEach(function(e,id){var hide=b.indexOf(id)>=0;if(!hide&&!e.com42Hidden)return;\
        e.com42Hidden=hide;e.tileEl.style.display=hide?'none':'';e.videoEl.muted=hide;\
        var s=e.videoEl.srcObject;if(s&&s.getTracks)s.getTracks().forEach(function(t){t.enabled=!hide;});});}catch(x){}})(\(list))
        """
    }
}

// MARK: - Reports (an email the user reviews and sends; nothing is sent automatically)

enum ComReportReason: String, CaseIterable, Identifiable {
    case spam, harassment, sexual, violence, illegal, other
    var id: String { rawValue }

    var title: String {
        switch self {
        case .spam: return tr("com_report_spam")
        case .harassment: return tr("com_report_harassment")
        case .sexual: return tr("com_report_sexual")
        case .violence: return tr("com_report_violence")
        case .illegal: return tr("com_report_illegal")
        case .other: return tr("com_report_other")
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

    static var devicePlatform: String {
        let info = Bundle.main.infoDictionary ?? [:]
        let app = (info["CFBundleDisplayName"] as? String) ?? (info["CFBundleName"] as? String) ?? "COM42"
        let version = (info["CFBundleShortVersionString"] as? String) ?? "dev"
        return "\(app) \(version), \(UIDevice.current.systemName) \(UIDevice.current.systemVersion), \(UIDevice.current.model)"
    }
}

/// What the report sheet is about: a person, and the message when reporting one.
struct ComReportTarget: Identifiable {
    var id = UUID()
    var person: ComPersonRef
    var roomSlug: String?
    var message: ComChatMessage?
}

/// The system mail composer (Mail accounts on the device), else any mail app through mailto:, else the report is copied.
final class ComReportMailer: NSObject, MFMailComposeViewControllerDelegate {
    static let shared = ComReportMailer()

    func compose(_ report: ComReport, copied: @escaping () -> Void) {
        if MFMailComposeViewController.canSendMail(), let top = ComSystemUI.top() {
            let vc = MFMailComposeViewController()
            vc.mailComposeDelegate = self
            vc.setToRecipients([ComReport.address])
            vc.setSubject(ComReport.subject)
            vc.setMessageBody(report.body, isHTML: false)
            top.present(vc, animated: true)
            return
        }
        guard let url = report.mailtoURL else { copy(report, copied); return }
        UIApplication.shared.open(url) { ok in if !ok { self.copy(report, copied) } }
    }

    private func copy(_ report: ComReport, _ copied: @escaping () -> Void) {
        UIPasteboard.general.string = report.body
        copied()
    }

    func mailComposeController(_ controller: MFMailComposeViewController, didFinishWith result: MFMailComposeResult, error: Error?) {
        controller.dismiss(animated: true)
    }
}

// MARK: - Sheets and sections

struct ComReportSheet: View {
    @ObservedObject var state: ComAppState
    let target: ComReportTarget
    @Environment(\.dismiss) private var dismiss
    @State private var reason: ComReportReason = .spam
    @State private var details = ""
    @State private var alsoBlock = true

    var body: some View {
        NavigationStack {
            Form {
                if let m = target.message, !m.body.isEmpty {
                    Section {
                        Text(m.body).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(4)
                    }
                }
                Section(tr("com_report_why")) {
                    ForEach(ComReportReason.allCases) { r in
                        Button { reason = r } label: {
                            HStack {
                                Text(r.title).foregroundStyle(Theme.text)
                                Spacer()
                                if reason == r { Image(suite: "checkmark", side: 18).foregroundStyle(Theme.accentText) }
                            }
                        }
                        .accessibilityAddTraits(reason == r ? .isSelected : [])
                        .accessibilityIdentifier("com-report-reason-\(r.rawValue)")
                    }
                }
                Section {
                    TextField(tr("com_report_details"), text: $details, axis: .vertical)
                        .lineLimit(2...5)
                        .accessibilityIdentifier("com-report-details")
                    if !ComBlockList.shared.isBlocked(target.person) {
                        Toggle(tr("com_report_also_block"), isOn: $alsoBlock).tint(Theme.accent)
                            .accessibilityIdentifier("com-report-block")
                    }
                } footer: {
                    Text(tr("com_report_note", ComReport.address))
                }
            }
            .navigationTitle(target.message == nil ? tr("com_report_person_title", target.person.name) : tr("com_report_message_title"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("cancel")) { dismiss() }.accessibilityIdentifier("com-report-cancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("com_report_continue")) { send() }.accessibilityIdentifier("com-report-send")
                }
            }
        }
        .presentationDetents([.large])
    }

    private func send() {
        let account = ComAccount.shared
        let signedIn = account.isSignedIn
        let report = ComReport(reason: reason, details: details, reporterDnccId: signedIn ? account.profile.dnccId : "",
                               reporterUserId: signedIn ? account.profile.userId : "", person: target.person,
                               roomSlug: target.roomSlug, message: target.message, platform: ComReport.devicePlatform)
        if alsoBlock && !ComBlockList.shared.isBlocked(target.person) { state.block(target.person, toast: false) }
        dismiss()
        // After the sheet is gone, so the mail composer can be presented.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {
            ComReportMailer.shared.compose(report) { state.showToast(tr("com_report_copied", ComReport.address)) }
        }
    }
}

/// "Blocked People" in COM42 settings.
struct ComBlockedPeopleSection: View {
    @ObservedObject var state: ComAppState

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            Text(tr("com_blocked_people")).font(.subheadline.weight(.semibold))
            if state.blockedPeople.isEmpty {
                Text(tr("com_blocked_none")).font(.footnote).foregroundStyle(Theme.sub)
                    .accessibilityIdentifier("com-blocked-none")
            }
            ForEach(state.blockedPeople) { p in
                HStack(spacing: 10) {
                    Image(suite: "xCircle", side: 20).foregroundStyle(Theme.sub)
                    VStack(alignment: .leading, spacing: 1) {
                        Text(p.name.isEmpty ? p.id : p.name).font(.body).lineLimit(1)
                        Text(p.isAccount || p.roomSlug == nil ? p.id : tr("com_blocked_guest_in", p.roomSlug ?? ""))
                            .font(.footnote).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                    Spacer(minLength: 4)
                    Button(tr("com_unblock")) { state.unblock(p) }
                        .buttonStyle(ComCardButtonStyle(primary: false))
                        .accessibilityIdentifier("com-unblock-\(p.id)")
                }
                .accessibilityElement(children: .contain)
            }
        }
        .padding(12)
        .frame(maxWidth: .infinity, alignment: .leading)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("com-blocked-people")
    }
}

/// Report and Block/Unblock for a person, in context menus and the chat's More menu.
struct ComPersonMenuItems: View {
    @ObservedObject var state: ComAppState
    let person: ComPersonRef
    var roomSlug: String?
    var message: ComChatMessage?
    /// Closes the sheet the menu is in first (the call's participants), so the root can present the next step.
    var leaving: (() -> Void)?

    var body: some View {
        Button { then { state.reportTarget = ComReportTarget(person: person, roomSlug: roomSlug, message: message) } } label: {
            Label(tr("com_report"), suite: "warn")
        }
        .accessibilityIdentifier("com-report")
        if let entry = ComBlockList.shared.entry(for: person) {
            Button { state.unblock(entry) } label: { Label(tr("com_unblock"), suite: "xCircle") }
                .accessibilityIdentifier("com-unblock")
        } else {
            Button(role: .destructive) { then { state.pendingBlock = person } } label: { Label(tr("com_block"), suite: "xCircle") }
                .accessibilityIdentifier("com-block")
        }
    }

    private func then(_ action: @escaping () -> Void) {
        guard let leaving else { action(); return }
        leaving()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.5, execute: action)
    }
}

/// The confirmation before blocking, and the report sheet (attached once, at the root of COM42).
struct ComSafetyPresenter: ViewModifier {
    @ObservedObject var state: ComAppState

    func body(content: Content) -> some View {
        content
            .sheet(item: $state.reportTarget) { target in ComReportSheet(state: state, target: target) }
            .alert(tr("com_block_title", state.pendingBlock?.name ?? ""),
                   isPresented: Binding(get: { state.pendingBlock != nil }, set: { if !$0 { state.pendingBlock = nil } })) {
                Button(tr("com_block"), role: .destructive) {
                    if let ref = state.pendingBlock { state.block(ref) }
                    state.pendingBlock = nil
                }
                .accessibilityIdentifier("com-block-confirm")
                Button(tr("cancel"), role: .cancel) { state.pendingBlock = nil }
            } message: {
                if let ref = state.pendingBlock, !ref.isAccount, let slug = ref.roomSlug {
                    Text(tr("com_block_detail") + "\n\n"
                         + tr("com_block_guest_detail", state.rooms.first { $0.slug == slug }?.title ?? slug))
                } else {
                    Text(tr("com_block_detail"))
                }
            }
    }
}
