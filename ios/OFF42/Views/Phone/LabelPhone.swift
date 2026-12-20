import PDFKit
import SwiftUI
import UniformTypeIdentifiers

// LBL42 on a phone (canvas LblEdit, LblData, LblBarcode, LblSheet, LblPrint, LblPrinters, LblSaveAs), on the label
// lines of the session's label job (`LabelSheetDraft`). Every sheet is drawn from an LBL42 label template (engine
// `labelNew` / `labelSetData` / `labelAddField` / `labelSetOutput`): a text field on top and the code field across the
// label's width less the margins, so EAN-13 and UPC-A fit common labels (70×37 mm). The engine's `labelCall("check")`
// runs before every sheet, print and printer file; its problems are shown instead of a label with a missing code.

/// Codes offered on labels: the 2-D codes, Code 128 and the linear retail codes.
let labelCodeFormats = ["qr", "datamatrix", "code128", "ean13", "upca", "code39", "aztec"]

/// A problem the engine's check found ("Label 1: … at least 29.3 mm").
struct LabelProblem: Error {
    let message: String
}

extension LabelSheetDraft {
    /// The label's size in millimetres: the stock's, or the custom size.
    var labelSize: (width: Double, height: Double) {
        if stockID == "custom" || stock == nil { return (customWidth, customHeight) }
        return (stock?.width ?? customWidth, stock?.height ?? customHeight)
    }

    /// The label lines as the template's data: columns Text and Code, each line repeated for its copies.
    var tableRows: [[String]] {
        parseLabelLines(text: lines).flatMap { entry in
            Array(repeating: [entry.text, (entry.code?.isEmpty == false ? entry.code! : entry.text)], count: Int(max(1, min(entry.copies, 1000))))
        }
    }

    /// The LBL42 template of this job (engine LabelDocument JSON).
    func template(output: LabelOutput? = nil) throws -> String {
        let (width, height) = labelSize
        var doc = try labelNew(widthMm: width, heightMm: height)
        doc = try labelSetData(documentJson: doc, table: LabelTable(headers: ["Text", "Code"], rows: tableRows, source: ""))
        let margin = min(2, width / 10)
        doc = try labelAddField(documentJson: doc, column: "Text", format: "", x: margin, y: margin, width: width - 2 * margin,
                                height: codeFormat == nil ? height - 2 * margin : height * 0.3)
        if let code = codeFormat {
            doc = try labelAddField(documentJson: doc, column: "Code", format: code, x: margin, y: height * 0.36, width: width - 2 * margin, height: height * 0.6)
        }
        if let output { doc = try labelSetOutput(documentJson: doc, output: output) }
        return doc
    }

    /// The template set to print on the sheet's stock from the chosen first place, as a `labelCall` request.
    func sheetRequest() throws -> String {
        var doc = try template()
        let output = try labelOutput(documentJson: doc)
        doc = try labelSetOutput(documentJson: doc, output: LabelOutput(target: "sheet", stock: stockID == "custom" ? "custom" : (stock?.id ?? ""),
                                                                    printer: output.printer, rollGapMm: output.rollGapMm,
                                                                    darkness: output.darkness, cut: output.cut))
        guard var json = try JSONSerialization.jsonObject(with: Data(doc.utf8)) as? [String: Any] else { throw LabelProblem(message: "") }
        var out = json["output"] as? [String: Any] ?? [:]
        if stockID == "custom" { out["custom"] = ["gapX": gapX, "gapY": gapY] }
        let first = max(1, Int(first))
        if first > 1 { out["used"] = Array(0..<(first - 1)) }
        json["output"] = out
        let request = try JSONSerialization.data(withJSONObject: ["document": json])
        return String(decoding: request, as: UTF8.self)
    }

    /// The engine's check of a request: the first problem, as "Label n: message".
    static func check(_ request: String) throws {
        let response = try labelCall(name: "check", requestJson: request)
        if let root = try? JSONSerialization.jsonObject(with: Data(response.utf8)) as? [String: Any],
           let problem = (root["problems"] as? [[String: Any]])?.first {
            let label = ((problem["label"] as? NSNumber)?.intValue ?? 0) + 1
            throw LabelProblem(message: tr("mob_lbl_problem", label, problem["message"] as? String ?? ""))
        }
    }

    /// Linear codes that need the code field across the label (the quick layout gives a code 43 % of the width).
    static let wideCodes: Set<String> = ["ean13", "upca", "code39"]

    /// The checked sheet PDF: the engine's check runs first (a problem is thrown instead of drawing a sheet without the
    /// code). Wide linear codes are drawn from the template; other jobs use the quick sheet layout, whose text stays
    /// selectable and searchable in the PDF.
    func checkedSheetPdf() throws -> Data {
        let request = try sheetRequest()
        try Self.check(request)
        if !Self.wideCodes.contains(codeFormat ?? "") {
            let isCustom = stockID == "custom"
            return try labelSheetPdf(request: LabelSheetRequest(
                stock: isCustom ? "custom" : (stock?.id ?? ""), width: isCustom ? customWidth : 0, height: isCustom ? customHeight : 0,
                gapX: isCustom ? gapX : 0, gapY: isCustom ? gapY : 0, firstSlot: UInt32(max(1, first)), codeFormat: codeFormat,
                labels: parseLabelLines(text: lines)))
        }
        let response = try labelCall(name: "sheetPdf", requestJson: request)
        let encoded = (try? JSONSerialization.jsonObject(with: Data(response.utf8), options: .fragmentsAllowed) as? String) ?? ""
        guard let data = Data(base64Encoded: encoded) else { throw LabelProblem(message: tr("file_unwritable")) }
        return data
    }

    /// A roll printer's file (ZPL, TSPL, EZPL, Brother, SBPL) of the job, after the engine's check.
    func printerFile(_ printer: LabelPrinter, darkness: UInt8?, cut: Bool) throws -> PrinterFile {
        let output = LabelOutput(target: "roll", stock: stock?.id ?? "", printer: printer.id, rollGapMm: printer.defaultGapMm, darkness: darkness, cut: cut)
        let doc = try template(output: output)
        try Self.check(String(decoding: try JSONSerialization.data(withJSONObject: ["document": try JSONSerialization.jsonObject(with: Data(doc.utf8))]), as: UTF8.self))
        return try labelPrinterFile(documentJson: doc)
    }
}

// MARK: - The screen

struct LabelPhoneScreen: View {
    @Environment(AppModel.self) private var model
    @Bindable var draft: LabelSheetDraft
    @State private var sheet: LabelPhoneSheet?
    @State private var problem: String?
    @State private var pdf: Data?
    @State private var preview: UIImage?
    @State private var pages = 0
    @State private var printers = false
    @State private var editing = false

    enum LabelPhoneSheet: String, Identifiable { case stock, data, code; var id: String { rawValue } }

    private var key: String {
        "\(draft.stockID ?? "")|\(draft.customWidth)|\(draft.customHeight)|\(draft.gapX)|\(draft.gapY)|\(draft.first)|\(draft.codeFormat ?? "")|\(draft.lines)"
    }

    var body: some View {
        ZStack(alignment: .bottomTrailing) {
            ScrollView {
                VStack(spacing: 12) {
                    if let problem {
                        KitBanner(text: problem).accessibilityIdentifier("label-problem")
                    }
                    if editing {
                        LabelEditCard(draft: draft)
                    } else if let preview {
                        Image(uiImage: preview).resizable().scaledToFit()
                            .background(Color.white)
                            .shadow(color: .black.opacity(0.15), radius: 3, y: 1)
                            .accessibilityLabel(tr("pdf_page", 1, max(pages, 1)))
                            .accessibilityIdentifier("sheet-preview")
                    }
                    Text(status).font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
                        .padding(.horizontal, 12).padding(.vertical, 6)
                        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.tagRadius + 2, style: .continuous))
                        .accessibilityIdentifier("sheet-status")
                }
                .padding(16)
                .padding(.bottom, 24)
            }
            .background(Theme.desk)
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            KitActionBar(items: [
                KitAction(symbol: "labels", label: tr("labels_stock"), identifier: "label-stock") { sheet = .stock },
                KitAction(symbol: "table", label: tr("mob_lbl_data"), identifier: "label-data") { sheet = .data },
                KitAction(symbol: "barcode", label: tr("mob_lbl_code"), identifier: "label-code") { sheet = .code },
                KitAction(symbol: "pen", label: tr("mob_edit"), identifier: "label-edit", kind: editing ? .on : .normal) { editing.toggle() },
                // Print is the screen's main command: the dock's last item (Apple), not a floating button over the dock.
                KitAction(symbol: "printer", label: tr("mob_lbl_print"), identifier: "label-print", enabled: pdf != nil) { printSheet() },
            ])
        }
        .kitAppBar(tr("labels_title"), subtitle: draft.stockID == "custom" ? tr("labels_custom") : draft.stock?.name ?? "", nav: .back,
                   navIdentifier: "editor-back", onNav: { model.selectedTool[.labels] = nil }) {
            KitMore(identifier: "save-menu") {
                Button { if let pdf { model.output(name: "labels.pdf", bytes: pdf) } } label: { Label(tr("save_pdf"), suite: "download") }
                    .disabled(pdf == nil).accessibilityIdentifier("sheet-save")
                Button { printers = true } label: { Label(tr("mob_lbl_roll"), suite: "printer") }
                    .accessibilityIdentifier("label-roll")
            }
        }
        .sheet(item: $sheet) { which in
            Group {
                switch which {
                case .stock: LabelStockSheet(draft: draft) { sheet = nil }
                case .data: LabelDataSheet(draft: draft) { sheet = nil }
                case .code: LabelCodeSheet(draft: draft) { sheet = nil }
                }
            }
            .kitSheet([.medium, .large])
        }
        .sheet(isPresented: $printers) { LabelPrintersSheet(draft: draft) { printers = false }.kitSheet([.large]) }
        .task {
            if draft.stocks.isEmpty { draft.stocks = (try? await Engine.run { try labelStocks() }) ?? [] }
        }
        .task(id: key) {
            // A changed input invalidates the sheet: nothing stale can be saved or printed while it is drawn anew.
            pdf = nil
            try? await Task.sleep(for: .milliseconds(300))
            guard !Task.isCancelled, !draft.stocks.isEmpty else { return }
            await render()
        }
        .onChange(of: draft.stocks.count) { _, _ in Task { await render() } }
    }

    private var status: String {
        let count = draft.tableRows.count
        return pdf == nil ? tr("mob_lbl_labels_n", count) : tr("labels_status", count, max(pages, 1))
    }

    private func render() async {
        do {
            let draft = draft
            let bytes = try await Engine.run { try draft.checkedSheetPdf() }
            pdf = bytes
            problem = nil
            let document = PDFDocument(data: bytes)
            pages = document?.pageCount ?? 0
            preview = document?.page(at: 0)?.thumbnail(of: CGSize(width: 840, height: 1188), for: .mediaBox)
        } catch let found as LabelProblem {
            problem = found.message
            pdf = nil
            preview = nil
        } catch {
            problem = error.engineMessage
            pdf = nil
            preview = nil
        }
    }

    /// LblPrint: the system print dialog with the checked sheet (the check runs again first).
    private func printSheet() {
        Task {
            await render()
            guard let pdf, problem == nil else { return }
            let controller = UIPrintInteractionController.shared
            let info = UIPrintInfo(dictionary: nil)
            info.jobName = "labels"
            info.outputType = .general
            controller.printInfo = info
            controller.printingItem = pdf
            controller.present(animated: true)
        }
    }
}

/// LblEdit: one label of the current data row, drawn by the engine (`labelRowPng`), with the row stepper.
private struct LabelEditCard: View {
    let draft: LabelSheetDraft
    @State private var row = 0
    @State private var image: UIImage?
    @State private var problem: String?

    var body: some View {
        let rows = draft.tableRows
        VStack(spacing: 12) {
            Group {
                if let image { Image(uiImage: image).resizable().scaledToFit() } else { Color.white.frame(height: 160) }
            }
            .background(Color.white)
            .shadow(color: .black.opacity(0.15), radius: 3, y: 1)
            .accessibilityLabel(rows.indices.contains(row) ? rows[row].joined(separator: ", ") : "")
            .accessibilityIdentifier("label-card")
            Text("\(NumberField.format(draft.labelSize.width)) × \(NumberField.format(draft.labelSize.height)) mm")
                .font(.footnote).foregroundStyle(Theme.sub)
            if let problem { KitBanner(text: problem) }
            HStack {
                IconButton(symbol: "prev", label: tr("mob_ppt_back"), identifier: "label-row-previous") { row = max(0, row - 1) }
                    .disabled(row == 0)
                Spacer()
                Text(tr("mob_lbl_row", row + 1) + (rows.indices.contains(row) ? ": " + rows[row][0] : ""))
                    .font(.subheadline.weight(.semibold)).lineLimit(1)
                    .accessibilityIdentifier("label-row")
                Spacer()
                IconButton(symbol: "next", label: tr("mob_ppt_next"), identifier: "label-row-next") { row = min(rows.count - 1, row + 1) }
                    .disabled(row >= rows.count - 1)
            }
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        }
        .task(id: "\(row)|\(draft.lines)|\(draft.codeFormat ?? "")|\(draft.stockID ?? "")") {
            do {
                let doc = try draft.template()
                let index = UInt32(row)
                let png = try await Engine.run { try labelRowPng(documentJson: doc, row: index, dpi: 200) }
                image = UIImage(data: png)
                problem = nil
            } catch { problem = error.engineMessage }
        }
    }
}

/// LblSheet: the stock (or a custom size) and the first free place on the sheet, chosen on a picture of the sheet.
private struct LabelStockSheet: View {
    @Bindable var draft: LabelSheetDraft
    let close: () -> Void
    @State private var query = ""

    var body: some View {
        KitSheet(title: tr("labels_stock"), closeIdentifier: "label-stock-close", close: close) {
            KitField(text: $query, placeholder: tr("marks_search"), identifier: "label-stock-search")
            let q = query.lowercased()
            let stocks = draft.stocks.filter { q.isEmpty || stockTitle($0).lowercased().contains(q) }.prefix(q.isEmpty ? 8 : 40)
            ForEach(Array(stocks), id: \.id) { stock in
                LabelChoiceRow(title: stock.name, subtitle: "\(stock.columns)×\(stock.rows) · \(NumberField.format(stock.width))×\(NumberField.format(stock.height)) mm",
                          selected: draft.stockID == stock.id, identifier: "label-stock-\(stock.id)") { draft.stockID = stock.id; draft.first = 1 }
            }
            LabelChoiceRow(title: tr("labels_custom"), selected: draft.stockID == "custom", identifier: "label-stock-custom") { draft.stockID = "custom" }
            if draft.stockID == "custom" {
                NumberField(title: tr("width_mm"), value: $draft.customWidth, invalidateOnError: true, identifier: "label-width")
                NumberField(title: tr("height_mm"), value: $draft.customHeight, invalidateOnError: true, identifier: "label-height")
            } else if let stock = draft.stock {
                KitLabel(text: tr("labels_first"))
                // The sheet's places: tap the first free one (the ones before it stay empty).
                let columns = Array(repeating: GridItem(.flexible(), spacing: 4), count: Int(max(1, stock.columns)))
                LazyVGrid(columns: columns, spacing: 4) {
                    ForEach(0..<Int(stock.columns * stock.rows), id: \.self) { i in
                        Button { draft.first = Double(i + 1) } label: {
                            RoundedRectangle(cornerRadius: 3, style: .continuous)
                                .fill(i + 1 < Int(draft.first) ? Theme.surface2 : (i + 1 == Int(draft.first) ? Theme.accent : Theme.page))
                                .overlay(RoundedRectangle(cornerRadius: 3, style: .continuous).stroke(Theme.line))
                                .frame(minHeight: 28)
                        }
                        .buttonStyle(.plain)
                        .accessibilityLabel(tr("mob_lbl_place", i + 1))
                        .accessibilityAddTraits(i + 1 == Int(draft.first) ? .isSelected : [])
                        .accessibilityIdentifier("label-place-\(i + 1)")
                    }
                }
                .padding(8)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            }
        }
    }
}

/// LblData: the labels as rows (text, code, copies) edited in place, or imported from a CSV/TSV/XLSX/XLS/ODS file
/// (engine `labelImport`, first sheet, header row) with its text and code columns chosen.
private struct LabelDataSheet: View {
    @Bindable var draft: LabelSheetDraft
    let close: () -> Void
    @State private var importing = false
    @State private var table: LabelTable?
    @State private var textColumn = 0
    @State private var codeColumn = 1
    @State private var failure: String?

    var body: some View {
        KitSheet(title: tr("mob_lbl_data"), primary: table == nil ? nil : tr("markup_apply"), primaryIdentifier: "label-import-apply",
                 closeIdentifier: "label-data-close", close: close, action: applyImport) {
            if let failure { KitBanner(text: failure) }
            if let table {
                KitLabel(text: tr("mob_lbl_text_column"))
                KitChoices(items: table.headers.indices.map { ($0, table.headers[$0]) }, selection: $textColumn, identifier: "label-import-text")
                KitLabel(text: tr("mob_lbl_code_column"))
                KitChoices(items: table.headers.indices.map { ($0, table.headers[$0]) }, selection: $codeColumn, identifier: "label-import-code")
                Text(tr("mob_lbl_labels_n", table.rows.count)).font(.footnote).foregroundStyle(Theme.sub)
            } else {
                KitSheetRow(symbol: "upload", title: tr("mob_lbl_import"), subtitle: "CSV, TSV, XLSX, XLS, ODS", identifier: "label-import") {
                    importing = true
                }
                KitLabel(text: tr("labels_lines"))
                TextEditor(text: $draft.lines)
                    .font(.body.monospaced()).frame(minHeight: 160).scrollContentBackground(.hidden).padding(8)
                    .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                    .accessibilityLabel(tr("labels_lines"))
                    .accessibilityIdentifier("label-lines")
                Text(tr("labels_lines_format")).font(.caption).foregroundStyle(Theme.sub)
            }
        }
        .fileImporter(isPresented: $importing, allowedContentTypes: [.commaSeparatedText, .tabSeparatedText, .plainText, .spreadsheet, .data]) { result in
            guard let url = try? result.get() else { return }
            let scoped = url.startAccessingSecurityScopedResource()
            defer { if scoped { url.stopAccessingSecurityScopedResource() } }
            do {
                let bytes = try Data(contentsOf: url)
                table = try labelImport(name: url.lastPathComponent, bytes: bytes, header: true)
                textColumn = 0
                codeColumn = min(1, max(0, (table?.headers.count ?? 1) - 1))
                failure = nil
            } catch { failure = error.engineMessage }
        }
    }

    private func applyImport() {
        guard let table else { return }
        draft.lines = table.rows.map { row in
            let text = row.indices.contains(textColumn) ? row[textColumn] : ""
            let code = row.indices.contains(codeColumn) ? row[codeColumn] : ""
            return code.isEmpty || code == text ? text : "\(text) | \(code)"
        }.joined(separator: "\n")
        self.table = nil
        close()
    }
}

/// LblBarcode: the code type, and each label's code checked by the engine (`barcodeCheck`: check digits completed,
/// a refused value with its reason).
private struct LabelCodeSheet: View {
    @Bindable var draft: LabelSheetDraft
    let close: () -> Void

    var body: some View {
        KitSheet(title: tr("labels_code"), closeIdentifier: "label-code-close", close: close) {
            KitChoices(items: [("", tr("mob_lbl_no_code"))] + labelCodeFormats.map { ($0, codeFormatTitle($0)) },
                       selection: Binding(get: { draft.codeFormat ?? "" }, set: { draft.codeFormat = $0.isEmpty ? nil : $0 }),
                       identifier: "label-code-type")
            if let format = draft.codeFormat {
                ForEach(Array(parseLabelLines(text: draft.lines).enumerated()), id: \.offset) { i, entry in
                    let value = entry.code?.isEmpty == false ? entry.code! : entry.text
                    let checked = Result { try barcodeCheck(format: format, value: value) }
                    HStack {
                        VStack(alignment: .leading, spacing: 2) {
                            Text(value).font(.subheadline.monospaced())
                            switch checked {
                            case .success(let result):
                                if result.encoded != value {
                                    Text(tr("label_use_code", result.encoded)).font(.caption).foregroundStyle(Theme.sub)
                                }
                            case .failure(let error):
                                Text(error.engineMessage).font(.caption).foregroundStyle(Theme.danger)
                            }
                        }
                        Spacer()
                        if case .success(let result) = checked, result.encoded != value {
                            Button(tr("markup_apply")) { replace(line: i, code: result.encoded) }
                                .accessibilityIdentifier("label-code-use-\(i)")
                        }
                    }
                    .frame(minHeight: 44)
                    .accessibilityElement(children: .contain)
                    .accessibilityIdentifier("label-code-row-\(i)")
                }
            }
        }
    }

    /// Writes the completed code into line `index` (its text and copies stay).
    private func replace(line index: Int, code: String) {
        var entries = parseLabelLines(text: draft.lines)
        guard entries.indices.contains(index) else { return }
        entries[index].code = code
        draft.lines = entries.map { e in
            [e.text, e.code ?? "", e.copies > 1 ? String(e.copies) : ""].reversed().drop { $0.isEmpty }.reversed().joined(separator: " | ")
        }.joined(separator: "\n")
    }
}

/// LblPrinters: roll printers (ZPL, TSPL, EZPL, Brother QL, SBPL) with darkness and cut where the printer takes them;
/// Save writes the printer file after the engine's check.
private struct LabelPrintersSheet: View {
    @Environment(AppModel.self) private var model
    let draft: LabelSheetDraft
    let close: () -> Void
    @State private var printerID = ""
    @State private var darkness = 0.0
    @State private var setDarkness = false
    @State private var cut = false
    @State private var failure: String?

    private var printers: [LabelPrinter] { labelPrinters() }
    private var printer: LabelPrinter? { printers.first { $0.id == printerID } }

    var body: some View {
        KitSheet(title: tr("mob_lbl_roll"), primary: tr("text_save"), primaryIdentifier: "label-roll-save", primaryEnabled: printer != nil,
                 closeIdentifier: "label-roll-close", close: close, action: save) {
            if let failure { KitBanner(text: failure).accessibilityIdentifier("label-roll-failure") }
            ForEach(printers, id: \.id) { p in
                LabelChoiceRow(title: p.name, subtitle: "\(p.language.uppercased()) · \(p.dpi) dpi", selected: printerID == p.id,
                          identifier: "label-printer-\(p.id)") { printerID = p.id; cut = false; setDarkness = false }
            }
            if let p = printer {
                if p.darknessMax > 0 {
                    KitSwitch(title: tr("mob_lbl_darkness"), isOn: $setDarkness, identifier: "label-darkness-on")
                    if setDarkness {
                        KitSlider(title: tr("mob_lbl_darkness"), value: $darkness, range: 0...Double(p.darknessMax), format: { "\(Int($0))" },
                                  identifier: "label-darkness")
                    }
                }
                if p.cutter { KitSwitch(title: tr("mob_lbl_cut"), isOn: $cut, identifier: "label-cut") }
            }
        }
    }

    private func save() {
        guard let p = printer else { return }
        do {
            let file = try draft.printerFile(p, darkness: setDarkness ? UInt8(darkness) : nil, cut: cut)
            model.output(name: "labels.\(file.extension)", bytes: file.data)
            close()
        } catch let problem as LabelProblem {
            failure = problem.message
        } catch { failure = error.engineMessage }
    }
}

/// A choice in a list: title, detail and a check mark when chosen (44 pt and more).
private struct LabelChoiceRow: View {
    let title: String
    var subtitle = ""
    let selected: Bool
    let identifier: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 12) {
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body).foregroundStyle(Theme.text)
                    if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(Theme.sub) }
                }
                Spacer()
                if selected { KitIcon(name: "check").foregroundStyle(Theme.accentText) }
            }
            .frame(minHeight: 48)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}
