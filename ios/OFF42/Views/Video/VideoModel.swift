import AVFoundation
import CoreGraphics
import Foundation
import UIKit
import UniformTypeIdentifiers

// IMG42's video player on iPhone and iPad: the model parts ported from the Mac (Sources/IMG42/VideoEngine.swift and
// VideoWindowController.swift) — subtitles, the non-destructive edit plan and its presets, per-file resume. The Mac
// plays other containers through FFmpeg; iOS has no FFmpeg, so only AVFoundation's own formats play here and the
// rest open with a message.

// MARK: - Formats

enum VideoFormats {
    /// Played by AVFoundation (as on the Mac without remuxing).
    static let nativeExtensions: Set<String> = ["mp4", "mov", "m4v", "3gp", "3g2"]
    /// The Mac plays these through FFmpeg; on iPhone and iPad they are listed and explained, not played.
    static let extendedExtensions: Set<String> = ["mkv", "webm", "avi", "ts", "m2ts", "flv", "wmv", "ogv"]
    static let allExtensions = nativeExtensions.union(extendedExtensions)

    static func isVideo(_ url: URL) -> Bool { allExtensions.contains(url.pathExtension.lowercased()) }
    static func isPlayable(_ url: URL) -> Bool { nativeExtensions.contains(url.pathExtension.lowercased()) }

    /// Types for the system document picker (images' picker adds them; "Add clip" uses the playable ones).
    static func pickerTypes(playableOnly: Bool = false) -> [UTType] {
        var types: [UTType] = [.mpeg4Movie, .quickTimeMovie, .appleProtectedMPEG4Video]
        let extensions = (playableOnly ? nativeExtensions : allExtensions).sorted()
        for ext in extensions {
            if let type = UTType(filenameExtension: ext), !types.contains(type) { types.append(type) }
        }
        if !playableOnly, !types.contains(.avi) { types.append(.avi) }
        return types
    }

    /// A frame near the start, for the document browser's cards (security-scoped access is the caller's).
    static func thumbnail(_ url: URL, width: CGFloat) async -> UIImage? {
        guard isPlayable(url) else { return nil }
        let generator = AVAssetImageGenerator(asset: AVURLAsset(url: url))
        generator.appliesPreferredTrackTransform = true
        generator.maximumSize = CGSize(width: width, height: width)
        let duration = (try? await AVURLAsset(url: url).load(.duration)).map(CMTimeGetSeconds) ?? 0
        let at = CMTime(seconds: min(1, max(0, duration / 3)), preferredTimescale: 600)
        guard let image = try? await generator.image(at: at).image else { return nil }
        return UIImage(cgImage: image)
    }
}

// MARK: - Subtitles (the Mac's pure-Swift parser)

struct PlaybackSubtitleCue: Codable, Equatable {
    let startMs: Int64
    let endMs: Int64
    let text: String
}

struct VideoSubtitleTrack: Codable, Equatable {
    let format: String
    let cues: [PlaybackSubtitleCue]

    func activeText(atSeconds seconds: Double, offsetSeconds: Double = 0) -> String? {
        let queryMs = Int64(((seconds - offsetSeconds) * 1000.0).rounded())
        guard queryMs >= 0 else { return nil }
        let matches = cues.filter { queryMs >= $0.startMs && queryMs <= $0.endMs }.map(\.text)
        return matches.isEmpty ? nil : matches.joined(separator: "\n")
    }

    func search(_ query: String) -> [PlaybackSubtitleCue] {
        let q = query.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !q.isEmpty else { return cues }
        return cues.filter { $0.text.localizedCaseInsensitiveContains(q) }
    }
}

enum VideoSubtitleLoader {
    static let extensions: Set<String> = ["srt", "vtt", "ass", "ssa"]

    static var pickerTypes: [UTType] {
        extensions.sorted().compactMap { UTType(filenameExtension: $0) } + [.plainText, .text]
    }

    /// Sidecar files beside the video whose names start with the video's name ("film.srt", "film.en.vtt").
    static func autoDiscover(for videoURL: URL) -> [URL] {
        let dir = videoURL.deletingLastPathComponent()
        let stem = videoURL.deletingPathExtension().lastPathComponent.lowercased()
        let scoped = dir.startAccessingSecurityScopedResource()
        defer { if scoped { dir.stopAccessingSecurityScopedResource() } }
        let items = (try? FileManager.default.contentsOfDirectory(at: dir, includingPropertiesForKeys: nil, options: [.skipsHiddenFiles])) ?? []
        return items.filter { url in
            extensions.contains(url.pathExtension.lowercased())
                && url.deletingPathExtension().lastPathComponent.lowercased().hasPrefix(stem)
        }.sorted { $0.lastPathComponent < $1.lastPathComponent }
    }

    static func load(url: URL) -> VideoSubtitleTrack? {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let data = try? Data(contentsOf: url), !data.isEmpty else { return nil }
        return parse(data: data)
    }

    static func parse(data: Data) -> VideoSubtitleTrack? {
        let text = String(data: data, encoding: .utf8)
            ?? String(data: data, encoding: .windowsCP1251)
            ?? String(data: data, encoding: .utf16)
            ?? String(data: data, encoding: .isoLatin1)
        guard var raw = text else { return nil }
        if raw.hasPrefix("\u{FEFF}") { raw.removeFirst() }
        let norm = raw.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
        if norm.contains("[Events]") && norm.contains("Dialogue:") {
            let cues = parseASS(norm)
            return cues.isEmpty ? nil : VideoSubtitleTrack(format: "ass", cues: cues)
        }
        let isVTT = norm.trimmingCharacters(in: .whitespacesAndNewlines).hasPrefix("WEBVTT")
        let cues = parseSRTorVTT(norm)
        return cues.isEmpty ? nil : VideoSubtitleTrack(format: isVTT ? "vtt" : "srt", cues: cues)
    }

    static func parseTimestamp(_ s: String) -> Int64? {
        guard let token = s.split(whereSeparator: \.isWhitespace).first else { return nil }
        let str = String(token)
        let sep: Character = str.contains(",") ? "," : "."
        let split = str.split(separator: sep, maxSplits: 1)
        guard let main = split.first else { return nil }
        let mainParts = main.split(separator: ":").compactMap { Int64($0) }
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

    private static func parseSRTorVTT(_ input: String) -> [PlaybackSubtitleCue] {
        var cues: [PlaybackSubtitleCue] = []
        for block in input.components(separatedBy: "\n\n") {
            let lines = block.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
            guard let arrowIdx = lines.firstIndex(where: { $0.contains("-->") }) else { continue }
            let parts = lines[arrowIdx].components(separatedBy: "-->")
            guard parts.count == 2,
                  let start = parseTimestamp(parts[0].trimmingCharacters(in: .whitespaces)),
                  let end = parseTimestamp(parts[1].trimmingCharacters(in: .whitespaces)),
                  end >= start else { continue }
            let body = lines[(arrowIdx + 1)...].map(stripTags).filter { !$0.isEmpty }.joined(separator: "\n")
            if !body.isEmpty { cues.append(PlaybackSubtitleCue(startMs: start, endMs: end, text: body)) }
        }
        return cues.sorted { $0.startMs < $1.startMs }
    }

    private static func parseASS(_ input: String) -> [PlaybackSubtitleCue] {
        var cues: [PlaybackSubtitleCue] = []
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
            if !text.isEmpty { cues.append(PlaybackSubtitleCue(startMs: start, endMs: end, text: text)) }
        }
        return cues.sorted { $0.startMs < $1.startMs }
    }

    /// A subtitle file picked outside the video's folder is copied into the app's support folder, so the resume
    /// record can load it again next time (picked files are reachable only while their access lasts).
    static func keepCopy(of url: URL) -> URL {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        guard let support = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first else { return url }
        let folder = support.appendingPathComponent("Subtitles", isDirectory: true)
        try? FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
        let target = folder.appendingPathComponent(url.lastPathComponent)
        if target.standardizedFileURL == url.standardizedFileURL { return url }
        try? FileManager.default.removeItem(at: target)
        return (try? FileManager.default.copyItem(at: url, to: target)) != nil ? target : url
    }
}

// MARK: - Non-destructive edit plan (the Mac's VideoEditPlan)

enum VideoCropPreset: String, CaseIterable, Codable {
    case full = "Full"
    case r16x9 = "16:9"
    case r9x16 = "9:16"
    case r1x1 = "1:1"
    case r4x3 = "4:3"

    var title: String { self == .full ? tr("img_video_crop_full") : rawValue }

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

enum VideoColorFilter: String, CaseIterable, Codable {
    case none = "Original"
    case bw = "B&W"
    case warm = "Warm"
    case cinema = "Cinema"

    var title: String {
        switch self {
        case .none: return tr("img_video_filter_original")
        case .bw: return tr("img_video_filter_bw")
        case .warm: return tr("img_video_filter_warm")
        case .cinema: return tr("img_video_filter_cinema")
        }
    }
}

enum VideoExportPreset: String, CaseIterable, Codable {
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

    var title: String {
        switch self {
        case .original: return tr("img_video_preset_original")
        case .p1080: return tr("img_video_preset_1080")
        case .p720: return tr("img_video_preset_720")
        case .audioM4A: return tr("img_video_preset_audio")
        case .gif: return tr("img_video_preset_gif")
        }
    }

    var identifier: String {
        switch self {
        case .original: return "original"
        case .p1080: return "1080"
        case .p720: return "720"
        case .audioM4A: return "m4a"
        case .gif: return "gif"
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

    var hasColor: Bool {
        abs(brightness) >= 0.01 || abs(contrast - 1.0) >= 0.01 || abs(saturation - 1.0) >= 0.01 || filter != .none
    }

    /// Frames are redrawn (crop, rotation, flip or colour): the export cannot pass the samples through.
    var needsVideoComposition: Bool { cropPreset != .full || rotationDeg % 360 != 0 || flipH || hasColor }

    var canStreamCopy: Bool {
        cropPreset == .full
            && !hasMiddleCut
            && !flipH
            && (mute || abs(volume - 1.0) < 0.01)
            && abs(speed - 1.0) < 0.01
            && !hasColor
            && extraClips.isEmpty
            && exportPreset == .original
    }

    var isModified: Bool {
        trimStart > 0.05 || trimEnd != nil || hasMiddleCut || cropPreset != .full || rotationDeg != 0
            || flipH || mute || abs(volume - 1.0) >= 0.01 || abs(speed - 1.0) >= 0.01
            || hasColor || !extraClips.isEmpty
    }

    /// The kept range of the source, clamped to its duration.
    func range(duration: Double) -> (start: Double, end: Double) {
        let start = max(0, min(trimStart, max(0, duration - 0.1)))
        let end = max(start + 0.1, min(duration, trimEnd ?? duration))
        return (start, min(end, duration))
    }

    /// Length of the result before speed: the trimmed source less a middle cut, plus appended clips.
    func outputDuration(source duration: Double, extras: [Double] = []) -> Double {
        let (start, end) = range(duration: duration)
        var length = end - start
        if hasMiddleCut, let a = cutStart, let b = cutEnd {
            length -= max(0, min(b, end) - max(a, start))
        }
        length += extras.reduce(0, +)
        return length / Double(max(0.1, speed))
    }
}

/// Undo and Redo of the edit plan (each change of the plan is one step).
struct VideoPlanHistory {
    private(set) var undoStack: [VideoEditPlan] = []
    private(set) var redoStack: [VideoEditPlan] = []

    var canUndo: Bool { !undoStack.isEmpty }
    var canRedo: Bool { !redoStack.isEmpty }

    mutating func record(_ previous: VideoEditPlan) {
        undoStack.append(previous)
        if undoStack.count > 100 { undoStack.removeFirst() }
        redoStack.removeAll()
    }

    mutating func undo(_ current: VideoEditPlan) -> VideoEditPlan? {
        guard let last = undoStack.popLast() else { return nil }
        redoStack.append(current)
        return last
    }

    mutating func redo(_ current: VideoEditPlan) -> VideoEditPlan? {
        guard let next = redoStack.popLast() else { return nil }
        undoStack.append(current)
        return next
    }
}

// MARK: - Aspect and modes

enum VideoAspectMode: Int, CaseIterable {
    case fit, fill, stretch

    var title: String {
        switch self {
        case .fit: return tr("img_video_aspect_fit")
        case .fill: return tr("img_video_aspect_fill")
        case .stretch: return tr("img_video_aspect_stretch")
        }
    }

    var gravity: AVLayerVideoGravity {
        switch self {
        case .fit: return .resizeAspect
        case .fill: return .resizeAspectFill
        case .stretch: return .resize
        }
    }
}

enum VideoEditorMode: String, CaseIterable {
    case trim, crop, color, audio, merge

    var title: String {
        switch self {
        case .trim: return tr("img_video_trim")
        case .crop: return tr("img_video_crop")
        case .color: return tr("img_video_color")
        case .audio: return tr("img_video_audio")
        case .merge: return tr("img_video_merge")
        }
    }

    var symbol: String {
        switch self {
        case .trim: return "cut"
        case .crop: return "crop"
        case .color: return "palette"
        case .audio: return "waveform"
        case .merge: return "merge"
        }
    }
}

// MARK: - Per-file resume (position, subtitles, audio track) — the Mac's record and key

struct VideoResumeRecord: Codable, Equatable {
    var seconds: Double
    var subtitlePath: String?
    var subtitleOffset: Double
    var audioTrackIndex: Int
    var updatedAt: TimeInterval
}

enum VideoResumeStore {
    static let key = "IMG42.VideoResumeHistory.v1"

    static func load(for url: URL, defaults: UserDefaults = .standard) -> VideoResumeRecord? {
        guard let data = defaults.data(forKey: key),
              let map = try? JSONDecoder().decode([String: VideoResumeRecord].self, from: data) else { return nil }
        return map[url.standardizedFileURL.path]
    }

    static func save(_ record: VideoResumeRecord, for url: URL, defaults: UserDefaults = .standard) {
        var map: [String: VideoResumeRecord] = [:]
        if let data = defaults.data(forKey: key),
           let existing = try? JSONDecoder().decode([String: VideoResumeRecord].self, from: data) {
            map = existing
        }
        map[url.standardizedFileURL.path] = record
        if map.count > 200 {
            let sorted = map.sorted { $0.value.updatedAt > $1.value.updatedAt }
            map = Dictionary(uniqueKeysWithValues: sorted.prefix(200).map { ($0.key, $0.value) })
        }
        if let encoded = try? JSONEncoder().encode(map) { defaults.set(encoded, forKey: key) }
    }

    /// Where playback starts: the saved position unless it is in the first 2 s or the last 4 s (as on the Mac).
    static func startSeconds(_ record: VideoResumeRecord?, duration: Double) -> Double? {
        guard let s = record?.seconds, s > 2.0, s < duration - 4.0 else { return nil }
        return s
    }
}

enum VideoTime {
    static func format(_ seconds: Double) -> String {
        guard seconds.isFinite, seconds >= 0 else { return "00:00" }
        let total = Int(seconds.rounded(.down))
        let h = total / 3600
        let m = (total % 3600) / 60
        let s = total % 60
        if h > 0 { return String(format: "%d:%02d:%02d", h, m, s) }
        return String(format: "%02d:%02d", m, s)
    }

    /// "1×", "1.5×", "0.5×".
    static func rate(_ rate: Float) -> String {
        let value = Double(rate)
        return (value == value.rounded() ? String(Int(value)) : String(format: "%g", value)) + "×"
    }
}
