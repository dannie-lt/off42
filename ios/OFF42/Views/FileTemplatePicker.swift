import PDFKit
import SwiftUI

/// From Template… (canvas page 4a on a phone): its own screen, not part of the browser — search, category chips,
/// previews in the file's true proportions, Cancel and Create.
struct FileTemplatePicker: View {
    let section: AppSection
    let create: (FileTemplate) -> Void
    @Environment(\.dismiss) private var dismiss
    @State private var query = ""
    @State private var category: String?
    @State private var chosen: FileTemplate?

    private var templates: [FileTemplate] { FileTemplate.all(section) }
    private var categories: [String] {
        var seen: [String] = []
        for template in templates where !seen.contains(template.category) { seen.append(template.category) }
        return seen
    }

    private var shown: [FileTemplate] {
        templates.filter { template in
            (category == nil || template.category == category)
                && (query.isEmpty || template.name.range(of: query, options: [.caseInsensitive, .diacriticInsensitive]) != nil)
        }
    }

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    ScrollView(.horizontal, showsIndicators: false) {
                        HStack(spacing: 8) {
                            chip(tr("marks_all"), selected: category == nil) { category = nil }
                            ForEach(categories, id: \.self) { name in
                                chip(name, selected: category == name) { category = name }
                            }
                        }
                    }
                    LazyVGrid(columns: [GridItem(.adaptive(minimum: 140), spacing: 16)], spacing: 18) {
                        ForEach(shown) { template in
                            Button { chosen = template } label: {
                                VStack(spacing: 8) {
                                    TemplatePreview(template: template)
                                        .overlay(RoundedRectangle(cornerRadius: 6)
                                            .stroke(chosen == template ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(.separator)),
                                                    lineWidth: chosen == template ? 3 : 0.5))
                                    Text(template.name).font(.subheadline.weight(.medium)).lineLimit(2)
                                        .multilineTextAlignment(.center)
                                }
                                .contentShape(Rectangle())
                            }
                            .buttonStyle(.plain)
                            .accessibilityAddTraits(chosen == template ? .isSelected : [])
                            .accessibilityIdentifier("template-\(template.id)")
                            .simultaneousGesture(TapGesture(count: 2).onEnded { create(template) })
                        }
                    }
                }
                .padding(16)
            }
            .background(Color(.systemGroupedBackground))
            .searchable(text: $query, placement: .navigationBarDrawer(displayMode: .always), prompt: tr("marks_search"))
            .navigationTitle(tr("browser_from_template"))
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .cancellationAction) { Button(tr("cancel")) { dismiss() } }
                ToolbarItem(placement: .confirmationAction) {
                    Button(tr("template_create")) { if let chosen { create(chosen) } }
                        .disabled(chosen == nil)
                        .accessibilityIdentifier("template-create")
                }
            }
        }
        .tint(section.accent)
        .onAppear { if chosen == nil { chosen = templates.first } }
    }

    private func chip(_ title: String, selected: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Text(title)
                .font(.subheadline.weight(selected ? .semibold : .regular))
                .padding(.horizontal, 14)
                .frame(minHeight: 36)
                .foregroundStyle(selected ? AnyShapeStyle(Color.white) : AnyShapeStyle(.primary))
                .background(selected ? AnyShapeStyle(.tint) : AnyShapeStyle(Color(.tertiarySystemFill)), in: RoundedRectangle(cornerRadius: 10, style: .continuous))
                .frame(minHeight: 44)
        }
        .buttonStyle(.plain)
        .accessibilityAddTraits(selected ? .isSelected : [])
    }
}

/// A template's first page (A4), first sheet or first slide (16:9), drawn from the template itself.
struct TemplatePreview: View {
    let template: FileTemplate
    @State private var page: UIImage?

    var body: some View {
        Group {
            switch template.section {
            case .presentations:
                let first = template.slides().first ?? ("", "", "")
                SlideCanvas(slide: Slide(title: first.0, body: first.1, notes: "", hidden: false, objects: []), index: 0, width: 160)
            case .spreadsheets:
                SheetThumbnail(cells: template.cells())
                    .aspectRatio(210 / 297, contentMode: .fit)
            default:
                ZStack {
                    Color.white
                    if let page { Image(uiImage: page).resizable().scaledToFit() } else { ProgressView() }
                }
                .aspectRatio(210 / 297, contentMode: .fit)
            }
        }
        .clipShape(RoundedRectangle(cornerRadius: 6))
        .shadow(color: .black.opacity(0.12), radius: 2, y: 1)
        .environment(\.colorScheme, .light)
        .task {
            guard template.section == .documents, page == nil else { return }
            let markdown = template.markdown()
            page = try? await Engine.run { () -> UIImage? in
                let pdf = try documentPdf(bytes: Data(markdown.utf8), from: "md", title: "")
                return PDFDocument(data: pdf)?.page(at: 0)?.thumbnail(of: CGSize(width: 320, height: 452), for: .mediaBox)
            }
        }
    }
}

/// The first rows of a spreadsheet template on a white page.
private struct SheetThumbnail: View {
    let cells: [[String]]

    var body: some View {
        VStack(alignment: .leading, spacing: 0) {
            ForEach(cells.indices, id: \.self) { r in
                HStack(spacing: 0) {
                    ForEach(0..<4, id: \.self) { c in
                        let text = c < cells[r].count ? cells[r][c] : ""
                        Text(text.hasPrefix("=") ? "" : text)
                            .font(.system(size: 6.5, weight: r <= 1 ? .semibold : .regular))
                            .foregroundStyle(Color.black)
                            .lineLimit(1)
                            .frame(maxWidth: .infinity, alignment: Sheets.looksNumeric(text) ? .trailing : .leading)
                            .padding(.horizontal, 2)
                            .frame(height: 12)
                            .overlay(Rectangle().stroke(Color(white: 0.85), lineWidth: 0.4))
                    }
                }
            }
            Spacer(minLength: 0)
        }
        .padding(10)
        .background(Color.white)
    }
}
