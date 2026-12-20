import Combine
import Contacts
import Foundation

// EML42's copy of the shared OFF42 contacts (the Mac's Sources/SharedContacts/OFF42Contacts.swift): the same
// contacts.json records, kept in Application Support/OFF42/contacts.json of this app's container. COM42 and CAL42 on
// iOS keep their own prefixed copies; one address book across the iOS apps needs an App Group (see the report).

struct EmlContact: Identifiable, Codable, Equatable, Hashable {
    var id: String
    var name: String
    var email: String
    var phone: String
    var company: String
    var com42Slug: String
    var favorite: Bool
    var source: String // "local" | "macos" | "ios"
    var registeredUserId: String? = nil
    var username: String? = nil
    var isOnline: Bool? = nil

    var isRegisteredInCOM42: Bool { !(registeredUserId ?? "").isEmpty }
    var title: String { name.isEmpty ? email : name }

    var directCallSlug: String {
        if !com42Slug.isEmpty { return com42Slug }
        let base = (email.split(separator: "@").first.map(String.init) ?? name)
            .lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
        return base.isEmpty ? "call-\(id.prefix(6))" : "dm-\(base)"
    }
}

final class EmlContactStore: ObservableObject {
    static let shared = EmlContactStore()

    @Published var contacts: [EmlContact] = []
    @Published var syncStatus = ""
    let fileURL: URL

    static func defaultFile(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        let dir: URL
        if let custom = environment["K42_CONTACTS_DIR"], !custom.isEmpty {
            dir = URL(fileURLWithPath: custom, isDirectory: true)
        } else {
            dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
                .appendingPathComponent("OFF42", isDirectory: true)
        }
        return dir.appendingPathComponent("contacts.json")
    }

    init(fileURL: URL = EmlContactStore.defaultFile()) {
        self.fileURL = fileURL
        try? FileManager.default.createDirectory(at: fileURL.deletingLastPathComponent(), withIntermediateDirectories: true)
        load()
    }

    private static func order(_ a: EmlContact, _ b: EmlContact) -> Bool {
        if a.favorite != b.favorite { return a.favorite }
        return a.name.localizedCaseInsensitiveCompare(b.name) == .orderedAscending
    }

    func load() {
        guard let d = try? Data(contentsOf: fileURL), let arr = try? JSONDecoder().decode([EmlContact].self, from: d) else { return }
        contacts = arr.sorted(by: Self.order)
    }

    func save() {
        contacts.sort(by: Self.order)
        if let d = try? JSONEncoder().encode(contacts) { try? d.write(to: fileURL, options: .atomic) }
    }

    /// Adds a contact or replaces the one with the same id or e-mail address.
    func upsert(_ c: EmlContact) { merge([c]) }

    func merge(_ list: [EmlContact]) {
        for c in list {
            let em = c.email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
            if let i = contacts.firstIndex(where: { $0.id == c.id || (!em.isEmpty && $0.email.lowercased() == em) }) {
                contacts[i] = c
            } else {
                contacts.append(c)
            }
        }
        save()
    }

    func delete(_ id: String) {
        contacts.removeAll { $0.id == id }
        save()
    }

    func contact(email: String) -> EmlContact? {
        let e = email.lowercased()
        return contacts.first { !$0.email.isEmpty && $0.email.lowercased() == e }
    }

    func search(_ query: String) -> [EmlContact] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return contacts }
        return contacts.filter {
            $0.name.lowercased().contains(q) || $0.email.lowercased().contains(q)
                || $0.company.lowercased().contains(q) || $0.phone.lowercased().contains(q)
        }
    }

    /// Imports the people of the system's Contacts (iCloud, Google, Exchange) once the user allows it.
    func importFromSystemContacts() {
        guard EmlSystemAddressBook.mayAsk else { syncStatus = tr("eml_contacts_no_access"); return }
        let store = CNContactStore()
        store.requestAccess(for: .contacts) { [weak self] granted, _ in
            guard let self else { return }
            guard granted else {
                DispatchQueue.main.async { self.syncStatus = tr("eml_contacts_no_access") }
                return
            }
            let keys: [CNKeyDescriptor] = [CNContactGivenNameKey, CNContactFamilyNameKey, CNContactOrganizationNameKey,
                                           CNContactEmailAddressesKey, CNContactPhoneNumbersKey].map { $0 as CNKeyDescriptor }
            var found: [EmlContact] = []
            try? store.enumerateContacts(with: CNContactFetchRequest(keysToFetch: keys)) { cn, _ in
                let full = [cn.givenName, cn.familyName].filter { !$0.isEmpty }.joined(separator: " ")
                let email = (cn.emailAddresses.first?.value as String?) ?? ""
                guard !full.isEmpty || !email.isEmpty else { return }
                found.append(EmlContact(id: "ios-\(cn.identifier)", name: full.isEmpty ? email : full, email: email,
                                        phone: cn.phoneNumbers.first?.value.stringValue ?? "", company: cn.organizationName,
                                        com42Slug: "", favorite: false, source: "ios"))
            }
            DispatchQueue.main.async {
                self.merge(found)
                self.syncStatus = tr("eml_contacts_imported", found.count)
            }
        }
    }
}

// MARK: - The system Contacts as an address book (read only, on the user's request)

/// Names and addresses from the system Contacts for compose suggestions. Nothing is read until the user taps
/// "Suggest from Contacts" (the permission prompt appears then); the list is kept in memory only, never copied.
@MainActor
final class EmlSystemAddressBook: ObservableObject {
    static let shared = EmlSystemAddressBook()
    @Published private(set) var entries: [EmlAddressEntry] = []
    @Published private(set) var status: CNAuthorizationStatus = CNContactStore.authorizationStatus(for: .contacts)

    var canRead: Bool { status == .authorized || Self.isLimited(status) }

    private static func isLimited(_ s: CNAuthorizationStatus) -> Bool {
        if #available(iOS 18.0, *) { return s == .limited }
        return false
    }

    /// Loads the entries if access was already given (no prompt).
    func loadIfAllowed() {
        status = CNContactStore.authorizationStatus(for: .contacts)
        if canRead && entries.isEmpty { reload() }
    }

    /// Asks for access (only from a tap) and loads the entries.
    /// The system ends the app on a Contacts request without NSContactsUsageDescription in Info.plist.
    nonisolated static var mayAsk: Bool { Bundle.main.object(forInfoDictionaryKey: "NSContactsUsageDescription") != nil }

    func requestAccess() {
        guard Self.mayAsk else { status = .denied; return }
        CNContactStore().requestAccess(for: .contacts) { granted, _ in
            Task { @MainActor in
                self.status = CNContactStore.authorizationStatus(for: .contacts)
                if granted { self.reload() }
            }
        }
    }

    private func reload() {
        Task.detached(priority: .userInitiated) {
            let list = Self.read()
            await MainActor.run { self.entries = list }
        }
    }

    nonisolated private static func read() -> [EmlAddressEntry] {
        let keys: [CNKeyDescriptor] = [CNContactGivenNameKey, CNContactFamilyNameKey, CNContactOrganizationNameKey,
                                       CNContactEmailAddressesKey].map { $0 as CNKeyDescriptor }
        var out: [EmlAddressEntry] = []
        try? CNContactStore().enumerateContacts(with: CNContactFetchRequest(keysToFetch: keys)) { cn, _ in
            let name = [cn.givenName, cn.familyName].filter { !$0.isEmpty }.joined(separator: " ")
            for e in cn.emailAddresses {
                out.append(EmlAddressEntry(name: name.isEmpty ? cn.organizationName : name, email: e.value as String))
            }
        }
        return out
    }
}

struct EmlAddressEntry: Hashable {
    var name: String
    var email: String

    /// "Name <email>", or the bare address when there is no name.
    var formatted: String { name.isEmpty ? email : "\(name) <\(email)>" }
}

enum EmlAutocomplete {
    /// The text after the last comma: what is being typed in a To/Cc field.
    static func currentToken(_ field: String) -> String {
        String(field.split(separator: ",", omittingEmptySubsequences: false).last ?? "").trimmingCharacters(in: .whitespaces)
    }

    /// Replaces the token being typed with the chosen address and starts the next one.
    static func complete(_ field: String, with entry: EmlAddressEntry) -> String {
        var parts = field.split(separator: ",", omittingEmptySubsequences: false).map { $0.trimmingCharacters(in: .whitespaces) }
        if parts.isEmpty { parts = [""] }
        parts[parts.count - 1] = entry.formatted
        return parts.filter { !$0.isEmpty }.joined(separator: ", ") + ", "
    }

    /// Up to `limit` matches by name or address, OFF42 contacts first, without duplicates of an address already
    /// in the field.
    static func suggestions(for field: String, contacts: [EmlContact], system: [EmlAddressEntry], limit: Int = 5) -> [EmlAddressEntry] {
        let q = currentToken(field).lowercased()
        guard !q.isEmpty else { return [] }
        let present = Set(field.lowercased().components(separatedBy: CharacterSet(charactersIn: ",<> ")).filter { $0.contains("@") })
        var seen = Set<String>()
        var out: [EmlAddressEntry] = []
        let all = contacts.filter { !$0.email.isEmpty }.map { EmlAddressEntry(name: $0.name, email: $0.email) } + system
        for e in all where e.name.lowercased().contains(q) || e.email.lowercased().contains(q) {
            let key = e.email.lowercased()
            guard !present.contains(key), seen.insert(key).inserted else { continue }
            out.append(e)
            if out.count == limit { break }
        }
        return out
    }
}
