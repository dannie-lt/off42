import AppKit
import Shared

extension DeckWindowController {
    /// Window-stage regressions (2026-12-19 polish pass): the format card next to the selection (never over it,
    /// inside the stage, clear of the inspector, a radius-12 card rather than a capsule, single-chevron pop-ups) and
    /// the slide list keeping the current slide in view on resize and selection change.
    /// Run alone with K42_DO=auditstage; `auditInspector` includes it.
    func auditStage() -> (checks: Int, failures: Int) {
        guard let doc, let window else { print("FAIL PPT stage: no document window"); return (1, 1) }
        commitEditing(); doc.endSilentEdit()
        let original = deck, originalState = EditState(slide: current, selection: selection), originalMode = mode
        let originalFrame = window.frame, originalInspector = inspectorShown, originalFormat = formatBarEnabled
        let originalUndo = doc.undoManager
        let undo = UndoManager(); undo.groupsByEvent = false; doc.undoManager = undo
        var checks = 0, failures = 0
        func check(_ ok: Bool, _ name: String) { checks += 1; if !ok { failures += 1 }; print(ok ? "PASS" : "FAIL", "PPT stage:", name) }
        defer {
            commitEditing(); doc.endSilentEdit()
            let old = deck; doc.replaceDeck(original); doc.undoManager = originalUndo; doc.onChange?(old)
            setMode(originalMode); doc.restoreState?(originalState)
            showInspector(originalInspector); formatBarEnabled = originalFormat
            window.setFrame(originalFrame, display: true)
            placeFormatDock()
        }
        func settle() {
            window.layoutIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.05))
            window.layoutIfNeeded()
        }
        func box(_ id: Int, _ frame: CGRect) -> SlideObject {
            var o = SlideObject(id: id, kind: .textBox, frame: frame)
            o.text = TextBody(paragraphs: [Paragraph("Stage \(id)")])
            return o
        }
        var d = Deck.makeDefault()
        d.slides = (0..<14).map { _ in Slide(layout: 0) }
        let w = d.size.width, h = d.size.height
        // Near the top edge, in the middle, near the bottom edge, and one filling the slide.
        d.slides[0].objects = [box(1, CGRect(x: w * 0.25, y: 4, width: w * 0.5, height: 60)),
                               box(2, CGRect(x: w * 0.3, y: h * 0.4, width: w * 0.4, height: 80)),
                               box(3, CGRect(x: 20, y: h - 70, width: 300, height: 60)),
                               box(4, CGRect(x: 0, y: 0, width: w, height: h))]
        let old = deck; doc.replaceDeck(d); doc.onChange?(old)
        setMode(.normal); select(slide: 0); formatBarEnabled = true; showInspector(false)
        window.setContentSize(NSSize(width: 1280, height: 800))
        canvas.zoom = nil
        settle()

        // 1. Format card.
        check(formatBar.fontPopup is CardPopUpButton && (formatBar.fontPopup.cell as? NSPopUpButtonCell)?.arrowPosition == .noArrow,
              "font pop-up draws one chevron, not the borderless double arrows")
        for (id, name) in [(1, "selection at the top edge"), (2, "selection in the middle"), (3, "selection at the bottom edge")] {
            selection = [id]
            settle()
            guard let card = formatCardFrameInStage(), let sel = selectionRectInStage(), let dock = formatBar.strip.dock else {
                check(false, name + ": format card and selection frames exist"); continue
            }
            let fx = dock.subviews.compactMap { $0 as? NSVisualEffectView }.first
            let radius = fx?.layer?.cornerRadius ?? 0
            check(!dock.isHidden && dock.window != nil, name + ": format card is shown")
            check(!card.intersects(sel), name + ": format card \(card.integral) does not cover the selection \(sel.integral)")
            // The rotation handle is 22 pt above the top edge.
            let handle = CGRect(x: sel.midX - 6, y: sel.minY + 5 - 22 - 6, width: 12, height: 12)
            check(!card.intersects(handle), name + ": format card leaves the rotation handle free")
            let area = formatCardArea()
            check(area.insetBy(dx: -0.5, dy: -0.5).contains(card), name + ": format card \(card.integral) stays inside the stage \(area.integral)")
            check(abs(radius - Self.formatCardRadius) < 0.01 && radius < card.height / 2 - 2, name + ": card radius \(radius) is 12, not a capsule")
        }
        selection = [2]
        showInspector(true, tab: 1)
        settle()
        if let card = formatCardFrameInStage() {
            let inspectorFrame = canvasScroll.convert(inspectorCard.bounds, from: inspectorCard)
            check(card.maxX <= inspectorFrame.minX + 0.5, "format card stays left of the inspector card")
        } else { check(false, "format card exists with the inspector shown") }
        showInspector(false)
        selection = [4]
        settle()
        if let card = formatCardFrameInStage() {
            check(formatCardArea().insetBy(dx: -0.5, dy: -0.5).contains(card), "a slide-sized selection keeps the card inside the stage")
        }
        selection = []
        settle()
        check(formatBar.strip.dock?.isHidden != false, "format card hides without a selection")

        // 3. The slide fits and centres in the stage left of the inspector card; zoomed in, it can scroll clear of it.
        selection = []
        func slideInWindow() -> CGRect { canvas.convert(canvas.slideRect, to: nil) }
        for size in [NSSize(width: 1280, height: 800), NSSize(width: 900, height: 620)] {
            window.setContentSize(size)
            canvas.zoom = nil
            showInspector(true, tab: 0)
            settle()
            let slide = slideInWindow(), card = inspectorCard.convert(inspectorCard.bounds, to: nil)
            let stage = canvasScroll.convert(canvasScroll.bounds, to: nil)
            let tag = "\(Int(size.width))x\(Int(size.height))"
            check(!slide.intersects(card), tag + ": fitted slide \(slide.integral) is clear of the inspector card \(card.integral)")
            let left = slide.minX - stage.minX, right = card.minX - slide.maxX
            check(abs(left - right) <= 2, tag + ": fitted slide is centred left of the card (gaps \(Int(left)) and \(Int(right)))")
            if let insert = insertStrip.dock, insert.window != nil, !insert.isHidden {
                let dockFrame = insert.convert(insert.bounds, to: nil)
                check(!dockFrame.intersects(card), tag + ": insert dock \(dockFrame.integral) and inspector card \(card.integral) do not overlap")
                let content = window.contentView!.convert(window.contentView!.bounds, to: nil)
                check(content.contains(dockFrame) && dockFrame.maxY <= slide.minY + 0.5 || dockFrame.minX >= slide.maxX,
                      tag + ": insert dock stays inside the window and below the fitted slide")
            } else { check(false, tag + ": insert dock is shown") }
            showInspector(false)
            settle()
            let free = slideInWindow()
            check(abs((free.minX - stage.minX) - (stage.maxX - free.maxX)) <= 2 && free.width >= slide.width - 0.5,
                  tag + ": without the inspector the slide centres in the whole stage again")
        }
        window.setContentSize(NSSize(width: 1280, height: 800))
        showInspector(true, tab: 0)
        canvas.zoom = 2
        settle()
        check(canvas.zoom == 2, "manual zoom is kept while the inspector is shown")
        check(canvas.bounds.width - canvas.slideRect.maxX >= canvas.rightReserve - 0.5 && canvas.rightReserve >= Self.inspectorCardWidth,
              "zoomed in, the stage scrolls far enough to bring the slide's right edge out from under the card")
        canvas.zoom = nil
        showInspector(false)

        // 4. Inspector labels sit above their fields, and nothing is clipped by the card.
        selection = [2]
        for tab in [0, 1, 2] {
            showInspector(true, tab: tab)
            settle()
            func all(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(all) }
            let views = all(inspector.view)
            check(!views.contains { $0 is NSGridView && !$0.isHiddenOrHasHiddenAncestor }, "inspector tab \(tab): no side-label grids remain")
            var above = 0, wrong: [String] = []
            for f in views.compactMap({ $0 as? InspectorField }) where !f.isHiddenOrHasHiddenAncestor {
                guard f.arrangedSubviews.count == 2, let label = f.arrangedSubviews[0] as? NSTextField else { continue }
                let l = label.convert(label.bounds, to: nil), c = f.arrangedSubviews[1].convert(f.arrangedSubviews[1].bounds, to: nil)
                if l.minY >= c.maxY - 0.5 && abs(l.minX - c.minX) <= 3 { above += 1 } else { wrong.append("\(label.stringValue) \(l.integral) \(c.integral)") }
            }
            check(above > 0 && wrong.isEmpty, "inspector tab \(tab): \(above) labels sit above their fields\(wrong.isEmpty ? "" : ", not: \(wrong)")")
            let card = inspectorCard.convert(inspectorCard.bounds, to: nil).insetBy(dx: 6, dy: 0)
            let clipped = views.compactMap { $0 as? NSControl }.filter { !$0.isHiddenOrHasHiddenAncestor && $0.frame.width > 0 }
                .filter { let r = $0.convert($0.bounds, to: nil); return r.minX < card.minX - 0.5 || r.maxX > card.maxX + 0.5 }
            check(clipped.isEmpty, "inspector tab \(tab): no control reaches past the card's edges \(clipped.map { type(of: $0) })")
        }
        showInspector(false)
        selection = []

        // 2. Slide list keeps the current slide in view.
        let clip = thumbnails.table.enclosingScrollView?.contentView
        func scrollList(toEnd end: Bool) {
            guard let clip else { return }
            let maxY = max(0, thumbnails.table.frame.height - clip.bounds.height)
            clip.scroll(to: NSPoint(x: 0, y: end ? maxY : 0))
            thumbnails.table.enclosingScrollView?.reflectScrolledClipView(clip)
        }
        // Narrow window: the card shrinks into the stage (its last groups go to "More").
        window.setContentSize(NSSize(width: 900, height: 620))
        selection = [2]
        settle()
        if let card = formatCardFrameInStage() {
            check(formatCardArea().insetBy(dx: -0.5, dy: -0.5).contains(card), "narrow window: format card \(card.integral) stays inside the stage \(formatCardArea().integral)")
        } else { check(false, "narrow window: format card exists") }
        // Narrow window with the inspector: the card's controls never squeeze over one another.
        showInspector(true, tab: 2)
        settle()
        if let dock = formatBar.strip.dock, let card = formatCardFrameInStage() {
            func all(_ v: NSView) -> [NSView] { [v] + v.subviews.flatMap(all) }
            let controls = all(dock).filter { ($0 is StripButton || $0 is CardPopUpButton || $0 is SizeStepper || $0 is ColorButton) && !$0.isHiddenOrHasHiddenAncestor && $0.window != nil }
                .filter { v in !(v.superview is SizeStepper) && !(v.superview?.superview is SizeStepper) }
            let frames = controls.map { $0.convert($0.bounds, to: nil) }
            var overlaps = 0
            for i in frames.indices { for j in frames.indices where j > i && frames[i].insetBy(dx: 1, dy: 1).intersects(frames[j].insetBy(dx: 1, dy: 1)) { overlaps += 1 } }
            let cardWindow = dock.convert(dock.bounds, to: nil).insetBy(dx: -0.5, dy: -0.5)
            check(overlaps == 0 && frames.allSatisfy { cardWindow.contains($0) } && formatCardArea().insetBy(dx: -0.5, dy: -0.5).contains(card),
                  "narrow window with the inspector: \(controls.count) card controls fit without overlapping (\(overlaps) overlaps)")
        } else { check(false, "narrow window with the inspector: format card exists") }
        showInspector(false)
        selection = []
        window.setContentSize(NSSize(width: 1280, height: 800))
        select(slide: 0); settle()
        check(thumbnails.currentRowVisible, "slide 1 is visible in the list after selecting it")
        scrollList(toEnd: true); settle()
        window.setContentSize(NSSize(width: 900, height: 620)); settle()
        check(thumbnails.currentRowVisible, "narrow window: the selected slide 1 is scrolled into view after the resize")
        select(slide: 12); settle()
        check(thumbnails.currentRowVisible, "selecting slide 13 scrolls it into view")
        scrollList(toEnd: false); settle()
        window.setContentSize(NSSize(width: 1100, height: 700)); settle()
        check(thumbnails.currentRowVisible, "wider window: slide 13 stays in view after the resize")
        print("PPT stage UI regressions: \(checks - failures)/\(checks) passed")
        return (checks, failures)
    }
}
