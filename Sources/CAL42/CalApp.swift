import AppKit
import Shared
import SharedContacts
import SwiftUI

// MARK: - Self-Test

enum CalSelfTest {
    static func run() -> Int32 {
        var passed = 0, failed = 0
        func check(_ ok: Bool, _ name: String) {
            if ok { passed += 1; print("PASS CAL42: \(name)") } else { failed += 1; print("FAIL CAL42: \(name)") }
        }

        let fixtureTitle = "Встреча 42"  // self-test data, not interface text
        let ev = CalEvent(id: "t1", title: fixtureTitle, startDate: Date(timeIntervalSince1970: 1797600000), endDate: Date(timeIntervalSince1970: 1797603600), location: "COM42", notes: "План", callURL: "com42://join/plan42", calendarName: "Work")
        let back = ICSCodec.parse(ICSCodec.export([ev]))
        check(back.count == 1 && back[0].title == "Встреча 42" && back[0].callURL == "com42://join/plan42", "ICS export/import roundtrip")
        CalInterchangeSelfTest.run(check)
        OFF42ContactsSelfTest.run(check)

        // Quick add: a phrase becomes title + time, as shown under the field before saving.
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "Europe/Vilnius")!
        cal.firstWeekday = 2
        let now = cal.date(from: DateComponents(year: 2026, month: 12, day: 19, hour: 14, minute: 24))! // Saturday
        func at(_ d: Int, _ h: Int, _ m: Int = 0) -> Date { cal.date(from: DateComponents(year: 2026, month: 12, day: d, hour: h, minute: m))! }
        func expect(_ phrase: String, _ title: String, _ start: Date, _ end: Date) {
            let r = QuickAddParser.parse(phrase, now: now, calendar: cal)
            check(r == QuickAddResult(title: title, start: start, end: end),
                  "quick add “\(phrase)” → \(r.map { "\($0.title) \($0.start) \($0.end)" } ?? "nil")")
        }
        expect("Lunch with Ira tomorrow at 13", "Lunch with Ira", at(20, 13), at(20, 14))
        expect("Обед с Ирой завтра в 13", "Обед с Ирой", at(20, 13), at(20, 14))
        expect("standup today 9:30 for 15 min", "Standup", at(19, 9, 30), at(19, 9, 45))
        expect("Review on Monday 3pm-4:30pm", "Review", at(21, 15), at(21, 16, 30))
        expect("Call with Max from 10 to 11:30 tomorrow", "Call with Max", at(20, 10), at(20, 11, 30))
        expect("Contract 17 next sat at 1 pm", "Contract 17", at(26, 13), at(26, 14))
        check(QuickAddParser.parse("   ") == nil, "quick add ignores an empty phrase")

        // Overlapping events share the column in lanes.
        let a = CalInstance(event: ev, start: at(21, 10), end: at(21, 11))
        var ev2 = ev; ev2.id = "t2"
        let b = CalInstance(event: ev2, start: at(21, 10, 30), end: at(21, 12))
        var ev3 = ev; ev3.id = "t3"
        let c = CalInstance(event: ev3, start: at(21, 13), end: at(21, 14))
        let lanes = CalTimeline.lanes([a, b, c])
        check(lanes.map(\.lane) == [0, 1, 0] && lanes.map(\.lanes) == [2, 2, 1], "overlapping events are laid out side by side")

        // Russian UI: every key has a row, and titles use the nominative month without "г.".
        let ru = Locale(identifier: "ru")
        let ruSamples: [(String, String)] = [("Today", "Сегодня"), ("Day", "День"), ("Week", "Неделя"), ("Month", "Месяц"),
                                             ("Year", "Год"), ("Event", "Событие"), ("Find event", "Найти событие"),
                                             ("Calendars", "Календари"), ("On this Mac", "На этом Mac"),
                                             ("Meetings", "Встречи"), ("Family", "Семья")]
        let wrong = ruSamples.filter { Localization.lookup($0.0, language: .ru) != $0.1 }.map(\.0)
        check(wrong.isEmpty, "Russian UI strings are localized \(wrong)")
        let names = CalStore.calendarCategories.map(\.name).filter { Localization.lookup($0, language: .ru) == $0 }
        check(names.isEmpty, "built-in calendar names are localized in Russian \(names)")
        let missing = cal42Strings.filter { $0.count != 3 || $0[1].isEmpty || $0[2].isEmpty }.map { $0.first ?? "" }
        check(missing.isEmpty, "every CAL42 string row has Russian and Turkish \(missing)")
        let dec = cal.date(from: DateComponents(year: 2026, month: 12, day: 19, hour: 12))!
        let title = CalFmt.monthTitle(dec, locale: ru)
        check(title == "Декабрь 2026", "Russian month title is “Декабрь 2026” (got “\(title)”)")
        let dayTitle = CalFmt.string(dec, "EEEEdMMMMyyyy", bareYear: true, locale: ru)
        check(!dayTitle.contains("г.") && dayTitle.contains("2026"), "Russian day title has no “г.” (got “\(dayTitle)”)")
        check(CalFmt.monthName(dec, locale: ru) == "Декабрь", "Russian month name is nominative and capitalized")
        check(CalFmt.monthTitle(dec, locale: Locale(identifier: "en_US")) == "December 2026", "English month title is “December 2026”")

        // Week/day view: the first visible hour label (drawn 7 pt above its line) fits under the day header,
        // and the last hours can scroll above the quick-add field.
        check(CalTimeline.topInset >= 8, "hour labels have room above the first visible hour line")
        check(CalTimeline.bottomInset >= 46 + 18 + 24, "timeline bottom inset clears the quick-add field")

        print("CAL42 self-test: \(passed)/\(passed + failed) passed")
        return failed == 0 ? 0 : 1
    }
}

// MARK: - App delegate and menus

final class CalAppDelegate: NSObject, NSApplicationDelegate {
    private var window: NSWindow?
    private var ui: CalUI { CalUI.shared }

    func applicationWillFinishLaunching(_ notification: Notification) {
        NSApp.mainMenu = buildMenu()
    }

    private func item(_ title: String, _ action: Selector?, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command,
                      target: AnyObject? = nil) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: action, keyEquivalent: key)
        it.keyEquivalentModifierMask = mods
        it.target = target ?? (action.map { responds($0) } == true ? self : nil)
        return it
    }

    private func responds(_ sel: Selector) -> Bool { self.responds(to: sel) }

    private func buildMenu() -> NSMenu {
        let main = NSMenu()
        func top(_ title: String, _ items: [NSMenuItem]) -> NSMenu {
            let m = NSMenu(title: title)
            items.forEach { m.addItem($0) }
            let holder = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            holder.submenu = m
            main.addItem(holder)
            return m
        }

        _ = top("CAL42", [
            item(L("About CAL42"), #selector(NSApplication.orderFrontStandardAboutPanel(_:)), target: NSApp),
        ] + AppUpdate.shared.menuItems() + [
            .separator(),
            item(L("Settings…"), #selector(showSettings), ","),
            .separator(),
            item(L("Hide CAL42"), #selector(NSApplication.hide(_:)), "h", target: NSApp),
            item(L("Quit CAL42"), #selector(NSApplication.terminate(_:)), "q", target: NSApp),
        ])
        _ = top(L("File"), [
            item(L("New Event"), #selector(newEvent), "n"),
            item(L("Quick Add…"), #selector(quickAdd), "n", [.command, .option]),
            .separator(),
            item(L("Import .ics…"), #selector(importICS), "o"),
            item(L("Export .ics…"), #selector(exportICS), "e", [.command, .shift]),
            item(L("Export Event…"), #selector(exportEvent)),
            .separator(),
            item(L("Close Window"), #selector(NSWindow.performClose(_:)), "w"),
        ])
        let find = item(L("Find Event"), #selector(findEvent), "f")
        let findK = item(L("Find Event"), #selector(findEvent), "k")
        findK.isHidden = true
        findK.allowsKeyEquivalentWhenHidden = true
        _ = top(L("Edit"), [
            item(L("Undo"), Selector(("undo:")), "z"),
            item(L("Redo"), Selector(("redo:")), "z", [.command, .shift]),
            .separator(),
            item(L("Cut"), #selector(NSText.cut(_:)), "x"),
            item(L("Copy"), #selector(NSText.copy(_:)), "c"),
            item(L("Paste"), #selector(NSText.paste(_:)), "v"),
            item(L("Select All"), #selector(NSText.selectAll(_:)), "a"),
            .separator(),
            find, findK,
        ])
        var view: [NSMenuItem] = CalDisplayMode.allCases.map { m in
            let it = item(m.title, #selector(setMode(_:)), "\(m.rawValue)")
            it.tag = m.rawValue
            return it
        }
        let palette = item(L("Commands…"), #selector(CommandPalette.showCommandPaletteAction(_:)), "o", [.command, .shift],
                           target: CommandPalette.shared)
        view += [
            .separator(),
            item(L("Today"), #selector(goToday), "t"),
            item(L("Previous"), #selector(goPrevious), String(UnicodeScalar(NSLeftArrowFunctionKey)!)),
            item(L("Next"), #selector(goNext), String(UnicodeScalar(NSRightArrowFunctionKey)!)),
            .separator(),
            palette,
            .separator(),
            item(L("Show Sidebar"), #selector(NSSplitViewController.toggleSidebar(_:)), "s", [.command, .control]),
        ]
        _ = top(L("View"), view)
        let win = top(L("Window"), [
            item(L("Minimize"), #selector(NSWindow.performMiniaturize(_:)), "m"),
            item(L("Zoom"), #selector(NSWindow.performZoom(_:))),
        ])
        NSApp.windowsMenu = win
        return main
    }

    @objc private func showSettings() { CalSettingsWindow.show() }
    @objc private func newEvent() { window?.makeKeyAndOrderFront(nil); ui.newEvent() }
    @objc private func quickAdd() { ui.focusQuickAdd = true }
    @objc private func importICS() { CalFiles.importICS() }
    @objc private func exportICS() { CalFiles.exportICS() }
    @objc private func exportEvent() { if let ev = CalFiles.openEvent { CalFiles.exportEvent(ev) } }
    @objc private func findEvent() { ui.focusSearch = true }
    @objc private func setMode(_ sender: NSMenuItem) { if let m = CalDisplayMode(rawValue: sender.tag) { ui.mode = m } }
    @objc private func goToday() { ui.goToday() }
    @objc private func goPrevious() { ui.shift(-1) }
    @objc private func goNext() { ui.shift(1) }

    @objc func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if item.action == #selector(setMode(_:)) { item.state = item.tag == ui.mode.rawValue ? .on : .off }
        if item.action == #selector(exportEvent) { return CalFiles.openEvent != nil }
        return true
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 800),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "CAL42"
        win.titleVisibility = .hidden
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 900, height: 580)
        win.contentViewController = NSHostingController(rootView: CalRootView())
        win.setFrameAutosaveName("CAL42Main")
        if win.frame.width < 900 { win.setContentSize(NSSize(width: 1280, height: 800)) }
        win.center()
        win.makeKeyAndOrderFront(nil)
        self.window = win
        CalStore.shared.undoManager = win.undoManager
        CalSync.shared.startIfEnabled()
        OFF42SystemContactsSync.shared.startIfEnabled()

        let env = ProcessInfo.processInfo.environment
        DebugSnapshot.scheduleIfRequested {
            // K42_CAL_MODE=day|week|month|year, K42_CAL_QUICK="phrase", K42_CAL_POPOVER=1 (with K42_SNAPSHOT_POPOVER=1).
            if let m = env["K42_CAL_MODE"], let mode = ["day": CalDisplayMode.day, "week": .week, "month": .month, "year": .year][m] {
                CalUI.shared.mode = mode
            }
            if let q = env["K42_CAL_QUICK"] { CalUI.shared.quickText = q }
            if env["K42_CAL_POPOVER"] == "1" { CalUI.shared.openFirstEventForSnapshot() }
            if env["K42_CAL_SETTINGS"] == "1" { CalSettingsWindow.show() }
        }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        for u in urls {
            if u.pathExtension.lowercased() == "ics" { CalStore.shared.importICS(u); continue }
            // cal42://new?title=…&attendee=… (EML42 sender card “Meeting”).
            if u.scheme == "cal42", let comps = URLComponents(url: u, resolvingAgainstBaseURL: false) {
                let q = Dictionary((comps.queryItems ?? []).map { ($0.name, $0.value ?? "") }, uniquingKeysWith: { a, _ in a })
                ui.newEvent()
                if let key = ui.popoverKey?.split(separator: "@").first.map(String.init),
                   var ev = CalStore.shared.events.first(where: { $0.id == key }) {
                    if let t = q["title"], !t.isEmpty { ev.title = t }
                    if let a = q["attendee"], !a.isEmpty { ev.attendees = [a] }
                    CalStore.shared.upsert(ev)
                    ui.popoverKey = nil
                    ui.open(CalInstance(event: ev, start: ev.startDate, end: ev.endDate), editing: true)
                }
            }
        }
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main
enum Cal42Entry {
    static func main() {
        Localization.register(rows: cal42Strings)
        if CommandLine.arguments.contains("--selftest") { exit(CalSelfTest.run()) }
        let app = NSApplication.shared
        let delegate = CalAppDelegate()
        app.delegate = delegate
        app.setActivationPolicy(.regular)
        app.run()
    }
}
