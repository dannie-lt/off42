import AppKit
import PDFKit
import Shared

enum PrinterFilePanel {
    static func load(_ url: URL) throws -> Data {
        let size = try url.resourceValues(forKeys: [.fileSizeKey]).fileSize
        guard let size, (1...10_000_000).contains(size) else { throw PrinterJobError.limit }
        let data = try Data(contentsOf: url, options: .mappedIfSafe)
        guard data.count <= 10_000_000 else { throw PrinterJobError.limit }
        return data
    }
    @MainActor static func openDocument(at url: URL, format name: String, stock: String) throws -> PDFDoc {
        let (format, profile) = try PDFPrinterFiles.settings(name, stock)
        let data = try PDFPrinterFiles.toPDF(load(url), format: format, profile: profile)
        guard let pdf = PDFDocument(data: data) else { throw PrinterJobError.invalid }
        let doc = PDFDoc(pdf: pdf)
        NSDocumentController.shared.addDocument(doc)
        doc.makeWindowControllers()
        doc.showWindows()
        doc.updateChangeCount(.changeDone)
        return doc
    }

    static func choose() -> (String, String)? {
        let format = NSPopUpButton(frame: .zero, pullsDown: false)
        format.addItems(withTitles: ["ZPL — 8 dots/mm", "TSPL — 8 dots/mm", "EZPL — 8 dots/mm", "SBPL — 8 dots/mm", "Brother QL-800 — 300 dpi"])
        let stock = NSPopUpButton(frame: .zero, pullsDown: false)
        stock.addItems(withTitles: ["62 mm continuous", "62 × 29 mm", "62 × 100 mm"])
        let stack = NSStackView(views: [NSTextField(labelWithString: L("Format and printer:")), format, NSTextField(labelWithString: L("Brother media:")), stock])
        stack.orientation = .vertical; stack.alignment = .leading; stack.spacing = 8; stack.frame = NSRect(x: 0, y: 0, width: 300, height: 110)
        let alert = NSAlert(); alert.messageText = L("Printer file format")
        alert.informativeText = L("Printer files contain flattened black and white pages. SBPL and Brother jobs may include padding. Choose the matching printer and media.")
        alert.accessoryView = stack; alert.addButton(withTitle: L("Continue")); alert.addButton(withTitle: L("Cancel"))
        guard alert.runModal() == .alertFirstButtonReturn else { return nil }
        return (["zpl","tspl","ezpl","sbpl","brother"][format.indexOfSelectedItem], ["continuous","62x29","62x100"][stock.indexOfSelectedItem])
    }
}
extension AppDelegate {
    @MainActor @objc func importPrinterFileAction(_ sender: Any?) {
        guard let (name, stock) = PrinterFilePanel.choose() else { return }
        let panel = NSOpenPanel(); panel.allowsMultipleSelection = false
        panel.message = L("Choose a printer file to import as a new PDF")
        let audit = sender as? PrinterFixtureSelection
        if let audit { audit.configure(panel) }
        let result = panel.runModal()
        if audit != nil { print("PDF42 Open: response", result.rawValue, "files", panel.urls.count) }
        guard result == .OK, let url = panel.url else { return }
        if let audit, !audit.accept(url) { return }
        do {
            let doc = try PrinterFilePanel.openDocument(at: url, format: name, stock: stock)
            audit?.importedDocument = doc
        } catch { NSApp.presentError(error) }
    }
}
extension EditorWindowController {
    @objc func exportPrinterFileAction(_ sender: Any?) {
        guard let (name, stock) = PrinterFilePanel.choose(), let window else { return }
        let panel = NSSavePanel(); panel.nameFieldStringValue = "label." + (name == "brother" ? "bin" : name)
        panel.message = L("Export flattened printer file at the selected printer resolution")
        let audit = sender as? PrinterFixtureSelection
        if let audit {
            panel.directoryURL = audit.exportURL.deletingLastPathComponent()
            panel.nameFieldStringValue = audit.exportURL.lastPathComponent
        }
        panel.beginSheetModal(for: window) { [self] response in
            if let audit { audit.exportCompleted = true }
            guard response == .OK, let url = panel.url else { return }
            if let audit, !audit.acceptExport(url) { return }
            do {
                if let source = pdfDoc?.fileURL, source.standardizedFileURL == url.standardizedFileURL { throw PrinterJobError.invalid }
                prepareForSave(); let snapshot = try exportSnapshot()
                let (format, profile) = try PDFPrinterFiles.settings(name, stock)
                let data = try PDFPrinterFiles.fromPDF(snapshot, format: format, profile: profile)
                try data.write(to: url, options: .atomic)
            } catch { presentError(error) }
        }
    }
}
