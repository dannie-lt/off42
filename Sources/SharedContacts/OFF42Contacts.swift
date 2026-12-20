import Combine
import Contacts
import CryptoKit
import Foundation
import Shared

/// Single unified offline contact model shared across EML42, COM42, and CAL42.
/// Stored at `~/Library/Application Support/OFF42/contacts.json` and optionally synced from macOS Contacts.
package struct OFF42Contact: Identifiable, Codable, Equatable, Hashable {
    package var id: String
    package var name: String
    package var email: String
    package var phone: String
    package var company: String
    package var com42Slug: String
    package var favorite: Bool
    package var source: String // "local" | "macos"
    package var registeredUserId: String? = nil
    package var username: String? = nil
    package var isOnline: Bool? = nil
    // Optional so contacts.json written by earlier builds still decodes.
    /// Further addresses and numbers beyond `email` / `phone` (vCard, CSV and Mac Contacts keep them all).
    package var extraEmails: [String]? = nil
    package var extraPhones: [String]? = nil
    package var note: String? = nil
    /// `CNContact.identifier` of the system card this contact came from (edits go back to that card).
    package var systemID: String? = nil

    package init(id: String, name: String, email: String, phone: String, company: String, com42Slug: String,
                 favorite: Bool, source: String, registeredUserId: String? = nil, username: String? = nil,
                 isOnline: Bool? = nil, extraEmails: [String]? = nil, extraPhones: [String]? = nil,
                 note: String? = nil, systemID: String? = nil) {
        self.id = id; self.name = name; self.email = email; self.phone = phone; self.company = company
        self.com42Slug = com42Slug; self.favorite = favorite; self.source = source
        self.registeredUserId = registeredUserId; self.username = username; self.isOnline = isOnline
        self.extraEmails = extraEmails; self.extraPhones = extraPhones; self.note = note; self.systemID = systemID
    }

    /// Every address: the primary first, without blanks or duplicates.
    package var allEmails: [String] {
        get { Self.unique([email] + (extraEmails ?? []), key: { $0.lowercased() }) }
        set {
            let list = Self.unique(newValue, key: { $0.lowercased() })
            email = list.first ?? ""
            extraEmails = list.count > 1 ? Array(list.dropFirst()) : nil
        }
    }

    /// Every number: the primary first, without blanks or duplicates (compared by digits).
    package var allPhones: [String] {
        get { Self.unique([phone] + (extraPhones ?? []), key: { $0.filter(\.isNumber) }) }
        set {
            let list = Self.unique(newValue, key: { $0.filter(\.isNumber) })
            phone = list.first ?? ""
            extraPhones = list.count > 1 ? Array(list.dropFirst()) : nil
        }
    }

    private static func unique(_ values: [String], key: (String) -> String) -> [String] {
        var seen = Set<String>()
        var out: [String] = []
        for raw in values {
            let v = raw.trimmingCharacters(in: .whitespacesAndNewlines)
            let k = key(v)
            guard !v.isEmpty, !k.isEmpty, seen.insert(k).inserted else { continue }
            out.append(v)
        }
        return out
    }

    package static func normalizePhone(_ raw: String) -> String {
        let digits = raw.filter { $0.isNumber }
        guard digits.count >= 7 else { return "" }
        if digits.count == 11 && digits.hasPrefix("8") {
            return "+7" + digits.dropFirst()
        }
        return "+" + digits
    }

    package static func phoneHash(_ raw: String) -> String {
        let norm = normalizePhone(raw)
        guard !norm.isEmpty else { return "" }
        let digest = SHA256.hash(data: Data(norm.utf8))
        return digest.map { String(format: "%02x", $0) }.joined()
    }

    package var normalizedPhone: String { Self.normalizePhone(phone) }
    package var hashedPhone: String { Self.phoneHash(phone) }
    package var isRegisteredInCOM42: Bool { !(registeredUserId ?? "").isEmpty }

    package var displayInitials: String {
        let parts = name.split(separator: " ")
        if parts.count >= 2 { return String(parts[0].prefix(1) + parts[1].prefix(1)).uppercased() }
        let src = name.isEmpty ? email : name
        return String(src.prefix(2)).uppercased()
    }

    package var directCallSlug: String {
        if !com42Slug.isEmpty { return com42Slug }
        let base = (email.split(separator: "@").first.map(String.init) ?? name)
            .lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber || $0 == "-") }
        return base.isEmpty ? "call-\(id.prefix(6))" : "dm-\(base)"
    }
}

package final class OFF42ContactStore: ObservableObject {
    package static let shared = OFF42ContactStore()

    @Published package var contacts: [OFF42Contact] = []
    @Published package var syncStatus: String = ""
    /// Set by the Mac Contacts sync: called with the card id when a synced contact is deleted in OFF42.
    package var onDeleteSystemCard: ((String) -> Void)?

    private let fileURL: URL

    /// `~/Library/Application Support/OFF42`, shared by the OFF42 apps.
    package static let supportDirectory: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("OFF42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    package convenience init() {
        self.init(fileURL: Self.supportDirectory.appendingPathComponent("contacts.json"))
    }

    /// A store kept in another file (self-tests never touch the user's address book).
    package init(fileURL: URL) {
        _ = sharedContactsStringsRegistered
        self.fileURL = fileURL
        load()
    }

    package func load() {
        guard let d = try? Data(contentsOf: fileURL),
              let arr = try? JSONDecoder().decode([OFF42Contact].self, from: d) else { return }
        contacts = arr.sorted {
            if $0.favorite != $1.favorite { return $0.favorite }
            return $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
        }
    }

    package func save() {
        contacts.sort {
            if $0.favorite != $1.favorite { return $0.favorite }
            return $0.name.localizedCaseInsensitiveCompare($1.name) == .orderedAscending
        }
        if let d = try? JSONEncoder().encode(contacts) {
            try? d.write(to: fileURL, options: .atomic)
        }
    }

    package func upsert(_ c: OFF42Contact) {
        let em = c.email.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if let i = contacts.firstIndex(where: { $0.id == c.id || (!em.isEmpty && $0.email.lowercased() == em) }) {
            contacts[i] = c
        } else {
            contacts.append(c)
        }
        save()
    }

    package func delete(_ id: String) {
        if let sid = contacts.first(where: { $0.id == id })?.systemID {
            // Deleting here never deletes the Mac card; it only stops it from coming back on the next sync.
            onDeleteSystemCard?(sid)
        }
        contacts.removeAll { $0.id == id }
        save()
    }

    /// Adds imported contacts, merging with an existing one that has the same system card, address or number.
    /// Existing values are kept; new addresses and numbers are added to them.
    @discardableResult
    package func merge(_ incoming: [OFF42Contact], overwriteFromSystem: Bool = false) -> (added: Int, updated: Int) {
        var added = 0, updated = 0
        for c in incoming {
            let emails = Set(c.allEmails.map { $0.lowercased() })
            let phones = Set(c.allPhones.map { OFF42Contact.normalizePhone($0) }.filter { !$0.isEmpty })
            let idx = contacts.firstIndex { ($0.systemID != nil && $0.systemID == c.systemID) }
                ?? contacts.firstIndex { !emails.isDisjoint(with: $0.allEmails.map { $0.lowercased() }) }
                ?? contacts.firstIndex { !phones.isDisjoint(with: $0.allPhones.map { OFF42Contact.normalizePhone($0) }) }
            guard let i = idx else {
                var n = c
                if contacts.contains(where: { $0.id == n.id }) { n.id = UUID().uuidString }
                contacts.append(n)
                added += 1
                continue
            }
            var e = contacts[i]
            let before = e
            if overwriteFromSystem {
                // The Mac card is the source of truth for the fields it has; OFF42-only fields stay.
                e.name = c.name.isEmpty ? e.name : c.name
                e.company = c.company
                e.allEmails = c.allEmails
                e.allPhones = c.allPhones
                e.systemID = c.systemID
                e.source = c.source
            } else {
                if e.name.isEmpty || e.name == e.email { e.name = c.name }
                if e.company.isEmpty { e.company = c.company }
                e.allEmails = e.allEmails + c.allEmails
                e.allPhones = e.allPhones + c.allPhones
                if (e.note ?? "").isEmpty, let n = c.note, !n.isEmpty { e.note = n }
                if e.systemID == nil, c.systemID != nil { e.systemID = c.systemID; e.source = c.source }
                if e.com42Slug.isEmpty { e.com42Slug = c.com42Slug }
            }
            if e != before { contacts[i] = e; updated += 1 }
        }
        if added + updated > 0 { save() }
        return (added, updated)
    }

    package func search(_ query: String) -> [OFF42Contact] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        guard !q.isEmpty else { return contacts }
        return contacts.filter {
            $0.name.lowercased().contains(q)
                || $0.email.lowercased().contains(q)
                || $0.company.lowercased().contains(q)
                || $0.phone.lowercased().contains(q)
        }
    }

    /// Imports contacts from the user's macOS Contacts (iCloud / Google / Exchange) in 1 click.
    package func importFromMacOSContacts() {
        let store = CNContactStore()
        store.requestAccess(for: .contacts) { [weak self] granted, err in
            DispatchQueue.main.async {
                guard granted, let self else {
                    self?.syncStatus = L("No access to macOS Contacts")
                    return
                }
                let keys: [CNKeyDescriptor] = [
                    CNContactGivenNameKey as CNKeyDescriptor,
                    CNContactFamilyNameKey as CNKeyDescriptor,
                    CNContactOrganizationNameKey as CNKeyDescriptor,
                    CNContactEmailAddressesKey as CNKeyDescriptor,
                    CNContactPhoneNumbersKey as CNKeyDescriptor,
                ]
                var added = 0
                let req = CNContactFetchRequest(keysToFetch: keys)
                try? store.enumerateContacts(with: req) { cn, _ in
                    let full = [cn.givenName, cn.familyName].filter { !$0.isEmpty }.joined(separator: " ")
                    let email = (cn.emailAddresses.first?.value as String?) ?? ""
                    guard !full.isEmpty || !email.isEmpty else { return }
                    var c = OFF42Contact(
                        id: "mac-\(cn.identifier)",
                        name: full.isEmpty ? email : full,
                        email: email,
                        phone: "",
                        company: cn.organizationName,
                        com42Slug: "",
                        favorite: false,
                        source: "macos",
                        systemID: cn.identifier
                    )
                    c.allEmails = cn.emailAddresses.map { $0.value as String }
                    c.allPhones = cn.phoneNumbers.map { $0.value.stringValue }
                    let r = self.merge([c])
                    added += r.added + r.updated
                }
                self.syncStatus = String(format: L("Imported from macOS: %d"), added)
            }
        }
    }

}
