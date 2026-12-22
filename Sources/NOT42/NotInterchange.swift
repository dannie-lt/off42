import AppKit
import CryptoKit
import Foundation
import Shared
import SharedContacts
import UniformTypeIdentifiers

// MARK: - Markdown import (Obsidian, Bear, iA Writer, plain .md/.txt)

/// A note ready to be written: Markdown text and the files its links point to.
struct ImportedNote: Equatable {
    var stem: String
    var body: String
    /// name in `attachments/` → source file or data
    var attachments: [String: AttachmentSource] = [:]
    var modified: Date?
    /// The folder (wall) it came from, relative to the imported folder ("" = the top).
    var group = ""
    var tint = NoteTint.none
    var pinned = false
}

enum AttachmentSource: Equatable {
    case file(URL)
    case data(Data)
}

enum NotMarkdownImport {
    /// Converts one Markdown file. `resolve` finds a file named in `![[name]]` (Obsidian looks it up anywhere in the vault).
    static func convert(_ raw: String, stem: String, baseDir: URL?, resolve: (String) -> URL? = { _ in nil },
                        takenNames: inout Set<String>) -> ImportedNote {
        var text = raw.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        if text.hasPrefix("\u{FEFF}") { text.removeFirst() }
        var note = ImportedNote(stem: stem, body: "")

        // YAML front matter is kept as written; its title and tags also become a heading and #tags.
        var front = "", body = text
        var fmTitle = "", fmTags: [String] = []
        if text.hasPrefix("---\n"), let end = text.range(of: "\n---\n", range: text.index(text.startIndex, offsetBy: 3)..<text.endIndex)
            ?? (text.hasSuffix("\n---") ? text.range(of: "\n---", options: .backwards) : nil) {
            front = String(text[..<end.upperBound])
            body = String(text[end.upperBound...])
            var inTags = false
            for line in front.split(separator: "\n").map(String.init) {
                let t = line.trimmingCharacters(in: .whitespaces)
                if inTags, t.hasPrefix("- ") { fmTags.append(unquote(String(t.dropFirst(2)))); continue }
                inTags = false
                guard let colon = t.firstIndex(of: ":") else { continue }
                let key = t[..<colon].lowercased()
                let v = t[t.index(after: colon)...].trimmingCharacters(in: .whitespaces)
                if key == "title" { fmTitle = unquote(v) }
                if key == "tags" || key == "tag" {
                    if v.isEmpty { inTags = true; continue }
                    fmTags += v.trimmingCharacters(in: CharacterSet(charactersIn: "[]")).split(whereSeparator: { $0 == "," || $0 == " " })
                        .map { unquote(String($0)) }
                }
            }
        }

        func attach(_ url: URL) -> String? {
            guard FileManager.default.fileExists(atPath: url.path) else { return nil }
            var name = url.lastPathComponent
            if let existing = note.attachments.first(where: { $0.value == .file(url) })?.key { return existing }
            var n = 2
            let base = url.deletingPathExtension().lastPathComponent, ext = url.pathExtension
            while takenNames.contains(name.lowercased()) { name = "\(base) \(n)" + (ext.isEmpty ? "" : ".\(ext)"); n += 1 }
            takenNames.insert(name.lowercased())
            note.attachments[name] = .file(url)
            return name
        }
        func linkPath(_ name: String) -> String {
            "attachments/" + (name.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? name)
        }

        var out: [String] = []
        var inFence = false
        for rawLine in body.components(separatedBy: "\n") {
            var line = rawLine
            if line.trimmingCharacters(in: .whitespaces).hasPrefix("```") { inFence.toggle(); out.append(line); continue }
            if inFence { out.append(line); continue }
            // Checklists: "* [ ]", "+ [x]" → "- [ ]", "- [x]".
            line = line.replacingOccurrences(of: #"^(\s*)[*+] \[([ xX])\] "#, with: "$1- [$2] ", options: .regularExpression)
            // Bear multi-word tags: #two words# → #two-words
            line = replace(line, #"(?<![\w#])#([^\s#][^#\n]*\s[^#\n]*[^\s#])#"#) { m in
                "#" + m[1].replacingOccurrences(of: " ", with: "-")
            }
            // Obsidian embeds of files: ![[photo.png]] / ![[photo.png|300]]
            line = replace(line, #"!\[\[([^\]|#]+)(?:[|#][^\]]*)?\]\]"#) { m in
                let target = m[1].trimmingCharacters(in: .whitespaces)
                let ext = (target as NSString).pathExtension.lowercased()
                guard !ext.isEmpty, ext != "md", let u = resolve(target) ?? baseDir.map({ $0.appendingPathComponent(target) }),
                      let name = attach(u) else { return m[0] }
                return "![\(name)](\(linkPath(name)))"
            }
            // Relative Markdown links and images to local files.
            line = replace(line, #"(!?)\[([^\]]*)\]\(([^)\s]+)(\s+"[^"]*")?\)"#) { m in
                let target = m[3]
                guard !target.contains(":"), !target.hasPrefix("#"), let baseDir else { return m[0] }
                let path = target.removingPercentEncoding ?? target
                let u = URL(fileURLWithPath: path, relativeTo: baseDir).standardizedFileURL
                guard u.pathExtension.lowercased() != "md", let name = attach(u) else { return m[0] }
                return "\(m[1])[\(m[2])](\(linkPath(name)))"
            }
            out.append(line)
        }
        var result = out.joined(separator: "\n")
        if !fmTitle.isEmpty && !result.split(separator: "\n").contains(where: { $0.hasPrefix("# ") }) {
            result = "# \(fmTitle)\n\n" + result.drop(while: { $0 == "\n" })
        }
        let present = Set(NoteStore.parseNote(url: URL(fileURLWithPath: "/n.md"), text: result, modified: Date()).tags)
        let missing = fmTags.map { $0.replacingOccurrences(of: " ", with: "-").trimmingCharacters(in: CharacterSet(charactersIn: "#")) }
            .filter { !$0.isEmpty && !present.contains($0.lowercased()) }
        if !missing.isEmpty {
            if !result.hasSuffix("\n") { result += "\n" }
            result += "\n" + missing.map { "#" + $0 }.joined(separator: " ") + "\n"
        }
        note.body = front + result
        return note
    }

    private static func unquote(_ s: String) -> String {
        s.trimmingCharacters(in: .whitespaces).trimmingCharacters(in: CharacterSet(charactersIn: "\"'"))
    }

    /// Regex replace with a closure over the capture groups (group 0 = whole match).
    static func replace(_ s: String, _ pattern: String, _ f: ([String]) -> String) -> String {
        guard let re = try? NSRegularExpression(pattern: pattern) else { return s }
        let ns = s as NSString
        var out = "", last = 0
        for m in re.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
            out += ns.substring(with: NSRange(location: last, length: m.range.location - last))
            let groups = (0..<m.numberOfRanges).map { i -> String in
                let r = m.range(at: i)
                return r.location == NSNotFound ? "" : ns.substring(with: r)
            }
            out += f(groups)
            last = m.range.location + m.range.length
        }
        return out + ns.substring(from: last)
    }

    /// Every note file under a folder (hidden folders such as `.obsidian` and `.trash` are skipped).
    static func importFolder(_ root: URL) -> [ImportedNote] {
        let fm = FileManager.default
        guard let walker = fm.enumerator(at: root, includingPropertiesForKeys: [.isDirectoryKey, .contentModificationDateKey],
                                         options: [.skipsHiddenFiles]) else { return [] }
        var files: [URL] = [], all: [String: URL] = [:]
        for case let u as URL in walker {
            if (try? u.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true { continue }
            all[u.lastPathComponent.lowercased()] = all[u.lastPathComponent.lowercased()] ?? u
            if ["md", "markdown", "txt", "text"].contains(u.pathExtension.lowercased()),
               !u.pathComponents.dropLast().contains(where: { $0.lowercased() == "attachments" }) { files.append(u) }
        }
        var taken = Set<String>()
        let rootPath = root.standardizedFileURL.path
        return files.sorted { $0.path < $1.path }.compactMap { u in
            guard let text = readText(u) else { return nil }
            var n = convert(text, stem: u.deletingPathExtension().lastPathComponent, baseDir: u.deletingLastPathComponent(),
                            resolve: { all[$0.lowercased()] ?? all[($0 as NSString).lastPathComponent.lowercased()] }, takenNames: &taken)
            n.modified = try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
            let dir = u.deletingLastPathComponent().standardizedFileURL.path
            n.group = dir.count > rootPath.count ? String(dir.dropFirst(rootPath.count + 1)) : ""
            return n
        }
    }

    static func readText(_ u: URL) -> String? {
        guard let d = try? Data(contentsOf: u) else { return nil }
        return String(data: d, encoding: .utf8) ?? String(data: d, encoding: .utf16) ?? String(data: d, encoding: .windowsCP1251)
    }
}

// MARK: - Evernote .enex

enum NotENEXImport {
    static func parse(_ data: Data) -> [ImportedNote] {
        let p = ENEXParser()
        let x = XMLParser(data: data)
        x.delegate = p
        x.shouldResolveExternalEntities = false
        x.parse()
        var taken = Set<String>()
        return p.notes.map { n in
            var byHash: [String: String] = [:]
            var note = ImportedNote(stem: n.title.isEmpty ? "Evernote" : n.title, body: "", modified: n.updated ?? n.created)
            for r in n.resources {
                guard let d = Data(base64Encoded: r.base64, options: .ignoreUnknownCharacters) else { continue }
                let hash = md5(d)
                let ext = UTType(mimeType: r.mime)?.preferredFilenameExtension ?? "bin"
                var name = r.fileName.isEmpty ? "\(hash.prefix(8)).\(ext)" : r.fileName
                let base = (name as NSString).deletingPathExtension, e = (name as NSString).pathExtension
                var i = 2
                while taken.contains(name.lowercased()) { name = "\(base) \(i)" + (e.isEmpty ? "" : ".\(e)"); i += 1 }
                taken.insert(name.lowercased())
                note.attachments[name] = .data(d)
                byHash[hash] = name
            }
            var md = ENMLToMarkdown.convert(n.content, media: { hash, mime in
                guard let name = byHash[hash.lowercased()] else { return "" }
                let path = "attachments/" + (name.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? name)
                return mime.hasPrefix("image/") ? "![\(name)](\(path))" : "[\(name)](\(path))"
            })
            md = md.trimmingCharacters(in: .whitespacesAndNewlines)
            var body = "# \(n.title.isEmpty ? "Evernote" : n.title)\n\n" + md + "\n"
            if !n.tags.isEmpty { body += "\n" + n.tags.map { "#" + $0.replacingOccurrences(of: " ", with: "-") }.joined(separator: " ") + "\n" }
            note.body = body
            return note
        }
    }

    /// Evernote names a resource in `<en-media hash>` by the MD5 of its bytes.
    static func md5(_ d: Data) -> String { Insecure.MD5.hash(data: d).map { String(format: "%02x", $0) }.joined() }

    struct RawNote {
        var title = "", content = "", tags: [String] = []
        var created: Date?, updated: Date?
        var resources: [(base64: String, mime: String, fileName: String)] = []
    }

    final class ENEXParser: NSObject, XMLParserDelegate {
        var notes: [RawNote] = []
        private var cur: RawNote?
        private var text = ""
        private var res: (base64: String, mime: String, fileName: String)?
        private static let date: DateFormatter = {
            let f = DateFormatter()
            f.locale = Locale(identifier: "en_US_POSIX"); f.timeZone = TimeZone(identifier: "UTC"); f.dateFormat = "yyyyMMdd'T'HHmmss'Z'"
            return f
        }()

        func parser(_ parser: XMLParser, didStartElement name: String, namespaceURI: String?, qualifiedName: String?,
                    attributes: [String: String] = [:]) {
            text = ""
            if name == "note" { cur = RawNote() }
            if name == "resource" { res = ("", "", "") }
        }
        func parser(_ parser: XMLParser, foundCharacters string: String) { text += string }
        func parser(_ parser: XMLParser, foundCDATA data: Data) { text += String(decoding: data, as: UTF8.self) }
        func parser(_ parser: XMLParser, didEndElement name: String, namespaceURI: String?, qualifiedName: String?) {
            let t = text.trimmingCharacters(in: .whitespacesAndNewlines)
            switch name {
            case "title" where res == nil: cur?.title = t
            case "content": cur?.content = text
            case "tag": cur?.tags.append(t)
            case "created": cur?.created = Self.date.date(from: t)
            case "updated": cur?.updated = Self.date.date(from: t)
            case "data": res?.base64 = text
            case "mime": res?.mime = t
            case "file-name": res?.fileName = t
            case "resource": if let r = res { cur?.resources.append(r) }; res = nil
            case "note": if let c = cur { notes.append(c) }; cur = nil
            default: break
            }
            text = ""
        }
    }
}

/// ENML (Evernote's XHTML) → Markdown: paragraphs, headings, bold/italic, links, lists, checkboxes, code, tables, media.
enum ENMLToMarkdown {
    static func convert(_ enml: String, media: @escaping (String, String) -> String) -> String {
        var s = enml
        if let r = s.range(of: "<en-note") { s = String(s[r.lowerBound...]) }
        // HTML named entities are not XML: turn the common ones into characters.
        for (k, v) in ["&nbsp;": "\u{00A0}", "&mdash;": "—", "&ndash;": "–", "&laquo;": "«", "&raquo;": "»", "&hellip;": "…",
                       "&copy;": "©", "&rsquo;": "’", "&lsquo;": "‘", "&rdquo;": "”", "&ldquo;": "“", "&euro;": "€"] {
            s = s.replacingOccurrences(of: k, with: v)
        }
        let p = Converter(media: media)
        let x = XMLParser(data: Data(s.utf8))
        x.delegate = p
        if !x.parse() && p.out.isEmpty {
            // Not well-formed: keep the text without the tags.
            return s.replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
        }
        return p.out.replacingOccurrences(of: #"\n{3,}"#, with: "\n\n", options: .regularExpression)
            .replacingOccurrences(of: "\u{00A0}", with: " ")
    }

    final class Converter: NSObject, XMLParserDelegate {
        var out = ""
        let media: (String, String) -> String
        private var lists: [(ordered: Bool, n: Int)] = []
        private var links: [String] = []
        private var inPre = false
        init(media: @escaping (String, String) -> String) { self.media = media }

        private func newline() { if !out.isEmpty && !out.hasSuffix("\n") { out += "\n" } }
        private func blank() { newline(); if !out.isEmpty && !out.hasSuffix("\n\n") { out += "\n" } }

        func parser(_ parser: XMLParser, didStartElement name: String, namespaceURI: String?, qualifiedName: String?,
                    attributes a: [String: String] = [:]) {
            switch name.lowercased() {
            case "div", "p": newline()
            case "br": out += "\n"
            case "h1", "h2", "h3", "h4", "h5", "h6": blank(); out += String(repeating: "#", count: Int(name.dropFirst()) ?? 1) + " "
            case "b", "strong": out += "**"
            case "i", "em": out += "*"
            case "s", "strike", "del": out += "~~"
            case "u": break
            case "code" where !inPre: out += "`"
            case "pre": blank(); out += "```\n"; inPre = true
            case "hr": blank(); out += "---\n"
            case "ul", "ol": newline(); lists.append((name.lowercased() == "ol", 0))
            case "li":
                newline()
                let depth = max(0, lists.count - 1)
                if var l = lists.last {
                    l.n += 1; lists[lists.count - 1] = l
                    out += String(repeating: "  ", count: depth) + (l.ordered ? "\(l.n). " : "- ")
                } else { out += "- " }
            case "en-todo":
                if out.hasSuffix("- ") { out.removeLast(2) } else { newline() }
                out += (a["checked"] ?? "false") == "true" ? "- [x] " : "- [ ] "
            case "a": out += "["; links.append(a["href"] ?? "")
            case "en-media": out += media(a["hash"] ?? "", a["type"] ?? "")
            case "img": out += a["src"].map { "![](\($0))" } ?? ""
            case "tr": newline(); out += "| "
            case "en-crypt": out += "[encrypted]"
            default: break
            }
        }

        func parser(_ parser: XMLParser, foundCharacters string: String) {
            if inPre { out += string; return }
            // Indentation between tags is not text.
            if string.contains("\n") && string.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { return }
            out += string.replacingOccurrences(of: "\n", with: " ")
        }

        func parser(_ parser: XMLParser, didEndElement name: String, namespaceURI: String?, qualifiedName: String?) {
            switch name.lowercased() {
            case "div", "p": newline()
            case "h1", "h2", "h3", "h4", "h5", "h6": out += "\n\n"
            case "b", "strong": out += "**"
            case "i", "em": out += "*"
            case "s", "strike", "del": out += "~~"
            case "code" where !inPre: out += "`"
            case "pre": newline(); out += "```\n"; inPre = false
            case "ul", "ol": if !lists.isEmpty { lists.removeLast() }; newline()
            case "a": out += "](\(links.popLast() ?? ""))"
            case "td", "th": out += " | "
            default: break
            }
        }
    }
}

// MARK: - Export (Markdown, plain text, PDF, zip of Markdown + attachments)

enum NotExport {
    /// Files a note links to in `attachments/` plus a file card's own file.
    static func referencedAttachments(_ note: NoteItem, store: NoteStore) -> [(name: String, url: URL)] {
        var out: [(String, URL)] = []
        if let re = try? NSRegularExpression(pattern: #"\]\(attachments/([^)\s]+)\)"#) {
            let ns = note.body as NSString
            for m in re.matches(in: note.body, range: NSRange(location: 0, length: ns.length)) {
                let raw = ns.substring(with: m.range(at: 1))
                let name = raw.removingPercentEncoding ?? raw
                let u = store.attachmentsURL.appendingPathComponent(name)
                if FileManager.default.fileExists(atPath: u.path), !out.contains(where: { $0.0 == name }) { out.append((name, u)) }
            }
        }
        if let att = note.attachment, FileManager.default.fileExists(atPath: att.storedPath),
           !out.contains(where: { $0.0 == att.originalName }) {
            out.append((att.originalName, URL(fileURLWithPath: att.storedPath)))
        }
        return out
    }

    /// The note's Markdown; a file card also links its file so the file travels with it.
    static func markdown(_ note: NoteItem) -> String {
        guard let att = note.attachment, !note.body.contains("attachments/") else { return note.body }
        let path = "attachments/" + (att.originalName.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? att.originalName)
        let link = att.isImage ? "![\(att.originalName)](\(path))" : "[\(att.originalName)](\(path))"
        return note.body + (note.body.hasSuffix("\n") ? "" : "\n") + "\n" + link + "\n"
    }

    /// Markdown without its marks, for .txt and PDF.
    static func plainText(_ md: String) -> String {
        var lines: [String] = []
        for var l in md.components(separatedBy: "\n") {
            l = l.replacingOccurrences(of: #"^#{1,6}\s+"#, with: "", options: .regularExpression)
            l = l.replacingOccurrences(of: #"^(\s*)- \[[xX]\] "#, with: "$1☑ ", options: .regularExpression)
            l = l.replacingOccurrences(of: #"^(\s*)- \[ \] "#, with: "$1☐ ", options: .regularExpression)
            l = l.replacingOccurrences(of: #"!\[([^\]]*)\]\([^)]*\)"#, with: "[$1]", options: .regularExpression)
            l = l.replacingOccurrences(of: #"\[([^\]]+)\]\((https?://[^)]+)\)"#, with: "$1 ($2)", options: .regularExpression)
            l = l.replacingOccurrences(of: #"\[([^\]]+)\]\([^)]*\)"#, with: "$1", options: .regularExpression)
            l = l.replacingOccurrences(of: #"(\*\*|__|~~|`)"#, with: "", options: .regularExpression)
            lines.append(l)
        }
        return lines.joined(separator: "\n")
    }

    /// Writes notes as `.md` files with an `attachments/` folder into `dir` (one sub-folder per wall when `byWall`).
    @discardableResult
    static func writeFolder(_ notes: [NoteItem], to dir: URL, store: NoteStore, byWall: Bool) throws -> Int {
        let fm = FileManager.default
        try fm.createDirectory(at: dir, withIntermediateDirectories: true)
        var used = Set<String>()
        var count = 0
        for n in notes {
            var folder = dir
            if byWall {
                let wid = store.wallId(ofFile: n.fileName)
                let title = store.walls.first { $0.id == wid }?.title ?? "NOT42"
                folder = dir.appendingPathComponent(OFF42PDF.sanitizedFileName(title), isDirectory: true)
            }
            try fm.createDirectory(at: folder, withIntermediateDirectories: true)
            var stem = n.url.deletingPathExtension().lastPathComponent
            var k = 2
            while used.contains((folder.path + "/" + stem).lowercased()) { stem = "\(n.url.deletingPathExtension().lastPathComponent) \(k)"; k += 1 }
            used.insert((folder.path + "/" + stem).lowercased())
            try markdown(n).write(to: folder.appendingPathComponent(stem + ".md"), atomically: true, encoding: .utf8)
            let attDir = folder.appendingPathComponent("attachments", isDirectory: true)
            for a in referencedAttachments(n, store: store) {
                try fm.createDirectory(at: attDir, withIntermediateDirectories: true)
                let dest = attDir.appendingPathComponent(a.name)
                if !fm.fileExists(atPath: dest.path) { try fm.copyItem(at: a.url, to: dest) }
            }
            count += 1
        }
        return count
    }

    static func zip(_ folder: URL, to zipURL: URL) throws {
        try? FileManager.default.removeItem(at: zipURL)
        try run("/usr/bin/ditto", ["-c", "-k", "--sequesterRsrc", "--keepParent", folder.path, zipURL.path])
    }

    static func unzip(_ zipURL: URL, to dir: URL) throws {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        try run("/usr/bin/ditto", ["-x", "-k", zipURL.path, dir.path])
    }

    private static func run(_ tool: String, _ args: [String]) throws {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: tool)
        p.arguments = args
        try p.run()
        p.waitUntilExit()
        if p.terminationStatus != 0 { throw CocoaError(.fileWriteUnknown) }
    }
}

// MARK: - Google Keep (Google Takeout)

enum NotKeepImport {
    private struct Raw: Decodable {
        struct Item: Decodable { var text: String?; var isChecked: Bool? }
        struct Label: Decodable { var name: String? }
        struct Link: Decodable { var url: String?; var title: String? }
        struct File: Decodable { var filePath: String?; var mimetype: String? }
        var title: String?, textContent: String?, color: String?
        var listContent: [Item]?, labels: [Label]?, annotations: [Link]?, attachments: [File]?
        var isPinned: Bool?, isArchived: Bool?, isTrashed: Bool?
        var userEditedTimestampUsec: Double?, createdTimestampUsec: Double?
    }

    /// Every Keep note under a folder; empty when it is not a Takeout export. Other products in it are left alone.
    /// Notes from Keep's trash are not brought back; archived ones get a wall of their own.
    static func importFolder(_ root: URL, archive: String = L("Archive")) -> [ImportedNote] {
        guard let walker = FileManager.default.enumerator(at: root, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles]) else { return [] }
        var taken = Set<String>(), notes: [ImportedNote] = []
        for u in walker.compactMap({ $0 as? URL }).filter({ $0.pathExtension.lowercased() == "json" }).sorted(by: { $0.path < $1.path }) {
            guard let d = try? Data(contentsOf: u), let raw = try? JSONDecoder().decode(Raw.self, from: d),
                  raw.userEditedTimestampUsec != nil, raw.textContent != nil || raw.listContent != nil || raw.title != nil,
                  raw.isTrashed != true else { continue }
            notes.append(convert(raw, file: u, archive: archive, takenNames: &taken))
        }
        return notes
    }

    private static func convert(_ raw: Raw, file: URL, archive: String, takenNames: inout Set<String>) -> ImportedNote {
        let title = (raw.title ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
        var parts: [String] = title.isEmpty ? [] : ["# " + title]
        let text = (raw.textContent ?? "").replacingOccurrences(of: "\r\n", with: "\n").trimmingCharacters(in: .newlines)
        if !text.isEmpty { parts.append(text) }
        let list = (raw.listContent ?? []).map { "- [\($0.isChecked == true ? "x" : " ")] " + ($0.text ?? "").replacingOccurrences(of: "\n", with: " ") }
        if !list.isEmpty { parts.append(list.joined(separator: "\n")) }
        let links = (raw.annotations ?? []).compactMap { a -> String? in
            guard let url = a.url, !url.isEmpty, !text.contains(url) else { return nil }
            return a.title.map { $0.isEmpty ? url : "[\($0)](\(url))" } ?? url
        }
        if !links.isEmpty { parts.append(links.joined(separator: "\n")) }

        var note = ImportedNote(stem: title.isEmpty ? firstWords(text.isEmpty ? raw.listContent?.first?.text ?? "" : text) : title, body: "")
        for f in raw.attachments ?? [] {
            guard let path = f.filePath, let source = find(path, beside: file) else { continue }
            let name = freeName(source.lastPathComponent, taken: &takenNames)
            note.attachments[name] = .file(source)
            parts.append(markdownLink(name, image: (f.mimetype ?? "").hasPrefix("image/")))
        }
        let tags = (raw.labels ?? []).compactMap(\.name).filter { !$0.isEmpty }
        if !tags.isEmpty { parts.append(tags.map { "#" + $0.replacingOccurrences(of: " ", with: "-") }.joined(separator: " ")) }
        note.body = parts.joined(separator: "\n\n") + "\n"
        note.modified = (raw.userEditedTimestampUsec ?? raw.createdTimestampUsec).map { Date(timeIntervalSince1970: $0 / 1_000_000) }
        note.pinned = raw.isPinned == true
        note.tint = tint(raw.color ?? "")
        if raw.isArchived == true { note.group = archive }
        return note
    }

    /// Takeout writes `photo.jpeg` in the note and `photo.jpg` on the disk. Only files next to the note are taken.
    private static func find(_ path: String, beside file: URL) -> URL? {
        let u = file.deletingLastPathComponent().appendingPathComponent((path as NSString).lastPathComponent)
        let base = u.deletingPathExtension()
        return ([u] + ["jpg", "jpeg", "png", "gif", "3gp", "m4a", "amr"].map { base.appendingPathExtension($0) })
            .first { FileManager.default.fileExists(atPath: $0.path) }
    }

    private static func tint(_ color: String) -> NoteTint {
        switch color.uppercased() {
        case "RED", "PINK": return .rose
        case "ORANGE", "YELLOW", "BROWN": return .amber
        case "GREEN", "TEAL": return .mint
        case "BLUE", "CERULEAN": return .sky
        case "PURPLE": return .lavender
        default: return .none
        }
    }

    static func firstWords(_ s: String) -> String {
        let line = s.split(separator: "\n").first.map(String.init)?.trimmingCharacters(in: .whitespaces) ?? ""
        return line.isEmpty ? L("Note") : String(line.prefix(48))
    }

    static func freeName(_ name: String, taken: inout Set<String>) -> String {
        let base = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
        var free = name, i = 2
        while taken.contains(free.lowercased()) { free = "\(base) \(i)" + (ext.isEmpty ? "" : ".\(ext)"); i += 1 }
        taken.insert(free.lowercased())
        return free
    }

    static func markdownLink(_ name: String, image: Bool) -> String {
        "\(image ? "!" : "")[\(name)](attachments/\(name.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? name))"
    }
}

// MARK: - Apple Notes (asked through the Notes app itself)

enum NotAppleNotesImport {
    struct Raw: Decodable {
        struct File: Decodable { var name: String; var path: String }
        var name: String, folder: String, html: String
        var modified: Double?
        var files: [File]
    }
    struct Answer: Decodable { var notes: [Raw]; var locked: Int }
    enum Failure: Error { case notAllowed, failed }

    /// The names of the folder with deleted notes: Notes has no other mark for it.
    static let deletedFolders = ["Recently Deleted", "Недавно удаленные", "Недавно удалённые", "Zuletzt gelöscht", "Suppressions récentes",
                                 "Eliminado", "Eliminadas", "Eliminados recientemente", "Eliminati di recente", "Eliminate di recente", "Apagados", "Apagadas recentemente", "Ostatnio usunięte",
                                 "Son Silinenler", "Nemrég törölt", "最近削除した項目", "최근 삭제된 항목", "最近删除", "最近刪除", "ที่เพิ่งลบล่าสุด",
                                 "Đã xóa gần đây", "Mục đã xóa gần đây", "Baru Dihapus", "Baru Saja Dihapus", "Baru Dipadam", "المحذوفة مؤخرًا"]

    /// Reads only. Attachments are saved to the folder given as the first argument.
    static let script = """
    function run(argv) {
      const app = Application('Notes'), dir = argv[0], skip = JSON.parse(argv[1]), seen = {}, out = { notes: [], locked: 0 };
      const folders = app.folders();
      for (const folder of folders) {
        const title = folder.name();
        if (skip.includes(title)) continue;
        for (const note of folder.notes()) {
          const id = note.id();
          if (seen[id]) continue;
          seen[id] = true;
          if (note.passwordProtected()) { out.locked++; continue; }
          const files = [];
          try {
            note.attachments().forEach((a, i) => {
              try {
                const name = a.name() || 'file', path = dir + '/' + out.notes.length + '-' + i;
                app.save(a, { in: Path(path) });
                files.push({ name, path });
              } catch (e) {}
            });
          } catch (e) {}
          out.notes.push({ name: note.name() || '', folder: title, html: note.body() || '', modified: note.modificationDate().getTime() / 1000, files });
        }
      }
      return JSON.stringify(out);
    }
    """

    /// macOS asks once whether NOT42 may control Notes; without that nothing is read. Takes a while: not for the main thread.
    static func read(into dir: URL) throws -> Answer {
        let p = Process(), out = Pipe(), err = Pipe()
        p.executableURL = URL(fileURLWithPath: "/usr/bin/osascript")
        let skip = String(decoding: try JSONEncoder().encode(deletedFolders), as: UTF8.self)
        p.arguments = ["-l", "JavaScript", "-e", script, dir.path, skip]
        p.standardOutput = out; p.standardError = err
        try p.run()
        let data = out.fileHandleForReading.readDataToEndOfFile()
        let problem = String(decoding: err.fileHandleForReading.readDataToEndOfFile(), as: UTF8.self)
        p.waitUntilExit()
        guard p.terminationStatus == 0 else { throw problem.contains("-1743") ? Failure.notAllowed : Failure.failed }
        return try JSONDecoder().decode(Answer.self, from: data)
    }

    static func convert(_ raws: [Raw]) -> [ImportedNote] {
        var taken = Set<String>()
        return raws.map { raw in
            let title = raw.name.trimmingCharacters(in: .whitespacesAndNewlines)
            var note = ImportedNote(stem: title.isEmpty ? L("Note") : String(title.prefix(80)), body: "",
                                    modified: raw.modified.map { Date(timeIntervalSince1970: $0) }, group: raw.folder)
            // Pictures stand in the text itself as data: they become files.
            var html = "", rest = raw.html[...], pictures = Set<Data>()
            while let start = rest.range(of: "src=\"data:"), let end = rest[start.upperBound...].firstIndex(of: "\"") {
                html += rest[..<start.lowerBound]
                let value = rest[start.upperBound..<end]
                if let comma = value.firstIndex(of: ","), let d = Data(base64Encoded: String(value[value.index(after: comma)...]), options: .ignoreUnknownCharacters) {
                    let mime = String(value[..<comma].split(separator: ";").first ?? "")
                    let name = NotKeepImport.freeName("\(NotENEXImport.md5(d).prefix(8)).\(UTType(mimeType: mime)?.preferredFilenameExtension ?? "png")", taken: &taken)
                    note.attachments[name] = .data(d); pictures.insert(d)
                    html += "src=\"attachments/\(name)\""
                }
                rest = rest[rest.index(after: end)...]
            }
            html += rest
            var md = markdown(html)
            // The first line is the title: once, as the heading.
            if let first = md.split(separator: "\n").first {
                let bare = first.trimmingCharacters(in: CharacterSet(charactersIn: "#*_ \u{00A0}"))
                if bare == title, let r = md.range(of: first) { md = String(md[r.upperBound...]) }
            }
            var parts = (title.isEmpty ? [] : ["# " + title]) + [md.trimmingCharacters(in: .whitespacesAndNewlines)]
            for f in raw.files {
                let u = URL(fileURLWithPath: f.path)
                guard let d = try? Data(contentsOf: u), !pictures.contains(d) else { continue }
                let name = NotKeepImport.freeName((f.name as NSString).lastPathComponent, taken: &taken)
                note.attachments[name] = .file(u)
                parts.append(NotKeepImport.markdownLink(name, image: UTType(filenameExtension: (name as NSString).pathExtension)?.conforms(to: .image) == true))
            }
            note.body = parts.filter { !$0.isEmpty }.joined(separator: "\n\n") + "\n"
            return note
        }
    }

    /// Notes gives HTML, not XML: it is tidied up first.
    static func markdown(_ html: String) -> String {
        // A line break before the end of a line means nothing, except in an empty line. The tidying reads ASCII only.
        let lines = html.replacingOccurrences(of: #"<div>(<[bi]>)*<br ?/?>(</[bi]>)*</div>"#, with: "<div>&nbsp;</div>", options: .regularExpression)
            .replacingOccurrences(of: #"<br ?/?>\s*</div>"#, with: "</div>", options: .regularExpression)
        let page = "<html><body>" + lines.unicodeScalars.map { $0.isASCII ? String($0) : "&#\($0.value);" }.joined() + "</body></html>"
        let tidy = (try? XMLDocument(data: Data(page.utf8), options: [.documentTidyHTML]))?.rootElement()?.elements(forName: "body").first?.xmlString ?? html
        return ENMLToMarkdown.convert(tidy, media: { _, _ in "" })
            .replacingOccurrences(of: #"\*\*(\s*)\*\*"#, with: "$1", options: .regularExpression)
            .replacingOccurrences(of: #"\n([ \t]*\n)+"#, with: "\n\n", options: .regularExpression)
    }
}

// MARK: - Bringing imported notes into the store

enum NotImport {
    static let noteTypes: Set<String> = ["md", "markdown", "txt", "text", "enex", "zip"]

    /// Imports files or folders; returns the number of notes added. Folders and zips become walls named after them.
    @discardableResult
    static func importURLs(_ urls: [URL], into store: NoteStore = .shared, wall: String? = nil) -> Int {
        var total = 0
        for u in urls {
            let scoped = u.startAccessingSecurityScopedResource()
            defer { if scoped { u.stopAccessingSecurityScopedResource() } }
            let isDir = (try? u.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true
            if isDir {
                let keep = NotKeepImport.importFolder(u)
                if !keep.isEmpty { total += add(keep, wallTitle: "Google Keep", store: store); continue }
                total += add(NotMarkdownImport.importFolder(u), wallTitle: u.lastPathComponent, store: store)
                continue
            }
            switch u.pathExtension.lowercased() {
            case "enex":
                guard let d = try? Data(contentsOf: u) else { continue }
                total += add(NotENEXImport.parse(d), wallTitle: nil, store: store, wall: wall)
            case "zip":
                let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("NOT42-import-\(UUID().uuidString)")
                defer { try? FileManager.default.removeItem(at: tmp) }
                guard (try? NotExport.unzip(u, to: tmp)) != nil else { continue }
                let keep = NotKeepImport.importFolder(tmp)
                if !keep.isEmpty { total += add(keep, wallTitle: "Google Keep", store: store); continue }
                let items = (try? FileManager.default.contentsOfDirectory(at: tmp, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
                let root = items.count == 1 && (try? items[0].resourceValues(forKeys: [.isDirectoryKey]).isDirectory) == true ? items[0] : tmp
                total += add(NotMarkdownImport.importFolder(root), wallTitle: u.deletingPathExtension().lastPathComponent, store: store)
            default:
                guard let text = NotMarkdownImport.readText(u) else { continue }
                var taken = existingAttachmentNames(store)
                var n = NotMarkdownImport.convert(text, stem: u.deletingPathExtension().lastPathComponent,
                                                  baseDir: u.deletingLastPathComponent(), takenNames: &taken)
                n.modified = try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate
                total += add([n], wallTitle: nil, store: store, wall: wall)
            }
        }
        return total
    }

    private static func existingAttachmentNames(_ store: NoteStore) -> Set<String> {
        Set(((try? FileManager.default.contentsOfDirectory(atPath: store.attachmentsURL.path)) ?? []).map { $0.lowercased() })
    }

    /// Writes notes and their attachments; one wall per source folder when `wallTitle` is given.
    @discardableResult
    static func add(_ notes: [ImportedNote], wallTitle: String?, store: NoteStore, wall: String? = nil) -> Int {
        guard !notes.isEmpty else { return 0 }
        let fm = FileManager.default
        try? fm.createDirectory(at: store.attachmentsURL, withIntermediateDirectories: true)
        let taken = existingAttachmentNames(store)
        var count = 0
        let groups = Dictionary(grouping: notes, by: \.group)
        for key in groups.keys.sorted() {
            var wallId = wall
            if let wallTitle {
                let title = key.isEmpty ? wallTitle : (key as NSString).lastPathComponent
                wallId = store.walls.first { $0.title == title }?.id ?? store.createWall(title: title).id
            }
            var items: [(stem: String, body: String, modified: Date?)] = []
            for var n in groups[key] ?? [] {
                for (name, src) in n.attachments.sorted(by: { $0.key < $1.key }) {
                    var final = name
                    let existing = store.attachmentsURL.appendingPathComponent(name)
                    let same: Bool = {
                        guard fm.fileExists(atPath: existing.path) else { return false }
                        switch src {
                        case .file(let u): return fm.contentsEqual(atPath: u.path, andPath: existing.path)
                        case .data(let d): return (try? Data(contentsOf: existing)) == d
                        }
                    }()
                    if same { continue } // the very same file is already there (a re-import): share it
                    if taken.contains(name.lowercased()) || fm.fileExists(atPath: existing.path) {
                        // A different file of the same name is already there: rename this one and its links.
                        let base = (name as NSString).deletingPathExtension, ext = (name as NSString).pathExtension
                        var i = 2
                        repeat { final = "\(base) \(i)" + (ext.isEmpty ? "" : ".\(ext)"); i += 1 }
                        while fm.fileExists(atPath: store.attachmentsURL.appendingPathComponent(final).path)
                        let enc: (String) -> String = { $0.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? $0 }
                        n.body = n.body.replacingOccurrences(of: "(attachments/\(enc(name)))", with: "(attachments/\(enc(final)))")
                    }
                    let dest = store.attachmentsURL.appendingPathComponent(final)
                    switch src {
                    case .file(let u): try? fm.copyItem(at: u, to: dest)
                    case .data(let d): try? d.write(to: dest)
                    }
                }
                items.append((n.stem, n.body, n.modified))
            }
            let urls = store.addImported(items, wall: wallId)
            if urls.count == items.count { store.mark(zip(urls, groups[key] ?? []).map { ($0, $1.tint, $1.pinned) }) }
            count += urls.count
        }
        return count
    }
}

// MARK: - Notes folder sync (a folder the user picks, e.g. an Obsidian vault or iCloud Drive)

/// Two-way sync of the notes with `.md` files in a folder. Changes on one side are copied to the other; when both
/// sides changed, both versions are kept (the other one as "Name (conflict …).md"). A file deleted on one side is
/// moved to the Trash on the other only if it was unchanged there. Nothing is ever overwritten without a copy.
enum NotFolderSyncPlan {
    enum Action: Equatable {
        case toRemote(String), toLocal(String), trashLocal(String), trashRemote(String), conflict(String), same(String)
    }

    static func plan(local: [String: String], remote: [String: String], base: [String: String]) -> [Action] {
        var out: [Action] = []
        for name in Set(local.keys).union(remote.keys).sorted() {
            let l = local[name], r = remote[name], b = base[name]
            switch (l, r) {
            case let (l?, r?):
                if l == r { out.append(.same(name)) }
                else if l == b { out.append(.toLocal(name)) }
                else if r == b { out.append(.toRemote(name)) }
                else { out.append(.conflict(name)) }
            case let (l?, nil):
                if let b, b == l { out.append(.trashLocal(name)) } else { out.append(.toRemote(name)) }
            case let (nil, r?):
                if let b, b == r { out.append(.trashRemote(name)) } else { out.append(.toLocal(name)) }
            default: break
            }
        }
        return out
    }
}

final class NotFolderSync: ObservableObject {
    static let shared = NotFolderSync(settingsURL: NoteStore.dataRoot.appendingPathComponent("folder-sync.json"))

    struct Settings: Codable {
        var bookmark: Data?
        var path = ""
        var base: [String: String] = [:]
    }

    @Published private(set) var settings = Settings()
    @Published var status = ""
    private let settingsURL: URL?
    private var timer: Timer?
    /// Moves a file to the Trash (replaced in the self-test).
    var trash: (URL) -> Void = { u in try? FileManager.default.trashItem(at: u, resultingItemURL: nil) }
    var now: () -> Date = Date.init

    init(settingsURL: URL?) {
        self.settingsURL = settingsURL
        if let u = settingsURL, let d = try? Data(contentsOf: u), let s = try? JSONDecoder().decode(Settings.self, from: d) { settings = s }
    }

    var isOn: Bool { settings.bookmark != nil || !settings.path.isEmpty }
    var folderName: String { (settings.path as NSString).lastPathComponent }

    private func persist() {
        if let u = settingsURL, let d = try? JSONEncoder().encode(settings) { try? d.write(to: u, options: .atomic) }
    }

    func choose(store: NoteStore = .shared) {
        let p = NSOpenPanel()
        p.title = L("Choose a Notes Folder")
        p.message = L("NOT42 keeps its notes and this folder in step as Markdown files. Both versions are kept if a note changed in both places.")
        p.prompt = L("Sync")
        p.canChooseDirectories = true
        p.canChooseFiles = false
        p.canCreateDirectories = true
        guard p.runModal() == .OK, let u = p.url else { return }
        set(folder: u)
        sync(store: store)
        startTimer(store: store)
    }

    func set(folder u: URL) {
        settings.bookmark = (try? u.bookmarkData(options: .withSecurityScope, includingResourceValuesForKeys: nil, relativeTo: nil))
            ?? (try? u.bookmarkData())
        settings.path = u.path
        settings.base = [:]
        persist()
    }

    func stop() {
        settings = Settings()
        persist()
        timer?.invalidate(); timer = nil
        status = L("Notes folder sync is off")
    }

    func startTimer(store: NoteStore = .shared) {
        timer?.invalidate()
        guard isOn else { return }
        timer = Timer.scheduledTimer(withTimeInterval: 120, repeats: true) { [weak self] _ in self?.sync(store: store) }
    }

    private func resolveFolder() -> URL? {
        if let b = settings.bookmark {
            var stale = false
            if let u = (try? URL(resolvingBookmarkData: b, options: .withSecurityScope, relativeTo: nil, bookmarkDataIsStale: &stale))
                ?? (try? URL(resolvingBookmarkData: b, options: [], relativeTo: nil, bookmarkDataIsStale: &stale)) {
                return u
            }
        }
        return settings.path.isEmpty ? nil : URL(fileURLWithPath: settings.path)
    }

    private static func hashes(_ dir: URL) -> [String: String] {
        let files = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        var out: [String: String] = [:]
        for f in files where f.pathExtension.lowercased() == "md" {
            guard let d = try? Data(contentsOf: f) else { continue }
            out[f.lastPathComponent] = SHA256.hash(data: d).map { String(format: "%02x", $0) }.joined()
        }
        return out
    }

    /// One pass; returns the actions taken.
    @discardableResult
    func sync(store: NoteStore = .shared) -> [NotFolderSyncPlan.Action] {
        guard let remoteDir = resolveFolder() else { return [] }
        let scoped = remoteDir.startAccessingSecurityScopedResource()
        defer { if scoped { remoteDir.stopAccessingSecurityScopedResource() } }
        guard FileManager.default.fileExists(atPath: remoteDir.path) else {
            status = L("The notes folder is not available")
            return []
        }
        let fm = FileManager.default
        let localDir = store.folderURL
        let local = Self.hashes(localDir), remote = Self.hashes(remoteDir)
        let actions = NotFolderSyncPlan.plan(local: local, remote: remote, base: settings.base)
        var base: [String: String] = [:]
        func copy(_ from: URL, _ to: URL) {
            try? fm.removeItem(at: to)
            try? fm.copyItem(at: from, to: to)
        }
        let stamp = NotStamp.string(now())
        var changed = 0, conflicts = 0
        for a in actions {
            switch a {
            case .same(let n): base[n] = local[n]
            case .toRemote(let n): copy(localDir.appendingPathComponent(n), remoteDir.appendingPathComponent(n)); base[n] = local[n]; changed += 1
            case .toLocal(let n): copy(remoteDir.appendingPathComponent(n), localDir.appendingPathComponent(n)); base[n] = remote[n]; changed += 1
            case .trashLocal(let n): trash(localDir.appendingPathComponent(n)); changed += 1
            case .trashRemote(let n): trash(remoteDir.appendingPathComponent(n)); changed += 1
            case .conflict(let n):
                // The folder's version is kept beside the note on both sides; the note's version goes to the folder.
                let stem = (n as NSString).deletingPathExtension
                var copyName = "\(stem) (conflict \(stamp)).md"
                var i = 2
                while fm.fileExists(atPath: localDir.appendingPathComponent(copyName).path)
                        || fm.fileExists(atPath: remoteDir.appendingPathComponent(copyName).path) {
                    copyName = "\(stem) (conflict \(stamp) \(i)).md"; i += 1
                }
                try? fm.copyItem(at: remoteDir.appendingPathComponent(n), to: localDir.appendingPathComponent(copyName))
                try? fm.copyItem(at: remoteDir.appendingPathComponent(n), to: remoteDir.appendingPathComponent(copyName))
                copy(localDir.appendingPathComponent(n), remoteDir.appendingPathComponent(n))
                base[n] = local[n]
                base[copyName] = remote[n]
                conflicts += 1
            }
        }
        // Attachments: files missing on one side are copied; existing ones are never replaced.
        for (from, to) in [(store.attachmentsURL, remoteDir.appendingPathComponent("attachments")),
                           (remoteDir.appendingPathComponent("attachments"), store.attachmentsURL)] {
            for f in (try? fm.contentsOfDirectory(at: from, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? [] {
                let dest = to.appendingPathComponent(f.lastPathComponent)
                if !fm.fileExists(atPath: dest.path) {
                    try? fm.createDirectory(at: to, withIntermediateDirectories: true)
                    try? fm.copyItem(at: f, to: dest)
                }
            }
        }
        settings.base = base
        persist()
        if changed + conflicts > 0 { store.reload() }
        status = conflicts > 0 ? L("Synced with “%@”: %d changes, %d conflicts kept as copies", folderName, changed, conflicts)
            : L("Synced with “%@”: %d changes", folderName, changed)
        return actions
    }
}

enum NotStamp {
    static func string(_ d: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyy-MM-dd HHmm"
        return f.string(from: d)
    }
}

// MARK: - File menu actions

enum NotFiles {
    static func runImportPanel(wall: String?) {
        let p = NSOpenPanel()
        p.title = L("Import Notes")
        p.message = L("Markdown files or folders (Obsidian, Bear, iA Writer), text files, Evernote .enex or a NOT42 .zip.") + " " + L("Google Keep: the .zip from Google Takeout.")
        p.canChooseFiles = true
        p.canChooseDirectories = true
        p.allowsMultipleSelection = true
        p.allowedContentTypes = NotImport.noteTypes.compactMap { UTType(filenameExtension: $0) } + [.folder]
        guard p.runModal() == .OK else { return }
        let n = NotImport.importURLs(p.urls, wall: wall)
        NotFolderSync.shared.status = L("Imported %d notes", n)
    }

    private static var readingAppleNotes = false

    static func importAppleNotes() {
        guard !readingAppleNotes else { return }
        readingAppleNotes = true
        NotFolderSync.shared.status = L("Reading Apple Notes…")
        DispatchQueue.global(qos: .userInitiated).async {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("NOT42-notes-\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
            let answer = Result { try NotAppleNotesImport.read(into: dir) }
            let notes = (try? answer.get()).map { NotAppleNotesImport.convert($0.notes) } ?? []
            DispatchQueue.main.async {
                defer { readingAppleNotes = false; try? FileManager.default.removeItem(at: dir) }
                switch answer {
                case .success(let a):
                    let n = NotImport.add(notes, wallTitle: "Apple Notes", store: .shared)
                    NotFolderSync.shared.status = L("Imported %d notes", n) + (a.locked > 0 ? " · " + L("Locked notes skipped: %d", a.locked) : "")
                case .failure(let e):
                    let denied = (e as? NotAppleNotesImport.Failure) == .notAllowed
                    NotFolderSync.shared.status = L("Apple Notes could not be read")
                    let alert = NSAlert()
                    alert.messageText = L("Apple Notes could not be read")
                    if denied { alert.informativeText = L("Allow NOT42 to control Notes in System Settings → Privacy & Security → Automation.") }
                    alert.runModal()
                }
            }
        }
    }

    enum NoteFormat { case markdown, pdf, text }

    static func exportNote(_ note: NoteItem, as format: NoteFormat, store: NoteStore = .shared) {
        let p = NSSavePanel()
        let stem = OFF42PDF.sanitizedFileName(note.title)
        switch format {
        case .markdown: p.allowedContentTypes = [UTType(filenameExtension: "md") ?? .plainText]; p.nameFieldStringValue = stem + ".md"
        case .pdf: p.allowedContentTypes = [.pdf]; p.nameFieldStringValue = stem + ".pdf"
        case .text: p.allowedContentTypes = [.plainText]; p.nameFieldStringValue = stem + ".txt"
        }
        guard p.runModal() == .OK, let u = p.url else { return }
        let md = NotExport.markdown(note)
        switch format {
        case .markdown:
            try? md.write(to: u, atomically: true, encoding: .utf8)
            let atts = NotExport.referencedAttachments(note, store: store)
            if !atts.isEmpty {
                let dir = u.deletingLastPathComponent().appendingPathComponent("attachments", isDirectory: true)
                try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
                for a in atts where !FileManager.default.fileExists(atPath: dir.appendingPathComponent(a.name).path) {
                    try? FileManager.default.copyItem(at: a.url, to: dir.appendingPathComponent(a.name))
                }
            }
        case .text:
            try? NotExport.plainText(md).write(to: u, atomically: true, encoding: .utf8)
        case .pdf:
            var body = NotExport.plainText(md)
            if let first = body.components(separatedBy: "\n").first, first == note.title {
                body = String(body.dropFirst(first.count)).trimmingCharacters(in: .newlines)
            }
            try? OFF42PDF.data(from: OFF42PDF.document(title: note.title, body: body), title: note.title).write(to: u)
        }
    }

    /// Saves notes as a .zip of Markdown files with an attachments folder (NOT42 imports it back as walls).
    static func exportZip(_ notes: [NoteItem], name: String, byWall: Bool, store: NoteStore = .shared) {
        let p = NSSavePanel()
        p.allowedContentTypes = [.zip]
        p.nameFieldStringValue = OFF42PDF.sanitizedFileName(name) + ".zip"
        guard p.runModal() == .OK, let u = p.url else { return }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("NOT42-export-\(UUID().uuidString)")
        defer { try? FileManager.default.removeItem(at: tmp) }
        let folder = tmp.appendingPathComponent(OFF42PDF.sanitizedFileName(name), isDirectory: true)
        do {
            try NotExport.writeFolder(notes, to: folder, store: store, byWall: byWall)
            try NotExport.zip(folder, to: u)
        } catch {
            NSSound.beep()
        }
    }
}

/// The note and wall the menu commands act on (kept up to date by the window).
enum NotSelection {
    static var noteURL: URL?
    static var wallId: String?

    static var note: NoteItem? { noteURL.flatMap { u in NoteStore.shared.notes.first { $0.url == u } } }
}
