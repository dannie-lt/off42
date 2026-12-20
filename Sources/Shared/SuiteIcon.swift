import AppKit

/// The suite's own icon set (design/icons/suite-icons.json, approved 2026-12-08): thin strokes on a
/// 24-unit grid, the same drawings on every platform. AppKit code still names icons by the SF Symbol
/// it used before; `sfSymbols` maps those names to suite icons, so `NSImage.suite(_:)` is a drop-in
/// replacement for `NSImage(systemSymbolName:)`.
public enum SuiteIcon {
    /// The icon's path on the 24-unit grid (y down), and whether it is filled rather than stroked.
    public static func path(_ name: String) -> (filled: Bool, path: CGPath)? {
        let key = SuiteIconData.aliases[name] ?? name
        guard let entry = SuiteIconData.icons[key] else { return nil }
        return (entry.filled, Self.build(entry.segments))
    }

    /// The suite icon that replaces an SF Symbol name, or nil when the set has no counterpart.
    /// On the Apple system the Apple set's own SF names come first: icons the suite set lacks (video, handset,
    /// tray, paper plane, reply, percent, currency) and corrections — "phone" is a call handset there, while the
    /// suite name "phone" (a smartphone) stays reachable through "iphone" and `SuiteIcon.image("phone")`.
    public static func name(forSymbol symbol: String) -> String? {
        if let apple = AppleIconData.sfSymbols[symbol] { return apple }
        if SuiteIconData.icons[symbol] != nil || SuiteIconData.aliases[symbol] != nil { return symbol }
        return SuiteIconData.sfSymbols[symbol]
    }

    /// A template image of the icon, `side` points square. `solid` fills its closed outlines
    /// (the SF ".fill" variants used for states such as a resolved comment). On the Apple system the drawing comes
    /// from OFF42's Apple set (design/icons/APPLE-ICONS.md) when it has the icon; `suiteDrawing` forces the
    /// cross-platform drawing (for audits and comparisons).
    public static func image(_ name: String, side: CGFloat = 18, solid: Bool = false, label: String? = nil,
                             weight: AppleIcon.Weight = .regular, suiteDrawing: Bool = false) -> NSImage? {
        if !suiteDrawing, let image = AppleIcon.image(SuiteIconData.aliases[name] ?? name, side: side, solid: solid,
                                                     weight: weight, label: label) {
            return image
        }
        guard let (filled, path) = path(name) else { return nil }
        let image = NSImage(size: NSSize(width: side, height: side), flipped: true) { rect in
            guard let ctx = NSGraphicsContext.current?.cgContext else { return false }
            let scale = rect.width / 24
            ctx.scaleBy(x: scale, y: scale)
            ctx.setFillColor(NSColor.black.cgColor)
            ctx.setStrokeColor(NSColor.black.cgColor)
            // Never thinner than one device point, so 10-point chevrons stay visible.
            ctx.setLineWidth(max(SuiteIconData.stroke, 1 / scale))
            ctx.setLineCap(.round)
            ctx.setLineJoin(.round)
            if filled {
                ctx.addPath(path)
                ctx.fillPath(using: .evenOdd)
            } else if solid {
                let (closed, open) = Self.split(path)
                ctx.addPath(closed)
                ctx.drawPath(using: .fillStroke)
                // Marks inside the filled shape are knocked out; marks outside it stay drawn.
                ctx.setBlendMode(.xor)
                ctx.addPath(open)
                ctx.strokePath()
            } else {
                ctx.addPath(path)
                ctx.strokePath()
            }
            return true
        }
        image.isTemplate = true
        image.accessibilityDescription = label
        return image
    }

    /// Image side for an SF Symbol point size: 13 pt symbols become 18-point icons.
    public static func side(forPointSize pointSize: CGFloat) -> CGFloat {
        (pointSize * 1.38).rounded()
    }

    /// SF Symbol names in `names` that the suite set does not cover (for audits).
    public static func unmapped(_ names: [String]) -> [String] {
        names.filter { name(forSymbol: $0) == nil }
    }

    static func build(_ s: [Float]) -> CGPath {
        let p = CGMutablePath()
        var i = 0
        func v(_ k: Int) -> CGFloat { CGFloat(s[i + k]) }
        while i < s.count {
            switch Int(s[i]) {
            case 0: p.move(to: CGPoint(x: v(1), y: v(2))); i += 3
            case 1: p.addLine(to: CGPoint(x: v(1), y: v(2))); i += 3
            case 2:
                p.addCurve(to: CGPoint(x: v(5), y: v(6)), control1: CGPoint(x: v(1), y: v(2)), control2: CGPoint(x: v(3), y: v(4)))
                i += 7
            default: p.closeSubpath(); i += 1
            }
        }
        return p
    }

    /// Closed and open subpaths of a path, as two paths.
    private static func split(_ path: CGPath) -> (CGPath, CGPath) {
        let closed = CGMutablePath(), open = CGMutablePath()
        var current = CGMutablePath()
        func finish(_ isClosed: Bool) {
            if !current.isEmpty { (isClosed ? closed : open).addPath(current) }
            current = CGMutablePath()
        }
        path.applyWithBlock { el in
            let e = el.pointee
            switch e.type {
            case .moveToPoint: finish(false); current.move(to: e.points[0])
            case .addLineToPoint: current.addLine(to: e.points[0])
            case .addQuadCurveToPoint: current.addQuadCurve(to: e.points[1], control: e.points[0])
            case .addCurveToPoint: current.addCurve(to: e.points[2], control1: e.points[0], control2: e.points[1])
            case .closeSubpath: current.closeSubpath(); finish(true)
            @unknown default: break
            }
        }
        finish(false)
        return (closed, open)
    }
}

public extension NSImage {
    /// The suite icon for an SF Symbol name (see `SuiteIcon`), sized like that symbol at `pointSize`.
    /// Falls back to the SF Symbol itself for a name the suite set does not cover.
    static func suite(_ symbol: String, _ description: String? = nil, pointSize: CGFloat = 13) -> NSImage? {
        if let name = SuiteIcon.name(forSymbol: symbol) {
            let solid = symbol.hasSuffix(".fill") || symbol.hasSuffix(".filled")
            return SuiteIcon.image(name, side: SuiteIcon.side(forPointSize: pointSize), solid: solid, label: description)
        }
        return NSImage(systemSymbolName: symbol, accessibilityDescription: description)?
            .withSymbolConfiguration(.init(pointSize: pointSize, weight: .regular))
    }
}
