import AppKit
import Shared
import PDFKit
import Quartz

/// Smaller PDFs the way Preview's "Reduce File Size" does it, with sane settings: pictures are
/// downsampled to a target resolution and re-encoded as JPEG through a Quartz filter; text and
/// vector graphics stay as they are (searchable, sharp). Never returns a file bigger than the original.
enum PDFCompressor {
    enum Level: Int, CaseIterable {
        case smallest, balanced, high

        var title: String {
            switch self {
            case .smallest: return L("Smallest (100 dpi)")
            case .balanced: return L("Balanced (150 dpi)")
            case .high: return L("High quality (220 dpi)")
            }
        }

        var dpi: Int { [100, 150, 220][rawValue] }
        var quality: Double { [0.5, 0.62, 0.78][rawValue] }
        static func named(_ s: String) -> Level? { ["smallest": .smallest, "balanced": .balanced, "high": .high][s.lowercased()] }
    }

    private static func filter(_ level: Level) -> QuartzFilter? {
        let plist: [String: Any] = [
            "Domains": ["Applications": true, "Printing": true],
            "FilterData": ["ColorSettings": ["ImageSettings": [
                "Compression Quality": level.quality, "ImageCompression": "ImageJPEGCompress",
                "ImageScaleSettings": ["ImageScaleFactor": 0.0, "ImageResolution": level.dpi, "ImageScaleInterpolate": true,
                                       "ImageSizeMax": 0, "ImageSizeMin": 0],
            ]]],
            "FilterType": 1, "Name": "PDF42 \(level.dpi) dpi",
        ]
        return QuartzFilter(properties: plist)
    }

    /// A successful encode can produce no reduction. A failed encode must be reported to the caller.
    static func compress(_ doc: PDFDocument, level: Level, original: Int,
                         temporaryDirectory: URL = FileManager.default.temporaryDirectory) throws -> Data? {
        guard let filter = filter(level) else { throw CocoaError(.fileWriteUnknown) }
        let out = temporaryDirectory.appendingPathComponent("PDF42-\(UUID().uuidString).pdf")
        defer { try? FileManager.default.removeItem(at: out) }
        guard doc.write(to: out, withOptions: [PDFDocumentWriteOption(rawValue: "QuartzFilter"): filter]) else {
            throw CocoaError(.fileWriteUnknown, userInfo: [NSURLErrorKey: out])
        }
        // Form repair only appends an incremental update. An oversized Quartz
        // output cannot become smaller, so avoid loading and parsing it again.
        if let bytes = try out.resourceValues(forKeys: [.fileSizeKey]).fileSize {
            guard bytes > 0 else { throw CocoaError(.fileReadCorruptFile) }
            guard bytes < original else { return nil }
        }
        let raw = try Data(contentsOf: out, options: .mappedIfSafe)
        guard !raw.isEmpty else { throw CocoaError(.fileReadCorruptFile) }
        let data = AcroFormFixer.ensureFields(raw)
        return data.count < original ? data : nil
    }

    static func sizeText(_ bytes: Int) -> String { ByteCountFormatter.string(fromByteCount: Int64(bytes), countStyle: .file) }
}

struct CompressedPDF {
    let bytes: Data
    let document: PDFDocument
    let extras: DocumentExtras

    init(_ bytes: Data) throws {
        guard let document = PDFDocument(data: bytes) else { throw CocoaError(.fileReadCorruptFile) }
        self.bytes = bytes
        self.document = document
        self.extras = DocumentExtras.read(bytes, pdf: document)
    }
}

/// Only the worker writing a particular level touches its PDFKit document. The UI reads
/// completed results on the main thread and remains cancellable while Quartz is writing.
final class CompressionDialog: NSObject {
    typealias Estimate = (PDFCompressor.Level, Operation) throws -> CompressedPDF?
    private let estimate: Estimate
    private let original: Int
    let alert = NSAlert()
    let popup = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 330, height: 26), pullsDown: false)
    private let workers = OperationQueue()
    private var requested = Set<PDFCompressor.Level>()
    private var results: [PDFCompressor.Level: Result<CompressedPDF?, Error>] = [:]
    private var active = true

    init(original: Int, signed: Bool, estimate: @escaping Estimate) {
        self.original = original
        self.estimate = estimate
        super.init()
        workers.qualityOfService = .userInitiated
        popup.addItems(withTitles: PDFCompressor.Level.allCases.map(\.title))
        popup.selectItem(at: PDFCompressor.Level.balanced.rawValue)
        popup.target = self
        popup.action = #selector(selectionChanged)
        alert.messageText = L("Reduce File Size")
        alert.informativeText = L("Now: %@. Pictures are made smaller; text stays sharp and searchable.", PDFCompressor.sizeText(original))
        if signed { alert.informativeText += "\n" + L("The digital signature will be removed from the compressed file.") }
        alert.accessoryView = popup
        alert.addButton(withTitle: L("Save Copy…"))
        alert.addButton(withTitle: L("Compress This Document"))
        alert.addButton(withTitle: L("Cancel"))
    }

    private var selected: PDFCompressor.Level { PDFCompressor.Level(rawValue: popup.indexOfSelectedItem)! }

    func present(for window: NSWindow, completion: @escaping (NSApplication.ModalResponse, Result<CompressedPDF?, Error>) -> Void) {
        NotificationCenter.default.addObserver(self, selector: #selector(cancel), name: NSWindow.willCloseNotification, object: window)
        selectionChanged()
        alert.beginSheetModal(for: window) { [self] response in
            let result = results[selected]
            let accepted = active && (response == .alertFirstButtonReturn || response == .alertSecondButtonReturn)
            cancel()
            if accepted, let result { completion(response, result) }
        }
    }

    @objc private func cancel() {
        active = false
        workers.cancelAllOperations()
        results.removeAll()
        NotificationCenter.default.removeObserver(self)
    }

    @objc func selectionChanged() {
        let ready = results[selected] != nil
        alert.buttons[0].isEnabled = ready
        alert.buttons[1].isEnabled = ready
        request(selected)
    }

    private func request(_ level: PDFCompressor.Level) {
        guard active, requested.insert(level).inserted else { return }
        popup.item(at: level.rawValue)?.title = level.title + " — " + L("estimating…")
        let operation = BlockOperation()
        operation.addExecutionBlock { [weak self, weak operation, estimate] in
            guard let operation, !operation.isCancelled else { return }
            let result = Result { try autoreleasepool { try estimate(level, operation) } }
            guard !operation.isCancelled else { return }
            DispatchQueue.main.async { [weak self] in self?.didEstimate(level, result) }
        }
        workers.addOperation(operation)
    }

    private func didEstimate(_ level: PDFCompressor.Level, _ result: Result<CompressedPDF?, Error>) {
        guard active else { return }
        results[level] = result
        let text: String
        switch result {
        case .success(.some(let copy)):
            let data = copy.bytes
            let saved = 100 - Int((Double(data.count) / Double(max(1, original)) * 100).rounded())
            text = "\(PDFCompressor.sizeText(data.count)) (−\(saved)%)"
        case .success(.none): text = L("no gain")
        case .failure(let error): text = error.localizedDescription
        }
        popup.item(at: level.rawValue)?.title = level.title + " — " + text
        selectionChanged()
        // Estimate other choices one by one. Selecting a level starts it immediately.
        if let next = PDFCompressor.Level.allCases.first(where: { !requested.contains($0) }) { request(next) }
    }
}

extension EditorWindowController {
    @objc func reduceSizeAction(_ sender: Any?) {
        guard let doc = pdfDoc, let pdf, let window else { return }
        prepareForSave()
        // Untouched file bytes already form an immutable snapshot. User overlays and in-place
        // editors must use the normal save path, which bakes redactions and pending changes.
        let originalBytes = !doc.isDocumentEdited && !pdf.isEncrypted && !doc.keepCompareHighlights
            && doc.extras.dirty.isEmpty && doc.undoManager?.canUndo != true ? doc.originalData : nil
        let bytes: Data
        do { bytes = try originalBytes ?? doc.data(ofType: "com.adobe.pdf") } catch { presentError(error); return }
        let original = bytes.count
        let revision = doc.revision
        let dialog = CompressionDialog(original: original, signed: !doc.signatures.isEmpty) { level, operation in
            guard var snapshot = PDFDocument(data: bytes) else { throw CocoaError(.fileReadCorruptFile) }
            // Whiteout annotations may already be present in an opened file. Preserve Save's
            // redaction semantics when working directly from that file's bytes.
            if originalBytes != nil, (0..<snapshot.pageCount).contains(where: {
                snapshot.page(at: $0)?.annotations.contains(where: \.isWhiteout) == true
            }) {
                guard let baked = PageOverlay.bakedData(snapshot), let redacted = PDFDocument(data: baked) else { throw CocoaError(.fileWriteUnknown) }
                snapshot = redacted
            }
            guard !operation.isCancelled else { throw CocoaError(.userCancelled) }
            guard let compressed = try PDFCompressor.compress(snapshot, level: level, original: original) else { return nil }
            guard !operation.isCancelled else { throw CocoaError(.userCancelled) }
            let data = DocumentWriter.apply(compressed, extras: DocumentExtras.read(bytes, pdf: snapshot), pdf: snapshot)
            return data.count < original && !operation.isCancelled ? try CompressedPDF(data) : nil
        }
        func stillCurrent() -> Bool {
            guard pdfDoc === doc, self.pdf === pdf, doc.revision == revision, !pdfView.hasPendingTextEdit else {
                banner.show(.warning, L("The document changed. Run Reduce File Size again."))
                return false
            }
            return true
        }
        dialog.present(for: window) { [self] response, result in
            guard stillCurrent() else { return }
            let copy: CompressedPDF
            switch result {
            case .failure(let error): presentError(error); return
            case .success(.none):
                let message = NSAlert()
                message.messageText = L("The file is already compact")
                message.informativeText = L("Compression would not make it smaller. Try a lower quality level.")
                message.beginSheetModal(for: window)
                return
            case .success(.some(let compressed)): copy = compressed
            }
            let summary = L("%@ → %@", PDFCompressor.sizeText(original), PDFCompressor.sizeText(copy.bytes.count))
            if response == .alertSecondButtonReturn {
                applyCompressedDocument(copy.document, extras: copy.extras)
                banner.show(.success, L("Compressed: %@. Save to keep the change.", summary))
                return
            }
            let panel = NSSavePanel()
            panel.allowedContentTypes = [.pdf]
            let base = doc.fileURL?.deletingPathExtension().lastPathComponent ?? doc.displayName ?? L("Document")
            panel.nameFieldStringValue = L("%@ (compressed).pdf", base)
            panel.beginSheetModal(for: window) { r in
                guard r == .OK, let url = panel.url, stillCurrent() else { return }
                do {
                    try copy.bytes.write(to: url, options: .atomic)
                    self.banner.show(.success, L("Saved: %@", summary))
                } catch { self.presentError(error) }
            }
        }
    }

    /// Compression changes the document owned by Save as well as its view, and remains undoable.
    func applyCompressedDocument(_ replacement: PDFDocument, extras: DocumentExtras) {
        guard let doc = pdfDoc else { return }
        let old = doc.pdf, oldExtras = doc.extras
        doc.pdf = replacement
        doc.extras = extras
        replaceDocument(replacement)
        undo?.registerUndo(withTarget: self) { $0.applyCompressedDocument(old, extras: oldExtras) }
        undo?.setActionName(L("Reduce File Size"))
    }

}
