import Foundation
import Shared

// MARK: - RFC 5545 `.ics` codec

/// Writes and reads iCalendar files that Apple Calendar, Google Calendar and Outlook exchange: time zones (TZID with
/// a VTIMEZONE, UTC or floating), all-day dates, RRULE/EXDATE repeats, VALARM alerts, attendees, folded lines and
/// escaped text. COM42 call links are kept in URL (and found in DESCRIPTION when another app put them there).
enum ICSCodec {
    // MARK: Export

    static func export(_ events: [CalEvent], calendarName: String? = nil, now: Date = Date()) -> String {
        var lines = ["BEGIN:VCALENDAR", "VERSION:2.0", "PRODID:-//OFF42//CAL42 1.0//EN", "CALSCALE:GREGORIAN"]
        if let calendarName { lines.append("X-WR-CALNAME:\(escape(calendarName))") }
        var zones: [String: Date] = [:]
        for ev in events where !ev.allDay {
            if let tz = zone(ev.timeZone), tz.identifier != "UTC", ev.timeZone != "UTC" {
                zones[tz.identifier] = min(zones[tz.identifier] ?? ev.startDate, ev.startDate)
            }
        }
        for (id, first) in zones.sorted(by: { $0.key < $1.key }) {
            if let tz = TimeZone(identifier: id) { lines += vtimezone(tz, from: first) }
        }
        let stamp = utc(now)
        for ev in events {
            lines.append("BEGIN:VEVENT")
            lines.append("UID:\(escape(ev.id))")
            lines.append("DTSTAMP:\(stamp)")
            lines.append(dateLine("DTSTART", ev.startDate, ev))
            lines.append(dateLine("DTEND", ev.endDate, ev))
            lines.append("SUMMARY:\(escape(ev.title))")
            if !ev.location.isEmpty { lines.append("LOCATION:\(escape(ev.location))") }
            if !ev.notes.isEmpty { lines.append("DESCRIPTION:\(escape(ev.notes))") }
            if !ev.callURL.isEmpty { lines.append("URL:\(ev.callURL)") }
            lines.append("X-OFF42-CALENDAR:\(escape(ev.calendarName))")
            if !ev.effectiveRRule.isEmpty { lines.append("RRULE:\(ev.effectiveRRule)") }
            for d in ev.exceptionDates { lines.append(dateLine("EXDATE", d, ev)) }
            for a in ev.attendees {
                let (name, email) = splitAttendee(a)
                if email.isEmpty {
                    lines.append("X-OFF42-ATTENDEE:\(escape(a))")
                } else {
                    let cn = name.isEmpty ? "" : ";CN=\"\(name.replacingOccurrences(of: "\"", with: "'"))\""
                    lines.append("ATTENDEE\(cn):mailto:\(email)")
                }
            }
            for m in ev.alarmMinutes {
                lines += ["BEGIN:VALARM", "ACTION:DISPLAY", "DESCRIPTION:\(escape(ev.title))",
                          "TRIGGER:\(duration(minutes: -m))", "END:VALARM"]
            }
            lines.append("END:VEVENT")
        }
        lines.append("END:VCALENDAR")
        return lines.map(fold).joined(separator: "\r\n") + "\r\n"
    }

    private static func dateLine(_ name: String, _ d: Date, _ ev: CalEvent) -> String {
        if ev.allDay { return "\(name);VALUE=DATE:\(format(d, "yyyyMMdd", zone(ev.timeZone) ?? .current))" }
        if ev.timeZone == "UTC" { return "\(name):\(utc(d))" }
        if let tz = zone(ev.timeZone) { return "\(name);TZID=\(tz.identifier):\(format(d, "yyyyMMdd'T'HHmmss", tz))" }
        return "\(name):\(format(d, "yyyyMMdd'T'HHmmss", .current))" // floating: the same wall-clock time everywhere
    }

    /// STANDARD/DAYLIGHT rules for the year of the first event, from the system time zone database.
    static func vtimezone(_ tz: TimeZone, from first: Date) -> [String] {
        var lines = ["BEGIN:VTIMEZONE", "TZID:\(tz.identifier)"]
        var gmt = Calendar(identifier: .gregorian)
        gmt.timeZone = TimeZone(identifier: "UTC")!
        let year = gmt.component(.year, from: first)
        let jan1 = gmt.date(from: DateComponents(year: year, month: 1, day: 1))!
        let codes = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]
        guard let t1 = tz.nextDaylightSavingTimeTransition(after: jan1),
              let t2 = tz.nextDaylightSavingTimeTransition(after: t1), gmt.component(.year, from: t2) == year else {
            let off = offset(tz.secondsFromGMT(for: first))
            return lines + ["BEGIN:STANDARD", "DTSTART:19700101T000000", "TZOFFSETFROM:\(off)", "TZOFFSETTO:\(off)",
                            "END:STANDARD", "END:VTIMEZONE"]
        }
        for t in [t1, t2].sorted() {
            let before = tz.secondsFromGMT(for: t.addingTimeInterval(-1)), after = tz.secondsFromGMT(for: t)
            let local = t.addingTimeInterval(Double(before))
            let c = gmt.dateComponents([.year, .month, .day, .weekday], from: local)
            let days = gmt.range(of: .day, in: .month, for: local)?.count ?? 31
            let ordinal = (c.day ?? 1) + 7 > days ? -1 : ((c.day ?? 1) - 1) / 7 + 1
            let kind = tz.isDaylightSavingTime(for: t) ? "DAYLIGHT" : "STANDARD"
            lines += ["BEGIN:\(kind)", "DTSTART:\(format(local, "yyyyMMdd'T'HHmmss", gmt.timeZone))",
                      "TZOFFSETFROM:\(offset(before))", "TZOFFSETTO:\(offset(after))",
                      "RRULE:FREQ=YEARLY;BYMONTH=\(c.month ?? 1);BYDAY=\(ordinal)\(codes[(c.weekday ?? 1) - 1])",
                      "END:\(kind)"]
        }
        return lines + ["END:VTIMEZONE"]
    }

    // MARK: Import

    static func parse(_ input: String) -> [CalEvent] {
        let lines = unfold(input)
        // Time zones defined in the file but unknown to the system (custom TZIDs): use their standard offset.
        var fileZones: [String: TimeZone] = [:]
        var tzid = "", inStandard = false
        for l in lines {
            guard let p = ICSLine(l) else { continue }
            switch (p.name, p.value.uppercased()) {
            case ("BEGIN", "VTIMEZONE"): tzid = ""
            case ("TZID", _): tzid = p.value
            case ("BEGIN", "STANDARD"): inStandard = true
            case ("END", "STANDARD"): inStandard = false
            case ("TZOFFSETTO", _) where inStandard && !tzid.isEmpty:
                if let secs = parseOffset(p.value), fileZones[tzid] == nil { fileZones[tzid] = TimeZone(secondsFromGMT: secs) }
            default: break
            }
        }
        func resolve(_ id: String?) -> TimeZone? {
            guard let id, !id.isEmpty else { return nil }
            return zone(id) ?? windowsZones[id].flatMap(TimeZone.init(identifier:)) ?? fileZones[id]
        }

        var out: [CalEvent] = []
        var cur: CalEvent?
        var depth: [String] = []
        var endSet = false, durationSecs: Double?
        var alarms: [Int] = []
        for l in lines {
            guard let p = ICSLine(l) else { continue }
            if p.name == "BEGIN" {
                let what = p.value.uppercased()
                depth.append(what)
                if what == "VEVENT" {
                    cur = CalEvent(id: UUID().uuidString, title: L("(No title)"), startDate: Date(), endDate: Date().addingTimeInterval(3600),
                                   location: "", notes: "", callURL: "", calendarName: "Work", repeatRule: .none, reminder: .none)
                    endSet = false; durationSecs = nil; alarms = []
                }
                continue
            }
            if p.name == "END" {
                let what = p.value.uppercased()
                if what == "VEVENT", var ev = cur {
                    if !endSet {
                        if let d = durationSecs { ev.endDate = ev.startDate.addingTimeInterval(d) }
                        else if ev.allDay { ev.endDate = Calendar.current.date(byAdding: .day, value: 1, to: ev.startDate) ?? ev.startDate }
                        else { ev.endDate = ev.startDate }
                    }
                    ev.alarmMinutes = alarms
                    if ev.callURL.isEmpty { ev.callURL = callLink(in: ev.notes) ?? "" }
                    simplifyRepeat(&ev)
                    out.append(ev)
                    cur = nil
                }
                if !depth.isEmpty { depth.removeLast() }
                continue
            }
            guard var ev = cur else { continue }
            if depth.last == "VALARM" {
                if p.name == "TRIGGER", (p.params["VALUE"] ?? "").uppercased() != "DATE-TIME", let secs = parseDuration(p.value) {
                    alarms.append(Int((-secs / 60).rounded()))
                }
                continue
            }
            guard depth.last == "VEVENT" else { continue }
            switch p.name {
            case "UID": ev.id = unescape(p.value)
            case "SUMMARY": ev.title = unescape(p.value)
            case "DESCRIPTION": ev.notes = unescape(p.value)
            case "LOCATION": ev.location = unescape(p.value)
            case "URL": ev.callURL = p.value
            case "X-OFF42-CALENDAR": ev.calendarName = unescape(p.value)
            case "CATEGORIES" where ev.calendarName == "Work":
                if let first = splitList(p.value).first, !first.isEmpty { ev.calendarName = first }
            case "DTSTART", "DTEND":
                guard let (d, allDay, tz) = parseDate(p, resolve) else { break }
                if p.name == "DTSTART" {
                    ev.startDate = d; ev.allDay = allDay
                    ev.timeZone = tz
                } else { ev.endDate = d; endSet = true }
            case "DURATION": durationSecs = parseDuration(p.value)
            case "RRULE": ev.rrule = p.value
            case "EXDATE":
                for v in p.value.split(separator: ",") {
                    var one = p; one.value = String(v)
                    if let (d, _, _) = parseDate(one, resolve) { ev.exceptionDates.append(d) }
                }
            case "ATTENDEE":
                let email = p.value.replacingOccurrences(of: "mailto:", with: "", options: [.caseInsensitive, .anchored])
                let cn = p.params["CN"] ?? ""
                ev.attendees.append(cn.isEmpty || cn == email ? email : "\(cn) <\(email)>")
            case "X-OFF42-ATTENDEE": ev.attendees.append(unescape(p.value))
            default: break
            }
            cur = ev
        }
        return out
    }

    /// RRULEs the card's Repeat menu can show become that choice; anything else is kept as written.
    private static func simplifyRepeat(_ ev: inout CalEvent) {
        guard !ev.rrule.isEmpty else { return }
        let parts = ev.rrule.uppercased().split(separator: ";").map(String.init)
            .filter { $0 != "INTERVAL=1" && !$0.hasPrefix("WKST=") }
        guard parts.count == 1 else { return }
        switch parts[0] {
        case "FREQ=DAILY": ev.repeatRule = .daily
        case "FREQ=WEEKLY": ev.repeatRule = .weekly
        case "FREQ=MONTHLY": ev.repeatRule = .monthly
        default: return
        }
        ev.rrule = ""
    }

    static func callLink(in text: String) -> String? {
        let pattern = #"(com42://\S+|https?://\S*(?:com42|off42)\S*/join/\S+)"#
        guard let r = text.range(of: pattern, options: .regularExpression) else { return nil }
        return String(text[r]).trimmingCharacters(in: CharacterSet(charactersIn: ".,;)>\"'"))
    }

    private static func parseDate(_ p: ICSLine, _ resolve: (String?) -> TimeZone?) -> (Date, Bool, String)? {
        let v = p.value.trimmingCharacters(in: .whitespaces)
        let digits = v.filter(\.isNumber)
        let tz = resolve(p.params["TZID"])
        if (p.params["VALUE"] ?? "").uppercased() == "DATE" || (digits.count == 8 && !v.contains("T")) {
            guard let d = date(String(digits.prefix(8)), "yyyyMMdd", tz ?? .current) else { return nil }
            return (d, true, tz?.identifier ?? "")
        }
        guard digits.count >= 14 else { return nil }
        let stamp = String(digits.prefix(8)) + "T" + String(digits.dropFirst(8).prefix(6))
        if v.hasSuffix("Z") {
            return date(stamp, "yyyyMMdd'T'HHmmss", TimeZone(identifier: "UTC")!).map { ($0, false, "UTC") }
        }
        if let tz { return date(stamp, "yyyyMMdd'T'HHmmss", tz).map { ($0, false, tz.identifier) } }
        return date(stamp, "yyyyMMdd'T'HHmmss", .current).map { ($0, false, "") }
    }

    /// "-PT15M", "P1D", "-P1DT2H", "PT1H30M", "P2W" → seconds.
    static func parseDuration(_ s: String) -> Double? {
        let t = s.uppercased().trimmingCharacters(in: .whitespaces)
        guard t.contains("P") else { return nil }
        let sign: Double = t.hasPrefix("-") ? -1 : 1
        var total = 0.0, num = "", inTime = false
        for ch in t {
            if ch.isNumber { num.append(ch); continue }
            let n = Double(num) ?? 0
            switch ch {
            case "T": inTime = true
            case "W": total += n * 604_800
            case "D": total += n * 86_400
            case "H": total += n * 3600
            case "M" where inTime: total += n * 60
            case "S": total += n
            default: break
            }
            num = ""
        }
        return sign * total
    }

    static func duration(minutes: Int) -> String {
        let m = abs(minutes)
        let sign = minutes < 0 ? "-" : ""
        if m == 0 { return "PT0M" }
        if m % 1440 == 0 { return "\(sign)P\(m / 1440)D" }
        if m % 60 == 0 { return "\(sign)PT\(m / 60)H" }
        return "\(sign)PT\(m)M"
    }

    // MARK: Lines and values

    static func unfold(_ input: String) -> [String] {
        let text = input.hasPrefix("\u{FEFF}") ? String(input.dropFirst()) : input
        var out: [String] = []
        for l in text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n").components(separatedBy: "\n") {
            if let f = l.first, f == " " || f == "\t", !out.isEmpty { out[out.count - 1] += l.dropFirst() }
            else if !l.isEmpty { out.append(l) }
        }
        return out
    }

    static func fold(_ line: String) -> String {
        guard line.utf8.count > 75 else { return line }
        var out = "", count = 0, limit = 75
        for scalar in line.unicodeScalars {
            let n = String(scalar).utf8.count
            if count + n > limit { out += "\r\n "; count = 0; limit = 74 }
            out.unicodeScalars.append(scalar)
            count += n
        }
        return out
    }

    static func escape(_ s: String) -> String {
        s.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\r\n", with: "\n")
            .replacingOccurrences(of: "\n", with: "\\n").replacingOccurrences(of: ";", with: "\\;")
            .replacingOccurrences(of: ",", with: "\\,")
    }

    static func unescape(_ s: String) -> String {
        var out = "", esc = false
        for ch in s {
            if esc {
                out.append(ch == "n" || ch == "N" ? "\n" : ch)
                esc = false
            } else if ch == "\\" { esc = true } else { out.append(ch) }
        }
        return out
    }

    private static func splitList(_ s: String) -> [String] {
        var parts: [String] = [], cur = "", esc = false
        for ch in s {
            if esc { cur.append(ch); esc = false } else if ch == "\\" { esc = true }
            else if ch == "," { parts.append(cur); cur = "" } else { cur.append(ch) }
        }
        return parts + [cur]
    }

    /// "Irina Sokolova <irina@example.com>" → ("Irina Sokolova", "irina@example.com"); "a@b.c" → ("", "a@b.c").
    static func splitAttendee(_ a: String) -> (String, String) {
        if let lt = a.firstIndex(of: "<"), let gt = a.lastIndex(of: ">"), lt < gt {
            return (a[..<lt].trimmingCharacters(in: CharacterSet(charactersIn: " \"")),
                    String(a[a.index(after: lt)..<gt]).trimmingCharacters(in: .whitespaces))
        }
        return a.contains("@") && !a.contains(" ") ? ("", a) : (a, "")
    }

    static func zone(_ id: String) -> TimeZone? { id.isEmpty ? nil : TimeZone(identifier: id) }

    static func format(_ d: Date, _ fmt: String, _ tz: TimeZone) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.timeZone = tz
        f.dateFormat = fmt
        return f.string(from: d)
    }

    static func date(_ s: String, _ fmt: String, _ tz: TimeZone) -> Date? {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.calendar = Calendar(identifier: .gregorian)
        f.timeZone = tz
        f.dateFormat = fmt
        return f.date(from: s)
    }

    static func utc(_ d: Date) -> String { format(d, "yyyyMMdd'T'HHmmss'Z'", TimeZone(identifier: "UTC")!) }

    private static func offset(_ secs: Int) -> String {
        let a = abs(secs)
        return String(format: "%@%02d%02d", secs < 0 ? "-" : "+", a / 3600, (a % 3600) / 60)
    }

    private static func parseOffset(_ s: String) -> Int? {
        let t = s.trimmingCharacters(in: .whitespaces)
        guard t.count >= 5, let sign = t.first, sign == "+" || sign == "-",
              let h = Int(t.dropFirst().prefix(2)), let m = Int(t.dropFirst(3).prefix(2)) else { return nil }
        return (sign == "-" ? -1 : 1) * (h * 3600 + m * 60)
    }

    /// Outlook and Exchange write Windows zone names.
    static let windowsZones: [String: String] = [
        "UTC": "UTC", "GMT Standard Time": "Europe/London", "W. Europe Standard Time": "Europe/Berlin",
        "Central Europe Standard Time": "Europe/Budapest", "Romance Standard Time": "Europe/Paris",
        "Central European Standard Time": "Europe/Warsaw", "FLE Standard Time": "Europe/Kiev",
        "GTB Standard Time": "Europe/Bucharest", "E. Europe Standard Time": "Europe/Chisinau",
        "Russian Standard Time": "Europe/Moscow", "Turkey Standard Time": "Europe/Istanbul",
        "Israel Standard Time": "Asia/Jerusalem", "Arabian Standard Time": "Asia/Dubai",
        "India Standard Time": "Asia/Kolkata", "China Standard Time": "Asia/Shanghai",
        "Tokyo Standard Time": "Asia/Tokyo", "Korea Standard Time": "Asia/Seoul",
        "SE Asia Standard Time": "Asia/Bangkok", "Singapore Standard Time": "Asia/Singapore",
        "AUS Eastern Standard Time": "Australia/Sydney", "Eastern Standard Time": "America/New_York",
        "Central Standard Time": "America/Chicago", "Mountain Standard Time": "America/Denver",
        "Pacific Standard Time": "America/Los_Angeles", "E. South America Standard Time": "America/Sao_Paulo",
    ]
}

/// One content line: NAME;PARAM=value;PARAM="quoted:value":VALUE
struct ICSLine {
    var name: String
    var params: [String: String] = [:]
    var value: String

    init?(_ line: String) {
        var inQuotes = false
        var colon: String.Index?
        for i in line.indices {
            if line[i] == "\"" { inQuotes.toggle() }
            if line[i] == ":" && !inQuotes { colon = i; break }
        }
        guard let colon else { return nil }
        value = String(line[line.index(after: colon)...])
        var parts: [String] = [], cur = ""
        inQuotes = false
        for ch in line[..<colon] {
            if ch == "\"" { inQuotes.toggle(); continue }
            if ch == ";" && !inQuotes { parts.append(cur); cur = ""; continue }
            cur.append(ch)
        }
        parts.append(cur)
        guard let n = parts.first, !n.isEmpty else { return nil }
        name = n.uppercased()
        for p in parts.dropFirst() {
            if let eq = p.firstIndex(of: "=") { params[p[..<eq].uppercased()] = String(p[p.index(after: eq)...]) }
        }
    }
}

// MARK: - Repeats (RRULE subset: FREQ, INTERVAL, COUNT, UNTIL, BYDAY, BYMONTHDAY, BYMONTH)

struct CalRRule: Equatable {
    var freq = "DAILY"
    var interval = 1
    var count: Int?
    var until: Date?
    /// (ordinal, weekday 1 = Sunday … 7 = Saturday); ordinal 0 means every such weekday.
    var byDay: [CalByDay] = []
    var byMonthDay: [Int] = []
    var byMonth: [Int] = []

    static let codes = ["SU", "MO", "TU", "WE", "TH", "FR", "SA"]

    init?(_ s: String) {
        guard !s.isEmpty else { return nil }
        for part in s.uppercased().split(separator: ";") {
            let kv = part.split(separator: "=", maxSplits: 1).map(String.init)
            guard kv.count == 2 else { continue }
            let v = kv[1]
            switch kv[0] {
            case "FREQ": freq = v
            case "INTERVAL": interval = max(1, Int(v) ?? 1)
            case "COUNT": count = Int(v)
            case "UNTIL":
                let digits = v.filter(\.isNumber)
                if digits.count >= 14 {
                    let stamp = String(digits.prefix(8)) + "T" + String(digits.dropFirst(8).prefix(6))
                    until = ICSCodec.date(stamp, "yyyyMMdd'T'HHmmss", v.hasSuffix("Z") ? TimeZone(identifier: "UTC")! : .current)
                } else if digits.count == 8 {
                    // A date: the whole last day counts.
                    until = ICSCodec.date(digits, "yyyyMMdd", .current)?.addingTimeInterval(86_399)
                }
            case "BYDAY":
                byDay = v.split(separator: ",").compactMap { tok in
                    let t = String(tok)
                    guard t.count >= 2, let wd = Self.codes.firstIndex(of: String(t.suffix(2))) else { return nil }
                    return CalByDay(ordinal: Int(t.dropLast(2)) ?? 0, weekday: wd + 1)
                }
            case "BYMONTHDAY": byMonthDay = v.split(separator: ",").compactMap { Int($0) }
            case "BYMONTH": byMonth = v.split(separator: ",").compactMap { Int($0) }
            default: break
            }
        }
        guard ["DAILY", "WEEKLY", "MONTHLY", "YEARLY"].contains(freq) else { return nil }
    }

    init(freq: String, interval: Int = 1, count: Int? = nil, until: Date? = nil, byDay: [CalByDay] = [],
         byMonthDay: [Int] = [], byMonth: [Int] = []) {
        self.freq = freq; self.interval = interval; self.count = count; self.until = until
        self.byDay = byDay; self.byMonthDay = byMonthDay; self.byMonth = byMonth
    }

    var string: String {
        var parts = ["FREQ=\(freq)"]
        if interval > 1 { parts.append("INTERVAL=\(interval)") }
        if let count { parts.append("COUNT=\(count)") }
        if let until { parts.append("UNTIL=\(ICSCodec.utc(until))") }
        if !byDay.isEmpty {
            parts.append("BYDAY=" + byDay.map { ($0.ordinal == 0 ? "" : "\($0.ordinal)") + Self.codes[$0.weekday - 1] }.joined(separator: ","))
        }
        if !byMonthDay.isEmpty { parts.append("BYMONTHDAY=" + byMonthDay.map(String.init).joined(separator: ",")) }
        if !byMonth.isEmpty { parts.append("BYMONTH=" + byMonth.map(String.init).joined(separator: ",")) }
        return parts.joined(separator: ";")
    }
}

struct CalByDay: Equatable {
    var ordinal: Int
    var weekday: Int
}

enum CalRecurrence {
    /// The calendar the event repeats in: its own time zone, Monday weeks (RFC 5545 default WKST=MO).
    static func calendar(for ev: CalEvent) -> Calendar {
        var c = Calendar(identifier: .gregorian)
        c.timeZone = ICSCodec.zone(ev.timeZone) ?? .current
        c.firstWeekday = 2
        return c
    }

    static func isException(_ ev: CalEvent, day: Date, calendar: Calendar) -> Bool {
        ev.exceptionDates.contains { calendar.isDate($0, inSameDayAs: day) }
    }

    /// The start of the occurrence on `day` (a day of the Mac's calendar), or nil if the event doesn't repeat then.
    static func occurrence(of ev: CalEvent, on day: Date) -> Date? {
        guard let rule = CalRRule(ev.effectiveRRule) else { return nil }
        let local = Calendar.current
        let cal = calendar(for: ev)
        let ymd = local.dateComponents([.year, .month, .day], from: day)
        let t = cal.dateComponents([.hour, .minute, .second], from: ev.startDate)
        guard let start = cal.date(from: DateComponents(year: ymd.year, month: ymd.month, day: ymd.day,
                                                         hour: ev.allDay ? 0 : t.hour, minute: ev.allDay ? 0 : t.minute,
                                                         second: ev.allDay ? 0 : t.second)),
              start > ev.startDate else { return nil }
        guard matches(rule, start: ev.startDate, candidate: start, calendar: cal) else { return nil }
        if let until = rule.until, start > until { return nil }
        if isException(ev, day: day, calendar: local) { return nil }
        if let count = rule.count, let last = lastOccurrence(rule, count: count, start: ev.startDate, calendar: cal), start > last {
            return nil
        }
        return start
    }

    static func matches(_ r: CalRRule, start: Date, candidate: Date, calendar cal: Calendar) -> Bool {
        let s = cal.dateComponents([.year, .month, .day, .weekday], from: start)
        let c = cal.dateComponents([.year, .month, .day, .weekday], from: candidate)
        let sDay = cal.startOfDay(for: start), cDay = cal.startOfDay(for: candidate)
        guard cDay >= sDay, let sy = s.year, let sm = s.month, let cy = c.year, let cm = c.month, let cd = c.day,
              let cw = c.weekday else { return false }
        if !r.byMonth.isEmpty && !r.byMonth.contains(cm) { return false }
        let daysInMonth = cal.range(of: .day, in: .month, for: candidate)?.count ?? 31
        func dayOfMonthMatches() -> Bool {
            if !r.byMonthDay.isEmpty { return r.byMonthDay.contains { $0 > 0 ? $0 == cd : daysInMonth + $0 + 1 == cd } }
            if !r.byDay.isEmpty {
                return r.byDay.contains { bd in
                    guard bd.weekday == cw else { return false }
                    if bd.ordinal == 0 { return true }
                    return bd.ordinal > 0 ? (cd - 1) / 7 + 1 == bd.ordinal : (daysInMonth - cd) / 7 + 1 == -bd.ordinal
                }
            }
            return cd == s.day
        }
        switch r.freq {
        case "DAILY":
            let days = cal.dateComponents([.day], from: sDay, to: cDay).day ?? 0
            if days % r.interval != 0 { return false }
            if !r.byDay.isEmpty && !r.byDay.contains(where: { $0.weekday == cw }) { return false }
            return r.byMonthDay.isEmpty || r.byMonthDay.contains(cd)
        case "WEEKLY":
            let weekdays = r.byDay.isEmpty ? [s.weekday ?? 0] : r.byDay.map(\.weekday)
            guard weekdays.contains(cw) else { return false }
            func monday(_ d: Date) -> Date {
                let wd = (cal.component(.weekday, from: d) + 5) % 7
                return cal.date(byAdding: .day, value: -wd, to: d) ?? d
            }
            let weeks = (cal.dateComponents([.day], from: monday(sDay), to: monday(cDay)).day ?? 0) / 7
            return weeks % r.interval == 0
        case "MONTHLY":
            let months = (cy - sy) * 12 + (cm - sm)
            return months % r.interval == 0 && dayOfMonthMatches()
        case "YEARLY":
            guard (cy - sy) % r.interval == 0 else { return false }
            if r.byMonth.isEmpty && cm != sm { return false }
            return dayOfMonthMatches()
        default:
            return false
        }
    }

    private static var countCache: [String: Date] = [:]

    /// The start of occurrence number `count` (COUNT rules), found by walking the days once and cached.
    static func lastOccurrence(_ r: CalRRule, count: Int, start: Date, calendar cal: Calendar) -> Date? {
        let key = "\(r.string)|\(start.timeIntervalSince1970)|\(cal.timeZone.identifier)"
        if let hit = countCache[key] { return hit }
        var n = 1, day = start, last = start
        var steps = 0
        while n < count && steps < 366 * 50 {
            guard let next = cal.date(byAdding: .day, value: 1, to: day) else { break }
            day = next
            steps += 1
            if matches(r, start: start, candidate: day, calendar: cal) { n += 1; last = day }
        }
        countCache[key] = last
        return last
    }
}
