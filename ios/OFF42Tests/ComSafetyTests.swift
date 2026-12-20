import XCTest
@testable import OFF42

/// COM42 blocking and reporting (ComSafety.swift, the Mac's ComSafetySelfTest): who a message is from, hidden messages,
/// declined call invites, presence, the per-account blocked list on disk and the report email.
final class ComSafetyTests: XCTestCase {
    private var folder: URL!
    // Fixture people and rooms.
    private let me = "u-me", myName = "Sergey"
    private let team = ComRoom(id: "room-team", slug: "team", title: "Team", kind: .meeting, participants: [])
    private let dm = ComRoom(id: "room-dm", slug: "dm-x", title: "Irina", kind: .direct, participants: [], peerUserId: "u-irina")
    private let known: Set<String> = ["u-irina"]

    override func setUpWithError() throws {
        folder = FileManager.default.temporaryDirectory.appendingPathComponent("com-safety-\(UUID().uuidString)", isDirectory: true)
    }

    override func tearDownWithError() throws { try? FileManager.default.removeItem(at: folder) }

    private func msg(_ id: String, _ room: ComRoom, _ sender: String, _ senderId: String?, _ body: String) -> ComChatMessage {
        ComChatMessage(id: id, roomId: room.id, sender: sender, senderId: senderId, body: body, timestampISO: "10:15", isSystem: false)
    }

    private func ref(_ m: ComChatMessage, _ room: ComRoom) -> ComPersonRef? {
        ComPeople.sender(of: m, in: room, myUserId: me, myName: myName, knownAccounts: known)
    }

    func testBlockedPeoplesMessagesAreHidden() throws {
        let list = ComBlockList(root: folder, account: me)
        let guest = try XCTUnwrap(ref(msg("m1", team, "Spammer", "peer-77", "Buy now"), team))
        XCTAssertEqual(guest.id, "peer-77")
        XCTAssertFalse(guest.isAccount)
        XCTAssertEqual(guest.roomSlug, "team")
        list.block(guest)
        XCTAssertTrue(list.isBlocked(ref(msg("m2", team, "Spammer", "peer-77", "again"), team)))
        XCTAssertFalse(list.isBlocked(ref(msg("m3", team, "Marta", "peer-12", "hi"), team)))
        XCTAssertNil(ref(msg("m4", team, myName, me, "mine"), team), "the user's own messages are never hidden")
        XCTAssertNil(ref(ComChatMessage(id: "s", roomId: team.id, sender: "COM42", body: "x", timestampISO: "", isSystem: true), team))

        // A direct chat's peer is an account: hidden in every room.
        let irina = try XCTUnwrap(ref(msg("m5", dm, "Irina", nil, "hey"), dm))
        XCTAssertTrue(irina.isAccount)
        XCTAssertEqual(irina.id, "u-irina")
        list.block(irina)
        XCTAssertTrue(list.isBlocked(ref(msg("m6", team, "Irina", "u-irina", "elsewhere"), team)))

        // Sent while signed out ("local"): by name, only in that room.
        list.block(try XCTUnwrap(ref(msg("m7", team, "Anon", "local", "x"), team)))
        let other = ComRoom(id: "room-other", slug: "other", title: "Other", kind: .meeting, participants: [])
        XCTAssertTrue(list.isBlocked(ref(msg("m8", team, "Anon", nil, "y"), team)))
        XCTAssertFalse(list.isBlocked(ref(msg("m9", other, "Anon", nil, "y"), other)))

        let rows = [msg("a", team, "Marta", "peer-12", "hello"), msg("b", team, "Spammer", "peer-77", "Buy now")]
        XCTAssertEqual(ComPeople.previewMessage(rows, room: team, isBlocked: { list.isBlocked(self.ref($0, self.team)) })?.id, "a")
    }

    func testStoreHidesBlockedPeopleInChatPreviews() {
        let store = ComStore(dataRoot: folder)
        store.rooms = [team]
        store.addMessage(roomSlug: "team", sender: "Marta", body: "Stand approved", time: "11:00")
        let spam = ComChatMessage(id: "x", roomId: team.id, sender: "Spammer", senderId: "peer-77", body: "Buy now",
                                  timestampISO: "11:05", isSystem: false)
        let list = ComBlockList(root: folder, account: "")
        list.block(ComPersonRef(id: "peer-77", name: "Spammer", roomSlug: "team", isAccount: false))
        store.messages.append(spam)
        XCTAssertTrue(store.isFromBlocked(spam, blocked: list))
        store.refreshPreviews(blocked: list)
        XCTAssertEqual(store.rooms.first?.lastMessagePreview, "Stand approved")
        XCTAssertEqual(store.rooms.first?.lastMessageTime, "11:00")
    }

    func testBlockedCallInvitesAreDeclinedAndPresenceHidden() {
        let list = ComBlockList(root: folder, account: me)
        list.block(ComPersonRef(id: "u-irina", name: "Irina", roomSlug: nil, isAccount: true))
        let events: [[String: Any]] = [
            ["type": "call_ring", "id": "c1", "fromUserId": "u-irina", "roomSlug": "dm-x"],
            ["type": "call_ring", "id": "c2", "fromUserId": "u-ok", "roomSlug": "dm-y"],
            ["type": "call_cancel", "id": "c3", "fromUserId": "u-irina"],
        ]
        let screened = ComCallScreening.split(events, blocked: list)
        XCTAssertEqual(screened.decline, [ComCallScreening.Declined(callId: "c1", fromUserId: "u-irina", roomSlug: "dm-x")])
        XCTAssertEqual(screened.keep.compactMap { $0["id"] as? String }, ["c2", "c3"])
        XCTAssertEqual(ComPeople.visiblePresence(["u-irina": true, "u-ok": true, "u-off": false], blocked: list), ["u-ok"])
        XCTAssertTrue(ComCallScreening.pageScript(blockedIds: ["p'2"]).hasSuffix(#"(["p'2"])"#))
    }

    func testBlockedListIsSavedPerAccount() throws {
        let list = ComBlockList(root: folder, account: me)
        list.block(ComPersonRef(id: "u-irina", name: "Irina", roomSlug: nil, isAccount: true))
        list.block(ComPersonRef(id: "peer-77", name: "Guest", roomSlug: "team", isAccount: false))
        let reopened = ComBlockList(root: folder, account: me)
        XCTAssertEqual(reopened.people.map(\.id), ["u-irina", "peer-77"])
        XCTAssertTrue(ComBlockList(root: folder, account: "u-other").people.isEmpty)
        XCTAssertEqual(ComBlockList.fileName(for: ""), "blocked-local.json")
        reopened.unblock(try XCTUnwrap(reopened.people.first))
        XCTAssertFalse(ComBlockList(root: folder, account: me).isBlocked(id: "u-irina"))
        // Switching accounts reads that account's list.
        reopened.use(account: "u-other")
        XCTAssertTrue(reopened.people.isEmpty)
        reopened.use(account: me)
        XCTAssertEqual(reopened.people.map(\.id), ["peer-77"])
    }

    /// Deleting the account removes the relay directory entry, as on the Mac (POST /api/users/unlink-dnn). The relay
    /// takes the account from the access token, so the request carries no id.
    func testAccountDeletionUnlinksTheRelayEntry() throws {
        let req = try XCTUnwrap(ComAccount.unlinkRequest(base: "https://com.off42.cc/", token: "tok"))
        XCTAssertEqual(req.url?.absoluteString, "https://com.off42.cc/api/users/unlink-dnn")
        XCTAssertEqual(req.httpMethod, "POST")
        XCTAssertEqual(req.value(forHTTPHeaderField: "Authorization"), "Bearer tok")
        let body = try XCTUnwrap(JSONSerialization.jsonObject(with: XCTUnwrap(req.httpBody)) as? [String: String])
        XCTAssertEqual(body, [:])
        XCTAssertNil(ComAccount.unlinkRequest(base: "https://com.off42.cc", token: ""))
    }

    func testReportEmailCarriesEverythingAndNothingIsSent() throws {
        var m = msg("m1", team, "Spammer", "peer-77", "Buy now: 50% off & free + more")
        m.attachmentName = "offer.pdf"
        let person = try XCTUnwrap(ref(m, team))
        let report = ComReport(reason: .violence, details: "Threats", reporterDnccId: "DN-1234567890", reporterUserId: me,
                               person: person, roomSlug: "team", message: m, platform: "COM42 test",
                               date: Date(timeIntervalSince1970: 1_800_000_000))
        let body = report.body
        for part in ["Reason: violence", "Details: Threats", "Reporter Dannie ID: DN-1234567890", "Reporter account: u-me",
                     "Reported person: Spammer", "Reported person ID: peer-77 (guest participant)", "Room: team",
                     "Message ID: m1", "Message time: 10:15", "Attachment: offer.pdf", "Buy now: 50% off & free + more",
                     "Reported at: 2027-01-15T08:00:00Z"] {
            XCTAssertTrue(body.contains(part), part)
        }
        let url = try XCTUnwrap(report.mailtoURL)
        let comps = try XCTUnwrap(URLComponents(url: url, resolvingAgainstBaseURL: false))
        XCTAssertEqual(url.scheme, "mailto")
        XCTAssertEqual(comps.path, "info@dnn.cc")
        XCTAssertEqual(comps.queryItems?.first { $0.name == "subject" }?.value, "COM42 report")
        XCTAssertEqual(comps.queryItems?.first { $0.name == "body" }?.value, body)
        XCTAssertFalse(url.absoluteString.contains("+"))
        let anon = ComReport(reason: .spam, reporterDnccId: "", reporterUserId: "", person: person, roomSlug: nil, message: nil, platform: "t")
        XCTAssertTrue(anon.body.contains("Reporter: not signed in"))
        XCTAssertFalse(anon.body.contains("Message ID"))
        XCTAssertEqual(ComReportReason.allCases.count, 6)
        XCTAssertTrue(ComReportReason.allCases.allSatisfy { !$0.title.isEmpty && !$0.title.hasPrefix("com_report_") })
    }
}
