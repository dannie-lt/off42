import Foundation
import WebKit

/// A live WKWebView cannot save blob URLs like a browser tab. Only the trusted
/// call page may append bounded chunks to a new, locally named movie.
final class ComRecording: NSObject, WKScriptMessageHandlerWithReply {
    private var file: FileHandle?
    private var path: URL?
    private var bytes = 0

    private func finish() throws {
        defer { file = nil; path = nil; bytes = 0 }
        try file?.close()
        if bytes == 0, let path { try? FileManager.default.removeItem(at: path) }
    }

    deinit { try? finish() }

    static func isCallPage(_ frame: WKFrameInfo) -> Bool {
        let origin = frame.securityOrigin
        return frame.isMainFrame && origin.protocol == "https" && origin.host == "com.off42.cc" && (origin.port == 0 || origin.port == 443)
    }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        guard Self.isCallPage(message.frameInfo),
              let body = message.body as? [String: String], let action = body["action"] else {
            replyHandler(nil, "Invalid recording origin"); return
        }
        do {
            switch action {
            case "start":
                guard file == nil, let ext = body["format"], ["mp4", "webm"].contains(ext) else {
                    replyHandler(nil, "Invalid recording"); return
                }
                let fm = FileManager.default
                let folder = try fm.url(for: .moviesDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
                    .appendingPathComponent("COM42", isDirectory: true)
                try fm.createDirectory(at: folder, withIntermediateDirectories: true)
                let df = DateFormatter()
                df.locale = Locale(identifier: "en_US_POSIX")
                df.dateFormat = "yyyy-MM-dd HH-mm-ss"
                let url = folder.appendingPathComponent("COM42 \(df.string(from: Date())) \(UUID().uuidString.prefix(8)).\(ext)")
                let fd = open(url.path, O_CREAT | O_EXCL | O_WRONLY | O_NOFOLLOW | O_CLOEXEC, 0o600)
                guard fd >= 0 else { replyHandler(nil, "Cannot create recording"); return }
                path = url
                file = FileHandle(fileDescriptor: fd, closeOnDealloc: true)
                replyHandler(url.lastPathComponent, nil)
            case "write":
                guard let file, let text = body["data"], text.utf8.count <= 360_000,
                      let chunk = Data(base64Encoded: text), bytes + chunk.count <= 8_589_934_592 else {
                    replyHandler(nil, "Invalid recording chunk or size"); return
                }
                try file.write(contentsOf: chunk)
                bytes += chunk.count
                replyHandler(true, nil)
            case "finish":
                let total = bytes
                try finish()
                replyHandler(total, nil)
            default: replyHandler(nil, "Unknown action")
            }
        } catch {
            try? finish()
            replyHandler(nil, error.localizedDescription)
        }
    }
}

/// Files and the text of the chat, saved from the call page into Downloads. A file from another person carries the
/// same mark as a download from a browser, so macOS checks it before it is opened.
final class ComFileSaver: NSObject, WKScriptMessageHandlerWithReply {
    static let limit = 32 * 1024 * 1024

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        guard ComRecording.isCallPage(message.frameInfo), let body = message.body as? [String: String], body["action"] == "save",
              let name = body["name"], let text = body["data"], text.utf8.count <= Self.limit / 3 * 4 + 4,
              let data = Data(base64Encoded: text) else {
            replyHandler(nil, "Invalid file"); return
        }
        do {
            let folder = try FileManager.default.url(for: .downloadsDirectory, in: .userDomainMask, appropriateFor: nil, create: true)
            replyHandler(try Self.save(data, name: name, in: folder).lastPathComponent, nil)
        } catch { replyHandler(nil, error.localizedDescription) }
    }

    /// The name comes from another person: only its last part is used, never a path, a hidden file or an existing one.
    static func save(_ data: Data, name: String, in folder: URL) throws -> URL {
        var clean = String(name.unicodeScalars.map { CharacterSet.controlCharacters.contains($0) || "/:\\".unicodeScalars.contains($0) ? "_" : Character($0) })
            .trimmingCharacters(in: .whitespaces)
        while clean.hasPrefix(".") { clean.removeFirst() }
        if clean.isEmpty { clean = "file" }
        let ext = String((clean as NSString).pathExtension.prefix(16)), base = String((clean as NSString).deletingPathExtension.prefix(80))
        for n in 1...999 {
            var url = folder.appendingPathComponent(n == 1 ? base : "\(base) \(n)")
            if !ext.isEmpty { url.appendPathExtension(ext) }
            do { try data.write(to: url, options: .withoutOverwriting) }
            catch CocoaError.fileWriteFileExists { continue }
            var values = URLResourceValues()
            values.quarantineProperties = [kLSQuarantineAgentNameKey as String: "COM42", kLSQuarantineTypeKey as String: kLSQuarantineTypeInstantMessageAttachment as String]
            try? url.setResourceValues(values)
            return url
        }
        throw CocoaError(.fileWriteFileExists)
    }
}
