import SwiftUI
import UIKit

// MARK: - A card on the wall (every kind, edited in place)

/// Tap selects (tap a selected card, or double-tap, to edit it in place); drag moves it; touch and hold for its menu.
/// File cards open in Quick Look; link cards open in the browser.
struct NotCard: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    @Environment(\.openURL) private var openURL
    @Environment(\.horizontalSizeClass) private var sizeClass
    let note: NotItem
    let viewport: NotViewport
    let direction: LayoutDirection
    var extraOffset: CGSize = .zero

    @State private var drag: CGSize = .zero
    @State private var dragging = false
    @State private var dragCancelled = false
    @State private var newTask = ""
    @StateObject private var editor = NotCardEditor()

    private var isSticky: Bool { note.kind == .sticky }
    private var isSelected: Bool { state.selected.contains(note.fileName) }
    private var isEditing: Bool { state.editing == note.fileName }
    private var isSource: Bool { state.connectSource == note.fileName }
    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous) }
    private var position: NotPoint { store.wallPositions[note.fileName] ?? NotPoint(x: 64, y: 84) }
    private var ink: Color { isSticky ? Color.black.opacity(0.86) : Theme.text }
    private var softInk: Color { isSticky ? Color.black.opacity(0.66) : Theme.sub }

    private var width: CGFloat {
        switch note.kind {
        case .sticky: return 224
        case .file: return 256
        default: return 268
        }
    }

    var body: some View {
        let highlighted = isSelected || isEditing || isSource
        VStack(alignment: .leading, spacing: 9) {
            if isEditing {
                NotCardTextView(initialText: note.body, editor: editor, sticky: isSticky,
                                onChange: { store.save(url: note.url, newText: $0) },
                                onDone: { state.endEditing() })
                    .frame(minHeight: 60)
            } else {
                header
                content
                tags
            }
        }
        .environment(\.layoutDirection, direction)
        .padding(14)
        .frame(width: width, alignment: .topLeading)
        .frame(minHeight: isSticky ? 168 : nil, alignment: .topLeading)
        .background(isSticky ? note.tint.stickyFill : note.tint.color, in: shape)
        .background(isSticky ? AnyShapeStyle(Color.clear) : AnyShapeStyle(Color(uiColor: .secondarySystemGroupedBackground)), in: shape)
        .overlay(shape.strokeBorder(highlighted ? Theme.accent : note.tint.border, lineWidth: highlighted ? 2 : (isSticky ? 0 : 1)))
        .overlay {
            if state.connectMode {
                shape.fill(isSource ? Color.indigo.opacity(0.14) : Color.indigo.opacity(0.04))
                    .contentShape(shape)
                    .onTapGesture { tapped() }
            }
        }
        .contentShape(.contextMenuPreview, shape)
        .notReportSize(note.fileName)
        .shadow(color: .black.opacity(dragging ? 0.22 : (isSticky ? 0.12 : 0.08)), radius: dragging ? 18 : 8, y: dragging ? 10 : 4)
        .scaleEffect(dragging ? 1.03 : 1)
        .contextMenu { menu }
        .offset(x: position.x + drag.width + extraOffset.width, y: position.y + drag.height + extraOffset.height)
        .onTapGesture(count: 2) {
            guard !state.connectMode, !isEditing else { return }
            if note.kind == .file { state.openFile(note) } else { beginEdit() }
        }
        .onTapGesture { tapped() }
        .gesture(moveGesture, including: isEditing ? .subviews : .all)
        .animation(.spring(duration: 0.25), value: dragging)
        .accessibilityElement(children: .contain)
        .accessibilityLabel(note.title)
        .accessibilityValue(isSelected ? tr("not_selected") : "")
        .accessibilityAction(named: tr("not_edit")) { beginEdit() }
        .accessibilityIdentifier("not-card")
    }

    private var moveGesture: some Gesture {
        DragGesture(minimumDistance: 4, coordinateSpace: .global)
            .onChanged { v in
                if viewport.multiTouch { dragCancelled = true }
                guard !dragCancelled else { drag = .zero; return }
                if !dragging {
                    dragging = true
                    UIImpactFeedbackGenerator(style: .light).impactOccurred()
                    if !isSelected { state.selected = [note.fileName] }
                }
                drag = CGSize(width: v.translation.width / viewport.zoom, height: v.translation.height / viewport.zoom)
            }
            .onEnded { v in
                defer { drag = .zero; dragging = false; dragCancelled = false }
                guard !dragCancelled, !viewport.multiTouch else { return }
                store.setPosition(NotPoint(x: position.x + Double(v.translation.width / viewport.zoom),
                                           y: position.y + Double(v.translation.height / viewport.zoom)), for: note)
            }
    }

    private func tapped() {
        if state.connectMode {
            if let src = state.connectSource, let a = store.note(named: src) {
                if src != note.fileName { store.connect(a, to: note) }
                state.connectSource = nil
                state.connectMode = false
            } else {
                state.connectSource = note.fileName
            }
            return
        }
        guard !isEditing else { return }
        // A second tap on the only selected card edits it (files open instead).
        if isSelected && state.selected.count == 1 {
            if note.kind == .file { state.openFile(note) } else { beginEdit() }
            return
        }
        state.endEditing()
        state.selected = [note.fileName]
        state.listSelection = note.fileName
    }

    private func beginEdit() {
        state.connectMode = false
        state.selected = [note.fileName]
        state.listSelection = note.fileName
        state.editing = note.fileName
    }

    // MARK: Content per kind

    private var header: some View {
        HStack(alignment: .top, spacing: 6) {
            if !isSticky {
                KitIcon(name: note.kind.icon, side: 15)
                    .foregroundStyle(note.kind == .link ? Color.blue : Theme.sub)
                    .padding(.top, 1)
            }
            Text(note.title)
                .font(.system(size: isSticky ? 15.5 : 14.5, weight: .bold))
                .foregroundStyle(ink)
                .lineLimit(2)
            Spacer(minLength: 4)
            if note.isPinned {
                KitIcon(name: "pin", side: 13).foregroundStyle(Theme.accent)
            }
        }
    }

    @ViewBuilder
    private var content: some View {
        let lines = NotFrontMatter.split(note.body).body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
        switch note.kind {
        case .file:
            if let att = note.attachment { fileBody(att) }
        case .link:
            if let lu = note.linkURL {
                Button {
                    if let u = URL(string: lu) { openURL(u) }
                } label: {
                    HStack(spacing: 6) {
                        KitIcon(name: "globe", side: 14).foregroundStyle(.blue)
                        Text(URL(string: lu)?.host ?? lu).font(.system(size: 11.5, weight: .medium)).foregroundStyle(.blue).lineLimit(1)
                        Spacer(minLength: 4)
                        Text(tr("not_open")).font(.system(size: 11, weight: .semibold)).foregroundStyle(.blue)
                            .padding(.horizontal, 8).padding(.vertical, 3)
                            .background(Color.blue.opacity(0.14), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                    }
                    .padding(7)
                    .background(Color.blue.opacity(0.06), in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("not_open_in_browser"))
            }
            preview(lines, max: 4)
        case .checklist:
            let total = note.openTasks + note.doneTasks
            if total > 0 {
                HStack(spacing: 6) {
                    GeometryReader { g in
                        ZStack(alignment: .leading) {
                            RoundedRectangle(cornerRadius: 2).fill(Color.primary.opacity(0.09))
                            RoundedRectangle(cornerRadius: 2).fill(Color.green.opacity(0.85))
                                .frame(width: g.size.width * CGFloat(note.doneTasks) / CGFloat(max(1, total)))
                        }
                    }
                    .frame(height: 5)
                    Text(tr("not_n_of_n", note.doneTasks, total))
                        .font(.system(size: 10.5, weight: .medium).monospacedDigit())
                        .foregroundStyle(Theme.sub)
                }
                .accessibilityElement(children: .combine)
            }
            preview(lines, max: 8)
            TextField(tr("not_add_task"), text: $newTask)
                .font(.system(size: 12.5))
                .submitLabel(.done)
                .onSubmit {
                    store.appendTask(to: note, text: newTask)
                    newTask = ""
                }
                .padding(.horizontal, 8).padding(.vertical, 6)
                .background(Color.primary.opacity(0.05), in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityIdentifier("not-add-task")
        case .sticky:
            preview(lines, max: 6)
        case .note:
            preview(lines, max: 7)
        }
    }

    @ViewBuilder
    private func fileBody(_ att: NotAttachment) -> some View {
        let url = store.fileURL(for: att)
        if att.isImage, let img = NotThumbs.image(at: url) {
            Image(uiImage: img)
                .resizable()
                .aspectRatio(contentMode: .fill)
                .frame(maxWidth: .infinity, minHeight: 110, maxHeight: 150)
                .clipShape(RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityLabel(att.originalName)
        } else {
            HStack(spacing: 10) {
                let t = Theme.fileType(att.fileExtension)
                Text(verbatim: t.text == "{ }" ? String(att.fileExtension.prefix(4)) : t.text)
                    .font(.system(size: 11, weight: .bold))
                    .foregroundStyle(.white)
                    .minimumScaleFactor(0.6)
                    .frame(width: 34, height: 40)
                    .background(t.color, in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                VStack(alignment: .leading, spacing: 2) {
                    Text(att.originalName).font(.system(size: 12, weight: .medium)).lineLimit(2).foregroundStyle(Theme.text)
                    Text(att.sizeText).font(.system(size: 10.5)).foregroundStyle(Theme.sub)
                }
                Spacer(minLength: 0)
            }
            .padding(8)
            .background(Color.primary.opacity(0.045), in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
        }
        HStack(spacing: 6) {
            Button(tr("not_open")) { state.openFile(note) }
                .font(.system(size: 11.5, weight: .semibold))
                .foregroundStyle(Theme.accentText)
                .padding(.horizontal, 10).padding(.vertical, 5)
                .background(Theme.accent.opacity(0.16), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                .accessibilityIdentifier("not-file-open")
            ShareLink(item: url) {
                Text(tr("not_share")).font(.system(size: 11.5, weight: .medium)).foregroundStyle(Theme.sub)
                    .padding(.horizontal, 10).padding(.vertical, 5)
                    .background(Color.primary.opacity(0.06), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            }
        }
        .buttonStyle(.plain)
    }

    @ViewBuilder
    private var tags: some View {
        if !note.tags.isEmpty {
            HStack(spacing: 5) {
                ForEach(note.tags.prefix(3), id: \.self) { tg in
                    Text(verbatim: "#\(tg)")
                        .font(.system(size: 10.5, weight: .medium))
                        .foregroundStyle(softInk)
                        .padding(.horizontal, 6).padding(.vertical, 2)
                        .background(Color.primary.opacity(0.07), in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
                }
            }
        }
    }

    private func preview(_ lines: [String], max count: Int) -> some View {
        VStack(alignment: .leading, spacing: 5) {
            ForEach(Array(lines.enumerated().prefix(count)), id: \.offset) { idx, raw in
                let t = raw.trimmingCharacters(in: .whitespaces)
                if t.hasPrefix("# ") || t.isEmpty || (note.kind == .link && (t.hasPrefix("https://") || t.hasPrefix("http://"))) {
                    EmptyView()
                } else if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                    let checked = !t.hasPrefix("- [ ] ")
                    Button { store.toggleTaskLine(in: note, lineIndex: idx) } label: {
                        HStack(alignment: .top, spacing: 6) {
                            Image(suite: "checkCircle", side: 15, solid: checked)
                                .foregroundStyle(checked ? Color.green : Theme.accent)
                            Text(notInlineMarkdown(String(t.dropFirst(6))))
                                .font(.system(size: 12.5))
                                .strikethrough(checked)
                                .foregroundStyle(checked ? softInk : ink)
                                .lineLimit(2)
                                .multilineTextAlignment(.leading)
                        }
                        .contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(checked ? .isSelected : [])
                    .accessibilityIdentifier("not-task")
                } else if t.hasPrefix("## ") {
                    Text(notInlineMarkdown(String(t.dropFirst(3)))).font(.system(size: 13, weight: .semibold)).foregroundStyle(ink)
                } else {
                    Text(notInlineMarkdown(t))
                        .font(.system(size: isSticky ? 13.5 : 12.5))
                        .foregroundStyle(isSticky ? Color.black.opacity(0.78) : Theme.sub)
                        .lineLimit(3)
                }
            }
        }
    }

    // MARK: Menu (touch and hold)

    @ViewBuilder
    private var menu: some View {
        if note.kind == .file, note.attachment != nil {
            Button { state.openFile(note) } label: { Label(tr("not_open"), suite: "eye") }
        }
        if note.kind == .link, let lu = note.linkURL, let u = URL(string: lu) {
            Button { openURL(u) } label: { Label(tr("not_open_in_browser"), suite: "globe") }
        }
        Button { beginEdit() } label: { Label(tr("not_edit"), suite: "rename") }
        Button {
            state.listSelection = note.fileName
            state.endEditing()
            state.style = .list
            state.filter = .wall(state.currentWallId)
            if sizeClass != .regular {
                let route = NotNoteRoute(id: note.fileName)
                DispatchQueue.main.async { state.phoneNote = route }
            }
        } label: { Label(tr("not_open_in_list"), suite: "list") }
        Button {
            state.connectMode = true
            state.connectSource = note.fileName
        } label: { Label(tr("not_connect"), suite: "line") }
        Divider()
        Menu {
            ForEach(NotTint.allCases, id: \.self) { t in
                Button { store.setTint(note, tint: t) } label: {
                    if note.tint == t { Label(t.title, suite: "check") } else { Text(t.title) }
                }
            }
        } label: { Label(tr("not_color"), suite: "palette") }
        let others = store.walls.filter { $0.id != state.currentWallId }
        if !others.isEmpty {
            Menu {
                ForEach(others) { w in
                    Button(w.title) {
                        store.moveNote(note, toWall: w.id)
                        state.selected.remove(note.fileName)
                    }
                }
            } label: { Label(tr("not_move_to_wall"), suite: "frame") }
        }
        Button { store.togglePin(note) } label: { Label(note.isPinned ? tr("not_unpin") : tr("not_pin"), suite: "pin") }
        if let att = note.attachment {
            ShareLink(item: store.fileURL(for: att)) { Label(tr("not_share"), suite: "share") }
        } else {
            NotExportMenu(note: note)
        }
        Divider()
        Button(role: .destructive) {
            if isEditing { state.endEditing() }
            state.selected.remove(note.fileName)
            store.delete(note)
        } label: { Label(tr("not_delete"), suite: "trash") }
    }
}

// MARK: - A group frame on the wall

/// A tinted frame with a label. Drag the label to move the frame with its cards, drag the corner to resize it,
/// double-tap the name to rename it. The inside lets touches through to the wall, so it can be panned.
struct NotGroupView: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    let group: NotGroup
    let viewport: NotViewport
    let direction: LayoutDirection
    let count: Int
    var liveDelta: CGSize
    var onDrag: (CGSize?) -> Void

    @State private var resize: CGSize = .zero
    @State private var draft = ""
    @FocusState private var titleFocused: Bool

    private var renaming: Bool { state.editingGroup == group.id }
    private var shape: RoundedRectangle { RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous) }

    var body: some View {
        let w = max(280, group.width + resize.width)
        let h = max(200, group.height + resize.height)
        ZStack(alignment: .topLeading) {
            shape.fill(group.tint.groupFill)
                .overlay(shape.strokeBorder(group.tint.border, lineWidth: 1))
                .frame(width: w, height: h)
                .allowsHitTesting(false)
            label.environment(\.layoutDirection, direction)
            KitIcon(name: "resize", side: 14)
                .foregroundStyle(Theme.sub)
                .frame(width: 44, height: 44)
                .contentShape(Rectangle())
                .offset(x: w - 44, y: h - 44)
                .gesture(
                    DragGesture(minimumDistance: 2, coordinateSpace: .global)
                        .onChanged { v in
                            guard !viewport.multiTouch else { return }
                            resize = CGSize(width: v.translation.width / viewport.zoom, height: v.translation.height / viewport.zoom)
                        }
                        .onEnded { v in
                            let r = resize
                            resize = .zero
                            guard !viewport.multiTouch else { return }
                            _ = v
                            store.resizeGroup(id: group.id, newWidth: group.width + r.width, newHeight: group.height + r.height)
                        }
                )
                .accessibilityLabel(tr("not_resize_group"))
                .accessibilityIdentifier("not-group-resize")
        }
        .offset(x: group.x + liveDelta.width, y: group.y + liveDelta.height)
        .onAppear { if renaming { beginRename() } }
        .onChange(of: renaming) { _, now in if now { beginRename() } }
    }

    private var label: some View {
        HStack(spacing: 7) {
            RoundedRectangle(cornerRadius: 2.5).fill(group.tint.dot).frame(width: 9, height: 9)
            if renaming {
                TextField(tr("not_group_name"), text: $draft)
                    .font(.system(size: 13.5, weight: .semibold))
                    .frame(maxWidth: 240)
                    .focused($titleFocused)
                    .submitLabel(.done)
                    .onSubmit { commit() }
                    .onChange(of: titleFocused) { _, f in if !f && renaming { commit() } }
                    .accessibilityIdentifier("not-group-name")
            } else {
                Text(group.title).font(.system(size: 13.5, weight: .semibold)).foregroundStyle(Theme.text)
                Text(verbatim: "· \(count)").font(.system(size: 12.5)).foregroundStyle(Theme.sub)
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 10)
        .contentShape(Rectangle())
        .onTapGesture(count: 2) { state.editingGroup = group.id }
        .gesture(
            DragGesture(minimumDistance: 3, coordinateSpace: .global)
                .onChanged { v in
                    guard !viewport.multiTouch, !renaming else { return }
                    onDrag(CGSize(width: v.translation.width / viewport.zoom, height: v.translation.height / viewport.zoom))
                }
                .onEnded { _ in onDrag(nil) }
        )
        .contextMenu {
            Button { state.editingGroup = group.id } label: { Label(tr("not_rename_dots"), suite: "rename") }
            Menu {
                ForEach(NotTint.allCases, id: \.self) { t in
                    Button { store.setGroupTint(id: group.id, tint: t) } label: {
                        if group.tint == t { Label(t.title, suite: "check") } else { Text(t.title) }
                    }
                }
            } label: { Label(tr("not_color"), suite: "palette") }
            Divider()
            Button(role: .destructive) { store.deleteGroup(id: group.id) } label: { Label(tr("not_delete_group"), suite: "trash") }
        }
        .accessibilityElement(children: renaming ? .contain : .combine)
        .accessibilityLabel(group.title)
        .accessibilityHint(tr("not_group_hint"))
        .accessibilityAction(named: tr("not_rename")) { state.editingGroup = group.id }
        .accessibilityIdentifier("not-group")
    }

    private func beginRename() {
        draft = group.title
        DispatchQueue.main.async { titleFocused = true }
    }

    private func commit() {
        store.renameGroup(id: group.id, title: draft)
        if state.editingGroup == group.id { state.editingGroup = nil }
        titleFocused = false
    }
}

// MARK: - The card's text, edited in place, with the format bar on the keyboard

/// The text view of the card being edited and its selection, for the format bar.
@MainActor
final class NotCardEditor: ObservableObject {
    weak var textView: UITextView?

    /// Applies a Markdown edit to the selection through the text view (undoable; the card saves).
    func apply(_ edit: (String, NSRange) -> (String, NSRange)) {
        guard let tv = textView else { return }
        let (text, sel) = edit(tv.text, tv.selectedRange)
        guard text != tv.text else { return }
        let full = tv.textRange(from: tv.beginningOfDocument, to: tv.endOfDocument)
        if let full { tv.replace(full, withText: text) }
        tv.selectedRange = sel
    }
}

struct NotCardTextView: UIViewRepresentable {
    let initialText: String
    let editor: NotCardEditor
    var sticky: Bool
    var onChange: (String) -> Void
    var onDone: () -> Void

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> UITextView {
        let tv = UITextView()
        tv.isScrollEnabled = false
        tv.backgroundColor = .clear
        tv.font = .systemFont(ofSize: 14)
        tv.textColor = sticky ? UIColor.black.withAlphaComponent(0.86) : .label
        tv.tintColor = UIColor(Theme.accent)
        tv.textContainerInset = UIEdgeInsets(top: 2, left: 0, bottom: 2, right: 0)
        tv.textContainer.lineFragmentPadding = 0
        tv.smartQuotesType = .no
        tv.smartDashesType = .no
        tv.autocapitalizationType = .sentences
        tv.text = initialText
        tv.delegate = context.coordinator
        tv.accessibilityLabel = tr("not_card_text")
        tv.accessibilityIdentifier = "not-card-editor"
        tv.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        editor.textView = tv
        let bar = UIHostingController(rootView: NotFormatBar(editor: editor, onDone: onDone))
        bar.view.backgroundColor = .clear
        bar.view.frame = CGRect(x: 0, y: 0, width: UIScreen.main.bounds.width, height: 50)
        bar.view.autoresizingMask = [.flexibleWidth]
        context.coordinator.bar = bar
        tv.inputAccessoryView = bar.view
        // A new card starts with its title selected, so typing names it.
        let ns = initialText as NSString
        if initialText.hasPrefix("# ") {
            let first = ns.lineRange(for: NSRange(location: 0, length: 0))
            let len = max(0, first.length - 2 - (ns.substring(with: first).hasSuffix("\n") ? 1 : 0))
            tv.selectedRange = NSRange(location: 2, length: len)
        }
        DispatchQueue.main.async { tv.becomeFirstResponder() }
        return tv
    }

    func updateUIView(_ uiView: UITextView, context: Context) { context.coordinator.parent = self }

    func sizeThatFits(_ proposal: ProposedViewSize, uiView: UITextView, context: Context) -> CGSize? {
        let w = proposal.width ?? 240
        let h = uiView.sizeThatFits(CGSize(width: w, height: .greatestFiniteMagnitude)).height
        return CGSize(width: w, height: min(520, max(60, h)))
    }

    static func dismantleUIView(_ uiView: UITextView, coordinator: Coordinator) { uiView.resignFirstResponder() }

    final class Coordinator: NSObject, UITextViewDelegate {
        var parent: NotCardTextView
        var bar: UIHostingController<NotFormatBar>?
        init(_ parent: NotCardTextView) { self.parent = parent }

        func textViewDidChange(_ textView: UITextView) {
            parent.onChange(textView.text)
            textView.invalidateIntrinsicContentSize()
        }
    }
}

/// The format bar on the keyboard while a card is edited: text style, bold, italic, list, task, tag, Done.
struct NotFormatBar: View {
    let editor: NotCardEditor
    let onDone: () -> Void

    var body: some View {
        HStack(spacing: 2) {
            Menu {
                Button(tr("not_body_text")) { editor.apply { NotMarkdownEdit.heading($0, $1, level: 0) } }
                Button(tr("not_heading")) { editor.apply { NotMarkdownEdit.heading($0, $1, level: 1) } }
                Button(tr("not_subheading")) { editor.apply { NotMarkdownEdit.heading($0, $1, level: 2) } }
            } label: {
                KitIcon(name: "textFormat", side: 22).frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .accessibilityLabel(tr("not_text_style"))
            .accessibilityIdentifier("not-format-style")
            tool("bold", tr("not_bold"), "not-format-bold") { editor.apply { NotMarkdownEdit.wrap($0, $1, left: "**", right: "**") } }
            tool("italic", tr("not_italic"), "not-format-italic") { editor.apply { NotMarkdownEdit.wrap($0, $1, left: "*", right: "*") } }
            tool("bulletList", tr("not_list"), "not-format-list") { editor.apply { NotMarkdownEdit.prefixLines($0, $1, prefix: "- ") } }
            tool("checkCircle", tr("not_task"), "not-format-task") { editor.apply { NotMarkdownEdit.prefixLines($0, $1, prefix: "- [ ] ") } }
            tool("tag", tr("not_tag"), "not-format-tag") { editor.apply { NotMarkdownEdit.tag($0, $1) } }
            Spacer(minLength: 4)
            Button(action: onDone) { Text(tr("done")).font(.body.weight(.semibold)).padding(.horizontal, 12).frame(height: 44) }
                .foregroundStyle(Theme.accentText)
                .accessibilityIdentifier("not-format-done")
        }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.text)
        .padding(.horizontal, 6)
        .frame(height: 50)
        .frame(maxWidth: .infinity)
        .background(.bar)
        .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
    }

    private func tool(_ icon: String, _ title: String, _ id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) { KitIcon(name: icon, side: 22).frame(width: 44, height: 44).contentShape(Rectangle()) }
            .accessibilityLabel(title)
            .accessibilityIdentifier(id)
    }
}
