import EventKit
import SwiftUI

/// Calendars and connections (the Mac's sidebar list and Settings window): which calendars show, the device's
/// calendars (EventKit — access is asked only when this is turned on), `.ics`/`webcal://` subscriptions, `.ics`
/// import and export, and event alerts.
struct CalSettingsView: View {
    @EnvironmentObject var store: CalStore
    @EnvironmentObject var ui: CalUI
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    @State private var newURL = ""
    @State private var importing = false
    @State private var exportURL: URL? = nil

    var body: some View {
        NavigationStack {
            Form {
                Section(tr("cal_calendars")) {
                    ForEach(store.allCalendarNames, id: \.self) { name in
                        let on = !store.hiddenCalendars.contains(name)
                        Button { store.toggleCalendar(name) } label: {
                            HStack(spacing: 12) {
                                CalDot(color: CalStore.color(for: name), on: on, side: 16)
                                Text(CalStore.displayName(name)).foregroundStyle(Theme.text)
                                Spacer()
                                if on { KitIcon(name: "check", side: 18).foregroundStyle(Theme.accentText) }
                            }
                            .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(CalStore.displayName(name))
                        .accessibilityValue(on ? tr("cal_shown") : tr("cal_hidden"))
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityIdentifier("cal-toggle-\(name)")
                    }
                }

                Section {
                    Toggle(tr("cal_device_calendars"), isOn: Binding(get: { store.systemSync }, set: { store.setSystemSync($0) }))
                        .tint(Theme.accent)
                        .accessibilityIdentifier("cal-settings-sync")
                    if store.systemSync {
                        Button(tr("cal_sync_now")) { store.importSystemCalendars() }
                            .accessibilityIdentifier("cal-settings-sync-now")
                        if !store.writableSystemCalendars.isEmpty {
                            Picker(tr("cal_new_events_in"), selection: $store.newEventsCalendarID) {
                                Text(CalStore.displayName("Work") + " · CAL42").tag(String?.none)
                                ForEach(store.writableSystemCalendars) { c in
                                    Text(c.account.isEmpty ? c.title : "\(c.title) · \(c.account)").tag(Optional(c.id))
                                }
                            }
                            .accessibilityIdentifier("cal-settings-new-events")
                        }
                    } else if store.systemAccessDenied {
                        Button(tr("cal_open_settings")) {
                            if let u = URL(string: UIApplication.openSettingsURLString) { openURL(u) }
                        }
                    }
                } header: {
                    Text(tr("cal_accounts"))
                } footer: {
                    Text(tr("cal_device_calendars_note"))
                }

                if store.systemSync {
                    // Which of the device's calendars CAL42 shows and writes to, by account.
                    ForEach(Array(Dictionary(grouping: store.systemCalendars, by: \.account).sorted { $0.key < $1.key }), id: \.key) { account, cals in
                        Section(account.isEmpty ? tr("cal_device_calendars") : account) {
                            ForEach(cals) { c in
                                Toggle(isOn: Binding(get: { store.isShown(c) }, set: { store.setShown(c, $0) })) {
                                    VStack(alignment: .leading, spacing: 2) {
                                        Text(c.title)
                                        if !c.writable { Text(tr("cal_read_only")).font(.caption).foregroundStyle(Theme.sub) }
                                    }
                                }
                                .tint(Theme.accent)
                                .accessibilityIdentifier("cal-settings-system-\(c.title)")
                            }
                        }
                    }
                }

                Section {
                    ForEach(store.subscribedURLs, id: \.self) { u in
                        VStack(alignment: .leading, spacing: 2) {
                            Text(URL(string: u)?.host ?? u).lineLimit(1)
                            Text(u).font(.caption).foregroundStyle(Theme.sub).lineLimit(1).truncationMode(.middle)
                        }
                        .swipeActions {
                            Button(tr("cal_remove"), role: .destructive) { store.removeSubscription(u) }
                        }
                        .contextMenu {
                            Button(tr("cal_remove"), role: .destructive) { store.removeSubscription(u) }
                        }
                    }
                    HStack {
                        TextField("webcal://…/basic.ics", text: $newURL)
                            .keyboardType(.URL)
                            .textInputAutocapitalization(.never)
                            .autocorrectionDisabled()
                            .submitLabel(.go)
                            .onSubmit(subscribe)
                            .accessibilityLabel(tr("cal_calendar_address"))
                            .accessibilityIdentifier("cal-settings-url")
                        Button(tr("cal_subscribe"), action: subscribe)
                            .disabled(newURL.trimmingCharacters(in: .whitespaces).isEmpty)
                            .accessibilityIdentifier("cal-settings-subscribe")
                    }
                    if !store.subscribedURLs.isEmpty {
                        Button(tr("cal_refresh_subscriptions")) { store.refreshSubscriptions() }
                    }
                } header: {
                    Text(tr("cal_subscriptions"))
                } footer: {
                    Text(tr("cal_calendar_address"))
                }

                Section(tr("cal_files")) {
                    Button { importing = true } label: {
                        Label { Text(tr("cal_import_ics")) } icon: { KitIcon(name: "download", side: 20) }
                    }
                    .accessibilityIdentifier("cal-settings-import")
                    // The whole calendar or one calendar, as an .ics file (share sheet: Files, Mail, AirDrop, …).
                    Menu {
                        Button(tr("cal_all_calendars")) { exportURL = store.exportFile() }
                            .accessibilityIdentifier("cal-settings-export-all")
                        ForEach(store.allCalendarNames, id: \.self) { name in
                            Button(CalStore.displayName(name)) {
                                exportURL = store.exportFile(store.events.filter { $0.calendarName == name },
                                                             name: CalStore.displayName(name).replacingOccurrences(of: "/", with: "-") + ".ics")
                            }
                        }
                    } label: {
                        Label { Text(tr("cal_export_ics")) } icon: { KitIcon(name: "share", side: 20) }
                    }
                    .accessibilityIdentifier("cal-settings-export")
                }

                Section {
                    Toggle(tr("cal_alerts"), isOn: Binding(get: { store.alertsOn }, set: { store.setAlerts($0) }))
                        .tint(Theme.accent)
                        .accessibilityIdentifier("cal-settings-alerts")
                } footer: {
                    Text(tr("cal_alerts_note"))
                }

                if !store.syncStatus.isEmpty {
                    Section {
                        Text(store.syncStatus).font(.footnote).foregroundStyle(Theme.sub)
                            .accessibilityIdentifier("cal-settings-status")
                    }
                }
            }
            .navigationTitle(tr("cal_calendars"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("done")) { dismiss() }.fontWeight(.semibold).accessibilityIdentifier("cal-settings-done")
                }
            }
            .fileImporter(isPresented: $importing, allowedContentTypes: CalFiles.importTypes, allowsMultipleSelection: true) { result in
                if case let .success(urls) = result { urls.forEach { store.importICS($0) } }
            }
            .sheet(item: Binding(get: { exportURL.map(CalExportItem.init) }, set: { if $0 == nil { exportURL = nil } })) { item in
                CalShareSheet(url: item.url).presentationDetents([.medium, .large])
            }
        }
        .tint(Theme.accent)
    }

    private func subscribe() {
        let t = newURL.trimmingCharacters(in: .whitespaces)
        guard !t.isEmpty else { return }
        store.subscribeICSURL(t)
        if CalStore.normalizeSubscription(t) != nil { newURL = "" }
    }
}

private struct CalExportItem: Identifiable {
    let url: URL
    var id: String { url.path }
}
