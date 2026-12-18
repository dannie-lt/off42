import AppKit
import Combine
import EventKit
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Model & RFC 5545 `.ics` Codec

enum CalRepeat: String, CaseIterable, Codable {
    case none = "Не повторять"
    case daily = "Каждый день"
    case weekly = "Каждую неделю"
    case monthly = "Каждый месяц"
}

enum CalReminder: String, CaseIterable, Codable {
    case none = "Без напоминания"
    case m5 = "За 5 минут"
    case m15 = "За 15 минут"
    case h1 = "За 1 час"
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
                cur = CalEvent(id: UUID().uuidString, title: "(Без названия)", startDate: Date(), endDate: Date().addingTimeInterval(3600), location: "", notes: "", callURL: "", calendarName: "Работа")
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

final class CalStore: ObservableObject {
    static let shared = CalStore()
    static let calendarCategories: [(name: String, color: Color)] = [
        ("Работа", Color(red: 0.88, green: 0.11, blue: 0.28)),
        ("Встречи", Color.indigo),
        ("Личное", Color.blue),
        ("Семья", Color.green),
    ]

    @Published var events: [CalEvent] = []
    @Published var enabledCalendars: Set<String> = ["Работа", "Встречи", "Личное", "Семья"]
    @Published var subscribedURLs: [String] = []
    @Published var syncStatus: String = ""
    private let ekStore = EKEventStore()

    private let url: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("CAL42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("calendar.json")
    }()

    private let subsURL: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("CAL42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("subscriptions.json")
    }()

    init() {
        load()
        if let sd = try? Data(contentsOf: subsURL),
           let urls = try? JSONDecoder().decode([String].self, from: sd) {
            subscribedURLs = urls
        }
        if events.isEmpty { seedWelcome() }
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
        syncStatus = "Подписка удалена"
    }
    func load() {
        guard let d = try? Data(contentsOf: url), let arr = try? JSONDecoder().decode([CalEvent].self, from: d) else { return }
        events = arr.sorted { $0.startDate < $1.startDate }
    }
    func save() {
        events.sort { $0.startDate < $1.startDate }
        if let d = try? JSONEncoder().encode(events) { try? d.write(to: url, options: .atomic) }
    }
    func upsert(_ ev: CalEvent) {
        if let i = events.firstIndex(where: { $0.id == ev.id }) { events[i] = ev } else { events.append(ev) }
        save()
    }
    func delete(_ id: String) { events.removeAll { $0.id == id }; save() }
    func importICS(_ u: URL) {
        guard let s = try? String(contentsOf: u, encoding: .utf8) else { return }
        for ev in ICSCodec.parse(s) where !events.contains(where: { $0.id == ev.id }) { events.append(ev) }
        save()
    }

    /// 1-click sync with all macOS EventKit calendars (Apple iCloud, Google, Outlook, Exchange, Yandex).
    func syncMacOSCalendars() {
        syncStatus = "Подключение к календарям macOS…"
        ekStore.requestFullAccessToEvents { [weak self] granted, err in
            DispatchQueue.main.async {
                guard let self else { return }
                guard granted else {
                    self.syncStatus = "Нет доступа к Календарям macOS"
                    return
                }
                let cal = Calendar.current
                let start = cal.date(byAdding: .day, value: -30, to: Date()) ?? Date()
                let end = cal.date(byAdding: .day, value: 90, to: Date()) ?? Date()
                let pred = self.ekStore.predicateForEvents(withStart: start, end: end, calendars: nil)
                let ekEvents = self.ekStore.events(matching: pred)
                var count = 0
                for ek in ekEvents {
                    let calTitle = ek.calendar?.title ?? "macOS"
                    self.enabledCalendars.insert(calTitle)
                    let id = "ek-\(ek.eventIdentifier ?? UUID().uuidString)"
                    let mapped = CalEvent(
                        id: id,
                        title: ek.title ?? "(Без названия)",
                        startDate: ek.startDate,
                        endDate: ek.endDate,
                        location: ek.location ?? "",
                        notes: ek.notes ?? "",
                        callURL: ek.url?.absoluteString ?? "",
                        calendarName: calTitle,
                        repeatRule: .none,
                        reminder: .m15,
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
                self.syncStatus = "Синхронизировано из macOS: \(count) событий"
            }
        }
    }

    /// Subscribe to a remote public/team `.ics` URL (Google/iCloud/Outlook/Holidays).
    func subscribeICSURL(_ rawURL: String, persist: Bool = true) {
        let normalized = rawURL.trimmingCharacters(in: .whitespacesAndNewlines)
            .replacingOccurrences(of: "webcal://", with: "https://")
        guard let url = URL(string: normalized) else { syncStatus = "Некорректный URL"; return }
        if persist && !subscribedURLs.contains(normalized) {
            subscribedURLs.append(normalized)
            saveSubscriptions()
        }
        syncStatus = "Загрузка .ics…"
        Task {
            do {
                let (data, _) = try await URLSession.shared.data(from: url)
                let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) ?? ""
                let parsed = ICSCodec.parse(text)
                await MainActor.run {
                    var added = 0
                    for var ev in parsed {
                        ev.externalSource = "ics-url"
                        if !self.events.contains(where: { $0.id == ev.id }) {
                            self.events.append(ev)
                            added += 1
                        }
                    }
                    self.save()
                    self.syncStatus = "Подписка .ics: +\(added) событий"
                }
            } catch {
                await MainActor.run { self.syncStatus = "Ошибка загрузки .ics" }
            }
        }
    }
    static func color(for name: String) -> Color {
        calendarCategories.first(where: { $0.name == name })?.color ?? Color(red: 0.88, green: 0.11, blue: 0.28)
    }

    func occurrences(on day: Date, query: String = "") -> [CalEvent] {
        let cal = Calendar.current
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return events.filter { ev in
            if !enabledCalendars.contains(ev.calendarName) && Self.calendarCategories.contains(where: { $0.name == ev.calendarName }) {
                return false
            }
            if !q.isEmpty && !ev.title.lowercased().contains(q) && !ev.notes.lowercased().contains(q) {
                return false
            }
            if cal.isDate(ev.startDate, inSameDayAs: day) { return true }
            guard day > ev.startDate else { return false }
            switch ev.repeatRule {
            case .none: return false
            case .daily: return true
            case .weekly: return cal.component(.weekday, from: ev.startDate) == cal.component(.weekday, from: day)
            case .monthly: return cal.component(.day, from: ev.startDate) == cal.component(.day, from: day)
            }
        }
    }

    private func seedWelcome() {
        let cal = Calendar.current
        let today11 = cal.date(bySettingHour: 11, minute: 0, second: 0, of: Date()) ?? Date()
        let today15 = cal.date(bySettingHour: 15, minute: 0, second: 0, of: Date()) ?? Date()
        let tomorrow10 = cal.date(byAdding: .day, value: 1, to: today11) ?? Date()
        events = [
            CalEvent(id: "cal-1", title: "OFF42 Team Standup", startDate: today11, endDate: today11.addingTimeInterval(3600),
                     location: "COM42", notes: "Ежедневная планерка команды.", callURL: "com42://join/daily-standup", calendarName: "Встречи", repeatRule: .daily, reminder: .m5),
            CalEvent(id: "cal-2", title: "Ревью релиза macOS", startDate: today15, endDate: today15.addingTimeInterval(5400),
                     location: "COM42", notes: "Проверка иконок, плеера и видеозвонков.", callURL: "com42://join/release-review", calendarName: "Работа", repeatRule: .none, reminder: .m15),
            CalEvent(id: "cal-3", title: "Спортзал", startDate: tomorrow10, endDate: tomorrow10.addingTimeInterval(3600),
                     location: "Клуб", notes: "", callURL: "", calendarName: "Личное", repeatRule: .weekly, reminder: .h1)
        ]
        save()
    }
}

// MARK: - SwiftUI Root View (Month + Week Timeline + Search + Calendars)

enum CalDisplayMode: String, CaseIterable {
    case week = "Неделя"
    case month = "Месяц"
}

struct CalRootView: View {
    @ObservedObject var store = CalStore.shared
    @State private var mode: CalDisplayMode = .week
    @State private var anchorDate = Date()
    @State private var selectedDay = Date()
    @State private var editingEvent: CalEvent? = nil
    @State private var searchText = ""
    @State private var showInspector = false
    @State private var showSubscribeSheet = false
    @State private var subscribeURLText = ""

    private let cal = Calendar.current
    private let accent = Color(red: 0.88, green: 0.11, blue: 0.28)
    private let weekdays = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]

    private var headerTitle: String {
        let f = DateFormatter(); f.locale = Locale(identifier: "ru_RU"); f.dateFormat = "LLLL yyyy"
        return f.string(from: anchorDate).capitalized
    }

    private var weekDays: [Date] {
        let weekday = (cal.component(.weekday, from: anchorDate) + 5) % 7
        guard let mon = cal.date(byAdding: .day, value: -weekday, to: cal.startOfDay(for: anchorDate)) else { return [] }
        return (0..<7).compactMap { cal.date(byAdding: .day, value: $0, to: mon) }
    }

    private var monthGridDays: [Date] {
        let comps = cal.dateComponents([.year, .month], from: anchorDate)
        guard let first = cal.date(from: comps) else { return [] }
        let weekday = (cal.component(.weekday, from: first) + 5) % 7
        guard let start = cal.date(byAdding: .day, value: -weekday, to: first) else { return [] }
        return (0..<42).compactMap { cal.date(byAdding: .day, value: $0, to: start) }
    }

    var body: some View {
        NavigationSplitView {
            List {
                Section("КАЛЕНДАРИ") {
                    ForEach(CalStore.calendarCategories, id: \.name) { cat in
                        Toggle(isOn: Binding(
                            get: { store.enabledCalendars.contains(cat.name) },
                            set: { on in if on { store.enabledCalendars.insert(cat.name) } else { store.enabledCalendars.remove(cat.name) } }
                        )) {
                            HStack(spacing: 8) {
                                Circle().fill(cat.color).frame(width: 9, height: 9)
                                Text(cat.name).font(.system(size: 13))
                            }
                        }
                        .toggleStyle(.checkbox)
                    }
                }
                Section("ИНТЕГРАЦИИ") {
                    Button {
                        store.syncMacOSCalendars()
                    } label: {
                        Label("Календари Mac (iCloud/Google)", systemImage: "arrow.triangle.2.circlepath.circle.fill")
                            .foregroundStyle(accent)
                    }
                    .buttonStyle(.plain)

                    Button {
                        showSubscribeSheet = true
                    } label: {
                        Label("Подписка по URL (.ics)…", systemImage: "link.circle")
                    }
                    .buttonStyle(.plain)

                    if !store.subscribedURLs.isEmpty {
                        ForEach(store.subscribedURLs, id: \.self) { subURL in
                            HStack(spacing: 6) {
                                Image(systemName: "calendar.badge.clock").font(.caption).foregroundStyle(.secondary)
                                Text(URL(string: subURL)?.host ?? subURL)
                                    .font(.caption)
                                    .lineLimit(1)
                                Spacer()
                                Button {
                                    store.removeSubscription(subURL)
                                } label: {
                                    Image(systemName: "xmark").font(.system(size: 10)).foregroundStyle(.secondary)
                                }
                                .buttonStyle(.plain)
                                .help("Удалить подписку")
                            }
                        }
                    }

                    if !store.syncStatus.isEmpty {
                        Text(store.syncStatus).font(.caption2).foregroundStyle(.secondary)
                    }
                }
                Section("БЛИЖАЙШИЕ") {
                    ForEach(store.events) { ev in
                        VStack(alignment: .leading, spacing: 3) {
                            HStack(spacing: 6) {
                                Circle().fill(CalStore.color(for: ev.calendarName)).frame(width: 7, height: 7)
                                Text(ev.title).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                                Spacer()
                                if !ev.callURL.isEmpty { Image(systemName: "video.fill").font(.caption2).foregroundStyle(.indigo) }
                            }
                            Text(Self.ruDateTime(ev.startDate))
                                .font(.caption).foregroundStyle(.secondary)
                        }
                        .padding(.vertical, 2)
                        .contentShape(Rectangle())
                        .onTapGesture {
                            selectedDay = ev.startDate; anchorDate = ev.startDate; editingEvent = ev
                        }
                    }
                }
            }
            .listStyle(.sidebar)
            .searchable(text: $searchText, placement: .sidebar, prompt: "Поиск событий")
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 0) {
                    Divider()
                    OFF42AccountSidebarFooter()
                }
                .background(.ultraThinMaterial)
            }
            .navigationSplitViewColumnWidth(min: 215, ideal: 245, max: 290)
        } detail: {
            HSplitView {
                VStack(spacing: 0) {
                    // Navigation Header — click the month title directly to toggle Week ↔ Month!
                    HStack(spacing: 10) {
                        Button {
                            withAnimation(.easeInOut(duration: 0.16)) {
                                mode = (mode == .week) ? .month : .week
                            }
                        } label: {
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Text(headerTitle)
                                    .font(.system(size: 22, weight: .bold))
                                    .foregroundStyle(.primary)
                                Text(mode == .week ? "Неделя" : "Месяц")
                                    .font(.system(size: 12, weight: .medium))
                                    .foregroundStyle(.secondary)
                                    .padding(.horizontal, 7)
                                    .padding(.vertical, 3)
                                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: 5, style: .continuous))
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .help(mode == .week ? "Нажмите, чтобы переключить на Месяц" : "Нажмите, чтобы переключить на Неделю")

                        Spacer()
                        HStack(spacing: 6) {
                            Button { shiftAnchor(-1) } label: { Image(systemName: "chevron.left") }
                            Button("Сегодня") { anchorDate = Date(); selectedDay = Date() }
                            Button { shiftAnchor(1) } label: { Image(systemName: "chevron.right") }
                        }
                        .buttonStyle(.bordered)
                    }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)

                    Divider()

                    if mode == .week {
                        weekTimelineView
                    } else {
                        monthGridView
                    }
                }
                .frame(minWidth: 560)

                if showInspector {
                    inspectorPane
                        .frame(minWidth: 272, idealWidth: 272, maxWidth: 320)
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                OFF42ToolbarIconButton(glyph: .plus, helpText: "Новое событие (⌘N)") {
                    createNewEvent(on: selectedDay, hour: 10)
                }
                .keyboardShortcut("n", modifiers: .command)
                OFF42ToolbarIconButton(glyph: .globe, helpText: "Подписаться на внешний календарь (.ics / webcal)") {
                    showSubscribeSheet = true
                }
                OFF42ToolbarIconButton(glyph: .refresh, helpText: "Синхронизировать внешние календари") {
                    store.refreshSubscriptions()
                    store.syncMacOSCalendars()
                }
                OFF42ToolbarIconButton(glyph: .importDoc, helpText: "Импорт .ics") { importICS() }
                OFF42ToolbarIconButton(glyph: .exportDoc, helpText: "Экспорт .ics") { exportICS() }
                OFF42ToolbarIconButton(glyph: .sidebarRight, helpText: "Инспектор") { showInspector.toggle() }
            }
        }
        .sheet(isPresented: $showSubscribeSheet) {
            VStack(alignment: .leading, spacing: 14) {
                Text("Подписка на внешний календарь (.ics)").font(.title3.bold())
                Text("Вставьте ссылку .ics / webcal:// из Google Calendar, iCloud, Outlook или Яндекс.").font(.caption).foregroundStyle(.secondary)
                TextField("https://…/basic.ics", text: $subscribeURLText).textFieldStyle(.roundedBorder)
                HStack {
                    Spacer()
                    Button("Отмена") { showSubscribeSheet = false }
                    Button("Подписаться") {
                        store.subscribeICSURL(subscribeURLText)
                        subscribeURLText = ""
                        showSubscribeSheet = false
                    }
                    .buttonStyle(.borderedProminent).tint(accent)
                }
            }
            .padding(22).frame(width: 420)
        }
    }

    // MARK: - Week Hourly Timeline (Full 24h: 00:00 – 24:00, auto-scrolled to 08:00)

    private var weekTimelineView: some View {
        let hourHeight: CGFloat = 54
        let startHour = 0
        let endHour = 24
        let nowHour = CGFloat(cal.component(.hour, from: Date())) + CGFloat(cal.component(.minute, from: Date())) / 60.0

        return VStack(spacing: 0) {
            // Day columns header
            HStack(spacing: 0) {
                Color.clear.frame(width: 54, height: 48)
                ForEach(weekDays, id: \.self) { day in
                    let isToday = cal.isDateInToday(day)
                    VStack(spacing: 3) {
                        Text(weekdays[(cal.component(.weekday, from: day) + 5) % 7])
                            .font(.caption.bold())
                            .foregroundStyle(isToday ? accent : .secondary)
                        Text("\(cal.component(.day, from: day))")
                            .font(.system(size: 14, weight: isToday ? .bold : .medium))
                            .foregroundStyle(isToday ? .white : .primary)
                            .frame(width: 26, height: 26)
                            .background(isToday ? accent : Color.clear, in: Circle())
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 6)
                }
            }
            .frame(height: 54)
            Divider()

            ScrollViewReader { proxy in
            ScrollView {
                ZStack(alignment: .topLeading) {
                    // Hour horizontal grid lines
                    VStack(spacing: 0) {
                        ForEach(startHour..<endHour, id: \.self) { hr in
                            HStack(alignment: .top, spacing: 0) {
                                Text(String(format: "%02d:00", hr))
                                    .font(.system(size: 10.5, design: .monospaced))
                                    .foregroundStyle(.secondary)
                                    .frame(width: 54, alignment: .trailing)
                                    .padding(.trailing, 8)
                                    .offset(y: -6)
                                VStack(spacing: 0) {
                                    Divider()
                                    Spacer()
                                }
                            }
                            .frame(height: hourHeight)
                            .id("hour-\(hr)")
                        }
                    }

            // 7 Day Columns with positioned event blocks
            let days = weekDays
            HStack(spacing: 1) {
                Color.clear.frame(width: 54)
                ForEach(Array(days.enumerated()), id: \.offset) { _, day in
                            let dayEvents = store.occurrences(on: day, query: searchText)
                            ZStack(alignment: .topLeading) {
                                // Clickable hour slots
                                VStack(spacing: 0) {
                                    ForEach(startHour..<endHour, id: \.self) { hr in
                                        Color.clear
                                            .frame(height: hourHeight)
                                            .contentShape(Rectangle())
                                            .onTapGesture(count: 2) { createNewEvent(on: day, hour: hr) }
                                    }
                                }
                                // Positioned events
                                ForEach(dayEvents) { ev in
                                    let sH = CGFloat(cal.component(.hour, from: ev.startDate)) + CGFloat(cal.component(.minute, from: ev.startDate)) / 60.0
                                    let durH = max(0.5, CGFloat(ev.endDate.timeIntervalSince(ev.startDate) / 3600.0))
                                    let yOff = max(0, (sH - CGFloat(startHour)) * hourHeight)
                                    let col = CalStore.color(for: ev.calendarName)
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(ev.title).font(.system(size: 11.5, weight: .bold)).lineLimit(1)
                                        Text(Self.ruTime(ev.startDate))
                                            .font(.system(size: 10)).opacity(0.85)
                                    }
                                    .foregroundStyle(.white)
                                    .padding(.horizontal, 6)
                                    .padding(.vertical, 4)
                                    .frame(maxWidth: .infinity, minHeight: max(26, durH * hourHeight - 3), alignment: .topLeading)
                                    .background(col.opacity(0.88), in: RoundedRectangle(cornerRadius: 6, style: .continuous))
                                    .padding(.horizontal, 2)
                                    .offset(y: yOff)
                                    .onTapGesture { selectedDay = day; editingEvent = ev; showInspector = true }
                                }
                            }
                            .frame(maxWidth: .infinity)
                            .overlay(Rectangle().fill(Color.primary.opacity(0.05)).frame(width: 1), alignment: .leading)
                        }
                    }

                    // Live Current-Time Crimson Line
                    if nowHour >= CGFloat(startHour) && nowHour <= CGFloat(endHour) {
                        HStack(spacing: 0) {
                            Color.clear.frame(width: 48)
                            Circle().fill(accent).frame(width: 8, height: 8)
                            Rectangle().fill(accent).frame(height: 1.5)
                        }
                        .offset(y: (nowHour - CGFloat(startHour)) * hourHeight - 4)
                    }
                }
                .padding(.vertical, 8)
            }
            .onAppear { proxy.scrollTo("hour-8", anchor: .top) }
            }
        }
    }

    // MARK: - Month Grid View

    private var monthGridView: some View {
        VStack(spacing: 0) {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 1), count: 7), spacing: 1) {
                ForEach(weekdays, id: \.self) { w in
                    Text(w).font(.system(size: 11.5, weight: .semibold)).foregroundStyle(.secondary).padding(.vertical, 6)
                }
            }
            Divider()
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 1), count: 7), spacing: 1) {
                ForEach(monthGridDays, id: \.self) { day in
                    let isToday = cal.isDateInToday(day)
                    let isSelected = cal.isDate(day, inSameDayAs: selectedDay)
                    let isSameMonth = cal.isDate(day, equalTo: anchorDate, toGranularity: .month)
                    let evs = store.occurrences(on: day, query: searchText)
                    VStack(alignment: .leading, spacing: 3) {
                        Text("\(cal.component(.day, from: day))")
                            .font(.system(size: 12.5, weight: isToday ? .bold : .medium))
                            .foregroundStyle(isToday ? Color.white : (isSameMonth ? Color.primary : Color.secondary.opacity(0.45)))
                            .frame(width: 24, height: 24)
                            .background(isToday ? accent : (isSelected ? accent.opacity(0.18) : Color.clear), in: Circle())
                        ForEach(evs.prefix(3)) { ev in
                            Text(ev.title)
                                .font(.system(size: 10.5, weight: .medium))
                                .lineLimit(1)
                                .padding(.horizontal, 5)
                                .padding(.vertical, 2)
                                .frame(maxWidth: .infinity, alignment: .leading)
                                .background(CalStore.color(for: ev.calendarName).opacity(0.16), in: RoundedRectangle(cornerRadius: 4))
                                .onTapGesture { selectedDay = day; editingEvent = ev; showInspector = true }
                        }
                        Spacer(minLength: 0)
                    }
                    .padding(6)
                    .frame(minHeight: 86, alignment: .topLeading)
                    .background(isSelected ? accent.opacity(0.05) : Color(NSColor.windowBackgroundColor))
                    .contentShape(Rectangle())
                    .onTapGesture { selectedDay = day; editingEvent = evs.first }
                    .onTapGesture(count: 2) { createNewEvent(on: day, hour: 10) }
                }
            }
            .background(Color.primary.opacity(0.06))
        }
    }

    private var inspectorPane: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                HStack {
                    Text(selectedDay.formatted(date: .abbreviated, time: .omitted)).font(.headline)
                    Spacer()
                    Button { showInspector = false } label: {
                        Image(systemName: "xmark")
                            .font(.system(size: 11, weight: .semibold))
                            .foregroundStyle(.secondary)
                    }
                    .buttonStyle(.borderless)
                    .help("Скрыть инспектор")
                }
                if let ev = editingEvent {
                    EventEditorCard(event: ev, accent: accent, onSave: { u in store.upsert(u); editingEvent = u }, onDelete: { store.delete(ev.id); editingEvent = nil })
                        .id(ev.id)
                } else {
                    VStack(spacing: 12) {
                        Image(systemName: "calendar.badge.plus").font(.system(size: 32)).foregroundStyle(.secondary)
                        Text("Двойной клик по часу или дню создаст событие").font(.caption).foregroundStyle(.secondary).multilineTextAlignment(.center)
                        Button("Новое событие") { createNewEvent(on: selectedDay, hour: 10) }
                            .buttonStyle(.borderedProminent).tint(accent)
                    }
                    .frame(maxWidth: .infinity).padding(.vertical, 40)
                }
            }
            .padding(18)
        }
        .background(Color(NSColor.controlBackgroundColor))
    }

    private static func ruTime(_ d: Date) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "ru_RU"); f.dateFormat = "HH:mm"; return f.string(from: d)
    }

    private static func ruDateTime(_ d: Date) -> String {
        let f = DateFormatter(); f.locale = Locale(identifier: "ru_RU"); f.dateFormat = "d MMM, HH:mm"; return f.string(from: d)
    }

    private func shiftAnchor(_ delta: Int) {
        let comp: Calendar.Component = mode == .week ? .weekOfYear : .month
        if let d = cal.date(byAdding: comp, value: delta, to: anchorDate) { anchorDate = d }
    }

    private func createNewEvent(on day: Date, hour: Int) {
        let start = cal.date(bySettingHour: hour, minute: 0, second: 0, of: day) ?? day
        let ev = CalEvent(id: UUID().uuidString, title: "Новая встреча", startDate: start, endDate: start.addingTimeInterval(3600),
                          location: "", notes: "", callURL: "", calendarName: "Работа")
        store.upsert(ev); selectedDay = start; editingEvent = ev; showInspector = true
    }

    private func importICS() {
        let p = NSOpenPanel(); p.allowedContentTypes = [UTType(filenameExtension: "ics") ?? .data]
        if p.runModal() == .OK, let u = p.url { store.importICS(u) }
    }

    private func exportICS() {
        let p = NSSavePanel(); p.nameFieldStringValue = "CAL42.ics"
        if p.runModal() == .OK, let u = p.url { try? ICSCodec.export(store.events).write(to: u, atomically: true, encoding: .utf8) }
    }
}

private struct EventEditorCard: View {
    @State var event: CalEvent
    @ObservedObject private var contactStore = OFF42ContactStore.shared
    let accent: Color
    let onSave: (CalEvent) -> Void
    let onDelete: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 10) {
            TextField("Название", text: $event.title).font(.system(size: 16, weight: .bold)).textFieldStyle(.roundedBorder)
            Picker("Календарь", selection: $event.calendarName) {
                ForEach(CalStore.calendarCategories, id: \.name) { Text($0.name).tag($0.name) }
            }
            DatePicker("Начало", selection: $event.startDate)
                .onChange(of: event.startDate) { _, newStart in
                    if event.endDate <= newStart {
                        event.endDate = newStart.addingTimeInterval(3600)
                    }
                }
            DatePicker("Конец", selection: $event.endDate)
                .onChange(of: event.endDate) { _, newEnd in
                    if newEnd <= event.startDate {
                        event.endDate = event.startDate.addingTimeInterval(900)
                    }
                }
            Picker("Повтор", selection: $event.repeatRule) {
                ForEach(CalRepeat.allCases, id: \.self) { Text($0.rawValue).tag($0) }
            }
            Picker("Напоминание", selection: $event.reminder) {
                ForEach(CalReminder.allCases, id: \.self) { Text($0.rawValue).tag($0) }
            }
            TextField("Место", text: $event.location).textFieldStyle(.roundedBorder)
            TextField("Ссылка COM42", text: $event.callURL).textFieldStyle(.roundedBorder)

            // Unified OFF42 Contacts Attendees Picker
            VStack(alignment: .leading, spacing: 6) {
                HStack {
                    Text("Участники (Контакты OFF42)").font(.caption.bold()).foregroundStyle(.secondary)
                    Spacer()
                    Menu("+ Добавить") {
                        ForEach(contactStore.contacts) { c in
                            Button("\(c.name) (\(c.email))") {
                                let label = c.email.isEmpty ? c.name : "\(c.name) <\(c.email)>"
                                if !event.attendees.contains(label) { event.attendees.append(label); onSave(event) }
                            }
                        }
                        Divider()
                        Button("Импорт из Контактов macOS…") { contactStore.importFromMacOSContacts() }
                    }
                    .menuStyle(.borderlessButton)
                }
                if !event.attendees.isEmpty {
                    ForEach(event.attendees, id: \.self) { att in
                        HStack {
                            Image(systemName: "person.circle.fill").foregroundStyle(.secondary)
                            Text(att).font(.caption).lineLimit(1)
                            Spacer()
                            Button { event.attendees.removeAll { $0 == att }; onSave(event) } label: {
                                Image(systemName: "xmark.circle").font(.caption)
                            }.buttonStyle(.plain)
                        }
                    }
                }
            }

            HStack(spacing: 8) {
                if !event.callURL.trimmingCharacters(in: .whitespaces).isEmpty {
                    Button { if let u = URL(string: event.callURL.trimmingCharacters(in: .whitespaces)) { NSWorkspace.shared.open(u) } } label: {
                        Label("Войти в COM42", systemImage: "video.fill")
                    }.buttonStyle(.borderedProminent).tint(.indigo)
                }
                Button("Ссылка COM42") {
                    let slug = event.title.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
                    let code = slug.isEmpty ? "meet-\(Int.random(in: 1000...9999))" : String(slug.prefix(24))
                    event.callURL = "https://com.off42.cc/join/\(code)"
                    onSave(event)
                }.buttonStyle(.bordered)
            }

            TextEditor(text: $event.notes).font(.system(size: 13)).frame(height: 84)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.12), lineWidth: 1))

            HStack {
                Button("Сохранить") { onSave(event) }.buttonStyle(.borderedProminent).tint(accent)
                Spacer()
                Button("Удалить", role: .destructive) { onDelete() }.buttonStyle(.bordered)
            }
        }
    }
}

// MARK: - Self-Test & Entry

enum CalSelfTest {
    static func run() -> Int32 {
        let ev = CalEvent(id: "t1", title: "Встреча 42", startDate: Date(timeIntervalSince1970: 1797600000), endDate: Date(timeIntervalSince1970: 1797603600), location: "COM42", notes: "План", callURL: "com42://join/plan42", calendarName: "Работа")
        let back = ICSCodec.parse(ICSCodec.export([ev]))
        let ok = back.count == 1 && back[0].title == "Встреча 42" && back[0].callURL == "com42://join/plan42"
        print(ok ? "PASS CAL42: ICS export/import roundtrip" : "FAIL CAL42: ICS roundtrip")
        print("CAL42 self-test: \(ok ? 1 : 0)/1 passed")
        return ok ? 0 : 1
    }
}

final class CalAppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?

    func applicationWillFinishLaunching(_ notification: Notification) {
        let main = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "CAL42")
        appMenu.addItem(withTitle: "О программе CAL42", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Завершить CAL42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)

        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "Файл")
        fileMenu.addItem(withTitle: "Закрыть окно", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)

        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: "Правка")
        editMenu.addItem(withTitle: "Отменить", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Повторить", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "Вырезать", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Копировать", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Вставить", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Выделить всё", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = editMenu
        main.addItem(editItem)

        let winItem = NSMenuItem()
        let winMenu = NSMenu(title: "Окно")
        winMenu.addItem(withTitle: "Свернуть", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winItem.submenu = winMenu
        main.addItem(winItem)

        NSApp.mainMenu = main
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1240, height: 780),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "CAL42"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 900, height: 580)
        win.contentViewController = NSHostingController(rootView: CalRootView())
        win.center()
        win.makeKeyAndOrderFront(nil)
        self.window = win
    }
    func application(_ application: NSApplication, open urls: [URL]) {
        urls.filter { $0.pathExtension.lowercased() == "ics" }.forEach { CalStore.shared.importICS($0) }
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main
enum Cal42Entry {
    static func main() {
        if CommandLine.arguments.contains("--selftest") { exit(CalSelfTest.run()) }
        let app = NSApplication.shared
        let delegate = CalAppDelegate()
        app.delegate = delegate
        app.setActivationPolicy(.regular)
        app.run()
    }
}
