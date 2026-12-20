import AppKit
import Shared

/// Apple system window language for XLS42 (canvas sketch "XLS42", 2026-12-19): the grid runs edge to edge; the title
/// bar holds the name, the mode switch (Data | Formulas | Print), Share and the inspector; the formula bar shares the
/// title glass; the mode's tools float in a dock at the bottom; sheets are segments in a small panel on the left and
/// the selection totals with the zoom sit in a panel on the right, instead of a status bar.
enum SheetMode: Int, CaseIterable {
    case data, formulas, print

    var title: String {
        switch self {
        case .data: return L("Data")
        case .formulas: return L("Formulas")
        case .print: return L("Print")
        }
    }

    var toolTip: String {
        switch self {
        case .data: return L("Enter and format data")
        case .formulas: return L("Functions, names and checks")
        case .print: return L("Print area and page breaks")
        }
    }
}

/// A small floating panel over the grid (sheet segments, selection totals): a translucent rounded rectangle.
final class StagePanel: NSView {
    private let material = NSVisualEffectView()
    let content = NSStackView()

    override init(frame: NSRect) {
        super.init(frame: frame)
        translatesAutoresizingMaskIntoConstraints = false
        wantsLayer = true
        layer?.shadowColor = NSColor.black.cgColor
        layer?.shadowOpacity = 0.10
        layer?.shadowRadius = 9
        layer?.shadowOffset = CGSize(width: 0, height: -3)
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
        content.orientation = .horizontal
        content.spacing = 12
        content.edgeInsets = NSEdgeInsets(top: 0, left: 3, bottom: 0, right: 3)
        content.translatesAutoresizingMaskIntoConstraints = false
        material.addSubview(content)
        NSLayoutConstraint.activate([
            material.leadingAnchor.constraint(equalTo: leadingAnchor), material.trailingAnchor.constraint(equalTo: trailingAnchor),
            material.topAnchor.constraint(equalTo: topAnchor), material.bottomAnchor.constraint(equalTo: bottomAnchor),
            content.leadingAnchor.constraint(equalTo: material.leadingAnchor), content.trailingAnchor.constraint(equalTo: material.trailingAnchor),
            content.topAnchor.constraint(equalTo: material.topAnchor), content.bottomAnchor.constraint(equalTo: material.bottomAnchor),
            heightAnchor.constraint(equalToConstant: 34),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func updateLayer() {
        super.updateLayer()
        material.layer?.borderColor = NSColor.separatorColor.cgColor
    }
}

/// The dock's main action: a labelled button in the app's accent colour (radius 12).
final class DockPrimaryButton: NSButton {
    private let accent: NSColor
    var dropDown: NSMenu?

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
        return NSSize(width: ceil(w) + 30 + (dropDown != nil ? 12 : 0), height: 44)
    }

    override func mouseDown(with event: NSEvent) {
        if let dropDown {
            dropDown.popUp(positioning: nil, at: NSPoint(x: 0, y: isFlipped ? bounds.maxY + 4 : -4), in: self)
        } else {
            super.mouseDown(with: event)
        }
    }

    override func draw(_ dirtyRect: NSRect) {
        let fill = isHighlighted ? accent.blended(withFraction: 0.2, of: .black) ?? accent : accent
        fill.setFill()
        NSBezierPath(roundedRect: bounds.insetBy(dx: 2, dy: 1), xRadius: Stage42.primaryRadius, yRadius: Stage42.primaryRadius).fill()
        let attributes: [NSAttributedString.Key: Any] = [.font: font ?? .systemFont(ofSize: 13), .foregroundColor: NSColor.white]
        let size = (title as NSString).size(withAttributes: attributes)
        let x = dropDown != nil ? 15 : (bounds.width - size.width) / 2
        (title as NSString).draw(at: NSPoint(x: x, y: (bounds.height - size.height) / 2), withAttributes: attributes)
        if dropDown != nil {
            let chevron = NSBezierPath()
            let cx = bounds.maxX - 16, cy = bounds.midY
            chevron.move(to: NSPoint(x: cx - 3, y: cy + (isFlipped ? -1.5 : 1.5)))
            chevron.line(to: NSPoint(x: cx, y: cy + (isFlipped ? 1.5 : -1.5)))
            chevron.line(to: NSPoint(x: cx + 3, y: cy + (isFlipped ? -1.5 : 1.5)))
            chevron.lineWidth = 1.5
            NSColor.white.setStroke()
            chevron.stroke()
        }
    }
}

/// Quick actions at the selection (sketch marker 3): a small rounded button at the selection's lower right corner
/// that opens chart, conditional formatting and freeze commands for that range.
final class QuickActionsButton: NSButton {
    var menuProvider: (() -> NSMenu)?

    init() {
        super.init(frame: NSRect(x: 0, y: 0, width: 24, height: 22))
        title = ""
        isBordered = false
        image = NSImage.suite("wand.and.stars", L("Quick Actions"), pointSize: 11)
        imagePosition = .imageOnly
        toolTip = L("Quick Actions")
        setAccessibilityLabel(L("Quick Actions"))
        identifier = NSUserInterfaceItemIdentifier("XLS42.quickActions")
        isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func mouseDown(with event: NSEvent) {
        guard let menu = menuProvider?() else { return }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: isFlipped ? bounds.maxY + 3 : -3), in: self)
    }

    override func draw(_ dirtyRect: NSRect) {
        let path = NSBezierPath(roundedRect: bounds.insetBy(dx: 0.5, dy: 0.5), xRadius: Stage42.tagRadius, yRadius: Stage42.tagRadius)
        NSColor.windowBackgroundColor.setFill()
        path.fill()
        NSColor.separatorColor.setStroke()
        path.lineWidth = 1
        path.stroke()
        if let image {
            let r = NSRect(x: (bounds.width - image.size.width) / 2, y: (bounds.height - image.size.height) / 2,
                           width: image.size.width, height: image.size.height)
            let tinted = NSImage(size: image.size, flipped: false) { rect in
                image.draw(in: rect)
                NSColor.controlAccentColor.set()
                rect.fill(using: .sourceAtop)
                return true
            }
            tinted.draw(in: r)
        }
    }
}

extension SheetWindowController {
    // MARK: - Mode switch

    func makeModeSwitch() -> NSSegmentedControl {
        let control = NSSegmentedControl(labels: SheetMode.allCases.map(\.title), trackingMode: .selectOne,
                                         target: self, action: #selector(modeSwitchChanged(_:)))
        for m in SheetMode.allCases { control.setToolTip(m.toolTip, forSegment: m.rawValue) }
        control.selectedSegment = SheetMode.data.rawValue
        control.segmentStyle = .automatic
        if #available(macOS 26, *) { control.borderShape = .roundedRectangle }
        control.setAccessibilityLabel(L("Work Mode"))
        control.identifier = NSUserInterfaceItemIdentifier("XLS42.modeSwitch")
        return control
    }

    @objc func modeSwitchChanged(_ sender: NSSegmentedControl) {
        setMode(SheetMode(rawValue: sender.selectedSegment) ?? .data)
    }

    /// View › Data / Formulas / Print (⌃⌘1…3) and the title-bar switch.
    @objc func modeMenuAction(_ sender: Any?) {
        setMode(SheetMode(rawValue: commandTag(of: sender)) ?? .data)
    }

    /// Shows the mode's dock; Print also shows the page layout (where the printed pages end).
    func setMode(_ new: SheetMode) {
        let old = mode
        mode = new
        modeSwitch.selectedSegment = new.rawValue
        applyDockVisibility()
        if new == .print, !pageLayoutShown { setPageLayout(true) }
        if old == .print, new != .print, pageLayoutShown { setPageLayout(false) }
    }

    /// Called by setPageLayout: View › Page Layout switches to Print mode and back.
    func pageLayoutDidChange(_ on: Bool) {
        if on, mode != .print { mode = .print; modeSwitch.selectedSegment = mode.rawValue; applyDockVisibility() }
        if !on, mode == .print { mode = .data; modeSwitch.selectedSegment = mode.rawValue; applyDockVisibility() }
    }

    func applyDockVisibility() {
        dataDock.isShown = dockShown && mode == .data
        formulasDock.isShown = dockShown && mode == .formulas
        printDock.isShown = dockShown && mode == .print
        watchBottomPanels()
        syncGridBottomInset()
    }

    /// Height at the bottom of the grid covered by the floating dock and the sheet panel, plus a margin: the grid's
    /// bottom inset, so the last rows can always scroll above them (and Return/arrow keys keep the cell above them).
    var gridBottomCover: CGFloat {
        guard let root = scrollView.superview else { return 0 }
        let bottom = scrollView.frame.minY
        var cover: CGFloat = 0
        let docks = [dataDock, formulasDock, printDock].compactMap(\.dock)
        for v in docks + [tabsPanel] as [NSView] where v.superview === root && !v.isHidden && v.alphaValue > 0.01 && v.frame.height > 0 {
            cover = max(cover, (root.isFlipped ? root.bounds.height - v.frame.minY : v.frame.maxY) - bottom)
        }
        return cover > 0 ? cover + 12 : 0
    }

    func syncGridBottomInset() {
        let bottom = gridBottomCover
        guard abs(scrollView.contentInsets.bottom - bottom) > 0.5 else { return }
        var insets = scrollView.contentInsets
        insets.bottom = bottom
        scrollView.contentInsets = insets
    }

    private func watchBottomPanels() {
        guard bottomInsetWatchers.isEmpty else { return }
        let docks = [dataDock, formulasDock, printDock].compactMap(\.dock)
        for v in docks + [tabsPanel] as [NSView] {
            v.postsFrameChangedNotifications = true
            bottomInsetWatchers.append(NotificationCenter.default.addObserver(
                forName: NSView.frameDidChangeNotification, object: v, queue: .main) { [weak self] _ in self?.syncGridBottomInset() })
            bottomInsetWatchers.append(v.observe(\.alphaValue, options: [.new]) { [weak self] _, _ in
                DispatchQueue.main.async { self?.syncGridBottomInset() }
            })
            bottomInsetWatchers.append(v.observe(\.isHidden, options: [.new]) { [weak self] _, _ in
                DispatchQueue.main.async { self?.syncGridBottomInset() }
            })
        }
    }

    // MARK: - Docks

    private func dockButton(_ command: Command, label: String) -> StripButton {
        let b = StripButton(command: command)
        b.dockLabel = label
        return b
    }

    private func dockMenuButton(_ symbol: String, label: String, toolTip: String, _ commands: [Command]) -> StripButton {
        let b = StripButton(symbol: symbol, toolTip: toolTip, menu: commandMenu(commands))
        b.dockLabel = label
        return b
    }

    /// Data: cell formats (sketch marker 5) — currency, percent, borders, fill, sort, filter; Chart is the main action.
    func makeDataDock() -> ToolStrip {
        let fill = StripButton(symbol: "paintbrush", toolTip: L("Fill colour"))
        fill.dockLabel = L("Fill")
        fill.target = self
        fill.action = #selector(dockFillAction(_:))
        let chart = DockPrimaryButton(title: L("Chart"), accent: Theme42.App.xls.accent, toolTip: L("Insert a chart of the selected cells"))
        chart.dropDown = commandMenu(Cmd.charts)
        chart.identifier = NSUserInterfaceItemIdentifier("XLS42.dock.chart")
        return ToolStrip([
            .group([.view(dockButton(Cmd.currencyFormat, label: L("Currency"))), .view(dockButton(Cmd.percentFormat, label: L("Percent"))),
                    .view(dockMenuButton("squareshape.split.3x3", label: L("Borders"), toolTip: L("Borders"),
                                         [Cmd.bordersAll, Cmd.bordersOutside, Cmd.bordersBottom, Cmd.bordersNone])),
                    .view(fill)]),
            .group([.view(dockMenuButton("arrow.up.arrow.down", label: L("Sort"), toolTip: L("Sort"),
                                         [Cmd.sortAscending, Cmd.sortDescending, Cmd.sortDialog])),
                    .view(dockButton(Cmd.filter, label: L("Filter")))]),
            .group([.view(chart)]),
        ])
    }

    /// Formulas: sums, names and checks; Function is the main action.
    func makeFormulasDock() -> ToolStrip {
        let function = DockPrimaryButton(title: L("Function"), accent: Theme42.App.xls.accent, toolTip: L("Insert Function…"))
        function.target = self
        function.action = #selector(insertFunctionAction(_:))
        function.identifier = NSUserInterfaceItemIdentifier("XLS42.dock.function")
        return ToolStrip([
            .group([.view(dockButton(Cmd.autoSum, label: L("Sum"))), .view(dockButton(Cmd.defineName, label: L("Name"))),
                    .view(dockButton(Cmd.validation, label: L("Validation")))]),
            .group([.view(dockButton(Cmd.goalSeek, label: L("Goal Seek"))), .view(dockButton(Cmd.pivot, label: L("Pivot"))),
                    .view(dockButton(Cmd.group, label: L("Group")))]),
            .group([.view(function)]),
        ])
    }

    /// Print: print area and page breaks (the page layout is shown in this mode); Print is the main action.
    func makePrintDock() -> ToolStrip {
        let print = DockPrimaryButton(title: L("Print"), accent: Theme42.App.xls.accent, toolTip: L("Print"))
        print.action = #selector(NSDocument.printDocument(_:))
        print.identifier = NSUserInterfaceItemIdentifier("XLS42.dock.print")
        let area = dockMenuButton("printer", label: L("Print Area"), toolTip: L("Print area"), [Cmd.setPrintArea, Cmd.clearPrintArea])
        let page = StripButton(symbol: "doc.plaintext", toolTip: L("Page settings"))
        page.dockLabel = L("Page")
        page.target = self
        page.action = #selector(dockPageSettingsAction(_:))
        return ToolStrip([
            .group([.view(area), .view(page), .view(dockButton(Cmd.freeze, label: L("Freeze"))),
                    .view(dockButton(Cmd.gridlinesDock, label: L("Gridlines")))]),
            .group([.view(print)]),
        ])
    }

    @objc func dockFillAction(_ sender: NSButton) {
        let palette = ColorPaletteViewController(selected: sheet[grid.active].style.fill, allowsNone: true) { [weak self] picked in
            guard let self else { return }
            self.fillPopover?.performClose(nil)
            self.setFill(picked)
        }
        let p = NSPopover()
        p.contentViewController = palette
        p.behavior = .transient
        p.show(relativeTo: sender.bounds, of: sender, preferredEdge: .maxY)
        palette.popover = p
        fillPopover = p
    }

    @objc func dockPageSettingsAction(_ sender: Any?) { showInspector(.sheet) }

    // MARK: - Bottom panels

    /// Sheet segments on the left, totals and zoom on the right; the dock sits between them.
    func installBottomPanels(in root: NSView) {
        tabsPanel.content.spacing = 0
        tabBar.setContentCompressionResistancePriority(.init(250), for: .horizontal)
        tabsPanel.content.addArrangedSubview(tabBar)
        tabsPanel.identifier = NSUserInterfaceItemIdentifier("XLS42.sheetsPanel")
        summaryPanel.identifier = NSUserInterfaceItemIdentifier("XLS42.summaryPanel")
        summaryPanel.content.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 8)
        statusBar.zoom.slider.isHidden = true
        for v in statusBar.zoom.arrangedSubviews where v !== statusBar.zoom.percent { v.isHidden = true }
        status.setContentCompressionResistancePriority(.init(250), for: .horizontal)
        status.lineBreakMode = .byTruncatingTail
        summaryPanel.content.addArrangedSubview(status)
        summaryPanel.content.addArrangedSubview(statusBar.zoom)
        summaryPanel.setAccessibilityElement(true)
        summaryPanel.setAccessibilityRole(.group)
        summaryPanel.setAccessibilityLabel(L("Selection totals and zoom"))
        quickActions.menuProvider = { [weak self] in self?.quickActionsMenu() ?? NSMenu() }
        for v in [tabsPanel, summaryPanel, quickActions] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(v, positioned: .above, relativeTo: nil)
        }
        quickActionsLeading = quickActions.leadingAnchor.constraint(equalTo: root.leadingAnchor)
        quickActionsTop = quickActions.topAnchor.constraint(equalTo: root.topAnchor)
        NSLayoutConstraint.activate([
            tabsPanel.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: 14),
            tabsPanel.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -16),
            tabsPanel.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor, multiplier: 0.3),
            summaryPanel.trailingAnchor.constraint(equalTo: inspector.leadingAnchor, constant: -14),
            summaryPanel.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -16),
            summaryPanel.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor, multiplier: 0.3),
            quickActionsLeading!, quickActionsTop!,
            quickActions.widthAnchor.constraint(equalToConstant: 24), quickActions.heightAnchor.constraint(equalToConstant: 22),
        ])
    }

    /// Hides the totals panel when nothing is summed.
    func updateSummaryPanel() {
        status.isHidden = status.stringValue.isEmpty
        summaryPanel.content.spacing = status.isHidden ? 0 : 12
        keepPanelsBesideDocks()
    }

    /// The side panels give way to the dock in a narrow window (the totals truncate, the sheets scroll).
    func keepPanelsBesideDocks() {
        guard !panelsTiedToDocks, let root = summaryPanel.superview else { return }
        let docks = [dataDock, formulasDock, printDock].compactMap(\.dock)
        guard docks.count == 3, docks.allSatisfy({ $0.superview === root }) else {
            DispatchQueue.main.async { [weak self] in
                guard let self, !self.panelsTiedToDocks, [self.dataDock, self.formulasDock, self.printDock].allSatisfy({ $0.dock?.superview != nil }) else { return }
                self.keepPanelsBesideDocks()
            }
            return
        }
        panelsTiedToDocks = true
        for dock in docks {
            let a = summaryPanel.leadingAnchor.constraint(greaterThanOrEqualTo: dock.trailingAnchor, constant: 10)
            let b = tabsPanel.trailingAnchor.constraint(lessThanOrEqualTo: dock.leadingAnchor, constant: -10)
            a.priority = .init(999)
            b.priority = .init(999)
            NSLayoutConstraint.activate([a, b])
        }
    }

    // MARK: - Quick actions

    func updateQuickActions() {
        let sel = clampedSelection
        guard sel.count > 1, !grid.isEditing, let root = quickActions.superview, sel.end.row < RefPart.maxRow, sel.end.col < RefPart.maxCol else {
            quickActions.isHidden = true
            return
        }
        let r = grid.convert(grid.rect(sel.end), to: root)
        let viewport = scrollView.convert(scrollView.contentView.frame, to: root)
        // Just under the selection's lower right corner (its top edge).
        let corner = NSPoint(x: r.maxX - 24, y: root.isFlipped ? r.maxY + 4 : r.minY - 4)
        guard viewport.insetBy(dx: -30, dy: -30).contains(corner) else { quickActions.isHidden = true; return }
        quickActionsLeading?.constant = min(corner.x, root.bounds.width - 30)
        quickActionsTop?.constant = root.isFlipped ? corner.y : root.bounds.height - corner.y
        quickActions.isHidden = false
    }

    func quickActionsMenu() -> NSMenu {
        let m = NSMenu()
        let sel = clampedSelection
        let chartTitle = sel.rows.count == 1 ? L("Chart of Row %d", sel.start.row + 1)
            : sel.cols.count == 1 ? L("Chart of Column %@", CellRef.columnName(sel.start.col)) : L("Chart of Selection")
        let chart = m.addItem(withTitle: chartTitle, action: #selector(insertChartAction(_:)), keyEquivalent: "")
        chart.tag = 0
        chart.target = self
        let cf = NSMenuItem(title: L("Conditional Formatting"), action: nil, keyEquivalent: "")
        cf.submenu = commandMenu(Cmd.conditionalRules + [Cmd.colorScale, Cmd.dataBars])
        m.addItem(cf)
        let freeze = m.addItem(withTitle: L("Freeze Row %d", 1), action: #selector(freezeTopRowAction(_:)), keyEquivalent: "")
        freeze.target = self
        m.addItem(.separator())
        let sum = m.addItem(withTitle: L("AutoSum"), action: #selector(autoSumAction(_:)), keyEquivalent: "")
        sum.target = self
        return m
    }

    /// "Currency · 2 decimals" for the active cell's number format, on the right of the formula bar.
    func numberFormatSummary(_ code: String) -> String {
        if code == "General" { return "" }
        let name = Self.numberFormats.first { $0.code == code }?.title
            ?? (code.contains("%") ? L("Percent") : code.contains("\"") || code.contains("[$") ? L("Currency") : L("Custom"))
        let section = String(code.split(separator: ";").first ?? Substring(code))
        guard !code.contains("y"), !code.contains("h"), code != "@" else { return name }
        let decimals = section.firstIndex(of: ".").map { section[section.index(after: $0)...].prefix { $0 == "0" || $0 == "#" }.count } ?? 0
        return decimals == 1 ? L("%@ · 1 decimal", name) : L("%@ · %d decimals", name, decimals)
    }
}
