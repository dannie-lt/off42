import AppKit
import Shared
import PDFKit

// Polish pass (2026-12-19, canvas PDF42.dc.html markers 5–6): the list of markups in the inspector with a jump to
// each one, numbered note markers in the page margin that match the list, and a rounded-rect tab switch for the
// sidebar and the inspector (no capsule segmented controls in side panels).

/// A plain tab switch for side panels (Apple system shapes): rounded rectangles of `Stage42.buttonRadius`, 13 pt text,
/// the chosen tab filled with a tint of the accent colour. Every tab keeps its full name as tooltip and VoiceOver label.
final class PanelTabSwitch: NSView {
    var onChange: ((Int) -> Void)?
    private(set) var buttons: [PanelTabButton] = []
    private let stack = NSStackView()

    var selectedIndex: Int = 0 { didSet { showSelection() } }

    private func showSelection() {
        for (i, b) in buttons.enumerated() { b.isChosen = i == selectedIndex }
    }

    /// `symbols` (optional, one per tab) are shown instead of the names when the panel is too narrow for them.
    init(labels: [String], symbols: [String] = [], identifier id: String) {
        super.init(frame: .zero)
        identifier = NSUserInterfaceItemIdentifier(id)
        setAccessibilityElement(true)
        setAccessibilityRole(.tabGroup)
        stack.orientation = .horizontal
        stack.spacing = 2
        stack.distribution = .fillProportionally
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        for (i, label) in labels.enumerated() {
            let b = PanelTabButton(title: label)
            if symbols.indices.contains(i) { b.symbol = NSImage.suite(symbols[i], label, pointSize: 13) }
            b.tag = i
            b.target = self
            b.action = #selector(clicked(_:))
            b.identifier = NSUserInterfaceItemIdentifier("\(id).\(i)")
            buttons.append(b)
            stack.addArrangedSubview(b)
        }
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor), stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor), stack.bottomAnchor.constraint(equalTo: bottomAnchor),
            heightAnchor.constraint(equalToConstant: 28),
        ])
        showSelection()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    @objc private func clicked(_ sender: PanelTabButton) {
        selectedIndex = sender.tag
        onChange?(sender.tag)
    }
}

final class PanelTabButton: NSButton {
    var symbol: NSImage?
    var isChosen = false {
        didSet {
            needsDisplay = true
            setAccessibilityValue(isChosen ? 1 : 0)
        }
    }

    init(title: String) {
        super.init(frame: .zero)
        self.title = title
        toolTip = title
        isBordered = false
        setButtonType(.momentaryChange)
        font = .systemFont(ofSize: 13)
        lineBreakMode = .byTruncatingTail
        setAccessibilityRole(.radioButton)
        setAccessibilityLabel(title)
        translatesAutoresizingMaskIntoConstraints = false
        setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var intrinsicContentSize: NSSize {
        let size = (title as NSString).size(withAttributes: [.font: NSFont.systemFont(ofSize: 13)])
        return NSSize(width: ceil(size.width) + 14, height: 28)
    }

    override func draw(_ dirtyRect: NSRect) {
        let rect = bounds.insetBy(dx: 0.5, dy: 1)
        if isChosen {
            let path = NSBezierPath(roundedRect: rect, xRadius: Stage42.buttonRadius - 2, yRadius: Stage42.buttonRadius - 2)
            NSColor.controlAccentColor.withAlphaComponent(0.16).setFill()
            path.fill()
        }
        let colour: NSColor = isChosen ? .controlAccentColor : (isHighlighted ? .labelColor : .secondaryLabelColor)
        let style = NSMutableParagraphStyle()
        style.alignment = .center
        style.lineBreakMode = .byTruncatingTail
        let attributes: [NSAttributedString.Key: Any] = [
            .font: NSFont.systemFont(ofSize: 13), .foregroundColor: colour, .paragraphStyle: style,
        ]
        let text = NSAttributedString(string: title, attributes: attributes)
        if let symbol, text.size().width > rect.width - 4 {
            // Too narrow for the name: the tab's icon, tinted like the text (the name stays in the tooltip).
            let size = symbol.size
            let tinted = NSImage(size: size, flipped: false) { r in
                symbol.draw(in: r)
                colour.set()
                r.fill(using: .sourceAtop)
                return true
            }
            tinted.draw(in: NSRect(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2, width: size.width, height: size.height))
            return
        }
        let height = text.size().height
        text.draw(with: NSRect(x: rect.minX + 2, y: rect.midY - height / 2, width: rect.width - 4, height: height),
                  options: [.usesLineFragmentOrigin, .truncatesLastVisibleLine])
    }
}

/// The inspector: Markups (the list of every markup with a jump to it) and Redact (Find and Redact).
final class InspectorPane: NSViewController {
    enum Tab: Int { case markups, redact }
    weak var editor: EditorWindowController?
    let markups = MarkupListViewController()
    let redact: RedactInspector
    let tabs = PanelTabSwitch(labels: [L("Markups"), L("Redact")], identifier: "PDF42.inspector.tabs")

    init(redact: RedactInspector) {
        self.redact = redact
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    var tab: Tab = .markups {
        didSet {
            _ = view
            tabs.selectedIndex = tab.rawValue
            markups.view.isHidden = tab != .markups
            redact.view.isHidden = tab != .redact
            if tab == .markups { markups.reload() }
            if oldValue != tab { tab == .redact ? redact.find() : redact.clearMarks() }
            editor?.refreshMarginNumbers()
        }
    }

    override func loadView() {
        let root = NSView()
        addChild(markups)
        addChild(redact)
        tabs.translatesAutoresizingMaskIntoConstraints = false
        tabs.onChange = { [weak self] i in self?.tab = Tab(rawValue: i) ?? .markups }
        root.addSubview(tabs)
        for v in [markups.view, redact.view] {
            v.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(v)
            NSLayoutConstraint.activate([
                v.topAnchor.constraint(equalTo: tabs.bottomAnchor, constant: 4),
                v.leadingAnchor.constraint(equalTo: root.leadingAnchor),
                v.trailingAnchor.constraint(equalTo: root.trailingAnchor),
                v.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            ])
        }
        NSLayoutConstraint.activate([
            tabs.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor, constant: Inspector42.top),
            tabs.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: Inspector42.inset),
            tabs.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -Inspector42.inset),
            root.widthAnchor.constraint(greaterThanOrEqualToConstant: 240),
        ])
        view = root
        redact.view.isHidden = true
    }
}

/// One row of the markup list: its number (as on the page margin), page, kind and author, then its text.
struct MarkupEntry {
    let number: Int
    let annotation: PDFAnnotation
    let page: PDFPage
    let pageIndex: Int

    var kind: String {
        let a = annotation
        if a is RedactOverlay { return L("Redact") }
        if a.isKind(.highlight) { return L("Highlight") }
        if a.isKind(.underline) { return L("Underline") }
        if a.isKind(.strikeOut) { return L("Strikethrough") }
        if a.isKind(.ink) { return L("Pencil") }
        if a.isWhiteout { return L("Whiteout") }
        if a.isKind(.square) { return L("Rectangle") }
        if a.isKind(.circle) { return L("Oval") }
        if a.isKind(.freeText) { return L("Text Box") }
        if a.isKind(.text) { return L("Note") }
        if a.isKind(.stamp) { return L("Signature or Stamp") }
        return a.type ?? ""
    }

    /// The note or the marked words.
    var text: String {
        if let contents = annotation.contents?.trimmingCharacters(in: .whitespacesAndNewlines), !contents.isEmpty { return contents }
        if annotation.isMarkup {
            let words = page.selection(for: annotation.bounds.insetBy(dx: 0.5, dy: annotation.bounds.height * 0.25))?.string ?? ""
            return words.trimmingCharacters(in: .whitespacesAndNewlines).replacingOccurrences(of: "\n", with: " ")
        }
        return ""
    }

    /// Notes and commented markups get a number in the margin.
    var hasMarginNumber: Bool {
        annotation.isKind(.text) || (annotation.contents?.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty == false && !annotation.isKind(.freeText))
    }

    var heading: String {
        var parts = [L("p. %d", pageIndex + 1), kind]
        if let author = annotation.userName, !author.isEmpty { parts.append(author) }
        return parts.joined(separator: " · ")
    }
}

extension EditorWindowController {
    var inspectorPane: InspectorPane? { inspectorItem?.viewController as? InspectorPane }

    /// Every markup with its list number, in page order and, on a page, from the top down.
    var markupEntries: [MarkupEntry] {
        guard let pdf else { return [] }
        var number = 0
        return markups.sorted { a, b in
            let ia = pdf.index(for: a.1), ib = pdf.index(for: b.1)
            if ia != ib { return ia < ib }
            if abs(a.0.bounds.maxY - b.0.bounds.maxY) > 0.5 { return a.0.bounds.maxY > b.0.bounds.maxY }
            return a.0.bounds.minX < b.0.bounds.minX
        }.map { annotation, page in
            number += 1
            return MarkupEntry(number: number, annotation: annotation, page: page, pageIndex: pdf.index(for: page))
        }
    }

    /// Markups changed: the list and the margin numbers follow (coalesced to one update per run-loop pass).
    func markupsChanged() {
        guard !markupRefreshPending else { return }
        markupRefreshPending = true
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.markupRefreshPending = false
            if self.inspectorPane?.tab == .markups, self.inspectorItem?.isCollapsed == false { self.inspectorPane?.markups.reload() }
            self.refreshMarginNumbers()
        }
    }

    /// The margin numbers show in Markup mode and while the markup list is open.
    var showsMarginNumbers: Bool {
        mode == .markup || (inspectorItem?.isCollapsed == false && inspectorPane?.tab == .markups)
    }

    func refreshMarginNumbers() {
        pdfView.refreshNoteNumbers(showsMarginNumbers ? markupEntries.filter(\.hasMarginNumber) : [])
    }

    /// Jumps to a markup and selects it.
    func reveal(_ entry: MarkupEntry) {
        if pageView == .thumbnails { setPageView(.page) }
        pdfView.go(to: entry.annotation.bounds.insetBy(dx: -40, dy: -60), on: entry.page)
        if !entry.annotation.isSystemHandled { pdfView.selectAnnotation(entry.annotation, on: entry.page) }
    }

    /// View › Markup List: opens the inspector on the list.
    @objc func showMarkupListAction(_ sender: Any?) {
        guard let item = inspectorItem else { return }
        inspectorPane?.tab = .markups
        if item.isCollapsed {
            item.isCollapsed = false
            UserDefaults.standard.set(true, forKey: "pdf.inspector")
        }
        markupsChanged()
    }
}

/// The list of markups (inspector, Markups tab). A click goes to the markup on its page; Delete removes it (Undo
/// puts it back).
final class MarkupListViewController: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    weak var editor: EditorWindowController?
    private(set) var entries: [MarkupEntry] = []
    let table = MarkupTableView()
    private let header = Inspector42.header(L("Markups"))
    private let empty = NSTextField(wrappingLabelWithString: L("No markups yet. In Markup mode, select text to highlight it or add a note."))
    private let deleteButton = NSButton(title: L("Delete"), target: nil, action: nil)

    override func loadView() {
        let root = NSView()
        let column = NSTableColumn(identifier: .init("markup"))
        table.addTableColumn(column)
        table.headerView = nil
        table.style = .plain
        table.usesAutomaticRowHeights = true
        table.backgroundColor = .clear
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.action = #selector(rowClicked)
        table.list = self
        table.identifier = NSUserInterfaceItemIdentifier("PDF42.markups.list")
        table.setAccessibilityLabel(L("Markups"))
        let menu = NSMenu()
        menu.addItem(NSMenuItem(title: L("Show on Page"), action: #selector(showClicked), keyEquivalent: ""))
        menu.addItem(NSMenuItem(title: L("Delete Annotation"), action: #selector(deleteClicked), keyEquivalent: ""))
        menu.items.forEach { $0.target = self }
        table.menu = menu
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        scroll.borderType = .noBorder
        empty.textColor = .secondaryLabelColor
        empty.font = .systemFont(ofSize: 12)
        deleteButton.target = self
        deleteButton.action = #selector(deleteClicked)
        deleteButton.bezelStyle = .push
        deleteButton.identifier = NSUserInterfaceItemIdentifier("PDF42.markups.delete")
        deleteButton.isEnabled = false
        for v in [header, scroll, empty, deleteButton] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(v)
        }
        let inset = Inspector42.inset
        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: root.topAnchor, constant: 12),
            header.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: inset),
            header.trailingAnchor.constraint(lessThanOrEqualTo: root.trailingAnchor, constant: -inset),
            scroll.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 8),
            scroll.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: inset - 6),
            scroll.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset + 6),
            empty.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 10),
            empty.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: inset),
            empty.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset),
            deleteButton.topAnchor.constraint(equalTo: scroll.bottomAnchor, constant: 8),
            deleteButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset),
            deleteButton.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -14),
        ])
        view = root
        reload()
    }

    func reload() {
        guard isViewLoaded else { return }
        let selected = selectedEntry?.annotation
        entries = editor?.markupEntries ?? []
        header.stringValue = entries.isEmpty ? L("Markups") : "\(L("Markups")) · \(entries.count)"
        header.setAccessibilityLabel(header.stringValue)
        empty.isHidden = !entries.isEmpty
        deleteButton.isHidden = entries.isEmpty
        table.reloadData()
        if let selected, let row = entries.firstIndex(where: { $0.annotation === selected }) {
            table.selectRowIndexes([row], byExtendingSelection: false)
        }
        deleteButton.isEnabled = selectedEntry != nil
    }

    var selectedEntry: MarkupEntry? {
        let row = table.clickedRow >= 0 ? table.clickedRow : table.selectedRow
        return entries.indices.contains(row) ? entries[row] : nil
    }

    func numberOfRows(in tableView: NSTableView) -> Int { entries.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let cell = tableView.makeView(withIdentifier: MarkupCell.id, owner: nil) as? MarkupCell ?? MarkupCell()
        cell.show(entries[row])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        deleteButton.isEnabled = selectedEntry != nil
    }

    @objc func rowClicked() {
        guard let entry = selectedEntry else { return }
        editor?.reveal(entry)
        deleteButton.isEnabled = true
    }

    @objc private func showClicked() { rowClicked() }

    @objc func deleteClicked() {
        guard let entry = selectedEntry, let editor else { NSSound.beep(); return }
        editor.remove(entry.annotation, from: entry.page, name: L("Delete Annotation"))
        reload()
    }
}

final class MarkupTableView: NSTableView {
    weak var list: MarkupListViewController?
    override func keyDown(with event: NSEvent) {
        if let scalar = event.charactersIgnoringModifiers?.unicodeScalars.first, scalar.value == 0x7F || Int(scalar.value) == NSDeleteFunctionKey {
            list?.deleteClicked()
            return
        }
        if event.keyCode == 36 { list?.rowClicked(); return }
        super.keyDown(with: event)
    }
}

final class MarkupCell: NSTableCellView {
    static let id = NSUserInterfaceItemIdentifier("PDF42.markupCell")
    private let badge = NoteNumberBadge()
    private let heading = NSTextField(labelWithString: "")
    private let body = NSTextField(wrappingLabelWithString: "")
    private let swatch = NSView()

    init() {
        super.init(frame: .zero)
        identifier = Self.id
        heading.font = .systemFont(ofSize: 11)
        heading.textColor = .secondaryLabelColor
        heading.lineBreakMode = .byTruncatingTail
        body.font = .systemFont(ofSize: 13)
        body.maximumNumberOfLines = 3
        body.lineBreakMode = .byTruncatingTail
        body.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        heading.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        swatch.wantsLayer = true
        swatch.layer?.cornerRadius = 2
        badge.setContentHuggingPriority(.required, for: .horizontal)
        badge.setContentCompressionResistancePriority(.required, for: .horizontal)
        for v in [badge, heading, body, swatch] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            addSubview(v)
        }
        NSLayoutConstraint.activate([
            badge.leadingAnchor.constraint(equalTo: leadingAnchor, constant: 4),
            badge.topAnchor.constraint(equalTo: topAnchor, constant: 7),
            badge.widthAnchor.constraint(equalToConstant: 22),
            badge.heightAnchor.constraint(equalToConstant: 18),
            swatch.leadingAnchor.constraint(equalTo: badge.trailingAnchor, constant: 8),
            swatch.centerYAnchor.constraint(equalTo: heading.centerYAnchor),
            swatch.widthAnchor.constraint(equalToConstant: 8), swatch.heightAnchor.constraint(equalToConstant: 8),
            heading.leadingAnchor.constraint(equalTo: swatch.trailingAnchor, constant: 5),
            heading.trailingAnchor.constraint(lessThanOrEqualTo: trailingAnchor, constant: -4),
            heading.topAnchor.constraint(equalTo: topAnchor, constant: 6),
            body.leadingAnchor.constraint(equalTo: swatch.leadingAnchor),
            body.trailingAnchor.constraint(equalTo: trailingAnchor, constant: -4),
            body.topAnchor.constraint(equalTo: heading.bottomAnchor, constant: 2),
            body.bottomAnchor.constraint(equalTo: bottomAnchor, constant: -7),
        ])
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    func show(_ entry: MarkupEntry) {
        badge.number = entry.number
        heading.stringValue = entry.heading
        let text = entry.text
        body.stringValue = text.isEmpty ? "—" : text
        body.textColor = text.isEmpty ? .tertiaryLabelColor : .labelColor
        let colour = entry.annotation.isKind(.freeText) ? (entry.annotation.fontColor ?? .labelColor) : entry.annotation.color
        swatch.layer?.backgroundColor = colour.withAlphaComponent(1).cgColor
        setAccessibilityLabel("\(entry.number). \(entry.heading). \(text)")
    }
}

/// The number of a markup, as in the list and in the page margin: a small rounded square (tag radius).
final class NoteNumberBadge: NSView {
    var number = 0 { didSet { needsDisplay = true; invalidateIntrinsicContentSize() } }
    override var intrinsicContentSize: NSSize {
        NSSize(width: max(18, Self.text(number).size().width + 8), height: 18)
    }
    static func text(_ number: Int, unit: CGFloat = 1) -> NSAttributedString {
        NSAttributedString(string: "\(number)", attributes: [.font: NSFont.systemFont(ofSize: 11 * unit, weight: .semibold), .foregroundColor: NSColor.white])
    }
    override func draw(_ dirtyRect: NSRect) { Self.draw(number, in: bounds) }

    /// `unit` is one screen point in the drawing's coordinates (page overlays are drawn in page space).
    static func draw(_ number: Int, in rect: CGRect, unit: CGFloat = 1) {
        let path = NSBezierPath(roundedRect: rect, xRadius: 5 * unit, yRadius: 5 * unit)
        NSColor.controlAccentColor.setFill()
        path.fill()
        let text = Self.text(number, unit: unit)
        let size = text.size()
        text.draw(at: NSPoint(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2))
    }
}

/// Note numbers in the page margin, drawn by the page's overlay view (see `EditorPDFView.refreshNoteNumbers`).
final class MarginNumbersView: NSView {
    private weak var page: PDFPage?
    private weak var pdfView: PDFView?
    /// Number and the markup's bounds in page space.
    var numbers: [(Int, CGRect)] = [] { didSet { isHidden = numbers.isEmpty; needsDisplay = true } }

    init(page: PDFPage, pdfView: PDFView) {
        self.page = page
        self.pdfView = pdfView
        super.init(frame: .zero)
        setAccessibilityElement(false)
        isHidden = true
    }

    required init?(coder: NSCoder) { nil }

    override func hitTest(_ point: NSPoint) -> NSView? { nil }

    /// Where each number goes, in page space: in the right margin at the height of its markup, stacked downwards
    /// when two markups share a line.
    static func badgeRects(_ numbers: [(Int, CGRect)], pageBox box: CGRect, side: CGFloat) -> [(Int, CGRect)] {
        var placed: [(Int, CGRect)] = []
        for (n, bounds) in numbers.sorted(by: { $0.1.maxY > $1.1.maxY }) {
            let width = side + (n >= 10 ? side * 0.35 : 0)
            var rect = CGRect(x: box.maxX - width - side * 0.6, y: bounds.maxY - side, width: width, height: side)
            while placed.contains(where: { $0.1.insetBy(dx: 0, dy: -1).intersects(rect) }) { rect.origin.y -= side + 2 }
            rect.origin.y = max(box.minY + 2, min(box.maxY - side - 2, rect.origin.y))
            placed.append((n, rect))
        }
        return placed
    }

    override func draw(_ dirtyRect: NSRect) {
        guard let page, let pdfView else { return }
        let box = page.bounds(for: pdfView.displayBox)
        // About 18 screen points at any zoom.
        let side = 18 / max(0.1, pdfView.scaleFactor)
        for (n, rect) in Self.badgeRects(numbers, pageBox: box, side: side) {
            NoteNumberBadge.draw(n, in: rect.offsetBy(dx: -box.minX, dy: -box.minY), unit: side / 18)
        }
    }
}

extension EditorPDFView {
    /// Shows `entries`' numbers in the margins of their pages (an empty list clears them).
    func refreshNoteNumbers(_ entries: [MarkupEntry]) {
        var byPage: [ObjectIdentifier: [(Int, CGRect)]] = [:]
        for e in entries { byPage[ObjectIdentifier(e.page), default: []].append((e.number, e.annotation.bounds)) }
        noteNumbers = byPage
        for view in marginViews.objectEnumerator()?.allObjects as? [MarginNumbersView] ?? [] { view.isHidden = true }
        guard let document else { return }
        for i in 0..<document.pageCount {
            guard let page = document.page(at: i), let view = marginViews.object(forKey: page) else { continue }
            view.numbers = byPage[ObjectIdentifier(page)] ?? []
        }
    }
}
