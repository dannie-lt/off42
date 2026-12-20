import AppKit
import Shared
import NaturalLanguage

/// Bottom bar: page, words (of the selection), language, review state, view layout, zoom slider.
/// Views of a document: pages as printed, one continuous formatted column, or the file's own text.
enum DocView: Int, CaseIterable {
    case pages, continuous, text

    var title: String { [L("Pages"), L("Continuous"), L("Text")][rawValue] }
    /// ⌘1, ⌘2, ⌘3 (View menu and button tooltips).
    var key: String { "\(rawValue + 1)" }
    var symbol: String { ["pages", "continuous", "code"][rawValue] }
}

/// Word-style view buttons at the right end of the status bar, left of zoom: one per available view.
final class DocViewButtons: NSStackView {
    private(set) var buttons: [NSButton] = []
    var onSelect: ((DocView) -> Void)?
    private(set) var available: [DocView] = []
    private(set) var current: DocView = .pages

    init() {
        super.init(frame: .zero)
        spacing = 2
        identifier = NSUserInterfaceItemIdentifier("DOC42.viewSwitch")
        setAccessibilityLabel(L("View"))
        for view in DocView.allCases {
            let b = NSButton(image: Theme42.symbol(view.symbol, size: 11) ?? NSImage(), target: self, action: #selector(clicked(_:)))
            b.setButtonType(.pushOnPushOff)
            b.isBordered = false
            b.imagePosition = .imageOnly
            b.tag = view.rawValue
            b.wantsLayer = true
            b.layer?.cornerRadius = 4
            b.toolTip = "\(view.title) ⌘\(view.key)"
            b.setAccessibilityLabel(view.title)
            b.setAccessibilityHelp("⌘\(view.key)")
            b.identifier = NSUserInterfaceItemIdentifier("DOC42.view.\(["pages", "continuous", "text"][view.rawValue])")
            b.translatesAutoresizingMaskIntoConstraints = false
            b.widthAnchor.constraint(equalToConstant: 24).isActive = true
            b.heightAnchor.constraint(equalToConstant: 18).isActive = true
            buttons.append(b)
            addArrangedSubview(b)
        }
        isHidden = true
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    func button(_ view: DocView) -> NSButton { buttons[view.rawValue] }

    /// Only the views the format has; no buttons at all when there is a single view.
    func show(_ views: [DocView], current: DocView) {
        available = views
        self.current = current
        isHidden = views.count < 2
        for view in DocView.allCases { button(view).isHidden = !views.contains(view) }
        refresh()
    }

    override func viewDidChangeEffectiveAppearance() {
        super.viewDidChangeEffectiveAppearance()
        refresh()
    }

    private func refresh() {
        effectiveAppearance.performAsCurrentDrawingAppearance {
            for view in DocView.allCases {
                let b = button(view), on = view == current
                b.state = on ? .on : .off
                b.contentTintColor = on ? .controlAccentColor : .secondaryLabelColor
                b.layer?.backgroundColor = on ? NSColor.controlAccentColor.withAlphaComponent(0.2).cgColor : nil
            }
        }
    }

    @objc private func clicked(_ sender: NSButton) {
        guard let view = DocView(rawValue: sender.tag) else { return }
        refresh()   // a push-on/off button flips itself; the controller decides
        onSelect?(view)
    }
}

/// DOC42's status bar on the suite `StatusBar42`: page (Pages view), words (of the selection), language, the track
/// changes indicator and the count of changes and comments; page layout, views and zoom on the right. It is the only
/// place for the document's state: the window title carries the file name alone.
final class DocStatusBar: StatusBar42 {
    let page = StatusValue("", toolTip: L("Page"))
    let words: StatusValue
    let language: StatusValue
    /// "● Tracking Changes" while edits are recorded.
    let tracking = StatusValue("", toolTip: L("Track Changes"))
    /// "2 changes, 1 comment": a click goes to the next one.
    let review = StatusValue("", toolTip: L("Go to the next change or comment"))
    /// Pages | Continuous | Text, immediately left of the zoom control.
    let views = DocViewButtons()
    var onZoom: ((CGFloat) -> Void)? {
        get { zoom.onChange }
        set { zoom.onChange = newValue }
    }
    var onView: ((DocView) -> Void)? {
        get { views.onSelect }
        set { views.onSelect = newValue }
    }

    override init(frame: NSRect) {
        words = StatusValue("", toolTip: L("Word count"))
        language = StatusValue("", toolTip: L("Language"))
        super.init(frame: frame)
        leading.addArrangedSubview(page)
        leading.addArrangedSubview(words)
        leading.addArrangedSubview(language)
        leading.addArrangedSubview(tracking)
        leading.addArrangedSubview(review)
        tracking.stringValue = "● " + L("Tracking Changes")
        tracking.textColor = .systemRed
        tracking.identifier = NSUserInterfaceItemIdentifier("DOC42.status.tracking")
        review.identifier = NSUserInterfaceItemIdentifier("DOC42.status.review")
        page.identifier = NSUserInterfaceItemIdentifier("DOC42.status.page")
        for v in [page, tracking, review] { v.isHidden = true }
        // One set of view buttons only (Pages | Continuous | Text); the page arrangement (single, two, several
        // pages) lives in the View menu — a second icon group here read as a duplicate of the view buttons.
        accessories.addArrangedSubview(views)
        zoom.setRange(0.25, 3)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    func setZoom(_ z: CGFloat) { zoom.setZoom(z) }


    /// Dominant language of a text sample, in the interface language.
    static func languageName(_ text: String) -> String {
        let r = NLLanguageRecognizer()
        r.processString(String(text.prefix(4000)))
        guard let lang = r.dominantLanguage, lang != .undetermined else { return "" }
        return Locale.current.localizedString(forLanguageCode: lang.rawValue)?.capitalized ?? lang.rawValue
    }
}

extension DocWindowController {
    func updateStatusBar() {
        updateStatus()
        if !statusBar.isHidden, let pane = markupSource {
            // Text view: caret position and the file's language, encoding and line ending.
            let (line, column) = pane.caretPosition
            let sel = pane.textView.selectedRange()
            var left = L("Line %d, Column %d", line, column)
            if sel.length > 0 { left += " · " + L("%d selected", sel.length) }
            statusBar.words.stringValue = left
            var facts = [pane.language.name]
            if let doc {
                facts.append(String.localizedName(of: doc.textEncoding) + (doc.utf8BOM ? " BOM" : ""))
                facts.append(pane.textView.newline == "\r\n" || doc.lineEnding == "\r\n" ? "CRLF" : "LF")
            }
            statusBar.language.stringValue = facts.joined(separator: " · ")
            for v in [statusBar.page, statusBar.tracking, statusBar.review] { v.isHidden = true }
            languageKey = -1
            syncMarkupControls()
            return
        }
        guard !statusBar.isHidden, let storage = textView.textStorage else { return }
        updateReviewStatus()
        let sel = textView.selectedRange()
        let body = NSRange(location: 0, length: storage.length)
        let all = cachedBodyStats ?? TextStats.of(storage, body, layout: nil)
        cachedBodyStats = all
        if sel.length > 0 {
            let part = sel == body ? all : TextStats.of(storage, sel, layout: nil)
            statusBar.words.stringValue = L("%d of %d words, %d characters", part.words, all.words, part.characters)
        } else {
            statusBar.words.stringValue = L("%d words, %d characters", all.words, all.characters)
        }
        if languageKey != storage.length / 500 {
            languageKey = storage.length / 500
            // Markdown and HTML name their format before the text's language.
            let format = markupSession.map { $0.kind == .markdown ? "Markdown" : "HTML" }
            statusBar.language.stringValue = [format, DocStatusBar.languageName(storage.string)].compactMap { $0 }
                .filter { !$0.isEmpty }.joined(separator: " · ")
        }
        statusBar.setZoom(scroller.magnification)
        syncMarkupControls()
    }

    @objc func toggleStatusBarAction(_ sender: Any?) {
        setStatusBar(shown: statusBar.isHidden)
        UserDefaults.standard.set(!statusBar.isHidden, forKey: "doc.statusBar")
    }

    func setStatusBar(shown: Bool) {
        statusBar.isHidden = !shown
        statusHeight?.constant = shown ? DocStatusBar.height : 0
        if shown { updateStatusBar() }
    }

    @objc func viewModeAction(_ sender: Any?) {
        setViewMode(PagedView.ViewMode(rawValue: commandTag(of: sender)) ?? .single)
    }

    func setViewMode(_ m: PagedView.ViewMode) {
        if paged.viewMode != m { headerEditor?.commit() }
        if m != .web { extras.pagedMode = m }
        paged.viewMode = m
        if m == .multi, scroller.magnification > 0.6 { scroller.magnification = 0.5 }
        if m == .book, scroller.magnification > 0.8 { scroller.magnification = 0.7 }
        if m == .single || m == .web { scroller.magnification = max(scroller.magnification, 1) }
        syncRulerSetup()
        syncRulerVisibility()
        updateStatusBar()
    }
}
