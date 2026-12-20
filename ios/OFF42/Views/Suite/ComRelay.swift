import Foundation

/// The relay client (the Mac's ComRelayClient): room chat, files, reactions, the user directory and call signalling on
/// com.off42.cc (server/com42-relay, API.md). Same endpoints and payloads as the Mac, so iPhone, iPad, Mac and browser
/// guests share one room.
///
/// Who is calling is proved on every request: signed in, by the login.dannie.cc access token (refreshed a minute before
/// it expires); not signed in, by a room token the relay issues for one room (guest, or the room's organizer when the
/// room's host key is presented). Directory, presence and call endpoints need the account.
final class ComRelayClient {
    static let shared = ComRelayClient()

    private var store: ComStore { ComStore.shared }
    private var baseURL: String { store.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/")) }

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

    /// A directory/presence/call request: only with the account; without it the request is not sent (`nil` reply).
    private func userCall(_ path: String, method: String = "POST", body: [String: Any]? = nil, completion: Reply? = nil) {
        guard !ComEnvironment.isOffline, let url = URL(string: "\(baseURL)\(path)") else { completion?(nil, nil, nil); return }
        ComAccount.shared.withFreshToken { token in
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
        guard !ComEnvironment.isOffline, let url = URL(string: "\(baseURL)/api/room/\(room.slug)/\(action)") else {
            DispatchQueue.main.async { completion?(nil, nil, nil) }
            return
        }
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
        ComAccount.shared.withFreshToken { token in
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
        var body: [String: Any] = ["name": store.config.displayName]
        if let key = room.hostToken, !key.isEmpty { body["hostKey"] = key }
        if let old = roomTokens[room.slug]?.token { body["roomToken"] = old }
        URLSession.shared.dataTask(with: Self.request(url, method: "POST", body: body, bearer: nil)) { data, _, _ in
            let obj = Self.json(data)
            DispatchQueue.main.async {
                guard let token = obj?["token"] as? String else { completion(nil); return }
                let exp = (obj?["expiresAt"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) } ?? Date().addingTimeInterval(3600)
                self.roomTokens[room.slug] = (token, exp)
                completion(token)
            }
        }.resume()
    }

    /// The room token to hand to the call page (fragment `rt=`), if one is cached for this room.
    func cachedRoomToken(for slug: String) -> String? {
        guard let t = roomTokens[slug], t.expiresAt.timeIntervalSinceNow > 600 else { return nil }
        return t.token
    }

    /// Registers the room on the relay; the first caller becomes its organizer, identified later by the host key.
    func createRoom(_ room: ComRoom, waitingRoom: Bool) {
        guard !ComEnvironment.isOffline, let url = URL(string: "\(baseURL)/api/room/\(room.slug)/create") else { return }
        var body: [String: Any] = ["hostName": store.config.displayName, "waitingRoom": waitingRoom]
        if let key = room.hostToken, !key.isEmpty { body["hostKey"] = key }
        ComAccount.shared.withFreshToken { token in
            URLSession.shared.dataTask(with: Self.request(url, method: "POST", body: body, bearer: token)) { data, _, _ in
                guard let obj = Self.json(data), let rt = obj["roomToken"] as? String else { return }
                let exp = (obj["expiresAt"] as? Double).map { Date(timeIntervalSince1970: $0 / 1000) } ?? Date().addingTimeInterval(3600)
                DispatchQueue.main.async { self.roomTokens[room.slug] = (rt, exp) }
            }.resume()
        }
    }

    // Contact matching and lookups stay on the device: no address book, email or phone number goes to the relay.

    func sendHeartbeat() {
        guard !store.config.myUserId.isEmpty else { return }
        userCall("/api/users/heartbeat")
    }

    static func parseMessages(_ raw: [[String: Any]], roomId: String) -> [ComChatMessage] {
        raw.compactMap { m in
            guard let id = m["id"] as? String, let sender = m["sender"] as? String else { return nil }
            return ComChatMessage(id: id, roomId: roomId, sender: sender, senderId: m["senderId"] as? String,
                                  body: (m["body"] as? String) ?? "", timestampISO: (m["timestampISO"] as? String) ?? "",
                                  isSystem: (m["isSystem"] as? Bool) ?? false, replyToId: m["replyToId"] as? String,
                                  replyPreview: m["replyPreview"] as? String, attachmentName: m["attachmentName"] as? String,
                                  fileId: m["fileId"] as? String, fileSize: m["fileSize"] as? Int,
                                  deliveryStatus: ComDeliveryStatus(rawValue: (m["deliveryStatus"] as? String) ?? "sent") ?? .sent,
                                  reactions: m["reactions"] as? [String: [String]])
        }
    }

    /// Pulls the room's relayed messages, downloads incoming files and acknowledges them (the relay deletes each
    /// message once every intended recipient has acknowledged it).
    func syncChat(room: ComRoom, completion: @escaping (Int) -> Void) {
        roomCall(room, "poll?chatOnly=1", method: "GET") { data, _, _ in
            guard let obj = Self.json(data), obj["ok"] as? Bool != false else { return }
            let activePeers = (obj["activeCallPeers"] as? Int) ?? 0
            let receipts = (obj["receipts"] as? [String: String]) ?? [:]
            let parsed = Self.parseMessages((obj["messages"] as? [[String: Any]]) ?? [], roomId: room.id)
            DispatchQueue.main.async {
                let myUid = self.store.config.myUserId, myName = self.store.config.displayName
                self.store.mergeRemote(for: room.id, incoming: parsed, receipts: receipts)
                let allFromPeer = parsed.filter { !$0.isSystem && $0.sender != myName && (myUid.isEmpty || $0.senderId != myUid) }
                // Blocked people get no read receipts and their files are not downloaded; the relay is told they
                // arrived so it can delete them.
                let blockedIds = allFromPeer.filter { self.store.isFromBlocked($0) }.map(\.id)
                if !blockedIds.isEmpty { self.ackMessages(room: room, messageIds: blockedIds, status: "delivered") }
                let fromPeer = allFromPeer.filter { !blockedIds.contains($0.id) }
                let textIds = fromPeer.filter { ($0.fileId ?? "").isEmpty }.map(\.id)
                if !textIds.isEmpty { self.ackMessages(room: room, messageIds: textIds, status: "read") }
                for fm in fromPeer where !(fm.fileId ?? "").isEmpty {
                    guard let fid = fm.fileId else { continue }
                    if self.store.messages.first(where: { $0.id == fm.id })?.localFilePath == nil {
                        self.downloadFile(room: room, fileId: fid, fileName: fm.attachmentName ?? "file") { path in
                            guard let path else { return }
                            self.store.setLocalFilePath(path, for: fm.id)
                            self.ackMessages(room: room, messageIds: [fm.id], status: "read")
                        }
                    } else {
                        self.ackMessages(room: room, messageIds: [fm.id], status: "read")
                    }
                }
                completion(activePeers)
            }
        }
    }

    func sendMessage(room: ComRoom, messageId: String, body: String, replyTo: ComChatMessage? = nil, attachmentName: String? = nil,
                     fileId: String? = nil, fileSize: Int? = nil, completion: ((Bool) -> Void)? = nil) {
        // The relay takes the sender from the token; the name is only used when the account token carries none.
        var payload: [String: Any] = ["id": messageId, "sender": store.config.displayName, "body": body]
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
                if ok { self.store.setDeliveryStatus(.sent, for: messageId) }
                completion?(ok)
            }
        }
    }

    static let relayFileLimit = 8 * 1024 * 1024

    func uploadFile(room: ComRoom, fileId: String, localURL: URL, completion: @escaping (Result<Int, Error>) -> Void) {
        guard let data = try? Data(contentsOf: localURL) else {
            completion(.failure(NSError(domain: "COM42", code: 2, userInfo: [NSLocalizedDescriptionKey: tr("com_file_unreadable")])))
            return
        }
        if data.count > Self.relayFileLimit {
            completion(.failure(NSError(domain: "COM42", code: 413, userInfo: [NSLocalizedDescriptionKey: tr("com_file_over_limit")])))
            return
        }
        guard !ComEnvironment.isOffline else {
            completion(.failure(NSError(domain: "COM42", code: 3, userInfo: [NSLocalizedDescriptionKey: tr("com_offline")])))
            return
        }
        let name = localURL.lastPathComponent.replacingOccurrences(of: "^[0-9a-f]{32}-", with: "", options: .regularExpression)
        roomCall(room, "file", body: [
            "fileId": fileId, "fileName": name, "mimeType": "application/octet-stream", "dataBase64": data.base64EncodedString(),
        ]) { dataResp, resp, err in
            if let err { DispatchQueue.main.async { completion(.failure(err)) }; return }
            let code = resp?.statusCode ?? 500
            if code >= 300 {
                let msg = code == 413 ? tr("com_file_over_limit") : tr("com_upload_failed", code)
                DispatchQueue.main.async { completion(.failure(NSError(domain: "COM42", code: code, userInfo: [NSLocalizedDescriptionKey: msg]))) }
                return
            }
            DispatchQueue.main.async { completion(.success(data.count)) }
        }
    }

    func downloadFile(room: ComRoom, fileId: String, fileName: String, completion: @escaping (String?) -> Void) {
        roomCall(room, "file/\(fileId)", method: "GET") { data, _, _ in
            guard let obj = Self.json(data), (obj["ok"] as? Bool) == true, let b64 = obj["dataBase64"] as? String,
                  let bytes = Data(base64Encoded: b64),
                  let path = self.store.saveDownloadedFile(data: bytes, fileId: fileId, fileName: fileName) else {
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
        roomCall(room, "react", body: ["messageId": messageId, "emoji": emoji, "actor": store.config.displayName])
    }

    /// Deletes the user's own message on the relay (the room's organizer may delete anyone's).
    func deleteMessage(room: ComRoom, messageId: String) {
        roomCall(room, "delete-msg", body: ["messageId": messageId])
    }

    // MARK: Presence and direct-call signalling (needs the Dannie ID account)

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
        guard !store.config.myUserId.isEmpty else { return }
        userCall("/api/users/in-call", body: ["roomSlug": roomSlug ?? ""])
    }

    func sendCallInvite(toUserId: String, roomSlug: String, audioOnly: Bool, completion: @escaping (String?, Bool, Bool) -> Void) {
        guard !store.config.myUserId.isEmpty, !toUserId.isEmpty else {
            DispatchQueue.main.async { completion(nil, false, false) }
            return
        }
        userCall("/api/users/call-invite", body: [
            "fromName": store.config.displayName, "toUserId": toUserId, "roomSlug": roomSlug, "audioOnly": audioOnly,
        ]) { data, _, _ in
            guard let obj = Self.json(data), (obj["ok"] as? Bool) == true else {
                DispatchQueue.main.async { completion(nil, false, false) }
                return
            }
            DispatchQueue.main.async {
                completion(obj["callId"] as? String, (obj["targetOnline"] as? Bool) == true, (obj["targetBusy"] as? Bool) == true)
            }
        }
    }

    /// accept / decline / busy (the callee) or cancel (the caller); the relay sends the answer to the other person.
    func respondToCall(callId: String, toUserId: String, roomSlug: String, action: String, quickText: String? = nil) {
        guard !store.config.myUserId.isEmpty, !callId.isEmpty else { return }
        var body: [String: Any] = ["callId": callId, "action": action]
        if let q = quickText, !q.isEmpty { body["quickText"] = q }
        userCall("/api/users/call-respond", body: body)
    }

    func pollCallEvents(inCallRoom: String?, completion: @escaping ([[String: Any]]) -> Void) {
        guard !store.config.myUserId.isEmpty else { return }
        let encRoom = (inCallRoom ?? "").addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ""
        userCall("/api/users/events?inCall=\(encRoom)", method: "GET") { data, _, _ in
            guard let evs = Self.json(data)?["events"] as? [[String: Any]] else { return }
            DispatchQueue.main.async { completion(evs) }
        }
    }
}
