import AppKit
import PDFKit
import UniformTypeIdentifiers
import Shared

/// One label document: the data on the left, the real sheet (or the label printer's roll) in the middle, the label
/// drawn large with its settings on the right, and a summary of what will print along the bottom.
final class LabelWindowController: NSWindowController, NSWindowDelegate, NSMenuItemValidation, NSToolbarItemValidation {
    let file: LabelFile
    private(set) var report: Report?
    private(set) var selectedElement: String?
    /// Other selected elements (shift-click, or the rest of the selected element's group); they move together.
    private(set) var extraSelection: [String] = []
    var selection: [String] { (selectedElement.map { [$0] } ?? []) + extraSelection }
    private(set) var selectedLabel: Int? = 0
    private var selectedTableRow: Int?
    /// The label drawn large (the first one printed from the selected table row, or the one clicked on the sheet).
    var shownLabel: Int { min(selectedLabel ?? 0, max(0, (report?.labels ?? 1) - 1)) }
    private(set) var page = 0
    private(set) var markingUsed = false

    /// Messages over the stage: a small card under the title bar (not a full-width banner).
    let banner = LabelToast()
    private let sheet = SheetView()
    private let roll = PDFView()
    private let canvas = LabelCanvas()
    private(set) lazy var dataPane = DataPane(owner: self)
    lazy var inspector = Inspector(owner: self)
    private let summary = NSTextField(labelWithString: "")
    private let problemsButton = NSButton(title: "", target: nil, action: nil)
    private let statusBar = StatusBar42()
    private let pageLabel = NSTextField(labelWithString: "")
    private let previousPage = NSButton(image: Theme42.symbol("chevron.left") ?? NSImage(), target: nil, action: nil)
    private let nextPage = NSButton(image: Theme42.symbol("chevron.right") ?? NSImage(), target: nil, action: nil)
    private let centre = NSView()
    private var toolbarController: ToolbarController!

    // Toolbar controls
    private let stockButton = NSButton(title: "", target: nil, action: nil)
    /// "Label | Sheet": the label drawn large for editing, or the whole sheet (or roll) as it will print.
    private let viewControl = NSSegmentedControl(labels: [L("Label"), L("Sheet")], trackingMode: .selectOne, target: nil, action: nil)
    /// Centre of the toolbar (approved 2026-12-08): what the labels are printed on.
    private let targetControl = NSSegmentedControl(labels: [L("A4 Sheets"), L("Label Printer")], trackingMode: .selectOne, target: nil, action: nil)
    private let printButton = NSButton(title: L("Print…"), target: nil, action: #selector(NSDocument.printDocument(_:)))
    private(set) var showingSheet = false
    private let labelStage = NSView()
    private let labelCaption = NSTextField(labelWithString: "")
    /// The inspector (element or sheet settings) is hidden by default; View › Inspector (⌥⌘I) shows it.
    private var inspectorMinWidth: NSLayoutConstraint?
    private weak var mainSplit: NSSplitView?
    var inspectorShown: Bool { !inspector.isHidden }
    /// The Insert dock at the bottom of the label stage.
    private(set) lazy var dock: LabelDock = {
        let shape = LabelDock.menuButton("star", label: L("Shape"), toolTip: L("Add a shape"),
                                         [Cmd.frame, Cmd.line, Cmd.ellipse, Cmd.polygon, Cmd.star, Cmd.seal, Cmd.scallop, Cmd.tag, Cmd.mark])
        let print = DockPrimaryButton(title: L("Print"), accent: Theme42.App.lbl.accent, toolTip: L("Print the sheets or the roll"))
        print.action = #selector(NSDocument.printDocument(_:))
        print.identifier = NSUserInterfaceItemIdentifier("LBL42.dock.print")
        return LabelDock(groups: [
            [LabelDock.button(Cmd.text, label: L("Text")), LabelDock.button(Cmd.code, label: L("Code")),
             LabelDock.button(Cmd.picture, label: L("Picture")), LabelDock.button(Cmd.icon, label: L("Icon")), shape],
            [LabelDock.button(Cmd.importData, label: L("Data"))],
            [print],
        ])
    }()

    private var pendingRender: DispatchWorkItem?
    private var generation = 0
    private var lastRollData: Data?
    private var activeRender: BlockOperation?
    private static let renderQueue: OperationQueue = {
        let queue = OperationQueue()
        queue.name = "lbl42.render"
        queue.qualityOfService = .userInitiated
        queue.maxConcurrentOperationCount = 1
        return queue
    }()
    /// Set while a pane applies its own edit, so the pane is not rebuilt under the person's caret.
    private var editingFromPane = false

    init(file: LabelFile) {
        self.file = file
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1320, height: 840),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView], backing: .buffered, defer: false)
        window.minSize = NSSize(width: 980, height: 600)
        window.setFrameAutosaveName("LBL42Document")
        window.tabbingMode = .preferred
        super.init(window: window)
        window.delegate = self
        buildToolbar()
        buildLayout()
        file.onChange = { [weak self] in self?.modelChanged() }
        refreshControls()
        dataPane.rebuild()
        inspector.rebuild()
        scheduleRender(delay: 0)
        if markingUsedHint && !UserDefaults.standard.bool(forKey: Self.usedHintKey) {
            // A one-time tip: shown for the first new sheet only, closable, fades by itself.
            UserDefaults.standard.set(true, forKey: Self.usedHintKey)
            banner.show(.info, L("Started a sheet before? Use Missing Labels and click the places where the labels are gone."),
                        closable: true, lifetime: 8)
        }
    }

    required init?(coder: NSCoder) { fatalError() }

    static let usedHintKey = "lbl.usedSheetTipShown"
    private var markingUsedHint: Bool { file.fileURL == nil && file.model.output.target == "sheet" && file.model.output.used.isEmpty }

    // MARK: - Layout

    private func buildToolbar() {
        stockButton.bezelStyle = .texturedRounded
        stockButton.isBordered = false
        stockButton.font = .systemFont(ofSize: 12)
        stockButton.contentTintColor = .secondaryLabelColor
        stockButton.target = self
        stockButton.action = #selector(stockButtonAction(_:))
        stockButton.toolTip = L("Choose the label sheet you bought")
        viewControl.target = self
        viewControl.action = #selector(viewChanged(_:))
        viewControl.segmentStyle = .automatic
        viewControl.roundedRectangleShape()
        viewControl.identifier = NSUserInterfaceItemIdentifier("LBL42.view")
        viewControl.setToolTip(L("Edit the label drawn large"), forSegment: 0)
        viewControl.setToolTip(L("The whole sheet or roll as it will print"), forSegment: 1)
        viewControl.setAccessibilityLabel(L("View"))
        targetControl.target = self
        targetControl.action = #selector(targetChanged(_:))
        targetControl.setToolTip(L("Labels on sheets for an office printer"), forSegment: 0)
        targetControl.setToolTip(L("Labels on a roll for a label printer"), forSegment: 1)
        targetControl.setAccessibilityLabel(L("Print on"))
        targetControl.identifier = NSUserInterfaceItemIdentifier("LBL42.target")
        printButton.bezelStyle = .push
        printButton.bezelColor = Theme42.App.lbl.accent
        printButton.contentTintColor = .white
        printButton.font = .systemFont(ofSize: 13, weight: .semibold)
        printButton.toolTip = L("Print the sheets or the roll")
        toolbarController = ToolbarController(identifier: "LBL42.toolbar.stage", elements: [
            // Apple system (2026-12-19): the Label | Sheet switch in the centre; the label sheet, Share and the inspector
            // on the right. Insert, shapes and Print are in the dock under the label; "Print on" is in the inspector.
            .flexibleSpace,
            .view(id: "lbl.view", label: L("View"), viewControl),
            .flexibleSpace,
            .view(id: "lbl.stock", label: L("Sheet"), stockButton),
            .share,
            .command(Cmd.inspector),
        ], optional: [.labeledMenu(id: "lbl.insert", label: L("Insert"), symbol: "plus", toolTip: L("Insert"),
                                   [Cmd.text, Cmd.code, Cmd.picture, Cmd.icon, nil, Cmd.importData]),
                      .menu(id: "lbl.shape", label: L("Shape"), symbol: "star", toolTip: L("Add a shape"),
                            [Cmd.frame, Cmd.line, nil, Cmd.ellipse, Cmd.polygon, Cmd.star, Cmd.seal, Cmd.scallop, Cmd.tag, nil, Cmd.mark]),
                      .view(id: "lbl.target", label: L("Print on"), targetControl),
                      .view(id: "lbl.print", label: L("Print"), printButton),
                      .group(id: "lbl.history", label: L("Undo"), [Cmd.undo, Cmd.redo]),
                      .command(Cmd.exportPDF), .command(Cmd.importData), .command(Cmd.testSheet), .command(Cmd.used)])
        window?.toolbar = toolbarController.toolbar
        toolbarController.toolbar.centeredItemIdentifiers = [NSToolbarItem.Identifier("lbl.view")]
        window?.toolbarStyle = .unified
        toolbarController.toolbar.displayMode = .iconOnly
    }

    private func buildLayout() {
        guard let window else { return }
        sheet.onSelectLabel = { [weak self] label in self?.selectLabel(label) }
        sheet.onOpenLabel = { [weak self] label in self?.selectLabel(label); self?.setView(sheet: false) }
        sheet.onToggleUsed = { [weak self] slots, used in self?.setUsed(slots, used) }
        roll.autoScales = true
        roll.displayMode = .singlePageContinuous
        roll.backgroundColor = Theme42.desk
        canvas.onSelect = { [weak self] id in self?.select(element: id, fromCanvas: true) }
        canvas.onFrame = { [weak self] id, r, done in
            guard let self, let old = self.file.model.element(id) else { return }
            let moving = abs(old.width - r.width) < 1e-9 && abs(old.height - r.height) < 1e-9
            let dx = r.minX - old.x, dy = r.minY - old.y
            let others = moving ? self.extraSelection.filter { self.file.model.element($0)?.locked == false } : []
            self.edit(moving ? L("Move") : L("Resize"), coalesce: "frame-\(id)") { m in
                m.update(id) { e in
                    e.x = r.minX; e.y = r.minY; e.width = r.width; e.height = r.height
                    // A tag's corner cut cannot be larger than half its smaller side.
                    if case let .tag(notch, hole) = e.kind { e.kind = .tag(notch: min(notch, min(e.width, e.height) / 2), hole: min(hole, e.height)) }
                }
                for other in others { m.update(other) { e in e.x += dx; e.y += dy } }
            }
            if done { self.file.breakCoalescing(); self.inspector.rebuild() }
        }
        canvas.onExtend = { [weak self] id in self?.extendSelection(id) }
        canvas.onPromote = { [weak self] id in self?.promote(id) }
        canvas.onDelete = { [weak self] in self?.deleteElementAction(nil) }

        // The sheet (or roll) with its pager.
        for b in [previousPage, nextPage] { b.bezelStyle = .texturedRounded; b.roundedRectangleShape(); b.target = self }
        previousPage.action = #selector(previousPageAction(_:))
        nextPage.action = #selector(nextPageAction(_:))
        previousPage.setAccessibilityLabel(L("Previous Sheet"))
        nextPage.setAccessibilityLabel(L("Next Sheet"))
        let pager = NSStackView(views: [previousPage, pageLabel, nextPage])
        pager.spacing = 8
        for v in [sheet, roll, pager] as [NSView] { v.translatesAutoresizingMaskIntoConstraints = false; centre.addSubview(v) }
        NSLayoutConstraint.activate([
            sheet.topAnchor.constraint(equalTo: centre.topAnchor), sheet.leadingAnchor.constraint(equalTo: centre.leadingAnchor),
            sheet.trailingAnchor.constraint(equalTo: centre.trailingAnchor), sheet.bottomAnchor.constraint(equalTo: pager.topAnchor, constant: -6),
            roll.topAnchor.constraint(equalTo: centre.topAnchor), roll.leadingAnchor.constraint(equalTo: centre.leadingAnchor),
            roll.trailingAnchor.constraint(equalTo: centre.trailingAnchor), roll.bottomAnchor.constraint(equalTo: centre.bottomAnchor),
            pager.centerXAnchor.constraint(equalTo: centre.centerXAnchor), pager.bottomAnchor.constraint(equalTo: centre.bottomAnchor, constant: -8),
        ])

        // The label drawn large, with "Label 1 of 8 · 99.1 × 67.7 mm" under it.
        labelCaption.font = .systemFont(ofSize: 11.5)
        labelCaption.textColor = .secondaryLabelColor
        labelCaption.alignment = .center
        for v in [canvas, labelCaption] as [NSView] { v.translatesAutoresizingMaskIntoConstraints = false; labelStage.addSubview(v) }
        NSLayoutConstraint.activate([
            canvas.topAnchor.constraint(equalTo: labelStage.topAnchor), canvas.leadingAnchor.constraint(equalTo: labelStage.leadingAnchor),
            canvas.trailingAnchor.constraint(equalTo: labelStage.trailingAnchor), canvas.bottomAnchor.constraint(equalTo: labelCaption.topAnchor, constant: -4),
            labelCaption.centerXAnchor.constraint(equalTo: labelStage.centerXAnchor), labelCaption.bottomAnchor.constraint(equalTo: labelStage.bottomAnchor, constant: -8),
        ])

        let stage = NSView()
        stage.identifier = NSUserInterfaceItemIdentifier("LBL42.stage")
        for v in [labelStage, centre] {
            v.translatesAutoresizingMaskIntoConstraints = false
            stage.addSubview(v)
            NSLayoutConstraint.activate([
                // Room for the Insert dock under the label or sheet.
                v.topAnchor.constraint(equalTo: stage.topAnchor), v.bottomAnchor.constraint(equalTo: stage.bottomAnchor, constant: -70),
                v.leadingAnchor.constraint(equalTo: stage.leadingAnchor), v.trailingAnchor.constraint(equalTo: stage.trailingAnchor),
            ])
        }

        // The Insert dock floats at the bottom of the stage, above the pager and the caption.
        stage.addSubview(dock)
        NSLayoutConstraint.activate([
            dock.centerXAnchor.constraint(equalTo: stage.centerXAnchor),
            dock.bottomAnchor.constraint(equalTo: stage.bottomAnchor, constant: -8),
            dock.widthAnchor.constraint(lessThanOrEqualTo: stage.widthAnchor, constant: -24),
        ])

        // The canvas over the data table, the inspector on the right.
        let work = NSSplitView()
        work.isVertical = false
        work.dividerStyle = .thin
        work.addArrangedSubview(stage)
        work.addArrangedSubview(dataPane)
        stage.heightAnchor.constraint(greaterThanOrEqualToConstant: 290).isActive = true
        dataPane.heightAnchor.constraint(greaterThanOrEqualToConstant: 130).isActive = true
        work.setHoldingPriority(.defaultLow, forSubviewAt: 0)
        work.setHoldingPriority(.defaultHigh, forSubviewAt: 1)
        work.autosaveName = "LBL42Work"

        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.addArrangedSubview(work)
        split.addArrangedSubview(inspector)
        work.widthAnchor.constraint(greaterThanOrEqualToConstant: 480).isActive = true
        inspectorMinWidth = inspector.widthAnchor.constraint(greaterThanOrEqualToConstant: 300)
        mainSplit = split
        split.setHoldingPriority(.defaultLow, forSubviewAt: 0)
        split.setHoldingPriority(.defaultHigh, forSubviewAt: 1)
        split.autosaveName = "LBL42Frame"

        summary.font = .systemFont(ofSize: 11)
        summary.textColor = .secondaryLabelColor
        summary.lineBreakMode = .byTruncatingTail
        summary.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        problemsButton.bezelStyle = .recessed
        problemsButton.roundedRectangleShape()
        problemsButton.image = Theme42.symbol("exclamationmark.triangle.fill")?.tinted(.systemRed)
        problemsButton.imagePosition = .imageLeading
        problemsButton.target = self
        problemsButton.action = #selector(showProblemsAction(_:))
        // Suite status bar: what will print on the left, problems on the right (the sheet always fits; no zoom).
        let bar = statusBar
        bar.isHidden = UserDefaults.standard.object(forKey: "lbl.statusBar") as? Bool == false
        bar.leading.addArrangedSubview(summary)
        problemsButton.controlSize = .small
        bar.accessories.addArrangedSubview(problemsButton)
        bar.zoom.isHidden = true
        bar.heightAnchor.constraint(equalToConstant: StatusBar42.height).isActive = true

        let stack = NSStackView(views: [split, bar])
        stack.orientation = .vertical
        stack.spacing = 0
        stack.alignment = .width
        // Fill: the split takes all height the banner and the summary bar leave (the default gravity areas would keep
        // it at its minimum size in the top of the window).
        stack.distribution = .fill
        split.setContentHuggingPriority(.defaultLow, for: .vertical)
        split.setContentCompressionResistancePriority(.defaultLow, for: .vertical)
        // Pinned to the window below the toolbar (the content view runs under it with a full-size content view).
        let root = NSView()
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)
        window.contentView = root
        let guide = window.contentLayoutGuide as? NSLayoutGuide
        NSLayoutConstraint.activate([
            stack.topAnchor.constraint(equalTo: guide?.topAnchor ?? root.topAnchor),
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor), stack.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            stack.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])
        // `.width` alignment only makes the rows equally wide; tie them to the stack so they span the window.
        for row in [split, bar] { row.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }
        // The toast floats over the top of the stage, centred under the title bar.
        root.addSubview(banner, positioned: .above, relativeTo: nil)
        NSLayoutConstraint.activate([
            banner.centerXAnchor.constraint(equalTo: split.centerXAnchor),
            banner.topAnchor.constraint(equalTo: stack.topAnchor, constant: 12),
            banner.widthAnchor.constraint(lessThanOrEqualTo: root.widthAnchor, constant: -48),
        ])
        window.center()
        showingSheet = UserDefaults.standard.string(forKey: "LBL42.view") == "sheet"
        applyView()
        setInspector(shown: UserDefaults.standard.bool(forKey: "lbl.inspectorShown"), remember: false)
        DispatchQueue.main.async {
            guard !self.inspector.isHidden else {
                let data = work.subviews[1].frame.height
                if data < 130 || data > work.bounds.height - 290 { work.setPosition(work.bounds.height * 0.64, ofDividerAt: 0) }
                return
            }
            let side = split.subviews[1].frame.width
            if side < 300 || side > 520 { split.setPosition(split.bounds.width - 340, ofDividerAt: 0) }
            let data = work.subviews[1].frame.height
            if data < 130 || data > work.bounds.height - 290 { work.setPosition(work.bounds.height * 0.64, ofDividerAt: 0) }
        }
    }

    /// Shows the label or the sheet in the middle; the inspector follows (element settings, or sheet and printing).
    func setView(sheet: Bool) {
        guard sheet != showingSheet else { return }
        showingSheet = sheet
        UserDefaults.standard.set(sheet ? "sheet" : "label", forKey: "LBL42.view")
        applyView()
        inspector.rebuild()
        scheduleRender(delay: 0)
    }

    private func applyView() {
        viewControl.selectedSegment = showingSheet ? 1 : 0
        labelStage.isHidden = showingSheet
        centre.isHidden = !showingSheet
        if !showingSheet, markingUsed { toggleUsedAction(nil) }
    }

    @objc func viewChanged(_ sender: NSSegmentedControl) { setView(sheet: sender.selectedSegment == 1) }
    @objc func showLabelAction(_ sender: Any?) { setView(sheet: false) }
    @objc func showSheetAction(_ sender: Any?) { setView(sheet: true) }

    /// The sheet name in the toolbar: picks another sheet (or, on a label printer, opens the printer settings).
    @objc func stockButtonAction(_ sender: Any?) {
        if file.model.output.target == "roll" { setView(sheet: true) } else { chooseSheetAction(sender) }
    }

    // MARK: - Model changes

    /// Every edit from panes, canvas and commands.
    func edit(_ name: String, coalesce: String? = nil, _ change: (inout LabelModel) -> Void) {
        editingFromPane = true
        file.change(name, coalesce: coalesce, change)
        editingFromPane = false
    }

    private func modelChanged() {
        if file.model.batch.mode != "list" { selectedTableRow = nil }
        if selectedTableRow != nil { selectedLabel = nil }
        if let id = selectedElement, file.model.element(id) == nil { selectedElement = nil }
        extraSelection.removeAll { file.model.element($0) == nil || selectedElement == nil }
        canvas.selected = selectedElement
        canvas.also = Set(extraSelection)
        refreshControls()
        if !editingFromPane {
            window?.makeFirstResponder(nil)
            dataPane.rebuild()
            inspector.rebuild()
        } else if !dataPane.form.isEditing {
            dataPane.refreshTable()
        }
        scheduleRender(delay: 0.08)
    }

    private func refreshControls() {
        targetControl.selectedSegment = file.model.output.target == "roll" ? 1 : 0
        let m = file.model
        let isSheet = m.output.target != "roll"
        if !isSheet, markingUsed { markingUsed = false; sheet.markingUsed = false }
        sheet.isHidden = !isSheet
        roll.isHidden = isSheet
        pageLabel.superview?.isHidden = !isSheet
        canvas.label = m.label
        canvas.elements = m.elements
        canvas.selected = selectedElement
        sheet.used = Set(m.output.used)
        window?.title = file.displayName
    }

    // MARK: - Rendering (in the background, newest request wins)

    func scheduleRender(delay: TimeInterval) {
        pendingRender?.cancel()
        activeRender?.cancel()
        generation += 1
        let token = generation
        let item = DispatchWorkItem { [weak self] in self?.render(token) }
        pendingRender = item
        DispatchQueue.main.asyncAfter(deadline: .now() + delay, execute: item)
    }

    private func render(_ token: Int) {
        let model = file.model
        let page = self.page, label = selectedLabel, row = selectedTableRow
        let scale = window?.backingScaleFactor ?? 2
        let sheetWidth = Int(min(2600, max(600, sheet.pageRect.width * scale)))
        let labelDpi = min(1200, max(150, Double(canvas.scale * scale) * 25.4))
        let wantRoll = model.output.target == "roll"
        let work = BlockOperation()
        activeRender = work
        work.addExecutionBlock { [weak self, weak work] in
            guard let work, !work.isCancelled else { return }
            var report: Report?
            var preview: SheetPreview?
            var sheetImage: NSImage?
            var rollData: Data?
            var labelImage: NSImage?
            var failure: String?
            var shownLabel: Int?
            var shownPage = page
            do {
                let checked = try LabelCore.check(model)
                report = checked
                shownPage = min(page, max(0, checked.pages - 1))
                if let row {
                    if let labels = checked.firstLabelByRow, labels.indices.contains(row), let index = labels[row] {
                        shownLabel = index
                        shownPage = (index + checked.skipped) / max(1, checked.perPage)
                    }
                } else if checked.labels > 0 {
                    shownLabel = min(label ?? 0, checked.labels - 1)
                }
                guard !work.isCancelled else { return }
                if wantRoll {
                    rollData = try? LabelCore.bytes("rollPdf", document: model)
                } else {
                    let sheet = try LabelCore.rasterSheet(model, page: shownPage, width: sheetWidth)
                    preview = sheet.preview
                    sheetImage = NSImage(data: sheet.png)
                }
                guard !work.isCancelled else { return }
                if let shownLabel {
                    labelImage = (try? LabelCore.bytes("labelPng", document: model, index: shownLabel, dpi: labelDpi)).flatMap(NSImage.init(data:))
                }
            } catch {
                failure = error.localizedDescription
            }
            guard !work.isCancelled else { return }
            DispatchQueue.main.async {
                guard let self, token == self.generation else { return }
                self.activeRender = nil
                self.page = shownPage
                self.selectedLabel = shownLabel
                self.apply(report: report, preview: preview, sheetImage: sheetImage, rollData: rollData, labelImage: labelImage, failure: failure)
            }
        }
        Self.renderQueue.addOperation(work)
    }

    private func apply(report: Report?, preview: SheetPreview?, sheetImage: NSImage?, rollData: Data?, labelImage: NSImage?, failure: String?) {
        if let failure {
            banner.show(.error, failure)
            return
        }
        if banner.currentStyle == .error { banner.hide() }
        let stockChanged = report?.stock != self.report?.stock
        let old = self.report
        self.report = report
        if let report {
            updateSummary(report)
            let checkChanged = report.problems != old?.problems || report.labels != old?.labels || report.pages != old?.pages
            if (stockChanged || checkChanged), !inspector.form.isEditing { inspector.rebuild() }
        }
        if let preview {
            sheet.preview = preview
            sheet.page = page
            sheet.image = sheetImage
            sheet.selectedLabel = selectedLabel
        }
        if let rollData, rollData != lastRollData {
            lastRollData = rollData
            roll.document = PDFDocument(data: rollData)
        }
        canvas.image = labelImage
        if rollData != nil, selectedTableRow != nil, let selectedLabel, let target = roll.document?.page(at: selectedLabel) {
            roll.go(to: target)
        }
        canvas.problemElements = Set(report?.problems.filter { problem in
            guard let selectedLabel else { return false }
            return (problem.label..<(problem.label + problem.labels)).contains(selectedLabel)
        }.map(\.element) ?? [])
    }

    private func updateSummary(_ r: Report) {
        let m = file.model
        var parts: [String] = []
        if m.output.target == "roll" {
            parts.append(L("%d labels on the roll", r.labels))
        } else {
            parts.append(r.pages == 1 ? L("%d labels on 1 sheet", r.labels) : L("%d labels on %d sheets", r.labels, r.pages))
            if r.skipped > 0 { parts.append(L("%d places without a label skipped", r.skipped)) }
            if r.free > 0 { parts.append(L("%d left free on the last sheet", r.free)) }
        }
        summary.stringValue = parts.joined(separator: "  ·  ")
        let count = r.problems.count + r.moreProblems
        problemsButton.isHidden = count == 0
        problemsButton.title = count == 1 ? L("1 problem") : L("%d problems", count)
        if m.output.target == "roll" {
            let printer = (try? LabelCore.printers())?.first(where: { $0.id == m.output.printer })?.name ?? L("Label Printer")
            stockButton.title = printer + " · " + L("%@ × %@ mm", mm(m.label.width), mm(m.label.height))
        } else {
            stockButton.title = r.stock.id == "custom" ? L("Own Sheet · %d", r.stock.perSheet) : "\(r.stock.name.components(separatedBy: " — ").first ?? r.stock.name) · \(r.stock.perSheet)"
        }
        let shown = min(selectedLabel ?? 0, max(0, r.labels - 1))
        labelCaption.stringValue = L("Label %d of %d", shown + 1, max(1, r.labels)) + "  ·  " + L("%@ × %@ mm", mm(m.label.width), mm(m.label.height))
        pageLabel.stringValue = L("Sheet %d of %d", page + 1, max(1, r.pages))
        previousPage.isEnabled = page > 0
        nextPage.isEnabled = page + 1 < r.pages
        if m.batch.mode == "numbered", !m.elements.contains(where: { $0.content?.contains("{serial}") == true }) {
            banner.show(.warning, L("The running number is not on the label yet."), action: L("Put It on the Label")) { [weak self] in self?.insertField("{serial}") }
        } else if banner.currentStyle == .warning {
            banner.hide()
        }
    }

    // MARK: - Selection

    func select(element id: String?, fromCanvas: Bool = false) {
        selectedElement = id
        extraSelection = id.flatMap { try? LabelCore.withGroups([$0], in: file.model) }?.filter { $0 != id } ?? []
        canvas.selected = id
        canvas.also = Set(extraSelection)
        if id != nil, showingSheet { setView(sheet: false) }
        if !fromCanvas { window?.makeFirstResponder(canvas) }
        inspector.rebuild()
    }

    /// Shift-click: adds an element (with its group) to the selection or takes it out.
    func extendSelection(_ id: String) {
        guard let primary = selectedElement else { return select(element: id, fromCanvas: true) }
        let members = (try? LabelCore.withGroups([id], in: file.model)) ?? [id]
        if members.contains(primary) {
            // Taking out the primary element: the next selected one leads.
            let rest = selection.filter { !members.contains($0) }
            selectedElement = rest.first
            extraSelection = Array(rest.dropFirst())
        } else if extraSelection.contains(id) {
            extraSelection.removeAll { members.contains($0) }
        } else {
            extraSelection += members.filter { $0 != primary && !extraSelection.contains($0) }
        }
        canvas.selected = selectedElement
        canvas.also = Set(extraSelection)
        inspector.rebuild()
    }

    func promote(_ id: String) {
        let all = selection
        guard all.contains(id) else { return select(element: id, fromCanvas: true) }
        selectedElement = id
        extraSelection = all.filter { $0 != id }
        canvas.selected = id
        canvas.also = Set(extraSelection)
        inspector.rebuild()
    }

    func selectLabel(_ label: Int) {
        selectedTableRow = nil
        selectedLabel = label
        sheet.selectedLabel = label
        scheduleRender(delay: 0)
        if !showingSheet, !inspector.form.isEditing { inspector.rebuild() }
    }

    /// The first label printed from a table row.
    func selectLabel(forRow row: Int) {
        guard file.model.batch.mode == "list" else { return }
        selectedTableRow = row
        selectedLabel = nil
        sheet.selectedLabel = nil
        canvas.image = nil
        scheduleRender(delay: 0)
    }

    // MARK: - Toolbar actions

    /// "same", "list" or "numbered".
    func setMode(_ mode: String) {
        guard mode != file.model.batch.mode else { return }
        edit(L("Fill Mode")) { $0.batch.mode = mode }
        dataPane.rebuild()
    }

    @objc private func targetChanged(_ sender: NSSegmentedControl) { setTarget(roll: sender.selectedSegment == 1) }

    func setTarget(roll: Bool) {
        guard roll != (file.model.output.target == "roll") else { return }
        edit(roll ? L("Print on a Label Printer") : L("Print on A4 Sheets")) { m in
            m.output.target = roll ? "roll" : "sheet"
            if !roll, m.output.stock != "custom", let stock = try? LabelCore.stocks(m.output.stock).first(where: { $0.id == m.output.stock }),
               abs(stock.width - m.label.width) > 0.5 || abs(stock.height - m.label.height) > 0.5 {
                m.output.stock = "custom"
            }
        }
        dataPane.rebuild()
        inspector.rebuild()
    }

    @objc func toggleUsedAction(_ sender: Any?) {
        markingUsed.toggle()
        sheet.markingUsed = markingUsed
        if markingUsed, !showingSheet { setView(sheet: true) }
        if showingSheet { inspector.rebuild() }
        if markingUsed {
            page = 0
            scheduleRender(delay: 0)
            banner.show(.info, L("Click or drag across the places where the label is gone. They are remembered in this file."), action: L("Done")) { [weak self] in
                self?.toggleUsedAction(nil)
            }
        } else if banner.currentStyle == .info {
            banner.hide()
        }
    }

    private func setUsed(_ slots: Set<Int>, _ used: Bool) {
        edit(used ? L("Mark Missing Labels") : L("Unmark Missing Labels"), coalesce: "used") { m in
            var set = Set(m.output.used)
            if used { set.formUnion(slots) } else { set.subtract(slots) }
            m.output.used = set.sorted()
        }
    }

    @objc func clearUsedAction(_ sender: Any?) {
        edit(L("New Sheet — All Labels in Place")) { $0.output.used = [] }
    }

    @objc func previousPageAction(_ sender: Any?) { if page > 0 { selectedTableRow = nil; page -= 1; scheduleRender(delay: 0) } }
    @objc func nextPageAction(_ sender: Any?) { if page + 1 < (report?.pages ?? 1) { selectedTableRow = nil; page += 1; scheduleRender(delay: 0) } }

    @objc func chooseSheetAction(_ sender: Any?) {
        let picker = StockPicker(current: file.model.output.stock) { [weak self] stock in self?.useStock(stock) }
        let popover = NSPopover()
        popover.contentViewController = picker
        popover.behavior = .transient
        picker.popover = popover
        popover.show(relativeTo: stockButton.bounds, of: stockButton, preferredEdge: .maxY)
    }

    /// Changes the sheet; the design is scaled to the new label size.
    func useStock(_ stock: StockInfo) {
        edit(L("Change Sheet")) { m in
            let sx = stock.width / m.label.width, sy = stock.height / m.label.height
            if abs(sx - 1) > 0.001 || abs(sy - 1) > 0.001 {
                for i in m.elements.indices {
                    m.elements[i].x = (m.elements[i].x * sx * 100).rounded() / 100
                    m.elements[i].width = (m.elements[i].width * sx * 100).rounded() / 100
                    m.elements[i].y = (m.elements[i].y * sy * 100).rounded() / 100
                    m.elements[i].height = (m.elements[i].height * sy * 100).rounded() / 100
                }
            }
            m.label.width = stock.width
            m.label.height = stock.height
            m.label.shape = stock.shape ?? "rectangle"
            m.output.stock = stock.id
            m.output.target = "sheet"
            m.output.used = m.output.used.filter { $0 < stock.perSheet }
        }
    }

    func setLabelSize(width: Double?, height: Double?) {
        edit(L("Label Size"), coalesce: "labelsize") { m in
            if let width { m.label.width = max(5, min(300, width)) }
            if let height { m.label.height = max(5, min(600, height)) }
            if m.output.target == "sheet" { m.output.stock = "custom" }
        }
    }

    @objc func showProblemsAction(_ sender: Any?) {
        guard let report, !report.problems.isEmpty else { return }
        let list = ProblemList(problems: report.problems, more: report.moreProblems, elements: file.model.elements) { [weak self] problem in
            self?.selectLabel(problem.label)
            self?.select(element: problem.element.isEmpty ? nil : problem.element)
        }
        let popover = NSPopover()
        popover.contentViewController = list
        popover.behavior = .transient
        popover.show(relativeTo: problemsButton.bounds, of: problemsButton, preferredEdge: .minY)
    }

    // MARK: - Elements

    private func addElement(_ kind: Element.Kind, name: String, width: Double? = nil, height: Double? = nil) {
        let m = file.model
        let w = min(width ?? m.label.width * 0.6, m.label.width - 2)
        let h = min(height ?? m.label.height * 0.25, m.label.height - 2)
        let id = m.nextElementID()
        edit(L("Add %@", name)) { model in
            model.elements.append(Element(id: id, x: ((m.label.width - w) / 2 * 100).rounded() / 100, y: ((m.label.height - h) / 2 * 100).rounded() / 100,
                                          width: (w * 100).rounded() / 100, height: (h * 100).rounded() / 100, kind: kind))
        }
        select(element: id)
    }

    @objc func addTextAction(_ sender: Any?) {
        addElement(.text(.init(content: L("Text"), size: 10, minSize: 6, bold: false, align: "center", valign: "middle", wrap: true)), name: L("Text"))
    }

    @objc func addCodeAction(_ sender: Any?) {
        let side = min(file.model.label.width, file.model.label.height) * 0.6
        addElement(.code(format: "qr", content: "https://example.com", caption: false), name: L("Code"), width: side, height: side)
    }

    @objc func addMarkAction(_ sender: Any?) {
        let side = min(file.model.label.width, file.model.label.height) * 0.35
        let first = (try? LabelCore.symbols(lang: LabelFile.coreLanguage))?.first?.id ?? "fragile"
        addElement(.mark(symbol: first), name: L("Mark"), width: side, height: side)
    }

    @objc func addFrameAction(_ sender: Any?) {
        let m = file.model
        addElement(.rect(stroke: 0.4, fill: false, radius: 1.5), name: L("Frame"), width: m.label.width - 4, height: m.label.height - 4)
    }

    @objc func addLineAction(_ sender: Any?) {
        addElement(.line(stroke: 0.3), name: L("Line"), width: file.model.label.width * 0.8, height: 0)
    }

    @objc func addPictureAction(_ sender: Any?) {
        guard let window, let (mime, data, size) = choosePicture(in: window) else { return }
        let m = file.model
        let fit = min(m.label.width * 0.8 / size.width, m.label.height * 0.8 / size.height)
        addElement(.image(mime: mime, data: data), name: L("Picture"), width: size.width * fit, height: size.height * fit)
    }

    func replacePicture(_ id: String) {
        guard let window, let (mime, data, _) = choosePicture(in: window) else { return }
        edit(L("Replace Picture")) { m in m.update(id) { $0.kind = .image(mime: mime, data: data) } }
    }

    private func choosePicture(in window: NSWindow) -> (String, String, CGSize)? {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.png, .jpeg, .svg]
        guard panel.runModal() == .OK, let url = panel.url, let data = try? Data(contentsOf: url) else { return nil }
        guard data.count <= 8 << 20 else {
            let alert = NSAlert()
            alert.messageText = L("This picture is too large.")
            alert.informativeText = L("Use a picture under 8 MB.")
            alert.beginSheetModal(for: window)
            return nil
        }
        let type = UTType(filenameExtension: url.pathExtension.lowercased())
        let mime = type?.conforms(to: .svg) == true ? "image/svg+xml" : type?.conforms(to: .jpeg) == true ? "image/jpeg" : "image/png"
        let size = NSImage(data: data)?.size ?? CGSize(width: 1, height: 1)
        return (mime, data.base64EncodedString(), CGSize(width: max(size.width, 1), height: max(size.height, 1)))
    }

    @objc func deleteElementAction(_ sender: Any?) {
        let ids = selection
        guard !ids.isEmpty else { return }
        edit(ids.count > 1 ? L("Delete Elements") : L("Delete Element")) { $0.elements.removeAll { ids.contains($0.id) } }
        select(element: nil)
    }

    // MARK: - Graphics

    private func addShape(_ kind: Element.Kind, name: String, fill: String?, square: Bool = true) {
        let m = file.model
        let side = min(m.label.width, m.label.height) * 0.5
        let w = square ? side : min(m.label.width * 0.6, m.label.width - 2), h = square ? side : min(m.label.height * 0.5, m.label.height - 2)
        addElement(kind, name: name, width: w, height: h)
        guard let id = selectedElement, let fill else { return }
        edit(L("Add %@", name), coalesce: "add-\(id)") { m in m.update(id) { $0.style.fill = .solid(fill) } }
        file.breakCoalescing()
        inspector.rebuild()
    }

    @objc func addEllipseAction(_ sender: Any?) { addShape(.ellipse(stroke: 0, fill: false), name: L("Ellipse"), fill: "#2f6bff") }
    @objc func addPolygonAction(_ sender: Any?) { addShape(.polygon(sides: 6), name: L("Polygon"), fill: "#6b8f71") }
    @objc func addStarAction(_ sender: Any?) { addShape(.star(points: 5, inner: 0.5), name: L("Star"), fill: "#ffc93c") }
    @objc func addBurstAction(_ sender: Any?) { addShape(.star(points: 24, inner: 0.82), name: L("Seal"), fill: "#c8553d") }
    @objc func addScallopAction(_ sender: Any?) { addShape(.scallop(bumps: 18, depth: 0.08), name: L("Wavy shape"), fill: "#ff5c8a") }
    @objc func addTagAction(_ sender: Any?) {
        let m = file.model
        let h = min(m.label.height * 0.5, m.label.height - 2)
        addShape(.tag(notch: (h / 3 * 10).rounded() / 10, hole: (h / 5 * 10).rounded() / 10), name: L("Tag"), fill: "#f1e2c4", square: false)
    }

    @objc func addIconAction(_ sender: Any?) {
        let anchor = (sender as? NSView) ?? canvas
        IconPicker.show(relativeTo: anchor) { [weak self] id in
            guard let self else { return }
            let m = self.file.model
            self.insertIcon(id, side: min(m.label.width, m.label.height) * 0.4)
        }
    }

    func insertIcon(_ id: String, side: Double) {
        addElement(.icon(id: id, weight: 2), name: L("Icon"), width: side, height: side)
    }

    /// The canvas moved an element (the rest of the selection follows).
    func canvasMoved(_ id: String, to rect: NSRect) { canvas.onFrame?(id, rect, true) }

    /// Moves the selection up or down the stack ("front", "forward", "backward", "back").
    func arrange(_ order: String, name: String) {
        let ids = selection
        guard !ids.isEmpty, let result = try? LabelCore.arrange("arrange", ids, in: file.model, order: order) else { return }
        guard result.changed else { NSSound.beep(); return }
        edit(name) { $0 = result.document }
    }

    @objc func bringToFrontAction(_ sender: Any?) { arrange("front", name: L("Bring to Front")) }
    @objc func bringForwardAction(_ sender: Any?) { arrange("forward", name: L("Bring Forward")) }
    @objc func sendBackwardAction(_ sender: Any?) { arrange("backward", name: L("Send Backward")) }
    @objc func sendToBackAction(_ sender: Any?) { arrange("back", name: L("Send to Back")) }

    @objc func groupAction(_ sender: Any?) {
        guard selection.count > 1, let result = try? LabelCore.arrange("group", selection, in: file.model), result.changed else { NSSound.beep(); return }
        edit(L("Group")) { $0 = result.document }
        select(element: selectedElement, fromCanvas: true)
    }

    @objc func ungroupAction(_ sender: Any?) {
        guard !selection.isEmpty, let result = try? LabelCore.arrange("ungroup", selection, in: file.model), result.changed else { NSSound.beep(); return }
        edit(L("Ungroup")) { $0 = result.document }
        select(element: selectedElement, fromCanvas: true)
    }

    func applyPalette(_ id: String, fonts: Bool) {
        do {
            let recoloured = try LabelCore.applyPalette(id, to: file.model, fonts: fonts)
            edit(L("Apply Palette")) { $0 = recoloured }
            inspector.rebuild()
        } catch {
            banner.show(.warning, error.localizedDescription)
        }
    }

    @objc func duplicateElementAction(_ sender: Any?) {
        guard let id = selectedElement, var e = file.model.element(id) else { return }
        let newID = file.model.nextElementID()
        e.id = newID
        e.name = ""
        e.x = min(e.x + 2, max(0, file.model.label.width - e.width))
        e.y = min(e.y + 2, max(0, file.model.label.height - e.height))
        let copy = e
        edit(L("Duplicate Element")) { $0.elements.append(copy) }
        select(element: newID)
    }

    /// Puts `{Column}` (or `{serial}`) into the selected text or code, or into a new text when none is selected.
    func insertField(_ token: String) {
        if let id = selectedElement, let e = file.model.element(id), let content = e.content {
            let joined = content.isEmpty ? token : (content.hasSuffix("\n") || content.hasSuffix(" ") ? content + token : content + " " + token)
            edit(L("Insert Column")) { m in m.update(id) { $0.content = joined } }
            inspector.rebuild()
            dataPane.rebuild()
        } else {
            let m = file.model
            let id = m.nextElementID()
            let h = min(m.label.height - 2, 8)
            edit(L("Insert Column")) { model in
                model.elements.append(Element(id: id, x: 2, y: max(1, m.label.height - h - 2), width: m.label.width - 4, height: h,
                                              kind: .text(.init(content: token, size: 10, minSize: 6, bold: false, align: "left", valign: "middle", wrap: true))))
            }
            select(element: id)
            dataPane.rebuild()
        }
    }

    // MARK: - Data

    @objc func importDataAction(_ sender: Any?) {
        guard let window else { return }
        let panel = NSOpenPanel()
        panel.allowedContentTypes = ["xlsx", "xls", "ods", "csv", "tsv", "txt"].compactMap { UTType(filenameExtension: $0) }
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url else { return }
            do {
                var table = try LabelCore.importTable(name: url.lastPathComponent, data: Data(contentsOf: url))
                if table.source.isEmpty { table.source = url.lastPathComponent }
                self?.useTable(table)
            } catch {
                NSAlert(error: error).beginSheetModal(for: window)
            }
        }
    }

    @objc func pasteTableAction(_ sender: Any?) {
        guard let text = NSPasteboard.general.string(forType: .string), !text.isEmpty else {
            banner.show(.info, L("Copy cells in XLS42, Excel or Numbers first, then paste them here."))
            return
        }
        do {
            var table = try LabelCore.importText(text)
            table.source = L("Pasted cells")
            useTable(table)
        } catch {
            banner.show(.error, error.localizedDescription)
        }
    }

    private func useTable(_ table: DataTable) {
        let hadData = !(file.model.data?.headers.isEmpty ?? true)
        edit(L("Import Data")) { m in
            m.data = table
            m.batch.mode = "list"
            if !hadData, !m.elements.contains(where: { $0.content?.contains("{") == true }) { m.layOut(table) }
        }
        dataPane.rebuild()
        inspector.rebuild()
    }

    @objc func startTableAction(_ sender: Any?) {
        edit(L("New Table")) { m in
            m.data = DataTable(headers: [L("Name"), L("Note")], rows: [["", ""], ["", ""], ["", ""]])
            m.batch.mode = "list"
        }
        dataPane.rebuild()
    }

    @objc func addRowAction(_ sender: Any?) {
        edit(L("Add Row")) { m in
            guard var d = m.data else { return }
            d.rows.append(Array(repeating: "", count: d.headers.count))
            if !d.rowNumbers.isEmpty { d.rowNumbers.append((d.rowNumbers.last ?? 0) + 1) }
            m.data = d
        }
        dataPane.rebuild()
    }

    func deleteRows(_ rows: [Int]) {
        guard !rows.isEmpty else { return }
        let set = Set(rows)
        edit(L("Delete Rows")) { m in
            guard var d = m.data else { return }
            d.rows = d.rows.enumerated().filter { !set.contains($0.offset) }.map(\.element)
            if !d.rowNumbers.isEmpty { d.rowNumbers = d.rowNumbers.enumerated().filter { !set.contains($0.offset) }.map(\.element) }
            m.data = d
        }
        dataPane.rebuild()
    }

    @objc func addColumnAction(_ sender: Any?) {
        edit(L("Add Column")) { m in
            guard var d = m.data else { return }
            var n = d.headers.count + 1
            while d.headers.contains(L("Column %d", n)) { n += 1 }
            d.headers.append(L("Column %d", n))
            d.rows = d.rows.map { $0 + [""] }
            m.data = d
        }
        dataPane.rebuild()
    }

    /// Renames a column and the `{Column}` fields that use it.
    func renameColumn(_ index: Int, to name: String) {
        guard let old = file.model.data?.headers[index], old != name, !(file.model.data?.headers.contains(name) ?? false) else { return }
        edit(L("Rename Column")) { m in
            m.data?.headers[index] = name
            for i in m.elements.indices {
                if let c = m.elements[i].content { m.elements[i].content = c.replacingOccurrences(of: "{\(old)}", with: "{\(name)}") }
            }
            if m.batch.copiesColumn == old { m.batch.copiesColumn = name }
        }
        dataPane.rebuild()
    }

    // MARK: - Output

    @objc func testSheetAction(_ sender: Any?) {
        guard let window else { return }
        let sheet = CalibrationSheet(owner: self)
        window.beginSheet(sheet.window!) { _ in _ = sheet }
    }

    func runTestPrint() {
        do {
            try file.printOperation(test: true).runModal(for: window!, delegate: nil, didRun: nil, contextInfo: nil)
        } catch {
            NSAlert(error: error).beginSheetModal(for: window!)
        }
    }

    func setCalibration(_ change: (inout Calibration) -> Void) {
        edit(L("Printer Adjustment"), coalesce: "calibration") { change(&$0.output.calibration) }
    }

    @objc func exportPDFAction(_ sender: Any?) {
        guard let window else { return }
        let roll = file.model.output.target == "roll"
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.pdf]
        panel.nameFieldStringValue = file.displayName.replacingOccurrences(of: ".lbl42", with: "") + ".pdf"
        panel.beginSheetModal(for: window) { [weak self] response in
            guard response == .OK, let url = panel.url, let self else { return }
            do {
                let data = roll ? try LabelCore.bytes("rollPdf", document: self.file.model) : try LabelCore.bytes("sheetPdf", document: self.file.model)
                try data.write(to: url, options: .atomic)
            } catch {
                NSAlert(error: error).beginSheetModal(for: window)
            }
        }
    }

    @objc func exportPrinterFileAction(_ sender: Any?) {
        guard let window else { return }
        do {
            let response = try LabelCore.call("printerFile", document: file.model) as? [String: Any]
            guard let base64 = response?["data"] as? String, let data = Data(base64Encoded: base64), let ext = response?["extension"] as? String else {
                throw LabelCore.Failure(message: L("The label core returned no data."))
            }
            let panel = NSSavePanel()
            panel.nameFieldStringValue = file.displayName.replacingOccurrences(of: ".lbl42", with: "") + "." + ext
            panel.allowsOtherFileTypes = true
            panel.beginSheetModal(for: window) { r in
                guard r == .OK, let url = panel.url else { return }
                do { try data.write(to: url, options: .atomic) } catch { NSAlert(error: error).beginSheetModal(for: window) }
            }
        } catch {
            NSAlert(error: error).beginSheetModal(for: window)
        }
    }

    @objc func exportLabelPNGAction(_ sender: Any?) {
        guard let window, let index = selectedLabel else { return }
        let panel = NSSavePanel()
        panel.allowedContentTypes = [.png]
        panel.nameFieldStringValue = file.displayName.replacingOccurrences(of: ".lbl42", with: "") + ".png"
        let model = file.model
        panel.beginSheetModal(for: window) { response in
            guard response == .OK, let url = panel.url else { return }
            do { try LabelCore.bytes("labelPng", document: model, index: index, dpi: 600).write(to: url, options: .atomic) }
            catch { NSAlert(error: error).beginSheetModal(for: window) }
        }
    }

    @objc func toggleInspectorAction(_ sender: Any?) { setInspector(shown: inspector.isHidden) }

    func setInspector(shown: Bool, remember: Bool = true) {
        inspector.isHidden = !shown
        inspectorMinWidth?.isActive = shown
        if remember { UserDefaults.standard.set(shown, forKey: "lbl.inspectorShown") }
        if shown, let split = mainSplit {
            inspector.rebuild()
            split.adjustSubviews()
            DispatchQueue.main.async {
                let side = split.subviews[1].frame.width
                if side < 300 || side > 520 { split.setPosition(split.bounds.width - 340, ofDividerAt: 0) }
            }
        }
    }

    @objc func toggleStatusBarAction(_ sender: Any?) {
        statusBar.isHidden.toggle()
        UserDefaults.standard.set(!statusBar.isHidden, forKey: "lbl.statusBar")
    }

    // MARK: - Validation

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(toggleStatusBarAction(_:)):
            item.title = statusBar.isHidden ? L("Show Status Bar") : L("Hide Status Bar")
            return true
        case #selector(toggleInspectorAction(_:)):
            item.title = inspector.isHidden ? L("Show Inspector") : L("Hide Inspector")
            return true
        case #selector(deleteElementAction(_:)), #selector(duplicateElementAction(_:)),
             #selector(bringToFrontAction(_:)), #selector(bringForwardAction(_:)), #selector(sendBackwardAction(_:)), #selector(sendToBackAction(_:)):
            return selectedElement != nil
        case #selector(groupAction(_:)): return selection.count > 1
        case #selector(ungroupAction(_:)): return selection.contains { file.model.element($0)?.group.isEmpty == false }
        case #selector(toggleUsedAction(_:)):
            item.state = markingUsed ? .on : .off
            return file.model.output.target == "sheet"
        case #selector(clearUsedAction(_:)): return !file.model.output.used.isEmpty
        case #selector(exportPrinterFileAction(_:)): return file.model.output.target == "roll"
        case #selector(exportLabelPNGAction(_:)): return selectedLabel != nil
        case #selector(previousPageAction(_:)): return page > 0
        case #selector(nextPageAction(_:)): return page + 1 < (report?.pages ?? 1)
        case #selector(testSheetAction(_:)): return file.model.output.target == "sheet"
        default: return true
        }
    }

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
        if item.action == #selector(testSheetAction(_:)) { return file.model.output.target == "sheet" }
        return true
    }

    func windowWillClose(_ notification: Notification) {
        pendingRender?.cancel()
        activeRender?.cancel()
        generation += 1
        if NSDocumentController.shared.documents.count <= 1 {
            DispatchQueue.main.async { if NSDocumentController.shared.documents.isEmpty { AppDelegate.shared?.showGallery() } }
        }
    }
}
