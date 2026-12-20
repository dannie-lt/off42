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

    package init(id: String, name: String, email: String, phone: String, company: String, com42Slug: String,
                 favorite: Bool, source: String, registeredUserId: String? = nil, username: String? = nil,
                 isOnline: Bool? = nil) {
        self.id = id; self.name = name; self.email = email; self.phone = phone; self.company = company
        self.com42Slug = com42Slug; self.favorite = favorite; self.source = source
        self.registeredUserId = registeredUserId; self.username = username; self.isOnline = isOnline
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

    private let fileURL: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("OFF42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("contacts.json")
    }()

    package init() {
        _ = sharedContactsStringsRegistered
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
        contacts.removeAll { $0.id == id }
        save()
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
                    let phone = cn.phoneNumbers.first?.value.stringValue ?? ""
                    guard !full.isEmpty || !email.isEmpty else { return }
                    let c = OFF42Contact(
                        id: "mac-\(cn.identifier)",
                        name: full.isEmpty ? email : full,
                        email: email,
                        phone: phone,
                        company: cn.organizationName,
                        com42Slug: "",
                        favorite: false,
                        source: "macos"
                    )
                    self.upsert(c)
                    added += 1
                }
                self.syncStatus = String(format: L("Imported from macOS: %d"), added)
            }
        }
    }

}
