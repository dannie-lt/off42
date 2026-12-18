import AppKit
import Foundation
import UniformTypeIdentifiers
import WebKit

// MARK: - Local Markdown Notes Store (Plain `.md` files in ~/Documents/NOT42 — zero lock-in)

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
        let docs = FileManager.default.urls(for: .documentDirectory, in: .userDomainMask).first!
        let dir = docs.appendingPathComponent("NOT42", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    var notes: [NoteItem] = []

    init() {
        reload()
        if notes.isEmpty { seedWelcome() }
    }

    func reload() {
        let files = (try? FileManager.default.contentsOfDirectory(at: folderURL, includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles])) ?? []
        var items: [NoteItem] = []
        for u in files where u.pathExtension.lowercased() == "md" {
            guard let text = try? String(contentsOf: u, encoding: .utf8) else { continue }
            let mod = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date()
            items.append(Self.parseNote(url: u, text: text, modified: mod))
        }
        notes = items.sorted { $0.modified > $1.modified }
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
        let stem = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == " " }
            .replacingOccurrences(of: " ", with: "-")
        let name = (stem.isEmpty ? "note" : stem) + "-\(Int(Date().timeIntervalSince1970)).md"
        let url = folderURL.appendingPathComponent(name)
        let content = body ?? "# \(title)\n\n"
        try? content.write(to: url, atomically: true, encoding: .utf8)
        reload()
        return notes.first(where: { $0.url == url }) ?? Self.parseNote(url: url, text: content, modified: Date())
    }

    func save(note: NoteItem, newText: String) {
        try? newText.write(to: note.url, atomically: true, encoding: .utf8)
        reload()
    }

    func delete(note: NoteItem) {
        try? FileManager.default.removeItem(at: note.url)
        reload()
    }

    func allTags() -> [String] {
        Array(Set(notes.flatMap(\.tags))).sorted()
    }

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

// MARK: - Markdown Preview Renderer

enum MarkdownHTML {
    static func render(_ md: String) -> String {
        var htmlLines: [String] = []
        for raw in md.split(separator: "\n", omittingEmptySubsequences: false).map(String.init) {
            var line = raw
                .replacingOccurrences(of: "&", with: "&amp;")
                .replacingOccurrences(of: "<", with: "&lt;")
                .replacingOccurrences(of: ">", with: "&gt;")
            // Inline bold & code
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
        body { font-family: -apple-system, BlinkMacSystemFont, sans-serif; font-size: 14px; line-height: 1.6; margin: 16px 20px; color: #1d1d1f; background: transparent; }
        @media (prefers-color-scheme: dark) { body { color: #f5f5f7; } code { background: #2c2c2e; } }
        h1 { font-size: 22px; margin: 0 0 10px; } h2 { font-size: 17px; margin: 14px 0 6px; }
        code { background: rgba(128,128,128,0.16); padding: 2px 5px; border-radius: 4px; font-family: ui-monospace, monospace; font-size: 12px; }
        .task { margin: 4px 0; } .task.done { opacity: 0.65; text-decoration: line-through; }
        .wikilink { color: #3b82f6; font-weight: 600; }
        p { margin: 4px 0; }
        </style></head><body>\(htmlLines.joined(separator: "\n"))</body></html>
        """
    }
}

// MARK: - Main Notes Window

final class NotWindowController: NSWindowController, NSTableViewDataSource, NSTableViewDelegate, NSTextViewDelegate, NSSearchFieldDelegate {
    private let store = NoteStore.shared
    private var selectedTag: String? = nil
    private var visibleNotes: [NoteItem] = []
    private var currentNote: NoteItem?

    private let tagTable = NSTableView()
    private let searchField = NSSearchField()
    private let noteTable = NSTableView()
    private let editorView = NSTextView()
    private let previewWeb: WKWebView = {
        let wv = WKWebView(frame: .zero)
        wv.setValue(false, forKey: "drawsBackground")
        return wv
    }()

    init() {
        let win = NSWindow(
            contentRect: NSRect(x: 0, y: 0, width: 1240, height: 760),
            styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
            backing: .buffered,
            defer: false
        )
        win.title = "NOT42 — Notes"
        win.minSize = NSSize(width: 860, height: 520)
        win.center()
        super.init(window: win)
        buildUI()
        reloadAll()
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) not supported") }

    private func buildUI() {
        guard let root = window?.contentView else { return }

        let split = NSSplitView()
        split.isVertical = true
        split.dividerStyle = .thin
        split.translatesAutoresizingMaskIntoConstraints = false
        root.addSubview(split)

        // Pane 1: Tags Sidebar
        let side = NSVisualEffectView()
        side.material = .sidebar
        side.blendingMode = .behindWindow
        let colTag = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("tag"))
        colTag.width = 160
        tagTable.addTableColumn(colTag)
        tagTable.headerView = nil
        tagTable.rowHeight = 28
        tagTable.backgroundColor = .clear
        tagTable.dataSource = self
        tagTable.delegate = self
        let tagScroll = NSScrollView()
        tagScroll.documentView = tagTable
        tagScroll.drawsBackground = false
        tagScroll.translatesAutoresizingMaskIntoConstraints = false

        let newBtn = NSButton(title: "+ New Note (⌘N)", target: self, action: #selector(newNoteAction))
        let folderBtn = NSButton(title: "Reveal Folder", target: self, action: #selector(revealFolderAction))
        [newBtn, folderBtn].forEach { $0.bezelStyle = .rounded }
        let sideBtns = NSStackView(views: [newBtn, folderBtn])
        sideBtns.orientation = .vertical
        sideBtns.spacing = 6
        sideBtns.translatesAutoresizingMaskIntoConstraints = false

        side.addSubview(tagScroll)
        side.addSubview(sideBtns)
        NSLayoutConstraint.activate([
            tagScroll.topAnchor.constraint(equalTo: side.topAnchor, constant: 34),
            tagScroll.leadingAnchor.constraint(equalTo: side.leadingAnchor, constant: 6),
            tagScroll.trailingAnchor.constraint(equalTo: side.trailingAnchor, constant: -6),
            tagScroll.bottomAnchor.constraint(equalTo: sideBtns.topAnchor, constant: -8),
            sideBtns.leadingAnchor.constraint(equalTo: side.leadingAnchor, constant: 10),
            sideBtns.trailingAnchor.constraint(equalTo: side.trailingAnchor, constant: -10),
            sideBtns.bottomAnchor.constraint(equalTo: side.bottomAnchor, constant: -12),
            newBtn.widthAnchor.constraint(equalTo: sideBtns.widthAnchor),
            folderBtn.widthAnchor.constraint(equalTo: sideBtns.widthAnchor),
            side.widthAnchor.constraint(greaterThanOrEqualToConstant: 170),
            side.widthAnchor.constraint(lessThanOrEqualToConstant: 220),
        ])

        // Pane 2: Note List
        let listPane = NSView()
        searchField.placeholderString = "Search notes…"
        searchField.delegate = self
        searchField.translatesAutoresizingMaskIntoConstraints = false

        let colNote = NSTableColumn(identifier: NSUserInterfaceItemIdentifier("note"))
        colNote.width = 250
        noteTable.addTableColumn(colNote)
        noteTable.headerView = nil
        noteTable.rowHeight = 56
        noteTable.dataSource = self
        noteTable.delegate = self
        let noteScroll = NSScrollView()
        noteScroll.documentView = noteTable
        noteScroll.hasVerticalScroller = true
        noteScroll.translatesAutoresizingMaskIntoConstraints = false

        listPane.addSubview(searchField)
        listPane.addSubview(noteScroll)
        NSLayoutConstraint.activate([
            searchField.topAnchor.constraint(equalTo: listPane.topAnchor, constant: 34),
            searchField.leadingAnchor.constraint(equalTo: listPane.leadingAnchor, constant: 8),
            searchField.trailingAnchor.constraint(equalTo: listPane.trailingAnchor, constant: -8),
            noteScroll.topAnchor.constraint(equalTo: searchField.bottomAnchor, constant: 8),
            noteScroll.leadingAnchor.constraint(equalTo: listPane.leadingAnchor),
            noteScroll.trailingAnchor.constraint(equalTo: listPane.trailingAnchor),
            noteScroll.bottomAnchor.constraint(equalTo: listPane.bottomAnchor),
            listPane.widthAnchor.constraint(greaterThanOrEqualToConstant: 230),
            listPane.widthAnchor.constraint(lessThanOrEqualToConstant: 300),
        ])

        // Pane 3: Split Markdown Editor + Live Preview
        let workPane = NSView()
        let bar = NSStackView()
        bar.orientation = .horizontal
        bar.spacing = 8
        bar.translatesAutoresizingMaskIntoConstraints = false
        let openDocBtn = NSButton(title: "Open in DOC42", target: self, action: #selector(openInDOC42Action))
        let delBtn = NSButton(title: "Delete Note", target: self, action: #selector(deleteNoteAction))
        [openDocBtn, delBtn].forEach { $0.bezelStyle = .rounded }
        bar.addArrangedSubview(NSView())
        bar.addArrangedSubview(openDocBtn)
        bar.addArrangedSubview(delBtn)

        let innerSplit = NSSplitView()
        innerSplit.isVertical = true
        innerSplit.dividerStyle = .thin
        innerSplit.translatesAutoresizingMaskIntoConstraints = false

        editorView.isRichText = false
        editorView.font = .monospacedSystemFont(ofSize: 13, weight: .regular)
        editorView.delegate = self
        editorView.autoresizingMask = [.width]
        let edScroll = NSScrollView()
        edScroll.documentView = editorView
        edScroll.hasVerticalScroller = true

        innerSplit.addArrangedSubview(edScroll)
        innerSplit.addArrangedSubview(previewWeb)

        workPane.addSubview(bar)
        workPane.addSubview(innerSplit)
        NSLayoutConstraint.activate([
            bar.topAnchor.constraint(equalTo: workPane.topAnchor, constant: 32),
            bar.leadingAnchor.constraint(equalTo: workPane.leadingAnchor, constant: 12),
            bar.trailingAnchor.constraint(equalTo: workPane.trailingAnchor, constant: -12),
            innerSplit.topAnchor.constraint(equalTo: bar.bottomAnchor, constant: 8),
            innerSplit.leadingAnchor.constraint(equalTo: workPane.leadingAnchor),
            innerSplit.trailingAnchor.constraint(equalTo: workPane.trailingAnchor),
            innerSplit.bottomAnchor.constraint(equalTo: workPane.bottomAnchor),
        ])

        split.addArrangedSubview(side)
        split.addArrangedSubview(listPane)
        split.addArrangedSubview(workPane)
        NSLayoutConstraint.activate([
            split.topAnchor.constraint(equalTo: root.topAnchor),
            split.bottomAnchor.constraint(equalTo: root.bottomAnchor),
            split.leadingAnchor.constraint(equalTo: root.leadingAnchor),
            split.trailingAnchor.constraint(equalTo: root.trailingAnchor),
        ])
    }

    func reloadAll() {
        let q = searchField.stringValue.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        visibleNotes = store.notes.filter { n in
            if let t = selectedTag, !n.tags.contains(t) { return false }
            if q.isEmpty { return true }
            return n.title.lowercased().contains(q) || n.body.lowercased().contains(q)
        }
        tagTable.reloadData()
        noteTable.reloadData()
        if let cur = currentNote, let idx = visibleNotes.firstIndex(where: { $0.url == cur.url }) {
            noteTable.selectRowIndexes(IndexSet(integer: idx), byExtendingSelection: false)
            loadNoteIntoEditor(visibleNotes[idx])
        } else if let first = visibleNotes.first {
            noteTable.selectRowIndexes(IndexSet(integer: 0), byExtendingSelection: false)
            loadNoteIntoEditor(first)
        } else {
            currentNote = nil
            editorView.string = ""
            previewWeb.loadHTMLString("", baseURL: nil)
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
        tagTable.reloadData()
        noteTable.reloadData()
    }

    func controlTextDidChange(_ obj: Notification) {
        if (obj.object as? NSSearchField) === searchField { reloadAll() }
    }

    @objc func newNoteAction() {
        selectedTag = nil
        currentNote = store.createNote(title: "New Note")
        reloadAll()
    }

    @objc private func revealFolderAction() {
        NSWorkspace.shared.activateFileViewerSelecting([store.folderURL])
    }

    @objc private func deleteNoteAction() {
        guard let cur = currentNote else { return }
        store.delete(note: cur)
        currentNote = nil
        reloadAll()
    }

    @objc private func openInDOC42Action() {
        guard let cur = currentNote else { return }
        let doc42 = URL(fileURLWithPath: "/Applications/DOC42.app")
        if FileManager.default.fileExists(atPath: doc42.path) {
            NSWorkspace.shared.open([cur.url], withApplicationAt: doc42, configuration: NSWorkspace.OpenConfiguration())
        } else {
            NSWorkspace.shared.open(cur.url)
        }
    }

    // MARK: - Tables

    func numberOfRows(in tableView: NSTableView) -> Int {
        tableView === tagTable ? (1 + store.allTags().count) : visibleNotes.count
    }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        if tableView === tagTable {
            let title = row == 0 ? "All Notes (\(store.notes.count))" : "#\(store.allTags()[row - 1])"
            let tf = NSTextField(labelWithString: title)
            tf.font = .systemFont(ofSize: 13, weight: row == 0 ? .semibold : .regular)
            return tf
        }
        let n = visibleNotes[row]
        let cell = NSTableCellView()
        let t = NSTextField(labelWithString: n.title)
        t.font = .systemFont(ofSize: 13, weight: .semibold)
        t.lineBreakMode = .byTruncatingTail
        let tags = n.tags.map { "#\($0)" }.joined(separator: " ")
        let tasks = (n.openTasks + n.doneTasks) > 0 ? "  ☑ \(n.doneTasks)/\(n.openTasks + n.doneTasks)" : ""
        let sub = NSTextField(labelWithString: (tags.isEmpty ? n.url.lastPathComponent : tags) + tasks)
        sub.font = .systemFont(ofSize: 11)
        sub.textColor = .secondaryLabelColor
        sub.lineBreakMode = .byTruncatingTail
        let st = NSStackView(views: [t, sub])
        st.orientation = .vertical
        st.alignment = .leading
        st.spacing = 2
        st.translatesAutoresizingMaskIntoConstraints = false
        cell.addSubview(st)
        NSLayoutConstraint.activate([
            st.leadingAnchor.constraint(equalTo: cell.leadingAnchor, constant: 8),
            st.trailingAnchor.constraint(equalTo: cell.trailingAnchor, constant: -8),
            st.centerYAnchor.constraint(equalTo: cell.centerYAnchor),
        ])
        return cell
    }

    func tableViewSelectionDidChange(_ notification: Notification) {
        guard let tv = notification.object as? NSTableView else { return }
        let r = tv.selectedRow
        if tv === tagTable {
            selectedTag = (r <= 0) ? nil : store.allTags()[r - 1]
            reloadAll()
        } else if tv === noteTable, visibleNotes.indices.contains(r) {
            loadNoteIntoEditor(visibleNotes[r])
        }
    }
}

// MARK: - Self-Test & AppDelegate

enum NotSelfTest {
    static func run() -> Int32 {
        let u = URL(fileURLWithPath: "/tmp/test.md")
        let n = NoteStore.parseNote(url: u, text: "# Идеи\n- [x] Раз\n- [ ] Два\nТеги: #mac #off42", modified: Date())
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
        let appItem = NSMenuItem()
        let appMenu = NSMenu(title: "NOT42")
        appMenu.addItem(withTitle: "Quit NOT42", action: #selector(NSApplication.terminate(_:)), keyEquivalent: "q")
        appItem.submenu = appMenu
        main.addItem(appItem)
        let fileItem = NSMenuItem()
        let fileMenu = NSMenu(title: "File")
        fileMenu.addItem(withTitle: "New Note", action: #selector(newN), keyEquivalent: "n")
        fileItem.submenu = fileMenu
        main.addItem(fileItem)
        NSApp.mainMenu = main
    }

    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let vc = NotWindowController()
        mainController = vc
        vc.showWindow(nil)
    }

    @objc private func newN() { mainController?.newNoteAction() }
}

if CommandLine.arguments.contains("--selftest") { exit(NotSelfTest.run()) }
let app = NSApplication.shared
let delegate = NotAppDelegate()
app.delegate = delegate
app.setActivationPolicy(.regular)
app.run()
