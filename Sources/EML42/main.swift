import AppKit
import Foundation
import Shared
import SharedContacts
import SwiftUI

// MARK: - Self-Test

enum EMLSelfTest {
    static func run() -> Int32 {
        var passed = 0
        var failed = 0
        func check(_ cond: Bool, _ msg: String) {
            if cond { passed += 1; print("PASS EML42: \(msg)") }
            else { failed += 1; print("FAIL EML42: \(msg)") }
        }

        let sample = MailMessage(
            id: "test-1",
            accountId: "local",
            mailbox: .outbox,
            uid: nil,
            messageId: "<selftest@eml42.off42>",
            inReplyTo: nil,
            from: "Sergey <sergey@off42.app>",
            to: "team@off42.app",
            cc: "",
            subject: "Отчёт по почте EML42",
            dateISO: "Fri, 18 Dec 2026 13:00:00 +0300",
            textBody: "Привет! Проверка кириллицы и вложений.",
            htmlBody: nil,
            attachments: [
                MailAttachment(filename: "doc.txt", mimeType: "text/plain", sizeBytes: 5, dataBase64: Data("hello".utf8).base64EncodedString())
            ],
            isRead: false,
            isStarred: true
        )
        let raw = EMLCodec.compose(sample)
        let parsed = EMLCodec.parse(data: raw)
        check(parsed.subject == sample.subject, "RFC 2047 UTF-8 Cyrillic subject roundtrip")
        check(parsed.textBody == sample.textBody, "Base64 UTF-8 body roundtrip")
        check(parsed.attachments.count == 1 && parsed.attachments[0].filename == "doc.txt", "Multipart attachment roundtrip")
        check(parsed.attachments[0].sizeBytes == 5, "Attachment byte length preserved")

        let gmail = MailAccount.preset(provider: "Gmail", email: "user@gmail.com", displayName: "User")
        check(gmail.imapHost == "imap.gmail.com" && gmail.imapPort == 993 && gmail.smtpHost == "smtp.gmail.com", "Gmail IMAP/SMTP preset")

        // The list shows RFC 2822 dates as time / weekday / date, and attachments name the OFF42 app that opens them.
        check(MailDates.parse("Fri, 18 Dec 2026 13:00:00 +0300") != nil, "RFC 2822 date parsed for the message list")
        check(MailDates.parse(MailAppState.nowDateString()) != nil, "Dates written by EML42 parse back")
        check(MailApps.app(for: "Contract.docx").app == "DOC42" && MailApps.app(for: "b.XLSX").app == "XLS42"
              && MailApps.app(for: "scan.pdf").app == "PDF42" && MailApps.app(for: "x.bin").app == nil,
              "Attachment cards name the OFF42 app")
        check(mailAddress("Irina Sokolova <irina@example.com>") == "irina@example.com", "Sender address for the contact card")

        // Localization: every EML42 row has Russian and Turkish, and the mail words are not left in English.
        check(eml42Strings.allSatisfy { $0.count == 3 && !$0[1].isEmpty && !$0[2].isEmpty }, "Every EML42 string row has ru and tr")
        let sampleKeys = ["Inbox", "Important", "Sent", "Drafts", "Archive", "Trash", "Unread", "Attachments", "Reply",
                          "Reply All", "Forward", "Move to Archive", "Compose", "Search mail", "Contact", "Contact card of %@",
                          "%d unread", "Quick reply", "Undo Send", "Mailboxes"]
        let untranslatedRU = sampleKeys.filter { Localization.lookup($0, language: .ru) == $0 }
        check(untranslatedRU.isEmpty, "Mail words have Russian translations (missing: \(untranslatedRU))")
        check(Localization.lookup("Inbox", language: .ru) == "Входящие" && Localization.lookup("Reply All", language: .ru) == "Ответить всем"
              && Localization.lookup("Forward", language: .ru) == "Переслать", "Russian uses the standard Mail wording")
        check(sampleKeys.allSatisfy { Localization.lookup($0, language: .tr) != $0 }, "Mail words have Turkish translations")

        // Layout: keep the snapshot data out of the user's mail store.
        var scratchDir: URL?
        if ProcessInfo.processInfo.environment["K42_DATA_DIR"] == nil {
            let dir = FileManager.default.temporaryDirectory.appendingPathComponent("eml42-selftest-\(getpid())")
            setenv("K42_DATA_DIR", dir.path, 1)
            scratchDir = dir
        }
        defer { if let scratchDir { try? FileManager.default.removeItem(at: scratchDir) } }
        _ = NSApplication.shared
        func layout<V: View>(_ view: V, _ size: NSSize, until done: (() -> Bool)? = nil) {
            MailLayoutProbe.frames = [:]
            let host = NSHostingView(rootView: view.frame(width: size.width, height: size.height))
            let win = NSWindow(contentRect: NSRect(origin: .zero, size: size), styleMask: [.borderless], backing: .buffered, defer: false)
            win.contentView = host
            let deadline = Date().addingTimeInterval(done == nil ? 0.4 : 8)
            repeat {
                host.layoutSubtreeIfNeeded()
                RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            } while Date() < deadline && !(done?() ?? false)
            host.layoutSubtreeIfNeeded()
            RunLoop.main.run(until: Date().addingTimeInterval(0.1))
            win.contentView = nil
        }

        // Narrow window: the list header keeps the mailbox title visible (stacks above the switch).
        for (width, lang) in [(CGFloat(250), Language.en), (250, .ru), (340, .en)] {
            let title = Localization.lookup("Inbox", language: lang)
            let subtitle = String(format: Localization.lookup("%d unread", language: lang), 2)
            layout(MailListHeader(title: title, subtitle: subtitle, filter: .constant(.all)), NSSize(width: width, height: 90))
            let t = MailLayoutProbe.frames["listTitle"] ?? .zero, tabs = MailLayoutProbe.frames["listTabs"] ?? .zero
            check(t.width >= 40 && t.minX >= 0 && t.maxX <= width + 0.5, "List title stays visible at \(Int(width)) pt (\(lang.rawValue)): \(t)")
            check(tabs.width > 0 && tabs.maxX <= width + 0.5 && (tabs.minY >= t.maxY - 0.5 || tabs.minX >= t.maxX),
                  "Filter switch does not cover the title at \(Int(width)) pt (\(lang.rawValue)): \(tabs)")
        }

        // Short message: the attachment card follows the text; the reply bar stays at the bottom.
        var short = sample
        short.textBody = "Good afternoon!\n\nTwo lines of text."
        short.mailbox = .inbox
        let pane = NSSize(width: 720, height: 800)
        layout(MailReadingPane(msg: short), pane)
        let f = MailLayoutProbe.frames
        let body = f["body"] ?? .zero, att = f["attachments"] ?? .zero, reply = f["reply"] ?? .zero
        check(body.height > 0 && att.height > 0 && reply.height > 0, "Reading pane lays out body, attachments and reply bar")
        check(att.minY >= body.maxY && att.minY - body.maxY <= 40, "Attachments sit right under a short body (gap \(Int(att.minY - body.maxY)) pt)")
        check(reply.maxY >= pane.height - 30 && reply.minY > att.maxY + 100, "Reply bar stays pinned at the bottom (\(reply))")

        // HTML message: the web view takes the height of its content, so the attachment still follows it.
        var html = short
        html.textBody = ""
        html.htmlBody = "<p>Hello <b>team</b>,</p><ul><li>One</li><li>Two</li><li>Three</li></ul><p>Best, Irina</p>"
        layout(MailReadingPane(msg: html), pane, until: { (MailLayoutProbe.frames["body"]?.height ?? 0) > 120 })
        let hf = MailLayoutProbe.frames
        let hBody = hf["body"] ?? .zero, hAtt = hf["attachments"] ?? .zero, hReply = hf["reply"] ?? .zero
        check(hBody.height > 120 && hBody.height < 400, "HTML body is as tall as its content (\(Int(hBody.height)) pt)")
        check(hAtt.minY >= hBody.maxY && hAtt.minY - hBody.maxY <= 40 && hAtt.maxY < hReply.minY,
              "Attachments follow an HTML body (\(hAtt))")

        MailInterchangeSelfTest.run(check)
        OFF42ContactsSelfTest.run(check)
        let pdfMsg = sample
        let doc = MailFiles.pdfDocument(pdfMsg).string
        check(doc.contains(sample.subject) && doc.contains(sample.textBody) && doc.contains("doc.txt"),
              "Message PDF has the subject, headers, body and attachment names")

        // Remote content in HTML mail is blocked until the user loads it for that message.
        let tracked = "<p>Hi</p><img src=\"https://t.example.com/p.gif\"><a href=\"https://example.com\">link</a>"
        check(MailHTML.hasRemoteContent(tracked) && MailHTML.hasRemoteContent("<div style=\"background:url('//x.example/b.png')\">")
              && MailHTML.hasRemoteContent("<link rel=stylesheet href=\"https://x.example/s.css\">")
              && !MailHTML.hasRemoteContent("<a href=\"https://example.com\">link</a><img src=\"data:image/png;base64,AAAA\">"),
              "Remote images, style sheets and CSS urls are detected; links and data: images are not")
        let blocked = MailHTML.policy(allowRemote: false), allowed = MailHTML.policy(allowRemote: true)
        check(blocked.contains("default-src 'none'") && blocked.contains("img-src data: cid:;") && !blocked.contains("img-src *")
              && allowed.contains("img-src * data:"), "The reader's policy refuses network loads until Load Remote Content")
        check(!MailHTML.stripActive("<p onclick=\"x()\">a</p><script>x()</script><meta http-equiv=\"refresh\" content=\"0;url=https://e.x\">")
                .contains("script") && !MailHTML.stripActive("<p onclick=\"x()\">a</p>").contains("onclick")
              && !MailHTML.stripActive("<meta http-equiv=\"Content-Security-Policy\" content=\"default-src *\">").contains("http-equiv"),
              "Scripts, event handlers and the message's own meta policy are removed")
        print("EML42 self-test: \(passed)/\(passed + failed) passed")
        return failed == 0 ? 0 : 1
    }
}

// MARK: - AppDelegate

final class EML42AppDelegate: NSObject, NSApplicationDelegate {
    private var mainController: MailWindowController?

    func applicationWillFinishLaunching(_ notification: Notification) {
        buildMenuBar()
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let vc = MailWindowController()
        mainController = vc
        vc.showWindow(nil)
        OFF42SystemContactsSync.shared.startIfEnabled()

        // K42_EML_CARD=1 opens the sender card, K42_EML_REPLY="text" fills the reply field,
        // K42_EML_COMPOSE=1 opens the compose window (snapshots).
        let env = ProcessInfo.processInfo.environment
        DebugSnapshot.scheduleIfRequested {
            if let t = env["K42_EML_REPLY"] { MailAppState.shared.quickReplyText = t }
            if env["K42_EML_CARD"] == "1" { MailAppState.shared.senderCardOpen = true }
            if env["K42_EML_COMPOSE"] == "1" { MailAppState.shared.compose(.init(replyTo: MailAppState.shared.selectedMessage, forward: false)) }
            if env["K42_EML_SETTINGS"] == "1" { MailSettingsWindow.show() }
        }

        let paths = CommandLine.arguments.dropFirst().filter { !$0.hasPrefix("-") && FileManager.default.fileExists(atPath: $0) }
        for p in paths { vc.openEMLFile(URL(fileURLWithPath: p)) }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        if mainController == nil {
            let vc = MailWindowController()
            mainController = vc
            vc.showWindow(nil)
        }
        for url in urls {
            switch url.pathExtension.lowercased() {
            case "eml": mainController?.openEMLFile(url)
            case "mbox": MailFiles.importMbox(url)
            default: break
            }
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag { mainController?.showWindow(nil) }
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func item(_ title: String, _ action: Selector?, _ key: String = "", _ mods: NSEvent.ModifierFlags = .command,
                      target: AnyObject? = nil) -> NSMenuItem {
        let it = NSMenuItem(title: title, action: action, keyEquivalent: key)
        it.keyEquivalentModifierMask = mods
        it.target = target ?? (action.map { self.responds(to: $0) } == true ? self : nil)
        return it
    }

    private func buildMenuBar() {
        let main = NSMenu()
        @discardableResult
        func top(_ title: String, _ items: [NSMenuItem]) -> NSMenu {
            let m = NSMenu(title: title)
            items.forEach { m.addItem($0) }
            let holder = NSMenuItem(title: title, action: nil, keyEquivalent: "")
            holder.submenu = m
            main.addItem(holder)
            return m
        }

        top("EML42", [
            item(L("About EML42"), #selector(NSApplication.orderFrontStandardAboutPanel(_:)), target: NSApp),
        ] + AppUpdate.shared.menuItems() + [
            .separator(),
            item(L("Settings…"), #selector(settingsMenuAction), ","),
            .separator(),
            item(L("Hide EML42"), #selector(NSApplication.hide(_:)), "h", target: NSApp),
            item(L("Quit EML42"), #selector(NSApplication.terminate(_:)), "q", target: NSApp),
        ])
        top(L("File"), [
            item(L("New Message"), #selector(newMessageMenuAction), "n"),
            item(L("Open .eml…"), #selector(openEMLMenuAction), "o"),
            item(L("Import Mailbox (.mbox)…"), #selector(importMboxMenuAction), "i", [.command, .shift]),
            .separator(),
            item(L("Get New Mail"), #selector(syncMenuAction), "n", [.command, .shift]),
            item(L("Add Mailbox…"), #selector(addAccountMenuAction)),
            .separator(),
            item(L("Save as .eml…"), #selector(saveEMLMenuAction), "s", [.command, .shift]),
            item(L("Export as PDF…"), #selector(exportPDFMenuAction), "p", [.command, .option]),
            item(L("Export Mailbox as .mbox…"), #selector(exportMboxMenuAction)),
            .separator(),
            item(OFF42ContactFiles.importTitle, #selector(importContactsMenuAction)),
            item(OFF42ContactFiles.exportTitle, #selector(exportContactsMenuAction)),
            .separator(),
            item(L("Close Window"), #selector(NSWindow.performClose(_:)), "w"),
        ])
        let findK = item(L("Search Mail"), #selector(findMenuAction), "k")
        findK.isHidden = true
        findK.allowsKeyEquivalentWhenHidden = true
        top(L("Edit"), [
            item(L("Undo"), Selector(("undo:")), "z"),
            item(L("Redo"), Selector(("redo:")), "z", [.command, .shift]),
            .separator(),
            item(L("Cut"), #selector(NSText.cut(_:)), "x"),
            item(L("Copy"), #selector(NSText.copy(_:)), "c"),
            item(L("Paste"), #selector(NSText.paste(_:)), "v"),
            item(L("Select All"), #selector(NSText.selectAll(_:)), "a"),
            .separator(),
            item(L("Search Mail"), #selector(findMenuAction), "f", [.command, .option]),
            findK,
        ])
        let palette = item(L("Commands…"), #selector(CommandPalette.showCommandPaletteAction(_:)), "o", [.command, .shift],
                           target: CommandPalette.shared)
        top(L("View"), [
            item(L("Contacts"), #selector(contactsMenuAction), "c", [.command, .option]),
            .separator(),
            palette,
            .separator(),
            item(L("Show Sidebar"), #selector(NSSplitViewController.toggleSidebar(_:)), "s", [.command, .control]),
        ])
        top(L("Message"), [
            item(L("Reply"), #selector(replyMenuAction), "r"),
            item(L("Reply All"), #selector(replyAllMenuAction), "r", [.command, .shift]),
            item(L("Forward"), #selector(forwardMenuAction), "f", [.command, .shift]),
            .separator(),
            item(L("Move to Archive"), #selector(archiveMenuAction), "a", [.command, .control]),
            item(L("Delete"), #selector(deleteMenuAction), String(UnicodeScalar(NSBackspaceCharacter)!)),
            .separator(),
            item(L("Mark as Unread"), #selector(unreadMenuAction), "u", [.command, .shift]),
            item(L("Mark as Important"), #selector(starMenuAction), "l", [.command, .shift]),
            .separator(),
            item(L("Call Sender in COM42"), #selector(cardMenuAction), "i", [.command, .option]),
            item(L("Add Sender to Contacts"), #selector(addSenderMenuAction)),
        ])
        let win = top(L("Window"), [
            item(L("Minimize"), #selector(NSWindow.performMiniaturize(_:)), "m"),
            item(L("Zoom"), #selector(NSWindow.performZoom(_:))),
        ])
        NSApp.windowsMenu = win
        NSApp.mainMenu = main
    }

    private var state: MailAppState { MailAppState.shared }

    @objc private func settingsMenuAction() { MailSettingsWindow.show() }
    @objc private func newMessageMenuAction() { mainController?.composeAction() }
    @objc private func openEMLMenuAction() { mainController?.openEMLAction() }
    @objc private func addAccountMenuAction() { mainController?.addAccountAction() }
    @objc private func syncMenuAction() { mainController?.syncAllAction() }
    @objc private func findMenuAction() { state.focusSearch = true }
    @objc private func contactsMenuAction() {
        OFF42ContactStore.shared.load()
        state.showContactsView.toggle()
        if state.showContactsView && state.selectedContactId == nil { state.selectedContactId = OFF42ContactStore.shared.contacts.first?.id }
    }
    @objc private func replyMenuAction() {
        guard let m = state.selectedMessage else { return }
        let draft = state.quickReplyText; state.quickReplyText = ""
        state.compose(.init(replyTo: m, forward: false, initialBody: draft))
    }
    @objc private func replyAllMenuAction() { if let m = state.selectedMessage { state.compose(.init(replyTo: m, forward: false, replyAll: true)) } }
    @objc private func forwardMenuAction() { if let m = state.selectedMessage { state.compose(.init(replyTo: m, forward: true)) } }
    @objc private func archiveMenuAction() { state.archiveSelected() }
    @objc private func deleteMenuAction() { state.deleteSelected() }
    @objc private func unreadMenuAction() { if let m = state.selectedMessage { state.markRead(m, read: false) } }
    @objc private func starMenuAction() { if let m = state.selectedMessage { state.toggleStar(m) } }
    @objc private func cardMenuAction() { if state.selectedMessage != nil { state.senderCardOpen = true } }
    @objc private func importMboxMenuAction() { MailFiles.runImportPanel() }
    @objc private func exportMboxMenuAction() { MailFiles.exportMailbox(state.selectedMailbox) }
    @objc private func exportPDFMenuAction() { if let m = state.selectedMessage { MailFiles.exportPDF(m) } }
    @objc private func addSenderMenuAction() { if let m = state.selectedMessage { MailFiles.addSenderToContacts(m) } }
    @objc private func importContactsMenuAction() { OFF42ContactFiles.runImportPanel() }
    @objc private func exportContactsMenuAction() { OFF42ContactFiles.runExportPanel(contacts: OFF42ContactStore.shared.contacts) }
    @objc private func saveEMLMenuAction() {
        guard let msg = state.selectedMessage else { return }
        let p = NSSavePanel()
        let clean = msg.subject.replacingOccurrences(of: "/", with: "-")
        p.nameFieldStringValue = (clean.isEmpty ? "message" : String(clean.prefix(40))) + ".eml"
        if p.runModal() == .OK, let u = p.url { try? EMLCodec.compose(msg).write(to: u) }
    }

    @objc func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let needsMessage: [Selector] = [#selector(replyMenuAction), #selector(replyAllMenuAction), #selector(forwardMenuAction),
                                        #selector(archiveMenuAction), #selector(deleteMenuAction), #selector(unreadMenuAction),
                                        #selector(starMenuAction), #selector(cardMenuAction), #selector(saveEMLMenuAction),
                                        #selector(exportPDFMenuAction), #selector(addSenderMenuAction)]
        if let a = item.action, needsMessage.contains(a) {
            // Delete (⌘⌫) belongs to the text field while one is being edited.
            if a == #selector(deleteMenuAction), NSApp.keyWindow?.firstResponder is NSTextView { return false }
            if a == #selector(starMenuAction), let m = state.selectedMessage {
                item.title = m.isStarred ? L("Remove from Important") : L("Mark as Important")
            }
            if a == #selector(contactsMenuAction) { item.state = state.showContactsView ? .on : .off }
            return state.selectedMessage != nil && !state.showContactsView
        }
        if item.action == #selector(contactsMenuAction) { item.state = state.showContactsView ? .on : .off }
        if item.action == #selector(exportMboxMenuAction) { return !MailStore.shared.messages(in: state.selectedMailbox).isEmpty }
        if item.action == #selector(exportContactsMenuAction) { return !OFF42ContactStore.shared.contacts.isEmpty }
        return true
    }
}

// MARK: - Entry Point

// Translations must be registered before the menu bar or any view asks for a string.
Localization.register(rows: eml42Strings)

if CommandLine.arguments.contains("--selftest") {
    exit(EMLSelfTest.run())
}

let app = NSApplication.shared
let delegate = EML42AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
