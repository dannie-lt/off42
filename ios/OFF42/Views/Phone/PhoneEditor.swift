import PDFKit
import UniformTypeIdentifiers
import SwiftUI

/// The open file on a phone (compact width): each app's phone screen in the native navigation bar.
struct PhoneEditor: View {
    @Environment(AppModel.self) private var model
    @Environment(\.scenePhase) private var scenePhase
    let file: OpenedFile

    var body: some View {
        Group {
            switch file.content {
            case let .document(html, _)?: DocScreen(file: file, html: html, editor: model.editor(for: file.id, make: DocEditor()))
            case let .spreadsheet(workbook)?: SheetScreen(file: file, workbook: workbook, controller: model.editor(for: file.id, make: SheetController()))
            case .markup?, .text?: TextScreen(file: file)
            case let .pdf(info)?: PdfScreen(file: file, info: info)
            case let .image(preview)?: ImageScreen(file: file, preview: preview)
            case .presentation?: PptScreen(file: file, deck: model.editor(for: file.id, make: PptController()))
            default: FileDetailView(file: file)
            }
        }
        .onChange(of: scenePhase) { _, phase in
            if phase != .active { Task { await model.saveAll() } }
        }
    }
}

/// The file name (without extension) and its save state, in the navigation bar.
struct EditorTitle: View {
    /// The app bar's subtitle: the save state while there is one ("Edited", "Saved"), else "Word · 248 KB".
    static func subtitle(_ file: OpenedFile, model: AppModel) -> String {
        let status = model.statusLine(file, short: true)
        if !status.isEmpty { return status }
        return [HomeType.of(file.ext).title, ByteCountFormatter.string(fromByteCount: Int64(file.bytes.count), countStyle: .file)].joined(separator: " · ")
    }

    @Environment(AppModel.self) private var model
    let file: OpenedFile

    var body: some View {
        VStack(spacing: 0) {
            Text(file.stem).font(.headline).lineLimit(1).truncationMode(.middle)
            let status = model.statusLine(file, short: true)
            if !status.isEmpty {
                Text(status).font(.caption2).foregroundStyle(.secondary).lineLimit(1).accessibilityIdentifier("file-status")
            }
        }
        .accessibilityElement(children: .combine)
        .accessibilityValue(file.name)
        .accessibilityIdentifier("editor-title")
    }
}

/// "More" of every phone editor (a native menu): Save when the file cannot be saved in place, Save As… (the one
/// Save As sheet of the kit; Save As converts, there is no Export), View: Pages (DOC42), Print (the printed layout
/// through the system print dialog), Share, then the editor's own items.
struct MoreMenu<Extra: View>: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    var pages: Binding<Bool>? = nil
    var sheet: Int? = nil
    /// Writes pending edits into the file first.
    var flush: () async -> Bool = { true }
    @ViewBuilder var extra: () -> Extra
    @State private var savingAs = false
    @State private var sending = false

    var body: some View {
        KitMore(identifier: "save-menu") {
            if !FileStore.savesInPlace(file) || file.url == nil {
                Button {
                    if file.kind == .document && !SaveAs.savesInOwnFormat(file.ext) { Task { if await flush() { savingAs = true } } }
                    else { Task { guard await flush() else { return }; await model.saveAs(current, to: file.ext) } }
                } label: { Label(tr("text_save"), suite: "download") }
                .accessibilityIdentifier("doc-save")
            }
            Button { Task { guard await flush() else { return }; savingAs = true } } label: { Label(tr("save_as_dialog"), suite: "download") }
                .accessibilityIdentifier("save-as")
            if let pages {
                Toggle(isOn: pages) { Label(tr("mob_view_pages"), suite: "pages") }
                    .accessibilityIdentifier("view-pages")
            }
            Button { Task { guard await flush() else { return }; await Printing.print(current, sheet: sheet, model: model) } } label: {
                Label(tr("mob_print"), suite: "print")
            }
            .accessibilityIdentifier("print")
            Button { Task { guard await flush(), model.synchronizedFile(current) != nil else { return }; sending = true } } label: { Label(tr("share"), suite: "share") }
                .accessibilityIdentifier("share")
            extra()
        }
        .sheet(isPresented: $savingAs) {
            PhoneSaveAs(file: current, sheet: sheet) { savingAs = false }
        }
        .sheet(isPresented: $sending) {
            SendSheet(file: current, sheet: sheet) { sending = false }
        }
    }

    private var current: OpenedFile { model.files.first { $0.id == file.id } ?? file }
}

extension MoreMenu where Extra == EmptyView {
    init(file: OpenedFile, pages: Binding<Bool>? = nil, sheet: Int? = nil, flush: @escaping () async -> Bool = { true }) {
        self.init(file: file, pages: pages, sheet: sheet, flush: flush, extra: { EmptyView() })
    }
}

/// The kit's Save As sheet for an open file: name, the formats it can be written in as chips (what a format drops is
/// said under them), the folder (the last one used; a tap opens the system folder picker) and Save, which writes there.
struct PhoneSaveAs: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    var sheet: Int? = nil
    /// The format chip chosen at first (XlsCsv's "Save as XLSX"); the first format otherwise.
    var initialFormat: String? = nil
    let close: () -> Void
    @State private var pickingFolder = false
    /// PDF of a workbook: the sheet on screen, or every sheet.
    @State private var allSheets = false
    @State private var pdfOptions = PdfSaveOptions()

    private var sheetCount: Int { if case let .spreadsheet(workbook)? = file.content { return workbook.sheets.count } else { return 0 } }

    var body: some View {
        KitSaveAsSheet(name: file.stem, formats: formats.map { KitFormat(ext: $0, title: SaveAs.formatLabel($0)) },
                       format: initialFormat.flatMap { formats.contains($0) ? $0 : nil } ?? formats.first ?? file.ext,
                       folder: GrantedFolders.title(model.places.saveFolder), pickFolder: { pickingFolder = true }, close: close, save: { name, ext in
            close()
            let folder = model.places.saveFolder
            let target = ext == "pdf" && allSheets ? nil : sheet
            let options = file.kind == .pdf ? pdfOptions : PdfSaveOptions()
            Task { await model.saveAs(file, to: ext, sheet: target, name: name, into: folder, pdf: options) }
        }) { ext in
            if file.kind == .pdf && ext == "pdf" {
                PdfSaveOptionsView(options: $pdfOptions)
            }
            if file.kind == .spreadsheet && ext == "pdf" && sheetCount > 1 {
                KitSwitch(title: tr("sheet_pdf_all"), isOn: $allSheets, identifier: "save-pdf-all")
            }
            if file.kind == .document, let key = SaveAs.lossKey(from: file.ext, to: ext) {
                Text(tr(key, file.name)).font(.system(size: 13)).foregroundStyle(Theme.sub).accessibilityIdentifier("save-loss")
            }
        }
        .kitSheet([.large])
        .fileImporter(isPresented: $pickingFolder, allowedContentTypes: [.folder]) { result in
            if case let .success(url) = result { model.places.useForSaving(url) }
        }
    }

    private var formats: [String] {
        switch file.kind {
        case .document: return SaveAs.formats(ext: file.ext, writable: saveFormats(kind: .document))
        case .spreadsheet:
            if case let .spreadsheet(workbook)? = file.content, workbook.readOnly { return ["pdf"] }
            return PdfOutput.officeFormats(saveFormats(kind: .spreadsheet))
        case .presentation: return PdfOutput.officeFormats(saveFormats(kind: .presentation))
        case .image: return saveFormats(kind: .image)
        case .pdf: return ["pdf"]
        }
    }
}

/// Print: the file's printed layout (the same pages as Save As PDF) in the system print dialog.
@MainActor
enum Printing {
    static func pdf(_ file: OpenedFile, sheet: Int?) async throws -> Data {
        let job = file.kind == .document ? PdfOutput.job(file) : nil
        return try await Engine.run {
            switch file.kind {
            case .document: return try PdfOutput.render(job!)
            case .spreadsheet: return try spreadsheetPdf(bytes: file.bytes, from: file.ext, options: PdfOutput.spreadsheetOptions(sheet: sheet))
            case .presentation: return try presentationPdf(bytes: file.bytes, from: file.ext, options: "")
            case .pdf: return file.bytes
            case .image:
                guard let image = UIImage(data: file.bytes) else { throw CocoaError(.fileReadCorruptFile) }
                return UIGraphicsPDFRenderer(bounds: CGRect(origin: .zero, size: image.size)).pdfData { context in
                    context.beginPage()
                    image.draw(at: .zero)
                }
            }
        }
    }

    static func print(_ file: OpenedFile, sheet: Int?, model: AppModel) async {
        do {
            let data = try await pdf(file, sheet: sheet)
            let controller = UIPrintInteractionController.shared
            let info = UIPrintInfo.printInfo()
            info.jobName = file.stem
            info.outputType = file.kind == .image ? .photo : .general
            controller.printInfo = info
            controller.printingItem = data
            controller.present(animated: true)
        } catch {
            model.notify(error.engineMessage, error: true)
        }
    }
}

/// ShareOut: one "Send" sheet — the file as it is or as PDF, optionally compressed to ZIP, then the system share
/// sheet for the target (Mail, Messages, AirDrop, Files…). Removing hidden data is shown off with its reason.
struct SendSheet: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    var sheet: Int? = nil
    let close: () -> Void
    @State private var format = ""
    @State private var zip = false
    @State private var sharing: [URL] = []
    @State private var preparing = false

    var body: some View {
        KitSheet(title: tr("mob_send"), primary: tr("mob_send"), primaryIdentifier: "send-confirm", primaryEnabled: !preparing,
                 closeIdentifier: "send-close", close: close, action: { Task { await prepare() } }) {
            KitLabel(text: tr("mob_format_label"))
            KitChoices(items: formats.map { ($0, SaveAs.formatLabel($0)) }, selection: $format, identifier: "send")
            KitSwitch(title: tr("mob_compress_zip"), isOn: $zip, identifier: "send-zip")
            KitSwitch(title: tr("mob_remove_hidden"), subtitle: tr("mob_remove_hidden_na"), isOn: .constant(false), identifier: "send-clean")
                .disabled(true)
        }
        .kitSheet([.height(460), .large])
        .onAppear { if format.isEmpty { format = file.ext } }
        .sheet(isPresented: Binding(get: { !sharing.isEmpty }, set: { if !$0 { sharing = []; close() } })) {
            ActivitySheet(items: sharing).ignoresSafeArea()
        }
    }

    private var formats: [String] { file.ext == "pdf" ? ["pdf"] : [file.ext, "pdf"] }

    /// Writes the chosen bytes to a temporary folder (zipped when asked) and opens the share sheet with that file.
    private func prepare() async {
        preparing = true
        defer { preparing = false }
        do {
            let bytes = format == file.ext ? file.bytes : try await Printing.pdf(file, sheet: sheet)
            let folder = FileManager.default.temporaryDirectory.appendingPathComponent("send-\(UUID().uuidString)", isDirectory: true)
            try FileManager.default.createDirectory(at: folder, withIntermediateDirectories: true)
            let url = folder.appendingPathComponent(Files.safeName("\(file.stem).\(format)"))
            try bytes.write(to: url, options: .atomic)
            sharing = [zip ? try FileOps.zip([url], into: folder) : url]
        } catch {
            model.notify(error.localizedDescription, error: true)
        }
    }
}
