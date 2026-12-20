import AppKit

/// The Apple system's window language (DESIGN.md, "Two design systems" and "Apple system shapes", 2026-12-19):
/// content is the stage; tools float in a dock at the bottom; rounded rectangles, not capsules.
public enum Stage42 {
    /// Corner radii in points.
    public static let cardRadius: CGFloat = 14
    public static let dockRadius: CGFloat = 16
    public static let buttonRadius: CGFloat = 10
    public static let primaryRadius: CGFloat = 12
    public static let fieldRadius: CGFloat = 8
    public static let tagRadius: CGFloat = 6

    /// Mode strips are shown as a floating dock at the bottom of the editor instead of a bar under the toolbar.
    /// `OFF42_CLASSIC_STRIP=1` keeps the old bar (for comparing screenshots).
    public static var floatingDock: Bool = ProcessInfo.processInfo.environment["OFF42_CLASSIC_STRIP"] != "1"

    /// The view a dock floats over: the widest pane of the window's split views (the editor, not the sidebar or the
    /// inspector), or the content view itself.
    static func stageHost(in window: NSWindow) -> NSView? {
        guard var view = window.contentView else { return nil }
        while let split = view as? NSSplitView {
            let panes = split.arrangedSubviews.filter { !$0.isHidden }
            guard let widest = panes.max(by: { $0.frame.width < $1.frame.width }) else { break }
            view = widest
        }
        // A scroll view tiles only its own subviews; float over its parent when it has one inside the window.
        if view is NSScrollView, let parent = view.superview, parent !== window.contentView?.superview, !(parent is NSSplitView) {
            view = parent
        }
        return view
    }
}

/// The floating tool dock (Apple system): a translucent rounded rectangle centred at the bottom of the editor,
/// icons with names, the mode's main action last. It steps aside while the user types and returns when the pointer
/// comes near the bottom or typing pauses.
public final class FloatingDock: NSView {
    private let material = NSVisualEffectView()
    let content: NSView
    private var hideTimer: Timer?
    private var showTimer: Timer?
    private var monitor: Any?
    private(set) var typingHidden = false

    init(content: NSView) {
        self.content = content
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier("floatingDock")
        setAccessibilityElement(true)
        setAccessibilityRole(.toolbar)
        setAccessibilityLabel(L("Tools"))
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOpacity = 0.16
        layer?.shadowRadius = 12
        layer?.shadowOffset = CGSize(width: 0, height: -4)

        material.material = .popover
        material.blendingMode = .withinWindow
        material.state = .active
        material.wantsLayer = true
        material.layer?.cornerRadius = Stage42.dockRadius
        material.layer?.cornerCurve = .continuous
        material.layer?.masksToBounds = true
        material.layer?.borderWidth = 0.5
        material.layer?.borderColor = NSColor.separatorColor.cgColor
        material.translatesAutoresizingMaskIntoConstraints = false
        addSubview(material)
        content.translatesAutoresizingMaskIntoConstraints = false
        material.addSubview(content)
        NSLayoutConstraint.activate([
            material.leadingAnchor.constraint(equalTo: leadingAnchor),
            material.trailingAnchor.constraint(equalTo: trailingAnchor),
            material.topAnchor.constraint(equalTo: topAnchor),
            material.bottomAnchor.constraint(equalTo: bottomAnchor),
            content.leadingAnchor.constraint(equalTo: material.leadingAnchor, constant: 4),
            content.trailingAnchor.constraint(equalTo: material.trailingAnchor, constant: -4),
            content.topAnchor.constraint(equalTo: material.topAnchor, constant: 4),
            content.bottomAnchor.constraint(equalTo: material.bottomAnchor, constant: -4),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    deinit { if let monitor { NSEvent.removeMonitor(monitor) } }

    public override func updateLayer() {
        super.updateLayer()
        material.layer?.borderColor = NSColor.separatorColor.cgColor
    }

    /// Places the dock over `host`, centred near its bottom edge.
    func install(in host: NSView) {
        removeFromSuperview()
        host.addSubview(self, positioned: .above, relativeTo: nil)
        // Above the status line when the editor has one.
        // Never below the host, even when the status line is hidden or collapsed out of view.
        var pinned: [NSLayoutConstraint] = [bottomAnchor.constraint(lessThanOrEqualTo: host.bottomAnchor, constant: -12)]
        if let bar = Self.statusBar(in: host) {
            let above = bottomAnchor.constraint(equalTo: bar.topAnchor, constant: -12)
            above.priority = .defaultHigh
            pinned.append(above)
        } else {
            pinned.append(bottomAnchor.constraint(equalTo: host.bottomAnchor, constant: -12))
        }
        NSLayoutConstraint.activate(pinned + [
            centerXAnchor.constraint(equalTo: host.centerXAnchor),
            widthAnchor.constraint(lessThanOrEqualTo: host.widthAnchor, constant: -32),
        ])
        watchTyping()
    }

    static func statusBar(in view: NSView) -> StatusBar42? {
        if let bar = view as? StatusBar42 { return bar }
        for sub in view.subviews { if let bar = statusBar(in: sub) { return bar } }
        return nil
    }

    private func watchTyping() {
        if let monitor { NSEvent.removeMonitor(monitor) }
        monitor = NSEvent.addLocalMonitorForEvents(matching: [.keyDown, .mouseMoved]) { [weak self] event in
            guard let self, let window = self.window, event.window === window else { return event }
            if event.type == .keyDown {
                let text = window.firstResponder as? NSTextView
                if event.modifierFlags.intersection([.command, .control]).isEmpty, let text, !text.isFieldEditor {
                    self.typed()
                }
            } else if self.typingHidden, let host = self.superview {
                let p = host.convert(event.locationInWindow, from: nil)
                let fromBottom = host.isFlipped ? host.bounds.height - p.y : p.y
                if fromBottom < 140 { self.reveal() }
            }
            return event
        }
        window?.acceptsMouseMovedEvents = true
    }

    /// Typing hides the dock after a second; a two-second pause brings it back.
    private func typed() {
        showTimer?.invalidate()
        showTimer = Timer.scheduledTimer(withTimeInterval: 2, repeats: false) { [weak self] _ in self?.reveal() }
        guard !typingHidden, hideTimer == nil else { return }
        hideTimer = Timer.scheduledTimer(withTimeInterval: 1, repeats: false) { [weak self] _ in
            guard let self else { return }
            self.hideTimer = nil
            self.typingHidden = true
            self.fade(to: 0)
        }
    }

    private func reveal() {
        hideTimer?.invalidate()
        hideTimer = nil
        guard typingHidden else { return }
        typingHidden = false
        fade(to: 1)
    }

    private func fade(to alpha: CGFloat) {
        if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
            alphaValue = alpha
        } else {
            NSAnimationContext.runAnimationGroup { ctx in
                ctx.duration = 0.2
                animator().alphaValue = alpha
            }
        }
    }
}
