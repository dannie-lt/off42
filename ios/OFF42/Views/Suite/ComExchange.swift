import Contacts
import ContactsUI
import EventKit
import EventKitUI
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// COM42 with other apps on iPhone and iPad: contacts in and out (system Contacts, vCard files), calls in the system
// calendar, chats exported as text or PDF, received files to other apps and Files, and files or links shared into
// COM42. Apple system UI throughout (Contacts picker and card, Calendar editor, share sheet, document picker).
// Contact matching stays on the device; nothing from the address book is sent to the relay.

// MARK: - vCard

enum ComVCard {
    /// Contacts in a vCard 3.0 or 4.0 file (one or many cards).
    static func contacts(from data: Data) -> [ComContact] {
        if let cards = try? CNContactVCardSerialization.contacts(with: data), !cards.isEmpty {
            let read = cards.compactMap(ComContact.init(cn:))
            if !read.isEmpty { return read }
        }
        return parse(String(decoding: data, as: UTF8.self))
    }

    /// A plain reader for what the system reader leaves out (some vCard 4.0 files): FN, N, EMAIL, TEL, ORG.
    static func parse(_ text: String) -> [ComContact] {
        let unfolded = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\n ", with: "")
            .replacingOccurrences(of: "\n\t", with: "")
        var out: [ComContact] = []
        var fn = "", n = "", email = "", tel = "", org = "", inside = false
        for raw in unfolded.components(separatedBy: "\n") {
            let line = raw.trimmingCharacters(in: .whitespaces)
            let upper = line.uppercased()
            if upper == "BEGIN:VCARD" { inside = true; fn = ""; n = ""; email = ""; tel = ""; org = ""; continue }
            if upper == "END:VCARD" {
                inside = false
                let name = !fn.isEmpty ? fn : n
                guard !name.isEmpty || !email.isEmpty || !tel.isEmpty else { continue }
                let phone = ComContact.normalizePhone(tel)
                out.append(ComContact(id: "vcf-" + UUID().uuidString, name: name.isEmpty ? (email.isEmpty ? tel : email) : name,
                                      email: email, phone: phone.isEmpty ? tel : phone, company: org, com42Slug: "",
                                      favorite: false, source: "vcard"))
                continue
            }
            guard inside, let colon = line.firstIndex(of: ":") else { continue }
            // Property name without group prefix ("item1.TEL") and parameters.
            let head = line[..<colon].split(separator: ";").first.map(String.init) ?? ""
            let key = (head.split(separator: ".").last.map(String.init) ?? head).uppercased()
            var value = unescape(String(line[line.index(after: colon)...]))
            switch key {
            case "FN": fn = value
            case "N" where n.isEmpty:
                let parts = value.split(separator: ";", omittingEmptySubsequences: false).map(String.init)
                n = [parts.count > 1 ? parts[1] : "", parts.first ?? ""].filter { !$0.isEmpty }.joined(separator: " ")
            case "EMAIL" where email.isEmpty: email = value.lowercased()
            case "TEL" where tel.isEmpty:
                if value.lowercased().hasPrefix("tel:") { value = String(value.dropFirst(4)) }
                tel = value
            case "ORG" where org.isEmpty: org = value.split(separator: ";").first.map(String.init) ?? value
            default: break
            }
        }
        return out
    }

    private static func unescape(_ s: String) -> String {
        s.replacingOccurrences(of: "\\,", with: ",").replacingOccurrences(of: "\\;", with: ";")
            .replacingOccurrences(of: "\\n", with: "\n").replacingOccurrences(of: "\\\\", with: "\\")
    }

    /// vCard 3.0 of the contacts (the system writer, read by Contacts, Outlook, Google and the Mac apps).
    static func data(for contacts: [ComContact]) -> Data {
        (try? CNContactVCardSerialization.data(with: contacts.map(\.cnContact))) ?? Data()
    }

    /// A .vcf file in the temporary folder, named after the contact (or "Contacts" for several).
    static func file(for contacts: [ComContact]) -> URL? {
        guard !contacts.isEmpty else { return nil }
        let base = contacts.count == 1 ? contacts[0].name : tr("com_contacts")
        let url = ComExportFiles.folder().appendingPathComponent(ComExportFiles.safeName(base) + ".vcf")
        do { try data(for: contacts).write(to: url, options: .atomic) } catch { return nil }
        return url
    }
}

extension ComContact {
    /// A COM42 contact from a system contact (picker, full read, vCard).
    init?(cn c: CNContact) {
        let given = c.isKeyAvailable(CNContactGivenNameKey) ? c.givenName : ""
        let family = c.isKeyAvailable(CNContactFamilyNameKey) ? c.familyName : ""
        let full = [given, family].filter { !$0.isEmpty }.joined(separator: " ")
        let email = c.isKeyAvailable(CNContactEmailAddressesKey) ? ((c.emailAddresses.first?.value as String?) ?? "") : ""
        let tel = c.isKeyAvailable(CNContactPhoneNumbersKey) ? (c.phoneNumbers.first?.value.stringValue ?? "") : ""
        let org = c.isKeyAvailable(CNContactOrganizationNameKey) ? c.organizationName : ""
        let name = !full.isEmpty ? full : (!org.isEmpty ? org : (!email.isEmpty ? email : tel))
        guard !name.isEmpty else { return nil }
        let phone = ComContact.normalizePhone(tel)
        self.init(id: c.identifier.isEmpty ? "vcf-" + UUID().uuidString : "ios-\(c.identifier)", name: name,
                  email: email.lowercased(), phone: phone.isEmpty ? tel : phone, company: org, com42Slug: "",
                  favorite: false, source: "ios")
    }

    /// The contact as a system contact (for "Add to Contacts" and vCard export).
    var cnContact: CNMutableContact {
        let c = CNMutableContact()
        let parts = name.split(separator: " ", maxSplits: 1).map(String.init)
        if email == name || phone == name {
            c.givenName = ""
        } else {
            c.givenName = parts.first ?? ""
            c.familyName = parts.count > 1 ? parts[1] : ""
        }
        c.organizationName = company
        if !email.isEmpty { c.emailAddresses = [CNLabeledValue(label: CNLabelHome, value: email as NSString)] }
        if !phone.isEmpty { c.phoneNumbers = [CNLabeledValue(label: CNLabelPhoneNumberMobile, value: CNPhoneNumber(stringValue: phone))] }
        if let slug = com42Slug.isEmpty ? nil : com42Slug,
           let url = URL(string: "\(ComStore.shared.config.publicBaseURL)/join/\(slug)") {
            c.urlAddresses = [CNLabeledValue(label: "COM42", value: url.absoluteString as NSString)]
        }
        return c
    }
}

extension ComContactStore {
    /// Adds contacts from Contacts or a vCard; a contact already here (same id, email or phone) is updated in place
    /// and keeps what COM42 knows about it (favourite, chat, COM42 account).
    func merge(_ incoming: [ComContact]) {
        for var c in incoming {
            let em = c.email.lowercased(), ph = ComContact.normalizePhone(c.phone)
            if let old = contacts.first(where: { $0.id == c.id || (!em.isEmpty && $0.email.lowercased() == em)
                || (!ph.isEmpty && ComContact.normalizePhone($0.phone) == ph) }) {
                c.id = old.id
                c.favorite = old.favorite
                c.com42Slug = old.com42Slug
                c.registeredUserId = old.registeredUserId
                c.username = old.username
                if c.email.isEmpty { c.email = old.email }
                if c.phone.isEmpty { c.phone = old.phone }
                if c.company.isEmpty { c.company = old.company }
            }
            upsert(c, persist: false)
        }
        save()
    }
}

// MARK: - System Contacts

enum ComDeviceContacts {
    private static let key = "com_sync_device_contacts"

    /// "Keep in sync with Contacts": read the whole address book when COM42 opens. Off by default.
    static var syncEnabled: Bool {
        get { UserDefaults.standard.bool(forKey: key) }
        set { UserDefaults.standard.set(newValue, forKey: key) }
    }

    static var available: Bool { Bundle.main.object(forInfoDictionaryKey: "NSContactsUsageDescription") != nil }

    static let keys: [CNKeyDescriptor] = [CNContactGivenNameKey, CNContactFamilyNameKey, CNContactOrganizationNameKey,
                                          CNContactEmailAddressesKey, CNContactPhoneNumbersKey] as [CNKeyDescriptor]

    /// All contacts (asks for access the first time); nil when access is refused.
    static func readAll(completion: @escaping ([ComContact]?) -> Void) {
        let store = CNContactStore()
        store.requestAccess(for: .contacts) { granted, _ in
            guard granted else { DispatchQueue.main.async { completion(nil) }; return }
            var out: [ComContact] = []
            try? store.enumerateContacts(with: CNContactFetchRequest(keysToFetch: keys)) { c, _ in
                if let x = ComContact(cn: c) { out.append(x) }
            }
            DispatchQueue.main.async { completion(out) }
        }
    }
}

/// Presents Apple's own controllers (Contacts picker and card, Calendar editor, share sheet, Files) over the app.
final class ComSystemUI: NSObject, CNContactPickerDelegate, CNContactViewControllerDelegate, EKEventEditViewDelegate {
    static let shared = ComSystemUI()
    private var picked: (([ComContact]) -> Void)?
    private lazy var eventStore = EKEventStore()

    static func top() -> UIViewController? {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        var vc = scenes.flatMap(\.windows).first(where: \.isKeyWindow)?.rootViewController
        while let p = vc?.presentedViewController { vc = p }
        return vc
    }

    private func present(_ vc: UIViewController, from source: CGRect? = nil) {
        guard let top = Self.top() else { return }
        if let pop = vc.popoverPresentationController {
            pop.sourceView = top.view
            pop.sourceRect = source ?? CGRect(x: top.view.bounds.midX, y: top.view.bounds.midY, width: 1, height: 1)
            pop.permittedArrowDirections = source == nil ? [] : .any
        }
        top.present(vc, animated: true)
    }

    // Contacts picker: no permission needed, the user picks one or several people.
    func pickContacts(_ done: @escaping ([ComContact]) -> Void) {
        picked = done
        let picker = CNContactPickerViewController()
        picker.delegate = self
        present(picker)
    }

    func contactPicker(_ picker: CNContactPickerViewController, didSelect contacts: [CNContact]) {
        picked?(contacts.compactMap(ComContact.init(cn:)))
        picked = nil
    }

    func contactPickerDidCancel(_ picker: CNContactPickerViewController) { picked = nil }

    /// "Add to Contacts": the system new-contact card, filled in; the user saves it there.
    func addToContacts(_ contact: ComContact) {
        let card = CNContactViewController(forNewContact: contact.cnContact)
        card.contactStore = CNContactStore()
        card.delegate = self
        present(UINavigationController(rootViewController: card))
    }

    func contactViewController(_ viewController: CNContactViewController, didCompleteWith contact: CNContact?) {
        viewController.dismiss(animated: true)
    }

    /// "Schedule Call": the system event editor with the call's join link (no calendar permission needed; the
    /// user picks the calendar and saves in Apple's editor).
    func scheduleCall(title: String, link: URL, start: Date = ComSchedule.nextSlot()) {
        let editor = EKEventEditViewController()
        editor.eventStore = eventStore
        editor.editViewDelegate = self
        editor.event = ComSchedule.event(in: eventStore, title: title, link: link, start: start)
        present(editor)
    }

    func eventEditViewController(_ controller: EKEventEditViewController, didCompleteWith action: EKEventEditViewAction) {
        controller.dismiss(animated: true)
    }

    func share(_ items: [Any]) {
        present(UIActivityViewController(activityItems: items, applicationActivities: nil))
    }

    /// "Save to Files": a copy in a folder the user picks.
    func saveToFiles(_ url: URL) {
        present(UIDocumentPickerViewController(forExporting: [url], asCopy: true))
    }
}

// MARK: - Calendar

enum ComSchedule {
    /// The next half hour at least 10 minutes away.
    static func nextSlot(after now: Date = Date(), calendar: Calendar = .current) -> Date {
        let soon = now.addingTimeInterval(10 * 60)
        let minute = calendar.component(.minute, from: soon)
        let add = minute == 0 || minute == 30 ? 0 : (minute < 30 ? 30 - minute : 60 - minute)
        let rounded = calendar.date(byAdding: .minute, value: add, to: soon) ?? soon
        return calendar.date(bySetting: .second, value: 0, of: rounded) ?? rounded
    }

    static func event(in store: EKEventStore, title: String, link: URL, start: Date) -> EKEvent {
        let e = EKEvent(eventStore: store)
        e.title = title
        e.startDate = start
        e.endDate = start.addingTimeInterval(30 * 60)
        e.url = link
        e.location = link.absoluteString
        e.notes = notes(link: link)
        return e
    }

    static func notes(link: URL) -> String {
        "\(tr("com_meeting_invite_text"))\n\(link.absoluteString)"
    }
}

// MARK: - Chat export

enum ComExportFiles {
    static func folder() -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("COM42-export", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }

    static func safeName(_ s: String) -> String {
        let bad = CharacterSet(charactersIn: "/\\:?%*|\"<>\n\r")
        let cleaned = s.components(separatedBy: bad).joined(separator: " ").trimmingCharacters(in: .whitespaces)
        return cleaned.isEmpty ? "COM42" : String(cleaned.prefix(80))
    }
}

enum ComChatExport {
    /// The chat as plain text: a header, then "[date time] Sender: text" lines; files, calls and replies are named.
    static func text(room: ComRoom, messages: [ComChatMessage]) -> String {
        var lines = [room.title, room.kind == .saved ? "" : ComStore.shared.inviteLink(for: room), ""]
            .filter { !$0.isEmpty }
        lines.append("")
        for m in messages {
            let when = m.timestampISO
            if m.isSystem {
                lines.append("[\(when)] \(ComSystemText.display(m.body))")
                continue
            }
            var body = m.body
            if let att = m.attachmentName, !att.isEmpty { body = body.isEmpty ? "📎 \(att)" : "\(body)\n📎 \(att)" }
            if let rp = m.replyPreview, !rp.isEmpty { body = "↩︎ \(rp)\n\(body)" }
            lines.append("[\(when)] \(m.sender): \(body)")
        }
        return lines.joined(separator: "\n") + "\n"
    }

    static func textFile(room: ComRoom, messages: [ComChatMessage]) -> URL? {
        let url = ComExportFiles.folder().appendingPathComponent(ComExportFiles.safeName(room.title) + ".txt")
        do { try text(room: room, messages: messages).write(to: url, atomically: true, encoding: .utf8) } catch { return nil }
        return url
    }

    /// The same text as an A4 PDF (system fonts, any script and direction the text system supports).
    static func pdfFile(room: ComRoom, messages: [ComChatMessage]) -> URL? {
        let url = ComExportFiles.folder().appendingPathComponent(ComExportFiles.safeName(room.title) + ".pdf")
        let page = CGRect(x: 0, y: 0, width: 595, height: 842)
        let inset = page.insetBy(dx: 48, dy: 56)
        let para = NSMutableParagraphStyle()
        para.paragraphSpacing = 6
        para.baseWritingDirection = .natural
        let full = NSMutableAttributedString(string: room.title + "\n\n", attributes: [
            .font: UIFont.systemFont(ofSize: 18, weight: .semibold), .paragraphStyle: para,
        ])
        let body = text(room: room, messages: messages).components(separatedBy: "\n").dropFirst().joined(separator: "\n")
        full.append(NSAttributedString(string: body, attributes: [
            .font: UIFont.systemFont(ofSize: 11), .foregroundColor: UIColor.black, .paragraphStyle: para,
        ]))
        let storage = NSTextStorage(attributedString: full)
        let layout = NSLayoutManager()
        storage.addLayoutManager(layout)
        let renderer = UIGraphicsPDFRenderer(bounds: page)
        do {
            try renderer.writePDF(to: url) { ctx in
                var glyphs = 0
                repeat {
                    let container = NSTextContainer(size: inset.size)
                    layout.addTextContainer(container)
                    let range = layout.glyphRange(for: container)
                    guard range.length > 0 else { break }
                    ctx.beginPage()
                    layout.drawBackground(forGlyphRange: range, at: inset.origin)
                    layout.drawGlyphs(forGlyphRange: range, at: inset.origin)
                    glyphs = NSMaxRange(range)
                } while glyphs < layout.numberOfGlyphs
            }
        } catch { return nil }
        return url
    }
}

// MARK: - Opened in COM42 from other apps

enum ComPendingShare: Equatable, Identifiable {
    case file(URL)
    case text(String)

    var id: String {
        switch self {
        case .file(let u): return "f:" + u.absoluteString
        case .text(let t): return "t:" + t
        }
    }

    var title: String {
        switch self {
        case .file(let u): return u.lastPathComponent
        case .text(let t): return t
        }
    }
}

extension ComICSSummary {
    /// A COM42 call link anywhere in an invitation (URL, LOCATION or DESCRIPTION).
    static func joinLink(in text: String) -> URL? {
        let unfolded = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\n ", with: "")
            .replacingOccurrences(of: "\\n", with: " ").replacingOccurrences(of: "\\,", with: ",")
        let separators = CharacterSet.whitespacesAndNewlines.union(CharacterSet(charactersIn: "\"<>;,"))
        for word in unfolded.components(separatedBy: separators) {
            var w = word
            if let r = w.range(of: "https://") ?? w.range(of: "com42://") { w = String(w[r.lowerBound...]) } else { continue }
            if w.contains("/join/") || w.hasPrefix("com42://"), let u = URL(string: w),
               ComStore.parseInviteSlug(u.absoluteString) != nil { return u }
        }
        return nil
    }

    static func joinLink(at url: URL) -> URL? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        return (try? String(contentsOf: url, encoding: .utf8)).flatMap(joinLink(in:))
    }
}

extension ComAppState {
    func openChat(_ room: ComRoom) {
        tab = .chats
        selectedRoomId = room.id
    }

    /// What another app opened in COM42: call links join, invitations with a COM42 link join that call, vCards
    /// add contacts, other files and links go to a chat the user picks.
    func handleIncoming(url: URL) {
        if url.isFileURL {
            switch url.pathExtension.lowercased() {
            case "vcf", "vcard":
                importVCard(at: url)
                return
            case "ics":
                if let join = ComICSSummary.joinLink(at: url) { handle(url: join); return }
            default: break
            }
            // A copy of our own, as the original may be in another app's inbox.
            let copy = ComExportFiles.folder().appendingPathComponent(url.lastPathComponent)
            let scoped = url.startAccessingSecurityScopedResource()
            try? FileManager.default.removeItem(at: copy)
            let ok = (try? FileManager.default.copyItem(at: url, to: copy)) != nil
            if scoped { url.stopAccessingSecurityScopedResource() }
            pendingShare = .file(ok ? copy : url)
            return
        }
        if url.scheme == "com42", url.host == "share",
           let text = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "text" })?.value {
            pendingShare = .text(text)
            return
        }
        if ComStore.parseInviteSlug(url.absoluteString) != nil,
           url.scheme == "com42" || url.path.contains("/join/") {
            handle(url: url)
            return
        }
        if url.scheme == "https" || url.scheme == "http" { pendingShare = .text(url.absoluteString) }
    }

    /// "Schedule Call" for a chat or call room: the system calendar editor with the room's join link.
    func scheduleCall(in room: ComRoom) {
        guard let link = URL(string: store.inviteLink(for: room)) else { return }
        let title = room.kind == .direct ? tr("com_call_with", room.title) : room.title
        ComSystemUI.shared.scheduleCall(title: title, link: link)
    }

    /// "Schedule Call" with no room yet: a new call room by link, put in the calendar.
    func scheduleNewCall() {
        guard termsAccepted(orRetry: { [weak self] in self?.scheduleNewCall() }) else { return }
        let room = store.createQuickMeeting()
        syncFromStore()
        // The room's own title names the time it was made; the event is named after the app instead.
        guard let link = URL(string: store.inviteLink(for: room)) else { return }
        ComSystemUI.shared.scheduleCall(title: "COM42", link: link)
    }

    func exportChat(_ room: ComRoom, pdf: Bool) {
        let msgs = messages(for: room)
        let file = pdf ? ComChatExport.pdfFile(room: room, messages: msgs) : ComChatExport.textFile(room: room, messages: msgs)
        if let file { ComSystemUI.shared.share([file]) }
    }
}

// MARK: - Views

/// Picks the chat for a file or link shared into COM42.
struct ComShareToChatSheet: View {
    @ObservedObject var state: ComAppState
    let share: ComPendingShare
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            List {
                Section {
                    Label {
                        Text(share.title).lineLimit(2)
                    } icon: {
                        KitIcon(name: { if case .file = share { return "attach" } else { return "link" } }(), side: 20)
                    }
                    .foregroundStyle(Theme.sub)
                }
                Section(tr("com_chats")) {
                    ForEach(state.rooms) { room in
                        Button {
                            dismiss()
                            state.deliverPendingShare(to: room)
                        } label: {
                            HStack(spacing: 12) {
                                ComAvatar(kind: room.kind, title: room.title, size: 36)
                                Text(room.kind == .saved ? tr("com_saved_messages") : room.title).foregroundStyle(.primary)
                            }
                        }
                        .accessibilityIdentifier("com-share-to-\(room.slug)")
                    }
                }
            }
            .navigationTitle(tr("com_send_to_chat"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) {
                    Button(tr("cancel")) { state.pendingShare = nil; dismiss() }
                }
            }
        }
        .onAppear { _ = state.store.ensureSavedMessagesRoom(); state.syncFromStore() }
    }
}

/// The contacts list's Import & Export row: a system action sheet (a row of a selectable list does not open menus).
struct ComContactsExchangeMenu: View {
    @ObservedObject var state: ComAppState
    @ObservedObject var contacts: ComContactStore
    @State private var asking = false
    @State private var importingFile = false

    var body: some View {
        Button { asking = true } label: {
            Label { Text(state.contactSyncMessage ?? tr("com_import_export")) } icon: { KitIcon(name: "refresh", side: 20) }
        }
        .accessibilityIdentifier("com-import-contacts")
        .confirmationDialog(tr("com_import_export"), isPresented: $asking, titleVisibility: .visible) {
            Button(tr("com_contacts_choose")) {
                ComSystemUI.shared.pickContacts { picked in
                    guard !picked.isEmpty else { return }
                    ComContactStore.shared.merge(picked)
                    state.showToast(tr("com_vcard_imported", picked.count))
                }
            }
            Button(tr("com_vcard_import")) { importingFile = true }
            if !contacts.contacts.isEmpty {
                Button(tr("com_vcard_export_all")) {
                    if let file = ComVCard.file(for: contacts.contacts) { ComSystemUI.shared.share([file]) }
                }
            }
            if ComDeviceContacts.available {
                Button(tr("com_import_contacts")) { state.importDeviceContacts() }
            }
            Button(tr("cancel"), role: .cancel) {}
        }
        .fileImporter(isPresented: $importingFile, allowedContentTypes: [.vCard], allowsMultipleSelection: true) { result in
            if case .success(let urls) = result { for u in urls { state.importVCard(at: u) } }
        }
    }
}

/// The "Keep in sync with Contacts" switch in COM42 settings.
struct ComContactsSyncToggle: View {
    @ObservedObject var state: ComAppState
    @State private var on = ComDeviceContacts.syncEnabled

    var body: some View {
        if ComDeviceContacts.available {
            VStack(alignment: .leading, spacing: 4) {
                Toggle(tr("com_sync_device_contacts"), isOn: $on).tint(Theme.accent)
                    .accessibilityIdentifier("com-sync-contacts")
                Text(tr("com_sync_device_contacts_detail")).font(.footnote).foregroundStyle(Theme.sub)
            }
            .onChange(of: on) { _, value in
                ComDeviceContacts.syncEnabled = value
                if value { state.importDeviceContacts() }
            }
        }
    }
}
