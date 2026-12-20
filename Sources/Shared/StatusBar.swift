import AppKit

/// The suite status bar (approved 2026-12-08, canvas page 2): 28 pt under the document. Left: position and counters as
/// `StatusValue`s, which are clickable when they have more to show (word count → statistics, XLS sum ↔ average/count,
/// language). Right: the editor's own accessories (view switch) and `StatusZoom` (−, slider, +, percentage; a click on the
/// percentage fits the document). Every editor hides it from View › Hide Status Bar.
open class StatusBar42: NSView {
    public static let height: CGFloat = 28
    /// Position and counters, left to right.
    public let leading = NSStackView()
    /// Accessories just left of zoom, such as Pages | Continuous | Text.
    public let accessories = NSStackView()
    public let zoom = StatusZoom()

    public override init(frame: NSRect) {
        super.init(frame: frame)
        identifier = NSUserInterfaceItemIdentifier("statusBar")
        leading.spacing = 18
        accessories.spacing = 8
        let right = NSStackView(views: [accessories, zoom])
        right.spacing = 12
        for v in [leading, right] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        NSLayoutConstraint.activate([
            leading.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 12),
            leading.centerYAnchor.constraint(equalTo: centerYAnchor),
            right.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -10),
            right.centerYAnchor.constraint(equalTo: centerYAnchor),
            leading.trailingAnchor.constraint(lessThanOrEqualTo: right.leadingAnchor, constant: -12),
        ])
        leading.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    public required init?(coder: NSCoder) { fatalError("not supported") }

    open override var isFlipped: Bool { false }

    open override func draw(_ dirtyRect: NSRect) {
        // Apple system: a quiet status line, no bar and no rule above it.
        NSColor.windowBackgroundColor.setFill()
        bounds.fill()
    }

    /// Adds a value at the left end and returns it.
    @discardableResult
    public func addValue(_ text: String = "", toolTip: String? = nil) -> StatusValue {
        let value = StatusValue(text, toolTip: toolTip)
        leading.addArrangedSubview(value)
        return value
    }
}

/// A status bar value: secondary 11 pt text. With `onClick` or `clickMenu` it reacts to the pointer (hand cursor,
/// underline on hover) and opens its details or cycles through its alternatives.
public final class StatusValue: NSTextField {
    public var onClick: ((StatusValue) -> Void)? { didSet { refreshTracking() } }
    /// A menu that pops up at the value on click (language, statistics choices).
    public var clickMenu: NSMenu? { didSet { refreshTracking() } }
    private var hovering = false { didSet { restyle() } }
    private var tracking: NSTrackingArea?

    public convenience init(_ text: String = "", toolTip: String? = nil) {
        self.init(labelWithString: text)
        font = .systemFont(ofSize: 11)
        textColor = .secondaryLabelColor
        lineBreakMode = .byTruncatingTail
        self.toolTip = toolTip
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    public override var stringValue: String {
        didSet { restyle() }
    }

    private var clickable: Bool { onClick != nil || clickMenu != nil }

    private func refreshTracking() {
        if let tracking { removeTrackingArea(tracking) }
        tracking = nil
        if clickable {
            let area = NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeInKeyWindow, .inVisibleRect, .cursorUpdate],
                                      owner: self, userInfo: nil)
            addTrackingArea(area)
            tracking = area
            setAccessibilityRole(.button)
        }
    }

    private func restyle() {
        let base = super.stringValue
        guard clickable, hovering else {
            if attributedStringValue.length > 0, attributedStringValue.attribute(.underlineStyle, at: 0, effectiveRange: nil) != nil {
                super.stringValue = base
            }
            return
        }
        attributedStringValue = NSAttributedString(string: base, attributes: [
            .font: font ?? .systemFont(ofSize: 11), .foregroundColor: NSColor.labelColor,
            .underlineStyle: NSUnderlineStyle.single.rawValue,
        ])
    }

    public override func cursorUpdate(with event: NSEvent) {
        if clickable { NSCursor.pointingHand.set() } else { super.cursorUpdate(with: event) }
    }

    public override func mouseEntered(with event: NSEvent) { hovering = true }
    public override func mouseExited(with event: NSEvent) { hovering = false }

    public override func mouseDown(with event: NSEvent) {
        if let clickMenu {
            clickMenu.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 4), in: self)
        } else if let onClick {
            onClick(self)
        } else {
            super.mouseDown(with: event)
        }
    }

    public override func accessibilityPerformPress() -> Bool {
        guard clickable else { return false }
        if let clickMenu { clickMenu.popUp(positioning: nil, at: NSPoint(x: 0, y: bounds.height + 4), in: self) } else { onClick?(self) }
        return true
    }
}

/// Zoom at the right end of the status bar: −, slider, +, percentage. The percentage fits the document on click.
public final class StatusZoom: NSStackView {
    public let slider = NSSlider(value: 100, minValue: 25, maxValue: 400, target: nil, action: nil)
    public let percent = StatusValue("100%", toolTip: L("Zoom to Fit"))
    private let minus = NSButton()
    private let plus = NSButton()
    /// The new zoom factor (1 = 100 %), from the slider or the − / + buttons.
    public var onChange: ((CGFloat) -> Void)?
    /// The percentage was clicked: fit the page (or slide, sheet width, image) in the window.
    public var onFit: (() -> Void)? {
        didSet { percent.onClick = onFit == nil ? nil : { [weak self] _ in self?.onFit?() } }
    }
    /// Steps the − and + buttons move through.
    public var steps: [CGFloat] = [0.25, 0.33, 0.5, 0.67, 0.75, 0.9, 1, 1.1, 1.25, 1.5, 1.75, 2, 3, 4]

    public init() {
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier("statusZoom")
        spacing = 4
        for (b, symbol, label) in [(minus, "minus", L("Zoom Out")), (plus, "plus", L("Zoom In"))] {
            b.image = NSImage.suite(symbol, label, pointSize: 9)
            b.isBordered = false
            b.imagePosition = .imageOnly
            b.contentTintColor = .secondaryLabelColor
            b.toolTip = label
            b.setAccessibilityLabel(label)
            b.target = self
            b.action = #selector(step(_:))
            b.translatesAutoresizingMaskIntoConstraints = false
            b.widthAnchor.constraint(equalToConstant: 16).isActive = true
            b.heightAnchor.constraint(equalToConstant: 16).isActive = true
        }
        minus.tag = -1
        plus.tag = 1
        slider.controlSize = .mini
        slider.target = self
        slider.action = #selector(slid(_:))
        slider.toolTip = L("Zoom")
        slider.setAccessibilityLabel(L("Zoom"))
        slider.translatesAutoresizingMaskIntoConstraints = false
        slider.widthAnchor.constraint(equalToConstant: 100).isActive = true
        percent.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        percent.alignment = .right
        percent.translatesAutoresizingMaskIntoConstraints = false
        percent.widthAnchor.constraint(equalToConstant: 40).isActive = true
        for v in [minus, slider, plus, percent] as [NSView] { addArrangedSubview(v) }
        setCustomSpacing(6, after: plus)
    }

    public required init?(coder: NSCoder) { fatalError("not supported") }

    /// Range of the slider in zoom factors.
    public func setRange(_ min: CGFloat, _ max: CGFloat) {
        slider.minValue = Double(min * 100)
        slider.maxValue = Double(max * 100)
    }

    /// Shows a zoom factor without calling `onChange`.
    public func setZoom(_ z: CGFloat) {
        slider.doubleValue = Double(z * 100)
        percent.stringValue = "\(Int((z * 100).rounded()))%"
    }

    public var value: CGFloat { CGFloat(slider.doubleValue / 100) }

    @objc private func slid(_ sender: NSSlider) {
        let z = CGFloat(sender.doubleValue / 100)
        percent.stringValue = "\(Int((z * 100).rounded()))%"
        onChange?(z)
    }

    @objc private func step(_ sender: NSButton) {
        let current = value
        let lo = CGFloat(slider.minValue / 100), hi = CGFloat(slider.maxValue / 100)
        let next = sender.tag > 0 ? steps.first { $0 > current + 0.001 } ?? hi : steps.last { $0 < current - 0.001 } ?? lo
        let z = min(hi, max(lo, next))
        setZoom(z)
        onChange?(z)
    }
}
