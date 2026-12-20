import XCTest

/// EML42 on iPhone and iPad, driven in the combined OFF42 app (OFF42_UITEST_START=mail) with the Mac's sample inbox
/// (K42_SAMPLE=1, kept in a temporary folder): filters, reading with attachments and the Contact chip, quick reply with
/// Undo Send, Important/Archive with Undo, swipe Delete, search, compose and send; on iPad the three columns.
final class EmlUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDownWithError() throws { app?.terminate() }

    private func launch(language: String = "en", locale: String = "en_US") {
        app = XCUIApplication()
        app.launchEnvironment["OFF42_UITEST_START"] = "mail"
        app.launchEnvironment["K42_SAMPLE"] = "1"
        app.launchArguments += ["-AppleLanguages", "(\(language))", "-AppleLocale", locale]
        app.launch()
    }

    private func element(_ id: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: id).firstMatch
    }

    private func waitFor(_ e: XCUIElement, _ what: String, timeout: TimeInterval = 8, file: StaticString = #filePath, line: UInt = #line) {
        XCTAssertTrue(e.waitForExistence(timeout: timeout), "\(what) did not appear", file: file, line: line)
    }

    private func waitGone(_ e: XCUIElement, _ what: String, timeout: TimeInterval = 6, file: StaticString = #filePath, line: UInt = #line) {
        let gone = expectation(for: NSPredicate(format: "exists == false"), evaluatedWith: e)
        XCTAssertEqual(XCTWaiter.wait(for: [gone], timeout: timeout), .completed, "\(what) is still there", file: file, line: line)
    }

    private func row(_ id: String) -> XCUIElement { element("eml-row-\(id)") }

    // MARK: iPhone

    func testPhoneMailFlows() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom == .pad, "Phone flows run on an iPhone")
        launch()
        // Opens on Inbox (not the mailboxes list) with the sample inbox.
        waitFor(row("s1"), "the sample inbox")
        XCTAssertTrue(row("s5").exists)

        // All / Unread / Attachments tabs.
        element("eml-filter-unread").tap()
        waitGone(row("s3"), "a read message under Unread")
        XCTAssertTrue(row("s2").exists)
        element("eml-filter-attachments").tap()
        waitGone(row("s2"), "a message without attachments")
        XCTAssertTrue(row("s1").exists)
        element("eml-filter-all").tap()
        waitFor(row("s3"), "all messages again")

        // Reading: subject, the attachment right under the text, the Contact chip with call / write / meeting.
        row("s1").tap()
        waitFor(element("eml-subject"), "the reader")
        XCTAssertEqual(element("eml-subject").label, "Supply contract No. 17 — changes")
        XCTAssertTrue(element("eml-attachment-0").exists)
        XCTAssertTrue(element("eml-attachment-0").frame.minY > element("eml-subject").frame.maxY)
        XCTAssertTrue(element("eml-archive").isHittable, "message actions sit in the bottom toolbar")
        element("eml-contact-chip").tap()
        waitFor(element("eml-person-call"), "the sender card")
        XCTAssertTrue(element("eml-person-meeting").exists)
        XCTAssertTrue(element("eml-person-write").exists)
        app.swipeDown(velocity: .fast)
        waitGone(element("eml-person-call"), "the sender card")

        // Quick reply, sent with Undo Send; Undo puts the text back in the field.
        let reply = element("eml-quick-reply")
        reply.tap()
        reply.typeText("On my way")
        // The simulator keyboard can still be delivering keys: send once the whole text is in the field.
        let typed = NSPredicate(format: "value == %@", "On my way")
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: typed, object: reply)], timeout: 5), .completed)
        let send = element("eml-quick-send")
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: NSPredicate(format: "enabled == true"), object: send)], timeout: 3), .completed)
        send.tap()
        waitFor(element("eml-toast"), "the Sending… toast")
        element("eml-toast-action").tap()
        XCTAssertEqual(reply.value as? String, "On my way")
        if app.keyboards.firstMatch.exists { element("eml-body").tap() }
        waitGone(app.keyboards.firstMatch, "the keyboard after a tap on the message")

        // Important, then Archive: back to the list, the message left Inbox; Undo returns it.
        XCTAssertEqual(element("eml-flag").label, "Mark as Important")
        element("eml-flag").tap()
        // A bottom-bar button does not carry the Selected trait across to UIKit; its label states the toggle.
        let flagged = NSPredicate(format: "label == %@", "Remove from Important")
        XCTAssertEqual(XCTWaiter().wait(for: [XCTNSPredicateExpectation(predicate: flagged, object: element("eml-flag"))], timeout: 4), .completed)
        element("eml-archive").tap()
        waitFor(element("eml-list"), "the list after Archive")
        waitFor(element("eml-toast-action"), "Undo after Archive")
        XCTAssertFalse(row("s1").exists, "the archived message left Inbox")
        element("eml-toast-action").tap()
        waitFor(row("s1"), "the message after Undo")

        // Swipe Delete.
        row("s4").swipeLeft()
        let delete = element("eml-swipe-delete")
        waitFor(delete, "the swipe Delete action")
        delete.tap()
        waitGone(row("s4"), "the deleted message")

        // Search.
        let search = app.searchFields.firstMatch
        if !search.exists { app.swipeDown() }
        waitFor(search, "the search field")
        search.tap()
        search.typeText("Budget")
        waitGone(row("s3"), "a message that does not match")
        XCTAssertTrue(row("s2").exists)
        // The search bar's own dismiss button: "Cancel" before iOS 26, a "Close" glass button on iOS 26.
        let cancel = app.buttons["Cancel"].firstMatch
        (cancel.exists ? cancel : app.buttons["Close"].firstMatch).tap()
        waitFor(row("s3"), "all messages after search")

        // Select two messages for an .mbox export; Done leaves select mode.
        element("eml-list-more").tap()
        waitFor(app.buttons["Select Messages"].firstMatch, "the list menu")
        app.buttons["Select Messages"].firstMatch.tap()
        waitFor(element("eml-select-done"), "select mode")
        XCTAssertFalse(element("eml-selection-export").isEnabled, "nothing to export before a pick")
        row("s3").tap()
        row("s5").tap()
        waitFor(app.navigationBars.staticTexts["Selected: 2"].firstMatch, "the count of picked messages")
        XCTAssertTrue(element("eml-selection-export").isEnabled)
        XCTAssertTrue(element("eml-selection-archive").isEnabled)
        element("eml-select-done").tap()
        waitGone(element("eml-select-done"), "select mode")

        // Compose and send (no network: the sample account has no password, the message waits in Outbox).
        element("eml-compose").tap()
        let to = element("eml-compose-to")
        waitFor(to, "the compose sheet")
        to.tap()
        to.typeText("alexey@example.com")
        element("eml-compose-subject").tap()
        element("eml-compose-subject").typeText("Numbers")
        element("eml-compose-send").tap()
        waitGone(to, "the compose sheet")
        waitFor(element("eml-toast"), "the Sending… toast")
    }

    func testPhoneMailboxesAndRussian() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom == .pad, "Phone flows run on an iPhone")
        launch(language: "ru", locale: "ru_RU")
        waitFor(row("s1"), "the sample inbox")
        // One back button only (the mail list is not a second navigation level inside OFF42's own stack).
        XCTAssertEqual(app.buttons.matching(identifier: "BackButton").count, 1, "a single back chevron over the Inbox")
        XCTAssertTrue(app.navigationBars.firstMatch.staticTexts["Входящие"].exists || app.navigationBars.firstMatch.buttons["Входящие"].exists)
        XCTAssertTrue(element("eml-filter-unread").label.contains("Непрочитанные"))
        // Other mailboxes from the title menu (the combined app has no mailboxes column): Important is empty,
        // Contacts opens the shared address book.
        openMailboxMenu("Входящие")
        app.buttons["Важные"].firstMatch.tap()
        waitFor(element("eml-empty-list"), "the empty Important mailbox")
        openMailboxMenu("Важные")
        app.buttons["Контакты"].firstMatch.tap()
        waitFor(element("eml-contact-add"), "the contacts list")
    }

    private func openMailboxMenu(_ title: String) {
        element("eml-mailboxes-menu").tap()
    }

    // MARK: iPad

    func testTabletThreeColumns() throws {
        try XCTSkipIf(UIDevice.current.userInterfaceIdiom != .pad, "Three columns are checked on an iPad")
        XCUIDevice.shared.orientation = .landscapeLeft
        launch()
        // In the combined app the OFF42 sidebar is the first column; the mailboxes are a menu above the list.
        waitFor(element("eml-mailboxes-menu"), "the mailboxes menu")
        waitFor(row("s1"), "the list column")
        // The first message is open beside the list, with actions in the navigation bar and the reply bar below.
        waitFor(element("eml-subject"), "the reading column")
        XCTAssertTrue(element("eml-quick-reply").exists)
        XCTAssertTrue(element("eml-archive").exists)
        XCTAssertGreaterThan(element("eml-subject").frame.minX, row("s1").frame.maxX - 1)

        row("s2").tap()
        waitFor(app.staticTexts["Budget 2027 — final version"], "the second message")
        element("eml-archive").tap()
        waitGone(row("s2"), "the archived message")
        XCTAssertTrue(element("eml-subject").exists, "the next message opens")
        element("eml-mailboxes-menu").tap()
        app.buttons["Archive"].firstMatch.tap()
        waitFor(row("s2"), "the message in Archive")
        XCUIDevice.shared.orientation = .portrait
    }
}
