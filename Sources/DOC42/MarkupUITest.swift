import AppKit
import Shared

extension DocWindowController {
    /// K42_SCRIPT=auditmarkup: Markdown and HTML files in temporary windows — the Continuous | Text view buttons, edits in
    /// both views through the shared core (keyboard, Enter, formatting, styles, lists, replace all), Undo/Redo, and
    /// saving that keeps the file's own text everywhere it was not edited.
    func auditMarkup() -> Bool {
        var checked = 0, failed = 0
        func check(_ condition: Bool, _ name: String, _ actual: @autoclosure () -> String = "") {
            checked += 1
            if !condition { failed += 1 }
            let detail = condition ? "" : actual()
            print("\(condition ? "PASS" : "FAIL") DOC markup: \(name)" + (detail.isEmpty ? "" : " — got \(detail.debugDescription)"))
        }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("doc42-markup-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let savedSidebar = UserDefaults.standard.object(forKey: "doc.sidebar")
        let savedView = UserDefaults.standard.object(forKey: "doc.view.markup")
        UserDefaults.standard.removeObject(forKey: "doc.view.markup")   // Markdown/HTML open in the Continuous view
        defer {
            if let savedView { UserDefaults.standard.set(savedView, forKey: "doc.view.markup") } else {
                UserDefaults.standard.removeObject(forKey: "doc.view.markup")
            }
            try? FileManager.default.removeItem(at: folder)
            if let savedSidebar { UserDefaults.standard.set(savedSidebar, forKey: "doc.sidebar") } else {
                UserDefaults.standard.removeObject(forKey: "doc.sidebar")
            }
            self.window?.makeKeyAndOrderFront(nil)
        }

        let markdown = "# Title\n\nFirst paragraph with _emphasis_ and snake_case.\n\n* one\n* two\n\n<!-- note -->\n\nLast   line.\n"
        let html = "<!DOCTYPE html>\n<html>\n<head><meta charset=\"utf-8\"><style>p.x { color: red; }</style></head>\n<body>\n"
            + "  <p class=\"x\">Alpha <b>beta</b> gamma.</p>\n  <ul>\n    <li>One</li>\n    <li>Two</li>\n  </ul>\n</body>\n</html>\n"

        func open(_ name: String, _ text: String, type: String) -> (TextDocument, DocWindowController, NSWindow, UndoManager)? {
            let url = folder.appendingPathComponent(name)
            do {
                try Data(text.utf8).write(to: url)
                let doc = TextDocument()
                try doc.read(from: url, ofType: type)
                doc.fileURL = url
                doc.fileType = type
                doc.undoManager?.groupsByEvent = false
                doc.makeWindowControllers()
                guard let editor = doc.editor, let window = editor.window, let undo = doc.undoManager else { return nil }
                editor.showWindow(nil)
                window.makeKeyAndOrderFront(nil)
                editor.setComments(shown: false)
                editor.setSidebar(.styles)
                editor.updateStatusBar()
                return (doc, editor, window, undo)
            } catch {
                print("FAIL DOC markup: open \(name): \(error)")
                return nil
            }
        }
        func settle(_ window: NSWindow) {
            window.contentView?.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
        }
        func saved(_ doc: TextDocument) -> String {
            String(decoding: (try? doc.data(ofType: doc.fileType ?? "")) ?? Data(), as: UTF8.self)
        }
        func validated(_ editor: DocWindowController, _ action: Selector) -> (Bool, NSControl.StateValue) {
            let item = NSMenuItem(title: "", action: action, keyEquivalent: "")
            let enabled = editor.validateMenuItem(item)
            return (enabled, item.state)
        }
        /// One user action. Markup edits open their own undo group, as an event's automatic group would; a manual
        /// group here would leave an empty undo step when the action registers nothing (a typing run that continues).
        func gesture(_ undo: UndoManager, _ body: () -> Void) {
            body()
            check(undo.groupingLevel == 0, "undo groups are closed after an action")
        }
        /// Types over the first match of `word` in a text view, as the keyboard would.
        func type(_ text: String, over word: String, in view: NSTextView) -> Bool {
            let r = (view.string as NSString).range(of: word)
            guard r.location != NSNotFound else { return false }
            view.window?.makeFirstResponder(view)
            view.setSelectedRange(r)
            view.insertText(text, replacementRange: r)
            view.breakUndoCoalescing()
            return true
        }

        // Markdown: the switch, the markup text, panels covered while it is shown.
        guard let (doc, editor, window, undo) = open("note.md", markdown, type: "net.daringfireball.markdown") else { return false }
        defer { undo.removeAllActions(); doc.updateChangeCount(.changeCleared); editor.close(); doc.close() }
        settle(window)
        let switcher = editor.statusBar.views
        check(MarkupSession.available && doc.markup != nil, "Markdown opens through the shared markup core")
        check(!switcher.isHidden && switcher.available == [.continuous, .text] && switcher.current == .continuous
              && editor.paged.viewMode == .web, "Markdown file shows the Continuous | Text buttons on Continuous (not paginated)")
        // Markdown has bold and pipe tables (Insert Table writes one) but no underline.
        check(!validated(editor, #selector(DocWindowController.toggleUnderline(_:))).0 && validated(editor, #selector(DocWindowController.toggleBold(_:))).0
              && validated(editor, #selector(DocWindowController.insertTableAction(_:))).0,
              "formatted Markdown offers only commands the source can express")
        check(validated(editor, #selector(DocWindowController.toggleMarkupSourceAction(_:))) == (true, .off)
              && validated(editor, #selector(DocWindowController.showTextViewAction(_:))) == (true, .off)
              && validated(editor, #selector(DocWindowController.showContinuousViewAction(_:))) == (true, .on)
              && !validated(editor, #selector(DocWindowController.showPagesViewAction(_:))).0, "View › Text is available, unchecked; no Pages")
        check(saved(doc) == markdown, "an unedited Markdown file saves byte for byte")
        switcher.button(.text).performClick(nil)
        settle(window)
        guard let pane = editor.markupSource else {
            check(false, "Text button shows the markup")
            return false
        }
        check(pane.textView.string == markdown && window.firstResponder === pane.textView, "Text button shows the file text and focuses it")
        check(pane.scroll.frame.width > 200 && pane.scroll.frame.height > 200 && !pane.scroll.isHiddenOrHasHiddenAncestor, "markup view covers the page area")
        check(editor.sidebar.isHidden && !editor.formatStripShown, "side panel and format bar step aside for the markup")
        check(validated(editor, #selector(DocWindowController.toggleMarkupSourceAction(_:))) == (true, .on)
              && validated(editor, #selector(DocWindowController.showTextViewAction(_:))) == (true, .on) && switcher.current == .text,
              "View › Text is checked and its button highlighted")
        check(!validated(editor, #selector(DocWindowController.toggleBold(_:))).0 && !validated(editor, #selector(DocWindowController.insertTableAction(_:))).0,
              "formatting and insert commands are off while the markup is shown")
        let headingColor = pane.textView.textStorage?.attribute(.foregroundColor, at: 0, effectiveRange: nil) as? NSColor
        check(headingColor == .systemBlue, "markup is highlighted (heading marker)")

        // Typing in the markup: pending until the formatted view comes back, then one undo step.
        check(type("Opening", over: "First", in: pane.textView), "type in the markup")
        check(doc.isDocumentEdited && pane.hasChanges, "a markup edit marks the document edited")
        let pendingSave = saved(doc)
        check(pendingSave == markdown.replacingOccurrences(of: "First", with: "Opening"), "saving applies pending markup edits verbatim")
        gesture(undo) { editor.setMarkupSource(shown: false) }
        settle(window)
        check(editor.markupSource == nil && switcher.current == .continuous && !editor.sidebar.isHidden && editor.formatStripShown,
              "Continuous view returns with the side panel and format bar")
        check(doc.storage.string.contains("Opening paragraph") && !doc.storage.string.contains("First"), "formatted text shows the markup edit")
        check(saved(doc) == markdown.replacingOccurrences(of: "First", with: "Opening"), "the markup edit saves as typed")
        undo.undo(); settle(window)
        check(doc.storage.string.contains("First paragraph") && saved(doc) == markdown, "Undo restores the text and the original file bytes")
        undo.redo(); settle(window)
        check(doc.storage.string.contains("Opening paragraph") && saved(doc) == pendingSave, "Redo reapplies the markup edit")
        undo.undo(); settle(window)

        // Editing a few words in the formatted view changes only those words in the file.
        gesture(undo) { _ = type("Final", over: "Last", in: editor.textView) }
        check(saved(doc) == markdown.replacingOccurrences(of: "Last", with: "Final"), "formatted word edit changes only that word in the file")
        gesture(undo) { _ = type("three", over: "two", in: editor.textView) }
        check(saved(doc) == markdown.replacingOccurrences(of: "Last", with: "Final").replacingOccurrences(of: "* two", with: "* three"),
              "an edit in one list item leaves the others and the comment alone")
        // Bold adds its delimiters and nothing else.
        let word = (editor.textView.string as NSString).range(of: "paragraph")
        editor.textView.setSelectedRange(word)
        gesture(undo) { editor.toggleBold(nil) }
        let bold = saved(doc)
        check(bold == markdown.replacingOccurrences(of: "Last", with: "Final").replacingOccurrences(of: "* two", with: "* three")
                .replacingOccurrences(of: "First paragraph", with: "First **paragraph**"), "bold adds only its delimiters")
        check(doc.storage.string == doc.markup?.text, "formatted text matches the core's view after bold")
        undo.undo(); undo.undo(); undo.undo(); settle(window)
        check(saved(doc) == markdown && !undo.canUndo, "undoing the formatted edits restores the original file")
        undo.redo(); settle(window)
        check(saved(doc) == markdown.replacingOccurrences(of: "Last", with: "Final"), "Redo reapplies a formatted edit")
        undo.undo(); settle(window)

        // Keyboard: characters typed in a row are one undo step; Markdown characters are escaped where needed.
        let end = (editor.textView.string as NSString).range(of: "snake_case").location + 10
        editor.window?.makeFirstResponder(editor.textView)
        editor.textView.setSelectedRange(NSRange(location: end, length: 0))
        gesture(undo) { editor.textView.insertText(" a", replacementRange: editor.textView.selectedRange()) }
        gesture(undo) { editor.textView.insertText("*b", replacementRange: editor.textView.selectedRange()) }
        check(saved(doc) == markdown.replacingOccurrences(of: "snake_case.", with: "snake_case a\\*b."), "typed * is escaped, nothing else changes")
        check(editor.textView.selectedRange().location == end + 4, "caret follows the typed text")
        undo.undo(); settle(window)
        check(saved(doc) == markdown, "Undo removes a run of typing in one step")
        // Enter makes a new paragraph in the source.
        let split = (editor.textView.string as NSString).range(of: " with").location
        editor.textView.setSelectedRange(NSRange(location: split, length: 1))
        gesture(undo) { editor.textView.insertText("\n", replacementRange: editor.textView.selectedRange()) }
        check(saved(doc) == markdown.replacingOccurrences(of: "paragraph with", with: "paragraph\n\nwith"), "Enter splits the paragraph in the source")
        undo.undo(); settle(window)
        // Heading style and list commands.
        editor.textView.setSelectedRange(NSRange(location: (editor.textView.string as NSString).range(of: "Last").location, length: 0))
        gesture(undo) { editor.applyParagraphStyle("Heading2") }
        check(saved(doc) == markdown.replacingOccurrences(of: "Last   line.", with: "## Last   line."), "Heading 2 writes its marker only")
        undo.undo(); settle(window)
        editor.textView.setSelectedRange(NSRange(location: (editor.textView.string as NSString).range(of: "Last").location, length: 0))
        gesture(undo) { editor.numberedListAction(nil) }
        check(saved(doc) == markdown.replacingOccurrences(of: "Last   line.", with: "1. Last   line."), "numbered list writes its marker only")
        undo.undo(); settle(window)
        check(saved(doc) == markdown && doc.storage.string == doc.markup?.text, "undo returns to the original file and view")
        // Markup view after formatted edits shows what would be saved.
        gesture(undo) { _ = type("Final", over: "Last", in: editor.textView) }
        editor.setMarkupSource(shown: true)
        check(editor.markupSource?.textView.string == markdown.replacingOccurrences(of: "Last", with: "Final"), "markup view shows formatted edits as file text")
        editor.setMarkupSource(shown: false)
        check(undo.undoActionName != L("Edit Markup"), "an unchanged markup view adds no undo step")

        // Revert/reread while the markup is shown drops the pane without applying it.
        editor.setMarkupSource(shown: true)
        if let p = editor.markupSource { _ = type("Gone", over: "Title", in: p.textView) }
        try? doc.read(from: Data(markdown.utf8), ofType: "net.daringfireball.markdown")
        check(editor.markupSource == nil && saved(doc) == markdown, "rereading the file closes the markup view without applying it")

        // The Text button chose the view for Markdown/HTML; the HTML checks below start from the Continuous view.
        check(UserDefaults.standard.integer(forKey: "doc.view.markup") == DocView.text.rawValue, "the chosen Text view is remembered for Markdown/HTML")
        UserDefaults.standard.removeObject(forKey: "doc.view.markup")

        // HTML: whole page kept, find works in the markup, Save As to another format hides the switch.
        guard let (hdoc, heditor, hwindow, hundo) = open("page.html", html, type: "public.html") else { return false }
        defer { hundo.removeAllActions(); hdoc.updateChangeCount(.changeCleared); heditor.close(); hdoc.close() }
        // Markdown and HTML share a view preference. The preceding Markdown
        // scenario selected Text, so switch back before editing the formatted page.
        if heditor.currentView == .text { heditor.statusBar.views.button(.continuous).performClick(nil) }
        settle(hwindow)
        check(heditor.currentView == .continuous && heditor.markupSource == nil, "HTML edits start in the formatted view")
        check(!heditor.statusBar.views.isHidden && heditor.statusBar.views.available == [.continuous, .text] && saved(hdoc) == html,
              "HTML page shows the Continuous | Text buttons and saves byte for byte")
        gesture(hundo) { _ = type("delta", over: "gamma", in: heditor.textView) }
        check(saved(hdoc) == html.replacingOccurrences(of: "gamma", with: "delta"), "HTML word edit keeps tags, classes and styles")
        heditor.textView.setSelectedRange((heditor.textView.string as NSString).range(of: "Alpha"))
        gesture(hundo) { heditor.toggleUnderline(nil) }
        check(saved(hdoc) == html.replacingOccurrences(of: "gamma", with: "delta").replacingOccurrences(of: "Alpha", with: "<u>Alpha</u>"),
              "HTML underline adds <u> around the selection only")
        let editedHTML = html.replacingOccurrences(of: "gamma", with: "delta")
        hundo.undo(); settle(hwindow)
        check(saved(hdoc) == editedHTML, "Undo removes only the underline from the HTML source")
        heditor.statusBar.views.button(.text).performClick(nil)
        settle(hwindow)
        if let p = heditor.markupSource {
            check(p.textView.string == editedHTML, "HTML markup view shows the page source")
            heditor.findAction(nil)
            settle(hwindow)
            check(p.scroll.isFindBarVisible, "Find opens the find bar of the markup view")
            check(type("Uno", over: "One", in: p.textView), "type in the HTML markup")
        } else { check(false, "HTML source pane opens") }
        gesture(hundo) { heditor.statusBar.views.button(.continuous).performClick(nil) }
        check(hdoc.storage.string.contains("Uno") && saved(hdoc) == html.replacingOccurrences(of: "gamma", with: "delta").replacingOccurrences(of: "One", with: "Uno"),
              "HTML markup edit applies and saves as typed", saved(hdoc))
        hdoc.fileType = "org.openxmlformats.wordprocessingml.document"
        heditor.updateStatusBar()
        check(heditor.statusBar.views.available == [.pages, .continuous] && heditor.statusBar.views.button(.text).isHidden
              && !validated(heditor, #selector(DocWindowController.toggleMarkupSourceAction(_:))).0
              && !validated(heditor, #selector(DocWindowController.showTextViewAction(_:))).0,
              "another file type has no markup view")

        print("DOC markup UI regressions: \(checked - failed)/\(checked) passed")
        return failed == 0
    }
}
