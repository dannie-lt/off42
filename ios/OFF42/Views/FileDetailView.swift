import PDFKit
import SwiftUI
import WebKit


// MARK: - Images

/// The picture with its rotate and flip commands along the bottom (iPhone) or in the inspector (iPad). Each command
/// is one Undo step; the image is saved in place in its own format when the engine writes it, otherwise as a PNG copy.
struct RasterImageView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    @Environment(EditorState.self) private var state
    let file: OpenedFile
    let preview: Data
    @State private var picture: UIImage?
    @State private var provenance: ImageProvenance?

    var body: some View {
        VStack(spacing: 0) {
            ZStack {
                Color(.systemGray6)
                if let picture {
                    Image(uiImage: picture).resizable().scaledToFit()
                        .accessibilityLabel(file.name)
                        .accessibilityIdentifier("image-preview")
                        .padding(8)
                } else { ProgressView() }
            }
            .frame(maxWidth: .infinity, maxHeight: .infinity)
            if sizeClass == .regular {
                EditorStatusBar(text: picture.map { "\(Int($0.size.width * $0.scale)) × \(Int($0.size.height * $0.scale)) · " + SaveAs.formatName(file.ext) } ?? "") {
                    // Provenance in the status bar; it opens the inspector, whose Provenance section has the details.
                    if let provenance { ProvenanceBadge(provenance: provenance) { state.inspector = true } }
                }
            } else {
                ImageCommands(file: file).padding(.vertical, 6).background(.bar).overlay(alignment: .top) { Divider() }
            }
        }
        .task(id: preview) { picture = UIImage(data: preview) }
        .task(id: file.bytes) { provenance = await ProvenanceText.read(file.bytes) }
    }
}

/// Rotate left/right and flip, 44 pt each.
struct ImageCommands: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    @State private var working = false

    var body: some View {
        HStack(spacing: 0) {
            command("image_rotate_left", "rotateLeft", "rotate_left")
            command("image_rotate", "rotate", "rotate")
            command("image_flip", "flip", "flip")
            command("image_flip_vertical", "flip", "flip_vertical", turned: true)
        }
        // In the iPad inspector List, automatic buttons share the row's tap action.
        // Give each transform its own hit target so only the chosen edit runs.
        .buttonStyle(.borderless)
        .disabled(working)
    }

    private func command(_ key: String, _ symbol: String, _ action: String, turned: Bool = false) -> some View {
        Button { transform(action) } label: {
            // Flip vertically is the flip icon turned a quarter: the suite set draws only the horizontal one.
            Image(suite: symbol).rotationEffect(.degrees(turned ? 90 : 0))
                .frame(maxWidth: .infinity, minHeight: 44).contentShape(Rectangle())
        }
        .accessibilityLabel(tr(key))
        .accessibilityIdentifier("image-\(action)")
    }

    private func transform(_ action: String) {
        working = true
        Task {
            defer { working = false }
            // Kept in its own format when the engine writes it (edited in place), a PNG copy otherwise.
            let own = saveFormats(kind: .image).contains(SaveAs.imageFormat(file.ext)) && file.url != nil
            let format = own ? SaveAs.imageFormat(file.ext) : "png"
            do {
                let bytes = try await Engine.run { try imageOutput(bytes: file.bytes, action: action, format: format) }
                try await model.replace(file, with: bytes, asPNG: !own && file.ext != "png")
            } catch { model.notify(error.engineMessage, error: true) }
        }
    }
}

/// iPad inspector of an image: its commands and size.
struct ImageInspector: View {
    let file: OpenedFile
    @State private var provenance: ImageProvenance?

    var body: some View {
        List {
            Section { ImageCommands(file: file) }
            Section {
                LabeledContent(tr("save_format"), value: SaveAs.formatName(file.ext))
                LabeledContent(tr("editor_size"), value: ByteCountFormatter.string(fromByteCount: Int64(file.bytes.count), countStyle: .file))
            }
            Section { ProvenanceSection(provenance: provenance) }
        }
        .listStyle(.insetGrouped)
        .task(id: file.bytes) { provenance = await ProvenanceText.read(file.bytes) }
    }
}

// MARK: - Documents

/// The document in the Pages view (the engine's paginated layout, page by page on a grey canvas) or the Continuous
/// view (the engine's HTML, text to the screen width), with the format, the document's statistics and the view
/// buttons in the status bar.
struct DocumentView: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    let file: OpenedFile
    let html: String
    let info: DocumentInfo
    @AppStorage("view-paged") private var remembered = ""
    @State private var mode: DocumentViewMode?

    /// Word, OpenDocument and RTF files the engine writes are typed into on the page (Continuous view).
    private var editable: Bool {
        ["docx", "odt", "rtf"].contains(file.ext.lowercased())
            && (FileStore.savesInPlace(file) || (file.url == nil && SaveAs.savesInOwnFormat(file.ext)))
    }

    var body: some View {
        let views = DocumentViewMode.views(ext: file.ext)
        // On a phone an editable document opens where it can be typed into, unless another view was chosen.
        let initial = remembered.isEmpty && sizeClass == .compact && editable && views.contains(.continuous)
            ? .continuous : DocumentViewMode.initial(ext: file.ext, remembered: remembered)
        let current = mode ?? initial
        Group {
            if current == .pages {
                DocumentPagesView(file: file, html: html)
            } else if editable {
                PageEditor(file: file, html: html)
            } else {
                WebPage(html: DocumentPage.html(html, mode: current), label: tr("doc_preview"))
            }
        }
        .background(Color(.systemGray5))
        .safeAreaInset(edge: .bottom, spacing: 0) {
            DocumentStatusBar(status: SaveAs.formatName(file.ext) + " · "
                                + tr("doc_stats", String(info.words), String(info.characters), String(info.paragraphs)),
                              statusIdentifier: "doc-stats", views: views, current: current) { view in
                mode = view
                remembered = view.rawValue
            }
        }
    }
}

/// The Pages view: the engine's paginated layout (the same pages as the desktop and Save As PDF) shown by PDFKit as
/// separate sheets on a grey canvas, scrolled and zoomed with the usual gestures. The view is read-only, like the Word
/// preview it replaces; Edit opens the document editor, and the pages are laid out again shortly after the document
/// changes. When the engine cannot lay the document out, the page-wide HTML sheet is shown instead.
struct DocumentPagesView: View {
    let file: OpenedFile
    let html: String
    @State private var pdf: Data?
    @State private var failed = false

    /// How long the view waits after a change before laying the document out again.
    static let relayoutDelay: Duration = .milliseconds(400)

    var body: some View {
        Group {
            if let pdf {
                PagedDocument(data: pdf, label: tr("doc_preview"))
            } else if failed {
                WebPage(html: DocumentPage.html(html, mode: .pages), label: tr("doc_preview"))
            } else {
                ProgressView().frame(maxWidth: .infinity, maxHeight: .infinity)
            }
        }
        .task(id: file.bytes) {
            // Debounced: the first layout starts at once, later ones after the changes have settled.
            if pdf != nil {
                try? await Task.sleep(for: Self.relayoutDelay)
                if Task.isCancelled { return }
            }
            let job = PdfOutput.job(file)
            do {
                let laidOut = try await Engine.run { try PdfOutput.render(job) }
                if Task.isCancelled { return }
                pdf = laidOut
                failed = false
            } catch {
                if !Task.isCancelled { failed = pdf == nil }
            }
        }
    }
}

/// PDFKit showing laid-out pages as separate sheets (page breaks, shadows) on a grey canvas, fitted to the width.
/// Its accessibility value is the page count. A new layout keeps the page being read.
struct PagedDocument: UIViewRepresentable {
    let data: Data
    let label: String

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> PDFView {
        let view = PDFView()
        view.displayMode = .singlePageContinuous
        view.displayDirection = .vertical
        view.displaysPageBreaks = true
        view.pageBreakMargins = UIEdgeInsets(top: 10, left: 12, bottom: 10, right: 12)
        view.pageShadowsEnabled = true
        view.autoScales = true
        view.backgroundColor = .systemGray5
        view.accessibilityIdentifier = "doc-pages"
        view.accessibilityLabel = label
        return view
    }

    func updateUIView(_ view: PDFView, context: Context) {
        guard context.coordinator.loaded != data, let document = PDFDocument(data: data) else { return }
        let index = view.currentPage.flatMap { view.document?.index(for: $0) } ?? 0
        context.coordinator.loaded = data
        view.document = document
        if index > 0, let page = document.page(at: min(index, document.pageCount - 1)) { view.go(to: page) }
        view.accessibilityValue = String(document.pageCount)
    }

    final class Coordinator {
        var loaded: Data?
    }
}

/// A WKWebView that runs no script and loads nothing: JavaScript off, a non-persistent data store, every
/// navigation other than the initial HTML cancelled, and the page's Content-Security-Policy (DocumentPage) blocking
/// network, frames and scripts.
struct WebPage: UIViewRepresentable {
    let html: String
    let label: String

    func makeCoordinator() -> Coordinator { Coordinator() }

    func makeUIView(context: Context) -> WKWebView {
        let configuration = WKWebViewConfiguration()
        configuration.defaultWebpagePreferences.allowsContentJavaScript = false
        configuration.websiteDataStore = .nonPersistent()
        configuration.dataDetectorTypes = []
        let view = WKWebView(frame: .zero, configuration: configuration)
        view.isOpaque = false
        view.backgroundColor = .clear
        view.scrollView.backgroundColor = .clear
        view.navigationDelegate = context.coordinator
        view.accessibilityIdentifier = "doc-preview"
        view.accessibilityHint = label
        return view
    }

    func updateUIView(_ view: WKWebView, context: Context) {
        guard context.coordinator.loaded != html else { return }
        context.coordinator.loaded = html
        view.loadHTMLString(html, baseURL: nil)
    }

    final class Coordinator: NSObject, WKNavigationDelegate {
        var loaded: String?

        func webViewWebContentProcessDidTerminate(_ webView: WKWebView) {
            if let loaded { webView.loadHTMLString(loaded, baseURL: nil) }
        }

        func webView(_ webView: WKWebView, decidePolicyFor action: WKNavigationAction,
                     decisionHandler: @escaping (WKNavigationActionPolicy) -> Void) {
            let scheme = action.request.url?.scheme ?? "about"
            decisionHandler(action.navigationType == .other && scheme == "about" ? .allow : .cancel)
        }
    }
}

