import SwiftUI

/// Editors in the combined iPhone and iPad library. SCN42 opens its own capture interface.
enum AppSection: String, CaseIterable, Identifiable, Hashable {
    case documents, spreadsheets, presentations, pdf, images, labels, mail, com, calendar, notes

    var id: String { rawValue }

    var title: String {
        switch self {
        case .documents: return tr("section_documents")
        case .spreadsheets: return tr("section_spreadsheets")
        case .presentations: return tr("section_presentations")
        case .images: return tr("section_images")
        case .pdf: return "PDF"
        case .labels: return tr("section_labels")
        case .mail: return tr("section_mail")
        case .com: return tr("section_calls")
        case .calendar: return tr("section_calendar")
        case .notes: return tr("section_notes")
        }
    }

    func productIconName(edition: String) -> String {
        switch self {
        case .documents: return "ProductDOC42"
        case .spreadsheets: return "ProductXLS42"
        case .presentations: return "ProductPPT42"
        case .images: return "ProductIMG42"
        case .pdf: return edition == "SCN42" ? "ProductSCN42" : "ProductPDF42"
        case .labels: return "ProductLBL42"
        case .mail: return "ProductEML42"
        case .com: return "ProductCOM42"
        case .calendar: return "ProductCAL42"
        case .notes: return "ProductNOT42"
        }
    }

    /// Accent colours of the approved redesign, one per app.
    var accent: Color {
        switch self {
        case .documents: return Color(rgb: 0x2F6FDE)
        case .spreadsheets: return Color(rgb: 0x1E8E4F)
        case .presentations: return Color(rgb: 0xE0891B)
        case .images: return Color(rgb: 0xB94C82)
        case .pdf: return Color(rgb: 0xD23F31)
        case .labels: return Color(rgb: 0x0B8A8A)
        case .mail: return Color(rgb: 0x2563EB)
        case .com: return Color(rgb: 0x5B53F0)
        case .calendar: return Color(rgb: 0xE11D48)
        case .notes: return Color(rgb: 0xD97706)
        }
    }

    var creation: (label: String, name: String, ext: String)? {
        switch self {
        case .documents: return ("new_doc","blank_doc_name","docx")
        case .spreadsheets: return ("new_book","blank_book_name","xlsx")
        case .presentations: return ("new_deck","blank_deck_name","pptx")
        // PDF42's New Document: one blank A4 page, as on the Mac.
        case .pdf: return ("new_doc","blank_doc_name","pdf")
        // IMG42's New: a white picture to draw on.
        case .images: return ("new_doc","blank_image_name","png")
        default: return nil
        }
    }

    /// The caption under the app's code in the document browser ("DOC42 · Documents"), as on the Mac start window.
    func caption(edition: String) -> String {
        switch self {
        case .pdf where edition == "SCN42": return tr("caption_scanner")
        case .labels: return tr("nav_labels")
        default: return title
        }
    }

    /// The app's code above the caption: the store edition's name, or the section's own app in the combined build.
    func code(edition: String) -> String {
        if edition != "OFF42" { return edition }
        switch self {
        case .documents: return "DOC42"
        case .spreadsheets: return "XLS42"
        case .presentations: return "PPT42"
        case .pdf: return "PDF42"
        case .images: return "IMG42"
        case .labels: return "LBL42"
        case .mail: return "EML42"
        case .com: return "COM42"
        case .calendar: return "CAL42"
        case .notes: return "NOT42"
        }
    }

    /// EML42, COM42, CAL42 and NOT42: apps with their own screens, not a files home and editors.
    var isSuiteApp: Bool { [.mail, .com, .calendar, .notes].contains(self) }

    /// "From Template…" beside New (DOC42, XLS42, PPT42; LBL42 picks a label stock in its own tools).
    var hasTemplates: Bool { [.documents, .spreadsheets, .presentations].contains(self) }

    var fileKind: FileKind? {
        switch self {
        case .documents: return .document
        case .spreadsheets: return .spreadsheet
        case .presentations: return .presentation
        case .pdf: return .pdf
        case .images: return .image
        case .labels, .mail, .com, .calendar, .notes: return nil
        }
    }

    var tools: [Tool] {
        switch self {
        case .labels: return [.codes, .labelSheet, .marks]
        default: return []
        }
    }

    /// The formats a section opens, for its hint line.
    var formats: String {
        switch self {
        case .documents: return "DOCX, ODT, RTF, Markdown, HTML, TXT"
        case .spreadsheets: return "XLSX, ODS, XLS, CSV"
        case .presentations: return "PPTX, ODP"
        case .images: return "PNG, JPEG, BMP, WebP, MP4, MOV"
        default: return "PDF"
        }
    }

    static func of(_ kind: FileKind) -> AppSection {
        switch kind {
        case .document: return .documents
        case .spreadsheet: return .spreadsheets
        case .image: return .images
        case .presentation: return .presentations
        case .pdf: return .pdf
        }
    }
}

/// Tools in Labels & codes.
enum Tool: String, CaseIterable, Identifiable, Hashable {
    case codes, labelSheet, marks

    var id: String { rawValue }

    var title: String {
        switch self {
        case .codes: return tr("tab_codes")
        case .labelSheet: return tr("labels_title")
        case .marks: return tr("marks_title")
        }
    }

    var symbol: String {
        switch self {
        case .codes: return "qrcode"
        case .labelSheet: return "square.grid.3x3"
        case .marks: return "checkmark.seal"
        }
    }
}

extension Color {
    init(rgb: UInt32) {
        self.init(red: Double((rgb >> 16) & 0xFF) / 255, green: Double((rgb >> 8) & 0xFF) / 255, blue: Double(rgb & 0xFF) / 255)
    }
}

/// The same product artwork used by the desktop and web editors.
struct ProductIcon: View {
    @Environment(AppModel.self) private var model
    let section: AppSection
    @ScaledMetric private var size: CGFloat

    init(_ section: AppSection, size: CGFloat = 34) {
        self.section = section
        _size = ScaledMetric(wrappedValue: size, relativeTo: .body)
    }

    var body: some View {
        Image(decorative: section.productIconName(edition: model.productName))
            .renderingMode(.original)
            .resizable()
            .scaledToFit()
            .frame(width: size, height: size)
            .accessibilityHidden(true)
    }
}

/// A symbol for an action inside a product, such as generating a label sheet.
struct ToolIcon: View {
    let symbol: String
    let color: Color
    @ScaledMetric(relativeTo: .body) private var size: CGFloat = 29

    var body: some View {
        Image(suite: symbol, side: size * 0.62)
            .foregroundStyle(.white)
            .frame(width: size, height: size)
            .background(color, in: RoundedRectangle(cornerRadius: size * 0.24, style: .continuous))
            .accessibilityHidden(true)
    }
}
