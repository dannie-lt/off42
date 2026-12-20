import AppKit
import Shared

/// Inspector colour well (Apple system, PPT42 sketch marker 3: "colours are circles, not pop-up menus"): a row of
/// swatches — the deck's theme colours — and "Other…", which opens the system colour panel. With `allowsNone` the row
/// starts with a "No colour" swatch. Clicking a swatch sets `color` and sends the action.
final class SwatchWell: NSControl {
    var color: NSColor? { didSet { refresh() } }
    let allowsNone: Bool
    /// The swatches offered (theme colours; the inspector refreshes them when the theme changes).
    var palette: [NSColor] = SwatchWell.defaultPalette { didSet { if !Self.same(palette, oldValue) { rebuild() } } }

    static let swatchSide: CGFloat = 19
    static let defaultPalette: [NSColor] = ["000000", "FFFFFF", "44546A", "4472C4", "ED7D31", "A5A5A5", "FFC000", "70AD47"].map(SwatchWell.hex)

    private var storedTarget: AnyObject?
    private var storedAction: Selector?
    override var target: AnyObject? { get { storedTarget } set { storedTarget = newValue } }
    override var action: Selector? { get { storedAction } set { storedAction = newValue } }

    private let stack = NSStackView()
    private var swatches: [WellSwatch] = []
    private lazy var other: OtherColourButton = {
        let b = OtherColourButton(title: L("Other…"), target: self, action: #selector(showPanel))
        b.toolTip = L("More Colours…")
        return b
    }()

    init(toolTip: String, color: NSColor?, allowsNone: Bool) {
        self.color = color
        self.allowsNone = allowsNone
        super.init(frame: .zero)
        self.toolTip = toolTip
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(toolTip)
        translatesAutoresizingMaskIntoConstraints = false
        stack.orientation = .horizontal
        stack.spacing = 4
        stack.alignment = .centerY
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor), stack.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor), stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        rebuild()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    private func rebuild() {
        stack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        swatches = []
        if allowsNone { swatches.append(WellSwatch(color: nil, name: L("No Colour"))) }
        for c in palette { swatches.append(WellSwatch(color: c, name: Self.name(c))) }
        for s in swatches {
            s.target = self
            s.action = #selector(picked(_:))
            stack.addArrangedSubview(s)
        }
        stack.addArrangedSubview(other)
        refresh()
    }

    private func refresh() {
        var matched = false
        for s in swatches {
            let on: Bool
            if let c = s.color, let color { on = Self.same(c, color) } else { on = s.color == nil && color == nil }
            s.isSelected = on
            if on { matched = true }
        }
        // A colour that is not one of the swatches shows as a dot on "Other…".
        other.custom = matched ? nil : color
    }

    @objc private func picked(_ sender: WellSwatch) {
        color = sender.color
        send()
    }

    private func send() {
        if let action = storedAction { NSApp.sendAction(action, to: storedTarget, from: self) }
    }

    @objc private func showPanel() {
        let panel = NSColorPanel.shared
        panel.showsAlpha = false
        panel.setTarget(self)
        panel.setAction(#selector(panelChanged(_:)))
        if let color { panel.color = color }
        panel.makeKeyAndOrderFront(nil)
    }

    @objc private func panelChanged(_ sender: NSColorPanel) {
        color = sender.color.usingColorSpace(.sRGB) ?? sender.color
        send()
    }

    override var intrinsicContentSize: NSSize { stack.fittingSize }

    static func hex(_ s: String) -> NSColor {
        let v = Int(s, radix: 16) ?? 0
        return NSColor(srgbRed: CGFloat(v >> 16 & 0xFF) / 255, green: CGFloat(v >> 8 & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    }

    static func same(_ a: NSColor, _ b: NSColor) -> Bool {
        guard let x = a.usingColorSpace(.sRGB), let y = b.usingColorSpace(.sRGB) else { return false }
        return abs(x.redComponent - y.redComponent) < 0.02 && abs(x.greenComponent - y.greenComponent) < 0.02 && abs(x.blueComponent - y.blueComponent) < 0.02
    }

    static func same(_ a: [NSColor], _ b: [NSColor]) -> Bool { a.count == b.count && zip(a, b).allSatisfy { same($0, $1) } }

    /// VoiceOver name of a swatch: its hex value (colour names are not reliable across themes).
    static func name(_ c: NSColor) -> String {
        guard let s = c.usingColorSpace(.sRGB) else { return "" }
        return String(format: "#%02X%02X%02X", Int(round(s.redComponent * 255)), Int(round(s.greenComponent * 255)), Int(round(s.blueComponent * 255)))
    }
}

/// One circular swatch; selected = accent ring. `color == nil` is "No colour" (a slashed circle).
final class WellSwatch: NSButton {
    let color: NSColor?
    var isSelected = false { didSet { if isSelected != oldValue { needsDisplay = true; setAccessibilitySelected(isSelected) } } }

    init(color: NSColor?, name: String) {
        self.color = color
        super.init(frame: NSRect(x: 0, y: 0, width: SwatchWell.swatchSide, height: SwatchWell.swatchSide))
        title = ""
        isBordered = false
        toolTip = name
        setAccessibilityLabel(name)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: SwatchWell.swatchSide).isActive = true
        heightAnchor.constraint(equalToConstant: SwatchWell.swatchSide).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func draw(_ dirtyRect: NSRect) {
        let dot = NSBezierPath(ovalIn: bounds.insetBy(dx: 3, dy: 3))
        if let color {
            color.setFill()
            dot.fill()
        } else {
            NSColor.white.withAlphaComponent(0.9).setFill()
            dot.fill()
            let slash = NSBezierPath()
            let r = bounds.insetBy(dx: 5, dy: 5)
            slash.move(to: NSPoint(x: r.minX, y: r.minY))
            slash.line(to: NSPoint(x: r.maxX, y: r.maxY))
            slash.lineWidth = 1.5
            NSColor.systemRed.setStroke()
            slash.stroke()
        }
        NSColor.labelColor.withAlphaComponent(0.3).setStroke()
        dot.lineWidth = 0.5
        dot.stroke()
        if isSelected || isHighlighted {
            let ring = NSBezierPath(ovalIn: bounds.insetBy(dx: 0.75, dy: 0.75))
            NSColor.controlAccentColor.setStroke()
            ring.lineWidth = 1.5
            ring.stroke()
        }
    }
}

/// "Other…": a small rounded-rect button (radius 6); shows the current colour as a dot when it is not a swatch.
final class OtherColourButton: NSButton {
    var custom: NSColor? { didSet { needsDisplay = true; invalidateIntrinsicContentSize() } }
    private static let font = NSFont.systemFont(ofSize: 11, weight: .medium)

    init(title: String, target: AnyObject, action: Selector) {
        super.init(frame: .zero)
        self.title = title
        self.target = target
        self.action = action
        isBordered = false
        setAccessibilityLabel(title)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: SwatchWell.swatchSide).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var intrinsicContentSize: NSSize {
        let w = (title as NSString).size(withAttributes: [.font: Self.font]).width
        return NSSize(width: ceil(w) + 12 + (custom == nil ? 0 : 14), height: SwatchWell.swatchSide)
    }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Stage42.tagRadius, yRadius: Stage42.tagRadius)
        NSColor.labelColor.withAlphaComponent(isHighlighted ? 0.16 : 0.08).setFill()
        path.fill()
        var x: CGFloat = 6
        if let custom {
            let dot = NSBezierPath(ovalIn: NSRect(x: x, y: bounds.midY - 5, width: 10, height: 10))
            custom.setFill()
            dot.fill()
            NSColor.labelColor.withAlphaComponent(0.3).setStroke()
            dot.lineWidth = 0.5
            dot.stroke()
            x += 14
        }
        let text = NSAttributedString(string: title, attributes: [.font: Self.font, .foregroundColor: NSColor.labelColor])
        let h = text.size().height
        text.draw(at: NSPoint(x: x, y: bounds.midY - h / 2))
    }
}
