import AVFoundation
import AVKit
import CoreImage
import Observation
import SwiftUI
import UIKit

/// A video opened from the browser, Files, "Open in" or a UI test (AppModel.video): shown full screen.
struct VideoOpen: Identifiable, Equatable {
    let id = UUID()
    let url: URL
}

/// The colour preview read by the player's Core Image composition on its own thread.
final class VideoPreviewBox: @unchecked Sendable {
    private let lock = NSLock()
    private var _plan = VideoEditPlan()
    var plan: VideoEditPlan {
        get { lock.lock(); defer { lock.unlock() }; return _plan }
        set { lock.lock(); _plan = newValue; lock.unlock() }
    }
}

/// Playback of one video (the Mac's VideoWindowController state): AVPlayer, time, rate, aspect, subtitles, audio
/// tracks, Picture in Picture, per-file resume, and the edit plan with its Undo history.
@MainActor
@Observable
final class VideoPlayerModel: NSObject {
    let url: URL
    @ObservationIgnored let player = AVPlayer()
    var duration: Double = 0
    var current: Double = 0
    var playing = false
    var rate: Float = 1
    var aspect: VideoAspectMode = .fit
    var displaySize: CGSize = .zero
    var loaded = false
    var loadError: String?
    var toast: String?
    @ObservationIgnored private var toastID = 0

    // Sidecar or picked subtitles, drawn over the video.
    var subtitleURLs: [URL] = []
    var subtitleURL: URL?
    var subtitleTrack: VideoSubtitleTrack?
    var subtitleOffset: Double = 0
    var cueText: String?

    // Tracks inside the file.
    var audioOptions: [AVMediaSelectionOption] = []
    var audioIndex = 0
    var legibleOptions: [AVMediaSelectionOption] = []
    var legibleIndex: Int?

    // Editing.
    var plan = VideoEditPlan() { didSet { planChanged(from: oldValue) } }
    var history = VideoPlanHistory()
    var editing = false
    var extraDurations: [URL: Double] = [:]
    /// Frames of the trim strip, drawn once per video.
    var stripImages: [UIImage] = []
    @ObservationIgnored private var continuousStart: VideoEditPlan?
    @ObservationIgnored let preview = VideoPreviewBox()
    @ObservationIgnored private var previewComposition: AVVideoComposition?

    // Picture in Picture.
    var pipPossible = false
    var pipActive = false
    @ObservationIgnored private var pip: AVPictureInPictureController?
    @ObservationIgnored private var pipObservation: NSKeyValueObservation?
    @ObservationIgnored private var statusObservation: NSKeyValueObservation?

    @ObservationIgnored private var timeObserver: Any?
    @ObservationIgnored private var scoped = false
    @ObservationIgnored private var lastResumeSave = Date.distantPast
    @ObservationIgnored private var closed = false

    init(url: URL) {
        self.url = url
        super.init()
    }

    // MARK: Loading

    func load() async {
        guard !loaded, loadError == nil else { return }
        scoped = url.startAccessingSecurityScopedResource()
        // Playback continues with the screen locked and in Picture in Picture; the silent switch does not mute it.
        try? AVAudioSession.sharedInstance().setCategory(.playback, mode: .moviePlayback)
        try? AVAudioSession.sharedInstance().setActive(true)
        let asset = AVURLAsset(url: url)
        do {
            let d = try await asset.load(.duration)
            duration = max(0.01, CMTimeGetSeconds(d))
            guard let track = try await asset.loadTracks(withMediaType: .video).first else {
                loadError = tr("img_video_unreadable")
                return
            }
            displaySize = try await VideoExporter.displaySize(of: track)
            guard try await asset.load(.isPlayable) else {
                loadError = tr("img_video_unsupported")
                return
            }
        } catch {
            loadError = tr("img_video_unreadable")
            return
        }
        let item = AVPlayerItem(asset: asset)
        player.replaceCurrentItem(with: item)
        player.actionAtItemEnd = .pause
        statusObservation = player.observe(\.timeControlStatus, options: [.new]) { [weak self] player, _ in
            let status = player.timeControlStatus
            Task { @MainActor in self?.playing = status != .paused }
        }
        timeObserver = player.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.1, preferredTimescale: 600), queue: .main) { [weak self] time in
            MainActor.assumeIsolated { self?.tick(CMTimeGetSeconds(time)) }
        }
        previewComposition = try? await AVMutableVideoComposition.videoComposition(with: asset) { [preview] request in
            let image = VideoColor.apply(request.sourceImage, plan: preview.plan)
            request.finish(with: image, context: nil)
        }
        await loadTracks(asset: asset, item: item)
        discoverSubtitles()
        restore()
        loaded = true
        setRate(rate)
        player.play()
    }

    private func loadTracks(asset: AVAsset, item: AVPlayerItem) async {
        if let group = try? await asset.loadMediaSelectionGroup(for: .audible) {
            audioOptions = group.options
            if let selected = item.currentMediaSelection.selectedMediaOption(in: group), let i = group.options.firstIndex(of: selected) {
                audioIndex = i
            }
        }
        if let group = try? await asset.loadMediaSelectionGroup(for: .legible) {
            legibleOptions = group.options.filter { !$0.hasMediaCharacteristic(.containsOnlyForcedSubtitles) }
            item.select(nil, in: group)
        }
    }

    private func restore() {
        let record = VideoResumeStore.load(for: url)
        if let record {
            if let path = record.subtitlePath, FileManager.default.fileExists(atPath: path) {
                loadSubtitles(URL(fileURLWithPath: path), announce: false)
            }
            subtitleOffset = record.subtitleOffset
            if audioOptions.indices.contains(record.audioTrackIndex) { selectAudio(record.audioTrackIndex) }
        }
        if let start = VideoResumeStore.startSeconds(record, duration: duration) {
            seek(to: start)
            show(tr("img_video_resumed") + " " + VideoTime.format(start))
        }
    }

    func saveResume() {
        guard loaded, duration > 0 else { return }
        lastResumeSave = Date()
        VideoResumeStore.save(VideoResumeRecord(seconds: current, subtitlePath: subtitleURL?.path, subtitleOffset: subtitleOffset,
                                                audioTrackIndex: audioIndex, updatedAt: Date().timeIntervalSince1970), for: url)
    }

    func close() {
        guard !closed else { return }
        closed = true
        saveResume()
        player.pause()
        if let timeObserver { player.removeTimeObserver(timeObserver) }
        timeObserver = nil
        statusObservation = nil
        pipObservation = nil
        pip = nil
        player.replaceCurrentItem(with: nil)
        if scoped { url.stopAccessingSecurityScopedResource() }
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }

    // MARK: Time

    private func tick(_ seconds: Double) {
        guard seconds.isFinite else { return }
        current = seconds
        cueText = subtitleTrack?.activeText(atSeconds: seconds, offsetSeconds: subtitleOffset)
        // While editing, playback stays inside the kept range.
        if editing, playing, let end = plan.trimEnd, seconds >= end {
            player.pause()
            seek(to: plan.trimStart)
        }
        if Date().timeIntervalSince(lastResumeSave) > 5 { saveResume() }
    }

    func seek(to seconds: Double) {
        let target = max(0, min(duration, seconds))
        current = target
        cueText = subtitleTrack?.activeText(atSeconds: target, offsetSeconds: subtitleOffset)
        player.seek(to: CMTime(seconds: target, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
    }

    func skip(_ delta: Double) {
        seek(to: current + delta)
        show(delta < 0 ? tr("img_video_back_10") : tr("img_video_forward_10"))
    }

    func togglePlay() {
        if playing {
            player.pause()
            playing = false
        } else {
            if current >= duration - 0.05 { seek(to: editing ? plan.trimStart : 0) }
            player.playImmediately(atRate: rate)
            playing = true
        }
    }

    func setRate(_ value: Float) {
        rate = value
        player.defaultRate = value
        if playing { player.rate = value }
    }

    func show(_ text: String) {
        toastID += 1
        let id = toastID
        toast = text
        UIAccessibility.post(notification: .announcement, argument: text)
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .seconds(1.6))
            if self?.toastID == id { self?.toast = nil }
        }
    }

    // MARK: Tracks and subtitles

    func selectAudio(_ index: Int) {
        guard audioOptions.indices.contains(index), let item = player.currentItem else { return }
        audioIndex = index
        Task {
            if let group = try? await item.asset.loadMediaSelectionGroup(for: .audible) { item.select(audioOptions[index], in: group) }
        }
    }

    func selectEmbeddedSubtitles(_ index: Int?) {
        guard let item = player.currentItem else { return }
        legibleIndex = index
        if index != nil { subtitleTrack = nil; subtitleURL = nil; cueText = nil }
        Task {
            if let group = try? await item.asset.loadMediaSelectionGroup(for: .legible) {
                item.select(index.flatMap { legibleOptions.indices.contains($0) ? legibleOptions[$0] : nil }, in: group)
            }
        }
    }

    private func discoverSubtitles() {
        subtitleURLs = VideoSubtitleLoader.autoDiscover(for: url)
        if let first = subtitleURLs.first, VideoResumeStore.load(for: url)?.subtitlePath == nil { loadSubtitles(first, announce: false) }
    }

    func loadSubtitles(_ source: URL, announce: Bool = true) {
        guard let track = VideoSubtitleLoader.load(url: source) else {
            show(tr("img_video_subtitles_unreadable"))
            return
        }
        if !subtitleURLs.contains(source) { subtitleURLs.append(source) }
        subtitleURL = source
        subtitleTrack = track
        if legibleIndex != nil { selectEmbeddedSubtitles(nil) }
        cueText = track.activeText(atSeconds: current, offsetSeconds: subtitleOffset)
        if announce { show(source.lastPathComponent) }
    }

    func subtitlesOff() {
        subtitleURL = nil
        subtitleTrack = nil
        cueText = nil
        if legibleIndex != nil { selectEmbeddedSubtitles(nil) }
    }

    func shiftSubtitles(_ delta: Double) {
        subtitleOffset = (subtitleOffset + delta).rounded(toPlaces: 1)
        cueText = subtitleTrack?.activeText(atSeconds: current, offsetSeconds: subtitleOffset)
        show(String(format: "%+.1f s", subtitleOffset))
    }

    // MARK: Picture in Picture

    func attach(_ layer: AVPlayerLayer) {
        guard pip == nil, AVPictureInPictureController.isPictureInPictureSupported(),
              let controller = AVPictureInPictureController(playerLayer: layer) else { return }
        controller.canStartPictureInPictureAutomaticallyFromInline = true
        controller.delegate = self
        pip = controller
        pipObservation = controller.observe(\.isPictureInPicturePossible, options: [.initial, .new]) { [weak self] controller, _ in
            let possible = controller.isPictureInPicturePossible
            Task { @MainActor in self?.pipPossible = possible }
        }
    }

    func togglePictureInPicture() {
        guard let pip else { return }
        if pip.isPictureInPictureActive { pip.stopPictureInPicture() } else { pip.startPictureInPicture() }
    }

    // MARK: Edit plan

    /// One step of the plan's history.
    func edit(_ change: (inout VideoEditPlan) -> Void) {
        var next = plan
        change(&next)
        guard next != plan else { return }
        history.record(plan)
        plan = next
    }

    /// A slider drag is one step: the plan before the drag is recorded when it ends.
    func continuous(_ began: Bool) {
        if began {
            if continuousStart == nil { continuousStart = plan }
        } else if let start = continuousStart {
            continuousStart = nil
            if start != plan { history.record(start) }
        }
    }

    func undo() { if let previous = history.undo(plan) { plan = previous } }
    func redo() { if let next = history.redo(plan) { plan = next } }

    private func planChanged(from old: VideoEditPlan) {
        preview.plan = plan
        guard let item = player.currentItem else { return }
        // The colour preview: the Core Image composition is on only while a colour change is set.
        if plan.hasColor != (item.videoComposition != nil) {
            item.videoComposition = plan.hasColor ? previewComposition : nil
        }
        let colorChanged = old.brightness != plan.brightness || old.contrast != plan.contrast
            || old.saturation != plan.saturation || old.filter != plan.filter
        if colorChanged, !playing {
            // A paused frame is drawn again with the new values (just before the end when playback stopped there).
            let at = min(current, max(0, duration - 0.1))
            item.seek(to: CMTime(seconds: at, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero, completionHandler: nil)
        }
        player.isMuted = plan.mute
        player.volume = plan.volume
        for clip in plan.extraClips where extraDurations[clip] == nil {
            Task {
                let scoped = clip.startAccessingSecurityScopedResource()
                defer { if scoped { clip.stopAccessingSecurityScopedResource() } }
                if let d = try? await AVURLAsset(url: clip).load(.duration) { extraDurations[clip] = CMTimeGetSeconds(d) }
            }
        }
    }

    var outputDuration: Double {
        plan.outputDuration(source: duration, extras: plan.extraClips.map { extraDurations[$0] ?? 0 })
    }
}

extension VideoPlayerModel: AVPictureInPictureControllerDelegate {
    nonisolated func pictureInPictureControllerDidStartPictureInPicture(_ controller: AVPictureInPictureController) {
        Task { @MainActor in self.pipActive = true }
    }

    nonisolated func pictureInPictureControllerDidStopPictureInPicture(_ controller: AVPictureInPictureController) {
        Task { @MainActor in self.pipActive = false }
    }
}

private extension Double {
    func rounded(toPlaces places: Int) -> Double {
        let p = pow(10.0, Double(places))
        return (self * p).rounded() / p
    }
}

// MARK: - Layer views

/// The video picture: an AVPlayerLayer (Picture in Picture starts from it).
struct VideoLayerView: UIViewRepresentable {
    let model: VideoPlayerModel
    let gravity: AVLayerVideoGravity

    final class LayerView: UIView {
        override class var layerClass: AnyClass { AVPlayerLayer.self }
        var playerLayer: AVPlayerLayer { layer as! AVPlayerLayer }
    }

    func makeUIView(context: Context) -> LayerView {
        let view = LayerView()
        view.backgroundColor = .black
        view.playerLayer.player = model.player
        view.playerLayer.videoGravity = gravity
        model.attach(view.playerLayer)
        return view
    }

    func updateUIView(_ view: LayerView, context: Context) {
        if view.playerLayer.videoGravity != gravity {
            CATransaction.begin()
            CATransaction.setAnimationDuration(0.25)
            view.playerLayer.videoGravity = gravity
            CATransaction.commit()
        }
    }
}

/// AirPlay: the system route picker.
struct VideoRoutePicker: UIViewRepresentable {
    func makeUIView(context: Context) -> AVRoutePickerView {
        let view = AVRoutePickerView()
        view.tintColor = .white
        view.activeTintColor = .systemBlue
        view.prioritizesVideoDevices = true
        view.accessibilityIdentifier = "video-airplay"
        return view
    }

    func updateUIView(_ view: AVRoutePickerView, context: Context) {}
}
