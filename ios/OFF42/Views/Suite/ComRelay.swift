import Foundation

/// The relay client (the Mac's ComRelayClient): room chat, files, reactions, the user directory and call signalling on
/// com.off42.cc. Same endpoints and payloads as the Mac, so iPhone, iPad, Mac and browser guests share one room.
final class ComRelayClient {
    static let shared = ComRelayClient()

    private var store: ComStore { ComStore.shared }
    private var baseURL: String { store.config.publicBaseURL.trimmingCharacters(in: CharacterSet(charactersIn: "/")) }

    private func makeRequest(_ path: String, method: String = "GET", body: [String: Any]? = nil) -> URLRequest? {
        guard !ComEnvironment.isOffline, let url = URL(string: "\(baseURL)\(path)") else { return nil }
        var req = URLRequest(url: url)
        req.httpMethod = method
        req.timeoutInterval = 20
        req.setValue("COM42/1.0", forHTTPHeaderField: "User-Agent")
        // Signed in: the relay identifies the caller by the login.dannie.cc access token (never by email or phone).
        let account = ComAccount.shared
        if account.isSignedIn { req.setValue("Bearer \(account.accessToken)", forHTTPHeaderField: "Authorization") }
        if let body {
            req.setValue("application/json", forHTTPHeaderField: "Content-Type")
            req.httpBody = try? JSONSerialization.data(withJSONObject: body)
        }
        return req
    }

    private static func json(_ data: Data?) -> [String: Any]? {
        data.flatMap { try? JSONSerialization.jsonObject(with: $0) as? [String: Any] }
    }

    // Contact matching and lookups stay on the device: no address book, email or phone number goes to the relay.

    func sendHeartbeat() {
        let uid = store.config.myUserId
        guard !uid.isEmpty, let req = makeRequest("/api/users/heartbeat", method: "POST", body: ["userId": uid]) else { return }
        URLSession.shared.dataTask(with: req).resume()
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

    /// Pulls the room's relayed messages, downloads incoming files and acknowledges them (the relay then purges them).
    func syncChat(room: ComRoom, completion: @escaping (Int) -> Void) {
        guard let req = makeRequest("/api/room/\(room.slug)/poll?chatOnly=1") else { return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let obj = Self.json(data) else { return }
            let activePeers = (obj["activeCallPeers"] as? Int) ?? 0
            let receipts = (obj["receipts"] as? [String: String]) ?? [:]
            let parsed = Self.parseMessages((obj["messages"] as? [[String: Any]]) ?? [], roomId: room.id)
            DispatchQueue.main.async {
                let myUid = self.store.config.myUserId, myName = self.store.config.displayName
                self.store.mergeRemote(for: room.id, incoming: parsed, receipts: receipts)
                let fromPeer = parsed.filter { !$0.isSystem && $0.sender != myName && (myUid.isEmpty || $0.senderId != myUid) }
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
        }.resume()
    }

    func sendMessage(room: ComRoom, messageId: String, body: String, replyTo: ComChatMessage? = nil, attachmentName: String? = nil,
                     fileId: String? = nil, fileSize: Int? = nil, completion: ((Bool) -> Void)? = nil) {
        var payload: [String: Any] = [
            "id": messageId,
            "userId": store.config.myUserId.isEmpty ? "local" : store.config.myUserId,
            "sender": store.config.displayName,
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
            DispatchQueue.main.async { completion?(false) }
            return
        }
        URLSession.shared.dataTask(with: req) { _, resp, err in
            let ok = err == nil && ((resp as? HTTPURLResponse)?.statusCode ?? 500) < 300
            DispatchQueue.main.async {
                if ok { self.store.setDeliveryStatus(.sent, for: messageId) }
                completion?(ok)
            }
        }.resume()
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
        let name = localURL.lastPathComponent.replacingOccurrences(of: "^[0-9a-f]{32}-", with: "", options: .regularExpression)
        guard let req = makeRequest("/api/room/\(room.slug)/file", method: "POST", body: [
            "fileId": fileId, "fileName": name, "mimeType": "application/octet-stream", "dataBase64": data.base64EncodedString(),
        ]) else {
            completion(.failure(NSError(domain: "COM42", code: 3, userInfo: [NSLocalizedDescriptionKey: tr("com_offline")])))
            return
        }
        URLSession.shared.dataTask(with: req) { dataResp, resp, err in
            if let err { DispatchQueue.main.async { completion(.failure(err)) }; return }
            let code = (resp as? HTTPURLResponse)?.statusCode ?? 500
            if code >= 300 {
                let msg = (Self.json(dataResp)?["error"] as? String) ?? tr("com_upload_failed", code)
                DispatchQueue.main.async { completion(.failure(NSError(domain: "COM42", code: code, userInfo: [NSLocalizedDescriptionKey: msg]))) }
                return
            }
            DispatchQueue.main.async { completion(.success(data.count)) }
        }.resume()
    }

    func downloadFile(room: ComRoom, fileId: String, fileName: String, completion: @escaping (String?) -> Void) {
        guard let req = makeRequest("/api/room/\(room.slug)/file/\(fileId)") else { completion(nil); return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let obj = Self.json(data), (obj["ok"] as? Bool) == true, let b64 = obj["dataBase64"] as? String,
                  let bytes = Data(base64Encoded: b64),
                  let path = self.store.saveDownloadedFile(data: bytes, fileId: fileId, fileName: fileName) else {
                DispatchQueue.main.async { completion(nil) }
                return
            }
            DispatchQueue.main.async { completion(path) }
        }.resume()
    }

    func ackMessages(room: ComRoom, messageIds: [String], status: String) {
        guard !messageIds.isEmpty, let req = makeRequest("/api/room/\(room.slug)/ack", method: "POST", body: [
            "actorId": store.config.myUserId.isEmpty ? "local" : store.config.myUserId,
            "messageIds": messageIds, "status": status, "purge": true,
        ]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func react(room: ComRoom, messageId: String, emoji: String) {
        guard let req = makeRequest("/api/room/\(room.slug)/react", method: "POST", body: [
            "messageId": messageId, "emoji": emoji, "actor": store.config.displayName,
        ]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func deleteMessage(room: ComRoom, messageId: String) {
        guard let req = makeRequest("/api/room/\(room.slug)/delete-msg", method: "POST", body: ["messageId": messageId]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    // MARK: Presence and direct-call signalling (needs an OFF42 user id)

    func fetchPresence(userIds: [String], completion: @escaping ([String: Bool]) -> Void) {
        let clean = Array(Set(userIds.filter { !$0.isEmpty }))
        guard !clean.isEmpty, let req = makeRequest("/api/users/presence", method: "POST", body: ["userIds": clean]) else {
            DispatchQueue.main.async { completion([:]) }
            return
        }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            var map: [String: Bool] = [:]
            if let pres = Self.json(data)?["presence"] as? [String: [String: Any]] {
                for (uid, info) in pres { map[uid] = (info["online"] as? Bool) == true }
            }
            DispatchQueue.main.async { completion(map) }
        }.resume()
    }

    func setInCall(roomSlug: String?) {
        let uid = store.config.myUserId
        guard !uid.isEmpty, let req = makeRequest("/api/users/in-call", method: "POST", body: ["userId": uid, "roomSlug": roomSlug ?? ""]) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func sendCallInvite(toUserId: String, roomSlug: String, audioOnly: Bool, completion: @escaping (String?, Bool, Bool) -> Void) {
        let myUid = store.config.myUserId
        guard !myUid.isEmpty, !toUserId.isEmpty, let req = makeRequest("/api/users/call-invite", method: "POST", body: [
            "fromUserId": myUid, "fromName": store.config.displayName, "toUserId": toUserId, "roomSlug": roomSlug, "audioOnly": audioOnly,
        ]) else {
            DispatchQueue.main.async { completion(nil, false, false) }
            return
        }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let obj = Self.json(data), (obj["ok"] as? Bool) == true else {
                DispatchQueue.main.async { completion(nil, false, false) }
                return
            }
            DispatchQueue.main.async {
                completion(obj["callId"] as? String, (obj["targetOnline"] as? Bool) == true, (obj["targetBusy"] as? Bool) == true)
            }
        }.resume()
    }

    func respondToCall(callId: String, toUserId: String, roomSlug: String, action: String, quickText: String? = nil) {
        let myUid = store.config.myUserId
        guard !myUid.isEmpty, !callId.isEmpty else { return }
        var body: [String: Any] = ["callId": callId, "fromUserId": myUid, "toUserId": toUserId, "roomSlug": roomSlug, "action": action]
        if let q = quickText, !q.isEmpty { body["quickText"] = q }
        guard let req = makeRequest("/api/users/call-respond", method: "POST", body: body) else { return }
        URLSession.shared.dataTask(with: req).resume()
    }

    func pollCallEvents(inCallRoom: String?, completion: @escaping ([[String: Any]]) -> Void) {
        let uid = store.config.myUserId
        guard !uid.isEmpty else { return }
        let encUid = uid.addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? uid
        let encRoom = (inCallRoom ?? "").addingPercentEncoding(withAllowedCharacters: .urlQueryAllowed) ?? ""
        guard let req = makeRequest("/api/users/events?userId=\(encUid)&inCall=\(encRoom)") else { return }
        URLSession.shared.dataTask(with: req) { data, _, _ in
            guard let evs = Self.json(data)?["events"] as? [[String: Any]] else { return }
            DispatchQueue.main.async { completion(evs) }
        }.resume()
    }
}
