import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Data Model (Plain `.md` files + Spatial Wall, Groups & Any-File Attachments in `.not42-meta.json`)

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
}

enum NoteKind: String, CaseIterable, Codable {
    case note      // Заметка (Markdown)
    case checklist // Чек-лист (Задачи)
    case sticky    // Стикер (Быстрая мысль)
    case link      // Ссылка (Веб-закладка)
    case file      // Любой файл (PDF, фото, видео, архив, код...)

    var label: String {
        switch self {
        case .note: return "Заметка"
        case .checklist: return "Чек-лист"
        case .sticky: return "Стикер"
        case .link: return "Ссылка"
        case .file: return "Файл"
        }
    }

    var icon: String {
        switch self {
        case .note: return "doc.text"
        case .checklist: return "checklist"
        case .sticky: return "square.and.pencil"
        case .link: return "link"
        case .file: return "paperclip"
        }
    }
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

    let folderURL: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("NOT42/Notes", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    let filesURL: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("NOT42/Files", isDirectory: true)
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
        }
    }

    private func savePrefs() {
        prefs.positions = wallPositions
        prefs.links = wallLinks
        prefs.groups = wallGroups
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
        var tagSet = Set<String>()
        var linkSet = Set<String>()
        var detectedURL = linkURL
        var openT = 0, doneT = 0
        for rawLine in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let line = rawLine.trimmingCharacters(in: .whitespaces)
            if title == url.deletingPathExtension().lastPathComponent, line.hasPrefix("# ") {
                let h = String(line.dropFirst(2)).trimmingCharacters(in: .whitespaces)
                if !h.isEmpty { title = h }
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

    @discardableResult
    func createNote(
        title: String = "Новая заметка",
        body: String? = nil,
        kind: NoteKind = .note,
        tint: NoteTint = .none,
        linkURL: String? = nil,
        attachment: FileAttachmentMeta? = nil,
        at point: WallPoint? = nil
    ) -> NoteItem {
        let stem = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == " " }.replacingOccurrences(of: " ", with: "-")
        let suffix = "\(Int(Date().timeIntervalSince1970))-\(Int.random(in: 100...999))"
        let url = folderURL.appendingPathComponent((stem.isEmpty ? "note" : String(stem.prefix(32))) + "-\(suffix).md")
        let defaultBody: String = {
            switch kind {
            case .note: return "# \(title)\n\n"
            case .checklist: return "# \(title)\n\n- [ ] Первая задача\n- [ ] Вторая задача\n"
            case .sticky: return "# \(title)\n\nКороткая мысль или идея…"
            case .link: return "# \(title)\n\n\(linkURL ?? "https://")\n\nКомментарий к ссылке"
            case .file: return "# \(title)\n\nВложенный файл: \(attachment?.originalName ?? title)\n"
            }
        }()
        let content = body ?? defaultBody
        try? content.write(to: url, atomically: true, encoding: .utf8)
        let k = url.lastPathComponent
        prefs.tints[k] = tint
        prefs.kinds[k] = kind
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
    func attachAnyFile(from sourceURL: URL, at point: WallPoint? = nil) -> NoteItem? {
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
            body: "# \(origName)\n\nФайл: `\(origName)` (\(ByteCountFormatter.string(fromByteCount: size, countStyle: .file)))\n",
            kind: .file,
            tint: .none,
            attachment: meta,
            at: point
        )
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
            save(url: a.url, newText: a.body.trimmingCharacters(in: .whitespacesAndNewlines) + "\n\nСм. [[\(b.title)]]\n")
        }
    }

    // MARK: - Wall Groups (Figma Sections / Miro Frames)

    @discardableResult
    func createGroup(title: String = "Новая группа", tint: NoteTint = .sky, at point: WallPoint, size: CGSize = CGSize(width: 620, height: 360)) -> WallGroup {
        let g = WallGroup(id: UUID().uuidString, title: title, tint: tint, x: point.x, y: point.y, width: size.width, height: size.height)
        wallGroups.append(g)
        savePrefs()
        return g
    }

    func moveGroup(id: String, delta: CGSize) {
        guard let idx = wallGroups.firstIndex(where: { $0.id == id }) else { return }
        let oldFrame = wallGroups[idx].frame
        wallGroups[idx].x += delta.width
        wallGroups[idx].y += delta.height
        // Move every note whose anchor center lies inside this group!
        for n in notes {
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
        return notes.filter { n in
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
        savePrefs()
        try? FileManager.default.removeItem(at: note.url)
        reload()
    }

    func allTags() -> [String] { Array(Set(notes.flatMap(\.tags))).sorted() }

    private func seedWelcome() {
        createGroup(title: "Запуск OFF42", tint: .amber, at: WallPoint(x: 40, y: 36), size: CGSize(width: 620, height: 340))

        let n1 = createNote(title: "План запуска OFF42", body: """
        # План запуска OFF42

        - [x] Видеоплеер в IMG42
        - [x] Голосовые и видеозвонки в COM42
        - [ ] Проверить почту в EML42
        - [ ] Запланировать релиз #off42 #план
        """, kind: .checklist, tint: .amber, at: WallPoint(x: 68, y: 92))

        let n2 = createNote(title: "Идея для Стены", body: """
        # Идея для Стены

        Перетаскивайте любые файлы (PDF, фото, видео, архивы) прямо из Finder на Стену. Двигайте и масштабируйте полотно как в Figma. #дизайн
        """, kind: .sticky, tint: .sky, at: WallPoint(x: 372, y: 96))

        let n3 = createNote(title: "Портал OFF42", body: """
        # Портал OFF42

        https://com.off42.cc

        Быстрые созвоны без установки — прямо из браузера. #off42
        """, kind: .link, tint: .mint, linkURL: "https://com.off42.cc", at: WallPoint(x: 710, y: 92))

        connect(n1, to: n2)
        connect(n2, to: n3)
    }
}

// MARK: - Sidebar Filter Selection

enum SidebarFilter: Hashable {
    case all
    case kind(NoteKind)
    case group(String)
    case tag(String)
}

enum NotViewStyle: String, CaseIterable {
    case wall = "Стена"
    case list = "Список"
}

// MARK: - SwiftUI Root View («Стена» & «Список», Zero Pills!)

struct NotRootView: View {
    @Environment(\.colorScheme) private var scheme
    @ObservedObject var store = NoteStore.shared
    @State private var sidebarFilter: SidebarFilter = .all
    @State private var selectedNoteURL: URL? = nil
    @State private var searchText = ""
    @State private var viewStyle: NotViewStyle = .wall
    @State private var editorMode: Int = 0 // 0 = Редактор, 1 = Просмотр
    @State private var editingText = ""
    @State private var connectMode = false
    @State private var connectSource: NoteItem? = nil

    // Figma-style Infinite Canvas Viewport State
    @State private var pan: CGSize = .zero
    @State private var panDrag: CGSize = .zero
    @State private var zoom: CGFloat = 1.0
    @State private var viewportSize: CGSize = CGSize(width: 1000, height: 700)
    @State private var eventMonitor: Any? = nil
    @State private var isDropTargeted = false

    // Link creation popover
    @State private var showLinkSheet = false
    @State private var draftLinkTitle = ""
    @State private var draftLinkURL = "https://"

    private let accent = Color(red: 0.85, green: 0.47, blue: 0.02)
    private let minZoom: CGFloat = 0.35
    private let maxZoom: CGFloat = 2.20

    var filteredNotes: [NoteItem] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        let base: [NoteItem] = {
            switch sidebarFilter {
            case .all:
                return store.notes
            case .kind(let k):
                return store.notes.filter { $0.kind == k }
            case .group(let gid):
                guard let g = store.wallGroups.first(where: { $0.id == gid }) else { return store.notes }
                return store.notes(in: g)
            case .tag(let t):
                return store.notes.filter { $0.tags.contains(t) }
            }
        }()
        return base.filter { n in
            q.isEmpty || n.title.lowercased().contains(q) || n.body.lowercased().contains(q)
                || (n.attachment?.originalName.lowercased().contains(q) ?? false)
        }
    }

    var currentNote: NoteItem? {
        store.notes.first(where: { $0.url == selectedNoteURL }) ?? filteredNotes.first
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

    private func focusGroup(_ g: WallGroup) {
        withAnimation(.easeOut(duration: 0.22)) {
            zoom = 1.0
            pan = CGSize(
                width: viewportSize.width * 0.5 - CGFloat(g.x + g.width * 0.5),
                height: viewportSize.height * 0.5 - CGFloat(g.y + g.height * 0.5)
            )
        }
    }

    var body: some View {
        NavigationSplitView {
            List(selection: $sidebarFilter) {
                Section("ЗАМЕТКИ") {
                    Label("Все (\(store.notes.count))", systemImage: "square.grid.2x2")
                        .tag(SidebarFilter.all)
                }
                Section("ФОРМАТЫ") {
                    ForEach(NoteKind.allCases, id: \.self) { k in
                        let cnt = store.notes.filter { $0.kind == k }.count
                        Label("\(k.label) (\(cnt))", systemImage: k.icon)
                            .tag(SidebarFilter.kind(k))
                    }
                }
                if !store.wallGroups.isEmpty {
                    Section("ГРУППЫ") {
                        ForEach(store.wallGroups) { g in
                            HStack(spacing: 7) {
                                RoundedRectangle(cornerRadius: 2.5)
                                    .fill(g.tint.dot)
                                    .frame(width: 8, height: 8)
                                Text(g.title)
                                    .lineLimit(1)
                                Spacer()
                                Text("\(store.notes(in: g).count)")
                                    .font(.caption2)
                                    .foregroundStyle(.secondary)
                            }
                            .tag(SidebarFilter.group(g.id))
                        }
                    }
                }
                if !store.allTags().isEmpty {
                    Section("ТЕГИ") {
                        ForEach(store.allTags(), id: \.self) { tag in
                            Label("#\(tag)", systemImage: "number")
                                .foregroundStyle(accent)
                                .tag(SidebarFilter.tag(tag))
                        }
                    }
                }
            }
            .listStyle(.sidebar)
            .searchable(text: $searchText, placement: .sidebar, prompt: "Поиск заметок…")
            .onChange(of: sidebarFilter) { _, newFilter in
                if case .group(let gid) = newFilter, viewStyle == .wall,
                   let g = store.wallGroups.first(where: { $0.id == gid }) {
                    focusGroup(g)
                }
            }
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 0) {
                    Divider()
                    OFF42AccountSidebarFooter()
                    Divider()
                    Button {
                        NSWorkspace.shared.activateFileViewerSelecting([store.folderURL])
                    } label: {
                        HStack(spacing: 6) {
                            Image(systemName: "folder")
                            Text("Папка заметок (.md)").font(.caption)
                            Spacer()
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                }
                .background(.ultraThinMaterial)
            }
            .navigationSplitViewColumnWidth(min: 195, ideal: 220, max: 260)
        } detail: {
            VStack(spacing: 0) {
                // Crisp Flat Mode Bar (NO toolbar pill-in-pill!)
                HStack(spacing: 8) {
                    HStack(spacing: 2) {
                        ForEach(NotViewStyle.allCases, id: \.self) { s in
                            Button {
                                withAnimation(.easeInOut(duration: 0.14)) { viewStyle = s }
                            } label: {
                                Text(s.rawValue)
                                    .font(.system(size: 12.5, weight: viewStyle == s ? .semibold : .medium))
                                    .foregroundStyle(viewStyle == s ? Color.primary : Color.secondary)
                                    .padding(.horizontal, 12)
                                    .padding(.vertical, 5)
                                    .background(
                                        RoundedRectangle(cornerRadius: 6, style: .continuous)
                                            .fill(viewStyle == s ? Color(NSColor.controlBackgroundColor) : Color.clear)
                                    )
                            }
                            .buttonStyle(.plain)
                        }
                    }
                    .padding(3)
                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 8, style: .continuous))

                    if viewStyle == .wall {
                        Text("Перетаскивайте полотно и масштабируйте как в Figma · Перетащите любой файл из Finder")
                            .font(.system(size: 11.5))
                            .foregroundStyle(.secondary)
                            .lineLimit(1)
                    }

                    Spacer()
                }
                .padding(.horizontal, 14)
                .padding(.vertical, 8)
                .background(.bar)
                Divider()

                if viewStyle == .wall {
                    wallCanvasView
                } else {
                    listWorkspaceView
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                OFF42ToolbarIconButton(glyph: .compose, helpText: "Новая заметка (⌘N)") {
                    let n = store.createNote(kind: .note, tint: .none, at: viewportCenterWorld())
                    selectedNoteURL = n.url
                    editingText = n.body
                    if viewStyle == .list { editorMode = 0 }
                }
                .keyboardShortcut("n", modifiers: .command)
            }
        }
        .sheet(isPresented: $showLinkSheet) {
            VStack(alignment: .leading, spacing: 12) {
                Text("Добавить ссылку").font(.headline)
                TextField("Название", text: $draftLinkTitle)
                    .textFieldStyle(.roundedBorder)
                TextField("https://example.com", text: $draftLinkURL)
                    .textFieldStyle(.roundedBorder)
                HStack {
                    Spacer()
                    Button("Отмена") { showLinkSheet = false }
                    Button("Добавить") {
                        let u = draftLinkURL.trimmingCharacters(in: .whitespacesAndNewlines)
                        let t = draftLinkTitle.trimmingCharacters(in: .whitespacesAndNewlines)
                        let fallbackTitle = URL(string: u)?.host ?? "Ссылка"
                        let n = store.createNote(
                            title: t.isEmpty ? fallbackTitle : t,
                            kind: .link,
                            tint: .sky,
                            linkURL: u,
                            at: viewportCenterWorld()
                        )
                        selectedNoteURL = n.url
                        editingText = n.body
                        showLinkSheet = false
                    }
                    .buttonStyle(.borderedProminent)
                    .disabled(draftLinkURL.trimmingCharacters(in: .whitespacesAndNewlines).count < 8)
                }
            }
            .padding(20)
            .frame(width: 360)
        }
        .onAppear {
            if selectedNoteURL == nil, let first = store.notes.first {
                selectedNoteURL = first.url
                editingText = first.body
            }
            installCanvasEventMonitor()
        }
        .onDisappear {
            if let m = eventMonitor {
                NSEvent.removeMonitor(m)
                eventMonitor = nil
            }
        }
    }

    /// Figma-like trackpad scroll-pan & pinch / Cmd+scroll zoom directly on the Wall
    private func installCanvasEventMonitor() {
        guard eventMonitor == nil else { return }
        eventMonitor = NSEvent.addLocalMonitorForEvents(matching: [.scrollWheel, .magnify]) { event in
            guard viewStyle == .wall, !showLinkSheet,
                  let win = event.window, win.sheetParent == nil else { return event }
            let locInWin = event.locationInWindow
            let wallOriginX = max(0, win.contentLayoutRect.width - viewportSize.width)
            // Ignore scroll events over the left sidebar so sidebar still scrolls normally
            guard locInWin.x > wallOriginX else { return event }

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
        panel.title = "Прикрепить любой файл на Стену"
        panel.prompt = "Добавить"
        panel.canChooseFiles = true
        panel.canChooseDirectories = false
        panel.allowsMultipleSelection = true
        // Intentionally NO allowedContentTypes — ANY file is supported!
        if panel.runModal() == .OK {
            var base = viewportCenterWorld()
            for url in panel.urls {
                if let n = store.attachAnyFile(from: url, at: base) {
                    selectedNoteURL = n.url
                    editingText = n.body
                    base.x += 36
                    base.y += 28
                }
            }
        }
    }

    // MARK: - 1. Infinite Figma-Style Wall («Стена»)

    private var wallCanvasView: some View {
        GeometryReader { geo in
            let currentPan = effectivePan
            ZStack(alignment: .bottom) {
                // Infinite procedural dotted background (scales & pans like Figma!)
                Canvas { ctx, size in
                    let rawStep = 24.0 * zoom
                    let step = rawStep < 12 ? rawStep * 2 : rawStep
                    let dotSize: CGFloat = zoom < 0.65 ? 1.5 : 2.0
                    let dotColor = scheme == .dark ? Color.white.opacity(0.11) : Color.black.opacity(0.11)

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
                    let wx = Double((loc.x - currentPan.width) / zoom) - 125
                    let wy = Double((loc.y - currentPan.height) / zoom) - 40
                    let tints: [NoteTint] = [.amber, .sky, .mint, .lavender, .none]
                    let n = store.createNote(
                        title: "Новая мысль",
                        kind: .sticky,
                        tint: tints[store.notes.count % tints.count],
                        at: WallPoint(x: wx, y: wy)
                    )
                    selectedNoteURL = n.url
                    editingText = n.body
                }

                // World Layer (Groups -> Note Cards)
                ZStack(alignment: .topLeading) {
                    // 1. Groups / Sections (Figma Frames)
                    ForEach(store.wallGroups) { group in
                        WallGroupView(
                            group: group,
                            zoom: zoom,
                            count: store.notes(in: group).count,
                            onMoveEnd: { delta in store.moveGroup(id: group.id, delta: delta) },
                            onResizeEnd: { w, h in store.resizeGroup(id: group.id, newWidth: w, newHeight: h) },
                            onRename: { title in store.renameGroup(id: group.id, title: title) },
                            onSetTint: { t in store.setGroupTint(id: group.id, tint: t) },
                            onDelete: { store.deleteGroup(id: group.id) }
                        )
                    }

                    // 2. Draggable Note / Checklist / Sticky / Link / Any-File Cards
                    ForEach(filteredNotes) { note in
                        WallNoteCard(
                            note: note,
                            position: store.wallPositions[note.fileName] ?? WallPoint(x: 64, y: 84),
                            zoom: zoom,
                            connectMode: connectMode,
                            isConnectSource: connectSource?.id == note.id,
                            accent: accent,
                            onMoveEnd: { newPt in store.setPosition(newPt, for: note) },
                            onTapCard: {
                                if connectMode {
                                    if let src = connectSource {
                                        if src.id != note.id {
                                            store.connect(src, to: note)
                                        }
                                        connectSource = nil
                                        connectMode = false
                                    } else {
                                        connectSource = note
                                    }
                                }
                            },
                            onOpenInList: {
                                selectedNoteURL = note.url
                                editingText = note.body
                                viewStyle = .list
                            },
                            onToggleTask: { idx in store.toggleTaskLine(in: note, lineIndex: idx) },
                            onAddTask: { txt in store.appendTask(to: note, text: txt) },
                            onSetTint: { t in store.setTint(note, tint: t) },
                            onDelete: { store.delete(note) }
                        )
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
                .scaleEffect(zoom, anchor: .topLeading)
                .offset(x: currentPan.width, y: currentPan.height)

                // Screen-space Infinite Bezier Connector Threads (never clipped in negative or huge coords!)
                Canvas { ctx, _ in
                    let visibleNames = Set(filteredNotes.map(\.fileName))
                    let strokeColor = scheme == .dark ? Color.indigo.opacity(0.62) : Color.indigo.opacity(0.42)
                    for pair in store.wallLinks where pair.count == 2 {
                        guard visibleNames.contains(pair[0]), visibleNames.contains(pair[1]),
                              let pa = store.wallPositions[pair[0]],
                              let pb = store.wallPositions[pair[1]] else { continue }
                        let a = CGPoint(x: (pa.x + 130) * zoom + currentPan.width, y: (pa.y + 76) * zoom + currentPan.height)
                        let b = CGPoint(x: (pb.x + 130) * zoom + currentPan.width, y: (pb.y + 76) * zoom + currentPan.height)
                        let midX = (a.x + b.x) / 2
                        var p = Path()
                        p.move(to: a)
                        p.addCurve(to: b, control1: CGPoint(x: midX, y: a.y), control2: CGPoint(x: midX, y: b.y))
                        ctx.stroke(p, with: .color(strokeColor), style: StrokeStyle(lineWidth: max(1.2, 2.0 * zoom), lineCap: .round, dash: [6 * zoom, 5 * zoom]))
                    }
                }
                .allowsHitTesting(false)

                // Drop overlay when dragging ANY file from Finder
                if isDropTargeted {
                    RoundedRectangle(cornerRadius: 12, style: .continuous)
                        .strokeBorder(accent, style: StrokeStyle(lineWidth: 2, dash: [8, 6]))
                        .background(accent.opacity(0.06), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
                        .overlay(
                            Text("Отпустите любой файл, чтобы добавить на Стену")
                                .font(.system(size: 14, weight: .semibold))
                                .padding(.horizontal, 16)
                                .padding(.vertical, 10)
                                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
                        )
                        .padding(16)
                        .allowsHitTesting(false)
                }

                // Crisp Architectural Bottom Dock (ZERO PILLS — RoundedRectangle only!)
                HStack(spacing: 4) {
                    dockButton("Заметка", icon: "doc.text") {
                        let n = store.createNote(title: "Новая заметка", kind: .note, tint: .none, at: viewportCenterWorld())
                        selectedNoteURL = n.url; editingText = n.body
                    }
                    dockButton("Чек-лист", icon: "checklist") {
                        let n = store.createNote(title: "Задачи", kind: .checklist, tint: .amber, at: viewportCenterWorld())
                        selectedNoteURL = n.url; editingText = n.body
                    }
                    dockButton("Стикер", icon: "square.and.pencil") {
                        let tints: [NoteTint] = [.amber, .sky, .mint, .lavender, .rose]
                        let n = store.createNote(title: "Мысль", kind: .sticky, tint: tints[store.notes.count % tints.count], at: viewportCenterWorld())
                        selectedNoteURL = n.url; editingText = n.body
                    }
                    dockButton("Ссылка", icon: "link") {
                        draftLinkTitle = ""; draftLinkURL = "https://"
                        showLinkSheet = true
                    }
                    dockButton("Файл", icon: "paperclip") {
                        pickAnyFileAndAttach()
                    }

                    Divider().frame(height: 16).padding(.horizontal, 4)

                    dockButton("Группа", icon: "rectangle.dashed") {
                        let tints: [NoteTint] = [.sky, .amber, .mint, .lavender, .rose]
                        let c = viewportCenterWorld()
                        store.createGroup(
                            title: "Группа \(store.wallGroups.count + 1)",
                            tint: tints[store.wallGroups.count % tints.count],
                            at: WallPoint(x: c.x - 180, y: c.y - 100)
                        )
                    }
                    dockButton(
                        connectMode ? (connectSource == nil ? "1-я карточка…" : "2-я карточка…") : "Связать",
                        icon: "point.topleft.down.curvedto.point.bottomright.up",
                        active: connectMode
                    ) {
                        connectMode.toggle()
                        connectSource = nil
                    }

                    Divider().frame(height: 16).padding(.horizontal, 4)

                    // Figma-style Zoom Controls (clean rectangular buttons)
                    Button {
                        applyZoom(factor: 0.85, anchor: CGPoint(x: geo.size.width * 0.5, y: geo.size.height * 0.5))
                    } label: {
                        Image(systemName: "minus").font(.system(size: 11, weight: .semibold)).frame(width: 24, height: 24)
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut("-", modifiers: .command)
                    .help("Уменьшить (⌘-)")

                    Button {
                        resetViewport()
                    } label: {
                        Text("\(Int(round(zoom * 100)))%")
                            .font(.system(size: 11.5, weight: .medium).monospacedDigit())
                            .frame(minWidth: 42, minHeight: 24)
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut("0", modifiers: .command)
                    .help("Сбросить масштаб и позицию (⌘0)")

                    Button {
                        applyZoom(factor: 1.18, anchor: CGPoint(x: geo.size.width * 0.5, y: geo.size.height * 0.5))
                    } label: {
                        Image(systemName: "plus").font(.system(size: 11, weight: .semibold)).frame(width: 24, height: 24)
                    }
                    .buttonStyle(.plain)
                    .keyboardShortcut("=", modifiers: .command)
                    .help("Увеличить (⌘+)")
                }
                .padding(.horizontal, 8)
                .padding(.vertical, 6)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .overlay(RoundedRectangle(cornerRadius: 10, style: .continuous).stroke(Color.primary.opacity(0.12), lineWidth: 1))
                .shadow(color: .black.opacity(0.14), radius: 14, y: 5)
                .padding(.bottom, 14)
            }
            .clipped()
            .onAppear { viewportSize = geo.size }
            .onChange(of: geo.size) { _, newSize in viewportSize = newSize }
            .onDrop(of: [.fileURL], isTargeted: $isDropTargeted) { providers, dropLoc in
                let wx = Double((dropLoc.x - pan.width) / zoom) - 120
                let wy = Double((dropLoc.y - pan.height) / zoom) - 60
                for (i, provider) in providers.enumerated() {
                    _ = provider.loadObject(ofClass: URL.self) { url, _ in
                        guard let url else { return }
                        DispatchQueue.main.async {
                            store.attachAnyFile(from: url, at: WallPoint(x: wx + Double(i) * 32, y: wy + Double(i) * 24))
                        }
                    }
                }
                return true
            }
        }
    }

    @ViewBuilder
    private func dockButton(_ title: String, icon: String, active: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            HStack(spacing: 5) {
                Image(systemName: icon).font(.system(size: 12, weight: .medium))
                Text(title).font(.system(size: 12, weight: .medium))
            }
            .foregroundStyle(active ? Color.indigo : Color.primary)
            .padding(.horizontal, 9)
            .padding(.vertical, 5)
            .background(
                RoundedRectangle(cornerRadius: 6, style: .continuous)
                    .fill(active ? Color.indigo.opacity(0.15) : Color.primary.opacity(0.05))
            )
        }
        .buttonStyle(.plain)
    }

    // MARK: - 2. Clean List Workspace («Список»)

    private var listWorkspaceView: some View {
        HSplitView {
            // Left: Crisp Notes List
            List(selection: $selectedNoteURL) {
                ForEach(filteredNotes) { note in
                    HStack(spacing: 10) {
                        RoundedRectangle(cornerRadius: 2)
                            .fill(note.tint == .none ? Color.secondary.opacity(0.25) : note.tint.dot)
                            .frame(width: 3, height: 34)
                        Image(systemName: note.kind.icon)
                            .font(.system(size: 12))
                            .foregroundStyle(.secondary)
                            .frame(width: 16)
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 4) {
                                Text(note.title)
                                    .font(.system(size: 13.5, weight: .semibold))
                                    .lineLimit(1)
                                Spacer()
                                if note.isPinned {
                                    Image(systemName: "pin.fill").font(.system(size: 10)).foregroundStyle(accent)
                                }
                            }
                            if let att = note.attachment {
                                Text("\(att.fileExtension) · \(ByteCountFormatter.string(fromByteCount: att.byteSize, countStyle: .file))")
                                    .font(.system(size: 11))
                                    .foregroundStyle(.secondary)
                            } else if note.openTasks + note.doneTasks > 0 {
                                Text("\(note.doneTasks)/\(note.openTasks + note.doneTasks) задач")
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

            // Right: Distraction-free Document / File / Link / Checklist Editor
            if let note = currentNote {
                VStack(spacing: 0) {
                    // Clean Header Row (never wraps or truncates!)
                    HStack(spacing: 10) {
                        Menu {
                            ForEach(NoteKind.allCases, id: \.self) { k in
                                Button { store.setKind(note, kind: k) } label: {
                                    Label(k.label, systemImage: k.icon)
                                }
                            }
                        } label: {
                            HStack(spacing: 5) {
                                Image(systemName: note.kind.icon).font(.system(size: 11.5))
                                Text(note.kind.label).font(.system(size: 12, weight: .medium))
                            }
                            .padding(.horizontal, 8)
                            .padding(.vertical, 4)
                            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                        }
                        .menuStyle(.borderlessButton)
                        .fixedSize()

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
                            }
                        }

                        Spacer()

                        HStack(spacing: 2) {
                            ForEach([(0, "Редактор"), (1, "Просмотр")], id: \.0) { tag, title in
                                Button {
                                    editorMode = tag
                                } label: {
                                    Text(title)
                                        .font(.system(size: 12, weight: editorMode == tag ? .semibold : .medium))
                                        .foregroundStyle(editorMode == tag ? Color.primary : Color.secondary)
                                        .padding(.horizontal, 10)
                                        .padding(.vertical, 4)
                                        .background(
                                            RoundedRectangle(cornerRadius: 5, style: .continuous)
                                                .fill(editorMode == tag ? Color(NSColor.controlBackgroundColor) : Color.clear)
                                        )
                                }
                                .buttonStyle(.plain)
                            }
                        }
                        .padding(2)
                        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 7, style: .continuous))

                        Button { store.togglePin(note) } label: {
                            Image(systemName: note.isPinned ? "pin.fill" : "pin")
                                .foregroundStyle(note.isPinned ? accent : .secondary)
                        }
                        .buttonStyle(.borderless)
                        .help(note.isPinned ? "Открепить" : "Закрепить")

                        OFF42ToolbarIconButton(glyph: .trash, helpText: "Удалить заметку", tint: .red) {
                            store.delete(note)
                            selectedNoteURL = store.notes.first?.url
                            editingText = store.notes.first?.body ?? ""
                        }
                    }
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .background(.bar)

                    // Attachment Banner for ANY file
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
                            Button("Открыть") {
                                NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath))
                            }
                            .buttonStyle(.borderedProminent)
                            .controlSize(.small)
                            Button("В Finder") {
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
                            Image(systemName: "globe").foregroundStyle(.blue)
                            Text(lu).font(.system(size: 12.5)).foregroundStyle(.secondary).lineLimit(1)
                            Spacer()
                            Button("Открыть в браузере") { NSWorkspace.shared.open(u) }
                                .controlSize(.small)
                        }
                        .padding(.horizontal, 18)
                        .padding(.vertical, 8)
                        .background(Color.blue.opacity(0.05))
                    }

                    // Horizontal Scrollable Block Insert Bar (zero truncation, zero pills!)
                    if editorMode == 0 {
                        Divider()
                        ScrollView(.horizontal, showsIndicators: false) {
                            HStack(spacing: 6) {
                                blockChip("H1") { insertBlock("\n# ") }
                                blockChip("H2") { insertBlock("\n## ") }
                                blockChip("Задача") { insertBlock("\n- [ ] ") }
                                blockChip("Список") { insertBlock("\n- ") }
                                blockChip("Цитата") { insertBlock("\n> ") }
                                blockChip("Код") { insertBlock("\n```\n\n```\n") }
                                blockChip("Прикрепить файл") { pickAnyFileAndAttach() }
                                blockChip("Звонок COM42") {
                                    let code = String(UUID().uuidString.prefix(6)).lowercased()
                                    insertBlock("\nЗвонок COM42: https://com.off42.cc/join/note-\(code)\n")
                                }
                            }
                            .padding(.horizontal, 18)
                            .padding(.vertical, 7)
                        }
                    }

                    Divider()

                    if editorMode == 1 {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 11) {
                                if let att = note.attachment, att.isImage, let img = NSImage(contentsOfFile: att.storedPath) {
                                    Image(nsImage: img)
                                        .resizable()
                                        .aspectRatio(contentMode: .fit)
                                        .frame(maxHeight: 340)
                                        .clipShape(RoundedRectangle(cornerRadius: 8, style: .continuous))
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
                                                Image(systemName: checked ? "checkmark.square.fill" : "square")
                                                    .foregroundStyle(checked ? Color.green : accent)
                                                Text(String(t.dropFirst(6))).strikethrough(checked)
                                            }
                                            .font(.system(size: 15))
                                        }
                                        .buttonStyle(.plain)
                                    } else if t.hasPrefix("> ") {
                                        Text(String(t.dropFirst(2)))
                                            .italic()
                                            .padding(.leading, 12)
                                            .overlay(Rectangle().fill(accent).frame(width: 3), alignment: .leading)
                                    } else if !t.isEmpty {
                                        Text(t).font(.system(size: 15))
                                    }
                                }
                            }
                            .frame(maxWidth: 740, alignment: .leading)
                            .padding(32)
                            .frame(maxWidth: .infinity)
                        }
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
            } else {
                ContentUnavailableView("Нет заметок", systemImage: "note.text", description: Text("Нажмите ⌘N чтобы создать заметку."))
            }
        }
    }

    @ViewBuilder
    private func blockChip(_ title: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .buttonStyle(.plain)
            .font(.system(size: 12, weight: .medium))
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
            .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
    }

    private func insertBlock(_ snippet: String) {
        editingText += snippet
        if let n = currentNote { store.save(url: n.url, newText: editingText) }
    }
}

// MARK: - Wall Group / Section Frame (Figma-style grouping)

private struct WallGroupView: View {
    let group: WallGroup
    let zoom: CGFloat
    let count: Int
    var onMoveEnd: (CGSize) -> Void
    var onResizeEnd: (Double, Double) -> Void
    var onRename: (String) -> Void
    var onSetTint: (NoteTint) -> Void
    var onDelete: () -> Void

    @State private var dragDelta: CGSize = .zero
    @State private var resizeDelta: CGSize = .zero
    @State private var hovered = false
    @State private var isEditingTitle = false
    @State private var draftTitle = ""

    var body: some View {
        let w = max(280, group.width + resizeDelta.width)
        let h = max(200, group.height + resizeDelta.height)

        ZStack(alignment: .bottomTrailing) {
            VStack(alignment: .leading, spacing: 0) {
                // Draggable Group Header
                HStack(spacing: 8) {
                    RoundedRectangle(cornerRadius: 2.5)
                        .fill(group.tint.dot)
                        .frame(width: 9, height: 9)

                    if isEditingTitle {
                        TextField("Название группы", text: $draftTitle, onCommit: {
                            onRename(draftTitle)
                            isEditingTitle = false
                        })
                        .textFieldStyle(.plain)
                        .font(.system(size: 13, weight: .bold))
                        .frame(maxWidth: 220)
                    } else {
                        Text(group.title)
                            .font(.system(size: 13, weight: .bold))
                            .onTapGesture(count: 2) {
                                draftTitle = group.title
                                isEditingTitle = true
                            }
                    }

                    Text("\(count)")
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 5)
                        .padding(.vertical, 1)
                        .background(Color.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: 4))

                    Spacer()

                    if hovered {
                        HStack(spacing: 5) {
                            ForEach(NoteTint.allCases, id: \.self) { t in
                                RoundedRectangle(cornerRadius: 2.5)
                                    .fill(t.dot)
                                    .frame(width: 10, height: 10)
                                    .onTapGesture { onSetTint(t) }
                            }
                            Button(action: onDelete) {
                                Image(systemName: "xmark")
                                    .font(.system(size: 10, weight: .semibold))
                                    .foregroundStyle(.secondary)
                            }
                            .buttonStyle(.plain)
                            .help("Удалить группу (заметки останутся)")
                        }
                    }
                }
                .padding(.horizontal, 12)
                .padding(.vertical, 8)
                .background(group.tint.border.opacity(0.28))
                .contentShape(Rectangle())
                .gesture(
                    DragGesture()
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
            .background(group.tint.groupFill)
            .clipShape(RoundedRectangle(cornerRadius: 12, style: .continuous))
            .overlay(
                RoundedRectangle(cornerRadius: 12, style: .continuous)
                    .strokeBorder(group.tint.border, style: StrokeStyle(lineWidth: 1.5, dash: [6, 4]))
            )

            // Bottom-Right Resize Handle
            Image(systemName: "arrow.up.left.and.arrow.down.right")
                .font(.system(size: 9, weight: .semibold))
                .foregroundStyle(.secondary)
                .padding(6)
                .contentShape(Rectangle())
                .gesture(
                    DragGesture()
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
        .offset(x: group.x + dragDelta.width, y: group.y + dragDelta.height)
        .onHover { hovered = $0 }
    }
}

// MARK: - Draggable Multi-Format Wall Card Component (Zero Pills!)

private struct WallNoteCard: View {
    let note: NoteItem
    let position: WallPoint
    let zoom: CGFloat
    let connectMode: Bool
    let isConnectSource: Bool
    let accent: Color
    var onMoveEnd: (WallPoint) -> Void
    var onTapCard: () -> Void
    var onOpenInList: () -> Void
    var onToggleTask: (Int) -> Void
    var onAddTask: (String) -> Void
    var onSetTint: (NoteTint) -> Void
    var onDelete: () -> Void

    @State private var dragOffset: CGSize = .zero
    @State private var hovered = false
    @State private var newTaskText = ""

    private var cardWidth: CGFloat {
        switch note.kind {
        case .sticky: return 224
        case .file: return 256
        default: return 268
        }
    }

    var body: some View {
        let lines = note.body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        let cardBg: Color = {
            if note.kind == .sticky { return note.tint.stickyFill }
            return note.tint == .none ? Color(NSColor.controlBackgroundColor) : note.tint.color
        }()

        VStack(alignment: .leading, spacing: 9) {
            // Card Header
            HStack(alignment: .top, spacing: 6) {
                if note.kind != .sticky {
                    Image(systemName: note.kind.icon)
                        .font(.system(size: 11.5, weight: .semibold))
                        .foregroundStyle(note.kind == .link ? Color.blue : .secondary)
                        .padding(.top, 2)
                }
                Text(note.title)
                    .font(.system(size: note.kind == .sticky ? 15.5 : 14.5, weight: .bold))
                    .foregroundStyle(note.kind == .sticky ? Color.black.opacity(0.88) : Color.primary)
                    .lineLimit(2)
                Spacer(minLength: 4)
                if hovered {
                    Button(action: onOpenInList) {
                        Image(systemName: "arrow.up.left.and.arrow.down.right")
                            .font(.system(size: 11, weight: .medium))
                            .foregroundStyle(note.kind == .sticky ? Color.black.opacity(0.6) : .secondary)
                    }
                    .buttonStyle(.plain)
                    .help("Открыть в Списке")
                }
            }

            // Format-Specific Body
            switch note.kind {
            case .file:
                if let att = note.attachment {
                    if att.isImage, let img = NSImage(contentsOfFile: att.storedPath) {
                        Image(nsImage: img)
                            .resizable()
                            .aspectRatio(contentMode: .fill)
                            .frame(maxWidth: .infinity, minHeight: 110, maxHeight: 150)
                            .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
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
                        .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: 7, style: .continuous))
                    }

                    HStack(spacing: 6) {
                        Button("Открыть") {
                            NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath))
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 11, weight: .semibold))
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(accent.opacity(0.16), in: RoundedRectangle(cornerRadius: 5, style: .continuous))

                        Button("В Finder") {
                            NSWorkspace.shared.activateFileViewerSelecting([URL(fileURLWithPath: att.storedPath)])
                        }
                        .buttonStyle(.plain)
                        .font(.system(size: 11, weight: .medium))
                        .foregroundStyle(.secondary)
                        .padding(.horizontal, 8)
                        .padding(.vertical, 4)
                        .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                    }
                }

            case .link:
                if let lu = note.linkURL {
                    let host = URL(string: lu)?.host ?? lu
                    HStack(spacing: 6) {
                        Image(systemName: "globe").font(.system(size: 11)).foregroundStyle(.blue)
                        Text(host).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.blue).lineLimit(1)
                        Spacer()
                        if let u = URL(string: lu) {
                            Button("Открыть") { NSWorkspace.shared.open(u) }
                                .buttonStyle(.plain)
                                .font(.system(size: 11, weight: .semibold))
                                .padding(.horizontal, 7)
                                .padding(.vertical, 3)
                                .background(Color.blue.opacity(0.14), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                        }
                    }
                    .padding(7)
                    .background(Color.blue.opacity(0.06), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                }
                noteLinesPreview(lines: lines, maxCount: 4, isSticky: false)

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
                        Text("\(note.doneTasks)/\(total)")
                            .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                            .foregroundStyle(.secondary)
                    }
                }
                noteLinesPreview(lines: lines, maxCount: 7, isSticky: false)
                HStack(spacing: 5) {
                    TextField("+ задача…", text: $newTaskText, onCommit: {
                        onAddTask(newTaskText)
                        newTaskText = ""
                    })
                    .textFieldStyle(.plain)
                    .font(.system(size: 11.5))
                    .padding(.horizontal, 7)
                    .padding(.vertical, 4)
                    .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                }

            case .sticky:
                noteLinesPreview(lines: lines, maxCount: 6, isSticky: true)

            case .note:
                noteLinesPreview(lines: lines, maxCount: 7, isSticky: false)
            }

            // Rectangular Tag Chips (NO pills!)
            if !note.tags.isEmpty {
                HStack(spacing: 5) {
                    ForEach(note.tags.prefix(3), id: \.self) { tg in
                        Text("#\(tg)")
                            .font(.system(size: 10.5, weight: .medium))
                            .foregroundStyle(note.kind == .sticky ? Color.black.opacity(0.68) : .secondary)
                            .padding(.horizontal, 6)
                            .padding(.vertical, 2)
                            .background(Color.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                    }
                }
            }

            if hovered {
                HStack(spacing: 6) {
                    ForEach(NoteTint.allCases, id: \.self) { t in
                        RoundedRectangle(cornerRadius: 2.5, style: .continuous)
                            .fill(t.dot)
                            .frame(width: 10, height: 10)
                            .onTapGesture { onSetTint(t) }
                    }
                    Spacer()
                    Button(action: onDelete) {
                        Image(systemName: "trash").font(.system(size: 11)).foregroundStyle(.red.opacity(0.85))
                    }
                    .buttonStyle(.plain)
                }
                .padding(.top, 2)
            }
        }
        .padding(14)
        .frame(width: cardWidth, alignment: .topLeading)
        .frame(minHeight: note.kind == .sticky ? 168 : nil, alignment: .topLeading)
        .background(cardBg)
        .background(.regularMaterial)
        .clipShape(RoundedRectangle(cornerRadius: note.kind == .sticky ? 6 : 10, style: .continuous))
        .overlay(
            RoundedRectangle(cornerRadius: note.kind == .sticky ? 6 : 10, style: .continuous)
                .stroke(isConnectSource ? Color.indigo : note.tint.border, lineWidth: isConnectSource ? 2 : 1)
        )
        .overlay {
            if connectMode {
                RoundedRectangle(cornerRadius: note.kind == .sticky ? 6 : 10, style: .continuous)
                    .fill(isConnectSource ? Color.indigo.opacity(0.14) : Color.indigo.opacity(0.04))
                    .contentShape(Rectangle())
                    .onTapGesture { onTapCard() }
            }
        }
        .shadow(color: .black.opacity(dragOffset == .zero ? 0.08 : 0.20), radius: dragOffset == .zero ? 8 : 16, y: dragOffset == .zero ? 4 : 9)
        .offset(x: position.x + dragOffset.width, y: position.y + dragOffset.height)
        .onHover { hovered = $0 }
        .onTapGesture(count: 2) {
            guard !connectMode else { return }
            if note.kind == .file, let att = note.attachment {
                NSWorkspace.shared.open(URL(fileURLWithPath: att.storedPath))
            } else {
                onOpenInList()
            }
        }
        .gesture(
            DragGesture()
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
                }
        )
    }

    @ViewBuilder
    private func noteLinesPreview(lines: [String], maxCount: Int, isSticky: Bool) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(lines.enumerated().prefix(maxCount)), id: \.offset) { idx, raw in
                let t = raw.trimmingCharacters(in: .whitespaces)
                if t.hasPrefix("# ") || t.isEmpty || (note.kind == .link && (t.hasPrefix("https://") || t.hasPrefix("http://"))) {
                    EmptyView()
                } else if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                    let checked = !t.hasPrefix("- [ ] ")
                    Button { onToggleTask(idx) } label: {
                        HStack(alignment: .top, spacing: 6) {
                            Image(systemName: checked ? "checkmark.square.fill" : "square")
                                .font(.system(size: 12))
                                .foregroundStyle(checked ? Color.green : accent)
                            Text(String(t.dropFirst(6)))
                                .font(.system(size: 12.5))
                                .strikethrough(checked)
                                .foregroundStyle(checked ? .secondary : (isSticky ? Color.black.opacity(0.82) : .primary))
                                .lineLimit(2)
                        }
                    }
                    .buttonStyle(.plain)
                } else {
                    Text(t)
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
        let g = WallGroup(id: "g1", title: "Спринт", tint: .sky, x: 0, y: 0, width: 400, height: 300)
        let ok2 = g.frame.contains(CGPoint(x: 150, y: 120)) && !g.frame.contains(CGPoint(x: 500, y: 120))
        let att = FileAttachmentMeta(storedPath: "/tmp/demo.pdf", originalName: "demo.pdf", fileExtension: "PDF", byteSize: 4096, isImage: false)
        let f = NoteStore.parseNote(url: URL(fileURLWithPath: "/tmp/f.md"), text: "# demo.pdf", modified: Date(), kind: .file, attachment: att)
        let ok3 = f.kind == .file && f.attachment?.fileExtension == "PDF"
        let passed = (ok1 ? 1 : 0) + (ok2 ? 1 : 0) + (ok3 ? 1 : 0)
        print(ok1 ? "PASS NOT42: Markdown title, tasks, links & tags parsed" : "FAIL NOT42: parse")
        print(ok2 ? "PASS NOT42: WallGroup spatial containment works" : "FAIL NOT42: group")
        print(ok3 ? "PASS NOT42: Arbitrary file attachment metadata works" : "FAIL NOT42: file")
        print("NOT42 self-test: \(passed)/3 passed")
        return passed == 3 ? 0 : 1
    }
}

final class NotAppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?

    func applicationWillFinishLaunching(_ notification: Notification) {
        let main = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "NOT42")
        appMenu.addItem(withTitle: "О программе NOT42", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Завершить NOT42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)

        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "Файл")
        fileMenu.addItem(withTitle: "Закрыть окно", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)

        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: "Правка")
        editMenu.addItem(withTitle: "Отменить", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Повторить", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "Вырезать", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Копировать", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Вставить", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Выделить всё", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = editMenu
        main.addItem(editItem)

        let winItem = NSMenuItem()
        let winMenu = NSMenu(title: "Окно")
        winMenu.addItem(withTitle: "Свернуть", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winItem.submenu = winMenu
        main.addItem(winItem)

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
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main
enum Not42Entry {
    static func main() {
        if CommandLine.arguments.contains("--selftest") { exit(NotSelfTest.run()) }
        let app = NSApplication.shared; let delegate = NotAppDelegate(); app.delegate = delegate; app.setActivationPolicy(.regular); app.run()
    }
}
