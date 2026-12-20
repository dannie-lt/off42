import SwiftUI
import UIKit
import UniformTypeIdentifiers
import ImageIO

// MARK: - NOT42 data model (iPhone and iPad)
//
// The same storage as the Mac app (Sources/NOT42/NotApp.swift): every card is a plain Markdown file in `Notes/`, and
// walls, group frames, positions, links, colours, kinds, pins and file attachments live in `Notes/.not42-meta.json`
// with the Mac's keys and values; attached files are copied into `Files/`. A folder written by one app opens in the
// other with the same walls, frames, cards and links.

enum NotTint: String, CaseIterable, Codable {
    case none, amber, mint, sky, lavender, rose

    /// Card fill (tinted cards are a wash over the card material, as on the Mac).
    var color: Color {
        switch self {
        case .none: return Color(uiColor: .secondarySystemGroupedBackground)
        case .amber: return Color(red: 1.0, green: 0.90, blue: 0.54).opacity(0.28)
        case .mint: return Color(red: 0.42, green: 0.88, blue: 0.68).opacity(0.24)
        case .sky: return Color(red: 0.45, green: 0.76, blue: 1.0).opacity(0.24)
        case .lavender: return Color(red: 0.72, green: 0.58, blue: 1.0).opacity(0.24)
        case .rose: return Color(red: 1.0, green: 0.56, blue: 0.68).opacity(0.24)
        }
    }

    var stickyFill: Color {
        switch self {
        case .none: return Color(red: 1.0, green: 0.95, blue: 0.68)
        case .amber: return Color(red: 1.0, green: 0.91, blue: 0.52)
        case .mint: return Color(red: 0.70, green: 0.94, blue: 0.82)
        case .sky: return Color(red: 0.73, green: 0.87, blue: 1.0)
        case .lavender: return Color(red: 0.85, green: 0.78, blue: 1.0)
        case .rose: return Color(red: 1.0, green: 0.78, blue: 0.84)
        }
    }

    var groupFill: Color {
        switch self {
        case .none: return Color.primary.opacity(0.035)
        case .amber: return Color.orange.opacity(0.09)
        case .mint: return Color.mint.opacity(0.10)
        case .sky: return Color.blue.opacity(0.08)
        case .lavender: return Color.purple.opacity(0.08)
        case .rose: return Color.pink.opacity(0.08)
        }
    }

    var border: Color {
        switch self {
        case .none: return Color.primary.opacity(0.10)
        case .amber: return Color.orange.opacity(0.36)
        case .mint: return Color.mint.opacity(0.42)
        case .sky: return Color.blue.opacity(0.34)
        case .lavender: return Color.purple.opacity(0.34)
        case .rose: return Color.pink.opacity(0.34)
        }
    }

    var dot: Color {
        switch self {
        case .none: return Color(uiColor: .systemGray3)
        case .amber: return .orange
        case .mint: return .mint
        case .sky: return .blue
        case .lavender: return .purple
        case .rose: return .pink
        }
    }

    var title: String {
        switch self {
        case .none: return tr("not_tint_none")
        case .amber: return tr("not_tint_yellow")
        case .mint: return tr("not_tint_green")
        case .sky: return tr("not_tint_blue")
        case .lavender: return tr("not_tint_purple")
        case .rose: return tr("not_tint_pink")
        }
    }
}

enum NotKind: String, CaseIterable, Codable {
    case note, checklist, sticky, link, file

    var label: String {
        switch self {
        case .note: return tr("not_kind_note")
        case .checklist: return tr("not_kind_checklist")
        case .sticky: return tr("not_kind_sticky")
        case .link: return tr("not_kind_link")
        case .file: return tr("not_kind_file")
        }
    }

    /// Name in OFF42's Apple icon set (the Mac uses the same names).
    var icon: String {
        switch self {
        case .note: return "notes"
        case .checklist: return "checkCircle"
        case .sticky: return "textBox"
        case .link: return "link"
        case .file: return "attach"
        }
    }
}

struct NotWall: Identifiable, Codable, Equatable, Hashable {
    var id: String
    var title: String
}

struct NotPoint: Codable, Equatable {
    var x: Double
    var y: Double
}

struct NotGroup: Identifiable, Codable, Equatable {
    var id: String
    var title: String
    var tint: NotTint
    var x: Double
    var y: Double
    var width: Double
    var height: Double
    /// The wall the frame sits on (nil in files written before walls: the first wall).
    var wallId: String? = nil

    var frame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

struct NotAttachment: Codable, Equatable {
    var storedPath: String
    var originalName: String
    var fileExtension: String
    var byteSize: Int64
    var isImage: Bool

    var sizeText: String { "\(fileExtension) · \(ByteCountFormatter.string(fromByteCount: byteSize, countStyle: .file))" }
}

struct NotItem: Identifiable, Equatable, Hashable {
    var id: String { fileName }
    var url: URL
    var fileName: String { url.lastPathComponent }
    var title: String
    var body: String
    var kind: NotKind
    var tint: NotTint
    var isPinned: Bool
    var tags: [String]
    var wikiLinks: [String]
    var linkURL: String?
    var attachment: NotAttachment?
    var openTasks: Int
    var doneTasks: Int
    var modified: Date

    static func == (a: NotItem, b: NotItem) -> Bool {
        a.url == b.url && a.body == b.body && a.kind == b.kind && a.tint == b.tint && a.isPinned == b.isPinned
            && a.linkURL == b.linkURL && a.attachment == b.attachment && a.title == b.title
    }

    func hash(into h: inout Hasher) { h.combine(url) }
}

/// `.not42-meta.json`: the Mac's `MetaPrefs` with the same keys. Decoding accepts files that lack newer keys.
struct NotMeta: Codable, Equatable {
    var tints: [String: NotTint] = [:]
    var kinds: [String: NotKind] = [:]
    var linkURLs: [String: String] = [:]
    var attachments: [String: NotAttachment] = [:]
    var pinned: Set<String> = []
    var positions: [String: NotPoint] = [:]
    var links: [[String]] = []
    var groups: [NotGroup] = []
    var walls: [NotWall]? = nil
    var noteWalls: [String: String]? = nil
    var emptyWallHintShown: Bool? = nil

    init() {}

    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        tints = try c.decodeIfPresent([String: NotTint].self, forKey: .tints) ?? [:]
        kinds = try c.decodeIfPresent([String: NotKind].self, forKey: .kinds) ?? [:]
        linkURLs = try c.decodeIfPresent([String: String].self, forKey: .linkURLs) ?? [:]
        attachments = try c.decodeIfPresent([String: NotAttachment].self, forKey: .attachments) ?? [:]
        pinned = try c.decodeIfPresent(Set<String>.self, forKey: .pinned) ?? []
        positions = try c.decodeIfPresent([String: NotPoint].self, forKey: .positions) ?? [:]
        links = try c.decodeIfPresent([[String]].self, forKey: .links) ?? []
        groups = try c.decodeIfPresent([NotGroup].self, forKey: .groups) ?? []
        walls = try c.decodeIfPresent([NotWall].self, forKey: .walls)
        noteWalls = try c.decodeIfPresent([String: String].self, forKey: .noteWalls)
        emptyWallHintShown = try c.decodeIfPresent(Bool.self, forKey: .emptyWallHintShown)
    }
}

/// The notes folder and its meta file. One shared store for the app; tests make their own on a temporary folder.
@MainActor
final class NotStore: ObservableObject {
    static let shared = NotStore(root: NotStore.defaultRoot())

    @Published private(set) var notes: [NotItem] = []
    @Published var wallPositions: [String: NotPoint] = [:]
    @Published var wallLinks: [[String]] = []
    @Published var wallGroups: [NotGroup] = []
    @Published var walls: [NotWall] = []

    let root: URL
    let folderURL: URL
    let filesURL: URL
    private var meta = NotMeta()
    private var metaURL: URL { folderURL.appendingPathComponent(".not42-meta.json") }

    /// Application Support/NOT42 (the Mac's folder layout). `NOT42_DATA_DIR` (an absolute path, or a name under the
    /// temporary folder) points the app elsewhere, as on the Mac; `K42_SAMPLE=1` starts from a fresh sample folder
    /// (the welcome wall) so screenshots never show or touch the user's notes.
    static func defaultRoot(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        if let custom = environment["NOT42_DATA_DIR"], !custom.isEmpty {
            return custom.hasPrefix("/") ? URL(fileURLWithPath: custom, isDirectory: true)
                : FileManager.default.temporaryDirectory.appendingPathComponent(custom, isDirectory: true)
        }
        if environment["K42_SAMPLE"] == "1" {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("not42-sample", isDirectory: true)
            try? FileManager.default.removeItem(at: dir)
            return dir
        }
        let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        return support.appendingPathComponent("NOT42", isDirectory: true)
    }

    init(root: URL, seedWhenEmpty: Bool = true) {
        self.root = root
        folderURL = root.appendingPathComponent("Notes", isDirectory: true)
        filesURL = root.appendingPathComponent("Files", isDirectory: true)
        try? FileManager.default.createDirectory(at: folderURL, withIntermediateDirectories: true)
        try? FileManager.default.createDirectory(at: filesURL, withIntermediateDirectories: true)
        loadMeta()
        reload()
        // As on the Mac: a folder without cards gets the welcome wall.
        if seedWhenEmpty && notes.isEmpty { seedWelcome() }
    }

    private func loadMeta() {
        if let d = try? Data(contentsOf: metaURL), let m = try? JSONDecoder().decode(NotMeta.self, from: d) {
            meta = m
            wallPositions = m.positions
            wallLinks = m.links
            wallGroups = m.groups
            walls = m.walls ?? []
        }
        if walls.isEmpty { walls = [NotWall(id: "main", title: tr("not_my_wall"))] }
    }

    private func saveMeta() {
        meta.positions = wallPositions
        meta.links = wallLinks
        meta.groups = wallGroups
        meta.walls = walls
        if let d = try? JSONEncoder().encode(meta) { try? d.write(to: metaURL, options: .atomic) }
    }

    /// The meta file as stored (tests).
    var storedMeta: NotMeta { meta }

    func reload() {
        let files = (try? FileManager.default.contentsOfDirectory(at: folderURL, includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles])) ?? []
        notes = files.filter { $0.pathExtension.lowercased() == "md" }.compactMap { u in
            guard let text = try? String(contentsOf: u, encoding: .utf8) else { return nil }
            let mod = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date()
            return item(url: u, text: text, modified: mod)
        }.sorted {
            if $0.isPinned != $1.isPinned { return $0.isPinned }
            return $0.modified > $1.modified
        }
        var changed = false
        for (idx, n) in notes.enumerated() where wallPositions[n.fileName] == nil {
            wallPositions[n.fileName] = NotPoint(x: 64 + Double(idx % 3) * 290, y: 84 + Double(idx / 3) * 230)
            changed = true
        }
        if changed { saveMeta() }
    }

    private func item(url: URL, text: String, modified: Date) -> NotItem {
        let key = url.lastPathComponent
        let kind = meta.kinds[key] ?? Self.inferKind(text: text, attachment: meta.attachments[key], linkURL: meta.linkURLs[key])
        return Self.parseNote(url: url, text: text, modified: modified, kind: kind, tint: meta.tints[key] ?? .none,
                              isPinned: meta.pinned.contains(key), linkURL: meta.linkURLs[key], attachment: meta.attachments[key])
    }

    nonisolated static func inferKind(text: String, attachment: NotAttachment?, linkURL: String?) -> NotKind {
        if attachment != nil { return .file }
        if let u = linkURL, !u.isEmpty { return .link }
        let lines = text.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        let taskCount = lines.filter { $0.hasPrefix("- [ ] ") || $0.hasPrefix("- [x] ") || $0.hasPrefix("- [X] ") }.count
        if taskCount >= 2 && lines.count <= taskCount + 4 { return .checklist }
        return .note
    }

    /// Title (first `# ` heading, else the file name), tasks, #tags, [[wiki links]] and the first web address.
    nonisolated static func parseNote(url: URL, text: String, modified: Date, kind: NotKind = .note, tint: NotTint = .none,
                                      isPinned: Bool = false, linkURL: String? = nil, attachment: NotAttachment? = nil) -> NotItem {
        let stem = url.deletingPathExtension().lastPathComponent
        var title = stem
        var tagSet = Set<String>()
        var linkSet = Set<String>()
        var detectedURL = linkURL
        var openT = 0, doneT = 0
        // Obsidian/Bear-style YAML front matter stays in the file; its title and tags count, its lines are not shown.
        let fm = NotFrontMatter.split(text)
        var headed = false
        if let t = fm.fields["title"]?.first, !t.isEmpty { title = t; headed = true }
        for t in NotFrontMatter.tags(fm.fields) { tagSet.insert(t.lowercased()) }
        for rawLine in fm.body.split(separator: "\n", omittingEmptySubsequences: false) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            // The first heading names the card (also when it equals the file name, as imported cards' do).
            if !headed, line.hasPrefix("# ") {
                let h = String(line.dropFirst(2)).trimmingCharacters(in: .whitespaces)
                if !h.isEmpty { title = h; headed = true }
            }
            if line.hasPrefix("- [ ] ") || line.hasPrefix("* [ ] ") { openT += 1 }
            else if line.hasPrefix("- [x] ") || line.hasPrefix("- [X] ") || line.hasPrefix("* [x] ") { doneT += 1 }
            if detectedURL == nil, line.hasPrefix("https://") || line.hasPrefix("http://") {
                detectedURL = line.split(separator: " ").first.map(String.init)
            }
            for word in line.split(separator: " ") where word.hasPrefix("#") && !word.hasPrefix("##") {
                let clean = word.dropFirst().prefix(while: { $0.isLetter || $0.isNumber || $0 == "_" || $0 == "-" })
                if !clean.isEmpty { tagSet.insert(String(clean).lowercased()) }
            }
            var rest = line[...]
            while let s = rest.range(of: "[[") {
                let after = rest[s.upperBound...]
                guard let e = after.range(of: "]]") else { break }
                let target = String(after[..<e.lowerBound]).trimmingCharacters(in: .whitespaces)
                if !target.isEmpty { linkSet.insert(target) }
                rest = after[e.upperBound...]
            }
        }
        return NotItem(url: url, title: title, body: text, kind: kind, tint: tint, isPinned: isPinned,
                       tags: tagSet.sorted(), wikiLinks: linkSet.sorted(), linkURL: detectedURL, attachment: attachment,
                       openTasks: openT, doneTasks: doneT, modified: modified)
    }

    func note(named fileName: String?) -> NotItem? {
        guard let fileName else { return nil }
        return notes.first { $0.fileName == fileName }
    }

    // MARK: Walls

    var defaultWallId: String { walls.first?.id ?? "main" }

    func wallId(of note: NotItem) -> String {
        let id = meta.noteWalls?[note.fileName] ?? defaultWallId
        return walls.contains(where: { $0.id == id }) ? id : defaultWallId
    }

    func notes(onWall id: String) -> [NotItem] { notes.filter { wallId(of: $0) == id } }

    func groups(onWall id: String) -> [NotGroup] {
        wallGroups.filter { g in
            let gid = g.wallId ?? defaultWallId
            return (walls.contains(where: { $0.id == gid }) ? gid : defaultWallId) == id
        }
    }

    @discardableResult
    func createWall(title: String) -> NotWall {
        let w = NotWall(id: UUID().uuidString, title: title)
        walls.append(w)
        saveMeta()
        return w
    }

    func renameWall(id: String, title: String) {
        let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty, let idx = walls.firstIndex(where: { $0.id == id }) else { return }
        walls[idx].title = clean
        saveMeta()
    }

    /// Removes a wall. Its cards move to the first remaining wall; its frames go (cards are never deleted here).
    func deleteWall(id: String) {
        guard walls.count > 1, let idx = walls.firstIndex(where: { $0.id == id }) else { return }
        let moved = notes(onWall: id)
        walls.remove(at: idx)
        wallGroups.removeAll { ($0.wallId ?? "") == id }
        var map = meta.noteWalls ?? [:]
        for n in moved { map[n.fileName] = defaultWallId }
        meta.noteWalls = map
        saveMeta()
        reload()
    }

    func moveNote(_ note: NotItem, toWall id: String) {
        var map = meta.noteWalls ?? [:]
        map[note.fileName] = id
        meta.noteWalls = map
        saveMeta()
        objectWillChange.send()
    }

    /// The empty-wall hint is shown once per data folder.
    var emptyWallHintShown: Bool {
        get { meta.emptyWallHintShown ?? false }
        set { meta.emptyWallHintShown = newValue; saveMeta() }
    }

    // MARK: Cards

    @discardableResult
    func createNote(title: String = tr("not_new_note"), body: String? = nil, kind: NotKind = .note, tint: NotTint = .none,
                    linkURL: String? = nil, attachment: NotAttachment? = nil, at point: NotPoint? = nil, wall: String? = nil) -> NotItem {
        let stem = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == " " }.replacingOccurrences(of: " ", with: "-")
        let suffix = "\(Int(Date().timeIntervalSince1970))-\(Int.random(in: 100...999))"
        let url = folderURL.appendingPathComponent((stem.isEmpty ? "note" : String(stem.prefix(32))) + "-\(suffix).md")
        let defaultBody: String = {
            switch kind {
            case .note, .sticky: return "# \(title)\n\n"
            case .checklist: return "# \(title)\n\n- [ ] \(tr("not_first_task"))\n- [ ] \(tr("not_second_task"))\n"
            case .link: return "# \(title)\n\n\(linkURL ?? "https://")\n\n"
            case .file: return "# \(title)\n\n\(attachment?.originalName ?? title)\n"
            }
        }()
        let content = body ?? defaultBody
        try? content.write(to: url, atomically: true, encoding: .utf8)
        let k = url.lastPathComponent
        meta.tints[k] = tint
        meta.kinds[k] = kind
        var map = meta.noteWalls ?? [:]
        map[k] = wall ?? defaultWallId
        meta.noteWalls = map
        if let lu = linkURL, !lu.isEmpty { meta.linkURLs[k] = lu }
        if let att = attachment { meta.attachments[k] = att }
        if let pt = point {
            wallPositions[k] = pt
        } else {
            let idx = notes.count
            wallPositions[k] = NotPoint(x: 64 + Double(idx % 3) * 290, y: 84 + Double(idx / 3) * 230)
        }
        saveMeta()
        reload()
        return notes.first(where: { $0.url == url })
            ?? Self.parseNote(url: url, text: content, modified: Date(), kind: kind, tint: tint, linkURL: linkURL, attachment: attachment)
    }

    /// Copies any file (PDF, photo, video, archive, code…) into `Files/` and puts a file card for it on the wall.
    @discardableResult
    func attachAnyFile(from sourceURL: URL, at point: NotPoint? = nil, wall: String? = nil) -> NotItem? {
        let accessed = sourceURL.startAccessingSecurityScopedResource()
        defer { if accessed { sourceURL.stopAccessingSecurityScopedResource() } }
        guard FileManager.default.fileExists(atPath: sourceURL.path) else { return nil }
        let origName = sourceURL.lastPathComponent
        let ext = sourceURL.pathExtension.lowercased()
        let destURL = filesURL.appendingPathComponent("\(UUID().uuidString.prefix(8))-\(origName)")
        guard (try? FileManager.default.copyItem(at: sourceURL, to: destURL)) != nil else { return nil }
        let size = ((try? FileManager.default.attributesOfItem(atPath: destURL.path))?[.size] as? NSNumber)?.int64Value ?? 0
        let imageExts: Set<String> = ["png", "jpg", "jpeg", "webp", "heic", "gif", "tiff", "tif", "bmp"]
        let meta = NotAttachment(storedPath: destURL.path, originalName: origName, fileExtension: ext.isEmpty ? "FILE" : ext.uppercased(),
                                 byteSize: size, isImage: imageExts.contains(ext))
        let title = sourceURL.deletingPathExtension().lastPathComponent
        return createNote(title: title.isEmpty ? origName : title,
                          body: "# \(origName)\n\n`\(origName)` (\(ByteCountFormatter.string(fromByteCount: size, countStyle: .file)))\n",
                          kind: .file, tint: .none, attachment: meta, at: point, wall: wall)
    }

    /// Where an attachment is on this device. The Mac stores absolute paths; a folder moved between devices (or an
    /// app container that moved on reinstall) still finds the file by its name in `Files/`.
    func fileURL(for att: NotAttachment) -> URL {
        if FileManager.default.fileExists(atPath: att.storedPath) { return URL(fileURLWithPath: att.storedPath) }
        let local = filesURL.appendingPathComponent(URL(fileURLWithPath: att.storedPath).lastPathComponent)
        return FileManager.default.fileExists(atPath: local.path) ? local : URL(fileURLWithPath: att.storedPath)
    }

    func save(url: URL, newText: String) {
        try? newText.write(to: url, atomically: true, encoding: .utf8)
        let updated = item(url: url, text: newText, modified: Date())
        if let idx = notes.firstIndex(where: { $0.url == url }) { notes[idx] = updated } else { reload() }
    }

    func setPosition(_ pt: NotPoint, for note: NotItem) {
        wallPositions[note.fileName] = pt
        saveMeta()
    }

    func setKind(_ note: NotItem, kind: NotKind) {
        meta.kinds[note.fileName] = kind
        saveMeta(); reload()
    }

    func setLinkURL(_ note: NotItem, url: String) {
        meta.linkURLs[note.fileName] = url
        saveMeta(); reload()
    }

    func appendTask(to note: NotItem, text: String) {
        let clean = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        save(url: note.url, newText: note.body.trimmingCharacters(in: .newlines) + "\n- [ ] \(clean)\n")
    }

    /// Links two cards (or removes the link when they are already linked); a new link adds "See [[B]]" to A.
    func connect(_ a: NotItem, to b: NotItem) {
        guard a.fileName != b.fileName else { return }
        let pair = [a.fileName, b.fileName].sorted()
        if let existing = wallLinks.firstIndex(of: pair) {
            wallLinks.remove(at: existing)
            saveMeta()
            return
        }
        wallLinks.append(pair)
        saveMeta()
        if !a.body.contains("[[\(b.title)]]") {
            save(url: a.url, newText: a.body.trimmingCharacters(in: .whitespacesAndNewlines) + "\n\n\(tr("not_see")) [[\(b.title)]]\n")
        }
    }

    func togglePin(_ note: NotItem) {
        let k = note.fileName
        if meta.pinned.contains(k) { meta.pinned.remove(k) } else { meta.pinned.insert(k) }
        saveMeta(); reload()
    }

    func setTint(_ note: NotItem, tint: NotTint) {
        meta.tints[note.fileName] = tint
        saveMeta(); reload()
    }

    /// `lineIndex` counts the lines after the front matter (what cards and the preview show).
    func toggleTaskLine(in note: NotItem, lineIndex shown: Int) {
        var lines = note.body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        let raw = NotFrontMatter.split(note.body).raw
        let lineIndex = shown + (raw.isEmpty ? 0 : raw.components(separatedBy: "\n").count - 1)
        guard lines.indices.contains(lineIndex) else { return }
        if lines[lineIndex].contains("- [ ] ") {
            lines[lineIndex] = lines[lineIndex].replacingOccurrences(of: "- [ ] ", with: "- [x] ")
        } else if lines[lineIndex].contains("- [x] ") {
            lines[lineIndex] = lines[lineIndex].replacingOccurrences(of: "- [x] ", with: "- [ ] ")
        } else if lines[lineIndex].contains("- [X] ") {
            lines[lineIndex] = lines[lineIndex].replacingOccurrences(of: "- [X] ", with: "- [ ] ")
        }
        save(url: note.url, newText: lines.joined(separator: "\n"))
    }

    func delete(_ note: NotItem) {
        let k = note.fileName
        if let att = meta.attachments[k] {
            let file = fileURL(for: att)
            if file.path.hasPrefix(filesURL.path) { try? FileManager.default.removeItem(at: file) }
        }
        wallPositions.removeValue(forKey: k)
        wallLinks.removeAll { $0.contains(k) }
        meta.tints.removeValue(forKey: k)
        meta.kinds.removeValue(forKey: k)
        meta.linkURLs.removeValue(forKey: k)
        meta.attachments.removeValue(forKey: k)
        meta.pinned.remove(k)
        meta.noteWalls?.removeValue(forKey: k)
        saveMeta()
        try? FileManager.default.removeItem(at: note.url)
        reload()
    }

    func allTags() -> [String] { Array(Set(notes.flatMap(\.tags))).sorted() }

    // MARK: Group frames

    @discardableResult
    func createGroup(title: String = tr("not_new_group"), tint: NotTint = .sky, at point: NotPoint,
                     size: CGSize = CGSize(width: 620, height: 360), wall: String? = nil) -> NotGroup {
        let g = NotGroup(id: UUID().uuidString, title: title, tint: tint, x: point.x, y: point.y,
                         width: size.width, height: size.height, wallId: wall ?? defaultWallId)
        wallGroups.append(g)
        saveMeta()
        return g
    }

    /// Moves a frame and every card of its wall whose anchor (the Mac's card centre, 125/70 from the corner) is inside.
    func moveGroup(id: String, delta: CGSize) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        let oldFrame = wallGroups[idx].frame
        let wall = wallGroups[idx].wallId ?? defaultWallId
        wallGroups[idx].x += delta.width
        wallGroups[idx].y += delta.height
        for n in notes(onWall: wall) {
            if let pos = wallPositions[n.fileName], oldFrame.contains(CGPoint(x: pos.x + 125, y: pos.y + 70)) {
                wallPositions[n.fileName] = NotPoint(x: pos.x + delta.width, y: pos.y + delta.height)
            }
        }
        saveMeta()
    }

    func resizeGroup(id: String, newWidth: Double, newHeight: Double) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        wallGroups[idx].width = max(280, newWidth)
        wallGroups[idx].height = max(200, newHeight)
        saveMeta()
    }

    func renameGroup(id: String, title: String) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if !clean.isEmpty { wallGroups[idx].title = clean }
        saveMeta()
    }

    func setGroupTint(id: String, tint: NotTint) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        wallGroups[idx].tint = tint
        saveMeta()
    }

    func deleteGroup(id: String) {
        wallGroups.removeAll { $0.id == id }
        saveMeta()
    }

    func notes(in group: NotGroup) -> [NotItem] {
        notes(onWall: group.wallId ?? defaultWallId).filter { n in
            guard let pos = wallPositions[n.fileName] else { return false }
            return group.frame.contains(CGPoint(x: pos.x + 125, y: pos.y + 70))
        }
    }

    /// The first-run wall (the Mac's welcome content; the how-to lines name the touch gestures here).
    private func seedWelcome() {
        createGroup(title: tr("not_getting_started"), tint: .amber, at: NotPoint(x: 40, y: 36), size: CGSize(width: 620, height: 340))
        let n1 = createNote(title: tr("not_try"), body: """
        # \(tr("not_try"))

        - [x] \(tr("not_try_open"))
        - [ ] \(tr("not_try_edit"))
        - [ ] \(tr("not_try_pinch"))
        - [ ] \(tr("not_try_group")) #off42
        """, kind: .checklist, tint: .amber, at: NotPoint(x: 68, y: 92))
        let n2 = createNote(title: tr("not_ideas"), body: """
        # \(tr("not_ideas"))

        \(tr("not_ideas_body")) #ideas
        """, kind: .sticky, tint: .sky, at: NotPoint(x: 372, y: 96))
        let n3 = createNote(title: "OFF42", body: """
        # OFF42

        https://com.off42.cc

        \(tr("not_calls_body")) #off42
        """, kind: .link, tint: .mint, linkURL: "https://com.off42.cc", at: NotPoint(x: 710, y: 92))
        connect(n1, to: n2)
        connect(notes.first { $0.url == n2.url } ?? n2, to: n3)
    }
}

// MARK: - Markdown edits of the card's format bar (pure; the Mac's MarkdownEdit)

enum NotMarkdownEdit {
    /// Wraps the selection in `left`/`right`, or removes them when already wrapped.
    static func wrap(_ text: String, _ range: NSRange, left: String, right: String) -> (String, NSRange) {
        let ns = text as NSString
        let sel = ns.substring(with: range)
        if sel.hasPrefix(left), sel.hasSuffix(right), sel.count >= left.count + right.count {
            let inner = String(sel.dropFirst(left.count).dropLast(right.count))
            return (ns.replacingCharacters(in: range, with: inner), NSRange(location: range.location, length: (inner as NSString).length))
        }
        return (ns.replacingCharacters(in: range, with: left + sel + right),
                NSRange(location: range.location + (left as NSString).length, length: range.length))
    }

    /// Adds `prefix` to every line touched by the selection, or removes it when all lines have it.
    static func prefixLines(_ text: String, _ range: NSRange, prefix: String) -> (String, NSRange) {
        let ns = text as NSString
        let lines = ns.lineRange(for: range)
        let block = ns.substring(with: lines)
        let hasNewline = block.hasSuffix("\n")
        var parts = (hasNewline ? String(block.dropLast()) : block).components(separatedBy: "\n")
        let all = parts.allSatisfy { $0.hasPrefix(prefix) || $0.isEmpty }
        parts = parts.map { line in
            if line.isEmpty { return line }
            return all ? String(line.dropFirst(prefix.count)) : prefix + line
        }
        let out = parts.joined(separator: "\n") + (hasNewline ? "\n" : "")
        return (ns.replacingCharacters(in: lines, with: out),
                NSRange(location: lines.location, length: (out as NSString).length - (hasNewline ? 1 : 0)))
    }

    static func heading(_ text: String, _ range: NSRange, level: Int) -> (String, NSRange) {
        let ns = text as NSString
        let lines = ns.lineRange(for: range)
        let block = ns.substring(with: lines)
        let hasNewline = block.hasSuffix("\n")
        let parts = (hasNewline ? String(block.dropLast()) : block).components(separatedBy: "\n").map { line -> String in
            let stripped = String(line.drop(while: { $0 == "#" })).drop(while: { $0 == " " })
            let body = line.hasPrefix("#") ? String(stripped) : line
            return level > 0 && !body.isEmpty ? String(repeating: "#", count: level) + " " + body : body
        }
        let out = parts.joined(separator: "\n") + (hasNewline ? "\n" : "")
        return (ns.replacingCharacters(in: lines, with: out),
                NSRange(location: lines.location, length: (out as NSString).length - (hasNewline ? 1 : 0)))
    }

    /// Turns the selected words into a #tag.
    static func tag(_ text: String, _ range: NSRange) -> (String, NSRange) {
        let ns = text as NSString
        let sel = ns.substring(with: range).trimmingCharacters(in: .whitespaces)
        guard !sel.isEmpty, !sel.hasPrefix("#") else { return (text, range) }
        let out = "#" + sel.replacingOccurrences(of: " ", with: "-").lowercased()
        return (ns.replacingCharacters(in: range, with: out), NSRange(location: range.location, length: (out as NSString).length))
    }
}

/// Bold, italic, code and links inside a line of Markdown.
func notInlineMarkdown(_ s: String) -> AttributedString {
    (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
}

/// Decoded, downscaled pictures of image attachments (cards must not decode a full photo on every redraw).
@MainActor
enum NotThumbs {
    private static let cache = NSCache<NSString, UIImage>()

    static func image(at url: URL, maxSide: CGFloat = 640) -> UIImage? {
        let key = "\(url.path)#\(Int(maxSide))" as NSString
        if let hit = cache.object(forKey: key) { return hit }
        guard let src = CGImageSourceCreateWithURL(url as CFURL, nil) else { return nil }
        let opts: [CFString: Any] = [kCGImageSourceCreateThumbnailFromImageAlways: true,
                                     kCGImageSourceCreateThumbnailWithTransform: true,
                                     kCGImageSourceThumbnailMaxPixelSize: maxSide * UIScreen.main.scale]
        guard let cg = CGImageSourceCreateThumbnailAtIndex(src, 0, opts as CFDictionary) else { return nil }
        let img = UIImage(cgImage: cg)
        cache.setObject(img, forKey: key)
        return img
    }
}


// MARK: - Imports, exports and folder sync (helpers that need the meta file)

extension NotStore {
    /// A free file name in the notes folder for `preferred` ("Idea.md", "Idea 2.md"…), keeping names readable for
    /// Obsidian-style [[links]].
    func freeFileName(_ preferred: String) -> String {
        var stem = preferred.hasSuffix(".md") ? String(preferred.dropLast(3)) : preferred
        stem = stem.replacingOccurrences(of: "/", with: "-").replacingOccurrences(of: ":", with: "-")
            .trimmingCharacters(in: .whitespacesAndNewlines)
        if stem.hasPrefix(".") { stem = String(stem.drop(while: { $0 == "." })) }
        if stem.isEmpty { stem = "note" }
        var name = stem + ".md", n = 2
        while FileManager.default.fileExists(atPath: folderURL.appendingPathComponent(name).path) {
            name = "\(stem) \(n).md"; n += 1
        }
        return name
    }

    /// Writes a card under a readable name with its meta. `commit: false` leaves saving and reloading to `commitBatch()`.
    @discardableResult
    func addFile(named preferred: String, text: String, kind: NotKind? = nil, tint: NotTint = .none, linkURL: String? = nil,
                 attachment: NotAttachment? = nil, pinned: Bool = false, at point: NotPoint? = nil, wall: String? = nil,
                 exactName: Bool = false, commit: Bool = true) -> String {
        let name = exactName ? preferred : freeFileName(preferred)
        try? text.write(to: folderURL.appendingPathComponent(name), atomically: true, encoding: .utf8)
        if tint != .none { meta.tints[name] = tint }
        if let kind { meta.kinds[name] = kind }
        var map = meta.noteWalls ?? [:]
        map[name] = wall ?? defaultWallId
        meta.noteWalls = map
        if let linkURL, !linkURL.isEmpty { meta.linkURLs[name] = linkURL }
        if let attachment { meta.attachments[name] = attachment }
        if pinned { meta.pinned.insert(name) }
        if let point { wallPositions[name] = point }
        if commit { commitBatch() }
        return name
    }

    /// Copies a file into `Files/` and returns its attachment record (no card).
    func storeAttachment(from source: URL, name: String? = nil) -> NotAttachment? {
        let origName = name ?? source.lastPathComponent
        let dest = filesURL.appendingPathComponent("\(UUID().uuidString.prefix(8))-\(origName)")
        guard (try? FileManager.default.copyItem(at: source, to: dest)) != nil else { return nil }
        let ext = (origName as NSString).pathExtension.lowercased()
        let size = ((try? FileManager.default.attributesOfItem(atPath: dest.path))?[.size] as? NSNumber)?.int64Value ?? 0
        let imageExts: Set<String> = ["png", "jpg", "jpeg", "webp", "heic", "gif", "tiff", "tif", "bmp"]
        return NotAttachment(storedPath: dest.path, originalName: origName, fileExtension: ext.isEmpty ? "FILE" : ext.uppercased(),
                             byteSize: size, isImage: imageExts.contains(ext))
    }

    /// Adds a link line between two cards without writing "See [[…]]" (imports bring their own text).
    func addLinkPair(_ a: String, _ b: String) {
        guard a != b else { return }
        let pair = [a, b].sorted()
        if !wallLinks.contains(pair) { wallLinks.append(pair) }
    }

    func commitBatch() {
        saveMeta()
        reload()
    }

    /// Drops a card whose file went away from the synced folder, with its meta (as Delete does).
    func forget(fileName: String) {
        if let n = notes.first(where: { $0.fileName == fileName }) { delete(n) }
    }

    func kindOverride(_ fileName: String) -> NotKind? { meta.kinds[fileName] }
}
