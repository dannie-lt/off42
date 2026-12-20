import Combine
import EventKit
import Foundation
import SwiftUI
import UserNotifications

// CAL42 for iPhone and iPad: the model of the Mac app (Sources/CAL42/CalModel.swift), ported to iOS.
// The stored form is the Mac's `calendar.json` (an array of events with the same keys and raw values) and
// `subscriptions.json`, in Application Support/CAL42 of the app's container. iOS adds `allDay` (the Mac ignores it
// and shows such an event from midnight to midnight).

// MARK: - Model

/// Raw values are the stored form (calendar.json written by the Mac and by earlier builds); `title` is what the UI shows.
enum CalRepeat: String, CaseIterable, Codable {
    case none = "Не повторять"
    case daily = "Каждый день"
    case weekly = "Каждую неделю"
    case monthly = "Каждый месяц"

    var title: String {
        switch self {
        case .none: return tr("cal_repeat_none")
        case .daily: return tr("cal_repeat_daily")
        case .weekly: return tr("cal_repeat_weekly")
        case .monthly: return tr("cal_repeat_monthly")
        }
    }

    /// RFC 5545 RRULE frequency.
    var rrule: String? {
        switch self {
        case .none: return nil
        case .daily: return "DAILY"
        case .weekly: return "WEEKLY"
        case .monthly: return "MONTHLY"
        }
    }
}

enum CalReminder: String, CaseIterable, Codable {
    case none = "Без напоминания"
    case m5 = "За 5 минут"
    case m15 = "За 15 минут"
    case h1 = "За 1 час"

    var title: String {
        switch self {
        case .none: return tr("cal_alert_none")
        case .m5: return tr("cal_alert_5m")
        case .m15: return tr("cal_alert_15m")
        case .h1: return tr("cal_alert_1h")
        }
    }

    var minutes: Int? {
        switch self {
        case .none: return nil
        case .m5: return 5
        case .m15: return 15
        case .h1: return 60
        }
    }
}

struct CalEvent: Identifiable, Codable, Equatable, Hashable {
    var id: String
    var title: String
    var startDate: Date
    var endDate: Date
    var location: String
    var notes: String
    var callURL: String
    var calendarName: String
    var repeatRule: CalRepeat = .none
    var reminder: CalReminder = .m15
    var attendees: [String] = []
    var externalSource: String = "local" // "local" | "eventkit" | "ics-url"
    /// iOS only: a day-long event (start at midnight, end at a later midnight).
    var allDay = false
    /// iOS only: the device calendar (EventKit `calendarIdentifier`) an "eventkit" event is written back to.
    var systemCalendarID: String? = nil

    init(id: String, title: String, startDate: Date, endDate: Date, location: String = "", notes: String = "",
         callURL: String = "", calendarName: String = "Work", repeatRule: CalRepeat = .none, reminder: CalReminder = .m15,
         attendees: [String] = [], externalSource: String = "local", allDay: Bool = false, systemCalendarID: String? = nil) {
        self.id = id; self.title = title; self.startDate = startDate; self.endDate = endDate; self.location = location
        self.notes = notes; self.callURL = callURL; self.calendarName = calendarName; self.repeatRule = repeatRule
        self.reminder = reminder; self.attendees = attendees; self.externalSource = externalSource; self.allDay = allDay
        self.systemCalendarID = systemCalendarID
    }

    private enum CodingKeys: String, CodingKey {
        case id, title, startDate, endDate, location, notes, callURL, calendarName, repeatRule, reminder, attendees,
             externalSource, allDay, systemCalendarID
    }

    /// Lenient: files from older builds may lack the later keys; unknown raw values fall back to the defaults.
    init(from decoder: Decoder) throws {
        let c = try decoder.container(keyedBy: CodingKeys.self)
        id = try c.decode(String.self, forKey: .id)
        title = try c.decodeIfPresent(String.self, forKey: .title) ?? ""
        startDate = try c.decode(Date.self, forKey: .startDate)
        endDate = try c.decodeIfPresent(Date.self, forKey: .endDate) ?? startDate.addingTimeInterval(3600)
        location = try c.decodeIfPresent(String.self, forKey: .location) ?? ""
        notes = try c.decodeIfPresent(String.self, forKey: .notes) ?? ""
        callURL = try c.decodeIfPresent(String.self, forKey: .callURL) ?? ""
        calendarName = try c.decodeIfPresent(String.self, forKey: .calendarName) ?? "Work"
        repeatRule = (try? c.decodeIfPresent(CalRepeat.self, forKey: .repeatRule)) ?? CalRepeat.none
        reminder = (try? c.decodeIfPresent(CalReminder.self, forKey: .reminder)) ?? .m15
        attendees = try c.decodeIfPresent([String].self, forKey: .attendees) ?? []
        externalSource = try c.decodeIfPresent(String.self, forKey: .externalSource) ?? "local"
        allDay = try c.decodeIfPresent(Bool.self, forKey: .allDay) ?? false
        systemCalendarID = try c.decodeIfPresent(String.self, forKey: .systemCalendarID)
    }

    /// Writes every key the Mac's decoder requires; `allDay` only when set.
    func encode(to encoder: Encoder) throws {
        var c = encoder.container(keyedBy: CodingKeys.self)
        try c.encode(id, forKey: .id)
        try c.encode(title, forKey: .title)
        try c.encode(startDate, forKey: .startDate)
        try c.encode(endDate, forKey: .endDate)
        try c.encode(location, forKey: .location)
        try c.encode(notes, forKey: .notes)
        try c.encode(callURL, forKey: .callURL)
        try c.encode(calendarName, forKey: .calendarName)
        try c.encode(repeatRule, forKey: .repeatRule)
        try c.encode(reminder, forKey: .reminder)
        try c.encode(attendees, forKey: .attendees)
        try c.encode(externalSource, forKey: .externalSource)
        if allDay { try c.encode(true, forKey: .allDay) }
        if let systemCalendarID { try c.encode(systemCalendarID, forKey: .systemCalendarID) }
    }

    var hasCall: Bool { !callURL.trimmingCharacters(in: .whitespaces).isEmpty }
}

/// One occurrence of an event on a given day (repeating events keep their time of day).
struct CalInstance: Identifiable, Hashable {
    let event: CalEvent
    let start: Date
    let end: Date
    var id: String { event.id + "@" + String(Int(start.timeIntervalSince1970)) }
}

// MARK: - RFC 5545 `.ics`

/// The Mac's codec, extended for files from other calendars: folded lines, UTC (`Z`) and date-only values,
/// RRULE (daily/weekly/monthly), ATTENDEE and the full text escaping. Export stays readable by the Mac's parser.
enum CalICS {
    private static let localFmt: DateFormatter = {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyyMMdd'T'HHmmss"; return f
    }()
    private static let utcFmt: DateFormatter = {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "yyyyMMdd'T'HHmmss"; return f
    }()
    private static let dateFmt: DateFormatter = {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyyMMdd"; return f
    }()

    static func escape(_ s: String) -> String {
        s.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: ";", with: "\\;")
            .replacingOccurrences(of: ",", with: "\\,").replacingOccurrences(of: "\r\n", with: "\\n")
            .replacingOccurrences(of: "\n", with: "\\n")
    }

    static func unescape(_ s: String) -> String {
        var out = ""
        var it = s.makeIterator()
        while let ch = it.next() {
            guard ch == "\\" else { out.append(ch); continue }
            switch it.next() {
            case "n"?, "N"?: out.append("\n")
            case let next?: out.append(next)
            case nil: out.append("\\")
            }
        }
        return out
    }

    static func export(_ events: [CalEvent]) -> String {
        var out = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//OFF42//CAL42 1.0//EN\r\n"
        for ev in events {
            out += "BEGIN:VEVENT\r\nUID:\(ev.id)\r\nSUMMARY:\(escape(ev.title))\r\n"
            if ev.allDay {
                out += "DTSTART;VALUE=DATE:\(dateFmt.string(from: ev.startDate))\r\nDTEND;VALUE=DATE:\(dateFmt.string(from: ev.endDate))\r\n"
            } else {
                out += "DTSTART:\(localFmt.string(from: ev.startDate))\r\nDTEND:\(localFmt.string(from: ev.endDate))\r\n"
            }
            if let freq = ev.repeatRule.rrule { out += "RRULE:FREQ=\(freq)\r\n" }
            if !ev.location.isEmpty { out += "LOCATION:\(escape(ev.location))\r\n" }
            // The call link also goes into the description: calendars that drop URL (Google) keep it there.
            let description = CalCall.composeNotes(ev.notes, call: ev.callURL, attendees: [])
            if !description.isEmpty { out += "DESCRIPTION:\(escape(description))\r\n" }
            if !ev.callURL.isEmpty { out += "URL:\(ev.callURL)\r\n" }
            if !ev.calendarName.isEmpty { out += "CATEGORIES:\(escape(ev.calendarName))\r\n" }
            for a in ev.attendees {
                let (name, email) = CalContacts.split(a)
                let cn = name.isEmpty ? "" : ";CN=\"\(name.replacingOccurrences(of: "\"", with: "'"))\""
                out += "ATTENDEE\(cn):\(email.isEmpty ? "mailto:" + name : "mailto:" + email)\r\n"
            }
            if let m = ev.reminder.minutes {
                out += "BEGIN:VALARM\r\nACTION:DISPLAY\r\nDESCRIPTION:\(escape(ev.title))\r\nTRIGGER:-PT\(m)M\r\nEND:VALARM\r\n"
            }
            out += "END:VEVENT\r\n"
        }
        return out + "END:VCALENDAR\r\n"
    }

    /// Unfolds continuation lines (a line that starts with a space or tab continues the previous one).
    static func unfold(_ input: String) -> [String] {
        let norm = input.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        var lines: [String] = []
        for raw in norm.split(separator: "\n", omittingEmptySubsequences: true) {
            if let first = raw.first, first == " " || first == "\t", !lines.isEmpty {
                lines[lines.count - 1] += raw.dropFirst()
            } else {
                lines.append(String(raw))
            }
        }
        return lines
    }

    static func parse(_ input: String) -> [CalEvent] {
        var list: [CalEvent] = []
        var cur: CalEvent? = nil
        var inAlarm = false
        var alarmMinutes: Int? = nil
        var hasEnd = false
        for line in unfold(input) {
            let trimmed = line.trimmingCharacters(in: .whitespaces)
            if trimmed == "BEGIN:VEVENT" {
                cur = CalEvent(id: UUID().uuidString, title: tr("cal_no_title"), startDate: Date(),
                               endDate: Date().addingTimeInterval(3600), reminder: .none)
                hasEnd = false
                continue
            }
            if trimmed == "END:VEVENT", var ev = cur {
                if !hasEnd {
                    ev.endDate = ev.allDay ? (Calendar.current.date(byAdding: .day, value: 1, to: ev.startDate) ?? ev.startDate)
                        : ev.startDate.addingTimeInterval(3600)
                }
                if ev.endDate < ev.startDate { ev.endDate = ev.startDate }
                let parts = CalCall.splitNotes(ev.notes)
                ev.notes = parts.notes
                if ev.callURL.isEmpty, let call = parts.call { ev.callURL = call }
                list.append(ev); cur = nil
                continue
            }
            if trimmed == "BEGIN:VALARM" { inAlarm = true; alarmMinutes = nil; continue }
            if trimmed == "END:VALARM" {
                inAlarm = false
                if let m = alarmMinutes, var ev = cur {
                    ev.reminder = m <= 5 ? .m5 : (m <= 15 ? .m15 : .h1)
                    cur = ev
                }
                continue
            }
            guard var ev = cur, let idx = trimmed.firstIndex(of: ":") else { continue }
            let rawKey = String(trimmed[..<idx])
            let params = rawKey.split(separator: ";").dropFirst().map { String($0) }
            let key = rawKey.split(separator: ";").first.map(String.init)?.uppercased() ?? rawKey.uppercased()
            let rawValue = String(trimmed[trimmed.index(after: idx)...])
            if inAlarm {
                if key == "TRIGGER" { alarmMinutes = durationMinutes(rawValue) }
                continue
            }
            let val = unescape(rawValue)
            switch key {
            case "UID": ev.id = val
            case "SUMMARY": ev.title = val
            case "DTSTART":
                if let (d, dateOnly) = parseDate(rawValue, params: params) { ev.startDate = d; ev.allDay = dateOnly }
            case "DTEND":
                if let (d, _) = parseDate(rawValue, params: params) { ev.endDate = d; hasEnd = true }
            case "DURATION":
                if let m = durationMinutes(rawValue) { ev.endDate = ev.startDate.addingTimeInterval(Double(abs(m)) * 60); hasEnd = true }
            case "LOCATION": ev.location = val
            case "DESCRIPTION": ev.notes = val
            case "URL": ev.callURL = val
            case "CATEGORIES":
                if let first = val.split(separator: ",").first { ev.calendarName = String(first) }
            case "RRULE":
                let upper = rawValue.uppercased()
                if upper.contains("FREQ=DAILY") { ev.repeatRule = .daily }
                else if upper.contains("FREQ=WEEKLY") { ev.repeatRule = .weekly }
                else if upper.contains("FREQ=MONTHLY") { ev.repeatRule = .monthly }
            case "ATTENDEE":
                let email = rawValue.lowercased().hasPrefix("mailto:") ? String(rawValue.dropFirst(7)) : rawValue
                let cn = params.first { $0.uppercased().hasPrefix("CN=") }.map {
                    String($0.dropFirst(3)).trimmingCharacters(in: CharacterSet(charactersIn: "\""))
                }
                let label = (cn.map { $0.isEmpty ? email : "\($0) <\(email)>" }) ?? email
                if !label.isEmpty && !ev.attendees.contains(label) { ev.attendees.append(label) }
            default: break
            }
            cur = ev
        }
        return list
    }

    /// "20261219T130000", "20261219T110000Z", "20261219" (VALUE=DATE). Returns the date and whether it is date-only.
    static func parseDate(_ s: String, params: [String] = []) -> (Date, Bool)? {
        let digits = s.filter(\.isNumber)
        let dateOnly = params.contains { $0.uppercased() == "VALUE=DATE" } || (digits.count == 8 && !s.contains("T"))
        if dateOnly {
            guard digits.count >= 8 else { return nil }
            return dateFmt.date(from: String(digits.prefix(8))).map { ($0, true) }
        }
        guard digits.count >= 14 else { return nil }
        let text = String(digits.prefix(8)) + "T" + String(digits.dropFirst(8).prefix(6))
        if s.uppercased().hasSuffix("Z") { return utcFmt.date(from: text).map { ($0, false) } }
        if let tzid = params.first(where: { $0.uppercased().hasPrefix("TZID=") }).map({ String($0.dropFirst(5)) }),
           let tz = TimeZone(identifier: tzid) {
            let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.timeZone = tz; f.dateFormat = "yyyyMMdd'T'HHmmss"
            return f.date(from: text).map { ($0, false) }
        }
        return localFmt.date(from: text).map { ($0, false) }
    }

    /// Minutes of an RFC 5545 duration ("-PT15M", "PT1H", "-P1D"); negative before the event.
    static func durationMinutes(_ s: String) -> Int? {
        var t = s.uppercased()
        t = t.trimmingCharacters(in: CharacterSet(charactersIn: "+-"))
        guard t.hasPrefix("P") else { return nil }
        var total = 0, number = 0, sawDigit = false
        for ch in t.dropFirst() {
            if let d = ch.wholeNumberValue { number = number * 10 + d; sawDigit = true; continue }
            switch ch {
            case "W": total += number * 7 * 1440
            case "D": total += number * 1440
            case "H": total += number * 60
            case "M": total += number
            case "S": total += number / 60
            default: break
            }
            number = 0
        }
        guard sawDigit else { return nil }
        return total // alarms are read as "before the event"
    }
}

// MARK: - Formatting (follows the app language with the region's clock)

enum CalFmt {
    /// The app's language, as on the Mac (dates follow the UI language, not the region's patterns: "ru" with a
    /// Lithuanian region would give "12-20, воскресенье"), with the device's 12/24-hour setting.
    static var locale: Locale {
        let lang = Bundle.main.preferredLocalizations.first ?? "en"
        var comps = Locale.Components(identifier: lang)
        comps.hourCycle = Locale.current.hourCycle
        return Locale(components: comps)
    }

    static var isRightToLeft: Bool { Locale.Language(identifier: locale.identifier).characterDirection == .rightToLeft }

    static var calendar: Calendar {
        var c = Calendar(identifier: .gregorian)
        c.timeZone = TimeZone.current
        c.locale = locale
        c.firstWeekday = 2 // Monday-first weeks, as on the Mac (the grids are built Monday → Sunday)
        return c
    }

    static func string(_ d: Date, _ template: String, locale: Locale = CalFmt.locale) -> String {
        let f = DateFormatter()
        f.locale = locale
        f.setLocalizedDateFormatFromTemplate(template)
        return f.string(from: d)
    }

    static func time(_ d: Date) -> String { string(d, "jmm") }
    static func range(_ a: Date, _ b: Date) -> String { "\(time(a))–\(time(b))" }
    /// "Sun, Dec 20 · 13:00–14:00"
    static func dayAndRange(_ a: Date, _ b: Date) -> String { "\(string(a, "EEEdMMM")) · \(range(a, b))" }
    /// "Декабрь 2026", not "декабрь 2026 г.": the nominative month and the bare year.
    static func monthTitle(_ d: Date, locale: Locale = CalFmt.locale) -> String {
        capitalizedFirst(string(d, "LLLLyyyy", bareYear: true, locale: locale), locale)
    }
    /// Standalone month name with a capital letter ("Декабрь").
    static func monthName(_ d: Date, locale: Locale = CalFmt.locale) -> String {
        capitalizedFirst(string(d, "LLLL", bareYear: false, locale: locale), locale)
    }
    /// "Суббота, 19 декабря" — the day list's heading.
    static func dayTitle(_ d: Date, locale: Locale = CalFmt.locale) -> String {
        capitalizedFirst(string(d, "EEEEdMMMM", locale: locale), locale)
    }
    /// "Суббота, 19 декабря 2026" without "г.".
    static func longDay(_ d: Date, locale: Locale = CalFmt.locale) -> String {
        capitalizedFirst(string(d, "EEEEdMMMMyyyy", bareYear: true, locale: locale), locale)
    }

    /// With `bareYear`, the locale's literal after the year is dropped ("yyyy 'г'." → "yyyy").
    static func string(_ d: Date, _ template: String, bareYear: Bool, locale: Locale = CalFmt.locale) -> String {
        let f = DateFormatter()
        f.locale = locale
        f.setLocalizedDateFormatFromTemplate(template)
        if bareYear {
            f.dateFormat = f.dateFormat.replacingOccurrences(of: #"(y+)\s*'[^']*'\.?"#, with: "$1", options: .regularExpression)
        }
        return f.string(from: d).trimmingCharacters(in: .whitespaces)
    }

    static func capitalizedFirst(_ s: String, _ locale: Locale = CalFmt.locale) -> String {
        guard let first = s.first else { return s }
        return String(first).uppercased(with: locale) + s.dropFirst()
    }

    /// "13:00–14:00", "All day", or the start and end with their days for a multi-day event.
    static func when(_ inst: CalInstance) -> String {
        if inst.event.allDay {
            let cal = calendar
            let lastDay = inst.end.addingTimeInterval(-1)
            if cal.isDate(inst.start, inSameDayAs: lastDay) || lastDay < inst.start { return tr("cal_all_day") }
            return string(inst.start, "dMMM") + " – " + string(lastDay, "dMMM")
        }
        let cal = calendar
        if cal.isDate(inst.start, inSameDayAs: inst.end.addingTimeInterval(-1)) { return range(inst.start, inst.end) }
        return string(inst.start, "dMMMjmm") + " – " + string(inst.end, "dMMMjmm")
    }

    static func dayKey(_ d: Date) -> String {
        let c = calendar.dateComponents([.year, .month, .day], from: d)
        return String(format: "%04d-%02d-%02d", c.year ?? 0, c.month ?? 0, c.day ?? 0)
    }

    /// Monday of the week of `d`.
    static func weekStart(_ d: Date, calendar cal: Calendar = CalFmt.calendar) -> Date {
        let day = cal.startOfDay(for: d)
        let weekday = (cal.component(.weekday, from: day) + 5) % 7
        return cal.date(byAdding: .day, value: -weekday, to: day) ?? day
    }

    static func weekDays(_ d: Date) -> [Date] {
        let cal = calendar
        let mon = weekStart(d, calendar: cal)
        return (0..<7).compactMap { cal.date(byAdding: .day, value: $0, to: mon) }
    }

    /// The 35 or 42 days that show a month in a Monday-first grid.
    static func monthGrid(_ d: Date, alwaysSixWeeks: Bool = true) -> [Date] {
        let cal = calendar
        let comps = cal.dateComponents([.year, .month], from: d)
        guard let first = cal.date(from: comps), let count = cal.range(of: .day, in: .month, for: first)?.count else { return [] }
        let lead = (cal.component(.weekday, from: first) + 5) % 7
        guard let start = cal.date(byAdding: .day, value: -lead, to: first) else { return [] }
        let cells = alwaysSixWeeks ? 42 : Int((Double(lead + count) / 7).rounded(.up)) * 7
        return (0..<cells).compactMap { cal.date(byAdding: .day, value: $0, to: start) }
    }

    /// Weekday symbols Monday → Sunday.
    static func weekdaySymbols(_ style: KeyPath<Calendar, [String]> = \.shortStandaloneWeekdaySymbols) -> [String] {
        let cal = calendar
        let s = cal[keyPath: style].map { $0.uppercased(with: cal.locale) == $0 ? $0 : CalFmt.capitalizedFirst($0, cal.locale ?? locale) }
        return Array(s[1...] + s[..<1])
    }
}

// MARK: - Store

@MainActor
final class CalStore: ObservableObject {
    static let shared = CalStore(defaults: CalStore.defaultSettings())

    /// Settings (hidden calendars, sync, alerts) live in the app's defaults; sample runs (`K42_SAMPLE=1`) start from
    /// fresh ones so screenshots and UI tests do not depend on an earlier run.
    nonisolated static func defaultSettings(environment: [String: String] = ProcessInfo.processInfo.environment) -> UserDefaults {
        guard environment["K42_SAMPLE"] == "1", let d = UserDefaults(suiteName: "cal42-sample") else { return .standard }
        d.removePersistentDomain(forName: "cal42-sample")
        return d
    }

    /// Built-in calendars (stored names; the UI shows them translated). Colours as on the Mac.
    static let calendarCategories: [(name: String, color: Color)] = [
        ("Work", tone(0.745, 0.094, 0.365)),
        ("Meetings", tone(0.31, 0.275, 0.898)),
        ("Personal", tone(0.631, 0.384, 0.027)),
        ("Family", tone(0.07, 0.478, 0.243)),
    ]

    /// The Mac's calendar colour, lightened in dark mode so event titles stay readable on black.
    nonisolated static func tone(_ r: CGFloat, _ g: CGFloat, _ b: CGFloat) -> Color {
        Color(UIColor { trait in
            let k: CGFloat = trait.userInterfaceStyle == .dark ? 0.38 : 0
            return UIColor(red: r + (1 - r) * k, green: g + (1 - g) * k, blue: b + (1 - b) * k, alpha: 1)
        })
    }
    /// Calendar names written by earlier builds.
    static let legacyNames = ["Работа": "Work", "Встречи": "Meetings", "Личное": "Personal", "Семья": "Family"]

    @Published var events: [CalEvent] = []
    @Published var hiddenCalendars: Set<String> = [] { didSet { defaults.set(Array(hiddenCalendars), forKey: Keys.hidden) } }
    @Published var subscribedURLs: [String] = []
    @Published var syncStatus: String = ""
    /// The user turned system calendar sync on (asked for access only then).
    @Published private(set) var systemSync = false
    @Published private(set) var alertsOn = false
    /// The device's calendars (empty until sync is on and allowed).
    @Published private(set) var systemCalendars: [CalSystemCalendar] = []
    /// Device calendars shown and synced; nil means all of them.
    @Published var shownSystemCalendars: Set<String>? = nil {
        didSet { defaults.set(shownSystemCalendars.map(Array.init), forKey: Keys.shownSystem) }
    }
    /// Where new events go: a device calendar's id, or nil for CAL42's own "Work".
    @Published var newEventsCalendarID: String? = nil { didSet { defaults.set(newEventsCalendarID, forKey: Keys.newEvents) } }
    weak var undoManager: UndoManager?
    /// EventKit once access is granted; a fake in tests.
    var system: CalSystemCalendars?
    private var changeObserver: NSObjectProtocol?

    private let dir: URL
    private let defaults: UserDefaults
    private lazy var ekStore = EKEventStore()
    private var url: URL { dir.appendingPathComponent("calendar.json") }
    private var subsURL: URL { dir.appendingPathComponent("subscriptions.json") }

    enum Keys {
        static let hidden = "cal42.hiddenCalendars"
        static let systemSync = "cal42.systemSync"
        static let alerts = "cal42.alerts"
        static let shownSystem = "cal42.shownSystemCalendars"
        static let newEvents = "cal42.newEventsCalendar"
    }

    /// `K42_DATA_DIR` keeps test and snapshot runs out of the user's calendar; `K42_SAMPLE=1` without it uses a fresh
    /// temporary folder.
    nonisolated static func defaultDirectory(environment: [String: String] = ProcessInfo.processInfo.environment) -> URL {
        if let custom = environment["K42_DATA_DIR"], !custom.isEmpty { return URL(fileURLWithPath: custom, isDirectory: true) }
        if environment["K42_SAMPLE"] == "1" {
            let tmp = FileManager.default.temporaryDirectory.appendingPathComponent("cal42-sample", isDirectory: true)
            try? FileManager.default.removeItem(at: tmp)
            return tmp
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("CAL42", isDirectory: true)
    }

    init(directory: URL = CalStore.defaultDirectory(), defaults: UserDefaults = .standard,
         seed: Bool = true, environment: [String: String] = ProcessInfo.processInfo.environment) {
        dir = directory
        self.defaults = defaults
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        load()
        if let sd = try? Data(contentsOf: subsURL), let urls = try? JSONDecoder().decode([String].self, from: sd) {
            subscribedURLs = urls
        }
        hiddenCalendars = Set(defaults.stringArray(forKey: Keys.hidden) ?? [])
        systemSync = defaults.bool(forKey: Keys.systemSync)
        alertsOn = defaults.bool(forKey: Keys.alerts)
        shownSystemCalendars = (defaults.stringArray(forKey: Keys.shownSystem)).map(Set.init)
        newEventsCalendarID = defaults.string(forKey: Keys.newEvents)
        guard seed else { return }
        if environment["K42_SAMPLE"] == "1" { seedSample(); save() }
        else if events.isEmpty && !FileManager.default.fileExists(atPath: url.path) { seedWelcome() }
        if !subscribedURLs.isEmpty && environment["K42_SAMPLE"] != "1" { refreshSubscriptions() }
        if systemSync && EKEventStore.authorizationStatus(for: .event) == .fullAccess { connectSystem(CalEventKitCalendars(store: ekStore)) }
    }

    func load() {
        guard let d = try? Data(contentsOf: url), var arr = try? JSONDecoder().decode([CalEvent].self, from: d) else { return }
        for i in arr.indices { if let n = Self.legacyNames[arr[i].calendarName] { arr[i].calendarName = n } }
        events = arr.sorted { $0.startDate < $1.startDate }
    }

    func save() {
        events.sort { $0.startDate < $1.startDate }
        if let d = try? JSONEncoder().encode(events) { try? d.write(to: url, options: .atomic) }
        if alertsOn { scheduleAlerts() }
    }

    func saveSubscriptions() {
        if let d = try? JSONEncoder().encode(subscribedURLs) { try? d.write(to: subsURL, options: .atomic) }
    }

    func event(_ id: String) -> CalEvent? { events.first { $0.id == id } }

    /// Adds or replaces an event; Undo (⌘Z, shake) restores the previous state. An event in a device calendar is
    /// written back to it (its id can change when it is created there); one moved out of a device calendar becomes
    /// CAL42's own. Returns the stored event.
    @discardableResult
    func upsert(_ ev: CalEvent, actionName: String? = nil) -> CalEvent {
        let old = events.first { $0.id == ev.id }
        guard old != ev else { return ev }
        let stored = writeToSystem(ev, old: old)
        events.removeAll { $0.id == ev.id || $0.id == stored.id }
        events.append(stored)
        save()
        undoManager?.registerUndo(withTarget: self) { store in
            MainActor.assumeIsolated {
                if let old {
                    if stored.id != old.id { store.delete(stored.id, registerUndo: false) }
                    store.upsert(old, actionName: actionName)
                } else { store.delete(stored.id) }
            }
        }
        if let actionName { undoManager?.setActionName(actionName) }
        return stored
    }

    func delete(_ id: String, registerUndo: Bool = true) {
        guard let old = events.first(where: { $0.id == id }) else { return }
        if old.externalSource == "eventkit", systemSync, let system {
            do { try system.delete(old) } catch { syncStatus = tr("cal_sync_write_failed") }
        }
        events.removeAll { $0.id == id }
        save()
        guard registerUndo else { return }
        undoManager?.registerUndo(withTarget: self) { store in MainActor.assumeIsolated { store.upsert(old) } }
        undoManager?.setActionName(tr("cal_delete_event"))
    }

    /// The device-calendar side of `upsert`.
    private func writeToSystem(_ ev: CalEvent, old: CalEvent?) -> CalEvent {
        guard systemSync, let system else { return ev }
        if let target = ev.systemCalendarID {
            do { return try system.save(ev, calendarID: target) } catch {
                syncStatus = tr("cal_sync_write_failed")
                return ev
            }
        }
        guard let old, old.externalSource == "eventkit" else { return ev }
        // Moved to one of CAL42's own calendars: it leaves the device calendar.
        try? system.delete(old)
        var local = ev
        local.id = UUID().uuidString
        local.externalSource = "local"
        return local
    }

    /// Adds the events of an `.ics` file that are not here yet; returns how many were added.
    @discardableResult
    func importICS(text: String) -> Int {
        var added = 0
        for ev in CalICS.parse(text) where !events.contains(where: { $0.id == ev.id }) { events.append(ev); added += 1 }
        save()
        syncStatus = tr("cal_imported_n", added)
        return added
    }

    func importICS(_ u: URL) {
        let access = u.startAccessingSecurityScopedResource()
        defer { if access { u.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: u) else { syncStatus = tr("cal_load_failed"); return }
        importICS(text: String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? "")
    }

    /// The whole calendar as an `.ics` file in the temporary folder (for the share sheet and the file exporter).
    func exportFile(_ events: [CalEvent]? = nil, name: String = "CAL42.ics") -> URL {
        let u = FileManager.default.temporaryDirectory.appendingPathComponent(name)
        try? CalICS.export(events ?? self.events).write(to: u, atomically: true, encoding: .utf8)
        return u
    }

    // MARK: Subscriptions

    /// "webcal://…" and "https://…/basic.ics" both become an https address; nil when it is not a web address.
    static func normalizeSubscription(_ raw: String) -> URL? {
        var s = raw.trimmingCharacters(in: .whitespacesAndNewlines)
        if s.lowercased().hasPrefix("webcals://") { s = "https://" + s.dropFirst(10) }
        else if s.lowercased().hasPrefix("webcal://") { s = "https://" + s.dropFirst(9) }
        guard let u = URL(string: s), let scheme = u.scheme?.lowercased(), scheme == "https" || scheme == "http",
              u.host?.isEmpty == false else { return nil }
        return u
    }

    func subscribeICSURL(_ rawURL: String, persist: Bool = true) {
        guard let url = Self.normalizeSubscription(rawURL) else { syncStatus = tr("cal_not_address"); return }
        let key = url.absoluteString
        if persist && !subscribedURLs.contains(key) {
            subscribedURLs.append(key)
            saveSubscriptions()
        }
        syncStatus = tr("cal_loading")
        Task {
            do {
                let (data, _) = try await URLSession.shared.data(from: url)
                let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? ""
                let parsed = CalICS.parse(text)
                let calName = url.host ?? key
                var added = 0
                for var ev in parsed {
                    ev.externalSource = "ics-url"
                    if ev.calendarName == "Work" { ev.calendarName = calName }
                    if let i = events.firstIndex(where: { $0.id == ev.id }) {
                        if events[i].externalSource == "ics-url" { events[i] = ev }
                    } else {
                        events.append(ev); added += 1
                    }
                }
                save()
                syncStatus = tr("cal_subscription_updated", added)
            } catch {
                syncStatus = tr("cal_load_failed")
            }
        }
    }

    func refreshSubscriptions() { for u in subscribedURLs { subscribeICSURL(u, persist: false) } }

    func removeSubscription(_ urlStr: String) {
        subscribedURLs.removeAll { $0 == urlStr }
        saveSubscriptions()
        let host = URL(string: urlStr)?.host
        if let host { events.removeAll { $0.externalSource == "ics-url" && $0.calendarName == host }; save() }
        syncStatus = tr("cal_subscription_removed")
    }

    // MARK: System calendars (EventKit), as the Mac syncs with macOS calendars

    var systemAccessDenied: Bool {
        let s = EKEventStore.authorizationStatus(for: .event)
        return s == .denied || s == .restricted
    }

    /// Turning sync on asks for calendar access (only then) and copies the chosen device calendars' events; turning
    /// it off removes the copies (the device calendars keep their events).
    func setSystemSync(_ on: Bool) {
        if !on {
            systemSync = false
            defaults.set(false, forKey: Keys.systemSync)
            disconnectSystem()
            events.removeAll { $0.externalSource == "eventkit" }
            save()
            syncStatus = ""
            return
        }
        guard Bundle.main.object(forInfoDictionaryKey: "NSCalendarsFullAccessUsageDescription") != nil else {
            syncStatus = tr("cal_sync_unavailable")
            return
        }
        syncStatus = tr("cal_connecting")
        ekStore.requestFullAccessToEvents { granted, _ in
            Task { @MainActor in
                guard granted else {
                    self.systemSync = false
                    self.defaults.set(false, forKey: Keys.systemSync)
                    self.syncStatus = tr("cal_no_access")
                    return
                }
                self.ekStore.reset()
                self.connectSystem(CalEventKitCalendars(store: self.ekStore))
            }
        }
    }

    /// Starts syncing with `system` (EventKit, or a fake in tests) and follows its changes.
    func connectSystem(_ system: CalSystemCalendars, observe: Bool = true) {
        self.system = system
        systemSync = true
        defaults.set(true, forKey: Keys.systemSync)
        if observe, changeObserver == nil {
            changeObserver = NotificationCenter.default.addObserver(forName: .EKEventStoreChanged, object: ekStore, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated { self?.importSystemCalendars() }
            }
        }
        importSystemCalendars()
    }

    private func disconnectSystem() {
        if let changeObserver { NotificationCenter.default.removeObserver(changeObserver) }
        changeObserver = nil
        system = nil
        systemCalendars = []
    }

    /// The chosen device calendars' events from two months back to a year ahead (series once, repeated by CAL42).
    func importSystemCalendars(now: Date = Date()) {
        guard let system else { return }
        systemCalendars = system.calendars()
        let cal = Calendar.current
        let start = cal.date(byAdding: .day, value: -60, to: now) ?? now
        let end = cal.date(byAdding: .day, value: 365, to: now) ?? now
        let fresh = system.events(from: start, to: end, calendarIDs: shownSystemCalendars)
        events.removeAll { $0.externalSource == "eventkit" }
        events.append(contentsOf: fresh)
        save()
        syncStatus = tr("cal_synced_n", fresh.count)
    }

    func isShown(_ c: CalSystemCalendar) -> Bool { shownSystemCalendars?.contains(c.id) ?? true }

    func setShown(_ c: CalSystemCalendar, _ on: Bool) {
        var set = shownSystemCalendars ?? Set(systemCalendars.map(\.id))
        if on { set.insert(c.id) } else { set.remove(c.id) }
        shownSystemCalendars = set
        if !on && newEventsCalendarID == c.id { newEventsCalendarID = nil }
        importSystemCalendars()
    }

    /// Device calendars an event can be written to.
    var writableSystemCalendars: [CalSystemCalendar] { systemCalendars.filter { $0.writable && isShown($0) } }

    /// Calendar name and device calendar of a new event.
    var newEventCalendar: (name: String, systemID: String?) {
        if systemSync, let id = newEventsCalendarID, let c = writableSystemCalendars.first(where: { $0.id == id }) {
            return (c.title, c.id)
        }
        return ("Work", nil)
    }

    // MARK: Alerts (local notifications; no server)

    func setAlerts(_ on: Bool) {
        if !on {
            alertsOn = false
            defaults.set(false, forKey: Keys.alerts)
            UNUserNotificationCenter.current().removeAllPendingNotificationRequests()
            return
        }
        UNUserNotificationCenter.current().requestAuthorization(options: [.alert, .sound]) { granted, _ in
            Task { @MainActor in
                self.alertsOn = granted
                self.defaults.set(granted, forKey: Keys.alerts)
                if granted { self.scheduleAlerts() } else { self.syncStatus = tr("cal_alerts_denied") }
            }
        }
    }

    /// The next 60 alerts within two weeks (iOS keeps at most 64 pending local notifications per app).
    func scheduleAlerts(now: Date = Date()) {
        let center = UNUserNotificationCenter.current()
        center.removeAllPendingNotificationRequests()
        var requests: [UNNotificationRequest] = []
        for offset in 0..<14 {
            guard let day = Calendar.current.date(byAdding: .day, value: offset, to: now) else { continue }
            for inst in instances(on: day) {
                guard let m = inst.event.reminder.minutes else { continue }
                let fire = inst.start.addingTimeInterval(-Double(m) * 60)
                guard fire > now, requests.count < 60 else { continue }
                let content = UNMutableNotificationContent()
                content.title = inst.event.title
                content.body = inst.event.allDay ? tr("cal_all_day") : CalFmt.dayAndRange(inst.start, inst.end)
                content.sound = .default
                let comps = Calendar.current.dateComponents([.year, .month, .day, .hour, .minute], from: fire)
                requests.append(UNNotificationRequest(identifier: "cal42-" + inst.id, content: content,
                                                      trigger: UNCalendarNotificationTrigger(dateMatching: comps, repeats: false)))
            }
        }
        requests.forEach { center.add($0) }
    }

    // MARK: Queries

    /// All calendar names: built-in ones first, then calendars from the device or subscriptions.
    var allCalendarNames: [String] {
        var names = Self.calendarCategories.map(\.name)
        for ev in events where !names.contains(ev.calendarName) { names.append(ev.calendarName) }
        return names
    }

    struct CalendarChoice { let key: String; let name: String; let label: String }

    /// The editor's calendar menu: CAL42's own calendars, then the writable device calendars (with their account),
    /// plus the event's current one.
    func calendarChoices(including ev: CalEvent) -> [CalendarChoice] {
        var out = allCalendarNames.filter { name in !events.contains { $0.calendarName == name && $0.externalSource == "eventkit" } || Self.calendarCategories.contains { $0.name == name } }
            .map { CalendarChoice(key: $0, name: $0, label: Self.displayName($0)) }
        if systemSync {
            var cals = writableSystemCalendars
            if let id = ev.systemCalendarID, !cals.contains(where: { $0.id == id }), let c = systemCalendars.first(where: { $0.id == id }) { cals.append(c) }
            out += cals.map { CalendarChoice(key: "ek:" + $0.id, name: $0.title, label: $0.account.isEmpty ? $0.title : "\($0.title) · \($0.account)") }
        }
        if !out.contains(where: { $0.key == (ev.systemCalendarID.map { "ek:" + $0 } ?? ev.calendarName) }) {
            out.append(CalendarChoice(key: ev.systemCalendarID.map { "ek:" + $0 } ?? ev.calendarName, name: ev.calendarName,
                                      label: Self.displayName(ev.calendarName)))
        }
        return out
    }

    static func displayName(_ name: String) -> String {
        switch name {
        case "Work": return tr("cal_cal_work")
        case "Meetings": return tr("cal_cal_meetings")
        case "Personal": return tr("cal_cal_personal")
        case "Family": return tr("cal_cal_family")
        default: return name
        }
    }

    static func color(for name: String) -> Color {
        if let c = calendarCategories.first(where: { $0.name == name })?.color { return c }
        let palette: [Color] = [.teal, .orange, .purple, .brown, .cyan]
        var h = 5381
        for b in name.utf8 { h = ((h << 5) &+ h) &+ Int(b) }
        return palette[abs(h) % palette.count]
    }

    func isVisible(_ ev: CalEvent, query: String) -> Bool {
        if hiddenCalendars.contains(ev.calendarName) { return false }
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !q.isEmpty && !ev.title.lowercased().contains(q) && !ev.notes.lowercased().contains(q)
            && !ev.location.lowercased().contains(q) && !ev.attendees.contains(where: { $0.lowercased().contains(q) }) {
            return false
        }
        return true
    }

    func toggleCalendar(_ name: String) {
        if hiddenCalendars.contains(name) { hiddenCalendars.remove(name) } else { hiddenCalendars.insert(name) }
    }

    /// Occurrences on a day with their actual start and end (repeating events land on that day; all-day events on
    /// every day they cover).
    func instances(on day: Date, query: String = "", calendar cal: Calendar = CalFmt.calendar) -> [CalInstance] {
        Self.instances(of: events.filter { isVisible($0, query: query) }, on: day, calendar: cal)
    }

    nonisolated static func instances(of events: [CalEvent], on day: Date, calendar cal: Calendar) -> [CalInstance] {
        var out: [CalInstance] = []
        let dayStart = cal.startOfDay(for: day)
        let dayEnd = cal.date(byAdding: .day, value: 1, to: dayStart) ?? dayStart
        for ev in events {
            let duration = max(0, ev.endDate.timeIntervalSince(ev.startDate))
            if ev.allDay {
                if ev.startDate < dayEnd && max(ev.endDate, ev.startDate.addingTimeInterval(1)) > dayStart {
                    out.append(CalInstance(event: ev, start: ev.startDate, end: ev.endDate)); continue
                }
            } else if cal.isDate(ev.startDate, inSameDayAs: day) {
                out.append(CalInstance(event: ev, start: ev.startDate, end: ev.endDate)); continue
            }
            guard dayStart > ev.startDate else { continue }
            let repeats: Bool
            switch ev.repeatRule {
            case .none: repeats = false
            case .daily: repeats = true
            case .weekly: repeats = cal.component(.weekday, from: ev.startDate) == cal.component(.weekday, from: day)
            case .monthly: repeats = cal.component(.day, from: ev.startDate) == cal.component(.day, from: day)
            }
            guard repeats else { continue }
            let t = cal.dateComponents([.hour, .minute], from: ev.startDate)
            let start = cal.date(bySettingHour: t.hour ?? 0, minute: t.minute ?? 0, second: 0, of: day) ?? day
            out.append(CalInstance(event: ev, start: start, end: start.addingTimeInterval(duration)))
        }
        return out.sorted { ($0.event.allDay ? 0 : 1, $0.start) < ($1.event.allDay ? 0 : 1, $1.start) }
    }

    /// Events that overlap a proposed time (shown while typing, before saving).
    func conflicts(start: Date, end: Date, excluding id: String? = nil) -> [CalInstance] {
        instances(on: start).filter { !$0.event.allDay && $0.event.id != id && $0.start < end && $0.end > start }
    }

    /// Search results: every matching event once (its next occurrence for repeating ones), soonest first.
    func search(_ query: String) -> [CalInstance] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return [] }
        return events.filter { isVisible($0, query: q) }
            .map { CalInstance(event: $0, start: $0.startDate, end: $0.endDate) }
            .sorted { $0.start < $1.start }
    }

    // MARK: Seeds

    private func seedWelcome() {
        let cal = Calendar.current
        let today11 = cal.date(bySettingHour: 11, minute: 0, second: 0, of: Date()) ?? Date()
        let today15 = cal.date(bySettingHour: 15, minute: 0, second: 0, of: Date()) ?? Date()
        let tomorrow10 = cal.date(byAdding: .day, value: 1, to: cal.date(bySettingHour: 10, minute: 0, second: 0, of: Date()) ?? Date()) ?? Date()
        events = [
            CalEvent(id: "cal-1", title: tr("cal_seed_standup"), startDate: today11, endDate: today11.addingTimeInterval(1800),
                     location: "COM42", notes: tr("cal_seed_standup_notes"), callURL: "com42://join/daily-standup",
                     calendarName: "Meetings", repeatRule: .daily, reminder: .m5),
            CalEvent(id: "cal-2", title: tr("cal_seed_release"), startDate: today15, endDate: today15.addingTimeInterval(5400),
                     location: "COM42", callURL: "com42://join/release-review", calendarName: "Work"),
            CalEvent(id: "cal-3", title: tr("cal_seed_gym"), startDate: tomorrow10, endDate: tomorrow10.addingTimeInterval(3600),
                     calendarName: "Personal", repeatRule: .weekly, reminder: .h1),
        ]
        save()
    }

    /// `K42_SAMPLE=1`: the Mac's sample week, for snapshots and UI tests.
    private func seedSample() {
        let cal = CalFmt.calendar
        let today = cal.startOfDay(for: Date())
        let weekday = (cal.component(.weekday, from: today) + 5) % 7
        let monday = cal.date(byAdding: .day, value: -weekday, to: today) ?? today
        func at(_ day: Int, _ h: Double) -> Date {
            (cal.date(byAdding: .day, value: day, to: monday) ?? monday).addingTimeInterval(h * 3600)
        }
        func ev(_ id: String, _ day: Int, _ a: Double, _ b: Double, _ t: String, _ c: String, call: String = "", who: [String] = []) -> CalEvent {
            CalEvent(id: id, title: t, startDate: at(day, a), endDate: at(day, b), callURL: call, calendarName: c, attendees: who)
        }
        events = [
            ev("s1", 0, 10, 11, tr("cal_seed_planning"), "Work"),
            ev("s2", 1, 13, 14, tr("cal_seed_lunch"), "Personal"),
            ev("s3", 2, 11, 12.5, tr("cal_seed_budget"), "Work"),
            ev("s4", weekday, 15, 16, tr("cal_seed_project_call"), "Work", call: "com42://join/project",
               who: ["Max Petrov <max@example.com>", "Irina Sokolova <irina@example.com>"]),
            ev("s5", 4, 9.5, 10.5, tr("cal_seed_delivery"), "Work"),
            ev("s6", 5, 12, 13.5, tr("cal_seed_exhibition"), "Family"),
            ev("s7", 6, 17, 18, tr("cal_seed_training"), "Personal"),
        ]
    }
}

// MARK: - COM42 call links

enum CalCall {
    /// "Add COM42 call": a https://com.off42.cc/join/… link named after the title, as on the Mac.
    static func newLink(title: String) -> String {
        let slug = title.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
        let code = slug.isEmpty ? "meet-\(Int.random(in: 1000...9999))" : String(slug.prefix(24))
        return "https://com.off42.cc/join/\(code)"
    }

    /// The room code of a COM42 link (web or app form), nil for other addresses.
    static func room(_ link: String) -> String? {
        guard let u = URL(string: link.trimmingCharacters(in: .whitespaces)) else { return nil }
        if u.scheme == "com42" {
            let path = ((u.host ?? "") + u.path).split(separator: "/").map(String.init)
            if path.first == "join", path.count > 1 { return path[1] }
            return path.last
        }
        if u.host == "com.off42.cc" {
            let path = u.path.split(separator: "/").map(String.init)
            if path.first == "join", path.count > 1 { return path[1] }
        }
        return nil
    }

    /// The app link (`com42://join/…`) first, the web link when COM42 is not installed; other addresses as they are.
    static func targets(_ link: String) -> [URL] {
        let trimmed = link.trimmingCharacters(in: .whitespaces)
        guard let room = room(trimmed) else { return URL(string: trimmed).map { [$0] } ?? [] }
        let code = room.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? room
        return [URL(string: "com42://join/\(code)"), URL(string: "https://com.off42.cc/join/\(code)")].compactMap { $0 }
    }

    /// Notes as other calendars get them: the user's notes, then "COM42: <link>" and, where the calendar cannot
    /// hold participants, "Participants: …" — fixed English tokens, read back by `splitNotes`.
    static func composeNotes(_ notes: String, call: String, attendees: [String]) -> String {
        var lines: [String] = []
        let link = call.trimmingCharacters(in: .whitespaces)
        if !link.isEmpty { lines.append("COM42: \(link)") }
        if !attendees.isEmpty { lines.append("Participants: " + attendees.joined(separator: "; ")) }
        let body = notes.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !lines.isEmpty else { return body }
        return (body.isEmpty ? "" : body + "\n\n") + lines.joined(separator: "\n")
    }

    /// The user's notes without CAL42's trailer lines, and what those lines held. A COM42 link anywhere in the notes
    /// (an invitation from another app) counts as the call.
    static func splitNotes(_ text: String) -> (notes: String, call: String?, attendees: [String]) {
        var call: String? = nil
        var attendees: [String] = []
        var kept: [Substring] = []
        for line in text.split(separator: "\n", omittingEmptySubsequences: false) {
            let t = line.trimmingCharacters(in: .whitespaces)
            if t.hasPrefix("COM42: ") {
                call = String(t.dropFirst(7)).trimmingCharacters(in: .whitespaces)
            } else if t.hasPrefix("Participants: ") {
                attendees = t.dropFirst(14).split(separator: ";").map { $0.trimmingCharacters(in: .whitespaces) }
                    .filter { !$0.isEmpty }
            } else {
                kept.append(line)
            }
        }
        if call == nil {
            call = text.split(whereSeparator: { $0.isWhitespace || $0 == "<" || $0 == ">" || $0 == "\"" })
                .map(String.init).first { room($0) != nil }
        }
        let notes = kept.joined(separator: "\n").trimmingCharacters(in: .whitespacesAndNewlines)
        return (notes, call, attendees)
    }

    @MainActor static func join(_ link: String) {
        var queue = targets(link)
        func next() {
            guard !queue.isEmpty else { return }
            let u = queue.removeFirst()
            UIApplication.shared.open(u, options: [:]) { ok in if !ok { next() } }
        }
        next()
    }
}

// MARK: - Contacts (participants)

/// OFF42 contacts (`Application Support/OFF42/contacts.json`, the Mac's format) for participant suggestions.
enum CalContacts {
    struct Contact: Decodable, Hashable {
        var id: String
        var name: String
        var email: String
    }

    static func load() -> [Contact] {
        let u = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0]
            .appendingPathComponent("OFF42/contacts.json")
        guard let d = try? Data(contentsOf: u), let list = try? JSONDecoder().decode([Contact].self, from: d) else { return [] }
        return list.filter { !$0.name.isEmpty || !$0.email.isEmpty }
    }

    /// "Name <email>" as the Mac stores participants.
    static func label(name: String, email: String) -> String {
        let n = name.trimmingCharacters(in: .whitespaces), e = email.trimmingCharacters(in: .whitespaces)
        if e.isEmpty { return n }
        if n.isEmpty || n == e { return e }
        return "\(n) <\(e)>"
    }

    /// The name and the address of "Name <email>" (either may be empty).
    static func split(_ label: String) -> (name: String, email: String) {
        if let lt = label.firstIndex(of: "<"), let gt = label.lastIndex(of: ">"), lt < gt {
            return (label[..<lt].trimmingCharacters(in: .whitespaces), String(label[label.index(after: lt)..<gt]))
        }
        return label.contains("@") ? ("", label.trimmingCharacters(in: .whitespaces)) : (label, "")
    }

    static func initials(_ raw: String) -> String {
        let (n, e) = split(raw)
        let name = n.isEmpty ? e : n
        let parts = name.split(whereSeparator: { $0.isWhitespace || $0 == "@" || $0 == "." })
        if parts.count >= 2, let a = parts[0].first, let b = parts[1].first { return "\(a)\(b)".uppercased() }
        return String(name.prefix(2)).uppercased()
    }

    static func avatarColor(_ s: String) -> Color {
        let palette: [Color] = [Color(red: 0.055, green: 0.486, blue: 0.525), Color(red: 0.745, green: 0.094, blue: 0.365),
                                Color(red: 0.278, green: 0.333, blue: 0.412), Color(red: 0.427, green: 0.247, blue: 0.839),
                                Color(red: 0.07, green: 0.478, blue: 0.243)]
        var h = 5381
        for b in s.lowercased().utf8 { h = ((h << 5) &+ h) &+ Int(b) }
        return palette[abs(h) % palette.count]
    }
}

// MARK: - Layout helpers

enum CalLayout {
    /// Overlapping events sit side by side (the Mac's lanes).
    static func lanes(_ list: [CalInstance]) -> [(inst: CalInstance, lane: Int, lanes: Int)] {
        var out: [(inst: CalInstance, lane: Int, lanes: Int)] = []
        var cluster: [(CalInstance, Int)] = []
        var laneEnds: [Date] = []
        var clusterEnd = Date.distantPast
        func flush() {
            let n = max(1, laneEnds.count)
            out += cluster.map { ($0.0, $0.1, n) }
            cluster = []; laneEnds = []
        }
        for inst in list {
            if inst.start >= clusterEnd { flush() }
            if let free = laneEnds.firstIndex(where: { $0 <= inst.start }) {
                laneEnds[free] = inst.end; cluster.append((inst, free))
            } else {
                laneEnds.append(inst.end); cluster.append((inst, laneEnds.count - 1))
            }
            clusterEnd = max(clusterEnd, inst.end)
        }
        flush()
        return out
    }
}
