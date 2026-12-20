import AppKit
import Shared

// The graphics editor: fills, lines, type, transparency, stacking, groups, palettes and the icon picker.

extension NSColor {
    /// "#rrggbb" or "#rgb".
    convenience init?(hex: String) {
        var digits = hex.hasPrefix("#") ? String(hex.dropFirst()) : hex
        if digits.count == 3 { digits = digits.map { "\($0)\($0)" }.joined() }
        guard digits.count == 6, let v = UInt32(digits, radix: 16) else { return nil }
        self.init(srgbRed: CGFloat(v >> 16 & 0xff) / 255, green: CGFloat(v >> 8 & 0xff) / 255, blue: CGFloat(v & 0xff) / 255, alpha: 1)
    }

    var hex: String {
        let c = usingColorSpace(.sRGB) ?? self
        let v = [c.redComponent, c.greenComponent, c.blueComponent].map { Int(($0 * 255).rounded()).clamped(0, 255) }
        return String(format: "#%02x%02x%02x", v[0], v[1], v[2])
    }
}

extension Comparable {
    func clamped(_ low: Self, _ high: Self) -> Self { min(max(self, low), high) }
}

typealias ElementEdit = (String, String?, @escaping (inout Element) -> Void) -> Void

extension Element {
    /// The fill as drawn: text is black and classic filled frames are black until the style says otherwise.
    var effectiveFill: Brush {
        if let fill = style.fill { return fill }
        switch kind {
        case .text, .code: return .solid("#000000")
        case let .rect(_, fill, _), let .ellipse(_, fill): return fill ? .solid("#000000") : .none
        default: return .none
        }
    }

    /// The outline as drawn (nil: none).
    var effectiveStroke: LineStyle? {
        if let stroke = style.stroke { return stroke }
        switch kind {
        case .line(let w): return w > 0 ? LineStyle(width: w) : nil
        case let .rect(w, fill, _), let .ellipse(w, fill): return !fill && w > 0 ? LineStyle(width: w) : nil
        case .polygon, .star, .scallop, .tag, .path: return style.fill == nil ? LineStyle(width: 0.3) : nil
        default: return nil
        }
    }

    var hasFill: Bool {
        switch kind {
        case .text, .rect, .ellipse, .polygon, .star, .scallop, .tag, .path: return true
        default: return false
        }
    }

    var hasOutline: Bool {
        switch kind {
        case .line, .rect, .ellipse, .polygon, .star, .scallop, .tag, .path: return true
        default: return false
        }
    }

    /// Writes a line style, keeping the classic width fields of lines, frames and ovals in step.
    mutating func setStroke(_ s: LineStyle?) {
        style.stroke = s
        let w = s?.width ?? 0
        switch kind {
        case .line: kind = .line(stroke: max(0.05, w))
        case let .rect(_, fill, r): kind = .rect(stroke: w, fill: fill, radius: r)
        case let .ellipse(_, fill): kind = .ellipse(stroke: w, fill: fill)
        default: break
        }
    }
}

extension Brush {
    var typeID: String {
        switch self {
        case .none: return "none"
        case .solid: return "solid"
        case .linear: return "linear"
        case .radial: return "radial"
        case .pattern: return "pattern"
        }
    }

    /// Main and second colour (for switching between kinds of fill).
    var colors: (String, String) {
        switch self {
        case .none: return ("#000000", "#ffffff")
        case .solid(let c): return (c, "#ffffff")
        case let .linear(stops, _), let .radial(stops): return (stops.first?.color ?? "#000000", stops.last?.color ?? "#ffffff")
        case let .pattern(_, c, b, _, _): return (c, b ?? "#ffffff")
        }
    }

    func converted(to type: String) -> Brush {
        let (a, b) = colors
        switch type {
        case "none": return .none
        case "solid": return .solid(a)
        case "linear": return .linear(stops: [GradientStop(offset: 0, color: a), GradientStop(offset: 1, color: b)], angle: 90)
        case "radial": return .radial(stops: [GradientStop(offset: 0, color: b), GradientStop(offset: 1, color: a)])
        default: return .pattern(pattern: "dots", color: a, background: b, size: 3, angle: 0)
        }
    }
}

extension Inspector {
    func colorWell(_ hex: String, change: @escaping (String) -> Void) -> NSColorWell {
        let well = NSColorWell(style: .minimal)
        well.color = NSColor(hex: hex) ?? .black
        well.translatesAutoresizingMaskIntoConstraints = false
        well.widthAnchor.constraint(equalToConstant: 44).isActive = true
        well.heightAnchor.constraint(equalToConstant: 22).isActive = true
        well.onAction { change(($0 as! NSColorWell).color.hex) }
        return well
    }

    // MARK: Shape settings

    func shapeSection(_ e: Element, _ edit: @escaping ElementEdit) {
        switch e.kind {
        case .polygon(let sides):
            let f = form.numberField(Double(sides), width: 46) { v in edit(L("Sides"), "sides") { $0.kind = .polygon(sides: Int(v.rounded()).clamped(3, 12)) } }
            form.row(L("Sides"), f, NSTextField(labelWithString: "3–12"))
        case let .star(points, inner):
            let p = form.numberField(Double(points), width: 46) { v in edit(L("Points"), "points") { el in
                if case let .star(_, i) = el.kind { el.kind = .star(points: Int(v.rounded()).clamped(3, 40), inner: i) } } }
            form.row(L("Points"), p, NSTextField(labelWithString: "3–40"))
            let i = form.numberField(inner * 100, width: 46) { v in edit(L("Inner Size"), "inner") { el in
                if case let .star(p, _) = el.kind { el.kind = .star(points: p, inner: (v / 100).clamped(0.1, 0.95)) } } }
            form.row(L("Inner size"), i, NSTextField(labelWithString: "%"))
        case let .scallop(bumps, depth):
            let b = form.numberField(Double(bumps), width: 46) { v in edit(L("Waves"), "bumps") { el in
                if case let .scallop(_, d) = el.kind { el.kind = .scallop(bumps: Int(v.rounded()).clamped(6, 60), depth: d) } } }
            form.row(L("Waves"), b, NSTextField(labelWithString: "6–60"))
            let d = form.numberField(depth * 100, width: 46) { v in edit(L("Wave Depth"), "depth") { el in
                if case let .scallop(b, _) = el.kind { el.kind = .scallop(bumps: b, depth: (v / 100).clamped(0.02, 0.3)) } } }
            form.row(L("Depth"), d, NSTextField(labelWithString: "%"))
        case let .tag(notch, hole):
            let n = form.numberField(notch, width: 46) { v in edit(L("Corner Cut"), "notch") { el in
                if case let .tag(_, h) = el.kind { el.kind = .tag(notch: v.clamped(0, min(el.width, el.height) / 2), hole: h) } } }
            form.row(L("Corner cut"), n, NSTextField(labelWithString: L("mm")))
            let h = form.numberField(hole, width: 46) { v in edit(L("Hole"), "hole") { el in
                if case let .tag(n, _) = el.kind { el.kind = .tag(notch: n, hole: v.clamped(0, el.height)) } } }
            form.row(L("Hole"), h, NSTextField(labelWithString: L("mm")))
        case let .icon(id, weight):
            let change = form.button(L("Change Icon…"), symbol: "star.square.on.square") { }
            change.onAction { [weak self] sender in
                IconPicker.show(relativeTo: sender, selected: id) { picked in
                    edit(L("Change Icon"), nil) { el in if case let .icon(_, w) = el.kind { el.kind = .icon(id: picked, weight: w) } }
                    self?.rebuild()
                }
            }
            form.add(change)
            let w = form.numberField(weight, width: 46) { v in edit(L("Line Weight"), "weight") { el in
                if case let .icon(i, _) = el.kind { el.kind = .icon(id: i, weight: v.clamped(0.25, 6)) } } }
            form.row(L("Weight"), w, NSTextField(labelWithString: "0.25–6"))
            let color = colorWell(e.style.stroke?.color ?? "#000000") { hex in edit(L("Colour"), "color") { el in
                var s = el.style.stroke ?? LineStyle(); s.color = hex; el.style.stroke = s } }
            form.row(L("Colour"), color)
        case let .rect(_, _, radius):
            let r = form.numberField(radius) { v in edit(L("Corner Radius"), "radius") { el in
                if case let .rect(s, f, _) = el.kind { el.kind = .rect(stroke: s, fill: f, radius: max(0, v)) } } }
            form.row(L("Corners"), r, NSTextField(labelWithString: L("mm")))
        default: break
        }
    }

    // MARK: Fill

    func fillSection(_ e: Element, _ edit: @escaping ElementEdit) {
        guard e.hasFill else { return }
        let isText: Bool = { if case .text = e.kind { return true } else { return false } }()
        form.title(isText ? L("Colour") : L("Fill"))
        let brush = e.effectiveFill
        var kinds: [(id: String, title: String)] = [("solid", L("Solid")), ("linear", L("Gradient")), ("radial", L("Radial Gradient")), ("pattern", L("Pattern"))]
        if !isText { kinds.insert(("none", L("None")), at: 0) }
        let type = form.popup(kinds, selected: brush.typeID) { [weak self] t in
            edit(L("Fill"), nil) { el in el.style.fill = el.effectiveFill.converted(to: t) }
            self?.rebuild()
        }
        form.row(L("Kind"), type)
        let set: (@escaping (inout Brush) -> Void) -> Void = { change in
            edit(L("Fill"), "fill") { el in var b = el.effectiveFill; change(&b); el.style.fill = b }
        }
        switch brush {
        case .none: break
        case .solid(let c):
            form.row(L("Colour"), colorWell(c) { hex in set { $0 = .solid(hex) } })
        case let .linear(stops, angle):
            let a = colorWell(stops.first?.color ?? "#000000") { hex in set { b in if case .linear(var s, let an) = b, !s.isEmpty { s[0].color = hex; b = .linear(stops: s, angle: an) } } }
            let z = colorWell(stops.last?.color ?? "#ffffff") { hex in set { b in if case .linear(var s, let an) = b, !s.isEmpty { s[s.count - 1].color = hex; b = .linear(stops: s, angle: an) } } }
            form.row(L("Colours"), a, NSTextField(labelWithString: "→"), z)
            let turn = form.numberField(angle, width: 46) { v in set { b in if case let .linear(s, _) = b { b = .linear(stops: s, angle: v.truncatingRemainder(dividingBy: 360)) } } }
            form.row(L("Direction"), turn, NSTextField(labelWithString: "°"))
        case .radial(let stops):
            let a = colorWell(stops.first?.color ?? "#ffffff") { hex in set { b in if case .radial(var s) = b, !s.isEmpty { s[0].color = hex; b = .radial(stops: s) } } }
            let z = colorWell(stops.last?.color ?? "#000000") { hex in set { b in if case .radial(var s) = b, !s.isEmpty { s[s.count - 1].color = hex; b = .radial(stops: s) } } }
            form.row(L("Centre, edge"), a, z)
        case let .pattern(pattern, color, background, size, angle):
            let names = [("dots", L("Dots")), ("stripes", L("Stripes")), ("grid", L("Grid")), ("checks", L("Checks")), ("waves", L("Waves"))]
            let p = form.popup(names.map { ($0.0, $0.1) }, selected: pattern) { id in set { b in
                if case let .pattern(_, c, bg, s, a) = b { b = .pattern(pattern: id, color: c, background: bg, size: s, angle: a) } } }
            form.row(L("Pattern"), p)
            let c = colorWell(color) { hex in set { b in if case let .pattern(p, _, bg, s, a) = b { b = .pattern(pattern: p, color: hex, background: bg, size: s, angle: a) } } }
            let bg = colorWell(background ?? "#ffffff") { hex in set { b in if case let .pattern(p, c, _, s, a) = b { b = .pattern(pattern: p, color: c, background: hex, size: s, angle: a) } } }
            let clear = form.check(L("Background"), background != nil) { [weak self] on in
                set { b in if case let .pattern(p, c, _, s, a) = b { b = .pattern(pattern: p, color: c, background: on ? "#ffffff" : nil, size: s, angle: a) } }
                self?.rebuild()
            }
            bg.isEnabled = background != nil
            form.row(L("Colours"), c, bg, clear)
            let s = form.numberField(size, width: 46) { v in set { b in if case let .pattern(p, c, bg, _, a) = b { b = .pattern(pattern: p, color: c, background: bg, size: v.clamped(0.8, 20), angle: a) } } }
            let a = form.numberField(angle, width: 46) { v in set { b in if case let .pattern(p, c, bg, s, _) = b { b = .pattern(pattern: p, color: c, background: bg, size: s, angle: v.truncatingRemainder(dividingBy: 360)) } } }
            form.row(L("Repeat"), s, NSTextField(labelWithString: L("mm")), a, NSTextField(labelWithString: "°"))
        }
    }

    // MARK: Outline

    func strokeSection(_ e: Element, _ edit: @escaping ElementEdit) {
        guard e.hasOutline else { return }
        let isLine: Bool = { if case .line = e.kind { return true } else { return false } }()
        form.title(isLine ? L("Line") : L("Outline"))
        let stroke = e.effectiveStroke
        let set: (@escaping (inout LineStyle) -> Void) -> Void = { change in
            edit(L("Outline"), "stroke") { el in var s = el.effectiveStroke ?? LineStyle(); change(&s); el.setStroke(s) }
        }
        if !isLine {
            let on = form.check(L("Outline"), stroke != nil) { [weak self] on in
                edit(L("Outline"), nil) { el in el.setStroke(on ? (el.effectiveStroke ?? LineStyle(width: 0.4)) : LineStyle(width: 0)) }
                self?.rebuild()
            }
            form.row("", on)
            guard let stroke, stroke.width > 0 else { return }
        }
        let s = stroke ?? LineStyle()
        let color = colorWell(s.color) { hex in set { $0.color = hex } }
        let width = form.numberField(s.width, width: 46) { v in set { $0.width = v.clamped(0.05, 20) } }
        form.row(L("Colour, width"), color, width, NSTextField(labelWithString: L("mm")))
        let dashes = [("solid", L("Solid")), ("dashed", L("Dashed")), ("dotted", L("Dotted"))]
        let current = s.dash.isEmpty ? "solid" : (s.dash.first == 0 ? "dotted" : "dashed")
        let dash = form.popup(dashes.map { ($0.0, $0.1) }, selected: current) { [weak self] id in
            set { l in
                switch id {
                case "dashed": l.dash = [max(1, l.width * 4), max(0.6, l.width * 2.5)]; l.round = false
                case "dotted": l.dash = [0, max(0.6, l.width * 2.5)]; l.round = true
                default: l.dash = []
                }
            }
            self?.rebuild()
        }
        let round = form.check(L("Round ends"), s.round) { on in set { $0.round = on } }
        form.row(L("Style"), dash, round)
        let double = form.numberField(s.double, width: 46) { v in set { $0.double = v.clamped(0, 20) } }
        form.row(L("Double"), double, NSTextField(labelWithString: L("mm apart (0: single)")))
    }

    // MARK: Type

    func typeSection(_ t: Element.TextStyle, _ edit: @escaping ElementEdit) {
        let change: (String, String?, @escaping (inout Element.TextStyle) -> Void) -> Void = { name, key, f in
            edit(name, key) { el in if case .text(var s) = el.kind { f(&s); el.kind = .text(s) } }
        }
        form.title(L("Type"))
        let fonts = (try? LabelCore.fonts()) ?? []
        var items: [(id: String, title: String)] = [("", "Noto Sans")]
        items += fonts.filter { $0.id != "noto-sans" }.map { ($0.id, $0.name) }
        let font = form.popup(items, selected: t.font == "noto-sans" ? "" : t.font) { id in change(L("Font"), nil) { $0.font = id } }
        form.row(L("Font"), font)
        let tracking = form.numberField(t.tracking, width: 46) { v in change(L("Letter Spacing"), "tracking") { $0.tracking = v.clamped(-100, 800) } }
        let caps = form.check(L("Capitals"), t.caps) { on in change(L("Capitals"), nil) { $0.caps = on } }
        form.row(L("Spacing"), tracking, NSTextField(labelWithString: L("‰ em")), caps)
        let leading = form.field(t.lineHeight.map { mm($0) } ?? "", width: 46, placeholder: "1.2") { text in
            change(L("Line Height"), "lineHeight") { s in s.lineHeight = number(text).map { $0.clamped(0.7, 3) } } }
        leading.alignment = .right
        form.row(L("Line height"), leading, NSTextField(labelWithString: L("em")))
        let arc = form.numberField(t.arc, width: 46) { v in change(L("Curve"), "arc") { s in
            s.arc = v == 0 ? 0 : (v < 0 ? -1 : 1) * abs(v).clamped(3, 2000); if s.arc != 0 { s.wrap = false } } }
        form.row(L("Curve"), arc, NSTextField(labelWithString: L("mm radius")))
        form.note(L("A curve sets the text along a circle: a positive radius arches up, a negative one curves down; 0 is straight."))
    }

    // MARK: Look and order

    func appearanceSection(_ e: Element, _ edit: @escaping ElementEdit) {
        form.title(L("Appearance"))
        let slider = NSSlider(value: (e.style.opacity ?? 1) * 100, minValue: 0, maxValue: 100, target: nil, action: nil)
        slider.isContinuous = true
        slider.translatesAutoresizingMaskIntoConstraints = false
        slider.widthAnchor.constraint(equalToConstant: 120).isActive = true
        slider.setAccessibilityLabel(L("Opacity"))
        let value = NSTextField(labelWithString: "\(Int(((e.style.opacity ?? 1) * 100).rounded())) %")
        slider.onAction { control in
            let v = (control.doubleValue / 100).clamped(0, 1)
            value.stringValue = "\(Int((v * 100).rounded())) %"
            edit(L("Opacity"), "opacity") { $0.style.opacity = v >= 0.999 ? nil : (v * 100).rounded() / 100 }
        }
        form.row(L("Opacity"), slider, value)
        let blend = form.popup([("normal", L("Normal")), ("multiply", L("Multiply (like ink)"))], selected: e.style.blend) { id in
            edit(L("Blending"), nil) { $0.style.blend = id } }
        form.row(L("Blending"), blend)
    }

    func arrangeSection(_ e: Element) {
        form.title(L("Arrange"))
        let orders: [(String, String, String)] = [("front", L("Bring to Front"), "square.3.layers.3d.top.filled"),
                                                   ("forward", L("Bring Forward"), "square.2.layers.3d.top.filled"),
                                                   ("backward", L("Send Backward"), "square.2.layers.3d.bottom.filled"),
                                                   ("back", L("Send to Back"), "square.3.layers.3d.bottom.filled")]
        let buttons = orders.map { order, title, symbol -> NSButton in
            let b = NSButton(image: Theme42.symbol(symbol, size: 14) ?? NSImage(), target: nil, action: nil)
            b.bezelStyle = .texturedRounded
            b.roundedRectangleShape()
            b.toolTip = title
            b.setAccessibilityLabel(title)
            b.onAction { [weak self] _ in self?.owner.arrange(order, name: title) }
            return b
        }
        form.row(L("Order"), buttons[0], buttons[1], buttons[2], buttons[3])
        let selection = owner.selection
        let group = form.button(L("Group"), symbol: "square.on.square.dashed") { [weak self] in self?.owner.groupAction(nil) }
        group.isEnabled = selection.count > 1 && !(selection.allSatisfy { model.element($0)?.group == e.group } && !e.group.isEmpty)
        let ungroup = form.button(L("Ungroup"), symbol: "square.dashed") { [weak self] in self?.owner.ungroupAction(nil) }
        ungroup.isEnabled = !e.group.isEmpty
        form.line(group, ungroup)
        form.note(selection.count > 1 ? L("%d elements selected; they move together.", selection.count)
                                      : L("Shift-click elements on the label to select several."))
    }

    // MARK: Palette

    func paletteSection() {
        guard !model.elements.isEmpty, let palettes = try? LabelCore.palettes() else { return }
        form.title(L("Colours and fonts"))
        let fonts = form.check(L("Fonts too"), true) { _ in }
        let popup = form.popup([("", L("Apply a palette…"))] + palettes.map { ($0.id, $0.name) }, selected: "") { [weak self] id in
            guard !id.isEmpty else { return }
            self?.owner.applyPalette(id, fonts: fonts.state == .on)
        }
        form.row(L("Palette"), popup, fonts)
        let swatches = NSStackView()
        swatches.orientation = .vertical
        swatches.alignment = .leading
        swatches.spacing = 3
        for p in palettes {
            let chips = p.colors.map { hex -> NSView in
                let v = NSView()
                v.wantsLayer = true
                v.layer?.backgroundColor = NSColor(hex: hex)?.cgColor
                v.layer?.cornerRadius = 3
                v.layer?.borderWidth = 0.5
                v.layer?.borderColor = NSColor.separatorColor.cgColor
                v.translatesAutoresizingMaskIntoConstraints = false
                v.widthAnchor.constraint(equalToConstant: 16).isActive = true
                v.heightAnchor.constraint(equalToConstant: 16).isActive = true
                return v
            }
            let b = NSButton(title: p.name, target: nil, action: nil)
            b.bezelStyle = .recessed
            b.roundedRectangleShape()
            b.setAccessibilityLabel(L("Apply the palette %@", p.name))
            b.onAction { [weak self] _ in self?.owner.applyPalette(p.id, fonts: fonts.state == .on) }
            let line = NSStackView(views: chips + [b])
            line.spacing = 3
            swatches.addArrangedSubview(line)
        }
        form.add(swatches)
    }
}

// MARK: - Icon picker

/// A searchable grid of the icon library, by set.
final class IconPicker: NSViewController, NSSearchFieldDelegate {
    private static weak var shown: NSPopover?
    // Two pages of search results. Include the resolved tint in the cache identity.
    private static let images: NSCache<NSString, NSImage> = {
        let cache = NSCache<NSString, NSImage>()
        cache.countLimit = 2 * limit
        cache.totalCostLimit = 8 << 20
        return cache
    }()
    private var renderedSelection: String?
    private var renderedColor: String?

    var onPick: ((String) -> Void)?
    var selected = ""
    let search = NSSearchField()
    let category = NSPopUpButton(frame: .zero, pullsDown: false)
    private let grid = NSStackView()
    private let count = NSTextField(labelWithString: "")
    private(set) var results: [IconInfo] = []
    private static let columns = 8, limit = 160

    static func show(relativeTo view: NSView, selected: String = "", pick: @escaping (String) -> Void) {
        shown?.close()
        let picker = IconPicker()
        picker.selected = selected
        picker.onPick = { id in pick(id); shown?.close() }
        let popover = NSPopover()
        popover.behavior = .transient
        popover.contentViewController = picker
        popover.show(relativeTo: view.bounds, of: view, preferredEdge: .maxY)
        shown = popover
        picker.view.window?.makeFirstResponder(picker.search)
    }

    static func image(_ id: String, color: String = NSColor.labelColor.hex) -> NSImage? {
        let key = (color + ":" + id) as NSString
        if let cached = images.object(forKey: key) { return cached }
        guard let svg = try? LabelCore.iconSVG(id, color: color), let image = NSImage(data: Data(svg.utf8)) else { return nil }
        image.size = NSSize(width: 22, height: 22)
        images.setObject(image, forKey: key, cost: svg.utf8.count + 44 * 44 * 4)
        return image
    }

    override func loadView() {
        search.placeholderString = L("Search icons")
        search.delegate = self
        search.sendsSearchStringImmediately = true
        search.setAccessibilityLabel(L("Search icons"))
        category.addItem(withTitle: L("All sets"))
        category.lastItem?.representedObject = ""
        for c in (try? LabelCore.iconCategories(lang: LabelFile.coreLanguage)) ?? [] {
            category.addItem(withTitle: c.name)
            category.lastItem?.representedObject = c.id
        }
        category.onAction { [weak self] _ in self?.reload() }
        category.setAccessibilityLabel(L("Icon set"))
        let top = NSStackView(views: [search, category])
        top.spacing = 6
        grid.orientation = .vertical
        grid.alignment = .leading
        grid.spacing = 2
        let document = FlippedView()
        document.translatesAutoresizingMaskIntoConstraints = false
        grid.translatesAutoresizingMaskIntoConstraints = false
        document.addSubview(grid)
        let scroll = NSScrollView()
        scroll.documentView = document
        scroll.hasVerticalScroller = true
        scroll.drawsBackground = false
        count.font = .systemFont(ofSize: 11)
        count.textColor = .secondaryLabelColor
        let root = NSStackView(views: [top, scroll, count])
        root.orientation = .vertical
        root.alignment = .leading
        root.edgeInsets = NSEdgeInsets(top: 10, left: 10, bottom: 8, right: 10)
        root.spacing = 8
        NSLayoutConstraint.activate([
            root.widthAnchor.constraint(equalToConstant: CGFloat(Self.columns) * 40 + 36),
            scroll.heightAnchor.constraint(equalToConstant: 300),
            scroll.widthAnchor.constraint(equalTo: root.widthAnchor, constant: -20),
            top.widthAnchor.constraint(equalTo: root.widthAnchor, constant: -20),
            document.leadingAnchor.constraint(equalTo: scroll.contentView.leadingAnchor),
            document.trailingAnchor.constraint(equalTo: scroll.contentView.trailingAnchor),
            document.topAnchor.constraint(equalTo: scroll.contentView.topAnchor),
            grid.leadingAnchor.constraint(equalTo: document.leadingAnchor), grid.trailingAnchor.constraint(equalTo: document.trailingAnchor),
            grid.topAnchor.constraint(equalTo: document.topAnchor), grid.bottomAnchor.constraint(equalTo: document.bottomAnchor),
        ])
        view = root
        reload()
    }

    func controlTextDidChange(_ obj: Notification) { reload() }

    func reload() {
        let set = category.selectedItem?.representedObject as? String ?? ""
        let next = (try? LabelCore.icons(query: search.stringValue, category: set, lang: LabelFile.coreLanguage)) ?? []
        let color = NSColor.labelColor.hex
        let unchanged = renderedSelection == selected && renderedColor == color && results.count == next.count &&
            results.prefix(Self.limit).elementsEqual(next.prefix(Self.limit))
        results = next
        guard !unchanged else { return }
        renderedSelection = selected
        renderedColor = color
        grid.arrangedSubviews.forEach { $0.removeFromSuperview() }
        let shown = results.prefix(Self.limit)
        for start in stride(from: 0, to: shown.count, by: Self.columns) {
            let buttons = shown[start..<min(start + Self.columns, shown.count)].map { icon -> NSButton in
                let b = NSButton(image: Self.image(icon.id, color: color) ?? NSImage(), target: nil, action: nil)
                if b.image?.isValid != true { b.title = String(icon.name.prefix(2)) }
                b.bezelStyle = .texturedRounded
                b.roundedRectangleShape()
                b.setButtonType(.pushOnPushOff)
                b.state = icon.id == selected ? .on : .off
                b.toolTip = icon.name
                b.setAccessibilityLabel(icon.name)
                b.translatesAutoresizingMaskIntoConstraints = false
                b.widthAnchor.constraint(equalToConstant: 38).isActive = true
                b.heightAnchor.constraint(equalToConstant: 34).isActive = true
                b.onAction { [weak self] _ in self?.onPick?(icon.id) }
                return b
            }
            let row = NSStackView(views: buttons)
            row.spacing = 2
            grid.addArrangedSubview(row)
        }
        count.stringValue = results.isEmpty ? L("No icons found.")
            : results.count > Self.limit ? L("%d icons; showing the first %d — refine the search.", results.count, Self.limit)
            : L("%d icons", results.count)
    }

    /// Picks the first result (Return in the search field).
    func control(_ control: NSControl, textView: NSTextView, doCommandBy selector: Selector) -> Bool {
        if selector == #selector(NSResponder.insertNewline(_:)), let first = results.first { onPick?(first.id); return true }
        return false
    }
}
