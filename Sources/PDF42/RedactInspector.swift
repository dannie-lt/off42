import AppKit
import Shared
import PDFKit
import NaturalLanguage

/// The inspector (approved 2026-12-08): Find and Redact. Own text and ready sets (names, phone numbers, e-mail
/// addresses, card numbers, passport numbers). Every match is marked on the page and listed with a check box;
/// unchecking leaves it. Redact Checked marks the checked matches and asks once for the whole document, then the
/// text is removed from the file.
final class RedactInspector: NSViewController, NSTableViewDataSource, NSTableViewDelegate, NSSearchFieldDelegate {
    weak var editor: EditorWindowController?

    struct Match {
        let page: Int
        let selection: PDFSelection
        let text: String
        var checked = true
    }

    enum Preset: Int, CaseIterable {
        case names, phones, emails, cards, passports
        var title: String {
            switch self {
            case .names: return L("Names")
            case .phones: return L("Phone numbers")
            case .emails: return L("Email addresses")
            case .cards: return L("Card numbers")
            case .passports: return L("Passport numbers")
            }
        }
    }

    private(set) var matches: [Match] = []
    let query = NSSearchField()
    private var presetBoxes: [NSButton] = []
    private let table = NSTableView()
    private let summary = NSTextField(labelWithString: "")
    private let redactButton = NSButton(title: L("Redact Checked…"), target: nil, action: nil)

    override func loadView() {
        let root = NSView()
        let header = Inspector42.header(L("Find and Redact"))
        query.placeholderString = L("Text to redact")
        query.sendsWholeSearchString = true
        query.delegate = self
        query.target = self
        query.action = #selector(find)
        query.identifier = NSUserInterfaceItemIdentifier("PDF42.redact.query")
        let setsHeader = Inspector42.header(L("Also find"))
        presetBoxes = Preset.allCases.map { p in
            let b = NSButton(checkboxWithTitle: p.title, target: self, action: #selector(find))
            b.tag = p.rawValue
            b.identifier = NSUserInterfaceItemIdentifier("PDF42.redact.preset.\(p.rawValue)")
            return b
        }
        let sets = NSStackView(views: presetBoxes)
        sets.orientation = .vertical
        sets.alignment = .leading
        sets.spacing = 4
        let column = NSTableColumn(identifier: .init("match"))
        column.title = ""
        table.addTableColumn(column)
        table.headerView = nil
        table.rowHeight = 22
        table.dataSource = self
        table.delegate = self
        table.target = self
        table.action = #selector(rowClicked)
        table.identifier = NSUserInterfaceItemIdentifier("PDF42.redact.matches")
        let scroll = NSScrollView()
        scroll.documentView = table
        scroll.hasVerticalScroller = true
        scroll.borderType = .noBorder
        summary.textColor = .secondaryLabelColor
        summary.font = .systemFont(ofSize: 11)
        redactButton.target = self
        redactButton.action = #selector(redactChecked)
        redactButton.bezelStyle = .push
        redactButton.identifier = NSUserInterfaceItemIdentifier("PDF42.redact.apply")
        redactButton.isEnabled = false
        for v in [header, query, setsHeader, sets, scroll, summary, redactButton] as [NSView] {
            v.translatesAutoresizingMaskIntoConstraints = false
            root.addSubview(v)
        }
        let inset = Inspector42.inset
        NSLayoutConstraint.activate([
            header.topAnchor.constraint(equalTo: root.safeAreaLayoutGuide.topAnchor, constant: Inspector42.top + 4),
            header.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: inset),
            query.topAnchor.constraint(equalTo: header.bottomAnchor, constant: 8),
            query.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: inset),
            query.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset),
            setsHeader.topAnchor.constraint(equalTo: query.bottomAnchor, constant: 14),
            setsHeader.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            sets.topAnchor.constraint(equalTo: setsHeader.bottomAnchor, constant: 6),
            sets.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            scroll.topAnchor.constraint(equalTo: sets.bottomAnchor, constant: 14),
            scroll.leadingAnchor.constraint(equalTo: root.leadingAnchor, constant: inset - 4),
            scroll.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset + 4),
            summary.topAnchor.constraint(equalTo: scroll.bottomAnchor, constant: 8),
            summary.leadingAnchor.constraint(equalTo: header.leadingAnchor),
            summary.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset),
            redactButton.topAnchor.constraint(equalTo: summary.bottomAnchor, constant: 8),
            redactButton.trailingAnchor.constraint(equalTo: root.trailingAnchor, constant: -inset),
            redactButton.bottomAnchor.constraint(equalTo: root.bottomAnchor, constant: -14),
        ])
        root.widthAnchor.constraint(greaterThanOrEqualToConstant: 240).isActive = true
        view = root
        update()
    }

    var enabledPresets: Set<Preset> {
        Set(presetBoxes.filter { $0.state == .on }.compactMap { Preset(rawValue: $0.tag) })
    }

    func setPreset(_ p: Preset, on: Bool) {
        _ = view
        presetBoxes[p.rawValue].state = on ? .on : .off
    }

    func controlTextDidChange(_ obj: Notification) {
        NSObject.cancelPreviousPerformRequests(withTarget: self, selector: #selector(find), object: nil)
        perform(#selector(find), with: nil, afterDelay: 0.3)
    }

    /// Searches every page for the text and the chosen sets.
    @objc func find() {
        guard let pdf = editor?.pdf else { return }
        matches = Self.find(in: pdf, text: query.stringValue, presets: enabledPresets)
        table.reloadData()
        update()
    }

    static func find(in pdf: PDFDocument, text: String, presets: Set<Preset>) -> [Match] {
        var out: [Match] = []
        var seen = Set<String>()
        let needle = text.trimmingCharacters(in: .whitespacesAndNewlines)
        for i in 0..<pdf.pageCount {
            guard let page = pdf.page(at: i), let string = page.string, !string.isEmpty else { continue }
            let ns = string as NSString
            var ranges: [NSRange] = []
            if !needle.isEmpty {
                var from = 0
                while from < ns.length {
                    let r = ns.range(of: needle, options: [.caseInsensitive, .diacriticInsensitive], range: NSRange(location: from, length: ns.length - from))
                    guard r.location != NSNotFound else { break }
                    ranges.append(r)
                    from = NSMaxRange(r)
                }
            }
            for p in presets { ranges += Self.ranges(of: p, in: string) }
            for r in ranges.sorted(by: { $0.location < $1.location }) {
                let key = "\(i):\(r.location):\(r.length)"
                guard !seen.contains(key), let sel = page.selection(for: r) else { continue }
                seen.insert(key)
                out.append(Match(page: i, selection: sel, text: ns.substring(with: r)))
            }
        }
        return out
    }

    /// Matches of a ready set in a page's text.
    static func ranges(of preset: Preset, in text: String) -> [NSRange] {
        let ns = text as NSString
        let all = NSRange(location: 0, length: ns.length)
        func regex(_ pattern: String) -> [NSRange] {
            (try? NSRegularExpression(pattern: pattern, options: [.caseInsensitive]))?.matches(in: text, range: all).map(\.range) ?? []
        }
        switch preset {
        case .emails:
            return regex(#"[A-Z0-9._%+\-]+@[A-Z0-9.\-]+\.[A-Z]{2,}"#)
        case .phones:
            return regex(#"(?<![\d\w])\+?\d[\d  ().\-]{7,}\d(?![\d\w])"#).filter { r in
                let digits = ns.substring(with: r).filter(\.isNumber).count
                return (9...15).contains(digits)
            }
        case .cards:
            return regex(#"(?<!\d)(?:\d[ \-]?){12,18}\d(?!\d)"#).filter { Self.luhn(ns.substring(with: $0).filter(\.isNumber)) }
        case .passports:
            // Russian internal passport (series and number), and letters followed by digits as in most travel passports.
            return regex(#"(?<!\d)\d{2}\s?\d{2}\s?\d{6}(?!\d)"#) + regex(#"(?<![A-Z0-9])[A-Z]{1,2}\d{6,9}(?![A-Z0-9])"#)
        case .names:
            let tagger = NLTagger(tagSchemes: [.nameType])
            tagger.string = text
            var out: [NSRange] = []
            tagger.enumerateTags(in: text.startIndex..<text.endIndex, unit: .word, scheme: .nameType,
                                 options: [.omitWhitespace, .omitPunctuation, .joinNames]) { tag, range in
                if tag == .personalName { out.append(NSRange(range, in: text)) }
                return true
            }
            return out
        }
    }

    static func luhn(_ digits: String) -> Bool {
        guard (13...19).contains(digits.count) else { return false }
        var sum = 0
        for (i, c) in digits.reversed().enumerated() {
            var d = c.wholeNumberValue ?? 0
            if i % 2 == 1 { d *= 2; if d > 9 { d -= 9 } }
            sum += d
        }
        return sum % 10 == 0
    }

    private func update() {
        let checked = matches.filter(\.checked)
        summary.stringValue = matches.isEmpty ? (query.stringValue.isEmpty && enabledPresets.isEmpty ? L("Type text or choose a set to find.") : L("Nothing found"))
            : L("%d found, %d checked", matches.count, checked.count)
        redactButton.isEnabled = !checked.isEmpty
        let sels = checked.map(\.selection)
        sels.forEach { $0.color = NSColor.systemRed.withAlphaComponent(0.35) }
        editor?.pdfView.highlightedSelections = sels.isEmpty ? nil : sels
    }

    func clearMarks() { editor?.pdfView.highlightedSelections = nil }

    // MARK: Table

    func numberOfRows(in tableView: NSTableView) -> Int { matches.count }

    func tableView(_ tableView: NSTableView, viewFor tableColumn: NSTableColumn?, row: Int) -> NSView? {
        let m = matches[row]
        let box = NSButton(checkboxWithTitle: "", target: self, action: #selector(toggled(_:)))
        box.tag = row
        box.state = m.checked ? .on : .off
        box.setAccessibilityLabel(m.text)
        let text = NSTextField(labelWithString: m.text.replacingOccurrences(of: "\n", with: " "))
        text.lineBreakMode = .byTruncatingTail
        let page = NSTextField(labelWithString: L("p. %d", m.page + 1))
        page.textColor = .secondaryLabelColor
        page.font = .systemFont(ofSize: 11)
        page.setContentHuggingPriority(.required, for: .horizontal)
        let row = NSStackView(views: [box, text, page])
        row.spacing = 4
        return row
    }

    @objc private func toggled(_ sender: NSButton) {
        guard matches.indices.contains(sender.tag) else { return }
        matches[sender.tag].checked = sender.state == .on
        update()
    }

    @objc private func rowClicked() {
        let row = table.clickedRow
        guard matches.indices.contains(row), let pdfView = editor?.pdfView else { return }
        pdfView.go(to: matches[row].selection)
    }

    /// Marks the checked matches as redaction areas and opens the confirmation for the whole document.
    @objc func redactChecked() {
        guard let editor, let pdf = editor.pdf else { return }
        let checked = matches.filter(\.checked)
        guard !checked.isEmpty else { return }
        editor.undo?.beginUndoGrouping()
        for m in checked {
            guard let page = pdf.page(at: m.page) else { continue }
            for line in m.selection.selectionsByLine() {
                let r = line.bounds(for: page).insetBy(dx: -1.5, dy: -1.5)
                guard r.width > 0, r.height > 0 else { continue }
                editor.add(RedactOverlay(bounds: r, color: .black), to: page, name: L("Redact"))
            }
        }
        editor.undo?.endUndoGrouping()
        editor.undo?.setActionName(L("Redact"))
        matches = []
        table.reloadData()
        update()
        editor.applyRedactionsAction(nil)
    }
}

extension EditorWindowController {
    var inspectorItem: NSSplitViewItem? { splitViewController.splitViewItems.count > 2 ? splitViewController.splitViewItems[2] : nil }

    @objc func toggleInspectorAction(_ sender: Any?) {
        guard let item = inspectorItem else { return }
        item.animator().isCollapsed.toggle()
        UserDefaults.standard.set(!item.isCollapsed, forKey: "pdf.inspector")
        let redacting = inspectorPane?.tab == .redact
        if item.isCollapsed { redactInspector.clearMarks() } else if redacting { redactInspector.find() } else { inspectorPane?.markups.reload() }
        refreshMarginNumbers()
    }

    /// Markup › Find and Redact…: opens the inspector with the search field ready.
    @objc func findAndRedactAction(_ sender: Any?) {
        guard let item = inspectorItem else { return }
        inspectorPane?.tab = .redact
        if item.isCollapsed { item.isCollapsed = false }
        window?.makeFirstResponder(redactInspector.query)
    }
}
