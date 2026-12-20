import AppKit
import Shared

enum ViewMode: Int {
    case normal, outline, sorter, notesPage, master
}

final class DeckWindowController: NSWindowController, NSWindowDelegate, NSMenuItemValidation, NSToolbarItemValidation, NSSplitViewDelegate {
    /// The toolbar's Play starts at the selected slide (⌥⌘P in the menu still plays from the start).
    static let playHere: Command = {
        var command = Cmd.playCurrent
        command.label = L("Play")
        command.toolTip = L("Play the slide show from the current slide")
        return command
    }()
    var doc: PresentationDocument? { document as? PresentationDocument }
    var deck: Deck { doc?.deck ?? Deck.makeDefault() }

    /// Current slide (index) and selected object ids on it.
    var current = 0
    var selection: [Int] = [] { didSet { if selection != oldValue { selectionChanged() } } }
    private(set) var mode: ViewMode = .normal
    /// Slides selected in the sidebar / sorter (always contains `current`).
    var slideSelection: IndexSet = [0]
    var snapToGuides = true

    let splitController = NSSplitViewController()
    private(set) lazy var thumbnails = ThumbnailsController(owner: self)
    private(set) lazy var inspector = InspectorController(owner: self)
    let canvas = SlideCanvas()
    let canvasScroll = NSScrollView()
    let notesView = NotesTextView()
    private let notesScroll = NSScrollView()
    let contentSplit = NSSplitView()
    let contentBox = NSView()
    private(set) lazy var sorter = SorterView(owner: self)
    private let sorterScroll = NSScrollView()
    private(set) lazy var outline = OutlineEditor(owner: self)
    private let outlineScroll = NSScrollView()
    private(set) lazy var notesPage = NotesPageView(owner: self)
    private let notesPageScroll = NSScrollView()
    let banner = BannerView()
    /// Suite status bar: the slide's layout on the left, zoom on the right (% fits the slide).
    let statusBar = StatusBar42()
    let layoutValue = StatusValue("", toolTip: L("Layout"))
    /// Status bar (approved 2026-12-08): "Slide 3 of 8", theme, Notes (click shows/hides them); right — Normal | Sorter.
    let slideValue = StatusValue("", toolTip: L("Current slide"))
    let themeValue = StatusValue("", toolTip: L("Theme"))
    let notesValue = StatusValue(L("Notes"), toolTip: L("Show or hide the speaker notes"))
    let viewSwitch = NSSegmentedControl()
    /// Master view: nil = the slide master, else the layout being edited.
    var masterSelection: Int?
    /// The open chart data sheet.
    var chartEditor: ChartDataEditor?
    private var sidebarItem: NSSplitViewItem!
    private var notesCollapsedBeforeHide = false
    private var inspectorHiddenBeforeHide = true
    var panelsHidden = false
    lazy var finder = FindController(owner: self)
    lazy var formatBar = FormatBar(owner: self)
    private(set) lazy var insertStrip = Self.makeInsertStrip(owner: self)
    let toolbarController: ToolbarController
    /// Slides | Animation | Rehearse in the title bar.
    let modeSwitch: NSSegmentedControl
    /// The dark stage behind the slide (sorter, notes page and canvas).
    static let stageColor = NSColor(calibratedWhite: 0.075, alpha: 1)
    /// Format of the selection floats next to it (Apple system); View › Format Bar turns it off.
    var formatBarEnabled = true
    /// Floating inspector card (hidden by default; ⌥⌘I).
    let inspectorCard = NSView()
    var insertDockConstraints: [NSLayoutConstraint] = []
    var formatDockConstraints: [NSLayoutConstraint] = []
    /// The inspector card's bottom margin; raised above the insert dock when the dock cannot fit to the card's left.
    var inspectorBottom: NSLayoutConstraint?
    /// Notes collapse to one line under the slide and open while they are edited.
    static let notesLineHeight: CGFloat = 40
    static let notesOpenHeight: CGFloat = 150

    init() {
        let shapeButton = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 48, height: 28), pullsDown: true)
        let newSlideButton = NSPopUpButton(frame: NSRect(x: 0, y: 0, width: 48, height: 28), pullsDown: true)
        let modeSwitch = NSSegmentedControl(labels: [L("Slides"), L("Animation"), L("Rehearse")], trackingMode: .selectOne, target: nil, action: nil)
        // Apple system (2026-12-19, PPT42 sketch): the title bar holds the name and save state, the mode switch
        // (Slides / Animation / Rehearse), Commands and the inspector. Inserting lives in the dock with ▶ Show;
        // the previous toolbar items stay available in Customize Toolbar.
        toolbarController = ToolbarController(identifier: "PPT42.toolbar.stage2", elements: [
            .toggleSidebar, .sidebarSeparator,
            .flexibleSpace,
            .view(id: "mode", label: L("Work Mode"), modeSwitch),
            .flexibleSpace,
            .command(Cmd.inspector),
        ], optional: [
            .command(Self.commands),
            .view(id: "newSlide", label: L("Slide"), newSlideButton),
            .labeledMenu(id: "insert", label: L("Insert"), symbol: "plus", toolTip: L("Insert"),
                         [Cmd.textBox, Cmd.image, Cmd.table, Cmd.chart, Cmd.media, nil, Cmd.slideNumber, Cmd.date, nil, Cmd.stamps]),
            .command(Cmd.commentButton),
            .primaryMenu(Self.playHere, [Cmd.play, Cmd.playPresenter, Cmd.rehearse, nil, Cmd.playInWindow]),
            .search(id: "search", placeholder: L("Search"), action: #selector(searchChanged(_:))),
            .share,
            .view(id: "shape", label: L("Shape"), shapeButton),
            .command(Cmd.formatBar), .command(Cmd.textBox), .command(Cmd.image), .command(Cmd.table), .command(Cmd.play),
        ])
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1280, height: 820),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.minSize = NSSize(width: 820, height: 520)
        window.toolbarStyle = .unified
        // The slide glows on a dark stage, like IMG42's video player.
        window.appearance = NSAppearance(named: .darkAqua)
        window.backgroundColor = Self.stageColor
        self.modeSwitch = modeSwitch
        super.init(window: window)
        window.delegate = self
        shouldCascadeWindows = true
        configureModeSwitch()
        configurePopups(shape: shapeButton, newSlide: newSlideButton)
        setupContent()
        window.toolbar = toolbarController.toolbar
        // The mode switch sits in the middle of the title bar, as in DOC42 and XLS42.
        window.toolbar?.centeredItemIdentifiers = [NSToolbarItem.Identifier("mode")]
        window.addTitlebarAccessoryViewController(insertStrip)
        window.addTitlebarAccessoryViewController(formatBar.strip)
        if PresentationDocument.testMode {
            // Test runs leave the saved window frame alone (and do not activate the app).
            window.center()
        } else {
            window.setFrameAutosaveName("PPT42.window")
            if window.frame.width < 900 { window.setContentSize(NSSize(width: 1280, height: 820)); window.center() }
        }
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var document: AnyObject? {
        didSet {
            guard let doc else { return }
            doc.onChange = { [weak self] old in self?.deckChanged(from: old) }
            doc.currentState = { [weak self] in EditState(slide: self?.current ?? 0, selection: self?.selection ?? []) }
            doc.restoreState = { [weak self] s in self?.restore(s) }
            current = 0
            slideSelection = [0]
            reloadAll()
            updateBanner()
        }
    }

    // MARK: - Layout

    private func configurePopups(shape: NSPopUpButton, newSlide: NSPopUpButton) {
        func style(_ b: NSPopUpButton, symbol: String, tip: String) {
            b.bezelStyle = .toolbar
            b.imagePosition = .imageOnly
            (b.cell as? NSPopUpButtonCell)?.arrowPosition = .arrowAtBottom
            b.toolTip = tip
            let first = NSMenuItem(title: "", action: nil, keyEquivalent: "")
            first.image = NSImage.suite(symbol, tip)
            b.menu?.addItem(first)
            b.translatesAutoresizingMaskIntoConstraints = false
            b.widthAnchor.constraint(equalToConstant: 48).isActive = true
        }
        style(shape, symbol: "square.on.circle", tip: L("Insert a shape"))
        for item in Shapes.menuItems(action: #selector(insertShapeAction(_:)), target: nil) { shape.menu?.addItem(item) }
        style(newSlide, symbol: "plus.rectangle.on.rectangle", tip: L("Add a slide (choose a layout)"))
        newSlide.menu?.delegate = self
        newSlide.menu?.identifier = NSUserInterfaceItemIdentifier("toolbarNewSlide")
    }

    private func setupContent() {
        // Canvas in a scroll view (zoom), notes under it.
        canvas.owner = self
        canvasScroll.documentView = canvas
        canvasScroll.hasVerticalScroller = true
        canvasScroll.hasHorizontalScroller = true
        canvasScroll.autohidesScrollers = true
        canvasScroll.drawsBackground = true
        canvasScroll.backgroundColor = Self.stageColor
        canvasScroll.contentView.postsBoundsChangedNotifications = true
        // Scrolling or zooming the stage keeps the format card next to the selection.
        NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: canvasScroll.contentView, queue: .main) { [weak self] _ in
            self?.placeFormatDock()
        }
        notesView.owner = self
        notesScroll.documentView = notesView
        notesScroll.hasVerticalScroller = true
        notesScroll.autohidesScrollers = true
        notesScroll.drawsBackground = true
        notesView.minSize = NSSize(width: 0, height: 0)
        notesView.maxSize = NSSize(width: CGFloat.greatestFiniteMagnitude, height: .greatestFiniteMagnitude)
        notesView.isVerticallyResizable = true
        notesView.autoresizingMask = [.width]
        notesView.textContainer?.widthTracksTextView = true
        contentSplit.isVertical = false
        contentSplit.dividerStyle = .thin
        contentSplit.delegate = self
        contentSplit.addArrangedSubview(canvasScroll)
        contentSplit.addArrangedSubview(notesScroll)
        contentSplit.setHoldingPriority(.defaultLow, forSubviewAt: 0)
        contentSplit.setHoldingPriority(.defaultHigh, forSubviewAt: 1)
        contentSplit.autosaveName = "PPT42.notesSplit.stage"

        for (scroll, view) in [(sorterScroll, sorter as NSView), (outlineScroll, outline as NSView), (notesPageScroll, notesPage as NSView)] {
            scroll.documentView = view
            scroll.hasVerticalScroller = true
            scroll.autohidesScrollers = true
            scroll.drawsBackground = true
            scroll.backgroundColor = Self.stageColor
        }
        outlineScroll.backgroundColor = .textBackgroundColor
        outline.configure(in: outlineScroll)

        banner.isHidden = true
        for v in [slideValue, themeValue, layoutValue, notesValue] { statusBar.leading.addArrangedSubview(v) }
        themeValue.onClick = { [weak self] _ in self?.showInspector(true, tab: InspectorController.documentTab) }
        layoutValue.onClick = { [weak self] _ in self?.showInspector(true, tab: 0) }
        notesValue.onClick = { [weak self] _ in self?.toggleNotesAction(nil) }
        slideValue.identifier = NSUserInterfaceItemIdentifier("PPT42.status.slide")
        notesValue.identifier = NSUserInterfaceItemIdentifier("PPT42.status.notes")
        viewSwitch.segmentCount = 2
        for (i, (symbol, tip)) in [("rectangle.on.rectangle", L("Normal")), ("square.grid.3x2", L("Slide Sorter"))].enumerated() {
            viewSwitch.setImage(Theme42.symbol(symbol, size: 11), forSegment: i)
            viewSwitch.setToolTip(tip, forSegment: i)
            viewSwitch.setWidth(26, forSegment: i)
        }
        viewSwitch.trackingMode = .selectOne
        viewSwitch.controlSize = .mini
        viewSwitch.segmentStyle = .texturedRounded
        viewSwitch.selectedSegment = 0
        viewSwitch.identifier = NSUserInterfaceItemIdentifier("PPT42.viewSwitch")
        viewSwitch.setAccessibilityLabel(L("View"))
        viewSwitch.target = self
        viewSwitch.action = #selector(viewSwitchChanged(_:))
        statusBar.accessories.addArrangedSubview(viewSwitch)
        statusBar.zoom.setRange(0.1, 8)
        statusBar.zoom.onChange = { [weak self] z in self?.canvas.zoom = z }
        statusBar.zoom.onFit = { [weak self] in self?.zoomFitAction(nil) }
        statusBar.isHidden = UserDefaults.standard.object(forKey: "ppt.statusBar") as? Bool == false
        let stack = NSStackView(views: [banner, contentBox, statusBar])
        stack.orientation = .vertical
        stack.spacing = 0
        stack.setHuggingPriority(.defaultHigh, for: .vertical)
        banner.heightAnchor.constraint(equalToConstant: Theme42.bannerHeight).isActive = true
        let content = NSViewController()
        content.view = stack
        stack.translatesAutoresizingMaskIntoConstraints = false
        banner.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        contentBox.translatesAutoresizingMaskIntoConstraints = false
        contentBox.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        statusBar.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true
        statusBar.heightAnchor.constraint(equalToConstant: StatusBar42.height).isActive = true
        stack.widthAnchor.constraint(greaterThanOrEqualToConstant: 420).isActive = true
        install(contentSplit)

        sidebarItem = NSSplitViewItem(sidebarWithViewController: thumbnails)
        sidebarItem.minimumThickness = 150
        sidebarItem.maximumThickness = 320
        sidebarItem.canCollapse = true
        let main = NSSplitViewItem(viewController: content)
        main.minimumThickness = 420
        // The inspector is a glass card floating over the stage (Apple system): it does not squeeze the slide.
        splitController.splitViewItems = [sidebarItem, main]
        splitController.splitView.autosaveName = "PPT42.split.stage"
        window?.contentViewController = splitController
        sidebarItem.preferredThicknessFraction = 0.15
        installInspectorCard(in: stack)
        // The slide, not the notes line, takes the keyboard first (focused notes open to their full height).
        window?.initialFirstResponder = canvas
        notesScroll.backgroundColor = Self.notesColor
        notesView.backgroundColor = Self.notesColor
    }

    static let notesColor = NSColor(calibratedWhite: 0.11, alpha: 1)
    static let inspectorCardWidth: CGFloat = 300

    private func installInspectorCard(in host: NSView) {
        let card = inspectorCard
        card.identifier = NSUserInterfaceItemIdentifier("PPT42.inspectorCard")
        card.translatesAutoresizingMaskIntoConstraints = false
        card.wantsLayer = true
        card.shadow = {
            let s = NSShadow()
            s.shadowColor = NSColor.black.withAlphaComponent(0.45)
            s.shadowBlurRadius = 18
            s.shadowOffset = NSSize(width: 0, height: -6)
            return s
        }()
        card.isHidden = true
        let body = inspector.view
        body.translatesAutoresizingMaskIntoConstraints = false
        card.addSubview(body)
        host.addSubview(card, positioned: .above, relativeTo: nil)
        let bottom = card.bottomAnchor.constraint(equalTo: contentBox.bottomAnchor, constant: -12)
        inspectorBottom = bottom
        NSLayoutConstraint.activate([
            bottom,
            body.leadingAnchor.constraint(equalTo: card.leadingAnchor), body.trailingAnchor.constraint(equalTo: card.trailingAnchor),
            body.topAnchor.constraint(equalTo: card.topAnchor), body.bottomAnchor.constraint(equalTo: card.bottomAnchor),
            card.trailingAnchor.constraint(equalTo: host.trailingAnchor, constant: -12),
            card.topAnchor.constraint(equalTo: host.safeAreaLayoutGuide.topAnchor, constant: 12),
            card.widthAnchor.constraint(equalToConstant: Self.inspectorCardWidth),
        ])
    }

    override func showWindow(_ sender: Any?) {
        super.showWindow(sender)
        // Narrow windows (long Russian labels): the sidebar button and the main inserts stay, Format/Inspector go to » first.
        for item in window?.toolbar?.items ?? [] {
            switch item.itemIdentifier.rawValue {
            case NSToolbarItem.Identifier.toggleSidebar.rawValue, "newSlide": item.visibilityPriority = .high
            case Cmd.formatBar.id, Cmd.inspector.id, Cmd.table.id: item.visibilityPriority = .low
            default: break
            }
            // The system label ("Sidebar") matches PDF42 and Finder.
            if item.itemIdentifier == .toggleSidebar { item.visibilityPriority = .user }
        }
        window?.layoutIfNeeded()
        setNotesHeight(Self.notesLineHeight)
        arrangeDocks()
        // Notes start as one line under the slide, whatever split the window was restored with.
        DispatchQueue.main.async { [weak self] in self?.foldNotesToLine() }
        if let split = splitController.splitView as NSSplitView?, sidebarItem.viewController.view.frame.width < 170 {
            split.setPosition(190, ofDividerAt: 0)
        }
    }

    /// Notes pane height on open (unless the saved split is reasonable).
    func setNotesHeight(_ h: CGFloat) {
        contentSplit.layoutSubtreeIfNeeded()
        let total = contentSplit.bounds.height
        guard total > 200, !contentSplit.isSubviewCollapsed(notesScroll) else { return }
        if notesScroll.frame.height < h || notesScroll.frame.height > min(total * 0.35, Self.notesOpenHeight) { contentSplit.setPosition(total - h, ofDividerAt: 0) }
    }

    private func install(_ view: NSView) {
        contentBox.subviews.forEach { $0.removeFromSuperview() }
        view.translatesAutoresizingMaskIntoConstraints = false
        contentBox.addSubview(view)
        NSLayoutConstraint.activate([
            view.leadingAnchor.constraint(equalTo: contentBox.leadingAnchor), view.trailingAnchor.constraint(equalTo: contentBox.trailingAnchor),
            view.topAnchor.constraint(equalTo: contentBox.topAnchor), view.bottomAnchor.constraint(equalTo: contentBox.bottomAnchor),
        ])
    }

    func splitView(_ splitView: NSSplitView, canCollapseSubview subview: NSView) -> Bool { subview === notesScroll }

    func splitView(_ splitView: NSSplitView, constrainMaxCoordinate proposedMaximumPosition: CGFloat, ofSubviewAt dividerIndex: Int) -> CGFloat {
        min(proposedMaximumPosition, splitView.bounds.height - 40)
    }

    func splitView(_ splitView: NSSplitView, constrainMinCoordinate proposedMinimumPosition: CGFloat, ofSubviewAt dividerIndex: Int) -> CGFloat {
        max(proposedMinimumPosition, 160)
    }

    // MARK: - State

    var currentSlide: Slide? { deck.slides.indices.contains(current) ? deck.slides[current] : nil }

    /// The slide shown in the canvas: the real one, or the master sample in master view.
    var displayedSlide: Slide {
        if mode == .master { return MasterView.sampleSlide(deck: deck, layout: editedLayout) }
        return currentSlide ?? Slide(layout: 0)
    }

    var selectedObjects: [SlideObject] {
        let s = displayedSlide
        return selection.compactMap { id in s.objects.first { $0.id == id } }
    }

    func select(slide index: Int, extend: Bool = false) {
        commitEditing()
        doc?.endSilentEdit()
        let n = deck.slides.count
        guard n > 0 else { current = 0; return }
        let i = min(max(0, index), n - 1)
        if i != current { selection = [] }
        current = i
        if !extend { slideSelection = [i] } else { slideSelection.insert(i) }
        thumbnails.syncSelection()
        sorter.needsDisplay = true
        canvas.slideChanged()
        notesView.load()
        notesPage.reload()
        inspector.reload()
        updateTitle()
    }

    private func restore(_ s: EditState) {
        current = min(max(0, s.slide), max(0, deck.slides.count - 1))
        slideSelection = [current]
        selection = s.selection.filter { id in displayedSlide.object(id) != nil }
        thumbnails.syncSelection()
        canvas.slideChanged()
        notesView.load()
        notesPage.reload()
        sorter.needsDisplay = true
        inspector.reload()
        formatBar.sync()
        updateTitle()
    }

    private func selectionChanged() {
        canvas.needsDisplay = true
        inspector.followSelection(empty: selection.isEmpty)
        inspector.reload()
        formatBar.sync()
        placeFormatDock()
    }

    /// Commits the text being edited (before saving, switching slides…).
    func commitEditing() {
        canvas.editor.end()
        if outline.hasPendingChanges { outline.apply() }
    }

    private func deckChanged(from old: Deck) {
        if current >= deck.slides.count { current = max(0, deck.slides.count - 1) }
        slideSelection = slideSelection.filteredIndexSet { $0 < deck.slides.count }
        if slideSelection.isEmpty { slideSelection = [current] }
        selection = selection.filter { displayedSlide.object($0) != nil }
        thumbnails.deckChanged(from: old)
        canvas.deckChanged()
        sorter.deckChanged()
        notesPage.reload()
        if !notesView.isEditing { notesView.load() }
        if mode == .outline, !outline.isEditing { outline.reload() }
        inspector.reload()
        formatBar.sync()
        // Moving, resizing or retyping the selection moves the format card with it.
        placeFormatDock()
        updateTitle()
    }

    private func reloadAll() {
        thumbnails.reload()
        canvas.slideChanged()
        sorter.deckChanged()
        notesView.load()
        outline.reload()
        notesPage.reload()
        inspector.reload()
        formatBar.sync()
        updateTitle()
    }

    func updateTitle() {
        let n = deck.slides.count
        var sub = n == 0 ? L("No slides") : L("Slide %d of %d", current + 1, n)
        switch mode {
        case .master: sub = L("Master") + " · " + MasterView.label(deck: deck, layout: editedLayout)
        case .outline: sub = L("Outline") + " · " + sub
        case .sorter: sub = L("Slide Sorter") + " · " + sub
        case .notesPage: sub = L("Notes Page") + " · " + sub
        case .normal: if currentSlide?.hidden == true { sub += " · " + L("Hidden") }
        }
        if let doc, doc.fileURL != nil || doc.isDocumentEdited {
            sub += " · " + (doc.isDocumentEdited ? L("Edited") : L("Saved"))
        }
        window?.subtitle = sub
        syncStatusBar()
        syncModeSwitch()
    }

    /// Status bar values: the current slide's layout and the canvas zoom.
    func syncStatusBar() {
        guard !statusBar.isHidden else { return }
        layoutValue.stringValue = currentSlide.map { MasterView.label(deck: deck, layout: $0.layout) } ?? ""
        slideValue.stringValue = deck.slides.isEmpty ? "" : L("Slide %d of %d", current + 1, deck.slides.count)
        themeValue.stringValue = L(deck.theme.name)
        notesValue.textColor = notesShown ? .controlAccentColor : .secondaryLabelColor
        viewSwitch.selectedSegment = mode == .sorter ? 1 : mode == .normal ? 0 : -1
        statusBar.zoom.setZoom(canvas.scale)
        statusBar.zoom.isHidden = mode != .normal
    }

    @objc private func viewSwitchChanged(_ sender: NSSegmentedControl) { setMode(sender.selectedSegment == 1 ? .sorter : .normal) }

    @objc func toggleStatusBarAction(_ sender: Any?) {
        statusBar.isHidden.toggle()
        UserDefaults.standard.set(!statusBar.isHidden, forKey: "ppt.statusBar")
        syncStatusBar()
    }

    private func updateBanner() {
        let lost = deck.slides.flatMap { $0.objects }.contains { $0.unsupported != nil }
        if lost {
            banner.show(.warning, L("Some objects (OLE objects, SmartArt without a drawing) are shown as placeholders and are not saved."))
        } else {
            banner.hide()
        }
    }

    // MARK: - Mode

    func setMode(_ m: ViewMode) {
        commitEditing()
        if mode == .outline { outline.apply() }
        doc?.endSilentEdit()
        let wasMaster = mode == .master
        mode = m
        selection = []
        formatBar.sync()
        if (m == .master) != wasMaster {
            if m == .master { masterSelection = nil }
            thumbnails.reload()
        }
        switch m {
        case .normal, .master: install(contentSplit)
        case .outline:
            install(outlineScroll)
            outline.reload()
            window?.makeFirstResponder(outline)
        case .sorter:
            install(sorterScroll)
            sorter.deckChanged()
            window?.makeFirstResponder(sorter)
        case .notesPage:
            install(notesPageScroll)
            notesPage.reload()
        }
        canvas.slideChanged()
        if m == .normal || m == .master { window?.makeFirstResponder(canvas) }
        inspector.reload()
        updateTitle()
        arrangeDocks()
    }

    // MARK: - Panels

    var notesShown: Bool { !contentSplit.isSubviewCollapsed(notesScroll) }

    func setNotesShown(_ shown: Bool) {
        if shown {
            notesScroll.isHidden = false
            contentSplit.setPosition(contentSplit.bounds.height - (notesView.isEditing ? Self.notesOpenHeight : Self.notesLineHeight), ofDividerAt: 0)
        } else {
            contentSplit.setPosition(contentSplit.bounds.height, ofDividerAt: 0)
        }
        contentSplit.adjustSubviews()
        canvas.updateFrame()
        syncStatusBar()
        arrangeDocks()
    }

    func foldNotesToLine() {
        guard notesShown, !notesView.isEditing, window?.firstResponder !== notesView else { return }
        contentSplit.layoutSubtreeIfNeeded()
        contentSplit.setPosition(contentSplit.bounds.height - Self.notesLineHeight, ofDividerAt: 0)
        canvas.updateFrame()
    }

    /// Notes open while edited and fold back to one line afterwards (the user's own taller split is kept).
    func notesEditingChanged(_ editing: Bool) {
        guard notesShown, mode == .normal else { return }
        let h = notesScroll.frame.height
        if editing, h < Self.notesOpenHeight {
            contentSplit.setPosition(contentSplit.bounds.height - Self.notesOpenHeight, ofDividerAt: 0)
        } else if !editing, abs(h - Self.notesOpenHeight) < 2 {
            contentSplit.setPosition(contentSplit.bounds.height - Self.notesLineHeight, ofDividerAt: 0)
        }
        canvas.updateFrame()
    }

    var inspectorShown: Bool { !inspectorCard.isHidden }

    func showInspector(_ show: Bool, tab: Int? = nil) {
        if let tab { inspector.select(tab: tab) }
        if inspectorCard.isHidden == show {
            inspectorCard.isHidden = !show
            if show, !NSWorkspace.shared.accessibilityDisplayShouldReduceMotion {
                inspectorCard.alphaValue = 0
                NSAnimationContext.runAnimationGroup { $0.duration = 0.15; inspectorCard.animator().alphaValue = 1 }
            }
        }
        inspector.reload()
        syncModeSwitch()
        // The slide fits and centres in the stage left of the inspector card (card width + its trailing margin; the
        // canvas adds the same margin on either side of the slide).
        canvas.rightReserve = show ? Self.inspectorCardWidth + 12 : 0
        // The insert dock and the format card keep clear of the inspector card.
        arrangeDocks()
    }

    @objc func toggleAllPanelsAction(_ sender: Any?) {
        Panels.toggleAll(in: window) { [self] hide in
            if hide {
                notesCollapsedBeforeHide = !notesShown
                inspectorHiddenBeforeHide = !inspectorShown
                if notesShown { setNotesShown(false) }
                if inspectorShown { showInspector(false) }
                panelsHidden = true
            } else {
                if !notesCollapsedBeforeHide { setNotesShown(true) }
                if !inspectorHiddenBeforeHide { showInspector(true) }
                panelsHidden = false
            }
            arrangeDocks()
        }
    }

    func window(_ window: NSWindow, willUseFullScreenPresentationOptions proposedOptions: NSApplication.PresentationOptions = []) -> NSApplication.PresentationOptions {
        Panels.fullScreenOptions
    }

    func windowWillClose(_ notification: Notification) {
        if SlideShowController.current?.owner === self { SlideShowController.current?.end() }
    }

    func windowDidResize(_ notification: Notification) {
        canvas.updateFrame()
        placeFormatDock()
    }

    func splitViewDidResizeSubviews(_ notification: Notification) {
        canvas.updateFrame()
        placeFormatDock()
    }

    func windowDidResignKey(_ notification: Notification) {
        doc?.endSilentEdit()
    }

    // MARK: - Validation

    var isEditingText: Bool { canvas.editor.isActive }

    var canvasFocused: Bool {
        guard let r = window?.firstResponder else { return false }
        return r === canvas || r === thumbnails.table || r === sorter || r === window
    }

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
        validate(item.action, tag: item.tag)
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        let ok = validate(item.action, tag: item.tag)
        let firstObject = selectedObjects.first
        switch item.action {
        case #selector(toggleAllPanelsAction(_:)):
            item.title = Panels.allHidden(in: window) ? L("Show All Panels") : L("Hide All Panels")
        case #selector(viewModeAction(_:)): item.state = item.tag == mode.rawValue ? .on : .off
        case #selector(toggleNotesAction(_:)): item.state = notesShown ? .on : .off
        case #selector(toggleStatusBarAction(_:)): item.title = statusBar.isHidden ? L("Show Status Bar") : L("Hide Status Bar")
        case #selector(toggleInspectorAction(_:)): item.state = inspectorShown ? .on : .off
        case #selector(toggleFormatBarAction(_:)): item.state = formatBarEnabled ? .on : .off
        case #selector(toggleGuidesAction(_:)): item.state = snapToGuides ? .on : .off
        case #selector(hideSlideAction(_:)): item.state = currentSlide?.hidden == true ? .on : .off
        case #selector(layoutAction(_:)): item.state = currentSlide?.layout == item.tag ? .on : .off
        case #selector(transitionAction(_:)): item.state = TransitionKind.allCases.firstIndex(of: currentSlide?.transition.kind ?? .none) == item.tag ? .on : .off
        case #selector(slideSizeAction(_:)):
            let r = deck.size.width / deck.size.height
            item.state = (item.tag == 0 ? abs(r - 16.0 / 9) < 0.02 : abs(r - 4.0 / 3) < 0.02) ? .on : .off
        case #selector(themeAction(_:)): item.state = Themes.all[item.tag].theme.name == deck.theme.name ? .on : .off
        case #selector(boldAction(_:)): item.state = currentRunProps.bold == true ? .on : .off
        case #selector(italicAction(_:)): item.state = currentRunProps.italic == true ? .on : .off
        case #selector(underlineAction(_:)): item.state = currentRunProps.underline == true ? .on : .off
        case #selector(strikeAction(_:)): item.state = currentRunProps.strike == true ? .on : .off
        case #selector(alignTextAction(_:)): item.state = (TextAlign.allCases.firstIndex(of: currentLevelStyle.align ?? .left) ?? 0) == item.tag ? .on : .off
        case #selector(bulletsAction(_:)):
            let k = currentLevelStyle.bullet?.kind ?? Bullet.Kind.none
            item.state = (k == .none ? 0 : k == .char ? 1 : 2) == item.tag ? .on : .off
        case #selector(anchorAction(_:)):
            let a = firstObject?.text?.anchor ?? .top
            item.state = (a == .top ? 0 : a == .middle ? 1 : 2) == item.tag && firstObject?.text != nil ? .on : .off
        default: break
        }
        return ok
    }

    func validate(_ action: Selector?, tag: Int) -> Bool {
        let normal = mode == .normal
        let editable = mode == .normal || mode == .master
        let hasSel = !selection.isEmpty
        switch action {
        case #selector(newLayoutAction(_:)): return mode == .master
        case #selector(duplicateLayoutAction(_:)), #selector(renameLayoutAction(_:)), #selector(insertPlaceholderAction(_:)): return editedLayout != nil
        case #selector(deleteLayoutAction(_:)): return editedLayout != nil && deck.layouts.count > 1
        case #selector(deleteAction(_:)):
            if isEditingText { return false }
            if editedLayout != nil { return hasSel }
            if mode == .sorter || window?.firstResponder === thumbnails.table { return deck.slides.count > 0 }
            return hasSel && canvasFocused && normal
        case #selector(duplicateAction(_:)):
            return !isEditingText && (hasSel && normal || mode == .sorter || window?.firstResponder === thumbnails.table)
        case #selector(groupAction(_:)): return normal && selection.count > 1 && !isEditingText
        case #selector(ungroupAction(_:)): return normal && selectedObjects.contains { $0.kind == .group } && !isEditingText
        case #selector(convertToShapesAction(_:)): return normal && selectedObjects.contains { $0.diagram != nil } && !isEditingText
        case #selector(arrangeAction(_:)): return normal && hasSel && !isEditingText
        case #selector(alignObjectsAction(_:)): return normal && hasSel
        case #selector(distributeAction(_:)): return normal && selection.count > 2
        case #selector(newSlideAction(_:)), #selector(newSlideWithLayoutAction(_:)), #selector(duplicateSlideAction(_:)): return mode != .master
        case #selector(deleteSlideAction(_:)): return mode != .master && deck.slides.count > 0
        case #selector(insertTextBoxAction(_:)), #selector(insertShapeAction(_:)), #selector(insertShapeMenuAction(_:)),
             #selector(insertImageAction(_:)), #selector(insertTableAction(_:)), #selector(showStampsAction(_:)),
             #selector(insertSlideNumberAction(_:)), #selector(insertDateAction(_:)), #selector(insertChartAction(_:)), #selector(insertMediaAction(_:)), #selector(insertCommentAction(_:)):
            return normal && deck.slides.count > 0
        case #selector(tableRowAction(_:)), #selector(tableColumnAction(_:)):
            return normal && selectedObjects.count == 1 && selectedObjects.first?.kind == .table
        case #selector(boldAction(_:)), #selector(italicAction(_:)), #selector(underlineAction(_:)), #selector(strikeAction(_:)),
             #selector(biggerAction(_:)), #selector(smallerAction(_:)), #selector(baselineAction(_:)), #selector(clearFormattingAction(_:)),
             #selector(alignTextAction(_:)), #selector(bulletsAction(_:)), #selector(indentAction(_:)), #selector(lineSpacingAction(_:)), #selector(anchorAction(_:)):
            return editable && (isEditingText || selectedObjects.contains { $0.text != nil || $0.kind == .table })
        case #selector(layoutAction(_:)), #selector(hideSlideAction(_:)), #selector(transitionAction(_:)), #selector(backgroundAction(_:)):
            return mode != .master && currentSlide != nil
        case #selector(playAction(_:)), #selector(playCurrentAction(_:)), #selector(rehearseAction(_:)), #selector(playInWindowAction(_:)):
            return deck.slides.contains { !$0.hidden } && SlideShowController.current == nil
        case #selector(findNextAction(_:)), #selector(findPreviousAction(_:)): return !finder.query.isEmpty
        case #selector(zoomInAction(_:)), #selector(zoomOutAction(_:)), #selector(zoomFitAction(_:)), #selector(actualSizeAction(_:)): return editable || mode == .sorter
        case #selector(toggleNotesAction(_:)): return normal
        default: return true
        }
    }
}

extension DeckWindowController: PanelHiding {}

extension DeckWindowController: NSMenuDelegate {
    /// Toolbar "New Slide" pull-down: one item per layout.
    func menuNeedsUpdate(_ menu: NSMenu) {
        guard menu.identifier?.rawValue == "toolbarNewSlide" else { return }
        while menu.items.count > 1 { menu.removeItem(at: 1) }
        for (i, layout) in deck.layouts.enumerated() {
            let item = NSMenuItem(title: Themes.displayName(layout), action: #selector(newSlideWithLayoutAction(_:)), keyEquivalent: "")
            item.tag = i
            item.target = self
            item.image = LayoutIcons.icon(layout, deck: deck, width: 64)
            menu.addItem(item)
        }
    }
}

/// Speaker notes under the canvas.
final class NotesTextView: NSTextView, NSTextViewDelegate {
    weak var owner: DeckWindowController?
    private(set) var isEditing = false
    private var loading = false
    private var loadedSlide: UUID?

    convenience init() {
        self.init(frame: NSRect(x: 0, y: 0, width: 400, height: 100))
        isRichText = false
        allowsUndo = true
        font = NSFont(name: "Helvetica Neue", size: 13)
        textContainerInset = NSSize(width: 14, height: 10)
        delegate = self
        drawsBackground = true
        backgroundColor = .textBackgroundColor
        textColor = .textColor
        isAutomaticQuoteSubstitutionEnabled = false
    }

    override func draw(_ dirtyRect: NSRect) {
        super.draw(dirtyRect)
        if string.isEmpty {
            let s = NSAttributedString(string: L("Click to add speaker notes"), attributes: [.font: font ?? .systemFont(ofSize: 13), .foregroundColor: NSColor.placeholderTextColor])
            s.draw(at: NSPoint(x: textContainerInset.width + 5, y: textContainerInset.height))
        }
    }

    func load() {
        guard let owner else { return }
        loading = true
        let text = owner.mode == .master ? "" : owner.currentSlide?.notes ?? ""
        if loadedSlide != owner.currentSlide?.uid || string != text { resetUndoHistory() }
        loadedSlide = owner.currentSlide?.uid
        if string != text { string = text }
        isEditable = owner.mode == .normal && owner.currentSlide != nil
        loading = false
        needsDisplay = true
    }

    /// Local text actions belong to the loaded slide and its current text, never to a replacement document.
    func resetUndoHistory() {
        breakUndoCoalescing()
        privateUndo.removeAllActions()
    }

    func textDidBeginEditing(_ notification: Notification) {
        isEditing = true
        owner?.notesEditingChanged(true)
    }

    override func becomeFirstResponder() -> Bool {
        let ok = super.becomeFirstResponder()
        if ok, isEditable { owner?.notesEditingChanged(true) }
        return ok
    }

    override func resignFirstResponder() -> Bool {
        let ok = super.resignFirstResponder()
        if ok, !isEditing { owner?.notesEditingChanged(false) }
        return ok
    }

    func textDidEndEditing(_ notification: Notification) {
        isEditing = false
        owner?.notesEditingChanged(false)
        owner?.doc?.endSilentEdit(L("Edit Notes"))
    }

    func textDidChange(_ notification: Notification) {
        guard !loading, let owner, owner.currentSlide != nil else { return }
        let i = owner.current
        let text = string
        owner.doc?.silentChange { $0.slides[i].notes = text }
    }

    func undoManager(for view: NSTextView) -> UndoManager? { privateUndo }
    private let privateUndo = UndoManager()
}
