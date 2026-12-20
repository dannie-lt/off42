import AppKit
import Shared

/// Builds a new document from a template or a bare catalogue sheet.
enum Starter {
    static func open(template id: String) {
        do {
            let model = try LabelCore.template(id, lang: LabelFile.coreLanguage)
            (NSDocumentController.shared as? LabelDocumentController)?.openUntitled(model)
        } catch {
            NSAlert(error: error).runModal()
        }
    }

    /// The blank template laid out for a catalogue sheet (its shape and proportions); scaled when no layout fits.
    static func open(stock: StockInfo) {
        do {
            if let fitted = try? LabelCore.variants("blank", lang: LabelFile.coreLanguage, stock: stock.id).first?.document {
                (NSDocumentController.shared as? LabelDocumentController)?.openUntitled(fitted)
                return
            }
            var model = try LabelCore.template("blank", lang: LabelFile.coreLanguage)
            let sx = stock.width / model.label.width, sy = stock.height / model.label.height
            for i in model.elements.indices {
                model.elements[i].x = (model.elements[i].x * sx * 100).rounded() / 100
                model.elements[i].width = (model.elements[i].width * sx * 100).rounded() / 100
                model.elements[i].y = (model.elements[i].y * sy * 100).rounded() / 100
                model.elements[i].height = (model.elements[i].height * sy * 100).rounded() / 100
            }
            model.label = LabelSize(width: stock.width, height: stock.height, shape: stock.shape ?? "rectangle")
            model.output.target = "sheet"
            model.output.stock = stock.id
            (NSDocumentController.shared as? LabelDocumentController)?.openUntitled(model)
        } catch {
            NSAlert(error: error).runModal()
        }
    }
}


/// The New tab of the start window: where the labels are printed (A4 sheets, or a label printer with its label size),
/// the shelf (all, home, warehouse and production) and every template drawn by the core for that sheet or roll label.
/// Templates that do not fit the chosen roll label are named under the grid. Same structure as the web chooser.
final class LabelChooser: NSView {
    private static let rollSizes = ["62x29", "62x100", "50x30", "58x40", "100x50", "100x150"]
    private let target = NSSegmentedControl(labels: [L("A4 Sheets"), L("Label Printer")], trackingMode: .selectOne, target: nil, action: nil)
    private let shelves = NSSegmentedControl(labels: [L("All Templates"), L("Home and Office"), L("Warehouse and Production")],
                                             trackingMode: .selectOne, target: nil, action: nil)
    private let printer = NSPopUpButton()
    private let size = NSPopUpButton()
    private let printerRow = NSStackView()
    private let note = NSTextField(wrappingLabelWithString: "")
    private let grid: WelcomeCardGrid
    private let templates: [TemplateInfo]
    private let printers: [PrinterInfo]
    private var generation = 0
    private let defaults = UserDefaults.standard

    init(close: @escaping () -> Void) {
        templates = (try? LabelCore.templates(lang: LabelFile.coreLanguage)) ?? []
        printers = (try? LabelCore.printers()) ?? []
        grid = WelcomeCardGrid(cards: [], onPick: close)
        super.init(frame: .zero)
        let printOn = NSTextField(labelWithString: L("Print on"))
        printOn.textColor = .secondaryLabelColor
        target.target = self
        target.action = #selector(changed)
        target.setAccessibilityLabel(L("Print on"))
        shelves.target = self
        shelves.action = #selector(changed)
        shelves.segmentStyle = .roundRect
        shelves.controlSize = .large
        target.controlSize = .large
        shelves.setAccessibilityLabel(L("Templates"))
        printer.addItems(withTitles: printers.map(\.name))
        printer.target = self
        printer.action = #selector(printerChanged)
        printer.setAccessibilityLabel(L("Printer"))
        size.target = self
        size.action = #selector(changed)
        size.setAccessibilityLabel(L("Label size"))
        let printerIcon = NSImageView(image: Theme42.symbol("printer", size: 14) ?? NSImage())
        printerRow.setViews([printerIcon, NSTextField(labelWithString: L("Printer")), printer, NSTextField(labelWithString: L("Label size")), size], in: .leading)
        printerRow.spacing = 8
        note.textColor = .secondaryLabelColor
        note.font = .systemFont(ofSize: 12)

        let spacer = NSView()
        spacer.setContentHuggingPriority(.defaultLow, for: .horizontal)
        let top = NSStackView(views: [shelves, spacer, printOn, target])
        top.spacing = 10
        let stack = NSStackView(views: [top, printerRow, grid, note])
        stack.orientation = .vertical
        stack.alignment = .width
        stack.spacing = 12
        stack.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: leadingAnchor), stack.trailingAnchor.constraint(equalTo: trailingAnchor),
            stack.topAnchor.constraint(equalTo: topAnchor), stack.bottomAnchor.constraint(equalTo: bottomAnchor),
        ])
        grid.setContentHuggingPriority(.defaultLow, for: .vertical)

        target.selectedSegment = defaults.string(forKey: "LBL42.home.target") == "roll" ? 1 : 0
        shelves.selectedSegment = max(0, ["all", "home", "pro"].firstIndex(of: defaults.string(forKey: "LBL42.home.shelf") ?? "all") ?? 0)
        if let saved = defaults.string(forKey: "LBL42.home.printer"), let i = printers.firstIndex(where: { $0.id == saved }) { printer.selectItem(at: i) }
        fillSizes(keep: defaults.string(forKey: "LBL42.home.size"))
        update()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    var cardTitles: [String] { grid.cardTitles() }
    var isRoll: Bool { target.selectedSegment == 1 }

    private var currentPrinter: PrinterInfo? { printers.indices.contains(printer.indexOfSelectedItem) ? printers[printer.indexOfSelectedItem] : printers.first }

    private func sizes(for p: PrinterInfo) -> [String] {
        if p.language == "brother-raster" { return ["62x29", "62x100"] }
        return Self.rollSizes.filter { s in
            let w = Double(s.split(separator: "x")[0]) ?? 0
            return w <= p.maxWidthMm && w >= (p.minWidthMm ?? 0)
        }
    }

    private func fillSizes(keep: String?) {
        let list = currentPrinter.map(sizes(for:)) ?? []
        size.removeAllItems()
        for s in list {
            let parts = s.split(separator: "x").compactMap { Double($0) }
            size.addItem(withTitle: L("%@ × %@ mm", mm(parts[0]), mm(parts[1])))
            size.lastItem?.representedObject = s
        }
        if let keep, let i = list.firstIndex(of: keep) { size.selectItem(at: i) }
    }

    @objc private func printerChanged() {
        fillSizes(keep: size.selectedItem?.representedObject as? String)
        changed()
    }

    @objc private func changed() { update() }

    private func update() {
        generation += 1
        let mine = generation
        let shelf = ["all", "home", "pro"][max(0, shelves.selectedSegment)]
        defaults.set(isRoll ? "roll" : "sheet", forKey: "LBL42.home.target")
        defaults.set(shelf, forKey: "LBL42.home.shelf")
        let shown = templates.filter { shelf == "all" || $0.shelf == shelf }
        printerRow.isHidden = !isRoll
        note.stringValue = ""
        guard isRoll, let p = currentPrinter, let sizeID = size.selectedItem?.representedObject as? String else {
            grid.set(cards: shown.map(sheetCard))
            return
        }
        defaults.set(p.id, forKey: "LBL42.home.printer")
        defaults.set(sizeID, forKey: "LBL42.home.size")
        let parts = sizeID.split(separator: "x").compactMap { Double($0) }
        grid.set(cards: [])
        DispatchQueue.global(qos: .userInitiated).async { [weak self] in
            let found = (try? LabelCore.gallery(lang: LabelFile.coreLanguage, width: parts[0], height: parts[1], printer: p.id)) ?? []
            DispatchQueue.main.async {
                guard let self, mine == self.generation else { return }
                let ids = Set(shown.map(\.id))
                let fits = found.filter { ids.contains($0.template.id) && !$0.variants.isEmpty }
                let misses = found.filter { ids.contains($0.template.id) && $0.variants.isEmpty }
                self.grid.set(cards: fits.map { entry in
                    var doc = entry.variants[0].document
                    doc.output.target = "roll"
                    doc.output.printer = p.id
                    doc.output.media = p.language == "brother-raster" ? sizeID : ""
                    return Self.card(entry.template, doc: doc, detail: L("Label printer · %@ × %@ mm", mm(parts[0]), mm(parts[1])))
                })
                self.note.stringValue = misses.isEmpty ? "" : L("Do not fit %@ × %@ mm: %@", mm(parts[0]), mm(parts[1]),
                                                                misses.map(\.template.title).joined(separator: ", "))
            }
        }
    }

    private func sheetCard(_ info: TemplateInfo) -> WelcomeCard {
        let detail = info.stock == "roll" ? L("Label printer · %@ × %@ mm", mm(info.width), mm(info.height))
            : L("Buy: %@ · %d per sheet", Self.stockName(info.stock), info.perSheet)
        return Self.card(info, doc: nil, detail: detail)
    }

    private static let cache = RenderCache<String, NSImage>(mebibytes: 24, capacity: 96)
    private static var waiting: [String: [(NSImage?) -> Void]] = [:]
    private static let previews = DispatchQueue(label: "cc.off42.labels.previews", qos: .userInitiated)

    /// A card whose preview the core renders off the main thread; picking it opens the template (or the laid-out `doc`).
    private static func card(_ info: TemplateInfo, doc: LabelModel?, detail: String) -> WelcomeCard {
        let language = LabelFile.coreLanguage
        let key = language + ":" + info.id + (doc.map { "@\($0.label.width)x\($0.label.height)" } ?? "")
        return WelcomeCard(title: info.title, subtitle: info.description, detail: detail, image: cache[key], round: info.shape != "rectangle" && doc == nil,
                           load: { done in
            if let image = cache[key] { done(image); return }
            waiting[key, default: []].append(done)
            guard waiting[key]?.count == 1 else { return }
            previews.async {
                let image: NSImage? = autoreleasepool {
                    guard let model = doc ?? (try? LabelCore.template(info.id, lang: language)) else { return nil }
                    let dpi = min(440 / (model.label.width / 25.4), 250 / (model.label.height / 25.4))
                    guard let data = try? LabelCore.bytes("labelPng", document: model, dpi: dpi),
                          let img = NSImage(data: data) else { return nil }
                    img.size = NSSize(width: CGFloat(model.label.width / 25.4 * dpi / 2), height: CGFloat(model.label.height / 25.4 * dpi / 2))
                    return img
                }
                DispatchQueue.main.async {
                    if let image { cache.insert(image, for: key, cost: 440 * 250 * 4) }
                    let callbacks = waiting.removeValue(forKey: key) ?? []
                    for callback in callbacks { callback(image) }
                }
            }
        }) {
            if let doc { (NSDocumentController.shared as? LabelDocumentController)?.openUntitled(doc) } else { Starter.open(template: info.id) }
        }
    }

    /// "apli-01244" → "APLI 01244"
    static func stockName(_ id: String) -> String {
        let parts = id.split(separator: "-", maxSplits: 1)
        return parts.count == 2 ? "\(parts[0].uppercased()) \(parts[1].uppercased())" : id
    }
}
