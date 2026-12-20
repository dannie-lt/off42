import PDFKit
import PhotosUI
import SwiftUI
import UIKit

/// DOC42 on a phone: read first (large reflowed text, the page count, a pencil button), then typing with the keyboard
/// bar (A, +, B, I, U, lists, indent); "A" and "+" open bottom sheets that apply at once. The ⋮ menu holds Save As…,
/// View: Pages, Print and Share.
struct DocScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    let file: OpenedFile
    let html: String
    @Bindable var editor: DocEditor
    @State private var accessory = KeyboardAccessory()
    @State private var pages = false
    @State private var pageCount: Int?
    @State private var scrolled: Double = 0
    @State private var sidebar = true
    @State private var inspector = true
    @State private var inspectorTab = 0

    private var wide: Bool { sizeClass == .regular }

    var body: some View {
        Group {
            if wide { wideScreen } else { phoneScreen }
        }
        .sheet(isPresented: $editor.showFormat, onDismiss: { editor.focus() }) {
            DocFormatSheet(editor: editor).kitSheet([.height(470), .large])
        }
        .sheet(isPresented: $editor.showInsert, onDismiss: { editor.focus() }) {
            DocInsertSheet(editor: editor).kitSheet([.height(620), .large])
        }
        .task(id: file.bytes) { await editor.load(file, model: model) }
        // The page count of the printed layout (engine `pageCount()`: the same pages as Pages and Save As PDF).
        .onChange(of: editor.pageCount) { _, count in pageCount = count }
        // A live width change draws the text again in the new text view (the session and its edits stay).
        // (DocTextRepresentable fills the new text view; the wide frame starts in editing.)
        .onChange(of: wide) { _, now in
            guard now else { return }
            Task { @MainActor in
                try? await Task.sleep(for: .milliseconds(150))
                editor.beginEditing()
            }
        }
        .sheet(isPresented: $editor.showComments, onDismiss: { editor.focus() }) {
            DocCommentsSheet(editor: editor) { editor.showComments = false }.kitSheet([.medium, .large])
        }
        .sheet(isPresented: $editor.showLink, onDismiss: { editor.focus() }) {
            DocLinkSheet(editor: editor) { editor.showLink = false }.kitSheet([.height(300)])
        }
        .sheet(isPresented: $editor.showTable, onDismiss: { editor.focus() }) {
            if let table = editor.caretTable() {
                DocTableSheet(editor: editor, table: table) { editor.showTable = false }.kitSheet([.large])
            }
        }
        .onDisappear { if editor.hasPendingChanges { Task { await editor.flush() } } }
    }

    // MARK: TabDoc (regular width)

    private var wideScreen: some View {
        let format = editor.format
        return VStack(spacing: 0) {
            TabletBar(file: file, sidebar: $sidebar, canUndo: editor.canUndo, canRedo: editor.canRedo,
                      undo: { editor.history(undo: true) }, redo: { editor.history(undo: false) },
                      back: { Task { if await editor.flush() { model.requestClose(file) } } }) {
                // The bar keeps the everyday tools (style, B I U, lists, Insert); font, size and alignment live in the
                // inspector's Text and Paragraph tabs, so the bar fits an iPad in portrait without scrolling.
                TabletPill(title: tr(DocFormatSheet.styles.first { $0.0 == format.style }?.1 ?? "doc_style_body"), identifier: "tab-style") {
                    ForEach(DocFormatSheet.styles, id: \.0) { style in
                        Button(tr(style.1)) { editor.setParagraphStyle(style.0) }.accessibilityIdentifier("tab-style-\(style.0)")
                    }
                }
                TabletTool(symbol: "bold", label: tr("text_bold"), identifier: "tab-bold", on: format.bold) { editor.toggle("bold") }
                TabletTool(symbol: "italic", label: tr("text_italic"), identifier: "tab-italic", on: format.italic) { editor.toggle("italic") }
                TabletTool(symbol: "underline", label: tr("text_underline"), identifier: "tab-underline", on: format.underline) { editor.toggle("underline") }
                TabletTool(symbol: "bulletList", label: tr("doc_style_bullets"), identifier: "tab-bullets", on: format.bulleted) { editor.toggleList(numbered: false) }
                TabletTool(symbol: "numberedList", label: tr("doc_style_numbers"), identifier: "tab-numbers", on: format.numbered) { editor.toggleList(numbered: true) }
                TabletTool(symbol: "plus", label: tr("markup_insert"), identifier: "tab-insert") { editor.showInsert = true }
            } trailing: {
                IconButton(symbol: "comment", label: tr("mob_comments"), identifier: "doc-comments") { editor.showComments = true }
                MoreMenu(file: file, flush: { await editor.flush() }) { EmptyView() }
                IconButton(symbol: "inspector", label: tr("editor_inspector"), identifier: "inspector-toggle", selected: inspector) {
                    withAnimation(.snappy) { inspector.toggle() }
                }
            }
            HStack(spacing: 0) {
                if sidebar { DocPagesSidebar(file: file) }
                GeometryReader { geometry in
                    let width = min(geometry.size.width - 48, 760)
                    DocTextRepresentable(editor: editor, accessory: UIView(frame: .zero))
                        .frame(width: max(width, 300))
                        .shadow(color: .black.opacity(0.12), radius: 4, y: 1)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .padding(.top, 16)
                }
                .background(Theme.desk)
                if inspector {
                    TabletInspector(tabs: [(0, tr("mob_text")), (1, tr("mob_paragraph")), (2, tr("mob_document"))], tab: $inspectorTab,
                                    identifier: "inspector-tab") {
                        switch inspectorTab {
                        case 0: DocFormatSheet(editor: editor).text
                        case 1: DocFormatSheet(editor: editor).paragraph
                        default: documentTab
                        }
                    }
                    .tint(Theme.accent)
                }
            }
            TabletStatus(leading: tr("mob_page_of", 1, pageCount ?? 1) + " · " + tr("mob_words_n", wordCount), trailing: SaveAs.formatName(file.ext))
        }
        .toolbar(.hidden, for: .navigationBar)
        // Panels open by themselves only when there is room beside the page (a narrow Split View pane, a forced
        // test width); the toggles in the bar still show them.
        .onGeometryChange(for: Bool.self, of: { $0.size.width >= 1000 }) { sidebar = $0 }
        .onGeometryChange(for: Bool.self, of: { $0.size.width >= 700 }) { inspector = $0 }
        .task(id: editor.canEdit) {
            try? await Task.sleep(for: .milliseconds(300))
            if editor.canEdit && !editor.editing { editor.beginEditing() }
        }
    }

    private var wordCount: Int {
        let _ = file.bytes
        return editor.textView?.text.split(whereSeparator: { $0.isWhitespace || $0.isNewline }).count ?? 0
    }

    @ViewBuilder
    private var documentTab: some View {
        KitLabel(text: tr("mob_document"))
        ForEach([(tr("mob_format"), SaveAs.formatName(file.ext)), (tr("mob_pages"), "\(pageCount ?? 1)"), (tr("mob_words"), "\(wordCount)"),
                 (tr("mob_size"), ByteCountFormatter.string(fromByteCount: Int64(file.bytes.count), countStyle: .file))], id: \.0) { row in
            HStack {
                Text(row.0).foregroundStyle(Theme.sub)
                Spacer()
                Text(row.1).foregroundStyle(Theme.text)
            }
            .font(.subheadline)
            .frame(minHeight: 44)
            .accessibilityElement(children: .combine)
        }
        if !editor.canEdit { Text(tr("doc_format_hint")).font(.footnote).foregroundStyle(Theme.sub) }
    }

    // MARK: Phone

    private var phoneScreen: some View {
        ZStack(alignment: .bottom) {
            if pages {
                DocumentPagesView(file: file, html: html)
            } else {
                DocTextRepresentable(editor: editor, accessory: accessory.view(editor: editor))
                    .ignoresSafeArea(.container, edges: .bottom)
            }
            if let failure = editor.failure {
                ErrorText(text: failure).padding().background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous)).padding()
            }
            // The page hint and Edit stay out of the way of the keyboard while finding.
            if !editor.editing && !editor.finding {
                HStack(alignment: .bottom) {
                    if let pageCount, !pages {
                        KitPageHint(text: tr("mob_page_of", 1, pageCount)).environment(\.colorScheme, .light).padding(.leading, 16).padding(.bottom, 24)
                        .accessibilityIdentifier("doc-page-count")
                    }
                    Spacer()
                    if editor.canEdit && !pages {
                        KitFAB(symbol: "pen", title: tr("mob_edit"), identifier: "doc-edit") { editor.beginEditing() }
                    }
                }
            }
        }
        // Pages sit on the grey canvas of the paged view (dark in Dark Mode); the reading view is the white page.
        .background(pages ? Color(uiColor: .systemGray5) : Color.white)
        .modifier(DocBars(file: file, editor: editor, pages: $pages))
        // The page is white in both themes and runs under the bar: its title and buttons stay dark on it.
        .toolbarColorScheme(pages ? nil : .light, for: .navigationBar)
        // DocFind: the kit search bar takes the app bar's place while finding.
        .toolbar(editor.finding ? .hidden : .visible, for: .navigationBar)
        .safeAreaInset(edge: .top, spacing: 0) {
            if editor.finding {
                KitSearchBar(text: $editor.findQuery, placeholder: tr("text_find_label"), count: editor.findCount, steps: true,
                             identifier: "doc-find-field", close: { editor.endFind() },
                             previous: { editor.stepFind(-1) }, next: { editor.stepFind(1) }, submit: { editor.stepFind(1) })
                    .onChange(of: editor.findQuery) { _, _ in editor.updateFind() }
            }
        }
    }
}

/// TabDoc's sidebar: the printed pages (the engine's layout, as in the Pages view), laid out again after changes.
private struct DocPagesSidebar: View {
    let file: OpenedFile
    @State private var pages: [UIImage] = []

    var body: some View {
        ScrollView {
            LazyVStack(spacing: 12) {
                ForEach(pages.indices, id: \.self) { i in
                    VStack(spacing: 4) {
                        Image(uiImage: pages[i]).resizable().scaledToFit().frame(width: 120)
                            .background(Color.white).shadow(color: .black.opacity(0.12), radius: 2, y: 1)
                        Text("\(i + 1)").font(.caption).foregroundStyle(Theme.sub)
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityLabel(tr("pdf_page", i + 1, pages.count))
                    .accessibilityIdentifier("tab-page-\(i)")
                }
            }
            .padding(16)
        }
        .frame(width: 168)
        .background(Theme.surface)
        .task(id: file.bytes) {
            if !pages.isEmpty { try? await Task.sleep(for: .milliseconds(600)) }
            if Task.isCancelled { return }
            let job = PdfOutput.job(file)
            guard let pdf = try? await Engine.run({ try PdfOutput.render(job) }), let document = PDFDocument(data: pdf) else { return }
            pages = (0..<min(document.pageCount, 60)).compactMap { document.page(at: $0)?.thumbnail(of: CGSize(width: 240, height: 340), for: .mediaBox) }
        }
    }
}

/// The bars of DOC42 on a phone: the app bar in reading (back, title, find, comments, More), the edit bar while
/// typing (Done check, title, Undo, Redo, More).
private struct DocBars: ViewModifier {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    let editor: DocEditor
    @Binding var pages: Bool

    // One app bar whose parts change with the mode: branching the content would rebuild the text view and drop the
    // keyboard when editing starts.
    func body(content: Content) -> some View {
        let editing = editor.editing
        return content.kitAppBar(file.stem, subtitle: editing ? model.statusLine(file, short: true) : EditorTitle.subtitle(file, model: model),
                                 nav: editing ? .done : .back, navIdentifier: editing ? "doc-done" : "editor-back", titleValue: file.name, onNav: {
            if editing { editor.endEditing() } else { Task { if await editor.flush() { model.requestClose(file) } } }
        }) {
            if editing {
                IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo") { editor.history(undo: true) }
                    .disabled(!editor.canUndo).opacity(editor.canUndo ? 1 : 0.4)
                IconButton(symbol: "redo", label: tr("editor_redo"), identifier: "redo") { editor.history(undo: false) }
                    .disabled(!editor.canRedo).opacity(editor.canRedo ? 1 : 0.4)
            } else {
                if !pages {
                    IconButton(symbol: "search", label: tr("text_find_label"), identifier: "doc-find") { editor.find() }
                }
                // DocComments: the document's comments (engine `comments()`), with reply, resolve and delete.
                IconButton(symbol: "comment", label: tr("mob_comments"), identifier: "doc-comments") { editor.showComments = true }
            }
            MoreMenu(file: file, pages: $pages, flush: { await editor.flush() })
        }
    }
}

/// The keyboard bar as the text view's input accessory: a SwiftUI row in a UIKit view (kept for the screen's life).
@MainActor
final class KeyboardAccessory {
    private var host: UIHostingController<DocKeyboardBar>?
    private var container: UIInputView?

    func view(editor: DocEditor) -> UIView {
        if let container { return container }
        let container = UIInputView(frame: CGRect(x: 0, y: 0, width: 390, height: 52), inputViewStyle: .default)
        container.allowsSelfSizing = false
        let host = UIHostingController(rootView: DocKeyboardBar(editor: editor))
        host.view.backgroundColor = .clear
        host.view.translatesAutoresizingMaskIntoConstraints = false
        container.addSubview(host.view)
        NSLayoutConstraint.activate([
            host.view.leadingAnchor.constraint(equalTo: container.leadingAnchor),
            host.view.trailingAnchor.constraint(equalTo: container.trailingAnchor),
            host.view.topAnchor.constraint(equalTo: container.topAnchor),
            host.view.bottomAnchor.constraint(equalTo: container.bottomAnchor),
        ])
        self.host = host
        self.container = container
        return container
    }
}

/// Above the keyboard: A (format sheet), + (insert sheet), Bold, Italic, Underline, bullets, numbers, indent, and
/// hide the keyboard.
struct DocKeyboardBar: View {
    let editor: DocEditor

    var body: some View {
        KitToolStrip {
            KitFormatTool { editor.showFormat = true }
            KitTool(symbol: "plus", label: tr("markup_insert"), identifier: "insert-sheet") { editor.showInsert = true }
            KitStripSeparator()
            KitLetterTool(letter: "B", label: tr("text_bold"), identifier: "format-bold", font: .system(size: 18, weight: .heavy), on: editor.format.bold) {
                editor.toggle("bold")
            }
            KitLetterTool(letter: "I", label: tr("text_italic"), identifier: "format-italic", font: .custom("Georgia", size: 18).italic(),
                          on: editor.format.italic) { editor.toggle("italic") }
            KitLetterTool(letter: "U", label: tr("text_underline"), identifier: "format-underline", font: .system(size: 17), underlined: true,
                          on: editor.format.underline) { editor.toggle("underline") }
            KitTool(symbol: "bulletList", label: tr("doc_style_bullets"), identifier: "format-bullets", on: editor.format.bulleted) {
                editor.toggleList(numbered: false)
            }
            KitTool(symbol: "numberedList", label: tr("doc_style_numbers"), identifier: "format-numbers", on: editor.format.numbered) {
                editor.toggleList(numbered: true)
            }
            KitTool(symbol: "indentMore", label: tr("mob_indent_more"), identifier: "format-indent") { editor.indent(by: 36) }
            KitTool(symbol: "indentLess", label: tr("mob_indent_less"), identifier: "format-outdent") { editor.indent(by: -36) }
            KitTool(symbol: "down", label: tr("editor_hide_keyboard"), identifier: "hide-keyboard") { editor.textView?.resignFirstResponder() }
        }
        .tint(Theme.accent)
    }
}

/// The "A" sheet: Text (style, font, size, B I U S, text colour, highlight) and Paragraph (alignment, lists, indents).
/// Every change applies at once to the selection and is one Undo step.
struct DocFormatSheet: View {
    let editor: DocEditor
    @Environment(\.dismiss) private var dismiss
    @State private var page = 0

    static let styles: [(String, String)] = [("normal", "doc_style_body"), ("heading1", "doc_style_heading1"),
                                             ("heading2", "doc_style_heading2"), ("heading3", "markup_heading_3")]
    static let fonts = ["Calibri", "Arial", "Helvetica", "Times New Roman", "Georgia", "Cambria", "Verdana", "Courier New"]
    static let sizes: [Double] = [8, 9, 10, 10.5, 11, 12, 14, 16, 18, 20, 24, 28, 32, 36, 48, 72]

    var body: some View {
        KitSheet(title: tr("mob_format"), close: { dismiss() }) {
            KitSegments(items: [(0, tr("mob_text")), (1, tr("mob_paragraph"))], selection: $page, identifier: "format-page")
            if page == 0 { text } else { paragraph }
        }
        .tint(Theme.accent)
    }

    @ViewBuilder
    var text: some View {
        let format = editor.format
        Menu {
            ForEach(Self.styles, id: \.0) { style in
                Button { editor.setParagraphStyle(style.0) } label: {
                    if format.style == style.0 { Label(tr(style.1), suite: "check") } else { Text(tr(style.1)) }
                }
                .accessibilityIdentifier("style-\(style.0)")
            }
        } label: {
            row(tr("markup_style"), value: tr(Self.styles.first { $0.0 == format.style }?.1 ?? "doc_style_body"))
        }
        .accessibilityIdentifier("format-style")
        HStack(spacing: 10) {
            Menu {
                ForEach(Array(Set(Self.fonts + [format.font].filter { !$0.isEmpty })).sorted(), id: \.self) { font in
                    Button { editor.setMark("font", font) } label: {
                        if format.font == font { Label(font, suite: "check") } else { Text(font) }
                    }
                }
            } label: {
                row(nil, value: format.font.isEmpty ? tr("mob_default_font") : format.font)
            }
            .accessibilityIdentifier("format-font")
            HStack(spacing: 0) {
                IconButton(symbol: "minus", label: tr("mob_smaller"), identifier: "size-down") {
                    editor.setMark("size", Self.sizes.last { $0 < format.size } ?? max(1, format.size - 1))
                }
                Text(Self.sizeText(format.size)).font(.body.monospacedDigit()).frame(minWidth: 36)
                    .accessibilityIdentifier("format-size")
                IconButton(symbol: "plus", label: tr("mob_larger"), identifier: "size-up") {
                    editor.setMark("size", Self.sizes.first { $0 > format.size } ?? min(400, format.size + 1))
                }
            }
            .frame(minHeight: 52)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        }
        HStack(spacing: 0) {
            toggle("bold", "bold", tr("text_bold"), format.bold)
            toggle("italic", "italic", tr("text_italic"), format.italic)
            toggle("underline", "underline", tr("text_underline"), format.underline)
            toggle("strike", "strike", tr("markup_strike"), format.strike)
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        // Superscript and subscript (the run's position, saved as DOCX vertAlign, RTF \super/\sub, ODT text-position).
        HStack(spacing: 0) {
            wide("superscript", tr("text_superscript"), "sheet-superscript", format.position == "superscript") { editor.togglePosition("superscript") }
            wide("subscript", tr("text_subscript"), "sheet-subscript", format.position == "subscript") { editor.togglePosition("subscript") }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        KitLabel(text: tr("fmt_text_color"))
        SwatchRow(colors: SwatchRow.text, selected: format.color, identifier: "text-color") { editor.setMark("color", $0 ?? "none") }
        KitLabel(text: tr("mob_highlight"))
        SwatchRow(colors: SwatchRow.highlight, selected: format.highlight, identifier: "highlight") { editor.setMark("highlight", $0 ?? "none") }
    }

    @ViewBuilder
    var paragraph: some View {
        let format = editor.format
        KitLabel(text: tr("fmt_align"))
        HStack(spacing: 0) {
            align("left", "alignLeft", tr("fmt_align_left"), format.align)
            align("center", "alignCenter", tr("fmt_align_center"), format.align)
            align("right", "alignRight", tr("fmt_align_right"), format.align)
            align("justify", "alignJustify", tr("doc_justify"), format.align)
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        KitLabel(text: tr("mob_lists"))
        HStack(spacing: 0) {
            wide("bulletList", tr("doc_style_bullets"), "para-bullets", format.bulleted) { editor.toggleList(numbered: false) }
            wide("numberedList", tr("doc_style_numbers"), "para-numbers", format.numbered) { editor.toggleList(numbered: true) }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        HStack(spacing: 0) {
            wide("check", tr("doc_checklist"), "para-checklist", format.checklist) { editor.toggleChecklist() }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        KitLabel(text: tr("doc_line_spacing"))
        KitChoices(items: [(1.0, "1"), (1.15, "1.15"), (1.5, "1.5"), (2.0, "2")],
                   selection: Binding(get: { format.lineSpacing }, set: { editor.setSpacing(line: $0) }), identifier: "para-line")
        KitLabel(text: tr("mob_space_before"))
        KitChoices(items: [(0.0, "0"), (6.0, "6"), (12.0, "12"), (18.0, "18"), (24.0, "24")],
                   selection: Binding(get: { format.spaceBefore }, set: { editor.setSpacing(before: $0) }), identifier: "para-before")
        KitLabel(text: tr("doc_space_after"))
        KitChoices(items: [(0.0, "0"), (6.0, "6"), (12.0, "12"), (18.0, "18"), (24.0, "24")],
                   selection: Binding(get: { format.spaceAfter }, set: { editor.setSpacing(after: $0) }), identifier: "para-after")
        KitLabel(text: tr("mob_indent"))
        HStack(spacing: 0) {
            wide("indentLess", tr("mob_indent_less"), "para-outdent", false) { editor.indent(by: -36) }
            wide("indentMore", tr("mob_indent_more"), "para-indent", false) { editor.indent(by: 36) }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
    }

    static func sizeText(_ size: Double) -> String {
        size.rounded() == size ? String(Int(size)) : String(format: "%.1f", size)
    }

    private func row(_ label: String?, value: String) -> some View {
        HStack {
            if let label { Text(label).font(.subheadline).foregroundStyle(Theme.sub).padding(.trailing, 14) }
            Text(value).font(.body).foregroundStyle(Theme.text).lineLimit(1)
            Spacer()
            KitIcon(name: "next", side: 18).foregroundStyle(Theme.sub)
        }
        .padding(.horizontal, 16)
        .frame(minHeight: 52)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
    }

    private func toggle(_ key: String, _ symbol: String, _ label: String, _ on: Bool) -> some View {
        wide(symbol, label, "sheet-\(key)", on) { editor.toggle(key) }
    }

    private func align(_ value: String, _ symbol: String, _ label: String, _ current: String) -> some View {
        wide(symbol, label, "align-\(value)", current == value) { editor.setAlignment(value) }
    }

    private func wide(_ symbol: String, _ label: String, _ id: String, _ on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            KitIcon(name: symbol, side: 22)
                .frame(maxWidth: .infinity, minHeight: 48)
                .background(on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.corner))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(on ? Theme.onText : Theme.text)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier(id)
    }
}

/// The "+" sheet: a table (rows and columns) or a picture from Photos, inserted after the cursor's paragraph.
struct DocInsertSheet: View {
    let editor: DocEditor
    @Environment(\.dismiss) private var dismiss
    @State private var rows = 3
    @State private var columns = 3
    @State private var photo: PhotosPickerItem?

    var body: some View {
        let accent = Theme.accentText, primary = Theme.text
        KitSheet(title: tr("markup_insert"), primary: tr("markup_insert_table"), primaryIdentifier: "insert-table",
                 closeIdentifier: "insert-close", close: { dismiss() }, action: { editor.insertTable(rows: rows, columns: columns); dismiss() }) {
            PhotosPicker(selection: $photo, matching: .images) {
                HStack(spacing: 16) {
                    KitIcon(name: "picture").foregroundStyle(accent)
                    Text(tr("markup_insert_image")).font(.body).foregroundStyle(primary)
                    Spacer()
                }
                .frame(minHeight: 52)
                .contentShape(Rectangle())
            }
            .accessibilityIdentifier("insert-image")
            KitSheetRow(symbol: "pages", title: tr("doc_page_break"), identifier: "insert-page-break") {
                editor.insertPageBreak()
                dismiss()
            }
            KitSheetRow(symbol: "link", title: tr("doc_link"), subtitle: editor.format.rangeInParagraph ? "" : tr("mob_select_text_first"),
                        identifier: "insert-link") {
                dismiss()
                editor.showLink = true
            }
            .disabled(!editor.format.rangeInParagraph).opacity(editor.format.rangeInParagraph ? 1 : 0.4)
            KitSheetRow(symbol: "comment", title: tr("doc_comment_add"), subtitle: editor.format.rangeInParagraph ? "" : tr("mob_select_text_first"),
                        identifier: "insert-comment") {
                dismiss()
                editor.showComments = true
            }
            .disabled(!editor.format.rangeInParagraph).opacity(editor.format.rangeInParagraph ? 1 : 0.4)
            if editor.format.onTable {
                KitSheetRow(symbol: "table", title: tr("mob_edit_table"), identifier: "insert-edit-table") {
                    dismiss()
                    editor.showTable = true
                }
            }
            KitLabel(text: tr("markup_insert_table"))
            Stepper(value: $rows, in: 1...50) { Text("\(tr("markup_rows")): \(rows)") }.accessibilityIdentifier("table-rows")
            Stepper(value: $columns, in: 1...10) { Text("\(tr("markup_columns")): \(columns)") }.accessibilityIdentifier("table-columns")
        }
        .tint(Theme.accent)
        .onChange(of: photo) { _, item in
            guard let item else { return }
            Task {
                if let data = try? await item.loadTransferable(type: Data.self) { editor.insertImage(data) }
                dismiss()
            }
        }
    }
}
