import AppKit
import AVFoundation
import CoreImage
import Shared
import UniformTypeIdentifiers

// MARK: - Aspect & Editor Modes

enum VideoAspectMode: Int, CaseIterable {
    case fit = 0
    case fill = 1
    case stretch = 2

    var title: String {
        switch self {
        case .fit: return "Fit"
        case .fill: return "Fill"
        case .stretch: return "Stretch"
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

enum VideoEditorMode: Int, CaseIterable {
    case watch = 0
    case trim = 1
    case crop = 2
    case merge = 3
    case audio = 4
    case color = 5

    var title: String {
        switch self {
        case .watch: return "Watch"
        case .trim: return "Trim"
        case .crop: return "Crop"
        case .merge: return "Merge"
        case .audio: return "Audio"
        case .color: return "Color"
        }
    }
}

// MARK: - Playback Resume Memory (per-file position, subtitles & audio track)

private struct VideoResumeRecord: Codable {
    var seconds: Double
    var subtitlePath: String?
    var subtitleOffset: Double
    var audioTrackIndex: Int
    var updatedAt: TimeInterval
}

private enum VideoResumeStore {
    private static let key = "IMG42.VideoResumeHistory.v1"

    static func load(for url: URL) -> VideoResumeRecord? {
        guard let data = UserDefaults.standard.data(forKey: key),
              let map = try? JSONDecoder().decode([String: VideoResumeRecord].self, from: data) else { return nil }
        return map[url.standardizedFileURL.path]
    }

    static func save(_ record: VideoResumeRecord, for url: URL) {
        var map: [String: VideoResumeRecord] = [:]
        if let data = UserDefaults.standard.data(forKey: key),
           let existing = try? JSONDecoder().decode([String: VideoResumeRecord].self, from: data) {
            map = existing
        }
        map[url.standardizedFileURL.path] = record
        // Cap history to 200 most recent videos
        if map.count > 200 {
            let sorted = map.sorted { $0.value.updatedAt > $1.value.updatedAt }
            map = Dictionary(uniqueKeysWithValues: sorted.prefix(200).map { ($0.key, $0.value) })
        }
        if let encoded = try? JSONEncoder().encode(map) {
            UserDefaults.standard.set(encoded, forKey: key)
        }
    }
}

// MARK: - Seret-inspired Wide, Responsive Scrub Bar

final class VideoScrubBarView: NSView {
    var duration: Double = 1 { didSet { needsDisplay = true } }
    var currentTime: Double = 0 { didSet { needsDisplay = true } }
    var trimStart: Double = 0 { didSet { needsDisplay = true } }
    var trimEnd: Double? = nil { didSet { needsDisplay = true } }
    var cutStart: Double? = nil { didSet { needsDisplay = true } }
    var cutEnd: Double? = nil { didSet { needsDisplay = true } }

    var onScrubBegan: (() -> Void)?
    var onScrubTo: ((Double) -> Void)?
    var onScrubEnded: (() -> Void)?

    private var hoverX: CGFloat? = nil
    private var isDragging = false

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        wantsLayer = true
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        wantsLayer = true
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .mouseMoved, .activeInKeyWindow], owner: self, userInfo: nil))
    }

    override func mouseMoved(with event: NSEvent) {
        hoverX = convert(event.locationInWindow, from: nil).x
        needsDisplay = true
    }

    override func mouseExited(with event: NSEvent) {
        hoverX = nil
        needsDisplay = true
    }

    override func mouseDown(with event: NSEvent) {
        isDragging = true
        onScrubBegan?()
        scrub(with: event)
    }

    override func mouseDragged(with event: NSEvent) {
        guard isDragging else { return }
        scrub(with: event)
    }

    override func mouseUp(with event: NSEvent) {
        guard isDragging else { return }
        scrub(with: event)
        isDragging = false
        onScrubEnded?()
    }

    private func scrub(with event: NSEvent) {
        let x = convert(event.locationInWindow, from: nil).x
        hoverX = x
        let frac = max(0, min(1, Double(x / max(1, bounds.width))))
        onScrubTo?(frac * max(0.01, duration))
    }

    override func draw(_ dirtyRect: NSRect) {
        guard bounds.width > 4 else { return }
        let trackH: CGFloat = (hoverX != nil || isDragging) ? 10 : 7
        let trackY = (bounds.height - trackH) / 2.0
        let trackRect = NSRect(x: 0, y: trackY, width: bounds.width, height: trackH)
        let radius = trackH / 2.0

        // Background track
        NSColor(white: 1, alpha: 0.18).setFill()
        NSBezierPath(roundedRect: trackRect, xRadius: radius, yRadius: radius).fill()

        let dur = max(0.01, duration)

        // Trim range highlight (when modified)
        if trimStart > 0.05 || trimEnd != nil {
            let x1 = CGFloat(max(0, min(1, trimStart / dur))) * bounds.width
            let x2 = CGFloat(max(0, min(1, (trimEnd ?? dur) / dur))) * bounds.width
            if x2 > x1 {
                NSColor.systemYellow.withAlphaComponent(0.35).setFill()
                NSBezierPath(roundedRect: NSRect(x: x1, y: trackY, width: x2 - x1, height: trackH), xRadius: radius, yRadius: radius).fill()
            }
        }

        // Middle cut highlight
        if let a = cutStart, let b = cutEnd, b > a + 0.1 {
            let x1 = CGFloat(max(0, min(1, a / dur))) * bounds.width
            let x2 = CGFloat(max(0, min(1, b / dur))) * bounds.width
            NSColor.systemRed.withAlphaComponent(0.55).setFill()
            NSBezierPath(rect: NSRect(x: x1, y: trackY, width: max(2, x2 - x1), height: trackH)).fill()
        }

        // Played progress fill
        let progW = CGFloat(max(0, min(1, currentTime / dur))) * bounds.width
        NSColor.white.withAlphaComponent(0.92).setFill()
        NSBezierPath(roundedRect: NSRect(x: 0, y: trackY, width: max(trackH, progW), height: trackH), xRadius: radius, yRadius: radius).fill()

        // Hover guide + timestamp pill
        if let hx = hoverX {
            let cx = max(0, min(bounds.width, hx))
            NSColor.white.withAlphaComponent(0.55).setFill()
            NSBezierPath(rect: NSRect(x: cx - 0.75, y: trackY - 2, width: 1.5, height: trackH + 4)).fill()

            let sec = Double(cx / bounds.width) * dur
            let text = VideoTools.formatTime(sec) as NSString
            let attrs: [NSAttributedString.Key: Any] = [
                .font: NSFont.monospacedDigitSystemFont(ofSize: 10, weight: .semibold),
                .foregroundColor: NSColor.white
            ]
            let sz = text.size(withAttributes: attrs)
            let tx = max(2, min(bounds.width - sz.width - 6, cx - sz.width / 2))
            let ty = trackY + trackH + 2
            if ty + sz.height <= bounds.height {
                text.draw(at: NSPoint(x: tx, y: ty), withAttributes: attrs)
            }
        }
    }
}

// MARK: - Interactive Video Stage (Zoom, Pan, Double-Click ±10s, Drag & Drop Subtitles, Context Menu)

final class VideoStageView: NSView {
    let playerLayer = AVPlayerLayer()
    private let stageContainer = CALayer()
    private let cropMaskLayer = CAShapeLayer()
    private let cropBorderLayer = CAShapeLayer()

    let subtitleLabel: NSTextField = {
        let tf = NSTextField(wrappingLabelWithString: "")
        tf.alignment = .center
        tf.font = .systemFont(ofSize: 22, weight: .semibold)
        tf.textColor = .white
        tf.drawsBackground = true
        tf.backgroundColor = NSColor(white: 0, alpha: 0.72)
        tf.wantsLayer = true
        tf.layer?.cornerRadius = 8
        tf.layer?.masksToBounds = true
        tf.isHidden = true
        tf.translatesAutoresizingMaskIntoConstraints = false
        return tf
    }()

    private let toastLabel: NSTextField = {
        let tf = NSTextField(labelWithString: "")
        tf.alignment = .center
        tf.font = .systemFont(ofSize: 16, weight: .bold)
        tf.textColor = .white
        tf.drawsBackground = true
        tf.backgroundColor = NSColor(white: 0.08, alpha: 0.85)
        tf.wantsLayer = true
        tf.layer?.cornerRadius = 10
        tf.layer?.masksToBounds = true
        tf.alphaValue = 0
        tf.translatesAutoresizingMaskIntoConstraints = false
        return tf
    }()

    var zoomScale: CGFloat = 1.0 {
        didSet {
            zoomScale = max(1.0, min(4.0, zoomScale))
            if zoomScale <= 1.001 { panOffset = .zero }
            clampPan()
            applyTransforms()
            onZoomChanged?(zoomScale)
        }
    }
    var panOffset: CGPoint = .zero {
        didSet { clampPan(); applyTransforms() }
    }
    var rotationDeg: Int = 0 { didSet { applyTransforms() } }
    var flipH: Bool = false { didSet { applyTransforms() } }
    var aspectMode: VideoAspectMode = .fit {
        didSet {
            playerLayer.videoGravity = aspectMode.gravity
            updateCropOverlay()
        }
    }
    var cropPreset: VideoCropPreset = .full { didSet { updateCropOverlay() } }
    var showCropGuide: Bool = false { didSet { updateCropOverlay() } }
    var naturalSize: CGSize = CGSize(width: 1920, height: 1080) { didSet { updateCropOverlay() } }

    var onSeekDelta: ((Double) -> Void)?
    var onTogglePlay: (() -> Void)?
    var onToggleFullscreen: (() -> Void)?
    var onZoomChanged: ((CGFloat) -> Void)?
    var onKeyEvent: ((NSEvent) -> Bool)?
    var onMouseActivity: (() -> Void)?
    var onDropSubtitleURL: ((URL) -> Void)?
    var onContextMenu: (() -> NSMenu?)?

    private var dragStartPoint: CGPoint?
    private var dragStartPan: CGPoint = .zero
    private var didDrag = false
    private var toastWorkItem: DispatchWorkItem?

    override var acceptsFirstResponder: Bool { true }

    override init(frame frameRect: NSRect) {
        super.init(frame: frameRect)
        setup()
    }

    required init?(coder: NSCoder) {
        super.init(coder: coder)
        setup()
    }

    private func setup() {
        wantsLayer = true
        layerUsesCoreImageFilters = true
        layer?.backgroundColor = NSColor.black.cgColor
        layer?.masksToBounds = true
        registerForDraggedTypes([.fileURL])

        stageContainer.anchorPoint = CGPoint(x: 0.5, y: 0.5)
        playerLayer.videoGravity = .resizeAspect
        stageContainer.addSublayer(playerLayer)
        layer?.addSublayer(stageContainer)

        cropMaskLayer.fillRule = .evenOdd
        cropMaskLayer.fillColor = NSColor(white: 0, alpha: 0.55).cgColor
        cropMaskLayer.isHidden = true
        layer?.addSublayer(cropMaskLayer)

        cropBorderLayer.fillColor = nil
        cropBorderLayer.strokeColor = NSColor.systemYellow.withAlphaComponent(0.95).cgColor
        cropBorderLayer.lineWidth = 2
        cropBorderLayer.isHidden = true
        layer?.addSublayer(cropBorderLayer)

        addSubview(subtitleLabel)
        addSubview(toastLabel)
        NSLayoutConstraint.activate([
            subtitleLabel.centerXAnchor.constraint(equalTo: centerXAnchor),
            subtitleLabel.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -116),
            subtitleLabel.widthAnchor.constraint(lessThanOrEqualTo: widthAnchor, constant: -48),

            toastLabel.centerXAnchor.constraint(equalTo: centerXAnchor),
            toastLabel.centerYAnchor.constraint(equalTo: centerYAnchor),
            toastLabel.widthAnchor.constraint(greaterThanOrEqualToConstant: 120),
            toastLabel.heightAnchor.constraint(equalToConstant: 36),
        ])

        let mag = NSMagnificationGestureRecognizer(target: self, action: #selector(handleMagnify(_:)))
        addGestureRecognizer(mag)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseMoved, .activeInKeyWindow], owner: self, userInfo: nil))
    }

    override func mouseMoved(with event: NSEvent) {
        onMouseActivity?()
    }

    override func menu(for event: NSEvent) -> NSMenu? {
        onContextMenu?()
    }

    // Drag & Drop external subtitles directly onto video (Seret UX)
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation {
        guard let urls = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: nil) as? [URL],
              urls.contains(where: { VideoSubtitleLoader.extensions.contains($0.pathExtension.lowercased()) }) else {
            return []
        }
        return .copy
    }

    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        guard let urls = sender.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: nil) as? [URL],
              let sub = urls.first(where: { VideoSubtitleLoader.extensions.contains($0.pathExtension.lowercased()) }) else {
            return false
        }
        onDropSubtitleURL?(sub)
        return true
    }

    override func layout() {
        super.layout()
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        stageContainer.bounds = bounds
        stageContainer.position = CGPoint(x: bounds.midX, y: bounds.midY)
        playerLayer.frame = stageContainer.bounds
        cropMaskLayer.frame = bounds
        cropBorderLayer.frame = bounds
        CATransaction.commit()
        clampPan()
        applyTransforms()
        updateCropOverlay()
    }

    func resetView() {
        zoomScale = 1.0
        panOffset = .zero
        showToast("Zoom 100%")
    }

    /// Returns the normalized visible crop rect in video coordinates when zoomed in (> 100%).
    var visibleNormalizedCropRect: CGRect? {
        guard zoomScale > 1.01, bounds.width > 1, bounds.height > 1 else { return nil }
        let w = 1.0 / zoomScale
        let h = 1.0 / zoomScale
        let nx = 0.5 - (w / 2.0) - (panOffset.x / (bounds.width * zoomScale))
        let ny = 0.5 - (h / 2.0) + (panOffset.y / (bounds.height * zoomScale))
        return CGRect(
            x: max(0, min(1.0 - w, nx)),
            y: max(0, min(1.0 - h, ny)),
            width: w,
            height: h
        )
    }

    func applyColorPreview(brightness: Float, contrast: Float, saturation: Float, filter: VideoColorFilter) {
        var filters: [CIFilter] = []
        if abs(brightness) >= 0.01 || abs(contrast - 1.0) >= 0.01 || abs(saturation - 1.0) >= 0.01 {
            if let f = CIFilter(name: "CIColorControls") {
                f.setValue(brightness, forKey: kCIInputBrightnessKey)
                f.setValue(contrast, forKey: kCIInputContrastKey)
                f.setValue(saturation, forKey: kCIInputSaturationKey)
                filters.append(f)
            }
        }
        switch filter {
        case .none: break
        case .bw:
            if let f = CIFilter(name: "CIPhotoEffectMono") { filters.append(f) }
        case .warm:
            if let f = CIFilter(name: "CITemperatureAndTint") {
                f.setValue(CIVector(x: 6500, y: 0), forKey: "inputNeutral")
                f.setValue(CIVector(x: 5200, y: 0), forKey: "inputTargetNeutral")
                filters.append(f)
            }
        case .cinema:
            if let f = CIFilter(name: "CIColorControls") {
                f.setValue(1.12, forKey: kCIInputContrastKey)
                f.setValue(0.85, forKey: kCIInputSaturationKey)
                filters.append(f)
            }
        }
        playerLayer.filters = filters.isEmpty ? nil : filters
    }

    func showToast(_ message: String) {
        toastWorkItem?.cancel()
        toastLabel.stringValue = "  \(message)  "
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.1
            toastLabel.animator().alphaValue = 1.0
        }
        let item = DispatchWorkItem { [weak self] in
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.28
                self?.toastLabel.animator().alphaValue = 0.0
            }
        }
        toastWorkItem = item
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.85, execute: item)
    }

    private func clampPan() {
        let maxX = max(0, (bounds.width * (zoomScale - 1.0)) / 2.0)
        let maxY = max(0, (bounds.height * (zoomScale - 1.0)) / 2.0)
        let cx = max(-maxX, min(maxX, panOffset.x))
        let cy = max(-maxY, min(maxY, panOffset.y))
        if cx != panOffset.x || cy != panOffset.y {
            panOffset = CGPoint(x: cx, y: cy)
        }
    }

    private func applyTransforms() {
        CATransaction.begin()
        CATransaction.setDisableActions(true)
        var t = CATransform3DIdentity
        t = CATransform3DTranslate(t, panOffset.x, panOffset.y, 0)
        let sx = flipH ? -zoomScale : zoomScale
        t = CATransform3DScale(t, sx, zoomScale, 1)
        if rotationDeg != 0 {
            let rad = CGFloat(-rotationDeg) * .pi / 180.0
            t = CATransform3DRotate(t, rad, 0, 0, 1)
        }
        stageContainer.transform = t
        CATransaction.commit()
    }

    private func updateCropOverlay() {
        let visible = showCropGuide || cropPreset != .full
        cropMaskLayer.isHidden = !visible
        cropBorderLayer.isHidden = !visible
        guard visible, bounds.width > 10, bounds.height > 10 else { return }

        let vr = playerLayer.videoRect.isEmpty ? bounds : playerLayer.videoRect
        let aspect = naturalSize.height > 0 ? (naturalSize.width / naturalSize.height) : (vr.width / max(1, vr.height))
        let norm = cropPreset.normalizedRect(for: aspect)
        let cropRect = CGRect(
            x: vr.origin.x + norm.origin.x * vr.width,
            y: vr.origin.y + norm.origin.y * vr.height,
            width: norm.width * vr.width,
            height: norm.height * vr.height
        )

        let outer = CGMutablePath()
        outer.addRect(bounds)
        outer.addRect(cropRect)
        cropMaskLayer.path = outer

        let border = CGMutablePath()
        border.addRect(cropRect)
        for i in 1...2 {
            let f = CGFloat(i) / 3.0
            border.move(to: CGPoint(x: cropRect.minX + cropRect.width * f, y: cropRect.minY))
            border.addLine(to: CGPoint(x: cropRect.minX + cropRect.width * f, y: cropRect.maxY))
            border.move(to: CGPoint(x: cropRect.minX, y: cropRect.minY + cropRect.height * f))
            border.addLine(to: CGPoint(x: cropRect.maxX, y: cropRect.minY + cropRect.height * f))
        }
        cropBorderLayer.path = border
    }

    @objc private func handleMagnify(_ gesture: NSMagnificationGestureRecognizer) {
        if gesture.state == .changed {
            zoomScale *= (1.0 + gesture.magnification)
            gesture.magnification = 0
        }
    }

    override func scrollWheel(with event: NSEvent) {
        if abs(event.scrollingDeltaY) > 0.1 {
            let factor: CGFloat = event.scrollingDeltaY > 0 ? 1.05 : 0.95
            zoomScale *= factor
        }
    }

    override func mouseDown(with event: NSEvent) {
        window?.makeFirstResponder(self)
        onMouseActivity?()
        didDrag = false
        dragStartPoint = convert(event.locationInWindow, from: nil)
        dragStartPan = panOffset
    }

    override func mouseDragged(with event: NSEvent) {
        guard zoomScale > 1.01, let start = dragStartPoint else { return }
        let cur = convert(event.locationInWindow, from: nil)
        let dx = cur.x - start.x
        let dy = cur.y - start.y
        if hypot(dx, dy) > 3 { didDrag = true }
        panOffset = CGPoint(x: dragStartPan.x + dx, y: dragStartPan.y + dy)
    }

    override func mouseUp(with event: NSEvent) {
        defer { dragStartPoint = nil }
        guard !didDrag else { return }
        let pt = convert(event.locationInWindow, from: nil)
        if event.clickCount == 2 {
            if pt.x < bounds.width * 0.35 {
                onSeekDelta?(-10)
                showToast("↺  −10 s")
            } else if pt.x > bounds.width * 0.65 {
                onSeekDelta?(10)
                showToast("+10 s  ↻")
            } else {
                onToggleFullscreen?()
            }
        }
    }

    override func keyDown(with event: NSEvent) {
        if onKeyEvent?(event) == true { return }
        super.keyDown(with: event)
    }
}

// MARK: - VideoWindowController

final class VideoWindowController: NSWindowController, NSWindowDelegate, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    static var controllers: [VideoWindowController] = []

    let sourceURL: URL
    private var playableURL: URL
    private var temporaryPlayableURL: URL?

    private var player: AVPlayer?
    private var timeObserver: Any?
    private var duration: Double = 0
    private var naturalSize: CGSize = CGSize(width: 1920, height: 1080)
    private var isScrubbing = false
    private var playbackRate: Float = 1.0

    // Seek Undo/Redo stack (Seret ⌘Z / ⇧⌘Z)
    private var seekUndoStack: [Double] = []
    private var seekRedoStack: [Double] = []

    // Instant Borderless Fullscreen (Seret F / G)
    private var isInstantFullscreen = false
    private var savedWindowFrame: NSRect = .zero
    private var savedStyleMask: NSWindow.StyleMask = []
    private var currentScreenIndex = 0

    // Auto-hide HUD in Watch mode
    private var hudHideWorkItem: DispatchWorkItem?
    private var hudHidden = false

    private var plan = VideoEditPlan()
    private var activeMode: VideoEditorMode = .watch

    // Subtitles
    private var discoveredSubURLs: [URL] = []
    private var activeSubtitleURL: URL?
    private var subtitleTrack: VideoSubtitleTrack?
    private var filteredCues: [VideoSubtitleCue] = []
    private var subtitlesEnabled = true
    private var subtitleOffset: Double = 0

    // Audio tracks
    private var audioOptions: [AVMediaSelectionOption] = []
    private var selectedAudioIndex = 0

    // UI Elements
    private let stageView = VideoStageView()
    private let topBar = NSVisualEffectView()
    private let modeSegment = NSSegmentedControl(labels: VideoEditorMode.allCases.map(\.title), trackingMode: .selectOne, target: nil, action: nil)
    private let zoomResetBtn = NSButton(title: "100%", target: nil, action: nil)
    private let aspectPopup = NSPopUpButton(frame: .zero, pullsDown: false)

    private let bottomBar = NSVisualEffectView()
    private let scrubBar = VideoScrubBarView()
    private let currentTimeLabel = NSTextField(labelWithString: "00:00")
    private let durationLabel = NSTextField(labelWithString: "00:00")
    private let playButton = NSButton(title: "", target: nil, action: nil)
    private let muteButton = NSButton(title: "", target: nil, action: nil)
    private let volumeMiniSlider = NSSlider(value: 1, minValue: 0, maxValue: 1, target: nil, action: nil)
    private let speedPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let statusBadge = NSTextField(labelWithString: L("Stream Copy"))

    // Mode sub-panels
    private let modePanelContainer = NSView()
    private var modePanels: [VideoEditorMode: NSView] = [:]

    // Watch mode controls
    private let subTrackPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let subOffsetLabel = NSTextField(labelWithString: "0.0s")
    private let audioTrackPopup = NSPopUpButton(frame: .zero, pullsDown: false)

    // Trim mode controls
    private let trimInfoLabel = NSTextField(labelWithString: L("In: 00:00  •  Out: End"))
    private let cutInfoLabel = NSTextField(labelWithString: L("Cut: None"))

    // Merge mode controls
    private let mergeInfoLabel = NSTextField(labelWithString: L("1 clip in queue"))

    // Audio mode controls
    private let audioMuteCheck = NSButton(checkboxWithTitle: "Mute Audio", target: nil, action: nil)
    private let audioVolSlider = NSSlider(value: 1.0, minValue: 0, maxValue: 2.0, target: nil, action: nil)
    private let audioVolLabel = NSTextField(labelWithString: "100%")
    private let audioSpeedSegment = NSSegmentedControl(labels: ["0.25×", "0.5×", "1×", "1.5×", "2×", "4×"], trackingMode: .selectOne, target: nil, action: nil)

    // Color mode controls
    private let colorFilterSegment = NSSegmentedControl(labels: VideoColorFilter.allCases.map(\.rawValue), trackingMode: .selectOne, target: nil, action: nil)
    private let brightSlider = NSSlider(value: 0, minValue: -0.5, maxValue: 0.5, target: nil, action: nil)
    private let contrastSlider = NSSlider(value: 1, minValue: 0.5, maxValue: 1.5, target: nil, action: nil)
    private let satSlider = NSSlider(value: 1, minValue: 0, maxValue: 2.0, target: nil, action: nil)

    // Right Inspector (collapsed by default for clean Seret cinema look)
    private let inspectorView = NSVisualEffectView()
    private var inspectorWidthConstraint: NSLayoutConstraint!
    private var inspectorVisible = false
    private let subSearchField = NSSearchField()
    private let cueTable = NSTableView()
    private let mediaInfoLabel = NSTextField(wrappingLabelWithString: "")
    private let exportPresetPopup = NSPopUpButton(frame: .zero, pullsDown: false)
    private let exportModeLabel = NSTextField(labelWithString: L("Fast Lossless Stream Copy"))
    private let exportBtn = NSButton(title: L("Export Video…"), target: nil, action: nil)
    private let exportSpinner = NSProgressIndicator()

    // MARK: - Open Entry Point

    @discardableResult
    static func open(url: URL) -> VideoWindowController {
        if let existing = controllers.first(where: { $0.sourceURL.standardizedFileURL == url.standardizedFileURL }) {
            existing.showWindow(nil)
            return existing
        }
        let vc = VideoWindowController(url: url)
        controllers.append(vc)
        vc.showWindow(nil)
        return vc
    }

    init(url: URL) {
        self.sourceURL = url
        self.playableURL = url
        let window = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1180, height: 740),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        window.title = url.lastPathComponent
        window.titlebarAppearsTransparent = true
        window.appearance = NSAppearance(named: .darkAqua)
        window.backgroundColor = .black
        window.minSize = NSSize(width: 780, height: 500)
        window.center()
        super.init(window: window)
        window.delegate = self

        buildUI()
        wireStageCallbacks()
        discoverSubtitles()
        loadMedia()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func windowWillClose(_ notification: Notification) {
        saveResumeState()
        if isInstantFullscreen { exitInstantFullscreen() }
        hudHideWorkItem?.cancel()
        if let obs = timeObserver {
            player?.removeTimeObserver(obs)
            timeObserver = nil
        }
        player?.pause()
        player = nil
        if let tmp = temporaryPlayableURL {
            try? FileManager.default.removeItem(at: tmp)
            temporaryPlayableURL = nil
        }
        VideoWindowController.controllers.removeAll { $0 === self }
    }

    private func saveResumeState() {
        guard duration > 5 else { return }
        let pos = currentSeconds()
        let savedPos = (pos > duration - 4) ? 0 : pos
        VideoResumeStore.save(VideoResumeRecord(
            seconds: savedPos,
            subtitlePath: activeSubtitleURL?.path,
            subtitleOffset: subtitleOffset,
            audioTrackIndex: selectedAudioIndex,
            updatedAt: Date().timeIntervalSince1970
        ), for: sourceURL)
    }

    // MARK: - UI Construction

    private func buildUI() {
        guard let root = window?.contentView else { return }
        root.wantsLayer = true
        root.layer?.backgroundColor = NSColor.black.cgColor

        // Stage fills the entire window (overlay HUDs float on top like Seret!)
        stageView.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stageView)

        // Right Inspector
        inspectorView.material = .sidebar
        inspectorView.blendingMode = .withinWindow
        inspectorView.state = .active
        inspectorView.isHidden = true
        inspectorView.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(inspectorView)
        buildInspector()

        // Top Floating Bar
        topBar.material = .hudWindow
        topBar.blendingMode = .withinWindow
        topBar.state = .active
        topBar.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(topBar)

        modeSegment.selectedSegment = 0
        modeSegment.target = self
        modeSegment.action = #selector(modeChanged(_:))
        modeSegment.segmentStyle = .texturedRounded

        let zoomOutBtn = makeIconButton("minus.magnifyingglass", tooltip: "Zoom Out (-)", action: #selector(zoomOutAction))
        zoomResetBtn.bezelStyle = .rounded
        zoomResetBtn.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        zoomResetBtn.target = self
        zoomResetBtn.action = #selector(zoomResetAction)
        zoomResetBtn.toolTip = L("Reset Zoom (⌘0 / R)")
        let zoomInBtn = makeIconButton("plus.magnifyingglass", tooltip: "Zoom In (+)", action: #selector(zoomInAction))

        VideoAspectMode.allCases.forEach { aspectPopup.addItem(withTitle: $0.title) }
        aspectPopup.target = self
        aspectPopup.action = #selector(aspectChanged(_:))

        let photoBtn = NSButton(title: L("Photo"), image: NSImage(systemSymbolName: "camera", accessibilityDescription: "Photo") ?? NSImage(), target: self, action: #selector(captureFrameAction))
        photoBtn.bezelStyle = .rounded
        photoBtn.imagePosition = .imageLeading
        photoBtn.toolTip = L("Open Frame in IMG42 (S) • Save Frame (⌘E)")

        let topExportBtn = NSButton(title: L("Export…"), image: NSImage(systemSymbolName: "square.and.arrow.up", accessibilityDescription: "Export") ?? NSImage(), target: self, action: #selector(exportVideoAction))
        topExportBtn.bezelStyle = .rounded
        topExportBtn.imagePosition = .imageLeading

        let inspBtn = makeIconButton("sidebar.right", tooltip: "Toggle Inspector (⌘I)", action: #selector(toggleInspectorAction))

        let topStack = NSStackView(views: [modeSegment, NSView(), zoomOutBtn, zoomResetBtn, zoomInBtn, aspectPopup, photoBtn, topExportBtn, inspBtn])
        topStack.orientation = .horizontal
        topStack.spacing = 8
        topStack.alignment = .centerY
        topStack.translatesAutoresizingMaskIntoConstraints = false
        topBar.addSubview(topStack)

        // Bottom Floating Cinema HUD
        bottomBar.material = .hudWindow
        bottomBar.blendingMode = .withinWindow
        bottomBar.state = .active
        bottomBar.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(bottomBar)
        buildBottomHUD()

        inspectorWidthConstraint = inspectorView.widthAnchor.constraint(equalToConstant: 0)

        NSLayoutConstraint.activate([
            inspectorView.topAnchor.constraint(equalTo: root.topAnchor, constant: 70),
            inspectorView.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            inspectorView.bottomAnchor.constraint(equalTo: bottomBar.topAnchor),
            inspectorWidthConstraint,

            stageView.topAnchor.constraint(equalTo: root.topAnchor),
            stageView.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            stageView.trailingAnchor.constraint(equalTo: inspectorView.leadingAnchor),
            stageView.bottomAnchor.constraint(equalTo: root.bottomAnchor),

            topBar.topAnchor.constraint(equalTo: root.topAnchor, constant: 28),
            topBar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            topBar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            topBar.heightAnchor.constraint(equalToConstant: 42),

            topStack.leadingAnchor.constraint(equalTo: topBar.leadingAnchor, constant: 12),
            topStack.trailingAnchor.constraint(equalTo: topBar.trailingAnchor, constant: -12),
            topStack.centerYAnchor.constraint(equalTo: topBar.centerYAnchor),

            bottomBar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            bottomBar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            bottomBar.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            bottomBar.heightAnchor.constraint(equalToConstant: 122),
        ])
    }

    private func buildBottomHUD() {
        currentTimeLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .semibold)
        durationLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        durationLabel.textColor = .secondaryLabelColor

        scrubBar.translatesAutoresizingMaskIntoConstraints = false
        scrubBar.heightAnchor.constraint(equalToConstant: 28).isActive = true
        scrubBar.onScrubBegan = { [weak self] in
            guard let self else { return }
            self.isScrubbing = true
            self.pushSeekUndo(self.currentSeconds())
        }
        scrubBar.onScrubTo = { [weak self] seconds in
            self?.seekRaw(to: seconds)
        }
        scrubBar.onScrubEnded = { [weak self] in
            self?.isScrubbing = false
        }

        let scrubRow = NSStackView(views: [currentTimeLabel, scrubBar, durationLabel])
        scrubRow.orientation = .horizontal
        scrubRow.spacing = 10
        scrubRow.alignment = .centerY
        scrubRow.translatesAutoresizingMaskIntoConstraints = false

        let back10 = makeIconButton("gobackward.10", tooltip: "Back 10s (J)", action: #selector(seekBack10))
        let prevFrame = makeIconButton("backward.frame", tooltip: "Previous Frame (,)", action: #selector(stepBackFrame))
        playButton.image = NSImage(systemSymbolName: "play.fill", accessibilityDescription: "Play")
        playButton.bezelStyle = .rounded
        playButton.target = self
        playButton.action = #selector(togglePlayAction)
        playButton.toolTip = L("Play / Pause (Space)")
        let nextFrame = makeIconButton("forward.frame", tooltip: "Next Frame (.)", action: #selector(stepForwardFrame))
        let fwd10 = makeIconButton("goforward.10", tooltip: "Forward 10s (L)", action: #selector(seekForward10))

        muteButton.image = NSImage(systemSymbolName: "speaker.wave.2.fill", accessibilityDescription: "Mute")
        muteButton.bezelStyle = .rounded
        muteButton.target = self
        muteButton.action = #selector(toggleMuteAction)
        volumeMiniSlider.target = self
        volumeMiniSlider.action = #selector(volumeMiniChanged(_:))
        volumeMiniSlider.widthAnchor.constraint(equalToConstant: 82).isActive = true

        ["0.25×", "0.5×", "1×", "1.25×", "1.5×", "2×", "4×"].forEach { speedPopup.addItem(withTitle: $0) }
        speedPopup.selectItem(at: 2)
        speedPopup.target = self
        speedPopup.action = #selector(speedPopupChanged(_:))

        let fsBtn = makeIconButton("arrow.up.left.and.arrow.down.right", tooltip: "Instant Fullscreen (F) • 2nd Screen (G)", action: #selector(toggleInstantFullscreenAction))

        statusBadge.font = .systemFont(ofSize: 11, weight: .medium)
        statusBadge.textColor = .systemGreen

        let transportRow = NSStackView(views: [back10, prevFrame, playButton, nextFrame, fwd10, NSView(), muteButton, volumeMiniSlider, speedPopup, fsBtn, statusBadge])
        transportRow.orientation = .horizontal
        transportRow.spacing = 6
        transportRow.alignment = .centerY
        transportRow.translatesAutoresizingMaskIntoConstraints = false

        modePanelContainer.translatesAutoresizingMaskIntoConstraints = false
        buildModePanels()

        bottomBar.addSubview(scrubRow)
        bottomBar.addSubview(transportRow)
        bottomBar.addSubview(modePanelContainer)

        NSLayoutConstraint.activate([
            scrubRow.topAnchor.constraint(equalTo: bottomBar.topAnchor, constant: 6),
            scrubRow.leadingAnchor.constraint(equalTo: bottomBar.leadingAnchor, constant: 14),
            scrubRow.trailingAnchor.constraint(equalTo: bottomBar.trailingAnchor, constant: -14),

            transportRow.topAnchor.constraint(equalTo: scrubRow.bottomAnchor, constant: 4),
            transportRow.leadingAnchor.constraint(equalTo: bottomBar.leadingAnchor, constant: 14),
            transportRow.trailingAnchor.constraint(equalTo: bottomBar.trailingAnchor, constant: -14),
            transportRow.heightAnchor.constraint(equalToConstant: 28),

            modePanelContainer.topAnchor.constraint(equalTo: transportRow.bottomAnchor, constant: 6),
            modePanelContainer.leadingAnchor.constraint(equalTo: bottomBar.leadingAnchor, constant: 14),
            modePanelContainer.trailingAnchor.constraint(equalTo: bottomBar.trailingAnchor, constant: -14),
            modePanelContainer.bottomAnchor.constraint(equalTo: bottomBar.bottomAnchor, constant: -8),
        ])
    }

    private func buildModePanels() {
        // 1. Watch
        subTrackPopup.target = self
        subTrackPopup.action = #selector(subTrackSelected(_:))
        let subMinus = NSButton(title: "−0.1s", target: self, action: #selector(subOffsetMinus))
        subMinus.bezelStyle = .rounded
        subOffsetLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        let subPlus = NSButton(title: "+0.1s", target: self, action: #selector(subOffsetPlus))
        subPlus.bezelStyle = .rounded
        audioTrackPopup.target = self
        audioTrackPopup.action = #selector(audioTrackSelected(_:))
        let watchStack = NSStackView(views: [
            NSTextField(labelWithString: L("Subtitles:")), subTrackPopup, subMinus, subOffsetLabel, subPlus,
            NSView(), NSTextField(labelWithString: L("Audio:")), audioTrackPopup
        ])
        watchStack.orientation = .horizontal
        watchStack.spacing = 6
        watchStack.alignment = .centerY
        registerModePanel(.watch, view: watchStack)

        // 2. Trim
        let setIn = NSButton(title: L("Set In"), target: self, action: #selector(setTrimInAction))
        let setOut = NSButton(title: L("Set Out"), target: self, action: #selector(setTrimOutAction))
        let cutStart = NSButton(title: L("Cut Start"), target: self, action: #selector(setCutStartAction))
        let cutEnd = NSButton(title: L("Cut End"), target: self, action: #selector(setCutEndAction))
        let clearTrim = NSButton(title: L("Reset Trim"), target: self, action: #selector(resetTrimAction))
        [setIn, setOut, cutStart, cutEnd, clearTrim].forEach { $0.bezelStyle = .rounded }
        trimInfoLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        cutInfoLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        cutInfoLabel.textColor = .systemOrange
        let trimStack = NSStackView(views: [setIn, setOut, trimInfoLabel, NSView(), cutStart, cutEnd, cutInfoLabel, clearTrim])
        trimStack.orientation = .horizontal
        trimStack.spacing = 6
        trimStack.alignment = .centerY
        registerModePanel(.trim, view: trimStack)

        // 3. Crop / Rotate
        var cropViews: [NSView] = [NSTextField(labelWithString: L("Frame:"))]
        for (i, preset) in VideoCropPreset.allCases.enumerated() {
            let b = NSButton(title: preset.rawValue, target: self, action: #selector(cropPresetClicked(_:)))
            b.tag = i
            b.bezelStyle = .rounded
            cropViews.append(b)
        }
        let rotBtn = NSButton(title: L("Rotate 90°"), target: self, action: #selector(rotate90Action))
        let flipBtn = NSButton(title: L("Flip H"), target: self, action: #selector(flipHAction))
        let resetGeo = NSButton(title: L("Reset"), target: self, action: #selector(resetGeometryAction))
        [rotBtn, flipBtn, resetGeo].forEach { $0.bezelStyle = .rounded }
        cropViews += [NSView(), rotBtn, flipBtn, resetGeo]
        let cropStack = NSStackView(views: cropViews)
        cropStack.orientation = .horizontal
        cropStack.spacing = 6
        cropStack.alignment = .centerY
        registerModePanel(.crop, view: cropStack)

        // 4. Merge
        let addClip = NSButton(title: L("+ Add Video…"), target: self, action: #selector(addMergeClipAction))
        let removeClip = NSButton(title: L("Remove Last"), target: self, action: #selector(removeLastClipAction))
        let clearClips = NSButton(title: L("Clear Extra"), target: self, action: #selector(clearMergeClipsAction))
        [addClip, removeClip, clearClips].forEach { $0.bezelStyle = .rounded }
        mergeInfoLabel.font = .systemFont(ofSize: 11, weight: .medium)
        let mergeStack = NSStackView(views: [addClip, removeClip, clearClips, NSView(), mergeInfoLabel])
        mergeStack.orientation = .horizontal
        mergeStack.spacing = 8
        mergeStack.alignment = .centerY
        registerModePanel(.merge, view: mergeStack)

        // 5. Audio / Speed
        audioMuteCheck.target = self
        audioMuteCheck.action = #selector(audioMuteCheckChanged(_:))
        audioVolSlider.target = self
        audioVolSlider.action = #selector(audioVolSliderChanged(_:))
        audioVolSlider.widthAnchor.constraint(equalToConstant: 110).isActive = true
        audioVolLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .medium)
        audioSpeedSegment.selectedSegment = 2
        audioSpeedSegment.target = self
        audioSpeedSegment.action = #selector(audioSpeedSegmentChanged(_:))
        let extractM4A = NSButton(title: L("Extract M4A…"), target: self, action: #selector(extractAudioAction))
        extractM4A.bezelStyle = .rounded
        let audioStack = NSStackView(views: [
            audioMuteCheck, NSTextField(labelWithString: L("Vol:")), audioVolSlider, audioVolLabel,
            NSView(), NSTextField(labelWithString: L("Speed:")), audioSpeedSegment, extractM4A
        ])
        audioStack.orientation = .horizontal
        audioStack.spacing = 6
        audioStack.alignment = .centerY
        registerModePanel(.audio, view: audioStack)

        // 6. Color
        colorFilterSegment.selectedSegment = 0
        colorFilterSegment.target = self
        colorFilterSegment.action = #selector(colorChanged(_:))
        [brightSlider, contrastSlider, satSlider].forEach {
            $0.target = self
            $0.action = #selector(colorChanged(_:))
            $0.widthAnchor.constraint(equalToConstant: 78).isActive = true
        }
        let resetColor = NSButton(title: L("Reset"), target: self, action: #selector(resetColorAction))
        resetColor.bezelStyle = .rounded
        let colorStack = NSStackView(views: [
            colorFilterSegment, NSView(),
            NSTextField(labelWithString: L("Bright")), brightSlider,
            NSTextField(labelWithString: L("Contrast")), contrastSlider,
            NSTextField(labelWithString: L("Sat")), satSlider, resetColor
        ])
        colorStack.orientation = .horizontal
        colorStack.spacing = 6
        colorStack.alignment = .centerY
        registerModePanel(.color, view: colorStack)

        showMode(.watch)
    }

    private func registerModePanel(_ mode: VideoEditorMode, view: NSView) {
        view.translatesAutoresizingMaskIntoConstraints = false
        modePanelContainer.addSubview(view)
        NSLayoutConstraint.activate([
            view.topAnchor.constraint(equalTo: modePanelContainer.topAnchor),
            view.bottomAnchor.constraint(equalTo: modePanelContainer.bottomAnchor),
            view.leadingAnchor.constraint(equalTo: modePanelContainer.leadingAnchor),
            view.trailingAnchor.constraint(equalTo: modePanelContainer.trailingAnchor),
        ])
        modePanels[mode] = view
    }

    private func buildInspector() {
        let titleSubs = NSTextField(labelWithString: L("Subtitles & Search"))
        titleSubs.font = .systemFont(ofSize: 12, weight: .semibold)
        titleSubs.textColor = .secondaryLabelColor

        subSearchField.placeholderString = L("Search dialogue…")
        subSearchField.delegate = self

        let colTime = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("time"))
        colTime.title = L("Time")
        colTime.width = 56
        let colText = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("text"))
        colText.title = L("Dialogue")
        colText.width = 185
        cueTable.addTableColumn(colTime)
        cueTable.addTableColumn(colText)
        cueTable.headerView = nil
        cueTable.rowHeight = 24
        cueTable.usesAlternatingRowBackgroundColors = false
        cueTable.backgroundColor = .clear
        cueTable.dataSource = self
        cueTable.delegate = self
        cueTable.target = self
        cueTable.action = #selector(cueTableClicked(_:))

        let scroll = NSScrollView()
        scroll.documentView = cueTable
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.translatesAutoresizingMaskIntoConstraints = false

        let titleExport = NSTextField(labelWithString: L("Export"))
        titleExport.font = .systemFont(ofSize: 12, weight: .semibold)
        titleExport.textColor = .secondaryLabelColor

        VideoExportPreset.allCases.forEach { exportPresetPopup.addItem(withTitle: $0.rawValue) }
        exportPresetPopup.target = self
        exportPresetPopup.action = #selector(exportPresetChanged(_:))

        exportModeLabel.font = .systemFont(ofSize: 11, weight: .regular)
        exportModeLabel.textColor = .systemGreen

        exportBtn.bezelStyle = .rounded
        exportBtn.keyEquivalent = ""
        exportBtn.target = self
        exportBtn.action = #selector(exportVideoAction)

        exportSpinner.style = .spinning
        exportSpinner.controlSize = .small
        exportSpinner.isDisplayedWhenStopped = false

        let exportActionRow = NSStackView(views: [exportBtn, exportSpinner])
        exportActionRow.orientation = .horizontal
        exportActionRow.spacing = 8

        mediaInfoLabel.font = .systemFont(ofSize: 11)
        mediaInfoLabel.textColor = .secondaryLabelColor
        mediaInfoLabel.stringValue = sourceURL.lastPathComponent

        let stack = NSStackView(views: [
            titleSubs, subSearchField, scroll,
            titleExport, exportPresetPopup, exportModeLabel, exportActionRow,
            mediaInfoLabel
        ])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 8
        stack.translatesAutoresizingMaskIntoConstraints = false
        inspectorView.addSubview(stack)

        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: inspectorView.topAnchor, constant: 12),
            stack.leadingAnchor.constraint(equalTo: inspectorView.leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(equalTo: inspectorView.trailingAnchor, constant: -12),
            stack.bottomAnchor.constraint(equalTo: inspectorView.bottomAnchor, constant: -12),
            subSearchField.widthAnchor.constraint(equalTo: stack.widthAnchor),
            scroll.widthAnchor.constraint(equalTo: stack.widthAnchor),
            scroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 200),
            exportPresetPopup.widthAnchor.constraint(equalTo: stack.widthAnchor),
            mediaInfoLabel.widthAnchor.constraint(equalTo: stack.widthAnchor),
        ])
    }

    private func makeIconButton(_ symbol: String, tooltip: String, action: Selector) -> NSButton {
        let b = NSButton(image: NSImage(systemSymbolName: symbol, accessibilityDescription: tooltip) ?? NSImage(), target: self, action: action)
        b.bezelStyle = .rounded
        b.toolTip = tooltip
        return b
    }

    // MARK: - Media Loading & Resume

    private func loadMedia() {
        stageView.showToast("Loading \(sourceURL.lastPathComponent)…")
        Task { @MainActor [weak self] in
            guard let vc = self else { return }
            do {
                let prepared = try await VideoTools.preparePlayableURL(for: vc.sourceURL)
                vc.playableURL = prepared.url
                if prepared.temporary { vc.temporaryPlayableURL = prepared.url }
                let asset = AVURLAsset(url: prepared.url)
                let dur = try await asset.load(.duration)
                vc.duration = max(0.01, CMTimeGetSeconds(dur))
                if let track = try? await asset.loadTracks(withMediaType: .video).first {
                    let size = try await track.load(.naturalSize)
                    let tx = try await track.load(.preferredTransform)
                    let rect = CGRect(origin: .zero, size: size).applying(tx)
                    vc.naturalSize = CGSize(width: abs(rect.width), height: abs(rect.height))
                    vc.stageView.naturalSize = vc.naturalSize
                }
                let item = AVPlayerItem(asset: asset)
                let p = AVPlayer(playerItem: item)
                vc.player = p
                vc.stageView.playerLayer.player = p

                vc.scrubBar.duration = vc.duration
                vc.durationLabel.stringValue = VideoTools.formatTime(vc.duration)
                vc.updateMediaInfo()
                vc.populateAudioTracks(asset: asset, item: item)

                // Restore previous playback position & subtitles if available (Seret UX)
                if let resume = VideoResumeStore.load(for: vc.sourceURL) {
                    if let subPath = resume.subtitlePath {
                        let subURL = URL(fileURLWithPath: subPath)
                        if FileManager.default.fileExists(atPath: subPath) {
                            vc.loadSubtitleURL(subURL)
                        }
                    }
                    vc.subtitleOffset = resume.subtitleOffset
                    vc.subOffsetLabel.stringValue = String(format: "%+.1fs", vc.subtitleOffset)
                    vc.selectedAudioIndex = resume.audioTrackIndex
                    if resume.seconds > 2.0 && resume.seconds < vc.duration - 4.0 {
                        vc.seekRaw(to: resume.seconds)
                        vc.stageView.showToast("Resumed at \(VideoTools.formatTime(resume.seconds))")
                    }
                }

                vc.timeObserver = p.addPeriodicTimeObserver(forInterval: CMTime(seconds: 0.1, preferredTimescale: 600), queue: .main) { [weak vc] time in
                    vc?.onTimeTick(CMTimeGetSeconds(time))
                }
                p.play()
                p.rate = vc.playbackRate
                vc.updatePlayButton()
                vc.scheduleHUDAutoHide()
            } catch {
                let alert = NSAlert(error: error)
                alert.runModal()
            }
        }
    }

    private func populateAudioTracks(asset: AVAsset, item: AVPlayerItem) {
        audioTrackPopup.removeAllItems()
        audioOptions = []
        Task { @MainActor [weak self] in
            guard let vc = self else { return }
            guard let group = try? await asset.loadMediaSelectionGroup(for: .audible) else {
                vc.audioTrackPopup.addItem(withTitle: L("Default"))
                return
            }
            vc.audioOptions = group.options
            if vc.audioOptions.isEmpty {
                vc.audioTrackPopup.addItem(withTitle: L("Default"))
            } else {
                for (i, opt) in vc.audioOptions.enumerated() {
                    let name = opt.displayName.isEmpty ? "Track \(i + 1)" : opt.displayName
                    vc.audioTrackPopup.addItem(withTitle: name)
                }
                if vc.audioOptions.indices.contains(vc.selectedAudioIndex) {
                    item.select(vc.audioOptions[vc.selectedAudioIndex], in: group)
                    vc.audioTrackPopup.selectItem(at: vc.selectedAudioIndex)
                } else if let current = item.currentMediaSelection.selectedMediaOption(in: group),
                          let idx = vc.audioOptions.firstIndex(of: current) {
                    vc.selectedAudioIndex = idx
                    vc.audioTrackPopup.selectItem(at: idx)
                }
            }
        }
    }

    private func discoverSubtitles() {
        discoveredSubURLs = VideoSubtitleLoader.autoDiscover(for: sourceURL)
        rebuildSubtitleMenu()
        if let first = discoveredSubURLs.first {
            loadSubtitleURL(first)
        }
    }

    private func loadSubtitleURL(_ url: URL) {
        guard let track = VideoSubtitleLoader.load(url: url) else { return }
        if !discoveredSubURLs.contains(url) { discoveredSubURLs.append(url) }
        rebuildSubtitleMenu()
        if let i = discoveredSubURLs.firstIndex(of: url) { subTrackPopup.selectItem(at: i + 1) }
        activeSubtitleURL = url
        subtitleTrack = track
        subtitlesEnabled = true
        filteredCues = track.cues
        cueTable.reloadData()
        onTimeTick(currentSeconds())
    }

    private func rebuildSubtitleMenu() {
        subTrackPopup.removeAllItems()
        subTrackPopup.addItem(withTitle: L("Off"))
        for url in discoveredSubURLs {
            subTrackPopup.addItem(withTitle: url.lastPathComponent)
        }
        subTrackPopup.addItem(withTitle: L("Load Subtitles…"))
    }

    // MARK: - HUD Auto-Hide (Clean Cinema Feel)

    private func revealHUD() {
        hudHideWorkItem?.cancel()
        if hudHidden {
            hudHidden = false
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.16
                topBar.animator().alphaValue = 1
                bottomBar.animator().alphaValue = 1
            }
        }
        scheduleHUDAutoHide()
    }

    private func scheduleHUDAutoHide() {
        hudHideWorkItem?.cancel()
        guard activeMode == .watch, !inspectorVisible, (player?.rate ?? 0) > 0 else { return }
        let work = DispatchWorkItem { [weak self] in
            guard let self, self.activeMode == .watch, !self.inspectorVisible, (self.player?.rate ?? 0) > 0, !self.isScrubbing else { return }
            self.hudHidden = true
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.35
                self.topBar.animator().alphaValue = 0
                self.bottomBar.animator().alphaValue = 0
            }
        }
        hudHideWorkItem = work
        DispatchQueue.main.asyncAfter(deadline: .now() + 2.4, execute: work)
    }

    // MARK: - Playback & Seek Undo

    private func onTimeTick(_ seconds: Double) {
        guard seconds.isFinite else { return }
        if !isScrubbing { scrubBar.currentTime = seconds }
        currentTimeLabel.stringValue = VideoTools.formatTime(seconds)

        if plan.hasMiddleCut, let a = plan.cutStart, let b = plan.cutEnd, seconds >= a, seconds < b, (player?.rate ?? 0) > 0 {
            seekRaw(to: b)
            return
        }
        if subtitlesEnabled, let text = subtitleTrack?.activeText(atSeconds: seconds, offsetSeconds: subtitleOffset), !text.isEmpty {
            stageView.subtitleLabel.stringValue = "  \(text)  "
            stageView.subtitleLabel.isHidden = false
        } else {
            stageView.subtitleLabel.isHidden = true
        }
    }

    private func currentSeconds() -> Double {
        guard let t = player?.currentTime() else { return 0 }
        let s = CMTimeGetSeconds(t)
        return s.isFinite ? max(0, s) : 0
    }

    private func pushSeekUndo(_ fromSeconds: Double) {
        if let last = seekUndoStack.last, abs(last - fromSeconds) < 0.8 { return }
        seekUndoStack.append(fromSeconds)
        if seekUndoStack.count > 40 { seekUndoStack.removeFirst() }
        seekRedoStack.removeAll()
    }

    private func seek(to seconds: Double, recordUndo: Bool = true) {
        if recordUndo { pushSeekUndo(currentSeconds()) }
        seekRaw(to: seconds)
    }

    private func seekRaw(to seconds: Double) {
        let clamped = max(0, min(duration, seconds))
        player?.seek(to: CMTime(seconds: clamped, preferredTimescale: 600), toleranceBefore: .zero, toleranceAfter: .zero)
        scrubBar.currentTime = clamped
        currentTimeLabel.stringValue = VideoTools.formatTime(clamped)
    }

    private func undoSeek() {
        guard let prev = seekUndoStack.popLast() else { return }
        seekRedoStack.append(currentSeconds())
        seekRaw(to: prev)
        stageView.showToast("Undo Seek → \(VideoTools.formatTime(prev))")
    }

    private func redoSeek() {
        guard let next = seekRedoStack.popLast() else { return }
        seekUndoStack.append(currentSeconds())
        seekRaw(to: next)
        stageView.showToast("Redo Seek → \(VideoTools.formatTime(next))")
    }

    // MARK: - Instant Borderless Fullscreen (F) & Second Screen (G)

    @objc private func toggleInstantFullscreenAction() {
        if isInstantFullscreen {
            exitInstantFullscreen()
        } else {
            enterInstantFullscreen(on: window?.screen ?? NSScreen.main)
        }
    }

    private func cycleSecondScreenFullscreen() {
        let screens = NSScreen.screens
        guard screens.count > 1 else {
            toggleInstantFullscreenAction()
            return
        }
        currentScreenIndex = (currentScreenIndex + 1) % screens.count
        let target = screens[currentScreenIndex]
        if isInstantFullscreen {
            window?.setFrame(target.frame, display: true, animate: false)
        } else {
            enterInstantFullscreen(on: target)
        }
        stageView.showToast("Display \(currentScreenIndex + 1) / \(screens.count)")
    }

    private func enterInstantFullscreen(on screen: NSScreen?) {
        guard let win = window, let scr = screen else { return }
        savedWindowFrame = win.frame
        savedStyleMask = win.styleMask
        isInstantFullscreen = true
        win.styleMask = [.borderless]
        win.level = .normal
        NSApp.presentationOptions = [.autoHideMenuBar, .autoHideDock]
        win.setFrame(scr.frame, display: true, animate: false)
        win.makeKeyAndOrderFront(nil)
        win.makeFirstResponder(stageView)
        scheduleHUDAutoHide()
    }

    private func exitInstantFullscreen() {
        guard let win = window, isInstantFullscreen else { return }
        isInstantFullscreen = false
        NSApp.presentationOptions = []
        win.styleMask = savedStyleMask.isEmpty ? [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView] : savedStyleMask
        win.titlebarAppearsTransparent = true
        win.setFrame(savedWindowFrame, display: true, animate: false)
        revealHUD()
    }

    // MARK: - Stage Callbacks, Context Menu & Keyboard Shortcuts

    private func wireStageCallbacks() {
        stageView.onSeekDelta = { [weak self] delta in
            guard let self else { return }
            self.seek(to: self.currentSeconds() + delta)
        }
        stageView.onTogglePlay = { [weak self] in self?.togglePlayAction() }
        stageView.onToggleFullscreen = { [weak self] in self?.toggleInstantFullscreenAction() }
        stageView.onZoomChanged = { [weak self] z in
            self?.zoomResetBtn.title = "\(Int((z * 100).rounded()))%"
        }
        stageView.onMouseActivity = { [weak self] in self?.revealHUD() }
        stageView.onDropSubtitleURL = { [weak self] url in
            self?.loadSubtitleURL(url)
            self?.stageView.showToast("Subtitles: \(url.lastPathComponent)")
        }
        stageView.onContextMenu = { [weak self] in self?.buildContextMenu() }
        stageView.onKeyEvent = { [weak self] event in
            guard let self else { return false }
            return self.handleKeyDown(event)
        }
    }

    private func buildContextMenu() -> NSMenu {
        let menu = NSMenu(title: L("Video"))
        menu.addItem(withTitle: (player?.rate ?? 0) > 0 ? "Pause (Space)" : "Play (Space)", action: #selector(togglePlayAction), keyEquivalent: "")
        menu.addItem(.separator())

        // Audio tracks submenu
        let audioItem = NSMenuItem(title: L("Audio Track"), action: nil, keyEquivalent: "")
        let audioSub = NSMenu()
        if audioOptions.isEmpty {
            audioSub.addItem(withTitle: L("Default"), action: nil, keyEquivalent: "").isEnabled = false
        } else {
            for (i, opt) in audioOptions.enumerated() {
                let it = NSMenuItem(title: opt.displayName.isEmpty ? "Track \(i + 1)" : opt.displayName, action: #selector(contextSelectAudio(_:)), keyEquivalent: "")
                it.tag = i
                it.state = (i == selectedAudioIndex) ? .on : .off
                it.target = self
                audioSub.addItem(it)
            }
        }
        audioItem.submenu = audioSub
        menu.addItem(audioItem)

        // Subtitles submenu
        let subItem = NSMenuItem(title: L("Subtitles"), action: nil, keyEquivalent: "")
        let subSub = NSMenu()
        let offItem = NSMenuItem(title: L("Off"), action: #selector(contextSelectSub(_:)), keyEquivalent: "")
        offItem.tag = 0
        offItem.state = (!subtitlesEnabled || subtitleTrack == nil) ? .on : .off
        offItem.target = self
        subSub.addItem(offItem)
        for (i, url) in discoveredSubURLs.enumerated() {
            let it = NSMenuItem(title: url.lastPathComponent, action: #selector(contextSelectSub(_:)), keyEquivalent: "")
            it.tag = i + 1
            it.state = (subtitlesEnabled && activeSubtitleURL == url) ? .on : .off
            it.target = self
            subSub.addItem(it)
        }
        subSub.addItem(.separator())
        let loadIt = NSMenuItem(title: L("Load Subtitles…"), action: #selector(contextSelectSub(_:)), keyEquivalent: "")
        loadIt.tag = discoveredSubURLs.count + 1
        loadIt.target = self
        subSub.addItem(loadIt)
        subItem.submenu = subSub
        menu.addItem(subItem)

        menu.addItem(.separator())
        let openFrame = NSMenuItem(title: L("Open Frame in IMG42 (S)"), action: #selector(captureFrameAction), keyEquivalent: "")
        openFrame.target = self
        menu.addItem(openFrame)
        let saveFrame = NSMenuItem(title: L("Save Frame as PNG/JPEG… (⌘E)"), action: #selector(saveFrameAsFileAction), keyEquivalent: "")
        saveFrame.target = self
        menu.addItem(saveFrame)
        menu.addItem(.separator())
        let fs = NSMenuItem(title: isInstantFullscreen ? "Exit Fullscreen (F)" : "Instant Fullscreen (F)", action: #selector(toggleInstantFullscreenAction), keyEquivalent: "")
        fs.target = self
        menu.addItem(fs)
        return menu
    }

    @objc private func contextSelectAudio(_ sender: NSMenuItem) {
        audioTrackPopup.selectItem(at: sender.tag)
        audioTrackSelected(audioTrackPopup)
    }

    @objc private func contextSelectSub(_ sender: NSMenuItem) {
        subTrackPopup.selectItem(at: sender.tag)
        subTrackSelected(subTrackPopup)
    }

    private func handleKeyDown(_ event: NSEvent) -> Bool {
        let chars = event.charactersIgnoringModifiers?.lowercased() ?? ""
        if event.modifierFlags.contains(.command) {
            if chars == "z" {
                if event.modifierFlags.contains(.shift) { redoSeek() } else { undoSeek() }
                return true
            }
            if chars == "e" { saveFrameAsFileAction(); return true }
            if chars == "i" { toggleInspectorAction(); return true }
            if chars == "0" { stageView.resetView(); return true }
            return false
        }
        switch event.keyCode {
        case 49: togglePlayAction(); return true // Space
        case 53: if isInstantFullscreen { exitInstantFullscreen(); return true } // Esc
        case 123: seek(to: currentSeconds() - 5); stageView.showToast("↺ −5 s"); return true // Left
        case 124: seek(to: currentSeconds() + 5); stageView.showToast("+5 s ↻"); return true // Right
        default: break
        }
        switch chars {
        case "k": togglePlayAction(); return true
        case "j": seek(to: currentSeconds() - 10); stageView.showToast("↺ −10 s"); return true
        case "l": seek(to: currentSeconds() + 10); stageView.showToast("+10 s ↻"); return true
        case ",": stepBackFrame(); return true
        case ".": stepForwardFrame(); return true
        case "[": stepPlaybackSpeed(delta: -1); return true
        case "]": stepPlaybackSpeed(delta: 1); return true
        case "m": toggleMuteAction(); return true
        case "c":
            subtitlesEnabled.toggle()
            stageView.showToast(subtitlesEnabled ? "Subtitles On" : "Subtitles Off")
            onTimeTick(currentSeconds())
            return true
        case "s": captureFrameAction(); return true
        case "r": stageView.resetView(); return true
        case "+", "=": zoomInAction(); return true
        case "-": zoomOutAction(); return true
        case "f": toggleInstantFullscreenAction(); return true
        case "g": cycleSecondScreenFullscreen(); return true
        case "0": seek(to: 0); stageView.showToast("0% (Start)"); return true
        case "1", "2", "3", "4", "5", "6", "7", "8", "9":
            if let d = Double(chars) { seek(to: duration * (d / 10.0)); stageView.showToast("\(Int(d * 10))%") }
            return true
        default: return false
        }
    }

    private func stepPlaybackSpeed(delta: Int) {
        let rates: [Float] = [0.25, 0.5, 1.0, 1.25, 1.5, 2.0, 4.0]
        let cur = rates.firstIndex(where: { abs($0 - playbackRate) < 0.05 }) ?? 2
        let next = max(0, min(rates.count - 1, cur + delta))
        speedPopup.selectItem(at: next)
        applyPlaybackSpeed(rates[next])
    }

    // MARK: - Actions

    private func updatePlayButton() {
        let playing = (player?.rate ?? 0) > 0
        playButton.image = NSImage(systemSymbolName: playing ? "pause.fill" : "play.fill", accessibilityDescription: playing ? "Pause" : "Play")
        if !playing { revealHUD() } else { scheduleHUDAutoHide() }
    }

    private func updatePlanStatus() {
        scrubBar.trimStart = plan.trimStart
        scrubBar.trimEnd = plan.trimEnd
        scrubBar.cutStart = plan.cutStart
        scrubBar.cutEnd = plan.cutEnd
        if plan.canStreamCopy {
            statusBadge.stringValue = "Stream Copy"
            statusBadge.textColor = .systemGreen
            exportModeLabel.stringValue = "Fast Lossless Stream Copy"
            exportModeLabel.textColor = .systemGreen
        } else {
            statusBadge.stringValue = "GPU Re-encode"
            statusBadge.textColor = .systemOrange
            exportModeLabel.stringValue = "Hardware GPU Re-encode"
            exportModeLabel.textColor = .systemOrange
        }
        let inStr = VideoTools.formatTime(plan.trimStart)
        let outStr = plan.trimEnd.map(VideoTools.formatTime) ?? "End"
        trimInfoLabel.stringValue = "In: \(inStr)  •  Out: \(outStr)"
        if let a = plan.cutStart, let b = plan.cutEnd, b > a + 0.2 {
            cutInfoLabel.stringValue = "Cut: \(VideoTools.formatTime(a))–\(VideoTools.formatTime(b))"
        } else if let a = plan.cutStart {
            cutInfoLabel.stringValue = "Cut Start: \(VideoTools.formatTime(a))…"
        } else {
            cutInfoLabel.stringValue = "Cut: None"
        }
        let totalClips = 1 + plan.extraClips.count
        mergeInfoLabel.stringValue = totalClips == 1 ? "1 clip (add more to merge)" : "\(totalClips) clips ready to merge"
    }

    private func updateMediaInfo() {
        let w = Int(naturalSize.width), h = Int(naturalSize.height)
        mediaInfoLabel.stringValue = "\(sourceURL.lastPathComponent)\n\(w)×\(h)  •  \(VideoTools.formatTime(duration))  •  \(sourceURL.pathExtension.uppercased())"
    }

    private func showMode(_ mode: VideoEditorMode) {
        activeMode = mode
        for (m, v) in modePanels { v.isHidden = (m != mode) }
        stageView.showCropGuide = (mode == .crop)
        revealHUD()
    }

    @objc private func modeChanged(_ sender: NSSegmentedControl) {
        if let m = VideoEditorMode(rawValue: sender.selectedSegment) { showMode(m) }
    }

    @objc private func zoomInAction() { stageView.zoomScale = min(4.0, stageView.zoomScale * 1.25) }
    @objc private func zoomOutAction() { stageView.zoomScale = max(1.0, stageView.zoomScale / 1.25) }
    @objc private func zoomResetAction() { stageView.resetView() }

    @objc private func aspectChanged(_ sender: NSPopUpButton) {
        if let m = VideoAspectMode(rawValue: sender.indexOfSelectedItem) {
            stageView.aspectMode = m
            stageView.showToast("Aspect: \(m.title)")
        }
    }

    @objc private func toggleInspectorAction() {
        inspectorVisible.toggle()
        inspectorWidthConstraint.constant = inspectorVisible ? 276 : 0
        inspectorView.isHidden = !inspectorVisible
        revealHUD()
    }

    @objc private func togglePlayAction() {
        guard let p = player else { return }
        if p.rate > 0 { p.pause() } else { p.play(); p.rate = playbackRate }
        updatePlayButton()
    }

    @objc private func seekBack10() { seek(to: currentSeconds() - 10); stageView.showToast("↺ −10 s") }
    @objc private func seekForward10() { seek(to: currentSeconds() + 10); stageView.showToast("+10 s ↻") }

    @objc private func stepBackFrame() {
        player?.pause()
        updatePlayButton()
        player?.currentItem?.step(byCount: -1)
    }

    @objc private func stepForwardFrame() {
        player?.pause()
        updatePlayButton()
        player?.currentItem?.step(byCount: 1)
    }

    @objc private func toggleMuteAction() {
        plan.mute.toggle()
        player?.isMuted = plan.mute
        audioMuteCheck.state = plan.mute ? .on : .off
        muteButton.image = NSImage(systemSymbolName: plan.mute ? "speaker.slash.fill" : "speaker.wave.2.fill", accessibilityDescription: "Mute")
        updatePlanStatus()
    }

    @objc private func volumeMiniChanged(_ sender: NSSlider) {
        let gain = VideoTools.perceptualGain(fromSlider: sender.doubleValue)
        player?.volume = gain
        plan.volume = gain
        audioVolSlider.doubleValue = Double(gain)
        audioVolLabel.stringValue = "\(Int((sender.doubleValue * 100).rounded()))%"
        updatePlanStatus()
    }

    @objc private func speedPopupChanged(_ sender: NSPopUpButton) {
        let rates: [Float] = [0.25, 0.5, 1.0, 1.25, 1.5, 2.0, 4.0]
        let r = rates[min(sender.indexOfSelectedItem, rates.count - 1)]
        applyPlaybackSpeed(r)
    }

    private func applyPlaybackSpeed(_ rate: Float) {
        playbackRate = rate
        plan.speed = rate
        if (player?.rate ?? 0) > 0 { player?.rate = rate }
        stageView.showToast("Speed \(String(format: "%g×", rate))")
        updatePlanStatus()
    }

    @objc private func subTrackSelected(_ sender: NSPopUpButton) {
        let idx = sender.indexOfSelectedItem
        if idx == 0 {
            subtitlesEnabled = false
            activeSubtitleURL = nil
            subtitleTrack = nil
            filteredCues = []
            cueTable.reloadData()
            stageView.subtitleLabel.isHidden = true
        } else if idx <= discoveredSubURLs.count {
            loadSubtitleURL(discoveredSubURLs[idx - 1])
        } else {
            let panel = NSOpenPanel()
            panel.allowedContentTypes = ["srt", "vtt", "ass", "ssa"].compactMap { UTType(filenameExtension: $0) }
            panel.message = "Choose a subtitle file (.srt, .vtt, .ass)"
            if panel.runModal() == .OK, let url = panel.url {
                loadSubtitleURL(url)
            } else {
                subTrackPopup.selectItem(at: subtitleTrack == nil ? 0 : 1)
            }
        }
    }

    @objc private func subOffsetMinus() {
        subtitleOffset -= 0.1
        subOffsetLabel.stringValue = String(format: "%+.1fs", subtitleOffset)
        onTimeTick(currentSeconds())
    }

    @objc private func subOffsetPlus() {
        subtitleOffset += 0.1
        subOffsetLabel.stringValue = String(format: "%+.1fs", subtitleOffset)
        onTimeTick(currentSeconds())
    }

    @objc private func audioTrackSelected(_ sender: NSPopUpButton) {
        let idx = sender.indexOfSelectedItem
        guard audioOptions.indices.contains(idx), let item = player?.currentItem else { return }
        selectedAudioIndex = idx
        Task { @MainActor [weak self] in
            guard let vc = self else { return }
            if let group = try? await item.asset.loadMediaSelectionGroup(for: .audible) {
                item.select(vc.audioOptions[idx], in: group)
            }
        }
    }

    @objc private func setTrimInAction() {
        plan.trimStart = currentSeconds()
        if let e = plan.trimEnd, e <= plan.trimStart { plan.trimEnd = nil }
        stageView.showToast("Trim In: \(VideoTools.formatTime(plan.trimStart))")
        updatePlanStatus()
    }

    @objc private func setTrimOutAction() {
        let now = currentSeconds()
        plan.trimEnd = max(plan.trimStart + 0.5, now)
        stageView.showToast("Trim Out: \(VideoTools.formatTime(plan.trimEnd!))")
        updatePlanStatus()
    }

    @objc private func setCutStartAction() {
        plan.cutStart = currentSeconds()
        if let b = plan.cutEnd, b <= plan.cutStart! { plan.cutEnd = nil }
        updatePlanStatus()
    }

    @objc private func setCutEndAction() {
        let now = currentSeconds()
        if let a = plan.cutStart, now > a + 0.2 {
            plan.cutEnd = now
            stageView.showToast("Cut \(VideoTools.formatTime(a))–\(VideoTools.formatTime(now))")
        }
        updatePlanStatus()
    }

    @objc private func resetTrimAction() {
        plan.trimStart = 0; plan.trimEnd = nil; plan.cutStart = nil; plan.cutEnd = nil
        updatePlanStatus()
    }

    @objc private func cropPresetClicked(_ sender: NSButton) {
        let all = VideoCropPreset.allCases
        guard all.indices.contains(sender.tag) else { return }
        plan.cropPreset = all[sender.tag]
        stageView.cropPreset = plan.cropPreset
        stageView.showToast("Crop \(plan.cropPreset.rawValue)")
        updatePlanStatus()
    }

    @objc private func rotate90Action() {
        plan.rotationDeg = (plan.rotationDeg + 90) % 360
        stageView.rotationDeg = plan.rotationDeg
        stageView.showToast("Rotate \(plan.rotationDeg)°")
        updatePlanStatus()
    }

    @objc private func flipHAction() {
        plan.flipH.toggle()
        stageView.flipH = plan.flipH
        stageView.showToast(plan.flipH ? "Flipped Horizontally" : "Normal Orientation")
        updatePlanStatus()
    }

    @objc private func resetGeometryAction() {
        plan.cropPreset = .full; plan.rotationDeg = 0; plan.flipH = false
        stageView.cropPreset = .full; stageView.rotationDeg = 0; stageView.flipH = false
        updatePlanStatus()
    }

    @objc private func addMergeClipAction() {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        panel.allowedContentTypes = ImageFormats.videoTypes
        panel.message = "Choose videos to append after \(sourceURL.lastPathComponent)"
        if panel.runModal() == .OK {
            plan.extraClips.append(contentsOf: panel.urls)
            updatePlanStatus()
        }
    }

    @objc private func removeLastClipAction() {
        if !plan.extraClips.isEmpty { plan.extraClips.removeLast() }
        updatePlanStatus()
    }

    @objc private func clearMergeClipsAction() {
        plan.extraClips.removeAll()
        updatePlanStatus()
    }

    @objc private func audioMuteCheckChanged(_ sender: NSButton) {
        plan.mute = (sender.state == .on)
        player?.isMuted = plan.mute
        muteButton.image = NSImage(systemSymbolName: plan.mute ? "speaker.slash.fill" : "speaker.wave.2.fill", accessibilityDescription: "Mute")
        updatePlanStatus()
    }

    @objc private func audioVolSliderChanged(_ sender: NSSlider) {
        let v = Float(sender.doubleValue)
        plan.volume = v
        player?.volume = min(1.0, v)
        volumeMiniSlider.doubleValue = VideoTools.sliderValue(fromGain: min(1.0, v))
        audioVolLabel.stringValue = "\(Int((v * 100).rounded()))%"
        updatePlanStatus()
    }

    @objc private func audioSpeedSegmentChanged(_ sender: NSSegmentedControl) {
        let rates: [Float] = [0.25, 0.5, 1.0, 1.5, 2.0, 4.0]
        if rates.indices.contains(sender.selectedSegment) {
            applyPlaybackSpeed(rates[sender.selectedSegment])
        }
    }

    @objc private func extractAudioAction() {
        plan.exportPreset = .audioM4A
        if let idx = VideoExportPreset.allCases.firstIndex(of: .audioM4A) { exportPresetPopup.selectItem(at: idx) }
        exportVideoAction()
    }

    @objc private func colorChanged(_ sender: Any?) {
        plan.filter = VideoColorFilter.allCases[colorFilterSegment.selectedSegment]
        plan.brightness = Float(brightSlider.doubleValue)
        plan.contrast = Float(contrastSlider.doubleValue)
        plan.saturation = Float(satSlider.doubleValue)
        stageView.applyColorPreview(brightness: plan.brightness, contrast: plan.contrast, saturation: plan.saturation, filter: plan.filter)
        updatePlanStatus()
    }

    @objc private func resetColorAction() {
        plan.filter = .none; plan.brightness = 0; plan.contrast = 1; plan.saturation = 1
        colorFilterSegment.selectedSegment = 0
        brightSlider.doubleValue = 0; contrastSlider.doubleValue = 1; satSlider.doubleValue = 1
        stageView.applyColorPreview(brightness: 0, contrast: 1, saturation: 1, filter: .none)
        updatePlanStatus()
    }

    // Frame Capture → IMG42 (S)
    @objc private func captureFrameAction() {
        guard let asset = player?.currentItem?.asset else { return }
        let sec = currentSeconds()
        let zoomCrop = stageView.visibleNormalizedCropRect
        do {
            let cg = try VideoTools.captureFrame(asset: asset, at: sec, zoomCrop: zoomCrop)
            let nsImg = NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
            NSPasteboard.general.clearContents()
            NSPasteboard.general.writeObjects([nsImg])
            let stem = sourceURL.deletingPathExtension().lastPathComponent
            if let tmp = VideoTools.saveCGImageToTempPNG(cg, stem: stem) {
                AppDelegate.shared?.open([tmp])
                stageView.showToast(zoomCrop != nil ? "📸 Zoomed frame opened in IMG42" : "📸 Frame opened in IMG42")
            } else {
                stageView.showToast("📸 Frame copied to clipboard")
            }
        } catch {
            stageView.showToast("Frame capture failed")
        }
    }

    // Save Frame directly as PNG or JPEG (⌘E, Seret UX)
    @objc private func saveFrameAsFileAction() {
        guard let asset = player?.currentItem?.asset else { return }
        let sec = currentSeconds()
        let zoomCrop = stageView.visibleNormalizedCropRect
        guard let cg = try? VideoTools.captureFrame(asset: asset, at: sec, zoomCrop: zoomCrop) else {
            stageView.showToast("Frame capture failed")
            return
        }
        let panel = NSSavePanel()
        let stem = sourceURL.deletingPathExtension().lastPathComponent
        panel.nameFieldStringValue = "\(stem)-\(VideoTools.formatTime(sec).replacingOccurrences(of: ":", with: "-")).png"
        panel.allowedContentTypes = [.png, .jpeg]
        guard panel.runModal() == .OK, let dest = panel.url else { return }
        let type: UTType = dest.pathExtension.lowercased() == "jpg" || dest.pathExtension.lowercased() == "jpeg" ? .jpeg : .png
        if VideoTools.saveCGImage(cg, to: dest, type: type) {
            stageView.showToast("Saved \(dest.lastPathComponent)")
        }
    }

    // Export Video
    @objc private func exportPresetChanged(_ sender: NSPopUpButton) {
        let all = VideoExportPreset.allCases
        if all.indices.contains(sender.indexOfSelectedItem) {
            plan.exportPreset = all[sender.indexOfSelectedItem]
            updatePlanStatus()
        }
    }

    @objc private func exportVideoAction() {
        let panel = NSSavePanel()
        let stem = sourceURL.deletingPathExtension().lastPathComponent
        panel.nameFieldStringValue = "\(stem)-edited.\(plan.exportPreset.fileExtension)"
        panel.allowedContentTypes = [UTType(filenameExtension: plan.exportPreset.fileExtension) ?? .mpeg4Movie]
        panel.message = "Save edited video (original file will not be overwritten)"
        guard panel.runModal() == .OK, let dest = panel.url else { return }

        exportBtn.isEnabled = false
        exportSpinner.startAnimation(nil)
        stageView.showToast("Exporting…")
        let planCopy = plan
        let src = playableURL
        let dur = duration
        let size = naturalSize

        Task {
            do {
                try await VideoTools.export(source: src, duration: dur, naturalSize: size, plan: planCopy, to: dest)
                await MainActor.run {
                    self.exportBtn.isEnabled = true
                    self.exportSpinner.stopAnimation(nil)
                    self.stageView.showToast("Exported \(dest.lastPathComponent)")
                    NSWorkspace.shared.activateFileViewerSelecting([dest])
                }
            } catch {
                await MainActor.run {
                    self.exportBtn.isEnabled = true
                    self.exportSpinner.stopAnimation(nil)
                    let alert = NSAlert(error: error)
                    alert.runModal()
                }
            }
        }
    }

    // MARK: - Subtitles Inspector Table & Search

    func controlTextDidChange(_ obj: Notification) {
        guard (obj.object as? NSSearchField) === subSearchField else { return }
        filteredCues = subtitleTrack?.search(subSearchField.stringValue) ?? []
        cueTable.reloadData()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { filteredCues.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        guard filteredCues.indices.contains(row) else { return nil }
        let cue = filteredCues[row]
        let isTime = tableColumn?.identifier.rawValue == "time"
        let id = NSUserInterfaceItemIdentifier(isTime ? "timeCell" : "textCell")
        let cell = (tableView.makeView(withIdentifier: id, owner: self) as? NSTextField) ?? {
            let tf = NSTextField(labelWithString: "")
            tf.identifier = id
            tf.lineBreakMode = .byTruncatingTail
            tf.font = isTime ? .monospacedDigitSystemFont(ofSize: 10, weight: .medium) : .systemFont(ofSize: 11)
            tf.textColor = isTime ? .secondaryLabelColor : .labelColor
            return tf
        }()
        cell.stringValue = isTime ? VideoTools.formatTime(Double(cue.startMs) / 1000.0) : cue.text.replacingOccurrences(of: "\n", with: " ")
        return cell
    }

    @objc private func cueTableClicked(_ sender: NSTableView) {
        let row = sender.clickedRow
        guard filteredCues.indices.contains(row) else { return }
        seek(to: Double(filteredCues[row].startMs) / 1000.0 + subtitleOffset)
    }
}
