import SwiftUI

// The wide frame at regular width (iPad full screen; canvas TabDoc, TabXls, TabPpt), as an Apple iPad document
// toolbar (the editor toolbar role of iPadOS): back chevron, sidebar switch and the file name with its state at the
// left; the file's main tools centred; Undo/Redo, the screen's own items (More, inspector switch, Play) at the right.
// When the tools do not fit between them (portrait, Split View) they move to a centred format bar under the top bar
// (scrolling only if even that is too narrow), so no command is dropped and the right-hand group stays on screen.
// Under the bar: a sidebar on the left, the page in the middle, a 320-pt inspector with tabs on the right, and a
// 32-pt status bar. The same phone screen object draws it, with the same controller, so a live width change keeps
// the document and its edits.

struct TabletBar<Tools: View, Trailing: View>: View {
    @Environment(AppModel.self) private var model
    let file: OpenedFile
    @Binding var sidebar: Bool
    var hasSidebar = true
    let canUndo: Bool
    let canRedo: Bool
    let undo: () -> Void
    let redo: () -> Void
    let back: () -> Void
    @ViewBuilder var tools: () -> Tools
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        // One bar when the tools fit between the title and the right-hand group (iPad landscape); otherwise the tools
        // move to a centred format bar under it (iPad portrait, Split View), as Pages and Notes do.
        ViewThatFits(in: .horizontal) {
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    leading
                    Spacer(minLength: 16)
                    toolRow.accessibilityElement(children: .contain).accessibilityIdentifier("editor-toolbar")
                    Spacer(minLength: 16)
                    trailingGroup
                }
                .padding(.horizontal, 8)
                .frame(height: Theme.appBar)
                hairline
            }
            VStack(spacing: 0) {
                HStack(spacing: 0) {
                    leading
                    Spacer(minLength: 8)
                    trailingGroup
                }
                .padding(.horizontal, 8)
                .frame(height: Theme.appBar)
                GeometryReader { proxy in
                    ScrollView(.horizontal, showsIndicators: false) {
                        toolRow.padding(.horizontal, 8).frame(minWidth: proxy.size.width, minHeight: proxy.size.height)
                    }
                    .scrollBounceBehavior(.basedOnSize, axes: .horizontal)
                }
                .frame(height: 44)
                .accessibilityElement(children: .contain)
                .accessibilityIdentifier("editor-toolbar")
                hairline
            }
            .frame(minWidth: 0)
        }
        .background(.bar)
    }

    private var hairline: some View { Rectangle().fill(Theme.line).frame(height: 0.5) }

    private var leading: some View {
        HStack(spacing: 0) {
            IconButton(symbol: "prev", label: tr("back"), identifier: "editor-back", side: 24, action: back)
            if hasSidebar {
                IconButton(symbol: "sidebar", label: tr("editor_sidebar"), identifier: "sidebar-toggle", selected: sidebar) {
                    withAnimation(.snappy) { sidebar.toggle() }
                }
            }
            VStack(alignment: .leading, spacing: 0) {
                Text(file.stem).font(.headline).lineLimit(1).truncationMode(.middle)
                Text(EditorTitle.subtitle(file, model: model)).font(.caption).foregroundStyle(Theme.sub).lineLimit(1)
                    .accessibilityIdentifier("file-status")
            }
            .padding(.leading, 6)
            .frame(maxWidth: 240, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityValue(file.name)
            .accessibilityIdentifier("editor-title")
        }
    }

    private var trailingGroup: some View {
        HStack(spacing: 0) {
            IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo", action: undo)
                .disabled(!canUndo).opacity(canUndo ? 1 : 0.35)
                .keyboardShortcut("z", modifiers: .command)
            IconButton(symbol: "redo", label: tr("editor_redo"), identifier: "redo", action: redo)
                .disabled(!canRedo).opacity(canRedo ? 1 : 0.35)
                .keyboardShortcut("z", modifiers: [.command, .shift])
            trailing()
        }
    }

    private var toolRow: some View {
        HStack(spacing: 2) { tools() }.fixedSize()
    }
}

/// A 44-pt tool of the wide bar (its label is the accessibility name); `on` tints it with the accent.
struct TabletTool: View {
    let symbol: String
    let label: String
    let identifier: String
    var on = false
    let action: () -> Void

    var body: some View {
        IconButton(symbol: symbol, label: label, identifier: identifier, selected: on, action: action)
    }
}

/// A pop-up menu of the wide bar (style, font, number format): a grey rounded rectangle (radius 10) with a chevron.
struct TabletPill<Content: View>: View {
    let title: String
    let identifier: String
    @ViewBuilder var content: () -> Content

    var body: some View {
        Menu(content: content) {
            HStack(spacing: 6) {
                Text(title).font(.subheadline).lineLimit(1)
                KitIcon(name: "down", side: 14)
            }
            .foregroundStyle(Theme.text)
            .padding(.leading, 12).padding(.trailing, 8).frame(height: 32)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            .contentShape(RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        }
        .frame(minHeight: Theme.touch)
        .accessibilityIdentifier(identifier)
    }
}

/// The right-hand inspector (as Pages or Keynote on iPad): a segmented control of its tabs on top, the content
/// scrolling under it, on the grouped background with a hairline at the left.
struct TabletInspector<Content: View>: View {
    let tabs: [(Int, String)]
    @Binding var tab: Int
    let identifier: String
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(alignment: .leading, spacing: 12) {
            KitSegments(items: tabs.map { ($0.0, $0.1) }, selection: $tab, identifier: identifier,
                        segmentIdentifiers: tabs.map { "\(identifier)-\($0.0)" })
            ScrollView {
                VStack(alignment: .leading, spacing: 12) { content() }
                    .frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.bottom, 24)
            }
        }
        .padding(16)
        .frame(width: 320)
        .frame(maxHeight: .infinity, alignment: .top)
        .background(Theme.grouped)
        .overlay(alignment: .leading) { Rectangle().fill(Theme.line).frame(width: 0.5) }
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("inspector")
    }
}

/// The 32-pt status bar (footnote, tabular digits, on the bar material).
struct TabletStatus: View {
    let leading: String
    var trailing = ""
    var identifier = "tab-status"

    var body: some View {
        HStack {
            Text(leading).lineLimit(1).accessibilityIdentifier(identifier)
            Spacer()
            Text(trailing).fontWeight(.medium).lineLimit(1).accessibilityIdentifier(identifier + "-trailing")
        }
        .font(.footnote.monospacedDigit())
        .foregroundStyle(Theme.sub)
        .padding(.horizontal, 16)
        .frame(height: 32)
        .background(.bar)
        .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
    }
}
