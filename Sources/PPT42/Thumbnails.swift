import AppKit
import Shared

/// Cached slide pictures; reused while the slide (and the deck's look) are unchanged.
final class ThumbnailCache {
    private typealias Entry = (slide: Slide, width: Int, number: Int, image: NSImage)
    private let cache = RenderCache<UUID, Entry>(mebibytes: 32, capacity: 96)

    // One shared appearance per cache. Comparing the model avoids reflection and
    // includes layout edits, theme mappings and master objects with unchanged counts.
    struct Appearance: Equatable {
        let size: CGSize
        let theme: Theme
        let master: Master
        let layouts: [Layout]
        let mediaVersion: UUID

        init(_ deck: Deck) {
            size = deck.size
            theme = deck.theme
            master = deck.master
            layouts = deck.layouts
            mediaVersion = deck.mediaVersion
        }
    }
    private var appearance: Appearance?

    func image(_ slide: Slide, index: Int, deck: Deck, width: Int) -> NSImage {
        let current = Appearance(deck)
        if appearance != current {
            cache.removeAll()
            appearance = current
        }
        let number = Renderer.number(of: index, deck: deck)
        if let c = cache[slide.uid], c.width == width, c.number == number, c.slide == slide { return c.image }
        var o = RenderOptions()
        o.number = number
        let img = Renderer.nsImage(slide, deck: deck, pixelWidth: width, options: o)
        if let size = Renderer.bitmapSize(deck: deck, pixelWidth: width) {
            cache.insert((slide, width, number, img), for: slide.uid, cost: size.width * size.height * 4)
        }
        return img
    }

    func clear() { cache.removeAll(); appearance = nil }
}

final class ThumbnailRow: NSTableRowView {
    override func drawSelection(in dirtyRect: NSRect) {}
}

final class ThumbnailCell: NSView {
    var image: NSImage? { didSet { needsDisplay = true } }
    var number = 1 { didSet { needsDisplay = true } }
    /// Shown instead of the number (master view: M, layout numbers).
    var label: String? { didSet { needsDisplay = true } }
    var selected = false { didSet { needsDisplay = true } }
    var isCurrent = false { didSet { needsDisplay = true } }
    var slideHidden = false { didSet { needsDisplay = true } }
    var hasTransition = false
    var aspect: CGFloat = 16.0 / 9

    override var isFlipped: Bool { true }

    var slideRect: CGRect {
        let left: CGFloat = 30, right: CGFloat = 12
        let w = bounds.width - left - right
        return CGRect(x: left, y: 6, width: w, height: w / aspect).integral
    }

    override func draw(_ dirtyRect: NSRect) {
        let r = slideRect
        let num = NSAttributedString(string: label ?? "\(number)", attributes: [.font: NSFont.monospacedDigitSystemFont(ofSize: 11, weight: isCurrent ? .semibold : .regular),
                                                                       .foregroundColor: isCurrent ? NSColor.labelColor : NSColor.secondaryLabelColor])
        num.draw(at: CGPoint(x: r.minX - 8 - num.size().width, y: r.minY))
        if slideHidden, let eye = NSImage.suite("eye.slash", nil, pointSize: 9) {
            let tinted = NSImage(size: eye.size, flipped: false) { b in eye.draw(in: b); NSColor.secondaryLabelColor.set(); b.fill(using: .sourceAtop); return true }
            tinted.draw(in: CGRect(x: r.minX - 8 - eye.size.width, y: r.minY + 16, width: eye.size.width, height: eye.size.height))
        }
        if hasTransition, let t = NSImage.suite("rectangle.righthalf.inset.filled.arrow.right", nil, pointSize: 9) {
            let tinted = NSImage(size: t.size, flipped: false) { b in t.draw(in: b); NSColor.tertiaryLabelColor.set(); b.fill(using: .sourceAtop); return true }
            tinted.draw(in: CGRect(x: r.minX - 8 - t.size.width, y: r.maxY - t.size.height, width: t.size.width, height: t.size.height))
        }
        if selected {
            let ring = NSBezierPath(roundedRect: r.insetBy(dx: -3.5, dy: -3.5), xRadius: 4, yRadius: 4)
            ring.lineWidth = 3
            (isCurrent ? NSColor.controlAccentColor : NSColor.controlAccentColor.withAlphaComponent(0.5)).setStroke()
            ring.stroke()
        }
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowBlurRadius = 2
        shadow.shadowOffset = NSSize(width: 0, height: -1)
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.3)
        shadow.set()
        NSColor.white.setFill()
        r.fill()
        NSGraphicsContext.restoreGraphicsState()
        image?.draw(in: r, from: .zero, operation: .sourceOver, fraction: slideHidden ? 0.45 : 1, respectFlipped: true, hints: [.interpolation: NSImageInterpolation.high.rawValue])
        NSColor.separatorColor.setStroke()
        NSBezierPath(rect: r.insetBy(dx: -0.5, dy: -0.5)).stroke()
    }
}

/// Sidebar: slide thumbnails (select, multi-select, drag to reorder, context menu).
final class ThumbnailsController: NSViewController, NSTableViewDataSource, NSTableViewDelegate, NSMenuDelegate {
    weak var owner: DeckWindowController?
    let table = ThumbnailTable()
    let cache = ThumbnailCache()
    private var syncing = false
    static let rowType = NSPasteboard.PasteboardType("com.sfzorin.ppt42.slide-rows")

    init(owner: DeckWindowController) {
        self.owner = owner
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override func loadView() {
        if table.tableColumns.isEmpty {
            let column = NSTableColumn(identifier: .init("slide"))
            column.resizingMask = .autoresizingMask
            table.addTableColumn(column)
        }
        table.columnAutoresizingStyle = .uniformColumnAutoresizingStyle
        table.headerView = nil
        table.dataSource = self
        table.delegate = self
        table.allowsMultipleSelection = true
        table.backgroundColor = .clear
        table.intercellSpacing = NSSize(width: 0, height: 6)
        table.selectionHighlightStyle = .none
        table.style = .plain
        table.registerForDraggedTypes([Self.rowType])
        table.setDraggingSourceOperationMask(.move, forLocal: true)
        table.owner = owner
        let menu = NSMenu()
        menu.delegate = self
        table.menu = menu
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        scroll.contentInsets = NSEdgeInsets(top: 8, left: 0, bottom: 8, right: 0)
        let effect = NSVisualEffectView()
        effect.material = .sidebar
        effect.blendingMode = .behindWindow
        scroll.translatesAutoresizingMaskIntoConstraints = false
        effect.addSubview(scroll)
        NSLayoutConstraint.activate([
            scroll.leadingAnchor.constraint(equalTo: effect.leadingAnchor), scroll.trailingAnchor.constraint(equalTo: effect.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: effect.safeAreaLayoutGuide.topAnchor), scroll.bottomAnchor.constraint(equalTo: effect.bottomAnchor),
        ])
        view = effect
        view.postsFrameChangedNotifications = true
        NotificationCenter.default.addObserver(forName: NSView.frameDidChangeNotification, object: view, queue: .main) { [weak self] _ in
            guard let self else { return }
            self.table.noteHeightOfRows(withIndexesChanged: IndexSet(0..<self.table.numberOfRows))
            // Row heights follow the sidebar width: keep the current slide in view after a resize.
            self.revealCurrent()
        }
    }

    override func viewDidAppear() {
        super.viewDidAppear()
        // The first layout of a narrow window changes row heights after the initial scroll; reveal once it settles.
        DispatchQueue.main.async { [weak self] in self?.revealCurrent() }
    }

    /// The row of the current slide (or the edited layout in master view).
    var currentRow: Int? {
        guard let owner else { return nil }
        let row = masterMode ? owner.editedLayout.map { $0 + 1 } ?? 0 : owner.current
        return row < table.numberOfRows ? row : nil
    }

    /// Scrolls the current slide's thumbnail fully into view (open, sidebar resize, selection change).
    func revealCurrent() {
        guard isViewLoaded, let row = currentRow, let clip = table.enclosingScrollView?.contentView else { return }
        table.layoutSubtreeIfNeeded()
        let r = table.rect(ofRow: row)
        let visible = clip.documentVisibleRect
        guard r.minY < visible.minY || r.maxY > visible.maxY else { return }
        table.scrollRowToVisible(row)
    }

    /// The current slide's thumbnail lies within the visible part of the list.
    var currentRowVisible: Bool {
        guard let row = currentRow, let clip = table.enclosingScrollView?.contentView else { return false }
        table.layoutSubtreeIfNeeded()
        let r = table.rect(ofRow: row), visible = clip.documentVisibleRect
        return r.minY >= visible.minY - 0.5 && r.maxY <= visible.maxY + 0.5
    }

    var deck: Deck { owner?.deck ?? Deck.makeDefault() }

    func reload() {
        guard isViewLoaded else { return }
        table.reloadData()
        syncSelection()
    }

    /// Redraws only the slides that changed.
    func deckChanged(from old: Deck) {
        guard isViewLoaded else { return }
        let current = deck
        if masterMode || old.firstSlideNumber != current.firstSlideNumber ||
            ThumbnailCache.Appearance(old) != ThumbnailCache.Appearance(current) ||
            !old.slides.elementsEqual(current.slides, by: { $0.uid == $1.uid }) {
            table.reloadData()
        } else {
            var changed = IndexSet()
            for i in current.slides.indices where current.slides[i] != old.slides[i] { changed.insert(i) }
            if !changed.isEmpty { table.reloadData(forRowIndexes: changed, columnIndexes: [0]) }
        }
        syncSelection()
    }

    private var visibleRows: Range<Int> {
        let rows = table.rows(in: table.visibleRect)
        return rows.length > 0 ? rows.location..<NSMaxRange(rows) : 0..<0
    }

    func syncSelection() {
        guard isViewLoaded, let owner else { return }
        syncing = true
        if masterMode {
            let sel = owner.editedLayout.map { $0 + 1 } ?? 0
            table.selectRowIndexes([sel], byExtendingSelection: false)
            revealCurrent()
            for row in visibleRows {
                guard let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? ThumbnailCell else { continue }
                cell.selected = row == sel
                cell.isCurrent = row == sel
            }
            syncing = false
            return
        }
        table.selectRowIndexes(owner.slideSelection.filteredIndexSet { $0 < table.numberOfRows }, byExtendingSelection: false)
        revealCurrent()
        for row in visibleRows {
            guard let cell = table.view(atColumn: 0, row: row, makeIfNecessary: false) as? ThumbnailCell else { continue }
            cell.selected = owner.slideSelection.contains(row)
            cell.isCurrent = row == owner.current
        }
        syncing = false
    }

    var masterMode: Bool { owner?.mode == .master }

    func numberOfRows(in tableView: NSTableView) -> Int { masterMode ? 1 + deck.layouts.count : deck.slides.count }

    /// Master view: picture of the master (row 0) or a layout.
    func masterImage(_ row: Int, width: Int) -> NSImage {
        let layout = row == 0 ? nil : row - 1
        let objects = MasterView.sampleObjects(deck: deck, layout: layout)
        let scale = CGFloat(width) / deck.size.width
        let img = NSImage(size: NSSize(width: CGFloat(width), height: (deck.size.height * scale).rounded()), flipped: true) { [weak self] _ in
            guard let deck = self?.owner?.deck, let ctx = NSGraphicsContext.current?.cgContext else { return false }
            if let layout, !deck.layouts.indices.contains(layout) { return false }
            ctx.scaleBy(x: scale, y: scale)
            Renderer.drawMaster(deck: deck, objects: objects, in: ctx, layout: layout.map { deck.layouts[$0] })
            return true
        }
        return img
    }

    func tableView(_ tableView: NSTableView, heightOfRow row: Int) -> CGFloat {
        let w = max(60, table.bounds.width - 42)
        return w * deck.size.height / deck.size.width + 12
    }

    func tableView(_ tableView: NSTableView, rowViewForRow row: Int) -> NSTableRowView? { ThumbnailRow() }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let cell = (tableView.makeView(withIdentifier: .init("thumb"), owner: nil) as? ThumbnailCell) ?? ThumbnailCell()
        cell.identifier = .init("thumb")
        if masterMode {
            cell.aspect = deck.size.width / deck.size.height
            cell.label = row == 0 ? "M" : "\(row)"
            cell.slideHidden = false
            cell.hasTransition = false
            cell.toolTip = MasterView.label(deck: deck, layout: row == 0 ? nil : row - 1)
            cell.image = masterImage(row, width: Int(max(160, (table.bounds.width - 42) * (view.window?.backingScaleFactor ?? 2))))
            let sel = (owner?.editedLayout).map { $0 + 1 } ?? 0
            cell.selected = row == sel
            cell.isCurrent = row == sel
            return cell
        }
        cell.label = nil
        cell.toolTip = nil
        guard deck.slides.indices.contains(row) else { return cell }
        let s = deck.slides[row]
        cell.aspect = deck.size.width / deck.size.height
        cell.number = Renderer.number(of: row, deck: deck)
        cell.slideHidden = s.hidden
        cell.hasTransition = s.transition.kind != .none
        let scale = view.window?.backingScaleFactor ?? 2
        cell.image = cache.image(s, index: row, deck: deck, width: Int(max(160, (table.bounds.width - 42) * scale).rounded()))
        cell.selected = owner?.slideSelection.contains(row) ?? false
        cell.isCurrent = row == owner?.current
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !syncing, let owner else { return }
        if masterMode {
            let r = table.selectedRow
            if r >= 0 { owner.selectMaster(r == 0 ? nil : r - 1) }
            return
        }
        let rows = table.selectedRowIndexes
        guard !rows.isEmpty else { syncSelection(); return }
        let clicked = table.clickedRow >= 0 && rows.contains(table.clickedRow) ? table.clickedRow : (rows.contains(owner.current) ? owner.current : rows.first!)
        if clicked != owner.current || rows.count == 1 { owner.select(slide: clicked) }
        owner.slideSelection = rows
        syncSelection()
    }

    // MARK: - Drag to reorder

    func tableView(_ tableView: NSTableView, pasteboardWriterForRow row: Int) -> NSPasteboardWriting? {
        if masterMode { return nil }
        let item = NSPasteboardItem()
        item.setString("\(row)", forType: Self.rowType)
        return item
    }

    func tableView(_ tableView: NSTableView, validateDrop info: NSDraggingInfo, proposedRow row: Int, proposedDropOperation op: NSTableView.DropOperation) -> NSDragOperation {
        guard info.draggingSource as? NSTableView === table else { return [] }
        if op == .on { tableView.setDropRow(row, dropOperation: .above) }
        return .move
    }

    func tableView(_ tableView: NSTableView, acceptDrop info: NSDraggingInfo, row: Int, dropOperation: NSTableView.DropOperation) -> Bool {
        let rows = (info.draggingPasteboard.pasteboardItems ?? []).compactMap { $0.string(forType: Self.rowType).flatMap(Int.init) }
        guard !rows.isEmpty, let owner else { return false }
        owner.moveSlides(rows, to: row)
        return true
    }

    // MARK: - Context menu

    func menuNeedsUpdate(_ menu: NSMenu) {
        menu.removeAllItems()
        if masterMode {
            if table.clickedRow >= 0 { owner?.selectMaster(table.clickedRow == 0 ? nil : table.clickedRow - 1) }
            for c in [Cmd.newLayout, Cmd.duplicateLayout, Cmd.renameLayout, Cmd.deleteLayout] { menu.addItem(c.menuItem()) }
            return
        }
        if table.clickedRow >= 0, owner?.slideSelection.contains(table.clickedRow) == false { owner?.select(slide: table.clickedRow) }
        for c in [Cmd.newSlide, Cmd.duplicateSlide, Cmd.deleteSlide] { menu.addItem(c.menuItem()) }
        menu.addItem(.separator())
        menu.addItem(Cmd.hideSlide.menuItem())
        let layouts = NSMenuItem(title: L("Layout"), action: nil, keyEquivalent: "")
        let sub = NSMenu()
        for (i, l) in deck.layouts.enumerated() {
            let item = NSMenuItem(title: Themes.displayName(l), action: #selector(DeckWindowController.layoutAction(_:)), keyEquivalent: "")
            item.tag = i
            item.image = LayoutIcons.icon(l, deck: deck, width: 32)
            sub.addItem(item)
        }
        layouts.submenu = sub
        menu.addItem(layouts)
        let trans = NSMenuItem(title: L("Transition"), action: nil, keyEquivalent: "")
        trans.submenu = MenuBar.menu(L("Transition"), Cmd.transitions.menuElements)
        menu.addItem(trans)
    }
}

/// The thumbnail list: ⌫ deletes slides, ⌘C/⌘V copy slides.
final class ThumbnailTable: NSTableView {
    weak var owner: DeckWindowController?

    override func keyDown(with event: NSEvent) {
        if let c = event.charactersIgnoringModifiers?.unicodeScalars.first, [NSDeleteCharacter, NSBackspaceCharacter, NSDeleteFunctionKey].contains(Int(c.value)) {
            owner?.deleteSlideAction(nil)
            return
        }
        if event.keyCode == 36 { owner?.addSlide(layout: owner?.defaultNewLayout ?? 1); return }
        super.keyDown(with: event)
    }

    @objc func copy(_ sender: Any?) { owner?.copySlides() }
    @objc func cut(_ sender: Any?) { owner?.copySlides(); owner?.deleteSlideAction(nil) }
    @objc func paste(_ sender: Any?) { owner?.pasteObjects() }
    @objc func delete(_ sender: Any?) { owner?.deleteSlideAction(nil) }
}
