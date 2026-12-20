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
            hostToken: token
        )
        rooms.insert(room, at: 0)
        save()
        if let token { registerRoomOnRelay(slug: slug, hostToken: token) }
        DispatchQueue.main.async { self.onChange?() }
        return room
    }

    func registerRoomOnRelay(slug: String, hostToken: String, waitingRoom: Bool = true) {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        guard let url = URL(string: "\(base)/api/room/\(slug)/create") else { return }
        var req = URLRequest(url: url)
        req.httpMethod = "POST"
        req.setValue("application/json", forHTTPHeaderField: "Content-Type")
        req.setValue("COM42/1.0", forHTTPHeaderField: "User-Agent")
        let payload: [String: Any] = [
            "hostToken": hostToken,
            "hostName": config.displayName,
            "waitingRoom": waitingRoom
        ]
        req.httpBody = try? JSONSerialization.data(withJSONObject: payload)
        URLSession.shared.dataTask(with: req).resume()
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
        if let last = messages.last(where: { $0.roomId == roomId }),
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

    func inviteLink(for room: ComRoom) -> String {
        let base = config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/"))
        return "\(base)/join/\(room.slug)"
    }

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
        return ensureRoom(slug: "call-\(code)", title: L("Call %@", tf.string(from: Date())), kind: .meeting, asHost: true)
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
                let msg = (data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["error"] as? String) ?? L("Registration failed")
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

    /// Finds which people the user added in COM42 ("Add by Phone or @Name…") are registered, by SHA-256 phone hashes.
    /// The address book is never uploaded: contacts imported from Mac Contacts, vCard or CSV files are not sent.
    func matchContacts(completion: ((Int) -> Void)? = nil) {
        let contacts = ComRelayClient.relayMatchable(OFF42ContactStore.shared.contacts)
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

    /// Only contacts added in COM42 itself may be matched on the relay.
    static func relayMatchable(_ contacts: [OFF42Contact]) -> [OFF42Contact] { contacts.filter { $0.source == "com42" } }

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
                // Auto-download incoming files from peers, then ACK delivered/read so server purges them!
                let incomingFromPeer = parsed.filter { m in
                    !m.isSystem && m.sender != myName && (myUid.isEmpty || m.senderId != myUid)
                }
                let textOnlyIds = incomingFromPeer.filter { ($0.fileId ?? "").isEmpty }.map(\.id)
                if !textOnlyIds.isEmpty {
                    self.ackMessages(room: room, messageIds: textOnlyIds, status: "read")
                }
                for fm in incomingFromPeer where !(fm.fileId ?? "").isEmpty {
                    guard let fid = fm.fileId else { continue }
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
        }.resume()
    }

    func sendMessage(room: ComRoom, messageId: String, body: String, replyTo: ComChatMessage? = nil, attachmentName: String? = nil, fileId: String? = nil, fileSize: Int? = nil, completion: ((Bool) -> Void)? = nil) {
        var payload: [String: Any] = [
            "id": messageId,
            "userId": ComStore.shared.config.myUserId.isEmpty ? "local" : ComStore.shared.config.myUserId,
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
        guard let req = makeRequest("/api/room/\(room.slug)/send", method: "POST", body: payload) else {
            completion?(false); return
        }
        URLSession.shared.dataTask(with: req) { _, resp, err in
            let ok = err == nil && ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300
            DispatchQueue.main.async {
                if ok { ComStore.shared.setDeliveryStatus(.sent, for: messageId) }
                completion?(ok)
            }
        }.resume()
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
        let b64 = data.base64EncodedString()
        guard let req = makeRequest("/api/room/\(room.slug)/file", method: "POST", body: [
            "fileId": fileId,
            "fileName": localURL.lastPathComponent,
            "mimeType": "application/octet-stream",
            "dataBase64": b64,
        ]) else { return }
        URLSession.shared.dataTask(with: req) { dataResp, resp, err in
            if let err { DispatchQueue.main.async { completion(.failure(err)) }; return }
            let code = (resp as? HTTPURLResponse)?.statusCode ?? 500
            if code >= 300 {
                let msg = (dataResp.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }?["error"] as? String) ?? L("Upload failed (%d)", code)
                DispatchQueue.main.async { completion(.failure(NSError(domain: "COM42", code: code, userInfo: [NSLocalizedDescriptionKey: msg]))) }
                return
            }
            DispatchQueue.main.async { completion(.success(data.count)) }
        }.resume()
    }

    func downloadFile(room: ComRoom, fileId: String, fileName: String, completion: @escaping (String?) -> Void) {
        guard let req = makeRequest("/api/room/\(room.slug)/file/\(fileId)") else { completion(nil); return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  (obj["ok"] as? Bool) == true,
                  let b64 = obj["dataBase64"] as? String,
                  let bytes = Data(base64Encoded: b64),
                  let path = ComStore.shared.saveDownloadedFile(data: bytes, fileId: fileId, fileName: fileName) else {
                DispatchQueue.main.async { completion(nil) }
                return
            }
            DispatchQueue.main.async { completion(path) }
        }.resume()
    }

    func ackMessages(room: ComRoom, messageIds: [String], status: String) {
        guard !messageIds.isEmpty,
              let req = makeRequest("/api/room/\(room.slug)/ack", method: "POST", body: [
                "actorId": ComStore.shared.config.myUserId.isEmpty ? "local" : ComStore.shared.config.myUserId,
                "messageIds": messageIds,
                "status": status,
                "purge": true,
              ]) else { return }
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

    // MARK: - Live Presence & Direct Call Signaling

    func fetchPresence(userIds: [String], completion: @escaping ([String: Bool]) -> Void) {
        let clean = Array(Set(userIds.filter { !$0.isEmpty }))
        guard !clean.isEmpty,
              let req = makeRequest("/api/users/presence", method: "POST", body: ["userIds": clean]) else {
            DispatchQueue.main.async { completion([:]) }
            return
        }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            var map: [String: Bool] = [:]
            if let data,
               let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
               let pres = obj["presence"] as? [String: [String: Any]] {
                for (uid, info) in pres {
                    map[uid] = (info["online"] as? Bool) == true
                }
            }
            DispatchQueue.main.async { completion(map) }
        }.resume()
    }

    func setInCall(roomSlug: String?) {
        let uid = ComStore.shared.config.myUserId
        guard !uid.isEmpty,
              let req = makeRequest("/api/users/in-call", method: "POST", body: [
                "userId": uid,
                "roomSlug": roomSlug ?? "",
              ]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func sendCallInvite(toUserId: String, roomSlug: String, audioOnly: Bool, completion: @escaping (String?, Bool, Bool) -> Void) {
        let myUid = ComStore.shared.config.myUserId
        guard !myUid.isEmpty, !toUserId.isEmpty,
              let req = makeRequest("/api/users/call-invite", method: "POST", body: [
                "fromUserId": myUid,
                "fromName": ComStore.shared.config.displayName,
                "toUserId": toUserId,
                "roomSlug": roomSlug,
                "audioOnly": audioOnly,
              ]) else {
            DispatchQueue.main.async { completion(nil, false, false) }
            return
        }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  (obj["ok"] as? Bool) == true else {
                DispatchQueue.main.async { completion(nil, false, false) }
                return
            }
            let cid = obj["callId"] as? String
            let online = (obj["targetOnline"] as? Bool) == true
            let busy = (obj["targetBusy"] as? Bool) == true
            DispatchQueue.main.async { completion(cid, online, busy) }
        }.resume()
    }

    func respondToCall(callId: String, toUserId: String, roomSlug: String, action: String, quickText: String? = nil) {
        let myUid = ComStore.shared.config.myUserId
        guard !myUid.isEmpty, !callId.isEmpty else { return }
        var body: [String: Any] = [
            "callId": callId,
            "fromUserId": myUid,
            "toUserId": toUserId,
            "roomSlug": roomSlug,
            "action": action,
        ]
        if let q = quickText, !q.isEmpty { body["quickText"] = q }
        guard let req = makeRequest("/api/users/call-respond", method: "POST", body: body) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func pollCallEvents(inCallRoom: String?, completion: @escaping ([[String: Any]]) -> Void) {
        let uid = ComStore.shared.config.myUserId
        guard !uid.isEmpty else { return }
        let encUid = uid.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? uid
        let encRoom = (inCallRoom ?? "").addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ""
        guard let req = makeRequest("/api/users/events?userId=\(encUid)&inCall=\(encRoom)") else { return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let data,
                  let obj = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
                  let evs = obj["events"] as? [[String: Any]] else { return }
            DispatchQueue.main.async { completion(evs) }
        }.resume()
    }
}
