import Foundation

// MARK: - vCard 3.0 (RFC 2426) and 4.0 (RFC 6350)

package enum VCardVersion: String, CaseIterable {
    case v3 = "3.0"
    case v4 = "4.0"
}

/// Reads and writes `.vcf` files with one or many cards. Reading also accepts vCard 2.1 (quoted-printable values),
/// folded lines, grouped properties (`item1.EMAIL`) and `tel:` URIs; nothing here touches the network.
package enum OFF42VCard {
    package static func parse(_ input: String) -> [OFF42Contact] {
        var out: [OFF42Contact] = []
        var cur: OFF42Contact?
        var family = "", given = "", middle = ""
        for line in unfold(input) {
            guard let prop = ContentLine(line) else { continue }
            switch prop.name {
            case "BEGIN" where prop.value.uppercased() == "VCARD":
                cur = OFF42Contact(id: UUID().uuidString, name: "", email: "", phone: "", company: "", com42Slug: "",
                                   favorite: false, source: "local")
                family = ""; given = ""; middle = ""
            case "END" where prop.value.uppercased() == "VCARD":
                if var c = cur {
                    if c.name.isEmpty { c.name = [given, middle, family].filter { !$0.isEmpty }.joined(separator: " ") }
                    if c.name.isEmpty { c.name = c.company.isEmpty ? c.email : c.company }
                    if !c.name.isEmpty || !c.email.isEmpty || !c.phone.isEmpty { out.append(c) }
                }
                cur = nil
            default:
                guard var c = cur else { continue }
                let value = prop.decodedValue
                switch prop.name {
                case "FN": c.name = unescape(value)
                case "N":
                    let parts = splitStructured(value)
                    family = parts.count > 0 ? parts[0] : ""
                    given = parts.count > 1 ? parts[1] : ""
                    middle = parts.count > 2 ? parts[2] : ""
                case "ORG": c.company = splitStructured(value).first ?? ""
                case "EMAIL":
                    let v = unescape(value).replacingOccurrences(of: "mailto:", with: "", options: [.caseInsensitive, .anchored])
                    c.allEmails = prop.isPreferred ? [v] + c.allEmails : c.allEmails + [v]
                case "TEL":
                    let v = unescape(value).replacingOccurrences(of: "tel:", with: "", options: [.caseInsensitive, .anchored])
                    c.allPhones = prop.isPreferred ? [v] + c.allPhones : c.allPhones + [v]
                case "NOTE": c.note = unescape(value)
                case "UID":
                    let v = unescape(value).trimmingCharacters(in: .whitespaces)
                    if !v.isEmpty { c.id = v }
                case "X-OFF42-COM42": c.com42Slug = unescape(value)
                default: break
                }
                cur = c
            }
        }
        return out
    }

    package static func serialize(_ contacts: [OFF42Contact], version: VCardVersion) -> String {
        var out = ""
        for c in contacts {
            var lines = ["BEGIN:VCARD", "VERSION:\(version.rawValue)"]
            if version == .v4 { lines.append("KIND:individual") }
            let (given, family) = splitName(c.name)
            lines.append("N:\(escape(family));\(escape(given));;;")
            lines.append("FN:\(escape(c.name.isEmpty ? (c.email.isEmpty ? c.phone : c.email) : c.name))")
            if !c.company.isEmpty { lines.append("ORG:\(escape(c.company))") }
            for (i, e) in c.allEmails.enumerated() {
                switch version {
                case .v3: lines.append(i == 0 ? "EMAIL;TYPE=INTERNET,PREF:\(escape(e))" : "EMAIL;TYPE=INTERNET:\(escape(e))")
                case .v4: lines.append(i == 0 ? "EMAIL;PREF=1:\(escape(e))" : "EMAIL:\(escape(e))")
                }
            }
            for (i, p) in c.allPhones.enumerated() {
                switch version {
                case .v3: lines.append(i == 0 ? "TEL;TYPE=CELL,PREF:\(escape(p))" : "TEL;TYPE=VOICE:\(escape(p))")
                case .v4: lines.append(i == 0 ? "TEL;VALUE=text;TYPE=cell;PREF=1:\(escape(p))" : "TEL;VALUE=text;TYPE=voice:\(escape(p))")
                }
            }
            if let n = c.note, !n.isEmpty { lines.append("NOTE:\(escape(n))") }
            if !c.com42Slug.isEmpty { lines.append("X-OFF42-COM42:\(escape(c.com42Slug))") }
            lines.append("UID:\(escape(c.id))")
            lines.append("END:VCARD")
            out += lines.map(fold).joined(separator: "\r\n") + "\r\n"
        }
        return out
    }

    // MARK: Lines

    /// Joins folded lines (CRLF or LF followed by a space or tab) and vCard 2.1 quoted-printable soft breaks.
    static func unfold(_ input: String) -> [String] {
        let text = input.hasPrefix("\u{FEFF}") ? String(input.dropFirst()) : input
        let raw = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
            .components(separatedBy: "\n")
        var lines: [String] = []
        for l in raw {
            if let first = l.first, first == " " || first == "\t", !lines.isEmpty {
                lines[lines.count - 1] += l.dropFirst()
            } else if let last = lines.last, last.uppercased().contains("QUOTED-PRINTABLE"), last.hasSuffix("=") {
                lines[lines.count - 1] = String(last.dropLast()) + l
            } else {
                lines.append(l)
            }
        }
        return lines.filter { !$0.isEmpty }
    }

    /// Folds at 75 octets without splitting a UTF-8 sequence (RFC 6350 §3.2).
    static func fold(_ line: String) -> String {
        guard line.utf8.count > 75 else { return line }
        var out = ""
        var count = 0
        var limit = 75
        for scalar in line.unicodeScalars {
            let n = String(scalar).utf8.count
            if count + n > limit {
                out += "\r\n "
                count = 0
                limit = 74
            }
            out.unicodeScalars.append(scalar)
            count += n
        }
        return out
    }

    static func escape(_ s: String) -> String {
        s.replacingOccurrences(of: "\\", with: "\\\\")
            .replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\n", with: "\\n")
            .replacingOccurrences(of: ",", with: "\\,")
            .replacingOccurrences(of: ";", with: "\\;")
    }

    static func unescape(_ s: String) -> String {
        var out = ""
        var it = s.makeIterator()
        while let ch = it.next() {
            guard ch == "\\" else { out.append(ch); continue }
            guard let n = it.next() else { out.append(ch); break }
            switch n {
            case "n", "N": out.append("\n")
            default: out.append(n)
            }
        }
        return out
    }

    /// Splits on `;` that are not escaped, then unescapes each part.
    static func splitStructured(_ s: String) -> [String] {
        var parts: [String] = []
        var cur = ""
        var escaped = false
        for ch in s {
            if escaped { cur.append("\\"); cur.append(ch); escaped = false; continue }
            if ch == "\\" { escaped = true; continue }
            if ch == ";" { parts.append(unescape(cur)); cur = ""; continue }
            cur.append(ch)
        }
        if escaped { cur.append("\\") }
        parts.append(unescape(cur))
        return parts.map { $0.trimmingCharacters(in: .whitespaces) }
    }

    /// "Irina Sokolova" → ("Irina", "Sokolova"); one word is a given name.
    package static func splitName(_ name: String) -> (given: String, family: String) {
        let words = name.split(separator: " ").map(String.init)
        guard words.count > 1 else { return (name.trimmingCharacters(in: .whitespaces), "") }
        return (words.dropLast().joined(separator: " "), words.last ?? "")
    }

    struct ContentLine {
        var name: String
        var params: [String: String] = [:]
        var value: String

        init?(_ line: String) {
            var inQuotes = false
            var colon: String.Index?
            for i in line.indices {
                let ch = line[i]
                if ch == "\"" { inQuotes.toggle() }
                if ch == ":" && !inQuotes { colon = i; break }
            }
            guard let colon else { return nil }
            let head = String(line[..<colon])
            value = String(line[line.index(after: colon)...])
            let parts = head.split(separator: ";", omittingEmptySubsequences: true).map(String.init)
            guard var n = parts.first?.uppercased() else { return nil }
            if let dot = n.lastIndex(of: ".") { n = String(n[n.index(after: dot)...]) } // item1.EMAIL
            name = n
            for p in parts.dropFirst() {
                if let eq = p.firstIndex(of: "=") {
                    let k = p[..<eq].uppercased()
                    let v = p[p.index(after: eq)...].trimmingCharacters(in: CharacterSet(charactersIn: "\""))
                    params[k] = params[k].map { $0 + "," + v } ?? v
                } else {
                    // vCard 2.1 bare types: TEL;CELL;PREF or ENCODING shorthand
                    let up = p.uppercased()
                    if up == "QUOTED-PRINTABLE" || up == "BASE64" { params["ENCODING"] = up }
                    else { params["TYPE"] = params["TYPE"].map { $0 + "," + up } ?? up }
                }
            }
        }

        var isPreferred: Bool {
            if params["PREF"] != nil { return true }
            return (params["TYPE"] ?? "").uppercased().split(separator: ",").contains("PREF")
        }

        var decodedValue: String {
            guard (params["ENCODING"] ?? "").uppercased() == "QUOTED-PRINTABLE" else { return value }
            var bytes: [UInt8] = []
            let u = Array(value.utf8)
            var i = 0
            while i < u.count {
                if u[i] == UInt8(ascii: "="), i + 2 < u.count,
                   let b = UInt8(String(bytes: u[(i + 1)...(i + 2)], encoding: .ascii) ?? "", radix: 16) {
                    bytes.append(b); i += 3
                } else { bytes.append(u[i]); i += 1 }
            }
            let charset = (params["CHARSET"] ?? "UTF-8").uppercased()
            let enc: String.Encoding = charset.contains("1251") ? .windowsCP1251 : charset.contains("8859-1") ? .isoLatin1 : .utf8
            return String(bytes: bytes, encoding: enc) ?? String(decoding: bytes, as: UTF8.self)
        }
    }
}

// MARK: - CSV (Google Contacts and Outlook)

package enum ContactCSVFlavor: String, CaseIterable {
    case google
    case outlook
}

package enum OFF42ContactCSV {
    /// RFC 4180 rows: quoted fields may hold commas, quotes and line breaks. A leading BOM is dropped;
    /// `;` is used as the separator when the header has more of them than commas (Outlook in some locales).
    package static func rows(_ input: String) -> [[String]] {
        var text = input
        if text.hasPrefix("\u{FEFF}") { text.removeFirst() }
        let firstLine = text.prefix { !$0.isNewline }
        let sep: Character = firstLine.filter { $0 == ";" }.count > firstLine.filter { $0 == "," }.count ? ";" : ","
        var rows: [[String]] = []
        var row: [String] = []
        var field = ""
        var quoted = false
        var chars = Array(text)
        chars.append("\n")
        var i = 0
        while i < chars.count {
            let ch = chars[i]
            if quoted {
                if ch == "\"" {
                    if i + 1 < chars.count, chars[i + 1] == "\"" { field.append("\""); i += 1 } else { quoted = false }
                } else { field.append(ch) }
            } else if ch == "\"" && field.isEmpty {
                quoted = true
            } else if ch == sep {
                row.append(field); field = ""
            } else if ch.isNewline {
                if ch == "\r", i + 1 < chars.count, chars[i + 1] == "\n" { i += 1 }
                row.append(field); field = ""
                if !(row.count == 1 && row[0].isEmpty) { rows.append(row) }
                row = []
            } else {
                field.append(ch)
            }
            i += 1
        }
        return rows
    }

    package static func parse(_ input: String) -> [OFF42Contact] {
        let all = rows(input)
        guard let header = all.first else { return [] }
        let h = header.map { $0.trimmingCharacters(in: .whitespaces).lowercased() }
        func col(_ names: [String]) -> Int? { names.lazy.compactMap { h.firstIndex(of: $0) }.first }
        let nameCol = col(["name", "display name", "full name"])
        let givenCol = col(["given name", "first name"])
        let middleCol = col(["additional name", "middle name"])
        let familyCol = col(["family name", "last name"])
        let companyCol = col(["organization 1 - name", "organization name", "company"])
        let noteCol = col(["notes", "note"])
        let emailCols = h.indices.filter {
            let k = h[$0]
            guard k.contains("e-mail") || k.contains("email") else { return false }
            if k.contains("type") || k.contains("display") || k.contains("label") { return false }
            return k.contains("value") || k.contains("address") || k == "e-mail" || k == "email"
        }
        let phoneCols = h.indices.filter {
            let k = h[$0]
            guard k.contains("phone") else { return false }
            return !k.contains("type") && !k.contains("label") && !k.contains("fax")
        }
        var out: [OFF42Contact] = []
        for r in all.dropFirst() {
            func v(_ i: Int?) -> String { i.flatMap { $0 < r.count ? r[$0].trimmingCharacters(in: .whitespacesAndNewlines) : nil } ?? "" }
            // Google puts several values in one cell separated by " ::: ".
            func multi(_ cols: [Int]) -> [String] {
                cols.flatMap { v($0).components(separatedBy: ":::").map { $0.trimmingCharacters(in: .whitespaces) } }
            }
            var name = v(nameCol)
            if name.isEmpty { name = [v(givenCol), v(middleCol), v(familyCol)].filter { !$0.isEmpty }.joined(separator: " ") }
            var c = OFF42Contact(id: UUID().uuidString, name: name, email: "", phone: "", company: v(companyCol),
                                 com42Slug: "", favorite: false, source: "local")
            c.allEmails = multi(emailCols)
            c.allPhones = multi(phoneCols)
            let note = v(noteCol)
            if !note.isEmpty { c.note = note }
            if c.name.isEmpty { c.name = c.company.isEmpty ? c.email : c.company }
            if !c.name.isEmpty || !c.email.isEmpty || !c.phone.isEmpty { out.append(c) }
        }
        return out
    }

    package static func serialize(_ contacts: [OFF42Contact], flavor: ContactCSVFlavor) -> String {
        var rows: [[String]] = []
        switch flavor {
        case .google:
            let ne = max(1, contacts.map { $0.allEmails.count }.max() ?? 1)
            let np = max(1, contacts.map { $0.allPhones.count }.max() ?? 1)
            var header = ["Name", "Given Name", "Family Name", "Organization 1 - Name", "Notes"]
            for i in 1...ne { header += ["E-mail \(i) - Type", "E-mail \(i) - Value"] }
            for i in 1...np { header += ["Phone \(i) - Type", "Phone \(i) - Value"] }
            rows.append(header)
            for c in contacts {
                let (given, family) = OFF42VCard.splitName(c.name)
                var r = [c.name, given, family, c.company, c.note ?? ""]
                let emails = c.allEmails, phones = c.allPhones
                for i in 0..<ne { r += i < emails.count ? [i == 0 ? "* Other" : "Other", emails[i]] : ["", ""] }
                for i in 0..<np { r += i < phones.count ? [i == 0 ? "Mobile" : "Other", phones[i]] : ["", ""] }
                rows.append(r)
            }
        case .outlook:
            rows.append(["First Name", "Middle Name", "Last Name", "Company", "E-mail Address", "E-mail 2 Address",
                         "E-mail 3 Address", "Mobile Phone", "Business Phone", "Home Phone", "Other Phone", "Notes"])
            for c in contacts {
                let (given, family) = OFF42VCard.splitName(c.name)
                let e = c.allEmails, p = c.allPhones
                func at(_ a: [String], _ i: Int) -> String { i < a.count ? a[i] : "" }
                // Outlook has three address columns and four number columns; further values are kept in Notes.
                var notes = c.note ?? ""
                let rest = Array(e.dropFirst(3)) + Array(p.dropFirst(4))
                if !rest.isEmpty { notes += (notes.isEmpty ? "" : "\n") + rest.joined(separator: "\n") }
                rows.append([given, "", family, c.company, at(e, 0), at(e, 1), at(e, 2),
                             at(p, 0), at(p, 1), at(p, 2), at(p, 3), notes])
            }
        }
        let body = rows.map { $0.map(quote).joined(separator: ",") }.joined(separator: "\r\n") + "\r\n"
        // Outlook and Excel read UTF-8 (Cyrillic, Turkish) only with a BOM.
        return flavor == .outlook ? "\u{FEFF}" + body : body
    }

    static func quote(_ s: String) -> String {
        guard s.contains(where: { $0 == "," || $0 == "\"" || $0 == "\n" || $0 == "\r" || $0 == ";" }) else { return s }
        return "\"" + s.replacingOccurrences(of: "\"", with: "\"\"") + "\""
    }
}

// MARK: - Any contacts file

package enum OFF42ContactFile {
    /// Contacts from a `.vcf` or `.csv` file (detected by content, so a misnamed file still reads).
    package static func read(_ data: Data) -> [OFF42Contact] {
        let text = String(data: data, encoding: .utf8)
            ?? String(data: data, encoding: .utf16)
            ?? String(data: data, encoding: .windowsCP1251)
            ?? ""
        let head = text.prefix(200).uppercased()
        return head.contains("BEGIN:VCARD") ? OFF42VCard.parse(text) : OFF42ContactCSV.parse(text)
    }
}
