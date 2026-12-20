import XCTest
@testable import OFF42

/// Markdown/HTML as their own text and the text/source editor against the real engine (doc42-core markup and source
/// through off42-mobile): routing, formatted-view commands, Undo/Redo by source snapshots, the Markup view, saving
/// byte-exact or in the file's own encoding and line ending, and the code editor's helpers.
final class TextFileTests: XCTestCase {
    private func fixture(_ name: String) throws -> Data {
        let url = try XCTUnwrap(Bundle(for: Self.self).url(forResource: name, withExtension: nil, subdirectory: "fixtures"),
                                "fixture \(name)")
        return try Data(contentsOf: url)
    }

    private func markdown(_ text: String) throws -> MarkupSession {
        try MarkupSession(bytes: Data(text.utf8), kind: "md")
    }

    private func start(of block: Int, _ session: MarkupSession) -> Int { session.starts[block] }

    // MARK: Routing

    func testRoutingSendsMarkupAndTextFilesToTheirEditors() throws {
        XCTAssertTrue(TextFiles.isMarkup(ext: "md"))
        XCTAssertTrue(TextFiles.isMarkup(ext: "html"))
        XCTAssertFalse(TextFiles.isMarkup(ext: "docx"))
        for (name, ext) in [("notes.txt", "txt"), ("server.log", "log"), ("config.json", "json"), ("main.py", "py"),
                            ("App.swift", "swift"), ("data.yaml", "yaml"), ("page.xml", "xml")] {
            XCTAssertTrue(TextFiles.isText(name: name, ext: ext), name)
            XCTAssertEqual(fileKind(name: ext), .document, name)
            XCTAssertEqual(Files.engineExtension(name: name, type: nil), ext, name)
        }
        XCTAssertFalse(TextFiles.isText(name: "report.docx", ext: "docx"))
        XCTAssertFalse(TextFiles.isText(name: "notes.md", ext: "md"))
        XCTAssertEqual(Files.engineExtension(name: "settings", type: .json), "json")
        XCTAssertTrue(Files.pickerTypes(.document).contains(.json))
        XCTAssertTrue(Files.pickerTypes(.document).contains(.sourceCode))

        let json = OpenedFile.load(id: 1, name: "config.json", ext: "json", kind: .document, bytes: Data("{\"a\": 1}\n".utf8))
        guard case let .text(session)? = json.content else { return XCTFail(json.error ?? "not text") }
        XCTAssertEqual(session.language, "json")
        XCTAssertEqual(session.facts, "JSON · UTF-8 · LF")
        let docx = OpenedFile.load(id: 2, name: "sample.docx", ext: "docx", kind: .document, bytes: try fixture("sample.docx"))
        guard case .document? = docx.content else { return XCTFail("DOCX keeps the rich preview") }
        XCTAssertFalse(docx.isTextEditor)
    }

    // MARK: Markdown and HTML

    func testUneditedMarkupSavesTheOriginalBytes() throws {
        for name in ["sample.md", "sample.html"] {
            let bytes = try fixture(name)
            let session = try MarkupSession(bytes: bytes, kind: (name as NSString).pathExtension)
            XCTAssertEqual(session.bytes(), bytes, name)
            XCTAssertFalse(session.isEdited, name)
        }
        let session = try MarkupSession(bytes: try fixture("sample.md"), kind: "md")
        XCTAssertEqual(session.blocks.first?.style, "heading")
        XCTAssertEqual(session.blocks.first?.level, 1)
        XCTAssertTrue(session.blocks.contains { $0.lists.count == 1 && $0.marker })
        XCTAssertTrue(session.blocks.contains { $0.spans.contains { $0.kind == "link" && $0.href == "https://off42.cc" } })
        XCTAssertEqual(session.renderedText, session.document.text())
    }

    func testTypingIsOneUndoStepAndUndoRestoresTheSource() throws {
        let session = try markdown("# Title\n\nHello world\n")
        let original = session.source
        var at = start(of: 1, session) + 5
        for character in [" ", "d", "e", "a", "r"] {
            let change = try session.apply(["op": "replace", "from": at, "to": at, "text": character], typing: true)
            at = change.caret
        }
        XCTAssertEqual(session.blocks[1].text, "Hello dear world")
        XCTAssertEqual(session.undoStack.count, 1, "a typing run is one step")
        // Backspace continues the run.
        try session.apply(["op": "replace", "from": at - 1, "to": at, "text": ""], typing: true)
        XCTAssertEqual(session.undoStack.count, 1)
        XCTAssertEqual(session.blocks[1].text, "Hello dea world")

        session.undo()
        XCTAssertEqual(session.source, original)
        XCTAssertTrue(session.canRedo)
        session.redo()
        XCTAssertEqual(session.blocks[1].text, "Hello dea world")
        session.undo()
        XCTAssertEqual(session.bytes(), Data(original.utf8))
    }

    func testFormattingCommandsWriteMarkdown() throws {
        let session = try markdown("Intro text\n\nSecond paragraph\n")
        let word = NSRange(location: 0, length: 5)
        session.selection = word
        try session.perform(["op": "toggle", "span": "strong", "from": 0, "to": 5])
        XCTAssertTrue(session.source.hasPrefix("**Intro** text"), session.source)
        XCTAssertEqual(session.selection, word, "Bold keeps the word selected")
        try session.perform(["op": "toggle", "span": "emphasis", "from": 6, "to": 10])
        XCTAssertTrue(session.source.contains("*text*") || session.source.contains("_text_"), session.source)
        try session.perform(["op": "toggle", "span": "strike", "from": 0, "to": 5])
        XCTAssertTrue(session.source.contains("~~"), session.source)

        let second = start(of: 1, session)
        try session.perform(["op": "style", "style": "heading", "level": 2, "from": second, "to": second])
        XCTAssertTrue(session.source.contains("## Second paragraph"), session.source)
        session.selection = NSRange(location: start(of: 1, session), length: 0)
        XCTAssertEqual(session.currentStyle, "heading2")
        try session.perform(["op": "style", "style": "paragraph", "from": second, "to": second])
        try session.perform(["op": "list", "ordered": false, "from": start(of: 1, session), "to": start(of: 1, session)])
        XCTAssertTrue(session.source.contains("- Second paragraph") || session.source.contains("* Second paragraph"), session.source)
        session.selection = NSRange(location: start(of: 1, session) + 4, length: 0)
        XCTAssertEqual(session.currentList, false)
        XCTAssertEqual(session.undoStack.count, 6)
        while session.canUndo { session.undo() }
        XCTAssertEqual(session.source, "Intro text\n\nSecond paragraph\n")
    }

    func testLinksImagesTablesAndReplaceAll() throws {
        let session = try markdown("See the site today\n")
        try session.perform(["op": "link", "from": 8, "to": 12, "href": "https://off42.cc"])
        XCTAssertTrue(session.source.contains("[site](https://off42.cc)"), session.source)
        session.selection = NSRange(location: 9, length: 0)
        let link = try XCTUnwrap(session.linkAtSelection)
        XCTAssertEqual(link.href, "https://off42.cc")
        XCTAssertEqual(link.range, NSRange(location: 8, length: 4))
        try session.perform(["op": "link", "from": 8, "to": 12, "href": ""])
        XCTAssertFalse(session.source.contains("]("), session.source)

        try session.perform(["op": "image", "at": 0, "src": "pic.png", "alt": "Pic"])
        XCTAssertTrue(session.source.contains("![Pic](pic.png)"), session.source)
        XCTAssertTrue(session.blocks.contains { $0.pieces.contains { $0.src == "pic.png" } })

        try session.perform(["op": "table", "at": 0, "rows": 2, "columns": 3])
        let table = try XCTUnwrap(session.blocks.first { $0.style == "table" })
        XCTAssertEqual(Set(table.cells.map(\.column)), [0, 1, 2])
        XCTAssertTrue(session.source.contains("|"), session.source)

        try session.perform(["op": "replaceAll", "find": "today", "with": "now"])
        XCTAssertTrue(session.renderedText.contains("See the site now"), session.renderedText)
    }

    func testHTMLUnderlineAndSave() throws {
        let html = "<!doctype html>\n<html><body>\n<p>Plain words</p>\n</body></html>\n"
        let session = try MarkupSession(bytes: Data(html.utf8), kind: "html")
        XCTAssertTrue(session.isHTML)
        let at = session.renderedText.utf16.count - "words".utf16.count
        try session.perform(["op": "toggle", "span": "underline", "from": at, "to": at + 5])
        XCTAssertTrue(session.source.contains("<u>words</u>"), session.source)
        XCTAssertEqual(String(decoding: session.bytes(), as: UTF8.self), session.source)
    }

    func testMarkupViewEditsApplyAsOneStep() throws {
        let session = try markdown("# Title\n\nBody\n")
        session.setShowsMarkup(true)
        XCTAssertEqual(session.markupDraft, "# Title\n\nBody\n")
        session.markupDraft = "# Title\n\nBody text\n\n- one\n"
        session.setShowsMarkup(false)
        XCTAssertNil(session.markupDraft)
        XCTAssertEqual(session.undoStack.count, 1)
        XCTAssertTrue(session.renderedText.contains("Body text"))
        XCTAssertTrue(session.blocks.contains { $0.marker })
        session.undo()
        XCTAssertEqual(session.source, "# Title\n\nBody\n")

        // Saving while the markup is shown takes the draft too.
        session.setShowsMarkup(true)
        session.markupDraft = "# Changed\n"
        XCTAssertEqual(session.bytes(), Data("# Changed\n".utf8))
        XCTAssertTrue(session.showsMarkup)
    }

    func testBOMAndCRLFMarkdownKeepItsEncoding() throws {
        var bytes = Data([0xEF, 0xBB, 0xBF])
        bytes.append(Data("# Title\r\n\r\nBody\r\n".utf8))
        let session = try MarkupSession(bytes: bytes, kind: "md")
        XCTAssertEqual(session.bytes(), bytes)
        XCTAssertTrue(session.settings.bom)
        let end = session.renderedText.utf16.count
        try session.apply(["op": "replace", "from": end, "to": end, "text": "!"])
        let saved = session.bytes()
        XCTAssertEqual(saved.prefix(3), Data([0xEF, 0xBB, 0xBF]))
        XCTAssertTrue(String(decoding: saved.dropFirst(3), as: UTF8.self).contains("Body!"))
    }

    func testStepsMergeOnlyWhenAdjacent() {
        let a = MarkupStep(from: 10, old: "", text: "ab", typing: true)
        XCTAssertEqual(MarkupStep.merged(a, MarkupStep(from: 12, old: "", text: "c", typing: true)),
                       MarkupStep(from: 10, old: "", text: "abc", typing: true))
        // Backspace over the typed text and one character before it.
        XCTAssertEqual(MarkupStep.merged(a, MarkupStep(from: 9, old: "xab", text: "", typing: true)),
                       MarkupStep(from: 9, old: "x", text: "", typing: true))
        XCTAssertNil(MarkupStep.merged(a, MarkupStep(from: 20, old: "", text: "c", typing: true)))
        XCTAssertNil(MarkupStep.merged(a, MarkupStep(from: 12, old: "", text: "c", typing: false)))
    }

    func testDiffIsAnchoredAtTheCaret() {
        let typed = TextFiles.diff(old: "aaa", new: "aaaa", caret: 2)
        XCTAssertEqual(typed?.from, 1)
        XCTAssertEqual(typed?.to, 1)
        XCTAssertEqual(typed?.text, "a")
        let end = TextFiles.diff(old: "abc", new: "abXc", caret: 3)
        XCTAssertEqual(end?.from, 2)
        XCTAssertEqual(end?.text, "X")
        let deleted = TextFiles.diff(old: "hello", new: "helo", caret: 3)
        XCTAssertEqual(deleted?.from, 3)
        XCTAssertEqual(deleted?.to, 4)
        XCTAssertNil(TextFiles.diff(old: "same", new: "same"))
        let emoji = TextFiles.diff(old: "a😀b", new: "a😃b", caret: 3)
        XCTAssertEqual(emoji?.from, 1)
        XCTAssertEqual(emoji?.to, 3)
        XCTAssertEqual(emoji?.text, "😃")
    }

    // MARK: Text and source files

    func testTextFilesSaveInTheirEncodingAndLineEnding() throws {
        let crlf = Data("def f():\r\n    return 1\r\n".utf8)
        let session = TextSession(bytes: crlf, name: "tool.py")
        XCTAssertEqual(session.language, "python")
        XCTAssertEqual(session.indentUnit, "    ")
        XCTAssertEqual(session.text, "def f():\n    return 1\n")
        XCTAssertEqual(session.facts, "Python · UTF-8 · CRLF")
        XCTAssertEqual(try session.bytes(), crlf, "unedited text gives back the file")
        session.text = "def f():\n    return 2\n"
        XCTAssertEqual(try session.bytes(), Data("def f():\r\n    return 2\r\n".utf8))
        session.reader = { "x = 1\n" }
        XCTAssertEqual(try session.bytes(), Data("x = 1\r\n".utf8), "the live editor text wins")

        var utf16 = Data([0xFF, 0xFE])
        utf16.append("hi\n".data(using: .utf16LittleEndian)!)
        let wide = TextSession(bytes: utf16, name: "notes.txt")
        XCTAssertEqual(wide.text, "hi\n")
        XCTAssertTrue(wide.facts.contains("UTF-16 LE BOM"), wide.facts)
        wide.text = "hey\n"
        var expected = Data([0xFF, 0xFE])
        expected.append("hey\n".data(using: .utf16LittleEndian)!)
        XCTAssertEqual(try wide.bytes(), expected)
    }

    func testCodeEditorHelpers() throws {
        let text = "func f() {"
        let length = UInt32(text.utf16.count)
        let newline = sourceNewline(text: text, selectionStart: length, selectionEnd: length, language: "swift", indentUnit: "    ")
        XCTAssertEqual(newline.text, "\n    ")
        XCTAssertEqual(newline.selectionStart, length + 5)

        let python = "a = 1\nb = 2\n"
        let comment = try XCTUnwrap(sourceComment(text: python, selectionStart: 0, selectionEnd: 7, language: "python"))
        let commented = (python as NSString).replacingCharacters(in: NSRange(location: Int(comment.from), length: Int(comment.to - comment.from)),
                                                                 with: comment.text)
        XCTAssertTrue(commented.hasPrefix("# a = 1\n# b = 2"), commented)
        XCTAssertNil(sourceComment(text: "{}", selectionStart: 0, selectionEnd: 0, language: "json"))

        let shift = sourceShift(text: python, selectionStart: 0, selectionEnd: 7, right: true, indentUnit: "  ")
        XCTAssertTrue(shift.text.hasPrefix("  a = 1\n  b = 2"), shift.text)
        let tab = sourceTab(text: "x", selectionStart: 0, selectionEnd: 0, indentUnit: "\t")
        XCTAssertEqual(tab.text, "\t")

        let tokens = sourceTokens(text: "{\"key\": 12, \"s\": \"v\"}", language: "json")
        XCTAssertTrue(tokens.contains { $0.kind == .key })
        XCTAssertTrue(tokens.contains { $0.kind == .number })
        XCTAssertFalse(sourceTokens(text: "# Heading\n", language: "markdown").isEmpty)
        XCTAssertEqual(TextFiles.languageName("python"), "Python")
    }

    @MainActor
    func testExportingCopyDoesNotCancelInPlaceSave() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = folder.appendingPathComponent("original.md")
        let data = try fixture("sample.md")
        try data.write(to: url)
        let model = AppModel(environment: ["OFF42_UITEST_EXPORT_DIR": folder.path])
        let opened = await model.openBytes(name: "original.md", type: nil, bytes: data, folder: folder, url: url)
        let file = try XCTUnwrap(opened)
        XCTAssertTrue(FileStore.savesInPlace(file))
        guard case let .markup(session)? = file.content else { return XCTFail("not markup") }
        try session.apply(["op": "replace", "from": 0, "to": 0, "text": "Edited "])
        // No timer race. Save As synchronizes the source and saveNow simulates the next save on close.
        await model.saveAs(file, to: "md", name: "copy", into: folder)
        let copy = try Data(contentsOf: folder.appendingPathComponent("copy.md"))
        XCTAssertNotEqual(copy, data)
        XCTAssertTrue(String(decoding: copy, as: UTF8.self).hasPrefix("# Edited Quarterly notes"))
        await model.saveNow(file.id)
        XCTAssertEqual(try Data(contentsOf: url), copy)
        XCTAssertEqual(model.files.first?.url, url)
    }

    @MainActor
    func testTypingDuringWriteIsStillPendingUntilLatestBytesReachDisk() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let url = folder.appendingPathComponent("original.md")
        let original = try fixture("sample.md")
        try original.write(to: url)
        let model = AppModel(environment: ["OFF42_UITEST_EXPORT_DIR": folder.path])
        let opened = await model.openBytes(name: "original.md", type: nil, bytes: original, folder: folder, url: url)
        let file = try XCTUnwrap(opened)
        guard case let .markup(session)? = file.content else { return XCTFail("not markup") }
        try session.apply(["op": "replace", "from": 0, "to": 0, "text": "First "])
        let first = session.bytes()
        await model.saveNow(file.id) { bytes, target in
            XCTAssertEqual(bytes, first)
            try session.apply(["op": "replace", "from": 0, "to": 0, "text": "Second "])
            try FileStore.write(bytes, to: target)
        }
        let second = session.bytes()
        XCTAssertNotEqual(first, second)
        XCTAssertEqual(try Data(contentsOf: url), first)
        XCTAssertEqual(model.saveStates[file.id], .edited)
        XCTAssertEqual(model.files.first?.bytes, second)
        await model.saveNow(file.id) { _, _ in throw CocoaError(.fileWriteNoPermission) }
        guard case .failed = model.saveStates[file.id] else { return XCTFail("write failure was hidden") }
        XCTAssertEqual(try Data(contentsOf: url), first)
        XCTAssertEqual(model.files.first?.bytes, second)
        await model.saveAll()
        XCTAssertEqual(try Data(contentsOf: url), second)
        XCTAssertEqual(model.saveStates[file.id], .saved)
        model.requestClose(file)
        XCTAssertTrue(model.files.isEmpty)
    }

    /// The model saves the edited text in its own format and converts it for others.
    @MainActor
    func testSaveAsWritesTheEditedSourceAndConvertsOtherFormats() async throws {
        let folder = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString, isDirectory: true)
        defer { try? FileManager.default.removeItem(at: folder) }
        let model = AppModel(environment: ["OFF42_UITEST_EXPORT_DIR": folder.path])
        let original = try fixture("sample.md")
        let opened = await model.openBytes(name: "sample.md", type: nil, bytes: original)
        let file = try XCTUnwrap(opened)
        guard case let .markup(session)? = file.content else { return XCTFail(file.error ?? "not markup") }

        await model.saveAs(file, to: "md")
        XCTAssertEqual(try Data(contentsOf: folder.appendingPathComponent("sample.md")), original, "byte-exact when unedited")

        try session.apply(["op": "replace", "from": 0, "to": 0, "text": "New "])
        await model.saveAs(file, to: "md")
        let saved = String(decoding: try Data(contentsOf: folder.appendingPathComponent("sample.md")), as: UTF8.self)
        XCTAssertTrue(saved.hasPrefix("# New Quarterly notes"), saved)
        XCTAssertEqual(model.files.first?.bytes, Data(saved.utf8), "the open file holds the saved bytes")

        // Closing asks only when there are unsaved edits.
        try session.apply(["op": "replace", "from": 0, "to": 0, "text": "X"])
        model.requestClose(file)
        XCTAssertNotNil(model.closing)
        model.closing = nil

        // Save As in another editable format converts: the open file becomes the saved Word file.
        await model.saveAs(file, to: "docx")
        let docx = try Data(contentsOf: folder.appendingPathComponent("sample.docx"))
        XCTAssertTrue(try documentHtml(bytes: docx, from: "docx").contains("XNew Quarterly"))
        let reopened = try XCTUnwrap(model.files.first { $0.id == file.id })
        XCTAssertEqual(reopened.name, "sample.docx")
        XCTAssertEqual(reopened.ext, "docx")
        XCTAssertEqual(reopened.bytes, docx)
        guard case .document? = reopened.content else { return XCTFail("not shown as a Word document") }
        model.requestClose(reopened)
        XCTAssertNil(model.closing, "the converted file is saved")

        let json = await model.openBytes(name: "config.json", type: nil, bytes: Data("{\"a\": 1}\n".utf8))
        let jsonFile = try XCTUnwrap(json)
        guard case let .text(text)? = jsonFile.content else { return XCTFail("not text") }
        text.text = "{\"a\": 2}\n"
        await model.saveAs(jsonFile, to: "json")
        XCTAssertEqual(try Data(contentsOf: folder.appendingPathComponent("config.json")), Data("{\"a\": 2}\n".utf8))
        await model.saveAs(jsonFile, to: "docx")
        let converted = try Data(contentsOf: folder.appendingPathComponent("config.docx"))
        XCTAssertTrue(try documentHtml(bytes: converted, from: "docx").contains("2"))
        XCTAssertEqual(model.files.first { $0.id == jsonFile.id }?.name, "config.docx", "the screen follows the converted file")
        model.requestClose(jsonFile)
        XCTAssertNil(model.closing, "saved text closes without asking")
        XCTAssertFalse(model.files.contains { $0.id == jsonFile.id })
    }
}
