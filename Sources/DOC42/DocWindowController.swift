import AppKit
import Shared
import UniformTypeIdentifiers

final class DocWindowController: NSWindowController, NSWindowDelegate, NSTextViewDelegate, NSMenuItemValidation, NSToolbarItemValidation {
    private(set) var storage: NSTextStorage
    private(set) lazy var paged = PagedView(storage: storage, setup: PageSetup()) { [unowned self] tv in self.configureTextView(tv) }
    /// Text views of all pages share selection and typing attributes; the first one stands for all.
    var textView: NSTextView { paged.textViews[0] }
    /// The text view formatting commands act on: a header or footer being edited, else the body.
    var activeTextView: NSTextView { headerEditor?.textView ?? textView }
    /// Header or footer being edited on the page.
    var headerEditor: HeaderEditor? {
        get { extras.headerEditor }
        set { extras.headerEditor = newValue }
    }
    /// Inspector (Text, Paragraph, Document) on the right, navigator on the left, status bar at the bottom.
    private(set) lazy var sidebar = DocSidebar(editor: self)
    private(set) lazy var navigatorSide = DocNavigatorSidebar(editor: self)
    private var navigatorWidth: NSLayoutConstraint?
    let statusBar = DocStatusBar()
    var cachedBodyStats: TextStats?
    private var sidebarWidth: NSLayoutConstraint?
    var statusHeight: NSLayoutConstraint?
    final class Extras {
        var headerEditor: HeaderEditor?
        var languageKey = -1
        var statusScheduled = false
        var renumberScheduled = false
        var panelsBefore: (ruler: Bool, comments: Bool, sidebar: DocSidebar.Page?, status: Bool)?
        /// Markup view of a Markdown/HTML file and the panels it covered (MarkupSource.swift).
        var markup: MarkupSourcePane?
        var markupPanels: (strip: Bool, sidebar: DocSidebar.Page?)?
        /// Input method composition changed the text natively; reconciled with the source when it ends.
        var markupDirty = false
        /// The core's change is being shown (not a user edit or caret move).
        var markupApplying = false
        var markupTyping: MarkupUndoRun?
        /// Page arrangement the Pages view returns to from the Continuous view.
        var pagedMode: PagedView.ViewMode = .single
        /// Spelling language chosen for the document; nil follows the text's own language.
        var proofing: String?
        var guide: RulerGuideView?
        /// Navigator shown before the Text view or Hide All Panels took it away.
        var navigatorBefore: Bool?
        /// Ruler shown in the Pages view (the Continuous and Text views have none). Rulers belong to the Layout mode
        /// (Apple system, 2026-12-19): a new window opens in Write without them unless the user last wanted them.
        var rulerWanted: Bool = {
            // "doc.ruler" used to mean "ruler in the Pages view" (on by default); since the modes it means "open in
            // Layout". Earlier values are dropped once so windows open in Write.
            let d = UserDefaults.standard
            if !d.bool(forKey: "doc.modesMigrated") {
                d.removeObject(forKey: "doc.ruler")
                d.set(true, forKey: "doc.modesMigrated")
            }
            return d.object(forKey: "doc.ruler") as? Bool ?? false
        }()
        /// Write, Review or Layout (Modes.swift).
        var mode: DocMode = .write
        /// Comments in the margin before the Review mode turned them on.
        var commentsBeforeReview: Bool?
        /// Mode docks are shown (the markup text view hides them).
        var docksShown = true
        /// Watches the floating docks (frame, typing fade) to keep the page area's bottom inset above them.
        var dockWatchers: [Any] = []
        deinit {
            for case let token as NSObjectProtocol in dockWatchers where !(token is NSKeyValueObservation) {
                NotificationCenter.default.removeObserver(token)
            }
        }
        /// Selection format bar pending after a selection change.
        var formatBarGeneration = 0
    }
    let extras = Extras()
    let extras2 = EditorExtras2()
    var languageKey: Int {
        get { extras.languageKey }
        set { extras.languageKey = newValue }
    }
    private let scrollView = NSScrollView()
    let ruler = DocRuler()
    let verticalRuler = DocRuler(orientation: .vertical)
    private var rulerHeight: NSLayoutConstraint?
    private var rulerWidth: NSLayoutConstraint?
    private lazy var toolbarController = ToolbarController(identifier: "DOC42.toolbar", elements: Cmd.toolbar(mode: modeSwitch),
                                                                   optional: Cmd.toolbarOptional)
    /// Write | Review | Layout in the title bar (Modes.swift).
    private(set) lazy var modeSwitch = ModeSwitch { [unowned self] m in self.setMode(m) }
    /// Insert actions of each mode, floating at the bottom of the pages (Apple system dock).
    private(set) lazy var docks: [DocMode: ToolStrip] = makeDocks()
    /// Three labelled actions on an empty document, until the first character.
    private(set) lazy var emptyActions = EmptyDocumentActions(editor: self)
    private lazy var stylePopup = stripPopUp(Styles.all.map(\.name), width: 112, toolTip: L("Paragraph style"),
                                             target: self, action: #selector(styleChanged(_:)))
    /// Paragraph styles in the style popup, in its order.
    private var popupStyles: [String] = []

    func rebuildStylePopup() {
        let list = styleSheet.paragraphStyles.filter { !$0.hidden }
        let order = StyleSheet.builtins.map(\.id)
        let sorted = list.sorted { a, b in
            let ia = order.firstIndex(of: a.id) ?? Int.max, ib = order.firstIndex(of: b.id) ?? Int.max
            return ia != ib ? ia < ib : a.displayName.localizedStandardCompare(b.displayName) == .orderedAscending
        }
        popupStyles = sorted.map(\.id)
        stylePopup.removeAllItems()
        stylePopup.addItems(withTitles: sorted.map(\.displayName))
    }
    private lazy var fontPopup: NSPopUpButton = {
        let p = stripPopUp([], width: 112, toolTip: L("Font"), target: self, action: #selector(fontChanged(_:)))
        DispatchQueue.main.async { [weak self] in self?.rebuildFontPopup() }
        NotificationCenter.default.addObserver(forName: FontLibrary.changed, object: nil, queue: .main) { [weak self] _ in
            MainActor.assumeIsolated { self?.rebuildFontPopup() }
        }
        return p
    }()
    private lazy var textColorButton: ColorButton = {
        let b = ColorButton(symbol: "textformat", toolTip: L("Text colour"), color: .black, allowsNone: false)
        b.target = self
        b.action = #selector(colorChanged(_:))
        return b
    }()
    /// Formatting next to the selection (Apple system): style, font, B I U, colour, link, comment, Character….
    /// Size, alignment, lists and indents stay in the Format menu, the Character dialog and the inspector.
    private(set) lazy var formatStrip: SelectionFormatBar = {
        // The bar acts on this window's text even when another window is key.
        func button(_ c: Command) -> StripButton {
            let b = StripButton(command: c)
            b.target = self
            return b
        }
        return SelectionFormatBar([
            [stylePopup], [fontPopup],
            [button(Cmd.bold), button(Cmd.italic), button(Cmd.underline)],
            [textColorButton],
            [button(Cmd.link), button(Cmd.comment), button(Cmd.character)],
        ])
    }()

    var doc: TextDocument? { document as? TextDocument }
    func toolbarItem(for command: Command) -> NSToolbarItem? { toolbarController.item(for: command) }
    var specialPopover: NSPopover?
    func setStripState(_ on: Bool, for action: Selector) {
        formatStrip.setState(on, for: action)
        docks.values.forEach { $0.setState(on, for: action) }
    }
    let comments = CommentsState()
    let painter = PainterState()
    let review = ReviewState()
    private(set) lazy var finderClient = PagedFinderClient(self)
    private(set) lazy var finder: NSTextFinder = {
        let f = NSTextFinder()
        f.client = finderClient
        f.findBarContainer = scrollView
        f.isIncrementalSearchingEnabled = true
        f.incrementalSearchingShouldDimContentView = false
        return f
    }()
    var scroller: NSScrollView { scrollView }

    init(storage: NSTextStorage) {
        self.storage = storage

        let window = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1000, height: 860),
                              styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.minSize = NSSize(width: 700, height: 420)
        window.toolbarStyle = .unified
        super.init(window: window)
        NotificationCenter.default.addObserver(self, selector: #selector(bodyStorageEdited(_:)),
                                               name: NSTextStorage.didProcessEditingNotification, object: storage)
        window.delegate = self
        shouldCascadeWindows = true
        setupContent()
        window.toolbar = toolbarController.toolbar
        installModes()
        window.center()
        updateStatus()
        syncControls()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    private func configureTextView(_ tv: NSTextView) {
        tv.isRichText = true
        tv.importsGraphics = true
        tv.allowsImageEditing = true
        tv.allowsUndo = true
        tv.usesFindBar = false   // the window's finder searches all pages (PageTextView)
        tv.usesRuler = true
        tv.usesInspectorBar = false
        tv.isAutomaticQuoteSubstitutionEnabled = true
        tv.isAutomaticDashSubstitutionEnabled = true
        tv.isAutomaticSpellingCorrectionEnabled = false
        tv.isContinuousSpellCheckingEnabled = true
        tv.backgroundColor = .white
        tv.drawsBackground = false
        tv.insertionPointColor = .black
        tv.linkTextAttributes = [.cursor: NSCursor.pointingHand]
        if tv.textStorage?.length == 0 { tv.typingAttributes = Styles.normal.attributes }
        tv.delegate = self
    }

    /// Page size, margins, header or footer changed in the document.
    func setupDidChange() {
        if let setup = doc?.setup {
            paged.setup = setup
            syncRulerSetup()
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.refreshRulers()
            }
        }
    }

    override var document: AnyObject? {
        didSet {
            setupDidChange()
            paged.info = { [weak self] in self?.doc?.fieldInfo ?? DocInfo() }
            pageLookDidChange()
            rebuildStylePopup()
            paged.hidesDeletions = !review.showMarkup
            DispatchQueue.main.async { [weak self] in
                guard let self else { return }
                self.textView.typingAttributes[.docRevision] = self.typingRevision
                self.updateRevisionMarkup()
                self.updateStatus()
                self.layoutComments()
            }
        }
    }

    private func setupContent() {
        scrollView.documentView = paged
        paged.onHeaderDoubleClick = { [weak self] card, header in self?.beginHeaderEdit(card, header: header) }
        paged.onFloatMouseDown = { [weak self] view, event in self?.floatMouseDown(view, event) }
        scrollView.hasVerticalScroller = true
        scrollView.hasHorizontalScroller = true
        scrollView.autohidesScrollers = true
        scrollView.allowsMagnification = true
        scrollView.minMagnification = 0.25
        scrollView.maxMagnification = 3
        scrollView.drawsBackground = false
        scrollView.translatesAutoresizingMaskIntoConstraints = false
        let root = NSView()
        root.addSubview(scrollView)
        ruler.translatesAutoresizingMaskIntoConstraints = false
        ruler.paged = paged
        root.addSubview(ruler)
        verticalRuler.translatesAutoresizingMaskIntoConstraints = false
        verticalRuler.paged = paged
        root.addSubview(verticalRuler)
        sidebar.translatesAutoresizingMaskIntoConstraints = false
        navigatorSide.translatesAutoresizingMaskIntoConstraints = false
        statusBar.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(sidebar)
        root.addSubview(navigatorSide)
        root.addSubview(statusBar)
        // The inspector opens on its last tab; it starts closed (Panels contract), as does the navigator.
        let inspectorShown = UserDefaults.standard.bool(forKey: "doc.inspectorShown")
        let sidebarPage = inspectorShown ? (UserDefaults.standard.object(forKey: "doc.sidebar") as? Int ?? 0) : -1
        sidebarWidth = sidebar.widthAnchor.constraint(equalToConstant: sidebarPage >= 0 ? DocSidebar.width : 0)
        sidebar.isHidden = sidebarPage < 0
        let navigatorShown = UserDefaults.standard.bool(forKey: "doc.navigatorShown")
        navigatorWidth = navigatorSide.widthAnchor.constraint(equalToConstant: navigatorShown ? DocNavigatorSidebar.width : 0)
        navigatorSide.isHidden = !navigatorShown
        let statusShown = UserDefaults.standard.object(forKey: "doc.statusBar") as? Bool ?? true
        statusHeight = statusBar.heightAnchor.constraint(equalToConstant: statusShown ? DocStatusBar.height : 0)
        statusBar.isHidden = !statusShown
        statusBar.onZoom = { [weak self] z in self?.scrollView.magnification = z }
        // The percentage fits the page width in the window; the word count opens Word Count statistics.
        statusBar.zoom.onFit = { [weak self] in self?.zoomToPageWidth() }
        statusBar.words.onClick = { [weak self] _ in self?.statisticsAction(nil) }
        statusBar.language.onClick = { [weak self] value in
            guard let self else { return }
            self.proofingStatusMenu().popUp(positioning: nil, at: NSPoint(x: 0, y: value.bounds.height + 4), in: value)
        }
        statusBar.onView = { [weak self] view in self?.showView(view, remember: true) }
        let rulerShown = extras.rulerWanted
        rulerHeight = ruler.heightAnchor.constraint(equalToConstant: rulerShown ? DocRuler.height : 0)
        rulerWidth = verticalRuler.widthAnchor.constraint(equalToConstant: rulerShown ? DocRuler.height : 0)
        ruler.isHidden = !rulerShown
        verticalRuler.isHidden = !rulerShown
        ruler.onMargins = { [weak self] left, right, at in self?.setMargins(left: left, right: right, at: at) }
        verticalRuler.onVerticalMargins = { [weak self] top, bottom, at in self?.setVerticalMargins(top: top, bottom: bottom, at: at) }
        ruler.onIndents = { [weak self] first, head, tail in self?.setIndents(firstLine: first, head: head, tail: tail) }
        for r in [ruler, verticalRuler] {
            r.onGuide = { [weak self, weak r] at in
                guard let self, let r else { return }
                self.showRulerGuide(at, from: r)
            }
            r.onDoubleClick = { [weak self] edge in
                self?.showInspector(.document)
                self?.sidebar.document.focusMargin(edge)
            }
        }
        paged.onLayout = { [weak self] in
            self?.layoutComments()
            self?.updateImageHandles()
            self?.headerEditor?.layout()
            self?.refreshRulers()
            self?.scheduleStatusBar()
        }
        paged.onNoteClick = { [weak self] in self?.editNote($0) }
        NSLayoutConstraint.activate([
            ruler.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            ruler.leadingAnchor.constraint(equalTo: scrollView.leadingAnchor),
            ruler.trailingAnchor.constraint(equalTo: scrollView.trailingAnchor),
            rulerHeight!,
            verticalRuler.topAnchor.constraint(equalTo: scrollView.topAnchor),
            verticalRuler.leadingAnchor.constraint(equalTo: navigatorSide.trailingAnchor),
            navigatorSide.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor),
            navigatorSide.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            navigatorSide.bottomAnchor.constraint(equalTo: statusBar.topAnchor),
            navigatorWidth!,
            verticalRuler.bottomAnchor.constraint(equalTo: scrollView.bottomAnchor),
            rulerWidth!,
            scrollView.topAnchor.constraint(equalTo: ruler.bottomAnchor),
            // The pages never rise above the title bar area (or a banner installed there) when the ruler is hidden,
            // as it is in the Write and Review modes.
            scrollView.topAnchor.constraint(greaterThanOrEqualTo: root.safeAreaLayoutGuide.topAnchor),
            scrollView.leadingAnchor.constraint(equalTo: verticalRuler.trailingAnchor),
            scrollView.trailingAnchor.constraint(equalTo: sidebar.leadingAnchor),
            scrollView.bottomAnchor.constraint(equalTo: statusBar.topAnchor),
            sidebar.topAnchor.constraint(equalTo: ruler.bottomAnchor),
            sidebar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            sidebar.bottomAnchor.constraint(equalTo: statusBar.topAnchor),
            sidebarWidth!,
            statusBar.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            statusBar.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            statusBar.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            statusHeight!,
        ])
        if sidebarPage >= 0 { sidebar.show(DocSidebar.Page(rawValue: sidebarPage) ?? .styles) }
        else { sidebar.show(DocSidebar.Page(rawValue: UserDefaults.standard.integer(forKey: "doc.sidebar")) ?? .styles) }
        window?.contentView = root
        scrollView.contentView.postsFrameChangedNotifications = true
        scrollView.contentView.postsBoundsChangedNotifications = true
        // Re-centre pages on resize and zoom (magnification changes the clip view's bounds).
        for name in [NSView.frameDidChangeNotification, NSView.boundsDidChangeNotification] {
            NotificationCenter.default.addObserver(forName: name, object: scrollView.contentView, queue: .main) { [weak self] _ in
                self?.refreshRulers()
                self?.placeFormatBar()
                if let self { self.statusBar.setZoom(self.scrollView.magnification) }
                guard let self else { return }
                let clip = self.scrollView.contentView.bounds.width
                guard abs(self.paged.frame.width - max(clip, self.paged.minimumWidth)) > 1
                        || abs(self.paged.laidOutVisibleWidth - clip) > 1 else { return }
                self.paged.relayout()
            }
        }
        DispatchQueue.main.async { self.paged.relayout() }

    }

    // MARK: - Status

    @objc private func bodyStorageEdited(_ notification: Notification) {
        guard storage.editedMask.contains(.editedCharacters) else { return }
        cachedBodyStats = nil
        scheduleStatusBar()
        updateEmptyActions()
    }

    func textDidChange(_ notification: Notification) {
        formatBarAfterEdit()
        if extras.markupDirty { DispatchQueue.main.async { [weak self] in self?.markupReconcile() } }
        markPendingInsertion()
        updateRevisionMarkup()
        updateStatus()
        comments.highlightKey = ""   // edits can drop the highlight (temporary attributes)
        syncRulerSetup()
        navigatorSide.scheduleReload()
        scheduleStatusBar()
        scheduleRenumber()
    }

    /// Status bar after edits and moves, at most once per run loop pass.
    func scheduleStatusBar() {
        guard !extras.statusScheduled else { return }
        extras.statusScheduled = true
        DispatchQueue.main.async { [weak self] in
            self?.extras.statusScheduled = false
            self?.updateStatusBar()
        }
    }

    /// Opens the inspector on a tab, or closes it when it already shows that tab.
    func toggleSidebar(_ page: DocSidebar.Page) {
        if !sidebar.isHidden, sidebar.page == page { setSidebar(nil) } else { setSidebar(page) }
        UserDefaults.standard.set(sidebar.page.rawValue, forKey: "doc.sidebar")
        UserDefaults.standard.set(!sidebar.isHidden, forKey: "doc.inspectorShown")
    }

    func setNavigator(shown: Bool) {
        navigatorSide.isHidden = !shown
        navigatorWidth?.constant = shown ? DocNavigatorSidebar.width : 0
        if shown { navigatorSide.reload() }
    }

    /// Places the markup view over the rulers and pages; the side panel and status bar stay beside it.
    func embedMarkupPane(_ pane: NSView) {
        guard let root = window?.contentView else { return }
        pane.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(pane)
        NSLayoutConstraint.activate([
            pane.topAnchor.constraint(equalTo: ruler.topAnchor),
            pane.leadingAnchor.constraint(equalTo: navigatorSide.trailingAnchor),
            pane.trailingAnchor.constraint(equalTo: sidebar.leadingAnchor),
            pane.bottomAnchor.constraint(equalTo: statusBar.topAnchor),
        ])
    }

    /// The selection format bar and the mode dock (both step aside for the markup text view).
    var formatStripShown: Bool {
        get { formatStrip.isEnabled }
        set {
            formatStrip.isEnabled = newValue
            extras.docksShown = newValue
            syncDocks()
            if !newValue { hideFormatBar() }
        }
    }

    func setSidebar(_ page: DocSidebar.Page?) {
        sidebar.isHidden = page == nil
        sidebarWidth?.constant = page == nil ? 0 : DocSidebar.width
        if let page { sidebar.show(page) }
    }

    /// Page colour, watermark or hyphenation changed.
    func pageLookDidChange() {
        guard let doc else { return }
        paged.background = doc.background
        paged.watermark = doc.watermark
        paged.layoutManager.hyphenationFactor = doc.hyphenate ? 0.9 : 0
        paged.layoutManager.invalidateLayout(forCharacterRange: NSRange(location: 0, length: storage.length), actualCharacterRange: nil)
        paged.scheduleReconcile()
    }

    /// Track changes: user edits that remove text keep it as a deletion (see Revisions.swift).
    func textView(_ textView: NSTextView, shouldChangeTextIn affectedCharRange: NSRange, replacementString: String?) -> Bool {
        if let handled = markupShouldChange(textView, affectedCharRange, replacementString) { return handled }
        return trackEdit(textView, affectedCharRange, replacementString)
    }

    func textViewDidChangeSelection(_ notification: Notification) {
        markupSelectionChanged()
        scheduleFormatBar()
        syncControls()
        syncRuler()
        syncRulerSetup()
        layoutComments()
        sidebar.styles.syncSelection()
        sidebar.sync()
        scheduleStatusBar()
        if let i = extras2.imageIndex {
            let sel = textView.selectedRange()
            if !(sel.location == i || sel.location == i + 1 || NSLocationInRange(i, sel)) { selectImage(nil) }
        }
    }

    /// The ruler shows the page and section of the cursor.
    func syncRulerSetup() {
        let at = textView.selectedRange().location
        let s = paged.setup(at: at)
        for view in [ruler, verticalRuler] {
            view.headerTextView = headerEditor?.textView
            if view.setup != s { view.setup = s }
            if view.location != at { view.location = at }
        }
        refreshRulers()
        sidebar.sync()   // page setup and text changes (including Undo/Redo) refresh the Paragraph and Document tabs
    }

    func refreshRulers() {
        for view in [ruler, verticalRuler] {
            view.needsDisplay = true
            window?.invalidateCursorRects(for: view)
        }
    }

    func syncRuler() {
        let tv = activeTextView
        guard let source = tv.textStorage, source.length > 0 else {
            ruler.paragraph = (tv.typingAttributes[.paragraphStyle] as? NSParagraphStyle) ?? .default
            refreshRulers()
            return
        }
        let at = min(tv.selectedRange().location, source.length - 1)
        ruler.paragraph = (source.attribute(.paragraphStyle, at: at, effectiveRange: nil) as? NSParagraphStyle)
            ?? (tv.typingAttributes[.paragraphStyle] as? NSParagraphStyle) ?? .default
        refreshRulers()
    }

    /// Page position in the status bar (Pages view only); the window title carries the file name alone.
    func updateStatus() {
        if window?.subtitle.isEmpty == false { window?.subtitle = "" }
        let pages = paged.viewMode != .web && !paged.cards.isEmpty && markupSource == nil
        statusBar.page.isHidden = !pages
        if pages {
            let text = L("Page %d of %d", paged.pageNumber(at: textView.selectedRange().location), paged.cards.count)
            if statusBar.page.stringValue != text { statusBar.page.stringValue = text }
        }
    }

    var currentAttributes: [NSAttributedString.Key: Any] {
        let tv = activeTextView
        let r = tv.selectedRange()
        if r.length > 0, let storage = tv.textStorage, r.location < storage.length {
            return storage.attributes(at: r.location, effectiveRange: nil)
        }
        // The paragraph style key belongs to the paragraph, also with an empty selection.
        var a = tv.typingAttributes
        if let s = tv.textStorage, s.length > 0, headerEditor == nil {
            let p = (s.string as NSString).paragraphRange(for: NSRange(location: min(r.location, s.length), length: 0))
            let at = min(p.location, s.length - 1)
            a[Styles.styleKey] = p.length > 0 || r.location < s.length ? s.attribute(Styles.styleKey, at: at, effectiveRange: nil) : a[Styles.styleKey]
        }
        return a
    }

    func syncControls() {
        let attrs = currentAttributes
        if let font = attrs[.font] as? NSFont {
            let family = font.familyName ?? font.fontName
            if fontPopup.item(withTitle: family) == nil {
                let item = NSMenuItem(title: family, action: nil, keyEquivalent: "")
                item.representedObject = family
                fontPopup.menu?.insertItem(item, at: 0)
            }
            fontPopup.selectItem(withTitle: family)
            if popupStyles.isEmpty { rebuildStylePopup() }
            let id = attrs[Styles.styleKey] as? String ?? "Normal"
            if let i = popupStyles.firstIndex(of: id) { stylePopup.selectItem(at: i) } else { stylePopup.select(nil) }
            let traits = NSFontManager.shared.traits(of: font)
            formatStrip.setState(traits.contains(.boldFontMask), for: #selector(toggleBold(_:)))
            formatStrip.setState(traits.contains(.italicFontMask), for: #selector(toggleItalic(_:)))
        }
        formatStrip.setState((attrs[.underlineStyle] as? Int ?? 0) != 0, for: #selector(toggleUnderline(_:)))
        formatStrip.setState((attrs[.strikethroughStyle] as? Int ?? 0) != 0, for: #selector(toggleStrike(_:)))
        textColorButton.color = attrs[.foregroundColor] as? NSColor ?? .black
        docks[.review]?.setState(isTrackingChanges, for: #selector(toggleTrackChangesAction(_:)))
    }


    // MARK: - Applying formatting

    /// Applies a change to every selected range (or the typing attributes), undoably.
    private func applyFont(_ transform: (NSFont) -> NSFont) {
        let textView = activeTextView
        let ranges = textView.selectedRanges.map(\.rangeValue).filter { $0.length > 0 }
        guard let storage = textView.textStorage else { return }
        if ranges.isEmpty {
            var attrs = textView.typingAttributes
            attrs[.font] = transform(attrs[.font] as? NSFont ?? Styles.normal.font)
            textView.typingAttributes = attrs
            syncControls()
            return
        }
        guard textView.shouldChangeText(inRanges: ranges as [NSValue], replacementStrings: nil) else { return }
        storage.beginEditing()
        for r in ranges {
            storage.enumerateAttribute(.font, in: r) { value, sub, _ in
                storage.addAttribute(.font, value: transform(value as? NSFont ?? Styles.normal.font), range: sub)
            }
        }
        storage.endEditing()
        textView.didChangeText()
        syncControls()
    }

    func applyAttribute(_ key: NSAttributedString.Key, _ value: Any?) {
        let textView = activeTextView
        let ranges = textView.selectedRanges.map(\.rangeValue).filter { $0.length > 0 }
        guard let storage = textView.textStorage else { return }
        if ranges.isEmpty {
            textView.typingAttributes[key] = value
            return
        }
        guard textView.shouldChangeText(inRanges: ranges as [NSValue], replacementStrings: nil) else { return }
        storage.beginEditing()
        for r in ranges {
            if let value { storage.addAttribute(key, value: value, range: r) } else { storage.removeAttribute(key, range: r) }
        }
        storage.endEditing()
        textView.didChangeText()
    }

    /// Paragraph ranges touched by the selection.
    var paragraphRanges: [NSRange] {
        let ns = activeTextView.string as NSString
        return activeTextView.selectedRanges.map { ns.paragraphRange(for: $0.rangeValue) }
    }

    func applyParagraph(_ transform: (NSMutableParagraphStyle) -> Void) {
        let textView = activeTextView
        guard let storage = textView.textStorage else { return }
        let ranges = paragraphRanges
        let current = (currentAttributes[.paragraphStyle] as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
        guard storage.length > 0, ranges.contains(where: { $0.length > 0 }) else {
            transform(current)
            textView.typingAttributes[.paragraphStyle] = current
            return
        }
        guard textView.shouldChangeText(inRanges: ranges as [NSValue], replacementStrings: nil) else { return }
        storage.beginEditing()
        for r in ranges where r.length > 0 {
            storage.enumerateAttribute(.paragraphStyle, in: r) { value, sub, _ in
                let p = (value as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle ?? NSMutableParagraphStyle()
                transform(p)
                storage.addAttribute(.paragraphStyle, value: p, range: sub)
            }
        }
        storage.endEditing()
        textView.didChangeText()
    }

    private func toggleTrait(_ trait: NSFontTraitMask) {
        let font = currentAttributes[.font] as? NSFont ?? Styles.normal.font
        let has = NSFontManager.shared.traits(of: font).contains(trait)
        applyFont { has ? NSFontManager.shared.convert($0, toNotHaveTrait: trait) : NSFontManager.shared.convert($0, toHaveTrait: trait) }
    }

    @objc func toggleBold(_ sender: Any?) { if !markupFormat("strong") { toggleTrait(.boldFontMask) } }
    @objc func toggleItalic(_ sender: Any?) { if !markupFormat("emphasis") { toggleTrait(.italicFontMask) } }

    @objc func toggleUnderline(_ sender: Any?) {
        if markupFormat("underline") { return }
        let on = (currentAttributes[.underlineStyle] as? Int ?? 0) != 0
        applyAttribute(.underlineStyle, on ? nil : NSUnderlineStyle.single.rawValue)
    }

    @objc func toggleStrike(_ sender: Any?) {
        if markupFormat("strike") { return }
        let on = (currentAttributes[.strikethroughStyle] as? Int ?? 0) != 0
        applyAttribute(.strikethroughStyle, on ? nil : NSUnderlineStyle.single.rawValue)
    }

    @objc func alignAction(_ sender: Any?) {
        let alignment: NSTextAlignment = [.left, .center, .right, .justified][max(0, min(3, commandTag(of: sender)))]
        applyParagraph { $0.alignment = alignment }
    }

    @objc func indentAction(_ sender: Any?) { if let pane = markupSource { pane.textView.shiftLines(right: true) } else { changeIndent(by: 28) } }
    @objc func outdentAction(_ sender: Any?) { if let pane = markupSource { pane.textView.shiftLines(right: false) } else { changeIndent(by: -28) } }

    private func changeIndent(by delta: CGFloat) {
        applyParagraph {
            $0.headIndent = max(0, $0.headIndent + delta)
            $0.firstLineHeadIndent = max(0, $0.firstLineHeadIndent + delta)
        }
    }

    @objc func lineSpacingAction(_ sender: Any?) {
        let value = [1.0, 1.15, 1.5, 2.0][max(0, min(3, commandTag(of: sender)))]
        applyParagraph { $0.lineHeightMultiple = value }
    }

    @objc private func styleChanged(_ sender: NSPopUpButton) {
        let i = sender.indexOfSelectedItem
        guard i >= 0, i < popupStyles.count else { return }
        applyParagraphStyle(popupStyles[i])
    }

    @objc func applyStyleAction(_ sender: Any?) {
        let i = commandTag(of: sender)
        guard i >= 0, i < Styles.wordIds.count else { return }
        applyParagraphStyle(Styles.wordIds[i] ?? "Normal")
    }

    private func applyStyle(_ style: Styles) {
        if let i = Styles.all.firstIndex(where: { $0.name == style.name }), markupParagraphStyle(Styles.wordIds[i] ?? "Normal") { return }
        let textView = activeTextView
        guard let storage = textView.textStorage else { return }
        let ranges = paragraphRanges.filter { $0.length > 0 }
        if ranges.isEmpty || storage.length == 0 {
            textView.typingAttributes = style.attributes
            return
        }
        guard textView.shouldChangeText(inRanges: ranges as [NSValue], replacementStrings: nil) else { return }
        let wordId = Styles.all.firstIndex { $0.name == style.name }.flatMap { Styles.wordIds[$0] }
        storage.beginEditing()
        for r in ranges {
            storage.addAttributes(style.attributes, range: r)
            if let wordId { storage.addAttribute(Styles.styleKey, value: wordId, range: r) } else { storage.removeAttribute(Styles.styleKey, range: r) }
        }
        storage.endEditing()
        textView.didChangeText()
        textView.typingAttributes = style.attributes
        syncControls()
    }

    @objc private func fontChanged(_ sender: NSPopUpButton) {
        if sender.selectedItem?.tag == Self.fontPackTag {
            syncControls()
            FontLibrary.shared.showPanel(over: window)
            return
        }
        guard let family = sender.selectedItem?.representedObject as? String ?? sender.titleOfSelectedItem else { return }
        applyFont { NSFontManager.shared.convert($0, toFamily: family) }
    }

    private static let fontPackTag = 4242
    private static let baseFonts = ["Helvetica Neue", "Arial", "Times New Roman", "Georgia", "Palatino", "Avenir Next", "Calibri", "Courier New", "Menlo"]

    /// The Mac's usual families, then the installed font pack's by category (each drawn in itself), then Font Pack….
    func rebuildFontPopup() {
        let menu = NSMenu()
        let add = { (family: String, shown: String?) in
            let item = NSMenuItem(title: family, action: nil, keyEquivalent: "")
            item.representedObject = family
            if let shown, let font = NSFont(name: shown, size: 13) ?? NSFontManager.shared.font(withFamily: shown, traits: [], weight: 5, size: 13) {
                item.attributedTitle = NSAttributedString(string: family, attributes: [.font: font])
            }
            menu.addItem(item)
        }
        for family in Self.baseFonts {
            if let shown = FontLibrary.shared.available(family) { add(family, shown) }
        }
        let library = FontLibrary.shared.families.filter { !Self.baseFonts.contains($0.name) }
        for category in FontLibrary.categories {
            let fonts = library.filter { $0.category == category }
            guard !fonts.isEmpty else { continue }
            menu.addItem(.separator())
            menu.addItem(NSMenuItem.sectionHeader(title: L(["sans": "Sans serif", "serif": "Serif", "mono": "Monospace", "display": "Display", "script": "Handwriting"][category] ?? category)))
            for f in fonts { add(f.name, f.name) }
        }
        menu.addItem(.separator())
        let pack = NSMenuItem(title: L("Font Pack…"), action: nil, keyEquivalent: "")
        pack.tag = Self.fontPackTag
        menu.addItem(pack)
        fontPopup.menu = menu
        syncControls()
    }

    @objc func biggerAction(_ sender: Any?) { applyFont { NSFontManager.shared.convert($0, toSize: $0.pointSize + 1) } }
    @objc func smallerAction(_ sender: Any?) { applyFont { NSFontManager.shared.convert($0, toSize: max(4, $0.pointSize - 1)) } }

    @objc private func colorChanged(_ sender: ColorButton) { applyAttribute(.foregroundColor, sender.color ?? .black) }
    @objc func removeHighlightAction(_ sender: Any?) { applyAttribute(.backgroundColor, nil) }

    @objc func clearFormattingAction(_ sender: Any?) {
        clearDirectFormatting()
    }

    // MARK: - Lists

    @objc func bulletListAction(_ sender: Any?) { if !markupList(ordered: false) { toggleList(NSTextList(markerFormat: .disc, options: 0)) } }
    @objc func numberedListAction(_ sender: Any?) { if !markupList(ordered: true) { toggleList(NSTextList(markerFormat: .decimal, options: 0)) } }

    /// Adds or removes list markers ("\t•\t") on the selected paragraphs, like TextEdit.
    private func toggleList(_ list: NSTextList) {
        let textView = activeTextView
        guard let storage = textView.textStorage else { return }
        let ns = storage.string as NSString
        let selection = textView.selectedRange()
        var full = ns.paragraphRange(for: selection)
        if full.length == 0 && storage.length == 0 {
            storage.append(NSAttributedString(string: "", attributes: textView.typingAttributes))
        }
        var paragraphs: [NSRange] = []
        ns.enumerateSubstrings(in: full, options: [.byParagraphs, .substringNotRequired]) { _, r, enclosing, _ in paragraphs.append(enclosing) }
        if paragraphs.isEmpty { paragraphs = [full] }
        let existing = (storage.length > 0 && full.location < storage.length)
            ? (storage.attribute(.paragraphStyle, at: full.location, effectiveRange: nil) as? NSParagraphStyle)?.textLists.first : nil
        let removing = existing?.markerFormat == list.markerFormat

        let result = NSMutableAttributedString()
        for (i, r) in paragraphs.enumerated() {
            let para = NSMutableAttributedString(attributedString: storage.attributedSubstring(from: r))
            // Strip an existing marker
            if let m = para.string.range(of: "^\t[^\t]*\t", options: .regularExpression) {
                para.deleteCharacters(in: NSRange(m, in: para.string))
            }
            let p = ((para.length > 0 ? para.attribute(.paragraphStyle, at: 0, effectiveRange: nil) : nil) as? NSParagraphStyle)?.mutableCopy() as? NSMutableParagraphStyle
                ?? NSMutableParagraphStyle()
            if removing {
                p.textLists = []
                p.headIndent = 0
                p.firstLineHeadIndent = 0
                p.tabStops = []
            } else {
                p.textLists = [list]
                p.headIndent = 36
                p.firstLineHeadIndent = 0
                p.tabStops = [NSTextTab(textAlignment: .left, location: 12), NSTextTab(textAlignment: .left, location: 36)]
                let attrs = para.length > 0 ? para.attributes(at: 0, effectiveRange: nil) : textView.typingAttributes
                para.insert(NSAttributedString(string: "\t\(list.marker(forItemNumber: i + 1))\t", attributes: attrs), at: 0)
            }
            para.addAttribute(.paragraphStyle, value: p, range: NSRange(location: 0, length: para.length))
            result.append(para)
        }
        full = NSRange(location: paragraphs.first!.location, length: NSMaxRange(paragraphs.last!) - paragraphs.first!.location)
        guard textView.shouldChangeText(in: full, replacementString: result.string) else { return }
        storage.replaceCharacters(in: full, with: result)
        textView.didChangeText()
        textView.setSelectedRange(NSRange(location: full.location + result.length - (result.string.hasSuffix("\n") ? 1 : 0), length: 0))
    }

    // MARK: - Insert

    func insert(_ s: NSAttributedString) {
        let textView = activeTextView
        let r = textView.selectedRange()
        guard textView.shouldChangeText(in: r, replacementString: s.string) else { return }
        textView.textStorage?.replaceCharacters(in: r, with: s)
        textView.didChangeText()
        textView.setSelectedRange(NSRange(location: r.location + s.length, length: 0))
        window?.makeFirstResponder(textView)
    }

    private func imageAttachment(_ image: NSImage, width: CGFloat) -> NSAttributedString {
        let attachment = NSTextAttachment()
        attachment.attachmentCell = ImageCell(imageCell: image)
        let maxWidth = paged.setup(at: textView.selectedRange().location).columnWidth
        let w = min(width, maxWidth)
        let size = NSSize(width: w, height: w * image.size.height / max(1, image.size.width))
        if let tiff = image.tiffRepresentation, let png = NSBitmapImageRep(data: tiff)?.representation(using: .png, properties: [:]) {
            let wrapper = FileWrapper(regularFileWithContents: png)
            wrapper.preferredFilename = "image.png"
            attachment.fileWrapper = wrapper
        }
        attachment.bounds = NSRect(origin: .zero, size: size)
        let s = NSMutableAttributedString(attachment: attachment)
        s.addAttributes(textView.typingAttributes.filter { $0.key == .paragraphStyle }, range: NSRange(location: 0, length: s.length))
        return s
    }

    @objc func insertImageAction(_ sender: Any?) {
        let panel = NSOpenPanel()
        panel.allowedContentTypes = [.image]
        guard panel.runModal() == .OK, let url = panel.url, let image = NSImage(contentsOf: url) else { return }
        if markupSession != nil { markupInsertImage(url); return }
        insert(imageAttachment(image, width: image.size.width))
    }

    @objc func showStampsAction(_ sender: Any?) {
        let vc = StampLibraryViewController { [weak self] cg in
            guard let self else { return }
            // A stamp or signature is put over the text at the caret (in front of the text, multiplied like ink),
            // as one undoable step.
            let image = NSImage(cgImage: cg, size: NSSize(width: cg.width, height: cg.height))
            let at = self.activeTextView.selectedRange().location
            let undo = self.window?.undoManager
            undo?.beginUndoGrouping()
            self.insert(self.imageAttachment(image, width: cg.width > cg.height * 2 ? 170 : 120))
            self.setImageWrap(at, .inFront)
            self.changeImage(at, name: L("Signature or Stamp")) { _, p in p.ink = true }
            undo?.endUndoGrouping()
            undo?.setActionName(L("Signature or Stamp"))
        }
        vc.popover = NSPopover.present(vc, from: sender, toolbarItems: [toolbarController.item(for: Cmd.stamps), toolbarController.item(id: "insert")],
                                       fallback: (NSRect(x: textView.visibleRect.midX, y: textView.visibleRect.minY + 20, width: 1, height: 1), textView))
    }

    @objc func insertPageBreakAction(_ sender: Any?) {
        insert(NSAttributedString(string: "\u{000C}", attributes: textView.typingAttributes))
    }

    @objc func insertDateAction(_ sender: Any?) {
        insert(NSAttributedString(string: Date().formatted(date: .long, time: .omitted), attributes: textView.typingAttributes))
    }

    // MARK: - View & export

    @objc func zoomInAction(_ sender: Any?) {
        if let pane = markupSource { pane.setFontSize(pane.font.pointSize + 1); return }
        scrollView.magnification = min(3, scrollView.magnification + 0.1)
    }
    @objc func zoomOutAction(_ sender: Any?) {
        if let pane = markupSource { pane.setFontSize(pane.font.pointSize - 1); return }
        scrollView.magnification = max(0.25, scrollView.magnification - 0.1)
    }
    @objc func actualSizeAction(_ sender: Any?) {
        if let pane = markupSource { pane.setFontSize(MarkupSourcePane.font.pointSize); return }
        scrollView.magnification = 1
    }
    func setZoom(_ z: CGFloat) { scrollView.magnification = z }
    func zoomToPageWidth() {
        guard markupSource == nil, let doc = scrollView.documentView else { return }
        scrollView.magnify(toFit: NSRect(x: 0, y: scrollView.documentVisibleRect.midY, width: doc.bounds.width, height: 1))
        statusBar.setZoom(scrollView.magnification)
    }
    @objc func toggleFormatBarAction(_ sender: Any?) {
        formatStrip.isEnabled.toggle()
        if formatStrip.isEnabled { scheduleFormatBar() } else { hideFormatBar() }
    }
    /// View › Ruler (⌘R): rulers belong to the Layout mode; showing them from Write or Review switches to Layout.
    @objc func toggleRulerAction(_ sender: Any?) {
        if ruler.isHidden && extras.mode != .layout { setMode(.layout); return }
        extras.rulerWanted = ruler.isHidden
        UserDefaults.standard.set(extras.rulerWanted, forKey: "doc.ruler")
        syncRulerVisibility()
    }

    /// Rulers show in the Pages view of the Layout mode when wanted; the Continuous and Text views have none.
    func syncRulerVisibility() {
        let shown = extras.rulerWanted && extras.mode == .layout && paged.viewMode != .web && markupSource == nil
        if shown != !ruler.isHidden { setRuler(shown: shown) }
    }

    /// Dashed line across the pages at a ruler boundary being dragged (nil removes it).
    func showRulerGuide(_ at: CGFloat?, from r: DocRuler) {
        let guide = extras.guide ?? {
            let v = RulerGuideView()
            scrollView.superview?.addSubview(v, positioned: .above, relativeTo: scrollView)
            extras.guide = v
            return v
        }()
        guard let at, let host = guide.superview else { guide.isHidden = true; return }
        let area = scrollView.frame
        if r === ruler {
            let x = host.convert(NSPoint(x: at, y: 0), from: r).x
            guide.vertical = true
            guide.frame = NSRect(x: x - 1, y: area.minY, width: 2, height: area.height)
        } else {
            let y = host.convert(NSPoint(x: 0, y: at), from: r).y
            guide.vertical = false
            guide.frame = NSRect(x: area.minX, y: y - 1, width: area.width, height: 2)
        }
        guide.isHidden = false
        guide.needsDisplay = true
    }

    func setRuler(shown: Bool) {
        ruler.isHidden = !shown
        verticalRuler.isHidden = !shown
        rulerHeight?.constant = shown ? DocRuler.height : 0
        rulerWidth?.constant = shown ? DocRuler.height : 0
        refreshRulers()
    }

    @objc func findAction(_ sender: Any?) {
        if let pane = markupSource { pane.find(.showFindInterface); return }
        finder.performAction(.showFindInterface)
    }

    @objc func searchChanged(_ sender: NSSearchField) {
        let q = sender.stringValue
        guard !q.isEmpty else { return }
        if let pane = markupSource { pane.search(q); return }
        let ns = textView.string as NSString
        let start = NSMaxRange(textView.selectedRange())
        var found = ns.range(of: q, options: [.caseInsensitive, .diacriticInsensitive], range: NSRange(location: start, length: ns.length - start))
        if found.location == NSNotFound { found = ns.range(of: q, options: [.caseInsensitive, .diacriticInsensitive]) }
        guard found.location != NSNotFound else { NSSound.beep(); return }
        textView.setSelectedRange(found)
        paged.scrollRangeToVisible(found)
    }

    // MARK: - Validation

    func validateToolbarItem(_ item: NSToolbarItem) -> Bool {
        let menuItem = NSMenuItem(title: item.label, action: item.action, keyEquivalent: "")
        menuItem.tag = item.tag
        return validateMenuItem(menuItem)
    }

    /// Ruler, comments, side panel and status bar shown before "Hide All Panels", brought back after.
    private var panelsBefore: (ruler: Bool, comments: Bool, sidebar: DocSidebar.Page?, status: Bool)? {
        get { extras.panelsBefore }
        set { extras.panelsBefore = newValue }
    }

    @objc func toggleAllPanelsAction(_ sender: Any?) {
        Panels.toggleAll(in: window) { [self] hide in
            if hide {
                panelsBefore = (!ruler.isHidden, comments.shown, sidebar.isHidden ? nil : sidebar.page, !statusBar.isHidden)
                extras.navigatorBefore = !navigatorSide.isHidden
                setNavigator(shown: false)
                setRuler(shown: false)
                setComments(shown: false)
                // Temporary: not remembered for the next window.
                setSidebar(nil)
                setStatusBar(shown: false)
            } else if let before = panelsBefore {
                setRuler(shown: before.ruler)
                setComments(shown: before.comments)
                setSidebar(before.sidebar)
                setStatusBar(shown: before.status)
                setNavigator(shown: extras.navigatorBefore ?? false)
                panelsBefore = nil
            }
        }
    }

    func window(_ window: NSWindow, willUseFullScreenPresentationOptions proposedOptions: NSApplication.PresentationOptions) -> NSApplication.PresentationOptions {
        Panels.fullScreenOptions   // bars slide in only at the top edge
    }

    func validateMenuItem(_ item: NSMenuItem) -> Bool {
        if let allowed = validateInMarkup(item) { return allowed }
        // These commands operate on body structures; do not silently edit the body while the
        // user is selecting text in a header/footer. Ordinary text formatting remains available.
        if headerEditor != nil {
            switch item.action {
            case #selector(insertTableAction(_:)), #selector(tableRowAction(_:)), #selector(tableColumnAction(_:)),
                 #selector(deleteTableAction(_:)), #selector(mergeCellsAction(_:)), #selector(splitCellsAction(_:)),
                 #selector(sortTableAction(_:)), #selector(tableFormulaAction(_:)), #selector(textToTableAction(_:)),
                 #selector(tableToTextAction(_:)), #selector(tablePropertiesAction(_:)), #selector(tableAutoFormatAction(_:)),
                 #selector(newCommentAction(_:)), #selector(deleteCommentAction(_:)), #selector(resolveCommentAction(_:)),
                 #selector(insertFootnoteAction(_:)), #selector(editFootnoteAction(_:)), #selector(deleteFootnoteAction(_:)),
                 #selector(insertTOCAction(_:)), #selector(updateTOCAction(_:)), #selector(insertSectionBreakAction(_:)),
                 #selector(insertPageBreakAction(_:)), #selector(imagePropertiesAction(_:)), #selector(imageWrapAction(_:)),
                 #selector(insertCaptionAction(_:)), #selector(formatPainterAction(_:)), #selector(dropCapAction(_:)),
                 #selector(bulletsAndNumberingAction(_:)), #selector(outlineNumberingAction(_:)),
                 #selector(demoteListAction(_:)), #selector(promoteListAction(_:)):
                return false
            default: break
            }
        }
        if item.action == #selector(toggleAllPanelsAction(_:)) {
            item.title = Panels.allHidden(in: window) ? L("Show All Panels") : L("Hide All Panels")
            return true
        }
        let attrs = currentAttributes
        let font = attrs[.font] as? NSFont
        let traits = font.map { NSFontManager.shared.traits(of: $0) } ?? []
        switch item.action {
        case #selector(editTechnicalElementAction(_:)): return selectedTechnicalElement != nil
        case #selector(toggleBold(_:)): item.state = traits.contains(.boldFontMask) ? .on : .off
        case #selector(toggleItalic(_:)): item.state = traits.contains(.italicFontMask) ? .on : .off
        case #selector(toggleUnderline(_:)): item.state = (attrs[.underlineStyle] as? Int ?? 0) != 0 ? .on : .off
        case #selector(toggleStrike(_:)): item.state = (attrs[.strikethroughStyle] as? Int ?? 0) != 0 ? .on : .off
        case #selector(alignAction(_:)):
            let a = (attrs[.paragraphStyle] as? NSParagraphStyle)?.alignment ?? .natural
            let mine: [NSTextAlignment] = [.left, .center, .right, .justified]
            item.state = mine[max(0, min(3, item.tag))] == a || (item.tag == 0 && a == .natural) ? .on : .off
        case #selector(toggleFormatBarAction(_:)):
            item.title = formatStrip.isEnabled ? L("Hide Format Bar") : L("Show Format Bar")
        case #selector(modeAction(_:)): item.state = extras.mode.rawValue == item.tag ? .on : .off
        case #selector(marginPresetAction(_:)): item.state = currentMarginPreset() == item.tag ? .on : .off
        case #selector(orientationAction(_:)): item.state = isLandscape == (item.tag == 1) ? .on : .off
        case #selector(togglePageNumbersAction(_:)): item.state = hasPageNumbers ? .on : .off
        case #selector(toggleStylesAction(_:)): item.state = !sidebar.isHidden && sidebar.page == .styles ? .on : .off
        case #selector(toggleNavigatorAction(_:)): item.state = !navigatorSide.isHidden ? .on : .off
        case #selector(toggleFormatPanelAction(_:)): item.state = !sidebar.isHidden && sidebar.page == .format ? .on : .off
        case #selector(toggleInspectorAction(_:)): item.state = !sidebar.isHidden ? .on : .off
        case #selector(toggleStatusBarAction(_:)): item.title = statusBar.isHidden ? L("Show Status Bar") : L("Hide Status Bar")
        case #selector(viewModeAction(_:)): item.state = paged.viewMode.rawValue == item.tag ? .on : .off
        case #selector(mergeCellsAction(_:)), #selector(splitCellsAction(_:)), #selector(sortTableAction(_:)), #selector(tableFormulaAction(_:)),
             #selector(tableToTextAction(_:)), #selector(tablePropertiesAction(_:)), #selector(tableAutoFormatAction(_:)): return isInTable
        case #selector(textToTableAction(_:)): return !isInTable
        case #selector(dropCapAction(_:)): return headerEditor == nil
        case #selector(toggleHyphenationAction(_:)): item.state = doc?.hyphenate == true ? .on : .off
        case #selector(applyCharacterStyleAction(_:)):
            let ids = [nil] + styleSheet.characterStyles.map(\.id)
            item.state = ids.indices.contains(item.tag) && ids[item.tag] == currentAttributes[.docCharStyle] as? String ? .on : .off
        case #selector(tableRowAction(_:)), #selector(tableColumnAction(_:)), #selector(deleteTableAction(_:)): return isInTable
        case #selector(columnsAction(_:)): item.state = currentSetup.columns == item.tag + 1 ? .on : .off
        case #selector(editFootnoteAction(_:)), #selector(deleteFootnoteAction(_:)): return noteAtCursor != nil
        case #selector(deleteCommentAction(_:)): return commentAtCursor != nil
        case #selector(resolveCommentAction(_:)):
            item.title = commentAtCursor?.resolved == true ? L("Reopen Comment") : L("Resolve Comment")
            return commentAtCursor != nil
        case #selector(toggleCommentsAction(_:)): item.state = comments.shown ? .on : .off
        case #selector(removeLinkAction(_:)): return linkAtCursor != nil
        case #selector(updateTOCAction(_:)): return TOC.range(in: storage) != nil
        case #selector(formatPainterAction(_:)): item.state = painter.armed ? .on : .off
        case #selector(toggleRulerAction(_:)):
            item.title = ruler.isHidden ? L("Show Ruler") : L("Hide Ruler")
            return paged.viewMode != .web && markupSource == nil
        case #selector(toggleTrackChangesAction(_:)): item.state = isTrackingChanges ? .on : .off
        case #selector(toggleMarkupAction(_:)): item.state = review.showMarkup ? .on : .off
        case #selector(acceptChangeAction(_:)), #selector(rejectChangeAction(_:)): return !changesAtSelection.isEmpty
        case #selector(nextChangeAction(_:)), #selector(previousChangeAction(_:)), #selector(acceptAllChangesAction(_:)),
             #selector(rejectAllChangesAction(_:)): return Revisions.has(storage)
        default: break
        }
        return true
    }

    func windowWillReturnUndoManager(_ window: NSWindow) -> UndoManager? { doc?.undoManager }
}

/// Closure target for controls inside save panels.
final class PopupObserver: NSObject {
    let handler: () -> Void
    init(_ handler: @escaping () -> Void) { self.handler = handler }
    @objc func changed() { handler() }
}

extension DocWindowController: PanelHiding {}
