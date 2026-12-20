import SwiftUI

// DOC42 on a phone, the engine's document calls (2026-12-09): DocComments (list, add on the selection, reply,
// resolve, delete), links on the selection, page breaks, table cell text. Superscript/subscript, spacing and
// checklists are in the "A" sheet (DocFormatSheet). Each change is one engine command and one Undo step.

/// DocComments: the document's comments, threads with their replies; tapping one selects its text.
struct DocCommentsSheet: View {
    let editor: DocEditor
    let close: () -> Void
    @State private var adding = ""
    @State private var replying: UInt64?
    @State private var reply = ""
    @State private var deleting: DocComment?

    private var threads: [(DocComment, [DocComment])] {
        let comments = editor.comments
        return comments.filter { $0.replyTo == nil }.map { root in (root, comments.filter { $0.replyTo == root.id }) }
    }

    var body: some View {
        KitSheet(title: tr("comments"), closeIdentifier: "comments-close", close: close) {
            if editor.canEdit && editor.format.rangeInParagraph {
                KitLabel(text: tr("doc_comment_add"))
                KitField(text: $adding, placeholder: tr("doc_comment_hint"), identifier: "comment-new")
                Button(tr("doc_comment_add")) {
                    editor.addComment(adding)
                    adding = ""
                }
                .buttonStyle(.borderedProminent)
                .disabled(adding.trimmingCharacters(in: .whitespaces).isEmpty)
                .accessibilityIdentifier("comment-add")
            }
            if threads.isEmpty {
                Text(tr("doc_no_comments")).font(.subheadline).foregroundStyle(Theme.sub)
                    .frame(maxWidth: .infinity, minHeight: 80).accessibilityIdentifier("comments-empty")
            }
            ForEach(Array(threads.enumerated()), id: \.offset) { index, thread in
                card(thread.0, replies: thread.1, index: index)
            }
        }
        .tint(Theme.accent)
        .confirmationDialog(tr("mob_comment_delete"), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible) {
            Button(tr("mob_delete"), role: .destructive) {
                if let deleting { editor.deleteComment(deleting.id) }
                deleting = nil
            }
            .accessibilityIdentifier("comment-delete-confirm")
        }
    }

    private func card(_ comment: DocComment, replies: [DocComment], index: Int) -> some View {
        VStack(alignment: .leading, spacing: 8) {
            Button { editor.showComment(comment) } label: {
                VStack(alignment: .leading, spacing: 4) {
                    if !comment.quote.isEmpty {
                        Text("“\(comment.quote)”").font(.footnote).foregroundStyle(Theme.sub).lineLimit(2)
                    }
                    line(comment)
                    ForEach(replies, id: \.id) { line($0).padding(.leading, 14) }
                }
                .frame(maxWidth: .infinity, alignment: .leading)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityElement(children: .combine)
            .accessibilityValue(comment.resolved ? tr("doc_resolved") : "")
            .accessibilityIdentifier("comment-\(index)")
            if editor.canEdit {
                if replying == comment.id {
                    HStack {
                        KitField(text: $reply, placeholder: tr("doc_reply"), identifier: "comment-reply-field")
                        IconButton(symbol: "check", label: tr("doc_reply"), identifier: "comment-reply-send") {
                            editor.replyComment(comment.id, reply)
                            reply = ""
                            replying = nil
                        }
                    }
                }
                HStack(spacing: 16) {
                    Button(tr("doc_reply")) { replying = comment.id; reply = "" }.accessibilityIdentifier("comment-reply-\(index)")
                    Button(comment.resolved ? tr("mob_reopen") : tr("mob_resolve")) { editor.resolveComment(comment.id, !comment.resolved) }
                        .accessibilityIdentifier("comment-resolve-\(index)")
                    Spacer()
                    IconButton(symbol: "trash", label: tr("mob_delete"), identifier: "comment-delete-\(index)") { deleting = comment }
                }
                .font(.subheadline.weight(.semibold))
            }
        }
        .padding(14)
        .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .opacity(comment.resolved ? 0.6 : 1)
    }

    /// The comment's ISO date as the reader's short date and time.
    static func shown(_ iso: String?) -> String {
        guard let iso, !iso.isEmpty else { return "" }
        guard let date = ISO8601DateFormatter().date(from: iso) else { return iso }
        return date.formatted(date: .abbreviated, time: .shortened)
    }

    private func line(_ comment: DocComment) -> some View {
        VStack(alignment: .leading, spacing: 2) {
            Text([comment.author, Self.shown(comment.date)].filter { !$0.isEmpty }.joined(separator: " · "))
                .font(.caption.weight(.semibold)).foregroundStyle(Theme.sub)
            Text(comment.text).font(.subheadline).foregroundStyle(Theme.text)
        }
    }
}

/// The link of the selection: an address (http, https, mailto, tel or #bookmark), Apply, or Remove Link.
struct DocLinkSheet: View {
    let editor: DocEditor
    let close: () -> Void
    @State private var address = ""

    var body: some View {
        KitSheet(title: tr("doc_link"), primary: tr("doc_link_apply"), primaryIdentifier: "link-apply",
                 primaryEnabled: !address.trimmingCharacters(in: .whitespaces).isEmpty, closeIdentifier: "link-close", close: close,
                 action: { if editor.setLink(address.trimmingCharacters(in: .whitespaces)) { close() } }) {
            KitLabel(text: tr("markup_link_address"))
            KitField(text: $address, placeholder: "https://", identifier: "link-address")
                .textInputAutocapitalization(.never).keyboardType(.URL).autocorrectionDisabled()
            if !editor.selectedLink.isEmpty {
                KitSheetRow(symbol: "trash", title: tr("markup_remove_link"), danger: true, identifier: "link-remove") {
                    if editor.setLink(nil) { close() }
                }
            }
        }
        .onAppear { address = editor.selectedLink }
    }
}

/// The text of a table's cells, row by row; Apply writes the changed cells as one step.
struct DocTableSheet: View {
    let editor: DocEditor
    let table: Int
    let close: () -> Void
    @State private var cells: [[String]] = []

    var body: some View {
        KitSheet(title: tr("mob_edit_table"), primary: tr("markup_apply"), primaryIdentifier: "table-apply",
                 closeIdentifier: "table-close", close: close, action: apply) {
            ForEach(cells.indices, id: \.self) { r in
                KitLabel(text: tr("mob_table_row", r + 1))
                ForEach(cells[r].indices, id: \.self) { c in
                    KitField(text: Binding(get: { cells[r][c] }, set: { cells[r][c] = $0 }),
                             placeholder: tr("doc_cell_title", r + 1, c + 1), identifier: "table-cell-\(r)-\(c)")
                }
            }
        }
        .onAppear { cells = editor.document.blocks.indices.contains(table) ? editor.document.blocks[table].rows : [] }
    }

    private func apply() {
        let old = editor.document.blocks.indices.contains(table) ? editor.document.blocks[table].rows : []
        var changed: [(row: Int, column: Int, text: String)] = []
        for (r, row) in cells.enumerated() {
            for (c, text) in row.enumerated() where (old.indices.contains(r) && old[r].indices.contains(c) ? old[r][c] : "") != text {
                changed.append((r, c, text))
            }
        }
        editor.setCells(table: table, changed)
        close()
    }
}
