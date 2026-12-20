import Foundation
import Network

// EML42 on iPhone and iPad: IMAP sync and SMTP send over Network.framework, the Mac app's MailNetwork.swift logic.
// The servers are the user's own mail servers (TLS on 993/465 as on the Mac). `useTLS: false` exists only for the
// unit tests' local fake servers on 127.0.0.1.

final class EmlSocket {
    private let connection: NWConnection
    private let queue = DispatchQueue(label: "cc.off42.eml42.socket")
    private var buffer = Data()

    init(host: String, port: UInt16, useTLS: Bool = true) {
        connection = NWConnection(host: NWEndpoint.Host(host), port: NWEndpoint.Port(rawValue: port) ?? .imaps,
                                  using: useTLS ? .tls : .tcp)
    }

    func connect(timeoutSeconds: Double = 15) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            final class OnceGate: @unchecked Sendable {
                private let lock = NSLock()
                private var done = false
                let cont: CheckedContinuation<Void, Error>
                init(_ cont: CheckedContinuation<Void, Error>) { self.cont = cont }
                func finish(_ res: Result<Void, Error>) {
                    lock.lock(); defer { lock.unlock() }
                    guard !done else { return }
                    done = true
                    cont.resume(with: res)
                }
            }
            let gate = OnceGate(cont)
            connection.stateUpdateHandler = { state in
                switch state {
                case .ready: gate.finish(.success(()))
                case .failed(let err): gate.finish(.failure(err))
                case .waiting(let err): gate.finish(.failure(err))
                case .cancelled: gate.finish(.failure(EmlNetError.message(tr("eml_err_cancelled"))))
                default: break
                }
            }
            connection.start(queue: queue)
            queue.asyncAfter(deadline: .now() + timeoutSeconds) {
                gate.finish(.failure(EmlNetError.message(tr("eml_err_timeout"))))
            }
        }
    }

    func send(_ text: String) async throws { try await send(Data(text.utf8)) }

    func send(_ data: Data) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            connection.send(content: data, completion: .contentProcessed { err in
                if let err { cont.resume(throwing: err) } else { cont.resume() }
            })
        }
    }

    func readAvailable() async throws -> Data {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Data, Error>) in
            connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, _, err in
                if let err { cont.resume(throwing: err); return }
                cont.resume(returning: data ?? Data())
            }
        }
    }

    /// The next line without its CR LF; nil when the server closed the connection.
    func readLine() async throws -> String? {
        while true {
            if let nl = buffer.firstIndex(of: 0x0A) {
                let lineData = buffer[buffer.startIndex..<nl]
                buffer.removeSubrange(buffer.startIndex...nl)
                let s = String(data: lineData, encoding: .utf8) ?? String(data: lineData, encoding: .isoLatin1) ?? ""
                return s.trimmingCharacters(in: CharacterSet(charactersIn: "\r"))
            }
            let chunk = try await readAvailable()
            if chunk.isEmpty {
                guard !buffer.isEmpty else { return nil }
                let rem = String(data: buffer, encoding: .utf8) ?? ""
                buffer.removeAll()
                return rem
            }
            buffer.append(chunk)
        }
    }

    /// Exactly `count` bytes (an IMAP literal).
    func readBytes(_ count: Int) async throws -> Data {
        while buffer.count < count {
            let chunk = try await readAvailable()
            if chunk.isEmpty { throw EmlNetError.message(tr("eml_err_closed")) }
            buffer.append(chunk)
        }
        let out = buffer.prefix(count)
        buffer.removeSubrange(buffer.startIndex..<(buffer.startIndex + count))
        return Data(out)
    }

    /// An IMAP response up to the tagged status line. Literals ({n} at a line end) are read by their byte count — a
    /// message has blank lines and lines that look like status lines, which must not end the response — and returned
    /// separately; the text keeps "{n}" in their place.
    func readUntilTag(_ tag: String) async throws -> EmlIMAPResponse {
        var response = EmlIMAPResponse()
        while true {
            guard let line = try await readLine() else { return response }
            response.text += line + "\n"
            if line.hasPrefix("\(tag) OK") || line.hasPrefix("\(tag) NO") || line.hasPrefix("\(tag) BAD") { return response }
            if let count = EmlIMAPResponse.literalCount(line) {
                response.literals.append(try await readBytes(count))
            }
        }
    }

    func close() { connection.cancel() }
}

struct EmlIMAPResponse {
    var text = ""
    var literals: [Data] = []

    var ok: Bool { text.split(separator: "\n").last.map { $0.split(separator: " ").dropFirst().first == "OK" } ?? false }

    /// The byte count of a literal announced at the end of a line ("… BODY[] {1234}").
    static func literalCount(_ line: String) -> Int? {
        guard line.hasSuffix("}"), let open = line.lastIndex(of: "{") else { return nil }
        return Int(line[line.index(after: open)..<line.index(before: line.endIndex)])
    }
}

enum EmlNetError: LocalizedError {
    case message(String)
    var errorDescription: String? { if case .message(let m) = self { return m }; return nil }
}

// MARK: - IMAP sync (the newest messages of INBOX)

enum EmlIMAP {
    static func syncInbox(account: EmlAccount, password: String, limit: Int = 25, useTLS: Bool = true) async throws -> [EmlMessage] {
        let sock = EmlSocket(host: account.imapHost, port: account.imapPort, useTLS: useTLS)
        defer { sock.close() }
        try await sock.connect()
        guard try await sock.readLine() != nil else { throw EmlNetError.message(tr("eml_err_closed")) } // greeting

        let user = account.username.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
        let pass = password.replacingOccurrences(of: "\\", with: "\\\\").replacingOccurrences(of: "\"", with: "\\\"")
        try await sock.send("A1 LOGIN \"\(user)\" \"\(pass)\"\r\n")
        guard try await sock.readUntilTag("A1").ok else { throw EmlNetError.message(tr("eml_err_imap_login")) }

        try await sock.send("A2 SELECT INBOX\r\n")
        guard try await sock.readUntilTag("A2").ok else { throw EmlNetError.message(tr("eml_err_imap_inbox")) }

        try await sock.send("A3 UID SEARCH ALL\r\n")
        let searchResp = try await sock.readUntilTag("A3")
        var uids: [UInt32] = []
        for line in searchResp.text.split(separator: "\n") where line.hasPrefix("* SEARCH") {
            uids.append(contentsOf: line.dropFirst("* SEARCH".count).split(separator: " ").compactMap { UInt32($0) })
        }
        var fetched: [EmlMessage] = []
        for (idx, uid) in uids.suffix(limit).reversed().enumerated() {
            let tag = "F\(idx + 10)"
            try await sock.send("\(tag) UID FETCH \(uid) (FLAGS BODY.PEEK[])\r\n")
            let resp = try await sock.readUntilTag(tag)
            if let msg = parseFetch(resp, uid: uid, accountId: account.id) { fetched.append(msg) }
        }
        try? await sock.send("A99 LOGOUT\r\n")
        return fetched
    }

    /// The message of a FETCH response (its literal) with its Seen and Flagged flags.
    static func parseFetch(_ resp: EmlIMAPResponse, uid: UInt32, accountId: String) -> EmlMessage? {
        guard let raw = resp.literals.first else { return nil }
        var msg = EmlCodec.parse(data: raw, accountId: accountId, mailbox: .inbox, uid: uid)
        msg.isRead = resp.text.contains("\\Seen")
        msg.isStarred = resp.text.contains("\\Flagged")
        return msg
    }
}

// MARK: - SMTP send (AUTH LOGIN over TLS)

enum EmlSMTP {
    static func send(message: EmlMessage, account: EmlAccount, password: String, useTLS: Bool = true) async throws {
        let sock = EmlSocket(host: account.smtpHost, port: account.smtpPort, useTLS: useTLS)
        defer { sock.close() }
        try await sock.connect()
        _ = try await readResponse(sock)
        try await sock.send("EHLO eml42.local\r\n")
        _ = try await readResponse(sock)
        try await sock.send("AUTH LOGIN\r\n")
        _ = try await readResponse(sock)
        try await sock.send(Data(account.username.utf8).base64EncodedString() + "\r\n")
        _ = try await readResponse(sock)
        try await sock.send(Data(password.utf8).base64EncodedString() + "\r\n")
        let auth = try await readResponse(sock)
        guard auth.hasPrefix("235") else { throw EmlNetError.message(tr("eml_err_smtp_auth", auth)) }

        try await sock.send("MAIL FROM:<\(account.email)>\r\n")
        _ = try await readResponse(sock)
        for rcpt in recipients(of: message) {
            try await sock.send("RCPT TO:<\(rcpt)>\r\n")
            _ = try await readResponse(sock)
        }
        try await sock.send("DATA\r\n")
        _ = try await readResponse(sock)
        var raw = dotStuffed(EmlCodec.compose(message))
        raw.append(contentsOf: "\r\n.\r\n".utf8)
        try await sock.send(raw)
        let done = try await readResponse(sock)
        guard done.hasPrefix("250") else { throw EmlNetError.message(tr("eml_err_smtp_rejected", done)) }
        try? await sock.send("QUIT\r\n")
    }

    /// The envelope recipients: To and Cc addresses.
    static func recipients(of message: EmlMessage) -> [String] {
        (message.to + "," + message.cc).split(separator: ",").map { emlAddress(String($0)) }.filter { !$0.isEmpty }
    }

    /// RFC 5321 4.5.2: a line that starts with "." gets another one.
    static func dotStuffed(_ data: Data) -> Data {
        let s = String(decoding: data, as: UTF8.self)
        let stuffed = (s.hasPrefix(".") ? "." : "") + s.replacingOccurrences(of: "\r\n.", with: "\r\n..")
        return Data(stuffed.utf8)
    }

    private static func readResponse(_ sock: EmlSocket) async throws -> String {
        while true {
            guard let line = try await sock.readLine() else { throw EmlNetError.message(tr("eml_err_closed")) }
            if line.count < 4 || line[line.index(line.startIndex, offsetBy: 3)] != "-" { return line }
        }
    }
}
