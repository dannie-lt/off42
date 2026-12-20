import AppKit
import PDFKit
import Shared

/// A `.lbl42` file: the whole label design, its data, batch and print settings as JSON (label42::design).
/// Every edit goes through `change`, which records an undo step holding the previous model.
@objc(LabelFile)
final class LabelFile: NSDocument {
    static let typeName = "com.sfzorin.lbl42.label"

    private(set) var model: LabelModel
    /// Called after every change (edits, undo, redo, revert).
    var onChange: (() -> Void)?
    /// Consecutive edits with the same key (typing in one field, dragging one element) form one undo step.
    private var coalescing: (key: String, time: Date)?

    override init() {
        model = (try? LabelCore.template("blank", lang: LabelFile.coreLanguage)) ?? LabelModel(label: LabelSize(width: 70, height: 37))
        super.init()
    }

    convenience init(model: LabelModel) {
        self.init()
        self.model = model
    }

    /// Templates and messages exist in Russian and English; other languages use English.
    static var coreLanguage: String { Language.current == .ru ? "ru" : "en" }

    override class var autosavesInPlace: Bool { true }
    override class var readableTypes: [String] { [typeName] }
    override class var writableTypes: [String] { [typeName] }
    override class func isNativeType(_ type: String) -> Bool { type == typeName }

    override func fileNameExtension(forType typeName: String, saveOperation: NSDocument.SaveOperationType) -> String? { "lbl42" }

    override func makeWindowControllers() {
        addWindowController(LabelWindowController(file: self))
    }

    override func data(ofType typeName: String) throws -> Data {
        // A subsequent edit must undo to this version even if it arrives within the typing interval.
        breakCoalescing()
        return try LabelModel.encoder.encode(model)
    }

    override func read(from data: Data, ofType typeName: String) throws {
        let decoded: LabelModel
        do {
            decoded = try JSONDecoder().decode(LabelModel.self, from: data)
        } catch {
            throw LabelCore.Failure(message: L("This is not an LBL42 label file."))
        }
        try LabelCore.validate(decoded)
        model = decoded
        coalescing = nil
        onChange?()
    }

    /// Applies an edit as one undo step (or merges it into the previous step with the same `coalesce` key).
    func change(_ name: String, coalesce: String? = nil, _ edit: (inout LabelModel) -> Void) {
        var next = model
        edit(&next)
        guard next != model else { return }
        if let coalesce, let last = coalescing, last.key == coalesce, Date().timeIntervalSince(last.time) < 1.5 {
            model = next
            coalescing = (coalesce, Date())
            // NSDocument counts the registered undo group once. An extra change here
            // would keep the document dirty even after Undo restores the saved model.
            onChange?()
            return
        }
        coalescing = coalesce.map { ($0, Date()) }
        replace(with: next, name: name)
    }

    /// Ends merging: the next edit starts a new undo step.
    func breakCoalescing() { coalescing = nil }

    private func replace(with next: LabelModel, name: String) {
        let previous = model
        model = next
        undoManager?.registerUndo(withTarget: self) { file in
            file.coalescing = nil
            file.replace(with: previous, name: name)
        }
        undoManager?.setActionName(name)
        onChange?()
    }

    // MARK: - Printing (File › Print prints the sheets or the roll as laid out in the window)

    override func printOperation(withSettings printSettings: [NSPrintInfo.AttributeKey: Any]) throws -> NSPrintOperation {
        try printOperation(test: false)
    }

    /// `test`: the sheet layout with die-cut outlines, for plain paper.
    func printOperation(test: Bool) throws -> NSPrintOperation {
        let roll = model.output.target == "roll" && !test
        let data = roll ? try LabelCore.bytes("rollPdf", document: model)
                        : try LabelCore.bytes("sheetPdf", document: model, ["test": test])
        guard let pdf = PDFDocument(data: data) else { throw LabelCore.Failure(message: L("The label core returned no data.")) }
        let info = (printInfo.copy() as? NSPrintInfo) ?? NSPrintInfo()
        let first = pdf.page(at: 0)?.bounds(for: .mediaBox).size ?? NSSize(width: 595.28, height: 841.89)
        info.paperSize = first
        info.topMargin = 0; info.bottomMargin = 0; info.leftMargin = 0; info.rightMargin = 0
        info.horizontalPagination = .fit
        info.verticalPagination = .fit
        info.isHorizontallyCentered = false
        info.isVerticallyCentered = false
        info.orientation = first.width > first.height ? .landscape : .portrait
        guard let operation = pdf.printOperation(for: info, scalingMode: .pageScaleNone, autoRotate: false) else {
            throw LabelCore.Failure(message: L("This document cannot be printed."))
        }
        operation.jobTitle = displayName
        return operation
    }
}

/// File › New opens a blank label (the start window's New tab has the templates); handoff files from XLS42, DOC42 and PDF42 open as new untitled labels.
final class LabelDocumentController: NSDocumentController {
    override func newDocument(_ sender: Any?) { Starter.open(template: "blank") }

    override var defaultType: String? { LabelFile.typeName }
    override var documentClassNames: [String] { ["LabelFile"] }
    override func documentClass(forType typeName: String) -> AnyClass? { LabelFile.self }
    override func typeForContents(of url: URL) throws -> String { LabelFile.typeName }

    override func openDocument(withContentsOf url: URL, display displayDocument: Bool,
                               completionHandler: @escaping (NSDocument?, Bool, Error?) -> Void) {
        if LabelHandoff.isHandoff(url) {
            do {
                let model = try LabelHandoff.receive(url)
                let file = openUntitled(model)
                completionHandler(file, false, nil)
            } catch {
                completionHandler(nil, false, error)
            }
            return
        }
        super.openDocument(withContentsOf: url, display: displayDocument, completionHandler: completionHandler)
    }

    @discardableResult
    func openUntitled(_ model: LabelModel) -> LabelFile {
        let file = LabelFile(model: model)
        addDocument(file)
        file.makeWindowControllers()
        file.showWindows()
        AppDelegate.shared?.closeGallery()
        return file
    }
}
