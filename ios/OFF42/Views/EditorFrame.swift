import Observation
import SwiftUI
import UIKit

/// What the editor around an open file shares between its page, its top bar and its inspector: the sheet, slide or
/// page in front, the selected cell, and whether the sidebar and inspector are shown.
@MainActor
@Observable
final class EditorState {
    /// Sheet (XLS42), slide (PPT42) or page (PDF42, zero-based).
    var index = 0
    var row = 0
    var column = 0
    var inspector = false
    var sidebar = true
    /// PDF42's markup tool in use.
    var pdfTool: PDFTool?
    /// Bumped to put the cursor into the formula bar (double tap or typing on a cell).
    var editCellRequest = 0

    var address: String { Sheets.columnName(column) + String(row + 1) }
}

/// The open file in the approved frame (canvas page 12). iPhone: back, the file name with its state ("Saved ·
/// iCloud Drive", "Edited"), Undo and Redo of several steps, Share and the inspector; the selection's settings in a
/// half-height panel that applies at once and closes with Done. iPad: the Mac frame — the same top bar with the
/// sidebar button, pages or slides on the left, the inspector on the right, and the status bar.
struct FileDetailView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(\.scenePhase) private var scenePhase
    let file: OpenedFile
    @State private var state = EditorState()

    private var regular: Bool { sizeClass == .regular }

    var body: some View {
        content
            .background { UndoHost(manager: model.undoManager(for: file.id), revision: model.historyRevision).frame(width: 0, height: 0) }
            .navigationBarBackButtonHidden(true)
            .navigationBarTitleDisplayMode(.inline)
            .navigationTitle(file.name)
            .toolbar { topBar }
            // iPad: the inspector column on the right (272 pt). iPhone: the half-height panel over the live page.
            // (SwiftUI's .inspector is not used: inside a pushed editor it stops the push on iOS 27.)
            .safeAreaInset(edge: .trailing, spacing: 0) {
                if regular && state.inspector {
                    HStack(spacing: 0) {
                        Divider()
                        InspectorPanel(file: file).frame(width: 272)
                    }
                    .transition(.move(edge: .trailing))
                }
            }
            .sheet(isPresented: Binding(get: { !regular && state.inspector }, set: { if !$0 { state.inspector = false } })) {
                InspectorPanel(file: file)
                    .environment(state)
                    .presentationDetents([.medium, .large])
                    .presentationBackgroundInteraction(.enabled(upThrough: .medium))
                    .presentationDragIndicator(.visible)
            }
            .task {
                // SCN42 opens its scans with the page inspector beside them on iPad (its settings are a work tool);
                // UI tests and store captures can ask for it with OFF42_UITEST_INSPECTOR. It opens once the push has
                // finished: changing the layout during the transition stops the push.
                #if DEBUG || OFF42_AUDIT
                let requested = ProcessInfo.processInfo.environment["OFF42_UITEST_INSPECTOR"] != nil
                #else
                let requested = false
                #endif
                guard requested || (regular && model.productName == "SCN42") else { return }
                try? await Task.sleep(for: .milliseconds(500))
                withAnimation(.snappy) { state.inspector = true }
            }
            .onChange(of: scenePhase) { _, phase in
                if phase != .active { Task { await model.saveAll() } }
            }
            // Markdown, HTML and text files change inside their editors; their edits are saved like the others.
            .task(id: file.id) {
                guard file.isTextEditor else { return }
                while !Task.isCancelled {
                    try? await Task.sleep(for: .seconds(1.5))
                    if let current = model.files.first(where: { $0.id == file.id }) { model.noteTextEdits(current) }
                }
            }
            // Last, so the page, the top bar and the inspector all see it.
            .environment(state)
    }

    @ViewBuilder
    private var content: some View {
        switch file.content {
        case let .document(html, info)?: DocumentView(file: file, html: html, info: info)
        case let .spreadsheet(workbook)?: SheetEditor(file: file, workbook: workbook)
        case let .presentation(slides)?: PresentationView(file: file, slides: slides, current: Binding(get: { state.index }, set: { state.index = $0 }))
        case let .image(data)?: RasterImageView(file: file, preview: data)
        case let .pdf(info)?: PDFDocumentView(file: file, info: info)
        case let .markup(session)?: MarkupDocumentView(file: file, session: session).id(file.id)
        case let .text(session)?: TextDocumentView(file: file, session: session).id(file.id)
        case nil:
            ScrollView {
                ErrorText(text: file.error ?? "").padding()
            }
        }
    }

    /// Text and Markdown editors keep their own Undo (the text view's); the others use the file's history.
    private var usesFileHistory: Bool { !file.isTextEditor && file.content != nil }

    private var hasSidebar: Bool {
        guard regular else { return false }
        switch file.content {
        case .presentation?, .pdf?: return true
        default: return false
        }
    }

    @ToolbarContentBuilder
    private var topBar: some ToolbarContent {
        ToolbarItemGroup(placement: .topBarLeading) {
            Button { model.requestClose(file) } label: {
                Label(tr("back"), suite: "prev")
            }
            .accessibilityIdentifier("editor-back")
            if hasSidebar {
                Button { withAnimation { state.sidebar.toggle() } } label: {
                    Label(tr("editor_sidebar"), suite: "sidebar")
                }
                .accessibilityIdentifier("sidebar-toggle")
            }
        }
        ToolbarItem(placement: .principal) { title }
        ToolbarItemGroup(placement: .topBarTrailing) {
            if usesFileHistory {
                Button { model.history(file, undo: true) } label: { Label(tr("editor_undo"), suite: "undo") }
                    .disabled(!model.canUndo(file.id))
                    .keyboardShortcut("z", modifiers: .command)
                    .accessibilityIdentifier("undo")
                Button { model.history(file, undo: false) } label: { Label(tr("editor_redo"), suite: "redo") }
                    .disabled(!model.canRedo(file.id))
                    .keyboardShortcut("z", modifiers: [.command, .shift])
                    .accessibilityIdentifier("redo")
            }
            if file.content != nil {
                ShareMenu(file: file)
                Button { withAnimation(.snappy) { state.inspector.toggle() } } label: { Label(tr("editor_inspector"), suite: "inspector") }
                    .keyboardShortcut("i", modifiers: [.command, .option])
                    .accessibilityAddTraits(state.inspector ? .isSelected : [])
                    .accessibilityIdentifier("inspector-toggle")
            }
        }
    }

    private var title: some View {
        VStack(spacing: 0) {
            // iPhone shows the name without its extension, as the approved mockups do.
            Text(regular ? file.name : file.stem)
                .font(.headline)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
                .truncationMode(.middle)
            let status = model.statusLine(file, short: !regular)
            if !status.isEmpty {
                Text(status)
                    .font(.caption)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
                    .accessibilityIdentifier("file-status")
            }
        }
        .accessibilityElement(children: .combine)
        // The full name (iPhone shows the name without its extension).
        .accessibilityValue(file.name)
        .accessibilityIdentifier("editor-title")
    }
}

/// Share and Save As in one place, at the Share button: Save (when the file is not saved by itself), Save As… with
/// the formats the file converts to, the editor's extra outputs, and the system share sheet.
struct ShareMenu: View {
    @Environment(AppModel.self) private var model
    @Environment(EditorState.self) private var state
    let file: OpenedFile
    @State private var choosingFormat = false

    var body: some View {
        Menu {
            if !FileStore.savesInPlace(file) || file.url == nil {
                // A Word 97 file is saved as .docx: Save opens Save As with .docx chosen.
                Button {
                    if file.kind == .document && !SaveAs.savesInOwnFormat(file.ext) { choosingFormat = true }
                    else { Task { await model.saveAs(file, to: file.ext) } }
                } label: { Label(tr("text_save"), suite: "download") }
                .accessibilityIdentifier("doc-save")
            }
            if file.kind == .document {
                Button { choosingFormat = true } label: { Label(tr("save_as_dialog"), suite: "download") }
                    .accessibilityIdentifier("save-as")
            } else {
                Menu {
                    ForEach(formats, id: \.self) { format in
                        Button(format.uppercased()) { Task { await model.saveAs(file, to: format, sheet: sheet) } }
                            .accessibilityIdentifier("save-\(format)")
                    }
                } label: { Label(tr("save_as_dialog"), suite: "download") }
                .accessibilityIdentifier("save-as")
            }
            extras
            Divider()
            // Text editors hand their edits to the file every 1.5 s (FileDetailView), so these are the current bytes.
            ShareLink(item: ShareFile(name: file.name, bytes: file.bytes), preview: SharePreview(file.name)) {
                Label(tr("share"), suite: "share")
            }
            .accessibilityIdentifier("share")
        } label: {
            Label(tr("share"), suite: "share")
        }
        .accessibilityIdentifier("save-menu")
        .sheet(isPresented: $choosingFormat) {
            SaveAsSheet(file: file) { format in
                choosingFormat = false
                Task { await model.saveAs(file, to: format) }
            }
        }
    }

    private var workbook: Workbook? {
        if case let .spreadsheet(workbook)? = file.content { return workbook }
        return nil
    }

    private var sheet: Int? { file.kind == .spreadsheet ? state.index : nil }

    private var formats: [String] {
        switch file.kind {
        case .spreadsheet: return PdfOutput.officeFormats(workbook?.readOnly == true ? [] : saveFormats(kind: .spreadsheet))
        case .presentation: return PdfOutput.officeFormats(saveFormats(kind: .presentation))
        case .image: return saveFormats(kind: .image)
        case .pdf: return ["pdf"]
        case .document: return []
        }
    }

    @ViewBuilder
    private var extras: some View {
        if let workbook {
            if workbook.sheets.count > 1 {
                Button(tr("sheet_pdf_all")) { Task { await model.saveAs(file, to: "pdf", sheet: nil) } }
                    .accessibilityIdentifier("save-pdf-all")
            }
            Button(tr("sheet_values_csv")) {
                let name = workbook.sheets.indices.contains(state.index) ? workbook.sheets[state.index].name : ""
                Task { await model.saveSheetValues(file, sheet: state.index, sheetName: name) }
            }
            .accessibilityIdentifier("values-csv")
        }
    }
}

/// The selection's settings: on iPhone a half-height panel over the page (the page stays live behind it) with its
/// title and Done; on iPad the inspector column on the right. Every change applies at once and is one Undo step.
struct InspectorPanel: View {
    @Environment(AppModel.self) private var model
    @Environment(EditorState.self) private var state
    @Environment(\.horizontalSizeClass) private var sizeClass
    let file: OpenedFile

    var body: some View {
        if sizeClass == .regular {
            // The column beside the page: a plain header, no navigation stack of its own (one nested inside the
            // pushed editor stops the push).
            VStack(spacing: 0) {
                Text(title)
                    .font(.headline)
                    .frame(maxWidth: .infinity, minHeight: 44)
                    .accessibilityAddTraits(.isHeader)
                Divider()
                panel
            }
            .background(Color(.systemGroupedBackground))
            .accessibilityIdentifier("inspector")
        } else {
            NavigationStack {
                panel
                    .navigationTitle(title)
                    .navigationBarTitleDisplayMode(.inline)
                    .toolbar {
                        ToolbarItem(placement: .confirmationAction) {
                            Button(tr("done")) { state.inspector = false }
                                .fontWeight(.semibold)
                                .accessibilityIdentifier("inspector-done")
                        }
                    }
            }
            .accessibilityIdentifier("inspector")
        }
    }

    @ViewBuilder
    private var panel: some View {
        switch file.content {
        case let .spreadsheet(workbook)?: CellInspector(file: file, workbook: workbook)
        case let .presentation(slides)?: SlideInspector(file: file, slides: slides)
        case let .pdf(info)?: PDFInspector(file: file, info: info)
        case .image?: ImageInspector(file: file)
        default: DocumentInspector(file: file)
        }
    }

    private var title: String {
        switch file.content {
        case .spreadsheet?: return tr("editor_cell", state.address)
        case .presentation?: return tr("slide_n", state.index + 1)
        case .pdf?: return tr("pdf_info")
        case .image?: return tr("section_images")
        default: return tr("editor_document")
        }
    }
}

/// A document's facts: its format and place, words and characters, and Save As.
private struct DocumentInspector: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile

    var body: some View {
        List {
            Section {
                LabeledContent(tr("save_format"), value: SaveAs.formatName(file.ext))
                if let url = file.url {
                    LabeledContent(tr("editor_location"), value: FileLocation.of(url).title + " · " + url.deletingLastPathComponent().lastPathComponent)
                }
                LabeledContent(tr("editor_state"), value: model.statusLine(file))
            }
            if let counts {
                Section {
                    Text(tr("doc_stats", String(counts.words), String(counts.characters), String(counts.paragraphs)))
                        .accessibilityIdentifier("inspector-stats")
                }
            }
        }
        .listStyle(.insetGrouped)
    }

    private var counts: (words: Int, characters: Int, paragraphs: Int)? {
        switch file.content {
        case let .document(_, info)?: return (Int(info.words), Int(info.characters), Int(info.paragraphs))
        case let .markup(session)?: return session.counts
        default: return nil
        }
    }
}

/// Makes the file's Undo history the one the system's gestures reach (three-finger swipe and double tap, ⌘Z on a
/// keyboard): an invisible view that is first responder while no text field is, with the file's UndoManager.
struct UndoHost: UIViewRepresentable {
    let manager: UndoManager
    let revision: Int

    func makeUIView(context: Context) -> HostView {
        let view = HostView()
        view.manager = manager
        return view
    }

    func updateUIView(_ view: HostView, context: Context) {
        view.manager = manager
        DispatchQueue.main.async { view.claim() }
    }

    final class HostView: UIView {
        var manager: UndoManager?
        override var canBecomeFirstResponder: Bool { true }
        override var undoManager: UndoManager? { manager }

        override func didMoveToWindow() {
            super.didMoveToWindow()
            DispatchQueue.main.async { [weak self] in self?.claim() }
        }

        /// Becomes first responder unless someone is typing (a text field keeps its keyboard).
        func claim() {
            guard window != nil, !isFirstResponder else { return }
            if let current = UIResponder.currentFirstResponder, current is UITextInput { return }
            becomeFirstResponder()
        }
    }
}

extension UIResponder {
    private static weak var found: UIResponder?

    /// The window's first responder, found through the responder chain.
    static var currentFirstResponder: UIResponder? {
        found = nil
        UIApplication.shared.sendAction(#selector(reportFirstResponder), to: nil, from: nil, for: nil)
        return found
    }

    @objc private func reportFirstResponder() { UIResponder.found = self }
}

/// A status line along the bottom of the iPad frame (28 pt as on the Mac, its controls 32 pt for touch): position
/// and counters on the left, the views and zoom on the right.
struct EditorStatusBar<Trailing: View>: View {
    let text: String
    var identifier = "status-bar-text"
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 8) {
            Text(text)
                .font(.footnote.monospacedDigit())
                .foregroundStyle(.secondary)
                .lineLimit(1)
                .frame(maxWidth: .infinity, alignment: .leading)
                .accessibilityIdentifier(identifier)
            trailing()
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 32)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("status-bar")
    }
}

extension EditorStatusBar where Trailing == EmptyView {
    init(text: String, identifier: String = "status-bar-text") {
        self.init(text: text, identifier: identifier) { EmptyView() }
    }
}
