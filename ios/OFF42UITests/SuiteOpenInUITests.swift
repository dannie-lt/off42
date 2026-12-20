import XCTest

/// "Open in" for the communication sections of the combined OFF42 app: a mail message (.eml), a calendar (.ics) and
/// a contact card (.vcf), written by the test, are opened from the Documents section through the same path as Files
/// and other apps (OFF42_UITEST_OPEN → AppModel.open(url:)) and must land, imported, in EML42, CAL42 and COM42.
/// K42_SAMPLE=1 keeps every store in a temporary folder; nothing is sent and no system contacts or calendars are read.
final class SuiteOpenInUITests: XCTestCase {
    private var app: XCUIApplication!
    private var folder: URL!

    override func setUpWithError() throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("open-in-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
    }

    override func tearDownWithError() throws {
        app?.terminate()
        if let folder { try? FileManager.default.removeItem(at: folder) }
    }

    private func write(_ name: String, _ text: String) throws -> URL {
        let url = folder.appendingPathComponent(name)
        try Data(text.replacingOccurrences(of: "\n", with: "\r\n").utf8).write(to: url)
        return url
    }

    private func launch(open url: URL) {
        app = XCUIApplication()
        app.launchEnvironment["OFF42_UITEST_START"] = "documents"
        app.launchEnvironment["OFF42_UITEST_OPEN"] = url.path
        app.launchEnvironment["K42_SAMPLE"] = "1"
        app.launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
    }

    private func text(containing s: String) -> XCUIElement {
        app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS %@", s)).firstMatch
    }

    func testMailMessageOpensInEML42() throws {
        let eml = try write("Open in test.eml", """
        From: Open In Tester <tester@example.org>
        To: me@example.org
        Subject: Routed message 4217
        Date: Sun, 20 Dec 2026 09:00:00 +0000
        Message-ID: <open-in-4217@example.org>
        MIME-Version: 1.0
        Content-Type: text/plain; charset=utf-8

        This message came in through Open In.
        """)
        launch(open: eml)
        let subject = app.descendants(matching: .any)["eml-subject"].firstMatch
        XCTAssertTrue(subject.waitForExistence(timeout: 15), "the imported message opens in the mail section")
        XCTAssertEqual(subject.label, "Routed message 4217")
        XCTAssertFalse(text(containing: "unsupported").exists, "no 'unsupported file' notice")
    }

    func testCalendarFileImportsIntoCAL42() throws {
        let day = Calendar.current.dateComponents([.year, .month, .day], from: Date())
        let stamp = String(format: "%04d%02d%02d", day.year!, day.month!, day.day!)
        let ics = try write("Open in test.ics", """
        BEGIN:VCALENDAR
        VERSION:2.0
        PRODID:-//OFF42//UI test//EN
        BEGIN:VEVENT
        UID:open-in-4217@example.org
        DTSTAMP:\(stamp)T080000Z
        DTSTART:\(stamp)T150000
        DTEND:\(stamp)T160000
        SUMMARY:Routed event 4217
        END:VEVENT
        END:VCALENDAR
        """)
        launch(open: ics)
        XCTAssertTrue(text(containing: "Imported 1").waitForExistence(timeout: 15), "the calendar section reports the import")
        XCTAssertTrue(text(containing: "Routed event 4217").waitForExistence(timeout: 10), "the event is in today's list")
    }

    func testContactCardImportsIntoCOM42() throws {
        let vcf = try write("Open in test.vcf", """
        BEGIN:VCARD
        VERSION:3.0
        FN:Routed Contact 4217
        N:Contact 4217;Routed;;;
        EMAIL:routed@example.org
        END:VCARD
        """)
        launch(open: vcf)
        // The calls section shows its Contacts tab with the imported person (the "Contacts added" toast is brief).
        XCTAssertTrue(app.staticTexts["Routed Contact 4217"].waitForExistence(timeout: 15), "the contact is listed")
        XCTAssertTrue(app.staticTexts["routed@example.org"].exists)
        XCTAssertTrue(app.descendants(matching: .any)["com-tab-contacts"].firstMatch.isSelected, "Contacts tab")
    }
}
