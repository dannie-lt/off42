import AppKit
import Shared

/// XLS42 inspector (approved 2026-12-08, canvas page "XLS42"): tabs Cell | Text | Sheet on the right of the grid.
/// It replaces the Format Cells window: every control applies at once to the selection as one ⌘Z step.
/// Cell — number format, alignment, fill, borders, conditional formatting, data validation; Text — font, size, style,
/// colour; Sheet — print area, orientation, repeated header rows, gridlines, tab colour.
final class CellInspector: NSView {
    enum Page: Int { case cell, text, sheet }
    static let width: CGFloat = 272

    weak var controller: SheetWindowController?
    let tabs = InspectorTabs([L("Cell"), L("Text"), L("Sheet")])
    private let cellPane = NSStackView(), textPane = NSStackView(), sheetPane = NSStackView()
    private var syncing = false

    // Cell
    let category = NSPopUpButton(frame: .zero, pullsDown: false)
    let decimals = NSTextField(string: "0")
    let decimalsStepper = NSStepper()
    let thousands = NSButton(checkboxWithTitle: L("Thousands separator"), target: nil, action: nil)
    let negatives = NSPopUpButton(frame: .zero, pullsDown: false)
    let code = NSTextField(string: "")
    let hAlign = NSSegmentedControl()
    let vAlign = NSSegmentedControl()
    let wrap = NSButton(checkboxWithTitle: L("Wrap text"), target: nil, action: nil)
    private(set) var swatches: [SwatchButton] = []
    let moreFill = ColorButton(symbol: "paintbrush.pointed", toolTip: L("Other colour"), color: nil)
    let borders = NSSegmentedControl()
    let borderLine = NSPopUpButton(frame: .zero, pullsDown: false)
    let conditionalSummary = NSTextField(labelWithString: "")
    let validationSummary = NSTextField(labelWithString: "")
    // Text
    let font = NSPopUpButton(frame: .zero, pullsDown: false)
    let size = SizeStepper(toolTip: L("Font size"))
    let styleButtons = NSSegmentedControl()
    let textColor = ColorButton(symbol: "textformat", toolTip: L("Text colour"), color: .black)
    // Sheet
    let printArea = NSTextField(labelWithString: "")
    let orientation = NSSegmentedControl()
    let fitWidth = NSButton(checkboxWithTitle: L("Fit all columns to page width"), target: nil, action: nil)
    let repeatRows = NSButton(checkboxWithTitle: L("Repeat frozen rows on every page"), target: nil, action: nil)
    let gridlines = NSButton(checkboxWithTitle: L("Show gridlines"), target: nil, action: nil)
    let tabColor = ColorButton(symbol: "circle.fill", toolTip: L("Tab colour"), color: nil)

    static let fills: [NSColor?] = [nil, NSColor.hex(0xFDE2E1), NSColor.hex(0xFFF1C2), NSColor.hex(0xDFF3E4),
                                    NSColor.hex(0xDBE8FD), NSColor.hex(0xECE3FD), NSColor.hex(0xECECF0)]

    init(controller: SheetWindowController) {
        self.controller = controller
        super.init(frame: NSRect(x: 0, y: 0, width: Self.width, height: 600))
        identifier = NSUserInterfaceItemIdentifier("XLS42.inspector")
        let below = tabs.pin(in: self)
        tabs.onChange = { [weak self] i in
            self?.show(Page(rawValue: i) ?? .cell)
            UserDefaults.standard.set(i, forKey: "xls.inspectorTab")
        }
        for pane in [cellPane, textPane, sheetPane] {
            pane.orientation = .vertical
            pane.alignment = .leading
            pane.spacing = 8
            pane.translatesAutoresizingMaskIntoConstraints = false
            addSubview(pane)
            NSLayoutConstraint.activate([
                pane.topAnchor.constraint(equalTo: below, constant: 14),
                pane.leadingAnchor.constraint(equalTo: leadingAnchor, constant: Inspector42.inset),
                pane.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -Inspector42.inset),
            ])
        }
        buildCell()
        buildText()
        buildSheet()
        show(Page(rawValue: UserDefaults.standard.integer(forKey: "xls.inspectorTab")) ?? .cell)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirtyRect: NSRect) {
        NSColor.windowBackgroundColor.setFill()
        bounds.fill()
        NSColor.separatorColor.setFill()
        NSRect(x: 0, y: 0, width: 1, height: bounds.height).fill()
    }

    var page: Page { Page(rawValue: tabs.selectedSegment) ?? .cell }

    func show(_ page: Page) {
        tabs.selectedSegment = page.rawValue
        cellPane.isHidden = page != .cell
        textPane.isHidden = page != .text
        sheetPane.isHidden = page != .sheet
        sync()
    }

    // MARK: Layout helpers

    private func row(_ label: String, _ control: NSView) -> NSView {
        // Apple system: the label above its field (2026-12-19).
        let l = NSTextField(labelWithString: label)
        l.font = .systemFont(ofSize: 11.5)
        l.textColor = .secondaryLabelColor
        let stack = NSStackView(views: [l, control])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 4
        stack.translatesAutoresizingMaskIntoConstraints = false
        stack.widthAnchor.constraint(equalToConstant: Self.width - Inspector42.inset * 2).isActive = true
        return stack
    }

    private func section(_ pane: NSStackView, _ title: String, _ views: [NSView], first: Bool = false) {
        if !first { pane.setCustomSpacing(16, after: pane.arrangedSubviews.last ?? pane) }
        // Apple system: sentence-case section titles, not small capitals (2026-12-19).
        let header = NSTextField(labelWithString: title)
        header.font = .systemFont(ofSize: 13, weight: .semibold)
        header.textColor = .labelColor
        header.setAccessibilityRole(.staticText)
        pane.addArrangedSubview(header)
        views.forEach(pane.addArrangedSubview)
    }

    private func wire(_ control: NSControl, _ action: Selector) {
        control.target = self
        control.action = action
    }

    private func symbols(_ control: NSSegmentedControl, _ items: [(String, String)]) {
        control.segmentCount = items.count
        control.trackingMode = .selectOne
        for (i, item) in items.enumerated() {
            control.setImage(NSImage.suite(item.0, item.1), forSegment: i)
            control.setToolTip(item.1, forSegment: i)
            control.setWidth(30, forSegment: i)
        }
    }

    private func link(_ title: String, _ action: Selector) -> NSButton {
        let b = NSButton(title: title, target: self, action: action)
        b.isBordered = false
        b.contentTintColor = .controlAccentColor
        b.font = .systemFont(ofSize: 12)
        return b
    }

    private func titledRow(_ title: String, summary: NSTextField, action: Selector) -> NSView {
        let l = NSTextField(labelWithString: title)
        l.font = .systemFont(ofSize: 12, weight: .semibold)
        summary.font = .systemFont(ofSize: 11)
        summary.textColor = .secondaryLabelColor
        let left = NSStackView(views: [l, summary])
        left.orientation = .vertical
        left.alignment = .leading
        left.spacing = 1
        let stack = NSStackView(views: [left, NSView(), link(L("Add"), action)])
        stack.translatesAutoresizingMaskIntoConstraints = false
        stack.widthAnchor.constraint(equalToConstant: Self.width - Inspector42.inset * 2).isActive = true
        return stack
    }

    // MARK: Cell

    private func buildCell() {
        category.addItems(withTitles: SheetWindowController.numberCategories.map(\.title))
        category.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.format")
        wire(category, #selector(categoryChanged))
        decimals.alignment = .center
        decimals.widthAnchor.constraint(equalToConstant: 36).isActive = true
        decimals.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.decimals")
        wire(decimals, #selector(numberOptionsChanged))
        decimalsStepper.minValue = 0
        decimalsStepper.maxValue = 10
        decimalsStepper.valueWraps = false
        wire(decimalsStepper, #selector(stepperChanged))
        wire(thousands, #selector(numberOptionsChanged))
        thousands.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.thousands")
        negatives.addItems(withTitles: ["−1 234", L("−1 234 in red"), "(1 234)"])
        wire(negatives, #selector(numberOptionsChanged))
        code.font = .monospacedSystemFont(ofSize: 11, weight: .regular)
        code.placeholderString = L("Format code")
        code.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.code")
        wire(code, #selector(codeChanged))
        section(cellPane, L("Number"), [row(L("Format"), category),
                                        row(L("Decimal places"), NSStackView(views: [decimals, decimalsStepper])),
                                        thousands, row(L("Negative numbers"), negatives), row(L("Code"), code)], first: true)
        code.widthAnchor.constraint(equalToConstant: 150).isActive = true

        symbols(hAlign, [("text.alignleft", L("Align Left")), ("text.aligncenter", L("Align Centre")),
                         ("text.alignright", L("Align Right")), ("text.justify", L("Justified"))])
        hAlign.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.hAlign")
        wire(hAlign, #selector(hAlignChanged))
        symbols(vAlign, [("arrow.up.to.line", L("Top")), ("arrow.up.and.down", L("Middle")), ("arrow.down.to.line", L("Bottom"))])
        vAlign.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.vAlign")
        wire(vAlign, #selector(vAlignChanged))
        wire(wrap, #selector(wrapChanged))
        wrap.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.wrap")
        section(cellPane, L("Alignment"), [NSStackView(views: [hAlign, vAlign]), wrap])

        swatches = Self.fills.enumerated().map { i, color in
            let b = SwatchButton(color: color, toolTip: color == nil ? L("No Fill") : L("Fill colour"))
            b.tag = i
            b.target = self
            b.action = #selector(swatchClicked(_:))
            return b
        }
        moreFill.target = self
        moreFill.action = #selector(moreFillChanged)
        let swatchRow = NSStackView(views: swatches + [moreFill])
        swatchRow.spacing = 6
        section(cellPane, L("Fill"), [swatchRow])

        symbols(borders, [("square.dashed", L("No Borders")), ("square", L("Outside Borders")),
                          ("square.bottomhalf.filled", L("Bottom Border")), ("square.tophalf.filled", L("Top Border")),
                          ("square.lefthalf.filled", L("Left Border")), ("squareshape.split.3x3", L("All Borders"))])
        borders.trackingMode = .momentary
        borders.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.borders")
        wire(borders, #selector(bordersClicked))
        borderLine.addItems(withTitles: [L("Thin"), L("Medium"), L("Thick"), L("Dashed"), L("Dotted"), L("Double")])
        section(cellPane, L("Border"), [borders, row(L("Line"), borderLine)])

        cellPane.setCustomSpacing(16, after: cellPane.arrangedSubviews.last!)
        cellPane.addArrangedSubview(titledRow(L("Conditional Formatting"), summary: conditionalSummary, action: #selector(addConditional(_:))))
        cellPane.addArrangedSubview(titledRow(L("Data Validation"), summary: validationSummary, action: #selector(addValidation)))
    }

    static let lineStyles = ["thin", "medium", "thick", "dashed", "dotted", "double"]

    // MARK: Text

    private func buildText() {
        font.identifier = NSUserInterfaceItemIdentifier("XLS42.inspector.font")
        wire(font, #selector(fontChanged))
        font.widthAnchor.constraint(equalToConstant: 170).isActive = true
        size.target = self
        size.action = #selector(sizeChanged)
        symbols(styleButtons, [("bold", L("Bold")), ("italic", L("Italic")), ("underline", L("Underline")), ("strikethrough", L("Strikethrough"))])
        styleButtons.trackingMode = .selectAny
        wire(styleButtons, #selector(styleChanged))
        textColor.target = self
        textColor.action = #selector(textColorChanged)
        section(textPane, L("Font"), [row(L("Font"), font), row(L("Size"), size), row(L("Style"), styleButtons), row(L("Colour"), textColor)], first: true)
    }

    // MARK: Sheet

    private func buildSheet() {
        printArea.font = .systemFont(ofSize: 12)
        let printButtons = NSStackView(views: [link(L("Set to Selection"), #selector(setPrintArea)), link(L("Clear"), #selector(clearPrintArea))])
        symbols(orientation, [("rectangle.portrait", L("Portrait")), ("rectangle", L("Landscape"))])
        wire(orientation, #selector(printOptionsChanged))
        wire(fitWidth, #selector(printOptionsChanged))
        wire(repeatRows, #selector(printOptionsChanged))
        section(sheetPane, L("Printing"), [row(L("Print area"), printArea), printButtons, row(L("Orientation"), orientation), fitWidth, repeatRows], first: true)
        wire(gridlines, #selector(gridlinesChanged))
        tabColor.target = self
        tabColor.action = #selector(tabColorChanged)
        section(sheetPane, L("Sheet"), [gridlines, row(L("Tab colour"), tabColor)])
    }

    // MARK: Sync

    /// Shows the active cell's formatting (and the sheet's settings).
    func sync() {
        guard let c = controller, !isHidden else { return }
        syncing = true
        defer { syncing = false }
        let style = c.sheet[c.grid.active].style
        switch page {
        case .cell:
            let categories = SheetWindowController.numberCategories
            let current = categories.firstIndex { $0.codes.contains(style.numberFormat) }
                ?? (style.numberFormat == "General" ? 0 : categories.count - 1)
            category.selectItem(at: current)
            code.stringValue = style.numberFormat
            let first = NumberFormat.strip(NumberFormat.splitSections(style.numberFormat).first ?? "")
            let mantissa = first.uppercased().components(separatedBy: "E")[0]
            let places = mantissa.split(separator: ".", omittingEmptySubsequences: false).dropFirst().first?.prefix { "0#?".contains($0) }.count ?? 0
            decimals.integerValue = min(10, places)
            decimalsStepper.integerValue = decimals.integerValue
            thousands.state = first.contains("#,##") ? .on : .off
            let lower = style.numberFormat.lowercased()
            negatives.selectItem(at: lower.contains("[red]") ? 1 : lower.contains(";(") ? 2 : 0)
            let numeric = [1, 2, 3, 6].contains(current)
            [decimals, decimalsStepper, negatives].forEach { $0.isEnabled = numeric }
            thousands.isEnabled = current == 1 || current == 3
            hAlign.selectedSegment = ["left": 0, "center": 1, "right": 2, "justify": 3][style.hAlign ?? ""] ?? -1
            vAlign.selectedSegment = ["top": 0, "center": 1, "bottom": 2][style.vAlign] ?? 2
            wrap.state = style.wrap ? .on : .off
            for b in swatches { b.selected = Self.same(Self.fills[b.tag], style.fill) }
            moreFill.color = swatches.contains(where: \.selected) ? nil : style.fill
            if let b = style.bottom ?? style.top ?? style.left ?? style.right, let i = Self.lineStyles.firstIndex(of: b.style) { borderLine.selectItem(at: i) }
            let rules = c.sheet.conditionalFormats.filter { $0.range.contains(c.grid.active) }.count
            conditionalSummary.stringValue = rules == 0 ? L("No rules") : L("Rules: %d", rules)
            validationSummary.stringValue = c.sheet.validation(at: c.grid.active) == nil ? L("Any value") : L("Restricted")
        case .text:
            FontList.select(font, family: style.fontName ?? "Calibri", prefix: "xls")
            size.value = style.fontSize
            for (i, on) in [style.bold, style.italic, style.underline, style.strike].enumerated() { styleButtons.setSelected(on, forSegment: i) }
            textColor.color = style.textColor ?? .black
        case .sheet:
            printArea.stringValue = c.sheet.printArea?.a1 ?? L("Whole sheet")
            let options = SheetExport.Options.saved
            orientation.selectedSegment = options.orientation == .landscape ? 1 : options.orientation == .portrait ? 0 : -1
            fitWidth.state = options.fitWidth ? .on : .off
            repeatRows.state = options.repeatTitles ? .on : .off
            gridlines.state = c.sheet.showGridlines ? .on : .off
            tabColor.color = c.sheet.tabColor
        }
    }

    static func same(_ a: NSColor?, _ b: NSColor?) -> Bool {
        guard let a = a?.usingColorSpace(.sRGB), let b = b?.usingColorSpace(.sRGB) else { return a == nil && b == nil }
        return abs(a.redComponent - b.redComponent) < 0.01 && abs(a.greenComponent - b.greenComponent) < 0.01
            && abs(a.blueComponent - b.blueComponent) < 0.01
    }

    // MARK: Actions (each one undo step)

    private func apply(_ edit: (inout FormatCellsState) -> Void) {
        guard !syncing, let c = controller else { return }
        c.applyInspector(edit)
        sync()
    }

    @objc private func categoryChanged() {
        let codes = SheetWindowController.numberCategories[category.indexOfSelectedItem].codes
        guard let first = codes.first else { window?.makeFirstResponder(code); return }   // Custom: type a code
        apply { $0.numberFormat = first }
    }

    @objc private func stepperChanged() {
        decimals.integerValue = decimalsStepper.integerValue
        numberOptionsChanged()
    }

    @objc private func numberOptionsChanged() {
        let places = max(0, min(10, decimals.integerValue))
        decimalsStepper.integerValue = places
        let cat = category.indexOfSelectedItem
        guard var base = SheetWindowController.numberCode(category: cat, decimals: places, thousands: thousands.state == .on, redNegative: false) else { return }
        if cat == 3, thousands.state == .off { base = base.replacingOccurrences(of: "#,##0", with: "0") }
        let formatCode: String
        switch negatives.indexOfSelectedItem {
        case 1: formatCode = base + ";[Red]-" + base
        case 2: formatCode = base + ";(" + base + ")"
        default: formatCode = base
        }
        apply { $0.numberFormat = formatCode }
    }

    @objc private func codeChanged() {
        let text = code.stringValue.trimmingCharacters(in: .whitespaces)
        apply { $0.numberFormat = text.isEmpty ? "General" : text }
    }

    @objc private func hAlignChanged() {
        let values = ["left", "center", "right", "justify"]
        let i = hAlign.selectedSegment
        apply { $0.hAlign = i >= 0 && i < values.count ? values[i] : nil }
    }

    @objc private func vAlignChanged() {
        let values = ["top", "center", "bottom"]
        let i = max(0, vAlign.selectedSegment)
        apply { $0.vAlign = values[min(i, 2)] }
    }

    @objc private func wrapChanged() { let on = wrap.state == .on; apply { $0.wrap = on } }

    @objc private func swatchClicked(_ sender: SwatchButton) {
        let color = Self.fills[sender.tag]
        apply { $0.fill = color }
    }

    @objc private func moreFillChanged() { let color = moreFill.color; apply { $0.fill = color } }

    @objc private func bordersClicked() {
        let i = borders.selectedSegment
        let style = Self.lineStyles[max(0, borderLine.indexOfSelectedItem)]
        apply { s in
            s.borderStyle = style
            s.borderEdits = Set(0..<6)
            switch i {
            case 0: (s.left, s.right, s.top, s.bottom, s.innerH, s.innerV) = (false, false, false, false, false, false)
            case 1: (s.left, s.right, s.top, s.bottom) = (true, true, true, true); s.borderEdits = Set(0..<4)
            case 2: s.bottom = true; s.borderEdits = [3]
            case 3: s.top = true; s.borderEdits = [2]
            case 4: s.left = true; s.borderEdits = [0]
            default: (s.left, s.right, s.top, s.bottom, s.innerH, s.innerV) = (true, true, true, true, true, true)
            }
        }
    }

    @objc private func addConditional(_ sender: NSButton) {
        let menu = NSMenu()
        for command in Cmd.conditionalRules + [Cmd.colorScale, Cmd.dataBars, Cmd.clearRules] {
            let item = NSMenuItem(title: command.title, action: command.action, keyEquivalent: "")
            item.tag = command.tag
            item.target = controller
            menu.addItem(item)
            if command.action == Cmd.dataBars.action { menu.addItem(.separator()) }
        }
        menu.popUp(positioning: nil, at: NSPoint(x: 0, y: sender.bounds.height + 4), in: sender)
        sync()
    }

    @objc private func addValidation() { controller?.validationAction(nil); sync() }

    @objc private func fontChanged() {
        guard let name = FontList.selection(of: font) else { return }
        FontList.noteUsed(name, prefix: "xls")
        FontList.fill(font, selected: name, prefix: "xls")
        apply { $0.fontName = name }
    }

    @objc private func sizeChanged() { let v = size.value; apply { $0.fontSize = v }; controller?.autofitSelectionRows() }

    @objc private func styleChanged() {
        let b = styleButtons.isSelected(forSegment: 0), i = styleButtons.isSelected(forSegment: 1)
        let u = styleButtons.isSelected(forSegment: 2), x = styleButtons.isSelected(forSegment: 3)
        apply { s in s.bold = b; s.italic = i; s.underline = u; if !u { s.doubleUnderline = false }; s.strike = x }
    }

    @objc private func textColorChanged() { let color = textColor.color; apply { $0.textColor = color } }

    @objc private func setPrintArea() { controller?.setPrintAreaAction(nil); sync() }
    @objc private func clearPrintArea() { controller?.clearPrintAreaAction(nil); sync() }

    @objc private func printOptionsChanged() {
        guard !syncing else { return }
        let options = SheetExport.Options.saved
        if orientation.selectedSegment >= 0 { options.orientation = orientation.selectedSegment == 1 ? .landscape : .portrait }
        options.fitWidth = fitWidth.state == .on
        options.repeatTitles = repeatRows.state == .on
        options.save()
        controller?.refreshPageLayout()
        sync()
    }

    @objc private func gridlinesChanged() {
        guard !syncing, let c = controller else { return }
        if c.sheet.showGridlines != (gridlines.state == .on) { c.toggleGridlines(nil) }
        sync()
    }

    @objc private func tabColorChanged() {
        guard let c = controller else { return }
        c.setTabColor(tabColor.color)
        sync()
    }
}

private extension NSColor {
    static func hex(_ v: Int) -> NSColor {
        NSColor(srgbRed: CGFloat((v >> 16) & 0xFF) / 255, green: CGFloat((v >> 8) & 0xFF) / 255, blue: CGFloat(v & 0xFF) / 255, alpha: 1)
    }
}

/// A round fill swatch (the first one, "No Fill", is crossed out).
final class SwatchButton: NSButton {
    let swatch: NSColor?
    var selected = false { didSet { needsDisplay = true } }

    init(color: NSColor?, toolTip: String) {
        swatch = color
        super.init(frame: NSRect(x: 0, y: 0, width: 22, height: 22))
        title = ""
        isBordered = false
        self.toolTip = toolTip
        setAccessibilityLabel(toolTip)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 22).isActive = true
        heightAnchor.constraint(equalToConstant: 22).isActive = true
    }

    required init?(coder: NSCoder) { fatalError() }

    override func draw(_ dirtyRect: NSRect) {
        let r = bounds.insetBy(dx: selected ? 3 : 1, dy: selected ? 3 : 1)
        let circle = NSBezierPath(ovalIn: r)
        if let swatch {
            swatch.setFill()
            circle.fill()
            NSColor.black.withAlphaComponent(0.08).setStroke()
            circle.lineWidth = 1
            circle.stroke()
        } else {
            NSColor.white.setFill()
            circle.fill()
            NSColor.separatorColor.setStroke()
            circle.stroke()
            let slash = NSBezierPath()
            slash.move(to: NSPoint(x: r.minX + 3, y: r.maxY - 3))
            slash.line(to: NSPoint(x: r.maxX - 3, y: r.minY + 3))
            NSColor.systemRed.setStroke()
            slash.lineWidth = 1.2
            slash.stroke()
        }
        if selected {
            let ring = NSBezierPath(ovalIn: bounds.insetBy(dx: 0.75, dy: 0.75))
            NSColor.controlAccentColor.setStroke()
            ring.lineWidth = 1.5
            ring.stroke()
        }
    }
}

extension SheetWindowController {
    /// Applies one inspector change to the selection (one undo step), like the former Format Cells window.
    func applyInspector(_ edit: (inout FormatCellsState) -> Void) {
        guard grid.commitEdit(move: nil) else { return }
        let range = clampedSelection
        var initial = FormatCellsState(sheet[grid.active].style)
        let states = Self.borderStates(in: sheet, range: range)
        initial.left = states[0] == .on; initial.right = states[1] == .on
        initial.top = states[2] == .on; initial.bottom = states[3] == .on
        initial.innerH = states[4] == .on; initial.innerV = states[5] == .on
        var state = initial
        edit(&state)
        applyFormatCells(state, from: initial, range: range)
    }

    func autofitSelectionRows() { autofitRowsPublic(clampedSelection.rows) }

    /// Tab colour of the open sheet (one undo step).
    func setTabColor(_ color: NSColor?) {
        guard let doc, guardStructure() else { return }
        let i = sheetIndex
        doc.change(L("Tab Colour"), recalc: false) { $0.sheets[i].tabColor = color }
        workbookDidChange()
    }
}
