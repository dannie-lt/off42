import PDFKit
import SwiftUI

// ScnReceipt (FlowReceipt): the recognised text of a scanned receipt (the PDF's text layer, written by SCN42's OCR)
// gives the merchant, date and total; after a check they become a new row of the "Expenses" workbook (XLS42), which
// is then opened (combined app) or offered to XLS42 through the system sheet (store PDF42/SCN42).

/// The fields read from a receipt's text.
struct ReceiptFields: Equatable {
    var merchant = ""
    var date = ""
    var total = ""

    /// Merchant: the first line with letters that is not a date, amount or "receipt" heading. Date: the first
    /// dd.mm.yyyy, dd/mm/yy or yyyy-mm-dd. Total: the amount on a line with a total word, else the largest amount.
    static func read(_ text: String) -> ReceiptFields {
        let lines = text.components(separatedBy: .newlines).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        var fields = ReceiptFields()
        let datePattern = #"\b(\d{4}-\d{1,2}-\d{1,2}|\d{1,2}[./-]\d{1,2}[./-]\d{2,4})\b"#
        let amountPattern = #"(\d{1,3}(?:[  ]\d{3})*|\d+)[.,]\d{2}\b"#
        let totalWords = ["total", "sum", "amount", "итого", "итог", "сумма", "к оплате", "gesamt", "summe", "totale", "importe", "montant"]
        func amounts(in line: String) -> [String] {
            matches(amountPattern, in: line).map { $0.replacingOccurrences(of: " ", with: "").replacingOccurrences(of: "\u{00A0}", with: "")
                .replacingOccurrences(of: ",", with: ".") }
        }
        for line in lines where fields.date.isEmpty {
            if let found = matches(datePattern, in: line).first { fields.date = found }
        }
        for line in lines where fields.total.isEmpty {
            let lower = line.lowercased()
            if totalWords.contains(where: { lower.contains($0) }), let amount = amounts(in: line).last { fields.total = amount }
        }
        if fields.total.isEmpty {
            fields.total = lines.flatMap(amounts).max { (Double($0) ?? 0) < (Double($1) ?? 0) } ?? ""
        }
        fields.merchant = lines.first { line in
            line.rangeOfCharacter(from: .letters) != nil && matches(datePattern, in: line).isEmpty && amounts(in: line).isEmpty
                && !["receipt", "чек", "кассовый"].contains { line.lowercased().hasPrefix($0) }
        } ?? ""
        return fields
    }

    private static func matches(_ pattern: String, in line: String) -> [String] {
        guard let regex = try? NSRegularExpression(pattern: pattern) else { return [] }
        return regex.matches(in: line, range: NSRange(line.startIndex..., in: line)).compactMap { Range($0.range, in: line).map { String(line[$0]) } }
    }
}

enum Expenses {
    static let headers = ["Date", "Merchant", "Total"]

    /// Appends the receipt as the next row of `Expenses.xlsx` in `folder` (created with a header row if missing).
    static func append(_ fields: ReceiptFields, in folder: URL) throws -> URL {
        let url = folder.appendingPathComponent("Expenses.xlsx")
        var bytes: Data
        var row: Int
        if let existing = try? Data(contentsOf: url) {
            bytes = existing
            let book = try spreadsheetOpen(bytes: existing, kind: "xlsx", maxRows: 100_000, maxCols: 8)
            row = Int(book.sheets.first?.rows ?? 1)
        } else {
            bytes = try officeBlank(kind: .spreadsheet)
            for (c, header) in headers.enumerated() {
                bytes = try officeWrite(bytes: bytes, ext: "xlsx", index: 0, address: Sheets.columnName(c) + "1",
                                        field: OfficeField(count: 0, title: "", text: header, notes: ""))
            }
            row = 1
        }
        for (c, value) in [fields.date, fields.merchant, fields.total].enumerated() where !value.isEmpty {
            bytes = try officeWrite(bytes: bytes, ext: "xlsx", index: 0, address: Sheets.columnName(c) + String(row + 1),
                                    field: OfficeField(count: 0, title: "", text: value, notes: ""))
        }
        try bytes.write(to: url, options: .atomic)
        return url
    }
}

/// The receipt's fields, editable, and "Add to Expenses".
struct ReceiptSheet: View {
    @Environment(AppModel.self) private var model
    let text: String
    let close: () -> Void
    let handOff: (URL) -> Void
    @State private var fields = ReceiptFields()
    @State private var failure: String?

    var body: some View {
        KitSheet(title: tr("mob_receipt"), primary: tr("mob_receipt_add"), primaryIdentifier: "receipt-add",
                 primaryEnabled: !fields.total.isEmpty, closeIdentifier: "receipt-close", close: close, action: add) {
            if let failure { KitBanner(text: failure) }
            KitLabel(text: tr("mob_receipt_merchant"))
            KitField(text: $fields.merchant, placeholder: tr("mob_receipt_merchant"), identifier: "receipt-merchant")
            KitLabel(text: tr("mob_receipt_date"))
            KitField(text: $fields.date, placeholder: "31.12.2026", identifier: "receipt-date")
            KitLabel(text: tr("mob_receipt_total"))
            KitField(text: $fields.total, placeholder: "0.00", identifier: "receipt-total")
            Text(tr("mob_receipt_hint")).font(.footnote).foregroundStyle(Theme.sub)
        }
        .onAppear { fields = ReceiptFields.read(text) }
    }

    private func add() {
        let folder = model.testCreateDirectory ?? FileStore.documents
        do {
            let url = try Expenses.append(fields, in: folder)
            close()
            if model.sections.contains(.spreadsheets) {
                Task { await model.open(url: url) }
            } else {
                handOff(url)
            }
        } catch { failure = error.engineMessage }
    }
}
