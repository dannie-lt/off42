import AppKit
import Combine
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Model & RFC 5545 `.ics` Codec

struct CalEvent: Identifiable, Codable, Equatable {
    var id: String
    var title: String
    var startDate: Date
    var endDate: Date
    var location: String
    var notes: String
    var callURL: String
    var calendarName: String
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
                cur = CalEvent(id: UUID().uuidString, title: "(Untitled)", startDate: Date(), endDate: Date().addingTimeInterval(3600), location: "", notes: "", callURL: "", calendarName: "Imported")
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
    @Published var events: [CalEvent] = []
    private let url: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("CAL42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("calendar.json")
    }()

    init() { load(); if events.isEmpty { seedWelcome() } }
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
    func delete(_ id: String) {
        events.removeAll { $0.id == id }; save()
    }
    func importICS(_ u: URL) {
        guard let s = try? String(contentsOf: u, encoding: .utf8) else { return }
        for ev in ICSCodec.parse(s) where !events.contains(where: { $0.id == ev.id }) { events.append(ev) }
        save()
    }
    private func seedWelcome() {
        let now = Date()
        events = [
            CalEvent(id: "cal-welcome-1", title: "OFF42 Team Standup", startDate: now.addingTimeInterval(1800), endDate: now.addingTimeInterval(5400),
                     location: "COM42 Video Call", notes: "Ежедневная синхронизация по продуктам OFF42.", callURL: "com42://join/daily-standup", calendarName: "Work"),
            CalEvent(id: "cal-welcome-2", title: "Дизайн-ревью UI", startDate: now.addingTimeInterval(86400 + 3600), endDate: now.addingTimeInterval(86400 + 7200),
                     location: "COM42", notes: "Проверка новых макетов.", callURL: "com42://join/design-review", calendarName: "Work")
        ]
        save()
    }
}

// MARK: - SwiftUI Root View (Fantastical / Notion Calendar Quality)

struct CalRootView: View {
    @ObservedObject var store = CalStore.shared
    @State private var displayedMonth = Date()
    @State private var selectedDay = Date()
    @State private var editingEvent: CalEvent? = nil
    @State private var showInspector = true

    private let cal = Calendar.current
    private let accent = Color(red: 0.88, green: 0.11, blue: 0.28)
    private let weekdays = ["Пн", "Вт", "Ср", "Чт", "Пт", "Сб", "Вс"]

    private var monthTitle: String {
        let f = DateFormatter(); f.locale = Locale(identifier: "ru_RU"); f.dateFormat = "LLLL yyyy"
        return f.string(from: displayedMonth).capitalized
    }

    private var monthGridDays: [Date] {
        let comps = cal.dateComponents([.year, .month], from: displayedMonth)
        guard let firstOfMonth = cal.date(from: comps) else { return [] }
        let weekday = (cal.component(.weekday, from: firstOfMonth) + 5) % 7 // Mon = 0
        guard let start = cal.date(byAdding: .day, value: -weekday, to: firstOfMonth) else { return [] }
        return (0..<42).compactMap { cal.date(byAdding: .day, value: $0, to: start) }
    }

    private func eventsOn(_ day: Date) -> [CalEvent] {
        store.events.filter { cal.isDate($0.startDate, inSameDayAs: day) }
    }

    var body: some View {
        NavigationSplitView {
            VStack(alignment: .leading, spacing: 14) {
                Text("Ближайшие события")
                    .font(.caption.bold())
                    .foregroundStyle(.secondary)
                    .padding(.horizontal, 14)
                    .padding(.top, 10)

                List(store.events) { ev in
                    VStack(alignment: .leading, spacing: 4) {
                        HStack(spacing: 6) {
                            RoundedRectangle(cornerRadius: 2).fill(ev.calendarName == "Work" ? accent : Color.blue).frame(width: 4, height: 16)
                            Text(ev.title).font(.system(size: 13, weight: .semibold)).lineLimit(1)
                            Spacer()
                            if !ev.callURL.isEmpty {
                                Image(systemName: "video.fill").font(.caption).foregroundStyle(Color.indigo)
                            }
                        }
                        Text(ev.startDate.formatted(date: .abbreviated, time: .shortened))
                            .font(.caption).foregroundStyle(.secondary)
                    }
                    .padding(.vertical, 3)
                    .contentShape(Rectangle())
                    .onTapGesture {
                        selectedDay = ev.startDate
                        displayedMonth = ev.startDate
                        editingEvent = ev
                    }
                }
                .listStyle(.sidebar)
            }
            .navigationSplitViewColumnWidth(min: 220, ideal: 250, max: 300)
        } detail: {
            HSplitView {
                // Visual Month Grid (Fantastical / Apple Calendar style)
                VStack(spacing: 0) {
                    HStack {
                        Text(monthTitle).font(.system(size: 22, weight: .bold))
                        Spacer()
                        HStack(spacing: 6) {
                            Button { shiftMonth(-1) } label: { Image(systemName: "chevron.left") }
                            Button("Сегодня") { displayedMonth = Date(); selectedDay = Date() }
                            Button { shiftMonth(1) } label: { Image(systemName: "chevron.right") }
                        }
                        .buttonStyle(.bordered)
                    }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 14)

                    // Weekday header
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 1), count: 7), spacing: 1) {
                        ForEach(weekdays, id: \.self) { w in
                            Text(w)
                                .font(.system(size: 11.5, weight: .semibold))
                                .foregroundStyle(.secondary)
                                .frame(maxWidth: .infinity)
                                .padding(.bottom, 6)
                        }
                    }
                    .padding(.horizontal, 12)

                    Divider()

                    // 6x7 Month Cells
                    LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 1), count: 7), spacing: 1) {
                        ForEach(monthGridDays, id: \.self) { day in
                            dayCell(day)
                        }
                    }
                    .background(Color.primary.opacity(0.06))
                }
                .frame(minWidth: 520)

                // Right Day / Event Inspector
                if showInspector {
                    eventInspectorPane
                        .frame(minWidth: 280, idealWidth: 320, maxWidth: 380)
                }
            }
        }
        .toolbar {
            ToolbarItemGroup(placement: .primaryAction) {
                Button { createNewEvent(on: selectedDay) } label: {
                    Label("Новое событие", systemImage: "plus")
                }
                .keyboardShortcut("n", modifiers: .command)
                Button { importICS() } label: { Label("Импорт .ics", systemImage: "square.and.arrow.down") }
                Button { exportICS() } label: { Label("Экспорт .ics", systemImage: "square.and.arrow.up") }
                Button { showInspector.toggle() } label: { Label("Инспектор", systemImage: "sidebar.right") }
            }
        }
    }

    @ViewBuilder
    private func dayCell(_ day: Date) -> some View {
        let isToday = cal.isDateInToday(day)
        let isSelected = cal.isDate(day, inSameDayAs: selectedDay)
        let isSameMonth = cal.isDate(day, equalTo: displayedMonth, toGranularity: .month)
        let dayEvents = eventsOn(day)

        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text("\(cal.component(.day, from: day))")
                    .font(.system(size: 12.5, weight: isToday ? .bold : .medium))
                    .foregroundStyle(isToday ? Color.white : (isSameMonth ? Color.primary : Color.secondary.opacity(0.45)))
                    .frame(width: 24, height: 24)
                    .background(isToday ? accent : (isSelected ? accent.opacity(0.18) : Color.clear), in: Circle())
                Spacer()
            }
            ForEach(dayEvents.prefix(3)) { ev in
                HStack(spacing: 4) {
                    Circle().fill(ev.calendarName == "Work" ? accent : Color.blue).frame(width: 5, height: 5)
                    Text(ev.title).font(.system(size: 11, weight: .medium)).lineLimit(1)
                }
                .padding(.horizontal, 5)
                .padding(.vertical, 2)
                .frame(maxWidth: .infinity, alignment: .leading)
                .background((ev.calendarName == "Work" ? accent : Color.blue).opacity(0.14), in: RoundedRectangle(cornerRadius: 5))
                .onTapGesture {
                    selectedDay = day
                    editingEvent = ev
                }
            }
            Spacer(minLength: 0)
        }
        .padding(6)
        .frame(minHeight: 88, alignment: .topLeading)
        .background(isSelected ? accent.opacity(0.05) : Color(NSColor.windowBackgroundColor))
        .contentShape(Rectangle())
        .onTapGesture {
            selectedDay = day
            editingEvent = dayEvents.first
        }
        .onTapGesture(count: 2) {
            createNewEvent(on: day)
        }
    }

    private var eventInspectorPane: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 14) {
                Text(selectedDay.formatted(date: .complete, time: .omitted))
                    .font(.headline)

                if let ev = editingEvent {
                    EventEditorCard(event: ev, accent: accent, onSave: { updated in
                        store.upsert(updated); editingEvent = updated
                    }, onDelete: {
                        store.delete(ev.id); editingEvent = nil
                    })
                } else {
                    VStack(spacing: 12) {
                        Image(systemName: "calendar.badge.plus").font(.system(size: 32)).foregroundStyle(.secondary)
                        Text("Нет выбранного события").font(.subheadline).foregroundStyle(.secondary)
                        Button("Создать событие на этот день") { createNewEvent(on: selectedDay) }
                            .buttonStyle(.borderedProminent).tint(accent)
                    }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 40)
                }
            }
            .padding(18)
        }
        .background(Color(NSColor.controlBackgroundColor))
    }

    private func shiftMonth(_ delta: Int) {
        if let d = cal.date(byAdding: .month, value: delta, to: displayedMonth) { displayedMonth = d }
    }

    private func createNewEvent(on day: Date) {
        let ev = CalEvent(id: UUID().uuidString, title: "Новая встреча", startDate: day, endDate: day.addingTimeInterval(3600),
                          location: "", notes: "", callURL: "", calendarName: "Work")
        store.upsert(ev)
        selectedDay = day
        editingEvent = ev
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
    let accent: Color
    let onSave: (CalEvent) -> Void
    let onDelete: () -> Void

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            TextField("Название", text: $event.title)
                .font(.system(size: 16, weight: .bold))
                .textFieldStyle(.roundedBorder)

            DatePicker("Начало", selection: $event.startDate)
            DatePicker("Конец", selection: $event.endDate)

            TextField("Место", text: $event.location).textFieldStyle(.roundedBorder)
            TextField("Ссылка COM42 / видеозвонок", text: $event.callURL).textFieldStyle(.roundedBorder)

            HStack(spacing: 8) {
                if !event.callURL.trimmingCharacters(in: .whitespaces).isEmpty {
                    Button {
                        if let u = URL(string: event.callURL.trimmingCharacters(in: .whitespaces)) { NSWorkspace.shared.open(u) }
                    } label: {
                        Label("Войти в COM42", systemImage: "video.fill")
                    }
                    .buttonStyle(.borderedProminent).tint(.indigo)
                }
                Button("Создать ссылку COM42") {
                    let slug = event.title.lowercased().filter { $0.isLetter || $0.isNumber }
                    event.callURL = "com42://join/\(slug.isEmpty ? "meet-\(Int.random(in: 100...999))" : slug)"
                    onSave(event)
                }
                .buttonStyle(.bordered)
            }

            Text("Заметки").font(.caption).foregroundStyle(.secondary)
            TextEditor(text: $event.notes)
                .font(.system(size: 13))
                .frame(height: 110)
                .overlay(RoundedRectangle(cornerRadius: 8).stroke(Color.primary.opacity(0.12), lineWidth: 1))

            HStack {
                Button("Сохранить") { onSave(event) }
                    .buttonStyle(.borderedProminent).tint(accent)
                Spacer()
                Button("Удалить", role: .destructive) { onDelete() }
                    .buttonStyle(.bordered)
            }
        }
        .onChange(of: event.id) { _, _ in }
    }
}

// MARK: - Self-Test & Entry

enum CalSelfTest {
    static func run() -> Int32 {
        let ev = CalEvent(id: "t1", title: "Встреча 42", startDate: Date(timeIntervalSince1970: 1797600000), endDate: Date(timeIntervalSince1970: 1797603600), location: "COM42", notes: "План", callURL: "com42://join/plan42", calendarName: "Work")
        let back = ICSCodec.parse(ICSCodec.export([ev]))
        let ok = back.count == 1 && back[0].title == "Встреча 42" && back[0].callURL == "com42://join/plan42"
        print(ok ? "PASS CAL42: ICS export/import roundtrip" : "FAIL CAL42: ICS roundtrip")
        print("CAL42 self-test: \(ok ? 1 : 0)/1 passed")
        return ok ? 0 : 1
    }
}

final class CalAppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1220, height: 760),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "CAL42"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 860, height: 560)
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

if CommandLine.arguments.contains("--selftest") { exit(CalSelfTest.run()) }
let app = NSApplication.shared; let delegate = CalAppDelegate(); app.delegate = delegate; app.setActivationPolicy(.regular); app.run()
