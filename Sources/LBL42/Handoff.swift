import Foundation
import Shared

extension LabelHandoff {
    /// Reads a hand-off file from XLS42, DOC42 or PDF42, removes it and lays out a starting label when it has none.
    static func receive(_ url: URL) throws -> LabelModel {
        guard isHandoff(url) else { throw CocoaError(.fileReadInvalidFileName) }
        var model = try JSONDecoder().decode(LabelModel.self, from: Data(contentsOf: url))
        if model.elements.isEmpty, let data = model.data, !data.headers.isEmpty { model.layOut(data) }
        else if model.output.stock == "custom", model.label.width == 70, model.label.height == 37 {
            model.label.height = 37.03
            model.output.stock = "apli-01212"
        }
        try LabelCore.validate(model)
        try? FileManager.default.removeItem(at: url)
        return model
    }
}

extension LabelModel {
    /// A first layout for a table: the first column large and bold, the next ones below it, and a barcode when a
    /// column holds article numbers or barcodes. Up to three text columns fit a 70×37 label; more use 99×68.
    mutating func layOut(_ data: DataTable) {
        let code = data.headers.count < 2 ? nil : data.headers.indices.first { i in
            LabelModel.looksLikeCode(data.headers[i], values: data.rows.compactMap { $0.indices.contains(i) ? $0[i] : nil })
        }
        let texts = data.headers.indices.filter { $0 != code }
        let big = texts.count > 3 || code != nil && texts.count > 2
        let (w, h, stock) = big ? (99.1, 67.7, "apli-02420") : (70.0, 37.03, "apli-01212")
        label = LabelSize(width: w, height: h)
        output.stock = stock
        output.target = "sheet"
        batch.mode = "list"
        elements = []
        let pad = 3.0
        var y = pad
        let codeHeight = code == nil ? 0 : (big ? 18.0 : 11.0)
        if let first = texts.first {
            let height = big ? 12.0 : 9.0
            elements.append(Element(id: "e1", name: data.headers[first], x: pad, y: y, width: w - 2 * pad, height: height,
                                    kind: .text(.init(content: "{\(data.headers[first])}", size: big ? 16 : 12, minSize: 7, bold: true, align: "left", valign: "top", wrap: true))))
            y += height + 1
        }
        let rest = texts.dropFirst()
        if !rest.isEmpty {
            let height = max(6, h - y - pad - codeHeight - (code == nil ? 0 : 1))
            let content = rest.map { "{\(data.headers[$0])}" }.joined(separator: "\n")
            elements.append(Element(id: "e2", x: pad, y: y, width: w - 2 * pad, height: height,
                                    kind: .text(.init(content: content, size: big ? 11 : 8, minSize: 5.5, bold: false, align: "left", valign: "top", wrap: true))))
        }
        if let code {
            elements.append(Element(id: "e3", name: data.headers[code], x: pad, y: h - pad - codeHeight, width: w - 2 * pad, height: codeHeight,
                                    kind: .code(format: "code128", content: "{\(data.headers[code])}", caption: true)))
        }
    }

    static func looksLikeCode(_ header: String, values: [String]) -> Bool {
        let h = header.lowercased()
        if ["barcode", "code", "ean", "gtin", "sku", "upc", "штрих", "артикул", "код", "barkod", "kod"].contains(where: h.contains) { return true }
        let sample = values.prefix(50).map { $0.trimmingCharacters(in: .whitespaces) }.filter { !$0.isEmpty }
        return !sample.isEmpty && sample.allSatisfy { v in [8, 12, 13, 14].contains(v.count) && v.allSatisfy(\.isNumber) }
    }
}
