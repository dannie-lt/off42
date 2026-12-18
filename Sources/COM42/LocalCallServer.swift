import Foundation
import Network

/// Embedded HTTP + WebRTC signaling server (port 4280) with automatic conference lifecycle:
/// - Tracks active participants per room with heartbeats
/// - Automatically closes a conference when the last participant leaves or disconnects
/// - Supports "End for all" broadcast so every participant exits cleanly
final class LocalCallServer {
    static let shared = LocalCallServer()
    let port: UInt16 = 4280
    private var listener: NWListener?
    private let queue = DispatchQueue(label: "com.sfzorin.com42.server")
    private(set) var isRunning = false

    struct PeerInfo: Codable {
        let peerId: String
        let name: String
        var lastSeen: TimeInterval
    }

    struct SignalMessage: Codable {
        let from: String
        let to: String
        let type: String      // "offer" | "answer" | "ice" | "room_closed"
        let payload: String
    }

    private var roomPeers: [String: [PeerInfo]] = [:]
    private var signalQueues: [String: [SignalMessage]] = [:]
    private var activeCallSlugs: Set<String> = []
    private var closedCallSlugs: Set<String> = []
    private var roomStrokes: [String: [AnnotationStroke]] = [:]

    struct AnnotationStroke: Codable {
        let id: String
        let x1: Double
        let y1: Double
        let x2: Double
        let y2: Double
        let color: String
        let width: Double
    }

    var onActiveCallsChanged: (([String: Int]) -> Void)?

    func activeCountsSnapshot() -> [String: Int] {
        var out: [String: Int] = [:]
        for (slug, peers) in roomPeers where !peers.isEmpty {
            out[slug] = peers.count
        }
        return out
    }

    func start() {
        guard listener == nil else { return }
        guard let nwPort = NWEndpoint.Port(rawValue: port),
              let l = try? NWListener(using: .tcp, on: nwPort) else { return }
        l.newConnectionHandler = { [weak self] conn in self?.handleConnection(conn) }
        l.stateUpdateHandler = { [weak self] state in
            if case .ready = state { self?.isRunning = true }
        }
        l.start(queue: queue)
        listener = l
    }

    func stop() {
        listener?.cancel()
        listener = nil
        isRunning = false
    }

    private func notifyCounts() {
        let snap = activeCountsSnapshot()
        DispatchQueue.main.async { self.onActiveCallsChanged?(snap) }
    }

    private func handleConnection(_ conn: NWConnection) {
        conn.start(queue: queue)
        var buffer = Data()
        func readMore() {
            conn.receive(minimumIncompleteLength: 1, maximumLength: 131072) { [weak self] data, _, isComplete, _ in
                guard let self else { conn.cancel(); return }
                if let data { buffer.append(data) }
                if self.isHTTPRequestComplete(buffer) || isComplete {
                    let req = String(data: buffer, encoding: .utf8) ?? ""
                    let resp = self.route(request: req)
                    conn.send(content: resp, completion: .contentProcessed { _ in conn.cancel() })
                } else {
                    readMore()
                }
            }
        }
        readMore()
    }

    private func isHTTPRequestComplete(_ data: Data) -> Bool {
        guard let sep = data.range(of: Data("\r\n\r\n".utf8)) else { return false }
        let headStr = String(data: data[..<sep.lowerBound], encoding: .utf8) ?? ""
        var contentLength = 0
        for line in headStr.split(separator: "\r\n") {
            if line.lowercased().hasPrefix("content-length:") {
                contentLength = Int(line.dropFirst("content-length:".count).trimmingCharacters(in: .whitespaces)) ?? 0
            }
        }
        return data.count >= sep.upperBound + contentLength
    }

    private func pruneAndCheckAutoClose(slug: String) {
        let now = Date().timeIntervalSince1970
        let before = roomPeers[slug]?.count ?? 0
        roomPeers[slug]?.removeAll { now - $0.lastSeen > 10.0 }
        let after = roomPeers[slug]?.count ?? 0
        if before > 0 && after == 0 && activeCallSlugs.contains(slug) {
            activeCallSlugs.remove(slug)
            closedCallSlugs.insert(slug)
            ComStore.shared.addMessage(roomSlug: slug, sender: "COM42", body: "Конференция автоматически завершена — все участники вышли.", isSystem: true)
            notifyCounts()
        } else if before != after {
            notifyCounts()
        }
    }

    private func route(request: String) -> Data {
        let firstLine = request.split(separator: "\r\n", maxSplits: 1).first ?? ""
        let parts = firstLine.split(separator: " ")
        guard parts.count >= 2 else { return httpResponse(status: "400 Bad Request", contentType: "text/plain", body: Data("Bad Request".utf8)) }
        let method = String(parts[0])
        if method == "OPTIONS" { return httpResponse(status: "204 No Content", contentType: "text/plain", body: Data()) }
        let rawTarget = String(parts[1])
        let targetParts = rawTarget.split(separator: "?", maxSplits: 1)
        let path = String(targetParts[0])
        let query = targetParts.count > 1 ? String(targetParts[1]) : ""
        let bodyStr = request.components(separatedBy: "\r\n\r\n").dropFirst().joined(separator: "\r\n\r\n")

        if method == "GET" && (path == "/" || path.hasPrefix("/join/")) {
            return httpResponse(status: "200 OK", contentType: "text/html; charset=utf-8", body: Data(Self.guestHTML.utf8))
        }
        if path.hasPrefix("/api/room/") {
            let comps = path.dropFirst("/api/room/".count).split(separator: "/").map(String.init)
            guard comps.count >= 2 else { return httpResponse(status: "404 Not Found", contentType: "application/json", body: Data("{}".utf8)) }
            let slug = comps[0].removingPercentEncoding ?? comps[0]
            let action = comps[1]
            let store = ComStore.shared
            let room = store.ensureRoom(slug: slug)
            let now = Date().timeIntervalSince1970

            if method == "POST" && action == "join" {
                struct Req: Codable { let peerId: String; let sender: String }
                if let r = try? JSONDecoder().decode(Req.self, from: Data(bodyStr.utf8)) {
                    pruneAndCheckAutoClose(slug: slug)
                    closedCallSlugs.remove(slug)
                    activeCallSlugs.insert(slug)
                    var list = roomPeers[slug] ?? []
                    list.removeAll { $0.peerId == r.peerId }
                    list.append(PeerInfo(peerId: r.peerId, name: r.sender, lastSeen: now))
                    roomPeers[slug] = list
                    store.addMessage(roomSlug: slug, sender: "COM42", body: "\(r.sender) подключился к звонку", isSystem: true)
                    notifyCounts()
                    struct Resp: Codable { let peers: [PeerInfo] }
                    let json = (try? JSONEncoder().encode(Resp(peers: list))) ?? Data("{\"peers\":[]}".utf8)
                    return httpResponse(status: "200 OK", contentType: "application/json", body: json)
                }
            }

            if method == "POST" && action == "leave" {
                struct Req: Codable { let peerId: String; let endForAll: Bool? }
                if let r = try? JSONDecoder().decode(Req.self, from: Data(bodyStr.utf8)) {
                    let leaver = roomPeers[slug]?.first(where: { $0.peerId == r.peerId })?.name ?? "Участник"
                    if r.endForAll == true {
                        for p in roomPeers[slug] ?? [] where p.peerId != r.peerId {
                            signalQueues[p.peerId, default: []].append(SignalMessage(from: r.peerId, to: p.peerId, type: "room_closed", payload: "{}"))
                        }
                        roomPeers[slug] = []
                        activeCallSlugs.remove(slug)
                        closedCallSlugs.insert(slug)
                        store.addMessage(roomSlug: slug, sender: "COM42", body: "\(leaver) завершил конференцию для всех.", isSystem: true)
                    } else {
                        roomPeers[slug]?.removeAll { $0.peerId == r.peerId }
                        signalQueues.removeValue(forKey: r.peerId)
                        if (roomPeers[slug]?.isEmpty ?? true) && activeCallSlugs.contains(slug) {
                            activeCallSlugs.remove(slug)
                            closedCallSlugs.insert(slug)
                            store.addMessage(roomSlug: slug, sender: "COM42", body: "Конференция автоматически закрыта — все участники вышли.", isSystem: true)
                        } else {
                            store.addMessage(roomSlug: slug, sender: "COM42", body: "\(leaver) вышел из звонка", isSystem: true)
                        }
                    }
                    notifyCounts()
                }
                return httpResponse(status: "200 OK", contentType: "application/json", body: Data("{\"ok\":true}".utf8))
            }

            if method == "POST" && action == "signal" {
                if let sig = try? JSONDecoder().decode(SignalMessage.self, from: Data(bodyStr.utf8)) {
                    signalQueues[sig.to, default: []].append(sig)
                }
                return httpResponse(status: "200 OK", contentType: "application/json", body: Data("{\"ok\":true}".utf8))
            }

            if method == "POST" && action == "annotate" {
                struct Req: Codable { let clear: Bool?; let stroke: AnnotationStroke? }
                if let r = try? JSONDecoder().decode(Req.self, from: Data(bodyStr.utf8)) {
                    if r.clear == true {
                        roomStrokes[slug] = []
                    } else if let st = r.stroke {
                        roomStrokes[slug, default: []].append(st)
                        if (roomStrokes[slug]?.count ?? 0) > 2000 { roomStrokes[slug]?.removeFirst(500) }
                    }
                }
                return httpResponse(status: "200 OK", contentType: "application/json", body: Data("{\"ok\":true}".utf8))
            }

            if method == "GET" && (action == "poll" || action == "state") {
                let peerId = queryParam(query, name: "peerId") ?? ""
                if !peerId.isEmpty, let idx = roomPeers[slug]?.firstIndex(where: { $0.peerId == peerId }) {
                    roomPeers[slug]?[idx].lastSeen = now
                }
                pruneAndCheckAutoClose(slug: slug)
                let peers = roomPeers[slug] ?? []
                let sigs = peerId.isEmpty ? [] : (signalQueues.removeValue(forKey: peerId) ?? [])
                struct PollResp: Codable {
                    let peers: [PeerInfo]
                    let signals: [SignalMessage]
                    let messages: [ComChatMessage]
                    let strokes: [AnnotationStroke]
                    let closed: Bool
                }
                let payload = PollResp(peers: peers, signals: sigs, messages: store.messages(for: room.id), strokes: roomStrokes[slug] ?? [], closed: closedCallSlugs.contains(slug))
                let json = (try? JSONEncoder().encode(payload)) ?? Data("{}".utf8)
                return httpResponse(status: "200 OK", contentType: "application/json", body: json)
            }

            if method == "POST" && action == "send" {
                struct Req: Codable { let sender: String; let body: String }
                if let r = try? JSONDecoder().decode(Req.self, from: Data(bodyStr.utf8)) {
                    store.addMessage(roomSlug: slug, sender: r.sender, body: r.body)
                }
                return httpResponse(status: "200 OK", contentType: "application/json", body: Data("{\"ok\":true}".utf8))
            }
        }
        return httpResponse(status: "404 Not Found", contentType: "text/plain", body: Data("Not Found".utf8))
    }

    private func queryParam(_ query: String, name: String) -> String? {
        for pair in query.split(separator: "&") {
            let kv = pair.split(separator: "=", maxSplits: 1)
            if kv.count == 2 && kv[0] == name { return String(kv[1]).removingPercentEncoding }
        }
        return nil
    }

    private func httpResponse(status: String, contentType: String, body: Data) -> Data {
        var header = "HTTP/1.1 \(status)\r\nContent-Type: \(contentType)\r\nContent-Length: \(body.count)\r\n"
        header += "Access-Control-Allow-Origin: *\r\nAccess-Control-Allow-Methods: GET, POST, OPTIONS\r\nAccess-Control-Allow-Headers: Content-Type\r\nConnection: close\r\n\r\n"
        var out = Data(header.utf8)
        out.append(body)
        return out
    }

    static let guestHTML: String = {
        if let bundlePath = Bundle.main.path(forResource: "guest", ofType: "html"),
           let s = try? String(contentsOfFile: bundlePath, encoding: .utf8) {
            return s
        }
        return "<!doctype html><html><body><h2>COM42 Call</h2></body></html>"
    }()
}
