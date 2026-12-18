import AppKit
import Shared

/// Seret-inspired Cinema-First floating frosted glass HUD for IMG42 photo viewing.
/// Auto-hides after 2.5s of pointer idle so only the pure photograph remains on screen.
final class PhotoHUDButton: NSButton {
    private var hovered = false

    init(symbol: String, toolTip: String, target: AnyObject?, action: Selector) {
        super.init(frame: .zero)
        isBordered = false
        wantsLayer = true
        layer?.cornerRadius = 9
        image = NSImage(systemSymbolName: symbol, accessibilityDescription: toolTip)?
            .withSymbolConfiguration(.init(pointSize: 13.5, weight: .medium))
        contentTintColor = NSColor(white: 0.95, alpha: 0.92)
        self.toolTip = toolTip
        self.target = target
        self.action = action
        translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            widthAnchor.constraint(equalToConstant: 34),
            heightAnchor.constraint(equalToConstant: 34),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(
            rect: bounds,
            options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect],
            owner: self,
            userInfo: nil
        ))
    }

    override func mouseEntered(with event: NSEvent) {
        hovered = true
        updateAppearance()
    }

    override func mouseExited(with event: NSEvent) {
        hovered = false
        updateAppearance()
    }

    override var isHighlighted: Bool {
        didSet { updateAppearance() }
    }

    private func updateAppearance() {
        guard isEnabled else {
            layer?.backgroundColor = NSColor.clear.cgColor
            alphaValue = 0.35
            return
        }
        alphaValue = 1.0
        if isHighlighted {
            layer?.backgroundColor = NSColor(white: 1.0, alpha: 0.20).cgColor
        } else if hovered {
            layer?.backgroundColor = NSColor(white: 1.0, alpha: 0.12).cgColor
        } else {
            layer?.backgroundColor = NSColor.clear.cgColor
        }
    }

    override var isEnabled: Bool {
        didSet { updateAppearance() }
    }
}

final class PhotoHUDController {
    weak var owner: ImageWindowController?

    let topPill = NSVisualEffectView()
    let topLabel = NSTextField(labelWithString: "")

    let dock = NSVisualEffectView()
    private let prevBtn: PhotoHUDButton
    private let nextBtn: PhotoHUDButton
    private let filmstripBtn: PhotoHUDButton
    private let zoomOutBtn: PhotoHUDButton
    private let zoomFitBtn: NSButton
    private let zoomInBtn: PhotoHUDButton
    private let rotLeftBtn: PhotoHUDButton
    private let rotRightBtn: PhotoHUDButton
    private let slideshowBtn: PhotoHUDButton
    private let infoBtn: PhotoHUDButton
    private let editBtn: PhotoHUDButton
    private let fullScreenBtn: PhotoHUDButton

    private var dockBottomConstraint: NSLayoutConstraint?
    private var hideTimer: Timer?
    private var hoverMonitor: Any?
    private var isPointerOverDock = false
    private var isActive = true

    init(owner: ImageWindowController) {
        self.owner = owner

        prevBtn = PhotoHUDButton(symbol: "chevron.left", toolTip: L("Previous"), target: owner, action: #selector(ImageWindowController.previousAction(_:)))
        nextBtn = PhotoHUDButton(symbol: "chevron.right", toolTip: L("Next"), target: owner, action: #selector(ImageWindowController.nextAction(_:)))
        filmstripBtn = PhotoHUDButton(symbol: "rectangle.grid.1x2", toolTip: L("Thumbnails"), target: owner, action: #selector(ImageWindowController.toggleFilmstripAction(_:)))
        zoomOutBtn = PhotoHUDButton(symbol: "minus.magnifyingglass", toolTip: L("Zoom Out"), target: owner, action: #selector(ImageWindowController.zoomOutAction(_:)))
        zoomInBtn = PhotoHUDButton(symbol: "plus.magnifyingglass", toolTip: L("Zoom In"), target: owner, action: #selector(ImageWindowController.zoomInAction(_:)))
        rotLeftBtn = PhotoHUDButton(symbol: "rotate.left", toolTip: L("Rotate Left"), target: owner, action: #selector(ImageWindowController.rotateLeftAction(_:)))
        rotRightBtn = PhotoHUDButton(symbol: "rotate.right", toolTip: L("Rotate Right"), target: owner, action: #selector(ImageWindowController.rotateRightAction(_:)))
        slideshowBtn = PhotoHUDButton(symbol: "play.fill", toolTip: L("Slideshow"), target: owner, action: #selector(ImageWindowController.slideshowAction(_:)))
        infoBtn = PhotoHUDButton(symbol: "info.circle", toolTip: L("Info"), target: owner, action: #selector(ImageWindowController.toggleInfoAction(_:)))
        editBtn = PhotoHUDButton(symbol: "pencil.tip.crop.circle", toolTip: L("Edit Image"), target: owner, action: #selector(ImageWindowController.toggleEditAction(_:)))
        fullScreenBtn = PhotoHUDButton(symbol: "arrow.up.left.and.arrow.down.right", toolTip: L("Full Screen"), target: nil, action: #selector(NSWindow.toggleFullScreen(_:)))

        let zFit = NSButton(title: "100%", target: owner, action: #selector(ImageWindowController.zoomToFitAction(_:)))
        zFit.isBordered = false
        zFit.wantsLayer = true
        zFit.layer?.cornerRadius = 8
        zFit.font = .monospacedDigitSystemFont(ofSize: 12, weight: .medium)
        zFit.contentTintColor = NSColor(white: 0.94, alpha: 0.92)
        zFit.toolTip = L("Zoom to Fit")
        zFit.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            zFit.widthAnchor.constraint(equalToConstant: 52),
            zFit.heightAnchor.constraint(equalToConstant: 32),
        ])
        self.zoomFitBtn = zFit

        setupTopPill()
        setupDock()
    }

    deinit {
        hideTimer?.invalidate()
        if let m = hoverMonitor { NSEvent.removeMonitor(m) }
    }

    private func styleGlass(_ v: NSVisualEffectView, radius: CGFloat) {
        v.material = .hudWindow
        v.blendingMode = .withinWindow
        v.state = .active
        v.appearance = NSAppearance(named: .darkAqua)
        v.wantsLayer = true
        v.layer?.cornerRadius = radius
        v.layer?.masksToBounds = true
        v.layer?.borderWidth = 1
        v.layer?.borderColor = NSColor(white: 1.0, alpha: 0.14).cgColor
        v.translatesAutoresizingMaskIntoConstraints = false
    }

    private func makeSeparator() -> NSView {
        let s = NSView()
        s.wantsLayer = true
        s.layer?.backgroundColor = NSColor(white: 1.0, alpha: 0.14).cgColor
        s.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            s.widthAnchor.constraint(equalToConstant: 1),
            s.heightAnchor.constraint(equalToConstant: 18),
        ])
        return s
    }

    private func setupTopPill() {
        styleGlass(topPill, radius: 10)
        topLabel.font = .systemFont(ofSize: 12, weight: .medium)
        topLabel.textColor = NSColor(white: 0.95, alpha: 0.92)
        topLabel.lineBreakMode = .byTruncatingMiddle
        topLabel.translatesAutoresizingMaskIntoConstraints = false
        topPill.addSubview(topLabel)
        NSLayoutConstraint.activate([
            topLabel.leadingAnchor.constraint(equalTo: topPill.leadingAnchor, constant: 12),
            topLabel.trailingAnchor.constraint(equalTo: topPill.trailingAnchor, constant: -12),
            topLabel.centerYAnchor.constraint(equalTo: topPill.centerYAnchor),
            topPill.heightAnchor.constraint(equalToConstant: 30),
        ])
    }

    private func setupDock() {
        styleGlass(dock, radius: 14)
        let row = NSStackView(views: [
            prevBtn, nextBtn, filmstripBtn,
            makeSeparator(),
            zoomOutBtn, zoomFitBtn, zoomInBtn,
            makeSeparator(),
            rotLeftBtn, rotRightBtn,
            makeSeparator(),
            slideshowBtn, infoBtn, editBtn, fullScreenBtn,
        ])
        row.orientation = .horizontal
        row.alignment = .centerY
        row.spacing = 3
        row.translatesAutoresizingMaskIntoConstraints = false
        dock.addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: dock.leadingAnchor, constant: 7),
            row.trailingAnchor.constraint(equalTo: dock.trailingAnchor, constant: -7),
            row.topAnchor.constraint(equalTo: dock.topAnchor, constant: 5),
            row.bottomAnchor.constraint(equalTo: dock.bottomAnchor, constant: -5),
        ])
    }

    func install(in root: NSView) {
        root.addSubview(topPill)
        root.addSubview(dock)
        let bottom = dock.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -18)
        dockBottomConstraint = bottom
        NSLayoutConstraint.activate([
            topPill.topAnchor.constraint(equalTo: root.topAnchor, constant: 14),
            topPill.centerXAnchor.constraint(equalTo: root.centerXAnchor),
            topPill.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor, constant: -160),

            bottom,
            dock.centerXAnchor.constraint(equalTo: root.centerXAnchor),
        ])

        hoverMonitor = NSEvent.addLocalMonitorForEvents(matching: [.mouseMoved, .leftMouseDown]) { [weak self] event in
            guard let self, let win = self.owner?.window, event.window === win else { return event }
            let locInDock = self.dock.convert(event.locationInWindow, from: nil)
            self.isPointerOverDock = self.dock.bounds.insetBy(dx: -8, dy: -8).contains(locInDock)
            self.wake()
            return event
        }
    }

    func syncState() {
        guard let owner else { return }
        // Show floating Cinema HUD only in clean viewing mode (when toolbar & markup bar are hidden and an image is loaded)
        let hasImage = owner.loaded?.error == nil && owner.loaded != nil
        let chromeVisible = owner.markupBar.strip.isShown
            || owner.window?.toolbar?.isVisible == true
            || !owner.inspectorItem.isCollapsed
        isActive = hasImage && !chromeVisible

        if !isActive {
            hideTimer?.invalidate()
            topPill.isHidden = true
            dock.isHidden = true
            return
        }

        topPill.isHidden = false
        dock.isHidden = false

        let multi = owner.urls.count > 1
        prevBtn.isEnabled = multi
        nextBtn.isEnabled = multi
        filmstripBtn.isEnabled = multi
        let stripShown = !owner.filmstrip.isHidden
        dockBottomConstraint?.constant = stripShown ? -106 : -18
        filmstripBtn.layer?.backgroundColor = stripShown
            ? NSColor(white: 1.0, alpha: 0.24).cgColor
            : NSColor.clear.cgColor
        let pct = Int((owner.canvas.magnification * 100).rounded())
        zoomFitBtn.title = "\(pct)%"

        var parts: [String] = []
        if let name = owner.url?.lastPathComponent { parts.append(name) }
        if let img = owner.displayed ?? owner.base { parts.append("\(img.width)×\(img.height)") }
        if owner.urls.count > 1 { parts.append("\(owner.index + 1) / \(owner.urls.count)") }
        topLabel.stringValue = parts.joined(separator: "  ·  ")

        wake()
    }

    func wake() {
        guard isActive else { return }
        hideTimer?.invalidate()
        NSAnimationContext.runAnimationGroup { ctx in
            ctx.duration = 0.14
            topPill.animator().alphaValue = 1
            dock.animator().alphaValue = 1
        }
        guard !isPointerOverDock else { return }
        hideTimer = Timer.scheduledTimer(withTimeInterval: 2.5, repeats: false) { [weak self] _ in
            guard let self, self.isActive, !self.isPointerOverDock else { return }
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.28
                self.topPill.animator().alphaValue = 0
                self.dock.animator().alphaValue = 0
            }
        }
    }
}
