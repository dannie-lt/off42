import AppKit
import QuickLookThumbnailing

/// The start window every app shares (approved 2026-12-08, canvas page 4; DESIGN.md "Start window"). Left: the app's
/// icon, its code and caption ("DOC42", "Documents"), the actions with their shortcuts and the version. Right: one flat
/// list of recent files with search: pinned files first (a red pin by the date), then the rest, each with its
/// thumbnail, folder and date, and no headings. With no recent files the right side is a drop area. New always creates
/// a document at once; an app with templates gets "From Template…" (⇧⌘N), which opens the separate templates window.
/// The interface language is chosen in Settings (⌘,), not here.
public final class WelcomeWindowController: NSWindowController, NSSearchFieldDelegate {
    public struct Action {
        public let title: String
        public let action: Selector
        public let target: AnyObject?
        public init(_ title: String, action: Selector, target: AnyObject? = nil) {
            self.title = title
            self.action = action
            self.target = target
        }
    }

    public static let recentLimit = 30
    private static let size = NSSize(width: 900, height: 580)
    private static let sideWidth: CGFloat = 260

    private let app: Theme42.App
    private let caption: String
    private var actions: [Action]
    public let templates: TemplateSource
    private let search = NSSearchField()
    private let pane = NSView()
    private let recentScroll = NSScrollView()
    private let recentStack = FlippedStack()
    private lazy var templatesWindow = TemplatesWindowController(app: app, source: templates) { [weak self] in self?.close() }

    public init(app: Theme42.App, caption: String, actions: [Action], templates: TemplateSource = .none) {
        self.app = app
        self.caption = caption
        self.actions = actions
        self.templates = templates
        let window = NSWindow(contentRect: NSRect(origin: .zero, size: Self.size),
                              styleMask: [.titled, .closable, .miniaturizable, .fullSizeContentView],
                              backing: .buffered, defer: false)
        window.titlebarAppearsTransparent = true
        window.titleVisibility = .hidden
        window.title = app.name
        window.isMovableByWindowBackground = true
        window.standardWindowButton(.zoomButton)?.isHidden = true
        window.identifier = NSUserInterfaceItemIdentifier("Suite42Welcome")
        super.init(window: window)
        if templates.isAvailable, !self.actions.isEmpty {
            self.actions.insert(Action(L("From Template…"), action: #selector(TemplateOpening.newFromTemplateAction(_:))), at: 1)
        }

        let side = makeSide()
        let main = makeMain()
        let root = FileDropView { urls in
            for url in urls {
                NSDocumentController.shared.openDocument(withContentsOf: url, display: true) { _, _, error in
                    if let error { NSApp.presentError(error) }
                }
            }
        }
        for v in [side, main] { v.translatesAutoresizingMaskIntoConstraints = false; root.addSubview(v) }
        NSLayoutConstraint.activate([
            side.leadingAnchor.constraint(equalTo: root.leadingAnchor), side.topAnchor.constraint(equalTo: root.topAnchor),
            side.bottomAnchor.constraint(equalTo: root.bottomAnchor), side.widthAnchor.constraint(equalToConstant: Self.sideWidth),
            main.leadingAnchor.constraint(equalTo: side.trailingAnchor), main.trailingAnchor.constraint(equalTo: root.trailingAnchor),
            main.topAnchor.constraint(equalTo: root.topAnchor), main.bottomAnchor.constraint(equalTo: root.bottomAnchor),
        ])
        window.contentView = root
        window.setContentSize(Self.size)
        window.center()
        reloadRecent()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    public override func showWindow(_ sender: Any?) {
        reloadRecent()
        super.showWindow(sender)
        window?.makeFirstResponder(recentURLs.isEmpty ? nil : search)
        // K42_TEMPLATES=1: open the templates window too (snapshot checks).
        if ProcessInfo.processInfo.environment["K42_TEMPLATES"] != nil { DispatchQueue.main.async { self.showTemplates() } }
    }

    public override func close() {
        templatesWindow.close()
        super.close()
    }

    /// Opens the templates window (File › New from Template…, the "From Template…" button).
    public func showTemplates() {
        guard templates.isAvailable else { return }
        templatesWindow.showWindow(nil)
    }

    // MARK: Left: identity and actions

    private func makeSide() -> NSView {
        let icon = NSImageView(image: NSApp.applicationIconImage ?? NSImage())
        icon.imageScaling = .scaleProportionallyUpOrDown
        icon.translatesAutoresizingMaskIntoConstraints = false
        icon.widthAnchor.constraint(equalToConstant: 84).isActive = true
        icon.heightAnchor.constraint(equalToConstant: 84).isActive = true
        icon.setAccessibilityElement(false)
        let name = NSTextField(labelWithString: app.name)
        name.font = .systemFont(ofSize: 24, weight: .bold)
        name.alignment = .center
        let sub = NSTextField(labelWithString: caption)
        sub.font = .systemFont(ofSize: 13.5)
        sub.textColor = .secondaryLabelColor
        sub.alignment = .center

        let width = Self.sideWidth - 40
        let actionButtons = actions.enumerated().map { WelcomeActionButton($0.element, primary: $0.offset == 0) }
        actionButtons.forEach { $0.widthAnchor.constraint(equalToConstant: width).isActive = true }
        let buttons = NSStackView(views: actionButtons)
        buttons.orientation = .vertical
        buttons.spacing = 8
        buttons.alignment = .width

        let version = Bundle.main.infoDictionary?["CFBundleShortVersionString"] as? String ?? ""
        let ver = NSTextField(labelWithString: version.isEmpty ? "" : L("Version %@", version))
        ver.font = .systemFont(ofSize: 11)
        ver.textColor = .secondaryLabelColor

        let stack = NSStackView(views: [icon, name, sub, buttons, NSView(), ver])
        stack.orientation = .vertical
        stack.alignment = .centerX
        stack.spacing = 8
        stack.setCustomSpacing(4, after: icon)
        stack.setCustomSpacing(0, after: name)
        stack.setCustomSpacing(26, after: sub)
        stack.edgeInsets = NSEdgeInsets(top: 50, left: 20, bottom: 18, right: 20)

        let background = NSVisualEffectView()
        background.material = .sidebar
        background.blendingMode = .behindWindow
        let divider = NSBox()
        divider.boxType = .separator
        for v in [stack, divider] { v.translatesAutoresizingMaskIntoConstraints = false; background.addSubview(v) }
        NSLayoutConstraint.activate([
            stack.leadingAnchor.constraint(equalTo: background.leadingAnchor), stack.trailingAnchor.constraint(equalTo: background.trailingAnchor),
            stack.topAnchor.constraint(equalTo: background.topAnchor), stack.bottomAnchor.constraint(equalTo: background.bottomAnchor),
            divider.trailingAnchor.constraint(equalTo: background.trailingAnchor), divider.topAnchor.constraint(equalTo: background.topAnchor),
            divider.bottomAnchor.constraint(equalTo: background.bottomAnchor), divider.widthAnchor.constraint(equalToConstant: 1),
        ])
        return background
    }

    // MARK: Right: recent files

    private func makeMain() -> NSView {
        search.placeholderString = L("Search")
        search.delegate = self
        search.sendsSearchStringImmediately = true
        search.setAccessibilityLabel(L("Search recent files"))
        search.translatesAutoresizingMaskIntoConstraints = false
        search.widthAnchor.constraint(equalToConstant: 200).isActive = true

        recentStack.orientation = .vertical
        recentStack.alignment = .width
        recentStack.spacing = 2
        recentScroll.drawsBackground = false
        recentScroll.hasVerticalScroller = true
        recentScroll.autohidesScrollers = true
        recentScroll.documentView = recentStack
        recentStack.translatesAutoresizingMaskIntoConstraints = false
        NSLayoutConstraint.activate([
            recentStack.leadingAnchor.constraint(equalTo: recentScroll.contentView.leadingAnchor),
            recentStack.trailingAnchor.constraint(equalTo: recentScroll.contentView.trailingAnchor),
            recentStack.topAnchor.constraint(equalTo: recentScroll.contentView.topAnchor),
        ])

        let main = NSView()
        for v in [search, pane] { v.translatesAutoresizingMaskIntoConstraints = false; main.addSubview(v) }
        NSLayoutConstraint.activate([
            search.topAnchor.constraint(equalTo: main.topAnchor, constant: 12),
            search.trailingAnchor.constraint(equalTo: main.trailingAnchor, constant: -20),
            pane.topAnchor.constraint(equalTo: search.bottomAnchor, constant: 14),
            pane.leadingAnchor.constraint(equalTo: main.leadingAnchor, constant: 16),
            pane.trailingAnchor.constraint(equalTo: main.trailingAnchor, constant: -16),
            pane.bottomAnchor.constraint(equalTo: main.bottomAnchor, constant: -18),
        ])
        return main
    }

    public func controlTextDidChange(_ obj: Notification) { reloadRecent() }

    /// Recent files with the pinned ones first (pinned files stay even after they leave the system's recent list).
    private var recentURLs: [URL] {
        let all = NSDocumentController.shared.recentDocumentURLs
        #if APP_STORE
        SecurityScopedRecents.remember(all)
        #endif
        let pinned = RecentPins.urls.filter { FileManager.default.fileExists(atPath: $0.path) }
        let pinnedPaths = Set(pinned.map(\.standardizedFileURL.path))
        return pinned + all.filter { !pinnedPaths.contains($0.standardizedFileURL.path) }
    }

    private func reloadRecent() {
        recentStack.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let all = recentURLs
        let query = search.stringValue.trimmingCharacters(in: .whitespaces)
        search.isHidden = all.isEmpty
        let content: NSView
        if all.isEmpty {
            content = EmptyRecentView(onOpen: { url in Self.runOpenPanel(at: url) })
        } else {
            let urls = all.filter { query.isEmpty || $0.lastPathComponent.localizedCaseInsensitiveContains(query) }.prefix(Self.recentLimit)
            if urls.isEmpty {
                let empty = NSTextField(labelWithString: L("Nothing found"))
                empty.textColor = .secondaryLabelColor
                let box = NSStackView(views: [empty])
                box.edgeInsets = NSEdgeInsets(top: 8, left: 8, bottom: 8, right: 8)
                recentStack.addArrangedSubview(box)
            }
            for url in urls {
                let row = RecentRow(url: url, pinned: RecentPins.contains(url), onPin: { [weak self] in
                    RecentPins.toggle(url)
                    self?.reloadRecent()
                }) { [weak self] in
                    #if APP_STORE
                    SecurityScopedRecents.beginAccess(url)
                    #endif
                    NSDocumentController.shared.openDocument(withContentsOf: url, display: true) { _, _, error in
                        if let error { NSApp.presentError(error) } else { self?.close() }
                    }
                }
                recentStack.addArrangedSubview(row)
            }
            content = recentScroll
        }
        guard content.superview !== pane else { return }
        pane.subviews.forEach { $0.removeFromSuperview() }
        content.translatesAutoresizingMaskIntoConstraints = false
        pane.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: pane.leadingAnchor), content.trailingAnchor.constraint(equalTo: pane.trailingAnchor),
            content.topAnchor.constraint(equalTo: pane.topAnchor), content.bottomAnchor.constraint(equalTo: pane.bottomAnchor),
        ])
    }

    /// The app's Open panel started in a folder (the place buttons of the empty start window).
    static func runOpenPanel(at directory: URL?) {
        let panel = NSOpenPanel()
        panel.allowsMultipleSelection = true
        if let directory { panel.directoryURL = directory }
        let controller = NSDocumentController.shared
        guard controller.runModalOpenPanel(panel, forTypes: nil) == NSApplication.ModalResponse.OK.rawValue else { return }
        for url in panel.urls {
            controller.openDocument(withContentsOf: url, display: true) { _, _, error in
                if let error { NSApp.presentError(error) }
            }
        }
    }
}

/// Where the templates window gets its templates.
public enum TemplateSource {
    /// No templates: no "From Template…" button or menu item.
    case none
    /// Cards with true-proportion previews; categories become chips above the grid ("All" first); `more` is an extra
    /// button left of Cancel (PPT42: Open Template File…).
    case cards(title: String, categories: [String], more: WelcomeWindowController.Action? = nil, () -> [WelcomeCard])
    /// The app's own chooser (LBL42: sheet or label printer, then templates); `close` is called after a pick.
    case custom(title: String, (_ close: @escaping () -> Void) -> NSView)

    public var isAvailable: Bool { if case .none = self { return false } else { return true } }

    var title: String {
        switch self {
        case .none: return ""
        case .cards(let title, _, _, _), .custom(let title, _): return title
        }
    }
}

/// File › New from Template… (⇧⌘N), handled by each app's delegate: it shows the templates window.
@objc public protocol TemplateOpening {
    @objc func newFromTemplateAction(_ sender: Any?)
}

/// Files pinned to the top of the start window's recent list (per app; kept as paths).
public enum RecentPins {
    private static let key = "Suite42.pinnedRecents"

    public static var urls: [URL] {
        (UserDefaults.standard.stringArray(forKey: key) ?? []).map { URL(fileURLWithPath: $0) }
    }

    public static func contains(_ url: URL) -> Bool {
        (UserDefaults.standard.stringArray(forKey: key) ?? []).contains(url.standardizedFileURL.path)
    }

    public static func toggle(_ url: URL) {
        var paths = UserDefaults.standard.stringArray(forKey: key) ?? []
        let path = url.standardizedFileURL.path
        if let i = paths.firstIndex(of: path) { paths.remove(at: i) } else { paths.insert(path, at: 0) }
        UserDefaults.standard.set(paths, forKey: key)
    }
}

private final class FlippedStack: NSStackView {
    override var isFlipped: Bool { true }
}

/// The window's content: accepts files dropped anywhere on it.
private final class FileDropView: NSView {
    private let open: ([URL]) -> Void
    init(open: @escaping ([URL]) -> Void) {
        self.open = open
        super.init(frame: .zero)
        registerForDraggedTypes([.fileURL])
    }
    required init?(coder: NSCoder) { fatalError("not supported") }

    private func urls(_ info: NSDraggingInfo) -> [URL] {
        info.draggingPasteboard.readObjects(forClasses: [NSURL.self], options: [.urlReadingFileURLsOnly: true]) as? [URL] ?? []
    }
    override func draggingEntered(_ sender: NSDraggingInfo) -> NSDragOperation { urls(sender).isEmpty ? [] : .copy }
    override func performDragOperation(_ sender: NSDraggingInfo) -> Bool {
        let list = urls(sender)
        guard !list.isEmpty else { return false }
        open(list)
        return true
    }
}

/// No recent files yet: a dashed drop area with the usual places to open from.
private final class EmptyRecentView: NSView {
    init(onOpen: @escaping (URL?) -> Void) {
        super.init(frame: .zero)
        let title = NSTextField(labelWithString: L("Recent files will appear here"))
        title.font = .systemFont(ofSize: 15, weight: .semibold)
        let hint = NSTextField(wrappingLabelWithString: L("Drag a file into this window or open it."))
        hint.textColor = .secondaryLabelColor
        hint.alignment = .center
        hint.preferredMaxLayoutWidth = 320
        let home = FileManager.default.homeDirectoryForCurrentUser
        var places: [(String, URL)] = []
        let iCloud = home.appendingPathComponent("Library/Mobile Documents/com~apple~CloudDocs")
        if FileManager.default.fileExists(atPath: iCloud.path) { places.append((L("iCloud Drive"), iCloud)) }
        for (name, dir) in [(L("Documents"), FileManager.SearchPathDirectory.documentDirectory),
                            (L("Downloads"), .downloadsDirectory), (L("Desktop"), .desktopDirectory)] {
            if let url = FileManager.default.urls(for: dir, in: .userDomainMask).first { places.append((name, url)) }
        }
        let chips = places.map { place in
            ActionChip(place.0) { onOpen(place.1) }
        }
        let row = NSStackView(views: chips)
        row.spacing = 8
        let stack = NSStackView(views: [title, hint, row])
        stack.orientation = .vertical
        stack.alignment = .centerX
        stack.spacing = 10
        stack.setCustomSpacing(18, after: hint)
        stack.translatesAutoresizingMaskIntoConstraints = false
        addSubview(stack)
        NSLayoutConstraint.activate([
            stack.centerXAnchor.constraint(equalTo: centerXAnchor), stack.centerYAnchor.constraint(equalTo: centerYAnchor),
            stack.leadingAnchor.constraint(greaterThanOrEqualTo: leadingAnchor, constant: 20),
        ])
    }
    required init?(coder: NSCoder) { fatalError("not supported") }

    override func draw(_ dirtyRect: NSRect) {
        // Apple system: a calm card (radius 14, faint fill), no dashed outline.
        let path = NSBezierPath(roundedRect: bounds, xRadius: Stage42.cardRadius, yRadius: Stage42.cardRadius)
        NSColor.labelColor.withAlphaComponent(0.04).setFill()
        path.fill()
    }
}

/// A small rounded pill button (places in the empty start window, template categories).
final class ActionChip: NSButton {
    private let handler: () -> Void
    var isOn = false { didSet { needsDisplay = true; font = .systemFont(ofSize: 12, weight: isOn ? .semibold : .regular) } }
    var pill = true

    init(_ title: String, handler: @escaping () -> Void) {
        self.handler = handler
        super.init(frame: .zero)
        self.title = title
        isBordered = false
        font = .systemFont(ofSize: 12)
        wantsLayer = true
        target = self
        action = #selector(clicked)
        translatesAutoresizingMaskIntoConstraints = false
        heightAnchor.constraint(equalToConstant: 28).isActive = true
    }
    required init?(coder: NSCoder) { fatalError("not supported") }

    @objc private func clicked() { handler() }

    override var intrinsicContentSize: NSSize {
        let s = super.intrinsicContentSize
        return NSSize(width: s.width + 24, height: 28)
    }
    override var wantsUpdateLayer: Bool { true }
    override func updateLayer() {
        layer?.cornerRadius = pill ? Stage42.buttonRadius : 6  // Apple system: rounded rectangles, not capsules
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let filled = pill || isOn
            layer?.backgroundColor = filled ? NSColor.labelColor.withAlphaComponent(0.08).cgColor : NSColor.clear.cgColor
        }
        contentTintColor = pill || isOn ? .labelColor : .secondaryLabelColor
    }
}

// MARK: - Action button

/// A start-window action: its title on the left and the menu shortcut on the right; the first is filled with the accent.
private final class WelcomeActionButton: NSButton {
    private let primary: Bool
    private let titleLabel: NSTextField
    private let shortcutLabel: NSTextField
    private var hovering = false { didSet { needsDisplay = true } }
    private var pressed = false { didSet { needsDisplay = true } }

    init(_ action: WelcomeWindowController.Action, primary: Bool) {
        self.primary = primary
        titleLabel = NSTextField(labelWithString: action.title)
        shortcutLabel = NSTextField(labelWithString: Self.shortcut(for: action.action) ?? "")
        super.init(frame: .zero)
        title = ""
        isBordered = false
        target = action.target
        self.action = action.action
        setAccessibilityLabel(action.title)
        if primary { keyEquivalent = "\r" }
        wantsLayer = true

        let fg: NSColor = primary ? .white : .labelColor
        titleLabel.font = .systemFont(ofSize: 13, weight: primary ? .semibold : .regular)
        titleLabel.textColor = fg
        titleLabel.lineBreakMode = .byTruncatingTail
        titleLabel.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        shortcutLabel.font = .systemFont(ofSize: 11)
        shortcutLabel.textColor = fg.withAlphaComponent(0.65)
        let spacer = NSView()
        spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let row = NSStackView(views: [titleLabel, spacer, shortcutLabel])
        row.spacing = 8
        row.edgeInsets = NSEdgeInsets(top: 0, left: 12, bottom: 0, right: 12)
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor), row.trailingAnchor.constraint(equalTo: trailingAnchor),
            row.centerYAnchor.constraint(equalTo: centerYAnchor),
            heightAnchor.constraint(equalToConstant: 32),
        ])
        translatesAutoresizingMaskIntoConstraints = false
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.cornerRadius = 8
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let color: NSColor
            if primary {
                color = pressed ? NSColor.controlAccentColor.blended(withFraction: 0.2, of: .black) ?? .controlAccentColor : .controlAccentColor
            } else {
                color = NSColor.labelColor.withAlphaComponent(pressed ? 0.16 : hovering ? 0.11 : 0.07)
            }
            layer?.backgroundColor = color.cgColor
        }
    }

    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }

    override func mouseDown(with event: NSEvent) {
        pressed = true
        super.mouseDown(with: event)   // tracks until mouse-up and sends the action
        pressed = false
    }

    /// The menu-bar shortcut for an action (e.g. "⌘N"), so the start window also teaches the keyboard.
    static func shortcut(for action: Selector) -> String? {
        func find(_ menu: NSMenu?) -> NSMenuItem? {
            for item in menu?.items ?? [] {
                if item.action == action, !item.keyEquivalent.isEmpty { return item }
                if let hit = find(item.submenu) { return hit }
            }
            return nil
        }
        guard let item = find(NSApp.mainMenu) else { return nil }
        let m = item.keyEquivalentModifierMask
        var s = ""
        if m.contains(.control) { s += "⌃" }
        if m.contains(.option) { s += "⌥" }
        if m.contains(.shift) || item.keyEquivalent != item.keyEquivalent.lowercased() { s += "⇧" }
        if m.contains(.command) { s += "⌘" }
        return s + item.keyEquivalent.uppercased()
    }
}

// MARK: - Recent row

/// One recent file: thumbnail, name and folder, then the pin (when pinned) and the date. Right-click pins or unpins it.
private final class RecentRow: NSButton {
    private let onClick: () -> Void
    private let onPin: () -> Void
    private let url: URL
    private let pinned: Bool
    private var hovering = false { didSet { needsDisplay = true } }
    private var pressed = false { didSet { needsDisplay = true } }

    init(url: URL, pinned: Bool, onPin: @escaping () -> Void, onClick: @escaping () -> Void) {
        self.url = url
        self.pinned = pinned
        self.onPin = onPin
        self.onClick = onClick
        super.init(frame: .zero)
        title = ""
        isBordered = false
        wantsLayer = true
        addTrackingArea(NSTrackingArea(rect: .zero, options: [.mouseEnteredAndExited, .activeAlways, .inVisibleRect], owner: self))
        target = self
        action = #selector(clicked)
        toolTip = url.path
        setAccessibilityLabel(pinned ? "\(url.lastPathComponent), \(L("Pinned"))" : url.lastPathComponent)

        let thumb = ThumbnailView(url: url)
        let name = NSTextField(labelWithString: url.lastPathComponent)
        name.font = .systemFont(ofSize: 13, weight: .medium)
        name.lineBreakMode = .byTruncatingMiddle
        name.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let folder = NSTextField(labelWithString: Self.folderText(url))
        folder.font = .systemFont(ofSize: 12)
        folder.textColor = .secondaryLabelColor
        folder.lineBreakMode = .byTruncatingHead
        folder.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let text = NSStackView(views: [name, folder])
        text.orientation = .vertical
        text.alignment = .leading
        text.spacing = 3
        text.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        let date = NSTextField(labelWithString: Self.dateText(url))
        date.font = .systemFont(ofSize: 12)
        date.textColor = .secondaryLabelColor
        date.setContentCompressionResistancePriority(.required, for: .horizontal)
        date.setContentHuggingPriority(.required, for: .horizontal)
        var trailing: [NSView] = [date]
        if pinned {
            let pin = NSImageView(image: PinMark.image)
            pin.toolTip = L("Pinned")
            pin.setAccessibilityLabel(L("Pinned"))
            trailing.insert(pin, at: 0)
        }
        let right = NSStackView(views: trailing)
        right.spacing = 6
        let row = NSStackView(views: [thumb, text, right])
        row.spacing = 12
        row.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 10)
        row.translatesAutoresizingMaskIntoConstraints = false
        addSubview(row)
        NSLayoutConstraint.activate([
            row.leadingAnchor.constraint(equalTo: leadingAnchor),
            row.trailingAnchor.constraint(equalTo: trailingAnchor),
            row.centerYAnchor.constraint(equalTo: centerYAnchor),
            heightAnchor.constraint(equalToConstant: 56),
        ])
        menu = makeMenu()
    }

    required init?(coder: NSCoder) { fatalError("not supported") }

    private func makeMenu() -> NSMenu {
        let menu = NSMenu()
        let pin = NSMenuItem(title: pinned ? L("Unpin") : L("Pin"), action: #selector(pinAction), keyEquivalent: "")
        pin.target = self
        let show = NSMenuItem(title: L("Show in Finder"), action: #selector(showAction), keyEquivalent: "")
        show.target = self
        menu.items = [pin, show]
        return menu
    }

    @objc private func clicked() { onClick() }
    @objc private func pinAction() { onPin() }
    @objc private func showAction() { NSWorkspace.shared.activateFileViewerSelecting([url]) }

    override func accessibilityCustomActions() -> [NSAccessibilityCustomAction]? {
        [NSAccessibilityCustomAction(name: pinned ? L("Unpin") : L("Pin")) { [weak self] in self?.onPin(); return true }]
    }

    override var wantsUpdateLayer: Bool { true }

    override func updateLayer() {
        layer?.cornerRadius = 8
        effectiveAppearance.performAsCurrentDrawingAppearance {
            let alpha: CGFloat = pressed ? 0.14 : hovering ? 0.07 : 0
            layer?.backgroundColor = NSColor.labelColor.withAlphaComponent(alpha).cgColor
        }
    }

    override func mouseEntered(with event: NSEvent) { hovering = true }
    override func mouseExited(with event: NSEvent) { hovering = false }

    override func mouseDown(with event: NSEvent) {
        pressed = true
        super.mouseDown(with: event)   // tracks until mouse-up and sends the action
        pressed = false
    }

    override func drawFocusRingMask() { NSBezierPath(roundedRect: bounds, xRadius: 8, yRadius: 8).fill() }
    override var focusRingMaskBounds: NSRect { bounds }

    /// "Documents › Clients" under the home folder (localized Finder names), otherwise the abbreviated path.
    static func folderText(_ url: URL) -> String {
        let dir = url.deletingLastPathComponent().standardizedFileURL
        let home = FileManager.default.homeDirectoryForCurrentUser.standardizedFileURL.pathComponents
        let parts = dir.pathComponents
        guard parts.count > home.count, Array(parts.prefix(home.count)) == home else {
            return (dir.path as NSString).abbreviatingWithTildeInPath
        }
        var names: [String] = []
        var path = URL(fileURLWithPath: home.joined(separator: "/").replacingOccurrences(of: "//", with: "/"))
        for p in parts.dropFirst(home.count) {
            path.appendPathComponent(p)
            names.append(FileManager.default.displayName(atPath: path.path))
        }
        if names.first == "Library", names.count > 2, names[1] == "Mobile Documents" { names = [L("iCloud Drive")] + names.dropFirst(3) }
        return (names.count > 3 ? ["…"] + names.suffix(3) : names).joined(separator: " › ")
    }

    /// Modification date: "Today, 10:42", "Yesterday" or "28 Nov 2026", in the app's language.
    static func dateText(_ url: URL) -> String {
        guard let date = try? url.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate else { return "" }
        let f = DateFormatter()
        f.locale = Locale(identifier: Language.current.rawValue)
        f.doesRelativeDateFormatting = true
        f.dateStyle = .medium
        f.timeStyle = Calendar.current.isDateInToday(date) || Calendar.current.isDateInYesterday(date) ? .short : .none
        return f.string(from: date)
    }
}

/// The pinned mark: a solid red pushpin, tilted, 17 pt (the owner found a thin grey pin too easy to miss).
enum PinMark {
    static let image: NSImage = {
        let side: CGFloat = 17
        let image = NSImage(size: NSSize(width: side, height: side), flipped: false) { rect in
            guard let pin = SuiteIcon.image("pin", side: side, solid: true) else { return false }
            let red = NSColor(name: nil) { $0.bestMatch(from: [.darkAqua, .aqua]) == .darkAqua
                ? NSColor(srgbRed: 1, green: 0.42, blue: 0.37, alpha: 1) : NSColor(srgbRed: 0.9, green: 0.28, blue: 0.24, alpha: 1) }
            NSGraphicsContext.saveGraphicsState()
            let t = NSAffineTransform()
            t.translateX(by: rect.midX, yBy: rect.midY)
            t.rotate(byDegrees: -30)
            t.translateX(by: -rect.midX, yBy: -rect.midY)
            t.concat()
            let tinted = NSImage(size: rect.size, flipped: false) { r in
                pin.draw(in: r)
                red.set()
                r.fill(using: .sourceAtop)
                return true
            }
            tinted.draw(in: rect)
            NSGraphicsContext.restoreGraphicsState()
            return true
        }
        image.accessibilityDescription = L("Pinned")
        return image
    }()
}

/// A recent file's preview in a 48 × 42 slot: the Quick Look thumbnail with a hairline and a soft shadow, or its icon.
private final class ThumbnailView: NSView {
    private var image: NSImage?
    private var isThumbnail = false

    init(url: URL) {
        super.init(frame: .zero)
        image = NSWorkspace.shared.icon(forFile: url.path)
        translatesAutoresizingMaskIntoConstraints = false
        widthAnchor.constraint(equalToConstant: 48).isActive = true
        heightAnchor.constraint(equalToConstant: 44).isActive = true
        setAccessibilityElement(false)
        let request = QLThumbnailGenerator.Request(fileAt: url, size: CGSize(width: 48, height: 44),
                                                   scale: NSScreen.main?.backingScaleFactor ?? 2, representationTypes: .thumbnail)
        QLThumbnailGenerator.shared.generateBestRepresentation(for: request) { [weak self] rep, _ in
            guard let rep else { return }
            DispatchQueue.main.async {
                self?.image = rep.nsImage
                self?.isThumbnail = true
                self?.needsDisplay = true
            }
        }
    }
    required init?(coder: NSCoder) { fatalError("not supported") }

    override func draw(_ dirtyRect: NSRect) {
        guard let image, image.size.width > 0, image.size.height > 0 else { return }
        let fit = min(bounds.width / image.size.width, bounds.height / image.size.height)
        let size = NSSize(width: image.size.width * fit, height: image.size.height * fit)
        let r = NSRect(x: bounds.midX - size.width / 2, y: bounds.midY - size.height / 2, width: size.width, height: size.height).integral
        guard isThumbnail else { image.draw(in: r); return }
        let outline = NSBezierPath(roundedRect: r, xRadius: 3, yRadius: 3)
        NSGraphicsContext.saveGraphicsState()
        let shadow = NSShadow()
        shadow.shadowColor = NSColor.black.withAlphaComponent(0.12)
        shadow.shadowBlurRadius = 2
        shadow.shadowOffset = NSSize(width: 0, height: -1)
        shadow.set()
        NSColor.white.setFill()
        outline.fill()
        NSGraphicsContext.restoreGraphicsState()
        NSGraphicsContext.saveGraphicsState()
        outline.addClip()
        image.draw(in: r)
        NSGraphicsContext.restoreGraphicsState()
        NSColor.separatorColor.setStroke()
        outline.lineWidth = 1
        outline.stroke()
    }
}
