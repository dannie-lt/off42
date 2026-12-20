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
        XCTAssertTrue(app.descendants(matching: .any).matching(NSPredicate(format: "label == 'Save to Files'")).firstMatch
            .waitForExistence(timeout: 10), "the contacts go to the share sheet as a vCard")
        shot("contacts-exchange")
        app.terminate()
        app.launch()

        tab("Calls")
        element("com-calls-schedule").tap()
        sleep(3)
        shot("schedule-call")
        let editor = app.descendants(matching: .any).matching(NSPredicate(format: "label == 'New Event' OR label == 'Add'")).firstMatch
        XCTAssertTrue(editor.waitForExistence(timeout: 10), "the system event editor opens")
        shot("schedule-call")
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
