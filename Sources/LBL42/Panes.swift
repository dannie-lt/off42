import AppKit
import UniformTypeIdentifiers
import Shared

/// Under the canvas: what goes on the labels. A header with the fill mode and the table commands, then the
/// label's own texts (all the same), the table with its print settings beside it (each its own) or the numbering.
final class DataPane: NSView {
    unowned let owner: LabelWindowController
    let form = FormView()
    private let table = DataGrid()
    private let header = NSStackView()
    private let body = NSStackView()
    /// The fill-mode switch (All the Same / Each Its Own / Numbered), for UI checks.
    private(set) var modeSwitch: TabSwitch?

    init(owner: LabelWindowController) {
        self.owner = owner
        super.init(frame: .zero)
        header.orientation = .horizontal
        header.spacing = 8
        header.alignment = .centerY
        header.edgeInsets = NSEdgeInsets(top: 10, left: 16, bottom: 10, right: 16)
        body.orientation = .horizontal
        body.spacing = 0
        body.alignment = .height
        body.distribution = .fill
        let line = NSBox()
        line.boxType = .separator
        for v in [header, line, body] as [NSView] { v.translatesAutoresizingMaskIntoConstraints = false; addSubview(v) }
        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: topAnchor), header.leadingAnchor.constraint(equalTo: leadingAnchor),
            header.trailingAnchor.constraint(equalTo: trailingAnchor),
            line.topAnchor.constraint(equalTo: header.bottomAnchor), line.leadingAnchor.constraint(equalTo: leadingAnchor),
            line.trailingAnchor.constraint(equalTo: trailingAnchor),
            body.topAnchor.constraint(equalTo: line.bottomAnchor), body.bottomAnchor.constraint(equalTo: bottomAnchor),
            body.leadingAnchor.constraint(equalTo: leadingAnchor), body.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
        table.onEdit = { [weak self] row, column, value in
            self?.owner.edit(L("Edit Cell"), coalesce: "cell-\(row)-\(column)") { m in
                guard var data = m.data, data.rows.indices.contains(row) else { return }
                while data.rows[row].count <= column { data.rows[row].append("") }
                data.rows[row][column] = value
                m.data = data
            }
        }
        table.onRename = { [weak self] column, name in self?.owner.renameColumn(column, to: name) }
        table.onToggleRows = { [weak self] checked in
            guard let self else { return }
            let text = PrintRows.format(checked, count: self.model.data?.rows.count ?? 0)
            self.owner.edit(L("Rows to Print")) { $0.batch.rows = text }
        }
        table.onSelectRow = { [weak self] row in self?.owner.selectLabel(forRow: row) }
    }

    required init?(coder: NSCoder) { fatalError() }

    var model: LabelModel { owner.file.model }

    func rebuild() {
        buildHeader()
        form.clear()
        body.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let hasTable = model.batch.mode == "list" && !(model.data?.headers.isEmpty ?? true)
        if hasTable {
            table.reload(model.data, used: usedColumns, rows: model.batch.rows)
            body.addArrangedSubview(table)
            let line = NSBox()
            line.boxType = .separator
            body.addArrangedSubview(line)
            body.addArrangedSubview(form)
            form.widthAnchor.constraint(equalToConstant: 270).isActive = true
            table.setContentHuggingPriority(.defaultLow, for: .horizontal)
        } else {
            body.addArrangedSubview(form)
        }
        switch model.batch.mode {
        case "list": buildList()
        case "numbered": buildNumbered()
        default: buildSame()
        }
    }

    /// Columns the label shows (marked ● in the table).
    private var usedColumns: Set<String> {
        let contents = model.elements.compactMap(\.content).joined(separator: "\n")
        return Set((model.data?.headers ?? []).filter { contents.contains("{\($0)}") })
    }

    /// "Data · 8 rows · skip on a started sheet: 0", the fill mode and the table commands.
    private func buildHeader() {
        header.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let title = NSTextField(labelWithString: L("Data"))
        title.font = .systemFont(ofSize: 13, weight: .semibold)
        var parts: [String] = []
        if model.batch.mode == "list", let rows = model.data?.rows.count { parts.append(L("%d rows", rows)) }
        if model.output.target != "roll", !model.output.used.isEmpty { parts.append(L("skip on a started sheet: %d", model.output.used.count)) }
        let detail = NSTextField(labelWithString: parts.joined(separator: " · "))
        detail.font = .systemFont(ofSize: 12)
        detail.textColor = .secondaryLabelColor
        detail.lineBreakMode = .byTruncatingTail
        detail.setContentCompressionResistancePriority(.init(250), for: .horizontal)
        detail.isHidden = parts.isEmpty
        let modes = ["same", "list", "numbered"]
        let mode = form.segmented([L("All the Same"), L("Each Its Own"), L("Numbered")], selected: modes.firstIndex(of: model.batch.mode) ?? 0) { [weak self] i in
            self?.owner.setMode(modes[i])
        }
        mode.setToolTip(L("Every label the same text"), forTab: 0)
        mode.setToolTip(L("One label per table row"), forTab: 1)
        mode.setToolTip(L("Running numbers"), forTab: 2)
        modeSwitch = mode
        let paste = form.button(L("Paste from Excel"), symbol: "doc.on.clipboard") { [weak self] in self?.owner.pasteTableAction(nil) }
        paste.toolTip = L("Paste cells copied from XLS42, Excel or Numbers")
        let open = form.button(L("Open Table…"), symbol: "tablecells") { [weak self] in self?.owner.importDataAction(nil) }
        let titles = NSStackView(views: [title, detail])
        titles.orientation = .vertical
        titles.alignment = .leading
        titles.spacing = 1
        let views: [NSView] = [titles, NSView(), mode, paste, open]
        views.forEach(header.addArrangedSubview)
        header.setCustomSpacing(16, after: mode)
        header.arrangedSubviews[1].setContentHuggingPriority(.init(1), for: .horizontal)
    }

    /// Updates the table cells in place (typing elsewhere must not lose its caret).
    func refreshTable() { table.reload(model.data, used: usedColumns, rows: model.batch.rows) }

    // MARK: All the same

    private func contentFields() {
        let editable = model.elements.filter { $0.content != nil && !$0.hidden }
        if editable.isEmpty {
            form.note(L("Add text or a code to the label above."))
        }
        for e in editable {
            let multiline: Bool
            if case .text = e.kind { multiline = true } else { multiline = false }
            let f = form.field(e.content ?? "", multiline: multiline) { [weak self] text in
                self?.owner.edit(L("Edit Text"), coalesce: "content-\(e.id)") { m in m.update(e.id) { $0.content = text } }
            }
            f.placeholderString = e.title
            form.note(e.title.count > 40 ? String(e.title.prefix(40)) + "…" : e.title)
            form.add(f, height: multiline ? 44 : nil)
        }
    }

    private func buildSame() {
        form.title(L("Text on the label"), big: true)
        contentFields()
        form.title(L("How many"))
        let fill = form.check(L("Fill the whole sheet"), model.batch.fillSheet) { [weak self] on in
            self?.owner.edit(L("Fill the Whole Sheet")) { $0.batch.fillSheet = on }
            self?.rebuild()
        }
        form.add(fill)
        if !model.batch.fillSheet || model.output.target == "roll" {
            let count = form.numberField(Double(model.batch.copies), width: 60) { [weak self] v in
                self?.owner.edit(L("Number of Labels"), coalesce: "copies") { $0.batch.copies = max(1, min(10_000, Int(v))) }
            }
            form.row(L("Labels"), count)
        }
    }

    // MARK: Each its own

    private func buildList() {
        if let data = model.data, !data.headers.isEmpty {
            let add = form.button(L("Add Row"), symbol: "plus") { [weak self] in self?.owner.addRowAction(nil) }
            let remove = form.button(L("Delete Rows"), symbol: "minus") { [weak self] in
                guard let self else { return }
                self.owner.deleteRows(self.table.selectedRows)
            }
            let column = form.button(L("+ Column")) { [weak self] in self?.owner.addColumnAction(nil) }
            form.line(add, remove)
            form.add(column)
            if !data.source.isEmpty { form.note(L("From: %@", data.source)) }

            form.title(L("Put a column on the label"))
            form.note(L("Click a column to add it to the selected text, or as a new text."))
            var buttons: [NSView] = []
            for header in data.headers {
                let chip = form.button(header) { [weak self] in self?.owner.insertField("{\(header)}") }
                chip.controlSize = .small
                buttons.append(chip)
            }
            for chunk in stride(from: 0, to: buttons.count, by: 3) {
                let line = NSStackView(views: Array(buttons[chunk..<min(chunk + 3, buttons.count)]))
                line.spacing = 6
                form.add(line)
            }

            form.title(L("What to print"))
            let rows = form.field(model.batch.rows, width: 140, placeholder: L("all rows")) { [weak self] text in
                self?.owner.edit(L("Rows to Print"), coalesce: "rows") { $0.batch.rows = text }
            }
            form.row(L("Rows"), rows)
            form.note(L("For example 1-5, 8, 12-20. Empty prints every row."))
            let copies = form.numberField(Double(model.batch.copies), width: 50) { [weak self] v in
                self?.owner.edit(L("Copies"), coalesce: "copies") { $0.batch.copies = max(1, min(1000, Int(v))) }
            }
            form.row(L("Copies of each"), copies)
            var items: [(id: String, title: String)] = [("", L("Same for every row"))]
            items += data.headers.map { ($0, L("From column “%@”", $0)) }
            let fromColumn = form.popup(items, selected: model.batch.copiesColumn ?? "") { [weak self] id in
                self?.owner.edit(L("Copies Column")) { $0.batch.copiesColumn = id.isEmpty ? nil : id }
            }
            form.row(L("Copies"), fromColumn)
        } else {
            form.title(L("One label per row"), big: true)
            form.note(L("Import a spreadsheet or CSV file, paste cells copied from XLS42, Excel or Numbers, or start an empty table."))
            form.add(form.button(L("Start an Empty Table"), symbol: "tablecells") { [weak self] in self?.owner.startTableAction(nil) })
        }
    }

    // MARK: Numbered

    private func buildNumbered() {
        let s = model.batch.serial
        form.title(L("Numbers"), big: true)
        let prefix = form.field(s.prefix, width: 90, placeholder: "SN-") { [weak self] t in self?.owner.edit(L("Number Prefix"), coalesce: "prefix") { $0.batch.serial.prefix = t } }
        form.row(L("Before"), prefix)
        let start = form.numberField(Double(s.start), width: 80) { [weak self] v in self?.owner.edit(L("First Number"), coalesce: "start") { $0.batch.serial.start = Int(v) } }
        form.row(L("From"), start)
        let count = form.numberField(Double(model.batch.count), width: 80) { [weak self] v in
            self?.owner.edit(L("How Many Numbers"), coalesce: "count") { $0.batch.count = max(1, min(100_000, Int(v))) }
        }
        form.row(L("How many"), count)
        let step = form.numberField(Double(s.step), width: 50) { [weak self] v in self?.owner.edit(L("Number Step"), coalesce: "step") { $0.batch.serial.step = Int(v) } }
        form.row(L("Step"), step)
        let digits = form.numberField(Double(s.digits), width: 50) { [weak self] v in
            self?.owner.edit(L("Digits"), coalesce: "digits") { $0.batch.serial.digits = max(0, min(12, Int(v))) }
        }
        form.row(L("Digits"), digits)
        let suffix = form.field(s.suffix, width: 90) { [weak self] t in self?.owner.edit(L("Number Suffix"), coalesce: "suffix") { $0.batch.serial.suffix = t } }
        form.row(L("After"), suffix)
        let copies = form.numberField(Double(model.batch.copies), width: 50) { [weak self] v in
            self?.owner.edit(L("Copies"), coalesce: "copies") { $0.batch.copies = max(1, min(1000, Int(v))) }
        }
        form.row(L("Copies of each"), copies)
        form.note(L("Will print: %@ … %@", serialText(0), serialText(model.batch.count - 1)))
        if !model.elements.contains(where: { $0.content?.contains("{serial}") == true }) {
            form.note(L("The number is not on the label yet."), color: .systemOrange)
            form.add(form.button(L("Put the Number on the Label"), symbol: "number") { [weak self] in self?.owner.insertField("{serial}") })
        }
        form.title(L("Text on the label"))
        contentFields()
    }

    private func serialText(_ index: Int) -> String {
        let s = model.batch.serial
        let n = s.start + max(0, index) * s.step
        let digits = s.digits > 0 ? String(format: "%0\(s.digits)d", n) : String(n)
        return s.prefix + digits + s.suffix
    }

}

/// The table of the "each its own" mode: editable cells, renamable columns, source row numbers on the left.
/// Rows to print (approved 2026-12-08): a check box per table row. The checked rows are stored as the batch's row
/// list ("1-5, 8"; empty = every row), which the core already applies, so files stay compatible.
enum PrintRows {
    /// 0-based indices of the rows a list selects ("" = all).
    static func parse(_ text: String, count: Int) -> Set<Int> {
        guard count > 0 else { return [] }
        let trimmed = text.trimmingCharacters(in: .whitespacesAndNewlines)
        guard !trimmed.isEmpty else { return Set(0..<count) }
        // Checkboxes show membership. The Rust core keeps the original order and repeats.
        var set = Set<Int>()
        for part in trimmed.split(whereSeparator: { $0 == "," || $0 == ";" }) {
            let ends = part.split(maxSplits: 1, omittingEmptySubsequences: false,
                                  whereSeparator: { $0 == "-" || $0 == "–" })
                .map { $0.trimmingCharacters(in: .whitespacesAndNewlines) }
            guard let first = Int(ends[0]), (1...count).contains(first) else { continue }
            let last = ends.count == 1 ? first : (ends[1].isEmpty ? count : Int(ends[1]))
            guard let last, last > 0 else { continue }
            let end = min(last, count)
            set.formUnion((min(first, end) - 1)..<max(first, end))
            if set.count == count { break }
        }
        return set
    }

    /// The shortest list for a set of checked rows; "" when every row is checked.
    static func format(_ checked: Set<Int>, count: Int) -> String {
        let valid = checked.filter { $0 >= 0 && $0 < count }
        if valid.count == count { return "" }
        let sorted = valid.sorted()
        guard !sorted.isEmpty else { return "0" }   // nothing checked: no row matches
        var parts: [String] = []
        var start = sorted[0], prev = sorted[0]
        for i in sorted.dropFirst() + [Int.max] {
            if i == prev + 1 { prev = i; continue }
            parts.append(start == prev ? "\(start + 1)" : "\(start + 1)-\(prev + 1)")
            start = i; prev = i
        }
        return parts.joined(separator: ", ")
    }
}

/// Header of a column bound to the label: a blue chip "⟶ Name".
final class BoundHeaderCell: NSTableHeaderCell {
    override func drawInterior(withFrame cellFrame: NSRect, in controlView: NSView) {
        let text = stringValue as NSString
        let attrs: [NSAttributedString.Key: Any] = [.font: NSFont.systemFont(ofSize: 11, weight: .semibold), .foregroundColor: NSColor.white]
        let size = text.size(withAttributes: attrs)
        // A tag: rounded rectangle (radius 6), not a capsule (Apple system shapes, 2026-12-19).
        let chip = NSRect(x: cellFrame.minX + 4, y: cellFrame.midY - 9, width: min(cellFrame.width - 8, size.width + 14), height: 18)
        NSColor.systemBlue.setFill()
        NSBezierPath(roundedRect: chip, xRadius: Stage42.tagRadius, yRadius: Stage42.tagRadius).fill()
        text.draw(with: chip.insetBy(dx: 7, dy: 2.5), options: [.truncatesLastVisibleLine, .usesLineFragmentOrigin], attributes: attrs)
    }
}

final class DataGrid: NSScrollView, NSTableViewDataSource, NSTableViewDelegate {
    private let tableView = NSTableView()
    private var data: DataTable?
    /// Rows that go on the sheet (0-based); toggled with the first column's check boxes.
    private var checked: Set<Int> = []
    var onToggleRows: ((Set<Int>) -> Void)?
    /// Column index of the first data column (after the check box and number columns).
    private static let firstData = 2
    var onEdit: ((Int, Int, String) -> Void)?
    var onRename: ((Int, String) -> Void)?
    var onSelectRow: ((Int) -> Void)?

    override init(frame: NSRect) {
        super.init(frame: frame)
        tableView.dataSource = self
        tableView.delegate = self
        tableView.usesAlternatingRowBackgroundColors = true
        tableView.allowsMultipleSelection = true
        tableView.columnAutoresizingStyle = .noColumnAutoresizing
        tableView.style = .plain
        tableView.rowHeight = 20
        tableView.gridStyleMask = [.solidVerticalGridLineMask]
        tableView.doubleAction = #selector(doubleClick(_:))
        tableView.target = self
        documentView = tableView
        hasVerticalScroller = true
        hasHorizontalScroller = true
        borderType = .bezelBorder
        tableView.setAccessibilityLabel(L("Label data"))
    }

    required init?(coder: NSCoder) { fatalError() }

    var selectedRows: [Int] { tableView.selectedRowIndexes.map { $0 } }

    private var used: Set<String> = []

    func reload(_ data: DataTable?, used: Set<String> = [], rows: String = "") {
        let columnsChanged = data?.headers != self.data?.headers || used != self.used || tableView.tableColumns.isEmpty
        self.data = data
        self.used = used
        checked = PrintRows.parse(rows, count: data?.rows.count ?? 0)
        if columnsChanged {
            tableView.tableColumns.forEach(tableView.removeTableColumn)
            let print = NSTableColumn(identifier: .init("print"))
            print.title = ""
            print.width = 24
            print.headerToolTip = L("Print: unchecked rows stay in the table but are not printed")
            let box = NSButtonCell()
            box.setButtonType(.switch)
            box.title = ""
            box.controlSize = .small
            print.dataCell = box
            tableView.addTableColumn(print)
            let number = NSTableColumn(identifier: .init("#"))
            number.title = "#"
            number.width = 34
            number.isEditable = false
            tableView.addTableColumn(number)
            for (i, h) in (data?.headers ?? []).enumerated() {
                let c = NSTableColumn(identifier: .init("\(i)"))
                c.title = used.contains(h) ? "⟶ " + h : h
                if used.contains(h) {
                    let cell = BoundHeaderCell(textCell: c.title)
                    c.headerCell = cell
                    c.headerToolTip = L("This column fills the label. Double-click to rename it.")
                }
                c.width = 110
                c.headerToolTip = L("Double-click to rename the column")
                tableView.addTableColumn(c)
            }
        }
        tableView.reloadData()
    }

    func numberOfRows(in tableView: NSTableView) -> Int { data?.rows.count ?? 0 }

    func tableView(_ tableView: NSTableView, objectValueFor column: NSTableColumn?, row: Int) -> Any? {
        guard let data, let id = column?.identifier.rawValue else { return nil }
        if id == "#" { return data.rowNumbers.indices.contains(row) ? data.rowNumbers[row] : row + 1 }
        if id == "print" { return checked.contains(row) ? NSControl.StateValue.on.rawValue : NSControl.StateValue.off.rawValue }
        guard let c = Int(id), data.rows.indices.contains(row), data.rows[row].indices.contains(c) else { return "" }
        return data.rows[row][c]
    }

    func tableView(_ tableView: NSTableView, setObjectValue object: Any?, for column: NSTableColumn?, row: Int) {
        if column?.identifier.rawValue == "print" {
            // Several selected rows change together when the clicked one is among them.
            let targets = tableView.selectedRowIndexes.contains(row) ? Set(tableView.selectedRowIndexes) : [row]
            if (object as? Int ?? 0) == NSControl.StateValue.on.rawValue { checked.formUnion(targets) } else { checked.subtract(targets) }
            onToggleRows?(checked)
            return
        }
        guard let id = column?.identifier.rawValue, let c = Int(id) else { return }
        onEdit?(row, c, object as? String ?? "")
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        if tableView.selectedRow >= 0 { onSelectRow?(tableView.selectedRow) }
    }

    func tableView(_ tableView: NSTableView, didClick column: NSTableColumn) {}

    @objc private func doubleClick(_ sender: Any?) {
        guard tableView.clickedRow < 0, tableView.clickedColumn >= Self.firstData, let data else {
            if tableView.clickedRow >= 0, tableView.clickedColumn >= Self.firstData { tableView.editColumn(tableView.clickedColumn, row: tableView.clickedRow, with: nil, select: true) }
            return
        }
        let index = tableView.clickedColumn - Self.firstData
        let alert = NSAlert()
        alert.messageText = L("Rename Column")
        let field = NSTextField(string: data.headers[index])
        field.frame = NSRect(x: 0, y: 0, width: 240, height: 24)
        alert.accessoryView = field
        alert.addButton(withTitle: L("Rename"))
        alert.addButton(withTitle: L("Cancel"))
        alert.window.initialFirstResponder = field
        guard let window else { return }
        alert.beginSheetModal(for: window) { [weak self] response in
            let name = field.stringValue.trimmingCharacters(in: .whitespaces)
            if response == .alertFirstButtonReturn, !name.isEmpty { self?.onRename?(index, name) }
        }
    }
}
