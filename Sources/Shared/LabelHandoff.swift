import AppKit

/// The same editor can be installed from the store and from a direct download.
package enum CompanionEditor: String {
    case lbl42, pdf42, img42

    package var identifier: String {
        #if APP_STORE
        return storeIdentifier(host: Bundle.main.bundleIdentifier)
        #else
        return "com.sfzorin." + rawValue
        #endif
    }

    package func storeIdentifier(host: String?) -> String {
        guard let host, let dot = host.lastIndex(of: "."), dot != host.startIndex else { return "cc.off42." + rawValue }
        return String(host[...dot]) + rawValue
    }
}

/// Hands a spreadsheet range over to LBL42, which makes labels and label sheets for the whole suite: XLS42's
/// Create Labels… sends the selected range (column names, displayed values, source row numbers) and LBL42 opens it as
/// a new untitled label with one label per row. The range travels as a `.lbl42` file in a hand-off folder; LBL42
/// removes the file once it has read it.
public enum LabelHandoff {
    public static let bundleIdentifier = CompanionEditor.lbl42.identifier
    static let folderName = "LBL42 Handoff"

    public enum Failure: LocalizedError {
        case empty, notInstalled, write(String)
        public var errorDescription: String? {
            switch self {
            case .empty: return L("Select the cells to put on labels.")
            case .notInstalled: return L("LBL42 is not installed. Install LBL42 to make labels and label sheets.")
            case .write(let message): return message
            }
        }
    }

    /// The hand-off folder (shared app-group container in the App Store build, the user's temporary folder otherwise).
    public static var folder: URL {
        #if APP_STORE
        return AppStoreEdition.sharedSupportDirectory.appendingPathComponent(folderName, isDirectory: true)
        #else
        return FileManager.default.temporaryDirectory.appendingPathComponent(folderName, isDirectory: true)
        #endif
    }

    public static func isHandoff(_ url: URL) -> Bool {
        guard url.isFileURL, url.pathExtension == "lbl42",
              UUID(uuidString: url.deletingPathExtension().lastPathComponent) != nil,
              let info = try? url.resourceValues(forKeys: [.isRegularFileKey, .isSymbolicLinkKey]),
              info.isRegularFile == true, info.isSymbolicLink == false else { return false }
        let expected = folder
        guard (try? expected.resourceValues(forKeys: [.isSymbolicLinkKey]).isSymbolicLink) == false else { return false }
        return url.deletingLastPathComponent().resolvingSymlinksInPath().standardizedFileURL.path ==
            expected.resolvingSymlinksInPath().standardizedFileURL.path
    }

    /// A table: one label per row. `rowNumbers` are the source rows shown in problems ("row 14 of Sheet1").
    public static func send(headers: [String], rows: [[String]], rowNumbers: [Int] = [], source: String) throws {
        try open(transferData(headers: headers, rows: rows, rowNumbers: rowNumbers, source: source))
    }

    package static func transferData(headers: [String], rows: [[String]], rowNumbers: [Int], source: String) throws -> Data {
        let indices = rows.indices.filter { index in
            rows[index].contains { !$0.trimmingCharacters(in: .whitespaces).isEmpty }
        }
        guard !headers.isEmpty, !indices.isEmpty else { throw Failure.empty }
        let document: [String: Any] = [
            "version": 1,
            "label": ["width": 70, "height": 37],
            "elements": [Any](),
            "data": ["headers": headers, "rows": indices.map { rows[$0] },
                     "rowNumbers": rowNumbers.count == rows.count ? indices.map { rowNumbers[$0] } : [], "source": source],
            "batch": ["mode": "list"],
        ]
        return try JSONSerialization.data(withJSONObject: document, options: [.sortedKeys])
    }

    private static func open(_ data: Data) throws {
        guard let app = NSWorkspace.shared.urlForApplication(withBundleIdentifier: bundleIdentifier) else { throw Failure.notInstalled }
        let url: URL
        do {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            url = folder.appendingPathComponent("\(UUID().uuidString).lbl42")
            try data.write(to: url, options: .atomic)
        } catch {
            throw Failure.write(error.localizedDescription)
        }
        let configuration = NSWorkspace.OpenConfiguration()
        configuration.activates = true
        NSWorkspace.shared.open([url], withApplicationAt: app, configuration: configuration)
    }
}
