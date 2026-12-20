import Foundation
import Observation
import PDFKit
import UIKit

/// Where a file lives, as the document browser and the editor's status line name it.
enum FileLocation: String, Codable, CaseIterable {
    /// iCloud Drive (a file provider folder under Mobile Documents).
    case iCloud
    /// This device: the app's own Documents folder ("On My iPhone › DOC42" in Files) or a local provider folder.
    case device

    var title: String {
        switch self {
        case .iCloud: return tr("browser_icloud")
        case .device: return UIDevice.current.userInterfaceIdiom == .pad ? tr("browser_on_ipad") : tr("browser_on_iphone")
        }
    }

    static func of(_ url: URL) -> FileLocation {
        url.standardizedFileURL.path.contains("/Mobile Documents/") ? .iCloud : .device
    }
}

/// A file the user opened, kept across launches: a bookmark to the file where it lives (edited in place), when it
/// was last opened, whether it is pinned, and the first part of its text for "search by name and text".
struct RecentEntry: Codable, Identifiable, Equatable {
    var id = UUID()
    var name: String
    var bookmark: Data
    var path: String
    var folder: String
    var location: FileLocation
    var section: String
    var opened: Date
    var pinned = false
    var text = ""
}

/// The recent files of this app, pinned first, then the most recently opened. Stored as JSON in Application
/// Support (no UserDefaults); bookmarks keep access to files in other apps' folders and iCloud Drive.
@MainActor
@Observable
final class RecentStore {
    private(set) var entries: [RecentEntry] = []
    private let storage: URL?
    /// Entries kept per app; pinned ones are never dropped.
    static let limit = 60
    /// Characters of a file's text kept for search.
    nonisolated static let textLimit = 4000

    init(storage: URL?) {
        self.storage = storage
        if let storage, let data = try? Data(contentsOf: storage),
           let decoded = try? JSONDecoder().decode([RecentEntry].self, from: data) {
            // One entry per file, even if an older version recorded it under the previous app container.
            var seen = Set<String>()
            entries = decoded.sorted { $0.opened > $1.opened }.filter { seen.insert(Self.key($0.path)).inserted }
        }
    }

    /// A file's identity in the list: its path, with the app's own container (which iOS moves when the app is
    /// reinstalled or updated) written as "~", so a file in the app's Documents keeps one entry.
    nonisolated static func key(_ path: String) -> String {
        guard let range = path.range(of: "/Data/Application/[0-9A-Fa-f-]{36}/", options: .regularExpression) else { return path }
        return "~/" + path[range.upperBound...]
    }

    nonisolated static func defaultStorage() -> URL? {
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return nil }
        try? FileManager.default.createDirectory(at: support, withIntermediateDirectories: true)
        return support.appendingPathComponent("recent-files.json")
    }

    /// Pinned first (in pinning order of their last opening), then by date opened, newest first.
    var sorted: [RecentEntry] {
        entries.sorted { a, b in a.pinned != b.pinned ? a.pinned : a.opened > b.opened }
    }

    func entries(of section: AppSection) -> [RecentEntry] { sorted.filter { $0.section == section.rawValue } }

    /// Records an opened file (or refreshes its entry). Returns the entry's id.
    @discardableResult
    func record(url: URL, section: AppSection, text: String = "", date: Date = Date()) -> UUID? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let bookmark = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil) else { return nil }
        let path = url.resolvingSymlinksInPath().standardizedFileURL.path
        let folder = url.deletingLastPathComponent().lastPathComponent
        let clipped = String(text.prefix(Self.textLimit))
        if let i = entries.firstIndex(where: { Self.key($0.path) == Self.key(path) }) {
            entries[i].path = path
            entries[i].bookmark = bookmark
            entries[i].name = url.lastPathComponent
            entries[i].opened = date
            if !clipped.isEmpty { entries[i].text = clipped }
            persist()
            return entries[i].id
        }
        let entry = RecentEntry(name: url.lastPathComponent, bookmark: bookmark, path: path, folder: folder,
                                location: FileLocation.of(url), section: section.rawValue, opened: date, text: clipped)
        entries.append(entry)
        trim()
        persist()
        return entry.id
    }

    func updateText(path: String, text: String) {
        guard let i = entries.firstIndex(where: { Self.key($0.path) == Self.key(path) }) else { return }
        let clipped = String(text.prefix(Self.textLimit))
        guard entries[i].text != clipped else { return }
        entries[i].text = clipped
        persist()
    }

    func setPinned(_ id: UUID, _ pinned: Bool) {
        guard let i = entries.firstIndex(where: { $0.id == id }) else { return }
        entries[i].pinned = pinned
        persist()
    }

    func remove(_ id: UUID) {
        entries.removeAll { $0.id == id }
        persist()
    }

    /// The file's current URL (bookmarks follow renames and moves), or nil when it is gone.
    func resolve(_ entry: RecentEntry) -> URL? {
        var stale = false
        guard let url = try? URL(resolvingBookmarkData: entry.bookmark, options: [], relativeTo: nil, bookmarkDataIsStale: &stale) else {
            return nil
        }
        if stale, let i = entries.firstIndex(where: { $0.id == entry.id }) {
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            if let fresh = try? url.bookmarkData(options: [], includingResourceValuesForKeys: nil, relativeTo: nil) {
                entries[i].bookmark = fresh
                entries[i].path = url.resolvingSymlinksInPath().standardizedFileURL.path
                entries[i].name = url.lastPathComponent
                persist()
            }
        }
        return url
    }

    /// Matches the name or the kept text, ignoring case and diacritics.
    static func matches(_ entry: RecentEntry, _ query: String) -> Bool {
        let query = query.trimmingCharacters(in: .whitespaces)
        guard !query.isEmpty else { return true }
        let options: String.CompareOptions = [.caseInsensitive, .diacriticInsensitive]
        return entry.name.range(of: query, options: options) != nil || entry.text.range(of: query, options: options) != nil
    }

    private func trim() {
        let unpinned = entries.filter { !$0.pinned }.sorted { $0.opened > $1.opened }
        guard unpinned.count > Self.limit else { return }
        let drop = Set(unpinned.dropFirst(Self.limit).map(\.id))
        entries.removeAll { drop.contains($0.id) }
    }

    private func persist() {
        guard let storage, let data = try? JSONEncoder().encode(entries) else { return }
        try? data.write(to: storage, options: .atomic)
    }
}

/// Files in place: reading and writing through file coordination, the app's own Documents folder for new files,
/// and the text kept for search.
enum FileStore {
    /// The app's Documents folder ("On My iPhone/iPad › <app>" in Files): new documents and scans are created here.
    static var documents: URL {
        let url = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask)[0]
        try? FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        return url
    }

    /// "Inbox" copies that "Open in" leaves in Documents.
    static func isInbox(_ url: URL) -> Bool {
        let inbox = documents.appendingPathComponent("Inbox", isDirectory: true).standardizedFileURL.path
        return url.standardizedFileURL.path.hasPrefix(inbox + "/")
    }

    /// A name in `folder` that no file uses yet: "Untitled document.docx", "Untitled document 2.docx", …
    static func uniqueURL(in folder: URL, stem: String, ext: String) -> URL {
        let manager = FileManager.default
        var candidate = folder.appendingPathComponent(Files.safeName(stem)).appendingPathExtension(ext)
        var n = 2
        while manager.fileExists(atPath: candidate.path) {
            candidate = folder.appendingPathComponent(Files.safeName("\(stem) \(n)")).appendingPathExtension(ext)
            n += 1
        }
        return candidate
    }

    /// Reads a file with security-scoped access and file coordination (iCloud files are downloaded first).
    static func read(_ url: URL) throws -> Data {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        var coordination: NSError?
        var result: Result<Data, Error> = .failure(CocoaError(.fileReadUnknown))
        NSFileCoordinator().coordinate(readingItemAt: url, options: [], error: &coordination) { actual in
            result = Result { try Data(contentsOf: actual) }
        }
        if let coordination { throw coordination }
        return try result.get()
    }

    /// Writes the bytes over the file in place (atomically, coordinated with Files and iCloud).
    static func write(_ data: Data, to url: URL) throws {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        var coordination: NSError?
        var failure: Error?
        NSFileCoordinator().coordinate(writingItemAt: url, options: .forReplacing, error: &coordination) { actual in
            do { try data.write(to: actual, options: .atomic) } catch { failure = error }
        }
        if let coordination { throw coordination }
        if let failure { throw failure }
    }

    /// Files of a section in the app's own folder, newest first (the "On iPhone" list).
    static func localFiles(_ section: AppSection) -> [URL] {
        guard let kind = section.fileKind,
              let urls = try? FileManager.default.contentsOfDirectory(at: documents, includingPropertiesForKeys: [.contentModificationDateKey],
                                                                      options: [.skipsHiddenFiles]) else { return [] }
        let matching = urls.filter { url in
            !url.hasDirectoryPath && (fileKind(name: normalizedExtension(name: url.lastPathComponent)) == kind
                                      || (kind == .image && VideoFormats.isVideo(url)))
        }
        func date(_ url: URL) -> Date { (try? url.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate ?? .distantPast }
        return matching.sorted { date($0) > date($1) }
    }

    /// The beginning of a file's text, for searching recent files by their contents.
    @MainActor
    static func searchText(_ file: OpenedFile) -> String {
        switch file.content {
        case let .document(html, _)?: return plain(html)
        case let .markup(session)?: return session.renderedText
        case let .text(session)?: return String(session.text.prefix(RecentStore.textLimit))
        case let .spreadsheet(workbook)?:
            var snippet = Snippet()
            for sheet in workbook.sheets {
                if snippet.append(sheet.name) { break }
                for cell in sheet.cells.prefix(400) where !snippet.full {
                    if snippet.append(cell.text) { break }
                }
            }
            return snippet.text
        case let .presentation(slides)?:
            var snippet = Snippet()
            for slide in slides {
                if snippet.append(slide.title) || snippet.append(slide.body) { break }
                for object in slide.objects {
                    if snippet.append(object.text) { break }
                }
                if snippet.full { break }
            }
            return snippet.text
        case .pdf?: return pdfSnippet(file.bytes)
        default: return ""
        }
    }

    private struct Snippet {
        var text = ""
        var room = RecentStore.textLimit
        var full: Bool { room == 0 }

        mutating func append(_ item: String) -> Bool {
            guard !full else { return true }
            if !text.isEmpty { text.append(" "); room -= 1 }
            let part = item.prefix(room)
            text.append(contentsOf: part)
            room -= part.count
            return full
        }
    }

    static func pdfSnippet(_ bytes: Data) -> String {
        guard let pdf = PDFDocument(data: bytes) else { return "" }
        var snippet = Snippet()
        for index in 0..<pdf.pageCount {
            if Task.isCancelled { break }
            let text = autoreleasepool { pdf.page(at: index)?.string ?? "" }
            if snippet.append(text) { break }
        }
        return snippet.text
    }

    /// Text of an HTML document without its markup (only for search; entities are left as they are).
    static func plain(_ html: String) -> String {
        var text = html
        if let body = text.range(of: "<body", options: .caseInsensitive) { text = String(text[body.lowerBound...]) }
        text = text.replacingOccurrences(of: "<style[^>]*>[\\s\\S]*?</style>", with: " ", options: .regularExpression)
        text = text.replacingOccurrences(of: "<[^>]+>", with: " ", options: .regularExpression)
        text = text.replacingOccurrences(of: "\\s+", with: " ", options: .regularExpression)
        return String(text.trimmingCharacters(in: .whitespaces).prefix(RecentStore.textLimit))
    }

    /// Whether the open file is written back to where it lives after each change. Formats the engine reads but does
    /// not write (Word 97, XLS, signed workbooks, EPUB, protected PDFs, still images in formats without an encoder)
    /// stay read-only and are kept with Save As.
    static func savesInPlace(_ file: OpenedFile) -> Bool {
        guard file.url != nil, file.content != nil else { return false }
        switch file.content {
        case .markup?, .text?: return true
        case let .spreadsheet(workbook)?: return !workbook.readOnly && saveFormats(kind: .spreadsheet).contains(SaveAs.canonical(file.ext))
        case let .pdf(info)?: return info.editable && !info.encrypted
        case .image?: return saveFormats(kind: .image).contains(SaveAs.imageFormat(file.ext))
        case .document?: return SaveAs.savesInOwnFormat(file.ext) && saveFormats(kind: .document).contains(SaveAs.canonical(file.ext))
        case .presentation?: return saveFormats(kind: .presentation).contains(SaveAs.canonical(file.ext))
        case nil: return false
        }
    }
}

/// The state of an open file as its title line shows it: "Saved · iCloud Drive", "Edited", "Read only".
enum SaveState: Equatable {
    case saved
    case edited
    case saving
    case readOnly
    case failed(String)
}

/// PDF42's New Document: one blank A4 portrait page.
enum BlankPDF {
    static let a4 = CGRect(x: 0, y: 0, width: 595.28, height: 841.89)

    static func make() throws -> Data {
        UIGraphicsPDFRenderer(bounds: a4).pdfData { context in
            context.beginPage()
        }
    }
}
