import AppKit
import Shared

extension DocWindowController {
    /// K42_SCRIPT=auditmodes: Write | Review | Layout, the mode docks, the selection format bar and the empty-document
    /// actions on a temporary editor (Apple system, 2026-12-19). The user's ruler preference is restored afterwards.
    func auditModes() -> Bool {
        let defaults = UserDefaults.standard
        let savedRuler = defaults.object(forKey: "doc.ruler")
        defaults.removeObject(forKey: "doc.ruler")
        let fixture = TextDocument()
        fixture.makeWindowControllers()
        guard let editor = fixture.editor, let window = editor.window else {
            print("FAIL DOC modes: create native editor")
            return false
        }
        editor.showWindow(nil)
        window.makeKeyAndOrderFront(nil)
        defer {
            fixture.undoManager?.removeAllActions()
            fixture.updateChangeCount(.changeCleared)
            editor.close()
            fixture.close()
            if let savedRuler { defaults.set(savedRuler, forKey: "doc.ruler") } else { defaults.removeObject(forKey: "doc.ruler") }
            self.window?.makeKeyAndOrderFront(nil)
        }
        var checked = 0, failed = 0
        func check(_ ok: Bool, _ name: String) {
            checked += 1
            if !ok { failed += 1 }
            print("\(ok ? "PASS" : "FAIL") DOC modes: \(name)")
            fflush(stdout)
        }
        func settle() {
            window.contentView?.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.15))
        }
        func shownDocks() -> [DocMode] { DocMode.allCases.filter { editor.docks[$0]?.isShown == true } }
        func segment(_ m: DocMode) -> NSButton? {
            editor.modeSwitch.modesFind { ($0 as? NSButton)?.identifier?.rawValue == "DOC42.mode.\(m)" } as? NSButton
        }
        settle()

        // A new window opens in Write: no rulers, the Write dock, the three empty-document actions.
        check(editor.mode == .write && editor.ruler.isHidden && editor.verticalRuler.isHidden, "new window opens in Write without rulers")
        check(shownDocks() == [.write], "only the Write dock is shown")
        check(!editor.emptyActions.isHidden && editor.emptyActions.modesFind({ $0 is NSButton && ($0 as! NSButton).title == L("Heading") }) != nil,
              "empty document shows its actions")
        check(window.toolbar?.items.contains { $0.itemIdentifier.rawValue == "mode" } == true, "mode switch is in the title bar")

        // The title-bar switch dispatches through its own buttons.
        segment(.layout)?.performClick(nil)
        settle()
        check(editor.mode == .layout && !editor.ruler.isHidden && !editor.verticalRuler.isHidden, "Layout shows both rulers")
        check(shownDocks() == [.layout] && defaults.bool(forKey: "doc.ruler"), "Layout dock shown and remembered")
        let next = DocWindowController(storage: NSTextStorage())
        check(next.mode == .layout && !next.ruler.isHidden, "a new window opens in Layout after Layout")
        next.close()
        segment(.write)?.performClick(nil)
        settle()
        check(editor.mode == .write && editor.ruler.isHidden && !defaults.bool(forKey: "doc.ruler"), "Write hides the rulers")

        // View › Show Ruler from Write goes to Layout; Hide Ruler stays in Layout.
        editor.toggleRulerAction(nil)
        settle()
        check(editor.mode == .layout && !editor.ruler.isHidden, "Show Ruler switches to Layout")
        editor.toggleRulerAction(nil)
        settle()
        check(editor.mode == .layout && editor.ruler.isHidden, "Hide Ruler keeps Layout")

        // Review shows the comments in the margin and gives them back when leaving.
        editor.setComments(shown: false)
        let item = NSMenuItem()
        item.tag = DocMode.review.rawValue
        editor.modeAction(item)
        settle()
        check(editor.mode == .review && editor.comments.shown && shownDocks() == [.review], "Review shows comments and its dock")
        let reviewItem = Cmd.modes[DocMode.review.rawValue].menuItem()
        let writeItem = Cmd.modes[DocMode.write.rawValue].menuItem()
        _ = editor.validateMenuItem(reviewItem)
        _ = editor.validateMenuItem(writeItem)
        check(reviewItem.state == .on && writeItem.state == .off, "View menu checks the current mode")
        editor.setMode(.write)
        settle()
        check(!editor.comments.shown, "leaving Review restores the comment margin")

        // The first character removes the empty-document actions; Undo brings them back.
        window.makeFirstResponder(editor.textView)
        editor.textView.insertText("Quality of goods and delivery terms.", replacementRange: editor.textView.selectedRange())
        settle()
        check(editor.emptyActions.isHidden, "typing hides the empty-document actions")
        fixture.undoManager?.undo()
        settle()
        check(editor.storage.length == 0 && !editor.emptyActions.isHidden, "Undo to an empty document shows them again")
        fixture.undoManager?.redo()
        settle()

        // Formatting next to the selection: shown above the selected words, kept while formatting, gone when typing.
        editor.textView.setSelectedRange(NSRange(location: 0, length: 7))
        editor.placeFormatBar(show: true)
        settle()
        let bar = editor.formatStrip
        check(!bar.isHidden && bar.superview != nil, "selection shows the format bar")
        if let tv = editor.textView.layoutManager, let host = bar.superview {
            let g = tv.glyphRange(forCharacterRange: NSRange(location: 0, length: 7), actualCharacterRange: nil)
            var r = tv.boundingRect(forGlyphRange: g, in: editor.textView.textContainer!)
            r.origin.x += editor.textView.textContainerOrigin.x
            r.origin.y += editor.textView.textContainerOrigin.y
            let sel = host.convert(r, from: editor.textView)
            check(bar.frame.minY >= sel.maxY - 0.5 || bar.frame.maxY <= sel.minY + 0.5, "format bar does not cover the selection")
            check(abs(bar.frame.midY - sel.midY) < 80, "format bar sits next to the selection")
        }
        let boldButton = bar.modesFind { ($0 as? StripButton)?.action == #selector(DocWindowController.toggleBold(_:)) } as? StripButton
        boldButton?.performClick(nil)
        settle()
        let font = editor.storage.attribute(.font, at: 0, effectiveRange: nil) as? NSFont
        check(font.map { NSFontManager.shared.traits(of: $0).contains(.boldFontMask) } == true && boldButton?.isOn == true,
              "B in the format bar makes the selection bold")
        check(!bar.isHidden, "format bar stays while formatting")
        fixture.undoManager?.undo()
        settle()
        let undone = editor.storage.attribute(.font, at: 0, effectiveRange: nil) as? NSFont
        check(undone.map { !NSFontManager.shared.traits(of: $0).contains(.boldFontMask) } == true, "Undo removes the bold")
        editor.textView.setSelectedRange(NSRange(location: 0, length: 7))
        editor.textView.insertText("Price", replacementRange: editor.textView.selectedRange())
        settle()
        check(bar.isHidden, "typing over the selection hides the format bar")
        editor.toggleFormatBarAction(nil)
        editor.textView.setSelectedRange(NSRange(location: 0, length: 5))
        editor.placeFormatBar(show: true)
        settle()
        check(bar.isHidden, "View › Hide Format Bar keeps it away")
        editor.toggleFormatBarAction(nil)

        // The floating dock never covers the end of the document: the page area keeps a bottom inset of the dock's
        // height + 24 pt while the dock is shown (also after it fades out for typing and comes back).
        if let dock = editor.docks[.write]?.dock {
            settle()
            let shown = editor.scroller.contentInsets.bottom
            check(!dock.isHidden && dock.frame.height > 0 && shown >= dock.frame.height + 24 - 0.5,
                  "page area bottom inset clears the dock (inset \(shown), dock \(dock.frame.height))")
            if let bottom = editor.scroller.documentView {
                bottom.scroll(NSPoint(x: 0, y: bottom.bounds.maxY))
                settle()
                let lastPage = editor.paged.cards.last.map { $0.convert($0.bounds, to: nil) } ?? .zero
                let dockFrame = dock.convert(dock.bounds, to: nil)
                check(lastPage.minY >= dockFrame.maxY - 0.5, "the last page scrolls above the dock (page \(lastPage), dock \(dockFrame))")
            }
            dock.alphaValue = 0
            settle()
            check(editor.scroller.contentInsets.bottom < 0.5, "inset follows the dock when it fades out while typing")
            dock.alphaValue = 1
            settle()
            check(abs(editor.scroller.contentInsets.bottom - shown) < 0.5, "inset comes back with the dock")
        } else {
            check(false, "Write dock floats over the pages")
        }

        // Comments stay inside a narrow window: narrower cards at 900 pt, markers (with the active card opened over
        // the page) at the minimum width; full cards when there is room.
        editor.setComments(shown: true)
        editor.textView.setSelectedRange(NSRange(location: 0, length: 5))
        editor.newCommentAction(nil)
        if let c = editor.commentAtCursor { editor.setCommentText(c, "Check the price") }
        window.makeFirstResponder(editor.textView)
        func card() -> CommentCardView? { editor.comments.views.values.first }
        func inside(_ v: NSView?) -> Bool {
            guard let v, !v.isHidden, let area = editor.scroller.superview else { return false }
            let r = v.convert(v.bounds, to: area), visible = editor.scroller.frame
            return r.minX >= visible.minX - 0.5 && r.maxX <= visible.maxX + 0.5
        }
        let savedFrame = window.frame
        for (width, height) in [(1400.0, 860.0), (900.0, 620.0), (700.0, 500.0)] {
            window.setContentSize(NSSize(width: width, height: height))
            editor.textView.setSelectedRange(NSRange(location: editor.storage.length, length: 0))   // caret outside the comment
            settle()
            editor.layoutComments()
            settle()
            check(inside(card()), "comment card stays inside a \(Int(width)) pt window (card \(card().map { $0.convert($0.bounds, to: nil) } ?? .zero))")
            if width >= 1400 { check(card()?.compact == false && card()?.frame.width == CommentCardView.width, "full comment card when there is room") }
            if width <= 700 {
                check(card()?.compact == true, "no room beside the page: the comment becomes a marker")
                editor.textView.setSelectedRange(NSRange(location: 2, length: 0))
                editor.layoutComments()
                settle()
                check(card()?.compact == false && inside(card()), "the active comment opens as a card inside the window")
            }
        }
        window.setFrame(savedFrame, display: false)
        fixture.undoManager?.undo()
        settle()

        print("DOC modes UI regressions: \(checked - failed)/\(checked) passed")
        return failed == 0
    }
}

private extension NSView {
    func modesFind(_ match: (NSView) -> Bool) -> NSView? {
        for v in subviews {
            if match(v) { return v }
            if let hit = v.modesFind(match) { return hit }
        }
        return nil
    }
}
