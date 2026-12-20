import AppKit
import Shared

/// Apple system window language for PPT42 (DESIGN.md, PPT42 sketch 2026-12-19): the slide on a dark stage, the mode
/// switch in the title bar, an insert dock at the bottom with ▶ Show as its one labelled primary button, selection
/// formatting next to the selection, and the inspector as a floating card.
extension DeckWindowController {
    /// Title bar: View › Commands… (the shared command palette).
    static let commands = Command(L("Commands…"), #selector(DeckWindowController.showCommandsAction(_:)), symbol: "command",
                                  toolTip: L("Find any command by name (⇧⌘O)"), label: L("Commands"))

    @objc func showCommandsAction(_ sender: Any?) { CommandPalette.shared.show() }

    // MARK: - Mode switch

    func configureModeSwitch() {
        modeSwitch.target = self
        modeSwitch.action = #selector(modeSwitchChanged(_:))
        modeSwitch.selectedSegment = 0
        modeSwitch.segmentStyle = .automatic
        modeSwitch.identifier = NSUserInterfaceItemIdentifier("PPT42.modeSwitch")
        modeSwitch.setAccessibilityLabel(L("Work Mode"))
        modeSwitch.setToolTip(L("Edit slides"), forSegment: 0)
        modeSwitch.setToolTip(L("Order and timing of animations"), forSegment: 1)
        modeSwitch.setToolTip(L("Rehearse with the timer and speaker notes"), forSegment: 2)
    }

    @objc func modeSwitchChanged(_ sender: NSSegmentedControl) {
        switch sender.selectedSegment {
        case 1:
            if mode != .normal { setMode(.normal) }
            showInspector(true, tab: 3)
        case 2:
            syncModeSwitch()
            if validate(#selector(rehearseAction(_:)), tag: 0) { rehearseAction(sender) } else { NSSound.beep() }
        default:
            if animationTabShown { showInspector(false) }
            if mode != .normal && mode != .master { setMode(.normal) }
        }
        syncModeSwitch()
    }

    func syncModeSwitch() {
        modeSwitch.selectedSegment = animationTabShown ? 1 : 0
    }

    override func setDocumentEdited(_ dirtyFlag: Bool) {
        super.setDocumentEdited(dirtyFlag)
        updateTitle()
    }

    // MARK: - Docks

    /// Insert dock: seven objects and ▶ Show (Play from the current slide).
    static func makeInsertStrip(owner: DeckWindowController) -> ToolStrip {
        func button(_ command: Command, _ label: String) -> StripButton {
            let b = StripButton(command: command)
            b.dockLabel = label
            return b
        }
        let shapeMenu = NSMenu()
        for item in Shapes.menuItems(action: #selector(DeckWindowController.insertShapeAction(_:)), target: nil) { shapeMenu.addItem(item) }
        let shape = StripButton(symbol: "square.on.circle", toolTip: L("Insert a shape"), menu: shapeMenu)
        shape.dockLabel = L("Shape")
        let newSlide = button(Cmd.newSlide, L("New Slide"))
        newSlide.identifier = NSUserInterfaceItemIdentifier("PPT42.dock.newSlide")
        let show = PrimaryDockButton(title: L("Show"), symbol: "play.fill", toolTip: L("Play the slide show from the current slide"))
        show.target = owner
        show.action = #selector(DeckWindowController.playCurrentAction(_:))
        show.identifier = NSUserInterfaceItemIdentifier("PPT42.dock.show")
        return ToolStrip([
            .group([.view(newSlide), .view(button(Cmd.textBox, L("Text"))), .view(shape), .view(button(Cmd.image, L("Picture"))),
                    .view(button(Cmd.table, L("Table"))), .view(button(Cmd.chart, L("Chart"))), .view(button(Cmd.media, L("Media")))]),
            .view(show),
        ])
    }

    /// Re-anchors both docks once the shared strip code has floated them over the editor: the insert dock above the
    /// notes line, the format dock next to the selection.
    func arrangeDocks(attempt: Int = 0) {
        guard let insert = insertStrip.dock, let host = insert.superview, formatBar.strip.dock?.superview != nil else {
            if attempt < 40 { DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { [weak self] in self?.arrangeDocks(attempt: attempt + 1) } }
            return
        }
        let editing = mode == .normal
        insertStrip.isShown = editing && !panelsHidden
        NSLayoutConstraint.deactivate(insertDockConstraints)
        host.removeConstraints(host.constraints.filter { ($0.firstItem === insert || $0.secondItem === insert) && !insertDockConstraints.contains($0) })
        if canvasScroll.window != nil {
            // With the inspector open the dock centres in the stage left of the card when it fits there; otherwise it
            // stays centred and the card ends above it.
            let reserve = inspectorShown ? canvas.rightReserve : 0
            let fitsLeft = reserve == 0 || insert.fittingSize.width <= canvasScroll.bounds.width - reserve - 24
            let raise = !fitsLeft && insertStrip.isShown
            if raise {
                // The dock sits 12 pt above the stage's bottom (the notes line is below the stage).
                let stageBottom = canvasScroll.convert(canvasScroll.bounds, to: nil).minY - contentBox.convert(contentBox.bounds, to: nil).minY
                let dockHeight = max(insert.frame.height, insert.fittingSize.height)
                inspectorBottom?.constant = -(max(0, stageBottom) + 12 + dockHeight + 12)
            } else {
                inspectorBottom?.constant = -12
            }
            insertDockConstraints = [
                insert.centerXAnchor.constraint(equalTo: canvasScroll.centerXAnchor, constant: fitsLeft ? -reserve / 2 : 0),
                insert.bottomAnchor.constraint(equalTo: canvasScroll.bottomAnchor, constant: -12),
                insert.widthAnchor.constraint(lessThanOrEqualTo: canvasScroll.widthAnchor, constant: -24),
            ]
            NSLayoutConstraint.activate(insertDockConstraints)
        }
        canvas.bottomReserve = insertStrip.isShown ? max(64, insert.fittingSize.height) + 12 : 0
        placeFormatDock()
    }

    /// The format card floats above the selection's top edge (clear of the rotation handle), or below it when there is
    /// no room above; it never covers the selection and stays inside the slide view (left of the inspector card, above
    /// the insert dock). With nothing selected it is hidden.
    func placeFormatDock() {
        let strip = formatBar.strip
        guard let dock = strip.dock, let host = dock.superview else { return }
        compactFormatDock(dock)
        styleFormatCard(dock)
        let objects = selectedObjects
        let show = formatBarEnabled && !panelsHidden && (mode == .normal || mode == .master) && (!objects.isEmpty || isEditingText)
            && canvasScroll.window != nil
        if strip.isShown != show { strip.isShown = show }
        NSLayoutConstraint.deactivate(formatDockConstraints)
        host.removeConstraints(host.constraints.filter { ($0.firstItem === dock || $0.secondItem === dock) && !formatDockConstraints.contains($0) })
        formatDockConstraints = []
        guard show, let rect = selectionRectInStage() else { return }
        dock.layoutSubtreeIfNeeded()
        let area = formatCardArea()
        // In a narrow window the card gives up its last groups to its "More" menu instead of leaving the stage.
        // Too narrow (a small window with the inspector open): first the text style pop-up goes, then the last groups
        // (their commands stay in the Format menu and the inspector) — never squeezed controls drawn over each other.
        var groups = formatBar.context
        strip.showGroups(groups)
        formatBar.stylePopup.isHidden = false
        dock.layoutSubtreeIfNeeded()
        var size = dock.fittingSize
        if size.width > area.width {
            formatBar.stylePopup.isHidden = true
            dock.layoutSubtreeIfNeeded()
            size = dock.fittingSize
        }
        while size.width > area.width, groups.count > 1, let last = groups.max() {
            groups.remove(last)
            strip.showGroups(groups)
            dock.layoutSubtreeIfNeeded()
            size = dock.fittingSize
        }
        size.width = min(size.width, area.width)
        let origin = Self.formatCardOrigin(size: size, selection: rect, area: area)
        formatDockConstraints = [
            dock.leadingAnchor.constraint(equalTo: canvasScroll.leadingAnchor, constant: origin.x),
            dock.topAnchor.constraint(equalTo: canvasScroll.topAnchor, constant: origin.y),
            dock.widthAnchor.constraint(lessThanOrEqualToConstant: max(120, area.width)),
        ]
        NSLayoutConstraint.activate(formatDockConstraints)
    }

    /// Room between the selection and the card: above, the rotation handle (22 pt) and a gap; below, a gap.
    static let formatCardGapAbove: CGFloat = 36
    static let formatCardGapBelow: CGFloat = 14

    /// Top-left origin (distance from the stage's top-left corner) for a card of `size` next to `selection`, both in
    /// top-down stage coordinates, kept inside `area`.
    static func formatCardOrigin(size: CGSize, selection: CGRect, area: CGRect) -> CGPoint {
        let x = min(max(selection.midX - size.width / 2, area.minX), max(area.minX, area.maxX - size.width))
        let above = selection.minY - formatCardGapAbove - size.height
        if above >= area.minY { return CGPoint(x: x, y: above) }
        let below = selection.maxY + formatCardGapBelow
        if below + size.height <= area.maxY { return CGPoint(x: x, y: below) }
        // A selection taller than the view: the top of the visible area, where the least of it is usually covered.
        return CGPoint(x: x, y: max(area.minY, min(above, area.maxY - size.height)))
    }

    /// The selection (or the edited text box), with its handles, in top-down coordinates of the stage scroll view.
    func selectionRectInStage() -> CGRect? {
        let objects = selectedObjects
        guard let first = objects.first else { return nil }
        var box = canvas.bounds(of: first)
        for o in objects.dropFirst() { box = box.union(canvas.bounds(of: o)) }
        let r = canvasScroll.convert(canvas.toView(box), from: canvas)
        let h = canvasScroll.bounds.height
        let top = canvasScroll.isFlipped ? r.minY : h - r.maxY
        return CGRect(x: r.minX, y: top, width: r.width, height: r.height).insetBy(dx: -5, dy: -5)
    }

    /// The part of the stage the card may use: below the title bar, above the insert dock, left of the inspector.
    func formatCardArea() -> CGRect {
        let b = canvasScroll.bounds
        var area = CGRect(x: 12, y: canvasScroll.contentView.contentInsets.top + 8, width: b.width - 24, height: 0)
        var bottom = b.height - 8
        if insertStrip.isShown, let insert = insertStrip.dock, insert.superview != nil, !insert.isHidden {
            let f = canvasScroll.convert(insert.bounds, from: insert)
            bottom = min(bottom, (canvasScroll.isFlipped ? f.minY : b.height - f.maxY) - 8)
        }
        if inspectorShown, inspectorCard.window != nil {
            let f = canvasScroll.convert(inspectorCard.bounds, from: inspectorCard)
            if f.minX > area.minX + 200 { area.size.width = min(area.width, f.minX - 12 - area.minX) }
        }
        area.size.height = max(0, bottom - area.minY)
        return area
    }

    /// The card's frame in the same top-down stage coordinates as `selectionRectInStage()` (for checks).
    func formatCardFrameInStage() -> CGRect? {
        guard let dock = formatBar.strip.dock, dock.superview != nil else { return nil }
        let r = canvasScroll.convert(dock.bounds, from: dock)
        let h = canvasScroll.bounds.height
        return CGRect(x: r.minX, y: canvasScroll.isFlipped ? r.minY : h - r.maxY, width: r.width, height: r.height)
    }

    /// A material card (radius 12, hairline, shadow) with solid enough a fill to read over a white slide or the dark
    /// stage, rather than the dock's translucent glass.
    func styleFormatCard(_ dock: NSView) {
        guard let fx = dock.subviews.compactMap({ $0 as? NSVisualEffectView }).first else { return }
        if fx.identifier?.rawValue == "PPT42.formatCard" { return }
        fx.identifier = NSUserInterfaceItemIdentifier("PPT42.formatCard")
        fx.material = .menu
        fx.blendingMode = .withinWindow
        fx.state = .active
        fx.layer?.cornerRadius = Self.formatCardRadius
        fx.layer?.cornerCurve = .continuous
        let tint = NSView()
        tint.wantsLayer = true
        tint.layer?.backgroundColor = Self.formatCardFill.cgColor
        tint.translatesAutoresizingMaskIntoConstraints = false
        fx.addSubview(tint, positioned: .below, relativeTo: fx.subviews.first)
        NSLayoutConstraint.activate([
            tint.leadingAnchor.constraint(equalTo: fx.leadingAnchor), tint.trailingAnchor.constraint(equalTo: fx.trailingAnchor),
            tint.topAnchor.constraint(equalTo: fx.topAnchor), tint.bottomAnchor.constraint(equalTo: fx.bottomAnchor),
        ])
        dock.layer?.shadowOpacity = 0.28
        dock.layer?.shadowRadius = 14
        dock.layer?.shadowOffset = CGSize(width: 0, height: -5)
        dock.setAccessibilityLabel(L("Format"))
    }

    static let formatCardRadius: CGFloat = 12
    /// The stage is always dark (the window uses Dark Aqua): a near-opaque graphite card.
    static let formatCardFill = NSColor(calibratedWhite: 0.17, alpha: 0.94)

    /// Next to the selection the format controls are icons only (names stay in the tooltips and for VoiceOver).
    private func compactFormatDock(_ dock: NSView) {
        func visit(_ view: NSView) {
            if let b = view as? StripButton, b.dockLabel != nil, b.dropDown?.identifier?.rawValue != "keep" {
                let name = b.dockLabel
                b.dockLabel = nil
                b.setAccessibilityLabel(name)
            }
            view.subviews.forEach(visit)
        }
        visit(dock)
    }
}

/// The dock's one labelled primary button (radius 12, accent fill): "▶ Show".
final class PrimaryDockButton: NSButton {
    init(title: String, symbol: String, toolTip: String) {
        super.init(frame: .zero)
        self.title = title
        image = NSImage.suite(symbol, title, pointSize: 12)
        imagePosition = .imageLeading
        isBordered = false
        self.toolTip = toolTip
        setAccessibilityLabel(title)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: 40).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    private static let font = NSFont.systemFont(ofSize: 13, weight: .semibold)

    override var intrinsicContentSize: NSSize {
        let w = (title as NSString).size(withAttributes: [.font: Self.font]).width
        return NSSize(width: ceil(w) + 16 + 6 + 28, height: 40)
    }

    override func draw(_ dirtyRect: NSRect) {
        let r = bounds.insetBy(dx: 3, dy: 3)
        let path = NSBezierPath(roundedRect: r, xRadius: Stage42.primaryRadius, yRadius: Stage42.primaryRadius)
        var fill = NSColor.controlAccentColor
        if !isEnabled { fill = fill.withAlphaComponent(0.4) } else if isHighlighted { fill = fill.blended(withFraction: 0.2, of: .black) ?? fill }
        fill.setFill()
        path.fill()
        let attrs: [NSAttributedString.Key: Any] = [.font: Self.font, .foregroundColor: NSColor.white]
        let text = NSAttributedString(string: title, attributes: attrs)
        let ts = text.size()
        let iconSide: CGFloat = 12
        let total = iconSide + 6 + ts.width
        var x = r.midX - total / 2
        if let image {
            let tinted = NSImage(size: NSSize(width: iconSide, height: iconSide), flipped: false) { rect in
                image.draw(in: rect)
                NSColor.white.set()
                rect.fill(using: .sourceAtop)
                return true
            }
            tinted.draw(in: NSRect(x: x, y: r.midY - iconSide / 2, width: iconSide, height: iconSide))
        }
        x += iconSide + 6
        text.draw(at: NSPoint(x: x, y: r.midY - ts.height / 2))
    }
}
