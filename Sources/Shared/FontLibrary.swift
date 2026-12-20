import AppKit
import CoreText
import CryptoKit

/// The off42 font library on the Mac: the optional font pack built by rust/crates/fonts42 (open-source fonts under the
/// SIL Open Font License), installed once for every app and registered for this process with Core Text.
///
/// - Folder: `~/Library/Application Support/off42/fonts` (the same folder the Rust apps use), or the App Group
///   container's `Library/Application Support/off42/fonts` in the App Store edition. `OFF42_FONTS_DIR` overrides it.
/// - Layout: `manifest.json`, `pack/<id>-<style>.ttf`, `licences/<id>-LICENSE.txt` (see fonts42/scripts/build-fonts.py).
/// - Substitutes: a document font this Mac lacks (Calibri, Cambria, Segoe UI, …) is drawn with the library font the
///   manifest names for it, with the same metrics where one exists (Calibri → Carlito), so line breaks stay put.
public final class FontLibrary {
    public static let shared = FontLibrary()

    public struct Family {
        public let id: String
        public let name: String
        /// sans, serif, mono, display or script.
        public let category: String
        /// Fonts this one replaces with identical metrics.
        public let metric: [String]
        public let similar: [String]
    }

    public static let defaultURL = URL(string: "https://off42.cc/app/fonts/suite/")!
    public static let categories = ["sans", "serif", "mono", "display", "script"]

    public private(set) var families: [Family] = []
    private var registered: [URL] = []

    public static var directory: URL {
        if let custom = ProcessInfo.processInfo.environment["OFF42_FONTS_DIR"], custom.hasPrefix("/") {
            return URL(fileURLWithPath: custom, isDirectory: true)
        }
        var base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
        if let group = Bundle.main.object(forInfoDictionaryKey: "Suite42AppGroup") as? String,
           let container = FileManager.default.containerURL(forSecurityApplicationGroupIdentifier: group) {
            base = container.appendingPathComponent("Library/Application Support", isDirectory: true)
        }
        return base.appendingPathComponent("off42/fonts", isDirectory: true)
    }

    private init() { registerInstalled() }

    // MARK: Manifest

    private struct Manifest: Decodable {
        struct Entry: Decodable { let file: String; let bytes: Int; let sha256: String }
        struct Face: Decodable { let family: String; let pack: Entry }
        struct Font: Decodable {
            let id: String, name: String, category: String, licenceFile: String
            let metric: [String]?, similar: [String]?
            let faces: [String: Face]
        }
        let version: Int
        let fonts: [Font]
    }

    private static func parse(_ data: Data) throws -> Manifest {
        let m = try JSONDecoder().decode(Manifest.self, from: data)
        guard m.version == 1 else { throw FontLibraryError("Font manifest version \(m.version) is not supported.") }
        let safe = { (p: String) -> Bool in
            let parts = p.split(separator: "/", omittingEmptySubsequences: false)
            return parts.count == 2 && parts.allSatisfy { !$0.isEmpty && $0 != "." && $0 != ".." && $0.allSatisfy { $0.isASCII && ($0.isLetter || $0.isNumber || "-_.".contains($0)) } }
        }
        for f in m.fonts where !safe(f.licenceFile) || f.faces.values.contains(where: { !safe($0.pack.file) }) {
            throw FontLibraryError("The font manifest names an unsafe path for \(f.id).")
        }
        return m
    }

    /// Registers the installed pack's faces for this process (a face whose file is missing or has the wrong size is
    /// skipped). Called once at start; again after installing or removing the pack.
    @discardableResult
    public func registerInstalled() -> Int {
        unregister()
        let dir = Self.directory
        guard let data = try? Data(contentsOf: dir.appendingPathComponent("manifest.json")),
              let manifest = try? Self.parse(data) else { families = []; return 0 }
        var out: [Family] = []
        for f in manifest.fonts {
            var any = false
            for face in f.faces.values {
                let url = dir.appendingPathComponent(face.pack.file)
                guard let size = try? url.resourceValues(forKeys: [.fileSizeKey]).fileSize, size == face.pack.bytes else { continue }
                var error: Unmanaged<CFError>?
                if CTFontManagerRegisterFontsForURL(url as CFURL, .process, &error) {
                    registered.append(url)
                    any = true
                }
            }
            if any {
                out.append(Family(id: f.id, name: f.faces["regular"]?.family ?? f.name, category: f.category,
                                  metric: f.metric ?? [], similar: f.similar ?? []))
            }
        }
        families = out.sorted { (Self.categories.firstIndex(of: $0.category) ?? 9) < (Self.categories.firstIndex(of: $1.category) ?? 9) }
        substitutes.removeAll()
        return registered.count
    }

    private func unregister() {
        for url in registered { CTFontManagerUnregisterFontsForURL(url as CFURL, .process, nil) }
        registered = []
    }

    // MARK: Substitutes

    private var substitutes: [String: String?] = [:]

    private static func key(_ name: String) -> String {
        String(name.lowercased().unicodeScalars.filter { CharacterSet.alphanumerics.contains($0) }.map(Character.init))
    }

    /// The installed library family that draws `family` when this Mac lacks it: an exact match, a metric-compatible
    /// substitute or a look-alike (the same rules as fonts42::resolve); nil when the Mac has the font or the library
    /// has nothing for it.
    public func substitute(for family: String) -> String? {
        if let cached = substitutes[family] { return cached }
        var result: String?
        if NSFontManager.shared.availableMembers(ofFontFamily: family) == nil {
            let lookup = { (k: String) -> Family? in
                self.families.first { Self.key($0.name) == k || Self.key($0.id) == k }
                    ?? self.families.first { $0.metric.contains { Self.key($0) == k } }
                    ?? self.families.first { $0.similar.contains { Self.key($0) == k } }
            }
            let k = Self.key(family)
            var found = k.isEmpty ? nil : lookup(k)
            if found == nil {
                for word in ["light", "semilight", "semibold", "bold", "black", "medium", "regular", "condensed", "narrow", "thin"]
                where k.hasSuffix(word) && k.count > word.count {
                    if let f = lookup(String(k.dropLast(word.count))) { found = f; break }
                }
            }
            result = found?.name
        }
        substitutes[family] = result
        return result
    }

    /// `family` if the Mac has it, otherwise its library substitute, otherwise nil.
    public func available(_ family: String) -> String? {
        NSFontManager.shared.availableMembers(ofFontFamily: family) != nil ? family : substitute(for: family)
    }

    // MARK: Installing

    /// Installs the pack from `base` (an https:// folder holding manifest.json, or a local folder laid out like
    /// fonts42/dist), checking every file's size and SHA-256 before it replaces the installed pack, then registers it.
    public func install(from base: URL, completion: @escaping (Result<Int, Error>) -> Void) {
        DispatchQueue.global(qos: .userInitiated).async {
            let scoped = base.isFileURL && base.startAccessingSecurityScopedResource()
            defer { if scoped { base.stopAccessingSecurityScopedResource() } }
            let result = Result { try Self.installBlocking(from: base) }
            DispatchQueue.main.async {
                if case .success = result { self.registerInstalled() }
                completion(result)
            }
        }
    }

    private static func read(_ url: URL) throws -> Data {
        if url.isFileURL { return try Data(contentsOf: url) }
        guard url.scheme == "https" else { throw FontLibraryError("The font pack address must be https.") }
        var result: Result<Data, Error> = .failure(FontLibraryError("No response from \(url.host ?? "the server")."))
        let done = DispatchSemaphore(value: 0)
        URLSession.shared.dataTask(with: url) { data, response, error in
            if let error { result = .failure(error) }
            else if let http = response as? HTTPURLResponse, http.statusCode != 200 {
                result = .failure(FontLibraryError("\(url.lastPathComponent): HTTP \(http.statusCode)"))
            } else if let data { result = .success(data) }
            done.signal()
        }.resume()
        done.wait()
        return try result.get()
    }

    private static func installBlocking(from base: URL) throws -> Int {
        let manifestData = try read(base.appendingPathComponent("manifest.json"))
        let manifest = try parse(manifestData)
        let fm = FileManager.default
        let dir = directory
        try fm.createDirectory(at: dir.deletingLastPathComponent(), withIntermediateDirectories: true)
        let staging = dir.deletingLastPathComponent().appendingPathComponent("fonts.new-\(UUID().uuidString)", isDirectory: true)
        defer { try? fm.removeItem(at: staging) }
        func write(_ name: String, _ data: Data) throws {
            let url = staging.appendingPathComponent(name)
            try fm.createDirectory(at: url.deletingLastPathComponent(), withIntermediateDirectories: true)
            try data.write(to: url)
        }
        var faces = 0
        for f in manifest.fonts {
            try write(f.licenceFile, try read(base.appendingPathComponent(f.licenceFile)))
            for face in f.faces.values {
                let data = try read(base.appendingPathComponent(face.pack.file))
                let digest = SHA256.hash(data: data).map { String(format: "%02x", $0) }.joined()
                guard data.count == face.pack.bytes, digest == face.pack.sha256 else {
                    throw FontLibraryError("\(face.pack.file) does not match the font manifest.")
                }
                try write(face.pack.file, data)
                faces += 1
            }
        }
        try write("manifest.json", manifestData)
        if fm.fileExists(atPath: dir.path) { _ = try fm.replaceItemAt(dir, withItemAt: staging) } else { try fm.moveItem(at: staging, to: dir) }
        return faces
    }

    /// Removes the installed pack; documents fall back to the Mac's own fonts.
    public func remove() throws {
        unregister()
        if FileManager.default.fileExists(atPath: Self.directory.path) { try FileManager.default.removeItem(at: Self.directory) }
        registerInstalled()
    }

    /// The Font Pack window: what is installed, Download, Install from Folder…, Remove.
    @MainActor
    public func showPanel(over window: NSWindow?) {
        let alert = NSAlert()
        alert.messageText = L("Font Pack")
        let count = families.count
        alert.informativeText = L("Open-source fonts (SIL Open Font License) that stand in for Calibri, Cambria, Arial, Times New Roman and Courier New with the same metrics, so documents keep their line and page breaks, plus more families for documents. About 20 MB.")
            + "\n\n" + (count > 0 ? String(format: L("%d font families installed."), count) : L("The font pack is not installed."))
        alert.addButton(withTitle: L("Download"))
        #if APP_STORE
        // No network client entitlement. The existing folder picker grants scoped read access.
        alert.buttons[0].isEnabled = false
        #endif
        alert.addButton(withTitle: L("Install from Folder…"))
        if count > 0 { alert.addButton(withTitle: L("Remove")) }
        alert.addButton(withTitle: L("Close"))
        let handle: (NSApplication.ModalResponse) -> Void = { response in
            let report: (Result<Int, Error>) -> Void = { result in
                let done = NSAlert()
                switch result {
                case .success: done.messageText = String(format: L("%d font families installed."), self.families.count)
                case .failure(let error): done.messageText = L("The font pack could not be installed."); done.informativeText = error.localizedDescription
                }
                done.runModal()
                NotificationCenter.default.post(name: FontLibrary.changed, object: self)
            }
            switch response {
            case .alertFirstButtonReturn:
                #if !APP_STORE
                self.install(from: Self.defaultURL, completion: report)
                #else
                break
                #endif
            case .alertSecondButtonReturn:
                let panel = NSOpenPanel()
                panel.canChooseDirectories = true
                panel.canChooseFiles = false
                panel.message = L("Choose a folder with manifest.json (fonts42/dist or the web site's fonts/suite).")
                if panel.runModal() == .OK, let url = panel.url { self.install(from: url, completion: report) }
            case .alertThirdButtonReturn where count > 0:
                do { try self.remove() } catch { NSAlert(error: error).runModal() }
                NotificationCenter.default.post(name: FontLibrary.changed, object: self)
            default: break
            }
        }
        if let window { alert.beginSheetModal(for: window, completionHandler: handle) } else { handle(alert.runModal()) }
    }

    /// Posted after the installed pack changed (font menus rebuild themselves).
    public static let changed = Notification.Name("off42.FontLibrary.changed")
}

public extension NSAttributedString.Key {
    /// The font family a document named for this text when it is drawn with a font pack substitute (Calibri for text
    /// shown in Carlito). Writers save this name while the text still uses that substitute.
    static let documentFontFamily = NSAttributedString.Key("off42.documentFontFamily")
}

public extension FontLibrary {
    /// The family name to save for `font`: the document's original name while `font` is still its substitute.
    static func savedFamily(_ font: NSFont, _ attrs: [NSAttributedString.Key: Any]) -> String {
        let family = font.familyName ?? font.fontName
        if let original = attrs[.documentFontFamily] as? String, shared.substitute(for: original) == family { return original }
        return family
    }
}

public struct FontLibraryError: LocalizedError {
    public let message: String
    public init(_ message: String) { self.message = message }
    public var errorDescription: String? { message }
}
