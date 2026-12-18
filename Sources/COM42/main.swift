import AppKit
import Foundation

enum ComSelfTest {
    static func run() -> Int32 {
        var passed = 0, failed = 0
        func check(_ cond: Bool, _ msg: String) {
            if cond { passed += 1; print("PASS COM42: \(msg)") }
            else { failed += 1; print("FAIL COM42: \(msg)") }
        }
        check(ComStore.parseInviteSlug("https://meet.off42.app/join/team-42") == "team-42", "Web invite URL parsed")
        check(ComStore.parseInviteSlug("com42://join/standup_1?guest=1") == "standup_1", "Deep link com42:// parsed")
        let room = ComRoom(id: "room-selftest", slug: "selftest-room", title: "SelfTest", kind: .meeting, participants: [])
        check(ComStore.shared.inviteLink(for: room).hasSuffix("/join/selftest-room"), "Invite link formatted cleanly")
        print("COM42 self-test: \(passed)/\(passed + failed) passed")
        return failed == 0 ? 0 : 1
    }
}

final class ComAppDelegate: NSObject, NSApplicationDelegate {
    private var mainController: ComWindowController?

    func applicationWillFinishLaunching(_ notification: Notification) {
        let main = NSMenu()
        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "COM42")
        appMenu.addItem(withTitle: "О программе COM42", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Завершить COM42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)

        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "Файл")
        fileMenu.addItem(withTitle: "Новая встреча", action: #selector(newRoomMenu), keyEquivalent: "n")
        fileMenu.addItem(withTitle: "Войти по ссылке…", action: #selector(joinLinkMenu), keyEquivalent: "j")
        fileMenu.addItem(withTitle: "Настройки…", action: #selector(settingsMenu), keyEquivalent: ",")
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: "Закрыть окно", action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)

        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: "Правка")
        editMenu.addItem(withTitle: "Отменить", action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: "Повторить", action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: "Вырезать", action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: "Копировать", action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: "Вставить", action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: "Выделить всё", action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = editMenu
        main.addItem(editItem)

        let winItem = NSMenuItem()
        let winMenu = NSMenu(title: "Окно")
        winMenu.addItem(withTitle: "Свернуть", action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winItem.submenu = winMenu
        main.addItem(winItem)

        NSApp.mainMenu = main
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        LocalCallServer.shared.start()
        NSApp.activate(ignoringOtherApps: true)
        let vc = ComWindowController()
        mainController = vc
        vc.showWindow(nil)
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        if mainController == nil {
            let vc = ComWindowController()
            mainController = vc
            vc.showWindow(nil)
        }
        for url in urls {
            if let slug = ComStore.parseInviteSlug(url.absoluteString) {
                mainController?.joinRoom(slug: slug, autoStartCall: true)
            }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag {
            if mainController == nil { mainController = ComWindowController() }
            mainController?.showWindow(nil)
            mainController?.window?.makeKeyAndOrderFront(nil)
        }
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool {
        return true
    }

    func applicationWillTerminate(_ notification: Notification) {
        if ComAppState.shared.inCallRoomSlug != nil {
            ComAppState.shared.endActiveCall(sendCancel: true)
        }
        LocalCallServer.shared.stop()
    }

    @objc private func newRoomMenu() { mainController?.newRoomAction() }
    @objc private func joinLinkMenu() { mainController?.joinByLinkAction() }
    @objc private func settingsMenu() { mainController?.serverSettingsAction() }
}

if CommandLine.arguments.contains("--selftest") {
    exit(ComSelfTest.run())
}

let app = NSApplication.shared
let delegate = ComAppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
