import AppKit
import Shared

/// "Which sheet did you buy?": search by the number on the pack or by size; the analogs of the current sheet first.
final class StockPicker: NSViewController, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    private let current: String
    private let choose: (StockInfo) -> Void
    private let search = NSSearchField()
    private let table = NSTableView()
    private let note = NSTextField(wrappingLabelWithString: "")
    private var items: [StockInfo] = []
    weak var popover: NSPopover?

    init(current: String, choose: @escaping (StockInfo) -> Void) {
        self.current = current
        self.choose = choose
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        let root = NSView(frame: NSRect(x: 0, y: 0, width: 420, height: 440))
        search.placeholderString = L("Number on the pack or size, e.g. 01284 or 70x37")
        search.delegate = self
        search.sendsSearchStringImmediately = true
        let column = NSTableColumn(identifier: .init("stock"))
        column.width = 380
        table.addTableColumn(column)
        table.headerView = nil
        table.rowHeight = 34
        table.dataSource = self
        table.delegate = self
        table.doubleAction = #selector(pick(_:))
        table.target = self
        table.style = .inset
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        note.font = .systemFont(ofSize: 11)
        note.textColor = .secondaryLabelColor
        let use = NSButton(title: L("Use This Sheet"), target: self, action: #selector(pick(_:)))
        use.keyEquivalent = "\r"
        let custom = NSButton(title: L("My Own Size…"), target: self, action: #selector(ownSize(_:)))
        let buttons = NSStackView(views: [custom, NSView(), use])
        let stack = NSStackView(views: [search, scroll, note, buttons])
        stack.orientation = .vertical
        stack.alignment = .width
        stack.edgeInsets = NSEdgeInsets(top: 12, left: 12, bottom: 12, right: 12)
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: root.topAnchor), stack.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor), stack.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            scroll.heightAnchor.constraint(greaterThanOrEqualToConstant: 280),
        ])
        view = root
        reload()
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        view.window?.makeFirstResponder(search)
    }

    func controlTextDidChange(_ obj: Notification) { reload() }

    private func reload() {
        let q = search.stringValue.trimmingCharacters(in: .whitespaces)
        if q.count >= 2 {
            items = Array(((try? LabelCore.stocks(q)) ?? []).prefix(200))
            note.stringValue = items.isEmpty ? L("Nothing found. Try the digits from the pack, the size (70x37) or the number of labels per sheet (24).") : ""
        } else {
            // The current sheet and the sheets with the same die-cut.
            let all = (try? LabelCore.stocks("")) ?? []
            let analogs = Set(((try? LabelCore.analogs(of: current)) ?? []).map(\.id))
            items = all.filter { $0.id == current } + all.filter { analogs.contains($0.id) }
            note.stringValue = items.count > 1 ? L("The current sheet and sheets with the same die-cut. Search for any other.")
                                               : L("%d sheets from Avery, Apli, Herma, Lomond, Office Depot and others. Type the number from your pack.", all.count)
        }
        table.reloadData()
        if let i = items.firstIndex(where: { $0.id == current }) { table.selectRowIndexes([i], byExtendingSelection: false) }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { items.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let s = items[row]
        let title = NSTextField(labelWithString: s.name)
        title.font = .systemFont(ofSize: 13, weight: s.id == current ? .semibold : .regular)
        title.lineBreakMode = .byTruncatingTail
        let detail = NSTextField(labelWithString: L("%d × %d = %d labels", s.columns, s.rows, s.perSheet))
        detail.font = .systemFont(ofSize: 11)
        detail.textColor = .secondaryLabelColor
        let icon = NSImageView(image: Theme42.symbol(s.shape == "round" ? "circle.grid.3x3.fill" : "square.grid.3x3.fill", size: 15) ?? NSImage())
        icon.contentTintColor = Theme42.App.lbl.accent
        let text = NSStackView(views: [title, detail])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 1
        let row = NSStackView(views: [icon, text])
        row.spacing = 8
        return row
    }

    @objc private func pick(_ sender: Any?) {
        let row = table.selectedRow >= 0 ? table.selectedRow : table.clickedRow
        guard items.indices.contains(row) else { return }
        choose(items[row])
        popover?.close()
    }

    @objc private func ownSize(_ sender: Any?) {
        popover?.close()
        choose(StockInfo(id: "custom", name: L("Own Sheet"), width: 70, height: 37, columns: 3, rows: 8, shape: nil))
    }
}


/// Problems listed with where they are: the source row and the element. Choosing one shows that label.
final class ProblemList: NSViewController, NSTableViewDataSource, NSTableViewDelegate {
    private let problems: [Problem]
    private let more: Int
    private let names: [String: String]
    private let choose: (Problem) -> Void
    private let table = NSTableView()

    init(problems: [Problem], more: Int, elements: [Element], choose: @escaping (Problem) -> Void) {
        self.problems = problems
        self.more = more
        self.names = Dictionary(elements.map { ($0.id, $0.title) }, uniquingKeysWith: { a, _ in a })
        self.choose = choose
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError() }

    override func loadView() {
        let column = NSTableColumn(identifier: .init("p"))
        column.width = 440
        table.addTableColumn(column)
        table.headerView = nil
        table.rowHeight = 40
        table.dataSource = self
        table.delegate = self
        table.style = .inset
        table.target = self
        table.action = #selector(clicked(_:))
        let scroll = NSScrollView(frame: NSRect(x: 0, y: 0, width: 470, height: min(420, CGFloat(problems.count) * 44 + 50)))
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        let stack = NSStackView(views: [scroll])
        stack.orientation = .vertical
        stack.alignment = .width
        if more > 0 {
            let note = NSTextField(labelWithString: L("And %d more problems.", more))
            note.textColor = .secondaryLabelColor
            stack.addArrangedSubview(note)
        }
        stack.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)
        stack.frame = NSRect(x: 0, y: 0, width: 470, height: scroll.frame.height + (more > 0 ? 40 : 16))
        view = stack
    }

    func numberOfRows(in tableView: NSTableView) -> Int { problems.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let p = problems[row]
        let message = NSTextField(wrappingLabelWithString: p.message)
        message.font = .systemFont(ofSize: 12, weight: .medium)
        message.maximumNumberOfLines = 2
        var whereParts: [String] = []
        if let source = p.sourceRow { whereParts.append(L("row %d", source)) } else { whereParts.append(L("label %d", p.label + 1)) }
        if let name = names[p.element] { whereParts.append(name.count > 30 ? String(name.prefix(30)) + "…" : name) }
        if p.labels > 1 { whereParts.append(L("%d labels", p.labels)) }
        let detail = NSTextField(labelWithString: whereParts.joined(separator: " · "))
        detail.font = .systemFont(ofSize: 11)
        detail.textColor = .secondaryLabelColor
        let icon = NSImageView(image: Theme42.symbol("exclamationmark.triangle.fill") ?? NSImage())
        icon.contentTintColor = .systemRed
        let text = NSStackView(views: [message, detail])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 1
        let line = NSStackView(views: [icon, text])
        line.alignment = .top
        return line
    }

    @objc private func clicked(_ sender: Any?) {
        guard problems.indices.contains(table.clickedRow) else { return }
        choose(problems[table.clickedRow])
    }
}

/// Test sheet on plain paper and arrow nudges: print, hold against the label sheet to the light, move what is off.
final class CalibrationSheet: NSWindowController {
    private unowned let labels: LabelWindowController
    private let offset = NSTextField(labelWithString: "")
    private let scaleX = LiveField("")
    private let scaleY = LiveField("")

    init(owner: LabelWindowController) {
        self.labels = owner
        let window = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 470, height: 430), styleMask: [.titled], backing: .buffered, defer: false)
        super.init(window: window)
        build()
    }

    required init?(coder: NSCoder) { fatalError() }

    private var calibration: Calibration { labels.file.model.output.calibration }

    private func build() {
        let title = NSTextField(labelWithString: L("Test Print and Adjustment"))
        title.font = .systemFont(ofSize: 16, weight: .bold)
        let steps = NSTextField(wrappingLabelWithString: L("1. Print the test sheet on plain paper.\n2. Put it on top of a label sheet and hold both against a window.\n3. If the outlines are off, move the print with the arrows and print again. The adjustment is saved in this file."))
        steps.font = .systemFont(ofSize: 12.5)
        let print = NSButton(title: L("Print Test Sheet…"), target: self, action: #selector(printTest(_:)))
        print.bezelStyle = .rounded
        print.roundedRectangleShape()
        print.controlSize = .large
        print.keyEquivalent = "\r"

        func arrow(_ symbol: String, _ dx: Double, _ dy: Double, _ name: String) -> NSButton {
            let b = NSButton(image: Theme42.symbol(symbol, size: 16, weight: .semibold) ?? NSImage(), target: nil, action: nil)
            b.bezelStyle = .rounded
            b.roundedRectangleShape()
            b.setAccessibilityLabel(name)
            b.toolTip = name
            b.onAction { [weak self] _ in
                self?.labels.setCalibration { c in
                    c.offsetX = ((c.offsetX + dx) * 10).rounded() / 10
                    c.offsetY = ((c.offsetY + dy) * 10).rounded() / 10
                }
                self?.refresh()
            }
            return b
        }
        let up = arrow("arrow.up", 0, -0.5, L("Move up 0.5 mm"))
        let down = arrow("arrow.down", 0, 0.5, L("Move down 0.5 mm"))
        let left = arrow("arrow.left", -0.5, 0, L("Move left 0.5 mm"))
        let right = arrow("arrow.right", 0.5, 0, L("Move right 0.5 mm"))
        let grid = NSGridView(views: [[NSGridCell.emptyContentView, up, NSGridCell.emptyContentView], [left, offset, right],
                                      [NSGridCell.emptyContentView, down, NSGridCell.emptyContentView]])
        grid.xPlacement = .center
        grid.rowSpacing = 4
        grid.columnSpacing = 8
        offset.alignment = .center
        offset.font = .monospacedDigitSystemFont(ofSize: 12, weight: .regular)

        scaleX.onChange = { [weak self] t in if let v = number(t), v >= 90, v <= 110 { self?.labels.setCalibration { $0.scaleX = v / 100 } } }
        scaleY.onChange = { [weak self] t in if let v = number(t), v >= 90, v <= 110 { self?.labels.setCalibration { $0.scaleY = v / 100 } } }
        for f in [scaleX, scaleY] { f.alignment = .right; f.widthAnchor.constraint(equalToConstant: 56).isActive = true }
        let scaleRow = NSStackView(views: [NSTextField(labelWithString: L("Scale")), scaleX, NSTextField(labelWithString: "% ×"), scaleY, NSTextField(labelWithString: "%")])
        let scaleNote = NSTextField(wrappingLabelWithString: L("Only if the outlines drift further off towards the bottom or the right edge."))
        scaleNote.font = .systemFont(ofSize: 11)
        scaleNote.textColor = .secondaryLabelColor
        let reset = NSButton(title: L("Reset"), target: self, action: #selector(reset(_:)))
        let done = NSButton(title: L("Done"), target: self, action: #selector(done(_:)))
        done.keyEquivalent = "\u{1b}"
        let buttons = NSStackView(views: [reset, NSView(), done])
        let stack = NSStackView(views: [title, steps, print, grid, scaleRow, scaleNote, buttons])
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 20, left: 22, bottom: 18, right: 22)
        stack.setCustomSpacing(18, after: print)
        buttons.translatesAutoresizingMaskIntoConstraints = false
        steps.translatesAutoresizingMaskIntoConstraints = false
        stack.translatesAutoresizingMaskIntoConstraints = false
        window?.contentView = stack
        NSLayoutConstraint.activate([
            buttons.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -44),
            steps.widthAnchor.constraint(equalTo: stack.widthAnchor, constant: -44),
            stack.widthAnchor.constraint(equalToConstant: 470),
        ])
        grid.translatesAutoresizingMaskIntoConstraints = false
        grid.centerXAnchor.constraint(equalTo: stack.centerXAnchor).isActive = true
        refresh()
    }

    private func refresh() {
        let c = calibration
        offset.stringValue = L("%@ mm right\n%@ mm down", mm(c.offsetX), mm(c.offsetY))
        offset.usesSingleLineMode = false
        if scaleX.currentEditor() == nil { scaleX.stringValue = mm(c.scaleX * 100) }
        if scaleY.currentEditor() == nil { scaleY.stringValue = mm(c.scaleY * 100) }
    }

    @objc private func printTest(_ sender: Any?) {
        guard let parent = window?.sheetParent else { return }
        parent.endSheet(window!)
        labels.runTestPrint()
        DispatchQueue.main.async { parent.beginSheet(self.window!) }
    }

    @objc private func reset(_ sender: Any?) {
        labels.setCalibration { $0 = Calibration() }
        refresh()
    }

    @objc private func done(_ sender: Any?) {
        labels.file.breakCoalescing()
        window?.sheetParent?.endSheet(window!)
    }
}
