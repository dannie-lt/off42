import Charts
import SwiftUI
import UIKit

// XLS42 on a phone, the rest of the canvas: XlsChart (a chart of the selection, drawn on the grid), XlsFilter (the
// column's sort and filter sheet), XlsRow (the context bar of a row or column), XlsSheetMenu (a sheet tab's sheet)
// and XlsFormula (the formula keyboard, the argument hint and the coloured references).

/// A whole row or column chosen by its header.
enum SheetLine: Equatable { case rows, columns }

/// A chart of a sheet as the edit session reports it (`charts` of the snapshot).
struct SheetChart: Hashable, Identifiable {
    struct Series: Hashable { var name: String; var points: [Point] }
    struct Point: Hashable { var label: String; var value: Double }

    var id: Int
    var title: String
    var kind: String
    var row: Int
    var column: Int
    var range: String
    var series: [Series]

    /// The size the chart takes on the grid (points), from its anchor cell.
    static let size = CGSize(width: 336, height: 210)

    init?(_ json: [String: Any]) {
        guard let id = json["id"] as? Int else { return nil }
        self.id = id
        title = json["title"] as? String ?? ""
        kind = json["kind"] as? String ?? "bar"
        let anchor = json["anchor"] as? [Int] ?? [0, 0]
        row = anchor.first ?? 0
        column = anchor.count > 1 ? anchor[1] : 0
        range = json["range"] as? String ?? ""
        series = ((json["series"] as? [[String: Any]]) ?? []).map { s in
            Series(name: s["name"] as? String ?? "", points: ((s["points"] as? [[Any]]) ?? []).compactMap { p in
                guard p.count == 2 else { return nil }
                let label = (p[0] as? String) ?? (p[0] as? NSNumber)?.stringValue ?? ""
                return (p[1] as? NSNumber).map { Point(label: label, value: $0.doubleValue) }
            })
        }
    }

    static let kinds = ["bar", "line", "pie", "scatter"]
    static func kindTitle(_ kind: String) -> String { tr("mob_chart_\(kind)") }
}

extension Sheets {
    /// Column letters → zero-based index ("A" → 0, "AA" → 26).
    static func columnIndex(_ name: String) -> Int? {
        var n = 0
        for scalar in name.uppercased().unicodeScalars {
            guard scalar.value >= 65 && scalar.value <= 90 else { return nil }
            n = n * 26 + Int(scalar.value - 64)
        }
        return n > 0 ? n - 1 : nil
    }

    /// "B2" or "B2:C6" → a range (zero-based); nil for other text.
    static func range(_ text: String) -> CellRange? {
        func cell(_ s: Substring) -> CellKey? {
            let letters = s.prefix { $0.isLetter }, digits = s.dropFirst(letters.count)
            guard let column = columnIndex(String(letters)), let row = Int(digits), row > 0 else { return nil }
            return CellKey(row: row - 1, column: column)
        }
        let parts = text.replacingOccurrences(of: "$", with: "").split(separator: ":")
        guard let a = parts.first.flatMap(cell) else { return nil }
        let b = parts.count > 1 ? cell(parts[1]) : a
        guard let b else { return nil }
        return CellRange(anchor: a, focus: b)
    }
}

// MARK: The formula: references, functions and the hint

enum Formula {
    /// A cell/range, whole-row, or whole-column target pointed on the grid.
    enum PointTarget: Equatable {
        case cells(CellRange)
        case rows(Int, Int)
        case columns(Int, Int)
    }

    /// The colours of the references of a formula, in order (the same in the field and on the grid).
    static let colors: [UIColor] = [UIColor(rgb: 0x2B6CDF), UIColor(rgb: 0xD33A2C), UIColor(rgb: 0x8430CE), UIColor(rgb: 0xE8710A),
                                    UIColor(rgb: 0x188038), UIColor(rgb: 0xC2185B)]

    /// Formats a sheet qualifier (`Sheet2!` or `'Лист 2'!`), quoting spaces, non-ASCII characters, leading digits, booleans, or cell-like names.
    static func sheetPrefix(_ name: String?) -> String {
        guard let name, !name.isEmpty else { return "" }
        let scalars = Array(name.unicodeScalars)
        let asciiIdent = scalars.allSatisfy { s in
            (s.value >= 65 && s.value <= 90) || (s.value >= 97 && s.value <= 122) ||
            (s.value >= 48 && s.value <= 57) || s.value == 95 || s.value == 46
        }
        let startsDigit = scalars.first.map { $0.value >= 48 && $0.value <= 57 } ?? false
        let upper = name.uppercased()
        let looksLikeBool = upper == "TRUE" || upper == "FALSE"
        let letters = name.prefix { $0.isASCII && $0.isLetter }
        let digits = name.dropFirst(letters.count)
        let looksLikeCell = !letters.isEmpty && letters.count <= 3 && !digits.isEmpty && digits.allSatisfy { $0.isASCII && $0.isNumber }
        if asciiIdent && !startsDigit && !looksLikeBool && !looksLikeCell {
            return name + "!"
        }
        return "'" + name.replacingOccurrences(of: "'", with: "''") + "'!"
    }

    /// Formats a pointed grid target (`B3`, `B3:D10`, `3:3`, `3:7`, `B:B`, `'Лист 2'!C3`).
    static func formatReference(sheet: String?, target: PointTarget) -> String {
        let prefix = sheetPrefix(sheet)
        switch target {
        case let .cells(range):
            return prefix + range.text
        case let .rows(a, b):
            let r0 = min(a, b) + 1, r1 = max(a, b) + 1
            return "\(prefix)\(r0):\(r1)"
        case let .columns(a, b):
            let c0 = Sheets.columnName(min(a, b)), c1 = Sheets.columnName(max(a, b))
            return "\(prefix)\(c0):\(c1)"
        }
    }

    /// Whether tapping/clicking a cell, row, column, or sheet tab should insert/replace a reference at `caretUTF16`.
    static func canInsertReference(in text: String, caretUTF16: Int, pointed: NSRange?) -> Bool {
        guard text.hasPrefix("=") else { return false }
        let ns = text as NSString
        let pos = min(max(0, caretUTF16), ns.length)
        if let p = pointed, p.location + p.length <= ns.length, pos == p.location + p.length {
            return true
        }
        var inString = false
        var inSheetQuote = false
        var lastNonSpace: Character?
        let prefix = ns.substring(to: pos)
        var idx = prefix.startIndex
        while idx < prefix.endIndex {
            let ch = prefix[idx]
            let nextIdx = prefix.index(after: idx)
            if inString {
                if ch == "\"" {
                    if nextIdx < prefix.endIndex && prefix[nextIdx] == "\"" {
                        idx = prefix.index(after: nextIdx)
                        continue
                    }
                    inString = false
                }
            } else if inSheetQuote {
                if ch == "'" {
                    if nextIdx < prefix.endIndex && prefix[nextIdx] == "'" {
                        idx = prefix.index(after: nextIdx)
                        continue
                    }
                    inSheetQuote = false
                }
            } else if ch == "\"" {
                inString = true
                lastNonSpace = ch
            } else if ch == "'" {
                inSheetQuote = true
                lastNonSpace = ch
            } else if !ch.isWhitespace {
                lastNonSpace = ch
            }
            idx = nextIdx
        }
        if inString || inSheetQuote { return false }
        guard let prev = lastNonSpace else { return false }
        return "=(,;+-*/^&<>:".contains(prev)
    }

    /// Inserts or replaces a pointed reference at `selectionUTF16` (or `pointed`), returning `(text, pointedRange, caretUTF16)`.
    static func insertReference(
        in text: String,
        selectionUTF16: NSRange,
        pointed: NSRange?,
        sheet: String?,
        target: PointTarget,
        replace: Bool
    ) -> (text: String, pointed: NSRange, caretUTF16: Int) {
        let token = formatReference(sheet: sheet, target: target)
        let ns = text as NSString
        let safeLoc = min(max(0, selectionUTF16.location), ns.length)
        let safeEnd = min(max(safeLoc, selectionUTF16.location + selectionUTF16.length), ns.length)
        let targetSpan: NSRange
        if let p = pointed, p.location + p.length <= ns.length,
           replace || (selectionUTF16.length == 0 && safeEnd == p.location + p.length) {
            targetSpan = p
        } else {
            targetSpan = NSRange(location: safeLoc, length: safeEnd - safeLoc)
        }
        let updated = ns.replacingCharacters(in: targetSpan, with: token)
        let tokenLen = (token as NSString).length
        let newSpan = NSRange(location: targetSpan.location, length: tokenLen)
        return (updated, newSpan, targetSpan.location + tokenLen)
    }

    private static func parseBodyRange(_ raw: String, maxRows: Int, maxCols: Int) -> CellRange? {
        let clean = raw.uppercased().replacingOccurrences(of: "$", with: "")
        if let cells = Sheets.range(clean) { return cells }
        let parts = clean.split(separator: ":", omittingEmptySubsequences: false)
        guard parts.count == 2 else { return nil }
        let lhs = String(parts[0]), rhs = String(parts[1])
        if let r0 = Int(lhs), let r1 = Int(rhs), r0 >= 1, r1 >= 1 {
            let a = min(r0, r1) - 1, b = min(max(r0, r1) - 1, max(0, maxRows - 1))
            return CellRange(anchor: CellKey(row: min(a, b), column: 0), focus: CellKey(row: b, column: max(0, maxCols - 1)))
        }
        if let c0 = Sheets.columnIndex(lhs), let c1 = Sheets.columnIndex(rhs) {
            let a = min(c0, c1), b = min(max(c0, c1), max(0, maxCols - 1))
            return CellRange(anchor: CellKey(row: 0, column: min(a, b)), focus: CellKey(row: max(0, maxRows - 1), column: b))
        }
        return nil
    }

    /// The references of a formula (`=SUM(B2:B6)*'Лист 2'!3:3+C:C`), with their place in the text, optional sheet qualifier, cell range, and colour.
    static func references(_ text: String, maxRows: Int = 60, maxCols: Int = 15) -> [(range: NSRange, sheet: String?, cells: CellRange, color: UIColor)] {
        guard text.hasPrefix("="),
              let regex = try? NSRegularExpression(
                  pattern: #"(?:(?:'((?:[^']|'')+)'|([A-Za-z0-9_.]+))!)?(?<![A-Za-z0-9_])(\$?[A-Za-z]{1,3}\$?[0-9]{1,7}(?::\$?[A-Za-z]{1,3}\$?[0-9]{1,7})?|\$?[A-Za-z]{1,3}:\$?[A-Za-z]{1,3}|\$?[0-9]{1,7}:\$?[0-9]{1,7})(?![A-Za-z0-9_(])"#
              )
        else { return [] }
        let ns = text as NSString
        var result: [(NSRange, String?, CellRange, UIColor)] = []
        var colours: [String: UIColor] = [:]
        for match in regex.matches(in: text, range: NSRange(location: 0, length: ns.length)) {
            let bodyRange = match.range(at: 3)
            guard bodyRange.location != NSNotFound else { continue }
            let body = ns.substring(with: bodyRange)
            guard let cells = parseBodyRange(body, maxRows: maxRows, maxCols: maxCols) else { continue }
            var sheetName: String?
            if match.range(at: 1).location != NSNotFound {
                sheetName = ns.substring(with: match.range(at: 1)).replacingOccurrences(of: "''", with: "'")
            } else if match.range(at: 2).location != NSNotFound {
                sheetName = ns.substring(with: match.range(at: 2))
            }
            let key = (sheetName?.uppercased() ?? "") + "!" + body.uppercased().replacingOccurrences(of: "$", with: "")
            let color = colours[key] ?? colors[colours.count % colors.count]
            colours[key] = color
            result.append((match.range, sheetName, cells, color))
        }
        return result
    }

    /// The functions offered while typing, most used first (names as the engine reads them).
    static let functions = ["SUM", "AVERAGE", "IF", "VLOOKUP", "ROUND", "COUNT", "COUNTA", "MIN", "MAX", "SUMIF", "COUNTIF",
                            "AVERAGEIF", "IFERROR", "XLOOKUP", "INDEX", "MATCH", "ABS", "AND", "OR", "NOT", "TODAY", "NOW",
                            "CONCAT", "LEFT", "RIGHT", "MID", "LEN", "UPPER", "LOWER", "TRIM"]
    /// The functions with a one-line description in the hint.
    static let described: Set<String> = ["SUM", "AVERAGE", "IF", "VLOOKUP", "ROUND", "COUNT", "MIN", "MAX"]

    /// The name being typed at the end of the text (letters after "=", an operator or "("), if any.
    static func prefix(_ text: String) -> String? {
        guard text.hasPrefix("=") else { return nil }
        let tail = text.reversed().prefix { $0.isLetter }
        guard !tail.isEmpty else { return nil }
        let before = text.dropLast(tail.count).last
        guard let before, "=(+-*/^&,;:<> ".contains(before) else { return nil }
        return String(tail.reversed()).uppercased()
    }

    /// The function whose parentheses the end of the text is in.
    static func enclosing(_ text: String) -> String? {
        guard text.hasPrefix("=") else { return nil }
        var depth = 0
        let chars = Array(text)
        var i = chars.count - 1
        while i >= 0 {
            if chars[i] == ")" { depth += 1 } else if chars[i] == "(" {
                if depth == 0 {
                    var j = i - 1
                    while j >= 0, chars[j].isLetter { j -= 1 }
                    let name = String(chars[(j + 1)..<i]).uppercased()
                    return name.isEmpty ? nil : name
                }
                depth -= 1
            }
            i -= 1
        }
        return nil
    }
}

/// The formula keyboard (XlsFormula): frequent functions, digits and operators; "ABC" returns to the system keyboard.
struct FormulaKeypad: View {
    let insert: (String) -> Void
    let backspace: () -> Void
    let enter: () -> Void
    let letters: () -> Void

    private let functions = ["SUM", "AVERAGE", "IF", "VLOOKUP", "ROUND"]
    private let rows: [[String]] = [["7", "8", "9", "(", ")", "⌫"], ["4", "5", "6", "*", "/", "^"],
                                    ["1", "2", "3", "+", "-", "&"], ["0", ".", ",", ":", "=", "↵"]]

    var body: some View {
        VStack(spacing: 8) {
            HStack(spacing: 6) {
                ForEach(functions, id: \.self) { name in
                    key(name, id: "fkey-\(name)", alt: true, size: 13) { insert(name + "(") }
                }
                key("ABC", id: "fkey-abc", alt: true, size: 13, label: tr("mob_keyboard_abc")) { letters() }
            }
            ForEach(rows.indices, id: \.self) { r in
                HStack(spacing: 6) {
                    ForEach(rows[r], id: \.self) { k in
                        switch k {
                        case "⌫":
                            iconKey("deleteBack", id: "fkey-backspace", label: tr("mob_backspace"), action: backspace)
                        case "↵":
                            iconKey("check", id: "fkey-enter", label: tr("done"), action: enter)
                        default:
                            key(k, id: "fkey-\(Self.keyName(k))", alt: !k.first!.isNumber && k != ".") { insert(k) }
                        }
                    }
                }
            }
        }
        .padding(.horizontal, 6).padding(.top, 8).padding(.bottom, 6)
        .background(Color(uiColor: .secondarySystemBackground))
    }

    static func keyName(_ k: String) -> String {
        switch k {
        case "(": "open"
        case ")": "close"
        case "*": "times"
        case "/": "divide"
        case "^": "power"
        case "+": "plus"
        case "-": "minus"
        case "&": "join"
        case ".": "point"
        case ",": "comma"
        case ":": "colon"
        case "=": "equals"
        default: k
        }
    }

    private func key(_ title: String, id: String, alt: Bool = false, size: CGFloat = 19, label: String? = nil,
                     action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.system(size: size, weight: alt ? .medium : .regular)).lineLimit(1).minimumScaleFactor(0.6)
                .frame(maxWidth: .infinity).frame(height: 44)
                .background(alt ? Color(uiColor: .tertiarySystemFill) : Color(uiColor: .systemBackground), in: RoundedRectangle(cornerRadius: 8))
                .foregroundStyle(Color(uiColor: .label))
                .shadow(color: .black.opacity(0.18), radius: 0, y: 1)
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label ?? title)
        .accessibilityIdentifier(id)
    }

    private func iconKey(_ symbol: String, id: String, label: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            KitIcon(name: symbol, side: 22)
                .frame(maxWidth: .infinity).frame(height: 44)
                .background(Color(uiColor: .tertiarySystemFill), in: RoundedRectangle(cornerRadius: 8))
                .foregroundStyle(Color(uiColor: .label))
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityIdentifier(id)
    }
}

/// The argument hint and the matching functions, above the keyboard while a formula is typed.
struct FormulaAssist: View {
    let text: String
    let pick: (String) -> Void

    var body: some View {
        let prefix = Formula.prefix(text)
        let matches = prefix.map { p in Formula.functions.filter { $0.hasPrefix(p) && $0 != p } } ?? []
        let current = Formula.enclosing(text)
        if !matches.isEmpty || current != nil {
            VStack(alignment: .leading, spacing: 0) {
                if let current {
                    hint(current).padding(.horizontal, 14).padding(.vertical, 8)
                        .accessibilityElement(children: .combine)
                        .accessibilityIdentifier("formula-hint")
                }
                if !matches.isEmpty {
                    if current != nil { Divider() }
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 6) {
                            ForEach(matches.prefix(8), id: \.self) { name in
                                Chip(title: name, selected: false, identifier: "formula-suggest-\(name)") { pick(name) }
                            }
                        }
                        .padding(.horizontal, 10).padding(.vertical, 6)
                    }
                }
            }
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(Theme.sheet)
            .overlay(alignment: .top) { Divider() }
        }
    }

    private func hint(_ name: String) -> some View {
        HStack(spacing: 0) {
            Text(name).fontWeight(.semibold)
            Text("(…)")
            if Formula.described.contains(name) {
                Text(" — " + tr("mob_fn_\(name.lowercased())")).foregroundStyle(Theme.sub)
            }
        }
        .font(.footnote)
        .lineLimit(2)
    }
}

// MARK: The chart on the grid and its sheet

/// A chart as it is drawn on the grid: white card, title, Swift Charts plot (pages and charts stay white in dark mode).
struct SheetChartCard: View {
    let chart: SheetChart
    var selected = false

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            if !chart.title.isEmpty {
                Text(chart.title).font(.subheadline.weight(.semibold)).lineLimit(1)
            }
            plot
        }
        .padding(.horizontal, 14).padding(.top, 12).padding(.bottom, 8)
        .frame(width: SheetChart.size.width, height: SheetChart.size.height, alignment: .topLeading)
        .background(Color.white, in: RoundedRectangle(cornerRadius: 6))
        .overlay(RoundedRectangle(cornerRadius: 6).stroke(selected ? Theme.accent : Color.black.opacity(0.15), lineWidth: selected ? 2 : 1))
        .environment(\.colorScheme, .light)
        .foregroundStyle(Color(red: 0.11, green: 0.11, blue: 0.12))
    }

    private struct Mark: Identifiable { let id: Int; let series: String; let label: String; let value: Double; let x: Int }

    private var marks: [Mark] {
        var out: [Mark] = []
        for s in chart.series {
            for (i, p) in s.points.enumerated() { out.append(Mark(id: out.count, series: s.name, label: p.label, value: p.value, x: i)) }
        }
        return out
    }

    @ViewBuilder
    private var plot: some View {
        let marks = marks
        switch chart.kind {
        case "pie":
            Chart(marks.filter { $0.series == chart.series.first?.name }) { m in
                SectorMark(angle: .value(m.label, max(0, m.value)), innerRadius: .ratio(0.0))
                    .foregroundStyle(by: .value("label", m.label))
            }
            .chartLegend(position: .trailing)
        case "line":
            Chart(marks) { m in
                LineMark(x: .value("x", m.label), y: .value("y", m.value)).foregroundStyle(by: .value("series", m.series))
                PointMark(x: .value("x", m.label), y: .value("y", m.value)).foregroundStyle(by: .value("series", m.series))
            }
        case "scatter":
            Chart(marks) { m in
                PointMark(x: .value("x", Double(m.label) ?? Double(m.x)), y: .value("y", m.value)).foregroundStyle(by: .value("series", m.series))
            }
        default:
            Chart(marks) { m in
                BarMark(x: .value("x", m.label), y: .value("y", m.value)).foregroundStyle(by: .value("series", m.series))
                    .position(by: .value("series", m.series))
            }
        }
    }
}

/// XlsChart: the chart sheet — type chips, the data range, the title; Insert for a new chart, Delete for one on the
/// grid. Every change is a command of the edit session (one Undo step).
struct SheetChartSheet: View {
    let controller: SheetController
    /// The chart being changed, nil to insert one from the selection.
    let chart: SheetChart?
    let close: () -> Void
    @State private var kind = "bar"
    @State private var title = ""

    var body: some View {
        KitSheet(title: tr("mob_chart"), primary: chart == nil ? tr("markup_insert") : tr("done"),
                 primaryIdentifier: "chart-insert", closeIdentifier: "chart-close", close: close, action: apply) {
            KitChoices(items: SheetChart.kinds.map { ($0, SheetChart.kindTitle($0)) }, selection: $kind, identifier: "chart-kind")
            HStack(spacing: 10) {
                VStack(alignment: .leading, spacing: 0) {
                    Text(tr("mob_chart_data")).font(.caption).foregroundStyle(Theme.sub)
                    Text(chart?.range ?? controller.chartRange).font(.subheadline.monospaced()).accessibilityIdentifier("chart-range")
                }
                .padding(.horizontal, 14).frame(maxWidth: .infinity, minHeight: 56, alignment: .leading)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                .accessibilityElement(children: .combine)
                KitField(text: $title, placeholder: tr("mob_chart_title"), identifier: "chart-title")
                    .frame(maxWidth: .infinity)
            }
            if let chart {
                KitSheetRow(symbol: "trash", title: tr("mob_delete"), danger: true, identifier: "chart-delete") {
                    controller.deleteChart(chart.id)
                    close()
                }
            }
        }
        .onAppear {
            kind = chart?.kind ?? "bar"
            title = chart?.title ?? ""
        }
    }

    private func apply() {
        if let chart {
            controller.updateChart(chart.id, kind: kind, title: title)
        } else {
            controller.addChart(kind: kind, title: title)
        }
        close()
    }
}

// MARK: Sort and filter

/// XlsFilter: the sheet of a column — sort both ways, show the rows whose column contains a text (typed, or one of the
/// column's values), clear the filter. The engine filters by one "contains" text; ticking several values is not
/// available yet, so the values are a pick list, not checkboxes.
struct SheetFilterSheet: View {
    let controller: SheetController
    let close: () -> Void
    @State private var text = ""

    var body: some View {
        let column = controller.selection.focus.column
        let header = controller.headerText(column)
        KitSheet(title: tr("mob_filter_title", Sheets.columnName(column), header), primary: tr("markup_apply"),
                 primaryIdentifier: "filter-apply", primaryEnabled: !text.isEmpty, closeIdentifier: "filter-close",
                 close: close, action: { controller.filter(text); close() }) {
            HStack(spacing: 10) {
                KitSecondaryButton(title: tr("mob_sort_ascending"), identifier: "sort-ascending") { controller.sort(descending: false); close() }
                KitSecondaryButton(title: tr("mob_sort_descending"), identifier: "sort-descending") { controller.sort(descending: true); close() }
            }
            KitLabel(text: tr("mob_filter_hint", Sheets.columnName(column)))
            HStack(spacing: 10) {
                KitIcon(name: "search", side: 18).foregroundStyle(Theme.sub)
                TextField(tr("mob_filter_contains"), text: $text).font(.body).accessibilityIdentifier("filter-field")
            }
            .padding(.horizontal, 12).frame(height: 44)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            let values = controller.columnValues(column)
            if !values.isEmpty {
                VStack(spacing: 0) {
                    ForEach(values.indices, id: \.self) { i in
                        let value = values[i]
                        Button { text = value.text } label: {
                            HStack(spacing: 14) {
                                KitIcon(name: text == value.text ? "checkCircle" : "circle", side: 22)
                                    .foregroundStyle(text == value.text ? Theme.accent : Theme.sub)
                                Text(value.text).font(.body).lineLimit(1)
                                Spacer(minLength: 0)
                                Text("\(value.count)").font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                            }
                            .frame(minHeight: 44).contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("filter-value-\(i)")
                        .accessibilityAddTraits(text == value.text ? .isSelected : [])
                    }
                }
            }
            if controller.sheet.filter != nil {
                KitSheetRow(symbol: "filter", title: tr("mob_clear_filter"), identifier: "filter-clear") { controller.clearFilter(); close() }
            }
        }
        .onAppear { text = controller.sheet.filterColumn == column ? controller.sheet.filter ?? "" : "" }
    }
}

// MARK: Sheet tabs

/// XlsSheetMenu: a tab's sheet — rename, duplicate, move, delete (red, last). Hiding, protecting and tab colours have
/// no command in the edit session yet; they are shown disabled with the reason.
struct SheetTabSheet: View {
    let controller: SheetController
    let sheet: Int
    let rename: () -> Void
    let delete: () -> Void
    let close: () -> Void

    var body: some View {
        let name = controller.sheets.indices.contains(sheet) ? controller.sheets[sheet] : ""
        KitSheet(title: tr("mob_sheet_menu_title", name), closeIdentifier: "tab-menu-close", close: close) {
            VStack(spacing: 0) {
                KitSheetRow(symbol: "rename", title: tr("mob_rename"), identifier: "tab-rename") { close(); rename() }
                KitSheetRow(symbol: "duplicate", title: tr("mob_duplicate"), identifier: "tab-duplicate") { controller.duplicateSheet(sheet); close() }
                KitSheetRow(symbol: "moveLeft", title: tr("mob_move_left"), identifier: "tab-move-left") { controller.moveSheet(sheet, by: -1); close() }
                    .disabled(sheet == 0).opacity(sheet == 0 ? 0.4 : 1)
                KitSheetRow(symbol: "moveRight", title: tr("mob_move_right"), identifier: "tab-move-right") { controller.moveSheet(sheet, by: 1); close() }
                    .disabled(sheet >= controller.sheets.count - 1).opacity(sheet >= controller.sheets.count - 1 ? 0.4 : 1)
                KitSheetRow(symbol: "eyeOff", title: tr("mob_hide_sheet"), subtitle: tr("mob_sheet_na"), identifier: "tab-hide") {}
                    .disabled(true).opacity(0.4)
                KitSheetRow(symbol: "lock", title: tr("mob_protect_sheet"), subtitle: tr("mob_sheet_na"), identifier: "tab-protect") {}
                    .disabled(true).opacity(0.4)
                if controller.sheets.count > 1 {
                    KitSheetRow(symbol: "trash", title: tr("mob_delete"), danger: true, identifier: "tab-delete") { close(); delete() }
                }
            }
        }
    }
}

// MARK: Controller commands

extension SheetController {
    /// The range of a new chart: the selection, or the table around the cell when one cell is selected.
    var chartRange: String {
        if !selection.isSingle {
            let bottom = min(selection.bottom, max(sheet.usedRows - 1, selection.top))
            let right = min(selection.right, max(sheet.usedColumns - 1, selection.left))
            return CellRange(anchor: CellKey(row: selection.top, column: selection.left), focus: CellKey(row: bottom, column: right)).text
        }
        let rows = max(sheet.usedRows, 1), columns = max(sheet.usedColumns, 1)
        return CellRange.address(0, 0) + ":" + CellRange.address(rows - 1, columns - 1)
    }

    func addChart(kind: String, title: String) {
        let range = Sheets.range(chartRange) ?? selection
        // Under the data, at its left edge: on a phone the chart is then in view beside what it shows.
        let anchor = CellRange.address(min(range.bottom + 2, Engine.maxRows - 1), range.left)
        run(["command": "add_chart", "sheet": index, "kind": kind, "range": chartRange, "title": title, "anchor": anchor])
    }

    func updateChart(_ id: Int, kind: String, title: String) {
        run(["command": "update_chart", "sheet": index, "id": id, "kind": kind, "title": title])
    }

    func deleteChart(_ id: Int) { run(["command": "delete_chart", "sheet": index, "id": id]) }

    /// The text of the column's first row (its header).
    func headerText(_ column: Int) -> String { sheet.cells[CellKey(row: 0, column: column)] ?? "" }

    /// The column's distinct values under the header, with how often each appears (at most 50, in sheet order).
    func columnValues(_ column: Int) -> [(text: String, count: Int)] {
        var order: [String] = []
        var counts: [String: Int] = [:]
        for row in 1..<max(sheet.usedRows, 1) {
            guard let text = sheet.cells[CellKey(row: row, column: column)], !text.isEmpty else { continue }
            if counts[text] == nil { order.append(text) }
            counts[text, default: 0] += 1
        }
        return order.prefix(50).map { ($0, counts[$0] ?? 0) }
    }

    func duplicateSheet(_ sheet: Int) {
        guard sheets.indices.contains(sheet) else { return }
        var name = tr("mob_copy_name", sheets[sheet]), n = 2
        while sheets.contains(name) { name = tr("mob_copy_name", sheets[sheet]) + " \(n)"; n += 1 }
        if let result = run(["command": "duplicate_sheet", "sheet": sheet, "name": name]) as? [String: Any], let new = result["sheet"] as? Int {
            show(new)
        } else if let new = sheets.firstIndex(of: name) {
            show(new)
        }
    }

    func moveSheet(_ sheet: Int, by delta: Int) {
        let target = sheet + delta
        guard sheets.indices.contains(sheet), sheets.indices.contains(target) else { return }
        let showing = index == sheet
        run(["command": "reorder_sheet", "sheet": sheet, "index": target])
        if showing { show(target) }
    }

    // MARK: XlsRow: the clipboard of a row, column or range

    /// The selection limited to the used part of the sheet (a whole row or column is copied as far as it has cells).
    var usedSelection: CellRange {
        let bottom = max(selection.top, min(selection.bottom, sheet.usedRows - 1))
        let right = max(selection.left, min(selection.right, sheet.usedColumns - 1))
        return CellRange(anchor: CellKey(row: selection.top, column: selection.left), focus: CellKey(row: bottom, column: right))
    }

    /// Copies the selection as tab-separated text (formulas as typed), the format other apps paste as a table.
    func copy() {
        let range = usedSelection
        let text = (range.top...range.bottom).map { r in
            (range.left...range.right).map { c in
                let key = CellKey(row: r, column: c)
                return sheet.inputs[key] ?? sheet.cells[key] ?? ""
            }.joined(separator: "\t")
        }.joined(separator: "\n")
        UIPasteboard.general.string = text
    }

    func cut() {
        copy()
        run(["command": "clear", "sheet": index, "range": usedSelection.text])
    }

    var canPaste: Bool { UIPasteboard.general.hasStrings }

    /// Pastes tab-separated text at the top left of the selection (one Undo step).
    func paste() {
        guard let text = UIPasteboard.general.string, !text.isEmpty else { return }
        var lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        if lines.last == "" { lines.removeLast() }
        let values = lines.map { $0.components(separatedBy: "\t") }
        let width = values.map(\.count).max() ?? 1
        let padded = values.map { $0 + Array(repeating: "", count: width - $0.count) }
        let end = CellRange.address(selection.top + padded.count - 1, selection.left + width - 1)
        run(["command": "set_cells", "sheet": index, "range": CellRange.address(selection.top, selection.left) + ":" + end, "values": padded])
    }
}
