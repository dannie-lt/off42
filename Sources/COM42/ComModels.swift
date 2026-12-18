import Foundation

enum ComRoomKind: String, Codable {
    case channel, direct, meeting, saved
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
    var reactions: [String: [String]]? = nil
}

struct ComRoom: Codable, Equatable, Identifiable {
    var id: String
    var slug: String
    var title: String
    var kind: ComRoomKind
    var participants: [String]
    var hostToken: String? = nil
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

    var isRegistered: Bool { !myUserId.isEmpty && !myPhone.isEmpty }
}

final class ComStore {
    static let shared = ComStore()

    var config = ComServerConfig()
    var rooms: [ComRoom] = []
    var messages: [ComChatMessage] = []
    var onChange: (() -> Void)?

    private let storeURL: URL = {
        let appSup = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
        let dir = appSup.appendingPathComponent("COM42", isDirectory: true)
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
            title: "Избранное",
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
            hostToken: token
        )
        rooms.insert(room, at: 0)
        save()
        if let token { registerRoomOnRelay(slug: slug, hostToken: token) }
        DispatchQueue.main.async { self.onChange?() }
        return room
    }

    func registerRoomOnRelay(slug: String, hostToken: String) {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)/api/room/\(slug)/create") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("COM42/1.0", forHTTPHeaderField: "User-Agent")
        let payload: [String: Any] = [
            "hostToken": hostToken,
            "hostName": config.displayName,
            "waitingRoom": true
        ]
        req.httpBody = try? JSONSerialization.data(withJSONObject: payload)
        URLSession.shared.dataTask(with: req).resume()
    }

    func addMessage(roomSlug: String, sender: String, body: String, isSystem: Bool = false, replyToId: String? = nil, replyPreview: String? = nil, attachmentName: String? = nil) {
        let room = ensureRoom(slug: roomSlug, asHost: false)
        let tf = DateFormatter()
        tf.dateFormat = "HH:mm"
        let ts = tf.string(from: Date())
        let msg = ComChatMessage(
            id: UUID().uuidString,
            roomId: room.id,
            sender: sender,
            senderId: config.myUserId.isEmpty ? nil : config.myUserId,
            body: body,
            timestampISO: ts,
            isSystem: isSystem,
            replyToId: replyToId,
            replyPreview: replyPreview,
            attachmentName: attachmentName,
            reactions: [:]
        )
        messages.append(msg)
        if let idx = rooms.firstIndex(where: { $0.id == room.id }) {
            rooms[idx].lastMessagePreview = body.isEmpty ? (attachmentName ?? "") : body
            rooms[idx].lastMessageTime = ts
        }
        save()
        DispatchQueue.main.async { self.onChange?() }
    }

    func replaceMessages(for roomId: String, with remote: [ComChatMessage]) {
        let existing = messages.filter { $0.roomId == roomId }
        if existing == remote { return }
        messages.removeAll { $0.roomId == roomId }
        messages.append(contentsOf: remote)
        if let last = remote.last, let idx = rooms.firstIndex(where: { $0.id == roomId }) {
            rooms[idx].lastMessagePreview = last.body.isEmpty ? (last.attachmentName ?? "") : last.body
            rooms[idx].lastMessageTime = last.timestampISO
        }
        save()
        DispatchQueue.main.async { self.onChange?() }
    }

    func messages(for roomId: String) -> [ComChatMessage] {
        messages.filter { $0.roomId == roomId }
    }

    func inviteLink(for room: ComRoom) -> String {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return "\(base)/join/\(room.slug)"
    }

    func embedCallURL(for room: ComRoom) -> URL? {
        let base = inviteLink(for: room)
        var comps = URLComponents(string: base)
        var items = [
            URLQueryItem(name: "autojoin", value: "1"),
            URLQueryItem(name: "name", value: config.displayName)
        ]
        if let token = room.hostToken, !token.isEmpty {
            items.append(URLQueryItem(name: "hostToken", value: token))
        }
        comps?.queryItems = items
        return comps?.url
    }

    func createQuickMeeting() -> ComRoom {
        let chars = Array("abcdefghjkmnpqrstuvwxyz23456789")
        let code = String((0..<6).map { _ in chars.randomElement()! })
        let tf = DateFormatter()
        tf.dateFormat = "HH:mm"
        return ensureRoom(slug: "call-\(code)", title: "Звонок \(tf.string(from: Date()))", kind: .meeting, asHost: true)
    }

    func deepLink(for room: ComRoom) -> String {
        "com42://join/\(room.slug)"
    }

    func sanitizeSlug(_ raw: String) -> String {
        let clean = raw.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == "_" }
        return clean.isEmpty ? "room-\(Int.random(in: 1000...9999))" : clean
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

// MARK: - Live Relay Client (User Directory, Contact Book SHA-256 Matching, Synced Chat)

final class ComRelayClient {
    static let shared = ComRelayClient()

    private var baseURL: String {
        ComStore.shared.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
    }

    private func makeRequest(_ path: String, method: String = "GET", body: [String: Any]? = nil) -> URLRequest? {
        guard let url = URL(string: "\(baseURL)\(path)") else { return nil }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.setValue("COM42/1.0", forHTTPHeaderField: "User-Agent")
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        return req
    }

    func register(phone: String, displayName: String, username: String, completion: @escaping (Result<String, Error>) -> Void) {
        guard let req = makeRequest("/api/users/register", method: "POST", body: [
            "phone": phone,
            "displayName": displayName,
            "username": username,
        ]) else { return }
        URLSession.shared.dataTask(with: req) { data, _, err in
            if let err { DispatchQueue.main.async { completion(.failure(err)) }; return }
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  (obj["ok"] as? Bool) == true,
                  let user = obj["user"] as? [String: Any],
                  let uid = user["userId"] as? String else {
                let msg = (data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["error"] as? String) ?? "Ошибка регистрации"
                DispatchQueue.main.async { completion(.failure(NSError(domain: "COM42", code: 1, userInfo: [NSLocalizedDescriptionKey: msg]))) }
                return
            }
            DispatchQueue.main.async {
                ComStore.shared.config.myPhone = OFF42Contact.normalizePhone(phone)
                ComStore.shared.config.displayName = displayName
                ComStore.shared.config.myUsername = (user["username"] as? String) ?? username
                ComStore.shared.config.myUserId = uid
                ComStore.shared.config.myPhoneHash = (user["phoneHash"] as? String) ?? ""
                ComStore.shared.save()
                ComStore.shared.onChange?()
                completion(.success(uid))
            }
        }.resume()
    }

    /// Privacy-preserving contact book sync: sends ONLY SHA-256 hashes of phone numbers.
    func matchContacts(completion: ((Int) -> Void)? = nil) {
        let contacts = OFF42ContactStore.shared.contacts
        let hashes = Array(Set(contacts.map(\.hashedPhone).filter { !$0.isEmpty }))
        guard !hashes.isEmpty,
              let req = makeRequest("/api/users/match-contacts", method: "POST", body: ["hashes": hashes]) else {
            DispatchQueue.main.async { completion?(0) }
            return
        }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let matches = obj["matches"] as? [[String: Any]] else {
                DispatchQueue.main.async { completion?(0) }
                return
            }
            var byHash: [String: [String: Any]] = [:]
            for m in matches {
                if let h = m["phoneHash"] as? String { byHash[h] = m }
            }
            DispatchQueue.main.async {
                var matchedCount = 0
                for var c in OFF42ContactStore.shared.contacts {
                    if let m = byHash[c.hashedPhone] {
                        c.registeredUserId = m["userId"] as? String
                        c.username = m["username"] as? String
                        c.isOnline = m["online"] as? Bool
                        OFF42ContactStore.shared.upsert(c)
                        matchedCount += 1
                    }
                }
                completion?(matchedCount)
            }
        }.resume()
    }

    func lookupUser(_ query: String, completion: @escaping ([[String: Any]]) -> Void) {
        let enc = query.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? query
        guard let req = makeRequest("/api/users/lookup?q=\(enc)") else { completion([]); return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let matches = obj["matches"] as? [[String: Any]] else {
                DispatchQueue.main.async { completion([]) }
                return
            }
            DispatchQueue.main.async { completion(matches) }
        }.resume()
    }

    func sendHeartbeat() {
        let uid = ComStore.shared.config.myUserId
        guard !uid.isEmpty, let req = makeRequest("/api/users/heartbeat", method: "POST", body: ["userId": uid]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func syncChat(room: ComRoom, completion: @escaping (Int) -> Void) {
        guard let req = makeRequest("/api/room/\(room.slug)/poll?chatOnly=1") else { return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any] else { return }
            let activePeers = (obj["activeCallPeers"] as? Int) ?? 0
            if let rawMsgs = obj["messages"] as? [[String: Any]] {
                let parsed: [ComChatMessage] = rawMsgs.compactMap { m in
                    guard let id = m["id"] as? String, let sender = m["sender"] as? String else { return nil }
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
                        reactions: m["reactions"] as? [String: [String]]
                    )
                }
                DispatchQueue.main.async {
                    if !parsed.isEmpty {
                        ComStore.shared.replaceMessages(for: room.id, with: parsed)
                    }
                    completion(activePeers)
                }
            } else {
                DispatchQueue.main.async { completion(activePeers) }
            }
        }.resume()
    }

    func sendMessage(room: ComRoom, body: String, replyTo: ComChatMessage? = nil, attachmentName: String? = nil) {
        var payload: [String: Any] = [
            "userId": ComStore.shared.config.myUserId.isEmpty ? "local" : ComStore.shared.config.myUserId,
            "sender": ComStore.shared.config.displayName,
            "body": body,
        ]
        if let r = replyTo {
            payload["replyToId"] = r.id
            payload["replyPreview"] = "\(r.sender): \(r.body.prefix(80))"
        }
        if let att = attachmentName { payload["attachmentName"] = att }
        guard let req = makeRequest("/api/room/\(room.slug)/send", method: "POST", body: payload) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func react(room: ComRoom, messageId: String, emoji: String) {
        guard let req = makeRequest("/api/room/\(room.slug)/react", method: "POST", body: [
            "messageId": messageId,
            "emoji": emoji,
            "actor": ComStore.shared.config.displayName,
        ]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func deleteMessage(room: ComRoom, messageId: String) {
        guard let req = makeRequest("/api/room/\(room.slug)/delete-msg", method: "POST", body: [
            "messageId": messageId,
        ]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }
}
