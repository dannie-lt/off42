import AppKit
import Combine
import EventKit
import Shared
import SwiftUI

// MARK: - Model & RFC 5545 `.ics` Codec

/// Raw values are the stored form (calendar.json written by earlier builds); `title` is what the UI shows.
enum CalRepeat: String, CaseIterable, Codable {
    case none = "Не повторять"
    case daily = "Каждый день"
    case weekly = "Каждую неделю"
    case monthly = "Каждый месяц"

    var title: String {
        switch self {
        case .none: return L("Does not repeat")
        case .daily: return L("Every day")
        case .weekly: return L("Every week")
        case .monthly: return L("Every month")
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
        case .none: return L("No reminder")
        case .m5: return L("5 minutes before")
        case .m15: return L("15 minutes before")
        case .h1: return L("1 hour before")
        }
    }
}

struct CalEvent: Identifiable, Codable, Equatable {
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
}

/// One occurrence of an event on a given day (repeating events keep their time of day).
struct CalInstance: Identifiable {
    let event: CalEvent
    let start: Date
    let end: Date
    var id: String { event.id + "@" + String(Int(start.timeIntervalSince1970)) }
}

enum ICSCodec {
    private static let icsFmt: DateFormatter = {
        let f = DateFormatter(); f.locale = Locale(identifier: "en_US_POSIX"); f.dateFormat = "yyyyMMdd'T'HHmmss"; return f
    }()

    static func export(_ events: [CalEvent]) -> String {
        var out = "BEGIN:VCALENDAR\r\nVERSION:2.0\r\nPRODID:-//OFF42//CAL42 1.0//EN\r\n"
        for ev in events {
            out += "BEGIN:VEVENT\r\nUID:\(ev.id)\r\nSUMMARY:\(ev.title.replacingOccurrences(of: ",", with: "\\,"))\r\n"
            out += "DTSTART:\(icsFmt.string(from: ev.startDate))\r\nDTEND:\(icsFmt.string(from: ev.endDate))\r\n"
            if !ev.location.isEmpty { out += "LOCATION:\(ev.location)\r\n" }
            if !ev.notes.isEmpty { out += "DESCRIPTION:\(ev.notes.replacingOccurrences(of: "\n", with: "\\n"))\r\n" }
            if !ev.callURL.isEmpty { out += "URL:\(ev.callURL)\r\n" }
            out += "END:VEVENT\r\n"
        }
        return out + "END:VCALENDAR\r\n"
    }

    static func parse(_ input: String) -> [CalEvent] {
        let norm = input.replacingOccurrences(of: "\r\n", with: "\n")
        var list: [CalEvent] = []
        var cur: CalEvent? = nil
        for line in norm.split(separator: "\n").map({ $0.trimmingCharacters(in: .whitespaces) }) {
            if line == "BEGIN:VEVENT" {
                cur = CalEvent(id: UUID().uuidString, title: L("(No title)"), startDate: Date(), endDate: Date().addingTimeInterval(3600), location: "", notes: "", callURL: "", calendarName: "Work")
            } else if line == "END:VEVENT", let ev = cur {
                list.append(ev); cur = nil
            } else if var ev = cur, let idx = line.firstIndex(of: ":") {
                let rawKey = String(line[..<idx])
                let key = rawKey.split(separator: ";").first.map(String.init)?.uppercased() ?? rawKey.uppercased()
                let val = String(line[line.index(after: idx)...]).replacingOccurrences(of: "\\n", with: "\n").replacingOccurrences(of: "\\,", with: ",")
                switch key {
                case "UID": ev.id = val
                case "SUMMARY": ev.title = val
                case "DTSTART": if let d = parseDate(val) { ev.startDate = d }
                case "DTEND": if let d = parseDate(val) { ev.endDate = d }
                case "LOCATION": ev.location = val
                case "DESCRIPTION": ev.notes = val
                case "URL": ev.callURL = val
                default: break
                }
                cur = ev
            }
        }
        return list
    }

    private static func parseDate(_ s: String) -> Date? {
        let digits = s.filter(\.isNumber)
        guard digits.count >= 14 else { return nil }
        return icsFmt.date(from: String(digits.prefix(8)) + "T" + String(digits.dropFirst(8).prefix(6)))
    }
}

// MARK: - Formatting (follows the app language, not only the system locale)

enum CalFmt {
    static var locale: Locale { Locale(identifier: Language.current.rawValue) }

    static var calendar: Calendar {
        var c = Calendar.current
        c.locale = locale
        c.firstWeekday = 2 // Monday-first weeks (the grid is built Monday → Sunday)
        return c
    }

    static func string(_ d: Date, _ template: String) -> String {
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
}

// MARK: - Store

final class CalStore: ObservableObject {
    static let shared = CalStore()
    static let accent = Color(red: 0.745, green: 0.094, blue: 0.365) // #BE185D
    /// Built-in calendars. Names are stored keys; the UI shows `L(name)`.
    static let calendarCategories: [(name: String, color: Color)] = [
        ("Work", Color(red: 0.745, green: 0.094, blue: 0.365)),
        ("Meetings", Color(red: 0.31, green: 0.275, blue: 0.898)),
        ("Personal", Color(red: 0.631, green: 0.384, blue: 0.027)),
        ("Family", Color(red: 0.07, green: 0.478, blue: 0.243)),
    ]
    /// Calendar names written by earlier builds.
    static let legacyNames = ["Работа": "Work", "Встречи": "Meetings", "Личное": "Personal", "Семья": "Family"]

    @Published var events: [CalEvent] = []
    @Published var enabledCalendars: Set<String> = ["Work", "Meetings", "Personal", "Family"]
    @Published var subscribedURLs: [String] = []
    @Published var syncStatus: String = ""
    @Published var macCalendarsConnected = false
    weak var undoManager: UndoManager?
    private let ekStore = EKEventStore()

    /// `K42_DATA_DIR` keeps debug and snapshot runs out of the user's calendar.
    private static let dir: URL = {
        let base: URL
        if let custom = ProcessInfo.processInfo.environment["K42_DATA_DIR"] {
            base = URL(fileURLWithPath: custom, isDirectory: true)
        } else {
            base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
                .appendingPathComponent("CAL42", isDirectory: true)
        }
        try? FileManager.default.createDirectory(at: base, withIntermediateDirectories: true)
        return base
    }()
    private let url = CalStore.dir.appendingPathComponent("calendar.json")
    private let subsURL = CalStore.dir.appendingPathComponent("subscriptions.json")

    init() {
        load()
        if let sd = try? Data(contentsOf: subsURL),
           let urls = try? JSONDecoder().decode([String].self, from: sd) {
            subscribedURLs = urls
        }
        macCalendarsConnected = events.contains { $0.externalSource == "eventkit" }
        if ProcessInfo.processInfo.environment["K42_SAMPLE"] == "1" { seedSample() }
        else if events.isEmpty { seedWelcome() }
        if !subscribedURLs.isEmpty { refreshSubscriptions() }
    }

    func saveSubscriptions() {
        if let d = try? JSONEncoder().encode(subscribedURLs) { try? d.write(to: subsURL, options: .atomic) }
    }

    func refreshSubscriptions() {
        for u in subscribedURLs { subscribeICSURL(u, persist: false) }
    }

    func removeSubscription(_ urlStr: String) {
        subscribedURLs.removeAll { $0 == urlStr }
        saveSubscriptions()
        syncStatus = L("Subscription removed")
    }

    func load() {
        guard let d = try? Data(contentsOf: url), var arr = try? JSONDecoder().decode([CalEvent].self, from: d) else { return }
        for i in arr.indices { if let n = Self.legacyNames[arr[i].calendarName] { arr[i].calendarName = n } }
        events = arr.sorted { $0.startDate < $1.startDate }
    }

    func save() {
        events.sort { $0.startDate < $1.startDate }
        if let d = try? JSONEncoder().encode(events) { try? d.write(to: url, options: .atomic) }
    }

    /// Adds or replaces an event; ⌘Z restores the previous state.
    func upsert(_ ev: CalEvent, actionName: String? = nil) {
        let old = events.first { $0.id == ev.id }
        guard old != ev else { return }
        if let i = events.firstIndex(where: { $0.id == ev.id }) { events[i] = ev } else { events.append(ev) }
        save()
        undoManager?.registerUndo(withTarget: self) { store in
            if let old { store.upsert(old, actionName: actionName) } else { store.delete(ev.id) }
        }
        if let actionName { undoManager?.setActionName(actionName) }
    }

    func delete(_ id: String) {
        guard let old = events.first(where: { $0.id == id }) else { return }
        events.removeAll { $0.id == id }
        save()
        undoManager?.registerUndo(withTarget: self) { $0.upsert(old) }
        undoManager?.setActionName(L("Delete Event"))
    }

    func importICS(_ u: URL) {
        guard let s = try? String(contentsOf: u, encoding: .utf8) else { return }
        var added = 0
        for ev in ICSCodec.parse(s) where !events.contains(where: { $0.id == ev.id }) { events.append(ev); added += 1 }
        save()
        syncStatus = L("Imported %d events", added)
    }

    /// Sync with the calendars macOS already has (iCloud, Google, Exchange and others set up in System Settings).
    func syncMacOSCalendars() {
        syncStatus = L("Connecting to Mac calendars…")
        ekStore.requestFullAccessToEvents { [weak self] granted, _ in
            DispatchQueue.main.async {
                guard let self else { return }
                guard granted else {
                    self.syncStatus = L("No access to Mac calendars. Allow it in System Settings › Privacy & Security › Calendars.")
                    return
                }
                let cal = Calendar.current
                let start = cal.date(byAdding: .day, value: -30, to: Date()) ?? Date()
                let end = cal.date(byAdding: .day, value: 90, to: Date()) ?? Date()
                let pred = self.ekStore.predicateForEvents(withStart: start, end: end, calendars: nil)
                var count = 0
                for ek in self.ekStore.events(matching: pred) {
                    let calTitle = ek.calendar?.title ?? "macOS"
                    self.enabledCalendars.insert(calTitle)
                    let mapped = CalEvent(
                        id: "ek-\(ek.eventIdentifier ?? UUID().uuidString)",
                        title: ek.title ?? L("(No title)"),
                        startDate: ek.startDate,
                        endDate: ek.endDate,
                        location: ek.location ?? "",
                        notes: ek.notes ?? "",
                        callURL: ek.url?.absoluteString ?? "",
                        calendarName: calTitle,
                        attendees: (ek.attendees ?? []).compactMap { $0.name ?? $0.url.absoluteString },
                        externalSource: "eventkit"
                    )
                    if let idx = self.events.firstIndex(where: { $0.id == mapped.id }) {
                        self.events[idx] = mapped
                    } else {
                        self.events.append(mapped)
                    }
                    count += 1
                }
                self.save()
                self.macCalendarsConnected = true
                self.syncStatus = L("Synced %d events from Mac calendars", count)
            }
        }
    }

    /// Subscribe to a public or team `.ics` / `webcal://` address.
    func subscribeICSURL(_ rawURL: String, persist: Bool = true) {
        let normalized = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "webcal://", with: "https://")
        guard let url = URL(string: normalized), url.scheme?.hasPrefix("http") == true else {
            syncStatus = L("This is not a calendar address")
            return
        }
        if persist && !subscribedURLs.contains(normalized) {
            subscribedURLs.append(normalized)
            saveSubscriptions()
        }
        syncStatus = L("Loading calendar…")
        Task {
            do {
                let (data, _) = try await URLSession.shared.data(from: url)
                let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? ""
                let parsed = ICSCodec.parse(text)
                await MainActor.run {
                    var added = 0
                    for var ev in parsed where !self.events.contains(where: { $0.id == ev.id }) {
                        ev.externalSource = "ics-url"
                        self.events.append(ev)
                        added += 1
                    }
                    self.save()
                    self.syncStatus = L("Subscription updated: %d new events", added)
                }
            } catch {
                await MainActor.run { self.syncStatus = L("Could not load the calendar") }
            }
        }
    }

    /// All calendar names: built-in ones first, then calendars that came from macOS or subscriptions.
    var allCalendarNames: [String] {
        var names = Self.calendarCategories.map(\.name)
        for ev in events where !names.contains(ev.calendarName) { names.append(ev.calendarName) }
        return names
    }

    static func displayName(_ name: String) -> String {
        calendarCategories.contains { $0.name == name } ? L(name) : name
    }

    static func color(for name: String) -> Color {
        if let c = calendarCategories.first(where: { $0.name == name })?.color { return c }
        let palette: [Color] = [.teal, .orange, .purple, .brown, .cyan]
        var h = 5381
        for b in name.utf8 { h = ((h << 5) &+ h) &+ Int(b) }
        return palette[abs(h) % palette.count]
    }

    func isVisible(_ ev: CalEvent, query: String) -> Bool {
        if !enabledCalendars.contains(ev.calendarName) && allCalendarNames.contains(ev.calendarName)
            && (Self.calendarCategories.contains { $0.name == ev.calendarName } || ev.externalSource != "local") {
            return false
        }
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        if !q.isEmpty && !ev.title.lowercased().contains(q) && !ev.notes.lowercased().contains(q)
            && !ev.location.lowercased().contains(q) {
            return false
        }
        return true
    }

    func occurrences(on day: Date, query: String = "") -> [CalEvent] {
        instances(on: day, query: query).map(\.event)
    }

    /// Occurrences on a day with their actual start and end (repeating events land on that day).
    func instances(on day: Date, query: String = "") -> [CalInstance] {
        let cal = Calendar.current
        var out: [CalInstance] = []
        for ev in events where isVisible(ev, query: query) {
            let duration = max(0, ev.endDate.timeIntervalSince(ev.startDate))
            if cal.isDate(ev.startDate, inSameDayAs: day) {
                out.append(CalInstance(event: ev, start: ev.startDate, end: ev.endDate))
                continue
            }
            guard cal.startOfDay(for: day) > ev.startDate else { continue }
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
        return out.sorted { $0.start < $1.start }
    }

    /// Events that overlap a proposed time (shown while typing, before saving).
    func conflicts(start: Date, end: Date, excluding id: String? = nil) -> [CalInstance] {
        instances(on: start).filter { $0.event.id != id && $0.start < end && $0.end > start }
    }

    private func seedWelcome() {
        let cal = Calendar.current
        let today11 = cal.date(bySettingHour: 11, minute: 0, second: 0, of: Date()) ?? Date()
        let today15 = cal.date(bySettingHour: 15, minute: 0, second: 0, of: Date()) ?? Date()
        let tomorrow10 = cal.date(byAdding: .day, value: 1, to: today11) ?? Date()
        events = [
            CalEvent(id: "cal-1", title: L("Team stand-up"), startDate: today11, endDate: today11.addingTimeInterval(1800),
                     location: "COM42", notes: L("Daily team check-in."), callURL: "com42://join/daily-standup", calendarName: "Meetings", repeatRule: .daily, reminder: .m5),
            CalEvent(id: "cal-2", title: L("Release review"), startDate: today15, endDate: today15.addingTimeInterval(5400),
                     location: "COM42", notes: "", callURL: "com42://join/release-review", calendarName: "Work", repeatRule: .none, reminder: .m15),
            CalEvent(id: "cal-3", title: L("Gym"), startDate: tomorrow10, endDate: tomorrow10.addingTimeInterval(3600),
                     location: "", notes: "", callURL: "", calendarName: "Personal", repeatRule: .weekly, reminder: .h1)
        ]
        save()
    }

    /// `K42_SAMPLE=1`: the week from the sketch, for snapshots (written to `K42_DATA_DIR` only).
    private func seedSample() {
        let cal = CalFmt.calendar
        let today = cal.startOfDay(for: Date())
        let weekday = (cal.component(.weekday, from: today) + 5) % 7
        let monday = cal.date(byAdding: .day, value: -weekday, to: today) ?? today
        func at(_ day: Int, _ h: Double) -> Date {
            let d = cal.date(byAdding: .day, value: day, to: monday) ?? monday
            return d.addingTimeInterval(h * 3600)
        }
        func ev(_ id: String, _ day: Int, _ a: Double, _ b: Double, _ t: String, _ c: String, call: String = "", who: [String] = []) -> CalEvent {
            CalEvent(id: id, title: t, startDate: at(day, a), endDate: at(day, b), location: "", notes: "", callURL: call,
                     calendarName: c, repeatRule: .none, reminder: .m15, attendees: who)
        }
        events = [
            ev("s1", 0, 10, 11, L("Planning"), "Work"),
            ev("s2", 1, 13, 14, L("Lunch with Ira"), "Personal"),
            ev("s3", 2, 11, 12.5, L("Budget review"), "Work"),
            ev("s4", weekday, 15, 16, L("Project call"), "Work", call: "com42://join/project",
               who: ["Max Petrov <max@example.com>", "Irina Sokolova <irina@example.com>"]),
            ev("s5", 4, 9.5, 10.5, L("Warehouse delivery"), "Work"),
            ev("s6", 5, 12, 13.5, L("Exhibition"), "Family"),
            ev("s7", 6, 17, 18, L("Training"), "Personal"),
        ]
    }
}

// MARK: - Quick add: a phrase becomes an event ("Lunch with Ira tomorrow at 1pm")

struct QuickAddResult: Equatable {
    var title: String
    var start: Date
    var end: Date
}

enum QuickAddParser {
    private static let dayWords: [String: Int] = [
        "today": 0, "tonight": 0, "tomorrow": 1, "tmrw": 1,
        "сегодня": 0, "завтра": 1, "послезавтра": 2,
    ]
    /// Weekday index Monday = 0.
    private static let weekdayWords: [String: Int] = [
        "mon": 0, "monday": 0, "tue": 1, "tues": 1, "tuesday": 1, "wed": 2, "wednesday": 2, "thu": 3, "thur": 3,
        "thurs": 3, "thursday": 3, "fri": 4, "friday": 4, "sat": 5, "saturday": 5, "sun": 6, "sunday": 6,
        "пн": 0, "понедельник": 0, "вт": 1, "вторник": 1, "ср": 2, "среда": 2, "среду": 2, "чт": 3, "четверг": 3,
        "пт": 4, "пятница": 4, "пятницу": 4, "сб": 5, "суббота": 5, "субботу": 5, "вс": 6, "воскресенье": 6,
    ]
    private static let timePrepositions: Set<String> = ["at", "@", "в", "во", "by"]
    private static let dayPrepositions: Set<String> = ["on", "в", "во", "this", "next"]
    private static let rangeFrom: Set<String> = ["from", "с", "со"]
    private static let rangeTo: Set<String> = ["to", "until", "till", "до", "по", "-", "–"]
    private static let durationWords: Set<String> = ["for", "на"]

    /// Hour and minute from "13", "13:30", "1pm", "1:30pm", "9.30", "noon".
    static func time(_ raw: String, next: String? = nil) -> (h: Int, m: Int, usedNext: Bool)? {
        var s = raw.lowercased()
        if s == "noon" || s == "полдень" { return (12, 0, false) }
        if s == "midnight" || s == "полночь" { return (0, 0, false) }
        var usedNext = false
        var suffix = ""
        for sfx in ["am", "pm", "a.m.", "p.m."] where s.hasSuffix(sfx) {
            suffix = String(sfx.prefix(1)); s = String(s.dropLast(sfx.count)); break
        }
        if suffix.isEmpty, let n = next?.lowercased(), ["am", "pm", "a.m.", "p.m."].contains(n) {
            suffix = String(n.prefix(1)); usedNext = true
        }
        let parts = s.split(whereSeparator: { $0 == ":" || $0 == "." }).map(String.init)
        guard (1...2).contains(parts.count), parts.allSatisfy({ !$0.isEmpty && $0.allSatisfy(\.isNumber) }),
              var h = Int(parts[0]), parts[0].count <= 2 else { return nil }
        let m = parts.count == 2 ? (Int(parts[1]) ?? 0) : 0
        guard parts.count == 1 || parts[1].count == 2 else { return nil }
        if suffix == "p" && h < 12 { h += 12 }
        if suffix == "a" && h == 12 { h = 0 }
        guard (0...23).contains(h), (0...59).contains(m) else { return nil }
        return (h, m, usedNext)
    }

    /// Minutes from "2 hours", "30 min", "1h", "90m", "2 часа", "30 минут".
    private static func duration(_ tokens: [String], at i: Int) -> (minutes: Int, used: Int)? {
        guard i < tokens.count else { return nil }
        let t = tokens[i]
        func unit(_ u: String) -> Int? {
            if u.hasPrefix("h") || u.hasPrefix("ч") { return 60 }
            if u.hasPrefix("m") || u.hasPrefix("мин") { return 1 }
            return nil
        }
        if let n = Double(t), i + 1 < tokens.count, let u = unit(tokens[i + 1]) { return (Int(n * Double(u)), 2) }
        let digits = t.prefix { $0.isNumber || $0 == "." }
        if !digits.isEmpty, let n = Double(digits), let u = unit(String(t.dropFirst(digits.count))) { return (Int(n * Double(u)), 1) }
        if (t == "an" || t == "a" || t == "час") , i + 1 < tokens.count, unit(tokens[i + 1]) == 60 { return (60, 2) }
        if t == "час" { return (60, 1) }
        return nil
    }

    static func parse(_ text: String, now: Date = Date(), calendar: Calendar = CalFmt.calendar) -> QuickAddResult? {
        let original = text.split(whereSeparator: \.isWhitespace).map(String.init)
        guard !original.isEmpty else { return nil }
        let tokens = original.map { $0.lowercased().trimmingCharacters(in: CharacterSet(charactersIn: ",;")) }
        var used = Array(repeating: false, count: tokens.count)
        var dayOffset: Int? = nil
        var startTime: (h: Int, m: Int)? = nil
        var endTime: (h: Int, m: Int)? = nil
        var minutes: Int? = nil
        let today = calendar.startOfDay(for: now)

        func markPreposition(before i: Int, in set: Set<String>) {
            if i > 0, !used[i - 1], set.contains(tokens[i - 1]) { used[i - 1] = true }
        }

        var i = 0
        while i < tokens.count {
            let t = tokens[i]
            // "day after tomorrow"
            if t == "day", i + 2 < tokens.count, tokens[i + 1] == "after", tokens[i + 2] == "tomorrow" {
                dayOffset = 2; used[i] = true; used[i + 1] = true; used[i + 2] = true; i += 3; continue
            }
            if let d = dayWords[t] { dayOffset = d; used[i] = true; markPreposition(before: i, in: dayPrepositions); i += 1; continue }
            if let wd = weekdayWords[t] {
                let currentWd = (calendar.component(.weekday, from: today) + 5) % 7
                var delta = (wd - currentWd + 7) % 7
                if i > 0, tokens[i - 1] == "next", delta == 0 { delta = 7 }
                dayOffset = delta; used[i] = true; markPreposition(before: i, in: dayPrepositions); i += 1; continue
            }
            // "13-15", "1pm-2:30pm", "13:00–14:30"
            if startTime == nil, let dash = t.firstIndex(where: { $0 == "-" || $0 == "–" }), dash != t.startIndex {
                let a = String(t[..<dash]), b = String(t[t.index(after: dash)...])
                if let tb = time(b), let ta = time(a + (b.hasSuffix("pm") && !a.hasSuffix("m") ? "pm" : "")) {
                    startTime = (ta.h, ta.m); endTime = (tb.h, tb.m); used[i] = true
                    markPreposition(before: i, in: timePrepositions.union(rangeFrom)); i += 1; continue
                }
            }
            // "from 13 to 15", "с 13 до 15"
            if rangeFrom.contains(t), i + 3 < tokens.count, rangeTo.contains(tokens[i + 2]),
               let ta = time(tokens[i + 1]), let tb = time(tokens[i + 3]) {
                startTime = (ta.h, ta.m); endTime = (tb.h, tb.m)
                for k in i...(i + 3) { used[k] = true }
                i += 4; continue
            }
            // "for 2 hours", "на 30 минут"
            if durationWords.contains(t), let d = duration(tokens, at: i + 1) {
                minutes = d.minutes
                for k in i...(i + d.used) { used[k] = true }
                i += 1 + d.used; continue
            }
            // "at 13", "в 13", or a self-evident time ("13:30", "1pm")
            let afterPreposition = i > 0 && timePrepositions.contains(tokens[i - 1]) && !used[i - 1]
            let selfEvident = t.contains(":") || t.hasSuffix("am") || t.hasSuffix("pm") || t == "noon" || t == "полдень"
                || (i + 1 < tokens.count && ["am", "pm"].contains(tokens[i + 1]))
            if startTime == nil, afterPreposition || selfEvident, let tm = time(t, next: i + 1 < tokens.count ? tokens[i + 1] : nil) {
                startTime = (tm.h, tm.m); used[i] = true
                if afterPreposition { used[i - 1] = true }
                if tm.usedNext { used[i + 1] = true; i += 1 }
                // "at 13 to 15"
                if i + 2 < tokens.count, rangeTo.contains(tokens[i + 1]), let tb = time(tokens[i + 2]) {
                    endTime = (tb.h, tb.m); used[i + 1] = true; used[i + 2] = true; i += 2
                }
                i += 1; continue
            }
            i += 1
        }

        let day = calendar.date(byAdding: .day, value: dayOffset ?? 0, to: today) ?? today
        let start: Date
        if let st = startTime {
            start = calendar.date(bySettingHour: st.h, minute: st.m, second: 0, of: day) ?? day
        } else if (dayOffset ?? 0) == 0 {
            // Today without a time: the next full hour.
            let next = calendar.date(byAdding: .hour, value: 1, to: now) ?? now
            start = calendar.date(bySetting: .minute, value: 0, of: next).map { calendar.date(bySetting: .second, value: 0, of: $0) ?? $0 } ?? next
        } else {
            start = calendar.date(bySettingHour: 9, minute: 0, second: 0, of: day) ?? day
        }
        var end = start.addingTimeInterval(Double(minutes ?? 60) * 60)
        if let et = endTime, let e = calendar.date(bySettingHour: et.h, minute: et.m, second: 0, of: day), e > start { end = e }

        // Title: the words that were not part of the date or time, without a dangling preposition.
        var words = zip(original, used).filter { !$0.1 }.map(\.0)
        while let last = words.last?.lowercased(), timePrepositions.union(dayPrepositions).union(durationWords).union(rangeFrom).contains(last) {
            words.removeLast()
        }
        var title = words.joined(separator: " ").trimmingCharacters(in: .whitespacesAndNewlines.union(CharacterSet(charactersIn: ",;")))
        if title.isEmpty { title = L("New event") }
        title = title.prefix(1).uppercased() + title.dropFirst()
        return QuickAddResult(title: title, start: start, end: end)
    }
}
