import Observation
import SwiftUI
import UIKit

/// What the selection looks like, for the keyboard bar and the format sheet.
struct CurrentFormat: Equatable {
    var bold = false
    var italic = false
    var underline = false
    var strike = false
    var size: Double = 12
    var font = ""
    var color: String?
    var highlight: String?
    var style = "normal"
    var align = "left"
    var bulleted = false
    var numbered = false
    /// "superscript", "subscript" or nil.
    var position: String?
    /// The paragraph is a checklist item.
    var checklist = false
    var spaceBefore: Double = 0
    var spaceAfter: Double = 0
    var lineSpacing: Double = 1
    /// The selection lies in one paragraph and is not empty (comments and links need one).
    var rangeInParagraph = false
    /// The caret is on a table.
    var onTable = false
}

/// DOC42's phone editor (approved 2026-12-08 sketch): the document reflowed in large text in one native text view,
/// read first and typed into after the pencil. Typing, Return, deleting across paragraphs and pasting go to the
/// engine's edit session as edit42 commands at once; formatting applies to the selection (or to the next typed text
/// when nothing is selected) and to the selected paragraphs. The session is saved into the file shortly after typing
/// pauses and after each command: each save is one step of the file's Undo history and is written in place.
@MainActor
@Observable
final class DocEditor: NSObject, UITextViewDelegate, PendingFileEditor {
    private(set) var document = RichDocument()
    var editing = false
    var format = CurrentFormat()
    var failure: String?
    var canEdit = false
    var showFormat = false
    var showInsert = false
    var wordCount = 0
    /// Find in the kit search bar (DocFind): the query, its matches in the text and the current one.
    var finding = false
    var findQuery = ""
    private(set) var findMatches: [NSRange] = []
    private(set) var findIndex = 0
    /// Bumped when the text is rebuilt, so SwiftUI redraws what depends on it.
    private(set) var revision = 0
    /// DocComments: the document's comments (engine `comments()`), read after each change.
    private(set) var comments: [DocComment] = []
    /// Printed pages of the current state (engine `pageCount()`, the same layout as Save As PDF).
    private(set) var pageCount: Int?
    var showComments = false
    var showLink = false
    var showTable = false

    @ObservationIgnored private(set) var fileID = 0
    @ObservationIgnored private var ext = ""
    @ObservationIgnored private weak var model: AppModel?
    @ObservationIgnored private var session: EditSession?
    @ObservationIgnored private var ranges: [NSRange] = []
    @ObservationIgnored private var loadedBytes: Data?
    private var saves = EditorSaveQueue()
    var dirty: Bool { saves.dirty }
    var hasPendingChanges: Bool { dirty }
    @ObservationIgnored private var pendingMarks: [String: Any] = [:]
    @ObservationIgnored private var typedCaret: Int?
    private let images = EditorImageCache(mebibytes: 32)
    @ObservationIgnored weak var textView: DocTextView?
    var hasSession: Bool { session != nil }
    /// The selection in the current text view, carried to the one a live width change puts in its place (`reattach`).
    @ObservationIgnored var carriedSelection: NSRange?
    @ObservationIgnored private var builtWidth: CGFloat = 0

    /// How long typing may pause before the session is written into the file.
    nonisolated static let saveDelay: Duration = .milliseconds(900)

    // MARK: Loading

    /// Opens the file's bytes in an edit session unless they are the ones this editor wrote.
    func load(_ file: OpenedFile, model: AppModel) async {
        self.model = model
        fileID = file.id
        ext = file.ext.lowercased()
        guard file.bytes != loadedBytes else { return }
        let bytes = file.bytes, ext = ext
        do {
            let (session, json) = try await Engine.run { () -> (EditSession, String) in
                let session = try documentSessionOpen(bytes: bytes, ext: ext)
                session.useFileHistory()
                return (session, try session.snapshot(optionsJson: ""))
            }
            guard !Task.isCancelled, !dirty, fileID == file.id, model.files.first(where: { $0.id == file.id })?.bytes == bytes else { return }
            self.session = session
            loadedBytes = bytes
            images.removeAll()
            pendingMarks = [:]
            saves = EditorSaveQueue()
            failure = nil
            apply(snapshot: json, keepSelection: true)
            canEdit = ["docx", "odt", "rtf"].contains(ext) && document.editable
                && (FileStore.savesInPlace(file) || (file.url == nil && SaveAs.savesInOwnFormat(file.ext)))
            if !canEdit && editing { endEditing() }
        } catch {
            failure = error.engineMessage
            canEdit = false
        }
    }

    private func apply(snapshot json: String, keepSelection: Bool, caret: (UInt64, Int)? = nil) {
        document = RichDocument.parse(json)
        wordCount = document.words
        comments = (try? session?.comments()) ?? []
        countPages()
        rebuild(keepSelection: keepSelection, caret: caret)
    }

    /// Lays the text out again from the document (after structural edits, formatting and loading).
    func rebuild(keepSelection: Bool = true, caret: (UInt64, Int)? = nil) {
        guard let textView else { return }
        let width = max(textView.bounds.width - textView.textContainerInset.left - textView.textContainerInset.right - 10, 100)
        builtWidth = textView.bounds.width
        let old = textView.selectedRange
        let offset = textView.contentOffset
        // Marks chosen for the next typed text survive a relayout that keeps the caret (a panel opening or closing
        // changes the page width).
        let marks = pendingMarks
        let (text, ranges) = DocLayout.build(document, width: width) { [weak self] id in self?.image(id) }
        self.ranges = ranges
        textView.attributedText = text
        textView.markers = markers()
        textView.checks = Dictionary(uniqueKeysWithValues: document.blocks.enumerated().compactMap { i, b in b.checked.map { (i, $0) } })
        if let caret, let location = location(id: caret.0, offset: caret.1) {
            textView.selectedRange = NSRange(location: location, length: 0)
        } else if keepSelection {
            let location = min(old.location, text.length)
            textView.selectedRange = NSRange(location: location, length: min(old.length, text.length - location))
        }
        textView.setContentOffset(offset, animated: false)
        if caret == nil, keepSelection, old.length == 0, textView.selectedRange == old { pendingMarks = marks }
        if caret != nil { textView.scrollRangeToVisible(textView.selectedRange) }
        textView.setNeedsLayout()
        revision += 1
        readFormat()
    }

    /// Draws the session's current text into a new text view (a live width change swaps the screen's text view; typed
    /// text is already in the session, not yet in `document`).
    func reattach() {
        let carried = carriedSelection  // laying out moves the new view's selection (and this record) first
        guard let session, let json = try? session.snapshot(optionsJson: "") else { rebuild(); return }
        apply(snapshot: json, keepSelection: true)
        if let carried, let textView {
            let location = min(carried.location, textView.textStorage.length)
            textView.selectedRange = NSRange(location: location, length: min(carried.length, textView.textStorage.length - location))
        }
    }

    /// Lays out again when the width changed (pictures and tables fit the width).
    func widthChanged() {
        guard let textView, abs(textView.bounds.width - builtWidth) > 1, !document.blocks.isEmpty else { return }
        rebuild()
    }

    private func image(_ id: UInt64) -> UIImage? {
        if let image = images[String(id)] { return image }
        guard let data = try? session?.image(id: id), let image = UIImage(data: data) else { return nil }
        images[String(id)] = image
        return image
    }

    /// List markers ("•", "1.") of each list paragraph, by block index.
    private func markers() -> [Int: String] {
        var result: [Int: String] = [:]
        var counters: [Int: [Int: Int]] = [:]
        for (i, block) in document.blocks.enumerated() where block.kind == .paragraph {
            let numbered = block.list?.numbered ?? (block.style == "numbered_list")
            let bulleted = block.list != nil || block.style == "bullet_list" || block.style == "numbered_list"
            guard bulleted else { continue }
            let list = block.list?.id ?? -1, level = block.list?.level ?? 0
            var levels = counters[list] ?? [:]
            levels = levels.filter { $0.key <= level }
            levels[level, default: 0] += 1
            counters[list] = levels
            result[i] = numbered ? "\(levels[level] ?? 1)." : (level % 2 == 0 ? "\u{2022}" : "\u{25E6}")
        }
        return result
    }

    /// Counts the printed pages shortly after a change (the layout is the PDF's, so it is not run on every key).
    @ObservationIgnored private var countTask: Task<Void, Never>?
    private func countPages() {
        countTask?.cancel()
        guard let session else { return }
        countTask = Task { [weak self] in
            try? await Task.sleep(for: .milliseconds(500))
            guard !Task.isCancelled else { return }
            if let count = try? await Engine.run({ try session.pageCount() }) { self?.pageCount = Int(count) }
        }
    }

    // MARK: Positions

    private var storage: NSString { (textView?.textStorage.string ?? "") as NSString }

    /// Block index and Unicode-scalar offset of a UTF-16 location.
    private func position(_ location: Int) -> (block: Int, offset: Int)? {
        guard !ranges.isEmpty else { return nil }
        let text = storage
        for (i, range) in ranges.enumerated() where location <= range.location + range.length {
            if location < range.location { return (i, 0) }
            let prefix = text.substring(with: NSRange(location: range.location, length: location - range.location))
            return (i, prefix.unicodeScalars.count)
        }
        let last = ranges.count - 1
        return (last, text.substring(with: ranges[last]).unicodeScalars.count)
    }

    private func location(id: UInt64, offset: Int) -> Int? {
        guard let i = document.blocks.firstIndex(where: { $0.id == id }), i < ranges.count else { return nil }
        let block = storage.substring(with: ranges[i])
        var utf16 = 0, scalars = 0
        for scalar in block.unicodeScalars {
            if scalars == offset { break }
            utf16 += scalar.utf16.count
            scalars += 1
        }
        return ranges[i].location + utf16
    }

    private func pos(_ p: (block: Int, offset: Int)) -> [String: Any] { ["id": document.blocks[p.block].id, "offset": p.offset] }

    private func isParagraph(_ block: Int) -> Bool { document.blocks.indices.contains(block) && document.blocks[block].kind == .paragraph }

    /// The paragraph blocks the selection touches.
    private func selectedParagraphs() -> [Int] {
        guard let textView, let a = position(textView.selectedRange.location),
              let b = position(textView.selectedRange.location + textView.selectedRange.length) else { return [] }
        return (a.block...max(a.block, b.block)).filter(isParagraph)
    }

    // MARK: Typing

    func textView(_ textView: UITextView, shouldChangeTextIn range: NSRange, replacementText text: String) -> Bool {
        guard editing, canEdit, let a = position(range.location), let b = position(range.location + range.length) else { return false }
        // Pictures and tables: deleting one removes it; nothing is typed into them here.
        if !isParagraph(a.block) || !isParagraph(b.block) {
            if text.isEmpty, a.block == b.block || (b.block == a.block + 1 && b.offset == 0 && isParagraph(b.block)) {
                let target = isParagraph(a.block) ? b.block : a.block
                guard !isParagraph(target) else { return false }
                structural(["command": "remove_object", "id": document.blocks[target].id], caretAt: nil)
            }
            return false
        }
        if text == "\n" {
            var command: [String: Any] = ["command": "split_paragraph", "at": pos(a)]
            if range.length > 0 { command["to"] = pos(b) }
            structural(command, caretAt: nil)
            return false
        }
        if text.contains("\n") || text.contains("\r") || a.block != b.block {
            let clean = text.replacingOccurrences(of: "\r\n", with: "\n").replacingOccurrences(of: "\r", with: "\n")
            if clean.isEmpty {
                structural(["command": "delete", "from": pos(a), "to": pos(b)], caretAt: nil)
            } else {
                var command: [String: Any] = ["command": "insert_text", "at": pos(a), "text": clean]
                if range.length > 0 { command["to"] = pos(b) }
                if !pendingMarks.isEmpty { command["marks"] = pendingMarks }
                structural(command, caretAt: nil)
            }
            return false
        }
        if text.isEmpty && range.length == 0 { return false }
        var command: [String: Any] = ["command": "insert_text", "at": pos(a), "text": text.replacingOccurrences(of: "\u{2028}", with: "\n"), "typing": true]
        if range.length > 0 { command["to"] = pos(b) }
        if !pendingMarks.isEmpty { command["marks"] = pendingMarks }
        guard run(command) != nil else { return false }
        let delta = (text as NSString).length - range.length
        ranges[a.block].length += delta
        for j in (a.block + 1)..<ranges.count { ranges[j].location += delta }
        typedCaret = range.location + (text as NSString).length
        changed()
        return true
    }

    func textViewDidChangeSelection(_ textView: UITextView) {
        if let typed = typedCaret, textView.selectedRange.location == typed, textView.selectedRange.length == 0 {
            // The caret after typed text keeps the marks chosen for it.
        } else if !pendingMarks.isEmpty, textView.markedTextRange == nil {
            pendingMarks = [:]
        }
        typedCaret = nil
        readFormat()
    }

    func textViewDidChange(_ textView: UITextView) {
        (textView as? DocTextView)?.setNeedsLayout()
    }

    /// Runs one command on the session; an error is shown and the text is read again from the session.
    @discardableResult
    private func run(_ command: Any) -> Any? {
        guard let session, let data = try? JSONSerialization.data(withJSONObject: command) else { return nil }
        do {
            let json = try session.apply(commandJson: String(decoding: data, as: UTF8.self))
            return (try? JSONSerialization.jsonObject(with: Data(json.utf8), options: .fragmentsAllowed)) ?? [:]
        } catch {
            model?.notify(error.engineMessage, error: true)
            if let json = try? session.snapshot(optionsJson: "") { apply(snapshot: json, keepSelection: true) }
            return nil
        }
    }

    /// A command that changes paragraphs: the text is laid out again from the session with the caret it returned.
    private func structural(_ command: Any, caretAt: (UInt64, Int)?) {
        guard let result = run(command), let session else { return }
        // A failed redraw must not hide a committed command from the save queue.
        scheduleSave()
        let json: String
        do { json = try session.snapshot(optionsJson: "") }
        catch { model?.notify(error.engineMessage, error: true); return }
        var caret = caretAt
        if caret == nil, let dict = result as? [String: Any], let c = dict["caret"] as? [String: Any],
           let id = (c["id"] as? NSNumber)?.uint64Value, let offset = (c["offset"] as? NSNumber)?.intValue {
            caret = (id, offset)
        }
        apply(snapshot: json, keepSelection: caret == nil, caret: caret)
    }

    private func changed() {
        scheduleSave()
        countPages()
    }

    // MARK: Saving and history

    private func scheduleSave() {
        saves.changed(after: Self.saveDelay) { [weak self] in _ = await self?.saveSession() }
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
            let saved = try await Engine.run { try session.saveDocumentWithPreview(ext: ext) }
            let bytes = saved.bytes
            guard saves === queue, fileID == id else { throw CancellationError() }
            if bytes != file.bytes {
                try await model.replace(file, with: bytes, preview: saved.preview)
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

    // MARK: Modes

    func beginEditing() {
        guard canEdit, let textView else { return }
        if finding { endFind() }
        editing = true
        textView.isEditable = true
        if textView.selectedRange.location == 0 || textView.selectedRange.location >= textView.textStorage.length {
            // Start where the reader is looking.
            let point = CGPoint(x: textView.textContainerInset.left + 4, y: textView.contentOffset.y + textView.adjustedContentInset.top + 30)
            if let position = textView.closestPosition(to: point) {
                textView.selectedTextRange = textView.textRange(from: position, to: position)
            }
        }
        textView.becomeFirstResponder()
    }

    func endEditing() {
        editing = false
        textView?.resignFirstResponder()
        textView?.isEditable = false
        Task { await flush() }
    }

    func focus() {
        guard editing else { return }
        textView?.becomeFirstResponder()
    }

    /// Opens the kit search bar over the app bar (reading mode).
    func find() {
        findQuery = ""
        findMatches = []
        finding = true
    }

    func endFind() {
        finding = false
        findQuery = ""
        findMatches = []
        textView?.clearAllDecoratedFoundText()
    }

    /// Every case- and diacritic-insensitive match of the query; the first one at or after the visible top is current.
    func updateFind() {
        guard let textView else { return }
        let text = textView.text as NSString? ?? ""
        var matches: [NSRange] = []
        let query = findQuery.trimmingCharacters(in: .whitespaces)
        if !query.isEmpty {
            var from = 0
            while from < text.length {
                let found = text.range(of: query, options: [.caseInsensitive, .diacriticInsensitive], range: NSRange(location: from, length: text.length - from))
                if found.location == NSNotFound || matches.count >= 2000 { break }
                matches.append(found)
                from = found.location + max(found.length, 1)
            }
        }
        findMatches = matches
        findIndex = 0
        showFound()
    }

    func stepFind(_ delta: Int) {
        guard !findMatches.isEmpty else { return }
        findIndex = (findIndex + delta + findMatches.count) % findMatches.count
        showFound()
    }

    /// "2 of 7" (or "0 of 0") while there is a query.
    var findCount: String {
        findQuery.trimmingCharacters(in: .whitespaces).isEmpty ? "" : tr("mob_find_of", findMatches.isEmpty ? 0 : findIndex + 1, findMatches.count)
    }

    /// Marks every match (the current one highlighted) through the text view's find decorations and scrolls to it.
    private func showFound() {
        guard let textView else { return }
        textView.clearAllDecoratedFoundText()
        for (i, match) in findMatches.enumerated() {
            guard let start = textView.position(from: textView.beginningOfDocument, offset: match.location),
                  let end = textView.position(from: start, offset: match.length),
                  let range = textView.textRange(from: start, to: end) else { continue }
            textView.decorate(foundTextRange: range, document: nil, usingStyle: i == findIndex ? .highlighted : .found)
        }
        if findMatches.indices.contains(findIndex) { textView.scrollRangeToVisible(findMatches[findIndex]) }
    }

    // MARK: Formatting

    func readFormat() {
        guard let textView else { return }
        let range = textView.selectedRange
        let at = range.length > 0 ? range.location : max(0, range.location - 1)
        var info: RunInfo?
        if textView.textStorage.length > 0 {
            info = textView.textStorage.attribute(.off42Run, at: min(at, textView.textStorage.length - 1), effectiveRange: nil) as? RunInfo
        }
        if range.length == 0, let typing = textView.typingAttributes[.off42Run] as? RunInfo, pendingMarks.isEmpty == false { info = typing }
        var run = info?.run ?? RichRun(text: "")
        applyPending(to: &run)
        let block = info.flatMap { document.blocks.indices.contains($0.block) ? document.blocks[$0.block] : nil }
        format = CurrentFormat(bold: run.bold, italic: run.italic, underline: run.underline, strike: run.strike, size: run.size,
                               font: run.font, color: run.color, highlight: run.highlight, style: block?.style ?? "normal",
                               align: block?.align ?? "left",
                               bulleted: block.map { ($0.list != nil && $0.list?.numbered == false) || $0.style == "bullet_list" } ?? false,
                               numbered: block.map { $0.list?.numbered == true || $0.style == "numbered_list" } ?? false,
                               position: run.position, checklist: block?.checked != nil,
                               spaceBefore: block?.spaceBefore ?? 0, spaceAfter: block?.spaceAfter ?? 0, lineSpacing: block?.lineSpacing ?? 1,
                               rangeInParagraph: selectionInParagraph() != nil, onTable: caretTable() != nil)
    }

    /// The selection's ends when it is a non-empty range inside one paragraph.
    private func selectionInParagraph() -> (from: (block: Int, offset: Int), to: (block: Int, offset: Int))? {
        guard let textView, textView.selectedRange.length > 0, let a = position(textView.selectedRange.location),
              let b = position(textView.selectedRange.location + textView.selectedRange.length),
              a.block == b.block, isParagraph(a.block), b.offset > a.offset else { return nil }
        return (a, b)
    }

    /// The table block at the caret, if any.
    func caretTable() -> Int? {
        guard let textView, let p = position(textView.selectedRange.location) else { return nil }
        if document.blocks.indices.contains(p.block), document.blocks[p.block].kind == .table { return p.block }
        // The caret just after a table's attachment character reports the next block's start.
        if p.offset == 0, p.block > 0, document.blocks[p.block - 1].kind == .table,
           textView.selectedRange.location == ranges[p.block - 1].location + ranges[p.block - 1].length { return p.block - 1 }
        return nil
    }

    private func applyPending(to run: inout RichRun) {
        for (key, value) in pendingMarks {
            switch key {
            case "bold": run.bold = value as? Bool ?? run.bold
            case "italic": run.italic = value as? Bool ?? run.italic
            case "underline": run.underline = value as? Bool ?? run.underline
            case "strike": run.strike = value as? Bool ?? run.strike
            case "size": run.size = value as? Double ?? run.size
            case "font": run.font = value as? String ?? run.font
            case "color": run.color = (value as? String).flatMap { $0 == "none" ? nil : $0 }
            case "highlight": run.highlight = (value as? String).flatMap { $0 == "none" ? nil : $0 }
            case "position": run.position = (value as? String).flatMap { $0 == "baseline" ? nil : $0 }
            default: break
            }
        }
    }

    /// Bold, italic, underline, strike (Bool), size (Double), font (String), color / highlight ("#RRGGBB" or "none").
    func setMark(_ key: String, _ value: Any) {
        guard canEdit, let textView else { return }
        let range = textView.selectedRange
        if range.length == 0 {
            pendingMarks[key] = value
            typedCaret = range.location
            if let info = textView.typingAttributes[.off42Run] as? RunInfo ?? (textView.textStorage.length > 0
                ? textView.textStorage.attribute(.off42Run, at: max(0, min(range.location - 1, textView.textStorage.length - 1)), effectiveRange: nil) as? RunInfo : nil),
               document.blocks.indices.contains(info.block) {
                var run = info.run
                applyPending(to: &run)
                textView.typingAttributes = DocLayout.attributes(run, block: document.blocks[info.block], index: info.block)
            }
            readFormat()
            return
        }
        guard var a = position(range.location), var b = position(range.location + range.length) else { return }
        // Only paragraph text takes character formats.
        while !isParagraph(a.block), a.block < b.block { a = (a.block + 1, 0) }
        while !isParagraph(b.block), b.block > a.block {
            b = (b.block - 1, storage.substring(with: ranges[b.block - 1]).unicodeScalars.count)
        }
        guard isParagraph(a.block), isParagraph(b.block) else { return }
        structural(["command": "apply_text_style", "from": pos(a), "to": pos(b), key: value], caretAt: nil)
        textView.selectedRange = range
        readFormat()
    }

    func toggle(_ key: String) {
        let on: Bool = switch key {
        case "bold": format.bold
        case "italic": format.italic
        case "underline": format.underline
        default: format.strike
        }
        setMark(key, !on)
    }

    /// Superscript or subscript (again to return to the baseline), for the selection or the next typed text.
    func togglePosition(_ position: String) {
        setMark("position", format.position == position ? "baseline" : position)
    }

    // MARK: Paragraph commands (each one step)

    /// Runs a paragraph command on the selected paragraphs, keeping the selection.
    private func paragraphCommand(_ make: ([UInt64]) -> Any) {
        let ids = selectedParagraphs().map { document.blocks[$0].id }
        guard canEdit, !ids.isEmpty else { return }
        let range = textView?.selectedRange
        structural(make(ids), caretAt: nil)
        if let range { textView?.selectedRange = range }
        readFormat()
    }

    /// Turns the selected paragraphs into checklist items, or back into plain paragraphs.
    func toggleChecklist() {
        let on = !format.checklist
        paragraphCommand { ["command": "set_checklist", "ids": $0, "on": on] }
    }

    /// Ticks or clears the checklist item of block `index` (a tap on its box, also while reading).
    func toggleChecked(block index: Int) {
        guard canEdit, document.blocks.indices.contains(index), document.blocks[index].checked != nil else { return }
        let range = textView?.selectedRange
        structural(["command": "set_checked", "id": document.blocks[index].id], caretAt: nil)
        if let range { textView?.selectedRange = range }
        readFormat()
    }

    /// Space before and after (points) and line spacing (lines).
    func setSpacing(before: Double? = nil, after: Double? = nil, line: Double? = nil) {
        paragraphCommand { ids in
            var command: [String: Any] = ["command": "set_spacing", "ids": ids]
            if let before { command["before_pt"] = before }
            if let after { command["after_pt"] = after }
            if let line { command["line"] = line }
            return command
        }
    }

    // MARK: Insert: page break, link, comment, table cells

    /// Splits the paragraph at the caret; the new paragraph starts a page.
    func insertPageBreak() {
        guard canEdit, let textView, let p = position(textView.selectedRange.location), isParagraph(p.block) else { return }
        structural(["command": "insert_page_break", "at": pos(p)], caretAt: nil)
    }

    /// The link of the selection's first run, for the link sheet.
    var selectedLink: String {
        guard let textView, textView.textStorage.length > 0 else { return "" }
        let at = min(textView.selectedRange.location, textView.textStorage.length - 1)
        return (textView.textStorage.attribute(.off42Run, at: at, effectiveRange: nil) as? RunInfo)?.run.link ?? ""
    }

    /// Links the selection to `url` (http, https, mailto, tel or #bookmark; the engine rejects anything else), or
    /// removes its link when `url` is nil. Returns the engine's message on failure.
    @discardableResult
    func setLink(_ url: String?) -> Bool {
        guard canEdit, let ends = selectionInParagraph() else { return false }
        var command: [String: Any] = ["command": "set_link", "from": pos(ends.from), "to": pos(ends.to)]
        if let url { command["url"] = url }
        let range = textView?.selectedRange
        guard run(command) != nil, let session, let json = try? session.snapshot(optionsJson: "") else { return false }
        apply(snapshot: json, keepSelection: true)
        if let range { textView?.selectedRange = range }
        changed()
        return true
    }

    /// Adds a comment on the selection (inside one paragraph).
    func addComment(_ text: String) {
        guard canEdit, let ends = selectionInParagraph(), !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        structural(["command": "add_comment", "from": pos(ends.from), "to": pos(ends.to), "text": text, "author": tr("doc_comment_author")], caretAt: nil)
    }

    func replyComment(_ id: UInt64, _ text: String) {
        guard canEdit, !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return }
        structural(["command": "reply_comment", "id": id, "text": text, "author": tr("doc_comment_author")], caretAt: nil)
    }

    func resolveComment(_ id: UInt64, _ resolved: Bool) {
        guard canEdit else { return }
        structural(["command": "edit_comment", "id": id, "resolved": resolved], caretAt: nil)
    }

    func deleteComment(_ id: UInt64) {
        guard canEdit else { return }
        structural(["command": "delete_comment", "id": id], caretAt: nil)
    }

    /// Selects a comment's text in the document and scrolls to it.
    func showComment(_ comment: DocComment) {
        guard let start = location(id: comment.paragraph, offset: Int(comment.start)),
              let end = location(id: comment.paragraph, offset: Int(comment.end)) else { return }
        textView?.selectedRange = NSRange(location: start, length: max(0, end - start))
        textView?.scrollRangeToVisible(NSRange(location: start, length: max(0, end - start)))
    }

    /// Writes the changed cells of table block `index` (row, column, text), as one step.
    func setCells(table index: Int, _ cells: [(row: Int, column: Int, text: String)]) {
        guard canEdit, document.blocks.indices.contains(index), document.blocks[index].kind == .table, !cells.isEmpty else { return }
        let id = document.blocks[index].id
        structural(cells.map { ["command": "set_cell_text", "id": id, "row": $0.row, "col": $0.column, "text": $0.text] as [String: Any] },
                   caretAt: nil)
    }

    func setParagraphStyle(_ style: String) {
        let ids = selectedParagraphs().map { document.blocks[$0].id }
        guard canEdit, !ids.isEmpty else { return }
        let range = textView?.selectedRange
        structural(["command": "set_paragraph_style", "ids": ids, "style": style], caretAt: nil)
        if let range { textView?.selectedRange = range }
        readFormat()
    }

    func toggleList(numbered: Bool) {
        let on = numbered ? format.numbered : format.bulleted
        setParagraphStyle(on ? "normal" : (numbered ? "numbered_list" : "bullet_list"))
    }

    func setAlignment(_ align: String) {
        let ids = selectedParagraphs().map { document.blocks[$0].id }
        guard canEdit, !ids.isEmpty else { return }
        let range = textView?.selectedRange
        structural(["command": "set_alignment", "ids": ids, "alignment": align], caretAt: nil)
        if let range { textView?.selectedRange = range }
        readFormat()
    }

    /// Moves the selected paragraphs' left indent by half an inch (36 pt), as one step.
    func indent(by step: Double) {
        let blocks = selectedParagraphs()
        guard canEdit, !blocks.isEmpty else { return }
        let commands: [[String: Any]] = blocks.map { i in
            ["command": "set_paragraph_indent", "ids": [document.blocks[i].id], "left_pt": min(1584, max(0, document.blocks[i].leftIndent + step))]
        }
        let range = textView?.selectedRange
        structural(commands, caretAt: nil)
        if let range { textView?.selectedRange = range }
    }

    // MARK: Insert

    private var insertionAnchor: UInt64 {
        guard let textView, let p = position(textView.selectedRange.location + textView.selectedRange.length) else {
            return document.blocks.last?.id ?? 0
        }
        return document.blocks[p.block].id
    }

    func insertTable(rows: Int, columns: Int) {
        guard canEdit else { return }
        let cells = Array(repeating: Array(repeating: "", count: max(1, columns)), count: max(1, rows))
        structural(["command": "insert_table", "after_id": insertionAnchor, "rows": cells], caretAt: nil)
    }

    func insertImage(_ data: Data) {
        guard canEdit, let picture = UIImage(data: data) else { return }
        // PNG or JPEG as the engine takes them; other formats are re-encoded as JPEG.
        let isPNG = data.starts(with: [0x89, 0x50, 0x4E, 0x47])
        let isJPEG = data.starts(with: [0xFF, 0xD8])
        guard let bytes = isPNG || isJPEG ? data : picture.jpegData(compressionQuality: 0.9) else { return }
        let width = min(450, picture.size.width * picture.scale * 0.75)
        let command: [String: Any] = ["command": "insert_image", "after_id": insertionAnchor,
                                      "picture": ["alt": "", "mime": isPNG ? "image/png" : "image/jpeg",
                                                  "data": bytes.base64EncodedString(), "width_pt": width]]
        structural(command, caretAt: nil)
    }
}

/// The text view of the document: list markers drawn in the margin, the keyboard bar above the keyboard, ⌘Z/⇧⌘Z and
/// the system's undo gestures reaching the file's history.
final class DocTextView: UITextView {
    var markers: [Int: String] = [:] { didSet { markerView.setNeedsDisplay() } }
    /// Checklist items by block index: ticked or not (their boxes are drawn in the gutter and toggle on a tap).
    var checks: [Int: Bool] = [:] { didSet { markerView.setNeedsDisplay(); updateCheckElements() } }
    weak var editor: DocEditor?

    override func willMove(toWindow newWindow: UIWindow?) {
        // Leaving the window (a live width change swaps the screen): the caret goes on in the next text view.
        if newWindow == nil, window != nil, textStorage.length > 0 { editor?.carriedSelection = selectedRange }
        super.willMove(toWindow: newWindow)
    }
    private let markerView = MarkerView()
    private lazy var forwardingUndo = ForwardingUndoManager()

    init() {
        let storage = NSTextStorage()
        let layout = NSLayoutManager()
        storage.addLayoutManager(layout)
        let container = NSTextContainer(size: CGSize(width: 0, height: CGFloat.greatestFiniteMagnitude))
        container.widthTracksTextView = true
        layout.addTextContainer(container)
        super.init(frame: .zero, textContainer: container)
        markerView.isUserInteractionEnabled = false
        markerView.backgroundColor = .clear
        markerView.textView = self
        addSubview(markerView)
        let tap = UITapGestureRecognizer(target: self, action: #selector(tappedGutter(_:)))
        tap.delegate = self
        addGestureRecognizer(tap)
    }

    /// The first character of each block (block i starts after i line breaks).
    func blockStarts() -> [Int] {
        let text = textStorage.string as NSString
        var starts: [Int] = [0]
        var search = NSRange(location: 0, length: text.length)
        while true {
            let found = text.range(of: "\n", options: [], range: search)
            if found.location == NSNotFound { break }
            starts.append(found.location + 1)
            search = NSRange(location: found.location + 1, length: text.length - found.location - 1)
        }
        return starts
    }

    /// The box of checklist block `block` (over its ☐/☒ character), in the text view's coordinates.
    func checkBox(_ block: Int, starts: [Int]) -> CGRect? {
        guard block < starts.count, starts[block] < textStorage.length else { return nil }
        let glyphs = layoutManager.glyphRange(forCharacterRange: NSRange(location: starts[block], length: 1), actualCharacterRange: nil)
        let glyph = layoutManager.boundingRect(forGlyphRange: glyphs, in: textContainer)
        guard glyph.height > 0 else { return nil }
        let side = max(18, min(26, glyph.height * 0.8))
        return CGRect(x: textContainerInset.left + glyph.midX - side / 2, y: textContainerInset.top + glyph.midY - side / 2, width: side, height: side)
    }

    @objc private func tappedGutter(_ gesture: UITapGestureRecognizer) {
        guard !checks.isEmpty else { return }
        let point = gesture.location(in: self)
        let starts = blockStarts()
        for block in checks.keys {
            if let box = checkBox(block, starts: starts), box.insetBy(dx: -11, dy: -11).contains(point) {
                editor?.toggleChecked(block: block)
                return
            }
        }
    }

    /// VoiceOver: the checklist item at the caret is ticked or cleared through a custom action of the text view
    /// (the boxes are drawn, not separate elements, so the view stays one text element for typing).
    private func updateCheckElements() {
        accessibilityCustomActions = checks.isEmpty ? nil : [
            UIAccessibilityCustomAction(name: tr("mob_checklist_toggle")) { [weak self] _ in
                guard let self, let editor = self.editor else { return false }
                let starts = self.blockStarts()
                let caret = self.selectedRange.location
                guard let block = starts.lastIndex(where: { $0 <= caret }), self.checks[block] != nil else { return false }
                editor.toggleChecked(block: block)
                return true
            },
        ]
    }

    required init?(coder: NSCoder) { fatalError("init(coder:) is not used") }

    override var undoManager: UndoManager? {
        forwardingUndo.editor = editor
        return forwardingUndo
    }

    override var keyCommands: [UIKeyCommand]? {
        [UIKeyCommand(action: #selector(undoCommand), input: "z", modifierFlags: .command),
         UIKeyCommand(action: #selector(redoCommand), input: "z", modifierFlags: [.command, .shift]),
         UIKeyCommand(action: #selector(boldCommand), input: "b", modifierFlags: .command),
         UIKeyCommand(action: #selector(italicCommand), input: "i", modifierFlags: .command),
         UIKeyCommand(action: #selector(underlineCommand), input: "u", modifierFlags: .command)]
    }

    @objc private func undoCommand() { editor?.history(undo: true) }
    @objc private func redoCommand() { editor?.history(undo: false) }
    @objc private func boldCommand() { editor?.toggle("bold") }
    @objc private func italicCommand() { editor?.toggle("italic") }
    @objc private func underlineCommand() { editor?.toggle("underline") }

    // The system's B/I/U items in the edit menu go to the engine too.
    override func toggleBoldface(_ sender: Any?) { editor?.toggle("bold") }
    override func toggleItalics(_ sender: Any?) { editor?.toggle("italic") }
    override func toggleUnderline(_ sender: Any?) { editor?.toggle("underline") }

    override func layoutSubviews() {
        super.layoutSubviews()
        let size = CGSize(width: bounds.width, height: max(contentSize.height, bounds.height))
        if markerView.frame.size != size { markerView.frame = CGRect(origin: .zero, size: size) }
        markerView.setNeedsDisplay()
        editor?.widthChanged()
        if !checks.isEmpty { updateCheckElements() }
    }

    final class MarkerView: UIView {
        weak var textView: DocTextView?

        override func draw(_ rect: CGRect) {
            guard let view = textView else { return }
            let starts = view.blockStarts()
            for (block, on) in view.checks {
                guard let box = view.checkBox(block, starts: starts),
                      let symbol = UIImage(systemName: on ? "checkmark.square.fill" : "square",
                                           withConfiguration: UIImage.SymbolConfiguration(pointSize: 18, weight: .regular)) else { continue }
                symbol.withTintColor(on ? UIColor(rgb: 0x2B6CDF) : DocLayout.ink, renderingMode: .alwaysOriginal).draw(in: box)
            }
            guard !view.markers.isEmpty else { return }
            let text = view.textStorage.string as NSString
            let layout = view.layoutManager
            for (block, marker) in view.markers where block < starts.count {
                let start = starts[block]
                let line: CGRect
                if start < text.length {
                    let glyph = layout.glyphIndexForCharacter(at: start)
                    line = layout.lineFragmentUsedRect(forGlyphAt: glyph, effectiveRange: nil)
                } else {
                    line = layout.extraLineFragmentUsedRect
                }
                guard line.height > 0, start <= view.textStorage.length else { continue }
                let attributes = view.textStorage.length > 0
                    ? view.textStorage.attributes(at: min(start, view.textStorage.length - 1), effectiveRange: nil) : [:]
                let font = (attributes[.font] as? UIFont) ?? UIFont.systemFont(ofSize: 17)
                let style = attributes[.paragraphStyle] as? NSParagraphStyle
                let indent = style?.firstLineHeadIndent ?? DocLayout.listGutter
                let markerFont = UIFont.systemFont(ofSize: font.pointSize)
                let size = (marker as NSString).size(withAttributes: [.font: markerFont])
                let x = view.textContainerInset.left + view.textContainer.lineFragmentPadding + indent - size.width - 8
                let baseline = view.textContainerInset.top + line.minY + (line.height - size.height) / 2
                (marker as NSString).draw(at: CGPoint(x: x, y: baseline), withAttributes: [.font: markerFont, .foregroundColor: DocLayout.ink])
            }
        }
    }
}

/// The text view's undo manager: registers nothing itself (the engine keeps the edits) and sends Undo and Redo,
/// from the three-finger gestures or the edit menu, to the file's history.
final class ForwardingUndoManager: UndoManager {
    weak var editor: DocEditor?

    override init() {
        super.init()
        disableUndoRegistration()
    }

    override var canUndo: Bool { MainActor.assumeIsolated { editor?.canUndo ?? false } }
    override var canRedo: Bool { MainActor.assumeIsolated { editor?.canRedo ?? false } }
    override func undo() { MainActor.assumeIsolated { editor?.history(undo: true) } }
    override func redo() { MainActor.assumeIsolated { editor?.history(undo: false) } }
}

/// The SwiftUI host of the text view.
struct DocTextRepresentable: UIViewRepresentable {
    let editor: DocEditor
    let accessory: UIView

    func makeUIView(context: Context) -> DocTextView {
        let view = DocTextView()
        view.editor = editor
        view.delegate = editor
        view.isEditable = false
        view.isSelectable = true
        view.isFindInteractionEnabled = true
        view.backgroundColor = .white
        view.textColor = DocLayout.ink
        view.tintColor = UIColor(rgb: 0x2B6CDF)
        view.overrideUserInterfaceStyle = .light
        view.alwaysBounceVertical = true
        view.keyboardDismissMode = .interactive
        view.textContainerInset = UIEdgeInsets(top: 20, left: 18, bottom: 120, right: 18)
        view.autocapitalizationType = .sentences
        view.smartInsertDeleteType = .no
        view.inputAccessoryView = accessory
        view.accessibilityIdentifier = "page-editor"
        // A live width change replaces the text view: the caret carries over to the new one.
        if let old = editor.textView, old !== view { editor.carriedSelection = old.selectedRange }
        editor.textView = view
        if editor.hasSession {
            // Fill the new view once it is in the window (the session holds the typed text).
            DispatchQueue.main.async { [editor] in
                guard editor.textView === view else { return }
                let editing = editor.editing
                editor.reattach()
                if editing { editor.beginEditing() }
            }
        }
        return view
    }

    func updateUIView(_ view: DocTextView, context: Context) {
        // During a live width change the outgoing view still updates: it must not take the editor back.
        if editor.textView == nil { editor.textView = view }
    }
}

extension DocTextView: UIGestureRecognizerDelegate {
    func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                           shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { true }
}
