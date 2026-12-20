import AppKit
import Combine
import EventKit
import Shared

// MARK: - Calendars of this Mac behind a small interface (the self-test uses an in-memory one)

struct CalExternalCalendar: Codable, Equatable, Identifiable {
    var id: String
    var title: String
    var source: String
    var writable: Bool
}

/// A plain copy of an EventKit event.
struct CalExternalEvent: Equatable {
    var identifier: String
    var calendarID: String
    var title: String
    var start: Date
    var end: Date
    var allDay: Bool
    var timeZone: String
    var location: String
    var notes: String
    var url: String
    var rrule: String
    var alarmMinutes: [Int]
    var attendees: [String] = []
}

protocol CalSyncBackend: AnyObject {
    var isAuthorized: Bool { get }
    func requestAccess(_ completion: @escaping (Bool) -> Void)
    func calendars() -> [CalExternalCalendar]
    func defaultCalendarID() -> String?
    func events(calendarIDs: [String], from: Date, to: Date) -> [CalExternalEvent]
    /// Creates or updates (whole series); returns the identifier.
    func save(_ e: CalExternalEvent) throws -> String
    func remove(identifier: String) throws
}

enum CalEventMapping {
    static func external(_ ev: CalEvent, calendarID: String) -> CalExternalEvent {
        CalExternalEvent(identifier: ev.ekIdentifier, calendarID: calendarID, title: ev.title, start: ev.startDate,
                         end: ev.endDate, allDay: ev.allDay, timeZone: ev.timeZone, location: ev.location,
                         notes: notesWithLink(ev), url: ev.callURL, rrule: ev.effectiveRRule, alarmMinutes: ev.alarmMinutes,
                         attendees: ev.attendees)
    }

    /// The COM42 link goes into URL; non-http links (com42://) are also kept in the notes, which every calendar shows.
    static func notesWithLink(_ ev: CalEvent) -> String {
        guard !ev.callURL.isEmpty, !ev.callURL.lowercased().hasPrefix("http"), !ev.notes.contains(ev.callURL) else { return ev.notes }
        return ev.notes.isEmpty ? ev.callURL : ev.notes + "\n\n" + ev.callURL
    }

    static func event(_ e: CalExternalEvent, calendarTitle: String, keepingID id: String? = nil) -> CalEvent {
        var ev = CalEvent(id: id ?? "ek-\(e.identifier)", title: e.title, startDate: e.start, endDate: e.end, location: e.location,
                          notes: e.notes, callURL: e.url, calendarName: calendarTitle, repeatRule: .none, reminder: .none,
                          attendees: e.attendees, externalSource: "eventkit")
        ev.allDay = e.allDay
        ev.timeZone = e.timeZone
        ev.rrule = e.rrule
        if let simple = CalRepeat.allCases.first(where: { !$0.rrule.isEmpty && $0.rrule == e.rrule }) { ev.repeatRule = simple; ev.rrule = "" }
        ev.alarmMinutes = e.alarmMinutes
        ev.ekIdentifier = e.identifier
        ev.ekCalendarID = e.calendarID
        if ev.callURL.isEmpty { ev.callURL = ICSCodec.callLink(in: ev.notes) ?? "" }
        return ev
    }

    // MARK: EKRecurrenceRule ↔ RRULE

    static func rrule(_ r: EKRecurrenceRule) -> String {
        let freq: String
        switch r.frequency {
        case .daily: freq = "DAILY"
        case .weekly: freq = "WEEKLY"
        case .monthly: freq = "MONTHLY"
        case .yearly: freq = "YEARLY"
        @unknown default: freq = "DAILY"
        }
        var rule = CalRRule(freq: freq, interval: r.interval)
        if let end = r.recurrenceEnd {
            if end.occurrenceCount > 0 { rule.count = end.occurrenceCount } else { rule.until = end.endDate }
        }
        rule.byDay = (r.daysOfTheWeek ?? []).map { CalByDay(ordinal: $0.weekNumber, weekday: $0.dayOfTheWeek.rawValue) }
        rule.byMonthDay = (r.daysOfTheMonth ?? []).map(\.intValue)
        rule.byMonth = (r.monthsOfTheYear ?? []).map(\.intValue)
        return rule.string
    }

    static func ekRule(_ s: String) -> EKRecurrenceRule? {
        guard let r = CalRRule(s) else { return nil }
        let freq: EKRecurrenceFrequency = ["DAILY": .daily, "WEEKLY": .weekly, "MONTHLY": .monthly, "YEARLY": .yearly][r.freq] ?? .daily
        let end: EKRecurrenceEnd? = r.count.map { EKRecurrenceEnd(occurrenceCount: $0) } ?? r.until.map { EKRecurrenceEnd(end: $0) }
        let days = r.byDay.compactMap { d -> EKRecurrenceDayOfWeek? in
            guard let wd = EKWeekday(rawValue: d.weekday) else { return nil }
            return d.ordinal == 0 ? EKRecurrenceDayOfWeek(wd) : EKRecurrenceDayOfWeek(wd, weekNumber: d.ordinal)
        }
        return EKRecurrenceRule(recurrenceWith: freq, interval: r.interval, daysOfTheWeek: days.isEmpty ? nil : days,
                                daysOfTheMonth: r.byMonthDay.isEmpty ? nil : r.byMonthDay.map { NSNumber(value: $0) },
                                monthsOfTheYear: r.byMonth.isEmpty ? nil : r.byMonth.map { NSNumber(value: $0) },
                                weeksOfTheYear: nil, daysOfTheYear: nil, setPositions: nil, end: end)
    }
}

final class EventKitBackend: CalSyncBackend {
    private(set) lazy var store = EKEventStore()

    var isAuthorized: Bool { EKEventStore.authorizationStatus(for: .event) == .fullAccess }

    func requestAccess(_ completion: @escaping (Bool) -> Void) {
        store.requestFullAccessToEvents { ok, _ in DispatchQueue.main.async { completion(ok) } }
    }

    func calendars() -> [CalExternalCalendar] {
        store.calendars(for: .event).map {
            CalExternalCalendar(id: $0.calendarIdentifier, title: $0.title, source: $0.source?.title ?? "",
                                writable: $0.allowsContentModifications)
        }
    }

    func defaultCalendarID() -> String? { store.defaultCalendarForNewEvents?.calendarIdentifier }

    func events(calendarIDs: [String], from: Date, to: Date) -> [CalExternalEvent] {
        let cals = store.calendars(for: .event).filter { calendarIDs.contains($0.calendarIdentifier) }
        guard !cals.isEmpty else { return [] }
        var seen = Set<String>()
        var out: [CalExternalEvent] = []
        // Occurrences of a series share one identifier: the series itself (its first start and rule) is read once.
        for occ in store.events(matching: store.predicateForEvents(withStart: from, end: to, calendars: cals)) {
            guard !occ.isDetached, seen.insert(occ.calendarItemIdentifier).inserted else { continue }
            let ek = (occ.hasRecurrenceRules ? store.calendarItem(withIdentifier: occ.calendarItemIdentifier) as? EKEvent : nil) ?? occ
            out.append(Self.copy(ek))
        }
        return out
    }

    static func copy(_ ek: EKEvent) -> CalExternalEvent {
        var end: Date = ek.endDate
        if ek.isAllDay {
            // EventKit ends an all-day event at the last second of its last day; CAL42 at the next midnight.
            end = Calendar.current.date(byAdding: .day, value: 1, to: Calendar.current.startOfDay(for: ek.endDate)) ?? ek.endDate
        }
        return CalExternalEvent(identifier: ek.calendarItemIdentifier, calendarID: ek.calendar?.calendarIdentifier ?? "",
                                title: ek.title ?? "", start: ek.startDate, end: end, allDay: ek.isAllDay,
                                timeZone: ek.isAllDay ? "" : (ek.timeZone?.identifier ?? ""), location: ek.location ?? "",
                                notes: ek.notes ?? "", url: ek.url?.absoluteString ?? "",
                                rrule: ek.recurrenceRules?.first.map(CalEventMapping.rrule) ?? "",
                                alarmMinutes: (ek.alarms ?? []).filter { $0.absoluteDate == nil }.map { Int((-$0.relativeOffset / 60).rounded()) },
                                attendees: (ek.attendees ?? []).map { p in
                                    let mail = p.url.absoluteString.replacingOccurrences(of: "mailto:", with: "")
                                    return p.name.map { "\($0) <\(mail)>" } ?? mail
                                })
    }

    /// Writes the fields CAL42 edits; attendees are left as the calendar has them (EventKit can't write them).
    static func fill(_ ek: EKEvent, from e: CalExternalEvent) {
        ek.title = e.title
        ek.isAllDay = e.allDay
        ek.startDate = e.start
        ek.endDate = e.allDay ? e.end.addingTimeInterval(-1) : e.end
        ek.timeZone = e.allDay ? nil : ICSCodec.zone(e.timeZone)
        ek.location = e.location.isEmpty ? nil : e.location
        ek.notes = e.notes.isEmpty ? nil : e.notes
        ek.url = e.url.isEmpty ? nil : URL(string: e.url)
        ek.recurrenceRules = CalEventMapping.ekRule(e.rrule).map { [$0] }
        ek.alarms = e.alarmMinutes.map { EKAlarm(relativeOffset: TimeInterval(-$0 * 60)) }
    }

    func save(_ e: CalExternalEvent) throws -> String {
        let ek = (e.identifier.isEmpty ? nil : store.calendarItem(withIdentifier: e.identifier) as? EKEvent) ?? EKEvent(eventStore: store)
        if let cal = store.calendar(withIdentifier: e.calendarID) { ek.calendar = cal }
        Self.fill(ek, from: e)
        try store.save(ek, span: .futureEvents, commit: true)
        return ek.calendarItemIdentifier
    }

    func remove(identifier: String) throws {
        guard let ek = store.calendarItem(withIdentifier: identifier) as? EKEvent else { return }
        try store.remove(ek, span: .futureEvents, commit: true)
    }
}

// MARK: - Two-way sync (opt-in)

/// Shows chosen calendars of this Mac (iCloud, Google, Exchange, CalDAV accounts from System Settings) in CAL42 and
/// writes the user's own changes back: new events go to the chosen default calendar; edits and deletions go to the
/// calendar the event is in. Access is requested only when the user turns the sync on. Nothing goes to OFF42 servers.
final class CalSync: ObservableObject {
    static let shared = CalSync(store: .shared, backend: EventKitBackend(),
                                settingsURL: CalStore.dir.appendingPathComponent("calendar-sync.json"))

    struct Settings: Codable, Equatable {
        var enabled = false
        var shown: [String] = []
        var defaultCalendarID = ""
        var calendars: [CalExternalCalendar] = []
    }

    @Published private(set) var settings = Settings()
    @Published var status = ""
    let store: CalStore
    let backend: CalSyncBackend
    private let settingsURL: URL?
    private var observer: NSObjectProtocol?
    /// Window read from the calendars around today.
    var pastDays = 120, futureDays = 400

    init(store: CalStore, backend: CalSyncBackend, settingsURL: URL?) {
        self.store = store
        self.backend = backend
        self.settingsURL = settingsURL
        if let u = settingsURL, let d = try? Data(contentsOf: u), let s = try? JSONDecoder().decode(Settings.self, from: d) {
            settings = s
        }
    }

    var enabled: Bool { settings.enabled }

    private func persist() {
        if let u = settingsURL, let d = try? JSONEncoder().encode(settings) { try? d.write(to: u, options: .atomic) }
    }

    /// At launch: only when the user turned the sync on earlier and access is still granted (never prompts).
    func startIfEnabled() {
        guard settings.enabled, backend.isAuthorized else { return }
        store.sync = self
        refreshCalendars()
        pull()
        observe()
    }

    func setEnabled(_ on: Bool) {
        guard on else {
            settings.enabled = false
            persist()
            store.sync = nil
            if let o = observer { NotificationCenter.default.removeObserver(o); observer = nil }
            // The copies stay until the user removes them; they are no longer written back.
            status = L("Sync with Mac calendars is off")
            return
        }
        status = L("Connecting to Mac calendars…")
        backend.requestAccess { [weak self] ok in
            guard let self else { return }
            guard ok else {
                self.status = L("No access to Mac calendars. Allow it in System Settings › Privacy & Security › Calendars.")
                return
            }
            self.settings.enabled = true
            self.store.sync = self
            self.refreshCalendars()
            if self.settings.shown.isEmpty { self.settings.shown = self.settings.calendars.map(\.id) }
            self.persist()
            self.pull()
            self.observe()
        }
    }

    private func observe() {
        guard observer == nil, let ek = backend as? EventKitBackend else { return }
        observer = NotificationCenter.default.addObserver(forName: .EKEventStoreChanged, object: ek.store, queue: .main) { [weak self] _ in
            self?.refreshCalendars()
            self?.pull()
        }
    }

    func refreshCalendars() {
        let cals = backend.calendars()
        settings.calendars = cals
        let ids = Set(cals.map(\.id))
        settings.shown = settings.shown.filter { ids.contains($0) }
        if !ids.contains(settings.defaultCalendarID) || !(cals.first { $0.id == settings.defaultCalendarID }?.writable ?? false) {
            settings.defaultCalendarID = backend.defaultCalendarID().flatMap { id in cals.contains { $0.id == id && $0.writable } ? id : nil }
                ?? cals.first(where: \.writable)?.id ?? ""
        }
        persist()
    }

    func setShown(_ id: String, _ on: Bool) {
        if on { if !settings.shown.contains(id) { settings.shown.append(id) } } else { settings.shown.removeAll { $0 == id } }
        persist()
        pull()
    }

    func setDefaultCalendar(_ id: String) {
        settings.defaultCalendarID = id
        persist()
    }

    var defaultCalendarTitle: String? {
        guard settings.enabled else { return nil }
        return settings.calendars.first { $0.id == settings.defaultCalendarID }?.title
    }

    var writableCalendarTitles: [String] {
        guard settings.enabled else { return [] }
        return settings.calendars.filter { $0.writable && settings.shown.contains($0.id) }.map(\.title)
    }

    /// Calendars of this Mac → CAL42 (the copies of hidden calendars are dropped).
    func pull(now: Date = Date()) {
        guard settings.enabled else { return }
        let from = Calendar.current.date(byAdding: .day, value: -pastDays, to: now) ?? now
        let to = Calendar.current.date(byAdding: .day, value: futureDays, to: now) ?? now
        let titles = Dictionary(settings.calendars.map { ($0.id, $0.title) }, uniquingKeysWith: { a, _ in a })
        let mapped = backend.events(calendarIDs: settings.shown, from: from, to: to).map {
            CalEventMapping.event($0, calendarTitle: titles[$0.calendarID] ?? $0.calendarID)
        }
        store.replaceSynced(mapped)
        store.enabledCalendars.formUnion(mapped.map(\.calendarName))
        store.macCalendarsConnected = true
        status = L("Synced %d events from Mac calendars", mapped.count)
    }

    /// The calendar an event is written to, or nil for a CAL42-only calendar.
    private func targetCalendar(for ev: CalEvent) -> CalExternalCalendar? {
        let cals = settings.calendars
        if let c = cals.first(where: { $0.title == ev.calendarName && $0.id == ev.ekCalendarID }) { return c }
        return cals.first { $0.title == ev.calendarName && settings.shown.contains($0.id) }
    }

    /// A change the user made in CAL42 (new, edited, moved to another calendar, undone).
    func push(_ ev: CalEvent, previous: CalEvent?) {
        guard settings.enabled else { return }
        guard let target = targetCalendar(for: ev) else {
            // Moved from a Mac calendar into a CAL42-only one: it leaves the Mac calendar.
            if !ev.ekIdentifier.isEmpty {
                try? backend.remove(identifier: ev.ekIdentifier)
                var local = ev
                local.ekIdentifier = ""; local.ekCalendarID = ""; local.externalSource = "local"
                store.updateQuietly(local)
            }
            return
        }
        guard target.writable else {
            status = L("“%@” is read-only; the change stays in CAL42 only", target.title)
            return
        }
        do {
            let id = try backend.save(CalEventMapping.external(ev, calendarID: target.id))
            var linked = ev
            linked.ekIdentifier = id; linked.ekCalendarID = target.id; linked.externalSource = "eventkit"
            store.updateQuietly(linked)
        } catch {
            status = L("Couldn't save “%@” to the Mac calendar", ev.title)
        }
    }

    func remove(_ ev: CalEvent) {
        guard settings.enabled, !ev.ekIdentifier.isEmpty else { return }
        if let cal = settings.calendars.first(where: { $0.id == ev.ekCalendarID }), !cal.writable { return }
        do { try backend.remove(identifier: ev.ekIdentifier) } catch {
            status = L("Couldn't save “%@” to the Mac calendar", ev.title)
        }
    }
}
