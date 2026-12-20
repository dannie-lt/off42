import PhotosUI
import PDFKit
import SwiftUI

/// A tap on a page waiting for its text (Text tool).
private struct TextPlacement: Identifiable {
    let id = UUID()
    let page: Int
    let point: CGPoint
}

/// Pages rendered on the device by PDFKit. PDF42: the markup tools along the bottom (pen, text, rectangle, signature,
/// select) — each mark is one Undo step and the file is saved in place; the signature is drawn by hand once and
/// written into the page itself. iPad: page thumbnails on the left and the page and zoom in the status bar. SCN42:
/// Add pages (the camera again) instead of the markup tools.
struct PDFDocumentView: View {
    @Environment(AppModel.self) private var model
    @Environment(EditorState.self) private var state
    @Environment(\.horizontalSizeClass) private var sizeClass
    let file: OpenedFile
    let info: PdfInfo
    /// The phone screen's kit search bar (PdfSearch) drives the PDF view through this.
    var finder: PdfFinder? = nil
    @State private var page = 1
    @State private var pageCount = 0
    @State private var placement: TextPlacement?
    @State private var placementText = ""
    @State private var drawingSignature = false
    @State private var signature: UIImage? = SavedSignature.load()
    @State private var zoom: CGFloat = 1

    private var scanner: Bool { model.productName == "SCN42" }
    private var markup: Bool { info.editable && !info.encrypted && !scanner }

    var body: some View {
        Group {
            if info.encrypted {
                ContentUnavailableView { Label { Text(tr("pdf_encrypted")) } icon: { Image(suite: "lock.doc", side: 40) } }
                    .accessibilityIdentifier("pdf-encrypted")
            } else {
                HStack(spacing: 0) {
                    if sizeClass == .regular && state.sidebar {
                        PDFThumbnails(data: file.bytes, page: $page).frame(width: 150)
                        Divider()
                    }
                    PDFKitView(data: file.bytes, page: $page, pageCount: $pageCount, zoom: $zoom, tool: markup ? state.pdfTool : nil,
                               edit: edit, finder: finder)
                        .id(file.id)
                        .ignoresSafeArea(edges: .bottom)
                }
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            if !info.encrypted { bottom }
        }
        .alert(tr("pdf_tool_text"), isPresented: Binding(get: { placement != nil }, set: { if !$0 { placement = nil } })) {
            TextField(tr("pdf_tool_text"), text: $placementText).accessibilityIdentifier("pdf-text-input")
            Button(tr("markup_insert")) { insertText() }.accessibilityIdentifier("pdf-text-insert")
            Button(tr("cancel"), role: .cancel) { placement = nil }
        }
        .sheet(isPresented: $drawingSignature) {
            SignaturePad { image in
                drawingSignature = false
                if let image {
                    SavedSignature.save(image)
                    signature = image
                    state.pdfTool = .signature
                } else if signature == nil {
                    state.pdfTool = nil
                }
            }
        }
        .onChange(of: state.pdfTool) { _, tool in
            if tool == .signature && signature == nil { drawingSignature = true }
        }
        .onChange(of: page) { _, value in state.index = value - 1 }
    }

    /// The bottom of the reader (Apple system): the chosen tool's hint and, on iPhone, the page number float as small
    /// cards over the page; under them the floating tool dock (PDF42) or Add Pages (SCN42); on iPad the status bar
    /// with the page and zoom closes the window. The page scrolls under all of it.
    @ViewBuilder
    private var bottom: some View {
        VStack(spacing: 6) {
            if markup, let hint {
                Text(hint)
                    .font(.footnote)
                    .foregroundStyle(state.pdfTool == .signature ? Color.green : Color.secondary)
                    .multilineTextAlignment(.center)
                    .padding(.horizontal, 12)
                    .padding(.vertical, 6)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                    .padding(.horizontal, 16)
                    .accessibilityIdentifier("pdf-tool-hint")
            }
            if sizeClass != .regular && pageCount > 0 { pagePill }
            if markup {
                MarkupBar(tool: Binding(get: { state.pdfTool }, set: { state.pdfTool = $0 }), redraw: { drawingSignature = true },
                          hasSignature: signature != nil)
            }
            #if SCANNER_EDITION
            if scanner && info.editable {
                AddScanPagesButton(file: file)
                    .font(.body.weight(.semibold))
                    .padding(.horizontal, 20)
                    .frame(minHeight: 50)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
                    .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
                    .padding(.bottom, 8)
            }
            #endif
            if sizeClass == .regular && pageCount > 0 {
                EditorStatusBar(text: tr("pdf_page", page, pageCount), identifier: "pdf-page-label") {
                    ZoomControl(zoom: $zoom)
                }
            } else if !markup && !(scanner && info.editable) {
                Color.clear.frame(height: 4)
            }
        }
    }

    private var pagePill: some View {
        Text(tr("pdf_page", page, pageCount))
            .font(.footnote.monospacedDigit())
            .padding(.horizontal, 12)
            .padding(.vertical, 6)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            .accessibilityIdentifier("pdf-page-label")
    }

    private var hint: String? {
        switch state.pdfTool {
        case .signature?: return signature == nil ? nil : tr("pdf_signature_in_pdf")
        case .text?: return tr("pdf_tap_text")
        case .select?: return tr("pdf_tap_remove")
        default: return nil
        }
    }

    /// One change of the open PDF (a mark, a text, the signature), as one Undo step.
    private func edit(_ change: PDFKitView.Change) {
        if case let .text(page, point) = change {
            placementText = ""
            placement = TextPlacement(page: page, point: point)
            return
        }
        let source = file, signature = signature
        Task {
            do {
                let bytes: Data? = try await Engine.run {
                    switch change {
                    case let .ink(page, points): return try PDFEdit.addInk(source.bytes, page: page, points: points)
                    case let .rectangle(page, rect): return try PDFEdit.addRectangle(source.bytes, page: page, rect: rect)
                    case let .signature(page, point):
                        guard let signature else { return nil }
                        return try PDFEdit.placeSignature(source.bytes, page: page, at: point, image: signature)
                    case let .remove(page, point): return try PDFEdit.removeAnnotation(source.bytes, page: page, at: point)
                    case .text: return nil
                    }
                }
                if let bytes, bytes != source.bytes { try await model.replace(source, with: bytes) }
            } catch is CancellationError {
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }

    private func insertText() {
        guard let placement else { return }
        let text = placementText, source = file
        self.placement = nil
        Task {
            do {
                let bytes = try await Engine.run { try PDFEdit.addText(source.bytes, page: placement.page, at: placement.point, text: text) }
                if bytes != source.bytes { try await model.replace(source, with: bytes) }
            } catch is CancellationError {
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }
}

/// Pen, Text, Box, Sign, Select in the floating dock (as `KitActionBar`: material, radius 16, icon and short name);
/// the chosen tool in the accent tint; choosing it again puts it away. A long press on Sign draws a new signature.
private struct MarkupBar: View {
    @Binding var tool: PDFTool?
    let redraw: () -> Void
    let hasSignature: Bool

    var body: some View {
        HStack(alignment: .top, spacing: 2) {
            ForEach(PDFTool.allCases) { item in
                let active = tool == item
                Button { tool = active ? nil : item } label: {
                    VStack(spacing: 3) {
                        KitIcon(name: item.symbol, side: 22)
                        Text(tr(shortKey(item))).font(.caption2.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
                    }
                    .frame(maxWidth: 76, minHeight: 50)
                    .frame(maxWidth: .infinity)
                    .foregroundStyle(active ? Theme.onText : Theme.text)
                    .background(active ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr(item.titleKey))
                .accessibilityAddTraits(active ? .isSelected : [])
                .accessibilityIdentifier("pdf-tool-\(item.rawValue)")
                .contextMenu {
                    if item == .signature && hasSignature {
                        Button(action: redraw) { Label(tr("pdf_new_signature"), suite: "sign") }
                    }
                }
            }
        }
        .padding(6)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        .padding(.horizontal, 12).padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("pdf-markup-bar")
    }

    /// Short names that fit the dock in every language (the full name is the accessibility label).
    private func shortKey(_ item: PDFTool) -> String {
        switch item {
        case .rectangle: return "mob_img_box"
        case .signature: return "mob_pdf_sign"
        default: return item.titleKey
        }
    }
}

/// −, the zoom in percent (tap: fit the width), + — the right end of the iPad status bar.
struct ZoomControl: View {
    @Binding var zoom: CGFloat

    var body: some View {
        HStack(spacing: 2) {
            Button { zoom = max(0.25, zoom / 1.25) } label: { Image(suite: "minus").frame(width: 36, height: 30) }
                .accessibilityLabel(tr("text_zoom_out"))
            Button { zoom = 0 } label: {
                Text("\(Int((zoom == 0 ? 1 : zoom) * 100)) %").font(.footnote.monospacedDigit()).frame(minWidth: 52, minHeight: 30)
            }
            .accessibilityLabel(tr("editor_zoom_fit"))
            .accessibilityIdentifier("zoom-fit")
            Button { zoom = min(8, (zoom == 0 ? 1 : zoom) * 1.25) } label: { Image(suite: "plus").frame(width: 36, height: 30) }
                .accessibilityLabel(tr("text_zoom_in"))
        }
        .buttonStyle(.plain)
        .foregroundStyle(.secondary)
    }
}

/// The page actions and document info (inspector): rotate or save the current page, the handwriting and stamp
/// generators, then the engine's page count, metadata, bookmarks, attachments and form fields.
struct PDFInspector: View {
    @Environment(AppModel.self) private var model
    @Environment(EditorState.self) private var state
    let file: OpenedFile
    let info: PdfInfo
    @State private var working = false
    @State private var generator: Generator?

    /// The handwriting and stamp generators open as sheets: the inspector is not a navigation stack on iPad.
    enum Generator: String, Identifiable {
        case signature, stamp
        var id: String { rawValue }
    }

    var body: some View {
        List {
            if info.editable && !info.encrypted {
                Section(tr("pdf_page", state.index + 1, Int(info.pages))) {
                    Button { editPage(extract: false) } label: { Label(tr("image_rotate"), suite: "rotate") }
                        .accessibilityIdentifier("pdf-rotate")
                    Button { editPage(extract: true) } label: { Label(tr("pdf_extract_page"), suite: "download") }
                        .accessibilityIdentifier("pdf-extract")
                }
                .disabled(working)
                if model.productName != "SCN42" {
                    Section(tr("section_marks")) {
                        Button { generator = .signature } label: { Label(tr("sig_title"), suite: "signature") }
                            .accessibilityIdentifier("pdf-signature")
                        Button { generator = .stamp } label: { Label(tr("stamp_title"), suite: "seal") }
                            .accessibilityIdentifier("pdf-stamp")
                    }
                }
            }
            PDFInfoSections(info: info)
        }
        .listStyle(.insetGrouped)
        .accessibilityIdentifier("pdf-info")
        .sheet(item: $generator) { generator in
            NavigationStack {
                Group {
                    switch generator {
                    case .signature: SignatureView()
                    case .stamp: StampView()
                    }
                }
                .toolbar {
                    ToolbarItem(placement: .confirmationAction) {
                        Button(tr("done")) { self.generator = nil }.accessibilityIdentifier("generator-done")
                    }
                }
            }
        }
    }

    private func editPage(extract: Bool) {
        let requested = state.index + 1, source = file
        working = true
        Task {
            defer { working = false }
            do {
                let output = try await Engine.run {
                    try AppleProtectedPDF.pageOutput(source.bytes, index: UInt32(requested - 1), extract: extract)
                }
                if extract {
                    model.output(name: "\(source.stem)-\(requested).pdf", bytes: output)
                } else {
                    try await model.replace(source, with: output)
                }
            } catch is CancellationError {
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }
}

/// Page thumbnails (iPad sidebar); a tap shows that page.
private struct PDFThumbnails: View {
    let data: Data
    @Binding var page: Int
    @State private var images: [UIImage] = []

    var body: some View {
        ScrollViewReader { reader in
            ScrollView {
                LazyVStack(spacing: 12) {
                    ForEach(images.indices, id: \.self) { index in
                        Button { page = index + 1 } label: {
                            VStack(spacing: 4) {
                                Image(uiImage: images[index]).resizable().scaledToFit()
                                    .background(Color.white)
                                    .overlay(RoundedRectangle(cornerRadius: 2)
                                        .stroke(index + 1 == page ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(.separator)),
                                                lineWidth: index + 1 == page ? 3 : 0.5))
                                Text(index + 1, format: .number).font(.caption).foregroundStyle(.secondary)
                            }
                        }
                        .buttonStyle(.plain)
                        .id(index + 1)
                        .accessibilityLabel(tr("pdf_page", index + 1, images.count))
                        .accessibilityIdentifier("pdf-thumb-\(index)")
                    }
                }
                .padding(12)
            }
            .onChange(of: page) { _, value in withAnimation { reader.scrollTo(value) } }
        }
        .background(Color(.secondarySystemBackground))
        .task(id: data) {
            images = (try? await Engine.run { () -> [UIImage] in
                guard let document = PDFDocument(data: data) else { return [] }
                return (0..<min(document.pageCount, 500)).compactMap { document.page(at: $0)?.thumbnail(of: CGSize(width: 240, height: 320), for: .cropBox) }
            }) ?? []
        }
    }
}

/// Draw a signature with a finger or Apple Pencil; Done keeps it for this and later documents.
/// PdfSignPad: draw, type or take the signature from a photo of paper; kept on the device for the next document.
private struct SignaturePad: View {
    enum Mode: Hashable { case draw, type, photo }
    let done: (UIImage?) -> Void
    @State private var canvas = SignatureCanvas.Controller()
    @State private var mode = Mode.draw
    @State private var typed = ""
    @State private var photoItem: PhotosPickerItem?
    @State private var photo: UIImage?

    var body: some View {
        NavigationStack {
            VStack(spacing: 12) {
                KitSegments(items: [(Mode.draw, tr("mob_sign_draw")), (Mode.type, tr("mob_sign_type")), (Mode.photo, tr("mob_sign_photo"))],
                            selection: $mode, identifier: "signature-mode",
                            segmentIdentifiers: ["signature-mode-draw", "signature-mode-type", "signature-mode-photo"])
                Group {
                    switch mode {
                    case .draw:
                        SignatureCanvas(controller: canvas)
                            .accessibilityIdentifier("signature-pad")
                    case .type:
                        Text(typed.isEmpty ? " " : typed)
                            .font(.custom("SnellRoundhand-Bold", size: 44))
                            .foregroundStyle(Color(PDFEdit.ink))
                            .lineLimit(1).minimumScaleFactor(0.3)
                            .padding(.horizontal, 20)
                            .frame(maxWidth: .infinity, maxHeight: .infinity)
                            .accessibilityIdentifier("signature-typed-preview")
                    case .photo:
                        if let photo {
                            Image(uiImage: photo).resizable().scaledToFit().padding(12).accessibilityIdentifier("signature-photo-preview")
                        } else {
                            PhotosPicker(selection: $photoItem, matching: .images) {
                                Label(tr("mob_sign_choose_photo"), suite: "picture").font(.subheadline.weight(.semibold))
                            }
                            .accessibilityIdentifier("signature-photo-pick")
                        }
                    }
                }
                .frame(height: 200)
                .frame(maxWidth: .infinity)
                .background(Color.white, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                .overlay(alignment: .bottom) {
                    Rectangle().fill(Color(white: 0.75)).frame(height: 1).padding(.horizontal, 24).padding(.bottom, 46)
                }
                .environment(\.colorScheme, .light)
                if mode == .type {
                    KitField(text: $typed, placeholder: tr("mob_sign_name"), identifier: "signature-name")
                }
                Text(mode == .photo ? tr("mob_sign_photo_hint") : tr("pdf_draw_signature")).font(.footnote).foregroundStyle(.secondary)
                Spacer()
            }
            .padding()
            .background(Color(.systemGroupedBackground))
            .navigationTitle(tr("sig_title"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(tr("cancel")) { done(nil) } }
                ToolbarItem(placement: .primaryAction) {
                    Button(tr("editor_clear")) { canvas.clear(); typed = ""; photo = nil; photoItem = nil }
                        .accessibilityIdentifier("signature-clear")
                }
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("done")) { done(image()) }.accessibilityIdentifier("signature-done")
                }
            }
            .onChange(of: photoItem) { _, item in
                Task {
                    guard let item, let data = try? await item.loadTransferable(type: Data.self), let image = UIImage(data: data) else { return }
                    photo = SignatureImages.inkOnly(image)
                }
            }
        }
        .presentationDetents([.medium, .large])
    }

    private func image() -> UIImage? {
        switch mode {
        case .draw: return canvas.image()
        case .type: return SignatureImages.typed(typed)
        case .photo: return photo
        }
    }
}

/// Signatures from a typed name or a photo of paper.
enum SignatureImages {
    /// The name in a handwriting font, in signature ink, on a transparent background.
    static func typed(_ name: String) -> UIImage? {
        let text = name.trimmingCharacters(in: .whitespaces)
        guard !text.isEmpty else { return nil }
        let font = UIFont(name: "SnellRoundhand-Bold", size: 72) ?? .italicSystemFont(ofSize: 64)
        let attributes: [NSAttributedString.Key: Any] = [.font: font, .foregroundColor: PDFEdit.ink]
        let size = (text as NSString).size(withAttributes: attributes)
        let format = UIGraphicsImageRendererFormat()
        format.opaque = false
        return UIGraphicsImageRenderer(size: CGSize(width: ceil(size.width) + 16, height: ceil(size.height) + 8), format: format).image { _ in
            (text as NSString).draw(at: CGPoint(x: 8, y: 4), withAttributes: attributes)
        }
    }

    /// The dark strokes of a photo of a signature on paper: light pixels become transparent, the rest signature ink.
    static func inkOnly(_ image: UIImage) -> UIImage? {
        let maxSide: CGFloat = 900
        let scale = min(1, maxSide / max(image.size.width, image.size.height))
        let size = CGSize(width: max(1, (image.size.width * scale).rounded()), height: max(1, (image.size.height * scale).rounded()))
        let width = Int(size.width), height = Int(size.height)
        guard let space = CGColorSpace(name: CGColorSpace.sRGB),
              let context = CGContext(data: nil, width: width, height: height, bitsPerComponent: 8, bytesPerRow: width * 4, space: space,
                                      bitmapInfo: CGImageAlphaInfo.premultipliedLast.rawValue) else { return nil }
        UIGraphicsPushContext(context)
        context.translateBy(x: 0, y: size.height)
        context.scaleBy(x: 1, y: -1)
        image.draw(in: CGRect(origin: .zero, size: size))
        UIGraphicsPopContext()
        var r: CGFloat = 0, g: CGFloat = 0, b: CGFloat = 0, a: CGFloat = 0
        PDFEdit.ink.getRed(&r, green: &g, blue: &b, alpha: &a)
        let ink = [r, g, b]
        guard let raw = context.data else { return nil }
        let pixels = raw.bindMemory(to: UInt8.self, capacity: context.bytesPerRow * height)
        for row in 0..<height {
        for column in 0..<width {
            let i = row * context.bytesPerRow + column * 4
            let luminance = 0.299 * Double(pixels[i]) + 0.587 * Double(pixels[i + 1]) + 0.114 * Double(pixels[i + 2])
            // Paper (light) → transparent; strokes (dark) → opaque ink, with a soft edge between.
            let alpha = max(0, min(1, (170 - luminance) / 90))
            pixels[i] = UInt8(Double(ink[0]) * 255 * alpha)
            pixels[i + 1] = UInt8(Double(ink[1]) * 255 * alpha)
            pixels[i + 2] = UInt8(Double(ink[2]) * 255 * alpha)
            pixels[i + 3] = UInt8(255 * alpha)
        }
        }
        guard let output = context.makeImage() else { return nil }
        return UIImage(cgImage: output)
    }
}

/// A finger-drawn line in signature ink on a transparent background (UIKit, smoothed).
private struct SignatureCanvas: UIViewRepresentable {
    final class Controller {
        weak var view: CanvasView?
        func clear() { view?.clear() }
        func image() -> UIImage? { view?.image() }
    }

    let controller: Controller

    func makeUIView(context: Context) -> CanvasView {
        let view = CanvasView()
        controller.view = view
        return view
    }

    func updateUIView(_ view: CanvasView, context: Context) { controller.view = view }

    final class CanvasView: UIView {
        private var strokes: [[CGPoint]] = []

        override init(frame: CGRect) {
            super.init(frame: frame)
            backgroundColor = .clear
            isMultipleTouchEnabled = false
        }

        @available(*, unavailable)
        required init?(coder: NSCoder) { fatalError("init(coder:) has not been implemented") }

        override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
            guard let touch = touches.first else { return }
            strokes.append([touch.location(in: self)])
            setNeedsDisplay()
        }

        override func touchesMoved(_ touches: Set<UITouch>, with event: UIEvent?) {
            guard let touch = touches.first, !strokes.isEmpty else { return }
            for sample in event?.coalescedTouches(for: touch) ?? [touch] { strokes[strokes.count - 1].append(sample.location(in: self)) }
            setNeedsDisplay()
        }

        func clear() { strokes = []; setNeedsDisplay() }

        private func path() -> UIBezierPath {
            let path = UIBezierPath()
            path.lineWidth = 2.6
            path.lineCapStyle = .round
            path.lineJoinStyle = .round
            for stroke in strokes {
                guard let first = stroke.first else { continue }
                path.move(to: first)
                if stroke.count == 1 { path.addLine(to: CGPoint(x: first.x + 0.5, y: first.y)) }
                for i in 1..<max(1, stroke.count) {
                    let mid = CGPoint(x: (stroke[i - 1].x + stroke[i].x) / 2, y: (stroke[i - 1].y + stroke[i].y) / 2)
                    path.addQuadCurve(to: mid, controlPoint: stroke[i - 1])
                }
            }
            return path
        }

        override func draw(_ rect: CGRect) {
            PDFEdit.ink.setStroke()
            path().stroke()
        }

        /// The drawn strokes cropped to their bounds, transparent around them.
        func image() -> UIImage? {
            guard !strokes.isEmpty else { return nil }
            let path = path()
            let box = path.bounds.insetBy(dx: -4, dy: -4)
            guard box.width > 8, box.height > 8 else { return nil }
            let format = UIGraphicsImageRendererFormat()
            format.scale = 3
            format.opaque = false
            return UIGraphicsImageRenderer(size: box.size, format: format).image { _ in
                PDFEdit.ink.setStroke()
                path.apply(CGAffineTransform(translationX: -box.minX, y: -box.minY))
                path.stroke()
            }
        }
    }
}

struct PDFInfoSections: View {
    let info: PdfInfo

    var body: some View {
        Group {
            Section {
                LabeledContent(tr("pdf_pages"), value: String(info.pages))
                    .accessibilityIdentifier("pdf-info-pages")
                ForEach(info.metadata, id: \.key) { entry in
                    LabeledContent(entry.key, value: entry.value)
                }
            }
            if !info.bookmarks.isEmpty {
                Section(tr("pdf_bookmarks")) {
                    ForEach(Array(info.bookmarks.enumerated()), id: \.offset) { _, title in Text(title) }
                }
            }
            if !info.attachments.isEmpty {
                Section(tr("pdf_attachments")) {
                    ForEach(Array(info.attachments.enumerated()), id: \.offset) { _, name in Text(name) }
                }
            }
            if !info.formFields.isEmpty {
                Section(tr("pdf_form_fields")) {
                    ForEach(Array(info.formFields.enumerated()), id: \.offset) { _, field in
                        LabeledContent(field.name, value: field.value.isEmpty ? field.kind : field.value)
                    }
                }
            }
        }
    }
}

/// PDFKit's view: continuous pages on a grey canvas, scaled to the width; reports the current page. With a markup tool
/// the page takes the touches: pen and rectangle draw while dragging (a live line over the page), text, signature
/// and select act on a tap. Each finished mark is reported in page coordinates.
struct PDFKitView: UIViewRepresentable {
    enum Change {
        case ink(page: Int, points: [CGPoint])
        case rectangle(page: Int, rect: CGRect)
        case text(page: Int, point: CGPoint)
        case signature(page: Int, point: CGPoint)
        case remove(page: Int, point: CGPoint)
    }

    let data: Data
    @Binding var page: Int
    @Binding var pageCount: Int
    var zoom: Binding<CGFloat> = .constant(1)
    var tool: PDFTool? = nil
    var edit: (Change) -> Void = { _ in }
    var finder: PdfFinder? = nil

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.autoScales = true
        view.pageShadowsEnabled = true
        view.backgroundColor = .systemGray5
        view.accessibilityIdentifier = "pdf-view"
        view.document = PDFDocument(data: data)
        context.coordinator.observe(view)
        context.coordinator.install(on: view)
        finder?.view = view
        let count = view.document?.pageCount ?? 0
        DispatchQueue.main.async { pageCount = count; page = 1 }
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {
        let coordinator = context.coordinator
        let changed = coordinator.parent.data != data
        coordinator.parent = self
        if changed, let document = PDFDocument(data: data) {
            let index = min(max(0, page - 1), max(0, document.pageCount - 1))
            let scale = view.scaleFactor, auto = view.autoScales
            coordinator.reloading = true
            view.document = document
            if !auto { view.scaleFactor = scale }
            if let target = document.page(at: index) { view.go(to: target) }
            coordinator.reloading = false
            DispatchQueue.main.async { pageCount = document.pageCount }
        } else if let current = view.currentPage, let document = view.document, document.index(for: current) != page - 1,
                  let target = document.page(at: page - 1), !coordinator.reloading, coordinator.requestedPage != page {
            // The sidebar asked for another page.
            coordinator.requestedPage = page
            view.go(to: target)
        }
        // Zoom from the status bar: 0 fits the width.
        let wanted = zoom.wrappedValue
        if wanted != coordinator.appliedZoom {
            coordinator.appliedZoom = wanted
            if wanted == 0 { view.autoScales = true } else { view.autoScales = false; view.scaleFactor = view.scaleFactorForSizeToFit * wanted }
        }
        coordinator.setTool(tool, on: view)
        finder?.view = view
    }

    static func dismantleUIView(_ view: PDFView, coordinator: Coordinator) {
        NotificationCenter.default.removeObserver(coordinator)
    }

    final class Coordinator: NSObject, UIGestureRecognizerDelegate {
        var reloading = false
        var requestedPage = 0
        var appliedZoom: CGFloat = 1
        var parent: PDFKitView
        private var tool: PDFTool?
        private let drag = UIPanGestureRecognizer()
        private let tap = UITapGestureRecognizer()
        private let preview = CAShapeLayer()
        private var stroke: [CGPoint] = []
        private var strokePage: PDFPage?

        init(_ parent: PDFKitView) { self.parent = parent }

        func observe(_ view: PDFView) {
            NotificationCenter.default.addObserver(self, selector: #selector(pageChanged(_:)), name: .PDFViewPageChanged, object: view)
        }

        func install(on view: PDFView) {
            drag.addTarget(self, action: #selector(dragged(_:)))
            drag.maximumNumberOfTouches = 1
            drag.delegate = self
            drag.isEnabled = false
            tap.addTarget(self, action: #selector(tapped(_:)))
            tap.delegate = self
            tap.isEnabled = false
            view.addGestureRecognizer(drag)
            view.addGestureRecognizer(tap)
            preview.strokeColor = PDFEdit.ink.cgColor
            preview.fillColor = UIColor.clear.cgColor
            preview.lineWidth = 2
            preview.lineCap = .round
            preview.lineJoin = .round
            view.layer.addSublayer(preview)
        }

        func setTool(_ tool: PDFTool?, on view: PDFView) {
            guard tool != self.tool else { return }
            self.tool = tool
            drag.isEnabled = tool?.drags == true
            tap.isEnabled = tool != nil && tool?.drags == false
            // While drawing, one finger draws and the page does not scroll (two fingers still zoom and scroll).
            for case let scroll as UIScrollView in view.subviews {
                scroll.panGestureRecognizer.minimumNumberOfTouches = tool?.drags == true ? 2 : 1
            }
        }

        func gestureRecognizer(_ gestureRecognizer: UIGestureRecognizer,
                               shouldRecognizeSimultaneouslyWith other: UIGestureRecognizer) -> Bool { gestureRecognizer === tap }

        @objc func pageChanged(_ notification: Notification) {
            guard !reloading, let view = notification.object as? PDFView, let page = view.currentPage,
                  let index = view.document?.index(for: page) else { return }
            requestedPage = index + 1
            parent.page = index + 1
        }

        @objc private func dragged(_ gesture: UIPanGestureRecognizer) {
            guard let view = gesture.view as? PDFView, let tool else { return }
            let location = gesture.location(in: view)
            switch gesture.state {
            case .began:
                strokePage = view.page(for: location, nearest: true)
                stroke = [location]
            case .changed:
                stroke.append(location)
                let path = UIBezierPath()
                if tool == .rectangle, let first = stroke.first {
                    path.append(UIBezierPath(rect: CGRect(x: min(first.x, location.x), y: min(first.y, location.y),
                                                          width: abs(location.x - first.x), height: abs(location.y - first.y))))
                } else if let first = stroke.first {
                    path.move(to: first)
                    for point in stroke.dropFirst() { path.addLine(to: point) }
                }
                preview.frame = view.bounds
                preview.path = path.cgPath
            case .ended:
                defer { preview.path = nil; stroke = []; strokePage = nil }
                guard let page = strokePage, let document = view.document else { return }
                let index = document.index(for: page)
                let points = stroke.map { view.convert($0, to: page) }
                if tool == .rectangle, let a = points.first, let b = points.last {
                    parent.edit(.rectangle(page: index, rect: CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y))))
                } else {
                    parent.edit(.ink(page: index, points: points))
                }
            default:
                preview.path = nil
                stroke = []
            }
        }

        @objc private func tapped(_ gesture: UITapGestureRecognizer) {
            guard let view = gesture.view as? PDFView, let tool else { return }
            let location = gesture.location(in: view)
            guard let page = view.page(for: location, nearest: true), let document = view.document else { return }
            let index = document.index(for: page)
            let point = view.convert(location, to: page)
            switch tool {
            case .text: parent.edit(.text(page: index, point: point))
            case .signature: parent.edit(.signature(page: index, point: point))
            case .select: parent.edit(.remove(page: index, point: point))
            default: break
            }
        }
    }
}
