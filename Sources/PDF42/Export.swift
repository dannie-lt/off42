import AppKit
import Shared
import PDFKit

/// All export paths use the same committed, redacted snapshot as Save.
extension EditorWindowController {
    func exportSnapshot() throws -> PDFDocument {
        guard let doc = pdfDoc, let snapshot = PDFDocument(data: try doc.data(ofType: "com.adobe.pdf")), !snapshot.isLocked else {
            throw NSError(domain: NSCocoaErrorDomain, code: NSFileWriteUnknownError)
        }
        return snapshot
    }

    func exportTextData(format: String) throws -> Data {
        try PDFOutput.textData(exportSnapshot(), format: format)
    }
}

enum PDFOutput {
    static func textData(_ pdf: PDFDocument, format: String) throws -> Data {
        let kind = format.lowercased()
        if kind == "txt" {
            // Keep only UTF-8 bytes. Collecting fonts and style runs is expensive on long PDFs.
            var output = Data()
            for i in 0..<pdf.pageCount {
                autoreleasepool {
                    guard let text = pdf.page(at: i)?.string else { return }
                    if !output.isEmpty { output.append(0x0c) }
                    output.append(contentsOf: text.utf8)
                }
            }
            return output
        }
        guard ["docx", "rtf", "html"].contains(kind) else { throw CocoaError(.featureUnsupported) }
        let text = PDFDoc.attributedText(pdf)
        let range = NSRange(location: 0, length: text.length)
        switch kind {
        case "docx": return DocxWriter.data(text)
        case "rtf": return try text.data(from: range, documentAttributes: [.documentType: NSAttributedString.DocumentType.rtf])
        case "html": return try text.data(from: range, documentAttributes: [.documentType: NSAttributedString.DocumentType.html,
                                                                           .characterEncoding: String.Encoding.utf8.rawValue])
        default: throw NSError(domain: NSCocoaErrorDomain, code: NSFeatureUnsupportedError)
        }
    }

    static func imageSize(_ page: PDFPage, dpi: CGFloat, box: PDFDisplayBox = .cropBox, rotated: Bool = true) -> CGSize? {
        let bounds = page.bounds(for: box)
        var size = bounds.size
        if rotated && page.rotation % 180 != 0 { size = CGSize(width: size.height, height: size.width) }
        let width = (size.width * dpi / 72).rounded(), height = (size.height * dpi / 72).rounded()
        guard dpi.isFinite, dpi > 0, bounds.origin.x.isFinite, bounds.origin.y.isFinite,
              width.isFinite, height.isFinite, width >= 1, height >= 1,
              width <= 16384, height <= 16384, width * height <= 64_000_000 else { return nil }
        return CGSize(width: width, height: height)
    }

    static func writeImages(_ pdf: PDFDocument, pages: [Int], dpi: CGFloat, jpeg: Bool, to urls: [URL]) throws {
        guard urls.count == pages.count else { throw CocoaError(.fileWriteInvalidFileName) }
        try BatchExport.write(urls) { index in
            guard (0..<pdf.pageCount).contains(pages[index]), let page = pdf.page(at: pages[index]) else { throw CocoaError(.fileReadCorruptFile) }
            return try imageData(page, dpi: dpi, jpeg: jpeg)
        }
    }

    static func imageData(_ page: PDFPage, dpi: CGFloat, jpeg: Bool) throws -> Data {
        guard let size = imageSize(page, dpi: dpi) else {
            throw NSError(domain: NSCocoaErrorDomain, code: NSFileWriteUnknownError,
                          userInfo: [NSLocalizedDescriptionKey: L("The image size is invalid")])
        }
        let image = page.thumbnail(of: size, for: .cropBox)
        var rect = CGRect(origin: .zero, size: image.size)
        guard let source = image.cgImage(forProposedRect: &rect, context: nil, hints: nil),
              let bitmap = CGContext(data: nil, width: Int(size.width), height: Int(size.height), bitsPerComponent: 8,
                                     bytesPerRow: 0, space: CGColorSpace(name: CGColorSpace.sRGB)!,
                                     bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else {
            throw NSError(domain: NSCocoaErrorDomain, code: NSFileWriteUnknownError)
        }
        bitmap.setFillColor(CGColor(gray: 1, alpha: 1)); bitmap.fill(CGRect(origin: .zero, size: size))
        bitmap.draw(source, in: CGRect(origin: .zero, size: size))
        guard let cg = bitmap.makeImage(),
              let data = NSBitmapImageRep(cgImage: cg).representation(using: jpeg ? .jpeg : .png,
                  properties: jpeg ? [.compressionFactor: 0.9] : [:]) else {
            throw NSError(domain: NSCocoaErrorDomain, code: NSFileWriteUnknownError)
        }
        return data
    }

    static func protectedData(_ pdf: PDFDocument, password: String) throws -> Data {
        guard !password.isEmpty,
              let data = pdf.dataRepresentation(options: [PDFDocumentWriteOption.userPasswordOption: password, PDFDocumentWriteOption.ownerPasswordOption: password]) else {
            throw NSError(domain: NSCocoaErrorDomain, code: NSFileWriteUnknownError)
        }
        return data
    }
}
