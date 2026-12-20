import Network
import XCTest
@testable import OFF42

/// EML42 on iPhone and iPad: the ported mail model (.eml parsing and composing, the store in the Mac's JSON shape,
/// mailbox operations with Undo, quick reply, Undo Send, compose prefill, safe HTML), and IMAP/SMTP against local
/// fake servers on 127.0.0.1 (no real mail server is contacted).
@MainActor
final class EmlTests: XCTestCase {
    private var dir: URL!

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("eml-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    private func makeState(sample: Bool = false) -> EmlAppState {
        let state = EmlAppState(store: EmlStore(directory: dir, sample: sample, russian: false))
        state.isCompact = false
        return state
    }

    private func message(_ id: String, box: EmlMailboxKind = .inbox, read: Bool = false, starred: Bool = false,
                         attachments: [EmlAttachment] = [], from: String = "Irina <irina@example.com>") -> EmlMessage {
        EmlMessage(id: id, accountId: "acc-me@example.com", mailbox: box, uid: nil, messageId: "<\(id)@test>", inReplyTo: nil,
                   from: from, to: "Me <me@example.com>, Alexey <alexey@example.com>", cc: "Olga <olga@example.com>",
                   subject: "Subject \(id)", dateISO: EmlDates.rfc(Date()), textBody: "Line one\nLine two", htmlBody: nil,
                   attachments: attachments, isRead: read, isStarred: starred)
    }

    // MARK: .eml codec

    func testParsesHeadersEncodedWordsAndPlainBody() {
        let raw = """
        From: =?UTF-8?B?0JjRgNC40L3QsA==?= <irina@example.com>\r
        To: me@example.com\r
        Subject: =?UTF-8?Q?Caf=C3=A9_menu?=\r
         continued\r
        Message-ID: <abc@example.com>\r
        In-Reply-To: <prev@example.com>\r
        Date: Fri, 18 Dec 2026 13:00:00 +0300\r
        Content-Type: text/plain; charset=utf-8\r
        Content-Transfer-Encoding: quoted-printable\r
        \r
        Hello =D0=BC=D0=B8=D1=80, soft=\r
        break.\r
        """
        let m = EmlCodec.parse(data: Data(raw.utf8))
        XCTAssertEqual(m.from, "Ирина <irina@example.com>")
        XCTAssertEqual(m.senderDisplayName, "Ирина")
        XCTAssertEqual(m.subject, "Café menu continued")
        XCTAssertEqual(m.messageId, "<abc@example.com>")
        XCTAssertEqual(m.inReplyTo, "<prev@example.com>")
        XCTAssertTrue(m.textBody.hasPrefix("Hello мир, softbreak."), m.textBody)
        XCTAssertNil(m.htmlBody)
        XCTAssertNotNil(EmlDates.parse(m.dateISO))
    }

    func testParsesNestedMultipartWithHTMLAndAttachment() throws {
        let pdf = Data([0x25, 0x50, 0x44, 0x46, 0x2D, 0x31, 0x00, 0xFF])
        let raw = """
        From: Alexey <alexey@example.com>
        To: me@example.com
        Subject: Budget
        Content-Type: multipart/mixed; boundary="outer"

        --outer
        Content-Type: multipart/alternative; boundary=inner

        --inner
        Content-Type: text/plain; charset=utf-8

        Plain text
        --inner
        Content-Type: text/html; charset=utf-8
        Content-Transfer-Encoding: base64

        \(Data("<p>HTML <b>text</b></p>".utf8).base64EncodedString())
        --inner--
        --outer
        Content-Type: application/pdf; name="=?UTF-8?B?0J7RgtGH0ZHRgi5wZGY=?="
        Content-Disposition: attachment; filename="=?UTF-8?B?0J7RgtGH0ZHRgi5wZGY=?="
        Content-Transfer-Encoding: base64

        \(pdf.base64EncodedString())
        --outer--
        """
        let m = EmlCodec.parse(data: Data(raw.utf8))
        XCTAssertEqual(m.textBody.trimmingCharacters(in: .whitespacesAndNewlines), "Plain text")
        XCTAssertEqual(m.htmlBody, "<p>HTML <b>text</b></p>")
        XCTAssertEqual(m.attachments.count, 1)
        let att = try XCTUnwrap(m.attachments.first)
        XCTAssertEqual(att.filename, "Отчёт.pdf")
        XCTAssertEqual(att.mimeType, "application/pdf")
        XCTAssertEqual(att.data, pdf)
        XCTAssertEqual(att.sizeBytes, pdf.count)
        XCTAssertEqual(EmlApps.app(for: att.filename).app, "PDF42")
    }

    func testComposeAndParseRoundTrip() throws {
        var m = message("rt", attachments: [EmlAttachment(filename: "Table.xlsx", mimeType: "application/vnd.ms-excel",
                                                          sizeBytes: 3, dataBase64: Data([1, 2, 3]).base64EncodedString())])
        m.subject = "Договор №17 — правки"
        m.textBody = "Привет!\n\nСтрока с точкой:\n.\nКонец"
        m.inReplyTo = "<orig@example.com>"
        let back = EmlCodec.parse(data: EmlCodec.compose(m))
        XCTAssertEqual(back.subject, m.subject)
        XCTAssertEqual(back.from, m.from)
        XCTAssertEqual(back.to, m.to)
        XCTAssertEqual(back.cc, m.cc)
        XCTAssertEqual(back.messageId, m.messageId)
        XCTAssertEqual(back.inReplyTo, m.inReplyTo)
        XCTAssertEqual(back.textBody.trimmingCharacters(in: .whitespacesAndNewlines), m.textBody)
        XCTAssertEqual(back.attachments.count, 1)
        XCTAssertEqual(back.attachments.first?.filename, "Table.xlsx")
        XCTAssertEqual(back.attachments.first?.data, Data([1, 2, 3]))

        // Without attachments: a single base64 text part.
        m.attachments = []
        let plain = EmlCodec.parse(data: EmlCodec.compose(m))
        XCTAssertEqual(plain.textBody, m.textBody)
    }

    // MARK: Store

    func testFirstLaunchSeedsWelcomeOnceAndSampleReplacesInMemory() throws {
        let store = EmlStore(directory: dir, sample: false, russian: false)
        XCTAssertEqual(store.messages.map(\.id), ["welcome-1"])
        XCTAssertTrue(store.messages[0].isStarred)
        store.messages.removeAll()
        store.save()
        // An emptied mailbox stays empty: the welcome message comes only on the very first launch.
        XCTAssertTrue(EmlStore(directory: dir, sample: false, russian: false).messages.isEmpty)

        let sample = EmlStore(directory: dir, sample: true, russian: false)
        XCTAssertEqual(sample.messages.count, 5)
        XCTAssertEqual(sample.accounts.first?.email, "me@example.com")
        XCTAssertEqual(sample.messages.first?.attachments.first?.filename, "Contract_17_changes.docx")
        let ru = EmlStore(directory: dir, sample: true, russian: true)
        XCTAssertEqual(ru.messages.first?.subject, "Договор поставки №17 — правки")
    }

    func testReadsTheMacStoreFormat() throws {
        // A mailstore.json as the Mac app writes it (MailStore.DiskPayload).
        let json = """
        {"accounts":[{"id":"acc-a@b.c","displayName":"Work","email":"a@b.c","provider":"Gmail","imapHost":"imap.gmail.com",
        "imapPort":993,"smtpHost":"smtp.gmail.com","smtpPort":465,"username":"a@b.c"}],
        "messages":[{"id":"m1","accountId":"acc-a@b.c","mailbox":"starred","uid":42,"messageId":"<m1@x>","from":"X <x@y.z>",
        "to":"a@b.c","cc":"","subject":"Hi","dateISO":"Fri, 18 Dec 2026 13:00:00 +0300","textBody":"Body","attachments":[],
        "isRead":false,"isStarred":true},
        {"id":"m2","accountId":"acc-a@b.c","mailbox":"archive","messageId":"<m2@x>","from":"X <x@y.z>","to":"a@b.c","cc":"",
        "subject":"Old","dateISO":"Thu, 17 Dec 2026 10:00:00 +0300","textBody":"","htmlBody":"<p>Old</p>","attachments":[],
        "isRead":true,"isStarred":false}]}
        """
        try Data(json.utf8).write(to: dir.appendingPathComponent("mailstore.json"))
        let store = EmlStore(directory: dir, sample: false, russian: false)
        XCTAssertEqual(store.accounts.first?.smtpPort, 465)
        XCTAssertEqual(store.messages.count, 2)
        XCTAssertEqual(store.messages[0].uid, 42)
        XCTAssertEqual(store.messages(in: .starred).map(\.id), ["m1"])
        XCTAssertEqual(store.messages(in: .archive).first?.snippet, "Old")
        XCTAssertEqual(store.unreadCount(in: .starred), 1)
        // Saved back in the same shape (mailbox raw values, field names).
        store.save()
        let saved = try JSONSerialization.jsonObject(with: Data(contentsOf: store.storeURL)) as? [String: Any]
        let first = (saved?["messages"] as? [[String: Any]])?.first
        XCTAssertEqual(first?["mailbox"] as? String, "starred")
        XCTAssertEqual(first?["dateISO"] as? String, "Fri, 18 Dec 2026 13:00:00 +0300")
    }

    func testListFiltersSearchAndAccounts() {
        let state = makeState()
        state.store.messages = [
            message("a", read: false),
            message("b", read: true, attachments: [EmlAttachment(filename: "x.pdf", mimeType: "application/pdf", sizeBytes: 1, dataBase64: "AA==")]),
            message("c", box: .archive, read: true, starred: true),
            message("d", box: .trash, starred: true),
        ]
        state.store.messages[1].accountId = "acc-other"
        state.syncFromStore()
        XCTAssertEqual(state.visibleMessages.map(\.id), ["a", "b"])
        XCTAssertEqual(state.listSubtitle, tr("eml_n_unread", 1))
        state.listFilter = .unread
        XCTAssertEqual(state.visibleMessages.map(\.id), ["a"])
        state.listFilter = .attachments
        XCTAssertEqual(state.visibleMessages.map(\.id), ["b"])
        state.listFilter = .all
        state.searchText = "subject b"
        XCTAssertEqual(state.visibleMessages.map(\.id), ["b"])
        state.searchText = ""
        // Important: starred mail of every mailbox except Trash.
        state.select(.box(.starred))
        XCTAssertEqual(state.visibleMessages.map(\.id), ["c"])
        state.select(.account("acc-other"))
        XCTAssertEqual(state.visibleMessages.map(\.id), ["b"])
        // Outbox appears in the sidebar only while it holds mail.
        XCTAssertFalse(state.sidebarBoxes.contains(.outbox))
    }

    // MARK: Operations

    func testArchiveDeleteAndUndo() throws {
        let state = makeState()
        state.store.messages = [message("a"), message("b"), message("c")]
        state.selectedMessageId = "b"
        state.syncFromStore()

        state.move(try XCTUnwrap(state.selectedMessage), to: .archive)
        XCTAssertEqual(state.store.messages.first { $0.id == "b" }?.mailbox, .archive)
        XCTAssertEqual(state.selectedMessageId, "c", "the next message is selected on iPad")
        XCTAssertEqual(state.toast?.text, tr("eml_archived"))
        state.toast?.perform?()
        XCTAssertEqual(state.store.messages.first { $0.id == "b" }?.mailbox, .inbox)
        XCTAssertEqual(state.selectedMessageId, "b")

        // Delete moves to Trash; Delete in Trash removes; Undo brings it back.
        state.move(state.store.messages.first { $0.id == "a" }!, to: .trash)
        XCTAssertEqual(state.store.messages.first { $0.id == "a" }?.mailbox, .trash)
        state.select(.box(.trash))
        state.move(state.store.messages.first { $0.id == "a" }!, to: .trash)
        XCTAssertNil(state.store.messages.first { $0.id == "a" })
        state.toast?.perform?()
        XCTAssertEqual(state.store.messages.first { $0.id == "a" }?.mailbox, .trash)

        // The state persists.
        let reloaded = EmlStore(directory: dir, sample: false, russian: false)
        XCTAssertEqual(reloaded.messages.first { $0.id == "a" }?.mailbox, .trash)

        // iPhone: acting on the open message goes back to the list.
        state.isCompact = true
        state.select(.box(.inbox))
        state.selectedMessageId = "b"
        state.archiveSelected()
        XCTAssertNil(state.selectedMessageId)
    }

    func testReadAndImportantToggles() {
        let state = makeState()
        state.store.messages = [message("a")]
        state.syncFromStore()
        let m = state.messages[0]
        state.markRead(m)
        XCTAssertTrue(state.store.messages[0].isRead)
        state.markRead(state.messages[0], read: false)
        XCTAssertFalse(state.store.messages[0].isRead)
        state.toggleStar(state.messages[0])
        XCTAssertEqual(state.store.messages(in: .starred).map(\.id), ["a"])
    }

    func testQuickReplyQuotesTheOriginalAndUndoSendRestoresTheText() throws {
        EmlAppState.undoSendSeconds = 30
        let state = makeState()
        let acc = EmlAccount.preset(provider: "Gmail", email: "me@example.com", displayName: "Work")
        state.store.accounts = [acc]
        state.store.messages = [message("a")]
        state.syncFromStore()
        let orig = state.messages[0]

        let all = EmlAppState.quickReply(to: orig, body: " Thanks! ", replyAll: true, account: acc)
        XCTAssertEqual(all.subject, "Re: Subject a")
        XCTAssertEqual(all.to, orig.from)
        XCTAssertEqual(all.inReplyTo, orig.messageId)
        XCTAssertEqual(all.textBody, "Thanks!\n\n> Line one\n> Line two")
        XCTAssertEqual(all.cc, "Alexey <alexey@example.com>, Olga <olga@example.com>", "my own address is left out of Reply All")
        XCTAssertEqual(EmlAppState.replySubject("RE: x"), "RE: x")

        state.quickReplyText = "On my way"
        state.sendQuickReply(to: orig)
        let pending = try XCTUnwrap(state.pendingSendId)
        XCTAssertEqual(state.store.messages.first { $0.id == pending }?.mailbox, .outbox)
        XCTAssertEqual(state.quickReplyText, "")
        XCTAssertEqual(state.toast?.text, tr("eml_sending"))
        state.undoSend()
        XCTAssertNil(state.pendingSendId)
        XCTAssertNil(state.store.messages.first { $0.id == pending })
        XCTAssertEqual(state.quickReplyText, "On my way", "Undo Send puts the reply back in the field")

        // A message from the compose sheet goes back to Drafts.
        let draft = EmlDraft(accountId: acc.id, to: "x@y.z", subject: "Hello", body: "Text")
            .message(EmlComposeContext(), accounts: [acc], mailbox: .outbox)
        state.finishCompose(draft, replacing: nil, send: true)
        state.undoSend()
        XCTAssertEqual(state.store.messages(in: .drafts).map(\.subject), ["Hello"])
        XCTAssertTrue(state.store.messages(in: .outbox).isEmpty)
        EmlAppState.undoSendSeconds = 10
    }

    func testSendWithoutAccountWaitsInOutbox() {
        let state = makeState()
        state.store.messages = []
        let msg = EmlDraft(to: "x@y.z", subject: "S", body: "B").message(EmlComposeContext(), accounts: [], mailbox: .outbox)
        state.queueSend(msg)
        state.flushPendingSend()
        XCTAssertEqual(state.store.messages(in: .outbox).count, 1)
        XCTAssertEqual(state.toast?.text, tr("eml_saved_in_outbox"))
        XCTAssertTrue(state.sidebarBoxes.contains(.outbox))
        XCTAssertEqual(msg.from, "me@local.off42")
    }

    func testComposePrefillForReplyAllForwardAndDraft() {
        let acc = EmlAccount.preset(provider: "Gmail", email: "me@example.com", displayName: "Work")
        let att = EmlAttachment(filename: "a.pdf", mimeType: "application/pdf", sizeBytes: 1, dataBase64: "AA==")
        let orig = message("o", attachments: [att])

        let reply = EmlDraft.make(EmlComposeContext(replyTo: orig, replyAll: true, initialBody: "Typed"), accounts: [acc])
        XCTAssertEqual(reply.to, orig.from)
        XCTAssertEqual(reply.cc, "Alexey <alexey@example.com>, Olga <olga@example.com>")
        XCTAssertEqual(reply.subject, "Re: Subject o")
        XCTAssertTrue(reply.body.hasPrefix("Typed\n\n> Line one\n> Line two"))
        XCTAssertTrue(reply.attachments.isEmpty)

        let fwd = EmlDraft.make(EmlComposeContext(replyTo: orig, forward: true), accounts: [acc])
        XCTAssertEqual(fwd.subject, "Fwd: Subject o")
        XCTAssertEqual(fwd.to, "")
        XCTAssertEqual(fwd.attachments, [att])
        XCTAssertTrue(fwd.body.contains(orig.from))

        var d = message("d", box: .drafts)
        d.to = "x@y.z"
        let editing = EmlDraft.make(EmlComposeContext(editingDraft: d), accounts: [acc])
        XCTAssertEqual(editing.to, "x@y.z")
        XCTAssertEqual(editing.body, d.textBody)

        let state = makeState()
        state.store.messages = [d]
        let saved = editing.message(EmlComposeContext(editingDraft: d), accounts: [acc], mailbox: .drafts)
        state.finishCompose(saved, replacing: d, send: false)
        XCTAssertEqual(state.store.messages(in: .drafts).count, 1, "saving a draft again replaces it")
        XCTAssertEqual(EmlDraft.make(EmlComposeContext(initialTo: "p@q.r"), accounts: []).to, "p@q.r")
        XCTAssertEqual(EmlDraft.appending("b@c.d", to: "a@b.c"), "a@b.c, b@c.d")
        XCTAssertTrue(EmlDraft().isEmpty)
    }

    func testOpensEMLFilesOnce() throws {
        let state = makeState()
        let url = dir.appendingPathComponent("letter.eml")
        try Data("From: A <a@b.c>\nSubject: Opened\nMessage-ID: <open-1@x>\n\nHello".utf8).write(to: url)
        XCTAssertTrue(state.openEML(url))
        XCTAssertEqual(state.selectedMessage?.subject, "Opened")
        XCTAssertEqual(state.sidebar, .box(.inbox))
        XCTAssertTrue(state.openEML(url))
        XCTAssertEqual(state.store.messages.filter { $0.messageId == "<open-1@x>" }.count, 1)
        XCTAssertFalse(state.openEML(dir.appendingPathComponent("missing.eml")))

        let exported = try XCTUnwrap(state.emlFile(for: try XCTUnwrap(state.selectedMessage)))
        XCTAssertEqual(exported.pathExtension, "eml")
        XCTAssertEqual(EmlCodec.parse(data: try Data(contentsOf: exported)).subject, "Opened")
    }

    // MARK: Import / export with other apps (.mbox, .eml, PDF, contacts)

    func testMboxrdQuotingRoundTrips() {
        for line in ["From here", ">From here", ">>From x", "Fromage", "", "> quoted"] {
            XCTAssertEqual(EmlMbox.unquote(EmlMbox.quote(line)), line)
        }
        XCTAssertEqual(EmlMbox.quote("From here"), ">From here")
        XCTAssertEqual(EmlMbox.quote(">From here"), ">>From here")
        XCTAssertEqual(EmlMbox.quote("Fromage"), "Fromage")
        XCTAssertNil(EmlMbox.split(Data("Subject: not an mbox\n\nHi".utf8)))
    }

    func testReadsAThunderbirdStyleMbox() throws {
        let mbox = """
        From - Mon Dec 14 10:00:00 2026
        X-Mozilla-Status: 0001
        From: Ann <ann@example.com>
        Subject: First
        Message-ID: <m1@x>
        Date: Mon, 14 Dec 2026 10:00:00 +0000

        Line one
        >From the start of a line

        From bob@example.com Tue Dec 15 11:00:00 2026
        Status: O
        From: Bob <bob@example.com>
        Subject: Second
        Message-ID: <m2@x>
        Date: Tue, 15 Dec 2026 11:00:00 +0000

        Body two

        """
        let raws = try XCTUnwrap(EmlMbox.split(Data(mbox.utf8)))
        XCTAssertEqual(raws.count, 2)
        let first = EmlCodec.parse(data: raws[0])
        XCTAssertEqual(first.subject, "First")
        XCTAssertTrue(first.textBody.contains("\nFrom the start of a line"), "mboxrd >From is unquoted")
        XCTAssertTrue(EmlAppState.statusSaysRead(raws[0]))
        XCTAssertFalse(EmlAppState.statusSaysRead(raws[1]))

        let state = makeState()
        let url = dir.appendingPathComponent("Inbox.mbox")
        try Data(mbox.utf8).write(to: url)
        XCTAssertEqual(state.importMailFiles([url]), 2)
        XCTAssertEqual(state.visibleMessages.first?.subject, "Second", "the newest imported message is on top")
        XCTAssertEqual(state.store.messages.first { $0.messageId == "<m1@x>" }?.isRead, true)
        XCTAssertEqual(state.importMailFiles([url]), 0, "a second import adds no duplicates")
        let notMail = dir.appendingPathComponent("photo.mbox")
        try Data([0xFF, 0xD8, 0xFF, 0x00]).write(to: notMail)
        XCTAssertEqual(state.importMailFiles([notMail]), 0)
    }

    func testExportsAFolderAsMboxAndBack() throws {
        let state = makeState(sample: true)
        var msgs = state.visibleMessages
        XCTAssertGreaterThan(msgs.count, 1)
        msgs[0].htmlBody = "<p>Rich <b>text</b></p>"
        msgs[0].textBody = String(repeating: "Long line of a message body. ", count: 80)
        let url = try XCTUnwrap(state.mboxFile(for: msgs, name: "Inbox"))
        XCTAssertEqual(url.pathExtension, "mbox")
        let text = try String(contentsOf: url, encoding: .utf8)
        XCTAssertTrue(text.hasPrefix("From "))
        XCTAssertLessThanOrEqual(text.components(separatedBy: "\n").map(\.count).max() ?? 0, 998, "RFC 5322 line length")
        let back = try XCTUnwrap(EmlMbox.split(try Data(contentsOf: url))).map { EmlCodec.parse(data: $0) }
        XCTAssertEqual(back.map(\.messageId), msgs.map(\.messageId))
        XCTAssertEqual(back.map(\.subject), msgs.map(\.subject))
        XCTAssertEqual(back[0].textBody, msgs[0].textBody)
        XCTAssertEqual(back[0].htmlBody, "<p>Rich <b>text</b></p>", "the HTML version is kept")
        XCTAssertEqual(back.map { $0.attachments.map(\.filename) }, msgs.map { $0.attachments.map(\.filename) })
        XCTAssertEqual(back.map { $0.attachments.map(\.data) }, msgs.map { $0.attachments.map(\.data) })

        // Body lines that start with "From " are quoted on the way out and restored on the way in (mboxrd).
        let raw = Data("From: A <a@b.c>\r\nSubject: Q\r\nMessage-ID: <q@x>\r\n\r\nFrom the desk of Ann\r\n>From quoted\r\nend\r\n".utf8)
        let joined = EmlMbox.join([(raw, "A <a@b.c>", Date(timeIntervalSince1970: 0))])
        let joinedText = String(decoding: joined, as: UTF8.self)
        XCTAssertTrue(joinedText.hasPrefix("From a@b.c Thu Jan 1 00:00:00 1970\n"))
        XCTAssertTrue(joinedText.contains("\n>From the desk of Ann\n>>From quoted\n"))
        let again = try XCTUnwrap(EmlMbox.split(joined))
        XCTAssertEqual(again.count, 1)
        XCTAssertEqual(EmlCodec.parse(data: again[0]).textBody, "From the desk of Ann\n>From quoted\nend\n")
    }

    func testImportsSeveralEMLFilesAtOnce() throws {
        let state = makeState()
        var urls: [URL] = []
        for i in 1...3 {
            let u = dir.appendingPathComponent("m\(i).eml")
            try Data("From: A <a@b.c>\nSubject: Multi \(i)\nMessage-ID: <multi-\(i)@x>\nDate: Mon, \(10 + i) Dec 2026 10:00:00 +0000\n\nHi".utf8).write(to: u)
            urls.append(u)
        }
        XCTAssertEqual(state.importMailFiles(urls), 3)
        XCTAssertEqual(state.visibleMessages.prefix(3).map(\.subject), ["Multi 3", "Multi 2", "Multi 1"])
        XCTAssertFalse(EmlAppState.looksLikeMessage(Data([0x25, 0x50, 0x44, 0x46])))
        XCTAssertTrue(EmlAppState.looksLikeMessage(Data("Received: from x\nSubject: y\n\n".utf8)))
    }

    func testPDFOfAMessageIsPrintable() throws {
        let state = makeState(sample: true)
        let msg = try XCTUnwrap(state.visibleMessages.first { !$0.attachments.isEmpty })
        let url = try XCTUnwrap(state.pdfFile(for: msg))
        XCTAssertEqual(url.pathExtension, "pdf")
        let doc = try XCTUnwrap(CGPDFDocument(url as CFURL))
        XCTAssertGreaterThanOrEqual(doc.numberOfPages, 1)
        var long = msg
        long.textBody = String(repeating: "A line of a long message.\n", count: 400)
        let many = try XCTUnwrap(CGPDFDocument(CGDataProvider(data: EmlPDF.render(long) as CFData)!))
        XCTAssertGreaterThan(many.numberOfPages, 1, "long messages continue on further pages")
    }

    func testAddressSuggestionsFromContacts() {
        let off42 = [EmlContact(id: "1", name: "Irina Sokolova", email: "irina@example.com", phone: "", company: "",
                                com42Slug: "", favorite: false, source: "local")]
        let system = [EmlAddressEntry(name: "Ivan Petrov", email: "ivan@example.org"),
                      EmlAddressEntry(name: "Irina S.", email: "irina@example.com")]
        let found = EmlAutocomplete.suggestions(for: "bob@x.org, ir", contacts: off42, system: system)
        XCTAssertEqual(found.map(\.email), ["irina@example.com"], "duplicates by address are dropped, OFF42 first")
        XCTAssertEqual(found.first?.name, "Irina Sokolova")
        XCTAssertEqual(EmlAutocomplete.suggestions(for: "i", contacts: off42, system: system).count, 2)
        XCTAssertTrue(EmlAutocomplete.suggestions(for: "irina@example.com, ir", contacts: off42, system: system).isEmpty,
                      "an address already in the field is not suggested again")
        XCTAssertTrue(EmlAutocomplete.suggestions(for: "a@b.c, ", contacts: off42, system: system).isEmpty)
        XCTAssertEqual(EmlAutocomplete.complete("bob@x.org, ir", with: found[0]), "bob@x.org, Irina Sokolova <irina@example.com>, ")
        XCTAssertEqual(EmlAutocomplete.complete("", with: system[0]), "Ivan Petrov <ivan@example.org>, ")
    }

    func testAttachmentFilesAndSafeNames() throws {
        let state = makeState()
        let att = EmlAttachment(filename: "../../etc/passwd", mimeType: "text/plain", sizeBytes: 2, dataBase64: Data("hi".utf8).base64EncodedString())
        let url = try XCTUnwrap(state.attachmentFile(att, of: message("x")))
        XCTAssertEqual(try Data(contentsOf: url), Data("hi".utf8))
        XCTAssertTrue(url.path.hasPrefix(FileManager.default.temporaryDirectory.resolvingSymlinksInPath().path)
                      || url.path.hasPrefix(FileManager.default.temporaryDirectory.path))
        XCTAssertFalse(url.lastPathComponent.contains("/"))
        XCTAssertEqual(EmlAppState.safeFileName(".hidden"), "_hidden")
        XCTAssertEqual(EmlAppState.safeFileName("  "), "attachment")
    }

    // MARK: Accounts, dates, people

    func testAccountDetectionAndKeychain() {
        let g = EmlAccount.autoDetect(email: "User@Gmail.com")
        XCTAssertEqual(g.provider, "Gmail")
        XCTAssertEqual(g.imapHost, "imap.gmail.com")
        XCTAssertEqual(g.smtpPort, 465)
        XCTAssertNotNil(g.helpURL)
        XCTAssertEqual(EmlAccount.autoDetect(email: "a@icloud.com").smtpPort, 587)
        let own = EmlAccount.autoDetect(email: "a@company.lt")
        XCTAssertEqual(own.imapHost, "imap.company.lt")
        XCTAssertEqual(own.smtpHost, "smtp.company.lt")
        XCTAssertEqual(EmlAccount.preset(provider: "Gmail", email: "A@x.y", displayName: "").id, "acc-a@x.y")

        let id = "test-\(UUID().uuidString)"
        XCTAssertTrue(EmlKeychain.savePassword("s3cret", accountId: id))
        XCTAssertEqual(EmlKeychain.loadPassword(accountId: id), "s3cret")
        EmlKeychain.savePassword("changed", accountId: id)
        XCTAssertEqual(EmlKeychain.loadPassword(accountId: id), "changed")
        EmlKeychain.deletePassword(accountId: id)
        XCTAssertNil(EmlKeychain.loadPassword(accountId: id))

        // Adding an account keeps the password out of the JSON store.
        let state = makeState()
        let acc = EmlAccount.preset(provider: "Gmail", email: "kc-\(UUID().uuidString.prefix(6))@example.com", displayName: "")
        state.addAccount(acc, password: "pw-in-keychain")
        XCTAssertFalse(String(decoding: (try? Data(contentsOf: state.store.storeURL)) ?? Data(), as: UTF8.self).contains("pw-in-keychain"))
        XCTAssertEqual(EmlKeychain.loadPassword(accountId: acc.id), "pw-in-keychain")
        state.removeAccount(acc)
        XCTAssertNil(EmlKeychain.loadPassword(accountId: acc.id))
    }

    func testDatesAddressesAndPeopleLinks() {
        let now = Date()
        XCTAssertNotNil(EmlDates.parse("Fri, 18 Dec 2026 13:00:00 +0300"))
        XCTAssertNotNil(EmlDates.parse("Fri, 18 Dec 2026 13:00:00 +0300 (MSK)"))
        XCTAssertNotNil(EmlDates.parse(EmlDates.rfc(now)))
        XCTAssertEqual(EmlDates.short(EmlDates.rfc(now.addingTimeInterval(-86_400)), now: now), tr("eml_yesterday"))
        XCTAssertEqual(emlAddress("Irina Sokolova <irina@example.com>"), "irina@example.com")
        XCTAssertEqual(emlDisplayName("\"Irina\" <irina@example.com>"), "Irina")
        XCTAssertEqual(emlInitials(for: "Irina Sokolova"), "IS")
        XCTAssertEqual(EmlAppState.callURL(name: "Irina S", slug: "").app?.absoluteString, "com42://join/call-irinas")
        XCTAssertEqual(EmlAppState.callURL(name: "x", slug: "dm-irina").web?.absoluteString, "https://com.off42.cc/join/dm-irina")
        let meet = EmlAppState.meetingURL(name: "Irina", email: "irina@example.com")
        XCTAssertEqual(meet?.scheme, "cal42")
        XCTAssertEqual(URLComponents(url: meet!, resolvingAgainstBaseURL: false)?.queryItems?.first { $0.name == "attendee" }?.value,
                       "Irina <irina@example.com>")
    }

    func testContactsStoreSharesTheMacFormat() throws {
        let file = dir.appendingPathComponent("OFF42/contacts.json")
        let store = EmlContactStore(fileURL: file)
        store.upsert(EmlContact(id: "1", name: "Irina", email: "Irina@example.com", phone: "", company: "", com42Slug: "",
                                favorite: false, source: "local"))
        store.upsert(EmlContact(id: "2", name: "Irina S", email: "irina@example.com", phone: "+370", company: "Dannie",
                                com42Slug: "", favorite: false, source: "local"))
        XCTAssertEqual(store.contacts.count, 1, "the same address replaces the contact")
        XCTAssertEqual(store.contact(email: "IRINA@example.com")?.company, "Dannie")
        XCTAssertEqual(store.search("dann").count, 1)
        XCTAssertEqual(store.contacts[0].directCallSlug, "dm-irina")
        let reread = EmlContactStore(fileURL: file)
        XCTAssertEqual(reread.contacts.map(\.name), ["Irina S"])
        let keys = try XCTUnwrap((try JSONSerialization.jsonObject(with: Data(contentsOf: file)) as? [[String: Any]])?.first?.keys)
        XCTAssertTrue(Set(["id", "name", "email", "phone", "company", "com42Slug", "favorite", "source"]).isSubset(of: Set(keys)))
        store.delete("2")
        XCTAssertTrue(store.contacts.isEmpty)
    }

    // MARK: HTML

    func testHTMLPageBlocksScriptsAndRemoteContent() {
        let html = "<p onclick=\"steal()\">Hi</p><script>alert(1)</script><img src=\"https://tracker.example/p.gif\"><meta http-equiv=\"refresh\" content=\"0;url=https://x\">"
        XCTAssertTrue(EmlHTML.hasRemoteContent(html))
        XCTAssertFalse(EmlHTML.hasRemoteContent("<p>Hi <a href=\"https://example.com\">link</a></p><img src=\"data:image/png;base64,AA==\">"))
        XCTAssertTrue(EmlHTML.hasRemoteContent("<div style=\"background:url('https://x/y.png')\">"))
        let page = EmlHTML.page(html, allowRemote: false)
        XCTAssertFalse(page.contains("<script"))
        XCTAssertFalse(page.contains("onclick"))
        XCTAssertFalse(page.contains("http-equiv=\"refresh\""))
        XCTAssertTrue(page.contains("img-src data:;"))
        XCTAssertTrue(EmlHTML.page(html, allowRemote: true).contains("img-src * data:"))
        XCTAssertEqual(EmlHTML.plainText("<style>p{}</style><p>One&nbsp;&amp; two</p><p>Three</p>"), "One & two\nThree")
        var m = message("h")
        m.textBody = ""
        m.htmlBody = "<p>Quoted <b>html</b></p>"
        XCTAssertEqual(m.snippet, "Quoted html")
        XCTAssertEqual(m.quotableText, "Quoted html")
    }

    // MARK: IMAP and SMTP against local fake servers

    func testIMAPSyncReadsLiteralsFlagsAndNewestFirst() async throws {
        let body1 = "From: A <a@b.c>\r\nSubject: First\r\nMessage-ID: <1@x>\r\n\r\nLine\r\n\r\nF10 OK not the end\r\n.\r\n"
        let body2 = "From: B <b@b.c>\r\nSubject: =?UTF-8?B?0JLRgtC+0YDQvtC1?=\r\nMessage-ID: <2@x>\r\n\r\nSecond\r\n"
        let server = try EmlFakeServer(greeting: "* OK fake IMAP ready") { line, _ in
            let parts = line.split(separator: " ", maxSplits: 2).map(String.init)
            guard parts.count >= 2 else { return nil }
            let tag = parts[0]
            switch parts[1] {
            case "LOGIN": return line.contains("\"me@b.c\" \"pa\\\"ss\"") ? "\(tag) OK logged in\r\n" : "\(tag) NO bad\r\n"
            case "SELECT": return "* 2 EXISTS\r\n\(tag) OK [READ-WRITE] selected\r\n"
            case "UID":
                if line.contains("SEARCH") { return "* SEARCH 7 9\r\n\(tag) OK done\r\n" }
                let body = line.contains("FETCH 9") ? body2 : body1
                let flags = line.contains("FETCH 9") ? "(\\Seen \\Flagged)" : "()"
                return "* 1 FETCH (UID 1 FLAGS \(flags) BODY[] {\(body.utf8.count)}\r\n\(body))\r\n\(tag) OK fetched\r\n"
            case "LOGOUT": return "* BYE\r\n\(tag) OK bye\r\n"
            default: return "\(tag) BAD\r\n"
            }
        }
        defer { server.stop() }
        let acc = EmlAccount(id: "acc", displayName: "", email: "me@b.c", provider: "Fake", imapHost: "127.0.0.1",
                             imapPort: try await server.port(), smtpHost: "", smtpPort: 0, username: "me@b.c")
        let msgs = try await EmlIMAP.syncInbox(account: acc, password: "pa\"ss", limit: 10, useTLS: false)
        XCTAssertEqual(msgs.map(\.subject), ["Второе", "First"], "newest UID first")
        XCTAssertEqual(msgs[0].uid, 9)
        XCTAssertTrue(msgs[0].isRead)
        XCTAssertTrue(msgs[0].isStarred)
        XCTAssertFalse(msgs[1].isRead)
        XCTAssertTrue(msgs[1].textBody.contains("F10 OK not the end"), "a status-like line inside a message is not the end of the response")
        XCTAssertEqual(msgs[1].accountId, "acc")

        do {
            _ = try await EmlIMAP.syncInbox(account: acc, password: "wrong", limit: 10, useTLS: false)
            XCTFail("a refused login throws")
        } catch {
            XCTAssertEqual(error.localizedDescription, tr("eml_err_imap_login"))
        }
    }

    func testSMTPSendAuthenticatesAndDotStuffs() async throws {
        let box = EmlFakeServer.Box()
        let server = try EmlFakeServer(greeting: "220 fake ESMTP") { line, state in
            if state.inData {
                if line == "." { state.inData = false; return "250 queued\r\n" }
                state.data.append(line)
                return nil
            }
            state.commands.append(line)
            if line.hasPrefix("EHLO") { return "250-fake\r\n250 AUTH LOGIN\r\n" }
            if line == "AUTH LOGIN" { return "334 VXNlcm5hbWU6\r\n" }
            if state.commands.count == 3 { return "334 UGFzc3dvcmQ6\r\n" }
            if state.commands.count == 4 { return line == Data("pw".utf8).base64EncodedString() ? "235 ok\r\n" : "535 no\r\n" }
            if line == "DATA" { state.inData = true; return "354 go\r\n" }
            if line == "QUIT" { return "221 bye\r\n" }
            return "250 ok\r\n"
        }
        server.box = box
        defer { server.stop() }
        let acc = EmlAccount(id: "acc", displayName: "", email: "me@b.c", provider: "Fake", imapHost: "", imapPort: 0,
                             smtpHost: "127.0.0.1", smtpPort: try await server.port(), username: "me@b.c")
        var msg = message("s")
        msg.textBody = "Hi\n.\nBye"
        msg.from = "me@b.c"
        try await EmlSMTP.send(message: msg, account: acc, password: "pw", useTLS: false)
        let commands = box.commands
        XCTAssertTrue(commands.contains("MAIL FROM:<me@b.c>"))
        XCTAssertEqual(commands.filter { $0.hasPrefix("RCPT TO:") },
                       ["RCPT TO:<me@example.com>", "RCPT TO:<alexey@example.com>", "RCPT TO:<olga@example.com>"])
        let received = box.data.joined(separator: "\r\n")
        XCTAssertTrue(received.contains("Subject: =?UTF-8?B?"))
        XCTAssertEqual(EmlCodec.parse(data: Data(received.utf8)).textBody, "Hi\n.\nBye", "the body survives the transfer")
        XCTAssertEqual(EmlSMTP.dotStuffed(Data(".a\r\n.b".utf8)), Data("..a\r\n..b".utf8))

        do {
            try await EmlSMTP.send(message: msg, account: acc, password: "bad", useTLS: false)
            XCTFail("a refused password throws")
        } catch {
            XCTAssertTrue(error.localizedDescription.contains("535"))
        }
    }
}

/// A line-based TCP server on 127.0.0.1 for the IMAP/SMTP tests: sends a greeting, then answers each received line.
final class EmlFakeServer: @unchecked Sendable {
    final class Box: @unchecked Sendable {
        var inData = false
        var data: [String] = []
        var commands: [String] = []
    }

    private let listener: NWListener
    private let queue = DispatchQueue(label: "eml.fake.server")
    var box = Box()

    init(greeting: String, respond: @escaping (String, Box) -> String?) throws {
        listener = try NWListener(using: .tcp, on: .any)
        listener.newConnectionHandler = { [weak self] conn in
            guard let self else { return }
            // Each connection gets fresh SMTP state but records into the shared box.
            let state = self.box
            state.inData = false
            state.commands = []
            conn.start(queue: self.queue)
            conn.send(content: Data((greeting + "\r\n").utf8), completion: .idempotent)
            self.receive(conn, buffer: Data(), state: state, respond: respond)
        }
        listener.start(queue: queue)
    }

    func port() async throws -> UInt16 {
        for _ in 0..<100 {
            if let p = listener.port?.rawValue, p != 0 { return p }
            try await Task.sleep(nanoseconds: 20_000_000)
        }
        throw EmlNetError.message("fake server did not start")
    }

    private func receive(_ conn: NWConnection, buffer: Data, state: Box, respond: @escaping (String, Box) -> String?) {
        conn.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, done, err in
            guard let self else { return }
            var buf = buffer
            if let data { buf.append(data) }
            while let nl = buf.firstIndex(of: 0x0A) {
                let line = String(decoding: buf[buf.startIndex..<nl], as: UTF8.self).trimmingCharacters(in: CharacterSet(charactersIn: "\r"))
                buf.removeSubrange(buf.startIndex...nl)
                if let reply = respond(line, state) { conn.send(content: Data(reply.utf8), completion: .idempotent) }
            }
            if done || err != nil { conn.cancel(); return }
            self.receive(conn, buffer: Data(buf), state: state, respond: respond)
        }
    }

    func stop() { listener.cancel() }
}
