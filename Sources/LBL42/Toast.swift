import AppKit
import Shared

/// Messages over the stage (Apple design, 2026-12-19): a small card under the title bar instead of a full-width
/// coloured banner. Confirmations fade after about three seconds; a message with an action (Restore, Retry…) stays
/// until it is used, closed or replaced. Same calls as Shared's BannerView (`show`, `hide`, `isHidden`).
/// LBL42 copy of SCN42's toast (each app is its own binary; Shared is not changed for this).
final class LabelToast: NSView {
    enum Style {
        case info, success, warning, error

        var color: NSColor {
            switch self {
            case .info: return .systemBlue
            case .success: return .systemGreen
            case .warning: return .systemOrange
            case .error: return .systemRed
            }
        }

        var symbol: String {
            switch self {
            case .info: return "info.circle.fill"
            case .success: return "checkmark.circle.fill"
            case .warning: return "exclamationmark.triangle.fill"
            case .error: return "xmark.octagon.fill"
            }
        }
    }

    private let material = NSVisualEffectView()
    private let icon = NSImageView()
    private let label = NSTextField(labelWithString: "")
    private let button = NSButton(title: "", target: nil, action: nil)
    private let close = NSButton()
    private var handler: (() -> Void)?
    private var style: Style = .info
    private var fadeTimer: Timer?
    private var generation = 0
    /// Seconds a message without an action stays (UI regression checks shorten it).
    var lifetime: TimeInterval = 3

    override init(frame: NSRect) {
        super.init(frame: frame)
        identifier = NSUserInterfaceItemIdentifier("LBL42.toast")
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOpacity = 0.3
        layer?.shadowRadius = 14
        layer?.shadowOffset = CGSize(width: 0, height: -4)
        super.isHidden = true

        material.material = .hudWindow
        material.blendingMode = .withinWindow
        material.state = .active
        material.wantsLayer = true
        material.layer?.cornerRadius = Stage42.cardRadius
        material.layer?.cornerCurve = .continuous
        material.layer?.masksToBounds = true
        material.layer?.borderWidth = 0.5
        material.layer?.borderColor = NSColor.white.withAlphaComponent(0.14).cgColor
        material.translatesAutoresizingMaskIntoConstraints = false
        addSubview(material)

        label.font = .systemFont(ofSize: 13, weight: .medium)
        label.textColor = .labelColor
        label.lineBreakMode = .byTruncatingTail
        label.maximumNumberOfLines = 2
        label.cell?.wraps = true
        label.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        button.bezelStyle = .push
        button.controlSize = .small
        button.roundedRectangleShape()
        button.target = self
        button.action = #selector(tapped)
        close.bezelStyle = .accessoryBarAction
        close.isBordered = false
        close.image = Theme42.symbol("xmark", size: 10, weight: .semibold)
        close.contentTintColor = .secondaryLabelColor
        close.toolTip = L("Close")
        close.setAccessibilityLabel(L("Close"))
        close.target = self
        close.action = #selector(closeTapped)

        let stack = NSStackView(views: [icon, label, button, close])
        stack.spacing = 10
        stack.alignment = .centerY
        stack.edgeInsets = NSEdgeInsets(top: 9, left: 14, bottom: 9, right: 10)
        stack.translatesAutoresizingMaskIntoConstraints = false
        material.addSubview(stack)
        NSLayoutConstraint.activate([
            material.leadingAnchor.constraint(equalTo: leadingAnchor), material.trailingAnchor.constraint(equalTo: trailingAnchor),
            material.topAnchor.constraint(equalTo: topAnchor), material.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: material.leadingAnchor), stack.trailingAnchor.constraint(equalTo: material.trailingAnchor),
            stack.topAnchor.constraint(equalTo: material.topAnchor), stack.bottomAnchor.constraint(equalTo: material.bottomAnchor),
            heightAnchor.constraint(greaterThanOrEqualToConstant: 38),
            widthAnchor.constraint(lessThanOrEqualToConstant: 560),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    /// Pins the card to the top centre of the stage.
    func install(in stage: NSView) {
        stage.addSubview(self, positioned: .above, relativeTo: nil)
        NSLayoutConstraint.activate([
            centerXAnchor.constraint(equalTo: stage.centerXAnchor),
            topAnchor.constraint(equalTo: stage.topAnchor, constant: 14),
            widthAnchor.constraint(lessThanOrEqualTo: stage.widthAnchor, constant: -48),
        ])
    }

    /// `closable` adds the close button to a message that still fades by itself after `lifetime` (a one-time tip).
    func show(_ style: Style, _ text: String, action: String? = nil, closable: Bool = false, lifetime: TimeInterval? = nil,
              handler: (() -> Void)? = nil) {
        self.style = style
        icon.image = Theme42.symbol(style.symbol, size: 15, weight: .semibold)
        icon.contentTintColor = style.color
        label.stringValue = text
        button.title = action ?? ""
        button.isHidden = action == nil
        self.handler = handler
        // Messages that need attention or offer an action stay and can be closed; confirmations fade.
        let stays = action != nil || style == .warning || style == .error
        close.isHidden = !(stays || closable)
        setAccessibilityLabel(text)
        generation += 1
        fadeTimer?.invalidate()
        fadeTimer = nil
        layer?.removeAllAnimations()
        alphaValue = 1
        super.isHidden = false
        NSAccessibility.post(element: self, notification: .announcementRequested,
                             userInfo: [.announcement: text, .priority: NSAccessibilityPriorityLevel.medium.rawValue])
        if !stays {
            let g = generation
            fadeTimer = Timer.scheduledTimer(withTimeInterval: lifetime ?? self.lifetime, repeats: false) { [weak self] _ in
                MainActor.assumeIsolated { self?.fadeOut(generation: g) }
            }
        }
    }

    func hide() {
        generation += 1
        fadeTimer?.invalidate()
        fadeTimer = nil
        super.isHidden = true
        alphaValue = 1
    }

    override var isHidden: Bool {
        get { super.isHidden }
        set { if newValue { hide() } else { super.isHidden = false } }
    }

    /// Current text and style (UI regression checks).
    var text: String { label.stringValue }
    var currentStyle: Style { style }
    /// True when the close button is offered.
    var isClosable: Bool { !close.isHidden }
    /// True while a message is waiting to fade on its own.
    var fades: Bool { fadeTimer != nil }

    private func fadeOut(generation g: Int) {
        guard g == generation, !super.isHidden else { return }
        fadeTimer = nil
        if NSWorkspace.shared.accessibilityDisplayShouldReduceMotion { hide(); return }
        NSAnimationContext.runAnimationGroup({ ctx in
            ctx.duration = 0.35
            animator().alphaValue = 0
        }, completionHandler: { [weak self] in
            MainActor.assumeIsolated {
                guard let self, g == self.generation else { return }
                self.hide()
            }
        })
    }

    @objc private func tapped() { handler?() }
    @objc private func closeTapped() { hide() }
}
