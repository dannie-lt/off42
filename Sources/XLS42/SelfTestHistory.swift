#if DEBUG
import AppKit

extension SelfTest {
    /// Use the document's actual edit and undo paths without creating an editor.
    static func history() -> Bool {
        let doc = SheetDocument(), undo = UndoManager()
        doc.undoManager = undo
        undo.groupsByEvent = false
        let a = CellRef("A1")!, b = CellRef("B1")!, c = CellRef("C1")!
        func check(_ ok: Bool, _ name: String) -> Bool {
            if !ok { print("FAIL", name) }
            return ok
        }
        func fill() -> Sheet {
            var sheet = Sheet(name: "Data")
            for i in 0..<8000 {
                sheet[CellRef(row: i / 8, col: i % 8)] = Cell(input: String(i), value: .number(Double(i)))
            }
            return sheet
        }
        doc.workbook.sheets = [fill()]
        let start = ProcessInfo.processInfo.systemUptime
        func matches(_ n: Int) -> Bool {
            doc.workbook.sheets[0][a] == Cell(input: String(n), value: .number(Double(n)))
        }
        for i in 1...12 {
            doc.applyInput(String(i), at: a, sheet: 0)
            guard check(matches(i), "edit \(i)") else { return false }
        }
        for i in (0..<12).reversed() {
            undo.undo()
            guard check(matches(i), "undo \(i)") else { return false }
        }
        for i in 1...12 {
            undo.redo()
            guard check(matches(i), "redo \(i)") else { return false }
        }
        print("8000 cells, 12 edits + undo/redo (ms)", Int(1000 * (ProcessInfo.processInfo.systemUptime - start)))
        var expected = fill()
        expected[a] = Cell(input: "12", value: .number(12))
        guard check(doc.workbook.sheets[0].cells == expected.cells, "whole sheet") else { return false }
        guard check(doc.workbook.sheets[0].usedRange == CellRange("A1:H1000"), "used bounds") else { return false }
        undo.removeAllActions()
        doc.workbook.sheets = [Sheet(name: "Data")]
        doc.workbook.sheets[0][a] = expected[a]
        let original = doc.workbook.sheets[0].cells
        doc.applyInput("13", at: a, sheet: 0)
        // A nested change by another command must invalidate the constants-only shortcut.
        doc.change("formula") { $0.sheets[0][b] = Cell(input: "=A1+1") }
        doc.applyInput("14", at: a, sheet: 0)
        guard check(doc.workbook.sheets[0][b].value == .number(15), "formula after external edit") else { return false }
        undo.undo()
        undo.undo()
        undo.undo()
        guard check(doc.workbook.sheets[0].cells == original, "undo across snapshot and input") else { return false }
        undo.removeAllActions()
        doc.workbook.sheets = [Sheet(name: "Data"), Sheet(name: "Summary")]
        doc.applyInput("2", at: a, sheet: 0)
        doc.applyInput("=Data!A1*2", at: b, sheet: 1)
        doc.applyInput("=RAND()", at: c, sheet: 1)
        func state() -> [[CellRef: Cell]] { doc.workbook.sheets.map(\.cells) }
        let before = state()
        doc.applyInput("50%", at: a, sheet: 0)
        let after = state()
        guard check(after[0][a]?.style.numberFormat == "0%" && before[1][b]?.value == .number(4)
                    && after[1][b]?.value == .number(1), "percentage and dependent") else { return false }
        doc.workbook.activeSheet = 1
        undo.undo()
        guard check(state() == before, "undo including volatile values") else { return false }
        undo.redo()
        guard check(state() == after, "redo including volatile values") else { return false }
        for bytes in [XLSX.write(doc.workbook), ODS.write(doc.workbook)] {
            let back = try? SpreadsheetFile.readCalculated(bytes)
            guard check(back?.sheets.count == 2 && back?.sheets[0][a].value == .number(0.5)
                        && back?.sheets[1][b].value == .number(1), "reopen") else { return false }
        }
        doc.applyInput("15.03.2024", at: c, sheet: 0)
        guard check(doc.workbook.sheets[0][c].style.numberFormat == "dd.mm.yyyy", "date format") else { return false }
        undo.undo()
        guard check(state() == after, "date undo restores missing key") else { return false }
        doc.applyInput("", at: b, sheet: 1)
        guard check(doc.workbook.sheets[1].cells[b] == nil, "delete") else { return false }
        undo.undo()
        guard check(state() == after, "restore formula") else { return false }
        doc.applyInput("=SEQUENCE(2)", at: b, sheet: 0)
        let array = state(), spills = doc.workbook.sheets[0].spills
        guard check(spills[b] == CellRange("B1:B2"), "create spill") else { return false }
        undo.undo()
        guard check(state() == after && doc.workbook.sheets[0].spills.isEmpty, "undo spill") else { return false }
        undo.redo()
        guard check(state() == array && doc.workbook.sheets[0].spills == spills, "redo spill") else { return false }
        undo.undo()
        let below = CellRef("B2")!
        doc.applyInput("1", at: below, sheet: 0)
        doc.applyInput("=SEQUENCE(2)", at: b, sheet: 0)
        let blocked = state()
        guard check(blocked[0][b]?.value == .error("#SPILL!"), "blocked spill") else { return false }
        doc.applyInput("", at: below, sheet: 0)
        let unblocked = state()
        guard check(unblocked[0][below]?.value == .number(2), "unblocked spill") else { return false }
        undo.undo()
        guard check(state() == blocked && doc.workbook.sheets[0].spills.isEmpty, "undo unblock") else { return false }
        undo.redo()
        return check(state() == unblocked && doc.workbook.sheets[0].spills == spills, "redo unblock")
    }
}
#endif
