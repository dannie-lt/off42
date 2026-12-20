import AppKit
import CoreText
import Shared
import PDFKit

/// Regression checks for the polish pass (2026-12-19): the colour card never covers the selection, docks show no
/// disabled items and keep their labels whole, the docks are centred on the page view and leave room under the last
/// page, rounded-rect side-panel tabs, the markup list with margin numbers, and Sign placing a signature into a field.
/// Runs inside a document window without synthetic events (`K42_AUDIT=polish`, also at the end of `markup`).
extension EditorWindowController {
    @MainActor func auditPolish() -> Bool {
        guard let doc = pdfDoc, let window else { print("FAIL PDF polish: document window missing"); return false }
        let originalPDF = doc.pdf, originalUndo = doc.undoManager, originalMode = mode
        let sidebarItem = splitViewController.splitViewItems.first
        let originalSidebarCollapsed = sidebarItem?.isCollapsed ?? true
        let originalInspectorCollapsed = inspectorItem?.isCollapsed ?? true, originalTab = inspectorPane?.tab ?? .markups
        let manager = UndoManager(); manager.groupsByEvent = false; doc.undoManager = manager
        var checks = 0, failures = 0
        func check(_ value: Bool, _ name: String) {
            checks += 1; if !value { failures += 1 }
            print(value ? "PASS" : "FAIL", "PDF polish:", name)
        }
        func action(_ body: () -> Void) { manager.beginUndoGrouping(); body(); manager.endUndoGrouping() }
        func layout() { window.contentView?.layoutSubtreeIfNeeded(); pdfView.layoutDocumentView() }
        func views(_ view: NSView) -> [NSView] { [view] + view.subviews.flatMap(views) }
        func fixture(signatureField: Bool) -> PDFDocument {
            let data = NSMutableData(); var box = CGRect(x: 0, y: 0, width: 600, height: 800)
            let ctx = CGContext(consumer: CGDataConsumer(data: data)!, mediaBox: &box, nil)!
            ctx.beginPDFPage(nil); ctx.setFillColor(NSColor.white.cgColor); ctx.fill(box)
            for (text, y) in [("FIRST LINE OF TEXT", 700.0), ("SECOND LINE OF TEXT", 650.0), ("THIRD LINE", 600.0)] {
                ctx.textPosition = CGPoint(x: 80, y: y)
                CTLineDraw(PageOverlay.line(text, font: Self.textFont(20), color: .black), ctx)
            }
            ctx.endPDFPage(); ctx.closePDF()
            let pdf = PDFDocument(data: data as Data)!
            if signatureField, let page = pdf.page(at: 0) {
                let field = PDFAnnotation(bounds: CGRect(x: 100, y: 150, width: 200, height: 60), forType: .widget, withProperties: nil)
                field.widgetFieldType = .signature
                field.fieldName = "Buyer"
                page.addAnnotation(field)
            }
            return pdf
        }
        @discardableResult func reset(_ pdf: PDFDocument) -> PDFPage {
            pdfView.cancelTextEdit(); pdfView.cancelInteraction(); pdfView.selectAnnotation(nil); pdfView.clearSelection()
            doc.pdf = pdf; replaceDocument(pdf)
            zoomMode = .custom; pdfView.autoScales = false; pdfView.scaleFactor = 1
            layout(); pdfView.go(to: pdf.page(at: 0)!)
            setTool(.select); manager.removeAllActions(); doc.updateChangeCount(.changeCleared)
            return pdf.page(at: 0)!
        }
        defer {
            pdfView.cancelTextEdit(); pdfView.cancelInteraction(); pdfView.selectAnnotation(nil); pdfView.clearSelection()
            hideSelectionBubble(); banner.hide()
            doc.pdf = originalPDF; doc.undoManager = originalUndo; replaceDocument(originalPDF)
            setMode(originalMode)
            sidebarItem?.isCollapsed = originalSidebarCollapsed
            inspectorPane?.tab = originalTab
            inspectorItem?.isCollapsed = originalInspectorCollapsed
            zoomMode = .page
        }

        // 1. The colour card next to a selection.
        let cases: [(CGRect, CGRect, Bool)] = [
            (CGRect(x: 100, y: 300, width: 200, height: 14), CGRect(x: 0, y: 0, width: 800, height: 600), false),
            (CGRect(x: 100, y: 570, width: 200, height: 14), CGRect(x: 0, y: 0, width: 800, height: 600), false),   // no room above
            (CGRect(x: 100, y: 10, width: 200, height: 14), CGRect(x: 0, y: 0, width: 800, height: 600), true),     // flipped, top
            (CGRect(x: 700, y: 300, width: 300, height: 14), CGRect(x: 0, y: 0, width: 800, height: 600), false),   // at the right edge
            (CGRect(x: 100, y: 300, width: 200, height: 40), CGRect(x: 0, y: 90, width: 800, height: 510), false),  // dock band below
        ]
        let size = CGSize(width: 210, height: 34)
        var geometryOK = true
        for (selection, visible, flipped) in cases {
            guard let f = Self.bubbleFrame(selection: selection, size: size, visible: visible, flipped: flipped) else { geometryOK = false; continue }
            if f.intersects(selection) || !visible.contains(f) { geometryOK = false; print("PDF polish bubble", selection, visible, flipped, f) }
        }
        check(geometryOK, "colour card geometry: above or below the selection, never over it, inside the visible area")
        let aboveCase = Self.bubbleFrame(selection: cases[0].0, size: size, visible: cases[0].1, flipped: false)
        check(aboveCase.map { $0.minY >= cases[0].0.maxY + 8 } == true, "colour card goes above the selection with a gap when there is room")
        check(Self.bubbleFrame(selection: CGRect(x: 0, y: 900, width: 50, height: 10), size: size, visible: cases[0].1, flipped: false) == nil,
              "colour card hides while the selection is scrolled away")

        var page = reset(fixture(signatureField: false))
        setMode(.markup); layout()
        for text in ["FIRST LINE OF TEXT", "THIRD LINE"] {
            guard let hit = doc.pdf.findString(text, withOptions: []).first else { check(false, "find " + text); continue }
            pdfView.go(to: hit.bounds(for: page).insetBy(dx: 0, dy: -10), on: page); layout()
            pdfView.setCurrentSelection(hit, animate: false)
            showSelectionBubble()
            guard let host = selectionBubble.superview else { check(false, "colour card is shown for " + text); continue }
            let selectionRect = pdfView.convert(pdfView.convert(hit.bounds(for: page), from: page), to: host)
            let frame = selectionBubble.frame
            print("PDF polish card", text, selectionRect, frame, bubbleArea(in: host))
            check(!selectionBubble.isHidden && !frame.intersects(selectionRect), "colour card does not cover the selected words: " + text)
            check(bubbleArea(in: host).contains(frame), "colour card stays in the visible area above the dock: " + text)
            hideSelectionBubble(); pdfView.clearSelection()
        }

        // 2. Markup dock: no disabled items; even spacing; labels that fit.
        func dockButtons(_ strip: ToolStrip) -> [StripButton] {
            strip.dock.map(views)?.compactMap { $0 as? StripButton }.filter { !$0.isHiddenOrHasHiddenAncestor } ?? []
        }
        func dockControls(_ strip: ToolStrip) -> [NSControl] {
            strip.dock.map(views)?.compactMap { $0 as? NSControl }.filter { !$0.isHiddenOrHasHiddenAncestor && ($0 is StripButton || $0 is ColorButton) } ?? []
        }
        for tool in [Tool.select, .highlight, .text, .rectangle, .whiteout] {
            setTool(tool); layout()
            let disabled = dockControls(markupStrip).filter { !$0.isEnabled }.map { $0.toolTip ?? "?" }
            check(disabled.isEmpty, "markup dock shows no disabled controls with \(tool.title) \(disabled)")
        }
        setTool(.text)
        check(dockButtons(markupStrip).contains { $0.toolTip == L("Font size") } && !dockButtons(markupStrip).contains { $0.toolTip == L("Line width") },
              "Text Box shows Font size and hides Line width")
        setTool(.rectangle)
        check(dockButtons(markupStrip).contains { $0.toolTip == L("Line width") } && !dockButtons(markupStrip).contains { $0.toolTip == L("Font size") },
              "Rectangle shows Line width and hides Font size")
        setTool(.select)
        func labelsFit(_ strip: ToolStrip) -> [String] {
            dockButtons(strip).compactMap(\.dockLabel).filter { label in
                // StripButton is at most 92 pt wide and draws its name 3 pt inside each edge.
                ceil((label as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 10.5, weight: .medium)]).width) > 92 - 6
            }
        }
        for (name, strip, m) in [("Markup", markupStrip, Mode.markup), ("Forms", formsStrip, .forms), ("Pages", pagesStrip, .pages)] {
            setMode(m); layout()
            check(labelsFit(strip).isEmpty, "\(name) dock labels fit without truncation \(labelsFit(strip))")
        }
        setMode(.forms)
        check(dockButtons(formsStrip).compactMap(\.dockLabel) == [L("Select"), L("Field"), L("Checkbox"), L("List"), L("Link")],
              "Forms dock uses the short names")
        check(dockButtons(formsStrip).allSatisfy { ($0.toolTip ?? "").count >= ($0.dockLabel ?? "").count }, "Forms dock keeps the full names in the tooltips")
        // Even gaps: within the Pages dock every neighbouring pair of buttons is the same distance apart, separators aside.
        setMode(.pages); layout()
        let pageButtons = dockButtons(pagesStrip).sorted { $0.convert($0.bounds, to: nil).minX < $1.convert($1.bounds, to: nil).minX }
        let gaps = zip(pageButtons, pageButtons.dropFirst()).map { a, b in b.convert(b.bounds, to: nil).minX - a.convert(a.bounds, to: nil).maxX }
        let commonGap = gaps.dropLast().first ?? 0
        check(gaps.count == 6 && gaps.dropLast().allSatisfy { abs($0 - commonGap) < 0.5 }, "Pages dock spaces its buttons evenly \(gaps)")

        // 3. Docks sit on the page view, not on the whole window, and leave room under the last page.
        setMode(.markup)
        for collapsed in [false, true] {
            sidebarItem?.isCollapsed = collapsed; layout()
            homeDocks(); layout()
            guard let dock = markupStrip.dock, let stage = stagePane else { check(false, "markup dock and stage exist"); continue }
            let d = dock.convert(dock.bounds, to: nil), s = stage.convert(stage.bounds, to: nil)
            check(abs(d.midX - s.midX) < 1.5 && s.contains(d), "dock is centred on the page view with the sidebar \(collapsed ? "hidden" : "shown") \(d) \(s)")
        }
        sidebarItem?.isCollapsed = false; layout()
        let scroll = Self.firstScrollView(in: pdfView)
        check(scroll.map { abs($0.contentInsets.bottom - dockInset) < 0.5 && dockInset > 60 } == true, "page view scrolls the last page above the dock")
        setMode(.read)
        check(scroll.map { $0.contentInsets.bottom == 0 } == true, "Read has no dock inset")

        // 4. Rounded-rect tabs in the side panels.
        let sideViews = views(sidebar.view) + (inspectorPane.map { views($0.view) } ?? [])
        check(!sideViews.contains { $0 is NSSegmentedControl }, "sidebar and inspector use no capsule segmented controls")
        check(sideViews.filter { $0 is PanelTabSwitch }.count == 2, "sidebar and inspector have rounded-rect tab switches")
        sidebar.switcher.buttons[1].performClick(nil)
        check(sidebar.mode == .outline && sidebar.switcher.selectedIndex == 1, "sidebar tab switch changes the pane")
        sidebar.switcher.buttons[0].performClick(nil)

        // 5. The markup list and the margin numbers.
        page = reset(fixture(signatureField: false))
        setMode(.markup)
        if let first = doc.pdf.findString("FIRST LINE OF TEXT", withOptions: []).first,
           let third = doc.pdf.findString("THIRD LINE", withOptions: []).first {
            action { addMarkup(for: third, tool: .underline) }
            action { addMarkup(for: first, tool: .highlight) }
        }
        let note = PDFAnnotation(bounds: CGRect(x: 400, y: 640, width: 20, height: 20), forType: .text, withProperties: nil)
        note.contents = "Check the total"
        stamp(note)
        action { add(note, to: page, name: L("Note")) }
        showMarkupListAction(nil)
        guard let list = inspectorPane?.markups else { check(false, "markup list exists"); return false }
        // Updates are coalesced to the next run-loop pass; apply them now (no nested run loop inside the audit task).
        list.reload(); refreshMarginNumbers(); layout()
        let entries = list.entries
        check(entries.count == 3 && entries.map(\.number) == [1, 2, 3], "markup list numbers every markup in order (\(entries.count))")
        check(entries.first?.annotation.isKind(.highlight) == true && entries.first?.text == "FIRST LINE OF TEXT",
              "markup list starts at the top of the page and shows the marked words")
        check(entries.contains { $0.annotation === note && $0.text == "Check the total" && $0.heading.contains(L("Note")) },
              "markup list shows the note's text and kind")
        check(list.table.numberOfRows == 3, "markup list table shows every markup")
        let noteNumber = entries.first { $0.annotation === note }?.number
        check(pdfView.noteNumbers[ObjectIdentifier(page)]?.map(\.0) == noteNumber.map { [$0] }, "the note's number is in the page margin, as in the list")
        let marginView = pdfView.marginViews.object(forKey: page)
        if let marginView, let entry = noteNumber {
            let rects = MarginNumbersView.badgeRects([(entry, note.bounds)], pageBox: page.bounds(for: .cropBox), side: 18)
            check(rects.first.map { page.bounds(for: .cropBox).contains($0.1) } == true && !marginView.isHidden, "margin number lies on the page")
        } else { check(false, "page overlay with margin numbers exists") }
        if let row = entries.firstIndex(where: { $0.annotation === note }) {
            list.table.selectRowIndexes([row], byExtendingSelection: false)
            list.rowClicked()
            check(pdfView.selectedAnnotation === note, "clicking a markup in the list selects it on the page")
            list.table.selectRowIndexes([row], byExtendingSelection: false)
            action { list.deleteClicked() }
            check(!page.annotations.contains { $0 === note } && list.entries.count == 2, "Delete in the list removes the markup")
            manager.undo(); list.reload()
            check(page.annotations.contains { $0 === note } && list.entries.count == 3, "Undo brings the deleted markup back to the list")
            manager.redo(); list.reload()
            check(!page.annotations.contains { $0 === note } && list.entries.count == 2, "Redo deletes it again")
        }
        setMode(.read); inspectorItem?.isCollapsed = true; refreshMarginNumbers()
        check(pdfView.noteNumbers.isEmpty, "margin numbers hide in Read with the list closed")

        // 6. Sign places the chosen signature into the empty signature field.
        page = reset(fixture(signatureField: true))
        check(emptySignatureFields.count == 1, "fixture has one empty signature field")
        nextSignatureFieldAction(nil)
        guard let (field, fieldPage) = currentSignatureField else { check(false, "Sign goes to the signature field"); return false }
        let signature = NSImage(size: NSSize(width: 400, height: 100), flipped: false) { rect in
            NSColor.black.setStroke()
            let path = NSBezierPath(); path.move(to: NSPoint(x: 10, y: 30)); path.curve(to: NSPoint(x: 390, y: 70), controlPoint1: NSPoint(x: 120, y: 120), controlPoint2: NSPoint(x: 260, y: -20))
            path.lineWidth = 6; path.stroke(); return true
        }
        var rect = CGRect(x: 0, y: 0, width: 400, height: 100)
        guard let image = signature.cgImage(forProposedRect: &rect, context: nil, hints: nil) else { check(false, "signature image"); return false }
        action { placeSignature(image, in: field, on: fieldPage) }
        let placed = Self.signatureImage(in: field, on: fieldPage)
        let expected = Self.fit(aspect: 4, in: field.bounds)
        check(placed is ImageStampAnnotation && placed.map { field.bounds.contains($0.bounds) && abs($0.bounds.width / $0.bounds.height - 4) < 0.01 } == true,
              "signature is placed inside the field, scaled with its proportions")
        var centred = false
        if let b = placed?.bounds {
            let same = abs(b.minX - expected.minX) < 0.01 && abs(b.minY - expected.minY) < 0.01
                && abs(b.width - expected.width) < 0.01 && abs(b.height - expected.height) < 0.01
            let fills = abs(b.width - (field.bounds.width - 4)) < 0.01 || abs(b.height - (field.bounds.height - 4)) < 0.01
            centred = same && fills
        }
        check(centred, "signature is centred and fills the field's width or height")
        check(emptySignatureFields.isEmpty && doc.isDocumentEdited, "the field counts as signed and the document is edited")
        manager.undo()
        check(Self.signatureImage(in: field, on: fieldPage) == nil && emptySignatureFields.count == 1, "Undo takes the signature out of the field")
        manager.redo()
        check(Self.signatureImage(in: field, on: fieldPage) != nil && emptySignatureFields.isEmpty, "Redo puts it back")
        if let data = PageOverlay.bakedData(doc.pdf), let saved = PDFDocument(data: AcroFormFixer.ensureFields(data)), let savedPage = saved.page(at: 0),
           let savedField = savedPage.annotations.first(where: { $0.isKind(.widget) && $0.widgetFieldType == .signature }) {
            let stampAfter = Self.signatureImage(in: savedField, on: savedPage)
            check(stampAfter.map { field.bounds.contains($0.bounds) } == true, "saved and reopened PDF keeps the signature in the field")
        } else { check(false, "save and reopen the signed fixture") }

        print("PDF polish regressions: \(checks - failures)/\(checks) passed")
        return failures == 0
    }
}
