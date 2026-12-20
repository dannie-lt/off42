import SwiftUI
import UniformTypeIdentifiers

// CAL42 for iPhone and iPad (Apple design system, as the Mac app in Sources/CAL42).
// iPhone: a month with the selected day's list, or a day timeline with its week strip (Apple Calendar's layout).
// iPad: a split view — mini month and calendars in the sidebar; day, week, month and year in the detail, the
// natural-language quick add floating at the bottom, event cards as popovers next to the event.

enum CalDisplayMode: Int, CaseIterable, Hashable {
    case day = 1, week, month, year

    var title: String {
        switch self {
        case .day: return tr("cal_day")
        case .week: return tr("cal_week")
        case .month: return tr("cal_month")
        case .year: return tr("cal_year")
        }
    }
}

/// An event being edited in the sheet (`isNew`: Cancel discards it).
struct CalEditRequest: Identifiable {
    var event: CalEvent
    var isNew: Bool
    var id: String { event.id }
}

/// The screen state shared by the iPhone and iPad layouts.
@MainActor
final class CalUI: ObservableObject {
    @Published var mode: CalDisplayMode
    @Published var anchorDate = Date()
    @Published var selectedDay = Date()
    @Published var searchText = ""
    @Published var searching = false
    @Published var quickText = ""
    /// The open event card (iPad popover): "<event id>@<occurrence start>".
    @Published var popoverKey: String? = nil
    /// The event detail pushed on iPhone.
    @Published var detail: CalInstance? = nil
    @Published var editing: CalEditRequest? = nil
    @Published var showSettings = false
    @Published var importing = false
    @Published var exportURL: URL? = nil
    @Published var toast: String? = nil
    @Published var focusQuickAdd = false
    @Published var focusSearch = false
    var undoToast = false

    init(mode: CalDisplayMode = .month) { self.mode = mode }

    private var cal: Calendar { CalFmt.calendar }

    func goToday() { anchorDate = Date(); selectedDay = Date() }

    func select(_ day: Date) { selectedDay = day; anchorDate = day }

    func shift(_ delta: Int) {
        let comp: Calendar.Component
        switch mode {
        case .day: comp = .day
        case .week: comp = .weekOfYear
        case .month: comp = .month
        case .year: comp = .year
        }
        guard let d = cal.date(byAdding: comp, value: delta, to: anchorDate) else { return }
        anchorDate = d
        // Months keep the selected day of the month when it exists (31 → 30).
        selectedDay = mode == .month || mode == .year ? (cal.date(byAdding: comp, value: delta, to: selectedDay) ?? d) : d
    }

    /// A one-hour event on a day (the next full hour today, 10:00 on other days), opened in the editor.
    func newEvent(on day: Date? = nil, hour: Int? = nil, allDay: Bool = false) {
        let base = cal.startOfDay(for: day ?? selectedDay)
        let h = hour ?? (cal.isDateInToday(base) ? min(23, cal.component(.hour, from: Date()) + 1) : 10)
        let start = allDay ? base : (cal.date(bySettingHour: h, minute: 0, second: 0, of: base) ?? base)
        let end = allDay ? (cal.date(byAdding: .day, value: 1, to: base) ?? base) : start.addingTimeInterval(3600)
        let target = CalStore.shared.newEventCalendar
        let ev = CalEvent(id: UUID().uuidString, title: "", startDate: start, endDate: end, calendarName: target.name,
                          allDay: allDay, systemCalendarID: target.systemID)
        popoverKey = nil
        editing = CalEditRequest(event: ev, isNew: true)
    }

    func edit(_ ev: CalEvent) {
        popoverKey = nil
        // A sheet cannot open while a popover is closing.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.35) { self.editing = CalEditRequest(event: ev, isNew: false) }
    }

    /// Return in the quick-add field: the phrase becomes an event, shown where it landed.
    @discardableResult
    func commitQuickAdd(store: CalStore) -> CalEvent? {
        guard let r = CalQuickAddParser.parse(quickText) else { return nil }
        let target = store.newEventCalendar
        let ev = CalEvent(id: UUID().uuidString, title: r.title, startDate: r.start, endDate: r.end, calendarName: target.name,
                          systemCalendarID: target.systemID)
        let stored = store.upsert(ev, actionName: tr("cal_new_event_action"))
        quickText = ""
        select(r.start)
        if mode == .year { mode = .week }
        toast = tr("cal_added_toast", ev.title + " · " + CalFmt.dayAndRange(r.start, r.end))
        return stored
    }

    func open(_ inst: CalInstance, compact: Bool) {
        if compact { detail = inst } else { popoverKey = inst.id }
    }

    /// Shown once the detail page has gone back: a toast set during the pop (after a sheet was shown over that
    /// page) can be dropped by the navigation stack.
    func deleted(_ title: String) {
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.45) {
            self.undoToast = true
            self.toast = tr("cal_deleted_toast", title)
        }
    }
}

/// CAL42's root: the iPhone stack or the iPad split view. In the single-app edition it owns navigation; inside the
/// combined OFF42 app (sections sidebar and stack around it) it uses the stack it is in.
struct CalRoot: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var width
    @Environment(\.undoManager) private var undoManager
    @StateObject private var store = CalStore.shared
    @StateObject private var ui = CalUI()

    private var standalone: Bool { model.sections.count == 1 }

    var body: some View {
        Group {
            if width == .regular {
                CalTabletView(standalone: standalone)
            } else if standalone {
                NavigationStack { CalPhoneView() }
            } else {
                CalPhoneView()
            }
        }
        .onAppear { store.undoManager = undoManager }
        .onChange(of: undoManager) { _, new in store.undoManager = new }
        .onChange(of: width) { _, new in
            // iPhone shows day and month; a Split View narrowing from week/year keeps the closest one.
            if new != .regular && (ui.mode == .week || ui.mode == .year) { ui.mode = ui.mode == .week ? .day : .month }
            if new == .regular, let d = ui.detail { ui.detail = nil; ui.popoverKey = d.id }
        }
        .onAppear { if width == .regular && ui.mode == .month { ui.mode = .week } }
        .sheet(item: $ui.editing) { req in
            CalEventEditor(request: req)
                .environmentObject(store)
                .environmentObject(ui)
        }
        .sheet(isPresented: $ui.showSettings) {
            CalSettingsView()
                .environmentObject(store)
                .environmentObject(ui)
        }
        .fileImporter(isPresented: $ui.importing, allowedContentTypes: CalFiles.importTypes, allowsMultipleSelection: true) { result in
            if case let .success(urls) = result { urls.forEach { store.importICS($0) }; ui.toast = store.syncStatus }
        }
        .sheet(item: Binding(get: { ui.exportURL.map(CalShareItem.init) }, set: { if $0 == nil { ui.exportURL = nil } })) { item in
            CalShareSheet(url: item.url).presentationDetents([.medium, .large])
        }
        .overlay(alignment: .top) { CalToastOverlay() }
        // .ics files dropped from Files or another app (iPad drag and drop).
        .onDrop(of: [CalFiles.icsType, .calendarEvent, .fileURL], isTargeted: nil) { providers in
            CalFiles.load(providers) { text in
                store.importICS(text: text)
                ui.toast = store.syncStatus
            }
            return !providers.isEmpty
        }
        .background { CalShortcuts() }
        // webcal:// links and .ics files opened with the app: routed here by AppModel.open(url:).
        .onAppear { if let url = model.takeIncoming(for: .calendar) { handle(url) } }
        .onChange(of: model.suiteIncoming) { _, _ in if let url = model.takeIncoming(for: .calendar) { handle(url) } }
        .environmentObject(store)
        .environmentObject(ui)
    }

    /// `webcal://` links subscribe; `.ics` files are imported.
    private func handle(_ url: URL) {
        let scheme = url.scheme?.lowercased() ?? ""
        if scheme == "webcal" || scheme == "webcals" {
            store.subscribeICSURL(url.absoluteString)
            ui.toast = tr("cal_subscribed_toast", url.host ?? url.absoluteString)
        } else if url.isFileURL, url.pathExtension.lowercased() == "ics" {
            store.importICS(url)
            ui.toast = store.syncStatus
        }
    }
}

/// iPad keyboard commands, as on the Mac: ⌘N, ⌥⌘N, ⌘T, ⌘1–4, ⌘← ⌘→, ⌘F, ⌘O, ⇧⌘E, ⌘,.
private struct CalShortcuts: View {
    @EnvironmentObject var ui: CalUI
    @EnvironmentObject var store: CalStore
    @Environment(\.horizontalSizeClass) private var width

    var body: some View {
        ZStack {
            Button(tr("cal_new_event")) { ui.newEvent() }.keyboardShortcut("n", modifiers: .command)
            Button(tr("cal_quick_add")) { ui.focusQuickAdd = true }.keyboardShortcut("n", modifiers: [.command, .option])
            Button(tr("cal_today")) { ui.goToday() }.keyboardShortcut("t", modifiers: .command)
            Button(tr("mob_previous")) { ui.shift(-1) }.keyboardShortcut(.leftArrow, modifiers: .command)
            Button(tr("mob_next")) { ui.shift(1) }.keyboardShortcut(.rightArrow, modifiers: .command)
            Button(tr("cal_find_event")) { ui.searching = true; ui.focusSearch = true }.keyboardShortcut("f", modifiers: .command)
            Button(tr("cal_import_ics")) { ui.importing = true }.keyboardShortcut("o", modifiers: .command)
            Button(tr("cal_export_ics")) { ui.exportURL = store.exportFile() }.keyboardShortcut("e", modifiers: [.command, .shift])
            Button(tr("cal_calendars")) { ui.showSettings = true }.keyboardShortcut(",", modifiers: .command)
            ForEach(CalDisplayMode.allCases, id: \.self) { m in
                Button(m.title) { if width == .regular || m == .day || m == .month { ui.mode = m } }
                    .keyboardShortcut(KeyEquivalent(Character("\(m.rawValue)")), modifiers: .command)
            }
        }
        .opacity(0)
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
    }
}

private struct CalShareItem: Identifiable {
    let url: URL
    var id: String { url.path }
}

/// The system share sheet for an exported `.ics` (Save to Files, AirDrop, Mail…).
struct CalShareSheet: UIViewControllerRepresentable {
    let url: URL
    func makeUIViewController(context: Context) -> UIActivityViewController {
        UIActivityViewController(activityItems: [url], applicationActivities: nil)
    }
    func updateUIViewController(_ vc: UIActivityViewController, context: Context) {}
}

enum CalFiles {
    static var importTypes: [UTType] {
        [UTType(filenameExtension: "ics"), UTType("public.calendar-event"), .plainText].compactMap { $0 }
    }

    static let icsType = UTType(filenameExtension: "ics") ?? .calendarEvent

    /// Reads dropped items: `.ics` data, or a file URL ending in `.ics`; calls `done` on the main actor per file.
    static func load(_ providers: [NSItemProvider], done: @escaping @MainActor (String) -> Void) {
        func deliver(_ data: Data?) {
            guard let data, let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1),
                  text.contains("BEGIN:VCALENDAR") else { return }
            Task { @MainActor in done(text) }
        }
        for p in providers {
            if let type = [icsType, UTType.calendarEvent].first(where: { p.hasItemConformingToTypeIdentifier($0.identifier) }) {
                p.loadDataRepresentation(forTypeIdentifier: type.identifier) { data, _ in deliver(data) }
            } else if p.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                _ = p.loadObject(ofClass: URL.self) { url, _ in
                    guard let url, url.pathExtension.lowercased() == "ics" else { return }
                    let access = url.startAccessingSecurityScopedResource()
                    defer { if access { url.stopAccessingSecurityScopedResource() } }
                    deliver(try? Data(contentsOf: url))
                }
            }
        }
    }
}

/// Short confirmations (added, deleted with Undo, imported) as a card at the top.
private struct CalToastOverlay: View {
    @EnvironmentObject var ui: CalUI
    @EnvironmentObject var store: CalStore

    var body: some View {
        if let text = ui.toast {
            KitToast(text: text, action: ui.undoToast ? tr("cal_undo") : nil, identifier: "cal-toast") {
                store.undoManager?.undo()
                ui.toast = nil
                ui.undoToast = false
            }
            .frame(maxWidth: 520)
            .padding(.top, 8)
            .transition(.move(edge: .top).combined(with: .opacity))
            .task(id: text) {
                try? await Task.sleep(for: .seconds(ui.undoToast ? 6 : 3))
                if ui.toast == text { withAnimation { ui.toast = nil; ui.undoToast = false } }
            }
        }
    }
}

// MARK: - Shared small pieces

/// A calendar's colour dot (filled when shown).
struct CalDot: View {
    let color: Color
    var on = true
    var side: CGFloat = 12

    var body: some View {
        Circle()
            .fill(on ? color : Color.clear)
            .overlay(Circle().strokeBorder(on ? color : Theme.sub, lineWidth: 1.5))
            .frame(width: side, height: side)
    }
}

/// Day number in a circle: today in the accent, the selected day in the label colour (Apple Calendar).
struct CalDayNumber: View {
    let day: Date
    var selected = false
    var dim = false
    var side: CGFloat = 32
    var font: Font = .body

    var body: some View {
        let cal = CalFmt.calendar
        let isToday = cal.isDateInToday(day)
        let fill: Color = selected ? (isToday ? Theme.accent : Theme.text) : .clear
        let text: Color = selected ? Color(uiColor: .systemBackground) : (isToday ? Theme.accentText : (dim ? Theme.dim : Theme.text))
        Text(CalFmt.string(day, "d"))
            .font(font.weight(isToday || selected ? .semibold : .regular))
            .monospacedDigit()
            .foregroundStyle(text)
            .frame(width: side, height: side)
            .background(fill, in: Circle())
    }
}

/// Participants' initials in overlapping circles.
struct CalAvatars: View {
    let people: [String]
    var side: CGFloat = 28

    var body: some View {
        HStack(spacing: 0) {
            ForEach(Array(people.prefix(5).enumerated()), id: \.offset) { i, a in
                Text(CalContacts.initials(a))
                    .font(.caption2.weight(.semibold))
                    .foregroundStyle(.white)
                    .frame(width: side, height: side)
                    .background(CalContacts.avatarColor(a), in: Circle())
                    .overlay(Circle().strokeBorder(Color(uiColor: .systemBackground), lineWidth: 2))
                    .padding(.leading, i == 0 ? 0 : -8)
            }
        }
        .accessibilityHidden(true)
    }
}

/// The floating quick add (the Mac's bar): a phrase becomes an event; what was understood shows before saving.
struct CalQuickAddBar: View {
    @EnvironmentObject var ui: CalUI
    @EnvironmentObject var store: CalStore
    @FocusState private var focused: Bool
    var maxWidth: CGFloat = 540

    var body: some View {
        let parsed = ui.quickText.trimmingCharacters(in: .whitespaces).isEmpty ? nil : CalQuickAddParser.parse(ui.quickText)
        let conflicts = parsed.map { store.conflicts(start: $0.start, end: $0.end) } ?? []
        VStack(spacing: 6) {
            if let p = parsed {
                HStack(spacing: 6) {
                    if let first = conflicts.first {
                        KitIcon(name: "warn", side: 15).foregroundStyle(.orange)
                        Text(conflicts.count == 1 ? tr("cal_overlaps", first.event.title)
                             : tr("cal_overlaps_more", first.event.title, conflicts.count - 1))
                            .foregroundStyle(.orange)
                    } else {
                        KitIcon(name: "calendar", side: 15).foregroundStyle(Theme.sub)
                        Text(tr("cal_understood", p.title + " · " + CalFmt.dayAndRange(p.start, p.end)))
                            .foregroundStyle(Theme.sub)
                    }
                }
                .font(.footnote)
                .lineLimit(1)
                .padding(.horizontal, 10)
                .padding(.vertical, 6)
                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.tagRadius + 2, style: .continuous))
                .accessibilityElement(children: .combine)
                .accessibilityIdentifier("cal-quick-understood")
            }
            HStack(spacing: 8) {
                TextField(tr("cal_quick_placeholder"), text: $ui.quickText)
                    .font(.body)
                    .focused($focused)
                    .submitLabel(.done)
                    .onSubmit { add() }
                    .accessibilityLabel(tr("cal_quick_add"))
                    .accessibilityIdentifier("cal-quick-field")
                Button(action: add) {
                    KitIcon(name: "plus", side: 18)
                        .foregroundStyle(.white)
                        .frame(width: 36, height: 36)
                        .background(Theme.accent.opacity(parsed == nil ? 0.45 : 1),
                                    in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                }
                .buttonStyle(.plain)
                .disabled(parsed == nil)
                .accessibilityLabel(tr("cal_add_event"))
                .accessibilityIdentifier("cal-quick-add")
            }
            .padding(.leading, 14)
            .padding(6)
            .frame(maxWidth: maxWidth)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).strokeBorder(Theme.line, lineWidth: 0.5))
            .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        }
        .padding(.horizontal, 12)
        .padding(.bottom, 8)
        .onChange(of: ui.focusQuickAdd) { _, on in if on { focused = true; ui.focusQuickAdd = false } }
    }

    private func add() {
        if ui.commitQuickAdd(store: store) != nil { focused = false }
    }
}

/// Room the floating quick add takes at the bottom (content scrolls above it).
enum CalInsets {
    static let quickAdd: CGFloat = 96
}
