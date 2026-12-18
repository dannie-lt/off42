import Foundation
import Network

/// Embedded local HTTP server (port 4280) that serves the zero-install browser guest call page
/// and live room chat/join endpoints so invites work immediately on localhost/LAN as well as via your relay server.
final class LocalCallServer {
    static let shared = LocalCallServer()
    let port: UInt16 = 4280
    private var listener: NWListener?
    private let queue = DispatchQueue(label: "com.sfzorin.com42.server")
    private(set) var isRunning = false

    func start() {
        guard listener == nil else { return }
        guard let nwPort = NWEndpoint.Port(rawValue: port),
              let l = try? NWListener(using: .tcp, on: nwPort) else { return }
        l.newConnectionHandler = { [weak self] conn in
            self?.handleConnection(conn)
        }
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

    private func handleConnection(_ conn: NWConnection) {
        conn.start(queue: queue)
        conn.receive(minimumIncompleteLength: 1, maximumLength: 65536) { [weak self] data, _, _, _ in
            guard let self, let data, let req = String(data: data, encoding: .utf8) else {
                conn.cancel()
                return
            }
            let response = self.route(request: req)
            conn.send(content: response, completion: .contentProcessed { _ in
                conn.cancel()
            })
        }
    }

    private func route(request: String) -> Data {
        let firstLine = request.split(separator: "\r\n", maxSplits: 1).first ?? ""
        let parts = firstLine.split(separator: " ")
        guard parts.count >= 2 else { return httpResponse(status: "400 Bad Request", contentType: "text/plain", body: Data("Bad Request".utf8)) }
        let method = String(parts[0])
        let path = String(parts[1]).split(separator: "?", maxSplits: 1).first.map(String.init) ?? "/"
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

            if method == "GET" && action == "state" {
                struct Payload: Codable { let room: ComRoom; let messages: [ComChatMessage] }
                let payload = Payload(room: room, messages: store.messages(for: room.id))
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
            if method == "POST" && action == "join" {
                struct Req: Codable { let sender: String }
                if let r = try? JSONDecoder().decode(Req.self, from: Data(bodyStr.utf8)) {
                    store.addMessage(roomSlug: slug, sender: "COM42", body: "\(r.sender) joined from browser", isSystem: true)
                }
                return httpResponse(status: "200 OK", contentType: "application/json", body: Data("{\"ok\":true}".utf8))
            }
        }
        return httpResponse(status: "404 Not Found", contentType: "text/plain", body: Data("Not Found".utf8))
    }

    private func httpResponse(status: String, contentType: String, body: Data) -> Data {
        var header = "HTTP/1.1 \(status)\r\n"
        header += "Content-Type: \(contentType)\r\n"
        header += "Content-Length: \(body.count)\r\n"
        header += "Access-Control-Allow-Origin: *\r\n"
        header += "Connection: close\r\n\r\n"
        var out = Data(header.utf8)
        out.append(body)
        return out
    }

    static let guestHTML: String = {
        if let bundlePath = Bundle.main.path(forResource: "guest", ofType: "html"),
           let s = try? String(contentsOfFile: bundlePath, encoding: .utf8) {
            return s
        }
        return "<!doctype html><html><body><h2>COM42 Guest Call</h2></body></html>"
    }()
}
