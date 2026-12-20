import ContactsUI
import SwiftUI

// MARK: - Event card (iPad popover) and detail (iPhone page)

/// What, when, who and the call — the Mac's event card. In a popover (iPad) it is compact with a row of actions;
/// on iPhone it is a pushed page with Edit in the navigation bar.
struct CalEventCard: View {
    let instance: CalInstance
    var inPopover = false
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    @State private var confirmDelete = false

    private var event: CalEvent { store.event(instance.event.id) ?? instance.event }
    /// The occurrence shown; a single event follows its edited time.
    private var occurrence: CalInstance {
        event.repeatRule == .none ? CalInstance(event: event, start: event.startDate, end: event.endDate) : instance
    }
    private var color: Color { CalStore.color(for: event.calendarName) }

    var body: some View {
        if inPopover {
            VStack(alignment: .leading, spacing: 12) { content }
                .padding(16)
                .fixedSize(horizontal: false, vertical: true)
        } else {
            ScrollView {
                VStack(alignment: .leading, spacing: 16) { content }
                    .padding(.horizontal, 20)
                    .padding(.vertical, 12)
                    .frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(Theme.background)
            .navigationTitle(tr("cal_event_details"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .primaryAction) {
                    Button(tr("cal_edit")) { ui.edit(event) }
                        .accessibilityIdentifier("cal-edit")
                }
            }
        }
    }

    @ViewBuilder private var content: some View {
        HStack(alignment: .firstTextBaseline, spacing: 8) {
            Circle().fill(color).frame(width: 10, height: 10).accessibilityHidden(true)
            Text(event.title.isEmpty ? tr("cal_no_title") : event.title)
                .font(inPopover ? .headline : .title2.weight(.semibold))
                .fixedSize(horizontal: false, vertical: true)
                .accessibilityAddTraits(.isHeader)
                .accessibilityIdentifier("cal-detail-title")
        }
        VStack(alignment: .leading, spacing: 3) {
            Text(whenText).font(.subheadline)
            Text(detailText).font(.footnote).foregroundStyle(Theme.sub)
            if !event.location.isEmpty && event.location != "COM42" {
                Label { Text(event.location) } icon: { KitIcon(name: "map", side: 15) }
                    .font(.footnote).foregroundStyle(Theme.sub)
            }
        }
        .accessibilityElement(children: .combine)
        let overlaps = event.allDay ? [] : store.conflicts(start: occurrence.start, end: occurrence.end, excluding: event.id)
        if let o = overlaps.first {
            Label { Text(tr("cal_overlaps", o.event.title)) } icon: { KitIcon(name: "warn", side: 15) }
                .font(.footnote).foregroundStyle(.orange)
        }
        if !event.attendees.isEmpty { participants }
        if !event.notes.isEmpty {
            Text(event.notes).font(.footnote).foregroundStyle(Theme.sub)
                .lineLimit(inPopover ? 4 : nil)
                .textSelection(.enabled)
        }
        callButton
        actions
    }

    @ViewBuilder private var participants: some View {
        if inPopover {
            HStack(spacing: 6) {
                CalAvatars(people: event.attendees + [tr("cal_me")], side: 26)
                Text(tr("cal_n_participants", event.attendees.count + 1)).font(.footnote).foregroundStyle(Theme.sub)
            }
            .accessibilityElement(children: .combine)
            .accessibilityLabel(tr("cal_n_participants", event.attendees.count + 1) + ": " + event.attendees.joined(separator: ", "))
        } else {
            VStack(alignment: .leading, spacing: 8) {
                Text(tr("cal_n_participants", event.attendees.count + 1)).font(.footnote.weight(.semibold)).foregroundStyle(Theme.sub)
                ForEach(event.attendees, id: \.self) { a in
                    HStack(spacing: 10) {
                        CalAvatars(people: [a], side: 30)
                        let parts = CalContacts.split(a)
                        VStack(alignment: .leading, spacing: 1) {
                            Text(parts.name.isEmpty ? parts.email : parts.name).font(.subheadline)
                            if !parts.name.isEmpty && !parts.email.isEmpty {
                                Text(parts.email).font(.caption).foregroundStyle(Theme.sub)
                            }
                        }
                    }
                    .accessibilityElement(children: .combine)
                }
            }
        }
    }

    @ViewBuilder private var callButton: some View {
        if event.hasCall {
            Button { CalCall.join(event.callURL) } label: {
                Label { Text(tr("cal_join")).font(.body.weight(.semibold)) } icon: { KitIcon(name: "video", side: 20) }
                    .frame(maxWidth: .infinity, minHeight: 46)
                    .foregroundStyle(.white)
                    .background(Color.indigo, in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .keyboardShortcut(.defaultAction)
            .accessibilityIdentifier("cal-join")
            if !inPopover {
                Text(event.callURL).font(.caption).foregroundStyle(Theme.sub).textSelection(.enabled).lineLimit(1)
            }
        } else {
            Button { addCall() } label: {
                Label { Text(tr("cal_add_call")).font(.body.weight(.medium)) } icon: { KitIcon(name: "video", side: 20) }
                    .frame(maxWidth: .infinity, minHeight: 46)
                    .foregroundStyle(Theme.accentText)
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("cal-add-call")
        }
    }

    private var actions: some View {
        HStack(spacing: 8) {
            if inPopover {
                cardAction("rename", tr("cal_edit"), "cal-edit") { ui.edit(event) }
            }
            cardAction("share", tr("share"), "cal-share") {
                let name = (event.title.isEmpty ? "CAL42" : event.title).replacingOccurrences(of: "/", with: "-") + ".ics"
                let url = store.exportFile([event], name: name)
                ui.popoverKey = nil
                DispatchQueue.main.asyncAfter(deadline: .now() + (inPopover ? 0.35 : 0)) { ui.exportURL = url }
            }
            cardAction("trash", tr("cal_delete"), "cal-delete", danger: true) { confirmDelete = true }
        }
        .confirmationDialog(tr("cal_delete_confirm"), isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(tr("cal_delete_event_button"), role: .destructive) { delete() }
                .accessibilityIdentifier("cal-delete-confirm")
            Button(tr("cancel"), role: .cancel) {}
        } message: {
            if event.repeatRule != .none { Text(tr("cal_delete_repeat_note")) }
        }
    }

    private func cardAction(_ icon: String, _ title: String, _ id: String, danger: Bool = false, _ action: @escaping () -> Void) -> some View {
        Button(action: action) {
            VStack(spacing: 3) {
                KitIcon(name: icon, side: 20)
                Text(title).font(.caption2.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
            }
            .frame(maxWidth: .infinity, minHeight: 48)
            .foregroundStyle(danger ? Theme.danger : Theme.text)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(id)
    }

    private var whenText: String {
        let day = CalFmt.dayTitle(occurrence.start)
        if event.allDay {
            let last = occurrence.end.addingTimeInterval(-1)
            if CalFmt.calendar.isDate(occurrence.start, inSameDayAs: last) || last < occurrence.start { return day + " · " + tr("cal_all_day") }
            return CalFmt.when(occurrence)
        }
        if CalFmt.calendar.isDate(occurrence.start, inSameDayAs: occurrence.end.addingTimeInterval(-1)) {
            return day + " · " + CalFmt.range(occurrence.start, occurrence.end)
        }
        return CalFmt.when(occurrence)
    }

    private var detailText: String {
        var parts: [String] = []
        if event.reminder != .none { parts.append(tr("cal_alert_x", event.reminder.title.lowercased(with: CalFmt.locale))) }
        if event.repeatRule != .none { parts.append(event.repeatRule.title) }
        parts.append(CalStore.displayName(event.calendarName))
        return parts.joined(separator: " · ")
    }

    private func addCall() {
        var ev = event
        ev.callURL = CalCall.newLink(title: ev.title)
        store.upsert(ev, actionName: tr("cal_edit_event_action"))
    }

    private func delete() {
        let ev = event
        ui.popoverKey = nil
        ui.detail = nil
        DispatchQueue.main.async {
            store.delete(ev.id)
            ui.deleted(ev.title)
        }
    }
}

// MARK: - Editor (sheet)

/// New and edited events: an Apple form in a sheet with Cancel and Done (Add). Title, location, all-day, start and
/// end, repeat (as the Mac: daily, weekly, monthly), calendar, alert, the COM42 call link, participants from contacts,
/// notes; Delete for an existing event.
struct CalEventEditor: View {
    let request: CalEditRequest
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    @Environment(\.dismiss) private var dismiss
    @State private var draft: CalEvent
    @State private var newParticipant = ""
    @State private var confirmDelete = false
    @FocusState private var titleFocused: Bool
    private let contacts = CalContacts.load()

    init(request: CalEditRequest) {
        self.request = request
        _draft = State(initialValue: request.event)
    }

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    TextField(tr("cal_title"), text: $draft.title)
                        .focused($titleFocused)
                        .accessibilityIdentifier("cal-edit-title")
                    TextField(tr("cal_location"), text: $draft.location)
                        .accessibilityIdentifier("cal-edit-location")
                }
                timeSection
                Section {
                    Picker(selection: calendarChoice) {
                        ForEach(store.calendarChoices(including: draft), id: \.key) { choice in
                            Label { Text(choice.label) } icon: {
                                Image(systemName: "circle.fill").imageScale(.small).foregroundStyle(CalStore.color(for: choice.name))
                            }
                            .tag(choice.key)
                        }
                    } label: { Text(tr("cal_calendar")) }
                    .accessibilityIdentifier("cal-edit-calendar")
                    Picker(tr("cal_alert"), selection: $draft.reminder) {
                        ForEach(CalReminder.allCases, id: \.self) { Text($0.title).tag($0) }
                    }
                    .accessibilityIdentifier("cal-edit-alert")
                }
                callSection
                participantsSection
                Section(tr("cal_notes")) {
                    TextField(tr("cal_notes"), text: $draft.notes, axis: .vertical)
                        .lineLimit(3...10)
                        .accessibilityIdentifier("cal-edit-notes")
                }
                if !request.isNew {
                    Section {
                        Button(tr("cal_delete_event_button"), role: .destructive) { confirmDelete = true }
                            .frame(maxWidth: .infinity)
                            .accessibilityIdentifier("cal-edit-delete")
                    }
                }
            }
            .navigationTitle(request.isNew ? tr("cal_new_event") : tr("cal_edit_event"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                // iOS sheets: ✕ and ✓ (the words do not fit next to "Новое событие" in every language).
                ToolbarItem(placement: .cancellationAction) {
                    Button { dismiss() } label: { KitIcon(name: "close", side: 18) }
                        .accessibilityLabel(tr("cancel"))
                        .accessibilityIdentifier("cal-edit-cancel")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button { save() } label: { KitIcon(name: "check", side: 20) }
                        .buttonStyle(.borderedProminent)
                        .tint(Theme.accent)
                        .accessibilityLabel(request.isNew ? tr("cal_add") : tr("done"))
                        .accessibilityIdentifier("cal-edit-save")
                }
            }
            .confirmationDialog(tr("cal_delete_confirm"), isPresented: $confirmDelete, titleVisibility: .visible) {
                Button(tr("cal_delete_event_button"), role: .destructive) { delete() }
                    .accessibilityIdentifier("cal-delete-confirm")
                Button(tr("cancel"), role: .cancel) {}
            }
            .onAppear { if request.isNew { titleFocused = true } }
        }
        .tint(Theme.accent)
        .interactiveDismissDisabled(draft != request.event)
    }

    private var timeSection: some View {
        Section {
            Toggle(tr("cal_all_day"), isOn: Binding(get: { draft.allDay }, set: { setAllDay($0) }))
                .tint(Theme.accent)
                .accessibilityIdentifier("cal-edit-allday")
            DatePicker(tr("cal_starts"), selection: Binding(get: { draft.startDate }, set: { moveStart(to: $0) }),
                       displayedComponents: draft.allDay ? [.date] : [.date, .hourAndMinute])
                .environment(\.locale, CalFmt.locale)
                .accessibilityIdentifier("cal-edit-start")
            DatePicker(tr("cal_ends"), selection: Binding(get: { endShown }, set: { setEnd($0) }),
                       in: draft.startDate...,
                       displayedComponents: draft.allDay ? [.date] : [.date, .hourAndMinute])
                .environment(\.locale, CalFmt.locale)
                .accessibilityIdentifier("cal-edit-end")
            Picker(tr("cal_repeat"), selection: $draft.repeatRule) {
                ForEach(CalRepeat.allCases, id: \.self) { Text($0.title).tag($0) }
            }
            .accessibilityIdentifier("cal-edit-repeat")
        } footer: {
            let overlaps = draft.allDay ? [] : store.conflicts(start: draft.startDate, end: draft.endDate, excluding: draft.id)
            if let first = overlaps.first {
                Text(overlaps.count == 1 ? tr("cal_overlaps", first.event.title) : tr("cal_overlaps_more", first.event.title, overlaps.count - 1))
                    .foregroundStyle(.orange)
                    .accessibilityIdentifier("cal-edit-overlap")
            }
        }
    }

    /// An all-day event's last day (its stored end is the following midnight).
    private var endShown: Date {
        draft.allDay ? max(draft.startDate, draft.endDate.addingTimeInterval(-1)) : draft.endDate
    }

    private func setEnd(_ d: Date) {
        let cal = CalFmt.calendar
        if draft.allDay {
            draft.endDate = cal.date(byAdding: .day, value: 1, to: cal.startOfDay(for: d)) ?? d
        } else {
            draft.endDate = max(d, draft.startDate.addingTimeInterval(300))
        }
    }

    /// Moving the start keeps the duration (as on the Mac).
    private func moveStart(to d: Date) {
        let duration = draft.endDate.timeIntervalSince(draft.startDate)
        let cal = CalFmt.calendar
        draft.startDate = draft.allDay ? cal.startOfDay(for: d) : d
        draft.endDate = draft.startDate.addingTimeInterval(max(draft.allDay ? 86400 : 300, duration))
    }

    private func setAllDay(_ on: Bool) {
        let cal = CalFmt.calendar
        draft.allDay = on
        if on {
            draft.startDate = cal.startOfDay(for: draft.startDate)
            let lastDay = cal.startOfDay(for: max(draft.startDate, draft.endDate.addingTimeInterval(-1)))
            draft.endDate = cal.date(byAdding: .day, value: 1, to: lastDay) ?? draft.startDate.addingTimeInterval(86400)
        } else {
            let h = cal.isDateInToday(draft.startDate) ? min(23, cal.component(.hour, from: Date()) + 1) : 10
            draft.startDate = cal.date(bySettingHour: h, minute: 0, second: 0, of: draft.startDate) ?? draft.startDate
            draft.endDate = draft.startDate.addingTimeInterval(3600)
        }
    }

    private var callSection: some View {
        Section {
            if draft.hasCall {
                HStack {
                    KitIcon(name: "video", side: 18).foregroundStyle(Color.indigo)
                    TextField(tr("cal_call_link"), text: $draft.callURL)
                        .keyboardType(.URL)
                        .textInputAutocapitalization(.never)
                        .autocorrectionDisabled()
                        .accessibilityIdentifier("cal-edit-call")
                }
                Button(tr("cal_remove_call"), role: .destructive) { draft.callURL = "" }
                    .accessibilityIdentifier("cal-edit-remove-call")
            } else {
                Button {
                    draft.callURL = CalCall.newLink(title: draft.title)
                } label: {
                    Label { Text(tr("cal_add_call")) } icon: { KitIcon(name: "video", side: 18) }
                }
                .accessibilityIdentifier("cal-edit-add-call")
            }
        } header: { Text("COM42") }
    }

    private var participantsSection: some View {
        Section {
            ForEach(draft.attendees, id: \.self) { a in
                HStack(spacing: 10) {
                    CalAvatars(people: [a], side: 28)
                    Text(a).lineLimit(1)
                }
                .accessibilityElement(children: .combine)
            }
            .onDelete { draft.attendees.remove(atOffsets: $0) }
            HStack {
                TextField(tr("cal_participant_placeholder"), text: $newParticipant)
                    .keyboardType(.emailAddress)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .onSubmit(addTyped)
                    .accessibilityIdentifier("cal-edit-participant-field")
                if !newParticipant.trimmingCharacters(in: .whitespaces).isEmpty {
                    Button(tr("cal_add"), action: addTyped).accessibilityIdentifier("cal-edit-participant-add")
                }
            }
            Button {
                CalContactPicker.shared.present { labels in
                    for l in labels where !draft.attendees.contains(l) { draft.attendees.append(l) }
                }
            } label: {
                Label { Text(tr("cal_add_from_contacts")) } icon: { KitIcon(name: "person", side: 18) }
            }
            .accessibilityIdentifier("cal-edit-contacts")
            if !contacts.isEmpty {
                Menu {
                    ForEach(contacts, id: \.self) { c in
                        Button(CalContacts.label(name: c.name, email: c.email)) {
                            let l = CalContacts.label(name: c.name, email: c.email)
                            if !draft.attendees.contains(l) { draft.attendees.append(l) }
                        }
                    }
                } label: {
                    Label { Text(tr("cal_off42_contacts")) } icon: { KitIcon(name: "list", side: 18) }
                }
            }
        } header: { Text(tr("cal_participants")) }
    }

    private func addTyped() {
        let t = newParticipant.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return }
        if !draft.attendees.contains(t) { draft.attendees.append(t) }
        newParticipant = ""
    }

    /// CAL42's calendars by name, device calendars as "ek:<id>".
    private var calendarChoice: Binding<String> {
        Binding(get: { draft.systemCalendarID.map { "ek:" + $0 } ?? draft.calendarName }, set: { key in
            if key.hasPrefix("ek:") {
                let id = String(key.dropFirst(3))
                draft.systemCalendarID = id
                draft.calendarName = store.systemCalendars.first { $0.id == id }?.title ?? draft.calendarName
            } else {
                draft.systemCalendarID = nil
                draft.calendarName = key
            }
        })
    }

    private func save() {
        addTyped()
        var ev = draft
        ev.title = ev.title.trimmingCharacters(in: .whitespacesAndNewlines)
        if ev.title.isEmpty { ev.title = tr("cal_new_event") }
        if ev.endDate < ev.startDate { ev.endDate = ev.startDate.addingTimeInterval(ev.allDay ? 86400 : 3600) }
        store.upsert(ev, actionName: request.isNew ? tr("cal_new_event_action") : tr("cal_edit_event_action"))
        if request.isNew { ui.select(ev.startDate) }
        dismiss()
    }

    private func delete() {
        let ev = request.event
        dismiss()
        ui.detail = nil
        DispatchQueue.main.async {
            store.delete(ev.id)
            ui.deleted(ev.title)
        }
    }
}

// MARK: - System contact picker (no Contacts permission needed: the picker runs out of process)

@MainActor
final class CalContactPicker: NSObject, CNContactPickerDelegate {
    static let shared = CalContactPicker()
    private var onPick: (([String]) -> Void)?

    func present(_ onPick: @escaping ([String]) -> Void) {
        self.onPick = onPick
        let picker = CNContactPickerViewController()
        picker.delegate = self
        picker.displayedPropertyKeys = [CNContactEmailAddressesKey]
        guard var top = UIApplication.shared.connectedScenes.compactMap({ ($0 as? UIWindowScene)?.keyWindow }).first?.rootViewController
        else { return }
        while let next = top.presentedViewController { top = next }
        top.present(picker, animated: true)
    }

    nonisolated func contactPicker(_ picker: CNContactPickerViewController, didSelect contacts: [CNContact]) {
        let labels = contacts.compactMap { cn -> String? in
            let name = [cn.givenName, cn.familyName].filter { !$0.isEmpty }.joined(separator: " ")
            let email = (cn.emailAddresses.first?.value as String?) ?? ""
            let label = CalContacts.label(name: name.isEmpty ? cn.organizationName : name, email: email)
            return label.isEmpty ? nil : label
        }
        MainActor.assumeIsolated { onPick?(labels); onPick = nil }
    }

    nonisolated func contactPickerDidCancel(_ picker: CNContactPickerViewController) {
        MainActor.assumeIsolated { onPick = nil }
    }
}
