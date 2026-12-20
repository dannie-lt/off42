import SwiftUI

/// CAL42 on iPad (regular width), as the Mac window: a sidebar with the mini month and the calendars, the detail
/// with ‹ Today › and the Day / Week / Month / Year switch in the toolbar, the grid, and the floating quick add.
/// Event cards open as popovers next to the event.
struct CalTabletView: View {
    let standalone: Bool
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    @State private var columns = NavigationSplitViewVisibility.automatic

    var body: some View {
        if standalone {
            NavigationSplitView(columnVisibility: $columns) {
                CalSidebar()
                    .navigationSplitViewColumnWidth(min: 240, ideal: 280, max: 340)
            } detail: {
                CalTabletDetail()
            }
            .navigationSplitViewStyle(.balanced)
        } else {
            // Inside the combined app's own split view and stack there is no room for a second sidebar: the calendars
            // and connections open from the toolbar.
            CalTabletDetail(calendarsButton: true)
        }
    }
}

struct CalTabletDetail: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    var calendarsButton = false
    /// Portrait iPad with the sidebar (or a narrow Split View): the title moves from the toolbar into the content and
    /// "+ Event" becomes "+", so the Day / Week / Month / Year switch keeps its place.
    @State private var width: CGFloat = 1000
    private var narrow: Bool { width < 880 }

    private var headerTitle: String {
        switch ui.mode {
        case .day: return CalFmt.longDay(ui.anchorDate)
        case .week, .month: return CalFmt.monthTitle(ui.anchorDate)
        case .year: return CalFmt.string(ui.anchorDate, "y")
        }
    }

    var body: some View {
        ZStack(alignment: .bottom) {
            VStack(alignment: .leading, spacing: 0) {
                if narrow {
                    Text(headerTitle)
                        .font(.title2.weight(.bold))
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        .padding(.horizontal, 16)
                        .padding(.top, 4)
                        .padding(.bottom, 6)
                        .accessibilityAddTraits(.isHeader)
                        .accessibilityIdentifier("cal-header-title")
                }
                switch ui.mode {
                case .day: CalTimeline(days: [CalFmt.calendar.startOfDay(for: ui.anchorDate)])
                case .week: CalTimeline(days: CalFmt.weekDays(ui.anchorDate))
                case .month: CalMonthGrid()
                case .year: CalYearGrid()
                }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            .onGeometryChange(for: CGFloat.self) { $0.size.width } action: { width = $0 }
            .calSwipe { ui.shift($0) }
            if ui.mode != .year { CalQuickAddBar() }
        }
        .background(Theme.background)
        .navigationTitle(headerTitle)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                HStack(spacing: 2) {
                    if calendarsButton {
                        Button { ui.showSettings = true } label: { KitIcon(name: "calendar", side: 20).frame(width: 32, height: 32) }
                            .accessibilityLabel(tr("cal_calendars"))
                            .accessibilityIdentifier("cal-calendars")
                    }
                    if !narrow {
                        Text(headerTitle)
                            .font(.title3.weight(.bold))
                            .lineLimit(1)
                            .fixedSize()
                            .accessibilityAddTraits(.isHeader)
                            .accessibilityIdentifier("cal-header-title")
                            .padding(.trailing, 6)
                    }
                    Button { ui.shift(-1) } label: { KitIcon(name: "prev", side: 18).flipsForRightToLeftLayoutDirection(true).frame(width: 32, height: 32) }
                        .accessibilityLabel(tr("mob_previous"))
                        .accessibilityIdentifier("cal-prev")
                    Button(tr("cal_today")) { ui.goToday() }
                        .accessibilityIdentifier("cal-today")
                    Button { ui.shift(1) } label: { KitIcon(name: "next", side: 18).flipsForRightToLeftLayoutDirection(true).frame(width: 32, height: 32) }
                        .accessibilityLabel(tr("mob_next"))
                        .accessibilityIdentifier("cal-next")
                }
            }
            ToolbarItem(placement: .principal) {
                KitSegments(items: CalDisplayMode.allCases.map { ($0, $0.title) }, selection: $ui.mode, identifier: "cal-mode",
                            segmentIdentifiers: ["cal-mode-day", "cal-mode-week", "cal-mode-month", "cal-mode-year"])
                    .fixedSize()
            }
            ToolbarItem(placement: .primaryAction) {
                Button { ui.newEvent() } label: {
                    Label { Text(tr("cal_event")) } icon: { KitIcon(name: "plus", side: 18) }
                        .labelStyle(CalNarrowLabelStyle(iconOnly: narrow))
                        .font(.body.weight(.semibold))
                        .foregroundStyle(.white)
                        .padding(.horizontal, narrow ? 8 : 12)
                        .frame(height: 34)
                        .background(Theme.accent, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                        .fixedSize()
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("cal_new_event"))
                .accessibilityIdentifier("cal-new")
            }
        }
        .searchable(text: $ui.searchText, isPresented: $ui.searching, placement: .toolbar, prompt: tr("cal_find_event"))
        // A day picked in the week header or the month opens in Day view.
        .onChange(of: ui.mode) { _, _ in ui.anchorDate = ui.selectedDay }
    }
}

/// Icon and title, or the icon alone where the toolbar is narrow.
private struct CalNarrowLabelStyle: LabelStyle {
    let iconOnly: Bool
    func makeBody(configuration: Configuration) -> some View {
        HStack(spacing: 6) {
            configuration.icon
            if !iconOnly { configuration.title }
        }
    }
}

// MARK: - Sidebar

private struct CalSidebar: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI

    var body: some View {
        List {
            Section {
                CalMiniMonth(month: ui.anchorDate, highlightWeek: ui.mode == .week, showsNavigation: true) { d in ui.select(d) }
                    .listRowInsets(EdgeInsets(top: 8, leading: 10, bottom: 8, trailing: 10))
            }
            Section(tr("cal_calendars")) {
                ForEach(store.allCalendarNames, id: \.self) { name in
                    let on = !store.hiddenCalendars.contains(name)
                    Button { store.toggleCalendar(name) } label: {
                        HStack(spacing: 10) {
                            CalDot(color: CalStore.color(for: name), on: on, side: 14)
                            Text(CalStore.displayName(name)).foregroundStyle(on ? Theme.text : Theme.sub).lineLimit(1)
                            Spacer(minLength: 0)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(CalStore.displayName(name))
                    .accessibilityValue(on ? tr("cal_shown") : tr("cal_hidden"))
                    .accessibilityIdentifier("cal-toggle-\(name)")
                }
            }
            Section {
                Button { ui.showSettings = true } label: {
                    HStack(spacing: 10) {
                        RoundedRectangle(cornerRadius: 2).fill(syncColor).frame(width: 8, height: 8)
                        Text(syncSummary).foregroundStyle(Theme.text).lineLimit(2)
                        Spacer(minLength: 0)
                        KitIcon(name: "settings", side: 18).foregroundStyle(Theme.sub)
                    }
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier("cal-calendars")
            } footer: {
                if !store.syncStatus.isEmpty { Text(store.syncStatus) }
            }
        }
        .listStyle(.sidebar)
        .navigationTitle(tr("section_calendar"))
    }

    private var syncColor: Color {
        store.systemSync || !store.subscribedURLs.isEmpty ? Color.green : Theme.dim
    }

    private var syncSummary: String {
        let subs = store.subscribedURLs.count
        switch (store.systemSync, subs) {
        case (true, 0): return tr("cal_summary_device")
        case (true, _): return tr("cal_summary_device_subs", subs)
        case (false, 0): return tr("cal_summary_local")
        case (false, _): return tr("cal_summary_subs", subs)
        }
    }
}

/// A month of day numbers: sidebar navigation and the Year view.
struct CalMiniMonth: View {
    let month: Date
    var highlightWeek = false
    var showsNavigation = false
    var compact = false
    var onPick: (Date) -> Void
    @EnvironmentObject var ui: CalUI

    private var cal: Calendar { CalFmt.calendar }

    var body: some View {
        let anchorWeek = cal.dateInterval(of: .weekOfYear, for: ui.anchorDate)
        let days = CalFmt.monthGrid(month, alwaysSixWeeks: false)
        VStack(alignment: .leading, spacing: 4) {
            HStack {
                Text(compact ? CalFmt.monthName(month) : CalFmt.monthTitle(month))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(compact && cal.isDate(month, equalTo: Date(), toGranularity: .month) ? Theme.accentText : Theme.text)
                Spacer()
                if showsNavigation {
                    Button { step(-1) } label: { KitIcon(name: "prev", side: 15).flipsForRightToLeftLayoutDirection(true).frame(width: 30, height: 30) }
                        .buttonStyle(.plain).foregroundStyle(Theme.accentText)
                        .accessibilityLabel(tr("cal_previous_month"))
                    Button { step(1) } label: { KitIcon(name: "next", side: 15).flipsForRightToLeftLayoutDirection(true).frame(width: 30, height: 30) }
                        .buttonStyle(.plain).foregroundStyle(Theme.accentText)
                        .accessibilityLabel(tr("cal_next_month"))
                }
            }
            .padding(.horizontal, 4)
            VStack(spacing: 2) {
                HStack(spacing: 0) {
                    let symbols = CalFmt.weekdaySymbols(\.veryShortStandaloneWeekdaySymbols)
                    ForEach(symbols.indices, id: \.self) { i in
                        Text(symbols[i]).font(.caption2).foregroundStyle(Theme.sub).frame(maxWidth: .infinity)
                    }
                }
                ForEach(0..<(days.count / 7), id: \.self) { r in
                    let week = Array(days[(r * 7)..<(r * 7 + 7)])
                    let inWeek = highlightWeek && anchorWeek.map { week[3] >= $0.start && week[3] < $0.end } == true
                    HStack(spacing: 0) {
                        ForEach(week, id: \.self) { day in
                            let inMonth = cal.isDate(day, equalTo: month, toGranularity: .month)
                            Button { onPick(day) } label: {
                                CalDayNumber(day: day, selected: compact ? cal.isDateInToday(day) : cal.isDate(day, inSameDayAs: ui.selectedDay),
                                             dim: !inMonth, side: compact ? 22 : 28, font: compact ? .caption2 : .footnote)
                                    .opacity(compact && !inMonth ? 0 : 1)
                                    .frame(maxWidth: .infinity)
                                    .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .disabled(compact && !inMonth)
                            .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM"))
                        }
                    }
                    .background(inWeek ? Theme.accent.opacity(0.10) : Color.clear,
                                in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                }
            }
        }
    }

    private func step(_ d: Int) {
        if let m = cal.date(byAdding: .month, value: d, to: ui.anchorDate) { ui.anchorDate = m }
    }
}

// MARK: - Month and Year (iPad)

private struct CalMonthGrid: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    private var cal: Calendar { CalFmt.calendar }

    var body: some View {
        let days = CalFmt.monthGrid(ui.anchorDate)
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(CalFmt.weekdaySymbols(), id: \.self) { w in
                    Text(w)
                        .font(.footnote.weight(.medium))
                        .foregroundStyle(Theme.sub)
                        .frame(maxWidth: .infinity, alignment: .trailing)
                        .padding(.trailing, 10)
                }
            }
            .frame(height: 32)
            Divider()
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
            .padding(.bottom, CalInsets.quickAdd)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cal-month-grid")
    }

    private func cell(_ day: Date, height: CGFloat) -> some View {
        let isToday = cal.isDateInToday(day)
        let inMonth = cal.isDate(day, equalTo: ui.anchorDate, toGranularity: .month)
        let list = store.instances(on: day, query: ui.searchText)
        let maxRows = max(0, Int((height - 34) / 21))
        return VStack(alignment: .leading, spacing: 2) {
            HStack {
                Spacer()
                Text(CalFmt.string(day, "d"))
                    .font(.footnote.weight(isToday ? .bold : .regular))
                    .monospacedDigit()
                    .foregroundStyle(isToday ? Color.white : (inMonth ? Theme.text : Theme.dim))
                    .frame(minWidth: 24, minHeight: 24)
                    .background(isToday ? Theme.accent : Color.clear, in: Circle())
            }
            ForEach(list.prefix(maxRows)) { inst in
                CalMonthLine(inst: inst)
            }
            if list.count > maxRows {
                Text(tr("cal_n_more", list.count - maxRows)).font(.caption2).foregroundStyle(Theme.sub).padding(.leading, 3)
            }
            Spacer(minLength: 0)
        }
        .padding(4)
        .frame(maxWidth: .infinity, minHeight: height, maxHeight: height, alignment: .topLeading)
        .background(cal.isDate(day, inSameDayAs: ui.selectedDay) ? Theme.accent.opacity(0.06) : Color.clear)
        .overlay(alignment: .topLeading) {
            ZStack(alignment: .topLeading) {
                Rectangle().fill(Theme.line.opacity(0.6)).frame(height: 0.5).frame(maxWidth: .infinity)
                Rectangle().fill(Theme.line.opacity(0.6)).frame(width: 0.5).frame(maxHeight: .infinity)
            }
        }
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { ui.newEvent(on: day, hour: 10) }
        .onTapGesture { ui.selectedDay = day; ui.popoverKey = nil }
        .accessibilityElement(children: .contain)
        .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM"))
        .accessibilityIdentifier("cal-day-\(CalFmt.dayKey(day))")
    }
}

/// One event in a month cell; its card opens as a popover.
private struct CalMonthLine: View {
    let inst: CalInstance
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI

    var body: some View {
        let color = CalStore.color(for: inst.event.calendarName)
        Button { ui.popoverKey = inst.id } label: {
            HStack(spacing: 4) {
                RoundedRectangle(cornerRadius: 1.5).fill(color).frame(width: 3, height: 12)
                Text(inst.event.title.isEmpty ? tr("cal_no_title") : inst.event.title).lineLimit(1).foregroundStyle(Theme.text)
                Spacer(minLength: 0)
                if !inst.event.allDay {
                    Text(CalFmt.time(inst.start)).foregroundStyle(Theme.sub).lineLimit(1).monospacedDigit()
                }
            }
            .font(.caption)
            .padding(.horizontal, 3)
            .frame(minHeight: 19)
            .background(ui.popoverKey == inst.id ? color.opacity(0.18) : (inst.event.allDay ? color.opacity(0.12) : Color.clear),
                        in: RoundedRectangle(cornerRadius: 4, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .popover(isPresented: Binding(get: { ui.popoverKey == inst.id },
                                      set: { if !$0 && ui.popoverKey == inst.id { ui.popoverKey = nil } })) {
            CalEventCard(instance: inst, inPopover: true)
                .environmentObject(store)
                .environmentObject(ui)
                .frame(width: 340)
        }
        .accessibilityLabel("\(inst.event.title), \(CalFmt.when(inst))")
        .accessibilityIdentifier("cal-event-\(inst.event.id)")
    }
}

private struct CalYearGrid: View {
    @EnvironmentObject var ui: CalUI
    private var cal: Calendar { CalFmt.calendar }

    var body: some View {
        let year = cal.component(.year, from: ui.anchorDate)
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 200), spacing: 28, alignment: .top)], spacing: 24) {
                ForEach(1...12, id: \.self) { m in
                    let month = cal.date(from: DateComponents(year: year, month: m, day: 1)) ?? ui.anchorDate
                    CalMiniMonth(month: month, compact: true) { d in ui.select(d); ui.mode = .day }
                        .accessibilityElement(children: .contain)
                        .accessibilityLabel(CalFmt.monthName(month))
                        .accessibilityIdentifier("cal-year-month-\(m)")
                }
            }
            .padding(28)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cal-year-grid")
    }
}
