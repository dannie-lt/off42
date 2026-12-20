import Foundation
import PDFKit

/// File management in the app's folder and where recent files live: new folder, rename, duplicate, move, copy and
/// delete, all through file coordination. Recent entries follow renamed and moved files and drop deleted ones.
enum FileOps {
    enum Failure: LocalizedError {
        case exists(String)
        case badName
        var errorDescription: String? {
            switch self {
            case let .exists(name): return tr("mob_name_taken", name)
            case .badName: return tr("mob_bad_name")
            }
        }
    }

    static func access<T>(_ url: URL, _ work: () throws -> T) rethrows -> T {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        return try work()
    }

    /// Settings: show hidden files (names starting with a dot) in folders.
    static var showsHidden: Bool { UserDefaults.standard.bool(forKey: "files-show-hidden") }

    /// Folders and files of `folder`: subfolders first, then files of the section's kind (every kind for nil) and ZIP
    /// archives (shown in every app; they open through the system share sheet).
    static func contents(of folder: URL, kind: FileKind?) -> (folders: [URL], files: [URL]) {
        access(folder) {
            let keys: [URLResourceKey] = [.isDirectoryKey, .contentModificationDateKey, .fileSizeKey]
            guard let urls = try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: keys,
                                                                          options: showsHidden ? [] : [.skipsHiddenFiles]) else { return ([], []) }
            var folders: [URL] = [], files: [URL] = []
            for url in urls {
                if (try? url.resourceValues(forKeys: [.isDirectoryKey]))?.isDirectory == true {
                    if url.lastPathComponent != "Inbox" { folders.append(url) }
                } else if let found = fileKind(name: normalizedExtension(name: url.lastPathComponent)), kind == nil || found == kind {
                    files.append(url)
                } else if url.pathExtension.lowercased() == "zip" {
                    files.append(url)
                } else if kind == nil || kind == .image, VideoFormats.isVideo(url) {
                    files.append(url)
                }
            }
            return (folders, files)
        }
    }

    /// Every file of the kind under `folder` (for searching inside subfolders), at most `limit`.
    static func allFiles(under folder: URL, kind: FileKind?, limit: Int = 400) -> [URL] {
        var result: [URL] = []
        var queue = [folder]
        while let next = queue.first, result.count < limit {
            queue.removeFirst()
            let (folders, files) = contents(of: next, kind: kind)
            result += files
            queue += folders
        }
        return Array(result.prefix(limit))
    }

    static func modified(_ url: URL) -> Date? {
        access(url) { (try? url.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate }
    }

    static func size(_ url: URL) -> Int {
        access(url) { (try? url.resourceValues(forKeys: [.fileSizeKey]))?.fileSize ?? 0 }
    }

    static func validName(_ name: String) -> String? {
        let trimmed = name.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty, !trimmed.hasPrefix("."), trimmed.rangeOfCharacter(from: CharacterSet(charactersIn: "/:\\")) == nil else { return nil }
        return trimmed
    }

    @discardableResult
    static func newFolder(in folder: URL, name: String) throws -> URL {
        guard let name = validName(name) else { throw Failure.badName }
        let url = folder.appendingPathComponent(name, isDirectory: true)
        if FileManager.default.fileExists(atPath: url.path) { throw Failure.exists(name) }
        try access(folder) { try FileManager.default.createDirectory(at: url, withIntermediateDirectories: false) }
        return url
    }

    /// Renames a file or folder; a file keeps its extension when the new name has none.
    static func rename(_ url: URL, to name: String) throws -> URL {
        guard var name = validName(name) else { throw Failure.badName }
        let ext = url.pathExtension
        if !url.hasDirectoryPath, !ext.isEmpty, (name as NSString).pathExtension.lowercased() != ext.lowercased() { name += "." + ext }
        let target = url.deletingLastPathComponent().appendingPathComponent(name)
        guard target.standardizedFileURL != url.standardizedFileURL else { return url }
        if FileManager.default.fileExists(atPath: target.path) { throw Failure.exists(name) }
        try coordinatedMove(url, to: target)
        return target
    }

    /// "Name copy.docx", "Name copy 2.docx", … beside the original, or in `folder`.
    @discardableResult
    static func duplicate(_ url: URL, into folder: URL? = nil) throws -> URL {
        let folder = folder ?? url.deletingLastPathComponent()
        let stem = url.deletingPathExtension().lastPathComponent
        let sameFolder = folder.standardizedFileURL == url.deletingLastPathComponent().standardizedFileURL
        let target = FileStore.uniqueURL(in: folder, stem: sameFolder ? tr("mob_copy_name", stem) : stem, ext: url.pathExtension)
        try access(url) {
            var coordination: NSError?
            var failure: Error?
            NSFileCoordinator().coordinate(readingItemAt: url, options: [], writingItemAt: target, options: .forReplacing, error: &coordination) { from, to in
                do { try FileManager.default.copyItem(at: from, to: to) } catch { failure = error }
            }
            if let coordination { throw coordination }
            if let failure { throw failure }
        }
        return target
    }

    static func move(_ url: URL, into folder: URL) throws -> URL {
        let target = folder.appendingPathComponent(url.lastPathComponent)
        guard target.standardizedFileURL != url.standardizedFileURL else { return url }
        let free = FileManager.default.fileExists(atPath: target.path)
            ? FileStore.uniqueURL(in: folder, stem: url.deletingPathExtension().lastPathComponent, ext: url.pathExtension) : target
        try coordinatedMove(url, to: free)
        return free
    }

    static func delete(_ url: URL) throws {
        try access(url) {
            var coordination: NSError?
            var failure: Error?
            NSFileCoordinator().coordinate(writingItemAt: url, options: .forDeleting, error: &coordination) { actual in
                do { try FileManager.default.removeItem(at: actual) } catch { failure = error }
            }
            if let coordination { throw coordination }
            if let failure { throw failure }
        }
    }

    private static func coordinatedMove(_ url: URL, to target: URL) throws {
        try access(url) {
            var coordination: NSError?
            var failure: Error?
            NSFileCoordinator().coordinate(writingItemAt: url, options: .forMoving, writingItemAt: target, options: .forReplacing, error: &coordination) { from, to in
                do { try FileManager.default.moveItem(at: from, to: to) } catch { failure = error }
            }
            if let coordination { throw coordination }
            if let failure { throw failure }
        }
    }

    /// A ZIP of the files and folders in `folder` ("Archive.zip", or the one item's name). The system writes the
    /// archive (a coordinated read "for uploading" of a folder holding copies of the items).
    static func zip(_ urls: [URL], into folder: URL) throws -> URL {
        let staging = FileManager.default.temporaryDirectory.appendingPathComponent("zip-\(UUID().uuidString)", isDirectory: true)
        let stem = urls.count == 1 ? urls[0].deletingPathExtension().lastPathComponent : tr("mob_archive_name")
        let content = staging.appendingPathComponent(stem, isDirectory: true)
        try FileManager.default.createDirectory(at: content, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: staging) }
        for url in urls {
            try access(url) { try FileManager.default.copyItem(at: url, to: content.appendingPathComponent(url.lastPathComponent)) }
        }
        let target = FileStore.uniqueURL(in: folder, stem: stem, ext: "zip")
        var coordination: NSError?
        var failure: Error?
        NSFileCoordinator().coordinate(readingItemAt: content, options: .forUploading, error: &coordination) { archive in
            do { try FileManager.default.copyItem(at: archive, to: target) } catch { failure = error }
        }
        if let coordination { throw coordination }
        if let failure { throw failure }
        return target
    }

    /// Every folder under the app's folder (for Move and Copy), the app's folder first.
    static func folderTree(_ root: URL = FileStore.documents) -> [URL] {
        var result = [root]
        var queue = [root]
        while let next = queue.first, result.count < 300 {
            queue.removeFirst()
            let folders = contents(of: next, kind: nil).folders.sorted { $0.lastPathComponent.localizedStandardCompare($1.lastPathComponent) == .orderedAscending }
            result += folders
            queue += folders
        }
        return result
    }
}

/// The text of files for "search by name and text" in folders (recent files keep theirs in RecentStore). Read by the
/// engine once per file version and kept in memory.
actor TextIndex {
    static let shared = TextIndex()
    private var texts: [String: String] = [:]

    func text(of url: URL) async -> String {
        let key = Thumbnails.key(for: url)
        if let text = texts[key] { return text }
        // Videos have no text to search (and are not read into memory for it).
        if VideoFormats.isVideo(url) { return "" }
        let text = await Task.detached(priority: .utility) { () -> String in
            guard let bytes = try? FileStore.read(url) else { return "" }
            return Self.extract(bytes, ext: normalizedExtension(name: url.lastPathComponent))
        }.value
        texts[key] = text
        return text
    }

    nonisolated static func extract(_ bytes: Data, ext: String) -> String {
        let limit = RecentStore.textLimit
        switch fileKind(name: ext) {
        case .document?:
            if TextFiles.isMarkup(ext: ext) || ["docx", "doc", "odt", "rtf", "epub"].contains(ext) {
                return (try? documentPreview(bytes: bytes, from: ext)).map { FileStore.plain($0.html) } ?? ""
            }
            return String(String(decoding: bytes.prefix(limit * 4), as: UTF8.self).prefix(limit))
        case .spreadsheet?:
            guard let book = try? spreadsheetOpen(bytes: bytes, kind: ext, maxRows: 200, maxCols: 40) else { return "" }
            return String(book.sheets.flatMap { [$0.name] + $0.cells.map(\.text) }.joined(separator: " ").prefix(limit))
        case .presentation?:
            guard let slides = try? presentationOutline(bytes: bytes, from: ext) else { return "" }
            return String(slides.map { ([$0.title, $0.body] + $0.objects.map(\.text)).joined(separator: " ") }.joined(separator: " ").prefix(limit))
        case .pdf?:
            return String((PDFDocument(data: bytes)?.string ?? "").prefix(limit))
        default:
            return ""
        }
    }
}

extension RecentStore {
    /// A file was renamed or moved: its entry follows it.
    func moved(from old: URL, to new: URL) {
        let key = Self.key(old.resolvingSymlinksInPath().standardizedFileURL.path)
        guard let entry = entries.first(where: { Self.key($0.path) == key }) else { return }
        let pinned = entry.pinned, text = entry.text, opened = entry.opened
        remove(entry.id)
        guard let section = AppSection(rawValue: entry.section), let id = record(url: new, section: section, text: text, date: opened) else { return }
        if pinned { setPinned(id, true) }
    }

    /// A file was deleted: its entry goes.
    func deleted(_ url: URL) {
        let key = Self.key(url.resolvingSymlinksInPath().standardizedFileURL.path)
        for entry in entries where Self.key(entry.path) == key { remove(entry.id) }
    }
}
