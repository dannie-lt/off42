import SwiftUI

/// XLS42 on a phone (Apple system): the formula bar, the sheets as rounded-rectangle tabs under it with "+" (rename
/// and delete on a long press; at the top, as in Numbers), the grid with frozen headers and range handles, the sum and
/// average of the selection, and a floating dock of labelled tools (Format, Insert, Sum, Sort, Filter, Chart); Freeze
/// is in More.
struct SheetScreen: View {
    @Environment(AppModel.self) private var model
    @Environment(\.horizontalSizeClass) private var sizeClass
    let file: OpenedFile
    let workbook: Workbook
    let controller: SheetController
    @State private var formatting = false
    @State private var filtering = false
    @State private var charting = false
    @State private var tabMenu: Int?
    @State private var renaming: Int?
    @State private var newName = ""
    @State private var deleting: Int?
    @State private var inputFocused = false

    @State private var csvDismissed = false
    @State private var savingXlsx = false
    @State private var inspector = true
    @State private var inspectorTab = 0
    @State private var noSidebar = false

    var body: some View {
        if controller.unsupported {
            FileDetailView(file: file)
        } else {
            screen
                .sheet(isPresented: $savingXlsx) {
                    PhoneSaveAs(file: model.files.first { $0.id == file.id } ?? file, initialFormat: "xlsx") { savingXlsx = false }
                }
        }
    }

    private var screen: some View {
        Group {
            if sizeClass == .regular { wideScreen } else { phoneScreen }
        }
        .task(id: file.bytes) { await controller.load(file, model: model) }
        .onChange(of: controller.editingInput) { _, editing in inputFocused = editing }
        .onChange(of: inputFocused) { _, focused in if !focused && controller.editingInput { controller.commitInput(move: false) } }
        .onDisappear { if controller.hasPendingChanges { Task { await controller.flush() } } }
        .sheet(isPresented: $formatting) {
            CellFormatSheet(controller: controller).presentationDetents([.height(380), .large]).presentationDragIndicator(.visible)
        }
        .sheet(isPresented: $filtering) {
            SheetFilterSheet(controller: controller) { filtering = false }.kitSheet([.medium, .large])
        }
        .sheet(isPresented: $charting) {
            SheetChartSheet(controller: controller, chart: nil) { charting = false }.kitSheet([.height(330)])
        }
        .sheet(isPresented: Binding(get: { controller.selectedChart != nil && !controller.readOnly },
                                    set: { if !$0 { controller.selectedChart = nil } })) {
            SheetChartSheet(controller: controller, chart: controller.sheet.charts.first { $0.id == controller.selectedChart }) {
                controller.selectedChart = nil
            }
            .kitSheet([.height(400)])
        }
        .sheet(isPresented: Binding(get: { tabMenu != nil }, set: { if !$0 { tabMenu = nil } })) {
            if let i = tabMenu {
                SheetTabSheet(controller: controller, sheet: i, rename: {
                    newName = controller.sheets.indices.contains(i) ? controller.sheets[i] : ""
                    renaming = i
                }, delete: { deleting = i }, close: { tabMenu = nil })
                .kitSheet([.medium])
            }
        }
        .alert(tr("sheet_rename"), isPresented: Binding(get: { renaming != nil }, set: { if !$0 { renaming = nil } })) {
            TextField(tr("sheet_name"), text: $newName).accessibilityIdentifier("sheet-rename-field")
            Button(tr("done")) { if let i = renaming { controller.renameSheet(i, to: newName) }; renaming = nil }
                .accessibilityIdentifier("sheet-rename-done")
            Button(tr("cancel"), role: .cancel) { renaming = nil }
        }
        .confirmationDialog(tr("sheet_delete"), isPresented: Binding(get: { deleting != nil }, set: { if !$0 { deleting = nil } }),
                            titleVisibility: .visible) {
            Button(tr("sheet_delete"), role: .destructive) { if let i = deleting { controller.deleteSheet(i) }; deleting = nil }
                .accessibilityIdentifier("sheet-delete-confirm")
        } message: {
            Text(tr("sheet_delete_confirm", deleting.map { controller.sheets.indices.contains($0) ? controller.sheets[$0] : "" } ?? ""))
        }
    }

    // MARK: TabXls (regular width)

    private var look: CellLook { controller.sheet.looks[controller.selection.anchor] ?? CellLook() }

    private var wideScreen: some View {
        VStack(spacing: 0) {
            TabletBar(file: file, sidebar: $noSidebar, hasSidebar: false, canUndo: controller.canUndo, canRedo: controller.canRedo,
                      undo: { controller.history(undo: true) }, redo: { controller.history(undo: false) },
                      back: { Task { if await controller.flush() { model.requestClose(file) } } }) {
                if !controller.readOnly {
                    TabletPill(title: NumberKind.of(controller.sheet.formats[controller.selection.anchor] ?? "").title, identifier: "tab-number-format") {
                        ForEach(NumberKind.allCases) { kind in
                            Button(kind.title) { CellFormatSheet.apply(kind, controller: controller) }.accessibilityIdentifier("tab-number-\(kind.rawValue)")
                        }
                    }
                    TabletTool(symbol: "bold", label: tr("text_bold"), identifier: "tab-bold", on: look.bold) { controller.textStyle("bold", !look.bold) }
                    TabletTool(symbol: "italic", label: tr("text_italic"), identifier: "tab-italic", on: look.italic) { controller.textStyle("italic", !look.italic) }
                    TabletTool(symbol: "underline", label: tr("text_underline"), identifier: "tab-underline", on: look.underline) {
                        controller.textStyle("underline", !look.underline)
                    }
                }
            } trailing: {
                MoreMenu(file: file, sheet: controller.index, flush: { await controller.flush() }) {
                    moreItems
                }
                IconButton(symbol: "inspector", label: tr("editor_inspector"), identifier: "inspector-toggle", selected: inspector) {
                    withAnimation(.snappy) { inspector.toggle() }
                }
            }
            HStack(spacing: 0) {
                VStack(spacing: 0) {
                    if let reason = controller.reason {
                        Text(reason).font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                            .padding(.horizontal, 12).padding(.vertical, 6).background(Theme.surface)
                            .accessibilityIdentifier("sheet-note")
                    }
                    csvBanner
                    formulaBar
                    sheetTabs
                    SheetGridRepresentable(controller: controller)
                        .frame(maxWidth: .infinity, maxHeight: .infinity)
                        .overlay(alignment: .top) { lineBar }
                    if inputFocused {
                        FormulaAssist(text: controller.input) { name in
                            controller.insertFunction(name)
                        }
                    }
                    if !controller.readOnly && !inputFocused { dock }
                }
                if inspector && !controller.readOnly {
                    TabletInspector(tabs: [(0, tr("xls_tab_number")), (1, tr("mob_cell")), (2, tr("mob_sheet"))], tab: $inspectorTab,
                                    identifier: "cell-tab") {
                        let page = CellFormatSheet(controller: controller)
                        Text(controller.selection.text).font(.footnote.monospaced()).foregroundStyle(Theme.sub)
                            .accessibilityIdentifier("inspector-range")
                        switch inspectorTab {
                        case 0: page.number
                        case 1:
                            page.text
                            KitLabel(text: tr("xls_tab_fill"))
                            SwatchRow(colors: [nil] + CellFormatPage.fills, selected: nil, identifier: "fill") { controller.textStyle("background", $0 ?? "#FFFFFF") }
                            KitLabel(text: tr("xls_tab_borders"))
                            page.borders
                        default:
                            KitLabel(text: tr("sheet_name"))
                            Text(controller.sheets.indices.contains(controller.index) ? controller.sheets[controller.index] : "")
                                .font(.headline).accessibilityIdentifier("inspector-sheet-name")
                            Button(tr("sheet_rename")) { newName = controller.sheets[controller.index]; renaming = controller.index }
                                .frame(minHeight: 44)
                                .accessibilityIdentifier("inspector-sheet-rename")
                        }
                    }
                    .tint(Theme.accent)
                }
            }
            let summary = controller.summary
            TabletStatus(leading: summary.map { tr("mob_average", Self.number($0.average)) + " · " + tr("mob_cells_n", controller.selection.count) }
                            ?? controller.selection.text,
                         trailing: summary.map { tr("mob_sum", Self.number($0.sum)) } ?? "")
        }
        .background(Theme.background)
        .toolbar(.hidden, for: .navigationBar)
        // Panels open by themselves only when there is room beside the page (a narrow Split View pane, a forced
        // test width); the toggles in the bar still show them.
        .onGeometryChange(for: Bool.self, of: { $0.size.width >= 760 }) { inspector = $0 }
    }

    // MARK: Phone

    /// XlsCsv: a CSV opens as a table; the banner says what CSV keeps and offers XLSX (at both widths).
    @ViewBuilder
    private var csvBanner: some View {
        if ["csv", "tsv"].contains(file.ext.lowercased()) && !csvDismissed {
            KitBanner(text: tr("mob_csv_banner"), actions: [
                (tr("mob_save_as_xlsx"), "csv-save-xlsx", { Task { if await controller.flush() { savingXlsx = true } } }),
                (tr("close"), "csv-banner-close", { csvDismissed = true }),
            ])
        }
    }

    private var phoneScreen: some View {
        VStack(spacing: 0) {
            if let reason = controller.reason {
                Text(reason).font(.footnote).foregroundStyle(.secondary).frame(maxWidth: .infinity, alignment: .leading)
                    .padding(.horizontal, 12).padding(.vertical, 6).background(Theme.surface)
                    .accessibilityIdentifier("sheet-note")
            }
            csvBanner
            formulaBar
            sheetTabs
            SheetGridRepresentable(controller: controller)
                .frame(maxWidth: .infinity, maxHeight: .infinity)
                .overlay(alignment: .top) { lineBar }
            if inputFocused {
                FormulaAssist(text: controller.input) { name in
                    controller.insertFunction(name)
                }
            }
            if let summary = controller.summary {
                // The selection totals: a status line under the grid (the Mac shows them in a small panel).
                HStack(spacing: 12) {
                    Spacer()
                    Text(tr("mob_average", Self.number(summary.average))).foregroundStyle(Theme.sub).accessibilityIdentifier("sheet-average")
                    Text(tr("mob_sum", Self.number(summary.sum))).fontWeight(.semibold).accessibilityIdentifier("sheet-sum")
                }
                .font(.footnote.monospacedDigit())
                .padding(.horizontal, 16).frame(minHeight: 28)
                .overlay(alignment: .top) { Rectangle().fill(Theme.line).frame(height: 0.5) }
            }
            if !controller.readOnly && !inputFocused { dock }
        }
        .background(Theme.background)
        .kitAppBar(file.stem, subtitle: EditorTitle.subtitle(file, model: model), titleValue: file.name, onNav: {
            Task { if await controller.flush() { model.requestClose(file) } }
        }) {
            IconButton(symbol: "undo", label: tr("editor_undo"), identifier: "undo") { controller.history(undo: true) }
                .disabled(!controller.canUndo).opacity(controller.canUndo ? 1 : 0.4)
            IconButton(symbol: "redo", label: tr("editor_redo"), identifier: "redo") { controller.history(undo: false) }
                .disabled(!controller.canRedo).opacity(controller.canRedo ? 1 : 0.4)
            MoreMenu(file: file, sheet: controller.index, flush: { await controller.flush() }) { moreItems }
        }
    }

    /// More's own items: Freeze (a view setting, so not in the dock) and a sheet's values as CSV (the read-only
    /// formats, such as XLS, are converted this way too).
    @ViewBuilder
    private var moreItems: some View {
        if !controller.readOnly {
            let frozen = controller.sheet.frozenRows + controller.sheet.frozenColumns > 0
            Menu {
                Button(tr("mob_freeze_row")) { controller.freeze(rows: 1, columns: controller.sheet.frozenColumns) }.accessibilityIdentifier("freeze-row")
                Button(tr("mob_freeze_column")) { controller.freeze(rows: controller.sheet.frozenRows, columns: 1) }.accessibilityIdentifier("freeze-column")
                Button(tr("mob_freeze_selection")) { controller.freeze(rows: controller.selection.top, columns: controller.selection.left) }
                    .accessibilityIdentifier("freeze-selection")
                if frozen {
                    Button(tr("mob_unfreeze")) { controller.freeze(rows: 0, columns: 0) }.accessibilityIdentifier("unfreeze")
                }
            } label: { Label(tr("mob_freeze"), suite: "grid") }
            .accessibilityIdentifier("sheet-freeze")
        }
        Button {
            let index = controller.index
            Task {
                guard await controller.flush(), let latest = model.files.first(where: { $0.id == file.id }),
                      controller.sheets.indices.contains(index) else { return }
                await model.saveSheetValues(latest, sheet: index, sheetName: controller.sheets[index])
            }
        } label: { Label(tr("sheet_values_csv"), suite: "table") }
        .accessibilityIdentifier("values-csv")
    }

    static func number(_ value: Double) -> String {
        value.formatted(.number.precision(.fractionLength(0...4)))
    }

    private var formulaBar: some View {
        let formulaActive = !controller.readOnly && (inputFocused || controller.editingInput) && controller.input.hasPrefix("=")
        return HStack(spacing: 8) {
            Text(controller.activeAddressText)
                .font(.footnote.monospaced().weight(.semibold))
                .padding(.horizontal, 8).frame(minWidth: 52, minHeight: 30)
                .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                .accessibilityIdentifier("cell-address")
            // fx starts a formula: "=" and the formula keyboard.
            Button {
                controller.beginFormula()
                inputFocused = true
            } label: {
                Image(suite: "function", side: 18)
                    .foregroundStyle(formulaActive ? Theme.accentText : Theme.secondaryText)
                    .frame(width: 32, height: Theme.touch)
                    .background(formulaActive ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
            }
            .buttonStyle(.plain)
            .disabled(controller.readOnly)
            .accessibilityLabel(tr("mob_formula_keys"))
            .accessibilityIdentifier("formula-fx")
            FormulaField(placeholder: tr("editor_formula"), controller: controller, focused: $inputFocused)
                .frame(height: 30)
                .accessibilityIdentifier("formula-field")
            if inputFocused {
                IconButton(symbol: "close", label: tr("cancel"), identifier: "formula-cancel") {
                    controller.cancelInput()
                    inputFocused = false
                }
                IconButton(symbol: "check", label: tr("done"), identifier: "formula-enter") {
                    controller.commitInput(move: false)
                    inputFocused = false
                }
            }
        }
        .padding(.horizontal, 10)
        .frame(minHeight: Theme.touch)
        .background(.bar)
    }

    /// XlsRow: a row or column chosen by its header gets the context bar of quick actions.
    @ViewBuilder
    private var lineBar: some View {
        if let line = controller.line, !controller.readOnly, !inputFocused {
            KitContextBar(items: [
                (tr("mob_cut"), "line-cut", { controller.cut() }),
                (tr("mob_copy"), "line-copy", { controller.copy() }),
                (tr("mob_paste"), "line-paste", { controller.paste() }),
                line == .rows ? (tr("mob_add_row"), "line-add", { controller.insertRows(above: false) })
                    : (tr("mob_add_column"), "line-add", { controller.insertColumns(left: false) }),
                (tr("mob_delete"), "line-delete", { if line == .rows { controller.deleteRows() } else { controller.deleteColumns() } }),
            ])
            .padding(.top, 36)
            .accessibilityElement(children: .contain)
            .accessibilityIdentifier("line-bar")
        }
    }

    /// The floating dock (Apple system, as the Mac's Data dock): icons over short names, Insert and Sort open their
    /// menus, the filter is accent-tinted while on. It sits under the grid, so it never covers a cell.
    private var dock: some View {
        let filtered = controller.sheet.filter != nil
        return HStack(alignment: .top, spacing: 2) {
            Button { formatting = true } label: { SheetDockLabel(symbol: "textFormat", title: tr("mob_format")) }
                .buttonStyle(.plain).accessibilityLabel(tr("mob_format")).accessibilityIdentifier("sheet-format")
            Menu {
                Button(tr("mob_row_above")) { controller.insertRows(above: true) }.accessibilityIdentifier("insert-row-above")
                Button(tr("mob_row_below")) { controller.insertRows(above: false) }.accessibilityIdentifier("insert-row-below")
                Button(tr("mob_column_left")) { controller.insertColumns(left: true) }.accessibilityIdentifier("insert-column-left")
                Button(tr("mob_column_right")) { controller.insertColumns(left: false) }.accessibilityIdentifier("insert-column-right")
                Divider()
                Button(role: .destructive) { controller.deleteRows() } label: { Label(tr("mob_delete_rows"), suite: "deleteRow") }
                Button(role: .destructive) { controller.deleteColumns() } label: { Label(tr("mob_delete_columns"), suite: "deleteColumn") }
                Button(role: .destructive) { controller.clear() } label: { Label(tr("editor_clear_cell"), suite: "eraser") }
                    .accessibilityIdentifier("clear-cells")
            } label: { SheetDockLabel(symbol: "plus", title: tr("xls_insert")) }
            .accessibilityLabel(tr("markup_insert")).accessibilityIdentifier("sheet-insert")
            Button { controller.autoSum() } label: { SheetDockLabel(symbol: "sum", title: tr("xls_dock_sum")) }
                .buttonStyle(.plain).accessibilityLabel(tr("mob_autosum")).accessibilityIdentifier("sheet-autosum")
            Menu {
                Button { controller.sort(descending: false) } label: { Label(tr("mob_sort_ascending"), suite: "sortAsc") }
                    .accessibilityIdentifier("sort-ascending")
                Button { controller.sort(descending: true) } label: { Label(tr("mob_sort_descending"), suite: "sortDesc") }
                    .accessibilityIdentifier("sort-descending")
            } label: { SheetDockLabel(symbol: "sortAsc", title: tr("xls_sort")) }
            .accessibilityLabel(tr("mob_sort")).accessibilityIdentifier("sheet-sort")
            Button { if filtered { controller.clearFilter() } else { filtering = true } } label: {
                SheetDockLabel(symbol: "filter", title: tr("mob_filter"), on: filtered)
            }
            .buttonStyle(.plain)
            .accessibilityLabel(filtered ? tr("mob_clear_filter") : tr("mob_filter"))
            .accessibilityAddTraits(filtered ? .isSelected : [])
            .accessibilityIdentifier("sheet-filter")
            Button { charting = true } label: { SheetDockLabel(symbol: "chart", title: tr("mob_chart")) }
                .buttonStyle(.plain).accessibilityLabel(tr("mob_chart")).accessibilityIdentifier("sheet-chart")
        }
        .padding(6)
        .frame(maxWidth: 460)
        .background(.regularMaterial, in: RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous))
        .overlay(RoundedRectangle(cornerRadius: Theme.dockRadius, style: .continuous).stroke(Theme.line, lineWidth: 0.5))
        .shadow(color: .black.opacity(0.12), radius: 10, y: 3)
        .padding(.horizontal, 12).padding(.top, 6).padding(.bottom, 8)
        .frame(maxWidth: .infinity)
        .accessibilityElement(children: .contain)
        .accessibilityIdentifier("sheet-dock")
    }

    /// The sheets as tabs under the formula bar (as in Numbers): rounded rectangles, the current one accent-tinted,
    /// "+" first. Each tab is a full 44-pt touch target.
    private var sheetTabs: some View {
        ScrollViewReader { proxy in
            ScrollView(.horizontal, showsIndicators: false) {
                HStack(spacing: 2) {
                    if !controller.readOnly {
                        IconButton(symbol: "plus", label: tr("sheet_add"), identifier: "sheet-add", side: 20, tint: Theme.accentText) { controller.addSheet() }
                    }
                    ForEach(controller.sheets.indices, id: \.self) { i in
                        let on = i == controller.index
                        // XlsSheetMenu: a long press opens the tab's sheet (VoiceOver: the "Sheet actions" action).
                        Button { controller.show(i) } label: {
                            Text(controller.sheets[i]).font(.subheadline.weight(on ? .semibold : .regular)).lineLimit(1)
                                .padding(.horizontal, 14).frame(height: 32)
                                .foregroundStyle(on ? Theme.onText : Theme.sub)
                                .background(on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.fieldRadius, style: .continuous))
                                .frame(minHeight: Theme.touch)
                                .contentShape(Rectangle())
                        }
                        .buttonStyle(.plain)
                        .id(i)
                        .accessibilityAddTraits(on ? .isSelected : [])
                        .accessibilityIdentifier("sheet-tab-\(i)")
                        .simultaneousGesture(LongPressGesture(minimumDuration: 0.45).onEnded { _ in
                            if !controller.readOnly { controller.show(i); tabMenu = i }
                        })
                        .accessibilityAction(named: tr("mob_sheet_actions")) { if !controller.readOnly { tabMenu = i } }
                    }
                }
                .padding(.horizontal, 6)
            }
            .onChange(of: controller.index) { _, i in withAnimation { proxy.scrollTo(i, anchor: .center) } }
        }
        .background(.bar)
        .overlay(alignment: .bottom) { Rectangle().fill(Theme.line).frame(height: 0.5) }
    }
}

/// A dock tool's face: the icon over its short name (the dock of `KitActionBar`, which holds buttons only; Insert
/// and Sort here are menus).
private struct SheetDockLabel: View {
    let symbol: String
    let title: String
    var on = false

    var body: some View {
        VStack(spacing: 3) {
            KitIcon(name: symbol, side: 22)
            Text(title).font(.caption2.weight(.medium)).lineLimit(1).minimumScaleFactor(0.7)
        }
        .frame(maxWidth: 76, minHeight: 50)
        .frame(maxWidth: .infinity)
        .background(on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.buttonRadius, style: .continuous))
        .foregroundStyle(on ? Theme.onText : Theme.text)
        .contentShape(Rectangle())
    }
}

/// The "A" sheet of a workbook: text (B I U, colour, alignment, wrap), number formats with decimals, fill and borders,
/// applied at once to the selected range (one Undo step each).
struct CellFormatSheet: View {
    let controller: SheetController
    @Environment(\.dismiss) private var dismiss
    @State private var page = 0

    private var look: CellLook { controller.sheet.looks[controller.selection.anchor] ?? CellLook() }

    var body: some View {
        VStack(alignment: .leading, spacing: 14) {
            HStack {
                Picker(tr("mob_format"), selection: $page) {
                    Text(tr("mob_text")).tag(0)
                    Text(tr("xls_tab_number")).tag(1)
                    Text(tr("xls_tab_fill")).tag(2)
                    Text(tr("xls_tab_borders")).tag(3)
                }
                .pickerStyle(.segmented)
                .accessibilityIdentifier("cell-page")
                // Apple sheets close with a small round grey button (as `KitSheet`).
                Button { dismiss() } label: {
                    KitIcon(name: "close", side: 14).foregroundStyle(Theme.sub)
                        .frame(width: 30, height: 30).background(Theme.fill, in: Circle())
                        .frame(width: Theme.touch, height: Theme.touch).contentShape(Rectangle())
                }
                .buttonStyle(.plain)
                .accessibilityLabel(tr("done"))
                .accessibilityIdentifier("format-close")
                .padding(.trailing, -8)
            }
            Text(controller.selection.text).font(.footnote.monospaced()).foregroundStyle(Theme.secondaryText)
            ScrollView {
                VStack(alignment: .leading, spacing: 14) {
                    switch page {
                    case 0: text
                    case 1: number
                    case 2:
                        SwatchRow(colors: [nil] + CellFormatPage.fills, selected: nil, identifier: "fill") { controller.textStyle("background", $0 ?? "#FFFFFF") }
                    default: borders
                    }
                }
            }
        }
        .padding(.horizontal, 16).padding(.top, 20).padding(.bottom, 16)
        .tint(Theme.accent)
    }

    @ViewBuilder
    var text: some View {
        HStack(spacing: 0) {
            segment("bold", tr("text_bold"), "cell-bold", look.bold) { controller.textStyle("bold", !look.bold) }
            segment("italic", tr("text_italic"), "cell-italic", look.italic) { controller.textStyle("italic", !look.italic) }
            segment("underline", tr("text_underline"), "cell-underline", look.underline) { controller.textStyle("underline", !look.underline) }
            segment("wrap", tr("mob_wrap"), "cell-wrap", false) { controller.cellFormat("wrap", true) }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        HStack(spacing: 0) {
            segment("alignLeft", tr("fmt_align_left"), "cell-align-left", look.align == "left") { controller.cellFormat("align", "left") }
            segment("alignCenter", tr("fmt_align_center"), "cell-align-center", look.align == "center") { controller.cellFormat("align", "center") }
            segment("alignRight", tr("fmt_align_right"), "cell-align-right", look.align == "right") { controller.cellFormat("align", "right") }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        Text(tr("fmt_text_color")).font(.footnote).foregroundStyle(Theme.secondaryText)
        SwatchRow(colors: Array(CellFormatPage.swatches.map { Optional($0) }), selected: nil, identifier: "cell-color") {
            controller.textStyle("color", $0 ?? "#000000")
        }
    }

    /// A number kind with its usual decimals and grouping (the bar's pill and the Number page).
    static func apply(_ kind: NumberKind, controller: SheetController) {
        let code = kind.hasDecimals ? numberFormatCode(code: kind.code, decimals: kind == .percent ? 0 : 2, thousands: kind != .percent, negativeRed: false) : kind.code
        controller.numberFormat(code)
    }

    @ViewBuilder
    var number: some View {
        ForEach(NumberKind.allCases) { kind in
            Button {
                Self.apply(kind, controller: controller)
            } label: {
                HStack {
                    Text(kind.title).foregroundStyle(Theme.text)
                    Spacer()
                    if NumberKind.of(controller.sheet.formats[controller.selection.anchor] ?? "") == kind { Image(suite: "check").foregroundStyle(Theme.accent) }
                }
                .frame(minHeight: Theme.touch)
                .contentShape(Rectangle())
            }
            .buttonStyle(.plain)
            .accessibilityIdentifier("number-\(kind.rawValue)")
        }
        HStack(spacing: 0) {
            segment("minus", tr("mob_fewer_decimals"), "decimals-less", false) { controller.decimals(-1) }
            segment("plus", tr("mob_more_decimals"), "decimals-more", false) { controller.decimals(1) }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
    }

    @ViewBuilder
    var borders: some View {
        HStack(spacing: 0) {
            segment("borderAll", tr("fmt_borders_all"), "borders-all", false) { controller.borders("all") }
            segment("borderOuter", tr("mob_borders_outline"), "borders-outline", false) { controller.borders("outline") }
            segment("borderInside", tr("mob_borders_inside"), "borders-inside", false) { controller.borders("inside") }
            segment("borderNone", tr("fmt_borders_none"), "borders-none", false) { controller.borders("none") }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
        HStack(spacing: 0) {
            segment("borderTop", tr("fmt_border_top"), "borders-top", false) { controller.borders("top") }
            segment("borderBottom", tr("fmt_border_bottom"), "borders-bottom", false) { controller.borders("bottom") }
            segment("borderLeft", tr("fmt_border_left"), "borders-left", false) { controller.borders("left") }
            segment("borderRight", tr("fmt_border_right"), "borders-right", false) { controller.borders("right") }
        }
        .background(Theme.fill, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
    }

    private func segment(_ symbol: String, _ label: String, _ id: String, _ on: Bool, action: @escaping () -> Void) -> some View {
        Button(action: action) {
            Image(suite: symbol, side: 22)
                .frame(maxWidth: .infinity, minHeight: 46)
                .background(on ? Theme.on : .clear, in: RoundedRectangle(cornerRadius: Theme.corner, style: .continuous))
                .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
        .foregroundStyle(on ? Theme.onText : Theme.text)
        .accessibilityLabel(label)
        .accessibilityAddTraits(on ? .isSelected : [])
        .accessibilityIdentifier(id)
    }
}

/// The formula bar's text field. UIKit, so Return commits and moves down while the keyboard stays up (a SwiftUI
/// field ends editing on Return and drops what is typed while it is focused again). A formula (text starting with
/// "=") gets the formula keyboard (XlsFormula) until "ABC" is pressed, and its references are coloured like the
/// boxes on the grid.
final class FormulaTextField: UITextField {
    var onHardwareKey: ((UIKey) -> Bool)?
    var onTouchDown: (() -> Void)?

    override func touchesBegan(_ touches: Set<UITouch>, with event: UIEvent?) {
        onTouchDown?()
        super.touchesBegan(touches, with: event)
    }

    override func pressesBegan(_ presses: Set<UIPress>, with event: UIPressesEvent?) {
        var remaining = Set<UIPress>()
        for press in presses {
            if let key = press.key, onHardwareKey?(key) == true {
                continue
            }
            remaining.insert(press)
        }
        if !remaining.isEmpty {
            super.pressesBegan(remaining, with: event)
        }
    }
}

struct FormulaField: UIViewRepresentable {
    let placeholder: String
    let controller: SheetController
    @Binding var focused: Bool

    func makeCoordinator() -> Coordinator { Coordinator(self) }

    func makeUIView(context: Context) -> FormulaTextField {
        let field = FormulaTextField()
        field.font = UIFont.monospacedSystemFont(ofSize: UIFont.preferredFont(forTextStyle: .body).pointSize, weight: .regular)
        field.adjustsFontForContentSizeCategory = true
        field.autocapitalizationType = .none
        field.autocorrectionType = .no
        field.spellCheckingType = .no
        field.smartQuotesType = .no
        field.smartDashesType = .no
        field.returnKeyType = .next
        field.clearButtonMode = .never
        field.delegate = context.coordinator
        field.addTarget(context.coordinator, action: #selector(Coordinator.changed(_:)), for: .editingChanged)
        field.onTouchDown = { [weak coordinator = context.coordinator] in
            coordinator?.touchedInside = true
        }
        field.onHardwareKey = { [weak coordinator = context.coordinator] key in
            coordinator?.handleHardwareKey(key) ?? false
        }
        field.setContentHuggingPriority(.defaultLow, for: .horizontal)
        field.setContentCompressionResistancePriority(.defaultLow, for: .horizontal)
        field.setContentHuggingPriority(.required, for: .vertical)
        context.coordinator.field = field
        return field
    }

    func updateUIView(_ field: FormulaTextField, context: Context) {
        context.coordinator.parent = self
        let text = controller.input
        let enabled = !controller.readOnly
        if field.text != text {
            context.coordinator.programmatic = true
            field.text = text
            context.coordinator.colour(field)
            context.coordinator.programmatic = false
        }
        if let targetUTF16 = controller.requestedCaretUTF16 {
            controller.requestedCaretUTF16 = nil
            context.coordinator.setCaret(field, utf16: targetUTF16)
        }
        field.placeholder = placeholder
        field.isEnabled = enabled
        if focused && !field.isFirstResponder {
            DispatchQueue.main.async {
                context.coordinator.chooseKeyboard(field)
                field.becomeFirstResponder()
                context.coordinator.setCaret(field, utf16: controller.effectiveCaretUTF16)
            }
        } else if !focused && field.isFirstResponder {
            DispatchQueue.main.async { field.resignFirstResponder() }
        }
    }

    final class Coordinator: NSObject, UITextFieldDelegate {
        var parent: FormulaField
        weak var field: FormulaTextField?
        /// "ABC" was pressed: the system keyboard for the rest of this edit.
        var letters = false
        var programmatic = false
        var touchedInside = false
        private lazy var keypad: UIView = {
            let host = UIHostingController(rootView: FormulaKeypad(
                insert: { [weak self] text in
                    guard let self, let field else { return }
                    field.insertText(text)
                    changed(field)
                },
                backspace: { [weak self] in
                    guard let self, let field else { return }
                    field.deleteBackward()
                    changed(field)
                },
                enter: { [weak self] in
                    guard let self, let field else { return }
                    _ = textFieldShouldReturn(field)
                },
                letters: { [weak self] in
                    guard let self, let field else { return }
                    letters = true
                    chooseKeyboard(field)
                }))
            let view = UIInputView(frame: CGRect(x: 0, y: 0, width: 0, height: 296), inputViewStyle: .keyboard)
            host.view.translatesAutoresizingMaskIntoConstraints = false
            host.view.backgroundColor = .clear
            view.addSubview(host.view)
            NSLayoutConstraint.activate([host.view.leadingAnchor.constraint(equalTo: view.leadingAnchor),
                                         host.view.trailingAnchor.constraint(equalTo: view.trailingAnchor),
                                         host.view.topAnchor.constraint(equalTo: view.topAnchor),
                                         host.view.bottomAnchor.constraint(equalTo: view.safeAreaLayoutGuide.bottomAnchor)])
            view.allowsSelfSizing = true
            view.accessibilityIdentifier = "formula-keypad"
            return view
        }()

        init(_ parent: FormulaField) { self.parent = parent }

        func currentSelection(_ field: UITextField) -> NSRange {
            let nsLen = ((field.text ?? "") as NSString).length
            guard let range = field.selectedTextRange else { return NSRange(location: nsLen, length: 0) }
            let loc = min(max(0, field.offset(from: field.beginningOfDocument, to: range.start)), nsLen)
            let end = min(max(loc, field.offset(from: field.beginningOfDocument, to: range.end)), nsLen)
            return NSRange(location: loc, length: end - loc)
        }

        func setCaret(_ field: UITextField, utf16: Int) {
            let nsLen = ((field.text ?? "") as NSString).length
            let safe = min(max(0, utf16), nsLen)
            if let pos = field.position(from: field.beginningOfDocument, offset: safe) {
                programmatic = true
                field.selectedTextRange = field.textRange(from: pos, to: pos)
                programmatic = false
            }
        }

        /// The formula keyboard for a formula, the system keyboard otherwise (or after "ABC").
        func chooseKeyboard(_ field: UITextField) {
            let wanted: UIView? = (field.text ?? "").hasPrefix("=") && !letters ? keypad : nil
            guard field.inputView !== wanted else { return }
            field.inputView = wanted
            if field.isFirstResponder { field.reloadInputViews() }
        }

        /// Colours the references of a formula, keeping the caret.
        func colour(_ field: UITextField) {
            let text = field.text ?? ""
            let sel = currentSelection(field)
            let attributed = NSMutableAttributedString(string: text, attributes: [.font: field.font as Any, .foregroundColor: UIColor.label])
            for reference in Formula.references(text) {
                attributed.addAttribute(.foregroundColor, value: reference.color, range: reference.range)
            }
            programmatic = true
            field.attributedText = attributed
            if let start = field.position(from: field.beginningOfDocument, offset: sel.location),
               let end = field.position(from: field.beginningOfDocument, offset: sel.location + sel.length) {
                field.selectedTextRange = field.textRange(from: start, to: end)
            }
            programmatic = false
        }

        @objc func changed(_ field: UITextField) {
            guard !programmatic else { return }
            let text = field.text ?? ""
            let sel = currentSelection(field)
            parent.controller.userEditedInput(text, selection: sel)
            colour(field)
            chooseKeyboard(field)
        }

        func textFieldDidChangeSelection(_ textField: UITextField) {
            guard !programmatic else { return }
            let byTap = touchedInside
            touchedInside = false
            parent.controller.userMovedCaret(currentSelection(textField), byTap: byTap)
        }

        func textFieldDidBeginEditing(_ textField: UITextField) {
            if !parent.focused { parent.focused = true }
            parent.controller.beginEditingInput()
        }

        func textFieldDidEndEditing(_ textField: UITextField) {
            letters = false
            if parent.focused { parent.focused = false }
        }

        func handleHardwareKey(_ key: UIKey) -> Bool {
            let shift = key.modifierFlags.contains(.shift)
            let maxRows = min(Engine.maxRows, max(60, parent.controller.sheet.usedRows + 30))
            let maxCols = min(Engine.maxCols, max(15, parent.controller.sheet.usedColumns + 5))
            switch key.keyCode {
            case .keyboardEscape:
                parent.controller.cancelInput()
                parent.focused = false
                field?.resignFirstResponder()
                return true
            case .keyboardF2:
                parent.controller.pointKeyboard.toggle()
                return true
            case .keyboardTab:
                if let field { parent.controller.input = field.text ?? "" }
                parent.controller.commitInput(move: false, deltaColumn: shift ? -1 : 1)
                parent.focused = false
                field?.resignFirstResponder()
                return true
            case .keyboardReturnOrEnter where shift:
                if let field { parent.controller.input = field.text ?? "" }
                parent.controller.commitInput(move: false, deltaRow: -1)
                parent.focused = false
                field?.resignFirstResponder()
                return true
            case .keyboardUpArrow:
                if parent.controller.handlePointArrow(dr: -1, dc: 0, shift: shift, maxRows: maxRows, maxCols: maxCols), let field {
                    programmatic = true
                    field.text = parent.controller.input
                    colour(field)
                    setCaret(field, utf16: parent.controller.effectiveCaretUTF16)
                    programmatic = false
                    return true
                }
                return false
            case .keyboardDownArrow:
                if parent.controller.handlePointArrow(dr: 1, dc: 0, shift: shift, maxRows: maxRows, maxCols: maxCols), let field {
                    programmatic = true
                    field.text = parent.controller.input
                    colour(field)
                    setCaret(field, utf16: parent.controller.effectiveCaretUTF16)
                    programmatic = false
                    return true
                }
                return false
            case .keyboardLeftArrow:
                if parent.controller.handlePointArrow(dr: 0, dc: -1, shift: shift, maxRows: maxRows, maxCols: maxCols), let field {
                    programmatic = true
                    field.text = parent.controller.input
                    colour(field)
                    setCaret(field, utf16: parent.controller.effectiveCaretUTF16)
                    programmatic = false
                    return true
                }
                return false
            case .keyboardRightArrow:
                if parent.controller.handlePointArrow(dr: 0, dc: 1, shift: shift, maxRows: maxRows, maxCols: maxCols), let field {
                    programmatic = true
                    field.text = parent.controller.input
                    colour(field)
                    setCaret(field, utf16: parent.controller.effectiveCaretUTF16)
                    programmatic = false
                    return true
                }
                return false
            default:
                return false
            }
        }

        func textFieldShouldReturn(_ textField: UITextField) -> Bool {
            parent.controller.input = textField.text ?? ""
            parent.controller.commitInput(move: true)
            programmatic = true
            textField.text = parent.controller.input
            colour(textField)
            chooseKeyboard(textField)
            programmatic = false
            return false
        }
    }
}
