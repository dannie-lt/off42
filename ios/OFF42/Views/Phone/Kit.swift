import SwiftUI
import UIKit

// MARK: - OFF42 kit for iPhone and iPad (Apple design system)
//
// The building blocks of the phone and tablet screens. Since 2026-12-19 they follow the Apple system shared with the
// Mac apps (DESIGN.md, "Two design systems"): system colours and text styles, OFF42's Apple icon set, rounded
// rectangles instead of capsules (cards 14, dock 16, buttons 10, primary 12, fields 8), editor tools in a floating
// dock, the screen's main action as one accent button. Native controls where the kit maps to them: the navigation
// bar (app bar, edit bar, selection bar), sheets with detents, menus ("More"), segmented pickers, toggles, sliders.

/// An outline icon: the suite set, or an SF Symbol outline for the few the suite lacks ("dots" = vertical ellipsis).
struct KitIcon: View {
    let name: String
    var side: CGFloat = 22

    var body: some View {
        switch name {
        case "dots", "dotsH":
            // Apple's More is the horizontal ellipsis (the vertical one is the cross-platform system's).
            Image(suite: "more", side: side).rotationEffect(.degrees(90)).frame(width: side, height: side)
        case "subscript":
            // The suite set draws only superscript; the system's outline subscript matches it.
            Image(systemName: "textformat.subscript").font(.system(size: side * 0.8)).frame(width: side, height: side)
        default:
            Image(suite: name, side: side)
        }
    }
}

/// A 48-point icon button (app bars, rows). `selected` fills it with the accent container.
struct IconButton: View {
    let symbol: String
    let label: String
    var identifier: String
    var selected = false
    var side: CGFloat = 22
    var size: CGFloat = Theme.iconButton
    var tint: Color? = nil
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            KitIcon(name: symbol, side: side)
                .frame(width: size, height: size)
                .background(selected ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(selected ? Theme.onText : (tint ?? Theme.accentText))
        .accessibilityLabel(label)
        .accessibilityAddTraits(selected ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

// MARK: Bars

enum KitNav {
    case back, close, menu, done, none

    var symbol: String {
        switch self {
        case .back: return "prev"
        case .close: return "close"
        case .menu: return "menu"
        case .done: return "check"
        case .none: return ""
        }
    }

    var label: String {
        switch self {
        case .back: return tr("back")
        case .close: return tr("close")
        case .menu: return tr("mob_menu")
        case .done: return tr("done")
        case .none: return ""
        }
    }
}

/// App bar 64 (in the navigation bar): navigation (back, close, menu, or the accent check "Done" of edit mode),
/// title 18 medium with an optional 12 subtitle, then at most three icon buttons and "More" (`trailing`).
/// `tinted` is the selection bar (accent container).
struct KitAppBar<Trailing: View>: ViewModifier {
    let title: String
    var subtitle: String = ""
    var nav: KitNav = .back
    var navIdentifier = "editor-back"
    var tinted = false
    var trailingCount = 3
    /// The accessibility value of the title: an open file's full name (extension included).
    var titleValue = ""
    var onNav: () -> Void
    @ViewBuilder var trailing: () -> Trailing

    private var titleWidth: CGFloat {
        let width = UIApplication.shared.connectedScenes.compactMap { ($0 as? UIWindowScene)?.screen.bounds.width }.first ?? 390
        // The word Done (in any language) takes more room than a back chevron.
        let lead: CGFloat = nav == .none ? 16 : (nav == .done ? 96 : 56)
        return max(90, width - lead - CGFloat(trailingCount) * Theme.iconButton - 96)
    }

    func body(content: Content) -> some View {
        content
            .navigationBarBackButtonHidden(true)
            .navigationBarTitleDisplayMode(.inline)
            // The system bar (material over the content); the selection bar keeps the accent tint.
            .toolbarBackground(tinted ? AnyShapeStyle(Theme.on) : AnyShapeStyle(.bar), for: .navigationBar)
            .toolbarBackground(tinted ? .visible : .automatic, for: .navigationBar)
            .toolbar {
                if #available(iOS 26.0, *) {
                    ToolbarItem(placement: .topBarLeading) { leading }.sharedBackgroundVisibility(.hidden)
                    ToolbarItem(placement: .topBarTrailing) { HStack(spacing: 0) { trailing() } }.sharedBackgroundVisibility(.hidden)
                } else {
                    ToolbarItem(placement: .topBarLeading) { leading }
                    ToolbarItem(placement: .topBarTrailing) { HStack(spacing: 0) { trailing() } }
                }
            }
    }

    private var leading: some View {
        HStack(spacing: 4) {
            if nav == .done {
                // Apple's edit mode ends with the word Done in the accent, not a check mark.
                Button(action: onNav) {
                    Text(nav.label).font(.body.weight(.semibold)).foregroundStyle(Theme.accentText).lineLimit(1).fixedSize()
                        .padding(.horizontal, 8).frame(minWidth: Theme.touch, minHeight: Theme.touch).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier(navIdentifier)
            } else if nav != .none {
                IconButton(symbol: nav.symbol, label: nav.label, identifier: navIdentifier, side: nav == .back ? 24 : 22,
                           tint: tinted ? Theme.onText : Theme.accentText, action: onNav)
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.headline).lineLimit(1).truncationMode(.middle)
                    .foregroundStyle(tinted ? Theme.onText : Theme.text)
                if !subtitle.isEmpty {
                    Text(subtitle).font(.caption).foregroundStyle(Theme.sub).lineLimit(1)
                        .accessibilityIdentifier("file-status")
                }
            }
            // Toolbar items are sized by their content: the title gets the bar's width less the buttons.
            .frame(width: titleWidth, alignment: .leading)
            .accessibilityElement(children: .combine)
            .accessibilityValue(titleValue)
            .accessibilityIdentifier("editor-title")
        }
    }
}

extension View {
    func kitAppBar<T: View>(_ title: String, subtitle: String = "", nav: KitNav = .back, navIdentifier: String = "editor-back",
                            tinted: Bool = false, trailingCount: Int = 3, titleValue: String = "", onNav: @escaping () -> Void,
                            @ViewBuilder trailing: @escaping () -> T) -> some View {
        modifier(KitAppBar(title: title, subtitle: subtitle, nav: nav, navIdentifier: navIdentifier, tinted: tinted, trailingCount: trailingCount,
                           titleValue: titleValue, onNav: onNav, trailing: trailing))
    }

    /// Edit mode bar: the accent check "Done" at the left in place of back, title, then Undo, Redo and More.
    func kitEditBar<M: View>(_ title: String, subtitle: String = "", canUndo: Bool, canRedo: Bool, done: @escaping () -> Void,
                             undo: @escaping () -> Void, redo: @escaping () -> Void, @ViewBuilder more: @escaping () -> M) -> some View {
        kitAppBar(title, subtitle: subtitle, nav: .done, navIdentifier: "doc-done", onNav: done) {
            IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo", action: undo).disabled(!canUndo).opacity(canUndo ? 1 : 0.4)
            IconButton(symbol: "redo", label: tr("editor_redo"), identifier: "redo", action: redo).disabled(!canRedo).opacity(canRedo ? 1 : 0.4)
            more()
        }
    }

    /// Selection bar: tinted "Selected: N" with close, select all and More.
    func kitSelectionBar<M: View>(count: Int, close: @escaping () -> Void, selectAll: @escaping () -> Void,
                                  @ViewBuilder more: @escaping () -> M) -> some View {
        kitAppBar(tr("mob_selected_count", count), nav: .close, navIdentifier: "select-close", tinted: true, trailingCount: 2, onNav: close) {
            IconButton(symbol: "checkCircle", label: tr("mob_select_all"), identifier: "select-all", tint: Theme.onText, action: selectAll)
            more()
        }
    }
}

/// "More" in an app bar: a native menu. Destructive items go last with `role: .destructive`.
struct KitMore<Items: View>: View {
    var identifier = "save-menu"
    var tint: Color? = nil
    @ViewBuilder var items: () -> Items

    var body: some View {
        Menu { items() } label: {
            KitIcon(name: "dots").frame(width: Theme.iconButton, height: Theme.iconButton).contentShape(Rectangle())
        }
        .foregroundStyle(tint ?? Theme.text)
        .accessibilityLabel(tr("mob_more"))
        .accessibilityIdentifier(identifier)
    }
}

/// Home header (Apple system, like Files): a row of top-bar buttons — places at the left; list/grid and "+" at the
/// right — the screen's large title, then a full-width search field (radius 10).
struct KitHomeHeader: View {
    @Binding var text: String
    var placeholder: String
    var layoutSymbol: String
    var layoutLabel: String
    let menu: () -> Void
    let layout: () -> Void
    /// The screen's create action, as an accent "+" in the top row (Apple: the add button sits in the top bar, not
    /// floating over the list).
    var create: (() -> Void)? = nil
    var createLabel = ""
    var title = ""

    var body: some View {
        VStack(alignment: .leading, spacing: 6) {
            HStack(spacing: 0) {
                IconButton(symbol: "sidebar", label: tr("mob_menu"), identifier: "home-drawer", size: Theme.touch, tint: Theme.accentText, action: menu)
                    .padding(.leading, -10)
                Spacer()
                IconButton(symbol: layoutSymbol, label: layoutLabel, identifier: "home-layout", size: Theme.touch, tint: Theme.accentText, action: layout)
                if let create {
                    IconButton(symbol: "plus", label: createLabel, identifier: "new-file-fab", side: 24, size: Theme.touch, tint: Theme.accentText, action: create)
                        .padding(.trailing, -10)
                }
            }
            if !title.isEmpty {
                Text(title).font(.largeTitle.weight(.bold)).foregroundStyle(Theme.text).lineLimit(1).minimumScaleFactor(0.7)
                    .accessibilityAddTraits(.isHeader)
            }
            HStack(spacing: 6) {
                KitIcon(name: "search", side: 17).foregroundStyle(Theme.sub)
                TextField(placeholder, text: $text)
                    .font(.body)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .submitLabel(.search)
                    .accessibilityIdentifier("browser-search")
                if !text.isEmpty {
                    IconButton(symbol: "xCircle.fill", label: tr("mob_clear"), identifier: "search-clear", side: 17, size: 32, tint: Theme.dim) { text = "" }
                }
            }
            .padding(.horizontal, 8)
            .frame(height: Theme.homeSearch)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        }
    }
}

/// Search bar: back + pill field 48 with a match counter; up/down steps for in-document search.
struct KitSearchBar: View {
    @Binding var text: String
    var placeholder: String
    var count: String = ""
    var steps = false
    var autofocus = true
    var identifier = "find-field"
    let close: () -> Void
    var previous: () -> Void = {}
    var next: () -> Void = {}
    var submit: () -> Void = {}
    @FocusState private var focused: Bool

    var body: some View {
        HStack(spacing: 4) {
            HStack(spacing: 6) {
                KitIcon(name: "search", side: 17).foregroundStyle(Theme.sub)
                TextField(placeholder, text: $text)
                    .font(.body)
                    .textInputAutocapitalization(.never)
                    .autocorrectionDisabled()
                    .focused($focused)
                    .submitLabel(.search)
                    .onSubmit(submit)
                    .accessibilityIdentifier(identifier)
                if !count.isEmpty {
                    Text(count).font(.system(size: 13)).foregroundStyle(Theme.sub).lineLimit(1).accessibilityIdentifier("find-count")
                }
            }
            .padding(.horizontal, 8)
            .frame(height: Theme.searchField)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
            if steps {
                IconButton(symbol: "up", label: tr("mob_previous"), identifier: "find-previous", size: Theme.touch, action: previous)
                IconButton(symbol: "down", label: tr("mob_next"), identifier: "find-next", size: Theme.touch, action: next)
            }
            // Apple's search field ends with Cancel, in the accent.
            Button(tr("cancel"), action: close).font(.body).foregroundStyle(Theme.accentText)
                .frame(minHeight: Theme.touch).padding(.leading, 4)
                .accessibilityLabel(tr("mob_close_search"))
                .accessibilityIdentifier("search-close")
        }
        .padding(.horizontal, 12)
        .frame(height: Theme.appBar)
        .background(.bar)
        .overlay(alignment: .bottom) { Rectangle().fill(Theme.line).frame(height: 0.5) }
        .onAppear { if autofocus { focused = true } }
    }
}

// MARK: Strips and bars at the bottom

/// Tool strip 52 above the keyboard: 44×44 buttons, radius 12; the active one in the accent container.
struct KitToolStrip<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 2) { content() }.padding(.horizontal, 4)
        }
        .frame(height: Theme.toolStrip)
        .background(.bar)
        .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
    }
}

/// One tool of a strip.
struct KitTool: View {
    let symbol: String
    let label: String
    var identifier: String
    var on = false
    let action: () -> Void

    var body: some View {
        // Strip tools are glyphs in the label colour (like B/I/U), the active one tinted; bar buttons use the accent.
        IconButton(symbol: symbol, label: label, identifier: identifier, selected: on, size: Theme.touch, tint: Theme.text, action: action)
    }
}

/// A letter tool (B, I, U, S) of a strip.
struct KitLetterTool: View {
    let letter: String
    let label: String
    var identifier: String
    var font: Font = .system(size: 18)
    var underlined = false
    var on = false
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(letter).font(font).underline(underlined)
                .frame(width: Theme.touch, height: Theme.touch)
                .background(on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                .foregroundStyle(on ? Theme.onText : Theme.text)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier(identifier)
    }
}

/// The underlined serif "A" that opens the Format sheet, first in a strip.
struct KitFormatTool: View {
    var identifier = "format-sheet"
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            KitIcon(name: "textFormat", side: 24)
                .foregroundStyle(Theme.accentText)
                .frame(width: Theme.touch, height: Theme.touch)
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityLabel(tr("mob_format"))
        .accessibilityIdentifier(identifier)
    }
}

/// The thin separator between groups of a tool strip.
struct KitStripSeparator: View {
    var body: some View { RoundedRectangle(cornerRadius: 0.5).fill(Theme.line).frame(width: 1, height: 22).padding(.horizontal, 6) }
}

/// One item of the bottom action bar.
struct KitAction: Identifiable {
    enum Kind { case normal, danger, on }
    let symbol: String
    let label: String
    let identifier: String
    var kind: Kind = .normal
    var enabled = true
    let action: () -> Void
    var id: String { identifier }
}

/// The floating tool dock (Apple system, as on the Mac): a translucent rounded rectangle (radius 16) at the bottom of
/// the screen, icons with short names, up to five; "Delete" red and last; the active tool in an accent-tinted rounded
/// rectangle. Content scrolls under it; screens reserve `Theme.actionBar` + the dock margin at the bottom.
struct KitActionBar: View {
    let items: [KitAction]

    var body: some View {
        // More than five would be dropped silently (a hidden Delete was found in PdfPages): stop debug builds instead.
        assert(items.count <= 5, "KitActionBar holds at most five commands")
        return HStack(alignment: .top, spacing: 2) {
            ForEach(items.prefix(5)) { item in
                Button(action: item.action) {
                    VStack(spacing: 3) {
                        KitIcon(name: item.symbol, side: 22)
                        Text(item.label).font(.caption2.weight(.medium)).lineLimit(1).minimumScaleFactor(0.8)
                    }
                    .frame(maxWidth: 76, minHeight: 50)
                    .frame(maxWidth: .infinity)
                    .background(item.kind == .on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
                    .foregroundStyle(color(item))
                    .contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .disabled(!item.enabled)
                .opacity(item.enabled ? 1 : 0.35)
                .accessibilityAddTraits(item.kind == .on ? .isSelected : [])
                .accessibilityIdentifier(item.identifier)
            }
        }
        .padding(6)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.14), radius: 12, y: 4)
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 8)
        .frame(maxWidth: .infinity)
    }

    private func color(_ item: KitAction) -> Color {
        switch item.kind {
        case .danger: return Theme.danger
        case .on: return Theme.onText
        case .normal: return Theme.text
        }
    }
}

// MARK: Buttons

/// The screen's main action (icon + word) floating at the bottom right: a solid accent rounded rectangle (radius 12).
struct KitFAB: View {
    let symbol: String
    let title: String
    var identifier: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 10) {
                KitIcon(name: symbol, side: 22)
                Text(title).font(.body.weight(.semibold))
            }
            .padding(.leading, 16).padding(.trailing, 20)
            .frame(height: Theme.fabHeight)
            .foregroundStyle(Theme.onFab)
            .background(Theme.fab, in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
            .shadow(color: .black.opacity(0.18), radius: 10, y: 4)
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(identifier)
        .padding(.trailing, 16).padding(.bottom, 24)
    }
}

/// The primary button: full width, the solid accent, radius 12.
struct KitPrimaryButton: View {
    let title: String
    var identifier: String
    var enabled = true
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title).font(.body.weight(.semibold)).lineLimit(1)
                .frame(maxWidth: .infinity).frame(height: Theme.pill)
                .foregroundStyle(.white)
                .background(Theme.accent.opacity(enabled ? 1 : 0.4), in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
                .contentShape(RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .disabled(!enabled)
        .accessibilityIdentifier(identifier)
    }
}

/// The secondary button: full width, a grey fill with accent text, radius 12.
struct KitSecondaryButton: View {
    let title: String
    var identifier: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            Text(title).font(.body.weight(.semibold)).lineLimit(1)
                .frame(maxWidth: .infinity).frame(height: Theme.pill)
                .foregroundStyle(Theme.accentText)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
                .contentShape(RoundedRectangle(cornerRadius: Theme.primaryRadius, style: .continuous))
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(identifier)
    }
}

/// The footer of a step screen: one or two pills, full width.
struct KitFooter<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        HStack(spacing: 10) { content() }
            .padding(.horizontal, 16).padding(.top, 12).padding(.bottom, 24)
            .background(.bar)
            .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
    }
}

// MARK: Choices

/// A choice button (a rounded rectangle, accent-tinted when on), or a drop-down with a chevron.
struct Chip: View {
    let title: String
    var selected = false
    var identifier: String
    var symbol: String? = nil
    var drop = false
    var height: CGFloat = Theme.chip
    let action: () -> Void

    var body: some View {
        Button(action: action) { KitChipLabel(title: title, selected: selected, symbol: symbol, drop: drop, height: height) }
            .buttonStyle(.plain)
            .accessibilityAddTraits(selected ? .isSelected : [])
            .accessibilityIdentifier(identifier)
    }
}

/// The look of a chip (also used as the label of a drop-down `Menu`).
struct KitChipLabel: View {
    let title: String
    var selected = false
    var symbol: String? = nil
    var drop = false
    var height: CGFloat = Theme.chip

    var body: some View {
        HStack(spacing: 6) {
            if let symbol { KitIcon(name: symbol, side: 16) }
            Text(title).font(.subheadline.weight(selected ? .semibold : .regular)).lineLimit(1)
            if drop { KitIcon(name: "down", side: 14) }
        }
        .padding(.leading, symbol == nil ? 12 : 10).padding(.trailing, drop ? 8 : 12)
        .frame(height: height)
        // Apple system: a rounded rectangle (radius 10), grey fill, the selected one tinted with the accent.
        .foregroundStyle(selected ? Theme.onText : Theme.text)
        .background(selected ? Theme.on : Theme.fill, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        .frame(minHeight: Theme.touch)
        .contentShape(Rectangle())
    }
}

/// Choices as chips, wrapping onto more lines.
struct KitChoices<Value: Hashable>: View {
    let items: [(value: Value, title: String)]
    @Binding var selection: Value
    var identifier: String
    var enabled: (Value) -> Bool = { _ in true }

    var body: some View {
        KitFlow(spacing: 8) {
            ForEach(items.indices, id: \.self) { i in
                let item = items[i]
                Chip(title: item.title, selected: item.value == selection, identifier: "\(identifier)-\(item.value)") { selection = item.value }
                    .disabled(!enabled(item.value))
                    .opacity(enabled(item.value) ? 1 : 0.4)
            }
        }
    }
}

/// A row of chips that scrolls sideways (home filters).
struct KitChipRow<Content: View>: View {
    @ViewBuilder var content: () -> Content

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 8) { content() }.padding(.horizontal, 16)
        }
    }
}

/// Wraps its children onto lines (chips).
struct KitFlow: Layout {
    var spacing: CGFloat = 8

    func sizeThatFits(proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) -> CGSize {
        let width = proposal.width ?? .infinity
        var x: CGFloat = 0, y: CGFloat = 0, line: CGFloat = 0, widest: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > 0 && x + size.width > width { y += line + spacing; x = 0; line = 0 }
            x += size.width + spacing
            line = max(line, size.height)
            widest = max(widest, x - spacing)
        }
        return CGSize(width: proposal.width ?? widest, height: y + line)
    }

    func placeSubviews(in bounds: CGRect, proposal: ProposedViewSize, subviews: Subviews, cache: inout ()) {
        var x = bounds.minX, y = bounds.minY, line: CGFloat = 0
        for view in subviews {
            let size = view.sizeThatFits(.unspecified)
            if x > bounds.minX && x + size.width > bounds.maxX { y += line + spacing; x = bounds.minX; line = 0 }
            view.place(at: CGPoint(x: x, y: y), proposal: ProposedViewSize(size))
            x += size.width + spacing
            line = max(line, size.height)
        }
    }
}

/// View modes are segmented controls (native).
struct KitSegments<Value: Hashable>: View {
    let items: [(value: Value, title: String)]
    @Binding var selection: Value
    var identifier: String
    /// Identifiers of the segments themselves (same order as `items`), when tests or tools address them.
    var segmentIdentifiers: [String] = []

    var body: some View {
        Picker("", selection: $selection) {
            ForEach(items.indices, id: \.self) { i in
                Text(items[i].title).tag(items[i].value)
                    .accessibilityIdentifier(segmentIdentifiers.indices.contains(i) ? segmentIdentifiers[i] : "")
            }
        }
        .pickerStyle(.segmented)
        .labelsHidden()
        .accessibilityIdentifier(identifier)
    }
}

// MARK: Rows and fields

/// A setting: title, optional subtitle, a trailing control (a switch by default).
struct KitOption<Control: View>: View {
    let title: String
    var subtitle = ""
    @ViewBuilder var control: () -> Control

    var body: some View {
        HStack(spacing: 12) {
            VStack(alignment: .leading, spacing: 2) {
                Text(title).font(.body).foregroundStyle(Theme.text)
                if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(Theme.sub) }
            }
            Spacer(minLength: 8)
            control()
        }
        .frame(minHeight: 52)
    }
}

/// A switch row.
struct KitSwitch: View {
    let title: String
    var subtitle = ""
    @Binding var isOn: Bool
    var identifier: String

    var body: some View {
        KitOption(title: title, subtitle: subtitle) {
            Toggle("", isOn: $isOn).labelsHidden().tint(Theme.accent).accessibilityIdentifier(identifier)
        }
    }
}

/// A slider with its name and value.
struct KitSlider: View {
    let title: String
    @Binding var value: Double
    var range: ClosedRange<Double> = 0...100
    var format: (Double) -> String = { "\(Int($0)) %" }
    var identifier: String

    var body: some View {
        VStack(spacing: 8) {
            HStack {
                Text(title).font(.system(size: 14))
                Spacer()
                Text(format(value)).font(.system(size: 14, weight: .semibold))
            }
            Slider(value: $value, in: range).tint(Theme.accent).accessibilityIdentifier(identifier)
        }
    }
}

/// A text field 52 on the surface, with the extension shown after the name.
struct KitField: View {
    @Binding var text: String
    var suffix = ""
    var placeholder = ""
    var identifier: String

    var body: some View {
        HStack(spacing: 0) {
            TextField(placeholder, text: $text)
                .font(.body)
                .fixedSize(horizontal: !suffix.isEmpty, vertical: false)
                .accessibilityIdentifier(identifier)
            if !suffix.isEmpty {
                Text(suffix).font(.body).foregroundStyle(Theme.sub)
                Spacer(minLength: 0)
            }
        }
        .padding(.horizontal, 12)
        .frame(height: Theme.touch)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
    }
}

/// A small label above a group of a sheet.
struct KitLabel: View {
    let text: String
    var body: some View { Text(text).font(.footnote).foregroundStyle(Theme.sub).frame(maxWidth: .infinity, alignment: .leading) }
}

/// A navigation row on the surface: leading icon, small caption, value, chevron.
struct KitNavRow<Lead: View>: View {
    let caption: String
    let value: String
    var identifier: String
    @ViewBuilder var lead: () -> Lead
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 14) {
                lead()
                VStack(alignment: .leading, spacing: 0) {
                    Text(caption).font(.caption).foregroundStyle(Theme.sub)
                    Text(value).font(.body).foregroundStyle(Theme.text).lineLimit(1)
                }
                Spacer(minLength: 0)
                KitIcon(name: "next", side: 16).foregroundStyle(Theme.dim)
            }
            .padding(.leading, 14).padding(.trailing, 12)
            .frame(minHeight: 52)
            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(identifier)
    }
}

/// A row of a bottom sheet: icon, title, optional subtitle; destructive in red.
struct KitSheetRow: View {
    let symbol: String
    let title: String
    var subtitle = ""
    var danger = false
    var identifier: String
    let action: () -> Void

    var body: some View {
        Button(action: action) {
            HStack(spacing: 16) {
                KitIcon(name: symbol).foregroundStyle(danger ? Theme.danger : Theme.accentText)
                VStack(alignment: .leading, spacing: 2) {
                    Text(title).font(.body)
                    if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(Theme.sub) }
                }
                Spacer(minLength: 0)
            }
            .foregroundStyle(danger ? Theme.danger : Theme.text)
            .frame(minHeight: 52)
            .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .accessibilityIdentifier(identifier)
    }
}

/// Quick actions at the top of a sheet (at most four): icon tiles (rounded rectangles, radius 14) with a name.
struct KitQuickActions: View {
    let items: [KitAction]

    var body: some View {
        HStack(spacing: 0) {
            ForEach(items.prefix(4)) { item in
                Button(action: item.action) {
                    VStack(spacing: 6) {
                        KitIcon(name: item.symbol).foregroundStyle(Theme.accentText)
                            .frame(maxWidth: .infinity).frame(height: 52)
                            .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
                        Text(item.label).font(.caption).lineLimit(1)
                    }
                    .padding(.horizontal, 4)
                    .foregroundStyle(item.kind == .on ? Theme.accentText : Theme.text)
                    .frame(maxWidth: .infinity)
                }
                .buttonStyle(.plain)
                .accessibilityIdentifier(item.identifier)
            }
        }
        .padding(.vertical, 4)
    }
}

/// A section heading (Apple: title 3 semibold in the label colour), optional trailing control.
struct SectionHeader<Trailing: View>: View {
    let title: String
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack {
            Text(title).font(.title3.weight(.semibold)).foregroundStyle(Theme.text).accessibilityAddTraits(.isHeader)
            Spacer()
            trailing()
        }
        .padding(.top, 18).padding(.bottom, 8)
    }
}

/// The coloured file type badge (W, X, P, PDF, MD, TXT…).
struct KitFileType: View {
    let ext: String
    var side: CGFloat = 40

    var body: some View {
        let type = Theme.fileType(ext)
        Text(type.text)
            .font(.system(size: type.text.count == 1 ? side * 0.375 : (type.text.count <= 3 ? side * 0.275 : side * 0.225), weight: .bold))
            .foregroundStyle(.white)
            .frame(width: side, height: side)
            .background(type.color, in: RoundedRectangle(cornerRadius: side * 0.25, style: .continuous))
            .accessibilityHidden(true)
    }
}

/// A folder in the accent colour on the surface.
struct KitFolderIcon: View {
    var side: CGFloat = 40
    var body: some View {
        KitIcon(name: "folder.fill", side: side * 0.6).foregroundStyle(Theme.accent.opacity(0.85))
            .frame(width: side, height: side)
            .background(Theme.on, in: RoundedRectangle(cornerRadius: side * 0.25, style: .continuous))
            .accessibilityHidden(true)
    }
}

// MARK: Overlays

/// Bottom sheet content: title 20 semibold + close, the content, at most one primary button at the bottom.
/// Present it with `.sheet` and `.kitSheet(detents)`.
struct KitSheet<Content: View>: View {
    let title: String
    var primary: String? = nil
    var primaryIdentifier = "sheet-primary"
    var primaryEnabled = true
    var scrolls = true
    var closeIdentifier = "format-close"
    let close: () -> Void
    var action: () -> Void = {}
    @ViewBuilder var content: () -> Content

    var body: some View {
        VStack(spacing: 14) {
            HStack {
                Text(title).font(.title3.weight(.semibold)).foregroundStyle(Theme.text).accessibilityAddTraits(.isHeader)
                Spacer()
                // Apple sheets close with a small round grey button.
                Button(action: close) {
                    KitIcon(name: "close", side: 14).foregroundStyle(Theme.sub)
                        .frame(width: 30, height: 30).background(Theme.fill, in: Circle())
                        .frame(width: Theme.touch, height: Theme.touch).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("close"))
                .accessibilityIdentifier(closeIdentifier)
                .padding(.trailing, -8)
            }
            .frame(height: 40)
            if scrolls {
                ScrollView { VStack(spacing: 14) { content() }.frame(maxWidth: .infinity, alignment: .leading) }
                    .scrollBounceBehavior(.basedOnSize)
            } else {
                VStack(spacing: 14) { content() }.frame(maxWidth: .infinity, alignment: .leading)
                Spacer(minLength: 0)
            }
            if let primary {
                KitPrimaryButton(title: primary, identifier: primaryIdentifier, enabled: primaryEnabled, action: action)
            }
        }
        .padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 16)
        .foregroundStyle(Theme.text)
    }
}

extension View {
    /// The sheet presentation of the kit: detents, the drag handle, the system's corners and background.
    func kitSheet(_ detents: Set<PresentationDetent> = [.medium, .large]) -> some View {
        self.presentationDetents(detents)
            .presentationDragIndicator(.visible)
    }
}

/// The context bar of text buttons above a selected text or object (Apple's edit menu look: material, radius 10).
struct KitContextBar: View {
    let items: [(title: String, identifier: String, action: () -> Void)]

    var body: some View {
        HStack(spacing: 0) {
            ForEach(items.indices, id: \.self) { i in
                Button(items[i].title, action: items[i].action)
                    .font(.subheadline)
                    .padding(.horizontal, 12)
                    .frame(height: 40)
                    .accessibilityIdentifier(items[i].identifier)
                if i < items.count - 1 { Rectangle().fill(Theme.line).frame(width: 0.5, height: 22) }
            }
        }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.text)
        .padding(.horizontal, 2)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        .shadow(color: .black.opacity(0.18), radius: 10, y: 3)
    }
}

/// A toast card (Apple system: material, radius 14) with an optional action (Undo).
struct KitToast: View {
    let text: String
    var action: String? = nil
    var identifier = "toast"
    var perform: () -> Void = {}

    var body: some View {
        HStack {
            Text(text).font(.subheadline).frame(maxWidth: .infinity, alignment: .leading)
            if let action {
                Button(action, action: perform).font(.subheadline.weight(.semibold))
                    .foregroundStyle(Theme.accentText).padding(.horizontal, 12).frame(height: 40)
                    .accessibilityIdentifier("\(identifier)-action")
            }
        }
        .foregroundStyle(Theme.text)
        .padding(.leading, 16).padding(.trailing, 8)
        .frame(minHeight: 48)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.16), radius: 12, y: 4)
        .padding(.horizontal, 16)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier(identifier)
    }
}

/// The page hint (page 2 of 7) at the bottom left of a reading view: a small material tag.
struct KitPageHint: View {
    let text: String
    var identifier = "page-count"

    var body: some View {
        Text(text).font(.system(size: 13).monospacedDigit())
            .foregroundStyle(Theme.text)
            .padding(.horizontal, 10).frame(height: 28)
            .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.tagRadius + 2, style: .continuous))
            .accessibilityIdentifier(identifier)
    }
}

/// An inline notice under the app bar: a card (radius 14), text, accent text-button actions.
struct KitBanner: View {
    let text: String
    var actions: [(title: String, identifier: String, action: () -> Void)] = []

    var body: some View {
        VStack(alignment: .leading, spacing: 4) {
            Text(text).font(.subheadline).lineSpacing(2).padding(.trailing, 8)
            if !actions.isEmpty {
                HStack(spacing: 4) {
                    Spacer()
                    ForEach(actions.indices, id: \.self) { i in
                        Button(actions[i].title, action: actions[i].action).font(.subheadline.weight(.semibold)).foregroundStyle(Theme.accentText)
                            .padding(.horizontal, 12).frame(height: 40).accessibilityIdentifier(actions[i].identifier)
                    }
                }
            }
        }
        .buttonStyle(.plain)
        .foregroundStyle(Theme.text)
        .padding(.leading, 16).padding(.trailing, 8).padding(.top, 12).padding(.bottom, 6)
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.cardRadius, style: .continuous))
        .padding(.horizontal, 12).padding(.vertical, 8)
        // A container: its action buttons keep their own identifiers.
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("banner")
    }
}

// MARK: Colours

/// Colour swatches (text colour, highlight, fill). `nil` is "none / automatic".
struct SwatchRow: View {
    let colors: [String?]
    let selected: String?
    var identifier: String
    var size: CGFloat = 32
    let pick: (String?) -> Void

    var body: some View {
        ScrollView(.horizontal, showsIndicators: false) {
            HStack(spacing: 12) {
                ForEach(colors.indices, id: \.self) { i in
                    let value = colors[i]
                    let isOn = (value?.uppercased() ?? "") == (selected?.uppercased() ?? "")
                    Button { pick(value) } label: {
                        ZStack {
                            Circle().fill(value.flatMap { Color(hex: $0) } ?? Color.white)
                            if value == nil {
                                Path { p in p.move(to: CGPoint(x: size * 0.25, y: size * 0.75)); p.addLine(to: CGPoint(x: size * 0.75, y: size * 0.25)) }
                                    .stroke(Color.red, lineWidth: 1.5)
                            }
                            // A hairline in the separator colour keeps black and white swatches visible in both themes.
                            Circle().stroke(Theme.line2, lineWidth: 1)
                        }
                        .frame(width: size, height: size)
                        .padding(2)
                        .overlay(Circle().stroke(isOn ? Theme.accent : .clear, lineWidth: 2))
                        .frame(width: Theme.touch, height: Theme.touch)
                    }
                    .buttonStyle(.plain)
                    .accessibilityLabel(value ?? tr("mob_none"))
                    .accessibilityAddTraits(isOn ? .isSelected : [])
                    // "fill-FFF2CC", "fill-none": by colour, so tests and tools do not depend on the order.
                    .accessibilityIdentifier("\(identifier)-" + (value.map { $0.replacingOccurrences(of: "#", with: "").uppercased() } ?? "none"))
                }
            }
        }
    }

    static let text: [String?] = [nil, "#1B1C1F", "#6B7280", "#D33A2C", "#E8710A", "#188038", "#2B6CDF", "#8430CE"]
    static let highlight: [String?] = [nil, "#FDE68A", "#B9F6CA", "#BBDEFB", "#F8BBD0", "#FFE0B2", "#E0E0E0", "#D1C4E9"]
}

// MARK: Save As

/// One format of the Save As sheet.
struct KitFormat: Hashable {
    let ext: String
    let title: String
}

/// The one Save As sheet of every app: file name, "Format" chips, the app's options, the folder row and "Save".
/// Save As converts formats; there is no Export.
struct KitSaveAsSheet<Options: View>: View {
    @State var name: String
    let formats: [KitFormat]
    @State var format: String
    var folder: String
    var pickFolder: () -> Void = {}
    let close: () -> Void
    let save: (_ name: String, _ ext: String) -> Void
    @ViewBuilder var options: (_ ext: String) -> Options

    var body: some View {
        KitSheet(title: tr("mob_save_as_title"), primary: tr("text_save"), primaryIdentifier: "save-confirm",
                 primaryEnabled: !name.trimmingCharacters(in: .whitespaces).isEmpty, closeIdentifier: "save-cancel", close: close,
                 action: { save(name.trimmingCharacters(in: .whitespaces), format) }) {
            KitField(text: $name, suffix: "." + format, identifier: "save-name")
            KitLabel(text: tr("mob_format_label"))
            KitChoices(items: formats.map { ($0.ext, $0.title) }, selection: $format, identifier: "save")
            options(format)
            KitNavRow(caption: tr("mob_folder"), value: folder, identifier: "save-folder", lead: { KitFolderIcon(side: 32) }, action: pickFolder)
        }
    }
}
