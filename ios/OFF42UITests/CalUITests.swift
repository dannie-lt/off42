import XCTest

/// CAL42 in the combined OFF42 app (OFF42_UITEST_START=calendar) with the Mac's sample week (K42_SAMPLE=1, kept in a
/// temporary folder): the month and day list, the event detail with Join/Add COM42 call, creating, editing, deleting
/// with Undo, quick add, the day timeline, and on iPad the week grid with event cards in popovers.
final class CalUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        XCUIDevice.shared.orientation = .portrait
    }

    override func tearDownWithError() throws {
        app?.terminate()
    }

    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    private func launch() {
        app = XCUIApplication()
        app.launchEnvironment["OFF42_UITEST_START"] = "calendar"
        app.launchEnvironment["K42_SAMPLE"] = "1"
        app.launchArguments += ["-AppleLanguages", "(en)", "-AppleLocale", "en_US"]
        app.launch()
    }

    private func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }

    /// A button whose label contains `text` (rows and blocks combine their texts into one label).
    private func button(_ text: String) -> XCUIElement {
        app.buttons.matching(NSPredicate(format: "label CONTAINS %@", text)).firstMatch
    }

    private func todayKey() -> String {
        let c = Calendar.current.dateComponents([.year, .month, .day], from: Date())
        return String(format: "%04d-%02d-%02d", c.year!, c.month!, c.day!)
    }

    private func tapSegment(_ title: String) {
        let control = app.segmentedControls["cal-mode"]
        XCTAssertTrue(control.waitForExistence(timeout: 10), "the view switch")
        control.buttons[title].tap()
    }

    // MARK: iPhone

    func testPhoneMonthListAndEventDetail() throws {
        try XCTSkipIf(isPad, "iPhone layout")
        launch()
        XCTAssertTrue(element("cal-month-grid").waitForExistence(timeout: 15), "the month grid")
        element("cal-day-\(todayKey())").tap()
        let call = element("cal-event-s4")
        XCTAssertTrue(call.waitForExistence(timeout: 5), "today's sample call in the day list")
        XCTAssertTrue(element("cal-row-join-s4").exists, "Join for an event with a COM42 call")
        call.tap()
        XCTAssertTrue(element("cal-detail-title").waitForExistence(timeout: 5))
        XCTAssertEqual(element("cal-detail-title").label, "Project call")
        XCTAssertTrue(element("cal-join").exists, "Join in COM42")
        XCTAssertTrue(app.staticTexts["Max Petrov"].exists, "participants are listed")
    }

    func testPhoneCreateEditDeleteUndo() throws {
        try XCTSkipIf(isPad, "iPhone layout")
        launch()
        XCTAssertTrue(element("cal-new").waitForExistence(timeout: 15))
        element("cal-new").tap()
        let title = element("cal-edit-title")
        XCTAssertTrue(title.waitForExistence(timeout: 5), "the editor sheet")
        title.typeText("Dentist")
        element("cal-edit-add-call").tap()
        XCTAssertTrue(element("cal-edit-call").waitForExistence(timeout: 3), "the call link field after Add COM42 call")
        element("cal-edit-save").tap()

        let row = button("Dentist")
        XCTAssertTrue(row.waitForExistence(timeout: 5), "the new event in the day list")
        row.tap()
        XCTAssertEqual(element("cal-detail-title").label, "Dentist")
        XCTAssertTrue(element("cal-join").exists, "the added COM42 call is kept")

        element("cal-edit").tap()
        let field = element("cal-edit-title")
        XCTAssertTrue(field.waitForExistence(timeout: 5))
        field.tap()
        field.typeText(" visit")
        element("cal-edit-save").tap()
        XCTAssertTrue(app.staticTexts["Dentist visit"].waitForExistence(timeout: 5), "the edited title in the detail")

        element("cal-delete").tap()
        let confirm = element("cal-delete-confirm")
        XCTAssertTrue(confirm.waitForExistence(timeout: 5))
        confirm.tap()
        // The toast stays for 6 s; tap Undo first and check the list afterwards (queries are slow on a busy machine).
        let undo = element("cal-toast-action")
        XCTAssertTrue(undo.waitForExistence(timeout: 5), "deleted, with Undo in the toast")
        undo.tap()
        XCTAssertTrue(button("Dentist visit").waitForExistence(timeout: 5),
                      "Undo brings the event back")
    }

    func testPhoneQuickAddAndDayTimeline() throws {
        try XCTSkipIf(isPad, "iPhone layout")
        launch()
        let quick = element("cal-quick-field")
        XCTAssertTrue(quick.waitForExistence(timeout: 15))
        quick.tap()
        quick.typeText("Retro tomorrow at 13")
        XCTAssertTrue(element("cal-quick-understood").waitForExistence(timeout: 3), "what was understood shows before adding")
        XCTAssertTrue(element("cal-quick-understood").label.contains("Retro"))
        element("cal-quick-add").tap()
        XCTAssertTrue(element("cal-toast").waitForExistence(timeout: 5), "added")
        XCTAssertTrue(button("Retro").waitForExistence(timeout: 5),
                      "the selected day moved to the new event")

        tapSegment("Day")
        XCTAssertTrue(element("cal-timeline").waitForExistence(timeout: 5), "the day timeline")
        XCTAssertTrue(button("Retro").exists, "the event block")
        element("cal-next").tap()
        XCTAssertFalse(button("Retro").exists, "the next day")
    }

    func testPhoneAddCallToEventAndCalendarsSheet() throws {
        try XCTSkipIf(isPad, "iPhone layout")
        launch()
        XCTAssertTrue(element("cal-calendars").waitForExistence(timeout: 15))
        element("cal-calendars").tap()
        let work = element("cal-toggle-Work")
        XCTAssertTrue(work.waitForExistence(timeout: 5), "the calendars sheet")
        XCTAssertTrue(element("cal-settings-sync").exists, "device calendar sync (off until turned on)")
        XCTAssertEqual(element("cal-settings-sync").value as? String, "0")
        work.tap()
        element("cal-settings-done").tap()
        element("cal-day-\(todayKey())").tap()
        XCTAssertFalse(element("cal-event-s4").waitForExistence(timeout: 2), "the hidden Work calendar's events are not shown")

        element("cal-calendars").tap()
        element("cal-toggle-Work").tap()
        element("cal-settings-done").tap()
        XCTAssertTrue(element("cal-event-s4").waitForExistence(timeout: 5))
    }

    // MARK: iPad

    func testTabletWeekPopoverAndModes() throws {
        try XCTSkipIf(!isPad, "iPad layout")
        launch()
        tapSegment("Week")
        XCTAssertTrue(element("cal-timeline").waitForExistence(timeout: 10), "the week grid")
        let block = element("cal-event-s4")
        XCTAssertTrue(block.waitForExistence(timeout: 5), "today's sample call")
        block.tap()
        XCTAssertTrue(element("cal-join").waitForExistence(timeout: 5), "the event card opens next to the event")
        XCTAssertTrue(element("cal-edit").exists)
        element("cal-edit").tap()
        XCTAssertTrue(element("cal-edit-title").waitForExistence(timeout: 5), "Edit opens the editor sheet")
        element("cal-edit-cancel").tap()

        tapSegment("Month")
        XCTAssertTrue(element("cal-month-grid").waitForExistence(timeout: 5))
        tapSegment("Year")
        XCTAssertTrue(element("cal-year-month-1").waitForExistence(timeout: 5), "the year's months")
        element("cal-year-month-1").buttons.matching(NSPredicate(format: "isEnabled == true")).firstMatch.tap()
        XCTAssertTrue(element("cal-timeline").waitForExistence(timeout: 5), "a day picked in the year opens in Day view")
        XCTAssertTrue(app.segmentedControls["cal-mode"].buttons["Day"].isSelected)
    }
}
