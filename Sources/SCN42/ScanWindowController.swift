import AppKit
import Shared

/// Inspector (approved 2026-12-08): Scan | Page | Document. Scan holds every scanner setting and is open by
/// default; Page the selected page; Document the scans saved so far.
final class InspectorController: NSViewController {
    enum Tab: Int { case scan, page, document }
    let switcher = InspectorTabs([L("Scan"), L("Page"), L("Document")])
    let settings: SettingsPanelController
    let page: PagePanelController
    let history: HistoryPanelController
    private let container = NSView()
    var tab: Tab { Tab(rawValue: switcher.selectedSegment) ?? .scan }
    var showsHistory: Bool { tab == .document }

    init(settings: SettingsPanelController, page: PagePanelController, history: HistoryPanelController) {
        self.settings = settings
        self.page = page
        self.history = history
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func loadView() {
        let root = NSView()
        switcher.onChange = { [weak self] i in self?.show(Tab(rawValue: i) ?? .scan) }
        let below = switcher.pin(in: root)
        container.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(container)
        NSLayoutConstraint.activate([
            container.topAnchor.constraint(equalTo: below, constant: 4),
            container.leadingAnchor.constraint(equalTo: root.leadingAnchor), container.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            container.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])
        view = root
        show(.scan)
    }

    func show(history h: Bool) { show(h ? .document : .scan) }

    func show(_ t: Tab) {
        switcher.selectedSegment = t.rawValue
        container.subviews.forEach { $0.removeFromSuperview() }
        let v = t == .document ? history.view : t == .page ? page.view : settings.view
        v.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(v)
        NSLayoutConstraint.activate([
            v.leadingAnchor.constraint(equalTo: container.leadingAnchor), v.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            v.topAnchor.constraint(equalTo: container.topAnchor), v.bottomAnchor.constraint(equalTo: container.bottomAnchor),
        ])
        if t == .document { history.reload() }
        if t == .page { page.update() }
    }
}

/// One scanning window: pages on the left, the big preview in the middle, settings or history on the right.
final class ScanWindowController: NSWindowController, NSWindowDelegate, NSMenuItemValidation, NSToolbarItemValidation {
    let doc = ScanDocument()
    /// Crash recovery of unsaved pages (see Recovery.swift).
    lazy var recovery = RecoveryAutosaver(journal: ScanRecovery.journal) { [weak self] in self?.recoveryCapture() }
    let split = NSSplitViewController()
    let pageList = PageListController()
    let preview = PreviewController()
    let settingsPanel = SettingsPanelController()
    let historyPanel = HistoryPanelController()
    let pagePanel = PagePanelController()
    lazy var inspector = InspectorController(settings: settingsPanel, page: pagePanel, history: historyPanel)
    /// Messages float over the stage as a small card (Toast.swift).
    let banner = ScanToast()
    let statusIcon = NSImageView()
    let statusLabel = NSTextField(labelWithString: "")
    let spinner = NSProgressIndicator()
    let viewSwitch = NSSegmentedControl(labels: [L("Glass"), L("Pages")], trackingMode: .selectOne, target: nil, action: nil)
    let countLabel = NSTextField(labelWithString: "")
    let statusBar = StatusBar42()
    let statusLine = NSBox()
    var sidebarItem: NSSplitViewItem!
    var inspectorItem: NSSplitViewItem!
    lazy var toolbarImpl = ScanToolbar(owner: self)
    /// Apple design (2026-12-19): the dock at the bottom of the stage with the round Scan button.
    let dockScanButton = CaptureButton()
    let keyHint = NSTextField(labelWithString: L("Space — Scan · ⌫ — Delete Page"))
    let presetMenuFiller = PresetMenuFiller()
    lazy var presetMenu: NSMenu = { let m = NSMenu(title: L("Preset")); m.delegate = presetMenuFiller; return m }()
    lazy var dock = makeDock()
    /// The stage pane (preview over the status bar); the dock floats centred over it.
    let stageRoot = NSView()
    var spaceMonitor: Any?

    // Scanning
    var scanner: ScannerBackend?
    var overview: CGImage?
    var areas: [CGRect] = Store.lastAreas
    /// Photo outlines found on the overview (normalised to the glass), one per area; nil for hand-drawn areas.
    var areaQuads: [Quad?] = []
    var showingGlass = false
    var isScanning = false
    var importProgress: Progress?
    var pendingProcessing = 0
    let processQueue = DispatchQueue(label: "scn42.process", qos: .userInitiated)
    var pageWorkGeneration = UUID()
    var acquisitionGeneration = UUID()
    var scanGeneration = UUID()
    var overviewGeneration = UUID()
    var overviewJobGeneration = UUID()
    var windowIsClosed = false
    var preparingSource = false
    var preparedSource: ScanSource?
    private var lastSettingsSource = Store.settings.source
    private var insertionAnchorID: UUID?
    private var insertsBeforeFirst = false
    var insertionIndex: Int? {
        get { insertsBeforeFirst ? -1 : insertionAnchorID.flatMap { id in pages.firstIndex { $0.id == id } } }
        set {
            insertsBeforeFirst = newValue == -1
            insertionAnchorID = newValue.flatMap { pages.indices.contains($0) ? pages[$0].id : nil }
            pageList.insertionIndex = insertionIndex
        }
    }
    var rescanTarget: ScanPage?
    var copierCopies: Int?
    var scannedThisRun: [ScanPage] = []
    var blanksThisRun = 0
    /// Blank pages left out by this scan, kept so that "Restore" can put them back.
    var removedBlanks: [ScanPage] = []
    var scanHadError = false
    var busyText: String?
    var savedURL: URL?
    var saveSheet: SaveSheetController?
    /// Optional execution seam for native print-to-file checks; ordinary windows use AppKit's print UI.
    var printOperationRunner: ((NSPrintOperation, Bool) -> Void)?

    init() {
        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1180, height: 780),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.minSize = NSSize(width: 860, height: 560)
        window.toolbarStyle = .unified
        window.collectionBehavior.insert(.fullScreenPrimary)
        window.title = L("New Scan")
        super.init(window: window)
        window.delegate = self
        shouldCascadeWindows = true
        setupContent()
        window.toolbar = toolbarImpl.toolbar
        window.addTitlebarAccessoryViewController(dock)
        if let floating = dock.dock {
            floating.postsFrameChangedNotifications = true
            NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: floating, queue: .main) { [weak self] _ in
                MainActor.assumeIsolated {
                    self?.homeDock()
                    self?.updateStageInset()
                }
            }
        }
        updateStageInset()
        watchSpaceKey()
        window.setFrameAutosaveName("SCN42.window")
        if window.frame.width < 860 { window.setContentSize(NSSize(width: 1180, height: 780)) }
        window.center()

        doc.onChange = { [weak self] in self?.documentChanged() }
        doc.captureSelection = { [weak self] in
            guard let self else { return [] }
            return self.pageList.selection.compactMap { self.pages.indices.contains($0) ? self.pages[$0].id : nil }
        }
        doc.restoreSelection = { [weak self] ids in
            guard let self else { return }
            let selected = Set(ids)
            self.pageList.select(self.pages.indices.filter { selected.contains(self.pages[$0].id) })
        }
        NotificationCenter.default.addObserver(self, selector: #selector(devicesChanged), name: DeviceManager.changed, object: nil)
        NotificationCenter.default.addObserver(self, selector: #selector(statusChanged(_:)), name: DeviceManager.statusChanged, object: nil)
        devicesChanged()
        refreshPreview()
        updateStatus()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    // MARK: - Layout

    private func setupContent() {
        let main = NSViewController()
        let root = stageRoot
        _ = settingsPanel.view
        _ = preview.view
        // The empty stage explains what to do; Scan, iPhone and Import are in the dock right below, so the
        // stage repeats none of them. The keyboard hint shows here only (polish pass, 2026-12-19).
        addKeyHint(to: preview.empty)

        statusIcon.image = Theme42.symbol("circle.fill", size: 8)
        spinner.style = .spinning
        spinner.controlSize = .small
        spinner.isDisplayedWhenStopped = false
        statusLabel.font = .systemFont(ofSize: 11)
        statusLabel.textColor = .secondaryLabelColor
        statusLabel.lineBreakMode = .byTruncatingTail
        statusLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        countLabel.font = .monospacedDigitSystemFont(ofSize: 11, weight: .regular)
        countLabel.textColor = .secondaryLabelColor
        viewSwitch.controlSize = .small
        viewSwitch.target = self
        viewSwitch.action = #selector(viewSwitched)
        viewSwitch.setToolTip(L("The scanner glass (overview and scan areas)"), forSegment: 0)
        viewSwitch.setToolTip(L("The scanned pages"), forSegment: 1)
        // Suite status bar: scanner state and page count on the left; Glass | Pages and zoom on the right.
        statusBar.leading.spacing = 6
        for v in [statusIcon, spinner, statusLabel] as [NSView] { statusBar.leading.addArrangedSubview(v) }
        statusBar.leading.setCustomSpacing(18, after: statusLabel)
        statusBar.leading.addArrangedSubview(countLabel)
        statusBar.accessories.addArrangedSubview(viewSwitch)
        statusBar.zoom.setRange(0.1, 4)
        statusBar.zoom.onChange = { [weak self] z in self?.preview.setZoomFactor(z) }
        statusBar.zoom.onFit = { [weak self] in
            self?.preview.zoomToFit()
            self?.syncStatusZoom()
        }
        preview.onZoomChange = { [weak self] in self?.syncStatusZoom() }
        preview.scroll.contentView.postsBoundsChangedNotifications = true
        NotificationCenter.default.addObserver(forName: NSView.boundsDidChangeNotification, object: preview.scroll.contentView,
                                               queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.syncStatusZoom() }
        }
        statusLine.boxType = .separator
        statusLine.isHidden = true   // StatusBar42 draws its own top line
        let stack = NSStackView(views: [preview.view, statusBar])
        stack.orientation = .vertical
        stack.spacing = 0
        for v in stack.arrangedSubviews { v.widthAnchor.constraint(equalTo: stack.widthAnchor).isActive = true }
        statusBar.heightAnchor.constraint(equalToConstant: StatusBar42.height).isActive = true
        statusBar.isHidden = UserDefaults.standard.object(forKey: "scn.statusBar") as? Bool == false
        preview.view.setContentHuggingPriority(.defaultLow, for: .vertical)
        stack.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(stack)
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: root.leadingAnchor), stack.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            stack.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor), stack.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            root.widthAnchor.constraint(greaterThanOrEqualToConstant: 380), root.heightAnchor.constraint(greaterThanOrEqualToConstant: 320),
        ])
        main.view = root
        // The stage is dark whatever the system appearance, like a camera's viewfinder; the whole window follows it
        // (canvas SCN42.dc.html) so the title bar, the page strip and the stage read as one dark surface.
        preview.view.appearance = NSAppearance(named: .darkAqua)
        window?.appearance = NSAppearance(named: .darkAqua)
        banner.install(in: preview.view)

        preview.canvas.onAreasChanged = { [weak self] a in
            self?.areas = a
            self?.areaQuads = []
            Store.lastAreas = a
            self?.updateStatus()
        }
        pagePanel.owner = self
        pageList.onSelect = { [weak self] _ in
            guard let self else { return }
            if self.showingGlass && !self.pageList.selection.isEmpty { self.showingGlass = false }
            self.refreshPreview()
            self.pagePanel.update()
        }
        pageList.onMove = { [weak self] rows, to in self?.doc.move(rows, to: to) }
        pageList.onDropFiles = { [weak self] urls, row in self?.importFiles(urls, at: row) }
        settingsPanel.onChange = { [weak self] _ in self?.settingsChanged() }
        settingsPanel.onPreset = { [weak self] i in self?.settingsPanel.choosePreset(i) }

        // Pages collect on the right of the stage (canvas SCN42.dc.html, marker 3), next to the inspector.
        sidebarItem = NSSplitViewItem(viewController: pageList)
        sidebarItem.minimumThickness = 150
        sidebarItem.maximumThickness = 260
        sidebarItem.canCollapse = true
        sidebarItem.holdingPriority = .init(260)
        let mainItem = NSSplitViewItem(viewController: main)
        mainItem.minimumThickness = 380
        inspectorItem = NSSplitViewItem(inspectorWithViewController: inspector)
        inspectorItem.minimumThickness = Theme42.inspectorWidth
        inspectorItem.maximumThickness = 380
        inspectorItem.canCollapse = true
        // Settings are rare: the inspector starts hidden; the dock's Preset and More reach them (Apple design, 2026-12-19).
        inspectorItem.isCollapsed = true
        split.splitViewItems = [mainItem, sidebarItem, inspectorItem]
        contentViewController = split
        window?.setContentSize(NSSize(width: 1180, height: 780))
        DispatchQueue.main.async { [weak self] in
            guard let self else { return }
            self.split.fitInspector(self.inspectorItem)
        }
    }

    // MARK: - State

    var settings: ScanSettings { settingsPanel.settings }
    var pages: [ScanPage] { doc.pages }

    /// Pages the page commands act on: the selection, or the one shown.
    var targetPages: [ScanPage] {
        let sel = pageList.selection.filter { $0 < pages.count }
        if !sel.isEmpty { return sel.map { pages[$0] } }
        return shownPage.map { [$0] } ?? []
    }

    var shownPage: ScanPage? {
        guard !showingGlass else { return nil }
        if let i = pageList.selection.last, i < pages.count { return pages[i] }
        return pages.last
    }

    func documentChanged() {
        pageList.pages = pages
        if let id = insertionAnchorID, !pages.contains(where: { $0.id == id }) { insertionAnchorID = nil }
        pageList.insertionIndex = insertionIndex
        refreshPreview()
        updateStatus()
        window?.isDocumentEdited = doc.isDirty && !pages.isEmpty
        window?.toolbar?.validateVisibleItems()
        recovery.noteChange()
    }

    func settingsChanged() {
        if lastSettingsSource != settings.source {
            lastSettingsSource = settings.source
            overviewGeneration = UUID(); overview = nil; areas = []; areaQuads = []
            Store.lastAreas = []
        }
        prepareScannerSource()
        refreshPreview()
        updateStatus()
    }

    func refreshPreview() {
        if settings.source != .flatbed { showingGlass = false }
        if showingGlass {
            preview.emptyTitle.stringValue = L("Nothing on the glass yet")
            preview.emptyHint.stringValue = L("Press Overview to see what lies on the glass, then drag to mark the parts to scan.")
            preview.show(overview, areas: areas)
        } else {
            preview.emptyTitle.stringValue = scanner == nil ? L("No scanner yet") : L("Put a document on the scanner")
            preview.emptyHint.stringValue = scanner == nil
                ? L("Connect a scanner or turn it on. You can also scan with your iPhone or import images.")
                : L("Press Scan. Every scan adds pages here; save them as one PDF when you are done.")
            preview.show(shownPage?.image)
        }
        dropStalePlacement()
        viewSwitch.selectedSegment = showingGlass ? 0 : 1
        viewSwitch.isHidden = settings.source != .flatbed || !settingsPanel.sources.contains(.flatbed)
    }

    func updateStatus() {
        let name = scanner?.name ?? (DeviceManager.shared.finishedLocalSearch ? L("No scanner found") : L("Looking for scanners…"))
        var text = name
        var color = NSColor.tertiaryLabelColor
        if let scanner {
            text += " — " + scanner.status.text
            switch scanner.status {
            case .ready: color = .systemGreen
            case .warmingUp, .connecting, .busy, .scanning: color = .systemOrange
            case .error, .offline: color = .systemRed
            }
        }
        if let busyText { text += " · " + busyText }
        if showingGlass, settings.source == .flatbed, !areas.isEmpty { text += " · " + L("%d scan areas", areas.count) }
        statusLabel.stringValue = text
        statusIcon.contentTintColor = color
        showScannerStatus(color)
        let working = hasPendingWork
        spinner.isHidden = !working
        if working { spinner.startAnimation(nil) } else { spinner.stopAnimation(nil) }
        countLabel.stringValue = pages.isEmpty ? "" : pagesText(pages.count)
        settingsPanel.overviewButton.isEnabled = canOverview
        toolbarImpl.share.isEnabled = !pages.isEmpty && !hasPendingWork
        toolbarImpl.phoneButton.isEnabled = !hasPendingWork
        toolbarImpl.scanners.isEnabled = !hasPendingWork
        updateScanButtons()
        if inspector.tab == .page { pagePanel.update() }
        window?.subtitle = pages.isEmpty ? "" : pagesText(pages.count) + (doc.isDirty ? " · " + L("not saved") : "")
        window?.toolbar?.validateVisibleItems()
    }

    /// While scanning, Scan becomes a red Stop (⌘.) in the inspector, the toolbar and the empty window; with photos
    /// found on the glass it reads "Scan 3 Photos".
    func updateScanButtons() {
        let stop = isScanning
        let photos = settings.source == .flatbed && overview != nil && areas.count > 1 ? areas.count : 0
        let title = stop ? L("Stop") : rescanTarget != nil ? L("Rescan Page") : photos > 0 ? L("Scan %d Photos", photos) : L("Scan")
        let action = stop ? #selector(cancelScanAction(_:)) : #selector(scanAction(_:))
        for b in [settingsPanel.scanButton, dockScanButton] {
            b.title = title
            b.action = action
            b.bezelColor = stop ? .systemRed : .controlAccentColor
            b.image = Theme42.symbol(stop ? "stop.circle" : "scanner", size: 15, weight: .semibold)
            b.isEnabled = stop || canScan
        }
        // Without a scanner the round button stays visibly off and says why; no "Scan" label beside a dead button.
        dockScanButton.toolTip = stop || canScan ? L("Scan (Space)")
            : scanner == nil ? L("No scanner found") + "\n" + L("Connect a scanner or turn it on. You can also scan with your iPhone or import images.")
            : scanner?.status.text
        keyHint.isHidden = scanner == nil || showingGlass
        // Page tools appear once there are pages; the dock never shows tools that cannot be used.
        dock.showGroups(pages.isEmpty ? [0, 2, 3] : [0, 1, 2, 3])
        if let item = toolbarImpl.controller.item(for: Cmd.scan), let button = item.view as? NSButton {
            button.title = stop ? L("Stop") : L("Scan")
            button.image = NSImage.suite(stop ? "stop.circle" : "scanner", button.title)
            button.contentTintColor = stop ? .systemRed : nil
            button.action = action
            item.action = action
            item.label = button.title
        }
    }

    var canScan: Bool { scanner?.status.canScan == true && preparedSource == settings.source && !hasPendingWork && !windowIsClosed && settingsPanel.hasValidInput }
    var hasPendingWork: Bool { isScanning || preparingSource || pendingProcessing > 0 || busyText != nil }
    var canOverview: Bool { canScan && settings.source == .flatbed && (scanner?.sources.contains(.flatbed) ?? false) }

    @objc func viewSwitched() {
        showingGlass = viewSwitch.selectedSegment == 0
        refreshPreview()
        updateStatus()
    }

    // MARK: - Scanners

    @objc func devicesChanged() {
        let list = DeviceManager.shared.scanners
        if let s = scanner, !list.contains(where: { $0 === s }) {
            scanGeneration = UUID(); overviewGeneration = UUID()
            isScanning = false; preparingSource = false; preparedSource = nil
            copierCopies = nil; scanner = nil; overview = nil; areaQuads = []
        }
        if scanner == nil {
            let preferred = list.first { $0.id == Store.lastScanner } ?? (list.count == 1 ? list.first : nil) ?? list.first
            if let preferred { choose(preferred) }
        }
        toolbarImpl.reloadScanners(list, selected: scanner)
        refreshScannerSources()
        settingsChanged()
    }

    func choose(_ s: ScannerBackend) {
        guard !isScanning, pendingProcessing == 0, busyText == nil, !preparingSource else { return }
        overviewGeneration = UUID(); overview = nil; areaQuads = []
        preparedSource = nil
        scanner = s
        Store.lastScanner = s.id
        settingsPanel.update(scanner: s, capabilitiesReady: false)
        toolbarImpl.reloadScanners(DeviceManager.shared.scanners, selected: s)
        s.open()
        settingsChanged()
    }

    private func refreshScannerSources() {
        let sources = scanner?.sources ?? []
        guard sources != settingsPanel.sources else { return }
        if let preparedSource, !sources.contains(preparedSource) { self.preparedSource = nil }
        settingsPanel.update(scanner: scanner, capabilitiesReady: preparedSource == settings.source && !preparingSource)
    }

    /// Selecting a feeder before scanning exposes its actual duplex/resolution capabilities.
    func prepareScannerSource() {
        guard let scanner, scanner.status.canScan, !isScanning, !preparingSource,
              scanner.sources.contains(settings.source), preparedSource != settings.source else { return }
        let source = settings.source
        preparingSource = true
        preparedSource = nil
        settingsPanel.update(scanner: scanner, capabilitiesReady: false)
        scanner.prepare(source: source) { [weak self, weak scanner] error in
            guard let self, let scanner, self.scanner === scanner, !self.windowIsClosed else { return }
            self.preparingSource = false
            if let error {
                self.banner.show(.warning, error.localizedDescription, action: L("Retry")) { [weak self] in
                    self?.banner.hide()
                    self?.prepareScannerSource()
                }
            } else if scanner.sources.contains(source) { self.preparedSource = source }
            self.settingsPanel.update(scanner: scanner, capabilitiesReady: error == nil && self.settings.source == source)
            self.updateStatus()
            if self.settings.source != source { self.prepareScannerSource() }
        }
    }

    /// Shows the preview's zoom in the status bar.
    func syncStatusZoom() {
        if let z = preview.zoomFactor { statusBar.zoom.setZoom(z) }
        statusBar.zoom.isHidden = preview.canvas.image == nil
    }

    @objc func statusChanged(_ note: Notification) {
        guard let s = note.object as? ScannerBackend, s === scanner else { return }
        // Capabilities are refreshed after this window prepares its chosen source, not on every
        // progress notification (another window may be using a different functional unit).
        if s.sources != settingsPanel.sources {
            refreshScannerSources()
            settingsChanged()
        } else {
            prepareScannerSource()
            updateStatus()
        }
    }

    // MARK: - Window

    func windowWillReturnUndoManager(_ window: NSWindow) -> UndoManager? { doc.undo }

    func windowShouldClose(_ sender: NSWindow) -> Bool {
        guard !hasPendingWork else {
            banner.show(.info, L("Wait for scanning and processing to finish before closing."))
            return false
        }
        guard doc.isDirty, !pages.isEmpty, ProcessInfo.processInfo.environment["K42_SNAPSHOT"] == nil else { return true }
        confirmLeaving { approved in if approved { sender.close() } }
        return false
    }

    func confirmLeaving(_ done: @escaping (Bool) -> Void) {
        guard let sender = window, !hasPendingWork else { done(false); return }
        let alert = NSAlert()
        alert.messageText = L("Save the scanned pages?")
        alert.informativeText = L("%@ will be lost if you close the window without saving.", pagesText(pages.count))
        alert.addButton(withTitle: L("Save…"))
        alert.addButton(withTitle: L("Don't Save"))
        alert.addButton(withTitle: L("Cancel"))
        alert.beginSheetModal(for: sender) { [weak self] r in
            if r == .alertFirstButtonReturn {
                guard let self else { done(false); return }
                self.presentSaveSheet { url in done(url != nil && !self.doc.isDirty && !self.hasPendingWork) }
            }
            else if r == .alertSecondButtonReturn { self?.doc.isDirty = false; done(true) }
            else { done(false) }
        }
    }

    func windowWillClose(_ notification: Notification) {
        cancelMarkPlacement()
        stopWatchingSpaceKey()
        windowIsClosed = true
        importProgress?.cancel()
        pageWorkGeneration = UUID(); acquisitionGeneration = UUID(); scanGeneration = UUID(); overviewGeneration = UUID()
        if isScanning { scanner?.cancel() }
        // Closing means saved or discarded (Don't Save); the record must not come back at the next launch.
        recovery.discard()
        AppDelegate.shared?.windowClosed(self)
    }

    func window(_ window: NSWindow, willUseFullScreenPresentationOptions proposedOptions: NSApplication.PresentationOptions = []) -> NSApplication.PresentationOptions {
        Panels.fullScreenOptions
    }

    @objc func toggleAllPanelsAction(_ sender: Any?) {
        Panels.toggleAll(in: window) { [weak self] hidden in
            self?.statusBar.isHidden = hidden || UserDefaults.standard.object(forKey: "scn.statusBar") as? Bool == false
            if hidden { self?.banner.hide() }
            self?.updateStageInset()
        }
    }

    @objc func toggleStatusBarAction(_ sender: Any?) {
        statusBar.isHidden.toggle()
        UserDefaults.standard.set(!statusBar.isHidden, forKey: "scn.statusBar")
    }

    // MARK: - Validation

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        switch item.action {
        case #selector(togglePagesAction(_:)): item.state = sidebarItem.isCollapsed ? .off : .on
        case #selector(showSettingsAction(_:)): item.state = !inspectorItem.isCollapsed && inspector.tab == .scan ? .on : .off
        case #selector(showPagePanelAction(_:)): item.state = !inspectorItem.isCollapsed && inspector.tab == .page ? .on : .off
        case #selector(showHistoryAction(_:)): item.state = !inspectorItem.isCollapsed && inspector.showsHistory ? .on : .off
        case #selector(toggleStatusBarAction(_:)): item.title = statusBar.isHidden ? L("Show Status Bar") : L("Hide Status Bar")
        case #selector(showGlassAction(_:)): item.state = showingGlass ? .on : .off
        case #selector(toggleAllPanelsAction(_:)): item.state = Panels.allHidden(in: window) ? .on : .off
        case #selector(insertHereAction(_:)): item.state = insertionIndex != nil ? .on : .off
        case #selector(presetAction(_:)): item.state = Store.presetIndex == item.tag - 1 ? .on : .off
        case #selector(enhancementAction(_:)):
            item.state = targetPages.contains { $0.options.enhancement.rawValue == item.tag - 1 } ? .on : .off
        case #selector(pageColorAction(_:)):
            item.state = targetPages.contains { $0.options.colorMode.rawValue == item.tag - 1 } ? .on : .off
        case #selector(selectScannerAction(_:)): item.state = (item.representedObject as AnyObject?) === scanner ? .on : .off
        default: break
        }
        return validate(item.action)
    }

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool { validate(item.action) }

    func validate(_ action: Selector?) -> Bool {
        let hasPages = !pages.isEmpty
        let hasTarget = !targetPages.isEmpty
        switch action {
        case #selector(scanAction(_:)): return canScan
        case #selector(overviewAction(_:)), #selector(detectPhotosAction(_:)): return canOverview
        case #selector(cancelScanAction(_:)): return isScanning || importProgress != nil
        case #selector(importAction(_:)), #selector(openDocument(_:)), #selector(scanWithPhoneAction(_:)), #selector(selectScannerAction(_:)):
            return !hasPendingWork
        case #selector(clearAreasAction(_:)): return !areas.isEmpty
        case #selector(scanAndPrintAction(_:)): return canScan
        case #selector(deletePresetAction(_:)): return Store.presetIndex >= Preset.builtIn.count
        case #selector(saveDocument(_:)), #selector(saveDocumentAs(_:)), #selector(exportAction(_:)), #selector(printDocument(_:)),
             #selector(mailAction(_:)), #selector(exportTextAction(_:)), #selector(recognizeTextAction(_:)), #selector(removeBlankAction(_:)),
             #selector(runPageLayout(_:)):
            return hasPages && busyText == nil
        case #selector(rotateLeftAction(_:)), #selector(rotateRightAction(_:)), #selector(deletePageAction(_:)), #selector(delete(_:)),
             #selector(enhanceToggleAction(_:)), #selector(enhancementAction(_:)), #selector(pageColorAction(_:)), #selector(copyTextAction(_:)),
             #selector(restraightenAction(_:)):
            return hasTarget && busyText == nil
        case #selector(copy(_:)): return hasTarget
        case #selector(showStampsAction(_:)): return shownPage != nil && busyText == nil
        case #selector(selectAll(_:)): return hasPages
        case #selector(rescanPageAction(_:)): return hasTarget && canScan && pendingProcessing == 0 && targetPages.count == 1
        case #selector(insertHereAction(_:)): return hasTarget || insertionIndex != nil
        case #selector(splitAction(_:)): return pages.count > 1 && (pageList.selection.first ?? 0) > 0
        case #selector(movePageUpAction(_:)): return pageList.selection.first.map { $0 > 0 } ?? false
        case #selector(movePageDownAction(_:)): return pageList.selection.last.map { $0 < pages.count - 1 } ?? false
        case #selector(zoomInAction(_:)), #selector(zoomOutAction(_:)), #selector(actualSizeAction(_:)), #selector(zoomToFitAction(_:)):
            return preview.canvas.image != nil
        case #selector(showGlassAction(_:)): return settings.source == .flatbed && settingsPanel.sources.contains(.flatbed)
        case #selector(NSDocument.duplicate(_:)), #selector(NSDocument.revertToSaved(_:)): return false
        default: return true
        }
    }
}

extension ScanWindowController: PanelHiding {}
