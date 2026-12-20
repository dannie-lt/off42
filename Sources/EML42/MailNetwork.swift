import Foundation
import Network
import Shared

// MARK: - Lightweight TLS Line/Bytes Socket (macOS Network.framework, zero external deps)

final class TLSSocket {
    private let connection: NWConnection
    private let queue = DispatchQueue(label: "com.sfzorin.eml42.tls")
    private var buffer = Data()

    init(host: String, port: UInt16, useTLS: Bool = true) {
        let params: NWParameters = useTLS ? .tls : .tcp
        self.connection = NWConnection(
            host: NWEndpoint.Host(host),
            port: NWEndpoint.Port(rawValue: port) ?? .imaps,
            using: params
        )
    }

    func connect(timeoutSeconds: Double = 15) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            final class OnceGate: @unchecked Sendable {
                private let lock = NSLock()
                private var done = false
                let cont: CheckedContinuation<Void, Error>
                init(_ cont: CheckedContinuation<Void, Error>) { self.cont = cont }
                func finish(_ res: Result<Void, Error>) {
                    lock.lock()
                    defer { lock.unlock() }
                    guard !done else { return }
                    done = true
                    cont.resume(with: res)
                }
            }
            let gate = OnceGate(cont)
            let finish: @Sendable (Result<Void, Error>) -> Void = { gate.finish($0) }
            connection.stateUpdateHandler = { state in
                switch state {
                case .ready: finish(.success(()))
                case .failed(let err): finish(.failure(err))
                case .cancelled: finish(.failure(NSError(domain: "EML42.Net", code: -1, userInfo: [NSLocalizedDescriptionKey: L("Connection cancelled")])))
                default: break
                }
            }
            connection.start(queue: queue)
            queue.asyncAfter(deadline: .now() + timeoutSeconds) {
                finish(.failure(NSError(domain: "EML42.Net", code: -2, userInfo: [NSLocalizedDescriptionKey: L("Connection timed out")])))
            }
        }
    }

    func send(_ text: String) async throws {
        try await send(Data(text.utf8))
    }

    func send(_ data: Data) async throws {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Void, Error>) in
            connection.send(content: data, completion: .contentProcessed { err in
                if let err { cont.resume(throwing: err) } else { cont.resume() }
            })
        }
    }

    func readAvailable() async throws -> Data {
        try await withCheckedThrowingContinuation { (cont: CheckedContinuation<Data, Error>) in
            connection.receive(minimumIncompleteLength: 1, maximumLength: 65536) { data, _, isComplete, err in
                if let err { cont.resume(throwing: err); return }
                if let data, !data.isEmpty { cont.resume(returning: data); return }
                if isComplete { cont.resume(returning: Data()); return }
                cont.resume(returning: Data())
            }
        }
    }

    func readLine() async throws -> String {
        while true {
            if let nl = buffer.firstIndex(of: 0x0A) {
                let lineData = buffer[..<nl]
                buffer.removeSubrange(...nl)
                let s = String(data: lineData, encoding: .utf8) ?? String(data: lineData, encoding: .isoLatin1) ?? ""
                return s.trimmingCharacters(in: CharacterSet(charactersIn: "\r"))
            }
            let chunk = try await readAvailable()
            if chunk.isEmpty {
                let rem = String(data: buffer, encoding: .utf8) ?? ""
                buffer.removeAll()
                return rem
            }
            buffer.append(chunk)
        }
    }

    func readUntilTag(_ tag: String) async throws -> String {
        var collected = ""
        while true {
            let line = try await readLine()
            collected += line + "\n"
            if line.hasPrefix("\(tag) OK") || line.hasPrefix("\(tag) NO") || line.hasPrefix("\(tag) BAD") || line.isEmpty {
                return collected
            }
        }
    }

    func close() {
        connection.cancel()
    }
}

// MARK: - IMAP Sync Client (TLS 993)

enum IMAPSync {
    static func syncInbox(account: MailAccount, password: String, limit: Int = 25) async throws -> [MailMessage] {
        let sock = TLSSocket(host: account.imapHost, port: account.imapPort, useTLS: true)
        defer { sock.close() }
        try await sock.connect()
        _ = try await sock.readLine() // server greeting

        let escapedUser = account.username.replacingOccurrences(of: "\"", with: "\\\"")
        let escapedPass = password.replacingOccurrences(of: "\"", with: "\\\"")
        try await sock.send("A1 LOGIN \"\(escapedUser)\" \"\(escapedPass)\"\r\n")
        let loginResp = try await sock.readUntilTag("A1")
        guard loginResp.contains("A1 OK") else {
            throw NSError(domain: "EML42.IMAP", code: 1, userInfo: [NSLocalizedDescriptionKey: L("IMAP login failed. Check email / app password.")])
        }

        try await sock.send("A2 SELECT INBOX\r\n")
        let selectResp = try await sock.readUntilTag("A2")
        guard selectResp.contains("A2 OK") else {
            throw NSError(domain: "EML42.IMAP", code: 2, userInfo: [NSLocalizedDescriptionKey: L("Could not select INBOX.")])
        }

        try await sock.send("A3 UID SEARCH ALL\r\n")
        let searchResp = try await sock.readUntilTag("A3")
        var uids: [UInt32] = []
        for line in searchResp.split(separator: "\n") where line.hasPrefix("* SEARCH") {
            let tokens = line.dropFirst("* SEARCH".count).split(separator: " ")
            uids.append(contentsOf: tokens.compactMap { UInt32($0) })
        }
        let recent = Array(uids.suffix(limit).reversed())
        var fetched: [MailMessage] = []

        for (idx, uid) in recent.enumerated() {
            let tag = "F\(idx + 10)"
            try await sock.send("\(tag) UID FETCH \(uid) (FLAGS BODY.PEEK[])\r\n")
            let resp = try await sock.readUntilTag(tag)
            // Extract raw RFC 5322 message between first "{\d+}\n" and closing ")\n<tag> OK"
            if let openBrace = resp.range(of: "}\n"),
               let endTag = resp.range(of: "\n\(tag) OK", options: .backwards) {
                var raw = String(resp[openBrace.upperBound..<endTag.lowerBound])
                if raw.hasSuffix(")") { raw.removeLast() }
                var msg = EMLCodec.parse(data: Data(raw.utf8), accountId: account.id, mailbox: .inbox, uid: uid)
                msg.isRead = resp.contains("\\Seen")
                msg.isStarred = resp.contains("\\Flagged")
                fetched.append(msg)
            }
        }
        try? await sock.send("A99 LOGOUT\r\n")
        return fetched
    }
}

// MARK: - SMTP Send Client (TLS 465)

enum SMTPSender {
    static func send(message: MailMessage, account: MailAccount, password: String) async throws {
        let sock = TLSSocket(host: account.smtpHost, port: account.smtpPort, useTLS: true)
        defer { sock.close() }
        try await sock.connect()
        _ = try await readSMTPResponse(sock)

        try await sock.send("EHLO eml42.local\r\n")
        _ = try await readSMTPResponse(sock)

        try await sock.send("AUTH LOGIN\r\n")
        _ = try await readSMTPResponse(sock)
        try await sock.send(Data(account.username.utf8).base64EncodedString() + "\r\n")
        _ = try await readSMTPResponse(sock)
        try await sock.send(Data(password.utf8).base64EncodedString() + "\r\n")
        let authResp = try await readSMTPResponse(sock)
        guard authResp.hasPrefix("235") else {
            throw NSError(domain: "EML42.SMTP", code: 1, userInfo: [NSLocalizedDescriptionKey: L("SMTP authentication failed: %@", authResp)])
        }

        try await sock.send("MAIL FROM:<\(account.email)>\r\n")
        _ = try await readSMTPResponse(sock)

        let recipients = (message.to + "," + message.cc)
            .split(separator: ",")
            .map { extractEmail(String($0)) }
            .filter { !$0.isEmpty }
        for rcpt in recipients {
            try await sock.send("RCPT TO:<\(rcpt)>\r\n")
            _ = try await readSMTPResponse(sock)
        }

        try await sock.send("DATA\r\n")
        _ = try await readSMTPResponse(sock)
        var raw = EMLCodec.compose(message)
        raw.append(contentsOf: "\r\n.\r\n".utf8)
        try await sock.send(raw)
        let dataResp = try await readSMTPResponse(sock)
        guard dataResp.hasPrefix("250") else {
            throw NSError(domain: "EML42.SMTP", code: 2, userInfo: [NSLocalizedDescriptionKey: L("SMTP rejected message: %@", dataResp)])
        }
        try? await sock.send("QUIT\r\n")
    }

    private static func readSMTPResponse(_ sock: TLSSocket) async throws -> String {
        var last = ""
        while true {
            let line = try await sock.readLine()
            last = line
            if line.count < 4 || line[line.index(line.startIndex, offsetBy: 3)] != "-" {
                return last
            }
        }
    }

    private static func extractEmail(_ raw: String) -> String {
        if let lt = raw.firstIndex(of: "<"), let gt = raw.firstIndex(of: ">"), lt < gt {
            return String(raw[raw.index(after: lt)..<gt]).trimmingCharacters(in: .whitespaces)
        }
        return raw.trimmingCharacters(in: .whitespacesAndNewlines)
    }
}
