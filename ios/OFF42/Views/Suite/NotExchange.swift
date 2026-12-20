import SwiftUI
import UIKit
import UniformTypeIdentifiers
import Compression
import CryptoKit

// NOT42's exchange with other apps: Markdown/text/Evernote import, Markdown/PDF/text/ZIP export and a two-way
// Markdown folder (iCloud Drive or any File Provider) that Obsidian, iA Writer, Bear or the Mac can share.

// MARK: - YAML front matter

enum NotFrontMatter {
    /// The `--- … ---` block at the top: its simple fields (`key: value`, `key: [a, b]`, `key:` + `- item` lines),
    /// the text after it and the block itself.
    nonisolated static func split(_ text: String) -> (fields: [String: [String]], body: String, raw: String) {
        guard text.hasPrefix("---\n") || text.hasPrefix("---\r\n") else { return ([:], text, "") }
        let lines = text.components(separatedBy: "\n")
        guard let end = lines.indices.dropFirst().first(where: {
            let t = lines[$0].trimmingCharacters(in: .whitespacesAndNewlines)
            return t == "---" || t == "..."
        }) else { return ([:], text, "") }
        var fields: [String: [String]] = [:]
        var current: String?
        for l in lines[1..<end] {
            let t = l.trimmingCharacters(in: .whitespacesAndNewlines)
            if t.hasPrefix("- "), let c = current {
                fields[c, default: []].append(unquote(String(t.dropFirst(2))))
                continue
            }
            guard let colon = t.firstIndex(of: ":") else { continue }
            let key = t[..<colon].trimmingCharacters(in: .whitespaces).lowercased()
            let value = t[t.index(after: colon)...].trimmingCharacters(in: .whitespaces)
            current = key
            if value.isEmpty {
                fields[key] = []
            } else if value.hasPrefix("[") && value.hasSuffix("]") {
                fields[key] = value.dropFirst().dropLast().split(separator: ",").map { unquote(String($0)) }.filter { !$0.isEmpty }
            } else {
                fields[key] = [unquote(value)]
            }
        }
        let raw = lines[0...end].joined(separator: "\n") + "\n"
        let body = end + 1 < lines.count ? lines[(end + 1)...].joined(separator: "\n") : ""
        return (fields, body, raw)
    }

    nonisolated static func unquote(_ s: String) -> String {
        var v = s.trimmingCharacters(in: .whitespaces)
        if v.count >= 2, let f = v.first, let l = v.last, (f == "\"" && l == "\"") || (f == "'" && l == "'") {
            v = String(v.dropFirst().dropLast())
        }
        return v
    }

    /// `tags`, `tag` and `keywords`, without "#", a space-separated value split into tags.
    nonisolated static func tags(_ fields: [String: [String]]) -> [String] {
        let values = (fields["tags"] ?? []) + (fields["tag"] ?? []) + (fields["keywords"] ?? [])
        return values.flatMap { $0.split(whereSeparator: { $0 == " " || $0 == "," }) }
            .map { String($0.drop(while: { $0 == "#" })) }
            .filter { !$0.isEmpty }
    }
}

// MARK: - Text conversions

enum NotConvert {
    /// Readable plain text: no front matter, heading marks, emphasis or link syntax; tasks as ☐/☑.
    static func plainText(_ markdown: String) -> String {
        let body = NotFrontMatter.split(markdown).body
        var out: [String] = []
        for raw in body.components(separatedBy: "\n") {
            var line = raw
            let t = line.trimmingCharacters(in: .whitespaces)
            if let r = t.range(of: "^#{1,6} ", options: .regularExpression) { line = String(t[r.upperBound...]) }
            line = line.replacingOccurrences(of: "- [ ] ", with: "☐ ").replacingOccurrences(of: "- [x] ", with: "☑ ")
                .replacingOccurrences(of: "- [X] ", with: "☑ ")
            line = replace(line, #"!\[\[([^\]|]+)(\|[^\]]*)?\]\]"#, "$1")
            line = replace(line, #"!?\[([^\]]*)\]\(([^)]+)\)"#, "$1 ($2)")
            line = replace(line, #"\[\[([^\]|]+)\|([^\]]+)\]\]"#, "$2")
            line = replace(line, #"\[\[([^\]]+)\]\]"#, "$1")
            line = replace(line, #"(\*\*|__)(.+?)\1"#, "$2")
            line = replace(line, #"(?<![\w*])\*(?!\s)(.+?)\*"#, "$1")
            line = replace(line, #"`([^`]+)`"#, "$1")
            if line.hasPrefix("> ") { line = String(line.dropFirst(2)) }
            out.append(line)
        }
        return out.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines) + "\n"
    }

    static func replace(_ s: String, _ pattern: String, _ template: String, options: NSRegularExpression.Options = []) -> String {
        guard let re = try? NSRegularExpression(pattern: pattern, options: options) else { return s }
        return re.stringByReplacingMatches(in: s, range: NSRange(s.startIndex..., in: s), withTemplate: template)
    }

    /// Evernote's ENML (XHTML) as Markdown: headings, lists, to-dos, emphasis, links and media placeholders.
    static func enmlToMarkdown(_ enml: String, media: [String: String]) -> String {
        var s = enml
        s = replace(s, #"<\?xml[^>]*\?>|<!DOCTYPE[^>]*>"#, "", options: .caseInsensitive)
        s = replace(s, #"<en-todo[^>]*checked\s*=\s*"true"[^>]*/?>(</en-todo>)?"#, "\u{1}x", options: .caseInsensitive)
        s = replace(s, #"<en-todo[^>]*/?>(</en-todo>)?"#, "\u{1}o", options: .caseInsensitive)
        // Media by hash → a reference to the attached file.
        if let re = try? NSRegularExpression(pattern: #"<en-media[^>]*hash\s*=\s*"([0-9a-fA-F]+)"[^>]*/?>(</en-media>)?"#, options: .caseInsensitive) {
            let ns = s as NSString
            var result = "", last = 0
            for m in re.matches(in: s, range: NSRange(location: 0, length: ns.length)) {
                result += ns.substring(with: NSRange(location: last, length: m.range.location - last))
                let hash = ns.substring(with: m.range(at: 1)).lowercased()
                if let name = media[hash] { result += "\n![[\(name)]]\n" }
                last = m.range.location + m.range.length
            }
            result += ns.substring(from: last)
            s = result
        }
        for level in 1...3 {
            s = replace(s, "<h\(level)[^>]*>", "\n" + String(repeating: "#", count: level) + " ", options: .caseInsensitive)
        }
        s = replace(s, #"</h[1-6]>"#, "\n", options: .caseInsensitive)
        s = replace(s, #"<li[^>]*>"#, "\n- ", options: .caseInsensitive)
        s = replace(s, #"<(b|strong)(\s[^>]*)?>"#, "**", options: .caseInsensitive)
        s = replace(s, #"</(b|strong)>"#, "**", options: .caseInsensitive)
        s = replace(s, #"<(i|em)(\s[^>]*)?>"#, "*", options: .caseInsensitive)
        s = replace(s, #"</(i|em)>"#, "*", options: .caseInsensitive)
        s = replace(s, #"<a[^>]*href\s*=\s*"([^"]*)"[^>]*>(.*?)</a>"#, "[$2]($1)", options: [.caseInsensitive, .dotMatchesLineSeparators])
        s = replace(s, #"<br\s*/?>|</(div|p|ul|ol|li|tr|blockquote)>|<hr\s*/?>"#, "\n", options: .caseInsensitive)
        s = replace(s, #"<[^>]+>"#, "")
        s = decodeEntities(s)
        // A to-do starts its own task line (also inside a list item).
        s = replace(s, "(- )?\u{1}x\\s*", "- [x] ")
        s = replace(s, "(- )?\u{1}o\\s*", "- [ ] ")
        let lines = s.components(separatedBy: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        var out: [String] = []
        for l in lines {
            if l.isEmpty, out.last?.isEmpty ?? true { continue }
            out.append(l)
        }
        return out.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
    }

    static func decodeEntities(_ s: String) -> String {
        var r = s.replacingOccurrences(of: "&nbsp;", with: " ").replacingOccurrences(of: "&lt;", with: "<")
            .replacingOccurrences(of: "&gt;", with: ">").replacingOccurrences(of: "&quot;", with: "\"")
            .replacingOccurrences(of: "&#39;", with: "'").replacingOccurrences(of: "&apos;", with: "'")
        if let re = try? NSRegularExpression(pattern: "&#(x?)([0-9a-fA-F]+);") {
            let ns = r as NSString
            var out = "", last = 0
            for m in re.matches(in: r, range: NSRange(location: 0, length: ns.length)) {
                out += ns.substring(with: NSRange(location: last, length: m.range.location - last))
                let hex = ns.substring(with: m.range(at: 1)) == "x"
                if let v = UInt32(ns.substring(with: m.range(at: 2)), radix: hex ? 16 : 10), let u = Unicode.Scalar(v) { out.unicodeScalars.append(u) }
                last = m.range.location + m.range.length
            }
            r = out + ns.substring(from: last)
        }
        return r.replacingOccurrences(of: "&amp;", with: "&")
    }

    /// A4 PDF of a note: headings, tasks, lists and quotes styled, the rest as body text.
    static func pdf(title: String, markdown: String) -> Data {
        let text = NSMutableAttributedString()
        let body = UIFont.systemFont(ofSize: 11.5)
        let para = NSMutableParagraphStyle()
        para.paragraphSpacing = 5
        para.lineSpacing = 1.5
        func add(_ s: String, _ font: UIFont, _ color: UIColor = .black) {
            text.append(NSAttributedString(string: s + "\n", attributes: [.font: font, .foregroundColor: color, .paragraphStyle: para]))
        }
        var hasHeading = false
        for raw in NotFrontMatter.split(markdown).body.components(separatedBy: "\n") {
            let t = raw.trimmingCharacters(in: .whitespaces)
            let plain = plainText(t).trimmingCharacters(in: .newlines)
            if t.hasPrefix("# ") { add(plain, .systemFont(ofSize: 22, weight: .bold)); hasHeading = true }
            else if t.hasPrefix("## ") { add(plain, .systemFont(ofSize: 16, weight: .semibold)) }
            else if t.hasPrefix("### ") { add(plain, .systemFont(ofSize: 13.5, weight: .semibold)) }
            else if t.hasPrefix("> ") { add(plain, .italicSystemFont(ofSize: 11.5), .darkGray) }
            else if t.hasPrefix("- [") { add(plain, body) }
            else if t.hasPrefix("- ") || t.hasPrefix("* ") {
                add("•  " + plainText(String(t.dropFirst(2))).trimmingCharacters(in: .newlines), body)
            } else { add(plain, body) }
        }
        if !hasHeading {
            text.insert(NSAttributedString(string: title + "\n", attributes: [.font: UIFont.systemFont(ofSize: 22, weight: .bold), .paragraphStyle: para]), at: 0)
        }
        let renderer = UIPrintPageRenderer()
        let formatter = UISimpleTextPrintFormatter(attributedText: text)
        renderer.addPrintFormatter(formatter, startingAtPageAt: 0)
        let page = CGRect(x: 0, y: 0, width: 595.2, height: 841.8)
        renderer.setValue(page, forKey: "paperRect")
        renderer.setValue(page.insetBy(dx: 56, dy: 56), forKey: "printableRect")
        let data = NSMutableData()
        UIGraphicsBeginPDFContextToData(data, page, [kCGPDFContextTitle as String: title, kCGPDFContextCreator as String: "NOT42"])
        renderer.prepare(forDrawingPages: NSRange(location: 0, length: renderer.numberOfPages))
        for i in 0..<max(1, renderer.numberOfPages) {
            UIGraphicsBeginPDFPage()
            if i < renderer.numberOfPages { renderer.drawPage(at: i, in: UIGraphicsGetPDFContextBounds()) }
        }
        UIGraphicsEndPDFContext()
        return data as Data
    }
}

// MARK: - Evernote .enex

struct NotEnexNote {
    var title = ""
    var content = ""
    var tags: [String] = []
    var resources: [(name: String, mime: String, data: Data)] = []
}

final class NotEnexParser: NSObject, XMLParserDelegate {
    private(set) var notes: [NotEnexNote] = []
    private var note: NotEnexNote?
    private var text = ""
    private var resData = Data(), resMime = "", resName = ""
    private var inResource = false

    static func parse(_ data: Data) -> [NotEnexNote] {
        let p = NotEnexParser()
        let x = XMLParser(data: data)
        x.delegate = p
        x.shouldResolveExternalEntities = false
        x.parse()
        return p.notes
    }

    func parser(_ parser: XMLParser, didStartElement name: String, namespaceURI: String?, qualifiedName: String?, attributes: [String: String] = [:]) {
        text = ""
        switch name {
        case "note": note = NotEnexNote()
        case "resource": inResource = true; resData = Data(); resMime = ""; resName = ""
        default: break
        }
    }

    func parser(_ parser: XMLParser, foundCharacters string: String) { text += string }

    func parser(_ parser: XMLParser, foundCDATA block: Data) { text += String(decoding: block, as: UTF8.self) }

    func parser(_ parser: XMLParser, didEndElement name: String, namespaceURI: String?, qualifiedName: String?) {
        switch name {
        case "title" where !inResource: note?.title = text.trimmingCharacters(in: .whitespacesAndNewlines)
        case "content": note?.content = text
        case "tag": note?.tags.append(text.trimmingCharacters(in: .whitespacesAndNewlines))
        case "data" where inResource:
            resData = Data(base64Encoded: text.filter { !$0.isWhitespace }) ?? Data()
        case "mime" where inResource: resMime = text.trimmingCharacters(in: .whitespacesAndNewlines)
        case "file-name" where inResource: resName = text.trimmingCharacters(in: .whitespacesAndNewlines)
        case "resource":
            inResource = false
            if !resData.isEmpty {
                var n = resName
                if n.isEmpty {
                    let ext = UTType(mimeType: resMime)?.preferredFilenameExtension ?? "bin"
                    n = "attachment-\((note?.resources.count ?? 0) + 1).\(ext)"
                }
                note?.resources.append((n, resMime, resData))
            }
        case "note":
            if let n = note { notes.append(n) }
            note = nil
        default: break
        }
        text = ""
    }
}

// MARK: - ZIP (stored entries out; stored or deflated entries in)

enum NotZip {
    private static let crcTable: [UInt32] = (0..<256).map { i -> UInt32 in
        var c = UInt32(i)
        for _ in 0..<8 { c = (c & 1) != 0 ? 0xEDB8_8320 ^ (c >> 1) : c >> 1 }
        return c
    }

    static func crc32(_ data: Data) -> UInt32 {
        var c: UInt32 = 0xFFFF_FFFF
        for b in data { c = crcTable[Int((c ^ UInt32(b)) & 0xFF)] ^ (c >> 8) }
        return c ^ 0xFFFF_FFFF
    }

    /// Every file under `dir` (hidden ones included), paths relative to `dir`'s parent so the archive opens as a folder.
    static func zip(directory dir: URL, to out: URL) throws {
        var entries: [(String, Data)] = []
        let base = dir.deletingLastPathComponent().standardizedFileURL.path
        if let e = FileManager.default.enumerator(at: dir, includingPropertiesForKeys: [.isDirectoryKey]) {
            for case let u as URL in e where (try? u.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) != true {
                let rel = String(u.standardizedFileURL.path.dropFirst(base.count + 1))
                entries.append((rel, try Data(contentsOf: u)))
            }
        }
        try write(entries.sorted { $0.0 < $1.0 }, to: out)
    }

    static func write(_ entries: [(String, Data)], to out: URL) throws {
        var file = Data(), central = Data()
        func u16(_ v: Int, _ d: inout Data) { var x = UInt16(truncatingIfNeeded: v).littleEndian; d.append(Data(bytes: &x, count: 2)) }
        func u32(_ v: UInt32, _ d: inout Data) { var x = v.littleEndian; d.append(Data(bytes: &x, count: 4)) }
        for (path, data) in entries {
            let name = Data(path.utf8)
            let crc = crc32(data), offset = UInt32(file.count)
            u32(0x0403_4B50, &file); u16(20, &file); u16(0x0800, &file); u16(0, &file); u16(0, &file); u16(0x21, &file)
            u32(crc, &file); u32(UInt32(data.count), &file); u32(UInt32(data.count), &file)
            u16(name.count, &file); u16(0, &file); file.append(name); file.append(data)
            u32(0x0201_4B50, &central); u16(20, &central); u16(20, &central); u16(0x0800, &central); u16(0, &central)
            u16(0, &central); u16(0x21, &central); u32(crc, &central); u32(UInt32(data.count), &central)
            u32(UInt32(data.count), &central); u16(name.count, &central); u16(0, &central); u16(0, &central)
            u16(0, &central); u16(0, &central); u32(0, &central); u32(offset, &central); central.append(name)
        }
        let cdOffset = UInt32(file.count)
        file.append(central)
        u32(0x0605_4B50, &file); u16(0, &file); u16(0, &file); u16(entries.count, &file); u16(entries.count, &file)
        u32(UInt32(central.count), &file); u32(cdOffset, &file); u16(0, &file)
        try file.write(to: out, options: .atomic)
    }

    enum Failure: Error { case notZip, unsupported }

    /// Extracts into `dir`; skips `__MACOSX`, refuses paths that leave the folder.
    static func unzip(_ zipURL: URL, to dir: URL) throws {
        let d = try Data(contentsOf: zipURL, options: .mappedIfSafe)
        func u16(_ o: Int) -> Int { o + 2 <= d.count ? Int(d[d.startIndex + o]) | Int(d[d.startIndex + o + 1]) << 8 : 0 }
        func u32(_ o: Int) -> Int { u16(o) | u16(o + 2) << 16 }
        guard d.count >= 22, let eocd = stride(from: d.count - 22, through: max(0, d.count - 65_557), by: -1).first(where: { u32($0) == 0x0605_4B50 })
        else { throw Failure.notZip }
        var p = u32(eocd + 16)
        let count = u16(eocd + 10)
        let root = dir.standardizedFileURL.path
        for _ in 0..<count {
            guard u32(p) == 0x0201_4B50 else { throw Failure.notZip }
            let method = u16(p + 10), csize = u32(p + 20), usize = u32(p + 24)
            let nlen = u16(p + 28), xlen = u16(p + 30), clen = u16(p + 32), local = u32(p + 42)
            let name = String(decoding: d[(d.startIndex + p + 46)..<(d.startIndex + p + 46 + nlen)], as: UTF8.self)
            p += 46 + nlen + xlen + clen
            if name.hasSuffix("/") || name.hasPrefix("__MACOSX") { continue }
            let target = dir.appendingPathComponent(name).standardizedFileURL
            guard target.path.hasPrefix(root + "/") else { continue }
            let start = local + 30 + u16(local + 26) + u16(local + 28)
            guard start + csize <= d.count else { throw Failure.notZip }
            let comp = d[(d.startIndex + start)..<(d.startIndex + start + csize)]
            let data: Data
            switch method {
            case 0: data = Data(comp)
            case 8:
                var outBuf = Data(count: max(usize, 1))
                let n = outBuf.withUnsafeMutableBytes { ob in
                    comp.withUnsafeBytes { ib in
                        compression_decode_buffer(ob.bindMemory(to: UInt8.self).baseAddress!, max(usize, 1),
                                                  ib.bindMemory(to: UInt8.self).baseAddress!, csize, nil, COMPRESSION_ZLIB)
                    }
                }
                guard n == usize else { throw Failure.unsupported }
                data = outBuf.prefix(n)
            default: throw Failure.unsupported
            }
            try FileManager.default.createDirectory(at: target.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: target)
        }
    }
}

// MARK: - Export

/// What a NOT42 archive carries besides the Markdown, so a wall comes back with its layout (`.not42/wall.json`).
struct NotArchiveManifest: Codable {
    struct Card: Codable {
        var wall: String
        var x: Double, y: Double
        var kind: NotKind?
        var tint: NotTint?
        var linkURL: String?
        var attachment: String?
        var pinned: Bool?
    }
    struct Frame: Codable { var wall: String; var title: String; var tint: NotTint; var x, y, width, height: Double }
    var version = 1
    var walls: [String] = []
    var cards: [String: Card] = [:]
    var links: [[String]] = []
    var frames: [Frame] = []
}

enum NotExportFormat: String, CaseIterable { case markdown = "md", pdf, text = "txt" }

extension NotStore {
    private func exportFolder() -> URL {
        let d = FileManager.default.temporaryDirectory.appendingPathComponent("NOT42 Export/\(UUID().uuidString.prefix(8))", isDirectory: true)
        try? FileManager.default.createDirectory(at: d, withIntermediateDirectories: true)
        return d
    }

    nonisolated static func safeName(_ s: String) -> String {
        let bad = CharacterSet(charactersIn: "/\\:*?\"<>|#^[]").union(.newlines).union(.controlCharacters)
        let cleaned = s.components(separatedBy: bad).joined(separator: " ").trimmingCharacters(in: .whitespaces)
        return String((cleaned.isEmpty ? "Note" : cleaned).prefix(80))
    }

    /// One note as a file named after its title.
    func exportNote(_ note: NotItem, as format: NotExportFormat) -> URL? {
        let url = exportFolder().appendingPathComponent(Self.safeName(note.title) + "." + format.rawValue)
        switch format {
        case .markdown: try? note.body.write(to: url, atomically: true, encoding: .utf8)
        case .text: try? NotConvert.plainText(note.body).write(to: url, atomically: true, encoding: .utf8)
        case .pdf: try? NotConvert.pdf(title: note.title, markdown: note.body).write(to: url)
        }
        return FileManager.default.fileExists(atPath: url.path) ? url : nil
    }

    /// A wall (or every note) as `Name.zip` → `Name/<Title>.md`, `Name/attachments/…` and `Name/.not42/wall.json`.
    /// Card file names follow titles, so [[links]] resolve in Obsidian; the manifest restores the layout in NOT42.
    func exportArchive(wall: String?, name: String) -> URL? {
        let out = exportFolder()
        let dir = out.appendingPathComponent(Self.safeName(name), isDirectory: true)
        let att = dir.appendingPathComponent("attachments", isDirectory: true)
        try? FileManager.default.createDirectory(at: att, withIntermediateDirectories: true)
        let chosen = wall.map { notes(onWall: $0) } ?? notes
        var manifest = NotArchiveManifest()
        manifest.walls = walls.filter { w in wall == nil ? chosen.contains { wallId(of: $0) == w.id } : w.id == wall }.map(\.title)
        let wallTitle = Dictionary(walls.map { ($0.id, $0.title) }, uniquingKeysWith: { a, _ in a })
        var exported: [String: String] = [:]
        var used = Set<String>()
        for n in chosen {
            var stem = Self.safeName(n.title), i = 2
            while used.contains(stem.lowercased()) { stem = "\(Self.safeName(n.title)) \(i)"; i += 1 }
            used.insert(stem.lowercased())
            let fname = stem + ".md"
            exported[n.fileName] = fname
            var text = n.body
            var attPath: String?
            if let a = n.attachment {
                var aname = a.originalName, j = 2
                while FileManager.default.fileExists(atPath: att.appendingPathComponent(aname).path) {
                    aname = "\(j)-\(a.originalName)"; j += 1
                }
                if (try? FileManager.default.copyItem(at: fileURL(for: a), to: att.appendingPathComponent(aname))) != nil {
                    attPath = "attachments/" + aname
                    let line = Self.embedLine(attPath!, isImage: a.isImage)
                    if !text.contains(line) { text = text.trimmingCharacters(in: .newlines) + "\n\n" + line + "\n" }
                }
            }
            try? text.write(to: dir.appendingPathComponent(fname), atomically: true, encoding: .utf8)
            let pt = wallPositions[n.fileName] ?? NotPoint(x: 0, y: 0)
            manifest.cards[fname] = .init(wall: wallTitle[wallId(of: n)] ?? "", x: pt.x, y: pt.y, kind: n.kind,
                                          tint: n.tint == .none ? nil : n.tint, linkURL: n.kind == .link ? n.linkURL : nil,
                                          attachment: attPath, pinned: n.isPinned ? true : nil)
        }
        manifest.links = wallLinks.compactMap { p in
            guard p.count == 2, let a = exported[p[0]], let b = exported[p[1]] else { return nil }
            return [a, b]
        }
        manifest.frames = wallGroups.filter { g in wall == nil || (g.wallId ?? defaultWallId) == wall }.map {
            .init(wall: wallTitle[$0.wallId ?? defaultWallId] ?? "", title: $0.title, tint: $0.tint, x: $0.x, y: $0.y, width: $0.width, height: $0.height)
        }
        let metaDir = dir.appendingPathComponent(".not42", isDirectory: true)
        try? FileManager.default.createDirectory(at: metaDir, withIntermediateDirectories: true)
        let enc = JSONEncoder()
        enc.outputFormatting = [.prettyPrinted, .sortedKeys]
        try? enc.encode(manifest).write(to: metaDir.appendingPathComponent("wall.json"))
        let zipURL = out.appendingPathComponent(dir.lastPathComponent + ".zip")
        do { try NotZip.zip(directory: dir, to: zipURL) } catch { return nil }
        return zipURL
    }

    nonisolated static func embedLine(_ path: String, isImage: Bool) -> String {
        let enc = path.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? path
        let name = (path as NSString).lastPathComponent
        return isImage ? "![\(name)](\(enc))" : "[\(name)](\(enc))"
    }
}

// MARK: - Import

struct NotImportReport: Equatable {
    var notes = 0
    var files = 0
    var skipped = 0
}

extension NotStore {
    static let textExtensions: Set<String> = ["md", "markdown", "mdown", "mkd", "txt", "text"]

    /// Imports Markdown/text files, folders (Obsidian vaults, iA Writer/Bear exports), Evernote `.enex` and ZIP
    /// archives (NOT42's own with their layout); any other file becomes a file card. Cards go on `wall` in a grid
    /// from `origin`.
    @discardableResult
    func importItems(_ urls: [URL], wall: String?, origin: NotPoint) -> NotImportReport {
        var ctx = NotImportContext(store: self, wall: wall ?? defaultWallId, origin: origin)
        for url in urls {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            var isDir: ObjCBool = false
            guard FileManager.default.fileExists(atPath: url.path, isDirectory: &isDir) else { ctx.report.skipped += 1; continue }
            let ext = url.pathExtension.lowercased()
            if isDir.boolValue {
                ctx.importFolder(url)
            } else if Self.textExtensions.contains(ext) {
                ctx.importText(url, root: url.deletingLastPathComponent(), index: [:])
            } else if ext == "enex" {
                ctx.importENEX(url)
            } else if ext == "zip" {
                let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("not42-unzip-\(UUID().uuidString.prefix(8))", isDirectory: true)
                if (try? NotZip.unzip(url, to: tmp)) != nil { ctx.importFolder(tmp) } else { ctx.report.skipped += 1 }
                try? FileManager.default.removeItem(at: tmp)
            } else if let a = storeAttachment(from: url) {
                ctx.addFileCard(a, title: url.deletingPathExtension().lastPathComponent)
            } else {
                ctx.report.skipped += 1
            }
        }
        commitBatch()
        return ctx.report
    }
}

@MainActor
struct NotImportContext {
    let store: NotStore
    let wall: String
    let origin: NotPoint
    var report = NotImportReport()
    private var slot = 0
    private var attached: [String: String] = [:]   // source path → file card name

    init(store: NotStore, wall: String, origin: NotPoint) {
        self.store = store
        self.wall = wall
        self.origin = origin
    }

    private mutating func nextPoint() -> NotPoint {
        defer { slot += 1 }
        return NotPoint(x: origin.x + Double(slot % 4) * 290, y: origin.y + Double(slot / 4) * 230)
    }

    @discardableResult
    mutating func addFileCard(_ a: NotAttachment, title: String) -> String {
        let size = ByteCountFormatter.string(fromByteCount: a.byteSize, countStyle: .file)
        report.files += 1
        return store.addFile(named: NotStore.safeName(title), text: "# \(a.originalName)\n\n`\(a.originalName)` (\(size))\n",
                             kind: .file, attachment: a, at: nextPoint(), wall: wall, commit: false)
    }

    mutating func importFolder(_ dir: URL) {
        // A NOT42 archive: one folder (or the root) with `.not42/wall.json`.
        let fm = FileManager.default
        let candidates = [dir] + ((try? fm.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil)) ?? [])
        if let root = candidates.first(where: { fm.fileExists(atPath: $0.appendingPathComponent(".not42/wall.json").path) }),
           let d = try? Data(contentsOf: root.appendingPathComponent(".not42/wall.json")),
           let manifest = try? JSONDecoder().decode(NotArchiveManifest.self, from: d) {
            importArchive(root, manifest)
            return
        }
        var texts: [URL] = []
        var index: [String: URL] = [:]
        if let e = fm.enumerator(at: dir, includingPropertiesForKeys: [.isDirectoryKey], options: [.skipsHiddenFiles, .skipsPackageDescendants]) {
            for case let u as URL in e where (try? u.resourceValues(forKeys: [.isDirectoryKey]).isDirectory) != true {
                if NotStore.textExtensions.contains(u.pathExtension.lowercased()) { texts.append(u) }
                else if u.pathExtension.lowercased() != "enex" { index[u.lastPathComponent.lowercased()] = u }
                else { importENEX(u) }
            }
        }
        for t in texts.sorted(by: { $0.path < $1.path }) { importText(t, root: dir, index: index) }
    }

    /// One Markdown/text file: its text stays as written (front matter, [[links]], #tags, tasks); a text file without
    /// a heading gets its name as one. Attachments it embeds or links by a relative path become linked file cards.
    mutating func importText(_ url: URL, root: URL, index: [String: URL]) {
        guard let data = try? Data(contentsOf: url) else { report.skipped += 1; return }
        var text = String(data: data, encoding: .utf8) ?? String(decoding: data, as: UTF8.self)
        text = text.replacingOccurrences(of: "\r\n", with: "\n")
        let stem = url.deletingPathExtension().lastPathComponent
        let isMarkdown = !["txt", "text"].contains(url.pathExtension.lowercased())
        if !isMarkdown {
            let hasHeading = text.split(separator: "\n").contains { $0.hasPrefix("# ") }
            if !hasHeading { text = "# \(stem)\n\n" + text }
        }
        let name = store.addFile(named: stem, text: text, at: nextPoint(), wall: wall, commit: false)
        report.notes += 1
        guard isMarkdown else { return }
        for target in Self.attachmentTargets(in: text) {
            let local = url.deletingLastPathComponent().appendingPathComponent(target).standardizedFileURL
            let found = FileManager.default.fileExists(atPath: local.path) ? local : index[(target as NSString).lastPathComponent.lowercased()]
            guard let src = found, !NotStore.textExtensions.contains(src.pathExtension.lowercased()) else { continue }
            let card: String
            if let existing = attached[src.path] {
                card = existing
            } else if let a = store.storeAttachment(from: src) {
                card = addFileCard(a, title: src.deletingPathExtension().lastPathComponent)
                attached[src.path] = card
            } else { continue }
            store.addLinkPair(name, card)
        }
    }

    /// `![](path)`, `[x](path)` to a local file and `![[file]]` / `[[file.pdf]]` (Obsidian), percent-decoded.
    static func attachmentTargets(in text: String) -> [String] {
        var out: [String] = []
        let patterns = [#"!?\[[^\]]*\]\(<?([^)>]+?)>?(?:\s+"[^"]*")?\)"#, #"!?\[\[([^\]|#]+\.[A-Za-z0-9]{1,5})(?:[|#][^\]]*)?\]\]"#]
        for p in patterns {
            guard let re = try? NSRegularExpression(pattern: p) else { continue }
            let ns = text as NSString
            for m in re.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
                let raw = ns.substring(with: m.range(at: 1)).trimmingCharacters(in: .whitespaces)
                if raw.contains("://") || raw.hasPrefix("mailto:") || raw.hasPrefix("#") { continue }
                let path = raw.removingPercentEncoding ?? raw
                if !(path as NSString).pathExtension.isEmpty, !out.contains(path) { out.append(path) }
            }
        }
        return out
    }

    mutating func importENEX(_ url: URL) {
        guard let data = try? Data(contentsOf: url) else { report.skipped += 1; return }
        let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("not42-enex-\(UUID().uuidString.prefix(8))", isDirectory: true)
        try? FileManager.default.createDirectory(at: tmp, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: tmp) }
        for n in NotEnexParser.parse(data) {
            var media: [String: String] = [:]
            var files: [URL] = []
            for (i, r) in n.resources.enumerated() {
                let hash = Insecure.MD5.hash(data: r.data).map { String(format: "%02x", $0) }.joined()
                let folder = tmp.appendingPathComponent("\(files.count)-\(i)", isDirectory: true)
                try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
                let f = folder.appendingPathComponent(NotStore.safeName(r.name))
                if (try? r.data.write(to: f)) != nil { media[hash] = f.lastPathComponent; files.append(f) }
            }
            let title = n.title.isEmpty ? tr("not_new_note") : n.title
            var text = "# \(title)\n\n" + NotConvert.enmlToMarkdown(n.content, media: media)
            let tags = n.tags.map { "#" + $0.replacingOccurrences(of: " ", with: "-") }
            if !tags.isEmpty { text += "\n\n" + tags.joined(separator: " ") }
            let name = store.addFile(named: NotStore.safeName(title), text: text + "\n", at: nextPoint(), wall: wall, commit: false)
            report.notes += 1
            for f in files {
                guard let a = store.storeAttachment(from: f) else { continue }
                store.addLinkPair(name, addFileCard(a, title: f.deletingPathExtension().lastPathComponent))
            }
        }
    }

    /// A NOT42 archive: walls by title (missing ones are made), positions moved next to what is already there,
    /// kinds, colours, links, frames and attachments restored.
    mutating func importArchive(_ root: URL, _ m: NotArchiveManifest) {
        var wallIds: [String: String] = [:]
        let single = m.walls.count <= 1
        for t in m.walls {
            if single { wallIds[t] = wall }
            else { wallIds[t] = store.walls.first(where: { $0.title == t })?.id ?? store.createWall(title: t).id }
        }
        let pts = m.cards.values.map { ($0.x, $0.y) } + m.frames.map { ($0.x, $0.y) }
        let minX = pts.map(\.0).min() ?? 0, minY = pts.map(\.1).min() ?? 0
        func place(_ x: Double, _ y: Double) -> NotPoint { NotPoint(x: origin.x + x - minX, y: origin.y + y - minY) }
        var names: [String: String] = [:]
        for (fname, c) in m.cards.sorted(by: { $0.key < $1.key }) {
            guard var text = try? String(contentsOf: root.appendingPathComponent(fname), encoding: .utf8) else { report.skipped += 1; continue }
            var attachment: NotAttachment?
            if let ap = c.attachment {
                let src = root.appendingPathComponent(ap)
                attachment = store.storeAttachment(from: src, name: src.lastPathComponent.replacingOccurrences(of: "^[0-9]+-", with: "", options: .regularExpression))
                let line = NotStore.embedLine(ap, isImage: attachment?.isImage ?? false)
                text = text.replacingOccurrences(of: "\n\n" + line + "\n", with: "\n").replacingOccurrences(of: line, with: "")
            }
            let target = wallIds[c.wall] ?? wall
            names[fname] = store.addFile(named: fname, text: text, kind: c.kind, tint: c.tint ?? .none, linkURL: c.linkURL,
                                         attachment: attachment, pinned: c.pinned ?? false, at: place(c.x, c.y), wall: target, commit: false)
            if attachment != nil { report.files += 1 } else { report.notes += 1 }
        }
        for l in m.links where l.count == 2 {
            if let a = names[l[0]], let b = names[l[1]] { store.addLinkPair(a, b) }
        }
        for f in m.frames {
            let p = place(f.x, f.y)
            store.createGroup(title: f.title, tint: f.tint, at: p, size: CGSize(width: f.width, height: f.height), wall: wallIds[f.wall] ?? wall)
        }
    }
}

// MARK: - Two-way folder sync

struct NotSyncReport: Equatable {
    var downloaded = 0
    var uploaded = 0
    var deleted = 0
    var conflicts = 0
    var pending = 0
}

extension NotStore {
    private var syncStateURL: URL { root.appendingPathComponent(".not42-sync.json") }

    private struct SyncState: Codable {
        var folder: String
        var hashes: [String: String]
    }

    nonisolated static func digest(_ data: Data) -> String { SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined() }

    /// Two-way sync of the notes with the `.md` files at the top of `folder` (coordinated reads and writes, for
    /// iCloud Drive and other File Providers). A file changed on one side only is copied over; one changed on both
    /// keeps both: the folder's version comes in as "Title (conflict …).md" next to this device's version, which then
    /// goes out — nothing is overwritten without a copy. Deletions travel only for files unchanged since the last sync.
    @discardableResult
    func syncFolder(_ folder: URL, deviceName: String = UIDevice.current.name, now: Date = Date()) -> NotSyncReport {
        var report = NotSyncReport()
        let fm = FileManager.default
        let coordinator = NSFileCoordinator()
        var state = (try? JSONDecoder().decode(SyncState.self, from: Data(contentsOf: syncStateURL))) ?? SyncState(folder: "", hashes: [:])
        if state.folder != folder.standardizedFileURL.path { state = SyncState(folder: folder.standardizedFileURL.path, hashes: [:]) }

        func read(_ url: URL) -> Data? {
            var out: Data?
            var err: NSError?
            coordinator.coordinate(readingItemAt: url, options: [], error: &err) { out = try? Data(contentsOf: $0) }
            return out
        }
        func write(_ data: Data, _ url: URL) {
            var err: NSError?
            coordinator.coordinate(writingItemAt: url, options: .forReplacing, error: &err) { try? data.write(to: $0, options: .atomic) }
        }
        func remove(_ url: URL) {
            var err: NSError?
            coordinator.coordinate(writingItemAt: url, options: .forDeleting, error: &err) { try? fm.removeItem(at: $0) }
        }

        var remote: [String: Data] = [:]
        for u in (try? fm.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? [] {
            let n = u.lastPathComponent
            if n.hasPrefix("."), n.hasSuffix(".md.icloud") {
                // Not downloaded yet: ask for it and pick it up next time.
                try? fm.startDownloadingUbiquitousItem(at: u)
                report.pending += 1
                continue
            }
            guard !n.hasPrefix("."), u.pathExtension.lowercased() == "md", let d = read(u) else { continue }
            remote[n] = d
        }
        var local: [String: Data] = [:]
        for n in notes { if let d = try? Data(contentsOf: n.url) { local[n.fileName] = d } }

        let stamp: String = {
            let f = DateFormatter()
            f.dateFormat = "yyyy-MM-dd HHmm"
            return f.string(from: now)
        }()
        var base: [String: String] = [:]
        for name in Set(local.keys).union(remote.keys).sorted() {
            let l = local[name], r = remote[name], was = state.hashes[name]
            let hl = l.map(Self.digest), hr = r.map(Self.digest)
            switch (l, r) {
            case let (l?, nil):
                if was != nil && hl == was { forget(fileName: name); report.deleted += 1 }
                else { write(l, folder.appendingPathComponent(name)); base[name] = hl; report.uploaded += 1 }
            case let (nil, r?):
                if was != nil && hr == was { remove(folder.appendingPathComponent(name)); report.deleted += 1 }
                else { addFile(named: name, text: String(decoding: r, as: UTF8.self), exactName: true, commit: false); base[name] = hr; report.downloaded += 1 }
            case let (l?, r?):
                if hl == hr { base[name] = hl }
                else if hl == was { if let u = notes.first(where: { $0.fileName == name })?.url { try? r.write(to: u, options: .atomic) }; base[name] = hr; report.downloaded += 1 }
                else if hr == was { write(l, folder.appendingPathComponent(name)); base[name] = hl; report.uploaded += 1 }
                else {
                    // Changed on both sides: keep both.
                    let stem = NotStore.safeName(tr("not_conflict_copy", String(name.dropLast(3)),
                                                     deviceName.isEmpty ? stamp : "\(deviceName) \(stamp)"))
                    var copy = stem + ".md", i = 2
                    while fm.fileExists(atPath: folderURL.appendingPathComponent(copy).path)
                            || fm.fileExists(atPath: folder.appendingPathComponent(copy).path) || remote[copy] != nil {
                        copy = "\(stem) \(i).md"; i += 1
                    }
                    addFile(named: copy, text: String(decoding: r, as: UTF8.self), exactName: true, commit: false)
                    write(r, folder.appendingPathComponent(copy))
                    write(l, folder.appendingPathComponent(name))
                    base[name] = hl
                    base[copy] = hr
                    report.conflicts += 1
                }
            case (nil, nil): break
            }
        }
        commitBatch()
        if let d = try? JSONEncoder().encode(SyncState(folder: folder.standardizedFileURL.path, hashes: base)) {
            try? d.write(to: syncStateURL, options: .atomic)
        }
        return report
    }
}

/// The chosen notes folder (a security-scoped bookmark), when it was synced and what happened.
@MainActor
final class NotFolderSync: ObservableObject {
    static let shared = NotFolderSync()
    private let key = "not42.notesFolderBookmark"
    @Published private(set) var folderName: String?
    @Published private(set) var lastReport: NotSyncReport?
    @Published private(set) var lastSync: Date?
    @Published private(set) var failed = false

    init() {
        if let url = resolve() { folderName = FileManager.default.displayName(atPath: url.path) }
    }

    private func resolve() -> URL? {
        guard let data = UserDefaults.standard.data(forKey: key) else { return nil }
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: data, options: [], bookmarkDataIsStale: &stale) else { return nil }
        if stale, let fresh = try? url.bookmarkData() { UserDefaults.standard.set(fresh, forKey: key) }
        return url
    }

    func choose(_ url: URL, store: NotStore) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? url.bookmarkData() else { failed = true; return }
        UserDefaults.standard.set(data, forKey: key)
        folderName = FileManager.default.displayName(atPath: url.path)
        sync(store)
    }

    func stop() {
        UserDefaults.standard.removeObject(forKey: key)
        folderName = nil
        lastReport = nil
        lastSync = nil
    }

    func sync(_ store: NotStore) {
        guard let url = resolve() else { return }
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard FileManager.default.fileExists(atPath: url.path) else { failed = true; return }
        failed = false
        lastReport = store.syncFolder(url)
        lastSync = Date()
    }
}
