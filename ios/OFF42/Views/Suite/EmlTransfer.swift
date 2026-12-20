import CoreTransferable
import SwiftUI
import UIKit
import UniformTypeIdentifiers

// EML42 on iPhone and iPad: exchanging mail with other apps in standard formats only — single messages as RFC 5322 /
// MIME .eml files, folders and selections as mboxrd .mbox (Thunderbird, Apple Mail export, mutt), and a printable
// PDF of a message. Everything here works on the device; nothing is sent anywhere.

extension UTType {
    /// .mbox: Apple Mail and Thunderbird exports. Declared by no system type, so it is looked up by extension.
    static let emlMbox: UTType = UTType(filenameExtension: "mbox", conformingTo: .data) ?? .data
}

/// mboxrd (the "From " line format with reversible quoting of ">*From " lines).
enum EmlMbox {
    /// Splits an mbox into the raw RFC 5322 messages, unquoting mboxrd ">From " lines. Returns nil if the data
    /// does not start with a "From " separator line (not an mbox).
    static func split(_ data: Data) -> [Data]? {
        guard let text = String(data: data, encoding: .utf8) ?? String(data: data, encoding: .isoLatin1) else { return nil }
        let lines = text.replacingOccurrences(of: "\r\n", with: "\n").components(separatedBy: "\n")
        guard let first = lines.firstIndex(where: { !$0.isEmpty }), lines[first].hasPrefix("From ") else { return nil }
        var messages: [Data] = []
        var current: [String] = []
        var started = false
        func flush() {
            guard started else { return }
            // The blank line written before the next separator belongs to the format, not to the message.
            if current.last == "" { current.removeLast() }
            let raw = current.joined(separator: "\r\n")
            if !raw.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty { messages.append(Data(raw.utf8)) }
            current = []
        }
        for (i, line) in lines.enumerated() where i >= first {
            if line.hasPrefix("From ") && (i == first || lines[i - 1].isEmpty) {
                flush()
                started = true
                continue
            }
            current.append(unquote(line))
        }
        flush()
        return messages
    }

    /// Writes raw RFC 5322 messages as one mboxrd file.
    static func join(_ raws: [(data: Data, sender: String, date: Date)]) -> Data {
        var out = ""
        for item in raws {
            let text = (String(data: item.data, encoding: .utf8) ?? String(data: item.data, encoding: .isoLatin1) ?? "")
                .replacingOccurrences(of: "\r\n", with: "\n")
            let sender = emlAddress(item.sender).isEmpty ? "MAILER-DAEMON" : emlAddress(item.sender)
            out += "From \(sender) \(asctime(item.date))\n"
            for line in text.components(separatedBy: "\n") { out += quote(line) + "\n" }
            if !text.hasSuffix("\n") { out += "\n" }
        }
        return Data(out.utf8)
    }

    static func quote(_ line: String) -> String {
        let body = line.drop(while: { $0 == ">" })
        return body.hasPrefix("From ") ? ">" + line : line
    }

    static func unquote(_ line: String) -> String {
        let body = line.drop(while: { $0 == ">" })
        return (line.hasPrefix(">") && body.hasPrefix("From ")) ? String(line.dropFirst()) : line
    }

    static func asctime(_ d: Date) -> String {
        let f = DateFormatter()
        f.locale = Locale(identifier: "en_US_POSIX")
        f.timeZone = TimeZone(identifier: "UTC")
        f.dateFormat = "EEE MMM d HH:mm:ss yyyy"
        return f.string(from: d)
    }
}

/// A message as a printable PDF (Share as PDF): header lines, the text (HTML as plain text: no remote content is
/// ever loaded for printing) and the list of attachments, paginated on A4.
enum EmlPDF {
    static func render(_ m: EmlMessage) -> Data {
        let body = NSMutableAttributedString()
        let title = UIFont.preferredFont(forTextStyle: .title2).withTraits(.traitBold)
        let small = UIFont.preferredFont(forTextStyle: .footnote)
        let text = UIFont.preferredFont(forTextStyle: .body)
        let rtl = NSParagraphStyle.default.mutableCopy() as! NSMutableParagraphStyle
        rtl.baseWritingDirection = .natural
        rtl.paragraphSpacing = 4
        func add(_ s: String, _ font: UIFont, _ color: UIColor = .black) {
            body.append(NSAttributedString(string: s + "\n", attributes: [.font: font, .foregroundColor: color, .paragraphStyle: rtl]))
        }
        add(m.subject, title)
        add(tr("eml_pdf_from", m.from), small, .darkGray)
        if !m.to.isEmpty { add(tr("eml_pdf_to", m.to), small, .darkGray) }
        if !m.cc.isEmpty { add(tr("eml_pdf_cc", m.cc), small, .darkGray) }
        add(EmlDates.long(m.dateISO), small, .darkGray)
        add("", small)
        let plain = m.textBody.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? EmlHTML.plainText(m.htmlBody ?? "") : m.textBody
        add(plain, text)
        if !m.attachments.isEmpty {
            add("", small)
            add(tr("eml_pdf_attachments"), small.withTraits(.traitBold), .darkGray)
            for a in m.attachments {
                add("· " + a.filename + " — " + ByteCountFormatter.string(fromByteCount: Int64(a.sizeBytes), countStyle: .file), small, .darkGray)
            }
        }
        let page = CGRect(x: 0, y: 0, width: 595.2, height: 841.8) // A4 in points
        let renderer = UIPrintPageRenderer()
        let formatter = UISimpleTextPrintFormatter(attributedText: body)
        renderer.addPrintFormatter(formatter, startingAtPageAt: 0)
        renderer.setValue(NSValue(cgRect: page), forKey: "paperRect")
        renderer.setValue(NSValue(cgRect: page.insetBy(dx: 48, dy: 56)), forKey: "printableRect")
        let data = NSMutableData()
        UIGraphicsBeginPDFContextToData(data, page, [kCGPDFContextTitle as String: m.subject, kCGPDFContextCreator as String: "EML42"])
        renderer.prepare(forDrawingPages: NSRange(location: 0, length: renderer.numberOfPages))
        for i in 0..<max(renderer.numberOfPages, 1) {
            UIGraphicsBeginPDFPage()
            renderer.drawPage(at: i, in: UIGraphicsGetPDFContextBounds())
        }
        UIGraphicsEndPDFContext()
        return data as Data
    }
}

private extension UIFont {
    func withTraits(_ t: UIFontDescriptor.SymbolicTraits) -> UIFont {
        guard let d = fontDescriptor.withSymbolicTraits(t) else { return self }
        return UIFont(descriptor: d, size: pointSize)
    }
}

/// A file dropped on the list (iPad drag and drop from Files or another app): .eml or .mbox.
struct EmlDroppedFile: Transferable {
    let url: URL

    static var transferRepresentation: some TransferRepresentation {
        FileRepresentation(importedContentType: .emailMessage) { received in EmlDroppedFile(url: try copy(received.file)) }
        FileRepresentation(importedContentType: .emlMbox) { received in EmlDroppedFile(url: try copy(received.file)) }
        FileRepresentation(importedContentType: .data) { received in EmlDroppedFile(url: try copy(received.file)) }
    }

    /// The received file lives only for the duration of the call: keep a copy in the temporary folder.
    private static func copy(_ src: URL) throws -> URL {
        let dir = FileManager.default.temporaryDirectory.appendingPathComponent("EML42-drop", isDirectory: true)
        try FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
        let dst = dir.appendingPathComponent(UUID().uuidString + "-" + src.lastPathComponent)
        try FileManager.default.copyItem(at: src, to: dst)
        return dst
    }
}

/// A file for the Save to Files exporter (.eml, .mbox or .pdf written beforehand to a temporary file).
struct EmlExportFile: FileDocument {
    static var readableContentTypes: [UTType] { [.emailMessage, .emlMbox, .pdf, .data] }
    var data: Data

    init(data: Data) { self.data = data }
    init(configuration: ReadConfiguration) throws { data = configuration.file.regularFileContents ?? Data() }
    func fileWrapper(configuration: WriteConfiguration) throws -> FileWrapper { FileWrapper(regularFileWithContents: data) }
}
