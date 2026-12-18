import AppKit
import AVFoundation
import CoreImage
import Foundation
import ImageIO
import UniformTypeIdentifiers
#if OFF42_MAC_IMAGE_CORE
import COff42Image
#endif

// MARK: - Subtitles (Rust img42-core C-ABI with pure-Swift fallback)

struct VideoSubtitleCue: Codable, Equatable {
    let startMs: Int64
    let endMs: Int64
    let text: String
}

struct VideoSubtitleTrack: Codable, Equatable {
    let format: String
    let cues: [VideoSubtitleCue]

    func activeText(atSeconds seconds: Double, offsetSeconds: Double = 0) -> String? {
        let queryMs = Int64(((seconds - offsetSeconds) * 1000.0).rounded())
        guard queryMs >= 0 else { return nil }
        let matches = cues.filter { queryMs >= $0.startMs && queryMs <= $0.endMs }.map(\.text)
        return matches.isEmpty ? nil : matches.joined(separator: "\n")
    }

    func search(_ query: String) -> [VideoSubtitleCue] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return cues }
        return cues.filter { $0.text.localizedCaseInsensitiveContains(q) }
    }
}

enum VideoSubtitleLoader {
    static let extensions: Set<String> = ["srt", "vtt", "ass", "ssa"]

    static func autoDiscover(for videoURL: URL) -> [URL] {
        let dir = videoURL.deletingLastPathComponent()
        let stem = videoURL.deletingPathExtension().lastPathComponent.lowercased()
        let items = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        return items.filter { url in
            extensions.contains(url.pathExtension.lowercased())
                && url.deletingPathExtension().lastPathComponent.lowercased().hasPrefix(stem)
        }.sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    static func load(url: URL) -> VideoSubtitleTrack? {
        guard let data = try? Data(contentsOf: url), !data.isEmpty else { return nil }
        return parse(data: data)
    }

    static func parse(data: Data) -> VideoSubtitleTrack? {
        #if OFF42_MAC_IMAGE_CORE
        if let json = parseViaRust(data: data),
           let track = try? JSONDecoder().decode(VideoSubtitleTrack.self, from: json) {
            return track
        }
        #endif
        return parseSwiftFallback(data: data)
    }

    #if OFF42_MAC_IMAGE_CORE
    private static func parseViaRust(data: Data) -> Data? {
        final class Box { var out: Data? }
        let box = Box()
        let ctx = Unmanaged.passUnretained(box).toOpaque()
        let ok = data.withUnsafeBytes { raw -> Bool in
            guard let ptr = raw.bindMemory(to: UInt8.self).baseAddress else { return false }
            return off42_parse_subtitles(ptr, raw.count, ctx) { context, bytes, len in
                guard let context, let bytes else { return }
                let target = Unmanaged<Box>.fromOpaque(context).takeUnretainedValue()
                target.out = Data(bytes: bytes, count: len)
            }
        }
        return ok ? box.out : nil
    }
    #endif

    private static func parseSwiftFallback(data: Data) -> VideoSubtitleTrack? {
        let text = String(data: data, encoding: .utf8)
            ?? String(data: data, encoding: .windowsCP1251)
            ?? String(data: data, encoding: .utf16)
            ?? String(data: data, encoding: .isoLatin1)
        guard let raw = text else { return nil }
        let norm = raw.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        if norm.contains("[Events]") && norm.contains("Dialogue:") {
            let cues = parseASS(norm)
            return cues.isEmpty ? nil : VideoSubtitleTrack(format: "ass", cues: cues)
        }
        let isVTT = norm.trimmingCharacters(in: .whitespacesAndNewlines).hasPrefix("WEBVTT")
        let cues = parseSRTorVTT(norm)
        return cues.isEmpty ? nil : VideoSubtitleTrack(format: isVTT ? "vtt" : "srt", cues: cues)
    }

    private static func parseTimestamp(_ s: String) -> Int64? {
        guard let token = s.split(whereSeparator: \.isWhitespace).first else { return nil }
        let str = String(token)
        let sep: Character = str.contains(",") ? "," : "."
        let split = str.split(separator: sep, maxSplits: 1)
        let mainParts = split[0].split(separator: ":").compactMap { Int64($0) }
        let h: Int64, m: Int64, sec: Int64
        if mainParts.count == 3 { (h, m, sec) = (mainParts[0], mainParts[1], mainParts[2]) }
        else if mainParts.count == 2 { (h, m, sec) = (0, mainParts[0], mainParts[1]) }
        else { return nil }
        var ms: Int64 = 0
        if split.count == 2 {
            let digits = String(split[1].prefix(while: \.isNumber))
            if digits.count == 1, let v = Int64(digits) { ms = v * 100 }
            else if digits.count == 2, let v = Int64(digits) { ms = v * 10 }
            else if digits.count >= 3, let v = Int64(digits.prefix(3)) { ms = v }
        }
        return h * 3_600_000 + m * 60_000 + sec * 1_000 + ms
    }

    private static func stripTags(_ s: String) -> String {
        var out = ""
        var inAngle = false
        var inBrace = false
        for ch in s {
            if ch == "<" { inAngle = true }
            else if ch == ">" && inAngle { inAngle = false }
            else if ch == "{" { inBrace = true }
            else if ch == "}" && inBrace { inBrace = false }
            else if !inAngle && !inBrace { out.append(ch) }
        }
        return out.trimmingCharacters(in: .whitespacesAndNewlines)
    }

    private static func parseSRTorVTT(_ input: String) -> [VideoSubtitleCue] {
        var cues: [VideoSubtitleCue] = []
        for block in input.components(separatedBy: "\n\n") {
            let lines = block.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
            guard let arrowIdx = lines.firstIndex(where: { $0.contains("-->") }) else { continue }
            let parts = lines[arrowIdx].components(separatedBy: "-->")
            guard parts.count == 2,
                  let start = parseTimestamp(parts[0].trimmingCharacters(in: .whitespaces)),
                  let end = parseTimestamp(parts[1].trimmingCharacters(in: .whitespaces)),
                  end >= start else { continue }
            let body = lines[(arrowIdx + 1)...].map(stripTags).filter { !$0.isEmpty }.joined(separator: "\n")
            if !body.isEmpty { cues.append(VideoSubtitleCue(startMs: start, endMs: end, text: body)) }
        }
        return cues.sorted { $0.startMs < $1.startMs }
    }

    private static func parseASS(_ input: String) -> [VideoSubtitleCue] {
        var cues: [VideoSubtitleCue] = []
        for line in input.split(separator: "\n") {
            let t = line.trimmingCharacters(in: .whitespaces)
            guard t.hasPrefix("Dialogue:") else { continue }
            let rest = String(t.dropFirst("Dialogue:".count))
            let fields = rest.split(separator: ",", maxSplits: 9, omittingEmptySubsequences: false)
            guard fields.count == 10,
                  let start = parseTimestamp(String(fields[1]).trimmingCharacters(in: .whitespaces)),
                  let end = parseTimestamp(String(fields[2]).trimmingCharacters(in: .whitespaces)),
                  end >= start else { continue }
            let text = stripTags(String(fields[9])
                .replacingOccurrences(of: "\\N", with: "\n")
                .replacingOccurrences(of: "\\n", with: "\n")
                .replacingOccurrences(of: "\\h", with: " "))
            if !text.isEmpty { cues.append(VideoSubtitleCue(startMs: start, endMs: end, text: text)) }
        }
        return cues.sorted { $0.startMs < $1.startMs }
    }
}

// MARK: - Non-destructive VideoEditPlan

enum VideoCropPreset: String, CaseIterable {
    case full = "Full"
    case r16x9 = "16:9"
    case r9x16 = "9:16"
    case r1x1 = "1:1"
    case r4x3 = "4:3"

    func normalizedRect(for aspectRatio: CGFloat) -> CGRect {
        guard aspectRatio > 0 else { return CGRect(x: 0, y: 0, width: 1, height: 1) }
        let target: CGFloat
        switch self {
        case .full: return CGRect(x: 0, y: 0, width: 1, height: 1)
        case .r16x9: target = 16.0 / 9.0
        case .r9x16: target = 9.0 / 16.0
        case .r1x1: target = 1.0
        case .r4x3: target = 4.0 / 3.0
        }
        if target < aspectRatio {
            let w = target / aspectRatio
            return CGRect(x: (1.0 - w) / 2.0, y: 0, width: w, height: 1.0)
        } else {
            let h = aspectRatio / target
            return CGRect(x: 0, y: (1.0 - h) / 2.0, width: 1.0, height: h)
        }
    }
}

enum VideoColorFilter: String, CaseIterable {
    case none = "Original"
    case bw = "B&W"
    case warm = "Warm"
    case cinema = "Cinema"
}

enum VideoExportPreset: String, CaseIterable {
    case original = "Original Quality"
    case p1080 = "Messenger (1080p MP4)"
    case p720 = "Compact (720p MP4)"
    case audioM4A = "Audio Only (M4A)"
    case gif = "Animated GIF"

    var fileExtension: String {
        switch self {
        case .audioM4A: return "m4a"
        case .gif: return "gif"
        default: return "mp4"
        }
    }
}

struct VideoEditPlan: Equatable {
    var trimStart: Double = 0
    var trimEnd: Double? = nil
    var cutStart: Double? = nil
    var cutEnd: Double? = nil
    var cropPreset: VideoCropPreset = .full
    var rotationDeg: Int = 0
    var flipH: Bool = false
    var mute: Bool = false
    var volume: Float = 1.0
    var speed: Float = 1.0
    var brightness: Float = 0.0   // -0.5 ... +0.5
    var contrast: Float = 1.0     // 0.5 ... 1.5
    var saturation: Float = 1.0   // 0.0 ... 2.0
    var filter: VideoColorFilter = .none
    var extraClips: [URL] = []
    var exportPreset: VideoExportPreset = .original

    var hasMiddleCut: Bool {
        guard let a = cutStart, let b = cutEnd else { return false }
        return b > a + 0.2
    }

    var canStreamCopy: Bool {
        cropPreset == .full
            && !hasMiddleCut
            && !flipH
            && (mute || abs(volume - 1.0) < 0.01)
            && abs(speed - 1.0) < 0.01
            && abs(brightness) < 0.01
            && abs(contrast - 1.0) < 0.01
            && abs(saturation - 1.0) < 0.01
            && filter == .none
            && extraClips.isEmpty
            && exportPreset == .original
    }

    var isModified: Bool {
        trimStart > 0.05 || trimEnd != nil || hasMiddleCut || cropPreset != .full || rotationDeg != 0
            || flipH || mute || abs(volume - 1.0) >= 0.01 || abs(speed - 1.0) >= 0.01
            || abs(brightness) >= 0.01 || abs(contrast - 1.0) >= 0.01 || abs(saturation - 1.0) >= 0.01
            || filter != .none || !extraClips.isEmpty || exportPreset != .original
    }
}

// MARK: - Media Tooling & Export (FFmpeg fast-path + Native AVFoundation)

enum VideoTools {
    static let ffmpegPath: String? = [
        "/opt/homebrew/bin/ffmpeg",
        "/usr/local/bin/ffmpeg",
        "/usr/bin/ffmpeg"
    ].first { FileManager.default.isExecutableFile(atPath: $0) }

    /// Extensions natively supported by AVFoundation without remuxing.
    static let nativeExtensions: Set<String> = ["mp4", "mov", "m4v", "3gp", "3g2"]
    /// Extended container formats handled via FFmpeg remux/transcode when available.
    static let extendedExtensions: Set<String> = ["mkv", "webm", "avi", "ts", "m2ts", "flv", "wmv", "ogv"]
    static let allExtensions: Set<String> = nativeExtensions.union(extendedExtensions)

    /// Prepares a non-native container (e.g. MKV/WebM/AVI) for AVPlayer playback via fast FFmpeg remux (or transcode).
    static func preparePlayableURL(for source: URL) async throws -> (url: URL, temporary: Bool) {
        if nativeExtensions.contains(source.pathExtension.lowercased()) {
            return (source, false)
        }
        guard let ffmpeg = ffmpegPath else {
            throw NSError(domain: "IMG42.Video", code: 1, userInfo: [
                NSLocalizedDescriptionKey: "Playing .\(source.pathExtension) requires FFmpeg (install via Homebrew: brew install ffmpeg)."
            ])
        }
        let temp = FileManager.default.temporaryDirectory
            .appendingPathComponent("img42-play-\(UUID().uuidString).mp4")
        // Try instant stream-copy remux first (takes < 1s for H.264/HEVC inside MKV).
        let remux = runProcess(ffmpeg, args: ["-y", "-i", source.path, "-c:v", "copy", "-c:a", "aac", "-movflags", "+faststart", temp.path])
        if remux.code == 0, FileManager.default.fileExists(atPath: temp.path) {
            return (temp, true)
        }
        // Fallback: fast hardware VideoToolbox transcode.
        let transcode = runProcess(ffmpeg, args: ["-y", "-i", source.path, "-c:v", "h264_videotoolbox", "-b:v", "6000k", "-c:a", "aac", "-movflags", "+faststart", temp.path])
        guard transcode.code == 0, FileManager.default.fileExists(atPath: temp.path) else {
            throw NSError(domain: "IMG42.Video", code: 2, userInfo: [
                NSLocalizedDescriptionKey: "Could not decode \(source.lastPathComponent)."
            ])
        }
        return (temp, true)
    }

    static func runProcess(_ executable: String, args: [String]) -> (code: Int32, stderr: String) {
        let p = Process()
        p.executableURL = URL(fileURLWithPath: executable)
        let finalArgs = executable.hasSuffix("ffmpeg") ? ["-nostdin", "-loglevel", "error"] + args : args
        p.arguments = finalArgs
        p.standardInput = FileHandle.nullDevice
        let err = Pipe()
        p.standardError = err
        p.standardOutput = FileHandle.nullDevice
        do {
            try p.run()
            let errData = err.fileHandleForReading.readDataToEndOfFile()
            p.waitUntilExit()
            let errText = String(data: errData, encoding: .utf8) ?? ""
            return (p.terminationStatus, errText)
        } catch {
            return (-1, error.localizedDescription)
        }
    }

    /// Captures a full-resolution CGImage from `asset` at `seconds`, optionally cropping to normalized `zoomCrop`.
    static func captureFrame(asset: AVAsset, at seconds: Double, zoomCrop: CGRect? = nil) throws -> CGImage {
        let gen = AVAssetImageGenerator(asset: asset)
        gen.appliesPreferredTrackTransform = true
        gen.requestedTimeToleranceBefore = CMTime(seconds: 0.05, preferredTimescale: 600)
        gen.requestedTimeToleranceAfter = CMTime(seconds: 0.05, preferredTimescale: 600)
        let cm = CMTime(seconds: max(0, seconds), preferredTimescale: 600)
        let cg = try gen.copyCGImage(at: cm, actualTime: nil)
        guard let z = zoomCrop, z.width < 0.999 || z.height < 0.999 else { return cg }
        let px = CGRect(
            x: max(0, min(CGFloat(cg.width - 1), z.origin.x * CGFloat(cg.width))),
            y: max(0, min(CGFloat(cg.height - 1), z.origin.y * CGFloat(cg.height))),
            width: max(1, z.width * CGFloat(cg.width)),
            height: max(1, z.height * CGFloat(cg.height))
        ).integral
        return cg.cropping(to: px) ?? cg
    }

    /// Saves a captured CGImage to a temporary PNG file so it can be opened directly in IMG42.
    static func saveCGImageToTempPNG(_ image: CGImage, stem: String) -> URL? {
        let safeStem = stem.replacingOccurrences(of: "/", with: "-")
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("\(safeStem)-frame-\(Int(Date().timeIntervalSince1970)).png")
        return saveCGImage(image, to: url, type: .png) ? url : nil
    }

    static func saveCGImage(_ image: CGImage, to url: URL, type: UTType) -> Bool {
        guard let dest = CGImageDestinationCreateWithURL(url as CFURL, type.identifier as CFString, 1, nil) else {
            return false
        }
        CGImageDestinationAddImage(dest, image, nil)
        return CGImageDestinationFinalize(dest)
    }

    /// Perceptual (logarithmic-feel) volume mapping: uniform loudness steps across 0...1.
    static func perceptualGain(fromSlider slider: Double) -> Float {
        let s = max(0, min(1, slider))
        return Float(pow(s, 2.2))
    }

    static func sliderValue(fromGain gain: Float) -> Double {
        let g = max(0, min(1, Double(gain)))
        return pow(g, 1.0 / 2.2)
    }

    static func formatTime(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "00:00" }
        let total = Int(seconds.rounded(.down))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 { return String(format: "%d:%02d:%02d", h, m, s) }
        return String(format: "%02d:%02d", m, s)
    }

    /// Exports edited video (Trim, Cut middle, Crop, Rotate/Flip, Merge, Mute/Volume, Speed, Color, Preset).
    static func export(source: URL, duration: Double, naturalSize: CGSize, plan: VideoEditPlan, to destination: URL) async throws {
        try? FileManager.default.removeItem(at: destination)
        if let ffmpeg = ffmpegPath {
            try exportWithFFmpeg(ffmpeg: ffmpeg, source: source, duration: duration, naturalSize: naturalSize, plan: plan, to: destination)
            return
        }
        try await exportWithAVFoundation(source: source, duration: duration, plan: plan, to: destination)
    }

    private static func exportWithFFmpeg(ffmpeg: String, source: URL, duration: Double, naturalSize: CGSize, plan: VideoEditPlan, to destination: URL) throws {
        let start = max(0, plan.trimStart)
        let end = min(duration, plan.trimEnd ?? duration)
        let clipLen = max(0.2, end - start)

        // 1. Audio-only M4A extraction
        if plan.exportPreset == .audioM4A {
            let res = runProcess(ffmpeg, args: [
                "-y", "-ss", String(format: "%.3f", start), "-t", String(format: "%.3f", clipLen),
                "-i", source.path, "-vn", "-c:a", "aac", "-b:a", "192k", destination.path
            ])
            guard res.code == 0 else { throw NSError(domain: "IMG42.Video", code: 3, userInfo: [NSLocalizedDescriptionKey: "Audio export failed."]) }
            return
        }

        // 2. Animated GIF export
        if plan.exportPreset == .gif {
            let gifLen = min(clipLen, 20.0)
            let vf = "fps=15,scale=640:-1:flags=lanczos,split[s0][s1];[s0]palettegen[p];[s1][p]paletteuse"
            let res = runProcess(ffmpeg, args: [
                "-y", "-ss", String(format: "%.3f", start), "-t", String(format: "%.3f", gifLen),
                "-i", source.path, "-vf", vf, destination.path
            ])
            guard res.code == 0 else { throw NSError(domain: "IMG42.Video", code: 4, userInfo: [NSLocalizedDescriptionKey: "GIF export failed."]) }
            return
        }

        // 3. Multi-clip Merge
        if !plan.extraClips.isEmpty {
            let allClips = [source] + plan.extraClips
            let listFile = FileManager.default.temporaryDirectory.appendingPathComponent("img42-concat-\(UUID().uuidString).txt")
            let body = allClips.map { "file '\($0.path.replacingOccurrences(of: "'", with: "'\\''"))'" }.joined(separator: "\n")
            try body.write(to: listFile, atomically: true, encoding: .utf8)
            defer { try? FileManager.default.removeItem(at: listFile) }
            // Try fast stream copy concat first when no filters/edits are requested.
            let canFastMerge = plan.cropPreset == .full && !plan.hasMiddleCut && !plan.flipH && plan.rotationDeg == 0
                && !plan.mute && abs(plan.volume - 1.0) < 0.01 && abs(plan.speed - 1.0) < 0.01
                && abs(plan.brightness) < 0.01 && abs(plan.contrast - 1.0) < 0.01 && abs(plan.saturation - 1.0) < 0.01
                && plan.filter == .none && plan.exportPreset == .original
                && plan.trimStart < 0.05 && plan.trimEnd == nil
            if canFastMerge {
                let fast = runProcess(ffmpeg, args: ["-y", "-f", "concat", "-safe", "0", "-i", listFile.path, "-c", "copy", "-movflags", "+faststart", destination.path])
                if fast.code == 0 { return }
            }
            // Fallback: normalize all clips to 1080p H.264/AAC via filter_complex concat.
            var args = ["-y"]
            for url in allClips { args += ["-i", url.path] }
            let n = allClips.count
            var filterParts: [String] = []
            var concatInputs = ""
            for i in 0..<n {
                filterParts.append("[\(i):v]scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=30[v\(i)]")
                filterParts.append("[\(i):a]aformat=sample_rates=48000:channel_layouts=stereo[a\(i)]")
                concatInputs += "[v\(i)][a\(i)]"
            }
            filterParts.append("\(concatInputs)concat=n=\(n):v=1:a=1[outv][outa]")
            args += ["-filter_complex", filterParts.joined(separator: ";"), "-map", "[outv]", "-map", "[outa]", "-c:v", "h264_videotoolbox", "-b:v", "6000k", "-c:a", "aac", "-movflags", "+faststart", destination.path]
            let res = runProcess(ffmpeg, args: args)
            guard res.code == 0 else {
                // Retry video-only concat in case one clip has no audio track.
                var vArgs = ["-y"]
                for url in allClips { vArgs += ["-i", url.path] }
                var vParts: [String] = []
                var vConcat = ""
                for i in 0..<n {
                    vParts.append("[\(i):v]scale=1920:1080:force_original_aspect_ratio=decrease,pad=1920:1080:(ow-iw)/2:(oh-ih)/2,setsar=1,fps=30[v\(i)]")
                    vConcat += "[v\(i)]"
                }
                vParts.append("\(vConcat)concat=n=\(n):v=1:a=0[outv]")
                vArgs += ["-filter_complex", vParts.joined(separator: ";"), "-map", "[outv]", "-c:v", "h264_videotoolbox", "-b:v", "6000k", "-movflags", "+faststart", destination.path]
                let vRes = runProcess(ffmpeg, args: vArgs)
                guard vRes.code == 0 else { throw NSError(domain: "IMG42.Video", code: 5, userInfo: [NSLocalizedDescriptionKey: "Merging clips failed."]) }
                return
            }
            return
        }

        // 4. Instant lossless stream copy (Trim / Mute / 90-degree rotation)
        if plan.canStreamCopy {
            var args = ["-y", "-ss", String(format: "%.3f", start), "-t", String(format: "%.3f", clipLen), "-i", source.path, "-c:v", "copy"]
            if plan.mute { args += ["-an"] } else { args += ["-c:a", "copy"] }
            if plan.rotationDeg != 0 {
                args += ["-metadata:s:v:0", "rotate=\(plan.rotationDeg)"]
            }
            args += ["-movflags", "+faststart", destination.path]
            let res = runProcess(ffmpeg, args: args)
            if res.code == 0 { return }
        }

        // 5. Full GPU re-encode pipeline (Crop, Flip, Rotate, Speed, Color, Cut Middle, 1080p/720p)
        var vf: [String] = []
        if plan.cropPreset != .full, naturalSize.width > 0, naturalSize.height > 0 {
            let r = plan.cropPreset.normalizedRect(for: naturalSize.width / naturalSize.height)
            let cw = max(2, Int(r.width * naturalSize.width) & ~1)
            let ch = max(2, Int(r.height * naturalSize.height) & ~1)
            let cx = max(0, Int(r.origin.x * naturalSize.width) & ~1)
            let cy = max(0, Int(r.origin.y * naturalSize.height) & ~1)
            vf.append("crop=\(cw):\(ch):\(cx):\(cy)")
        }
        switch plan.rotationDeg {
        case 90: vf.append("transpose=1")
        case 180: vf.append("transpose=1,transpose=1")
        case 270: vf.append("transpose=2")
        default: break
        }
        if plan.flipH { vf.append("hflip") }
        if abs(plan.brightness) >= 0.01 || abs(plan.contrast - 1.0) >= 0.01 || abs(plan.saturation - 1.0) >= 0.01 {
            vf.append(String(format: "eq=brightness=%.2f:contrast=%.2f:saturation=%.2f", plan.brightness, plan.contrast, plan.saturation))
        }
        switch plan.filter {
        case .bw: vf.append("hue=s=0")
        case .warm: vf.append("colorbalance=rs=0.08:bs=-0.08")
        case .cinema: vf.append("eq=contrast=1.12:saturation=0.88")
        case .none: break
        }
        if abs(plan.speed - 1.0) >= 0.01 {
            vf.append(String(format: "setpts=%.4f*PTS", 1.0 / Double(plan.speed)))
        }
        if plan.exportPreset == .p1080 { vf.append("scale=-2:'min(1080,ih)'") }
        else if plan.exportPreset == .p720 { vf.append("scale=-2:'min(720,ih)'") }

        var af: [String] = []
        if !plan.mute {
            if abs(plan.volume - 1.0) >= 0.01 { af.append(String(format: "volume=%.2f", plan.volume)) }
            if abs(plan.speed - 1.0) >= 0.01 {
                var rem = Double(plan.speed)
                while rem > 2.0 { af.append("atempo=2.0"); rem /= 2.0 }
                while rem < 0.5 { af.append("atempo=0.5"); rem /= 0.5 }
                af.append(String(format: "atempo=%.3f", rem))
            }
        }

        // 5a. Middle-cut removal via filter_complex trim + concat
        if plan.hasMiddleCut, let rawA = plan.cutStart, let rawB = plan.cutEnd {
            let cutA = max(start + 0.1, min(end - 0.2, rawA))
            let cutB = max(cutA + 0.1, min(end - 0.1, rawB))
            let vfChain = vf.isEmpty ? "" : "," + vf.joined(separator: ",")
            let afChain = af.isEmpty ? "" : "," + af.joined(separator: ",")
            let bitrate = plan.exportPreset == .p720 ? "2500k" : "6000k"
            if !plan.mute {
                let fc = String(format:
                    "[0:v]trim=start=%.3f:end=%.3f,setpts=PTS-STARTPTS[v0];" +
                    "[0:v]trim=start=%.3f:end=%.3f,setpts=PTS-STARTPTS[v1];" +
                    "[0:a]atrim=start=%.3f:end=%.3f,asetpts=PTS-STARTPTS[a0];" +
                    "[0:a]atrim=start=%.3f:end=%.3f,asetpts=PTS-STARTPTS[a1];" +
                    "[v0][a0][v1][a1]concat=n=2:v=1:a=1[cv][ca];" +
                    "[cv]null%@[outv];[ca]anull%@[outa]",
                    start, cutA, cutB, end, start, cutA, cutB, end, vfChain, afChain)
                let res = runProcess(ffmpeg, args: [
                    "-y", "-i", source.path, "-filter_complex", fc,
                    "-map", "[outv]", "-map", "[outa]",
                    "-c:v", "h264_videotoolbox", "-b:v", bitrate,
                    "-c:a", "aac", "-b:a", "192k", "-movflags", "+faststart", destination.path
                ])
                if res.code == 0 { return }
            }
            // Video-only middle-cut (either muted or source has no audio track)
            let fcVideo = String(format:
                "[0:v]trim=start=%.3f:end=%.3f,setpts=PTS-STARTPTS[v0];" +
                "[0:v]trim=start=%.3f:end=%.3f,setpts=PTS-STARTPTS[v1];" +
                "[v0][v1]concat=n=2:v=1:a=0[cv];[cv]null%@[outv]",
                start, cutA, cutB, end, vfChain)
            let resV = runProcess(ffmpeg, args: [
                "-y", "-i", source.path, "-filter_complex", fcVideo,
                "-map", "[outv]", "-an",
                "-c:v", "h264_videotoolbox", "-b:v", bitrate,
                "-movflags", "+faststart", destination.path
            ])
            guard resV.code == 0 else {
                throw NSError(domain: "IMG42.Video", code: 6, userInfo: [NSLocalizedDescriptionKey: "Middle-cut export failed: \(resV.stderr.suffix(200))"])
            }
            return
        }

        var args = ["-y", "-ss", String(format: "%.3f", start), "-t", String(format: "%.3f", clipLen), "-i", source.path]
        if !vf.isEmpty { args += ["-vf", vf.joined(separator: ",")] }
        args += ["-c:v", "h264_videotoolbox", "-b:v", plan.exportPreset == .p720 ? "2500k" : "6000k"]
        if plan.mute {
            args += ["-an"]
        } else if !af.isEmpty {
            args += ["-af", af.joined(separator: ","), "-c:a", "aac", "-b:a", "192k"]
        } else {
            args += ["-c:a", "copy"]
        }
        args += ["-movflags", "+faststart", destination.path]
        let res = runProcess(ffmpeg, args: args)
        guard res.code == 0 else {
            throw NSError(domain: "IMG42.Video", code: 6, userInfo: [NSLocalizedDescriptionKey: "Video export failed: \(res.stderr.suffix(200))"])
        }
    }

    private static func exportWithAVFoundation(source: URL, duration: Double, plan: VideoEditPlan, to destination: URL) async throws {
        let asset = AVURLAsset(url: source)
        let comp = AVMutableComposition()
        let start = CMTime(seconds: max(0, plan.trimStart), preferredTimescale: 600)
        let end = CMTime(seconds: min(duration, plan.trimEnd ?? duration), preferredTimescale: 600)
        let range = CMTimeRange(start: start, end: end)
        try await comp.insertTimeRange(range, of: asset, at: .zero)
        if plan.mute {
            for t in comp.tracks(withMediaType: .audio) { comp.removeTrack(t) }
        }
        for extra in plan.extraClips {
            let ea = AVURLAsset(url: extra)
            let d = try await ea.load(.duration)
            try await comp.insertTimeRange(CMTimeRange(start: .zero, duration: d), of: ea, at: comp.duration)
        }
        let preset: String
        switch plan.exportPreset {
        case .audioM4A: preset = AVAssetExportPresetAppleM4A
        case .p720: preset = AVAssetExportPreset1280x720
        case .p1080: preset = AVAssetExportPreset1920x1080
        default: preset = AVAssetExportPresetPassthrough
        }
        guard let session = AVAssetExportSession(asset: comp, presetName: preset) else {
            throw NSError(domain: "IMG42.Video", code: 7, userInfo: [NSLocalizedDescriptionKey: "Cannot create AVAssetExportSession."])
        }
        session.outputURL = destination
        session.outputFileType = plan.exportPreset == .audioM4A ? .m4a : .mp4
        session.shouldOptimizeForNetworkUse = true
        await session.export()
        if session.status != .completed {
            throw session.error ?? NSError(domain: "IMG42.Video", code: 8, userInfo: [NSLocalizedDescriptionKey: "Export failed."])
        }
    }
}

// MARK: - Video Engine Self-Test

enum VideoSelfTest {
    static func run() -> Int32 {
        var passed = 0
        var failed = 0
        func check(_ cond: Bool, _ msg: String) {
            if cond { passed += 1; print("PASS IMG video: \(msg)") }
            else { failed += 1; print("FAIL IMG video: \(msg)") }
        }

        // 1. Subtitle parsing (SRT + VTT + ASS + search + offset)
        let srt = "1\n00:00:01,000 --> 00:00:03,500\nПривет, <i>мир</i>!\n\n2\n00:00:04,000 --> 00:00:06,000\nSecond line\n"
        let track = VideoSubtitleLoader.parse(data: Data(srt.utf8))
        check(track?.cues.count == 2, "SRT parsed 2 cues")
        check(track?.activeText(atSeconds: 2.0) == "Привет, мир!", "SRT active cue strips HTML tags")
        check(track?.activeText(atSeconds: 2.0, offsetSeconds: 1.5) == nil, "Subtitle offset shifts active window")
        check(track?.search("second").count == 1, "Subtitle search finds matching cue")

        let vtt = "WEBVTT\n\n00:01.000 --> 00:02.500\nHello VTT\n"
        check(VideoSubtitleLoader.parse(data: Data(vtt.utf8))?.format == "vtt", "WebVTT format recognized")

        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\b1}Line1\\NLine2\n"
        check(VideoSubtitleLoader.parse(data: Data(ass.utf8))?.cues.first?.text == "Line1\nLine2", "ASS dialogue parsed with line break")

        // 2. VideoEditPlan stream-copy detection
        var plan = VideoEditPlan()
        plan.trimStart = 1.0
        plan.trimEnd = 5.0
        plan.mute = true
        check(plan.canStreamCopy, "Trim + Mute qualifies for fast stream copy")
        plan.cropPreset = .r1x1
        check(!plan.canStreamCopy, "Crop switches to GPU re-encode")

        // 3. End-to-end synthetic video capture & export (when ffmpeg is installed)
        if let ffmpeg = VideoTools.ffmpegPath {
            let tmpDir = FileManager.default.temporaryDirectory.appendingPathComponent("img42-video-selftest-\(UUID().uuidString)")
            try? FileManager.default.createDirectory(at: tmpDir, withIntermediateDirectories: true)
            defer { try? FileManager.default.removeItem(at: tmpDir) }

            let clipA = tmpDir.appendingPathComponent("clipA.mp4")
            let gen = VideoTools.runProcess(ffmpeg, args: [
                "-y", "-f", "lavfi", "-i", "testsrc=duration=2:size=320x240:rate=25",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=2",
                "-c:v", "h264_videotoolbox", "-b:v", "1000k", "-c:a", "aac", "-shortest", clipA.path
            ])
            check(gen.code == 0 && FileManager.default.fileExists(atPath: clipA.path), "Generated synthetic test clip")

            if gen.code == 0 {
                let asset = AVURLAsset(url: clipA)
                let fullFrame = try? VideoTools.captureFrame(asset: asset, at: 0.5)
                check(fullFrame?.width == 320 && fullFrame?.height == 240, "Full frame capture returns 320x240")
                let zoomedFrame = try? VideoTools.captureFrame(asset: asset, at: 0.5, zoomCrop: CGRect(x: 0.25, y: 0.25, width: 0.5, height: 0.5))
                check(zoomedFrame?.width == 160 && zoomedFrame?.height == 120, "Zoomed frame capture crops visible region (160x120)")

                let sema = DispatchSemaphore(value: 0)
                var trimOK = false, editOK = false, cutOK = false, mergeOK = false
                Task {
                    let outTrim = tmpDir.appendingPathComponent("trim.mp4")
                    var pTrim = VideoEditPlan(); pTrim.trimStart = 0.2; pTrim.trimEnd = 1.4
                    if (try? await VideoTools.export(source: clipA, duration: 2.0, naturalSize: CGSize(width: 320, height: 240), plan: pTrim, to: outTrim)) != nil {
                        trimOK = FileManager.default.fileExists(atPath: outTrim.path)
                    }

                    let outEdit = tmpDir.appendingPathComponent("edit.mp4")
                    var pEdit = VideoEditPlan(); pEdit.cropPreset = .r1x1; pEdit.rotationDeg = 90; pEdit.filter = .bw
                    if (try? await VideoTools.export(source: clipA, duration: 2.0, naturalSize: CGSize(width: 320, height: 240), plan: pEdit, to: outEdit)) != nil {
                        editOK = FileManager.default.fileExists(atPath: outEdit.path)
                    }

                    let outCut = tmpDir.appendingPathComponent("cut.mp4")
                    var pCut = VideoEditPlan(); pCut.cutStart = 0.5; pCut.cutEnd = 1.2
                    if (try? await VideoTools.export(source: clipA, duration: 2.0, naturalSize: CGSize(width: 320, height: 240), plan: pCut, to: outCut)) != nil {
                        cutOK = FileManager.default.fileExists(atPath: outCut.path)
                    }

                    let outMerge = tmpDir.appendingPathComponent("merge.mp4")
                    var pMerge = VideoEditPlan(); pMerge.extraClips = [clipA]
                    if (try? await VideoTools.export(source: clipA, duration: 2.0, naturalSize: CGSize(width: 320, height: 240), plan: pMerge, to: outMerge)) != nil {
                        mergeOK = FileManager.default.fileExists(atPath: outMerge.path)
                    }
                    sema.signal()
                }
                sema.wait()
                check(trimOK, "Fast stream-copy trim export succeeds")
                check(editOK, "Crop + Rotate + B&W GPU export succeeds")
                check(cutOK, "Middle-cut removal export succeeds")
                check(mergeOK, "Multi-clip merge export succeeds")
            }
        }
        print("IMG video self-test: \(passed)/\(passed + failed) passed")
        return failed == 0 ? 0 : 1
    }
}
