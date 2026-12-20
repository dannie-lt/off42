import AppKit

/// Commands (⇧⌘O, Apple system): every command of the app's menu bar by name, including rare ones that are not on
/// screen. Typing filters by title and menu path; Return runs the selected command through the same target/action
/// as its menu item, so validation and Undo behave exactly as from the menu. ⌘K stays Insert Link where an editor
/// has links (the Mac convention), so the palette has its own shortcut.
public final class CommandPalette: NSObject, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate, NSWindowDelegate {
    public static let shared = CommandPalette()

    struct Entry { let title: String; let path: String; let item: NSMenuItem; let key: String }

    private var panel: NSPanel?
    private let field = NSSearchField()
    private let table = NSTableView()
    private var all: [Entry] = []
    private var shown: [Entry] = []
    private weak var target: NSWindow?

    @objc public func showCommandPaletteAction(_ sender: Any?) { show() }

    public func show() {
        target = NSApp.keyWindow ?? NSApp.mainWindow
        all = Self.entries(NSApp.mainMenu)
        let panel = self.panel ?? makePanel()
        self.panel = panel
        field.stringValue = ""
        filter()
        if let window = target {
            let f = window.frame
            panel.setFrameTopLeftPoint(NSPoint(x: f.midX - panel.frame.width / 2, y: f.maxY - 90))
        } else {
            panel.center()
        }
        panel.makeKeyAndOrderFront(nil)
        panel.makeFirstResponder(field)
    }

    /// Enabled, visible leaf items of a menu, with their menu path ("Format › Font").
    static func entries(_ menu: NSMenu?, path: String = "") -> [Entry] {
        guard let menu else { return [] }
        menu.update()
        var out: [Entry] = []
        for item in menu.items where !item.isSeparatorItem && !item.isHidden {
            if let sub = item.submenu {
                // The app menu's Services list is not a command.
                if sub === NSApp.servicesMenu { continue }
                let name = path.isEmpty ? (menu === NSApp.mainMenu && item == menu.items.first ? "" : item.title) : path + " › " + item.title
                out += entries(sub, path: name)
            } else if item.action != nil, item.isEnabled, !item.title.isEmpty {
                out.append(Entry(title: item.title.replacingOccurrences(of: "…", with: ""), path: path, item: item,
                                 key: Self.keyText(item)))
            }
        }
        return out
    }

    static func keyText(_ item: NSMenuItem) -> String {
        guard !item.keyEquivalent.isEmpty else { return "" }
        let m = item.keyEquivalentModifierMask
        var s = ""
        if m.contains(.control) { s += "⌃" }
        if m.contains(.option) { s += "⌥" }
        if m.contains(.shift) || item.keyEquivalent != item.keyEquivalent.lowercased() { s += "⇧" }
        if m.contains(.command) { s += "⌘" }
        return s + item.keyEquivalent.uppercased()
    }

    private func makePanel() -> NSPanel {
        let panel = NSPanel(contentRect: NSRect(x: 0, y: 0, width: 560, height: 360),
                            styleMask: [.titled, .fullSizeContentView, .nonactivatingPanel], backing: .buffered, defer: false)
        panel.titleVisibility = .hidden
        panel.titlebarAppearsTransparent = true
        panel.isMovableByWindowBackground = true
        panel.hidesOnDeactivate = true
        panel.becomesKeyOnlyIfNeeded = false
        panel.level = .floating
        panel.delegate = self
        panel.title = L("Commands")
        for b in [NSWindow.ButtonType.closeButton, .miniaturizeButton, .zoomButton] { panel.standardWindowButton(b)?.isHidden = true }

        let back = NSVisualEffectView()
        back.material = .popover
        back.state = .active
        back.wantsLayer = true
        back.layer?.cornerRadius = Stage42.cardRadius
        panel.contentView = back

        field.placeholderString = L("Search commands")
        field.font = .systemFont(ofSize: 15)
        field.delegate = self
        field.sendsSearchStringImmediately = true
        field.focusRingType = .none

        let column = NSTableColumn(identifier: .init("c"))
        table.addTableColumn(column)
        table.headerView = nil
        table.rowHeight = 30
        table.style = .plain
        table.backgroundColor = .clear
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.doubleAction = #selector(runSelected)
        table.setAccessibilityLabel(L("Commands"))
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.drawsBackground = false
        scroll.hasVerticalScroller = true

        for v in [field, scroll] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            back.addSubview(v)
        }
        NSLayoutConstraint.activate([
            field.topAnchor.constraint(equalTo: back.topAnchor, constant: 14),
            field.leadingAnchor.constraint(equalTo: back.leadingAnchor, constant: 14),
            field.trailingAnchor.constraint(equalTo: back.trailingAnchor, constant: -14),
            scroll.topAnchor.constraint(equalTo: field.bottomAnchor, constant: 10),
            scroll.leadingAnchor.constraint(equalTo: back.leadingAnchor, constant: 6),
            scroll.trailingAnchor.constraint(equalTo: back.trailingAnchor, constant: -6),
            scroll.bottomAnchor.constraint(equalTo: back.bottomAnchor, constant: -6),
        ])
        return panel
    }

    private func filter() {
        let words = field.stringValue.lowercased().split(separator: " ").map(String.init)
        shown = words.isEmpty ? all : all.filter { e in
            let hay = (e.title + " " + e.path).lowercased()
            return words.allSatisfy { hay.contains($0) }
        }
        // Titles that start with the query first.
        if let first = words.first {
            shown.sort { ($0.title.lowercased().hasPrefix(first) ? 0 : 1) < ($1.title.lowercased().hasPrefix(first) ? 0 : 1) }
        }
        table.reloadData()
        if !shown.isEmpty { table.selectRowIndexes([0], byExtendingSelection: false) }
    }

    public func controlTextDidChange(_ obj: Notification) { filter() }

    public func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        switch selector {
        case #selector(NSResponder.moveDown(_:)): move(1); return true
        case #selector(NSResponder.moveUp(_:)): move(-1); return true
        case #selector(NSResponder.insertNewline(_:)): runSelected(); return true
        case #selector(NSResponder.cancelOperation(_:)): panel?.orderOut(nil); return true
        default: return false
        }
    }

    private func move(_ d: Int) {
        guard !shown.isEmpty else { return }
        let row = max(0, min(shown.count - 1, table.selectedRow + d))
        table.selectRowIndexes([row], byExtendingSelection: false)
        table.scrollRowToVisible(row)
    }

    @objc private func runSelected() {
        let row = table.clickedRow >= 0 ? table.clickedRow : table.selectedRow
        guard shown.indices.contains(row) else { return }
        let item = shown[row].item
        panel?.orderOut(nil)
        target?.makeKeyAndOrderFront(nil)
        guard let menu = item.menu, let index = menu.items.firstIndex(of: item) else { return }
        DispatchQueue.main.async { menu.performActionForItem(at: index) }
    }

    public func windowDidResignKey(_ notification: Notification) { panel?.orderOut(nil) }

    public func numberOfRows(in tableView: NSTableView) -> Int { shown.count }

    public func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let e = shown[row]
        let title = NSTextField(labelWithString: e.title)
        title.font = .systemFont(ofSize: 13)
        let path = NSTextField(labelWithString: e.path)
        path.font = .systemFont(ofSize: 11)
        path.textColor = .secondaryLabelColor
        let key = NSTextField(labelWithString: e.key)
        key.font = .systemFont(ofSize: 12)
        key.textColor = .secondaryLabelColor
        let spacer = NSView()
        spacer.setContentHuggingPriority(.init(1), for: .horizontal)
        let stack = NSStackView(views: [title, path, spacer, key])
        stack.spacing = 8
        stack.edgeInsets = NSEdgeInsets(top: 0, left: 8, bottom: 0, right: 8)
        title.lineBreakMode = .byTruncatingTail
        path.lineBreakMode = .byTruncatingHead
        path.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        return stack
    }
}
