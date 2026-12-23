import AppKit
import Shared
import SharedContacts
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
        let fixtureTitle = "SelfTest"  // self-test data, not interface text
        let room = ComRoom(id: "room-selftest", slug: "selftest-room", title: fixtureTitle, kind: .meeting, participants: [])
        check(ComStore.shared.inviteLink(for: room).hasSuffix("/join/selftest-room"), "Invite link formatted cleanly")
        var meeting = room
        let longMeetingName = "Длинное название встречи + повестка & план #1? " + String(repeating: "Отчёт ", count: 12) + "2026"
        meeting.title = longMeetingName
        meeting.slug = ComStore.meetingSlug(for: meeting.title)
        meeting.hostToken = "test-secret"
        let invitation = ComStore.shared.inviteLink(for: meeting)
        let embed = ComStore.shared.embedCallURL(for: meeting)?.absoluteString ?? ""
        check(meeting.slug.utf8.count <= 80 && meeting.slug.allSatisfy(\.isASCII)
              && ComStore.parseInviteSlug(invitation) == meeting.slug
              && ComStore.parseInviteTitle(invitation) == meeting.title && ComStore.parseInviteTitle(embed) == meeting.title
              && !invitation.contains("test-secret") && embed.contains("&hk=test-secret"), "Meeting title survives the guest link and host URL without sharing the host key")
        meeting.kind = .direct
        check(!ComStore.shared.inviteLink(for: meeting).contains("#"), "Private contact names stay out of invitations")
        let ics = ICSSummary.parse("BEGIN:VEVENT\nSUMMARY:Project call\nDTSTART;TZID=Europe/Vilnius:20270114T150000\nDTEND:20270114T160000\nEND:VEVENT")
        check(ics?.title == "Project call" && ics?.start != nil && ics?.end != nil, "Calendar invitation card reads title and times")
        check(Off42Apps.app(for: "DOCX")?.name == "DOC42" && Off42Apps.app(for: "ics")?.name == "CAL42" && Off42Apps.app(for: "zip") == nil,
              "Chat file cards name the OFF42 app that opens them")
        check(ComRootView.meetingLink(in: "Join:\nhttps://com.off42.cc/join/abc-1") != nil && ComRootView.meetingLink(in: "hello") == nil,
              "Meeting links in messages become cards")
        // Call buttons use the SF names the Apple set maps to a handset and a video camera, never a smartphone/photo camera.
        let callIcons = [ComIcon.appleName(for: .voice), ComIcon.appleName(for: .video)]
        check(callIcons == ["phone", "video"] && !callIcons.contains { ["iphone", "camera", "candybarphone"].contains($0 ?? "") },
              "Voice and video call icons are the phone handset and the video camera")
        // Call events stored in one language are shown in the current one (chat line and chat-list preview).
        check(ComSystemText.display("Missed voice call", language: .ru) == "Пропущенный голосовой звонок"
              && ComSystemText.display("Пропущенный видеозвонок", language: .ru) == "Пропущенный видеозвонок"
              && ComSystemText.display("Irina left the call", language: .ru) == "Irina вышел из звонка"
              && ComSystemText.display("Stand approved", language: .ru) == "Stand approved",
              "Missed-call and call-event texts are localised for display")
        check(ComSystemText.display("Пропущенный голосовой звонок", language: .en) == "Missed voice call"
              && ComSystemText.missedCall("Missed video call") == false && ComSystemText.missedCall("Missed voice call") == true
              && ComSystemText.missedCall("hello") == nil,
              "Missed calls are recognised in any language")
        // Files from a call: another person chose the name, so it can neither leave the folder nor replace a file.
        let drop = FileManager.default.temporaryDirectory.appendingPathComponent("com42-files-\(UUID().uuidString)", isDirectory: true)
        try? FileManager.default.createDirectory(at: drop, withIntermediateDirectories: true)
        let saved = ["../../plan.pdf", "plan.pdf", ".hidden", "plan.pdf"].compactMap { try? ComFileSaver.save(Data($0.utf8), name: $0, in: drop) }
        check(saved.map(\.lastPathComponent) == ["_.._plan.pdf", "plan.pdf", "hidden", "plan 2.pdf"]
              && saved.allSatisfy { $0.deletingLastPathComponent().path == drop.path }
              && (try? saved[1].resourceValues(forKeys: [.quarantinePropertiesKey]).quarantineProperties?[kLSQuarantineAgentNameKey as String] as? String) == "COM42",
              "Files from a call stay in the chosen folder, replace nothing and carry the download mark")
        check(ComSpeech.matches(saved[1], sha256: "0b5ba5ac5a9da4ca0a6a4fe8bd1c1d9e4c2b7b3f6d0a7f0000000000000000ff") == false, "A speech model with a wrong checksum is refused")
        try? FileManager.default.removeItem(at: drop)
        for (name, ok) in AppUpdateSelfTest.checks() { check(ok, name) }
        // With the model at hand: COM42_SPEECH_TEST=<folder with the model>, COM42_SPEECH_SOUND=<16 kHz mono 16-bit>, COM42_SPEECH_TEXT=<a word in it>.
        let env = ProcessInfo.processInfo.environment
        if let models = env["COM42_SPEECH_TEST"], let sound = env["COM42_SPEECH_SOUND"].flatMap({ try? Data(contentsOf: URL(fileURLWithPath: $0)) }), let word = env["COM42_SPEECH_TEXT"] {
            ComSpeech.shared.folder = URL(fileURLWithPath: models, isDirectory: true)
            var heard: String?, silent: String?
            ComSpeech.shared.recognize(sound) { heard = (try? $0.get()) ?? "" }
            ComSpeech.shared.recognize(Data(count: 64_000)) { silent = (try? $0.get()) ?? "failed" }
            let until = Date().addingTimeInterval(60)
            while silent == nil, Date() < until { RunLoop.main.run(until: Date().addingTimeInterval(0.05)) }
            ComSpeech.shared.quit()
            check(heard?.contains(word) == true && silent == "", "Speech is recognised on this Mac, silence gives no words")
        } else { print("SKIP: speech recognition (no model given)") }
        let onSel = ComRoomAvatar.colors(tint: .blue, onSelection: true)
        check(onSel.ink == .white && ComRoomAvatar.colors(tint: .blue, onSelection: false).ink != .white,
              "Avatar initials turn white on a selected chat row")
        // The organizer's host key goes to the call page only in the URL fragment (never sent to a server), and the
        // account token only as a page global.
        let hosted = ComRoom(id: "room-hk", slug: "hk-room", title: fixtureTitle, kind: .meeting, participants: [], hostToken: "abc123")
        let callURL = ComStore.shared.embedCallURL(for: hosted)
        check(callURL?.fragment == "title=SelfTest&hk=abc123" && callURL?.query?.contains("abc123") == false
              && ComStore.shared.inviteLink(for: hosted).hasSuffix("/join/hk-room#title=SelfTest"),
              "Call page gets the host key in the fragment, not the query")
        check(CallWebView.bearerScript("h.p.s") == "window.COM42_BEARER=\"h.p.s\";" && CallWebView.bearerScript("") == nil,
              "Call page receives the account token as a script global")
        check(OFF42AccountStore.secondsLeft("e30.eyJleHAiOjB9.x") < 0 && OFF42AccountStore.secondsLeft("garbage") == 0,
              "Access token expiry is read from the token")
        ComInterchangeSelfTest.run { name, ok in check(ok, name) }
        ComSafetySelfTest.run { ok, name in check(ok, name) }
        ComTermsSelfTest.run { ok, name in check(ok, name) }
        OFF42ContactsSelfTest.run { ok, name in check(ok, name) }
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
        appMenu.addItem(withTitle: L("About COM42"), action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        AppUpdate.shared.isBusy = { ComAppState.shared.inCallRoomSlug != nil }
        AppUpdate.shared.add(to: appMenu)
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: L("Quit COM42"), action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)

        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: L("File"))
        fileMenu.addItem(withTitle: L("New Meeting"), action: #selector(newRoomMenu), keyEquivalent: "n")
        fileMenu.addItem(withTitle: L("Join by Link…"), action: #selector(joinLinkMenu), keyEquivalent: "j")
        fileMenu.addItem(withTitle: L("Settings…"), action: #selector(settingsMenu), keyEquivalent: ",")
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: L("Schedule Call…"), action: #selector(scheduleCallMenu), keyEquivalent: "")
        let exportChat = NSMenuItem(title: L("Export Chat"), action: nil, keyEquivalent: "")
        let exportChatMenu = NSMenu(title: L("Export Chat"))
        exportChatMenu.addItem(withTitle: L("Plain Text (.txt)…"), action: #selector(exportChatTextMenu), keyEquivalent: "")
        exportChatMenu.addItem(withTitle: L("PDF…"), action: #selector(exportChatPDFMenu), keyEquivalent: "")
        exportChat.submenu = exportChatMenu
        fileMenu.addItem(exportChat)
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: OFF42ContactFiles.importTitle, action: #selector(importContactsMenu), keyEquivalent: "")
        fileMenu.addItem(withTitle: OFF42ContactFiles.exportTitle, action: #selector(exportContactsMenu), keyEquivalent: "")
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: L("Close Window"), action: #selector(NSWindow.performClose(_:)), keyEquivalent: "w")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)

        let editItem = NSMenuItem()
        let editMenu = NSMenu(title: L("Edit"))
        editMenu.addItem(withTitle: L("Undo"), action: Selector(("undo:")), keyEquivalent: "z")
        editMenu.addItem(withTitle: L("Redo"), action: Selector(("redo:")), keyEquivalent: "Z")
        editMenu.addItem(.separator())
        editMenu.addItem(withTitle: L("Cut"), action: #selector(NSText.cut(_:)), keyEquivalent: "x")
        editMenu.addItem(withTitle: L("Copy"), action: #selector(NSText.copy(_:)), keyEquivalent: "c")
        editMenu.addItem(withTitle: L("Paste"), action: #selector(NSText.paste(_:)), keyEquivalent: "v")
        editMenu.addItem(withTitle: L("Select All"), action: #selector(NSText.selectAll(_:)), keyEquivalent: "a")
        editItem.submenu = editMenu
        main.addItem(editItem)

        let viewItem = NSMenuItem()
        let viewMenu = NSMenu(title: L("View"))
        let commands = NSMenuItem(title: L("Commands…"), action: #selector(CommandPalette.showCommandPaletteAction(_:)), keyEquivalent: "o")
        commands.keyEquivalentModifierMask = [.command, .shift]
        commands.target = CommandPalette.shared
        viewMenu.addItem(commands)
        viewItem.submenu = viewMenu
        main.addItem(viewItem)

        let winItem = NSMenuItem()
        let winMenu = NSMenu(title: L("Window"))
        winMenu.addItem(withTitle: L("Minimize"), action: #selector(NSWindow.performMiniaturize(_:)), keyEquivalent: "m")
        winItem.submenu = winMenu
        main.addItem(winItem)

        NSApp.mainMenu = main
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        ComDemo.seedIfRequested()
        OFF42SystemContactsSync.shared.startIfEnabled()
        LocalCallServer.shared.start()
        NSApp.activate(ignoringOtherApps: true)
        let vc = ComWindowController()
        mainController = vc
        vc.showWindow(nil)
        DebugSnapshot.scheduleIfRequested()
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        if mainController == nil {
            let vc = ComWindowController()
            mainController = vc
            vc.showWindow(nil)
        }
        for url in urls {
            if let slug = ComStore.parseInviteSlug(url.absoluteString) {
                mainController?.joinRoom(slug: slug, title: ComStore.parseInviteTitle(url.absoluteString), autoStartCall: true)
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
        ComSpeech.shared.quit()
    }

    @objc private func newRoomMenu() { mainController?.newRoomAction() }
    @objc private func joinLinkMenu() { mainController?.joinByLinkAction() }
    @objc private func settingsMenu() { mainController?.serverSettingsAction() }
    @objc private func scheduleCallMenu() { ComScheduleCall.show() }
    @objc private func exportChatTextMenu() { ComChatExport.exportSelected(pdf: false) }
    @objc private func exportChatPDFMenu() { ComChatExport.exportSelected(pdf: true) }
    @objc private func importContactsMenu() { OFF42ContactFiles.runImportPanel() }
    @objc private func exportContactsMenu() { OFF42ContactFiles.runExportPanel(contacts: OFF42ContactStore.shared.contacts) }

    @objc func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let needsRoom: [Selector] = [#selector(scheduleCallMenu), #selector(exportChatTextMenu), #selector(exportChatPDFMenu)]
        if let a = item.action, needsRoom.contains(a) { return ComAppState.shared.selectedRoom != nil }
        if item.action == #selector(exportContactsMenu) { return !OFF42ContactStore.shared.contacts.isEmpty }
        return true
    }
}

/// `K42_COM42_DEMO=1` with `COM42_DATA_DIR` (screenshots): one conversation with a file, an invitation and a missed call.
enum ComDemo {
    static func seedIfRequested() {
        guard ProcessInfo.processInfo.environment["K42_COM42_DEMO"] == "1",
              ProcessInfo.processInfo.environment["COM42_DATA_DIR"] != nil else { return }
        let store = ComStore.shared
        guard !store.rooms.contains(where: { $0.slug == "dm-demo" }) else { return }
        let peer = "Irina Sokolova"
        store.rooms.insert(ComRoom(id: "room-dm-demo", slug: "dm-demo", title: peer, kind: .direct,
                                   participants: [store.config.displayName, peer], peerUserId: "u-irina"), at: 0)
        let sampleTeam = "Expo 2027"  // K42_SAMPLE demo content (a room name), not interface text
        store.rooms.insert(ComRoom(id: "room-team", slug: "expo-team", title: sampleTeam, kind: .meeting,
                                   participants: [], lastMessagePreview: "Stand approved", lastMessageTime: "11:20"), at: 1)
        let files = store.filesDirURL
        let doc = files.appendingPathComponent("Contract_17_edits.docx")
        try? Data(count: 188_416).write(to: doc)
        let ics = files.appendingPathComponent("Project call.ics")
        try? """
        BEGIN:VCALENDAR
        BEGIN:VEVENT
        SUMMARY:Project call
        DTSTART:20270114T150000
        DTEND:20270114T160000
        END:VEVENT
        END:VCALENDAR
        """.write(to: ics, atomically: true, encoding: .utf8)
        _ = store.addMessage(roomSlug: "dm-demo", sender: peer, body: "Hi! Have a look at the contract edits, I changed the date in 3.1.")
        _ = store.addMessage(roomSlug: "dm-demo", sender: peer, body: "", attachmentName: doc.lastPathComponent, fileId: "demo1",
                             fileSize: 188_416, localFilePath: doc.path)
        _ = store.addMessage(roomSlug: "dm-demo", sender: store.config.displayName,
                             body: "Got it, 20 January works. Shall we talk it over on Thursday?", deliveryStatus: .read)
        _ = store.addMessage(roomSlug: "dm-demo", sender: peer, body: "", attachmentName: ics.lastPathComponent, fileId: "demo2",
                             fileSize: 220, localFilePath: ics.path)
        _ = store.addMessage(roomSlug: "dm-demo", sender: "COM42", body: L("Missed voice call"), isSystem: true)
        store.save()
        ComAppState.shared.syncFromStore()
        ComAppState.shared.selectedRoomId = "room-dm-demo"
    }
}

if CommandLine.arguments.contains("--selftest") {
    Localization.register(rows: com42Strings)
    exit(ComSelfTest.run())
}

Localization.register(rows: com42Strings)
let app = NSApplication.shared
let delegate = ComAppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
