import SwiftUI
import UIKit
import UniformTypeIdentifiers

/// A Markdown or HTML file edited as its own text, as DOC42 does on the Mac: the Continuous view drawn from the
/// engine's blocks and edited through its commands, and the Text view (the markup in the code editor), switched by
/// the view buttons at the right end of the status bar (⌘2 / ⌘3).
struct MarkupDocumentView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    let file: OpenedFile
    @Bindable var session: MarkupSession
    /// The phone screen (TextScreen) puts the views switch, Undo/Redo and the menu in the kit bars.
    var phone = false
    /// Scrolls the formatted view to a character position (the contents sheet) when `scrollRequest` changes.
    var scrollRequest = 0
    var scrollPosition = 0
    @State var code = CodeEditorController()
    @State private var linkDialog = false
    @State private var linkText = ""
    @State private var linkAddress = ""
    @State private var tableDialog = false
    @State private var tableRows = "3"
    @State private var tableColumns = "3"
    @State private var replaceDialog = false
    @State private var findText = ""
    @State private var replaceText = ""
    @State private var pickingImage = false
    @State private var findRequest = 0
    /// MdCheck: the toast after a task was ticked or cleared in the preview, with Undo.
    @State private var taskToast: Bool?
    @State private var toastTask: Task<Void, Never>?
    @AppStorage("view-markup") private var remembered = ""

    private var views: [DocumentViewMode] { DocumentViewMode.views(ext: file.ext) }
    private var mode: DocumentViewMode { session.showsMarkup ? .text : .continuous }

    private func select(_ view: DocumentViewMode) {
        session.setShowsMarkup(view == .text)
        remembered = view.rawValue
    }

    var body: some View {
        VStack(spacing: 0) {
            if session.showsMarkup {
                CodeEditor(initialText: session.markupDraft ?? session.source, language: session.language,
                           indentUnit: session.markupIndentUnit,
                           controller: code, identifier: "markup-source",
                           onChange: { session.markupDraft = $0 })
                    .id(session.revision)
                    .ignoresSafeArea(.container, edges: .bottom)
            } else {
                // iPad: the format strip under the toolbar, as on the Mac. iPhone: the same bar above the keyboard,
                // with Undo and Hide keyboard at its end (approved 2026-12-08, canvas page 12).
                if sizeClass == .regular {
                    formattingBar
                    Divider()
                }
                FormattedText(session: session, revision: session.revision, findRequest: findRequest,
                              scrollRequest: scrollRequest, scrollPosition: scrollPosition,
                              fail: { model.notify($0, error: true) }, link: openLinkDialog,
                              accessory: sizeClass == .regular ? nil : AnyView(keyboardBar), task: showTaskToast)
                    .ignoresSafeArea(.container, edges: .bottom)
                    .overlay(alignment: .bottom) {
                        if let checked = taskToast {
                            KitToast(text: tr(checked ? "mob_task_done" : "mob_task_undone"), action: tr("editor_undo"), identifier: "task-toast") {
                                session.undo()
                                taskToast = nil
                            }
                            .padding(.bottom, 24)
                            .accessibilityElement(children: .contain)
                            .accessibilityIdentifier("task-toast")
                        }
                    }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if phone {
                if session.showsMarkup { CodeStatusLine(controller: code, facts: TextFiles.facts(language: session.language, settings: session.settings)) }
            } else if session.showsMarkup {
                CodeStatusLine(controller: code, facts: TextFiles.facts(language: session.language, settings: session.settings)) {
                    ViewSwitch(views: views, current: mode, select: select)
                }
            } else {
                let counts = session.counts
                DocumentStatusBar(status: SaveAs.formatName(file.ext) + " · "
                                    + tr("doc_stats", String(counts.words), String(counts.characters), String(counts.paragraphs)),
                                  statusIdentifier: "doc-stats", views: views, current: mode, select: select)
            }
        }
        .onAppear {
            // The last chosen view of Markdown/HTML files.
            if DocumentViewMode.initial(ext: file.ext, remembered: remembered) == .text, !session.showsMarkup { session.setShowsMarkup(true) }
        }
        .modifier(GoToLineAlert(controller: code))
        .onReceive(NotificationCenter.default.publisher(for: .markupFind)) { _ in findRequest += 1 }
        .modifier(MarkupToolbar(shown: !phone, session: session, code: code, undo: undo, redo: redo))
        .alert(session.linkAtSelection == nil ? tr("markup_insert_link") : tr("markup_edit_link"), isPresented: $linkDialog) {
            if session.linkAtSelection == nil {
                TextField(tr("markup_link_text"), text: $linkText).accessibilityIdentifier("link-text")
            }
            TextField("https://", text: $linkAddress)
                .keyboardType(.URL)
                .textInputAutocapitalization(.never)
                .autocorrectionDisabled()
                .accessibilityIdentifier("link-address")
            Button(session.linkAtSelection == nil ? tr("markup_insert") : tr("markup_apply")) { applyLink() }
                .accessibilityIdentifier("link-apply")
            if session.linkAtSelection != nil {
                Button(tr("markup_remove_link"), role: .destructive) { removeLink() }
                    .accessibilityIdentifier("link-remove")
            }
            Button(tr("cancel"), role: .cancel) {}
        } message: {
            Text(tr("markup_link_address"))
        }
        .alert(tr("markup_insert_table"), isPresented: $tableDialog) {
            TextField(tr("markup_rows"), text: $tableRows).keyboardType(.numberPad).accessibilityIdentifier("table-rows")
            TextField(tr("markup_columns"), text: $tableColumns).keyboardType(.numberPad).accessibilityIdentifier("table-columns")
            Button(tr("markup_insert")) { insertTable() }.accessibilityIdentifier("table-insert")
            Button(tr("cancel"), role: .cancel) {}
        } message: {
            Text(tr("markup_rows") + " × " + tr("markup_columns"))
        }
        .alert(tr("text_replace_all"), isPresented: $replaceDialog) {
            TextField(tr("text_find_label"), text: $findText).autocorrectionDisabled().accessibilityIdentifier("replace-find")
            TextField(tr("text_replace"), text: $replaceText).autocorrectionDisabled().accessibilityIdentifier("replace-with")
            Button(tr("text_replace_all")) { replaceAll() }.accessibilityIdentifier("replace-all")
            Button(tr("cancel"), role: .cancel) {}
        }
        .fileImporter(isPresented: $pickingImage, allowedContentTypes: [.image]) { result in
            if case let .success(url) = result { insertImage(url) }
        }
    }

    private var formattingBar: some View {
        FormattingBar(session: session, isHTML: session.isHTML, link: openLinkDialog, image: { pickingImage = true },
                      table: { tableDialog = true }, replace: { replaceDialog = true }, find: { findRequest += 1 },
                      fail: { model.notify($0, error: true) })
    }

    /// The format bar above the keyboard: the formatting commands, then Undo and Hide keyboard.
    private var keyboardBar: some View {
        HStack(spacing: 0) {
            formattingBar
            Divider().frame(height: 24)
            KeyboardBarButton(title: tr("editor_undo"), symbol: "undo", id: "keyboard-undo") { undo() }
            KeyboardBarButton(title: tr("editor_hide_keyboard"), symbol: "down", id: "hide-keyboard") {
                UIApplication.shared.sendAction(#selector(UIResponder.resignFirstResponder), to: nil, from: nil, for: nil)
            }
        }
        .frame(height: 48)
        .background(.bar)
        .overlay(alignment: .top) { Rectangle().fill(Color(.separator)).frame(height: 0.5) }
        .environment(model)
    }

    private func perform(_ command: [String: Any]) {
        do { try session.perform(command) } catch { model.notify(error.engineMessage, error: true) }
    }

    private func undo() {
        if session.showsMarkup, code.canUndo { code.undo() } else { session.undo() }
    }

    private func redo() {
        if session.showsMarkup, code.canRedo { code.redo() } else { session.redo() }
    }

    private func showTaskToast(_ checked: Bool) {
        taskToast = checked
        toastTask?.cancel()
        toastTask = Task {
            try? await Task.sleep(for: .seconds(4))
            if !Task.isCancelled { taskToast = nil }
        }
    }

    private func openLinkDialog() {
        if let link = session.linkAtSelection {
            linkAddress = link.href
            linkText = (session.renderedText as NSString).substring(with: link.range)
        } else {
            linkAddress = ""
            let r = session.selection
            linkText = NSMaxRange(r) <= session.renderedText.utf16.count ? (session.renderedText as NSString).substring(with: r) : ""
        }
        linkDialog = true
    }

    private func applyLink() {
        var address = linkAddress.trimmingCharacters(in: .whitespaces)
        guard !address.isEmpty else { return }
        if !address.hasPrefix("#"), !address.contains(":"), !address.contains("/"), !address.contains("."), address.contains("@") {
            address = "mailto:" + address
        } else if !address.hasPrefix("#"), !address.contains(":"), address.hasPrefix("www.") {
            address = "https://" + address
        }
        let existing = session.linkAtSelection
        let range = existing?.range ?? session.selection
        var command: [String: Any] = ["op": "link", "from": range.location, "to": NSMaxRange(range), "href": address]
        let shown = (session.renderedText as NSString).substring(with: range)
        if existing == nil, !linkText.isEmpty, linkText != shown { command["text"] = linkText }
        perform(command)
    }

    private func removeLink() {
        guard let link = session.linkAtSelection else { return }
        perform(["op": "link", "from": link.range.location, "to": NSMaxRange(link.range), "href": ""])
    }

    private func insertTable() {
        let rows = min(max(Int(tableRows) ?? 3, 1), 100), columns = min(max(Int(tableColumns) ?? 3, 1), 30)
        perform(["op": "table", "at": session.selection.location, "rows": rows, "columns": columns])
    }

    private func replaceAll() {
        guard !findText.isEmpty else { return }
        perform(["op": "replaceAll", "find": findText, "with": replaceText, "matchCase": false])
    }

    /// A picture in the file's folder is referenced by its name; any other picture is embedded as a data: URL
    /// (other apps' folders are not readable by path on iOS).
    private func insertImage(_ url: URL) {
        let scoped = url.startAccessingSecurityScopedResource()
        defer { if scoped { url.stopAccessingSecurityScopedResource() } }
        let alt = url.deletingPathExtension().lastPathComponent
        var src: String
        if let folder = session.folder,
           url.deletingLastPathComponent().standardizedFileURL.path == folder.standardizedFileURL.path {
            src = url.lastPathComponent.addingPercentEncoding(withAllowedCharacters: .urlPathAllowed) ?? url.lastPathComponent
        } else {
            guard let data = try? Data(contentsOf: url) else { return model.notify(tr("file_unreadable"), error: true) }
            let mime = UTType(filenameExtension: url.pathExtension)?.preferredMIMEType ?? "image/png"
            src = "data:\(mime);base64," + data.base64EncodedString()
        }
        perform(["op": "image", "at": session.selection.location, "src": src, "alt": alt])
    }
}

private struct KeyboardBarButton: View {
    let title: String
    let symbol: String
    let id: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Image(suite: symbol).frame(width: 44, height: 44).contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(title)
        .accessibilityIdentifier(id)
    }
}

/// Bold, Italic, Strikethrough, Underline (HTML), Code, paragraph styles, lists, link, picture, table, find.
private struct FormattingBar: View {
    let session: MarkupSession
    let isHTML: Bool
    let link: () -> Void
    let image: () -> Void
    let table: () -> Void
    let replace: () -> Void
    let find: () -> Void
    let fail: (String) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 4) {
                // ⌘B, ⌘I and ⌘U reach the text view (toggleBoldface: ...); the others are shortcuts here.
                toggle("strong", "bold", "markup_bold")
                toggle("emphasis", "italic", "markup_italic")
                toggle("strike", "strikethrough", "markup_strike", "x", [.command, .shift])
                if isHTML { toggle("underline", "underline", "markup_underline") }
                toggle("code", "chevron.left.forwardslash.chevron.right", "markup_code", "c", [.command, .option])
                Divider().frame(height: 24)
                Menu {
                    styleButton(tr("markup_body"), ["style": "paragraph"], "paragraph", "0")
                    styleButton(tr("markup_heading_1"), ["style": "heading", "level": 1], "heading1", "1")
                    styleButton(tr("markup_heading_2"), ["style": "heading", "level": 2], "heading2", "2")
                    styleButton(tr("markup_heading_3"), ["style": "heading", "level": 3], "heading3", "3")
                    styleButton(tr("markup_quote"), ["style": "quote"], "quote", nil)
                } label: {
                    barLabel(tr("markup_style"), symbol: "textformat.size")
                }
                .accessibilityIdentifier("markup-style")
                barButton(tr("markup_bullets"), symbol: "list.bullet", id: "markup-bullets", active: session.currentList == false) {
                    run(["op": "list", "ordered": false])
                }
                barButton(tr("markup_numbers"), symbol: "list.number", id: "markup-numbers", active: session.currentList == true) {
                    run(["op": "list", "ordered": true])
                }
                Divider().frame(height: 24)
                barButton(session.linkAtSelection == nil ? tr("markup_insert_link") : tr("markup_edit_link"), symbol: "link",
                          id: "markup-link", active: session.linkAtSelection != nil, action: link)
                barButton(tr("markup_insert_image"), symbol: "photo", id: "markup-image", action: image)
                barButton(tr("markup_insert_table"), symbol: "tablecells", id: "markup-table", action: table)
                Divider().frame(height: 24)
                barButton(tr("text_find"), symbol: "magnifyingglass", id: "markup-find", action: find)
                barButton(tr("text_replace_all"), symbol: "arrow.left.arrow.right", id: "markup-replace", action: replace)
            }
            .padding(.horizontal, 10)
            .padding(.vertical, 4)
        }
        .background(.bar)
        .accessibilityIdentifier("formatting-bar")
    }

    private func run(_ command: [String: Any]) {
        var command = command
        command["from"] = session.selection.location
        command["to"] = NSMaxRange(session.selection)
        do { try session.perform(command) } catch { fail(error.engineMessage) }
    }

    @ViewBuilder
    private func toggle(_ span: String, _ symbol: String, _ key: String, _ shortcut: Character? = nil,
                        _ modifiers: EventModifiers = .command) -> some View {
        let button = barButton(tr(key), symbol: symbol, id: "markup-\(span)", active: activeSpans.contains(span)) {
            run(["op": "toggle", "span": span])
        }
        if let shortcut { button.keyboardShortcut(KeyEquivalent(shortcut), modifiers: modifiers) } else { button }
    }

    private var activeSpans: Set<String> {
        guard !session.blocks.isEmpty else { return [] }
        let index = session.blockIndex(at: session.selection.location)
        let start = session.starts[index]
        let a = session.selection.location - start, b = NSMaxRange(session.selection) - start
        return Set(session.blocks[index].spans.filter { $0.content[0] <= a && b <= $0.content[1] && $0.content[0] < $0.content[1] }.map(\.kind))
    }

    private func styleButton(_ title: String, _ command: [String: Any], _ style: String, _ key: Character?) -> some View {
        var full = command
        full["op"] = "style"
        let button = Button {
            run(full)
        } label: {
            if session.currentStyle == style { Label(title, suite: "checkmark") } else { Text(title) }
        }
        .accessibilityIdentifier("markup-style-\(style)")
        return Group {
            if let key { button.keyboardShortcut(KeyEquivalent(key), modifiers: [.command, .option]) } else { button }
        }
    }

    private func barButton(_ title: String, symbol: String, id: String, active: Bool = false, action: @escaping () -> Void) -> some View {
        Button(action: action) { barLabel(title, symbol: symbol, active: active) }
            .buttonStyle(.plain)
            .accessibilityLabel(title)
            .accessibilityAddTraits(active ? .isSelected : [])
            .accessibilityIdentifier(id)
    }

    private func barLabel(_ title: String, symbol: String, active: Bool = false) -> some View {
        Image(suite: symbol)
            .font(.body.weight(.medium))
            .frame(minWidth: 40, minHeight: 40)
            .background(active ? Theme.on : Color.clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            .foregroundStyle(active ? Theme.onText : Theme.text)
            .contentShape(Rectangle())
            .accessibilityLabel(title)
    }
}

// MARK: - Formatted text

/// The formatted view: one UITextView whose string is exactly the engine's rendered text (blocks joined with
/// "\n"; table cells of one row shown with tabs, same length), so its positions are the engine's positions.
/// Typing, deleting, pasting, dictation and Return are sent as `replace` commands; the view then shows the
/// engine's blocks again.
/// Undo, Redo and the code menu in the navigation bar (iPad and the shared editor frame; the phone screen has its own).
private struct MarkupToolbar: ViewModifier {
    let shown: Bool
    let session: MarkupSession
    let code: CodeEditorController
    let undo: () -> Void
    let redo: () -> Void

    func body(content: Content) -> some View {
        if shown {
            content.toolbar {
                ToolbarItemGroup(placement: .primaryAction) {
                    Button { undo() } label: { Label(tr("editor_undo"), suite: "arrow.uturn.backward") }
                        .disabled(session.showsMarkup ? !(code.canUndo || session.canUndo) : !session.canUndo)
                        .accessibilityIdentifier("markup-undo")
                    Button { redo() } label: { Label(tr("editor_redo"), suite: "arrow.uturn.forward") }
                        .disabled(session.showsMarkup ? !(code.canRedo || session.canRedo) : !session.canRedo)
                        .accessibilityIdentifier("markup-redo")
                    if session.showsMarkup { CodeViewMenu(controller: code) }
                }
            }
        } else {
            content
        }
    }
}

private struct FormattedText: UIViewRepresentable {
    let session: MarkupSession
    let revision: Int
    let findRequest: Int
    var scrollRequest = 0
    var scrollPosition = 0
    let fail: (String) -> Void
    let link: () -> Void
    /// A bar shown above the keyboard (iPhone).
    var accessory: AnyView? = nil
    /// A task box was tapped and toggled (MdCheck): whether it is now ticked.
    var task: (Bool) -> Void = { _ in }

    func makeCoordinator() -> Coordinator { Coordinator(session: session) }

    func makeUIView(context: Context) -> FormattedTextView {
        let view = FormattedTextView(session: session)
        if let accessory {
            let host = UIHostingController(rootView: accessory)
            host.view.frame = CGRect(x: 0, y: 0, width: 390, height: 48)
            host.view.autoresizingMask = [.flexibleWidth]
            host.view.backgroundColor = .clear
            host.sizingOptions = []
            context.coordinator.accessoryHost = host
            view.inputAccessoryView = host.view
        }
        view.accessibilityIdentifier = "markup-formatted"
        view.delegate = context.coordinator
        view.onSpan = { span in
            context.coordinator.toggle(span, in: view)
        }
        view.onLink = link
        view.onTaskTap = { [weak coordinator = context.coordinator] index in
            guard let coordinator else { return }
            do {
                let checked = try session.toggleTask(index)
                coordinator.render(view)
                coordinator.taskToggled?(checked)
            } catch { coordinator.fail(error.engineMessage) }
        }
        context.coordinator.taskToggled = task
        // Pictures and table columns are laid out for the view's width.
        view.onResize = { [weak view, weak coordinator = context.coordinator] in
            guard let view, let coordinator, session.blocks.contains(where: { block in
                block.style == "table" || block.pieces.contains { $0.src != nil } }) else { return }
            coordinator.render(view)
        }
        context.coordinator.fail = fail
        context.coordinator.render(view)
        return view
    }

    func updateUIView(_ view: FormattedTextView, context: Context) {
        context.coordinator.fail = fail
        context.coordinator.taskToggled = task
        view.onLink = link
        if context.coordinator.shownRevision != revision { context.coordinator.render(view) }
        if context.coordinator.findRequest != findRequest {
            context.coordinator.findRequest = findRequest
            view.becomeFirstResponder()
            view.findInteraction?.presentFindNavigator(showingReplace: false)
        }
        if context.coordinator.scrollRequest != scrollRequest {
            context.coordinator.scrollRequest = scrollRequest
            // The heading's line at the top of the view.
            if let position = view.position(from: view.beginningOfDocument, offset: min(scrollPosition, view.textStorage.length)) {
                let top = view.caretRect(for: position).minY - 12
                let limit = max(0, view.contentSize.height - view.bounds.height + view.adjustedContentInset.bottom)
                view.setContentOffset(CGPoint(x: 0, y: min(max(top, -view.adjustedContentInset.top), limit)), animated: true)
            }
        }
    }

    @MainActor
    final class Coordinator: NSObject, UITextViewDelegate {
        let session: MarkupSession
        var shownRevision = -1
        var shown = ""
        var findRequest = 0
        var scrollRequest = 0
        var fail: (String) -> Void = { _ in }
        var taskToggled: ((Bool) -> Void)?
        var accessoryHost: UIViewController?
        private var rendering = false

        init(session: MarkupSession) { self.session = session }

        func render(_ view: FormattedTextView) {
            rendering = true
            defer { rendering = false }
            let renderer = MarkupRenderer(session: session, width: max(200, view.bounds.width - 32))
            let text = renderer.attributedText()
            shown = text.string
            let selection = session.pendingSelection ?? view.selectedRange
            session.pendingSelection = nil
            let offset = view.contentOffset
            view.textStorage.beginEditing()
            view.textStorage.setAttributedString(text)
            view.textStorage.endEditing()
            let length = view.textStorage.length
            let location = min(selection.location, length)
            view.selectedRange = NSRange(location: location, length: min(selection.length, length - location))
            view.typingAttributes = renderer.typingAttributes(at: location)
            view.setContentOffset(offset, animated: false)
            shownRevision = session.revision
            session.selection = view.selectedRange
        }

        func textViewDidChange(_ textView: UITextView) {
            guard !rendering, let view = textView as? FormattedTextView, view.markedTextRange == nil else { return }
            let current = view.textStorage.string
            let caret = view.selectedRange.location
            guard let edit = TextFiles.diff(old: shown, new: current, caret: caret) else { return }
            // Paragraph separators from paste become paragraphs; the attachment character is not text.
            let typed = edit.text.replacingOccurrences(of: "\u{2029}", with: "\n").replacingOccurrences(of: "\r\n", with: "\n")
            let typing = !typed.contains("\n") && TextFiles.length(typed) <= 2 && edit.to - edit.from <= 2
            do {
                let change = try session.apply(["op": "replace", "from": edit.from, "to": edit.to, "text": typed], typing: typing)
                session.pendingSelection = NSRange(location: change.caret, length: 0)
            } catch {
                fail(error.engineMessage)
                session.pendingSelection = NSRange(location: edit.from, length: 0)
            }
            render(view)
            view.scrollRangeToVisible(view.selectedRange)
        }

        func textViewDidChangeSelection(_ textView: UITextView) {
            guard !rendering else { return }
            session.selection = textView.selectedRange
        }

        func toggle(_ span: String, in view: FormattedTextView) {
            let r = view.selectedRange
            do {
                try session.perform(["op": "toggle", "span": span, "from": r.location, "to": NSMaxRange(r)])
                render(view)
            } catch { fail(error.engineMessage) }
        }
    }
}

extension FormattedTextView: UIGestureRecognizerDelegate {
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                                    shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}

/// The formatted text view: ⌘B/⌘I/⌘U (and the edit menu's B I U) become engine commands, Undo/Redo use the
/// session's source snapshots.
final class FormattedTextView: UITextView {
    let session: MarkupSession
    var onSpan: ((String) -> Void)?
    var onLink: (() -> Void)?
    /// A tap on a task box (the index of the task).
    var onTaskTap: ((Int) -> Void)?
    var onResize: (() -> Void)?
    private var laidOutWidth: CGFloat = 0
    /// The session bumps its revision on Undo/Redo; SwiftUI then redraws the view (FormattedText.updateUIView).
    private lazy var sessionUndo = SessionUndoManager(session: session) {}

    init(session: MarkupSession) {
        self.session = session
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        storage.addLayoutManager(layout)
        super.init(frame: .zero, textContainer: container)
        textContainerInset = UIEdgeInsets(top: 20, left: 16, bottom: 40, right: 16)
        allowsEditingTextAttributes = true
        isFindInteractionEnabled = true
        alwaysBounceVertical = true
        keyboardDismissMode = .interactive
        backgroundColor = .systemBackground
        smartInsertDeleteType = .no
        let tap = UITapGestureRecognizer(target: self, action: #selector(tappedTask(_:)))
        tap.delegate = self
        addGestureRecognizer(tap)
    }

    /// MdCheck: a tap on a task's box (its character in the formatted text, or the one after) toggles it.
    @objc private func tappedTask(_ gesture: UITapGestureRecognizer) {
        guard !session.isHTML, gesture.state == .ended else { return }
        var point = gesture.location(in: self)
        point.x -= textContainerInset.left
        point.y -= textContainerInset.top
        let index = layoutManager.characterIndex(for: point, in: textContainer, fractionOfDistanceBetweenInsertionPoints: nil)
        let glyph = layoutManager.glyphIndexForCharacter(at: index)
        let rect = layoutManager.boundingRect(forGlyphRange: NSRange(location: glyph, length: 1), in: textContainer)
        guard rect.insetBy(dx: -10, dy: -6).contains(point) else { return }
        if let task = session.tasks.firstIndex(where: { Int($0.rendered) == index || Int($0.rendered) + 1 == index }) {
            onTaskTap?(task)
        }
    }

    @available(*, unavailable)
    required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

    override var undoManager: UndoManager? { sessionUndo }

    override func layoutSubviews() {
        super.layoutSubviews()
        guard abs(bounds.width - laidOutWidth) > 1 else { return }
        laidOutWidth = bounds.width
        DispatchQueue.main.async { [weak self] in
            guard let self, self.markedTextRange == nil else { return }
            self.onResize?()
        }
    }

    override func toggleBoldface(_ sender: Any?) { onSpan?("strong") }
    override func toggleItalics(_ sender: Any?) { onSpan?("emphasis") }
    override func toggleUnderline(_ sender: Any?) {
        if session.isHTML { onSpan?("underline") }
    }

    override func canPerformAction(_ action: Selector, withSender sender: Any?) -> Bool {
        if action == #selector(toggleUnderline(_:)) { return session.isHTML }
        return super.canPerformAction(action, withSender: sender)
    }

    override var keyCommands: [UIKeyCommand]? {
        let link = UIKeyCommand(title: tr("markup_insert_link"), action: #selector(linkKey), input: "k", modifierFlags: .command)
        link.wantsPriorityOverSystemBehavior = true
        return [link]
    }

    @objc private func linkKey() { onLink?() }
}

/// Undo/Redo of the formatted view through the session (typing in UITextView registers nothing of its own).
final class SessionUndoManager: UndoManager {
    private let session: MarkupSession
    private let changed: () -> Void

    init(session: MarkupSession, changed: @escaping () -> Void) {
        self.session = session
        self.changed = changed
        super.init()
        disableUndoRegistration()
    }

    override var canUndo: Bool { session.canUndo }
    override var canRedo: Bool { session.canRedo }
    override func undo() { session.undo(); changed() }
    override func redo() { session.redo(); changed() }
    override var undoActionName: String { "" }
    override var redoActionName: String { "" }
}

/// Builds the attributed text of the formatted view from the engine's blocks.
struct MarkupRenderer {
    let session: MarkupSession
    let width: CGFloat

    static let listStep: CGFloat = 28
    static let quoteStep: CGFloat = 18

    var body: UIFont { UIFont.preferredFont(forTextStyle: .body) }

    func font(for block: MarkupBlock) -> UIFont {
        switch block.style {
        case "heading":
            let style: UIFont.TextStyle = [.title1, .title2, .title3, .headline, .subheadline, .footnote][min(max(block.level, 1), 6) - 1]
            let base = UIFont.preferredFont(forTextStyle: style)
            return UIFont(descriptor: base.fontDescriptor.withSymbolicTraits(.traitBold) ?? base.fontDescriptor, size: base.pointSize)
        case "code", "raw":
            return UIFont.monospacedSystemFont(ofSize: body.pointSize - 2, weight: .regular)
        case "table":
            return UIFont.preferredFont(forTextStyle: .subheadline)
        default:
            return body
        }
    }

    func typingAttributes(at position: Int) -> [NSAttributedString.Key: Any] {
        guard !session.blocks.isEmpty else { return [.font: body, .foregroundColor: UIColor.label] }
        let block = session.blocks[session.blockIndex(at: position)]
        return [.font: font(for: block), .foregroundColor: UIColor.label, .paragraphStyle: paragraphStyle(for: block)]
    }

    func paragraphStyle(for block: MarkupBlock) -> NSParagraphStyle {
        let style = NSMutableParagraphStyle()
        let quote = CGFloat(block.quote) * Self.quoteStep
        let lists = CGFloat(block.lists.count)
        let indent = quote + lists * Self.listStep
        style.headIndent = indent
        style.firstLineHeadIndent = indent
        if !block.lists.isEmpty {
            let base = quote + (lists - 1) * Self.listStep
            style.firstLineHeadIndent = block.marker ? base : indent
            style.tabStops = [NSTextTab(textAlignment: .right, location: base + Self.listStep - 8),
                              NSTextTab(textAlignment: .natural, location: indent)]
            style.defaultTabInterval = Self.listStep
        }
        switch block.style {
        case "heading":
            style.paragraphSpacingBefore = block.level <= 2 ? 14 : 10
            style.paragraphSpacing = 6
        case "code", "raw":
            style.paragraphSpacing = 0
            style.lineBreakMode = .byCharWrapping
        case "rule":
            style.alignment = .center
            style.paragraphSpacing = 8
            style.paragraphSpacingBefore = 4
        default:
            style.paragraphSpacing = block.lists.isEmpty ? 10 : 4
        }
        return style
    }

    func attributedText() -> NSAttributedString {
        let result = NSMutableAttributedString()
        for (index, block) in session.blocks.enumerated() {
            if index > 0 {
                let previous = session.blocks[index - 1]
                result.append(NSAttributedString(string: "\n", attributes: [.font: font(for: previous),
                                                                             .paragraphStyle: paragraphStyle(for: previous)]))
            }
            result.append(attributed(block))
        }
        if result.length == 0 {
            return NSAttributedString(string: "", attributes: [.font: body])
        }
        return result
    }

    private func attributed(_ block: MarkupBlock) -> NSAttributedString {
        let font = font(for: block)
        var color = UIColor.label
        if block.quote > 0 { color = .secondaryLabel }
        if block.style == "raw" || block.style == "rule" { color = .secondaryLabel }
        var display = block.text
        if block.style == "table" { display = tableDisplay(block) }
        let text = NSMutableAttributedString(string: display, attributes: [
            .font: font, .foregroundColor: color, .paragraphStyle: paragraphStyle(for: block),
        ])
        let length = text.length
        func clamp(_ r: [Int]) -> NSRange? {
            guard r.count == 2, r[0] >= 0, r[1] <= length, r[0] < r[1] else { return nil }
            return NSRange(location: r[0], length: r[1] - r[0])
        }
        if block.style == "code" {
            text.addAttribute(.backgroundColor, value: UIColor.secondarySystemFill, range: NSRange(location: 0, length: length))
        }
        if block.style == "table" { styleTable(block, text, font) }
        for piece in block.pieces {
            guard let range = clamp(piece.rendered) else { continue }
            if piece.kind == "generated" { text.addAttribute(.foregroundColor, value: UIColor.secondaryLabel, range: range) }
            if piece.src != nil, range.length == 1 {
                text.addAttribute(.attachment, value: attachment(piece.src ?? ""), range: range)
            }
        }
        for span in block.spans {
            guard let range = clamp(span.content) else { continue }
            switch span.kind {
            case "strong": addTrait(.traitBold, text, range)
            case "emphasis": addTrait(.traitItalic, text, range)
            case "strike": text.addAttribute(.strikethroughStyle, value: NSUnderlineStyle.single.rawValue, range: range)
            case "underline": text.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: range)
            case "code":
                text.addAttribute(.font, value: UIFont.monospacedSystemFont(ofSize: font.pointSize * 0.92, weight: .regular), range: range)
                text.addAttribute(.backgroundColor, value: UIColor.secondarySystemFill, range: range)
            case "link":
                text.addAttribute(.foregroundColor, value: UIColor.link, range: range)
                text.addAttribute(.underlineStyle, value: NSUnderlineStyle.single.rawValue, range: range)
            case "superscript", "subscript":
                text.addAttribute(.baselineOffset, value: span.kind == "superscript" ? font.pointSize * 0.35 : -font.pointSize * 0.2, range: range)
                text.addAttribute(.font, value: font.withSize(font.pointSize * 0.75), range: range)
            case "mark":
                text.addAttribute(.backgroundColor, value: UIColor.systemYellow.withAlphaComponent(0.35), range: range)
            default: break
            }
        }
        return text
    }

    private func addTrait(_ trait: UIFontDescriptor.SymbolicTraits, _ text: NSMutableAttributedString, _ range: NSRange) {
        text.enumerateAttribute(.font, in: range) { value, sub, _ in
            guard let font = value as? UIFont else { return }
            let traits = font.fontDescriptor.symbolicTraits.union(trait)
            if let descriptor = font.fontDescriptor.withSymbolicTraits(traits) {
                text.addAttribute(.font, value: UIFont(descriptor: descriptor, size: font.pointSize), range: sub)
            }
        }
    }

    /// Cells of one row separated by tabs instead of "\n" (same length, so positions do not move).
    private func tableDisplay(_ block: MarkupBlock) -> String {
        var units = Array(block.text.utf16)
        let cells = block.cells
        for (i, cell) in cells.enumerated() where i + 1 < cells.count && cells[i + 1].row == cell.row {
            let separator = cell.rendered[1]
            if separator < units.count, units[separator] == 10 { units[separator] = 9 }
        }
        return String(utf16CodeUnits: units, count: units.count)
    }

    /// Column tab stops from the widest cell of each column; the header row bold.
    private func styleTable(_ block: MarkupBlock, _ text: NSMutableAttributedString, _ font: UIFont) {
        let ns = block.text as NSString
        var widths: [Int: CGFloat] = [:]
        for cell in block.cells {
            let r = NSRange(location: cell.rendered[0], length: max(0, cell.rendered[1] - cell.rendered[0]))
            guard NSMaxRange(r) <= ns.length else { continue }
            let w = (ns.substring(with: r) as NSString).size(withAttributes: [.font: font]).width
            widths[cell.column] = max(widths[cell.column] ?? 0, min(w, width * 0.6))
            if cell.header, r.length > 0 { addTrait(.traitBold, text, r) }
        }
        let style = NSMutableParagraphStyle()
        var location: CGFloat = 0
        var stops: [NSTextTab] = []
        for column in 0..<(widths.keys.max() ?? 0) {
            location += (widths[column] ?? 40) + 24
            stops.append(NSTextTab(textAlignment: .natural, location: location))
        }
        style.tabStops = stops
        style.paragraphSpacing = 4
        style.headIndent = CGFloat(block.quote) * Self.quoteStep
        style.firstLineHeadIndent = style.headIndent
        text.addAttribute(.paragraphStyle, value: style, range: NSRange(location: 0, length: text.length))
        text.addAttribute(.backgroundColor, value: UIColor.secondarySystemFill.withAlphaComponent(0.5),
                          range: NSRange(location: 0, length: text.length))
    }

    /// A picture: data: URLs and files readable next to the document are drawn, others show a placeholder.
    private func attachment(_ src: String) -> NSTextAttachment {
        let attachment = NSTextAttachment()
        var image: UIImage?
        if src.hasPrefix("data:"), let comma = src.firstIndex(of: ",") {
            let header = src[..<comma]
            let payload = String(src[src.index(after: comma)...])
            let data = header.hasSuffix(";base64") ? Data(base64Encoded: payload, options: .ignoreUnknownCharacters)
                : payload.removingPercentEncoding.map { Data($0.utf8) }
            image = data.flatMap(UIImage.init(data:))
        } else if let folder = session.folder, !src.contains("://") {
            let path = src.removingPercentEncoding ?? src
            image = (try? Data(contentsOf: folder.appendingPathComponent(path))).flatMap(UIImage.init(data:))
        }
        if let image {
            let maxWidth = max(60, width - 8)
            let scale = min(1, maxWidth / max(image.size.width, 1))
            attachment.image = image
            attachment.bounds = CGRect(x: 0, y: 0, width: image.size.width * scale, height: image.size.height * scale)
        } else {
            attachment.image = UIImage.suite("photo", side: 42)?.withTintColor(.secondaryLabel, renderingMode: .alwaysOriginal)
            attachment.bounds = CGRect(x: 0, y: -6, width: 52, height: 42)
        }
        return attachment
    }
}
