import EventKit
import XCTest
@testable import OFF42

/// CAL42 for iPhone and iPad: the model ported from the Mac (Sources/CAL42) — the stored JSON shape the Mac reads,
/// `.ics` export/import, repeating and all-day occurrences, quick add, lanes, COM42 links, subscriptions and the
/// store's add/edit/delete with Undo.
@MainActor
final class CalTests: XCTestCase {
    private var dir: URL!
    private var defaults: UserDefaults!

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("cal-tests-\(UUID().uuidString)", isDirectory: true)
        defaults = UserDefaults(suiteName: "cal-tests-\(UUID().uuidString)")
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    private var vilnius: Calendar {
        var c = Calendar(identifier: .gregorian)
        c.timeZone = TimeZone(identifier: "Europe/Vilnius")!
        c.firstWeekday = 2
        return c
    }

    private func at(_ d: Int, _ h: Int, _ m: Int = 0, month: Int = 12) -> Date {
        vilnius.date(from: DateComponents(year: 2026, month: month, day: d, hour: h, minute: m))!
    }

    // MARK: Stored form

    /// calendar.json keeps the Mac's keys and raw values (the Mac's synthesized decoder needs every key).
    func testStoredJSONMatchesTheMac() throws {
        let ev = CalEvent(id: "e1", title: "Встреча", startDate: Date(timeIntervalSince1970: 1_797_600_000),
                          endDate: Date(timeIntervalSince1970: 1_797_603_600), location: "COM42", notes: "План",
                          callURL: "https://com.off42.cc/join/plan", calendarName: "Work", repeatRule: .weekly,
                          reminder: .h1, attendees: ["Max <max@example.com>"])
        let obj = try XCTUnwrap(JSONSerialization.jsonObject(with: JSONEncoder().encode([ev])) as? [[String: Any]]).first!
        XCTAssertEqual(Set(obj.keys), ["id", "title", "startDate", "endDate", "location", "notes", "callURL", "calendarName",
                                       "repeatRule", "reminder", "attendees", "externalSource"])
        XCTAssertEqual(obj["repeatRule"] as? String, "Каждую неделю")
        XCTAssertEqual(obj["reminder"] as? String, "За 1 час")
        XCTAssertEqual(obj["externalSource"] as? String, "local")
        XCTAssertEqual(try JSONDecoder().decode([CalEvent].self, from: JSONEncoder().encode([ev])), [ev])

        var allDay = ev; allDay.allDay = true
        let back = try JSONDecoder().decode([CalEvent].self, from: JSONEncoder().encode([allDay]))
        XCTAssertTrue(back[0].allDay)
    }

    /// A file written by an older Mac build (no attendees, no source, legacy calendar names) still loads.
    func testLoadsOlderFilesAndLegacyCalendarNames() throws {
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let json = """
        [{"id":"old","title":"Старое","startDate":800000000,"endDate":800003600,"location":"","notes":"","callURL":"",
          "calendarName":"Встречи","repeatRule":"Каждый день","reminder":"Без напоминания"}]
        """
        try Data(json.utf8).write(to: dir.appendingPathComponent("calendar.json"))
        let store = CalStore(directory: dir, defaults: defaults, seed: true, environment: [:])
        XCTAssertEqual(store.events.count, 1, "an existing file is not replaced by the welcome events")
        XCTAssertEqual(store.events[0].calendarName, "Meetings")
        XCTAssertEqual(store.events[0].repeatRule, .daily)
        XCTAssertEqual(store.events[0].reminder, CalReminder.none)
        XCTAssertEqual(store.events[0].attendees, [])
    }

    func testWelcomeSeedOnFirstLaunchAndSampleWeek() {
        let first = CalStore(directory: dir, defaults: defaults, seed: true, environment: [:])
        XCTAssertEqual(Set(first.events.map(\.id)), ["cal-1", "cal-2", "cal-3"])
        XCTAssertTrue(FileManager.default.fileExists(atPath: dir.appendingPathComponent("calendar.json").path))

        let sampleDir = dir.appendingPathComponent("sample")
        let sample = CalStore(directory: sampleDir, defaults: defaults, seed: true, environment: ["K42_SAMPLE": "1"])
        XCTAssertEqual(sample.events.count, 7)
        XCTAssertEqual(sample.events.first { $0.id == "s4" }?.attendees.count, 2)
    }

    // MARK: .ics

    func testICSRoundTrip() {
        var ev = CalEvent(id: "t1", title: "Встреча 42, план; итог", startDate: at(21, 10), endDate: at(21, 11),
                          location: "Room 4", notes: "Line 1\nLine 2", callURL: "com42://join/plan42", calendarName: "Meetings",
                          repeatRule: .monthly, reminder: .m5, attendees: ["Max Petrov <max@example.com>"])
        var day = CalEvent(id: "t2", title: "Holiday", startDate: Calendar.current.startOfDay(for: at(24, 12)),
                           endDate: Calendar.current.startOfDay(for: at(26, 12)), calendarName: "Family", reminder: .none, allDay: true)
        let text = CalICS.export([ev, day])
        XCTAssertTrue(text.contains("DTSTART;VALUE=DATE:20261224"))
        XCTAssertTrue(text.contains("RRULE:FREQ=MONTHLY"))
        XCTAssertTrue(text.contains("SUMMARY:Встреча 42\\, план\\; итог"))
        let back = CalICS.parse(text)
        XCTAssertEqual(back.count, 2)
        ev.externalSource = back[0].externalSource
        XCTAssertEqual(back[0].title, ev.title)
        XCTAssertEqual(back[0].notes, ev.notes)
        XCTAssertEqual(back[0].callURL, ev.callURL)
        XCTAssertEqual(back[0].repeatRule, .monthly)
        XCTAssertEqual(back[0].reminder, .m5)
        XCTAssertEqual(back[0].attendees, ["Max Petrov <max@example.com>"])
        XCTAssertEqual(back[0].calendarName, "Meetings")
        XCTAssertEqual(back[0].startDate, ev.startDate)
        day.externalSource = back[1].externalSource
        XCTAssertTrue(back[1].allDay)
        XCTAssertEqual(back[1].endDate.timeIntervalSince(back[1].startDate), 2 * 86400, accuracy: 3600)
    }

    /// Files from other calendars: folded lines, UTC times, TZID, DURATION, no DTEND on a date.
    func testICSFromOtherCalendars() {
        let text = """
        BEGIN:VCALENDAR\r
        BEGIN:VEVENT\r
        UID:g1@google.com\r
        DTSTART:20261221T080000Z\r
        DTEND:20261221T090000Z\r
        SUMMARY:A very long title that the server\r
          folded over two lines\r
        END:VEVENT\r
        BEGIN:VEVENT\r
        UID:g2\r
        DTSTART;TZID=Europe/Vilnius:20261222T150000\r
        DURATION:PT30M\r
        SUMMARY:Short\r
        END:VEVENT\r
        BEGIN:VEVENT\r
        UID:g3\r
        DTSTART;VALUE=DATE:20261225\r
        SUMMARY:Christmas\r
        END:VEVENT\r
        END:VCALENDAR\r
        """
        let list = CalICS.parse(text)
        XCTAssertEqual(list.map(\.id), ["g1@google.com", "g2", "g3"])
        XCTAssertEqual(list[0].title, "A very long title that the server folded over two lines")
        XCTAssertEqual(list[0].startDate, Date(timeIntervalSince1970: 1_797_840_000), "08:00 UTC on 21 Dec 2026")
        XCTAssertEqual(list[1].startDate, at(22, 15))
        XCTAssertEqual(list[1].endDate, at(22, 15, 30))
        XCTAssertTrue(list[2].allDay)
        XCTAssertEqual(list[2].endDate.timeIntervalSince(list[2].startDate), 86400, accuracy: 3600)
    }

    func testImportSkipsKnownEvents() {
        let store = CalStore(directory: dir, defaults: defaults, seed: false, environment: [:])
        let ics = CalICS.export([CalEvent(id: "x1", title: "A", startDate: at(1, 9), endDate: at(1, 10))])
        XCTAssertEqual(store.importICS(text: ics), 1)
        XCTAssertEqual(store.importICS(text: ics), 0)
        XCTAssertEqual(store.events.count, 1)
        let reopened = CalStore(directory: dir, defaults: defaults, seed: false, environment: [:])
        XCTAssertEqual(reopened.events.map(\.id), ["x1"], "imported events are saved")
    }

    // MARK: Occurrences

    func testRepeatingAndAllDayOccurrences() {
        let cal = vilnius
        let weekly = CalEvent(id: "w", title: "Gym", startDate: at(1, 18), endDate: at(1, 19), repeatRule: .weekly) // Tue
        let monthly = CalEvent(id: "m", title: "Rent", startDate: at(5, 9, month: 11), endDate: at(5, 10, month: 11), repeatRule: .monthly)
        let daily = CalEvent(id: "d", title: "Standup", startDate: at(14, 11), endDate: at(14, 11, 30), repeatRule: .daily)
        let trip = CalEvent(id: "t", title: "Trip", startDate: cal.startOfDay(for: at(20, 0)),
                            endDate: cal.startOfDay(for: at(23, 0)), allDay: true)
        let all = [weekly, monthly, daily, trip]
        func ids(_ d: Int) -> [String] { CalStore.instances(of: all, on: at(d, 12), calendar: cal).map(\.event.id) }
        XCTAssertEqual(ids(8), ["w"], "Tuesday 8 Dec: the weekly event")
        XCTAssertEqual(ids(5), ["m"], "the 5th: the monthly event")
        XCTAssertEqual(ids(15), ["d", "w"], "daily from the 14th, weekly on Tuesday")
        XCTAssertEqual(ids(13), [], "before the daily event starts")
        XCTAssertEqual(ids(20), ["t", "d"], "all-day events come first")
        XCTAssertEqual(ids(22), ["t", "d", "w"], "the trip covers the 22nd")
        XCTAssertFalse(ids(23).contains("t"), "the end is exclusive")
        let inst = CalStore.instances(of: all, on: at(17, 12), calendar: cal).first { $0.event.id == "d" }!
        XCTAssertEqual(inst.start, at(17, 11))
        XCTAssertEqual(inst.end, at(17, 11, 30))
    }

    func testLanesAndConflicts() {
        let ev = CalEvent(id: "a", title: "A", startDate: at(21, 10), endDate: at(21, 11))
        var e2 = ev; e2.id = "b"
        var e3 = ev; e3.id = "c"
        let lanes = CalLayout.lanes([CalInstance(event: ev, start: at(21, 10), end: at(21, 11)),
                                     CalInstance(event: e2, start: at(21, 10, 30), end: at(21, 12)),
                                     CalInstance(event: e3, start: at(21, 13), end: at(21, 14))])
        XCTAssertEqual(lanes.map(\.lane), [0, 1, 0])
        XCTAssertEqual(lanes.map(\.lanes), [2, 2, 1])
    }

    func testHiddenCalendarsAndSearch() {
        let store = CalStore(directory: dir, defaults: defaults, seed: false, environment: [:])
        store.upsert(CalEvent(id: "a", title: "Budget review", startDate: at(21, 10), endDate: at(21, 11), calendarName: "Work"))
        store.upsert(CalEvent(id: "b", title: "Lunch", startDate: at(21, 13), endDate: at(21, 14), calendarName: "Personal",
                              attendees: ["Ira <ira@example.com>"]))
        XCTAssertEqual(store.instances(on: at(21, 0)).count, 2)
        store.toggleCalendar("Personal")
        XCTAssertEqual(store.instances(on: at(21, 0)).map(\.event.id), ["a"])
        XCTAssertEqual(CalStore(directory: dir, defaults: defaults, seed: false, environment: [:]).hiddenCalendars, ["Personal"],
                       "hidden calendars are remembered")
        store.toggleCalendar("Personal")
        XCTAssertEqual(store.search("ira").map(\.event.id), ["b"], "participants are searched")
        XCTAssertEqual(store.search("BUDGET").map(\.event.id), ["a"])
        XCTAssertEqual(store.search("  ").count, 0)
    }

    // MARK: Editing

    func testUpsertDeleteAndUndo() {
        let store = CalStore(directory: dir, defaults: defaults, seed: false, environment: [:])
        let undo = UndoManager()
        undo.groupsByEvent = false
        store.undoManager = undo
        let ev = CalEvent(id: "u", title: "One", startDate: at(21, 10), endDate: at(21, 11))
        undo.beginUndoGrouping(); store.upsert(ev, actionName: "New"); undo.endUndoGrouping()
        var edited = ev; edited.title = "Two"
        undo.beginUndoGrouping(); store.upsert(edited, actionName: "Edit"); undo.endUndoGrouping()
        undo.beginUndoGrouping(); store.delete("u"); undo.endUndoGrouping()
        XCTAssertTrue(store.events.isEmpty)
        undo.undo()
        XCTAssertEqual(store.event("u")?.title, "Two", "Undo restores the deleted event")
        undo.undo()
        XCTAssertEqual(store.event("u")?.title, "One", "Undo restores the earlier title")
        undo.undo()
        XCTAssertNil(store.event("u"), "Undo removes the added event")
        undo.redo()
        XCTAssertEqual(store.event("u")?.title, "One")
        let reopened = CalStore(directory: dir, defaults: defaults, seed: false, environment: [:])
        XCTAssertEqual(reopened.event("u")?.title, "One", "every change is saved")
    }

    func testQuickAdd() {
        let now = at(19, 14, 24) // Saturday
        func expect(_ phrase: String, _ title: String, _ start: Date, _ end: Date, line: UInt = #line) {
            let r = CalQuickAddParser.parse(phrase, now: now, calendar: vilnius)
            XCTAssertEqual(r, CalQuickAddResult(title: title, start: start, end: end), phrase, line: line)
        }
        expect("Lunch with Ira tomorrow at 13", "Lunch with Ira", at(20, 13), at(20, 14))
        expect("Обед с Ирой завтра в 13", "Обед с Ирой", at(20, 13), at(20, 14))
        expect("standup today 9:30 for 15 min", "Standup", at(19, 9, 30), at(19, 9, 45))
        expect("Review on Monday 3pm-4:30pm", "Review", at(21, 15), at(21, 16, 30))
        expect("Call with Max from 10 to 11:30 tomorrow", "Call with Max", at(20, 10), at(20, 11, 30))
        XCTAssertNil(CalQuickAddParser.parse("   "))
    }

    // MARK: COM42 links, subscriptions, formatting

    func testCallLinks() {
        XCTAssertEqual(CalCall.newLink(title: "Release review!"), "https://com.off42.cc/join/releasereview")
        XCTAssertTrue(CalCall.newLink(title: "Планёрка").hasPrefix("https://com.off42.cc/join/meet-"))
        XCTAssertEqual(CalCall.targets("https://com.off42.cc/join/plan42").map(\.absoluteString),
                       ["com42://join/plan42", "https://com.off42.cc/join/plan42"])
        XCTAssertEqual(CalCall.targets("com42://join/daily-standup").map(\.absoluteString),
                       ["com42://join/daily-standup", "https://com.off42.cc/join/daily-standup"])
        XCTAssertEqual(CalCall.targets("https://meet.example.com/x").map(\.absoluteString), ["https://meet.example.com/x"])
    }

    func testSubscriptionAddresses() {
        XCTAssertEqual(CalStore.normalizeSubscription("webcal://example.com/basic.ics")?.absoluteString, "https://example.com/basic.ics")
        XCTAssertEqual(CalStore.normalizeSubscription(" https://example.com/a.ics ")?.absoluteString, "https://example.com/a.ics")
        XCTAssertNil(CalStore.normalizeSubscription("ftp://example.com/a.ics"))
        XCTAssertNil(CalStore.normalizeSubscription("not a calendar"))
    }

    func testMonthTitlesWithoutYearSuffix() {
        let dec = at(19, 12)
        XCTAssertEqual(CalFmt.monthTitle(dec, locale: Locale(identifier: "ru_LT")), "Декабрь 2026")
        XCTAssertEqual(CalFmt.monthTitle(dec, locale: Locale(identifier: "en_US")), "December 2026")
        XCTAssertFalse(CalFmt.longDay(dec, locale: Locale(identifier: "ru_RU")).contains("г."))
        XCTAssertEqual(CalFmt.monthGrid(dec).count, 42)
        XCTAssertEqual(CalFmt.monthGrid(dec, alwaysSixWeeks: false).count % 7, 0)
    }

    func testParticipantLabels() {
        XCTAssertEqual(CalContacts.label(name: "Max Petrov", email: "max@example.com"), "Max Petrov <max@example.com>")
        XCTAssertEqual(CalContacts.label(name: "", email: "max@example.com"), "max@example.com")
        XCTAssertEqual(CalContacts.split("Max Petrov <max@example.com>").email, "max@example.com")
        XCTAssertEqual(CalContacts.initials("Irina Sokolova <irina@example.com>"), "IS")
    }
    // MARK: Sync with the device's calendars (EventKit behind a fake) and other apps

    /// Two-way sync: chosen device calendars are copied in; a new event in a device calendar, an edit and a delete are
    /// written back; moving an event to a CAL42 calendar takes it out of the device calendar; Undo follows.
    func testTwoWaySyncWithDeviceCalendars() throws {
        let fake = CalFakeSystem()
        fake.cals = [CalSystemCalendar(id: "icloud-home", title: "Home", account: "iCloud", writable: true),
                     CalSystemCalendar(id: "google-team", title: "Team", account: "Google", writable: true),
                     CalSystemCalendar(id: "holidays", title: "Holidays", account: "Subscribed", writable: false)]
        fake.stored["ek-A"] = CalEvent(id: "ek-A", title: "Dentist", startDate: at(21, 9), endDate: at(21, 10), callURL: "",
                                       calendarName: "Home", repeatRule: .weekly, reminder: .h1, externalSource: "eventkit",
                                       systemCalendarID: "icloud-home")
        fake.stored["ek-B"] = CalEvent(id: "ek-B", title: "Sprint", startDate: at(22, 11), endDate: at(22, 12),
                                       calendarName: "Team", externalSource: "eventkit", systemCalendarID: "google-team")
        let store = CalStore(directory: dir, defaults: defaults, seed: false)
        let undo = UndoManager()
        store.undoManager = undo
        store.connectSystem(fake, observe: false)
        XCTAssertEqual(Set(store.events.map(\.id)), ["ek-A", "ek-B"])
        XCTAssertEqual(store.event("ek-A")?.repeatRule, .weekly, "repeat survives")
        XCTAssertEqual(store.event("ek-A")?.reminder, .h1, "alert survives")
        XCTAssertEqual(store.writableSystemCalendars.map(\.id), ["icloud-home", "google-team"])

        // Only the chosen calendars.
        store.setShown(fake.cals[1], false)
        XCTAssertEqual(store.events.map(\.id), ["ek-A"])
        store.setShown(fake.cals[1], true)

        // New events go to the chosen device calendar.
        store.newEventsCalendarID = "google-team"
        let target = store.newEventCalendar
        XCTAssertEqual(target.name, "Team")
        let created = store.upsert(CalEvent(id: "tmp", title: "Review", startDate: at(23, 15), endDate: at(23, 16),
                                            callURL: "https://com.off42.cc/join/review", calendarName: target.name,
                                            systemCalendarID: target.systemID))
        XCTAssertTrue(created.id.hasPrefix("ek-"), "created in the device calendar")
        XCTAssertNil(store.event("tmp"))
        XCTAssertEqual(fake.stored[created.id]?.callURL, "https://com.off42.cc/join/review")

        // Edit goes back.
        var edited = try XCTUnwrap(store.event("ek-A"))
        edited.title = "Dentist visit"
        edited.reminder = .m5
        store.upsert(edited)
        XCTAssertEqual(fake.stored["ek-A"]?.title, "Dentist visit")
        XCTAssertEqual(fake.stored["ek-A"]?.reminder, .m5)

        // Moving to CAL42's own calendar removes it from the device calendar.
        var moved = try XCTUnwrap(store.event("ek-B"))
        moved.calendarName = "Personal"
        moved.systemCalendarID = nil
        let local = store.upsert(moved)
        XCTAssertNil(fake.stored["ek-B"])
        XCTAssertEqual(local.externalSource, "local")
        XCTAssertFalse(local.id.hasPrefix("ek-"))

        // Delete, and Undo brings it back into the device calendar.
        store.delete("ek-A")
        XCTAssertNil(fake.stored["ek-A"])
        undo.undo()
        XCTAssertTrue(fake.stored.values.contains { $0.title == "Dentist visit" }, "Undo writes it back")

        // Turning sync off removes the copies only.
        store.setSystemSync(false)
        XCTAssertFalse(store.events.contains { $0.externalSource == "eventkit" })
        XCTAssertFalse(fake.stored.isEmpty)
    }

    /// Field mapping to and from EventKit (no calendar access needed): repeat, alert, all-day, the COM42 link in the
    /// URL and the notes, participants kept in the notes (EventKit cannot add attendees).
    func testEventKitMapping() throws {
        let ekStore = EKEventStore()
        let ek = EKEvent(eventStore: ekStore)
        let ev = CalEvent(id: "x", title: "Plan", startDate: at(21, 9), endDate: at(21, 10), notes: "Agenda",
                          callURL: "https://com.off42.cc/join/plan", repeatRule: .monthly, reminder: .m15,
                          attendees: ["Max <max@example.com>", "Ira"])
        CalEventKitMap.apply(ev, to: ek, series: true)
        XCTAssertEqual(ek.url?.absoluteString, ev.callURL)
        XCTAssertEqual(ek.notes, "Agenda\n\nCOM42: https://com.off42.cc/join/plan\nParticipants: Max <max@example.com>; Ira")
        XCTAssertEqual(ek.alarms?.first?.relativeOffset, -900)
        XCTAssertEqual(ek.recurrenceRules?.first?.frequency, .monthly)
        let back = CalEventKitMap.event(ek, id: "ek-x", repeatRule: CalEventKitMap.repeatRule(ek.recurrenceRules) ?? .none)
        XCTAssertEqual(back.notes, "Agenda")
        XCTAssertEqual(back.callURL, ev.callURL)
        XCTAssertEqual(back.attendees, ev.attendees)
        XCTAssertEqual(back.reminder, .m15)
        XCTAssertEqual(back.repeatRule, .monthly)

        // A link that only survived in the notes (another app dropped the URL).
        ek.url = nil
        XCTAssertEqual(CalEventKitMap.event(ek, id: "ek-x", repeatRule: .none).callURL, ev.callURL)
        // Series CAL42 cannot repeat itself are copied per occurrence.
        XCTAssertNil(CalEventKitMap.repeatRule([EKRecurrenceRule(recurrenceWith: .weekly, interval: 2, end: nil)]))
        XCTAssertNil(CalEventKitMap.repeatRule([EKRecurrenceRule(recurrenceWith: .yearly, interval: 1, end: nil)]))
        XCTAssertEqual(CalSyncID.parse(CalSyncID.make("ABC:1", occurrence: Date(timeIntervalSince1970: 100)))?.identifier, "ABC:1")
        XCTAssertNil(CalSyncID.parse("local-1"))
    }

    /// The COM42 link travels in the .ics description too, so calendars that drop URL (Google) keep it.
    func testICSKeepsCallLinkInDescription() {
        let ev = CalEvent(id: "u1", title: "Call", startDate: at(21, 9), endDate: at(21, 10), notes: "Bring slides",
                          callURL: "https://com.off42.cc/join/call")
        let text = CalICS.export([ev])
        XCTAssertTrue(text.contains("DESCRIPTION:Bring slides\\n\\nCOM42: https://com.off42.cc/join/call"))
        let withoutURL = text.replacingOccurrences(of: "URL:https://com.off42.cc/join/call\r\n", with: "")
        let back = CalICS.parse(withoutURL)
        XCTAssertEqual(back.first?.callURL, ev.callURL)
        XCTAssertEqual(back.first?.notes, "Bring slides")
    }
}

/// Device calendars in memory.
@MainActor
final class CalFakeSystem: CalSystemCalendars {
    var cals: [CalSystemCalendar] = []
    var stored: [String: CalEvent] = [:]
    private var next = 1

    func calendars() -> [CalSystemCalendar] { cals }

    func events(from start: Date, to end: Date, calendarIDs: Set<String>?) -> [CalEvent] {
        stored.values.filter { calendarIDs?.contains($0.systemCalendarID ?? "") ?? true }.sorted { $0.id < $1.id }
    }

    func save(_ ev: CalEvent, calendarID: String) throws -> CalEvent {
        guard let cal = cals.first(where: { $0.id == calendarID }), cal.writable else { throw CalSyncError.readOnly }
        var saved = ev
        if stored[ev.id] == nil { saved.id = "ek-new\(next)"; next += 1 }
        saved.externalSource = "eventkit"
        saved.systemCalendarID = calendarID
        saved.calendarName = cal.title
        stored[saved.id] = saved
        return saved
    }

    func delete(_ ev: CalEvent) throws { stored[ev.id] = nil }
}
