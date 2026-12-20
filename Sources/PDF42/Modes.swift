import AppKit
import Shared
import PDFKit

/// PDF42 modes (Apple design, 2026-12-19; canvas PDF42.dc.html markers 1–4, UXFlows "Read, mark up, sign"):
/// Read is a clean page; Markup, Forms and Pages each bring their own dock at the bottom of the page. In Markup a
/// text selection gets the highlight colours right next to it. Sign walks through the empty signature fields, and
/// deleting pages asks first and names what goes.
extension EditorWindowController {
    enum Mode: Int { case read, markup, forms, pages }

    func setupModes() {
        modeSwitch.segmentStyle = .automatic
        modeSwitch.controlSize = .regular
        modeSwitch.target = self
        modeSwitch.action = #selector(modeSwitched(_:))
        modeSwitch.identifier = NSUserInterfaceItemIdentifier("PDF42.modeSwitch")
        modeSwitch.setAccessibilityLabel(L("Work Mode"))
        for (i, command) in Cmd.modeCommands.enumerated() { modeSwitch.setToolTip(command.fullToolTip, forSegment: i) }
        setMode(.read)

        selectionBubble.isHidden = true
        selectionBubble.onColour = { [weak self] colour in self?.markSelection(.highlight, colour: colour) }
        selectionBubble.onTool = { [weak self] tool in self?.markSelection(tool, colour: nil) }
        NotificationCenter.default.addObserver(self, selector: #selector(textSelectionChanged(_:)), name: .PDFViewSelectionChanged, object: pdfView)
        NotificationCenter.default.addObserver(self, selector: #selector(pdfViewMoved(_:)), name: .PDFViewScaleChanged, object: pdfView)
        if let clip = Self.firstScrollView(in: pdfView)?.contentView {
            clip.postsBoundsChangedNotifications = true
            NotificationCenter.default.addObserver(self, selector: #selector(pdfViewMoved(_:)), name: NSView.boundsDidChangeNotification, object: clip)
        }
    }

    /// The document stage: the pane holding the page view (beside the sidebar and the inspector).
    var stagePane: NSView? { pdfView.superview?.superview }

    /// Centres the docks on the page view rather than on the whole window: once Shared has placed a dock, it moves
    /// into the stage pane, just above the status bar, and follows the pane when the sidebar or inspector changes.
    func homeDocks() {
        guard let stage = stagePane else { return }
        for strip in [markupStrip, formsStrip, pagesStrip] {
            guard let floating = strip.dock, let current = floating.superview, current !== stage else { continue }
            floating.removeFromSuperview()
            stage.addSubview(floating, positioned: .above, relativeTo: nil)
            let aboveStatus = floating.bottomAnchor.constraint(equalTo: statusBar.topAnchor, constant: -12)
            aboveStatus.priority = .defaultHigh
            NSLayoutConstraint.activate([
                aboveStatus,
                floating.bottomAnchor.constraint(lessThanOrEqualTo: stage.bottomAnchor, constant: -12),
                floating.centerXAnchor.constraint(equalTo: stage.centerXAnchor),
                floating.widthAnchor.constraint(lessThanOrEqualTo: stage.widthAnchor, constant: -32),
            ])
            floating.isHidden = strip.isHidden
        }
    }

    /// Space the floating dock takes at the bottom of the page view (0 in Read).
    var dockInset: CGFloat {
        guard let strip = [markupStrip, formsStrip, pagesStrip].first(where: { $0.isShown }) else { return 0 }
        let height = strip.dock.map { max($0.frame.height, $0.fittingSize.height) } ?? 0
        return (height > 0 ? height : 60) + 24
    }

    /// Content never hides under the dock: the last page (or row of thumbnails) can scroll above it.
    func updateDockInsets() {
        let bottom = dockInset
        for scroll in [Self.firstScrollView(in: pdfView), pageGrid as NSScrollView].compactMap({ $0 }) {
            scroll.automaticallyAdjustsContentInsets = false
            var insets = scroll.contentInsets
            guard insets.bottom != bottom else { continue }
            insets.bottom = bottom
            scroll.contentInsets = insets
        }
        if zoomMode != .custom { applyZoom() }
    }

    static func firstScrollView(in view: NSView) -> NSScrollView? {
        for sub in view.subviews {
            if let scroll = sub as? NSScrollView { return scroll }
            if let found = firstScrollView(in: sub) { return found }
        }
        return nil
    }

    // MARK: Switching

    func setMode(_ new: Mode) {
        mode = new
        modeSwitch.selectedSegment = new.rawValue
        markupStrip.isShown = new == .markup
        formsStrip.isShown = new == .forms
        pagesStrip.isShown = new == .pages
        hideSelectionBubble()
        let tool = pdfView.tool
        switch new {
        case .read:
            if tool != .select { setTool(.select) }
        case .markup:
            if tool.isFormField || tool == .link { setTool(.select) }
        case .forms:
            if !(tool.isFormField || tool == .link || tool == .select) { setTool(.select) }
        case .pages:
            if tool != .select { setTool(.select) }
        }
        // In Pages the thumbnails grow into the window's grid, so the narrow thumbnail column steps aside meanwhile.
        if let sidebarItem = splitViewController.splitViewItems.first {
            if new == .pages, !sidebarItem.isCollapsed { sidebarHiddenForPages = true; sidebarItem.isCollapsed = true }
            else if new != .pages, sidebarHiddenForPages { sidebarHiddenForPages = false; sidebarItem.isCollapsed = false }
        }
        if new == .pages { setPageView(.thumbnails) } else if pageView == .thumbnails { setPageView(.page) }
        refreshMarginNumbers()
        homeDocks()
        updateDockInsets()
        // The dock is placed asynchronously the first time; move and measure it again once it is in the window.
        DispatchQueue.main.async { [weak self] in self?.homeDocks(); self?.updateDockInsets() }
        window?.toolbar?.validateVisibleItems()
    }

    @objc func modeSwitched(_ sender: NSSegmentedControl) {
        setMode(Mode(rawValue: sender.selectedSegment) ?? .read)
    }

    /// View › Read / Markup / Forms / Pages.
    @objc func chooseModeAction(_ sender: Any?) {
        setMode(Mode(rawValue: commandTag(of: sender)) ?? .read)
    }

    // MARK: Docks

    func dockButton(_ command: Command, _ label: String, symbol: String? = nil) -> StripButton {
        let button = StripButton(command: command)
        if let symbol { button.setSymbol(symbol) }
        button.dockLabel = label
        return button
    }

    /// The four colours at the start of the Markup dock.
    func makeSwatches() -> ColourSwatches {
        let swatches = ColourSwatches(label: L("Colour"))
        swatches.onPick = { [weak self] colour in self?.pickDockColour(colour) }
        colourSwatches.append(swatches)
        return swatches
    }

    /// Rarer markup tools and commands, behind More at the end of the dock.
    func makeMoreMarkupButton() -> StripButton {
        let menu = NSMenu()
        for tool in [Tool.select, .strikeOut, .oval, .whiteout, .editText, .redact, .crop] { menu.addItem(Cmd.tool(tool).menuItem()) }
        menu.addItem(.separator())
        for command in [Cmd.findAndRedact, Cmd.applyRedactions, nil, Cmd.stamps, Cmd.insertImage, Cmd.highlightSelection] as [Command?] {
            if let command { menu.addItem(command.menuItem()) } else { menu.addItem(.separator()) }
        }
        let button = StripButton(symbol: "ellipsis.circle", toolTip: L("More markup tools"), menu: menu)
        button.identifier = NSUserInterfaceItemIdentifier("PDF42.markup.more")
        button.dockLabel = L("More")
        return button
    }

    /// A dock colour applies to the selected markup or the current tool; with no colour tool chosen it picks Highlight.
    func pickDockColour(_ colour: NSColor) {
        let tool = pdfView.tool
        if pdfView.selectedAnnotation == nil, tool == .select || tool == .eraser || tool.isAreaTool || tool.isFormField || tool == .whiteout {
            if let selection = pdfView.currentSelection, selection.string?.isEmpty == false {
                markSelection(.highlight, colour: colour)
                return
            }
            setTool(.highlight)
        }
        colorButton.color = colour
        colorChanged(colorButton)
        syncSwatches()
    }

    func syncSwatches() {
        let current = colorButton.color
        colourSwatches.forEach { $0.select(current) }
        selectionBubble.swatches.select(colors[.highlight])
    }

    // MARK: Colour next to the selection

    @objc func textSelectionChanged(_ note: Notification) {
        bubbleTimer?.invalidate()
        hideSelectionBubble()
        guard mode == .markup, pdfView.tool == .select, pdfView.currentSelection?.string?.isEmpty == false else { return }
        // Appears 0.3 s after the selection settles (UXBehavior, "Всплывающий формат").
        bubbleTimer = Timer.scheduledTimer(withTimeInterval: 0.3, repeats: false) { [weak self] _ in
            MainActor.assumeIsolated { self?.showSelectionBubble() }
        }
    }

    @objc func pdfViewMoved(_ note: Notification) {
        if !selectionBubble.isHidden { positionSelectionBubble() }
    }

    func showSelectionBubble() {
        guard mode == .markup, let host = pdfView.superview, pdfView.currentSelection?.string?.isEmpty == false else { return }
        if selectionBubble.superview !== host { host.addSubview(selectionBubble, positioned: .above, relativeTo: nil) }
        selectionBubble.swatches.select(colors[.highlight])
        selectionBubble.isHidden = false
        positionSelectionBubble()
    }

    func hideSelectionBubble() {
        selectionBubble.isHidden = true
    }

    /// Above the selection with a gap; below it when there is no room above. It never covers the selected text and
    /// stays inside the visible part of the page, clear of the title bar and the dock.
    func positionSelectionBubble() {
        guard let host = selectionBubble.superview, let selection = pdfView.currentSelection, !selection.pages.isEmpty else {
            hideSelectionBubble(); return
        }
        // Every line of the selection, on every page it spans.
        var union = CGRect.null
        for page in selection.pages {
            let inView = pdfView.convert(selection.bounds(for: page), from: page)
            union = union.union(pdfView.convert(inView, to: host))
        }
        selectionBubble.layoutSubtreeIfNeeded()
        let size = selectionBubble.fittingSize
        guard let frame = Self.bubbleFrame(selection: union, size: size, visible: bubbleArea(in: host), flipped: host.isFlipped) else {
            selectionBubble.isHidden = true   // scrolled away: out of the way until the selection is visible again
            return
        }
        selectionBubble.isHidden = false
        selectionBubble.frame = frame
    }

    /// The part of `host` where the colour card may appear: the page view minus the dock.
    func bubbleArea(in host: NSView) -> CGRect {
        var area = pdfView.frame
        if let dock = markupStrip.dock, !dock.isHidden, dock.window != nil, let dockHost = dock.superview {
            let d = dockHost.convert(dock.frame, to: host)
            if host.isFlipped { area.size.height = max(0, min(area.maxY, d.minY - 6) - area.minY) }
            else { let top = area.maxY; area.origin.y = max(area.minY, d.maxY + 6); area.size.height = max(0, top - area.minY) }
        }
        return area
    }

    /// Where the colour card goes for a selection (all rectangles in the same view coordinates). Nil when the
    /// selection is not in the visible area.
    static func bubbleFrame(selection r: CGRect, size: CGSize, visible: CGRect, flipped: Bool, gap: CGFloat = 10) -> CGRect? {
        guard !r.isNull, r.intersects(visible) else { return nil }
        let inner = visible.insetBy(dx: 8, dy: 4)
        var x = r.midX - size.width / 2
        x = max(inner.minX, min(inner.maxX - size.width, x))
        // In unflipped coordinates "above" is the larger y.
        let aboveY = flipped ? r.minY - gap - size.height : r.maxY + gap
        let belowY = flipped ? r.maxY + gap : r.minY - gap - size.height
        func fits(_ y: CGFloat) -> Bool { y >= inner.minY && y + size.height <= inner.maxY }
        let y: CGFloat
        if fits(aboveY) { y = aboveY }
        else if fits(belowY) { y = belowY }
        else {
            // A selection taller than the view: the edge of the visible area with more room.
            let roomTop = flipped ? r.minY - inner.minY : inner.maxY - r.maxY
            let roomBottom = flipped ? inner.maxY - r.maxY : r.minY - inner.minY
            let atTop = flipped ? inner.minY : inner.maxY - size.height
            let atBottom = flipped ? inner.maxY - size.height : inner.minY
            y = roomTop >= roomBottom ? atTop : atBottom
        }
        return CGRect(x: x, y: y, width: size.width, height: size.height)
    }

    func markSelection(_ tool: Tool, colour: NSColor?) {
        guard let selection = pdfView.currentSelection, selection.string?.isEmpty == false else { return }
        if let colour { colors[tool] = colour }
        addMarkup(for: selection, tool: tool)
        pdfView.clearSelection()
        hideSelectionBubble()
        syncSwatches()
    }

    // MARK: Sign

    /// Empty signature fields in page order: no digital signature value and no signature image placed in them.
    var emptySignatureFields: [(PDFAnnotation, PDFPage)] {
        guard let pdf else { return [] }
        return (0..<pdf.pageCount).flatMap { i -> [(PDFAnnotation, PDFPage)] in
            guard let page = pdf.page(at: i) else { return [] }
            return page.annotations.filter { a in
                a.isKind(.widget) && a.widgetFieldType == .signature && a.value(forAnnotationKey: .widgetValue) == nil
                    && Self.signatureImage(in: a, on: page) == nil
            }.map { ($0, page) }
        }
    }

    /// The signature or stamp image placed in a signature field (its middle lies inside the field), if any.
    static func signatureImage(in field: PDFAnnotation, on page: PDFPage) -> PDFAnnotation? {
        page.annotations.first { a in
            a.isKind(.stamp) && !(a is PageOverlay) && field.bounds.contains(CGPoint(x: a.bounds.midX, y: a.bounds.midY))
        }
    }

    /// Sign in the title bar: through the empty signature fields one by one, or the signature/stamp/initials sheet.
    @objc func signFlowAction(_ sender: Any?) {
        if emptySignatureFields.isEmpty { showStampsAction(sender) } else { nextSignatureFieldAction(sender) }
    }

    @objc func nextSignatureFieldAction(_ sender: Any?) {
        let fields = emptySignatureFields
        guard !fields.isEmpty else {
            banner.show(.info, L("This document has no empty signature fields."), action: L("Signature or Stamp…")) { [weak self] in
                self?.banner.hide()
                self?.showStampsAction(nil)
            }
            return
        }
        signatureFieldCursor = (signatureFieldCursor + 1) % fields.count
        let (field, page) = fields[signatureFieldCursor]
        currentSignatureField = (field, page)
        if pageView == .thumbnails { setPageView(.page) }
        pdfView.go(to: field.bounds.insetBy(dx: -40, dy: -80), on: page)
        let name = field.fieldName.flatMap { $0.isEmpty ? nil : $0 } ?? L("Signature")
        let text = L("Signature field %d of %d: %@", signatureFieldCursor + 1, fields.count, name)
        banner.show(.info, text, action: L("Sign Here")) { [weak self] in
            self?.banner.hide()
            self?.signHereAction(nil)
        }
    }

    /// Sign Here: the signature chosen from the library goes into the current signature field, scaled to fit it.
    @objc func signHereAction(_ sender: Any?) {
        let empty = emptySignatureFields
        let current = currentSignatureField.flatMap { c in empty.first { $0.0 === c.0 } }
        guard let (field, page) = current ?? empty.first else { NSSound.beep(); return }
        let vc = StampLibraryViewController { [weak self] image in self?.placeSignature(image, in: field, on: page) }
        vc.placement = { aspect in
            let fit = Self.fit(aspect: aspect, in: field.bounds)
            return MarkPlacement(widthPoints: fit.width, scanDPI: ScanResolution.dpi(of: page))
        }
        let anchor = pdfView.convert(field.bounds, from: page).intersection(pdfView.bounds)
        vc.popover = NSPopover.present(vc, from: nil, fallback: (anchor.isNull ? NSRect(x: pdfView.bounds.midX, y: pdfView.bounds.midY, width: 1, height: 1) : anchor, pdfView))
    }

    /// The largest rectangle with `aspect` (width / height) centred in `box`, 2 pt inside its edges.
    static func fit(aspect: CGFloat, in box: CGRect) -> CGRect {
        let inner = box.insetBy(dx: min(2, box.width / 4), dy: min(2, box.height / 4))
        let a = max(0.01, aspect)
        var size = CGSize(width: inner.width, height: inner.width / a)
        if size.height > inner.height { size = CGSize(width: inner.height * a, height: inner.height) }
        return CGRect(x: inner.midX - size.width / 2, y: inner.midY - size.height / 2, width: size.width, height: size.height)
    }

    /// Puts a signature image into a signature field (one Undo step), then moves on to the next empty field.
    func placeSignature(_ image: CGImage, in field: PDFAnnotation, on page: PDFPage) {
        let rect = Self.fit(aspect: CGFloat(image.width) / max(1, CGFloat(image.height)), in: field.bounds)
        let annotation = ImageStampAnnotation(image: image, bounds: rect)
        stamp(annotation)
        add(annotation, to: page, name: L("Sign Here"))
        setTool(.select)
        currentSignatureField = nil
        signatureFieldCursor = -1
        let remaining = emptySignatureFields.count
        if remaining > 0 {
            banner.show(.info, L("Signature placed. Signature fields left: %d.", remaining), action: L("Next Signature Field")) { [weak self] in
                self?.banner.hide()
                self?.nextSignatureFieldAction(nil)
            }
        } else {
            banner.show(.info, L("Every signature field is signed."), action: L("Sign Document…")) { [weak self] in
                self?.banner.hide()
                self?.signDocumentAction(nil)
            }
        }
    }

    // MARK: Delete pages

    /// Asks before deleting and names the pages that go; the deletion itself is `deletePagesAction` (one Undo step).
    @objc func confirmDeletePagesAction(_ sender: Any?) {
        guard let pdf, let window else { return }
        let indices = targetIndices
        guard !indices.isEmpty, indices.count < pdf.pageCount else { NSSound.beep(); return }
        let alert = NSAlert()
        alert.alertStyle = .warning
        let numbers = indices.map { $0 + 1 }.sorted()
        alert.messageText = numbers.count == 1 ? L("Delete page %d?", numbers[0]) : L("Delete %d pages?", numbers.count)
        alert.informativeText = L("Pages: %@", Self.pageList(numbers)) + "\n\n"
            + L("%d of %d pages remain. Markups and form fields on the deleted pages are removed with them. Edit › Undo brings them back.",
                pdf.pageCount - numbers.count, pdf.pageCount)
        let delete = alert.addButton(withTitle: L("Delete"))
        delete.hasDestructiveAction = true
        alert.addButton(withTitle: L("Cancel"))
        alert.beginSheetModal(for: window) { [weak self] response in
            guard response == .alertFirstButtonReturn, let self, self.pdf === pdf, self.targetIndices == indices else { return }
            self.deletePagesAction(nil)
        }
    }

    /// "1–3, 5, 8" for page numbers.
    static func pageList(_ numbers: [Int]) -> String {
        var parts: [String] = []
        var i = 0
        let sorted = numbers.sorted()
        while i < sorted.count {
            var j = i
            while j + 1 < sorted.count, sorted[j + 1] == sorted[j] + 1 { j += 1 }
            parts.append(j == i ? "\(sorted[i])" : "\(sorted[i])–\(sorted[j])")
            i = j + 1
        }
        return parts.joined(separator: ", ")
    }
}

/// Four highlight colours as small rounded squares (Apple shapes: tags radius 6, no circles), optionally with a
/// name under them as in the dock.
final class ColourSwatches: NSView {
    static let colours: [(NSColor, String)] = [
        (.systemYellow, L("Yellow")), (.systemGreen, L("Green")), (.systemBlue, L("Blue")), (.systemPink, L("Pink")),
    ]
    var onPick: ((NSColor) -> Void)?
    private var buttons: [SwatchButton] = []
    private let label: String?

    init(label: String?) {
        self.label = label
        super.init(frame: .zero)
        translatesAutoresizingMaskIntoConstraints = false
        setAccessibilityElement(true)
        setAccessibilityRole(.group)
        setAccessibilityLabel(L("Colour"))
        let row = NSStackView()
        row.spacing = 4
        for (i, (colour, name)) in Self.colours.enumerated() {
            let b = SwatchButton(colour: colour)
            b.tag = i
            b.target = self
            b.action = #selector(picked(_:))
            b.toolTip = name
            b.setAccessibilityLabel(name)
            b.identifier = NSUserInterfaceItemIdentifier("PDF42.swatch.\(i)")
            buttons.append(b)
            row.addArrangedSubview(b)
        }
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        if let label {
            let text = NSTextField(labelWithString: label)
            text.font = .systemFont(ofSize: 10.5, weight: .medium)
            text.textColor = .secondaryLabelColor
            text.translatesAutoresizingMaskIntoConstraints = false
            addSubview(text)
            NSLayoutConstraint.activate([
                row.topAnchor.constraint(equalTo: topAnchor, constant: 7),
                text.topAnchor.constraint(equalTo: row.bottomAnchor, constant: 3),
                text.centerXAnchor.constraint(equalTo: centerXAnchor),
                heightAnchor.constraint(equalToConstant: 46),
            ])
        } else {
            NSLayoutConstraint.activate([row.centerYAnchor.constraint(equalTo: centerYAnchor), heightAnchor.constraint(equalToConstant: 30)])
        }
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 6),
            row.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -6),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    @objc private func picked(_ sender: SwatchButton) {
        select(sender.colour)
        onPick?(sender.colour)
    }

    /// Rings the swatch matching `colour` (none when the colour is not one of the four).
    func select(_ colour: NSColor?) {
        for b in buttons { b.isChosen = colour.map { Self.same($0, b.colour) } ?? false }
    }

    static func same(_ a: NSColor, _ b: NSColor) -> Bool {
        guard let x = a.usingColorSpace(.sRGB), let y = b.usingColorSpace(.sRGB) else { return false }
        return abs(x.redComponent - y.redComponent) < 0.02 && abs(x.greenComponent - y.greenComponent) < 0.02
            && abs(x.blueComponent - y.blueComponent) < 0.02
    }
}

final class SwatchButton: NSButton {
    let colour: NSColor
    var isChosen = false { didSet { needsDisplay = true; setAccessibilityValue(isChosen ? L("Chosen") : nil) } }

    init(colour: NSColor) {
        self.colour = colour
        super.init(frame: .zero)
        title = ""
        isBordered = false
        setButtonType(.momentaryChange)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 22).isActive = true
        heightAnchor.constraint(equalToConstant: 22).isActive = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func draw(_ dirtyRect: NSRect) {
        let inner = NSBezierPath(roundedRect: bounds.insetBy(dx: 4, dy: 4), xRadius: 4, yRadius: 4)
        colour.setFill()
        inner.fill()
        NSColor.labelColor.withAlphaComponent(0.15).setStroke()
        inner.lineWidth = 0.5
        inner.stroke()
        if isChosen {
            let ring = NSBezierPath(roundedRect: bounds.insetBy(dx: 1, dy: 1), xRadius: Stage42.tagRadius, yRadius: Stage42.tagRadius)
            ring.lineWidth = 2
            NSColor.controlAccentColor.setStroke()
            ring.stroke()
        }
    }
}

/// The small card that appears over selected text in Markup: highlight colours, underline and strikethrough.
final class SelectionBubble: NSView {
    let swatches = ColourSwatches(label: nil)
    var onColour: ((NSColor) -> Void)?
    var onTool: ((Tool) -> Void)?
    private let material = NSVisualEffectView()

    init() {
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier("PDF42.selectionBubble")
        setAccessibilityElement(true)
        setAccessibilityRole(.toolbar)
        setAccessibilityLabel(L("Mark the selection"))
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOpacity = 0.18
        layer?.shadowRadius = 8
        layer?.shadowOffset = CGSize(width: 0, height: -2)
        material.material = .popover
        material.blendingMode = .withinWindow
        material.state = .active
        material.wantsLayer = true
        material.layer?.cornerRadius = Stage42.buttonRadius
        material.layer?.cornerCurve = .continuous
        material.layer?.masksToBounds = true
        material.layer?.borderWidth = 0.5
        material.layer?.borderColor = NSColor.separatorColor.cgColor
        material.translatesAutoresizingMaskIntoConstraints = false
        addSubview(material)
        swatches.onPick = { [weak self] colour in self?.onColour?(colour) }
        let underline = StripButton(symbol: Tool.underline.symbol, toolTip: Tool.underline.title)
        underline.target = self
        underline.action = #selector(underlineClicked)
        let strike = StripButton(symbol: Tool.strikeOut.symbol, toolTip: Tool.strikeOut.title)
        strike.target = self
        strike.action = #selector(strikeClicked)
        let line = NSBox()
        line.boxType = .separator
        let row = NSStackView(views: [swatches, line, underline, strike])
        row.spacing = 4
        row.edgeInsets = NSEdgeInsets(top: 3, left: 2, bottom: 3, right: 6)
        row.translatesAutoresizingMaskIntoConstraints = false
        material.addSubview(row)
        NSLayoutConstraint.activate([
            material.leadingAnchor.constraint(equalTo: leadingAnchor), material.trailingAnchor.constraint(equalTo: trailingAnchor),
            material.topAnchor.constraint(equalTo: topAnchor), material.bottomAnchor.constraint(equalTo: bottomAnchor),
            row.leadingAnchor.constraint(equalTo: material.leadingAnchor), row.trailingAnchor.constraint(equalTo: material.trailingAnchor),
            row.topAnchor.constraint(equalTo: material.topAnchor), row.bottomAnchor.constraint(equalTo: material.bottomAnchor),
            line.heightAnchor.constraint(equalToConstant: 20),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    @objc private func underlineClicked() { onTool?(.underline) }
    @objc private func strikeClicked() { onTool?(.strikeOut) }
}
