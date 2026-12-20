import SwiftUI

/// CAL42 on iPhone (compact width): Apple Calendar's layout — the month with dots and the selected day's events
/// below it, or the day's 24-hour timeline under its week strip. Swipe to move by a month, week or day; the quick add
/// floats at the bottom; the event detail is pushed.
struct CalPhoneView: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI

    var body: some View {
        VStack(spacing: 0) {
            if ui.searching {
                KitSearchBar(text: $ui.searchText, placeholder: tr("cal_find_event"), identifier: "cal-search-field") {
                    ui.searching = false
                    ui.searchText = ""
                }
            } else {
                header
            }
            if ui.searching {
                CalSearchResults(compact: true)
            } else if ui.mode == .day {
                CalPhoneDay()
            } else {
                CalPhoneMonth()
            }
        }
        .background(Theme.background)
        .overlay(alignment: .bottom) {
            if !ui.searching { CalQuickAddBar() }
        }
        .navigationTitle(CalFmt.monthTitle(ui.mode == .day ? ui.selectedDay : ui.anchorDate))
        .navigationBarTitleDisplayMode(.inline)
        .toolbar(ui.searching ? .hidden : .visible, for: .navigationBar)
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Button { ui.showSettings = true } label: { KitIcon(name: "calendar", side: 22) }
                    .accessibilityLabel(tr("cal_calendars"))
                    .accessibilityIdentifier("cal-calendars")
            }
            ToolbarItemGroup(placement: .topBarTrailing) {
                Button { ui.searching = true } label: { KitIcon(name: "search", side: 22) }
                    .accessibilityLabel(tr("cal_find_event"))
                    .accessibilityIdentifier("cal-search")
                Button { ui.newEvent() } label: { KitIcon(name: "plus", side: 22) }
                    .accessibilityLabel(tr("cal_new_event"))
                    .accessibilityIdentifier("cal-new")
            }
        }
        .navigationDestination(item: $ui.detail) { inst in
            CalEventCard(instance: inst)
                .environmentObject(store)
                .environmentObject(ui)
        }
    }

    /// ‹ Today › and the Day / Month switch.
    private var header: some View {
        HStack(spacing: 4) {
            IconButton(symbol: "prev", label: tr("mob_previous"), identifier: "cal-prev", side: 18, size: 40) { withAnimation { ui.shift(-1) } }
                .flipsForRightToLeftLayoutDirection(true)
            Button(tr("cal_today")) { withAnimation { ui.goToday() } }
                .font(.body.weight(.medium))
                .foregroundStyle(Theme.accentText)
                .padding(.horizontal, 6)
                .frame(minHeight: 40)
                .accessibilityIdentifier("cal-today")
            IconButton(symbol: "next", label: tr("mob_next"), identifier: "cal-next", side: 18, size: 40) { withAnimation { ui.shift(1) } }
                .flipsForRightToLeftLayoutDirection(true)
            Spacer(minLength: 8)
            KitSegments(items: [(CalDisplayMode.day, tr("cal_day")), (CalDisplayMode.month, tr("cal_month"))],
                        selection: Binding(get: { ui.mode == .day ? CalDisplayMode.day : .month },
                                           set: { m in ui.mode = m; if m == .day { ui.anchorDate = ui.selectedDay } else { ui.anchorDate = ui.selectedDay } }),
                        identifier: "cal-mode", segmentIdentifiers: ["cal-mode-day", "cal-mode-month"])
                .frame(maxWidth: 180)
        }
        .padding(.horizontal, 8)
        .padding(.vertical, 4)
    }
}

/// A horizontal swipe moves to the previous or next page (mirrored in right-to-left languages).
struct CalSwipe: ViewModifier {
    let action: (Int) -> Void
    @Environment(\.layoutDirection) private var direction

    func body(content: Content) -> some View {
        content.simultaneousGesture(
            DragGesture(minimumDistance: 24).onEnded { v in
                let dx = v.translation.width, dy = v.translation.height
                guard abs(dx) > 60, abs(dx) > abs(dy) * 1.5 else { return }
                let forward = (dx < 0) != (direction == .rightToLeft)
                withAnimation(.easeInOut(duration: 0.2)) { action(forward ? 1 : -1) }
            }
        )
    }
}

extension View {
    func calSwipe(_ action: @escaping (Int) -> Void) -> some View { modifier(CalSwipe(action: action)) }
}

// MARK: - Month + day list

private struct CalPhoneMonth: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    @Environment(\.dynamicTypeSize) private var typeSize

    private var cal: Calendar { CalFmt.calendar }

    var body: some View {
        VStack(spacing: 0) {
            HStack(spacing: 0) {
                ForEach(CalFmt.weekdaySymbols(\.veryShortStandaloneWeekdaySymbols).indices, id: \.self) { i in
                    Text(CalFmt.weekdaySymbols(\.veryShortStandaloneWeekdaySymbols)[i])
                        .font(.caption2.weight(.medium))
                        .foregroundStyle(i > 4 ? Theme.dim : Theme.sub)
                        .frame(maxWidth: .infinity)
                }
            }
            .padding(.horizontal, 8)
            .padding(.bottom, 4)
            .accessibilityHidden(true)
            grid
                .padding(.horizontal, 8)
                .calSwipe { ui.shift($0) }
            Divider()
            dayList
        }
    }

    private var grid: some View {
        let days = CalFmt.monthGrid(ui.anchorDate, alwaysSixWeeks: false)
        let rows = days.count / 7
        let cellHeight: CGFloat = typeSize > .xLarge ? 54 : 46
        return VStack(spacing: 0) {
            ForEach(0..<rows, id: \.self) { r in
                HStack(spacing: 0) {
                    ForEach(0..<7, id: \.self) { c in cell(days[r * 7 + c], height: cellHeight) }
                }
                .overlay(alignment: .top) { Rectangle().fill(Theme.line.opacity(0.5)).frame(height: 0.5) }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cal-month-grid")
    }

    private func cell(_ day: Date, height: CGFloat) -> some View {
        let inMonth = cal.isDate(day, equalTo: ui.anchorDate, toGranularity: .month)
        let selected = cal.isDate(day, inSameDayAs: ui.selectedDay)
        let list = store.instances(on: day)
        return Button {
            withAnimation(.easeInOut(duration: 0.15)) {
                ui.selectedDay = day
                if !inMonth { ui.anchorDate = day }
            }
        } label: {
            VStack(spacing: 2) {
                CalDayNumber(day: day, selected: selected, dim: !inMonth, side: 30, font: .callout)
                HStack(spacing: 2) {
                    ForEach(Array(Set(list.map(\.event.calendarName))).sorted().prefix(3), id: \.self) { name in
                        Circle().fill(CalStore.color(for: name)).frame(width: 5, height: 5)
                    }
                }
                .frame(height: 5)
            }
            .frame(maxWidth: .infinity, minHeight: height)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM") + (list.isEmpty ? "" : ", " + tr("cal_n_events", list.count)))
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier("cal-day-\(CalFmt.dayKey(day))")
    }

    private var dayList: some View {
        let items = store.instances(on: ui.selectedDay)
        return ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                Text(CalFmt.dayTitle(ui.selectedDay))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(cal.isDateInToday(ui.selectedDay) ? Theme.accentText : Theme.sub)
                    .padding(.horizontal, 16)
                    .padding(.top, 12)
                    .padding(.bottom, 6)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("cal-day-title")
                if items.isEmpty {
                    VStack(alignment: .leading, spacing: 8) {
                        Text(tr("cal_no_events")).font(.body).foregroundStyle(Theme.sub)
                        Button(tr("cal_add_event")) { ui.newEvent() }
                            .font(.body.weight(.medium))
                            .foregroundStyle(Theme.accentText)
                            .accessibilityIdentifier("cal-empty-add")
                    }
                    .padding(.horizontal, 16)
                    .padding(.vertical, 8)
                } else {
                    ForEach(items) { inst in
                        CalEventRow(inst: inst) { ui.detail = inst }
                        Divider().padding(.leading, 30)
                    }
                }
            }
            .padding(.bottom, CalInsets.quickAdd)
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cal-day-list")
    }
}

/// An event in a list: calendar colour bar, title, time, place or COM42, and Join for calls.
struct CalEventRow: View {
    let inst: CalInstance
    var showsDay = false
    let open: () -> Void

    var body: some View {
        let color = CalStore.color(for: inst.event.calendarName)
        HStack(spacing: 12) {
            Button(action: open) {
                HStack(spacing: 12) {
                    RoundedRectangle(cornerRadius: 2, style: .continuous).fill(color).frame(width: 4).padding(.vertical, 2)
                    VStack(alignment: .leading, spacing: 2) {
                        Text(inst.event.title.isEmpty ? tr("cal_no_title") : inst.event.title)
                            .font(.body.weight(.medium))
                            .foregroundStyle(Theme.text)
                            .lineLimit(2)
                        Text(subtitle).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1)
                    }
                    Spacer(minLength: 0)
                }
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .combine)
            .accessibilityIdentifier("cal-event-\(inst.event.id)")
            if inst.event.hasCall {
                Button { CalCall.join(inst.event.callURL) } label: {
                    KitIcon(name: "video", side: 20)
                        .foregroundStyle(.white)
                        .frame(width: 44, height: 36)
                        .background(Color.indigo, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("cal_join"))
                .accessibilityIdentifier("cal-row-join-\(inst.event.id)")
            }
        }
        .padding(.horizontal, 16)
        .padding(.vertical, 10)
        .frame(minHeight: 56)
    }

    private var subtitle: String {
        var parts: [String] = []
        if showsDay { parts.append(CalFmt.string(inst.start, "EEEdMMMyyyy")) }
        parts.append(CalFmt.when(inst))
        if inst.event.hasCall { parts.append("COM42") } else if !inst.event.location.isEmpty { parts.append(inst.event.location) }
        return parts.joined(separator: " · ")
    }
}

// MARK: - Day: week strip + timeline

private struct CalPhoneDay: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI

    private var cal: Calendar { CalFmt.calendar }

    var body: some View {
        VStack(spacing: 0) {
            weekStrip
                .calSwipe { d in
                    if let n = cal.date(byAdding: .day, value: 7 * d, to: ui.selectedDay) { ui.select(n) }
                }
            Text(CalFmt.longDay(ui.selectedDay))
                .font(.subheadline.weight(.semibold))
                .foregroundStyle(cal.isDateInToday(ui.selectedDay) ? Theme.accentText : Theme.text)
                .frame(maxWidth: .infinity)
                .padding(.vertical, 6)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("cal-day-title")
            CalTimeline(days: [cal.startOfDay(for: ui.selectedDay)], compact: true, showsHeader: false)
                .calSwipe { d in if let n = cal.date(byAdding: .day, value: d, to: ui.selectedDay) { ui.select(n) } }
        }
    }

    private var weekStrip: some View {
        HStack(spacing: 0) {
            ForEach(CalFmt.weekDays(ui.selectedDay), id: \.self) { day in
                let selected = cal.isDate(day, inSameDayAs: ui.selectedDay)
                let has = !store.instances(on: day).isEmpty
                Button { withAnimation(.easeInOut(duration: 0.15)) { ui.select(day) } } label: {
                    VStack(spacing: 3) {
                        Text(CalFmt.string(day, "EEEEE"))
                            .font(.caption2.weight(.medium))
                            .foregroundStyle(Theme.sub)
                        CalDayNumber(day: day, selected: selected, side: 32, font: .callout)
                        Circle().fill(has ? Theme.sub : Color.clear).frame(width: 4, height: 4)
                    }
                    .frame(maxWidth: .infinity, minHeight: 56)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM"))
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("cal-week-\(CalFmt.dayKey(day))")
            }
        }
        .padding(.horizontal, 8)
    }
}

// MARK: - Search results

struct CalSearchResults: View {
    var compact: Bool
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI

    var body: some View {
        let results = store.search(ui.searchText)
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 0) {
                if ui.searchText.trimmingCharacters(in: .whitespaces).isEmpty {
                    EmptyView()
                } else if results.isEmpty {
                    Text(tr("cal_no_results"))
                        .font(.body).foregroundStyle(Theme.sub)
                        .frame(maxWidth: .infinity)
                        .padding(.top, 40)
                } else {
                    // The found events as one .ics file (a selection to send or move to another calendar).
                    Button {
                        var seen = Set<String>()
                        let list = results.map(\.event).filter { seen.insert($0.id).inserted }
                        ui.exportURL = store.exportFile(list, name: "CAL42.ics")
                    } label: {
                        Label { Text(tr("cal_share_found")) } icon: { KitIcon(name: "share", side: 18) }
                            .font(.subheadline.weight(.medium))
                            .foregroundStyle(Theme.accentText)
                            .padding(.horizontal, 16).padding(.vertical, 10)
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("cal-search-share")
                    ForEach(results) { inst in
                        CalEventRow(inst: inst, showsDay: true) {
                            ui.select(inst.start)
                            if compact { ui.detail = inst } else { ui.searchText = ""; ui.searching = false; ui.popoverKey = nil }
                        }
                        Divider().padding(.leading, 30)
                    }
                }
            }
            .padding(.bottom, 24)
        }
        .scrollDismissesKeyboard(.immediately)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("cal-search-results")
    }
}
