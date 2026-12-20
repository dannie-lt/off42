import AVFoundation
import PDFKit
import SwiftUI

// PDF42 on a phone, the rest of the canvas: PdfMarkup (a context bar over selected text: highlight, underline,
// strike out, copy), PdfFill (field by field with Previous/Next above the keyboard), PdfPages (the organiser:
// rotate, move, extract, delete) and PdfSaveAs (compress, password, remove hidden data). Every change of the open
// PDF is one step of the file's history (`model.replace`), saved in place.

/// The text markups of PdfMarkup.
enum PdfMarkupKind: String, CaseIterable {
    case highlight, underline, strikeOut

    var subtype: PDFAnnotationSubtype {
        switch self {
        case .highlight: .highlight
        case .underline: .underline
        case .strikeOut: .strikeOut
        }
    }

    var color: UIColor {
        switch self {
        case .highlight: UIColor(red: 1, green: 0.85, blue: 0.2, alpha: 0.5)
        case .underline: UIColor(red: 0.13, green: 0.45, blue: 0.85, alpha: 1)
        case .strikeOut: UIColor(red: 0.83, green: 0.2, blue: 0.17, alpha: 1)
        }
    }

    var titleKey: String {
        switch self {
        case .highlight: "mob_pdf_highlight"
        case .underline: "mob_pdf_underline"
        case .strikeOut: "mob_pdf_strike"
        }
    }
}

/// Save As options of a PDF (PdfSaveAs).
struct PdfSaveOptions: Equatable {
    var compress = false
    var password = ""
    var removeHidden = false
    var isDefault: Bool { !compress && password.isEmpty && !removeHidden }
}

extension PDFEdit {
    private static func document(_ bytes: Data) throws -> PDFDocument {
        guard let document = PDFDocument(data: bytes) else { throw Failure.unreadable }
        return document
    }

    private static func bytes(_ document: PDFDocument, options: [PDFDocumentWriteOption: Any] = [:]) throws -> Data {
        if options.isEmpty {
            guard let data = document.dataRepresentation() else { throw Failure.unwritable }
            return data
        }
        guard let data = document.dataRepresentation(options: options) else { throw Failure.unwritable }
        return data
    }

    /// Text markups over the lines of a selection: `lines` are (page index, line bounds in page coordinates).
    static func addMarkup(_ data: Data, lines: [(page: Int, bounds: CGRect)], kind: PdfMarkupKind) throws -> Data {
        let document = try document(data)
        var added = false
        for line in lines where line.bounds.width > 1 && line.bounds.height > 1 {
            guard let page = document.page(at: line.page) else { continue }
            let annotation = PDFAnnotation(bounds: line.bounds, forType: kind.subtype, withProperties: nil)
            annotation.color = kind.color
            page.addAnnotation(annotation)
            added = true
        }
        return added ? try bytes(document) : data
    }

    /// Turns pages a quarter turn clockwise.
    static func rotatePages(_ data: Data, _ indices: [Int]) throws -> Data {
        let document = try document(data)
        for index in indices { if let page = document.page(at: index) { page.rotation = (page.rotation + 90) % 360 } }
        return try bytes(document)
    }

    /// Removes pages (at least one page stays): the engine, which refuses signed and protected PDFs and pages that
    /// bookmarks or forms still use.
    static func deletePages(_ data: Data, _ indices: [Int]) throws -> Data {
        try pdfDeletePages(bytes: data, indices: indices.map(UInt32.init))
    }

    /// Moves a page to another place (the engine's reorder: new position → old index).
    static func movePage(_ data: Data, from: Int, to: Int) throws -> Data {
        let count = try document(data).pageCount
        guard from != to, from >= 0, from < count, to >= 0, to < count else { return data }
        var order = Array(0..<count)
        order.remove(at: from)
        order.insert(from, at: to)
        return try pdfReorderPages(bytes: data, order: order.map(UInt32.init))
    }

    /// The chosen pages as a new PDF.
    static func extractPages(_ data: Data, _ indices: [Int]) throws -> Data {
        let source = try document(data)
        let out = PDFDocument()
        for index in indices.sorted() {
            if let page = source.page(at: index)?.copy() as? PDFPage { out.insert(page, at: out.pageCount) }
        }
        return try bytes(out)
    }

    /// PdfSaveAs through the engine: hidden data removed (document information and XMP metadata, JavaScript,
    /// attachments and other hidden parts, earlier revisions), pictures compressed for email, then the password
    /// (AES-128). Signed and already protected PDFs are refused by the engine.
    static func save(_ data: Data, options: PdfSaveOptions) throws -> Data {
        guard !options.isDefault else { return data }
        var bytes = data
        if options.removeHidden {
            bytes = try pdfSanitize(bytes: bytes, options: PdfSanitizeOptions(metadata: true, javascript: true, hiddenData: true)).bytes
        }
        if options.compress { bytes = try pdfCompress(bytes: bytes, level: .balanced).bytes }
        if !options.password.isEmpty {
            // By design on iOS: the store build's PDF engine has no encryption (lopdf is patched without it for export
            // compliance, rust/scripts/apple-store-deps), so pdfEncrypt is never called here; the system PDFKit writes
            // the password (the same password to open and change).
            let document = try document(bytes)
            bytes = try self.bytes(document, options: [.userPasswordOption: options.password, .ownerPasswordOption: options.password])
        }
        return bytes
    }
}

// MARK: PdfMarkup

/// The context bar over a text selection in the PDF.
struct PdfMarkupBar: View {
    let mark: (PdfMarkupKind) -> Void
    let copy: () -> Void

    var body: some View {
        KitContextBar(items: PdfMarkupKind.allCases.map { kind in (tr(kind.titleKey), "pdf-mark-\(kind.rawValue)", { mark(kind) }) }
                      + [(tr("mob_copy"), "pdf-mark-copy", copy)])
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("pdf-mark-bar")
    }
}

// MARK: PdfFill

/// Form filling through the engine: its widgets in page order (text, choice, check box, radio), the current one
/// shown in the bar above the keyboard and scrolled to. Values are kept until Done, then written in one call
/// (`pdfSetFormFields`, appearances regenerated, fields stay live) as one step of the file's history.
@MainActor
@Observable
final class PdfFill {
    private(set) var fields: [PdfFormWidget] = []
    private(set) var values: [String: String] = [:]
    var index = 0
    var value = "" { didSet { if value != oldValue, let field = current { values[field.name] = value } } }

    var current: PdfFormWidget? { fields.indices.contains(index) ? fields[index] : nil }
    var isButton: Bool { ["checkbox", "radio"].contains(current?.kind ?? "") }
    var isChoice: Bool { ["choice", "multi-choice"].contains(current?.kind ?? "") }
    var changed: [PdfFieldValue] {
        var seen = Set<String>()
        return fields.compactMap { field in
            guard let value = values[field.name], value != field.value, seen.insert(field.name).inserted else { return nil }
            return PdfFieldValue(name: field.name, value: value)
        }
    }

    /// The widgets of a PDF in reading order (page, then top to bottom, then left to right).
    nonisolated static func fields(of data: Data) -> [PdfFormWidget] {
        ((try? pdfFormFields(bytes: data)) ?? []).sorted { a, b in
            if a.page != b.page { return a.page < b.page }
            if abs(a.y1 - b.y1) > 4 { return a.y1 > b.y1 }
            return a.x0 < b.x0
        }
    }

    func start(_ data: Data, view: PDFView?) {
        fields = Self.fields(of: data)
        values = [:]
        show(0, in: view)
    }

    func show(_ i: Int, in view: PDFView?) {
        guard !fields.isEmpty else { return }
        index = (i + fields.count) % fields.count
        let field = fields[index]
        value = values[field.name] ?? field.value
        if let page = view?.document?.page(at: Int(field.page)) {
            let rect = CGRect(x: field.x0, y: field.y0, width: field.x1 - field.x0, height: field.y1 - field.y0)
            view?.go(to: rect.insetBy(dx: -40, dy: -80), on: page)
        }
    }

    /// A check box or radio button: its "on" state, or "Off".
    var isOn: Bool { isButton && value != "Off" && !value.isEmpty }

    func toggle() {
        guard let field = current, isButton else { return }
        // A radio button's state name selects it within its group; the engine writes the group.
        value = isOn ? "Off" : (field.options.first ?? "Yes")
    }

    var name: String {
        guard let field = current else { return "" }
        return field.name.isEmpty ? tr("mob_pdf_field_n", index + 1) : field.name
    }
}

/// The bar above the keyboard while filling: the field's name and number, its value, Previous/Next.
struct PdfFillBar: View {
    @Bindable var fill: PdfFill
    let view: PDFView?
    @FocusState private var focused: Bool

    var body: some View {
        VStack(alignment: .leading, spacing: 8) {
            HStack {
                Text(fill.name).font(.footnote.weight(.semibold)).lineLimit(1).accessibilityIdentifier("pdf-fill-name")
                Spacer()
                Text(tr("mob_find_of", fill.index + 1, fill.fields.count)).font(.caption.monospacedDigit()).foregroundStyle(Theme.sub)
                    .accessibilityIdentifier("pdf-fill-count")
            }
            HStack(spacing: 6) {
                if fill.isChoice, let field = fill.current {
                    Menu {
                        ForEach(field.options, id: \.self) { option in Button(option) { fill.value = option } }
                    } label: {
                        HStack {
                            Text(fill.value.isEmpty ? fill.name : fill.value).font(.body).lineLimit(1)
                            Spacer(minLength: 0)
                            KitIcon(name: "down", side: 18)
                        }
                        .padding(.horizontal, 14).frame(height: 44)
                        .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                    }
                    .accessibilityIdentifier("pdf-fill-choice")
                } else if fill.isButton {
                    Button { fill.toggle() } label: {
                        HStack(spacing: 10) {
                            KitIcon(name: fill.isOn ? "checkCircle" : "circle").foregroundStyle(fill.isOn ? Theme.accent : Theme.sub)
                            Text(fill.name).font(.body)
                            Spacer(minLength: 0)
                        }
                        .frame(height: 44).contentShape(Rectangle())
                    }
                    .buttonStyle(.plain)
                    .accessibilityAddTraits(fill.isOn ? .isSelected : [])
                    .accessibilityIdentifier("pdf-fill-check")
                } else {
                    TextField(fill.name, text: $fill.value)
                        .font(.body)
                        .focused($focused)
                        .submitLabel(.next)
                        .onSubmit { fill.show(fill.index + 1, in: view); focused = true }
                        .padding(.horizontal, 14).frame(height: 44)
                        .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                        .accessibilityIdentifier("pdf-fill-field")
                }
                IconButton(symbol: "up", label: tr("mob_previous"), identifier: "pdf-fill-previous") { fill.show(fill.index - 1, in: view) }
                IconButton(symbol: "down", label: tr("mob_next"), identifier: "pdf-fill-next") { fill.show(fill.index + 1, in: view) }
            }
        }
        .padding(.horizontal, 12).padding(.vertical, 8)
        .background(.bar)
        .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
        .onAppear { focused = !fill.isButton && !fill.isChoice }
    }
}

// MARK: PdfPages

/// The page organiser: thumbnails in two columns; tap to choose pages; the bottom bar rotates, moves, extracts and
/// deletes them (delete asks first). Each command is one step of the file's history.
struct PdfPagesScreen: View {
    @Environment(AppModel.self) private var model
    let fileID: Int
    let close: () -> Void
    @State private var selected: Set<Int> = []
    @State private var confirmDelete = false
    /// SCN42 Edges: the page whose corners are being set.
    @State private var edges: Int?
    @State private var thumbnails: [Int: UIImage] = [:]
    /// Why the last command was refused (the app's notices are under this full-screen cover).
    @State private var failure: String?

    private var file: OpenedFile? { model.files.first { $0.id == fileID } }
    private var document: PDFDocument? { file.flatMap { PDFDocument(data: $0.bytes) } }

    var body: some View {
        let document = document
        let count = document?.pageCount ?? 0
        NavigationStack {
            ScrollView {
                if let failure {
                    KitBanner(text: failure, actions: [(tr("close"), "pdf-pages-failure-close", { self.failure = nil })])
                        .padding(.horizontal, 16).padding(.top, 12)
                        .accessibilityIdentifier("pdf-pages-failure")
                }
                LazyVGrid(columns: [GridItem(.flexible(), spacing: 16), GridItem(.flexible(), spacing: 16)], spacing: 16) {
                    ForEach(0..<count, id: \.self) { i in
                        cell(i, document: document)
                    }
                }
                .padding(16)
            }
            .background(Theme.desk)
            .safeAreaInset(edge: .bottom, spacing: 0) { actions(count: count) }
            .kitAppBar(selected.isEmpty ? tr("mob_pdf_pages") : tr("mob_selected_count", selected.count), nav: .close,
                       navIdentifier: "pdf-pages-close", trailingCount: 2, onNav: close) {
                // SCN42 Edges for the one selected page (in the bar: the action bar holds five commands).
                IconButton(symbol: "crop", label: tr("mob_scan_edges"), identifier: "pdf-pages-edges") { edges = selected.count == 1 ? selected.first : nil }
                    .disabled(selected.count != 1).opacity(selected.count == 1 ? 1 : 0.4)
                IconButton(symbol: "check", label: tr("mob_select_all"), identifier: "pdf-pages-all") {
                    selected = selected.count == count ? [] : Set(0..<count)
                }
            }
        }
        .confirmationDialog(tr("mob_pdf_delete_pages", selected.count), isPresented: $confirmDelete, titleVisibility: .visible) {
            Button(tr("mob_delete"), role: .destructive) {
                let pages = Array(selected)
                run { try PDFEdit.deletePages($0, pages) }
                selected = []
            }
                .accessibilityIdentifier("pdf-pages-delete-confirm")
        }
        .onChange(of: file?.bytes) { _, _ in thumbnails = [:] }
        .fullScreenCover(item: Binding(get: { edges.map(EdgesPage.init) }, set: { edges = $0?.index })) { page in
            if let image = document?.page(at: page.index).map(PDFEdit.pageImage) {
                ScanEdgesScreen(image: image) { corners in
                    edges = nil
                    guard let corners else { return }
                    run { try PDFEdit.straighten($0, page: page.index, corners: corners) }
                }
            }
        }
    }

    private struct EdgesPage: Identifiable { let index: Int; var id: Int { index } }

    private func cell(_ i: Int, document: PDFDocument?) -> some View {
        let on = selected.contains(i)
        return Button {
            if on { selected.remove(i) } else { selected.insert(i) }
        } label: {
            VStack(spacing: 6) {
                Group {
                    if let image = thumbnail(i, document: document) {
                        Image(uiImage: image).resizable().scaledToFit()
                    } else {
                        Color.white
                    }
                }
                .frame(height: 200)
                .frame(maxWidth: .infinity)
                .background(Color.white)
                .overlay(RoundedRectangle(cornerRadius: Theme.tagRadius, style: .continuous).stroke(on ? Theme.accent : Theme.line, lineWidth: on ? 3 : 1))
                .overlay(alignment: .topTrailing) {
                    if on { KitIcon(name: "checkCircle").foregroundStyle(Theme.accent).padding(6) }
                }
                Text("\(i + 1)").font(.footnote.monospacedDigit()).foregroundStyle(Theme.sub)
            }
        }
        .buttonStyle(.plain)
        .accessibilityLabel(tr("pdf_page", i + 1, document?.pageCount ?? 0))
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier("pdf-page-\(i)")
    }

    private func thumbnail(_ i: Int, document: PDFDocument?) -> UIImage? {
        if let image = thumbnails[i] { return image }
        guard let page = document?.page(at: i) else { return nil }
        let image = page.thumbnail(of: CGSize(width: 300, height: 400), for: .mediaBox)
        DispatchQueue.main.async { thumbnails[i] = image }
        return image
    }

    private func actions(count: Int) -> some View {
        let one = selected.count == 1 ? selected.first : nil
        let none = selected.isEmpty
        return KitActionBar(items: [
            KitAction(symbol: "rotate", label: tr("mob_img_rotate"), identifier: "pdf-pages-rotate", enabled: !none) {
                let pages = Array(selected)
                run { try PDFEdit.rotatePages($0, pages) }
            },
            KitAction(symbol: "moveUp", label: tr("mob_move_earlier"), identifier: "pdf-pages-earlier", enabled: (one ?? 0) > 0) {
                guard let i = one else { return }
                run { try PDFEdit.movePage($0, from: i, to: i - 1) }
                selected = [i - 1]
            },
            KitAction(symbol: "moveDown", label: tr("mob_move_later"), identifier: "pdf-pages-later", enabled: one.map { $0 < count - 1 } ?? false) {
                guard let i = one else { return }
                run { try PDFEdit.movePage($0, from: i, to: i + 1) }
                selected = [i + 1]
            },
            KitAction(symbol: "download", label: tr("mob_pdf_extract"), identifier: "pdf-pages-extract", enabled: !none) { extract() },
            KitAction(symbol: "trash", label: tr("mob_delete"), identifier: "pdf-pages-delete", kind: .danger,
                      enabled: !none && selected.count < count) { confirmDelete = true },
        ])
    }

    private func run(_ change: @escaping @Sendable (Data) throws -> Data) {
        guard let source = file else { return }
        Task {
            do {
                let bytes = try await Engine.run { try change(source.bytes) }
                if bytes != source.bytes { try await model.replace(source, with: bytes) }
                failure = nil
            } catch is CancellationError {
            } catch { failure = error.engineMessage }
        }
    }

    private func extract() {
        guard let source = file else { return }
        let pages = Array(selected).sorted()
        Task {
            do {
                let bytes = try await Engine.run { try PDFEdit.extractPages(source.bytes, pages) }
                let suffix = pages.count == 1 ? "\(pages[0] + 1)" : "\(pages[0] + 1)-\(pages[pages.count - 1] + 1)"
                model.output(name: "\(source.stem)-\(suffix).pdf", bytes: bytes, into: model.places.saveFolder)
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }
}

/// PdfSaveAs options in the kit Save As sheet.
struct PdfSaveOptionsView: View {
    @Binding var options: PdfSaveOptions

    var body: some View {
        VStack(spacing: 0) {
            KitSwitch(title: tr("mob_pdf_compress"), subtitle: tr("mob_pdf_compress_sub"), isOn: $options.compress, identifier: "save-compress")
            KitSwitch(title: tr("mob_remove_hidden"), subtitle: tr("mob_pdf_remove_hidden_sub"), isOn: $options.removeHidden,
                      identifier: "save-remove-hidden")
            KitOption(title: tr("mob_pdf_password")) {
                // Shown as typed: it is set here for others to open the file with (a secure field would also make
                // the system offer to store it as an account password).
                TextField(tr("mob_pdf_password_none"), text: $options.password)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .multilineTextAlignment(.trailing)
                    .frame(maxWidth: 180)
                    .accessibilityIdentifier("save-password")
            }
        }
    }
}

// MARK: - SCN42 Edges

extension PDFEdit {
    /// The page drawn as a picture (about 150 dpi), for setting its edges.
    static func pageImage(_ page: PDFPage) -> UIImage {
        let bounds = page.bounds(for: .mediaBox)
        let scale = min(2, 2000 / max(bounds.width, bounds.height))
        return page.thumbnail(of: CGSize(width: bounds.width * scale, height: bounds.height * scale), for: .mediaBox)
    }

    /// Straightens page `index` from four corners (top left, top right, bottom right, bottom left, in the page
    /// picture's pixels) with the engine's perspective warp (`imageEdit`, the SCN42 Edges warp); the page is replaced
    /// by the straightened picture with its text recognised again.
    static func straighten(_ bytes: Data, page index: Int, corners: [CGPoint]) throws -> Data {
        guard let document = PDFDocument(data: bytes), let page = document.page(at: index),
              let png = pageImage(page).pngData() else { throw CocoaError(.fileReadCorruptFile) }
        let operation: [String: Any] = ["op": "perspective", "points": corners.flatMap { [Double($0.x), Double($0.y)] }, "width": 0, "height": 0]
        let json = String(decoding: try JSONSerialization.data(withJSONObject: [operation]), as: UTF8.self)
        let warped = try imageEdit(bytes: png, operationsJson: json, format: "jpeg")
        guard let picture = UIImage(data: warped), let single = PDFDocument(data: try ScanPDF.make(images: [picture])),
              let replacement = single.page(at: 0) else { throw CocoaError(.fileReadCorruptFile) }
        document.removePage(at: index)
        document.insert(replacement, at: index)
        guard let data = document.dataRepresentation() else { throw CocoaError(.fileWriteUnknown) }
        return data
    }
}

/// SCN42 Edges: the page on the media palette with four corner handles (44 pt targets) joined by the accent
/// outline; Apply straightens the page to them.
struct ScanEdgesScreen: View {
    let image: UIImage
    let done: ([CGPoint]?) -> Void
    /// Corners in the picture's unit square: top left, top right, bottom right, bottom left.
    @State private var corners: [CGPoint] = [CGPoint(x: 0.08, y: 0.08), CGPoint(x: 0.92, y: 0.08), CGPoint(x: 0.92, y: 0.92), CGPoint(x: 0.08, y: 0.92)]

    var body: some View {
        NavigationStack {
            GeometryReader { geometry in
                let fit = AVMakeRect(aspectRatio: image.size, insideRect: CGRect(origin: .zero, size: geometry.size).insetBy(dx: 24, dy: 24))
                ZStack(alignment: .topLeading) {
                    Color.black
                    Image(uiImage: image).resizable().frame(width: fit.width, height: fit.height).offset(x: fit.minX, y: fit.minY)
                    Path { path in
                        path.addLines(corners.map { point(in: fit, $0) })
                        path.closeSubpath()
                    }
                    .stroke(Theme.accent, lineWidth: 2)
                    ForEach(0..<4, id: \.self) { i in
                        Circle().fill(Color.white).overlay(Circle().stroke(Theme.accent, lineWidth: 3))
                            .frame(width: 22, height: 22)
                            .frame(width: 44, height: 44).contentShape(Rectangle())
                            .position(point(in: fit, corners[i]))
                            .gesture(DragGesture().onChanged { value in
                                corners[i] = CGPoint(x: min(1, max(0, (value.location.x - fit.minX) / fit.width)),
                                                     y: min(1, max(0, (value.location.y - fit.minY) / fit.height)))
                            })
                            .accessibilityElement()
                            .accessibilityLabel(tr("mob_scan_corner", i + 1))
                            .accessibilityIdentifier("edges-corner-\(i)")
                    }
                }
            }
            .ignoresSafeArea(edges: .bottom)
            .kitAppBar(tr("mob_scan_edges"), nav: .close, navIdentifier: "edges-close", onNav: { done(nil) }) {
                Button(tr("markup_apply")) {
                    let size = CGSize(width: image.size.width * image.scale, height: image.size.height * image.scale)
                    done(corners.map { CGPoint(x: $0.x * size.width, y: $0.y * size.height) })
                }
                .fontWeight(.semibold)
                .accessibilityIdentifier("edges-apply")
            }
            // The page lies on a dark stage: the bar is drawn dark too, so its title and buttons stay readable.
            .toolbarColorScheme(.dark, for: .navigationBar)
            .toolbarBackground(.visible, for: .navigationBar)
        }
    }

    private func point(in rect: CGRect, _ unit: CGPoint) -> CGPoint {
        CGPoint(x: rect.minX + unit.x * rect.width, y: rect.minY + unit.y * rect.height)
    }
}
