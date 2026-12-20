import EventKit
import Foundation

/// `.ics`, repeats and Mac calendar sync regressions. Uses temporary folders and an in-memory calendar store:
/// the user's calendars are never read or written.
enum CalInterchangeSelfTest {
    final class FakeCalendars: CalSyncBackend {
        var cals = [CalExternalCalendar(id: "home", title: CalInterchangeSelfTest.t("Home"), source: "iCloud", writable: true),
                    CalExternalCalendar(id: "work", title: CalInterchangeSelfTest.t("Office"), source: "Exchange", writable: true),
                    CalExternalCalendar(id: "hol", title: CalInterchangeSelfTest.t("Holidays"), source: "Subscribed", writable: false)]
        var events: [String: CalExternalEvent] = [:]
        var writes = 0
        var isAuthorized: Bool { true }
        func requestAccess(_ completion: @escaping (Bool) -> Void) { completion(true) }
        func calendars() -> [CalExternalCalendar] { cals }
        func defaultCalendarID() -> String? { "work" }
        func events(calendarIDs: [String], from: Date, to: Date) -> [CalExternalEvent] {
            events.values.filter { calendarIDs.contains($0.calendarID) }.sorted { $0.identifier < $1.identifier }
        }
        func save(_ e: CalExternalEvent) throws -> String {
            writes += 1
            var e = e
            if e.identifier.isEmpty { e.identifier = "fake-\(events.count + 1)" }
            events[e.identifier] = e
            return e.identifier
        }
        func remove(identifier: String) throws { writes += 1; events[identifier] = nil }
    }

    /// Fixture text (not interface text).
    private static func t(_ s: String) -> String { s }

    static func run(_ check: (Bool, String) -> Void) {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "Europe/Vilnius")!
        func at(_ y: Int, _ m: Int, _ d: Int, _ h: Int, _ min: Int = 0, _ tz: String = "Europe/Vilnius") -> Date {
            var c = Calendar(identifier: .gregorian)
            c.timeZone = TimeZone(identifier: tz)!
            return c.date(from: DateComponents(year: y, month: m, day: d, hour: h, minute: min))!
        }
        let local = Calendar.current
        func day(_ y: Int, _ m: Int, _ d: Int) -> Date { local.date(from: DateComponents(year: y, month: m, day: d))! }

        // Test data, not interface text.
        let summary = "План, бюджет; Q1 \\ 2027 — Şubat toplantısı"
        let notes = "Строка 1\nСтрока 2, с запятой; и точкой с запятой. " + String(repeating: "Длинный текст для переноса строк. ", count: 6)
        var timed = CalEvent(id: "ics-1@off42", title: summary, startDate: at(2027, 1, 14, 15), endDate: at(2027, 1, 14, 16, 30),
                             location: "Vilnius, Gedimino 1", notes: notes, callURL: "com42://join/plan-42",
                             calendarName: "Meetings", repeatRule: .none, reminder: .m15,
                             attendees: ["Irina Sokolova <irina@example.com>", "max@example.com", "Ольга (без почты)"])
        timed.timeZone = "Europe/Vilnius"
        timed.extraAlarms = [1440]
        timed.rrule = "FREQ=WEEKLY;COUNT=4;BYDAY=MO,WE"
        timed.exceptionDates = [at(2027, 1, 20, 15)]
        var ny = CalEvent(id: "ics-2", title: t("NY standup"), startDate: at(2027, 3, 1, 9, 0, "America/New_York"),
                          endDate: at(2027, 3, 1, 9, 15, "America/New_York"), location: "", notes: "", callURL: "",
                          calendarName: "Work", repeatRule: .daily, reminder: .m5)
        ny.timeZone = "America/New_York"
        var allDay = CalEvent(id: "ics-3", title: t("Отпуск"), startDate: day(2027, 7, 1), endDate: day(2027, 7, 15), location: "",
                              notes: "", callURL: "", calendarName: "Personal", repeatRule: .none, reminder: .none)
        allDay.allDay = true
        var utcEv = CalEvent(id: "ics-4", title: t("UTC call"), startDate: at(2027, 2, 2, 12), endDate: at(2027, 2, 2, 13), location: "",
                             notes: "", callURL: "https://com.off42.cc/join/abc", calendarName: "Work", repeatRule: .none, reminder: .h1)
        utcEv.timeZone = "UTC"
        let floating = CalEvent(id: "ics-5", title: t("Floating"), startDate: at(2027, 5, 5, 8), endDate: at(2027, 5, 5, 9), location: "",
                                notes: "", callURL: "", calendarName: "Family", repeatRule: .monthly, reminder: .none)
        var yearly = CalEvent(id: "ics-6", title: t("Birthday"), startDate: day(2027, 12, 24), endDate: day(2027, 12, 25), location: "",
                              notes: "", callURL: "", calendarName: "Family", repeatRule: .none, reminder: .none)
        yearly.allDay = true
        yearly.rrule = "FREQ=YEARLY;BYMONTH=12;BYMONTHDAY=24"
        let originals = [timed, ny, allDay, utcEv, floating, yearly]

        let text = ICSCodec.export(originals, now: at(2026, 12, 20, 12))
        let maxOctets = text.components(separatedBy: "\r\n").map { $0.utf8.count }.max() ?? 0
        check(maxOctets <= 75, "ICS: lines folded at 75 octets (max \(maxOctets))")
        check(text.contains("BEGIN:VTIMEZONE\r\nTZID:Europe/Vilnius") && text.contains("BYMONTH=3;BYDAY=-1SU")
              && text.contains("TZID:America/New_York") && text.contains("BYMONTH=3;BYDAY=2SU"),
              "ICS: VTIMEZONE with daylight-saving rules for each zone used")
        check(text.contains("DTSTART;VALUE=DATE:20270701") && text.contains("DTEND;VALUE=DATE:20270715")
              && text.contains("DTSTART:20270202T100000Z") && text.contains("DTSTART:") && text.contains("TRIGGER:-P1D"),
              "ICS: all-day dates, UTC times and alerts are written as RFC 5545 values")
        let back = ICSCodec.parse(text)
        check(back.count == originals.count, "ICS: \(originals.count) events read back (\(back.count))")
        for (a, b) in zip(originals, back) {
            check(a == b, "ICS round-trip keeps “\(a.id)” equal\(a == b ? "" : " — got \(b)")")
        }

        // Files from other apps: Google (UTC), Outlook (Windows zone, DURATION, alarm text), link only in the description.
        let foreign = """
        BEGIN:VCALENDAR
        BEGIN:VEVENT
        UID:g1@google.com
        DTSTART:20270310T080000Z
        DTEND:20270310T090000Z
        SUMMARY:Google event
        DESCRIPTION:Join: https://com.off42.cc/join/g-1\\nSee you
        RRULE:FREQ=WEEKLY;WKST=SU;INTERVAL=1
        BEGIN:VALARM
        ACTION:DISPLAY
        DESCRIPTION:This is an event reminder
        TRIGGER:-P0DT0H30M0S
        END:VALARM
        END:VEVENT
        BEGIN:VEVENT
        UID:o1
        DTSTART;TZID=W. Europe Standard Time:20270311T100000
        DURATION:PT45M
        SUMMARY:Outlook event
        END:VEVENT
        END:VCALENDAR
        """
        let f = ICSCodec.parse(foreign)
        check(f.count == 2 && f[0].notes == "Join: https://com.off42.cc/join/g-1\nSee you" && f[0].callURL == "https://com.off42.cc/join/g-1",
              "ICS: COM42 link found in DESCRIPTION; VALARM text does not replace the notes")
        check(f.count == 2 && f[0].repeatRule == .weekly && f[0].rrule.isEmpty && f[0].alarmMinutes == [30],
              "ICS: plain weekly RRULE maps to the Repeat menu; P0DT0H30M0S trigger is 30 minutes")
        check(f.count == 2 && f[1].timeZone == "Europe/Berlin" && f[1].endDate.timeIntervalSince(f[1].startDate) == 2700
              && f[1].startDate == at(2027, 3, 11, 10, 0, "Europe/Berlin"),
              "ICS: Outlook Windows time zone and DURATION are understood")

        // Repeats on the calendar grid.
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("cal42-selftest-\(getpid())")
        defer { try? FileManager.default.removeItem(at: dir) }
        let store = CalStore(directory: dir.appendingPathComponent("plain"))
        var weekly = timed
        weekly.timeZone = ""
        weekly.startDate = local.date(from: DateComponents(year: 2027, month: 1, day: 4, hour: 15))! // Monday
        weekly.endDate = weekly.startDate.addingTimeInterval(3600)
        weekly.exceptionDates = [local.date(from: DateComponents(year: 2027, month: 1, day: 11, hour: 15))!]
        var lastFriday = floating
        lastFriday.id = "lf"
        lastFriday.timeZone = ""
        lastFriday.rrule = "FREQ=MONTHLY;BYDAY=-1FR;UNTIL=20270430T000000Z"
        lastFriday.startDate = local.date(from: DateComponents(year: 2027, month: 1, day: 29, hour: 17))!
        lastFriday.endDate = lastFriday.startDate.addingTimeInterval(1800)
        store.events = [weekly, lastFriday, yearly]
        func days(_ id: String, _ from: Date, _ n: Int) -> [Int] {
            (0..<n).compactMap { i in
                let d = local.date(byAdding: .day, value: i, to: from)!
                return store.instances(on: d).contains { $0.event.id == id } ? i : nil
            }
        }
        // COUNT=4 on Mon/Wed from Jan 4: Jan 4, 6, 11 (excluded), 13.
        check(days(weekly.id, day(2027, 1, 1), 40) == [3, 5, 12], "repeats: BYDAY=MO,WE with COUNT=4 and an exception date")
        check(days("lf", day(2027, 1, 1), 150) == [28, 56, 84], "repeats: last Friday of the month until April")
        check(days(yearly.id, day(2027, 12, 1), 400) == [23, 389], "repeats: yearly all-day on 24 December")

        // EventKit recurrence rules (in-memory objects only).
        for r in ["FREQ=WEEKLY;INTERVAL=2;COUNT=10;BYDAY=MO,WE", "FREQ=MONTHLY;BYDAY=-1FR", "FREQ=YEARLY;INTERVAL=2;BYMONTH=12",
                  "FREQ=DAILY;UNTIL=20271231T220000Z"] {
            let ek = CalEventMapping.ekRule(r)
            check(ek.map(CalEventMapping.rrule) == r, "EventKit: RRULE \(r) ↔ EKRecurrenceRule")
        }

        // Two-way sync with an in-memory calendar store.
        let synced = CalStore(directory: dir.appendingPathComponent("sync"))
        let fake = FakeCalendars()
        var remote = CalEventMapping.external(timed, calendarID: "home")
        remote.identifier = "r-1"
        fake.events["r-1"] = remote
        var holiday = CalEventMapping.external(allDay, calendarID: "hol")
        holiday.identifier = "h-1"
        fake.events["h-1"] = holiday
        let sync = CalSync(store: synced, backend: fake, settingsURL: dir.appendingPathComponent("sync.json"))
        sync.setEnabled(true)
        let pulled = synced.events.first { $0.ekIdentifier == "r-1" }
        check(sync.enabled && synced.events.count == 2 && fake.writes == 0, "calendar sync: turning it on reads calendars and writes nothing")
        check(pulled?.rrule == timed.rrule && pulled?.alarmMinutes == [15, 1440] && pulled?.callURL == "com42://join/plan-42"
              && pulled?.timeZone == "Europe/Vilnius" && pulled?.calendarName == "Home",
              "calendar sync: repeat, alerts, time zone and COM42 link come from the Mac calendar")
        check(synced.defaultCalendarName == "Office" && sync.writableCalendarTitles == ["Home", "Office"],
              "calendar sync: new events go to the default calendar; read-only calendars are not offered")
        var created = CalEvent(id: "new-1", title: t("Created in CAL42"), startDate: at(2027, 4, 1, 10), endDate: at(2027, 4, 1, 11),
                               location: "", notes: "", callURL: "https://com.off42.cc/join/x", calendarName: synced.defaultCalendarName,
                               repeatRule: .weekly, reminder: .m5)
        synced.upsert(created)
        let createdID = synced.events.first { $0.id == "new-1" }?.ekIdentifier ?? ""
        check(!createdID.isEmpty && fake.events[createdID]?.calendarID == "work" && fake.events[createdID]?.rrule == "FREQ=WEEKLY"
              && fake.events[createdID]?.alarmMinutes == [5] && fake.events[createdID]?.url == "https://com.off42.cc/join/x",
              "calendar sync: a new event is created in the default Mac calendar with repeat, alert and link")
        created = synced.events.first { $0.id == "new-1" }!
        created.title = t("Renamed")
        created.calendarName = "Home"
        synced.upsert(created)
        check(fake.events[createdID]?.title == "Renamed" && fake.events[createdID]?.calendarID == "home" && synced.events.first { $0.id == "new-1" }?.id == "new-1",
              "calendar sync: editing and moving to another calendar update the same Mac event")
        if var p = synced.events.first(where: { $0.ekIdentifier == "h-1" }) {
            let before = fake.writes
            p.title = t("Changed")
            synced.upsert(p)
            check(fake.writes == before && fake.events["h-1"]?.title == "Отпуск", "calendar sync: read-only calendars are never written")
        }
        sync.pull()
        check(synced.events.first { $0.ekIdentifier == createdID }?.id == "new-1", "calendar sync: pulling keeps the CAL42 identity of events")
        synced.delete("new-1")
        check(fake.events[createdID] == nil, "calendar sync: deleting in CAL42 deletes the Mac event")
        sync.setShown("home", false)
        check(!synced.events.contains { $0.ekIdentifier == "r-1" }, "calendar sync: hiding a calendar removes its events from the grid")
        sync.setEnabled(false)
        let writes = fake.writes
        var after = synced.events.first!
        after.title = t("Offline edit")
        synced.upsert(after)
        check(fake.writes == writes, "calendar sync: nothing is written after turning it off")
    }
}
