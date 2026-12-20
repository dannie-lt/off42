import SwiftUI
import UIKit

// MARK: - List mode: the clean Markdown list and a note's editor

/// iPad: the notes beside the selected note's editor. iPhone: the notes; a note opens on its own screen.
struct NotListScreen: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    /// iPhone layout. An iPad pane narrower than 640 pt also gets it (the list, then the note on its own screen).
    let compact: Bool

    var body: some View {
        GeometryReader { geo in
            NotListPane(compact: compact || geo.size.width < 640)
        }
    }
}

private struct NotListPane: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    let compact: Bool

    var body: some View {
        if compact {
            list
                .navigationDestination(item: $state.phoneNote) {
                    NotNoteScreen(fileName: $0.id).environmentObject(store).environmentObject(state)
                }
                .safeAreaInset(edge: .bottom) { newButton }
        } else {
            HStack(spacing: 0) {
                list.frame(width: 320)
                Divider()
                if let n = store.note(named: state.listSelection) ?? state.listNotes.first {
                    NotNoteEditor(note: n, compact: false).id(n.fileName)
                } else {
                    ContentUnavailableView {
                        Label { Text(tr("not_no_notes")) } icon: { KitIcon(name: "notes", side: 40) }
                    } description: { Text(tr("not_no_notes_hint")) }
                    .frame(maxWidth: .infinity, maxHeight: .infinity)
                }
            }
        }
    }

    private var selection: Binding<String?>? {
        guard !compact else { return nil }
        return Binding(get: { state.listSelection ?? state.listNotes.first?.fileName }, set: { state.listSelection = $0 })
    }

    private var list: some View {
        let notes = state.listNotes
        return List(selection: selection) {
            ForEach(notes) { n in row(n) }
        }
        .listStyle(.plain)
        .overlay { if notes.isEmpty { empty } }
        .toolbar { listToolbar }
        .accessibilityIdentifier("not-list")
    }

    private var empty: some View {
        ContentUnavailableView {
            Label { Text(tr("not_no_notes")) } icon: { KitIcon(name: "notes", side: 40) }
        } description: { Text(state.search.isEmpty ? tr("not_no_notes_touch") : tr("not_no_results")) }
    }

    @ToolbarContentBuilder
    private var listToolbar: some ToolbarContent {
        if !compact {
            ToolbarItem(placement: .topBarTrailing) {
                Button { state.addCard(.note) } label: { KitIcon(name: "plus", side: 22) }
                    .accessibilityLabel(tr("not_new_note"))
                    .accessibilityIdentifier("not-list-new")
            }
        }
    }

    @ViewBuilder
    private func rowContent(_ n: NotItem) -> some View {
        if compact {
            Button { state.phoneNote = NotNoteRoute(id: n.fileName) } label: { NotListRow(note: n).contentShape(Rectangle()) }
                .foregroundStyle(Theme.text)
        } else {
            NotListRow(note: n)
        }
    }

    private func row(_ n: NotItem) -> some View {
        rowContent(n)
            .tag(n.fileName)
            .accessibilityIdentifier("not-list-row")
            .swipeActions(edge: .trailing) {
                Button(role: .destructive) { store.delete(n) } label: { Label(tr("not_delete"), suite: "trash") }
            }
            .swipeActions(edge: .leading) {
                Button { store.togglePin(n) } label: { Label(n.isPinned ? tr("not_unpin") : tr("not_pin"), suite: "pin") }
                    .tint(Theme.accent)
            }
    }

    private var newButton: some View {
        HStack {
            Spacer()
            KitFAB(symbol: "plus", title: tr("not_kind_note"), identifier: "not-list-new") {
                let n = store.createNote(kind: .note, tint: .none, at: state.viewport.centerWorld,
                                         wall: { if case .wall(let id) = state.filter { return id }; return state.currentWallId }())
                state.phoneNote = NotNoteRoute(id: n.fileName)
            }
        }
    }
}

struct NotListRow: View {
    let note: NotItem

    var body: some View {
        HStack(spacing: 10) {
            RoundedRectangle(cornerRadius: 2)
                .fill(note.tint == .none ? Color.secondary.opacity(0.25) : note.tint.dot)
                .frame(width: 3, height: 36)
            KitIcon(name: note.kind.icon, side: 20).foregroundStyle(Theme.sub)
            VStack(alignment: .leading, spacing: 3) {
                HStack(spacing: 4) {
                    Text(note.title).font(.body.weight(.semibold)).lineLimit(1)
                    Spacer(minLength: 4)
                    if note.isPinned { KitIcon(name: "pin", side: 14).foregroundStyle(Theme.accent) }
                }
                if let sub = subtitle {
                    Text(sub).font(.footnote).foregroundStyle(Theme.sub).lineLimit(1)
                }
            }
        }
        .padding(.vertical, 3)
        .accessibilityElement(children: .combine)
    }

    private var subtitle: String? {
        if let att = note.attachment { return att.sizeText }
        if note.openTasks + note.doneTasks > 0 { return tr("not_n_of_n_done", note.doneTasks, note.openTasks + note.doneTasks) }
        if !note.tags.isEmpty { return note.tags.map { "#\($0)" }.joined(separator: " ") }
        let firstLine = NotFrontMatter.split(note.body).body.split(separator: "\n").map { $0.trimmingCharacters(in: .whitespaces) }
            .first { !$0.isEmpty && !$0.hasPrefix("# ") }
        return firstLine
    }
}

/// iPhone: one note on its own screen.
struct NotNoteScreen: View {
    @EnvironmentObject private var store: NotStore
    let fileName: String

    var body: some View {
        if let n = store.note(named: fileName) {
            NotNoteEditor(note: n, compact: true)
        } else {
            ContentUnavailableView { Label { Text(tr("not_no_notes")) } icon: { KitIcon(name: "notes", side: 40) } }
        }
    }
}

/// A note as Markdown text (Edit) or rendered (Preview), with its kind, colour, pin, file or link.
struct NotNoteEditor: View {
    @EnvironmentObject private var store: NotStore
    @EnvironmentObject private var state: NotState
    @Environment(\.dismiss) private var dismiss
    @Environment(\.openURL) private var openURL
    let note: NotItem
    let compact: Bool
    @State private var text = ""
    @State private var preview = false
    @FocusState private var focused: Bool

    var body: some View {
        VStack(spacing: 0) {
            if !compact { header; Divider() }
            if let att = note.attachment {
                attachmentStrip(att)
                Divider()
            } else if let lu = note.linkURL, let u = URL(string: lu) {
                HStack(spacing: 10) {
                    KitIcon(name: "globe", side: 18).foregroundStyle(.blue)
                    Text(lu).font(.subheadline).foregroundStyle(Theme.sub).lineLimit(1)
                    Spacer()
                    Button(tr("not_open")) { openURL(u) }.font(.subheadline.weight(.semibold))
                }
                .padding(.horizontal, 16).padding(.vertical, 10)
                .background(Color.blue.opacity(0.05))
                Divider()
            }
            if preview {
                rendered
            } else {
                TextEditor(text: $text)
                    .font(.body)
                    .lineSpacing(5)
                    .scrollContentBackground(.hidden)
                    .padding(.horizontal, compact ? 12 : 24).padding(.top, 8)
                    .focused($focused)
                    .tint(Theme.accent)
                    .accessibilityLabel(tr("not_card_text"))
                    .accessibilityIdentifier("not-note-text")
                    .onChange(of: text) { _, v in if v != note.body { store.save(url: note.url, newText: v) } }
            }
        }
        .background(Theme.background)
        .onAppear { text = note.body }
        .onChange(of: note.body) { _, b in if b != text { text = b } }
        .toolbar {
            if compact {
                ToolbarItem(placement: .principal) { modeSwitch.frame(width: 190) }
                ToolbarItem(placement: .topBarTrailing) {
                    if focused {
                        Button { focused = false } label: { Text(tr("done")).fontWeight(.semibold).foregroundStyle(Theme.accentText) }
                    } else {
                        Menu { noteMenu } label: { KitIcon(name: "more", side: 22) }
                            .accessibilityLabel(tr("not_more"))
                            .accessibilityIdentifier("not-note-more")
                    }
                }
            }
            ToolbarItemGroup(placement: .keyboard) { blocks }
        }
        .navigationBarTitleDisplayMode(.inline)
    }

    private var modeSwitch: some View {
        KitSegments(items: [(false, tr("not_edit")), (true, tr("not_preview"))], selection: $preview,
                    identifier: "not-note-mode", segmentIdentifiers: ["not-note-mode-edit", "not-note-mode-preview"])
    }

    /// iPad: kind, colour swatches, Edit/Preview, pin and delete over the text, as on the Mac; a narrow pane keeps
    /// Edit/Preview and puts the rest in More.
    private var header: some View {
        ViewThatFits(in: .horizontal) {
            fullHeader
            HStack {
                modeSwitch.fixedSize()
                Spacer()
                Menu { noteMenu } label: { KitIcon(name: "more", side: 22).frame(width: 36, height: 36) }
                    .accessibilityLabel(tr("not_more"))
                    .accessibilityIdentifier("not-note-more")
            }
            .padding(.horizontal, 18).padding(.vertical, 8)
        }
    }

    private var fullHeader: some View {
        HStack(spacing: 12) {
            Menu {
                ForEach(NotKind.allCases, id: \.self) { k in Button(k.label) { store.setKind(note, kind: k) } }
            } label: {
                HStack(spacing: 4) {
                    KitIcon(name: note.kind.icon, side: 18)
                    Text(note.kind.label).font(.subheadline.weight(.medium))
                }
            }
            .accessibilityLabel(tr("not_card_type"))
            HStack(spacing: 6) {
                ForEach(NotTint.allCases, id: \.self) { t in
                    Button { store.setTint(note, tint: t) } label: {
                        Circle().fill(t.dot).frame(width: 16, height: 16)
                            .overlay(Circle().stroke(note.tint == t ? Theme.text : .clear, lineWidth: 2).padding(-3))
                            .frame(width: 28, height: 28).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(t.title)
                    .accessibilityAddTraits(note.tint == t ? .isSelected : [])
                }
            }
            Spacer()
            modeSwitch.fixedSize()
            Button { store.togglePin(note) } label: {
                Image(suite: "pin", side: 20, solid: note.isPinned).foregroundStyle(note.isPinned ? Theme.accent : Theme.sub)
                    .frame(width: 36, height: 36).contentShape(Rectangle())
            }
            .accessibilityLabel(note.isPinned ? tr("not_unpin") : tr("not_pin"))
            Button(role: .destructive) { delete() } label: {
                KitIcon(name: "trash", side: 20).foregroundStyle(Theme.danger).frame(width: 36, height: 36).contentShape(Rectangle())
            }
            .accessibilityLabel(tr("not_delete_note"))
            .accessibilityIdentifier("not-note-delete")
        }
        .buttonStyle(.plain)
        .padding(.horizontal, 18).padding(.vertical, 8)
    }

    @ViewBuilder
    private var noteMenu: some View {
        Menu {
            ForEach(NotKind.allCases, id: \.self) { k in
                Button { store.setKind(note, kind: k) } label: {
                    if note.kind == k { Label(k.label, suite: "check") } else { Text(k.label) }
                }
            }
        } label: { Label(tr("not_card_type"), suite: note.kind.icon) }
        Menu {
            ForEach(NotTint.allCases, id: \.self) { t in
                Button { store.setTint(note, tint: t) } label: {
                    if note.tint == t { Label(t.title, suite: "check") } else { Text(t.title) }
                }
            }
        } label: { Label(tr("not_color"), suite: "palette") }
        Button { store.togglePin(note) } label: { Label(note.isPinned ? tr("not_unpin") : tr("not_pin"), suite: "pin") }
        NotExportMenu(note: note)
        Divider()
        Button(role: .destructive) { delete() } label: { Label(tr("not_delete_note"), suite: "trash") }
    }

    private func delete() {
        store.delete(note)
        state.listSelection = nil
        if compact { dismiss() }
    }

    private func attachmentStrip(_ att: NotAttachment) -> some View {
        let url = store.fileURL(for: att)
        return HStack(spacing: 12) {
            let t = Theme.fileType(att.fileExtension)
            Text(verbatim: t.text == "{ }" ? String(att.fileExtension.prefix(4)) : t.text)
                .font(.caption.weight(.bold)).foregroundStyle(.white).minimumScaleFactor(0.6)
                .frame(width: 32, height: 38)
                .background(t.color, in: RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous))
            VStack(alignment: .leading, spacing: 2) {
                Text(att.originalName).font(.subheadline.weight(.semibold)).lineLimit(1)
                Text(att.sizeText).font(.caption).foregroundStyle(Theme.sub)
            }
            Spacer()
            Button(tr("not_open")) { state.quickLook = url }
                .buttonStyle(.borderedProminent)
                .buttonBorderShape(.roundedRectangle(radius: Theme.buttonRadius))
                .controlSize(.small)
            ShareLink(item: url) { KitIcon(name: "share", side: 20) }
                .accessibilityLabel(tr("not_share"))
        }
        .padding(.horizontal, 16).padding(.vertical, 10)
        .background(Color.primary.opacity(0.03))
    }

    private var rendered: some View {
        ScrollView {
            VStack(alignment: .leading, spacing: 11) {
                if let att = note.attachment, att.isImage, let img = NotThumbs.image(at: store.fileURL(for: att), maxSide: 900) {
                    Image(uiImage: img).resizable().aspectRatio(contentMode: .fit).frame(maxHeight: 340)
                        .clipShape(RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                }
                let lines = NotFrontMatter.split(text).body.split(separator: "\n", omittingEmptySubsequences: false).map(String.init)
                ForEach(Array(lines.enumerated()), id: \.offset) { idx, line in
                    let t = line.trimmingCharacters(in: .whitespaces)
                    if t.hasPrefix("# ") {
                        Text(String(t.dropFirst(2))).font(.title.bold())
                    } else if t.hasPrefix("## ") {
                        Text(String(t.dropFirst(3))).font(.title3.weight(.semibold)).padding(.top, 6)
                    } else if t.hasPrefix("- [ ] ") || t.hasPrefix("- [x] ") || t.hasPrefix("- [X] ") {
                        let checked = !t.hasPrefix("- [ ] ")
                        Button {
                            store.toggleTaskLine(in: note, lineIndex: idx)
                        } label: {
                            HStack(alignment: .firstTextBaseline, spacing: 8) {
                                Image(suite: "checkCircle", side: 20, solid: checked).foregroundStyle(checked ? Color.green : Theme.accent)
                                Text(notInlineMarkdown(String(t.dropFirst(6)))).strikethrough(checked).multilineTextAlignment(.leading)
                            }
                        }
                        .buttonStyle(.plain)
                        .accessibilityAddTraits(checked ? .isSelected : [])
                    } else if t.hasPrefix("> ") {
                        Text(notInlineMarkdown(String(t.dropFirst(2)))).italic().padding(.leading, 12)
                            .overlay(Rectangle().fill(Theme.accent).frame(width: 3), alignment: .leading)
                    } else if t.hasPrefix("- ") {
                        HStack(alignment: .firstTextBaseline, spacing: 8) { Text(verbatim: "•"); Text(notInlineMarkdown(String(t.dropFirst(2)))) }
                    } else if !t.isEmpty {
                        Text(notInlineMarkdown(t))
                    }
                }
            }
            .font(.body)
            .frame(maxWidth: 740, alignment: .leading)
            .padding(compact ? 20 : 32)
            .frame(maxWidth: .infinity)
        }
        .accessibilityIdentifier("not-note-preview")
    }

    /// Blocks on the keyboard bar, as the Mac's block chips (they go at the end of the note).
    @ViewBuilder
    private var blocks: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 6) {
                chip(tr("not_heading")) { insert("\n# ") }
                chip(tr("not_subheading")) { insert("\n## ") }
                chip(tr("not_task")) { insert("\n- [ ] ") }
                chip(tr("not_list")) { insert("\n- ") }
                chip(tr("not_quote")) { insert("\n> ") }
                chip(tr("not_code")) { insert("\n```\n\n```\n") }
                chip(tr("not_call_link")) {
                    let code = String(UUID().uuidString.prefix(6)).lowercased()
                    insert("\n\(tr("not_com42_call")): https://com.off42.cc/join/note-\(code)\n")
                }
            }
        }
    }

    private func chip(_ title: String, action: @escaping () -> Void) -> some View {
        Button(title, action: action)
            .font(.subheadline.weight(.medium))
            .foregroundStyle(Theme.text)
            .padding(.horizontal, 12).frame(height: 34)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            .buttonStyle(.plain)
    }

    private func insert(_ snippet: String) {
        text += snippet
    }
}
