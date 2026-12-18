import AppKit
import Foundation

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

        let paths = CommandLine.arguments.dropFirst().filter { !$0.hasPrefix("-") && FileManager.default.fileExists(atPath: $0) }
        for p in paths { vc.openEMLFile(URL(fileURLWithPath: p)) }
    }

    func application(_ application: NSApplication, open urls: [URL]) {
        if mainController == nil {
            let vc = MailWindowController()
            mainController = vc
            vc.showWindow(nil)
        }
        for url in urls where url.pathExtension.lowercased() == "eml" {
            mainController?.openEMLFile(url)
        }
    }

    func applicationShouldHandleReopen(_ sender: NSApplication, hasVisibleWindows flag: Bool) -> Bool {
        if !flag { mainController?.showWindow(nil) }
        return true
    }

    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }

    private func buildMenuBar() {
        let main = NSMenu()

        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "EML42")
        appMenu.addItem(withTitle: "О программе EML42", action: #selector(NSApplication.orderFrontStandardAboutPanel(_:)), keyEquivalent: "")
        appMenu.addItem(.separator())
        appMenu.addItem(withTitle: "Завершить EML42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)

        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "Файл")
        fileMenu.addItem(withTitle: "Новое письмо", action: #selector(newMessageMenuAction), keyEquivalent: "n")
        fileMenu.addItem(withTitle: "Открыть .eml…", action: #selector(openEMLMenuAction), keyEquivalent: "o")
        fileMenu.addItem(.separator())
        fileMenu.addItem(withTitle: "Подключить почту…", action: #selector(addAccountMenuAction), keyEquivalent: "")
        fileMenu.addItem(withTitle: "Обновить почту", action: #selector(syncMenuAction), keyEquivalent: "r")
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

    @objc private func newMessageMenuAction() { mainController?.composeAction() }
    @objc private func openEMLMenuAction() { mainController?.openEMLAction() }
    @objc private func addAccountMenuAction() { mainController?.addAccountAction() }
    @objc private func syncMenuAction() { mainController?.syncAllAction() }
}

// MARK: - Entry Point

if CommandLine.arguments.contains("--selftest") {
    exit(EMLSelfTest.run())
}

let app = NSApplication.shared
let delegate = EML42AppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
