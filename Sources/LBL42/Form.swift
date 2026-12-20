import AppKit
import Shared

/// Closure targets for controls built in code.
private final class ActionBox: NSObject {
    let run: (NSControl) -> Void
    init(_ run: @escaping (NSControl) -> Void) { self.run = run }
    @objc func fire(_ sender: NSControl) { run(sender) }
}

private var actionKey = 0

extension NSControl {
    @discardableResult
    func onAction(_ run: @escaping (NSControl) -> Void) -> Self {
        let box = ActionBox(run)
        objc_setAssociatedObject(self, &actionKey, box, .OBJC_ASSOCIATION_RETAIN)
        target = box
        action = #selector(ActionBox.fire(_:))
        return self
    }
}

/// A text field that reports every keystroke (for live preview) and the end of editing.
final class LiveField: NSTextField, NSTextFieldDelegate {
    var onChange: ((String) -> Void)?
    var onEnd: ((String) -> Void)?

    convenience init(_ value: String, placeholder: String = "", multiline: Bool = false) {
        self.init(string: value)
        placeholderString = placeholder
        delegate = self
        if multiline {
            usesSingleLineMode = false
            cell?.wraps = true
            cell?.isScrollable = false
            lineBreakMode = .byWordWrapping
        }
    }

    func controlTextDidChange(_ obj: Notification) { onChange?(stringValue) }
    func controlTextDidEndEditing(_ obj: Notification) { onEnd?(stringValue) }

    /// Return inserts a line break in multi-line fields (Option-Return is not needed).
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.insertNewline(_:)), !usesSingleLineMode {
            textView.insertNewlineIgnoringFieldEditor(nil)
            return true
        }
        return false
    }
}

/// A vertical form: section titles and label/control rows, rebuilt whenever its subject changes.
final class FormView: NSView {
    let stack = NSStackView()
    private let scroll = NSScrollView()

    override init(frame: NSRect) {
        super.init(frame: frame)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 14, left: 14, bottom: 18, right: 14)
        stack.translatesAutoresizingMaskIntoConstraints = false
        let document = FlippedView()
        document.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(stack)
        scroll.documentView = document
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.autohidesScrollers = true
        scroll.translatesAutoresizingMaskIntoConstraints = false
        addSubview(scroll)
        NSLayoutConstraint.activate([
            scroll.topAnchor.constraint(equalTo: topAnchor), scroll.bottomAnchor.constraint(equalTo: bottomAnchor),
            scroll.leadingAnchor.constraint(equalTo: leadingAnchor), scroll.trailingAnchor.constraint(equalTo: trailingAnchor),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: scroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            stack.leadingAnchor.constraint(equalTo: document.leadingAnchor), stack.trailingAnchor.constraint(equalTo: document.trailingAnchor),
            stack.topAnchor.constraint(equalTo: document.topAnchor), stack.bottomAnchor.constraint(equalTo: document.bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    func clear() { stack.arrangedSubviews.forEach { $0.removeFromSuperview() } }

    /// True while one of this form's fields is being typed in (rebuilding would drop the caret).
    var isEditing: Bool {
        guard let editor = window?.firstResponder as? NSTextView, editor.isFieldEditor,
              let field = editor.delegate as? NSView else { return false }
        return field.isDescendant(of: self)
    }

    private func fill(_ view: NSView) {
        stack.addArrangedSubview(view)
        view.translatesAutoresizingMaskIntoConstraints = false
        view.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -28).isActive = true
    }

    func title(_ text: String, big: Bool = false) {
        let label = NSTextField(labelWithString: text)
        label.font = .systemFont(ofSize: big ? 15 : 12, weight: big ? .bold : .semibold)
        label.textColor = big ? .labelColor : .secondaryLabelColor
        if stack.arrangedSubviews.count > 0 { stack.setCustomSpacing(16, after: stack.arrangedSubviews.last!) }
        fill(label)
    }

    func note(_ text: String, color: NSColor = .secondaryLabelColor) {
        let label = NSTextField(wrappingLabelWithString: text)
        label.font = .systemFont(ofSize: 11.5)
        label.textColor = color
        fill(label)
    }

    /// A control filling the width.
    func add(_ view: NSView, height: CGFloat? = nil) {
        fill(view)
        if let height { view.heightAnchor.constraint(equalToConstant: height).isActive = true }
    }

    /// The label above its controls (Apple system, 2026-12-19: labels above fields).
    func row(_ label: String, _ views: NSView...) {
        let text = NSTextField(labelWithString: label)
        text.font = .systemFont(ofSize: 11.5)
        text.textColor = .secondaryLabelColor
        let line = NSStackView(views: views)
        line.spacing = 6
        line.alignment = .firstBaseline
        let block = NSStackView(views: [text, line])
        block.orientation = .vertical
        block.alignment = .leading
        block.spacing = 4
        fill(block)
    }

    /// Several controls on one line.
    func line(_ views: NSView...) {
        let line = NSStackView(views: views)
        line.spacing = 6
        fill(line)
    }

    func field(_ value: String, width: CGFloat? = nil, placeholder: String = "", multiline: Bool = false,
               change: @escaping (String) -> Void) -> LiveField {
        let f = LiveField(value, placeholder: placeholder, multiline: multiline)
        f.onChange = change
        if let width {
            f.translatesAutoresizingMaskIntoConstraints = false
            f.widthAnchor.constraint(equalToConstant: width).isActive = true
        }
        return f
    }

    func numberField(_ value: Double, width: CGFloat = 56, change: @escaping (Double) -> Void) -> LiveField {
        let f = field(mm(value), width: width) { text in if let v = number(text) { change(v) } }
        f.alignment = .right
        return f
    }

    func check(_ title: String, _ on: Bool, change: @escaping (Bool) -> Void) -> NSButton {
        let b = NSButton(checkboxWithTitle: title, target: nil, action: nil)
        b.state = on ? .on : .off
        b.onAction { change(($0 as! NSButton).state == .on) }
        return b
    }

    func popup(_ items: [(id: String, title: String)], selected: String, change: @escaping (String) -> Void) -> NSPopUpButton {
        let p = NSPopUpButton(frame: .zero, pullsDown: false)
        for item in items {
            p.addItem(withTitle: item.title)
            p.lastItem?.representedObject = item.id
        }
        if let i = items.firstIndex(where: { $0.id == selected }) { p.selectItem(at: i) }
        p.onAction { control in
            if let id = (control as! NSPopUpButton).selectedItem?.representedObject as? String { change(id) }
        }
        return p
    }

    func button(_ title: String, symbol: String? = nil, run: @escaping () -> Void) -> NSButton {
        let b = NSButton(title: title, target: nil, action: nil)
        b.bezelStyle = .rounded
        b.roundedRectangleShape()
        if let symbol { b.image = Theme42.symbol(symbol); b.imagePosition = .imageLeading }
        b.onAction { _ in run() }
        return b
    }

    /// A choice of a few options in a side panel: a plain rounded-rect tab switch (not the capsule segmented control).
    func segmented(_ titles: [String], selected: Int, change: @escaping (Int) -> Void) -> TabSwitch {
        let s = TabSwitch(titles: titles, selected: selected)
        s.onChange = change
        return s
    }
}

/// Apple system tab switch (2026-12-19): rounded rectangles on a quiet track, the selected tab accent-tinted, 13 pt
/// text. Each tab is a radio button for VoiceOver; the whole switch is a radio group.
final class TabSwitch: NSView {
    private(set) var selectedIndex: Int
    var onChange: ((Int) -> Void)?
    private(set) var tabs: [Tab] = []
    private let stack = NSStackView()

    init(titles: [String], selected: Int) {
        selectedIndex = selected
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.radioGroup)
        stack.orientation = .horizontal
        stack.spacing = 2
        stack.distribution = .fillEqually
        stack.edgeInsets = NSEdgeInsets(top: 2, left: 2, bottom: 2, right: 2)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: topAnchor), stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: leadingAnchor), stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            heightAnchor.constraint(equalToConstant: 30),
        ])
        for (i, title) in titles.enumerated() {
            let tab = Tab(title: title) { [weak self] in self?.select(i, notify: true) }
            tabs.append(tab)
            stack.addArrangedSubview(tab)
        }
        update()
    }

    required init?(coder: NSCoder) { fatalError() }

    func select(_ index: Int, notify: Bool = false) {
        guard tabs.indices.contains(index) else { return }
        let changed = index != selectedIndex
        selectedIndex = index
        update()
        if notify && changed { onChange?(index) }
    }

    func setToolTip(_ text: String, forTab index: Int) {
        if tabs.indices.contains(index) { tabs[index].toolTip = text }
    }

    private func update() {
        for (i, tab) in tabs.enumerated() { tab.isOn = i == selectedIndex }
    }

    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        layer?.cornerRadius = Stage42.buttonRadius
        layer?.cornerCurve = .continuous
        effectiveAppearance.performAsCurrentDrawingAppearance {
            layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(0.06).cgColor
        }
    }

    final class Tab: NSButton {
        private let handler: () -> Void
        var isOn = false {
            didSet {
                needsDisplay = true
                setAccessibilityValue(isOn ? 1 : 0)
                font = .systemFont(ofSize: 13, weight: isOn ? .semibold : .regular)
            }
        }

        init(title: String, handler: @escaping () -> Void) {
            self.handler = handler
            super.init(frame: .zero)
            self.title = title
            isBordered = false
            font = .systemFont(ofSize: 13)
            setButtonType(.momentaryChange)
            setAccessibilityRole(.radioButton)
            setAccessibilityLabel(title)
            target = self
            action = #selector(clicked)
            setContentCompressionResistancePriority(.defaultHigh, for: .horizontal)
        }

        required init?(coder: NSCoder) { fatalError() }

        @objc private func clicked() { handler() }

        override var intrinsicContentSize: NSSize {
            let bold = NSFont.systemFont(ofSize: 13, weight: .semibold)
            let w = (title as NSString).size(withAttributes: [.font: bold]).width
            return NSSize(width: ceil(w) + 24, height: 26)
        }

        override func draw(_ dirtyRect: NSRect) {
            let accent = NSColor.controlAccentColor
            if isOn {
                let tint = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua ? 0.30 : 0.16
                accent.withAlphaComponent(tint).setFill()
                NSBezierPath(roundedRect: bounds, xRadius: Stage42.buttonRadius - 2, yRadius: Stage42.buttonRadius - 2).fill()
            } else if isHighlighted {
                NSColor.labelColor.withAlphaComponent(0.06).setFill()
                NSBezierPath(roundedRect: bounds, xRadius: Stage42.buttonRadius - 2, yRadius: Stage42.buttonRadius - 2).fill()
            }
            let dark = effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
            let ink: NSColor = isOn ? (dark ? accent.blended(withFraction: 0.35, of: .white) ?? accent : accent) : .secondaryLabelColor
            let attrs: [NSAttributedString.Key: Any] = [.font: font ?? .systemFont(ofSize: 13), .foregroundColor: ink]
            let size = (title as NSString).size(withAttributes: attrs)
            let rect = NSRect(x: max(4, (bounds.width - size.width) / 2), y: (bounds.height - size.height) / 2,
                              width: min(size.width, bounds.width - 8), height: size.height)
            (title as NSString).draw(with: rect, options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine], attributes: attrs)
        }
    }
}

final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}
