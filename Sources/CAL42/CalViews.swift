import AppKit
import Combine
import Shared
import SharedContacts
import SwiftUI

// MARK: - UI state (shared with the menu bar)

enum CalDisplayMode: Int, CaseIterable {
    case day = 1, week, month, year

    var title: String {
        switch self {
        case .day: return L("Day")
        case .week: return L("Week")
        case .month: return L("Month")
        case .year: return L("Year")
        }
    }
}

final class CalUI: ObservableObject {
    static let shared = CalUI()
    @Published var mode: CalDisplayMode = .week
    @Published var anchorDate = Date()
    @Published var selectedDay = Date()
    @Published var searchText = ""
    @Published var quickText = ""
    /// The event card that is open: "<event id>@<occurrence start>".
    @Published var popoverKey: String? = nil
    @Published var popoverEditing = false
    @Published var focusSearch = false
    @Published var focusQuickAdd = false

    private var cal: Calendar { CalFmt.calendar }

    func goToday() { anchorDate = Date(); selectedDay = Date() }

    /// The days on screen: [start, end).
    var visibleRange: (start: Date, end: Date) {
        let comp: Calendar.Component
        switch mode {
        case .day: comp = .day
        case .week: comp = .weekOfYear
        case .month: comp = .month
        case .year: comp = .year
        }
        let i = cal.dateInterval(of: comp, for: anchorDate) ?? DateInterval(start: cal.startOfDay(for: anchorDate), duration: 86_400)
        return (i.start, i.end)
    }

    func shift(_ delta: Int) {
        let comp: Calendar.Component
        switch mode {
        case .day: comp = .day
        case .week: comp = .weekOfYear
        case .month: comp = .month
        case .year: comp = .year
        }
        if let d = cal.date(byAdding: comp, value: delta, to: anchorDate) { anchorDate = d; selectedDay = d }
    }

    /// Opens the card of an occurrence; the grid scrolls to its week/day if needed.
    func open(_ inst: CalInstance, editing: Bool = false) {
        if mode == .year { mode = .week }
        anchorDate = inst.start
        selectedDay = inst.start
        popoverEditing = editing
        DispatchQueue.main.async { self.popoverKey = inst.id }
    }

    /// ⌘N: an hour-long event on the selected day, opened for editing.
    func newEvent(on day: Date? = nil, hour: Int? = nil) {
        let base = day ?? selectedDay
        let h = hour ?? (cal.isDateInToday(base) ? min(22, cal.component(.hour, from: Date()) + 1) : 10)
        let start = cal.date(bySettingHour: h, minute: 0, second: 0, of: base) ?? base
        let ev = CalEvent(id: UUID().uuidString, title: L("New event"), startDate: start, endDate: start.addingTimeInterval(3600),
                          location: "", notes: "", callURL: "", calendarName: CalStore.shared.defaultCalendarName)
        CalStore.shared.upsert(ev, actionName: L("New Event"))
        if mode == .year { mode = .week }
        open(CalInstance(event: ev, start: start, end: ev.endDate), editing: true)
    }

    /// Return in the quick-add field.
    func commitQuickAdd() {
        guard let r = QuickAddParser.parse(quickText) else { return }
        let ev = CalEvent(id: UUID().uuidString, title: r.title, startDate: r.start, endDate: r.end, location: "", notes: "",
                          callURL: "", calendarName: CalStore.shared.defaultCalendarName)
        CalStore.shared.upsert(ev, actionName: L("New Event"))
        quickText = ""
        if mode == .year || mode == .month { mode = .week }
        open(CalInstance(event: ev, start: r.start, end: r.end))
    }

    /// K42_CAL_POPOVER=1: opens the card of the first event of the visible week (snapshots).
    func openFirstEventForSnapshot() {
        let cal = self.cal
        let weekday = (cal.component(.weekday, from: anchorDate) + 5) % 7
        let monday = cal.date(byAdding: .day, value: -weekday, to: cal.startOfDay(for: anchorDate)) ?? anchorDate
        for offset in 0..<7 {
            let d = cal.date(byAdding: .day, value: offset, to: monday) ?? monday
            if let inst = CalStore.shared.instances(on: d).first(where: { !$0.event.callURL.isEmpty }) {
                popoverKey = inst.id
                return
            }
        }
    }
}

// MARK: - Small shared pieces

/// An icon from OFF42's Apple set when it has one, otherwise the SF Symbol.
struct CalIcon: View {
    let name: String
    var side: CGFloat = 16
    var solid = false

    var body: some View {
        let mapped = SuiteIcon.name(forSymbol: name) ?? name
        if AppleIcon.has(mapped) {
            AppleIconView(mapped, side: side, solid: solid)
        } else {
            Image(systemName: name).font(.system(size: side * 0.78))
        }
    }
}

func calInitials(_ raw: String) -> String {
    let name = raw.split(separator: "<").first.map { $0.trimmingCharacters(in: .whitespaces) } ?? raw
    let parts = name.split(whereSeparator: { $0.isWhitespace || $0 == "@" || $0 == "." })
    if parts.count >= 2, let a = parts[0].first, let b = parts[1].first { return "\(a)\(b)".uppercased() }
    return String(name.prefix(2)).uppercased()
}

func calAvatarColor(_ s: String) -> Color {
    let palette: [Color] = [Color(red: 0.055, green: 0.486, blue: 0.525), Color(red: 0.745, green: 0.094, blue: 0.365),
                            Color(red: 0.278, green: 0.333, blue: 0.412), Color(red: 0.427, green: 0.247, blue: 0.839),
                            Color(red: 0.07, green: 0.478, blue: 0.243)]
    var h = 5381
    for b in s.lowercased().utf8 { h = ((h << 5) &+ h) &+ Int(b) }
    return palette[abs(h) % palette.count]
}

// MARK: - Root

struct CalRootView: View {
    @ObservedObject var store = CalStore.shared
    @ObservedObject var ui = CalUI.shared

    private var accent: Color { CalStore.accent }

    private var headerTitle: String {
        switch ui.mode {
        case .day: return CalFmt.capitalizedFirst(CalFmt.string(ui.anchorDate, "EEEEdMMMMyyyy", bareYear: true))
        case .week, .month: return CalFmt.monthTitle(ui.anchorDate)
        case .year: return CalFmt.string(ui.anchorDate, "yyyy")
        }
    }

    var body: some View {
        NavigationSplitView {
            CalSidebar()
                .navigationSplitViewColumnWidth(min: 200, ideal: 220, max: 280)
        } detail: {
            ZStack(alignment: .bottom) {
                Group {
                    switch ui.mode {
                    case .day: CalTimeline(days: [CalFmt.calendar.startOfDay(for: ui.anchorDate)])
                    case .week: CalTimeline(days: weekDays)
                    case .month: CalMonthGrid()
                    case .year: CalYearGrid()
                    }
                }
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                if ui.mode != .year {
                    QuickAddBar()
                        .padding(.bottom, 18)
                }
            }
            .frame(minWidth: 620)
            .background(Color(NSColor.textBackgroundColor))
        }
        .toolbar {
            ToolbarItem(placement: .navigation) {
                HStack(spacing: 8) {
                    Text(headerTitle)
                        .font(.system(size: 17, weight: .bold))
                        .lineLimit(1)
                        .fixedSize()
                        .accessibilityAddTraits(.isHeader)
                    Button { ui.shift(-1) } label: { CalIcon(name: "chevron.left", side: 14) }
                        .buttonStyle(.borderless)
                        .help(L("Previous"))
                        .accessibilityLabel(L("Previous"))
                    Button(L("Today")) { ui.goToday() }
                        .help(L("Today (⌘T)"))
                    Button { ui.shift(1) } label: { CalIcon(name: "chevron.right", side: 14) }
                        .buttonStyle(.borderless)
                        .help(L("Next"))
                        .accessibilityLabel(L("Next"))
                }
                .padding(.leading, 6)
            }
            ToolbarItem(placement: .principal) {
                Picker(L("View"), selection: $ui.mode) {
                    ForEach(CalDisplayMode.allCases, id: \.self) { m in Text(m.title).tag(m) }
                }
                .pickerStyle(.segmented)
                .labelsHidden()
                .fixedSize() // natural width, so “Event” and search stay visible in a 900 pt window
                .help(L("Day ⌘1 · Week ⌘2 · Month ⌘3 · Year ⌘4"))
            }
            ToolbarItem(placement: .primaryAction) {
                Button { ui.newEvent() } label: {
                    HStack(spacing: 5) {
                        CalIcon(name: "plus", side: 13)
                        Text(L("Event"))
                    }
                }
                .buttonStyle(.borderedProminent)
                .tint(accent)
                .help(L("New event (⌘N)"))
            }
        }
        .searchable(text: $ui.searchText, placement: .toolbar, prompt: L("Find event"))
        .modifier(SearchFocus(focus: $ui.focusSearch))
        .tint(accent)
    }

    private var weekDays: [Date] {
        let cal = CalFmt.calendar
        let weekday = (cal.component(.weekday, from: ui.anchorDate) + 5) % 7
        guard let mon = cal.date(byAdding: .day, value: -weekday, to: cal.startOfDay(for: ui.anchorDate)) else { return [] }
        return (0..<7).compactMap { cal.date(byAdding: .day, value: $0, to: mon) }
    }
}

/// Edit › Find (⌘F, ⌘K) focuses the toolbar search field (macOS 15 and later).
private struct SearchFocus: ViewModifier {
    @Binding var focus: Bool
    @FocusState private var focused: Bool

    func body(content: Content) -> some View {
        if #available(macOS 15.0, *) {
            content
                .searchFocused($focused)
                .onChange(of: focus) { _, on in if on { focused = true; focus = false } }
        } else {
            content
        }
    }
}

// MARK: - Sidebar: month, calendars, sync status

private struct CalSidebar: View {
    @ObservedObject var store = CalStore.shared
    @ObservedObject var ui = CalUI.shared

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            MiniMonth(month: ui.anchorDate, highlightWeek: ui.mode == .week, onPick: { d in
                ui.anchorDate = d; ui.selectedDay = d
            }, showsNavigation: true)
            .padding(.horizontal, 12)
            .padding(.top, 6)

            Text(L("Calendars"))
                .font(.system(size: 12, weight: .semibold))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 16)
                .padding(.top, 20)
                .padding(.bottom, 4)
                .accessibilityAddTraits(.isHeader)

            ScrollView {
                VStack(alignment: .leading, spacing: 0) {
                    ForEach(store.allCalendarNames, id: \.self) { name in
                        calendarRow(name)
                    }
                }
                .padding(.horizontal, 8)
            }

            Spacer(minLength: 0)

            Button { CalSettingsWindow.show() } label: {
                HStack(spacing: 8) {
                    RoundedRectangle(cornerRadius: 2).fill(syncColor).frame(width: 8, height: 8)
                    Text(syncSummary).lineLimit(1)
                    Spacer(minLength: 0)
                }
                .font(.system(size: 12))
                .foregroundStyle(.secondary)
                .padding(.horizontal, 16)
                .padding(.vertical, 8)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .help(store.syncStatus.isEmpty ? L("Connections are in Settings (⌘,)") : store.syncStatus)

            Divider()
            OFF42AccountSidebarFooter()
        }
    }

    private var syncColor: Color {
        store.macCalendarsConnected || !store.subscribedURLs.isEmpty ? Color(red: 0.19, green: 0.82, blue: 0.35) : Color.secondary.opacity(0.5)
    }

    private var syncSummary: String {
        let subs = store.subscribedURLs.count
        let base: String
        switch (store.macCalendarsConnected, subs) {
        case (true, 0): base = L("Mac calendars")
        case (true, _): base = L("Mac calendars and %d subscriptions", subs)
        case (false, 0): base = L("On this Mac")
        case (false, _): base = L("%d subscriptions", subs)
        }
        return base + " · " + L("Settings")
    }

    private func calendarRow(_ name: String) -> some View {
        let on = store.enabledCalendars.contains(name)
        let color = CalStore.color(for: name)
        return Button {
            if on { store.enabledCalendars.remove(name) } else { store.enabledCalendars.insert(name) }
        } label: {
            HStack(spacing: 9) {
                Circle()
                    .fill(on ? color : Color.clear)
                    .overlay(Circle().strokeBorder(on ? color : Color.secondary, lineWidth: 1.5))
                    .frame(width: 12, height: 12)
                Text(CalStore.displayName(name))
                    .font(.system(size: 13))
                    .foregroundStyle(on ? Color.primary : Color.secondary)
                    .lineLimit(1)
                Spacer(minLength: 0)
            }
            .padding(.horizontal, 8)
            .padding(.vertical, 5)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(CalStore.displayName(name))
        .accessibilityValue(on ? L("Shown") : L("Hidden"))
        .help(on ? L("Hide this calendar") : L("Show this calendar"))
    }
}

/// A month of day numbers: sidebar navigation and the Year view.
struct MiniMonth: View {
    let month: Date
    var highlightWeek = false
    var onPick: (Date) -> Void
    var showsNavigation = false
    var compact = false

    private var cal: Calendar { CalFmt.calendar }

    private var days: [Date?] {
        let comps = cal.dateComponents([.year, .month], from: month)
        guard let first = cal.date(from: comps), let range = cal.range(of: .day, in: .month, for: first) else { return [] }
        let lead = (cal.component(.weekday, from: first) + 5) % 7
        var out: [Date?] = Array(repeating: nil, count: lead)
        for d in range { out.append(cal.date(byAdding: .day, value: d - 1, to: first)) }
        while out.count % 7 != 0 { out.append(nil) }
        return out
    }

    private var weekLetters: [String] {
        let s = cal.veryShortStandaloneWeekdaySymbols
        return Array(s[1...] + s[..<1])
    }

    var body: some View {
        let anchorWeek = cal.dateInterval(of: .weekOfYear, for: CalUI.shared.anchorDate)
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(compact ? CalFmt.monthName(month) : CalFmt.monthTitle(month))
                    .font(.system(size: 13, weight: .semibold))
                Spacer()
                if showsNavigation {
                    Button { step(-1) } label: { CalIcon(name: "chevron.left", side: 12) }
                        .buttonStyle(.borderless).help(L("Previous month")).accessibilityLabel(L("Previous month"))
                    Button { step(1) } label: { CalIcon(name: "chevron.right", side: 12) }
                        .buttonStyle(.borderless).help(L("Next month")).accessibilityLabel(L("Next month"))
                }
            }
            .padding(.horizontal, 4)
            .padding(.bottom, 2)
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 0), count: 7), spacing: 2) {
                ForEach(Array(weekLetters.enumerated()), id: \.offset) { _, w in
                    Text(w).font(.system(size: 10.5)).foregroundStyle(.secondary).frame(height: 18)
                }
                ForEach(Array(days.enumerated()), id: \.offset) { _, day in
                    if let day {
                        let isToday = cal.isDateInToday(day)
                        let inWeek = highlightWeek && anchorWeek.map { day >= $0.start && day < $0.end } == true
                        Button { onPick(day) } label: {
                            Text("\(cal.component(.day, from: day))")
                                .font(.system(size: 11.5, weight: isToday ? .semibold : .regular))
                                .foregroundStyle(isToday ? Color.white : Color.primary)
                                .frame(width: 22, height: 22)
                                .background(isToday ? CalStore.accent : Color.clear, in: Circle())
                                .frame(maxWidth: .infinity)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM"))
                        .background(inWeek ? CalStore.accent.opacity(0.10) : Color.clear)
                    } else {
                        Color.clear.frame(height: 22)
                    }
                }
            }
        }
    }

    private func step(_ d: Int) {
        if let m = cal.date(byAdding: .month, value: d, to: CalUI.shared.anchorDate) { CalUI.shared.anchorDate = m }
    }
}

// MARK: - Day / Week timeline

struct CalTimeline: View {
    let days: [Date]
    @ObservedObject var store = CalStore.shared
    @ObservedObject var ui = CalUI.shared
    @State private var now = Date()

    private let hourHeight: CGFloat = 60
    private let gutter: CGFloat = 62
    /// Space above the 00:00 line; larger than the 7 pt the hour labels rise above their lines.
    static let topInset: CGFloat = 12
    /// Quick-add field (≈ 46 pt + 18 pt margin) + 24 pt.
    static let bottomInset: CGFloat = 92
    private var cal: Calendar { CalFmt.calendar }
    private let timer = Timer.publish(every: 30, on: .main, in: .common).autoconnect()

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                Color.clear.frame(width: gutter)
                ForEach(days, id: \.self) { day in dayHeader(day) }
            }
            .frame(height: 44)
            Divider().opacity(0.6)

            ScrollViewReader { proxy in
                ScrollView {
                    ZStack(alignment: .topLeading) {
                        // Hour lines, no frame around the grid.
                        VStack(spacing: 0) {
                            ForEach(0..<24, id: \.self) { hr in
                                HStack(alignment: .top, spacing: 0) {
                                    Text(hr == 0 ? "" : hourLabel(hr))
                                        .font(.system(size: 11))
                                        .foregroundStyle(.secondary)
                                        .frame(width: gutter - 8, alignment: .trailing)
                                        .padding(.trailing, 8)
                                        .offset(y: -7)
                                    Rectangle().fill(Color.primary.opacity(0.07)).frame(height: 1)
                                }
                                .frame(height: hourHeight, alignment: .top)
                            }
                        }
                        HStack(spacing: 0) {
                            Color.clear.frame(width: gutter)
                            ForEach(days, id: \.self) { day in dayColumn(day) }
                        }
                        nowLabel
                    }
                    .frame(height: hourHeight * 24)
                    // Room above hour lines for their labels (drawn 7 pt above each line).
                    .padding(.top, Self.topInset)
                    // Scroll targets start `topInset` above each hour line, so the label of the first visible hour
                    // is not clipped under the day header.
                    .background(alignment: .topLeading) {
                        VStack(spacing: 0) {
                            ForEach(0..<24, id: \.self) { hr in Color.clear.frame(height: hourHeight).id("hour-\(hr)") }
                        }
                    }
                    .padding(.bottom, Self.bottomInset) // the last hours scroll above the quick-add field
                }
                .onAppear {
                    let h = max(0, min(16, cal.component(.hour, from: Date()) - 4))
                    proxy.scrollTo("hour-\(min(h, 8))", anchor: .top)
                }
            }
        }
        .onReceive(timer) { now = $0 }
    }

    private func hourLabel(_ hr: Int) -> String {
        CalFmt.string(cal.date(bySettingHour: hr, minute: 0, second: 0, of: Date()) ?? Date(), "j")
    }

    private func dayHeader(_ day: Date) -> some View {
        let isToday = cal.isDateInToday(day)
        let wd = (cal.component(.weekday, from: day) + 5) % 7
        return HStack(spacing: 6) {
            Text(CalFmt.string(day, "EEE"))
                .foregroundStyle(isToday ? CalStore.accent : (wd > 4 ? Color.secondary : Color.primary.opacity(0.8)))
            Text("\(cal.component(.day, from: day))")
                .fontWeight(isToday ? .bold : .semibold)
                .foregroundStyle(isToday ? Color.white : (wd > 4 ? Color.secondary : Color.primary))
                .frame(minWidth: 26, minHeight: 26)
                .background(isToday ? CalStore.accent : Color.clear, in: Circle())
        }
        .font(.system(size: 13))
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .onTapGesture { ui.selectedDay = day }
        .onTapGesture(count: 2) { ui.anchorDate = day; ui.mode = .day }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM"))
    }

    private func dayColumn(_ day: Date) -> some View {
        let isToday = cal.isDateInToday(day)
        let items = Self.lanes(store.instances(on: day, query: ui.searchText))
        return ZStack(alignment: .topLeading) {
            // Light highlight of today.
            (isToday ? CalStore.accent.opacity(0.035) : Color.clear)
            // Double-click an hour to add an event there.
            VStack(spacing: 0) {
                ForEach(0..<24, id: \.self) { hr in
                    Color.clear
                        .frame(height: hourHeight)
                        .contentShape(Rectangle())
                        .onTapGesture(count: 2) { ui.newEvent(on: day, hour: hr) }
                        .onTapGesture { ui.selectedDay = day; ui.popoverKey = nil }
                }
            }
            GeometryReader { geo in
                ZStack(alignment: .topLeading) {
                    ForEach(items, id: \.inst.id) { item in
                        let w = geo.size.width / CGFloat(item.lanes)
                        let y = minutes(item.inst.start, day) / 60 * hourHeight
                        let h = max(24, CGFloat(item.inst.end.timeIntervalSince(item.inst.start) / 3600) * hourHeight - 2)
                        EventBlock(inst: item.inst, selected: ui.popoverKey == item.inst.id)
                            .frame(width: w - 6, height: h)
                            .popover(isPresented: popoverBinding(item.inst.id), arrowEdge: .trailing) {
                                EventCard(instance: item.inst)
                            }
                            .padding(.leading, CGFloat(item.lane) * w + 3)
                            .padding(.top, y + 1)
                    }
                }
            }
            if isToday { nowLine }
        }
        .frame(maxWidth: .infinity)
        .overlay(Rectangle().fill(Color.primary.opacity(0.07)).frame(width: 1), alignment: .leading)
    }

    private func minutes(_ d: Date, _ day: Date) -> CGFloat {
        CGFloat(max(0, d.timeIntervalSince(cal.startOfDay(for: day)) / 60))
    }

    private var nowY: CGFloat { minutes(now, now) / 60 * hourHeight }

    private var nowLine: some View {
        ZStack(alignment: .leading) {
            Rectangle().fill(CalStore.accent).frame(height: 2)
            Circle().fill(CalStore.accent).frame(width: 10, height: 10).offset(x: -5)
        }
        .offset(y: nowY - 1)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    @ViewBuilder private var nowLabel: some View {
        if days.contains(where: { cal.isDateInToday($0) }) {
            Text(CalFmt.time(now))
                .font(.system(size: 11, weight: .semibold))
                .foregroundStyle(CalStore.accent)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 3)
                .background(Color(NSColor.textBackgroundColor))
                .frame(width: gutter - 4, alignment: .trailing)
                .offset(y: nowY - 8)
                .accessibilityLabel(L("Now"))
        }
    }

    private func popoverBinding(_ key: String) -> Binding<Bool> {
        Binding(get: { ui.popoverKey == key }, set: { if !$0 && ui.popoverKey == key { ui.popoverKey = nil } })
    }

    /// Overlapping events sit side by side.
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

/// An event in the grid: tinted block with a coloured edge; solid when its card is open.
struct EventBlock: View {
    let inst: CalInstance
    var selected = false
    @ObservedObject var ui = CalUI.shared

    var body: some View {
        let color = CalStore.color(for: inst.event.calendarName)
        let long = inst.end.timeIntervalSince(inst.start) >= 45 * 60
        VStack(alignment: .leading, spacing: 1) {
            Text(inst.event.title).font(.system(size: 12, weight: .semibold)).lineLimit(long ? 2 : 1)
            if long {
                Text(subtitle).font(.system(size: 11)).opacity(0.8).lineLimit(1)
            }
        }
        .foregroundStyle(selected ? Color.white : color)
        .padding(.leading, 8)
        .padding(.trailing, 4)
        .padding(.vertical, 4)
        .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .topLeading)
        .background(selected ? color : color.opacity(0.13))
        .overlay(alignment: .leading) { Rectangle().fill(color).frame(width: 3) }
        .clipShape(RoundedRectangle(cornerRadius: 7, style: .continuous))
        .contentShape(Rectangle())
        .onTapGesture { ui.popoverEditing = false; ui.popoverKey = inst.id }
        .onDrag { CalFiles.dragProvider(for: inst.event) }
        .accessibilityElement(children: .combine)
        .accessibilityAddTraits(.isButton)
        .accessibilityLabel("\(inst.event.title), \(CalFmt.dayAndRange(inst.start, inst.end))")
    }

    private var subtitle: String {
        var s = CalFmt.time(inst.start)
        if !inst.event.callURL.isEmpty { s += " · COM42" }
        else if !inst.event.location.isEmpty { s += " · " + inst.event.location }
        return s
    }
}

// MARK: - Month and Year

private struct CalMonthGrid: View {
    @ObservedObject var store = CalStore.shared
    @ObservedObject var ui = CalUI.shared
    private var cal: Calendar { CalFmt.calendar }

    private var gridDays: [Date] {
        let comps = cal.dateComponents([.year, .month], from: ui.anchorDate)
        guard let first = cal.date(from: comps) else { return [] }
        let weekday = (cal.component(.weekday, from: first) + 5) % 7
        guard let start = cal.date(byAdding: .day, value: -weekday, to: first) else { return [] }
        return (0..<42).compactMap { cal.date(byAdding: .day, value: $0, to: start) }
    }

    var body: some View {
        let days = gridDays
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(0..<7, id: \.self) { i in
                    Text(CalFmt.string(days[i], "EEE"))
                        .font(.system(size: 12, weight: .medium))
                        .foregroundStyle(.secondary)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .padding(.trailing, 10)
                }
            }
            .frame(height: 32)
            Divider().opacity(0.6)
            GeometryReader { geo in
                let rowH = geo.size.height / 6
                VStack(spacing: 0) {
                    ForEach(0..<6, id: \.self) { row in
                        HStack(spacing: 0) {
                            ForEach(0..<7, id: \.self) { col in cell(days[row * 7 + col], height: rowH) }
                        }
                    }
                }
            }
            .padding(.bottom, CalTimeline.bottomInset)
        }
    }

    private func cell(_ day: Date, height: CGFloat) -> some View {
        let isToday = cal.isDateInToday(day)
        let inMonth = cal.isDate(day, equalTo: ui.anchorDate, toGranularity: .month)
        let list = store.instances(on: day, query: ui.searchText)
        let maxRows = max(1, Int((height - 30) / 19))
        return VStack(alignment: .leading, spacing: 2) {
            HStack {
                Spacer()
                Text("\(cal.component(.day, from: day))")
                    .font(.system(size: 12, weight: isToday ? .bold : .regular))
                    .foregroundStyle(isToday ? Color.white : (inMonth ? Color.primary : Color.secondary.opacity(0.55)))
                    .frame(minWidth: 22, minHeight: 22)
                    .background(isToday ? CalStore.accent : Color.clear, in: Circle())
            }
            ForEach(list.prefix(maxRows)) { inst in
                let color = CalStore.color(for: inst.event.calendarName)
                HStack(spacing: 4) {
                    RoundedRectangle(cornerRadius: 1.5).fill(color).frame(width: 3, height: 11)
                    Text(inst.event.title).lineLimit(1)
                    Spacer(minLength: 0)
                    Text(CalFmt.time(inst.start)).foregroundStyle(.secondary).lineLimit(1)
                }
                .font(.system(size: 11))
                .padding(.horizontal, 3)
                .background(ui.popoverKey == inst.id ? color.opacity(0.18) : Color.clear,
                            in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                .contentShape(Rectangle())
                .onTapGesture { ui.popoverEditing = false; ui.popoverKey = inst.id }
                .popover(isPresented: Binding(get: { ui.popoverKey == inst.id },
                                              set: { if !$0 && ui.popoverKey == inst.id { ui.popoverKey = nil } }),
                         arrowEdge: .trailing) { EventCard(instance: inst) }
            }
            if list.count > maxRows {
                Text(L("%d more", list.count - maxRows)).font(.system(size: 11)).foregroundStyle(.secondary).padding(.leading, 3)
            }
            Spacer(minLength: 0)
        }
        .padding(4)
        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height, alignment: .topLeading)
        .background(isToday ? CalStore.accent.opacity(0.035) : Color.clear)
        .overlay(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rectangle().fill(Color.primary.opacity(0.07)).frame(height: 1).frame(maxWidth: .infinity)
                Rectangle().fill(Color.primary.opacity(0.07)).frame(width: 1).frame(maxHeight: .infinity)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { ui.newEvent(on: day, hour: 10) }
        .onTapGesture { ui.selectedDay = day; ui.popoverKey = nil }
    }
}

private struct CalYearGrid: View {
    @ObservedObject var ui = CalUI.shared
    private var cal: Calendar { CalFmt.calendar }

    var body: some View {
        let year = cal.component(.year, from: ui.anchorDate)
        ScrollView {
            LazyVGrid(columns: Array(repeating: GridItem(.flexible(), spacing: 28, alignment: .top), count: 4), spacing: 24) {
                ForEach(1...12, id: \.self) { m in
                    let month = cal.date(from: DateComponents(year: year, month: m, day: 1)) ?? ui.anchorDate
                    MiniMonth(month: month, onPick: { d in ui.anchorDate = d; ui.selectedDay = d; ui.mode = .day }, compact: true)
                }
            }
            .padding(28)
        }
    }
}

// MARK: - Quick add (floating field at the bottom)

private struct QuickAddBar: View {
    @ObservedObject var ui = CalUI.shared
    @ObservedObject var store = CalStore.shared
    @FocusState private var focused: Bool

    var body: some View {
        let parsed = QuickAddParser.parse(ui.quickText)
        let conflicts = parsed.map { store.conflicts(start: $0.start, end: $0.end) } ?? []
        VStack(spacing: 6) {
            if let first = conflicts.first {
                HStack(spacing: 6) {
                    CalIcon(name: "warn", side: 13)
                    Text(conflicts.count == 1 ? L("Overlaps “%@”", first.event.title)
                         : L("Overlaps “%@” and %d more", first.event.title, conflicts.count - 1))
                        .lineLimit(1)
                }
                .font(.system(size: 12))
                .foregroundStyle(.orange)
                .padding(.horizontal, 10)
                .padding(.vertical, 5)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.tagRadius + 2, style: .continuous))
            }
            HStack(spacing: 8) {
                TextField(L("Add: “Lunch with Ira tomorrow at 1pm”"), text: $ui.quickText)
                    .textFieldStyle(.plain)
                    .font(.system(size: 13.5))
                    .focused($focused)
                    .onSubmit { ui.commitQuickAdd() }
                    .accessibilityLabel(L("Quick add event"))
                if let p = parsed, !ui.quickText.isEmpty {
                    Text(CalFmt.dayAndRange(p.start, p.end))
                        .font(.system(size: 12))
                        .foregroundStyle(.secondary)
                        .lineLimit(1)
                        .fixedSize()
                        .accessibilityLabel(L("Understood as %@", CalFmt.dayAndRange(p.start, p.end)))
                }
                Button { ui.commitQuickAdd() } label: {
                    CalIcon(name: "plus", side: 16)
                        .foregroundStyle(.white)
                        .frame(width: 34, height: 34)
                        .background(CalStore.accent.opacity(parsed == nil ? 0.45 : 1),
                                    in: RoundedRectangle(cornerRadius: Stage42.buttonRadius, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(parsed == nil)
                .help(L("Add event (Return)"))
                .accessibilityLabel(L("Add event"))
            }
            .padding(.leading, 16)
            .padding(6)
            .frame(width: 540)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Stage42.cardRadius, style: .continuous).strokeBorder(Color.primary.opacity(0.1)))
            .shadow(color: .black.opacity(0.14), radius: 14, y: 8)
        }
        .onChange(of: ui.focusQuickAdd) { _, on in if on { focused = true; ui.focusQuickAdd = false } }
    }
}

// MARK: - Event card (popover next to the event)

struct EventCard: View {
    let instance: CalInstance
    @ObservedObject var ui = CalUI.shared
    @ObservedObject var store = CalStore.shared
    @ObservedObject private var contacts = OFF42ContactStore.shared
    @State private var draft: CalEvent
    @State private var editing = false

    init(instance: CalInstance) {
        self.instance = instance
        _draft = State(initialValue: instance.event)
    }

    private var color: Color { CalStore.color(for: draft.calendarName) }

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            if editing { editor } else { summary }
        }
        .padding(16)
        .frame(width: 300)
        .onAppear { editing = ui.popoverEditing }
        .onDisappear { commit() }
    }

    private func commit() {
        guard let current = store.events.first(where: { $0.id == draft.id }), current != draft else { return }
        store.upsert(draft, actionName: L("Edit Event"))
    }

    // Read view: what, when, who, and the call.
    @ViewBuilder private var summary: some View {
        HStack(spacing: 8) {
            Circle().fill(color).frame(width: 10, height: 10)
            Text(draft.title).font(.system(size: 15, weight: .semibold)).lineLimit(2)
        }
        VStack(alignment: .leading, spacing: 2) {
            Text(whenText).font(.system(size: 13))
            Text(detailText).font(.system(size: 12.5)).foregroundStyle(.secondary)
            if !draft.location.isEmpty && draft.location != "COM42" {
                Text(draft.location).font(.system(size: 12.5)).foregroundStyle(.secondary)
            }
        }
        if !draft.attendees.isEmpty {
            HStack(spacing: 0) {
                ForEach(Array((draft.attendees + [L("Me")]).prefix(5).enumerated()), id: \.offset) { i, a in
                    Text(calInitials(a))
                        .font(.system(size: 10, weight: .semibold))
                        .foregroundStyle(.white)
                        .frame(width: 26, height: 26)
                        .background(calAvatarColor(a), in: Circle())
                        .overlay(Circle().strokeBorder(Color(NSColor.windowBackgroundColor), lineWidth: 2))
                        .padding(.leading, i == 0 ? 0 : -8)
                        .help(a)
                }
                Text(L("%d participants", draft.attendees.count + 1))
                    .font(.system(size: 12.5)).foregroundStyle(.secondary).padding(.leading, 6)
            }
        }
        let overlaps = store.conflicts(start: instance.start, end: instance.end, excluding: draft.id)
        if let o = overlaps.first {
            Text(L("Overlaps “%@”", o.event.title)).font(.system(size: 12)).foregroundStyle(.orange)
        }
        if !draft.notes.isEmpty {
            Text(draft.notes).font(.system(size: 12.5)).foregroundStyle(.secondary).lineLimit(4)
        }
        HStack(spacing: 8) {
            if draft.callURL.trimmingCharacters(in: .whitespaces).isEmpty {
                Button { addCall() } label: {
                    Label { Text(L("Add COM42 call")) } icon: { CalIcon(name: "video", side: 15) }.frame(maxWidth: .infinity)
                }
                .controlSize(.large)
            } else {
                Button { joinCall() } label: {
                    Label { Text(L("Join in COM42")) } icon: { CalIcon(name: "video.fill", side: 15, solid: true) }.frame(maxWidth: .infinity)
                }
                .buttonStyle(.borderedProminent)
                .tint(.indigo)
                .controlSize(.large)
                .keyboardShortcut(.defaultAction)
            }
            Button { editing = true } label: { CalIcon(name: "rename", side: 16).frame(width: 22, height: 22) }
                .controlSize(.large)
                .help(L("Edit event"))
                .accessibilityLabel(L("Edit event"))
        }
    }

    private var whenText: String {
        let cal = CalFmt.calendar
        if cal.isDate(instance.start, inSameDayAs: instance.end.addingTimeInterval(-1)) {
            return CalFmt.string(instance.start, "EEEdMMMM") + " · " + CalFmt.range(instance.start, instance.end)
        }
        return CalFmt.string(instance.start, "EEEdMMMMjmm") + " – " + CalFmt.string(instance.end, "EEEdMMMMjmm")
    }

    private var detailText: String {
        var parts: [String] = []
        if draft.reminder != .none { parts.append(L("Alert %@", draft.reminder.title.lowercased(with: CalFmt.locale))) }
        if !draft.rrule.isEmpty { parts.append(L("Custom repeat")) }
        else if draft.repeatRule != .none { parts.append(draft.repeatRule.title) }
        parts.append(CalStore.displayName(draft.calendarName))
        return parts.joined(separator: " · ")
    }

    private func joinCall() {
        if let u = URL(string: draft.callURL.trimmingCharacters(in: .whitespaces)) { NSWorkspace.shared.open(u) }
    }

    private func addCall() {
        let slug = draft.title.lowercased().filter { $0.isASCII && ($0.isLetter || $0.isNumber) }
        let code = slug.isEmpty ? "meet-\(Int.random(in: 1000...9999))" : String(slug.prefix(24))
        draft.callURL = "https://com.off42.cc/join/\(code)"
        commit()
    }

    // Edit view: labels above fields, compact.
    @ViewBuilder private var editor: some View {
        field(L("Title")) { TextField(L("Title"), text: $draft.title).textFieldStyle(.roundedBorder).labelsHidden() }
        HStack(alignment: .top, spacing: 10) {
            field(L("Starts")) {
                DatePicker(L("Starts"), selection: $draft.startDate).labelsHidden()
                    .onChange(of: draft.startDate) { old, new in
                        draft.endDate = draft.endDate.addingTimeInterval(new.timeIntervalSince(old))
                    }
            }
        }
        field(L("Ends")) {
            DatePicker(L("Ends"), selection: $draft.endDate, in: draft.startDate.addingTimeInterval(300)...).labelsHidden()
        }
        HStack(spacing: 10) {
            field(L("Calendar")) {
                Picker(L("Calendar"), selection: $draft.calendarName) {
                    ForEach(store.allCalendarNames, id: \.self) { Text(CalStore.displayName($0)).tag($0) }
                }.labelsHidden()
            }
            field(L("Repeat")) {
                Picker(L("Repeat"), selection: $draft.repeatRule) {
                    ForEach(CalRepeat.allCases, id: \.self) { Text($0.title).tag($0) }
                }.labelsHidden()
                    .onChange(of: draft.repeatRule) { _, _ in draft.rrule = "" }
            }
        }
        field(L("Alert")) {
            Picker(L("Alert"), selection: $draft.reminder) {
                ForEach(CalReminder.allCases, id: \.self) { Text($0.title).tag($0) }
            }.labelsHidden()
        }
        field(L("Location")) { TextField(L("Location"), text: $draft.location).textFieldStyle(.roundedBorder).labelsHidden() }
        field(L("Call link")) { TextField("https://com.off42.cc/join/…", text: $draft.callURL).textFieldStyle(.roundedBorder).labelsHidden() }
        field(L("Participants")) {
            VStack(alignment: .leading, spacing: 4) {
                ForEach(draft.attendees, id: \.self) { a in
                    HStack {
                        Text(a).font(.system(size: 12)).lineLimit(1)
                        Spacer()
                        Button { draft.attendees.removeAll { $0 == a } } label: { CalIcon(name: "xmark", side: 12) }
                            .buttonStyle(.borderless)
                            .accessibilityLabel(L("Remove %@", a))
                    }
                }
                Menu(L("Add participant")) {
                    ForEach(contacts.contacts) { c in
                        Button(c.email.isEmpty ? c.name : "\(c.name) <\(c.email)>") {
                            let label = c.email.isEmpty ? c.name : "\(c.name) <\(c.email)>"
                            if !draft.attendees.contains(label) { draft.attendees.append(label) }
                        }
                    }
                    if !contacts.contacts.isEmpty { Divider() }
                    Button(L("Import from Mac Contacts…")) { contacts.importFromMacOSContacts() }
                }
                .fixedSize()
            }
        }
        field(L("Notes")) {
            TextEditor(text: $draft.notes)
                .font(.system(size: 12.5))
                .frame(height: 54)
                .overlay(RoundedRectangle(cornerRadius: Stage42.fieldRadius).strokeBorder(Color.primary.opacity(0.12)))
        }
        HStack {
            Button(L("Delete"), role: .destructive) {
                let id = draft.id
                ui.popoverKey = nil
                DispatchQueue.main.async { store.delete(id) }
            }
            Spacer()
            Button(L("Done")) { commit(); editing = false }
                .buttonStyle(.borderedProminent)
                .tint(CalStore.accent)
                .keyboardShortcut(.defaultAction)
        }
    }

    private func field<C: View>(_ label: String, @ViewBuilder _ content: () -> C) -> some View {
        VStack(alignment: .leading, spacing: 3) {
            Text(label).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.secondary)
            content()
        }
        .frame(maxWidth: .infinity, alignment: .leading)
    }
}

// MARK: - Settings: connections (iCloud, Google, .ics)

struct CalSettingsView: View {
    @ObservedObject var store = CalStore.shared
    @ObservedObject var sync = CalSync.shared
    @State private var newURL = ""

    var body: some View {
        Form {
            Section {
                Toggle(isOn: Binding(get: { sync.enabled }, set: { sync.setEnabled($0) })) {
                    Text(L("Mac calendars"))
                    Text(L("iCloud, Google, Exchange and other accounts set up in System Settings › Internet Accounts."))
                }
                if sync.enabled {
                    ForEach(Dictionary(grouping: sync.settings.calendars, by: \.source).sorted(by: { $0.key < $1.key }), id: \.key) { source, cals in
                        Text(source.isEmpty ? L("On this Mac") : source).font(.system(size: 11.5, weight: .semibold)).foregroundStyle(.secondary)
                        ForEach(cals) { c in
                            Toggle(isOn: Binding(get: { sync.settings.shown.contains(c.id) }, set: { sync.setShown(c.id, $0) })) {
                                Text(c.writable ? c.title : L("%@ (read-only)", c.title))
                            }
                        }
                    }
                    Picker(L("New events go to"), selection: Binding(get: { sync.settings.defaultCalendarID }, set: { sync.setDefaultCalendar($0) })) {
                        ForEach(sync.settings.calendars.filter { $0.writable && sync.settings.shown.contains($0.id) }) { Text($0.title).tag($0.id) }
                    }
                    Button(L("Sync Now")) { sync.refreshCalendars(); sync.pull() }
                }
                if !sync.status.isEmpty { Text(sync.status).font(.system(size: 12)).foregroundStyle(.secondary) }
            } header: { Text(L("Accounts")) }

            Section {
                ForEach(store.subscribedURLs, id: \.self) { u in
                    HStack {
                        Text(URL(string: u)?.host ?? u).lineLimit(1)
                        Spacer()
                        Button(L("Remove")) { store.removeSubscription(u) }
                    }
                }
                VStack(alignment: .leading, spacing: 4) {
                    Text(L("Calendar address (.ics or webcal://)")).font(.system(size: 12)).foregroundStyle(.secondary)
                    HStack {
                        TextField("https://…/basic.ics", text: $newURL).textFieldStyle(.roundedBorder).labelsHidden()
                        Button(L("Subscribe")) { store.subscribeICSURL(newURL); newURL = "" }
                            .disabled(newURL.trimmingCharacters(in: .whitespaces).isEmpty)
                    }
                }
                if !store.subscribedURLs.isEmpty {
                    Button(L("Refresh Subscriptions")) { store.refreshSubscriptions() }
                }
            } header: { Text(L("Subscriptions")) }

            Section {
                HStack {
                    Button(L("Import .ics…")) { CalFiles.importICS() }
                    Button(L("Export .ics…")) { CalFiles.exportICS() }
                }
            } header: { Text(L("Files")) }

            OFF42ContactsSyncSection()

            if !store.syncStatus.isEmpty {
                Text(store.syncStatus).font(.system(size: 12)).foregroundStyle(.secondary)
            }
        }
        .formStyle(.grouped)
        .frame(width: 500)
        .frame(minHeight: 420)
    }
}

enum CalFiles {
    static func importICS() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [.init(filenameExtension: "ics") ?? .data]
        p.allowsMultipleSelection = true
        if p.runModal() == .OK { p.urls.forEach { CalStore.shared.importICS($0) } }
    }

    /// What File ▸ Export .ics… writes: all events, the period on screen, or one calendar.
    enum Scope: Equatable {
        case all, visible, calendar(String)
    }

    static func events(for scope: Scope, store: CalStore = .shared, ui: CalUI = .shared) -> [CalEvent] {
        switch scope {
        case .all: return store.events
        case .calendar(let name): return store.events.filter { $0.calendarName == name }
        case .visible:
            let range = ui.visibleRange
            var ids = Set<String>()
            var day = range.start
            while day < range.end {
                for inst in store.instances(on: day) { ids.insert(inst.event.id) }
                day = CalFmt.calendar.date(byAdding: .day, value: 1, to: day) ?? range.end
            }
            return store.events.filter { ids.contains($0.id) }
        }
    }

    private final class ScopeTarget: NSObject {
        weak var panel: NSSavePanel?
        var names: [String] = []
        @objc func changed(_ sender: NSPopUpButton) {
            guard let panel else { return }
            let i = sender.indexOfSelectedItem
            let stem = i >= 2 ? CalStore.displayName(names[i - 2]) : (i == 1 ? L("Visible period") : "CAL42")
            panel.nameFieldStringValue = OFF42PDF.sanitizedFileName(stem) + ".ics"
        }
    }

    static func exportICS() {
        let store = CalStore.shared
        let p = NSSavePanel()
        p.allowedContentTypes = [.init(filenameExtension: "ics") ?? .data]
        p.nameFieldStringValue = "CAL42.ics"
        let names = store.allCalendarNames.filter { n in store.events.contains { $0.calendarName == n } }
        let popup = NSPopUpButton(frame: .zero, pullsDown: false)
        popup.addItems(withTitles: [L("All events"), L("Visible period")] + names.map { L("Calendar “%@”", CalStore.displayName($0)) })
        let target = ScopeTarget()
        target.panel = p
        target.names = names
        popup.target = target
        popup.action = #selector(ScopeTarget.changed(_:))
        let row = NSStackView(views: [NSTextField(labelWithString: L("Export:")), popup])
        row.edgeInsets = NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
        p.accessoryView = row
        guard p.runModal() == .OK, let u = p.url else { return }
        withExtendedLifetime(target) {}
        let i = popup.indexOfSelectedItem
        let scope: Scope = i == 0 ? .all : i == 1 ? .visible : .calendar(names[i - 2])
        var calName: String? = nil
        if case .calendar(let n) = scope { calName = CalStore.displayName(n) }
        try? ICSCodec.export(events(for: scope), calendarName: calName).write(to: u, atomically: true, encoding: .utf8)
    }

    /// The event whose card is open (File ▸ Export Event…).
    static var openEvent: CalEvent? {
        guard let key = CalUI.shared.popoverKey?.split(separator: "@").first.map(String.init) else { return nil }
        return CalStore.shared.events.first { $0.id == key }
    }

    static func exportEvent(_ ev: CalEvent) {
        let p = NSSavePanel()
        p.allowedContentTypes = [.init(filenameExtension: "ics") ?? .data]
        p.nameFieldStringValue = OFF42PDF.sanitizedFileName(ev.title) + ".ics"
        if p.runModal() == .OK, let u = p.url {
            try? ICSCodec.export([ev]).write(to: u, atomically: true, encoding: .utf8)
        }
    }

    /// Dragging an event out of the grid gives an `.ics` file (Finder, Mail, COM42 and other calendars accept it).
    static func dragProvider(for ev: CalEvent) -> NSItemProvider {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("CAL42-drag", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let url = dir.appendingPathComponent(OFF42PDF.sanitizedFileName(ev.title) + ".ics")
        try? ICSCodec.export([ev]).write(to: url, atomically: true, encoding: .utf8)
        let provider = NSItemProvider(contentsOf: url) ?? NSItemProvider()
        provider.suggestedName = url.lastPathComponent
        return provider
    }
}

enum CalSettingsWindow {
    private static var window: NSWindow?

    static func show() {
        if window == nil {
            let w = NSWindow(contentViewController: NSHostingController(rootView: CalSettingsView()))
            w.title = L("CAL42 Settings")
            w.styleMask = [.titled, .closable]
            w.isReleasedWhenClosed = false
            w.center()
            window = w
        }
        window?.makeKeyAndOrderFront(nil)
    }
}
