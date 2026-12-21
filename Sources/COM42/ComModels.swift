import Foundation
import Shared
import SharedContacts

enum ComRoomKind: String, Codable {
    case channel, direct, meeting, saved
}

enum ComDeliveryStatus: String, Codable, Equatable {
    case pending    // ⏱ local / waiting for user to confirm relay
    case sent       // ✓ uploaded to temporary server relay
    case delivered  // ✓✓ grey — downloaded by recipient & purged from server
    case read       // ✓✓ blue — opened & read by recipient
}

struct ComChatMessage: Codable, Equatable, Identifiable {
    var id: String
    var roomId: String
    var sender: String
    var senderId: String? = nil
    var body: String
    var timestampISO: String
    var isSystem: Bool
    var replyToId: String? = nil
    var replyPreview: String? = nil
    var attachmentName: String? = nil
    var fileId: String? = nil
    var fileSize: Int? = nil
    var localFilePath: String? = nil
    var deliveryStatus: ComDeliveryStatus? = nil
    var reactions: [String: [String]]? = nil
}

struct ComIncomingCall: Equatable, Identifiable {
    var id: String
    var fromUserId: String
    var fromName: String
    var roomSlug: String
    var audioOnly: Bool
    var receivedAt: Date = Date()
}

struct ComRoom: Codable, Equatable, Identifiable {
    var id: String
    var slug: String
    var title: String
    var kind: ComRoomKind
    var participants: [String]
    var hostToken: String? = nil
    var invitationTitle: String? = nil
    var peerUserId: String? = nil
    var lastMessagePreview: String? = nil
    var lastMessageTime: String? = nil
}

struct ComServerConfig: Codable, Equatable {
    var publicBaseURL: String = "https://com.off42.cc"
    var sfuWSURL: String = "wss://com.off42.cc"
    var displayName: String = NSFullUserName().isEmpty ? "Sergey" : NSFullUserName()
    var myPhone: String = ""
    var myUsername: String = ""
    var myUserId: String = ""
    var myPhoneHash: String = ""
    var alwaysRelayWhenOffline: Bool = false

    var isRegistered: Bool { !myUserId.isEmpty && !myPhone.isEmpty }
}

final class ComStore {
    static let shared = ComStore()

    var config = ComServerConfig()
    var rooms: [ComRoom] = []
    var messages: [ComChatMessage] = []
    var onChange: (() -> Void)?

    /// `COM42_DATA_DIR` points the app at another data folder (screenshots and tests never touch the user's chats).
    static let dataRoot: URL = {
        if let custom = ProcessInfo.processInfo.environment["COM42_DATA_DIR"], !custom.isEmpty {
            return URL(fileURLWithPath: custom, isDirectory: true)
        }
        return FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("COM42", isDirectory: true)
    }()

    private let storeURL: URL = {
        let dir = ComStore.dataRoot
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir.appendingPathComponent("comstore.json")
    }()

    private struct DiskPayload: Codable {
        var config: ComServerConfig
        var rooms: [ComRoom]
        var messages: [ComChatMessage]
    }

    init() {
        load()
    }

    func load() {
        guard let data = try? Data(contentsOf: storeURL),
              let p = try? JSONDecoder().decode(DiskPayload.self, from: data) else { return }
        config = p.config
        rooms = p.rooms
        messages = p.messages
    }

    func save() {
        let p = DiskPayload(config: config, rooms: rooms, messages: messages)
        if let data = try? JSONEncoder().encode(p) {
            try? data.write(to: storeURL, options: .atomic)
        }
    }

    func ensureSavedMessagesRoom() -> ComRoom {
        let slug = config.myUserId.isEmpty ? "saved-local" : "saved-\(config.myUserId)"
        if let existing = rooms.first(where: { $0.kind == .saved }) { return existing }
        let room = ComRoom(
            id: "room-saved",
            slug: slug,
            title: L("Saved Messages"),
            kind: .saved,
            participants: [config.displayName]
        )
        rooms.insert(room, at: 0)
        save()
        DispatchQueue.main.async { self.onChange?() }
        return room
    }

    func openDirectChat(with contact: OFF42Contact) -> ComRoom {
        let slug: String
        if let peerUid = contact.registeredUserId, !peerUid.isEmpty, !config.myUserId.isEmpty {
            let pair = [config.myUserId, peerUid].sorted()
            slug = "dm-\(pair[0])-\(pair[1])"
        } else {
            slug = contact.directCallSlug
        }
        if let idx = rooms.firstIndex(where: { $0.slug == slug }) {
            rooms[idx].title = contact.name
            rooms[idx].peerUserId = contact.registeredUserId
            save()
            DispatchQueue.main.async { self.onChange?() }
            return rooms[idx]
        }
        let room = ComRoom(
            id: "room-\(slug)",
            slug: slug,
            title: contact.name,
            kind: .direct,
            participants: [config.displayName, contact.name],
            hostToken: nil,
            peerUserId: contact.registeredUserId
        )
        rooms.insert(room, at: 0)
        save()
        DispatchQueue.main.async { self.onChange?() }
        return room
    }

    func ensureRoom(slug rawSlug: String, title: String? = nil, kind: ComRoomKind = .meeting, asHost: Bool = true) -> ComRoom {
        let slug = sanitizeSlug(rawSlug)
        if let existing = rooms.first(where: { $0.slug == slug }) { return existing }
        let token = asHost ? UUID().uuidString.replacingOccurrences(of: "-", with: "").lowercased() : nil
        let room = ComRoom(
            id: "room-\(slug)",
            slug: slug,
            title: title ?? slug.replacingOccurrences(of: "-", with: " ").capitalized,
            kind: kind,
            participants: [config.displayName],
            hostToken: token,
            invitationTitle: asHost ? nil : title
        )
        rooms.insert(room, at: 0)
        save()
        if let token { registerRoomOnRelay(slug: slug, hostToken: token) }
        DispatchQueue.main.async { self.onChange?() }
        return room
    }

    /// Registers the room on the relay (POST /api/room/<slug>/create). The first caller becomes its organizer;
    /// `hostToken` is the room's host key (the relay keeps only its SHA-256), which gives the organizer's identity back
    /// to this Mac and to the call page.
    func registerRoomOnRelay(slug: String, hostToken: String, waitingRoom: Bool = true) {
        ComRelayClient.shared.createRoom(slug: slug, hostKey: hostToken, waitingRoom: waitingRoom)
    }

    let filesDirURL: URL = {
        let dir = ComStore.dataRoot.appendingPathComponent("Files", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    func saveLocalFileCopy(from sourceURL: URL, fileId: String) -> (localPath: String, size: Int)? {
        guard let data = try? Data(contentsOf: sourceURL) else { return nil }
        let safeName = sourceURL.lastPathComponent.replacingOccurrences(of: "/", with: "_")
        let dst = filesDirURL.appendingPathComponent("\(fileId)-\(safeName)")
        try? data.write(to: dst, options: .atomic)
        return (dst.path, data.count)
    }

    func saveDownloadedFile(data: Data, fileId: String, fileName: String) -> String? {
        let safeName = fileName.replacingOccurrences(of: "/", with: "_")
        let dst = filesDirURL.appendingPathComponent("\(fileId)-\(safeName)")
        try? data.write(to: dst, options: .atomic)
        return dst.path
    }

    @discardableResult
    func addMessage(roomSlug: String, sender: String, body: String, isSystem: Bool = false, replyToId: String? = nil, replyPreview: String? = nil, attachmentName: String? = nil, fileId: String? = nil, fileSize: Int? = nil, localFilePath: String? = nil, deliveryStatus: ComDeliveryStatus = .sent, customId: String? = nil) -> ComChatMessage {
        let room = ensureRoom(slug: roomSlug, asHost: false)
        let tf = DateFormatter()
        tf.dateFormat = "HH:mm"
        let ts = tf.string(from: Date())
        let msg = ComChatMessage(
            id: customId ?? UUID().uuidString,
            roomId: room.id,
            sender: sender,
            senderId: config.myUserId.isEmpty ? nil : config.myUserId,
            body: body,
            timestampISO: ts,
            isSystem: isSystem,
            replyToId: replyToId,
            replyPreview: replyPreview,
            attachmentName: attachmentName,
            fileId: fileId,
            fileSize: fileSize,
            localFilePath: localFilePath,
            deliveryStatus: isSystem ? nil : deliveryStatus,
            reactions: [:]
        )
        messages.append(msg)
        if let idx = rooms.firstIndex(where: { $0.id == room.id }) {
            rooms[idx].lastMessagePreview = body.isEmpty ? (attachmentName ?? "") : body
            rooms[idx].lastMessageTime = ts
        }
        save()
        DispatchQueue.main.async { self.onChange?() }
        return msg
    }

    /// Merges incoming server relay messages & delivery receipts WITHOUT deleting local device history!
    func mergeRemote(for roomId: String, incoming: [ComChatMessage], receipts: [String: String]) {
        var changed = false
        for msg in incoming {
            if let idx = messages.firstIndex(where: { $0.id == msg.id }) {
                if messages[idx].reactions != msg.reactions {
                    messages[idx].reactions = msg.reactions
                    changed = true
                }
            } else {
                messages.append(msg)
                changed = true
            }
        }
        for (mid, rawStatus) in receipts {
            guard let st = ComDeliveryStatus(rawValue: rawStatus),
                  let idx = messages.firstIndex(where: { $0.id == mid }) else { continue }
            if messages[idx].deliveryStatus != st {
                messages[idx].deliveryStatus = st
                changed = true
            }
        }
        if let last = messages.last(where: { $0.roomId == roomId && !isFromBlocked($0) }),
           let rIdx = rooms.firstIndex(where: { $0.id == roomId }) {
            let prev = last.body.isEmpty ? (last.attachmentName ?? "") : last.body
            if rooms[rIdx].lastMessagePreview != prev {
                rooms[rIdx].lastMessagePreview = prev
                rooms[rIdx].lastMessageTime = last.timestampISO
                changed = true
            }
        }
        if changed {
            save()
            DispatchQueue.main.async { self.onChange?() }
        }
    }

    /// A message from someone the user blocked (ComSafety.swift).
    func isFromBlocked(_ m: ComChatMessage) -> Bool {
        guard !ComBlockList.shared.people.isEmpty, let room = rooms.first(where: { $0.id == m.roomId }) else { return false }
        let known = Set(OFF42ContactStore.shared.contacts.compactMap(\.registeredUserId) + rooms.compactMap(\.peerUserId))
        return ComBlockList.shared.isBlocked(ComPeople.sender(of: m, in: room, myUserId: config.myUserId,
                                                               myName: config.displayName, knownAccounts: known))
    }

    /// Chat-list previews after blocking or unblocking: the last message not from a blocked person.
    func refreshPreviews() {
        for i in rooms.indices {
            let room = rooms[i]
            guard messages.contains(where: { $0.roomId == room.id }) else { continue }
            let last = ComPeople.previewMessage(messages, room: room, isBlocked: isFromBlocked)
            rooms[i].lastMessagePreview = last.map { $0.body.isEmpty ? ($0.attachmentName ?? "") : $0.body }
            rooms[i].lastMessageTime = last?.timestampISO
        }
        save()
        DispatchQueue.main.async { self.onChange?() }
    }

    func setLocalFilePath(_ path: String, for messageId: String) {
        if let idx = messages.firstIndex(where: { $0.id == messageId }) {
            messages[idx].localFilePath = path
            save()
            DispatchQueue.main.async { self.onChange?() }
        }
    }

    func setDeliveryStatus(_ status: ComDeliveryStatus, for messageId: String) {
        if let idx = messages.firstIndex(where: { $0.id == messageId }) {
            messages[idx].deliveryStatus = status
            save()
            DispatchQueue.main.async { self.onChange?() }
        }
    }

    func messages(for roomId: String) -> [ComChatMessage] {
        messages.filter { $0.roomId == roomId }
    }

    // The relay accepts only short ASCII identifiers. Keep the displayed title separate.
    static func meetingSlug(for title: String) -> String {
        let slug = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        guard !slug.isEmpty, slug.utf8.count <= 80, slug.allSatisfy(\.isASCII),
              !slug.hasPrefix("dm-"), !slug.hasPrefix("saved-") else {
            return "meet-" + UUID().uuidString.lowercased()
        }
        return slug
    }

    func inviteLink(for room: ComRoom) -> String {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        let link = "\(base)/join/\(room.slug)"
        guard room.kind == .meeting,
              let label = room.hostToken != nil ? room.title : room.invitationTitle,
              label != room.slug, let title = label.addingPercentEncoding(withAllowedCharacters: .alphanumerics) else { return link }
        return link + "#title=" + title
    }

    /// The call page, joined at once. The organizer's host key and a room token, when there are any, go in the
    /// fragment (`#hk=…&rt=…`), which the browser never sends to a server; the page keeps them in its tab.
    func embedCallURL(for room: ComRoom, audioOnly: Bool = false, callingName: String? = nil) -> URL? {
        let base = inviteLink(for: room)
        var comps = URLComponents(string: base)
        var items = [
            URLQueryItem(name: "autojoin", value: "1"),
            URLQueryItem(name: "name", value: config.displayName)
        ]
        if audioOnly {
            items.append(URLQueryItem(name: "audioOnly", value: "1"))
        }
        if let cn = callingName, !cn.isEmpty {
            items.append(URLQueryItem(name: "callingName", value: cn))
        }
        comps?.queryItems = items
        var fragment = comps?.percentEncodedFragment.map { [$0] } ?? []
        if let key = room.hostToken, !key.isEmpty { fragment.append("hk=\(key)") }
        if let rt = ComRelayClient.shared.cachedRoomToken(for: room.slug) { fragment.append("rt=\(rt)") }
        if !fragment.isEmpty { comps?.percentEncodedFragment = fragment.joined(separator: "&") }
        return comps?.url
    }

    func createQuickMeeting() -> ComRoom {
        let chars = Array("abcdefghjkmnpqrstuvwxyz23456789")
        let code = String((0..<6).map { _ in chars.randomElement()! })
        let tf = DateFormatter()
        tf.dateFormat = "HH:mm"
        return ensureRoom(slug: "call-\(code)", title: L("Call %@", tf.string(from: Date())), kind: .meeting, asHost: true)
    }

    func deepLink(for room: ComRoom) -> String {
        "com42://join/\(room.slug)"
    }

    func sanitizeSlug(_ raw: String) -> String {
        let clean = raw.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return clean.isEmpty ? "room-\(Int.random(in: 1000...9999))" : clean
    }

    static func parseInviteTitle(_ input: String) -> String? {
        guard let hash = input.firstIndex(of: "#") else { return nil }
        for item in input[input.index(after: hash)...].split(separator: "&") {
            let pair = item.split(separator: "=", maxSplits: 1, omittingEmptySubsequences: false)
            guard pair.count == 2, pair[0] == "title" else { continue }
            let title = String(pair[1]).removingPercentEncoding?.trimmingCharacters(in: .whitespacesAndNewlines)
            if let title, !title.isEmpty { return title }
        }
        return nil
    }

    static func parseInviteSlug(_ input: String) -> String? {
        let t = input.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !t.isEmpty else { return nil }
        let candidate: String
        if let r = t.range(of: "/join/", options: .backwards) { candidate = String(t[r.upperBound...]) }
        else if t.hasPrefix("com42://") { candidate = String(t.dropFirst("com42://".count)).replacingOccurrences(of: "join/", with: "") }
        else { candidate = t }
        let noQuery = candidate.split(whereSeparator: { $0 == "?" || $0 == "#" }).first.map(String.init) ?? candidate
        let slug = noQuery.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return slug.isEmpty ? nil : slug
    }
}

// MARK: - Live Relay Client (User Directory by Dannie ID, Synced Chat, Calls)

/// The relay client for com.off42.cc (server/com42-relay, API.md). Who is calling is proved on every request: signed in,
/// by the login.dannie.cc access token (refreshed a minute before it expires); not signed in, by a room token the
/// relay issues for one room (a guest, or the room's organizer when the room's host key is presented). Directory,
/// presence and call endpoints need the account. No address book, email or phone number is ever sent.
final class ComRelayClient {
    static let shared = ComRelayClient()

    private var baseURL: String {
        ComStore.shared.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    /// Room tokens of this run, per room slug (memory only).
    private var roomTokens: [String: (token: String, expiresAt: Date)] = [:]

    private static func request(_ url: URL, method: String, body: [String: Any]?, bearer: String?) -> URLRequest {
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.timeoutInterval = 20
        req.setValue("COM42/1.0", forHTTPHeaderField: "User-Agent")
        if let bearer, !bearer.isEmpty { req.setValue("Bearer \(bearer)", forHTTPHeaderField: "Authorization") }
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        return req
    }

    private static func json(_ data: Data?) -> [String: Any]? {
        data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }

    typealias Reply = (Data?, HTTPURLResponse?, Error?) -> Void

    /// A directory/presence/call request: only with the account; without it nothing is sent (`nil` reply).
    private func userCall(_ path: String, method: String = "POST", body: [String: Any]? = nil, completion: Reply? = nil) {
        guard let url = URL(string: "\(baseURL)\(path)") else { completion?(nil, nil, nil); return }
        OFF42AccountStore.shared.withFreshToken { token in
            guard let token else { completion?(nil, nil, nil); return }
            URLSession.shared.dataTask(with: Self.request(url, method: method, body: method == "GET" ? nil : (body ?? [:]),
                                                          bearer: token)) { d, r, e in
                completion?(d, r as? HTTPURLResponse, e)
            }.resume()
        }
    }

    /// A request inside one room, with the account token or this room's token; retried once with a new room token.
    private func roomCall(_ room: ComRoom, _ action: String, method: String = "POST", body: [String: Any]? = nil,
                          completion: Reply? = nil) {
        guard let url = URL(string: "\(baseURL)/api/room/\(room.slug)/\(action)") else { completion?(nil, nil, nil); return }
        authorize(room) { bearer in
            guard let bearer else { completion?(nil, nil, nil); return }
            URLSession.shared.dataTask(with: Self.request(url, method: method, body: body, bearer: bearer)) { d, r, e in
                let http = r as? HTTPURLResponse
                guard http?.statusCode == 401, bearer.hasPrefix("rt1.") else { completion?(d, http, e); return }
                DispatchQueue.main.async {
                    self.roomTokens[room.slug] = nil
                    self.authorize(room) { again in
                        guard let again else { completion?(d, http, e); return }
                        URLSession.shared.dataTask(with: Self.request(url, method: method, body: body, bearer: again)) { d2, r2, e2 in
                            completion?(d2, r2 as? HTTPURLResponse, e2)
                        }.resume()
                    }
                }
            }.resume()
        }
    }

    /// The credential for a room: the fresh account token when signed in, else a room token (renewed an hour early).
    func authorize(_ room: ComRoom, completion: @escaping (String?) -> Void) {
        OFF42AccountStore.shared.withFreshToken { token in
            if let token { completion(token); return }
            if let cached = self.roomTokens[room.slug], cached.expiresAt.timeIntervalSinceNow > 3600 {
                completion(cached.token)
                return
            }
            self.fetchRoomToken(room, completion: completion)
        }
    }

    private func fetchRoomToken(_ room: ComRoom, completion: @escaping (String?) -> Void) {
        guard let url = URL(string: "\(baseURL)/api/room/\(room.slug)/token") else { completion(nil); return }
        var body: [String: Any] = ["name": ComStore.shared.config.displayName]
        if let key = room.hostToken, !key.isEmpty { body["hostKey"] = key }
        if let old = roomTokens[room.slug]?.token { body["roomToken"] = old }
        URLSession.shared.dataTask(with: Self.request(url, method: "POST", body: body, bearer: nil)) { data, _, _ in
            let obj = Self.json(data)
            DispatchQueue.main.async {
                guard let token = obj?["token"] as? String else { completion(nil); return }
                self.remember(room.slug, token: token, expiresAt: obj?["expiresAt"] as? Double)
                completion(token)
            }
        }.resume()
    }

    private func remember(_ slug: String, token: String, expiresAt: Double?) {
        let exp = expiresAt.map { Date(timeIntervalSince1970: $0 / 1000) } ?? Date().addingTimeInterval(3600)
        roomTokens[slug] = (token, exp)
    }

    /// The room token to hand to the call page (fragment `rt=`), if one is cached for this room.
    func cachedRoomToken(for slug: String) -> String? {
        guard let t = roomTokens[slug], t.expiresAt.timeIntervalSinceNow > 600 else { return nil }
        return t.token
    }

    /// Registers the room on the relay; the first caller becomes its organizer, identified later by the host key.
    func createRoom(slug: String, hostKey: String?, waitingRoom: Bool) {
        guard let url = URL(string: "\(baseURL)/api/room/\(slug)/create") else { return }
        var body: [String: Any] = ["hostName": ComStore.shared.config.displayName, "waitingRoom": waitingRoom]
        if let hostKey, !hostKey.isEmpty { body["hostKey"] = hostKey }
        OFF42AccountStore.shared.withFreshToken { token in
            URLSession.shared.dataTask(with: Self.request(url, method: "POST", body: body, bearer: token)) { data, _, _ in
                guard let obj = Self.json(data), let rt = obj["roomToken"] as? String else { return }
                DispatchQueue.main.async { self.remember(slug, token: rt, expiresAt: obj["expiresAt"] as? Double) }
            }.resume()
        }
    }

    /// The only lookup the relay answers: an exact Dannie ID (`DN-` and ten digits). Anything else — a phone
    /// number, an email, a name — gives `nil` and is never sent.
    static func lookupQuery(_ raw: String) -> String? {
        let compact = raw.uppercased().filter { !$0.isWhitespace }
        guard compact.hasPrefix("DN") else { return nil }
        let digits = compact.hasPrefix("DN-") ? String(compact.dropFirst(3)) : String(compact.dropFirst(2))
        guard digits.count == 10, digits.allSatisfy({ $0.isASCII && $0.isNumber }) else { return nil }
        return "DN-\(digits)"
    }

    /// Finds a COM42 user by Dannie ID. Answers `userId` (the account's `sub`), `dnccId`, `displayName`, `online`.
    func lookupUser(_ query: String, completion: @escaping ([[String: Any]]) -> Void) {
        guard let dn = Self.lookupQuery(query) else { DispatchQueue.main.async { completion([]) }; return }
        userCall("/api/users/lookup?q=\(dn)", method: "GET") { data, _, _ in
            let matches = (Self.json(data)?["matches"] as? [[String: Any]]) ?? []
            DispatchQueue.main.async { completion(matches) }
        }
    }

    func sendHeartbeat() {
        guard !ComStore.shared.config.myUserId.isEmpty else { return }
        userCall("/api/users/heartbeat")
    }

    func syncChat(room: ComRoom, completion: @escaping (Int) -> Void) {
        roomCall(room, "poll?chatOnly=1", method: "GET") { data, _, _ in
            guard let obj = Self.json(data), obj["ok"] as? Bool != false else { return }
            let activePeers = (obj["activeCallPeers"] as? Int) ?? 0
            let receipts = (obj["receipts"] as? [String: String]) ?? [:]
            let myUid = ComStore.shared.config.myUserId
            let myName = ComStore.shared.config.displayName

            var parsed: [ComChatMessage] = []
            if let rawMsgs = obj["messages"] as? [[String: Any]] {
                parsed = rawMsgs.compactMap { m in
                    guard let id = m["id"] as? String, let sender = m["sender"] as? String else { return nil }
                    let rawStatus = (m["deliveryStatus"] as? String) ?? "sent"
                    return ComChatMessage(
                        id: id,
                        roomId: room.id,
                        sender: sender,
                        senderId: m["senderId"] as? String,
                        body: (m["body"] as? String) ?? "",
                        timestampISO: (m["timestampISO"] as? String) ?? "",
                        isSystem: (m["isSystem"] as? Bool) ?? false,
                        replyToId: m["replyToId"] as? String,
                        replyPreview: m["replyPreview"] as? String,
                        attachmentName: m["attachmentName"] as? String,
                        fileId: m["fileId"] as? String,
                        fileSize: m["fileSize"] as? Int,
                        deliveryStatus: ComDeliveryStatus(rawValue: rawStatus) ?? .sent,
                        reactions: m["reactions"] as? [String: [String]]
                    )
                }
            }

            DispatchQueue.main.async {
                ComStore.shared.mergeRemote(for: room.id, incoming: parsed, receipts: receipts)
                // Auto-download incoming files from peers, then ack them: the relay deletes each message once every
                // intended recipient has acknowledged it.
                let incomingFromPeer = parsed.filter { m in
                    !m.isSystem && m.sender != myName && (myUid.isEmpty || m.senderId != myUid)
                }
                let textOnly = incomingFromPeer.filter { ($0.fileId ?? "").isEmpty }
                let textOnlyIds = textOnly.filter { !ComStore.shared.isFromBlocked($0) }.map(\.id)
                if !textOnlyIds.isEmpty {
                    self.ackMessages(room: room, messageIds: textOnlyIds, status: "read")
                }
                // No read receipts for blocked people: their messages are only marked delivered.
                let blockedIds = textOnly.filter { ComStore.shared.isFromBlocked($0) }.map(\.id)
                if !blockedIds.isEmpty { self.ackMessages(room: room, messageIds: blockedIds, status: "delivered") }
                for fm in incomingFromPeer where !(fm.fileId ?? "").isEmpty {
                    guard let fid = fm.fileId else { continue }
                    // Files from blocked people are not downloaded; the relay is told they arrived so it deletes them.
                    if ComStore.shared.isFromBlocked(fm) {
                        self.ackMessages(room: room, messageIds: [fm.id], status: "delivered")
                        continue
                    }
                    let alreadyLocal = ComStore.shared.messages.first(where: { $0.id == fm.id })?.localFilePath != nil
                    if !alreadyLocal {
                        self.downloadFile(room: room, fileId: fid, fileName: fm.attachmentName ?? "file") { localPath in
                            if let localPath {
                                ComStore.shared.setLocalFilePath(localPath, for: fm.id)
                                self.ackMessages(room: room, messageIds: [fm.id], status: "read")
                            }
                        }
                    } else {
                        self.ackMessages(room: room, messageIds: [fm.id], status: "read")
                    }
                }
                completion(activePeers)
            }
        }
    }

    func sendMessage(room: ComRoom, messageId: String, body: String, replyTo: ComChatMessage? = nil, attachmentName: String? = nil, fileId: String? = nil, fileSize: Int? = nil, completion: ((Bool) -> Void)? = nil) {
        // The relay takes the sender from the token; the name is only used when the account token carries none.
        var payload: [String: Any] = [
            "id": messageId,
            "sender": ComStore.shared.config.displayName,
            "body": body,
        ]
        if let r = replyTo {
            payload["replyToId"] = r.id
            payload["replyPreview"] = "\(r.sender): \(r.body.prefix(80))"
        }
        if let att = attachmentName { payload["attachmentName"] = att }
        if let fid = fileId { payload["fileId"] = fid }
        if let fsz = fileSize { payload["fileSize"] = fsz }
        roomCall(room, "send", body: payload) { _, resp, err in
            let ok = err == nil && (resp?.statusCode ?? 500) < 300
            DispatchQueue.main.async {
                if ok { ComStore.shared.setDeliveryStatus(.sent, for: messageId) }
                completion?(ok)
            }
        }
    }

    func uploadFile(room: ComRoom, fileId: String, localURL: URL, completion: @escaping (Result<Int, Error>) -> Void) {
        guard let data = try? Data(contentsOf: localURL) else {
            completion(.failure(NSError(domain: "COM42", code: 2, userInfo: [NSLocalizedDescriptionKey: L("The file could not be read")])))
            return
        }
        if data.count > 8 * 1024 * 1024 {
            completion(.failure(NSError(domain: "COM42", code: 413, userInfo: [NSLocalizedDescriptionKey: L("The file is larger than 8 MB, the limit for relayed files")])))
            return
        }
        roomCall(room, "file", body: [
            "fileId": fileId,
            "fileName": localURL.lastPathComponent,
            "mimeType": "application/octet-stream",
            "dataBase64": data.base64EncodedString(),
        ]) { _, resp, err in
            if let err { DispatchQueue.main.async { completion(.failure(err)) }; return }
            let code = resp?.statusCode ?? 500
            if code >= 300 {
                let msg = code == 413 ? L("The file is larger than 8 MB, the limit for relayed files") : L("Upload failed (%d)", code)
                DispatchQueue.main.async { completion(.failure(NSError(domain: "COM42", code: code, userInfo: [NSLocalizedDescriptionKey: msg]))) }
                return
            }
            DispatchQueue.main.async { completion(.success(data.count)) }
        }
    }

    func downloadFile(room: ComRoom, fileId: String, fileName: String, completion: @escaping (String?) -> Void) {
        roomCall(room, "file/\(fileId)", method: "GET") { data, _, _ in
            guard let obj = Self.json(data),
                  (obj["ok"] as? Bool) == true,
                  let b64 = obj["dataBase64"] as? String,
                  let bytes = Data(base64Encoded: b64),
                  let path = ComStore.shared.saveDownloadedFile(data: bytes, fileId: fileId, fileName: fileName) else {
                DispatchQueue.main.async { completion(nil) }
                return
            }
            DispatchQueue.main.async { completion(path) }
        }
    }

    func ackMessages(room: ComRoom, messageIds: [String], status: String) {
        guard !messageIds.isEmpty else { return }
        roomCall(room, "ack", body: ["messageIds": messageIds, "status": status])
    }

    func react(room: ComRoom, messageId: String, emoji: String) {
        roomCall(room, "react", body: ["messageId": messageId, "emoji": emoji, "actor": ComStore.shared.config.displayName])
    }

    /// Deletes the user's own message on the relay (the room's organizer may delete anyone's).
    func deleteMessage(room: ComRoom, messageId: String) {
        roomCall(room, "delete-msg", body: ["messageId": messageId])
    }

    // MARK: - Live Presence & Direct Call Signaling (needs the Dannie ID account)

    func fetchPresence(userIds: [String], completion: @escaping ([String: Bool]) -> Void) {
        let clean = Array(Set(userIds.filter { !$0.isEmpty }))
        guard !clean.isEmpty else { DispatchQueue.main.async { completion([:]) }; return }
        userCall("/api/users/presence", body: ["userIds": clean]) { data, _, _ in
            var map: [String: Bool] = [:]
            if let pres = Self.json(data)?["presence"] as? [String: [String: Any]] {
                for (uid, info) in pres { map[uid] = (info["online"] as? Bool) == true }
            }
            DispatchQueue.main.async { completion(map) }
        }
    }

    func setInCall(roomSlug: String?) {
        guard !ComStore.shared.config.myUserId.isEmpty else { return }
        userCall("/api/users/in-call", body: ["roomSlug": roomSlug ?? ""])
    }

    func sendCallInvite(toUserId: String, roomSlug: String, audioOnly: Bool, completion: @escaping (String?, Bool, Bool) -> Void) {
        guard !ComStore.shared.config.myUserId.isEmpty, !toUserId.isEmpty else {
            DispatchQueue.main.async { completion(nil, false, false) }
            return
        }
        userCall("/api/users/call-invite", body: [
            "fromName": ComStore.shared.config.displayName,
            "toUserId": toUserId,
            "roomSlug": roomSlug,
            "audioOnly": audioOnly,
        ]) { data, _, _ in
            guard let obj = Self.json(data), (obj["ok"] as? Bool) == true else {
                DispatchQueue.main.async { completion(nil, false, false) }
                return
            }
            let cid = obj["callId"] as? String
            let online = (obj["targetOnline"] as? Bool) == true
            let busy = (obj["targetBusy"] as? Bool) == true
            DispatchQueue.main.async { completion(cid, online, busy) }
        }
    }

    /// accept / decline / busy (the callee) or cancel (the caller); the relay sends the answer to the other person.
    func respondToCall(callId: String, toUserId: String, roomSlug: String, action: String, quickText: String? = nil) {
        guard !ComStore.shared.config.myUserId.isEmpty, !callId.isEmpty else { return }
        var body: [String: Any] = ["callId": callId, "action": action]
        if let q = quickText, !q.isEmpty { body["quickText"] = q }
        userCall("/api/users/call-respond", body: body)
    }

    func pollCallEvents(inCallRoom: String?, completion: @escaping ([[String: Any]]) -> Void) {
        guard !ComStore.shared.config.myUserId.isEmpty else { return }
        let encRoom = (inCallRoom ?? "").addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ""
        userCall("/api/users/events?inCall=\(encRoom)", method: "GET") { data, _, _ in
            guard let evs = Self.json(data)?["events"] as? [[String: Any]] else { return }
            DispatchQueue.main.async { completion(evs) }
        }
    }
}
