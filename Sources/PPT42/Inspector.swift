import AppKit
import Shared

/// Right panel (approved 2026-12-08): Slide | Object | Text | Animation | Document. With nothing selected the
/// Document tab (theme, slide size, show options — there is no Slide Show Settings window) is shown; selecting an
/// object goes back to Object. The toolbar comment button shows the slide's comments in the same panel.
final class InspectorController: NSViewController {
    weak var owner: DeckWindowController?
    /// Five icon tabs with tooltips: text labels for all five do not fit the 290 pt inspector in Russian/Turkish,
    /// and mixing text and icon tabs looked inconsistent.
    private let tabs = InspectorTabs(symbols: [("rectangle.on.rectangle", L("Slide")), ("square.on.circle", L("Object")), ("textformat", L("Text")),
                                               ("sparkles", L("Animation")), ("doc.text", L("Document"))])
    /// Shown page: 0…4 the tabs, 5 the comments (from the toolbar comment button; no tab is highlighted).
    private(set) var page = 0
    static let commentsPage = 5
    static let documentTab = 4
    private let documentPane = NSStackView()
    private let themePopup = NSPopUpButton()
    private let sizePopup = NSPopUpButton()
    private let presenterBox = NSButton(checkboxWithTitle: L("Presenter view on the second display"), target: nil, action: nil)
    private let loopBox = NSButton(checkboxWithTitle: L("Loop until Esc"), target: nil, action: nil)
    private let hiddenBox = NSButton(checkboxWithTitle: L("Show hidden slides"), target: nil, action: nil)
    private let slidePane = NSStackView(), shapePane = NSStackView(), textPane = NSStackView()
    private(set) lazy var animationPane = AnimationPane(owner: owner!)
    var selectedTab: Int { page }
    private(set) lazy var commentsPane = CommentsPane(owner: owner!)
    private let scroll = NSScrollView()
    private var updating = false

    // Slide
    private let layoutPopup = NSPopUpButton()
    private let bgKind = NSPopUpButton()
    private let bgColor = SwatchWell(toolTip: L("Background colour"), color: .white, allowsNone: false)
    private let bgColor2 = SwatchWell(toolTip: L("Second gradient colour"), color: .gray, allowsNone: false)
    private let bgAngle = NSTextField()
    private let bgAll = NSButton(title: L("Apply to All Slides"), target: nil, action: nil)
    private let transKind = NSPopUpButton()
    private let transDuration = NSTextField()
    private let transStepper = NSStepper()
    private let transDirection = NSPopUpButton()
    private let hideSlide = NSButton(checkboxWithTitle: L("Hide slide in the show"), target: nil, action: nil)

    // Shape
    private let posX = NSTextField(), posY = NSTextField(), width = NSTextField(), height = NSTextField(), rotation = NSTextField()
    private let fillKind = NSPopUpButton()
    private let fillColor = SwatchWell(toolTip: L("Fill colour"), color: .systemBlue, allowsNone: false)
    private let fillColor2 = SwatchWell(toolTip: L("Second gradient colour"), color: .white, allowsNone: false)
    private let lineColor = SwatchWell(toolTip: L("Line colour"), color: .black, allowsNone: true)
    private let lineWidth = NSTextField()
    private let lineDash = NSPopUpButton()
    private let headPopup = NSPopUpButton(), tailPopup = NSPopUpButton()
    private let opacity = NSSlider(value: 100, minValue: 0, maxValue: 100, target: nil, action: nil)
    private let corner = NSSlider(value: 16, minValue: 0, maxValue: 50, target: nil, action: nil)
    private let shadow = NSButton(checkboxWithTitle: L("Shadow"), target: nil, action: nil)
    private let mediaHeader = NSTextField(labelWithString: L("Media"))
    private let mediaAutoplay = NSButton(checkboxWithTitle: L("Play automatically"), target: nil, action: nil)
    private let mediaLoop = NSButton(checkboxWithTitle: L("Loop"), target: nil, action: nil)
    private var mediaGrid = NSStackView()
    // Chart
    private let chartHeader = NSTextField(labelWithString: L("Chart"))
    private var chartGrid = NSStackView()
    private let chartType = NSPopUpButton(), chartStack = NSPopUpButton(), chartLegend = NSPopUpButton(), chartLabels = NSPopUpButton()
    private let chartTitle = NSTextField(), catTitle = NSTextField(), valTitle = NSTextField()
    private let chartGridlines = NSButton(checkboxWithTitle: L("Gridlines"), target: nil, action: nil)
    private let chartData = NSButton(title: L("Edit Data…"), target: nil, action: nil)
    private let noSelection = NSTextField(wrappingLabelWithString: L("Select an object on the slide to change its size, fill and line."))

    // Text
    private let fontPopup = NSPopUpButton()
    private let sizeStepper = SizeStepper(toolTip: L("Font size"))
    private let styleButtons = NSSegmentedControl()
    private let textColor = SwatchWell(toolTip: L("Text colour"), color: .black, allowsNone: false)
    private let alignSeg = NSSegmentedControl()
    private let anchorSeg = NSSegmentedControl()
    private let bulletPopup = NSPopUpButton()
    private let spacingPopup = NSPopUpButton()
    private let autofitPopup = NSPopUpButton()
    private let noText = NSTextField(wrappingLabelWithString: L("Select a text box or shape, or click into text, to format it."))

    init(owner: DeckWindowController) {
        self.owner = owner
        super.init(nibName: nil, bundle: nil)
    }

    required init?(coder: NSCoder) { fatalError("not supported") }


    override func loadView() {
        tabs.onChange = { [weak self] _ in self?.tabChanged() }
        for (pane, _) in [(slidePane, 0), (shapePane, 1), (textPane, 2)] {
            pane.orientation = .vertical
            pane.alignment = .leading
            pane.spacing = 10
        }
        buildSlidePane()
        buildShapePane()
        buildTextPane()

        buildAnimationPane()
        buildDocumentPane()
        let content = NSStackView(views: [tabs, slidePane, shapePane, textPane, animationPane, documentPane, commentsPane])
        content.orientation = .vertical
        content.alignment = .leading
        content.spacing = 14
        content.edgeInsets = NSEdgeInsets(top: Inspector42.top, left: Inspector42.inset, bottom: 20, right: Inspector42.inset)
        tabs.translatesAutoresizingMaskIntoConstraints = false
        let flipped = FlippedView()
        content.translatesAutoresizingMaskIntoConstraints = false
        flipped.addSubview(content)
        NSLayoutConstraint.activate([
            content.leadingAnchor.constraint(equalTo: flipped.leadingAnchor), content.trailingAnchor.constraint(equalTo: flipped.trailingAnchor),
            content.topAnchor.constraint(equalTo: flipped.topAnchor), content.bottomAnchor.constraint(equalTo: flipped.bottomAnchor),
            tabs.leadingAnchor.constraint(equalTo: content.leadingAnchor, constant: Inspector42.inset), tabs.trailingAnchor.constraint(equalTo: content.trailingAnchor, constant: -Inspector42.inset),
        ])
        for pane in [slidePane, shapePane, textPane, animationPane, documentPane, commentsPane] as [NSStackView] {
            pane.translatesAutoresizingMaskIntoConstraints = false
            pane.widthAnchor.constraint(equalTo: content.widthAnchor, constant: -2 * Inspector42.inset).isActive = true
        }
        scroll.documentView = flipped
        scroll.hasVerticalScroller = true
        scroll.autohidesScrollers = true
        scroll.drawsBackground = false
        flipped.translatesAutoresizingMaskIntoConstraints = false
        flipped.widthAnchor.constraint(equalTo: scroll.contentView.widthAnchor).isActive = true
        // A glass card floating over the stage (Apple system, radius 14), not a full-height column.
        let effect = NSVisualEffectView()
        effect.material = .popover
        effect.blendingMode = .withinWindow
        effect.state = .active
        effect.wantsLayer = true
        effect.layer?.cornerRadius = Stage42.cardRadius
        effect.layer?.cornerCurve = .continuous
        effect.layer?.masksToBounds = true
        effect.layer?.borderWidth = 0.5
        effect.layer?.borderColor = NSColor.white.withAlphaComponent(0.14).cgColor
        effect.setAccessibilityElement(true)
        effect.setAccessibilityRole(.group)
        effect.setAccessibilityLabel(L("Inspector"))
        scroll.translatesAutoresizingMaskIntoConstraints = false
        effect.addSubview(scroll)
        NSLayoutConstraint.activate([
            scroll.leadingAnchor.constraint(equalTo: effect.leadingAnchor), scroll.trailingAnchor.constraint(equalTo: effect.trailingAnchor),
            scroll.topAnchor.constraint(equalTo: effect.topAnchor, constant: 4), scroll.bottomAnchor.constraint(equalTo: effect.bottomAnchor),
        ])
        view = effect
        tabChanged()
    }

    // MARK: - Building

    private func header(_ s: String) -> NSTextField {
        let t = NSTextField(labelWithString: s)
        t.font = .systemFont(ofSize: 13, weight: .bold)
        t.textColor = .labelColor
        return t
    }

    /// One field per line, its label above it (Apple system inspector).
    private func grid(_ rows: [(String, [NSView])]) -> NSStackView { InspectorFields.make(rows.map { [$0] }) }

    /// Lines of one or two short fields side by side, labels above.
    private func fields(_ lines: [[(String, [NSView])]]) -> NSStackView { InspectorFields.make(lines) }

    private func popup(_ p: NSPopUpButton, _ titles: [String], _ action: Selector, width: CGFloat = 150) {
        p.removeAllItems()
        p.addItems(withTitles: titles)
        p.target = self
        p.action = action
        p.controlSize = .regular
        p.translatesAutoresizingMaskIntoConstraints = false
        p.widthAnchor.constraint(equalToConstant: width).isActive = true
    }

    private func field(_ f: NSTextField, _ action: Selector, width: CGFloat = 64) {
        f.target = self
        f.action = action
        f.alignment = .right
        f.controlSize = .regular
        f.translatesAutoresizingMaskIntoConstraints = false
        f.widthAnchor.constraint(equalToConstant: width).isActive = true
    }

    private func unit(_ s: String) -> NSTextField {
        let t = NSTextField(labelWithString: s)
        t.textColor = .tertiaryLabelColor
        t.font = .systemFont(ofSize: 11)
        return t
    }

    private func buildSlidePane() {
        popup(layoutPopup, [], #selector(layoutChanged), width: 160)
        popup(bgKind, [L("Master"), L("None"), L("Colour"), L("Gradient"), L("Picture…")], #selector(backgroundChanged), width: 110)
        for b in [bgColor, bgColor2] { b.target = self; b.action = #selector(backgroundChanged) }
        field(bgAngle, #selector(backgroundChanged), width: 44)
        bgAll.target = self
        bgAll.action = #selector(backgroundToAll)
        bgAll.controlSize = .small
        bgAll.bezelStyle = .rounded
        popup(transKind, TransitionKind.allCases.map(Transitions.name), #selector(transitionChanged), width: 110)
        field(transDuration, #selector(transitionChanged), width: 44)
        transStepper.minValue = 0.1
        transStepper.maxValue = 10
        transStepper.increment = 0.1
        transStepper.valueWraps = false
        transStepper.target = self
        transStepper.action = #selector(transitionStepped)
        transStepper.toolTip = L("Duration")
        popup(transDirection, [L("From Right"), L("From Left"), L("From Bottom"), L("From Top")], #selector(transitionChanged), width: 140)
        hideSlide.target = self
        hideSlide.action = #selector(hideChanged)
        slidePane.setViews([
            header(L("Layout")), grid([(L("Layout:"), [layoutPopup])]),
            header(L("Background")), grid([(L("Fill:"), [bgKind])]), bgColor, bgColor2, grid([(L("Angle:"), [bgAngle, unit("°")]), ("", [bgAll])]),
            header(L("Transition")), fields([[(L("Effect:"), [transKind]), (L("Duration:"), [transDuration, transStepper, unit(L("s"))])], [(L("Direction:"), [transDirection])]]),
            hideSlide,
        ], in: .top)
    }

    private func buildShapePane() {
        for f in [posX, posY, width, height] { field(f, #selector(geometryChanged)) }
        field(rotation, #selector(geometryChanged), width: 50)
        popup(fillKind, [L("None"), L("Colour"), L("Gradient")], #selector(fillChanged), width: 110)
        for b in [fillColor, fillColor2] { b.target = self; b.action = #selector(fillChanged) }
        lineColor.target = self
        lineColor.action = #selector(lineChanged)
        field(lineWidth, #selector(lineChanged), width: 44)
        popup(lineDash, [L("Solid"), L("Dashed"), L("Dotted"), L("Dash-Dot"), L("Long Dash")], #selector(lineChanged), width: 110)
        let heads = [L("None"), L("Triangle"), L("Arrow"), L("Stealth"), L("Circle"), L("Diamond")]
        popup(headPopup, heads, #selector(lineChanged), width: 96)
        popup(tailPopup, heads, #selector(lineChanged), width: 96)
        opacity.target = self
        opacity.action = #selector(opacityChanged)
        opacity.isContinuous = false
        corner.target = self
        corner.action = #selector(cornerChanged)
        corner.isContinuous = false
        for s in [opacity, corner] { s.translatesAutoresizingMaskIntoConstraints = false; s.widthAnchor.constraint(equalToConstant: 120).isActive = true }
        shadow.target = self
        shadow.action = #selector(shadowChanged)
        noSelection.textColor = .secondaryLabelColor
        noSelection.preferredMaxLayoutWidth = 220
        popup(chartType, ChartKind.allCases.map(\.name), #selector(chartChanged), width: 150)
        popup(chartStack, [L("Clustered"), L("Stacked"), L("100% Stacked")], #selector(chartChanged), width: 150)
        popup(chartLegend, [L("None"), L("Right"), L("Bottom"), L("Top"), L("Left")], #selector(chartChanged), width: 110)
        popup(chartLabels, [L("None"), L("Values"), L("Percentages")], #selector(chartChanged), width: 120)
        for f in [chartTitle, catTitle, valTitle] {
            f.target = self; f.action = #selector(chartChanged)
            f.translatesAutoresizingMaskIntoConstraints = false
            f.widthAnchor.constraint(equalToConstant: 150).isActive = true
        }
        chartTitle.placeholderString = L("No title")
        catTitle.placeholderString = L("None")
        valTitle.placeholderString = L("None")
        chartGridlines.target = self; chartGridlines.action = #selector(chartChanged)
        chartData.target = self; chartData.action = #selector(chartDataClicked)
        chartData.bezelStyle = .rounded
        chartData.controlSize = .small
        chartHeader.font = .systemFont(ofSize: 13, weight: .bold)
        chartHeader.textColor = .labelColor
        chartGrid = fields([[(L("Type:"), [chartType])], [(L("Stacking:"), [chartStack])], [(L("Title:"), [chartTitle])],
                            [(L("Legend:"), [chartLegend]), (L("Data labels:"), [chartLabels])],
                            [(L("Category axis:"), [catTitle])], [(L("Value axis:"), [valTitle])], [("", [chartGridlines])], [("", [chartData])]])
        mediaHeader.font = .systemFont(ofSize: 13, weight: .bold)
        mediaHeader.textColor = .labelColor
        for b in [mediaAutoplay, mediaLoop] { b.target = self; b.action = #selector(mediaChanged) }
        mediaGrid = grid([("", [mediaAutoplay]), ("", [mediaLoop])])
        shapePane.setViews([
            noSelection,
            mediaHeader, mediaGrid,
            chartHeader, chartGrid,
            header(L("Size and Position")),
            grid([(L("Position:"), [posX, posY, unit(L("cm"))]), (L("Size:"), [width, height, unit(L("cm"))]), (L("Rotation:"), [rotation, unit("°")])]),
            header(L("Fill")), grid([(L("Fill:"), [fillKind])]), fillColor, fillColor2,
            header(L("Line")), lineColor, fields([[(L("Width:"), [lineWidth, unit(L("pt"))]), (L("Dash:"), [lineDash])], [(L("Start:"), [headPopup]), (L("End:"), [tailPopup])]]),
            header(L("Effects")), fields([[(L("Opacity:"), [opacity]), (L("Corners:"), [corner])], [("", [shadow])]]),
        ], in: .top)
    }

    private func buildTextPane() {
        popup(fontPopup, [], #selector(fontChanged), width: 160)
        sizeStepper.target = self
        sizeStepper.action = #selector(sizeStepped)
        styleButtons.segmentCount = 4
        for (i, s) in ["bold", "italic", "underline", "strikethrough"].enumerated() {
            styleButtons.setImage(NSImage.suite(s, s), forSegment: i)
            styleButtons.setWidth(32, forSegment: i)
        }
        styleButtons.trackingMode = .selectAny
        styleButtons.target = self
        styleButtons.action = #selector(styleChanged)
        textColor.target = self
        textColor.action = #selector(textColorChanged)
        alignSeg.segmentCount = 4
        for (i, s) in ["text.alignleft", "text.aligncenter", "text.alignright", "text.justify"].enumerated() {
            alignSeg.setImage(NSImage.suite(s, s), forSegment: i)
            alignSeg.setWidth(32, forSegment: i)
        }
        alignSeg.trackingMode = .selectOne
        alignSeg.target = self
        alignSeg.action = #selector(alignChanged)
        anchorSeg.segmentCount = 3
        for (i, s) in ["arrow.up.to.line", "arrow.up.and.down", "arrow.down.to.line"].enumerated() {
            anchorSeg.setImage(NSImage.suite(s, s), forSegment: i)
            anchorSeg.setWidth(32, forSegment: i)
        }
        anchorSeg.trackingMode = .selectOne
        anchorSeg.target = self
        anchorSeg.action = #selector(anchorChanged)
        popup(bulletPopup, [L("None"), L("Bullets"), L("Numbers")], #selector(bulletChanged), width: 110)
        popup(spacingPopup, ["0.9", "1.0", "1.15", "1.5", "2.0"], #selector(spacingChanged), width: 80)
        popup(autofitPopup, [L("Do Not Autofit"), L("Shrink Text on Overflow"), L("Resize Shape to Fit Text")], #selector(autofitChanged), width: 160)
        noText.textColor = .secondaryLabelColor
        noText.preferredMaxLayoutWidth = 220
        textPane.setViews([
            noText,
            header(L("Font")),
            fields([[(L("Font:"), [fontPopup])], [(L("Style:"), [styleButtons]), (L("Size:"), [sizeStepper])]]), textColor,
            header(L("Paragraph")),
            fields([[(L("Align:"), [alignSeg]), (L("Vertical:"), [anchorSeg])], [(L("Bullets:"), [bulletPopup]), (L("Spacing:"), [spacingPopup])]]),
            header(L("Text Box")), grid([(L("Autofit:"), [autofitPopup])]),
        ], in: .top)
    }

    func focusNewComment() {
        _ = view
        commentsPane.window?.makeFirstResponder(commentsPane.input)
    }

    // MARK: - Tabs

    func select(tab: Int) {
        _ = view
        page = tab
        tabs.selectedSegment = tab < Self.commentsPage ? tab : -1
        showPage()
    }

    @objc private func tabChanged() {
        page = max(0, tabs.selectedSegment)
        showPage()
    }

    private func showPage() {
        slidePane.isHidden = page != 0
        shapePane.isHidden = page != 1
        textPane.isHidden = page != 2
        animationPane.isHidden = page != 3
        documentPane.isHidden = page != Self.documentTab
        commentsPane.isHidden = page != Self.commentsPage
        reload()
        owner?.canvas.needsDisplay = true
    }

    /// Nothing selected → Document; an object selected while Document is shown → Object.
    func followSelection(empty: Bool) {
        guard isViewLoaded else { return }
        if empty, (1...3).contains(page) { select(tab: Self.documentTab) }
        else if !empty, page == Self.documentTab { select(tab: 1) }
    }

    // MARK: - Document

    private func buildDocumentPane() {
        documentPane.orientation = .vertical
        documentPane.alignment = .leading
        documentPane.spacing = 10
        themePopup.addItems(withTitles: Themes.all.map { L($0.theme.name) })
        themePopup.target = self
        themePopup.action = #selector(documentThemeChanged)
        themePopup.identifier = NSUserInterfaceItemIdentifier("PPT42.document.theme")
        sizePopup.addItems(withTitles: [L("Widescreen 16:9"), L("Standard 4:3")])
        sizePopup.target = self
        sizePopup.action = #selector(documentSizeChanged)
        sizePopup.identifier = NSUserInterfaceItemIdentifier("PPT42.document.size")
        for box in [presenterBox, loopBox, hiddenBox] {
            box.target = self
            box.action = #selector(showOptionsChanged)
        }
        documentPane.setViews([
            header(L("Theme")), themePopup,
            header(L("Slide Size")), sizePopup,
            header(L("Slide Show")), presenterBox, loopBox, hiddenBox,
        ], in: .top)
    }

    private func reloadDocument() {
        guard let owner else { return }
        let deck = owner.deck
        if let i = Themes.all.firstIndex(where: { $0.theme.name == deck.theme.name }) { themePopup.selectItem(at: i) } else { themePopup.select(nil) }
        sizePopup.selectItem(at: abs(deck.size.width / deck.size.height - 16.0 / 9.0) < 0.05 ? 0 : 1)
        presenterBox.state = ShowSettings.presenterView ? .on : .off
        loopBox.state = ShowSettings.loop ? .on : .off
        hiddenBox.state = ShowSettings.showHidden ? .on : .off
    }

    @objc private func documentThemeChanged() {
        guard !updating, themePopup.indexOfSelectedItem >= 0 else { return }
        owner?.themeAction(NSMenuItem.tagged(themePopup.indexOfSelectedItem))
    }

    @objc private func documentSizeChanged() {
        guard !updating else { return }
        owner?.slideSizeAction(NSMenuItem.tagged(sizePopup.indexOfSelectedItem))
    }

    @objc private func showOptionsChanged() {
        ShowSettings.presenterView = presenterBox.state == .on
        ShowSettings.loop = loopBox.state == .on
        ShowSettings.showHidden = hiddenBox.state == .on
    }

    // MARK: - Reading the selection

    private func cm(_ v: CGFloat) -> String { LocalizedDecimal.string(Double(v / pointsPerCm), fractionDigits: 2) }
    private func number(_ f: NSTextField) -> CGFloat? {
        guard let value = Double(f.stringValue.replacingOccurrences(of: ",", with: ".")), value.isFinite else { return nil }
        return CGFloat(value)
    }

    private static func appearanceObject(_ object: SlideObject) -> SlideObject {
        if object.kind == .group, let first = object.children.first { return appearanceObject(first) }
        return object
    }

    private static func editLeaves(_ object: inout SlideObject, _ edit: (inout SlideObject) -> Void) {
        if object.kind == .group { for i in object.children.indices { editLeaves(&object.children[i], edit) } }
        else { edit(&object) }
    }

    func reload() {
        guard isViewLoaded, let owner else { return }
        updating = true
        defer { updating = false }
        let deck = owner.deck
        let slide = owner.currentSlide
        let master = owner.mode == .master
        // Colour wells offer the deck's theme colours: text and background, then the six accents.
        let palette = ["dk1", "lt1", "accent1", "accent2", "accent3", "accent4", "accent5", "accent6"].map { PColor(scheme: $0).resolved(deck.theme) }
        for well in [bgColor, bgColor2, fillColor, fillColor2, lineColor, textColor] { well.palette = palette }
        commentsPane.reload()
        reloadAnimations()
        reloadDocument()
        // Slide
        layoutPopup.removeAllItems()
        layoutPopup.addItems(withTitles: deck.layouts.map(Themes.displayName))
        // Each layout shows its placeholder arrangement, so the choice is made by picture, not by name.
        for (item, layout) in zip(layoutPopup.itemArray, deck.layouts) { item.image = LayoutIcons.icon(layout, deck: deck, width: 36) }
        if let s = slide { layoutPopup.selectItem(at: s.layout) }
        layoutPopup.isEnabled = !master && slide != nil
        let bg: Fill? = master ? deck.master.background : slide?.background
        switch bg {
        case nil: bgKind.selectItem(at: 0)
        case .none?: bgKind.selectItem(at: 1)
        case .solid(let c)?: bgKind.selectItem(at: 2); bgColor.color = c.resolved(deck.theme)
        case .gradient(let g)?:
            bgKind.selectItem(at: 3)
            bgColor.color = g.stops.first?.color.resolved(deck.theme)
            bgColor2.color = g.stops.last?.color.resolved(deck.theme)
            bgAngle.stringValue = String(format: "%.0f", g.angle)
        case .picture?: bgKind.selectItem(at: 4)
        }
        bgKind.item(at: 0)?.isEnabled = !master
        let k = bgKind.indexOfSelectedItem
        bgColor.isHidden = !(k == 2 || k == 3)
        bgColor2.isHidden = k != 3
        setRowHidden(bgAngle, k != 3)
        bgAll.isEnabled = !master && slide != nil
        let t = slide?.transition ?? Transition()
        transKind.selectItem(at: TransitionKind.allCases.firstIndex(of: t.kind) ?? 0)
        transDuration.stringValue = LocalizedDecimal.string(Double(t.duration), fractionDigits: 1)
        transDirection.selectItem(at: ["l", "r", "u", "d"].firstIndex(of: t.direction) ?? 0)
        transKind.isEnabled = !master && slide != nil
        transDuration.isEnabled = !master && slide != nil
        transStepper.isEnabled = transDuration.isEnabled
        transStepper.doubleValue = Double(t.duration)
        transDirection.isEnabled = !master && slide != nil && [.push, .wipe, .cover].contains(t.kind)
        hideSlide.state = slide?.hidden == true ? .on : .off
        hideSlide.isEnabled = !master && slide != nil

        // Shape
        let objs = owner.selectedObjects
        let o = objs.first
        noSelection.isHidden = o != nil
        for v in shapePane.arrangedSubviews where v !== noSelection { v.isHidden = o == nil }
        chartHeader.isHidden = o?.chart == nil
        chartGrid.isHidden = o?.chart == nil
        mediaHeader.isHidden = o?.clip == nil
        mediaGrid.isHidden = o?.clip == nil
        mediaAutoplay.state = o?.clip?.autoplay == true ? .on : .off
        mediaLoop.state = o?.clip?.loop == true ? .on : .off
        if let o {
            let appearance = Self.appearanceObject(o)
            posX.stringValue = cm(o.frame.minX); posY.stringValue = cm(o.frame.minY)
            width.stringValue = cm(o.frame.width); height.stringValue = cm(o.frame.height)
            rotation.stringValue = String(format: "%.0f", o.rotation)
            switch appearance.table.map({ $0.cells.first?.first?.fill ?? $0.defaultFill(row: 0) }) ?? appearance.fill {
            case .none: fillKind.selectItem(at: 0)
            case .solid(let c): fillKind.selectItem(at: 1); fillColor.color = c.resolved(deck.theme)
            case .gradient(let g):
                fillKind.selectItem(at: 2)
                fillColor.color = g.stops.first?.color.resolved(deck.theme)
                fillColor2.color = g.stops.last?.color.resolved(deck.theme)
            case .picture: fillKind.selectItem(at: 0)
            }
            fillKind.isEnabled = o.kind == .group || (appearance.kind != .line && appearance.kind != .picture)
            fillColor.isHidden = fillKind.indexOfSelectedItem == 0
            fillColor2.isHidden = fillKind.indexOfSelectedItem != 2
            lineColor.color = (appearance.table != nil ? appearance.table?.borderColor : appearance.line.color)?.resolved(deck.theme)
            lineWidth.stringValue = LocalizedDecimal.string(Double(appearance.table?.borderWidth ?? appearance.line.width), fractionDigits: 1)
            lineDash.selectItem(at: [Dash.solid, .dash, .dot, .dashDot, .lgDash].firstIndex(of: appearance.line.dash) ?? 0)
            lineDash.isEnabled = appearance.table == nil
            headPopup.selectItem(at: Arrowhead.allCases.firstIndex(of: o.line.head) ?? 0)
            tailPopup.selectItem(at: Arrowhead.allCases.firstIndex(of: o.line.tail) ?? 0)
            headPopup.isEnabled = o.isLine
            tailPopup.isEnabled = o.isLine
            opacity.doubleValue = Double(o.opacity * 100)
            corner.isEnabled = o.geometry == "roundRect"
            corner.doubleValue = Double(o.adjust["adj"] ?? 16667) / 1000
            shadow.state = appearance.shadow ? .on : .off
            if let m = o.chart {
                chartType.selectItem(at: ChartKind.allCases.firstIndex(of: m.kind) ?? 0)
                chartStack.selectItem(at: ChartGrouping.allCases.firstIndex(of: m.grouping) ?? 0)
                chartStack.isEnabled = m.kind != .pie && m.kind != .doughnut && m.kind != .scatter
                chartTitle.stringValue = m.title ?? ""
                chartLegend.selectItem(at: m.legend.map { ["r": 1, "b": 2, "t": 3, "l": 4][$0] ?? 1 } ?? 0)
                chartLabels.selectItem(at: m.percentLabels ? 2 : m.dataLabels ? 1 : 0)
                catTitle.stringValue = m.catAxisTitle ?? ""
                valTitle.stringValue = m.valAxisTitle ?? ""
                for f in [catTitle, valTitle] { f.isEnabled = m.kind.hasAxes }
                chartGridlines.state = m.gridlines ? .on : .off
                chartGridlines.isEnabled = m.kind.hasAxes
            }
            for f in [posX, posY, width, height, rotation] { f.isEnabled = true }
        }

        // Text
        let hasText = owner.isEditingText || objs.contains { $0.firstTextContainer != nil }
        noText.isHidden = hasText
        for v in textPane.arrangedSubviews where v !== noText { v.isHidden = !hasText }
        if hasText {
            let r = owner.currentRunProps
            let l = owner.currentLevelStyle
            let family = deck.theme.font(r.font) ?? deck.theme.minorFont
            FontList.select(fontPopup, family: family, prefix: "ppt")
            sizeStepper.value = r.size ?? 18
            textColor.color = (r.color ?? PColor(scheme: "tx1")).resolved(deck.theme)
            for (i, on) in [r.bold, r.italic, r.underline, r.strike].enumerated() { styleButtons.setSelected(on == true, forSegment: i) }
            alignSeg.selectedSegment = TextAlign.allCases.firstIndex(of: l.align ?? .left) ?? 0
            let a = owner.isEditingText ? owner.canvas.editor.currentAnchor : (o?.firstTextContainer?.body.anchor ?? .top)
            anchorSeg.selectedSegment = a == .top ? 0 : a == .middle ? 1 : 2
            let bk = l.bullet?.kind ?? Bullet.Kind.none
            bulletPopup.selectItem(at: bk == .none ? 0 : bk == .char ? 1 : 2)
            let ls = l.lineSpacing ?? 1
            spacingPopup.selectItem(at: [0.9, 1.0, 1.15, 1.5, 2.0].firstIndex { abs($0 - ls) < 0.03 } ?? 1)
            let af = o?.text?.autofit ?? .none
            autofitPopup.selectItem(at: af == .none ? 0 : af == .shrink ? 1 : 2)
            autofitPopup.isEnabled = o?.text != nil
        }
    }

    /// Hides the grid row holding `view`.
    private func setRowHidden(_ view: NSView, _ hidden: Bool) { InspectorFields.field(containing: view)?.isHidden = hidden }

    // MARK: - Slide actions

    @objc private func layoutChanged() {
        guard !updating else { return }
        owner?.layoutAction(NSMenuItem.tagged(layoutPopup.indexOfSelectedItem))
    }

    private func backgroundFill() -> Fill?? {
        switch bgKind.indexOfSelectedItem {
        case 0: return .some(nil)
        case 1: return .some(Fill.none)
        case 2: return .some(.solid(PColor(bgColor.color ?? .white)))
        case 3:
            let a = number(bgAngle) ?? 90
            return .some(.gradient(Gradient(stops: [GradientStop(position: 0, color: PColor(bgColor.color ?? .white)),
                                                    GradientStop(position: 1, color: PColor(bgColor2.color ?? .gray))], angle: a)))
        default: return nil
        }
    }

    @objc private func backgroundChanged() {
        guard !updating, let owner else { return }
        if bgKind.indexOfSelectedItem == 3, bgAngle.stringValue.isEmpty { bgAngle.stringValue = "90" }
        guard let fill = backgroundFill() else {
            // Picture…
            let panel = NSOpenPanel()
            panel.allowedContentTypes = [.image]
            guard let window = owner.window else { return }
            panel.beginSheetModal(for: window) { [weak self] r in
                guard r == .OK, let url = panel.url, let data = try? Data(contentsOf: url), let owner = self?.owner else { self?.reload(); return }
                let i = owner.current, master = owner.mode == .master
                owner.doc?.change(L("Background")) { d in
                    let name = d.addMedia(data, ext: imageExtension(data))
                    if master { d.master.background = .picture(name) } else { d.slides[i].background = .picture(name) }
                }
            }
            return
        }
        owner.commitEditing()
        let i = owner.current
        if owner.mode == .master {
            owner.doc?.change(L("Background")) { d in d.master.background = fill ?? d.master.background }
        } else if owner.currentSlide != nil {
            owner.doc?.change(L("Background")) { d in d.slides[i].background = fill }
        }
        reload()
    }

    @objc private func backgroundToAll() {
        guard let owner, let s = owner.currentSlide else { return }
        let bg = s.background
        owner.commitEditing()
        owner.doc?.change(L("Background")) { d in for k in d.slides.indices { d.slides[k].background = bg } }
    }

    @objc private func transitionChanged() {
        guard !updating, let owner else { return }
        let kind = TransitionKind.allCases[max(0, transKind.indexOfSelectedItem)]
        let dur = Double(number(transDuration) ?? 0.7)
        let dir = ["l", "r", "u", "d"][max(0, transDirection.indexOfSelectedItem)]
        owner.commitEditing()
        let idx = owner.selectedSlideIndexes
        owner.doc?.change(L("Transition")) { d in
            for i in idx { d.slides[i].transition.kind = kind; d.slides[i].transition.duration = min(10, max(0.1, dur)); d.slides[i].transition.direction = dir }
        }
    }

    @objc private func transitionStepped() {
        transDuration.stringValue = LocalizedDecimal.string((transStepper.doubleValue * 10).rounded() / 10, fractionDigits: 1)
        transitionChanged()
    }

    @objc private func hideChanged() { if !updating { owner?.hideSlideAction(nil) } }

    // MARK: - Shape actions

    @objc private func geometryChanged() {
        guard !updating, let owner, let o = owner.selectedObjects.first else { return }
        guard let px = number(posX), let py = number(posY), let pw = number(width), let ph = number(height), let angle = number(rotation),
              [px, py, pw, ph].allSatisfy({ abs($0 * pointsPerCm) <= 1_000_000 }), pw >= 0, ph >= 0,
              o.isLine || (pw > 0 && ph > 0) else { reload(); return }
        let x = px * pointsPerCm, y = py * pointsPerCm, w = pw * pointsPerCm, h = ph * pointsPerCm
        let rot = angle.truncatingRemainder(dividingBy: 360)
        owner.commitEditing()
        owner.changeSelected(L("Size and Position")) { obj in
            guard obj.id == o.id else { return }
            if obj.isLine {
                let a = obj.lineStart, b = obj.lineEnd
                obj.setLine(from: CGPoint(x: x + (a.x - obj.frame.minX), y: y + (a.y - obj.frame.minY)), to: CGPoint(x: x + (b.x - obj.frame.minX), y: y + (b.y - obj.frame.minY)))
                let flipH = obj.flipH, flipV = obj.flipV
                obj.frame = CGRect(x: x, y: y, width: w, height: h)
                obj.flipH = flipH; obj.flipV = flipV
            } else {
                obj.offset(by: CGSize(width: x - obj.frame.minX, height: y - obj.frame.minY))
                obj.setFrame(CGRect(x: x, y: y, width: max(1, w), height: max(1, h)))
            }
            obj.rotation = rot < 0 ? rot + 360 : rot
        }
    }

    @objc private func fillChanged() {
        guard !updating, let owner else { return }
        fillColor.isHidden = fillKind.indexOfSelectedItem == 0
        fillColor2.isHidden = fillKind.indexOfSelectedItem != 2
        let c1 = PColor(fillColor.color ?? .systemBlue), c2 = PColor(fillColor2.color ?? .white)
        let fill: Fill
        switch fillKind.indexOfSelectedItem {
        case 0: fill = .none
        case 1: fill = .solid(c1)
        default: fill = .gradient(Gradient(stops: [GradientStop(position: 0, color: c1), GradientStop(position: 1, color: c2)], angle: 90))
        }
        owner.commitEditing()
        owner.changeSelected(L("Fill")) { object in Self.editLeaves(&object) { o in
            if o.table != nil {
                for r in o.table!.cells.indices { for c in o.table!.cells[r].indices { o.table!.cells[r][c].fill = fill } }
            } else if o.kind != .line && o.kind != .picture { o.fill = fill }
        } }
    }

    @objc private func lineChanged() {
        guard !updating, let owner else { return }
        let color = lineColor.color.map { PColor($0) }
        guard let enteredWidth = number(lineWidth), enteredWidth >= 0 else { reload(); return }
        let w = min(100, max(0.25, enteredWidth))
        let dash = [Dash.solid, .dash, .dot, .dashDot, .lgDash][max(0, lineDash.indexOfSelectedItem)]
        let head = Arrowhead.allCases[max(0, headPopup.indexOfSelectedItem)], tail = Arrowhead.allCases[max(0, tailPopup.indexOfSelectedItem)]
        owner.commitEditing()
        owner.changeSelected(L("Line")) { object in Self.editLeaves(&object) { o in
            if o.table != nil { o.table?.borderColor = color; o.table?.borderWidth = w }
            else {
                o.line.color = color; o.line.width = w; o.line.dash = dash
                if o.isLine { o.line.head = head; o.line.tail = tail }
            }
        } }
    }

    @objc private func chartChanged() {
        guard !updating, let owner else { return }
        let kind = ChartKind.allCases[max(0, chartType.indexOfSelectedItem)]
        let grouping = ChartGrouping.allCases[max(0, chartStack.indexOfSelectedItem)]
        let title = chartTitle.stringValue, legend = [nil, "r", "b", "t", "l"][max(0, chartLegend.indexOfSelectedItem)]
        let labels = chartLabels.indexOfSelectedItem, ct = catTitle.stringValue, vt = valTitle.stringValue, grid = chartGridlines.state == .on
        owner.changeChart(L("Chart")) { m in
            if m.kind != kind {
                if (kind == .pie || kind == .doughnut) != (m.kind == .pie || m.kind == .doughnut) { m.varyColors = kind == .pie || kind == .doughnut }
                if kind == .scatter, m.series.allSatisfy({ $0.xValues.isEmpty }) {
                    for i in m.series.indices { m.series[i].xValues = m.series[i].values.indices.map { Double($0 + 1) } }
                }
                m.kind = kind
            }
            m.grouping = grouping
            m.title = title.isEmpty ? nil : title
            m.legend = legend
            m.dataLabels = labels == 1
            m.percentLabels = labels == 2
            m.catAxisTitle = ct.isEmpty ? nil : ct
            m.valAxisTitle = vt.isEmpty ? nil : vt
            m.gridlines = grid
        }
    }

    @objc private func mediaChanged() {
        guard !updating, let owner else { return }
        let a = mediaAutoplay.state == .on, l = mediaLoop.state == .on
        owner.changeSelected(L("Media")) { o in o.clip?.autoplay = a; o.clip?.loop = l }
    }

    @objc private func chartDataClicked() {
        guard let owner, let o = owner.selectedObjects.first(where: { $0.kind == .chart }) else { return }
        owner.editChart(o)
    }

    @objc private func opacityChanged() {
        guard !updating, let owner else { return }
        let v = CGFloat(opacity.doubleValue / 100)
        owner.changeSelected(L("Opacity")) { $0.opacity = v }
    }

    @objc private func cornerChanged() {
        guard !updating, let owner else { return }
        let v = Int(corner.doubleValue * 1000)
        owner.changeSelected(L("Corner Radius")) { o in if o.geometry == "roundRect" { o.adjust["adj"] = v } }
    }

    @objc private func shadowChanged() {
        guard !updating, let owner else { return }
        let on = shadow.state == .on
        owner.commitEditing()
        owner.changeSelected(L("Shadow")) { object in Self.editLeaves(&object) { $0.shadow = on } }
    }

    // MARK: - Text actions

    @objc private func fontChanged() {
        guard !updating, let f = FontList.selection(of: fontPopup) else { return }
        FontList.noteUsed(f, prefix: "ppt")
        owner?.setFont(f)
    }
    @objc private func sizeStepped() { if !updating { owner?.setFontSize(sizeStepper.value) } }
    @objc private func textColorChanged() { if !updating, let c = textColor.color { owner?.setTextColor(PColor(c)) } }

    @objc private func styleChanged() {
        guard !updating, let owner else { return }
        let r = owner.currentRunProps
        let want = (0..<4).map { styleButtons.isSelected(forSegment: $0) }
        if want[0] != (r.bold ?? false) { owner.boldAction(nil) }
        if want[1] != (r.italic ?? false) { owner.italicAction(nil) }
        if want[2] != (r.underline ?? false) { owner.underlineAction(nil) }
        if want[3] != (r.strike ?? false) { owner.strikeAction(nil) }
    }

    @objc private func alignChanged() { if !updating { owner?.alignTextAction(NSMenuItem.tagged(alignSeg.selectedSegment)) } }
    @objc private func anchorChanged() { if !updating { owner?.anchorAction(NSMenuItem.tagged(anchorSeg.selectedSegment)) } }

    @objc private func bulletChanged() {
        guard !updating, let owner else { return }
        let i = bulletPopup.indexOfSelectedItem
        let cur = owner.currentLevelStyle.bullet?.kind ?? Bullet.Kind.none
        if (i == 1 && cur == .char) || (i == 2 && cur == .number) || (i == 0 && cur == .none) { return }
        owner.bulletsAction(NSMenuItem.tagged(i))
    }

    @objc private func spacingChanged() { if !updating { owner?.lineSpacingAction(NSMenuItem.tagged(spacingPopup.indexOfSelectedItem)) } }

    @objc private func autofitChanged() {
        guard !updating, let owner else { return }
        let a: Autofit = [.none, .shrink, .resize][max(0, autofitPopup.indexOfSelectedItem)]
        owner.commitEditing()
        owner.changeSelected(L("Autofit")) { o in o.text?.autofit = a }
    }
}

final class FlippedView: NSView {
    override var isFlipped: Bool { true }
}

extension NSMenuItem {
    static func tagged(_ tag: Int) -> NSMenuItem {
        let i = NSMenuItem()
        i.tag = tag
        return i
    }
}

/// Inspector field layout (Apple system, 2026-12-19): the label above its control in secondary 11 pt, 4 pt apart;
/// lines 10 pt apart; two short fields share a line in fixed columns so the second column lines up.
enum InspectorFields {
    static let firstColumn: CGFloat = 136
    static let columnGap: CGFloat = 12

    static func make(_ lines: [[(String, [NSView])]]) -> NSStackView {
        let rows: [NSView] = lines.map { line in
            let cells = line.enumerated().map { i, f in field(f.0, f.1, width: line.count > 1 && i == 0 ? firstColumn : nil) }
            if cells.count == 1 { return cells[0] }
            let pair = NSStackView(views: cells)
            pair.orientation = .horizontal
            pair.alignment = .top
            pair.spacing = columnGap
            return pair
        }
        let stack = NSStackView(views: rows)
        stack.orientation = .vertical
        stack.alignment = .leading
        stack.spacing = 10
        return stack
    }

    static func field(_ label: String, _ controls: [NSView], width: CGFloat?) -> NSView {
        let row = NSStackView(views: controls)
        row.spacing = 6
        row.alignment = .centerY
        var views: [NSView] = []
        let name = label.trimmingCharacters(in: CharacterSet(charactersIn: ":： "))
        if !name.isEmpty {
            let l = NSTextField(labelWithString: name)
            l.font = .systemFont(ofSize: 11, weight: .medium)
            l.textColor = .secondaryLabelColor
            l.lineBreakMode = .byTruncatingTail
            views.append(l)
        }
        views.append(row)
        let f = InspectorField(views: views)
        f.orientation = .vertical
        f.alignment = .leading
        f.spacing = 4
        if let first = views.first as? NSTextField, views.count > 1 {
            f.setAccessibilityLabel(first.stringValue)
            controls.first?.setAccessibilityTitleUIElement(first)
        }
        if let width {
            f.translatesAutoresizingMaskIntoConstraints = false
            f.widthAnchor.constraint(equalToConstant: width).isActive = true
        }
        return f
    }

    /// The labelled field holding `view` (to hide a whole field with its label).
    static func field(containing view: NSView) -> InspectorField? {
        var v: NSView? = view.superview
        while let cur = v, !(cur is InspectorField) { v = cur.superview }
        return v as? InspectorField
    }
}

/// A label with its control(s).
final class InspectorField: NSStackView {}
