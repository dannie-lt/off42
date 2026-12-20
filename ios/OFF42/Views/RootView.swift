import SwiftUI
import UniformTypeIdentifiers

/// The document browser with the open file's editor pushed on top of it, on iPhone and iPad alike (the editor itself
/// takes the Mac frame on iPad). The combined development build keeps a sidebar of its six sections.
struct RootView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var systemWidth
    @AppStorage("appearance") private var appearance = "system"

    var body: some View {
        @Bindable var model = model
        Group {
            if UserDefaults.standard.bool(forKey: "OFF42KitPreview") {
                KitPreview(app: KitApp.of(product: model.productName, section: model.section))
            } else {
                columns
                    .environment(\.horizontalSizeClass, model.widthOverride ?? systemWidth)
            }
        }
        .preferredColorScheme(appearance == "light" ? .light : (appearance == "dark" ? .dark : nil))
        .overlay(alignment: .top) {
            if model.busy > 0 {
                ProgressView()
                    .padding(10)
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                    .padding(.top, 4)
                    .accessibilityIdentifier("busy")
            }
        }
        .overlay(alignment: .bottom) { NoticeView() }
        .fullScreenCover(item: $model.video) { VideoScreen(open: $0).environment(model) }
        .fileExporter(
            isPresented: Binding(get: { model.pendingExport != nil }, set: { if !$0 { model.pendingExport = nil } }),
            document: model.pendingExport.map { ExportDocument(bytes: $0.bytes) },
            contentType: Files.contentType(ext: model.pendingExport?.ext ?? ""),
            defaultFilename: model.pendingExport?.name
        ) { result in
            let name = model.pendingExport?.name ?? ""
            model.pendingExport = nil
            model.exportFinished(result, name: name)
        }
        .fileImporter(
            isPresented: Binding(get: { model.importing != nil }, set: { if !$0 { model.importing = nil } }),
            allowedContentTypes: Files.pickerTypes(model.importing?.fileKind ?? .document)
        ) { result in
            model.importing = nil
            switch result {
            case let .success(url): Task { await model.open(url: url) }
            case let .failure(error): model.notify(error.localizedDescription, error: true)
            }
        }
        .alert(
            tr("convert_title", model.question?.format.uppercased() ?? ""),
            isPresented: Binding(get: { model.question != nil }, set: { if !$0 { model.question = nil } }),
            presenting: model.question
        ) { question in
            Button(tr("convert")) { Task { await model.answer(question, convert: true) } }
                .accessibilityIdentifier("convert-anyway")
            Button(tr("cancel"), role: .cancel) { Task { await model.answer(question, convert: false) } }
        } message: { question in
            Text(tr("doc_convert_anyway", question.message, question.format.uppercased()))
        }
        .alert(tr("mob_replace_title", model.saveConflict?.name ?? ""),
               isPresented: Binding(get: { model.saveConflict != nil }, set: { if !$0 { model.saveConflict = nil } }),
               presenting: model.saveConflict) { conflict in
            Button(tr("mob_replace"), role: .destructive) { Task { await model.resolve(conflict, replace: true) } }
                .accessibilityIdentifier("save-replace")
            Button(tr("mob_keep_both")) { Task { await model.resolve(conflict, replace: false) } }
                .accessibilityIdentifier("save-keep-both")
            Button(tr("cancel"), role: .cancel) {}
        } message: { _ in Text(tr("mob_replace_message")) }
        .alert(tr("close_file"), isPresented: Binding(get: { model.closing != nil }, set: { if !$0 { model.closing = nil } }), presenting: model.closing) { file in
            Button(tr("discard_button"), role: .destructive) { model.close(file) }
            // Cancel goes back into the file.
            Button(tr("cancel"), role: .cancel) { if model.files.contains(where: { $0.id == file.id }) { model.path = [file.id] } }
        } message: { file in Text(tr("discard_edits_here", file.name)) }
        // Swiping back from the editor closes the file like its back button (saved first, or asked).
        .onChange(of: model.path) { old, new in
            for id in old where !new.contains(id) {
                if let file = model.files.first(where: { $0.id == id }) { model.requestClose(file) }
            }
        }
    }

    @ViewBuilder
    private var columns: some View {
        @Bindable var model = model
        if model.sections.count == 1, let section = model.sections.first, section.isSuiteApp {
            // EML42, COM42, CAL42, NOT42: each app owns its navigation (split view on iPad, stack on iPhone).
            suiteRoot(section)
        } else if model.sections.count == 1, let section = model.sections.first {
            NavigationStack(path: $model.path) {
                sectionRoot(section)
                    .navigationDestination(for: Int.self) { EditorScreen(id: $0) }
            }
        } else {
            NavigationSplitView(columnVisibility: $model.columnVisibility) {
                Sidebar()
            } detail: {
                NavigationStack(path: $model.path) {
                    sectionRoot(model.section ?? .documents)
                        .id(model.section)
                        .navigationDestination(for: Int.self) { EditorScreen(id: $0) }
                }
            }
        }
    }

    /// The four communication and productivity apps, in their own accents. Each is compiled only into the apps that
    /// show it (project.yml: SUITE_MAIL, SUITE_COM, SUITE_CAL, SUITE_NOTES); the seven editors contain none of them,
    /// so they carry no mail, call, calendar-subscription or sign-in networking code.
    @ViewBuilder
    private func suiteRoot(_ section: AppSection) -> some View {
        KitScope(app: KitApp.of(product: model.productName, section: section)) {
            switch section {
            #if SUITE_MAIL
            case .mail: EmlRoot()
            #endif
            #if SUITE_COM
            case .com: ComRoot()
            #endif
            #if SUITE_CAL
            case .calendar: CalRoot()
            #endif
            #if SUITE_NOTES
            case .notes: NotRoot()
            #endif
            default: EmptyView()
            }
        }
    }

    @ViewBuilder
    private func sectionRoot(_ section: AppSection) -> some View {
        switch section {
        case .mail, .com, .calendar, .notes: suiteRoot(section)
        default:
            if section.fileKind != nil {
                // TabHome: the same files screen at both widths; at regular width its places are a docked sidebar.
                KitScope(app: KitApp.of(product: model.productName, section: section)) { PhoneHome(section: section) }
            } else { ToolListView(section: section) }
        }
    }
}

/// The one place the layout is chosen by the window's width, not the device (owner decision 2026-12-08): compact width
/// (iPhone, iPad Slide Over and narrow Split View) shows the phone screens; regular width shows the Mac-style frame.
/// Open files live in AppModel, so a live resize swaps the screens without losing the document.
struct WidthSwitch<Compact: View, Regular: View>: View {
    @Environment(\.horizontalSizeClass) private var sizeClass
    @ViewBuilder var compact: () -> Compact
    @ViewBuilder var regular: () -> Regular

    var body: some View {
        if sizeClass == .regular { regular() } else { compact() }
    }
}

/// Sets the kit's app accent for the phone screens inside it (one accent family per app).
struct KitScope<Content: View>: View {
    let app: KitApp
    @ViewBuilder var content: () -> Content

    var body: some View {
        Theme.app = app
        return content().tint(Theme.accent)
    }
}

/// The open file's editor, in its app's colour.
private struct EditorScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var width
    let id: Int

    var body: some View {
        if let file = model.files.first(where: { $0.id == id }) {
            if Self.hasWideFrame(file) {
                // TabDoc / TabXls / TabPpt: the same screen object at both widths (it draws the wide frame at regular
                // width), so its controller, selection and unsaved edits survive a live width change.
                // KitScope tints with the product's accent (SCN42 teal, not the PDF section's red).
                KitScope(app: KitApp.of(product: model.productName, section: AppSection.of(file.kind))) { PhoneEditor(file: file).id(file.id) }
                    .overlay(alignment: .top) { WidthToggle().padding(.top, 10) }
                    // Applied again here: a pushed screen's hosting controller takes the width from UIKit traits.
                    .environment(\.horizontalSizeClass, model.widthOverride ?? width)
            } else {
                // Both widths in the product's accent (the regular frame too: SCN42 on iPad is teal, not PDF red).
                KitScope(app: KitApp.of(product: model.productName, section: AppSection.of(file.kind))) {
                    WidthSwitch {
                        PhoneEditor(file: file).id(file.id)
                    } regular: {
                        FileDetailView(file: file).id(file.id)
                    }
                }
            }
        }
    }

    /// Word processing documents, workbooks and decks have a wide frame of their own.
    static func hasWideFrame(_ file: OpenedFile) -> Bool {
        switch file.content {
        case .document?, .spreadsheet?, .presentation?: return true
        default: return false
        }
    }
}

private struct Sidebar: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        let selection = Binding<AppSection?>(get: { model.section }, set: { section in
            model.path = []
            model.section = section
        })
        List(selection: selection) {
            Section {
                ForEach(model.sections) { section in
                    NavigationLink(value: section) {
                        Label {
                            HStack {
                                Text(section.title)
                                Spacer()
                                let count = model.files(of: section).count
                                if count > 0 {
                                    Text(count, format: .number).foregroundStyle(.secondary)
                                }
                            }
                        } icon: {
                            ProductIcon(section)
                        }
                    }
                    .accessibilityIdentifier("section-\(section.rawValue)")
                }
            } footer: {
                Text(tr("privacy_note").replacingOccurrences(of: "OFF42", with: model.productName))
            }
            DisclosureGroup(tr("about_off42")) {
                Text(tr("developer_credit"))
                Link("info@dnn.cc", destination: URL(string: "mailto:info@dnn.cc")!)
            }
        }
        .listStyle(.insetGrouped)
        .navigationTitle(model.productName)
    }
}

/// LBL42: barcode, label sheet and product mark tools under the app's code and caption.
private struct ToolListView: View {
    @Environment(AppModel.self) private var model
    let section: AppSection

    var body: some View {
        List {
            Section {
                HStack(spacing: 12) {
                    ProductIcon(section, size: 44)
                    VStack(alignment: .leading, spacing: 0) {
                        Text(section.code(edition: model.productName)).font(.subheadline.weight(.semibold)).foregroundStyle(.secondary)
                        Text(section.caption(edition: model.productName)).font(.largeTitle.weight(.bold))
                    }
                    .accessibilityElement(children: .combine)
                    .accessibilityAddTraits(.isHeader)
                    .accessibilityIdentifier("browser-title")
                }
                .listRowBackground(Color.clear)
                .listRowInsets(EdgeInsets(top: 8, leading: 4, bottom: 4, trailing: 4))
            }
            Section {
                ForEach(section.tools) { tool in
                    Button { model.selectedTool[section] = tool } label: {
                        Label {
                            Text(tool.title).foregroundStyle(.primary)
                        } icon: {
                            ToolIcon(symbol: tool.symbol, color: section.accent)
                        }
                        .frame(minHeight: 44)
                    }
                    .accessibilityIdentifier("tool-\(tool.rawValue)")
                }
            } footer: {
                if section == .labels { Text(tr("marks_hint")) }
            }
        }
        .listStyle(.insetGrouped)
        .toolbar(model.sections.count == 1 ? .hidden : .visible, for: .navigationBar)
        .navigationDestination(item: Binding(get: { model.selectedTool[section] }, set: { model.selectedTool[section] = $0 })) { tool in
            ToolView(tool: tool).tint(section.accent)
        }
    }
}

private struct ToolView: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    let tool: Tool

    var body: some View {
        switch tool {
        case .codes: CodesView()
        // LBL42 on a phone: the v3 label screens (LblEdit, LblData, LblBarcode, LblSheet, LblPrint, LblPrinters).
        case .labelSheet:
            if sizeClass == .compact { LabelPhoneScreen(draft: model.labelSheet) } else { LabelSheetView(draft: model.labelSheet) }
        case .marks: MarksView()
        }
    }
}

/// Saved files and errors, shown briefly at the bottom and announced to VoiceOver.
private struct NoticeView: View {
    @Environment(AppModel.self) private var model

    var body: some View {
        Group {
            if let notice = model.notice {
                Label(notice.text, suite: notice.isError ? "exclamationmark.triangle.fill" : "checkmark.circle.fill")
                    .font(.callout)
                    .padding(.horizontal, 16)
                    .padding(.vertical, 10)
                    // A toast card (Apple system: material, radius 14), as KitToast.
                    .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                    .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
                    .shadow(color: .black.opacity(0.16), radius: 12, y: 4)
                    .foregroundStyle(notice.isError ? Theme.danger : Theme.text)
                    // Above the floating tool dock of the editors (dock 64 + its margins), not over its tools.
                    .padding(.bottom, Theme.actionBar + 20)
                    .padding(.horizontal, 16)
                    .accessibilityIdentifier("notice")
                    .transition(.move(edge: .bottom).combined(with: .opacity))
                    .task(id: notice.id) {
                        UIAccessibility.post(notification: .announcement, argument: notice.text)
                        try? await Task.sleep(for: .seconds(notice.isError ? 6 : 3))
                        if model.notice?.id == notice.id { model.notice = nil }
                    }
                    .onTapGesture { model.notice = nil }
            }
        }
        .animation(.default, value: model.notice)
    }
}

/// Test hook (OFF42_UITEST_WIDTH_TOGGLE): shows the width class the screens see (its accessibility value) and flips it
/// at run time, as a window resize would (Split View is not scriptable). UI tests drive the switch through
/// OFF42_UITEST_WIDTH_FILE instead, because touches over the editor's UIKit text view do not reach this button.
private struct WidthToggle: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var width

    var body: some View {
        if model.showsWidthToggle {
            Button { model.widthOverride = width == .regular ? .compact : .regular } label: {
                Text(verbatim: "W").font(.system(size: 11)).frame(width: 44, height: 44).contentShape(Rectangle())
            }
            .buttonStyle(.plain).opacity(0.05)
            .accessibilityIdentifier("debug-width-toggle")
            .accessibilityValue(width == .regular ? "regular" : "compact")
        }
    }
}
