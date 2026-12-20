import SwiftUI

/// IMG42 on a phone (ImgView, ImgAdjust, ImgInfo): the picture on the media palette (dark in both themes), the kit
/// app bar (back, name, Undo, More with Redo) and the bottom action bar — Rotate, Flip, Adjust, Info. Every command
/// is an engine call on the image's bytes and one step of the file's history, kept in the image's own format when the
/// engine writes it (a PNG copy otherwise).
struct ImageScreen: View {
    enum InfoStart: Identifiable { case top, provenance; var id: Self { self } }

    @Environment(AppModel.self) private var model
    let file: OpenedFile
    let preview: Data
    @State private var picture: UIImage?
    @State private var adjusting = false
    /// ImgInfo, opened from Info (top) or from the provenance badge (Provenance first).
    @State private var info: InfoStart?
    @State private var working = false
    @State private var marking = false
    @State private var provenance: ImageProvenance?

    var body: some View {
        ZStack {
            Color.black.ignoresSafeArea()
            if let picture {
                Image(uiImage: picture).resizable().scaledToFit()
                    .accessibilityLabel(file.name)
                    .accessibilityIdentifier("image-preview")
                    .padding(8)
            } else {
                ProgressView().tint(.white)
            }
        }
        .safeAreaInset(edge: .top, spacing: 0) {
            // Provenance (AI generated, by whom): a pill under the app bar; nothing when the file declares nothing.
            if let provenance, ProvenanceText.badge(provenance) != nil {
                ProvenanceBadge(provenance: provenance) { info = .provenance }
                    .frame(maxWidth: .infinity)
                    .padding(.vertical, 4)
                    .environment(\.colorScheme, .dark)
            }
        }
        .safeAreaInset(edge: .bottom, spacing: 0) {
            KitActionBar(items: [
                KitAction(symbol: "rotate", label: tr("mob_img_rotate"), identifier: "image-rotate", enabled: !working) { run(action: "rotate") },
                KitAction(symbol: "flip", label: tr("mob_img_flip"), identifier: "image-flip", enabled: !working) { run(action: "flip") },
                KitAction(symbol: "adjust", label: tr("mob_img_adjust"), identifier: "image-adjust", enabled: !working) { adjusting = true },
                KitAction(symbol: "pencil.tip.crop.circle", label: tr("mob_img_markup"), identifier: "image-markup", enabled: !working && picture != nil) { marking = true },
                KitAction(symbol: "info", label: tr("mob_img_info"), identifier: "image-info") { info = .top },
            ])
            .environment(\.colorScheme, .dark)
        }
        .kitAppBar(file.stem, subtitle: EditorTitle.subtitle(file, model: model), titleValue: file.name, onNav: { model.requestClose(file) }) {
            IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo") { model.history(file, undo: true) }
                .disabled(!model.canUndo(file.id)).opacity(model.canUndo(file.id) ? 1 : 0.4)
            MoreMenu(file: file, extra: {
                Button { model.history(file, undo: false) } label: { Label(tr("editor_redo"), suite: "redo") }
                    .disabled(!model.canRedo(file.id)).accessibilityIdentifier("redo")
                Button { run(action: "rotate_left") } label: { Label(tr("image_rotate_left"), suite: "rotateLeft") }
                    .accessibilityIdentifier("image-rotate_left")
                Button { run(action: "flip_vertical") } label: { Label(tr("image_flip_vertical"), suite: "flip") }
                    .accessibilityIdentifier("image-flip_vertical")
            })
        }
        .sheet(isPresented: $adjusting) {
            ImageAdjustSheet { adjustment in
                adjusting = false
                if let adjustment { run(operations: [adjustment]) }
            }
            .kitSheet([.height(470)])
        }
        .sheet(item: $info) { start in
            ImageInfoSheet(file: model.files.first { $0.id == file.id } ?? file, provenance: provenance,
                           provenanceFirst: start == .provenance) { info = nil }
                .kitSheet([.medium, .large])
        }
        .fullScreenCover(isPresented: $marking) {
            if let picture {
                NavigationStack {
                    ImageMarkupScreen(picture: picture) { shapes in
                        marking = false
                        if let shapes, !shapes.isEmpty { annotate(shapes) }
                    }
                }
            }
        }
        // The stage is dark in both themes: the bar's title, status and buttons are drawn light over it.
        .toolbarColorScheme(.dark, for: .navigationBar)
        .toolbarBackground(.visible, for: .navigationBar)
        .task(id: preview) { picture = UIImage(data: preview) }
        // Read once per version of the file (again after an edit, Save As or reload).
        .task(id: file.bytes) {
            provenance = nil
            provenance = await ProvenanceText.read(file.bytes)
        }
    }

    /// ImgMarkup: the shapes drawn into the picture by the engine (`imageAnnotate`), as one step.
    private func annotate(_ shapes: [[String: Any]]) {
        let (format, own) = output, source = file
        guard let data = try? JSONSerialization.data(withJSONObject: shapes) else { return }
        let json = String(decoding: data, as: UTF8.self)
        working = true
        Task {
            defer { working = false }
            do {
                let bytes = try await Engine.run { try imageAnnotate(bytes: source.bytes, shapesJson: json, format: format) }
                try await model.replace(source, with: bytes, asPNG: !own && source.ext != "png")
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }

    /// The image's own format when the engine writes it and the file is edited in place, PNG otherwise.
    private var output: (format: String, own: Bool) {
        let own = saveFormats(kind: .image).contains(SaveAs.imageFormat(file.ext)) && file.url != nil
        return (own ? SaveAs.imageFormat(file.ext) : "png", own)
    }

    /// Rotate and flip: the same engine call as the iPad inspector (`imageOutput`).
    private func run(action: String) {
        let (format, own) = output, source = file
        working = true
        Task {
            defer { working = false }
            do {
                let bytes = try await Engine.run { try imageOutput(bytes: source.bytes, action: action, format: format) }
                try await model.replace(source, with: bytes, asPNG: !own && source.ext != "png")
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }

    /// Engine edits (`imageEdit`): adjustments and other operations, as one step.
    private func run(operations: [[String: Any]]) {
        let (format, own) = output, source = file
        guard let data = try? JSONSerialization.data(withJSONObject: operations) else { return }
        let json = String(decoding: data, as: UTF8.self)
        working = true
        Task {
            defer { working = false }
            do {
                let bytes = try await Engine.run { try imageEdit(bytes: source.bytes, operationsJson: json, format: format) }
                try await model.replace(source, with: bytes, asPNG: !own && source.ext != "png")
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }
}

/// ImgAdjust: brightness, contrast, saturation and warmth (−100…100), applied together as one engine edit.
private struct ImageAdjustSheet: View {
    let done: ([String: Any]?) -> Void
    @State private var brightness = 0.0
    @State private var contrast = 0.0
    @State private var saturation = 0.0
    @State private var warmth = 0.0

    var body: some View {
        KitSheet(title: tr("mob_img_adjust"), primary: tr("markup_apply"), primaryIdentifier: "adjust-apply",
                 primaryEnabled: brightness != 0 || contrast != 0 || saturation != 0 || warmth != 0,
                 closeIdentifier: "adjust-close", close: { done(nil) }, action: {
            done(["op": "adjust", "brightness": Int(brightness), "contrast": Int(contrast), "saturation": Int(saturation), "warmth": Int(warmth)])
        }) {
            slider("mob_img_brightness", $brightness, "adjust-brightness")
            slider("mob_img_contrast", $contrast, "adjust-contrast")
            slider("mob_img_saturation", $saturation, "adjust-saturation")
            slider("mob_img_warmth", $warmth, "adjust-warmth")
        }
    }

    private func slider(_ key: String, _ value: Binding<Double>, _ id: String) -> some View {
        KitSlider(title: tr(key), value: value, range: -100...100, format: { "\(Int($0))" }, identifier: id)
    }
}

/// ImgInfo: the picture's size and EXIF (date, camera, lens, software) and its location, which can be removed
/// (engine `imageStripLocation`: the GPS data is emptied in place, nothing else changes).
private struct ImageInfoSheet: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    let provenance: ImageProvenance?
    /// Opened from the provenance badge: the Provenance section comes first.
    var provenanceFirst = false
    let close: () -> Void
    @State private var metadata: ImageMetadata?
    @State private var failure: String?

    var body: some View {
        KitSheet(title: tr("mob_img_info"), closeIdentifier: "info-close", close: close) {
            if let failure { KitBanner(text: failure) }
            if provenanceFirst { ProvenanceSection(provenance: provenance) }
            if let m = metadata {
                VStack(spacing: 0) {
                    row("mob_img_size", "\(m.width) × \(m.height)", "info-size")
                    row("editor_size", ByteCountFormatter.string(fromByteCount: Int64(file.bytes.count), countStyle: .file), "info-bytes")
                    if !m.dateTaken.isEmpty { row("mob_img_date", m.dateTaken, "info-date") }
                    let camera = [m.cameraMake, m.cameraModel].filter { !$0.isEmpty }.joined(separator: " ")
                    if !camera.isEmpty { row("mob_img_camera", camera, "info-camera") }
                    if !m.lens.isEmpty { row("mob_img_lens", m.lens, "info-lens") }
                    if !m.software.isEmpty { row("mob_img_software", m.software, "info-software") }
                    if let lat = m.latitude, let lon = m.longitude {
                        row("mob_img_location", String(format: "%.5f, %.5f", lat, lon), "info-location")
                    } else {
                        row("mob_img_location", tr("mob_img_no_location"), "info-location")
                    }
                }
                if m.latitude != nil {
                    KitSheetRow(symbol: "map", title: tr("mob_img_remove_location"), subtitle: tr("mob_img_remove_location_sub"),
                                danger: true, identifier: "info-remove-location") { removeLocation() }
                    // The location is emptied in place: Content Credentials stay, but they cover these bytes.
                    if let provenance, provenance.signature != .none {
                        Text(tr("prov_location_note")).font(.footnote).foregroundStyle(Theme.sub)
                            .fixedSize(horizontal: false, vertical: true)
                            .accessibilityIdentifier("prov-location-note")
                    }
                }
            } else {
                ProgressView()
            }
            if !provenanceFirst { ProvenanceSection(provenance: provenance) }
        }
        .task(id: file.bytes) {
            let bytes = file.bytes
            do { metadata = try await Engine.run { try imageMetadata(bytes: bytes) } } catch { failure = error.engineMessage }
        }
    }

    private func row(_ key: String, _ value: String, _ id: String) -> some View {
        HStack {
            Text(tr(key)).foregroundStyle(Theme.sub)
            Spacer(minLength: 12)
            Text(value).multilineTextAlignment(.trailing)
        }
        .font(.subheadline)
        .frame(minHeight: 44)
        .accessibilityElement(children: .combine)
        .accessibilityIdentifier(id)
    }

    private func removeLocation() {
        let source = file
        Task {
            do {
                let bytes = try await Engine.run { try imageStripLocation(bytes: source.bytes) }
                if bytes != source.bytes { try await model.replace(source, with: bytes) }
            } catch { failure = error.engineMessage }
        }
    }
}

/// ImgMarkup (FlowPhoto): arrow, box, text and blur drawn over the picture with a finger, previewed here and written
/// into the image by the engine on Done. Coordinates are kept in the picture's pixels.
private struct ImageMarkupScreen: View {
    let picture: UIImage
    let done: ([[String: Any]]?) -> Void

    enum Tool: String, CaseIterable { case arrow, box, text, blur }
    struct Shape: Identifiable {
        let id = UUID()
        let tool: Tool
        var from: CGPoint
        var to: CGPoint
        var text = ""
    }

    @State private var tool: Tool = .arrow
    @State private var shapes: [Shape] = []
    @State private var drawing: Shape?
    @State private var typing: CGPoint?
    @State private var note = ""

    private var pixels: CGSize { CGSize(width: picture.size.width * picture.scale, height: picture.size.height * picture.scale) }

    var body: some View {
        VStack(spacing: 0) {
            GeometryReader { geometry in
                let fit = AVMakeRectFit(aspect: pixels, in: CGRect(origin: .zero, size: geometry.size).insetBy(dx: 8, dy: 8))
                let scale = fit.width / max(pixels.width, 1)
                ZStack(alignment: .topLeading) {
                    Color.clear
                    Image(uiImage: picture).resizable().frame(width: fit.width, height: fit.height).offset(x: fit.minX, y: fit.minY)
                        .accessibilityIdentifier("markup-canvas")
                    ForEach(shapes + (drawing.map { [$0] } ?? [])) { shape in
                        preview(shape, fit: fit, scale: scale)
                    }
                }
                .contentShape(Rectangle())
                .gesture(DragGesture(minimumDistance: 0).onChanged { value in
                    guard tool != .text else { return }
                    let a = toPixel(value.startLocation, fit: fit, scale: scale), b = toPixel(value.location, fit: fit, scale: scale)
                    drawing = Shape(tool: tool, from: a, to: b)
                }.onEnded { value in
                    let a = toPixel(value.startLocation, fit: fit, scale: scale), b = toPixel(value.location, fit: fit, scale: scale)
                    if tool == .text { note = ""; typing = a; return }
                    drawing = nil
                    if hypot(b.x - a.x, b.y - a.y) > 6 { shapes.append(Shape(tool: tool, from: a, to: b)) }
                })
            }
            .background(Color.black)
        }
        .background(Color.black.ignoresSafeArea())
        // The tools in the floating dock (icon and name), the chosen one tinted.
        .safeAreaInset(edge: .bottom, spacing: 0) {
            KitActionBar(items: Tool.allCases.map { item in
                KitAction(symbol: symbol(item), label: title(item), identifier: "markup-\(item.rawValue)", kind: tool == item ? .on : .normal) { tool = item }
            })
            .environment(\.colorScheme, .dark)
        }
        .toolbarColorScheme(.dark, for: .navigationBar)
        .toolbarBackground(.visible, for: .navigationBar)
        .kitAppBar(tr("mob_img_markup"), nav: .close, navIdentifier: "markup-close", trailingCount: 2, onNav: { done(nil) }) {
            IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "markup-undo") { _ = shapes.popLast() }
                .disabled(shapes.isEmpty).opacity(shapes.isEmpty ? 0.4 : 1)
            Button(tr("done")) { done(shapes.map(json)) }
                .fontWeight(.semibold).disabled(shapes.isEmpty)
                .accessibilityIdentifier("markup-done")
        }
        .alert(tr("mob_img_markup_text"), isPresented: Binding(get: { typing != nil }, set: { if !$0 { typing = nil } })) {
            TextField(tr("mob_img_markup_text"), text: $note).accessibilityIdentifier("markup-text-field")
            Button(tr("done")) {
                if let at = typing, !note.isEmpty { shapes.append(Shape(tool: .text, from: at, to: at, text: note)) }
                typing = nil
            }
            .accessibilityIdentifier("markup-text-done")
            Button(tr("cancel"), role: .cancel) { typing = nil }
        }
    }

    private func toPixel(_ point: CGPoint, fit: CGRect, scale: CGFloat) -> CGPoint {
        CGPoint(x: min(max((point.x - fit.minX) / scale, 0), pixels.width), y: min(max((point.y - fit.minY) / scale, 0), pixels.height))
    }

    private func toView(_ point: CGPoint, fit: CGRect, scale: CGFloat) -> CGPoint {
        CGPoint(x: fit.minX + point.x * scale, y: fit.minY + point.y * scale)
    }

    @ViewBuilder
    private func preview(_ shape: Shape, fit: CGRect, scale: CGFloat) -> some View {
        let a = toView(shape.from, fit: fit, scale: scale), b = toView(shape.to, fit: fit, scale: scale)
        let box = CGRect(x: min(a.x, b.x), y: min(a.y, b.y), width: abs(b.x - a.x), height: abs(b.y - a.y))
        switch shape.tool {
        case .arrow:
            Path { path in
                path.move(to: a); path.addLine(to: b)
                let angle = atan2(b.y - a.y, b.x - a.x)
                for turn in [CGFloat.pi * 0.85, -CGFloat.pi * 0.85] {
                    path.move(to: b)
                    path.addLine(to: CGPoint(x: b.x + 14 * cos(angle + turn), y: b.y + 14 * sin(angle + turn)))
                }
            }
            .stroke(Color.red, style: StrokeStyle(lineWidth: 3, lineCap: .round))
        case .box:
            Rectangle().stroke(Color.red, lineWidth: 3).frame(width: box.width, height: box.height).offset(x: box.minX, y: box.minY)
        case .blur:
            Rectangle().fill(.ultraThinMaterial).frame(width: box.width, height: box.height).offset(x: box.minX, y: box.minY)
        case .text:
            Text(shape.text).font(.system(size: max(12, 32 * scale))).foregroundStyle(Color.red).offset(x: a.x, y: a.y)
        }
    }

    private func json(_ shape: Shape) -> [String: Any] {
        let x = Int(min(shape.from.x, shape.to.x)), y = Int(min(shape.from.y, shape.to.y))
        let width = Int(abs(shape.to.x - shape.from.x)), height = Int(abs(shape.to.y - shape.from.y))
        let stroke = max(4, Int(pixels.width / 200))
        switch shape.tool {
        case .arrow:
            return ["kind": "arrow", "points": [shape.from.x, shape.from.y, shape.to.x, shape.to.y].map { Int($0) }, "color": "#E53935", "stroke": stroke]
        case .box:
            return ["kind": "box", "x": x, "y": y, "width": width, "height": height, "color": "#E53935", "stroke": stroke]
        case .blur:
            return ["kind": "blur", "x": x, "y": y, "width": width, "height": height, "radius": max(12, width / 12)]
        case .text:
            return ["kind": "text", "x": Int(shape.from.x), "y": Int(shape.from.y), "text": shape.text, "size": max(32, Int(pixels.width / 25)),
                    "color": "#E53935"]
        }
    }

    private func symbol(_ tool: Tool) -> String {
        switch tool {
        case .arrow: return "arrow.up.right"
        case .box: return "rectangle"
        case .text: return "textformat"
        case .blur: return "drop.halffull"
        }
    }

    private func title(_ tool: Tool) -> String {
        switch tool {
        case .arrow: return tr("mob_img_arrow")
        case .box: return tr("mob_img_box")
        case .text: return tr("mob_text")
        case .blur: return tr("mob_img_blur")
        }
    }
}
