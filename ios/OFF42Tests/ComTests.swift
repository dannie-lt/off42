import EventKit
import XCTest
@testable import OFF42

/// COM42 on iPhone and iPad: the model ported from the Mac (Sources/COM42/ComModels.swift, ChatCards.swift) — invite
/// links, the store's JSON (the Mac's comstore.json), relay merges, calendar cards, call events in any language, the
/// calls history, contacts and the call page bridge.
final class ComTests: XCTestCase {
    private var folder: URL!

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("com-tests-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDownWithError() throws {
        try? FileManager.default.removeItem(at: folder)
    }

    func testInviteLinksAndDeepLinksGiveTheRoom() {
        XCTAssertEqual(ComStore.parseInviteSlug("https://com.off42.cc/join/team-42"), "team-42")
        XCTAssertEqual(ComStore.parseInviteSlug("https://com.off42.cc/join/Team-42?autojoin=1#x"), "team-42")
        XCTAssertEqual(ComStore.parseInviteSlug("com42://join/standup_1?guest=1"), "standup_1")
        XCTAssertEqual(ComStore.parseInviteSlug("  call-abc234 "), "call-abc234")
        XCTAssertNil(ComStore.parseInviteSlug("   "))
        XCTAssertNotNil(ComStore.meetingLink(in: "Join:\nhttps://com.off42.cc/join/abc-1"))
        XCTAssertNotNil(ComStore.meetingLink(in: "com42://join/abc-1 now"))
        XCTAssertNil(ComStore.meetingLink(in: "hello https://example.com"))
    }

    func testCallURLIsTheRelayPageJoinedAtOnce() throws {
        let store = ComStore(dataRoot: folder)
        store.config.displayName = "Anna K"
        let room = store.ensureRoom(slug: "Stand-up", title: "Stand-up", kind: .meeting, asHost: true)
        XCTAssertEqual(room.slug, "stand-up")
        XCTAssertNotNil(room.hostToken)
        XCTAssertEqual(store.inviteLink(for: room), "https://com.off42.cc/join/stand-up")
        XCTAssertEqual(store.deepLink(for: room), "com42://join/stand-up")
        let url = try XCTUnwrap(store.embedCallURL(for: room, audioOnly: true, callingName: "Irina"))
        let items = Dictionary(uniqueKeysWithValues: (URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems ?? []).map { ($0.name, $0.value ?? "") })
        XCTAssertEqual(url.path, "/join/stand-up")
        XCTAssertEqual(items["autojoin"], "1")
        XCTAssertEqual(items["name"], "Anna K")
        XCTAssertEqual(items["audioOnly"], "1")
        XCTAssertEqual(items["callingName"], "Irina")
        // The host key travels only in the fragment (never sent to a server), not in the query.
        XCTAssertNil(items["hostToken"])
        XCTAssertEqual(url.fragment, "hk=\(try XCTUnwrap(room.hostToken))")
        let withToken = try XCTUnwrap(store.embedCallURL(for: room, roomToken: "rt1.abc.def"))
        XCTAssertEqual(withToken.fragment, "hk=\(try XCTUnwrap(room.hostToken))&rt=rt1.abc.def")
        // A guest's room (joined by link) carries no host key.
        let guest = store.ensureRoom(slug: "other", asHost: false)
        XCTAssertNil(try XCTUnwrap(store.embedCallURL(for: guest)).fragment)
        XCTAssertTrue(store.createQuickMeeting().slug.hasPrefix("call-"))
    }

    func testStoreRoundTripsTheMacJSON() throws {
        // A comstore.json written by the Mac app opens unchanged.
        let mac = """
        {"config":{"publicBaseURL":"https://com.off42.cc","sfuWSURL":"wss://com.off42.cc","displayName":"Sergey","myPhone":"",
        "myUsername":"","myUserId":"","myPhoneHash":"","alwaysRelayWhenOffline":true},
        "rooms":[{"id":"room-dm-demo","slug":"dm-demo","title":"Irina","kind":"direct","participants":["Sergey","Irina"],
        "lastMessagePreview":"Hi","lastMessageTime":"09:12"}],
        "messages":[{"id":"m1","roomId":"room-dm-demo","sender":"Irina","body":"Hi","timestampISO":"09:12","isSystem":false,
        "deliveryStatus":"read","reactions":{"👍":["Sergey"]}}]}
        """
        try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        try Data(mac.utf8).write(to: folder.appendingPathComponent("comstore.json"))
        let store = ComStore(dataRoot: folder)
        XCTAssertEqual(store.config.displayName, "Sergey")
        XCTAssertTrue(store.config.alwaysRelayWhenOffline)
        XCTAssertEqual(store.rooms.first?.kind, .direct)
        XCTAssertEqual(store.messages.first?.reactions?["👍"], ["Sergey"])
        XCTAssertEqual(store.messages.first?.deliveryStatus, .read)

        store.addMessage(roomSlug: "dm-demo", sender: "Sergey", body: "See you", deliveryStatus: .pending, time: "10:00")
        let saved = store.ensureSavedMessagesRoom()
        XCTAssertEqual(saved.kind, .saved)
        let reopened = ComStore(dataRoot: folder)
        XCTAssertEqual(reopened.messages.count, 2)
        XCTAssertEqual(reopened.rooms.first { $0.slug == "dm-demo" }?.lastMessagePreview, "See you")
        XCTAssertEqual(reopened.rooms.first { $0.slug == "dm-demo" }?.lastMessageTime, "10:00")
        XCTAssertTrue(reopened.rooms.contains { $0.kind == .saved })
        // The keys the Mac reads.
        let json = try XCTUnwrap(JSONSerialization.jsonObject(with: Data(contentsOf: folder.appendingPathComponent("comstore.json"))) as? [String: Any])
        XCTAssertEqual(Set(json.keys), ["config", "rooms", "messages"])
    }

    func testRelayMergeKeepsLocalHistoryAndAppliesReceipts() {
        let store = ComStore(dataRoot: folder)
        let room = store.ensureRoom(slug: "team", asHost: false)
        let mine = store.addMessage(roomSlug: "team", sender: "Me", body: "local only", deliveryStatus: .pending)
        let remote = ComRelayClient.parseMessages([
            ["id": "r1", "sender": "Irina", "body": "from the relay", "timestampISO": "11:00", "reactions": ["🔥": ["Irina"]]],
            ["id": "bad"],
        ], roomId: room.id)
        XCTAssertEqual(remote.count, 1)
        store.mergeRemote(for: room.id, incoming: remote, receipts: [mine.id: "delivered", "unknown": "read"])
        XCTAssertEqual(store.messages(for: room.id).map(\.id), [mine.id, "r1"])
        XCTAssertEqual(store.messages.first { $0.id == mine.id }?.deliveryStatus, .delivered)
        XCTAssertEqual(store.rooms.first { $0.id == room.id }?.lastMessagePreview, "from the relay")
        // The same message again changes nothing but its reactions.
        var again = remote
        again[0].reactions = ["🔥": ["Irina", "Me"]]
        store.mergeRemote(for: room.id, incoming: again, receipts: [:])
        XCTAssertEqual(store.messages(for: room.id).count, 2)
        XCTAssertEqual(store.messages.first { $0.id == "r1" }?.reactions?["🔥"], ["Irina", "Me"])
        store.deleteRoom(room)
        XCTAssertTrue(store.messages(for: room.id).isEmpty)
    }

    func testCalendarCardsReadTheInvitation() throws {
        let ics = ComICSSummary.parse("BEGIN:VEVENT\r\nSUMMARY:Project call\\, phase 2\r\nDTSTART;TZID=Europe/Vilnius:20270114T150000\r\nDTEND:20270114T160000\r\nURL:https://cal.example/e/1\r\nEND:VEVENT")
        XCTAssertEqual(ics?.title, "Project call, phase 2")
        XCTAssertEqual(ics?.url?.absoluteString, "https://cal.example/e/1")
        let cal = Calendar(identifier: .gregorian)
        XCTAssertEqual(ics?.start.map { cal.component(.hour, from: $0) }, 15)
        XCTAssertEqual(ics?.end.map { cal.component(.hour, from: $0) }, 16)
        XCTAssertNotNil(ComICSSummary.date("20270114T150000Z"))
        XCTAssertNotNil(ComICSSummary.date("20270114"))
        XCTAssertNil(ComICSSummary.parse("hello"))
        XCTAssertEqual(ComOff42Apps.app(for: "DOCX")?.name, "DOC42")
        XCTAssertEqual(ComOff42Apps.app(for: "ics")?.name, "CAL42")
        XCTAssertNil(ComOff42Apps.app(for: "zip"))
    }

    func testCallEventsAreRecognisedInEveryLanguageAndFeedTheCallsHistory() throws {
        // Stored by an English and a Russian Mac; shown in the app's language.
        XCTAssertEqual(ComSystemText.missedCall("Missed voice call"), true)
        XCTAssertEqual(ComSystemText.missedCall("Missed video call"), false)
        XCTAssertNil(ComSystemText.missedCall("hello"))
        XCTAssertEqual(ComSystemText.display("Missed voice call"), tr("com_missed_voice"))
        XCTAssertEqual(ComSystemText.display("Stand approved"), "Stand approved")
        if Bundle.main.localizations.contains("ru") {
            XCTAssertEqual(ComSystemText.missedCall("Пропущенный голосовой звонок"), true)
            XCTAssertEqual(ComSystemText.display("Irina вышел из звонка"), tr("com_left_call", "Irina"))
        }
        let match = try XCTUnwrap(ComSystemText.match(tr("com_joined_call", "Marta")))
        XCTAssertEqual(match.template, "com_joined_call")
        XCTAssertEqual(match.argument, "Marta")

        let store = ComStore(dataRoot: folder)
        store.addMessage(roomSlug: "dm-a", sender: "COM42", body: "Missed video call", isSystem: true, time: "09:00")
        store.addMessage(roomSlug: "dm-a", sender: "Irina", body: "Missed voice call", time: "09:01") // a chat text, not an event
        store.addMessage(roomSlug: "team", sender: "COM42", body: tr("com_joined_call", "Marta"), isSystem: true, time: "10:00")
        store.addMessage(roomSlug: "team", sender: "COM42", body: "The call ended: everyone left.", isSystem: true, time: "10:30")
        let log = ComCallLogEntry.build(rooms: store.rooms, messages: store.messages)
        XCTAssertEqual(log.map(\.kind), [.ended, .joined, .missedVideo])
        XCTAssertEqual(log.map(\.time), ["10:30", "10:00", "09:00"])
        XCTAssertTrue(log.last!.isMissed)
    }

    func testContactsMatchTheMacFormat() throws {
        XCTAssertEqual(ComContact.normalizePhone("+370 (612) 345-67"), "+37061234567")
        XCTAssertEqual(ComContact.normalizePhone("8 912 345 67 89"), "+79123456789")
        XCTAssertEqual(ComContact.normalizePhone("123"), "")
        // SHA-256 of the normalised number, hex (what the relay matches).
        XCTAssertEqual(ComContact.phoneHash("+370 612 34567"), "e946475dabe47ef8bd2f49cacde0f8577cc8b831c150c94dce6370f44c32018e")
        let c = ComContact(id: "x1", name: "Irina Sokolova", email: "irina@example.com", phone: "", company: "", com42Slug: "",
                           favorite: false, source: "local")
        XCTAssertEqual(c.displayInitials, "IS")
        XCTAssertEqual(c.directCallSlug, "dm-irina")
        let contacts = ComContactStore(folder: folder)
        contacts.upsert(c)
        contacts.upsert(ComContact(id: "x2", name: "Adam", email: "IRINA@example.com", phone: "+48 501", company: "", com42Slug: "",
                                   favorite: true, source: "local"))
        XCTAssertEqual(contacts.contacts.count, 1, "the same email updates the contact")
        XCTAssertEqual(ComContactStore(folder: folder).contacts.first?.name, "Adam")
        XCTAssertEqual(contacts.search("adam").count, 1)
        // A direct chat with the contact.
        let store = ComStore(dataRoot: folder)
        let room = store.openDirectChat(with: c)
        XCTAssertEqual(room.kind, .direct)
        XCTAssertEqual(room.slug, "dm-irina")
        XCTAssertEqual(store.openDirectChat(with: c).id, room.id)
    }

    func testCallPageStateParsesAndCommandsAreQuoted() throws {
        let json = """
        {"joined":true,"waiting":false,"muted":true,"camOff":false,"sharing":false,"canShare":false,"drawMode":false,"canDraw":true,
        "host":true,"elapsed":75,"facing":"environment","hasRemoteVideo":true,
        "peers":[{"id":"a","name":"Me","mic":false,"cam":true,"screen":false,"me":true},{"id":"b","name":"Irina","mic":true,"cam":true,"screen":true,"me":false}],
        "waitingList":[{"id":"g","name":"Guest"}]}
        """
        let s = try XCTUnwrap(ComCallSnapshot.parse(json))
        XCTAssertTrue(s.joined && s.muted && s.canDraw && s.isHost && s.hasRemoteVideo)
        XCTAssertFalse(s.facingUser)
        XCTAssertEqual(s.elapsed, 75)
        XCTAssertEqual(s.others.map(\.name), ["Irina"])
        XCTAssertTrue(s.someoneSharing)
        XCTAssertEqual(s.waitingList.first?.name, "Guest")
        XCTAssertNil(ComCallSnapshot.parse("{\"error\":\"ReferenceError\"}"))
        XCTAssertEqual(ComCallScreen.duration(75), "01:15")
        XCTAssertEqual(ComCallScreen.duration(3725), "1:02:05")
        XCTAssertEqual(ComCallWebController.quoted("a'b\"c</script>"), "\"a'b\\\"c<\\/script>\"")
        // Signed in, the page receives the account token as a global (never in the URL).
        XCTAssertEqual(ComCallWebController.bearerScript("h.p.s"), "window.COM42_BEARER=\"h.p.s\";")
        // The page's own controls are hidden, the native ones replace them.
        XCTAssertTrue(ComCallWebController.pageStyle.contains("#hudDock"))
        XCTAssertTrue(ComCallWebController.snapshotScript.contains("latestPeers"))
    }

    func testUnitTestsNeverReachTheRelay() {
        XCTAssertTrue(ComEnvironment.isOffline)
        let done = expectation(description: "offline send fails at once")
        ComRelayClient.shared.sendMessage(room: ComRoom(id: "r", slug: "r", title: "r", kind: .meeting, participants: []),
                                          messageId: "m", body: "x") { ok in
            XCTAssertFalse(ok)
            done.fulfill()
        }
        wait(for: [done], timeout: 2)
    }

    /// Dannie ID: the ID token gives sub, dncc_id and the name; the relay reads sub, dncc_id and the name from the
    /// verified access token and is offered only a display name (never email or phone). Address books are never sent
    /// to the relay (there is no matching call).
    func testDannieIDGivesOnlyTheIdentityToTheRelay() {
        func part(_ obj: [String: Any]) -> String {
            ComAccount.base64URL(try! JSONSerialization.data(withJSONObject: obj))
        }
        let claims: [String: Any] = ["sub": "4f1c-uuid", "dncc_id": "DN-1234567890", "name": "Ona Petraitė",
                                     "email": "ona@example.com", "phone_number": "+37061234567", "calls_allowed": true]
        let jwt = part(["alg": "none"]) + "." + part(claims) + ".sig"
        let read = ComAccount.claims(jwt)
        XCTAssertEqual(read?["sub"] as? String, "4f1c-uuid")
        XCTAssertEqual(read?["dncc_id"] as? String, "DN-1234567890")
        let identity = ComAccount.relayIdentity(.init(userId: "4f1c-uuid", dnccId: "DN-1234567890", displayName: "Ona Petraitė"))
        XCTAssertEqual(identity, ["displayName": "Ona Petraitė"])
        // Tokens are renewed a minute before `exp`.
        let soon = part(["alg": "none"]) + "." + part(["sub": "x", "exp": Date().timeIntervalSince1970 + 30]) + ".sig"
        let later = part(["alg": "none"]) + "." + part(["sub": "x", "exp": Date().timeIntervalSince1970 + 240]) + ".sig"
        XCTAssertLessThan(ComAccount.secondsLeft(soon), 60)
        XCTAssertGreaterThan(ComAccount.secondsLeft(later), 200)
        XCTAssertEqual(ComAccount.secondsLeft("garbage"), 0)
        XCTAssertFalse(ComAccount.shared.isSignedIn, "unit tests never sign in")
    }

    // MARK: Import, export and other apps

    func testVCardsFromContactsGoogleAndOutlookAreRead() {
        let v3 = """
        BEGIN:VCARD\r\nVERSION:3.0\r\nN:Petraitė;Ona;;;\r\nFN:Ona Petraitė\r\nORG:UAB Dannie LT;\r\n\
        TEL;type=CELL;type=VOICE;type=pref:+370 612 34567\r\nEMAIL;type=INTERNET:Ona@Example.com\r\nEND:VCARD\r\n
        """
        let read3 = ComVCard.contacts(from: Data(v3.utf8))
        XCTAssertEqual(read3.count, 1)
        XCTAssertEqual(read3.first?.name, "Ona Petraitė")
        XCTAssertEqual(read3.first?.phone, "+37061234567")
        XCTAssertEqual(read3.first?.email, "ona@example.com")
        XCTAssertEqual(read3.first?.company, "UAB Dannie LT")

        let v4 = """
        BEGIN:VCARD
        VERSION:4.0
        FN:Marta Jankowska
        N:Jankowska;Marta;;;
        item1.TEL;VALUE=uri;TYPE="voice,cell":tel:+48-601-234-567
        EMAIL;TYPE=work:marta@example.pl
        END:VCARD
        BEGIN:VCARD
        VERSION:4.0
        FN:Jonas
        END:VCARD
        """
        let read4 = ComVCard.contacts(from: Data(v4.utf8))
        XCTAssertEqual(read4.map(\.name), ["Marta Jankowska", "Jonas"])
        XCTAssertEqual(read4.first?.phone, "+48601234567")
        XCTAssertEqual(read4.first?.email, "marta@example.pl")
    }

    func testContactsExportAsVCardAndReadBack() throws {
        let a = ComContact(id: "a", name: "Irina Sokolova", email: "irina@example.com", phone: "+37061234567", company: "Dannie",
                           com42Slug: "", favorite: true, source: "local")
        let b = ComContact(id: "b", name: "Marta Jankowska", email: "", phone: "+48601234567", company: "",
                           com42Slug: "", favorite: false, source: "local")
        let file = try XCTUnwrap(ComVCard.file(for: [a, b]))
        XCTAssertEqual(file.pathExtension, "vcf")
        let text = try String(contentsOf: file, encoding: .utf8)
        XCTAssertTrue(text.contains("BEGIN:VCARD") && text.contains("VERSION:3.0"), text)
        let back = ComVCard.contacts(from: try Data(contentsOf: file))
        XCTAssertEqual(back.map(\.name), ["Irina Sokolova", "Marta Jankowska"])
        XCTAssertEqual(back.map(\.phone), ["+37061234567", "+48601234567"])
        XCTAssertEqual(back.first?.email, "irina@example.com")
    }

    func testImportedContactsMergeWithoutDuplicates() throws {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("com-merge-\(UUID().uuidString)")
        let store = ComContactStore(folder: dir)
        var known = ComContact(id: "u-irina", name: "Irina", email: "", phone: "+37061234567", company: "",
                               com42Slug: "dm-x", favorite: true, source: "local")
        known.registeredUserId = "u-irina"
        store.upsert(known)
        let incoming = ComContact(id: "ios-1", name: "Irina Sokolova", email: "irina@example.com", phone: "+370 612 34567",
                                  company: "Dannie", com42Slug: "", favorite: false, source: "ios")
        let fresh = ComContact(id: "ios-2", name: "Jonas", email: "jonas@example.com", phone: "", company: "",
                               com42Slug: "", favorite: false, source: "ios")
        store.merge([incoming, fresh])
        XCTAssertEqual(store.contacts.count, 2)
        let irina = try XCTUnwrap(store.contacts.first { $0.id == "u-irina" })
        XCTAssertEqual(irina.name, "Irina Sokolova")
        XCTAssertEqual(irina.email, "irina@example.com")
        XCTAssertTrue(irina.favorite)
        XCTAssertEqual(irina.registeredUserId, "u-irina", "the COM42 account and chat are kept")
        XCTAssertEqual(irina.com42Slug, "dm-x")
        XCTAssertEqual(ComContactStore(folder: dir).contacts.count, 2, "saved")
    }

    func testInvitationsWithACallLinkOpenTheCall() {
        let ics = """
        BEGIN:VCALENDAR\r\nBEGIN:VEVENT\r\nSUMMARY:Weekly sync\r\nDTSTART:20270114T130000Z\r\n\
        DESCRIPTION:Join my COM42 meeting:\\nhttps://com.off42.cc/join/weekly-s\r\n ync?audioOnly=1\r\n\
        END:VEVENT\r\nEND:VCALENDAR\r\n
        """
        let link = ComICSSummary.joinLink(in: ics)
        XCTAssertEqual(link.flatMap { ComStore.parseInviteSlug($0.absoluteString) }, "weekly-sync")
        XCTAssertNil(ComICSSummary.joinLink(in: "BEGIN:VEVENT\nURL:https://example.com/agenda\nEND:VEVENT"))
        XCTAssertEqual(ComICSSummary.joinLink(in: "LOCATION:com42://join/expo-2027")?.absoluteString, "com42://join/expo-2027")
    }

    func testScheduledCallsCarryTheJoinLink() {
        var cal = Calendar(identifier: .gregorian)
        cal.timeZone = TimeZone(identifier: "UTC")!
        let at = cal.date(from: DateComponents(year: 2027, month: 1, day: 14, hour: 10, minute: 7))!
        let slot = ComSchedule.nextSlot(after: at, calendar: cal)
        XCTAssertEqual(cal.dateComponents([.hour, .minute, .second], from: slot), DateComponents(hour: 10, minute: 30, second: 0))
        let link = URL(string: "https://com.off42.cc/join/call-abc123")!
        let event = ComSchedule.event(in: EKEventStore(), title: "Call with Irina", link: link, start: slot)
        XCTAssertEqual(event.url, link)
        XCTAssertEqual(event.location, link.absoluteString)
        XCTAssertTrue(event.notes?.contains(link.absoluteString) == true)
        XCTAssertEqual(event.endDate.timeIntervalSince(event.startDate), 30 * 60)
    }

    func testChatsExportAsTextAndPDF() throws {
        let room = ComRoom(id: "r1", slug: "dm-irina", title: "Irina Sokolova", kind: .direct, participants: [])
        let msgs = [
            ComChatMessage(id: "1", roomId: "r1", sender: "Irina Sokolova", body: "Hi!", timestampISO: "09:12", isSystem: false),
            ComChatMessage(id: "2", roomId: "r1", sender: "Irina Sokolova", body: "", timestampISO: "09:13", isSystem: false,
                           attachmentName: "Contract.docx"),
            ComChatMessage(id: "3", roomId: "r1", sender: "Me", body: "Got it", timestampISO: "09:30", isSystem: false,
                           replyPreview: "Irina Sokolova: Hi!"),
        ]
        let text = ComChatExport.text(room: room, messages: msgs)
        XCTAssertTrue(text.hasPrefix("Irina Sokolova\n"))
        XCTAssertTrue(text.contains("[09:12] Irina Sokolova: Hi!"))
        XCTAssertTrue(text.contains("📎 Contract.docx"))
        XCTAssertTrue(text.contains("↩︎ Irina Sokolova: Hi!\nGot it"))
        let pdf = try XCTUnwrap(ComChatExport.pdfFile(room: room, messages: msgs))
        let doc = try XCTUnwrap(CGPDFDocument(pdf as CFURL))
        XCTAssertEqual(doc.numberOfPages, 1)
        let long = (0..<400).map { ComChatMessage(id: "\($0)", roomId: "r1", sender: "Me", body: "Line \($0)",
                                                    timestampISO: "10:00", isSystem: false) }
        let many = try XCTUnwrap(ComChatExport.pdfFile(room: room, messages: long))
        XCTAssertGreaterThan(CGPDFDocument(many as CFURL)?.numberOfPages ?? 0, 3, "long chats continue on more pages")
    }
}
