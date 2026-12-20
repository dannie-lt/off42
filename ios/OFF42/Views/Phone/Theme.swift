import SwiftUI
import UIKit

/// The seven apps of the suite. The accent family is the only per-app difference in the mobile kit.
enum KitApp: String, CaseIterable {
    case doc, xls, ppt, pdf, img, scn, lbl, eml, com, cal, not

    /// The app of a store edition or of a section of the combined app.
    static func of(product: String, section: AppSection? = nil) -> KitApp {
        switch product {
        case "XLS42": return .xls
        case "PPT42": return .ppt
        case "PDF42": return .pdf
        case "IMG42": return .img
        case "SCN42": return .scn
        case "LBL42": return .lbl
        case "DOC42": return .doc
        case "EML42": return .eml
        case "COM42": return .com
        case "CAL42": return .cal
        case "NOT42": return .not
        default:
            switch section {
            case .spreadsheets?: return .xls
            case .presentations?: return .ppt
            case .pdf?: return .pdf
            case .images?: return .img
            case .labels?: return .lbl
            case .mail?: return .eml
            case .com?: return .com
            case .calendar?: return .cal
            case .notes?: return .not
            default: return .doc
            }
        }
    }
}

/// Design tokens of the iPhone and iPad screens — the Apple design system (DESIGN.md, "Two design systems",
/// 2026-12-19): system semantic colours (light and dark from the system), system text styles, rounded rectangles
/// (no capsules) with the radii of `Stage42` on the Mac, tools in a floating dock. The app accent hue is the only
/// per-app difference (`Theme.app`); hues are shared with the cross-platform system.
@MainActor
enum Theme {
    /// The app whose accent the screens use (set from the product, or the section in the combined app).
    static var app: KitApp = .doc

    // Neutral palette: system semantic colours.
    static let background = Color(uiColor: .systemBackground)
    static let surface = Color(uiColor: .secondarySystemBackground)
    static let surface2 = Color(uiColor: .tertiarySystemFill)
    static let card = Color(uiColor: .secondarySystemGroupedBackground)
    static let grouped = Color(uiColor: .systemGroupedBackground)
    static let fill = Color(uiColor: .tertiarySystemFill)
    static let line = Color(uiColor: .separator)
    static let line2 = Color(uiColor: .opaqueSeparator)
    static let text = Color(uiColor: .label)
    static let sub = Color(uiColor: .secondaryLabel)
    static let dim = Color(uiColor: .tertiaryLabel)
    static let desk = dynamic(0xE9E9EE, 0x1C1C1E)
    static let bar = Color(uiColor: .secondarySystemBackground)
    static let sheet = Color(uiColor: .systemBackground)
    static let handle = Color(uiColor: .tertiaryLabel)
    static let danger = Color(uiColor: .systemRed)
    static let code = Color(uiColor: .secondarySystemBackground)
    static let toast = dynamic(0x2C2C2E, 0xE5E5EA)
    static let toastText = dynamic(0xFFFFFF, 0x1C1C1E)
    static let thumbBackground = Color(uiColor: .secondarySystemBackground)
    static let mdKeyword = dynamic(0x8430CE, 0xC58AF9)
    static let mdString = dynamic(0x188038, 0x81C995)
    static let mdComment = dynamic(0x6B7280, 0x9AA0A6)
    static let mdHeading = dynamic(0x2160CF, 0x8FB4FF)
    static var secondaryText: Color { sub }

    // Accent family of the current app.
    static var accent: Color { palette.accent }
    static var accentText: Color { palette.accentText }
    /// Accent container (chips, active tools, selection bar).
    static var on: Color { palette.on }
    static var onText: Color { palette.onText }
    /// The screen's one primary action (Apple system): the solid accent with white text.
    static var fab: Color { palette.accent }
    static var onFab: Color { .white }
    static var selection: Color { palette.sel }

    /// Pages and slides stay white in both themes.
    static let page = Color.white
    static let pageText = Color(rgb: 0x1D1D1F)

    // Sizes (pt). Touch targets stay 44; bars follow the system's.
    static let appBar: CGFloat = 52
    static let iconButton: CGFloat = 44
    static let touch: CGFloat = 44
    static let homeSearch: CGFloat = 40
    static let searchField: CGFloat = 36
    static let toolStrip: CGFloat = 48
    static let actionBar: CGFloat = 64
    static let pill: CGFloat = 50
    static let chip: CGFloat = 32
    static let fabHeight: CGFloat = 50
    static let gridSpacing: CGFloat = 12
    static let fabSize: CGFloat = 50

    // Corner radii of the Apple system (the Mac's `Stage42`): cards 14, the dock 16, buttons 10, the primary
    // button 12, fields 8, tags 6. Sheets use the system's own corners.
    static let cardRadius: CGFloat = 14
    static let dockRadius: CGFloat = 16
    static let buttonRadius: CGFloat = 10
    static let primaryRadius: CGFloat = 12
    static let fieldRadius: CGFloat = 8
    static let tagRadius: CGFloat = 6
    static let corner: CGFloat = buttonRadius
    static let cardCorner: CGFloat = cardRadius
    static let sheetCorner: CGFloat = 24

    struct Palette {
        let accent, accentText, on, onText, fab, onFab, sel: Color
    }

    static var palette: Palette { palettes[app] ?? palettes[.doc]! }

    private static let palettes: [KitApp: Palette] = [
        .doc: family((0x2B6CDF, 0x3B6FD8), (0x2160CF, 0x8FB4FF), (0xD6E3FB, 0x2C4373), (0x173B80, 0xDCE7FF), (0xD6E3FB, 0x3B6FD8), (0x173B80, 0xFFFFFF), (0xCFE0FB, 0x2C4373)),
        .xls: family((0x0E8A4A, 0x2FA866), (0x0B7A40, 0x6FD69A), (0xD4F0DE, 0x1D4430), (0x0A4D28, 0xC9F2D9), (0xD4F0DE, 0x2FA866), (0x0A4D28, 0xFFFFFF), (0xD4F0DE, 0x1D4430)),
        .ppt: family((0xE5671A, 0xE5671A), (0xB84D0E, 0xFFAD73), (0xFDE3CF, 0x4A2A14), (0x7A3208, 0xFFDCC4), (0xFDE3CF, 0xE5671A), (0x7A3208, 0xFFFFFF), (0xFDE3CF, 0x4A2A14)),
        .pdf: family((0xD81E35, 0xE04A5C), (0xB3192C, 0xFF9AA6), (0xFBD9DD, 0x4D1D24), (0x7D0F1D, 0xFFD6DB), (0xFBD9DD, 0xE04A5C), (0x7D0F1D, 0xFFFFFF), (0xFBD9DD, 0x4D1D24)),
        .img: family((0x6A2BD9, 0x8B5CF6), (0x5A22BD, 0xC4A8FF), (0xE6DCFB, 0x33245A), (0x3B1590, 0xE6DCFF), (0xE6DCFB, 0x8B5CF6), (0x3B1590, 0xFFFFFF), (0xE6DCFB, 0x33245A)),
        .scn: family((0x0B8FA6, 0x22B3C9), (0x087A8E, 0x7FDCEA), (0xD0F0F5, 0x14404A), (0x05505D, 0xC8F3F9), (0xD0F0F5, 0x22B3C9), (0x05505D, 0xFFFFFF), (0xD0F0F5, 0x14404A)),
        .eml: family((0x2563EB, 0x4C82F7), (0x1D4FD8, 0x93B4FF), (0xDBE6FE, 0x1E3266), (0x173A9E, 0xDCE6FF), (0xDBE6FE, 0x4C82F7), (0x173A9E, 0xFFFFFF), (0xDBE6FE, 0x1E3266)),
        .com: family((0x5B53F0, 0x7C75F5), (0x4A42D6, 0xB7B2FF), (0xE3E1FD, 0x2C2866), (0x2E2896, 0xE2E0FF), (0xE3E1FD, 0x7C75F5), (0x2E2896, 0xFFFFFF), (0xE3E1FD, 0x2C2866)),
        .cal: family((0xE11D48, 0xF0456A), (0xBE123C, 0xFF9AB0), (0xFDDDE4, 0x4D1A26), (0x881337, 0xFFD6DF), (0xFDDDE4, 0xF0456A), (0x881337, 0xFFFFFF), (0xFDDDE4, 0x4D1A26)),
        .not: family((0xD97706, 0xF59E0B), (0xB45309, 0xFCC56B), (0xFDEBC8, 0x4A3010), (0x7C3A06, 0xFDE7C2), (0xFDEBC8, 0xF59E0B), (0x7C3A06, 0xFFFFFF), (0xFDEBC8, 0x4A3010)),
        .lbl: family((0xF2603A, 0xF2603A), (0xC8451F, 0xFFAB91), (0xFDE0D6, 0x4D2418), (0x7D2810, 0xFFDCCF), (0xFDE0D6, 0xF2603A), (0x7D2810, 0xFFFFFF), (0xFDE0D6, 0x4D2418)),
    ]

    private typealias Pair = (UInt32, UInt32)

    private static func family(_ a: Pair, _ at: Pair, _ o: Pair, _ ot: Pair, _ f: Pair, _ of: Pair, _ s: Pair) -> Palette {
        Palette(accent: dynamic(a.0, a.1), accentText: dynamic(at.0, at.1), on: dynamic(o.0, o.1), onText: dynamic(ot.0, ot.1),
                fab: dynamic(f.0, f.1), onFab: dynamic(of.0, of.1), sel: dynamic(s.0, s.1))
    }

    nonisolated static func dynamic(_ light: UInt32, _ dark: UInt32) -> Color {
        Color(UIColor { $0.userInterfaceStyle == .dark ? UIColor(rgb: dark) : UIColor(rgb: light) })
    }

    nonisolated static func dynamic(light: UInt32, dark: UInt32) -> Color { dynamic(light, dark) }

    /// File type badge colours and letters (canvas TYPES).
    nonisolated static func fileType(_ ext: String) -> (color: Color, text: String) {
        switch ext.lowercased() {
        case "docx", "doc", "odt", "rtf", "dotx", "ott": return (Color(rgb: 0x2B6CDF), "W")
        case "epub": return (Color(rgb: 0x2B6CDF), "EPUB")
        case "md", "markdown": return (Color(rgb: 0x3A3D44), "MD")
        case "txt", "text", "log": return (Color(rgb: 0x6B7280), "TXT")
        case "html", "htm": return (Color(rgb: 0x6B7280), "HTML")
        case "xlsx", "xls", "ods", "xltx", "ots": return (Color(rgb: 0x0E8A4A), "X")
        case "csv", "tsv": return (Color(rgb: 0x0E8A4A), "CSV")
        case "pptx", "ppt", "odp", "potx", "otp": return (Color(rgb: 0xE5671A), "P")
        case "pdf": return (Color(rgb: 0xD81E35), "PDF")
        case "jpg", "jpeg", "png", "heic", "heif", "gif", "tiff", "tif", "webp", "bmp":
            return (Color(rgb: 0x6A2BD9), ext.uppercased() == "JPEG" ? "JPG" : String(ext.uppercased().prefix(4)))
        // Videos open in IMG42's player: the image hue, listed under the Images chip.
        case "mp4", "mov", "m4v", "3gp", "3g2": return (Color(rgb: 0x6A2BD9), ext.uppercased())
        case "zip": return (Color(rgb: 0x7A7F8A), "ZIP")
        case "lbl", "label": return (Color(rgb: 0xF2603A), "L")
        default: return (Color(rgb: 0x6B7280), "{ }")
        }
    }
}

extension UIColor {
    convenience init(rgb: UInt32) {
        self.init(red: CGFloat((rgb >> 16) & 0xFF) / 255, green: CGFloat((rgb >> 8) & 0xFF) / 255, blue: CGFloat(rgb & 0xFF) / 255, alpha: 1)
    }

    /// "#RRGGBB".
    convenience init?(hex: String) {
        let digits = hex.trimmingCharacters(in: CharacterSet(charactersIn: "#"))
        guard digits.count == 6, let value = UInt32(digits, radix: 16) else { return nil }
        self.init(rgb: value)
    }

    var hex: String {
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        getRed(&r, green: &g, blue: &b, alpha: &a)
        return String(format: "#%02X%02X%02X", Int(round(r * 255)), Int(round(g * 255)), Int(round(b * 255)))
    }
}
