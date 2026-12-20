import PDFKit
import PhotosUI
import SwiftUI

// PPT42 on a phone (canvas PptOverview, PptEdit, PptText, PptInsert, PptFormat, PptReorder, PptShow, PptPresenter),
// built on the engine's PresentationSession: every change is one engine command; the deck is written into the file
// shortly after each change (one step of the file's history, as in DOC42). Slides are drawn from the engine's
// one-page PDF of each slide.

/// A slide of the deck, as `state()` lists it.
struct PptSlideInfo: Equatable {
    var title: String
    var notes: String
    var hidden: Bool
    var canDelete: Bool
    var canDuplicate: Bool
    var canHide: Bool
    var canEditNotes: Bool
}

/// An object of the current slide (`slide(index, {"objects": true})`), geometry in slide units.
struct PptObject: Equatable, Identifiable {
    let id: UInt64
    var kind: String
    var frame: CGRect
    var text: String
    var canEditText: Bool
    var bold: Bool
    var italic: Bool
    var underline: Bool
    var points: Double
}

@MainActor
@Observable
final class PptController: PendingFileEditor {
    private(set) var slides: [PptSlideInfo] = []
    private(set) var current = 0
    private(set) var space = CGSize(width: 960, height: 540)
    private(set) var objects: [PptObject] = []
    var selected: UInt64?
    private(set) var revision = 0
    var failure: String?
    var editing = false
    var canEdit = false

    @ObservationIgnored private var session: PresentationSession?
    @ObservationIgnored private var fileID = 0
    @ObservationIgnored private var ext = ""
    @ObservationIgnored private weak var model: AppModel?
    @ObservationIgnored private var loadedBytes: Data?
    private var saves = EditorSaveQueue()
    var dirty: Bool { saves.dirty }
    var hasPendingChanges: Bool { dirty }
    private let images = EditorImageCache(mebibytes: 32)

    var selectedObject: PptObject? { objects.first { $0.id == selected } }

    // MARK: Loading

    func load(_ file: OpenedFile, model: AppModel) async {
        self.model = model
        fileID = file.id
        ext = file.ext.lowercased()
        guard file.bytes != loadedBytes else { return }
        let bytes = file.bytes, ext = ext
        do {
            let session = try await Engine.run {
                let session = try PresentationSession.open(bytes: bytes, ext: ext)
                session.useFileHistory()
                return session
            }
            guard !Task.isCancelled, !dirty, fileID == file.id, model.files.first(where: { $0.id == file.id })?.bytes == bytes else { return }
            self.session = session
            loadedBytes = bytes
            saves = EditorSaveQueue()
            failure = nil
            canEdit = ["pptx", "odp"].contains(ext) && (FileStore.savesInPlace(file) || file.url == nil)
            refresh()
        } catch {
            failure = error.engineMessage
            canEdit = false
        }
    }

    /// Reads the deck and the current slide's objects again; slide pictures are drawn anew.
    private func refresh() {
        guard let session,
              let state = try? JSONSerialization.jsonObject(with: Data(session.state().utf8)) as? [String: Any] else { return }
        slides = ((state["slides"] as? [[String: Any]]) ?? []).map { s in
            PptSlideInfo(title: s["title"] as? String ?? "", notes: s["notes"] as? String ?? "", hidden: s["hidden"] as? Bool ?? false,
                         canDelete: s["canDelete"] as? Bool ?? false, canDuplicate: s["canDuplicate"] as? Bool ?? false,
                         canHide: s["canHide"] as? Bool ?? false, canEditNotes: s["canEditNotes"] as? Bool ?? false)
        }
        if let space = state["space"] as? [String: Any] {
            self.space = CGSize(width: (space["width"] as? NSNumber)?.doubleValue ?? 960, height: (space["height"] as? NSNumber)?.doubleValue ?? 540)
        }
        current = min(current, max(0, slides.count - 1))
        readObjects()
        images.removeAll()
        revision += 1
    }

    private func readObjects() {
        guard let session, !slides.isEmpty, let json = try? session.slide(index: UInt32(current), optionsJson: #"{"objects":true}"#),
              let root = try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any] else { objects = []; return }
        objects = ((root["objects"] as? [[String: Any]]) ?? []).compactMap { o in
            guard let id = (o["id"] as? NSNumber)?.uint64Value else { return nil }
            let number = { (key: String) in CGFloat((o[key] as? NSNumber)?.doubleValue ?? 0) }
            let run = (((o["paragraphs"] as? [[String: Any]])?.first?["runs"] as? [[String: Any]])?.first) ?? [:]
            return PptObject(id: id, kind: o["kind"] as? String ?? "", frame: CGRect(x: number("x"), y: number("y"), width: number("width"), height: number("height")),
                             text: o["text"] as? String ?? "", canEditText: o["canEditText"] as? Bool ?? false,
                             bold: run["bold"] as? Bool ?? false, italic: run["italic"] as? Bool ?? false,
                             underline: run["underline"] as? Bool ?? false, points: (run["points"] as? NSNumber)?.doubleValue ?? 18)
        }
        if let selected, !objects.contains(where: { $0.id == selected }) { self.selected = nil }
    }

    func select(slide index: Int) {
        guard slides.indices.contains(index) else { return }
        current = index
        selected = nil
        readObjects()
    }

    /// The slide drawn from the engine's one-page PDF, `width` points wide.
    func image(_ index: Int, width: CGFloat) -> UIImage? {
        let key = "\(index)-\(Int(width))"
        if let image = images[key] { return image }
        guard let session, let pdf = try? session.slidePdf(index: UInt32(index)), let page = PDFDocument(data: pdf)?.page(at: 0) else { return nil }
        let bounds = page.bounds(for: .mediaBox)
        let image = page.thumbnail(of: CGSize(width: width, height: width * bounds.height / max(bounds.width, 1)), for: .mediaBox)
        images[key] = image
        return image
    }

    // MARK: Commands

    /// One engine command on the current slide (one Undo step); errors are shown and change nothing.
    @discardableResult
    func apply(_ command: [String: Any], media: Data = Data()) -> [String: Any]? {
        guard canEdit, let session else { return nil }
        var command = command
        if command["slide"] == nil { command["slide"] = current }
        guard let data = try? JSONSerialization.data(withJSONObject: command) else { return nil }
        do {
            let json = try session.apply(commandJson: String(decoding: data, as: UTF8.self), media: media)
            let result = (try? JSONSerialization.jsonObject(with: Data(json.utf8)) as? [String: Any]) ?? [:]
            if let now = (result["current"] as? NSNumber)?.intValue { current = now }
            refresh()
            changed()
            return result
        } catch {
            model?.notify(error.engineMessage, error: true)
            return nil
        }
    }

    func addSlide(layout: String = "title-content") {
        apply(["command": "add_slide", "after": current, "layout": layout])
        if let last = slides.indices.last { select(slide: min(current, last)) }
    }

    func duplicateSlide(_ index: Int) { apply(["command": "duplicate_slide", "slide": index]) }
    func deleteSlide(_ index: Int) { apply(["command": "delete_slide", "slide": index]) }
    func moveSlide(_ from: Int, to: Int) {
        apply(["command": "move_slide", "from": from, "to": to])
        select(slide: to)
    }
    func setHidden(_ index: Int, _ hidden: Bool) { apply(["command": "set_hidden", "slide": index, "hidden": hidden]) }
    func setNotes(_ notes: String) { apply(["command": "set_notes", "notes": notes]) }
    func setLayout(_ layout: String) { apply(["command": "set_layout", "layout": layout]) }
    func setTheme(_ name: String?) { apply(["command": "set_theme", "name": name as Any? ?? NSNull()]) }

    /// Inserts an object in the middle of the slide and selects it.
    func insert(_ kind: String, extra: [String: Any] = [:], media: Data = Data()) {
        var command: [String: Any] = ["command": "insert", "kind": kind]
        let w = space.width * 0.4, h = space.height * 0.3
        if kind != "picture" && kind != "chart" {
            command["x"] = (space.width - w) / 2
            command["y"] = (space.height - h) / 2
            command["width"] = w
            command["height"] = h
        }
        for (key, value) in extra { command[key] = value }
        if let result = apply(command, media: media), let id = ((result["result"] as? [String: Any])?["object"] as? NSNumber)?.uint64Value {
            selected = id
        }
    }

    /// Moves the selected object by a distance in slide units.
    func move(_ id: UInt64, by delta: CGSize) {
        guard let object = objects.first(where: { $0.id == id }) else { return }
        apply(["command": "update", "objects": [["id": id, "x": object.frame.minX + delta.width, "y": object.frame.minY + delta.height]]])
    }

    func setText(_ id: UInt64, _ text: String) { apply(["command": "set_text", "object": id, "text": text]) }
    func format(_ id: UInt64, _ values: [String: Any]) {
        var command: [String: Any] = ["command": "format", "objects": [id]]
        for (key, value) in values { command[key] = value }
        apply(command)
    }
    func fill(_ id: UInt64, _ color: String) { apply(["command": "update", "objects": [["id": id, "fill": color, "fillVisible": true]]]) }
    func delete(_ id: UInt64) {
        apply(["command": "delete_objects", "objects": [id]])
        selected = nil
    }
    func duplicate(_ id: UInt64) { apply(["command": "duplicate_objects", "objects": [id]]) }
    func toFront(_ id: UInt64) { apply(["command": "arrange", "objects": [id], "to": "front"]) }

    // MARK: Saving and history

    private func changed() {
        saves.changed(after: .milliseconds(700)) { [weak self] in _ = await self?.saveSession() }
    }

    @discardableResult
    func flush() async -> Bool {
        return await saveSession()
    }

    private func saveSession() async -> Bool {
        guard dirty else { return true }
        guard let session, let model else { return false }
        let id = fileID, ext = ext, queue = saves
        return await queue.flush({ [self] in
            guard saves === queue, fileID == id,
                  let file = model.files.first(where: { $0.id == id }),
                  file.bytes == loadedBytes else { throw CancellationError() }
            let bytes = try await Engine.run { try session.save(ext: ext) }
            guard saves === queue, fileID == id else { throw CancellationError() }
            if bytes != file.bytes {
                try await model.replace(file, with: bytes)
                guard saves === queue, fileID == id else { throw CancellationError() }
                loadedBytes = bytes
            }
        }, model: model)
    }

    var canUndo: Bool { dirty || (model?.canUndo(fileID) ?? false) }
    var canRedo: Bool { !dirty && (model?.canRedo(fileID) ?? false) }

    func history(undo: Bool) {
        Task {
            guard await flush() else { return }
            guard let model, let file = model.files.first(where: { $0.id == fileID }) else { return }
            model.history(file, undo: undo)
        }
    }
}

// MARK: - The screen

struct PptScreen: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @State private var slidesShown = true
    @State private var inspector = true
    @State private var inspectorTab = 0
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    let deck: PptController
    @State private var sheet: PptSheet?
    @State private var reordering = false
    @State private var showing = false
    @State private var photo: PhotosPickerItem?
    @State private var picking = false

    enum PptSheet: String, Identifiable { case text, insert, format, layout, notes; var id: String { rawValue } }

    var body: some View {
        Group {
            if sizeClass == .regular { wideScreen } else { phoneScreen }
        }
        .task(id: file.bytes) { await deck.load(file, model: model) }
        .onDisappear { if deck.hasPendingChanges { Task { await deck.flush() } } }
        .sheet(item: $sheet) { which in
            Group {
                switch which {
                case .text: PptTextSheet(deck: deck) { sheet = nil }
                case .insert: PptInsertSheet(deck: deck, picture: { sheet = nil; picking = true }) { sheet = nil }
                case .format: PptFormatSheet(deck: deck) { sheet = nil }
                case .layout: PptLayoutSheet(deck: deck) { sheet = nil }
                case .notes: PptNotesSheet(deck: deck) { sheet = nil }
                }
            }
            .kitSheet([.medium, .large])
        }
        .photosPicker(isPresented: $picking, selection: $photo, matching: .images)
        .onChange(of: photo) { _, item in
            guard let item else { return }
            Task {
                if let data = try? await item.loadTransferable(type: Data.self), let image = UIImage(data: data),
                   let png = data.starts(with: [0x89, 0x50]) || data.starts(with: [0xFF, 0xD8]) ? data : image.pngData() {
                    let w = deck.space.width * 0.5
                    deck.insert("picture", extra: ["width": w, "height": w * image.size.height / max(image.size.width, 1)], media: png)
                }
                photo = nil
            }
        }
        .fullScreenCover(isPresented: $reordering) { PptReorderScreen(deck: deck) { reordering = false } }
        .fullScreenCover(isPresented: $showing) { PptShowScreen(deck: deck, start: deck.current) { showing = false } }
    }

    // MARK: TabPpt (regular width)

    private var wideScreen: some View {
        VStack(spacing: 0) {
            TabletBar(file: file, sidebar: $slidesShown, canUndo: deck.canUndo, canRedo: deck.canRedo,
                      undo: { deck.history(undo: true) }, redo: { deck.history(undo: false) },
                      back: { Task { if await deck.flush() { model.requestClose(file) } } }) {
                // The insert tools float in a dock under the slide (as the Mac's insert dock), so the bar stays short.
                EmptyView()
            } trailing: {
                MoreMenu(file: file, flush: { await deck.flush() }) {
                    Button { reordering = true } label: { Label(tr("mob_ppt_slides"), suite: "slides") }
                        .disabled(!deck.canEdit).accessibilityIdentifier("ppt-reorder")
                }
                IconButton(symbol: "inspector", label: tr("editor_inspector"), identifier: "inspector-toggle", selected: inspector) {
                    withAnimation(.snappy) { inspector.toggle() }
                }
                // The screen's one primary action: Play, the accent rounded rectangle (radius 12).
                Button { showing = true } label: {
                    Label { Text(tr("mob_ppt_play")) } icon: { KitIcon(name: "play", side: 16) }
                        .font(.subheadline.weight(.semibold)).foregroundStyle(Theme.onFab)
                        .padding(.horizontal, 14).frame(height: 36)
                        .background(Theme.accent, in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
                        .frame(minHeight: Theme.touch).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(deck.slides.isEmpty)
                .accessibilityIdentifier("tab-play")
            }
            HStack(spacing: 0) {
                if slidesShown { slideSidebar }
                VStack(spacing: 0) {
                    if let failure = deck.failure { KitBanner(text: failure) }
                    canvas
                    if deck.canEdit { wideDock }
                    notesPanel
                }
                .background(Theme.desk)
                if inspector && deck.canEdit {
                    TabletInspector(tabs: [(0, tr("mob_ppt_fill")), (1, tr("mob_text")), (2, tr("mob_ppt_slide"))], tab: $inspectorTab,
                                    identifier: "ppt-inspector-tab") {
                        let page = PptFormatSheet(deck: deck) {}
                        switch inspectorTab {
                        case 0: page.fillControls
                        case 1: page.textControls
                        default: slideControls
                        }
                    }
                    .tint(Theme.accent)
                }
            }
        }
        .background(Theme.background)
        .toolbar(.hidden, for: .navigationBar)
        // Panels open by themselves only when there is room beside the page (a narrow Split View pane, a forced
        // test width); the toggles in the bar still show them.
        .onGeometryChange(for: Bool.self, of: { $0.size.width >= 1000 }) { slidesShown = $0 }
        .onGeometryChange(for: Bool.self, of: { $0.size.width >= 760 }) { inspector = $0 }
        .onAppear { deck.editing = true }
    }

    /// TabPpt's slides down the left, numbered, with the chosen one outlined.
    private var slideSidebar: some View {
        ScrollView {
            LazyVStack(alignment: .leading, spacing: 12) {
                ForEach(deck.slides.indices, id: \.self) { i in
                    Button { deck.select(slide: i) } label: {
                        HStack(alignment: .top, spacing: 6) {
                            Text("\(i + 1)").font(.caption.monospacedDigit()).foregroundStyle(Theme.sub).frame(width: 18)
                            slideCard(i, width: 160).frame(width: 160)
                                .overlay(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous).stroke(i == deck.current ? Theme.accent : Theme.line, lineWidth: i == deck.current ? 2 : 1))
                                .opacity(deck.slides[i].hidden ? 0.45 : 1)
                        }
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(tr("mob_ppt_slide_of", i + 1, deck.slides.count) + ", " + deck.slides[i].title)
                    .accessibilityAddTraits(i == deck.current ? .isSelected : [])
                    .accessibilityIdentifier("tab-slide-\(i)")
                }
            }
            .padding(12)
        }
        .frame(width: 210)
        .background(Theme.grouped)
        .overlay(alignment: .trailing) { Rectangle().fill(Theme.line).frame(width: 0.5) }
    }

    /// TabPpt's insert dock under the slide: text box, shape, picture, table, more inserts, layout, new slide.
    private var wideDock: some View {
        PptDock(maxWidth: 620, itemWidth: 92, items: [
            PptDockItem(symbol: "textBox", title: tr("mob_text"), label: tr("mob_ppt_text_box"), identifier: "tab-text") {
                deck.insert("text", extra: ["text": tr("mob_ppt_new_text")])
            },
            PptDockItem(symbol: "shapes", title: tr("mob_ppt_shape"), identifier: "tab-shape") { deck.insert("rectangle") },
            PptDockItem(symbol: "picture", title: tr("slides_picture"), label: tr("markup_insert_image"), identifier: "tab-picture") { picking = true },
            PptDockItem(symbol: "table", title: tr("ppt_dock_table"), label: tr("markup_insert_table"), identifier: "tab-table") {
                deck.insert("table", extra: ["rows": 3, "columns": 3])
            },
            PptDockItem(symbol: "plus", title: tr("markup_insert"), identifier: "tab-insert") { sheet = .insert },
            PptDockItem(symbol: "slides", title: tr("mob_ppt_layout"), identifier: "tab-layout") { sheet = .layout },
            PptDockItem(symbol: "slideAdd", title: tr("mob_ppt_slide"), label: tr("mob_ppt_add_slide"), identifier: "tab-add-slide") { deck.addSlide() },
        ])
    }

    /// Speaker notes under the slide; tapping them opens the notes editor.
    private var notesPanel: some View {
        let notes = deck.slides.indices.contains(deck.current) ? deck.slides[deck.current].notes : ""
        return Button { sheet = .notes } label: {
            Text(notes.isEmpty ? tr("mob_ppt_notes") : notes)
                .font(.callout).foregroundStyle(notes.isEmpty ? Theme.dim : Theme.sub)
                .frame(maxWidth: .infinity, alignment: .topLeading)
                .padding(16)
                .frame(height: 120, alignment: .topLeading)
                .background(Theme.background)
                .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 1) }
        }
        .buttonStyle(.plain)
        .disabled(!deck.canEdit)
        .accessibilityLabel(tr("mob_ppt_notes"))
        .accessibilityValue(notes)
        .accessibilityIdentifier("ppt-notes-panel")
    }

    @ViewBuilder
    private var slideControls: some View {
        if deck.slides.indices.contains(deck.current) {
            let info = deck.slides[deck.current]
            Text(tr("mob_ppt_slide_of", deck.current + 1, deck.slides.count)).font(.headline)
            KitSwitch(title: tr("mob_ppt_hide_slide"), isOn: Binding(get: { info.hidden }, set: { deck.setHidden(deck.current, $0) }),
                      identifier: "tab-slide-hidden")
            KitLabel(text: tr("mob_ppt_layout"))
            ForEach(presentationLayouts(), id: \.self) { layout in
                KitSheetRow(symbol: "slides", title: tr("mob_ppt_layout_" + layout.replacingOccurrences(of: "-", with: "_")),
                            identifier: "tab-layout-\(layout)") { deck.setLayout(layout) }
            }
        }
    }

    // MARK: Phone

    private var phoneScreen: some View {
        Group {
            if deck.editing { editor } else { overview }
        }
        .background(Theme.desk)
        .kitAppBar(file.stem, subtitle: subtitle, nav: deck.editing ? .done : .back,
                   navIdentifier: deck.editing ? "ppt-done" : "editor-back",
                   // The word Edit is wider than an icon button: the title gives up that room.
                   trailingCount: 4, titleValue: file.name, onNav: {
            if deck.editing {
                deck.editing = false
                deck.selected = nil
                Task { await deck.flush() }
            } else {
                Task { if await deck.flush() { model.requestClose(file) } }
            }
        }) {
            if deck.editing {
                IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo") { deck.history(undo: true) }
                    .disabled(!deck.canUndo).opacity(deck.canUndo ? 1 : 0.4)
                IconButton(symbol: "redo", label: tr("editor_redo"), identifier: "redo") { deck.history(undo: false) }
                    .disabled(!deck.canRedo).opacity(deck.canRedo ? 1 : 0.4)
            } else {
                IconButton(symbol: "play", label: tr("mob_ppt_play"), identifier: "ppt-play") { showing = true }
                    .disabled(deck.slides.isEmpty)
                if deck.canEdit {
                    // Apple's Edit: the word in the accent in the navigation bar (it was a floating button).
                    Button { deck.editing = true } label: {
                        Text(tr("ppt_edit_button")).font(.body).foregroundStyle(Theme.accentText).lineLimit(1)
                            .padding(.horizontal, 6).frame(minWidth: Theme.touch, minHeight: Theme.touch).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("ppt-edit")
                }
            }
            MoreMenu(file: file, flush: { await deck.flush() }) {
                Button { reordering = true } label: { Label(tr("mob_ppt_slides"), suite: "slides") }
                    .disabled(!deck.canEdit).accessibilityIdentifier("ppt-reorder")
            }
        }
    }

    private var subtitle: String {
        if deck.editing { return tr("mob_ppt_slide_of", deck.current + 1, deck.slides.count) }
        let status = model.statusLine(file, short: true)
        return status.isEmpty ? tr("mob_ppt_slides_n", deck.slides.count) : status
    }

    // MARK: PptOverview

    private var overview: some View {
        ScrollView {
                VStack(alignment: .leading, spacing: 12) {
                    if let failure = deck.failure { KitBanner(text: failure) }
                    slideCard(deck.current, width: 358).padding(.horizontal, 16).padding(.top, 12)
                        .onTapGesture { showing = true }
                    let info = deck.slides.indices.contains(deck.current) ? deck.slides[deck.current] : nil
                    Text(tr("mob_ppt_slide_of", deck.current + 1, deck.slides.count) + (info?.notes.isEmpty == false ? " · " + tr("mob_ppt_has_notes") : ""))
                        .font(.subheadline).foregroundStyle(Theme.sub).padding(.horizontal, 16)
                        .accessibilityIdentifier("ppt-caption")
                    LazyVGrid(columns: [GridItem(.flexible(), spacing: 14), GridItem(.flexible(), spacing: 14)], spacing: 14) {
                        ForEach(deck.slides.indices, id: \.self) { i in
                            Button { deck.select(slide: i) } label: {
                                HStack(alignment: .top, spacing: 6) {
                                    Text("\(i + 1)").font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                                    slideCard(i, width: 160).opacity(deck.slides[i].hidden ? 0.45 : 1)
                                        .overlay(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous).stroke(i == deck.current ? Theme.accent : .clear, lineWidth: 2))
                                }
                            }
                            .buttonStyle(.plain)
                            .accessibilityLabel(tr("mob_ppt_slide_of", i + 1, deck.slides.count) + ", " + deck.slides[i].title)
                            .accessibilityAddTraits(i == deck.current ? .isSelected : [])
                            .accessibilityIdentifier("ppt-slide-\(i)")
                        }
                    }
                    .padding(.horizontal, 16)
                    .padding(.bottom, 24)
                }
        }
    }

    private func slideCard(_ index: Int, width: CGFloat) -> some View {
        let _ = deck.revision
        return Group {
            if let image = deck.image(index, width: width * 2) {
                Image(uiImage: image).resizable().scaledToFit()
            } else {
                Color.white.aspectRatio(deck.space.width / max(deck.space.height, 1), contentMode: .fit)
            }
        }
        .background(Color.white)
        .clipShape(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.10), radius: 3, y: 1)
    }

    // MARK: PptEdit

    private var editor: some View {
        // The slide, the slide strip, then the floating dock (five labelled tools; shapes, pictures, tables and
        // charts are in Insert).
        VStack(spacing: 0) {
            canvas
            strip
            PptDock(items: [
                PptDockItem(symbol: "textFormat", title: tr("mob_format"), identifier: "format-sheet") { sheet = .format },
                PptDockItem(symbol: "plus", title: tr("markup_insert"), identifier: "ppt-tool-insert") { sheet = .insert },
                PptDockItem(symbol: "textBox", title: tr("mob_text"), label: tr("mob_ppt_text_box"), identifier: "ppt-tool-text") {
                    deck.insert("text", extra: ["text": tr("mob_ppt_new_text")])
                },
                PptDockItem(symbol: "slides", title: tr("mob_ppt_layout"), identifier: "ppt-tool-layout") { sheet = .layout },
                PptDockItem(symbol: "notes", title: tr("mob_ppt_notes"), identifier: "ppt-tool-notes") { sheet = .notes },
            ])
        }
    }

    /// The slide with its objects: tap to select, drag the selected one, its context bar under it.
    private var canvas: some View {
            GeometryReader { geometry in
                let fit = AVMakeRectFit(aspect: deck.space, in: CGRect(origin: .zero, size: geometry.size).insetBy(dx: 12, dy: 24))
                ZStack(alignment: .topLeading) {
                    Color.clear
                    slideCard(deck.current, width: fit.width)
                        .frame(width: fit.width, height: fit.height)
                        .offset(x: fit.minX, y: fit.minY)
                    // One tap layer over the canvas picks the topmost object under the finger.
                    Color.clear.contentShape(Rectangle())
                        .onTapGesture { location in tap(at: location, fit: fit) }
                    ForEach(Array(deck.objects.enumerated()), id: \.element.id) { i, object in
                        objectTarget(object, index: i, fit: fit)
                    }
                    // An empty slide (a new deck's first slide): its title is typed in, as the slide's title.
                    if deck.objects.isEmpty {
                        Button { deck.selected = nil; sheet = .text } label: {
                            Label(tr("mob_ppt_add_title"), suite: "textBox")
                                .font(.body.weight(.semibold))
                                .padding(.horizontal, 18).frame(minHeight: 48)
                                .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                        }
                        .buttonStyle(.plain)
                        .position(x: fit.midX, y: fit.midY)
                        .accessibilityIdentifier("ppt-add-title")
                    }
                    if let object = deck.selectedObject {
                        let rect = viewRect(object.frame, fit: fit)
                        KitContextBar(items: contextItems(object))
                            .fixedSize()
                            .position(x: geometry.size.width / 2, y: min(geometry.size.height - 30, rect.maxY + 36))
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("ppt-context")
                    }
                }
            }
    }

    private func viewRect(_ frame: CGRect, fit: CGRect) -> CGRect {
        let scale = fit.width / max(deck.space.width, 1)
        return CGRect(x: fit.minX + frame.minX * scale, y: fit.minY + frame.minY * scale, width: frame.width * scale, height: frame.height * scale)
    }

    /// The topmost object under a tap (objects are listed back to front); a tap on nothing clears the selection.
    private func tap(at location: CGPoint, fit: CGRect) {
        deck.selected = deck.objects.last { viewRect($0.frame, fit: fit).insetBy(dx: -6, dy: -6).contains(location) }?.id
    }

    /// Each object: an accessibility element and, when selected, its outline and handles; dragging moves it.
    private func objectTarget(_ object: PptObject, index: Int, fit: CGRect) -> some View {
        let rect = viewRect(object.frame, fit: fit)
        let on = deck.selected == object.id
        return PptObjectFrame(on: on, rect: rect) { delta in
            let scale = deck.space.width / max(fit.width, 1)
            deck.move(object.id, by: CGSize(width: delta.width * scale, height: delta.height * scale))
        } tap: {
            deck.selected = object.id
        }
        // Only the selected object takes touches (to be dragged); the others are reached through the tap layer.
        .allowsHitTesting(on)
        .accessibilityLabel(object.text.isEmpty ? object.kind : object.text)
        .accessibilityAddTraits(on ? [.isButton, .isSelected] : .isButton)
        .accessibilityAction { deck.selected = object.id }
        .accessibilityIdentifier("ppt-object-\(index)")
    }

    private func contextItems(_ object: PptObject) -> [(title: String, identifier: String, action: () -> Void)] {
        var items: [(title: String, identifier: String, action: () -> Void)] = []
        if object.canEditText { items.append((tr("mob_text"), "ppt-ctx-text", { sheet = .text })) }
        items.append((tr("mob_ppt_duplicate"), "ppt-ctx-duplicate", { deck.duplicate(object.id) }))
        items.append((tr("mob_ppt_front"), "ppt-ctx-front", { deck.toFront(object.id) }))
        items.append((tr("mob_delete"), "ppt-ctx-delete", { deck.delete(object.id) }))
        return items
    }

    /// The slide strip under the tools: thumbnails, and "+" for a new slide after the current one.
    private var strip: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 10) {
                    ForEach(deck.slides.indices, id: \.self) { i in
                        Button { deck.select(slide: i) } label: {
                            slideCard(i, width: 72).frame(width: 72)
                                .overlay(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous).stroke(i == deck.current ? Theme.accent : Theme.line, lineWidth: i == deck.current ? 2 : 1))
                                .opacity(deck.slides[i].hidden ? 0.45 : 1)
                        }
                        .buttonStyle(.plain)
                        .frame(minHeight: 44)
                        .id(i)
                        .accessibilityLabel(tr("mob_ppt_slide_of", i + 1, deck.slides.count))
                        .accessibilityAddTraits(i == deck.current ? .isSelected : [])
                        .accessibilityIdentifier("ppt-strip-\(i)")
                        .onLongPressGesture { deck.select(slide: i); reordering = true }
                    }
                    IconButton(symbol: "slideAdd", label: tr("mob_ppt_add_slide"), identifier: "ppt-strip-add") { deck.addSlide() }
                }
                .padding(.horizontal, 12).padding(.vertical, 8)
            }
            .background(.bar)
            .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
            .onChange(of: deck.current) { _, i in withAnimation { proxy.scrollTo(i, anchor: .center) } }
        }
    }
}

/// The rectangle of an aspect ratio fitted in a rectangle (AVMakeRect without AVFoundation).
func AVMakeRectFit(aspect: CGSize, in rect: CGRect) -> CGRect {
    guard aspect.width > 0, aspect.height > 0 else { return rect }
    let scale = min(rect.width / aspect.width, rect.height / aspect.height)
    let size = CGSize(width: aspect.width * scale, height: aspect.height * scale)
    return CGRect(x: rect.midX - size.width / 2, y: rect.midY - size.height / 2, width: size.width, height: size.height)
}

/// An object's hit area on the canvas: selected, it shows the accent outline and corner handles and can be dragged.
private struct PptObjectFrame: View {
    let on: Bool
    let rect: CGRect
    let moved: (CGSize) -> Void
    let tap: () -> Void
    @State private var drag: CGSize = .zero

    var body: some View {
        ZStack {
            Rectangle().fill(Color.white.opacity(0.001))
            if on {
                Rectangle().stroke(Theme.accent, lineWidth: 1.5)
                ForEach(0..<4, id: \.self) { corner in
                    Circle().fill(Color.white).overlay(Circle().stroke(Theme.accent, lineWidth: 1.5)).frame(width: 12, height: 12)
                        .position(x: corner % 2 == 0 ? 0 : max(rect.width, 1), y: corner < 2 ? 0 : max(rect.height, 1))
                }
            }
        }
        .frame(width: max(rect.width, 24), height: max(rect.height, 24))
        .offset(drag)
        .position(x: rect.midX, y: rect.midY)
        .onTapGesture(perform: tap)
        .gesture(on ? DragGesture(minimumDistance: 4)
            .onChanged { drag = $0.translation }
            .onEnded { value in
                drag = .zero
                moved(value.translation)
            } : nil)
        .accessibilityElement()
    }
}

// MARK: - Sheets

/// PptText: the selected text box's text (paragraphs on separate lines).
private struct PptTextSheet: View {
    let deck: PptController
    let close: () -> Void
    @State private var text = ""
    @FocusState private var focused: Bool

    var body: some View {
        KitSheet(title: tr("mob_text"), primary: tr("markup_apply"), primaryIdentifier: "ppt-text-apply", closeIdentifier: "ppt-text-close",
                 close: close, action: {
            if let id = deck.selected { deck.setText(id, text) } else { _ = deck.apply(["command": "edit_slide", "title": text]) }
            close()
        }) {
            TextEditor(text: $text)
                .font(.body)
                .frame(minHeight: 160)
                .scrollContentBackground(.hidden)
                .padding(8)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .focused($focused)
                .accessibilityIdentifier("ppt-text-field")
        }
        // The keyboard comes up with the caret after the text.
        .onAppear {
            text = deck.selectedObject?.text ?? ""
            focused = true
        }
    }
}

/// PptInsert: text box, shapes, table, chart and picture, placed in the middle of the slide.
private struct PptInsertSheet: View {
    let deck: PptController
    let picture: () -> Void
    let close: () -> Void
    @State private var chartType = "Column"

    var body: some View {
        KitSheet(title: tr("markup_insert"), closeIdentifier: "ppt-insert-close", close: close) {
            KitSheetRow(symbol: "textBox", title: tr("mob_ppt_text_box"), identifier: "ppt-insert-text") {
                deck.insert("text", extra: ["text": tr("mob_ppt_new_text")]); close()
            }
            KitSheetRow(symbol: "rectangle", title: tr("mob_ppt_rectangle"), identifier: "ppt-insert-rectangle") { deck.insert("rectangle"); close() }
            KitSheetRow(symbol: "ellipse", title: tr("mob_ppt_ellipse"), identifier: "ppt-insert-ellipse") { deck.insert("ellipse"); close() }
            KitSheetRow(symbol: "line", title: tr("mob_ppt_line"), identifier: "ppt-insert-line") { deck.insert("line"); close() }
            KitSheetRow(symbol: "star", title: tr("mob_ppt_star"), identifier: "ppt-insert-star") {
                deck.insert("shape", extra: ["preset": "star5"]); close()
            }
            KitSheetRow(symbol: "table", title: tr("markup_insert_table"), identifier: "ppt-insert-table") {
                deck.insert("table", extra: ["rows": 3, "columns": 3]); close()
            }
            KitSheetRow(symbol: "picture", title: tr("markup_insert_image"), identifier: "ppt-insert-picture", action: picture)
            KitLabel(text: tr("mob_chart"))
            KitChoices(items: presentationChartTypes().prefix(6).map { ($0, $0) }, selection: $chartType, identifier: "ppt-chart-type")
            KitSheetRow(symbol: "chart", title: tr("mob_ppt_insert_chart"), identifier: "ppt-insert-chart") {
                deck.insert("chart", extra: ["chartType": chartType]); close()
            }
        }
    }
}

/// PptFormat: the selected object's text (B/I/U, size, colour, alignment) and fill.
private struct PptFormatSheet: View {
    let deck: PptController
    let close: () -> Void

    var body: some View {
        KitSheet(title: tr("mob_format"), closeIdentifier: "ppt-format-close", close: close) {
            textControls
            fillControls
        }
    }

    /// TabPpt inspector "Text" (and the phone sheet's top part).
    @ViewBuilder
    var textControls: some View {
        if let object = deck.selectedObject {
                if object.canEditText {
                    HStack(spacing: 0) {
                        toggle("bold", tr("text_bold"), "ppt-format-bold", object.bold) { deck.format(object.id, ["bold": !object.bold]) }
                        toggle("italic", tr("text_italic"), "ppt-format-italic", object.italic) { deck.format(object.id, ["italic": !object.italic]) }
                        toggle("underline", tr("text_underline"), "ppt-format-underline", object.underline) {
                            deck.format(object.id, ["underline": !object.underline])
                        }
                    }
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
                    HStack {
                        IconButton(symbol: "minus", label: tr("mob_smaller"), identifier: "ppt-size-down") {
                            deck.format(object.id, ["points": max(6, object.points - 2)])
                        }
                        Text(DocFormatSheet.sizeText(object.points)).font(.body.monospacedDigit()).frame(minWidth: 40)
                            .accessibilityIdentifier("ppt-format-size")
                        IconButton(symbol: "plus", label: tr("mob_larger"), identifier: "ppt-size-up") {
                            deck.format(object.id, ["points": min(200, object.points + 2)])
                        }
                        Spacer()
                    }
                    HStack(spacing: 0) {
                        toggle("alignLeft", tr("fmt_align_left"), "ppt-align-left", false) { deck.format(object.id, ["align": "left"]) }
                        toggle("alignCenter", tr("fmt_align_center"), "ppt-align-center", false) { deck.format(object.id, ["align": "center"]) }
                        toggle("alignRight", tr("fmt_align_right"), "ppt-align-right", false) { deck.format(object.id, ["align": "right"]) }
                    }
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
                    KitLabel(text: tr("fmt_text_color"))
                    SwatchRow(colors: SwatchRow.text, selected: nil, identifier: "ppt-text-color") { deck.format(object.id, ["color": $0 ?? "#000000"]) }
                } else {
                    Text(tr("mob_ppt_no_text")).font(.footnote).foregroundStyle(Theme.sub)
                }
        } else {
            Text(tr("mob_ppt_select_object")).font(.footnote).foregroundStyle(Theme.sub)
        }
    }

    /// TabPpt inspector "Fill" (and the phone sheet's bottom part).
    @ViewBuilder
    var fillControls: some View {
        if let object = deck.selectedObject {
                KitLabel(text: tr("mob_ppt_fill"))
                SwatchRow(colors: SwatchRow.highlight, selected: nil, identifier: "ppt-fill") { color in
                    if let color { deck.fill(object.id, color) }
                }
        } else {
            Text(tr("mob_ppt_select_object")).font(.footnote).foregroundStyle(Theme.sub)
        }
    }

    private func toggle(_ symbol: String, _ label: String, _ id: String, _ on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            KitIcon(name: symbol, side: 22).frame(maxWidth: .infinity, minHeight: 48)
                .background(on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous)).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(on ? Theme.onText : Theme.text)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier(id)
    }
}

/// The current slide's layout and the deck's theme.
private struct PptLayoutSheet: View {
    let deck: PptController
    let close: () -> Void

    var body: some View {
        KitSheet(title: tr("mob_ppt_layout"), closeIdentifier: "ppt-layout-close", close: close) {
            ForEach(presentationLayouts(), id: \.self) { layout in
                KitSheetRow(symbol: "slides", title: tr("mob_ppt_layout_" + layout.replacingOccurrences(of: "-", with: "_")),
                            identifier: "ppt-layout-\(layout)") { deck.setLayout(layout); close() }
            }
        }
    }
}

/// The current slide's speaker notes.
private struct PptNotesSheet: View {
    let deck: PptController
    let close: () -> Void
    @State private var notes = ""

    private var info: PptSlideInfo? { deck.slides.indices.contains(deck.current) ? deck.slides[deck.current] : nil }

    var body: some View {
        KitSheet(title: tr("mob_ppt_notes"), primary: tr("markup_apply"), primaryIdentifier: "ppt-notes-apply",
                 primaryEnabled: info?.canEditNotes ?? false, closeIdentifier: "ppt-notes-close", close: close,
                 action: { deck.setNotes(notes); close() }) {
            if info?.canEditNotes == false { KitBanner(text: tr("mob_ppt_notes_locked")) }
            TextEditor(text: $notes)
                .font(.body).frame(minHeight: 180).scrollContentBackground(.hidden).padding(8)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityIdentifier("ppt-notes-field")
        }
        .onAppear { notes = info?.notes ?? "" }
    }
}

// MARK: - PptReorder

/// The slides as a grid: select one, then move it, duplicate, hide or delete it (with confirmation); add a slide
/// with a layout.
private struct PptReorderScreen: View {
    let deck: PptController
    let close: () -> Void
    @State private var confirmDelete = false

    var body: some View {
        NavigationStack {
            ScrollView {
                LazyVGrid(columns: [GridItem(.flexible(), spacing: 14), GridItem(.flexible(), spacing: 14)], spacing: 14) {
                    ForEach(deck.slides.indices, id: \.self) { i in
                        Button { deck.select(slide: i) } label: {
                            VStack(spacing: 4) {
                                let _ = deck.revision
                                Group {
                                    if let image = deck.image(i, width: 320) { Image(uiImage: image).resizable().scaledToFit() } else { Color.white.frame(height: 90) }
                                }
                                .opacity(deck.slides[i].hidden ? 0.45 : 1)
                                .overlay(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous).stroke(i == deck.current ? Theme.accent : Theme.line, lineWidth: i == deck.current ? 3 : 1))
                                .overlay(alignment: .topTrailing) {
                                    if deck.slides[i].hidden { KitIcon(name: "eyeOff", side: 18).padding(4).foregroundStyle(Theme.sub) }
                                }
                                Text("\(i + 1)").font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                            }
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(tr("mob_ppt_slide_of", i + 1, deck.slides.count) + (deck.slides[i].hidden ? ", " + tr("mob_ppt_hidden") : ""))
                        .accessibilityAddTraits(i == deck.current ? .isSelected : [])
                        .accessibilityIdentifier("ppt-reorder-\(i)")
                    }
                }
                .padding(16)
            }
            .background(Theme.desk)
            .safeAreaInset(edge: .bottom, spacing: 0) { actions }
            .kitAppBar(tr("mob_ppt_slides"), nav: .close, navIdentifier: "ppt-reorder-close", onNav: close) {
                Menu {
                    ForEach(presentationLayouts(), id: \.self) { layout in
                        Button(tr("mob_ppt_layout_" + layout.replacingOccurrences(of: "-", with: "_"))) { deck.addSlide(layout: layout) }
                            .accessibilityIdentifier("ppt-add-\(layout)")
                    }
                } label: { KitIcon(name: "slideAdd").frame(width: 44, height: 44) }
                .accessibilityLabel(tr("mob_ppt_add_slide"))
                .accessibilityIdentifier("ppt-reorder-add")
            }
        }
        .confirmationDialog(tr("mob_ppt_delete_slide"), isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(tr("mob_delete"), role: .destructive) { deck.deleteSlide(deck.current) }.accessibilityIdentifier("ppt-reorder-delete-confirm")
        }
    }

    private var actions: some View {
        let i = deck.current
        let info = deck.slides.indices.contains(i) ? deck.slides[i] : nil
        return KitActionBar(items: [
            KitAction(symbol: "moveUp", label: tr("mob_move_earlier"), identifier: "ppt-reorder-earlier", enabled: i > 0) { deck.moveSlide(i, to: i - 1) },
            KitAction(symbol: "moveDown", label: tr("mob_move_later"), identifier: "ppt-reorder-later", enabled: i < deck.slides.count - 1) {
                deck.moveSlide(i, to: i + 1)
            },
            KitAction(symbol: "duplicate", label: tr("mob_ppt_duplicate"), identifier: "ppt-reorder-duplicate", enabled: info?.canDuplicate ?? false) {
                deck.duplicateSlide(i)
            },
            KitAction(symbol: info?.hidden == true ? "eye" : "eyeOff", label: info?.hidden == true ? tr("mob_ppt_show_slide") : tr("mob_ppt_hide_slide"),
                      identifier: "ppt-reorder-hide", enabled: info?.canHide ?? false) { deck.setHidden(i, !(info?.hidden ?? false)) },
            KitAction(symbol: "trash", label: tr("mob_delete"), identifier: "ppt-reorder-delete", kind: .danger, enabled: info?.canDelete ?? false) {
                confirmDelete = true
            },
        ])
    }
}

// MARK: - PptShow / PptPresenter

/// The slide show: landscape, black, the slide filling the screen; tap the right half for the next slide and the
/// left half for the previous one; hidden slides are skipped. Presenter view (on this screen; an external display
/// shows the system mirror) adds the notes, a timer and Back/Next.
private struct PptShowScreen: View {
    let deck: PptController
    let start: Int
    let close: () -> Void
    @State private var index = 0
    @State private var presenter = false
    @State private var started = Date()

    private var shown: [Int] { deck.slides.indices.filter { !deck.slides[$0].hidden } }

    var body: some View {
        GeometryReader { geometry in
            ZStack {
                Color.black.ignoresSafeArea()
                if presenter { presenterView } else {
                    slide(width: geometry.size.width)
                        .contentShape(Rectangle())
                        .onTapGesture { location in step(location.x > geometry.size.width / 2 ? 1 : -1) }
                }
                VStack {
                    // White glyphs on dark translucent circles: readable over a dark or a white slide.
                    HStack {
                        showButton("close", tr("close"), "ppt-show-close", action: close)
                        Spacer()
                        showButton("notes", tr("mob_ppt_presenter"), "ppt-show-presenter", on: presenter) { presenter.toggle() }
                    }
                    .padding(8)
                    Spacer()
                }
            }
        }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ppt-show")
        .accessibilityValue(tr("mob_ppt_slide_of", (shown.firstIndex(of: index) ?? 0) + 1, shown.count))
        .onAppear {
            index = shown.contains(start) ? start : (shown.first ?? 0)
            started = Date()
            rotate(.landscapeRight)
        }
        .onDisappear { rotate(.portrait) }
        .statusBarHidden()
    }

    private func showButton(_ symbol: String, _ label: String, _ id: String, on: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            KitIcon(name: symbol, side: 18).foregroundStyle(on ? Theme.onFab : .white)
                .frame(width: 36, height: 36)
                .background(on ? AnyShapeStyle(Theme.accent) : AnyShapeStyle(Color.black.opacity(0.45)), in: Circle())
                .frame(width: Theme.touch, height: Theme.touch).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier(id)
    }

    private func slide(width: CGFloat) -> some View {
        let _ = deck.revision
        return Group {
            if let image = deck.image(index, width: min(width, 1400) * 2) { Image(uiImage: image).resizable().scaledToFit() }
        }
        .accessibilityIdentifier("ppt-show-slide")
    }

    private var presenterView: some View {
        VStack(spacing: 12) {
            HStack(alignment: .top, spacing: 16) {
                slide(width: 420).frame(maxWidth: 420)
                ScrollView {
                    Text(deck.slides.indices.contains(index) ? deck.slides[index].notes : "")
                        .font(.title3).foregroundStyle(.white).frame(maxWidth: .infinity, alignment: .leading)
                        .accessibilityIdentifier("ppt-presenter-notes")
                }
            }
            HStack {
                TimelineView(.periodic(from: started, by: 1)) { context in
                    let seconds = Int(context.date.timeIntervalSince(started))
                    Text(String(format: "%d:%02d", seconds / 60, seconds % 60)).font(.title2.weight(.semibold).monospacedDigit())
                        .foregroundStyle(.white).accessibilityIdentifier("ppt-presenter-timer")
                }
                Spacer()
                Button(tr("mob_ppt_back")) { step(-1) }.buttonStyle(.bordered).buttonBorderShape(.roundedRectangle(radius: Theme.buttonRadius))
                    .controlSize(.large).tint(.white).accessibilityIdentifier("ppt-presenter-back")
                Button(tr("mob_ppt_next")) { step(1) }.buttonStyle(.borderedProminent).buttonBorderShape(.roundedRectangle(radius: Theme.primaryRadius))
                    .controlSize(.large).tint(Theme.accent).accessibilityIdentifier("ppt-presenter-next")
            }
        }
        .padding(.horizontal, 24).padding(.top, 56).padding(.bottom, 16)
    }

    private func step(_ delta: Int) {
        guard let at = shown.firstIndex(of: index) else { return }
        let next = at + delta
        if shown.indices.contains(next) { index = shown[next] }
    }

    /// Turns the show to landscape (and back to portrait when it closes), as the canvas's PptShow.
    /// Turns the screen for the show (landscape) and back (portrait). While the full-screen cover is still being
    /// presented, UIKit allows portrait only, so a refused request is tried again shortly after.
    private func rotate(_ orientation: UIInterfaceOrientationMask, attempt: Int = 0) {
        let scenes = UIApplication.shared.connectedScenes.compactMap { $0 as? UIWindowScene }
        guard let scene = scenes.first(where: { $0.activationState == .foregroundActive }) ?? scenes.first else { return }
        Task { @MainActor in
            try? await Task.sleep(for: .milliseconds(attempt == 0 ? 150 : 300))
            for window in scene.windows {
                var controller = window.rootViewController
                while let current = controller {
                    current.setNeedsUpdateOfSupportedInterfaceOrientations()
                    controller = current.presentedViewController
                }
            }
            scene.requestGeometryUpdate(.iOS(interfaceOrientations: orientation)) { _ in
                if attempt < 8 { Task { @MainActor in rotate(orientation, attempt: attempt + 1) } }
            }
        }
    }
}

// MARK: - Dock

/// One tool of the PPT dock: a short visible name, the full name for VoiceOver.
struct PptDockItem: Identifiable {
    let symbol: String
    let title: String
    var label: String? = nil
    let identifier: String
    let action: () -> Void
    var id: String { identifier }
}

/// The floating dock of the slide editor (Apple system, as `KitActionBar` and the Mac's insert dock): material,
/// radius 16, icons over short names, centred. The iPad's holds more tools, so its width and items are wider.
struct PptDock: View {
    var maxWidth: CGFloat = 460
    var itemWidth: CGFloat = 76
    let items: [PptDockItem]

    var body: some View {
        HStack(alignment: .top, spacing: 2) {
            ForEach(items) { item in
                Button(action: item.action) {
                    VStack(spacing: 3) {
                        KitIcon(name: item.symbol, side: 22)
                        Text(item.title).font(.caption2.weight(.medium)).lineLimit(1).minimumScaleFactor(0.7)
                    }
                    .frame(maxWidth: itemWidth, minHeight: 50)
                    .frame(maxWidth: .infinity)
                    .foregroundStyle(Theme.text)
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(item.label ?? item.title)
                .accessibilityIdentifier(item.identifier)
            }
        }
        .padding(6)
        .frame(maxWidth: maxWidth)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.12), radius: 10, y: 3)
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("ppt-dock")
    }
}
