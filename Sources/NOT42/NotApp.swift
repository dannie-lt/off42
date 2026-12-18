import AppKit
import Combine
import SwiftUI

// MARK: - Data Model (Plain `.md` files with optional YAML-like meta comment, 100% local)

enum NoteTint: String, CaseIterable, Codable {
    case none, amber, mint, sky, lavender, rose

    var color: Color {
        switch self {
        case .none: return Color(NSColor.controlBackgroundColor)
        case .amber: return Color(red: 1.0, green: 0.88, blue: 0.48).opacity(0.24)
        case .mint: return Color(red: 0.42, green: 0.88, blue: 0.68).opacity(0.22)
        case .sky: return Color(red: 0.45, green: 0.76, blue: 1.0).opacity(0.22)
        case .lavender: return Color(red: 0.72, green: 0.58, blue: 1.0).opacity(0.22)
        case .rose: return Color(red: 1.0, green: 0.56, blue: 0.68).opacity(0.22)
        }
    }

    var dot: Color {
        switch self {
        case .none: return .gray.opacity(0.4)
        case .amber: return .orange
        case .mint: return .mint
        case .sky: return .blue
        case .lavender: return .purple
        case .rose: return .pink
        }
    }
}

struct NoteItem: Identifiable, Equatable {
    var id: URL { url }
    var url: URL
    var title: String
    var body: String
    var icon: String
    var tint: NoteTint
    var isPinned: Bool
    var tags: [String]
    var openTasks: Int
    var doneTasks: Int
    var modified: Date
}

final class NoteStore: ObservableObject {
    static let shared = NoteStore()

    @Published var notes: [NoteItem] = []
    let folderURL: URL = {
        let dir = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first!
            .appendingPathComponent("NOT42/Notes", isDirectory: true)
        try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        return dir
    }()

    private struct MetaPrefs: Codable {
        var icons: [String: String] = [:]
        var tints: [String: NoteTint] = [:]
        var pinned: Set<String> = []
    }
    private var prefs = MetaPrefs()
    private var prefsURL: URL { folderURL.appendingPathComponent(".not42-meta.json") }

    init() {
        loadPrefs()
        reload()
        if notes.isEmpty { seedWelcome() }
    }

    private func loadPrefs() {
        if let d = try? Data(contentsOf: prefsURL), let p = try? JSONDecoder().decode(MetaPrefs.self, from: d) {
            prefs = p
        }
    }

    private func savePrefs() {
        if let d = try? JSONEncoder().encode(prefs) { try? d.write(to: prefsURL, options: .atomic) }
    }

    func reload() {
        let files = (try? FileManager.default.contentsOfDirectory(at: folderURL, includingPropertiesForKeys: [.contentModificationDateKey], options: [.skipsHiddenFiles])) ?? []
        notes = files.filter { $0.pathExtension.lowercased() == "md" }.compactMap { u in
            guard let text = try? String(contentsOf: u, encoding: .utf8) else { return nil }
            let mod = (try? u.resourceValues(forKeys: [.contentModificationDateKey]).contentModificationDate) ?? Date()
            let key = u.lastPathComponent
            return Self.parseNote(
                url: u, text: text, modified: mod,
                icon: prefs.icons[key] ?? "doc.text",
                tint: prefs.tints[key] ?? .none,
                isPinned: prefs.pinned.contains(key)
            )
        }.sorted {
            if $0.isPinned != $1.isPinned { return $0.isPinned }
            return $0.modified > $1.modified
        }
    }

    static func parseNote(url: URL, text: String, modified: Date, icon: String = "doc.text", tint: NoteTint = .none, isPinned: Bool = false) -> NoteItem {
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
        return NoteItem(url: url, title: title, body: text, icon: icon, tint: tint, isPinned: isPinned, tags: tagSet.sorted(), openTasks: openT, doneTasks: doneT, modified: modified)
    }

    func createNote(title: String = "Новая заметка", body: String? = nil, icon: String = "doc.text", tint: NoteTint = .none) -> NoteItem {
        let stem = title.lowercased().filter { $0.isLetter || $0.isNumber || $0 == "-" || $0 == " " }.replacingOccurrences(of: " ", with: "-")
        let url = folderURL.appendingPathComponent((stem.isEmpty ? "note" : stem) + "-\(Int(Date().timeIntervalSince1970)).md")
        let content = body ?? "# \(title)\n\n"
        try? content.write(to: url, atomically: true, encoding: .utf8)
        prefs.icons[url.lastPathComponent] = icon
        prefs.tints[url.lastPathComponent] = tint
        savePrefs()
        reload()
        return notes.first(where: { $0.url == url }) ?? Self.parseNote(url: url, text: content, modified: Date(), icon: icon, tint: tint)
    }

    func save(url: URL, newText: String) {
        try? newText.write(to: url, atomically: true, encoding: .utf8)
        reload()
    }

    func togglePin(_ note: NoteItem) {
        let k = note.url.lastPathComponent
        if prefs.pinned.contains(k) { prefs.pinned.remove(k) } else { prefs.pinned.insert(k) }
        savePrefs(); reload()
    }

    func setTint(_ note: NoteItem, tint: NoteTint) {
        prefs.tints[note.url.lastPathComponent] = tint
        savePrefs(); reload()
    }

    func setIcon(_ note: NoteItem, icon: String) {
        prefs.icons[note.url.lastPathComponent] = icon
        savePrefs(); reload()
    }

    func toggleTaskLine(in note: NoteItem, lineIndex: Int) {
        var lines = note.body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        guard lines.indices.contains(lineIndex) else { return }
        if lines[lineIndex].contains("- [ ] ") {
            lines[lineIndex] = lines[lineIndex].replacingOccurrences(of: "- [ ] ", with: "- [x] ")
        } else if lines[lineIndex].contains("- [x] ") {
            lines[lineIndex] = lines[lineIndex].replacingOccurrences(of: "- [x] ", with: "- [ ] ")
        } else if lines[lineIndex].contains("- [X] ") {
            lines[lineIndex] = lines[lineIndex].replacingOccurrences(of: "- [X] ", with: "- [ ] ")
        }
        save(url: note.url, newText: lines.joined(separator: "\n"))
    }

    func delete(_ note: NoteItem) {
        try? FileManager.default.removeItem(at: note.url)
        reload()
    }

    func allTags() -> [String] { Array(Set(notes.flatMap(\.tags))).sorted() }

    private func seedWelcome() {
        _ = createNote(title: "План запуска OFF42", body: """
        # План запуска OFF42

        Быстрые локальные заметки в стиле **Notion + Google Keep** — все файлы хранятся в `~/Documents/NOT42` в открытом формате Markdown.

        ## Задачи на неделю
        - [x] Видеоплеер в IMG42 с эргономикой Серета
        - [x] Многопользовательские звонки в COM42
        - [ ] Проверить синхронизацию почты в EML42
        - [ ] Добавить общие теги и быстрые карточки #off42 #план
        """, icon: "paperplane", tint: .amber)

        _ = createNote(title: "Идеи по продуктам", body: """
        # Идеи по продуктам

        - Единый стиль иконок и светлая/тёмная тема
        - Кликабельные чеклисты прямо в карточках заметок
        - Мгновенный переход из заметки в DOC42 для печати

        #идеи #дизайн
        """, icon: "lightbulb", tint: .sky)
    }
}

// MARK: - SwiftUI Root View (Notion + Google Keep Quality)

enum NotViewStyle: String, CaseIterable {
    case workspace = "Документ"
    case cards = "Карточки (Keep)"
}

struct NotRootView: View {
    @ObservedObject var store = NoteStore.shared
    @State private var selectedTag: String? = nil
    @State private var selectedNoteURL: URL? = nil
    @State private var searchText = ""
    @State private var viewStyle: NotViewStyle = .cards
    @State private var showPreview = false
    @State private var editingText = ""

    private let accent = Color(red: 0.85, green: 0.47, blue: 0.02)
    private let symbolChoices = ["doc.text", "lightbulb", "paperplane", "pin", "checkmark.circle", "flame", "book", "calendar", "folder", "star"]

    var filteredNotes: [NoteItem] {
        let q = searchText.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return store.notes.filter { n in
            if let t = selectedTag, !n.tags.contains(t) { return false }
            return q.isEmpty || n.title.lowercased().contains(q) || n.body.lowercased().contains(q)
        }
    }

    var currentNote: NoteItem? {
        store.notes.first(where: { $0.url == selectedNoteURL }) ?? filteredNotes.first
    }

    var body: some View {
        NavigationSplitView {
            List(selection: $selectedTag) {
                Section("ЗАМЕТКИ") {
                    Label("Все заметки (\(store.notes.count))", systemImage: "note.text")
                        .tag(String?.none)
                }
                if !store.allTags().isEmpty {
                    Section("ТЕГИ") {
                        ForEach(store.allTags(), id: \.self) { tag in
                            Label("#\(tag)", systemImage: "number")
                                .foregroundStyle(accent)
                                .tag(Optional(tag))
                        }
                    }
                }
            }
            .listStyle(.sidebar)
            .searchable(text: $searchText, placement: .sidebar, prompt: "Поиск заметок…")
            .safeAreaInset(edge: .bottom) {
                VStack(spacing: 0) {
                    Divider()
                    OFF42AccountSidebarFooter()
                    Divider()
                    Button {
                        NSWorkspace.shared.activateFileViewerSelecting([store.folderURL])
                    } label: {
                        HStack {
                            Image(systemName: "folder")
                            Text("Открыть папку заметок").font(.caption)
                            Spacer()
                        }
                        .padding(.horizontal, 12)
                        .padding(.vertical, 8)
                    }
                    .buttonStyle(.plain)
                    .foregroundStyle(.secondary)
                }
                .background(.ultraThinMaterial)
            }
            .navigationSplitViewColumnWidth(min: 190, ideal: 220, max: 260)
        } detail: {
            if viewStyle == .cards {
                cardsGridView
            } else {
                notionWorkspaceView
            }
        }
        .toolbar {
            ToolbarItem(placement: .principal) {
                Picker("Режим", selection: $viewStyle) {
                    ForEach(NotViewStyle.allCases, id: \.self) { s in Text(s.rawValue).tag(s) }
                }
                .pickerStyle(.segmented)
                .frame(width: 240)
            }
            ToolbarItemGroup(placement: .primaryAction) {
                Button {
                    let n = store.createNote()
                    selectedNoteURL = n.url
                    editingText = n.body
                    viewStyle = .workspace
                } label: {
                    Label("Новая заметка", systemImage: "square.and.pencil")
                }
                .keyboardShortcut("n", modifiers: .command)
            }
        }
        .onAppear {
            if selectedNoteURL == nil, let first = store.notes.first {
                selectedNoteURL = first.url
                editingText = first.body
            }
        }
    }

    // MARK: - Google Keep-style Interactive Card Grid

    private var cardsGridView: some View {
        ScrollView {
            LazyVGrid(columns: [GridItem(.adaptive(minimum: 260, maximum: 340), spacing: 16)], spacing: 16) {
                ForEach(filteredNotes) { note in
                    noteCard(note)
                }
            }
        .padding(20)
        }
        .background(Color(NSColor.windowBackgroundColor))
    }

    @ViewBuilder
    private func noteCard(_ note: NoteItem) -> some View {
        let lines = note.body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        VStack(alignment: .leading, spacing: 10) {
            HStack(alignment: .top, spacing: 8) {
                Image(systemName: note.icon.contains(".") || note.icon.allSatisfy(\.isASCII) ? note.icon : "doc.text")
                    .font(.system(size: 17, weight: .medium))
                    .foregroundStyle(note.tint == .none ? accent : note.tint.dot)
                    .frame(width: 22, height: 22)
                Text(note.title)
                    .font(.system(size: 16, weight: .bold))
                    .lineLimit(2)
                Spacer()
                Button { store.togglePin(note) } label: {
                    Image(systemName: note.isPinned ? "pin.fill" : "pin")
                        .foregroundStyle(note.isPinned ? accent : .secondary)
                }
                .buttonStyle(.plain)
            }

            VStack(alignment: .leading, spacing: 5) {
                ForEach(Array(lines.enumerated().dropFirst().prefix(7)), id: \.offset) { idx, raw in
                    let t = raw.trimmingCharacters(in: .whitespaces)
                    if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                        let checked = !t.hasPrefix("- [ ] ")
                        Button {
                            store.toggleTaskLine(in: note, lineIndex: idx)
                        } label: {
                            HStack(spacing: 6) {
                                Image(systemName: checked ? "checkmark.circle.fill" : "circle")
                                    .foregroundStyle(checked ? Color.green : .secondary)
                                Text(String(t.dropFirst(6)))
                                    .strikethrough(checked)
                                    .foregroundStyle(checked ? .secondary : .primary)
                                    .lineLimit(1)
                            }
                            .font(.system(size: 13))
                        }
                        .buttonStyle(.plain)
                    } else if !t.isEmpty && !t.hasPrefix("#") {
                        Text(t)
                            .font(.system(size: 13))
                            .foregroundStyle(.secondary)
                            .lineLimit(2)
                    }
                }
            }

            Spacer(minLength: 4)

            HStack(spacing: 6) {
                ForEach(note.tags.prefix(3), id: \.self) { tag in
                    Text("#\(tag)")
                        .font(.system(size: 11, weight: .medium))
                        .padding(.horizontal, 7)
                        .padding(.vertical, 3)
                        .background(Color.primary.opacity(0.07), in: Capsule())
                }
                Spacer()
                ForEach(NoteTint.allCases, id: \.self) { t in
                    Circle()
                        .fill(t.dot)
                        .frame(width: 10, height: 10)
                        .overlay(Circle().stroke(Color.primary.opacity(note.tint == t ? 0.7 : 0), lineWidth: 1.5))
                        .onTapGesture { store.setTint(note, tint: t) }
                }
            }
        }
        .padding(14)
        .frame(minHeight: 180, alignment: .topLeading)
        .background(note.tint.color, in: RoundedRectangle(cornerRadius: 8, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: 8, style: .continuous).stroke(Color.primary.opacity(0.10), lineWidth: 1))
        .shadow(color: .black.opacity(0.04), radius: 3, y: 1)
        .onTapGesture(count: 2) {
            selectedNoteURL = note.url
            editingText = note.body
            viewStyle = .workspace
        }
        .contextMenu {
            Button("Открыть в редакторе") {
                selectedNoteURL = note.url; editingText = note.body; viewStyle = .workspace
            }
            Button(note.isPinned ? "Открепить" : "Закрепить") { store.togglePin(note) }
            Divider()
            Button("Удалить", role: .destructive) { store.delete(note) }
        }
    }

    // MARK: - Notion-style Document Workspace

    private var notionWorkspaceView: some View {
        HSplitView {
            List(selection: $selectedNoteURL) {
                ForEach(filteredNotes) { n in
                    HStack(spacing: 10) {
                        Image(systemName: n.icon.contains(".") || n.icon.allSatisfy(\.isASCII) ? n.icon : "doc.text")
                            .font(.system(size: 15, weight: .medium))
                            .foregroundStyle(n.tint == .none ? accent : n.tint.dot)
                            .frame(width: 20)
                        VStack(alignment: .leading, spacing: 2) {
                            HStack(spacing: 4) {
                                if n.isPinned { Image(systemName: "pin.fill").font(.caption2).foregroundStyle(accent) }
                                Text(n.title).font(.system(size: 13.5, weight: .semibold)).lineLimit(1)
                            }
                            if (n.openTasks + n.doneTasks) > 0 {
                                Text("☑ \(n.doneTasks)/\(n.openTasks + n.doneTasks) задач")
                                    .font(.caption).foregroundStyle(.secondary)
                            }
                        }
                    }
                    .padding(.vertical, 4)
                    .tag(n.url)
                }
            }
            .frame(minWidth: 210, idealWidth: 240, maxWidth: 300)
            .onChange(of: selectedNoteURL) { _, newURL in
                if let u = newURL, let n = store.notes.first(where: { $0.url == u }) { editingText = n.body }
            }

            if let note = currentNote {
                VStack(spacing: 0) {
                    // Notion-style Block Formatting Toolbar
                    HStack(spacing: 8) {
                        Menu {
                            ForEach(symbolChoices, id: \.self) { sym in
                                Button { store.setIcon(note, icon: sym) } label: { Label(sym, systemImage: sym) }
                            }
                        } label: {
                            Image(systemName: note.icon.contains(".") || note.icon.allSatisfy(\.isASCII) ? note.icon : "doc.text")
                        }
                        .menuStyle(.borderlessButton)
                        .frame(width: 30)

                        Button("H1") { insertBlock("\n# Заголовок\n") }
                        Button("H2") { insertBlock("\n## Подзаголовок\n") }
                        Button { insertBlock("\n- [ ] Новая задача") } label: { Label("Задача", systemImage: "checkmark.square") }
                        Button { insertBlock("\n- Пункт") } label: { Label("Список", systemImage: "list.bullet") }
                        Button { insertBlock("\n> Важная мысль") } label: { Label("Цитата", systemImage: "text.quote") }
                        Button { insertBlock("\n```\nкод\n```\n") } label: { Label("Код", systemImage: "chevron.left.forwardslash.chevron.right") }

                        Spacer()

                        Toggle("Просмотр", isOn: $showPreview).toggleStyle(.switch).controlSize(.small)

                        Button {
                            let d = URL(fileURLWithPath: "/Applications/DOC42.app")
                            if FileManager.default.fileExists(atPath: d.path) {
                                NSWorkspace.shared.open([note.url], withApplicationAt: d, configuration: NSWorkspace.OpenConfiguration())
                            }
                        } label: { Label("В DOC42", systemImage: "doc.richtext") }

                        Button(role: .destructive) {
                            store.delete(note)
                            selectedNoteURL = store.notes.first?.url
                        } label: { Image(systemName: "trash") }
                    }
                    .buttonStyle(.bordered)
                    .controlSize(.small)
                    .padding(.horizontal, 18)
                    .padding(.vertical, 10)
                    .background(.bar)

                    Divider()

                    if showPreview {
                        ScrollView {
                            VStack(alignment: .leading, spacing: 10) {
                                let lines = editingText.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
                                ForEach(Array(lines.enumerated()), id: \.offset) { idx, raw in
                                    let t = raw.trimmingCharacters(in: .whitespaces)
                                    if t.hasPrefix("# ") {
                                        Text(String(t.dropFirst(2))).font(.system(size: 28, weight: .bold)).padding(.bottom, 4)
                                    } else if t.hasPrefix("## ") {
                                        Text(String(t.dropFirst(3))).font(.system(size: 20, weight: .semibold)).padding(.top, 8)
                                    } else if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                                        let checked = !t.hasPrefix("- [ ] ")
                                        Button {
                                            store.toggleTaskLine(in: note, lineIndex: idx)
                                            if let updated = store.notes.first(where: { $0.url == note.url }) { editingText = updated.body }
                                        } label: {
                                            HStack(spacing: 8) {
                                                Image(systemName: checked ? "checkmark.square.fill" : "square")
                                                    .foregroundStyle(checked ? Color.green : accent)
                                                Text(String(t.dropFirst(6))).strikethrough(checked)
                                            }
                                            .font(.system(size: 15))
                                        }
                                        .buttonStyle(.plain)
                                    } else if t.hasPrefix("> ") {
                                        Text(String(t.dropFirst(2)))
                                            .italic()
                                            .padding(.leading, 12)
                                            .overlay(Rectangle().fill(accent).frame(width: 3), alignment: .leading)
                                    } else if !t.isEmpty {
                                        Text(t).font(.system(size: 15))
                                    }
                                }
                            }
                            .frame(maxWidth: 740, alignment: .leading)
                            .padding(32)
                            .frame(maxWidth: .infinity)
                        }
                    } else {
                        TextEditor(text: $editingText)
                            .font(.system(size: 15, design: .default))
                            .lineSpacing(5)
                            .padding(24)
                            .onChange(of: editingText) { _, newVal in
                                store.save(url: note.url, newText: newVal)
                            }
                    }
                }
            } else {
                ContentUnavailableView("Нет заметок", systemImage: "note.text", description: Text("Нажмите ⌘N чтобы создать заметку."))
            }
        }
    }

    private func insertBlock(_ snippet: String) {
        editingText += snippet
        if let n = currentNote { store.save(url: n.url, newText: editingText) }
    }
}

// MARK: - Self-Test & App Entry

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
    private var window: NSWindow?
    func applicationDidFinishLaunching(_ notification: Notification) {
        NSApp.activate(ignoringOtherApps: true)
        let win = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 1220, height: 760),
                           styleMask: [.titled, .closable, .miniaturizable, .resizable, .fullSizeContentView],
                           backing: .buffered, defer: false)
        win.title = "NOT42"
        win.toolbarStyle = .unified
        win.minSize = NSSize(width: 860, height: 540)
        win.contentViewController = NSHostingController(rootView: NotRootView())
        win.center()
        win.makeKeyAndOrderFront(nil)
        self.window = win
    }
    func applicationShouldTerminateAfterLastWindowClosed(_ sender: NSApplication) -> Bool { true }
}

@main
enum Not42Entry {
    static func main() {
        if CommandLine.arguments.contains("--selftest") { exit(NotSelfTest.run()) }
        let app = NSApplication.shared; let delegate = NotAppDelegate(); app.delegate = delegate; app.setActivationPolicy(.regular); app.run()
    }
}
