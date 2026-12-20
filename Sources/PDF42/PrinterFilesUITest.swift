import AppKit
import PDFKit
import Shared

/// A remote panel forwards selection changes through its delegate. Only
/// accept the disposable file, even if the user navigates during the audit.
@MainActor final class PrinterFixtureSelection: NSObject, NSOpenSavePanelDelegate {
    let fixture: URL
    weak var importedDocument: PDFDoc?
    private(set) var selected = false

    private(set) var accepted = false
    var exportURL: URL { fixture.deletingLastPathComponent().appendingPathComponent("export.zpl") }
    private(set) var exportAccepted = false
    var exportCompleted = false

    // Open panels may return a different spelling of a path under /private/tmp.
    // Compare existing files and directories by volume and inode, including
    // when a remote panel hands back an alias to the same file.
    static func sameFile(_ url: URL?, _ expected: URL) -> Bool {
        guard let url, url.isFileURL else { return false }
        var lhs = stat(), rhs = stat()
        guard stat(url.path, &lhs) == 0, stat(expected.path, &rhs) == 0 else { return false }
        return lhs.st_dev == rhs.st_dev && lhs.st_ino == rhs.st_ino
    }

    func acceptExport(_ url: URL) -> Bool {
        exportAccepted = url.lastPathComponent == exportURL.lastPathComponent
            && Self.sameFile(url.deletingLastPathComponent(), exportURL.deletingLastPathComponent())
            && !FileManager.default.fileExists(atPath: url.path)
        if !exportAccepted { print("FAIL PDF printer: unexpected export destination") }
        return exportAccepted
    }

    init(_ url: URL) { fixture = url }

    func configure(_ panel: NSOpenPanel) {
        panel.directoryURL = fixture.deletingLastPathComponent()
        if ProcessInfo.processInfo.environment["K42_PRINTER_MANUAL_DIR"] == nil { panel.delegate = self }
        panel.message += " — " + fixture.lastPathComponent
    }

    func accept(_ url: URL) -> Bool {
        accepted = Self.sameFile(url, fixture)
        if !accepted { print("FAIL PDF printer: selection is not the audit fixture") }
        return accepted
    }

    func panelSelectionDidChange(_ sender: Any?) {
        guard let panel = sender as? NSOpenPanel else { return }
        selected = panel.urls.count == 1 && Self.sameFile(panel.urls.first, fixture)
    }
}

extension EditorWindowController {
    @MainActor func auditPrinterFiles() async -> Bool {
        let manualFolder = ProcessInfo.processInfo.environment["K42_PRINTER_MANUAL_DIR"].map { URL(fileURLWithPath: $0, isDirectory: true) }
        let folder = manualFolder ?? FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        let fixture = folder.appendingPathComponent("sample.zpl")
        let saved = folder.appendingPathComponent("saved.pdf")
        // An unattached PDFView also starts Vision on the page preview.
        // Keep the non-byte-aligned width and asymmetric dots, with enough
        // rows for the preview. The CLI covers the original two-row label.
        let expected = Data("^XA^MNY^PW9^LL8^LH0,0^FO0,0^GFA,16,16,2,80804000200010000800040002000100^FS^XZ".utf8)
        do {
            if manualFolder == nil { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: false) }
            guard try FileManager.default.contentsOfDirectory(atPath: folder.path).isEmpty else {
                print("FAIL PDF printer: fixture directory is not empty"); return false
            }
            try expected.write(to: fixture, options: .withoutOverwriting)
        } catch { print("FAIL PDF printer: fixture", error); return false }
        defer { if manualFolder == nil { try? FileManager.default.removeItem(at: folder) } }
        // Diagnose the conversion separately even when the manual panel times out.
        // The native import and export below must still pass independently.
        var codecPassed = true
        if manualFolder != nil {
            do {
                let (format, profile) = try PDFPrinterFiles.settings("zpl", "continuous")
                let data = try PDFPrinterFiles.toPDF(PrinterFilePanel.load(fixture), format: format, profile: profile)
                guard let pdf = PDFDocument(data: data), pdf.pageCount == 1,
                      try PDFPrinterFiles.fromPDF(pdf, format: format, profile: profile) == expected
                else { throw PrinterJobError.invalid }
                print("PDF42 sample.zpl -> PDF -> ZPL: exact match")
            } catch {
                codecPassed = false
                print("FAIL PDF printer: direct conversion", error)
            }
            fflush(stdout)
        }
        let selection = PrinterFixtureSelection(fixture)
        let exported = selection.exportURL
        let before = Set(NSDocumentController.shared.documents.map { ObjectIdentifier($0) })
        func descendants(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(descendants) }
        func chooseFormat() -> Bool {
            guard let content = NSApp.modalWindow?.contentView,
                  let button = descendants(content).compactMap({ $0 as? NSButton }).first(where: { $0.title == L("Continue") })
            else { return false }
            button.performClick(nil)
            return true
        }
        func same(_ a: URL?, _ b: URL) -> Bool {
            PrinterFixtureSelection.sameFile(a, b)
        }

        func panelTimer(_ action: @escaping @MainActor (Timer) -> Void) -> Timer {
            let timer = Timer(timeInterval: 0.04, repeats: true) { timer in
                MainActor.assumeIsolated { action(timer) }
            }
            RunLoop.main.add(timer, forMode: .modalPanel)
            return timer
        }

        // The remote open panel ignores nameFieldStringValue. Show just the test
        // file, then wait for the real selection before approving it.
        var dialog = false, opened = false
        var openReady: Date?
        var requested = false
        var confirmDeadline: Date?
        var deadline = Date(timeIntervalSinceNow: manualFolder == nil ? 15 : 20)
        let timer = panelTimer { timer in
            if Date() > deadline {
                timer.invalidate()
                print("FAIL PDF printer: selection timeout", "requested", requested, "selected", selection.selected, "accepted", selection.accepted)
                if let panel = NSApp.modalWindow as? NSOpenPanel { panel.cancel(nil) }
                else { NSApp.abortModal() }
                return
            }
            if !dialog { dialog = chooseFormat(); return }
            guard !opened, let panel = NSApp.windows.compactMap({ $0 as? NSOpenPanel }).first(where: { $0.isVisible }) else { return }
            if openReady == nil {
                if manualFolder != nil {
                    deadline = Date(timeIntervalSinceNow: 300)
                    NSApp.activate(ignoringOtherApps: true)
                    panel.makeKeyAndOrderFront(nil)
                    print("PDF42 waiting for", fixture.path)
                    fflush(stdout)
                }
                openReady = Date(timeIntervalSinceNow: 0.45)
                return
            }
            // Manual confirmation may close the panel between two timer ticks.
            // Use the actual returned URL below in both modes.
            guard manualFolder == nil, panel.isKeyWindow, NSApp.isActive, same(panel.directoryURL, folder) else { return }
            if selection.selected || (panel.urls.count == 1 && same(panel.urls.first, fixture)) {
                if confirmDeadline == nil {
                    print("PDF42 confirm fixture"); fflush(stdout)
                    confirmDeadline = Date(timeIntervalSinceNow: 1.5)
                } else if let confirmDeadline, Date() >= confirmDeadline {
                    opened = true
                    panel.ok(nil)
                }
            } else if !requested, let ready = openReady, Date() >= ready {
                requested = true
                print("PDF42 select fixture", ProcessInfo.processInfo.processIdentifier)
                fflush(stdout)
            }
        }
        await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
            Timer.scheduledTimer(withTimeInterval: 0.01, repeats: false) { _ in
                _ = NSApp.sendAction(#selector(AppDelegate.importPrinterFileAction(_:)), to: NSApp.delegate, from: selection)
                continuation.resume()
            }
        }
        timer.invalidate()
        let openedInPanel = dialog && selection.accepted
        var imported = selection.importedDocument
        if !openedInPanel {
            print("FAIL PDF printer: format confirmed", dialog, "file accepted", selection.accepted)
            // Keep Open failure fatal, but diagnose the rest of the path independently.
            guard manualFolder == nil else { return false }
            print("PDF42 diagnosing import directly from the isolated fixture")
            do { imported = try PrinterFilePanel.openDocument(at: fixture, format: "zpl", stock: "continuous") }
            catch { print("FAIL PDF printer: direct import", error); return false }
        }
        guard let doc = imported else {
            print("FAIL PDF printer: no live document returned by import"); return false
        }
        guard !before.contains(ObjectIdentifier(doc)) else {
            print("FAIL PDF printer: import reused an existing document"); return false
        }
        defer { doc.close() }
        // The app can still be finishing the window transition after runModal.
        let registrationDeadline = Date(timeIntervalSinceNow: 1)
        func registered() -> Bool { NSDocumentController.shared.documents.contains { $0 === doc } }
        while !registered() && Date() < registrationDeadline { try? await Task.sleep(nanoseconds: 20_000_000) }
        print("PDF42 import: registered", registered(), "untitled", doc.fileURL == nil,
              "edited", doc.isDocumentEdited, "pages", doc.pdf.pageCount, "editor", doc.editor?.pdfDoc === doc)
        guard registered(), doc.fileURL == nil, doc.isDocumentEdited, doc.pdf.pageCount == 1, doc.editor?.pdfDoc === doc else {
            print("FAIL PDF printer: imported document state"); return false
        }
        print("PDF42 imported sample.zpl"); fflush(stdout)
        let sourceBefore: Data
        do {
            sourceBefore = try doc.data(ofType: "com.adobe.pdf")
            try sourceBefore.write(to: saved, options: .atomic)
            guard let reopened = PDFDocument(url: saved), reopened.pageCount == 1, let page = reopened.page(at: 0),
                  abs(page.bounds(for: .mediaBox).width * 25.4 / 72 * 8 - 9) < 0.02,
                  abs(page.bounds(for: .mediaBox).height * 25.4 / 72 * 8 - 8) < 0.02 else {
                print("FAIL PDF printer: saved/reopened geometry"); return false
            }
        } catch { print("FAIL PDF printer: saved/reopened data", error); return false }
        guard let editor = doc.editor else { print("FAIL PDF printer: missing imported editor"); return false }
        var choseExport = false, savedJob = false
        var saveReady: Date?
        let exportDeadline = Date(timeIntervalSinceNow: manualFolder == nil ? 10 : 90)
        let exportTimer = panelTimer { timer in
            if Date() > exportDeadline {
                timer.invalidate()
                if let sheet = editor.window?.attachedSheet as? NSSavePanel { sheet.cancel(nil) }
                else if NSApp.modalWindow != nil { NSApp.abortModal() }
                return
            }
            if !choseExport { choseExport = chooseFormat(); return }
            guard !savedJob, let panel = NSApp.windows.compactMap({ $0 as? NSSavePanel }).first(where: { $0.isVisible && !($0 is NSOpenPanel) }) else { return }
            if saveReady == nil {
                print("PDF42 waiting to save export.zpl"); fflush(stdout)
                saveReady = Date(timeIntervalSinceNow: 0.3)
            }
            guard let saveReady, Date() >= saveReady else { return }
            if same(panel.directoryURL, folder), panel.nameFieldStringValue == exported.lastPathComponent {
                savedJob = true
                panel.ok(nil)
            }
        }
        RunLoop.main.add(exportTimer, forMode: .common)
        _ = NSApp.sendAction(#selector(EditorWindowController.exportPrinterFileAction(_:)), to: editor, from: selection)
        while Date() < exportDeadline && !selection.exportCompleted { try? await Task.sleep(nanoseconds: 40_000_000) }
        exportTimer.invalidate()
        guard choseExport, selection.exportAccepted, (try? Data(contentsOf: exported)) == expected, sourceBefore == (try? Data(contentsOf: saved)),
              (try? Data(contentsOf: fixture)) == expected else {
            print("FAIL PDF printer: export controls, exact raster, and unchanged source", choseExport, savedJob, selection.exportAccepted); return false
        }
        print("PDF42 saved geometry and exact exported ZPL verified")
        guard openedInPanel, codecPassed else { return false }
        print("PDF printer UI regressions: 4/4 passed")
        return true
    }
}
