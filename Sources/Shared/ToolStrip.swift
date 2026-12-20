import AppKit

/// Slim bar under the toolbar for a mode's tools (markup in PDF42, formatting in DOC42/XLS42).
/// Controls sit in soft rounded groups, like the inspector bars of Pages and Freeform.
public final class ToolStrip: NSTitlebarAccessoryViewController {
    public enum Item {
        /// Momentary icon button.
        case command(Command)
        /// Exclusive tool (highlighted when selected via `select(tag:)`).
        case tool(Command)
        /// Any control: StripButton with a drop-down, ColorButton, SizeStepper, pop-up…
        case view(NSView)
        /// Exclusive tool with its own short name under the icon in the dock.
        case labeledTool(Command, String)
    }

    public enum Element {
        case group([Item])
        /// Shorthands
        case tools([Command])
        case buttons([Command])
        case view(NSView)
    }

    private let stack = NSStackView()
    private var toolButtons: [StripButton] = []
    private var groups: [StripGroup] = []
    /// Dock separators, keyed by the index of the group they precede.
    private var separators: [Int: NSView] = [:]
    /// Shown when the window is too narrow: the groups that did not fit, as a menu.
    private let overflow = StripButton(symbol: "chevron.right.2", toolTip: L("More"))
    /// Apple system: the strip's controls live in a dock floating at the bottom of the editor.
    public private(set) var dock: FloatingDock?
    private let floating = Stage42.floatingDock

    public init(_ elements: [Element]) {
        super.init(nibName: nil, bundle: nil)
        layoutAttribute = .bottom
        fullScreenMinHeight = Theme42.stripHeight

        stack.orientation = .horizontal
        stack.spacing = 8
        for element in elements {
            switch element {
            case .group(let items): groups.append(group(items))
            case .tools(let commands): groups.append(group(commands.map { .tool($0) }))
            case .buttons(let commands): groups.append(group(commands.map { .command($0) }))
            case .view(let view): groups.append(group([.view(view)]))
            }
        }
        if floating {
            stack.spacing = 2
            for b in toolButtons + groups.flatMap(\.items).compactMap({ $0 as? StripButton }) where b.dockLabel == nil {
                b.dockLabel = Self.dockName(b.toolTip)
            }
            groups.forEach { $0.plain = true }
            overflow.dockLabel = L("More")
        }
        // Groups further right give way first when the window is narrow.
        for (i, g) in groups.enumerated() {
            if floating, i > 0 {
                let line = DockSeparator()
                separators[i] = line
                stack.addArrangedSubview(line)
                stack.setVisibilityPriority(NSStackView.VisibilityPriority(rawValue: Float(900 - i)), for: line)
            }
            stack.addArrangedSubview(g)
            stack.setVisibilityPriority(i == 0 ? .mustHold : NSStackView.VisibilityPriority(rawValue: Float(900 - i)), for: g)
        }
        let more = StripGroup([overflow])
        more.isHidden = true
        stack.addArrangedSubview(more)
        stack.setVisibilityPriority(.mustHold, for: more)

        let container = StripContainer(frame: NSRect(x: 0, y: 0, width: 800, height: floating ? 0 : Theme42.stripHeight))
        container.onLayout = { [weak self] in self?.updateOverflow() }
        stack.translatesAutoresizingMaskIntoConstraints = false
        if floating {
            // The titlebar accessory keeps no height; the controls float over the editor.
            fullScreenMinHeight = 0
            let holder = StripContainer(frame: .zero)
            holder.onLayout = { [weak self] in self?.updateOverflow() }
            holder.addSubview(stack)
            NSLayoutConstraint.activate([
                stack.leadingAnchor.constraint(equalTo: holder.leadingAnchor),
                stack.trailingAnchor.constraint(equalTo: holder.trailingAnchor),
                stack.topAnchor.constraint(equalTo: holder.topAnchor),
                stack.bottomAnchor.constraint(equalTo: holder.bottomAnchor),
            ])
            dock = FloatingDock(content: holder)
            container.onWindow = { [weak self] window in self?.placeDock(in: window) }
            container.heightAnchor.constraint(equalToConstant: 0).isActive = true
            view = container
            return
        }
        container.addSubview(stack)
        let center = stack.centerXAnchor.constraint(equalTo: container.centerXAnchor)
        center.priority = .defaultLow
        NSLayoutConstraint.activate([
            center,
            stack.centerYAnchor.constraint(equalTo: container.centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: container.leadingAnchor, constant: 12),
            stack.trailingAnchor.constraint(lessThanOrEqualTo: container.trailingAnchor, constant: -12),
            container.heightAnchor.constraint(equalToConstant: Theme42.stripHeight),
        ])
        view = container
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    public var isShown: Bool {
        get { !isHidden }
        set { isHidden = !newValue }
    }

    public override var isHidden: Bool {
        didSet { dock?.isHidden = isHidden }
    }

    private func placeDock(in window: NSWindow?) {
        guard let dock, let window else { return }
        // Wait for the window's content to be laid out so the editor pane can be found.
        DispatchQueue.main.async {
            guard let host = Stage42.stageHost(in: window), dock.superview !== host else { return }
            dock.install(in: host)
            dock.isHidden = self.isHidden
            // The titlebar keeps no empty band for the strip.
            if let index = window.titlebarAccessoryViewControllers.firstIndex(where: { $0 === self }) {
                window.removeTitlebarAccessoryViewController(at: index)
            }
        }
    }

    /// The name under a dock icon: the tooltip without its shortcut or trailing explanation.
    static func dockName(_ toolTip: String?) -> String {
        var name = toolTip ?? ""
        for sep in [" (", " — ", "\n", ": "] { if let r = name.range(of: sep) { name = String(name[..<r.lowerBound]) } }
        return name.replacingOccurrences(of: "…", with: "")
    }

    /// Highlights the tool with `tag`, clearing the others.
    public func select(tag: Int) {
        toolButtons.forEach { $0.isOn = $0.tag == tag }
    }

    /// Marks momentary buttons as on/off (bold, italic… reflecting the selection).
    public func setState(_ on: Bool, for action: Selector, tag: Int = 0) {
        for case let b as StripButton in allButtons where b.action == action && b.tag == tag { b.isOn = on }
    }

    /// Groups hidden for the current context (text vs. object selection); they do not go to the overflow menu.
    private var contextHidden = Set<Int>()

    /// Shows only the groups at `indices` (contextual strips).
    public func showGroups(_ indices: Set<Int>) {
        for (i, g) in groups.enumerated() {
            let hide = !indices.contains(i)
            if hide { contextHidden.insert(i) } else { contextHidden.remove(i) }
            if g.isHidden != hide { g.isHidden = hide }
        }
        // A separator shows only between two shown groups.
        var seenShown = false
        for (i, g) in groups.enumerated() {
            let shown = !g.isHidden
            if let line = separators[i] {
                let hide = !(shown && seenShown)
                if line.isHidden != hide { line.isHidden = hide }
            }
            if shown { seenShown = true }
        }
        updateOverflow()
    }

    private var allButtons: [NSView] {
        groups.flatMap(\.items)
    }

    private var updatingOverflow = false

    private func updateOverflow() {
        guard !updatingOverflow else { return }
        updatingOverflow = true
        defer { updatingOverflow = false }
        let hidden = groups.enumerated().filter { !contextHidden.contains($0.offset) && stack.detachedViews.contains($0.element) }.map(\.element)
        let more = overflow.superview?.superview as? StripGroup
        if more?.isHidden != hidden.isEmpty { more?.isHidden = hidden.isEmpty }
        guard !hidden.isEmpty else { return }
        let menu = NSMenu()
        for (k, g) in hidden.enumerated() {
            if k > 0 { menu.addItem(.separator()) }
            for item in g.items {
                if let b = item as? StripButton {
                    if let drop = b.dropDown, let copy = drop.copy() as? NSMenu {
                        let sub = NSMenuItem(title: b.toolTip ?? "", action: nil, keyEquivalent: "")
                        sub.image = b.image
                        sub.submenu = copy
                        menu.addItem(sub)
                    } else if let action = b.action {
                        let mi = NSMenuItem(title: b.toolTip ?? "", action: action, keyEquivalent: "")
                        mi.tag = b.tag
                        mi.target = b.target
                        mi.image = b.image
                        menu.addItem(mi)
                    }
                }
            }
        }
        overflow.dropDown = menu
    }

    private func group(_ items: [Item]) -> StripGroup {
        let views: [NSView] = items.map { item in
            switch item {
            case .command(let c): return StripButton(command: c)
            case .tool(let c):
                let b = StripButton(command: c, toggle: true)
                toolButtons.append(b)
                return b
            case .view(let v): return v
            case .labeledTool(let c, let label):
                let b = StripButton(command: c, toggle: true)
                b.dockLabel = label
                toolButtons.append(b)
                return b
            }
        }
        return StripGroup(views)
    }
}

/// Reports layout passes so the strip can refresh its overflow menu.
final class StripContainer: NSView {
    var onLayout: (() -> Void)?
    var onWindow: ((NSWindow?) -> Void)?
    override func viewDidMoveToWindow() {
        super.viewDidMoveToWindow()
        onWindow?(window)
    }
    override func layout() {
        super.layout()
        DispatchQueue.main.async { [weak self] in self?.onLayout?() }
    }
}

/// Rounded capsule holding related controls.
final class StripGroup: NSView {
    let items: [NSView]
    /// In the dock groups have no fill of their own; thin separators divide them.
    var plain = false { didSet { needsDisplay = true } }

    init(_ views: [NSView]) {
        items = views
        super.init(frame: .zero)
        let stack = NSStackView(views: views)
        stack.spacing = 2
        stack.edgeInsets = NSEdgeInsets(top: 3, left: 4, bottom: 3, right: 4)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor),
            stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor),
            stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func draw(_ dirtyRect: NSRect) {
        guard !plain else { return }
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 8, yRadius: 8)
        NSColor.labelColor.withAlphaComponent(0.045).setFill()
        path.fill()
        // labelColor-based hairline: separatorColor resolves much darker on non-vibrant backgrounds
        // (DOC42's strip showed heavy outlines while PDF42's were faint).
        NSColor.labelColor.withAlphaComponent(0.08).setStroke()
        path.lineWidth = 0.5
        path.stroke()
    }
}

/// A thin vertical line between dock groups.
final class DockSeparator: NSView {
    override var intrinsicContentSize: NSSize { NSSize(width: 9, height: 30) }
    override func draw(_ dirtyRect: NSRect) {
        NSColor.labelColor.withAlphaComponent(0.16).setFill()  // visible on light and dark dock materials
        NSRect(x: 4, y: (bounds.height - 28) / 2, width: 1, height: 28).fill()
    }
}
