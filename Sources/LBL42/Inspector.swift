import AppKit
import UniformTypeIdentifiers
import Shared

/// Under the large label: buttons that add elements, then the selected element's settings (or the label's own
/// size, sheet and analogs when nothing is selected).
final class Inspector: NSView {
    unowned let owner: LabelWindowController
    let form = FormView()
    private var analogsCache: [String: [StockName]] = [:]

    init(owner: LabelWindowController) {
        self.owner = owner
        super.init(frame: .zero)
        form.translatesAutoresizingMaskIntoConstraints = false
        addSubview(form)
        NSLayoutConstraint.activate([
            form.topAnchor.constraint(equalTo: topAnchor), form.bottomAnchor.constraint(equalTo: bottomAnchor),
            form.leadingAnchor.constraint(equalTo: leadingAnchor), form.trailingAnchor.constraint(equalTo: trailingAnchor),
        ])
    }

    required init?(coder: NSCoder) { fatalError() }

    var model: LabelModel { owner.file.model }

    func rebuild() {
        form.clear()
        if owner.showingSheet {
            sheetSection()
        } else {
            if let id = owner.selectedElement, let e = model.element(id) { element(e) } else { labelSection() }
            checkSection()
        }
    }

    // MARK: Sheet view: what it prints on

    private func sheetSection() {
        let m = model
        let roll = m.output.target == "roll"
        form.title(L("Print on"), big: true)
        form.add(form.segmented([L("A4 Sheets"), L("Label Printer")], selected: roll ? 1 : 0) { [weak self] i in self?.owner.setTarget(roll: i == 1) })
        if roll {
            rollSection()
        } else {
            if let stock = owner.report?.stock, stock.id != "custom" {
                form.note(L("Sheet %@: %d × %d = %d labels.", stock.name, stock.columns, stock.rows, stock.perSheet))
            }
            form.add(form.button(L("Choose Sheet…"), symbol: "square.grid.3x3") { [weak self] in self?.owner.chooseSheetAction(nil) })
            if let stock = owner.report?.stock, stock.id != "custom" {
                let analogs = analogsCache[stock.id] ?? ((try? LabelCore.analogs(of: stock.id)) ?? [])
                analogsCache[stock.id] = analogs
                if !analogs.isEmpty {
                    form.title(L("Same die-cut, also fits"))
                    let names = analogs.prefix(6).map(\.name) + (analogs.count > 6 ? [L("Same die-cut: %d more sheets", analogs.count - 6)] : [])
                    form.note(names.joined(separator: "\n"))
                }
            } else {
                customSheet()
            }
            // A started sheet: places whose label was peeled off are marked "no label" and printing goes round them.
            form.title(L("Missing Labels"))
            form.note(L("On a started sheet, click the places where the label is gone; printing skips them"))
            let used = form.button(owner.markingUsed ? L("Done") : L("Mark Missing Labels"), symbol: "hand.tap") { [weak self] in self?.owner.toggleUsedAction(nil) }
            let clear = form.button(L("New Sheet — All Labels in Place")) { [weak self] in self?.owner.clearUsedAction(nil) }
            clear.isEnabled = !m.output.used.isEmpty
            form.add(used)
            form.add(clear)
            form.title(L("Check"))
            form.add(form.button(L("Test Print and Adjustment…"), symbol: "viewfinder") { [weak self] in self?.owner.testSheetAction(nil) })
            form.note(L("Print the outlines on plain paper and adjust the position"))
        }
        form.title(L("Printing"))
        if let r = owner.report {
            form.note(roll ? L("%d labels on the roll", r.labels)
                      : r.pages == 1 ? L("%d labels on 1 sheet", r.labels) : L("%d labels on %d sheets", r.labels, r.pages))
        }
        problemsNote()
        // Print is the toolbar button and ⌘P only (approved 2026-12-08).
        form.add(form.button(L("Save as PDF…"), symbol: "doc.richtext") { [weak self] in self?.owner.exportPDFAction(nil) })
    }

    private func customSheet() {
        let m = model
        form.note(L("Your own sheet: the labels are placed on A4 with the gaps below."))
        let w = form.numberField(m.label.width) { [weak self] v in self?.owner.setLabelSize(width: v, height: nil) }
        let h = form.numberField(m.label.height) { [weak self] v in self?.owner.setLabelSize(width: nil, height: v) }
        form.row(L("Size"), w, NSTextField(labelWithString: "×"), h, NSTextField(labelWithString: L("mm")))
        let gx = form.numberField(m.output.custom?.gapX ?? 0) { [weak self] v in
            self?.owner.edit(L("Gap"), coalesce: "gapx") { m in var c = m.output.custom ?? CustomSheet(); c.gapX = max(0, v); m.output.custom = c }
        }
        let gy = form.numberField(m.output.custom?.gapY ?? 0) { [weak self] v in
            self?.owner.edit(L("Gap"), coalesce: "gapy") { m in var c = m.output.custom ?? CustomSheet(); c.gapY = max(0, v); m.output.custom = c }
        }
        form.row(L("Gaps"), gx, NSTextField(labelWithString: "×"), gy, NSTextField(labelWithString: L("mm")))
    }

    private func rollSection() {
        let m = model
        let printers = (try? LabelCore.printers()) ?? []
        let printer = form.popup(printers.map { ($0.id, $0.name) }, selected: m.output.printer) { [weak self] id in
            self?.owner.edit(L("Label Printer")) { $0.output.printer = id }
        }
        form.row(L("Printer"), printer)
        let w = form.numberField(m.label.width) { [weak self] v in self?.owner.setLabelSize(width: v, height: nil) }
        let h = form.numberField(m.label.height) { [weak self] v in self?.owner.setLabelSize(width: nil, height: v) }
        form.row(L("Label"), w, NSTextField(labelWithString: "×"), h, NSTextField(labelWithString: L("mm")))
        let gap = form.numberField(m.output.rollGap) { [weak self] v in
            self?.owner.edit(L("Gap Between Labels"), coalesce: "gap") { $0.output.rollGap = max(0, min(20, v)) }
        }
        form.row(L("Gap"), gap, NSTextField(labelWithString: L("mm")))
        if let p = printers.first(where: { $0.id == m.output.printer }) {
            form.note(L("%@: %d dpi, up to %@ mm wide.", p.name, p.dpi, mm(p.maxWidthMm)))
        }
        form.add(form.button(L("Save Printer File…"), symbol: "square.and.arrow.down") { [weak self] in self?.owner.exportPrinterFileAction(nil) })
        form.note(L("A file in the printer's own language (ZPL, TSPL, EZPL, SBPL or Brother raster) to send with the printer's utility or copy to its USB drive."))
    }

    /// "Everything fits", or the problems found on the labels, each a click away.
    private func problemsNote() {
        guard let r = owner.report else { return }
        let count = r.problems.count + r.moreProblems
        if count == 0 {
            form.note(L("Everything fits."), color: .systemGreen)
        } else {
            form.note(count == 1 ? L("1 problem") : L("%d problems", count), color: .systemRed)
            form.add(form.button(L("Show Problems"), symbol: "exclamationmark.triangle") { [weak self] in self?.owner.showProblemsAction(nil) })
        }
    }

    // MARK: Label view: the check of the shown label

    private func checkSection() {
        form.title(L("Check"))
        guard let r = owner.report else { return }
        let here = r.problems.filter { $0.label == owner.shownLabel }
        if here.isEmpty, r.problems.isEmpty, r.moreProblems == 0 {
            form.note(L("Everything fits."), color: .systemGreen)
        } else {
            for p in here.prefix(4) { form.note(p.message, color: .systemRed) }
            problemsNote()
        }
    }

    // MARK: The label itself

    private func labelSection() {
        let m = model
        form.title(L("Label %@ × %@ mm", mm(m.label.width), mm(m.label.height)), big: true)
        let corner = form.numberField(m.label.cornerRadius) { [weak self] v in
            self?.owner.edit(L("Corner Radius"), coalesce: "corner") { $0.label.cornerRadius = max(0, min(20, v)) }
        }
        if m.label.shape == "rectangle" { form.row(L("Corners"), corner, NSTextField(labelWithString: L("mm"))) }
        paletteSection()
        form.title(L("Layers"))
        if !m.elements.isEmpty { form.note(L("Top first. Elements of a group are marked ◆ and select together.")) }
        for e in m.elements.reversed() {
            var title = e.title.count > 34 ? String(e.title.prefix(34)) + "…" : e.title
            if !e.group.isEmpty { title = "◆ " + title }
            if e.hidden { title += " — " + L("hidden") }
            let b = form.button(title) { [weak self] in self?.owner.select(element: e.id) }
            b.bezelStyle = .recessed
            b.roundedRectangleShape()
            b.alignment = .left
            form.add(b)
        }
    }

    // MARK: A selected element

    private func element(_ e: Element) {
        let id = e.id
        let edit: (String, String?, @escaping (inout Element) -> Void) -> Void = { [weak self] name, key, change in
            self?.owner.edit(name, coalesce: key.map { "\($0)-\(id)" }) { m in m.update(id, change) }
        }
        switch e.kind {
        case .text(let t):
            form.title(L("Text"), big: true)
            let content = form.field(t.content, multiline: true) { v in edit(L("Edit Text"), "content") { $0.content = v } }
            form.add(content, height: 64)
            columnsMenu(for: id)
            let size = form.numberField(t.size, width: 46) { v in edit(L("Font Size"), "size") { el in
                if case .text(var s) = el.kind { s.size = max(3, min(200, v)); s.minSize = min(s.minSize, s.size); el.kind = .text(s) } } }
            let bold = form.check(L("Bold"), t.bold) { on in edit(L("Bold"), nil) { el in if case .text(var s) = el.kind { s.bold = on; el.kind = .text(s) } } }
            form.row(L("Size"), size, NSTextField(labelWithString: L("pt")), bold)
            let minSize = form.numberField(t.minSize, width: 46) { v in edit(L("Smallest Size"), "min") { el in
                if case .text(var s) = el.kind { s.minSize = max(3, min(s.size, v)); el.kind = .text(s) } } }
            form.row(L("Shrink to"), minSize, NSTextField(labelWithString: L("pt")))
            form.note(L("Long text gets smaller down to this size; beyond it the label is marked as a problem."))
            let aligns = ["left", "center", "right"], valigns = ["top", "middle", "bottom"]
            let align = form.segmented([L("Left"), L("Centre"), L("Right")], selected: aligns.firstIndex(of: t.align) ?? 0) { i in
                edit(L("Alignment"), nil) { el in if case .text(var s) = el.kind { s.align = aligns[i]; el.kind = .text(s) } } }
            form.row(L("Align"), align)
            let valign = form.segmented([L("Top"), L("Middle"), L("Bottom")], selected: valigns.firstIndex(of: t.valign) ?? 0) { i in
                edit(L("Alignment"), nil) { el in if case .text(var s) = el.kind { s.valign = valigns[i]; el.kind = .text(s) } } }
            form.row("", valign)
            let wrap = form.check(L("Wrap lines"), t.wrap) { on in edit(L("Wrap Lines"), nil) { el in if case .text(var s) = el.kind { s.wrap = on; el.kind = .text(s) } } }
            form.row("", wrap)

        case let .code(format, content, caption):
            form.title(L("Code"), big: true)
            let kind = form.popup(CodeFormat.all.map { ($0.id, $0.id == "dataMatrixRect" ? L("Data Matrix (rectangular)") : $0.name) }, selected: format) { f in
                edit(L("Code Type"), nil) { el in if case let .code(_, c, cap) = el.kind { el.kind = .code(format: f, content: c, caption: cap) } } }
            form.row(L("Type"), kind)
            let value = form.field(content) { v in edit(L("Edit Code"), "content") { $0.content = v } }
            form.add(value)
            columnsMenu(for: id)
            if !["qr", "dataMatrix", "dataMatrixRect", "pdf417", "aztec"].contains(format) {
                let cap = form.check(L("Digits under the bars"), caption) { on in
                    edit(L("Code Caption"), nil) { el in if case let .code(f, c, _) = el.kind { el.kind = .code(format: f, content: c, caption: on) } } }
                form.add(cap)
            }
            form.note(L("The code is checked on every label: a wrong check digit, a value that cannot be encoded or bars too thin to scan are shown as problems."))

        case .mark(let symbol):
            form.title(L("Mark"), big: true)
            let symbols = (try? LabelCore.symbols(lang: LabelFile.coreLanguage)) ?? []
            let popup = form.popup(symbols.map { ($0.id, "\($0.name) — \($0.category)") }, selected: symbol) { s in
                edit(L("Mark"), nil) { $0.kind = .mark(symbol: s) } }
            form.add(popup)

        case .image:
            form.title(L("Picture"), big: true)
            form.add(form.button(L("Replace Picture…"), symbol: "photo") { [weak self] in self?.owner.replacePicture(id) })

        case .line, .rect, .ellipse, .polygon, .star, .scallop, .tag, .path, .icon:
            form.title(e.title, big: true)
            shapeSection(e, edit)
        }
        if case .text(let t) = e.kind { typeSection(t, edit) }
        fillSection(e, edit)
        strokeSection(e, edit)
        appearanceSection(e, edit)
        arrangeSection(e)

        form.title(L("Position"))
        let x = form.numberField(e.x) { v in edit(L("Move"), "x") { $0.x = v } }
        let y = form.numberField(e.y) { v in edit(L("Move"), "y") { $0.y = v } }
        form.row(L("X, Y"), x, y, NSTextField(labelWithString: L("mm")))
        let w = form.numberField(e.width) { v in edit(L("Resize"), "w") { $0.width = max(0, v) } }
        let h = form.numberField(e.height) { v in edit(L("Resize"), "h") { $0.height = max(0, v) } }
        form.row(L("Size"), w, h, NSTextField(labelWithString: L("mm")))
        // Degrees, like the core stores them (any angle; −360…360).
        let turn = form.numberField(e.rotation, width: 46) { v in edit(L("Rotate"), "rotation") { $0.rotation = max(-360, min(360, v)) } }
        form.row(L("Rotation"), turn, NSTextField(labelWithString: "°"))
        let name = form.field(e.name, width: 150, placeholder: L("for problem messages")) { v in edit(L("Rename"), "name") { $0.name = v } }
        form.row(L("Name"), name)
        let lock = form.check(L("Locked"), e.locked) { on in edit(on ? L("Lock") : L("Unlock"), nil) { $0.locked = on } }
        let hidden = form.check(L("Hidden"), e.hidden) { on in edit(on ? L("Hide") : L("Show"), nil) { $0.hidden = on } }
        form.row("", lock, hidden)
        let duplicate = form.button(L("Duplicate"), symbol: "plus.square.on.square") { [weak self] in self?.owner.duplicateElementAction(nil) }
        let delete = form.button(L("Delete"), symbol: "trash") { [weak self] in self?.owner.deleteElementAction(nil) }
        form.line(duplicate, delete)
    }

    /// "Insert column ▾": table columns and the running number, inserted as {Column} at the end of the content.
    private func columnsMenu(for id: String) {
        let headers = model.headers
        var items: [(id: String, title: String)] = [("", L("Insert a column…"))]
        items += headers.map { ("{\($0)}", $0) }
        items.append(("{serial}", L("Running number")))
        let popup = form.popup(items, selected: "") { [weak self] token in
            guard !token.isEmpty else { return }
            self?.owner.select(element: id)
            self?.owner.insertField(token)
        }
        form.add(popup)
        if headers.isEmpty, model.batch.mode == "list" { form.note(L("Open or paste a table under the label to use its columns.")) }
    }
}
