import SwiftUI

/// Markdown/HTML and plain-text/source files on a phone (MdRead, MdSource, MdToc, TxtCode, TxtPlain, TxtEncoding):
/// the kit app bar (back, name, save state, find, contents, Undo/Redo, More), the
/// Preview | Text segments for Markdown/HTML, the shared editors below. Changes are saved automatically.
struct TextScreen: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    @State private var code = CodeEditorController()
    @State private var contents = false
    @State private var encoding = false
    @State private var scrollRequest = 0
    @State private var scrollPosition = 0

    var body: some View {
        VStack(spacing: 0) {
            if case let .markup(session)? = file.content {
                KitSegments(items: [(false, tr("mob_preview")), (true, tr("view_text"))],
                            selection: Binding(get: { session.showsMarkup }, set: { session.setShowsMarkup($0) }), identifier: "text-view",
                            segmentIdentifiers: ["view-continuous", "view-text"])
                    .padding(.horizontal, 16).padding(.vertical, 8)
                MarkupDocumentView(file: file, session: session, phone: true, scrollRequest: scrollRequest, scrollPosition: scrollPosition,
                                   code: code)
                    .id(file.id)
            } else if case let .text(session)? = file.content {
                TextDocumentView(file: file, session: session, phone: true, controller: code).id("\(file.id)-\(session.revision)")
            }
        }
        .background(Theme.background)
        .kitAppBar(file.name, subtitle: subtitle, nav: .back, navIdentifier: "editor-back", trailingCount: 3,
                   titleValue: file.name, onNav: { model.requestClose(file) }) {
            IconButton(symbol: "search", label: tr("text_find_label"), identifier: "text-find") { find() }
            if let markup {
                IconButton(symbol: "list", label: tr("mob_contents"), identifier: "text-contents") { contents = true }
                    .disabled(headings(markup).isEmpty).opacity(headings(markup).isEmpty ? 0.4 : 1)
            }
            // Markdown keeps three buttons (find, contents, More: the canvas MdRead bar); Undo is in More and the keyboard bar.
            if markup == nil {
                IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "text-undo") { undo() }
                    .disabled(!canUndo).opacity(canUndo ? 1 : 0.4)
            }
            MoreMenu(file: file, extra: {
                if markup != nil {
                    Button { undo() } label: { Label(tr("editor_undo"), suite: "undo") }
                        .disabled(!canUndo).accessibilityIdentifier("markup-undo")
                }
                Button { redo() } label: { Label(tr("editor_redo"), suite: "redo") }
                    .disabled(!canRedo).accessibilityIdentifier(markup != nil ? "markup-redo" : "text-redo")
                if showsCode {
                    Toggle(isOn: $code.wrapsLines) { Label(tr("text_wrap_lines"), suite: "text.word.spacing") }
                        .accessibilityIdentifier("code-wrap")
                    Button { code.goingToLine = true } label: { Label(tr("text_go_to_line"), suite: "number") }
                        .accessibilityIdentifier("menu-go-to-line")
                    Button { code.toggleComment() } label: { Label(tr("text_toggle_comment"), suite: "text.badge.minus") }
                        .accessibilityIdentifier("menu-toggle-comment")
                }
                if case .text? = file.content {
                    Button { encoding = true } label: { Label(tr("mob_encoding_title"), suite: "textformat") }
                        .accessibilityIdentifier("text-encoding")
                }
            })
        }
        .sheet(isPresented: $contents) {
            if let markup {
                ContentsSheet(headings: headings(markup), current: markup.blockIndex(at: markup.selection.location)) { start in
                    contents = false
                    markup.setShowsMarkup(false)
                    scrollPosition = start
                    scrollRequest += 1
                } close: { contents = false }
                .kitSheet([.medium, .large])
            }
        }
        .sheet(isPresented: $encoding) {
            if case let .text(session)? = file.content {
                EncodingSheet(session: session) { encoding = false; model.noteTextEdits(file) }
                    .kitSheet([.height(520), .large])
            }
        }
    }

    private var markup: MarkupSession? { if case let .markup(session)? = file.content { return session } else { return nil } }
    private var showsCode: Bool { markup.map(\.showsMarkup) ?? true }

    private var subtitle: String {
        // The save state, as in DOC42's other screens; the language, encoding and line ending are in the status line
        // at the bottom, so the bar does not repeat (and truncate) them.
        let status = model.statusLine(file, short: true)
        switch file.content {
        case .markup?: return status.isEmpty ? SaveAs.formatName(file.ext) : status
        case let .text(session)?: return status.isEmpty ? session.facts : status
        default: return ""
        }
    }

    private var canUndo: Bool {
        if let markup { return markup.showsMarkup ? (code.canUndo || markup.canUndo) : markup.canUndo }
        return code.canUndo
    }

    private var canRedo: Bool {
        if let markup { return markup.showsMarkup ? (code.canRedo || markup.canRedo) : markup.canRedo }
        return code.canRedo
    }

    private func undo() {
        if let markup, !(markup.showsMarkup && code.canUndo) { markup.undo() } else { code.undo() }
    }

    private func redo() {
        if let markup, !(markup.showsMarkup && code.canRedo) { markup.redo() } else { code.redo() }
    }

    private func find() {
        if let markup, !markup.showsMarkup { NotificationCenter.default.post(name: .markupFind, object: nil) } else { code.find() }
    }

    /// The headings of a Markdown/HTML file with their level and start in the formatted text.
    private func headings(_ session: MarkupSession) -> [ContentsSheet.Heading] {
        session.blocks.indices.compactMap { i in
            let block = session.blocks[i]
            guard block.style == "heading", session.starts.indices.contains(i) else { return nil }
            return ContentsSheet.Heading(index: i, level: block.level, title: block.text, start: session.starts[i])
        }
    }
}

extension Notification.Name {
    /// Opens the system find bar over the formatted Markdown view (the phone app bar's search button).
    static let markupFind = Notification.Name("off42.markup-find")
}

/// MdToc: the headings, indented by level; the current section is tinted; a tap scrolls the preview there.
private struct ContentsSheet: View {
    struct Heading: Identifiable {
        let index: Int
        let level: Int
        let title: String
        let start: Int
        var id: Int { index }
    }

    let headings: [Heading]
    let current: Int
    let go: (Int) -> Void
    let close: () -> Void

    private var currentHeading: Int? { headings.last { $0.index <= current }?.index }

    var body: some View {
        KitSheet(title: tr("mob_contents"), closeIdentifier: "contents-close", close: close) {
            VStack(alignment: .leading, spacing: 2) {
                ForEach(headings) { heading in
                    Button { go(heading.start) } label: {
                        Text(heading.title)
                            .font(heading.level == 1 ? .body.weight(.semibold) : .body)
                            .foregroundStyle(heading.index == currentHeading ? Theme.onText : Theme.text)
                            .lineLimit(2)
                            .frame(maxWidth: .infinity, minHeight: 44, alignment: .leading)
                            .padding(.leading, 12 + CGFloat(max(heading.level - 1, 0)) * 16).padding(.trailing, 12)
                            .background(heading.index == currentHeading ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.corner))
                    }
                    .buttonStyle(.plain)
                    .accessibilityIdentifier("contents-\(heading.index)")
                }
            }
        }
    }
}

/// TxtEncoding: the detected encoding (other encodings are not offered for reading yet: the engine detects it),
/// the line ending and "Save in UTF-8", applied to how the file is written.
private struct EncodingSheet: View {
    let session: TextSession
    let close: () -> Void
    @State private var lineEnding = ""
    @State private var utf8 = false
    @State private var readAs = ""
    @State private var failure: String?

    /// The engine's encodings, the detected one first when it is not among them.
    private var encodings: [String] {
        let all = textEncodings()
        let detected = session.detected.encoding.lowercased()
        return all.contains(detected) ? all : [detected] + all
    }

    var body: some View {
        KitSheet(title: tr("mob_encoding_title"), primary: tr("markup_apply"), primaryIdentifier: "encoding-apply",
                 closeIdentifier: "encoding-close", close: close, action: apply) {
            KitBanner(text: tr("mob_encoding_detected", TextFiles.encodingName(session.detected)))
            if let failure {
                KitBanner(text: failure).accessibilityIdentifier("encoding-failure")
            }
            // TxtEncoding: read the file again as another encoding (a file that was detected wrongly).
            KitLabel(text: tr("mob_encoding_read_as"))
            KitChoices(items: encodings.map { ($0, $0.uppercased()) }, selection: $readAs, identifier: "encoding")
            KitLabel(text: tr("mob_line_ending"))
            KitChoices(items: [("lf", "LF (Mac, Linux)"), ("crlf", "CRLF (Windows)")], selection: $lineEnding, identifier: "line-end")
            KitSwitch(title: tr("mob_save_utf8"), subtitle: tr("mob_save_utf8_sub"), isOn: $utf8, identifier: "encoding-utf8")
                .disabled(readAs == "utf-8")
        }
        .onAppear {
            lineEnding = session.settings.lineEnding.lowercased() == "crlf" ? "crlf" : "lf"
            readAs = session.decodedAs.lowercased()
            utf8 = session.settings.encoding.lowercased() == "utf-8" && readAs != "utf-8"
        }
    }

    private func apply() {
        if readAs != session.decodedAs.lowercased() {
            do {
                try session.reread(as: readAs)
            } catch {
                failure = tr("mob_encoding_failed", readAs.uppercased(), error.engineMessage)
                return
            }
        }
        var settings = session.settings
        settings.lineEnding = lineEnding
        if utf8 {
            settings.encoding = "utf-8"
            settings.bom = false
        } else if readAs == session.detected.encoding.lowercased() {
            settings.encoding = session.detected.encoding
            settings.bom = session.detected.bom
        } else {
            settings.encoding = readAs
            settings.bom = false
        }
        session.settings = settings
        close()
    }
}
