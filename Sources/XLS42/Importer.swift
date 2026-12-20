import Foundation
import Shared

/// Picks the reader by file contents: OLE2 → .xls, ZIP with OpenDocument mimetype → .ods,
/// other ZIP → .xlsx, anything else → CSV/TSV text.
enum SpreadsheetFile {
    enum Kind: Equatable { case xlsx, xls, ods, spreadsheetML, csv }

    static func isTSV(_ typeName: String) -> Bool {
        let name = typeName.lowercased()
        return name == "tsv" || name == "tsv document" || name == "public.tab-separated-values-text"
    }

    static func kind(of data: Data, typeName: String = "") -> Kind {
        let b = [UInt8](data.prefix(8))
        if b.starts(with: [0xD0, 0xCF, 0x11, 0xE0]) { return .xls }
        if b.starts(with: [0x50, 0x4B, 0x03, 0x04]) {
            if let zip = try? ZipArchive(data: data), let m = zip.string("mimetype"), m.contains("opendocument.spreadsheet") { return .ods }
            return .xlsx
        }
        if SpreadsheetML.isWorkbook(data) { return .spreadsheetML }
        return .csv
    }

    /// Importers and file tests can still request the original cached cell values.
    static func read(_ data: Data, typeName: String = "") throws -> Workbook {
        try read(data, typeName: typeName, calculate: false)
    }

    static func readCalculated(_ data: Data, typeName: String = "") throws -> Workbook {
        try read(data, typeName: typeName, calculate: true)
    }

    private static func read(_ data: Data, typeName: String, calculate: Bool) throws -> Workbook {
        let detected = kind(of: data)
        let type = typeName.lowercased()
        let expected: Kind?
        if type == "xml" || type == "public.xml" || type == "excel 2003 xml spreadsheet" { expected = .spreadsheetML }
        else if type == "xlsx" || type == "excel workbook" || type.contains("openxmlformats.spreadsheetml") || type.hasSuffix(".xlsx") { expected = .xlsx }
        else if type == "ods" || type.hasSuffix(".ods") || (type.contains("opendocument") && type.contains("spreadsheet")) { expected = .ods }
        else if type == "xls" || type.hasSuffix(".xls") || type == "excel 97-2003 workbook" { expected = .xls }
        else { expected = nil }
        // An explicit workbook type (notably Revert) must never reinterpret
        // corrupt binary data as CSV and replace the user's document with it.
        if let expected, detected != expected { throw ZipError.corrupt }
        var workbook: Workbook
        switch detected {
        case .xls: workbook = try XLSReader.read(data)
        case .ods, .xlsx:
            let ods = detected == .ods
            workbook = ods ? try ODS.read(data) : try XLSX.read(data)
            // Reuse the same calculation for the preservation snapshot and the live editor.
            let reference = Calculator.recalculate(workbook)
            if calculate { workbook = reference }
            workbook.packageSource = try OfficePackageSource(original: data, format: ods ? "ods" : "xlsx",
                projection: ods ? ODS.write(reference) : XLSX.write(reference))
            return workbook
        case .spreadsheetML: workbook = try SpreadsheetML.read(data)
        case .csv: workbook = XLSX.readCSV(data, delimiter: isTSV(typeName) ? "\t" : nil)
        }
        return calculate ? Calculator.recalculate(workbook) : workbook
    }

    static func writePackage(_ workbook: Workbook, ods: Bool) throws -> Data {
        let bytes = ods ? ODS.write(workbook) : XLSX.write(workbook)
        return try workbook.packageSource?.saving(bytes, as: ods ? "ods" : "xlsx") ?? bytes
    }
}
