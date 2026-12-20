import SwiftUI

@main
struct OFF42App: App {
    @State private var model = AppModel()

    var body: some Scene {
        WindowGroup {
            RootView()
                .environment(model)
                // "Open in" / share to OFF42 from Files, Mail and other apps (document types in Info.plist).
                .onOpenURL { url in Task { await model.open(url: url) } }
                #if DEBUG || OFF42_AUDIT
                .task { await UITestHooks.apply(to: model) }
                #endif
        }
    }
}

#if DEBUG || OFF42_AUDIT
/// Launch hooks for the UI tests only, driven by environment variables that only XCUITest sets:
/// OFF42_UITEST_OPEN (file paths, one per line, opened through the same path as "Open in") and
/// OFF42_UITEST_START (a section, optionally "/tool"), OFF42_UITEST_DOCUMENTS (fixtures copied into the app's Documents
/// when missing, so folder tests do not depend on what an earlier run left there). OFF42_UITEST_EXPORT_DIR is read by AppModel.
@MainActor
enum UITestHooks {
    /// Files are edited and saved in place, so a fixture from outside the app's Documents (the test bundle, the
    /// store gallery) is opened as a fresh copy in the temporary folder; files in Documents open where they are.
    static func testCopy(of url: URL) -> URL {
        let documents = FileStore.documents.resolvingSymlinksInPath().standardizedFileURL.path + "/"
        guard !url.resolvingSymlinksInPath().standardizedFileURL.path.hasPrefix(documents) else { return url }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("uitest-open", isDirectory: true)
        let copy = folder.appendingPathComponent(url.lastPathComponent)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try? FileManager.default.removeItem(at: copy)
        guard (try? FileManager.default.copyItem(at: url, to: copy)) != nil else { return url }
        return copy
    }

    static func apply(to model: AppModel, environment: [String: String] = ProcessInfo.processInfo.environment) async {
        #if DEBUG && targetEnvironment(simulator)
        // Opt in only for flows that have hit XCTest's minute-long animation waits.
        // These tests still drive the controls and check orientation and saved files.
        if environment["OFF42_UITEST_NO_ANIMATIONS"] == "1" {
            UIView.setAnimationsEnabled(false)
        }
        #endif
        if let paths = environment["OFF42_UITEST_DOCUMENTS"] {
            for path in paths.split(separator: "\n") where !path.isEmpty {
                let source = URL(fileURLWithPath: String(path))
                let target = FileStore.documents.appendingPathComponent(source.lastPathComponent)
                if !FileManager.default.fileExists(atPath: target.path) { try? FileManager.default.copyItem(at: source, to: target) }
            }
        }
        if let start = environment["OFF42_UITEST_START"] {
            let parts = start.split(separator: "/").map(String.init)
            if let section = AppSection(rawValue: parts[0]) {
                model.show(section, tool: parts.count > 1 ? Tool(rawValue: parts[1]) : nil)
            }
        }
        #if DEBUG && targetEnvironment(simulator) && SCANNER_EDITION
        if model.productName == "SCN42", let paths = environment["OFF42_UITEST_SCAN_IMAGES"] {
            await model.importScanPages(paths.split(separator: "\n").map { URL(fileURLWithPath: String($0)) })
        }
        #endif
        if let paths = environment["OFF42_UITEST_OPEN"] {
            for path in paths.split(separator: "\n") where !path.isEmpty {
                let url = URL(fileURLWithPath: String(path))
                #if DEBUG && targetEnvironment(simulator)
                // A test can generate a disposable input directly in its per-test creation folder
                // to validate autosaved edits. Keep copying all bundled and external fixtures.
                if let folder = model.testCreateDirectory,
                   url.resolvingSymlinksInPath().deletingLastPathComponent().path == folder.resolvingSymlinksInPath().path {
                    await model.open(url: url)
                    continue
                }
                #endif
                await model.open(url: testCopy(of: url))
            }
        }
    }
}

#endif
