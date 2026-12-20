import AppKit
import Shared

@objc(SheetDocument)
final class SheetDocument: NSDocument {
    // Any mutation outside applyInput (including a nested edit, import or undo)
    // invalidates the fast path for subsequent constant edits.
    private var constantsOnly = false
    var workbook = Workbook() { didSet { constantsOnly = false } }

    override init() {
        super.init()
        workbook.sheets = [Sheet(name: L("Sheet%d", 1))]
    }

    override class var autosavesInPlace: Bool { false }

    var editor: SheetWindowController? { windowControllers.first as? SheetWindowController }

    override var isDocumentEdited: Bool {
        if super.isDocumentEdited { return true }
        guard let editor, let pending = editor.grid.pendingEdit else { return false }
        return pending.text != editor.editText(at: pending.cell)
    }

    override func makeWindowControllers() {
        let controller = SheetWindowController()
        addWindowController(controller)
        if let root = controller.window?.contentView { signatureState.install(in: root) }
    }

    override func read(from url: URL, ofType typeName: String) throws {
        try super.read(from: url, ofType: typeName)
        signatureState.load(url)
    }

    // MARK: Digital signatures (Office/OpenDocument XMLDSig, Shared)

    lazy var signatureState = DocumentSignatureState(document: self)

    override func updateChangeCount(_ change: NSDocument.ChangeType) {
        super.updateChangeCount(change)
        if change == .changeDone { signatureState.didEdit() }
    }

    override func save(_ sender: Any?) {
        guard signatureState.confirmSave() else { return }
        // A new workbook is saved through the same panel as Save As: every format, with its loss warning.
        if fileURL == nil, let editor, editor.window != nil { editor.runSaveAsPanel(); return }
        super.save(sender)
    }

    /// File › Save As…: format choice (CSV, TSV and PDF included), loss warning and options in the panel (SaveAs.swift).
    override func saveAs(_ sender: Any?) {
        guard let editor, editor.window != nil else { super.saveAs(sender); return }
        editor.runSaveAsPanel()
    }

    /// Delimiter chosen in Save As for a CSV conversion (nil: comma).
    var csvDelimiter: Character?

    private static let workbookType = "org.openxmlformats.spreadsheetml.sheet"

    private var needsWorkbookFormat: Bool {
        workbook.sheets.count > 1 && fileType.map(Self.isCSV) == true
    }

    private static var multipleSheetsMessage: String {
        L("CSV and TSV store one sheet. Save the workbook as XLSX or ODS to keep all sheets, or save the current sheet as CSV with Save As.")
    }

    // Close and Quit use this entry point as well as the Save command. Keep AppKit's
    // completion delegate so cancelling Save As also cancels the pending close.
    override func save(withDelegate delegate: Any?, didSave didSaveSelector: Selector?, contextInfo: UnsafeMutableRawPointer?) {
        if needsWorkbookFormat {
            runModalSavePanel(for: .saveAsOperation, delegate: delegate, didSave: didSaveSelector, contextInfo: contextInfo)
        } else {
            super.save(withDelegate: delegate, didSave: didSaveSelector, contextInfo: contextInfo)
        }
    }

    override func writableTypes(for saveOperation: NSDocument.SaveOperationType) -> [String] {
        let types = super.writableTypes(for: saveOperation)
        if needsWorkbookFormat { return [Self.workbookType, "org.oasis-open.opendocument.spreadsheet"] }
        return workbook.sheets.count > 1 ? types.filter { !Self.isCSV($0) } : types
    }

    override func prepareSavePanel(_ savePanel: NSSavePanel) -> Bool {
        guard super.prepareSavePanel(savePanel) else { return false }
        if needsWorkbookFormat {
            savePanel.message = Self.multipleSheetsMessage
            savePanel.isExtensionHidden = false
        }
        return true
    }

    override var autosavingFileType: String? {
        needsWorkbookFormat ? Self.workbookType : super.autosavingFileType
    }

    override func save(to url: URL, ofType typeName: String, for saveOperation: NSDocument.SaveOperationType,
                       completionHandler: @escaping (Error?) -> Void) {
        super.save(to: url, ofType: typeName, for: saveOperation) { [weak self] error in
            if error == nil, saveOperation == .saveOperation || saveOperation == .saveAsOperation { self?.signatureState.didSave() }
            completionHandler(error)
        }
    }

    @objc func signDocumentAction(_ sender: Any?) { signatureState.sign() }
    @objc func showSignaturesAction(_ sender: Any?) { signatureState.showDetails() }

    static func isCSV(_ typeName: String) -> Bool {
        let t = typeName.lowercased()
        return t.contains("separated-values") || t.contains("csv") || t.contains("tsv")
    }

    override func read(from data: Data, ofType typeName: String) throws {
        let restored = try SpreadsheetFile.readCalculated(data, typeName: typeName)
        // Failed reads leave the live editor intact; successful Revert discards its draft.
        editor?.grid.cancelEdit()
        workbook = restored
        if let editor {
            editor.workbookDidChange()
            editor.restoreView()
            editor.restoreSplit()
        }
    }

    override func data(ofType typeName: String) throws -> Data {
        editor?.grid.commitEdit(move: nil)
        if editor?.grid.isEditing == true {
            throw NSError(domain: "XLS42", code: 1, userInfo: [NSLocalizedDescriptionKey: editor?.lastAlertMessage ?? L("Invalid value")])
        }
        editor?.storeSplit()
        editor?.storeView()
        if typeName.lowercased() == "public.xml" || typeName.lowercased() == "excel 2003 xml spreadsheet" { return try SpreadsheetML.write(workbook) }
        if Self.isCSV(typeName) {
            guard workbook.sheets.count == 1 else {
                throw NSError(domain: "XLS42", code: 2, userInfo: [NSLocalizedDescriptionKey: Self.multipleSheetsMessage])
            }
            let delimiter: Character = SpreadsheetFile.isTSV(typeName) ? "\t" : csvDelimiter ?? ","
            return try XLSX.writeCSV(workbook.sheets[0], delimiter: delimiter, date1904: workbook.date1904)
        }
        return try SpreadsheetFile.writePackage(workbook, ods: typeName.contains("opendocument") || typeName.lowercased().hasSuffix("ods"))
    }

    /// Called after the editor has checked protection, array membership and validation.
    func applyInput(_ input: String, at ref: CellRef, sheet targetIndex: Int) {
        var cell = workbook.sheets[targetIndex][ref]
        if workbook.sheets[targetIndex].arrays[ref] != nil { cell.array = false }
        cell.input = input
        cell.value = input.hasPrefix("=") && input.count > 1 ? .empty : XLSX.constant(input, date1904: workbook.date1904)
        if cell.style.numberFormat == "General", !input.hasPrefix("=") {
            let t = input.trimmingCharacters(in: .whitespaces)
            if t.hasSuffix("%"), case .number = cell.value { cell.style.numberFormat = t.contains(".") || t.contains(",") ? "0.00%" : "0%" }
            else if case .number = cell.value, Double(t.replacingOccurrences(of: ",", with: ".")) == nil, DateMath.parse(t, date1904: workbook.date1904) != nil {
                cell.style.numberFormat = t.contains(":") ? "dd.mm.yyyy hh:mm" : "dd.mm.yyyy"
            }
        }
        let name = L("Typing")
        guard let previous = inputState(sheet: targetIndex, ref: ref) else {
            change(name) { wb in
                wb.sheets[targetIndex].arrays[ref] = nil
                wb.sheets[targetIndex][ref] = cell
            }
            return
        }
        if cell.isFormula || previous.count > 1 {
            // Clearing a neighbour can unblock a spill. Keep the old book only if
            // recalculation actually creates a range outside our saved cells.
            let old = workbook
            workbook.sheets[targetIndex][ref] = cell
            workbook = Calculator.recalculate(workbook)
            if workbook.sheets.contains(where: { !$0.spills.isEmpty }) {
                finishChange(name) { $0.restore(old, name: name) }
                return
            }
        } else {
            workbook.sheets[targetIndex][ref] = cell
            constantsOnly = true
        }
        finishChange(name) { $0.restoreInput(previous, name: name) }
    }

    private struct InputCell {
        let sheet: Int
        let ref: CellRef
        let cell: Cell?
    }

    /// Scalar recalculation can only change the cached values of formula cells.
    /// Keep the original workbook path for arrays, spill cleanup and dense formulas.
    private func inputState(sheet: Int, ref: CellRef) -> [InputCell]? {
        var saved = [InputCell(sheet: sheet, ref: ref, cell: workbook.sheets[sheet].cells[ref])]
        if constantsOnly { return saved }
        for (index, source) in workbook.sheets.enumerated() {
            guard source.arrays.isEmpty, source.spills.isEmpty else { return nil }
            for (key, cell) in source.cells {
                if cell.input.isEmpty && (cell.isBlank || !cell.value.isEmpty) { return nil }
                guard cell.isFormula, index != sheet || key != ref else { continue }
                guard saved.count < 1024 else { return nil }
                saved.append(InputCell(sheet: index, ref: key, cell: cell))
            }
        }
        return saved
    }

    private func restoreInput(_ saved: [InputCell], name: String) {
        // Swap exact cells, including missing keys and volatile results. Never re-evaluate RAND on undo.
        let inverse = saved.map { InputCell(sheet: $0.sheet, ref: $0.ref, cell: workbook.sheets[$0.sheet].cells[$0.ref]) }
        for entry in saved { workbook.sheets[entry.sheet].cells[entry.ref] = entry.cell }
        undoManager?.registerUndo(withTarget: self) { $0.restoreInput(inverse, name: name) }
        undoManager?.setActionName(name)
        editor?.workbookDidChange()
    }

    /// Applies an undoable change to the workbook, recalculates and refreshes the window.
    func change(_ name: String, recalc: Bool = true, _ body: (inout Workbook) -> Void) {
        let old = workbook
        body(&workbook)
        // Formatting-only changes don't need a recalculation (big sheets stay fast).
        if recalc { workbook = Calculator.recalculate(workbook) }
        finishChange(name) { $0.restore(old, name: name) }
    }

    private func finishChange(_ name: String, undo: @escaping (SheetDocument) -> Void) {
        undoManager?.beginUndoGrouping()
        undoManager?.registerUndo(withTarget: self, handler: undo)
        undoManager?.setActionName(name)
        undoManager?.endUndoGrouping()
        editor?.workbookDidChange()
    }

    private func restore(_ wb: Workbook, name: String) {
        let current = workbook
        workbook = wb
        undoManager?.registerUndo(withTarget: self) { $0.restore(current, name: name) }
        undoManager?.setActionName(name)
        editor?.workbookDidChange()
    }

    /// Non-undoable live update (column resize preview).
    func preview(_ body: (inout Workbook) -> Void) {
        body(&workbook)
        editor?.grid.rebuildLayout()
    }

    override func printOperation(withSettings printSettings: [NSPrintInfo.AttributeKey: Any]) throws -> NSPrintOperation {
        editor?.grid.commitEdit(move: nil)
        if editor?.grid.isEditing == true { throw NSError(domain: "XLS42", code: 1, userInfo: [NSLocalizedDescriptionKey: editor?.lastAlertMessage ?? L("Invalid value")]) }
        let options = SheetExport.Options.saved
        if options.scope == .selection, editor == nil { options.scope = .sheet }
        let info = SheetExport.printInfo(from: printInfo)
        let view = SheetPrintView(workbook: workbook, activeSheet: editor?.sheetIndex ?? 0,
                                  selection: editor?.printSelection, options: options)
        view.prepare(info)
        let op = NSPrintOperation(view: view, printInfo: info)
        op.jobTitle = displayName
        op.printPanel.options.formUnion([.showsPaperSize, .showsOrientation, .showsScaling, .showsPreview, .showsPageSetupAccessory])
        op.printPanel.addAccessoryController(SheetPrintAccessory(options: options))
        ProductionPrint.install(on: op)
        return op
    }

}
