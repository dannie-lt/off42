import AppKit

/// Inspector pattern (approved 2026-12-08, canvas page 3): the selection's properties live in the right-hand inspector
/// and apply at once (⌘Z undoes each change; no OK/Apply). Its tabs are one segmented bar across the top; sections start
/// with a small uppercase heading. Quick picks at a button are a popover attached to that button with its arrow
/// (`NSPopover.present`); a sheet is only for questions about the whole document.
public enum Inspector42 {
    /// Space between the inspector's top edge and its tab bar.
    public static let top: CGFloat = 12
    /// Side margins of the tab bar and of the panes under it.
    public static let inset: CGFloat = 14

    /// A section heading (Apple system, 2026-12-19): 13 pt semibold in sentence case, no capitals or tracking.
    public static func header(_ text: String) -> NSTextField {
        let label = NSTextField(labelWithString: "")
        label.attributedStringValue = NSAttributedString(string: text, attributes: [
            .font: NSFont.systemFont(ofSize: 13, weight: .semibold), .foregroundColor: NSColor.labelColor,
        ])
        label.setAccessibilityRole(.staticText)
        label.setAccessibilityLabel(text)
        return label
    }
}

/// The inspector's tab bar: equal segments across the inspector's width, text labels (or icons with tooltips where text
/// labels cannot fit). `onChange` gets the selected index.
public final class InspectorTabs: NSSegmentedControl {
    public var onChange: ((Int) -> Void)?

    /// Text tabs.
    public convenience init(_ labels: [String]) {
        self.init(frame: .zero)
        segmentCount = labels.count
        for (i, label) in labels.enumerated() { setLabel(label, forSegment: i) }
        configure()
    }

    /// Icon tabs, each with its name as tooltip and accessibility label.
    public convenience init(symbols: [(symbol: String, label: String)]) {
        self.init(frame: .zero)
        segmentCount = symbols.count
        for (i, s) in symbols.enumerated() {
            setImage(NSImage.suite(s.symbol, s.label), forSegment: i)
            setToolTip(s.label, forSegment: i)
        }
        configure()
    }

    private func configure() {
        trackingMode = .selectOne
        segmentDistribution = .fillEqually
        selectedSegment = 0
        identifier = NSUserInterfaceItemIdentifier("inspectorTabs")
        setAccessibilityLabel(L("Inspector"))
        translatesAutoresizingMaskIntoConstraints = false
        target = self
        action = #selector(changed)
    }

    @objc private func changed() { onChange?(selectedSegment) }

    /// Pins the bar across the top of `root` (below `top`, the safe area by default) and returns the anchor the panes
    /// start under.
    @discardableResult
    public func pin(in root: NSView, below top: NSLayoutYAxisAnchor? = nil) -> NSLayoutYAxisAnchor {
        if superview !== root { root.addSubview(self) }
        NSLayoutConstraint.activate([
            topAnchor.constraint(equalTo: top ?? root.safeAreaLayoutGuide.topAnchor, constant: Inspector42.top),
            leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: Inspector42.inset),
            trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -Inspector42.inset),
        ])
        return bottomAnchor
    }
}

public extension NSPopover {
    /// Shows `content` in a transient popover attached by its arrow to what opened it: the clicked view when the sender
    /// is one, else the first visible toolbar item of `items` (a menu item from a toolbar menu opens at that menu's
    /// button), else `fallback` (a rect in a view). Returns the popover, or nil when there is nowhere to attach it.
    @discardableResult
    static func present(_ content: NSViewController, from sender: Any?, toolbarItems items: [NSToolbarItem?] = [],
                        edge: NSRectEdge = .minY, fallback: (rect: NSRect, view: NSView)? = nil) -> NSPopover? {
        let popover = NSPopover()
        popover.contentViewController = content
        popover.behavior = .transient
        popover.animates = true
        if let view = sender as? NSView, view.window != nil, !view.isHiddenOrHasHiddenAncestor {
            popover.show(relativeTo: view.bounds, of: view, preferredEdge: edge)
        } else if let item = items.lazy.compactMap({ $0 }).first(where: { NSPopover.isVisible($0) }) {
            popover.show(relativeTo: item)
        } else if let fallback, fallback.view.window != nil {
            popover.show(relativeTo: fallback.rect, of: fallback.view, preferredEdge: edge)
        } else {
            return nil
        }
        return popover
    }

    /// Whether a toolbar item is on screen (in a visible toolbar, not in its overflow menu).
    private static func isVisible(_ item: NSToolbarItem) -> Bool {
        guard let toolbar = item.toolbar, toolbar.isVisible else { return false }
        return toolbar.visibleItems?.contains { $0 === item } ?? false
    }
}
