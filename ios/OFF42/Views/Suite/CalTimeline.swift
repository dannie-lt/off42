import SwiftUI

/// The 24-hour day/week grid (the Mac's timeline): hour lines without a frame, events as tinted blocks with a
/// coloured edge, overlapping events side by side, the current time as an accent line. All-day events sit in a row
/// above the hours. Long press (or double tap) on an hour adds an event there.
struct CalTimeline: View {
    let days: [Date]
    /// iPhone: the detail is pushed instead of a popover, and the day header is the week strip above.
    var compact = false
    var showsHeader = true
    var bottomInset: CGFloat = CalInsets.quickAdd

    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    @Environment(\.dynamicTypeSize) private var typeSize
    @State private var now = Date()

    private var hourHeight: CGFloat { (compact ? 52 : 60) * (typeSize > .xLarge ? 1.25 : 1) }
    private var gutter: CGFloat { typeSize > .xLarge ? 64 : 52 }
    private let topInset: CGFloat = 12
    private var cal: Calendar { CalFmt.calendar }
    private let timer = Timer.publish(every: 30, on: .main, in: .common).autoconnect()

    var body: some View {
        VStack(spacing: 0) {
            if showsHeader {
                HStack(spacing: 0) {
                    Color.clear.frame(width: gutter)
                    ForEach(days, id: \.self) { day in dayHeader(day) }
                }
                .frame(height: 44)
            }
            allDayRow
            Divider()
            ScrollViewReader { proxy in
                ScrollView {
                    ZStack(alignment: .topLeading) {
                        hourLines
                        HStack(spacing: 0) {
                            Color.clear.frame(width: gutter)
                            ForEach(days, id: \.self) { day in dayColumn(day) }
                        }
                        nowLabel
                    }
                    .frame(height: hourHeight * 24)
                    .padding(.top, topInset)
                    .background(alignment: .topLeading) {
                        VStack(spacing: 0) {
                            ForEach(0..<24, id: \.self) { hr in Color.clear.frame(height: hourHeight).id("cal-hour-\(hr)") }
                        }
                    }
                    .padding(.bottom, bottomInset)
                }
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("cal-timeline")
                .onAppear { scrollToMorning(proxy) }
                .onChange(of: days.first) { _, _ in scrollToMorning(proxy) }
            }
        }
        .onReceive(timer) { now = $0 }
    }

    private func scrollToMorning(_ proxy: ScrollViewProxy) {
        // Today in waking hours: the current time; otherwise the first event, or 8:00.
        let first = days.flatMap { store.instances(on: $0, query: ui.searchText) }.filter { !$0.event.allDay }
            .map { cal.component(.hour, from: $0.start) }.min()
        let hour = cal.component(.hour, from: Date())
        let target = days.contains { cal.isDateInToday($0) } && (7...22).contains(hour) ? hour - 2 : min(first ?? 8, 8) - 1
        let h = max(0, min(16, target))
        proxy.scrollTo("cal-hour-\(h)", anchor: .top)
    }

    private var hourLines: some View {
        VStack(spacing: 0) {
            ForEach(0..<24, id: \.self) { hr in
                HStack(alignment: .top, spacing: 0) {
                    Text(hr == 0 ? "" : hourLabel(hr))
                        .font(.caption2)
                        .monospacedDigit()
                        .foregroundStyle(Theme.sub)
                        .lineLimit(1)
                        .minimumScaleFactor(0.7)
                        .frame(width: gutter - 8, alignment: .trailing)
                        .padding(.trailing, 8)
                        .offset(y: -7)
                    Rectangle().fill(Theme.line.opacity(0.6)).frame(height: 0.5)
                }
                .frame(height: hourHeight, alignment: .top)
            }
        }
        .accessibilityHidden(true)
    }

    private func hourLabel(_ hr: Int) -> String {
        CalFmt.string(cal.date(bySettingHour: hr, minute: 0, second: 0, of: Date()) ?? Date(), "j")
    }

    private func dayHeader(_ day: Date) -> some View {
        let isToday = cal.isDateInToday(day)
        let weekend = (cal.component(.weekday, from: day) + 5) % 7 > 4
        return HStack(spacing: 6) {
            Text(CalFmt.string(day, "EEE"))
                .foregroundStyle(isToday ? Theme.accentText : (weekend ? Theme.sub : Theme.text.opacity(0.8)))
            Text(CalFmt.string(day, "d"))
                .fontWeight(.semibold)
                .monospacedDigit()
                .foregroundStyle(isToday ? Color.white : (weekend ? Theme.sub : Theme.text))
                .frame(minWidth: 28, minHeight: 28)
                .background(isToday ? Theme.accent : Color.clear, in: Circle())
        }
        .font(.subheadline)
        .lineLimit(1)
        .minimumScaleFactor(0.7)
        .frame(maxWidth: .infinity)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { ui.select(day); ui.mode = .day }
        .onTapGesture { ui.selectedDay = day }
        .accessibilityElement(children: .combine)
        .accessibilityLabel(CalFmt.string(day, "EEEEdMMMM"))
        .accessibilityAddTraits(.isButton)
        .accessibilityHint(tr("cal_open_day_hint"))
    }

    /// All-day events of each day in a row above the hours (only when there are any).
    @ViewBuilder private var allDayRow: some View {
        let perDay = days.map { day in store.instances(on: day, query: ui.searchText).filter(\.event.allDay) }
        if perDay.contains(where: { !$0.isEmpty }) {
            HStack(alignment: .top, spacing: 0) {
                Text(tr("cal_all_day"))
                    .font(.caption2)
                    .foregroundStyle(Theme.sub)
                    .lineLimit(2)
                    .minimumScaleFactor(0.7)
                    .multilineTextAlignment(.trailing)
                    .frame(width: gutter - 8, alignment: .trailing)
                    .padding(.trailing, 8)
                    .padding(.top, 4)
                ForEach(Array(days.enumerated()), id: \.offset) { i, _ in
                    VStack(spacing: 2) {
                        ForEach(perDay[i].prefix(3)) { inst in
                            CalEventBlock(inst: inst, compact: compact, allDay: true)
                                .frame(height: 24)
                        }
                        if perDay[i].count > 3 {
                            Text(tr("cal_n_more", perDay[i].count - 3)).font(.caption2).foregroundStyle(Theme.sub)
                        }
                    }
                    .padding(.horizontal, 2)
                    .frame(maxWidth: .infinity, alignment: .top)
                }
            }
            .padding(.vertical, 4)
        }
    }

    private func dayColumn(_ day: Date) -> some View {
        let isToday = cal.isDateInToday(day)
        let items = CalLayout.lanes(store.instances(on: day, query: ui.searchText).filter { !$0.event.allDay })
        return ZStack(alignment: .topLeading) {
            (isToday && days.count > 1 ? Theme.accent.opacity(0.04) : Color.clear)
            VStack(spacing: 0) {
                ForEach(0..<24, id: \.self) { hr in
                    Color.clear
                        .frame(height: hourHeight)
                        .contentShape(Rectangle())
                        .onTapGesture(count: 2) { ui.newEvent(on: day, hour: hr) }
                        .onLongPressGesture(minimumDuration: 0.45) { ui.newEvent(on: day, hour: hr) }
                        .onTapGesture { ui.selectedDay = day; ui.popoverKey = nil }
                        .accessibilityHidden(true)
                }
            }
            GeometryReader { geo in
                ZStack(alignment: .topLeading) {
                    ForEach(items, id: \.inst.id) { item in
                        let w = geo.size.width / CGFloat(item.lanes)
                        let y = minutes(max(item.inst.start, cal.startOfDay(for: day)), day) / 60 * hourHeight
                        let endY = min(24 * 60, minutes(item.inst.end, day)) / 60 * hourHeight
                        let h = max(26, endY - y - 2)
                        CalEventBlock(inst: item.inst, compact: compact)
                            .frame(width: max(10, w - 4), height: h)
                            .padding(.leading, CGFloat(item.lane) * w + 2)
                            .padding(.top, y + 1)
                    }
                }
            }
            if isToday { nowLine }
        }
        .frame(maxWidth: .infinity)
        .overlay(alignment: .leading) {
            if days.count > 1 { Rectangle().fill(Theme.line.opacity(0.6)).frame(width: 0.5) }
        }
    }

    private func minutes(_ d: Date, _ day: Date) -> CGFloat {
        CGFloat(max(0, d.timeIntervalSince(cal.startOfDay(for: day)) / 60))
    }

    private var nowY: CGFloat { minutes(now, now) / 60 * hourHeight }

    private var nowLine: some View {
        ZStack(alignment: .leading) {
            Rectangle().fill(Theme.accent).frame(height: 2)
            Circle().fill(Theme.accent).frame(width: 10, height: 10).offset(x: -5)
        }
        .offset(y: nowY - 1)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    @ViewBuilder private var nowLabel: some View {
        if days.contains(where: { cal.isDateInToday($0) }) {
            Text(CalFmt.time(now))
                .font(.caption2.weight(.semibold))
                .monospacedDigit()
                .foregroundStyle(Theme.accentText)
                .lineLimit(1)
                .fixedSize()
                .padding(.horizontal, 3)
                .background(Theme.background)
                .frame(width: gutter - 4, alignment: .trailing)
                .offset(y: nowY - 8)
                .accessibilityLabel(tr("cal_now"))
        }
    }
}

/// An event in the grid: tinted block with a coloured edge; solid while its card is open. On iPad the card is a
/// popover next to the block (the Mac's event card); on iPhone the detail is pushed.
struct CalEventBlock: View {
    let inst: CalInstance
    var compact = false
    var allDay = false
    @EnvironmentObject var ui: CalUI
    @EnvironmentObject var store: CalStore

    var body: some View {
        let color = CalStore.color(for: inst.event.calendarName)
        let selected = ui.popoverKey == inst.id
        let long = inst.end.timeIntervalSince(inst.start) >= 45 * 60 && !allDay
        Button { ui.open(inst, compact: compact) } label: {
            VStack(alignment: .leading, spacing: 1) {
                HStack(spacing: 4) {
                    if inst.event.hasCall && !long { KitIcon(name: "video", side: 12) }
                    Text(inst.event.title.isEmpty ? tr("cal_no_title") : inst.event.title)
                        .font(.caption.weight(.semibold))
                        .lineLimit(long ? 2 : 1)
                }
                if long {
                    Text(subtitle).font(.caption2).opacity(0.85).lineLimit(1)
                }
            }
            .foregroundStyle(selected ? Color.white : color)
            .padding(.leading, 7)
            .padding(.trailing, 4)
            .padding(.vertical, allDay ? 2 : 4)
            .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: allDay ? .leading : .topLeading)
            .background(selected ? color : color.opacity(0.15))
            .overlay(alignment: .leading) { Rectangle().fill(color).frame(width: 3) }
            .clipShape(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .popover(isPresented: Binding(get: { !compact && ui.popoverKey == inst.id },
                                      set: { if !$0 && ui.popoverKey == inst.id { ui.popoverKey = nil } })) {
            CalEventCard(instance: inst, inPopover: true)
                .environmentObject(store)
                .environmentObject(ui)
                .frame(width: 340)
        }
        .accessibilityLabel("\(inst.event.title), \(CalFmt.string(inst.start, "EEEEdMMMM")), \(CalFmt.when(inst))")
        .accessibilityIdentifier("cal-event-\(inst.event.id)")
    }

    private var subtitle: String {
        var s = CalFmt.time(inst.start)
        if inst.event.hasCall { s += " · COM42" } else if !inst.event.location.isEmpty { s += " · " + inst.event.location }
        return s
    }
}
