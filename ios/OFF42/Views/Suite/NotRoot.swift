import SwiftUI
import UniformTypeIdentifiers
import PhotosUI
import QuickLook

/// NOT42 — infinite note walls and the Markdown list, as the Mac app (Sources/NOT42), on iPhone and iPad in the Apple
/// design system. iPad (regular width): a sidebar of walls, filters and tags beside the wall or the list (Wall/List in
/// the bar, the Mac's shortcuts). iPhone: the walls screen, then the wall with a floating dock, then a note.
struct NotRoot: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    @ObservedObject private var store = NotStore.shared
    @StateObject private var state = NotState()

    var body: some View {
        // In the combined development app the root sits inside that app's own split view and stack.
        let embedded = model.sections.count > 1
        Group {
            if sizeClass == .regular {
                if embedded {
                    // Beside the combined app's own sidebar: the walls column only when there is room for it.
                    GeometryReader { geo in
                        if geo.size.width >= 760 {
                            HStack(spacing: 0) {
                                NotSidebar().frame(width: 260)
                                Divider()
                                NotDetail()
                            }
                        } else {
                            NotDetail(wallsMenu: true)
                        }
                    }
                } else {
                    NavigationSplitView {
                        NotSidebar().navigationSplitViewColumnWidth(min: 240, ideal: 280, max: 320)
                    } detail: {
                        NavigationStack { NotDetail() }
                    }
                }
            } else if embedded {
                NotPhoneHome()
            } else {
                NavigationStack { NotPhoneHome() }
            }
        }
        .environmentObject(store)
        .environmentObject(state)
        .modifier(NotPresenters(state: state, store: store))
        .onAppear {
            state.store = store
            if !store.walls.contains(where: { $0.id == state.currentWallId }) { state.currentWallId = store.defaultWallId }
        }
        // Files shared or opened with NOT42 (Markdown, text, Evernote, archives): routed here by AppModel.open(url:).
        .onAppear { takeIncoming() }
        .onChange(of: model.suiteIncoming) { _, _ in takeIncoming() }
    }

    private func takeIncoming() {
        guard let url = model.takeIncoming(for: .notes), url.isFileURL else { return }
        state.importNotes([url])
    }
}

// MARK: - State shared by the screens

enum NotFilter: Hashable {
    case all, recent, kind(NotKind), wall(String), tag(String)
}

enum NotStyle: String { case wall, list }

/// The canvas viewport, apart from the rest so that panning redraws only the stage (cards read it at gesture time).
@MainActor
final class NotViewport: ObservableObject {
    @Published var pan: CGSize = .zero
    @Published var zoom: CGFloat = 1
    var size: CGSize = CGSize(width: 390, height: 700)
    /// Two fingers (pinch or two-finger pan) are down: one-finger drags of the stage and cards pause.
    var multiTouch = false
    /// The person has moved or zoomed the wall since it opened (until then a resized screen refits it).
    var userMoved = false
    static let minZoom: CGFloat = 0.35
    static let maxZoom: CGFloat = 2.2

    func zoom(by factor: CGFloat, anchor: CGPoint) {
        let next = min(Self.maxZoom, max(Self.minZoom, zoom * factor))
        let ratio = next / zoom
        guard abs(ratio - 1) > 0.0001 else { return }
        pan = CGSize(width: anchor.x - (anchor.x - pan.width) * ratio, height: anchor.y - (anchor.y - pan.height) * ratio)
        zoom = next
    }

    func world(_ p: CGPoint) -> CGPoint { CGPoint(x: (p.x - pan.width) / zoom, y: (p.y - pan.height) / zoom) }

    var centerWorld: NotPoint {
        let c = world(CGPoint(x: size.width / 2, y: size.height / 2))
        return NotPoint(x: Double(c.x) - 130, y: Double(c.y) - 80)
    }

    /// Shows `rect` (world) whole: zoom to fit (never above 100 %), centred.
    func fit(_ rect: CGRect, animated: Bool = true, minZoom: CGFloat = 0.45, top: Bool = false, inset: UIEdgeInsets) {
        guard !rect.isNull, rect.width > 0, size.width > 40 else { return }
        let w = size.width - inset.left - inset.right, h = size.height - inset.top - inset.bottom
        let z = min(1, max(minZoom, min(w / rect.width, h / rect.height)))
        let p = CGSize(width: inset.left + max(0, (w - rect.width * z) / 2) - rect.minX * z,
                       height: inset.top + (top ? 0 : max(0, (h - rect.height * z) / 2)) - rect.minY * z)
        if animated { withAnimation(.spring(duration: 0.35)) { zoom = z; pan = p } } else { zoom = z; pan = p }
    }
}

@MainActor
final class NotState: ObservableObject {
    weak var store: NotStore?
    let viewport = NotViewport()

    @Published var filter: NotFilter = .wall(NotStore.shared.defaultWallId)
    @Published var currentWallId: String = NotStore.shared.defaultWallId
    @Published var style: NotStyle = ProcessInfo.processInfo.environment["K42_NOT42_LIST"] == "1" ? .list : .wall
    @Published var search = ""

    // Wall
    @Published var selected: Set<String> = []
    @Published var editing: String? = nil
    @Published var editingGroup: String? = nil
    @Published var connectMode = false
    @Published var connectSource: String? = nil
    var cardSizes: [String: CGSize] = [:]
    /// Walls already shown once (the first visit fits the wall to the screen).
    var fitted: Set<String> = []

    // List
    @Published var listSelection: String? = nil

    // iPhone navigation
    @Published var phoneWall: NotWallRoute? = nil
    @Published var phoneNote: NotNoteRoute? = nil

    // Sheets and alerts
    @Published var linkSheet = false
    @Published var importer = false
    @Published var photoPicker = false
    @Published var quickLook: URL? = nil
    @Published var renamingWall: String? = nil
    @Published var draftWallTitle = ""
    @Published var toast: String? = nil
    /// What the system file picker is open for.
    @Published var pickMode: NotPickMode = .attach
    @Published var exportItem: NotShareItem? = nil
    @Published var folderSheet = false
    @Published var importMessage: String? = nil

    var currentWall: NotWall? { store?.walls.first { $0.id == currentWallId } }

    func showWall(_ id: String) {
        endEditing()
        selected = []
        if id != currentWallId {
            currentWallId = id
        }
        filter = .wall(id)
        style = .wall
    }

    func endEditing() {
        editing = nil
        editingGroup = nil
        UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
    }

    func cardSize(_ fileName: String) -> CGSize { cardSizes[fileName] ?? CGSize(width: 268, height: 150) }

    func cardFrame(_ n: NotItem) -> CGRect {
        let p = store?.wallPositions[n.fileName] ?? NotPoint(x: 64, y: 84)
        return CGRect(origin: CGPoint(x: p.x, y: p.y), size: cardSize(n.fileName))
    }

    /// Everything on the wall (cards and frames), in world coordinates.
    func contentBounds(wall: String) -> CGRect {
        guard let store else { return .null }
        let cards = store.notes(onWall: wall).map(cardFrame)
        let frames = store.groups(onWall: wall).map(\.frame)
        return (cards + frames).reduce(CGRect.null) { $0.union($1) }
    }

    func matches(_ n: NotItem) -> Bool {
        let q = search.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
        return q.isEmpty || n.title.lowercased().contains(q) || n.body.lowercased().contains(q)
            || (n.attachment?.originalName.lowercased().contains(q) ?? false)
    }

    /// Notes of the list (filter + search).
    var listNotes: [NotItem] {
        guard let store else { return [] }
        let base: [NotItem]
        switch filter {
        case .all: base = store.notes
        case .recent: base = Array(store.notes.sorted { $0.modified > $1.modified }.prefix(20))
        case .kind(let k): base = store.notes.filter { $0.kind == k }
        case .wall(let id): base = store.notes(onWall: id)
        case .tag(let t): base = store.notes.filter { $0.tags.contains(t) }
        }
        return base.filter(matches)
    }

    func title(of filter: NotFilter) -> String {
        switch filter {
        case .all: return tr("not_all_notes")
        case .recent: return tr("not_recent")
        case .kind(let k): return k == .checklist ? tr("not_checklists") : k.label
        case .wall(let id): return store?.walls.first { $0.id == id }?.title ?? "NOT42"
        case .tag(let t): return "#\(t)"
        }
    }

    // MARK: Commands (dock, menus, keyboard shortcuts)

    /// Creates a card on the current wall and starts editing it in place.
    func addCard(_ kind: NotKind, at point: NotPoint? = nil) {
        guard let store else { return }
        let tints: [NotTint] = [.amber, .sky, .mint, .lavender, .rose]
        let (title, tint): (String, NotTint) = {
            switch kind {
            case .checklist: return (tr("not_tasks"), .amber)
            case .sticky: return (tr("not_idea"), tints[store.notes.count % tints.count])
            default: return (tr("not_new_note"), .none)
            }
        }()
        let n = store.createNote(title: title, kind: kind, tint: tint, at: point ?? viewport.centerWorld, wall: currentWallId)
        if style == .list {
            listSelection = n.fileName
            return
        }
        selected = [n.fileName]
        editing = n.fileName
    }

    /// A new wall becomes the current one; its name is asked for at once unless the caller asks on its own screen.
    @discardableResult
    func newWall(askName: Bool = true) -> NotWall? {
        guard let store else { return nil }
        let w = store.createWall(title: tr("not_wall_n", store.walls.count + 1))
        showWall(w.id)
        draftWallTitle = w.title
        if askName { renamingWall = w.id }
        return w
    }

    /// A frame around the selected cards, or an empty frame in the middle of the view; its name is typed at once.
    func addGroup() {
        guard let store else { return }
        let tints: [NotTint] = [.sky, .amber, .mint, .lavender, .rose]
        let tint = tints[store.wallGroups.count % tints.count]
        let title = tr("not_group_n", store.groups(onWall: currentWallId).count + 1)
        let chosen = store.notes(onWall: currentWallId).filter { selected.contains($0.fileName) }
        let g: NotGroup
        if !chosen.isEmpty {
            let b = chosen.map(cardFrame).reduce(CGRect.null) { $0.union($1) }
            g = store.createGroup(title: title, tint: tint, at: NotPoint(x: b.minX - 24, y: b.minY - 52),
                                  size: CGSize(width: b.width + 48, height: b.height + 76), wall: currentWallId)
        } else {
            let c = viewport.centerWorld
            let small = viewport.size.width < 600
            g = store.createGroup(title: title, tint: tint, at: NotPoint(x: c.x - (small ? 20 : 130), y: c.y - 60),
                                  size: CGSize(width: small ? 320 : 520, height: small ? 260 : 320), wall: currentWallId)
        }
        endEditing()
        editingGroup = g.id
    }

    func deleteSelection() {
        guard let store, editing == nil else { return }
        if style == .wall {
            for n in store.notes where selected.contains(n.fileName) { store.delete(n) }
            selected = []
        } else if let n = store.note(named: listSelection) {
            store.delete(n)
            listSelection = nil
        }
    }

    func zoom(_ factor: CGFloat) {
        viewport.userMoved = true
        let c = CGPoint(x: viewport.size.width / 2, y: viewport.size.height / 2)
        withAnimation(.easeOut(duration: 0.18)) { viewport.zoom(by: factor, anchor: c) }
    }

    func actualSize() {
        viewport.userMoved = true
        withAnimation(.easeOut(duration: 0.2)) {
            let c = CGPoint(x: viewport.size.width / 2, y: viewport.size.height / 2)
            viewport.zoom(by: 1 / viewport.zoom, anchor: c)
        }
    }

    func fitAll(animated: Bool = true) {
        let b = contentBounds(wall: currentWallId)
        guard !b.isNull else { return }
        viewport.fit(b, animated: animated, inset: UIEdgeInsets(top: 24, left: 16, bottom: 110, right: 16))
    }

    // MARK: Import and export

    func pick(_ mode: NotPickMode) {
        pickMode = mode
        importer = true
    }

    /// Imports notes (Markdown, text, Evernote, folders, archives) beside what is on the current wall.
    func importNotes(_ urls: [URL], at point: NotPoint? = nil) {
        guard let store, !urls.isEmpty else { return }
        let b = contentBounds(wall: currentWallId)
        let origin = point ?? (b.isNull ? viewport.centerWorld : NotPoint(x: Double(b.maxX) + 80, y: Double(b.minY)))
        let r = store.importItems(urls, wall: currentWallId, origin: origin)
        if r.notes + r.files == 0 {
            importMessage = tr("not_import_nothing")
        } else {
            importMessage = tr("not_import_done", r.notes, r.files)
            if style == .wall, point == nil { fitAll() }
        }
    }

    func export(_ note: NotItem, as format: NotExportFormat) {
        if let url = store?.exportNote(note, as: format) { exportItem = NotShareItem(url: url) }
    }

    /// The current wall, or every note, as a ZIP of Markdown files and attachments.
    func exportArchive(all: Bool) {
        guard let store else { return }
        let name = all ? tr("section_notes") : (currentWall?.title ?? "NOT42")
        if let url = store.exportArchive(wall: all ? nil : currentWallId, name: name) { exportItem = NotShareItem(url: url) }
    }

    /// Adds picked or dropped files as file cards, fanned out from `point`.
    func attach(_ urls: [URL], at point: NotPoint? = nil) {
        guard let store else { return }
        var base = point ?? viewport.centerWorld
        var last: NotItem?
        for url in urls {
            if let n = store.attachAnyFile(from: url, at: base, wall: currentWallId) {
                last = n
                base.x += 36
                base.y += 28
            }
        }
        if let last { selected = [last.fileName]; listSelection = last.fileName }
    }

    func openFile(_ n: NotItem) {
        guard let store, let att = n.attachment else { return }
        quickLook = store.fileURL(for: att)
    }
}

enum NotPickMode { case attach, importNotes, notesFolder }

struct NotShareItem: Identifiable {
    let url: URL
    var id: URL { url }
}

/// The system share sheet for an exported file (Save to Files, AirDrop, Mail, other apps): a sheet on iPhone, a
/// popover from the bar's trailing end on iPad.
@MainActor
enum NotShare {
    static func present(_ url: URL, done: @escaping () -> Void) {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first,
              let window = scene.windows.first(where: \.isKeyWindow) ?? scene.windows.first,
              var top = window.rootViewController else { done(); return }
        while let p = top.presentedViewController { top = p }
        let vc = UIActivityViewController(activityItems: [url], applicationActivities: nil)
        vc.completionWithItemsHandler = { _, _, _, _ in done() }
        if let pop = vc.popoverPresentationController {
            let rtl = window.effectiveUserInterfaceLayoutDirection == .rightToLeft
            pop.sourceView = window
            pop.sourceRect = CGRect(x: rtl ? 120 : window.bounds.maxX - 120, y: window.safeAreaInsets.top + 44, width: 1, height: 1)
            pop.permittedArrowDirections = .up
        }
        top.present(vc, animated: true)
    }
}

/// Import, export and the notes folder: the walls screen's and the wall's "More" menu.
struct NotExchangeMenu: View {
    @EnvironmentObject private var state: NotState
    var wall = true

    var body: some View {
        Button { state.pick(.importNotes) } label: { Label(tr("not_import"), suite: "download") }
            .accessibilityIdentifier("not-import")
        if wall {
            Button { state.exportArchive(all: false) } label: { Label(tr("not_export_wall"), suite: "share") }
                .accessibilityIdentifier("not-export-wall")
        }
        Button { state.exportArchive(all: true) } label: { Label(tr("not_export_all"), suite: "archive") }
            .accessibilityIdentifier("not-export-all")
        Divider()
        Button { state.folderSheet = true } label: { Label(tr("not_notes_folder"), suite: "folder") }
            .accessibilityIdentifier("not-notes-folder")
    }
}

/// Export a note: Markdown, PDF or plain text files, or its text straight to the share sheet.
struct NotExportMenu: View {
    @EnvironmentObject private var state: NotState
    let note: NotItem

    var body: some View {
        Menu {
            Button(tr("not_export_md")) { state.export(note, as: .markdown) }
            Button(tr("not_export_pdf")) { state.export(note, as: .pdf) }
            Button(tr("not_export_txt")) { state.export(note, as: .text) }
            ShareLink(item: NotConvert.plainText(note.body)) { Label(tr("not_share_text"), suite: "share") }
        } label: { Label(tr("not_export"), suite: "share") }
        .accessibilityIdentifier("not-export-note")
    }
}

/// The notes folder: a folder in Files (iCloud Drive or any provider) that NOT42 keeps in step with its notes.
struct NotFolderSheet: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    @ObservedObject private var sync = NotFolderSync.shared
    @Environment(\.dismiss) private var dismiss
    @State private var choosing = false

    var body: some View {
        NavigationStack {
            Form {
                Section {
                    LabeledContent(tr("not_folder")) {
                        Text(sync.folderName ?? tr("not_folder_none")).foregroundStyle(Theme.sub)
                    }
                    .accessibilityIdentifier("not-folder-name")
                    Button(sync.folderName == nil ? tr("not_folder_choose") : tr("not_folder_change")) { choosing = true }
                        .accessibilityIdentifier("not-folder-choose")
                } footer: {
                    Text(tr("not_folder_note"))
                }
                if sync.folderName != nil {
                    Section {
                        Button(tr("not_sync_now")) { sync.sync(store) }
                            .accessibilityIdentifier("not-sync-now")
                        if let r = sync.lastReport, let d = sync.lastSync {
                            LabeledContent(tr("not_last_sync"), value: d.formatted(date: .omitted, time: .shortened))
                            Text(tr("not_sync_report", r.downloaded, r.uploaded, r.conflicts))
                                .font(.footnote).foregroundStyle(Theme.sub)
                                .accessibilityIdentifier("not-sync-report")
                        }
                        if sync.failed { Text(tr("not_folder_unavailable")).foregroundStyle(.red) }
                    }
                    Section {
                        Button(tr("not_folder_stop"), role: .destructive) { sync.stop() }
                    }
                }
            }
            // Its own picker: the root's cannot present over this sheet.
            .fileImporter(isPresented: $choosing, allowedContentTypes: [.folder]) { result in
                if case .success(let url) = result { sync.choose(url, store: store) }
            }
            .navigationTitle(tr("not_notes_folder"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("done")) { dismiss() }.accessibilityIdentifier("not-folder-done")
                }
            }
        }
    }
}

struct NotWallRoute: Hashable, Identifiable {
    let id: String
    /// A wall just made on the walls screen: its screen asks for the name once it is shown.
    var askName = false
}

struct NotNoteRoute: Hashable, Identifiable {
    let id: String
}

// MARK: - Sheets, pickers, alerts, keyboard shortcuts

private struct NotPresenters: ViewModifier {
    @ObservedObject var state: NotState
    @ObservedObject var store: NotStore
    @State private var photoItems: [PhotosPickerItem] = []
    @Environment(\.scenePhase) private var scenePhase

    private var pickTypes: [UTType] {
        switch state.pickMode {
        case .attach: return [.item]
        case .notesFolder: return [.folder]
        case .importNotes:
            let extra = ["md", "markdown", "enex"].compactMap { UTType(filenameExtension: $0) }
            return [.folder, .plainText, .text, .zip, .xml] + extra
        }
    }

    func body(content: Content) -> some View {
        content
            .sheet(isPresented: $state.linkSheet) {
                NotLinkSheet().environmentObject(state).environmentObject(store)
            }
            .fileImporter(isPresented: $state.importer, allowedContentTypes: pickTypes, allowsMultipleSelection: state.pickMode != .notesFolder) { result in
                guard case .success(let urls) = result else { return }
                switch state.pickMode {
                case .attach: state.attach(urls)
                case .importNotes: state.importNotes(urls)
                case .notesFolder: if let u = urls.first { NotFolderSync.shared.choose(u, store: store) }
                }
            }
            .onChange(of: state.exportItem?.url) { _, url in
                guard let url else { return }
                NotShare.present(url) { state.exportItem = nil }
            }
            .sheet(isPresented: $state.folderSheet) {
                NotFolderSheet().environmentObject(state).environmentObject(store)
            }
            .alert(state.importMessage ?? "", isPresented: Binding(get: { state.importMessage != nil }, set: { if !$0 { state.importMessage = nil } })) {
                Button(tr("not_ok")) { state.importMessage = nil }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase == .active || phase == .background { NotFolderSync.shared.sync(store) }
            }
            .photosPicker(isPresented: $state.photoPicker, selection: $photoItems, maxSelectionCount: 10, matching: .images)
            .onChange(of: photoItems) { _, items in
                guard !items.isEmpty else { return }
                photoItems = []
                Task { @MainActor in
                    var urls: [URL] = []
                    for (i, item) in items.enumerated() {
                        guard let data = try? await item.loadTransferable(type: Data.self) else { continue }
                        let ext = item.supportedContentTypes.first?.preferredFilenameExtension ?? "jpg"
                        let url = FileManager.default.temporaryDirectory.appendingPathComponent("\(tr("not_photo"))-\(i + 1).\(ext)")
                        try? data.write(to: url)
                        urls.append(url)
                    }
                    state.attach(urls)
                }
            }
            .quickLookPreview($state.quickLook)
            .alert(tr("not_rename_wall"), isPresented: Binding(get: { state.renamingWall != nil }, set: { if !$0 { state.renamingWall = nil } })) {
                TextField(tr("not_name"), text: $state.draftWallTitle)
                    .accessibilityIdentifier("not-wall-name")
                Button(tr("not_cancel"), role: .cancel) { state.renamingWall = nil }
                Button(tr("not_rename")) {
                    if let id = state.renamingWall { store.renameWall(id: id, title: state.draftWallTitle) }
                    state.renamingWall = nil
                }
            }
    }
}

/// The Mac's menu shortcuts, as hidden buttons (they also list in the iPad's ⌘ overlay).
struct NotShortcuts: View {
    @EnvironmentObject private var state: NotState

    var body: some View {
        ZStack {
            Button(tr("not_new_card")) { state.addCard(.note) }
                .keyboardShortcut("n", modifiers: .command)
            Button(tr("not_new_wall")) { state.newWall() }
                .keyboardShortcut("n", modifiers: [.command, .shift])
            Button(tr("not_import")) { state.pick(.importNotes) }
                .keyboardShortcut("i", modifiers: [.command, .shift])
            Button(tr("not_export_wall")) { state.exportArchive(all: false) }
                .keyboardShortcut("e", modifiers: [.command, .shift])
            Button(tr("not_group_cards")) { if state.style == .wall { state.addGroup() } }
                .keyboardShortcut("g", modifiers: [.command, .option])
            if state.editing == nil {
                Button(tr("not_delete_card")) { state.deleteSelection() }
                    .keyboardShortcut(.delete, modifiers: .command)
            } else {
                Button(tr("done")) { state.endEditing() }
                    .keyboardShortcut(.escape, modifiers: [])
            }
            Button(tr("not_wall")) { state.endEditing(); state.style = .wall; state.filter = .wall(state.currentWallId) }
                .keyboardShortcut("1", modifiers: .command)
            Button(tr("not_list")) { state.endEditing(); state.style = .list }
                .keyboardShortcut("2", modifiers: .command)
            Button(tr("not_zoom_in")) { state.zoom(1.18) }
                .keyboardShortcut("=", modifiers: .command)
            Button(tr("not_zoom_out")) { state.zoom(0.85) }
                .keyboardShortcut("-", modifiers: .command)
            Button(tr("not_actual_size")) { state.actualSize() }
                .keyboardShortcut("0", modifiers: .command)
        }
        .opacity(0)
        .frame(width: 0, height: 0)
        .accessibilityHidden(true)
    }
}

// MARK: - Sidebar (iPad) and walls screen (iPhone)

private struct NotRowLabel: View {
    let title: String
    let icon: String
    var count: Int? = nil

    var body: some View {
        HStack(spacing: 10) {
            KitIcon(name: icon, side: 20).foregroundStyle(Theme.accentText)
            Text(title).lineLimit(1)
            Spacer(minLength: 4)
            if let count { Text("\(count)").font(.subheadline.monospacedDigit()).foregroundStyle(Theme.sub) }
        }
    }
}

struct NotSidebar: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState

    var body: some View {
        List(selection: Binding(get: { state.filter }, set: { f in
            guard let f else { return }
            state.endEditing()
            state.selected = []
            if case .wall(let id) = f { state.showWall(id) } else { state.filter = f; state.style = .list }
        })) {
            Section {
                NotRowLabel(title: tr("not_all_notes"), icon: "notes", count: store.notes.count).tag(NotFilter.all)
                NotRowLabel(title: tr("not_recent"), icon: "history").tag(NotFilter.recent)
                NotRowLabel(title: tr("not_checklists"), icon: "checkCircle",
                            count: store.notes.filter { $0.kind == .checklist }.count).tag(NotFilter.kind(.checklist))
            }
            Section(tr("not_walls")) {
                ForEach(store.walls) { w in
                    NotRowLabel(title: w.title, icon: "frame", count: store.notes(onWall: w.id).count)
                        .tag(NotFilter.wall(w.id))
                        .accessibilityIdentifier("not-wall-row")
                        .contextMenu { NotWallMenu(wall: w) }
                }
                Button { state.newWall() } label: {
                    Label { Text(tr("not_new_wall")) } icon: { KitIcon(name: "plus", side: 20) }
                        .foregroundStyle(Theme.sub)
                }
                .accessibilityIdentifier("not-new-wall")
            }
            if !store.allTags().isEmpty {
                Section(tr("not_tags")) {
                    ForEach(store.allTags(), id: \.self) { tag in
                        Text(verbatim: "#\(tag)").foregroundStyle(Theme.accentText).tag(NotFilter.tag(tag))
                    }
                }
            }
        }
        .listStyle(.sidebar)
        .navigationTitle(tr("section_notes"))
        .safeAreaInset(edge: .bottom) {
            HStack(spacing: 6) {
                KitIcon(name: "folder", side: 16)
                Text(tr("not_folder_footer")).font(.caption).lineLimit(1)
                Spacer()
            }
            .foregroundStyle(Theme.sub)
            .padding(.horizontal, 16).padding(.vertical, 10)
            .background(.bar)
        }
        .accessibilityIdentifier("not-sidebar")
    }
}

/// Rename / delete of a wall (context menu and swipe).
struct NotWallMenu: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    let wall: NotWall

    var body: some View {
        Button { state.draftWallTitle = wall.title; state.renamingWall = wall.id } label: {
            Label(tr("not_rename_dots"), suite: "rename")
        }
        if store.walls.count > 1 {
            Button(role: .destructive) { deleteWall() } label: { Label(tr("not_delete_wall"), suite: "trash") }
        }
    }

    func deleteWall() {
        store.deleteWall(id: wall.id)
        if state.currentWallId == wall.id { state.showWall(store.defaultWallId) }
    }
}

/// iPhone: the walls, the note filters and tags; a wall opens its canvas, a filter the list.
struct NotPhoneHome: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    @State private var searchNote: NotNoteRoute? = nil

    var body: some View {
        List {
            if !state.search.isEmpty {
                Section {
                    ForEach(state.listNotesForSearch) { n in
                        Button { searchNote = NotNoteRoute(id: n.fileName) } label: { NotListRow(note: n).contentShape(Rectangle()) }
                            .foregroundStyle(Theme.text)
                    }
                }
            } else {
                Section(tr("not_walls")) {
                    ForEach(store.walls) { w in
                        Button {
                            state.showWall(w.id)
                            state.phoneWall = NotWallRoute(id: w.id)
                        } label: {
                            NotRowLabel(title: w.title, icon: "frame", count: store.notes(onWall: w.id).count)
                                .contentShape(Rectangle())
                        }
                        .foregroundStyle(Theme.text)
                        .accessibilityIdentifier("not-wall-row")
                        .contextMenu { NotWallMenu(wall: w) }
                        .swipeActions {
                            if store.walls.count > 1 {
                                Button(role: .destructive) { NotWallMenu(wall: w).deleteWall() } label: { Label(tr("not_delete_wall"), suite: "trash") }
                            }
                            Button { state.draftWallTitle = w.title; state.renamingWall = w.id } label: { Label(tr("not_rename"), suite: "rename") }
                                .tint(Theme.accent)
                        }
                    }
                }
                Section(tr("not_notes")) {
                    filterRow(.all, icon: "notes", count: store.notes.count)
                    filterRow(.recent, icon: "history", count: nil)
                    filterRow(.kind(.checklist), icon: "checkCircle", count: store.notes.filter { $0.kind == .checklist }.count)
                }
                if !store.allTags().isEmpty {
                    Section(tr("not_tags")) {
                        ForEach(store.allTags(), id: \.self) { tag in
                            Button {
                                state.filter = .tag(tag); state.style = .list
                                state.phoneWall = NotWallRoute(id: "list")
                            } label: {
                                HStack { Text(verbatim: "#\(tag)").foregroundStyle(Theme.accentText); Spacer() }.contentShape(Rectangle())
                            }
                        }
                    }
                }
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle(tr("section_notes"))
        .searchable(text: $state.search, prompt: tr("not_search"))
        .toolbar {
            ToolbarItem(placement: .topBarLeading) {
                Menu { NotExchangeMenu(wall: false) } label: { KitIcon(name: "more", side: 22) }
                    .accessibilityLabel(tr("not_more"))
                    .accessibilityIdentifier("not-more")
            }
            ToolbarItem(placement: .topBarTrailing) {
                Button {
                    // A new wall opens at once; its name is asked for over it.
                    if let w = state.newWall(askName: false) { state.phoneWall = NotWallRoute(id: w.id, askName: true) }
                } label: { KitIcon(name: "plus", side: 22) }
                    .accessibilityLabel(tr("not_new_wall"))
                    .accessibilityIdentifier("not-new-wall")
            }
        }
        // Destinations take the stack's environment (in the combined app, a stack outside this root): pass the models on.
        .navigationDestination(item: $state.phoneWall) { route in
            NotPhoneStage(isList: route.id == "list", askName: route.askName).environmentObject(store).environmentObject(state)
        }
        .navigationDestination(item: $searchNote) { route in
            NotNoteScreen(fileName: route.id).environmentObject(store).environmentObject(state)
        }
        .accessibilityIdentifier("not-walls")
    }

    private func filterRow(_ f: NotFilter, icon: String, count: Int?) -> some View {
        Button {
            state.filter = f; state.style = .list
            state.phoneWall = NotWallRoute(id: "list")
        } label: {
            NotRowLabel(title: state.title(of: f), icon: icon, count: count).contentShape(Rectangle())
        }
        .foregroundStyle(Theme.text)
    }
}

extension NotState {
    var listNotesForSearch: [NotItem] { (store?.notes ?? []).filter(matches) }
}

/// iPhone: a wall's canvas, or the list (the dock's List switches between them in place).
struct NotPhoneStage: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    let isList: Bool
    var askName = false
    @State private var naming = false
    @State private var asked = false
    @State private var draft = ""

    var body: some View {
        Group {
            if state.style == .wall, !isList {
                NotCanvas()
                    .navigationTitle(store.walls.first { $0.id == state.currentWallId }?.title ?? "NOT42")
            } else {
                NotListScreen(compact: true)
                    .navigationTitle(state.title(of: state.filter))
            }
        }
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            if state.editing != nil {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { state.endEditing() } label: { Text(tr("done")).fontWeight(.semibold).foregroundStyle(Theme.accentText) }
                        .accessibilityIdentifier("not-done")
                }
            } else if !isList, state.style == .list {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { state.style = .wall; state.filter = .wall(state.currentWallId) } label: { KitIcon(name: "frame", side: 22) }
                        .accessibilityLabel(tr("not_wall"))
                        .accessibilityIdentifier("not-show-wall")
                }
            } else if !isList {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu { NotExchangeMenu() } label: { KitIcon(name: "more", side: 22) }
                        .accessibilityLabel(tr("not_more"))
                        .accessibilityIdentifier("not-more")
                }
            }
        }
        .onDisappear {
            if !isList { state.endEditing() }
        }
        .onAppear {
            guard askName, !asked, !isList, let w = state.currentWall else { return }
            asked = true
            draft = w.title
            DispatchQueue.main.asyncAfter(deadline: .now() + 0.4) { naming = true }
        }
        .alert(tr("not_rename_wall"), isPresented: $naming) {
            TextField(tr("not_name"), text: $draft).accessibilityIdentifier("not-wall-name")
            Button(tr("not_cancel"), role: .cancel) {}
            Button(tr("not_rename")) { store.renameWall(id: state.currentWallId, title: draft) }
        }
    }
}

/// iPad detail: the wall or the list, Wall/List in the bar.
struct NotDetail: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    /// No walls column beside it: the walls, filters and New Wall are a menu in the bar.
    var wallsMenu = false

    var body: some View {
        Group {
            if state.style == .wall, case .wall = state.filter {
                NotCanvas()
            } else {
                NotListScreen(compact: false)
            }
        }
        .navigationTitle(title)
        .navigationBarTitleDisplayMode(.inline)
        .toolbar {
            // The centre holds Wall/List, so the title sits at the leading edge (as on the Mac's title bar).
            ToolbarItem(placement: .topBarLeading) {
                if wallsMenu {
                    Menu {
                        Section(tr("not_walls")) {
                            ForEach(store.walls) { w in
                                Button { state.showWall(w.id) } label: {
                                    if case .wall(w.id) = state.filter { Label(w.title, suite: "check") } else { Text(w.title) }
                                }
                            }
                            Button { state.newWall() } label: { Label(tr("not_new_wall"), suite: "plus") }
                        }
                        Section {
                            Button(tr("not_all_notes")) { state.filter = .all; state.style = .list }
                            Button(tr("not_recent")) { state.filter = .recent; state.style = .list }
                            Button(tr("not_checklists")) { state.filter = .kind(.checklist); state.style = .list }
                        }
                    } label: {
                        HStack(spacing: 4) {
                            Text(title).font(.headline).lineLimit(1)
                            KitIcon(name: "down", side: 14)
                        }
                        .fixedSize()
                        .padding(.horizontal, 6)
                        .foregroundStyle(Theme.text)
                    }
                    .accessibilityLabel(tr("not_walls"))
                    .accessibilityIdentifier("not-walls-menu")
                } else {
                    Text(title)
                        .font(.headline)
                        .lineLimit(1)
                        .fixedSize()
                        .padding(.horizontal, 6)
                        .accessibilityAddTraits(.isHeader)
                }
            }
            ToolbarItem(placement: .principal) {
                KitSegments(items: [(NotStyle.wall, tr("not_wall")), (NotStyle.list, tr("not_list"))],
                            selection: Binding(get: { state.style }, set: { s in
                                state.endEditing()
                                state.style = s
                                if s == .wall { state.filter = .wall(state.currentWallId) }
                            }),
                            identifier: "not-mode", segmentIdentifiers: ["not-mode-wall", "not-mode-list"])
                .frame(width: 180)
            }
            if state.editing != nil {
                ToolbarItem(placement: .topBarTrailing) {
                    Button { state.endEditing() } label: { Text(tr("done")).fontWeight(.semibold).foregroundStyle(Theme.accentText) }
                        .accessibilityIdentifier("not-done")
                }
            } else {
                ToolbarItem(placement: .topBarTrailing) {
                    Menu { NotExchangeMenu(wall: state.style == .wall) } label: { KitIcon(name: "more", side: 22) }
                        .accessibilityLabel(tr("not_more"))
                        .accessibilityIdentifier("not-more")
                }
            }
        }
        .searchable(text: $state.search, placement: .toolbar, prompt: tr("not_search"))
        .background { NotShortcuts() }
    }

    private var title: String { state.style == .wall ? (store.walls.first { $0.id == state.currentWallId }?.title ?? "NOT42") : state.title(of: state.filter) }
}

// MARK: - Link sheet

struct NotLinkSheet: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    @State private var title = ""
    @State private var address = "https://"

    private var valid: Bool { address.trimmingCharacters(in: .whitespacesAndNewlines).count >= 8 }

    var body: some View {
        KitSheet(title: tr("not_add_link"), primary: tr("not_add"), primaryIdentifier: "not-link-add", primaryEnabled: valid,
                 scrolls: false, closeIdentifier: "not-link-close", close: { state.linkSheet = false }, action: add) {
            KitLabel(text: tr("not_title"))
            KitField(text: $title, placeholder: tr("not_link_title_hint"), identifier: "not-link-title")
            KitLabel(text: tr("not_address"))
            TextField("https://example.com", text: $address)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .padding(.horizontal, 12)
                .frame(height: Theme.touch)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityIdentifier("not-link-url")
                .onSubmit { if valid { add() } }
        }
        .kitSheet([.medium])
    }

    private func add() {
        let u = address.trimmingCharacters(in: .whitespacesAndNewlines)
        let t = title.trimmingCharacters(in: .whitespacesAndNewlines)
        let n = store.createNote(title: t.isEmpty ? (URL(string: u)?.host ?? tr("not_kind_link")) : t, kind: .link, tint: .sky,
                                 linkURL: u, at: state.viewport.centerWorld, wall: state.currentWallId)
        state.selected = [n.fileName]
        state.listSelection = n.fileName
        state.linkSheet = false
    }
}
