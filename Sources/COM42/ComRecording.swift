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

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        let origin = message.frameInfo.securityOrigin
        guard message.frameInfo.isMainFrame, origin.protocol == "https", origin.host == "com.off42.cc",
              origin.port == 0 || origin.port == 443,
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
