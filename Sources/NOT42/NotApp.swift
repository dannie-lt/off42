import AppKit
import Shared
import SharedContacts
import Combine
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Data Model (Plain `.md` files + walls, groups & any-file attachments in `.not42-meta.json`)

enum NoteTint: String, CaseIterable, Codable {
    case none, amber, mint, sky, lavender, rose

    var color: Color {
        switch self {
        case .none: return Color(NSColor.controlBackgroundColor)
        case .amber: return Color(red: 1.0, green: 0.90, blue: 0.54).opacity(0.28)
        case .mint: return Color(red: 0.42, green: 0.88, blue: 0.68).opacity(0.24)
        case .sky: return Color(red: 0.45, green: 0.76, blue: 1.0).opacity(0.24)
        case .lavender: return Color(red: 0.72, green: 0.58, blue: 1.0).opacity(0.24)
        case .rose: return Color(red: 1.0, green: 0.56, blue: 0.68).opacity(0.24)
        }
    }

    var stickyFill: Color {
        switch self {
        case .none: return Color(red: 1.0, green: 0.95, blue: 0.68).opacity(0.88)
        case .amber: return Color(red: 1.0, green: 0.91, blue: 0.52).opacity(0.85)
        case .mint: return Color(red: 0.66, green: 0.94, blue: 0.80).opacity(0.82)
        case .sky: return Color(red: 0.70, green: 0.87, blue: 1.0).opacity(0.84)
        case .lavender: return Color(red: 0.84, green: 0.76, blue: 1.0).opacity(0.84)
        case .rose: return Color(red: 1.0, green: 0.76, blue: 0.82).opacity(0.84)
        }
    }

    var groupFill: Color {
        switch self {
        case .none: return Color.primary.opacity(0.035)
        case .amber: return Color.orange.opacity(0.08)
        case .mint: return Color.mint.opacity(0.08)
        case .sky: return Color.blue.opacity(0.075)
        case .lavender: return Color.purple.opacity(0.075)
        case .rose: return Color.pink.opacity(0.075)
        }
    }

    var border: Color {
        switch self {
        case .none: return Color.primary.opacity(0.11)
        case .amber: return Color.orange.opacity(0.36)
        case .mint: return Color.mint.opacity(0.40)
        case .sky: return Color.blue.opacity(0.34)
        case .lavender: return Color.purple.opacity(0.34)
        case .rose: return Color.pink.opacity(0.34)
        }
    }

    var dot: Color {
        switch self {
        case .none: return .gray.opacity(0.45)
        case .amber: return .orange
        case .mint: return .mint
        case .sky: return .blue
        case .lavender: return .purple
        case .rose: return .pink
        }
    }

    var title: String {
        switch self {
        case .none: return L("No Color")
        case .amber: return L("Yellow")
        case .mint: return L("Green")
        case .sky: return L("Blue")
        case .lavender: return L("Purple")
        case .rose: return L("Pink")
        }
    }
}

enum NoteKind: String, CaseIterable, Codable {
    case note      // Markdown note
    case checklist // Tasks
    case sticky    // Quick thought
    case link      // Web bookmark
    case file      // Any file (PDF, photo, video, archive, code…)

    var label: String {
        switch self {
        case .note: return L("Note")
        case .checklist: return L("Checklist")
        case .sticky: return L("Sticky")
        case .link: return L("Link")
        case .file: return L("File")
        }
    }

    /// Name in OFF42's Apple icon set (`AppleIconView`).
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

/// A wall is its own canvas; every note lives on exactly one wall.
struct NoteWall: Identifiable, Codable, Equatable {
    var id: String
    var title: String
}

struct WallPoint: Codable, Equatable {
    var x: Double
    var y: Double
}

struct WallGroup: Identifiable, Codable, Equatable {
    var id: String
    var title: String
    var tint: NoteTint
    var x: Double
    var y: Double
    var width: Double
    var height: Double
    /// The wall the group frame sits on (nil in files written before walls: the first wall).
    var wallId: String? = nil

    var frame: CGRect { CGRect(x: x, y: y, width: width, height: height) }
}

struct FileAttachmentMeta: Codable, Equatable {
    var storedPath: String
    var originalName: String
    var fileExtension: String
    var byteSize: Int64
    var isImage: Bool
}

struct NoteItem: Identifiable, Equatable {
    var id: URL { url }
    var url: URL
    var fileName: String { url.lastPathComponent }
    var title: String
    var body: String
    var kind: NoteKind
    var tint: NoteTint
    var isPinned: Bool
    var tags: [String]
    var wikiLinks: [String]
    var linkURL: String?
    var attachment: FileAttachmentMeta?
    var openTasks: Int
    var doneTasks: Int
    var modified: Date
}

final class NoteStore: ObservableObject {
    static let shared = NoteStore()

    @Published var notes: [NoteItem] = []
    @Published var wallPositions: [String: WallPoint] = [:]
    @Published var wallLinks: [[String]] = []
    @Published var wallGroups: [WallGroup] = []
    @Published var walls: [NoteWall] = []

    /// `NOT42_DATA_DIR` points the app at another data folder (tests and screenshots never touch the user's notes).
    static let dataRoot: URL = {
        if let custom = ProcessInfo.processInfo.environment["NOT42_DATA_DIR"], !custom.isEmpty {
            return URL(fileURLWithPath: custom, isDirectory: true)
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("NOT42", isDirectory: true)
    }()

    /// The sidebar footer names the folder in words, never as a raw path (the path is in the tooltip).
    static func folderFooterLabel(for url: URL) -> String {
        let name = FileManager.default.displayName(atPath: url.path)
        return name == "Notes" || name.isEmpty ? L("Notes folder · Markdown") : L("“%@” folder · Markdown", name)
    }

    let folderURL: URL = {
        let dir = NoteStore.dataRoot.appendingPathComponent("Notes", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    let filesURL: URL = {
        let dir = NoteStore.dataRoot.appendingPathComponent("Files", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    private struct MetaPrefs: Codable {
        var tints: [String: NoteTint] = [:]
        var kinds: [String: NoteKind] = [:]
        var linkURLs: [String: String] = [:]
        var attachments: [String: FileAttachmentMeta] = [:]
        var pinned: Set<String> = []
        var positions: [String: WallPoint] = [:]
        var links: [[String]] = []
        var groups: [WallGroup] = []
        // Optional so meta files written before walls still decode.
        var walls: [NoteWall]? = nil
        var noteWalls: [String: String]? = nil
        var emptyWallHintShown: Bool? = nil
    }
    private var prefs = MetaPrefs()
    private var prefsURL: URL { folderURL.appendingPathComponent(".not42-meta.json") }

    init() {
        loadPrefs()
        reload()
        if notes.isEmpty { seedWelcome() }
    }

    private func loadPrefs() {
        if let d = try? Data(contentsOf: prefsURL), let p = try? JSONDecoder().decode(MetaPrefs.self, from: d) {
            prefs = p
            wallPositions = p.positions
            wallLinks = p.links
            wallGroups = p.groups
            walls = p.walls ?? []
        }
        if walls.isEmpty {
            walls = [NoteWall(id: "main", title: L("My Wall"))]
        }
    }

    private func savePrefs() {
        prefs.positions = wallPositions
        prefs.links = wallLinks
        prefs.groups = wallGroups
        prefs.walls = walls
        if let d = try? JSONEncoder().encode(prefs) { try? d.write(to: prefsURL, options: .atomic) }
    }

    func reload() {
        let files = (try? FileManager.default.contentsOfDirectory(at: folderURL, includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles])) ?? []
        notes = files.filter { $0.pathExtension.lowercased() == "md" }.compactMap { u in
            guard let text = try? String(contentsOf: u, encoding: .utf8) else { return nil }
            let mod = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date()
            let key = u.lastPathComponent
            let kind = prefs.kinds[key] ?? Self.inferKind(text: text, attachment: prefs.attachments[key], linkURL: prefs.linkURLs[key])
            return Self.parseNote(
                url: u, text: text, modified: mod,
                kind: kind,
                tint: prefs.tints[key] ?? .none,
                isPinned: prefs.pinned.contains(key),
                linkURL: prefs.linkURLs[key],
                attachment: prefs.attachments[key]
            )
        }.sorted {
            if $0.isPinned != $1.isPinned { return $0.isPinned }
            return $0.modified > $1.modified
        }

        var changed = false
        for (idx, n) in notes.enumerated() {
            if wallPositions[n.fileName] == nil {
                let col = idx % 3
                let row = idx / 3
                wallPositions[n.fileName] = WallPoint(x: 64 + Double(col) * 290, y: 84 + Double(row) * 230)
                changed = true
            }
        }
        if changed { savePrefs() }
    }

    static func inferKind(text: String, attachment: FileAttachmentMeta?, linkURL: String?) -> NoteKind {
        if attachment != nil { return .file }
        if let u = linkURL, !u.isEmpty { return .link }
        let lines = text.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
        let taskCount = lines.filter { $0.hasPrefix("- [ ] ") || $0.hasPrefix("- [x] ") || $0.hasPrefix("- [X] ") }.count
        if taskCount >= 2 && lines.count <= taskCount + 4 { return .checklist }
        return .note
    }

    static func parseNote(
        url: URL,
        text: String,
        modified: Date,
        kind: NoteKind = .note,
        tint: NoteTint = .none,
        isPinned: Bool = false,
        linkURL: String? = nil,
        attachment: FileAttachmentMeta? = nil
    ) -> NoteItem {
        var title = url.deletingPathExtension().lastPathComponent
        var titleFromHeading = false
        var tagSet = Set<String>()
        var linkSet = Set<String>()
        var detectedURL = linkURL
        var openT = 0, doneT = 0
        for rawLine in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            // The first heading is the title (even when it equals the file name, a later heading must not replace it).
            if !titleFromHeading, line.hasPrefix("# ") {
                let h = String(line.dropFirst(2)).trimmingCharacters(in: .whitespaces)
                if !h.isEmpty { title = h; titleFromHeading = true }
            }
            if line.hasPrefix("- [ ] ") || line.hasPrefix("* [ ] ") { openT += 1 }
            else if line.hasPrefix("- [x] ") || line.hasPrefix("- [X] ") || line.hasPrefix("* [x] ") { doneT += 1 }
            if detectedURL == nil, (line.hasPrefix("https://") || line.hasPrefix("http://")) {
                detectedURL = line.split(separator: " ").first.map(String.init)
            }
            for word in line.split(separator: " ") where word.hasPrefix("#") && !word.hasPrefix("##") {
                let clean = word.dropFirst().prefix(while: { $0.isLetter || $0.isNumber || $0 == "_" || $0 == "-" })
                if !clean.isEmpty { tagSet.insert(String(clean).lowercased()) }
            }
            var rest = line[...]
            while let s = rest.range(of: "[[") {
                let after = rest[s.upperBound...]
                if let e = after.range(of: "]]") {
                    let target = String(after[..<e.lowerBound]).trimmingCharacters(in: .whitespaces)
                    if !target.isEmpty { linkSet.insert(target) }
                    rest = after[e.upperBound...]
                } else { break }
            }
        }
        return NoteItem(
            url: url, title: title, body: text, kind: kind, tint: tint, isPinned: isPinned,
            tags: tagSet.sorted(), wikiLinks: linkSet.sorted(),
            linkURL: detectedURL, attachment: attachment,
            openTasks: openT, doneTasks: doneT, modified: modified
        )
    }

    // MARK: Walls

    var defaultWallId: String { walls.first?.id ?? "main" }

    func wallId(of note: NoteItem) -> String {
        let id = prefs.noteWalls?[note.fileName] ?? defaultWallId
        return walls.contains(where: { $0.id == id }) ? id : defaultWallId
    }

    func notes(onWall id: String) -> [NoteItem] { notes.filter { wallId(of: $0) == id } }

    func groups(onWall id: String) -> [WallGroup] {
        wallGroups.filter { g in
            let gid = g.wallId ?? defaultWallId
            return (walls.contains(where: { $0.id == gid }) ? gid : defaultWallId) == id
        }
    }

    @discardableResult
    func createWall(title: String) -> NoteWall {
        let w = NoteWall(id: UUID().uuidString, title: title)
        walls.append(w)
        savePrefs()
        return w
    }

    func renameWall(id: String, title: String) {
        let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty, let idx = walls.firstIndex(where: { $0.id == id }) else { return }
        walls[idx].title = clean
        savePrefs()
    }

    /// Removes a wall. Its notes move to the first remaining wall; its group frames go (notes are never deleted here).
    func deleteWall(id: String) {
        guard walls.count > 1, let idx = walls.firstIndex(where: { $0.id == id }) else { return }
        let moved = notes(onWall: id)
        walls.remove(at: idx)
        wallGroups.removeAll { ($0.wallId ?? "") == id }
        var map = prefs.noteWalls ?? [:]
        for n in moved { map[n.fileName] = defaultWallId }
        prefs.noteWalls = map
        savePrefs()
        reload()
    }

    func moveNote(_ note: NoteItem, toWall id: String) {
        var map = prefs.noteWalls ?? [:]
        map[note.fileName] = id
        prefs.noteWalls = map
        savePrefs()
        objectWillChange.send()
    }

    /// The empty-wall hint is shown once per data folder.
    var emptyWallHintShown: Bool {
        get { prefs.emptyWallHintShown ?? false }
        set { prefs.emptyWallHintShown = newValue; savePrefs() }
    }

    @discardableResult
    func createNote(
        title: String = L("New Note"),
        body: String? = nil,
        kind: NoteKind = .note,
        tint: NoteTint = .none,
        linkURL: String? = nil,
        attachment: FileAttachmentMeta? = nil,
        at point: WallPoint? = nil,
        wall: String? = nil
    ) -> NoteItem {
        let stem = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == " " }.replacingOccurrences(of: " ", with: "-")
        let suffix = "\(Int(Date().timeIntervalSince1970))-\(Int.random(in: 100...999))"
        let url = folderURL.appendingPathComponent((stem.isEmpty ? "note" : String(stem.prefix(32))) + "-\(suffix).md")
        let defaultBody: String = {
            switch kind {
            case .note: return "# \(title)\n\n"
            case .checklist: return "# \(title)\n\n- [ ] \(L("First task"))\n- [ ] \(L("Second task"))\n"
            case .sticky: return "# \(title)\n\n"
            case .link: return "# \(title)\n\n\(linkURL ?? "https://")\n\n"
            case .file: return "# \(title)\n\n\(attachment?.originalName ?? title)\n"
            }
        }()
        let content = body ?? defaultBody
        try? content.write(to: url, atomically: true, encoding: .utf8)
        let k = url.lastPathComponent
        prefs.tints[k] = tint
        prefs.kinds[k] = kind
        var map = prefs.noteWalls ?? [:]
        map[k] = wall ?? defaultWallId
        prefs.noteWalls = map
        if let lu = linkURL, !lu.isEmpty { prefs.linkURLs[k] = lu }
        if let att = attachment { prefs.attachments[k] = att }
        if let pt = point {
            wallPositions[k] = pt
        } else {
            let idx = notes.count
            wallPositions[k] = WallPoint(x: 64 + Double(idx % 3) * 290, y: 84 + Double(idx / 3) * 230)
        }
        savePrefs()
        reload()
        return notes.first(where: { $0.url == url }) ?? Self.parseNote(url: url, text: content, modified: Date(), kind: kind, tint: tint, linkURL: linkURL, attachment: attachment)
    }

    /// Imports ANY file from disk (PDF, PNG/JPG/WebP, MP4, ZIP, DOCX, CAD, code, binary, anything!) into NOT42/Files
    @discardableResult
    func attachAnyFile(from sourceURL: URL, at point: WallPoint? = nil, wall: String? = nil) -> NoteItem? {
        let accessed = sourceURL.startAccessingSecurityScopedResource()
        defer { if accessed { sourceURL.stopAccessingSecurityScopedResource() } }
        guard FileManager.default.fileExists(atPath: sourceURL.path) else { return nil }

        let origName = sourceURL.lastPathComponent
        let ext = sourceURL.pathExtension.lowercased()
        let uniqueName = "\(UUID().uuidString.prefix(8))-\(origName)"
        let destURL = filesURL.appendingPathComponent(uniqueName)
        do {
            try FileManager.default.copyItem(at: sourceURL, to: destURL)
        } catch {
            // Fallback: reference original path directly if copy fails (e.g. huge media)
        }
        let finalURL = FileManager.default.fileExists(atPath: destURL.path) ? destURL : sourceURL
        let attrs = (try? FileManager.default.attributesOfItem(atPath: finalURL.path)) ?? [:]
        let size = (attrs[.size] as? NSNumber)?.int64Value ?? 0
        let imageExts: Set<String> = ["png", "jpg", "jpeg", "webp", "heic", "gif", "tiff", "tif", "bmp"]
        let meta = FileAttachmentMeta(
            storedPath: finalURL.path,
            originalName: origName,
            fileExtension: ext.isEmpty ? "FILE" : ext.uppercased(),
            byteSize: size,
            isImage: imageExts.contains(ext)
        )
        let title = sourceURL.deletingPathExtension().lastPathComponent
        return createNote(
            title: title.isEmpty ? origName : title,
            body: "# \(origName)\n\n`\(origName)` (\(ByteCountFormatter.string(fromByteCount: size, countStyle: .file)))\n",
            kind: .file,
            tint: .none,
            attachment: meta,
            at: point,
            wall: wall
        )
    }

    /// Imported attachments live next to the notes, so relative links (`attachments/x.png`) work in other editors too.
    var attachmentsURL: URL { folderURL.appendingPathComponent("attachments", isDirectory: true) }

    /// A file name in the notes folder that is not taken yet: "Stem.md", "Stem 2.md", …
    func freeNoteURL(stem: String) -> URL {
        let bad = CharacterSet(charactersIn: "/:\\?%*|\"<>\n\r\t")
        var clean = stem.components(separatedBy: bad).joined(separator: "-").trimmingCharacters(in: .whitespaces)
        if clean.isEmpty || clean.hasPrefix(".") { clean = "Note" + clean }
        clean = String(clean.prefix(80))
        var url = folderURL.appendingPathComponent(clean + ".md")
        var n = 2
        while FileManager.default.fileExists(atPath: url.path) {
            url = folderURL.appendingPathComponent("\(clean) \(n).md")
            n += 1
        }
        return url
    }

    /// Writes imported notes (already converted to Markdown) and places them on a wall in a grid.
    @discardableResult
    func addImported(_ items: [(stem: String, body: String, modified: Date?)], wall: String?) -> [URL] {
        var urls: [URL] = []
        let wallId = wall ?? defaultWallId
        var map = prefs.noteWalls ?? [:]
        let start = notes(onWall: wallId).count
        for (i, it) in items.enumerated() {
            let url = freeNoteURL(stem: it.stem)
            guard (try? it.body.write(to: url, atomically: true, encoding: .utf8)) != nil else { continue }
            if let m = it.modified { try? FileManager.default.setAttributes([.modificationDate: m], ofItemAtPath: url.path) }
            let k = url.lastPathComponent
            map[k] = wallId
            let idx = start + i
            wallPositions[k] = WallPoint(x: 64 + Double(idx % 4) * 290, y: 84 + Double(idx / 4) * 230)
            urls.append(url)
        }
        prefs.noteWalls = map
        savePrefs()
        reload()
        return urls
    }

    /// The wall a note file is on (by file name), for exports.
    func wallId(ofFile name: String) -> String {
        let id = prefs.noteWalls?[name] ?? defaultWallId
        return walls.contains(where: { $0.id == id }) ? id : defaultWallId
    }

    func save(url: URL, newText: String) {
        try? newText.write(to: url, atomically: true, encoding: .utf8)
        let key = url.lastPathComponent
        let kind = prefs.kinds[key] ?? Self.inferKind(text: newText, attachment: prefs.attachments[key], linkURL: prefs.linkURLs[key])
        let updated = Self.parseNote(
            url: url, text: newText, modified: Date(),
            kind: kind,
            tint: prefs.tints[key] ?? .none,
            isPinned: prefs.pinned.contains(key),
            linkURL: prefs.linkURLs[key],
            attachment: prefs.attachments[key]
        )
        if let idx = notes.firstIndex(where: { $0.url == url }) {
            notes[idx] = updated
        } else {
            reload()
        }
    }

    func setPosition(_ pt: WallPoint, for note: NoteItem) {
        wallPositions[note.fileName] = pt
        savePrefs()
    }

    func setKind(_ note: NoteItem, kind: NoteKind) {
        prefs.kinds[note.fileName] = kind
        savePrefs()
        reload()
    }

    func appendTask(to note: NoteItem, text: String) {
        let clean = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !clean.isEmpty else { return }
        let updated = note.body.trimmingCharacters(in: .newlines) + "\n- [ ] \(clean)\n"
        save(url: note.url, newText: updated)
    }

    func connect(_ a: NoteItem, to b: NoteItem) {
        guard a.fileName != b.fileName else { return }
        let pair = [a.fileName, b.fileName].sorted()
        if let existing = wallLinks.firstIndex(of: pair) {
            wallLinks.remove(at: existing)
            savePrefs()
            return
        }
        wallLinks.append(pair)
        savePrefs()
        if !a.body.contains("[[\(b.title)]]") {
            save(url: a.url, newText: a.body.trimmingCharacters(in: .whitespacesAndNewlines) + "\n\n\(L("See")) [[\(b.title)]]\n")
        }
    }

    // MARK: - Wall groups (frames with a label on the canvas)

    @discardableResult
    func createGroup(title: String = L("New Group"), tint: NoteTint = .sky, at point: WallPoint, size: CGSize = CGSize(width: 620, height: 360), wall: String? = nil) -> WallGroup {
        let g = WallGroup(id: UUID().uuidString, title: title, tint: tint, x: point.x, y: point.y, width: size.width, height: size.height,
                          wallId: wall ?? defaultWallId)
        wallGroups.append(g)
        savePrefs()
        return g
    }

    func moveGroup(id: String, delta: CGSize) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        let oldFrame = wallGroups[idx].frame
        let wall = wallGroups[idx].wallId ?? defaultWallId
        wallGroups[idx].x += delta.width
        wallGroups[idx].y += delta.height
        // Move every note on the same wall whose anchor lies inside this group.
        for n in notes(onWall: wall) {
            if let pos = wallPositions[n.fileName] {
                let cardCenter = CGPoint(x: pos.x + 125, y: pos.y + 70)
                if oldFrame.contains(cardCenter) {
                    wallPositions[n.fileName] = WallPoint(x: pos.x + delta.width, y: pos.y + delta.height)
                }
            }
        }
        savePrefs()
    }

    func resizeGroup(id: String, newWidth: Double, newHeight: Double) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        wallGroups[idx].width = max(280, newWidth)
        wallGroups[idx].height = max(200, newHeight)
        savePrefs()
    }

    func renameGroup(id: String, title: String) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        let clean = title.trimmingCharacters(in: .whitespacesAndNewlines)
        if !clean.isEmpty { wallGroups[idx].title = clean }
        savePrefs()
    }

    func setGroupTint(id: String, tint: NoteTint) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        wallGroups[idx].tint = tint
        savePrefs()
    }

    func deleteGroup(id: String) {
        wallGroups.removeAll { $0.id == id }
        savePrefs()
    }

    func notes(in group: WallGroup) -> [NoteItem] {
        let rect = group.frame
        return notes(onWall: group.wallId ?? defaultWallId).filter { n in
            guard let pos = wallPositions[n.fileName] else { return false }
            return rect.contains(CGPoint(x: pos.x + 125, y: pos.y + 70))
        }
    }

    func arrangeWall() {
        for (idx, n) in notes.enumerated() {
            wallPositions[n.fileName] = WallPoint(x: 64 + Double(idx % 3) * 290, y: 84 + Double(idx / 3) * 230)
        }
        savePrefs()
    }

    func togglePin(_ note: NoteItem) {
        let k = note.fileName
        if prefs.pinned.contains(k) { prefs.pinned.remove(k) } else { prefs.pinned.insert(k) }
        savePrefs(); reload()
    }

    /// Colours and pins that came with imported notes.
    func mark(_ items: [(url: URL, tint: NoteTint, pinned: Bool)]) {
        let marked = items.filter { $0.tint != .none || $0.pinned }
        guard !marked.isEmpty else { return }
        for it in marked {
            if it.tint != .none { prefs.tints[it.url.lastPathComponent] = it.tint }
            if it.pinned { prefs.pinned.insert(it.url.lastPathComponent) }
        }
        savePrefs(); reload()
    }

    func setTint(_ note: NoteItem, tint: NoteTint) {
        prefs.tints[note.fileName] = tint
        savePrefs(); reload()
    }

    func toggleTaskLine(in note: NoteItem, lineIndex: Int) {
        var lines = note.body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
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

    func delete(_ note: NoteItem) {
        let k = note.fileName
        if let att = prefs.attachments[k], att.storedPath.hasPrefix(filesURL.path) {
            try? FileManager.default.removeItem(atPath: att.storedPath)
        }
        wallPositions.removeValue(forKey: k)
        wallLinks.removeAll { $0.contains(k) }
        prefs.tints.removeValue(forKey: k)
        prefs.kinds.removeValue(forKey: k)
        prefs.linkURLs.removeValue(forKey: k)
        prefs.attachments.removeValue(forKey: k)
        prefs.pinned.remove(k)
        prefs.noteWalls?.removeValue(forKey: k)
        savePrefs()
        try? FileManager.default.removeItem(at: note.url)
        reload()
    }

    func allTags() -> [String] { Array(Set(notes.flatMap(\.tags))).sorted() }

    private func seedWelcome() {
        createGroup(title: L("Getting Started"), tint: .amber, at: WallPoint(x: 40, y: 36), size: CGSize(width: 620, height: 340))

        let n1 = createNote(title: L("Try NOT42"), body: """
        # \(L("Try NOT42"))

        - [x] \(L("Open the wall"))
        - [ ] \(L("Double-click a card to edit it"))
        - [ ] \(L("Drag from a card's edge to link it"))
        - [ ] \(L("Press ⌥⌘G to group cards")) #off42
        """, kind: .checklist, tint: .amber, at: WallPoint(x: 68, y: 92))

        let n2 = createNote(title: L("Ideas"), body: """
        # \(L("Ideas"))

        \(L("Drop any file from Finder onto the wall: PDFs, photos, videos, archives.")) #ideas
        """, kind: .sticky, tint: .sky, at: WallPoint(x: 372, y: 96))

        let n3 = createNote(title: "OFF42", body: """
        # OFF42

        https://com.off42.cc

        \(L("Calls without installing anything, right in the browser.")) #off42
        """, kind: .link, tint: .mint, linkURL: "https://com.off42.cc", at: WallPoint(x: 710, y: 92))

        connect(n1, to: n2)
        connect(n2, to: n3)
    }
}

// MARK: - Sidebar Filter Selection

enum SidebarFilter: Hashable {
    case all
    case recent
    case kind(NoteKind)
    case wall(String)
    case tag(String)
}

enum NotViewStyle: String, CaseIterable {
    case wall, list

    var title: String { self == .wall ? L("Wall") : L("List") }
}

/// Menu commands (File, Edit and View menus) reach the SwiftUI root through this notification.
enum NotCommand: String {
    case newCard, newWall, newGroup, deleteCard, showWall, showList, zoomIn, zoomOut, actualSize
    static let notification = Notification.Name("NOT42.command")
}

private struct CardSizeKey: PreferenceKey {
    static var defaultValue: [String: CGSize] = [:]
    static func reduce(value: inout [String: CGSize], nextValue: () -> [String: CGSize]) {
        value.merge(nextValue()) { $1 }
    }
}

// MARK: - SwiftUI Root View (walls in the sidebar, the wall as the stage)

struct NotRootView: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var store = NoteStore.shared
    @State private var sidebarFilter: SidebarFilter = .wall(NoteStore.shared.defaultWallId)
    @State private var currentWallId: String = NoteStore.shared.defaultWallId
    @State private var selectedNoteURL: URL? = nil
    @State private var searchText = ""
    @State private var viewStyle: NotViewStyle = .wall
    @State private var editorMode: Int = 0 // 0 = Edit, 1 = Preview
    @State private var editingText = ""
    @State private var connectMode = false
    @State private var connectSource: NoteItem? = nil

    // Editing and selection on the wall
    @State private var editingNoteURL: URL? = nil
    @State private var selectedCards: Set<URL> = []
    @State private var editingGroupId: String? = nil
    @State private var cardSizes: [String: CGSize] = [:]
    @State private var linkDragFrom: String? = nil
    @State private var linkDragPoint: CGPoint? = nil
    @State private var hoverPoint: CGPoint? = nil
    @State private var emptyHintVisible = false

    // Canvas viewport
    @State private var pan: CGSize = .zero
    @State private var panDrag: CGSize = .zero
    @State private var zoom: CGFloat = 1.0
    @State private var viewportSize: CGSize = CGSize(width: 1000, height: 700)
    @State private var eventMonitor: Any? = nil
    @State private var isDropTargeted = false

    // Link creation sheet
    @State private var showLinkSheet = false
    @State private var draftLinkTitle = ""
    @State private var draftLinkURL = "https://"

    // Wall rename
    @State private var renamingWallId: String? = nil
    @State private var draftWallTitle = ""

    private let accent = Color(red: 0.85, green: 0.47, blue: 0.02)
    private let minZoom: CGFloat = 0.35
    private let maxZoom: CGFloat = 2.20

    private func matchesSearch(_ n: NoteItem) -> Bool {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return q.isEmpty || n.title.lowercased().contains(q) || n.body.lowercased().contains(q)
            || (n.attachment?.originalName.lowercased().contains(q) ?? false)
    }

    /// Notes of the list view (sidebar filter + search).
    var filteredNotes: [NoteItem] {
        let base: [NoteItem] = {
            switch sidebarFilter {
            case .all: return store.notes
            case .recent: return Array(store.notes.sorted { $0.modified > $1.modified }.prefix(20))
            case .kind(let k): return store.notes.filter { $0.kind == k }
            case .wall(let id): return store.notes(onWall: id)
            case .tag(let t): return store.notes.filter { $0.tags.contains(t) }
            }
        }()
        return base.filter(matchesSearch)
    }

    /// Cards of the current wall (search dims nothing; it filters).
    var wallNotes: [NoteItem] { store.notes(onWall: currentWallId).filter(matchesSearch) }
    var wallGroups: [WallGroup] { store.groups(onWall: currentWallId) }
    var currentWall: NoteWall? { store.walls.first { $0.id == currentWallId } }

    var currentNote: NoteItem? {
        store.notes.first(where: { $0.url == selectedNoteURL }) ?? filteredNotes.first
    }

    /// File ▸ Export Note acts on the card being edited or the single selected card (the open note in the list).
    private func publishSelection() {
        NotSelection.wallId = currentWallId
        if let e = editingNoteURL { NotSelection.noteURL = e }
        else if selectedCards.count == 1 { NotSelection.noteURL = selectedCards.first }
        else if viewStyle == .list { NotSelection.noteURL = currentNote?.url }
        else { NotSelection.noteURL = nil }
    }

    private var effectivePan: CGSize {
        CGSize(width: pan.width + panDrag.width, height: pan.height + panDrag.height)
    }

    private func viewportCenterWorld() -> WallPoint {
        WallPoint(
            x: Double((viewportSize.width * 0.5 - pan.width) / zoom) - 130,
            y: Double((viewportSize.height * 0.5 - pan.height) / zoom) - 80
        )
    }

    /// Where a new card goes: under the pointer when it is over the wall, else the middle of the view.
    private func newCardPoint() -> WallPoint {
        if let p = hoverPoint {
            return WallPoint(x: Double((p.x - pan.width) / zoom) - 20, y: Double((p.y - pan.height) / zoom) - 20)
        }
        return viewportCenterWorld()
    }

    private func applyZoom(factor: CGFloat, anchor: CGPoint) {
        let nextZoom = min(maxZoom, max(minZoom, zoom * factor))
        let ratio = nextZoom / zoom
        guard abs(ratio - 1.0) > 0.0001 else { return }
        pan = CGSize(
            width: anchor.x - (anchor.x - pan.width) * ratio,
            height: anchor.y - (anchor.y - pan.height) * ratio
        )
        zoom = nextZoom
    }

    private func resetViewport() {
        withAnimation(.easeOut(duration: 0.2)) {
            zoom = 1.0
            pan = .zero
        }
    }

    private func cardSize(_ fileName: String) -> CGSize { cardSizes[fileName] ?? CGSize(width: 268, height: 150) }

    private func cardFrame(_ n: NoteItem) -> CGRect {
        let p = store.wallPositions[n.fileName] ?? WallPoint(x: 64, y: 84)
        return CGRect(origin: CGPoint(x: p.x, y: p.y), size: cardSize(n.fileName))
    }

    private var navTitle: String {
        if viewStyle == .wall { return currentWall?.title ?? "NOT42" }
        switch sidebarFilter {
        case .all: return L("All Notes")
        case .recent: return L("Recent")
        case .kind(let k): return k == .checklist ? L("Checklists") : k.label
        case .wall(let id): return store.walls.first { $0.id == id }?.title ?? "NOT42"
        case .tag(let t): return "#\(t)"
        }
    }

    private var navSubtitle: String {
        if viewStyle == .wall { return L("Wall · %d cards", store.notes(onWall: currentWallId).count) }
        return L("%d notes", filteredNotes.count)
    }

    var body: some View {
        NavigationSplitView {
            sidebar
                .navigationSplitViewColumnWidth(min: 200, ideal: 230, max: 280)
        } detail: {
            Group {
                if viewStyle == .wall {
                    wallCanvasView
                } else {
                    listWorkspaceView
                }
            }
            .navigationTitle(navTitle)
            .navigationSubtitle(navSubtitle)
        }
        .searchable(text: $searchText, placement: .toolbar, prompt: L("Search Notes"))
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker(L("View"), selection: $viewStyle) {
                    ForEach(NotViewStyle.allCases, id: \.self) { s in
                        Text(s.title).tag(s)
                    }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .frame(width: 150)
                .help(L("Wall or list (⌘1, ⌘2)"))
            }
        }
        .onChange(of: viewStyle) { _, style in
            endEditing()
            if style == .wall, case .wall = sidebarFilter {} else if style == .wall {
                sidebarFilter = .wall(currentWallId)
            }
        }
        .onChange(of: sidebarFilter) { _, newFilter in
            endEditing()
            selectedCards = []
            if case .wall(let id) = newFilter {
                if id != currentWallId {
                    currentWallId = id
                    pan = .zero
                    zoom = 1
                }
            } else if viewStyle == .wall {
                viewStyle = .list
            }
        }
        .sheet(isPresented: $showLinkSheet) { linkSheet }
        .alert(L("Rename Wall"), isPresented: Binding(get: { renamingWallId != nil }, set: { if !$0 { renamingWallId = nil } })) {
            TextField(L("Name"), text: $draftWallTitle)
            Button(L("Cancel"), role: .cancel) { renamingWallId = nil }
            Button(L("Rename")) {
                if let id = renamingWallId { store.renameWall(id: id, title: draftWallTitle) }
                renamingWallId = nil
            }
        }
        .onReceive(NotificationCenter.default.publisher(for: NotCommand.notification)) { n in
            if let raw = n.object as? String, let cmd = NotCommand(rawValue: raw) { perform(cmd) }
        }
        .onChange(of: editingNoteURL) { _, _ in publishSelection() }
        .onChange(of: selectedCards) { _, _ in publishSelection() }
        .onChange(of: selectedNoteURL) { _, _ in publishSelection() }
        .onChange(of: currentWallId) { _, _ in publishSelection() }
        .onChange(of: viewStyle) { _, _ in publishSelection() }
        .onAppear {
            if selectedNoteURL == nil, let first = store.notes.first {
                selectedNoteURL = first.url
                editingText = first.body
            }
            installCanvasEventMonitor()
            // K42_NOT42_LIST=1 (screenshots): open the list view.
            if ProcessInfo.processInfo.environment["K42_NOT42_LIST"] == "1" { viewStyle = .list }
            // K42_NOT42_EDIT=1 (screenshots): start editing the first card of the wall in place.
            if ProcessInfo.processInfo.environment["K42_NOT42_EDIT"] == "1", let first = wallNotes.first {
                DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) { editingNoteURL = first.url; selectedCards = [first.url] }
            }
        }
        .onDisappear {
            if let m = eventMonitor {
                NSEvent.removeMonitor(m)
                eventMonitor = nil
            }
        }
    }

    // MARK: Sidebar

    private func sidebarRow(_ title: String, icon: String, count: Int? = nil) -> some View {
        HStack(spacing: 8) {
            AppleIconView(icon, side: 16)
                .foregroundStyle(.secondary)
            Text(title).lineLimit(1)
            Spacer(minLength: 4)
            if let count {
                Text("\(count)")
                    .font(.system(size: 11).monospacedDigit())
                    .foregroundStyle(.secondary)
            }
        }
    }

    private var sidebar: some View {
        List(selection: $sidebarFilter) {
            Section {
                sidebarRow(L("All Notes"), icon: "notes", count: store.notes.count)
                    .tag(SidebarFilter.all)
                sidebarRow(L("Recent"), icon: "history")
                    .tag(SidebarFilter.recent)
                sidebarRow(L("Checklists"), icon: "checkCircle", count: store.notes.filter { $0.kind == .checklist }.count)
                    .tag(SidebarFilter.kind(.checklist))
            }
            Section(L("Walls")) {
                ForEach(store.walls) { w in
                    sidebarRow(w.title, icon: "frame", count: store.notes(onWall: w.id).count)
                        .tag(SidebarFilter.wall(w.id))
                        .contextMenu {
                            Button(L("Rename…")) { draftWallTitle = w.title; renamingWallId = w.id }
                            Button(L("Delete Wall"), role: .destructive) {
                                store.deleteWall(id: w.id)
                                if currentWallId == w.id {
                                    currentWallId = store.defaultWallId
                                    sidebarFilter = .wall(currentWallId)
                                }
                            }
                            .disabled(store.walls.count < 2)
                        }
                }
                Button { perform(.newWall) } label: {
                    HStack(spacing: 8) {
                        AppleIconView("plus", side: 16)
                        Text(L("New Wall"))
                    }
                    .foregroundStyle(.secondary)
                }
                .buttonStyle(.plain)
                .help(L("New Wall (⇧⌘N)"))
            }
            if !store.allTags().isEmpty {
                Section(L("Tags")) {
                    ForEach(store.allTags(), id: \.self) { tag in
                        Text("#\(tag)")
                            .foregroundStyle(accent)
                            .tag(SidebarFilter.tag(tag))
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .safeAreaInset(edge: .bottom) {
            VStack(spacing: 0) {
                Divider()
                OFF42AccountSidebarFooter()
                Divider()
                Button {
                    NSWorkspace.shared.activateFileViewerSelecting([store.folderURL])
                } label: {
                    HStack(spacing: 6) {
                        AppleIconView("folder", side: 14)
                        Text(NoteStore.folderFooterLabel(for: store.folderURL))
                            .font(.caption)
                            .lineLimit(1)
                            .truncationMode(.middle)
                        Spacer()
                    }
                    .padding(.horizontal, 12)
                    .padding(.vertical, 8)
                }
                .buttonStyle(.plain)
                .foregroundStyle(.secondary)
                .help(L("Show the notes folder in Finder") + "\n" + (store.folderURL.path as NSString).abbreviatingWithTildeInPath)
                .accessibilityLabel(L("Show the notes folder in Finder"))
            }
            .background(.ultraThinMaterial)
        }
    }

    private var linkSheet: some View {
        VStack(alignment: .leading, spacing: 12) {
            Text(L("Add Link")).font(.headline)
            VStack(alignment: .leading, spacing: 4) {
                Text(L("Title")).font(.caption).foregroundStyle(.secondary)
                TextField("", text: $draftLinkTitle).textFieldStyle(.roundedBorder)
            }
            VStack(alignment: .leading, spacing: 4) {
                Text(L("Address")).font(.caption).foregroundStyle(.secondary)
                TextField("https://example.com", text: $draftLinkURL).textFieldStyle(.roundedBorder)
            }
            HStack {
                Spacer()
                Button(L("Cancel")) { showLinkSheet = false }
                    .keyboardShortcut(.cancelAction)
                Button(L("Add")) {
                    let u = draftLinkURL.trimmingCharacters(in: .whitespacesAndNewlines)
                    let t = draftLinkTitle.trimmingCharacters(in: .whitespacesAndNewlines)
                    let fallbackTitle = URL(string: u)?.host ?? L("Link")
                    let n = store.createNote(
                        title: t.isEmpty ? fallbackTitle : t,
                        kind: .link,
                        tint: .sky,
                        linkURL: u,
                        at: viewportCenterWorld(),
                        wall: currentWallId
                    )
                    selectedNoteURL = n.url
                    editingText = n.body
                    showLinkSheet = false
                }
                .keyboardShortcut(.defaultAction)
                .buttonStyle(.borderedProminent)
                .disabled(draftLinkURL.trimmingCharacters(in: .whitespacesAndNewlines).count < 8)
            }
        }
        .padding(20)
        .frame(width: 360)
    }

    // MARK: Commands

    private func perform(_ cmd: NotCommand) {
        switch cmd {
        case .newCard:
            if viewStyle == .wall {
                addCard(.note, at: newCardPoint())
            } else {
                let n = store.createNote(kind: .note, tint: .none, at: viewportCenterWorld(), wall: currentWallId)
                selectedNoteURL = n.url
                editingText = n.body
                editorMode = 0
            }
        case .newWall:
            let w = store.createWall(title: L("Wall %d", store.walls.count + 1))
            viewStyle = .wall
            sidebarFilter = .wall(w.id)
            draftWallTitle = w.title
            renamingWallId = w.id
        case .newGroup:
            guard viewStyle == .wall else { return }
            addGroupAroundSelection()
        case .deleteCard:
            if viewStyle == .wall {
                for n in store.notes where selectedCards.contains(n.url) { store.delete(n) }
                selectedCards = []
            } else if let n = currentNote {
                store.delete(n)
                selectedNoteURL = store.notes.first?.url
                editingText = store.notes.first?.body ?? ""
            }
        case .showWall: viewStyle = .wall
        case .showList: viewStyle = .list
        case .zoomIn: applyZoom(factor: 1.18, anchor: CGPoint(x: viewportSize.width * 0.5, y: viewportSize.height * 0.5))
        case .zoomOut: applyZoom(factor: 0.85, anchor: CGPoint(x: viewportSize.width * 0.5, y: viewportSize.height * 0.5))
        case .actualSize: resetViewport()
        }
    }

    /// Creates a card on the current wall and starts editing it in place.
    private func addCard(_ kind: NoteKind, at point: WallPoint? = nil) {
        let tints: [NoteTint] = [.amber, .sky, .mint, .lavender, .rose]
        let (title, tint): (String, NoteTint) = {
            switch kind {
            case .checklist: return (L("Tasks"), .amber)
            case .sticky: return (L("Idea"), tints[store.notes.count % tints.count])
            default: return (L("New Note"), .none)
            }
        }()
        let n = store.createNote(title: title, kind: kind, tint: tint, at: point ?? viewportCenterWorld(), wall: currentWallId)
        selectedNoteURL = n.url
        editingText = n.body
        selectedCards = [n.url]
        editingNoteURL = n.url
    }

    /// ⌥⌘G: a frame around the selected cards (or an empty frame under the pointer); its name is typed at once.
    private func addGroupAroundSelection() {
        let tints: [NoteTint] = [.sky, .amber, .mint, .lavender, .rose]
        let tint = tints[store.wallGroups.count % tints.count]
        let title = L("Group %d", wallGroups.count + 1)
        let chosen = wallNotes.filter { selectedCards.contains($0.url) }
        let g: WallGroup
        if !chosen.isEmpty {
            let bounds = chosen.map(cardFrame).reduce(CGRect.null) { $0.union($1) }
            g = store.createGroup(title: title, tint: tint,
                                  at: WallPoint(x: bounds.minX - 24, y: bounds.minY - 52),
                                  size: CGSize(width: bounds.width + 48, height: bounds.height + 76),
                                  wall: currentWallId)
        } else {
            let c = newCardPoint()
            g = store.createGroup(title: title, tint: tint, at: WallPoint(x: c.x, y: c.y),
                                  size: CGSize(width: 520, height: 320), wall: currentWallId)
        }
        endEditing()
        editingGroupId = g.id
    }

    private func endEditing() {
        editingNoteURL = nil
        NSApp.keyWindow?.makeFirstResponder(nil)
    }

    /// Trackpad scroll pans and pinch / ⌘-scroll zooms the wall.
    private func installCanvasEventMonitor() {
        guard eventMonitor == nil else { return }
        eventMonitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .magnify]) { event in
            guard viewStyle == .wall, !showLinkSheet,
                  let win = event.window, win.sheetParent == nil, win.attachedSheet == nil else { return event }
            let locInWin = event.locationInWindow
            let wallOriginX = max(0, win.contentLayoutRect.width - viewportSize.width)
            // Ignore scroll events over the left sidebar so sidebar still scrolls normally
            guard locInWin.x > wallOriginX else { return event }
            // A card being edited scrolls its own text.
            if editingNoteURL != nil, let tv = win.firstResponder as? NSTextView, !tv.isFieldEditor,
               let hit = win.contentView?.hitTest(locInWin), hit === tv || hit.isDescendant(of: tv) {
                return event
            }

            let anchor = CGPoint(
                x: max(0, locInWin.x - wallOriginX),
                y: max(0, win.contentLayoutRect.height - locInWin.y)
            )

            if event.type == .magnify {
                let factor = max(0.75, min(1.35, 1.0 + event.magnification))
                applyZoom(factor: factor, anchor: anchor)
                return nil
            }

            if event.type == .scrollWheel {
                if event.modifierFlags.contains(.command) || event.modifierFlags.contains(.control) {
                    let dy = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 8
                    let factor = exp(dy * 0.0045)
                    applyZoom(factor: factor, anchor: anchor)
                    return nil
                } else {
                    let dx = event.hasPreciseScrollingDeltas ? event.scrollingDeltaX : event.scrollingDeltaX * 14
                    let dy = event.hasPreciseScrollingDeltas ? event.scrollingDeltaY : event.scrollingDeltaY * 14
                    pan = CGSize(width: pan.width + dx, height: pan.height + dy)
                    return nil
                }
            }
            return event
        }
    }

    private func pickAnyFileAndAttach() {
        let panel = NSOpenPanel()
        panel.title = L("Add Files to the Wall")
        panel.prompt = L("Add")
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        // Intentionally no allowedContentTypes: any file is supported.
        if panel.runModal() == .OK {
            var base = viewportCenterWorld()
            for url in panel.urls {
                if let n = store.attachAnyFile(from: url, at: base, wall: currentWallId) {
                    selectedNoteURL = n.url
                    editingText = n.body
                    base.x += 36
                    base.y += 28
                }
            }
        }
    }

    // MARK: - 1. The wall (infinite canvas)

    private func dotsBackground(_ currentPan: CGSize) -> some View {
        Canvas { ctx, size in
            let rawStep = 24.0 * zoom
            let step = rawStep < 12 ? rawStep * 2 : rawStep
            let dotSize: CGFloat = zoom < 0.65 ? 1.5 : 2.0
            let dotColor = scheme == .dark ? Color.white.opacity(0.10) : Color.black.opacity(0.10)

            let offsetX = currentPan.width.truncatingRemainder(dividingBy: step)
            let offsetY = currentPan.height.truncatingRemainder(dividingBy: step)
            let startX = offsetX < 0 ? offsetX + step : offsetX
            let startY = offsetY < 0 ? offsetY + step : offsetY

            var y = startY
            while y < size.height {
                var x = startX
                while x < size.width {
                    ctx.fill(
                        Path(ellipseIn: CGRect(x: x - dotSize * 0.5, y: y - dotSize * 0.5, width: dotSize, height: dotSize)),
                        with: .color(dotColor)
                    )
                    x += step
                }
                y += step
            }
        }
        .background(scheme == .dark ? Color(red: 0.08, green: 0.09, blue: 0.11) : Color(red: 0.965, green: 0.957, blue: 0.937))
        .contentShape(Rectangle())
        .gesture(
            DragGesture(minimumDistance: 3)
                .onChanged { val in panDrag = val.translation }
                .onEnded { val in
                    pan = CGSize(width: pan.width + val.translation.width, height: pan.height + val.translation.height)
                    panDrag = .zero
                }
        )
        .onTapGesture(count: 2) { loc in
            let wx = Double((loc.x - currentPan.width) / zoom) - 112
            let wy = Double((loc.y - currentPan.height) / zoom) - 40
            addCard(.sticky, at: WallPoint(x: wx, y: wy))
        }
        .onTapGesture(count: 1) {
            endEditing()
            selectedCards = []
            editingGroupId = nil
        }
    }

    private var worldLayer: some View {
        ZStack(alignment: .topLeading) {
            ForEach(wallGroups) { group in
                WallGroupView(
                    group: group,
                    zoom: zoom,
                    count: store.notes(in: group).count,
                    startEditing: editingGroupId == group.id,
                    onMoveEnd: { delta in store.moveGroup(id: group.id, delta: delta) },
                    onResizeEnd: { w, h in store.resizeGroup(id: group.id, newWidth: w, newHeight: h) },
                    onRename: { title in
                        store.renameGroup(id: group.id, title: title)
                        editingGroupId = nil
                    },
                    onSetTint: { t in store.setGroupTint(id: group.id, tint: t) },
                    onDelete: { store.deleteGroup(id: group.id) }
                )
            }

            ForEach(wallNotes) { note in
                wallCard(note)
                    .zIndex(editingNoteURL == note.url ? 10 : (selectedCards.contains(note.url) ? 2 : 0))
            }
        }
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .scaleEffect(zoom, anchor: .topLeading)
        .onPreferenceChange(CardSizeKey.self) { cardSizes.merge($0) { $1 } }
    }

    private func wallCard(_ note: NoteItem) -> some View {
        WallNoteCard(
            note: note,
            position: store.wallPositions[note.fileName] ?? WallPoint(x: 64, y: 84),
            zoom: zoom,
            connectMode: connectMode,
            isConnectSource: connectSource?.id == note.id,
            isSelected: selectedCards.contains(note.url),
            isEditing: editingNoteURL == note.url,
            otherWalls: store.walls.filter { $0.id != currentWallId },
            accent: accent,
            onMoveEnd: { newPt in store.setPosition(newPt, for: note) },
            onTapCard: { shift in
                if connectMode {
                    if let src = connectSource {
                        if src.id != note.id { store.connect(src, to: note) }
                        connectSource = nil
                        connectMode = false
                    } else {
                        connectSource = note
                    }
                    return
                }
                if editingNoteURL != note.url { endEditing() }
                if shift {
                    if selectedCards.contains(note.url) { selectedCards.remove(note.url) } else { selectedCards.insert(note.url) }
                } else {
                    selectedCards = [note.url]
                }
                selectedNoteURL = note.url
            },
            onBeginEdit: {
                selectedCards = [note.url]
                selectedNoteURL = note.url
                editingNoteURL = note.url
            },
            onEndEdit: { endEditing() },
            onSaveText: { text in store.save(url: note.url, newText: text) },
            onOpenInList: {
                selectedNoteURL = note.url
                editingText = note.body
                sidebarFilter = .wall(currentWallId)
                viewStyle = .list
            },
            onLinkDrag: { delta in
                let f = cardFrame(note)
                if let delta {
                    linkDragFrom = note.fileName
                    linkDragPoint = CGPoint(x: f.maxX + delta.width, y: f.midY + delta.height)
                } else {
                    if let p = linkDragPoint,
                       let target = wallNotes.first(where: { $0.fileName != note.fileName && cardFrame($0).contains(p) }) {
                        store.connect(note, to: target)
                    }
                    linkDragFrom = nil
                    linkDragPoint = nil
                }
            },
            onToggleTask: { idx in store.toggleTaskLine(in: note, lineIndex: idx) },
            onAddTask: { txt in store.appendTask(to: note, text: txt) },
            onSetTint: { t in store.setTint(note, tint: t) },
            onTogglePin: { store.togglePin(note) },
            onMoveToWall: { id in
                store.moveNote(note, toWall: id)
                selectedCards.remove(note.url)
            },
            onDelete: {
                if editingNoteURL == note.url { endEditing() }
                store.delete(note)
            }
        )
    }

    private func connectorsLayer(_ currentPan: CGSize) -> some View {
        Canvas { ctx, _ in
            let byName = Dictionary(wallNotes.map { ($0.fileName, $0) }, uniquingKeysWith: { a, _ in a })
            let strokeColor = scheme == .dark ? Color.indigo.opacity(0.62) : Color.indigo.opacity(0.42)
            func screen(_ p: CGPoint) -> CGPoint {
                CGPoint(x: p.x * zoom + currentPan.width, y: p.y * zoom + currentPan.height)
            }
            for pair in store.wallLinks where pair.count == 2 {
                guard let na = byName[pair[0]], let nb = byName[pair[1]] else { continue }
                let link = WallLinkGeometry(from: cardFrame(na), to: cardFrame(nb))
                let a = screen(link.start), b = screen(link.end)
                let c1 = screen(link.control1), c2 = screen(link.control2)
                var p = Path()
                p.move(to: a)
                p.addCurve(to: b, control1: c1, control2: c2)
                ctx.stroke(p, with: .color(strokeColor), style: StrokeStyle(lineWidth: max(1.2, 2.0 * zoom), lineCap: .round, dash: [6 * zoom, 5 * zoom]))
            }
            // The link being dragged from a card's edge.
            if let from = linkDragFrom, let n = byName[from], let end = linkDragPoint {
                let f = cardFrame(n)
                let a = screen(CGPoint(x: f.maxX, y: f.midY))
                let b = screen(end)
                var p = Path()
                p.move(to: a)
                p.addCurve(to: b, control1: CGPoint(x: (a.x + b.x) / 2, y: a.y), control2: CGPoint(x: (a.x + b.x) / 2, y: b.y))
                ctx.stroke(p, with: .color(accent), style: StrokeStyle(lineWidth: 2, lineCap: .round))
            }
        }
        .allowsHitTesting(false)
    }

    private var wallCanvasView: some View {
        GeometryReader { geo in
            let currentPan = effectivePan
            ZStack(alignment: .bottom) {
                dotsBackground(currentPan)

                // Links sit under the cards.
                connectorsLayer(currentPan)

                worldLayer
                    .offset(x: currentPan.width, y: currentPan.height)

                if isDropTargeted {
                    RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous)
                        .strokeBorder(accent, style: StrokeStyle(lineWidth: 2, dash: [8, 6]))
                        .background(accent.opacity(0.06), in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
                        .overlay(
                            Text(L("Drop files to add them to the wall"))
                                .font(.system(size: 14, weight: .semibold))
                                .padding(.horizontal, 16)
                                .padding(.vertical, 10)
                                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
                        )
                        .padding(16)
                        .allowsHitTesting(false)
                }

                if wallNotes.isEmpty && wallGroups.isEmpty && searchText.isEmpty {
                    emptyWallView
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                }

                creationDock
                    .padding(.bottom, 14)

                // In a narrow window the centred dock reaches the right edge: lift the zoom control above it.
                zoomControl
                    .frame(maxWidth: .infinity, alignment: .trailing)
                    .padding(.trailing, 14)
                    .padding(.bottom, geo.size.width < 1280 ? 96 : 14)
            }
            .clipped()
            .onContinuousHover { phase in
                switch phase {
                case .active(let p): hoverPoint = p
                case .ended: hoverPoint = nil
                }
            }
            .onAppear { viewportSize = geo.size }
            .onChange(of: geo.size) { _, newSize in viewportSize = newSize }
            .onDrop(of: [.fileURL], isTargeted: $isDropTargeted) { providers, dropLoc in
                let wx = Double((dropLoc.x - pan.width) / zoom) - 120
                let wy = Double((dropLoc.y - pan.height) / zoom) - 60
                let wall = currentWallId
                for (i, provider) in providers.enumerated() {
                    _ = provider.loadObject(ofClass: URL.self) { url, _ in
                        guard let url else { return }
                        DispatchQueue.main.async {
                            // Markdown, text, Evernote and NOT42 zips become notes; any other file becomes a file card.
                            if ["md", "markdown", "enex"].contains(url.pathExtension.lowercased()) {
                                NotImport.importURLs([url], wall: wall)
                            } else {
                                store.attachAnyFile(from: url, at: WallPoint(x: wx + Double(i) * 32, y: wy + Double(i) * 24), wall: wall)
                            }
                        }
                    }
                }
                return true
            }
        }
    }

    /// An empty wall: three labelled actions; the how-to line appears only the first time.
    private var emptyWallView: some View {
        VStack(spacing: 16) {
            if emptyHintVisible {
                Text(L("Double-click anywhere to add a card. Drag the background to move around, pinch or hold ⌘ and scroll to zoom. Drop files from Finder straight onto the wall."))
                    .font(.system(size: 13))
                    .foregroundStyle(.secondary)
                    .multilineTextAlignment(.center)
                    .frame(maxWidth: 420)
            }
            HStack(spacing: 12) {
                emptyAction(L("New Note"), icon: "notes") { addCard(.note) }
                emptyAction(L("New Checklist"), icon: "checkCircle") { addCard(.checklist) }
                emptyAction(L("Add File"), icon: "attach") { pickAnyFileAndAttach() }
            }
        }
        .onAppear {
            if !store.emptyWallHintShown {
                emptyHintVisible = true
                store.emptyWallHintShown = true
            }
        }
    }

    private func emptyAction(_ title: String, icon: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 8) {
                AppleIconView(icon, side: 22)
                Text(title).font(.system(size: 12, weight: .medium))
            }
            .frame(width: 128, height: 84)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).stroke(Color.primary.opacity(0.10), lineWidth: 0.5))
            .contentShape(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
        }
        .buttonStyle(.plain)
    }

    /// The creation dock: what can be put on the wall, icons with names under them.
    private var creationDock: some View {
        HStack(spacing: 2) {
            DockButton(title: L("Note"), icon: NoteKind.note.icon, help: L("New note (⌘N)")) { addCard(.note) }
            DockButton(title: L("Checklist"), icon: NoteKind.checklist.icon, help: L("New checklist")) { addCard(.checklist) }
            DockButton(title: L("Sticky"), icon: NoteKind.sticky.icon, help: L("New sticky note")) { addCard(.sticky) }
            DockButton(title: L("Link"), icon: NoteKind.link.icon, help: L("Add a web link")) {
                draftLinkTitle = ""; draftLinkURL = "https://"
                showLinkSheet = true
            }
            DockButton(title: L("File"), icon: NoteKind.file.icon, help: L("Add any file from disk")) { pickAnyFileAndAttach() }
            Divider().frame(height: 30).padding(.horizontal, 4)
            DockButton(title: L("Group"), icon: "dashedFrame", help: L("Group the selected cards (⌥⌘G)")) { addGroupAroundSelection() }
            DockButton(
                title: connectMode ? (connectSource == nil ? L("Pick card") : L("Pick target")) : L("Connect"),
                icon: "line",
                help: L("Link two cards. You can also drag from the edge of a card to another card."),
                active: connectMode
            ) {
                connectMode.toggle()
                connectSource = nil
            }
        }
        .padding(4)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Stage42.dockRadius, style: .continuous).stroke(Color.primary.opacity(0.12), lineWidth: 0.5))
        .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(L("Tools"))
    }

    private var zoomControl: some View {
        HStack(spacing: 0) {
            Button { perform(.zoomOut) } label: {
                AppleIconView("minus", side: 14).frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(L("Zoom Out") + " (⌘-)")
            .accessibilityLabel(L("Zoom Out"))

            Button { resetViewport() } label: {
                Text("\(Int(round(zoom * 100)))%")
                    .font(.system(size: 11.5, weight: .medium).monospacedDigit())
                    .frame(minWidth: 44, minHeight: 28)
                    .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(L("Actual Size") + " (⌘0)")

            Button { perform(.zoomIn) } label: {
                AppleIconView("plus", side: 14).frame(width: 28, height: 28).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(L("Zoom In") + " (⌘+)")
            .accessibilityLabel(L("Zoom In"))
        }
        .padding(.horizontal, 4)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous).stroke(Color.primary.opacity(0.12), lineWidth: 0.5))
        .shadow(color: .black.opacity(0.10), radius: 8, y: 3)
    }

    // MARK: - 2. List

    private var listWorkspaceView: some View {
        HSplitView {
            List(selection: $selectedNoteURL) {
                ForEach(filteredNotes) { note in
                    HStack(spacing: 10) {
                        RoundedRectangle(cornerRadius: 2)
                            .fill(note.tint == .none ? Color.secondary.opacity(0.25) : note.tint.dot)
                            .frame(width: 3, height: 34)
                        AppleIconView(note.kind.icon, side: 16)
                            .foregroundStyle(.secondary)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 4) {
                                Text(note.title)
                                    .font(.system(size: 13.5, weight: .semibold))
                                    .lineLimit(1)
                                Spacer()
                                if note.isPinned {
                                    AppleIconView("pin", side: 12, solid: true).foregroundStyle(accent)
                                }
                            }
                            if let att = note.attachment {
                                Text("\(att.fileExtension) · \(ByteCountFormatter.string(fromByteCount: att.byteSize, countStyle: .file))")
                                    .font(.system(size: 11))
                                    .foregroundStyle(.secondary)
                            } else if note.openTasks + note.doneTasks > 0 {
                                Text(L("%d of %d done", note.doneTasks, note.openTasks + note.doneTasks))
                                    .font(.system(size: 11))
                                    .foregroundStyle(.secondary)
                            } else if !note.tags.isEmpty {
                                Text(note.tags.map { "#\($0)" }.joined(separator: " "))
                                    .font(.system(size: 11))
                                    .foregroundStyle(.secondary)
                                    .lineLimit(1)
                            }
                        }
                    }
                    .padding(.vertical, 4)
                    .tag(note.url)
                }
            }
            .listStyle(.inset)
            .frame(minWidth: 230, idealWidth: 260, maxWidth: 330)
            .onChange(of: selectedNoteURL) { _, newURL in
                if let u = newURL, let n = store.notes.first(where: { $0.url == u }) {
                    editingText = n.body
                }
            }

            if let note = currentNote {
                noteEditor(note)
            } else {
                ContentUnavailableView {
                    Label { Text(L("No Notes")) } icon: { AppleIconView("notes", side: 40) }
                } description: {
                    Text(L("Press ⌘N to create a note."))
                }
            }
        }
    }

    @ViewBuilder
    private func noteEditor(_ note: NoteItem) -> some View {
        VStack(spacing: 0) {
            HStack(spacing: 10) {
                Menu {
                    ForEach(NoteKind.allCases, id: \.self) { k in
                        Button(k.label) { store.setKind(note, kind: k) }
                    }
                } label: {
                    Text(note.kind.label).font(.system(size: 12, weight: .medium))
                }
                .menuStyle(.borderlessButton)
                .fixedSize()
                .help(L("Card type"))

                HStack(spacing: 5) {
                    ForEach(NoteTint.allCases, id: \.self) { t in
                        RoundedRectangle(cornerRadius: 3, style: .continuous)
                            .fill(t.dot)
                            .frame(width: 12, height: 12)
                            .overlay(
                                RoundedRectangle(cornerRadius: 3, style: .continuous)
                                    .stroke(note.tint == t ? Color.primary : Color.clear, lineWidth: 1.5)
                            )
                            .onTapGesture { store.setTint(note, tint: t) }
                            .help(t.title)
                            .accessibilityLabel(t.title)
                            .accessibilityAddTraits(.isButton)
                    }
                }

                Spacer()

                Picker(L("Work Mode"), selection: $editorMode) {
                    Text(L("Edit")).tag(0)
                    Text(L("Preview")).tag(1)
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize()

                Button { store.togglePin(note) } label: {
                    AppleIconView("pin", side: 16, solid: note.isPinned)
                        .foregroundStyle(note.isPinned ? accent : .secondary)
                }
                .buttonStyle(.borderless)
                .help(note.isPinned ? L("Unpin") : L("Pin"))

                Button {
                    store.delete(note)
                    selectedNoteURL = store.notes.first?.url
                    editingText = store.notes.first?.body ?? ""
                } label: {
                    AppleIconView("trash", side: 16).foregroundStyle(.red)
                }
                .buttonStyle(.borderless)
                .help(L("Delete Note"))
            }
            .padding(.horizontal, 18)
            .padding(.vertical, 10)

            if let att = note.attachment {
                Divider()
                HStack(spacing: 12) {
                    Image(nsImage: NSWorkspace.shared.icon(forFile: att.storedPath))
                        .resizable()
                        .frame(width: 32, height: 32)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(att.originalName).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                        Text("\(att.fileExtension) · \(ByteCountFormatter.string(fromByteCount: att.byteSize, countStyle: .file))")
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    Spacer()
                    Button(L("Open")) { NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath)) }
                        .buttonStyle(.borderedProminent)
                        .controlSize(.small)
                    Button(L("Show in Finder")) {
                        NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: att.storedPath)])
                    }
                    .controlSize(.small)
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 10)
                .background(Color.primary.opacity(0.03))
            } else if let lu = note.linkURL, let u = URL(string: lu) {
                Divider()
                HStack(spacing: 10) {
                    AppleIconView("globe", side: 16).foregroundStyle(.blue)
                    Text(lu).font(.system(size: 12.5)).foregroundStyle(.secondary).lineLimit(1)
                    Spacer()
                    Button(L("Open in Browser")) { NSWorkspace.shared.open(u) }
                        .controlSize(.small)
                }
                .padding(.horizontal, 18)
                .padding(.vertical, 8)
                .background(Color.blue.opacity(0.05))
            }

            if editorMode == 0 {
                Divider()
                ScrollView(.horizontal, showsIndicators: false) {
                    HStack(spacing: 6) {
                        blockChip(L("Heading")) { insertBlock("\n# ") }
                        blockChip(L("Subheading")) { insertBlock("\n## ") }
                        blockChip(L("Task")) { insertBlock("\n- [ ] ") }
                        blockChip(L("List")) { insertBlock("\n- ") }
                        blockChip(L("Quote")) { insertBlock("\n> ") }
                        blockChip(L("Code")) { insertBlock("\n```\n\n```\n") }
                        blockChip(L("Attach File")) { pickAnyFileAndAttach() }
                        blockChip(L("COM42 Call Link")) {
                            let code = String(UUID().uuidString.prefix(6)).lowercased()
                            insertBlock("\n\(L("COM42 call")): https://com.off42.cc/join/note-\(code)\n")
                        }
                    }
                    .padding(.horizontal, 18)
                    .padding(.vertical, 7)
                }
            }

            Divider()

            if editorMode == 1 {
                notePreview(note)
            } else {
                TextEditor(text: $editingText)
                    .font(.system(size: 15, design: .default))
                    .lineSpacing(6)
                    .padding(24)
                    .onChange(of: editingText) { _, newVal in
                        store.save(url: note.url, newText: newVal)
                    }
            }
        }
    }

    private func notePreview(_ note: NoteItem) -> some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 11) {
                if let att = note.attachment, att.isImage, let img = NSImage(contentsOfFile: att.storedPath) {
                    Image(nsImage: img)
                        .resizable()
                        .aspectRatio(contentMode: .fit)
                        .frame(maxHeight: 340)
                        .clipShape(RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous))
                }
                let lines = editingText.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
                ForEach(Array(lines.enumerated()), id: \.offset) { idx, line in
                    let t = line.trimmingCharacters(in: .whitespaces)
                    if t.hasPrefix("# ") {
                        Text(String(t.dropFirst(2))).font(.system(size: 26, weight: .bold))
                    } else if t.hasPrefix("## ") {
                        Text(String(t.dropFirst(3))).font(.system(size: 19, weight: .semibold)).padding(.top, 6)
                    } else if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                        let checked = !t.hasPrefix("- [ ] ")
                        Button {
                            store.toggleTaskLine(in: note, lineIndex: idx)
                            if let updated = store.notes.first(where: { $0.url == note.url }) { editingText = updated.body }
                        } label: {
                            HStack(spacing: 8) {
                                AppleIconView("checkCircle", side: 16, solid: checked)
                                    .foregroundStyle(checked ? Color.green : accent)
                                Text(inlineMarkdown(String(t.dropFirst(6)))).strikethrough(checked)
                            }
                            .font(.system(size: 15))
                        }
                        .buttonStyle(.plain)
                    } else if t.hasPrefix("> ") {
                        Text(inlineMarkdown(String(t.dropFirst(2))))
                            .italic()
                            .padding(.leading, 12)
                            .overlay(Rectangle().fill(accent).frame(width: 3), alignment: .leading)
                    } else if !t.isEmpty {
                        Text(inlineMarkdown(t)).font(.system(size: 15))
                    }
                }
            }
            .frame(maxWidth: 740, alignment: .leading)
            .padding(32)
            .frame(maxWidth: .infinity)
        }
    }

    @ViewBuilder
    private func blockChip(_ title: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(.plain)
            .font(.system(size: 12, weight: .medium))
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
    }

    private func insertBlock(_ snippet: String) {
        editingText += snippet
        if let n = currentNote { store.save(url: n.url, newText: editingText) }
    }
}

/// Bold, italic, code and links inside a line of Markdown.
func inlineMarkdown(_ s: String) -> AttributedString {
    (try? AttributedString(markdown: s, options: .init(interpretedSyntax: .inlineOnlyPreservingWhitespace))) ?? AttributedString(s)
}

// MARK: - Dock button (icon above its name)

private struct DockButton: View {
    let title: String
    let icon: String
    let help: String
    var active: Bool = false
    let action: () -> Void
    @State private var hovered = false

    var body: some View {
        Button(action: action) {
            VStack(spacing: 3) {
                AppleIconView(icon, side: 18)
                Text(title)
                    .font(.system(size: 10.5, weight: .medium))
                    .lineLimit(1)
            }
            .foregroundStyle(active ? Color.accentColor : Color.primary)
            .frame(minWidth: 56)
            .padding(.horizontal, 4)
            .padding(.vertical, 5)
            .background(
                RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous)
                    .fill(active ? Color.accentColor.opacity(0.15) : (hovered ? Color.primary.opacity(0.07) : Color.clear))
            )
            .contentShape(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .onHover { hovered = $0 }
        .help(help)
        .accessibilityLabel(title)
        .accessibilityHint(help)
    }
}

// MARK: - Editing on the card

/// Where a link between two cards starts and ends: on the facing edges, never at the card centres, so the curve
/// runs between the cards and not across their text. Pure, so the self-test covers it.
struct WallLinkGeometry {
    let start: CGPoint, end: CGPoint, control1: CGPoint, control2: CGPoint

    init(from a: CGRect, to b: CGRect) {
        let gapX = max(b.minX - a.maxX, a.minX - b.maxX)
        let gapY = max(b.minY - a.maxY, a.minY - b.maxY)
        if gapX >= gapY {
            let right = b.midX >= a.midX
            start = CGPoint(x: right ? a.maxX : a.minX, y: a.midY)
            end = CGPoint(x: right ? b.minX : b.maxX, y: b.midY)
            let pull = max(40, abs(end.x - start.x) / 2)
            control1 = CGPoint(x: start.x + (right ? pull : -pull), y: start.y)
            control2 = CGPoint(x: end.x + (right ? -pull : pull), y: end.y)
        } else {
            let down = b.midY >= a.midY
            start = CGPoint(x: a.midX, y: down ? a.maxY : a.minY)
            end = CGPoint(x: b.midX, y: down ? b.minY : b.maxY)
            let pull = max(40, abs(end.y - start.y) / 2)
            control1 = CGPoint(x: start.x, y: start.y + (down ? pull : -pull))
            control2 = CGPoint(x: end.x, y: end.y + (down ? -pull : pull))
        }
    }
}

/// Plain-text Markdown edits used by the format bar (pure, so the self-test covers them).
enum MarkdownEdit {
    /// Wraps the selection in `left`/`right`, or removes them when already wrapped. Returns the new text and selection.
    static func wrap(_ text: String, _ range: NSRange, left: String, right: String) -> (String, NSRange) {
        let ns = text as NSString
        let sel = ns.substring(with: range)
        if sel.hasPrefix(left), sel.hasSuffix(right), sel.count >= left.count + right.count {
            let inner = String(sel.dropFirst(left.count).dropLast(right.count))
            return (ns.replacingCharacters(in: range, with: inner), NSRange(location: range.location, length: (inner as NSString).length))
        }
        let out = left + sel + right
        return (ns.replacingCharacters(in: range, with: out),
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
        let changed = ns.replacingCharacters(in: lines, with: out)
        return (changed, NSRange(location: lines.location, length: (out as NSString).length - (hasNewline ? 1 : 0)))
    }

    /// Sets the heading level (0 = body text) of the lines touched by the selection.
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

/// Holds the text view of the card being edited and where its selection is, for the format bar.
final class CardEditorModel: ObservableObject {
    weak var textView: NSTextView?
    @Published var selectionRect: CGRect? = nil
    private var pending: DispatchWorkItem?

    /// The bar appears 0.3 s after a selection is made and goes away as soon as it is empty.
    func selectionChanged() {
        pending?.cancel()
        guard let tv = textView, tv.selectedRange().length > 0,
              let lm = tv.layoutManager, let tc = tv.textContainer else {
            selectionRect = nil
            return
        }
        let work = DispatchWorkItem { [weak self] in
            let glyphs = lm.glyphRange(forCharacterRange: tv.selectedRange(), actualCharacterRange: nil)
            var r = lm.boundingRect(forGlyphRange: glyphs, in: tc)
            r.origin.x += tv.textContainerOrigin.x
            r.origin.y += tv.textContainerOrigin.y
            self?.selectionRect = r
        }
        pending = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.3, execute: work)
    }

    /// Applies an edit through the text view, so it is undoable and the card saves.
    func apply(_ edit: (String, NSRange) -> (String, NSRange)) {
        guard let tv = textView else { return }
        let full = NSRange(location: 0, length: (tv.string as NSString).length)
        let (text, sel) = edit(tv.string, tv.selectedRange())
        guard text != tv.string else { return }
        if tv.shouldChangeText(in: full, replacementString: text) {
            tv.replaceCharacters(in: full, with: text)
            tv.didChangeText()
        }
        tv.setSelectedRange(sel)
        selectionChanged()
    }
}

struct CardTextEditor: NSViewRepresentable {
    let initialText: String
    let model: CardEditorModel
    @Binding var height: CGFloat
    var dark: Bool
    var onChange: (String) -> Void
    var onEnd: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeNSView(context: Context) -> NSTextView {
        let tv = NSTextView(frame: .zero)
        tv.isRichText = false
        tv.allowsUndo = true
        tv.drawsBackground = false
        tv.font = .systemFont(ofSize: 13)
        tv.textColor = dark ? NSColor.black.withAlphaComponent(0.85) : .labelColor
        tv.insertionPointColor = dark ? .black : .labelColor
        tv.textContainerInset = NSSize(width: 0, height: 2)
        tv.textContainer?.lineFragmentPadding = 0
        tv.textContainer?.widthTracksTextView = true
        tv.isAutomaticQuoteSubstitutionEnabled = false
        tv.isAutomaticDashSubstitutionEnabled = false
        tv.string = initialText
        tv.delegate = context.coordinator
        tv.setAccessibilityLabel(L("Card text"))
        model.textView = tv
        // A new card starts with its title selected, so typing names it.
        let ns = initialText as NSString
        let first = ns.lineRange(for: NSRange(location: 0, length: 0))
        if initialText.hasPrefix("# ") {
            let titleLen = max(0, first.length - 2 - (ns.substring(with: first).hasSuffix("\n") ? 1 : 0))
            tv.setSelectedRange(NSRange(location: 2, length: titleLen))
        }
        DispatchQueue.main.async {
            tv.window?.makeFirstResponder(tv)
            context.coordinator.measure(tv)
        }
        return tv
    }

    func updateNSView(_ nsView: NSTextView, context: Context) {
        context.coordinator.parent = self
    }

    final class Coordinator: NSObject, NSTextViewDelegate {
        var parent: CardTextEditor
        init(_ parent: CardTextEditor) { self.parent = parent }

        func measure(_ tv: NSTextView) {
            guard let lm = tv.layoutManager, let tc = tv.textContainer else { return }
            lm.ensureLayout(for: tc)
            let h = ceil(lm.usedRect(for: tc).height + tv.textContainerInset.height * 2) + 2
            if abs(h - parent.height) > 0.5 { parent.height = max(40, h) }
        }

        func textDidChange(_ notification: Notification) {
            guard let tv = notification.object as? NSTextView else { return }
            parent.onChange(tv.string)
            DispatchQueue.main.async { self.measure(tv) }
        }

        func textViewDidChangeSelection(_ notification: Notification) {
            parent.model.selectionChanged()
        }

        func textView(_ textView: NSTextView, doCommandBy selector: Selector) -> Bool {
            if selector == #selector(NSResponder.cancelOperation(_:)) {
                parent.onEnd()
                return true
            }
            return false
        }
    }
}

/// The format bar that floats over the selection while a card is edited.
private struct FormatBar: View {
    @ObservedObject var model: CardEditorModel

    var body: some View {
        HStack(spacing: 2) {
            Menu {
                Button(L("Body Text")) { model.apply { MarkdownEdit.heading($0, $1, level: 0) } }
                Button(L("Heading")) { model.apply { MarkdownEdit.heading($0, $1, level: 1) } }
                Button(L("Subheading")) { model.apply { MarkdownEdit.heading($0, $1, level: 2) } }
            } label: {
                Text(L("Text")).font(.system(size: 12, weight: .medium))
            }
            .menuStyle(.borderlessButton)
            .fixedSize()
            .padding(.horizontal, 6)
            .help(L("Text style"))
            Divider().frame(height: 16)
            button("bold", L("Bold")) { model.apply { MarkdownEdit.wrap($0, $1, left: "**", right: "**") } }
            button("italic", L("Italic")) { model.apply { MarkdownEdit.wrap($0, $1, left: "*", right: "*") } }
            button("bulletList", L("List")) { model.apply { MarkdownEdit.prefixLines($0, $1, prefix: "- ") } }
            button("checkCircle", L("Task")) { model.apply { MarkdownEdit.prefixLines($0, $1, prefix: "- [ ] ") } }
            button("tag", L("Tag")) { model.apply { MarkdownEdit.tag($0, $1) } }
        }
        .padding(3)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous).stroke(Color.primary.opacity(0.14), lineWidth: 0.5))
        .shadow(color: .black.opacity(0.18), radius: 8, y: 3)
        .fixedSize()
    }

    private func button(_ icon: String, _ title: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            AppleIconView(icon, side: 16)
                .frame(width: 26, height: 24)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .help(title)
        .accessibilityLabel(title)
    }
}

// MARK: - Wall group (a frame with a label on the canvas)

private struct WallGroupView: View {
    let group: WallGroup
    let zoom: CGFloat
    let count: Int
    let startEditing: Bool
    var onMoveEnd: (CGSize) -> Void
    var onResizeEnd: (Double, Double) -> Void
    var onRename: (String) -> Void
    var onSetTint: (NoteTint) -> Void
    var onDelete: () -> Void

    @State private var dragDelta: CGSize = .zero
    @State private var resizeDelta: CGSize = .zero
    @State private var isEditingTitle = false
    @State private var draftTitle = ""
    @FocusState private var titleFocused: Bool

    var body: some View {
        let w = max(280, group.width + resizeDelta.width)
        let h = max(200, group.height + resizeDelta.height)

        ZStack(alignment: .bottomTrailing) {
            VStack(alignment: .leading, spacing: 0) {
                HStack(spacing: 7) {
                    RoundedRectangle(cornerRadius: 2.5)
                        .fill(group.tint.dot)
                        .frame(width: 9, height: 9)

                    if isEditingTitle {
                        TextField(L("Group name"), text: $draftTitle)
                            .textFieldStyle(.plain)
                            .font(.system(size: 13, weight: .semibold))
                            .frame(maxWidth: 240)
                            .focused($titleFocused)
                            .onSubmit {
                                onRename(draftTitle)
                                isEditingTitle = false
                            }
                            .onExitCommand { isEditingTitle = false; onRename(group.title) }
                    } else {
                        Text(group.title)
                            .font(.system(size: 13, weight: .semibold))
                            .onTapGesture(count: 2) { beginRename() }
                        Text("· \(count)")
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                    }
                    Spacer()
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture(coordinateSpace: .global)
                        .onChanged { val in
                            dragDelta = CGSize(width: val.translation.width / zoom, height: val.translation.height / zoom)
                        }
                        .onEnded { val in
                            let delta = CGSize(width: val.translation.width / zoom, height: val.translation.height / zoom)
                            dragDelta = .zero
                            onMoveEnd(delta)
                        }
                )

                Spacer()
            }
            .frame(width: w, height: h)
            .background(group.tint.groupFill, in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous)
                    .strokeBorder(group.tint.border, lineWidth: 1)
            )

            AppleIconView("resize", side: 12)
                .foregroundStyle(.secondary)
                .padding(6)
                .contentShape(Rectangle())
                .help(L("Drag to resize the group"))
                .gesture(
                    DragGesture(coordinateSpace: .global)
                        .onChanged { val in
                            resizeDelta = CGSize(width: val.translation.width / zoom, height: val.translation.height / zoom)
                        }
                        .onEnded { val in
                            let nw = group.width + val.translation.width / zoom
                            let nh = group.height + val.translation.height / zoom
                            resizeDelta = .zero
                            onResizeEnd(nw, nh)
                        }
                )
        }
        .contextMenu {
            Button(L("Rename…")) { beginRename() }
            Menu(L("Color")) {
                ForEach(NoteTint.allCases, id: \.self) { t in Button(t.title) { onSetTint(t) } }
            }
            Divider()
            Button(L("Delete Group (cards stay)"), role: .destructive, action: onDelete)
        }
        .offset(x: group.x + dragDelta.width, y: group.y + dragDelta.height)
        .onAppear { if startEditing { beginRename() } }
        .onChange(of: startEditing) { _, now in if now { beginRename() } }
    }

    private func beginRename() {
        draftTitle = group.title
        isEditingTitle = true
        DispatchQueue.main.async { titleFocused = true }
    }
}

// MARK: - Wall card (any format, edited in place)

private struct WallNoteCard: View {
    let note: NoteItem
    let position: WallPoint
    let zoom: CGFloat
    let connectMode: Bool
    let isConnectSource: Bool
    let isSelected: Bool
    let isEditing: Bool
    let otherWalls: [NoteWall]
    let accent: Color
    var onMoveEnd: (WallPoint) -> Void
    var onTapCard: (Bool) -> Void
    var onBeginEdit: () -> Void
    var onEndEdit: () -> Void
    var onSaveText: (String) -> Void
    var onOpenInList: () -> Void
    var onLinkDrag: (CGSize?) -> Void
    var onToggleTask: (Int) -> Void
    var onAddTask: (String) -> Void
    var onSetTint: (NoteTint) -> Void
    var onTogglePin: () -> Void
    var onMoveToWall: (String) -> Void
    var onDelete: () -> Void

    @State private var dragOffset: CGSize = .zero
    @State private var hovered = false
    @State private var newTaskText = ""
    @State private var editorHeight: CGFloat = 80
    @StateObject private var editor = CardEditorModel()

    private var cardWidth: CGFloat {
        switch note.kind {
        case .sticky: return 224
        case .file: return 256
        default: return 268
        }
    }

    private var isSticky: Bool { note.kind == .sticky }
    private var cardShape: RoundedRectangle { RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous) }

    var body: some View {
        let cardBg: Color = isSticky ? note.tint.stickyFill : (note.tint == .none ? Color(NSColor.controlBackgroundColor) : note.tint.color)

        VStack(alignment: .leading, spacing: 9) {
            if isEditing {
                editingBody
            } else {
                header
                formatBody
                tagRow
            }
        }
        .padding(14)
        .frame(width: cardWidth, alignment: .topLeading)
        .frame(minHeight: isSticky ? 168 : nil, alignment: .topLeading)
        .background(cardBg, in: cardShape)
        // Opaque base: links pass under cards and must not show through them.
        .background(Color(NSColor.textBackgroundColor), in: cardShape)
        .overlay(
            cardShape.stroke(isConnectSource || isSelected || isEditing ? accent : note.tint.border,
                             lineWidth: isConnectSource || isSelected || isEditing ? 2 : 1)
        )
        .overlay {
            if connectMode {
                cardShape
                    .fill(isConnectSource ? Color.indigo.opacity(0.14) : Color.indigo.opacity(0.04))
                    .contentShape(Rectangle())
                    .onTapGesture { onTapCard(false) }
            }
        }
        .overlay(alignment: .trailing) { linkHandle }
        .shadow(color: .black.opacity(dragOffset == .zero ? 0.08 : 0.20), radius: dragOffset == .zero ? 8 : 16, y: dragOffset == .zero ? 4 : 9)
        .background(GeometryReader { g in
            Color.clear.preference(key: CardSizeKey.self, value: [note.fileName: g.size])
        })
        .contextMenu { contextItems }
        .offset(x: position.x + dragOffset.width, y: position.y + dragOffset.height)
        .onHover { hovered = $0 }
        .onTapGesture(count: 2) {
            guard !connectMode, !isEditing else { return }
            if note.kind == .file, let att = note.attachment {
                NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath))
            } else {
                onBeginEdit()
            }
        }
        .onTapGesture(count: 1) {
            guard !isEditing else { return }
            onTapCard(NSEvent.modifierFlags.contains(.shift))
        }
        .gesture(
            DragGesture(coordinateSpace: .global)
                .onChanged { val in
                    dragOffset = CGSize(width: val.translation.width / zoom, height: val.translation.height / zoom)
                }
                .onEnded { val in
                    let next = WallPoint(
                        x: position.x + Double(val.translation.width / zoom),
                        y: position.y + Double(val.translation.height / zoom)
                    )
                    dragOffset = .zero
                    onMoveEnd(next)
                },
            including: isEditing ? .subviews : .all
        )
        .accessibilityElement(children: .contain)
        .accessibilityLabel(note.title)
    }

    // The text of the card, edited right here; the format bar floats over the selection.
    private var editingBody: some View {
        CardTextEditor(initialText: note.body, model: editor, height: $editorHeight, dark: isSticky,
                       onChange: onSaveText, onEnd: onEndEdit)
            .frame(height: min(420, max(60, editorHeight)))
            .overlay(alignment: .topLeading) {
                if let r = editor.selectionRect {
                    FormatBar(model: editor)
                        .offset(x: max(-8, min(r.minX - 8, cardWidth - 240)), y: r.minY - 40)
                        .transition(.opacity)
                }
            }
    }

    private var header: some View {
        HStack(alignment: .top, spacing: 6) {
            if !isSticky {
                AppleIconView(note.kind.icon, side: 14)
                    .foregroundStyle(note.kind == .link ? Color.blue : .secondary)
                    .padding(.top, 1)
            }
            Text(note.title)
                .font(.system(size: isSticky ? 15.5 : 14.5, weight: .bold))
                .foregroundStyle(isSticky ? Color.black.opacity(0.88) : Color.primary)
                .lineLimit(2)
            Spacer(minLength: 4)
            if note.isPinned {
                AppleIconView("pin", side: 12, solid: true).foregroundStyle(accent)
            }
        }
    }

    @ViewBuilder
    private var formatBody: some View {
        let lines = note.body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        switch note.kind {
        case .file:
            if let att = note.attachment { fileBody(att) }
        case .link:
            if let lu = note.linkURL {
                let host = URL(string: lu)?.host ?? lu
                HStack(spacing: 6) {
                    AppleIconView("globe", side: 13).foregroundStyle(.blue)
                    Text(host).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.blue).lineLimit(1)
                    Spacer()
                    if let u = URL(string: lu) {
                        Button(L("Open")) { NSWorkspace.shared.open(u) }
                            .buttonStyle(.plain)
                            .font(.system(size: 11, weight: .semibold))
                            .padding(.horizontal, 8)
                            .padding(.vertical, 3)
                            .background(Color.blue.opacity(0.14), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
                    }
                }
                .padding(7)
                .background(Color.blue.opacity(0.06), in: RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous))
            }
            linesPreview(lines, maxCount: 4)
        case .checklist:
            let total = note.openTasks + note.doneTasks
            if total > 0 {
                HStack(spacing: 6) {
                    GeometryReader { g in
                        ZStack(alignment: .leading) {
                            RoundedRectangle(cornerRadius: 2).fill(Color.primary.opacity(0.09))
                            RoundedRectangle(cornerRadius: 2)
                                .fill(Color.green.opacity(0.85))
                                .frame(width: g.size.width * CGFloat(note.doneTasks) / CGFloat(max(1, total)))
                        }
                    }
                    .frame(height: 5)
                    Text(L("%d of %d", note.doneTasks, total))
                        .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                        .foregroundStyle(.secondary)
                }
            }
            linesPreview(lines, maxCount: 8)
            TextField(L("Add task"), text: $newTaskText)
                .onSubmit {
                    onAddTask(newTaskText)
                    newTaskText = ""
                }
                .textFieldStyle(.plain)
                .font(.system(size: 11.5))
                .padding(.horizontal, 7)
                .padding(.vertical, 4)
                .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous))
        case .sticky:
            linesPreview(lines, maxCount: 6)
        case .note:
            linesPreview(lines, maxCount: 7)
        }
    }

    @ViewBuilder
    private func fileBody(_ att: FileAttachmentMeta) -> some View {
        if att.isImage, let img = NSImage(contentsOfFile: att.storedPath) {
            Image(nsImage: img)
                .resizable()
                .aspectRatio(contentMode: .fill)
                .frame(maxWidth: .infinity, minHeight: 110, maxHeight: 150)
                .clipShape(RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous))
        } else {
            HStack(spacing: 10) {
                Image(nsImage: NSWorkspace.shared.icon(forFile: att.storedPath))
                    .resizable()
                    .frame(width: 34, height: 34)
                VStack(alignment: .leading, spacing: 2) {
                    Text(att.originalName)
                        .font(.system(size: 12, weight: .medium))
                        .lineLimit(2)
                    Text("\(att.fileExtension) · \(ByteCountFormatter.string(fromByteCount: att.byteSize, countStyle: .file))")
                        .font(.system(size: 10.5))
                        .foregroundStyle(.secondary)
                }
                Spacer(minLength: 0)
            }
            .padding(8)
            .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: Stage42.fieldRadius, style: .continuous))
        }
        HStack(spacing: 6) {
            Button(L("Open")) { NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath)) }
                .buttonStyle(.plain)
                .font(.system(size: 11, weight: .semibold))
                .padding(.horizontal, 8)
                .padding(.vertical, 4)
                .background(accent.opacity(0.16), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
            Button(L("Show in Finder")) {
                NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: att.storedPath)])
            }
            .buttonStyle(.plain)
            .font(.system(size: 11, weight: .medium))
            .foregroundStyle(.secondary)
            .padding(.horizontal, 8)
            .padding(.vertical, 4)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
        }
    }

    @ViewBuilder
    private var tagRow: some View {
        if !note.tags.isEmpty {
            HStack(spacing: 5) {
                ForEach(note.tags.prefix(3), id: \.self) { tg in
                    Text("#\(tg)")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(isSticky ? Color.black.opacity(0.68) : .secondary)
                        .padding(.horizontal, 6)
                        .padding(.vertical, 2)
                        .background(Color.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: Stage42.tagRadius, style: .continuous))
                }
            }
        }
    }

    /// Drag from this handle on the card's edge to another card to link them.
    @ViewBuilder
    private var linkHandle: some View {
        if hovered && !isEditing && !connectMode {
            RoundedRectangle(cornerRadius: 3, style: .continuous)
                .fill(accent)
                .frame(width: 10, height: 10)
                .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).stroke(Color.white, lineWidth: 1.5))
                .padding(8)
                .contentShape(Rectangle())
                .offset(x: 13)
                .help(L("Drag to another card to link them"))
                .highPriorityGesture(
                    DragGesture(coordinateSpace: .global)
                        .onChanged { v in onLinkDrag(CGSize(width: v.translation.width / zoom, height: v.translation.height / zoom)) }
                        .onEnded { _ in onLinkDrag(nil) }
                )
        }
    }

    @ViewBuilder
    private var contextItems: some View {
        if note.kind != .file || note.attachment == nil {
            Button(L("Edit")) { onBeginEdit() }
        } else {
            Button(L("Open")) { if let att = note.attachment { NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath)) } }
            Button(L("Edit")) { onBeginEdit() }
        }
        Button(L("Open in List")) { onOpenInList() }
        Divider()
        Menu(L("Color")) {
            ForEach(NoteTint.allCases, id: \.self) { t in Button(t.title) { onSetTint(t) } }
        }
        if !otherWalls.isEmpty {
            Menu(L("Move to Wall")) {
                ForEach(otherWalls) { w in Button(w.title) { onMoveToWall(w.id) } }
            }
        }
        Button(note.isPinned ? L("Unpin") : L("Pin")) { onTogglePin() }
        Divider()
        Button(L("Delete"), role: .destructive) { onDelete() }
    }

    @ViewBuilder
    private func linesPreview(_ lines: [String], maxCount: Int) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(lines.enumerated().prefix(maxCount)), id: \.offset) { idx, raw in
                let t = raw.trimmingCharacters(in: .whitespaces)
                if t.hasPrefix("# ") || t.isEmpty || (note.kind == .link && (t.hasPrefix("https://") || t.hasPrefix("http://"))) {
                    EmptyView()
                } else if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                    let checked = !t.hasPrefix("- [ ] ")
                    Button { onToggleTask(idx) } label: {
                        HStack(alignment: .top, spacing: 6) {
                            AppleIconView("checkCircle", side: 14, solid: checked)
                                .foregroundStyle(checked ? Color.green : accent)
                            Text(inlineMarkdown(String(t.dropFirst(6))))
                                .font(.system(size: 12.5))
                                .strikethrough(checked)
                                .foregroundStyle(checked ? .secondary : (isSticky ? Color.black.opacity(0.82) : .primary))
                                .lineLimit(2)
                        }
                    }
                    .buttonStyle(.plain)
                } else if t.hasPrefix("## ") {
                    Text(inlineMarkdown(String(t.dropFirst(3))))
                        .font(.system(size: 13, weight: .semibold))
                        .foregroundStyle(isSticky ? Color.black.opacity(0.85) : .primary)
                } else {
                    Text(inlineMarkdown(t))
                        .font(.system(size: isSticky ? 13.5 : 12.5))
                        .foregroundStyle(isSticky ? Color.black.opacity(0.78) : .secondary)
                        .lineLimit(3)
                }
            }
        }
    }
}

// MARK: - Self-Test & App Entry

enum NotSelfTest {
    static func run() -> Int32 {
        let n = NoteStore.parseNote(
            url: URL(fileURLWithPath: "/tmp/t.md"),
            text: "# Идеи\n- [x] Раз\n- [ ] Два\nСм. [[План]]\nТеги: #mac #off42",
            modified: Date(),
            kind: .checklist
        )
        let ok1 = n.title == "Идеи" && n.kind == .checklist && n.doneTasks == 1 && n.openTasks == 1 && n.tags == ["mac", "off42"] && n.wikiLinks == ["План"]
        let fixtureTitle = "Спринт"  // self-test data, not interface text
        let g = WallGroup(id: "g1", title: fixtureTitle, tint: .sky, x: 0, y: 0, width: 400, height: 300)
        let ok2 = g.frame.contains(CGPoint(x: 150, y: 120)) && !g.frame.contains(CGPoint(x: 500, y: 120))
        let att = FileAttachmentMeta(storedPath: "/tmp/demo.pdf", originalName: "demo.pdf", fileExtension: "PDF", byteSize: 4096, isImage: false)
        let f = NoteStore.parseNote(url: URL(fileURLWithPath: "/tmp/f.md"), text: "# demo.pdf", modified: Date(), kind: .file, attachment: att)
        let ok3 = f.kind == .file && f.attachment?.fileExtension == "PDF"
        // Format bar edits on the card: bold toggles, list prefixes all touched lines, heading replaces the level.
        let text = "# T\nalpha beta\ngamma"
        let (bold, boldSel) = MarkdownEdit.wrap(text, NSRange(location: 4, length: 5), left: "**", right: "**")
        let (unbold, _) = MarkdownEdit.wrap(bold, NSRange(location: 4, length: 9), left: "**", right: "**")
        let (listed, _) = MarkdownEdit.prefixLines(text, NSRange(location: 6, length: 10), prefix: "- ")
        let (unlisted, _) = MarkdownEdit.prefixLines(listed, NSRange(location: 6, length: 14), prefix: "- ")
        let (h2, _) = MarkdownEdit.heading(text, NSRange(location: 1, length: 0), level: 2)
        let (tagged, _) = MarkdownEdit.tag(text, NSRange(location: 4, length: 10))
        let ok4 = bold == "# T\n**alpha** beta\ngamma" && boldSel == NSRange(location: 6, length: 5) && unbold == text
            && listed == "# T\n- alpha beta\n- gamma" && unlisted == text && h2 == "## T\nalpha beta\ngamma"
            && tagged == "# T\n#alpha-beta\ngamma"
        var passed = [ok1, ok2, ok3, ok4].filter { $0 }.count
        print(ok1 ? "PASS NOT42: Markdown title, tasks, links & tags parsed" : "FAIL NOT42: parse")
        print(ok2 ? "PASS NOT42: WallGroup spatial containment works" : "FAIL NOT42: group")
        print(ok3 ? "PASS NOT42: Arbitrary file attachment metadata works" : "FAIL NOT42: file")
        print(ok4 ? "PASS NOT42: Card format bar edits (bold, list, heading, tag) round-trip" : "FAIL NOT42: format bar edits")
        // The footer shows a friendly folder name, not a truncated /private/... path.
        let footer = NoteStore.folderFooterLabel(for: URL(fileURLWithPath: "/private/tmp/x/NOT42/Notes"))
        let footer2 = NoteStore.folderFooterLabel(for: URL(fileURLWithPath: "/private/tmp/x/Ideas"))
        let ok5 = !footer.contains("/") && footer.contains("Markdown") && !footer2.contains("/") && footer2.contains("Ideas")
        print(ok5 ? "PASS NOT42: Folder footer names the folder without a raw path" : "FAIL NOT42: folder footer shows a path: \(footer)")
        if ok5 { passed += 1 }
        // Regression (2026-12-20): links were drawn centre to centre, so the curve crossed both cards' text.
        func onEdge(_ p: CGPoint, _ r: CGRect) -> Bool {
            let inX = p.x >= r.minX && p.x <= r.maxX, inY = p.y >= r.minY && p.y <= r.maxY
            return (inY && (p.x == r.minX || p.x == r.maxX)) || (inX && (p.y == r.minY || p.y == r.maxY))
        }
        let plan = CGRect(x: 240, y: 0, width: 268, height: 260), ideas = CGRect(x: 520, y: 345, width: 268, height: 200)
        let side = CGRect(x: 900, y: 40, width: 268, height: 150)
        let down = WallLinkGeometry(from: plan, to: ideas), right = WallLinkGeometry(from: plan, to: side)
        let back = WallLinkGeometry(from: ideas, to: plan)
        let ok6 = onEdge(down.start, plan) && onEdge(down.end, ideas) && down.start.y == plan.maxY && down.end.y == ideas.minY
            && right.start.x == plan.maxX && right.end.x == side.minX && back.start.y == ideas.minY && back.end.y == plan.maxY
            && !plan.insetBy(dx: 1, dy: 1).contains(down.start) && !ideas.insetBy(dx: 1, dy: 1).contains(down.end)
        print(ok6 ? "PASS NOT42: Links start and end on the facing card edges" : "FAIL NOT42: link anchors \(down.start) → \(down.end)")
        if ok6 { passed += 1 }
        // Import, export and folder sync (temporary data folder; see NotInterchangeSelfTest).
        var total = 6
        NotInterchangeSelfTest.run { ok, name in
            total += 1
            if ok { passed += 1 }
            print(ok ? "PASS NOT42: \(name)" : "FAIL NOT42: \(name)")
        }
        print("NOT42 self-test: \(passed)/\(total) passed")
        return passed == total ? 0 : 1
    }
}

final class NotAppDelegate: NSObject, NSApplicationDelegate, NSMenuItemValidation {
    private var window: NSWindow?

    private func item(_ title: String, _ cmd: NotCommand, _ key: String, _ mods: NSEvent.ModifierFlags = .command) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: #selector(runCommand(_:)), keyEquivalent: key)
        it.keyEquivalentModifierMask = mods
        it.target = self
        it.representedObject = cmd.rawValue
        return it
    }

    private func action(_ title: String, _ sel: Selector, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: sel, keyEquivalent: key)
        it.keyEquivalentModifierMask = mods
        it.target = self
        return it
    }

    @objc private func importNotes() { NotFiles.runImportPanel(wall: NotSelection.wallId) }
    @objc private func importAppleNotes() { NotFiles.importAppleNotes() }
    @objc private func exportNoteMarkdown() { if let n = NotSelection.note { NotFiles.exportNote(n, as: .markdown) } }
    @objc private func exportNotePDF() { if let n = NotSelection.note { NotFiles.exportNote(n, as: .pdf) } }
    @objc private func exportNoteText() { if let n = NotSelection.note { NotFiles.exportNote(n, as: .text) } }
    @objc private func exportWallZip() {
        let store = NoteStore.shared
        let id = NotSelection.wallId ?? store.defaultWallId
        NotFiles.exportZip(store.notes(onWall: id), name: store.walls.first { $0.id == id }?.title ?? "NOT42", byWall: false)
    }
    @objc private func exportAllZip() { NotFiles.exportZip(NoteStore.shared.notes, name: "NOT42", byWall: true) }
    @objc private func chooseSyncFolder() { NotFolderSync.shared.choose() }
    @objc private func syncFolderNow() { NotFolderSync.shared.sync() }
    @objc private func stopSyncFolder() { NotFolderSync.shared.stop() }

    func applicationDidBecomeActive(_ notification: Notification) {
        if NotFolderSync.shared.isOn { NotFolderSync.shared.sync() }
    }

    @objc private func runCommand(_ sender: NSMenuItem) {
        NotificationCenter.default.post(name: NotCommand.notification, object: sender.representedObject as? String)
    }

    func validateMenuItem(_ menuItem: NSMenuItem) -> Bool {
        switch menuItem.action {
        case #selector(exportNoteMarkdown), #selector(exportNotePDF), #selector(exportNoteText): return NotSelection.note != nil
        case #selector(exportAllZip), #selector(exportWallZip): return !NoteStore.shared.notes.isEmpty
        case #selector(syncFolderNow), #selector(stopSyncFolder): return NotFolderSync.shared.isOn
        default: break
        }
        if menuItem.representedObject as? String == NotCommand.deleteCard.rawValue {
            // ⌘⌫ belongs to the text while a card or field is being edited.
            return !(NSApp.keyWindow?.firstResponder is NSText)
        }
        return true
    }

    func applicationWillFinishLaunching(_ notification: Notification) {
        let main = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "NOT42")
        appMenu.addItem(withTitle: L("About NOT42"), action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        AppUpdate.shared.add(to: appMenu)
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: L("Hide NOT42"), action: #selector(NSApplication.hide(_:)), keyEquivalent: "h")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: L("Quit NOT42"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)

        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: L("File"))
        fileMenu.addItem(item(L("New Card"), .newCard, "n"))
        fileMenu.addItem(item(L("New Wall"), .newWall, "n", [.command, .shift]))
        fileMenu.addItem(item(L("Group Cards"), .newGroup, "g", [.command, .option]))
        fileMenu.addItem(.separator())
        fileMenu.addItem(action(L("Import…"), #selector(importNotes), "i", [.command, .shift]))
        fileMenu.addItem(action(L("Import from Apple Notes…"), #selector(importAppleNotes)))
        let exportNote = NSMenuItem(title: L("Export Note"), action: nil, keyEquivalent: "")
        let exportMenu = NSMenu(title: L("Export Note"))
        exportMenu.addItem(action(L("Markdown (.md)…"), #selector(exportNoteMarkdown)))
        exportMenu.addItem(action(L("PDF…"), #selector(exportNotePDF)))
        exportMenu.addItem(action(L("Plain Text (.txt)…"), #selector(exportNoteText)))
        exportNote.submenu = exportMenu
        fileMenu.addItem(exportNote)
        fileMenu.addItem(action(L("Export Wall as Zip…"), #selector(exportWallZip)))
        fileMenu.addItem(action(L("Export All Notes as Zip…"), #selector(exportAllZip)))
        fileMenu.addItem(.separator())
        fileMenu.addItem(action(L("Sync with Notes Folder…"), #selector(chooseSyncFolder)))
        fileMenu.addItem(action(L("Sync Notes Folder Now"), #selector(syncFolderNow)))
        fileMenu.addItem(action(L("Stop Syncing Notes Folder"), #selector(stopSyncFolder)))
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: L("Close Window"), action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)

        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: L("Edit"))
        editMenu.addItem(withTitle: L("Undo"), action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: L("Redo"), action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: L("Cut"), action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: L("Copy"), action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: L("Paste"), action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: L("Select All"), action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editMenu.addItem(.separator())
        editMenu.addItem(item(L("Delete Card"), .deleteCard, "\u{8}"))
        editItem.submenu = editMenu
        main.addItem(editItem)

        let viewItem = NSMenuItem()
        let viewMenu = NSMenu(title: L("View"))
        viewMenu.addItem(item(L("Wall"), .showWall, "1"))
        viewMenu.addItem(item(L("List"), .showList, "2"))
        viewMenu.addItem(.separator())
        viewMenu.addItem(item(L("Zoom In"), .zoomIn, "="))
        viewMenu.addItem(item(L("Zoom Out"), .zoomOut, "-"))
        viewMenu.addItem(item(L("Actual Size"), .actualSize, "0"))
        viewMenu.addItem(.separator())
        let commands = NSMenuItem(title: L("Commands…"), action: #selector(CommandPalette.showCommandPaletteAction(_:)), keyEquivalent: "o")
        commands.keyEquivalentModifierMask = [.command, .shift]
        commands.target = CommandPalette.shared
        viewMenu.addItem(commands)
        viewItem.submenu = viewMenu
        main.addItem(viewItem)

        let winItem = NSMenuItem()
        let winMenu = NSMenu(title: L("Window"))
        winMenu.addItem(withTitle: L("Minimize"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winItem.submenu = winMenu
        main.addItem(winItem)
        NSApp.windowsMenu = winMenu

        NSApp.mainMenu = main
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1260, height: 780),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "NOT42"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 860, height: 540)
        win.contentViewController = NSHostingController(rootView: NotRootView())
        win.center()
        win.makeKeyAndOrderFront(nil)
        self.window = win
        NotFolderSync.shared.startTimer()
        DebugSnapshot.scheduleIfRequested()
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main
enum Not42Entry {
    static func main() {
        Localization.register(rows: not42Strings)
        if CommandLine.arguments.contains("--selftest") { exit(NotSelfTest.run()) }
        let app = NSApplication.shared; let delegate = NotAppDelegate(); app.delegate = delegate; app.setActivationPolicy(.regular); app.run()
    }
}
