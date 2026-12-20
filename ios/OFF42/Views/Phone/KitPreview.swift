import SwiftUI

/// The canvas page "Стиль" built from the kit itself (KitBars, KitControls, KitOverlays, KitMedia), so the owner can
/// compare the components with the mockups. Debug screen: launch with `-OFF42KitPreview YES` (and `-OFF42KitPage
/// controls|overlays|media` to start on another page).
struct KitPreview: View {
    let app: KitApp
    @State private var page = UserDefaults.standard.string(forKey: "OFF42KitPage") ?? "bars"

    var body: some View {
        KitScope(app: app) {
            NavigationStack {
                VStack(spacing: 0) {
                    KitSegments(items: [("bars", "Bars"), ("controls", "Controls"), ("overlays", "Overlays"), ("media", "Media")],
                                selection: $page, identifier: "kit-page")
                        .padding(.horizontal, 16).padding(.vertical, 6)
                    switch page {
                    case "controls": KitControlsPage()
                    case "overlays": KitOverlaysPage()
                    case "media": KitMediaPage()
                    default: KitBarsPage()
                    }
                }
                .background(Theme.background)
                .toolbar(.hidden, for: .navigationBar)
            }
        }
    }
}

private struct KitCaption: View {
    let text: String
    var body: some View {
        Text(text).font(.footnote.weight(.semibold)).foregroundStyle(Theme.sub)
            .frame(maxWidth: .infinity, alignment: .leading).padding(.horizontal, 16).padding(.top, 18).padding(.bottom, 8)
    }
}

/// A bar drawn as it appears in the navigation bar (title left, icons right), for the preview only.
private struct BarSample<Trailing: View>: View {
    let nav: KitNav
    let title: String
    var subtitle = ""
    var tinted = false
    @ViewBuilder var trailing: () -> Trailing

    var body: some View {
        HStack(spacing: 2) {
            if nav == .done {
                // Edit mode ends with the word Done in the accent (as KitAppBar draws it).
                Text(nav.label).font(.body.weight(.semibold)).foregroundStyle(Theme.accentText)
                    .padding(.horizontal, 8).frame(minHeight: Theme.touch)
            } else if nav != .none {
                IconButton(symbol: nav.symbol, label: nav.label, identifier: "sample-nav", side: nav == .back ? 24 : 22,
                           tint: tinted ? Theme.onText : Theme.accentText) {}
            }
            VStack(alignment: .leading, spacing: 1) {
                Text(title).font(.headline).lineLimit(1).foregroundStyle(tinted ? Theme.onText : Theme.text)
                if !subtitle.isEmpty { Text(subtitle).font(.caption).foregroundStyle(Theme.sub) }
            }
            .padding(.leading, 4)
            Spacer(minLength: 0)
            trailing()
        }
        .padding(.horizontal, 4)
        .frame(height: Theme.appBar)
        .background(tinted ? AnyShapeStyle(Theme.on) : AnyShapeStyle(.bar))
        .overlay(alignment: .bottom) { if !tinted { Rectangle().fill(Theme.line).frame(height: 0.5) } }
    }
}

private struct KitBarsPage: View {
    @State private var query = ""
    @State private var find = "поставк"
    @State private var chip = "all"

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                KitCaption(text: "Home of every app")
                KitHomeHeader(text: $query, placeholder: "Search by name and text", layoutSymbol: "list", layoutLabel: "List", menu: {}, layout: {},
                              create: {}, createLabel: "New", title: "Documents")
                    .padding(.horizontal, 16)
                KitChipRow {
                    ForEach(["All", "Word", "Markdown", "Text"], id: \.self) { t in
                        Chip(title: t, selected: chip == t.lowercased(), identifier: "kit-chip-\(t)") { chip = t.lowercased() }
                    }
                }
                .padding(.top, 12)
                KitCaption(text: "Viewing a file")
                BarSample(nav: .back, title: "Supply contract No. 14/12", subtitle: "Word · 248 KB") {
                    IconButton(symbol: "search", label: "Find", identifier: "kit-find") {}
                    IconButton(symbol: "comment", label: "Comments", identifier: "kit-comments") {}
                    KitMore {}
                }
                KitCaption(text: "Edit mode: the word Done at the left")
                BarSample(nav: .done, title: "Supply contract No. 14/12") {
                    IconButton(symbol: "undo", label: "Undo", identifier: "kit-undo") {}
                    IconButton(symbol: "redo", label: "Redo", identifier: "kit-redo") {}
                    KitMore {}
                }
                KitCaption(text: "Several selected")
                BarSample(nav: .close, title: "Selected: 3", tinted: true) {
                    IconButton(symbol: "checkCircle", label: "Select all", identifier: "kit-all", tint: Theme.onText) {}
                    KitMore(tint: Theme.onText) {}
                }
                KitCaption(text: "Search")
                KitSearchBar(text: $find, placeholder: "Find", count: "2 of 9", steps: true, autofocus: false, close: {})
                KitCaption(text: "Strip above the keyboard")
                KitToolStrip {
                    KitFormatTool {}
                    KitTool(symbol: "plus", label: "Insert", identifier: "kit-insert") {}
                    KitStripSeparator()
                    KitLetterTool(letter: "B", label: "Bold", identifier: "kit-bold", font: .system(size: 18, weight: .heavy), on: true) {}
                    KitLetterTool(letter: "I", label: "Italic", identifier: "kit-italic", font: .custom("Georgia", size: 18).italic()) {}
                    KitTool(symbol: "bulletList", label: "Bullets", identifier: "kit-bullets") {}
                    KitTool(symbol: "numberedList", label: "Numbers", identifier: "kit-numbers") {}
                    KitTool(symbol: "checkCircle", label: "Tasks", identifier: "kit-tasks") {}
                }
                KitCaption(text: "Floating tool dock")
                KitActionBar(items: [
                    KitAction(symbol: "share", label: "Share", identifier: "kit-a1") {},
                    KitAction(symbol: "folder", label: "Move", identifier: "kit-a2") {},
                    KitAction(symbol: "copy", label: "Copy", identifier: "kit-a3") {},
                    KitAction(symbol: "sign", label: "Sign", identifier: "kit-a4", kind: .on) {},
                    KitAction(symbol: "trash", label: "Delete", identifier: "kit-a5", kind: .danger) {},
                ])
            }
        }
        .accessibilityIdentifier("kit-bars")
    }
}

private struct KitControlsPage: View {
    @State private var format = "pdf"
    @State private var mode = "view"
    @State private var password = true
    @State private var quality = 85.0
    @State private var name = "Supply contract"
    @State private var color: String? = "#2B6CDF"

    var body: some View {
        ScrollView {
            VStack(spacing: 0) {
                KitCaption(text: "Main action of the screen")
                HStack(spacing: 0) {
                    Spacer()
                    KitFAB(symbol: "scanner", title: "Scan", identifier: "kit-fab-scan") {}.padding(.bottom, -24)
                }
                .padding(.bottom, 8)
                KitCaption(text: "Step and sheet buttons")
                VStack(spacing: 10) {
                    HStack(spacing: 10) {
                        KitSecondaryButton(title: "Back", identifier: "kit-back") {}
                        KitPrimaryButton(title: "Next", identifier: "kit-next") {}
                    }
                    KitPrimaryButton(title: "Save", identifier: "kit-save") {}
                }
                .padding(.horizontal, 16)
                KitCaption(text: "Choices are rounded buttons")
                KitChoices(items: [("pdf", "PDF"), ("docx", "Word (DOCX)"), ("odt", "ODT"), ("md", "Markdown"), ("txt", "Text")],
                           selection: $format, identifier: "kit-format")
                    .padding(.horizontal, 16)
                KitCaption(text: "View modes are segments")
                KitSegments(items: [("view", "Preview"), ("text", "Text")], selection: $mode, identifier: "kit-mode").padding(.horizontal, 16)
                KitCaption(text: "Setting")
                VStack(spacing: 4) {
                    KitSwitch(title: "Protect with a password", subtitle: "The file opens only with the password", isOn: $password, identifier: "kit-switch")
                    KitSlider(title: "Quality", value: $quality, identifier: "kit-slider")
                }
                .padding(.horizontal, 16)
                KitCaption(text: "Field and navigation")
                VStack(spacing: 10) {
                    KitField(text: $name, suffix: ".pdf", identifier: "kit-field")
                    KitNavRow(caption: "Folder", value: "Documents", identifier: "kit-folder", lead: { KitFolderIcon(side: 32) }) {}
                }
                .padding(.horizontal, 16)
                KitCaption(text: "Colours")
                SwatchRow(colors: ["#1B1C1F", "#D33A2C", "#E8710A", "#188038", "#2B6CDF", "#8430CE"], selected: color, identifier: "kit-color") { color = $0 }
                    .padding(.horizontal, 12)
            }
            .padding(.bottom, 24)
        }
        .accessibilityIdentifier("kit-controls")
    }
}

private struct KitOverlaysPage: View {
    @State private var sheet = true
    @State private var level = "normal"
    @State private var hidden = true

    var body: some View {
        ZStack(alignment: .bottom) {
            VStack(alignment: .leading, spacing: 0) {
                ZStack(alignment: .topLeading) {
                    Theme.desk
                    Text("The Supplier undertakes to deliver the goods, and the Buyer to ")
                        .foregroundColor(Theme.pageText)
                    + Text("accept and pay for").foregroundColor(Theme.pageText)
                    + Text(" them.").foregroundColor(Theme.pageText)
                }
                .font(.system(size: 16)).lineSpacing(6)
                .frame(height: 150, alignment: .topLeading)
                .padding(.horizontal, 20).padding(.vertical, 16)
                .background(Theme.page, in: RoundedRectangle(cornerRadius: 4, style: .continuous))
                .padding(12)
                .background(Theme.desk)
                .overlay(alignment: .bottomLeading) {
                    KitContextBar(items: [("Cut", "kit-cut", {}), ("Copy", "kit-copy", {}), ("Paste", "kit-paste", {}), ("Select", "kit-select", {})])
                        .padding(.leading, 22).padding(.bottom, 24)
                }
                Text("The edit menu above a selection: actions on the text or object.").font(.footnote).foregroundStyle(Theme.sub)
                    .padding(.horizontal, 16).padding(.top, 6)
                HStack {
                    Spacer()
                    KitMore {
                        Button {} label: { Label("Save As…", suite: "download") }
                        Button {} label: { Label("Share", suite: "share") }
                        Divider()
                        Button(role: .destructive) {} label: { Label("Delete", suite: "trash") }
                    }
                }
                .padding(.horizontal, 16)
                Text("More in the app bar opens the menu. Delete is always red and last.").font(.footnote).foregroundStyle(Theme.sub)
                    .padding(.horizontal, 16)
                Spacer()
            }
            KitToast(text: "Ticked: “Print the waybills”", action: "Undo").padding(.bottom, 340)
        }
        .background(Theme.background)
        .sheet(isPresented: $sheet) {
            KitSheet(title: "Bottom sheet", primary: "Apply", primaryIdentifier: "kit-apply", scrolls: false, close: { sheet = false }) {
                KitLabel(text: "Every sheet: grabber, title, round close button, one main button at the bottom.")
                KitChoices(items: [("better", "Better"), ("normal", "Normal"), ("smaller", "Smaller")], selection: $level, identifier: "kit-level")
                KitSwitch(title: "Remove hidden data", isOn: $hidden, identifier: "kit-hidden")
            }
            .kitSheet([.height(330)])
            .interactiveDismissDisabled()
            .presentationBackgroundInteraction(.enabled)
        }
        .accessibilityIdentifier("kit-overlays")
    }
}

private struct KitMediaPage: View {
    var body: some View {
        ZStack(alignment: .bottom) {
            Color.black.ignoresSafeArea()
            VStack(spacing: 0) {
                BarSample(nav: .back, title: "IMG_2041.HEIC", subtitle: "Yesterday, 19:42") {
                    IconButton(symbol: "share", label: "Share", identifier: "kit-m-share") {}
                    KitMore {}
                }
                Spacer()
                LinearGradient(colors: [Color(rgb: 0xF2994A), Color(rgb: 0xEB5757), Color(rgb: 0x2D3561)], startPoint: .top, endPoint: .bottom)
                    .frame(height: 293)
                Text("Photos, camera and slide shows: the same parts on the dark palette, in any theme.")
                    .font(.subheadline).foregroundStyle(Theme.sub).padding(16)
                Spacer()
                KitActionBar(items: [
                    KitAction(symbol: "adjust", label: "Edit", identifier: "kit-m1") {},
                    KitAction(symbol: "pen", label: "Markup", identifier: "kit-m2") {},
                    KitAction(symbol: "scanText", label: "Text", identifier: "kit-m3") {},
                    KitAction(symbol: "info", label: "Info", identifier: "kit-m4") {},
                    KitAction(symbol: "trash", label: "Delete", identifier: "kit-m5", kind: .danger) {},
                ])
            }
        }
        .environment(\.colorScheme, .dark)
        .accessibilityIdentifier("kit-media")
    }
}
