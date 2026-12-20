import AppKit
import Shared

/// SCN42 on the Apple system (2026-12-19; canvas SCN42.dc.html, UXFlows "Scan a stack"): a dark stage, the scanner
/// and its state in the middle of the title bar, Save PDF as the title bar's one action, and a dock at the bottom
/// whose main button is a round Scan (Space). Rare settings sit behind Preset and More (the inspector).
extension ScanWindowController {
    func makeDock() -> ToolStrip {
        func button(_ command: Command, _ label: String, symbol: String? = nil) -> StripButton {
            let b = StripButton(command: command)
            if let symbol { b.setSymbol(symbol) }
            b.dockLabel = label
            return b
        }
        let presets = StripButton(symbol: "slider.horizontal.3", toolTip: L("Preset: colour, resolution and paper in one choice"),
                                  menu: presetMenu)
        // Short dock names so the dock fits a narrow window in every language; the full names are in the tooltips.
        presets.dockLabel = L("Presets")
        presets.identifier = NSUserInterfaceItemIdentifier("SCN42.dock.preset")
        let more = button(Cmd.settingsPanel, L("More"), symbol: "more")
        more.identifier = NSUserInterfaceItemIdentifier("SCN42.dock.more")
        dockScanButton.target = self
        dockScanButton.action = #selector(scanAction(_:))
        let strip = ToolStrip([
            .group([.view(button(Cmd.importFiles, L("Files"))), .view(button(Cmd.scanWithPhone, L("iPhone")))]),
            .group([.view(button(Cmd.rotateRight, L("Rotate"))), .view(button(Cmd.deletePage, L("Delete"))),
                    .view(button(Cmd.recognize, L("Text")))]),
            .group([.view(presets), .view(more)]),
            .view(dockScanButton),
        ])
        // Dark like the stage it floats over.
        strip.dock?.appearance = NSAppearance(named: .darkAqua)
        return strip
    }

    /// The keyboard hint under the empty stage's text: a stack of pages can be scanned without the mouse.
    /// It is part of the empty state only; with pages on the stage the Scan button's tooltip carries it.
    func addKeyHint(to empty: NSStackView) {
        keyHint.font = .systemFont(ofSize: 12)
        keyHint.textColor = .secondaryLabelColor
        keyHint.alignment = .center
        keyHint.identifier = NSUserInterfaceItemIdentifier("SCN42.keyHint")
        empty.addArrangedSubview(keyHint)
        empty.setCustomSpacing(18, after: preview.emptyHint)
    }

    /// Centres the dock on the stage rather than on the whole window (the page strip and the inspector sit beside
    /// the stage): once Shared has placed it, it is moved into the stage pane, just above the status bar.
    func homeDock() {
        guard let floating = dock.dock, let current = floating.superview, current !== stageRoot else { return }
        floating.removeFromSuperview()
        stageRoot.addSubview(floating, positioned: .above, relativeTo: nil)
        let aboveStatus = floating.bottomAnchor.constraint(equalTo: statusBar.topAnchor, constant: -12)
        aboveStatus.priority = .defaultHigh
        NSLayoutConstraint.activate([
            aboveStatus,
            floating.bottomAnchor.constraint(lessThanOrEqualTo: stageRoot.bottomAnchor, constant: -12),
            floating.centerXAnchor.constraint(equalTo: preview.view.centerXAnchor),
            floating.widthAnchor.constraint(lessThanOrEqualTo: preview.view.widthAnchor, constant: -32),
        ])
    }

    /// Keeps the page above the dock: the stage's bottom inset is the dock's height plus its margins.
    func updateStageInset() {
        guard let floating = dock.dock else { preview.bottomInset = 0; return }
        let visible = !floating.isHidden && !dock.isHidden && Stage42.floatingDock
        let height = floating.frame.height > 0 ? floating.frame.height : floating.fittingSize.height
        preview.bottomInset = visible ? height + 24 : 0
    }

    /// Space scans (and scans again) unless a text field has the keyboard.
    func watchSpaceKey() {
        spaceMonitor = NSEvent.addLocalMonitorForEvents(matching: .keyDown) { [weak self] event in
            guard let self, let window = self.window, event.window === window, window.attachedSheet == nil,
                  event.keyCode == 49, event.modifierFlags.intersection([.command, .option, .control, .shift]).isEmpty,
                  !(window.firstResponder is NSText), !(window.firstResponder is NSTextField) else { return event }
            if self.canScan { self.scanAction(nil) } else { NSSound.beep() }
            return nil
        }
    }

    func stopWatchingSpaceKey() {
        if let spaceMonitor { NSEvent.removeMonitor(spaceMonitor) }
        spaceMonitor = nil
    }

    /// The scanner menu in the title bar names the chosen scanner with its state ("Epson DS-530 · Ready").
    func showScannerStatus(_ colour: NSColor) {
        let popup = toolbarImpl.scanners
        guard let scanner, let item = popup.selectedItem, item.representedObject as AnyObject? === scanner else { return }
        item.title = scanner.name + " · " + scanner.status.text
        item.image = Theme42.symbol("circle.fill", size: 8)?.tinted(colour)
    }
}

/// Scan › Preset in the dock, rebuilt each time it opens.
final class PresetMenuFiller: NSObject, NSMenuDelegate {
    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        for (i, p) in Store.allPresets.enumerated() {
            let item = NSMenuItem(title: p.name, action: #selector(ScanWindowController.presetAction(_:)), keyEquivalent: "")
            item.tag = i + 1
            menu.addItem(item)
        }
        menu.addItem(.separator())
        menu.addItem(Cmd.savePreset.menuItem())
        menu.addItem(Cmd.settingsPanel.menuItem())
    }
}

/// The dock's main action: a round capture button with its name beside it (full circles are kept for capture
/// buttons). While scanning it turns red and reads Stop.
final class CaptureButton: NSButton {
    private var hovering = false { didSet { needsDisplay = true } }

    init() {
        super.init(frame: .zero)
        title = L("Scan")
        isBordered = false
        setButtonType(.momentaryPushIn)
        translatesAutoresizingMaskIntoConstraints = false
        identifier = NSUserInterfaceItemIdentifier("SCN42.dock.scan")
        toolTip = L("Scan (Space)")
        heightAnchor.constraint(equalToConstant: 46).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var title: String { didSet { invalidateIntrinsicContentSize(); needsDisplay = true; setAccessibilityLabel(title) } }
    override var bezelColor: NSColor? { didSet { needsDisplay = true } }
    override var isEnabled: Bool { didSet { invalidateIntrinsicContentSize(); needsDisplay = true } }
    /// The name shows beside the circle only while the button can be used; a dead "Scan" label looks broken.
    var showsTitle: Bool { isEnabled }

    private var labelFont: NSFont { .systemFont(ofSize: 13, weight: .semibold) }

    override var intrinsicContentSize: NSSize {
        guard showsTitle else { return NSSize(width: 44, height: 46) }
        let w = (title as NSString).size(withAttributes: [.font: labelFont]).width
        return NSSize(width: 42 + 8 + ceil(w) + 12, height: 46)
    }

    override func updateTrackingAreas() {
        super.updateTrackingAreas()
        trackingAreas.forEach(removeTrackingArea)
        addTrackingArea(NSTrackingArea(rect: bounds, options: [.mouseEnteredAndExited, .activeInActiveApp, .inVisibleRect], owner: self))
    }
    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }

    override func draw(_ dirtyRect: NSRect) {
        let colour = isEnabled ? (bezelColor ?? .controlAccentColor).withAlphaComponent(hovering || isHighlighted ? 0.85 : 1)
            : NSColor.labelColor.withAlphaComponent(0.1)
        let circle = NSRect(x: 2, y: (bounds.height - 40) / 2, width: 40, height: 40)
        colour.setFill()
        NSBezierPath(ovalIn: circle).fill()
        if !isEnabled {
            NSColor.labelColor.withAlphaComponent(0.18).setStroke()
            let ring = NSBezierPath(ovalIn: circle.insetBy(dx: 0.5, dy: 0.5))
            ring.lineWidth = 1
            ring.stroke()
        }
        if let image {
            let side: CGFloat = 20
            let tinted = image.tinted(isEnabled ? .white : .tertiaryLabelColor)
            tinted.draw(in: NSRect(x: circle.midX - side / 2, y: circle.midY - side / 2, width: side, height: side),
                        from: .zero, operation: .sourceOver, fraction: 1, respectFlipped: true, hints: nil)
        }
        guard showsTitle else { return }
        let attrs: [NSAttributedString.Key: Any] = [.font: labelFont, .foregroundColor: NSColor.labelColor]
        let size = (title as NSString).size(withAttributes: attrs)
        (title as NSString).draw(at: NSPoint(x: circle.maxX + 8, y: (bounds.height - size.height) / 2), withAttributes: attrs)
    }
}

extension NSImage {
    /// A copy drawn in one colour (template-style), for icons on coloured backgrounds.
    func tinted(_ colour: NSColor) -> NSImage {
        let copy = NSImage(size: size, flipped: false) { rect in
            self.draw(in: rect)
            colour.set()
            rect.fill(using: .sourceAtop)
            return true
        }
        return copy
    }
}
