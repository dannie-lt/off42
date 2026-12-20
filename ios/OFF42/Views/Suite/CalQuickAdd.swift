import Foundation

// The Mac's natural-language quick add (Sources/CAL42/CalModel.swift), unchanged apart from names and strings.

// MARK: - Quick add: a phrase becomes an event ("Lunch with Ira tomorrow at 1pm")

struct CalQuickAddResult: Equatable {
    var title: String
    var start: Date
    var end: Date
}

enum CalQuickAddParser {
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

    static func parse(_ text: String, now: Date = Date(), calendar: Calendar = CalFmt.calendar) -> CalQuickAddResult? {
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
        if title.isEmpty { title = tr("cal_new_event") }
        title = title.prefix(1).uppercased() + title.dropFirst()
        return CalQuickAddResult(title: title, start: start, end: end)
    }
}
