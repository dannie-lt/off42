import AVFoundation
import SwiftUI
import UIKit
import UniformTypeIdentifiers

extension AppModel {
    /// A video from the browser, Files, "Open in" or a UI test: AVFoundation's formats play full screen; the
    /// containers the Mac plays through FFmpeg (MKV, WebM, AVI…) are explained instead.
    func openVideo(_ url: URL) {
        guard sections.contains(.images) else {
            notify(tr("file_unsupported", url.pathExtension.lowercased()), error: true)
            return
        }
        guard VideoFormats.isPlayable(url) else {
            notify(tr("img_video_unsupported"), error: true)
            return
        }
        _ = recents.record(url: url, section: .images)
        video = VideoOpen(url: url)
    }
}

/// An outline icon of the OFF42 Apple set, or the system symbol for the few player glyphs the set lacks
/// (pause, ±10 s, Picture in Picture, captions).
struct VideoIcon: View {
    let name: String
    var side: CGFloat = 22
    var solid = false

    var body: some View {
        if name == "dots" {
            KitIcon(name: name, side: side)
        } else if SuiteIcon.image(name, side: side, solid: solid) != nil {
            Image(suite: name, side: side, solid: solid)
        } else {
            Image(systemName: name).font(.system(size: side * 0.8)).frame(width: side, height: side)
        }
    }
}

/// IMG42's video player (the Mac's Watch mode) and editor (Trim, Crop, Color, Audio, Merge) on iPhone and iPad:
/// a black stage with the video edge to edge, controls that a tap shows and hides, double tap at the left or right
/// to go 10 s back or forward, pinch to zoom; editing keeps a plan (with Undo and Redo) that Save writes to a new file.
struct VideoScreen: View {
    @Environment(AppModel.self) private var app
    @Environment(\.horizontalSizeClass) private var width
    let open: VideoOpen
    @State private var model: VideoPlayerModel
    @State private var controls = true
    @State private var hideTask: Task<Void, Never>?
    @State private var zoom: CGFloat = 1
    @State private var zoomBase: CGFloat = 1
    @State private var pan: CGSize = .zero
    @State private var panBase: CGSize = .zero
    @State private var mode: VideoEditorMode = .trim
    @State private var scrubbing = false
    @State private var pickingSubtitles = false
    @State private var pickingClips = false
    @State private var saving = false
    @State private var sharing: [URL]?
    @State private var saved: URL?

    init(open: VideoOpen) {
        self.open = open
        _model = State(initialValue: VideoPlayerModel(url: open.url))
    }

    private var title: String { open.url.deletingPathExtension().lastPathComponent }

    private var subtitle: String {
        guard model.loaded else { return "" }
        return "\(Int(model.displaySize.width))×\(Int(model.displaySize.height)) · \(VideoTime.format(model.duration)) · \(open.url.pathExtension.uppercased())"
    }

    var body: some View {
        NavigationStack {
            Group {
                if let error = model.loadError {
                    failure(error)
                } else if model.editing {
                    editor
                } else {
                    watch
                }
            }
            .toolbarColorScheme(.dark, for: .navigationBar)
        }
        .preferredColorScheme(.dark)
        .task { await model.load(); scheduleHide() }
        .onDisappear { model.close() }
        .fileImporter(isPresented: $pickingSubtitles, allowedContentTypes: VideoSubtitleLoader.pickerTypes) { result in
            if case let .success(url) = result { model.loadSubtitles(VideoSubtitleLoader.keepCopy(of: url)) }
        }
        .fileImporter(isPresented: $pickingClips, allowedContentTypes: VideoFormats.pickerTypes(playableOnly: true),
                      allowsMultipleSelection: true) { result in
            if case let .success(urls) = result {
                let playable = urls.filter(VideoFormats.isPlayable)
                if playable.count < urls.count { model.show(tr("img_video_unsupported")) }
                if !playable.isEmpty { model.edit { $0.extraClips += playable } }
            }
        }
        .sheet(isPresented: $saving) {
            VideoSaveSheet(model: model, source: open.url, app: app, close: { saving = false }) { url in
                saving = false
                finished(url)
            }
            .kitSheet([.medium, .large])
        }
        .sheet(isPresented: Binding(get: { sharing != nil }, set: { if !$0 { sharing = nil } })) {
            if let sharing { ActivitySheet(items: sharing).ignoresSafeArea() }
        }
    }

    private func closeScreen() {
        model.close()
        app.video = nil
    }

    // MARK: Watch

    private var watch: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            stage(editing: false).ignoresSafeArea()
            if !model.loaded { ProgressView().tint(.white) }
            VStack(spacing: 10) {
                Spacer()
                if let cue = model.cueText { subtitleCue(cue) }
                if controls && model.loaded {
                    controlsCard.transition(.move(edge: .bottom).combined(with: .opacity))
                }
            }
            .padding(.bottom, controls ? 0 : 24)
            toastView
        }
        .animation(.easeInOut(duration: 0.2), value: controls)
        .toolbar(controls ? .visible : .hidden, for: .navigationBar)
        .statusBarHidden(!controls)
        .persistentSystemOverlays(controls ? .automatic : .hidden)
        .kitAppBar(title, subtitle: subtitle, nav: .back, navIdentifier: "video-close", trailingCount: 2,
                   titleValue: open.url.lastPathComponent, onNav: closeScreen) {
            IconButton(symbol: "share", label: tr("share"), identifier: "video-share", tint: .white) { sharing = [open.url] }
            Button {
                model.player.pause()
                model.editing = true
                zoom = 1; zoomBase = 1; pan = .zero; panBase = .zero
            } label: {
                Text(tr("img_video_edit")).font(.body.weight(.semibold)).foregroundStyle(.white)
                    .padding(.horizontal, 8).frame(minWidth: Theme.touch, minHeight: Theme.touch).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .disabled(!model.loaded)
            .accessibilityIdentifier("video-edit")
        }
        // The bar floats over the picture (a gradient keeps its title readable).
        .toolbarBackground(.hidden, for: .navigationBar)
        .background(alignment: .top) {
            if controls {
                LinearGradient(colors: [.black.opacity(0.6), .clear], startPoint: .top, endPoint: .bottom)
                    .frame(height: 140).ignoresSafeArea().allowsHitTesting(false)
            }
        }
    }

    private func subtitleCue(_ text: String) -> some View {
        Text(text)
            .font(.title3.weight(.semibold))
            .multilineTextAlignment(.center)
            .foregroundStyle(.white)
            .shadow(color: .black, radius: 2)
            .padding(.horizontal, 10).padding(.vertical, 4)
            .background(.black.opacity(0.45), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            .padding(.horizontal, 24)
            .accessibilityIdentifier("video-subtitle")
            .allowsHitTesting(false)
    }

    @ViewBuilder
    private var toastView: some View {
        if let toast = model.toast {
            Text(toast)
                .font(.headline.monospacedDigit())
                .foregroundStyle(.white)
                .padding(.horizontal, 16).frame(minHeight: 44)
                .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                .accessibilityIdentifier("video-toast")
                .allowsHitTesting(false)
                .transition(.opacity)
        }
        if let saved {
            VStack {
                Spacer()
                KitToast(text: tr("saved", saved.lastPathComponent),
                         action: savedIsImage ? tr("img_video_open_image") : tr("share"), identifier: "video-saved") {
                    if savedIsImage {
                        let url = saved
                        closeScreen()
                        Task { await app.open(url: url) }
                    } else {
                        sharing = [saved]
                    }
                }
                .padding(.bottom, model.editing ? Theme.actionBar + 20 : 150)
            }
            .task(id: saved) {
                try? await Task.sleep(for: .seconds(6))
                if self.saved == saved { self.saved = nil }
            }
        }
    }

    private var savedIsImage: Bool { ["png", "gif", "jpg"].contains(saved?.pathExtension.lowercased() ?? "") }

    /// The controls card (Apple system: dark material, radius 16): the scrub bar with times, the transport, then
    /// speed, subtitles, aspect, audio track, Picture in Picture, AirPlay and More.
    private var controlsCard: some View {
        VStack(spacing: 6) {
            scrubBar
            HStack(spacing: 0) {
                Text(VideoTime.format(model.current)).accessibilityIdentifier("video-time")
                    .frame(minWidth: 64, alignment: .leading)
                Spacer(minLength: 4)
                transport
                Spacer(minLength: 4)
                Text("−" + VideoTime.format(max(0, model.duration - model.current))).accessibilityIdentifier("video-remaining")
                    .frame(minWidth: 64, alignment: .trailing)
            }
            .font(.footnote.monospacedDigit())
            .foregroundStyle(.white.opacity(0.85))
            HStack(spacing: 0) {
                speedMenu
                subtitlesMenu
                aspectMenu
                if model.audioOptions.count > 1 { audioMenu }
                Spacer(minLength: 0)
                Button { model.togglePictureInPicture() } label: { controlIcon("pip.enter") }
                    .disabled(!model.pipPossible).opacity(model.pipPossible ? 1 : 0.4)
                    .accessibilityLabel(tr("img_video_pip"))
                    .accessibilityIdentifier("video-pip")
                VideoRoutePicker().frame(width: 40, height: 40).accessibilityLabel(tr("img_video_airplay"))
                moreMenu
            }
            .buttonStyle(.plain)
            .foregroundStyle(.white)
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .background(.ultraThinMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(.white.opacity(0.12), lineWidth: 0.5))
        .frame(maxWidth: 640)
        .padding(.horizontal, 12).padding(.bottom, 8)
        .onTapGesture { scheduleHide() }
    }

    private func controlIcon(_ name: String, side: CGFloat = 22) -> some View {
        VideoIcon(name: name, side: side).frame(width: 40, height: 40).contentShape(Rectangle())
    }

    private var scrubBar: some View {
        Slider(value: Binding(get: { model.current }, set: { model.seek(to: $0) }),
               in: 0...max(model.duration, 0.1)) { editing in
            scrubbing = editing
            if editing { hideTask?.cancel() } else { scheduleHide() }
        }
        .tint(.white)
        .accessibilityLabel(tr("img_video_position"))
        .accessibilityValue(VideoTime.format(model.current))
        .accessibilityIdentifier("video-scrub")
    }

    private var transport: some View {
        HStack(spacing: 14) {
            Button { model.skip(-10); scheduleHide() } label: { VideoIcon(name: "gobackward.10", side: 28).frame(width: 44, height: 44) }
                .accessibilityLabel(tr("img_video_back_10")).accessibilityIdentifier("video-back10")
            Button { model.togglePlay(); scheduleHide() } label: {
                VideoIcon(name: model.playing ? "pause.fill" : "play", side: 34, solid: true).frame(width: 52, height: 52)
            }
            .accessibilityLabel(model.playing ? tr("img_video_pause") : tr("img_video_play"))
            .accessibilityIdentifier("video-play")
            Button { model.skip(10); scheduleHide() } label: { VideoIcon(name: "goforward.10", side: 28).frame(width: 44, height: 44) }
                .accessibilityLabel(tr("img_video_forward_10")).accessibilityIdentifier("video-forward10")
        }
        .buttonStyle(.plain)
        .foregroundStyle(.white)
    }

    private static let rates: [Float] = [0.5, 0.75, 1, 1.25, 1.5, 2]

    private var speedMenu: some View {
        Menu {
            Picker(tr("img_video_speed"), selection: Binding(get: { model.rate }, set: { model.setRate($0) })) {
                ForEach(Self.rates, id: \.self) { Text(VideoTime.rate($0)).tag($0) }
            }
        } label: {
            Text(VideoTime.rate(model.rate)).font(.subheadline.weight(.semibold).monospacedDigit())
                .frame(minWidth: 40, minHeight: 40).contentShape(Rectangle())
        }
        .accessibilityLabel(tr("img_video_speed"))
        .accessibilityValue(VideoTime.rate(model.rate))
        .accessibilityIdentifier("video-speed")
    }

    /// The chosen subtitles: "off", a file's path, or "embedded:<n>" for a track inside the video.
    private var subtitleChoice: Binding<String> {
        Binding(get: {
            if let i = model.legibleIndex { return "embedded:\(i)" }
            return model.subtitleURL?.path ?? "off"
        }, set: { value in
            if value == "off" { model.subtitlesOff() }
            else if value.hasPrefix("embedded:"), let i = Int(value.dropFirst("embedded:".count)) { model.selectEmbeddedSubtitles(i) }
            else if let url = model.subtitleURLs.first(where: { $0.path == value }) { model.loadSubtitles(url) }
        })
    }

    private var subtitlesMenu: some View {
        Menu {
            Picker(tr("img_video_subtitles"), selection: subtitleChoice) {
                Text(tr("img_video_subtitles_off")).tag("off")
                ForEach(model.subtitleURLs, id: \.self) { Text($0.lastPathComponent).tag($0.path) }
                ForEach(model.legibleOptions.indices, id: \.self) { Text(model.legibleOptions[$0].displayName).tag("embedded:\($0)") }
            }
            Divider()
            Button { pickingSubtitles = true } label: { Label(tr("img_video_subtitles_load"), suite: "open") }
                .accessibilityIdentifier("video-subtitles-load")
            if model.subtitleTrack != nil {
                Button { model.shiftSubtitles(-0.5) } label: { Text(tr("img_video_subtitles_earlier")) }
                Button { model.shiftSubtitles(0.5) } label: { Text(tr("img_video_subtitles_later")) }
            }
        } label: {
            controlIcon("captions.bubble")
        }
        .accessibilityLabel(tr("img_video_subtitles"))
        .accessibilityIdentifier("video-subtitles")
    }

    private var aspectMenu: some View {
        Menu {
            Picker(tr("img_video_aspect"), selection: Binding(get: { model.aspect }, set: { model.aspect = $0 })) {
                ForEach(VideoAspectMode.allCases, id: \.self) { Text($0.title).tag($0) }
            }
        } label: {
            controlIcon(model.aspect == .fit ? "expand" : "collapse")
        }
        .accessibilityLabel(tr("img_video_aspect"))
        .accessibilityValue(model.aspect.title)
        .accessibilityIdentifier("video-aspect")
    }

    private var audioMenu: some View {
        Menu {
            Picker(tr("img_video_audio_track"), selection: Binding(get: { model.audioIndex }, set: { model.selectAudio($0) })) {
                ForEach(model.audioOptions.indices, id: \.self) { i in
                    let name = model.audioOptions[i].displayName
                    Text(name.isEmpty ? "\(i + 1)" : name).tag(i)
                }
            }
        } label: {
            controlIcon("speaker")
        }
        .accessibilityLabel(tr("img_video_audio_track"))
        .accessibilityIdentifier("video-audio-track")
    }

    private var moreMenu: some View {
        Menu {
            Button { saveFrame() } label: { Label(tr("img_video_save_frame"), suite: "camera") }
                .accessibilityIdentifier("video-save-frame")
            Button { pickingSubtitles = true } label: { Label(tr("img_video_subtitles_load"), suite: "open") }
        } label: {
            controlIcon("dots")
        }
        .accessibilityLabel(tr("mob_more"))
        .accessibilityIdentifier("video-more")
    }

    private func toggleControls() {
        // While the video loads the controls stay as they are (they appear with it).
        guard model.loaded else { return }
        controls.toggle()
        if controls { scheduleHide() }
    }

    /// The controls hide after 3 s of playback (not with VoiceOver, not while scrubbing, not when paused).
    private func scheduleHide() {
        hideTask?.cancel()
        guard !UIAccessibility.isVoiceOverRunning else { return }
        hideTask = Task { @MainActor in
            try? await Task.sleep(for: .seconds(3))
            guard !Task.isCancelled, model.playing, !scrubbing, !model.editing else { return }
            controls = false
        }
    }

    // MARK: Stage

    /// The picture with its gestures. While editing it previews rotation and flip, and the crop frame in Crop.
    private func stage(editing: Bool) -> some View {
        GeometryReader { geo in
            let rotation = editing ? Double(model.plan.rotationDeg) : 0
            let quarter = Int(rotation) % 180 != 0
            let fitScale: CGFloat = quarter && geo.size.width > 0 && geo.size.height > 0
                ? min(geo.size.width / geo.size.height, geo.size.height / geo.size.width) : 1
            ZStack {
                VideoLayerView(model: model, gravity: editing ? .resizeAspect : model.aspect.gravity)
                if editing && mode == .crop { cropOverlay(in: geo.size) }
            }
            .frame(width: geo.size.width, height: geo.size.height)
            .scaleEffect(x: editing && model.plan.flipH ? -1 : 1, y: 1)
            .rotationEffect(.degrees(rotation))
            .scaleEffect(fitScale)
            .scaleEffect(zoom)
            .offset(pan)
            .frame(width: geo.size.width, height: geo.size.height)
            .contentShape(Rectangle())
            .gesture(
                SpatialTapGesture(count: 2).onEnded { value in
                    model.skip(value.location.x < geo.size.width / 2 ? -10 : 10)
                    if controls { scheduleHide() }
                }
                .exclusively(before: SpatialTapGesture().onEnded { _ in if !editing { toggleControls() } })
            )
            .simultaneousGesture(
                MagnifyGesture()
                    .onChanged { zoom = min(4, max(1, zoomBase * $0.magnification)) }
                    .onEnded { _ in
                        zoomBase = zoom
                        if zoom <= 1.01 { withAnimation { zoom = 1; zoomBase = 1; pan = .zero; panBase = .zero } }
                    }
            )
            .simultaneousGesture(
                DragGesture(minimumDistance: 12)
                    .onChanged { value in
                        guard zoom > 1 else { return }
                        let limitX = geo.size.width * (zoom - 1) / 2, limitY = geo.size.height * (zoom - 1) / 2
                        pan = CGSize(width: min(limitX, max(-limitX, panBase.width + value.translation.width)),
                                     height: min(limitY, max(-limitY, panBase.height + value.translation.height)))
                    }
                    .onEnded { _ in panBase = pan }
            )
        }
        .clipped()
        .accessibilityElement()
        .accessibilityLabel(open.url.lastPathComponent)
        .accessibilityValue(VideoTime.format(model.current))
        .accessibilityHint(tr("img_video_stage_hint"))
        .accessibilityAction { model.togglePlay() }
        .accessibilityIdentifier("video-stage")
    }

    /// The crop preset's frame over the fitted picture; outside it is dimmed.
    private func cropOverlay(in size: CGSize) -> some View {
        let video = model.displaySize
        let scale = video.width > 0 && video.height > 0 ? min(size.width / video.width, size.height / video.height) : 1
        let fitted = CGSize(width: video.width * scale, height: video.height * scale)
        let origin = CGPoint(x: (size.width - fitted.width) / 2, y: (size.height - fitted.height) / 2)
        let r = model.plan.cropPreset.normalizedRect(for: video.height > 0 ? video.width / video.height : 1)
        let crop = CGRect(x: origin.x + r.minX * fitted.width, y: origin.y + r.minY * fitted.height,
                          width: r.width * fitted.width, height: r.height * fitted.height)
        return ZStack {
            Path { p in
                p.addRect(CGRect(origin: origin, size: fitted))
                p.addRect(crop)
            }
            .fill(.black.opacity(0.55), style: FillStyle(eoFill: true))
            Rectangle().stroke(.white, lineWidth: 2).frame(width: crop.width, height: crop.height)
                .position(x: crop.midX, y: crop.midY)
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
    }

    // MARK: Edit

    private var editor: some View {
        VStack(spacing: 0) {
            ZStack {
                Color.black
                stage(editing: true)
                toastView
            }
            .frame(maxHeight: .infinity)
            miniTransport
            VideoEditPanel(model: model, mode: mode, addClips: { pickingClips = true }, extractAudio: extractAudio)
                .frame(maxWidth: 640)
                .padding(.horizontal, 16).padding(.top, 8)
        }
        .background(Color.black.ignoresSafeArea())
        .safeAreaInset(edge: .bottom, spacing: 0) {
            KitActionBar(items: VideoEditorMode.allCases.map { item in
                KitAction(symbol: item.symbol, label: item.title, identifier: "video-mode-\(item.rawValue)", kind: mode == item ? .on : .normal) {
                    mode = item
                }
            })
        }
        // The edit bar (Done, title, Undo, Redo) with Save in place of More; the title keeps the room More would take.
        .kitAppBar(title, subtitle: VideoTime.format(model.outputDuration), nav: .done, navIdentifier: "doc-done", trailingCount: 2,
                   onNav: { model.editing = false; scheduleHide() }) {
            IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo", action: model.undo)
                .disabled(!model.history.canUndo).opacity(model.history.canUndo ? 1 : 0.4)
            IconButton(symbol: "redo", label: tr("editor_redo"), identifier: "redo", action: model.redo)
                .disabled(!model.history.canRedo).opacity(model.history.canRedo ? 1 : 0.4)
            Button { model.player.pause(); saving = true } label: {
                Text(tr("img_video_save")).font(.body.weight(.semibold)).foregroundStyle(Theme.accentText)
                    .padding(.horizontal, 8).frame(minWidth: Theme.touch, minHeight: Theme.touch).contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("video-export")
        }
        .toolbarBackground(.visible, for: .navigationBar)
    }

    private var miniTransport: some View {
        HStack(spacing: 10) {
            Button { model.togglePlay() } label: {
                VideoIcon(name: model.playing ? "pause.fill" : "play", side: 24, solid: true).frame(width: 44, height: 44)
            }
            .buttonStyle(.plain)
            .foregroundStyle(.white)
            .accessibilityLabel(model.playing ? tr("img_video_pause") : tr("img_video_play"))
            .accessibilityIdentifier("video-play")
            Text(VideoTime.format(model.current)).font(.footnote.monospacedDigit()).foregroundStyle(.white.opacity(0.85))
                .accessibilityIdentifier("video-time")
            scrubBar
            Text(VideoTime.format(model.duration)).font(.footnote.monospacedDigit()).foregroundStyle(.white.opacity(0.6))
        }
        .padding(.horizontal, 12)
        .frame(maxWidth: 640)
    }

    private func extractAudio() {
        var plan = model.plan
        plan.exportPreset = .audioM4A
        let source = open.url
        model.show(tr("img_video_saving"))
        Task {
            do {
                let url = try await VideoSaving.save(source: source, plan: plan, app: app)
                finished(url)
            } catch {
                model.show(error.localizedDescription)
            }
        }
    }

    private func saveFrame() {
        let source = open.url, at = model.current
        Task {
            do {
                let image = try await VideoExporter.frame(of: source, at: at)
                let temp = FileManager.default.temporaryDirectory.appendingPathComponent("frame-\(UUID().uuidString).png")
                guard let data = UIImage(cgImage: image).pngData() else { throw VideoExportError(message: tr("img_video_export_failed")) }
                try data.write(to: temp)
                let stem = source.deletingPathExtension().lastPathComponent + " " + VideoTime.format(at).replacingOccurrences(of: ":", with: ".")
                let url = try VideoSaving.place(temp, stem: stem, ext: "png", near: source, app: app)
                finished(url)
            } catch {
                model.show(error.localizedDescription)
            }
        }
    }

    private func finished(_ url: URL) {
        if ["mp4", "mov", "png", "gif"].contains(url.pathExtension.lowercased()) { _ = app.recents.record(url: url, section: .images) }
        saved = url
        UIAccessibility.post(notification: .announcement, argument: tr("saved", url.lastPathComponent))
    }

    // MARK: Failure

    private func failure(_ message: String) -> some View {
        VStack(spacing: 16) {
            VideoIcon(name: "movie", side: 44).foregroundStyle(.white.opacity(0.7))
            Text(message).font(.body).foregroundStyle(.white).multilineTextAlignment(.center)
                .accessibilityIdentifier("video-error")
        }
        .padding(32)
        .frame(maxWidth: .infinity, maxHeight: .infinity)
        .background(Color.black.ignoresSafeArea())
        .kitAppBar(title, nav: .back, navIdentifier: "video-close", trailingCount: 0, onNav: closeScreen) { EmptyView() }
    }
}

/// Writing results: next to the video when its folder takes new files, otherwise in the app's folder ("On iPhone");
/// UI tests write into OFF42_UITEST_EXPORT_DIR.
enum VideoSaving {
    @MainActor
    static func save(source: URL, plan: VideoEditPlan, app: AppModel) async throws -> URL {
        let ext = plan.exportPreset.fileExtension
        let temp = FileManager.default.temporaryDirectory.appendingPathComponent("video-\(UUID().uuidString).\(ext)")
        let scoped = source.startAccessingSecurityScopedResource()
        defer { if scoped { source.stopAccessingSecurityScopedResource() } }
        try await VideoExporter.export(source: source, plan: plan, to: temp)
        return try place(temp, stem: source.deletingPathExtension().lastPathComponent + "-edited", ext: ext, near: source, app: app)
    }

    @MainActor
    static func place(_ temp: URL, stem: String, ext: String, near source: URL, app: AppModel) throws -> URL {
        defer { try? FileManager.default.removeItem(at: temp) }
        if let folder = app.testExportDirectory {
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = FileStore.uniqueURL(in: folder, stem: stem, ext: ext)
            try FileManager.default.copyItem(at: temp, to: url)
            return url
        }
        let folder = source.deletingLastPathComponent()
        if let url = try? FileOps.access(folder, { () throws -> URL in
            let url = FileStore.uniqueURL(in: folder, stem: stem, ext: ext)
            var coordination: NSError?
            var failure: Error?
            NSFileCoordinator().coordinate(writingItemAt: url, options: .forReplacing, error: &coordination) { actual in
                do { try FileManager.default.copyItem(at: temp, to: actual) } catch { failure = error }
            }
            if let error = failure ?? coordination { throw error }
            return url
        }) {
            return url
        }
        let url = FileStore.uniqueURL(in: FileStore.documents, stem: stem, ext: ext)
        try FileManager.default.copyItem(at: temp, to: url)
        return url
    }
}
