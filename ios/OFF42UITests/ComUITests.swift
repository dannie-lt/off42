import XCTest

/// COM42 on iPhone and iPad in the combined OFF42 app (OFF42_UITEST_START=com) with the Mac's sample conversation
/// (K42_SAMPLE=1, offline): the chat with its cards, sending, the call screen and its controls, minimising, the calls
/// history, joining by link and the contacts. The sample call is offline (no relay, no camera in the simulator).
final class ComUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
        // COM_APP=cc.off42.com42 drives the installed COM42 app itself (screenshots of the store app).
        app = ProcessInfo.processInfo.environment["COM_APP"].map { XCUIApplication(bundleIdentifier: $0) } ?? XCUIApplication()
        app.launchEnvironment["OFF42_UITEST_START"] = "com"
        app.launchEnvironment["K42_SAMPLE"] = "1"
        // The other tests start with the terms of use accepted; testTerms… run without (the sample data starts fresh).
        app.launchEnvironment["COM42_TERMS"] = "accepted"
        let language = ProcessInfo.processInfo.environment["COM_LANG"] ?? "en"
        app.launchArguments += ["-AppleLanguages", "(\(language))", "-AppleLocale", language == "en" ? "en_US" : language]
        app.launch()
    }

    override func tearDownWithError() throws { app?.terminate() }

    private func element(_ identifier: String) -> XCUIElement {
        app.descendants(matching: .any).matching(identifier: identifier).firstMatch
    }

    /// Screenshots for review when COM_SHOTS (TEST_RUNNER_COM_SHOTS for xcodebuild) names a folder.
    private func shot(_ name: String) {
        guard let dir = ProcessInfo.processInfo.environment["COM_SHOTS"] else { return }
        let idiom = UIDevice.current.userInterfaceIdiom == .pad ? "ipad" : "iphone"
        let lang = ProcessInfo.processInfo.environment["COM_LANG"] ?? "en"
        let url = URL(fileURLWithPath: dir).appendingPathComponent("\(idiom)-\(lang)-\(name).png")
        try? XCUIScreen.main.screenshot().pngRepresentation.write(to: url)
    }

    private func openSampleChat() {
        let row = element("com-room-dm-demo")
        XCTAssertTrue(row.waitForExistence(timeout: 10), "the sample chat is listed")
        row.tap()
        XCTAssertTrue(element("com-composer").waitForExistence(timeout: 5), "the chat opens")
    }

    private func tab(_ title: String) {
        let segment = app.segmentedControls.buttons[title]
        XCTAssertTrue(segment.waitForExistence(timeout: 5), "\(title) tab")
        segment.tap()
    }

    func testChatShowsTheMacCardsAndSends() {
        openSampleChat()
        XCTAssertTrue(element("com-file-card").waitForExistence(timeout: 5), "file card")
        XCTAssertTrue(app.staticTexts["Contract_17_edits.docx"].exists)
        XCTAssertTrue(app.staticTexts["opens in DOC42"].exists || app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'DOC42'")).firstMatch.exists)
        XCTAssertTrue(element("com-invite-card").exists, "calendar invitation card")
        XCTAssertTrue(app.staticTexts["Project call"].exists)
        XCTAssertTrue(element("com-invite-open").exists, "Open in CAL42")
        XCTAssertTrue(element("com-missed-call").exists, "missed call card")
        XCTAssertTrue(element("com-call-back").exists, "Call Back")
        shot("chat")

        // Suggest another time fills the composer; sending adds the message.
        element("com-invite-suggest").tap()
        let field = element("com-composer")
        XCTAssertTrue((field.value as? String ?? "").contains("Project call"))
        element("com-send").tap()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'another time'")).firstMatch.waitForExistence(timeout: 5))
        let left = field.value as? String ?? ""
        XCTAssertTrue(left.isEmpty || left == "Message Irina Sokolova", "the composer is empty again")
    }

    func testCallScreenControlsMinimiseAndEnd() {
        openSampleChat()
        element("com-chat-video").tap()
        XCTAssertTrue(element("com-call-mic").waitForExistence(timeout: 5), "call screen")
        let mic = element("com-call-mic")
        XCTAssertTrue(mic.waitForExistence(timeout: 5))
        XCTAssertEqual(mic.label, "Mute")
        mic.tap()
        XCTAssertEqual(element("com-call-mic").label, "Unmute", "the mic control follows the muted state")
        XCTAssertTrue(element("com-call-camera").exists)
        XCTAssertTrue(element("com-call-end").exists)
        XCTAssertTrue(element("com-call-route").exists, "audio route picker")
        shot("call")

        // Participants sheet lists the user.
        element("com-call-people").tap()
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS '(you)'")).firstMatch.waitForExistence(timeout: 5))
        app.buttons["Done"].firstMatch.tap()

        // Minimise: the bar over the chats keeps the call; back to the call; end.
        element("com-call-minimize").tap()
        XCTAssertTrue(element("com-call-capsule").waitForExistence(timeout: 5), "minimised call bar")
        shot("call-minimised")
        XCTAssertTrue(element("com-composer").isHittable, "the chat is usable while the call is minimised")
        element("com-capsule-expand").tap()
        XCTAssertTrue(element("com-call-mic").waitForExistence(timeout: 5))
        element("com-call-end").tap()
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: element("com-call-end"))
        waitForExpectations(timeout: 5)
    }

    func testCallsHistoryCallBackAndJoinByLink() {
        tab("Calls")
        XCTAssertTrue(element("com-calls-new").waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Missed voice call"].exists, "the missed call is in the history")
        XCTAssertTrue(app.staticTexts["The call ended: everyone left."].exists)
        shot("calls")

        element("com-calls-join").tap()
        let field = element("com-join-field")
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("https://com.off42.cc/join/design-review")
        XCTAssertTrue(app.staticTexts["/join/design-review"].waitForExistence(timeout: 3))
        element("com-join-go").tap()
        XCTAssertTrue(element("com-call-end").waitForExistence(timeout: 5))
        shot("call-joined")
        XCTAssertTrue(app.staticTexts["Design Review"].firstMatch.waitForExistence(timeout: 3), "the room is named after the link")
        element("com-call-end").tap()
    }

    func testContactsListsPeopleOnCOM42AndInvitations() {
        tab("Contacts")
        XCTAssertTrue(element("com-import-contacts").waitForExistence(timeout: 5))
        XCTAssertTrue(app.staticTexts["Irina Sokolova"].exists)
        XCTAssertTrue(element("com-contact-video").exists, "people on COM42 can be called")
        XCTAssertTrue(app.staticTexts["Marta Jankowska"].exists)
        XCTAssertTrue(element("com-contact-invite").exists, "others are invited")
        shot("contacts")
        element("com-contact-message").tap()
        XCTAssertTrue(element("com-composer").waitForExistence(timeout: 5), "Message opens the chat")
    }

    /// Blocking and reporting: block Irina from a message (her messages become one hidden line, Show reveals one),
    /// the report sheet with its reasons and Mail step (cancelled: nothing is sent), unblock from Settings.
    func testBlockUnblockAndReport() {
        openSampleChat()
        let text = app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'contract edits'")).firstMatch
        XCTAssertTrue(text.waitForExistence(timeout: 5))
        text.press(forDuration: 1.2)
        let block = app.buttons["Block"].firstMatch
        XCTAssertTrue(block.waitForExistence(timeout: 5), "Block in the message's menu")
        XCTAssertTrue(app.buttons["Report"].firstMatch.exists, "Report in the message's menu")
        block.tap()
        let confirm = app.alerts.buttons["Block"].firstMatch
        XCTAssertTrue(confirm.waitForExistence(timeout: 5), "blocking asks first")
        XCTAssertTrue(app.alerts.staticTexts["Block Irina Sokolova?"].exists)
        confirm.tap()
        XCTAssertTrue(element("com-blocked-message").waitForExistence(timeout: 5), "her messages are hidden")
        XCTAssertFalse(text.exists, "the message text is gone")
        XCTAssertEqual(app.descendants(matching: .any).matching(identifier: "com-blocked-message").count, 3,
                       "all three of her messages are hidden, the user's own is not")
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS '20 January'")).firstMatch.exists)
        shot("blocked")
        app.buttons.matching(identifier: "com-blocked-show").firstMatch.tap()
        XCTAssertTrue(text.waitForExistence(timeout: 5), "Show reveals that message")

        // Report from the chat's More menu: reasons, details, Continue in Mail; cancelled here.
        element("com-chat-more").tap()
        XCTAssertTrue(app.buttons["Unblock"].firstMatch.waitForExistence(timeout: 5), "a blocked person's menu offers Unblock")
        app.buttons["Report"].firstMatch.tap()
        XCTAssertTrue(app.navigationBars["Report Irina Sokolova"].waitForExistence(timeout: 5), "report sheet")
        for reason in ["Spam", "Harassment or hate", "Sexual content", "Violence or threats", "Illegal content", "Something else"] {
            XCTAssertTrue(app.buttons[reason].exists, reason)
        }
        app.buttons["Violence or threats"].tap()
        XCTAssertTrue(app.buttons["Continue in Mail"].exists)
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'info@dnn.cc'")).firstMatch.exists)
        XCTAssertFalse(element("com-report-block").exists, "no second block for a blocked person")
        shot("report")
        element("com-report-cancel").tap()

        // Settings list the blocked person; Unblock brings her messages back.
        app.navigationBars.buttons.element(boundBy: 0).tap()
        let settings = element("com-settings")
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        let unblock = element("com-unblock-u-irina")
        XCTAssertTrue(unblock.waitForExistence(timeout: 5), "Blocked People lists Irina")
        unblock.tap()
        XCTAssertTrue(element("com-blocked-none").waitForExistence(timeout: 5), "the list is empty again")
        element("com-sheet-close").tap()
        openSampleChat()
        XCTAssertTrue(text.waitForExistence(timeout: 5), "her messages are shown again")
        XCTAssertFalse(element("com-blocked-message").exists)
    }

    /// Other apps: the chat exports as text through the share sheet, contacts import and export as vCard, a call is
    /// scheduled in the system calendar editor with the room's link.
    func testChatsContactsAndCallsGoToOtherApps() {
        openSampleChat()
        element("com-chat-more").tap()
        XCTAssertTrue(app.buttons["Export Chat as PDF"].waitForExistence(timeout: 5))
        XCTAssertTrue(app.buttons["Schedule Call…"].exists)
        app.buttons["Export Chat as Text"].tap()
        let sheet = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Save to Files' OR identifier == 'ActivityListView'")).firstMatch
        XCTAssertTrue(sheet.waitForExistence(timeout: 10), "the share sheet offers the exported chat")
        shot("export-share")
        app.terminate()
        app.launch()

        tab("Contacts")
        let menu = app.buttons["Import & Export"]
        XCTAssertTrue(menu.waitForExistence(timeout: 5), "Import & Export menu")
        menu.tap()
        shot("contacts-menu")
        // Menu items are found by their titles (SwiftUI menus do not carry identifiers into the system menu).
        XCTAssertTrue(app.buttons["Choose from Contacts…"].waitForExistence(timeout: 5), "Choose from Contacts")
        XCTAssertTrue(app.buttons["Import vCard File…"].exists, "Import vCard File")
        XCTAssertTrue(app.buttons["Export All as vCard"].exists, "Export All as vCard")
        app.buttons["Export All as vCard"].tap()
        // The share sheet's own actions are titled by the system in the simulator's language, not the app's
        // (-AppleLanguages reaches only the app): "Save to Files" on an English simulator, "Сохранить в Файлах" on a
        // Russian one. The file's caption is the app's name for it (Contacts.vcf / Контакты.vcf).
        let sharedFile = app.descendants(matching: .any)
            .matching(NSPredicate(format: "identifier == 'LP.CaptionBar.TopCaption' AND label IN %@", ["Contacts", "Контакты"])).firstMatch
        XCTAssertTrue(sharedFile.waitForExistence(timeout: 10), "the contacts go to the share sheet as a vCard")
        // The system joins the Russian title with a no-break space ("в\u{00A0}Файлах"), hence the \\s+ pattern.
        let saveToFiles = NSPredicate(format: "label MATCHES %@", "Save\\s+to\\s+Files|Сохранить\\s+в\\s+Файлах")
        XCTAssertTrue(app.cells.matching(saveToFiles).firstMatch.waitForExistence(timeout: 10), "the share sheet offers Save to Files")
        shot("contacts-exchange")
        app.terminate()
        app.launch()

        tab("Calls")
        element("com-calls-schedule").tap()
        sleep(3)
        shot("schedule-call")
        // The editor is titled in the simulator's language ("New Event" / "Новое событие"); its controls carry
        // fixed identifiers, and the event's title is the app's.
        let editor = app.descendants(matching: .any).matching(identifier: "add-button").firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 10), "the system event editor opens")
        XCTAssertEqual(app.descendants(matching: .any).matching(identifier: "title-field").firstMatch.value as? String, "COM42",
                       "the event is named after the app")
        shot("schedule-call")
    }

    /// Relaunches the sample without accepted terms of use (as a new user or a guest).
    private func relaunchWithoutTerms() {
        app.terminate()
        app.launchEnvironment["COM42_TERMS"] = nil
        app.launch()
    }

    private func label(_ text: String) -> XCUIElement {
        app.staticTexts.matching(NSPredicate(format: "label == %@", text)).firstMatch
    }

    /// The terms of use come before the first message and call: Cancel sends nothing and keeps the draft, a call is not
    /// started, I Agree sends the waiting message once; later messages and calls are not interrupted; Settings show the
    /// accepted version and the link to the site.
    func testTermsAreAcceptedBeforeTheFirstMessageAndCall() {
        relaunchWithoutTerms()
        openSampleChat()
        let field = element("com-composer")
        field.tap()
        field.typeText("Terms check one")
        element("com-send").tap()
        let agree = element("com-terms-agree")
        XCTAssertTrue(agree.waitForExistence(timeout: 5), "the terms come before the first message")
        XCTAssertTrue(app.navigationBars["COM42 Terms of Use"].exists, "the sheet's title")
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS 'info@dnn.cc'")).firstMatch.exists,
                      "the summary names the report address")
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS '13 and over'")).firstMatch.exists, "the minimum age")
        XCTAssertTrue(app.staticTexts.containing(NSPredicate(format: "label CONTAINS '24 hours'")).firstMatch.exists, "the response target")
        XCTAssertTrue(element("com-terms-link").exists, "the link to the full terms")
        shot("terms")
        element("com-terms-cancel").tap()
        XCTAssertTrue(agree.waitForNonExistence(timeout: 5), "Cancel closes the terms")
        XCTAssertFalse(label("Terms check one").exists, "Cancel sends nothing")
        XCTAssertEqual(field.value as? String, "Terms check one", "Cancel keeps the draft")

        element("com-chat-video").tap()
        XCTAssertTrue(agree.waitForExistence(timeout: 5), "a call asks for the terms too")
        element("com-terms-cancel").tap()
        XCTAssertTrue(agree.waitForNonExistence(timeout: 5))
        XCTAssertFalse(element("com-call-mic").exists, "Cancel starts no call")

        element("com-send").tap()
        XCTAssertTrue(agree.waitForExistence(timeout: 5))
        agree.tap()
        XCTAssertTrue(label("Terms check one").waitForExistence(timeout: 5), "I Agree sends the waiting message")
        XCTAssertEqual(app.staticTexts.matching(NSPredicate(format: "label == 'Terms check one'")).count, 1, "sent once")
        let left = field.value as? String ?? ""
        XCTAssertTrue(left.isEmpty || left == "Message Irina Sokolova", "the composer is empty again")

        field.tap()
        field.typeText("Terms check two")
        element("com-send").tap()
        XCTAssertTrue(label("Terms check two").waitForExistence(timeout: 5), "the next message is sent at once")
        XCTAssertFalse(agree.exists, "accepted terms are not asked again")
        element("com-chat-video").tap()
        XCTAssertTrue(element("com-call-mic").waitForExistence(timeout: 5), "a call starts without asking again")
        XCTAssertFalse(agree.exists)
        element("com-call-end").tap()

        app.navigationBars.buttons.element(boundBy: 0).tap()
        let settings = element("com-settings")
        XCTAssertTrue(settings.waitForExistence(timeout: 5))
        settings.tap()
        let status = element("com-terms-status")
        XCTAssertTrue(status.waitForExistence(timeout: 5), "Settings show the terms")
        XCTAssertTrue(status.label.contains("December 20, 2026") && status.label.contains("accepted on"), status.label)
        XCTAssertTrue(element("com-terms-settings-link").exists, "the link in Settings")
        shot("terms-settings")
    }

    /// Joining by link (a sheet closes, then the terms open), as a guest: the room's call starts after I Agree.
    func testTermsBeforeJoiningByLink() {
        relaunchWithoutTerms()
        tab("Calls")
        element("com-calls-join").tap()
        let field = element("com-join-field")
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText("https://com.off42.cc/join/terms-room")
        element("com-join-go").tap()
        let agree = element("com-terms-agree")
        XCTAssertTrue(agree.waitForExistence(timeout: 8), "the terms open after the join sheet closes")
        XCTAssertFalse(element("com-call-end").exists, "the call waits for the terms")
        agree.tap()
        XCTAssertTrue(element("com-call-end").waitForExistence(timeout: 8), "I Agree joins the call")
        XCTAssertTrue(app.staticTexts["Terms Room"].firstMatch.waitForExistence(timeout: 3), "the room is named after the link")
        element("com-call-end").tap()
    }

    /// A screenshot walk through the screens in any language (COM_LANG) and appearance; identifiers only.
    func testScreenshotTour() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["COM_SHOTS"] == nil, "screenshots only")
        shot("chats")
        openSampleChat()
        shot("chat")
        element("com-chat-voice").tap()
        sleep(2)
        shot("call-voice")
        XCTAssertTrue(element("com-call-mic").waitForExistence(timeout: 5))
        element("com-call-mic").tap()
        element("com-call-people").tap()
        sleep(1)
        shot("call-people")
        app.swipeDown(velocity: .fast)
        sleep(1)
        if element("com-call-minimize").exists { element("com-call-minimize").tap() }
        XCTAssertTrue(element("com-call-capsule").waitForExistence(timeout: 5))
        shot("call-minimised")
        element("com-capsule-end").tap()
        sleep(1)
        element("com-attach").tap()
        sleep(1)
        shot("attach-menu")
    }

    /// One real call on the relay (COM_LIVE=1 only; it creates a throwaway room on com.off42.cc): the COM42 app opens
    /// the relay's call page, joins, the native controls follow the page, and ending leaves the room.
    func testLiveCallOnRelay() throws {
        try XCTSkipIf(ProcessInfo.processInfo.environment["COM_LIVE"] != "1", "live relay check only on request")
        app.terminate()
        let com = XCUIApplication(bundleIdentifier: "cc.off42.com42")
        com.launchArguments += ["-AppleLanguages", "(en)"]
        com.launch()
        app = com
        addUIInterruptionMonitor(withDescription: "permissions") { alert in
            for title in ["Allow", "OK"] where alert.buttons[title].exists { alert.buttons[title].tap(); return true }
            return false
        }
        tab("Calls")
        element("com-calls-new-voice").tap()
        // The real app asks for the terms of use the first time.
        if element("com-terms-agree").waitForExistence(timeout: 5) { element("com-terms-agree").tap() }
        XCTAssertTrue(element("com-call-end").waitForExistence(timeout: 10))
        com.tap()
        let status = element("com-call-status")
        let joined = NSPredicate(format: "label == 'Waiting for others to join' OR label MATCHES '[0-9][0-9]:[0-9][0-9]'")
        expectation(for: joined, evaluatedWith: status)
        waitForExpectations(timeout: 30)
        sleep(3)
        shot("live-call")
        element("com-call-mic").tap()
        sleep(2)
        shot("live-call-muted")
        XCTAssertEqual(element("com-call-mic").label, "Unmute", "the page's mute state comes back to the native control")
        element("com-call-end").tap()
        let gone = NSPredicate(format: "exists == false")
        expectation(for: gone, evaluatedWith: element("com-call-end"))
        waitForExpectations(timeout: 10)
    }
}
