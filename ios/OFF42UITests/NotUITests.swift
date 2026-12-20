import XCTest

/// NOT42 in the combined OFF42 app (OFF42_UITEST_START=notes) on a fresh data folder per run (NOT42_DATA_DIR, under
/// the app's temporary folder) seeded with the Mac's welcome wall: the walls screen, the canvas with its cards, frame
/// and links, adding and editing a card in place, frames, checklists, links, pinch zoom, the Markdown list and a note's
/// editor; on iPad the sidebar, the Mac's dock and the Wall/List switch. Screenshots go to NOT42_SHOTS
/// (TEST_RUNNER_NOT42_SHOTS for xcodebuild) when set.
final class NotUITests: XCTestCase {
    private var app: XCUIApplication!

    override func setUpWithError() throws {
        continueAfterFailure = false
        // iPad in landscape: the combined app's sections, NOT42's walls column and the wall side by side.
        XCUIDevice.shared.orientation = UIDevice.current.userInterfaceIdiom == .pad ? .landscapeLeft : .portrait
    }

    override func tearDownWithError() throws {
        app?.terminate()
    }

    private var isPad: Bool { UIDevice.current.userInterfaceIdiom == .pad }

    private func launch(language: String = "en") {
        app = XCUIApplication()
        app.launchEnvironment["OFF42_UITEST_START"] = "notes"
        app.launchEnvironment["NOT42_DATA_DIR"] = "not42-uitest-\(UUID().uuidString.prefix(8))"
        app.launchArguments += ["-AppleLanguages", "(\(language))", "-AppleLocale", language == "en" ? "en_US" : language]
        app.launch()
    }

    private func element(_ id: String) -> XCUIElement { app.descendants(matching: .any)[id].firstMatch }

    private func all(_ id: String) -> XCUIElementQuery { app.descendants(matching: .any).matching(identifier: id) }

    @discardableResult
    private func wait(_ id: String, _ timeout: TimeInterval = 15, file: StaticString = #filePath, line: UInt = #line) -> XCUIElement {
        let e = element(id)
        XCTAssertTrue(e.waitForExistence(timeout: timeout), "\(id) did not appear", file: file, line: line)
        return e
    }

    private func waitUntil(_ timeout: TimeInterval = 10, _ message: @autoclosure () -> String, _ condition: () -> Bool,
                           file: StaticString = #filePath, line: UInt = #line) {
        let end = Date().addingTimeInterval(timeout)
        while Date() < end {
            if condition() { return }
            RunLoop.current.run(until: Date().addingTimeInterval(0.25))
        }
        XCTFail(message(), file: file, line: line)
    }

    private func card(_ title: String) -> XCUIElement {
        all("not-card").matching(NSPredicate(format: "label == %@", title)).firstMatch
    }

    private func shot(_ name: String) {
        let png = XCUIScreen.main.screenshot().pngRepresentation
        let attachment = XCTAttachment(data: png, uniformTypeIdentifier: "public.png")
        attachment.name = name
        attachment.lifetime = .keepAlways
        add(attachment)
        if let dir = ProcessInfo.processInfo.environment["NOT42_SHOTS"] {
            try? FileManager.default.createDirectory(atPath: dir, withIntermediateDirectories: true)
            try? png.write(to: URL(fileURLWithPath: dir).appendingPathComponent("\(isPad ? "ipad" : "iphone")-\(name).png"))
        }
    }

    /// iPhone: the walls screen opens the wall (iPad shows it at once).
    private func openWall() {
        if !isPad {
            let row = wait("not-wall-row")
            shot("1-walls")
            row.tap()
        }
        wait("not-canvas")
        waitUntil(10, "the welcome wall shows its three cards") { all("not-card").count == 3 }
    }

    // MARK: Both

    func testWelcomeWallAndEditingACardInPlace() {
        launch()
        openWall()
        XCTAssertEqual(all("not-group").count, 1, "the Getting Started frame")
        XCTAssertTrue(card("Ideas").exists)
        shot("2-wall")
        // A wide stage shows the Mac's dock (Note, Checklist…); a narrow one (iPhone, iPad beside sidebars) Add ▾.
        if element("not-dock-note").exists { element("not-dock-note").tap() } else { element("not-dock-add").tap() }
        let editor = wait("not-card-editor")
        XCTAssertTrue(editor.waitForExistence(timeout: 5))
        // The new card's title is selected: typing names it.
        app.typeText("Shopping")
        shot("3-editing")
        XCTAssertTrue(element("not-format-bold").exists, "the format bar on the keyboard")
        wait("not-format-done").tap()
        waitUntil(5, "a fourth card named Shopping") { all("not-card").count == 4 && card("Shopping").exists }
        XCTAssertFalse(element("not-card-editor").exists, "editing ended")
        XCTAssertTrue(element("not-dock").exists, "the dock is back after editing")
    }

    func testFrameChecklistAndLinkCard() {
        launch()
        openWall()
        element("not-dock-group").tap()
        let name = wait("not-group-name")
        name.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 12) + "Sprint\n")
        waitUntil(5, "a second frame named Sprint") { all("not-group").matching(NSPredicate(format: "label == 'Sprint'")).count == 1 }
        // Ticking a task on the card updates the Markdown.
        let tasks = all("not-task")
        XCTAssertGreaterThanOrEqual(tasks.count, 4)
        let open = tasks.element(boundBy: 1)
        XCTAssertFalse(open.isSelected)
        open.tap()
        waitUntil(5, "the task is ticked") { self.all("not-task").element(boundBy: 1).isSelected }
        // A link card from the sheet.
        if element("not-dock-link").exists {
            element("not-dock-link").tap()
        } else {
            element("not-dock-add").press(forDuration: 0.8)
            wait("not-add-link").tap()
        }
        let url = wait("not-link-url")
        url.tap()
        url.typeText("example.org/docs")
        wait("not-link-add").tap()
        waitUntil(5, "a link card for example.org") { self.card("example.org").exists }
        shot("4-frame-link")
    }

    func testPinchZoomAndConnect() {
        launch()
        openWall()
        let zoom = wait("not-zoom")
        let before = (zoom.value as? String) ?? zoom.label
        element("not-paper").pinch(withScale: 2.2, velocity: 2)
        waitUntil(5, "pinching changes the zoom") {
            let z = self.element("not-zoom")
            return ((z.value as? String) ?? z.label) != before
        }
        element("not-dock-connect").tap()
        wait("not-connect-hint")
        XCTAssertTrue(element("not-dock-connect").isSelected)
        element("not-dock-connect").tap()
        XCTAssertFalse(element("not-connect-hint").exists, "Connect toggles off")
    }

    func testListModeAndNoteEditor() {
        launch()
        openWall()
        if isPad { app.segmentedControls["not-mode"].buttons.element(boundBy: 1).tap() } else { element("not-dock-list").tap() }
        wait("not-list")
        waitUntil(5, "the wall's three notes in the list") { all("not-list-row").count == 3 }
        all("not-list-row").matching(NSPredicate(format: "label CONTAINS 'Ideas'")).firstMatch.tap()
        let text = wait("not-note-text")
        text.coordinate(withNormalizedOffset: CGVector(dx: 0.9, dy: 0.95)).tap()
        text.typeText("\nA new line")
        shot("5-note")
        if isPad {
            app.segmentedControls["not-note-mode"].buttons.element(boundBy: 1).tap()
        } else {
            if app.buttons["Done"].exists { app.buttons["Done"].firstMatch.tap() }
            app.segmentedControls["not-note-mode"].buttons.element(boundBy: 1).tap()
        }
        wait("not-note-preview")
        let line = app.staticTexts.matching(NSPredicate(format: "label CONTAINS 'A new line'")).firstMatch
        XCTAssertTrue(line.waitForExistence(timeout: 5), "the edit is in the preview")
    }

    // MARK: iPad

    func testTabletSidebarNewWall() throws {
        try XCTSkipIf(!isPad, "iPad layout")
        launch()
        openWall()
        wait("not-sidebar")
        element("not-new-wall").tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "the new wall's name is asked for")
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 10) + "Trip")
        app.alerts.buttons.element(boundBy: 1).tap()
        waitUntil(5, "the new wall in the sidebar") { self.app.staticTexts["Trip"].exists }
        XCTAssertTrue(wait("not-empty-note").exists, "a new wall offers its first actions")
        element("not-empty-checklist").tap()
        wait("not-card-editor")
        wait("not-format-done").tap()
        waitUntil(5, "the checklist card on the new wall") { all("not-card").count == 1 }
        shot("6-new-wall")
    }

    // MARK: iPhone

    func testPhoneNewWallOpensAtOnce() throws {
        try XCTSkipIf(isPad, "iPhone layout")
        launch()
        wait("not-new-wall").tap()
        let field = app.alerts.textFields.firstMatch
        XCTAssertTrue(field.waitForExistence(timeout: 5), "the new wall's name is asked for")
        field.typeText(String(repeating: XCUIKeyboardKey.delete.rawValue, count: 10) + "Trip")
        app.alerts.buttons.element(boundBy: 1).tap()
        wait("not-canvas")
        XCTAssertTrue(wait("not-empty-note").exists)
        XCTAssertTrue(app.navigationBars.staticTexts["Trip"].waitForExistence(timeout: 5), "the new wall's title")
    }

    func testExportWallAndNotesFolderSheet() {
        launch()
        openWall()
        wait("not-more").tap()
        XCTAssertTrue(element("not-import").waitForExistence(timeout: 5), "Import… in More")
        XCTAssertTrue(element("not-export-all").exists)
        element("not-export-wall").tap()
        // The system share sheet with the wall's ZIP (Save to Files, AirDrop, other apps).
        let sheet = app.otherElements["ActivityListView"]
        let saveToFiles = app.descendants(matching: .any).matching(NSPredicate(format: "label CONTAINS 'Save to Files'")).firstMatch
        waitUntil(10, "the share sheet opens") { sheet.exists || saveToFiles.exists }
        shot("7-export")
        let close = app.buttons.matching(NSPredicate(format: "label == 'Close' OR identifier == 'Close'")).firstMatch
        // iPhone: the sheet's Close; iPad: a tap outside the popover.
        if close.exists { close.tap() } else { app.coordinate(withNormalizedOffset: CGVector(dx: 0.3, dy: 0.85)).tap() }
        waitUntil(8, "the share sheet closes") { !sheet.exists && !saveToFiles.exists }

        wait("not-more").tap()
        wait("not-notes-folder").tap()
        XCTAssertTrue(wait("not-folder-choose").exists, "the notes folder can be chosen")
        XCTAssertTrue(element("not-folder-name").exists)
        shot("8-notes-folder")
        // The folder picker opens over the sheet (the system's Files browser).
        element("not-folder-choose").tap()
        let cancel = app.buttons["Cancel"].firstMatch
        XCTAssertTrue(cancel.waitForExistence(timeout: 10), "the system folder picker opens")
        shot("9-folder-picker")
        cancel.tap()
        wait("not-folder-done").tap()
    }
}
