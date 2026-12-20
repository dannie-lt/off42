import AppKit
import Shared
import UniformTypeIdentifiers

extension DocWindowController {
    /// K42_SCRIPT=auditcode: plain-text and source files in temporary windows — opening as text, highlighting,
    /// line numbers, Return/Tab/⇧Tab/⌘/ editing with Undo/Redo, Go to Line, Wrap Lines, the Pages | Text switch,
    /// and saving that keeps the encoding, BOM and CRLF line endings.
    func auditCode() -> Bool {
        var checked = 0, failed = 0
        func check(_ condition: Bool, _ name: String, _ actual: @autoclosure () -> String = "") {
            checked += 1
            if !condition { failed += 1 }
            let detail = condition ? "" : actual()
            print("\(condition ? "PASS" : "FAIL") DOC code: \(name)" + (detail.isEmpty ? "" : " — got \(detail.debugDescription)"))
        }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("doc42-code-\(UUID().uuidString)")
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let savedWrap = UserDefaults.standard.object(forKey: "doc.text.wrap")
        let savedSize = UserDefaults.standard.object(forKey: "doc.text.size")
        defer {
            try? FileManager.default.removeItem(at: folder)
            for (key, value) in [("doc.text.wrap", savedWrap), ("doc.text.size", savedSize)] {
                if let value { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
            }
            self.window?.makeKeyAndOrderFront(nil)
        }
        UserDefaults.standard.removeObject(forKey: "doc.text.wrap")
        UserDefaults.standard.removeObject(forKey: "doc.text.size")

        func open(_ name: String, _ data: Data, type: String) -> (TextDocument, DocWindowController, NSWindow)? {
            let url = folder.appendingPathComponent(name)
            do {
                try data.write(to: url)
                let doc = TextDocument()
                try doc.read(from: url, ofType: type)
                doc.fileURL = url
                doc.fileType = type
                doc.makeWindowControllers()
                guard let editor = doc.editor, let window = editor.window else { return nil }
                editor.showWindow(nil)
                window.makeKeyAndOrderFront(nil)
                editor.setStatusBar(shown: true)
                editor.updateStatusBar()
                return (doc, editor, window)
            } catch {
                print("FAIL DOC code: open \(name): \(error)")
                return nil
            }
        }
        func settle(_ window: NSWindow) {
            window.contentView?.layoutSubtreeIfNeeded()
            window.displayIfNeeded()
        }
        func saved(_ doc: TextDocument) -> Data { (try? doc.data(ofType: doc.fileType ?? "")) ?? Data() }
        func validated(_ editor: DocWindowController, _ action: Selector) -> (Bool, NSControl.StateValue) {
            let item = NSMenuItem(title: "", action: action, keyEquivalent: "")
            return (editor.validateMenuItem(item), item.state)
        }
        func color(_ view: NSTextView, of word: String) -> NSColor? {
            let r = (view.string as NSString).range(of: word)
            guard r.location != NSNotFound else { return nil }
            return view.textStorage?.attribute(.foregroundColor, at: r.location, effectiveRange: nil) as? NSColor
        }
        func caret(_ view: NSTextView, after text: String) {
            let r = (view.string as NSString).range(of: text)
            view.window?.makeFirstResponder(view)
            view.setSelectedRange(NSRange(location: NSMaxRange(r), length: 0))
        }

        // Swift with CRLF line endings and a UTF-8 BOM: opens as text, highlighted, numbered.
        let swift = "import Foundation\r\n\r\nfunc greet(_ name: String) -> String {\r\n    // say hello\r\n    return \"Hello, \\(name)\"\r\n}\r\n"
        let swiftBytes = Data([0xEF, 0xBB, 0xBF]) + Data(swift.utf8)
        guard let (doc, editor, window) = open("hello.swift", swiftBytes, type: "public.plain-text") else { return false }
        defer { doc.updateChangeCount(.changeCleared); editor.close(); doc.close() }
        settle(window)
        guard let pane = editor.markupSource else {
            check(false, "a source file opens in the code view")
            return false
        }
        let view = pane.textView
        let undo = pane.undo
        check(doc.sourceLanguage?.id == "swift" && pane.language.id == "swift", "language is detected from the file name")
        check(view.string == swift.replacingOccurrences(of: "\r\n", with: "\n"), "code view shows the file text (CRLF read as lines)")
        check(window.firstResponder === view && pane.scroll.frame.height > 200 && !pane.scroll.isHiddenOrHasHiddenAncestor, "code view is shown and focused")
        let switcher = editor.statusBar.views
        check(switcher.isHidden && switcher.available == [.text] && editor.availableViews == [.text] && switcher.current == .text,
              "a source file has only the Text view: no view buttons")
        check(validated(editor, #selector(DocWindowController.showTextViewAction(_:))) == (true, .on)
              && !validated(editor, #selector(DocWindowController.showPagesViewAction(_:))).0
              && !validated(editor, #selector(DocWindowController.showContinuousViewAction(_:))).0
              && !validated(editor, #selector(DocWindowController.toggleMarkupSourceAction(_:))).0,
              "View › Text is checked; Pages, Continuous and the ⌥⌘U toggle are unavailable")
        check(!validated(editor, #selector(DocWindowController.toggleBold(_:))).0 && !validated(editor, #selector(DocWindowController.insertTableAction(_:))).0,
              "formatting and insert commands are off in the code view")
        check(validated(editor, #selector(DocWindowController.goToLineAction(_:))).0 && validated(editor, #selector(DocWindowController.toggleLineCommentAction(_:))).0,
              "Go to Line and Toggle Comment are available")
        check(color(view, of: "func") == SourceHighlighter.keywordColor && color(view, of: "// say") == SourceHighlighter.commentColor
              && color(view, of: "\"Hello") == SourceHighlighter.stringColor, "keywords, comments and strings are highlighted")
        check(pane.scroll.rulersVisible && pane.lineCount == 7 && pane.lineNumbers.ruleThickness > 20, "line numbers are shown for every line")
        editor.updateStatusBar()
        check(editor.statusBar.language.stringValue.contains("Swift") && editor.statusBar.language.stringValue.contains("CRLF")
              && editor.statusBar.language.stringValue.contains("BOM"), "status bar names the language, encoding and line ending")
        check(saved(doc) == swiftBytes, "an unedited source file saves byte for byte (BOM and CRLF kept)")

        // Return after "{" indents one step (four spaces, as in the file) deeper than the line with the brace.
        let original = view.string
        caret(view, after: "-> String {")
        view.insertNewline(nil)
        check(view.string.contains("-> String {\n    \n    // say"), "Return after { indents one step more", view.string)
        view.insertText("let x = 1", replacementRange: view.selectedRange())
        caret(view, after: "let x = 1")
        view.insertNewline(nil)
        check(view.string.contains("    let x = 1\n    \n    // say"), "Return keeps the indentation of the line", view.string)
        check(doc.isDocumentEdited && pane.hasChanges, "an edit in the code view marks the document edited")
        while undo.canUndo, view.string != original { undo.undo() }
        check(view.string == original, "Undo removes the typed lines")
        check(pane.caretPosition.line >= 1, "caret position is reported")

        // Tab and ⇧Tab on several lines, ⌘/ comments; each one undo step.
        // Each key press is its own event and so its own undo group; the scenario runs in one event, so it
        // groups each simulated key press itself.
        func keyPress(_ body: () -> Void) {
            undo.groupsByEvent = false
            defer { undo.groupsByEvent = true }
            undo.beginUndoGrouping(); body(); undo.endUndoGrouping()
        }
        view.setSelectedRange((view.string as NSString).range(of: "    // say hello\n    return \"Hello, \\(name)\"\n"))
        keyPress { view.insertTab(nil) }
        check(view.string.contains("\n        // say hello\n        return"), "Tab indents every selected line")
        keyPress { view.insertBacktab(nil) }
        check(view.string == original, "⇧Tab outdents them again")
        undo.undo()
        check(view.string.contains("\n        // say hello\n        return"), "Undo restores the indentation", view.string)
        undo.undo()
        check(view.string == original, "Undo returns the original lines")
        view.setSelectedRange((view.string as NSString).range(of: "import Foundation"))
        editor.toggleLineCommentAction(nil)
        check(view.string.hasPrefix("// import Foundation\n"), "Toggle Comment comments the line out")
        editor.toggleLineCommentAction(nil)
        check(view.string == original, "Toggle Comment again restores it")
        editor.indentAction(nil)
        check(view.string.hasPrefix("    import Foundation\n"), "Format › Increase Indent shifts the line in the code view")
        editor.outdentAction(nil)
        check(view.string == original, "Decrease Indent shifts it back")

        // Zoom changes the text size, not the file; Wrap Lines toggles and is remembered.
        let size = pane.font.pointSize
        editor.zoomInAction(nil)
        check(pane.font.pointSize == size + 1 && saved(doc) == swiftBytes, "Zoom In enlarges the code text only")
        editor.actualSizeAction(nil)
        check(pane.font.pointSize == MarkupSourcePane.font.pointSize, "Actual Size restores the text size")
        check(validated(editor, #selector(DocWindowController.toggleWrapLinesAction(_:))) == (true, .on), "Wrap Lines is on by default")
        editor.toggleWrapLinesAction(nil)
        check(!pane.wrapsLines && view.isHorizontallyResizable && UserDefaults.standard.bool(forKey: "doc.text.wrap") == false,
              "Wrap Lines off scrolls long lines sideways")
        editor.toggleWrapLinesAction(nil)
        check(pane.wrapsLines, "Wrap Lines back on")
        pane.goToLine(5)
        check(pane.caretPosition == (5, 1), "Go to Line moves to the start of that line")

        // Edit; Pages is refused for a source file (the text stays shown); save restores CRLF.
        view.setSelectedRange((view.string as NSString).range(of: "say hello"))
        view.insertText("greet the user", replacementRange: view.selectedRange())
        let edited = swift.replacingOccurrences(of: "say hello", with: "greet the user")
        check(saved(doc) == Data([0xEF, 0xBB, 0xBF]) + Data(edited.utf8), "saving applies pending text edits with CRLF and BOM")
        editor.showPagesViewAction(nil)
        editor.toggleMarkupSourceAction(nil)
        settle(window)
        check(editor.markupSource === pane && view.string.contains("greet the user"), "Pages and the toggle keep a source file in its text")
        // Printing still lays the text out on pages: the pending edit reaches the document as one undo step.
        doc.commitPendingEdits()
        check(doc.storage.string.contains("greet the user"), "the text edit reaches the printed pages")
        let pageFont = doc.storage.attribute(.font, at: 0, effectiveRange: nil) as? NSFont
        check(pageFont?.isFixedPitch == true, "source pages use a monospaced font")
        if let docUndo = doc.undoManager {
            docUndo.undo()
            check(doc.storage.string.contains("say hello") && saved(doc) == swiftBytes, "Undo of the applied edit restores the file")
            docUndo.redo()
            check(doc.storage.string.contains("greet the user"), "Redo reapplies the text edit")
        }
        editor.closeMarkupSource(apply: true)
        editor.applyFormatViews()
        settle(window)
        check(editor.markupSource?.textView.string == edited.replacingOccurrences(of: "\r\n", with: "\n"), "the Text view shows the document's text again")

        // Revert: reread from disk, still in the code view.
        try? doc.revert(toContentsOf: doc.fileURL!, ofType: doc.fileType!)
        settle(window)
        check(editor.markupSource?.textView.string == original && saved(doc) == swiftBytes, "Revert rereads the file into the code view")

        // Plain text: Text view, no highlighting, tabs kept; Save As Word leaves text mode.
        let text = "Shopping\n\tmilk\n\tbread\n"
        guard let (tdoc, teditor, twindow) = open("list.txt", Data(text.utf8), type: "public.plain-text") else { return false }
        defer { tdoc.updateChangeCount(.changeCleared); teditor.close(); tdoc.close() }
        settle(twindow)
        let tpane = teditor.markupSource
        check(tpane?.language == .plain && teditor.statusBar.views.isHidden && teditor.currentView == .text, "a .txt file opens in the Text view, without view buttons")
        check(tpane.map { color($0.textView, of: "milk") == NSColor.labelColor } == true, "plain text is not highlighted")
        if let tv = tpane?.textView {
            caret(tv, after: "bread")
            tv.insertNewline(nil)
            tv.insertTab(nil)
            tv.insertText("eggs", replacementRange: tv.selectedRange())
            check(tv.string == "Shopping\n\tmilk\n\tbread\n\teggs\n", "Return and Tab in plain text", tv.string)
            check(String(decoding: saved(tdoc), as: UTF8.self) == "Shopping\n\tmilk\n\tbread\n\teggs\n", "plain text saves as typed", String(decoding: saved(tdoc), as: UTF8.self))
        }
        tdoc.fileType = "org.openxmlformats.wordprocessingml.document"
        settle(twindow)
        check(teditor.markupSource == nil && tdoc.sourceLanguage == nil && teditor.statusBar.views.available == [.pages, .continuous]
              && !teditor.statusBar.views.isHidden && tdoc.storage.string.contains("eggs"), "saving as Word turns the text file into an ordinary document")

        // JSON, YAML and a shell script by #!: language and keys/comments.
        let json = "{\n  \"name\": \"off42\",\n  \"count\": 3\n}\n"
        if let (jdoc, jeditor, jwindow) = open("data.json", Data(json.utf8), type: "public.json") {
            settle(jwindow)
            if let jv = jeditor.markupSource?.textView {
                check(jeditor.markupSource?.language.id == "json" && color(jv, of: "\"name\"") == SourceHighlighter.keyColor
                      && color(jv, of: "\"off42\"") == SourceHighlighter.stringColor && color(jv, of: "3") == SourceHighlighter.numberColor,
                      "JSON keys, strings and numbers are highlighted")
                caret(jv, after: "\"count\": 3")
                jv.insertNewline(nil)
                check(jv.string.contains("\"count\": 3\n  \n}"), "JSON indentation is two spaces like the file")
            } else { check(false, "JSON opens in the code view") }
            jdoc.updateChangeCount(.changeCleared); jeditor.close(); jdoc.close()
        }
        // .yml is public.yaml, which does not conform to public.plain-text: the bundle must declare it itself,
        // or Finder/Open refuse it ("DOC42 cannot open files in the YAML format", reproduced 2026-12-17).
        let ymlType = UTType(filenameExtension: "yml")?.identifier ?? "public.yaml"
        check(NSDocumentController.shared.documentClass(forType: ymlType) == TextDocument.self,
              "DOC42 declares the .yml content type as an openable document", ymlType)
        let yaml = "# patch\nname: cordis\nsteps:\n  - run: make\n"
        if let (ydoc, yeditor, ywindow) = open("cordis.patch.yml", Data(yaml.utf8), type: ymlType) {
            settle(ywindow)
            if let yv = yeditor.markupSource?.textView {
                check(yeditor.markupSource?.language.id == "yaml" && color(yv, of: "name") == SourceHighlighter.keyColor
                      && color(yv, of: "# patch") == SourceHighlighter.commentColor, "YAML opens in the code view with keys and comments")
                check(String(decoding: saved(ydoc), as: UTF8.self) == yaml, "YAML saves back unchanged", String(decoding: saved(ydoc), as: UTF8.self))
            } else { check(false, "YAML opens in the code view") }
            ydoc.updateChangeCount(.changeCleared); yeditor.close(); ydoc.close()
        }
        let script = "#!/bin/sh\n# build\nif [ -n \"$HOME\" ]; then\n  echo hi\nfi\n"
        if let (sdoc, seditor, swindow) = open("build", Data(script.utf8), type: "public.plain-text") {
            settle(swindow)
            check(seditor.markupSource?.language.id == "shell", "a #! line picks the language of a file without extension")
            sdoc.updateChangeCount(.changeCleared); seditor.close(); sdoc.close()
        }

        // Regressions from the 2026-12-08 review.
        // ⇧Tab and Toggle Comment on the empty last line of a file added a line break each time.
        if let (edoc, eeditor, ewindow) = open("eof.py", Data("x = 1\n".utf8), type: "public.python-script"),
           let ev = eeditor.markupSource?.textView {
            settle(ewindow)
            ev.setSelectedRange(NSRange(location: (ev.string as NSString).length, length: 0))
            keyPress { ev.insertBacktab(nil) }
            eeditor.toggleLineCommentAction(nil)
            check(ev.string == "x = 1\n" && ev.undoManager?.canUndo != true, "⇧Tab and ⌘/ on the empty last line change nothing", ev.string)
            edoc.updateChangeCount(.changeCleared); eeditor.close(); edoc.close()
        } else { check(false, "eof.py opens in the code view") }
        // Wrap Lines off was not applied to a newly opened file (didSet does not run in the initializer).
        UserDefaults.standard.set(false, forKey: "doc.text.wrap")
        if let (wdoc, weditor, wwindow) = open("wide.txt", Data(String(repeating: "word ", count: 400).utf8), type: "public.plain-text"),
           let wpane = weditor.markupSource {
            settle(wwindow)
            check(!wpane.wrapsLines && wpane.textView.isHorizontallyResizable && wpane.textView.textContainer?.widthTracksTextView == false,
                  "a file opened with Wrap Lines off scrolls sideways")
            // Line numbers stay inside the ruler when the text is zoomed.
            let before = wpane.lineNumbers.ruleThickness
            wpane.setFontSize(30)
            settle(wwindow)
            _ = wpane.lineNumbers.lineStarts
            let digit = ("0" as NSString).size(withAttributes: [.font: wpane.lineNumbers.numberFont]).width
            check(wpane.lineNumbers.ruleThickness > before && wpane.lineNumbers.ruleThickness >= 3 * digit + 18,
                  "the line-number ruler widens with the text size", "\(before) → \(wpane.lineNumbers.ruleThickness)")
            wdoc.updateChangeCount(.changeCleared); weditor.close(); wdoc.close()
        } else { check(false, "wide.txt opens in the text view") }
        UserDefaults.standard.removeObject(forKey: "doc.text.wrap")
        // Toggle Comment in a CRLF Markdown source kept the CR inside the comment.
        let crlf = MarkupSourcePane(kind: .markdown)
        crlf.load("# T\r\n\r\ntext\r\nmore\r\n")
        crlf.textView.setSelectedRange((crlf.textView.string as NSString).range(of: "text"))
        crlf.textView.toggleComment()
        check(crlf.textView.string == "# T\r\n\r\n<!-- text -->\r\nmore\r\n", "Toggle Comment keeps CRLF line breaks", crlf.textView.string)
        crlf.textView.toggleComment()
        check(crlf.textView.string == "# T\r\n\r\ntext\r\nmore\r\n", "Toggle Comment again restores the CRLF line", crlf.textView.string)
        // A doc comment's " * " lines made a 4-space file use 2 spaces.
        let javadoc = "/**\n * Docs.\n */\nclass A {\n    void f() {\n        g();\n    }\n}\n"
        check(CodeTextView.indentUnit(for: javadoc, language: SourceLanguage.detect(fileName: "A.java", text: javadoc)) == "    ",
              "doc-comment lines do not change the indentation unit")
        // Insert Link: an e-mail address becomes a mailto: link.
        check(Self.linkAddress("name@example.com") == "mailto:name@example.com" && Self.linkAddress("www.off42.cc") == "https://www.off42.cc"
              && Self.linkAddress("docs/a@2x.png") == "docs/a@2x.png", "typed link addresses are completed")

        print("DOC code UI regressions: \(checked - failed)/\(checked) passed")
        return failed == 0
    }
}
