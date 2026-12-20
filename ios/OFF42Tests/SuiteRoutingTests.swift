import XCTest
@testable import OFF42

/// Files and links opened with the combined app ("Open in", Files, webcal:// and com42:// links) go to the section
/// that imports them; office files still open in the editors.
@MainActor
final class SuiteRoutingTests: XCTestCase {
    private func file(_ name: String) -> URL { URL(fileURLWithPath: "/tmp/\(name)") }

    /// A model that keeps recents and granted folders in memory (as in the UI tests), apart from the user's.
    private func makeModel() -> AppModel {
        AppModel(environment: ["OFF42_UITEST_EXPORT_DIR": FileManager.default.temporaryDirectory.path])
    }

    func testEachFileAndLinkGoesToItsSection() {
        let model = makeModel()
        XCTAssertEqual(model.sections, AppSection.allCases)
        XCTAssertEqual(model.suiteSection(for: file("Invoice.eml")), .mail)
        XCTAssertEqual(model.suiteSection(for: file("Archive.MBOX")), .mail)
        XCTAssertEqual(model.suiteSection(for: file("Meeting.ics")), .calendar)
        XCTAssertEqual(model.suiteSection(for: file("Irina.vcf")), .com)
        XCTAssertEqual(model.suiteSection(for: URL(string: "webcal://example.org/basic.ics")!), .calendar)
        XCTAssertEqual(model.suiteSection(for: URL(string: "webcals://example.org/basic.ics")!), .calendar)
        XCTAssertEqual(model.suiteSection(for: URL(string: "com42://join/daily-standup")!), .com)
        // Office files and videos stay with the files home and editors.
        for name in ["Report.docx", "Book.xlsx", "Deck.pptx", "Scan.pdf", "Photo.png", "Clip.mp4", "Notes.md"] {
            XCTAssertNil(model.suiteSection(for: file(name)), name)
        }
        XCTAssertNil(model.suiteSection(for: URL(string: "https://example.org/page")!))
    }

    /// A store edition: its Info.plist names its sections (prepare-store-targets.py). The model reads them from a
    /// bundle written for the test.
    private func edition(_ name: String, _ sections: [String]) throws -> AppModel {
        let folder = FileManager.default.temporaryDirectory
            .appendingPathComponent("edition-\(name)-\(UUID().uuidString).bundle", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        addTeardownBlock { try? FileManager.default.removeItem(at: folder) }
        let info: [String: Any] = ["CFBundleIdentifier": "cc.off42.test.\(name.lowercased())", "CFBundleDisplayName": name,
                                   "OFF42Sections": sections]
        try PropertyListSerialization.data(fromPropertyList: info, format: .xml, options: 0)
            .write(to: folder.appendingPathComponent("Info.plist"))
        let bundle = try XCTUnwrap(Bundle(url: folder))
        XCTAssertEqual(bundle.object(forInfoDictionaryKey: "OFF42Sections") as? [String], sections)
        return AppModel(environment: ["OFF42_UITEST_EXPORT_DIR": FileManager.default.temporaryDirectory.path], bundle: bundle)
    }

    func testStoreEditionsKeepWhatTheyImport() throws {
        let com = try edition("COM42", ["com"])
        XCTAssertEqual(com.suiteSection(for: file("Meeting.ics")), .com, "COM42 joins the call an invitation links to")
        XCTAssertEqual(com.suiteSection(for: file("Contract.docx")), .com, "other files are offered to a chat")
        XCTAssertEqual(com.sections, [.com])
        let notes = try edition("NOT42", ["notes"])
        XCTAssertEqual(notes.suiteSection(for: file("Ideas.md")), .notes, "NOT42 imports Markdown as notes")
        let mail = try edition("EML42", ["mail"])
        XCTAssertEqual(mail.suiteSection(for: file("Invoice.eml")), .mail)
        let pdf = try edition("PDF42", ["pdf"])
        XCTAssertNil(pdf.suiteSection(for: file("Invoice.eml")), "an editor edition has no suite section")
        XCTAssertNil(pdf.suiteSection(for: file("Scan.pdf")))
    }

    func testRoutedURLWaitsForItsSectionAndIsTakenOnce() async {
        let model = makeModel()
        model.show(.documents)
        let invite = file("Meeting.ics")
        await model.open(url: invite)
        XCTAssertEqual(model.section, .calendar)
        XCTAssertEqual(model.suiteIncoming?.section, .calendar)
        XCTAssertNil(model.takeIncoming(for: .mail), "another section does not take it")
        XCTAssertEqual(model.takeIncoming(for: .calendar), invite)
        XCTAssertNil(model.takeIncoming(for: .calendar), "taken once")
        XCTAssertNil(model.notice, "no 'unsupported file' message")

        await model.open(url: URL(string: "com42://join/project")!)
        XCTAssertEqual(model.section, .com)
        XCTAssertEqual(model.takeIncoming(for: .com)?.absoluteString, "com42://join/project")
    }
}
