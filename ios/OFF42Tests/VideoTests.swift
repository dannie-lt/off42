import AVFoundation
import XCTest
@testable import OFF42

/// IMG42's video player on iPhone and iPad: the model ported from the Mac (Sources/IMG42/VideoEngine.swift) —
/// SRT/VTT/ASS subtitles, the edit plan and its Undo history, per-file resume — and the AVFoundation export of a
/// small movie generated here (trim, middle cut, crop + rotation + colour, speed, merge, audio M4A, GIF).
@MainActor
final class VideoTests: XCTestCase {
    private var dir: URL!

    override func setUp() async throws {
        dir = FileManager.default.temporaryDirectory.appendingPathComponent("video-tests-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    }

    override func tearDown() async throws {
        try? FileManager.default.removeItem(at: dir)
    }

    // MARK: Subtitles (the Mac self-test's cases)

    func testSRTParsingStripsTagsAndAppliesOffset() {
        let srt = "1\n00:00:01,000 --> 00:00:03,500\nПривет, <i>мир</i>!\n\n2\n00:00:04,000 --> 00:00:06,000\nSecond line\n"
        let track = VideoSubtitleLoader.parse(data: Data(srt.utf8))
        XCTAssertEqual(track?.format, "srt")
        XCTAssertEqual(track?.cues.count, 2)
        XCTAssertEqual(track?.cues.first?.startMs, 1000)
        XCTAssertEqual(track?.cues.first?.endMs, 3500)
        XCTAssertEqual(track?.activeText(atSeconds: 2.0), "Привет, мир!")
        XCTAssertNil(track?.activeText(atSeconds: 2.0, offsetSeconds: 1.5), "the offset shifts the cue window")
        XCTAssertNil(track?.activeText(atSeconds: 3.8), "nothing between cues")
        XCTAssertEqual(track?.search("second").count, 1)
    }

    func testSRTWithCRLFAndByteOrderMark() {
        let srt = "\u{FEFF}1\r\n00:00:00,500 --> 00:00:01,250\r\nLine one\r\nLine two\r\n\r\n"
        let track = VideoSubtitleLoader.parse(data: Data(srt.utf8))
        XCTAssertEqual(track?.cues.count, 1)
        XCTAssertEqual(track?.cues.first?.text, "Line one\nLine two")
        XCTAssertEqual(track?.cues.first?.endMs, 1250)
    }

    func testWebVTTShortTimestampsAndSettings() {
        let vtt = "WEBVTT\n\nNOTE comment\n\n00:01.000 --> 00:02.500 align:start\n<v Anna>Hello VTT</v>\n\n00:00:03.2 --> 00:00:04.25\nSecond\n"
        let track = VideoSubtitleLoader.parse(data: Data(vtt.utf8))
        XCTAssertEqual(track?.format, "vtt")
        XCTAssertEqual(track?.cues.map(\.text), ["Hello VTT", "Second"])
        XCTAssertEqual(track?.cues.last?.startMs, 3200)
        XCTAssertEqual(track?.cues.last?.endMs, 4250)
        XCTAssertEqual(track?.activeText(atSeconds: 1.5), "Hello VTT")
    }

    func testASSDialogueAndInvalidInput() {
        let ass = "[Events]\nFormat: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text\nDialogue: 0,0:00:01.00,0:00:02.50,Default,,0,0,0,,{\\b1}Line1\\NLine2, with comma\n"
        let track = VideoSubtitleLoader.parse(data: Data(ass.utf8))
        XCTAssertEqual(track?.format, "ass")
        XCTAssertEqual(track?.cues.first?.text, "Line1\nLine2, with comma")
        XCTAssertNil(VideoSubtitleLoader.parse(data: Data("not subtitles".utf8)))
    }

    func testSidecarDiscovery() throws {
        let video = dir.appendingPathComponent("Holiday.mp4")
        try Data().write(to: video)
        for name in ["Holiday.srt", "holiday.en.vtt", "Other.srt", "Holiday.txt"] {
            try Data("x".utf8).write(to: dir.appendingPathComponent(name))
        }
        XCTAssertEqual(VideoSubtitleLoader.autoDiscover(for: video).map(\.lastPathComponent), ["Holiday.srt", "holiday.en.vtt"])
    }

    // MARK: Plan, history, resume

    func testPlanStreamCopyAndRanges() {
        var plan = VideoEditPlan()
        XCTAssertFalse(plan.isModified)
        plan.trimStart = 1
        plan.trimEnd = 5
        plan.mute = true
        XCTAssertTrue(plan.canStreamCopy, "trim + mute keep the samples")
        XCTAssertFalse(plan.needsVideoComposition)
        plan.cropPreset = .r1x1
        XCTAssertFalse(plan.canStreamCopy)
        XCTAssertTrue(plan.needsVideoComposition)
        XCTAssertEqual(plan.outputDuration(source: 10), 4, accuracy: 0.001)
        plan.cutStart = 2
        plan.cutEnd = 3
        XCTAssertTrue(plan.hasMiddleCut)
        XCTAssertEqual(plan.outputDuration(source: 10), 3, accuracy: 0.001)
        plan.speed = 2
        XCTAssertEqual(plan.outputDuration(source: 10, extras: [3]), 3, accuracy: 0.001)
        // A trim past the end is clamped.
        let clamped = VideoEditPlan(trimStart: 0, trimEnd: 50).range(duration: 10)
        XCTAssertEqual(clamped.end, 10)
    }

    func testCropPresetRectsAndRenderSize() {
        let wide = VideoCropPreset.r1x1.normalizedRect(for: 16.0 / 9.0)
        XCTAssertEqual(wide.width, 9.0 / 16.0, accuracy: 0.0001)
        XCTAssertEqual(wide.midX, 0.5, accuracy: 0.0001)
        let tall = VideoCropPreset.r16x9.normalizedRect(for: 1)
        XCTAssertEqual(tall.height, 9.0 / 16.0, accuracy: 0.0001)
        XCTAssertEqual(VideoCropPreset.full.normalizedRect(for: 2), CGRect(x: 0, y: 0, width: 1, height: 1))
        var plan = VideoEditPlan()
        plan.cropPreset = .r1x1
        plan.rotationDeg = 90
        XCTAssertEqual(VideoExporter.renderSize(display: CGSize(width: 160, height: 120), plan: plan), CGSize(width: 120, height: 120))
        plan.cropPreset = .r16x9
        XCTAssertEqual(VideoExporter.renderSize(display: CGSize(width: 160, height: 120), plan: plan), CGSize(width: 90, height: 160))
    }

    func testPlanUndoRedo() {
        let model = VideoPlayerModel(url: dir.appendingPathComponent("none.mp4"))
        model.edit { $0.trimStart = 2 }
        model.edit { $0.cropPreset = .r4x3 }
        XCTAssertTrue(model.history.canUndo)
        model.undo()
        XCTAssertEqual(model.plan.cropPreset, .full)
        XCTAssertEqual(model.plan.trimStart, 2)
        model.redo()
        XCTAssertEqual(model.plan.cropPreset, .r4x3)
        // A slider drag is one step.
        model.continuous(true)
        model.plan.brightness = 0.1
        model.plan.brightness = 0.3
        model.continuous(false)
        model.undo()
        XCTAssertEqual(model.plan.brightness, 0)
        XCTAssertEqual(model.plan.cropPreset, .r4x3)
        // An edit that changes nothing is no step; a new edit clears Redo.
        model.edit { $0.cropPreset = .r4x3 }
        model.redo()
        XCTAssertEqual(model.plan.brightness, 0.3)
        model.undo()
        model.edit { $0.mute = true }
        XCTAssertFalse(model.history.canRedo)
    }

    func testResumeStoreRoundTripAndWindow() throws {
        let defaults = try XCTUnwrap(UserDefaults(suiteName: "video-tests-\(UUID().uuidString)"))
        let url = dir.appendingPathComponent("film.mp4")
        let record = VideoResumeRecord(seconds: 42.5, subtitlePath: "/tmp/film.srt", subtitleOffset: -0.5, audioTrackIndex: 1, updatedAt: 1)
        VideoResumeStore.save(record, for: url, defaults: defaults)
        XCTAssertEqual(VideoResumeStore.load(for: url, defaults: defaults), record)
        XCTAssertEqual(VideoResumeStore.startSeconds(record, duration: 100), 42.5)
        XCTAssertNil(VideoResumeStore.startSeconds(record, duration: 45), "the last 4 s start from the beginning")
        XCTAssertNil(VideoResumeStore.startSeconds(VideoResumeRecord(seconds: 1, subtitlePath: nil, subtitleOffset: 0, audioTrackIndex: 0, updatedAt: 0), duration: 100))
    }

    func testFormatsAndTime() {
        XCTAssertTrue(VideoFormats.isPlayable(URL(fileURLWithPath: "/a/b.MOV")))
        XCTAssertTrue(VideoFormats.isVideo(URL(fileURLWithPath: "/a/b.mkv")))
        XCTAssertFalse(VideoFormats.isPlayable(URL(fileURLWithPath: "/a/b.webm")))
        XCTAssertFalse(VideoFormats.isVideo(URL(fileURLWithPath: "/a/b.png")))
        XCTAssertTrue(Files.pickerTypes(.image).contains(.mpeg4Movie), "IMG42's picker offers videos")
        XCTAssertEqual(VideoTime.format(65), "01:05")
        XCTAssertEqual(VideoTime.format(3725), "1:02:05")
        XCTAssertEqual(VideoTime.rate(1.5), "1.5×")
        XCTAssertEqual(VideoTime.rate(2), "2×")
    }

    // MARK: Export of a generated movie

    func testExportTrimMiddleCutAndPassthrough() async throws {
        let source = dir.appendingPathComponent("clip.mp4")
        try await VideoTestMovie.write(to: source, seconds: 4)
        let sourceDuration = try await Self.duration(source)
        XCTAssertEqual(sourceDuration, 4, accuracy: 0.2)

        var trim = VideoEditPlan()
        trim.trimStart = 1
        trim.trimEnd = 3
        let trimmed = dir.appendingPathComponent("trim.mp4")
        try await VideoExporter.export(source: source, plan: trim, to: trimmed)
        let trimmedDuration = try await Self.duration(trimmed)
        XCTAssertEqual(trimmedDuration, 2, accuracy: 0.25)
        let trimmedTracks = try await AVURLAsset(url: trimmed).loadTracks(withMediaType: .audio)
        XCTAssertEqual(trimmedTracks.count, 1, "the sound is kept")

        var cut = VideoEditPlan()
        cut.cutStart = 1
        cut.cutEnd = 2.5
        cut.mute = true
        let cutURL = dir.appendingPathComponent("cut.mp4")
        try await VideoExporter.export(source: source, plan: cut, to: cutURL)
        let cutDuration = try await Self.duration(cutURL)
        XCTAssertEqual(cutDuration, 2.5, accuracy: 0.25)
        let cutAudio = try await AVURLAsset(url: cutURL).loadTracks(withMediaType: .audio)
        XCTAssertTrue(cutAudio.isEmpty, "Mute drops the sound")
    }

    func testExportCropRotateColorAndSpeed() async throws {
        let source = dir.appendingPathComponent("clip.mp4")
        try await VideoTestMovie.write(to: source, seconds: 2)
        var plan = VideoEditPlan()
        plan.cropPreset = .r1x1
        plan.rotationDeg = 90
        plan.filter = .bw
        plan.speed = 2
        let out = dir.appendingPathComponent("edit.mp4")
        try await VideoExporter.export(source: source, plan: plan, to: out)
        let asset = AVURLAsset(url: out)
        let track = try await XCTUnwrapAsync(try await asset.loadTracks(withMediaType: .video).first)
        let size = try await VideoExporter.displaySize(of: track)
        XCTAssertEqual(size.width, 120, accuracy: 2)
        XCTAssertEqual(size.height, 120, accuracy: 2)
        let outDuration = try await Self.duration(out)
        XCTAssertEqual(outDuration, 1, accuracy: 0.25, "2× speed halves the length")
        // Black and white: the exported frame has no colour.
        let frame = try await VideoExporter.frame(of: out, at: 0.4)
        let (r, g, b) = Self.averageColor(frame)
        XCTAssertEqual(r, g, accuracy: 6)
        XCTAssertEqual(g, b, accuracy: 6)
    }

    func testExportMergeAudioAndGIF() async throws {
        let a = dir.appendingPathComponent("a.mp4"), b = dir.appendingPathComponent("b.mov")
        try await VideoTestMovie.write(to: a, seconds: 2)
        try await VideoTestMovie.write(to: b, seconds: 1, fileType: .mov)
        var merge = VideoEditPlan()
        merge.extraClips = [b]
        let merged = dir.appendingPathComponent("merged.mp4")
        try await VideoExporter.export(source: a, plan: merge, to: merged)
        let mergedDuration = try await Self.duration(merged)
        XCTAssertEqual(mergedDuration, 3, accuracy: 0.25)

        var audio = VideoEditPlan()
        audio.exportPreset = .audioM4A
        let m4a = dir.appendingPathComponent("sound.m4a")
        try await VideoExporter.export(source: a, plan: audio, to: m4a)
        let m4aAsset = AVURLAsset(url: m4a)
        let videoTracks = try await m4aAsset.loadTracks(withMediaType: .video)
        let audioTracks = try await m4aAsset.loadTracks(withMediaType: .audio)
        XCTAssertTrue(videoTracks.isEmpty)
        XCTAssertEqual(audioTracks.count, 1)

        var muted = audio
        muted.mute = true
        do {
            try await VideoExporter.export(source: a, plan: muted, to: dir.appendingPathComponent("none.m4a"))
            XCTFail("a muted plan has no sound to extract")
        } catch {}

        var gif = VideoEditPlan()
        gif.exportPreset = .gif
        let gifURL = dir.appendingPathComponent("clip.gif")
        try await VideoExporter.export(source: a, plan: gif, to: gifURL)
        let image = try XCTUnwrap(CGImageSourceCreateWithURL(gifURL as CFURL, nil))
        XCTAssertGreaterThanOrEqual(CGImageSourceGetCount(image), 15, "10 frames a second")
    }

    func testThumbnailOfVideo() async throws {
        let source = dir.appendingPathComponent("thumb.mp4")
        try await VideoTestMovie.write(to: source, seconds: 2)
        let thumb = await VideoFormats.thumbnail(source, width: 100)
        XCTAssertNotNil(thumb)
        XCTAssertLessThanOrEqual(thumb?.size.width ?? 999, 100)
        let strip = await VideoExporter.strip(of: source, count: 4, height: 20)
        XCTAssertEqual(strip.count, 4)
    }

    // MARK: Helpers

    private static func duration(_ url: URL) async throws -> Double {
        CMTimeGetSeconds(try await AVURLAsset(url: url).load(.duration))
    }

    private static func averageColor(_ image: CGImage) -> (Double, Double, Double) {
        let w = 8, h = 8
        var pixels = [UInt8](repeating: 0, count: w * h * 4)
        let ctx = CGContext(data: &pixels, width: w, height: h, bitsPerComponent: 8, bytesPerRow: w * 4,
                            space: CGColorSpaceCreateDeviceRGB(), bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue)!
        ctx.draw(image, in: CGRect(x: 0, y: 0, width: w, height: h))
        var r = 0.0, g = 0.0, b = 0.0
        for i in stride(from: 0, to: pixels.count, by: 4) { r += Double(pixels[i]); g += Double(pixels[i + 1]); b += Double(pixels[i + 2]) }
        let n = Double(w * h)
        return (r / n, g / n, b / n)
    }
}

private func XCTUnwrapAsync<T>(_ value: T?, file: StaticString = #filePath, line: UInt = #line) async throws -> T {
    try XCTUnwrap(value, file: file, line: line)
}

/// A small H.264 movie with an AAC sine tone, written with AVAssetWriter (160×120, 10 frames a second, a colour
/// that changes over time), so the tests need no video fixtures.
enum VideoTestMovie {
    static func write(to url: URL, seconds: Double, fileType: AVFileType = .mp4) async throws {
        try? FileManager.default.removeItem(at: url)
        let writer = try AVAssetWriter(outputURL: url, fileType: fileType)
        let width = 160, height = 120, fps: Int32 = 10, rate = 44_100
        let video = AVAssetWriterInput(mediaType: .video, outputSettings: [
            AVVideoCodecKey: AVVideoCodecType.h264, AVVideoWidthKey: width, AVVideoHeightKey: height,
        ])
        video.expectsMediaDataInRealTime = false
        let adaptor = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: video, sourcePixelBufferAttributes: [
            kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
            kCVPixelBufferWidthKey as String: width, kCVPixelBufferHeightKey as String: height,
        ])
        let audio = AVAssetWriterInput(mediaType: .audio, outputSettings: [
            AVFormatIDKey: kAudioFormatMPEG4AAC, AVSampleRateKey: rate, AVNumberOfChannelsKey: 1, AVEncoderBitRateKey: 64_000,
        ])
        audio.expectsMediaDataInRealTime = false
        writer.add(video)
        writer.add(audio)
        guard writer.startWriting() else { throw writer.error ?? VideoExportError(message: "writer") }
        writer.startSession(atSourceTime: .zero)

        var asbd = AudioStreamBasicDescription(mSampleRate: Float64(rate), mFormatID: kAudioFormatLinearPCM,
                                               mFormatFlags: kLinearPCMFormatFlagIsSignedInteger | kLinearPCMFormatFlagIsPacked,
                                               mBytesPerPacket: 2, mFramesPerPacket: 1, mBytesPerFrame: 2, mChannelsPerFrame: 1,
                                               mBitsPerChannel: 16, mReserved: 0)
        var format: CMAudioFormatDescription?
        CMAudioFormatDescriptionCreate(allocator: nil, asbd: &asbd, layoutSize: 0, layout: nil, magicCookieSize: 0, magicCookie: nil,
                                       extensions: nil, formatDescriptionOut: &format)
        let frames = Int(seconds * Double(fps))
        let chunk = rate / Int(fps)
        for i in 0..<frames {
            while !video.isReadyForMoreMediaData { try await Task.sleep(for: .milliseconds(2)) }
            guard let pool = adaptor.pixelBufferPool else { throw VideoExportError(message: "pool") }
            var buffer: CVPixelBuffer?
            CVPixelBufferPoolCreatePixelBuffer(nil, pool, &buffer)
            guard let buffer else { throw VideoExportError(message: "buffer") }
            CVPixelBufferLockBaseAddress(buffer, [])
            let base = CVPixelBufferGetBaseAddress(buffer)!.assumingMemoryBound(to: UInt8.self)
            let stride = CVPixelBufferGetBytesPerRow(buffer)
            let t = Double(i) / Double(max(1, frames - 1))
            for y in 0..<height {
                for x in 0..<width {
                    let p = base + y * stride + x * 4
                    p[0] = UInt8(40 + 180 * (1 - t))           // B
                    p[1] = UInt8(x * 255 / width)               // G
                    p[2] = UInt8(60 + 180 * t)                  // R
                    p[3] = 255
                }
            }
            CVPixelBufferUnlockBaseAddress(buffer, [])
            adaptor.append(buffer, withPresentationTime: CMTime(value: CMTimeValue(i), timescale: fps))

            while !audio.isReadyForMoreMediaData { try await Task.sleep(for: .milliseconds(2)) }
            var samples = [Int16](repeating: 0, count: chunk)
            for s in 0..<chunk {
                let n = Double(i * chunk + s)
                samples[s] = Int16(8000 * sin(2 * .pi * 440 * n / Double(rate)))
            }
            let bytes = chunk * 2
            var block: CMBlockBuffer?
            CMBlockBufferCreateWithMemoryBlock(allocator: nil, memoryBlock: nil, blockLength: bytes, blockAllocator: nil, customBlockSource: nil,
                                               offsetToData: 0, dataLength: bytes, flags: 0, blockBufferOut: &block)
            guard let block else { throw VideoExportError(message: "block") }
            samples.withUnsafeBytes { raw in
                _ = CMBlockBufferReplaceDataBytes(with: raw.baseAddress!, blockBuffer: block, offsetIntoDestination: 0, dataLength: bytes)
            }
            var sample: CMSampleBuffer?
            CMAudioSampleBufferCreateReadyWithPacketDescriptions(allocator: nil, dataBuffer: block, formatDescription: format!, sampleCount: chunk,
                                                                 presentationTimeStamp: CMTime(value: CMTimeValue(i * chunk), timescale: CMTimeScale(rate)),
                                                                 packetDescriptions: nil, sampleBufferOut: &sample)
            if let sample { audio.append(sample) }
        }
        video.markAsFinished()
        audio.markAsFinished()
        writer.endSession(atSourceTime: CMTime(value: CMTimeValue(frames), timescale: fps))
        await writer.finishWriting()
        if writer.status != .completed { throw writer.error ?? VideoExportError(message: "writer \(writer.status.rawValue)") }
    }
}
