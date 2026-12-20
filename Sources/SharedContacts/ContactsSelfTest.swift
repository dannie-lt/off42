import Foundation
import PDFKit

/// Regression checks for the shared address book formats and the Mac Contacts sync, run by the `--selftest` of
/// EML42, CAL42 and COM42. Uses temporary files and an in-memory card store: the user's contacts are never read.
package enum OFF42ContactsSelfTest {
    final class FakeBackend: SystemContactsBackend {
        var cards: [SystemContactCard]
        var writes = 0
        init(_ cards: [SystemContactCard]) { self.cards = cards }
        var isAuthorized: Bool { true }
        func requestAccess(_ completion: @escaping (Bool) -> Void) { completion(true) }
        func fetchAll() throws -> [SystemContactCard] { cards }
        func update(_ card: SystemContactCard) throws {
            writes += 1
            if let i = cards.firstIndex(where: { $0.id == card.id }) { cards[i] = card }
        }
        func add(_ card: SystemContactCard) throws -> String {
            writes += 1
            var c = card
            c.id = "fake-\(cards.count + 1)"
            cards.append(c)
            return c.id
        }
    }

    package static func run(_ check: (Bool, String) -> Void) {
        // Test data, not interface text.
        var irina = OFF42Contact(id: "u-1", name: "Ирина Соколова", email: "irina@example.com", phone: "+370 612 34567",
                                 company: "UAB \"Dannie\"; Vilnius, LT", com42Slug: "irina", favorite: false, source: "local",
                                 note: "Line one\nLine two, with comma; and semicolon \\ backslash")
        irina.allEmails = ["irina@example.com", "i.sokolova@work.example", "IRINA@example.com"]
        irina.allPhones = ["+370 612 34567", "+7 (999) 123-45-67"]
        check(irina.allEmails.count == 2 && irina.allPhones.count == 2, "contacts: duplicate addresses are dropped")
        let long = OFF42Contact(id: "u-2", name: "Şükrü Çağlayan Öztürk-Ğüneş Ünal İçöz Müller-Lüdenscheidt Αλέξανδρος",
                                email: "sukru@example.com.tr", phone: "", company: "", com42Slug: "", favorite: true, source: "local")

        for version in VCardVersion.allCases {
            let text = OFF42VCard.serialize([irina, long], version: version)
            let maxOctets = text.components(separatedBy: "\r\n").map { $0.utf8.count }.max() ?? 0
            check(maxOctets <= 75, "vCard \(version.rawValue): lines are folded at 75 octets (max \(maxOctets))")
            check(String(decoding: Data(text.utf8), as: UTF8.self) == text, "vCard \(version.rawValue): folding keeps UTF-8 intact")
            let back = OFF42VCard.parse(text)
            check(back.count == 2, "vCard \(version.rawValue): two cards read back (\(back.count))")
            if back.count == 2 {
                let a = back[0]
                check(a.name == irina.name && a.company == irina.company && a.note == irina.note,
                      "vCard \(version.rawValue): name, company and note with , ; \\ and line breaks round-trip")
                check(a.allEmails == irina.allEmails && a.allPhones == irina.allPhones,
                      "vCard \(version.rawValue): several emails and phones round-trip in order")
                check(a.id == irina.id && a.com42Slug == "irina", "vCard \(version.rawValue): UID and COM42 link round-trip")
                check(back[1].name == long.name, "vCard \(version.rawValue): long non-ASCII name survives folding")
            }
        }
        // Cards written by other apps: Apple-style groups, vCard 2.1 quoted-printable, tel: URIs, N without FN.
        let foreign = """
        BEGIN:VCARD\r
        VERSION:2.1\r
        N;CHARSET=UTF-8;ENCODING=QUOTED-PRINTABLE:=D0=9F=D0=B5=D1=82=D1=80=D0=BE=D0=B2;=D0=9C=D0=B0=D0=BA=\r
        =D1=81;;;\r
        TEL;CELL;PREF:+37060000001\r
        END:VCARD\r
        BEGIN:VCARD\r
        VERSION:4.0\r
        FN:Max\r
          Mustermann\r
        item1.EMAIL;TYPE=work:max@example.de\r
        TEL;VALUE=uri;TYPE=cell:tel:+49-170-1234567\r
        END:VCARD\r

        """
        let f = OFF42VCard.parse(foreign)
        check(f.count == 2 && f[0].name == "Макс Петров" && f[0].phone == "+37060000001",
              "vCard 2.1: quoted-printable UTF-8 name and bare TEL types are read")
        check(f.count == 2 && f[1].name == "Max Mustermann" && f[1].email == "max@example.de" && f[1].phone == "+49-170-1234567",
              "vCard 4.0: folded FN, grouped EMAIL and tel: URI are read")

        // CSV: Google and Outlook exports, both directions.
        for flavor in ContactCSVFlavor.allCases {
            let csv = OFF42ContactCSV.serialize([irina, long], flavor: flavor)
            let back = OFF42ContactCSV.parse(csv)
            check(back.count == 2 && back[0].name == irina.name && back[0].company == irina.company
                  && back[0].allEmails == irina.allEmails && back[0].allPhones == irina.allPhones && back[0].note == irina.note,
                  "CSV (\(flavor.rawValue)): quoted fields, line breaks, several emails/phones round-trip")
        }
        let google = "Name,Given Name,Family Name,E-mail 1 - Type,E-mail 1 - Value,Phone 1 - Type,Phone 1 - Value,Organization 1 - Name\n"
            + "Zeynep Kaya,Zeynep,Kaya,* Home,zeynep@example.com ::: z.kaya@example.com,Mobile,+90 555 000 0000,\"Kaya, Ltd\"\n"
        let g = OFF42ContactCSV.parse(google)
        check(g.count == 1 && g[0].allEmails == ["zeynep@example.com", "z.kaya@example.com"] && g[0].company == "Kaya, Ltd",
              "CSV: Google ::: multi-values and quoted commas are read")
        let outlook = "\u{FEFF}First Name;Last Name;E-mail Address;E-mail Type;Mobile Phone;Business Fax\r\nJan;Kowalski;jan@example.pl;SMTP;+48 600 000 000;+48 22 000\r\n"
        let o = OFF42ContactCSV.parse(outlook)
        check(o.count == 1 && o[0].name == "Jan Kowalski" && o[0].allEmails == ["jan@example.pl"] && o[0].allPhones == ["+48 600 000 000"],
              "CSV: Outlook export with BOM and ; separator (type and fax columns skipped)")

        // Merge and two-way Mac Contacts sync against an in-memory card store.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("off42-contacts-selftest-\(getpid())")
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = OFF42ContactStore(fileURL: dir.appendingPathComponent("contacts.json"))
        store.merge([irina])
        let again = store.merge([OFF42Contact(id: "x", name: "", email: "I.SOKOLOVA@work.example", phone: "+49 30 1234567",
                                              company: "", com42Slug: "", favorite: false, source: "local")])
        check(again == (0, 1) && store.contacts.count == 1 && store.contacts[0].allPhones.count == 3,
              "contacts: import merges by address and adds the new number")
        let fake = FakeBackend([SystemContactCard(id: "card-1", givenName: "Max", familyName: "Petrov", organization: "",
                                                  emails: ["max@example.com"], phones: ["+370 600 00002"])])
        let sync = OFF42SystemContactsSync(store: store, backend: fake, settingsURL: dir.appendingPathComponent("sync.json"))
        check(fake.writes == 0, "contacts sync: nothing is written while off")
        sync.setEnabled(true)
        check(sync.enabled && store.contacts.contains { $0.systemID == "card-1" } && fake.writes == 0,
              "contacts sync: turning it on reads the cards and writes nothing")
        if var max = store.contacts.first(where: { $0.systemID == "card-1" }) {
            max.company = "OFF42"
            max.allEmails = ["max@example.com", "max@off42.example"]
            sync.saveUserEdit(max)
            check(fake.writes == 1 && fake.cards[0].organization == "OFF42" && fake.cards[0].emails.count == 2
                  && fake.cards[0].givenName == "Max" && fake.cards[0].familyName == "Petrov",
                  "contacts sync: an edit in OFF42 goes to the card it came from")
        }
        fake.cards[0].phones.append("+370 600 00003")
        sync.pull()
        check(store.contacts.first { $0.systemID == "card-1" }?.allPhones.count == 2, "contacts sync: Mac changes come back")
        let local = store.contacts.first { $0.systemID == nil }!
        sync.saveUserEdit(local)
        check(fake.writes == 1, "contacts sync: editing a contact that has no Mac card writes nothing")
        if let id = store.contacts.first(where: { $0.systemID == "card-1" })?.id { store.delete(id) }
        sync.pull()
        check(!store.contacts.contains { $0.systemID == "card-1" } && fake.cards.count == 1,
              "contacts sync: deleting in OFF42 keeps the Mac card and does not re-import it")
        sync.setEnabled(false)
        sync.saveUserEdit(local)
        check(fake.writes == 1, "contacts sync: no writes after turning it off")

        // PDF helper used by message, chat and note export.
        let body = Array(repeating: "Привет, мир — Merhaba dünya. ", count: 400).joined()
        let heading = "Отчёт"
        let pdf = OFF42PDF.data(from: OFF42PDF.document(title: heading, body: body), title: heading)
        let doc = PDFDocument(data: pdf)
        check((doc?.pageCount ?? 0) >= 2 && (doc?.string ?? "").contains("Merhaba dünya"),
              "PDF export: long text flows onto several pages with searchable text (\(doc?.pageCount ?? 0) pages)")
    }
}
