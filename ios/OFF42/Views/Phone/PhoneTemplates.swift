import SwiftUI

/// FilesTemplates: every template of the app on its own screen — app bar (back, "Templates", search), category
/// chips, a two-column grid of first pages with name and format; a tap creates the file at once and opens it.
struct PhoneTemplates: View {
    let section: AppSection
    let create: (FileTemplate) -> Void
    let close: () -> Void
    @State private var query = ""
    @State private var searching = false
    @State private var category: String?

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
            VStack(spacing: 0) {
                if searching {
                    KitSearchBar(text: $query, placeholder: tr("marks_search"), identifier: "templates-search-field",
                                 close: { query = ""; searching = false })
                }
                ScrollView {
                    VStack(alignment: .leading, spacing: 12) {
                        KitChipRow {
                            Chip(title: tr("marks_all"), selected: category == nil, identifier: "template-category-all") { category = nil }
                            ForEach(categories, id: \.self) { name in
                                Chip(title: name, selected: category == name, identifier: "template-category-\(name)") { category = name }
                            }
                        }
                        LazyVGrid(columns: [GridItem(.flexible(), spacing: 12), GridItem(.flexible(), spacing: 12)], spacing: 16) {
                            ForEach(shown) { template in
                                Button { create(template) } label: { card(template) }
                                    .buttonStyle(.plain)
                                    .accessibilityIdentifier("template-\(template.id)")
                            }
                        }
                        .padding(.horizontal, 16)
                    }
                    .padding(.vertical, 12)
                }
            }
            .background(Theme.background)
            .toolbar(searching ? .hidden : .visible, for: .navigationBar)
            .kitAppBar(tr("mob_templates"), nav: .back, navIdentifier: "templates-back", trailingCount: 1, onNav: close) {
                IconButton(symbol: "search", label: tr("marks_search"), identifier: "templates-search") { searching = true }
            }
        }
    }

    private func card(_ template: FileTemplate) -> some View {
        VStack(alignment: .leading, spacing: 6) {
            TemplatePreview(template: template)
                .frame(maxWidth: .infinity)
                .padding(12)
                .background(Theme.surface, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            Text(template.name).font(.subheadline.weight(.medium)).foregroundStyle(Theme.text).lineLimit(2)
            Text(HomeType.of(template.ext).title).font(.caption).foregroundStyle(Theme.sub)
        }
        .contentShape(Rectangle())
    }
}
