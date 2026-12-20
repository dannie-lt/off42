import AppKit
import Shared

/// `XLS42 --uitest`: drives a real window through the controller and checks the results.
enum UITest {

    /// Format > Cells now opens the Cell inspector. Exercise its control rather
    /// than waiting for a separate sheet, and retain a close-up for the audit.
    static func auditFormatInspector(_ editor: SheetWindowController, snapshot: URL) throws {
        func require(_ condition: Bool, _ message: String) throws {
            if !condition { throw NSError(domain: "XLS42.format", code: 1, userInfo: [NSLocalizedDescriptionKey: message]) }
        }
        guard let doc = editor.doc, let undo = doc.undoManager, let window = editor.window else {
            throw CocoaError(.fileReadUnknown)
        }
        let inspector = editor.inspector
        let first = CellRef("C1")!, last = CellRef("C2")!
        undo.groupsByEvent = false
        defer {
            undo.removeAllActions()
            doc.updateChangeCount(.changeCleared)
        }
        try require(editor.setInput("12", at: first) && editor.setInput("34", at: last), "numeric fixture")
        editor.grid.select(first)
        editor.grid.select(last, extend: true)
        editor.setInspector(shown: false, remember: false)
        inspector.show(.text)
        try require(NSApp.sendAction(#selector(SheetWindowController.formatCellsAction(_:)), to: editor, from: nil),
                    "Format Cells action")
        window.contentView?.layoutSubtreeIfNeeded()
        let code = inspector.code
        try require(inspector.page == .cell && inspector.window === window && !inspector.isHiddenOrHasHiddenAncestor
                    && !inspector.visibleRect.isEmpty && !code.isHiddenOrHasHiddenAncestor && code.isEnabled,
                    "visible Cell inspector and format code control")
        let before = editor.sheet.cells
        var expected = before
        let format = "0.000"
        for ref in [first, last] { expected[ref]?.style.numberFormat = format }
        code.stringValue = format
        try require(code.sendAction(code.action, to: code.target) && editor.sheet.cells == expected && undo.canUndo,
                    "format applies only to the selected cells")
        undo.undo()
        try require(editor.sheet.cells == before && undo.canRedo, "Undo restores the complete cell set")
        undo.redo()
        try require(editor.sheet.cells == expected && code.stringValue == format, "Redo restores the format and inspector")
        let saved = snapshot.deletingLastPathComponent().appendingPathComponent("xls-format.xlsx")
        try doc.data(ofType: "org.openxmlformats.spreadsheetml.sheet").write(to: saved, options: .atomic)
        let book = try XLSX.read(Data(contentsOf: saved))
        let sheet = book.sheets[editor.sheetIndex]
        try require(sheet[first].value == .number(12) && sheet[last].value == .number(34)
                    && sheet[first].style.numberFormat == format && sheet[last].style.numberFormat == format,
                    "saved and reopened values and formats")
        window.contentView?.layoutSubtreeIfNeeded()
        window.displayIfNeeded()
        guard let rep = inspector.bitmapImageRepForCachingDisplay(in: inspector.bounds) else {
            throw CocoaError(.fileWriteUnknown)
        }
        inspector.cacheDisplay(in: inspector.bounds, to: rep)
        guard let png = rep.representation(using: .png, properties: [:]) else { throw CocoaError(.fileWriteUnknown) }
        try png.write(to: snapshot.deletingLastPathComponent().appendingPathComponent("xls-format-inspector.png"))
        print("XLS format inspector: PASS")
        fflush(stdout)
    }

    static func run() {
        setbuf(stdout, nil)
        let doc = SheetDocument()
        NSDocumentController.shared.addDocument(doc)
        doc.makeWindowControllers()
        doc.showWindows()
        guard let w = doc.editor else { print("FAIL no window"); exit(1) }
        doc.undoManager?.groupsByEvent = false   // one undo step per change, as with separate user actions
        // The tests copy and paste: keep the user's clipboard and put it back afterwards.
        let pasteboard = SheetWindowController.pasteboard
        let savedClipboard: [[(NSPasteboard.PasteboardType, Data)]] = (pasteboard.pasteboardItems ?? []).map { item in
            item.types.compactMap { t in item.data(forType: t).map { (t, $0) } }
        }
        func restoreClipboard() {
            pasteboard.clearContents()
            let items = savedClipboard.map { pairs -> NSPasteboardItem in
                let item = NSPasteboardItem()
                for (t, d) in pairs { item.setData(d, forType: t) }
                return item
            }
            if !items.isEmpty { pasteboard.writeObjects(items) }
        }
        var failed = 0
        func check(_ name: String, _ ok: Bool, _ detail: @autoclosure () -> String = "") {
            print(ok ? "ok  " : "FAIL", name, ok ? "" : detail())
            if !ok { failed += 1 }
        }
        func cell(_ a1: String) -> Cell { w.sheet[CellRef(a1)!] }
        func select(_ a1: String, to b1: String? = nil) {
            w.grid.select(CellRef(a1)!)
            if let b1 { w.grid.select(CellRef(b1)!, extend: true) }
        }

        w.setInput("10", at: CellRef("A1")!)
        w.setInput("20", at: CellRef("A2")!)
        w.setInput("=сумм(A1:A2)", at: CellRef("A3")!)
        check("formula with Russian name", cell("A3").value == .number(30) && cell("A3").input == "=SUM(A1:A2)", "\(cell("A3"))")
        w.setInput("15%", at: CellRef("C1")!)
        check("percent input", cell("C1").value == .number(0.15) && cell("C1").style.numberFormat == "0%")
        w.setInput("31.12.2024", at: CellRef("C2")!)
        check("date input", cell("C2").style.numberFormat == "dd.mm.yyyy" && NumberFormat.format(cell("C2").value, "dd.mm.yyyy").text == "31.12.2024")

        select("A3"); w.copy(nil); select("B3"); w.paste(nil)
        check("paste shifts formula", cell("B3").input == "=SUM(B1:B2)", cell("B3").input)

        select("A1"); w.insertRowsAction(nil)
        check("insert row adjusts refs", cell("A4").input == "=SUM(A2:A3)" && cell("A4").value == .number(30), cell("A4").input)
        doc.undoManager?.undo()
        check("undo insert", cell("A3").input == "=SUM(A1:A2)", cell("A3").input)

        select("A1"); w.toggleBold(nil)
        check("bold", cell("A1").style.bold)
        doc.undoManager?.undo()
        check("undo bold", !cell("A1").style.bold)

        w.freezeTopRowAction(nil)
        check("freeze top row", w.sheet.frozenRows == 1 && w.sheet.frozenCols == 0)
        select("B2"); w.freezeAction(nil)   // toggles off
        check("unfreeze", w.sheet.frozenRows == 0)
        w.freezeAction(nil)
        check("freeze at B2", w.sheet.frozenRows == 1 && w.sheet.frozenCols == 1)
        w.freezeAction(nil); select("A1"); w.freezeAction(nil)
        check("freeze at A1 keeps the header row", w.sheet.frozenRows == 1 && w.sheet.frozenCols == 0)
        w.freezeAction(nil)
        check("unfreeze from A1", w.sheet.frozenRows == 0 && w.sheet.frozenCols == 0)
        // Name box: a typed range selects its cells.
        w.goTo("C3:D4")
        check("name box range", w.grid.selection == CellRange(CellRef("C3")!, CellRef("D4")!))

        // Insert › Table: header, filter, band rule and totals (SUBTOTAL) from the block around the cursor.
        w.setInput("Region", at: CellRef("H1")!); w.setInput("Q1", at: CellRef("I1")!)
        w.setInput("North", at: CellRef("H2")!); w.setInput("10", at: CellRef("I2")!)
        w.setInput("South", at: CellRef("H3")!); w.setInput("32", at: CellRef("I3")!)
        select("H2"); w.insertTableAction(nil)
        check("table filter", w.sheet.autoFilter == CellRange(CellRef("H1")!, CellRef("I3")!), "\(String(describing: w.sheet.autoFilter))")
        check("table header bold", cell("H1").style.bold && cell("I1").style.fill != nil)
        check("table totals", cell("H4").input == L("Total") && cell("I4").input == "=SUBTOTAL(109,I2:I3)" && cell("I4").value == .number(42),
              "\(cell("I4").input) \(cell("I4").value)")
        check("table bands", w.sheet.conditionalFormats.contains { $0.range == CellRange(CellRef("H2")!, CellRef("I3")!) })
        doc.undoManager?.undo()
        check("undo table", w.sheet.autoFilter == nil && cell("I4").input.isEmpty && !cell("H1").style.bold)

        w.setInput("3", at: CellRef("D1")!); w.setInput("1", at: CellRef("D2")!); w.setInput("2", at: CellRef("D3")!)
        select("D1", to: "D3"); w.sortAscending(nil)
        check("sort", [cell("D1").value, cell("D2").value, cell("D3").value] == [.number(1), .number(2), .number(3)])

        w.setInput("=D1*2", at: CellRef("E1")!)
        select("E1", to: "E3"); w.fillDown(nil)
        check("fill down", cell("E3").input == "=D3*2" && cell("E3").value == .number(6), cell("E3").input)

        select("A5", to: "C5"); w.mergeAction(nil)
        check("merge", w.sheet.merges.contains(CellRange(CellRef("A5")!, CellRef("C5")!)))

        let sourceSheet = w.sheet.name.replacingOccurrences(of: "'", with: "''")
        w.addSheet(nil)
        w.setInput("='\(sourceSheet)'!A3*2", at: CellRef("A1")!)
        check("cross-sheet ref (new sheet)", cell("A1").value == .number(60), "\(cell("A1").value)")

        w.selectSheet(0)
        // Fill handle: series and text increments
        w.setInput("1", at: CellRef("G1")!); w.setInput("3", at: CellRef("G2")!)
        w.autoFill(from: CellRange(CellRef("G1")!, CellRef("G2")!), to: CellRange(CellRef("G1")!, CellRef("G5")!))
        check("fill series", cell("G5").value == .number(9), "\(cell("G5").value)")
        w.setInput("Item 1", at: CellRef("H1")!)
        w.autoFill(from: CellRange(CellRef("H1")!, CellRef("H1")!), to: CellRange(CellRef("H1")!, CellRef("H3")!))
        check("fill text increment", cell("H3").value == .string("Item 3"), "\(cell("H3").value)")

        // Hide rows
        select("A7", to: "A8"); w.hideRowsAction(nil)
        check("hide rows", w.sheet.isRowHidden(6) && w.sheet.isRowHidden(7))
        select("A6", to: "A9"); w.unhideRowsAction(nil)
        check("unhide rows", !w.sheet.isRowHidden(6))

        // Filter
        w.setInput("x", at: CellRef("J1")!); w.setInput("a", at: CellRef("J2")!); w.setInput("b", at: CellRef("J3")!); w.setInput("a", at: CellRef("J4")!)
        select("J1", to: "J4"); w.toggleFilterAction(nil)
        w.applyFilter(column: 9, allowed: ["a"])
        check("filter hides rows", w.sheet.filterHidden == [2], "\(w.sheet.filterHidden)")

        // Names, comments, rules, chart, print area
        let sheetName = w.sheet.name
        doc.change("names") { $0.names["Rate"] = "\(sheetName)!$A$1" }
        w.setInput("=Rate*3", at: CellRef("K1")!)
        check("defined name", cell("K1").value == .number(30), "\(cell("K1").value)")
        doc.change("comment") { $0.sheets[0].comments[CellRef("A1")!] = "note" }
        doc.change("rule") { $0.sheets[0].conditionalFormats.append(ConditionalFormat(range: CellRange("A1:A3")!, kind: .cellIs(op: "greaterThan", values: ["15"]), fill: .red)) }
        select("D1", to: "E3"); w.insertChartAction(nil)
        check("chart inserted", w.sheet.charts.count == 1 && w.sheet.charts[0].series.count >= 1)
        select("A1", to: "E5"); w.setPrintAreaAction(nil)
        check("print area", w.sheet.printArea == CellRange("A1:E5"))

        let pdf = SheetExport.pdf(doc.workbook, activeSheet: 0, selection: nil, options: .init(), base: NSPrintInfo.shared)
        check("PDF export", pdf.count > 1000 && String(decoding: pdf.prefix(5), as: UTF8.self) == "%PDF-")
        // The earlier unfreeze at A1 must also survive reopening.
        let unfrozen = try? XLSX.read(XLSX.write(doc.workbook))
        check("xlsx unfrozen round trip", unfrozen?.sheets.first?.frozenRows == 0 && unfrozen?.sheets.first?.frozenCols == 0)
        w.freezeTopRowAction(nil)
        check("freeze before saving", w.sheet.frozenRows == 1 && w.sheet.frozenCols == 0)
        let xlsx = XLSX.write(doc.workbook)
        let back = try? XLSX.read(xlsx)
        check("xlsx round trip", back?.sheets.count == 2 && back?.sheets[0].frozenRows == 1 && back?.sheets[0].frozenCols == 0
              && back?.sheets[0].merges == [CellRange("A5:C5")!])
        let s0 = back?.sheets[0]
        check("xlsx extras round trip", s0?.comments.count == 1 && s0?.conditionalFormats.count == 1 && s0?.charts.count == 1
              && s0?.autoFilter != nil && s0?.printArea == CellRange("A1:E5") && back?.names["Rate"] != nil,
              "comments \(s0?.comments.count ?? -1) cf \(s0?.conditionalFormats.count ?? -1) charts \(s0?.charts.count ?? -1) filter \(String(describing: s0?.autoFilter)) area \(String(describing: s0?.printArea))")

        failed += features(w, doc)
        failed += data(w, doc)
        failed += filesAndArrays(w, doc)
        failed += interactions(w, doc)
        failed += deepEditing(w, doc)
        failed += deepCommon(w, doc)
        failed += deepSheetReferences(w, doc)
        failed += technicalLabels(w, doc)
        restoreClipboard()
        Task { @MainActor in
            // After run() returns, so the docks (placed asynchronously) are over the grid.
            let insets = await floatingPanelInsets(w)
            let total = failed + insets + (await delimitedSave())
            print(total == 0 ? "ALL PASSED" : "\(total) FAILED")
            exit(total == 0 ? 0 : 1)
        }
    }
}

extension UITest {
    /// The floating dock and the sheet panel must never hide rows for good: the grid keeps a bottom inset of their
    /// height + margin (dock height + 24 pt), it follows the dock when it fades out and back, and moving the active
    /// cell down keeps it above them.
    @MainActor static func floatingPanelInsets(_ w: SheetWindowController) async -> Int {
        var failed = 0
        func check(_ name: String, _ ok: Bool, _ detail: @autoclosure () -> String = "") {
            print(ok ? "ok  " : "FAIL", name, ok ? "" : detail())
            if !ok { failed += 1 }
        }
        func settle() async { try? await Task.sleep(nanoseconds: 300_000_000) }
        let savedMode = w.mode
        w.setMode(.data)
        await settle()
        guard let dock = w.dataDock.dock, dock.superview != nil, !dock.isHidden else {
            check("data dock floats over the grid", w.dockShown == false,
                  "dock \(String(describing: w.dataDock.dock)), superview \(String(describing: w.dataDock.dock?.superview)), hidden \(w.dataDock.dock?.isHidden ?? true), shown \(w.dataDock.isShown)")
            w.setMode(savedMode)
            return failed
        }
        let inset = w.scrollView.contentInsets.bottom
        check("grid bottom inset clears the dock", dock.frame.height > 0 && inset >= dock.frame.height + 24 - 0.5,
              "inset \(inset), dock \(dock.frame.height)")
        check("grid bottom inset clears the sheet panel", inset >= w.tabsPanel.frame.height + 16 - 0.5,
              "inset \(inset), sheets \(w.tabsPanel.frame.height)")
        // A cell moved to under the dock scrolls up above it.
        let clip = w.scrollView.contentView
        let lastVisible = (0..<2000).first { w.grid.rect(CellRef(row: $0, col: 0)).maxY > clip.bounds.maxY } ?? 30
        let target = CellRef(row: max(0, lastVisible - 1), col: 0)
        w.grid.reveal(target)
        await settle()
        let r = w.grid.rect(target)
        check("revealed cell sits above the dock", r.maxY - clip.bounds.minY <= clip.bounds.height - inset + 2.5,
              "cell \(r), clip \(clip.bounds), inset \(inset)")
        dock.alphaValue = 0
        await settle()
        let faded = w.scrollView.contentInsets.bottom
        check("inset follows the dock fading out while typing", faded < inset - 0.5 && faded >= w.tabsPanel.frame.height + 16 - 0.5,
              "faded \(faded), shown \(inset)")
        dock.alphaValue = 1
        await settle()
        check("inset comes back with the dock", abs(w.scrollView.contentInsets.bottom - inset) < 0.5, "\(w.scrollView.contentInsets.bottom)")
        w.setMode(.print)
        await settle()
        if let printDock = w.printDock.dock {
            check("Print mode keeps the inset above its dock", w.scrollView.contentInsets.bottom >= printDock.frame.height + 24 - 0.5,
                  "\(w.scrollView.contentInsets.bottom)")
        }
        w.setMode(savedMode)
        w.grid.reveal(CellRef(row: 0, col: 0))
        await settle()
        return failed
    }
}
