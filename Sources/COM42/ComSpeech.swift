import AppKit
import CryptoKit
import CTranscribe
import WebKit

/// Speech to text on this Mac, by the open model Qwen3-ASR 1.7B through transcribe.cpp. The model is fetched once, when
/// the user asks for it. The sound of the call never leaves the computer.
final class ComSpeech: NSObject, URLSessionDownloadDelegate {
    static let shared = ComSpeech()

    struct Model {
        var url = URL(string: "https://huggingface.co/handy-computer/Qwen3-ASR-1.7B-gguf/resolve/0e0a596e3959c3f3f2ab7d443a5b6f0f4a4bba6f/Qwen3-ASR-1.7B-Q5_K_M.gguf")!
        var bytes: Int64 = 1_517_290_464
        var sha256 = "034c557fe92ff8fcd9a9c041cbdaad347be0a86a58d3a348f63cf3f0180879d0"
    }
    static let model = Model()
    /// 30 s of 16 kHz sound. The page cuts speech into shorter pieces.
    static let maxSamples = 16_000 * 30

    enum Failure: String, Error { case space, network, damaged, engine, missing, cancelled }

    /// Overridden by the self-test.
    var folder = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask)[0].appendingPathComponent("OFF42/Speech", isDirectory: true)
    var file: URL { folder.appendingPathComponent("Qwen3-ASR-1.7B-Q5_K_M.gguf") }
    var installed: Bool { (try? file.resourceValues(forKeys: [.fileSizeKey]).fileSize).map { Int64($0 ?? 0) == Self.model.bytes } ?? false }

    // MARK: Fetching (main thread)

    private var task: URLSessionDownloadTask?
    private var checking = false
    private var resume: Data?
    private(set) var received: Int64 = 0
    private(set) var failure: Failure?
    private lazy var session = URLSession(configuration: .ephemeral, delegate: self, delegateQueue: .main)

    var status: [String: Any] {
        var s: [String: Any] = ["installed": installed, "loading": task != nil || checking, "received": received, "total": Self.model.bytes]
        if let failure { s["error"] = failure.rawValue }
        return s
    }

    func fetch() {
        guard task == nil, !checking, !installed else { return }
        failure = nil
        do { try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true) } catch { failure = .space; return }
        // The file is downloaded elsewhere and moved here; leave room for the rest of the system too.
        let free = (try? folder.resourceValues(forKeys: [.volumeAvailableCapacityForImportantUsageKey]).volumeAvailableCapacityForImportantUsage) ?? 0
        if free > 0, free < Self.model.bytes + 1_000_000_000 { failure = .space; return }
        let next = resume.map { session.downloadTask(withResumeData: $0) } ?? session.downloadTask(with: Self.model.url)
        resume = nil; task = next
        next.resume()
    }

    func cancelFetch() {
        let old = task; task = nil
        old?.cancel { data in DispatchQueue.main.async { self.resume = data } }
    }

    func remove() { stop(); cancelFetch(); resume = nil; received = 0; try? FileManager.default.removeItem(at: file) }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didWriteData: Int64, totalBytesWritten: Int64, totalBytesExpectedToWrite: Int64) {
        if downloadTask == task { received = totalBytesWritten }
    }

    func urlSession(_ session: URLSession, downloadTask: URLSessionDownloadTask, didFinishDownloadingTo location: URL) {
        guard downloadTask == task else { return }
        guard (downloadTask.response as? HTTPURLResponse).map({ (200..<300).contains($0.statusCode) }) ?? false else { failure = .network; return }
        // The temporary file disappears when this call returns.
        let part = folder.appendingPathComponent("part-\(UUID().uuidString)")
        do { try FileManager.default.moveItem(at: location, to: part) } catch { failure = .space; return }
        checking = true
        DispatchQueue.global(qos: .userInitiated).async {
            let good = Self.matches(part, sha256: Self.model.sha256)
            DispatchQueue.main.async {
                self.checking = false
                if good, (try? FileManager.default.moveItem(at: part, to: self.file)) != nil { return }
                try? FileManager.default.removeItem(at: part)
                self.failure = .damaged
            }
        }
    }

    func urlSession(_ session: URLSession, task done: URLSessionTask, didCompleteWithError error: Error?) {
        guard done == task else { return }
        task = nil
        if let error { resume = (error as NSError).userInfo[NSURLSessionDownloadTaskResumeData] as? Data; failure = .network }
    }

    static func matches(_ file: URL, sha256: String) -> Bool {
        guard let handle = try? FileHandle(forReadingFrom: file) else { return false }
        defer { try? handle.close() }
        var hash = SHA256()
        while autoreleasepool(invoking: {
            guard let part = try? handle.read(upToCount: 4 << 20), !part.isEmpty else { return false }
            hash.update(data: part); return true
        }) {}
        return hash.finalize().map { String(format: "%02x", $0) }.joined() == sha256
    }

    // MARK: Recognition (its own queue: one piece at a time)

    private let queue = DispatchQueue(label: "com42.speech", qos: .utility)
    private var engine: OpaquePointer?, recognizer: OpaquePointer?
    private let cancelled = UnsafeMutablePointer<Bool>.allocate(capacity: 1)

    override init() { cancelled.initialize(to: false); super.init() }

    private func load() throws {
        if recognizer != nil { return }
        guard installed else { throw Failure.missing }
        transcribe_log_set({ _, _, _ in }, nil)
        var how = transcribe_model_load_params(); transcribe_model_load_params_init(&how)
        guard transcribe_model_load_file(file.path, &how, &engine) == TRANSCRIBE_OK, let engine else { unload(); throw Failure.engine }
        var params = transcribe_session_params(); transcribe_session_params_init(&params)
        guard transcribe_session_init(engine, &params, &recognizer) == TRANSCRIBE_OK, recognizer != nil else { unload(); throw Failure.engine }
        transcribe_set_abort_callback(recognizer, { $0?.assumingMemoryBound(to: Bool.self).pointee ?? false }, cancelled)
    }

    private func unload() {
        if let recognizer { transcribe_session_free(recognizer) }
        if let engine { transcribe_model_free(engine) }
        recognizer = nil; engine = nil
    }

    func start(_ done: @escaping (Failure?) -> Void) {
        cancelled.pointee = false
        queue.async {
            var failed: Failure?
            do { try self.load() } catch { failed = error as? Failure ?? .engine }
            DispatchQueue.main.async { done(failed) }
        }
    }

    /// 16-bit little-endian mono sound at 16 kHz.
    func recognize(_ pcm: Data, _ done: @escaping (Result<String, Failure>) -> Void) {
        let sound = pcm.withUnsafeBytes { raw in (0..<raw.count / 2).map { Float(Int16(littleEndian: raw.loadUnaligned(fromByteOffset: $0 * 2, as: Int16.self))) / 32768 } }
        queue.async {
            var result: Result<String, Failure>
            if self.cancelled.pointee { result = .failure(.cancelled) } else {
                do {
                    try self.load()
                    var how = transcribe_run_params(); transcribe_run_params_init(&how)
                    let ok = transcribe_run(self.recognizer, sound, Int32(sound.count), &how) == TRANSCRIBE_OK
                    result = ok ? .success(String(cString: transcribe_full_text(self.recognizer)).trimmingCharacters(in: .whitespacesAndNewlines)) : .failure(.engine)
                } catch { result = .failure(error as? Failure ?? .engine) }
            }
            DispatchQueue.main.async { done(result) }
        }
    }

    /// Gives the memory back.
    func stop() { cancelled.pointee = true; queue.async { self.unload() } }
    /// Metal insists that the model is freed before the process ends.
    func quit() { cancelled.pointee = true; queue.sync { self.unload() } }
}

/// The call page hears every participant separately, so it knows who speaks. It sends pieces of speech here and gets text.
final class ComSpeechBridge: NSObject, WKScriptMessageHandlerWithReply {
    deinit { ComSpeech.shared.stop() }

    func userContentController(_ controller: WKUserContentController, didReceive message: WKScriptMessage,
                               replyHandler: @escaping (Any?, String?) -> Void) {
        guard ComRecording.isCallPage(message.frameInfo), let body = message.body as? [String: String], let action = body["action"] else {
            replyHandler(nil, "Invalid origin"); return
        }
        let speech = ComSpeech.shared
        switch action {
        case "status": replyHandler(speech.status, nil)
        case "fetch": speech.fetch(); replyHandler(speech.status, nil)
        case "cancel": speech.cancelFetch(); replyHandler(speech.status, nil)
        case "remove": speech.remove(); replyHandler(speech.status, nil)
        case "start": speech.start { $0 == nil ? replyHandler(true, nil) : replyHandler(nil, $0!.rawValue) }
        case "stop": speech.stop(); replyHandler(true, nil)
        case "text":
            guard let text = body["data"], text.utf8.count <= ComSpeech.maxSamples * 2 / 3 * 4 + 4, let pcm = Data(base64Encoded: text), pcm.count >= 2 else {
                replyHandler(nil, "Invalid sound"); return
            }
            speech.recognize(pcm) { result in
                switch result { case .success(let words): replyHandler(words, nil); case .failure(let why): replyHandler(nil, why.rawValue) }
            }
        default: replyHandler(nil, "Unknown action")
        }
    }
}
