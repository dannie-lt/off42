import AppKit
import Foundation
import UniformTypeIdentifiers
import WebKit

private extension NSColor {
    static let notAccent = NSColor(srgbRed: 0xD9 / 255.0, green: 0x77 / 255.0, blue: 0x06 / 255.0, alpha: 1)
}

// MARK: - Local Markdown Notes Store

struct NoteItem: Equatable {
    var url: URL
    var title: String
    var body: String
    var tags: [String]
    var openTasks: Int
    var doneTasks: Int
    var modified: Date
}

final class NoteStore {
    static let shared = NoteStore()
    var folderURL: URL = {
        let dir = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first!
            .appendingPathComponent("NOT42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()
    var notes: [NoteItem] = []

    init() { reload(); if notes.isEmpty { seedWelcome() } }

    func reload() {
        let files = (try? FileManager.default.contentsOfDirectory(at: folderURL, includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles])) ?? []
        notes = files.filter { $0.pathExtension.lowercased() == "md" }.compactMap { u in
            guard let text = try? String(contentsOf: u, encoding: .utf8) else { return nil }
            let mod = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date()
            return Self.parseNote(url: u, text: text, modified: mod)
        }.sorted { $0.modified > $1.modified }
    }

    static func parseNote(url: URL, text: String, modified: Date) -> NoteItem {
        var title = url.deletingPathExtension().lastPathComponent
        var tagSet = Set<String>()
        var openT = 0, doneT = 0
        for line in text.split(separator: "\n", omittingEmptySubsequences: false).map({ $0.trimmingCharacters(in: .whitespaces) }) {
            if title == url.deletingPathExtension().lastPathComponent, line.hasPrefix("# ") {
                let h = String(line.dropFirst(2)).trimmingCharacters(in: .whitespaces)
                if !h.isEmpty { title = h }
            }
            if line.hasPrefix("- [ ] ") || line.hasPrefix("* [ ] ") { openT += 1 }
            else if line.hasPrefix("- [x] ") || line.hasPrefix("- [X] ") || line.hasPrefix("* [x] ") { doneT += 1 }
            for word in line.split(separator: " ") where word.hasPrefix("#") && !word.hasPrefix("##") {
                let clean = word.dropFirst().prefix(while: { $0.isLetter || $0.isNumber || $0 == "_" || $0 == "-" })
                if !clean.isEmpty { tagSet.insert(String(clean).lowercased()) }
            }
        }
        return NoteItem(url: url, title: title, body: text, tags: tagSet.sorted(), openTasks: openT, doneTasks: doneT, modified: modified)
    }

    func createNote(title: String = "Untitled Note", body: String? = nil) -> NoteItem {
        let stem = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == " " }.replacingOccurrences(of: " ", with: "-")
        let url = folderURL.appendingPathComponent((stem.isEmpty ? "note" : stem) + "-\(Int(Date().timeIntervalSince1970)).md")
        let content = body ?? "# \(title)\n\n"
        try? content.write(to: url, atomically: true, encoding: .utf8)
        reload()
        return notes.first(where: { $0.url == url }) ?? Self.parseNote(url: url, text: content, modified: Date())
    }
    func save(note: NoteItem, newText: String) { try? newText.write(to: note.url, atomically: true, encoding: .utf8); reload() }
    func delete(note: NoteItem) { try? FileManager.default.removeItem(at: note.url); reload() }
    func allTags() -> [String] { Array(Set(notes.flatMap(\.tags))).sorted() }

    private func seedWelcome() {
        _ = createNote(title: "Добро пожаловать в NOT42", body: """
        # Добро пожаловать в NOT42

        Быстрые офлайн-заметки в чистом **Markdown** — все файлы хранятся локально в `~/Documents/NOT42` в формате `.md` без привязки к облаку.

        ## Возможности
        - [x] Мгновенный поиск по тексту и `#тегам`
        - [x] Списки задач (`- [ ]` / `- [x]`)
        - [x] Живой предпросмотр Markdown справа
        - [x] Открытие любой заметки прямо в **DOC42** для печати и PDF

        Попробуйте добавить тег `#off42` или `#идеи` и нажать **⌘N** для новой заметки.
        """)
    }
}

enum MarkdownHTML {
    static func render(_ md: String) -> String {
        var htmlLines: [String] = []
        for raw in md.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) {
            var line = raw.replacingOccurrences(of: "&", with: "&amp;").replacingOccurrences(of: "<", with: "&lt;").replacingOccurrences(of: ">", with: "&gt;")
            line = line.replacingOccurrences(of: "\\*\\*([^*]+)\\*\\*", with: "<strong>$1</strong>", options: .regularExpression)
            line = line.replacingOccurrences(of: "`([^`]+)`", with: "<code>$1</code>", options: .regularExpression)
            line = line.replacingOccurrences(of: "\\[\\[([^\\]]+)\\]\\]", with: "<span class='wikilink'>$1</span>", options: .regularExpression)
            let t = line.trimmingCharacters(in: .whitespaces)
            if t.hasPrefix("### ") { htmlLines.append("<h3>\(t.dropFirst(4))</h3>") }
            else if t.hasPrefix("## ") { htmlLines.append("<h2>\(t.dropFirst(3))</h2>") }
            else if t.hasPrefix("# ") { htmlLines.append("<h1>\(t.dropFirst(2))</h1>") }
            else if t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") { htmlLines.append("<div class='task done'>☑ \(t.dropFirst(6))</div>") }
            else if t.hasPrefix("- [ ] ") { htmlLines.append("<div class='task'>☐ \(t.dropFirst(6))</div>") }
            else if t.hasPrefix("- ") { htmlLines.append("<li>\(t.dropFirst(2))</li>") }
            else if t.isEmpty { htmlLines.append("<br>") }
            else { htmlLines.append("<p>\(line)</p>") }
        }
        return """
        <!doctype html><html><head><meta charset="utf-8"><style>
        :root { color-scheme: light dark; }
        body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; font-size: 14.5px; line-height: 1.65; margin: 22px 26px; color: #1d1d1f; background: transparent; }
        @media (prefers-color-scheme: dark) { body { color: #f5f5f7; } code { background: #2c2c2e; } }
        h1 { font-size: 24px; margin: 0 0 12px; } h2 { font-size: 18px; margin: 16px 0 8px; }
        code { background: rgba(128,128,128,0.16); padding: 2px 6px; border-radius: 5px; font-family: ui-monospace, monospace; font-size: 12.5px; }
        .task { margin: 5px 0; } .task.done { opacity: 0.6; text-decoration: line-through; }
        .wikilink { color: #d97706; font-weight: 600; } p { margin: 4px 0; }
        </style></head><body>\(htmlLines.joined(separator: "\n"))</body></html>
        """
    }
}

// MARK: - Main Notes Window (Unified NSToolbar + NSSplitViewController)

final class NotWindowController: NSWindowController, NSToolbarDelegate, NSTableViewDataSource, NSTableViewDelegate, NSTextViewDelegate, NSSearchFieldDelegate {
    private let store = NoteStore.shared
    private var selectedTag: String? = nil
    private var visibleNotes: [NoteItem] = []
    private var currentNote: NoteItem?
    private var isReloading = false

    private let splitVC = NSSplitViewController()
    private let tagTable = NSTableView()
    private let searchField = NSSearchField()
    private let noteTable = NSTableView()
    private let editorView = NSTextView()
    private let previewWeb: WKWebView = {
        let wv = WKWebView(frame: .zero)
        wv.setValue(false, forKey: "drawsBackground")
        return wv
    }()

    private enum TB {
        static let newNote = NSToolbarItem.Identifier("newNote")
        static let folder = NSToolbarItem.Identifier("folder")
        static let openDoc = NSToolbarItem.Identifier("openDoc")
        static let delete = NSToolbarItem.Identifier("delete")
    }

    init() {
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1220, height: 760),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "NOT42"
        win.subtitle = "Markdown Notes"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 860, height: 520)
        win.center()
        super.init(window: win)

        let tb = NSToolbar(identifier: "NOT42Toolbar")
        tb.delegate = self; tb.displayMode = .iconOnly
        win.toolbar = tb

        buildSplitLayout()
        win.contentViewController = splitVC
        reloadAll()
    }
    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    func toolbarDefaultItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] {
        [.toggleSidebar, .sidebarTrackingSeparator, TB.newNote, TB.folder, .flexibleSpace, TB.openDoc, TB.delete]
    }
    func toolbarAllowedItemIdentifiers(_ toolbar: NSToolbar) -> [NSToolbarItem.Identifier] { toolbarDefaultItemIdentifiers(toolbar) }
    func toolbar(_ toolbar: NSToolbar, itemForItemIdentifier id: NSToolbarItem.Identifier, willBeInsertedIntoToolbar flag: Bool) -> NSToolbarItem? {
        let item = NSToolbarItem(itemIdentifier: id)
        switch id {
        case TB.newNote: item.label = "New Note"; item.image = NSImage(systemSymbolName: "square.and.pencil", accessibilityDescription: "New"); item.target = self; item.action = #selector(newNoteAction)
        case TB.folder: item.label = "Reveal Folder"; item.image = NSImage(systemSymbolName: "folder", accessibilityDescription: "Folder"); item.target = self; item.action = #selector(revealFolderAction)
        case TB.openDoc: item.label = "Open in DOC42"; item.image = NSImage(systemSymbolName: "doc.richtext", accessibilityDescription: "DOC42"); item.target = self; item.action = #selector(openInDOC42Action)
        case TB.delete: item.label = "Delete"; item.image = NSImage(systemSymbolName: "trash", accessibilityDescription: "Delete"); item.target = self; item.action = #selector(deleteNoteAction)
        default: return nil
        }
        return item
    }

    private func buildSplitLayout() {
        // 1. Tags Sidebar VC
        let sideVC = NSViewController()
        let sideView = NSView()
        sideVC.view = sideView
        let colTag = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("tag")); colTag.width = 165
        tagTable.addTableColumn(colTag); tagTable.headerView = nil; tagTable.style = .sourceList; tagTable.rowHeight = 30
        tagTable.dataSource = self; tagTable.delegate = self
        let tagScroll = NSScrollView(); tagScroll.documentView = tagTable; tagScroll.drawsBackground = false; tagScroll.translatesAutoresizingMaskIntoConstraints = false
        sideView.addSubview(tagScroll)
        NSLayoutConstraint.activate([
            tagScroll.topAnchor.constraint(equalTo: sideView.topAnchor),
            tagScroll.bottomAnchor.constraint(equalTo: sideView.bottomAnchor),
            tagScroll.leadingAnchor.constraint(equalTo: sideView.leadingAnchor),
            tagScroll.trailingAnchor.constraint(equalTo: sideView.trailingAnchor),
        ])

        // 2. Notes List VC
        let listVC = NSViewController()
        let listView = NSView()
        listVC.view = listView
        searchField.placeholderString = "Search notes…"; searchField.delegate = self; searchField.translatesAutoresizingMaskIntoConstraints = false
        let colNote = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("note")); colNote.width = 250
        noteTable.addTableColumn(colNote); noteTable.headerView = nil; noteTable.rowHeight = 64
        noteTable.gridStyleMask = .solidHorizontalGridLineMask; noteTable.gridColor = NSColor.separatorColor.withAlphaComponent(0.35)
        noteTable.dataSource = self; noteTable.delegate = self
        let noteScroll = NSScrollView(); noteScroll.documentView = noteTable; noteScroll.hasVerticalScroller = true; noteScroll.translatesAutoresizingMaskIntoConstraints = false
        listView.addSubview(searchField); listView.addSubview(noteScroll)
        NSLayoutConstraint.activate([
            searchField.topAnchor.constraint(equalTo: listView.safeAreaLayoutGuide.topAnchor, constant: 10),
            searchField.leadingAnchor.constraint(equalTo: listView.leadingAnchor, constant: 10),
            searchField.trailingAnchor.constraint(equalTo: listView.trailingAnchor, constant: -10),
            noteScroll.topAnchor.constraint(equalTo: searchField.bottomAnchor, constant: 10),
            noteScroll.leadingAnchor.constraint(equalTo: listView.leadingAnchor),
            noteScroll.trailingAnchor.constraint(equalTo: listView.trailingAnchor),
            noteScroll.bottomAnchor.constraint(equalTo: listView.bottomAnchor),
        ])

        // 3. Editor + Live Preview VC
        let workVC = NSViewController()
        let workView = NSView()
        workVC.view = workView

        let innerSplit = NSSplitView(); innerSplit.isVertical = true; innerSplit.dividerStyle = .thin; innerSplit.translatesAutoresizingMaskIntoConstraints = false
        editorView.isRichText = false; editorView.font = .monospacedSystemFont(ofSize: 13.5, weight: .regular)
        editorView.textContainerInset = NSSize(width: 22, height: 20)
        editorView.delegate = self; editorView.autoresizingMask = [.width]
        let edScroll = NSScrollView(); edScroll.documentView = editorView; edScroll.hasVerticalScroller = true

        innerSplit.addArrangedSubview(edScroll)
        innerSplit.addArrangedSubview(previewWeb)
        workView.addSubview(innerSplit)
        NSLayoutConstraint.activate([
            innerSplit.topAnchor.constraint(equalTo: workView.safeAreaLayoutGuide.topAnchor),
            innerSplit.leadingAnchor.constraint(equalTo: workView.leadingAnchor),
            innerSplit.trailingAnchor.constraint(equalTo: workView.trailingAnchor),
            innerSplit.bottomAnchor.constraint(equalTo: workView.bottomAnchor),
        ])

        let sideItem = NSSplitViewItem(sidebarWithViewController: sideVC); sideItem.minimumThickness = 175; sideItem.maximumThickness = 230
        let listItem = NSSplitViewItem(contentListWithViewController: listVC); listItem.minimumThickness = 240; listItem.maximumThickness = 320
        let workItem = NSSplitViewItem(viewController: workVC); workItem.minimumThickness = 460
        splitVC.addSplitViewItem(sideItem); splitVC.addSplitViewItem(listItem); splitVC.addSplitViewItem(workItem)
    }

    func reloadAll() {
        guard !isReloading else { return }
        isReloading = true
        defer { isReloading = false }

        let q = searchField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        visibleNotes = store.notes.filter { n in
            if let t = selectedTag, !n.tags.contains(t) { return false }
            return q.isEmpty || n.title.lowercased().contains(q) || n.body.lowercased().contains(q)
        }
        tagTable.reloadData()
        noteTable.reloadData()
        if let cur = currentNote, let idx = visibleNotes.firstIndex(where: { $0.url == cur.url }) {
            if noteTable.selectedRow != idx { noteTable.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false) }
            loadNoteIntoEditor(visibleNotes[idx])
        } else if let first = visibleNotes.first {
            if noteTable.selectedRow != 0 { noteTable.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false) }
            loadNoteIntoEditor(first)
        } else {
            currentNote = nil; editorView.string = ""; previewWeb.loadHTMLString("", baseURL: nil)
        }
    }

    private func loadNoteIntoEditor(_ note: NoteItem) {
        currentNote = note
        if editorView.string != note.body { editorView.string = note.body }
        previewWeb.loadHTMLString(MarkdownHTML.render(note.body), baseURL: nil)
    }

    func textDidChange(_ notification: Notification) {
        guard let cur = currentNote else { return }
        let text = editorView.string
        previewWeb.loadHTMLString(MarkdownHTML.render(text), baseURL: nil)
        store.save(note: cur, newText: text)
        if let updated = store.notes.first(where: { $0.url == cur.url }) { currentNote = updated }
    }
    func controlTextDidChange(_ obj: Notification) { if (obj.object as? NSSearchField) === searchField { reloadAll() } }

    @objc func newNoteAction() { selectedTag = nil; currentNote = store.createNote(title: "New Note"); reloadAll() }
    @objc private func revealFolderAction() { NSWorkspace.shared.activateFileViewerSelecting([store.folderURL]) }
    @objc private func deleteNoteAction() { guard let c = currentNote else { return }; store.delete(note: c); currentNote = nil; reloadAll() }
    @objc private func openInDOC42Action() {
        guard let c = currentNote else { return }
        let d = URL(fileURLWithPath: "/Applications/DOC42.app")
        if FileManager.default.fileExists(atPath: d.path) { NSWorkspace.shared.open([c.url], withApplicationAt: d, configuration: NSWorkspace.OpenConfiguration()) }
        else { NSWorkspace.shared.open(c.url) }
    }

    func numberOfRows(in tableView: NSTableView) -> Int { tableView === tagTable ? (1 + store.allTags().count) : visibleNotes.count }
    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if tableView === tagTable {
            let cell = NSTableCellView()
            let sym = row == 0 ? "note.text" : "number"
            let icon = NSImageView(image: NSImage(systemSymbolName: sym, accessibilityDescription: "Tag") ?? NSImage())
            icon.contentTintColor = .notAccent
            let title = NSTextField(labelWithString: row == 0 ? "All Notes (\(store.notes.count))" : store.allTags()[row - 1])
            title.font = .systemFont(ofSize: 13, weight: row == 0 ? .semibold : .regular)
            let st = NSStackView(views: [icon, title]); st.orientation = .horizontal; st.spacing = 8; st.translatesAutoresizingMaskIntoConstraints = false
            cell.addSubview(st)
            NSLayoutConstraint.activate([st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 6), st.centerYAnchor.constraint(equalTo: cell.centerYAnchor)])
            return cell
        }
        let n = visibleNotes[row]
        let cell = NSTableCellView()
        let t = NSTextField(labelWithString: n.title); t.font = .systemFont(ofSize: 13.5, weight: .semibold); t.lineBreakMode = .byTruncatingTail
        let tags = n.tags.map { "#\($0)" }.joined(separator: " ")
        let tasks = (n.openTasks + n.doneTasks) > 0 ? "  ☑ \(n.doneTasks)/\(n.openTasks + n.doneTasks)" : ""
        let sub = NSTextField(labelWithString: (tags.isEmpty ? n.url.lastPathComponent : tags) + tasks); sub.font = .systemFont(ofSize: 11.5); sub.textColor = .secondaryLabelColor
        let st = NSStackView(views: [t, sub]); st.orientation = .vertical; st.alignment = .leading; st.spacing = 3; st.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(st)
        NSLayoutConstraint.activate([st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 10), st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -10), st.centerYAnchor.constraint(equalTo: cell.centerYAnchor)])
        return cell
    }
    func tableViewSelectionDidChange(_ notification: Notification) {
        guard !isReloading, let tv = notification.object as? NSTableView else { return }
        let r = tv.selectedRow
        if tv === tagTable { selectedTag = (r <= 0) ? nil : store.allTags()[r - 1]; reloadAll() }
        else if tv === noteTable, visibleNotes.indices.contains(r) { loadNoteIntoEditor(visibleNotes[r]) }
    }
}

enum NotSelfTest {
    static func run() -> Int32 {
        let n = NoteStore.parseNote(url: URL(fileURLWithPath: "/tmp/t.md"), text: "# Идеи\n- [x] Раз\n- [ ] Два\nТеги: #mac #off42", modified: Date())
        let ok = n.title == "Идеи" && n.doneTasks == 1 && n.openTasks == 1 && n.tags == ["mac", "off42"]
        print(ok ? "PASS NOT42: Markdown title, tasks & tags parsed" : "FAIL NOT42: parse")
        print("NOT42 self-test: \(ok ? 1 : 0)/1 passed")
        return ok ? 0 : 1
    }
}

final class NotAppDelegate: NSObject, NSApplicationDelegate {
    private var mainController: NotWindowController?
    func applicationWillFinishLaunching(_ notification: Notification) {
        let main = NSMenu()
        let appItem = NSMenuItem(); let appMenu = NSMenu(title: "NOT42")
        appMenu.addItem(withTitle: "Quit NOT42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu; main.addItem(appItem)
        let fileItem = NSMenuItem(); let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(withTitle: "New Note", action: #selector(newN), keyEquivalent: "n")
        fileItem.submenu = fileMenu; main.addItem(fileItem)
        NSApp.mainMenu = main
    }
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let vc = NotWindowController(); mainController = vc; vc.showWindow(nil)
    }
    @objc private func newN() { mainController?.newNoteAction() }
}

if CommandLine.arguments.contains("--selftest") { exit(NotSelfTest.run()) }
let app = NSApplication.shared; let delegate = NotAppDelegate(); app.delegate = delegate; app.setActivationPolicy(.regular); app.run()
