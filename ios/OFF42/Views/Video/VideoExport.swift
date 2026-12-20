import AVFoundation
import CoreImage
import Foundation
import ImageIO
import UIKit
import UniformTypeIdentifiers

// Export of an edit plan with AVFoundation (the Mac's exportWithAVFoundation, extended to crop, rotation, flip,
// colour, speed, volume, a middle cut and merged clips through a Core Image video composition). The source file is
// never changed: the result is a new file.

struct VideoExportError: LocalizedError {
    let message: String
    var errorDescription: String? { message }
}

/// Colour of a frame as the Mac previews and exports it (CIColorControls, then the filter preset).
enum VideoColor {
    static func apply(_ image: CIImage, plan: VideoEditPlan) -> CIImage {
        var out = image
        if abs(plan.brightness) >= 0.01 || abs(plan.contrast - 1.0) >= 0.01 || abs(plan.saturation - 1.0) >= 0.01,
           let f = CIFilter(name: "CIColorControls") {
            f.setValue(out, forKey: kCIInputImageKey)
            f.setValue(plan.brightness, forKey: kCIInputBrightnessKey)
            f.setValue(plan.contrast, forKey: kCIInputContrastKey)
            f.setValue(plan.saturation, forKey: kCIInputSaturationKey)
            out = f.outputImage ?? out
        }
        switch plan.filter {
        case .none: break
        case .bw:
            if let f = CIFilter(name: "CIPhotoEffectMono") { f.setValue(out, forKey: kCIInputImageKey); out = f.outputImage ?? out }
        case .warm:
            if let f = CIFilter(name: "CITemperatureAndTint") {
                f.setValue(out, forKey: kCIInputImageKey)
                f.setValue(CIVector(x: 6500, y: 0), forKey: "inputNeutral")
                f.setValue(CIVector(x: 5200, y: 0), forKey: "inputTargetNeutral")
                out = f.outputImage ?? out
            }
        case .cinema:
            if let f = CIFilter(name: "CIColorControls") {
                f.setValue(out, forKey: kCIInputImageKey)
                f.setValue(1.12, forKey: kCIInputContrastKey)
                f.setValue(0.85, forKey: kCIInputSaturationKey)
                out = f.outputImage ?? out
            }
        }
        return out.cropped(to: image.extent)
    }

    /// Crop, colour, rotation and flip of one frame, scaled into `renderSize` on black.
    static func render(_ source: CIImage, plan: VideoEditPlan, renderSize: CGSize) -> CIImage {
        var img = source
        let ext = img.extent
        if plan.cropPreset != .full, ext.width > 0, ext.height > 0 {
            let r = plan.cropPreset.normalizedRect(for: ext.width / ext.height)
            let rect = CGRect(x: ext.minX + r.minX * ext.width, y: ext.minY + (1 - r.maxY) * ext.height,
                              width: r.width * ext.width, height: r.height * ext.height)
            img = img.cropped(to: rect)
        }
        img = apply(img, plan: plan)
        let degrees = ((plan.rotationDeg % 360) + 360) % 360
        if degrees != 0 {
            img = img.transformed(by: CGAffineTransform(rotationAngle: -CGFloat(degrees) * .pi / 180))
        }
        if plan.flipH { img = img.transformed(by: CGAffineTransform(scaleX: -1, y: 1)) }
        img = img.transformed(by: CGAffineTransform(translationX: -img.extent.minX, y: -img.extent.minY))
        let w = max(1, img.extent.width), h = max(1, img.extent.height)
        let s = min(renderSize.width / w, renderSize.height / h)
        img = img.transformed(by: CGAffineTransform(scaleX: s, y: s))
        img = img.transformed(by: CGAffineTransform(translationX: (renderSize.width - w * s) / 2, y: (renderSize.height - h * s) / 2))
        let canvas = CGRect(origin: .zero, size: renderSize)
        return img.composited(over: CIImage(color: .black).cropped(to: canvas)).cropped(to: canvas)
    }
}

enum VideoExporter {
    struct Built {
        let composition: AVMutableComposition
        let videoComposition: AVVideoComposition?
        let audioMix: AVAudioMix?
        let hasAudio: Bool
        let renderSize: CGSize
    }

    /// The display size of a video track (natural size with its preferred transform).
    static func displaySize(of track: AVAssetTrack) async throws -> CGSize {
        let size = try await track.load(.naturalSize)
        let transform = try await track.load(.preferredTransform)
        let rect = CGRect(origin: .zero, size: size).applying(transform)
        return CGSize(width: abs(rect.width), height: abs(rect.height))
    }

    /// The size of a frame after crop and rotation (even numbers, as encoders want them).
    static func renderSize(display: CGSize, plan: VideoEditPlan) -> CGSize {
        guard display.width > 0, display.height > 0 else { return CGSize(width: 2, height: 2) }
        let r = plan.cropPreset.normalizedRect(for: display.width / display.height)
        var w = display.width * r.width, h = display.height * r.height
        let degrees = ((plan.rotationDeg % 360) + 360) % 360
        if degrees == 90 || degrees == 270 { swap(&w, &h) }
        func even(_ v: CGFloat) -> CGFloat { max(2, CGFloat(Int(v.rounded()) & ~1)) }
        return CGSize(width: even(w), height: even(h))
    }

    /// The composition of a plan: the kept parts of the source, appended clips, speed, volume and redrawn frames.
    static func build(source: URL, plan: VideoEditPlan) async throws -> Built {
        let asset = AVURLAsset(url: source)
        let duration = CMTimeGetSeconds(try await asset.load(.duration))
        guard duration.isFinite, duration > 0 else { throw VideoExportError(message: tr("img_video_unreadable")) }
        let videoTracks = try await asset.loadTracks(withMediaType: .video)
        let audioTracks = try await asset.loadTracks(withMediaType: .audio)
        let comp = AVMutableComposition()
        let compVideo = videoTracks.isEmpty ? nil : comp.addMutableTrack(withMediaType: .video, preferredTrackID: kCMPersistentTrackID_Invalid)
        let wantsAudio = !plan.mute
        var compAudio: AVMutableCompositionTrack? = nil
        func audioTrack() -> AVMutableCompositionTrack? {
            if compAudio == nil { compAudio = comp.addMutableTrack(withMediaType: .audio, preferredTrackID: kCMPersistentTrackID_Invalid) }
            return compAudio
        }

        let (start, end) = plan.range(duration: duration)
        var segments: [(Double, Double)] = [(start, end)]
        if plan.hasMiddleCut, let rawA = plan.cutStart, let rawB = plan.cutEnd {
            let a = max(start, min(end, rawA)), b = max(a, min(end, rawB))
            segments = [(start, a), (b, end)].filter { $0.1 - $0.0 > 0.05 }
        }
        var cursor = CMTime.zero
        func time(_ s: Double) -> CMTime { CMTime(seconds: s, preferredTimescale: 600) }
        for (a, b) in segments {
            let range = CMTimeRange(start: time(a), end: time(b))
            if let compVideo, let v = videoTracks.first { try compVideo.insertTimeRange(range, of: v, at: cursor) }
            if wantsAudio, let a = audioTracks.first { try audioTrack()?.insertTimeRange(range, of: a, at: cursor) }
            cursor = CMTimeAdd(cursor, range.duration)
        }
        if let compVideo, let v = videoTracks.first { compVideo.preferredTransform = try await v.load(.preferredTransform) }

        for extra in plan.extraClips {
            let scoped = extra.startAccessingSecurityScopedResource()
            defer { if scoped { extra.stopAccessingSecurityScopedResource() } }
            let ea = AVURLAsset(url: extra)
            let d = try await ea.load(.duration)
            let range = CMTimeRange(start: .zero, duration: d)
            if let compVideo, let v = try await ea.loadTracks(withMediaType: .video).first {
                try compVideo.insertTimeRange(range, of: v, at: cursor)
            }
            if wantsAudio, let a = try await ea.loadTracks(withMediaType: .audio).first {
                try audioTrack()?.insertTimeRange(range, of: a, at: cursor)
            }
            cursor = CMTimeAdd(cursor, d)
        }
        if let track = compAudio, track.segments.isEmpty { comp.removeTrack(track); compAudio = nil }

        if abs(plan.speed - 1.0) >= 0.01, comp.duration > .zero {
            let full = CMTimeRange(start: .zero, duration: comp.duration)
            comp.scaleTimeRange(full, toDuration: CMTimeMultiplyByFloat64(comp.duration, multiplier: 1.0 / Double(plan.speed)))
        }

        var display = CGSize(width: 2, height: 2)
        if let v = videoTracks.first { display = try await displaySize(of: v) }
        let size = renderSize(display: display, plan: plan)
        var videoComposition: AVVideoComposition? = nil
        if compVideo != nil, plan.needsVideoComposition || !plan.extraClips.isEmpty {
            let planCopy = plan
            let made = try await AVMutableVideoComposition.videoComposition(with: comp) { request in
                request.finish(with: VideoColor.render(request.sourceImage, plan: planCopy, renderSize: size), context: nil)
            }
            made.renderSize = size
            videoComposition = made
        }
        var audioMix: AVAudioMix? = nil
        if let compAudio, abs(plan.volume - 1.0) >= 0.01 {
            let params = AVMutableAudioMixInputParameters(track: compAudio)
            params.setVolume(max(0, plan.volume), at: .zero)
            let mix = AVMutableAudioMix()
            mix.inputParameters = [params]
            audioMix = mix
        }
        return Built(composition: comp, videoComposition: videoComposition, audioMix: audioMix, hasAudio: compAudio != nil, renderSize: size)
    }

    /// Writes the edited video (or its audio, or a GIF) to `destination`, replacing a file there.
    static func export(source: URL, plan: VideoEditPlan, to destination: URL) async throws {
        try? FileManager.default.removeItem(at: destination)
        let built = try await build(source: source, plan: plan)
        if plan.exportPreset == .gif {
            try await writeGIF(built, to: destination)
            return
        }
        let presetName: String
        let fileType: AVFileType
        switch plan.exportPreset {
        case .audioM4A:
            guard built.hasAudio else { throw VideoExportError(message: tr("img_video_no_audio")) }
            presetName = AVAssetExportPresetAppleM4A
            fileType = .m4a
        case .p720: presetName = AVAssetExportPreset1280x720; fileType = .mp4
        case .p1080: presetName = AVAssetExportPreset1920x1080; fileType = .mp4
        default:
            let reencode = built.videoComposition != nil || built.audioMix != nil || abs(plan.speed - 1.0) >= 0.01
            presetName = reencode ? AVAssetExportPresetHighestQuality : AVAssetExportPresetPassthrough
            fileType = .mp4
        }
        // An audio export drops the video track: AppleM4A exports only audio.
        guard let session = AVAssetExportSession(asset: built.composition, presetName: presetName) else {
            throw VideoExportError(message: tr("img_video_export_failed"))
        }
        if plan.exportPreset != .audioM4A {
            session.videoComposition = built.videoComposition
        }
        session.audioMix = built.audioMix
        session.audioTimePitchAlgorithm = .spectral
        session.shouldOptimizeForNetworkUse = true
        try await run(session, to: destination, as: fileType)
    }

    private static func run(_ session: AVAssetExportSession, to destination: URL, as fileType: AVFileType) async throws {
        if #available(iOS 18.0, *) {
            try await session.export(to: destination, as: fileType)
        } else {
            session.outputURL = destination
            session.outputFileType = fileType
            await session.export()
            if session.status != .completed {
                throw session.error ?? VideoExportError(message: tr("img_video_export_failed"))
            }
        }
    }

    /// Animated GIF: at most 20 s at 10 frames a second, 480 points wide (the Mac writes 15 fps, 640 wide through FFmpeg).
    private static func writeGIF(_ built: Built, to destination: URL) async throws {
        let generator = AVAssetImageGenerator(asset: built.composition)
        generator.videoComposition = built.videoComposition
        generator.appliesPreferredTrackTransform = true
        generator.maximumSize = CGSize(width: 480, height: 480)
        generator.requestedTimeToleranceBefore = CMTime(value: 1, timescale: 20)
        generator.requestedTimeToleranceAfter = CMTime(value: 1, timescale: 20)
        let length = min(20, CMTimeGetSeconds(built.composition.duration))
        let fps = 10.0
        let count = max(1, Int(length * fps))
        guard let dest = CGImageDestinationCreateWithURL(destination as CFURL, UTType.gif.identifier as CFString, count, nil) else {
            throw VideoExportError(message: tr("img_video_export_failed"))
        }
        CGImageDestinationSetProperties(dest, [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFLoopCount: 0]] as CFDictionary)
        let frameProps = [kCGImagePropertyGIFDictionary: [kCGImagePropertyGIFDelayTime: 1.0 / fps]] as CFDictionary
        for i in 0..<count {
            let at = CMTime(seconds: Double(i) / fps, preferredTimescale: 600)
            guard let image = try? await generator.image(at: at).image else { continue }
            CGImageDestinationAddImage(dest, image, frameProps)
        }
        guard CGImageDestinationFinalize(dest) else { throw VideoExportError(message: tr("img_video_export_failed")) }
    }

    /// The frame at `seconds` (preferred transform applied), for "Save Frame".
    static func frame(of url: URL, at seconds: Double) async throws -> CGImage {
        let gen = AVAssetImageGenerator(asset: AVURLAsset(url: url))
        gen.appliesPreferredTrackTransform = true
        gen.requestedTimeToleranceBefore = CMTime(seconds: 0.05, preferredTimescale: 600)
        gen.requestedTimeToleranceAfter = CMTime(seconds: 0.05, preferredTimescale: 600)
        return try await gen.image(at: CMTime(seconds: max(0, seconds), preferredTimescale: 600)).image
    }

    /// `count` small frames across the video, for the trim strip.
    static func strip(of url: URL, count: Int, height: CGFloat) async -> [UIImage] {
        let asset = AVURLAsset(url: url)
        guard let duration = try? await asset.load(.duration), CMTimeGetSeconds(duration) > 0 else { return [] }
        let gen = AVAssetImageGenerator(asset: asset)
        gen.appliesPreferredTrackTransform = true
        gen.maximumSize = CGSize(width: height * 3, height: height * 2)
        gen.requestedTimeToleranceBefore = CMTime(seconds: 0.5, preferredTimescale: 600)
        gen.requestedTimeToleranceAfter = CMTime(seconds: 0.5, preferredTimescale: 600)
        var images: [UIImage] = []
        let total = CMTimeGetSeconds(duration)
        for i in 0..<count {
            let at = CMTime(seconds: total * (Double(i) + 0.5) / Double(count), preferredTimescale: 600)
            if let cg = try? await gen.image(at: at).image { images.append(UIImage(cgImage: cg)) }
        }
        return images
    }
}
