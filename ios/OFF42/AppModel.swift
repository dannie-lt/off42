import Observation
import SwiftUI
import UniformTypeIdentifiers

/// Bytes waiting for the user to pick a destination in the system save dialog.
struct PendingExport: Identifiable {
    let id = UUID()
    let name: String
    let bytes: Data
    let source: OpenedFile?
    /// Save As in another editable document format: the open `source` becomes the saved file.
    var reopen = false
    var ext: String { (name as NSString).pathExtension.lowercased() }
}

/// A document conversion that would drop package parts, waiting for the user's consent.
struct ConversionQuestion: Identifiable {
    let id = UUID()
    let fileID: Int
    let format: String
    let message: String
    var name: String? = nil
    var folder: URL? = nil
}

/// Save As found a file of the chosen name in the folder: the user picks Replace or Keep both.
struct SaveConflict: Identifiable {
    let id = UUID()
    let name: String
    let folder: URL
    let bytes: Data
    let source: OpenedFile?
    let reopen: Bool
}

struct Notice: Identifiable, Equatable {
    let id = UUID()
    let text: String
    let isError: Bool
}

/// A file or link handed to one of the communication and productivity sections.
struct SuiteIncoming: Equatable {
    let id: Int
    let section: AppSection
    let url: URL
}

/// The app's state: open files, navigation, pending saves and messages. Engine work runs off the main thread;
/// everything here is changed on the main actor. Open files live only in memory for the session.
@MainActor
@Observable
final class AppModel {
    let labelSheet = LabelSheetDraft()
    let productName: String
    let sections: [AppSection]
    var section: AppSection?
    var files: [OpenedFile] = []
    var selectedFile: [AppSection: Int] = [:]
    var selectedTool: [AppSection: Tool] = [:]
    var columnVisibility: NavigationSplitViewVisibility = .all
    var compactColumn: NavigationSplitViewColumn = .sidebar
    var busy = 0
    var notice: Notice?
    var question: ConversionQuestion?
    var pendingExport: PendingExport?
    var saveConflict: SaveConflict?
    private var exportInFlight: PendingExport?
    private var savedBytes: [Int: Data] = [:]
    var closing: OpenedFile?
    var importing: AppSection?
    /// IMG42's video player, full screen over the browser (videos are played from where they live, not loaded).
    var video: VideoOpen?
    /// A file or link for EML42, COM42, CAL42 or NOT42 ("Open in", a webcal:// or com42:// link), waiting for that
    /// section's screen to take it (`takeIncoming`).
    var suiteIncoming: SuiteIncoming?
    private var nextIncomingID = 0

    /// The open file's editor on top of the document browser (iPhone and iPad alike).
    var path: [Int] = []
    /// Recent files of this app, pinned first (the document browser).
    let recents: RecentStore
    /// Per file: its Undo history. Every engine edit is one step; the three-finger gesture and ⌘Z reach it through
    /// UndoHost, the top bar's buttons directly.
    private var undoManagers: [Int: UndoManager] = [:]
    /// Bumped whenever an Undo history changes, so the Undo and Redo buttons update.
    private(set) var historyRevision = 0
    /// Per file: whether it is saved where it lives.
    var saveStates: [Int: SaveState] = [:]
    private var autosaves: [Int: Task<Void, Never>] = [:]
    // Keep the live session through a navigation swipe. A failed save must return to that same draft.
    @ObservationIgnored private var editors: [Int: any PendingFileEditor] = [:]
    @ObservationIgnored private var closingIDs = Set<Int>()

    func editor<T: PendingFileEditor>(for id: Int, make: @autoclosure () -> T) -> T {
        if let editor = editors[id] as? T { return editor }
        let editor = make()
        if files.contains(where: { $0.id == id }) { editors[id] = editor }
        return editor
    }

    private var writing: [Int: Task<Void, Never>] = [:]
    private var indexing: [String: Task<Void, Never>] = [:]
    /// How long after a change the file is written back.
    static let autosaveDelay: Duration = .milliseconds(700)

    /// Back from the editor: an edited file that is saved in place is written and closed; a file that cannot be
    /// saved where it lives asks first when it has changes.
    func requestClose(_ file: OpenedFile) {
        guard files.contains(where: { $0.id == file.id }) else { return }
        if let editor = editors[file.id], editor.hasPendingChanges {
            guard closingIDs.insert(file.id).inserted else { return }
            Task {
                let saved = await editor.flush()
                closingIDs.remove(file.id)
                guard files.contains(where: { $0.id == file.id }) else { return }
                if saved { requestClose(file) }
                else if path.isEmpty { path = [file.id] }
            }
            return
        }
        guard let file = synchronizedFile(file) else {
            if path.isEmpty { path = [file.id] }
            return
        }
        if writing[file.id] == nil, savedBytes[file.id] == file.bytes { close(file); return }
        if FileStore.savesInPlace(file) {
            Task {
                await saveNow(file.id)
                if editors[file.id]?.hasPendingChanges == true { requestClose(file); return }
                guard let open = files.first(where: { $0.id == file.id }) else { return }
                // A text view can receive another edit while Files finishes the coordinated write.
                guard let latest = synchronizedFile(open) else {
                    if path.isEmpty { path = [file.id] }
                    return
                }
                if savedBytes[file.id] == latest.bytes { close(latest) }
                else if case .failed = saveStates[file.id] { closing = latest }
                else { requestClose(latest) }
            }
        } else {
            closing = file
        }
    }

    func undoManager(for id: Int) -> UndoManager {
        if let manager = undoManagers[id] { return manager }
        let manager = UndoManager()
        manager.levelsOfUndo = 50
        undoManagers[id] = manager
        return manager
    }

    func canUndo(_ id: Int) -> Bool { _ = historyRevision; return undoManagers[id]?.canUndo ?? false }
    func canRedo(_ id: Int) -> Bool { _ = historyRevision; return undoManagers[id]?.canRedo ?? false }

    /// Puts a version of the file back (Undo or Redo of an engine edit) and registers the opposite step.
    private func restore(_ id: Int, to version: OpenedFile) {
        guard let i = files.firstIndex(where: { $0.id == id }) else { return }
        let current = files[i]
        files[i] = version
        undoManager(for: id).registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.restore(id, to: current) }
        }
        historyRevision += 1
        scheduleAutosave(id)
    }

    /// The status line under the file name: "Saved · iCloud Drive", "Edited", "Read only".
    /// The save state under the title; `short` (iPhone) leaves out where the file lives.
    func statusLine(_ file: OpenedFile, short: Bool = false) -> String {
        switch saveStates[file.id] ?? (FileStore.savesInPlace(file) ? .saved : .readOnly) {
        case .saved:
            guard let url = file.url else { return savedBytes[file.id] == file.bytes ? "" : tr("status_edited") }
            return short ? tr("status_saved") : tr("status_saved") + " · " + FileLocation.of(url).title
        case .edited, .saving: return tr("status_edited")
        case .readOnly: return savedBytes[file.id] == file.bytes || savedBytes[file.id] == nil ? tr("status_read_only") : tr("status_edited")
        case let .failed(message): return message
        }
    }

    /// Writes the file back where it lives shortly after the last change.
    func scheduleAutosave(_ id: Int) {
        guard let file = files.first(where: { $0.id == id }), FileStore.savesInPlace(file) else {
            if files.contains(where: { $0.id == id }) { saveStates[id] = .readOnly }
            return
        }
        saveStates[id] = .edited
        autosaves[id]?.cancel()
        autosaves[id] = Task { [weak self] in
            try? await Task.sleep(for: Self.autosaveDelay)
            guard !Task.isCancelled else { return }
            await self?.saveNow(id)
        }
    }

    /// Text and Markdown editors change their session, not the model: polled by the editor and on leaving it.
    func noteTextEdits(_ file: OpenedFile) {
        guard let current = synchronizedFile(file) else { return }
        if savedBytes[current.id] != current.bytes, saveStates[current.id] != .edited, saveStates[current.id] != .saving {
            scheduleAutosave(current.id)
        }
    }

    /// Writes the open file's current bytes over the file in place (when its format is saved in place).
    func saveNow(_ id: Int, write: @escaping @MainActor (Data, URL) async throws -> Void = { data, url in
        try await Engine.run { try FileStore.write(data, to: url) }
    }) async {
        autosaves[id]?.cancel()
        autosaves[id] = nil
        // Never let an older coordinated write finish after a newer one, including Undo to the saved bytes.
        while let active = writing[id] { await active.value }
        guard let source = files.first(where: { $0.id == id }),
              let file = synchronizedFile(source), let url = file.url, FileStore.savesInPlace(file) else { return }
        guard savedBytes[id] != file.bytes else { saveStates[id] = .saved; return }
        saveStates[id] = .saving
        let bytes = file.bytes
        let task = Task { @MainActor [self] in
            defer { writing[id] = nil }
            do {
                try await write(bytes, url)
                guard let open = files.first(where: { $0.id == id }) else { return }
                savedBytes[id] = bytes
                guard let current = synchronizedFile(open) else {
                    saveStates[id] = .failed(tr("file_unwritable"))
                    return
                }
                if current.bytes == bytes { saveStates[id] = .saved } else { scheduleAutosave(id) }
                index(file, at: url)
            } catch {
                guard files.contains(where: { $0.id == id }) else { return }
                saveStates[id] = .failed(tr("file_unwritable"))
                notify(tr("file_unwritable") + " " + error.localizedDescription, error: true)
            }
        }
        writing[id] = task
        await task.value
    }

    private func index(_ file: OpenedFile, at url: URL) {
        let path = url.resolvingSymlinksInPath().standardizedFileURL.path
        indexing.removeValue(forKey: path)?.cancel()
        let work: Task<String, Never>
        switch file.content {
        case .pdf?:
            let bytes = file.bytes
            work = Task.detached(priority: .utility) { FileStore.pdfSnippet(bytes) }
        case let .document(html, _)?:
            work = Task.detached(priority: .utility) { FileStore.plain(html) }
        default:
            recents.updateText(path: path, text: FileStore.searchText(file))
            return
        }
        indexing[path] = Task { [weak self] in
            let text = await withTaskCancellationHandler(operation: { await work.value }, onCancel: { work.cancel() })
            guard !Task.isCancelled else { return }
            self?.indexing[path] = nil
            self?.recents.updateText(path: path, text: text)
        }
    }

    /// Saves every open file (the app goes to the background).
    func saveAll() async {
        for file in files {
            if let editor = editors[file.id], editor.hasPendingChanges, !(await editor.flush()) { continue }
            await saveNow(file.id)
        }
    }

    /// Takes the current bytes of an edited text or markup file into the open file (before saving or closing).
    @discardableResult
    func syncText(_ file: OpenedFile) -> OpenedFile {
        synchronizedFile(file) ?? file
    }

    func synchronizedFile(_ file: OpenedFile) -> OpenedFile? {
        guard let i = files.firstIndex(where: { $0.id == file.id }) else { return file }
        let current = files[i]
        do {
            guard let bytes = try current.content?.editedBytes(), bytes != current.bytes else { return current }
            files[i] = current.with(bytes: bytes)
            return files[i]
        } catch {
            notify(error.engineMessage, error: true)
            return nil
        }
    }

    /// New: a blank file is created at once in the app's folder ("On iPhone") and opened for editing in place.
    func create(_ section: AppSection, in folder: URL? = nil) async {
        guard let creation = section.creation else { return }
        do {
            let bytes: Data
            switch section.fileKind {
            case .pdf?:
                // One blank page in the region's paper size (Letter in the US and Canada, A4 elsewhere).
                let letter = ["US", "CA"].contains(Locale.current.region?.identifier ?? "")
                bytes = try await Engine.run { try pdfBlank(pages: 1, size: letter ? "Letter" : "A4") }
            case .image?:
                bytes = try await Engine.run { try imageBlank(width: 1600, height: 1200, background: "") }
            case let kind?:
                bytes = try await Engine.run { try officeBlank(kind: kind) }
            case nil:
                return
            }
            await create(bytes: bytes, stem: tr(creation.name), ext: creation.ext, in: folder)
        } catch { notify(error.engineMessage, error: true) }
    }

    /// Writes new bytes into the app's folder under a free name and opens that file in place.
    func create(bytes: Data, stem: String, ext: String, in folder: URL? = nil) async {
        let url = FileStore.uniqueURL(in: testCreateDirectory ?? folder ?? FileStore.documents, stem: stem, ext: ext)
        do {
            try await Engine.run { try bytes.write(to: url, options: .withoutOverwriting) }
            await open(url: url)
        } catch {
            notify(tr("file_unwritable") + " " + error.localizedDescription, error: true)
        }
    }

    /// Use the supplied document preview when it came from the same save. The step joins the file's Undo history and
    /// the file is written back where it lives shortly after. An image in a format without an encoder becomes a PNG
    /// copy (`asPNG`), saved with Save As.
    func replace(_ source: OpenedFile, with bytes: Data, asPNG: Bool = false, preview: DocumentPreview? = nil) async throws {
        var edited: OpenedFile = try await Engine.run {
            if let preview, source.kind == .document {
                return OpenedFile(id: source.id, name: source.name, ext: source.ext, kind: source.kind, bytes: bytes,
                                  content: .document(html: preview.html, info: preview.info), error: nil, folder: source.folder)
            }
            return OpenedFile.load(id: source.id, name: asPNG ? source.stem + ".png" : source.name, ext: asPNG ? "png" : source.ext, kind: source.kind,
                            bytes: bytes, folder: source.folder)
        }
        if let error = edited.error { throw NSError(domain: "OFF42", code: 1, userInfo: [NSLocalizedDescriptionKey: error]) }
        guard let i = files.firstIndex(where: { $0.id == source.id && $0.bytes == source.bytes }) else {
            throw CancellationError()
        }
        // A PNG copy of an image is no longer the file in place.
        edited.url = asPNG ? nil : source.url
        let id = source.id
        files[i] = edited
        let manager = undoManager(for: id)
        let depth = max(1, (96 * 1024 * 1024) / max(1, source.bytes.count, bytes.count))
        if depth < manager.levelsOfUndo { manager.levelsOfUndo = depth }
        manager.registerUndo(withTarget: self) { model in
            MainActor.assumeIsolated { model.restore(id, to: source) }
        }
        historyRevision += 1
        scheduleAutosave(id)
    }

    /// The top bar's Undo and Redo (several steps), the same history as the three-finger gesture.
    func history(_ file: OpenedFile, undo: Bool) {
        let manager = undoManager(for: file.id)
        if undo, manager.canUndo { manager.undo() } else if !undo, manager.canRedo { manager.redo() }
        historyRevision += 1
    }

    private var nextID = 1

    /// UI tests write saved files here instead of showing the system save dialog (OFF42_UITEST_EXPORT_DIR).
    let testExportDirectory: URL?
    /// UI tests create new files here instead of the app's Documents folder (OFF42_UITEST_CREATE_DIR).
    let testCreateDirectory: URL?
    /// Test hook for the live width switch (OFF42_UITEST_WIDTH = "compact" or "regular", plus a toggle button shown
    /// with OFF42_UITEST_WIDTH_TOGGLE): the window's horizontal size class as the screens see it. nil = the system's.
    var widthOverride: UserInterfaceSizeClass?
    let showsWidthToggle: Bool

    /// Test hook: the width class follows a file the UI test writes ("regular" / "compact"), read a few times a second.
    private func followWidthFile(_ url: URL) {
        Task { @MainActor [weak self] in
            var last = ""
            while let self {
                let value = ((try? String(contentsOf: url, encoding: .utf8)) ?? "").trimmingCharacters(in: .whitespacesAndNewlines)
                if value != last {
                    last = value
                    widthOverride = value == "regular" ? .regular : (value == "compact" ? .compact : nil)
                }
                try? await Task.sleep(for: .milliseconds(250))
            }
        }
    }
    /// Folders granted through the system picker and the folder Save As writes to.
    let places: GrantedFolders

    init(environment: [String: String] = ProcessInfo.processInfo.environment, bundle: Bundle = .main) {
        productName = bundle.object(forInfoDictionaryKey: "CFBundleDisplayName") as? String ?? "OFF42"
        let names = bundle.object(forInfoDictionaryKey: "OFF42Sections") as? [String]
        sections = names?.compactMap(AppSection.init(rawValue:)) ?? AppSection.allCases
        #if DEBUG || OFF42_AUDIT
        testExportDirectory = environment["OFF42_UITEST_EXPORT_DIR"].map { URL(fileURLWithPath: $0, isDirectory: true) }
        testCreateDirectory = environment["OFF42_UITEST_CREATE_DIR"].map { URL(fileURLWithPath: $0, isDirectory: true) }
        widthOverride = environment["OFF42_UITEST_WIDTH"] == "regular" ? .regular : (environment["OFF42_UITEST_WIDTH"] == "compact" ? .compact : nil)
        showsWidthToggle = environment["OFF42_UITEST_WIDTH_TOGGLE"] == "1"
        // Tests keep their recent files in memory, apart from the user's list.
        recents = RecentStore(storage: environment["OFF42_UITEST_EXPORT_DIR"] == nil ? RecentStore.defaultStorage() : nil)
        #else
        testExportDirectory = nil
        testCreateDirectory = nil
        showsWidthToggle = false
        recents = RecentStore(storage: RecentStore.defaultStorage())
        #endif
        places = GrantedFolders(persistent: testExportDirectory == nil, defaultSaveFolder: testExportDirectory ?? FileStore.documents)
        if names != nil {
            section = sections.first
            compactColumn = sections.count == 1 ? .sidebar : .content
        }
        #if DEBUG || OFF42_AUDIT
        if let path = environment["OFF42_UITEST_WIDTH_FILE"] { followWidthFile(URL(fileURLWithPath: path)) }
        #endif
    }

    func files(of section: AppSection) -> [OpenedFile] {
        files.filter { AppSection.of($0.kind) == section }
    }

    func file(in section: AppSection) -> OpenedFile? {
        guard let id = selectedFile[section] else { return nil }
        return files.first { $0.id == id }
    }

    func close(_ file: OpenedFile) {
        editors[file.id] = nil
        savedBytes[file.id] = nil
        undoManagers[file.id]?.removeAllActions()
        undoManagers[file.id] = nil
        autosaves[file.id]?.cancel()
        autosaves[file.id] = nil
        saveStates[file.id] = nil
        path.removeAll { $0 == file.id }
        files.removeAll { $0.id == file.id }
        let section = AppSection.of(file.kind)
        if selectedFile[section] == file.id { selectedFile[section] = nil }
    }

    func notify(_ text: String, error: Bool = false) {
        notice = Notice(text: text, isError: error)
    }

    func show(_ section: AppSection, tool: Tool? = nil) {
        guard sections.contains(section) else { return }
        self.section = section
        if let tool { selectedTool[section] = tool }
        compactColumn = tool != nil ? .detail : (sections.count == 1 ? .sidebar : .content)
    }

    // MARK: - Opening

    /// Opens a file from the document browser, the document picker, "Open in"/share (onOpenURL) or a UI test. The
    /// file is edited where it lives and saved back after each change; a file already open is shown again.
    func open(url: URL) async {
        if let section = suiteSection(for: url) {
            route(url, to: section)
            return
        }
        guard url.isFileURL else { return }
        var url = url
        // A copy "Open in" left in Documents/Inbox moves into the app's folder, where it is then edited.
        if FileStore.isInbox(url) {
            let target = FileStore.uniqueURL(in: FileStore.documents, stem: url.deletingPathExtension().lastPathComponent,
                                             ext: url.pathExtension)
            if (try? FileManager.default.moveItem(at: url, to: target)) != nil { url = target }
        }
        if VideoFormats.isVideo(url) { openVideo(url); return }
        if let open = files.first(where: { $0.url?.standardizedFileURL == url.standardizedFileURL }) {
            show(file: open)
            return
        }
        busy += 1
        defer { busy -= 1 }
        do {
            let (name, type, bytes) = try await Engine.run { () -> (String, UTType?, Data) in
                let scoped = url.startAccessingSecurityScopedResource()
                defer { if scoped { url.stopAccessingSecurityScopedResource() } }
                let values = try? url.resourceValues(forKeys: [.contentTypeKey, .localizedNameKey])
                let data = try FileStore.read(url)
                return (url.lastPathComponent.isEmpty ? (values?.localizedName ?? "file") : url.lastPathComponent,
                        values?.contentType, data)
            }
            if let file = await openBytes(name: name, type: type, bytes: bytes, folder: url.deletingLastPathComponent(), url: url) {
                recents.record(url: url, section: AppSection.of(file.kind))
                index(file, at: url)
            }
        } catch {
            notify(tr("file_unreadable") + " " + error.localizedDescription, error: true)
        }
    }

    /// The communication and productivity section that takes a URL: mail files go to EML42, calendars and webcal://
    /// links to CAL42 (to COM42 in an app without CAL42, which joins the call an invitation links to), contact cards
    /// and com42:// call links to COM42. In EML42, COM42, CAL42 or NOT42 alone, everything else goes to that app too
    /// (COM42 offers it to a chat, NOT42 imports it as notes). Nil: the files home and editors open it.
    func suiteSection(for url: URL) -> AppSection? {
        let scheme = url.scheme?.lowercased() ?? ""
        let candidates: [AppSection]
        switch scheme {
        case "webcal", "webcals": candidates = [.calendar]
        case "com42": candidates = [.com]
        case "file":
            switch url.pathExtension.lowercased() {
            case "eml", "mbox": candidates = [.mail]
            case "ics": candidates = [.calendar, .com]
            case "vcf", "vcard": candidates = [.com]
            default: candidates = []
            }
        default: candidates = []
        }
        if let section = candidates.first(where: sections.contains) { return section }
        if sections.count == 1, let only = sections.first, only.isSuiteApp { return only }
        return nil
    }

    /// Shows the section and leaves the URL for its screen.
    func route(_ url: URL, to section: AppSection) {
        guard sections.contains(section) else { return }
        if self.section != section {
            path = []
            self.section = section
        }
        compactColumn = sections.count == 1 ? .sidebar : .content
        nextIncomingID += 1
        suiteIncoming = SuiteIncoming(id: nextIncomingID, section: section, url: url)
    }

    /// The URL waiting for `section`'s screen, taken once.
    func takeIncoming(for section: AppSection) -> URL? {
        guard let incoming = suiteIncoming, incoming.section == section else { return nil }
        suiteIncoming = nil
        return incoming.url
    }

    /// Opens a recent file; one that is gone is taken off the list.
    func open(recent entry: RecentEntry) async {
        guard let url = recents.resolve(entry) else {
            recents.remove(entry.id)
            notify(tr("file_unreadable"), error: true)
            return
        }
        await open(url: url)
    }

    /// Shows an open file's editor.
    /// Counts editor requests, so a delayed push never overrides a newer one.
    private var showRequest = 0

    func show(file: OpenedFile) {
        let section = AppSection.of(file.kind)
        selectedFile[section] = file.id
        compactColumn = .detail
        showRequest += 1
        if self.section == section && (path.isEmpty || path == [file.id]) { path = [file.id]; return }
        // Another file on screen, or another section (OFF42: the detail stack is rebuilt for it): a push in the
        // same update as that change is dropped by SwiftUI, so the stack is emptied first (no animation) and the
        // editor is pushed once the browser is back.
        var transaction = Transaction()
        transaction.disablesAnimations = true
        withTransaction(transaction) {
            self.section = section
            path = []
        }
        let id = file.id, request = showRequest
        Task { @MainActor [weak self] in
            try? await Task.sleep(for: .milliseconds(80))
            guard let self, self.showRequest == request, self.files.contains(where: { $0.id == id }), self.section == section else { return }
            self.path = [id]
        }
    }

    @discardableResult
    func openBytes(name: String, type: UTType?, bytes: Data, folder: URL? = nil, url: URL? = nil) async -> OpenedFile? {
        let ext = Files.engineExtension(name: name, type: type)
        guard let kind = fileKind(name: ext), sections.contains(AppSection.of(kind)) else {
            notify(tr("file_unsupported", ext), error: true)
            return nil
        }
        busy += 1
        defer { busy -= 1 }
        let id = nextID
        nextID += 1
        guard var file = try? await Engine.run({ OpenedFile.load(id: id, name: name, ext: ext, kind: kind, bytes: bytes, folder: folder) }) else {
            return nil
        }
        file.url = url
        savedBytes[id] = bytes
        files.append(file)
        saveStates[id] = FileStore.savesInPlace(file) ? .saved : .readOnly
        show(file: file)
        return file
    }

    // MARK: - Saving

    /// Converts an opened file and asks for a destination. `sheet` is the sheet a workbook's PDF prints (the one on
    /// screen), or nil for every sheet.
    func saveAs(_ file: OpenedFile, to format: String, dropPackageParts: Bool = false, sheet: Int? = nil, name stem: String? = nil,
                into folder: URL? = nil, pdf pdfOptions: PdfSaveOptions = PdfSaveOptions()) async {
        busy += 1
        defer { busy -= 1 }
        // Markdown, HTML and text files save their edited source; other formats convert it through the rich path.
        guard let file = synchronizedFile(file) else { return }
        let from = file.isTextEditor && !TextFiles.richFormats.contains(file.ext) ? "txt" : file.ext
        // A document's PDF: its options, pictures and text (for its emoji) are gathered here, on the main thread.
        let pdfJob = file.kind == .document && format == "pdf" ? PdfOutput.job(file) : nil
        do {
            let bytes = try await Engine.run { () -> Data in
                // A PDF saved as PDF with options (PdfSaveAs): compressed, protected or without hidden data.
                if file.kind == .pdf && format == "pdf" { return try PDFEdit.save(file.bytes, options: pdfOptions) }
                if file.ext == format { return file.bytes }
                switch file.kind {
                // PDF is the engine's paginated layout of the current (edited) text, written as a copy.
                case .document where format == "pdf":
                    return try PdfOutput.render(pdfJob ?? PdfOutput.job(file))
                case .document:
                    return try documentConvert(bytes: file.bytes, from: from, to: format, dropPackageParts: dropPackageParts)
                // PDF of a workbook or deck: printed as XLS42/PPT42 print it, saved as a copy.
                case .spreadsheet where format == "pdf":
                    return try spreadsheetPdf(bytes: file.bytes, from: file.ext, options: PdfOutput.spreadsheetOptions(sheet: sheet))
                case .spreadsheet: return try spreadsheetConvert(bytes: file.bytes, from: file.ext, to: format)
                case .presentation where format == "pdf": return try presentationPdf(bytes: file.bytes, from: file.ext, options: "")
                case .presentation: return try presentationConvert(bytes: file.bytes, from: file.ext, to: format)
                // A .jpg saved as JPEG (or .tif as TIFF) is its own format: the bytes as they are, the name kept.
                case .image:
                    return SaveAs.imageFormat(file.ext) == format ? file.bytes : try imageOutput(bytes: file.bytes, action: "info", format: format)
                case .pdf: return file.bytes
                }
            }
            // Save As in another editable format converts: the screen then refers to the saved file (never PDF).
            let reopen = file.kind == .document && SaveAs.reopens(from: file.ext, to: format)
            let ownImage = file.kind == .image && SaveAs.imageFormat(file.ext) == format
            let name = "\(stem.flatMap { $0.isEmpty ? nil : $0 } ?? file.stem).\(ownImage ? file.ext : format)"
            if let written = output(name: name, bytes: bytes, source: format == file.ext || reopen ? file : nil, reopen: reopen, into: folder), reopen {
                await self.reopen(file, as: written, suggested: Files.safeName(name), bytes: bytes)
            }
        } catch let Off42Error.PackagePartsWouldBeLost(message) {
            question = ConversionQuestion(fileID: file.id, format: format, message: message, name: stem, folder: folder)
        } catch {
            notify(error.engineMessage, error: true)
        }
    }

    func answer(_ question: ConversionQuestion, convert: Bool) async {
        self.question = nil
        guard convert, let file = files.first(where: { $0.id == question.fileID }) else { return }
        await saveAs(file, to: question.format, dropPackageParts: true, name: question.name, into: question.folder)
    }

    func saveSheetValues(_ file: OpenedFile, sheet: Int, sheetName: String) async {
        busy += 1
        defer { busy -= 1 }
        do {
            let bytes = try await Engine.run { try spreadsheetValuesCsv(bytes: file.bytes, from: file.ext, sheet: UInt32(sheet)) }
            output(name: "\(file.stem) - \(sheetName).csv", bytes: bytes)
        } catch {
            notify(error.engineMessage, error: true)
        }
    }

    /// A saved copy is a checkpoint for a detached draft. A file edited in place
    /// still needs its own coordinated write, even when the copy has the same format.
    private func recordExport(_ source: OpenedFile, to url: URL) {
        guard let current = files.first(where: { $0.id == source.id }),
              current.url == source.url, current.ext == source.ext else { return }
        if FileStore.savesInPlace(current) {
            guard current.url?.standardizedFileURL == url.standardizedFileURL else {
                if savedBytes[current.id] != current.bytes, saveStates[current.id] != .saving {
                    scheduleAutosave(current.id)
                }
                return
            }
            // A coordinated write may still complete after the export.
            guard writing[current.id] == nil else { return }
            savedBytes[current.id] = source.bytes
            if current.bytes == source.bytes { saveStates[current.id] = .saved }
            else { scheduleAutosave(current.id) }
        } else if current.bytes == source.bytes {
            savedBytes[current.id] = source.bytes
        }
    }

    /// Asks for a destination for bytes (the system save dialog through fileExporter).
    /// Returns the written file when UI tests replace the dialog (the caller then reopens a converted file).
    @discardableResult
    /// With a folder (the Save As sheet's), writes there directly and returns the file. When the name is taken,
    /// `replace` nil asks (Replace / Keep both, through `saveConflict`), true overwrites, false writes "name 2.ext".
    func output(name: String, bytes: Data, source: OpenedFile? = nil, reopen: Bool = false, into folder: URL? = nil,
                replace: Bool? = nil) -> URL? {
        let name = Files.safeName(name)
        if let folder {
            let taken = FileOps.access(folder) { FileManager.default.fileExists(atPath: folder.appendingPathComponent(name).path) }
            if taken && replace == nil {
                saveConflict = SaveConflict(name: name, folder: folder, bytes: bytes, source: source, reopen: reopen)
                return nil
            }
            do {
                let ext = (name as NSString).pathExtension
                let url = try FileOps.access(folder) { () throws -> URL in
                    let url = replace == true ? folder.appendingPathComponent(name)
                        : FileStore.uniqueURL(in: folder, stem: (name as NSString).deletingPathExtension, ext: ext)
                    var coordination: NSError?
                    var failure: Error?
                    NSFileCoordinator().coordinate(writingItemAt: url, options: .forReplacing, error: &coordination) { actual in
                        do { try bytes.write(to: actual, options: .atomic) } catch { failure = error }
                    }
                    if let error = failure ?? coordination { throw error }
                    return url
                }
                if let source, !reopen { recordExport(source, to: url) }
                if !reopen, let section = AppSection.allCases.first(where: { section in
                    section.fileKind.map { Files.pickerTypes($0).contains(Files.contentType(ext: ext)) } ?? false
                }) {
                    recents.record(url: url, section: section)
                }
                notify(tr("saved", url.lastPathComponent))
                return url
            } catch {
                notify(tr("file_unwritable") + " " + error.localizedDescription, error: true)
                return nil
            }
        }
        if let directory = testExportDirectory {
            do {
                try FileManager.default.createDirectory(at: directory, withIntermediateDirectories: true)
                let url = directory.appendingPathComponent(name)
                try bytes.write(to: url, options: .atomic)
                if let source, !reopen { recordExport(source, to: url) }
                notify(tr("saved", name))
                return url
            } catch {
                notify(tr("file_unwritable") + " " + error.localizedDescription, error: true)
            }
            return nil
        }
        let item = PendingExport(name: name, bytes: bytes, source: source, reopen: reopen && source != nil)
        exportInFlight = item
        pendingExport = item
        return nil
    }

    /// Save As in another format: the open file, unchanged since, is replaced by the saved one (its name, format and
    /// folder), saved and without Undo history. The saved name is the chosen one when it kept the format's extension.
    func reopen(_ source: OpenedFile, as url: URL, suggested: String, bytes: Data) async {
        guard let current = files.first(where: { $0.id == source.id }), synchronizedFile(current)?.bytes == source.bytes else { return }
        let format = (suggested as NSString).pathExtension
        let name = SaveAs.canonical(url.pathExtension) == SaveAs.canonical(format) ? url.lastPathComponent : suggested
        let ext = Files.engineExtension(name: name, type: nil)
        let folder = url.deletingLastPathComponent()
        guard var reopened = try? await Engine.run({
            OpenedFile.load(id: source.id, name: name, ext: ext, kind: .document, bytes: bytes, folder: folder)
        }), reopened.error == nil else { return }
        while let active = writing[source.id] { await active.value }
        guard let i = files.firstIndex(where: { $0.id == source.id }),
              synchronizedFile(files[i])?.bytes == source.bytes else { return }
        // The saved file is the one edited from now on (the test folder stands in for the save dialog's choice).
        reopened.url = testExportDirectory == nil || url.isFileURL ? url : nil
        guard editors[source.id]?.hasPendingChanges != true else { return }
        editors[source.id] = nil
        files[i] = reopened
        savedBytes[source.id] = bytes
        undoManagers[source.id]?.removeAllActions()
        historyRevision += 1
        saveStates[source.id] = FileStore.savesInPlace(reopened) ? .saved : .readOnly
        if let target = reopened.url {
            recents.record(url: target, section: .documents)
            index(reopened, at: target)
        }

    }

    /// The answer to a Save As name conflict: Replace overwrites, Keep both saves as "name 2.ext".
    func resolve(_ conflict: SaveConflict, replace: Bool) async {
        saveConflict = nil
        guard let written = output(name: conflict.name, bytes: conflict.bytes, source: conflict.source, reopen: conflict.reopen,
                                   into: conflict.folder, replace: replace), conflict.reopen, let source = conflict.source else { return }
        await reopen(source, as: written, suggested: Files.safeName(conflict.name), bytes: conflict.bytes)
    }

    func exportFinished(_ result: Result<URL, Error>, name: String) {
        defer { exportInFlight = nil }
        switch result {
        case let .success(url):
            if let item = exportInFlight, let source = item.source, files.contains(where: { $0.id == source.id }) {
                if item.reopen { Task { await reopen(source, as: url, suggested: item.name, bytes: item.bytes) } } else { recordExport(source, to: url) }
            }
            notify(tr("saved", url.lastPathComponent))
        case let .failure(error):
            if (error as NSError).code != NSUserCancelledError { notify(error.localizedDescription, error: true) }
        }
    }
}
