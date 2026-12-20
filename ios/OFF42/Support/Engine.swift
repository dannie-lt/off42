import Foundation
import Observation
import UniformTypeIdentifiers
import UIKit

/// The off42 engine (rust/crates/off42-mobile through its UniFFI Swift bindings). Every call is synchronous and some
/// take seconds on large files, so the UI awaits them through `Engine.run`, which runs them off the main thread.
enum Engine {
    /// Limits of the spreadsheet grid, as in the web and Android apps.
    static let maxRows = 1000
    static let maxCols = 100

    static func run<T>(_ work: @escaping () throws -> T) async throws -> T {
        try await Task.detached(priority: .userInitiated) { try work() }.value
    }

    /// A random non-zero seed for signature designs and impressions (the engine has no entropy of its own).
    /// SystemRandomNumberGenerator is the system's cryptographically secure generator.
    static func randomSeed() -> UInt64 {
        var generator = SystemRandomNumberGenerator()
        return UInt64.random(in: 1...UInt64.max, using: &generator)
    }
}

extension Error {
    /// The engine's message for its typed errors, the system's description otherwise.
    var engineMessage: String {
        guard let error = self as? Off42Error else { return localizedDescription }
        switch error {
        case let .UnsupportedFormat(message), let .PackagePartsWouldBeLost(message),
             let .InvalidInput(message), let .Failed(message):
            return message
        }
    }
}

/// What an opened file shows.
enum FileContent {
    case document(html: String, info: DocumentInfo)
    case spreadsheet(Workbook)
    case presentation([Slide])
    case pdf(PdfInfo)
    case image(Data)
    /// Markdown or HTML edited as its own text (formatted view and markup).
    case markup(MarkupSession)
    /// Plain text or source code in the text editor.
    case text(TextSession)

    /// The bytes of an edited text file, or nil for other content (whose bytes are the file's).
    func editedBytes() throws -> Data? {
        switch self {
        case let .markup(session): return session.bytes()
        case let .text(session): return try session.bytes()
        default: return nil
        }
    }
}

/// An open file. Files opened from a folder are edited in place: AppModel writes their bytes back after each change.
struct OpenedFile: Identifiable {
    let id: Int
    let name: String
    let ext: String
    let kind: FileKind
    let bytes: Data
    let content: FileContent?
    let error: String?
    /// The folder the file was opened from (Files), for pictures referenced by relative paths.
    var folder: URL? = nil
    /// Where the file lives when it is edited in place (saved back after each change); nil for bytes that came
    /// without a file (tests, converted copies).
    var url: URL? = nil

    var stem: String {
        guard let dot = name.lastIndex(of: "."), dot != name.startIndex else { return name }
        return String(name[..<dot])
    }

    /// Reads a file with the engine. Call through `Engine.run`. Engine errors become the file's error text.
    static func load(id: Int, name: String, ext: String, kind: FileKind, bytes: Data, folder: URL? = nil) -> OpenedFile {
        do {
            let content: FileContent
            switch kind {
            case .document where TextFiles.isMarkup(ext: ext):
                content = .markup(try MarkupSession(bytes: bytes, kind: ext, folder: folder))
            case .document where TextFiles.isText(name: name, ext: ext):
                content = .text(TextSession(bytes: bytes, name: name))
            case .document:
                let preview = try documentPreview(bytes: bytes, from: ext)
                content = .document(html: preview.html, info: preview.info)
            case .spreadsheet:
                content = .spreadsheet(try spreadsheetOpen(bytes: bytes, kind: ext, maxRows: UInt32(Engine.maxRows),
                                                           maxCols: UInt32(Engine.maxCols)))
            case .presentation:
                content = .presentation(try presentationOutline(bytes: bytes, from: ext))
            case .image:
                content = .image(try imageOutput(bytes: bytes, action: "info", format: "png"))
            case .pdf:
                content = .pdf(try AppleProtectedPDF.documentInfo(bytes))
            }
            return OpenedFile(id: id, name: name, ext: ext, kind: kind, bytes: bytes, content: content, error: nil, folder: folder)
        } catch {
            return OpenedFile(id: id, name: name, ext: ext, kind: kind, bytes: bytes, content: nil, error: error.engineMessage,
                              folder: folder)
        }
    }

    /// The same file with other bytes (an edited text file synchronised before saving or closing).
    func with(bytes: Data) -> OpenedFile {
        OpenedFile(id: id, name: name, ext: ext, kind: kind, bytes: bytes, content: content, error: error, folder: folder, url: url)
    }

    /// Text and markup files are edited in place; the paragraph sheet is for Office documents.
    var isTextEditor: Bool {
        switch content {
        case .markup?, .text?: return true
        default: return false
        }
    }
}

enum Files {
    /// The engine's extension for a file name, falling back to the file's type for names without one.
    static func engineExtension(name: String, type: UTType?) -> String {
        let fromName = normalizedExtension(name: name)
        if name.contains("."), fileKind(name: fromName) != nil { return fromName }
        guard let type else { return fromName }
        // Exact type first, then the most specific supertype (CSV, Markdown and HTML are plain text too).
        let known = ["docx", "doc", "odt", "rtf", "epub", "md", "html", "csv", "xlsx", "ods", "xls", "pptx", "odp", "pdf", "png", "jpeg", "bmp", "webp", "gif",
                     "json", "xml", "yaml", "py", "sh", "js", "swift", "c", "log", "txt"]
        let candidates = known.compactMap { ext in UTType(filenameExtension: ext).map { (ext, $0) } }
        if let exact = candidates.first(where: { $0.1 == type }) { return exact.0 }
        return candidates.first { type.conforms(to: $0.1) }?.0 ?? fromName
    }

    /// The content type of an engine extension, for the save dialog and sharing.
    static func contentType(ext: String) -> UTType {
        switch ext {
        case "md": return UTType(filenameExtension: "md") ?? .plainText
        case "svg": return .svg
        case "png": return .png
        case "pdf": return .pdf
        default: return UTType(filenameExtension: ext) ?? .data
        }
    }

    /// Types offered in the system document picker for a kind of file.
    static func pickerTypes(_ kind: FileKind) -> [UTType] {
        let extensions: [String]
        switch kind {
        case .document: extensions = ["docx", "doc", "odt", "rtf", "epub", "md", "markdown", "html", "htm", "txt", "log", "json", "xml", "yaml", "yml"]
        case .spreadsheet: extensions = ["xlsx", "ods", "xls", "csv"]
        case .presentation: extensions = ["pptx", "odp"]
        case .pdf: extensions = ["pdf"]
        case .image: extensions = ["png", "jpg", "jpeg", "bmp", "webp", "gif"]
        }
        var types: [UTType] = []
        for ext in extensions {
            if let type = UTType(filenameExtension: ext), !types.contains(type) { types.append(type) }
        }
        // IMG42 also plays videos (AVFoundation formats; the others open with an explanation).
        if kind == .image { types += VideoFormats.pickerTypes().filter { !types.contains($0) } }
        if kind == .document {
            types += [.plainText, .html, .rtf, .sourceCode, .json, .xml, .yaml, .script, .log].filter { !types.contains($0) }
        }
        return types
    }

    /// A file name without characters that file systems refuse.
    static func safeName(_ name: String) -> String {
        let bad = CharacterSet(charactersIn: "/\\:*?\"<>|")
        let cleaned = name.unicodeScalars.map { bad.contains($0) ? "_" : String($0) }.joined()
        return cleaned.isEmpty ? "file" : cleaned
    }
}

enum Sheets {
    /// Spreadsheet column name: 0 → A, 25 → Z, 26 → AA.
    static func columnName(_ index: Int) -> String {
        var name = ""
        var n = index + 1
        while n > 0 {
            let scalar = UnicodeScalar(UInt8(65 + (n - 1) % 26))
            name.insert(Character(scalar), at: name.startIndex)
            n = (n - 1) / 26
        }
        return name
    }

    /// Text that reads as a number is right-aligned in the grid, as in the web app.
    static func looksNumeric(_ text: String) -> Bool {
        !text.isEmpty && text.range(of: #"^-?[\d.,\s%]+$"#, options: .regularExpression) != nil
    }

    /// Editable sheets expose blank cells beyond the used range for tap-to-enter.
    static func grid(_ sheet: Sheet, editable: Bool = false) -> [[String]] {
        let maxRow = sheet.cells.map { Int($0.row) }.max() ?? -1
        let maxCol = sheet.cells.map { Int($0.col) }.max() ?? -1
        let usedRows = max(Int(sheet.rows), maxRow + 1)
        let usedCols = max(Int(sheet.cols), maxCol + 1)
        let rows = min(editable ? max(8, usedRows + 1) : max(1, usedRows), Engine.maxRows)
        let cols = min(editable ? max(4, usedCols + 1) : max(1, usedCols), Engine.maxCols)
        var grid = Array(repeating: Array(repeating: "", count: cols), count: rows)
        for cell in sheet.cells where Int(cell.row) < rows && Int(cell.col) < cols {
            grid[Int(cell.row)][Int(cell.col)] = cell.text
        }
        return grid
    }
}

enum DocumentPage {
    /// The engine's standalone HTML, made safe: a Content-Security-Policy that allows no network, script or frame
    /// (only inline styles and data: images and fonts), a viewport and the view's layout. Continuous lets the text
    /// flow to the screen width. The Pages view shows the engine's paginated layout (DocumentPagesView); this
    /// page-wide sheet with print margins on the grey desk is its fallback when the engine cannot lay a document out.
    static func html(_ html: String, mode: DocumentViewMode = .pages) -> String {
        let layout = mode == .pages ? """
        html{background:transparent;padding:16px 12px 24px}body{background:#fff;color:#1d1d1f;\
        max-width:794px;min-height:calc(100vh - 40px);box-sizing:border-box;margin:0 auto;padding:72px 64px;\
        box-shadow:0 1px 4px rgba(0,0,0,.18);font:15px/1.5 -apple-system,system-ui,sans-serif;\
        overflow-wrap:anywhere}@media (max-width:600px){html{padding:8px 4px 16px}body{padding:28px 18px}}
        """ : """
        html{background:#fff}body{background:#fff;color:#1d1d1f;max-width:none;margin:0;padding:12px 16px 24px;\
        font:15px/1.5 -apple-system,system-ui,sans-serif;overflow-wrap:anywhere}
        """
        let head = """
        <meta http-equiv="Content-Security-Policy" content="default-src 'none'; img-src data:; font-src data:; \
        style-src 'unsafe-inline'; base-uri 'none'; form-action 'none'">\
        <meta name="viewport" content="width=device-width, initial-scale=1">\
        <style data-off42-view="\(mode.rawValue)">\(layout)img{max-width:100%;height:auto}\
        table{border-collapse:collapse;max-width:100%}td,th{border:1px solid #c7c7cc;padding:4px 6px}</style>
        """
        if let range = html.range(of: "<head>", options: .caseInsensitive) {
            var result = html
            result.insert(contentsOf: head, at: range.upperBound)
            return result
        }
        return "<!doctype html><html><head><meta charset=\"utf-8\">\(head)</head><body>\(html)</body></html>"
    }
}

@MainActor
protocol PendingFileEditor: AnyObject {
    var hasPendingChanges: Bool { get }
    func flush() async -> Bool
}

extension EditorSaveQueue {
    func flush(_ write: @escaping @MainActor () async throws -> Void, model: AppModel) async -> Bool {
        await flush(write, onError: { error in
            model.notify(error is CancellationError ? tr("file_unwritable") : error.engineMessage, error: true)
        })
    }
}

/// Cost estimates apply to decoded pixels. NSCache can evict earlier under system memory pressure.
final class EditorImageCache {
    private let cache = NSCache<NSString, UIImage>()

    init(mebibytes: Int) {
        cache.countLimit = 64
        cache.totalCostLimit = mebibytes * 1024 * 1024
    }

    subscript(key: String) -> UIImage? {
        get { cache.object(forKey: key as NSString) }
        set {
            guard let image = newValue, let raster = image.cgImage else {
                cache.removeObject(forKey: key as NSString)
                return
            }
            let cost = raster.bytesPerRow * raster.height
            if cost <= cache.totalCostLimit { cache.setObject(image, forKey: key as NSString, cost: cost) }
        }
    }

    func removeAll() { cache.removeAllObjects() }
}
