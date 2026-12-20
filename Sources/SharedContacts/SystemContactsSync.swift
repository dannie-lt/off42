import AppKit
import Combine
import Contacts
import Foundation
import Shared

// MARK: - Mac Contacts, behind a small interface (the self-test uses an in-memory one)

/// The fields OFF42 reads from and writes to a system card.
package struct SystemContactCard: Equatable {
    package var id: String
    package var givenName: String
    package var familyName: String
    package var organization: String
    package var emails: [String]
    package var phones: [String]

    package init(id: String, givenName: String, familyName: String, organization: String, emails: [String], phones: [String]) {
        self.id = id; self.givenName = givenName; self.familyName = familyName
        self.organization = organization; self.emails = emails; self.phones = phones
    }

    package var fullName: String { [givenName, familyName].filter { !$0.isEmpty }.joined(separator: " ") }

    package var asContact: OFF42Contact {
        var c = OFF42Contact(id: "mac-\(id)", name: fullName.isEmpty ? (emails.first ?? organization) : fullName,
                             email: "", phone: "", company: organization, com42Slug: "", favorite: false,
                             source: "macos", systemID: id)
        c.allEmails = emails
        c.allPhones = phones
        return c
    }

    /// The card after an edit made in OFF42. The name is split only when it changed, so a card's own given/family
    /// split (or a middle name kept in the given name) is left alone.
    package func applying(_ c: OFF42Contact) -> SystemContactCard {
        var card = self
        if c.name != fullName {
            let (g, f) = OFF42VCard.splitName(c.name)
            card.givenName = g; card.familyName = f
        }
        card.organization = c.company
        card.emails = c.allEmails
        card.phones = c.allPhones
        return card
    }
}

package protocol SystemContactsBackend: AnyObject {
    var isAuthorized: Bool { get }
    func requestAccess(_ completion: @escaping (Bool) -> Void)
    func fetchAll() throws -> [SystemContactCard]
    func update(_ card: SystemContactCard) throws
    /// Returns the new card's identifier.
    func add(_ card: SystemContactCard) throws -> String
}

/// CNContactStore. Notes are not read (that needs a special entitlement); labels of kept values are preserved.
package final class CNContactsBackend: SystemContactsBackend {
    private lazy var store = CNContactStore()
    private let keys: [CNKeyDescriptor] = [
        CNContactGivenNameKey as CNKeyDescriptor, CNContactFamilyNameKey as CNKeyDescriptor,
        CNContactOrganizationNameKey as CNKeyDescriptor, CNContactEmailAddressesKey as CNKeyDescriptor,
        CNContactPhoneNumbersKey as CNKeyDescriptor,
    ]

    package init() {}

    package var isAuthorized: Bool {
        CNContactStore.authorizationStatus(for: .contacts) == .authorized
    }

    package func requestAccess(_ completion: @escaping (Bool) -> Void) {
        store.requestAccess(for: .contacts) { ok, _ in DispatchQueue.main.async { completion(ok) } }
    }

    package func fetchAll() throws -> [SystemContactCard] {
        var out: [SystemContactCard] = []
        try store.enumerateContacts(with: CNContactFetchRequest(keysToFetch: keys)) { cn, _ in
            out.append(SystemContactCard(id: cn.identifier, givenName: cn.givenName, familyName: cn.familyName,
                                         organization: cn.organizationName,
                                         emails: cn.emailAddresses.map { $0.value as String },
                                         phones: cn.phoneNumbers.map { $0.value.stringValue }))
        }
        return out
    }

    package func update(_ card: SystemContactCard) throws {
        guard let mutable = try store.unifiedContact(withIdentifier: card.id, keysToFetch: keys).mutableCopy() as? CNMutableContact
        else { return }
        apply(card, to: mutable)
        let req = CNSaveRequest()
        req.update(mutable)
        try store.execute(req)
    }

    package func add(_ card: SystemContactCard) throws -> String {
        let mutable = CNMutableContact()
        apply(card, to: mutable)
        let req = CNSaveRequest()
        req.add(mutable, toContainerWithIdentifier: nil)
        try store.execute(req)
        return mutable.identifier
    }

    private func apply(_ card: SystemContactCard, to cn: CNMutableContact) {
        if cn.givenName != card.givenName { cn.givenName = card.givenName }
        if cn.familyName != card.familyName { cn.familyName = card.familyName }
        if cn.organizationName != card.organization { cn.organizationName = card.organization }
        let oldEmails = cn.emailAddresses
        cn.emailAddresses = card.emails.map { e in
            oldEmails.first { ($0.value as String).lowercased() == e.lowercased() }
                ?? CNLabeledValue(label: CNLabelOther, value: e as NSString)
        }
        let digits: (String) -> String = { $0.filter(\.isNumber) }
        let oldPhones = cn.phoneNumbers
        cn.phoneNumbers = card.phones.map { p in
            oldPhones.first { digits($0.value.stringValue) == digits(p) }
                ?? CNLabeledValue(label: CNLabelPhoneNumberMobile, value: CNPhoneNumber(stringValue: p))
        }
    }
}

// MARK: - Two-way sync (opt-in)

/// Optional sync between the OFF42 address book and Contacts on this Mac (iCloud, Google, Exchange…).
/// Off by default; access is requested only when the user turns it on. Cards are read on demand and when Contacts
/// change; OFF42 writes to a card only when the user edits that contact or chooses "Add to Contacts".
/// Nothing is sent anywhere: the sync is between two stores on this Mac.
package final class OFF42SystemContactsSync: ObservableObject {
    package static let shared = OFF42SystemContactsSync(store: .shared, backend: CNContactsBackend(),
                                                        settingsURL: OFF42ContactStore.supportDirectory
                                                            .appendingPathComponent("contacts-sync.json"))

    private struct Settings: Codable {
        var enabled = false
        /// Cards whose OFF42 copy was deleted: not imported again.
        var forgotten: [String] = []
    }

    @Published package private(set) var enabled = false
    @Published package var status = ""
    package let store: OFF42ContactStore
    package let backend: SystemContactsBackend
    private let settingsURL: URL?
    private var settings = Settings()
    private var observer: NSObjectProtocol?

    package init(store: OFF42ContactStore, backend: SystemContactsBackend, settingsURL: URL?) {
        _ = sharedContactsStringsRegistered
        self.store = store
        self.backend = backend
        self.settingsURL = settingsURL
        if let u = settingsURL, let d = try? Data(contentsOf: u), let s = try? JSONDecoder().decode(Settings.self, from: d) {
            settings = s
        }
        enabled = settings.enabled
        store.onDeleteSystemCard = { [weak self] id in self?.forget(systemID: id) }
    }

    private func saveSettings() {
        settings.enabled = enabled
        if let u = settingsURL, let d = try? JSONEncoder().encode(settings) { try? d.write(to: u, options: .atomic) }
    }

    /// At launch: reads the cards only if sync is on and access was already granted (never prompts).
    package func startIfEnabled() {
        guard enabled, backend.isAuthorized else { return }
        pull()
        observeChanges()
    }

    package func setEnabled(_ on: Bool) {
        guard on else {
            enabled = false
            saveSettings()
            if let o = observer { NotificationCenter.default.removeObserver(o); observer = nil }
            status = L("Sync with Mac Contacts is off")
            return
        }
        backend.requestAccess { [weak self] ok in
            guard let self else { return }
            guard ok else {
                self.enabled = false
                self.status = L("No access to macOS Contacts")
                return
            }
            self.enabled = true
            self.saveSettings()
            self.pull()
            self.observeChanges()
        }
    }

    private func observeChanges() {
        guard observer == nil, backend is CNContactsBackend else { return }
        observer = NotificationCenter.default.addObserver(forName: .CNContactStoreDidChange, object: nil, queue: .main) { [weak self] _ in
            self?.pull()
        }
    }

    /// Mac cards → OFF42. A card already linked replaces the linked contact's name, company, addresses and numbers.
    @discardableResult
    package func pull() -> (added: Int, updated: Int) {
        guard let cards = try? backend.fetchAll() else {
            status = L("No access to macOS Contacts")
            return (0, 0)
        }
        let forgotten = Set(settings.forgotten)
        let incoming = cards.filter { !forgotten.contains($0.id) && (!$0.fullName.isEmpty || !$0.emails.isEmpty || !$0.phones.isEmpty) }
            .map(\.asContact)
        let r = store.merge(incoming, overwriteFromSystem: true)
        status = L("Mac Contacts: %d new, %d updated", r.added, r.updated)
        return r
    }

    /// Saves a contact the user edited in OFF42; with sync on, the change also goes to the card it came from.
    package func saveUserEdit(_ c: OFF42Contact) {
        store.upsert(c)
        guard enabled, let sid = c.systemID, backend.isAuthorized else { return }
        do {
            let current = try backend.fetchAll().first { $0.id == sid }
            guard let card = current else { return }
            let updated = card.applying(c)
            if updated != card { try backend.update(updated) }
        } catch {
            status = L("Couldn't update the card in Mac Contacts")
        }
    }

    /// "Add to Contacts": with sync on, the card is created directly; otherwise Contacts opens the card for the
    /// user to confirm (no permission needed).
    package func addToSystem(_ c: OFF42Contact) {
        if enabled && backend.isAuthorized {
            let (g, f) = OFF42VCard.splitName(c.name)
            let card = SystemContactCard(id: "", givenName: g, familyName: f, organization: c.company,
                                         emails: c.allEmails, phones: c.allPhones)
            do {
                let id = try backend.add(card)
                var linked = c
                linked.systemID = id
                linked.source = "macos"
                store.upsert(linked)
                status = L("Added to Mac Contacts")
            } catch {
                status = L("Couldn't update the card in Mac Contacts")
            }
            return
        }
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("OFF42-contacts", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let safe = (c.name.isEmpty ? "Contact" : c.name).replacingOccurrences(of: "/", with: "-")
        let url = dir.appendingPathComponent("\(safe).vcf")
        guard (try? OFF42VCard.serialize([c], version: .v3).write(to: url, atomically: true, encoding: .utf8)) != nil else { return }
        if let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: "com.apple.AddressBook") {
            NSWorkspace.shared.open([url], withApplicationAt: app, configuration: NSWorkspace.OpenConfiguration())
        } else {
            NSWorkspace.shared.open(url)
        }
    }

    package func forget(systemID: String) {
        guard !settings.forgotten.contains(systemID) else { return }
        settings.forgotten.append(systemID)
        saveSettings()
    }
}
