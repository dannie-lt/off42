import AppKit
import CoreText
import Shared
import SwiftUI
import UniformTypeIdentifiers

// MARK: - Contacts: File ▸ Import Contacts… / Export Contacts…, drag & drop

package enum OFF42ContactFiles {
    package static var importTitle: String { L("Import Contacts…") }
    package static var exportTitle: String { L("Export Contacts…") }
    package static var addToContactsTitle: String { L("Add to Contacts") }
    package static var syncTitle: String { L("Sync with Mac Contacts") }

    static let types: [UTType] = [.vCard, .commaSeparatedText, UTType(filenameExtension: "vcf") ?? .vCard]

    /// Opens `.vcf` / `.csv` files (one or many) and merges them into the shared address book.
    package static func runImportPanel(store: OFF42ContactStore = .shared) {
        let p = NSOpenPanel()
        p.title = L("Import Contacts")
        p.allowedContentTypes = types
        p.allowsMultipleSelection = true
        guard p.runModal() == .OK else { return }
        importFiles(p.urls, store: store)
    }

    @discardableResult
    package static func importFiles(_ urls: [URL], store: OFF42ContactStore = .shared) -> Int {
        var found: [OFF42Contact] = []
        for u in urls {
            let scoped = u.startAccessingSecurityScopedResource()
            defer { if scoped { u.stopAccessingSecurityScopedResource() } }
            if let d = try? Data(contentsOf: u) { found += OFF42ContactFile.read(d) }
        }
        let r = store.merge(found)
        store.syncStatus = L("Contacts imported: %d new, %d updated", r.added, r.updated)
        return r.added + r.updated
    }

    private enum Format: Int, CaseIterable {
        case vcard4, vcard3, googleCSV, outlookCSV
        var title: String {
            switch self {
            case .vcard4: return L("vCard 4.0 (.vcf)")
            case .vcard3: return L("vCard 3.0 (.vcf)")
            case .googleCSV: return L("CSV for Google Contacts")
            case .outlookCSV: return L("CSV for Outlook")
            }
        }
        var ext: String { rawValue < 2 ? "vcf" : "csv" }
        func render(_ c: [OFF42Contact]) -> String {
            switch self {
            case .vcard4: return OFF42VCard.serialize(c, version: .v4)
            case .vcard3: return OFF42VCard.serialize(c, version: .v3)
            case .googleCSV: return OFF42ContactCSV.serialize(c, flavor: .google)
            case .outlookCSV: return OFF42ContactCSV.serialize(c, flavor: .outlook)
            }
        }
    }

    private final class FormatTarget: NSObject {
        weak var panel: NSSavePanel?
        @objc func changed(_ sender: NSPopUpButton) {
            guard let panel, let f = Format(rawValue: sender.indexOfSelectedItem) else { return }
            let stem = (panel.nameFieldStringValue as NSString).deletingPathExtension
            panel.nameFieldStringValue = stem + "." + f.ext
        }
    }

    /// Saves contacts as vCard 4.0 / 3.0 or as CSV that Google Contacts and Outlook import.
    package static func runExportPanel(contacts: [OFF42Contact], suggestedName: String = "Contacts") {
        guard !contacts.isEmpty else { return }
        let p = NSSavePanel()
        p.title = L("Export Contacts")
        p.nameFieldStringValue = suggestedName + ".vcf"
        p.allowsOtherFileTypes = true
        let popup = NSPopUpButton(frame: .zero, pullsDown: false)
        popup.addItems(withTitles: Format.allCases.map(\.title))
        let target = FormatTarget()
        target.panel = p
        popup.target = target
        popup.action = #selector(FormatTarget.changed(_:))
        let label = NSTextField(labelWithString: L("Format:"))
        let row = NSStackView(views: [label, popup])
        row.edgeInsets = NSEdgeInsets(top: 8, left: 12, bottom: 8, right: 12)
        p.accessoryView = row
        guard p.runModal() == .OK, var url = p.url, let f = Format(rawValue: popup.indexOfSelectedItem) else { return }
        withExtendedLifetime(target) {}
        if url.pathExtension.lowercased() != f.ext { url = url.deletingPathExtension().appendingPathExtension(f.ext) }
        try? f.render(contacts).write(to: url, atomically: true, encoding: .utf8)
    }

    /// Drag a contact out of a list as a `.vcf` (Contacts, Finder, Mail and other apps accept it).
    package static func itemProvider(for c: OFF42Contact) -> NSItemProvider {
        let data = Data(OFF42VCard.serialize([c], version: .v3).utf8)
        let provider = NSItemProvider(item: data as NSData, typeIdentifier: UTType.vCard.identifier)
        provider.suggestedName = c.name.isEmpty ? "Contact" : c.name
        return provider
    }

    /// Drop `.vcf` / `.csv` files or vCard data on a contacts list.
    package static func handleDrop(_ providers: [NSItemProvider], store: OFF42ContactStore = .shared) -> Bool {
        var handled = false
        for p in providers {
            if p.hasItemConformingToTypeIdentifier(UTType.fileURL.identifier) {
                handled = true
                _ = p.loadObject(ofClass: URL.self) { url, _ in
                    guard let url else { return }
                    DispatchQueue.main.async { importFiles([url], store: store) }
                }
            } else if p.hasItemConformingToTypeIdentifier(UTType.vCard.identifier) {
                handled = true
                p.loadDataRepresentation(forTypeIdentifier: UTType.vCard.identifier) { data, _ in
                    guard let data else { return }
                    DispatchQueue.main.async {
                        let r = store.merge(OFF42ContactFile.read(data))
                        store.syncStatus = L("Contacts imported: %d new, %d updated", r.added, r.updated)
                    }
                }
            }
        }
        return handled
    }
}

/// Settings section shared by EML42, CAL42 and COM42.
package struct OFF42ContactsSyncSection: View {
    @ObservedObject private var sync = OFF42SystemContactsSync.shared
    @ObservedObject private var store = OFF42ContactStore.shared

    package init() {}

    package var body: some View {
        Section {
            Toggle(isOn: Binding(get: { sync.enabled }, set: { sync.setEnabled($0) })) {
                Text(L("Sync with Mac Contacts"))
                Text(L("Contacts from iCloud, Google and Exchange accounts on this Mac. Your edits in OFF42 go back to the same card. Nothing leaves this Mac."))
            }
            HStack {
                Button(L("Import Contacts…")) { OFF42ContactFiles.runImportPanel() }
                Button(L("Export Contacts…")) { OFF42ContactFiles.runExportPanel(contacts: store.contacts) }
                    .disabled(store.contacts.isEmpty)
                if sync.enabled { Button(L("Sync Now")) { sync.pull() } }
            }
            let status = sync.status.isEmpty ? store.syncStatus : sync.status
            if !status.isEmpty { Text(status).font(.system(size: 12)).foregroundStyle(.secondary) }
        } header: { Text(L("Contacts")) }
    }
}

// MARK: - PDF (paged text, used for messages, chats and notes)

package enum OFF42PDF {
    /// Lays out attributed text on A4 pages with Core Text (no window or print panel needed).
    package static func data(from text: NSAttributedString, pageSize: CGSize = CGSize(width: 595, height: 842),
                             margin: CGFloat = 54, title: String = "") -> Data {
        let out = NSMutableData()
        var box = CGRect(origin: .zero, size: pageSize)
        guard let consumer = CGDataConsumer(data: out as CFMutableData) else { return Data() }
        let info: [CFString: Any] = [kCGPDFContextCreator: "OFF42", kCGPDFContextTitle: title]
        guard let ctx = CGContext(consumer: consumer, mediaBox: &box, info as CFDictionary) else { return Data() }
        let framesetter = CTFramesetterCreateWithAttributedString(text as CFAttributedString)
        var start = 0
        let frameRect = CGRect(x: margin, y: margin, width: pageSize.width - 2 * margin, height: pageSize.height - 2 * margin)
        repeat {
            ctx.beginPDFPage(nil)
            let path = CGPath(rect: frameRect, transform: nil)
            let frame = CTFramesetterCreateFrame(framesetter, CFRange(location: start, length: 0), path, nil)
            CTFrameDraw(frame, ctx)
            ctx.endPDFPage()
            let visible = CTFrameGetVisibleStringRange(frame)
            if visible.length == 0 { break }
            start += visible.length
        } while start < text.length
        ctx.closePDF()
        return out as Data
    }

    /// Plain paragraphs with an optional bold heading, in the system font.
    package static func document(title: String, subtitle: String = "", body: String) -> NSAttributedString {
        let s = NSMutableAttributedString()
        let para = NSMutableParagraphStyle()
        para.paragraphSpacing = 6
        if !title.isEmpty {
            s.append(NSAttributedString(string: title + "\n", attributes: [.font: NSFont.boldSystemFont(ofSize: 17),
                                                                          .foregroundColor: NSColor.black]))
        }
        if !subtitle.isEmpty {
            s.append(NSAttributedString(string: subtitle + "\n\n", attributes: [.font: NSFont.systemFont(ofSize: 10.5),
                                                                               .foregroundColor: NSColor.darkGray]))
        }
        s.append(NSAttributedString(string: body, attributes: [.font: NSFont.systemFont(ofSize: 11.5),
                                                              .foregroundColor: NSColor.black, .paragraphStyle: para]))
        return s
    }

    /// Asks where to save and writes the PDF.
    package static func save(_ text: NSAttributedString, suggestedName: String, title: String) {
        let p = NSSavePanel()
        p.allowedContentTypes = [.pdf]
        p.nameFieldStringValue = sanitizedFileName(suggestedName) + ".pdf"
        guard p.runModal() == .OK, let u = p.url else { return }
        try? data(from: text, title: title).write(to: u)
    }

    package static func sanitizedFileName(_ s: String) -> String {
        let bad = CharacterSet(charactersIn: "/:\\?%*|\"<>\n\r\t")
        let clean = s.components(separatedBy: bad).joined(separator: "-").trimmingCharacters(in: .whitespaces)
        return clean.isEmpty ? "Untitled" : String(clean.prefix(80))
    }
}
