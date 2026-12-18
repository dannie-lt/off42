import AppKit
import Foundation
import UniformTypeIdentifiers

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
            out += "BEGIN:VEVENT\r\n"
            out += "UID:\(ev.id)\r\n"
            out += "SUMMARY:\(ev.title.replacingOccurrences(of: ",", with: "\\,"))\r\n"
            out += "DTSTART:\(icsFmt.string(from: ev.startDate))\r\n"
            out += "DTEND:\(icsFmt.string(from: ev.endDate))\r\n"
            if !ev.location.isEmpty { out += "LOCATION:\(ev.location)\r\n" }
            if !ev.notes.isEmpty { out += "DESCRIPTION:\(ev.notes.replacingOccurrences(of: "\n", with: "\\n"))\r\n" }
            if !ev.callURL.isEmpty { out += "URL:\(ev.callURL)\r\n" }
            out += "END:VEVENT\r\n"
        }
        out += "END:VCALENDAR\r\n"
        return out
    }

    static func parse(_ input: String) -> [CalEvent] {
        let norm = input.replacingOccurrences(of: "\r\n", with: "\n")
        var list: [CalEvent] = []
        var cur: CalEvent? = nil
        for line in norm.split(separator: "\n").map({ $0.trimmingCharacters(in: .whitespaces) }) {
            if line == "BEGIN:VEVENT" {
                cur = CalEvent(id: UUID().uuidString, title: "(Untitled)", startDate: Date(), endDate: Date().addingTimeInterval(3600), location: "", notes: "", callURL: "", calendarName: "Imported")
            } else if line == "END:VEVENT", let ev = cur {
                list.append(ev)
                cur = nil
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
        if digits.count >= 14 {
            let clean = String(digits.prefix(8)) + "T" + String(digits.dropFirst(8).prefix(6))
            return icsFmt.date(from: clean)
        }
        return nil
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
        guard let data = try? Data(contentsOf: url),
              let arr = try? JSONDecoder().decode([CalEvent].self, from: data) else { return }
        events = arr.sorted { $0.startDate < $1.startDate }
    }

    func save() {
        events.sort { $0.startDate < $1.startDate }
        if let data = try? JSONEncoder().encode(events) { try? data.write(to: url, options: .atomic) }
    }

    private func seedWelcome() {
        let now = Date()
        events = [
            CalEvent(
                id: "cal-welcome-1",
                title: "OFF42 Team Standup",
                startDate: now.addingTimeInterval(1800),
                endDate: now.addingTimeInterval(5400),
                location: "COM42 Video Call",
                notes: "Нажмите «Join Call in COM42» чтобы сразу открыть комнату звонка.",
                callURL: "com42://join/daily-standup",
                calendarName: "Work"
            )
        ]
        save()
    }
}

// MARK: - Main Calendar Window

final class CalWindowController: NSWindowController, NSTableViewDataSource, NSTableViewDelegate {
    private let store = CalStore.shared
    private var selectedDate = Date()
    private var showAllUpcoming = true
    private var visibleEvents: [CalEvent] = []
    private var selectedEvent: CalEvent?

    private let datePicker = NSDatePicker()
    private let scopeSegment = NSSegmentedControl(labels: ["All Upcoming", "Selected Day"], trackingMode: .selectOne, target: nil, action: nil)
    private let tableView = NSTableView()

    // Editor fields
    private let titleField = NSTextField()
    private let startPicker = NSDatePicker()
    private let endPicker = NSDatePicker()
    private let locationField = NSTextField()
    private let callURLField = NSTextField()
    private let notesView = NSTextView()
    private let joinCallBtn = NSButton(title: "Join Call in COM42", target: nil, action: nil)

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1120, height: 700),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "CAL42 — Calendar"
        win.minSize = NSSize(width: 820, height: 520)
        win.center()
        super.init(window: win)
        buildUI()
        reloadAll()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    private func buildUI() {
        guard let root = window?.contentView else { return }

        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(split)

        // Left Sidebar: Graphical Calendar + Import/Export .ics
        let leftPane = NSVisualEffectView()
        leftPane.material = .sidebar
        leftPane.blendingMode = .behindWindow

        datePicker.datePickerStyle = .clockAndCalendar
        datePicker.datePickerElements = [.yearMonthDay]
        datePicker.dateValue = selectedDate
        datePicker.target = self
        datePicker.action = #selector(datePicked(_:))

        let newBtn = NSButton(title: "+ New Event", target: self, action: #selector(newEventAction))
        let importBtn = NSButton(title: "Import .ics…", target: self, action: #selector(importICSAction))
        let exportBtn = NSButton(title: "Export .ics…", target: self, action: #selector(exportICSAction))
        [newBtn, importBtn, exportBtn].forEach { $0.bezelStyle = .rounded }

        let leftStack = NSStackView(views: [datePicker, newBtn, importBtn, exportBtn, NSView()])
        leftStack.orientation = .vertical
        leftStack.alignment = .centerX
        leftStack.spacing = 10
        leftStack.translatesAutoresizingMaskIntoConstraints = false
        leftPane.addSubview(leftStack)
        NSLayoutConstraint.activate([
            leftStack.topAnchor.constraint(equalTo: leftPane.topAnchor, constant: 38),
            leftStack.leadingAnchor.constraint(equalTo: leftPane.leadingAnchor, constant: 12),
            leftStack.trailingAnchor.constraint(equalTo: leftPane.trailingAnchor, constant: -12),
            leftStack.bottomAnchor.constraint(equalTo: leftPane.bottomAnchor, constant: -12),
            newBtn.widthAnchor.constraint(equalTo: leftStack.widthAnchor),
            importBtn.widthAnchor.constraint(equalTo: leftStack.widthAnchor),
            exportBtn.widthAnchor.constraint(equalTo: leftStack.widthAnchor),
            leftPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 210),
            leftPane.widthAnchor.constraint(lessThanOrEqualToConstant: 260),
        ])

        // Middle: Agenda List
        let midPane = NSView()
        scopeSegment.selectedSegment = 0
        scopeSegment.target = self
        scopeSegment.action = #selector(scopeChanged(_:))
        scopeSegment.translatesAutoresizingMaskIntoConstraints = false

        let col = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("ev"))
        col.width = 300
        tableView.addTableColumn(col)
        tableView.headerView = nil
        tableView.rowHeight = 58
        tableView.dataSource = self
        tableView.delegate = self
        let listScroll = NSScrollView()
        listScroll.documentView = tableView
        listScroll.hasVerticalScroller = true
        listScroll.translatesAutoresizingMaskIntoConstraints = false

        midPane.addSubview(scopeSegment)
        midPane.addSubview(listScroll)
        NSLayoutConstraint.activate([
            scopeSegment.topAnchor.constraint(equalTo: midPane.topAnchor, constant: 34),
            scopeSegment.leadingAnchor.constraint(equalTo: midPane.leadingAnchor, constant: 10),
            scopeSegment.trailingAnchor.constraint(equalTo: midPane.trailingAnchor, constant: -10),
            listScroll.topAnchor.constraint(equalTo: scopeSegment.bottomAnchor, constant: 10),
            listScroll.leadingAnchor.constraint(equalTo: midPane.leadingAnchor),
            listScroll.trailingAnchor.constraint(equalTo: midPane.trailingAnchor),
            listScroll.bottomAnchor.constraint(equalTo: midPane.bottomAnchor),
            midPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 280),
        ])

        // Right: Event Details & COM42 Call Launcher
        let rightPane = NSView()
        titleField.placeholderString = "Event Title"
        titleField.font = .systemFont(ofSize: 16, weight: .semibold)
        startPicker.datePickerStyle = .textFieldAndStepper
        startPicker.datePickerElements = [.yearMonthDay, .hourMinute]
        endPicker.datePickerStyle = .textFieldAndStepper
        endPicker.datePickerElements = [.yearMonthDay, .hourMinute]
        locationField.placeholderString = "Location"
        callURLField.placeholderString = "Meeting link (com42://join/... or https://...)"

        let addCallBtn = NSButton(title: "Add COM42 Call Link", target: self, action: #selector(addCOM42LinkAction))
        addCallBtn.bezelStyle = .rounded
        joinCallBtn.bezelStyle = .rounded
        joinCallBtn.image = NSImage(systemSymbolName: "video.fill", accessibilityDescription: "Join")
        joinCallBtn.imagePosition = .imageLeading
        joinCallBtn.target = self
        joinCallBtn.action = #selector(joinCallAction)
        let callRow = NSStackView(views: [addCallBtn, joinCallBtn, NSView()])
        callRow.orientation = .horizontal
        callRow.spacing = 8

        notesView.isRichText = false
        notesView.font = .systemFont(ofSize: 13)
        let notesScroll = NSScrollView()
        notesScroll.documentView = notesView
        notesScroll.borderType = .bezelBorder
        notesScroll.hasVerticalScroller = true

        let saveBtn = NSButton(title: "Save Changes", target: self, action: #selector(saveEventAction))
        let delBtn = NSButton(title: "Delete Event", target: self, action: #selector(deleteEventAction))
        [saveBtn, delBtn].forEach { $0.bezelStyle = .rounded }
        let actionRow = NSStackView(views: [saveBtn, delBtn, NSView()])
        actionRow.orientation = .horizontal
        actionRow.spacing = 8

        let form = NSStackView(views: [
            NSTextField(labelWithString: "Event Details"), titleField,
            NSTextField(labelWithString: "Starts"), startPicker,
            NSTextField(labelWithString: "Ends"), endPicker,
            NSTextField(labelWithString: "Location"), locationField,
            NSTextField(labelWithString: "Video Call Link"), callURLField, callRow,
            NSTextField(labelWithString: "Notes"), notesScroll, actionRow
        ])
        form.orientation = .vertical
        form.alignment = .leading
        form.spacing = 8
        form.translatesAutoresizingMaskIntoConstraints = false
        rightPane.addSubview(form)
        NSLayoutConstraint.activate([
            form.topAnchor.constraint(equalTo: rightPane.topAnchor, constant: 34),
            form.leadingAnchor.constraint(equalTo: rightPane.leadingAnchor, constant: 18),
            form.trailingAnchor.constraint(equalTo: rightPane.trailingAnchor, constant: -18),
            form.bottomAnchor.constraint(equalTo: rightPane.bottomAnchor, constant: -14),
            titleField.widthAnchor.constraint(equalTo: form.widthAnchor),
            locationField.widthAnchor.constraint(equalTo: form.widthAnchor),
            callURLField.widthAnchor.constraint(equalTo: form.widthAnchor),
            notesScroll.widthAnchor.constraint(equalTo: form.widthAnchor),
            notesScroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 120),
            rightPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 360),
        ])

        split.addArrangedSubview(leftPane)
        split.addArrangedSubview(midPane)
        split.addArrangedSubview(rightPane)
        NSLayoutConstraint.activate([
            split.topAnchor.constraint(equalTo: root.topAnchor),
            split.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            split.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            split.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        ])
    }

    func reloadAll() {
        if showAllUpcoming {
            visibleEvents = store.events
        } else {
            let cal = Calendar.current
            visibleEvents = store.events.filter { cal.isDate($0.startDate, inSameDayAs: selectedDate) }
        }
        tableView.reloadData()
        if let sel = selectedEvent, let idx = visibleEvents.firstIndex(where: { $0.id == sel.id }) {
            tableView.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false)
            populateEditor(visibleEvents[idx])
        } else if let first = visibleEvents.first {
            tableView.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            populateEditor(first)
        } else {
            selectedEvent = nil
            titleField.stringValue = ""
            locationField.stringValue = ""
            callURLField.stringValue = ""
            notesView.string = ""
            joinCallBtn.isEnabled = false
        }
    }

    private func populateEditor(_ ev: CalEvent) {
        selectedEvent = ev
        titleField.stringValue = ev.title
        startPicker.dateValue = ev.startDate
        endPicker.dateValue = ev.endDate
        locationField.stringValue = ev.location
        callURLField.stringValue = ev.callURL
        notesView.string = ev.notes
        joinCallBtn.isEnabled = !ev.callURL.trimmingCharacters(in: .whitespaces).isEmpty
    }

    func importICSFile(_ url: URL) {
        guard let str = try? String(contentsOf: url, encoding: .utf8) else { return }
        let parsed = ICSCodec.parse(str)
        for ev in parsed where !store.events.contains(where: { $0.id == ev.id }) {
            store.events.append(ev)
        }
        store.save()
        reloadAll()
    }

    // MARK: - Actions

    @objc private func datePicked(_ sender: NSDatePicker) {
        selectedDate = sender.dateValue
        if !showAllUpcoming { reloadAll() }
    }

    @objc private func scopeChanged(_ sender: NSSegmentedControl) {
        showAllUpcoming = (sender.selectedSegment == 0)
        reloadAll()
    }

    @objc func newEventAction() {
        let ev = CalEvent(
            id: UUID().uuidString,
            title: "New Event",
            startDate: selectedDate,
            endDate: selectedDate.addingTimeInterval(3600),
            location: "",
            notes: "",
            callURL: "",
            calendarName: "Personal"
        )
        store.events.append(ev)
        store.save()
        selectedEvent = ev
        reloadAll()
    }

    @objc private func addCOM42LinkAction() {
        let slug = titleField.stringValue.lowercased().filter { $0.isLetter || $0.isNumber }
        let room = slug.isEmpty ? "meet-\(Int.random(in: 100...999))" : "\(slug)-\(Int.random(in: 10...99))"
        callURLField.stringValue = "com42://join/\(room)"
        joinCallBtn.isEnabled = true
        saveEventAction()
    }

    @objc private func joinCallAction() {
        let raw = callURLField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines)
        guard let url = URL(string: raw) else { return }
        NSWorkspace.shared.open(url)
    }

    @objc private func saveEventAction() {
        guard let sel = selectedEvent, let idx = store.events.firstIndex(where: { $0.id == sel.id }) else { return }
        store.events[idx].title = titleField.stringValue.isEmpty ? "(Untitled)" : titleField.stringValue
        store.events[idx].startDate = startPicker.dateValue
        store.events[idx].endDate = max(startPicker.dateValue.addingTimeInterval(300), endPicker.dateValue)
        store.events[idx].location = locationField.stringValue
        store.events[idx].callURL = callURLField.stringValue
        store.events[idx].notes = notesView.string
        store.save()
        selectedEvent = store.events[idx]
        reloadAll()
    }

    @objc private func deleteEventAction() {
        guard let sel = selectedEvent else { return }
        store.events.removeAll { $0.id == sel.id }
        store.save()
        selectedEvent = nil
        reloadAll()
    }

    @objc func importICSAction() {
        let p = NSOpenPanel()
        p.allowedContentTypes = [UTType(filenameExtension: "ics") ?? .data]
        if p.runModal() == .OK, let u = p.url { importICSFile(u) }
    }

    @objc func exportICSAction() {
        let p = NSSavePanel()
        p.nameFieldStringValue = "CAL42-calendar.ics"
        if p.runModal() == .OK, let u = p.url {
            try? ICSCodec.export(store.events).write(to: u, atomically: true, encoding: .utf8)
        }
    }

    // MARK: - Table

    func numberOfRows(in tableView: NSTableView) -> Int { visibleEvents.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let ev = visibleEvents[row]
        let cell = NSTableCellView()
        let df = DateFormatter()
        df.dateStyle = .medium
        df.timeStyle = .short
        let badge = ev.callURL.isEmpty ? "" : " 🎥"
        let t = NSTextField(labelWithString: "\(ev.title)\(badge)")
        t.font = .systemFont(ofSize: 13, weight: .semibold)
        let sub = NSTextField(labelWithString: "\(df.string(from: ev.startDate))  •  \(ev.calendarName)")
        sub.font = .systemFont(ofSize: 11)
        sub.textColor = .secondaryLabelColor
        let st = NSStackView(views: [t, sub])
        st.orientation = .vertical
        st.alignment = .leading
        st.spacing = 2
        st.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(st)
        NSLayoutConstraint.activate([
            st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 10),
            st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -10),
            st.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        let r = tableView.selectedRow
        if visibleEvents.indices.contains(r) { populateEditor(visibleEvents[r]) }
    }
}

// MARK: - Self-Test & AppDelegate

enum CalSelfTest {
    static func run() -> Int32 {
        let ev = CalEvent(id: "t1", title: "Встреча 42", startDate: Date(timeIntervalSince1970: 1797600000), endDate: Date(timeIntervalSince1970: 1797603600), location: "COM42", notes: "План", callURL: "com42://join/plan42", calendarName: "Work")
        let ics = ICSCodec.export([ev])
        let back = ICSCodec.parse(ics)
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
        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "CAL42")
        appMenu.addItem(withTitle: "Quit CAL42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)
        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(withTitle: "New Event", action: #selector(newEv), keyEquivalent: "n")
        fileMenu.addItem(withTitle: "Import .ics…", action: #selector(impICS), keyEquivalent: "o")
        fileMenu.addItem(withTitle: "Export .ics…", action: #selector(expICS), keyEquivalent: "e")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)
        NSApp.mainMenu = main
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let vc = CalWindowController()
        mainController = vc
        vc.showWindow(nil)
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        if mainController == nil {
            let vc = CalWindowController(); mainController = vc; vc.showWindow(nil)
        }
        urls.filter { $0.pathExtension.lowercased() == "ics" }.forEach { mainController?.importICSFile($0) }
    }

    @objc private func newEv() { mainController?.newEventAction() }
    @objc private func impICS() { mainController?.importICSAction() }
    @objc private func expICS() { mainController?.exportICSAction() }
}

if CommandLine.arguments.contains("--selftest") { exit(CalSelfTest.run()) }
let app = NSApplication.shared
let delegate = CalAppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
