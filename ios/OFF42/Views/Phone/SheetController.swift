import Observation
import SwiftUI
import UIKit

/// A selected block of cells (zero-based, inclusive), anchored where the selection started.
struct CellRange: Equatable {
    var anchor: CellKey
    var focus: CellKey

    var top: Int { min(anchor.row, focus.row) }
    var bottom: Int { max(anchor.row, focus.row) }
    var left: Int { min(anchor.column, focus.column) }
    var right: Int { max(anchor.column, focus.column) }
    var isSingle: Bool { top == bottom && left == right }
    var count: Int { (bottom - top + 1) * (right - left + 1) }

    static func cell(_ row: Int, _ column: Int) -> CellRange { CellRange(anchor: CellKey(row: row, column: column), focus: CellKey(row: row, column: column)) }

    static func address(_ row: Int, _ column: Int) -> String { Sheets.columnName(column) + String(row + 1) }
    var text: String { isSingle ? Self.address(top, left) : Self.address(top, left) + ":" + Self.address(bottom, right) }
    func contains(_ row: Int, _ column: Int) -> Bool { row >= top && row <= bottom && column >= left && column <= right }
}

/// One sheet as the edit session shows it.
struct SheetData {
    var cells: [CellKey: String] = [:]
    var inputs: [CellKey: String] = [:]
    var looks: [CellKey: CellLook] = [:]
    var formats: [CellKey: String] = [:]
    var usedRows = 0
    var usedColumns = 0
    var frozenRows = 0
    var frozenColumns = 0
    var widths: [Int: CGFloat] = [:]
    var filter: String?
    /// The filtered column (zero-based) while a filter is on.
    var filterColumn: Int?
    var charts: [SheetChart] = []
    var truncated = false
}

/// XLS42's phone editor state: the workbook in an edit session, the sheet on screen, the selected range and the
/// input being typed. Every command is one step of the session; the session is written into the file shortly after
/// (one step of the file's Undo history, saved in place).
@MainActor
@Observable
final class SheetController: PendingFileEditor {
    private(set) var sheets: [String] = []
    private(set) var sheet = SheetData()
    var index = 0
    var selection = CellRange.cell(0, 0)
    var input = ""
    var editingInput = false
    /// Formula Point Mode state: UTF-16 caret/selection in `FormulaField`, last pointed reference range, and origin cell/sheet.
    var selectionUTF16 = NSRange(location: 0, length: 0)
    var requestedCaretUTF16: Int?
    var pointedRange: NSRange?
    var originSheet: Int?
    var originSelection: CellRange?
    var pointKeyboard = false
    var arrowAnchor: CellKey?
    var arrowCursor: CellKey?
    var readOnly = true
    var reason: String?
    var failure: String?
    var summary: (sum: Double, average: Double)?
    /// A whole row or column chosen by its header (XlsRow: the context bar of quick actions).
    var line: SheetLine?
    /// The chart tapped on the grid (its sheet opens).
    var selectedChart: Int?
    /// Bumped when the grid must redraw.
    private(set) var revision = 0

    @ObservationIgnored private(set) var fileID = 0
    @ObservationIgnored private var ext = ""
    @ObservationIgnored private weak var model: AppModel?
    @ObservationIgnored private var session: EditSession?
    @ObservationIgnored private var loadedBytes: Data?
    private var saves = EditorSaveQueue()
    var dirty: Bool { saves.dirty }
    var hasPendingChanges: Bool { dirty || editingInput }
    /// The session could not open the workbook (the screen falls back to the older editor).
    var unsupported = false

    func load(_ file: OpenedFile, model: AppModel) async {
        self.model = model
        fileID = file.id
        ext = file.ext.lowercased()
        guard file.bytes != loadedBytes else { return }
        let bytes = file.bytes, ext = ext
        do {
            let requested = index
            let (session, root) = try await Engine.run {
                let session = try EditSession.open(bytes: bytes, ext: ext)
                session.useFileHistory()
                return (session, try Self.snapshot(session, index: requested))
            }
            guard !Task.isCancelled, !dirty, fileID == file.id, model.files.first(where: { $0.id == file.id })?.bytes == bytes else { return }
            self.session = session
            loadedBytes = bytes
            saves = EditorSaveQueue()
            if index == requested { display(root) } else { refresh() }
            if case let .spreadsheet(workbook)? = file.content, workbook.readOnly { readOnly = true }
            if !FileStore.savesInPlace(file) && file.url != nil { readOnly = true }
        } catch {
            unsupported = true
        }
    }

    nonisolated private static func snapshot(_ session: EditSession, index: Int) throws -> [String: Any] {
        let options = #"{"sheet":\#(index),"maxRows":\#(Engine.maxRows),"maxCols":\#(Engine.maxCols)}"#
        let json = try session.snapshot(optionsJson: options)
        guard let root = try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else {
            throw CocoaError(.fileReadCorruptFile)
        }
        return root
    }

    /// An edit needs its new grid before the next selection or keyboard command.
    func refresh() {
        guard let session else { return }
        do { display(try Self.snapshot(session, index: index)) }
        catch { model?.notify(error.engineMessage, error: true) }
    }

    private func display(_ root: [String: Any]) {
        sheets = ((root["sheets"] as? [[String: Any]]) ?? []).map { $0["name"] as? String ?? "" }
        readOnly = !(root["editable"] as? Bool ?? false)
        reason = root["reason"] as? String
        index = min(index, max(0, sheets.count - 1))
        var data = SheetData()
        let s = (root["sheet"] as? [String: Any]) ?? [:]
        for entry in (s["cells"] as? [[Any]]) ?? [] where entry.count == 3 {
            guard let r = entry[0] as? Int, let c = entry[1] as? Int else { continue }
            data.cells[CellKey(row: r, column: c)] = entry[2] as? String ?? ""
            data.usedRows = max(data.usedRows, r + 1)
            data.usedColumns = max(data.usedColumns, c + 1)
        }
        for entry in (s["inputs"] as? [[Any]]) ?? [] where entry.count == 3 {
            guard let r = entry[0] as? Int, let c = entry[1] as? Int else { continue }
            data.inputs[CellKey(row: r, column: c)] = entry[2] as? String ?? ""
        }
        for key in ["styles", "rendered"] {
            for entry in (s[key] as? [[Any]]) ?? [] where entry.count == 3 {
                guard let r = entry[0] as? Int, let c = entry[1] as? Int, let style = entry[2] as? [String: Any] else { continue }
                data.looks[CellKey(row: r, column: c)] = SheetLooks.look(style)
                if let format = style["format"] as? String { data.formats[CellKey(row: r, column: c)] = format }
            }
        }
        data.usedRows = max(s["rows"] as? Int ?? 0, data.usedRows)
        data.usedColumns = max(s["cols"] as? Int ?? 0, data.usedColumns)
        if let frozen = s["frozen"] as? [Int], frozen.count == 2 { data.frozenRows = frozen[0]; data.frozenColumns = frozen[1] }
        for entry in (s["widths"] as? [[Any]]) ?? [] where entry.count == 2 {
            if let c = entry[0] as? Int, let w = (entry[1] as? NSNumber)?.doubleValue { data.widths[c] = CGFloat(w) * 0.9 }
        }
        data.filter = (s["filter"] as? [String: Any])?["contains"] as? String
        data.filterColumn = ((s["filter"] as? [String: Any])?["column"] as? String).flatMap(Sheets.columnIndex)
        data.charts = ((s["charts"] as? [[String: Any]]) ?? []).compactMap(SheetChart.init)
        data.truncated = s["truncated"] as? Bool ?? false
        sheet = data
        revision += 1
        if !editingInput {
            readInput()
        }
        updateSummary()
    }

    // MARK: Selection and input

    var activeAddressText: String {
        (originSelection ?? selection).text
    }

    var effectiveCaretUTF16: Int {
        let len = (input as NSString).length
        if !editingInput { return len }
        return min(max(0, selectionUTF16.location + selectionUTF16.length), len)
    }

    var canInsertReference: Bool {
        guard editingInput, !readOnly else { return false }
        return Formula.canInsertReference(in: input, caretUTF16: effectiveCaretUTF16, pointed: pointedRange)
    }

    private func ensureOrigin() {
        if originSheet == nil { originSheet = index }
        if originSelection == nil { originSelection = selection }
    }

    private func resetPointState() {
        pointedRange = nil
        originSheet = nil
        originSelection = nil
        pointKeyboard = false
        arrowAnchor = nil
        arrowCursor = nil
        requestedCaretUTF16 = nil
    }

    private var crossSheetName: String? {
        guard let orig = originSheet, orig != index, sheets.indices.contains(index) else { return nil }
        return sheets[index]
    }

    func activeGridReferences(rows: Int, columns: Int) -> [(cells: CellRange, color: UIColor)] {
        guard editingInput, input.hasPrefix("=") else { return [] }
        let curName = sheets.indices.contains(index) ? sheets[index] : nil
        let sameOrigin = (originSheet ?? index) == index
        return Formula.references(input, maxRows: rows, maxCols: columns).compactMap { ref in
            let onThisSheet: Bool
            if let s = ref.sheet {
                onThisSheet = curName.map { $0.caseInsensitiveCompare(s) == .orderedSame } ?? false
            } else {
                onThisSheet = sameOrigin
            }
            return onThisSheet ? (ref.cells, ref.color) : nil
        }
    }

    func beginEditingInput() {
        guard !readOnly else { return }
        ensureOrigin()
        editingInput = true
        let len = (input as NSString).length
        if selectionUTF16.location + selectionUTF16.length > len {
            selectionUTF16 = NSRange(location: len, length: 0)
        }
        pointKeyboard = Formula.canInsertReference(in: input, caretUTF16: effectiveCaretUTF16, pointed: pointedRange)
        revision += 1
    }

    func beginFormula() {
        guard !readOnly else { return }
        ensureOrigin()
        if !input.hasPrefix("=") {
            input = "=" + input
        }
        editingInput = true
        let len = (input as NSString).length
        selectionUTF16 = NSRange(location: len, length: 0)
        requestedCaretUTF16 = len
        pointedRange = nil
        pointKeyboard = true
        revision += 1
    }

    func beginTyping(_ characters: String) {
        guard !readOnly, !characters.isEmpty else { return }
        ensureOrigin()
        input = characters
        editingInput = true
        let len = (input as NSString).length
        selectionUTF16 = NSRange(location: len, length: 0)
        requestedCaretUTF16 = len
        pointedRange = nil
        arrowAnchor = nil
        arrowCursor = nil
        pointKeyboard = Formula.canInsertReference(in: input, caretUTF16: len, pointed: nil)
        revision += 1
    }

    func userEditedInput(_ text: String, selection: NSRange) {
        ensureOrigin()
        input = text
        selectionUTF16 = selection
        pointedRange = nil
        arrowAnchor = nil
        arrowCursor = nil
        pointKeyboard = Formula.canInsertReference(in: text, caretUTF16: selection.location + selection.length, pointed: nil)
        revision += 1
    }

    func userMovedCaret(_ selection: NSRange, byTap: Bool) {
        selectionUTF16 = selection
        if byTap {
            pointKeyboard = false
            if let p = pointedRange, selection.location + selection.length != p.location + p.length {
                pointedRange = nil
            }
        }
    }

    func insertFunction(_ name: String) {
        guard !readOnly else { return }
        ensureOrigin()
        let prefix = Formula.prefix(input) ?? ""
        input = String(input.dropLast(prefix.count)) + name + "("
        editingInput = true
        let len = (input as NSString).length
        selectionUTF16 = NSRange(location: len, length: 0)
        requestedCaretUTF16 = len
        pointedRange = nil
        arrowAnchor = nil
        arrowCursor = nil
        pointKeyboard = true
        revision += 1
    }

    @discardableResult
    func pointReference(_ target: Formula.PointTarget, replace: Bool) -> Bool {
        guard editingInput, !readOnly else { return false }
        if !replace && !canInsertReference { return false }
        ensureOrigin()
        let sel = selectionUTF16.length > 0 ? selectionUTF16 : NSRange(location: effectiveCaretUTF16, length: 0)
        let res = Formula.insertReference(
            in: input,
            selectionUTF16: sel,
            pointed: pointedRange,
            sheet: crossSheetName,
            target: target,
            replace: replace
        )
        input = res.text
        pointedRange = res.pointed
        selectionUTF16 = NSRange(location: res.caretUTF16, length: 0)
        requestedCaretUTF16 = res.caretUTF16
        pointKeyboard = true
        revision += 1
        return true
    }

    func pointAllRows() {
        _ = pointReference(.rows(0, 1_048_575), replace: false)
    }

    @discardableResult
    func handlePointArrow(dr: Int, dc: Int, shift: Bool, maxRows: Int, maxCols: Int) -> Bool {
        guard editingInput, !readOnly, pointKeyboard, canInsertReference else { return false }
        let sameSheet = (originSheet ?? index) == index
        let base = (sameSheet ? originSelection?.anchor : nil) ?? selection.focus
        let cur = arrowCursor ?? base
        let nr = min(max(0, cur.row + dr), max(0, maxRows - 1))
        let nc = min(max(0, cur.column + dc), max(0, maxCols - 1))
        let next = CellKey(row: nr, column: nc)
        let anc = shift ? (arrowAnchor ?? cur) : next
        arrowAnchor = anc
        arrowCursor = next
        return pointReference(.cells(CellRange(anchor: anc, focus: next)), replace: true)
    }

    func cancelInput() {
        let origSheet = originSheet
        let origSel = originSelection
        editingInput = false
        resetPointState()
        if let origSheet, origSheet != index, sheets.indices.contains(origSheet) {
            index = origSheet
            if let origSel { selection = origSel }
            refresh()
        } else {
            if let origSel { selection = origSel }
            readInput()
            updateSummary()
            revision += 1
        }
    }

    func select(_ range: CellRange, line: SheetLine? = nil, replacePointed: Bool = false) {
        if editingInput && (canInsertReference || (replacePointed && pointedRange != nil)) {
            let target: Formula.PointTarget = switch line {
            case .rows?: .rows(range.top, range.bottom)
            case .columns?: .columns(range.left, range.right)
            case nil: .cells(range)
            }
            if case .cells = target {
                arrowAnchor = range.anchor
                arrowCursor = range.focus
            }
            if pointReference(target, replace: replacePointed) {
                return
            }
        }
        if editingInput && !commitInput(move: false) { return }
        self.line = line
        selection = range
        readInput()
        updateSummary()
        revision += 1
    }

    func readInput() {
        let key = selection.anchor
        input = sheet.inputs[key] ?? sheet.cells[key] ?? ""
        let len = (input as NSString).length
        selectionUTF16 = NSRange(location: len, length: 0)
    }

    /// Writes the input into the selected cell (a formula when it starts with "="), then moves down when asked.
    @discardableResult
    func commitInput(move: Bool, deltaColumn: Int = 0, deltaRow: Int? = nil) -> Bool {
        let targetSheet = originSheet ?? index
        let targetSelection = originSelection ?? selection
        let switchedSheet = targetSheet != index
        let draft = input
        resetPointState()
        if switchedSheet, sheets.indices.contains(targetSheet) {
            index = targetSheet
            selection = targetSelection
            editingInput = false
            refresh()
        } else {
            selection = targetSelection
        }
        let key = selection.anchor
        let old = sheet.inputs[key] ?? sheet.cells[key] ?? ""
        if draft != old, !readOnly {
            input = draft
            guard run(["command": "set_cells", "sheet": index, "range": CellRange.address(key.row, key.column), "values": [[draft]]]) != nil else {
                editingInput = true
                input = draft
                return false
            }
        } else {
            input = draft
        }
        if move || deltaColumn != 0 || deltaRow != nil {
            let dr = deltaRow ?? (move ? 1 : 0)
            let nextRow = min(max(0, key.row + dr), Engine.maxRows - 1)
            let nextCol = min(max(0, key.column + deltaColumn), Engine.maxCols - 1)
            selection = .cell(nextRow, nextCol)
            editingInput = move && deltaColumn == 0 && deltaRow == nil
            readInput()
            updateSummary()
            revision += 1
        } else {
            editingInput = false
            readInput()
            revision += 1
        }
        return true
    }

    private func updateSummary() {
        guard !selection.isSingle, let session else { summary = nil; return }
        func value(_ function: String) -> Double? {
            let command = #"{"command":"aggregate_cells","sheet":\#(index),"range":"\#(selection.text)","function":"\#(function)"}"#
            guard let json = try? session.apply(commandJson: command),
                  let dict = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { return nil }
            return (dict["value"] as? NSNumber)?.doubleValue
        }
        guard let count = value("COUNT"), count > 0, let sum = value("SUM"), let average = value("AVERAGE") else { summary = nil; return }
        summary = (sum, average)
    }

    // MARK: Commands

    /// Runs a command (or an array, as one step) on the session and redraws.
    @discardableResult
    func run(_ command: Any) -> Any? {
        guard !readOnly, let session, let data = try? JSONSerialization.data(withJSONObject: command) else { return nil }
        do {
            let json = try session.apply(commandJson: String(decoding: data, as: UTF8.self))
            scheduleSave()
            refresh()
            return try? JSONSerialization.jsonObject(with: Data(json.utf8), options: .fragmentsAllowed)
        } catch {
            model?.notify(error.engineMessage, error: true)
            return nil
        }
    }

    var range: String { selection.text }

    func textStyle(_ key: String, _ value: Any) { run(["command": "set_text_style", "sheet": index, "range": range, key: value]) }
    func cellFormat(_ key: String, _ value: Any) { run(["command": "set_cell_format", "sheet": index, "range": range, key: value]) }
    func borders(_ mode: String) { run(["command": "set_borders", "sheet": index, "range": range, "borders": mode]) }
    func numberFormat(_ code: String) { run(["command": "set_number_format", "sheet": index, "range": range, "format": code]) }
    func decimals(_ delta: Int) { run(["command": "adjust_decimals", "sheet": index, "range": range, "delta": delta]) }

    func clear() { run(["command": "clear", "sheet": index, "range": range]) }

    func insertRows(above: Bool) {
        run(["command": "insert_rows", "sheet": index, "row": (above ? selection.top : selection.bottom + 1) + 1, "count": selection.bottom - selection.top + 1])
    }

    func insertColumns(left: Bool) {
        run(["command": "insert_columns", "sheet": index, "column": Sheets.columnName(left ? selection.left : selection.right + 1),
             "count": selection.right - selection.left + 1])
    }

    func deleteRows() { run(["command": "delete_rows", "sheet": index, "row": selection.top + 1, "count": selection.bottom - selection.top + 1]) }
    func deleteColumns() {
        run(["command": "delete_columns", "sheet": index, "column": Sheets.columnName(selection.left), "count": selection.right - selection.left + 1])
    }

    /// The table around the selection: the selection itself when it is more than one cell, else the used area.
    private var table: (range: String, header: Bool) {
        if !selection.isSingle { return (selection.text, false) }
        let rows = max(sheet.usedRows, 1), columns = max(sheet.usedColumns, 1)
        let first = (0..<columns).compactMap { sheet.cells[CellKey(row: 0, column: $0)] }
        let header = !first.isEmpty && first.allSatisfy { !Sheets.looksNumeric($0) } && rows > 1
        return (CellRange.address(0, 0) + ":" + CellRange.address(rows - 1, columns - 1), header)
    }

    func sort(descending: Bool) {
        let table = table
        run(["command": "sort_range", "sheet": index, "range": table.range, "by_column": Sheets.columnName(selection.focus.column),
             "descending": descending, "has_header": table.header])
    }

    func filter(_ text: String) {
        let table = table
        run(["command": "set_filter", "sheet": index, "range": table.range, "column": Sheets.columnName(selection.focus.column), "contains": text])
    }

    func clearFilter() { run(["command": "clear_filter", "sheet": index]) }

    func freeze(rows: Int, columns: Int) { run(["command": "set_freeze", "sheet": index, "rows": rows, "columns": columns]) }

    /// Σ: the sum of the numbers above (or of the selected column block, written under it).
    func autoSum() {
        if !selection.isSingle {
            let target = selection.bottom + 1
            let destination = CellKey(row: target, column: selection.left)
            guard target < Engine.maxRows, (sheet.inputs[destination] ?? sheet.cells[destination] ?? "").isEmpty else { return }
            run(["command": "set_cells", "sheet": index, "require_empty": true, "range": CellRange.address(target, selection.left),
                 "values": [["=SUM(\(CellRange.address(selection.top, selection.left)):\(CellRange.address(selection.bottom, selection.left)))"]]])
            return
        }
        let key = selection.anchor
        guard (sheet.inputs[key] ?? sheet.cells[key] ?? "").isEmpty else { return }
        var top = key.row
        while top > 0, let text = sheet.cells[CellKey(row: top - 1, column: key.column)], Sheets.looksNumeric(text) { top -= 1 }
        guard top < key.row else {
            ensureOrigin()
            input = "=SUM()"
            editingInput = true
            selectionUTF16 = NSRange(location: 5, length: 0)
            requestedCaretUTF16 = 5
            pointedRange = nil
            pointKeyboard = true
            revision += 1
            return
        }
        run(["command": "set_cells", "sheet": index, "require_empty": true, "range": CellRange.address(key.row, key.column),
             "values": [["=SUM(\(CellRange.address(top, key.column)):\(CellRange.address(key.row - 1, key.column)))"]]])
    }

    // MARK: Sheets

    func show(_ sheet: Int) {
        guard sheets.indices.contains(sheet) else { return }
        if canInsertReference {
            ensureOrigin()
            arrowAnchor = nil
            arrowCursor = nil
            index = sheet
            selection = (originSheet == sheet ? originSelection : nil) ?? .cell(0, 0)
            refresh()
            requestedCaretUTF16 = effectiveCaretUTF16
            return
        }
        if editingInput && !commitInput(move: false) { return }
        index = sheet
        selection = .cell(0, 0)
        refresh()
    }

    func addSheet() {
        var n = sheets.count + 1
        while sheets.contains(tr("sheet_new_name", n)) { n += 1 }
        if let result = run(["command": "add_sheet", "name": tr("sheet_new_name", n)]) as? [String: Any], let new = result["sheet"] as? Int {
            show(new)
        }
    }

    func renameSheet(_ sheet: Int, to name: String) {
        let name = name.trimmingCharacters(in: .whitespaces)
        guard !name.isEmpty else { return }
        run(["command": "rename_sheet", "sheet": sheet, "name": name])
    }

    func deleteSheet(_ sheet: Int) {
        guard sheets.count > 1 else { return }
        run(["command": "delete_sheet", "sheet": sheet])
        show(min(index, sheets.count - 1))
    }

    // MARK: Saving

    private func scheduleSave() {
        saves.changed(after: .milliseconds(400)) { [weak self] in _ = await self?.saveSession() }
    }

    @discardableResult
    func flush() async -> Bool {
        if editingInput && !commitInput(move: false) { return false }
        return await saveSession()
    }

    private func saveSession() async -> Bool {
        guard dirty else { return true }
        guard let session, let model else { return false }
        let id = fileID, ext = ext, queue = saves
        return await queue.flush({ [self] in
            guard saves === queue, fileID == id,
                  let file = model.files.first(where: { $0.id == id }),
                  file.bytes == loadedBytes else { throw CancellationError() }
            let bytes = try await Engine.run { try session.save(ext: ext, dropPackageParts: false) }
            guard saves === queue, fileID == id else { throw CancellationError() }
            if bytes != file.bytes {
                try await model.replace(file, with: bytes)
                guard saves === queue, fileID == id else { throw CancellationError() }
                loadedBytes = bytes
            }
        }, model: model)
    }

    var canUndo: Bool { dirty || (model?.canUndo(fileID) ?? false) }
    var canRedo: Bool { !dirty && (model?.canRedo(fileID) ?? false) }

    func history(undo: Bool) {
        Task {
            guard await flush() else { return }
            guard let model, let file = model.files.first(where: { $0.id == fileID }) else { return }
            model.history(file, undo: undo)
        }
    }
}
