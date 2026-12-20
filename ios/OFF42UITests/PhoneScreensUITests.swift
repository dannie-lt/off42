import ImageIO
import PDFKit
import UIKit
import XCTest

/// The phone (compact width) screens of mobile v2, on an iPhone simulator, driven in the store apps (DOC42, XLS42)
/// when they are installed, otherwise in the combined app. Each test checks the behaviour end to end (the engine reads
/// the saved file back) and writes screenshots to OFF42_V2_SHOTS (TEST_RUNNER_OFF42_V2_SHOTS for xcodebuild) when set.
final class PhoneScreensUITests: XCTestCase {
    private var app: XCUIApplication!
    private var exports: URL!
    private var created: URL!

    override func setUpWithError() throws {
        continueAfterFailure = false
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom == .pad && !name.contains("Tablet"), "Phone screens are tested on an iPhone")
        exports = FileManager.default.temporaryDirectory.appendingPathComponent("v2-exports-\(UUID().uuidString)", isDirectory: true)
        created = FileManager.default.temporaryDirectory.appendingPathComponent("v2-created-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: exports, withIntermediateDirectories: true)
        try FileManager.default.createDirectory(at: created, withIntermediateDirectories: true)
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDownWithError() throws {
        app?.terminate()
        if let exports { try? FileManager.default.removeItem(at: exports) }
        if let created { try? FileManager.default.removeItem(at: created) }
    }

    // MARK: Helpers

    private func fixture(_ name: String) -> URL {
        Bundle(for: Self.self).url(forResource: name, withExtension: nil, subdirectory: "fixtures")!
    }

    private func launch(_ bundle: String, open files: [String] = [], documents: [String] = [], paths: [URL] = [], language: String = "en",
                        locale: String = "en_US", start: String? = nil, environment: [String: String] = [:]) {
        let store = XCUIApplication(bundleIdentifier: bundle)
        app = store.state == .notRunning && !Self.installed(bundle) ? XCUIApplication() : store
        for (key, value) in environment { app.launchEnvironment[key] = value }
        app.launchEnvironment["OFF42_UITEST_EXPORT_DIR"] = exports.path
        app.launchEnvironment["OFF42_UITEST_CREATE_DIR"] = created.path
        if !files.isEmpty || !paths.isEmpty {
            app.launchEnvironment["OFF42_UITEST_OPEN"] = (files.map { fixture($0).path } + paths.map(\.path)).joined(separator: "\n")
        }
        if !documents.isEmpty { app.launchEnvironment["OFF42_UITEST_DOCUMENTS"] = documents.map { fixture($0).path }.joined(separator: "\n") }
        if let start { app.launchEnvironment["OFF42_UITEST_START"] = start }
        app.launchArguments += ["-AppleLanguages", "(\(language))", "-AppleLocale", locale]
        app.launch()
    }

    /// Whether a store app is installed beside the test runner (XCUIApplication cannot tell before launching).
    private static func installed(_ bundle: String) -> Bool {
        ProcessInfo.processInfo.environment["OFF42_V2_STORE_APPS"]?.contains(bundle) ?? false
    }

    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    @discardableResult
    private func wait(_ identifier: String, timeout: TimeInterval = 30, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let found = element(identifier)
        XCTAssertTrue(found.waitForContent(identifier, timeout: timeout), "\(identifier) did not appear", file: file, line: line)
        return found
    }

    private func waitUntil(_ timeout: TimeInterval = 30, _ message: @autoclosure () -> String, _ condition: () -> Bool,
                           file: StaticString = #filePath, line: UInt = #line) {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if condition() { return }
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        }
        XCTFail(message(), file: file, line: line)
    }

    /// The one-time "slide to type" card covers the keyboard and its accessory bar on a fresh simulator.
    private func dismissKeyboardTips() {
        let next = app.buttons["Continue"]
        if next.waitForExistence(timeout: 2) { next.tap() }
    }

    /// The text field of the alert on screen (SwiftUI alerts do not carry a field's accessibility identifier).
    private func alertField() -> XCUIElement {
        let field = app.alerts.firstMatch.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 10), "no alert text field")
        return field
    }

    /// A button of the alert on screen: by identifier, or by its English title (SwiftUI alerts may drop identifiers).
    private func alertButton(_ id: String, _ title: String) -> XCUIElement {
        let alert = app.alerts.firstMatch
        XCTAssertTrue(alert.waitForExistence(timeout: 10), "no alert for \(id)")
        let byID = alert.buttons.matching(identifier: id).firstMatch
        return byID.exists ? byID : alert.buttons.matching(NSPredicate(format: "label == %@", title)).firstMatch
    }

    private func shot(_ name: String, settle: UInt32 = 1) {
        guard ProcessInfo.processInfo.environment["OFF42_UITEST_SKIP_GALLERY"] != "1" else { return }
        if settle > 0 { sleep(settle) }
        let image = XCUIScreen.main.screenshot()
        let attachment = XCTAttachment(screenshot: image)
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        guard let folder = ProcessInfo.processInfo.environment["OFF42_V2_SHOTS"] else { return }
        let style = app.windows.firstMatch.exists && UITraitCollection.current.userInterfaceStyle == .dark ? "dark" : "light"
        let suffix = ProcessInfo.processInfo.environment["OFF42_V2_STYLE"] ?? style
        try? image.pngRepresentation.write(to: URL(fileURLWithPath: folder).appendingPathComponent("\(name)-\(suffix).png"))
    }

    private func written(_ name: String) throws -> Data {
        let url = exports.appendingPathComponent(name)
        waitUntil(20, "\(name) was not saved") { FileManager.default.fileExists(atPath: url.path) }
        return try Data(contentsOf: url)
    }

    /// More → Save As… → the kit's Save As sheet (the same in every app): a format chip → Save.
    private func saveAs(_ format: String, document: Bool = true, shot name: String? = nil) {
        wait("save-menu").tap()
        wait("save-as").tap()
        wait("save-\(format)").tap()
        // The folder row names the folder the file is written to (the last one used).
        wait("save-folder")
        if let name { shot(name) }
        wait("save-confirm").tap()
    }

    private func snapshot(of data: Data, ext: String) throws -> [String: Any] {
        let session = try EditSession.open(bytes: data, ext: ext)
        let json = try session.snapshot(optionsJson: "")
        return try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
    }

    // MARK: DOC42

    /// Read → edit: typed text and a bold word reach the file; Undo takes the last step back; the "A" sheet applies
    /// a heading at once; Save As writes what is on screen.
    func testDocumentReadEditFormatAndUndo() throws {
        launch("cc.off42.doc42", open: ["sample.docx"])
        let page = wait("page-editor")
        wait("doc-edit")
        shot("DocRead", settle: 2)
        // Find in the kit search bar: the count of matches, steps, and the app bar back on close.
        wait("doc-find").tap()
        let find = wait("doc-find-field")
        find.typeText("engineers")
        waitUntil(5, "no match counted") { self.element("find-count").label.hasPrefix("1") && self.element("find-count").label.hasSuffix("1") }
        wait("find-next").tap()
        XCTAssertTrue(element("find-count").label.hasPrefix("1"), "one match does not wrap to itself")
        shot("DocFind")
        find.typeText("zzq")
        waitUntil(5, "a missing word is counted") { self.element("find-count").label.hasPrefix("0") }
        wait("search-close").tap()
        waitUntil(5, "the app bar did not come back") { self.element("doc-find").exists && !self.element("doc-find-field").exists }
        element("doc-edit").tap()
        waitUntil(10, "editing did not start") { self.element("doc-done").exists }
        dismissKeyboardTips()
        // The caret starts at the top of what is shown: type a new first sentence.
        page.typeText("Typed on the phone. ")
        wait("format-bold").tap()
        page.typeText("Bold")
        shot("DocEdit", settle: 2)
        wait("format-sheet").tap()
        wait("format-page")
        shot("DocFormatText")
        element("format-page").buttons.element(boundBy: 1).tap()
        shot("DocFormatPara")
        wait("format-close").tap()
        wait("insert-sheet").tap()
        wait("insert-table")
        shot("DocInsert")
        wait("insert-close").tap()
        wait("doc-done").tap()
        sleep(2)
        wait("save-menu").tap()
        wait("save-as")
        shot("DocMenu")
        app.tap()
        sleep(1)
        // ShareOut: the Send sheet (format chips, ZIP; hidden-data removal off with its reason) hands a file to the
        // system share sheet.
        wait("save-menu").tap()
        wait("share").tap()
        wait("send-pdf").tap()
        wait("send-zip").tap()
        XCTAssertFalse(element("send-clean").isEnabled, "Remove hidden data is offered without engine support")
        shot("ShareOut")
        wait("send-confirm").tap()
        let activity = app.otherElements.matching(identifier: "ActivityListView").firstMatch
        XCTAssertTrue(activity.waitForExistence(timeout: 20), "the system share sheet did not open")
        let closeShare = app.buttons.matching(NSPredicate(format: "label == 'Close'")).firstMatch
        if closeShare.waitForExistence(timeout: 2) && closeShare.isHittable { closeShare.tap() }
        if !activity.waitForNonExistence(timeout: 3) {
            // Drag the sheet by its header. The content area scrolls independently.
            let handle = activity.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.02))
            let bottom = app.coordinate(withNormalizedOffset: CGVector(dx: 0.5, dy: 0.98))
            handle.press(forDuration: 0.1, thenDragTo: bottom)
        }
        waitUntil(15, "the share sheet stayed open") { self.element("save-menu").isHittable || self.element("send-close").isHittable }
        if element("send-close").isHittable { element("send-close").tap() }
        waitUntil(10, "the Send sheet stayed open") { self.element("save-menu").isHittable }

        saveAs("docx", shot: "DocSaveAs")
        let saved = try snapshot(of: written("sample.docx"), ext: "docx")
        let blocks = try XCTUnwrap(saved["blocks"] as? [[String: Any]])
        let runs = blocks.compactMap { $0["runs"] as? [[String: Any]] }.flatMap { $0 }
        let text = runs.compactMap { $0["text"] as? String }.joined()
        XCTAssertTrue(text.contains("Typed on the phone. "), "typed text missing: \(text.prefix(200))")
        XCTAssertTrue(runs.contains { ($0["text"] as? String)?.contains("Bold") == true && $0["bold"] as? Bool == true }, "the bold word is not bold")

        // Undo: the last saved step (the typing) goes back. Saving onto the same name asks; Replace overwrites it.
        element("doc-edit").tap()
        wait("undo").tap()
        sleep(2)
        wait("doc-done").tap()
        saveAs("docx", document: true)
        shot("DocSaveReplace")
        alertButton("save-replace", "Replace").tap()
        sleep(2)
        XCTAssertFalse(FileManager.default.fileExists(atPath: exports.appendingPathComponent("sample 2.docx").path), "Replace kept both files")
        let undone = try snapshot(of: written("sample.docx"), ext: "docx")
        let undoneText = ((undone["blocks"] as? [[String: Any]]) ?? []).compactMap { $0["runs"] as? [[String: Any]] }.flatMap { $0 }
            .compactMap { $0["text"] as? String }.joined()
        XCTAssertFalse(undoneText.contains("Typed on the phone. Bold"), "Undo did not take the typing back")
    }

    /// The engine's document calls on the phone: a checklist box ticked by a tap, a link and superscript on a selected
    /// word, double line spacing, a comment, a table cell's text and a page break; the saved DOCX has every one.
    func testDocumentChecklistLinkCommentTableAndBreak() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("doc-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let html = "<p>Milk</p><p>Alpha beta gamma</p><table><tr><td>a</td><td>b</td></tr><tr><td>c</td><td>d</td></tr></table><p>End</p>"
        let docx = try documentConvert(bytes: Data(html.utf8), from: "html", to: "docx", dropPackageParts: false)
        let prepare = try documentSessionOpen(bytes: docx, ext: "docx")
        let first = try XCTUnwrap(((try snapshot(of: docx, ext: "docx"))["blocks"] as? [[String: Any]])?.first?["id"] as? NSNumber)
        _ = try prepare.apply(commandJson: #"{"command":"set_checklist","ids":[\#(first)],"on":true}"#)
        let url = folder.appendingPathComponent("list.docx")
        try prepare.save(ext: "docx", dropPackageParts: false).write(to: url)

        launch("cc.off42.doc42", paths: [url])
        let page = wait("page-editor")
        wait("doc-edit")
        sleep(2)
        let origin = page.coordinate(withNormalizedOffset: .zero)
        // The box of "Milk" at the start of the first line: a tap ticks it (also while reading).
        origin.withOffset(CGVector(dx: 30, dy: 34)).tap()
        shot("DocChecklist")
        wait("doc-edit").tap()
        waitUntil(10, "editing did not start") { self.element("doc-done").exists }
        dismissKeyboardTips()
        func selectAlpha() {
            origin.withOffset(CGVector(dx: 40, dy: 56)).doubleTap()
            sleep(1)
        }
        selectAlpha()
        wait("insert-sheet").tap()
        wait("insert-link").tap()
        let address = wait("link-address")
        address.tap()
        address.typeText("https://example.com")
        shot("DocLink")
        wait("link-apply").tap()
        sleep(1)
        wait("format-sheet").tap()
        wait("sheet-superscript").tap()
        element("format-page").buttons.element(boundBy: 1).tap()
        wait("para-line-2.0").tap()
        shot("DocSpacing")
        wait("format-close").tap()
        sleep(1)
        wait("insert-sheet").tap()
        wait("insert-comment").tap()
        let comment = wait("comment-new")
        comment.tap()
        comment.typeText("Check this")
        wait("comment-add").tap()
        waitUntil(10, "the comment is not listed") { self.element("comment-0").exists }
        shot("DocComments")
        wait("comments-close").tap()
        sleep(1)
        // The table: a tap on it puts the caret there; "+" then offers Edit Table.
        origin.withOffset(CGVector(dx: 120, dy: 112)).tap()
        sleep(1)
        wait("insert-sheet").tap()
        wait("insert-edit-table").tap()
        let cell = wait("table-cell-1-1")
        cell.tap()
        cell.typeText("X")
        shot("DocTable")
        wait("table-apply").tap()
        sleep(1)
        selectAlpha()
        wait("insert-sheet").tap()
        wait("insert-page-break").tap()
        sleep(2)
        wait("doc-done").tap()
        sleep(2)
        saveAs("docx")
        let data = try written("list.docx")
        let saved = try snapshot(of: data, ext: "docx")
        let blocks = try XCTUnwrap(saved["blocks"] as? [[String: Any]])
        XCTAssertEqual(blocks.first?["checked"] as? Bool, true, "the checklist box was not ticked")
        let runs = blocks.compactMap { $0["runs"] as? [[String: Any]] }.flatMap { $0 }
        XCTAssertTrue(runs.contains { $0["link"] as? String == "https://example.com" }, "no link: \(runs)")
        XCTAssertTrue(runs.contains { $0["position"] as? String == "superscript" }, "no superscript run")
        XCTAssertTrue(blocks.contains { (($0["spacing"] as? [String: Any])?["line"] as? NSNumber)?.doubleValue == 2 }, "no double spacing")
        XCTAssertTrue(blocks.contains { $0["pageBreakBefore"] as? Bool == true }, "no page break")
        let table = try XCTUnwrap(blocks.first { $0["type"] as? String == "table" })
        let cellText = ((((table["rows"] as? [[[String: Any]]])?[1][1])?["paragraphs"] as? [[String: Any]])?.first?["runs"] as? [[String: Any]])?
            .compactMap { $0["text"] as? String }.joined()
        XCTAssertEqual(cellText, "dX")
        let comments = try documentSessionOpen(bytes: data, ext: "docx").comments()
        XCTAssertEqual(comments.map(\.text), ["Check this"])
        XCTAssertEqual(comments.first?.quote, "Alpha")
    }

    /// Return splits the paragraph through the engine; the heading style from the "A" sheet is applied at once to the
    /// paragraph the cursor is in (after Return: the second half).
    func testDocumentReturnAndHeading() throws {
        launch("cc.off42.doc42", open: ["sample.docx"])
        let page = wait("page-editor")
        wait("doc-edit").tap()
        waitUntil(10, "editing did not start") { self.element("doc-done").exists }
        dismissKeyboardTips()
        page.typeText("New heading\n")
        wait("format-sheet").tap()
        wait("format-style").tap()
        wait("style-heading2").tap()
        sleep(1)
        wait("format-close").tap()
        wait("doc-done").tap()
        sleep(2)
        saveAs("docx", document: true)
        let saved = try snapshot(of: written("sample.docx"), ext: "docx")
        let blocks = try XCTUnwrap(saved["blocks"] as? [[String: Any]])
        func block(_ text: String) -> [String: Any]? {
            blocks.first { (($0["runs"] as? [[String: Any]]) ?? []).compactMap { $0["text"] as? String }.joined() == text }
        }
        XCTAssertNotNil(block("New heading"), "Return did not end the paragraph after the typed text")
        XCTAssertEqual(block("Quarterly notes")?["style"] as? String, "heading2", "the style did not reach the cursor's paragraph")

        // Saving onto the same name again: Keep both writes "sample 2.docx" and leaves the first file as it was.
        let first = try written("sample.docx")
        saveAs("docx", document: true)
        alertButton("save-keep-both", "Keep both").tap()
        let second = try written("sample 2.docx")
        XCTAssertEqual(try Data(contentsOf: exports.appendingPathComponent("sample.docx")), first, "Keep both changed the existing file")
        XCTAssertFalse(second.isEmpty, "the kept copy is empty")
    }

    // MARK: Markdown and text

    /// Markdown in the kit bars: Preview | Text, the contents sheet, typing in the source and Undo, saved; a text
    /// file's "Encoding and lines" sheet writes CRLF line endings.
    func testMarkdownAndText() throws {
        launch("cc.off42.doc42", open: ["sample.md"])
        wait("text-view")
        wait("markup-formatted")
        shot("MdRead", settle: 2)
        wait("text-contents").tap()
        let headings = app.descendants(matching: .any).matching(NSPredicate(format: "identifier MATCHES 'contents-[0-9]+'"))
        waitUntil(10, "the contents list the two headings") { headings.count == 2 }
        shot("MdToc")
        headings.element(boundBy: 1).tap()
        waitUntil(5, "the contents sheet stayed open") { !self.element("contents-close").exists }
        // The source: type a line, Undo takes it back, type again and save.
        app.segmentedControls.buttons.element(boundBy: 1).tap()
        let source = wait("markup-source")
        source.tap()
        dismissKeyboardTips()
        source.typeText("Typed line ")
        shot("MdSource")
        app.descendants(matching: .any).matching(identifier: "hide-keyboard").firstMatch.tapIfExists()
        saveAs("md", document: true)
        let saved = String(decoding: try written("sample.md"), as: UTF8.self)
        XCTAssertTrue(saved.contains("Typed line "), "typed text not saved: \(saved.prefix(200))")
        XCTAssertTrue(saved.contains("## Next steps"), "the source lost its headings")

        app.terminate()
        launch("cc.off42.doc42", open: ["sample.txt"])
        wait("text-find")
        shot("TxtPlain")
        wait("save-menu").tap()
        wait("text-encoding").tap()
        wait("line-end-crlf").tap()
        shot("TxtEncoding")
        wait("encoding-apply").tap()
        sleep(1)
        saveAs("txt", document: true)
        let text = try written("sample.txt")
        XCTAssertTrue(String(decoding: text, as: UTF8.self).contains("notes\r\n"), "CRLF line endings were not written")
    }

    /// MdCheck: a tap on a task box in the preview ticks it in the source (engine `markupSetTask`), the toast's Undo
    /// clears it again; TxtEncoding: a KOI8-R file read again as KOI8-R (engine `textDecode`) shows its Cyrillic text
    /// and is saved back in KOI8-R (engine `textEncode`).
    func testMarkdownTaskAndTextReencoding() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("tasks-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let tasks = folder.appendingPathComponent("tasks.md")
        try Data("- [ ] milk\n- [x] eggs\n".utf8).write(to: tasks)
        launch("cc.off42.doc42", paths: [tasks])
        let formatted = wait("markup-formatted")
        sleep(1)
        // The box is the first character of the first line (its indent depends on the list style): try along it.
        var toggled = false
        for x in stride(from: 18.0, through: 90.0, by: 6.0) where !toggled {
            formatted.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: 32)).tap()
            toggled = element("task-toast").waitForExistence(timeout: 1)
        }
        XCTAssertTrue(toggled, "no task box was found on the first line")
        shot("MdCheck")
        app.descendants(matching: .any).matching(identifier: "hide-keyboard").firstMatch.tapIfExists()
        saveAs("md", document: true)
        let saved = String(decoding: try written("tasks.md"), as: UTF8.self)
        XCTAssertEqual(saved, "- [x] milk\n- [x] eggs\n")
        try FileManager.default.removeItem(at: exports.appendingPathComponent("tasks.md"))
        // Undo in the toast (shown again by a second toggle) takes the tick back.
        let undoTask = element("task-toast-action")
        var again = false
        for x in stride(from: 18.0, through: 90.0, by: 6.0) where !again {
            formatted.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: x, dy: 32)).tap()
            again = undoTask.waitForExistence(timeout: 1)
        }
        XCTAssertTrue(again)
        // The action disappears after four seconds. Avoid a second lookup and wait.
        undoTask.tap()
        XCTAssertTrue(undoTask.waitForNonExistence(timeout: 5))
        app.descendants(matching: .any).matching(identifier: "hide-keyboard").firstMatch.tapIfExists()
        saveAs("md", document: true)
        XCTAssertEqual(String(decoding: try written("tasks.md"), as: UTF8.self), "- [x] milk\n- [x] eggs\n",
                       "Undo of the second toggle should restore the ticked state")

        app.terminate()
        // "Привет, мир" in KOI8-R.
        let koi8: [UInt8] = [0xF0, 0xD2, 0xC9, 0xD7, 0xC5, 0xD4, 0x2C, 0x20, 0xCD, 0xC9, 0xD2, 0x0A]
        let text = folder.appendingPathComponent("koi8.txt")
        try Data(koi8).write(to: text)
        launch("cc.off42.doc42", paths: [text])
        wait("text-find")
        wait("save-menu").tap()
        wait("text-encoding").tap()
        wait("encoding-koi8-r").tap()
        shot("TxtEncoding-reread")
        wait("encoding-apply").tap()
        let editor = app.textViews["code-editor"]
        waitUntil(10, "the KOI8-R text is not shown") { ((editor.value as? String) ?? "").contains("Привет, мир") }
        saveAs("txt", document: true)
        XCTAssertEqual(Array(try written("koi8.txt")), koi8, "the file was not written back in KOI8-R")
    }

    /// XlsCsv: a CSV opens as a table with the banner; "Save as XLSX" writes a workbook with the CSV's values.
    func testCsvBannerSavesXlsx() throws {
        launch("cc.off42.xls42", open: ["sample.csv"])
        wait("sheet-grid")
        wait("csv-save-xlsx")
        shot("XlsCsv")
        element("csv-save-xlsx").tap()
        waitUntil(10, "XLSX is not the chosen format") { self.element("save-xlsx").isSelected }
        wait("save-confirm").tap()
        let data = try written("sample.xlsx")
        XCTAssertEqual(Array(data.prefix(2)), [0x50, 0x4B], "the saved file is not an XLSX (ZIP) package")
    }

    // MARK: PDF42

    /// PdfRead in the kit app bar and PdfSearch in the kit search bar: matches counted, Next steps through them.
    func testPdfReadAndSearch() throws {
        launch("cc.off42.pdf42", open: ["sample.pdf"])
        wait("pdf-view")
        wait("pdf-page-label")
        shot("PdfRead", settle: 2)
        wait("pdf-find").tap()
        let field = wait("pdf-find-field")
        field.typeText("Box")
        waitUntil(10, "no PDF matches counted") { self.element("find-count").label.hasPrefix("1 ") }
        let total = Int(element("find-count").label.split(separator: " ").last ?? "") ?? 0
        XCTAssertGreaterThanOrEqual(total, 2, "Box occurs more than once in the fixture")
        wait("find-next").tap()
        waitUntil(5, "Next did not move to the second match") { self.element("find-count").label.hasPrefix("2 ") }
        shot("PdfSearch")
        wait("search-close").tap()
        waitUntil(5, "the app bar did not come back") { self.element("pdf-find").exists }
    }

    /// A scanned page's text layer (SCN42 `ScanPDF.drawText`: recognised lines in clear ink over the page picture) is
    /// found by the PDF search, so the engine's pdfSearch is not needed for scans.
    func testPdfSearchFindsAScanTextLayer() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("scan-find-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = folder.appendingPathComponent("receipt.pdf")
        let bounds = CGRect(x: 0, y: 0, width: 400, height: 500)
        let picture = UIGraphicsImageRenderer(size: bounds.size).image { context in
            UIColor(white: 0.93, alpha: 1).setFill()
            context.fill(bounds)
        }
        try UIGraphicsPDFRenderer(bounds: bounds).writePDF(to: url) { context in
            context.beginPage()
            picture.draw(in: bounds)
            for (i, line) in ["Receipt 2041", "Coffee beans 12.50", "Total 12.50"].enumerated() {
                NSAttributedString(string: line, attributes: [.font: UIFont.systemFont(ofSize: 18), .foregroundColor: UIColor.clear])
                    .draw(at: CGPoint(x: 40, y: 60 + CGFloat(i) * 40))
            }
        }
        launch("cc.off42.pdf42", paths: [url])
        wait("pdf-find").tap()
        wait("pdf-find-field").typeText("12.50")
        waitUntil(15, "the scan's text layer was not found") { self.element("find-count").label.hasPrefix("1 ") }
        let total = Int(element("find-count").label.split(separator: " ").last ?? "") ?? 0
        XCTAssertEqual(total, 2, element("find-count").label)
    }

    /// FlowPaper: a scanned page (picture plus recognised text layer) becomes an editable DOCX ("Edit as Document"),
    /// opened in the document editor; the new file has the scan's lines as paragraphs.
    func testFlowPaperScanBecomesAnEditableDocument() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("paper-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = folder.appendingPathComponent("contract.pdf")
        let bounds = CGRect(x: 0, y: 0, width: 400, height: 500)
        try UIGraphicsPDFRenderer(bounds: bounds).writePDF(to: url) { context in
            context.beginPage()
            UIColor(white: 0.95, alpha: 1).setFill()
            context.fill(bounds)
            for (i, line) in ["Supply contract 14", "The supplier delivers the goods"].enumerated() {
                NSAttributedString(string: line, attributes: [.font: UIFont.systemFont(ofSize: 16), .foregroundColor: UIColor.clear])
                    .draw(at: CGPoint(x: 40, y: 60 + CGFloat(i) * 36))
            }
        }
        // Opening a converted DOCX in place needs the document editor. Standalone PDF42 shares the file instead.
        launch("cc.off42.office", paths: [url])
        wait("save-menu").tap()
        wait("pdf-to-doc").tap()
        waitUntil(30, "no DOCX was created") {
            ((try? FileManager.default.contentsOfDirectory(atPath: self.created.path)) ?? []).contains { $0.hasSuffix(".docx") }
        }
        let name = try XCTUnwrap(FileManager.default.contentsOfDirectory(atPath: created.path).first { $0.hasSuffix(".docx") })
        let docx = try Data(contentsOf: created.appendingPathComponent(name))
        let html = try documentHtml(bytes: docx, from: "docx")
        XCTAssertTrue(html.contains("Supply contract 14") && html.contains("The supplier delivers the goods"), html)
        // The new document is open in the document editor.
        waitUntil(20, "the document did not open") { self.element("editor-back").exists && !self.element("pdf-find").exists }
        shot("FlowPaper", settle: 2)
    }

    /// SCN42 Edges: a page with a red frame along its edges is straightened to corners inside the frame (engine
    /// `imageEdit` perspective); the new page is the inside only, so its corner pixel is no longer red.
    func testScanEdgesStraightenAPage() throws {
        let url = created.appendingPathComponent("scan.pdf")
        let bounds = CGRect(x: 0, y: 0, width: 400, height: 500)
        try UIGraphicsPDFRenderer(bounds: bounds).writePDF(to: url) { context in
            context.beginPage()
            UIColor.red.setFill()
            context.fill(bounds)
            UIColor.white.setFill()
            context.fill(bounds.insetBy(dx: 20, dy: 25))
        }
        func corner(_ data: Data) throws -> (red: Int, green: Int) {
            let page = try XCTUnwrap(PDFDocument(data: data)?.page(at: 0))
            let image = try XCTUnwrap(page.thumbnail(of: CGSize(width: 200, height: 250), for: .mediaBox).cgImage)
            var pixel = [UInt8](repeating: 0, count: 4)
            let context = CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
                                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            // The pixel two in from the top left corner.
            context.draw(image, in: CGRect(x: -2, y: -CGFloat(image.height) + 3, width: CGFloat(image.width), height: CGFloat(image.height)))
            return (Int(pixel[0]), Int(pixel[1]))
        }
        let original = try Data(contentsOf: url)
        let before = try corner(original)
        XCTAssertTrue(before.red > 200 && before.green < 60, "the fixture corner is not red: \(before)")
        launch("cc.off42.pdf42", paths: [url])
        wait("save-menu").tap()
        wait("pdf-pages").tap()
        wait("pdf-page-0").tap()
        wait("pdf-pages-edges").tap()
        wait("edges-corner-0")
        shot("ScnEdges")
        wait("edges-apply").tap()
        waitUntil(10, "the Edges screen did not close") { !self.element("edges-corner-0").exists }
        waitUntil(20, "the straightened page was not saved in place") {
            guard let data = try? Data(contentsOf: url), data != original,
                  let pixel = try? corner(data) else { return false }
            return pixel.red > 200 && pixel.green > 200
        }
        wait("pdf-pages-close").tap()
        saveAs("pdf", document: false)
        let saved = try written("scan.pdf")
        let after = try corner(saved)
        XCTAssertTrue(after.red > 200 && after.green > 200, "the straightened page still shows the red frame: \(after)")
        XCTAssertEqual(PDFDocument(data: saved)?.pageCount, 1)
    }

    /// A two-page form: a text field "Name" and a check box "Agree" on page 1 (title "Application form"), and a
    /// second page "Second page". Written by hand so the test does not depend on another platform's fixtures.
    private func formPdf() throws -> URL {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R /AcroForm << /Fields [5 0 R 6 0 R] /DR << /Font << /Helv 9 0 R >> >> /DA (/Helv 12 Tf 0 g) >> >>",
            "<< /Type /Pages /Kids [3 0 R 4 0 R] /Count 2 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Annots [5 0 R 6 0 R] /Contents 7 0 R /Resources << /Font << /F1 9 0 R >> >> >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 612 792] /Contents 8 0 R /Resources << /Font << /F1 9 0 R >> >> >>",
            "<< /Type /Annot /Subtype /Widget /FT /Tx /T (Name) /V () /Rect [72 640 360 664] /P 3 0 R /F 4 /DA (/Helv 12 Tf 0 g) >>",
            "<< /Type /Annot /Subtype /Widget /FT /Btn /T (Agree) /V /Off /AS /Off /Rect [72 590 90 608] /P 3 0 R /F 4 /AP << /N << /Yes 10 0 R /Off 11 0 R >> >> >>",
            "STREAM:BT /F1 28 Tf 72 700 Td (Application form) Tj ET",
            "STREAM:BT /F1 28 Tf 72 700 Td (Second page) Tj ET",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
            "STREAM-XOBJECT:0 0 0 rg 3 3 12 12 re f",
            "STREAM-XOBJECT:",
        ]
        var pdf = "%PDF-1.7\n"
        var offsets: [Int] = []
        for (i, object) in objects.enumerated() {
            offsets.append(pdf.utf8.count)
            var body = object
            if object.hasPrefix("STREAM-XOBJECT:") {
                let content = String(object.dropFirst("STREAM-XOBJECT:".count))
                body = "<< /Type /XObject /Subtype /Form /BBox [0 0 18 18] /Length \(content.utf8.count) >>\nstream\n\(content)\nendstream"
            } else if object.hasPrefix("STREAM:") {
                let content = String(object.dropFirst("STREAM:".count))
                body = "<< /Length \(content.utf8.count) >>\nstream\n\(content)\nendstream"
            }
            pdf += "\(i + 1) 0 obj\n\(body)\nendobj\n"
        }
        let xref = pdf.utf8.count
        pdf += "xref\n0 \(objects.count + 1)\n0000000000 65535 f \n"
        for offset in offsets { pdf += String(format: "%010d 00000 n \n", offset) }
        pdf += "trailer\n<< /Size \(objects.count + 1) /Root 1 0 R >>\nstartxref\n\(xref)\n%%EOF\n"
        let url = created.appendingPathComponent("form.pdf")
        try Data(pdf.utf8).write(to: url)
        return url
    }

    /// PDF42 rest of the canvas on a real form: PdfFill (engine form fields, field by field, Done writes them),
    /// PdfMarkup (a word selected → Highlight), PdfPages (move, delete with confirmation, rotate), PdfSaveAs (remove
    /// hidden data, password); the saved file is checked through PDFKit after unlocking it.
    func testPdfFillMarkupPagesAndSaveAs() throws {
        let url = try formPdf()
        launch("cc.off42.pdf42", paths: [url])
        let view = wait("pdf-view")
        sleep(2)
        // PdfMarkup: a long press on the title selects a word; the context bar highlights it.
        let frame = view.frame
        let scale = frame.width / 612
        view.coordinate(withNormalizedOffset: .zero)
            .withOffset(CGVector(dx: (72 + 60) * scale, dy: 10 + (792 - 712) * scale)).press(forDuration: 1.2)
        wait("pdf-mark-highlight").tap()
        shot("PdfMarkup", settle: 2)
        waitUntil(15, "the highlight was not written") { self.element("undo").isEnabled }
        // PdfFill: the FAB, the field bar with its name, Next to the check box, Done.
        wait("pdf-fill").tap()
        waitUntil(10, "the first field is not Name") { self.element("pdf-fill-name").label == "Name" }
        dismissKeyboardTips()
        wait("pdf-fill-field").typeText("Ada Lovelace")
        shot("PdfFill")
        wait("pdf-fill-next").tap()
        waitUntil(5, "the second field is not Agree") { self.element("pdf-fill-name").label == "Agree" }
        wait("pdf-fill-check").tap()
        waitUntil(5, "Agree is not ticked") { self.element("pdf-fill-check").isSelected }
        wait("pdf-fill-done").tap()
        wait("pdf-fill")
        waitUntil(20, "the form values were not saved before page editing") {
            guard let data = try? Data(contentsOf: url), let page = PDFDocument(data: data)?.page(at: 0) else { return false }
            let name = page.annotations.first { $0.fieldName == "Name" }
            let agree = page.annotations.first { $0.fieldName == "Agree" }
            return name?.widgetStringValue == "Ada Lovelace" && agree?.buttonWidgetState == .onState
        }
        // PdfPages: page 2 moves first, is deleted after the confirmation, the remaining page is rotated.
        wait("save-menu").tap()
        wait("pdf-pages").tap()
        wait("pdf-page-1").tap()
        shot("PdfPages")
        wait("pdf-pages-earlier").tap()
        waitUntil(10, "page 2 did not move first") { self.element("pdf-page-0").isSelected }
        wait("pdf-pages-delete").tap()
        let confirm = app.buttons.matching(identifier: "pdf-pages-delete-confirm").firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5), "no delete confirmation")
        confirm.tap()
        waitUntil(10, "the page was not deleted") { !self.element("pdf-page-1").exists }
        wait("pdf-page-0").tap()
        wait("pdf-pages-rotate").tap()
        waitUntil(20, "the saved PDF should contain only the rotated form") {
            guard let data = try? Data(contentsOf: url), let pdf = PDFDocument(data: data) else { return false }
            return pdf.pageCount == 1 && pdf.page(at: 0)?.rotation == 90
        }
        wait("pdf-pages-close").tap()
        // PdfSaveAs: remove hidden data and a password.
        wait("save-menu").tap()
        wait("save-as").tap()
        wait("save-pdf").tap()
        wait("save-remove-hidden").tap()
        wait("save-password").tap()
        element("save-password").typeText("secret1")
        shot("PdfSaveAs")
        wait("save-confirm").tap()
        let data = try written("form.pdf")
        let document = try XCTUnwrap(PDFDocument(data: data))
        XCTAssertTrue(document.isEncrypted, "the password was not applied")
        XCTAssertTrue(document.unlock(withPassword: "secret1"))
        XCTAssertEqual(document.pageCount, 1)
        let page = try XCTUnwrap(document.page(at: 0))
        XCTAssertTrue(page.string?.contains("Application form") == true, page.string ?? "")
        XCTAssertEqual(page.rotation, 90)
        let name = page.annotations.first { $0.fieldName == "Name" }
        XCTAssertEqual(name?.widgetStringValue, "Ada Lovelace")
        let agree = page.annotations.first { $0.fieldName == "Agree" }
        XCTAssertEqual(agree?.buttonWidgetState, .onState)
        XCTAssertTrue(page.annotations.contains { $0.type == "Highlight" }, "no highlight saved: \(page.annotations.map { $0.type ?? "?" })")
    }

    // MARK: PPT42

    /// PptOverview → PptEdit: a title's text changed through PptText, a rectangle inserted, a slide added, notes
    /// written, a slide hidden in PptReorder; PptShow opens and steps; the saved PPTX has every change.
    func testPresentationEditSlidesAndShow() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("ppt-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let deck = try PresentationSession.blank(theme: "")
        _ = try deck.apply(commandJson: #"{"command":"edit_slide","slide":0,"title":"Plan"}"#, media: Data())
        _ = try deck.apply(commandJson: #"{"command":"add_slide","layout":"title-content","title":"Details","body":"One\nTwo"}"#, media: Data())
        let url = folder.appendingPathComponent("deck.pptx")
        try deck.save(ext: "pptx").write(to: url)

        launch("cc.off42.ppt42", paths: [url], environment: ["OFF42_UITEST_NO_ANIMATIONS": "1"])

        // Check immediately. waitForExistence sleeps before its first probe, even for
        // controls that are already visible after the previous action.
        func control(_ id: String, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
            let item = element(id)
            waitUntil(30, "\(id) did not become tappable", {
                item.exists && !item.frame.isEmpty && item.isHittable
            }, file: file, line: line)
            return item
        }

        wait("ppt-slide-1")
        shot("PptOverview")
        control("ppt-edit").tap()
        waitUntil(10, "editing did not start") { self.element("ppt-done").exists }
        control("ppt-object-0").tap()
        let editText = control("ppt-ctx-text")
        shot("PptEdit")
        editText.tap()
        let field = wait("ppt-text-field")
        waitUntil(5, "the text field is not focused") { field.value(forKey: "hasKeyboardFocus") as? Bool == true }
        field.typeText(" 2027")
        shot("PptText")
        control("ppt-text-apply").tap()
        waitUntil(10, "text sheet stayed open") { !field.exists }
        control("format-sheet").tap()
        control("ppt-format-bold").tap()
        shot("PptFormat")
        control("ppt-format-close").tap()
        control("ppt-tool-insert").tap()
        let rectangle = control("ppt-insert-rectangle")
        shot("PptInsert")
        rectangle.tap()
        waitUntil(10, "insert sheet stayed open") { !self.element("ppt-insert-rectangle").exists }
        control("ppt-tool-notes").tap()
        let notes = control("ppt-notes-field")
        notes.tap()
        notes.typeText("Say hello")
        control("ppt-notes-apply").tap()
        waitUntil(10, "notes sheet stayed open") { !notes.exists }
        control("ppt-strip-add").tap()
        waitUntil(10, "no third slide") { self.element("ppt-strip-2").exists }
        control("save-menu").tap()
        // The system menu exposes this action before its activation point is valid.
        wait("ppt-reorder").tap()
        control("ppt-reorder-1").tap()
        control("ppt-reorder-hide").tap()
        shot("PptReorder")
        control("ppt-reorder-close").tap()
        control("ppt-done").tap()
        control("ppt-play").tap()
        let show = wait("ppt-show")
        // The show turns the screen to landscape by itself (and back to portrait when it closes).
        waitUntil(10, "the show did not turn to landscape") { self.app.windows.firstMatch.frame.width > self.app.windows.firstMatch.frame.height }
        shot("PptShow")
        control("ppt-show-presenter").tap()
        let presenterNotes = wait("ppt-presenter-notes")
        XCTAssertEqual(presenterNotes.label, "Say hello")
        XCTAssertEqual(show.value as? String, "Slide 1 of 2")
        shot("PptPresenter")
        control("ppt-presenter-next").tap()
        XCTAssertTrue(show.exists)
        waitUntil(10, "Next did not skip the hidden slide") { show.value as? String == "Slide 2 of 2" }
        control("ppt-show-close").tap()
        waitUntil(10, "the editor did not turn back to portrait") { self.app.windows.firstMatch.frame.width < self.app.windows.firstMatch.frame.height }
        waitUntil(10, "show did not close") { !show.exists && self.element("save-menu").isHittable }
        saveAs("pptx", document: false)
        let saved = try PresentationSession.open(bytes: try written("deck.pptx"), ext: "pptx")
        let state = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(saved.state().utf8)) as? [String: Any])
        let slides = try XCTUnwrap(state["slides"] as? [[String: Any]])
        XCTAssertEqual(slides.count, 3)
        XCTAssertEqual(slides[0]["title"] as? String, "Plan 2027")
        XCTAssertEqual(slides[0]["notes"] as? String, "Say hello")
        XCTAssertEqual(slides[1]["hidden"] as? Bool, true)
        let objects = try XCTUnwrap((try JSONSerialization.jsonObject(with: Data(saved.slide(index: 0, optionsJson: #"{"objects":true}"#).utf8))
            as? [String: Any])?["objects"] as? [[String: Any]])
        XCTAssertTrue(objects.contains { ($0["kind"] as? String)?.lowercased().contains("rect") == true || $0["preset"] as? String == "rect" },
                      "no rectangle: \(objects.map { $0["kind"] ?? "" })")
        let title = try XCTUnwrap(objects.first { $0["text"] as? String == "Plan 2027" })
        let runs = ((title["paragraphs"] as? [[String: Any]])?.first?["runs"] as? [[String: Any]]) ?? []
        XCTAssertTrue(runs.allSatisfy { $0["bold"] as? Bool == true }, "the title is not bold: \(runs)")
    }


    /// RGBA pixels of an image (sRGB, 8 bits) with its size.
    private func pixels(_ data: Data) throws -> (bytes: [UInt8], width: Int, height: Int) {
        let image = try XCTUnwrap(UIImage(data: data)?.cgImage)
        let width = image.width, height = image.height
        var bytes = [UInt8](repeating: 0, count: width * height * 4)
        let context = CGContext(data: &bytes, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                space: CGColorSpace(name: CGColorSpace.sRGB)!, bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        return (bytes, width, height)
    }

    /// Drags on an element between two points given as fractions of its frame.
    private func drag(_ element: XCUIElement, from: CGVector, to: CGVector) {
        let start = element.coordinate(withNormalizedOffset: from), end = element.coordinate(withNormalizedOffset: to)
        start.press(forDuration: 0.2, thenDragTo: end)
    }

    // MARK: IMG42 provenance

    /// JPEG with extra APPn segments right after SOI.
    private func jpeg(_ base: Data, inserting segments: [(UInt8, Data)]) -> Data {
        var out = Data(base.prefix(2))
        for (marker, body) in segments {
            let length = body.count + 2
            out.append(contentsOf: [0xFF, marker, UInt8(length >> 8), UInt8(length & 0xFF)])
            out.append(body)
        }
        out.append(base.dropFirst(2))
        return out
    }

    /// PNG with a tEXt chunk after IHDR.
    private func png(_ base: Data, text keyword: String, _ value: String) -> Data {
        var crcTable = [UInt32](repeating: 0, count: 256)
        for n in 0..<256 {
            var c = UInt32(n)
            for _ in 0..<8 { c = c & 1 == 1 ? 0xEDB88320 ^ (c >> 1) : c >> 1 }
            crcTable[n] = c
        }
        func crc(_ data: Data) -> UInt32 {
            var c: UInt32 = 0xFFFFFFFF
            for b in data { c = crcTable[Int((c ^ UInt32(b)) & 0xFF)] ^ (c >> 8) }
            return c ^ 0xFFFFFFFF
        }
        let payload = Data("tEXt".utf8) + Data(keyword.utf8) + Data([0]) + Data(value.utf8)
        var chunk = Data()
        let length = UInt32(payload.count - 4)
        chunk.append(contentsOf: withUnsafeBytes(of: length.bigEndian, Array.init))
        chunk.append(payload)
        chunk.append(contentsOf: withUnsafeBytes(of: crc(payload).bigEndian, Array.init))
        let ihdrEnd = 8 + 8 + 13 + 4
        return base.prefix(ihdrEnd) + chunk + base.dropFirst(ihdrEnd)
    }

    private func plainPicture() -> UIImage {
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        return UIGraphicsImageRenderer(size: CGSize(width: 320, height: 240), format: format).image { context in
            UIColor(red: 0.2, green: 0.5, blue: 0.8, alpha: 1).setFill()
            context.fill(CGRect(x: 0, y: 0, width: 320, height: 240))
            UIColor.white.setFill()
            context.fill(CGRect(x: 60, y: 60, width: 200, height: 120))
        }
    }

    /// IMG42 provenance (ImgView badge, ImgInfo → Provenance): an AI-generated C2PA file (intact: on iOS the
    /// signature is "not verified" with the engine's reason), the same file with one changed pixel byte ("changed
    /// after signing", the AI declaration kept), IPTC-only XMP, a Stable Diffusion PNG (prompt collapsed, then shown),
    /// camera EXIF and a file without metadata (no badge; Info says there is no provenance information).
    func testImageProvenanceBadgeInfoAndSignature() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("prov-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let signed = try Data(contentsOf: try XCTUnwrap(Bundle(for: Self.self).url(forResource: "c2pa-ai-es256.jpg", withExtension: nil, subdirectory: "provenance")))
        var tampered = signed
        tampered[tampered.count - 6] ^= 0x01
        let base = try XCTUnwrap(plainPicture().jpegData(compressionQuality: 0.9))
        let xmp = "<?xpacket begin=\"\u{feff}\" id=\"W5M0MpCehiHzreSzNTczkc9d\"?><x:xmpmeta xmlns:x=\"adobe:ns:meta/\"><rdf:RDF xmlns:rdf=\"http://www.w3.org/1999/02/22-rdf-syntax-ns#\">"
            + "<rdf:Description rdf:about=\"\" xmlns:Iptc4xmpExt=\"http://iptc.org/std/Iptc4xmpExt/2008-02-29/\" xmlns:xmp=\"http://ns.adobe.com/xap/1.0/\" xmlns:photoshop=\"http://ns.adobe.com/photoshop/1.0/\" "
            + "Iptc4xmpExt:DigitalSourceType=\"http://cv.iptc.org/newscodes/digitalsourcetype/trainedAlgorithmicMedia\" xmp:CreatorTool=\"Example Image Model\" "
            + "xmp:CreateDate=\"2026-10-02T08:00:00Z\" photoshop:Credit=\"Made with Example AI\"/></rdf:RDF></x:xmpmeta><?xpacket end=\"w\"?>"
        let iptc = jpeg(base, inserting: [(0xE1, Data("http://ns.adobe.com/xap/1.0/\0".utf8) + Data(xmp.utf8))])
        let parameters = "a lighthouse at dusk, oil painting\nNegative prompt: blurry, lowres\nSteps: 30, Sampler: DPM++ 2M, Schedule type: Karras, CFG scale: 7, Seed: 1234567890, Size: 512x768, Model: v1-5-pruned-emaonly"
        let sd = png(try XCTUnwrap(plainPicture().pngData()), text: "parameters", parameters)
        let camera = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(camera, "public.jpeg" as CFString, 1, nil))
        CGImageDestinationAddImage(destination, try XCTUnwrap(plainPicture().cgImage), [
            kCGImagePropertyTIFFDictionary: [kCGImagePropertyTIFFMake: "Canon", kCGImagePropertyTIFFModel: "Canon EOS R6"],
            kCGImagePropertyExifDictionary: [kCGImagePropertyExifExposureTime: 0.004, kCGImagePropertyExifFNumber: 2.8,
                                             kCGImagePropertyExifDateTimeOriginal: "2026:05:01 09:30:00"],
        ] as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let none = try XCTUnwrap(plainPicture().pngData())

        // The engine first (the same call the app makes).
        let ai = imageProvenance(bytes: signed)
        XCTAssertEqual(ai.verdict, .aiGenerated)
        XCTAssertEqual(ai.signature, .unverified, "iOS has no signature check: an intact signed file is unverified")
        XCTAssertFalse(ai.signatureDetail.isEmpty, "the engine gives no reason for 'not verified'")
        XCTAssertEqual(imageProvenance(bytes: tampered).signature, .invalid)
        XCTAssertEqual(imageProvenance(bytes: iptc).verdict, .aiGenerated)
        XCTAssertEqual(imageProvenance(bytes: sd).prompt, "a lighthouse at dusk, oil painting")
        XCTAssertEqual(imageProvenance(bytes: camera as Data).verdict, .cameraCapture, "\(imageProvenance(bytes: camera as Data))")
        XCTAssertEqual(imageProvenance(bytes: none).verdict, .unknown)
        // What an edit that writes the picture again does to the credentials (reported, not asserted).
        if let rotated = try? imageOutput(bytes: signed, action: "rotate", format: "jpeg") {
            let after = imageProvenance(bytes: rotated)
            XCTContext.runActivity(named: "PROVENANCE-AFTER-ROTATE verdict=\(after.verdict) signature=\(after.signature) detail=\(after.signatureDetail)") { _ in }
        }
        if let stripped = try? imageStripLocation(bytes: signed) {
            XCTContext.runActivity(named: "PROVENANCE-AFTER-STRIP same=\(stripped == signed) signature=\(imageProvenance(bytes: stripped).signature)") { _ in }
        }

        func open(_ name: String, _ bytes: Data) throws {
            let url = folder.appendingPathComponent(name)
            try bytes.write(to: url)
            if app != nil { app.terminate() }
            launch("cc.off42.img42", paths: [url])
            wait("image-preview")
        }
        func value(_ id: String) -> String { (wait(id).value as? String) ?? "" }

        // AI-generated C2PA, intact.
        try open("lighthouse.jpg", signed)
        let badge = wait("provenance-badge")
        XCTAssertEqual(badge.label, "AI-generated · Example Imaging AI")
        shot("ImgProvenance")
        badge.tap()
        wait("prov-section")
        XCTAssertEqual(value("prov-verdict"), "AI-generated (C2PA)")
        XCTAssertEqual(value("prov-generator"), "Example Imaging AI 2.1 · ExampleDiffusion 3.0")
        XCTAssertEqual(value("prov-organisation"), "Example Imaging AI")
        XCTAssertEqual(value("prov-signer"), "Example Imaging AI Signer · OFF42 Test Root")
        XCTAssertEqual(value("prov-title"), "Lighthouse at dusk")
        XCTAssertTrue(value("prov-actions").hasPrefix("created"), value("prov-actions"))
        XCTAssertEqual(value("prov-signature"), "Signature not verified — " + ai.signatureDetail)
        wait("prov-footnote")
        shot("ImgProvenanceInfo")
        wait("prov-all-fields").tap()
        wait("prov-field-c2pa.signer")
        wait("info-close").tap()

        // One pixel byte changed after signing.
        try open("lighthouse-changed.jpg", tampered)
        XCTAssertEqual(wait("provenance-badge").label, "Changed after signing · AI-generated")
        shot("ImgProvenanceChanged")
        element("provenance-badge").tap()
        XCTAssertTrue(value("prov-signature").hasPrefix("Signature does not match — "), value("prov-signature"))
        wait("info-close").tap()

        // IPTC/XMP only (no credentials: no signature row).
        try open("iptc.jpg", iptc)
        XCTAssertEqual(wait("provenance-badge").label, "AI-generated · Made with Example AI")
        element("provenance-badge").tap()
        XCTAssertEqual(value("prov-verdict"), "AI-generated (IPTC/XMP)")
        XCTAssertFalse(element("prov-signature").exists, "a signature row without credentials")
        wait("info-close").tap()

        // Stable Diffusion PNG: the prompt is collapsed, then shown with negative prompt, seed and sampler.
        try open("sd.png", sd)
        XCTAssertEqual(wait("provenance-badge").label, "AI-generated · Stable Diffusion WebUI")
        element("provenance-badge").tap()
        XCTAssertFalse(element("prov-prompt").exists, "the prompt is not collapsed")
        wait("prov-prompt-toggle").tap()
        XCTAssertEqual(wait("prov-prompt").label, "a lighthouse at dusk, oil painting")
        XCTAssertEqual(value("prov-negative"), "blurry, lowres")
        XCTAssertEqual(value("prov-seed"), "1234567890")
        XCTAssertEqual(value("prov-sampler"), "DPM++ 2M (Karras)")
        wait("prov-prompt-copy").tap()
        shot("ImgProvenancePrompt")
        wait("info-close").tap()

        // Camera EXIF.
        try open("camera.jpg", camera as Data)
        XCTAssertEqual(wait("provenance-badge").label, "Camera capture · Canon EOS R6")
        element("provenance-badge").tap()
        XCTAssertEqual(value("prov-verdict"), "Camera capture (EXIF)")
        wait("info-close").tap()

        // No metadata: no badge, and Info never says "not AI".
        try open("plain.png", none)
        sleep(2)
        XCTAssertFalse(element("provenance-badge").exists, "a badge on a file without provenance")
        wait("image-info").tap()
        wait("prov-none")
        wait("prov-footnote")
        wait("info-close").tap()
    }

    /// IMG42 provenance in the iPad wide frame: the badge in the status bar opens the inspector, whose Provenance
    /// section shows the signer and the signature state ("not verified" with the engine's reason on iOS).
    func testTabletImageProvenance() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("the wide frame needs an iPad") }
        XCUIDevice.shared.orientation = .landscapeLeft
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("prov-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let signed = try Data(contentsOf: try XCTUnwrap(Bundle(for: Self.self).url(forResource: "c2pa-ai-es256.jpg", withExtension: nil, subdirectory: "provenance")))
        let url = folder.appendingPathComponent("lighthouse.jpg")
        try signed.write(to: url)
        launch("cc.off42.img42", paths: [url])
        let badge = wait("provenance-badge")
        XCTAssertEqual(badge.label, "AI-generated · Example Imaging AI")
        badge.tap()
        let signature = wait("prov-signature")
        XCTAssertEqual(signature.value as? String, "Signature not verified — " + imageProvenance(bytes: signed).signatureDetail)
        XCTAssertEqual(element("prov-signer").value as? String, "Example Imaging AI Signer · OFF42 Test Root")
        shot("TabImgProvenance", settle: 2)
    }

    // MARK: Flows

    /// FlowPhoto (ImgMarkup): a box, an arrow, a text and a blur drawn with a finger are written into the picture by
    /// the engine (`imageAnnotate`): the saved PNG has the red outline and text, and the blurred checkerboard has lost
    /// its contrast; Undo of the markup screen removes the last shape before Done.
    func testFlowPhotoMarkupArrowBoxTextAndBlur() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("markup-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = folder.appendingPathComponent("street.png")
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.preferredRange = .standard
        // White picture; the right half is a fine black-and-white checkerboard (the blur target).
        let png = UIGraphicsImageRenderer(size: CGSize(width: 800, height: 600), format: format).pngData { context in
            UIColor.white.setFill()
            context.fill(CGRect(x: 0, y: 0, width: 800, height: 600))
            UIColor.black.setFill()
            for y in stride(from: 0, to: 600, by: 8) {
                for x in stride(from: 400, to: 800, by: 8) where (x / 8 + y / 8) % 2 == 0 { context.fill(CGRect(x: x, y: y, width: 8, height: 8)) }
            }
        }
        try png.write(to: url)
        func contrast(_ p: (bytes: [UInt8], width: Int, height: Int), x: Range<Int>, y: Range<Int>) -> Double {
            var values: [Double] = []
            for row in y { for column in x { values.append(Double(p.bytes[(row * p.width + column) * 4])) } }
            let mean = values.reduce(0, +) / Double(values.count)
            return sqrt(values.map { ($0 - mean) * ($0 - mean) }.reduce(0, +) / Double(values.count))
        }
        let before = try pixels(png)
        let checker = contrast(before, x: 560..<640, y: 260..<340)
        XCTAssertGreaterThan(checker, 100, "the fixture has no checkerboard")
        launch("cc.off42.img42", paths: [url])
        wait("image-markup").tap()
        let canvas = wait("markup-canvas")
        sleep(1)
        // The picture is fitted (aspect) into the canvas: address it in its own pixels (800 × 600).
        let box = canvas.frame
        let scale = min(box.width / 800, box.height / 600)
        let fitted = CGRect(x: (box.width - 800 * scale) / 2, y: (box.height - 600 * scale) / 2, width: 800 * scale, height: 600 * scale)
        func at(_ x: CGFloat, _ y: CGFloat) -> XCUICoordinate {
            canvas.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: fitted.minX + x * scale, dy: fitted.minY + y * scale))
        }
        func stroke(_ a: (CGFloat, CGFloat), _ b: (CGFloat, CGFloat)) { at(a.0, a.1).press(forDuration: 0.2, thenDragTo: at(b.0, b.1)) }
        wait("markup-box").tap()
        stroke((60, 60), (320, 270))
        wait("markup-arrow").tap()
        stroke((80, 500), (280, 360))
        wait("markup-blur").tap()
        stroke((480, 180), (720, 420))
        // A stray box, then Undo takes it away.
        wait("markup-box").tap()
        stroke((40, 540), (160, 585))
        wait("markup-undo").tap()
        wait("markup-text").tap()
        at(80, 330).tap()
        let field = alertField()
        field.typeText("Exit")
        alertButton("markup-text-done", "Done").tap()
        shot("ImgMarkup")
        wait("markup-done").tap()
        waitUntil(15, "the markup did not reach the file") { self.element("undo").isEnabled }
        sleep(1)
        saveAs("png", document: false)
        let after = try pixels(try written("street.png"))
        func isRed(_ x: Int, _ y: Int) -> Bool {
            let i = (y * after.width + x) * 4
            return after.bytes[i] > 180 && after.bytes[i + 1] < 90 && after.bytes[i + 2] < 90
        }
        // The box outline crosses the line y = 150 somewhere in x 40…340; the stray box (y ≈ 560) was undone.
        XCTAssertTrue((40..<340).contains { x in (100..<280).contains { y in isRed(x, y) } }, "no red box outline")
        XCTAssertFalse((60..<140).contains { x in (534..<546).contains { y in isRed(x, y) } }, "the undone box was drawn")
        var redPixels = 0
        for y in stride(from: 0, to: after.height, by: 2) { for x in stride(from: 0, to: 400, by: 2) where isRed(x, y) { redPixels += 1 } }
        XCTAssertGreaterThan(redPixels, 300, "too little red: box, arrow and text")
        let blurred = contrast(after, x: 560..<640, y: 260..<340)
        XCTAssertLessThan(blurred, checker * 0.5, "the checkerboard was not blurred (\(blurred) vs \(checker))")
    }

    /// FlowReceipt (ScnReceipt): the text layer of a scanned receipt gives merchant, date and total; after the check
    /// they are added as a new row of Expenses.xlsx (created with a header row), which opens in the spreadsheet editor;
    /// a second receipt goes into the next row.
    func testFlowReceiptAddsARowToExpenses() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("receipt-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        func receipt(_ name: String, _ lines: [String]) throws -> URL {
            let url = folder.appendingPathComponent(name)
            let bounds = CGRect(x: 0, y: 0, width: 300, height: 420)
            try UIGraphicsPDFRenderer(bounds: bounds).writePDF(to: url) { context in
                context.beginPage()
                UIColor(white: 0.96, alpha: 1).setFill()
                context.fill(bounds)
                for (i, line) in lines.enumerated() {
                    NSAttributedString(string: line, attributes: [.font: UIFont.systemFont(ofSize: 14), .foregroundColor: UIColor.clear])
                        .draw(at: CGPoint(x: 24, y: 30 + CGFloat(i) * 26))
                }
            }
            return url
        }
        let first = try receipt("coffee.pdf", ["Receipt", "Corner Coffee House", "12.03.2026 08:41", "Latte 4.20", "Croissant 3.10", "TOTAL 7.30"])
        let second = try receipt("books.pdf", ["Book Nook", "2026-03-14", "Novel 18.90", "Card 0.00", "Sum 18.90"])
        for (index, expected) in [("Corner Coffee House", "12.03.2026", "7.30"), ("Book Nook", "2026-03-14", "18.90")].enumerated() {
            // Each receipt is opened on its own; Expenses.xlsx stays in the same folder between the two.
            if index == 1 { app.terminate() }
            // Opening the workbook in place needs the spreadsheet editor. Standalone PDF42 shares the file instead.
            launch("cc.off42.office", paths: [index == 0 ? first : second])
            wait("pdf-find")
            wait("save-menu").tap()
            wait("pdf-receipt").tap()
            XCTAssertEqual(wait("receipt-merchant").value as? String, expected.0)
            XCTAssertEqual(wait("receipt-date").value as? String, expected.1)
            XCTAssertEqual(wait("receipt-total").value as? String, expected.2)
            if index == 0 { shot("ScnReceipt") }
            wait("receipt-add").tap()
            waitUntil(20, "Expenses did not open") { self.element("cell-address").exists }
        }
        let book = try Data(contentsOf: created.appendingPathComponent("Expenses.xlsx"))
        func cell(_ address: String) throws -> String { try officeRead(bytes: book, ext: "xlsx", index: 0, address: address).text }
        XCTAssertEqual(try [cell("A1"), cell("B1"), cell("C1")], ["Date", "Merchant", "Total"])
        XCTAssertEqual(try [cell("A2"), cell("B2"), cell("C2")], ["12.03.2026", "Corner Coffee House", "7.30"])
        XCTAssertEqual(try [cell("A3"), cell("B3"), cell("C3")], ["2026-03-14", "Book Nook", "18.90"])
        shot("FlowReceipt")
    }

    /// The live width switch (test hook OFF42_UITEST_WIDTH_FILE flips the horizontal size class at run time, as a
    /// Split View resize does): a document typed into on the phone screen turns into TabDoc with the same text, is
    /// edited there (bold from the wide bar), turns back to the phone screen, and the saved file has both edits.
    func testLiveWidthSwitchKeepsTheDocumentAndItsEdits() throws {
        // The app reads the width class from this file (OFF42_UITEST_WIDTH_FILE) a few times a second.
        let widthFile = exports.appendingPathComponent("width.txt")
        func setWidth(_ value: String) throws { try value.write(to: widthFile, atomically: true, encoding: .utf8) }
        try setWidth("compact")
        launch("cc.off42.doc42", open: ["sample.docx"],
               environment: ["OFF42_UITEST_WIDTH_TOGGLE": "1", "OFF42_UITEST_WIDTH_FILE": widthFile.path])
        let toggle = wait("debug-width-toggle")
        XCTAssertEqual(toggle.value as? String, "compact")
        wait("doc-edit").tap()
        let page = wait("page-editor")
        dismissKeyboardTips()
        page.typeText("Width ")
        // Regular width: the wide frame (bar tools, inspector) shows the same document with the typed text.
        try setWidth("regular")
        waitUntil(10, "the width did not change") { toggle.value as? String == "regular" }
        wait("editor-toolbar")
        // A phone is too narrow for the side panels: they start closed and the inspector opens from the bar.
        XCTAssertFalse(element("inspector").exists, "the inspector covers the page on a narrow screen")
        waitUntil(10, "the typed text was lost") { (self.element("page-editor").value as? String)?.contains("Width") == true }
        shot("WidthRegular")
        // Bold from the inspector's Text tab (the phone's format sheet contents) at the caret; typing continues in the
        // same text view.
        wait("inspector-toggle").tap()
        wait("inspector")
        wait("sheet-bold").tap()
        wait("inspector-toggle").tap()
        waitUntil(5, "the inspector did not close") { !self.element("inspector").exists }
        let wide = element("page-editor")
        waitUntil(10, "the wide page has no keyboard focus") { wide.value(forKey: "hasKeyboardFocus") as? Bool == true }
        wide.typeText("Wide")
        sleep(2)
        // Back to compact: the phone screen, the text still there.
        try setWidth("compact")
        waitUntil(10, "the width did not change back") { toggle.value as? String == "compact" }
        waitUntil(10, "the phone bar is missing") { !self.element("editor-toolbar").exists }
        waitUntil(10, "the phone page lost the text: \((self.element("page-editor").value as? String)?.prefix(80) ?? "") \(self.app.textViews.allElementsBoundByIndex.map { "\($0.identifier)=\(String(describing: $0.value).prefix(40))" })") {
            (self.element("page-editor").value as? String)?.contains("Width Wide") == true
        }
        saveAs("docx", document: true)
        let saved = try written("sample.docx")
        let snapshot = try snapshot(of: saved, ext: "docx")
        let blocks = try XCTUnwrap(snapshot["blocks"] as? [[String: Any]])
        let runs = blocks.flatMap { ($0["runs"] as? [[String: Any]]) ?? [] }
        let text = runs.compactMap { $0["text"] as? String }.joined()
        XCTAssertTrue(text.contains("Width Wide"), "the text typed at both widths is not in the file: \(text.prefix(200))")
        XCTAssertTrue(runs.contains { ($0["text"] as? String)?.contains("Wide") == true && $0["bold"] as? Bool == true },
                      "the bold set from the inspector is not in the file")
        XCTAssertFalse(runs.contains { ($0["text"] as? String)?.contains("Width") == true && $0["bold"] as? Bool == true },
                       "the text typed before the bold became bold")
    }

    // MARK: Tablet (regular width)

    /// TabHome/TabDoc/TabXls/TabPpt: on an iPad at full screen (regular width) the files and the open documents use the
    /// wide frame: sidebar, tools in the bar, inspector on the right and the status bar.
    func testTabletWideFrames() throws {
        guard UIDevice.current.userInterfaceIdiom == .pad else { throw XCTSkip("the wide frame needs an iPad") }
        XCUIDevice.shared.orientation = .landscapeLeft
        launch("cc.off42.doc42", documents: ["sample.docx", "sample.odt", "sample.md", "sample.txt", "sample.rtf"])
        // The places are a docked sidebar (no hamburger drawer needed), the files are cards beside it.
        XCTAssertTrue(wait("drawer-recent").isHittable, "the places are not docked on the left")
        wait("drawer-device").tap()
        waitUntil(20, "no file cards") {
            self.app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'local-'")).count >= 3
        }
        XCTAssertTrue(element("drawer-device").isHittable, "the docked places closed after a choice")
        shot("TabHome", settle: 2)
        app.terminate()
        try tabletDocument()
        try tabletWorkbook()
        try tabletDeck()
    }

    /// TabDoc: tools in the bar (bold at the caret), the inspector's Text / Paragraph / Document tabs (centre from the
    /// Paragraph tab); the saved DOCX has both.
    private func tabletDocument() throws {
        launch("cc.off42.doc42", open: ["sample.docx"])
        wait("editor-toolbar")
        wait("inspector")
        let page = wait("page-editor")
        waitUntil(10, "the page has no keyboard focus") { page.value(forKey: "hasKeyboardFocus") as? Bool == true }
        wait("tab-bold").tap()
        page.typeText("Tablet ")
        let tabs = wait("inspector-tab")
        tabs.buttons.element(boundBy: 1).tap()
        wait("align-center").tap()
        tabs.buttons.element(boundBy: 2).tap()
        waitUntil(5, "the Document tab is empty") { self.app.staticTexts["Pages"].exists || self.app.staticTexts["Words"].exists }
        tabs.buttons.element(boundBy: 0).tap()
        wait("sheet-bold")
        shot("TabDoc", settle: 2)
        saveAs("docx")
        let saved = try snapshot(of: written("sample.docx"), ext: "docx")
        let blocks = try XCTUnwrap(saved["blocks"] as? [[String: Any]])
        let runs = blocks.compactMap { $0["runs"] as? [[String: Any]] }.flatMap { $0 }
        XCTAssertTrue(runs.contains { ($0["text"] as? String)?.contains("Tablet") == true && $0["bold"] as? Bool == true }, "no bold text from the bar")
        let typed = try XCTUnwrap(blocks.first { (($0["runs"] as? [[String: Any]]) ?? []).contains { ($0["text"] as? String)?.contains("Tablet") == true } })
        XCTAssertEqual(typed["align"] as? String, "center", "the Paragraph tab did not centre the paragraph: \(typed)")
        app.terminate()
    }

    /// TabXls: Number / Cell / Sheet inspector tabs with the phone sheet's contents; B2 gets Percent from the Number
    /// tab and italic from the Cell tab; the Sheet tab names the sheet.
    private func tabletWorkbook() throws {
        launch("cc.off42.xls42", open: ["sample.xlsx"])
        wait("editor-toolbar")
        let b2 = wait("cell-1-1")
        b2.tap()
        waitUntil(5, "B2 not selected") { self.element("cell-address").label == "B2" }
        let tabs = wait("cell-tab")
        tabs.buttons.element(boundBy: 0).tap()
        wait("number-percent").tap()
        tabs.buttons.element(boundBy: 1).tap()
        wait("cell-italic").tap()
        XCTAssertFalse(element("number-percent").exists, "the Cell tab shows the Number contents")
        tabs.buttons.element(boundBy: 2).tap()
        XCTAssertEqual(wait("inspector-sheet-name").label, "Sheet1")
        tabs.buttons.element(boundBy: 0).tap()
        shot("TabXls", settle: 2)
        saveAs("xlsx")
        let format = try spreadsheetCellFormat(bytes: try written("sample.xlsx"), ext: "xlsx", sheet: 0, address: "B2")
        XCTAssertTrue(format.numberFormat.contains("%"), "B2 is not a percentage: \(format.numberFormat)")
        XCTAssertTrue(format.italic, "B2 is not italic")
        app.terminate()
    }

    /// TabPpt: slides down the left, notes under the slide, Play in the bar; a text box from the bar is added to the
    /// chosen slide in the saved deck.
    private func tabletDeck() throws {
        let fixtureDeck = try PresentationSession.open(bytes: try Data(contentsOf: fixture("sample.pptx")), ext: "pptx")
        func objectCount(_ deck: PresentationSession, _ index: UInt32) throws -> Int {
            let json = try deck.slide(index: index, optionsJson: #"{"objects":true}"#)
            return ((try JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])?["objects"] as? [Any])?.count ?? 0
        }
        let before = try objectCount(fixtureDeck, 1)
        launch("cc.off42.ppt42", open: ["sample.pptx"])
        wait("editor-toolbar")
        waitUntil(10, "slide 1 notes are not under the slide") { (self.element("ppt-notes-panel").value as? String) == "Thank the team." }
        wait("tab-slide-1").tap()
        waitUntil(5, "slide 2 is not chosen") { self.element("tab-slide-1").isSelected }
        wait("tab-text").tap()
        waitUntil(10, "no text box on the slide") { self.element("ppt-object-\(before)").exists }
        let tabs = wait("ppt-inspector-tab")
        tabs.buttons.element(boundBy: 1).tap()
        wait("ppt-format-bold")
        shot("TabPpt", settle: 2)
        wait("tab-play").tap()
        wait("ppt-show")
        wait("ppt-show-close").tap()
        waitUntil(10, "the show did not close") { !self.element("ppt-show").exists }
        sleep(1)
        saveAs("pptx")
        let saved = try PresentationSession.open(bytes: try written("sample.pptx"), ext: "pptx")
        XCTAssertEqual(try objectCount(saved, 1), before + 1, "the text box from the bar is not on slide 2")
        app.terminate()
    }

    // MARK: LBL42

    /// LblSheet/LblData/LblBarcode/LblEdit/LblPrinters: EAN-13 codes on a custom 70×37 mm label pass the engine's check
    /// and are drawn (the saved sheet has bars); a 20 mm label shows the engine's problem instead of a sheet; a roll
    /// printer file (ZPL) is written after the check.
    func testLabelsEanCheckDataAndRollPrinter() throws {
        launch("cc.off42.lbl42", start: "labels/labelSheet")
        wait("sheet-status", timeout: 40)
        wait("label-stock").tap()
        wait("label-stock-custom").tap()
        shot("LblSheet")
        wait("label-stock-close").tap()
        wait("label-data").tap()
        let lines = wait("label-lines")
        lines.tap()
        lines.press(forDuration: 1.2)
        if app.menuItems["Select All"].waitForExistence(timeout: 3) { app.menuItems["Select All"].tap() }
        lines.typeText("Lamp | 4006381333931\nCable | 5901234123457")
        shot("LblData")
        wait("label-data-close").tap()
        wait("label-code").tap()
        wait("label-code-type-ean13").tap()
        waitUntil(10, "the codes are not listed") { self.element("label-code-row-1").exists }
        shot("LblBarcode")
        wait("label-code-close").tap()
        waitUntil(40, "the EAN-13 sheet was not drawn") { self.element("sheet-preview").exists }
        XCTAssertFalse(element("label-problem").exists, "the engine refused EAN-13 on a 70 mm label: \(element("label-problem").label)")
        shot("LblPrint")
        wait("label-edit").tap()
        wait("label-card")
        wait("label-row-next").tap()
        waitUntil(10, "the row stepper did not move") { self.element("label-row").label.contains("Cable") }
        shot("LblEdit")
        wait("label-edit").tap()
        wait("save-menu").tap()
        wait("sheet-save").tap()
        let sheet = try written("labels.pdf")
        let page = try XCTUnwrap(PDFDocument(data: sheet)?.page(at: 0))
        // Bars: many dark/light changes along a line through the first label's code (the lower part of the label).
        let image = try XCTUnwrap(page.thumbnail(of: CGSize(width: 2480, height: 3508), for: .mediaBox).cgImage)
        let width = image.width, height = image.height
        var pixels = [UInt8](repeating: 0, count: width * height * 4)
        let context = CGContext(data: &pixels, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4,
                                space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        context.draw(image, in: CGRect(x: 0, y: 0, width: width, height: height))
        var best = 0
        for y in stride(from: 0, to: height / 3, by: 4) {
            var changes = 0, dark = false
            for x in 0..<(width / 2) {
                let on = pixels[(y * width + x) * 4] < 100
                if on != dark { changes += 1; dark = on }
            }
            best = max(best, changes)
        }
        XCTAssertGreaterThan(best, 50, "no barcode bars on the first label")

        // A 20 mm label is too narrow for EAN-13: the engine's check is shown instead of a sheet.
        wait("label-stock").tap()
        let field = wait("label-width")
        field.tap()
        field.press(forDuration: 1.2)
        if app.menuItems["Select All"].waitForExistence(timeout: 3) { app.menuItems["Select All"].tap() }
        field.typeText("20")
        wait("label-stock-close").tap()
        waitUntil(30, "no problem for a 20 mm label") { self.element("label-problem").exists }
        let reason = element("label-problem").staticTexts.matching(NSPredicate(format: "label CONTAINS 'Label 1'")).firstMatch
        XCTAssertTrue(reason.exists, "the engine's reason is not shown: \(element("label-problem").debugDescription.prefix(400))")
        XCTAssertFalse(element("sheet-preview").exists, "a sheet was drawn without the code")
        shot("LblProblem")
        // Back to 70 mm; the roll printer file is written after the check.
        wait("label-stock").tap()
        let again = wait("label-width")
        again.tap()
        again.press(forDuration: 1.2)
        if app.menuItems["Select All"].waitForExistence(timeout: 3) { app.menuItems["Select All"].tap() }
        again.typeText("70")
        wait("label-stock-close").tap()
        waitUntil(40, "the sheet did not come back") { self.element("sheet-preview").exists }
        wait("save-menu").tap()
        wait("label-roll").tap()
        let zebra = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'label-printer-'")).firstMatch
        XCTAssertTrue(zebra.waitForExistence(timeout: 10))
        zebra.tap()
        shot("LblPrinters")
        wait("label-roll-save").tap()
        waitUntil(20, "no printer file") {
            ((try? FileManager.default.contentsOfDirectory(atPath: self.exports.path)) ?? []).contains { $0.hasPrefix("labels.") && !$0.hasSuffix(".pdf") }
        }
        let name = try XCTUnwrap(FileManager.default.contentsOfDirectory(atPath: exports.path).first { $0.hasPrefix("labels.") && !$0.hasSuffix(".pdf") })
        let file = try Data(contentsOf: exports.appendingPathComponent(name))
        XCTAssertGreaterThan(file.count, 20, "empty printer file \(name)")
    }

    // MARK: IMG42

    /// ImgView, ImgInfo and ImgAdjust on a JPEG with a GPS location: the info sheet shows it (engine `imageMetadata`),
    /// Remove Location empties it (engine `imageStripLocation`), Adjust brightens the picture (engine `imageEdit`);
    /// the saved file has no location and lighter pixels.
    func testImageInfoRemoveLocationAndAdjust() throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent("img-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let format = UIGraphicsImageRendererFormat()
        format.scale = 1
        format.preferredRange = .standard
        let picture = UIGraphicsImageRenderer(size: CGSize(width: 64, height: 48), format: format).image { context in
            UIColor(white: 0.4, alpha: 1).setFill()
            context.fill(CGRect(x: 0, y: 0, width: 64, height: 48))
        }
        let jpeg = NSMutableData()
        let destination = try XCTUnwrap(CGImageDestinationCreateWithData(jpeg, "public.jpeg" as CFString, 1, nil))
        let gps: [CFString: Any] = [kCGImagePropertyGPSLatitude: 55.75, kCGImagePropertyGPSLatitudeRef: "N",
                                    kCGImagePropertyGPSLongitude: 37.62, kCGImagePropertyGPSLongitudeRef: "E"]
        CGImageDestinationAddImage(destination, try XCTUnwrap(picture.cgImage),
                                   [kCGImagePropertyGPSDictionary: gps, kCGImageDestinationLossyCompressionQuality: 0.95] as CFDictionary)
        XCTAssertTrue(CGImageDestinationFinalize(destination))
        let url = folder.appendingPathComponent("photo.jpg")
        try (jpeg as Data).write(to: url)
        XCTAssertNotNil(try imageMetadata(bytes: jpeg as Data).latitude, "the fixture has no location")
        launch("cc.off42.img42", paths: [url])
        wait("image-preview")
        shot("ImgView")
        wait("image-info").tap()
        waitUntil(10, "the location is not shown") { self.element("info-location").label.contains("55.75") }
        shot("ImgInfo")
        wait("info-remove-location").tap()
        waitUntil(10, "the location was not removed") { !self.element("info-remove-location").exists }
        wait("info-close").tap()
        wait("image-adjust").tap()
        let slider = app.sliders["adjust-brightness"]
        XCTAssertTrue(slider.waitForExistence(timeout: 5))
        slider.adjust(toNormalizedSliderPosition: 0.8)
        shot("ImgAdjust")
        wait("adjust-apply").tap()
        waitUntil(20, "Adjust did not finish") { self.element("image-adjust").isEnabled }
        sleep(1)
        saveAs("jpeg", document: false)
        let saved = try written("photo.jpg")
        XCTAssertNil(try imageMetadata(bytes: saved).latitude, "the saved photo still has a location")
        let before = try XCTUnwrap(UIImage(data: jpeg as Data)?.cgImage), after = try XCTUnwrap(UIImage(data: saved)?.cgImage)
        func centre(_ image: CGImage) -> Int {
            var pixel = [UInt8](repeating: 0, count: 4)
            let context = CGContext(data: &pixel, width: 1, height: 1, bitsPerComponent: 8, bytesPerRow: 4, space: CGColorSpaceCreateDeviceRGB(),
                                    bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
            context.draw(image, in: CGRect(x: -CGFloat(image.width) / 2, y: -CGFloat(image.height) / 2, width: CGFloat(image.width), height: CGFloat(image.height)))
            return Int(pixel[0])
        }
        let direct = try XCTUnwrap(UIImage(data: try imageEdit(bytes: jpeg as Data, operationsJson: #"[{"op":"adjust","brightness":60}]"#, format: "jpeg"))?.cgImage)
        XCTAssertGreaterThan(centre(after), centre(before) + 10,
                             "Adjust did not brighten the picture (engine alone: \(centre(before)) → \(centre(direct)))")
    }

    // MARK: Kit

    /// The kit's preview pages (canvas page "Стиль") for comparison with the mockups.
    func testKitPreview() throws {
        for (page, name) in [("bars", "KitBars"), ("controls", "KitControls"), ("overlays", "KitOverlays"), ("media", "KitMedia")] {
            app?.terminate()
            launchKit(page)
            wait("kit-\(page)")
            shot(name, settle: 2)
        }
    }

    private func launchKit(_ page: String) {
        let store = XCUIApplication(bundleIdentifier: "cc.off42.doc42")
        app = Self.installed("cc.off42.doc42") ? store : XCUIApplication()
        app.launchArguments += ["-OFF42KitPreview", "YES", "-OFF42KitPage", page, "-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
    }

    // MARK: Home

    /// The home screen: recent files with engine thumbnails, the template strip, the drawer, a folder on the device,
    /// new folder, rename and delete; New creates a file at once.
    func testHomeFilesAndFolders() throws {
        launch("cc.off42.doc42", open: ["sample.docx", "sample.odt"], documents: ["sample.docx", "sample.odt"])
        wait("editor-back").tap()
        wait("browser-title")
        wait("recent-sample.odt")
        shot("Main", settle: 3)
        wait("home-layout").tap()
        shot("Main-list")
        wait("home-layout").tap()
        // All templates: its own screen with category chips and a two-column grid; back returns home.
        wait("from-template").tap()
        wait("templates-back")
        let cards = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'template-' AND NOT identifier BEGINSWITH 'template-category-'"))
        waitUntil(10, "no template cards") { cards.count >= 2 }
        shot("FilesTemplates", settle: 2)
        element("templates-back").tap()
        waitUntil(10, "the templates screen did not close") { !self.element("templates-back").exists }
        // Search by name and by the text inside files.
        let search = wait("browser-search")
        search.tap()
        search.typeText("Quarterly")
        waitUntil(20, "no text hit") { self.app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'hit-text-'")).count > 0 }
        shot("FilesSearch")
        wait("search-clear").tap()
        // The drawer, then this device's folder.
        wait("home-drawer").tap()
        wait("drawer-device")
        // "On this device": the app's folder, folders granted through the system picker, then "Add folder".
        wait("drawer-add-folder")
        shot("FilesDrawer")
        element("drawer-device").tap()
        wait("folder-more").tap()
        wait("new-folder").tap()
        let name = "UITest \(Int.random(in: 1000...9999))"
        alertField().typeText(name)
        wait("folder-create").tap()
        wait("folder-\(name)")
        shot("FilesFolder", settle: 2)
        // The object sheet: rename, then delete.
        element("item-more-\(name)").tap()
        wait("item-rename")
        shot("FilesActions")
        element("item-rename").tap()
        let field = alertField()
        field.typeText(" B")
        wait("rename-done").tap()
        wait("folder-\(name) B")
        element("item-more-\(name) B").tap()
        wait("item-delete").tap()
        wait("delete-confirm").tap()
        waitUntil(10, "the folder was not deleted") { !self.element("folder-\(name) B").exists }
        // Several files: long press selects, the tinted bar counts them.
        element("local-sample.docx").press(forDuration: 0.8)
        wait("select-close")
        element("local-sample.odt").tap()
        waitUntil(5, "two not selected") { self.element("editor-title").label.contains("2") }
        shot("FilesSelect")
        // Compress: the ZIP appears in the folder (ZIPs are listed in every app, without a type chip).
        wait("selection-zip").tap()
        let zips = app.descendants(matching: .any).matching(NSPredicate(format: "identifier BEGINSWITH 'local-' AND identifier ENDSWITH '.zip'"))
        waitUntil(15, "the ZIP is not listed in the folder") { zips.count > 0 }
        XCTAssertFalse(element("type-archive").exists, "ZIP has a type chip")
        let zip = String(zips.firstMatch.identifier.dropFirst("local-".count))
        element("item-more-\(zip)").tap()
        wait("item-delete").tap()
        wait("delete-confirm").tap()
        waitUntil(10, "the ZIP was not deleted") { zips.count == 0 }
        wait("folder-up").tap()
        wait("home-drawer").tap()
        wait("drawer-settings").tap()
        wait("settings-theme")
        // Saving is automatic only: no switch for it.
        XCTAssertFalse(element("settings-autosave").exists, "a Save automatically switch is shown")
        shot("FilesSettings")
        wait("settings-close").tap()
        // New creates a file at once and opens it.
        wait("new-file-fab").tap()
        wait("editor-title")
        let files = try FileManager.default.contentsOfDirectory(atPath: created.path)
        XCTAssertEqual(files.filter { $0.hasSuffix(".docx") }.count, 1, "New did not create one document: \(files)")
    }

    // MARK: XLS42

    /// The grid: a value typed in the formula bar, a range selected by long press and drag shows its sum, bold from
    /// the "A" sheet reaches the range, a new sheet from the "+" pill; all saved.
    func testSheetRangeSumFormatAndSheets() throws {
        launch("cc.off42.xls42", open: ["sample.xlsx"])
        let grid = wait("sheet-grid")
        shot("XlsGrid")
        // Select D2 (row 1, column 3) by tapping its accessibility element, then type 7 and 5 below.
        let origin = grid.coordinate(withNormalizedOffset: .zero)
        let cell = { (row: Int, column: Int) -> XCUICoordinate in
            origin.withOffset(CGVector(dx: 44 + 92 * CGFloat(column) + 46, dy: 30 + 44 * CGFloat(row) + 22))
        }
        cell(1, 3).tap()
        waitUntil(5, "D2 not selected") { self.element("cell-address").label == "D2" }
        let input = wait("formula-field")
        input.tap()
        dismissKeyboardTips()
        input.typeText("7\n5\n")
        // The cells are accessibility elements with their address and value (VoiceOver; regression: they were
        // reported without label or frame).
        let d2 = wait("cell-1-3")
        waitUntil(5, "D2 has no address/value") { d2.label == "D2" && (d2.value as? String) == "7" }
        XCTAssertEqual(element("cell-2-3").value as? String, "5", "D3 value not exposed")
        XCTAssertGreaterThan(d2.frame.width, 0, "D2 has no frame")
        d2.tap()
        waitUntil(5, "tapping the D2 element did not select it") { self.element("cell-address").label == "D2" }
        // Range D2:D3 by long press and drag.
        cell(1, 3).press(forDuration: 0.6, thenDragTo: cell(2, 3))
        waitUntil(5, "D2:D3 not selected") { self.element("cell-address").label == "D2:D3" }
        waitUntil(5, "no sum shown") { self.element("sheet-sum").exists && self.element("sheet-sum").label.contains("12") }
        shot("XlsGrid-range", settle: 0)
        wait("sheet-format").tap()
        wait("cell-bold").tap()
        shot("XlsFormat")
        wait("format-close").tap()
        wait("sheet-add").tap()
        waitUntil(5, "no new sheet") { self.element("sheet-tab-1").exists || self.element("sheet-tab-2").exists }
        sleep(1)
        saveAs("xlsx")
        let data = try written("sample.xlsx")
        let session = try EditSession.open(bytes: data, ext: "xlsx")
        let json = try session.snapshot(optionsJson: #"{"sheet":0}"#)
        let root = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any])
        let sheet = try XCTUnwrap(root["sheet"] as? [String: Any])
        let cells = (sheet["cells"] as? [[Any]]) ?? []
        XCTAssertTrue(cells.contains { $0.count == 3 && $0[0] as? Int == 1 && $0[1] as? Int == 3 && $0[2] as? String == "7" }, "D2 is not 7")
        XCTAssertTrue(cells.contains { $0.count == 3 && $0[0] as? Int == 2 && $0[1] as? Int == 3 && $0[2] as? String == "5" }, "D3 is not 5")
        let styles = (sheet["styles"] as? [[Any]]) ?? []
        XCTAssertTrue(styles.contains { $0.count == 3 && $0[0] as? Int == 1 && $0[1] as? Int == 3 && ($0[2] as? [String: Any])?["bold"] as? Bool == true },
                      "D2 is not bold")
        XCTAssertGreaterThanOrEqual((root["sheets"] as? [Any])?.count ?? 0, 2, "the new sheet was not saved")
    }

    /// XLS42 rest of the canvas: XlsFormula (formula keyboard, argument hint, suggestions), XlsFilter (column sheet),
    /// XlsChart (chart of the table drawn on the grid, its sheet), XlsRow (row header → context bar, copy/paste),
    /// XlsSheetMenu (long press on a tab: duplicate, move); then the saved workbook has every change.
    func testSheetFormulaFilterChartRowAndTabs() throws {
        launch("cc.off42.xls42", open: ["sample.xlsx"])
        let grid = wait("sheet-grid")
        let b7 = wait("cell-6-1")
        b7.tap()
        waitUntil(5, "B7 not selected") { self.element("cell-address").label == "B7" }
        // fx starts a formula with the formula keyboard; SUM( shows its hint.
        wait("formula-fx").tap()
        dismissKeyboardTips()
        wait("fkey-SUM").tap()
        waitUntil(5, "no SUM hint") { self.element("formula-hint").exists && self.element("formula-hint").label.contains("SUM") }
        XCTAssertEqual(element("formula-field").value as? String, "=SUM(")
        shot("XlsFormula")
        // Letters keyboard for the reference, then the keypad's own keys are gone.
        wait("fkey-abc").tap()
        waitUntil(5, "the formula keyboard stayed") { !self.element("fkey-SUM").exists }
        element("formula-field").typeText("B2:B4)\n")
        waitUntil(10, "B7 is not 6") { (self.element("cell-6-1").value as? String) == "6" }
        // Suggestions: typing "=AV" offers AVERAGE.
        wait("cell-6-2").tap()
        wait("formula-field").tap()
        element("formula-field").typeText("=AV")
        wait("formula-suggest-AVERAGE").tap()
        XCTAssertEqual(element("formula-field").value as? String, "=AVERAGE(")
        element("formula-field").typeText("C2:C4)\n")
        waitUntil(10, "C7 is not the average") { ["3.33333333333333", "3.333333333", "3.33"].contains { ((self.element("cell-6-2").value as? String) ?? "").hasPrefix($0) } }

        // XlsFilter: the column's sheet; a value from the list; Apply; then clear. (A1 by its place: the cell
        // elements cover the cells around the selection, now row 7.)
        if element("formula-enter").exists { element("formula-enter").tap() }
        waitUntil(5, "the formula field is still being edited") { !self.element("formula-enter").exists }
        grid.swipeDown()
        grid.swipeRight()
        grid.coordinate(withNormalizedOffset: .zero).withOffset(CGVector(dx: 44 + 20, dy: 30 + 22)).tap()
        waitUntil(5, "A1 not selected") { self.element("cell-address").label == "A1" }
        wait("sheet-filter").tap()
        wait("filter-value-0").tap()
        XCTAssertEqual(element("filter-field").value as? String, "Tea")
        shot("XlsFilter")
        wait("filter-apply").tap()
        waitUntil(10, "the filter is not on") { self.element("sheet-filter").label == "Clear Filter" }
        wait("sheet-filter").tap()
        waitUntil(10, "the filter is still on") { self.element("sheet-filter").label == "Filter" }

        // XlsChart: the table around A1, as lines titled "Sales"; drawn on the grid; tapping it opens its sheet.
        wait("sheet-chart").tap()
        XCTAssertEqual(wait("chart-range").label.contains("A1:C"), true, element("chart-range").label)
        wait("chart-kind-line").tap()
        wait("chart-title").tap()
        element("chart-title").typeText("Sales")
        wait("chart-insert").tap()
        let chart = app.descendants(matching: .any).matching(NSPredicate(format: "identifier MATCHES 'chart-[0-9]+'")).firstMatch
        XCTAssertTrue(chart.waitForExistence(timeout: 10), "the chart is not on the grid")
        XCTAssertEqual(chart.label, "Sales")
        shot("XlsChart")
        chart.tap()
        wait("chart-delete")
        wait("chart-close").tap()

        // XlsRow: the row 2 header → the context bar; copy it and paste into row 8.
        let origin = grid.coordinate(withNormalizedOffset: .zero)
        origin.withOffset(CGVector(dx: 22, dy: 30 + 44 * 1 + 22)).tap()
        waitUntil(5, "row 2 not selected") { self.element("cell-address").label.hasPrefix("A2:") }
        wait("line-copy")
        shot("XlsRow", settle: 0)
        element("line-copy").tap()
        origin.withOffset(CGVector(dx: 22, dy: 30 + 44 * 7 + 22)).tap()
        waitUntil(5, "row 8 not selected") { self.element("cell-address").label.hasPrefix("A8:") }
        wait("line-paste").tap()
        waitUntil(10, "row 8 was not pasted") { (self.element("cell-7-0").value as? String) == "Tea" }

        // XlsSheetMenu: long press the tab → duplicate; the copy moves left.
        wait("sheet-tab-0").press(forDuration: 1.0)
        wait("tab-duplicate")
        shot("XlsSheetMenu")
        element("tab-duplicate").tap()
        waitUntil(10, "no copy of the sheet") { self.element("sheet-tab-1").exists }
        let copyName = element("sheet-tab-1").label
        element("sheet-tab-1").press(forDuration: 1.0)
        wait("tab-move-left").tap()
        waitUntil(10, "the copy did not move left") { self.element("sheet-tab-0").label == copyName }

        saveAs("xlsx")
        let data = try written("sample.xlsx")
        let session = try EditSession.open(bytes: data, ext: "xlsx")
        let root = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(try session.snapshot(optionsJson: #"{"sheet":1}"#).utf8)) as? [String: Any])
        let names = ((root["sheets"] as? [[String: Any]]) ?? []).compactMap { $0["name"] as? String }
        XCTAssertEqual(names.count, 2, "\(names)")
        XCTAssertEqual(names.first, copyName)
        let sheet = try XCTUnwrap(root["sheet"] as? [String: Any])
        let cells = (sheet["cells"] as? [[Any]]) ?? []
        func value(_ r: Int, _ c: Int) -> String? { cells.first { $0.count == 3 && $0[0] as? Int == r && $0[1] as? Int == c }?[2] as? String }
        XCTAssertEqual(value(6, 1), "6", "B7 is not =SUM(B2:B4)")
        XCTAssertEqual(value(7, 0), "Tea", "row 8 was not pasted")
        XCTAssertEqual(value(7, 2), "3.5")
        let inputs = (sheet["inputs"] as? [[Any]]) ?? []
        XCTAssertTrue(inputs.contains { $0.count == 3 && $0[0] as? Int == 6 && $0[1] as? Int == 1 && ($0[2] as? String) == "=SUM(B2:B4)" }, "\(inputs)")
        let charts = (sheet["charts"] as? [[String: Any]]) ?? []
        XCTAssertEqual(charts.count, 1, "\(charts)")
        XCTAssertEqual(charts.first?["kind"] as? String, "line")
        XCTAssertEqual(charts.first?["title"] as? String, "Sales")
    }
}

private extension XCUIElement {
    func tapIfExists() { if exists && isHittable { tap() } }
}
