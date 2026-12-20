import XCTest
@testable import OFF42

/// NOT42 for iPhone and iPad: the model ported from the Mac (Sources/NOT42/NotApp.swift) — Markdown parsing, the
/// `.not42-meta.json` shape the Mac reads and writes, walls, group frames that carry their cards, links, tasks, file
/// attachments that survive a moved folder, and the format bar's Markdown edits (the Mac self-test's cases).
@MainActor
final class NotTests: XCTestCase {
    private var dir: URL!

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("not-tests-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    private func store(seed: Bool = false) -> NotStore { NotStore(root: dir, seedWhenEmpty: seed) }

    private func metaJSON() throws -> [String: Any] {
        let data = try Data(contentsOf: dir.appendingPathComponent("Notes/.not42-meta.json"))
        return try XCTUnwrap(JSONSerialization.jsonObject(with: data) as? [String: Any])
    }

    func testParseTitleTasksTagsAndWikiLinks() {
        let n = NotStore.parseNote(url: URL(fileURLWithPath: "/tmp/t.md"), text: "# Идеи\n- [x] Раз\n- [ ] Два\nСм. [[План]]\nТеги: #mac #off42",
                                   modified: Date(), kind: .checklist)
        XCTAssertEqual(n.title, "Идеи")
        XCTAssertEqual(n.doneTasks, 1)
        XCTAssertEqual(n.openTasks, 1)
        XCTAssertEqual(n.tags, ["mac", "off42"])
        XCTAssertEqual(n.wikiLinks, ["План"])
        let untitled = NotStore.parseNote(url: URL(fileURLWithPath: "/tmp/plain-name.md"), text: "no heading https://off42.cc here\nhttps://com.off42.cc x", modified: Date())
        XCTAssertEqual(untitled.title, "plain-name", "the file name when there is no # heading")
        XCTAssertEqual(untitled.linkURL, "https://com.off42.cc", "the first line that starts with an address")
    }

    func testKindInference() {
        XCTAssertEqual(NotStore.inferKind(text: "# T\n- [ ] a\n- [x] b", attachment: nil, linkURL: nil), .checklist)
        XCTAssertEqual(NotStore.inferKind(text: "# T\n- [ ] a\ntext\nmore\nlines\nhere\nand", attachment: nil, linkURL: nil), .note)
        XCTAssertEqual(NotStore.inferKind(text: "# T", attachment: nil, linkURL: "https://x.y"), .link)
        let att = NotAttachment(storedPath: "/x/a.pdf", originalName: "a.pdf", fileExtension: "PDF", byteSize: 1, isImage: false)
        XCTAssertEqual(NotStore.inferKind(text: "# T", attachment: att, linkURL: "https://x.y"), .file)
    }

    /// A meta file as the Mac writes it (all keys, Set as array, optional wall keys) decodes, and ours encodes the same keys.
    func testMetaFileMatchesTheMac() throws {
        let mac = """
        {"tints":{"a.md":"amber"},"kinds":{"a.md":"checklist"},"linkURLs":{},"attachments":{"f.md":{"storedPath":"/Users/x/Library/Application Support/NOT42/Files/1234abcd-r.pdf","originalName":"r.pdf","fileExtension":"PDF","byteSize":42,"isImage":false}},
         "pinned":["a.md"],"positions":{"a.md":{"x":68,"y":92}},"links":[["a.md","b.md"]],
         "groups":[{"id":"g","title":"Спринт","tint":"sky","x":0,"y":0,"width":400,"height":300,"wallId":"w2"}],
         "walls":[{"id":"main","title":"My Wall"},{"id":"w2","title":"Two"}],"noteWalls":{"a.md":"w2"},"emptyWallHintShown":true}
        """
        let meta = try JSONDecoder().decode(NotMeta.self, from: Data(mac.utf8))
        XCTAssertEqual(meta.tints["a.md"], .amber)
        XCTAssertEqual(meta.kinds["a.md"], .checklist)
        XCTAssertEqual(meta.pinned, ["a.md"])
        XCTAssertEqual(meta.groups.first?.wallId, "w2")
        XCTAssertEqual(meta.walls?.count, 2)
        XCTAssertEqual(meta.attachments["f.md"]?.byteSize, 42)
        let again = try JSONDecoder().decode(NotMeta.self, from: try JSONEncoder().encode(meta))
        XCTAssertEqual(again, meta, "round trip")
        let keys = Set((try JSONSerialization.jsonObject(with: try JSONEncoder().encode(meta)) as? [String: Any])?.keys.map { $0 } ?? [])
        XCTAssertEqual(keys, ["tints", "kinds", "linkURLs", "attachments", "pinned", "positions", "links", "groups", "walls", "noteWalls", "emptyWallHintShown"])
        // Files written before walls (no walls/noteWalls keys) still open.
        let old = try JSONDecoder().decode(NotMeta.self, from: Data(#"{"tints":{},"kinds":{},"linkURLs":{},"attachments":{},"pinned":[],"positions":{},"links":[],"groups":[]}"#.utf8))
        XCTAssertNil(old.walls)
    }

    func testWelcomeWallSeededOnce() throws {
        let s = store(seed: true)
        XCTAssertEqual(s.notes.count, 3)
        XCTAssertEqual(s.wallGroups.count, 1)
        XCTAssertEqual(s.wallLinks.count, 2)
        XCTAssertEqual(Set(s.notes.map(\.kind)), [.checklist, .sticky, .link])
        XCTAssertEqual(s.notes(in: s.wallGroups[0]).count, 2, "the first two cards sit in Getting Started")
        let reopened = store(seed: true)
        XCTAssertEqual(reopened.notes.count, 3, "a folder with cards is not seeded again")
        XCTAssertEqual(try metaJSON()["walls"] as? [[String: String]], [["id": "main", "title": reopened.walls[0].title]])
    }

    func testCardsSaveAsMarkdownWithTheirMeta() throws {
        let s = store()
        let n = s.createNote(title: "Plan", kind: .checklist, tint: .mint, at: NotPoint(x: 10, y: 20))
        let text = try String(contentsOf: n.url, encoding: .utf8)
        XCTAssertTrue(text.hasPrefix("# Plan\n\n- [ ] "), text)
        XCTAssertEqual(n.kind, .checklist)
        XCTAssertEqual(s.wallPositions[n.fileName], NotPoint(x: 10, y: 20))
        s.appendTask(to: n, text: "Buy milk")
        var now = try XCTUnwrap(s.note(named: n.fileName))
        XCTAssertEqual(now.openTasks, 3)
        let line = now.body.split(separator: "\n", omittingEmptySubsequences: false).firstIndex { $0.contains("Buy milk") }!
        s.toggleTaskLine(in: now, lineIndex: line)
        now = try XCTUnwrap(s.note(named: n.fileName))
        XCTAssertEqual(now.doneTasks, 1)
        XCTAssertTrue(try String(contentsOf: n.url, encoding: .utf8).contains("- [x] Buy milk"))
        s.togglePin(now)
        s.setTint(now, tint: .rose)
        let meta = try metaJSON()
        XCTAssertEqual(meta["pinned"] as? [String], [n.fileName])
        XCTAssertEqual((meta["tints"] as? [String: String])?[n.fileName], "rose")
        XCTAssertEqual((meta["kinds"] as? [String: String])?[n.fileName], "checklist")
        // Another store on the same folder (the Mac, or the next launch) reads the same card.
        let other = NotStore(root: dir, seedWhenEmpty: false)
        let read = try XCTUnwrap(other.note(named: n.fileName))
        XCTAssertEqual(read.tint, .rose)
        XCTAssertTrue(read.isPinned)
        XCTAssertEqual(read.doneTasks, 1)
    }

    func testWallsMoveAndDelete() {
        let s = store()
        let a = s.createNote(title: "A")
        let w = s.createWall(title: "Second")
        s.moveNote(a, toWall: w.id)
        XCTAssertEqual(s.notes(onWall: w.id).map(\.fileName), [a.fileName])
        XCTAssertTrue(s.notes(onWall: s.defaultWallId).isEmpty)
        let g = s.createGroup(title: "G", at: NotPoint(x: 0, y: 0), wall: w.id)
        XCTAssertEqual(s.groups(onWall: w.id).map(\.id), [g.id])
        s.renameWall(id: w.id, title: "  Renamed ")
        XCTAssertEqual(s.walls.last?.title, "Renamed")
        s.deleteWall(id: w.id)
        XCTAssertEqual(s.walls.count, 1)
        XCTAssertEqual(s.notes(onWall: s.defaultWallId).map(\.fileName), [a.fileName], "cards go to the first wall, never deleted")
        XCTAssertTrue(s.wallGroups.isEmpty, "the wall's frames go")
        s.deleteWall(id: s.defaultWallId)
        XCTAssertEqual(s.walls.count, 1, "the last wall stays")
    }

    func testGroupFrameCarriesItsCards() {
        let s = store()
        let inside = s.createNote(title: "In", at: NotPoint(x: 100, y: 100))
        let outside = s.createNote(title: "Out", at: NotPoint(x: 900, y: 100))
        let g = s.createGroup(title: "Sprint", at: NotPoint(x: 50, y: 50), size: CGSize(width: 400, height: 300))
        XCTAssertEqual(s.notes(in: g).map(\.fileName), [inside.fileName])
        s.moveGroup(id: g.id, delta: CGSize(width: 30, height: -10))
        XCTAssertEqual(s.wallPositions[inside.fileName], NotPoint(x: 130, y: 90))
        XCTAssertEqual(s.wallPositions[outside.fileName], NotPoint(x: 900, y: 100))
        s.resizeGroup(id: g.id, newWidth: 10, newHeight: 10)
        XCTAssertEqual(s.wallGroups[0].width, 280)
        XCTAssertEqual(s.wallGroups[0].height, 200)
        s.renameGroup(id: g.id, title: "   ")
        XCTAssertEqual(s.wallGroups[0].title, "Sprint", "an empty name is ignored")
        s.setGroupTint(id: g.id, tint: .rose)
        XCTAssertEqual(s.wallGroups[0].tint, .rose)
        s.deleteGroup(id: g.id)
        XCTAssertEqual(s.notes.count, 2, "deleting a frame keeps its cards")
    }

    func testConnectAddsAndRemovesALink() throws {
        let s = store()
        let a = s.createNote(title: "A")
        let b = s.createNote(title: "B")
        s.connect(a, to: b)
        XCTAssertEqual(s.wallLinks, [[a.fileName, b.fileName].sorted()])
        XCTAssertTrue(try XCTUnwrap(s.note(named: a.fileName)).body.contains("[[B]]"))
        XCTAssertEqual(try XCTUnwrap(s.note(named: a.fileName)).wikiLinks, ["B"])
        s.connect(try XCTUnwrap(s.note(named: b.fileName)), to: try XCTUnwrap(s.note(named: a.fileName)))
        XCTAssertTrue(s.wallLinks.isEmpty, "connecting linked cards again removes the link")
        s.delete(try XCTUnwrap(s.note(named: a.fileName)))
        XCTAssertNil(s.note(named: a.fileName))
        XCTAssertFalse(FileManager.default.fileExists(atPath: a.url.path))
    }

    func testAttachmentsAreCopiedAndFoundAfterTheFolderMoves() throws {
        let src = FileManager.default.temporaryDirectory.appendingPathComponent("not-src-\(UUID().uuidString).pdf")
        try Data("%PDF-1.4 test".utf8).write(to: src)
        defer { try? FileManager.default.removeItem(at: src) }
        let s = store()
        let n = try XCTUnwrap(s.attachAnyFile(from: src, at: NotPoint(x: 1, y: 2)))
        let att = try XCTUnwrap(n.attachment)
        XCTAssertEqual(n.kind, .file)
        XCTAssertEqual(att.fileExtension, "PDF")
        XCTAssertEqual(att.byteSize, 13)
        XCTAssertFalse(att.isImage)
        XCTAssertTrue(att.storedPath.hasPrefix(s.filesURL.path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: att.storedPath))
        // The Mac (or an older container) wrote another absolute path: the file is found by name in Files/.
        let moved = NotAttachment(storedPath: "/Users/someone/Library/Application Support/NOT42/Files/" + URL(fileURLWithPath: att.storedPath).lastPathComponent,
                                  originalName: att.originalName, fileExtension: att.fileExtension, byteSize: att.byteSize, isImage: false)
        XCTAssertEqual(s.fileURL(for: moved).path, URL(fileURLWithPath: att.storedPath).path)
        s.delete(n)
        XCTAssertFalse(FileManager.default.fileExists(atPath: att.storedPath), "deleting the card removes its copy")
    }

    /// The Mac self-test's format bar cases: bold toggles, list prefixes all touched lines, heading replaces the level.
    func testFormatBarMarkdownEdits() {
        let text = "# T\nalpha beta\ngamma"
        let (bold, boldSel) = NotMarkdownEdit.wrap(text, NSRange(location: 4, length: 5), left: "**", right: "**")
        XCTAssertEqual(bold, "# T\n**alpha** beta\ngamma")
        XCTAssertEqual(boldSel, NSRange(location: 6, length: 5))
        XCTAssertEqual(NotMarkdownEdit.wrap(bold, NSRange(location: 4, length: 9), left: "**", right: "**").0, text)
        let (listed, _) = NotMarkdownEdit.prefixLines(text, NSRange(location: 6, length: 10), prefix: "- ")
        XCTAssertEqual(listed, "# T\n- alpha beta\n- gamma")
        XCTAssertEqual(NotMarkdownEdit.prefixLines(listed, NSRange(location: 6, length: 14), prefix: "- ").0, text)
        XCTAssertEqual(NotMarkdownEdit.heading(text, NSRange(location: 1, length: 0), level: 2).0, "## T\nalpha beta\ngamma")
        XCTAssertEqual(NotMarkdownEdit.heading(text, NSRange(location: 1, length: 0), level: 0).0, "T\nalpha beta\ngamma")
        XCTAssertEqual(NotMarkdownEdit.tag(text, NSRange(location: 4, length: 10)).0, "# T\n#alpha-beta\ngamma")
    }

    func testViewportZoomKeepsTheAnchorAndFits() {
        let v = NotViewport()
        v.size = CGSize(width: 400, height: 800)
        let anchor = CGPoint(x: 100, y: 200)
        let before = v.world(anchor)
        v.zoom(by: 2, anchor: anchor)
        XCTAssertEqual(v.zoom, 2)
        XCTAssertEqual(v.world(anchor).x, before.x, accuracy: 0.001)
        XCTAssertEqual(v.world(anchor).y, before.y, accuracy: 0.001)
        v.zoom(by: 100, anchor: anchor)
        XCTAssertEqual(v.zoom, NotViewport.maxZoom)
        v.fit(CGRect(x: 40, y: 36, width: 940, height: 340), animated: false, minZoom: 0.1, inset: .zero)
        XCTAssertEqual(v.zoom, 400 / 940, accuracy: 0.001)
        XCTAssertEqual(v.world(CGPoint(x: 0, y: 0)).x, 40, accuracy: 0.5, "the wall's left edge at the screen's")
    }

    // MARK: Import, export and folder sync

    private func write(_ text: String, _ path: String, in root: URL) throws -> URL {
        let u = root.appendingPathComponent(path)
        try FileManager.default.createDirectory(at: u.deletingLastPathComponent(), withIntermediateDirectories: true)
        try text.write(to: u, atomically: true, encoding: .utf8)
        return u
    }

    private func pngData() -> Data {
        UIGraphicsImageRenderer(size: CGSize(width: 4, height: 4)).pngData { ctx in UIColor.red.setFill(); ctx.fill(CGRect(x: 0, y: 0, width: 4, height: 4)) }
    }

    func testFrontMatterTitleTagsAndTaskToggleStayInTheFile() {
        let text = "---\ntitle: \"Plan Q3\"\ntags: [work, \"#ideas\"]\naliases:\n  - q3\n---\n# Heading\n- [ ] one\n- [x] two\n"
        let fm = NotFrontMatter.split(text)
        XCTAssertEqual(fm.fields["aliases"], ["q3"])
        XCTAssertTrue(fm.body.hasPrefix("# Heading"))
        let n = NotStore.parseNote(url: URL(fileURLWithPath: "/tmp/x.md"), text: text, modified: Date())
        XCTAssertEqual(n.title, "Plan Q3", "the front matter's title wins over the first heading")
        XCTAssertEqual(n.tags, ["ideas", "work"])
        XCTAssertEqual(n.openTasks, 1)
        XCTAssertEqual(n.doneTasks, 1)
        let s = store()
        let name = s.addFile(named: "Plan", text: text)
        let note = try! XCTUnwrap(s.note(named: name))
        // Shown line 1 (after the front matter) is "- [ ] one".
        s.toggleTaskLine(in: note, lineIndex: 1)
        let saved = try! String(contentsOf: note.url, encoding: .utf8)
        XCTAssertTrue(saved.hasPrefix("---\ntitle: \"Plan Q3\""), "front matter kept as written")
        XCTAssertTrue(saved.contains("- [x] one"), "the task under the front matter is toggled, not a front matter line")
    }

    func testImportObsidianFolderKeepsTextAndLinksAttachments() throws {
        let vault = dir.appendingPathComponent("Vault", isDirectory: true)
        _ = try write("---\ntags: [trip]\n---\n# Trip\nSee [[Packing]] #travel\n![map](assets/map%20one.png)\n![[ticket.pdf]]\n", "Trip.md", in: vault)
        _ = try write("- [ ] passport\n- [ ] charger\n", "Lists/Packing.md", in: vault)
        _ = try write("plain words", "readme.txt", in: vault)
        _ = try write("{}", ".obsidian/app.json", in: vault)
        try FileManager.default.createDirectory(at: vault.appendingPathComponent("assets"), withIntermediateDirectories: true)
        try pngData().write(to: vault.appendingPathComponent("assets/map one.png"))
        try Data("%PDF-1.4".utf8).write(to: vault.appendingPathComponent("Lists/ticket.pdf"))
        let s = store()
        let r = s.importItems([vault], wall: nil, origin: NotPoint(x: 0, y: 0))
        XCTAssertEqual(r, NotImportReport(notes: 3, files: 2, skipped: 0))
        let trip = try XCTUnwrap(s.notes.first { $0.title == "Trip" })
        XCTAssertEqual(trip.fileName, "Trip.md", "readable names keep [[links]] working in Obsidian")
        XCTAssertTrue(trip.body.contains("See [[Packing]] #travel"))
        XCTAssertEqual(Set(trip.tags), ["trip", "travel"])
        let packing = try XCTUnwrap(s.note(named: "Packing.md"))
        XCTAssertEqual(packing.kind, .checklist)
        XCTAssertEqual(s.note(named: "readme.md")?.title, "readme", "a text file gets its name as the heading")
        let files = s.notes.filter { $0.kind == .file }
        XCTAssertEqual(Set(files.compactMap { $0.attachment?.originalName }), ["map one.png", "ticket.pdf"])
        XCTAssertTrue(files.first { $0.attachment?.isImage == true } != nil)
        for f in files {
            XCTAssertTrue(s.wallLinks.contains([f.fileName, "Trip.md"].sorted()), "attachment linked to its note")
            XCTAssertTrue(FileManager.default.fileExists(atPath: s.fileURL(for: f.attachment!).path))
        }
    }

    func testImportEvernoteNotesTasksTagsAndResources() throws {
        let png = pngData()
        let md5 = Insecure_md5(png)
        let enex = """
        <?xml version="1.0" encoding="UTF-8"?>
        <!DOCTYPE en-export SYSTEM "http://xml.evernote.com/pub/evernote-export4.dtd">
        <en-export><note><title>Groceries &amp; more</title>
        <content><![CDATA[<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE en-note SYSTEM "http://xml.evernote.com/pub/enml2.dtd"><en-note><h1>Shop</h1><div><en-todo checked="true"/>Milk</div><div><en-todo/>Bread &amp; butter</div><ul><li>apples</li></ul><div><b>Bold</b> <a href="https://off42.cc">site</a></div><en-media type="image/png" hash="\(md5)"/></en-note>]]></content>
        <tag>home</tag><tag>weekly shop</tag>
        <resource><data encoding="base64">\(png.base64EncodedString())</data><mime>image/png</mime><resource-attributes><file-name>photo.png</file-name></resource-attributes></resource>
        </note></en-export>
        """
        let url = try write(enex, "Export.enex", in: dir.appendingPathComponent("in"))
        let s = store()
        let r = s.importItems([url], wall: nil, origin: NotPoint(x: 0, y: 0))
        XCTAssertEqual(r.notes, 1)
        XCTAssertEqual(r.files, 1)
        let n = try XCTUnwrap(s.notes.first { $0.title == "Groceries & more" })
        XCTAssertTrue(n.body.contains("- [x] Milk"), n.body)
        XCTAssertTrue(n.body.contains("- [ ] Bread & butter"), n.body)
        XCTAssertTrue(n.body.contains("## Shop") || n.body.contains("# Shop"), n.body)
        XCTAssertTrue(n.body.contains("- apples"), n.body)
        XCTAssertTrue(n.body.contains("**Bold** [site](https://off42.cc)"), n.body)
        XCTAssertTrue(n.body.contains("![[photo.png]]"), "media placed where the note had it")
        XCTAssertEqual(Set(n.tags), ["home", "weekly-shop"])
        let file = try XCTUnwrap(s.notes.first { $0.kind == .file })
        XCTAssertEqual(try Data(contentsOf: s.fileURL(for: file.attachment!)), png)
    }

    func testExportNoteAsMarkdownTextAndPDF() throws {
        let s = store()
        let name = s.addFile(named: "Plan", text: "---\ntags: [a]\n---\n# Plan\n- [ ] **Call** [[Ann]]\nSee [site](https://x.y)\n")
        let note = try XCTUnwrap(s.note(named: name))
        let md = try XCTUnwrap(s.exportNote(note, as: .markdown))
        XCTAssertEqual(md.lastPathComponent, "Plan.md")
        XCTAssertEqual(try String(contentsOf: md, encoding: .utf8), note.body)
        let txt = try String(contentsOf: XCTUnwrap(s.exportNote(note, as: .text)), encoding: .utf8)
        XCTAssertEqual(txt, "Plan\n☐ Call Ann\nSee site (https://x.y)\n")
        let pdf = try Data(contentsOf: XCTUnwrap(s.exportNote(note, as: .pdf)))
        XCTAssertEqual(pdf.prefix(5), Data("%PDF-".utf8))
        let doc = try XCTUnwrap(CGPDFDocument(CGDataProvider(data: pdf as CFData)!))
        XCTAssertEqual(doc.numberOfPages, 1)
    }

    func testWallArchiveRoundTripsLayoutLinksFramesAndAttachments() throws {
        let a = store(seed: true)
        let src = dir.appendingPathComponent("photo.png")
        try pngData().write(to: src)
        let file = try XCTUnwrap(a.attachAnyFile(from: src, at: NotPoint(x: 900, y: 500)))
        let ideas = try XCTUnwrap(a.notes.first { $0.title == tr("not_ideas") })
        a.connect(ideas, to: file)
        let zip = try XCTUnwrap(a.exportArchive(wall: a.defaultWallId, name: "My Wall"))
        XCTAssertEqual(zip.pathExtension, "zip")

        // The archive opens as a folder of readable Markdown with the attachment beside it.
        let unz = dir.appendingPathComponent("unzipped", isDirectory: true)
        try NotZip.unzip(zip, to: unz)
        let folder = unz.appendingPathComponent("My Wall")
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent("\(ideas.title).md").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent("attachments/photo.png").path))
        XCTAssertTrue(FileManager.default.fileExists(atPath: folder.appendingPathComponent(".not42/wall.json").path))

        let bDir = dir.appendingPathComponent("other", isDirectory: true)
        let b = NotStore(root: bDir, seedWhenEmpty: false)
        let r = b.importItems([zip], wall: nil, origin: NotPoint(x: 100, y: 100))
        XCTAssertEqual(r.notes + r.files, a.notes.count)
        XCTAssertEqual(Set(b.notes.map(\.title)), Set(a.notes.map(\.title)))
        XCTAssertEqual(Set(b.notes.map(\.kind)), Set(a.notes.map(\.kind)))
        XCTAssertEqual(b.wallLinks.count, a.wallLinks.count, "links come back")
        XCTAssertEqual(b.wallGroups.count, a.wallGroups.count, "frames come back")
        let bFile = try XCTUnwrap(b.notes.first { $0.kind == .file })
        XCTAssertEqual(try Data(contentsOf: b.fileURL(for: bFile.attachment!)), pngData())
        XCTAssertFalse(bFile.body.contains("attachments/"), "the archive's embed line is not left in the card")
        // Relative layout is kept: the same offset between two cards.
        func pos(_ s: NotStore, _ title: String) -> NotPoint { s.wallPositions[s.notes.first { $0.title == title }!.fileName]! }
        let t1 = a.notes[0].title, t2 = a.notes[1].title
        XCTAssertEqual(pos(a, t2).x - pos(a, t1).x, pos(b, t2).x - pos(b, t1).x, accuracy: 0.01)
        XCTAssertEqual(pos(a, t2).y - pos(a, t1).y, pos(b, t2).y - pos(b, t1).y, accuracy: 0.01)
        XCTAssertNotNil(b.exportArchive(wall: nil, name: "All"), "a whole folder exports too")
    }

    func testUnzipReadsDeflatedArchivesFromTheSystem() throws {
        let src = dir.appendingPathComponent("Pack", isDirectory: true)
        let body = String(repeating: "# Note\nrepeated words compress well. ", count: 200)
        _ = try write(body, "Note.md", in: src)
        // NSFileCoordinator zips a folder with deflate, as Files and Mail do.
        var zipped: URL?
        var err: NSError?
        NSFileCoordinator().coordinate(readingItemAt: src, options: .forUploading, error: &err) { tmp in
            let keep = self.dir.appendingPathComponent("sys.zip")
            try? FileManager.default.copyItem(at: tmp, to: keep)
            zipped = keep
        }
        let z = try XCTUnwrap(zipped)
        XCTAssertLessThan(try Data(contentsOf: z).count, body.utf8.count / 2, "the system archive is compressed")
        let s = store()
        let r = s.importItems([z], wall: nil, origin: NotPoint(x: 0, y: 0))
        XCTAssertEqual(r.notes, 1)
        XCTAssertEqual(s.notes.first?.body, body)
    }

    func testFolderSyncCopiesBothWaysAndKeepsBothOnConflict() throws {
        let folder = dir.appendingPathComponent("iCloud Notes", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        _ = try write("# From Obsidian\n", "From Obsidian.md", in: folder)
        let s = store()
        let mine = s.addFile(named: "Mine", text: "# Mine\nv1\n")

        var r = s.syncFolder(folder, deviceName: "iPad")
        XCTAssertEqual(r.downloaded, 1)
        XCTAssertEqual(r.uploaded, 1)
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent(mine), encoding: .utf8), "# Mine\nv1\n")
        XCTAssertNotNil(s.note(named: "From Obsidian.md"))

        // One side changed: copied over, no conflict.
        try "# Mine\nv2 from Mac\n".write(to: folder.appendingPathComponent(mine), atomically: true, encoding: .utf8)
        r = s.syncFolder(folder, deviceName: "iPad")
        XCTAssertEqual(r, NotSyncReport(downloaded: 1))
        XCTAssertEqual(s.note(named: mine)?.body, "# Mine\nv2 from Mac\n")

        // Both changed: both versions kept on both sides.
        s.save(url: s.note(named: mine)!.url, newText: "# Mine\nv3 here\n")
        try "# Mine\nv3 there\n".write(to: folder.appendingPathComponent(mine), atomically: true, encoding: .utf8)
        r = s.syncFolder(folder, deviceName: "iPad", now: Date(timeIntervalSince1970: 0))
        XCTAssertEqual(r.conflicts, 1)
        XCTAssertEqual(s.note(named: mine)?.body, "# Mine\nv3 here\n")
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent(mine), encoding: .utf8), "# Mine\nv3 here\n")
        let copy = try XCTUnwrap(s.notes.first { $0.body == "# Mine\nv3 there\n" }, "the folder's version is kept as a copy")
        XCTAssertNotEqual(copy.fileName, mine)
        XCTAssertTrue(copy.fileName.contains("iPad"))
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent(copy.fileName), encoding: .utf8), "# Mine\nv3 there\n")

        // Stable now; a deletion in the folder of an unchanged note travels, an edited one is not lost.
        XCTAssertEqual(s.syncFolder(folder), NotSyncReport())
        try FileManager.default.removeItem(at: folder.appendingPathComponent("From Obsidian.md"))
        s.save(url: s.note(named: mine)!.url, newText: "# Mine\nv4\n")
        try FileManager.default.removeItem(at: folder.appendingPathComponent(mine))
        r = s.syncFolder(folder)
        XCTAssertEqual(r.deleted, 1)
        XCTAssertNil(s.note(named: "From Obsidian.md"))
        XCTAssertEqual(try String(contentsOf: folder.appendingPathComponent(mine), encoding: .utf8), "# Mine\nv4\n", "edited here: sent back, not deleted")
    }
}

import CryptoKit
private func Insecure_md5(_ d: Data) -> String { Insecure.MD5.hash(data: d).map { String(format: "%02x", $0) }.joined() }
