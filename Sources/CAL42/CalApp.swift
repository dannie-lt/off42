import AppKit
import Foundation
import UniformTypeIdentifiers

private extension NSColor {
    static let calAccent = NSColor(srgbRed: 0xE1 / 255.0, green: 0x1D / 255.0, blue: 0x48 / 255.0, alpha: 1)
}

// MARK: - Model & RFC 5545 `.ics` Codec

struct CalEvent: Codable, Equatable {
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
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.dateFormat = "yyyyMMdd'T'HHmmss"
        return f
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

final class CalStore {
    static let shared = CalStore()
    var events: [CalEvent] = []
    private let url: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("CAL42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("calendar.json")
    }()

    init() {
        load()
        if events.isEmpty { seedWelcome() }
    }
    func load() {
        guard let d = try? Data(contentsOf: url), let arr = try? JSONDecoder().decode([CalEvent].self, from: d) else { return }
        events = arr.sorted { $0.startDate < $1.startDate }
    }
    func save() {
        events.sort { $0.startDate < $1.startDate }
        if let d = try? JSONEncoder().encode(events) { try? d.write(to: url, options: .atomic) }
    }
    private func seedWelcome() {
        let now = Date()
        events = [
            CalEvent(id: "cal-welcome-1", title: "OFF42 Team Standup", startDate: now.addingTimeInterval(1800), endDate: now.addingTimeInterval(5400),
                     location: "COM42 Video Call", notes: "Нажмите «Join Call in COM42» чтобы сразу открыть комнату звонка.",
                     callURL: "com42://join/daily-standup", calendarName: "Work")
        ]
        save()
    }
}

// MARK: - Main Calendar Window (Unified NSToolbar + NSSplitViewController)

final class CalWindowController: NSWindowController, NSToolbarDelegate, NSTableViewDataSource, NSTableViewDelegate {
    private let store = CalStore.shared
    private var selectedDate = Date()
    private var showAllUpcoming = true
    private var visibleEvents: [CalEvent] = []
    private var selectedEvent: CalEvent?
    private var isReloading = false

    private let splitVC = NSSplitViewController()
    private let datePicker = NSDatePicker()
    private let scopeSegment = NSSegmentedControl(labels: ["All Upcoming", "Selected Day"], trackingMode: .selectOne, target: nil, action: nil)
    private let tableView = NSTableView()

    private let titleField = NSTextField()
    private let startPicker = NSDatePicker()
    private let endPicker = NSDatePicker()
    private let locationField = NSTextField()
    private let callURLField = NSTextField()
    private let notesView = NSTextView()
    private let joinCallBtn = NSButton(title: "Join Call in COM42", target: nil, action: nil)

    private enum TB {
        static let newEv = NSToolbarItem.Identifier("newEv")
        static let today = NSToolbarItem.Identifier("today")
        static let imp = NSToolbarItem.Identifier("imp")
        static let exp = NSToolbarItem.Identifier("exp")
    }

    init() {
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1140, height: 720),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "CAL42"
        win.subtitle = "Calendar"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 820, height: 520)
        win.center()
        super.init(window: win)

        let tb = NSToolbar(identifier: "CAL42Toolbar")
        tb.delegate = self; tb.displayMode = .iconOnly
        win.toolbar = tb

        buildSplitLayout()
        win.contentViewController = splitVC
        reloadAll()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.toggleSidebar, .sidebarTrackingSeparator, TB.newEv, TB.today, .flexibleSpace, TB.imp, TB.exp]
    }
    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { toolbarDefaultItemIdentifiers(toolbar) }
    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let item = NSToolbarItem(itemIdentifier: id)
        switch id {
        case TB.newEv: item.label = "New Event"; item.image = NSImage(systemSymbolName: "plus", accessibilityDescription: "New"); item.target = self; item.action = #selector(newEventAction)
        case TB.today: item.label = "Today"; item.image = NSImage(systemSymbolName: "calendar.circle", accessibilityDescription: "Today"); item.target = self; item.action = #selector(jumpTodayAction)
        case TB.imp: item.label = "Import .ics"; item.image = NSImage(systemSymbolName: "square.and.arrow.down", accessibilityDescription: "Import"); item.target = self; item.action = #selector(importICSAction)
        case TB.exp: item.label = "Export .ics"; item.image = NSImage(systemSymbolName: "square.and.arrow.up", accessibilityDescription: "Export"); item.target = self; item.action = #selector(exportICSAction)
        default: return nil
        }
        return item
    }

    private func buildSplitLayout() {
        // 1. Sidebar VC
        let sideVC = NSViewController()
        let sideView = NSView()
        sideVC.view = sideView

        datePicker.datePickerStyle = .clockAndCalendar
        datePicker.datePickerElements = [.yearMonthDay]
        datePicker.dateValue = selectedDate
        datePicker.target = self; datePicker.action = #selector(datePicked(_:))

        let newBtn = NSButton(title: "+ New Event", target: self, action: #selector(newEventAction))
        newBtn.bezelStyle = .rounded; newBtn.bezelColor = .calAccent; newBtn.contentTintColor = .white

        let stack = NSStackView(views: [datePicker, newBtn, NSView()])
        stack.orientation = .vertical; stack.alignment = .centerX; stack.spacing = 14; stack.translatesAutoresizingMaskIntoConstraints = false
        sideView.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: sideView.safeAreaLayoutGuide.topAnchor, constant: 16),
            stack.leadingAnchor.constraint(equalTo: sideView.leadingAnchor, constant: 14),
            stack.trailingAnchor.constraint(equalTo: sideView.trailingAnchor, constant: -14),
            stack.bottomAnchor.constraint(equalTo: sideView.bottomAnchor, constant: -14),
            newBtn.widthAnchor.constraint(equalTo: stack.widthAnchor),
        ])

        // 2. Agenda List VC
        let listVC = NSViewController()
        let listView = NSView()
        listVC.view = listView

        scopeSegment.selectedSegment = 0
        scopeSegment.target = self; scopeSegment.action = #selector(scopeChanged(_:))
        scopeSegment.translatesAutoresizingMaskIntoConstraints = false

        let col = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("ev")); col.width = 300
        tableView.addTableColumn(col); tableView.headerView = nil; tableView.rowHeight = 68
        tableView.gridStyleMask = .solidHorizontalGridLineMask; tableView.gridColor = NSColor.separatorColor.withAlphaComponent(0.35)
        tableView.dataSource = self; tableView.delegate = self

        let listScroll = NSScrollView(); listScroll.documentView = tableView; listScroll.hasVerticalScroller = true; listScroll.translatesAutoresizingMaskIntoConstraints = false
        listView.addSubview(scopeSegment); listView.addSubview(listScroll)
        NSLayoutConstraint.activate([
            scopeSegment.topAnchor.constraint(equalTo: listView.safeAreaLayoutGuide.topAnchor, constant: 10),
            scopeSegment.leadingAnchor.constraint(equalTo: listView.leadingAnchor, constant: 12),
            scopeSegment.trailingAnchor.constraint(equalTo: listView.trailingAnchor, constant: -12),
            listScroll.topAnchor.constraint(equalTo: scopeSegment.bottomAnchor, constant: 10),
            listScroll.leadingAnchor.constraint(equalTo: listView.leadingAnchor),
            listScroll.trailingAnchor.constraint(equalTo: listView.trailingAnchor),
            listScroll.bottomAnchor.constraint(equalTo: listView.bottomAnchor),
        ])

        // 3. Event Details VC
        let detailVC = NSViewController()
        let detailView = NSView()
        detailVC.view = detailView

        titleField.placeholderString = "Event Title"; titleField.font = .systemFont(ofSize: 18, weight: .bold)
        startPicker.datePickerStyle = .textFieldAndStepper; startPicker.datePickerElements = [.yearMonthDay, .hourMinute]
        endPicker.datePickerStyle = .textFieldAndStepper; endPicker.datePickerElements = [.yearMonthDay, .hourMinute]
        locationField.placeholderString = "Location"
        callURLField.placeholderString = "Meeting link (com42://join/... or https://...)"

        let addCallBtn = NSButton(title: "Add COM42 Call Link", target: self, action: #selector(addCOM42LinkAction))
        addCallBtn.bezelStyle = .rounded
        joinCallBtn.bezelStyle = .rounded; joinCallBtn.bezelColor = .calAccent; joinCallBtn.contentTintColor = .white
        joinCallBtn.image = NSImage(systemSymbolName: "video.fill", accessibilityDescription: "Join"); joinCallBtn.imagePosition = .imageLeading
        joinCallBtn.target = self; joinCallBtn.action = #selector(joinCallAction)
        let callRow = NSStackView(views: [joinCallBtn, addCallBtn, NSView()]); callRow.orientation = .horizontal; callRow.spacing = 8

        notesView.isRichText = false; notesView.font = .systemFont(ofSize: 13.5); notesView.textContainerInset = NSSize(width: 8, height: 8)
        let notesScroll = NSScrollView(); notesScroll.documentView = notesView; notesScroll.borderType = .bezelBorder; notesScroll.hasVerticalScroller = true

        let saveBtn = NSButton(title: "Save Event", target: self, action: #selector(saveEventAction))
        let delBtn = NSButton(title: "Delete", target: self, action: #selector(deleteEventAction))
        [saveBtn, delBtn].forEach { $0.bezelStyle = .rounded }
        let actionRow = NSStackView(views: [saveBtn, delBtn, NSView()]); actionRow.orientation = .horizontal; actionRow.spacing = 8

        let timeRow = NSStackView(views: [NSTextField(labelWithString: "Starts:"), startPicker, NSTextField(labelWithString: "Ends:"), endPicker])
        timeRow.orientation = .horizontal; timeRow.spacing = 8; timeRow.alignment = .centerY

        let form = NSStackView(views: [
            titleField, timeRow,
            NSTextField(labelWithString: "Location"), locationField,
            NSTextField(labelWithString: "Video Call"), callURLField, callRow,
            NSTextField(labelWithString: "Notes"), notesScroll, actionRow
        ])
        form.orientation = .vertical; form.alignment = .leading; form.spacing = 10; form.translatesAutoresizingMaskIntoConstraints = false
        detailView.addSubview(form)
        NSLayoutConstraint.activate([
            form.topAnchor.constraint(equalTo: detailView.safeAreaLayoutGuide.topAnchor, constant: 18),
            form.leadingAnchor.constraint(equalTo: detailView.leadingAnchor, constant: 22),
            form.trailingAnchor.constraint(equalTo: detailView.trailingAnchor, constant: -22),
            form.bottomAnchor.constraint(equalTo: detailView.bottomAnchor, constant: -18),
            titleField.widthAnchor.constraint(equalTo: form.widthAnchor),
            locationField.widthAnchor.constraint(equalTo: form.widthAnchor),
            callURLField.widthAnchor.constraint(equalTo: form.widthAnchor),
            notesScroll.widthAnchor.constraint(equalTo: form.widthAnchor),
            notesScroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 140),
        ])

        let sideItem = NSSplitViewItem(sidebarWithViewController: sideVC); sideItem.minimumThickness = 200; sideItem.maximumThickness = 250
        let listItem = NSSplitViewItem(contentListWithViewController: listVC); listItem.minimumThickness = 280; listItem.maximumThickness = 380
        let detailItem = NSSplitViewItem(viewController: detailVC); detailItem.minimumThickness = 400
        splitVC.addSplitViewItem(sideItem); splitVC.addSplitViewItem(listItem); splitVC.addSplitViewItem(detailItem)
    }

    func reloadAll() {
        guard !isReloading else { return }
        isReloading = true
        defer { isReloading = false }

        visibleEvents = showAllUpcoming ? store.events : store.events.filter { Calendar.current.isDate($0.startDate, inSameDayAs: selectedDate) }
        tableView.reloadData()
        if let sel = selectedEvent, let idx = visibleEvents.firstIndex(where: { $0.id == sel.id }) {
            if tableView.selectedRow != idx { tableView.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false) }
            populateEditor(visibleEvents[idx])
        } else if let first = visibleEvents.first {
            if tableView.selectedRow != 0 { tableView.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
            populateEditor(first)
        } else {
            selectedEvent = nil; titleField.stringValue = ""; locationField.stringValue = ""; callURLField.stringValue = ""; notesView.string = ""; joinCallBtn.isEnabled = false
        }
    }

    private func populateEditor(_ ev: CalEvent) {
        selectedEvent = ev; titleField.stringValue = ev.title; startPicker.dateValue = ev.startDate; endPicker.dateValue = ev.endDate
        locationField.stringValue = ev.location; callURLField.stringValue = ev.callURL; notesView.string = ev.notes
        joinCallBtn.isEnabled = !ev.callURL.trimmingCharacters(in: .whitespaces).isEmpty
    }

    func importICSFile(_ url: URL) {
        guard let str = try? String(contentsOf: url, encoding: .utf8) else { return }
        for ev in ICSCodec.parse(str) where !store.events.contains(where: { $0.id == ev.id }) { store.events.append(ev) }
        store.save(); reloadAll()
    }

    @objc private func datePicked(_ s: NSDatePicker) { selectedDate = s.dateValue; if !showAllUpcoming { reloadAll() } }
    @objc private func jumpTodayAction() { selectedDate = Date(); datePicker.dateValue = selectedDate; reloadAll() }
    @objc private func scopeChanged(_ s: NSSegmentedControl) { showAllUpcoming = (s.selectedSegment == 0); reloadAll() }
    @objc func newEventAction() {
        let ev = CalEvent(id: UUID().uuidString, title: "New Event", startDate: selectedDate, endDate: selectedDate.addingTimeInterval(3600), location: "", notes: "", callURL: "", calendarName: "Personal")
        store.events.append(ev); store.save(); selectedEvent = ev; reloadAll()
    }
    @objc private func addCOM42LinkAction() {
        let slug = titleField.stringValue.lowercased().filter { $0.isLetter || $0.isNumber }
        callURLField.stringValue = "com42://join/\(slug.isEmpty ? "meet-\(Int.random(in: 100...999))" : slug)"
        joinCallBtn.isEnabled = true; saveEventAction()
    }
    @objc private func joinCallAction() {
        guard let u = URL(string: callURLField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)) else { return }
        NSWorkspace.shared.open(u)
    }
    @objc private func saveEventAction() {
        guard let sel = selectedEvent, let i = store.events.firstIndex(where: { $0.id == sel.id }) else { return }
        store.events[i].title = titleField.stringValue.isEmpty ? "(Untitled)" : titleField.stringValue
        store.events[i].startDate = startPicker.dateValue
        store.events[i].endDate = max(startPicker.dateValue.addingTimeInterval(300), endPicker.dateValue)
        store.events[i].location = locationField.stringValue
        store.events[i].callURL = callURLField.stringValue
        store.events[i].notes = notesView.string
        store.save(); selectedEvent = store.events[i]; reloadAll()
    }
    @objc private func deleteEventAction() {
        guard let sel = selectedEvent else { return }
        store.events.removeAll { $0.id == sel.id }; store.save(); selectedEvent = nil; reloadAll()
    }
    @objc func importICSAction() {
        let p = NSOpenPanel(); p.allowedContentTypes = [UTType(filenameExtension: "ics") ?? .data]
        if p.runModal() == .OK, let u = p.url { importICSFile(u) }
    }
    @objc func exportICSAction() {
        let p = NSSavePanel(); p.nameFieldStringValue = "CAL42-calendar.ics"
        if p.runModal() == .OK, let u = p.url { try? ICSCodec.export(store.events).write(to: u, atomically: true, encoding: .utf8) }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { visibleEvents.count }
    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let ev = visibleEvents[row]
        let cell = NSTableCellView()
        let bar = NSView(); bar.wantsLayer = true; bar.layer?.backgroundColor = NSColor.calAccent.cgColor; bar.layer?.cornerRadius = 2
        bar.translatesAutoresizingMaskIntoConstraints = false
        bar.widthAnchor.constraint(equalToConstant: 4).isActive = true
        bar.heightAnchor.constraint(equalToConstant: 42).isActive = true

        let df = DateFormatter(); df.dateStyle = .medium; df.timeStyle = .short
        let badge = ev.callURL.isEmpty ? "" : "  🎥 COM42"
        let t = NSTextField(labelWithString: ev.title); t.font = .systemFont(ofSize: 13.5, weight: .semibold); t.lineBreakMode = .byTruncatingTail
        let sub = NSTextField(labelWithString: "\(df.string(from: ev.startDate))\(badge)"); sub.font = .systemFont(ofSize: 11.5); sub.textColor = .secondaryLabelColor
        let col = NSStackView(views: [t, sub]); col.orientation = .vertical; col.alignment = .leading; col.spacing = 3
        let st = NSStackView(views: [bar, col]); st.orientation = .horizontal; st.alignment = .centerY; st.spacing = 10; st.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(st)
        NSLayoutConstraint.activate([
            st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 10),
            st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -10),
            st.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }
    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !isReloading else { return }
        let r = tableView.selectedRow
        if visibleEvents.indices.contains(r) { populateEditor(visibleEvents[r]) }
    }
}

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
    private var mainController: CalWindowController?
    func applicationWillFinishLaunching(_ notification: Notification) {
        let main = NSMenu()
        let appItem = NSMenuItem(); let appMenu = NSMenu(title: "CAL42")
        appMenu.addItem(withTitle: "Quit CAL42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu; main.addItem(appItem)
        let fileItem = NSMenuItem(); let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(withTitle: "New Event", action: #selector(newEv), keyEquivalent: "n")
        fileMenu.addItem(withTitle: "Import .ics…", action: #selector(impICS), keyEquivalent: "o")
        fileMenu.addItem(withTitle: "Export .ics…", action: #selector(expICS), keyEquivalent: "e")
        fileItem.submenu = fileMenu; main.addItem(fileItem)
        NSApp.mainMenu = main
    }
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let vc = CalWindowController(); mainController = vc; vc.showWindow(nil)
    }
    func application(_ application: NSApplication, open urls: [URL]) {
        if mainController == nil { let vc = CalWindowController(); mainController = vc; vc.showWindow(nil) }
        urls.filter { $0.pathExtension.lowercased() == "ics" }.forEach { mainController?.importICSFile($0) }
    }
    @objc private func newEv() { mainController?.newEventAction() }
    @objc private func impICS() { mainController?.importICSAction() }
    @objc private func expICS() { mainController?.exportICSAction() }
}

if CommandLine.arguments.contains("--selftest") { exit(CalSelfTest.run()) }
let app = NSApplication.shared; let delegate = CalAppDelegate(); app.delegate = delegate; app.setActivationPolicy(.regular); app.run()
