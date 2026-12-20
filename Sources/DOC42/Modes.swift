import AppKit
import Shared

/// Apple system (2026-12-19, DOC42 sketch): one title bar with the Write | Review | Layout switch; the mode's insert
/// actions float in a dock at the bottom; formatting appears next to the selection; rulers, margins and breaks only
/// in Layout; an empty document offers three labelled actions until the first character.
enum DocMode: Int, CaseIterable {
    case write, review, layout

    var title: String { [L("Write"), DocMode.reviewLabel, L("Layout")][rawValue] }
    /// The menu name "Review" is long in some languages (ru «Рецензирование»); the switch uses a short mode word
    /// where one is registered and the menu word elsewhere. The full meaning stays in the tooltip.
    private static var reviewLabel: String {
        let short = Localization.lookup("Review (mode)")
        return short == "Review (mode)" ? L("Review") : short
    }
    var symbol: String { ["pencil", "text.bubble", "ruler"][rawValue] }
    var toolTip: String {
        [L("Write: text only"), L("Review: changes and comments"), L("Layout: rulers, margins and columns")][rawValue]
    }
}

extension DocWindowController {
    var mode: DocMode { extras.mode }

    /// Called once from init: docks, the selection format bar, the empty-document actions and the starting mode.
    func installModes() {
        guard let window, let root = window.contentView else { return }
        for m in DocMode.allCases { if let dock = docks[m] { window.addTitlebarAccessoryViewController(dock) } }
        formatStrip.isHidden = true
        root.addSubview(formatStrip, positioned: .above, relativeTo: nil)
        emptyActions.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(emptyActions, positioned: .above, relativeTo: scroller)
        NSLayoutConstraint.activate([
            emptyActions.centerXAnchor.constraint(equalTo: scroller.centerXAnchor),
            emptyActions.topAnchor.constraint(equalTo: scroller.topAnchor, constant: 220),
        ])
        // A window opens in Layout only when the user last wanted rulers (View › Show Ruler); otherwise in Write.
        setMode(extras.rulerWanted ? .layout : .write, remember: false)
        updateEmptyActions()
        DispatchQueue.main.async { [weak self] in self?.compactSearchField() }
    }

    /// The toolbar search stays a compact field (it widens to the free space otherwise).
    private func compactSearchField() {
        guard let search = window?.toolbar?.items.compactMap({ $0 as? NSSearchToolbarItem }).first else { return }
        search.preferredWidthForSearchField = 150
        let field = search.searchField
        if !field.constraints.contains(where: { $0.identifier == "DOC42.searchWidth" }) {
            let c = field.widthAnchor.constraint(lessThanOrEqualToConstant: 180)
            c.identifier = "DOC42.searchWidth"
            c.isActive = true
        }
    }

    @objc func modeAction(_ sender: Any?) {
        setMode(DocMode(rawValue: commandTag(of: sender)) ?? .write)
    }

    func setMode(_ m: DocMode, remember: Bool = true) {
        let old = extras.mode
        extras.mode = m
        if m == .review, old != .review {
            extras.commentsBeforeReview = comments.shown
            setComments(shown: true)
        } else if old == .review, m != .review, let before = extras.commentsBeforeReview {
            setComments(shown: before)
            extras.commentsBeforeReview = nil
        }
        if remember || m == .layout {
            extras.rulerWanted = m == .layout
            if remember { UserDefaults.standard.set(extras.rulerWanted, forKey: "doc.ruler") }
        }
        syncRulerVisibility()
        modeSwitch.selected = m
        syncDocks()
        syncControls()
    }

    func syncDocks() {
        for (m, dock) in docks {
            let shown = extras.docksShown && m == extras.mode
            if dock.isShown != shown { dock.isShown = shown }
        }
        watchDocks()
        syncDockInset()
    }

    /// The floating dock must never hide the last lines or page: while it is shown, the page area gets a bottom
    /// inset of the dock's height + 24 pt, so the end of the document scrolls above it. The inset follows the dock
    /// when it is placed or resized, and when it fades out while typing and back.
    var dockInset: CGFloat {
        guard extras.docksShown, let dock = docks[extras.mode]?.dock, dock.superview != nil, !dock.isHidden,
              dock.alphaValue > 0.01, dock.frame.height > 0 else { return 0 }
        return dock.frame.height + 24
    }

    func syncDockInset() {
        let bottom = dockInset
        guard abs(scroller.contentInsets.bottom - bottom) > 0.5 || scroller.automaticallyAdjustsContentInsets else { return }
        scroller.automaticallyAdjustsContentInsets = false
        var insets = scroller.contentInsets
        insets.bottom = bottom
        scroller.contentInsets = insets
    }

    private func watchDocks() {
        guard extras.dockWatchers.isEmpty else { return }
        for strip in docks.values {
            guard let dock = strip.dock else { continue }
            dock.postsFrameChangedNotifications = true
            extras.dockWatchers.append(NotificationCenter.default.addObserver(
                forName: NSView.frameDidChangeNotification, object: dock, queue: .main) { [weak self] _ in self?.syncDockInset() })
            extras.dockWatchers.append(dock.observe(\.alphaValue, options: [.new]) { [weak self] _, _ in
                DispatchQueue.main.async { self?.syncDockInset() }
            })
            extras.dockWatchers.append(dock.observe(\.isHidden, options: [.new]) { [weak self] _, _ in
                DispatchQueue.main.async { self?.syncDockInset() }
            })
        }
    }

    func makeDocks() -> [DocMode: ToolStrip] {
        func button(_ c: Command, _ label: String, toggle: Bool = false) -> StripButton {
            let b = StripButton(command: c, toggle: toggle)
            b.dockLabel = label
            return b
        }
        func menuButton(_ symbol: String, _ label: String, _ commands: [Command]) -> StripButton {
            let b = StripButton(symbol: symbol, toolTip: label, menu: commandMenu(commands))
            b.dockLabel = label
            return b
        }
        let write = ToolStrip([
            .group([.view(button(Cmd.insertTable, L("Table"))), .view(button(Cmd.insertImage, L("Image"))),
                    .view(button(Cmd.link, L("Link"))), .view(button(Cmd.comment, L("Comment"))),
                    .view(menuButton("list.bullet", L("List"), [Cmd.bulletList, Cmd.numberedList])),
                    .view(button(Cmd.stamps, L("Stamp")))]),
            .group([.view(DockPrimaryButton(command: Cmd.signDocument, title: L("Sign")))]),
        ])
        let review = ToolStrip([
            .group([.view(button(Cmd.comment, L("Comment"))), .view(button(Cmd.trackChanges, L("Track"))),
                    .view(button(Cmd.previousChange, L("Previous"))), .view(button(Cmd.nextChange, L("Next"))),
                    .view(button(Cmd.acceptChange, L("Accept"))), .view(button(Cmd.rejectChange, L("Reject")))]),
            .group([.view(DockPrimaryButton(command: Cmd.acceptAllChanges, title: L("Accept All")))]),
        ])
        let layout = ToolStrip([
            .group([.view(menuButton("rectangle.dashed", L("Margins"), Cmd.margins)),
                    .view(menuButton("rectangle.portrait", L("Orientation"), [Cmd.portrait, Cmd.landscape])),
                    .view(menuButton("rectangle.split.2x1", L("Columns"), Cmd.columns)),
                    .view(button(Cmd.pageBreakDock, L("Page Break"))), .view(button(Cmd.sectionBreakDock, L("Section"))),
                    .view(button(Cmd.headerFooter, L("Header"))), .view(button(Cmd.pageNumbers, L("Numbers")))]),
            .group([.view(DockPrimaryButton(command: Cmd.documentSetup, title: L("Page Setup")))]),
        ])
        return [.write: write, .review: review, .layout: layout]
    }

    // MARK: - Formatting next to the selection

    /// Shows the format bar a moment after the selection settles (not while dragging out a selection).
    func scheduleFormatBar() {
        extras.formatBarGeneration += 1
        let generation = extras.formatBarGeneration
        guard formatStrip.isEnabled, activeTextView.selectedRange().length > 0, markupSource == nil else {
            hideFormatBar()
            return
        }
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [weak self] in
            guard let self, self.extras.formatBarGeneration == generation else { return }
            if NSEvent.pressedMouseButtons & 1 != 0 { self.scheduleFormatBar(); return }
            self.placeFormatBar(show: true)
        }
    }

    func hideFormatBar() {
        if !formatStrip.isHidden { formatStrip.isHidden = true }
    }

    /// Typing replaces the selection and hides the bar; formatting the selection keeps it (and moves it along).
    func formatBarAfterEdit() {
        if activeTextView.selectedRange().length == 0 { hideFormatBar() } else { placeFormatBar() }
    }

    /// Puts the bar above the first line of the selection (below it near the top edge); `show` reveals it.
    func placeFormatBar(show: Bool = false) {
        guard show || !formatStrip.isHidden else { return }
        guard formatStrip.isEnabled, markupSource == nil, let host = formatStrip.superview,
              let rect = selectionRect(in: host) else { hideFormatBar(); return }
        let area = scroller.frame
        guard rect.intersects(area) else { hideFormatBar(); return }
        let size = formatStrip.fittingSize
        var x = rect.minX
        x = max(area.minX + 8, min(x, area.maxX - size.width - 8))
        var y = rect.maxY + 8
        if y + size.height > area.maxY - 4 { y = rect.minY - size.height - 8 }
        formatStrip.frame = NSRect(x: x, y: max(area.minY + 4, y), width: size.width, height: size.height)
        if formatStrip.isHidden { formatStrip.isHidden = false }
    }

    /// The first line of the selection in `host` coordinates (the page or header text view that holds it).
    private func selectionRect(in host: NSView) -> NSRect? {
        let tv = activeTextView
        let r = tv.selectedRange()
        guard r.length > 0, let lm = tv.layoutManager, NSMaxRange(r) <= (tv.textStorage?.length ?? 0) else { return nil }
        let glyphs = lm.glyphRange(forCharacterRange: r, actualCharacterRange: nil)
        guard glyphs.length > 0 else { return nil }
        var effective = NSRange()
        guard let container = lm.textContainer(forGlyphAt: glyphs.location, effectiveRange: &effective),
              let view = container.textView, view.window === window else { return nil }
        var lineRange = NSRange()
        _ = lm.lineFragmentRect(forGlyphAt: glyphs.location, effectiveRange: &lineRange)
        let first = NSIntersectionRange(NSIntersectionRange(glyphs, effective), lineRange)
        var rect = lm.boundingRect(forGlyphRange: first.length > 0 ? first : glyphs, in: container)
        rect.origin.x += view.textContainerOrigin.x
        rect.origin.y += view.textContainerOrigin.y
        return host.convert(rect, from: view)
    }

    // MARK: - Empty document

    func updateEmptyActions() {
        let empty = storage.length == 0 && markupSource == nil && headerEditor == nil
        if emptyActions.isHidden == empty { emptyActions.isHidden = !empty }
    }

    @objc func emptyHeadingAction(_ sender: Any?) {
        window?.makeFirstResponder(textView)
        applyParagraphStyle("Heading1")
    }
}

extension Cmd {
    /// Dock copies of the break commands (icons for the Layout dock; menus keep the plain items).
    static let pageBreakDock = Command(L("Page Break"), #selector(W.insertPageBreakAction(_:)), symbol: "doc.badge.plus",
                                       toolTip: L("Page Break"))
    static let sectionBreakDock = Command(L("Section Break (Next Page)"), #selector(W.insertSectionBreakAction(_:)),
                                          symbol: "doc.text", toolTip: L("Section Break (Next Page)"))
}

/// Write | Review | Layout: a rectangular segmented switch (rounded rectangle, not a capsule).
final class ModeSwitch: NSView {
    private var buttons: [NSButton] = []
    private let onChange: (DocMode) -> Void
    var selected: DocMode = .write { didSet { refresh() } }

    init(onChange: @escaping (DocMode) -> Void) {
        self.onChange = onChange
        super.init(frame: NSRect(x: 0, y: 0, width: 240, height: 28))
        identifier = NSUserInterfaceItemIdentifier("DOC42.modeSwitch")
        setAccessibilityElement(true)
        setAccessibilityRole(.radioGroup)
        setAccessibilityLabel(L("Work Mode"))
        let stack = NSStackView()
        stack.spacing = 2
        stack.edgeInsets = NSEdgeInsets(top: 2, left: 2, bottom: 2, right: 2)
        stack.distribution = .fillEqually
        stack.translatesAutoresizingMaskIntoConstraints = false
        for m in DocMode.allCases {
            let b = ModeSegment(title: m.title, target: self, action: #selector(clicked(_:)))
            b.tag = m.rawValue
            b.toolTip = m.toolTip
            b.setAccessibilityRole(.radioButton)
            b.identifier = NSUserInterfaceItemIdentifier("DOC42.mode.\(["write", "review", "layout"][m.rawValue])")
            buttons.append(b)
            stack.addArrangedSubview(b)
        }
        addSubview(stack)
        translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor), stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor), stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            heightAnchor.constraint(equalToConstant: 28),
            widthAnchor.constraint(greaterThanOrEqualToConstant: 228),
        ])
        refresh()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds, xRadius: Stage42.fieldRadius, yRadius: Stage42.fieldRadius)
        NSColor.labelColor.withAlphaComponent(0.07).setFill()
        path.fill()
    }

    private func refresh() {
        for b in buttons {
            (b as? ModeSegment)?.isOn = b.tag == selected.rawValue
            b.setAccessibilityValue(b.tag == selected.rawValue)
        }
    }

    @objc private func clicked(_ sender: NSButton) {
        guard let m = DocMode(rawValue: sender.tag) else { return }
        onChange(m)
    }
}

private final class ModeSegment: NSButton {
    var isOn = false { didSet { needsDisplay = true } }

    init(title: String, target: AnyObject, action: Selector) {
        super.init(frame: .zero)
        self.title = title
        self.target = target
        self.action = action
        isBordered = false
        setButtonType(.momentaryChange)
        font = .systemFont(ofSize: 12, weight: .medium)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var intrinsicContentSize: NSSize {
        let w = (title as NSString).size(withAttributes: [.font: font ?? .systemFont(ofSize: 12)]).width
        return NSSize(width: ceil(w) + 24, height: 24)
    }

    override func draw(_ dirtyRect: NSRect) {
        if isOn {
            let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: 6, yRadius: 6)
            (effectiveAppearance.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
                ? NSColor.white.withAlphaComponent(0.16) : NSColor.white).setFill()
            NSGraphicsContext.saveGraphicsState()
            let shadow = NSShadow()
            shadow.shadowBlurRadius = 2
            shadow.shadowOffset = NSSize(width: 0, height: -0.5)
            shadow.shadowColor = NSColor.black.withAlphaComponent(0.18)
            shadow.set()
            path.fill()
            NSGraphicsContext.restoreGraphicsState()
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        let attrs: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 12, weight: isOn ? .semibold : .medium),
            .foregroundColor: isOn ? NSColor.labelColor : NSColor.secondaryLabelColor, .paragraphStyle: style,
        ]
        let h = (title as NSString).size(withAttributes: attrs).height
        (title as NSString).draw(in: NSRect(x: 0, y: (bounds.height - h) / 2, width: bounds.width, height: h), withAttributes: attrs)
    }
}

/// The mode's main action at the end of the dock: a labelled accent button (radius 12).
final class DockPrimaryButton: NSButton {
    init(command: Command, title: String) {
        super.init(frame: .zero)
        self.title = title
        action = command.action
        target = nil
        tag = command.tag
        toolTip = command.fullToolTip
        isBordered = false
        setButtonType(.momentaryChange)
        setAccessibilityLabel(title)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: 34).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    private static let titleFont = NSFont.systemFont(ofSize: 13, weight: .semibold)

    override var intrinsicContentSize: NSSize {
        NSSize(width: ceil((title as NSString).size(withAttributes: [.font: Self.titleFont]).width) + 32, height: 34)
    }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds, xRadius: Stage42.primaryRadius, yRadius: Stage42.primaryRadius)
        (isEnabled ? NSColor.controlAccentColor : NSColor.controlAccentColor.withAlphaComponent(0.4)).setFill()
        path.fill()
        if isHighlighted {
            NSColor.black.withAlphaComponent(0.15).setFill()
            path.fill()
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        let attrs: [NSAttributedString.Key: Any] = [.font: Self.titleFont, .foregroundColor: NSColor.white, .paragraphStyle: style]
        let h = (title as NSString).size(withAttributes: attrs).height
        (title as NSString).draw(in: NSRect(x: 0, y: (bounds.height - h) / 2, width: bounds.width, height: h), withAttributes: attrs)
    }
}

/// Small floating bar of formatting controls next to the selected text.
final class SelectionFormatBar: NSView {
    /// View › Hide Format Bar turns it off; the selection then shows nothing.
    var isEnabled = true
    private let material = NSVisualEffectView()
    private let items: [NSView]

    init(_ groups: [[NSView]]) {
        items = groups.flatMap { $0 }
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier("DOC42.formatBar")
        setAccessibilityElement(true)
        setAccessibilityRole(.toolbar)
        setAccessibilityLabel(L("Format"))
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOpacity = 0.18
        layer?.shadowRadius = 10
        layer?.shadowOffset = CGSize(width: 0, height: -3)
        material.material = .popover
        material.blendingMode = .withinWindow
        material.state = .active
        material.wantsLayer = true
        material.layer?.cornerRadius = Stage42.primaryRadius
        material.layer?.cornerCurve = .continuous
        material.layer?.masksToBounds = true
        material.layer?.borderWidth = 0.5
        material.layer?.borderColor = NSColor.separatorColor.cgColor
        material.translatesAutoresizingMaskIntoConstraints = false
        addSubview(material)
        let stack = NSStackView()
        stack.spacing = 2
        stack.edgeInsets = NSEdgeInsets(top: 4, left: 6, bottom: 4, right: 6)
        stack.translatesAutoresizingMaskIntoConstraints = false
        for (i, g) in groups.enumerated() {
            if i > 0 {
                let line = NSBox()
                line.boxType = .separator
                line.translatesAutoresizingMaskIntoConstraints = false
                line.heightAnchor.constraint(equalToConstant: 18).isActive = true
                stack.addArrangedSubview(line)
            }
            g.forEach { stack.addArrangedSubview($0) }
        }
        material.addSubview(stack)
        NSLayoutConstraint.activate([
            material.leadingAnchor.constraint(equalTo: leadingAnchor), material.trailingAnchor.constraint(equalTo: trailingAnchor),
            material.topAnchor.constraint(equalTo: topAnchor), material.bottomAnchor.constraint(equalTo: bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: material.leadingAnchor), stack.trailingAnchor.constraint(equalTo: material.trailingAnchor),
            stack.topAnchor.constraint(equalTo: material.topAnchor), stack.bottomAnchor.constraint(equalTo: material.bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func updateLayer() {
        super.updateLayer()
        material.layer?.borderColor = NSColor.separatorColor.cgColor
    }

    /// Bold, italic… reflect the selection.
    func setState(_ on: Bool, for action: Selector, tag: Int = 0) {
        for case let b as StripButton in items where b.action == action && b.tag == tag { b.isOn = on }
    }
}

/// Three labelled actions on the empty page: a heading, a table, a template. Gone with the first character.
final class EmptyDocumentActions: NSView {
    init(editor: DocWindowController) {
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier("DOC42.emptyActions")
        let stack = NSStackView()
        stack.spacing = 12
        stack.translatesAutoresizingMaskIntoConstraints = false
        let actions: [(String, String, Selector, AnyObject?)] = [
            (L("Heading"), "textformat.size", #selector(DocWindowController.emptyHeadingAction(_:)), editor),
            (L("Table"), "tablecells", #selector(DocWindowController.insertTableAction(_:)), editor),
            (L("From Template"), "doc.on.doc", #selector(AppDelegate.newFromTemplateAction(_:)), nil),
        ]
        for (title, symbol, action, target) in actions {
            stack.addArrangedSubview(EmptyActionTile(title: title, symbol: symbol, target: target, action: action))
        }
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor), stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor), stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }
}

private final class EmptyActionTile: NSButton {
    private var hovering = false { didSet { needsDisplay = true } }

    init(title: String, symbol: String, target: AnyObject?, action: Selector) {
        super.init(frame: .zero)
        self.title = title
        self.target = target
        self.action = action
        image = NSImage.suite(symbol, title, pointSize: 18)
        isBordered = false
        setButtonType(.momentaryChange)
        setAccessibilityLabel(title)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 128).isActive = true
        heightAnchor.constraint(equalToConstant: 76).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
    }

    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Stage42.buttonRadius, yRadius: Stage42.buttonRadius)
        NSColor.labelColor.withAlphaComponent(isHighlighted ? 0.12 : hovering ? 0.08 : 0.045).setFill()
        path.fill()
        NSColor.labelColor.withAlphaComponent(0.1).setStroke()
        path.lineWidth = 0.5
        path.stroke()
        if let image {
            let size = image.size
            let tinted = NSImage(size: size, flipped: false) { b in
                image.draw(in: b)
                NSColor.controlAccentColor.set()
                b.fill(using: .sourceAtop)
                return true
            }
            let y: CGFloat = isFlipped ? 14 : bounds.height - 14 - size.height
            tinted.draw(in: NSRect(x: (bounds.width - size.width) / 2, y: y, width: size.width, height: size.height))
        }
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 12, weight: .medium),
                                                    .foregroundColor: NSColor.labelColor, .paragraphStyle: style]
        (title as NSString).draw(in: NSRect(x: 4, y: isFlipped ? bounds.height - 26 : 10, width: bounds.width - 8, height: 16),
                                 withAttributes: attrs)
    }
}
