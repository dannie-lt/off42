import AppKit
import Shared

extension TextDocument {
    static func markupKind(_ typeName: String) -> MarkupKind? {
        if isMarkdown(typeName) { return .markdown }
        return documentType(for: typeName) == .html ? .html : nil
    }

    var baseURLForMarkup: URL? { readingFrom ?? fileURL?.deletingLastPathComponent() }

    /// Opens a Markdown/HTML file as its own text; false when the core is not part of this build.
    func readMarkup(_ data: Data, kind: MarkupKind) -> Bool {
        let (source, encoding) = TextDecoding.decode(data)
        guard let session = MarkupSession(source: source, kind: kind) else { return false }
        applyImportedSettings(DocxStyles.Extras())
        textEncoding = encoding
        utf8BOM = data.starts(with: [0xEF, 0xBB, 0xBF])
        markup = session
        storage.setAttributedString(MarkupRenderer.render(session.blocks[...], sheet: styles, baseURL: baseURLForMarkup, trailingBreak: false))
        editor?.syncMarkupControls()
        return true
    }
}

/// Undo of a run of typing: one step that removes everything typed in a row.
final class MarkupUndoRun {
    let from: Int
    var length: Int
    var old: String
    init(from: Int, length: Int, old: String) {
        self.from = from
        self.length = length
        self.old = old
    }
}

extension DocWindowController {
    var markupSource: MarkupSourcePane? { extras.markup }
    var markupSession: MarkupSession? { doc?.markup }
    /// Language of a plain-text or source document (shown as text); nil for other documents.
    var sourceLanguage: SourceLanguage? { doc?.markup == nil ? doc?.sourceLanguage : nil }
    /// The document has a text view of its file: Markdown/HTML markup, or a text/source file.
    var hasTextView: Bool { markupSession != nil || sourceLanguage != nil }

    // MARK: Edits in the formatted view

    /// Body text edits of a Markdown/HTML document go to the core; nil for other documents.
    func markupShouldChange(_ view: NSTextView, _ range: NSRange, _ string: String?) -> Bool? {
        guard view.textStorage === storage, markupSession != nil else { return nil }
        guard let string else { return false }   // formatting changes are made through commands
        if view.hasMarkedText() || (view as? PageTextView)?.composing == true {
            extras.markupDirty = true   // input method composition: reconciled when it ends
            return true
        }
        markupApply(["op": "replace", "from": range.location, "to": NSMaxRange(range), "text": string], typing: true)
        return false
    }

    /// Several ranges at once (replace all from the find bar): last to first, one undo step.
    func markupShouldChange(_ view: NSTextView, ranges: [NSValue], strings: [String]?) -> Bool? {
        guard view.textStorage === storage, markupSession != nil else { return nil }
        guard let strings, strings.count == ranges.count else { return false }
        if ranges.count == 1 { return markupShouldChange(view, ranges[0].rangeValue, strings[0]) }
        let undo = doc?.undoManager
        undo?.beginUndoGrouping()
        for (r, s) in zip(ranges.map(\.rangeValue), strings).sorted(by: { $0.0.location > $1.0.location }) {
            markupApply(["op": "replace", "from": r.location, "to": NSMaxRange(r), "text": s])
        }
        undo?.endUndoGrouping()
        return false
    }

    /// After composition ended: the text the input method left becomes one replacement in the source.
    func markupReconcile() {
        guard extras.markupDirty, !textView.hasMarkedText(), let session = markupSession else { return }
        extras.markupDirty = false
        (textView as? PageTextView)?.composing = false
        let old = session.text as NSString
        let new = storage.string as NSString
        var prefix = 0
        while prefix < old.length, prefix < new.length, old.character(at: prefix) == new.character(at: prefix) { prefix += 1 }
        var suffix = 0
        while suffix < old.length - prefix, suffix < new.length - prefix,
              old.character(at: old.length - 1 - suffix) == new.character(at: new.length - 1 - suffix) { suffix += 1 }
        let inserted = new.substring(with: NSRange(location: prefix, length: new.length - prefix - suffix))
        markupApply(["op": "replace", "from": prefix, "to": old.length - suffix, "text": inserted],
                    typing: true, storageDelta: new.length - old.length)
    }

    /// Sends a command to the core and shows its change; beeps when the command is not available here.
    @discardableResult
    func markupApply(_ command: [String: Any], typing: Bool = false, storageDelta: Int = 0, actionName: String? = nil) -> MarkupChange? {
        guard let doc, let session = markupSession else { return nil }
        let oldStarts = session.starts, oldBlocks = session.blocks
        let change: MarkupChange
        do {
            change = try session.apply(command)
        } catch {
            if storageDelta != 0 { rerenderAll() }
            NSSound.beep()
            return nil
        }
        show(change, oldStarts: oldStarts, oldBlocks: oldBlocks, storageDelta: storageDelta)
        registerUndo(change, typing: typing, actionName: actionName)
        doc.updateChangeCount(.changeDone)
        return change
    }

    private func rerenderAll() {
        guard let doc, let session = markupSession else { return }
        storage.setAttributedString(MarkupRenderer.render(session.blocks[...], sheet: doc.styles, baseURL: doc.baseURLForMarkup, trailingBreak: false))
        textView.didChangeText()
    }

    /// Replaces the changed blocks in the text storage (rendered again from the core's blocks).
    private func show(_ change: MarkupChange, oldStarts: [Int], oldBlocks: [MarkupBlock], storageDelta: Int) {
        guard let doc, let session = markupSession else { return }
        extras.markupApplying = true   // the caret placed here is not a user move: typing goes on in the same undo step
        defer { extras.markupApplying = false }
        let count = oldBlocks.count
        var first = change.first
        var oldRange: NSRange
        let atEnd = change.first + change.removed >= count
        if !atEnd {
            let end = oldStarts[change.first + change.removed]
            oldRange = NSRange(location: oldStarts[first], length: end - oldStarts[first])
        } else if first > 0 {
            // The previous block's break goes with the region: render that block again too.
            first -= 1
            let total = oldStarts[count - 1] + oldBlocks[count - 1].length
            oldRange = NSRange(location: oldStarts[first], length: total - oldStarts[first])
        } else {
            let total = count == 0 ? 0 : oldStarts[count - 1] + oldBlocks[count - 1].length
            oldRange = NSRange(location: 0, length: total)
        }
        oldRange.length += storageDelta
        let newCount = change.first - first + change.blocks.count
        let blocks = session.blocks[first ..< first + newCount]
        let rendered = MarkupRenderer.render(blocks, sheet: doc.styles, baseURL: doc.baseURLForMarkup, trailingBreak: !atEnd)
        let safe = NSIntersectionRange(oldRange, NSRange(location: 0, length: storage.length))
        storage.beginEditing()
        storage.replaceCharacters(in: safe, with: rendered)
        storage.endEditing()
        if storage.string != session.text { rerenderAll() }   // never show text the file does not have
        let caret = min(change.caret, storage.length)
        textView.setSelectedRange(NSRange(location: caret, length: 0))
        if caret < storage.length || storage.length > 0 {
            textView.typingAttributes = storage.attributes(at: max(0, min(caret, storage.length) - (caret > 0 ? 1 : 0)), effectiveRange: nil)
        }
        textView.scrollRangeToVisible(NSRange(location: caret, length: 0))
        textView.didChangeText()
    }

    /// Undo puts the source text back: typing in a row is one step; Redo is the undo of the undo.
    private func registerUndo(_ change: MarkupChange, typing: Bool, actionName: String?) {
        guard let undo = doc?.undoManager else { return }
        let length = (change.text as NSString).length
        if typing, change.old.isEmpty, !change.text.contains("\n"), let run = extras.markupTyping, run.from + run.length == change.from,
           undo.canUndo, !undo.isUndoing, !undo.isRedoing {
            run.length += length
            return
        }
        let run = MarkupUndoRun(from: change.from, length: length, old: change.old)
        extras.markupTyping = typing && change.old.isEmpty ? run : nil
        let group = undo.groupingLevel == 0 && !undo.isUndoing && !undo.isRedoing
        if group { undo.beginUndoGrouping() }
        undo.registerUndo(withTarget: self) { editor in
            editor.extras.markupTyping = nil
            editor.markupApply(["op": "source", "from": run.from, "to": run.from + run.length, "text": run.old], actionName: actionName)
        }
        undo.setActionName(actionName ?? L("Typing"))
        if group { undo.endUndoGrouping() }
    }

    /// The caret moved by itself (click, arrows): the next typing is a new undo step.
    func markupSelectionChanged() {
        if !extras.markupApplying { extras.markupTyping = nil }
    }

    // MARK: Commands

    /// Formatting commands of a Markdown/HTML document; false for other documents.
    func markupFormat(_ span: String) -> Bool {
        guard markupSession != nil else { return false }
        let r = textView.selectedRange()
        markupApply(["op": "toggle", "span": span, "from": r.location, "to": NSMaxRange(r)], actionName: L("Format"))
        textView.setSelectedRange(r)
        return true
    }

    func markupParagraphStyle(_ id: String) -> Bool {
        guard markupSession != nil else { return false }
        let r = textView.selectedRange()
        var command: [String: Any] = ["op": "style", "from": r.location, "to": NSMaxRange(r)]
        switch id {
        case "Title": command["style"] = "heading"; command["level"] = 1
        case let h where h.hasPrefix("Heading"): command["style"] = "heading"; command["level"] = Int(h.dropFirst(7)) ?? 1
        case "Quote": command["style"] = "quote"
        default: command["style"] = "paragraph"
        }
        markupApply(command, actionName: L("Apply Style"))
        textView.setSelectedRange(NSRange(location: min(r.location, storage.length), length: min(r.length, storage.length - min(r.location, storage.length))))
        syncControls()
        return true
    }

    func markupList(ordered: Bool) -> Bool {
        guard markupSession != nil else { return false }
        let r = textView.selectedRange()
        markupApply(["op": "list", "ordered": ordered, "from": r.location, "to": NSMaxRange(r)], actionName: L("List"))
        return true
    }

    // MARK: Views: Pages, Continuous, Text

    /// The views a format has (Pages, Continuous, Text order): Word/ODT/RTF documents are laid out as pages or one
    /// continuous column, Markdown/HTML as a continuous column or their own text, an imported EPUB as a continuous
    /// column only, and plain-text/source files as text only.
    var availableViews: [DocView] {
        guard let doc else { return [.pages] }
        if doc.markup != nil { return [.continuous, .text] }
        if doc.sourceLanguage != nil { return [.text] }
        if doc.epubImport { return [.continuous] }
        return [.pages, .continuous]
    }

    var currentView: DocView { markupSource != nil ? .text : paged.viewMode == .web ? .continuous : .pages }

    /// The last chosen view is remembered per kind: paged documents, and Markdown/HTML.
    var viewPreferenceKey: String? {
        switch availableViews {
        case [.pages, .continuous]: return "doc.view.document"
        case [.continuous, .text]: return "doc.view.markup"
        default: return nil
        }
    }

    /// The remembered view of this kind, else the format's first view.
    var defaultView: DocView {
        let views = availableViews
        if let key = viewPreferenceKey, let raw = UserDefaults.standard.object(forKey: key) as? Int,
           let view = DocView(rawValue: raw), views.contains(view) { return view }
        return views[0]
    }

    /// Switching only changes what is shown: the file is never converted or rewritten.
    func showView(_ view: DocView, remember: Bool = false) {
        let views = availableViews
        guard views.contains(view) else { NSSound.beep(); syncMarkupControls(); return }
        if remember, let key = viewPreferenceKey { UserDefaults.standard.set(view.rawValue, forKey: key) }
        switch view {
        case .text:
            // Formatted Markdown/HTML is never paginated, also beneath the text view.
            if !views.contains(.pages), paged.viewMode != .web { setViewMode(.web) }
            setMarkupSource(shown: true)
        case .continuous:
            setMarkupSource(shown: false)
            if paged.viewMode != .web { setViewMode(.web) }
        case .pages:
            setMarkupSource(shown: false)
            if paged.viewMode == .web { setViewMode(extras.pagedMode) }
        }
        syncMarkupControls()
    }

    /// After opening, rereading or a format change: show a view the format has.
    func applyFormatViews(initial: Bool = false) {
        languageKey = -1
        if initial || !availableViews.contains(currentView) {
            showView(defaultView)
        } else if !availableViews.contains(.pages), paged.viewMode != .web {
            setViewMode(.web)
        }
        syncMarkupControls()
        updateStatusBar()
    }

    @objc func showPagesViewAction(_ sender: Any?) { showView(.pages, remember: true) }
    @objc func showContinuousViewAction(_ sender: Any?) { showView(.continuous, remember: true) }
    @objc func showTextViewAction(_ sender: Any?) { showView(.text, remember: true) }

    /// ⌥⌘U: the file's text and back to its formatted view.
    @objc func toggleMarkupSourceAction(_ sender: Any?) {
        guard availableViews.contains(.text), availableViews.count > 1 else { NSSound.beep(); return }
        showView(markupSource == nil ? .text : availableViews.first { $0 != .text } ?? .continuous, remember: true)
    }

    func setMarkupSource(shown: Bool) {
        guard shown else { closeMarkupSource(apply: true); return }
        guard markupSource == nil, let doc else { syncMarkupControls(); return }
        let pane: MarkupSourcePane
        if let session = doc.markup {
            doc.commitPendingEdits()
            pane = MarkupSourcePane(kind: session.kind)
            pane.load(session.source)
        } else if let language = doc.sourceLanguage {
            doc.commitPendingEdits()
            headerEditor?.commit()
            pane = MarkupSourcePane(language: language)
            pane.load(storage.string)
        } else { syncMarkupControls(); return }
        pane.onChange = { [weak self] in
            guard let self, let doc = self.doc else { return }
            self.window?.isDocumentEdited = doc.isDocumentEdited
            self.scheduleStatusBar()
        }
        pane.onSelection = { [weak self] in self?.scheduleStatusBar() }
        extras.markupPanels = (formatStripShown, sidebar.isHidden ? nil : sidebar.page)
        formatStripShown = false
        setSidebar(nil)
        extras.navigatorBefore = !navigatorSide.isHidden
        setNavigator(shown: false)
        embedMarkupPane(pane.scroll)
        extras.markup = pane
        syncRulerVisibility()
        window?.makeFirstResponder(pane.textView)
        syncMarkupControls()
        updateStatusBar()
    }

    /// Back to the formatted view; pending markup edits are applied unless the document is being reread.
    func closeMarkupSource(apply: Bool) {
        guard let pane = markupSource else { return }
        if apply { applyMarkupSource() }
        extras.markup = nil
        pane.scroll.removeFromSuperview()
        syncRulerVisibility()
        if let before = extras.markupPanels {
            formatStripShown = before.strip
            setSidebar(before.sidebar)
            setNavigator(shown: extras.navigatorBefore ?? false)
            extras.markupPanels = nil
        }
        window?.makeFirstResponder(textView)
        window?.isDocumentEdited = doc?.isDocumentEdited ?? false
        syncMarkupControls()
        updateStatusBar()
    }

    /// Pending markup edits become one source edit (the core keeps only the changed part) and one undo step.
    func applyMarkupSource() {
        guard let pane = markupSource, pane.hasChanges else { return }
        if markupSession == nil, let language = sourceLanguage {
            applyTextSource(pane.textView.string, attributes: TextDocument.sourceAttributes(language))
            pane.markApplied()
            return
        }
        guard let session = markupSession else { return }
        let length = (session.source as NSString).length
        markupApply(["op": "source", "from": 0, "to": length, "text": pane.textView.string], actionName: L("Edit Markup"))
        pane.markApplied()
    }

    /// Text view edits of a plain-text/source document: only the changed middle is replaced, as one undo step.
    func applyTextSource(_ text: String, attributes: [NSAttributedString.Key: Any]) {
        let old = storage.string as NSString, new = text as NSString
        var prefix = 0, suffix = 0
        let oldLength = old.length, newLength = new.length
        while prefix < min(oldLength, newLength), old.character(at: prefix) == new.character(at: prefix) { prefix += 1 }
        while suffix < min(oldLength, newLength) - prefix,
              old.character(at: oldLength - 1 - suffix) == new.character(at: newLength - 1 - suffix) { suffix += 1 }
        let range = NSRange(location: prefix, length: oldLength - prefix - suffix)
        let replacement = new.substring(with: NSRange(location: prefix, length: newLength - prefix - suffix))
        guard textView.shouldChangeText(in: range, replacementString: replacement) else { return }
        storage.replaceCharacters(in: range, with: NSAttributedString(string: replacement, attributes: attributes))
        textView.didChangeText()
        textView.undoManager?.setActionName(L("Edit Text"))
        textView.breakUndoCoalescing()
    }

    /// The file type changed (Save As): the markup view and source editing exist only for the file's own format.
    func markupKindDidChange() {
        if let doc, doc.markup == nil, doc.sourceLanguage != nil {
            // A text/source file saved as a formatted document becomes an ordinary document.
            if let type = doc.fileType, TextDocument.documentType(for: type) != .plain || TextDocument.isMarkdown(type)
                || TextDocument.isEPUB(type) {
                closeMarkupSource(apply: true)
                doc.sourceLanguage = nil
                doc.lineEnding = "\n"
            }
            formatViewsDidChange()
            return
        }
        guard let doc, let session = doc.markup else { formatViewsDidChange(); return }
        if doc.fileType.flatMap(TextDocument.markupKind) != session.kind {
            closeMarkupSource(apply: true)
            doc.markup = nil   // the text stays; from now on it is an ordinary document
            textView.allowsUndo = true
            doc.undoManager?.removeAllActions(withTarget: self)
        }
        formatViewsDidChange()
    }

    private func formatViewsDidChange() {
        if isWindowLoaded, window != nil { applyFormatViews() } else { syncMarkupControls() }
    }

    func syncMarkupControls() {
        let available = markupSession != nil
        let view = currentView
        statusBar.views.show(availableViews, current: view)
        // Text icon: code brackets for markup and source, lines for plain text.
        statusBar.views.button(.text).image = Theme42.symbol(sourceLanguage?.isCode == false ? "text.alignleft" : DocView.text.symbol, size: 11)
        // Undo of a Markdown/HTML document restores source text (registered here), not text view operations.
        if textView.allowsUndo == available { textView.allowsUndo = !available }
    }

    /// Commands for Markdown/HTML documents: what the source can express. nil: decided by the usual rules.
    func validateInMarkup(_ item: NSMenuItem) -> Bool? {
        let views = availableViews
        let viewActions: [Selector: DocView] = [#selector(showPagesViewAction(_:)): .pages,
                                                #selector(showContinuousViewAction(_:)): .continuous,
                                                #selector(showTextViewAction(_:)): .text]
        if let action = item.action, let view = viewActions[action] {
            item.isHidden = !views.contains(view)
            item.state = currentView == view ? .on : .off
            return views.contains(view)
        }
        if item.action == #selector(toggleMarkupSourceAction(_:)) {
            item.state = markupSource == nil ? .off : .on
            return views.contains(.text) && views.count > 1
        }
        if item.action == #selector(viewModeAction(_:)) {
            item.state = currentView == .pages && paged.viewMode.rawValue == item.tag ? .on : .off
            return views.contains(.pages)
        }
        let textCommands: Set<Selector> = [#selector(goToLineAction(_:)), #selector(toggleLineCommentAction(_:)), #selector(toggleWrapLinesAction(_:))]
        if let action = item.action, textCommands.contains(action) {
            guard let pane = markupSource else { return false }
            if action == #selector(toggleWrapLinesAction(_:)) { item.state = pane.wrapsLines ? .on : .off }
            if action == #selector(toggleLineCommentAction(_:)) { return pane.language.lineComment != nil || pane.language.blockComment != nil }
            return true
        }
        if markupSource != nil, let action = item.action,
           [#selector(indentAction(_:)), #selector(outdentAction(_:)), #selector(zoomInAction(_:)), #selector(zoomOutAction(_:)),
            #selector(actualSizeAction(_:))].contains(action) { return true }
        if markupSession == nil, sourceLanguage != nil, markupSource != nil, let action = item.action {
            let viewing: Set<Selector> = [
                #selector(findAction(_:)), #selector(findNextAction(_:)), #selector(findPreviousAction(_:)),
                #selector(useSelectionForFindAction(_:)), #selector(showReplaceBarAction(_:)), #selector(findReplaceAction(_:)),
                #selector(toggleStatusBarAction(_:)), #selector(searchChanged(_:)), #selector(statisticsAction(_:)),
            ]
            return viewing.contains(action) ? nil : false
        }
        guard let session = markupSession, let action = item.action else { return nil }
        let viewing: Set<Selector> = [
            #selector(findAction(_:)), #selector(findNextAction(_:)), #selector(findPreviousAction(_:)),
            #selector(useSelectionForFindAction(_:)), #selector(showReplaceBarAction(_:)), #selector(findReplaceAction(_:)),
            #selector(toggleStatusBarAction(_:)), #selector(searchChanged(_:)), #selector(statisticsAction(_:)),
        ]
        if markupSource != nil { return viewing.contains(action) ? nil : false }
        var allowed = viewing.union([
            #selector(toggleBold(_:)), #selector(toggleItalic(_:)), #selector(toggleStrike(_:)),
            #selector(applyStyleAction(_:)), #selector(bulletListAction(_:)), #selector(numberedListAction(_:)),
            #selector(zoomInAction(_:)), #selector(zoomOutAction(_:)), #selector(actualSizeAction(_:)),
            #selector(toggleRulerAction(_:)), #selector(toggleFormatBarAction(_:)), #selector(toggleStylesAction(_:)),
            #selector(toggleNavigatorAction(_:)), #selector(toggleAllPanelsAction(_:)), #selector(characterViewerAction(_:)),
            #selector(specialCharacterAction(_:)),
        ])
        if session.kind == .html { allowed.insert(#selector(toggleUnderline(_:))) }
        allowed.formUnion([#selector(insertLinkAction(_:)), #selector(insertImageAction(_:)), #selector(insertTableAction(_:))])
        if action == #selector(removeLinkAction(_:)) { return linkAtCursor != nil }
        return allowed.contains(action) ? nil : false
    }
}

// MARK: - Text view commands (plain-text, source, Markdown and HTML files)

extension DocWindowController {
    @objc func goToLineAction(_ sender: Any?) {
        guard let pane = markupSource, let window else { return }
        let alert = NSAlert()
        alert.messageText = L("Go to Line")
        alert.informativeText = L("Line number (1–%d):", pane.lineCount)
        let field = NSTextField(frame: NSRect(x: 0, y: 0, width: 120, height: 24))
        field.stringValue = String(pane.caretPosition.line)
        field.identifier = NSUserInterfaceItemIdentifier("DOC42.goToLine")
        alert.accessoryView = field
        alert.addButton(withTitle: L("Go"))
        alert.addButton(withTitle: L("Cancel"))
        alert.window.initialFirstResponder = field
        alert.beginSheetModal(for: window) { response in
            guard response == .alertFirstButtonReturn, let n = Int(field.stringValue.trimmingCharacters(in: .whitespaces)) else { return }
            pane.goToLine(n)
        }
    }

    @objc func toggleLineCommentAction(_ sender: Any?) { markupSource?.textView.toggleComment() }

    @objc func toggleWrapLinesAction(_ sender: Any?) {
        guard let pane = markupSource else { return }
        pane.wrapsLines.toggle()
        UserDefaults.standard.set(pane.wrapsLines, forKey: "doc.text.wrap")
    }
}

// MARK: - Links, pictures and tables in Markdown/HTML (doc42-core markup `link`, `image`, `table`)

extension DocWindowController {
    func markupInsertLink() {
        let r = textView.selectedRange()
        let existing = linkAtCursor
        let range = existing?.1 ?? r
        let shown = NSTextField(string: (storage.string as NSString).substring(with: range))
        let current = existing.map { ($0.0 as? URL)?.relativeString ?? ($0.0 as? String) ?? "" } ?? ""
        let url = NSTextField(string: current)
        url.placeholderString = "https://"
        shown.placeholderString = L("Text to display")
        shown.isEditable = existing == nil
        let alert = NSAlert.form(existing == nil ? L("Insert Link") : L("Edit Link"), ok: existing == nil ? L("Insert") : L("Apply"),
                                 rows: [(L("Text:"), shown), (L("Address:"), url)])
        if existing != nil { alert.addButton(withTitle: L("Remove Link")) }
        alert.window.initialFirstResponder = url
        let answer = alert.runModal()
        if answer == .alertThirdButtonReturn { markupRemoveLink(); return }
        guard answer == .alertFirstButtonReturn else { return }
        let address = Self.linkAddress(url.stringValue)
        guard !address.isEmpty else { return }
        var command: [String: Any] = ["op": "link", "from": range.location, "to": NSMaxRange(range), "href": address]
        if existing == nil, !shown.stringValue.isEmpty { command["text"] = shown.stringValue }
        markupApply(command, actionName: existing == nil ? L("Insert Link") : L("Edit Link"))
    }

    /// The address as typed, completed: `name@example.com` → `mailto:…`, `www.…` → `https://…`.
    static func linkAddress(_ typed: String) -> String {
        let address = typed.trimmingCharacters(in: .whitespaces)
        guard !address.isEmpty, !address.hasPrefix("#"), !address.contains(":") else { return address }
        if !address.contains("/"), !address.contains(" "), let at = address.firstIndex(of: "@"), at != address.startIndex,
           address.index(after: at) != address.endIndex {
            return "mailto:" + address
        }
        return address.hasPrefix("www.") ? "https://" + address : address
    }

    func markupRemoveLink() {
        guard let (_, r) = linkAtCursor else { NSSound.beep(); return }
        markupApply(["op": "link", "from": r.location, "to": NSMaxRange(r), "href": ""], actionName: L("Remove Link"))
    }

    /// A picture next to the file is referenced by its relative path; others by their file URL.
    func markupInsertImage(_ url: URL) {
        var src = url.absoluteString
        if let base = doc?.baseURLForMarkup?.standardizedFileURL.resolvingSymlinksInPath() {
            let target = url.standardizedFileURL.resolvingSymlinksInPath().pathComponents
            let from = base.pathComponents
            var common = 0
            while common < min(target.count, from.count), target[common] == from[common] { common += 1 }
            if common > 1 {
                let ups = Array(repeating: "..", count: from.count - common)
                src = (ups + target[common...]).joined(separator: "/")
            }
        }
        let alt = url.deletingPathExtension().lastPathComponent
        markupApply(["op": "image", "at": textView.selectedRange().location, "src": src, "alt": alt], actionName: L("Insert Image"))
    }
}
