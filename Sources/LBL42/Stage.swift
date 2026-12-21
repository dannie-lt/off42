import AppKit
import Shared

/// The "Insert" dock (Apple system, 2026-12-19; UX flow card LBL42): what can be put on the label, an icon with its
/// name, and Print as the main action. It floats at the bottom of the label stage (not over the data table), in the
/// same rounded rectangle as the Shared floating dock (radius 16).
final class LabelDock: NSView {
    private let material = NSVisualEffectView()
    let stack = NSStackView()

    init(groups: [[NSView]]) {
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier("LBL42.dock")
        setAccessibilityElement(true)
        setAccessibilityRole(.toolbar)
        setAccessibilityLabel(L("Insert"))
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
        stack.orientation = .horizontal
        stack.spacing = 2
        stack.translatesAutoresizingMaskIntoConstraints = false
        for (i, group) in groups.enumerated() {
            if i > 0 {
                let line = NSBox()
                line.boxType = .separator
                line.translatesAutoresizingMaskIntoConstraints = false
                line.heightAnchor.constraint(equalToConstant: 30).isActive = true
                stack.addArrangedSubview(line)
                stack.setCustomSpacing(6, after: stack.arrangedSubviews[stack.arrangedSubviews.count - 2])
                stack.setCustomSpacing(6, after: line)
            }
            group.forEach(stack.addArrangedSubview)
        }
        material.addSubview(stack)
        NSLayoutConstraint.activate([
            material.leadingAnchor.constraint(equalTo: leadingAnchor), material.trailingAnchor.constraint(equalTo: trailingAnchor),
            material.topAnchor.constraint(equalTo: topAnchor), material.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: material.leadingAnchor, constant: 4),
            stack.trailingAnchor.constraint(equalTo: material.trailingAnchor, constant: -4),
            stack.topAnchor.constraint(equalTo: material.topAnchor, constant: 4),
            stack.bottomAnchor.constraint(equalTo: material.bottomAnchor, constant: -4),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func updateLayer() {
        super.updateLayer()
        material.layer?.borderColor = NSColor.separatorColor.cgColor
    }

    /// A dock item from a command, with a short name under the icon.
    static func button(_ command: Command, label: String) -> StripButton {
        let b = StripButton(command: command)
        b.dockLabel = label
        return b
    }

    static func menuButton(_ symbol: String, label: String, toolTip: String, _ commands: [Command]) -> StripButton {
        let b = StripButton(symbol: symbol, toolTip: toolTip, menu: commandMenu(commands))
        b.dockLabel = label
        return b
    }
}

/// The dock's main action: a labelled button in the app's accent colour (radius 12).
final class DockPrimaryButton: NSButton {
    private let accent: NSColor

    init(title: String, accent: NSColor, toolTip: String) {
        self.accent = accent
        super.init(frame: .zero)
        self.title = title
        self.toolTip = toolTip
        isBordered = false
        setButtonType(.momentaryChange)
        font = .systemFont(ofSize: 13, weight: .semibold)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: 44).isActive = true
        setAccessibilityLabel(title)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var intrinsicContentSize: NSSize {
        let w = (title as NSString).size(withAttributes: [.font: font ?? .systemFont(ofSize: 13)]).width
        return NSSize(width: ceil(w) + 32, height: 44)
    }

    override func draw(_ dirtyRect: NSRect) {
        let fill = isHighlighted ? accent.blended(withFraction: 0.2, of: .black) ?? accent : accent
        fill.setFill()
        NSBezierPath(roundedRect: bounds.insetBy(dx: 2, dy: 1), xRadius: Stage42.primaryRadius, yRadius: Stage42.primaryRadius).fill()
        let attributes: [NSAttributedString.Key: Any] = [.font: font ?? .systemFont(ofSize: 13), .foregroundColor: NSColor.white]
        let size = (title as NSString).size(withAttributes: attributes)
        (title as NSString).draw(at: NSPoint(x: (bounds.width - size.width) / 2, y: (bounds.height - size.height) / 2), withAttributes: attributes)
    }
}

extension NSControl {
    /// Apple system shapes: rounded rectangles, never capsules (macOS 26 draws push buttons and segments as capsules).
    func roundedRectangleShape() {
        if #available(macOS 26, *) {
            if let b = self as? NSButton { b.borderShape = .roundedRectangle }
            if let s = self as? NSSegmentedControl { s.borderShape = .roundedRectangle }
            // Earlier AppKit SDKs only expose this property on buttons and segmented controls.
            #if compiler(>=6.4)
            if let f = self as? NSTextField { f.borderShape = .roundedRectangle }
            #endif
        }
    }
}
