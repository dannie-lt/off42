import AppKit
import Shared
import PDFKit

extension DocWindowController {
    /// Part of K42_SCRIPT=auditdocument: the views each format offers (Pages | Continuous | Text buttons at the right of
    /// the status bar and View ⌘1/⌘2/⌘3), that switching never edits the file, the remembered view per kind, the
    /// absence of Export commands, and File › Save As… formats, warnings, conversion and PDF beside the document.
    func auditViewsAndSaveAs(_ check: (Bool, String) -> Void) throws {
        let viewKeys = ["doc.view.document", "doc.view.markup"]
        let savedViews = viewKeys.map { UserDefaults.standard.object(forKey: $0) }
        viewKeys.forEach { UserDefaults.standard.removeObject(forKey: $0) }
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("doc42-views-" + UUID().uuidString)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        var opened: [(TextDocument, DocWindowController)] = []
        defer {
            for (doc, editor) in opened { doc.updateChangeCount(.changeCleared); doc.close(); editor.paged.detach() }
            try? FileManager.default.removeItem(at: folder)
            for (key, value) in zip(viewKeys, savedViews) {
                if let value { UserDefaults.standard.set(value, forKey: key) } else { UserDefaults.standard.removeObject(forKey: key) }
            }
        }
        func open(_ name: String, _ data: Data, _ type: String) throws -> (TextDocument, DocWindowController) {
            let url = folder.appendingPathComponent(name)
            try data.write(to: url)
            let doc = TextDocument()
            try doc.read(from: url, ofType: type)
            doc.fileURL = url
            doc.fileType = type
            doc.makeWindowControllers()
            guard let editor = doc.editor else { throw NSError(domain: "DOC42 test", code: 2) }
            editor.setStatusBar(shown: true)
            editor.updateStatusBar()
            opened.append((doc, editor))
            return (doc, editor)
        }
        func menu(_ editor: DocWindowController, _ action: Selector) -> (enabled: Bool, on: Bool, hidden: Bool) {
            let item = NSMenuItem(title: "", action: action, keyEquivalent: "")
            let enabled = editor.validateMenuItem(item)
            return (enabled, item.state == .on, item.isHidden)
        }
        func buttons(_ editor: DocWindowController) -> [DocView] {
            let bar = editor.statusBar.views
            return bar.isHidden ? [] : DocView.allCases.filter { !bar.button($0).isHidden }
        }
        func wait(_ body: (@escaping (Error?) -> Void) -> Void) -> Error? {
            var done = false, result: Error?
            body { result = $0; done = true }
            let deadline = Date().addingTimeInterval(10)
            while !done && Date() < deadline { RunLoop.current.run(until: Date().addingTimeInterval(0.01)) }
            return done ? result : NSError(domain: "DOC42 test", code: 3, userInfo: [NSLocalizedDescriptionKey: "timeout"])
        }
        let pages = #selector(showPagesViewAction(_:)), continuous = #selector(showContinuousViewAction(_:)), text = #selector(showTextViewAction(_:))
        let rich = NSMutableAttributedString(string: "Heading\nBody text in a document.\n", attributes: Styles.normal.attributes)
        rich.addAttribute(.font, value: NSFont.boldSystemFont(ofSize: 18), range: NSRange(location: 0, length: 7))
        let source = TextDocument()
        source.storage.setAttributedString(rich)
        let docxData = try source.exportData(.officeOpenXML)
        let rtfData = try source.exportData(.rtf)

        // Commands: no Export items or shortcuts; views on ⌘1/⌘2/⌘3; Save As keeps ⇧⌘S.
        func items(_ menu: NSMenu?) -> [NSMenuItem] { (menu?.items ?? []).flatMap { [$0] + items($0.submenu) } }
        let all = items(NSApp.mainMenu)
        check(!all.isEmpty && !all.contains { $0.title == L("Export as PDF…") || $0.title == L("Export As…") || $0.title.hasPrefix("Export") },
              "File menu has no Export commands")
        let keyed = { (action: Selector, key: String) in
            all.contains { $0.action == action && $0.keyEquivalent == key && $0.keyEquivalentModifierMask == .command }
        }
        check(keyed(pages, "1") && keyed(continuous, "2") && keyed(text, "3"), "View › Pages ⌘1, Continuous ⌘2, Text ⌘3")
        check(all.filter { $0.keyEquivalent == "1" || $0.keyEquivalent == "2" || $0.keyEquivalent == "3" }
                .allSatisfy { $0.keyEquivalentModifierMask != .command || [pages, continuous, text].contains($0.action) },
              "⌘1/⌘2/⌘3 belong to the views only")
        check(all.contains { $0.action == #selector(NSDocument.saveAs(_:)) && $0.keyEquivalent == "s" && $0.keyEquivalentModifierMask == [.command, .shift] },
              "Save As keeps ⇧⌘S")
        check(all.contains { $0.action == #selector(toggleMarkupSourceAction(_:)) && $0.keyEquivalent == "u" && $0.isHidden
                && $0.allowsKeyEquivalentWhenHidden }, "⌥⌘U still toggles the text view")

        // Word document: Pages | Continuous, Pages first; switching changes only what is shown.
        let (docx, docxEditor) = try open("letter.docx", docxData, "org.openxmlformats.wordprocessingml.document")
        check(docxEditor.availableViews == [.pages, .continuous] && buttons(docxEditor) == [.pages, .continuous]
              && docxEditor.currentView == .pages && docxEditor.statusBar.views.current == .pages, "DOCX shows Pages | Continuous on Pages")
        check(menu(docxEditor, pages) == (true, true, false) && menu(docxEditor, continuous) == (true, false, false)
              && menu(docxEditor, text) == (false, false, true), "DOCX View menu: Pages checked, Continuous shown, Text hidden")
        let bar = docxEditor.statusBar
        func visibleControlsAll(_ view: NSView) -> [NSView] {
            view.isHidden ? [] : (view is NSControl ? [view] : view.subviews.flatMap(visibleControlsAll))
        }
        // The buttons live in StatusBar42.accessories, which precedes the zoom control: check where they are drawn.
        bar.layoutSubtreeIfNeeded()
        func arrangement(_ editor: DocWindowController) -> Int? {
            (0..<3).first { tag in
                let item = NSMenuItem(title: "", action: #selector(DocWindowController.viewModeAction(_:)), keyEquivalent: "")
                item.tag = tag
                _ = editor.validateMenuItem(item)
                return item.state == .on
            }
        }
        // One set of view buttons: no second icon group (page arrangement) in the status bar; it is in the View menu.
        let segmented = visibleControlsAll(bar).filter { $0 is NSSegmentedControl }
        check(segmented.isEmpty && arrangement(docxEditor) == 0,
              "status bar has a single set of view buttons; the View menu checks the single-page arrangement")
        let viewsFrame = bar.views.convert(bar.views.bounds, to: bar), zoomFrame = bar.zoom.convert(bar.zoom.bounds, to: bar)
        func visibleControls(_ view: NSView) -> [NSView] {
            view.isHidden ? [] : (view is NSControl ? [view] : view.subviews.flatMap(visibleControls))
        }
        let between = visibleControls(bar).filter { !$0.isDescendant(of: bar.views) && !$0.isDescendant(of: bar.zoom) }
            .map { $0.convert($0.bounds, to: bar) }
            .filter { $0.width > 0 && $0.midX > viewsFrame.maxX && $0.midX < zoomFrame.minX }
        let adjacent = bar.views.superview != nil && !bar.views.isHidden && viewsFrame.width > 0 && viewsFrame.maxX <= zoomFrame.minX
            && zoomFrame.minX - viewsFrame.maxX <= 16 && between.isEmpty
        check(adjacent, "view buttons sit immediately left of the zoom control"
              + (adjacent ? "" : " — got views \(viewsFrame), zoom \(zoomFrame), between \(between)"))
        check(bar.views.button(.pages).toolTip == "\(L("Pages")) ⌘1" && bar.views.button(.continuous).toolTip == "\(L("Continuous")) ⌘2"
              && bar.views.button(.text).toolTip == "\(L("Text")) ⌘3" && bar.views.button(.pages).accessibilityLabel() == L("Pages")
              && bar.views.button(.pages).identifier?.rawValue == "DOC42.view.pages", "view buttons have tooltips, labels and identifiers")
        let before = docx.storage.string
        bar.views.button(.continuous).performClick(nil)
        check(docxEditor.currentView == .continuous && docxEditor.paged.viewMode == .web && bar.views.current == .continuous
              && bar.views.button(.continuous).state == .on && arrangement(docxEditor) == nil, "Continuous button lays the document out without pages")
        check(menu(docxEditor, continuous) == (true, true, false) && !docx.isDocumentEdited && docx.storage.string == before,
              "switching views does not edit the document")
        docxEditor.setViewMode(.book)
        docxEditor.showContinuousViewAction(nil)
        docxEditor.showPagesViewAction(nil)
        check(docxEditor.paged.viewMode == .book && arrangement(docxEditor) == 1, "Pages returns to the page arrangement it had")
        docxEditor.setViewMode(.single)
        docxEditor.showContinuousViewAction(nil)
        let (rtf, rtfEditor) = try open("memo.rtf", rtfData, "public.rtf")
        check(rtfEditor.availableViews == [.pages, .continuous] && rtfEditor.currentView == .continuous,
              "the last chosen document view is remembered (RTF opens Continuous)")
        rtfEditor.showPagesViewAction(nil)
        _ = rtf

        // Markdown and HTML: Continuous | Text, Continuous first, never paginated.
        if MarkupSession.available {
            let (md, mdEditor) = try open("note.md", Data("# Title\n\nSome *text*.\n".utf8), "net.daringfireball.markdown")
            check(mdEditor.availableViews == [.continuous, .text] && buttons(mdEditor) == [.continuous, .text]
                  && mdEditor.currentView == .continuous && mdEditor.paged.viewMode == .web, "Markdown shows Continuous | Text on Continuous")
            check(menu(mdEditor, pages) == (false, false, true) && menu(mdEditor, #selector(viewModeAction(_:))).enabled == false,
                  "Markdown has no Pages view or page arrangement")
            mdEditor.statusBar.views.button(.text).performClick(nil)
            check(mdEditor.markupSource != nil && mdEditor.currentView == .text && menu(mdEditor, text) == (true, true, false)
                  && !md.isDocumentEdited, "Text button shows the file's text without editing it")
            mdEditor.updateStatusBar()
            check(mdEditor.statusBar.language.stringValue.contains("Markdown"), "status bar names the Markdown format")
            mdEditor.showContinuousViewAction(nil)
            let (_, htmlEditor) = try open("page.html", Data("<!DOCTYPE html>\n<html><body><p>Alpha</p></body></html>\n".utf8), "public.html")
            check(htmlEditor.availableViews == [.continuous, .text] && buttons(htmlEditor) == [.continuous, .text]
                  && htmlEditor.currentView == .continuous, "HTML shows Continuous | Text on Continuous")
            htmlEditor.updateStatusBar()
            check(htmlEditor.statusBar.language.stringValue.contains("HTML"), "status bar names the HTML format")
        } else { check(false, "Markdown/HTML views need the shared markup core in this build") }

        // Plain text and source: Text only, no buttons.
        let (_, txtEditor) = try open("list.txt", Data("milk\nbread\n".utf8), "public.plain-text")
        check(txtEditor.availableViews == [.text] && buttons(txtEditor).isEmpty && txtEditor.markupSource != nil
              && menu(txtEditor, pages).hidden && menu(txtEditor, continuous).hidden && menu(txtEditor, text) == (true, true, false),
              "plain text opens in the Text view only, without view buttons")
        let (_, rsEditor) = try open("main.rs", Data("fn main() {\n    println!(\"hi\");\n}\n".utf8), "com.sfzorin.doc42.source-text")
        rsEditor.updateStatusBar()
        check(rsEditor.availableViews == [.text] && buttons(rsEditor).isEmpty && rsEditor.markupSource != nil
              && rsEditor.statusBar.language.stringValue.contains("Rust"), "a Rust file opens in the Text view only, named in the status bar")
        check(!menu(rsEditor, #selector(toggleMarkupSourceAction(_:))).enabled, "⌥⌘U has nothing to switch to for source files")

        // Save As: every format, default the current one, warnings inside the panel only when formatting is lost.
        let (formats, current) = docx.saveFormats()
        check(formats.map(\.ext) == ["docx", "doc", "odt", "rtf", "md", "html", "txt", "epub", "pdf"] && formats[current].ext == "docx",
              "Save As offers every writable format, the document's own first selected")
        let format = { (ext: String) in formats.first { $0.ext == ext }! }
        check(docx.saveWarning(for: format("md")) == L("Markdown keeps headings, emphasis, lists, links, images and tables; colour, alignment, fonts and page setup are not saved.")
              && docx.saveWarning(for: format("txt")) == L("Plain text keeps only the text; all formatting is dropped.")
              && docx.saveWarning(for: format("html")) == L("HTML does not keep page setup, headers or footers.")
              && docx.saveWarning(for: format("odt")) == nil
              && docx.saveWarning(for: format("pdf")) == L("PDF can't be edited. This window stays with %@; the PDF is saved alongside.", "letter.docx"),
              "DOCX warnings: Markdown, text, HTML and PDF lines; none for ODT")
        let accessory = SaveAsAccessory(document: docx, options: PDFOptions())
        let panel = NSSavePanel()
        panel.nameFieldStringValue = "letter.docx"
        accessory.panel = panel
        accessory.formatChanged()
        check(accessory.format.ext == "docx" && accessory.warning.isHidden && accessory.pdfGrid.isHidden, "panel opens on DOCX without a warning")
        accessory.popup.selectItem(at: formats.firstIndex { $0.ext == "pdf" }!)
        accessory.formatChanged()
        check(panel.nameFieldStringValue == "letter.pdf" && !accessory.warning.isHidden && !accessory.pdfGrid.isHidden,
              "choosing PDF renames the file and shows the warning and PDF options")
        accessory.popup.selectItem(at: formats.firstIndex { $0.ext == "md" }!)
        accessory.formatChanged()
        check(panel.nameFieldStringValue == "letter.md" && accessory.warning.stringValue == docx.saveWarning(for: format("md")) && accessory.pdfGrid.isHidden,
              "choosing Markdown renames the file and shows its loss line")

        // The save AppKit runs from the close dialog (a new document) gets the same format choice, without PDF/EPUB.
        let closePanel = NSSavePanel()
        check(docx.prepareSavePanel(closePanel) && !docx.shouldRunSavePanelWithAccessoryView,
              "close-dialog save panel is prepared without AppKit's own format popup")
        let closePopup = closePanel.accessoryView.flatMap { Self.subview(in: $0, id: "DOC42.saveFormat") } as? NSPopUpButton
        check(closePopup.map { p in p.itemTitles.contains { $0.hasPrefix("Word (.docx)") } && !p.itemTitles.contains { $0.hasPrefix("PDF") || $0.hasPrefix("EPUB") } } == true
              && docx.fileTypeFromLastRunSavePanel == "org.openxmlformats.wordprocessingml.document",
              "close-dialog save panel offers the editable formats and saves the chosen one")

        // PDF is written beside the document; the window stays with the original file.
        let original = docx.fileURL
        let pdfURL = folder.appendingPathComponent("letter.pdf")
        var options = PDFOptions()
        options.pages = "1"
        let pdfError = wait { done in docxEditor.saveAs(to: pdfURL, format: format("pdf"), pdf: options, completion: done) }
        check(pdfError == nil && PDFDocument(url: pdfURL)?.pageCount == 1 && PDFDocument(url: pdfURL)?.string?.contains("Body text") == true
              && docx.fileURL == original && docx.fileType == "org.openxmlformats.wordprocessingml.document" && Self.lastPDFOptions.pages == "1",
              "Save As PDF writes the PDF with its options and stays on the DOCX")

        // Editable formats convert: the window refers to the new file and takes that format's views.
        let mdURL = folder.appendingPathComponent("letter.md")
        let mdError = wait { done in docxEditor.saveAs(to: mdURL, format: format("md"), completion: done) }
        let mdText = (try? String(contentsOf: mdURL, encoding: .utf8)) ?? ""
        check(mdError == nil && docx.fileURL == mdURL && TextDocument.isMarkdown(docx.fileType ?? "") && mdText.contains("Body text")
              && !docx.isDocumentEdited, "Save As Markdown converts the document to the new file")
        if MarkupSession.available {
            check(docx.markup?.kind == .markdown && docxEditor.availableViews == [.continuous, .text] && buttons(docxEditor) == [.continuous, .text],
                  "after converting to Markdown the window offers Continuous | Text")
            check(docx.saveFormats().formats[docx.saveFormats().current].ext == "md" && docx.saveWarning(for: format("md")) == nil
                  && docx.saveWarning(for: format("html")) == nil, "a Markdown document defaults to Markdown with no warning for MD or HTML")
        }
        let txtURL = folder.appendingPathComponent("letter.txt")
        let txtError = wait { done in docxEditor.saveAs(to: txtURL, format: format("txt"), completion: done) }
        check(txtError == nil && docx.fileURL == txtURL && docx.sourceLanguage != nil && docxEditor.availableViews == [.text]
              && docxEditor.markupSource != nil && buttons(docxEditor).isEmpty, "Save As plain text opens the text view only")
        check(format("docx").richness > 0 && docx.saveWarning(for: format("docx")) == nil && docx.saveWarning(for: format("md")) == nil,
              "a text file warns about nothing it saves into")
        let backURL = folder.appendingPathComponent("letter-again.docx")
        let backError = wait { done in docxEditor.saveAs(to: backURL, format: format("docx"), completion: done) }
        check(backError == nil && docx.fileURL == backURL && docx.sourceLanguage == nil && docxEditor.markupSource == nil
              && docxEditor.availableViews == [.pages, .continuous], "a text file saved as DOCX becomes a paged document")
    }

    static func subview(in view: NSView, id: String) -> NSView? {
        if view.identifier?.rawValue == id { return view }
        for v in view.subviews { if let found = subview(in: v, id: id) { return found } }
        return nil
    }
}
