import EventKit
import Foundation

// MARK: - Two-way sync with the device's calendars (EventKit)
//
// The accounts in Settings › Apps › Calendar (iCloud, Google, Exchange, CalDAV, On My iPhone) reach CAL42 through
// EventKit. CAL42 keeps a copy of the chosen calendars' events in its own file (marked "eventkit"); an event created,
// edited or deleted in CAL42 in one of those calendars is written back to it, with its alert and repeat. Access is
// asked for only when the user turns sync on.

/// One of the device's calendars.
struct CalSystemCalendar: Identifiable, Hashable {
    let id: String
    let title: String
    /// The account it belongs to ("iCloud", "Google", "On My iPhone").
    let account: String
    let writable: Bool
}

/// The device's calendars as CAL42 uses them; EventKit in the app, a fake in tests.
@MainActor
protocol CalSystemCalendars: AnyObject {
    func calendars() -> [CalSystemCalendar]
    func events(from start: Date, to end: Date, calendarIDs: Set<String>?) -> [CalEvent]
    /// Creates or updates the event in `calendarID`; returns it as CAL42 stores it (its id may be new).
    func save(_ ev: CalEvent, calendarID: String) throws -> CalEvent
    func delete(_ ev: CalEvent) throws
}

enum CalSyncError: Error { case calendarNotFound, readOnly }

/// Ids of copied events: `ek-<eventIdentifier>` for an event or a whole series CAL42 can repeat itself,
/// `ek-<eventIdentifier>@<start seconds>` for one occurrence of a series it cannot (yearly, every other week, …).
enum CalSyncID {
    static func make(_ identifier: String, occurrence: Date? = nil) -> String {
        guard let occurrence else { return "ek-\(identifier)" }
        return "ek-\(identifier)@\(Int(occurrence.timeIntervalSince1970))"
    }

    static func parse(_ id: String) -> (identifier: String, occurrence: Date?)? {
        guard id.hasPrefix("ek-") else { return nil }
        let body = String(id.dropFirst(3))
        if let at = body.lastIndex(of: "@"), let secs = Int(body[body.index(after: at)...]) {
            return (String(body[..<at]), Date(timeIntervalSince1970: TimeInterval(secs)))
        }
        return (body, nil)
    }
}

/// Field mapping between EventKit and CAL42 (kept free of the store so it can be tested without calendar access).
enum CalEventKitMap {
    /// A series CAL42 can repeat itself: every day, week or month, with no end and no extra rules.
    static func repeatRule(_ rules: [EKRecurrenceRule]?) -> CalRepeat? {
        guard let rules, !rules.isEmpty else { return CalRepeat.none }
        guard rules.count == 1, let r = rules.first, r.interval == 1, r.recurrenceEnd == nil,
              r.daysOfTheWeek == nil, r.daysOfTheMonth == nil, r.monthsOfTheYear == nil,
              r.weeksOfTheYear == nil, r.daysOfTheYear == nil, r.setPositions == nil else { return nil }
        switch r.frequency {
        case .daily: return .daily
        case .weekly: return .weekly
        case .monthly: return .monthly
        default: return nil
        }
    }

    static func rules(_ rule: CalRepeat) -> [EKRecurrenceRule]? {
        let f: EKRecurrenceFrequency
        switch rule {
        case .none: return nil
        case .daily: f = .daily
        case .weekly: f = .weekly
        case .monthly: f = .monthly
        }
        return [EKRecurrenceRule(recurrenceWith: f, interval: 1, end: nil)]
    }

    /// The nearest CAL42 alert to the event's first relative alarm.
    static func reminder(_ alarms: [EKAlarm]?) -> CalReminder {
        guard let a = alarms?.first(where: { $0.absoluteDate == nil }) else { return CalReminder.none }
        let m = Int((-a.relativeOffset / 60).rounded())
        return m <= 5 ? .m5 : (m <= 15 ? .m15 : .h1)
    }

    static func alarms(_ r: CalReminder) -> [EKAlarm] {
        r.minutes.map { [EKAlarm(relativeOffset: -TimeInterval($0 * 60))] } ?? []
    }

    /// CAL42's copy of an EventKit event. The call link comes from the URL or from the "COM42:" line of the notes;
    /// participants from the invitation, or from the "Participants:" line CAL42 writes (EventKit cannot add them).
    static func event(_ ek: EKEvent, id: String, start: Date? = nil, end: Date? = nil, repeatRule: CalRepeat) -> CalEvent {
        let parts = CalCall.splitNotes(ek.notes ?? "")
        var call = ek.url?.absoluteString ?? ""
        if CalCall.room(call) == nil, let fromNotes = parts.call { call = fromNotes }
        let invited = (ek.attendees ?? []).compactMap { p -> String? in
            let email = p.url.scheme == "mailto" ? String(p.url.absoluteString.dropFirst(7)) : ""
            switch (p.name, email.isEmpty) {
            case let (name?, false): return "\(name) <\(email)>"
            case let (name?, true): return name
            case (nil, false): return email
            default: return nil
            }
        }
        return CalEvent(id: id, title: ek.title ?? "", startDate: start ?? ek.startDate, endDate: end ?? ek.endDate,
                        location: ek.location ?? "", notes: parts.notes, callURL: call,
                        calendarName: ek.calendar?.title ?? "", repeatRule: repeatRule, reminder: reminder(ek.alarms),
                        attendees: invited.isEmpty ? parts.attendees : invited, externalSource: "eventkit",
                        allDay: ek.isAllDay, systemCalendarID: ek.calendar?.calendarIdentifier)
    }

    /// Writes CAL42's fields into an EventKit event. `series` is false for one occurrence of a series CAL42 cannot
    /// repeat itself: its rule is left as it is.
    static func apply(_ ev: CalEvent, to ek: EKEvent, series: Bool) {
        ek.title = ev.title
        ek.isAllDay = ev.allDay
        ek.startDate = ev.startDate
        ek.endDate = ev.allDay ? max(ev.startDate, ev.endDate.addingTimeInterval(-1)) : ev.endDate
        ek.location = ev.location.isEmpty ? nil : ev.location
        let invited = !(ek.attendees ?? []).isEmpty
        ek.notes = CalCall.composeNotes(ev.notes, call: ev.callURL, attendees: invited ? [] : ev.attendees)
        ek.url = ev.hasCall ? URL(string: ev.callURL.trimmingCharacters(in: .whitespaces)) : nil
        ek.alarms = alarms(ev.reminder)
        if series { ek.recurrenceRules = rules(ev.repeatRule) }
    }
}

/// EventKit behind `CalSystemCalendars`.
@MainActor
final class CalEventKitCalendars: CalSystemCalendars {
    let store: EKEventStore
    init(store: EKEventStore) { self.store = store }

    func calendars() -> [CalSystemCalendar] {
        store.calendars(for: .event).map {
            CalSystemCalendar(id: $0.calendarIdentifier, title: $0.title, account: $0.source?.title ?? "",
                              writable: $0.allowsContentModifications)
        }
        .sorted { ($0.account, $0.title) < ($1.account, $1.title) }
    }

    func events(from start: Date, to end: Date, calendarIDs: Set<String>?) -> [CalEvent] {
        let cals = store.calendars(for: .event).filter { calendarIDs?.contains($0.calendarIdentifier) ?? true }
        guard !cals.isEmpty else { return [] }
        let pred = store.predicateForEvents(withStart: start, end: end, calendars: cals)
        var out: [CalEvent] = []
        var series = Set<String>()
        for ek in store.events(matching: pred) {
            guard let identifier = ek.eventIdentifier else { continue }
            let rule = ek.hasRecurrenceRules ? CalEventKitMap.repeatRule(ek.recurrenceRules) : CalRepeat.none
            if let rule, rule != .none {
                // One copy per series, from its first occurrence: CAL42 repeats it.
                guard series.insert(identifier).inserted else { continue }
                let first = store.event(withIdentifier: identifier) ?? ek
                out.append(CalEventKitMap.event(first, id: CalSyncID.make(identifier), start: first.startDate,
                                                end: first.endDate, repeatRule: rule))
            } else if ek.hasRecurrenceRules || ek.isDetached {
                out.append(CalEventKitMap.event(ek, id: CalSyncID.make(identifier, occurrence: ek.startDate),
                                                repeatRule: .none))
            } else {
                out.append(CalEventKitMap.event(ek, id: CalSyncID.make(identifier), repeatRule: .none))
            }
        }
        return out
    }

    private func find(_ id: String) -> (EKEvent, Bool)? {
        guard let (identifier, occurrence) = CalSyncID.parse(id) else { return nil }
        guard let occurrence else { return store.event(withIdentifier: identifier).map { ($0, true) } }
        let pred = store.predicateForEvents(withStart: occurrence.addingTimeInterval(-86400),
                                            end: occurrence.addingTimeInterval(86400), calendars: nil)
        return store.events(matching: pred)
            .first { $0.eventIdentifier == identifier && abs($0.startDate.timeIntervalSince(occurrence)) < 1 }
            .map { ($0, false) }
    }

    func save(_ ev: CalEvent, calendarID: String) throws -> CalEvent {
        guard let cal = store.calendar(withIdentifier: calendarID) else { throw CalSyncError.calendarNotFound }
        guard cal.allowsContentModifications else { throw CalSyncError.readOnly }
        let found = find(ev.id)
        let ek = found?.0 ?? EKEvent(eventStore: store)
        let series = found?.1 ?? true
        ek.calendar = cal
        CalEventKitMap.apply(ev, to: ek, series: series)
        try store.save(ek, span: series && ek.hasRecurrenceRules ? .futureEvents : .thisEvent, commit: true)
        var saved = ev
        saved.externalSource = "eventkit"
        saved.systemCalendarID = cal.calendarIdentifier
        saved.calendarName = cal.title
        if let identifier = ek.eventIdentifier {
            saved.id = CalSyncID.make(identifier, occurrence: series ? nil : ek.startDate)
        }
        return saved
    }

    func delete(_ ev: CalEvent) throws {
        guard let (ek, series) = find(ev.id) else { return }
        try store.remove(ek, span: series && ek.hasRecurrenceRules ? .futureEvents : .thisEvent, commit: true)
    }
}
