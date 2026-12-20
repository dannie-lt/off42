import QuickLookThumbnailing
import SwiftUI
import UniformTypeIdentifiers

/// The start screen of every editor (approved 2026-12-08, canvas page 12): the app's icon with its code and caption
/// ("DOC42 · Documents"), search by name and text, Recent | iCloud Drive | On iPhone, one flat list with pinned files
/// first (a red pin by the date), and at the bottom New (creates a file at once, edited in place) with From
/// Template… beside it. Open… lives in the ⋯ menu; iCloud Drive also offers the system browser.
struct DocumentBrowser: View {
    @Environment(AppModel.self) private var model
    let section: AppSection
    @State private var query = ""
    @State private var scope: BrowserScope = .recent
    @State private var localFiles: [URL] = []
    @State private var choosingTemplate = false
    #if SCANNER_EDITION
    @State private var scanning = false
    @State private var importingImages = false
    #endif

    private var edition: String { model.productName }

    var body: some View {
        List {
            Section {
                header
                    .listRowInsets(EdgeInsets(top: 8, leading: 4, bottom: 4, trailing: 4))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                SearchField(text: $query)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 4, trailing: 0))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
                ScopePicker(scope: $scope)
                    .listRowInsets(EdgeInsets(top: 4, leading: 0, bottom: 8, trailing: 0))
                    .listRowBackground(Color.clear)
                    .listRowSeparator(.hidden)
            }
            rows
        }
        .listStyle(.insetGrouped)
        .listSectionSpacing(.compact)
        .scrollDismissesKeyboard(.immediately)
        .toolbar(model.sections.count == 1 ? .hidden : .visible, for: .navigationBar)
        .navigationTitle(model.sections.count == 1 ? "" : section.title)
        .navigationBarTitleDisplayMode(.inline)
        .safeAreaInset(edge: .bottom, spacing: 0) { actions }
        .tint(section.accent)
        .task(id: scope) { if scope == .device { localFiles = FileStore.localFiles(section) } }
        .onChange(of: model.files.count) { _, _ in if scope == .device { localFiles = FileStore.localFiles(section) } }
        .sheet(isPresented: $choosingTemplate) {
            FileTemplatePicker(section: section) { template in
                choosingTemplate = false
                Task { await model.create(template: template) }
            }
        }
        #if SCANNER_EDITION
        .modifier(ScanCapture(scanning: $scanning, importing: $importingImages))
        #endif
    }

    private var header: some View {
        HStack(alignment: .center, spacing: 12) {
            ProductIcon(section, size: 44)
            VStack(alignment: .leading, spacing: 0) {
                Text(section.code(edition: edition))
                    .font(.subheadline.weight(.semibold))
                    .foregroundStyle(.secondary)
                Text(section.caption(edition: edition))
                    .font(.largeTitle.weight(.bold))
                    .lineLimit(1)
                    .minimumScaleFactor(0.6)
            }
            .accessibilityElement(children: .combine)
            .accessibilityAddTraits(.isHeader)
            .accessibilityIdentifier("browser-title")
            Spacer(minLength: 8)
            Menu {
                Button { model.importing = section } label: { Label(tr("open_file"), suite: "folder") }
                    .accessibilityIdentifier("open-file-menu")
                Divider()
                Section(tr("about_off42").replacingOccurrences(of: "OFF42", with: edition)) {
                    Text(tr("developer_credit"))
                    Text(tr("privacy_note").replacingOccurrences(of: "OFF42", with: edition))
                    Link("info@dnn.cc", destination: URL(string: "mailto:info@dnn.cc")!)
                }
            } label: {
                Image(suite: "more")
                    .frame(width: 44, height: 44)
                    .contentShape(Rectangle())
            }
            .accessibilityLabel(tr("nav_more"))
            .accessibilityIdentifier("browser-more")
        }
    }

    @ViewBuilder
    private var rows: some View {
        let entries = model.recents.entries(of: section).filter { RecentStore.matches($0, query) }
        switch scope {
        case .recent:
            if entries.isEmpty {
                emptyRow(query.isEmpty ? tr("browser_empty") : tr("browser_no_match"))
            } else {
                Section { ForEach(entries) { RecentRow(entry: $0, section: section) } }
            }
        case .iCloud:
            let cloud = entries.filter { $0.location == .iCloud }
            Section {
                ForEach(cloud) { RecentRow(entry: $0, section: section) }
                Button { model.importing = section } label: {
                    Label(tr("browser_open_icloud"), suite: "folder").frame(minHeight: 44)
                }
                .accessibilityIdentifier("browse-icloud")
            }
        case .device:
            let files = localFiles.filter { query.isEmpty || $0.lastPathComponent.range(of: query, options: [.caseInsensitive, .diacriticInsensitive]) != nil }
            if files.isEmpty {
                emptyRow(query.isEmpty ? tr("browser_empty") : tr("browser_no_match"))
            } else {
                Section {
                    ForEach(files, id: \.self) { url in
                        Button { Task { await model.open(url: url) } } label: {
                            FileRowLabel(name: url.lastPathComponent, detail: FileLocation.device.title, date: modified(url),
                                         pinned: false, url: url, section: section)
                        }
                        .buttonStyle(.plain)
                        .accessibilityIdentifier("local-\(url.lastPathComponent)")
                    }
                }
            }
        }
    }

    private func modified(_ url: URL) -> Date? {
        (try? url.resourceValues(forKeys: [.contentModificationDateKey]))?.contentModificationDate
    }

    private func emptyRow(_ text: String) -> some View {
        Section {
            Text(text)
                .foregroundStyle(.secondary)
                .frame(maxWidth: .infinity, minHeight: 60)
                .accessibilityIdentifier("browser-empty")
        }
    }

    /// New (filled) and From Template… / the app's other way in, one row at the bottom.
    private var actions: some View {
        HStack(spacing: 12) {
            switch section {
            case .pdf where edition == "SCN42":
                #if SCANNER_EDITION
                primary(tr("scan_pages"), id: "scan-pages") { scanning = true }
                secondary(tr("scan_import_images"), id: "scan-import-images") { importingImages = true }
                #endif
            case .pdf:
                // PDF42 as on the Mac: Open PDF… first, New Document second.
                primary(tr("open_file"), id: "open-file") { model.importing = section }
                secondary(tr("browser_new"), id: "new-file") { Task { await model.create(section) } }
            case .images:
                primary(tr("open_file"), id: "open-file") { model.importing = section }
                secondary(tr("browser_new"), id: "new-file") { Task { await model.create(section) } }
            default:
                primary(tr("browser_new"), id: "new-file") { Task { await model.create(section) } }
                if section.hasTemplates {
                    secondary(tr("browser_from_template"), id: "from-template") { choosingTemplate = true }
                } else {
                    secondary(tr("open_file"), id: "open-file") { model.importing = section }
                }
            }
        }
        .padding(.horizontal, 16)
        .padding(.top, 10)
        .padding(.bottom, 8)
        .background(.bar)
        .overlay(alignment: .top) { Divider() }
    }

    private func primary(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.headline).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.borderedProminent)
        .buttonBorderShape(.roundedRectangle(radius: 12))
        .accessibilityIdentifier(id)
    }

    private func secondary(_ title: String, id: String, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title).font(.headline).lineLimit(1).minimumScaleFactor(0.8).frame(maxWidth: .infinity, minHeight: 44)
        }
        .buttonStyle(.bordered)
        .buttonBorderShape(.roundedRectangle(radius: 12))
        .accessibilityIdentifier(id)
    }
}

enum BrowserScope: String, CaseIterable, Identifiable {
    case recent, iCloud, device
    var id: String { rawValue }

    var title: String {
        switch self {
        case .recent: return tr("browser_recent")
        case .iCloud: return FileLocation.iCloud.title
        case .device: return FileLocation.device.title
        }
    }
}

/// Three chips: the chosen one filled in the app's colour (the approved browser has no segmented control).
private struct ScopePicker: View {
    @Binding var scope: BrowserScope

    var body: some View {
        ViewThatFits(in: .horizontal) {
            chips
            ScrollView(.horizontal, showsIndicators: false) { chips }
        }
    }

    private var chips: some View {
        HStack(spacing: 8) {
            ForEach(BrowserScope.allCases) { item in
                let selected = item == scope
                Button { scope = item } label: {
                    Text(item.title)
                        .font(.subheadline.weight(selected ? .semibold : .regular))
                        .lineLimit(1)
                        .padding(.horizontal, 14)
                        .frame(minHeight: 36)
                        .foregroundStyle(selected ? AnyShapeStyle(Color.white) : AnyShapeStyle(.primary))
                        .background(selected ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(.tertiarySystemFill)), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                        .frame(minHeight: 44)
                        .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityAddTraits(selected ? .isSelected : [])
                .accessibilityIdentifier("scope-\(item.rawValue)")
            }
            Spacer(minLength: 0)
        }
    }
}

private struct SearchField: View {
    @Binding var text: String

    var body: some View {
        HStack(spacing: 8) {
            Image(suite: "search", side: 18).foregroundStyle(.secondary)
            TextField(tr("browser_search"), text: $text)
                .submitLabel(.search)
                .autocorrectionDisabled()
                .accessibilityIdentifier("browser-search")
            if !text.isEmpty {
                Button { text = "" } label: {
                    Image(suite: "close", side: 16).foregroundStyle(.secondary).frame(width: 32, height: 32)
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("cancel"))
            }
        }
        .padding(.horizontal, 12)
        .frame(minHeight: 44)
        .background(Color(.tertiarySystemFill), in: RoundedRectangle(cornerRadius: 12, style: .continuous))
    }
}

/// One recent file: tap opens it where it lives; swipe or long-press pins it or takes it off the list.
private struct RecentRow: View {
    @Environment(AppModel.self) private var model
    let entry: RecentEntry
    let section: AppSection

    var body: some View {
        Button { Task { await model.open(recent: entry) } } label: {
            FileRowLabel(name: entry.name, detail: entry.location == .iCloud && entry.folder == "Documents" ? FileLocation.iCloud.title : entry.folder,
                         date: entry.opened, pinned: entry.pinned, url: nil, bookmark: entry.bookmark, section: section)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier("recent-\(entry.name)")
        .swipeActions(edge: .leading) {
            Button { model.recents.setPinned(entry.id, !entry.pinned) } label: {
                Label(entry.pinned ? tr("browser_unpin") : tr("browser_pin"), suite: "pin")
            }
            .tint(.red)
        }
        .swipeActions(edge: .trailing) {
            Button(role: .destructive) { model.recents.remove(entry.id) } label: {
                Label(tr("browser_remove_recent"), suite: "close")
            }
        }
        .contextMenu {
            Button { model.recents.setPinned(entry.id, !entry.pinned) } label: {
                Label(entry.pinned ? tr("browser_unpin") : tr("browser_pin"), suite: "pin")
            }
            .accessibilityIdentifier("pin-toggle")
            Button(role: .destructive) { model.recents.remove(entry.id) } label: {
                Label(tr("browser_remove_recent"), suite: "close")
            }
        }
    }
}

/// Thumbnail, name without extension, "folder · date", and the red pin of a pinned file next to the date.
private struct FileRowLabel: View {
    let name: String
    let detail: String
    let date: Date?
    let pinned: Bool
    var url: URL?
    var bookmark: Data?
    let section: AppSection

    var body: some View {
        HStack(spacing: 12) {
            FileThumbnail(url: url, bookmark: bookmark, section: section)
            VStack(alignment: .leading, spacing: 2) {
                Text((name as NSString).deletingPathExtension)
                    .font(.body.weight(.semibold))
                    .lineLimit(1)
                Text([detail, date.map(Self.format)].compactMap { $0 }.filter { !$0.isEmpty }.joined(separator: " · "))
                    .font(.footnote)
                    .foregroundStyle(.secondary)
                    .lineLimit(1)
            }
            Spacer(minLength: 4)
            if pinned {
                Image(suite: "pin.fill", side: 17)
                    .foregroundStyle(Color(rgb: 0xE5484D))
                    .rotationEffect(.degrees(30))
                    .accessibilityLabel(tr("browser_pinned"))
            }
        }
        .frame(minHeight: 52)
        .contentShape(Rectangle())
        .accessibilityElement(children: .combine)
    }

    /// "today, 9:12", "yesterday", "5 December" in the user's language.
    static func format(_ date: Date) -> String {
        let calendar = Calendar.current
        if calendar.isDateInToday(date) {
            let relative = DateFormatter()
            relative.doesRelativeDateFormatting = true
            relative.dateStyle = .medium
            relative.timeStyle = .short
            return relative.string(from: date)
        }
        if calendar.isDateInYesterday(date) {
            let relative = DateFormatter()
            relative.doesRelativeDateFormatting = true
            relative.dateStyle = .medium
            relative.timeStyle = .none
            return relative.string(from: date)
        }
        let template = calendar.isDate(date, equalTo: Date(), toGranularity: .year) ? "dMMMM" : "dMMMMyyyy"
        let formatter = DateFormatter()
        formatter.setLocalizedDateFormatFromTemplate(template)
        return formatter.string(from: date)
    }
}

/// The file's first page from Quick Look where the system can draw it; a page, grid or slide outline otherwise.
private struct FileThumbnail: View {
    let url: URL?
    let bookmark: Data?
    let section: AppSection
    @State private var image: UIImage?
    @Environment(\.displayScale) private var scale

    var body: some View {
        ZStack {
            if let image {
                Image(uiImage: image).resizable().scaledToFit()
            } else {
                PlaceholderPage(section: section)
            }
        }
        .frame(width: 34, height: 44)
        .accessibilityHidden(true)
        .task(id: bookmark ?? url.map { Data($0.path.utf8) }) { await load() }
    }

    private func load() async {
        var target = url
        if target == nil, let bookmark {
            var stale = false
            target = try? URL(resolvingBookmarkData: bookmark, options: [], relativeTo: nil, bookmarkDataIsStale: &stale)
        }
        guard let target else { return }
        let scoped = target.startAccessingSecurityScopedResource()
        defer { if scoped { target.stopAccessingSecurityScopedResource() } }
        let request = QLThumbnailGenerator.Request(fileAt: target, size: CGSize(width: 34, height: 44), scale: scale,
                                                   representationTypes: .thumbnail)
        if let thumbnail = try? await QLThumbnailGenerator.shared.generateBestRepresentation(for: request) {
            image = thumbnail.uiImage
        }
    }
}

/// A white sheet with grey lines (documents, PDF), a grid (spreadsheets) or a wide slide (presentations).
struct PlaceholderPage: View {
    let section: AppSection

    var body: some View {
        Canvas { context, size in
            let slide = section == .presentations
            let rect = slide ? CGRect(x: 0, y: size.height * 0.28, width: size.width, height: size.width * 0.62)
                : CGRect(origin: .zero, size: size).insetBy(dx: 1, dy: 0.5)
            let page = Path(roundedRect: rect, cornerRadius: 3)
            context.fill(page, with: .color(.white))
            context.stroke(page, with: .color(Color(white: 0.78)), lineWidth: 0.75)
            let ink = GraphicsContext.Shading.color(Color(white: 0.7))
            switch section {
            case .spreadsheets:
                for i in 1..<5 {
                    let y = rect.minY + rect.height * CGFloat(i) / 5
                    context.stroke(Path { $0.move(to: CGPoint(x: rect.minX, y: y)); $0.addLine(to: CGPoint(x: rect.maxX, y: y)) }, with: ink, lineWidth: 0.6)
                }
                for i in 1..<3 {
                    let x = rect.minX + rect.width * CGFloat(i) / 3
                    context.stroke(Path { $0.move(to: CGPoint(x: x, y: rect.minY)); $0.addLine(to: CGPoint(x: x, y: rect.maxY)) }, with: ink, lineWidth: 0.6)
                }
            case .presentations:
                context.fill(Path(CGRect(x: rect.minX + 4, y: rect.minY + 4, width: rect.width * 0.55, height: 2.5)), with: ink)
                context.fill(Path(CGRect(x: rect.minX + 4, y: rect.minY + 10, width: rect.width * 0.4, height: 1.5)), with: ink)
            default:
                for i in 0..<5 {
                    let y = rect.minY + 9 + CGFloat(i) * 6
                    let width = (i == 4 ? 0.5 : 0.78) * rect.width
                    context.fill(Path(CGRect(x: rect.minX + 5, y: y, width: width - 4, height: 1.2)), with: ink)
                }
            }
        }
    }
}
