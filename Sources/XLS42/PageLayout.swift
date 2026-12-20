import AppKit
import Shared

/// Page Layout view (approved 2026-12-08): the status bar's Normal | Page Layout switch shows where the printed
/// pages end — the same layout File › Print and Save As PDF use (print area, orientation, fit width, repeated rows
/// from the inspector's Sheet tab). Cells outside the printed range are dimmed, each page is numbered, and a row
/// break can be dragged to another row (it becomes a manual page break, saved with the sheet).
struct PageLayoutMarks {
    var rows: [Int]          // first row of each page block
    var cols: [Int]          // first column of each page block
    var range: CellRange     // printed range
    var manual: Set<Int>     // manual row breaks
}

extension SheetWindowController {
    var pageLayoutShown: Bool { grid.pageLayout != nil }

    @objc func togglePageLayoutAction(_ sender: Any?) { setPageLayout(!pageLayoutShown) }

    func setPageLayout(_ on: Bool) {
        if on { refreshPageLayout(force: true) } else { grid.pageLayout = nil }
        statusViewSwitch.selectedSegment = on ? 1 : 0
        pageLayoutDidChange(on)
        grid.needsDisplay = true
        freezeOverlay.panesNeedDisplay()
    }

    /// Recomputes the page breaks (after edits, sheet switches and print option changes).
    func refreshPageLayout(force: Bool = false) {
        guard force || pageLayoutShown, let doc else { return }
        let options = SheetExport.Options.saved
        options.scope = .sheet
        let view = SheetPrintView(workbook: doc.workbook, activeSheet: sheetIndex, selection: nil, options: options)
        view.prepare(SheetExport.printInfo(from: doc.printInfo))
        if let p = view.pageStarts[sheetIndex] {
            grid.pageLayout = PageLayoutMarks(rows: p.rows, cols: p.cols, range: p.range, manual: sheet.rowBreaks)
        } else {
            let a1 = CellRange(CellRef(row: 0, col: 0), CellRef(row: 0, col: 0))
            grid.pageLayout = PageLayoutMarks(rows: [0], cols: [0], range: a1, manual: [])
        }
        grid.needsDisplay = true
        freezeOverlay.panesNeedDisplay()
    }

    /// A page break dragged from one row to another (or off the printed range to remove a manual one).
    func movePageBreak(from old: Int, to new: Int) {
        guard let doc, old != new else { return }
        let i = sheetIndex
        let range = grid.pageLayout?.range
        doc.change(L("Move Page Break"), recalc: false) { wb in
            wb.sheets[i].rowBreaks.remove(old)
            if let range, new > range.start.row, new <= range.end.row { wb.sheets[i].rowBreaks.insert(new) }
        }
        refreshPageLayout()
    }

    /// Normal | Page Layout, left of the zoom control.
    func makeViewSwitch() -> NSSegmentedControl {
        let control = NSSegmentedControl()
        control.segmentCount = 2
        let symbols = ["tablecells", "doc.plaintext"]
        let tips = [L("Normal"), L("Page Layout")]
        for i in 0..<2 {
            control.setImage(Theme42.symbol(symbols[i], size: 11), forSegment: i)
            control.setToolTip(tips[i], forSegment: i)
            control.setWidth(26, forSegment: i)
        }
        control.setAccessibilityLabel(L("View"))
        control.identifier = NSUserInterfaceItemIdentifier("XLS42.viewSwitch")
        control.trackingMode = .selectOne
        control.selectedSegment = 0
        control.controlSize = .mini
        control.segmentStyle = .texturedRounded
        control.target = self
        control.action = #selector(viewSwitchChanged(_:))
        return control
    }

    @objc private func viewSwitchChanged(_ sender: NSSegmentedControl) { setPageLayout(sender.selectedSegment == 1) }
}
